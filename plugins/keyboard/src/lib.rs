//! The keyboard: a compact keyboard in a panel at the bottom. Press a key
//! in it (or click one) and it's highlighted, and every operation it has in
//! every mode is listed under the keyboard: plain, with Shift, Alt and Ctrl,
//! and in longer sequences.
//!
//! `:keyboard` (`Alt-?`) opens it with the keys; Esc closes it. While it's
//! open, every typed key is looked up rather than acted on (the panel's
//! keymap sends typed characters to `keyboard-key`, a fallback like insert
//! mode's). Keys that don't type a character (Enter, Tab, the arrows…) are
//! clicked instead.
//!
//! It's drawn from the bindings plugins have registered (`list-bindings`),
//! so it's always what the keys really do, the config plugin's included.

use std::cell::RefCell;

wit_bindgen::generate!({
    world: "plugin",
    path: "../../wit",
});

use arrow::plugin::editor as ed;
use arrow::plugin::panels;
use arrow::plugin::registry as reg;
use arrow::plugin::types::{
    BindingInfo, BoxStyle, PanelContent, PanelSpec, Placement, Role, StyledSpan, TextBlock, TextSize, UiAction,
    Widget, WidgetKind,
};

/// The panel's keymap, while it has the keys.
const PANEL_MODE: &str = "keyboard";

/// The keyboard, a row at a time: the left hand's keys, then the right's.
/// Keys are their characters, or their names in Kakoune notation; "" is an
/// empty place, keeping the keys in columns.
const ROWS: &[(&[&str], &[&str])] = &[
    (&["`", "1", "2", "3", "4", "5"], &["6", "7", "8", "9", "0", "-", "=", "backspace"]),
    (&["tab", "q", "w", "e", "r", "t"], &["y", "u", "i", "o", "p", "[", "]", "\\"]),
    (&["esc", "a", "s", "d", "f", "g"], &["h", "j", "k", "l", ";", "'", "ret", ""]),
    (&["", "z", "x", "c", "v", "b"], &["n", "m", ",", ".", "/", "", "", ""]),
];

/// The keys under and beside the rest.
const SPECIAL: &[&str] = &["space", "left", "down", "up", "right", "home", "end", "pageup", "pagedown", "del"];

/// Each character typed with Shift, and the key it's on (US layout).
const SHIFTED: &[(char, char)] = &[
    ('~', '`'), ('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('^', '6'), ('&', '7'),
    ('*', '8'), ('(', '9'), (')', '0'), ('_', '-'), ('+', '='), ('{', '['), ('}', ']'), ('|', '\\'),
    (':', ';'), ('"', '\''), ('<', ','), ('>', '.'), ('?', '/'),
];

/// Widget ids of the keys' buttons start with this; the rest is the key.
const KEY_ID: &str = "key:";

#[derive(Default)]
struct State {
    panel: Option<u32>,
    /// The key pressed last, as in [`ROWS`].
    selected: Option<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

struct Keyboard;

impl Guest for Keyboard {
    fn init() {
        reg::register_command("keyboard", "Show the keyboard: press a key to see what it does in every mode (again to close)", false);
        reg::register_command("keyboard-key", "Show what a key does in every mode (the keyboard panel's typed keys)", false);
        // Typed characters go to `keyboard-key`, so pressing a key looks it up.
        reg::define_mode(PANEL_MODE, Some("keyboard-key"));
        for (mode, keys, command) in [("normal", "<a-?>", "keyboard"), (PANEL_MODE, "<esc>", "keyboard")] {
            if let Err(error) = reg::bind_key(mode, keys, command) {
                ed::message(&format!("keyboard: {error}"));
            }
        }
    }

    fn run_command(name: String, arg: Option<String>) {
        STATE.with_borrow_mut(|state| match name.as_str() {
            "keyboard" => toggle(state),
            "keyboard-key" => {
                if let Some(c) = arg.and_then(|text| text.chars().next()) {
                    select(state, press(c, false, false, false).key);
                }
            }
            _ => {}
        });
    }

    fn on_event(event: Event) {
        let Event::Ui(ui) = event else {
            return;
        };
        STATE.with_borrow_mut(|state| {
            if Some(ui.panel) != state.panel {
                return;
            }
            match ui.action {
                UiAction::Closed => state.panel = None,
                // A key clicked: the ones that don't type a character.
                UiAction::Clicked => {
                    if let Some(key) = ui.widget.strip_prefix(KEY_ID) {
                        select(state, key.to_string());
                    }
                }
                _ => {}
            }
        });
    }
}

export!(Keyboard);

/// Open the panel, with the keys; or close it.
fn toggle(state: &mut State) {
    if let Some(panel) = state.panel.take() {
        panels::close_panel(panel);
        panels::focus_panel(None);
        return;
    }
    state.selected = None;
    let spec = PanelSpec {
        title: "keyboard: press a key (Esc closes)".to_string(),
        placement: Placement::Bottom,
        size: 45,
        mode: Some(PANEL_MODE.to_string()),
    };
    let panel = panels::open_panel(&spec, &content(None));
    state.panel = Some(panel);
    panels::focus_panel(Some(panel));
}

/// Highlight `key` and list what it does.
fn select(state: &mut State, key: String) {
    let Some(panel) = state.panel else {
        return;
    };
    state.selected = Some(key);
    if !panels::set_panel_content(panel, &content(state.selected.as_deref())) {
        state.panel = None;
    }
}

// ----- Reading bindings -----

/// One key press of a binding: which key, and with what held.
struct Press {
    /// The key: a character in lowercase / unshifted, or a name like "tab".
    key: String,
    /// The order layers are listed in: plain, Shift, Alt, Ctrl, then mixes.
    order: u8,
}

/// The presses of a binding's keys, in Kakoune notation: "mh" is two,
/// "<a-U>" one (Alt and Shift on u).
fn presses(keys: &str) -> Vec<Press> {
    let mut presses = Vec::new();
    let mut chars = keys.chars();
    while let Some(c) = chars.next() {
        if c == '<' && keys.contains('>') {
            let mut inside = String::new();
            for next in chars.by_ref() {
                if next == '>' {
                    break;
                }
                inside.push(next);
            }
            presses.push(named(&inside));
        } else {
            presses.push(press(c, false, false, false));
        }
    }
    presses
}

/// A `<…>` key: modifiers (`c-`, `a-`, `s-`) and a name or character.
fn named(inside: &str) -> Press {
    let mut parts: Vec<&str> = inside.split('-').collect();
    // `<a-->` is Alt and `-`: an empty last part means the key was `-`.
    let name = match parts.pop() {
        Some("") => "-",
        Some(name) => name,
        None => "",
    };
    let held = |m: &str| parts.contains(&m);
    let (ctrl, alt, shift) = (held("c"), held("a"), held("s"));
    let character = match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "space" => Some(' '),
        "minus" => Some('-'),
        _ if name.chars().count() == 1 => name.chars().next(),
        _ => None,
    };
    match character {
        Some(c) => press(c, ctrl, alt, shift),
        None => layered(name.to_string(), ctrl, alt, shift),
    }
}

/// A character: a capital or a shifted symbol is Shift on its key.
fn press(c: char, ctrl: bool, alt: bool, shift: bool) -> Press {
    if c == ' ' {
        return layered("space".to_string(), ctrl, alt, shift);
    }
    if c.is_ascii_uppercase() {
        return layered(c.to_ascii_lowercase().to_string(), ctrl, alt, true);
    }
    if let Some((_, base)) = SHIFTED.iter().find(|(shifted, _)| *shifted == c) {
        return layered(base.to_string(), ctrl, alt, true);
    }
    layered(c.to_string(), ctrl, alt, shift)
}

fn layered(key: String, ctrl: bool, alt: bool, shift: bool) -> Press {
    let order = match (ctrl, alt, shift) {
        (false, false, false) => 0,
        (false, false, true) => 1,
        (false, true, false) => 2,
        (false, true, true) => 3,
        (true, false, false) => 4,
        _ => 5,
    };
    Press { key, order }
}

/// Every mode with bindings: normal, insert and ast first, then the rest by
/// name (plugins' panel modes).
fn modes(bindings: &[BindingInfo]) -> Vec<String> {
    let mut modes: Vec<String> = bindings.iter().map(|b| b.mode.clone()).collect();
    modes.sort();
    modes.dedup();
    let rank = |mode: &String| ["normal", "insert", "ast"].iter().position(|m| m == mode).unwrap_or(3);
    modes.sort_by_key(|mode| (rank(mode), mode.clone()));
    modes
}

/// The bindings in `mode` that use `key`: those it starts (plain first,
/// then with Shift, Alt, Ctrl), then sequences it's later in.
fn uses<'a>(bindings: &'a [BindingInfo], mode: &str, key: &str) -> Vec<&'a BindingInfo> {
    let mut found: Vec<(u8, usize, &BindingInfo)> = Vec::new();
    for binding in bindings.iter().filter(|b| b.mode == mode) {
        let presses = presses(&binding.keys);
        if let Some(first) = presses.first().filter(|p| p.key == key) {
            found.push((first.order, presses.len(), binding));
        } else if presses.iter().any(|p| p.key == key) {
            found.push((u8::MAX, presses.len(), binding));
        }
    }
    found.sort_by_key(|(order, length, _)| (*order, *length));
    found.into_iter().map(|(_, _, binding)| binding).collect()
}

// ----- Drawing -----

/// The keyboard, `selected` highlighted, and what that key does.
fn content(selected: Option<&str>) -> PanelContent {
    let bindings = reg::list_bindings();
    let mut widgets = Vec::new();

    // The keyboard, compact: its halves apart, a gap between the hands.
    for (row, (left, right)) in ROWS.iter().enumerate() {
        let row_id = format!("row-{row}");
        widgets.push(widget(&row_id, None, WidgetKind::Row));
        for (column, key) in left.iter().chain(std::iter::once(&"")).chain(right.iter()).enumerate() {
            key_cell(&mut widgets, &row_id, &format!("{row_id}-{column}"), key, selected);
        }
    }
    widgets.push(widget("row-special", None, WidgetKind::Row));
    for (column, key) in SPECIAL.iter().enumerate() {
        key_cell(&mut widgets, "row-special", &format!("special-{column}"), key, selected);
    }
    widgets.push(widget("divider", None, WidgetKind::Divider));

    let Some(key) = selected else {
        let hint = "Press a key to see what it does in every mode. Keys that don't type a character \
                    (Enter, Tab, the arrows…) can be clicked.";
        widgets.push(text("hint", vec![span(hint, Role::Muted)], TextSize::Normal));
        return PanelContent::Widgets(widgets);
    };

    // What it does: a line per mode that uses it.
    let title = format!("{}: ", label(key));
    widgets.push(text("title", vec![StyledSpan { bold: true, ..span(&title, Role::Heading) }, span("Shift, Alt and Ctrl included; sequences after", Role::Muted)], TextSize::Normal));
    let mut any = false;
    for mode in modes(&bindings) {
        let found = uses(&bindings, &mode, key);
        if found.is_empty() {
            continue;
        }
        any = true;
        let mut spans = vec![StyledSpan { bold: true, ..span(&format!("{mode:<8} "), Role::Accent) }];
        for (n, binding) in found.iter().enumerate() {
            if n > 0 {
                spans.push(span("  ·  ", Role::Muted));
            }
            spans.push(StyledSpan { bold: true, monospace: true, ..span(&binding.keys, Role::Accent) });
            spans.push(span(&format!(" {}", binding.command), Role::Normal));
        }
        widgets.push(text(&format!("mode-{mode}"), spans, TextSize::Normal));
    }
    if !any {
        widgets.push(text("none", vec![span(&format!("Nothing is bound to {} in any mode.", label(key)), Role::Muted)], TextSize::Normal));
    }
    if key.chars().count() == 1 || key == "space" {
        let note = "In insert mode, a character with no binding is typed.";
        widgets.push(text("typing", vec![span(note, Role::Muted)], TextSize::Small));
    }
    PanelContent::Widgets(widgets)
}

/// One key: a button to click, in a card when it's the one selected. "" is
/// an empty place (or the gap between the hands).
fn key_cell(widgets: &mut Vec<Widget>, row: &str, id: &str, key: &str, selected: Option<&str>) {
    let chosen = selected == Some(key) && !key.is_empty();
    let style = if chosen { BoxStyle::Card } else { BoxStyle::Plain };
    widgets.push(widget(id, Some(row), WidgetKind::Column(style)));
    if key.is_empty() {
        return;
    }
    widgets.push(widget(&format!("{KEY_ID}{key}"), Some(id), WidgetKind::Button(label(key))));
}

/// How a key is labelled.
fn label(key: &str) -> String {
    match key {
        "backspace" => "⌫",
        "ret" => "Enter",
        "tab" => "Tab",
        "esc" => "Esc",
        "space" => "Space",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "del" => "Del",
        other => other,
    }
    .to_string()
}

fn widget(id: &str, parent: Option<&str>, kind: WidgetKind) -> Widget {
    Widget {
        id: id.to_string(),
        parent: parent.map(str::to_string),
        kind,
    }
}

fn text(id: &str, spans: Vec<StyledSpan>, size: TextSize) -> Widget {
    widget(id, None, WidgetKind::Text(TextBlock { spans, size }))
}

fn span(text: &str, role: Role) -> StyledSpan {
    StyledSpan {
        text: text.to_string(),
        role,
        bold: false,
        italic: false,
        monospace: false,
        strikethrough: false,
        link: None,
    }
}
