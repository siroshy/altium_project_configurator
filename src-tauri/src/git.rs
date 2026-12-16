//! Взаимодействие с системным Git.
//!
//! Модуль проверяет адреса репозиториев, получает теги и создаёт временные
//! bare-снимки выбранных тегов. Работа с репозиториями пользователя идёт
//! только через Git и не требует наличия рабочей копии в стандартных папках.

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

/// Служебная ссылка, под которой в снимке сохраняется выбранный тег.
const SNAPSHOT_REFERENCE: &str = "refs/tags/configurator-snapshot";
/// Начальная строка файла-указателя Git LFS.
const LFS_POINTER_HEADER: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";
/// Ограничение времени на запрос списка тегов к удалённому репозиторию.
const TAG_QUERY_TIMEOUT: Duration = Duration::from_secs(20);
/// Ограничение времени на получение снимка тега.
const FETCH_TIMEOUT: Duration = Duration::from_secs(120);

/// Тег Git с идентификатором объекта, на который он указывает.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    /// Короткое имя тега без префикса `refs/tags/`.
    pub name: String,
    /// SHA-1 или SHA-256 идентификатор объекта тега.
    pub object_id: String,
}

/// Проверяет и нормализует адрес Git-репозитория или локальный путь.
///
/// Допускаются абсолютные пути, URL со схемами `file`, `http`, `https`,
/// `git`, `ssh`, `git+ssh`, `ssh+git` и SCP-подобные адреса вида
/// `git@host:path`. Относительные пути отклоняются, чтобы источник не
/// зависел от текущей папки приложения.
pub fn validate_repository_address(value: &str) -> Result<&str, String> {
    let value = value.trim();
    // Управляющие символы и двойное двоеточие могут сломать разбор
    // аргументов Git или привести к неоднозначному адресу.
    if value.is_empty() || value.chars().any(char::is_control) || value.contains("::") {
        return Err("Некорректный адрес репозитория.".into());
    }

    // Локальный абсолютный путь не требует дополнительных проверок.
    if Path::new(value).is_absolute() {
        return Ok(value);
    }
    // Адреса с явной схемой разбираем по правилам этой схемы.
    if let Some((scheme, address)) = value.split_once("://") {
        let valid = match scheme {
            // file://host/path: host должен быть задан и path не пуст.
            "file" => address
                .split_once('/')
                .is_some_and(|(host, path)| !matches!(host, "." | "..") && !path.is_empty()),
            // Сетевые схемы, которые допускает Git в нашей конфигурации.
            "http" | "https" | "git" | "ssh" | "git+ssh" | "ssh+git" => {
                !address.is_empty() && !address.starts_with('/')
            }
            _ => false,
        };
        if valid {
            return Ok(value);
        }
        return Err("Некорректный адрес репозитория.".into());
    }
    // SCP-подобная запись user@host:path без схемы. Буква диска Windows
    // вида C:\path не считается хостом, а ./path и ../path отклоняются.
    let is_scp = value.split_once(':').is_some_and(|(host, path)| {
        !matches!(host, "" | "file")
            && !host.starts_with('.')
            && !host.contains(['/', '\\'])
            && !(host.len() == 1 && host.as_bytes()[0].is_ascii_alphabetic())
            && !path.is_empty()
    });
    if is_scp {
        return Ok(value);
    }
    Err(format!(
        "Укажите абсолютный путь или Git-адрес репозитория вместо «{value}»."
    ))
}

/// Получает теги удалённого репозитория через `git ls-remote`.
///
/// Результат отсортирован по убыванию версии (`--sort=-version:refname`),
/// поэтому первый тег считается самым новым. Аннотированные теги возвращают
/// идентификатор объекта тега, а не коммита.
pub fn remote_tags(repository: &str) -> Result<Vec<Tag>, String> {
    let output = run_git_with_timeout(
        &std::env::temp_dir(),
        &[
            "ls-remote",
            "--refs",
            "--tags",
            "--sort=-version:refname",
            "--",
            repository,
        ],
        TAG_QUERY_TIMEOUT,
    )?;
    let output = String::from_utf8_lossy(&output);
    // Каждая строка ls-remote имеет вид "<id>\trefs/tags/<name>".
    Ok(output
        .lines()
        .filter_map(|line| {
            let (id, reference) = line.split_once('\t')?;
            Some(Tag {
                name: reference.strip_prefix("refs/tags/")?.into(),
                object_id: id.into(),
            })
        })
        .collect())
}

/// Bare-репозиторий с одним загруженным тегом.
///
/// Если снимок не удалось сохранить в кэш, он живёт во временной папке и
/// удаляется вместе со значением структуры. Для кэшированных снимков поле
/// `_temporary` пустое, а `directory` указывает на постоянную папку кэша.
pub struct RepositorySnapshot {
    directory: PathBuf,
    _temporary: Option<TempDir>,
}

impl RepositorySnapshot {
    /// Возвращает снимок тега из кэша или загружает его заново.
    ///
    /// Сначала проверяется, что идентификатор тега корректен и соответствует
    /// формату объекта (SHA-1 или SHA-256). Готовый кэшированный снимок
    /// используется только при совпадении объекта служебной ссылки. Если
    /// `verify_cached_tag` включён, дополнительно проверяется, что тег на
    /// удалённом репозитории всё ещё указывает на тот же объект.
    pub fn fetch(
        repository: &str,
        tag: &Tag,
        cached: Option<&Path>,
        verify_cached_tag: bool,
    ) -> Result<Self, String> {
        // Формат объектов определяется длиной идентификатора, чтобы
        // корректно инициализировать bare-репозиторий SHA-256.
        let object_format = match tag.object_id.len() {
            40 => "--object-format=sha1",
            64 => "--object-format=sha256",
            _ => return Err("Некорректный идентификатор версии Git.".into()),
        };
        if !tag.object_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Некорректный идентификатор версии Git.".into());
        }
        let reference = format!("refs/tags/{}", tag.name);

        // Проверяем готовый снимок в кэше: папка должна существовать, а
        // служебная ссылка — указывать на нужный объект тега.
        if let Some(path) = cached.filter(|path| {
            path.is_dir()
                && run_git(path, &["rev-parse", "--verify", SNAPSHOT_REFERENCE])
                    .is_ok_and(|id| String::from_utf8_lossy(&id).trim() == tag.object_id)
        }) {
            if verify_cached_tag {
                let remote = run_git_with_timeout(
                    &std::env::temp_dir(),
                    &[
                        "ls-remote",
                        "--refs",
                        "--tags",
                        "--",
                        repository,
                        &reference,
                    ],
                    TAG_QUERY_TIMEOUT,
                );
                // Ошибку сети не принимаем за перемещение тега: снимок
                // остаётся доступным для офлайн-сборки.
                if remote.is_ok_and(|output| {
                    !String::from_utf8_lossy(&output).lines().any(|line| {
                        line.split_once('\t') == Some((tag.object_id.as_str(), reference.as_str()))
                    })
                }) {
                    return Err(moved_tag_message(tag));
                }
            }
            return Ok(Self {
                directory: path.to_owned(),
                _temporary: None,
            });
        }

        // Новый снимок создаётся рядом с кэшем, чтобы потом переименовать его
        // в постоянную папку без копирования. Если кэш выключен, используем
        // системную временную папку.
        let directory = cached
            .and_then(Path::parent)
            .and_then(|parent| {
                fs::create_dir_all(parent).ok()?;
                tempfile::tempdir_in(parent).ok()
            })
            .map_or_else(tempfile::tempdir, Ok)
            .map_err(|error| format!("Не удалось создать временную папку Git. {error}"))?;
        // Имя тега проверяем до создания ссылки, чтобы не передавать в Git
        // произвольный ref.
        run_git(directory.path(), &["check-ref-format", &reference])?;
        run_git(
            directory.path(),
            &["init", "--bare", "--quiet", "--template=", object_format],
        )?;
        let refspec = format!("{reference}:{SNAPSHOT_REFERENCE}");
        // Загружаем только один тег и только его коммит: глубина 1 и
        // отсутствие тегов не тянут всю историю репозитория.
        run_git_with_timeout(
            directory.path(),
            &[
                "fetch",
                "--quiet",
                "--depth=1",
                "--no-tags",
                "--no-write-fetch-head",
                "--",
                repository,
                &refspec,
            ],
            FETCH_TIMEOUT,
        )?;
        let fetched = run_git(directory.path(), &["rev-parse", SNAPSHOT_REFERENCE])?;
        if String::from_utf8_lossy(&fetched).trim() != tag.object_id {
            return Err(moved_tag_message(tag));
        }
        // Пытаемся перенести готовый снимок в кэш. Если папка кэша уже
        // занята или переименование не удалось, оставляем временную копию.
        if let Some(path) = cached.filter(|path| fs::rename(directory.path(), path).is_ok()) {
            let _ = directory.keep();
            return Ok(Self {
                directory: path.to_owned(),
                _temporary: None,
            });
        }
        Ok(Self {
            directory: directory.path().to_owned(),
            _temporary: Some(directory),
        })
    }

    /// Читает обычный файл из снимка с ограничением размера.
    ///
    /// Возвращает ошибку, если путь отсутствует, является не обычным файлом,
    /// превышает `limit` байт или содержит указатель Git LFS.
    pub fn read(&self, path: &str, limit: u64) -> Result<Vec<u8>, String> {
        let directory = &self.directory;
        let object = self.resolve_file_object(path)?;
        // Сначала узнаём размер, чтобы не читать в память слишком большой blob.
        let size = run_git(directory, &["cat-file", "-s", &object])?;
        let size = String::from_utf8_lossy(&size)
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("Не удалось определить размер файла «{path}»."))?;
        if size > limit {
            return Err(format!(
                "Файл «{path}» превышает допустимый размер ({limit} байт)."
            ));
        }
        let bytes = run_git(directory, &["cat-file", "blob", &object])?;
        reject_lfs_pointer(&bytes, path)?;
        Ok(bytes)
    }

    /// Копирует файл из снимка в указанный путь на диске.
    ///
    /// Содержимое blob направляется напрямую в файл, а затем проверяется
    /// начало файла на указатель Git LFS.
    pub fn copy_file(&self, path: &str, destination: &Path) -> Result<(), String> {
        let object = self.resolve_file_object(path)?;
        let file = File::create(destination).map_err(|error| {
            format!(
                "Не удалось создать файл «{}». {error}",
                destination.display()
            )
        })?;
        finish_git_command(
            git_command(&self.directory, &["cat-file", "blob", &object]).stdout(Stdio::from(file)),
        )?;
        // Проверяем только заголовок LFS-указателя, а не весь файл.
        let mut prefix = Vec::new();
        File::open(destination)
            .and_then(|file| {
                file.take(LFS_POINTER_HEADER.len() as u64)
                    .read_to_end(&mut prefix)
            })
            .map_err(|error| format!("Не удалось проверить сохранённый файл «{path}». {error}"))?;
        reject_lfs_pointer(&prefix, path)
    }

    /// Возвращает объект blob для обычного файла в снимке.
    ///
    /// Проверяется тип записи дерева: символические ссылки, подмодули и
    /// каталоги не считаются документами модуля. `:(literal)` отключает
    /// разбор спецсимволов пути, чтобы имена с `*` или двоеточием искались
    /// буквально.
    fn resolve_file_object(&self, path: &str) -> Result<String, String> {
        let literal_path = format!(":(literal){path}");
        let entry = run_git(
            &self.directory,
            &[
                "ls-tree",
                "--full-tree",
                SNAPSHOT_REFERENCE,
                "--",
                &literal_path,
            ],
        )?;
        if !entry.starts_with(b"100644 blob ") && !entry.starts_with(b"100755 blob ") {
            return Err(format!("В теге отсутствует обычный файл «{path}»."));
        }
        Ok(format!("{SNAPSHOT_REFERENCE}:{path}"))
    }
}

/// Формирует сообщение о том, что тег переместился на другой объект.
fn moved_tag_message(tag: &Tag) -> String {
    format!("Тег «{}» изменился. Обновите список версий.", tag.name)
}

/// Отклоняет файл, содержащий указатель Git LFS вместо содержимого.
///
/// Приложение читает только обычные blob-объекты Git и не запускает LFS.
fn reject_lfs_pointer(bytes: &[u8], path: &str) -> Result<(), String> {
    if bytes.starts_with(LFS_POINTER_HEADER) {
        return Err(format!(
            "Файл «{path}» хранится в Git LFS. Нужен обычный файл Git."
        ));
    }
    Ok(())
}

/// Создаёт команду Git с очищенным окружением.
///
/// Переменные окружения, которые могли бы перенаправить Git на другой
/// репозиторий или индекс, удаляются. Интерактивный ввод пароля отключён,
/// а список разрешённых протоколов ограничен.
fn git_command(directory: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file:git:http:https:ssh")
        .args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Не показываем консольное окно Git при работе из GUI-приложения.
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// Запускает Git без ограничения времени и возвращает stdout.
pub(crate) fn run_git(directory: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    finish_git_command(&mut git_command(directory, args))
}

/// Ожидает завершения команды Git и возвращает stdout при успехе.
fn finish_git_command(command: &mut Command) -> Result<Vec<u8>, String> {
    let output = command.output().map_err(git_start_error)?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(git_failure_message(&output.stderr))
}

/// Запускает Git с ограничением времени и возвращает stdout.
///
/// Вывод перенаправляется во временные файлы, а завершение опрашивается
/// через `try_wait`. Это позволяет остановить ожидание по таймауту, даже
/// если SSH или другой дочерний процесс Git удерживает открытый stdout.
fn run_git_with_timeout(
    directory: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let log_error = |error| format!("Не удалось прочитать вывод Git. {error}");
    let mut stdout = tempfile::tempfile().map_err(log_error)?;
    let mut stderr = tempfile::tempfile().map_err(log_error)?;
    // Временные файлы позволяют остановить ожидание, даже если SSH или другой
    // дочерний процесс Git удерживает открытый вывод после остановки команды.
    let mut child = git_command(directory, args)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().map_err(log_error)?)
        .stderr(stderr.try_clone().map_err(log_error)?)
        .spawn()
        .map_err(git_start_error)?;
    let started = Instant::now();
    loop {
        // Команда завершилась: читаем stdout при успехе или stderr при ошибке.
        if let Some(status) = child.try_wait().map_err(log_error)? {
            let mut output = Vec::new();
            let stream = if status.success() {
                &mut stdout
            } else {
                &mut stderr
            };
            stream
                .seek(SeekFrom::Start(0))
                .and_then(|_| stream.read_to_end(&mut output))
                .map_err(log_error)?;
            return if status.success() {
                Ok(output)
            } else {
                Err(git_failure_message(&output))
            };
        }
        // Таймаут: принудительно завершаем Git и его ожидающий процесс.
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "Git не ответил за {} с. Проверьте адрес и доступ к репозиторию.",
                timeout.as_secs()
            ));
        }
        // Небольшая пауза между проверками, чтобы не занимать процессор.
        thread::sleep(Duration::from_millis(20));
    }
}

/// Объясняет ошибку запуска процесса Git.
fn git_start_error(error: io::Error) -> String {
    if error.kind() == ErrorKind::NotFound {
        "Git не найден. Установите Git и добавьте его в PATH.".to_owned()
    } else {
        format!("Не удалось запустить Git. {error}")
    }
}

/// Формирует сообщение об ошибке из stderr завершившегося Git.
fn git_failure_message(stderr: &[u8]) -> String {
    let diagnostic = String::from_utf8_lossy(stderr);
    format!("Git завершился с ошибкой. {}", diagnostic.trim())
}
