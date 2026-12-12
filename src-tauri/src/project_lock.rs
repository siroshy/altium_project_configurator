use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockedModule {
    pub repository: String,
    pub tag: String,
    pub name: String,
    pub custom_name: Option<String>,
    pub original_name: String,
    // В ранних файлах формата 1 хеша нет. Для них используем исходный тег Git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

impl LockedModule {
    pub fn file_name(&self) -> &str {
        self.custom_name.as_deref().unwrap_or(&self.original_name)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLock<Modules = Vec<LockedModule>> {
    schema_version: u32,
    pub modules: Modules,
}

pub fn serialize(modules: &[LockedModule]) -> Result<Vec<u8>, serde_json::Error> {
    let mut json = serde_json::to_vec_pretty(&ProjectLock {
        schema_version: SCHEMA_VERSION,
        modules,
    })?;
    json.push(b'\n');
    Ok(json)
}

pub fn parse(path: &Path) -> Result<Option<(ProjectLock, Vec<u8>)>, String> {
    // Учитываем файл рядом с .PrjPcb. Символьная ссылка не считается файлом проекта.
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(format!("«{}» должен быть обычным файлом.", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "Не удалось проверить «{}». {error}",
                path.display()
            ))
        }
    }
    let bytes = fs::read(path)
        .map_err(|error| format!("Не удалось прочитать «{}». {error}", path.display()))?;
    let lock: ProjectLock = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Не удалось разобрать «{}». {error}", path.display()))?;
    if lock.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "«{}» использует неподдерживаемую версию формата ({}).",
            path.display(),
            lock.schema_version
        ));
    }
    Ok(Some((lock, bytes)))
}
