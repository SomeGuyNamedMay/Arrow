//! Drawing a panel's `canvas` widget: rectangles, lines and labels a plugin
//! described in pixels, drawn at that size so text is always readable. A
//! drawing wider than the panel is seen a part at a time: a `zoomable` one
//! pans when dragged, zooms with the mouse wheel (around the pointer), and
//! resets on a double click. Clicking a
//! shape with a `link` sends `link-clicked` with it, as text links do.
//!
//! Rectangles are filled (a soft wash of their role's color) or outlined,
//! not both. Text stays its own size as the drawing scales, so a label
//! drawn right after a rectangle with the same link is kept inside it:
//! shortened with … to fit, or left out if even that won't.

use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Font, Pixels, Point, Rectangle, Size, Vector, mouse};

use super::panel::{PanelMessage, role_color, size};
use crate::plugins::ui_types::{CanvasSpec, ShapeKind};
use crate::plugins::{PanelId, UiAction, UiEvent};

/// Two clicks closer than this are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// A press that moves further than this (pixels) is a drag, not a click.
const DRAG: f32 = 4.0;

/// A canvas widget's shapes, and where its events go.
pub struct Shapes<'a> {
    pub spec: &'a CanvasSpec,
    pub panel: PanelId,
    pub widget: String,
}

/// Where the user has zoomed and panned to, kept by iced between draws.
#[derive(Default)]
pub struct View {
    /// 1.0 when unset (0.0, the default, means the same).
    zoom: f32,
    pan: Vector,
    /// Where a press started, and the pan then.
    pressed: Option<(Point, Vector)>,
    dragged: bool,
    last_click: Option<Instant>,
}

impl View {
    fn zoom(&self) -> f32 {
        if self.zoom == 0.0 { 1.0 } else { self.zoom }
    }
}

impl Shapes<'_> {
    /// Units to pixels before zooming: one to one, so text and the shapes
    /// it labels keep their sizes together.
    fn base(&self, _bounds: Rectangle) -> f32 {
        1.0
    }

    fn to_screen(&self, view: &View, bounds: Rectangle, x: i32, y: i32) -> Point {
        let scale = self.base(bounds) * view.zoom();
        Point::new(x as f32 * scale + view.pan.x, y as f32 * scale + view.pan.y)
    }

    /// The link of the topmost linked shape at `point` (in the canvas).
    fn link_at(&self, view: &View, bounds: Rectangle, point: Point) -> Option<String> {
        let scale = self.base(bounds) * view.zoom();
        self.spec.shapes.iter().rev().find_map(|shape| {
            let link = shape.link.as_ref()?;
            let hit = match &shape.kind {
                ShapeKind::Rect(rect) => {
                    let corner = self.to_screen(view, bounds, rect.x, rect.y);
                    Rectangle::new(corner, Size::new(rect.width as f32 * scale, rect.height as f32 * scale)).contains(point)
                }
                ShapeKind::Label(label) => {
                    let corner = self.to_screen(view, bounds, label.x, label.y);
                    let px = size(label.size) * view.zoom();
                    let width = label.text.chars().count() as f32 * px * 0.6;
                    Rectangle::new(corner, Size::new(width, px * 1.3)).contains(point)
                }
                ShapeKind::Line((x1, y1, x2, y2)) => {
                    let (a, b) = (self.to_screen(view, bounds, *x1, *y1), self.to_screen(view, bounds, *x2, *y2));
                    distance_to_segment(point, a, b) < 4.0
                }
            };
            hit.then(|| link.clone())
        })
    }
}

impl canvas::Program<PanelMessage> for Shapes<'_> {
    type State = View;

    fn update(&self, view: &mut View, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<PanelMessage>> {
        let position = cursor.position_in(bounds);
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if self.spec.zoomable => {
                let point = position?;
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 40.0,
                };
                // Zoom around the pointer: what's under it stays there.
                let old = view.zoom();
                let new = (old * 1.15f32.powf(lines)).clamp(0.2, 20.0);
                let world = (point - Point::ORIGIN - view.pan) * (1.0 / old);
                view.zoom = new;
                view.pan = (point - Point::ORIGIN) - world * new;
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let point = position?;
                view.pressed = Some((point, view.pan));
                view.dragged = false;
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let (start, pan) = view.pressed?;
                let point = cursor.position_in(bounds).unwrap_or(start);
                if point.distance(start) > DRAG {
                    view.dragged = true;
                }
                if view.dragged && self.spec.zoomable {
                    view.pan = pan + (point - start);
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (start, _) = view.pressed.take()?;
                if view.dragged {
                    return Some(Action::request_redraw());
                }
                let now = Instant::now();
                let double = view.last_click.is_some_and(|last| now - last < DOUBLE_CLICK);
                view.last_click = Some(now);
                if double && self.spec.zoomable {
                    view.zoom = 1.0;
                    view.pan = Vector::ZERO;
                    return Some(Action::request_redraw());
                }
                let link = self.link_at(view, bounds, start)?;
                let event = UiEvent { panel: self.panel, widget: self.widget.clone(), action: UiAction::LinkClicked(link) };
                Some(Action::publish(PanelMessage::Ui(event)))
            }
            _ => None,
        }
    }

    fn draw(&self, view: &View, renderer: &iced::Renderer, _theme: &iced::Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let scale = self.base(bounds) * view.zoom();
        // The last rectangle drawn, in pixels, and its link: a label with the
        // same link right after it is kept inside it.
        let mut last_rect: Option<(Rectangle, Option<&String>)> = None;
        for shape in &self.spec.shapes {
            let color = role_color(shape.role);
            match &shape.kind {
                ShapeKind::Rect(rect) => {
                    let corner = self.to_screen(view, bounds, rect.x, rect.y);
                    let size = Size::new(rect.width as f32 * scale, rect.height as f32 * scale);
                    let radius = (size.height.min(size.width) / 4.0).min(4.0);
                    let path = Path::rounded_rectangle(corner, size, radius.into());
                    if rect.filled {
                        frame.fill(&path, Color { a: 0.32, ..color });
                    } else {
                        frame.stroke(&path, Stroke::default().with_color(color).with_width(1.5));
                    }
                    last_rect = Some((Rectangle::new(corner, size), shape.link.as_ref()));
                    continue;
                }
                ShapeKind::Line((x1, y1, x2, y2)) => {
                    let path = Path::line(self.to_screen(view, bounds, *x1, *y1), self.to_screen(view, bounds, *x2, *y2));
                    frame.stroke(&path, Stroke::default().with_color(color).with_width(1.0));
                }
                ShapeKind::Label(label) => {
                    let px = size(label.size) * view.zoom();
                    let mut position = self.to_screen(view, bounds, label.x, label.y);
                    let mut content = label.text.clone();
                    // Inside the rectangle it labels: shortened to fit its
                    // width, and centered in its height.
                    if let Some((rect, link)) = last_rect
                        && link.is_some()
                        && link == shape.link.as_ref()
                    {
                        let room = ((rect.width - 8.0) / (px * 0.6)).floor();
                        if room < 2.0 || rect.height < px {
                            continue;
                        }
                        content = shorten(&content, room as usize);
                        position.y = rect.y + (rect.height - px * 1.25) / 2.0;
                    }
                    frame.fill_text(canvas::Text {
                        content,
                        position,
                        color,
                        size: Pixels(px),
                        font: Font::MONOSPACE,
                        ..canvas::Text::default()
                    });
                }
            }
            last_rect = None;
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, view: &View, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match cursor.position_in(bounds) {
            Some(_) if view.dragged => mouse::Interaction::Grabbing,
            Some(point) if self.link_at(view, bounds, point).is_some() => mouse::Interaction::Pointer,
            Some(_) if self.spec.zoomable => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}

/// `text` in at most `room` characters, ending in … if it was cut.
fn shorten(text: &str, room: usize) -> String {
    if text.chars().count() <= room {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(room.saturating_sub(1)).collect::<String>())
    }
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (ab, ap) = (b - a, p - a);
    let length = ab.x * ab.x + ab.y * ab.y;
    let t = if length == 0.0 { 0.0 } else { ((ap.x * ab.x + ap.y * ab.y) / length).clamp(0.0, 1.0) };
    p.distance(a + ab * t)
}
