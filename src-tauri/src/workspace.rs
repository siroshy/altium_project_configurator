//! Загрузка и сохранение рабочего пространства пользователя.
//!
//! Модуль объединяет настройки из `settings.json` с подключёнными
//! каталогами. Копии каталогов хранятся в `~/.altium_pc/catalogs/` под
//! идентификатором — SHA-256 исходного JSON. Это позволяет восстанавливать
//! каталоги, даже если исходные файлы переместили или изменили.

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

/// Идентификаторы подключений стандартной платы из устаревших версий.
///
/// В старых настройках кнопка подключения платы сохраняла URL, а позже —
/// хеш сгенерированного JSON. Удаляем только эти записи, оставляя
/// пользовательские каталоги нетронутыми.
const REMOVED_STANDARD_BOARD_IDS: [&str; 2] = [
    "https://git.nau-ra.local/oreu/projectbase-electronics/altium-modules/pcb-modules/default-pcb.git",
    "75d49d6de941b2d61e2649ebb7ac1e13f40aafbb0886331894dedf8cc6f5cb02",
];

/// Настройки и подключённые каталоги, отдаваемые интерфейсу.
#[derive(Serialize)]
pub struct WorkspaceSettings {
    /// Пользовательские настройки без служебных полей каталогов.
    settings: UserSettings,
    /// Разобранные каталоги в порядке подключения.
    catalogs: Vec<Catalog>,
}

impl WorkspaceSettings {
    /// Загружает настройки и восстанавливает подключённые каталоги.
    ///
    /// Старые настройки могли хранить абсолютные пути к JSON-файлам.
    /// Такие записи мигрируются в копии каталогов, а устаревшие
    /// идентификаторы стандартной платы удаляются.
    pub fn load(directory: &Path) -> Result<Self, String> {
        let mut settings = UserSettings::load(directory)?;
        let mut ids = Vec::new();
        let mut catalogs = Vec::new();
        let mut imports = HashMap::new();
        for id in &settings.catalogs {
            // Удалённое встроенное подключение пропускаем и при миграции.
            if REMOVED_STANDARD_BOARD_IDS.contains(&id.as_str()) {
                continue;
            }
            let catalog = if is_stored_catalog_id(id) {
                read_stored_catalog(directory, id).unwrap_or_else(|error| {
                    Catalog::unavailable(id, "Недоступный каталог".into(), error)
                })
            } else {
                // Старый формат хранил путь к исходному JSON. Пробуем
                // импортировать его и сохранить копию в новом формате.
                match read_legacy_catalog(id) {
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
            // Один и тот же каталог мог быть подключён дважды.
            if !ids.contains(&catalog.id) {
                ids.push(catalog.id.clone());
                catalogs.push(catalog);
            }
        }
        // Если состав каталогов изменился (миграция или удаление старых
        // подключений), сохраняем исправленные настройки и копии каталогов.
        if ids != settings.catalogs {
            let previous = std::mem::replace(&mut settings.catalogs, ids);
            save_settings_and_catalogs(directory, &previous, &settings, &imports)?;
        }
        Ok(Self { settings, catalogs })
    }

    /// Сохраняет настройки и импортирует переданные каталоги.
    ///
    /// `contents` — исходные тексты JSON-каталогов, подключённых в форме.
    /// Каждый текст разбирается заново, чтобы получить актуальный
    /// идентификатор и проверенный набор репозиториев.
    pub fn save(
        directory: &Path,
        settings: &UserSettings,
        contents: Vec<String>,
    ) -> Result<(), String> {
        // Предыдущее состояние нужно, чтобы понять, какие сохранённые копии
        // каталогов отключены и должны быть удалены.
        let previous = UserSettings::load(directory).unwrap_or_default();
        let imports = contents
            .into_iter()
            .map(|contents| {
                let import = CatalogImport::from_contents(contents)?;
                Ok((import.catalog.id, import.contents))
            })
            .collect::<Result<HashMap<_, _>, String>>()?;
        save_settings_and_catalogs(directory, &previous.catalogs, settings, &imports)
    }
}

/// Проверяет, что строка похожа на SHA-256 идентификатор каталога.
///
/// Идентификаторы старого формата — пути к файлам — не проходят проверку.
fn is_stored_catalog_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Возвращает путь к копии каталога по его идентификатору.
fn stored_catalog_path(directory: &Path, id: &str) -> PathBuf {
    directory.join("catalogs").join(format!("{id}.json"))
}

/// Читает сохранённую копию каталога и проверяет её идентификатор.
///
/// Если содержимое файла изменили вручную, идентификатор перестанет
/// совпадать с именем файла. Такой каталог нужно подключить заново.
fn read_stored_catalog(directory: &Path, id: &str) -> Result<Catalog, String> {
    let contents = fs::read_to_string(stored_catalog_path(directory, id))
        .map_err(|error| format!("Не удалось прочитать сохранённый каталог. {error}"))?;
    let catalog = CatalogImport::from_contents(contents)?.catalog;
    if catalog.id != id {
        return Err("Сохранённый JSON изменился. Подключите каталог заново.".into());
    }
    Ok(catalog)
}

/// Импортирует каталог из пути старого формата настроек.
///
/// Относительные пути отклоняются: каталог должен ссылаться на конкретный
/// файл независимо от текущей папки приложения.
fn read_legacy_catalog(id: &str) -> Result<CatalogImport, String> {
    let path = Path::new(id);
    if !path.is_absolute() {
        return Err("Подключите каталог заново.".into());
    }
    CatalogImport::from_file(path)
}

/// Сохраняет настройки и синхронизирует копии каталогов.
///
/// Сначала создаются новые копии каталогов, затем отключённые файлы
/// временно переносятся в резервную папку и сохраняются настройки. При
/// ошибке созданные файлы удаляются, а перенесённые возвращаются на место.
fn save_settings_and_catalogs(
    directory: &Path,
    previous: &[String],
    settings: &UserSettings,
    imports: &HashMap<String, String>,
) -> Result<(), String> {
    // Список файлов, которые после успешного сохранения станут лишними.
    let removed = previous
        .iter()
        .filter(|id| is_stored_catalog_id(id) && !settings.catalogs.contains(id))
        .map(|id| stored_catalog_path(directory, id))
        .collect::<Vec<_>>();
    let catalog_directory = directory.join("catalogs");
    // Временная папка создаётся только если действительно есть что удалять.
    let stash = if !removed.is_empty() && catalog_directory.is_dir() {
        Some(tempfile::tempdir_in(&catalog_directory).map_err(catalog_write_error)?)
    } else {
        None
    };
    let mut created = Vec::new();
    let mut moved = Vec::new();
    let result = (|| {
        // Записываем копии всех каталогов из нового состава.
        for id in &settings.catalogs {
            if let Some(contents) = imports.get(id) {
                let path = stored_catalog_path(directory, id);
                let was_present = path.try_exists().map_err(catalog_write_error)?;
                write_file(&path, contents.as_bytes()).map_err(catalog_write_error)?;
                if !was_present {
                    created.push(path);
                }
            } else if !previous.contains(id) {
                // Каталог есть в новых настройках, но его содержимое не
                // передано и раньше он не был сохранён.
                return Err("Подключите каталог заново.".into());
            }
        }
        // Переносим отключённые копии в резервную папку до сохранения
        // настроек, чтобы их можно было вернуть при ошибке.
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
        // Откатываем перемещения и удаляем только что созданные копии.
        let mut restored = true;
        for (path, staged) in moved {
            restored &= fs::rename(staged, path).is_ok();
        }
        if !restored {
            // Если вернуть файл не удалось, оставляем временную папку,
            // чтобы пользователь мог восстановить копии вручную.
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

/// Преобразует ошибку записи файла каталога в сообщение для интерфейса.
fn catalog_write_error(error: std::io::Error) -> String {
    format!("Не удалось сохранить каталог. {error}")
}
