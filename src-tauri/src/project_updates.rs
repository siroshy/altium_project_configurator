use crate::{
    catalog::ModuleVersion,
    existing_project::{ExistingProject, OpenedProject},
    git::{self, Tag},
    module_cache,
    project::valid_file_name,
    project_document::ProjectDocument,
    project_lock::{self, LockedModule, ProjectLock},
    project_update_files::{self as files, Replacement},
    storage::{sha256_file, sha256_hex},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    project: OpenedProject,
    project_hash: String,
    modules: Vec<ModuleCheck>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModuleCheck {
    index: usize,
    available_tag: Option<Tag>,
    local_hash: Option<String>,
    status: UpdateStatus,
    integrity: Integrity,
    notices: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum UpdateStatus {
    Available,
    Current,
    Unavailable,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Integrity {
    Original,
    Modified,
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateRequest {
    project_file: PathBuf,
    lock_hash: String,
    project_hash: String,
    selections: Vec<ModuleSelection>,
    generate_backups: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModuleSelection {
    index: usize,
    tag: Tag,
    local_hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryChange {
    project_file: PathBuf,
    lock_hash: String,
    index: usize,
    repository: String,
}

type RepositoryTags = HashMap<String, Result<Vec<Tag>, String>>;

pub fn check(path: PathBuf, cache: Option<&Path>) -> Result<UpdateCheck, String> {
    let project = ExistingProject::read(path)?;
    let document = project.document.as_ref().map_err(Clone::clone)?;
    let (lock, _) = read_lock(&project)?;
    let mut repositories = RepositoryTags::new();
    let modules = lock
        .modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            let target = module_target(&project, document, &lock.modules, index);
            let versions = repository_tags(&mut repositories, &module.repository, cache);
            check_module(index, module, target, versions, cache)
        })
        .collect();
    Ok(UpdateCheck {
        project_hash: project.document_hash.clone(),
        project: project.overview(),
        modules,
    })
}

fn check_module(
    index: usize,
    module: &LockedModule,
    target: Result<PathBuf, String>,
    versions: Result<&[Tag], String>,
    cache: Option<&Path>,
) -> ModuleCheck {
    let mut notices = Vec::new();
    let local_hash = record_error(
        target.and_then(|target| files::file_hash(&target)),
        &mut notices,
    );

    let installed = versions.and_then(|versions| {
        current_index(versions, module).map(|position| {
            (
                &versions[position],
                (position > 0).then(|| versions[0].clone()),
            )
        })
    });
    let installed = record_error(installed, &mut notices);

    // Формат 1 без SHA-256 сверяем с документом из установленного тега.
    // Если тег удалён или источник недоступен, целостность остаётся неизвестной.
    let original = local_hash.as_ref().and_then(|_| {
        module.sha256.clone().or_else(|| {
            installed
                .as_ref()
                .and_then(|(tag, _)| record_error(original_hash(module, tag, cache), &mut notices))
        })
    });
    let integrity = match (&local_hash, original) {
        (Some(local), Some(reference)) if *local == reference => Integrity::Original,
        (Some(_), Some(_)) => Integrity::Modified,
        _ => Integrity::Unknown,
    };
    let available_tag = installed
        .as_ref()
        .and_then(|(_, newer)| newer.clone())
        .or_else(|| installed.as_ref().map(|(current, _)| (*current).clone()));
    let status = match (local_hash.as_ref(), installed) {
        (Some(_), Some((_, Some(_)))) => UpdateStatus::Available,
        (Some(_), Some((_, None))) => UpdateStatus::Current,
        _ => UpdateStatus::Unavailable,
    };
    ModuleCheck {
        index,
        available_tag,
        local_hash,
        status,
        integrity,
        notices,
    }
}

fn record_error<T>(result: Result<T, String>, notices: &mut Vec<String>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            notices.push(error);
            None
        }
    }
}

fn original_hash(module: &LockedModule, tag: &Tag, cache: Option<&Path>) -> Result<String, String> {
    let (snapshot, metadata) = version(module, tag).open(cache, false)?;
    if original_name(&metadata.document) != module.original_name {
        return Err(format!(
            "В установленном теге изменилось имя исходного файла «{}».",
            module.original_name
        ));
    }
    let file = tempfile::NamedTempFile::new()
        .map_err(|error| format!("Не удалось подготовить проверку хеша. {error}"))?;
    snapshot.copy_file(&metadata.document, file.path())?;
    sha256_file(file.path())
        .map_err(|error| format!("Не удалось вычислить хеш исходного файла. {error}"))
}

pub fn apply(request: UpdateRequest, cache: Option<&Path>) -> Result<OpenedProject, String> {
    let project = ExistingProject::read(request.project_file)?;
    if project.document_hash != request.project_hash {
        return Err(changed_project());
    }
    let document = project.document.as_ref().map_err(Clone::clone)?;
    let lock = checked_lock(&project, &request.lock_hash)?;
    if request.selections.is_empty() {
        return Err("Отметьте модули для обновления.".into());
    }
    let stage = files::stage(project.directory())?;
    let mut modules = lock.modules.clone();
    let mut replacements = Vec::new();
    let mut repositories = RepositoryTags::new();
    let mut selected = HashSet::new();
    for selection in request.selections {
        if !selected.insert(selection.index) {
            return Err("Модуль выбран для обновления дважды.".into());
        }
        let target = module_target(&project, document, &modules, selection.index)?;
        let module = &mut modules[selection.index];
        let versions = repository_tags(&mut repositories, &module.repository, cache)?;
        let latest = versions
            .first()
            .filter(|_| current_index(versions, module).is_ok_and(|index| index > 0));
        let tag = latest
            .filter(|tag| {
                tag.name == selection.tag.name && tag.object_id == selection.tag.object_id
            })
            .ok_or_else(|| {
                format!(
                    "Доступный тег «{}» изменился. Проверьте обновления ещё раз.",
                    module.name
                )
            })?;
        let (snapshot, metadata) = version(module, tag)
            .open(cache, false)
            .map_err(|error| format!("«{}» ({}). {error}", module.name, tag.name))?;
        let source_name = original_name(&metadata.document);
        let file_name = module.file_name();
        if !valid_file_name(source_name)
            || !document_extension(file_name).eq_ignore_ascii_case(document_extension(source_name))
        {
            return Err(format!(
                "Тег «{}» модуля «{}» содержит документ несовместимого типа или имени.",
                tag.name, module.name
            ));
        }
        let replacement = Replacement::prepare(
            stage.path(),
            target,
            selection.local_hash,
            request.generate_backups,
            |destination| snapshot.copy_file(&metadata.document, destination),
        )?;
        let hash = replacement.hash()?;
        // При переименовании в Git оставляем путь из .PrjPcb. Запоминаем новое
        // имя оригинала отдельно, сохраняя заданное пользователем имя.
        if module.custom_name.is_some() || source_name != file_name {
            module.custom_name = Some(file_name.to_owned());
        }
        module.original_name = source_name.to_owned();
        module.name = metadata.name;
        module.tag = tag.name.clone();
        module.sha256 = Some(hash);
        replacements.push(replacement);
    }

    // Держим блокировку только на этапе публикации. До этого сеть и копирование
    // не мешают другим экземплярам открыть проект и проверить обновления.
    let _guard = verify_project(&project)?;
    publish_lock(project, stage, replacements, modules, request.lock_hash)
}

pub fn change_repository(change: RepositoryChange) -> Result<OpenedProject, String> {
    let repository = git::repository_address(&change.repository)?;
    let project = ExistingProject::read(change.project_file)?;
    let lock = checked_lock(&project, &change.lock_hash)?;
    let mut modules = lock.modules.clone();
    let module = modules
        .get_mut(change.index)
        .ok_or("Модуль отсутствует в APClock.")?;
    if module.repository == repository {
        return Ok(project.overview());
    }
    // Сохраняем новый источник даже в автономном режиме. Кнопка проверки
    // обновлений отдельно проверит доступ, теги и хеш установленного файла.
    module.repository = repository.to_owned();
    let stage = files::stage(project.directory())?;
    let _guard = verify_project(&project)?;
    publish_lock(project, stage, Vec::new(), modules, change.lock_hash)
}

fn publish_lock(
    mut project: ExistingProject,
    stage: tempfile::TempDir,
    mut replacements: Vec<Replacement>,
    modules: Vec<LockedModule>,
    lock_hash: String,
) -> Result<OpenedProject, String> {
    let lock_bytes = project_lock::serialize(&modules)
        .map_err(|error| format!("Не удалось подготовить APClock. {error}"))?;
    // APClock публикуется последним и входит в ту же операцию отката, что
    // и документы. Резервные .back создаются только для выбранных документов.
    replacements.push(Replacement::prepare(
        stage.path(),
        project.lock_file.clone(),
        lock_hash,
        false,
        |path| {
            fs::write(path, &lock_bytes)
                .map_err(|error| format!("Не удалось записать APClock. {error}"))
        },
    )?);
    files::publish(stage, replacements)?;
    if let Ok(Some((lock, bytes))) = &mut project.lock {
        lock.modules = modules;
        *bytes = lock_bytes;
    }
    Ok(project.overview())
}

fn verify_project(project: &ExistingProject) -> Result<fs::File, String> {
    let mut guard = files::lock_project(&project.project_file)?;
    if sha256_hex(&files::read_locked_project(&mut guard)?) != project.document_hash {
        return Err(changed_project());
    }
    Ok(guard)
}

fn changed_project() -> String {
    "Файл .PrjPcb изменился. Проверьте обновления ещё раз.".into()
}

fn read_lock(project: &ExistingProject) -> Result<&(ProjectLock, Vec<u8>), String> {
    project
        .lock
        .as_ref()
        .map_err(Clone::clone)?
        .as_ref()
        .ok_or_else(|| "Для обновления модулей нужен файл .apclock рядом с проектом.".into())
}

fn checked_lock<'a>(
    project: &'a ExistingProject,
    expected: &str,
) -> Result<&'a ProjectLock, String> {
    let (lock, bytes) = read_lock(project)?;
    if sha256_hex(bytes) != expected {
        return Err(
            "APClock изменился. Откройте проект заново или проверьте обновления ещё раз.".into(),
        );
    }
    Ok(lock)
}

fn repository_tags<'a>(
    repositories: &'a mut RepositoryTags,
    repository: &str,
    cache: Option<&Path>,
) -> Result<&'a [Tag], String> {
    repositories
        .entry(repository.to_owned())
        .or_insert_with(|| {
            let repository = git::repository_address(repository)?;
            module_cache::tags(cache, repository, true)
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

fn current_index(versions: &[Tag], module: &LockedModule) -> Result<usize, String> {
    versions
        .iter()
        .position(|tag| tag.name == module.tag)
        .ok_or_else(|| {
            format!(
                "В репозитории отсутствует установленный тег «{}».",
                module.tag
            )
        })
}

fn version(module: &LockedModule, tag: &Tag) -> ModuleVersion {
    ModuleVersion {
        repository: module.repository.clone(),
        tag: tag.clone(),
    }
}

fn original_name(document: &str) -> &str {
    document.rsplit('/').next().unwrap_or_default()
}

fn module_target(
    project: &ExistingProject,
    document: &ProjectDocument,
    modules: &[LockedModule],
    index: usize,
) -> Result<PathBuf, String> {
    let module = modules.get(index).ok_or("Модуль отсутствует в APClock.")?;
    let file_name = module.file_name();
    let extension = Path::new(file_name)
        .extension()
        .and_then(|extension| extension.to_str());
    if !valid_file_name(file_name)
        || !extension.is_some_and(|extension| {
            extension.eq_ignore_ascii_case("PcbDoc") || extension.eq_ignore_ascii_case("SchDoc")
        })
    {
        return Err(format!(
            "Некорректное имя файла модуля «{}» в APClock.",
            module.name
        ));
    }
    if !document.references_root_file(file_name) {
        return Err(format!(
            "В .PrjPcb отсутствует ссылка на файл «{file_name}»."
        ));
    }
    if modules.iter().enumerate().any(|(other, module)| {
        other != index && module.file_name().to_lowercase() == file_name.to_lowercase()
    }) {
        return Err(format!(
            "Несколько записей APClock ссылаются на «{file_name}»."
        ));
    }
    Ok(project.directory().join(file_name))
}

fn document_extension(name: &str) -> &std::ffi::OsStr {
    Path::new(name).extension().unwrap_or_default()
}
