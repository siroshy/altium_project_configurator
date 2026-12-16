// Черновик имён выходных файлов проекта на вкладке сохранения.

"use strict";

// Имена живут в черновике, отдельно от метаданных модулей. Ключ — конкретная
// выбранная версия, чтобы правка не переносилась на файл из другого тега.
let projectOutputNames = new WeakMap();
const outputNameEditors = new WeakMap();
let completedProjectOutput = null;

/**
 * Формирует описание модуля для запроса сборки с пользовательским именем
 * файла.
 */
function moduleBuildRequest(repo) {
  const outputStem = projectOutputNames.get(repo.version)?.trim();
  return {
    repository: repo.address,
    tag: repo.version,
    ...(outputStem && { outputStem }),
  };
}

/**
 * Запоминает успешную сборку, чтобы заблокировать имена до следующего проекта.
 */
function markProjectOutputCompleted(name, destination) {
  completedProjectOutput = { name, destination };
}

/**
 * Отрисовывает редакторы имён выходных файлов и сохраняет ввод при
 * перерисовке.
 */
function renderProjectOutputFiles(selected, name, destination) {
  // После сборки сохраняем на экране фактические имена. Следующий проект с новым
  // именем или папкой начинает с исходных имён файлов каталога.
  if (completedProjectOutput &&
      (completedProjectOutput.name !== name || completedProjectOutput.destination !== destination)) {
    completedProjectOutput = null;
    projectOutputNames = new WeakMap();
  }
  const locked = Boolean(completedProjectOutput) || $("build-project").disabled;
  const summary = $("save-summary");
  const activeInput = document.activeElement;
  const activeVersion = outputNameEditors.get(activeInput);
  const selectionStart = activeInput?.selectionStart;
  const selectionEnd = activeInput?.selectionEnd;
  const rows = document.createDocumentFragment();
  let editorToRestore = null;

  for (const repo of selected) {
    const original = repo.preview.metadata.document.split("/").at(-1);
    const extensionStart = original.lastIndexOf(".");
    const originalStem = original.slice(0, extensionStart);
    const extension = original.slice(extensionStart);
    const version = repo.version;
    const editedStem = projectOutputNames.get(version);
    const row = element("div", "selection-line save-file");
    const label = element("label", "save-file-name");
    const input = element("input");
    input.type = "text";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.value = locked ? editedStem?.trim() || originalStem : editedStem ?? originalStem;
    input.placeholder = originalStem;
    input.disabled = locked;
    input.setAttribute("aria-label", `Имя файла «${original}» в проекте`);
    input.addEventListener("input", () => {
      projectOutputNames.set(version, input.value);
      setStatus("save");
    });
    outputNameEditors.set(input, version);
    label.append(input, element("span", "save-file-extension", extension));
    row.append(label, element("code", "save-file-tag", version.name));
    rows.append(row);
    if (activeVersion === version && !locked) editorToRestore = input;
  }
  addLine(rows, name ? `${name}.PrjPcb` : "Файл проекта", "");
  summary.replaceChildren(rows);

  // При фоновой загрузке модулей восстанавливаем редактор после подстановки
  // всех строк. Так браузер не ограничит прокрутку высотой неполного списка.
  if (editorToRestore) {
    editorToRestore.focus({ preventScroll: true });
    editorToRestore.setSelectionRange(selectionStart, selectionEnd);
  }
}
