//! Формат `.apclock` — журнала состава проекта.
//!
//! Файл хранится рядом с `.PrjPcb` и содержит JSON с версией схемы и
//! списком модулей. Для каждого модуля фиксируются источник, тег, имя
//! документа и SHA-256 скопированного файла, чтобы позже можно было
//! проверить целостность и обновить модуль.

use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

/// Текущая версия формата `.apclock`.
const SCHEMA_VERSION: u32 = 1;

/// Запись о модуле, включённом в проект.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockedModule {
    /// Git-адрес или абсолютный путь к репозиторию модуля.
    pub repository: String,
    /// Имя установленного тега.
    pub tag: String,
    /// Название модуля из `metadata/module.json` установленного тега.
    pub name: String,
    /// Имя файла в проекте, заданное пользователем при сборке.
    pub custom_name: Option<String>,
    /// Имя исходного документа внутри тега репозитория.
    pub original_name: String,
    /// SHA-256 содержимого исходного документа.
    ///
    /// В ранних файлах формата 1 хеша нет. Для них используется исходный
    /// документ из установленного тега Git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

impl LockedModule {
    /// Возвращает имя документа внутри папки проекта.
    ///
    /// Если пользователь переименовал файл при сборке, используется
    /// пользовательское имя, иначе — исходное имя из тега.
    pub fn output_file_name(&self) -> &str {
        self.custom_name.as_deref().unwrap_or(&self.original_name)
    }
}

/// Содержимое файла `.apclock`.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLock<Modules = Vec<LockedModule>> {
    /// Версия формата файла.
    schema_version: u32,
    /// Список модулей в порядке их подключения к проекту.
    pub modules: Modules,
}

/// Сериализует состав проекта в JSON для записи в `.apclock`.
///
/// Возвращает отформатированный JSON с завершающим переводом строки.
pub fn serialize_project_lock(modules: &[LockedModule]) -> Result<Vec<u8>, serde_json::Error> {
    let mut json = serde_json::to_vec_pretty(&ProjectLock {
        schema_version: SCHEMA_VERSION,
        modules,
    })?;
    json.push(b'\n');
    Ok(json)
}

/// Читает и проверяет файл `.apclock`.
///
/// Возвращает `None`, если файл отсутствует. Для существующего файла
/// возвращаются разобранная структура и исходные байты: они понадобятся
/// для сверки хеша перед обновлением проекта.
pub fn read_project_lock(path: &Path) -> Result<Option<(ProjectLock, Vec<u8>)>, String> {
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
    // Версии формата несовместимы между собой, поэтому чужие данные
    // нельзя молча интерпретировать текущими правилами.
    if lock.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "«{}» использует неподдерживаемую версию формата ({}).",
            path.display(),
            lock.schema_version
        ));
    }
    Ok(Some((lock, bytes)))
}
