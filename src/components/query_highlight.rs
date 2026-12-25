//! Coloring tree-sitter queries in a panel's text area (`syntax: "query"`):
//! comments, strings, `@captures`, `field:` names, `#predicates?` and node
//! kinds, each in a theme role's color. A small hand-written scanner, as the
//! query language has no grammar of its own here; it colors a line at a
//! time, which is all the language needs (only strings could span lines,
//! and queries don't use that).

use std::ops::Range;

use iced::advanced::text::highlighter::{self, Highlighter};

use crate::plugins::ui_types::Role;

/// What a piece of a query is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Comment,
    String,
    Capture,
    Field,
    Predicate,
    Kind,
    Bracket,
}

impl Token {
    /// The role it's colored in, as panels color their text.
    pub fn role(self) -> Role {
        match self {
            Token::Comment => Role::Muted,
            Token::String => Role::Warning,
            Token::Capture => Role::Accent,
            Token::Field => Role::Link,
            Token::Predicate => Role::Error,
            Token::Kind => Role::Heading,
            Token::Bracket => Role::Muted,
        }
    }
}

/// The pieces of one line of a query, by byte range.
pub fn tokens(line: &str) -> Vec<(Range<usize>, Token)> {
    let bytes = line.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    let word = |from: usize| {
        let mut end = from;
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'_' | b'.' | b'-' | b'?' | b'!')) {
            end += 1;
        }
        end
    };
    while i < bytes.len() {
        match bytes[i] {
            b';' => {
                found.push((i..bytes.len(), Token::Comment));
                break;
            }
            b'"' => {
                let mut end = i + 1;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                let end = (end + 1).min(bytes.len());
                found.push((i..end, Token::String));
                i = end;
            }
            b'@' => {
                let end = word(i + 1);
                found.push((i..end, Token::Capture));
                i = end.max(i + 1);
            }
            b'#' => {
                let end = word(i + 1);
                found.push((i..end, Token::Predicate));
                i = end.max(i + 1);
            }
            b'(' | b')' | b'[' | b']' => {
                found.push((i..i + 1, Token::Bracket));
                i += 1;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let end = word(i);
                // A word then `:` is a field; otherwise a node kind.
                if bytes.get(end) == Some(&b':') {
                    found.push((i..end + 1, Token::Field));
                    i = end + 1;
                } else {
                    found.push((i..end, Token::Kind));
                    i = end;
                }
            }
            _ => i += 1,
        }
    }
    found
}

/// iced's highlighter for text areas showing queries.
pub struct QueryHighlighter {
    line: usize,
}

impl Highlighter for QueryHighlighter {
    type Settings = ();
    type Highlight = Token;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Token)>;

    fn new(_settings: &Self::Settings) -> Self {
        Self { line: 0 }
    }

    fn update(&mut self, _new_settings: &Self::Settings) {}

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        self.line += 1;
        tokens(line).into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

/// How a token is drawn.
pub fn format(token: &Token, _theme: &iced::Theme) -> highlighter::Format<iced::Font> {
    highlighter::Format {
        color: Some(super::panel::role_color(token.role())),
        font: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_lines_are_split_into_their_pieces() {
        let line = r#"(call_expression function: (identifier) @fn (#eq? @fn "unwrap")) ; a comment"#;
        let kinds: Vec<(&str, Token)> = tokens(line).into_iter().map(|(r, t)| (&line[r], t)).filter(|(_, t)| *t != Token::Bracket).collect();
        assert_eq!(
            kinds,
            [
                ("call_expression", Token::Kind),
                ("function:", Token::Field),
                ("identifier", Token::Kind),
                ("@fn", Token::Capture),
                ("#eq?", Token::Predicate),
                ("@fn", Token::Capture),
                ("\"unwrap\"", Token::String),
                ("; a comment", Token::Comment),
            ]
        );
    }
}
