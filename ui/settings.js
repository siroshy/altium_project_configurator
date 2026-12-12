"use strict";

const defaultAccent = "#0172ad";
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
  const color = /^#[0-9a-f]{6}$/i.test(accent) ? accent.toLowerCase() : defaultAccent;
  if (color === defaultAccent) {
    for (const token of ["--accent", "--accent-fill", "--accent-ink", "--accent-hover-tint"]) {
      root.style.removeProperty(token);
    }
    return;
  }
  const channels = colorChannels(color);
  const lightFill = luminance(channels) > .179;
  root.style.setProperty("--accent-fill", color);
  root.style.setProperty("--accent-ink", lightFill ? "#000" : "#fff");
  root.style.setProperty("--accent-hover-tint", lightFill ? "#fff" : "#000");
  const surface = getComputedStyle(root).getPropertyValue("--raised").trim();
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

function renderSettingsCatalogs() {
  const list = $("settings-catalog-list");
  list.replaceChildren();
  if (!settingsCatalogs.size) list.append(element("li", "muted", "Каталоги не подключены."));
  for (const catalog of settingsCatalogs.values()) {
    const row = element("li", "settings-catalog");
    const info = element("div");
    info.append(element("strong", "", catalog.name));
    if (catalog.error) info.append(element("p", "module-error", catalog.error));
    const remove = button("Удалить", "text-button", () => {
      settingsCatalogs.delete(catalog.id);
      renderSettingsCatalogs();
    });
    remove.setAttribute("aria-label", `Удалить каталог «${catalog.name}»`);
    row.append(info, remove);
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
  settingsCatalogs.clear();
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
$("settings-pick-catalog").addEventListener("click", () => addSettingsCatalogs(async () => {
  const paths = await invoke("pick_catalogs");
  return paths.map((path) => invoke("read_catalog", { path }));
}));
$("settings-standard-catalog").addEventListener("click", () => addSettingsCatalogs(() => [invoke("standard_catalog")]));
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
    const catalogImports = [...settingsCatalogs.values()]
      .filter((catalog) => catalog.contents !== undefined).map((catalog) => catalog.contents);
    await invoke("save_settings", { settings, catalogImports });
    userSettings = settings;
    if (settingsLoadError) {
      settingsLoadError = "";
      setStatus("home");
    }
    if (!destinationEdited) destination = settings.projectDirectory ?? "";
    updateProjectDefaults();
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

async function initializeSettings() {
  const [settings, fields] = await Promise.allSettled([invoke("load_settings"), invoke("project_fields")]);
  let sources = [];
  if (settings.status === "fulfilled") {
    userSettings = settings.value.settings;
    sources = settings.value.catalogs;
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
  syncCatalogs(new Map(sources.map((catalog) => [catalog.id, catalog])));
  $("open-settings").disabled = false;
}

if (window.__TAURI__) void initializeSettings();
