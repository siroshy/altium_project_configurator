//! Конструктор проектов Altium Designer.
//!
//! Приложение на Tauri 2 собирает файл `.PrjPcb` из модулей, подключённых
//! через JSON-каталоги, сохраняет состав проекта в `.apclock` и умеет
//! обновлять модули уже открытого проекта.
//!
//! # Устройство приложения
//!
//! - Команды Tauri, зарегистрированные в [`main`], принимают запросы от
//!   интерфейса и не выполняют тяжёлую работу в потоке обработки событий.
//! - Файловые операции и вызовы Git выполняются через [`run_blocking`] в
//!   пуле блокирующих потоков.
//! - [`ModuleCacheLock`] защищает кэш модулей от одновременной очистки и
//!   чтения, а [`SettingsFileLock`] сериализует чтение и запись настроек.
//! - Бизнес-логика разложена по модулям: [`catalog`] читает каталоги и
//!   метаданные модулей, [`git`] работает с Git, [`project`] собирает новый
//!   проект, [`existing_project`] разбирает открытый проект, а
//!   [`project_updates`] проверяет и применяет обновления.
//!
//! Документация по внутренним элементам собирается командой
//! `scripts/build-rustdoc.sh` (или `scripts/build-rustdoc.cmd` в Windows).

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

/// Блокировка кэша модулей.
///
/// Команды чтения берут разделяемую блокировку, а очистка кэша — исключительную.
/// Это не даёт удалить файлы кэша в момент, когда другой запрос читает из них
/// теги или снимок модуля.
#[derive(Default)]
struct ModuleCacheLock(RwLock<()>);

/// Блокировка файла настроек.
///
/// Чтение и запись `settings.json` выполняются последовательно, чтобы
/// одновременные запросы не перезаписывали друг друга и не читали файл
/// в момент его замены.
#[derive(Default)]
struct SettingsFileLock(Mutex<()>);

/// Открывает диалог выбора JSON-каталогов.
///
/// Возвращает пути выбранных файлов. Если пользователь закрыл диалог,
/// возвращается пустой список.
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

/// Открывает диалог выбора существующего проекта Altium.
///
/// После выбора файл читается в фоновом потоке, а интерфейс получает
/// краткий обзор проекта. `default_path` задаёт начальную папку диалога,
/// если путь существует и является каталогом.
#[tauri::command]
async fn pick_existing_project(
    app: AppHandle,
    default_path: Option<PathBuf>,
) -> Result<Option<OpenedProject>, String> {
    // Настраиваем диалог: фильтр по расширению и необязательная начальная папка.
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
    // Чтение .PrjPcb и .apclock может занимать заметное время, поэтому
    // выполняем его вне потока обработки команд Tauri.
    run_blocking(move || existing_project::open(path).map(Some)).await
}

/// Проверяет обновления модулей открытого проекта.
///
/// `cache_modules` включает использование локального кэша снимков и тегов.
/// Результат содержит обзор проекта и состояние каждого модуля.
#[tauri::command]
async fn check_project_updates(
    app: AppHandle,
    project_file: PathBuf,
    cache_modules: Option<bool>,
) -> Result<project_updates::UpdateCheck, String> {
    run_with_module_cache(app, cache_modules, move |cache| {
        project_updates::check_project_updates(project_file, cache)
    })
    .await
}

/// Применяет выбранные обновления к существующему проекту.
///
/// Запрос содержит хеши проекта и `.apclock`, выбранные модули и признак
/// создания резервных копий. После успешной замены возвращается обновлённый
/// обзор проекта.
#[tauri::command]
async fn update_existing_project(
    app: AppHandle,
    request: project_updates::UpdateRequest,
    cache_modules: Option<bool>,
) -> Result<OpenedProject, String> {
    run_with_module_cache(app, cache_modules, move |cache| {
        project_updates::apply_project_updates(request, cache)
    })
    .await
}

/// Меняет Git-адрес или локальный путь источника модуля.
///
/// Изменение записывается в `.apclock` без обращения к сети. Проверка
/// доступности нового источника выполняется отдельной командой.
#[tauri::command]
async fn change_module_repository(
    change: project_updates::RepositoryChange,
) -> Result<OpenedProject, String> {
    run_blocking(move || project_updates::change_module_repository(change)).await
}

/// Открывает диалог выбора папки сохранения.
///
/// `default_path` используется как начальная папка, если он существует.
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

/// Читает и проверяет JSON-каталог по указанному пути.
///
/// Возвращает разобранный каталог вместе с исходным текстом, чтобы
/// интерфейс мог сохранить копию без повторного чтения файла.
#[tauri::command]
async fn read_catalog(path: PathBuf) -> Result<CatalogImport, String> {
    run_blocking(move || CatalogImport::from_file(&path)).await
}

/// Загружает встроенный каталог стандартных модулей.
///
/// Каталог собирается из Git-репозиториев в `~/.altium_pc/defaults/`.
#[tauri::command]
async fn load_standard_catalog(app: AppHandle) -> Result<Catalog, String> {
    let directory = user_data_directory(&app)?;
    run_blocking(move || Ok(standard_catalog::load_standard_catalog(&directory))).await
}

/// Возвращает описание полей формы проекта.
///
/// В интерфейс попадают только видимые поля; служебные параметры остаются
/// доступными только для записи в `.PrjPcb`.
#[tauri::command]
fn project_fields() -> Vec<project::ProjectFieldGroup> {
    project::visible_project_fields()
}

/// Загружает пользовательские настройки и подключённые каталоги.
#[tauri::command]
async fn load_settings(app: AppHandle) -> Result<WorkspaceSettings, String> {
    let directory = user_data_directory(&app)?;
    run_blocking(move || {
        let access = app.state::<SettingsFileLock>();
        let _guard = access.0.lock().map_err(|error| error.to_string())?;
        WorkspaceSettings::load(&directory)
    })
    .await
}

/// Сохраняет настройки и копии подключённых JSON-каталогов.
///
/// `catalog_imports` содержит исходный текст каталогов, выбранных в форме.
/// Копии сохраняются в `~/.altium_pc/catalogs/`, а файлы отключённых
/// каталогов удаляются.
#[tauri::command]
async fn save_settings(
    app: AppHandle,
    settings: UserSettings,
    catalog_imports: Vec<String>,
) -> Result<(), String> {
    let directory = user_data_directory(&app)?;
    run_blocking(move || {
        let access = app.state::<SettingsFileLock>();
        let _guard = access.0.lock().map_err(|error| error.to_string())?;
        WorkspaceSettings::save(&directory, &settings, catalog_imports)
    })
    .await
}

/// Возвращает список тегов репозитория.
///
/// При включённом кэше и `refresh == false` допускается использовать
/// сохранённый список тегов, если удалённый репозиторий недоступен.
#[tauri::command]
async fn list_tags(
    app: AppHandle,
    repository: String,
    cache_modules: Option<bool>,
    refresh: Option<bool>,
) -> Result<Vec<git::Tag>, String> {
    run_with_module_cache(app, cache_modules, move |cache| {
        module_cache::cached_tags(cache, &repository, refresh.unwrap_or(false))
    })
    .await
}

/// Загружает метаданные и предпросмотр выбранной версии модуля.
#[tauri::command]
async fn load_module(
    app: AppHandle,
    version: ModuleVersion,
    cache_modules: Option<bool>,
) -> Result<ModulePreview, String> {
    run_with_module_cache(app, cache_modules, move |cache| {
        ModulePreview::load(&version, cache)
    })
    .await
}

/// Проверяет, что удалённый репозиторий origin пуст.
///
/// Проверка используется в форме сохранения и повторяется при сборке,
/// поскольку между этими действиями в репозитории могли появиться ссылки.
#[tauri::command]
async fn verify_project_origin(origin: String) -> Result<(), String> {
    run_blocking(move || project_repository::verify_empty_origin(&origin)).await
}

/// Собирает новый проект из выбранных модулей.
///
/// Запрос содержит имя проекта, папку назначения, список модулей, значения
/// параметров и необязательные настройки Git. Результат указывает на
/// созданный файл `.PrjPcb`.
#[tauri::command]
async fn build_project(
    app: AppHandle,
    request: BuildRequest,
    cache_modules: Option<bool>,
) -> Result<BuildResult, String> {
    run_with_module_cache(app, cache_modules, move |cache| {
        project::build(request, cache)
    })
    .await
}

/// Удаляет локальный кэш модулей.
///
/// Исключительная блокировка не позволяет очищать кэш во время чтения
/// тегов или снимков другим запросом.
#[tauri::command]
async fn clear_module_cache(app: AppHandle) -> Result<(), String> {
    let directory = module_cache_directory(&app)?;
    run_blocking(move || {
        let access = app.state::<ModuleCacheLock>();
        let _guard = access.0.write().map_err(|error| error.to_string())?;
        module_cache::clear_cache(&directory)
    })
    .await
}

/// Возвращает путь к кэшу модулей внутри пользовательского каталога.
fn module_cache_directory(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(user_data_directory(app)?.join("cache").join("modules-v1"))
}

/// Возвращает путь к каталогу данных приложения `~/.altium_pc`.
fn user_data_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .home_dir()
        .map(|path| path.join(".altium_pc"))
        .map_err(|error| error.to_string())
}

/// Выполняет работу с кэшем модулей в фоновом потоке.
///
/// Если `enabled` равно `false` или не задано, работа получает `None` и
/// не обращается к кэшу. При включённом кэше на время операции берётся
/// разделяемая блокировка, а путь к кэшу передаётся в замыкание.
async fn run_with_module_cache<T: Send + 'static>(
    app: AppHandle,
    enabled: Option<bool>,
    work: impl FnOnce(Option<&Path>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if !enabled.unwrap_or(false) {
        return run_blocking(move || work(None)).await;
    }
    let directory = module_cache_directory(&app)?;
    run_blocking(move || {
        let access = app.state::<ModuleCacheLock>();
        let _guard = access.0.read().map_err(|error| error.to_string())?;
        work(Some(&directory))
    })
    .await
}

/// Запускает блокирующую операцию в пуле потоков Tauri.
///
/// Ошибка самого пула дополняется понятным сообщением, чтобы интерфейс
/// не показывал пользователю служебный текст паники.
async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| format!("Не удалось завершить операцию. {error}"))?
}

/// Запускает приложение и регистрирует команды интерфейса.
fn main() {
    tauri::Builder::default()
        .manage(ModuleCacheLock::default())
        .manage(SettingsFileLock::default())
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
