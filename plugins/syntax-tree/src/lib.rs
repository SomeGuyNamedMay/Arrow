//! The syntax tree's icicle: a panel beside the editor showing the
//! tree-sitter tree around the cursor as three rows of bars, and nothing
//! else. The node at the cursor is on top, its children under it, and
//! theirs under those, every one labelled. See [`views`].
//!
//! `:syntax-tree` (`Space s`) opens it with the keys, and closes it. While it has
//! the keys, `h` `j` `k` `l` move through the tree: `k` up to the parent,
//! `j` down to the first child, `h` and `l` to the siblings either side,
//! all from the node on top. Each selects the node it moves to in the
//! editor, so that node becomes the top. `Esc` gives the keys back (it
//! stays open). Clicking a bar goes to its node too.

mod views;

use std::cell::Cell;

wit_bindgen::generate!({
    world: "plugin",
    path: "../../wit",
});

use arrow::plugin::editor as ed;
use arrow::plugin::panels;
use arrow::plugin::registry as reg;
use arrow::plugin::syntax;
use arrow::plugin::types::{
    EventKind, PanelContent, PanelSpec, Placement, Role, Selection, StyledSpan, TextBlock, TextSize, UiAction, Widget,
    WidgetKind,
};

/// The panel's keymap while it has the keys.
const PANEL_MODE: &str = "icicle";

thread_local! {
    /// The panel, while it's open.
    static PANEL: Cell<Option<u32>> = const { Cell::new(None) };
}

struct Icicle;

impl Guest for Icicle {
    fn init() {
        reg::register_command("syntax-tree", "Show the syntax tree around the cursor as an icicle (again to close)", false);
        for (name, description) in [
            ("icicle-parent", "Go up to the icicle's top node's parent (in the icicle)"),
            ("icicle-child", "Go down to the icicle's top node's first child (in the icicle)"),
            ("icicle-previous", "Go to the node before the icicle's top node (in the icicle)"),
            ("icicle-next", "Go to the node after the icicle's top node (in the icicle)"),
        ] {
            reg::register_command(name, description, false);
        }
        reg::define_mode(PANEL_MODE, None);
        let bindings = [
            // Space s: under Space, with the other menus and panels.
            ("normal", "<space>s", "syntax-tree"),
            (PANEL_MODE, "<space>s", "syntax-tree"),
            // Through the tree as it's drawn, from the node on top.
            (PANEL_MODE, "k", "icicle-parent"),
            (PANEL_MODE, "j", "icicle-child"),
            (PANEL_MODE, "h", "icicle-previous"),
            (PANEL_MODE, "l", "icicle-next"),
            (PANEL_MODE, "<up>", "icicle-parent"),
            (PANEL_MODE, "<down>", "icicle-child"),
            (PANEL_MODE, "<left>", "icicle-previous"),
            (PANEL_MODE, "<right>", "icicle-next"),
        ];
        for (mode, keys, command) in bindings {
            if let Err(error) = reg::bind_key(mode, keys, command) {
                ed::message(&format!("syntax-tree: {error}"));
            }
        }
        // Moving and typing change what's at the cursor; switching buffers
        // changes the whole tree.
        reg::subscribe(EventKind::SelectionChanged);
        reg::subscribe(EventKind::BufferChanged);
    }

    fn run_command(name: String, _arg: Option<String>) {
        match name.as_str() {
            "syntax-tree" => toggle(),
            "icicle-parent" => step(Step::Parent),
            "icicle-child" => step(Step::Child),
            "icicle-previous" => step(Step::Previous),
            "icicle-next" => step(Step::Next),
            _ => {}
        }
    }

    fn on_event(event: Event) {
        let Some(panel) = PANEL.get() else {
            return;
        };
        match event {
            Event::SelectionChanged(_) | Event::BufferChanged => redraw(panel),
            Event::Ui(ui) if ui.panel == panel => match ui.action {
                UiAction::Closed => PANEL.set(None),
                UiAction::LinkClicked(link) => select(&link),
                _ => {}
            },
            _ => {}
        }
    }
}

export!(Icicle);

/// Open the icicle with the keys, or close it.
fn toggle() {
    if let Some(panel) = PANEL.take() {
        panels::close_panel(panel);
        return;
    }
    // No title, so no header: only the nodes.
    let spec = PanelSpec { title: String::new(), placement: Placement::Right, size: 40, mode: Some(PANEL_MODE.to_string()) };
    let panel = panels::open_panel(&spec, &content());
    PANEL.set(Some(panel));
    panels::focus_panel(Some(panel));
}

/// Where `h` `j` `k` `l` go from the node on top.
enum Step {
    Parent,
    Child,
    Previous,
    Next,
}

/// Move from the node on top (the smallest one covering the selection) and
/// select where it lands, which makes that the top. Nowhere to go: stays.
fn step(step: Step) {
    let selection = ed::get_selection();
    let (start, end) = (selection.anchor.min(selection.cursor), selection.anchor.max(selection.cursor) + 1);
    let Ok(Some(top)) = syntax::node_covering(start, end, false) else {
        return;
    };
    let target = match step {
        Step::Parent => syntax::node_covering(top.start, top.end, true).ok().flatten(),
        Step::Child => syntax::node_children(top.start, top.end).ok().and_then(|children| children.into_iter().next()),
        Step::Previous | Step::Next => {
            let siblings = syntax::node_covering(top.start, top.end, true)
                .ok()
                .flatten()
                .and_then(|parent| syntax::node_children(parent.start, parent.end).ok())
                .unwrap_or_default();
            match step {
                Step::Next => siblings.into_iter().find(|n| n.start >= top.end),
                _ => siblings.into_iter().rev().find(|n| n.end <= top.start),
            }
        }
    };
    if let Some(node) = target.filter(|n| n.end > n.start) {
        ed::set_selection(Selection { anchor: node.start, cursor: node.end - 1 });
    }
}

/// Select the node a clicked bar links to (`select:start-end`); the cursor
/// moving makes it the icicle's top.
fn select(link: &str) {
    let Some((start, end)) = link.strip_prefix("select:").and_then(|range| range.split_once('-')) else {
        return;
    };
    if let (Ok(start), Ok(end)) = (start.parse::<u32>(), end.parse::<u32>()) {
        ed::set_selection(Selection { anchor: start, cursor: end.saturating_sub(1).max(start) });
    }
}

fn redraw(panel: u32) {
    if !panels::set_panel_content(panel, &content()) {
        PANEL.set(None);
    }
}

fn content() -> PanelContent {
    let mut widgets = Vec::new();
    if syntax::language().is_none() {
        widgets.push(text("no-tree", None, vec![span("This buffer has no syntax tree: its language has no grammar.", Role::Muted)], TextSize::Normal));
    } else {
        views::icicle(&mut widgets);
    }
    PanelContent::Widgets(widgets)
}

// ----- Small helpers for building widgets -----

pub(crate) fn widget(id: &str, parent: Option<&str>, kind: WidgetKind) -> Widget {
    Widget { id: id.to_string(), parent: parent.map(str::to_string), kind }
}

pub(crate) fn text(id: &str, parent: Option<&str>, spans: Vec<StyledSpan>, size: TextSize) -> Widget {
    widget(id, parent, WidgetKind::Text(TextBlock { spans, size }))
}

pub(crate) fn span(text: &str, role: Role) -> StyledSpan {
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
