//! Инициализация Git-репозитория нового проекта.
//!
//! Репозиторий создаётся внутри временной папки сборки и попадает в проект
//! вместе с файлами. Поддерживаются пустой репозиторий, коммит `Init` с
//! `README.md` и дополнительный коммит с файлами проекта в рабочей ветке.

use crate::git::{run_git, validate_repository_address};
use serde::Deserialize;
use std::{fs, path::Path};

/// Имя файла с описанием проекта в первом коммите.
const README_FILE: &str = "README.md";
/// Имя служебной папки Git.
const GIT_DIRECTORY: &str = ".git";
/// Сообщение первого коммита с шаблоном.
const INITIAL_COMMIT_MESSAGE: &str = "Init";
/// Дополнительные файлы, создаваемые Git в папке проекта.
const GIT_ENTRIES: [&str; 1] = [GIT_DIRECTORY];

/// Настройки инициализации Git из формы сохранения проекта.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryInit {
    /// Необязательный адрес пустого удалённого репозитория origin.
    origin: Option<String>,
    /// Имя основной ветки.
    main_branch: String,
    /// Действие после инициализации и его параметры.
    #[serde(flatten)]
    action: InitialAction,
}

/// Выбранное действие после инициализации репозитория.
#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InitialAction {
    /// Оставить репозиторий без коммитов и без README.
    Empty,
    /// Создать README.md и коммит Init.
    Readme,
    /// Создать README.md, коммит Init и рабочую ветку с файлами проекта.
    Development {
        /// Имя рабочей ветки.
        development_branch: String,
        /// Сообщение коммита с файлами проекта.
        template_commit_message: String,
    },
}

/// Проверяет, что удалённый репозиторий origin пуст.
///
/// Успешный `git ls-remote` без единой ссылки означает пустой репозиторий.
/// Ошибку доступа нельзя принимать за отсутствие веток и тегов.
pub fn verify_empty_origin(origin: &str) -> Result<(), String> {
    let address = validate_repository_address(origin)
        .map_err(|_| "Укажите Git-адрес или абсолютный путь к репозиторию origin.".to_owned())?;
    // Успешный ответ без ссылок означает пустой репозиторий.
    let references = run_git(&std::env::temp_dir(), &["ls-remote", "--", address])
        .map_err(|error| format!("Не удалось проверить origin. {error}"))?;
    if references.is_empty() {
        Ok(())
    } else {
        Err("Репозиторий origin уже содержит ветки или теги. Укажите пустой репозиторий.".into())
    }
}

impl RepositoryInit {
    /// Инициализирует Git в папке сборки проекта.
    ///
    /// Возвращает имена дополнительных файлов и папок, которые нужно
    /// опубликовать вместе с проектом (`README.md` и `.git`).
    pub fn initialize(
        &self,
        stage: &Path,
        project_name: &str,
    ) -> Result<Vec<&'static str>, String> {
        // Сначала проверяем имена веток и сообщение до любых изменений
        // на диске, чтобы ошибка не оставила полуготовый репозиторий.
        let main_branch = validated_branch_name(stage, &self.main_branch, "основной")?;
        let development_commit = match &self.action {
            InitialAction::Development {
                development_branch,
                template_commit_message,
            } => {
                let branch = validated_branch_name(stage, development_branch, "рабочей")?;
                if branch.eq_ignore_ascii_case(main_branch) {
                    return Err("Основная и рабочая ветки должны иметь разные имена.".into());
                }
                let message = template_commit_message.trim();
                // Сообщение коммита должно быть одной непустой строкой:
                // переводы строк Git всё равно свернул бы в пробелы.
                if message.is_empty()
                    || message.chars().any(char::is_control)
                    || message.contains(['\u{2028}', '\u{2029}'])
                {
                    return Err("Введите сообщение второго коммита одной строкой.".into());
                }
                Some((branch, message))
            }
            _ => None,
        };
        let origin = self
            .origin
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty());
        if let Some(origin) = origin {
            // Повторная проверка перед сборкой нужна даже после проверки в форме:
            // с того момента в удалённом репозитории могли появиться ссылки.
            verify_empty_origin(origin)?;
        }

        // Создаём пустой репозиторий сразу в основной ветке, без шаблонов
        // Git (hook-файлы не должны попасть в проект).
        run_git(
            stage,
            &[
                "init",
                "--quiet",
                "--template=",
                "--initial-branch",
                main_branch,
            ],
        )?;
        if let Some(origin) = origin {
            run_git(stage, &["remote", "add", "--", "origin", origin])?;
        }

        let mut entries = GIT_ENTRIES.to_vec();
        if !matches!(self.action, InitialAction::Empty) {
            // Первый коммит содержит только README с названием проекта.
            fs::write(stage.join(README_FILE), format!("# {project_name}\n"))
                .map_err(|error| format!("Не удалось создать {README_FILE}. {error}"))?;
            run_git(stage, &["add", "--force", "--", README_FILE])?;
            run_git(stage, &["commit", "--quiet", "-m", INITIAL_COMMIT_MESSAGE])?;
            entries.push(README_FILE);
        }

        if let Some((branch, message)) = development_commit {
            // Рабочая ветка получает файлы проекта, уже лежащие в папке
            // сборки. README остаётся в истории основной ветки.
            run_git(stage, &["switch", "--quiet", "-c", branch])?;
            // Временная папка содержит только сгенерированные файлы проекта.
            // Первый коммит уже включает README, поэтому здесь добавляется шаблон.
            run_git(stage, &["add", "--force", "--", "."])?;
            run_git(stage, &["commit", "--quiet", "-m", message])?;
        }
        Ok(entries)
    }
}

/// Проверяет имя ветки и возвращает его без пробелов по краям.
///
/// Git может подставить предыдущее имя ветки для сокращения `@{-1}`,
/// поэтому результат `check-ref-format --branch` должен буквально совпадать
/// с введённым именем.
fn validated_branch_name<'a>(
    stage: &Path,
    branch: &'a str,
    label: &str,
) -> Result<&'a str, String> {
    let branch = branch.trim();
    let output = run_git(stage, &["check-ref-format", "--branch", branch])
        .map_err(|error| format!("Проверьте имя {label} ветки. {error}"))?;
    if String::from_utf8_lossy(&output).trim() != branch {
        return Err(format!("Укажите имя {label} ветки целиком."));
    }
    Ok(branch)
}
