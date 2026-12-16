//! Транзакционная замена файлов проекта при обновлении модулей.
//!
//! Перед публикацией исходные файлы копируются во временную папку, а новые
//! версии готовятся отдельными временными файлами. Затем каждый файл
//! проверяется по SHA-256 и заменяется целиком. При ошибке уже заменённые
//! файлы восстанавливаются из подготовленных копий.

use crate::storage::sha256_file;
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};

/// Блокирует файл `.PrjPcb` и возвращает открытый файл-сторож.
///
/// Блокировка остаётся активной, пока жив возвращённый [`File`]. Файл
/// проекта не заменяется, поэтому другие экземпляры приложения используют
/// ту же блокировку для проверки и публикации изменений.
pub fn lock_project_file(path: &Path) -> Result<File, String> {
    if !path.is_absolute() {
        return Err("Для обновления откройте проект через диалог выбора файла.".into());
    }
    ensure_regular_file(path)?;
    let file = File::open(path)
        .map_err(|error| format!("Не удалось открыть «{}». {error}", path.display()))?;
    // Блокируем .PrjPcb на время публикации. Этот файл остаётся на месте,
    // поэтому другие экземпляры приложения используют ту же блокировку.
    file.try_lock()
        .map_err(|error| format!("Не удалось заблокировать «{}». {error}", path.display()))?;
    Ok(file)
}

/// Перечитывает содержимое уже заблокированного `.PrjPcb`.
pub fn read_project_file(file: &mut File) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("Не удалось перечитать .PrjPcb. {error}"))?;
    Ok(bytes)
}

/// Проверяет, что путь указывает на обычный файл, а не на ссылку или папку.
///
/// Используется `symlink_metadata`, чтобы не следовать по символической
/// ссылке и не заменить файл за её пределами.
fn ensure_regular_file(path: &Path) -> Result<fs::Metadata, String> {
    let metadata = path
        .symlink_metadata()
        .map_err(|error| format!("Не удалось проверить «{}». {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("«{}» должен быть обычным файлом.", path.display()));
    }
    Ok(metadata)
}

/// Вычисляет SHA-256 обычного файла с проверкой его типа.
pub fn regular_file_hash(path: &Path) -> Result<String, String> {
    ensure_regular_file(path)?;
    sha256_file(path)
        .map_err(|error| format!("Не удалось вычислить хеш «{}». {error}", path.display()))
}

/// Создаёт временную папку для подготовки обновления рядом с проектом.
///
/// Папка должна находиться на том же носителе, что и заменяемые файлы,
/// чтобы переименование временных файлов было атомарным.
pub fn create_update_stage(directory: &Path) -> Result<TempDir, String> {
    tempfile::Builder::new()
        .prefix(".altium-update-")
        .tempdir_in(directory)
        .map_err(|error| format!("Не удалось подготовить файлы обновления. {error}"))
}

/// Подготовленная замена одного файла проекта.
pub struct Replacement {
    /// Заменяемый файл в папке проекта.
    target: PathBuf,
    /// Ожидаемый SHA-256 файла до замены.
    expected_hash: String,
    /// Временная копия исходного файла для отката.
    original: NamedTempFile,
    /// Временный файл с новой версией документа.
    replacement: NamedTempFile,
    /// Нужно ли создавать резервную копию `.back` при публикации.
    backup: bool,
}

impl Replacement {
    /// Готовит замену файла, не изменяя его на диске.
    ///
    /// Исходный файл копируется во временную папку и сверяется с
    /// `expected_hash`. Новая версия записывается замыканием `write` в
    /// отдельный временный файл, после чего получает права исходного и
    /// синхронизируется с диском.
    pub fn prepare(
        stage: &Path,
        target: PathBuf,
        expected_hash: String,
        backup: bool,
        write: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<Self, String> {
        let metadata = ensure_regular_file(&target)?;
        // Сначала сохраняем исходник: он понадобится и для сверки хеша,
        // и для отката после неудачной публикации.
        let original = temporary_update_file(stage)?;
        copy_file(&target, original.path())?;
        if regular_file_hash(original.path())? != expected_hash {
            return Err(file_changed_message(&target));
        }
        // Готовим новую версию во временном файле, чтобы не трогать
        // целевой документ до общей проверки перед публикацией.
        let replacement = temporary_update_file(stage)?;
        write(replacement.path())?;
        replacement
            .as_file()
            .set_permissions(metadata.permissions())
            .and_then(|_| replacement.as_file().sync_all())
            .map_err(|error| {
                format!(
                    "Не удалось подготовить замену «{}». {error}",
                    target.display()
                )
            })?;
        Ok(Self {
            target,
            expected_hash,
            original,
            replacement,
            backup,
        })
    }

    /// Вычисляет SHA-256 новой версии документа.
    pub fn replacement_hash(&self) -> Result<String, String> {
        regular_file_hash(self.replacement.path())
    }
}

/// Публикует подготовленные замены и при необходимости создаёт `.back`.
///
/// Сначала создаются все резервные копии, затем файлы заменяются по очереди
/// с повторной проверкой хеша. При ошибке созданные копии удаляются, а уже
/// заменённые документы восстанавливаются из исходных временных копий.
pub fn publish_replacements(stage: TempDir, replacements: Vec<Replacement>) -> Result<(), String> {
    // Резервные копии создаём до замен, чтобы их ошибка не оставила
    // проект частично обновлённым.
    let mut backups = Vec::new();
    for replacement in replacements.iter().filter(|replacement| replacement.backup) {
        match create_backup_copy(stage.path(), replacement) {
            Ok(path) => backups.push(path),
            Err(error) => return Err(remove_backup_copies(error, backups)),
        }
    }

    let mut applied = Vec::new();
    for replacement in replacements {
        // Сверяем содержимое непосредственно перед каждой заменой, включая
        // lock. Копирование .back могло занять время после подготовки файлов.
        let current = regular_file_hash(&replacement.target).and_then(|current| {
            if current == replacement.expected_hash {
                Ok(())
            } else {
                Err(file_changed_message(&replacement.target))
            }
        });
        if let Err(error) = current {
            return Err(rollback_replacements(stage, applied, backups, error));
        }
        // Каждый файл заменяется целиком. Если замена прервалась, возвращаем
        // уже опубликованные файлы из подготовленных копий в обратном порядке.
        if let Err(error) = replacement.replacement.persist(&replacement.target) {
            let error = format!(
                "Не удалось заменить «{}». {}",
                replacement.target.display(),
                error.error
            );
            return Err(rollback_replacements(stage, applied, backups, error));
        }
        applied.push((replacement.target, replacement.original));
    }
    Ok(())
}

/// Создаёт резервную копию исходного файла с именем `*.back`.
///
/// Если файл с таким именем уже существует, используется следующий свободный
/// номер: `*.1.back`, `*.2.back` и так далее. Имя занимается атомарно через
/// `persist_noclobber`, чтобы не перезаписать чужую копию.
fn create_backup_copy(stage: &Path, replacement: &Replacement) -> Result<PathBuf, String> {
    let mut temporary = temporary_update_file(stage)?;
    copy_file(replacement.original.path(), temporary.path())?;
    temporary.as_file().sync_all().map_err(|error| {
        format!(
            "Не удалось сохранить копию «{}». {error}",
            replacement.target.display()
        )
    })?;
    for index in 0.. {
        // Первая копия получает суффикс .back, следующие — .1.back, .2.back.
        let mut name = OsString::from(replacement.target.as_os_str());
        if index != 0 {
            name.push(format!(".{index}"));
        }
        name.push(".back");
        let backup = PathBuf::from(name);
        match temporary.persist_noclobber(&backup) {
            Ok(_) => return Ok(backup),
            Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
                // Имя занято, пробуем следующий номер с тем же временным файлом.
                temporary = error.file;
            }
            Err(error) => {
                return Err(format!(
                    "Не удалось создать «{}». {}",
                    backup.display(),
                    error.error
                ))
            }
        }
    }
    unreachable!()
}

/// Откатывает уже применённые замены и удаляет созданные резервные копии.
///
/// Исходные файлы восстанавливаются в обратном порядке. Если восстановить
/// хотя бы один файл не удалось, временная папка сохраняется на диске,
/// чтобы пользователь не потерял единственную копию данных.
fn rollback_replacements(
    stage: TempDir,
    applied: Vec<(PathBuf, NamedTempFile)>,
    backups: Vec<PathBuf>,
    mut error: String,
) -> String {
    let mut recovery_needed = false;
    for (target, original) in applied.into_iter().rev() {
        if let Err(restore) = original.persist(&target) {
            recovery_needed = true;
            error.push_str(&format!(
                " Не удалось восстановить «{}». {}",
                target.display(),
                restore.error
            ));
            // Сохраняем временный файл с исходником, если его не удалось
            // вернуть на место, и сообщаем путь пользователю.
            if let Ok((_, copy)) = restore.file.keep() {
                error.push_str(&format!(
                    " Исходная копия находится в «{}».",
                    copy.display()
                ));
            }
        }
    }
    if recovery_needed {
        // В случае ошибки восстановления оставляем доступные копии на диске.
        let _ = stage.keep();
        error
    } else {
        remove_backup_copies(error, backups)
    }
}

/// Удаляет созданные при публикации резервные копии.
///
/// Ошибки удаления дописываются к исходному сообщению об ошибке, чтобы
/// пользователь знал о оставшихся файлах `.back`.
fn remove_backup_copies(mut error: String, backups: Vec<PathBuf>) -> String {
    for backup in backups {
        if let Err(remove_error) = fs::remove_file(&backup) {
            error.push_str(&format!(
                " Не удалось удалить созданную копию «{}». {remove_error}",
                backup.display()
            ));
        }
    }
    error
}

/// Создаёт временный файл внутри папки подготовки обновления.
fn temporary_update_file(directory: &Path) -> Result<NamedTempFile, String> {
    NamedTempFile::new_in(directory)
        .map_err(|error| format!("Не удалось создать временный файл обновления. {error}"))
}

/// Копирует файл и преобразует ошибку в понятное сообщение.
fn copy_file(source: &Path, destination: &Path) -> Result<(), String> {
    fs::copy(source, destination)
        .map(|_| ())
        .map_err(|error| copy_error(source, error))
}

/// Формирует сообщение об ошибке копирования файла.
fn copy_error(path: &Path, error: io::Error) -> String {
    format!("Не удалось скопировать «{}». {error}", path.display())
}

/// Формирует сообщение о том, что файл изменился после проверки.
fn file_changed_message(path: &Path) -> String {
    format!(
        "«{}» изменился после проверки. Проверьте обновления ещё раз.",
        path.display()
    )
}
