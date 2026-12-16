// Отрисовка обзора открытого проекта: параметры, файлы, модули
// APClock и сведения Git.

"use strict";

/**
 * Отрисовывает обзор открытого проекта: параметры, файлы, модули и замечания.
 */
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
  appendProjectGitParameters(primary, project.git);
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

/**
 * Добавляет в обзор сведения Git: статус выпуска, дату, ветку и коммит.
 */
function appendProjectGitParameters(list, git) {
  const commit = git?.commit;
  const hasReleaseStatus = git && (!commit || commit.tagged !== null);
  const releaseStatus = hasReleaseStatus ? (commit?.tagged ? "Выпущен" : "В разработке") : "—";
  const branch = git?.branch ?? (commit ? "HEAD (без ветки)" : "—");
  const date = element("dd", "", "—");
  const lastCommit = element("dd", "", git ? "Нет коммитов" : "—");

  if (commit) {
    // Время из Git содержит записанное при коммите смещение. Показываем
    // тот же момент в локальном часовом поясе пользователя.
    const timestamp = new Date(commit.committedAt);
    if (Number.isFinite(timestamp.getTime())) {
      const localDate = new Intl.DateTimeFormat("ru-RU", { dateStyle: "short", timeStyle: "short" });
      const time = element("time", "", localDate.format(timestamp));
      time.dateTime = commit.committedAt;
      date.replaceChildren(time);
    }
    lastCommit.replaceChildren(element("code", "", commit.shortHash));
    if (commit.subject) lastCommit.append(" ", commit.subject);
  }

  list.append(
    element("dt", "", "Статус выпуска"), element("dd", "", releaseStatus),
    element("dt", "", "Дата последнего изменения"), date,
    element("dt", "", "Ветка Git"), element("dd", "", branch),
    element("dt", "", "Последний коммит"), lastCommit,
  );
}
