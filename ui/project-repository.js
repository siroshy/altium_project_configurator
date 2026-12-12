"use strict";

// Предзаполнение полей Git на вкладке «Сохранение».
const projectRepositoryDefaults = Object.freeze({
  mainBranch: "main",
  developmentBranch: "dev",
  templateCommitMessage: "Внесение шаблона",
});

const projectOrigin = $("project-origin");
const repositoryControls = $("project-repository");
const verifyOriginButton = $("verify-project-origin");
const projectGitAction = $("project-git-action");
const mainBranch = $("project-main-branch");
const developmentBranch = $("project-development-branch");
const templateCommitMessage = $("project-template-commit-message");
const gitActionHints = {
  empty: "Создаётся репозиторий без коммитов.",
  readme: "В коммит Init войдёт только README.md с названием проекта.",
  development: "После коммита Init программа переключится на рабочую ветку и запишет файлы проекта отдельным коммитом.",
};
let originCheckSequence = 0;
mainBranch.value = projectRepositoryDefaults.mainBranch;
developmentBranch.value = projectRepositoryDefaults.developmentBranch;
templateCommitMessage.value = projectRepositoryDefaults.templateCommitMessage;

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

function setProjectOriginStatus(text = "", kind = "") {
  const status = $("project-origin-status");
  status.textContent = text;
  status.dataset.kind = kind;
  status.hidden = !text;
}

function resetProjectOriginCheck() {
  originCheckSequence += 1;
  verifyOriginButton.disabled = !projectOrigin.value.trim();
  setProjectOriginStatus();
}

function setProjectRepositoryBusy(busy) {
  // Сборка проверяет origin заново. Предыдущий результат уже не описывает
  // состояние репозитория в момент сборки.
  if (busy) resetProjectOriginCheck();
  repositoryControls.disabled = busy;
}

projectGitAction.addEventListener("change", () => {
  const usesDevelopmentBranch = projectGitAction.value === "development";
  developmentBranch.disabled = !usesDevelopmentBranch;
  templateCommitMessage.disabled = !usesDevelopmentBranch;
  $("project-git-action-hint").textContent = gitActionHints[projectGitAction.value];
  setStatus("save");
});
projectOrigin.addEventListener("input", () => {
  // Пока идёт проверка, пользователь может заменить адрес. Ответ на запрос
  // к старому origin больше не должен появляться рядом с новым адресом.
  resetProjectOriginCheck();
  setStatus("save");
});
for (const input of [mainBranch, developmentBranch, templateCommitMessage]) {
  input.addEventListener("input", () => setStatus("save"));
}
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
