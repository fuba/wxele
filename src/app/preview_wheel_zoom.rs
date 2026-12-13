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

use super::{GridCellClick, PageMargins};
use iced::{Point, Color};

#[derive(Default)]
pub(super) struct PreviewPointer {
    click: Option<(usize, GridCellClick)>,
    drag: Option<MarginDrag>,
}

#[derive(Clone, Copy)]
struct MarginDrag {
    page: usize,
    side: usize,
    start: Point,
    original: PageMargins,
}

fn lines(m: PageMargins, page: [f32; 2], size: Size) -> [f32; 4] {
    [
        size.width * m.left / page[0],
        size.width * (1. - m.right / page[0]),
        size.height * m.top / page[1],
        size.height * (1. - m.bottom / page[1]),
    ]
}

impl MarginDrag {
    fn moved(self, p: Point, size: Size, page: [f32; 2]) -> Option<(PageMargins, f32)> {
        let mut m = self.original;
        let dx = (p.x - self.start.x) * page[0] / size.width;
        let dy = (p.y - self.start.y) * page[1] / size.height;
        let (value, delta) = match self.side {
            0 => (&mut m.left, dx),
            1 => (&mut m.right, -dx),
            2 => (&mut m.top, dy),
            _ => (&mut m.bottom, -dy),
        };
        if delta.abs() < 0.1 || !delta.is_finite() {
            return None;
        }
        let mm = ((*value + delta).max(0.) * 254. / 72.).round() / 10.;
        *value = mm * 72. / 25.4;
        Some((m, mm))
    }
}

use iced::widget::canvas;

pub(super) struct CellClicks {
    pub page_index: usize,
    pub dimensions: [f32; 2],
    pub guides: Option<PageMargins>,
    pub grid: std::sync::Arc<crate::layout::SheetPreviewGrid>,
}

impl CellClicks {
    fn hit(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<usize> {
        let p = cursor.position_in(bounds)?;
        lines(self.guides?, self.dimensions, bounds.size()).into_iter()
            .enumerate()
            .map(|(i, v)| (i, (v - if i < 2 { p.x } else { p.y }).abs()))
            .filter(|(_, distance)| *distance <= 4.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn cell(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<(u32, u32)> {
        let p = cursor.position_in(bounds)?;
        self.grid.cell_at(
            p.x * self.dimensions[0] / bounds.width,
            p.y * self.dimensions[1] / bounds.height,
        )
    }
}

impl canvas::Program<Message> for CellClicks {
    type State = PreviewPointer;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if let Some(drag) = state.drag {
            if drag.page != self.page_index || self.guides != Some(drag.original) {
                state.drag = None;
            } else {
                match event {
                    canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                        state.drag = None;
                        let moved = cursor.position_in(bounds)
                            .and_then(|p| drag.moved(p, bounds.size(), self.dimensions));
                        return Some(match moved {
                            Some((m, _)) => canvas::Action::publish(
                                Message::MovePreviewMargin(drag.page, drag.original, m)
                            ).and_capture(),
                            None => canvas::Action::request_redraw().and_capture(),
                        });
                    }
                    canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                        return Some(canvas::Action::request_redraw().and_capture());
                    }
                    canvas::Event::Mouse(mouse::Event::ButtonPressed(_)) => state.drag = None,
                    _ => return None,
                }
            }
        }
        if !matches!(
            event,
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            return None;
        }
        let previous = state.click.take();
        if let Some(side) = self.hit(bounds, cursor) {
            state.drag = Some(MarginDrag {
                page: self.page_index,
                side,
                start: cursor.position_in(bounds)?,
                original: self.guides?,
            });
            return Some(canvas::Action::request_redraw().and_capture());
        }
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
        state.click = Some((self.page_index, click));
        None
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let Some(mut m) = self.guides else { return vec![] };
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let color = Color::from_rgb8(0, 111, 170);
        let mut active = None;
        if let Some(drag) = state.drag
            && drag.page == self.page_index && drag.original == m
            && let Some(p) = cursor.position_in(bounds)
            && let Some((updated, mm)) = drag.moved(p, bounds.size(), self.dimensions)
        {
            m = updated;
            active = Some(drag.side);
            let x = (p.x + 10.).min((bounds.width - 90.).max(0.));
            let y = (p.y - 30.).max(0.);
            frame.fill_rectangle(Point::new(x, y), Size::new(88., 22.), color);
            frame.fill_text(canvas::Text {
                content: format!("{mm:.1} mm"),
                position: Point::new(x + 5., y + 3.),
                size: 13.into(),
                color: Color::WHITE,
                ..Default::default()
            });
        }
        for (side, v) in lines(m, self.dimensions, bounds.size()).into_iter().enumerate() {
            let width = if active == Some(side) { 2. } else { 1. };
            let length = if side < 2 { bounds.height } else { bounds.width };
            let across = if side < 2 { bounds.width } else { bounds.height };
            let v = v.floor().clamp(0., (across - width).max(0.));
            let mut offset = 0.;
            while offset < length {
                let dash = (length - offset).min(5.);
                if side < 2 {
                    frame.fill_rectangle(Point::new(v, offset), Size::new(width, dash), color);
                } else {
                    frame.fill_rectangle(Point::new(offset, v), Size::new(dash, width), color);
                }
                offset += 8.;
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if let Some(side) = state.drag.filter(|d| d.page == self.page_index && self.guides == Some(d.original))
            .map(|d| d.side).or_else(|| self.hit(bounds, cursor))
        {
            return if side < 2 {
                mouse::Interaction::ResizingHorizontally
            } else {
                mouse::Interaction::ResizingVertically
            };
        }
        if self.cell(bounds, cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[test]
fn margin_drags_respect_scale_direction_and_the_grab_offset() {
    let original = PageMargins {
        left: 36., right: 36., top: 36., bottom: 36., header: 10., footer: 20.,
    };
    let page = [612., 792.];
    for scale in [0.5, 1., 2.] {
        let size = Size::new(page[0] * scale, page[1] * scale);
        let initial = lines(original, page, size);
        for side in 0..4 {
            let start = Point::new(100., 150.);
            let drag = MarginDrag { page: 0, side, start, original };
            assert!(drag.moved(start, size, page).is_none());
            let distance = 36. * scale;
            let end = Point::new(start.x + distance, start.y + distance);
            let (updated, mm) = drag.moved(end, size, page).unwrap();
            assert_eq!(mm, if side % 2 == 0 { 25.4 } else { 0. });
            assert_eq!((updated.header, updated.footer), (10., 20.));
            let mut expected = initial;
            expected[side] += distance;
            for (a, b) in lines(updated, page, size).into_iter().zip(expected) {
                assert!((a - b).abs() < 0.001);
            }
        }
    }
}
