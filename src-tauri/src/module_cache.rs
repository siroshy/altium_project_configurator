use crate::{git, settings::write_json};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub fn tags(
    directory: Option<&Path>,
    repository: &str,
    refresh: bool,
) -> Result<Vec<git::Tag>, String> {
    let path = directory.map(|directory| {
        directory
            .join("tags")
            .join(cache_key(repository.as_bytes()))
            .with_extension("json")
    });
    match git::tags(repository) {
        Ok(tags) => {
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

pub fn snapshot_path(directory: &Path, repository: &str, tag: &git::Tag) -> PathBuf {
    let key = serde_json::to_vec(&(repository, &tag.name, &tag.object_id))
        .expect("snapshot cache key consists of strings");
    directory.join("snapshots").join(cache_key(&key))
}

fn cache_key(value: &[u8]) -> String {
    let mut key = String::with_capacity(64);
    for byte in Sha256::digest(value) {
        write!(key, "{byte:02x}").expect("writing to a String cannot fail");
    }
    key
}

pub fn clear(directory: &Path) -> Result<(), String> {
    match fs::remove_dir_all(directory) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Не удалось очистить кэш модулей. {error}")),
    }
}
