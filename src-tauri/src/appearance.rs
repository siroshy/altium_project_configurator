use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum PalettePreset {
    #[default]
    Slate,
    Pine,
    Iris,
    Sand,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct AppearanceSettings {
    preset: PalettePreset,
    dark: PaletteColors,
    light: PaletteColors,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct PaletteColors {
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    surface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accent: Option<String>,
}

impl AppearanceSettings {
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
                if color.as_deref().is_some_and(|color| !is_hex_color(color)) {
                    return Err(format!(
                        "{theme} палитра, «{label}». Укажите цвет в формате #RRGGBB."
                    ));
                }
            }
        }
        Ok(())
    }
}

pub fn is_hex_color(color: &str) -> bool {
    let Some(hex) = color.strip_prefix('#') else {
        return false;
    };
    hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}
