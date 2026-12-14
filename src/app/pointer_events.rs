use super::{Element, Message, Renderer, Theme};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, widget};
use iced::{Event, Length, Rectangle, Size};

#[derive(Default)]
struct PendingPointer(Option<iced::Point>);

pub(super) struct PointerEvents<'a> {
    pub(super) content: Element<'a, Message>,
}

impl Widget<Message, Theme, Renderer> for PointerEvents<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<PendingPointer>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(PendingPointer::default())
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // A batch ending in CursorLeft can supply an unavailable cursor to
        // earlier presses. Use the same event positions as the sheet canvas.
        let pending = &mut tree.state.downcast_mut::<PendingPointer>().0;
        let cursor = super::canvas_event_cursor(event, cursor, layout.bounds(), false, pending);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, Theme, Renderer>> {
        let inner = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )?;
        Some(overlay::Element::new(Box::new(PointerOverlay {
            inner,
            pending: None,
        })))
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

// Iced dispatches popup events before the widget tree. Track the position
// within this overlay batch separately: a menu can extend past its ribbon
// and must never inherit the click that opened it.
struct PointerOverlay<'a> {
    inner: overlay::Element<'a, Message, Theme, Renderer>,
    pending: Option<iced::Point>,
}

impl overlay::Overlay<Message, Theme, Renderer> for PointerOverlay<'_> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        self.inner.as_overlay_mut().layout(renderer, bounds)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.inner.as_overlay().draw(renderer, theme, style, layout, cursor);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.inner.as_overlay_mut().operate(layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let cursor = super::canvas_event_cursor(event, cursor, layout.bounds(), false, &mut self.pending);
        self.inner.as_overlay_mut().update(event, layout, cursor, renderer, clipboard, shell);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.inner.as_overlay().mouse_interaction(layout, cursor, renderer)
    }

    fn overlay<'a>(
        &'a mut self,
        layout: Layout<'a>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        self.inner.as_overlay_mut().overlay(layout, renderer)
    }

    fn index(&self) -> f32 {
        self.inner.as_overlay().index()
    }
}

#[cfg(test)]
mod tests {
    use super::super::canvas_event_cursor;
    use iced::mouse::{Button, Cursor, Event as Mouse};
    use iced::{Event, Point, Rectangle, Size};

    #[test]
    fn queued_menu_click_uses_the_move_before_cursor_left_only_once() {
        let menu = Rectangle::new(Point::new(237., 199.), Size::new(276., 348.));
        let item = Point::new(290., 390.);
        let mut pending = None;
        let mut cursor = |event| {
            canvas_event_cursor(
                &Event::Mouse(event),
                Cursor::Unavailable,
                menu,
                false,
                &mut pending,
            )
            .position()
        };
        let press = || Mouse::ButtonPressed(Button::Left);
        let release = || Mouse::ButtonReleased(Button::Left);
        assert_eq!(cursor(Mouse::CursorMoved { position: item }), Some(item));
        assert_eq!(cursor(press()), Some(item));
        assert_eq!(cursor(release()), Some(item));
        assert_eq!(cursor(press()), None);
        cursor(Mouse::CursorMoved { position: item });
        cursor(Mouse::CursorLeft);
        assert_eq!(cursor(press()), None);
        cursor(Mouse::CursorMoved { position: item });
        cursor(Mouse::CursorMoved {
            position: Point::new(100., 400.),
        });
        assert_eq!(cursor(press()), None);
    }
}
