//! Интеграционные тесты приложения: сборка проекта, настройки,
//! каталоги, кэш модулей и обновления существующих проектов.

use crate::{
    catalog::{CatalogImport, ModulePreview, ModuleVersion},
    git, module_cache, project, project_repository,
    settings::UserSettings,
    standard_catalog,
    workspace::WorkspaceSettings,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::json;
use std::{fs, path::Path, process::Command};

#[path = "project_update_tests.rs"]
mod project_update_tests;

/// Выполняет команду Git в тестовом репозитории от имени тестового пользователя.
fn git_fixture(repository: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repository)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "tag.gpgSign=false",
        ])
        .args(args)
        .output()
        .expect("Git is required for catalog tests");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

/// Проверяет ветку, последний коммит и теги на HEAD, а также скрытие
/// служебных параметров проекта.
#[test]
fn shows_release_status_from_tags_at_head_and_hides_internal_parameters() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let project_file = root.join("Controller.PrjPcb");
    fs::write(
        &project_file,
        "[Parameter1]\nName=t_TEMPLATEVERSION\nValue=2.1\n[Parameter2]\nName=Reviewer\nValue=Инженер\n",
    ).unwrap();
    let overview = || {
        serde_json::to_value(crate::existing_project::open(project_file.clone()).unwrap()).unwrap()
    };

    let project = overview();
    assert!(project["git"].is_null());
    let parameters = project["parameters"].as_array().unwrap();
    assert!(parameters
        .iter()
        .all(|parameter| parameter["value"] != "2.1"));
    assert!(parameters
        .iter()
        .any(|parameter| parameter["label"] == "Reviewer"));

    git_fixture(root, &["init", "--template=", "-q"]);
    git_fixture(root, &["symbolic-ref", "HEAD", "refs/heads/release"]);
    let empty = overview();
    assert_eq!(empty["git"]["branch"], "release");
    assert!(empty["git"]["commit"].is_null());

    git_fixture(root, &["add", "--", "Controller.PrjPcb"]);
    git_fixture(root, &["commit", "-qm", "Первый выпуск"]);
    let initial = overview();
    let commit = &initial["git"]["commit"];
    assert_eq!(initial["git"]["branch"], "release");
    assert_eq!(commit["subject"], "Первый выпуск");
    assert_eq!(
        commit["shortHash"],
        git_fixture(root, &["rev-parse", "--short", "HEAD"])
    );
    assert_eq!(
        commit["committedAt"],
        git_fixture(root, &["log", "-1", "--format=%cI"])
    );
    assert_eq!(commit["tagged"], false);

    git_fixture(root, &["tag", "-am", "Выпуск", "v1"]);
    assert_eq!(overview()["git"]["commit"]["tagged"], true);
    git_fixture(
        root,
        &["commit", "--allow-empty", "-qm", "Следующая версия"],
    );
    assert_eq!(overview()["git"]["commit"]["tagged"], false);

    git_fixture(root, &["checkout", "--detach", "v1", "--"]);
    let detached = overview();
    assert!(detached["git"]["branch"].is_null());
    assert_eq!(detached["git"]["commit"]["tagged"], true);
}

/// Создаёт тестовый Git-репозиторий модуля с двумя тегами `v1.0.0` и `v2.0.0`.
fn module(path: &Path, filename: &str, kind: &str) {
    fs::create_dir_all(path.join("metadata")).unwrap();
    git_fixture(path, &["init", "--template=", "-q"]);
    fs::write(
        path.join("metadata/module.json"),
        json!({
            "name": "Тестовый модуль",
            "type": kind,
            "category": "Тест",
            "document": filename,
            "image": "metadata/preview.png"
        })
        .to_string(),
    )
    .unwrap();
    // Изображение 1 × 1 для проверки загрузки предпросмотра из тега.
    let preview = STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPQ9gn4DwADNAHHLFqyXgAAAABJRU5ErkJggg==")
        .unwrap();
    fs::write(path.join("metadata/preview.png"), preview).unwrap();
    fs::write(path.join(filename), "first version").unwrap();
    git_fixture(path, &["add", "."]);
    git_fixture(path, &["commit", "-qm", "first version"]);
    git_fixture(path, &["tag", "-am", "version 1", "v1.0.0"]);
    fs::write(path.join(filename), "second version").unwrap();
    git_fixture(path, &["commit", "-qam", "second version"]);
    git_fixture(path, &["tag", "v2.0.0"]);
}

/// Записывает тестовый JSON-каталог в файл и возвращает адрес его репозитория.
fn catalog(path: &Path, repository: &str) -> String {
    fs::write(
        path,
        json!({
            "schemaVersion": 1,
            "name": "Тестовый каталог",
            "repositories": [{"url": repository}]
        })
        .to_string(),
    )
    .unwrap();
    let value = serde_json::to_value(CatalogImport::from_file(path).unwrap()).unwrap();
    value["repositories"][0].as_str().unwrap().to_owned()
}

/// Возвращает JSON-описание выбранной версии модуля для запроса сборки.
fn selected(repository: &str, tag_name: &str) -> serde_json::Value {
    let tags = git::remote_tags(repository).unwrap();
    assert_eq!(
        tags.iter().map(|tag| tag.name.as_str()).collect::<Vec<_>>(),
        ["v2.0.0", "v1.0.0"]
    );
    let tag = tags.into_iter().find(|tag| tag.name == tag_name).unwrap();
    json!({ "repository": repository, "tag": tag })
}

/// Собирает проект из переданных модулей без кэша.
fn assemble(
    destination: &Path,
    name: &str,
    modules: Vec<serde_json::Value>,
) -> Result<project::BuildResult, String> {
    let request = serde_json::from_value(json!({
        "destination": destination,
        "name": name,
        "modules": modules,
    }))
    .unwrap();
    project::build(request, None)
}

/// Проверяет переименование выходных документов, отклонение недопустимых имён
/// и конфликтов имён без создания проекта.
#[test]
fn renames_only_project_outputs_and_checks_filename_collisions() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let board_repo = root.join("board");
    let first_repo = root.join("first");
    let second_repo = root.join("second");
    module(&board_repo, "Board.PcbDoc", "pcb");
    module(&first_repo, "metadata/Sheet.SchDoc", "schematic");
    module(&second_repo, "Sheet.SchDoc", "schematic");

    let mut board = selected(board_repo.to_str().unwrap(), "v2.0.0");
    let mut first = selected(first_repo.to_str().unwrap(), "v2.0.0");
    let mut second = selected(second_repo.to_str().unwrap(), "v2.0.0");
    board["outputStem"] = json!("Плата.v2");
    first["outputStem"] = json!("  Power  ");

    // Проверяем повторную сборку после ошибки: невалидные имена и коллизии
    // не должны публиковать проект и мешать исправлению.
    for (stem, expected) in [
        ("power", "Несколько модулей"),
        ("../escape", "несовместимо"),
        ("NUL", "несовместимо"),
    ] {
        second["outputStem"] = json!(stem);
        let error = assemble(
            root,
            "Controller",
            vec![board.clone(), first.clone(), second.clone()],
        )
        .err()
        .unwrap();
        assert!(error.contains(expected), "{error}");
        assert!(!root.join("Controller").exists());
        assert!(!root.join("escape.SchDoc").exists());
    }

    second["outputStem"] = json!(" ");
    assemble(root, "Controller", vec![board, first, second]).unwrap();
    let output = root.join("Controller");
    let contents = fs::read_to_string(output.join("Controller.PrjPcb")).unwrap();
    for filename in ["Плата.v2.PcbDoc", "Power.SchDoc", "Sheet.SchDoc"] {
        assert_eq!(
            fs::read_to_string(output.join(filename)).unwrap(),
            "second version"
        );
        assert!(contents.contains(&format!("DocumentPath={filename}\r\n")));
    }
    assert!(!output.join("Board.PcbDoc").exists());
    assert!(!contents.contains("DocumentPath=Board.PcbDoc"));
    assert!(board_repo.join("Board.PcbDoc").exists());
    assert!(first_repo.join("metadata/Sheet.SchDoc").exists());
    assert!(!first_repo.join("Power.SchDoc").exists());

    let lock: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("Controller.apclock")).unwrap()).unwrap();
    let sha256 = crate::storage::sha256_hex(b"second version");
    assert_eq!(
        lock,
        json!({
            "schemaVersion": 1,
            "modules": [
                {
                    "repository": board_repo,
                    "tag": "v2.0.0",
                    "name": "Тестовый модуль",
                    "customName": "Плата.v2.PcbDoc",
                    "originalName": "Board.PcbDoc",
                    "sha256": sha256
                },
                {
                    "repository": first_repo,
                    "tag": "v2.0.0",
                    "name": "Тестовый модуль",
                    "customName": "Power.SchDoc",
                    "originalName": "Sheet.SchDoc",
                    "sha256": sha256
                },
                {
                    "repository": second_repo,
                    "tag": "v2.0.0",
                    "name": "Тестовый модуль",
                    "customName": null,
                    "originalName": "Sheet.SchDoc",
                    "sha256": sha256
                }
            ]
        })
    );
}

/// Проверяет варианты инициализации Git: пустой репозиторий, README и
/// рабочую ветку с коммитом файлов проекта.
#[test]
fn initializes_project_repositories_with_the_selected_commit_history() {
    const ISOLATED_GIT_CONFIG: &str = "ALTIUM_TEST_PROJECT_REPOSITORY";
    if std::env::var_os(ISOLATED_GIT_CONFIG).is_none() {
        let workspace = tempfile::tempdir().unwrap();
        let config = workspace.path().join("gitconfig");
        fs::write(&config, "[user]\nname = Test\nemail = test@example.com\n").unwrap();
        // Запускаем этот тест с отдельной конфигурацией Git: настройки автора
        // не должны зависеть от окружения разработчика или меняться для других тестов.
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::initializes_project_repositories_with_the_selected_commit_history",
                "--nocapture",
            ])
            .env(ISOLATED_GIT_CONFIG, "1")
            .env("GIT_CONFIG_GLOBAL", config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let board = root.join("board");
    module(&board, "Board.PcbDoc", "pcb");
    let board = selected(board.to_str().unwrap(), "v2.0.0");
    let origin = root.join("пустой origin.git");
    fs::create_dir(&origin).unwrap();
    git_fixture(&origin, &["init", "--bare", "--template=", "-q"]);

    let build = |name, repository| {
        let request = serde_json::from_value(json!({
            "destination": root,
            "name": name,
            "modules": [&board],
            "repository": repository
        }))
        .unwrap();
        project::build(request, None).unwrap();
        root.join(name)
    };

    let empty = build("Empty", json!({"action": "empty", "mainBranch": "main"}));
    assert!(!empty.join("README.md").exists());
    assert_eq!(
        git_fixture(&empty, &["symbolic-ref", "--short", "HEAD"]),
        "main"
    );
    assert_eq!(
        git_fixture(&empty, &["for-each-ref", "--format=%(refname)"]),
        ""
    );
    assert_eq!(git_fixture(&empty, &["remote"]), "");

    let readme = build(
        "Readme",
        json!({"action": "readme", "mainBranch": "trunk", "origin": &origin}),
    );
    assert_eq!(
        git_fixture(&readme, &["symbolic-ref", "--short", "HEAD"]),
        "trunk"
    );
    assert_eq!(git_fixture(&readme, &["log", "--format=%s"]), "Init");
    assert_eq!(
        git_fixture(&readme, &["ls-tree", "--name-only", "HEAD"]),
        "README.md"
    );
    assert_eq!(
        git_fixture(&readme, &["remote", "get-url", "origin"]),
        origin.to_str().unwrap()
    );
    assert!(readme.join("Readme.PrjPcb").exists());

    let development = build(
        "Development",
        json!({
            "action": "development",
            "mainBranch": "release",
            "developmentBranch": "feature/template",
            "templateCommitMessage": "Добавить плату и проект",
            "origin": &origin
        }),
    );
    assert_eq!(
        git_fixture(&development, &["symbolic-ref", "--short", "HEAD"]),
        "feature/template"
    );
    assert_eq!(
        git_fixture(&development, &["log", "--format=%s"]),
        "Добавить плату и проект\nInit"
    );
    assert_eq!(
        git_fixture(&development, &["ls-tree", "--name-only", "release"]),
        "README.md"
    );
    assert_eq!(
        git_fixture(
            &development,
            &["diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD"]
        ),
        "Board.PcbDoc\nDevelopment.PrjPcb\nDevelopment.apclock"
    );
    assert_eq!(
        fs::read_to_string(development.join("README.md")).unwrap(),
        "# Development\n"
    );
    assert_eq!(git_fixture(&development, &["status", "--porcelain"]), "");
    assert!(project_repository::verify_empty_origin(origin.to_str().unwrap()).is_ok());
}

/// Проверяет отказ от непустого origin и некорректных параметров Git до
/// публикации проекта.
#[test]
fn rejects_nonempty_origin_and_invalid_git_options_before_publishing_project() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let board = root.join("board");
    module(&board, "Board.PcbDoc", "pcb");
    let tag_only_origin = root.join("tags.git");
    fs::create_dir(&tag_only_origin).unwrap();
    git_fixture(&tag_only_origin, &["init", "--bare", "--template=", "-q"]);
    git_fixture(
        &board,
        &[
            "push",
            "--quiet",
            tag_only_origin.to_str().unwrap(),
            "refs/tags/v2.0.0",
        ],
    );
    assert!(
        project_repository::verify_empty_origin(tag_only_origin.to_str().unwrap())
            .unwrap_err()
            .contains("ветки или теги")
    );
    let missing = root.join("missing.git");
    assert!(
        project_repository::verify_empty_origin(missing.to_str().unwrap())
            .unwrap_err()
            .contains("Не удалось проверить origin")
    );

    let board = selected(board.to_str().unwrap(), "v2.0.0");
    for (repository, error) in [
        (
            json!({"action": "empty", "mainBranch": "main", "origin": &tag_only_origin}),
            "ветки или теги",
        ),
        (
            json!({"action": "empty", "mainBranch": "bad branch"}),
            "имя основной ветки",
        ),
        (
            json!({"action": "development", "mainBranch": "main", "developmentBranch": "main", "templateCommitMessage": "Шаблон"}),
            "разные имена",
        ),
        (
            json!({"action": "development", "mainBranch": "main", "developmentBranch": "dev", "templateCommitMessage": "  "}),
            "сообщение второго коммита",
        ),
    ] {
        let request = serde_json::from_value(json!({
            "destination": root,
            "name": "Rejected",
            "modules": [&board],
            "repository": repository
        }))
        .unwrap();
        assert!(project::build(request, None).err().unwrap().contains(error));
        assert!(!root.join("Rejected").exists());
    }
}

/// Проверяет сборку схем из каталогов и платы из стандартных модулей,
/// предпросмотр модуля и исключение сборки без платы.
#[test]
fn assembles_tagged_schematics_and_a_selected_standard_board() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    module(&root.join("first"), "Первый.SchDoc", "schematic");
    module(&root.join("second"), "Second.SchDoc", "schematic");
    let first = catalog(
        &root.join("first.json"),
        root.join("first").to_str().unwrap(),
    );
    let second = catalog(
        &root.join("second.json"),
        root.join("second").to_str().unwrap(),
    );
    let user_data_directory = root.join(".altium_pc");
    let standard_board = user_data_directory.join("defaults/Платы/standard board");
    module(&standard_board, "Standard.PcbDoc", "pcb");
    let standard = serde_json::to_value(standard_catalog::load_standard_catalog(
        &user_data_directory,
    ))
    .unwrap();
    let board_address = standard["repositories"][0].as_str().unwrap();
    assert_eq!(Path::new(board_address), standard_board);
    let board = selected(board_address, "v1.0.0");

    let old = selected(&first, "v1.0.0");
    let current = selected(&second, "v2.0.0");
    let version: ModuleVersion = serde_json::from_value(old.clone()).unwrap();
    let preview = serde_json::to_value(ModulePreview::load(&version, None).unwrap()).unwrap();
    assert_eq!(preview["metadata"]["document"], "Первый.SchDoc");
    assert!(preview["image"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png;base64,"));

    let missing_board = assemble(root, "Без платы", vec![old.clone()])
        .err()
        .unwrap();
    assert!(missing_board.contains("Выберите плату"));
    assert!(!root.join("Без платы").exists());

    assemble(root, "Контроллер", vec![old, current, board]).unwrap();
    let project = root.join("Контроллер");
    assert_eq!(
        fs::read(project.join("Первый.SchDoc")).unwrap(),
        b"first version"
    );
    assert_eq!(
        fs::read(project.join("Second.SchDoc")).unwrap(),
        b"second version"
    );
    assert_eq!(
        fs::read(project.join("Standard.PcbDoc")).unwrap(),
        b"first version"
    );
    let contents = fs::read_to_string(project.join("Контроллер.PrjPcb")).unwrap();
    for filename in ["Первый.SchDoc", "Second.SchDoc", "Standard.PcbDoc"] {
        assert!(contents.contains(&format!("DocumentPath={filename}\r\n")));
    }
    let lock: serde_json::Value =
        serde_json::from_slice(&fs::read(project.join("Контроллер.apclock")).unwrap()).unwrap();
    assert_eq!(lock["modules"][0]["tag"], "v1.0.0");
    assert_eq!(lock["modules"][1]["tag"], "v2.0.0");
    assert_eq!(lock["modules"][2]["repository"], board_address);
    assert_eq!(lock["modules"][2]["tag"], "v1.0.0");
    assert_eq!(fs::read_dir(&project).unwrap().count(), 5);
}

/// Проверяет поиск стандартных модулей в папке `defaults` без рабочей копии
/// Git и без подключения пользовательских каталогов.
#[test]
fn scans_standard_modules_without_user_catalogs_or_a_working_tree() {
    let workspace = tempfile::tempdir().unwrap();
    let directory = workspace.path();
    let defaults = directory.join("defaults");
    let empty = serde_json::to_value(standard_catalog::load_standard_catalog(directory)).unwrap();
    assert_eq!(empty["name"], "Стандартные модули");
    assert_eq!(empty["repositories"], json!([]));
    assert!(empty.get("error").is_none());
    assert!(!defaults.exists());
    assert!(!directory.join("settings.json").exists());

    let source = directory.join("source");
    module(&source, "Standard.SchDoc", "schematic");
    fs::create_dir_all(defaults.join("ordinary folder")).unwrap();
    let bare = defaults.join("standard.git");
    git_fixture(
        directory,
        &[
            "clone",
            "--bare",
            source.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(&source, defaults.join("external link")).unwrap();

    let loaded = serde_json::to_value(standard_catalog::load_standard_catalog(directory)).unwrap();
    assert_eq!(loaded["id"], empty["id"]);
    assert_eq!(loaded["repositories"], json!([bare]));
    assert_eq!(git::remote_tags(bare.to_str().unwrap()).unwrap().len(), 2);
    assert!(!directory.join("settings.json").exists());
}

/// Проверяет, что проект принимает ровно одну печатную плату.
#[test]
fn accepts_one_catalog_pcb_and_rejects_two() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let first = root.join("first");
    let second = root.join("second");
    module(&first, "First.PcbDoc", "pcb");
    module(&second, "Second.PcbDoc", "pcb");
    let first = selected(first.to_str().unwrap(), "v1.0.0");
    let second = selected(second.to_str().unwrap(), "v2.0.0");

    assert!(assemble(root, "Two", vec![first.clone(), second])
        .err()
        .unwrap()
        .contains("одну плату"));
    assert!(!root.join("Two").exists());
    assemble(root, "One", vec![first]).unwrap();
    assert!(root.join("One/First.PcbDoc").is_file());
    assert!(!root.join("One/default.PcbDoc").exists());
}

/// Проверяет отказ от перезаписи существующей папки и использования
/// перемещённого тега.
#[test]
fn preserves_existing_project_and_rejects_a_moved_tag() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let repository = root.join("module");
    module(&repository, "Module.SchDoc", "schematic");
    let old = selected(repository.to_str().unwrap(), "v1.0.0");
    git_fixture(&repository, &["tag", "-f", "v1.0.0"]);
    assert!(assemble(root, "New", vec![old])
        .err()
        .unwrap()
        .contains("Тег «v1.0.0» изменился"));
    assert!(!root.join("New").exists());

    let existing = root.join("Existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("Existing.PrjPcb"), "existing project").unwrap();
    assert!(assemble(root, "Existing", vec![])
        .err()
        .unwrap()
        .contains("уже существует"));
    assert_eq!(
        fs::read(existing.join("Existing.PrjPcb")).unwrap(),
        b"existing project"
    );
}

/// Проверяет, что команда полей проекта возвращает только видимые поля
/// с непустыми подсказками.
#[test]
fn project_fields_command_returns_visible_fields_with_help() {
    let groups = serde_json::to_value(crate::project_fields()).unwrap();
    let groups = groups.as_array().unwrap();
    assert!(!groups.is_empty());
    for group in groups {
        let fields = group["fields"].as_array().unwrap();
        assert!(!fields.is_empty());
        assert!(fields
            .iter()
            .all(|field| field["key"] != "t_TemplateVersion"));
        assert!(fields.iter().all(|field| field["help"]
            .as_str()
            .is_some_and(|help| !help.trim().is_empty())));
    }
}

/// Проверяет порядок параметров `.PrjPcb`, подстановку имени проекта,
/// значений формы, значений по умолчанию и пустых полей.
#[test]
fn exports_template_parameters_in_order_with_defaults_and_blank_fields() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let board = root.join("board");
    module(&board, "Board.PcbDoc", "pcb");
    let board = selected(board.to_str().unwrap(), "v2.0.0");
    let request = serde_json::from_value(json!({
        "destination": root,
        "name": "Контроллер",
        "modules": [board],
        "parameters": {
            "p_Name": "Другое имя",
            "p_Revision": "B",
            "s_Developer": "Иванов И. И.",
            "s_DateDeveloped": "02.2027",
            "s_PCB_Thickness": "1.6",
            "t_TemplateVersion": "9.0"
        }
    }))
    .unwrap();
    project::build(request, None).unwrap();
    let contents = fs::read_to_string(root.join("Контроллер/Контроллер.PrjPcb")).unwrap();
    assert!(contents.contains("[Parameter1]\r\nName=p_Name\r\nValue=Контроллер\r\n"));
    assert!(contents.contains("[Parameter2]\r\nName=p_Revision\r\nValue=B\r\n"));
    assert!(contents.contains("[Parameter3]\r\nName=p_Version\r\nValue=1\r\n"));
    assert!(contents.contains("[Parameter4]\r\nName=s_Developer\r\nValue=Иванов И. И.\r\n"));
    assert!(contents.contains("Name=s_Inspector\r\nValue=\r\n"));
    assert!(contents.contains("Name=s_DateDeveloped\r\nValue=02.2027\r\n"));
    assert!(contents.contains("Name=s_PCB_Thickness\r\nValue=1.6\r\n"));
    assert!(contents.contains("Name=s_PCB_FoilThickness\r\nValue=\r\n"));
    assert!(contents.contains("Name=s_NameAssembly1\r\nValue==s_Name1\r\n"));
    assert!(contents.contains("[Parameter27]\r\nName=t_TemplateVersion\r\nValue=2.1\r\n"));
    assert_eq!(contents.matches("[Parameter").count(), 27);
}

/// Проверяет отклонение многострочного значения параметра до создания папки.
#[test]
fn rejects_multiline_project_parameter_before_creating_output() {
    let workspace = tempfile::tempdir().unwrap();
    let request = serde_json::from_value(json!({
        "destination": workspace.path(),
        "name": "Controller",
        "modules": [],
        "parameters": { "s_Inspector": "Иванов\r\n[Document2]" }
    }))
    .unwrap();
    let error = project::build(request, None).err().unwrap();
    assert!(error.contains("Проверивший проект"));
    assert_eq!(fs::read_dir(workspace.path()).unwrap().count(), 0);
}

/// Проверяет сохранение настроек и неизменность файла при ошибке проверки.
#[test]
fn persists_user_settings_and_preserves_them_when_validation_fails() {
    let workspace = tempfile::tempdir().unwrap();
    let directory = workspace.path().join(".altium_pc");
    let defaults = serde_json::to_value(UserSettings::load(&directory).unwrap()).unwrap();
    assert_eq!(defaults["theme"], "dark");
    assert_eq!(defaults["cacheModules"], false);
    assert!(defaults.get("git").is_none());

    let preferences = json!({
        "theme": "light",
        "accent": "#456abc",
        "projectDirectory": workspace.path(),
        "catalogs": [workspace.path().join("Каталог.json")],
        "cacheModules": true,
        "projectDefaults": {"s_Developer": "Иванов И. И.", "s_PCB_Thickness": ""},
        "git": {
            "action": "development",
            "mainBranch": "stable",
            "developmentBranch": "work",
            "templateCommitMessage": "Добавить файлы проекта"
        }
    });
    let settings: UserSettings = serde_json::from_value(preferences.clone()).unwrap();
    settings.save(&directory).unwrap();

    let mut invalid = preferences.clone();
    invalid["projectDirectory"] = json!("relative/path");
    let settings: UserSettings = serde_json::from_value(invalid).unwrap();
    assert!(settings.save(&directory).is_err());
    assert_eq!(
        serde_json::to_value(UserSettings::load(&directory).unwrap()).unwrap(),
        preferences
    );
}

/// Проверяет удаление устаревших значений по умолчанию для конкретного проекта
/// при чтении и сохранении настроек.
#[test]
fn drops_legacy_project_specific_defaults_and_keeps_reusable_values() {
    let workspace = tempfile::tempdir().unwrap();
    let settings_path = workspace.path().join("settings.json");
    let reusable = json!({
        "s_Developer": "Иванов И. И.",
        "s_NamePCB1": "=s_Name2",
        "s_PCB_Thickness": "1.5"
    });
    let mut legacy_defaults = reusable.clone();
    for key in [
        "p_Name",
        "p_Revision",
        "p_Version",
        "p_Code",
        "p_CodePCB",
        "s_Name1",
        "s_Name2",
        "s_DateDeveloped",
        "s_HelpNumber",
        "s_WeightAll",
        "s_WeightPCB",
    ] {
        legacy_defaults[key] = json!("Устаревшее значение");
    }
    let legacy_settings = json!({"projectDefaults": legacy_defaults});
    fs::write(&settings_path, legacy_settings.to_string()).unwrap();

    let loaded = UserSettings::load(workspace.path()).unwrap();
    let loaded = serde_json::to_value(loaded).unwrap();
    assert_eq!(loaded["projectDefaults"], reusable);
    assert!(loaded.get("git").is_none());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&settings_path).unwrap()).unwrap(),
        legacy_settings
    );

    let submitted: UserSettings = serde_json::from_value(legacy_settings).unwrap();
    submitted.save(workspace.path()).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(settings_path).unwrap()).unwrap();
    assert_eq!(saved["projectDefaults"], reusable);
}

/// Проверяет сохранение цветовых переопределений для обеих тем и отказ от
/// некорректного цвета.
#[test]
fn persists_palette_overrides_for_both_themes_and_rejects_invalid_colors() {
    let workspace = tempfile::tempdir().unwrap();
    let preferences = json!({
        "theme": "system",
        "appearance": {
            "preset": "iris",
            "dark": {"background": "#211D2B", "accent": "#aa99ee"},
            "light": {"surface": "#faf9ff", "text": "#28243a"}
        }
    });
    let settings: UserSettings = serde_json::from_value(preferences.clone()).unwrap();
    settings.save(workspace.path()).unwrap();

    let mut invalid = preferences.clone();
    invalid["appearance"]["light"]["text"] = json!("red");
    let settings: UserSettings = serde_json::from_value(invalid).unwrap();
    assert!(settings
        .save(workspace.path())
        .unwrap_err()
        .contains("Текст"));

    let loaded = serde_json::to_value(UserSettings::load(workspace.path()).unwrap()).unwrap();
    assert_eq!(loaded["theme"], preferences["theme"]);
    assert_eq!(loaded["appearance"], preferences["appearance"]);
    assert!(loaded.get("accent").is_none());
}

/// Проверяет отклонение относительных путей в каталогах и допустимость
/// сетевых Git-адресов.
#[test]
fn rejects_relative_repository_paths_in_catalogs() {
    for relative in [
        "module",
        "./module",
        "../module",
        "C:module",
        "file://./module",
    ] {
        let contents = json!({
            "schemaVersion": 1,
            "name": "Каталог",
            "repositories": [{"url": relative}]
        });
        assert!(
            CatalogImport::from_contents(contents.to_string()).is_err(),
            "{relative}"
        );
    }

    for remote in [
        "https://git.example.com/module.git",
        "git@git.example.com:modules/module.git",
    ] {
        assert_eq!(git::validate_repository_address(remote).unwrap(), remote);
    }
}

/// Проверяет сохранение копии каталога с BOM, сокращение описания,
/// независимость от исходного файла и удаление только своих копий.
#[test]
fn saves_catalog_copies_independently_of_originals_and_deletes_only_managed_files() {
    let workspace = tempfile::tempdir().unwrap();
    let directory = workspace.path().join(".altium_pc");
    let source = workspace.path().join("Каталог.json");
    let repository = "https://git.example.com/module.git";
    let full_description = "я".repeat(241);
    let contents = format!(
        "\u{feff}{}\r\n",
        serde_json::to_string_pretty(&json!({
            "schemaVersion": 1,
            "name": "Каталог",
            "description": full_description,
            "supplier": " Отдел электроники ",
            "repositories": [{"url": repository}]
        }))
        .unwrap()
    );
    fs::write(&source, &contents).unwrap();
    let import = CatalogImport::from_file(&source).unwrap();
    let mut settings = UserSettings::default();
    settings.catalogs.push(import.catalog.id.clone());
    let saved = directory
        .join("catalogs")
        .join(format!("{}.json", import.catalog.id));
    WorkspaceSettings::save(&directory, &settings, vec![import.contents]).unwrap();
    assert_eq!(fs::read(&saved).unwrap(), contents.as_bytes());
    let moved_source = source.with_extension("original");
    fs::rename(&source, &moved_source).unwrap();
    let restored = serde_json::to_value(WorkspaceSettings::load(&directory).unwrap()).unwrap();
    assert_eq!(restored["catalogs"][0]["repositories"][0], repository);
    // Кириллица занимает несколько байтов, но лимит описания задан в символах.
    assert_eq!(
        restored["catalogs"][0]["description"],
        format!("{}…", "я".repeat(239))
    );
    assert_eq!(restored["catalogs"][0]["supplier"], "Отдел электроники");
    assert_eq!(restored["settings"]["catalogs"][0], import.catalog.id);

    let invalid = serde_json::from_value(json!({"projectDirectory": "relative"})).unwrap();
    assert!(WorkspaceSettings::save(&directory, &invalid, vec![]).is_err());
    assert!(saved.is_file());
    assert_eq!(
        UserSettings::load(&directory).unwrap().catalogs,
        settings.catalogs
    );

    settings.catalogs.clear();
    WorkspaceSettings::save(&directory, &settings, vec![]).unwrap();
    assert!(!saved.exists());
    assert_eq!(fs::read(moved_source).unwrap(), contents.as_bytes());
}

/// Проверяет перенос путей старых каталогов в сохранённые копии и
/// удаление устаревшего подключения стандартной платы.
#[test]
fn migrates_legacy_catalog_paths_and_keeps_rejected_catalogs_removable() {
    let workspace = tempfile::tempdir().unwrap();
    let directory = workspace.path().join(".altium_pc");
    let valid = workspace.path().join("valid.json");
    catalog(&valid, "https://git.example.com/module.git");
    let relative = workspace.path().join("relative.json");
    fs::write(
        &relative,
        json!({
            "schemaVersion": 1,
            "name": "Каталог",
            "repositories": [{"url": "./module"}]
        })
        .to_string(),
    )
    .unwrap();
    let mut settings = UserSettings::default();
    settings.catalogs = [&valid, &relative]
        .into_iter()
        .map(|path| path.to_str().unwrap().to_owned())
        .collect();
    let old_board_url = "https://git.nau-ra.local/oreu/projectbase-electronics/altium-modules/pcb-modules/default-pcb.git";
    let old_standard_json = format!(
        "{{\n  \"schemaVersion\": 1,\n  \"name\": \"Стандартная плата\",\n  \"repositories\": [\n    {{\n      \"url\": \"{old_board_url}\"\n    }}\n  ]\n}}"
    );
    let old_catalog = CatalogImport::from_contents(old_standard_json).unwrap();
    let old_copy = directory
        .join("catalogs")
        .join(format!("{}.json", old_catalog.catalog.id));
    fs::create_dir_all(old_copy.parent().unwrap()).unwrap();
    fs::write(&old_copy, old_catalog.contents).unwrap();
    settings
        .catalogs
        .extend([old_board_url.into(), old_catalog.catalog.id]);
    settings.save(&directory).unwrap();
    let state = serde_json::to_value(WorkspaceSettings::load(&directory).unwrap()).unwrap();
    let imported = state["catalogs"][0]["id"].as_str().unwrap();
    assert_eq!(state["settings"]["catalogs"][0], imported);
    assert_eq!(state["settings"]["catalogs"].as_array().unwrap().len(), 2);
    assert!(!old_copy.exists());
    assert!(directory
        .join("catalogs")
        .join(format!("{imported}.json"))
        .is_file());
    assert!(state["catalogs"][1]["error"]
        .as_str()
        .unwrap()
        .contains("абсолютный путь"));

    settings.catalogs = vec![imported.into()];
    WorkspaceSettings::save(&directory, &settings, vec![]).unwrap();
    assert!(relative.is_file());
    assert_eq!(
        UserSettings::load(&directory).unwrap().catalogs,
        settings.catalogs
    );
}

/// Проверяет офлайн-работу с кэшем тегов и снимков модулей и обнаружение
/// перемещённого тега при обращении к репозиторию.
#[test]
fn uses_cached_modules_offline_and_detects_a_moved_tag_online() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let repository = root.join("module");
    let cache = root.join(".altium_pc/cache/modules-v1");
    module(&repository, "Module.PcbDoc", "pcb");
    let address = repository.to_str().unwrap();
    let old = selected(address, "v1.0.0");
    let version = serde_json::from_value(old.clone()).unwrap();
    module_cache::cached_tags(Some(&cache), address, false).unwrap();
    ModulePreview::load(&version, Some(&cache)).unwrap();

    let assemble = |name| {
        let request = serde_json::from_value(json!({
            "destination": root,
            "name": name,
            "modules": [old.clone()],
        }))
        .unwrap();
        project::build(request, Some(&cache))
    };
    assemble("Online").unwrap();
    git_fixture(&repository, &["tag", "-f", "v1.0.0"]);
    assert!(assemble("Moved")
        .err()
        .unwrap()
        .contains("Тег «v1.0.0» изменился"));

    fs::rename(&repository, root.join("unavailable")).unwrap();
    assert_eq!(
        module_cache::cached_tags(Some(&cache), address, false)
            .unwrap()
            .len(),
        2
    );
    assert!(module_cache::cached_tags(Some(&cache), address, true).is_err());
    ModulePreview::load(&version, Some(&cache)).unwrap();
    assemble("Offline").unwrap();
    assert_eq!(
        fs::read(root.join("Offline/Module.PcbDoc")).unwrap(),
        b"first version"
    );

    module_cache::clear_cache(&cache).unwrap();
    assert!(module_cache::cached_tags(Some(&cache), address, false).is_err());
    assert!(ModulePreview::load(&version, Some(&cache)).is_err());
}
