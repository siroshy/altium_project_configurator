use crate::{
    catalog::{Catalog, CatalogImport},
    settings::UserSettings,
    storage::write_file,
};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

// В старых настройках кнопка подключения платы сохраняла URL, а позже — хеш
// сгенерированного JSON. Удаляем только эти записи, оставляя пользовательские каталоги.
const REMOVED_STANDARD_BOARD_IDS: [&str; 2] = [
    "https://git.nau-ra.local/oreu/projectbase-electronics/altium-modules/pcb-modules/default-pcb.git",
    "75d49d6de941b2d61e2649ebb7ac1e13f40aafbb0886331894dedf8cc6f5cb02",
];

#[derive(Serialize)]
pub struct WorkspaceSettings {
    settings: UserSettings,
    catalogs: Vec<Catalog>,
}

impl WorkspaceSettings {
    pub fn load(directory: &Path) -> Result<Self, String> {
        let mut settings = UserSettings::load(directory)?;
        let mut ids = Vec::new();
        let mut catalogs = Vec::new();
        let mut imports = HashMap::new();
        for id in &settings.catalogs {
            if REMOVED_STANDARD_BOARD_IDS.contains(&id.as_str()) {
                continue;
            }
            let catalog = if stored_id(id) {
                read_stored(directory, id).unwrap_or_else(|error| {
                    Catalog::unavailable(id, "Недоступный каталог".into(), error)
                })
            } else {
                match read_legacy(id) {
                    Ok(import) => {
                        imports.insert(import.catalog.id.clone(), import.contents);
                        import.catalog
                    }
                    Err(error) => {
                        let name = Path::new(id)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        Catalog::unavailable(id, name, error)
                    }
                }
            };
            if !ids.contains(&catalog.id) {
                ids.push(catalog.id.clone());
                catalogs.push(catalog);
            }
        }
        if ids != settings.catalogs {
            let previous = std::mem::replace(&mut settings.catalogs, ids);
            save_changes(directory, &previous, &settings, &imports)?;
        }
        Ok(Self { settings, catalogs })
    }

    pub fn save(
        directory: &Path,
        settings: &UserSettings,
        contents: Vec<String>,
    ) -> Result<(), String> {
        let previous = UserSettings::load(directory).unwrap_or_default();
        let imports = contents
            .into_iter()
            .map(|contents| {
                let import = CatalogImport::from_contents(contents)?;
                Ok((import.catalog.id, import.contents))
            })
            .collect::<Result<HashMap<_, _>, String>>()?;
        save_changes(directory, &previous.catalogs, settings, &imports)
    }
}

fn stored_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn catalog_path(directory: &Path, id: &str) -> PathBuf {
    directory.join("catalogs").join(format!("{id}.json"))
}

fn read_stored(directory: &Path, id: &str) -> Result<Catalog, String> {
    let contents = fs::read_to_string(catalog_path(directory, id))
        .map_err(|error| format!("Не удалось прочитать сохранённый каталог. {error}"))?;
    let catalog = CatalogImport::from_contents(contents)?.catalog;
    if catalog.id != id {
        return Err("Сохранённый JSON изменился. Подключите каталог заново.".into());
    }
    Ok(catalog)
}

fn read_legacy(id: &str) -> Result<CatalogImport, String> {
    let path = Path::new(id);
    if !path.is_absolute() {
        return Err("Подключите каталог заново.".into());
    }
    CatalogImport::from_file(path)
}

fn save_changes(
    directory: &Path,
    previous: &[String],
    settings: &UserSettings,
    imports: &HashMap<String, String>,
) -> Result<(), String> {
    let removed = previous
        .iter()
        .filter(|id| stored_id(id) && !settings.catalogs.contains(id))
        .map(|id| catalog_path(directory, id))
        .collect::<Vec<_>>();
    let catalog_directory = directory.join("catalogs");
    let stash = if !removed.is_empty() && catalog_directory.is_dir() {
        Some(tempfile::tempdir_in(&catalog_directory).map_err(catalog_write_error)?)
    } else {
        None
    };
    let mut created = Vec::new();
    let mut moved = Vec::new();
    let result = (|| {
        for id in &settings.catalogs {
            if let Some(contents) = imports.get(id) {
                let path = catalog_path(directory, id);
                let was_present = path.try_exists().map_err(catalog_write_error)?;
                write_file(&path, contents.as_bytes()).map_err(catalog_write_error)?;
                if !was_present {
                    created.push(path);
                }
            } else if !previous.contains(id) {
                return Err("Подключите каталог заново.".into());
            }
        }
        if let Some(stash) = &stash {
            for path in removed {
                if path.is_dir() {
                    return Err("Вместо сохранённого файла каталога найдена папка.".into());
                }
                let staged = stash.path().join(path.file_name().unwrap_or_default());
                match fs::rename(&path, &staged) {
                    Ok(()) => moved.push((path, staged)),
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(format!("Не удалось удалить каталог. {error}")),
                }
            }
        }
        settings.save(directory)
    })();
    if result.is_err() {
        let mut restored = true;
        for (path, staged) in moved {
            restored &= fs::rename(staged, path).is_ok();
        }
        if !restored {
            if let Some(stash) = stash {
                let _ = stash.keep();
            }
        }
        for path in created {
            let _ = fs::remove_file(path);
        }
    }
    result
}

fn catalog_write_error(error: std::io::Error) -> String {
    format!("Не удалось сохранить каталог. {error}")
}
