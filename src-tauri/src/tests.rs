use crate::{
    catalog::{Catalog, ModulePreview, ModuleVersion},
    git, module_cache, project,
    settings::UserSettings,
};
use serde_json::json;
use std::{fs, path::Path, process::Command};

fn git_fixture(repository: &Path, args: &[&str]) {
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
}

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
    fs::write(
        path.join("metadata/preview.png"),
        include_bytes!("../../ui/assets/default-pcb.png"),
    )
    .unwrap();
    fs::write(path.join(filename), "first version").unwrap();
    git_fixture(path, &["add", "."]);
    git_fixture(path, &["commit", "-qm", "first version"]);
    git_fixture(path, &["tag", "-am", "version 1", "v1.0.0"]);
    fs::write(path.join(filename), "second version").unwrap();
    git_fixture(path, &["commit", "-qam", "second version"]);
    git_fixture(path, &["tag", "v2.0.0"]);
}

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
    let value = serde_json::to_value(Catalog::from_file(path).unwrap()).unwrap();
    value["repositories"][0].as_str().unwrap().to_owned()
}

fn selected(repository: &str, tag_name: &str) -> serde_json::Value {
    let tags = git::tags(repository).unwrap();
    assert_eq!(
        tags.iter().map(|tag| tag.name.as_str()).collect::<Vec<_>>(),
        ["v2.0.0", "v1.0.0"]
    );
    let tag = tags.into_iter().find(|tag| tag.name == tag_name).unwrap();
    json!({ "repository": repository, "tag": tag })
}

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

#[test]
fn assembles_two_catalogs_with_tagged_schematics_and_default_pcb() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    module(&root.join("first"), "Первый.SchDoc", "schematic");
    module(&root.join("second"), "Second.SchDoc", "schematic");
    let first = catalog(&root.join("first.json"), "./first");
    let second = catalog(&root.join("second.json"), "second");
    let old = selected(&first, "v1.0.0");
    let current = selected(&second, "v2.0.0");
    let version: ModuleVersion = serde_json::from_value(old.clone()).unwrap();
    let preview = serde_json::to_value(ModulePreview::load(&version, None).unwrap()).unwrap();
    assert_eq!(preview["metadata"]["document"], "Первый.SchDoc");
    assert!(preview["image"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png;base64,"));

    assemble(root, "Контроллер", vec![old, current]).unwrap();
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
        fs::read(project.join("default.PcbDoc")).unwrap(),
        include_bytes!("../../default.PcbDoc")
    );
    let contents = fs::read_to_string(project.join("Контроллер.PrjPcb")).unwrap();
    for filename in ["Первый.SchDoc", "Second.SchDoc", "default.PcbDoc"] {
        assert!(contents.contains(&format!("DocumentPath={filename}\r\n")));
    }
    assert_eq!(fs::read_dir(&project).unwrap().count(), 4);
}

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

#[test]
fn exports_template_parameters_in_order_with_defaults_and_blank_fields() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let request = serde_json::from_value(json!({
        "destination": root,
        "name": "Контроллер",
        "modules": [],
        "parameters": {
            "p_Name": "Другое имя",
            "p_Revision": "B",
            "s_Developer": "Иванов И. И.",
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
    assert!(contents.contains("Name=s_PCB_Thickness\r\nValue=1.6\r\n"));
    assert!(contents.contains("Name=s_PCB_FoilThickness\r\nValue=\r\n"));
    assert!(contents.contains("Name=s_NameAssembly1\r\nValue==s_Name1\r\n"));
    assert!(contents.contains("[Parameter27]\r\nName=t_TemplateVersion\r\nValue=2.1\r\n"));
    assert_eq!(contents.matches("[Parameter").count(), 27);
}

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

#[test]
fn persists_user_settings_and_preserves_them_when_validation_fails() {
    let workspace = tempfile::tempdir().unwrap();
    let directory = workspace.path().join(".altium_pc");
    let defaults = serde_json::to_value(UserSettings::load(&directory).unwrap()).unwrap();
    assert_eq!(defaults["theme"], "dark");
    assert_eq!(defaults["cacheModules"], false);

    let preferences = json!({
        "theme": "light",
        "accent": "#456abc",
        "projectDirectory": workspace.path(),
        "catalogs": [workspace.path().join("Каталог.json")],
        "cacheModules": true,
        "projectDefaults": {"s_Developer": "Иванов И. И.", "p_Revision": ""}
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

#[test]
fn uses_cached_modules_offline_and_detects_a_moved_tag_online() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let repository = root.join("module");
    let cache = root.join(".altium_pc/cache/modules-v1");
    module(&repository, "Module.SchDoc", "schematic");
    let address = repository.to_str().unwrap();
    let old = selected(address, "v1.0.0");
    let version = serde_json::from_value(old.clone()).unwrap();
    module_cache::tags(Some(&cache), address, false).unwrap();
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
        module_cache::tags(Some(&cache), address, false)
            .unwrap()
            .len(),
        2
    );
    assert!(module_cache::tags(Some(&cache), address, true).is_err());
    ModulePreview::load(&version, Some(&cache)).unwrap();
    assemble("Offline").unwrap();
    assert_eq!(
        fs::read(root.join("Offline/Module.SchDoc")).unwrap(),
        b"first version"
    );

    module_cache::clear(&cache).unwrap();
    assert!(module_cache::tags(Some(&cache), address, false).is_err());
    assert!(ModulePreview::load(&version, Some(&cache)).is_err());
}
