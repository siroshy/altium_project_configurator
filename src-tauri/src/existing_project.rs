use crate::{
    project,
    project_document::{document_exists, matches_root_file, ProjectDocument},
    project_git::ProjectGitInfo,
    project_lock::{self, LockedModule, ProjectLock},
    storage::sha256_hex,
};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedProject {
    file_name: String,
    project_file: PathBuf,
    parameters: Vec<ProjectParameter>,
    files: Vec<ProjectFile>,
    modules: Vec<LockedModule>,
    notes: Vec<String>,
    lock_error: Option<String>,
    lock_hash: Option<String>,
    git: Option<ProjectGitInfo>,
}

#[derive(Serialize)]
struct ProjectParameter {
    label: String,
    value: String,
    primary: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectFile {
    path: String,
    status: Option<&'static str>,
    module_index: Option<usize>,
}

pub struct ExistingProject {
    pub project_file: PathBuf,
    pub lock_file: PathBuf,
    pub document: Result<ProjectDocument, String>,
    pub lock: Result<Option<(ProjectLock, Vec<u8>)>, String>,
    pub document_hash: String,
}

pub fn open(project_file: PathBuf) -> Result<OpenedProject, String> {
    Ok(ExistingProject::read(project_file)?.overview())
}

impl ExistingProject {
    pub fn read(project_file: PathBuf) -> Result<Self, String> {
        let is_altium_project = project_file
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("PrjPcb"));
        if !is_altium_project {
            return Err("Выберите файл проекта Altium с расширением .PrjPcb.".into());
        }

        let metadata = fs::metadata(&project_file)
            .map_err(|error| format!("Не удалось проверить файл проекта. {error}"))?;
        if !metadata.is_file() {
            return Err("Выберите обычный файл проекта Altium.".into());
        }
        let bytes = fs::read(&project_file)
            .map_err(|error| format!("Не удалось открыть файл проекта. {error}"))?;
        let lock_file = project_file.with_extension("apclock");
        let lock = project_lock::parse(&lock_file);
        Ok(Self {
            project_file,
            lock_file,
            lock,
            document_hash: sha256_hex(&bytes),
            document: ProjectDocument::parse(&bytes),
        })
    }

    pub fn directory(&self) -> &Path {
        self.project_file
            .parent()
            .expect("project file has a parent")
    }

    pub fn overview(self) -> OpenedProject {
        let directory = self.directory();
        let file_name = file_name(&self.project_file);
        let lock_error = match &self.lock {
            Ok(Some(_)) => None,
            Ok(None) => Some(format!("Файл «{}» отсутствует.", self.lock_file.display())),
            Err(error) => Some(error.clone()),
        };
        let modules = self
            .lock
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map(|(lock, _)| lock.modules.as_slice())
            .unwrap_or_default();

        let mut files = vec![ProjectFile {
            path: file_name.clone(),
            status: None,
            module_index: None,
        }];
        if self.lock_file.symlink_metadata().is_ok() {
            files.push(ProjectFile {
                path: self
                    .lock_file
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                status: None,
                module_index: None,
            });
        }
        let mut notes = Vec::new();
        if let Ok(document) = &self.document {
            files.extend(document.paths.iter().map(|path| {
                ProjectFile {
                    path: path.clone(),
                    status: match document_exists(directory, path) {
                        Some(true) => None,
                        Some(false) => Some("Файл отсутствует"),
                        None => Some("Внешняя ссылка"),
                    },
                    module_index: modules
                        .iter()
                        .position(|module| matches_root_file(path, module.file_name())),
                }
            }));
        } else if let Err(error) = &self.document {
            notes.push(error.clone());
        }

        // Показываем записи APClock даже после ручного удаления ссылки из .PrjPcb.
        // Вкладка обновлений объяснит, почему такой документ нельзя заменить.
        for (index, module) in modules.iter().enumerate() {
            if !files.iter().any(|file| file.module_index == Some(index)) {
                files.push(ProjectFile {
                    path: module.file_name().to_owned(),
                    status: Some("Нет ссылки в .PrjPcb"),
                    module_index: Some(index),
                });
            }
        }

        let parameters = project_parameters(
            self.project_file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref(),
            self.document
                .as_ref()
                .map(|document| document.parameters.as_slice())
                .unwrap_or_default(),
        );
        OpenedProject {
            file_name,
            git: ProjectGitInfo::read(directory),
            project_file: self.project_file,
            parameters,
            files,
            lock_hash: self
                .lock
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map(|(_, bytes)| sha256_hex(bytes)),
            modules: self
                .lock
                .ok()
                .flatten()
                .map(|(lock, _)| lock.modules)
                .unwrap_or_default(),
            notes,
            lock_error,
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn project_parameters(project_name: &str, values: &[(String, String)]) -> Vec<ProjectParameter> {
    let labels = project::parameter_labels();
    let mut used = vec![false; values.len()];
    let mut parameters = Vec::new();
    for (label, aliases, fallback) in [
        (
            "Название проекта",
            &["p_name", "projectname", "name"][..],
            project_name,
        ),
        ("Версия", &["p_version", "projectversion", "version"], "—"),
        (
            "Ревизия",
            &["p_revision", "projectrevision", "revision"],
            "—",
        ),
        (
            "Автор / разработчик",
            &["s_developer", "p_author", "author", "developer", "designer"],
            "—",
        ),
        (
            "Дата разработки",
            &[
                "s_datedeveloped",
                "p_date",
                "date",
                "datecreated",
                "creationdate",
            ],
            "—",
        ),
    ] {
        let found = aliases.iter().find_map(|alias| {
            values
                .iter()
                .position(|(key, _)| key.eq_ignore_ascii_case(alias))
        });
        let value = found.map_or(fallback, |index| {
            used[index] = true;
            values[index].1.as_str()
        });
        parameters.push(ProjectParameter {
            label: label.into(),
            value: value.into(),
            primary: true,
        });
    }
    parameters.extend(
        values
            .iter()
            .zip(used)
            .filter(|(_, used)| !used)
            .filter_map(|((key, value), _)| {
                let label = match labels.get(&key.to_ascii_lowercase()) {
                    Some(Some(label)) => label,
                    Some(None) => return None,
                    None => key,
                };
                Some(ProjectParameter {
                    label: label.clone(),
                    value: value.clone(),
                    primary: false,
                })
            }),
    );
    parameters
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_project_parameters_and_marks_only_the_locked_document() {
        let directory = tempfile::tempdir().unwrap();
        let project_file = directory.path().join("Контроллер.PRJPCB");
        let content = "[Design]\r\nVersion=1.0\r\n[Parameter1]\r\nValue=Контроллер\r\nName=p_Name\r\n[Parameter2]\r\nName=s_Developer\r\nValue=Петров\r\n[Parameter3]\r\nName=Custom\r\nValue=A=B\r\n[Document1]\r\nDocumentPath=.\\Power.SchDoc\r\n[Document2]\r\nDocumentPath=sub\\Power.SchDoc\r\n";
        let bytes: Vec<_> = [0xff, 0xfe]
            .into_iter()
            .chain(content.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        fs::write(&project_file, bytes).unwrap();
        fs::write(directory.path().join("Power.SchDoc"), b"doc").unwrap();
        fs::write(project_file.with_extension("apclock"), json!({
            "schemaVersion": 1,
            "modules": [{"repository": "/repo", "tag": "v1", "name": "Питание", "customName": "Power.SchDoc", "originalName": "Source.SchDoc"}]
        }).to_string()).unwrap();

        let project = open(project_file.clone()).unwrap();
        assert_eq!(project.file_name, "Контроллер.PRJPCB");
        assert_eq!(project.project_file, project_file);
        assert!(project.lock_error.is_none());
        assert_eq!(project.parameters[0].value, "Контроллер");
        assert_eq!(project.parameters[1].value, "—");
        assert_eq!(project.parameters[3].value, "Петров");
        assert_eq!(project.parameters[5].value, "A=B");
        assert_eq!(project.files[2].module_index, Some(0));
        assert_eq!(project.files[2].status, None);
        assert_eq!(project.files[3].module_index, None);
        assert_eq!(project.files[3].status, Some("Файл отсутствует"));
    }

    #[test]
    fn opens_project_without_a_valid_lock_and_rejects_missing_files_and_directories() {
        let directory = tempfile::tempdir().unwrap();
        let project_file = directory.path().join("Project.PrjPcb");
        assert!(open(project_file.clone()).is_err());
        fs::create_dir(&project_file).unwrap();
        assert!(open(project_file.clone()).is_err());
        assert!(open(directory.path().join("Project.PcbDoc")).is_err());
        fs::remove_dir(&project_file).unwrap();
        fs::write(&project_file, "[Design]\nVersion=1.0\n").unwrap();
        assert_eq!(open(project_file.clone()).unwrap().files.len(), 1);
        fs::write(project_file.with_extension("apclock"), b"invalid").unwrap();
        assert!(open(project_file).unwrap().lock_error.is_some());
    }
}
