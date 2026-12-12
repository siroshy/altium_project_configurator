#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod git;
mod module_cache;
mod project;
mod settings;
#[cfg(test)]
mod tests;

use catalog::{Catalog, ModulePreview, ModuleVersion};
use project::{BuildRequest, BuildResult};
use settings::UserSettings;
use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
struct CacheAccess(RwLock<()>);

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
async fn read_catalog(path: String) -> Result<Catalog, String> {
    background(move || {
        if path == catalog::DEFAULT_REPOSITORY {
            return Ok(Catalog::standard_board());
        }
        Catalog::from_file(Path::new(&path))
    })
    .await
}

#[tauri::command]
fn standard_catalog() -> Catalog {
    Catalog::standard_board()
}

#[tauri::command]
fn default_board_tag() -> &'static str {
    catalog::DEFAULT_TAG
}

#[tauri::command]
fn project_fields() -> Vec<project::ProjectFieldGroup> {
    project::fields()
}

#[tauri::command]
async fn load_settings(app: AppHandle) -> Result<UserSettings, String> {
    let directory = user_directory(&app)?;
    background(move || UserSettings::load(&directory)).await
}

#[tauri::command]
async fn save_settings(app: AppHandle, settings: UserSettings) -> Result<(), String> {
    let directory = user_directory(&app)?;
    background(move || settings.save(&directory)).await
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
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            pick_catalogs,
            pick_destination,
            read_catalog,
            standard_catalog,
            default_board_tag,
            project_fields,
            load_settings,
            save_settings,
            clear_module_cache,
            list_tags,
            load_module,
            build_project,
        ])
        .run(tauri::generate_context!())
        .expect("could not start Altium Project Configurator");
}
