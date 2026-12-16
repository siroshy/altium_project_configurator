// Встроенные палитры тёмной и светлой тем и подписи цветов.

"use strict";

const defaultPalettePreset = "slate";
const previousDefaultAccent = "#0172ad";

// Каждый пресет содержит две палитры, чтобы системный режим сохранял стиль
// при переключении светлого и тёмного оформления.
const themePalettes = {
  slate: {
    label: "Сланец",
    dark: { background: "#17191e", surface: "#22252c", text: "#e5e9f2", accent: "#729bff" },
    light: { background: "#f5f7fb", surface: "#ffffff", text: "#242d3e", accent: "#2458d2" },
  },
  pine: {
    label: "Хвоя",
    dark: { background: "#151c19", surface: "#1e2a24", text: "#e1ece6", accent: "#71c6a4" },
    light: { background: "#f0f6f2", surface: "#ffffff", text: "#20342b", accent: "#1d765b" },
  },
  iris: {
    label: "Ирис",
    dark: { background: "#1a1721", surface: "#252132", text: "#ede6f5", accent: "#b6a0fa" },
    light: { background: "#f6f2fc", surface: "#ffffff", text: "#2e2440", accent: "#6f45bb" },
  },
  sand: {
    label: "Песок",
    dark: { background: "#211c17", surface: "#2d251e", text: "#f4e8d9", accent: "#e9af71" },
    light: { background: "#faf5ec", surface: "#fffdf8", text: "#382b20", accent: "#915222" },
  },
};

const themeColorFields = {
  background: "Фон окна",
  surface: "Панели и карточки",
  text: "Текст",
  accent: "Акцент",
};
