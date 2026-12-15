use crate::git;
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGitInfo {
    branch: Option<String>,
    commit: Option<ProjectCommit>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectCommit {
    short_hash: String,
    subject: String,
    committed_at: String,
    tagged: Option<bool>,
}

impl ProjectGitInfo {
    pub fn read(directory: &Path) -> Option<Self> {
        let working_tree = git::git(directory, &["rev-parse", "--is-inside-work-tree"]).ok()?;
        if working_tree.trim_ascii() != b"true" {
            return None;
        }

        // symbolic-ref возвращает имя ветки и для нового репозитория без
        // коммитов. При отсоединённом HEAD ветки нет, но коммит доступен.
        let branch = git::git(directory, &["symbolic-ref", "--quiet", "HEAD"])
            .ok()
            .and_then(|reference| {
                String::from_utf8_lossy(&reference)
                    .trim_end()
                    .strip_prefix("refs/heads/")
                    .map(str::to_owned)
            });
        Some(Self {
            branch,
            commit: last_commit(directory),
        })
    }
}

fn last_commit(directory: &Path) -> Option<ProjectCommit> {
    // %cI возвращает время коммита с часовым поясом. NUL отделяет его от
    // темы коммита, в которой могут встречаться пробелы, кавычки и табуляция.
    let output = git::git(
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
    let tagged = git::git(directory, &["tag", "--points-at", hash])
        .ok()
        .map(|tags| !tags.trim_ascii().is_empty());
    Some(ProjectCommit {
        short_hash,
        subject,
        committed_at,
        tagged,
    })
}
