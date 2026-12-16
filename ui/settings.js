// Диалог настроек: тема, каталоги, кэш модулей, значения полей
// проекта по умолчанию и параметры инициализации Git.

"use strict";

const settingsTabs = [...document.querySelectorAll("[data-settings-tab]")];
const settingsDialog = $("settings-dialog");
const settingsGitFields = {
  action: $("settings-git-action"),
  mainBranch: $("settings-git-main-branch"),
  developmentBranch: $("settings-git-development-branch"),
  templateCommitMessage: $("settings-git-template-commit-message"),
};
// Поддерживаем один список действий для настроек и формы сохранения проекта.
settingsGitFields.action.replaceChildren(...Array.from(projectGitAction.options, (option) => option.cloneNode(true)));
let userSettings = {
  theme: "dark",
  projectDirectory: null,
  catalogs: [],
  cacheModules: false,
  projectDefaults: {},
};
let projectFieldGroups = [];
let settingsCatalogs = new Map();
let settingsBusy = false;
let settingsLoadError = "";

/**
 * Проверяет, можно ли сохранить значение по умолчанию для поля.
 */
function allowsProjectDefault(field) {
  return !field.readOnly && !field.projectSpecific;
}

/**
 * Заполняет поля Git в настройках сохранёнными или встроенными значениями.
 */
function renderGitSettings() {
  for (const [field, input] of Object.entries(settingsGitFields)) {
    input.value = projectGitDefault(field, userSettings.git);
  }
}

/**
 * Собирает значения Git из формы настроек; пустые поля означают встроенные
 * значения.
 */
function gitSettingsForSave() {
  // Очистка поля возвращает встроенное значение при автоподстановке.
  return Object.fromEntries(Object.entries(settingsGitFields).map(([field, input]) => [
    field, input.value.trim() || null,
  ]));
}

/**
 * Возвращает значение поля проекта по умолчанию с учётом текущего месяца.
 */
function projectFieldDefault(field) {
  const defaults = userSettings.projectDefaults;
  if (allowsProjectDefault(field) && Object.hasOwn(defaults, field.key)) return defaults[field.key];
  if (field.defaultToCurrentMonth) {
    // Используем календарный месяц компьютера, чтобы дата совпала с локальным временем у границы месяца.
    const localDate = new Date();
    const month = String(localDate.getMonth() + 1).padStart(2, "0");
    const year = String(localDate.getFullYear()).padStart(4, "0");
    return `${month}.${year}`;
  }
  return field.defaultValue ?? "";
}

/**
 * Показывает сообщение или ошибку в диалоге настроек.
 */
function setSettingsStatus(text = "", kind = "") {
  const status = $("settings-status");
  status.textContent = text;
  status.dataset.kind = kind;
  status.title = text;
}

/**
 * Блокирует элементы диалога настроек на время операции.
 */
function setSettingsBusy(busy) {
  settingsBusy = busy;
  for (const id of ["settings-content", "close-settings", "cancel-settings", "save-settings"]) {
    $(id).disabled = busy;
  }
}

/**
 * Отрисовывает подключённые каталоги в настройках с возможностью удаления.
 */
function renderSettingsCatalogs() {
  const list = $("settings-catalog-list");
  list.replaceChildren();
  const connected = [standardCatalog, ...settingsCatalogs.values()].filter(Boolean);
  if (!connected.length) list.append(element("li", "muted", "Каталоги не подключены."));
  for (const catalog of connected) {
    const row = element("li", "settings-catalog");
    const info = element("div", "settings-catalog-info");
    info.append(element("strong", "", catalog.name));
    if (catalog.error) {
      info.append(element("p", "module-error", catalog.error));
    } else {
      // Как и в списке сборки, каждый адрес считается одним модулем.
      const count = new Set(catalog.repositories).size;
      const facts = [`Модулей — ${count}`];
      if (catalog.supplier) facts.push(`Поставщик — ${catalog.supplier}`);
      info.append(element("p", "settings-catalog-meta", facts.join(" · ")));
      if (catalog.description) {
        const description = element("p", "settings-catalog-meta settings-catalog-description", catalog.description);
        description.title = catalog.description;
        info.append(description);
      }
    }
    row.append(info);
    if (catalog === standardCatalog) {
      if (!catalog.error && !catalog.repositories.length) {
        info.append(element("p", "hint", "В папке defaults нет репозиториев модулей."));
      }
    } else {
      const remove = button("Удалить", "text-button", () => {
        settingsCatalogs.delete(catalog.id);
        renderSettingsCatalogs();
      });
      remove.setAttribute("aria-label", `Удалить каталог «${catalog.name}»`);
      row.append(remove);
    }
    list.append(row);
  }
}

/**
 * Строит поля значений по умолчанию для групп параметров проекта.
 */
function renderDefaultFields() {
  const container = $("settings-project-fields");
  container.replaceChildren();
  $("reset-project-defaults").disabled = !projectFieldGroups.length;
  if (!projectFieldGroups.length) {
    container.append(element("p", "module-error", "Не удалось загрузить список полей проекта."));
  }
  for (const group of projectFieldGroups) {
    const fields = group.fields.filter(allowsProjectDefault);
    if (!fields.length) continue;
    const expanded = group.showDefaultsExpanded;
    const section = element(expanded ? "fieldset" : "details", "settings-field-group");
    section.append(element(expanded ? "legend" : "summary", "", group.label));
    // Поля свёрнутых групп тоже участвуют в сохранении и сбросе значений.
    const grid = element("div", "settings-field-grid");
    for (const field of fields) {
      const label = element("label", "", field.label);
      const input = element("input");
      input.type = "text";
      input.name = field.key;
      input.value = projectFieldDefault(field);
      input.dataset.defaultValue = field.defaultValue ?? "";
      input.placeholder = field.example ?? "";
      input.autocomplete = "off";
      label.append(input);
      grid.append(label);
    }
    section.append(grid);
    container.append(section);
  }
}

/**
 * Загружает выбранные каталоги и добавляет успешно прочитанные в настройки.
 */
async function addSettingsCatalogs(load) {
  if (settingsBusy) return;
  setSettingsBusy(true);
  try {
    const results = await Promise.allSettled(await load());
    const errors = [];
    for (const result of results) {
      if (result.status === "fulfilled") {
        const catalog = result.value;
        if (!settingsCatalogs.has(catalog.id) || settingsCatalogs.get(catalog.id).error) {
          settingsCatalogs.set(catalog.id, catalog);
        }
      } else {
        errors.push(String(result.reason));
      }
    }
    renderSettingsCatalogs();
    setSettingsStatus(errors.join("\n"), errors.length ? "error" : "");
  } catch (error) {
    setSettingsStatus(String(error), "error");
  } finally {
    setSettingsBusy(false);
  }
}

/**
 * Переключает вкладку диалога настроек и сбрасывает её прокрутку.
 */
function showSettingsTab(tab, focus) {
  activateTabs(settingsTabs, tab, focus);
  $("settings-content").scrollTop = 0;
  // Список каталогов прокручивается внутри вкладки и имеет отдельную позицию.
  if (tab.id === "settings-tab-catalogs") $("settings-catalog-list").scrollTop = 0;
}

bindTabs(settingsTabs, showSettingsTab);
$("open-settings").addEventListener("click", () => {
  settingsCatalogs = new Map(catalogs);
  // В настройки записываются только подключённые пользователем JSON-каталоги.
  if (standardCatalog) settingsCatalogs.delete(standardCatalog.id);
  openAppearanceEditor(userSettings);
  $("settings-destination").value = userSettings.projectDirectory ?? "";
  $("settings-cache").checked = userSettings.cacheModules;
  showSettingsTab($("settings-tab-interface"), false);
  renderSettingsCatalogs();
  renderDefaultFields();
  renderGitSettings();
  setSettingsStatus(settingsLoadError, settingsLoadError ? "error" : "");
  clearNavigationHover();
  settingsDialog.showModal();
  $("settings-tab-interface").focus();
});
for (const id of ["close-settings", "cancel-settings"]) {
  $(id).addEventListener("click", () => settingsDialog.close());
}
settingsDialog.addEventListener("cancel", (event) => {
  if (settingsBusy) event.preventDefault();
});
settingsDialog.addEventListener("close", () => {
  clearNavigationHover();
  settingsCatalogs.clear();
  applySavedAppearance(userSettings);
  $("open-settings").focus();
});
systemTheme.addEventListener("change", () => {
  // Пока открыт редактор, остаёмся на палитре, которую выбрал пользователь для предпросмотра.
  if (!settingsDialog.open) applySavedAppearance(userSettings);
});
$("pick-settings-destination").addEventListener("click", async () => {
  const input = $("settings-destination");
  setSettingsBusy(true);
  try {
    const path = await invoke("pick_destination", { defaultPath: input.value || null });
    if (path) input.value = path;
    setSettingsStatus();
  } catch (error) {
    setSettingsStatus(String(error), "error");
  } finally {
    setSettingsBusy(false);
    input.focus();
  }
});
$("settings-pick-catalog").addEventListener("click", () => addSettingsCatalogs(async () => {
  const paths = await invoke("pick_catalogs");
  return paths.map((path) => invoke("read_catalog", { path }));
}));
$("clear-module-cache").addEventListener("click", async () => {
  setSettingsBusy(true);
  setSettingsStatus("Очистка кэша…");
  try {
    await invoke("clear_module_cache");
    setSettingsStatus("Кэш модулей очищен.", "success");
  } catch (error) {
    setSettingsStatus(String(error), "error");
  } finally {
    setSettingsBusy(false);
    $("clear-module-cache").focus();
  }
});
$("reset-project-defaults").addEventListener("click", () => {
  for (const input of $("settings-project-fields").querySelectorAll("input")) {
    input.value = input.dataset.defaultValue;
  }
});
$("settings-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  if (settingsBusy) return;
  const defaults = { ...userSettings.projectDefaults };
  for (const input of $("settings-project-fields").querySelectorAll("input")) {
    if (input.value === input.dataset.defaultValue) delete defaults[input.name];
    else defaults[input.name] = input.value;
  }
  const projectDirectory = $("settings-destination").value;
  const settings = {
    ...appearanceForSave(),
    projectDirectory: projectDirectory.trim() ? projectDirectory : null,
    cacheModules: $("settings-cache").checked,
    catalogs: [...settingsCatalogs.keys()],
    projectDefaults: defaults,
    git: gitSettingsForSave(),
  };
  setSettingsBusy(true);
  setSettingsStatus();
  try {
    const catalogImports = [...settingsCatalogs.values()]
      .filter((catalog) => catalog.contents !== undefined).map((catalog) => catalog.contents);
    await invoke("save_settings", { settings, catalogImports });
    userSettings = settings;
    settingsLoadError = "";
    if (!destinationEdited) destination = settings.projectDirectory ?? "";
    updateProjectDefaults();
    applyProjectGitDefaults(settings.git);
    syncCatalogs(new Map([...settingsCatalogs.values()].map(({ contents, ...catalog }) => [catalog.id, catalog])));
    setStatus("save");
    renderSummary();
    settingsDialog.close();
  } catch (error) {
    setSettingsStatus(String(error), "error");
  } finally {
    setSettingsBusy(false);
  }
});

/**
 * Загружает настройки, схему полей проекта и стандартный каталог при старте.
 */
async function initializeSettings() {
  const [settings, fields] = await Promise.allSettled([
    invoke("load_settings"), invoke("project_fields"), loadStandardCatalog(),
  ]);
  let sources = [];
  if (settings.status === "fulfilled") {
    userSettings = settings.value.settings;
    sources = settings.value.catalogs;
  } else {
    settingsLoadError = String(settings.reason);
  }
  applySavedAppearance(userSettings);
  if (!destinationEdited) destination = userSettings.projectDirectory ?? "";
  applyProjectGitDefaults(userSettings.git);
  if (fields.status === "fulfilled") {
    projectFieldGroups = fields.value;
    renderProjectFields(projectFieldGroups);
  } else {
    setStatus("project", String(fields.reason), "error");
    renderSummary();
  }
  syncCatalogs(new Map(sources.map((catalog) => [catalog.id, catalog])));
  $("open-settings").disabled = false;
}

if (window.__TAURI__) void initializeSettings();
