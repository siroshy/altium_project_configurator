use crate::{
    appearance::{is_hex_color, AppearanceSettings},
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

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UserSettings {
    theme: Theme,
    #[serde(skip_serializing_if = "Option::is_none")]
    appearance: Option<AppearanceSettings>,
    // Акцент из старых настроек читается при первом открытии и переносится при сохранении.
    #[serde(skip_serializing_if = "Option::is_none")]
    accent: Option<String>,
    project_directory: Option<PathBuf>,
    pub catalogs: Vec<String>,
    cache_modules: bool,
    #[serde(deserialize_with = "deserialize_project_defaults")]
    project_defaults: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    git: Option<GitSettings>,
}

fn deserialize_project_defaults<'de, D>(
    deserializer: D,
) -> Result<HashMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut defaults = HashMap::deserialize(deserializer)?;
    // Удаляем устаревшие подстановки и при чтении файла, и при получении настроек из интерфейса.
    // Файл на диске переписывается только при явном сохранении настроек.
    project::remove_project_specific_defaults(&mut defaults);
    Ok(defaults)
}

impl UserSettings {
    pub fn load(directory: &Path) -> Result<Self, String> {
        let contents = match fs::read(directory.join("settings.json")) {
            Ok(contents) => contents,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(format!("Не удалось прочитать настройки. {error}")),
        };
        serde_json::from_slice(&contents)
            .map_err(|error| format!("Проверьте файл настроек. {error}"))
    }

    pub fn save(&self, directory: &Path) -> Result<(), String> {
        if self
            .accent
            .as_deref()
            .is_some_and(|color| !is_hex_color(color))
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
        project::validate_defaults(&self.project_defaults)?;
        write_json(directory.join("settings.json").as_path(), self)
            .map_err(|error| format!("Не удалось сохранить настройки. {error}"))
    }
}
