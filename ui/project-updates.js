// Режим открытого проекта: обзор, проверка и применение обновлений
// модулей и смена источника модуля.

"use strict";

const updateGroupLabels = {
  available: "Есть обновления",
  current: "Уже актуальны",
  unavailable: "Проверка или обновление недоступны",
  unchecked: "Модули проекта",
};

const projectUpdateForm = $("confirm-project-update");
const moduleSourceDialog = $("change-module-source");
const selectedModuleUpdates = new Set();
let updateProject = null;
let projectUpdateCheck = null;
let projectUpdateBusy = false;
let editedSourceIndex = null;

/**
 * Открывает обзор проекта в режиме обновлений со стандартными флажками.
 */
function openProjectForUpdates(project) {
  $("generate-project-backups").checked = true;
  setProjectForUpdates(project);
  showProjectUpdateStatus();
}

/**
 * Сохраняет текущий проект и результат проверки и перерисовывает экран.
 */
function setProjectForUpdates(project, check = null) {
  updateProject = project;
  projectUpdateCheck = check;
  selectedModuleUpdates.clear();
  renderOpenedProject(project);
  renderProjectUpdateGroups();
}

/**
 * Показывает сообщение или ошибку над списком обновлений.
 */
function showProjectUpdateStatus(message = "", error = false) {
  const status = $("project-update-status");
  status.textContent = message;
  status.classList.toggle("project-update-warning", error);
}

/**
 * Обновляет доступность кнопок и флажков обновления.
 */
function updateProjectActions() {
  $("show-home").disabled = projectUpdateBusy;
  $("check-project-updates").disabled = projectUpdateBusy || !updateProject?.modules.length;
  $("generate-project-backups").disabled = projectUpdateBusy || !updateProject?.modules.length;
  $("apply-project-updates").disabled = projectUpdateBusy || !selectedModuleUpdates.size;
  $("apply-project-updates").textContent = selectedModuleUpdates.size
    ? `Обновить проект (${selectedModuleUpdates.size})`
    : "Обновить проект";
  for (const control of $("project-update-groups").querySelectorAll("[data-project-update-control]")) {
    control.disabled = projectUpdateBusy || control.dataset.projectUpdateControl === "unavailable";
  }
}

/**
 * Группирует модули по статусу обновления и отрисовывает список.
 */
function renderProjectUpdateGroups() {
  const notice = updateProject.lockError
    ?? (!updateProject.modules.length ? "В APClock нет модулей." : "");
  $("project-updates-notice").textContent = notice;
  $("project-updates-notice").hidden = !notice;

  const groups = new Map(Object.keys(updateGroupLabels).map((status) => [status, []]));
  for (const [index, module] of updateProject.modules.entries()) {
    const result = projectUpdateCheck?.modules[index];
    groups.get(result?.status ?? "unchecked").push(renderUpdateModule(index, module, result));
  }

  const content = document.createDocumentFragment();
  for (const [status, rows] of groups) {
    if (!rows.length) continue;
    const group = element("section", "panel project-update-group");
    const list = element("ul", "opened-project-list");
    list.append(...rows);
    group.append(element("h2", "", updateGroupLabels[status]), list);
    content.append(group);
  }
  $("project-update-groups").replaceChildren(content);
  updateProjectActions();
}

/**
 * Создаёт строку модуля с флажком, версиями, замечаниями и кнопкой смены
 * источника.
 */
function renderUpdateModule(index, module, result) {
  const item = element("li");
  const row = element("div", "project-update-row");
  const details = element("div");
  const label = element("label", "project-update-checkbox");
  const checkbox = element("input");
  checkbox.type = "checkbox";
  checkbox.dataset.projectUpdateControl = result?.status === "available" ? "select" : "unavailable";
  checkbox.setAttribute("aria-label", `Обновить ${module.name} (${module.customName ?? module.originalName})`);
  checkbox.checked = selectedModuleUpdates.has(index);
  checkbox.addEventListener("change", () => {
    if (checkbox.checked) selectedModuleUpdates.add(index);
    else selectedModuleUpdates.delete(index);
    updateProjectActions();
  });
  label.append(checkbox, element("strong", "", module.name));
  details.append(label, element("p", "opened-project-file-name", module.customName ?? module.originalName));

  const tags = element("div", "project-update-tags");
  tags.append(renderUpdateTag("Установлен", module.tag), renderUpdateTag("Доступен", result?.availableTag?.name ?? "—"));
  details.append(tags, element("p", "hint project-update-source", module.repository));
  const integrity = integrityNotice(result?.integrity);
  if (integrity) details.append(element("p", "hint project-update-warning", integrity));
  for (const notice of result?.notices ?? []) details.append(element("p", "hint", notice));

  const edit = button("Сменить источник", "text-button", () => editModuleSource(index));
  edit.dataset.projectUpdateControl = "source";
  edit.dataset.moduleSourceIndex = String(index);
  edit.setAttribute("aria-label", `Сменить источник модуля ${module.name}`);
  row.append(details, edit);
  item.append(row);
  return item;
}

/**
 * Форматирует подпись с именем тега.
 */
function renderUpdateTag(label, tag) {
  const text = element("span", "hint", `${label} `);
  text.append(element("code", "", tag));
  return text;
}

/**
 * Возвращает пояснение для изменённого или непроверенного файла модуля.
 */
function integrityNotice(integrity) {
  if (integrity === "modified") return "В модуль внесены изменения.";
  if (integrity === "unknown") return "Не удалось сверить файл с оригиналом.";
  return "";
}

/**
 * Запрашивает проверку обновлений и показывает её результат.
 */
async function checkExistingProjectUpdates() {
  projectUpdateCheck = null;
  selectedModuleUpdates.clear();
  projectUpdateBusy = true;
  renderProjectUpdateGroups();
  showProjectUpdateStatus("Проверяем теги и хеши модулей…");
  try {
    const result = await invoke("check_project_updates", {
      projectFile: updateProject.projectFile,
      cacheModules: userSettings.cacheModules,
    });
    setProjectForUpdates(result.project, result);
    showProjectUpdateStatus("Отметьте модули, которые хотите обновить.");
    if (!result.modules.some((module) => module.status === "available")) {
      showProjectUpdateStatus("Проверка завершена.");
    }
  } catch (error) {
    showProjectUpdateStatus(String(error), true);
  } finally {
    projectUpdateBusy = false;
    updateProjectActions();
    if (!$("project-updates").hidden) $("check-project-updates").focus();
  }
}

/**
 * Показывает подтверждение с перечнем выбранных файлов и режимом резервных
 * копий.
 */
function askToUpdateProject() {
  const list = $("confirm-update-modules");
  list.replaceChildren();
  $("confirm-update-backups").textContent = $("generate-project-backups").checked
    ? "Рядом с каждым заменяемым файлом будет сохранена резервная копия .back."
    : "Выбранные файлы будут заменены без резервных копий .back.";
  for (const index of selectedModuleUpdates) {
    const module = updateProject.modules[index];
    const result = projectUpdateCheck.modules[index];
    const row = element("li");
    row.append(element("strong", "", module.name));
    row.append(element("p", "opened-project-file-name", module.customName ?? module.originalName));
    row.append(element("p", "hint", `${module.tag} → ${result.availableTag.name}`));
    const integrity = integrityNotice(result.integrity);
    if (integrity) row.append(element("p", "hint project-update-warning",
      result.integrity === "modified" ? "Локальные правки в этом файле будут заменены." : integrity));
    list.append(row);
  }
  projectUpdateForm.showModal();
}

/**
 * Отправляет запрос на обновление выбранных модулей и обновляет экран.
 */
async function applyExistingProjectUpdates() {
  const check = projectUpdateCheck;
  const selections = [...selectedModuleUpdates].map((index) => {
    const { availableTag, localHash } = check.modules[index];
    return { index, tag: availableTag, localHash };
  });
  projectUpdateForm.close();
  projectUpdateBusy = true;
  updateProjectActions();
  showProjectUpdateStatus("Обновляем выбранные модули…");
  try {
    const project = await invoke("update_existing_project", {
      request: {
        projectFile: updateProject.projectFile,
        projectHash: check.projectHash,
        lockHash: updateProject.lockHash,
        selections,
        generateBackups: $("generate-project-backups").checked,
      },
      cacheModules: userSettings.cacheModules,
    });
    // Результаты для остальных модулей остаются на экране. При их применении
    // бэкенд заново сверит тег и хеш файла с планом, как и для первой партии.
    const modules = check.modules.map((result) => selectedModuleUpdates.has(result.index)
      ? { ...result, status: "current", integrity: "original", notices: [] }
      : result);
    setProjectForUpdates(project, { projectHash: check.projectHash, modules });
    showProjectUpdateStatus(`Обновлено модулей: ${selections.length}.`);
  } catch (error) {
    showProjectUpdateStatus(String(error), true);
  } finally {
    projectUpdateBusy = false;
    updateProjectActions();
    if (!$("project-updates").hidden) $("check-project-updates").focus();
  }
}

/**
 * Открывает диалог смены источника для указанного модуля.
 */
function editModuleSource(index) {
  const module = updateProject.modules[index];
  editedSourceIndex = index;
  $("module-source-name").textContent = `${module.name} · ${module.customName ?? module.originalName}`;
  $("module-source-input").value = module.repository;
  showModuleSourceError();
  moduleSourceDialog.showModal();
  $("module-source-input").focus();
}

/**
 * Показывает или скрывает ошибку в диалоге смены источника.
 */
function showModuleSourceError(error = "") {
  const message = $("module-source-error");
  message.textContent = error;
  message.hidden = !error;
}

/**
 * Блокирует элементы диалога смены источника на время операции.
 */
function setModuleSourceBusy(busy) {
  for (const control of moduleSourceDialog.querySelectorAll("button, input")) control.disabled = busy;
}

/**
 * Открывает выбор папки для локального пути к репозиторию модуля.
 */
async function chooseModuleSource() {
  const input = $("module-source-input");
  showModuleSourceError();
  setModuleSourceBusy(true);
  try {
    // Бэкенд использует путь как начальную папку только если она существует.
    const directory = await invoke("pick_destination", { defaultPath: input.value.trim() || null });
    if (directory) input.value = directory;
  } catch (error) {
    showModuleSourceError(String(error));
  } finally {
    setModuleSourceBusy(false);
    input.focus();
  }
}

/**
 * Сохраняет новый источник модуля в APClock.
 */
async function saveModuleSource(event) {
  event.preventDefault();
  const index = editedSourceIndex;
  const repository = $("module-source-input").value.trim();
  if (repository === updateProject.modules[index].repository) {
    moduleSourceDialog.close();
    return;
  }
  showModuleSourceError();
  setModuleSourceBusy(true);
  projectUpdateBusy = true;
  updateProjectActions();
  try {
    const project = await invoke("change_module_repository", {
      change: { projectFile: updateProject.projectFile, lockHash: updateProject.lockHash, index, repository },
    });
    setProjectForUpdates(project);
    moduleSourceDialog.close();
    showProjectUpdateStatus("Источник сохранён. Проверьте обновления.");
  } catch (error) {
    showModuleSourceError(String(error));
  } finally {
    projectUpdateBusy = false;
    setModuleSourceBusy(false);
    updateProjectActions();
  }
}

$("check-project-updates").addEventListener("click", checkExistingProjectUpdates);
$("apply-project-updates").addEventListener("click", askToUpdateProject);
$("confirm-apply-updates").addEventListener("click", applyExistingProjectUpdates);
$("choose-module-source").addEventListener("click", chooseModuleSource);
$("cancel-module-source").addEventListener("click", () => moduleSourceDialog.close());
$("module-source-form").addEventListener("submit", saveModuleSource);
moduleSourceDialog.addEventListener("cancel", (event) => {
  if ($("cancel-module-source").disabled) event.preventDefault();
});
moduleSourceDialog.addEventListener("close", () => {
  $("project-update-groups").querySelector(`[data-module-source-index="${editedSourceIndex}"]`)?.focus();
  editedSourceIndex = null;
});
