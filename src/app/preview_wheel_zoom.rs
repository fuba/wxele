use super::{Element, Message, Renderer, Theme};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer, widget};
use iced::{Event, Length, Rectangle, Size};

pub(super) struct PreviewWheelZoom<'a> {
    pub(super) content: Element<'a, Message>,
    pub(super) displayed_scale: f32,
    pub(super) zooming: bool,
}

impl Widget<Message, Theme, Renderer> for PreviewWheelZoom<'_> {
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
        if self.zooming
            && cursor.is_over(layout.bounds())
            && let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event
        {
            shell.publish(Message::PreviewZoomWheel(self.displayed_scale, *delta));
            shell.invalidate_layout();
            shell.request_redraw();
            shell.capture_event();
            return;
        }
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

use super::GridCellClick;
use iced::widget::canvas;

pub(super) struct CellClicks {
    pub page_index: usize,
    pub dimensions: [f32; 2],
    pub grid: std::sync::Arc<crate::layout::SheetPreviewGrid>,
}

impl CellClicks {
    fn cell(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<(u32, u32)> {
        let p = cursor.position_in(bounds)?;
        self.grid.cell_at(
            p.x * self.dimensions[0] / bounds.width,
            p.y * self.dimensions[1] / bounds.height,
        )
    }
}

impl canvas::Program<Message> for CellClicks {
    type State = Option<(usize, GridCellClick)>;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if !matches!(
            event,
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            return None;
        }
        let previous = state.take();
        let cell = self.cell(bounds, cursor)?;
        let click = GridCellClick {
            cell,
            position: cursor.position()?,
            time: std::time::Instant::now(),
            edit_on_release: false,
        };
        if previous.is_some_and(|(page, before)| page == self.page_index && click.follows(before)) {
            return Some(
                canvas::Action::publish(Message::PreviewCell(self.page_index, cell.0, cell.1))
                    .and_capture(),
            );
        }
        *state = Some((self.page_index, click));
        None
    }

    fn draw(
        &self,
        _: &Self::State,
        _: &Renderer,
        _: &Theme,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        Vec::new()
    }

    fn mouse_interaction(
        &self,
        _: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.cell(bounds, cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}
