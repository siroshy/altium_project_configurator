// Редактор оформления: пресеты палитр, переопределения цветов
// и расчёт контрастных цветов текста и элементов управления.

"use strict";

const systemTheme = matchMedia("(prefers-color-scheme: dark)");
const themeSelect = $("settings-theme");
const paletteSelect = $("settings-preset");
const paletteVariantSelect = $("settings-palette-variant");
const colorControls = new Map();
let appearanceDraft;

/**
 * Приводит корректный цвет #RRGGBB к нижнему регистру.
 */
function normalizeColor(color) {
  return /^#[0-9a-f]{6}$/i.test(color ?? "") ? color.toLowerCase() : undefined;
}

/**
 * Преобразует сохранённые настройки оформления в черновик с учётом старого
 * акцента.
 */
function appearanceFromSettings(settings) {
  const saved = settings.appearance;
  const preset = Object.hasOwn(themePalettes, saved?.preset) ? saved.preset : defaultPalettePreset;
  const appearance = { preset, dark: {}, light: {} };

  // В старом формате один акцент применялся к обеим темам. Переносим
  // выбранный пользователем цвет, а прежнее заводское значение заменяем пресетом.
  const legacyAccent = normalizeColor(settings.accent);
  for (const variant of ["dark", "light"]) {
    for (const name of Object.keys(themeColorFields)) {
      const color = normalizeColor(saved?.[variant]?.[name]);
      if (color) appearance[variant][name] = color;
    }
    if (!saved && legacyAccent && legacyAccent !== previousDefaultAccent) {
      appearance[variant].accent = legacyAccent;
    }
  }
  return appearance;
}

/**
 * Определяет фактическую тему dark или light по выбранному режиму.
 */
function activeThemeVariant(mode) {
  return mode === "system" ? (systemTheme.matches ? "dark" : "light") : mode;
}

/**
 * Объединяет цвета пресета с переопределениями темы.
 */
function paletteColors(appearance, variant) {
  return { ...themePalettes[appearance.preset][variant], ...appearance[variant] };
}

/**
 * Разбирает цвет #RRGGBB в массив трёх каналов RGB.
 */
function colorChannels(color) {
  return [1, 3, 5].map((index) => Number.parseInt(color.slice(index, index + 2), 16));
}

/**
 * Смешивает два цвета RGB с заданной долей второго цвета.
 */
function mixChannels(first, second, weight) {
  return first.map((channel, index) => Math.round(channel + (second[index] - channel) * weight));
}

/**
 * Вычисляет относительную яркость цветовых каналов по формуле WCAG.
 */
function luminance(channels) {
  const [red, green, blue] = channels.map((channel) => {
    const value = channel / 255;
    return value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4;
  });
  return .2126 * red + .7152 * green + .0722 * blue;
}

/**
 * Вычисляет контраст двух яркостей.
 */
function contrast(first, second) {
  return (Math.max(first, second) + .05) / (Math.min(first, second) + .05);
}

/**
 * Выбирает чёрный или белый текст для заданного фона.
 */
function contrastingInk(background) {
  return luminance(background) > .179 ? [0, 0, 0] : [255, 255, 255];
}

/**
 * Подбирает ближайший к выбранному цвет, обеспечивающий читаемый контраст с
 * фоном.
 */
function readableColor(color, background) {
  const backgroundLuminance = luminance(background);
  const target = contrastingInk(background);
  // Двигаемся от выбранного оттенка к ближайшему читаемому варианту.
  // Чёрный или белый в конце всегда дают контраст не ниже 4.5:1.
  for (let step = 0; step < 100; step += 1) {
    const candidate = mixChannels(color, target, step / 100);
    if (contrast(luminance(candidate), backgroundLuminance) >= 4.5) return candidate;
  }
  return target;
}

/**
 * Применяет палитру темы к CSS-переменным документа.
 */
function applyThemePalette(variant, colors) {
  const root = document.documentElement;
  const background = colorChannels(colors.background);
  const surface = colorChannels(colors.surface);
  const text = colorChannels(colors.text);
  const accent = colorChannels(colors.accent);
  const error = colorChannels("#d45a70");
  const raised = mixChannels(surface, readableColor(text, surface), .07);
  const accentInk = contrastingInk(accent);
  const setColor = (name, channels) => root.style.setProperty(`--${name}`, `rgb(${channels.join(", ")})`);

  root.dataset.theme = variant;
  setColor("background", background);
  setColor("surface", surface);
  setColor("raised", raised);
  setColor("accent-fill", accent);
  setColor("accent-ink", accentInk);
  setColor("accent-hover-tint", accentInk.map((channel) => 255 - channel));

  // Текст и состояния считаются отдельно для фона окна, карточек и полей.
  // Пользователь может выбрать светлую карточку на тёмном фоне и наоборот.
  for (const [layer, layerBackground] of [["page", background], ["surface", surface], ["raised", raised]]) {
    const readableText = readableColor(text, layerBackground);
    setColor(`${layer}-text`, readableText);
    setColor(`${layer}-quiet`, readableColor(mixChannels(readableText, layerBackground, .3), layerBackground));
    setColor(`${layer}-accent`, readableColor(accent, layerBackground));
    if (layer !== "raised") setColor(`${layer}-error`, readableColor(error, layerBackground));
  }
}

/**
 * Применяет сохранённую тему и цвета без открытия редактора.
 */
function applySavedAppearance(settings) {
  const variant = activeThemeVariant(settings.theme);
  applyThemePalette(variant, paletteColors(appearanceFromSettings(settings), variant));
}

/**
 * Показывает в редакторе цвета выбранного варианта темы.
 */
function previewAppearance() {
  const variant = paletteVariantSelect.value;
  const colors = paletteColors(appearanceDraft, variant);
  for (const [name, { input, output }] of colorControls) {
    input.value = colors[name];
    output.value = colors[name].toUpperCase();
  }
  applyThemePalette(variant, colors);
}

/**
 * Синхронизирует предпросмотр темы с выбором системной или явной схемы.
 */
function selectPreviewVariant() {
  $("settings-palette-variant-field").hidden = themeSelect.value !== "system";
  paletteVariantSelect.value = activeThemeVariant(themeSelect.value);
  previewAppearance();
}

/**
 * Открывает редактор оформления с сохранёнными настройками.
 */
function openAppearanceEditor(settings) {
  appearanceDraft = appearanceFromSettings(settings);
  themeSelect.value = settings.theme;
  paletteSelect.value = appearanceDraft.preset;
  selectPreviewVariant();
}

/**
 * Собирает поля оформления для сохранения настроек.
 */
function appearanceForSave() {
  return { theme: themeSelect.value, appearance: appearanceDraft };
}

for (const [preset, { label }] of Object.entries(themePalettes)) {
  paletteSelect.add(new Option(label, preset));
}

for (const [name, title] of Object.entries(themeColorFields)) {
  const label = element("label", "settings-color", title);
  const row = element("span", "settings-color-row");
  const input = element("input");
  input.type = "color";
  input.id = `settings-color-${name}`;
  label.htmlFor = input.id;
  const output = element("output");
  output.setAttribute("for", input.id);
  row.append(input, output);
  label.append(row);
  $("settings-colors").append(label);
  colorControls.set(name, { input, output });

  input.addEventListener("input", () => {
    const variant = paletteVariantSelect.value;
    const overrides = appearanceDraft[variant];
    if (input.value === themePalettes[appearanceDraft.preset][variant][name]) delete overrides[name];
    else overrides[name] = input.value;
    previewAppearance();
  });
}

themeSelect.addEventListener("change", selectPreviewVariant);
paletteVariantSelect.addEventListener("change", previewAppearance);
paletteSelect.addEventListener("change", () => {
  appearanceDraft = { preset: paletteSelect.value, dark: {}, light: {} };
  previewAppearance();
});
$("reset-palette").addEventListener("click", () => {
  appearanceDraft[paletteVariantSelect.value] = {};
  previewAppearance();
});
