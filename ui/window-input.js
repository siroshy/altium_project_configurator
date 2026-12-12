"use strict";

const zoomKeys = new Set(["+", "=", "-", "0"]);
const zoomKeyCodes = new Set(["Equal", "Minus", "Digit0", "NumpadAdd", "NumpadSubtract", "Numpad0"]);

// Конфигурация Tauri отключает встроенный масштаб WebView. Дополнительно
// перехватываем сочетания клавиш и колёсико внутри страницы, сохраняя обычную прокрутку.
window.addEventListener("keydown", (event) => {
  const zoomModifier = (event.ctrlKey || event.metaKey) && !event.altKey;
  if (zoomModifier && (zoomKeys.has(event.key) || zoomKeyCodes.has(event.code))) {
    event.preventDefault();
  }
}, { capture: true });

window.addEventListener("wheel", (event) => {
  if (event.ctrlKey || event.metaKey) event.preventDefault();
}, { capture: true, passive: false });
