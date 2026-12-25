//! The keyboard: a small keyboard drawn in a panel at the bottom. Press a
//! key in it (or click one) and that key changes color, and every operation
//! it has in every mode is listed under the keyboard: plain, with Shift, Alt
//! and Ctrl, and in longer sequences. Keys with something bound in some mode
//! are shaded apart from the ones that are free.
//!
//! `:keyboard` (`Space K`) opens it with the keys; Esc closes it. While it's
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
    BindingInfo, BoxStyle, CanvasSpec, LabelShape, PanelContent, PanelSpec, Placement, RectShape, Role, Shape, ShapeKind,
    StyledSpan, TextBlock, TextSize, UiAction, Widget, WidgetKind,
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
/// The column beside the keyboard saying what the selected key does.
const DETAILS: &str = "details";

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
        for (mode, keys, command) in [("normal", "<space>K", "keyboard"), (PANEL_MODE, "<esc>", "keyboard")] {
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
                // A key clicked (the way to the ones that don't type a
                // character): its link names it.
                UiAction::LinkClicked(link) => {
                    if let Some(key) = link.strip_prefix(KEY_ID) {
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
        size: 25,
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

/// The keyboard, `selected` highlighted, and beside it what that key does.
fn content(selected: Option<&str>) -> PanelContent {
    let bindings = reg::list_bindings();
    let mut widgets = vec![widget("layout", None, WidgetKind::Row)];
    let mut board = keyboard(&bindings, selected);
    board.parent = Some("layout".into());
    widgets.push(board);
    widgets.push(widget(DETAILS, Some("layout"), WidgetKind::Column(BoxStyle::Plain)));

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

// ----- The keyboard itself, drawn small -----

/// A key's height, an ordinary key's width, and the space between keys
/// (pixels): small, so the whole keyboard takes little room.
const KEY_HEIGHT: i32 = 22;
const KEY_WIDTH: i32 = 28;
const KEY_GAP: i32 = 3;
/// The space between the two hands.
const HANDS_GAP: i32 = 14;
/// Width of a character of a small label.
const CHAR: f64 = 7.2;

/// A key's width: an ordinary one's, or more for a named key's label.
fn key_width(key: &str) -> i32 {
    match key {
        "space" => KEY_WIDTH * 4,
        _ => {
            let label = (label(key).chars().count() as f64 * CHAR).ceil() as i32 + 10;
            label.max(KEY_WIDTH)
        }
    }
}

/// The keyboard, on a canvas: the rows with a gap between the hands, then
/// the keys beside the rest. The selected key is in the accent color; keys
/// bound in some mode are tinted, free ones are faint. Clicking a key sends
/// its link (`key:<name>`).
fn keyboard(bindings: &[BindingInfo], selected: Option<&str>) -> Widget {
    // Every key some binding uses, on any layer.
    let bound: std::collections::HashSet<String> = bindings.iter().flat_map(|b| presses(&b.keys)).map(|p| p.key).collect();
    let mut shapes = Vec::new();
    let mut widest = 0;
    let mut draw_row = |y: i32, keys: &mut dyn Iterator<Item = &str>| {
        let mut x = 0;
        for key in keys {
            if key == "|" {
                x += HANDS_GAP - KEY_GAP;
                continue;
            }
            let width = key_width(if key.is_empty() { "q" } else { key });
            // An empty place keeps the columns, drawing nothing.
            if !key.is_empty() {
                let role = if selected == Some(key) {
                    Role::Accent
                } else if bound.contains(key) {
                    Role::Link
                } else {
                    Role::Muted
                };
                let link = Some(format!("{KEY_ID}{key}"));
                // The canvas fills a rect with a faint wash, so the selected
                // key's is laid on three times over to be a solid color.
                let layers = if selected == Some(key) { 3 } else { 1 };
                for _ in 0..layers {
                    shapes.push(Shape { kind: ShapeKind::Rect(RectShape { x, y, width, height: KEY_HEIGHT, filled: true }), role, link: link.clone() });
                }
                let text = label(key);
                let text_width = (text.chars().count() as f64 * CHAR) as i32;
                let label_role = Role::Normal;
                shapes.push(Shape {
                    kind: ShapeKind::Label(LabelShape { x: x + (width - text_width) / 2, y: y + 4, text, size: TextSize::Small }),
                    role: label_role,
                    link,
                });
            }
            x += width + KEY_GAP;
        }
        widest = widest.max(x);
    };
    for (row, (left, right)) in ROWS.iter().enumerate() {
        let y = row as i32 * (KEY_HEIGHT + KEY_GAP);
        draw_row(y, &mut left.iter().copied().chain(std::iter::once("|")).chain(right.iter().copied()));
    }
    let y = ROWS.len() as i32 * (KEY_HEIGHT + KEY_GAP);
    draw_row(y, &mut SPECIAL.iter().copied());
    let height = (ROWS.len() as i32 + 1) * (KEY_HEIGHT + KEY_GAP);
    widget("keyboard", None, WidgetKind::Canvas(CanvasSpec { width: widest.max(1) as u32, height: height as u32, shapes, zoomable: false }))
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

/// Text in the column beside the keyboard.
fn text(id: &str, spans: Vec<StyledSpan>, size: TextSize) -> Widget {
    widget(id, Some(DETAILS), WidgetKind::Text(TextBlock { spans, size }))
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
