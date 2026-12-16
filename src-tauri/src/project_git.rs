//! Сведения Git для обзора открытого проекта.
//!
//! Показываются только текущая ветка и последний коммит. Статус выпуска
//! определяется наличием тега на этом коммите, а не на всей истории.

use crate::git;
use serde::Serialize;
use std::path::Path;

/// Сведения о Git-состоянии папки проекта.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGitInfo {
    /// Текущая ветка или `None` при отсоединённом HEAD.
    branch: Option<String>,
    /// Последний коммит или `None`, если коммитов ещё нет.
    commit: Option<ProjectCommit>,
}

/// Краткие сведения о последнем коммите.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectCommit {
    /// Сокращённый хеш коммита.
    short_hash: String,
    /// Тема коммита.
    subject: String,
    /// Время коммита в формате ISO 8601 с часовым поясом.
    committed_at: String,
    /// Есть ли на коммите локальный тег; `None`, если проверить не удалось.
    tagged: Option<bool>,
}

impl ProjectGitInfo {
    /// Читает сведения Git из папки проекта.
    ///
    /// Возвращает `None`, если папка не является рабочим деревом Git или
    /// Git недоступен. Отсутствие коммитов не мешает показать ветку.
    pub fn read(directory: &Path) -> Option<Self> {
        // Убеждаемся, что папка — именно рабочее дерево, а не bare-репозиторий
        // и не подпапка обычного каталога вне Git.
        let working_tree = git::run_git(directory, &["rev-parse", "--is-inside-work-tree"]).ok()?;
        if working_tree.trim_ascii() != b"true" {
            return None;
        }

        // symbolic-ref возвращает имя ветки и для нового репозитория без
        // коммитов. При отсоединённом HEAD ветки нет, но коммит доступен.
        let branch = git::run_git(directory, &["symbolic-ref", "--quiet", "HEAD"])
            .ok()
            .and_then(|reference| {
                String::from_utf8_lossy(&reference)
                    .trim_end()
                    .strip_prefix("refs/heads/")
                    .map(str::to_owned)
            });
        Some(Self {
            branch,
            commit: read_last_commit(directory),
        })
    }
}

/// Читает последний коммит и проверяет теги на нём.
fn read_last_commit(directory: &Path) -> Option<ProjectCommit> {
    // %cI возвращает время коммита с часовым поясом. NUL отделяет его от
    // темы коммита, в которой могут встречаться пробелы, кавычки и табуляция.
    let output = git::run_git(
        directory,
        &[
            "log",
            "-1",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--format=%H%x00%h%x00%cI%x00%s",
            "HEAD",
            "--",
        ],
    )
    .ok()?;
    let output = String::from_utf8_lossy(&output);
    let mut fields = output.trim_end_matches(['\r', '\n']).splitn(4, '\0');
    let hash = fields.next()?;
    let short_hash = fields.next()?.to_owned();
    let committed_at = fields.next()?.to_owned();
    let subject = fields.next()?.to_owned();

    // Проверяем теги по хешу показанного коммита. Теги более ранних
    // коммитов и имена веток на статус выпуска не влияют.
    let tagged = git::run_git(directory, &["tag", "--points-at", hash])
        .ok()
        .map(|tags| !tags.trim_ascii().is_empty());
    Some(ProjectCommit {
        short_hash,
        subject,
        committed_at,
        tagged,
    })
}
