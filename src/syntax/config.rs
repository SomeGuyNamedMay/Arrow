//! Which grammar to use for which files, and the colors to draw captures in,
//! as the config plugin sets them (WIT `config.add-language` and
//! `config.set-syntax-color`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use iced::Color;

/// Colors for common capture names, used unless the config says otherwise:
/// Rosé Pine, as the default theme colors them.
pub(super) const DEFAULT_THEME: &[(&str, Color)] = &[
    ("attribute", Color::from_rgb8(196, 167, 231)), // iris
    ("comment", Color::from_rgb8(110, 106, 134)), // muted
    ("constant", Color::from_rgb8(246, 193, 119)), // gold
    ("constant.builtin", Color::from_rgb8(235, 188, 186)), // rose
    ("constructor", Color::from_rgb8(156, 207, 216)), // foam
    ("escape", Color::from_rgb8(49, 116, 143)), // pine
    ("function", Color::from_rgb8(235, 188, 186)), // rose
    ("function.macro", Color::from_rgb8(196, 167, 231)), // iris
    ("keyword", Color::from_rgb8(49, 116, 143)), // pine
    ("label", Color::from_rgb8(156, 207, 216)), // foam
    ("number", Color::from_rgb8(246, 193, 119)), // gold
    ("operator", Color::from_rgb8(144, 140, 170)), // subtle
    ("property", Color::from_rgb8(156, 207, 216)), // foam
    ("punctuation", Color::from_rgb8(144, 140, 170)), // subtle
    ("string", Color::from_rgb8(246, 193, 119)), // gold
    ("type", Color::from_rgb8(156, 207, 216)), // foam
    ("type.builtin", Color::from_rgb8(156, 207, 216)), // foam
    ("variable.builtin", Color::from_rgb8(235, 111, 146)), // love
    ("variable.parameter", Color::from_rgb8(196, 167, 231)), // iris
];

/// A language the config plugin added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageConfig {
    pub name: String,
    pub extensions: Vec<String>,
    /// File stem in `grammars/`. Defaults to the name.
    pub grammar: Option<String>,
    /// Path of the highlights query, relative to the config directory.
    pub highlights: Option<PathBuf>,
}

/// The languages the user configured, and the colors to draw them with.
pub struct Languages {
    /// Where grammars and queries are found.
    pub(super) dir: PathBuf,
    languages: Vec<LanguageConfig>,
    theme: HashMap<String, Color>,
}

impl Languages {
    /// These languages, with grammars and queries found in `dir`, and these
    /// capture colors on top of the defaults.
    /// The bundled languages come after these, unless one has the same name.
    pub fn new(dir: PathBuf, mut languages: Vec<LanguageConfig>, colors: &[(String, Color)]) -> Self {
        let bundled: Vec<_> = super::bundled::languages()
            .filter(|b| !languages.iter().any(|l| l.name == b.name))
            .collect();
        languages.extend(bundled);
        let mut theme = default_theme();
        theme.extend(colors.iter().cloned());
        Self { dir, languages, theme }
    }

    /// The language for a buffer, by its name's extension.
    pub(super) fn for_buffer(&self, name: &str) -> Option<&LanguageConfig> {
        let extension = Path::new(name).extension()?.to_str()?;
        self.languages.iter().find(|language| {
            language
                .extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(extension))
        })
    }

    /// The color for a capture name, falling back from "a.b.c" to "a.b" to "a".
    pub(super) fn color(&self, capture: &str) -> Option<Color> {
        let mut name = capture;
        loop {
            if let Some(color) = self.theme.get(name) {
                return Some(*color);
            }
            name = &name[..name.rfind('.')?];
        }
    }
}

pub(super) fn default_theme() -> HashMap<String, Color> {
    DEFAULT_THEME
        .iter()
        .map(|(name, color)| (name.to_string(), *color))
        .collect()
}
