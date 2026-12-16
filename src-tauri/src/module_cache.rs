//! Локальный кэш тегов и снимков модулей.
//!
//! Кэш хранит список тегов репозитория и распакованные bare-снимки выбранных
//! тегов. Это позволяет собирать проект и смотреть предпросмотр, когда
//! удалённый репозиторий временно недоступен.

use crate::{
    git,
    storage::{sha256_hex, write_json},
};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Возвращает теги репозитория, используя кэш как запасной источник.
///
/// При успешном обращении к Git список обновляется в кэше. Если Git
/// недоступен и `refresh` равно `false`, возвращается последний сохранённый
/// список тегов. При `refresh == true` устаревшие данные не используются.
pub fn cached_tags(
    directory: Option<&Path>,
    repository: &str,
    refresh: bool,
) -> Result<Vec<git::Tag>, String> {
    // Имя файла кэша — хеш адреса репозитория: адрес может содержать
    // недопустимые для имени файла символы.
    let path = directory.map(|directory| {
        directory
            .join("tags")
            .join(sha256_hex(repository.as_bytes()))
            .with_extension("json")
    });
    match git::remote_tags(repository) {
        Ok(tags) => {
            // Ошибка записи кэша не должна ломать успешное чтение тегов.
            if let Some(path) = path {
                let _ = write_json(&path, &tags);
            }
            Ok(tags)
        }
        Err(error) if !refresh => path
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or(error),
        Err(error) => Err(error),
    }
}

/// Возвращает путь к кэшированному снимку конкретного тега.
///
/// Ключ включает репозиторий, имя тега и идентификатор объекта коммита:
/// принудительное перемещение тега на другой коммит не должно привести
/// к использованию старого снимка.
pub fn cached_snapshot_path(directory: &Path, repository: &str, tag: &git::Tag) -> PathBuf {
    let key = serde_json::to_vec(&(repository, &tag.name, &tag.object_id))
        .expect("snapshot cache key consists of strings");
    directory.join("snapshots").join(sha256_hex(&key))
}

/// Удаляет весь кэш модулей.
///
/// Отсутствие папки кэша считается успешной очисткой.
pub fn clear_cache(directory: &Path) -> Result<(), String> {
    match fs::remove_dir_all(directory) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Не удалось очистить кэш модулей. {error}")),
    }
}
