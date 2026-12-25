//! Folding, drawn the code lens way: `c` (or `Space l`, `Ctrl-e`, `:fold`)
//! folds the block the cursor is in. Its first line stays full size and the
//! rest of it shrinks to a sliver, so you still see that there's code there
//! and how much. `c` on a folded block (its first line, or a sliver the
//! cursor has moved onto) unfolds it. `:unfold-all` unfolds the buffer.
//!
//! Which block:
//!
//! - with a grammar, the smallest syntax node around the cursor that spans
//!   more than one line: on `fn a() {` the whole function, inside its body
//!   the body (the `{` line stays);
//! - otherwise by indentation: the lines after the cursor's that are
//!   indented deeper, or, if there are none, the block the cursor's line is
//!   in, from the line above it that's indented less. A closing line at the
//!   header's indent (`}`, `)`, `end`) goes with it.
//!
//! Folds can nest; unfolding takes the innermost. The cursor's line is
//! always drawn full size, so moving into a fold shows where you are.
//!
//! It's all decorations (WIT `decorations`): one layer shrinks the folded
//! lines, a second keeps the cursor's line full size (a line's biggest
//! scale wins). Folds are kept as line ranges, per buffer. On each edit the
//! plugin compares the lines with the ones it last saw, to move its folds
//! with the text (and drop the ones an edit took away).

use std::cell::RefCell;
use std::collections::HashMap;

wit_bindgen::generate!({
    world: "plugin",
    path: "../../wit",
});

use arrow::plugin::decorations::{self, LineStyle};
use arrow::plugin::editor as ed;
use arrow::plugin::registry as reg;
use arrow::plugin::syntax;
use arrow::plugin::types::{EventKind, Selection};

/// The layer that shrinks folded lines.
const LAYER: &str = "lens";
/// The layer that keeps the cursor's line full size.
const CURSOR_LAYER: &str = "lens-cursor";
/// How big a folded line is drawn, in percent: a sliver, enough to show
/// that there's code there and how much.
const SLIVER: u16 = 15;

/// A folded block: its first line (drawn full size) and its last, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fold {
    header: usize,
    last: usize,
}

/// One buffer's folds, with what's needed to move them on an edit.
struct Folded {
    folds: Vec<Fold>,
    /// The buffer's lines when the folds were last placed.
    lines: Vec<String>,
    /// The line the cursor was last drawn full size on.
    cursor_line: Option<u32>,
}

thread_local! {
    /// Buffers with folds, by id.
    static FOLDED: RefCell<HashMap<u32, Folded>> = RefCell::new(HashMap::new());
}

struct Lens;

impl Guest for Lens {
    fn init() {
        reg::register_command(
            "fold",
            "Fold the block the cursor is in down to its first line (again to unfold)",
            false,
        );
        reg::register_command("unfold-all", "Unfold every fold in the buffer", false);
        // c: the row below home, where the other modes are (the user's layout).
        for keys in ["c", "<space>l", "<c-e>"] {
            if let Err(error) = reg::bind_key("normal", keys, "fold") {
                ed::message(&format!("lens: {error}"));
            }
        }
        // Edits move the folds; moving changes which line is full size.
        reg::subscribe(EventKind::BufferChanged);
        reg::subscribe(EventKind::SelectionChanged);
    }

    fn run_command(name: String, _arg: Option<String>) {
        match name.as_str() {
            "fold" => toggle_fold(),
            "unfold-all" => {
                if FOLDED.with_borrow_mut(|folded| folded.remove(&ed::get_buffer_id())).is_some() {
                    clear();
                    ed::message("unfolded everything");
                } else {
                    ed::message("nothing is folded");
                }
            }
            _ => {}
        }
    }

    fn on_event(event: Event) {
        let buffer = ed::get_buffer_id();
        if !FOLDED.with_borrow(|folded| folded.contains_key(&buffer)) {
            return;
        }
        match event {
            Event::BufferChanged => {
                let lines = buffer_lines();
                let empty = FOLDED.with_borrow_mut(|folded| {
                    let entry = folded.get_mut(&buffer).expect("checked above");
                    entry.folds = shift_folds(&entry.folds, &entry.lines, &lines);
                    entry.lines = lines;
                    entry.folds.is_empty()
                });
                if empty {
                    FOLDED.with_borrow_mut(|folded| folded.remove(&buffer));
                    clear();
                } else {
                    draw_folds();
                    draw_cursor_line(true);
                }
            }
            Event::SelectionChanged(_) => draw_cursor_line(false),
            _ => {}
        }
    }
}

export!(Lens);

/// `fold`: unfold the innermost fold the cursor's line is in, or fold the
/// block around the cursor.
fn toggle_fold() {
    let buffer = ed::get_buffer_id();
    let cursor = ed::get_selection().cursor;
    let line = ed::line_index(cursor) as usize;

    let unfolded = FOLDED.with_borrow_mut(|folded| {
        let entry = folded.get_mut(&buffer)?;
        let innermost = entry
            .folds
            .iter()
            .enumerate()
            .filter(|(_, fold)| fold.header <= line && line <= fold.last)
            .min_by_key(|(_, fold)| fold.last - fold.header)
            .map(|(index, _)| index)?;
        let fold = entry.folds.remove(innermost);
        if entry.folds.is_empty() {
            folded.remove(&buffer);
        }
        Some(fold)
    });
    if let Some(fold) = unfolded {
        if FOLDED.with_borrow(|folded| folded.contains_key(&buffer)) {
            draw_folds();
            draw_cursor_line(true);
        } else {
            clear();
        }
        ed::message(&format!("unfolded {} lines", fold.last - fold.header + 1));
        return;
    }

    let lines = buffer_lines();
    let Some(fold) = syntax_block(cursor).or_else(|| indentation_block(&lines, line)) else {
        ed::message("nothing to fold here");
        return;
    };
    let header_start = line_starts(&lines)[fold.header];
    FOLDED.with_borrow_mut(|folded| {
        let entry = folded.entry(buffer).or_insert_with(|| Folded { folds: Vec::new(), lines: Vec::new(), cursor_line: None });
        entry.folds.push(fold);
        entry.lines = lines;
    });
    // Out of the folded lines, onto the one that stays: as in other editors.
    if line > fold.header {
        let first = first_non_blank(header_start);
        ed::set_selection(Selection { anchor: first, cursor: first });
    }
    draw_folds();
    draw_cursor_line(true);
    ed::message(&format!("folded {} lines; c on it again to unfold", fold.last - fold.header + 1));
}

/// The buffer's lines, without their newlines. The final newline doesn't
/// start another line.
fn buffer_lines() -> Vec<String> {
    let text = ed::slice(0, ed::len());
    text.strip_suffix('\n').unwrap_or(&text).split('\n').map(str::to_string).collect()
}

/// The smallest syntax node around `cursor` that spans several lines.
fn syntax_block(cursor: u32) -> Option<Fold> {
    syntax::language()?;
    let end = (cursor + 1).min(ed::len());
    let mut node = syntax::node_covering(cursor, end, false).ok()??;
    loop {
        // The whole file (the tree's root) isn't a block to fold.
        if node.start == 0 && node.end + 1 >= ed::len() {
            return None;
        }
        let header = ed::line_index(node.start) as usize;
        let last = ed::line_index(node.end.saturating_sub(1).max(node.start)) as usize;
        if last > header {
            return Some(Fold { header, last });
        }
        node = syntax::node_covering(node.start, node.end, true).ok()??;
    }
}

fn indent(line: &str) -> Option<usize> {
    if line.trim().is_empty() { None } else { Some(line.len() - line.trim_start().len()) }
}

/// The block around `line` by indentation: what's indented under it, or
/// else what it's indented under.
fn indentation_block(lines: &[String], line: usize) -> Option<Fold> {
    if line >= lines.len() {
        return None;
    }
    let below = |header: usize| -> Option<Fold> {
        let base = indent(&lines[header])?;
        let mut last = header;
        for (index, text) in lines.iter().enumerate().skip(header + 1) {
            match indent(text) {
                None => continue,
                Some(depth) if depth > base => last = index,
                Some(depth) => {
                    // The closing line, at the header's indent, goes too.
                    let closer = text.trim_start();
                    if depth == base && last > header && (closer.starts_with(['}', ')', ']']) || closer.starts_with("end")) {
                        last = index;
                    }
                    break;
                }
            }
        }
        (last > header).then_some(Fold { header, last })
    };
    if let Some(fold) = below(line) {
        return Some(fold);
    }
    // The line it's indented under: the nearest above with less indent.
    let depth = (0..=line).rev().find_map(|index| indent(&lines[index]))?;
    let header = (0..line).rev().find(|&index| indent(&lines[index]).is_some_and(|d| d < depth))?;
    below(header)
}

/// Move `folds` from `old` lines to `new`: lines before and after the
/// changed ones keep their place (shifted by the lines added or removed);
/// a fold whose first or last line the change took away goes.
fn shift_folds(folds: &[Fold], old: &[String], new: &[String]) -> Vec<Fold> {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let max_suffix = old.len().min(new.len()) - prefix;
    let suffix = old.iter().rev().zip(new.iter().rev()).take(max_suffix).take_while(|(a, b)| a == b).count();
    let (old_end, new_end) = (old.len() - suffix, new.len() - suffix);
    let map = |line: usize| -> Option<usize> {
        if line < prefix {
            Some(line)
        } else if line >= old_end {
            Some(line - old_end + new_end)
        } else if line < new_end {
            // Changed, but the line is still there.
            Some(line)
        } else {
            None
        }
    };
    folds
        .iter()
        .filter_map(|fold| {
            let header = map(fold.header)?;
            // A fold whose end was changed away ends where the change does.
            let last = map(fold.last).unwrap_or(new_end.saturating_sub(1));
            (last > header && last < new.len()).then_some(Fold { header, last })
        })
        .collect()
}

/// Shrink every line inside a fold (all but each fold's first line).
fn draw_folds() {
    let buffer = ed::get_buffer_id();
    let (mut shrunk, starts): (Vec<usize>, Vec<u32>) = FOLDED.with_borrow(|folded| {
        folded.get(&buffer).map_or_else(Default::default, |entry| {
            (entry.folds.iter().flat_map(|fold| fold.header + 1..=fold.last).collect(), line_starts(&entry.lines))
        })
    });
    shrunk.sort_unstable();
    shrunk.dedup();
    let styles: Vec<LineStyle> = shrunk
        .into_iter()
        .filter_map(|line| starts.get(line))
        .map(|&at| LineStyle { at, scale: SLIVER, code_background: false, sign: None, after: None })
        .collect();
    decorations::set_layer(LAYER, &[], &styles);
}

fn clear() {
    decorations::clear_layer(LAYER);
    decorations::clear_layer(CURSOR_LAYER);
}

/// Keep the cursor's line full size. Moving within a line changes nothing,
/// so that's skipped unless `force`: after an edit, which can drop the old
/// style (the host drops styles on text an edit touches).
fn draw_cursor_line(force: bool) {
    let buffer = ed::get_buffer_id();
    let cursor = ed::get_selection().cursor;
    let line = ed::line_index(cursor);
    let moved = FOLDED.with_borrow_mut(|folded| {
        let Some(entry) = folded.get_mut(&buffer) else { return false };
        let moved = entry.cursor_line != Some(line);
        entry.cursor_line = Some(line);
        moved
    });
    if moved || force {
        let style = LineStyle { at: ed::line_start(cursor), scale: 100, code_background: false, sign: None, after: None };
        decorations::set_layer(CURSOR_LAYER, &[], &[style]);
    }
}

/// Where each line starts, as a character index.
fn line_starts(lines: &[String]) -> Vec<u32> {
    let mut start = 0u32;
    lines
        .iter()
        .map(|line| {
            let at = start;
            start += line.chars().count() as u32 + 1;
            at
        })
        .collect()
}

/// The first non-blank character on the line starting at `start`, or the
/// line's end.
fn first_non_blank(start: u32) -> u32 {
    let end = ed::line_end(start);
    let text = ed::slice(start, end);
    start + text.chars().take_while(|c| *c == ' ' || *c == '\t').count() as u32
}
