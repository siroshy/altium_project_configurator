//! Тесты проверки и применения обновлений модулей проекта.

use super::*;
use crate::{existing_project, project_update_files, project_updates, storage::sha256_hex};

/// Открывает проект и возвращает его обзор в виде JSON.
fn overview(project: &Path) -> serde_json::Value {
    serde_json::to_value(existing_project::open(project.to_owned()).unwrap()).unwrap()
}

/// Проверяет обновления проекта и возвращает план в виде JSON.
fn check(project: &Path) -> serde_json::Value {
    serde_json::to_value(project_updates::check_project_updates(project.to_owned(), None).unwrap())
        .unwrap()
}

/// Применяет обновления выбранных модулей по плану проверки.
fn update(
    project: &Path,
    plan: &serde_json::Value,
    indexes: &[usize],
    backup: bool,
) -> Result<existing_project::OpenedProject, String> {
    // Собираем запрос из строк плана: индекс модуля, доступный тег и локальный хеш.
    let selections: Vec<_> = indexes
        .iter()
        .map(|index| {
            let row = &plan["modules"][*index];
            json!({ "index": index, "tag": row["availableTag"], "localHash": row["localHash"] })
        })
        .collect();
    let request = serde_json::from_value(json!({
        "projectFile": project,
        "projectHash": plan["projectHash"],
        "lockHash": plan["project"]["lockHash"],
        "selections": selections,
        "generateBackups": backup,
    }))
    .unwrap();
    project_updates::apply_project_updates(request, None)
}

/// Меняет источник модуля, используя хеш `.apclock` из обзора проекта.
fn change_source(
    project: &Path,
    snapshot: &serde_json::Value,
    index: usize,
    repository: &str,
) -> Result<existing_project::OpenedProject, String> {
    let request = serde_json::from_value(json!({
        "projectFile": project,
        "lockHash": snapshot["lockHash"],
        "index": index,
        "repository": repository,
    }))
    .unwrap();
    project_updates::change_module_repository(request)
}

/// Обновляет модуль старого формата с переименованием и проверяет откат,
/// резервные копии и сохранение ссылки в `.PrjPcb`.
#[test]
fn updates_a_selected_legacy_module_and_preserves_its_project_path() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let board = root.join("board");
    let schematic = root.join("schematic");
    module(&board, "Board.PcbDoc", "pcb");
    module(&schematic, "Power.SchDoc", "schematic");
    assemble(
        root,
        "Controller",
        vec![
            selected(schematic.to_str().unwrap(), "v1.0.0"),
            selected(board.to_str().unwrap(), "v2.0.0"),
        ],
    )
    .unwrap();
    let output = root.join("Controller");
    let project = output.join("Controller.PrjPcb");
    let project_content = fs::read(&project).unwrap();
    let lock_file = project.with_extension("apclock");
    // Удаляем sha256, чтобы проверить сверку со старым тегом v1.0.0.
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(&lock_file).unwrap()).unwrap();
    legacy["modules"][0]
        .as_object_mut()
        .unwrap()
        .remove("sha256");
    fs::write(&lock_file, serde_json::to_vec(&legacy).unwrap()).unwrap();

    // Git должен распознать v10 как более новый тег, даже если исходный файл
    // переименовали, а в проекте остался путь первоначальной версии.
    git_fixture(&schematic, &["mv", "Power.SchDoc", "New.SchDoc"]);
    fs::write(
        schematic.join("metadata/module.json"),
        json!({"name": "Питание", "type": "schematic", "document": "New.SchDoc"}).to_string(),
    )
    .unwrap();
    fs::write(schematic.join("New.SchDoc"), b"new source").unwrap();
    git_fixture(&schematic, &["commit", "-qam", "rename source"]);
    git_fixture(&schematic, &["tag", "v10.0.0"]);

    // Локальное изменение документа и старая резервная копия с первым именем.
    let destination = output.join("Power.SchDoc");
    fs::write(&destination, b"local modification").unwrap();
    fs::write(output.join("Power.SchDoc.back"), b"earlier backup").unwrap();
    let plan = check(&project);
    assert_eq!(plan["modules"][0]["integrity"], "modified");
    assert_eq!(plan["modules"][0]["status"], "available");
    assert_eq!(plan["modules"][0]["availableTag"]["name"], "v10.0.0");
    assert_eq!(plan["modules"][1]["status"], "current");

    // Перемещённый тег должен отклонить обновление до публикации.
    git_fixture(&schematic, &["tag", "-f", "v10.0.0", "v2.0.0"]);
    let error = update(&project, &plan, &[0], true).err().unwrap();
    assert!(error.contains("Доступный тег"), "{error}");
    git_fixture(&schematic, &["tag", "-f", "v10.0.0", "HEAD"]);

    // Файл, изменённый после проверки, откатывает публикацию.
    fs::write(&destination, b"another local modification").unwrap();
    let error = update(&project, &plan, &[0], true).err().unwrap();
    assert!(error.contains("после проверки"), "{error}");
    assert!(!output.join("Power.SchDoc.1.back").exists());
    update(&project, &check(&project), &[0], true).unwrap();

    let opened = overview(&project);
    assert_eq!(opened["modules"][0]["tag"], "v10.0.0");
    assert_eq!(opened["modules"][0]["name"], "Питание");
    assert_eq!(opened["modules"][0]["originalName"], "New.SchDoc");
    assert_eq!(opened["modules"][0]["customName"], "Power.SchDoc");
    assert_eq!(opened["modules"][0]["sha256"], sha256_hex(b"new source"));
    assert_eq!(opened["modules"][1]["tag"], "v2.0.0");
    assert_eq!(fs::read(&project).unwrap(), project_content);
    assert_eq!(fs::read(destination).unwrap(), b"new source");
    // Существующая копия .back не перезаписывается, новая получает номер .1.back.
    assert_eq!(
        fs::read(output.join("Power.SchDoc.back")).unwrap(),
        b"earlier backup"
    );
    assert_eq!(
        fs::read(output.join("Power.SchDoc.1.back")).unwrap(),
        b"another local modification"
    );
    assert_eq!(check(&project)["modules"][0]["integrity"], "original");
}

/// Меняет источник модуля независимо от установленной версии и проверяет
/// отклонение относительного пути и обновление с нового источника.
#[test]
fn changes_a_local_or_remote_source_independently_of_the_installed_version() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let repository = root.join("old-location");
    module(&repository, "Board.PcbDoc", "pcb");
    assemble(
        root,
        "Controller",
        vec![selected(repository.to_str().unwrap(), "v1.0.0")],
    )
    .unwrap();

    let project = root.join("Controller/Controller.PrjPcb");
    let initial = check(&project);
    // Перемещаем репозиторий и правим документ: старый источник недоступен.
    let relocated = root.join("new-location");
    fs::rename(&repository, &relocated).unwrap();
    fs::write(root.join("Controller/Board.PcbDoc"), b"edited").unwrap();
    let offline = check(&project);
    assert_eq!(offline["modules"][0]["status"], "unavailable");
    assert_eq!(offline["modules"][0]["integrity"], "modified");

    // Смена источника сохраняет тег и хеш установленной версии.
    let url = "https://git.example.com/board.git";
    change_source(&project, &initial["project"], 0, url).unwrap();
    let current = overview(&project);
    assert_eq!(current["modules"][0]["repository"], url);
    assert_eq!(current["modules"][0]["tag"], "v1.0.0");
    assert_eq!(
        current["modules"][0]["sha256"],
        initial["project"]["modules"][0]["sha256"]
    );
    assert!(change_source(&project, &current, 0, "../relative-location").is_err());
    // Возвращаем доступный локальный репозиторий и обновляем модуль.
    change_source(&project, &current, 0, relocated.to_str().unwrap()).unwrap();
    assert!(update(&project, &initial, &[0], false).is_err());

    let plan = check(&project);
    assert_eq!(plan["modules"][0]["status"], "available");
    update(&project, &plan, &[0], false).unwrap();
    assert_eq!(
        fs::read(root.join("Controller/Board.PcbDoc")).unwrap(),
        b"second version"
    );
    assert!(!root.join("Controller/Board.PcbDoc.back").exists());
}

/// Проверяет откат уже заменённых файлов и удаление резервных копий,
/// если более поздний файл изменился до публикации.
#[test]
fn rolls_back_previous_files_and_backups_when_a_later_file_changes() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let first = root.join("first.SchDoc");
    let second = root.join("second.SchDoc");
    fs::write(&first, b"original").unwrap();
    fs::write(&second, b"original").unwrap();
    let stage = project_update_files::create_update_stage(root).unwrap();
    let replacements = [&first, &second]
        .into_iter()
        .map(|target| {
            project_update_files::Replacement::prepare(
                stage.path(),
                target.to_owned(),
                sha256_hex(b"original"),
                true,
                |path| fs::write(path, b"update").map_err(|error| error.to_string()),
            )
            .unwrap()
        })
        .collect();
    // Меняем второй файл после подготовки, чтобы публикация упала на нём.
    fs::write(&second, b"edit from Altium").unwrap();
    assert!(project_update_files::publish_replacements(stage, replacements).is_err());
    assert_eq!(fs::read(first).unwrap(), b"original");
    assert_eq!(fs::read(second).unwrap(), b"edit from Altium");
    assert!(!root.join("first.SchDoc.back").exists());
    assert!(!root.join("second.SchDoc.back").exists());
}
