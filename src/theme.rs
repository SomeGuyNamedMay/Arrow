//! Every color Arrow draws with, by name, so themes can set them.
//!
//! Each color is a slot with a name like `editor.background` or
//! `terminal.ansi-1`. Themes come from plugins (WIT `themes` interface, kept
//! in [`crate::plugins::Themes`]); the one in use is resolved into a
//! [`Palette`] and [`replace`]s this one. The views read the palette each
//! time they draw, so a change shows on the next frame.
//!
//! The defaults here are Rosé Pine (<https://rosepinetheme.com>), the dark
//! main variant and the default theme.
//! They're what the window shows while plugins load, and what a theme gets
//! for any slot it leaves out.
//!
//! The palette is one per process, kept here rather than handed through every
//! view: everything drawn in the window uses the same colors, and the views
//! are called from many places.

use std::sync::RwLock;

use iced::Color;

/// Declares the palette: each field, its slot name and its default color.
macro_rules! palette {
    ($($field:ident: $slot:literal = ($r:literal, $g:literal, $b:literal),)*) => {
        /// The colors, read with [`palette`].
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Palette {
            $(pub $field: Color,)*
        }

        impl Palette {
            pub const DEFAULT: Self = Self {
                $($field: Color::from_rgb8($r, $g, $b),)*
            };

            /// Set the slot with this name. Unknown names are an error, so a
            /// typo in the config shows up.
            pub fn set(&mut self, slot: &str, color: Color) -> Result<(), String> {
                match slot {
                    $($slot => self.$field = color,)*
                    _ => return Err(format!("no color slot `{slot}`; see `themes.color-slots`")),
                }
                Ok(())
            }
        }

        /// Every slot's name, in the order declared.
        pub const SLOTS: &[&str] = &[$($slot,)*];
    };
}

palette! {
    // The text being edited.
    editor_background: "editor.background" = (25, 23, 36),
    editor_text: "editor.text" = (224, 222, 244),
    editor_gutter: "editor.gutter" = (110, 106, 134),
    editor_dot: "editor.dot" = (235, 188, 186),
    editor_dot_text: "editor.dot-text" = (25, 23, 36),
    editor_insert_dot: "editor.insert-dot" = (156, 207, 216),
    editor_code_background: "editor.code-background" = (38, 35, 58),
    // Nested ranges (`decorations.set-nesting`), at low strength.
    editor_nesting: "editor.nesting" = (196, 167, 231),
    // Menus, like the command menu.
    menu_background: "menu.background" = (31, 29, 46),
    menu_text: "menu.text" = (224, 222, 244),
    menu_dim: "menu.dim" = (110, 106, 134),
    menu_prompt: "menu.prompt" = (156, 207, 216),
    menu_match: "menu.match" = (235, 111, 146),
    menu_selected_row: "menu.selected-row" = (64, 61, 82),
    menu_cursor: "menu.cursor" = (235, 188, 186),
    // Tree menus, like the file manager.
    tree_background: "tree.background" = (31, 29, 46),
    tree_text: "tree.text" = (224, 222, 244),
    tree_dim: "tree.dim" = (110, 106, 134),
    tree_branch: "tree.branch" = (156, 207, 216),
    tree_header: "tree.header" = (49, 116, 143),
    tree_selected_row: "tree.selected-row" = (64, 61, 82),
    tree_parent_row: "tree.parent-row" = (33, 32, 46),
    // Plugins' panels, and the roles their text uses.
    panel_background: "panel.background" = (31, 29, 46),
    panel_header: "panel.header" = (38, 35, 58),
    panel_header_focused: "panel.header-focused" = (64, 61, 82),
    panel_text: "panel.text" = (224, 222, 244),
    panel_muted: "panel.muted" = (144, 140, 170),
    panel_accent: "panel.accent" = (156, 207, 216),
    panel_heading: "panel.heading" = (196, 167, 231),
    panel_code: "panel.code" = (49, 116, 143),
    panel_code_background: "panel.code-background" = (38, 35, 58),
    panel_link: "panel.link" = (156, 207, 216),
    panel_error: "panel.error" = (235, 111, 146),
    panel_warning: "panel.warning" = (246, 193, 119),
    panel_success: "panel.success" = (49, 116, 143),
    // The line between the editor and a panel.
    divider: "divider" = (64, 61, 82),
    // The status bar.
    status_background: "status.background" = (31, 29, 46),
    status_near_edge: "status.near-edge" = (82, 79, 103),
    status_further_in: "status.further-in" = (64, 61, 82),
    status_text: "status.text" = (224, 222, 244),
    status_message: "status.message" = (144, 140, 170),
    status_badge_text: "status.badge-text" = (25, 23, 36),
    status_normal: "status.normal" = (235, 188, 186),
    status_insert: "status.insert" = (156, 207, 216),
    // The terminal, and the 16 colors programs in it use.
    terminal_background: "terminal.background" = (31, 29, 46),
    terminal_foreground: "terminal.foreground" = (224, 222, 244),
    terminal_header: "terminal.header" = (38, 35, 58),
    terminal_header_text: "terminal.header-text" = (144, 140, 170),
    terminal_ansi_0: "terminal.ansi-0" = (38, 35, 58),
    terminal_ansi_1: "terminal.ansi-1" = (235, 111, 146),
    terminal_ansi_2: "terminal.ansi-2" = (49, 116, 143),
    terminal_ansi_3: "terminal.ansi-3" = (246, 193, 119),
    terminal_ansi_4: "terminal.ansi-4" = (156, 207, 216),
    terminal_ansi_5: "terminal.ansi-5" = (196, 167, 231),
    terminal_ansi_6: "terminal.ansi-6" = (235, 188, 186),
    terminal_ansi_7: "terminal.ansi-7" = (224, 222, 244),
    terminal_ansi_8: "terminal.ansi-8" = (110, 106, 134),
    terminal_ansi_9: "terminal.ansi-9" = (235, 111, 146),
    terminal_ansi_10: "terminal.ansi-10" = (49, 116, 143),
    terminal_ansi_11: "terminal.ansi-11" = (246, 193, 119),
    terminal_ansi_12: "terminal.ansi-12" = (156, 207, 216),
    terminal_ansi_13: "terminal.ansi-13" = (196, 167, 231),
    terminal_ansi_14: "terminal.ansi-14" = (235, 188, 186),
    terminal_ansi_15: "terminal.ansi-15" = (224, 222, 244),
}

impl Palette {
    /// The terminal's 16 basic colors, in ANSI order.
    pub fn ansi(&self) -> [Color; 16] {
        [
            self.terminal_ansi_0,
            self.terminal_ansi_1,
            self.terminal_ansi_2,
            self.terminal_ansi_3,
            self.terminal_ansi_4,
            self.terminal_ansi_5,
            self.terminal_ansi_6,
            self.terminal_ansi_7,
            self.terminal_ansi_8,
            self.terminal_ansi_9,
            self.terminal_ansi_10,
            self.terminal_ansi_11,
            self.terminal_ansi_12,
            self.terminal_ansi_13,
            self.terminal_ansi_14,
            self.terminal_ansi_15,
        ]
    }
}

static PALETTE: RwLock<Palette> = RwLock::new(Palette::DEFAULT);

/// The colors to draw with now.
pub fn palette() -> Palette {
    *PALETTE.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Draw with this palette from now on.
pub fn replace(palette: Palette) {
    *PALETTE.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = palette;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_set_by_name() {
        let mut palette = Palette::DEFAULT;
        let red = Color::from_rgb8(255, 0, 0);
        palette.set("terminal.ansi-1", red).unwrap();
        assert_eq!(palette.ansi()[1], red);
        assert!(palette.set("editor.bakground", red).is_err(), "typos are reported");
        assert!(SLOTS.contains(&"status.insert"));
        assert_eq!(SLOTS.len(), 64);
    }
}
