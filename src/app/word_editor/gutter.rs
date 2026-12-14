//! Paint automatic labels separately from selectable text and IME offsets.
use super::Settings;
use super::super::{Message, Renderer, Theme};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer, text, widget};
use iced::{Color, Element, Event, Length, Padding, Point, Rectangle, Size};

struct Gutter<'a> {
    editor: Element<'a, Message>,
    settings: &'a Settings,
}

impl Settings {
    pub(in crate::app) fn marker(&self, index: usize) -> Option<&str> {
        self.0.get(index)?.marker.as_deref()
    }

    pub(in crate::app) fn padding(&self) -> Padding {
        Padding { left: 10. + self.1 as f32, right: 10., top: 6., bottom: 6. }
    }

    pub(in crate::app) fn decorate<'a>(&'a self, editor: Element<'a, Message>) -> Element<'a, Message> {
        Element::new(Gutter { editor, settings: self })
    }
}

impl Widget<Message, Theme, Renderer> for Gutter<'_> {
    fn size(&self) -> Size<Length> {
        self.editor.as_widget().size()
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.editor)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.children[0].diff(&self.editor);
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.editor.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut widget::Tree, layout: Layout<'_>, renderer: &Renderer,
               operation: &mut dyn widget::Operation) {
        self.editor.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(&mut self, tree: &mut widget::Tree, event: &Event, layout: Layout<'_>,
              cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard,
              shell: &mut Shell<'_, Message>, viewport: &Rectangle) {
        self.editor.as_widget_mut().update(&mut tree.children[0], event, layout, cursor,
            renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &widget::Tree, layout: Layout<'_>, cursor: mouse::Cursor,
                         viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.editor.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(&self, tree: &widget::Tree, renderer: &mut Renderer, theme: &Theme,
            style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        use iced::advanced::graphics::text::editor::visible_line_starts;
        use text::Renderer as _;
        let mut draw = || self.editor.as_widget().draw(&tree.children[0], renderer, theme,
            style, layout, cursor, viewport);
        if self.settings.1 == 0 {
            return draw();
        }
        let starts = visible_line_starts(draw);
        let bounds = layout.bounds();
        let body = bounds.shrink(self.settings.padding());
        let gutter = Rectangle {
            x: bounds.x + 4., y: body.y,
            width: (body.x - bounds.x - 12.).max(0.), height: body.height,
        };
        let Some(clip) = gutter.intersection(viewport) else { return };
        for (index, top, height) in starts {
            let Some(label) = self.settings.marker(index)
                else { continue };
            renderer.fill_text(text::Text {
                content: label.to_owned(),
                bounds: Size::new(gutter.width, height),
                size: iced::Pixels(16.),
                line_height: text::LineHeight::Absolute(iced::Pixels(height)),
                font: renderer.default_font(),
                align_x: text::Alignment::Right,
                align_y: iced::alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            }, Point::new(body.x - 8., body.y + top), Color::BLACK, clip);
        }
    }
}
