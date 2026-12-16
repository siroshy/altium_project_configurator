// Переключение режимов приложения: главная, создание проекта
// и работа с существующим проектом.

"use strict";

const createProjectButton = $("create-project");
const openProjectButton = $("open-project");
const existingProjectTabs = [...$("existing-project-tabs").querySelectorAll('[role="tab"]')];

/**
 * Переключает вкладку открытого проекта и панель действий обновления.
 */
function showExistingProjectTab(tab, focus) {
  if (tab?.getAttribute("aria-selected") !== "true") $("workspace").scrollTop = 0;
  activateTabs(existingProjectTabs, tab, focus);
  $("update-stage-bar").hidden = tab?.id !== "tab-updates";
}

/**
 * Показывает выбранный режим приложения и соответствующую навигацию.
 */
function showProjectMode(mode) {
  const isHome = mode === "home";
  const isCreation = mode === "create";
  const isExisting = mode === "existing";

  // У каждого режима своя навигация. Сначала открываем нужную группу,
  // чтобы при переключении фокус мог сразу перейти на её активную вкладку.
  $("home").hidden = !isHome;
  $("project-navigation").hidden = isHome;
  $("creation-tabs").hidden = !isCreation;
  $("creation-stage-bar").hidden = !isCreation;
  $("existing-project-tabs").hidden = !isExisting;
  $("workspace").scrollTop = 0;
  showTab(isCreation ? "project" : null, isCreation);
  showExistingProjectTab(isExisting ? $("tab-overview") : null, isExisting);

  if (isHome) createProjectButton.focus();
  // Применяем изменения каталогов, сделанные вне конструктора, сохраняя черновик сборки.
  if (isCreation) syncCatalogs(new Map(catalogs));
}

/**
 * Открывает диалог выбора существующего проекта и загружает его обзор.
 */
async function openExistingProject() {
  const status = $("project-open-status");
  status.textContent = "";
  createProjectButton.disabled = true;
  openProjectButton.disabled = true;
  try {
    const project = await invoke("pick_existing_project", {
      defaultPath: userSettings.projectDirectory || null,
    });
    // При отмене диалога режим не меняется. Показываем обзор только после открытия файла.
    if (!project) return;
    openProjectForUpdates(project);
    showProjectMode("existing");
  } catch (error) {
    status.textContent = String(error);
  } finally {
    createProjectButton.disabled = false;
    openProjectButton.disabled = false;
    if (!$("home").hidden) openProjectButton.focus();
  }
}

bindTabs(existingProjectTabs, showExistingProjectTab);
createProjectButton.addEventListener("click", () => {
  $("project-open-status").textContent = "";
  // Пересчитываем дату при входе в форму, если приложение было открыто до смены месяца.
  updateProjectDefaults();
  showProjectMode("create");
});
openProjectButton.addEventListener("click", openExistingProject);
$("show-home").addEventListener("click", () => showProjectMode("home"));
