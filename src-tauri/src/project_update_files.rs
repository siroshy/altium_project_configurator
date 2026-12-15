use crate::storage::sha256_file;
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};

pub fn lock_project(path: &Path) -> Result<File, String> {
    if !path.is_absolute() {
        return Err("Для обновления откройте проект через диалог выбора файла.".into());
    }
    ensure_regular(path)?;
    let file = File::open(path)
        .map_err(|error| format!("Не удалось открыть «{}». {error}", path.display()))?;
    // Блокируем .PrjPcb на время публикации. Этот файл остаётся на месте,
    // поэтому другие экземпляры приложения используют ту же блокировку.
    file.try_lock()
        .map_err(|error| format!("Не удалось заблокировать «{}». {error}", path.display()))?;
    Ok(file)
}

pub fn read_locked_project(file: &mut File) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("Не удалось перечитать .PrjPcb. {error}"))?;
    Ok(bytes)
}

fn ensure_regular(path: &Path) -> Result<fs::Metadata, String> {
    let metadata = path
        .symlink_metadata()
        .map_err(|error| format!("Не удалось проверить «{}». {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("«{}» должен быть обычным файлом.", path.display()));
    }
    Ok(metadata)
}

pub fn file_hash(path: &Path) -> Result<String, String> {
    ensure_regular(path)?;
    sha256_file(path)
        .map_err(|error| format!("Не удалось вычислить хеш «{}». {error}", path.display()))
}

pub fn stage(directory: &Path) -> Result<TempDir, String> {
    tempfile::Builder::new()
        .prefix(".altium-update-")
        .tempdir_in(directory)
        .map_err(|error| format!("Не удалось подготовить файлы обновления. {error}"))
}

pub struct Replacement {
    target: PathBuf,
    expected_hash: String,
    original: NamedTempFile,
    replacement: NamedTempFile,
    backup: bool,
}

impl Replacement {
    pub fn prepare(
        stage: &Path,
        target: PathBuf,
        expected_hash: String,
        backup: bool,
        write: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<Self, String> {
        let metadata = ensure_regular(&target)?;
        let original = temporary_file(stage)?;
        copy(&target, original.path())?;
        if file_hash(original.path())? != expected_hash {
            return Err(file_changed(&target));
        }
        let replacement = temporary_file(stage)?;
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

    pub fn hash(&self) -> Result<String, String> {
        file_hash(self.replacement.path())
    }
}

pub fn publish(stage: TempDir, replacements: Vec<Replacement>) -> Result<(), String> {
    let mut backups = Vec::new();
    for replacement in replacements.iter().filter(|replacement| replacement.backup) {
        match create_backup(stage.path(), replacement) {
            Ok(path) => backups.push(path),
            Err(error) => return Err(remove_backups(error, backups)),
        }
    }

    let mut applied = Vec::new();
    for replacement in replacements {
        // Сверяем содержимое непосредственно перед каждой заменой, включая
        // lock. Копирование .back могло занять время после подготовки файлов.
        let current = file_hash(&replacement.target).and_then(|current| {
            if current == replacement.expected_hash {
                Ok(())
            } else {
                Err(file_changed(&replacement.target))
            }
        });
        if let Err(error) = current {
            return Err(rollback(stage, applied, backups, error));
        }
        // Каждый файл заменяется целиком. Если замена прервалась, возвращаем
        // уже опубликованные файлы из подготовленных копий в обратном порядке.
        if let Err(error) = replacement.replacement.persist(&replacement.target) {
            let error = format!(
                "Не удалось заменить «{}». {}",
                replacement.target.display(),
                error.error
            );
            return Err(rollback(stage, applied, backups, error));
        }
        applied.push((replacement.target, replacement.original));
    }
    Ok(())
}

fn create_backup(stage: &Path, replacement: &Replacement) -> Result<PathBuf, String> {
    let mut temporary = temporary_file(stage)?;
    copy(replacement.original.path(), temporary.path())?;
    temporary.as_file().sync_all().map_err(|error| {
        format!(
            "Не удалось сохранить копию «{}». {error}",
            replacement.target.display()
        )
    })?;
    for index in 0.. {
        let mut name = OsString::from(replacement.target.as_os_str());
        if index != 0 {
            name.push(format!(".{index}"));
        }
        name.push(".back");
        let backup = PathBuf::from(name);
        match temporary.persist_noclobber(&backup) {
            Ok(_) => return Ok(backup),
            Err(error) if error.error.kind() == ErrorKind::AlreadyExists => temporary = error.file,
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

fn rollback(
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
        remove_backups(error, backups)
    }
}

fn remove_backups(mut error: String, backups: Vec<PathBuf>) -> String {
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

fn temporary_file(directory: &Path) -> Result<NamedTempFile, String> {
    NamedTempFile::new_in(directory)
        .map_err(|error| format!("Не удалось создать временный файл обновления. {error}"))
}

fn copy(source: &Path, destination: &Path) -> Result<(), String> {
    fs::copy(source, destination)
        .map(|_| ())
        .map_err(|error| file_error(source, error))
}

fn file_error(path: &Path, error: io::Error) -> String {
    format!("Не удалось скопировать «{}». {error}", path.display())
}

fn file_changed(path: &Path) -> String {
    format!(
        "«{}» изменился после проверки. Проверьте обновления ещё раз.",
        path.display()
    )
}
