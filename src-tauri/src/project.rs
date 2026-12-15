use crate::{
    catalog::{ModuleType, ModuleVersion},
    project_lock::{self, LockedModule},
    project_repository::RepositoryInit,
    storage::sha256_file,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFieldGroup {
    label: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    show_defaults_expanded: bool,
    fields: Vec<ProjectField>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectField {
    key: String,
    label: String,
    default_value: Option<String>,
    example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    help: Option<String>,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    project_specific: bool,
    #[serde(default)]
    default_to_current_month: bool,
    #[serde(default, skip_serializing)]
    hidden: bool,
}

fn fields() -> Vec<ProjectFieldGroup> {
    serde_json::from_str(include_str!("project-fields.json"))
        .expect("bundled project fields must match the schema")
}

pub fn visible_fields() -> Vec<ProjectFieldGroup> {
    // Интерфейс получает только видимые поля и группы с полями. Для записи проекта
    // project_parameters читает полную схему, включая служебные параметры.
    let mut groups = fields();
    for group in &mut groups {
        group.fields.retain(|field| !field.hidden);
    }
    groups.retain(|group| !group.fields.is_empty());
    groups
}

pub fn parameter_labels() -> HashMap<String, Option<String>> {
    // У скрытого параметра есть запись без подписи. Это позволяет обзору
    // отличить служебные поля схемы от пользовательских параметров Altium.
    fields()
        .into_iter()
        .flat_map(|group| group.fields)
        .map(|field| {
            (
                field.key.to_ascii_lowercase(),
                (!field.hidden).then_some(field.label),
            )
        })
        .collect()
}

pub fn remove_project_specific_defaults(defaults: &mut HashMap<String, String>) {
    for field in fields().into_iter().flat_map(|group| group.fields) {
        if field.project_specific {
            defaults.remove(&field.key);
        }
    }
}

pub fn validate_defaults(values: &HashMap<String, String>) -> Result<(), String> {
    project_parameters("", values).map(|_| ())
}

#[derive(Deserialize)]
pub struct BuildRequest {
    name: String,
    destination: PathBuf,
    modules: Vec<BuildModule>,
    #[serde(default)]
    parameters: HashMap<String, String>,
    repository: Option<RepositoryInit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildModule {
    #[serde(flatten)]
    version: ModuleVersion,
    output_stem: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildResult {
    project_file: PathBuf,
}

pub fn build(request: BuildRequest, cache: Option<&Path>) -> Result<BuildResult, String> {
    let name = request.name.trim();
    let project_name = format!("{name}.PrjPcb");
    if !valid_file_name(name) || !valid_file_name(&project_name) {
        return Err("Введите имя проекта, допустимое для файла в Windows и Linux.".into());
    }
    let parameters = project_parameters(name, &request.parameters)?;
    if !request.destination.is_absolute() || !request.destination.is_dir() {
        return Err("Выберите существующую папку для сохранения.".into());
    }
    let target = request.destination.join(name);
    match target.symlink_metadata() {
        Ok(_) => return Err(target_exists(&target)),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Не удалось проверить «{}». {error}",
                target.display()
            ))
        }
    }

    let stage = tempfile::Builder::new()
        .prefix(".altium-")
        .tempdir_in(&request.destination)
        .map_err(|error| format!("Не удалось подготовить папку проекта. {error}"))?;

    let mut document_names = Vec::new();
    let mut locked_modules = Vec::new();
    let mut seen_names = HashSet::new();
    let mut board_selected = false;
    for BuildModule {
        version,
        output_stem,
    } in request.modules
    {
        let (snapshot, metadata) = version.open(cache, true).map_err(|error| {
            format!(
                "Тег «{}» в «{}». {error}",
                version.tag.name, version.repository
            )
        })?;
        if metadata.kind == ModuleType::Pcb {
            if board_selected {
                return Err(
                    "Проект может содержать только одну плату. Снимите выбор с лишней платы."
                        .into(),
                );
            }
            board_selected = true;
        }

        let original_name = metadata.document.rsplit('/').next().unwrap_or_default();
        let custom_stem = output_stem
            .as_deref()
            .map(str::trim)
            .filter(|stem| !stem.is_empty());
        let filename = module_output_name(original_name, custom_stem)?;
        if !seen_names.insert(filename.to_lowercase()) {
            return Err(format!(
                "Несколько модулей используют имя файла «{filename}»."
            ));
        }
        snapshot
            .copy_file(&metadata.document, &stage.path().join(&filename))
            .map_err(|error| format!("«{}» ({}). {error}", metadata.name, version.tag.name))?;
        let sha256 = sha256_file(&stage.path().join(&filename))
            .map_err(|error| format!("Не удалось вычислить хеш «{filename}». {error}"))?;
        // Берём имя модуля из того же тега, из которого скопирован документ.
        // Без переименования имя файла в проекте определяется по originalName.
        locked_modules.push(LockedModule {
            repository: version.repository,
            tag: version.tag.name,
            name: metadata.name,
            custom_name: custom_stem.map(|_| filename.clone()),
            original_name: original_name.to_owned(),
            sha256: Some(sha256),
        });
        document_names.push(filename);
    }

    if !board_selected {
        return Err("Выберите плату на вкладке «Сборка из каталога» перед сборкой проекта.".into());
    }
    let content = project_contents(&document_names, &parameters);
    write(stage.path(), &project_name, content.as_bytes())?;

    // Записываем .apclock до инициализации Git, чтобы он вошёл в коммит
    // шаблона, когда выбран этот режим, и публиковался вместе с проектом.
    let lock_name = format!("{name}.apclock");
    let lock_content = project_lock::serialize(&locked_modules)
        .map_err(|error| format!("Не удалось сформировать «{lock_name}». {error}"))?;
    write(stage.path(), &lock_name, &lock_content)?;
    let mut project_entries = document_names;
    project_entries.push(project_name.clone());
    project_entries.push(lock_name);
    // Подготавливаем репозиторий до публикации. При ошибке Git временная папка
    // удалится, а пользователь сможет исправить настройки и повторить сборку.
    if let Some(repository) = request.repository {
        let entries = repository.initialize(stage.path(), name)?;
        project_entries.extend(entries.into_iter().map(str::to_owned));
    }
    publish(stage.path(), &target, &project_entries)?;
    Ok(BuildResult {
        project_file: target.join(project_name),
    })
}

fn module_output_name(original: &str, output_stem: Option<&str>) -> Result<String, String> {
    let filename = if let Some(stem) = output_stem {
        if !valid_file_name(stem) {
            return Err(format!(
                "Имя «{stem}» для файла «{original}» несовместимо с Windows и Linux."
            ));
        }
        // Расширение берём из проверенных метаданных выбранной версии. Переименование
        // меняет только выходной файл и ссылку на него в проекте.
        let (_, extension) = original
            .rsplit_once('.')
            .ok_or_else(|| format!("В имени «{original}» отсутствует расширение."))?;
        format!("{stem}.{extension}")
    } else {
        original.to_owned()
    };
    if !valid_file_name(&filename) {
        return Err(format!(
            "Имя файла «{filename}» несовместимо с Windows и Linux."
        ));
    }
    Ok(filename)
}

fn project_parameters(
    project_name: &str,
    values: &HashMap<String, String>,
) -> Result<Vec<(String, String)>, String> {
    fields()
        .into_iter()
        .flat_map(|group| group.fields)
        .map(|field| {
            let default = field.default_value.as_deref().unwrap_or_default();
            let value = if field.key == "p_Name" {
                project_name
            } else if field.read_only {
                default
            } else {
                values
                    .get(&field.key)
                    .map_or(default, String::as_str)
                    .trim()
            };
            if value.chars().any(char::is_control) || value.contains(['\u{2028}', '\u{2029}']) {
                return Err(format!(
                    "Поле «{}» должно содержать одну строку текста.",
                    field.label
                ));
            }
            Ok((field.key, value.to_owned()))
        })
        .collect()
}

fn project_contents(documents: &[String], parameters: &[(String, String)]) -> String {
    let mut output = String::from("\u{feff}[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\n");
    for (index, document) in documents.iter().enumerate() {
        write!(
            output,
            "\r\n[Document{}]\r\nDocumentPath={document}\r\nAnnotationEnabled=1\r\n",
            index + 1
        )
        .expect("writing to a String cannot fail");
    }
    for (index, (name, value)) in parameters.iter().enumerate() {
        write!(
            output,
            "\r\n[Parameter{}]\r\nName={name}\r\nValue={value}\r\n",
            index + 1
        )
        .expect("writing to a String cannot fail");
    }
    output
}

fn write(directory: &Path, filename: &str, bytes: &[u8]) -> Result<(), String> {
    let path = directory.join(filename);
    fs::write(&path, bytes).map_err(|error| format!("Не удалось записать «{filename}». {error}"))
}

fn publish(stage: &Path, target: &Path, filenames: &[String]) -> Result<(), String> {
    fs::create_dir(target).map_err(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            target_exists(target)
        } else {
            format!("Не удалось создать папку «{}». {error}", target.display())
        }
    })?;
    let mut created = Vec::new();
    for name in filenames {
        if let Err(error) = publish_entry(&stage.join(name), &target.join(name), &mut created) {
            // Удаляем только то, что создала эта сборка, начиная с вложенных файлов.
            for entry in created.into_iter().rev() {
                match entry {
                    PublishedEntry::File(path) => {
                        let _ = fs::remove_file(path);
                    }
                    PublishedEntry::Directory(path) => {
                        let _ = fs::remove_dir(path);
                    }
                }
            }
            let _ = fs::remove_dir(target);
            return Err(format!(
                "Не удалось сохранить «{name}» в папке проекта. {error}"
            ));
        }
    }
    Ok(())
}

enum PublishedEntry {
    File(PathBuf),
    Directory(PathBuf),
}

fn publish_entry(
    source: &Path,
    target: &Path,
    created: &mut Vec<PublishedEntry>,
) -> io::Result<()> {
    let kind = source.symlink_metadata()?.file_type();
    if kind.is_dir() {
        // .git содержит вложенные каталоги. Создаём каждый эксклюзивно,
        // как и обычные файлы проекта, чтобы не перезаписывать чужие данные.
        fs::create_dir(target)?;
        created.push(PublishedEntry::Directory(target.to_owned()));
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            publish_entry(&entry.path(), &target.join(entry.file_name()), created)?;
        }
    } else if kind.is_file() {
        let mut input = File::open(source)?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?;
        created.push(PublishedEntry::File(target.to_owned()));
        io::copy(&mut input, &mut output)?;
    } else {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Ожидался файл или каталог.",
        ));
    }
    Ok(())
}

fn target_exists(target: &Path) -> String {
    format!(
        "Папка «{}» уже существует. Выберите другое имя или папку сохранения.",
        target.display()
    )
}

pub fn valid_file_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|number| {
                matches!(
                    number,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
    !reserved
        && !name.is_empty()
        && name.encode_utf16().count() <= 255
        && name.len() <= 255
        && !name.ends_with([' ', '.'])
        && !name.contains([
            '<', '>', ':', '"', '/', '\\', '|', '?', '*', '\u{2028}', '\u{2029}',
        ])
        && !name.chars().any(char::is_control)
}
