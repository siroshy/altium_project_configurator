"use strict";

const $ = (id) => document.getElementById(id);
const tabs = [...document.querySelectorAll("[data-tab]")];
const moduleTabs = [...document.querySelectorAll("[data-module-tab]")];
const catalogs = new Map();
let standardCatalog = null;
const hiddenCatalogs = new Set();
const repositories = new Map();
const tagLoads = [];
const stageMessages = new Map();
const nextLabels = {
  project: "К каталогу →",
  catalog: "К сохранению →",
};
let activeTab = null;
let loading = 0;
let refreshing = false;
let visibleCatalogCount = 0;
let visibleRepositories = new Set();
let destination = "";
let destinationEdited = false;
const editedProjectFields = new Set();
const boardRequiredMessage = "Выберите плату на вкладке «Сборка из каталога» перед сборкой проекта.";

function invoke(command, args) {
  const tauri = window.__TAURI__?.core;
  return tauri ? tauri.invoke(command, args) : Promise.reject("Откройте интерфейс в приложении Tauri.");
}

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(text, className, action) {
  const node = element("button", className, text);
  node.type = "button";
  node.addEventListener("click", action);
  return node;
}

function showTab(id, focus = false) {
  if (activeTab !== id) $("workspace").scrollTop = 0;
  if (id !== "catalog") $("catalog-filter").open = false;
  activeTab = id;
  activateTabs(tabs, id ? $(`tab-${id}`) : null, focus);
  $("step-back").hidden = !id || id === "project";
  $("step-next").hidden = !id || id === "save";
  $("step-next").textContent = nextLabels[id] ?? "";
  $("build-project").hidden = id !== "save";
  renderStatus();
}

function activateTabs(list, selectedTab, focus) {
  for (const tab of list) {
    const active = tab === selectedTab;
    tab.setAttribute("aria-selected", String(active));
    tab.tabIndex = active ? 0 : -1;
    $(tab.getAttribute("aria-controls")).hidden = !active;
    if (active && focus) tab.focus();
  }
}

function bindTabs(list, activate) {
  for (const [index, tab] of list.entries()) {
    tab.addEventListener("click", () => activate(tab, false));
    tab.addEventListener("keydown", (event) => {
      const previous = (index + list.length - 1) % list.length;
      const next = (index + 1) % list.length;
      const targets = { ArrowLeft: previous, ArrowRight: next, Home: 0, End: list.length - 1 };
      if (!Object.hasOwn(targets, event.key)) return;
      event.preventDefault();
      activate(list[targets[event.key]], true);
    });
  }
}

bindTabs(tabs, (tab, focus) => showTab(tab.dataset.tab, focus));
bindTabs(moduleTabs, (tab, focus) => activateTabs(moduleTabs, tab, focus));

function moveStage(offset) {
  if (offset > 0 && activeTab === "project" && !projectName()) {
    $("project-name")?.focus();
    return;
  }
  const index = tabs.findIndex((tab) => tab.dataset.tab === activeTab);
  const target = tabs[index + offset];
  if (target) showTab(target.dataset.tab, true);
}

function setStatus(stage, text = "", kind = "") {
  if (text) stageMessages.set(stage, { text, kind });
  else stageMessages.delete(stage);
  if (stage === activeTab) renderStatus();
}

function renderStatus() {
  const { text, kind } = stageMessages.get(activeTab) ?? { text: stageContext(), kind: "" };
  const status = $("stage-status");
  const line = text.replace(/[\r\n]+/g, " ").trim();
  if (status.textContent !== line) status.textContent = line;
  status.dataset.kind = kind;
  status.title = text;
}

function stageContext() {
  const name = projectName();
  switch (activeTab) {
    case "project": {
      if (!name) return "Введите название проекта. Оно станет именем папки и файла .PrjPcb.";
      const revision = $("field-p_Revision")?.value.trim();
      const version = $("field-p_Version")?.value.trim();
      return [`Проект «${name}»`, revision && `ревизия ${revision}`, version && `версия ${version}`]
        .filter(Boolean).join(" · ");
    }
    case "catalog": {
      const selected = selectedModules();
      const board = selectedBoard(selected);
      const parts = [
        `Каталогов отображается: ${visibleCatalogCount} из ${catalogs.size}`,
        `Схемных листов выбрано: ${selected.length - Number(Boolean(board))}`,
        `Плата: ${board?.preview.metadata.name ?? "не выбрана"}`,
      ];
      const entries = [...repositories.values()].filter((repo) => visibleRepositories.has(repo.address));
      const pending = entries.filter((repo) => repo.status === "loading" || repo.refreshing).length;
      const errors = entries.filter((repo) => repo.error).length;
      if (pending) parts.push(`Загружается: ${pending}`);
      if (errors) parts.push(`Ошибок загрузки: ${errors}`);
      return parts.join(" · ");
    }
    case "save":
      if (!name) return "Укажите название на вкладке «Параметры проекта».";
      if (!selectedBoard()) return boardRequiredMessage;
      if (!destination) return "Выберите папку, в которой будет создан проект.";
      return `Папка проекта: ${$("destination-preview").textContent}`;
    default:
      return "";
  }
}

function renderCatalogs() {
  const list = $("catalogs");
  list.replaceChildren();
  if (!catalogs.size) {
    list.append(element("p", "muted", "Каталоги не подключены."));
  }
  for (const catalog of catalogs.values()) {
    const row = element("label", "catalog-option");
    const checkbox = element("input");
    const alwaysConnected = catalog === standardCatalog;
    checkbox.type = "checkbox";
    checkbox.checked = alwaysConnected || (!catalog.error && !hiddenCatalogs.has(catalog.id));
    checkbox.disabled = alwaysConnected || Boolean(catalog.error);
    checkbox.addEventListener("change", () => {
      if (checkbox.checked) hiddenCatalogs.delete(catalog.id);
      else hiddenCatalogs.add(catalog.id);
      updateCatalogVisibility();
    });
    const name = element("span", catalog.error ? "module-error" : "", catalog.name);
    if (catalog.error) row.title = catalog.error;
    row.append(checkbox, name);
    list.append(row);
  }
}

function updateCatalogVisibility() {
  const visible = [...catalogs.values()].filter((catalog) => {
    return !catalog.error && (catalog === standardCatalog || !hiddenCatalogs.has(catalog.id));
  });
  visibleCatalogCount = visible.length;
  visibleRepositories = new Set(visible.flatMap((catalog) => catalog.repositories));
  const count = $("catalog-count");
  count.hidden = !catalogs.size;
  count.textContent = `${visibleCatalogCount}/${catalogs.size}`;
  filterModules();
  if (activeTab === "catalog") renderStatus();
}

async function loadStandardCatalog() {
  try {
    standardCatalog = await invoke("load_standard_catalog");
  } catch (error) {
    standardCatalog = { id: "standard-modules", name: "Стандартные модули", repositories: [], error: String(error) };
  }
}

function syncCatalogs(sources, refresh = false) {
  catalogs.clear();
  // Каталог из defaults не входит в настройки пользователя. При обновлении берём
  // текущий результат сканирования, даже если в карте источников ещё лежит старая версия.
  if (standardCatalog) catalogs.set(standardCatalog.id, standardCatalog);
  for (const catalog of sources.values()) {
    if (catalog.id !== standardCatalog?.id) catalogs.set(catalog.id, catalog);
  }
  // Настройки каталогов доступны на главной, а версии модулей загружаются в режиме создания.
  if (!activeTab) return;
  for (const id of hiddenCatalogs) {
    if (!catalogs.has(id)) hiddenCatalogs.delete(id);
  }
  const retained = new Set([...catalogs.values()].flatMap((catalog) => catalog.repositories));
  for (const [address, repo] of repositories) {
    if (retained.has(address)) continue;
    repositories.delete(address);
    repo.card.remove();
    if (repo.selected) setStatus("save");
  }
  renderCatalogs();
  updateCatalogVisibility();
  const updates = [];
  for (const address of retained) {
    let repo = repositories.get(address);
    const shouldRefresh = refresh && visibleRepositories.has(address);
    if (!repo) {
      repo = {
        address, card: element("article", "panel module"), tags: [], status: "loading",
        version: null, preview: null, kind: null, selected: false, revision: 0, refreshing: false,
      };
      repositories.set(address, repo);
      renderModule(repo);
    } else if (!shouldRefresh) continue;
    if (shouldRefresh) updates.push(new Promise((resolve) => tagLoads.push({ repo, refresh: true, resolve })));
    else tagLoads.push({ repo });
  }
  setStatus("catalog");
  renderSummary();
  pumpQueue();
  return Promise.all(updates);
}

function pumpQueue() {
  while (tagLoads.length && loading < 4) {
    const { repo, refresh, resolve } = tagLoads.shift();
    if (repositories.get(repo.address) !== repo) {
      resolve?.();
      continue;
    }
    loading += 1;
    refreshTags(repo, refresh).finally(() => {
      loading -= 1;
      resolve?.();
      pumpQueue();
    });
  }
}

async function refreshCatalogs() {
  const control = $("refresh-catalogs");
  if (control.disabled) return;
  refreshing = true;
  control.disabled = true;
  control.setAttribute("aria-busy", "true");
  setStatus("catalog");
  try {
    await loadStandardCatalog();
    await syncCatalogs(new Map(catalogs), true);
  } finally {
    refreshing = false;
    control.removeAttribute("aria-busy");
    filterModules();
  }
}

async function refreshTags(repo, refresh = false) {
  repo.refreshing = true;
  if (refresh) {
    repo.error = "";
    renderModule(repo);
  }
  try {
    const tags = await invoke("list_tags", {
      repository: repo.address, cacheModules: userSettings.cacheModules, refresh,
    });
    if (repositories.get(repo.address) !== repo) return;
    repo.tags = tags;
    if (!tags.length) {
      if (repo.selected) setStatus("save");
      repo.selected = false;
      repo.version = null;
      repo.preview = null;
      repo.status = "error";
      repo.error = "В репозитории нет тегов.";
      renderSummary();
      return;
    }
    const selectedTag = repo.selected && tags.find((item) => item.name === repo.version.name);
    const tag = selectedTag || tags[0];
    if (repo.preview && tag.name === repo.version.name && tag.objectId === repo.version.objectId) {
      repo.error = "";
      return;
    }
    await changeVersion(repo, tag);
  } catch (error) {
    if (repositories.get(repo.address) !== repo) return;
    if (!repo.preview) repo.status = "error";
    repo.error = String(error);
  } finally {
    repo.refreshing = false;
    if (repositories.get(repo.address) === repo) renderModule(repo);
  }
}

async function changeVersion(repo, tag) {
  const revision = ++repo.revision;
  const wasSelected = repo.selected;
  repo.selected = false;
  repo.version = tag;
  repo.preview = null;
  repo.status = "loading";
  repo.error = "";
  renderModule(repo);
  renderSummary();
  if (wasSelected) {
    setStatus("catalog", "Тег изменён. Добавьте новую версию модуля в проект.");
    setStatus("save");
  }
  try {
    const preview = await invoke("load_module", {
      version: { repository: repo.address, tag }, cacheModules: userSettings.cacheModules,
    });
    if (revision !== repo.revision || repositories.get(repo.address) !== repo) return;
    repo.preview = preview;
    repo.status = "ready";
  } catch (error) {
    if (revision !== repo.revision || repositories.get(repo.address) !== repo) return;
    repo.error = String(error);
    repo.status = "error";
  }
  renderModule(repo);
}

function renderModule(repo) {
  const { card, preview } = repo;
  const metadata = preview?.metadata;
  const focusedControl = card.contains(document.activeElement) ? document.activeElement.dataset.control : null;
  const fallbackName = repo.address.replace(/\.git\/?$/, "").split(/[/:\\]/).filter(Boolean).at(-1);
  repo.kind = metadata?.type ?? repo.kind;
  const grid = $(`modules-${repo.kind ?? "unclassified"}`);
  if (card.parentElement !== grid) grid.append(card);
  card.replaceChildren();
  const image = element("div", "module-image");
  if (preview?.image) {
    const screenshot = element("img");
    screenshot.src = preview.image;
    screenshot.alt = `Предпросмотр модуля «${metadata.name}»`;
    screenshot.loading = "lazy";
    screenshot.onerror = () => image.replaceChildren(element("span", "muted", "Предпросмотр недоступен"));
    image.append(screenshot);
  } else {
    const placeholder = repo.status === "loading" ? "Загрузка…" : "Предпросмотр недоступен";
    const caption = element("span", "muted", placeholder);
    if (preview?.imageError) caption.title = preview.imageError;
    image.append(caption);
  }
  const body = element("div", "module-body");
  const title = element("h3", "", metadata?.name || fallbackName || repo.address);
  title.title = `${title.textContent}\n${repo.address}`;
  body.append(title);
  const details = repo.error || [metadata?.category, metadata?.subcategory].filter(Boolean).join(" / ");
  const description = element("p", "module-details", details);
  if (details) description.title = details;
  if (repo.error) description.classList.add("module-error");
  body.append(description);

  const actions = element("div", "module-actions");
  if (repo.tags.length) {
    const select = element("select");
    select.dataset.control = "tag";
    select.disabled = repo.refreshing;
    select.setAttribute("aria-label", `Тег модуля «${title.textContent}»`);
    for (const tag of repo.tags) {
      const option = element("option", "", tag.name);
      option.value = tag.name;
      select.append(option);
    }
    select.value = repo.version?.name ?? "";
    select.addEventListener("change", () => {
      const tag = repo.tags.find((item) => item.name === select.value);
      if (tag) void changeVersion(repo, tag);
    });
    actions.append(select);
  }

  if (repo.status === "ready") {
    const action = repo.kind === "pcb" ? "Выбрать" : "Добавить";
    const toggle = button(repo.selected ? "Убрать" : action, "secondary", () => toggleModule(repo));
    toggle.dataset.control = "select";
    toggle.setAttribute("aria-pressed", String(repo.selected));
    actions.append(toggle);
  }
  body.append(actions);
  card.append(image, body);
  card.classList.toggle("selected", repo.selected);
  if (focusedControl) actions.querySelector(`[data-control="${focusedControl}"]`)?.focus({ preventScroll: true });
  filterModules();
  if (activeTab === "catalog") renderStatus();
}

function toggleModule(repo) {
  const board = repo.preview.metadata.type === "pcb";
  if (!repo.selected && board && selectedBoard()) {
    setStatus("catalog", "Сначала уберите выбранную плату из состава проекта.", "error");
    return;
  }
  setStatus("catalog");
  setStatus("save");
  repo.selected = !repo.selected;
  renderModule(repo);
  renderSummary();
}

function filterModules() {
  const query = $("module-search").value.trim().toLocaleLowerCase();
  const counts = { pcb: 0, schematic: 0 };
  const visible = { pcb: 0, schematic: 0, unclassified: 0 };
  let loadingUnclassified = false;
  let loadingVisible = false;
  for (const repo of repositories.values()) {
    if (!visibleRepositories.has(repo.address)) {
      repo.card.hidden = true;
      continue;
    }
    loadingVisible ||= repo.status === "loading" || repo.refreshing;
    const metadata = repo.preview?.metadata;
    const kind = repo.kind ?? "unclassified";
    const haystack = [
      repo.address, metadata?.name, metadata?.category, metadata?.subcategory, metadata?.document,
    ].filter(Boolean).join(" ").toLocaleLowerCase();
    repo.card.hidden = !haystack.includes(query);
    if (repo.kind) counts[kind] += 1;
    else if (repo.status === "loading") loadingUnclassified = true;
    if (!repo.card.hidden) visible[kind] += 1;
  }
  $("module-search").disabled = !visibleRepositories.size;
  // Обновление стандартного каталога доступно, даже если в defaults пока пусто.
  $("refresh-catalogs").disabled = refreshing || !standardCatalog || loadingVisible;
  $("catalog-unclassified").hidden = !visible.unclassified;
  for (const kind of Object.keys(counts)) {
    const count = $(`count-${kind}`);
    const empty = $(`empty-${kind}`);
    count.textContent = counts[kind];
    count.hidden = !counts[kind];
    empty.hidden = Boolean(visible[kind] || loadingUnclassified);
    if (!catalogs.size) empty.textContent = "Подключите каталоги в настройках.";
    else if (!visibleCatalogCount) empty.textContent = "Выберите каталоги для отображения.";
    else if (query) empty.textContent = "По этому запросу ничего не найдено.";
    else empty.textContent = kind === "pcb" ? "В выбранных каталогах нет плат." : "В выбранных каталогах нет схемных листов.";
  }
}

function selectedModules() {
  return [...repositories.values()].filter((repo) => repo.selected);
}

function selectedBoard(modules = selectedModules()) {
  return modules.find((repo) => repo.kind === "pcb");
}

function renderSummary() {
  const name = projectName();
  const selected = selectedModules();
  const list = $("selection");
  const summary = $("save-summary");
  list.replaceChildren();
  summary.replaceChildren();
  for (const repo of selected) {
    const metadata = repo.preview.metadata;
    addLine(list, metadata.name, repo.version.name, () => toggleModule(repo));
    addLine(summary, metadata.document.split("/").at(-1), repo.version.name);
  }
  addLine(summary, name ? `${name}.PrjPcb` : "Файл проекта", "");

  $("filename").textContent = name ? `${name}.PrjPcb` : "… .PrjPcb";
  $("destination").value = destination;
  const separator = /^(?:[a-z]:|\\\\)/i.test(destination) ? "\\" : "/";
  const suffix = destination.endsWith(separator) || destination.endsWith("/") ? "" : separator;
  $("destination-preview").textContent = destination && name ? `${destination}${suffix}${name}` : "—";
  renderStatus();
}

function projectName() {
  return $("project-name")?.value.trim() || "";
}

function renderProjectFields(groups) {
  for (const group of groups) {
    const body = $(group.primary ? "primary-parameters" : "extra-parameters");
    const heading = element("tr", "parameter-group");
    const name = element("th", "", group.label);
    name.colSpan = 3;
    heading.append(name);
    body.append(heading);
    for (const field of group.fields) {
      const row = element("tr", "parameter-row");
      const title = element("th");
      title.scope = "row";
      const label = element("label", "", field.label);
      const key = element("td", "parameter-key");
      const value = element("td");
      const input = element("input");
      input.type = "text";
      input.name = field.key;
      input.id = field.key === "p_Name" ? "project-name" : `field-${field.key}`;
      input.value = projectFieldDefault(field);
      input.placeholder = field.example ?? "";
      input.autocomplete = "off";
      input.readOnly = field.readOnly;
      if (field.key === "p_Name") {
        input.maxLength = 248;
        input.required = true;
      }
      label.htmlFor = input.id;
      title.append(label);
      key.append(element("code", "", field.key));
      value.append(input);
      row.append(title, key, value);
      body.append(row);
    }
  }
  // Схема задаёт порядок записи параметров в .PrjPcb. В форме показываем дату
  // в группе «Проект», сразу после версии и до раздела «Ответственные».
  const projectVersionRow = $("field-p_Version")?.closest("tr");
  const developmentDateRow = $("field-s_DateDeveloped")?.closest("tr");
  if (projectVersionRow && developmentDateRow) projectVersionRow.after(developmentDateRow);

  document.querySelector(".project-parameters").hidden = false;
  renderSummary();
}

function updateProjectDefaults() {
  for (const field of projectFieldGroups.flatMap((group) => group.fields)) {
    if (field.readOnly || editedProjectFields.has(field.key)) continue;
    const input = $(field.key === "p_Name" ? "project-name" : `field-${field.key}`);
    input.value = projectFieldDefault(field);
  }
}

function addLine(target, name, detail, remove) {
  const line = element("div", "selection-line");
  const body = element("div");
  body.append(element("strong", "", name));
  if (detail) body.append(element("code", "", detail));
  line.append(body);
  if (remove) {
    const control = button("×", "icon-button", remove);
    control.setAttribute("aria-label", `Убрать «${name}» из проекта`);
    line.append(control);
  }
  target.append(line);
}

const catalogFilter = $("catalog-filter");
$("refresh-catalogs").addEventListener("click", refreshCatalogs);
document.addEventListener("pointerdown", (event) => {
  if (!catalogFilter.contains(event.target)) catalogFilter.open = false;
});
catalogFilter.addEventListener("focusout", (event) => {
  if (!catalogFilter.contains(event.relatedTarget)) catalogFilter.open = false;
});
catalogFilter.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || !catalogFilter.open) return;
  event.preventDefault();
  catalogFilter.open = false;
  $("catalog-filter-summary").focus();
});

$("pick-destination").addEventListener("click", async () => {
  try {
    const path = await invoke("pick_destination", { defaultPath: destination || null });
    if (path) {
      destination = path;
      destinationEdited = true;
      setStatus("save");
      renderSummary();
    }
  } catch (error) {
    setStatus("save", String(error), "error");
  }
});

$("build-project").addEventListener("click", async (event) => {
  const name = projectName();
  const selected = selectedModules();
  const validationError = [
    !name && "Укажите имя на вкладке «Параметры проекта».",
    !selectedBoard(selected) && boardRequiredMessage,
    !destination && "Выберите папку сохранения.",
  ].find(Boolean);
  if (validationError) {
    setStatus("save", validationError, "error");
    return;
  }
  const modules = selected.map((repo) => ({ repository: repo.address, tag: repo.version }));
  const formValues = new FormData($("project-form"));
  formValues.delete("p_Name");
  const parameters = Object.fromEntries(formValues);
  const buildButton = event.currentTarget;
  buildButton.disabled = true;
  setStatus("save", "Сборка проекта…");
  try {
    const result = await invoke("build_project", {
      request: { name, destination, modules, parameters }, cacheModules: userSettings.cacheModules,
    });
    setStatus("save", `Проект собран: ${result.projectFile}`, "success");
  } catch (error) {
    setStatus("save", String(error), "error");
  } finally {
    buildButton.disabled = false;
  }
});

$("project-form").addEventListener("input", (event) => {
  editedProjectFields.add(event.target.name);
  setStatus("save");
  if (event.target.id === "project-name") renderSummary();
  else if (activeTab === "project") renderStatus();
});
$("project-form").addEventListener("submit", (event) => {
  event.preventDefault();
  moveStage(1);
});
$("step-back").addEventListener("click", () => moveStage(-1));
$("step-next").addEventListener("click", () => moveStage(1));
$("toggle-parameters").addEventListener("click", (event) => {
  const extra = $("extra-parameters");
  extra.hidden = !extra.hidden;
  event.currentTarget.setAttribute("aria-expanded", String(!extra.hidden));
});
$("module-search").addEventListener("input", filterModules);
showTab(null);
activateTabs(moduleTabs, $("module-tab-pcb"), false);
renderCatalogs();
filterModules();
renderSummary();
