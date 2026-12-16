//! Пользовательские значения для инициализации Git в новом проекте.

use serde::{Deserialize, Serialize};

/// Сохранённые значения раздела «Настройки → Git».
///
/// Все поля необязательны: в JSON можно указать только изменившиеся поля,
/// а встроенные значения подставляет интерфейс при открытии формы.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSettings {
    /// Действие после инициализации репозитория проекта.
    action: Option<RepositoryAction>,
    /// Имя основной ветки, создаваемой командой `git init`.
    main_branch: Option<String>,
    /// Имя рабочей ветки для действия [`RepositoryAction::Development`].
    development_branch: Option<String>,
    /// Сообщение второго коммита, в который попадают файлы проекта.
    template_commit_message: Option<String>,
}

/// Действие, выполняемое после инициализации Git-репозитория.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum RepositoryAction {
    /// Оставить репозиторий без коммитов.
    Empty,
    /// Создать `README.md` и коммит `Init`.
    Readme,
    /// Создать `README.md`, коммит `Init` и рабочую ветку с файлами проекта.
    Development,
}
