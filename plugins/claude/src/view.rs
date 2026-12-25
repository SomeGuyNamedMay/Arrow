//! The panel: the prompt box at the top, then what's waiting for the user,
//! then the conversation, newest first. The prompt and the newest replies
//! stay in view however long the conversation gets, with no need to scroll.
//!
//! There are no buttons: the panel is driven from the keyboard, and each part
//! says which keys do what.

use serde_json::Value;

use crate::arrow::plugin::types::{BoxStyle, PanelContent, Role, StyledSpan, TextAreaSpec, TextBlock, TextSize, Widget, WidgetKind};
use crate::{Entry, PROMPT, Pending, State, span};

/// Most entries shown; older ones are still part of the conversation.
const MAX_ENTRIES: usize = 200;

pub fn content(state: &State) -> PanelContent {
    let mut widgets = vec![Widget {
        id: PROMPT.to_string(),
        parent: None,
        kind: WidgetKind::TextArea(TextAreaSpec {
            placeholder: "Ask Claude…  (Ctrl-Enter sends)".to_string(),
            value: String::new(),
            live: false,
            syntax: None,
            rows: 4,
        }),
    }];

    // What's going on, and the keys for it.
    let doing = if state.busy {
        "Claude is working…"
    } else if state.claude.is_some() {
        "Ready."
    } else if state.bridge.is_some() {
        "Starting Claude Code…"
    } else {
        "Claude Code starts with your first message."
    };
    widgets.push(text("doing", None, vec![muted(doing)]));
    // Which mode, said plainly, since it decides whether edits wait.
    let mode = if state.auto {
        vec![bold("Auto mode", Role::Accent), muted("  edits are saved without asking; Claude Code decides which tools are safe")]
    } else {
        vec![bold("Asking first", Role::Accent), muted("  every edit and tool use waits for y or n")]
    };
    widgets.push(text("mode", None, mode));
    let mut keys = vec![("Ctrl-Enter", "send"), ("Esc", "leave the box"), ("f", "type")];
    if state.busy {
        keys.push(("c", "stop"));
    } else if state.last_prompt.is_some() {
        keys.push(("r", "resend"));
    }
    keys.push(("t", if state.auto { "ask first" } else { "auto mode" }));
    keys.extend([("N", "new chat"), ("q", "close")]);
    widgets.push(text("keys", None, key_hints(&keys)));

    if let Some(pending) = state.pending.front() {
        waiting(&mut widgets, pending, state.pending.len());
    }
    // Changes wait in the files themselves, drawn as diffs; here is only how
    // many, and how to get to them.
    if !state.changes.is_empty() {
        let count = state.changes.len();
        let title = if count == 1 { "1 change waiting in your files".to_string() } else { format!("{count} changes waiting in your files") };
        widgets.push(text("changes", None, vec![bold(&title, Role::Heading)]));
        let keys = [("o", "go to the next"), ("u", "the previous"), ("O", "list them")];
        widgets.push(text("changes-keys", None, key_hints(&keys)));
        widgets.push(text(
            "changes-how",
            None,
            vec![muted("On a change: Space y accepts, Space n rejects. Space Y / Space N: all of them.")],
        ));
    }
    widgets.push(widget("divider", None, WidgetKind::Divider));

    for (n, entry) in state.transcript.iter().enumerate().rev().take(MAX_ENTRIES) {
        let id = format!("entry-{n}");
        let spans = match entry {
            Entry::You(said) => vec![bold("You  ", Role::Accent), span(said, Role::Normal)],
            Entry::Claude(said) => vec![span(said, Role::Normal)],
            Entry::Tool(what) => vec![mono(&format!("• {what}"), Role::Muted)],
            Entry::Error(what) => vec![span(what, Role::Error)],
            Entry::Note(what) => vec![muted(what)],
        };
        widgets.push(text(&id, None, spans));
    }
    PanelContent::Widgets(widgets)
}

/// The first tool use Claude asks about, in a card with its keys.
fn waiting(widgets: &mut Vec<Widget>, pending: &Pending, count: usize) {
    widgets.push(widget("waiting", None, WidgetKind::Column(BoxStyle::Card)));
    let more = if count > 1 { format!(" ({} more after this)", count - 1) } else { String::new() };
    let Pending::Approval { tool, input, .. } = pending;
    let title = format!("Claude wants to use {tool}{more}");
    widgets.push(text("waiting-title", Some("waiting"), vec![bold(&title, Role::Heading)]));
    widgets.push(widget("asked", Some("waiting"), WidgetKind::Column(BoxStyle::Code)));
    widgets.push(text("asked-text", Some("asked"), vec![mono(&describe(input), Role::Normal)]));
    let mut keys = vec![("y", "allow"), ("n", "deny")];
    if count > 1 {
        keys.push(("Y", "allow all"));
    }
    widgets.push(text("answer", Some("waiting"), key_hints(&keys)));
    widgets.push(text(
        "answer-editor",
        Some("waiting"),
        vec![muted("From the editor: Space y, Space n.")],
    ));
}

/// Keys and what they do: `y accept · n reject`.
fn key_hints(keys: &[(&str, &str)]) -> Vec<StyledSpan> {
    let mut spans = Vec::new();
    for (n, (key, does)) in keys.iter().enumerate() {
        if n > 0 {
            spans.push(span("  ·  ", Role::Muted));
        }
        spans.push(StyledSpan { bold: true, ..mono(key, Role::Accent) });
        spans.push(span(&format!(" {does}"), Role::Muted));
    }
    spans
}

/// What a tool would be run with: a shell command as it is, anything else as
/// JSON.
fn describe(input: &Value) -> String {
    if let Some(command) = input["command"].as_str() {
        return command.to_string();
    }
    let json = serde_json::to_string_pretty(input).unwrap_or_default();
    json.chars().take(1500).collect()
}

fn widget(id: &str, parent: Option<&str>, kind: WidgetKind) -> Widget {
    Widget {
        id: id.to_string(),
        parent: parent.map(str::to_string),
        kind,
    }
}

fn text(id: &str, parent: Option<&str>, spans: Vec<StyledSpan>) -> Widget {
    widget(id, parent, WidgetKind::Text(TextBlock { spans, size: TextSize::Normal }))
}

fn bold(text: &str, role: Role) -> StyledSpan {
    StyledSpan { bold: true, ..span(text, role) }
}

fn mono(text: &str, role: Role) -> StyledSpan {
    StyledSpan { monospace: true, ..span(text, role) }
}

fn muted(text: &str) -> StyledSpan {
    StyledSpan { italic: true, ..span(text, Role::Muted) }
}
