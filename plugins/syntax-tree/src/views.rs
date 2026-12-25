//! The icicle view, on a canvas: three rows. The current node (the one at
//! the cursor) is on top, its children under it, and their children under
//! those. Every node is labelled: a bar is as wide as its label, or as its
//! children together if that's wider, so nothing is cut short; a drawing
//! wider than the panel pans by dragging.
//!
//! Nothing else is drawn: no heading or legend, just the nodes. Clicking a
//! bar (or `h` `j` `k` `l`) moves the selection, so the node moved to
//! becomes the top. Each row has its own soft color; a leaf shows its own
//! text, any other node its kind (after its field name, if it has one).

use std::collections::HashMap;

use crate::arrow::plugin::editor as ed;
use crate::arrow::plugin::syntax::{self, Node};
use crate::arrow::plugin::types::{CanvasSpec, LabelShape, RectShape, Role, Shape, ShapeKind, TextSize, Widget, WidgetKind};
use crate::widget;

/// The rows shown: the current node and two levels below it.
const ROWS: u32 = 3;
/// Each row's height, and the space below it and between bars (pixels).
const ROW: i32 = 24;
const ROW_GAP: i32 = 4;
const BAR_GAP: i32 = 3;
/// Width of a character of a small label, and the room around a label.
const CHAR: f64 = 7.4;
const PADDING: i32 = 14;
/// Most nodes drawn, so a huge node can't make a huge drawing.
const MOST_NODES: u32 = 600;
/// A leaf's text longer than this is shown as its kind instead.
const MOST_TEXT: u32 = 24;
/// Row colors, top to bottom: soft washes, each row its own.
const ROW_ROLES: [Role; 3] = [Role::Heading, Role::Link, Role::Success];

/// A node as laid out.
struct Bar {
    node: Node,
    depth: u32,
    label: String,
    children: Vec<usize>,
    /// Its width (pixels), then where it starts.
    width: i32,
    x: i32,
}

pub fn icicle(widgets: &mut Vec<Widget>) {
    // The node at the cursor.
    let Some(current) = path_to_cursor().pop() else {
        return;
    };
    let nodes = syntax::subtree(current.start, current.end, ROWS - 1, MOST_NODES).unwrap_or_default();
    if nodes.is_empty() {
        return;
    }

    // The bars, each knowing its children.
    let mut bars: Vec<Bar> = nodes
        .iter()
        .map(|n| Bar { node: n.node.clone(), depth: n.depth, label: String::new(), children: Vec::new(), width: 0, x: 0 })
        .collect();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(parent) = n.parent {
            bars[parent as usize].children.push(i);
        }
    }
    let has_children: HashMap<usize, bool> = (0..bars.len()).map(|i| (i, !bars[i].children.is_empty())).collect();
    for (i, bar) in bars.iter_mut().enumerate() {
        bar.label = label(&bar.node, !has_children[&i]);
    }
    // Widths from the bottom up: its label's, or its children's together.
    for i in (0..bars.len()).rev() {
        let own = (bar_text_width(&bars[i].label) + f64::from(PADDING)).ceil() as i32;
        let kids: i32 = bars[i].children.iter().map(|&k| bars[k].width).sum::<i32>() + BAR_GAP * (bars[i].children.len() as i32 - 1).max(0);
        bars[i].width = own.max(kids);
    }
    // Places from the top down; a parent wider than its children together
    // shares the extra among them.
    place(&mut bars, 0, 0);

    let top_of = |depth: u32| depth as i32 * (ROW + ROW_GAP);
    let mut shapes = Vec::new();
    for bar in &bars {
        let link = Some(format!("select:{}-{}", bar.node.start, bar.node.end.max(bar.node.start + 1)));
        let role = if bar.node.error || bar.node.missing { Role::Error } else { ROW_ROLES[bar.depth as usize % ROW_ROLES.len()] };
        shapes.push(Shape {
            kind: ShapeKind::Rect(RectShape { x: bar.x, y: top_of(bar.depth), width: bar.width, height: ROW, filled: true }),
            role,
            link: link.clone(),
        });
        shapes.push(Shape {
            kind: ShapeKind::Label(LabelShape { x: bar.x + PADDING / 2, y: top_of(bar.depth) + 5, text: bar.label.clone(), size: TextSize::Small }),
            role: if bar.node.error || bar.node.missing { Role::Error } else { Role::Normal },
            link,
        });
    }
    // The current node, outlined.
    shapes.push(Shape {
        kind: ShapeKind::Rect(RectShape { x: 0, y: 0, width: bars[0].width, height: ROW, filled: false }),
        role: Role::Heading,
        link: None,
    });

    let deepest = bars.iter().map(|b| b.depth).max().unwrap_or(0) as i32;
    widgets.push(widget(
        "icicle",
        None,
        WidgetKind::Canvas(CanvasSpec {
            width: bars[0].width.max(1) as u32,
            height: ((deepest + 1) * (ROW + ROW_GAP)) as u32,
            shapes,
            zoomable: true,
        }),
    ));
}

/// The nodes from the root down to the smallest named one covering the
/// selection.
fn path_to_cursor() -> Vec<Node> {
    let selection = ed::get_selection();
    let (start, end) = (selection.anchor.min(selection.cursor), selection.anchor.max(selection.cursor) + 1);
    let Ok(Some(mut node)) = syntax::node_covering(start, end, false) else {
        return Vec::new();
    };
    let mut path = vec![node.clone()];
    // A tree is rarely deeper than this; the cap only guards the loop.
    for _ in 0..500 {
        match syntax::node_covering(node.start, node.end, true) {
            Ok(Some(parent)) => {
                path.push(parent.clone());
                node = parent;
            }
            _ => break,
        }
    }
    path.reverse();
    path
}

/// Lay out bar `i` at `x`, then its children under it, spread across its
/// width.
fn place(bars: &mut [Bar], i: usize, x: i32) {
    bars[i].x = x;
    let children = bars[i].children.clone();
    if children.is_empty() {
        return;
    }
    let needed: i32 = children.iter().map(|&k| bars[k].width).sum::<i32>() + BAR_GAP * (children.len() as i32 - 1);
    let extra = (bars[i].width - needed).max(0);
    let mut at = x;
    for (n, &k) in children.iter().enumerate() {
        // The extra, shared out; the last child takes what rounding leaves.
        let share = if n + 1 == children.len() { extra - (extra / children.len() as i32) * n as i32 } else { extra / children.len() as i32 };
        bars[k].width += share;
        place(bars, k, at);
        at += bars[k].width + BAR_GAP;
    }
}

/// What a bar says: a short leaf's own text, otherwise its kind, after its
/// field name if it has one.
fn label(node: &Node, leaf: bool) -> String {
    if leaf && node.named && node.end - node.start <= MOST_TEXT {
        let text = ed::slice(node.start, node.end);
        if !text.is_empty() && !text.contains('\n') {
            return match &node.field {
                Some(field) => format!("{field}: {text}"),
                None => text,
            };
        }
    }
    match &node.field {
        Some(field) => format!("{field}: {}", node.kind),
        None => node.kind.clone(),
    }
}

fn bar_text_width(label: &str) -> f64 {
    label.chars().count() as f64 * CHAR
}
