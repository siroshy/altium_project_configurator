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

const SNAPSHOT_REF: &str = "refs/tags/configurator-snapshot";
const LFS_HEADER: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";
const TAG_QUERY_TIMEOUT: Duration = Duration::from_secs(20);
const FETCH_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub name: String,
    pub object_id: String,
}

pub fn repository_address(value: &str) -> Result<&str, String> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) || value.contains("::") {
        return Err("Некорректный адрес репозитория.".into());
    }

    if Path::new(value).is_absolute() {
        return Ok(value);
    }
    if let Some((scheme, address)) = value.split_once("://") {
        let valid = match scheme {
            "file" => address
                .split_once('/')
                .is_some_and(|(host, path)| !matches!(host, "." | "..") && !path.is_empty()),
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

pub fn tags(repository: &str) -> Result<Vec<Tag>, String> {
    let output = git_with_timeout(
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

pub struct Snapshot {
    directory: PathBuf,
    _temporary: Option<TempDir>,
}

impl Snapshot {
    pub fn fetch(
        repository: &str,
        tag: &Tag,
        cached: Option<&Path>,
        verify_cached_tag: bool,
    ) -> Result<Self, String> {
        let object_format = match tag.object_id.len() {
            40 => "--object-format=sha1",
            64 => "--object-format=sha256",
            _ => return Err("Некорректный идентификатор версии Git.".into()),
        };
        if !tag.object_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Некорректный идентификатор версии Git.".into());
        }
        let reference = format!("refs/tags/{}", tag.name);
        if let Some(path) = cached.filter(|path| {
            path.is_dir()
                && git(path, &["rev-parse", "--verify", SNAPSHOT_REF])
                    .is_ok_and(|id| String::from_utf8_lossy(&id).trim() == tag.object_id)
        }) {
            if verify_cached_tag {
                let remote = git_with_timeout(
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
                if remote.is_ok_and(|output| {
                    !String::from_utf8_lossy(&output).lines().any(|line| {
                        line.split_once('\t') == Some((tag.object_id.as_str(), reference.as_str()))
                    })
                }) {
                    return Err(moved_tag(tag));
                }
            }
            return Ok(Self {
                directory: path.to_owned(),
                _temporary: None,
            });
        }

        let directory = cached
            .and_then(Path::parent)
            .and_then(|parent| {
                fs::create_dir_all(parent).ok()?;
                tempfile::tempdir_in(parent).ok()
            })
            .map_or_else(tempfile::tempdir, Ok)
            .map_err(|error| format!("Не удалось создать временную папку Git. {error}"))?;
        git(directory.path(), &["check-ref-format", &reference])?;
        git(
            directory.path(),
            &["init", "--bare", "--quiet", "--template=", object_format],
        )?;
        let refspec = format!("{reference}:{SNAPSHOT_REF}");
        git_with_timeout(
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
        let fetched = git(directory.path(), &["rev-parse", SNAPSHOT_REF])?;
        if String::from_utf8_lossy(&fetched).trim() != tag.object_id {
            return Err(moved_tag(tag));
        }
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

    pub fn read(&self, path: &str, limit: u64) -> Result<Vec<u8>, String> {
        let directory = &self.directory;
        let object = self.file_object(path)?;
        let size = git(directory, &["cat-file", "-s", &object])?;
        let size = String::from_utf8_lossy(&size)
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("Не удалось определить размер файла «{path}»."))?;
        if size > limit {
            return Err(format!(
                "Файл «{path}» превышает допустимый размер ({limit} байт)."
            ));
        }
        let bytes = git(directory, &["cat-file", "blob", &object])?;
        check_lfs(&bytes, path)?;
        Ok(bytes)
    }

    pub fn copy_file(&self, path: &str, destination: &Path) -> Result<(), String> {
        let object = self.file_object(path)?;
        let file = File::create(destination).map_err(|error| {
            format!(
                "Не удалось создать файл «{}». {error}",
                destination.display()
            )
        })?;
        git_output(
            command(&self.directory, &["cat-file", "blob", &object]).stdout(Stdio::from(file)),
        )?;
        let mut prefix = Vec::new();
        File::open(destination)
            .and_then(|file| file.take(LFS_HEADER.len() as u64).read_to_end(&mut prefix))
            .map_err(|error| format!("Не удалось проверить сохранённый файл «{path}». {error}"))?;
        check_lfs(&prefix, path)
    }

    fn file_object(&self, path: &str) -> Result<String, String> {
        let literal_path = format!(":(literal){path}");
        let entry = git(
            &self.directory,
            &["ls-tree", "--full-tree", SNAPSHOT_REF, "--", &literal_path],
        )?;
        if !entry.starts_with(b"100644 blob ") && !entry.starts_with(b"100755 blob ") {
            return Err(format!("В теге отсутствует обычный файл «{path}»."));
        }
        Ok(format!("{SNAPSHOT_REF}:{path}"))
    }
}

fn moved_tag(tag: &Tag) -> String {
    format!("Тег «{}» изменился. Обновите список версий.", tag.name)
}

fn check_lfs(bytes: &[u8], path: &str) -> Result<(), String> {
    if bytes.starts_with(LFS_HEADER) {
        return Err(format!(
            "Файл «{path}» хранится в Git LFS. Нужен обычный файл Git."
        ));
    }
    Ok(())
}

fn command(directory: &Path, args: &[&str]) -> Command {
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
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

pub(crate) fn git(directory: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_output(&mut command(directory, args))
}

fn git_output(command: &mut Command) -> Result<Vec<u8>, String> {
    let output = command.output().map_err(start_error)?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(git_error(&output.stderr))
}

fn git_with_timeout(directory: &Path, args: &[&str], timeout: Duration) -> Result<Vec<u8>, String> {
    let log_error = |error| format!("Не удалось прочитать вывод Git. {error}");
    let mut stdout = tempfile::tempfile().map_err(log_error)?;
    let mut stderr = tempfile::tempfile().map_err(log_error)?;
    // Временные файлы позволяют остановить ожидание, даже если SSH или другой
    // дочерний процесс Git удерживает открытый вывод после остановки команды.
    let mut child = command(directory, args)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone().map_err(log_error)?)
        .stderr(stderr.try_clone().map_err(log_error)?)
        .spawn()
        .map_err(start_error)?;
    let started = Instant::now();
    loop {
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
                Err(git_error(&output))
            };
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "Git не ответил за {} с. Проверьте адрес и доступ к репозиторию.",
                timeout.as_secs()
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn start_error(error: io::Error) -> String {
    if error.kind() == ErrorKind::NotFound {
        "Git не найден. Установите Git и добавьте его в PATH.".to_owned()
    } else {
        format!("Не удалось запустить Git. {error}")
    }
}

fn git_error(stderr: &[u8]) -> String {
    let diagnostic = String::from_utf8_lossy(stderr);
    format!("Git завершился с ошибкой. {}", diagnostic.trim())
}
