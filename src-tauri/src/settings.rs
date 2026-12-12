use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{self, ErrorKind},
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

#[derive(Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UserSettings {
    theme: Theme,
    accent: String,
    project_directory: Option<PathBuf>,
    catalogs: Vec<String>,
    cache_modules: bool,
    project_defaults: HashMap<String, String>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            accent: "#a6f1b6".into(),
            project_directory: None,
            catalogs: Vec::new(),
            cache_modules: false,
            project_defaults: HashMap::new(),
        }
    }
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
        if self.accent.len() != 7
            || !self.accent.starts_with('#')
            || !self.accent.as_bytes()[1..]
                .iter()
                .all(u8::is_ascii_hexdigit)
        {
            return Err("Укажите акцентный цвет в формате #RRGGBB.".into());
        }
        if self
            .project_directory
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err("Укажите абсолютный путь к папке проектов.".into());
        }
        crate::project::validate_defaults(&self.project_defaults)?;
        write_json(directory.join("settings.json").as_path(), self)
            .map_err(|error| format!("Не удалось сохранить настройки. {error}"))
    }
}

pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let directory = path.parent().expect("JSON file path must have a parent");
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(temporary.as_file_mut(), value)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}
