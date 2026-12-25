//! Languages that come with Arrow, so they highlight without any setup.
//!
//! Each is a grammar and its queries, embedded from `assets/syntax/` (laid
//! out like the config directory). They're fallbacks: a language the config
//! plugin adds with the same name replaces one, and a grammar or query file
//! of the same name in the config directory is used instead of the bundled
//! one.

use super::LanguageConfig;

struct Bundled {
    name: &'static str,
    extensions: &'static [&'static str],
    grammar: &'static [u8],
    /// Query files by name ("highlights").
    queries: &'static [(&'static str, &'static str)],
}

/// tree-sitter-rust v0.24.2 (MIT, `assets/syntax/LICENSE-tree-sitter-rust`):
/// its release's wasm and its `queries/highlights.scm`.
const LANGUAGES: &[Bundled] = &[Bundled {
    name: "rust",
    extensions: &["rs"],
    grammar: include_bytes!("../../assets/syntax/grammars/rust.wasm"),
    queries: &[(
        "highlights",
        include_str!("../../assets/syntax/queries/rust/highlights.scm"),
    )],
}];

/// The bundled languages, as if the config plugin had added them.
pub(super) fn languages() -> impl Iterator<Item = LanguageConfig> {
    LANGUAGES.iter().map(|language| LanguageConfig {
        name: language.name.to_string(),
        extensions: language.extensions.iter().map(|e| e.to_string()).collect(),
        grammar: None,
        highlights: None,
    })
}

/// A bundled grammar, by its file stem in `grammars/`.
pub(super) fn grammar(name: &str) -> Option<&'static [u8]> {
    LANGUAGES.iter().find(|l| l.name == name).map(|l| l.grammar)
}

/// A bundled query file (`queries/<language>/<name>.scm`).
pub(super) fn query(language: &str, name: &str) -> Option<&'static str> {
    let language = LANGUAGES.iter().find(|l| l.name == language)?;
    language.queries.iter().find(|(n, _)| *n == name).map(|(_, text)| *text)
}
