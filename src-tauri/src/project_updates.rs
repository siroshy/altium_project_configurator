//! Проверка и применение обновлений модулей открытого проекта.
//!
//! Проверка читает `.PrjPcb` и `.apclock`, получает теги каждого
//! репозитория (при необходимости через кэш) и сообщает доступную версию,
//! состояние файла и его целостность. Применение обновлений заранее готовит
//! новые версии документов и новый `.apclock` во временной папке, а затем
//! публикует их под блокировкой `.PrjPcb`.

use crate::{
    catalog::ModuleVersion,
    existing_project::{ExistingProject, OpenedProject},
    git::{self, Tag},
    module_cache,
    project::is_valid_file_name,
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

/// Результат проверки обновлений открытого проекта.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    /// Обзор проекта на момент проверки.
    project: OpenedProject,
    /// SHA-256 файла `.PrjPcb` для защиты от изменений перед обновлением.
    project_hash: String,
    /// Состояние каждого модуля из `.apclock`.
    modules: Vec<ModuleCheck>,
}

/// Состояние одного модуля проекта.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModuleCheck {
    /// Индекс модуля в списке `.apclock`.
    index: usize,
    /// Тег, на который можно обновить модуль или который считается текущим.
    available_tag: Option<Tag>,
    /// SHA-256 документа в папке проекта, если файл удалось прочитать.
    local_hash: Option<String>,
    /// Доступность обновления или ошибка получения версий.
    status: UpdateStatus,
    /// Совпадает ли локальный файл с исходным документом модуля.
    integrity: Integrity,
    /// Предупреждения, накопленные при проверке модуля.
    notices: Vec<String>,
}

/// Статус модуля относительно доступных тегов.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum UpdateStatus {
    /// В репозитории есть более новый тег.
    Available,
    /// Установлен самый новый тег из доступных.
    Current,
    /// Не удалось проверить теги или локальный файл.
    Unavailable,
}

/// Целостность документа модуля в папке проекта.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Integrity {
    /// Файл совпадает с исходным документом.
    Original,
    /// Файл отличается от исходного документа.
    Modified,
    /// Нет данных для сравнения или файл недоступен.
    Unknown,
}

/// Запрос на применение выбранных обновлений.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateRequest {
    /// Путь к открытому файлу `.PrjPcb`.
    project_file: PathBuf,
    /// SHA-256 `.apclock`, для которого выполнялась проверка.
    lock_hash: String,
    /// SHA-256 `.PrjPcb` на момент проверки.
    project_hash: String,
    /// Выбранные модули и ожидаемые теги с хешами локальных файлов.
    selections: Vec<ModuleSelection>,
    /// Создавать ли резервные копии `.back` перед заменой документов.
    generate_backups: bool,
}

/// Выбор одного модуля для обновления.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModuleSelection {
    /// Индекс модуля в `.apclock`.
    index: usize,
    /// Выбранный тег с идентификатором объекта.
    tag: Tag,
    /// SHA-256 локального документа до замены.
    local_hash: String,
}

/// Запрос на смену источника модуля в `.apclock`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryChange {
    /// Путь к открытому файлу `.PrjPcb`.
    project_file: PathBuf,
    /// SHA-256 `.apclock` на момент проверки.
    lock_hash: String,
    /// Индекс модуля в `.apclock`.
    index: usize,
    /// Новый Git-адрес или абсолютный путь к репозиторию.
    repository: String,
}

/// Кэш списков тегов в пределах одной команды: репозиторий не опрашивается
/// повторно для каждого модуля.
type RepositoryTags = HashMap<String, Result<Vec<Tag>, String>>;

/// Проверяет обновления всех модулей проекта.
///
/// Для каждого репозитория теги запрашиваются один раз; при ошибке сведения
/// о модулях сохраняются, а причина попадает в список замечаний.
pub fn check_project_updates(path: PathBuf, cache: Option<&Path>) -> Result<UpdateCheck, String> {
    let project = ExistingProject::read(path)?;
    let document = project.document.as_ref().map_err(Clone::clone)?;
    let (lock, _) = required_lock(&project)?;
    // Кэш тегов переиспользуется между модулями одного репозитория.
    let mut repositories = RepositoryTags::new();
    let modules = lock
        .modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            let target = module_document_path(&project, document, &lock.modules, index);
            let versions = cached_repository_tags(&mut repositories, &module.repository, cache);
            inspect_module(index, module, target, versions, cache)
        })
        .collect();
    Ok(UpdateCheck {
        project_hash: project.document_hash.clone(),
        project: project.overview(),
        modules,
    })
}

/// Проверяет один модуль: локальный файл, установленный и доступный теги.
fn inspect_module(
    index: usize,
    module: &LockedModule,
    target: Result<PathBuf, String>,
    versions: Result<&[Tag], String>,
    cache: Option<&Path>,
) -> ModuleCheck {
    let mut notices = Vec::new();
    // Сначала вычисляем хеш локального документа; ошибка не прерывает
    // проверку остальных сведений о модуле.
    let local_hash = record_notice(
        target.and_then(|target| files::regular_file_hash(&target)),
        &mut notices,
    );

    // Ищем установленный тег среди тегов репозитория. Если он не первый,
    // доступным обновлением считается самый новый тег (первый в списке).
    let installed = versions.and_then(|versions| {
        installed_tag_index(versions, module).map(|position| {
            (
                &versions[position],
                (position > 0).then(|| versions[0].clone()),
            )
        })
    });
    let installed = record_notice(installed, &mut notices);

    // Формат 1 без SHA-256 сверяем с документом из установленного тега.
    // Если тег удалён или источник недоступен, целостность остаётся неизвестной.
    let original = local_hash.as_ref().and_then(|_| {
        module.sha256.clone().or_else(|| {
            installed.as_ref().and_then(|(tag, _)| {
                record_notice(hash_installed_original(module, tag, cache), &mut notices)
            })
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

/// Сохраняет ошибку в `notices` и возвращает значение результата при успехе.
fn record_notice<T>(result: Result<T, String>, notices: &mut Vec<String>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            notices.push(error);
            None
        }
    }
}

/// Вычисляет SHA-256 исходного документа из установленного тега.
///
/// Используется для файлов старого формата `.apclock` без поля `sha256`.
/// Имя документа в теге должно совпадать с исходным именем модуля.
fn hash_installed_original(
    module: &LockedModule,
    tag: &Tag,
    cache: Option<&Path>,
) -> Result<String, String> {
    let (snapshot, metadata) = module_version(module, tag).open_snapshot(cache, false)?;
    if document_file_name(&metadata.document) != module.original_name {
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

/// Применяет выбранные обновления к существующему проекту.
///
/// Сначала подготавливаются замены документов и новый `.apclock`. Блокировка
/// `.PrjPcb` берётся только на время публикации, чтобы сетевые запросы и
/// копирование не мешали другим экземплярам приложения.
pub fn apply_project_updates(
    request: UpdateRequest,
    cache: Option<&Path>,
) -> Result<OpenedProject, String> {
    let project = ExistingProject::read(request.project_file)?;
    // Проект не должен измениться между проверкой и обновлением.
    if project.document_hash != request.project_hash {
        return Err(changed_project_message());
    }
    let document = project.document.as_ref().map_err(Clone::clone)?;
    let lock = lock_matching_hash(&project, &request.lock_hash)?;
    if request.selections.is_empty() {
        return Err("Отметьте модули для обновления.".into());
    }
    let stage = files::create_update_stage(project.directory())?;
    let mut modules = lock.modules.clone();
    let mut replacements = Vec::new();
    let mut repositories = RepositoryTags::new();
    let mut selected = HashSet::new();
    for selection in request.selections {
        if !selected.insert(selection.index) {
            return Err("Модуль выбран для обновления дважды.".into());
        }
        let target = module_document_path(&project, document, &modules, selection.index)?;
        let module = &mut modules[selection.index];
        // Перед подготовкой замены убеждаемся, что выбранный тег всё ещё
        // является самым новым в репозитории.
        let versions = cached_repository_tags(&mut repositories, &module.repository, cache)?;
        let latest = versions
            .first()
            .filter(|_| installed_tag_index(versions, module).is_ok_and(|index| index > 0));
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
        let (snapshot, metadata) = module_version(module, tag)
            .open_snapshot(cache, false)
            .map_err(|error| format!("«{}» ({}). {error}", module.name, tag.name))?;
        // Тип нового документа должен совпадать с типом заменяемого файла.
        let source_name = document_file_name(&metadata.document);
        let file_name = module.output_file_name();
        if !is_valid_file_name(source_name)
            || !file_extension(file_name).eq_ignore_ascii_case(file_extension(source_name))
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
        let hash = replacement.replacement_hash()?;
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
    let _guard = lock_and_verify_project(&project)?;
    publish_lock_file(project, stage, replacements, modules, request.lock_hash)
}

/// Меняет Git-адрес или локальный путь источника модуля.
///
/// Проверяется только формат адреса; доступность нового источника и
/// обновления проверяются отдельной командой. Изменение записывается в
/// `.apclock` с той же защитой от конкурентных изменений, что и обновления.
pub fn change_module_repository(change: RepositoryChange) -> Result<OpenedProject, String> {
    let repository = git::validate_repository_address(&change.repository)?;
    let project = ExistingProject::read(change.project_file)?;
    let lock = lock_matching_hash(&project, &change.lock_hash)?;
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
    let stage = files::create_update_stage(project.directory())?;
    let _guard = lock_and_verify_project(&project)?;
    publish_lock_file(project, stage, Vec::new(), modules, change.lock_hash)
}

/// Готовит и публикует новый `.apclock` вместе с заменами документов.
///
/// После успешной публикации обновляет разобранный `.apclock` в памяти и
/// возвращает свежий обзор проекта.
fn publish_lock_file(
    mut project: ExistingProject,
    stage: tempfile::TempDir,
    mut replacements: Vec<Replacement>,
    modules: Vec<LockedModule>,
    lock_hash: String,
) -> Result<OpenedProject, String> {
    let lock_bytes = project_lock::serialize_project_lock(&modules)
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
    files::publish_replacements(stage, replacements)?;
    if let Ok(Some((lock, bytes))) = &mut project.lock {
        lock.modules = modules;
        *bytes = lock_bytes;
    }
    Ok(project.overview())
}

/// Блокирует `.PrjPcb` и проверяет, что его содержимое не изменилось.
fn lock_and_verify_project(project: &ExistingProject) -> Result<fs::File, String> {
    let mut guard = files::lock_project_file(&project.project_file)?;
    if sha256_hex(&files::read_project_file(&mut guard)?) != project.document_hash {
        return Err(changed_project_message());
    }
    Ok(guard)
}

/// Формирует сообщение об изменении `.PrjPcb` после проверки обновлений.
fn changed_project_message() -> String {
    "Файл .PrjPcb изменился. Проверьте обновления ещё раз.".into()
}

/// Возвращает `.apclock` и его исходные байты или ошибку, если файла нет.
fn required_lock(project: &ExistingProject) -> Result<&(ProjectLock, Vec<u8>), String> {
    project
        .lock
        .as_ref()
        .map_err(Clone::clone)?
        .as_ref()
        .ok_or_else(|| "Для обновления модулей нужен файл .apclock рядом с проектом.".into())
}

/// Проверяет, что `.apclock` не изменился с момента проверки.
fn lock_matching_hash<'a>(
    project: &'a ExistingProject,
    expected: &str,
) -> Result<&'a ProjectLock, String> {
    let (lock, bytes) = required_lock(project)?;
    if sha256_hex(bytes) != expected {
        return Err(
            "APClock изменился. Откройте проект заново или проверьте обновления ещё раз.".into(),
        );
    }
    Ok(lock)
}

/// Возвращает теги репозитория, запрашивая их не более одного раза за команду.
fn cached_repository_tags<'a>(
    repositories: &'a mut RepositoryTags,
    repository: &str,
    cache: Option<&Path>,
) -> Result<&'a [Tag], String> {
    repositories
        .entry(repository.to_owned())
        .or_insert_with(|| {
            let repository = git::validate_repository_address(repository)?;
            module_cache::cached_tags(cache, repository, true)
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

/// Находит индекс установленного тега в отсортированном списке версий.
fn installed_tag_index(versions: &[Tag], module: &LockedModule) -> Result<usize, String> {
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

/// Создаёт описание версии модуля для чтения снимка выбранного тега.
fn module_version(module: &LockedModule, tag: &Tag) -> ModuleVersion {
    ModuleVersion {
        repository: module.repository.clone(),
        tag: tag.clone(),
    }
}

/// Возвращает последний сегмент пути документа в дереве Git.
fn document_file_name(document: &str) -> &str {
    document.rsplit('/').next().unwrap_or_default()
}

/// Проверяет файл модуля и возвращает путь к нему в папке проекта.
///
/// Модуль должен ссылаться на документ `.SchDoc` или `.PcbDoc` из корня
/// проекта, а имя файла не должно повторяться в `.apclock`.
fn module_document_path(
    project: &ExistingProject,
    document: &ProjectDocument,
    modules: &[LockedModule],
    index: usize,
) -> Result<PathBuf, String> {
    let module = modules.get(index).ok_or("Модуль отсутствует в APClock.")?;
    let file_name = module.output_file_name();
    let extension = Path::new(file_name)
        .extension()
        .and_then(|extension| extension.to_str());
    if !is_valid_file_name(file_name)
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
        other != index && module.output_file_name().to_lowercase() == file_name.to_lowercase()
    }) {
        return Err(format!(
            "Несколько записей APClock ссылаются на «{file_name}»."
        ));
    }
    Ok(project.directory().join(file_name))
}

/// Возвращает расширение файла без точки или пустую строку.
fn file_extension(name: &str) -> &std::ffi::OsStr {
    Path::new(name).extension().unwrap_or_default()
}
