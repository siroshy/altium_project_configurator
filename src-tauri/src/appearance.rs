//! Настройки оформления интерфейса.
//!
//! Пользователь выбирает один из готовых пресетов и может переопределить
//! отдельные цвета для тёмной и светлой темы. Пустые переопределения
//! наследуют значения пресета.

use serde::{Deserialize, Serialize};

/// Встроенный набор цветов интерфейса.
#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum PalettePreset {
    /// Нейтральная сине-серая палитра.
    #[default]
    Slate,
    /// Зелёная палитра «Хвоя».
    Pine,
    /// Фиолетовая палитра «Ирис».
    Iris,
    /// Тёплая палитра «Песок».
    Sand,
}

/// Сохранённые настройки внешнего вида.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct AppearanceSettings {
    /// Выбранный пресет, от которого наследуются незаданные цвета.
    preset: PalettePreset,
    /// Переопределения цветов для тёмной темы.
    dark: PaletteColors,
    /// Переопределения цветов для светлой темы.
    light: PaletteColors,
}

/// Переопределения цветов одной темы.
///
/// `None` означает, что цвет берётся из пресета. В JSON такие поля
/// пропускаются, чтобы файл настроек оставался компактным.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct PaletteColors {
    /// Цвет фона окна.
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<String>,
    /// Цвет панелей и карточек.
    #[serde(skip_serializing_if = "Option::is_none")]
    surface: Option<String>,
    /// Основной цвет текста.
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// Акцентный цвет элементов управления.
    #[serde(skip_serializing_if = "Option::is_none")]
    accent: Option<String>,
}

impl AppearanceSettings {
    /// Проверяет все заданные цвета обеих тем.
    ///
    /// Проверяются и цвета палитры, которая сейчас не отображается, чтобы
    /// переключение темы не привело к ошибке отрисовки.
    pub fn validate(&self) -> Result<(), String> {
        // Пустые цвета наследуются из пресета. Проверяем только переопределённые
        // значения, в том числе в палитре, которую окно сейчас не показывает.
        for (theme, colors) in [("Тёмная", &self.dark), ("Светлая", &self.light)] {
            for (label, color) in [
                ("Фон окна", &colors.background),
                ("Панели и карточки", &colors.surface),
                ("Текст", &colors.text),
                ("Акцент", &colors.accent),
            ] {
                if color
                    .as_deref()
                    .is_some_and(|color| !is_hex_color_code(color))
                {
                    return Err(format!(
                        "{theme} палитра, «{label}». Укажите цвет в формате #RRGGBB."
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Проверяет, что строка является цветом в формате `#RRGGBB`.
///
/// Поддерживается только шестизначная запись: короткие формы и имена
/// цветов CSS в настройках не сохраняются.
pub fn is_hex_color_code(color: &str) -> bool {
    let Some(hex) = color.strip_prefix('#') else {
        return false;
    };
    hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}
