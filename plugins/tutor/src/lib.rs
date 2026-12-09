//! The tutor: a hands-on tutorial in the style of vimtutor. `:tutor` opens
//! it in a scratch buffer, `*tutor*`, to practise on; `:tutor-reset` brings
//! back a fresh copy.
//!
//! The lessons are `tutor.txt`. No key is written into them: they name a
//! command, `{{select-next-word}}` (or `{{ast:ast-parent}}` for another
//! mode), and this fills in the key bound to it when the tutor opens. So the
//! tutor always teaches the keys in effect, the config plugin's rebinds
//! included, and a command with no key shows as `:name`, to run from the
//! command menu.
//!
//! Keeping it current: a session test checks that every command bound in
//! normal, insert and ast mode is taught somewhere in `tutor.txt`, so a new
//! binding without a lesson fails `cargo test`.

wit_bindgen::generate!({
    world: "plugin",
    path: "../../wit",
});

use arrow::plugin::editor as ed;
use arrow::plugin::registry as reg;
use arrow::plugin::types::BindingInfo;

/// The lessons, with `{{command}}` where a key goes.
const LESSONS: &str = include_str!("tutor.txt");
/// The scratch buffer it's practised in. Starred names aren't files.
const BUFFER: &str = "*tutor*";

struct Tutor;

impl Guest for Tutor {
    fn init() {
        reg::register_command("tutor", "Learn Arrow's keys: a hands-on tutorial to practise in", false);
        reg::register_command("tutor-reset", "Start the tutorial again from a fresh copy", false);
    }

    fn run_command(name: String, _arg: Option<String>) {
        match name.as_str() {
            "tutor" => {
                // Opening it again goes back to it, practice and all.
                ed::open_buffer(BUFFER, &render(LESSONS, &reg::list_bindings()));
                ed::message("the tutor: practise on the ---> lines (:tutor-reset starts again)");
            }
            "tutor-reset" => {
                let text = render(LESSONS, &reg::list_bindings());
                let id = ed::open_buffer(BUFFER, &text);
                ed::set_buffer_text(id, &text);
                ed::message("the tutor, fresh");
            }
            _ => {}
        }
    }

    fn on_event(_event: Event) {}
}

export!(Tutor);

/// The lessons with every `{{command}}` / `{{mode:command}}` replaced by
/// the key bound to it.
fn render(lessons: &str, bindings: &[BindingInfo]) -> String {
    let mut out = String::with_capacity(lessons.len());
    let mut rest = lessons;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else {
            out.push_str(&rest[open..]);
            return out;
        };
        let (mode, command) = after[..close].split_once(':').unwrap_or(("normal", &after[..close]));
        out.push_str(&key_for(bindings, mode, command));
        rest = &after[close + 2..];
    }
    out.push_str(rest);
    out
}

/// The key to press for `command` in `mode`: the shortest of its bindings
/// as shown (the first bound, on a tie), or `:command` if it has none.
fn key_for(bindings: &[BindingInfo], mode: &str, command: &str) -> String {
    bindings
        .iter()
        .filter(|b| b.mode == mode && b.command == command)
        .map(|b| shown(&b.keys))
        .min_by_key(|keys| keys.chars().count())
        .unwrap_or_else(|| format!(":{command}"))
}

/// Keys in Kakoune notation as they're written for people: `<a-u>` is
/// Alt-u, `<space>o` is Space o; plain characters stay as they are (`mh`).
fn shown(keys: &str) -> String {
    let mut presses = Vec::new();
    let mut chars = keys.chars();
    let mut plain = true;
    while let Some(c) = chars.next() {
        if c == '<' && keys.contains('>') {
            let inside: String = chars.by_ref().take_while(|&c| c != '>').collect();
            let shown = named(&inside);
            // `<lt>` is just a character.
            plain &= shown.chars().count() == 1;
            presses.push(shown);
        } else {
            presses.push(c.to_string());
        }
    }
    // Characters typed one after another read as they are; named keys get
    // spaces between them.
    presses.join(if plain { "" } else { " " })
}

/// One `<…>` key: `a-u` is Alt-u, `ret` Enter.
fn named(inside: &str) -> String {
    let mut parts: Vec<&str> = inside.split('-').collect();
    let name = match parts.pop() {
        Some("") => "-",
        Some(name) => name,
        None => "",
    };
    let key = match name {
        "lt" => "<",
        "gt" => ">",
        "space" => "Space",
        "minus" => "-",
        "ret" | "enter" => "Enter",
        "esc" => "Esc",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "del" => "Delete",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        other => other,
    };
    let mut shown = String::new();
    for (modifier, word) in [("c", "Ctrl-"), ("a", "Alt-"), ("s", "Shift-")] {
        if parts.contains(&modifier) {
            shown.push_str(word);
        }
    }
    shown.push_str(key);
    shown
}
