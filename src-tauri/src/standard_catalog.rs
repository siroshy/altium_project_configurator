//! Встроенный каталог «Стандартные модули».
//!
//! Каталог не хранится в JSON-файле: приложение находит локальные
//! Git-репозитории в `~/.altium_pc/defaults/` и показывает их модули.

use crate::{catalog::Catalog, git};
use std::{fs, io, path::Path};

/// Имя папки с репозиториями стандартных модулей внутри каталога настроек.
const DEFAULTS_DIRECTORY: &str = "defaults";
/// Идентификатор виртуального каталога в интерфейсе.
const CATALOG_ID: &str = "standard-modules";
/// Отображаемое название каталога.
const CATALOG_NAME: &str = "Стандартные модули";

/// Загружает каталог стандартных модулей из папки `defaults`.
///
/// Если папку не удалось прочитать, возвращается каталог с ошибкой, чтобы
/// интерфейс мог показать причину и не терять остальные каталоги.
pub fn load_standard_catalog(user_data_directory: &Path) -> Catalog {
    let defaults = user_data_directory.join(DEFAULTS_DIRECTORY);
    match find_repositories(&defaults) {
        Ok(repositories) => Catalog::new(CATALOG_ID.into(), CATALOG_NAME.into(), repositories),
        Err(error) => Catalog::unavailable(
            CATALOG_ID,
            CATALOG_NAME.into(),
            format!(
                "Не удалось прочитать папку «{}». {error}",
                defaults.display()
            ),
        ),
    }
}

/// Находит репозитории модулей в папке `defaults` на любой глубине.
///
/// Обход начинается с самой папки и не заходит внутрь найденных
/// репозиториев, включая их рабочие деревья и служебные каталоги Git.
fn find_repositories(defaults: &Path) -> io::Result<Vec<String>> {
    let mut repositories = Vec::new();
    let mut directories = vec![defaults.to_path_buf()];
    while let Some(directory) = directories.pop() {
        // Найденный репозиторий дальше обрабатывается обычным путём: версии,
        // описание и файлы берутся из тегов, а не из рабочего дерева.
        if is_git_repository_root(&directory) {
            if let Some(address) = directory.to_str() {
                if git::validate_repository_address(address)
                    .is_ok_and(|validated| validated == address)
                {
                    repositories.push(address.to_owned());
                }
            }
            continue;
        }

        // Папка может ещё не существовать до установки стандартных модулей.
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            // Не переходим по символьным ссылкам при обходе папок с модулями.
            if entry.file_type()?.is_dir() {
                directories.push(entry.path());
            }
        }
    }
    repositories.sort();
    Ok(repositories)
}

/// Проверяет, является ли папка корнем Git-репозитория.
///
/// Поддерживаются обычный клон (папка `.git`), связанное рабочее дерево
/// (файл `.git`) и bare-репозиторий со служебными файлами в корне.
fn is_git_repository_root(directory: &Path) -> bool {
    let git_directory = directory.join(".git");
    // У обычного клона .git — папка, у связанных рабочих деревьев — файл.
    // У bare-клона служебные папки Git лежат непосредственно в корне.
    git_directory.is_dir()
        || git_directory.is_file()
        || (directory.join("HEAD").is_file()
            && directory.join("objects").is_dir()
            && directory.join("refs").is_dir())
}
