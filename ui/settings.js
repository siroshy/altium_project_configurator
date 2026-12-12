"use strict";

const defaultAccent = "#a6f1b6";
const systemTheme = matchMedia("(prefers-color-scheme: dark)");
const settingsTabs = [...document.querySelectorAll("[data-settings-tab]")];
const settingsDialog = $("settings-dialog");
let userSettings = {
  theme: "dark",
  accent: defaultAccent,
  projectDirectory: null,
  catalogs: [],
  cacheModules: false,
  projectDefaults: {},
};
let projectFieldGroups = [];
let settingsCatalogs = new Map();
let settingsBusy = false;
let settingsLoadError = "";

function projectFieldDefault(field) {
  const defaults = userSettings.projectDefaults;
  return !field.readOnly && Object.hasOwn(defaults, field.key)
    ? defaults[field.key] : field.defaultValue ?? "";
}

function setAppearance(theme, accent) {
  const dark = theme === "dark" || (theme === "system" && systemTheme.matches);
  const root = document.documentElement;
  root.dataset.theme = dark ? "dark" : "light";
  const color = /^#[0-9a-f]{6}$/i.test(accent) ? accent : defaultAccent;
  const channels = colorChannels(color);
  root.style.setProperty("--accent-fill", color);
  root.style.setProperty("--accent-ink", luminance(channels) > .179 ? "#000" : "#fff");
  const surface = getComputedStyle(root).getPropertyValue("--button-hover").trim();
  const background = luminance(colorChannels(surface));
  const target = dark ? 255 : 0;
  let foreground = channels;
  for (let weight = .1; contrast(luminance(foreground), background) < 4.5; weight += .1) {
    foreground = channels.map((channel) => Math.round(channel + (target - channel) * weight));
  }
  root.style.setProperty("--accent", `rgb(${foreground.join(", ")})`);
}

function colorChannels(color) {
  return color.slice(1).match(/../g).map((part) => parseInt(part, 16));
}

function luminance(channels) {
  const [red, green, blue] = channels.map((channel) => {
    const value = channel / 255;
    return value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4;
  });
  return .2126 * red + .7152 * green + .0722 * blue;
}

function contrast(first, second) {
  return (Math.max(first, second) + .05) / (Math.min(first, second) + .05);
}

function previewAppearance() {
  const accent = $("settings-accent").value;
  $("accent-value").value = accent.toUpperCase();
  setAppearance($("settings-theme").value, accent);
}

function setSettingsStatus(text = "", kind = "") {
  const status = $("settings-status");
  status.textContent = text;
  status.dataset.kind = kind;
  status.title = text;
}

function setSettingsBusy(busy) {
  settingsBusy = busy;
  for (const id of ["settings-content", "close-settings", "cancel-settings", "save-settings"]) {
    $(id).disabled = busy;
  }
}

function setCatalogBusy(busy) {
  catalogBusy = busy;
  for (const id of ["open-settings", "pick-catalog", "standard-catalog"]) $(id).disabled = busy;
  for (const control of $("catalogs").querySelectorAll("button")) control.disabled = busy;
}

function renderSettingsCatalogs() {
  const list = $("settings-catalog-list");
  list.replaceChildren();
  if (!settingsCatalogs.size) list.append(element("li", "muted", "Каталоги не подключены."));
  for (const catalog of settingsCatalogs.values()) {
    const row = element("li", "settings-catalog");
    const info = element("div");
    info.append(element("strong", "", catalog.name), element("code", "", catalog.path));
    if (catalog.error) info.append(element("p", "module-error", catalog.error));
    const actions = element("div", "source-actions");
    if (catalog.error) {
      actions.append(button("Повторить", "text-button", () => changeCatalogs(true, async (sources) => {
        sources.set(catalog.path, await invoke("read_catalog", { path: catalog.path }));
        return [];
      })));
    }
    const remove = button("Удалить", "text-button", () => changeCatalogs(true, (sources) => {
      sources.delete(catalog.path);
      return [];
    }));
    remove.setAttribute("aria-label", `Удалить каталог «${catalog.name}»`);
    actions.append(remove);
    row.append(info, actions);
    list.append(row);
  }
}

function renderDefaultFields() {
  const container = $("settings-project-fields");
  container.replaceChildren();
  $("reset-project-defaults").disabled = !projectFieldGroups.length;
  if (!projectFieldGroups.length) {
    container.append(element("p", "module-error", "Не удалось загрузить список полей проекта."));
  }
  for (const group of projectFieldGroups) {
    const fields = group.fields.filter((field) => !field.readOnly);
    if (!fields.length) continue;
    const section = element("fieldset", "settings-field-group");
    section.append(element("legend", "", group.label));
    for (const field of fields) {
      const label = element("label", "", field.label);
      const input = element("input");
      input.type = "text";
      input.name = field.key;
      input.value = projectFieldDefault(field);
      input.dataset.defaultValue = field.defaultValue ?? "";
      input.placeholder = field.example ?? "";
      input.autocomplete = "off";
      if (field.key === "p_Name") input.maxLength = 248;
      label.append(input);
      section.append(label);
    }
    container.append(section);
  }
}

function addSource(sources, catalog) {
  if (!sources.has(catalog.path) || sources.get(catalog.path).error) {
    sources.set(catalog.path, catalog);
  }
}

async function pickCatalogSources(sources) {
  const paths = await invoke("pick_catalogs");
  const results = await Promise.allSettled(paths.map((path) => invoke("read_catalog", { path })));
  const errors = [];
  for (const result of results) {
    if (result.status === "fulfilled") addSource(sources, result.value);
    else errors.push(String(result.reason));
  }
  return errors;
}

async function addStandardSource(sources) {
  addSource(sources, await invoke("standard_catalog"));
  return [];
}

async function changeCatalogs(inDialog, change) {
  if (inDialog ? settingsBusy : catalogBusy) return;
  const setBusy = inDialog ? setSettingsBusy : setCatalogBusy;
  const report = inDialog ? setSettingsStatus : (text, kind) => setStatus("catalog", text, kind);
  const sources = inDialog ? new Map(settingsCatalogs) : new Map(catalogs);
  setBusy(true);
  try {
    const errors = await change(sources);
    if (inDialog) {
      settingsCatalogs = sources;
      renderSettingsCatalogs();
    } else if (sources.size !== catalogs.size
      || [...sources].some(([path, catalog]) => catalogs.get(path) !== catalog)) {
      await storeSettings({ ...userSettings, catalogs: [...sources.keys()] });
      syncCatalogs(sources);
    }
    report(errors.join("\n"), errors.length ? "error" : "");
  } catch (error) {
    report(String(error), "error");
  } finally {
    setBusy(false);
  }
}

async function storeSettings(settings) {
  await invoke("save_settings", { settings });
  userSettings = settings;
  if (settingsLoadError) {
    settingsLoadError = "";
    setStatus("home");
  }
}

bindTabs(settingsTabs, (tab, focus) => {
  activateTabs(settingsTabs, tab, focus);
  $("settings-content").scrollTop = 0;
});
$("open-settings").addEventListener("click", () => {
  settingsCatalogs = new Map(catalogs);
  $("settings-theme").value = userSettings.theme;
  $("settings-accent").value = userSettings.accent;
  $("settings-destination").value = userSettings.projectDirectory ?? "";
  $("settings-cache").checked = userSettings.cacheModules;
  activateTabs(settingsTabs, $("settings-tab-interface"), false);
  $("settings-content").scrollTop = 0;
  previewAppearance();
  renderSettingsCatalogs();
  renderDefaultFields();
  setSettingsStatus(settingsLoadError, settingsLoadError ? "error" : "");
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
  setAppearance(userSettings.theme, userSettings.accent);
  $("open-settings").focus();
});
systemTheme.addEventListener("change", () => {
  if (settingsDialog.open) previewAppearance();
  else setAppearance(userSettings.theme, userSettings.accent);
});
$("settings-theme").addEventListener("change", previewAppearance);
$("settings-accent").addEventListener("input", previewAppearance);
$("reset-accent").addEventListener("click", () => {
  $("settings-accent").value = defaultAccent;
  previewAppearance();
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
$("settings-pick-catalog").addEventListener("click", () => changeCatalogs(true, pickCatalogSources));
$("settings-standard-catalog").addEventListener("click", () => changeCatalogs(true, addStandardSource));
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
    theme: $("settings-theme").value,
    accent: $("settings-accent").value,
    projectDirectory: projectDirectory.trim() ? projectDirectory : null,
    cacheModules: $("settings-cache").checked,
    catalogs: [...settingsCatalogs.keys()],
    projectDefaults: defaults,
  };
  setSettingsBusy(true);
  setSettingsStatus();
  try {
    await storeSettings(settings);
    if (!destinationEdited) destination = settings.projectDirectory ?? "";
    updateProjectDefaults();
    syncCatalogs(settingsCatalogs);
    setStatus("save");
    renderSummary();
    settingsDialog.close();
  } catch (error) {
    setSettingsStatus(String(error), "error");
  } finally {
    setSettingsBusy(false);
  }
});

async function initializeSettings() {
  const [settings, fields] = await Promise.allSettled([invoke("load_settings"), invoke("project_fields")]);
  if (settings.status === "fulfilled") {
    userSettings = settings.value;
  } else {
    settingsLoadError = String(settings.reason);
    setStatus("home", settingsLoadError, "error");
  }
  setAppearance(userSettings.theme, userSettings.accent);
  if (!destinationEdited) destination = userSettings.projectDirectory ?? "";
  if (fields.status === "fulfilled") {
    projectFieldGroups = fields.value;
    renderProjectFields(projectFieldGroups);
  } else {
    setStatus("project", String(fields.reason), "error");
    renderSummary();
  }
  const sources = await Promise.all(userSettings.catalogs.map(async (path) => {
    try {
      return await invoke("read_catalog", { path });
    } catch (error) {
      return { path, name: path.split(/[/\\]/).pop(), repositories: [], error: String(error) };
    }
  }));
  syncCatalogs(new Map(sources.map((catalog) => [catalog.path, catalog])));
  setCatalogBusy(false);
}

if (window.__TAURI__) void initializeSettings();
