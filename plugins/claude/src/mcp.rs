//! The MCP server Claude Code talks to: Arrow's editor as tools.
//!
//! Requests arrive one JSON-RPC message per line through the bridge, and
//! answers go back the same way. Most tools answer at once. `propose_edit`
//! and `approve` wait for the user: their requests are kept as
//! [`Pending`](crate::Pending) and answered when the user decides, which is
//! fine for MCP, since requests carry ids.

use serde_json::{Value, json};

use crate::arrow::plugin::decorations::{self, Decoration, LineStyle, LineText, Reveal, VirtualLine, VirtualLines};
use crate::arrow::plugin::editor as ed;
use crate::arrow::plugin::types::{Menu, MenuItem, Role, Selection};
use crate::{Entry, Pending, State};

/// Each proposed change has a decorations layer of its own, named this and
/// its number, so each goes away on its own when it's decided.
const LAYER: &str = "claude-change-";
/// Most removed lines drawn above a change.
const MAX_REMOVED_LINES: usize = 200;
/// Most text one answer carries.
const MAX_TEXT: usize = 400_000;

/// What `propose_edit` was asked for.
pub struct EditArgs {
    file: String,
    old: String,
    new: String,
}

/// A change Claude made in a buffer, drawn there as a diff (the removed
/// lines above, the new text highlighted) and waiting for the user to accept
/// or reject it in place.
pub struct Proposal {
    pub id: Value,
    pub file: String,
    pub buffer: u32,
    /// Where the new text starts, in characters. Kept up to date as other
    /// changes in the buffer are made and undone; an edit of the user's in
    /// between is found again by searching (see [`locate`]).
    pub start: u32,
    pub old: String,
    pub new: String,
    /// Its decorations layer.
    layer: String,
}

/// One message from Claude Code.
pub fn handle(state: &mut State, line: &str) {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return;
    };
    let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id").cloned()) else {
        // A notification (or an answer, which this server never asks for).
        return;
    };
    let params = &message["params"];
    match method {
        "initialize" => {
            let version = params["protocolVersion"].as_str().unwrap_or("2025-06-18");
            reply(state, &id, json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "arrow", "version": env!("CARGO_PKG_VERSION")},
            }));
        }
        "ping" => reply(state, &id, json!({})),
        "tools/list" => reply(state, &id, json!({"tools": tools()})),
        "tools/call" => call(state, id, params["name"].as_str().unwrap_or_default(), &params["arguments"]),
        _ => send(state, json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("no method `{method}`")},
        })),
    }
}

fn tools() -> Value {
    let none = json!({"type": "object", "properties": {}});
    json!([
        {
            "name": "get_selection",
            "description": "What the user has selected in Arrow: the file, and each selection's lines and text.",
            "inputSchema": none,
        },
        {
            "name": "get_open_buffers",
            "description": "The files open in Arrow, which is current, and which have unsaved changes.",
            "inputSchema": none,
        },
        {
            "name": "get_buffer",
            "description": "The text of a file open in Arrow, with any unsaved changes. Prefer this to reading an open file from disk.",
            "inputSchema": {
                "type": "object",
                "properties": {"name": {"type": "string", "description": "The file's path, as get_open_buffers lists it"}},
                "required": ["name"],
            },
        },
        {
            "name": "propose_edit",
            "description": "Change a file: replace `old_string`, which must appear exactly once, with `new_string`. \
                The edit is made in Arrow (opening the file if needed) and highlighted, and waits for the user. \
                The answer says whether they accepted it (it's then saved) or rejected it (it's undone).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": {"type": "string", "description": "Path relative to the working directory"},
                    "old_string": {"type": "string", "description": "The exact text to replace (empty only for an empty file)"},
                    "new_string": {"type": "string", "description": "What to put there"},
                },
                "required": ["file", "old_string", "new_string"],
            },
        },
        {
            "name": "approve",
            "description": "Asks the user in Arrow whether Claude Code may use a tool.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tool_name": {"type": "string"},
                    "input": {"type": "object"},
                    "tool_use_id": {"type": "string"},
                },
                "required": ["tool_name", "input"],
            },
        },
    ])
}

fn call(state: &mut State, id: Value, name: &str, args: &Value) {
    let text_arg = |key: &str| args[key].as_str().unwrap_or_default().to_string();
    match name {
        "get_selection" => answer(state, &id, &selection(), false),
        "get_open_buffers" => answer(state, &id, &open_buffers(), false),
        "get_buffer" => {
            let (text, missing) = buffer_text(&text_arg("name"));
            answer(state, &id, &text, missing);
        }
        "propose_edit" => {
            let edit = EditArgs {
                file: text_arg("file"),
                old: text_arg("old_string"),
                new: text_arg("new_string"),
            };
            propose(state, id, edit);
        }
        "approve" => {
            let tool = text_arg("tool_name");
            state.pending.push_back(Pending::Approval {
                id,
                tool,
                input: args["input"].clone(),
            });
            ed::message("Claude asks to use a tool: Space y allows it, Space n denies it");
        }
        _ => answer(state, &id, &format!("no tool `{name}`"), true),
    }
}

/// The current buffer's name, and each dot's lines and text.
fn selection() -> String {
    let mut out = format!("File: {}\n", ed::get_buffer_name());
    let dots = ed::get_dots();
    for (n, dot) in dots.iter().rev().take(20).enumerate() {
        let (start, end) = (dot.anchor.min(dot.cursor), dot.anchor.max(dot.cursor));
        let (first, last) = (ed::line_index(start) + 1, ed::line_index(end) + 1);
        let text: String = ed::slice(start, end + 1).chars().take(20_000).collect();
        let which = if n == 0 { "primary selection".to_string() } else { format!("selection {}", n + 1) };
        out.push_str(&format!("\n{which}, lines {first}-{last}:\n```\n{text}\n```\n"));
    }
    out
}

fn open_buffers() -> String {
    let mut out = String::new();
    for buffer in ed::list_buffers() {
        let mut notes = Vec::new();
        if buffer.current {
            notes.push("current");
        }
        if buffer.modified {
            notes.push("unsaved changes");
        }
        let notes = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join(", ")) };
        out.push_str(&format!("{}{notes}\n", buffer.name));
    }
    out
}

/// A buffer by name: paths compare with either slash, and without `./`.
fn find_buffer(name: &str) -> Option<u32> {
    let clean = |path: &str| path.replace('\\', "/").trim_start_matches("./").to_string();
    let wanted = clean(name);
    ed::list_buffers().into_iter().find(|b| clean(&b.name) == wanted).map(|b| b.id)
}

/// A buffer's text, read by switching to it for a moment. (`true` if it
/// isn't open.)
fn buffer_text(name: &str) -> (String, bool) {
    let Some(id) = find_buffer(name) else {
        return (format!("`{name}` isn't open in Arrow: read it from disk instead."), true);
    };
    let back = ed::get_buffer_id();
    if id != back {
        ed::switch_buffer(id);
    }
    let text: String = ed::slice(0, ed::len()).chars().take(MAX_TEXT).collect();
    if id != back {
        ed::switch_buffer(back);
    }
    (text, false)
}

/// Make the edit in its buffer, opening the file first if it isn't open.
fn propose(state: &mut State, id: Value, edit: EditArgs) {
    if let Some(buffer) = find_buffer(&edit.file) {
        apply(state, id, edit, buffer);
        return;
    }
    if state.opening.is_some() {
        answer(state, &id, "Arrow is still opening another file; try again.", true);
    } else if ed::run_command("open-file", Some(&edit.file)) {
        state.opening = Some((id, edit));
    } else {
        answer(state, &id, "Arrow can't open files (its files plugin isn't loaded).", true);
    }
}

/// `open-file` has run: carry on with the edit waiting for it.
pub fn opened(state: &mut State) {
    let Some((id, edit)) = state.opening.take() else {
        return;
    };
    match find_buffer(&edit.file) {
        Some(buffer) => apply(state, id, edit, buffer),
        None => {
            let message = format!("Arrow couldn't open `{}`: check the path (relative to the working directory).", edit.file);
            answer(state, &id, &message, true);
        }
    }
}

fn apply(state: &mut State, id: Value, edit: EditArgs, buffer: u32) {
    if ed::get_buffer_id() != buffer {
        ed::switch_buffer(buffer);
    }
    let text = ed::slice(0, ed::len());
    let byte = if edit.old.is_empty() {
        // Only an empty file (or one with just its final newline) has no
        // text to name.
        if !text.trim().is_empty() {
            return answer(state, &id, "old_string is empty: give the exact text to replace.", true);
        }
        0
    } else {
        match text.match_indices(&edit.old).count() {
            1 => text.find(&edit.old).unwrap_or_default(),
            0 => {
                let message = format!("old_string wasn't found in `{}`; it must match exactly, whitespace included.", edit.file);
                return answer(state, &id, &message, true);
            }
            n => {
                let message = format!("old_string appears {n} times in `{}`; include more around it so it's unique.", edit.file);
                return answer(state, &id, &message, true);
            }
        }
    };
    let start = text[..byte].chars().count() as u32;
    let old_len = edit.old.chars().count() as u32;
    let new_len = edit.new.chars().count() as u32;
    ed::edit(start, start + old_len, &edit.new);
    ed::set_selection(Selection { anchor: start, cursor: start });
    // Changes after it in this buffer have moved.
    shift_changes(state, buffer, start, i64::from(new_len) - i64::from(old_len));
    state.next_change += 1;
    let proposal = Proposal {
        id,
        file: edit.file,
        buffer,
        start,
        old: edit.old,
        new: edit.new,
        layer: format!("{LAYER}{}", state.next_change),
    };
    // Auto mode: no waiting. The edit is kept and saved now, as if accepted;
    // `u` in the file still undoes it (then save again).
    if state.auto {
        let file = proposal.file.clone();
        finish_edit(state, proposal, true);
        state.transcript.push(Entry::Note(format!("↳ edited and saved {file}")));
        ed::message(&format!("Claude edited {file} (auto mode; z undoes it)"));
        return;
    }
    draw(&proposal);
    ed::message("Claude proposes a change, shown in place: on it, Space y accepts and Space n rejects");
    state.changes.push(proposal);
}

/// Move the changes in `buffer` that start after `at` by `by` characters:
/// the text before them grew or shrank.
fn shift_changes(state: &mut State, buffer: u32, at: u32, by: i64) {
    for change in state.changes.iter_mut().filter(|c| c.buffer == buffer && c.start > at) {
        change.start = (i64::from(change.start) + by).max(0) as u32;
    }
}

/// Draw a change in its buffer (the current one): the lines it removed
/// above it, struck through, its new text highlighted, and what to press
/// after its first line.
fn draw(proposal: &Proposal) {
    let start = proposal.start;
    let new_len = proposal.new.chars().count() as u32;
    let highlight = if new_len > 0 {
        vec![Decoration {
            start,
            end: start + new_len,
            role: Some(Role::Success),
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            code_background: true,
            conceal: None,
            pad: false,
            reveal: Reveal::Never,
        }]
    } else {
        Vec::new()
    };
    let hint = LineStyle {
        at: start,
        scale: 100,
        code_background: false,
        sign: Some(LineText { text: "◆".to_string(), role: Role::Accent }),
        after: Some(LineText { text: "Claude: Space y accept · Space n reject".to_string(), role: Role::Accent }),
    };
    decorations::set_layer(&proposal.layer, &highlight, &[hint]);
    let removed: Vec<VirtualLine> = removed_lines(proposal)
        .into_iter()
        .map(|text| VirtualLine { text, role: Role::Error, strikethrough: true })
        .collect();
    decorations::set_virtual_lines(&proposal.layer, &[VirtualLines { at: start, lines: removed }]);
}

/// The whole lines the change replaced, as they were: the old text with the
/// rest of the lines it was on. Nothing for an insertion.
fn removed_lines(proposal: &Proposal) -> Vec<String> {
    if proposal.old.is_empty() {
        return Vec::new();
    }
    let start = proposal.start;
    let new_end = start + proposal.new.chars().count() as u32;
    let before = ed::slice(ed::line_start(start), start);
    // Old text ending in a newline replaced whole lines: nothing after it was
    // on them. Otherwise the line goes on after the new text.
    let (old, after) = match proposal.old.strip_suffix('\n') {
        Some(old) => (old, String::new()),
        None => (proposal.old.as_str(), ed::slice(new_end, ed::line_end(new_end).max(new_end))),
    };
    let after = after.strip_suffix('\n').unwrap_or(&after).to_string();
    let whole = format!("{before}{old}{after}");
    let mut lines: Vec<String> = whole.split('\n').map(str::to_string).collect();
    if lines.len() > MAX_REMOVED_LINES {
        let more = lines.len() - MAX_REMOVED_LINES;
        lines.truncate(MAX_REMOVED_LINES);
        lines.push(format!("… {more} more removed lines"));
    }
    lines
}

/// Where a change's new text starts now, in its buffer (the current one):
/// where it was left, or, if the user has edited the text around it since,
/// wherever its new text is (if it's there exactly once). None once it's
/// gone.
fn locate(proposal: &Proposal) -> Option<u32> {
    let new_len = proposal.new.chars().count() as u32;
    if new_len == 0 {
        return (proposal.start <= ed::len()).then_some(proposal.start);
    }
    if ed::slice(proposal.start, proposal.start + new_len) == proposal.new {
        return Some(proposal.start);
    }
    let text = ed::slice(0, ed::len());
    if text.matches(proposal.new.as_str()).count() == 1 {
        let byte = text.find(proposal.new.as_str())?;
        return Some(text[..byte].chars().count() as u32);
    }
    None
}

/// The change the cursor is on, in the current buffer: one whose lines
/// (counting the line its removed lines are drawn above) hold the cursor.
pub fn change_at_cursor(state: &State) -> Option<usize> {
    let buffer = ed::get_buffer_id();
    let line = ed::line_index(ed::get_selection().cursor);
    state.changes.iter().position(|change| {
        if change.buffer != buffer {
            return false;
        }
        let start = locate(change).unwrap_or(change.start);
        let len = change.new.chars().count() as u32;
        let (first, last) = (ed::line_index(start), ed::line_index(start + len.saturating_sub(1)));
        (first..=last).contains(&line)
    })
}

/// Go to a change: its buffer, with its new text selected (or the cursor
/// where its text was removed). False if its buffer has been closed.
pub fn show(proposal: &Proposal) -> bool {
    if ed::get_buffer_id() != proposal.buffer && !ed::switch_buffer(proposal.buffer) {
        ed::message("claude: that file has been closed");
        return false;
    }
    let start = locate(proposal).unwrap_or(proposal.start);
    let len = proposal.new.chars().count() as u32;
    ed::set_selection(Selection { anchor: start, cursor: start + len.saturating_sub(1) });
    true
}

/// The change after the cursor (or, with `next` false, before it), going
/// round from the last to the first. Changes are in order by buffer, then
/// position.
pub fn step(state: &State, next: bool) -> Option<usize> {
    let here = (ed::get_buffer_id(), ed::get_selection().cursor);
    let mut order: Vec<usize> = (0..state.changes.len()).collect();
    order.sort_by_key(|&i| (state.changes[i].buffer, state.changes[i].start));
    let place = |i: &usize| (state.changes[*i].buffer, state.changes[*i].start);
    if next {
        order.iter().find(|i| place(i) > here).or(order.first()).copied()
    } else {
        // Before the line the cursor is on, so the change it's in is skipped.
        let line_start = (here.0, ed::line_start(here.1));
        order.iter().rev().find(|i| place(i) < line_start).or(order.last()).copied()
    }
}

/// A menu of every change waiting, to go to one.
pub fn open_list(state: &State) {
    let current = ed::get_buffer_id();
    let items = state
        .changes
        .iter()
        .map(|change| {
            // Lines are only known for the current buffer without switching.
            let line = if change.buffer == current { format!(":{}", ed::line_index(change.start) + 1) } else { String::new() };
            let first = |text: &str| text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
            let what = match (change.old.is_empty(), change.new.is_empty()) {
                (true, _) => format!("+ {}", first(&change.new)),
                (_, true) => format!("- {}", first(&change.old)),
                _ => format!("{} → {}", first(&change.old), first(&change.new)),
            };
            MenuItem {
                label: format!("{}{line}", change.file),
                value: change.layer.clone(),
                annotation: String::new(),
                detail: what.chars().take(120).collect(),
            }
        })
        .collect();
    crate::arrow::plugin::ui::open_menu(&Menu {
        prompt: "Claude's changes".to_string(),
        input: String::new(),
        items,
        on_select: "claude-goto-change".to_string(),
    });
}

/// The change with this layer name (what the list's items carry).
pub fn change_named(state: &State, layer: &str) -> Option<usize> {
    state.changes.iter().position(|change| change.layer == layer)
}

/// The user decided about an edit: keep it and save, or put the old text back.
pub fn finish_edit(state: &mut State, proposal: Proposal, accept: bool) {
    if ed::get_buffer_id() != proposal.buffer && !ed::switch_buffer(proposal.buffer) {
        return answer(state, &proposal.id, "The file was closed before the user decided; nothing changed.", true);
    }
    decorations::clear_layer(&proposal.layer);
    let new_len = proposal.new.chars().count() as u32;
    let old_len = proposal.old.chars().count() as u32;
    if accept {
        // `write` is queued, and saves whichever buffer is current when it
        // runs. Several edits accepted in one go (auto mode, or accept-all)
        // can be in different files, so switch back to this one first; the
        // queue runs in order, so each write gets its own file.
        ed::run_command("switch-buffer", Some(&proposal.buffer.to_string()));
        ed::run_command("write", None);
        state.accepted += 1;
        answer(state, &proposal.id, "The user accepted the edit; it's in the file, saved.", false);
    } else if let Some(start) = locate(&proposal) {
        ed::edit(start, start + new_len, &proposal.old);
        // Changes after it in this buffer move back.
        shift_changes(state, proposal.buffer, start, i64::from(old_len) - i64::from(new_len));
        answer(state, &proposal.id, "The user rejected this edit, and it was undone. Ask them what they'd like instead.", true);
    } else {
        let message = "The user rejected this edit, but the text had changed meanwhile, so it couldn't be undone automatically.";
        answer(state, &proposal.id, message, true);
    }
}

/// The user decided whether Claude Code may use a tool.
pub fn answer_approval(state: &mut State, id: &Value, input: Value, allow: bool) {
    let decision = if allow {
        json!({"behavior": "allow", "updatedInput": input})
    } else {
        json!({"behavior": "deny", "message": "The user denied this in Arrow."})
    };
    answer(state, id, &decision.to_string(), false);
}

/// A tool's answer.
fn answer(state: &mut State, id: &Value, text: &str, is_error: bool) {
    let result = json!({"content": [{"type": "text", "text": text}], "isError": is_error});
    reply(state, id, result);
}

fn reply(state: &mut State, id: &Value, result: Value) {
    send(state, json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

fn send(state: &mut State, message: Value) {
    if let Some(bridge) = state.bridge {
        let _ = crate::arrow::plugin::process::write(bridge, format!("{message}\n").as_bytes());
    }
}
