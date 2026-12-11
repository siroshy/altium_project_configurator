#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod git;
mod project;
#[cfg(test)]
mod tests;

use catalog::{Catalog, ModulePreview, ModuleVersion};
use project::{BuildRequest, BuildResult};
use std::path::PathBuf;
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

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
async fn pick_destination(app: AppHandle) -> Result<Option<PathBuf>, String> {
    app.dialog()
        .file()
        .blocking_pick_folder()
        .map(|location| location.into_path().map_err(|error| error.to_string()))
        .transpose()
}

#[tauri::command]
fn read_catalog(path: PathBuf) -> Result<Catalog, String> {
    Catalog::from_file(&path)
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
async fn list_tags(repository: String) -> Result<Vec<git::Tag>, String> {
    background(move || git::tags(&repository)).await
}

#[tauri::command]
async fn load_module(version: ModuleVersion) -> Result<ModulePreview, String> {
    background(move || ModulePreview::load(&version)).await
}

#[tauri::command]
async fn build_project(request: BuildRequest) -> Result<BuildResult, String> {
    background(move || project::build(request)).await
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
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            pick_catalogs,
            pick_destination,
            read_catalog,
            standard_catalog,
            default_board_tag,
            project_fields,
            list_tags,
            load_module,
            build_project,
        ])
        .run(tauri::generate_context!())
        .expect("could not start Altium Project Configurator");
}
