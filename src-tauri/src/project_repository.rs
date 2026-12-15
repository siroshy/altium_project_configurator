use crate::git::{git, repository_address};
use serde::Deserialize;
use std::{fs, path::Path};

const README_FILE: &str = "README.md";
const GIT_DIRECTORY: &str = ".git";
const INITIAL_COMMIT_MESSAGE: &str = "Init";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryInit {
    origin: Option<String>,
    main_branch: String,
    #[serde(flatten)]
    action: InitialAction,
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum InitialAction {
    Empty,
    Readme,
    Development {
        development_branch: String,
        template_commit_message: String,
    },
}

pub fn verify_empty_origin(origin: &str) -> Result<(), String> {
    let address = repository_address(origin)
        .map_err(|_| "Укажите Git-адрес или абсолютный путь к репозиторию origin.".to_owned())?;
    // Успешный ответ без ссылок означает пустой репозиторий. Ошибку доступа
    // нельзя принимать за отсутствие веток или тегов.
    let references = git(&std::env::temp_dir(), &["ls-remote", "--", address])
        .map_err(|error| format!("Не удалось проверить origin. {error}"))?;
    if references.is_empty() {
        Ok(())
    } else {
        Err("Репозиторий origin уже содержит ветки или теги. Укажите пустой репозиторий.".into())
    }
}

impl RepositoryInit {
    pub fn initialize(
        &self,
        stage: &Path,
        project_name: &str,
    ) -> Result<Vec<&'static str>, String> {
        let main_branch = validate_branch(stage, &self.main_branch, "основной")?;
        let development_commit = match &self.action {
            InitialAction::Development {
                development_branch,
                template_commit_message,
            } => {
                let branch = validate_branch(stage, development_branch, "рабочей")?;
                if branch.eq_ignore_ascii_case(main_branch) {
                    return Err("Основная и рабочая ветки должны иметь разные имена.".into());
                }
                let message = template_commit_message.trim();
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

        git(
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
            git(stage, &["remote", "add", "--", "origin", origin])?;
        }

        let mut entries = vec![GIT_DIRECTORY];
        if !matches!(self.action, InitialAction::Empty) {
            fs::write(stage.join(README_FILE), format!("# {project_name}\n"))
                .map_err(|error| format!("Не удалось создать {README_FILE}. {error}"))?;
            git(stage, &["add", "--force", "--", README_FILE])?;
            git(stage, &["commit", "--quiet", "-m", INITIAL_COMMIT_MESSAGE])?;
            entries.push(README_FILE);
        }

        if let Some((branch, message)) = development_commit {
            git(stage, &["switch", "--quiet", "-c", branch])?;
            // Временная папка содержит только сгенерированные файлы проекта.
            // Первый коммит уже включает README, поэтому здесь добавляется шаблон.
            git(stage, &["add", "--force", "--", "."])?;
            git(stage, &["commit", "--quiet", "-m", message])?;
        }
        Ok(entries)
    }
}

fn validate_branch<'a>(stage: &Path, branch: &'a str, label: &str) -> Result<&'a str, String> {
    let branch = branch.trim();
    let output = git(stage, &["check-ref-format", "--branch", branch])
        .map_err(|error| format!("Проверьте имя {label} ветки. {error}"))?;
    // Git может подставить предыдущее имя ветки для сокращения @{-1}.
    // Принимаем только буквальное имя из поля ввода.
    if String::from_utf8_lossy(&output).trim() != branch {
        return Err(format!("Укажите имя {label} ветки целиком."));
    }
    Ok(branch)
}
