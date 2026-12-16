//! Пользовательские настройки в `~/.altium_pc/settings.json`.

use crate::{
    appearance::{is_hex_color_code, AppearanceSettings},
    git_settings::GitSettings,
    project,
    storage::write_json,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Выбранная пользователем тема интерфейса.
#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Тёмная тема.
    #[default]
    Dark,
    /// Светлая тема.
    Light,
    /// Тема, совпадающая с настройкой операционной системы.
    System,
}

/// Настройки пользователя, сохраняемые на диск.
#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UserSettings {
    /// Выбранная тема интерфейса.
    theme: Theme,
    /// Пресет и цветовые переопределения темы.
    #[serde(skip_serializing_if = "Option::is_none")]
    appearance: Option<AppearanceSettings>,
    /// Акцент из старых настроек.
    ///
    /// Читается при первом открытии и переносится в [`AppearanceSettings`]
    /// при сохранении, после чего поле больше не записывается.
    #[serde(skip_serializing_if = "Option::is_none")]
    accent: Option<String>,
    /// Папка проектов Altium по умолчанию.
    project_directory: Option<PathBuf>,
    /// Идентификаторы подключённых каталогов.
    pub catalogs: Vec<String>,
    /// Разрешает использовать локальный кэш модулей.
    cache_modules: bool,
    /// Значения по умолчанию для полей формы проекта.
    #[serde(deserialize_with = "deserialize_project_defaults")]
    project_defaults: HashMap<String, String>,
    /// Настройки инициализации Git для нового проекта.
    #[serde(skip_serializing_if = "Option::is_none")]
    git: Option<GitSettings>,
}

/// Читает значения полей проекта, удаляя устаревшие подстановки.
///
/// Очистка выполняется и при чтении файла, и при получении настроек из
/// интерфейса. Сам файл на диске переписывается только при явном сохранении
/// настроек.
fn deserialize_project_defaults<'de, D>(
    deserializer: D,
) -> Result<HashMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut defaults = HashMap::deserialize(deserializer)?;
    project::remove_project_specific_defaults(&mut defaults);
    Ok(defaults)
}

impl UserSettings {
    /// Загружает настройки из `settings.json` в указанной папке.
    ///
    /// Если файла ещё нет, возвращаются встроенные значения по умолчанию.
    pub fn load(directory: &Path) -> Result<Self, String> {
        let contents = match fs::read(directory.join("settings.json")) {
            Ok(contents) => contents,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(format!("Не удалось прочитать настройки. {error}")),
        };
        serde_json::from_slice(&contents)
            .map_err(|error| format!("Проверьте файл настроек. {error}"))
    }

    /// Проверяет и сохраняет настройки в `settings.json`.
    ///
    /// Сначала проверяются акцент, цвета темы, путь к папке проектов и
    /// значения полей. При ошибке существующий файл настроек не меняется.
    pub fn save(&self, directory: &Path) -> Result<(), String> {
        // Старый акцент мог остаться в файле, если пользователь обновлял
        // приложение с прежней версией настроек.
        if self
            .accent
            .as_deref()
            .is_some_and(|color| !is_hex_color_code(color))
        {
            return Err("Укажите акцентный цвет в формате #RRGGBB.".into());
        }
        if let Some(appearance) = &self.appearance {
            appearance.validate()?;
        }
        if self
            .project_directory
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err("Укажите абсолютный путь к папке проектов.".into());
        }
        project::validate_project_defaults(&self.project_defaults)?;
        write_json(directory.join("settings.json").as_path(), self)
            .map_err(|error| format!("Не удалось сохранить настройки. {error}"))
    }
}
