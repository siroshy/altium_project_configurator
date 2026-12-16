// Таблица параметров проекта, подсказки к полям и подстановка
// значений по умолчанию.

"use strict";

const editedProjectFields = new Set();
let hoveredParameterRow = null;
let focusedParameterRow = null;

/**
 * Возвращает подсказку активной строки параметра для строки состояния.
 */
function projectParameterHelp() {
  // Пока пользователь редактирует поле, сохраняем его пояснение при движении мыши.
  for (const row of [focusedParameterRow, hoveredParameterRow]) {
    if (row?.dataset.help && !row.closest("[hidden]")) return row.dataset.help;
  }
  return "";
}

/**
 * Строит таблицу параметров проекта из схемы и назначает обработчики
 * подсказок.
 */
function renderProjectFields(groups) {
  for (const group of groups) {
    const body = $(group.primary ? "primary-parameters" : "extra-parameters");
    const heading = element("tr", "parameter-group");
    const name = element("th", "", group.label);
    name.colSpan = 2;
    heading.append(name);
    body.append(heading);
    for (const field of group.fields) {
      const row = element("tr", "parameter-row");
      row.dataset.help = field.help ?? "";
      const title = element("th");
      title.scope = "row";
      const label = element("label", "", field.label);
      const key = element("code", "parameter-key", field.key);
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

      // Наведение учитываем для всей строки. Фокус на поле также показывает пояснение
      // при переходе клавишей Tab и на устройствах с сенсорным вводом.
      row.addEventListener("pointerenter", (event) => {
        if (event.pointerType === "touch") return;
        hoveredParameterRow = row;
        renderStatus();
      });
      row.addEventListener("pointerleave", () => {
        if (hoveredParameterRow !== row) return;
        hoveredParameterRow = null;
        renderStatus();
      });
      input.addEventListener("focus", () => {
        focusedParameterRow = row;
        renderStatus();
      });
      input.addEventListener("blur", () => {
        focusedParameterRow = null;
        renderStatus();
      });

      label.htmlFor = input.id;
      title.append(label, key);
      value.append(input);
      row.append(title, value);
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

/**
 * Подставляет значения по умолчанию в неотредактированные поля проекта.
 */
function updateProjectDefaults() {
  for (const field of projectFieldGroups.flatMap((group) => group.fields)) {
    if (field.readOnly || editedProjectFields.has(field.key)) continue;
    const input = $(field.key === "p_Name" ? "project-name" : `field-${field.key}`);
    input.value = projectFieldDefault(field);
  }
}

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
$("toggle-parameters").addEventListener("click", (event) => {
  const extra = $("extra-parameters");
  const expanded = extra.hidden;
  extra.hidden = !expanded;

  const toggle = event.currentTarget;
  toggle.setAttribute("aria-expanded", String(expanded));
  toggle.textContent = expanded ? "Скрыть дополнительные параметры" : "Показать дополнительные параметры";
  // Кнопка стоит после таблицы. После раскрытия с клавиатуры Tab должен вести
  // по появившимся полям, поэтому начинаем с первого из них.
  if (expanded && event.detail === 0) extra.querySelector("input")?.focus();
  renderStatus();
});
