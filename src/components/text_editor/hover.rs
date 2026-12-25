//! A line of text that says which character the mouse is over.
//!
//! It wraps the line's drawn text and, as the mouse moves over it, lays the
//! line out the way the renderer does (same font and size) and asks it which
//! character is under the pointer, so the answer is exact rather than worked
//! out from an assumed character width. The window keeps only changes, so
//! plugins hear of hovering once per character (see `editor-hover`).
//!
//! Concealed text is measured as the real text, so over a concealment the
//! character reported can be a little off.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay};
use iced::widget::text::{LineHeight, Shaping, Wrapping};
use iced::{Element, Event, Font, Length, Pixels, Rectangle, Size, Vector};

/// The line's text, wrapped so hovering it reports characters.
pub struct HoverLine<'a, Message> {
    content: Element<'a, Message>,
    /// The line's characters, as in the buffer.
    text: String,
    size: f32,
    line_height: f32,
    /// The buffer index of the line's first character.
    start: usize,
    on_hover: std::rc::Rc<dyn Fn(usize) -> Message + 'a>,
}

impl<'a, Message> HoverLine<'a, Message> {
    pub fn new(
        content: Element<'a, Message>,
        text: String,
        size: f32,
        line_height: f32,
        start: usize,
        on_hover: std::rc::Rc<dyn Fn(usize) -> Message + 'a>,
    ) -> Self {
        Self { content, text, size, line_height, start, on_hover }
    }

    /// The buffer index of the character at `point` (relative to the line).
    fn character_at(&self, point: iced::Point) -> Option<usize> {
        let paragraph = <iced::Renderer as text::Renderer>::Paragraph::with_text(text::Text {
            content: self.text.as_str(),
            bounds: Size::INFINITE,
            size: Pixels(self.size),
            line_height: LineHeight::Absolute(Pixels(self.line_height)),
            font: Font::MONOSPACE,
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::None,
        });
        let text::Hit::CharOffset(byte) = paragraph.hit_test(point)?;
        let byte = byte.min(self.text.len());
        // The paragraph counts bytes; buffer positions are characters.
        let chars = self.text.char_indices().take_while(|(i, _)| *i < byte).count();
        Some(self.start + chars)
    }
}

impl<'a, Message> Widget<Message, iced::Theme, iced::Renderer> for HoverLine<'a, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        if let Event::Mouse(mouse::Event::CursorMoved { .. }) = event
            && let Some(point) = cursor.position_in(layout.bounds())
            && let Some(index) = self.character_at(point)
        {
            shell.publish((self.on_hover)(index));
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<HoverLine<'a, Message>> for Element<'a, Message> {
    fn from(line: HoverLine<'a, Message>) -> Self {
        Element::new(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_character_under_the_mouse_is_found_by_laying_the_line_out() {
        let content: Element<'_, ()> = iced::widget::text("").into();
        let line = HoverLine::new(content, "hello world".to_string(), 15.0, 20.0, 100, std::rc::Rc::new(|_| ()));
        // The start of the line is its first character (buffer index 100).
        assert_eq!(line.character_at(iced::Point::new(1.0, 10.0)), Some(100));
        // Further along is further in, in order, and never past the line.
        let middle = line.character_at(iced::Point::new(50.0, 10.0)).unwrap();
        let far = line.character_at(iced::Point::new(70.0, 10.0)).unwrap();
        assert!(100 < middle && middle < far && far <= 111, "{middle} {far}");
    }
}
