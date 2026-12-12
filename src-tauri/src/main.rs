#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance;
mod catalog;
mod existing_project;
mod git;
mod git_settings;
mod module_cache;
mod project;
mod project_document;
mod project_git;
mod project_lock;
mod project_repository;
mod project_update_files;
mod project_updates;
mod settings;
mod standard_catalog;
mod storage;
#[cfg(test)]
mod tests;
mod workspace;

use catalog::{Catalog, CatalogImport, ModulePreview, ModuleVersion};
use existing_project::OpenedProject;
use project::{BuildRequest, BuildResult};
use settings::UserSettings;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
use workspace::WorkspaceSettings;

#[derive(Default)]
struct CacheAccess(RwLock<()>);

#[derive(Default)]
struct SettingsAccess(Mutex<()>);

#[tauri::command]
async fn pick_catalogs(app: AppHandle) -> Result<Vec<PathBuf>, String> {
    app.dialog()
        .file()
        .add_filter("JSON", &["json"])
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .map(|location| location.into_path().map_err(|error| error.to_string()))
        .collect()
}

#[tauri::command]
async fn pick_existing_project(
    app: AppHandle,
    default_path: Option<PathBuf>,
) -> Result<Option<OpenedProject>, String> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Открыть проект Altium")
        .add_filter("Проекты Altium", &["PrjPcb", "prjpcb", "PRJPCB"]);
    if let Some(path) = default_path.filter(|path| path.is_absolute() && path.is_dir()) {
        dialog = dialog.set_directory(path);
    }
    let Some(location) = dialog.blocking_pick_file() else {
        return Ok(None);
    };
    let path = location.into_path().map_err(|error| error.to_string())?;
    background(move || existing_project::open(path).map(Some)).await
}

#[tauri::command]
async fn check_project_updates(
    app: AppHandle,
    project_file: PathBuf,
    cache_modules: Option<bool>,
) -> Result<project_updates::UpdateCheck, String> {
    with_module_cache(app, cache_modules, move |cache| {
        project_updates::check(project_file, cache)
    })
    .await
}

#[tauri::command]
async fn update_existing_project(
    app: AppHandle,
    request: project_updates::UpdateRequest,
    cache_modules: Option<bool>,
) -> Result<OpenedProject, String> {
    with_module_cache(app, cache_modules, move |cache| {
        project_updates::apply(request, cache)
    })
    .await
}

#[tauri::command]
async fn change_module_repository(
    change: project_updates::RepositoryChange,
) -> Result<OpenedProject, String> {
    background(move || project_updates::change_repository(change)).await
}

#[tauri::command]
async fn pick_destination(
    app: AppHandle,
    default_path: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    let mut dialog = app.dialog().file();
    if let Some(path) = default_path.filter(|path| path.is_absolute() && path.is_dir()) {
        dialog = dialog.set_directory(path);
    }
    dialog
        .blocking_pick_folder()
        .map(|location| location.into_path().map_err(|error| error.to_string()))
        .transpose()
}

#[tauri::command]
async fn read_catalog(path: PathBuf) -> Result<CatalogImport, String> {
    background(move || CatalogImport::from_file(&path)).await
}

#[tauri::command]
async fn load_standard_catalog(app: AppHandle) -> Result<Catalog, String> {
    let directory = user_directory(&app)?;
    background(move || Ok(standard_catalog::load(&directory))).await
}

#[tauri::command]
fn project_fields() -> Vec<project::ProjectFieldGroup> {
    project::visible_fields()
}

#[tauri::command]
async fn load_settings(app: AppHandle) -> Result<WorkspaceSettings, String> {
    let directory = user_directory(&app)?;
    background(move || {
        let access = app.state::<SettingsAccess>();
        let _guard = access.0.lock().map_err(|error| error.to_string())?;
        WorkspaceSettings::load(&directory)
    })
    .await
}

#[tauri::command]
async fn save_settings(
    app: AppHandle,
    settings: UserSettings,
    catalog_imports: Vec<String>,
) -> Result<(), String> {
    let directory = user_directory(&app)?;
    background(move || {
        let access = app.state::<SettingsAccess>();
        let _guard = access.0.lock().map_err(|error| error.to_string())?;
        WorkspaceSettings::save(&directory, &settings, catalog_imports)
    })
    .await
}

#[tauri::command]
async fn list_tags(
    app: AppHandle,
    repository: String,
    cache_modules: Option<bool>,
    refresh: Option<bool>,
) -> Result<Vec<git::Tag>, String> {
    with_module_cache(app, cache_modules, move |cache| {
        module_cache::tags(cache, &repository, refresh.unwrap_or(false))
    })
    .await
}

#[tauri::command]
async fn load_module(
    app: AppHandle,
    version: ModuleVersion,
    cache_modules: Option<bool>,
) -> Result<ModulePreview, String> {
    with_module_cache(app, cache_modules, move |cache| {
        ModulePreview::load(&version, cache)
    })
    .await
}

#[tauri::command]
async fn verify_project_origin(origin: String) -> Result<(), String> {
    background(move || project_repository::verify_empty_origin(&origin)).await
}

#[tauri::command]
async fn build_project(
    app: AppHandle,
    request: BuildRequest,
    cache_modules: Option<bool>,
) -> Result<BuildResult, String> {
    with_module_cache(app, cache_modules, move |cache| {
        project::build(request, cache)
    })
    .await
}

#[tauri::command]
async fn clear_module_cache(app: AppHandle) -> Result<(), String> {
    let directory = cache_directory(&app)?;
    background(move || {
        let access = app.state::<CacheAccess>();
        let _guard = access.0.write().map_err(|error| error.to_string())?;
        module_cache::clear(&directory)
    })
    .await
}

fn cache_directory(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(user_directory(app)?.join("cache").join("modules-v1"))
}

fn user_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .home_dir()
        .map(|path| path.join(".altium_pc"))
        .map_err(|error| error.to_string())
}

async fn with_module_cache<T: Send + 'static>(
    app: AppHandle,
    enabled: Option<bool>,
    work: impl FnOnce(Option<&Path>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if !enabled.unwrap_or(false) {
        return background(move || work(None)).await;
    }
    let directory = cache_directory(&app)?;
    background(move || {
        let access = app.state::<CacheAccess>();
        let _guard = access.0.read().map_err(|error| error.to_string())?;
        work(Some(&directory))
    })
    .await
}

async fn background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| format!("Не удалось завершить операцию. {error}"))?
}

fn main() {
    tauri::Builder::default()
        .manage(CacheAccess::default())
        .manage(SettingsAccess::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            pick_catalogs,
            pick_existing_project,
            check_project_updates,
            update_existing_project,
            change_module_repository,
            pick_destination,
            read_catalog,
            load_standard_catalog,
            project_fields,
            load_settings,
            save_settings,
            clear_module_cache,
            list_tags,
            load_module,
            verify_project_origin,
            build_project,
        ])
        .run(tauri::generate_context!())
        .expect("could not start Altium Project Configurator");
}
