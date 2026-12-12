use crate::{catalog::Catalog, git};
use std::{fs, io, path::Path};

const DEFAULTS_DIRECTORY: &str = "defaults";
const CATALOG_ID: &str = "standard-modules";
const CATALOG_NAME: &str = "Стандартные модули";

pub fn load(user_directory: &Path) -> Catalog {
    let defaults = user_directory.join(DEFAULTS_DIRECTORY);
    match scan_repositories(&defaults) {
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

fn scan_repositories(defaults: &Path) -> io::Result<Vec<String>> {
    let mut repositories = Vec::new();
    let mut directories = vec![defaults.to_path_buf()];
    while let Some(directory) = directories.pop() {
        if is_repository_root(&directory) {
            // Дальше модуль обрабатывается обычным путём: версии, описание и файлы
            // берутся из тегов. Обходить рабочее дерево и внутренние папки Git не нужно.
            if let Some(address) = directory.to_str() {
                if git::repository_address(address).is_ok_and(|validated| validated == address) {
                    repositories.push(address.to_owned());
                }
            }
            continue;
        }

        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            // Папка может ещё не существовать до установки стандартных модулей.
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

fn is_repository_root(directory: &Path) -> bool {
    let git_directory = directory.join(".git");
    // У обычного клона .git — папка, у связанных рабочих деревьев — файл.
    // У bare-клона служебные папки Git лежат непосредственно в корне.
    git_directory.is_dir()
        || git_directory.is_file()
        || (directory.join("HEAD").is_file()
            && directory.join("objects").is_dir()
            && directory.join("refs").is_dir())
}
