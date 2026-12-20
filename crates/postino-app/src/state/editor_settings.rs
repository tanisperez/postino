//! The choices of Settings, Editor that are not plain switches (#317), as ted has them: the line
//! height, the cursor shape and the color of the occurrences. Stored in `settings.toml` with the
//! same keys and values as ted's.

use rust_i18n::t;
use serde::Serialize;
use telaio_ui::ColorTheme;

/// The height of a line of the editors, `line_height = "compact" | "normal" | "relaxed"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineHeightChoice {
    Compact,
    #[default]
    Normal,
    Relaxed,
}

impl LineHeightChoice {
    /// Every choice, in the order Settings lists them.
    pub const ALL: [LineHeightChoice; 3] = [
        LineHeightChoice::Compact,
        LineHeightChoice::Normal,
        LineHeightChoice::Relaxed,
    ];

    /// Parses a stored name, case-insensitive.
    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "compact" => Some(LineHeightChoice::Compact),
            "normal" => Some(LineHeightChoice::Normal),
            "relaxed" => Some(LineHeightChoice::Relaxed),
            _ => None,
        }
    }

    /// The label shown in Settings.
    pub fn label(self) -> String {
        match self {
            LineHeightChoice::Compact => t!("settings.font.line_height_compact"),
            LineHeightChoice::Normal => t!("settings.font.line_height_normal"),
            LineHeightChoice::Relaxed => t!("settings.font.line_height_relaxed"),
        }
        .into_owned()
    }
}

/// The shape of the cursor, `cursor_shape = "bar" | "block" | "underline"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorShapeChoice {
    #[default]
    Bar,
    Block,
    Underline,
}

impl CursorShapeChoice {
    /// Every shape, in the order Settings lists them.
    pub const ALL: [CursorShapeChoice; 3] = [
        CursorShapeChoice::Bar,
        CursorShapeChoice::Block,
        CursorShapeChoice::Underline,
    ];

    /// Parses a stored name, case-insensitive.
    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "bar" => Some(CursorShapeChoice::Bar),
            "block" => Some(CursorShapeChoice::Block),
            "underline" => Some(CursorShapeChoice::Underline),
            _ => None,
        }
    }

    /// The label shown in Settings.
    pub fn label(self) -> String {
        match self {
            CursorShapeChoice::Bar => t!("settings.cursor.bar"),
            CursorShapeChoice::Block => t!("settings.cursor.block"),
            CursorShapeChoice::Underline => t!("settings.cursor.underline"),
        }
        .into_owned()
    }
}

/// The color of the occurrences of the selected word: the theme's accent or one of three
/// presets, each with a light and a dark value, or a color of the user's written in the file
/// (`#rrggbb`), the same in both modes.
/// `occurrences_color = "theme" | "amber" | "teal" | "pink" | "#rrggbb"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OccurrencesColor {
    #[default]
    Theme,
    Amber,
    Teal,
    Pink,
    /// `0xRRGGBB`.
    Custom(u32),
}

impl OccurrencesColor {
    /// The presets, in the order Settings lists them.
    pub const PRESETS: [OccurrencesColor; 4] = [
        OccurrencesColor::Theme,
        OccurrencesColor::Amber,
        OccurrencesColor::Teal,
        OccurrencesColor::Pink,
    ];

    /// Parses a preset name, case-insensitive, or a `#rrggbb` color (the `#` is optional).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        match text.to_ascii_lowercase().as_str() {
            "theme" => return Some(OccurrencesColor::Theme),
            "amber" => return Some(OccurrencesColor::Amber),
            "teal" => return Some(OccurrencesColor::Teal),
            "pink" => return Some(OccurrencesColor::Pink),
            _ => {}
        }
        let hex = text.strip_prefix('#').unwrap_or(text);
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(hex, 16)
            .ok()
            .map(OccurrencesColor::Custom)
    }

    /// The name stored in the file: the preset's, or `#rrggbb`.
    pub fn name(self) -> String {
        match self {
            OccurrencesColor::Theme => "theme".to_string(),
            OccurrencesColor::Amber => "amber".to_string(),
            OccurrencesColor::Teal => "teal".to_string(),
            OccurrencesColor::Pink => "pink".to_string(),
            OccurrencesColor::Custom(rgb) => format!("#{rgb:06x}"),
        }
    }

    /// The name of a swatch in its Settings tooltip; a color of the user's shows as `#rrggbb`.
    pub fn label(self) -> String {
        match self {
            OccurrencesColor::Theme => t!("settings.occurrences.theme").into_owned(),
            OccurrencesColor::Amber => t!("settings.occurrences.amber").into_owned(),
            OccurrencesColor::Teal => t!("settings.occurrences.teal").into_owned(),
            OccurrencesColor::Pink => t!("settings.occurrences.pink").into_owned(),
            OccurrencesColor::Custom(_) => self.name(),
        }
    }

    /// The light and dark values, as `0xRRGGBB`, with `theme` the color theme.
    pub fn rgb(self, theme: ColorTheme) -> (u32, u32) {
        let accent = |dark| {
            let tokens = theme.tokens(dark);
            u32::from_str_radix(tokens.accent_text.trim_start_matches('#'), 16).unwrap_or(0x808080)
        };
        match self {
            OccurrencesColor::Theme => (accent(false), accent(true)),
            OccurrencesColor::Amber => (0xb45309, 0xf59e0b),
            OccurrencesColor::Teal => (0x0f766e, 0x2dd4bf),
            OccurrencesColor::Pink => (0xbe185d, 0xf472b6),
            OccurrencesColor::Custom(rgb) => (rgb, rgb),
        }
    }
}

impl Serialize for OccurrencesColor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn names_read_back() {
        for choice in LineHeightChoice::ALL {
            let name = serde_json::to_value(choice).expect("name");
            assert_eq!(
                LineHeightChoice::parse(name.as_str().expect("str")),
                Some(choice)
            );
        }
        for shape in CursorShapeChoice::ALL {
            let name = serde_json::to_value(shape).expect("name");
            assert_eq!(
                CursorShapeChoice::parse(name.as_str().expect("str")),
                Some(shape)
            );
        }
        for color in OccurrencesColor::PRESETS {
            assert_eq!(OccurrencesColor::parse(&color.name()), Some(color));
        }
    }

    #[test]
    fn occurrences_color_takes_a_hex_color_and_refuses_the_rest() {
        assert_eq!(
            OccurrencesColor::parse("#12AB9f"),
            Some(OccurrencesColor::Custom(0x12ab9f))
        );
        assert_eq!(
            OccurrencesColor::parse("12ab9f"),
            Some(OccurrencesColor::Custom(0x12ab9f))
        );
        assert_eq!(OccurrencesColor::parse("#12ab9"), None);
        assert_eq!(OccurrencesColor::parse("violet"), None);
        assert_eq!(OccurrencesColor::Custom(0x0a0b0c).name(), "#0a0b0c");
    }
}
