"use strict";

function renderOpenedProject(project) {
  $("opened-project-name").textContent = project.fileName;
  $("opened-project-path").textContent = project.projectFile;
  $("opened-project-notes").textContent = project.notes.join(" ");
  $("opened-project-notes").hidden = !project.notes.length;
  $("opened-project-lock-notice").textContent = project.lockError ?? "";
  $("opened-project-lock-notice").hidden = !project.lockError;

  const primary = document.createDocumentFragment();
  const extra = document.createDocumentFragment();
  for (const parameter of project.parameters) {
    const list = parameter.primary ? primary : extra;
    list.append(element("dt", "", parameter.label), element("dd", "", parameter.value));
  }
  $("opened-project-extra").hidden = !extra.childElementCount;
  $("opened-project-parameters").replaceChildren(primary);
  $("opened-project-extra-parameters").replaceChildren(extra);

  const files = document.createDocumentFragment();
  for (const file of project.files) {
    const module = project.modules[file.moduleIndex];
    const item = element("li", module ? "opened-project-module" : "");
    const row = element("div", "opened-project-file-row");
    row.append(element("span", "opened-project-file-name", file.path));
    item.append(row);
    if (module) {
      row.append(element("span", "opened-project-badge", "APClock"), element("code", "", module.tag));
      item.append(element("p", "hint", module.name));
    }
    if (file.status) item.append(element("p", "hint", file.status));
    files.append(item);
  }
  $("opened-project-files").replaceChildren(files);
}
