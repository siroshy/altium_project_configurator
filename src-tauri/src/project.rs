//! Сборка нового проекта Altium из каталога модулей.
//!
//! Модуль читает схему полей `project-fields.json`, формирует `.PrjPcb`
//! и `.apclock`, копирует документы выбранных тегов и при необходимости
//! инициализирует Git-репозиторий проекта. Все файлы сначала собираются
//! во временной папке рядом с местом назначения, а затем публикуются
//! без перезаписи существующих данных.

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

/// Группа полей формы проекта с общим заголовком.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFieldGroup {
    /// Заголовок группы.
    label: String,
    /// Признак основной группы, показываемой первой.
    #[serde(default)]
    primary: bool,
    /// Нужно ли раскрывать дополнительные поля группы по умолчанию.
    #[serde(default)]
    show_defaults_expanded: bool,
    /// Поля, входящие в группу.
    fields: Vec<ProjectField>,
}

/// Описание одного параметра `.PrjPcb`.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectField {
    /// Ключ параметра, например `p_Name`.
    key: String,
    /// Подпись поля для интерфейса.
    label: String,
    /// Значение по умолчанию, если пользователь ничего не выбрал.
    default_value: Option<String>,
    /// Пример значения для подсказки.
    example: Option<String>,
    /// Дополнительная подсказка к полю.
    #[serde(skip_serializing_if = "Option::is_none")]
    help: Option<String>,
    /// Поле только для чтения, его значение не передаётся из формы.
    #[serde(default)]
    read_only: bool,
    /// Значение зависит от проекта, а не от пользовательских настроек.
    #[serde(default)]
    project_specific: bool,
    /// Признак автоматического заполнения текущим месяцем.
    #[serde(default)]
    default_to_current_month: bool,
    /// Служебное поле схемы, скрытое от пользователя.
    #[serde(default, skip_serializing)]
    hidden: bool,
}

/// Читает полную схему полей из встроенного `project-fields.json`.
fn project_field_groups() -> Vec<ProjectFieldGroup> {
    serde_json::from_str(include_str!("project-fields.json"))
        .expect("bundled project fields must match the schema")
}

/// Возвращает видимые поля и группы для формы проекта.
pub fn visible_project_fields() -> Vec<ProjectFieldGroup> {
    // Интерфейс получает только видимые поля и группы с полями. Для записи проекта
    // collect_project_parameters читает полную схему, включая служебные параметры.
    let mut groups = project_field_groups();
    for group in &mut groups {
        group.fields.retain(|field| !field.hidden);
    }
    groups.retain(|group| !group.fields.is_empty());
    groups
}

/// Возвращает подписи всех полей схемы по ключу в нижнем регистре.
///
/// У скрытого параметра значение `None`: это позволяет обзору отличить
/// служебные поля схемы от пользовательских параметров Altium.
pub fn project_parameter_labels() -> HashMap<String, Option<String>> {
    // У скрытого параметра есть запись без подписи. Это позволяет обзору
    // отличить служебные поля схемы от пользовательских параметров Altium.
    project_field_groups()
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

/// Удаляет из настроек значения, зависящие от конкретного проекта.
pub fn remove_project_specific_defaults(defaults: &mut HashMap<String, String>) {
    for field in project_field_groups()
        .into_iter()
        .flat_map(|group| group.fields)
    {
        if field.project_specific {
            defaults.remove(&field.key);
        }
    }
}

/// Проверяет значения по умолчанию для полей формы проекта.
///
/// Подстановка пустого имени проекта проверяет только формат значений:
/// имя подставляется при сборке.
pub fn validate_project_defaults(values: &HashMap<String, String>) -> Result<(), String> {
    collect_project_parameters("", values).map(|_| ())
}

/// Запрос на сборку нового проекта из интерфейса.
#[derive(Deserialize)]
pub struct BuildRequest {
    /// Имя проекта без расширения.
    name: String,
    /// Папка, в которой будет создана папка проекта.
    destination: PathBuf,
    /// Выбранные модули и их репозитории с тегами.
    modules: Vec<BuildModule>,
    /// Значения параметров формы.
    #[serde(default)]
    parameters: HashMap<String, String>,
    /// Необязательные настройки инициализации Git.
    repository: Option<RepositoryInit>,
}

/// Выбранный модуль для сборки проекта.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildModule {
    /// Репозиторий и тег выбранной версии модуля.
    #[serde(flatten)]
    version: ModuleVersion,
    /// Необязательное пользовательское имя файла без расширения.
    output_stem: Option<String>,
}

/// Результат сборки нового проекта.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildResult {
    /// Полный путь к созданному файлу `.PrjPcb`.
    project_file: PathBuf,
}

/// Собирает новый проект в папке назначения.
///
/// Сначала проверяются имя проекта, параметры и отсутствие целевой папки.
/// Затем документы выбранных тегов, `.PrjPcb`, `.apclock` и необязательный
/// Git-репозиторий готовятся во временной папке и публикуются одной операцией.
pub fn build(request: BuildRequest, cache: Option<&Path>) -> Result<BuildResult, String> {
    // Имя проекта проверяем до любых обращений к Git и диску.
    let name = request.name.trim();
    let project_name = format!("{name}.PrjPcb");
    if !is_valid_file_name(name) || !is_valid_file_name(&project_name) {
        return Err("Введите имя проекта, допустимое для файла в Windows и Linux.".into());
    }
    let parameters = collect_project_parameters(name, &request.parameters)?;
    if !request.destination.is_absolute() || !request.destination.is_dir() {
        return Err("Выберите существующую папку для сохранения.".into());
    }
    let target = request.destination.join(name);
    match target.symlink_metadata() {
        Ok(_) => return Err(existing_target_message(&target)),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Не удалось проверить «{}». {error}",
                target.display()
            ))
        }
    }

    // Временная папка находится на том же носителе, что и цель публикации.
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
        // Снимок тега открывается с проверкой, что тег не переместился.
        let (snapshot, metadata) = version.open_snapshot(cache, true).map_err(|error| {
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

        // Имя файла в проекте: исходное из тега или переименованное пользователем.
        let original_name = metadata.document.rsplit('/').next().unwrap_or_default();
        let custom_stem = output_stem
            .as_deref()
            .map(str::trim)
            .filter(|stem| !stem.is_empty());
        let filename = resolve_module_file_name(original_name, custom_stem)?;
        if !seen_names.insert(filename.to_lowercase()) {
            return Err(format!(
                "Несколько модулей используют имя файла «{filename}»."
            ));
        }
        snapshot
            .copy_file(&metadata.document, &stage.path().join(&filename))
            .map_err(|error| format!("«{}» ({}). {error}", metadata.name, version.tag.name))?;
        // Хеш нужен для отката и проверки целостности при обновлении.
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
    let content = render_project_file(&document_names, &parameters);
    write_staged_file(stage.path(), &project_name, content.as_bytes())?;

    // Записываем .apclock до инициализации Git, чтобы он вошёл в коммит
    // шаблона, когда выбран этот режим, и публиковался вместе с проектом.
    let lock_name = format!("{name}.apclock");
    let lock_content = project_lock::serialize_project_lock(&locked_modules)
        .map_err(|error| format!("Не удалось сформировать «{lock_name}». {error}"))?;
    write_staged_file(stage.path(), &lock_name, &lock_content)?;
    let mut project_entries = document_names;
    project_entries.push(project_name.clone());
    project_entries.push(lock_name);
    // Подготавливаем репозиторий до публикации. При ошибке Git временная папка
    // удалится, а пользователь сможет исправить настройки и повторить сборку.
    if let Some(repository) = request.repository {
        let entries = repository.initialize(stage.path(), name)?;
        project_entries.extend(entries.into_iter().map(str::to_owned));
    }
    publish_staged_project(stage.path(), &target, &project_entries)?;
    Ok(BuildResult {
        project_file: target.join(project_name),
    })
}

/// Подбирает имя документа в проекте с учётом пользовательского переименования.
///
/// Переименование меняет только имя файла и не меняет расширение исходного
/// документа. Результат проверяется на допустимость в Windows и Linux.
fn resolve_module_file_name(original: &str, output_stem: Option<&str>) -> Result<String, String> {
    let filename = if let Some(stem) = output_stem {
        if !is_valid_file_name(stem) {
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
    if !is_valid_file_name(&filename) {
        return Err(format!(
            "Имя файла «{filename}» несовместимо с Windows и Linux."
        ));
    }
    Ok(filename)
}

/// Собирает пары «ключ — значение» параметров `.PrjPcb` из схемы и формы.
///
/// Служебные поля только для чтения берутся из схемы, `p_Name` — из имени
/// проекта. Остальные значения приходят из формы или значения по умолчанию
/// и не должны содержать переводов строк и управляющих символов.
fn collect_project_parameters(
    project_name: &str,
    values: &HashMap<String, String>,
) -> Result<Vec<(String, String)>, String> {
    project_field_groups()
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

/// Формирует текст `.PrjPcb` с BOM, перечислениями документов и параметров.
fn render_project_file(documents: &[String], parameters: &[(String, String)]) -> String {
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

/// Записывает файл во временную папку сборки.
fn write_staged_file(directory: &Path, filename: &str, bytes: &[u8]) -> Result<(), String> {
    let path = directory.join(filename);
    fs::write(&path, bytes).map_err(|error| format!("Не удалось записать «{filename}». {error}"))
}

/// Публикует подготовленные файлы проекта в целевую папку.
///
/// Папка создаётся эксклюзивно. Если любой элемент не удалось записать,
/// удаляются только созданные этой сборкой файлы и папки, включая саму
/// целевую папку.
fn publish_staged_project(stage: &Path, target: &Path, filenames: &[String]) -> Result<(), String> {
    fs::create_dir(target).map_err(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            existing_target_message(target)
        } else {
            format!("Не удалось создать папку «{}». {error}", target.display())
        }
    })?;
    let mut created = Vec::new();
    for name in filenames {
        if let Err(error) =
            publish_entry_recursively(&stage.join(name), &target.join(name), &mut created)
        {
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

/// Элемент, созданный при публикации проекта, для отката при ошибке.
enum PublishedEntry {
    /// Созданный файл.
    File(PathBuf),
    /// Созданная папка.
    Directory(PathBuf),
}

/// Рекурсивно копирует файл или папку из стадии в проект без перезаписи.
///
/// Каждый файл открывается с `create_new`, поэтому чужие данные в целевой
/// папке не перезаписываются. Созданные элементы записываются в `created`
/// в порядке появления, чтобы при ошибке удалить их в обратном порядке.
fn publish_entry_recursively(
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
            publish_entry_recursively(&entry.path(), &target.join(entry.file_name()), created)?;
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

/// Формирует сообщение о существующей папке проекта.
fn existing_target_message(target: &Path) -> String {
    format!(
        "Папка «{}» уже существует. Выберите другое имя или папку сохранения.",
        target.display()
    )
}

/// Проверяет, что имя допустимо для файла в Windows и Linux.
///
/// Отклоняются пустые имена, зарезервированные устройства Windows (`CON`,
/// `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`), имена с запрещёнными
/// символами, управляющими символами и разделителями пути, а также имена,
/// оканчивающиеся пробелом или точкой.
pub fn is_valid_file_name(name: &str) -> bool {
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
