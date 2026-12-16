// Обработка ввода окна: подавление подсветки :hover после смены
// активности, клавиатурная навигация и отключение масштаба WebView.

"use strict";

const zoomKeys = new Set(["+", "=", "-", "0"]);
const zoomKeyCodes = new Set(["Equal", "Minus", "Digit0", "NumpadAdd", "NumpadSubtract", "Numpad0"]);
const navigationControlSelector = '.settings-trigger, [role="tab"]';
const inputStateRoot = document.documentElement;
let hoveredNavigationControl = null;

/**
 * Снимает программную подсветку наведения с элемента навигации.
 */
function clearNavigationHover() {
  hoveredNavigationControl?.removeAttribute("data-pointer-hover");
  hoveredNavigationControl = null;
}

/**
 * Отмечает окно неактивным и сбрасывает подсветку наведения.
 */
function setWindowInactive(inactive) {
  inputStateRoot.toggleAttribute("data-window-inactive", inactive);
  if (inactive) clearNavigationHover();
}

// WebView может сохранить :hover под модальным или нативным окном. После потери
// активности и смены модального окна ждём движения указателя, чтобы заново подсветить вкладку.
window.addEventListener("pointermove", (event) => {
  if (event.pointerType === "touch" || inputStateRoot.hasAttribute("data-window-inactive")) return;
  const control = event.target.closest(navigationControlSelector);
  if (control === hoveredNavigationControl) return;
  clearNavigationHover();
  if (!control?.matches(":enabled")) return;
  hoveredNavigationControl = control;
  control.setAttribute("data-pointer-hover", "");
}, { capture: true });
window.addEventListener("pointerout", (event) => {
  if (hoveredNavigationControl && !hoveredNavigationControl.contains(event.relatedTarget)) {
    clearNavigationHover();
  }
}, { capture: true });
window.addEventListener("pointercancel", clearNavigationHover, { capture: true });

window.addEventListener("blur", () => setWindowInactive(true));
window.addEventListener("focus", () => setWindowInactive(document.hidden));
document.addEventListener("visibilitychange", () => setWindowInactive(document.hidden || !document.hasFocus()));
setWindowInactive(document.hidden || !document.hasFocus());

// Сохраняем фокус для диалога и клавиатурной навигации. После нажатия указателем
// рамка не нужна, даже если WebView помечает программно сфокусированную вкладку как :focus-visible.
window.addEventListener("pointerdown", (event) => {
  inputStateRoot.setAttribute("data-pointer-input", "");
  if (event.pointerType === "touch") clearNavigationHover();
}, { capture: true });
window.addEventListener("keydown", (event) => {
  if (event.altKey || event.ctrlKey || event.metaKey || event.key === "Shift") return;
  inputStateRoot.removeAttribute("data-pointer-input");
  clearNavigationHover();
}, { capture: true });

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
