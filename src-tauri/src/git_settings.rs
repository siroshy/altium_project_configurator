use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSettings {
    // В настройках можно указать только часть полей. При открытии формы
    // интерфейс подставляет встроенные значения для остальных полей.
    action: Option<RepositoryAction>,
    main_branch: Option<String>,
    // Эти значения можно настроить заранее, даже если выбрано другое действие.
    development_branch: Option<String>,
    template_commit_message: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum RepositoryAction {
    Empty,
    Readme,
    Development,
}
