// Поля инициализации Git в форме сохранения проекта и проверка
// удалённого origin.

"use strict";

// Встроенные значения для профилей, в которых ещё нет настроек Git.
const builtInProjectGitDefaults = Object.freeze({
  action: "empty",
  mainBranch: "main",
  developmentBranch: "dev",
  templateCommitMessage: "Сборка проекта из модулей",
});

const projectOrigin = $("project-origin");
const repositoryControls = $("project-repository");
const verifyOriginButton = $("verify-project-origin");
const projectGitAction = $("project-git-action");
const mainBranch = $("project-main-branch");
const developmentBranch = $("project-development-branch");
const templateCommitMessage = $("project-template-commit-message");
const projectGitFields = {
  action: projectGitAction,
  mainBranch,
  developmentBranch,
  templateCommitMessage,
};
const editedProjectGitFields = new Set();
const gitActionHints = {
  empty: "Создаётся репозиторий без коммитов.",
  readme: "В коммит Init войдёт только README.md с названием проекта.",
  development: "После коммита Init программа переключится на рабочую ветку и запишет файлы проекта отдельным коммитом.",
};
let originCheckSequence = 0;

/**
 * Возвращает значение поля Git из настроек или встроенное значение.
 */
function projectGitDefault(field, gitSettings) {
  return gitSettings?.[field] ?? builtInProjectGitDefaults[field];
}

/**
 * Переносит настройки Git в форму проекта, не затирая ручные правки.
 */
function applyProjectGitDefaults(gitSettings) {
  // Обновление настроек не должно затирать ручные правки в черновике проекта.
  for (const [field, input] of Object.entries(projectGitFields)) {
    if (!editedProjectGitFields.has(input)) input.value = projectGitDefault(field, gitSettings);
  }
  updateProjectGitAction();
}

/**
 * Собирает параметры инициализации Git для запроса сборки.
 */
function projectRepositoryRequest() {
  const action = projectGitAction.value;
  return {
    action,
    origin: projectOrigin.value.trim() || null,
    mainBranch: mainBranch.value.trim(),
    ...(action === "development" && {
      developmentBranch: developmentBranch.value.trim(),
      templateCommitMessage: templateCommitMessage.value.trim(),
    }),
  };
}

/**
 * Показывает результат проверки origin в форме.
 */
function setProjectOriginStatus(text = "", kind = "") {
  const status = $("project-origin-status");
  status.textContent = text;
  status.dataset.kind = kind;
  status.hidden = !text;
}

/**
 * Сбрасывает результат предыдущей проверки origin и счётчик ответов.
 */
function resetProjectOriginCheck() {
  originCheckSequence += 1;
  verifyOriginButton.disabled = !projectOrigin.value.trim();
  setProjectOriginStatus();
}

/**
 * Блокирует настройки Git на время сборки или проверки.
 */
function setProjectRepositoryBusy(busy) {
  // Сборка проверяет origin заново. Предыдущий результат уже не описывает
  // состояние репозитория в момент сборки.
  if (busy) resetProjectOriginCheck();
  repositoryControls.disabled = busy;
}

/**
 * Показывает поля, нужные для выбранного действия Git.
 */
function updateProjectGitAction() {
  const usesDevelopmentBranch = projectGitAction.value === "development";
  developmentBranch.disabled = !usesDevelopmentBranch;
  templateCommitMessage.disabled = !usesDevelopmentBranch;
  $("project-git-action-hint").textContent = gitActionHints[projectGitAction.value];
}

// «Сохранение» может открыться до окончания загрузки настроек пользователя.
applyProjectGitDefaults();
for (const input of Object.values(projectGitFields)) {
  const event = input === projectGitAction ? "change" : "input";
  input.addEventListener(event, () => {
    editedProjectGitFields.add(input);
    setStatus("save");
  });
}
projectGitAction.addEventListener("change", updateProjectGitAction);
projectOrigin.addEventListener("input", () => {
  // Пока идёт проверка, пользователь может заменить адрес. Ответ на запрос
  // к старому origin больше не должен появляться рядом с новым адресом.
  resetProjectOriginCheck();
  setStatus("save");
});
verifyOriginButton.addEventListener("click", async () => {
  const origin = projectOrigin.value.trim();
  if (!origin) return;
  const sequence = ++originCheckSequence;
  verifyOriginButton.disabled = true;
  setProjectOriginStatus("Проверяем origin…");
  try {
    await invoke("verify_project_origin", { origin });
    if (sequence === originCheckSequence) setProjectOriginStatus("Репозиторий пуст.", "success");
  } catch (error) {
    if (sequence === originCheckSequence) setProjectOriginStatus(String(error), "error");
  } finally {
    if (sequence === originCheckSequence) verifyOriginButton.disabled = false;
  }
});
