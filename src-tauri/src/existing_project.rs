use serde::Serialize;
use std::{
    fs::{self, File},
    path::PathBuf,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedProject {
    file_name: String,
    project_file: PathBuf,
}

pub fn open(project_file: PathBuf) -> Result<OpenedProject, String> {
    let is_altium_project = project_file
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("PrjPcb"));
    if !is_altium_project {
        return Err("Выберите файл проекта Altium с расширением .PrjPcb.".into());
    }

    // Проверяем выбранный путь и доступ на чтение перед переходом в режим просмотра.
    // Формат содержимого здесь не ограничиваем, чтобы открывать и проекты из Altium Designer.
    let metadata = fs::metadata(&project_file)
        .map_err(|error| format!("Не удалось проверить файл проекта. {error}"))?;
    if !metadata.is_file() {
        return Err("Выберите обычный файл проекта Altium.".into());
    }
    File::open(&project_file)
        .map_err(|error| format!("Не удалось открыть файл проекта. {error}"))?;

    let file_name = project_file
        .file_name()
        .ok_or("Не удалось определить имя файла проекта.")?
        .to_string_lossy()
        .into_owned();
    Ok(OpenedProject {
        file_name,
        project_file,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_existing_project_with_case_insensitive_extension() {
        let directory = tempfile::tempdir().unwrap();
        let project_file = directory.path().join("Контроллер.PRJPCB");
        fs::write(&project_file, "[Design]\r\nVersion=1.0\r\n").unwrap();

        let project = open(project_file.clone()).unwrap();
        assert_eq!(project.file_name, "Контроллер.PRJPCB");
        assert_eq!(project.project_file, project_file);
    }

    #[test]
    fn rejects_missing_files_and_directories() {
        let directory = tempfile::tempdir().unwrap();
        let project_file = directory.path().join("Project.PrjPcb");
        assert!(open(project_file.clone()).is_err());
        fs::create_dir(&project_file).unwrap();
        assert!(open(project_file).is_err());
        assert!(open(directory.path().join("Project.PcbDoc")).is_err());
    }
}
