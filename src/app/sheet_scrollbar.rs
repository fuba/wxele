use super::*;
use crate::sheet_edit::Axis;

pub(super) const THICKNESS: f32 = 11.;

pub(super) struct SheetScrollbar {
    pub axis: Axis,
    pub offset: u32,
    pub maximum: u32,
    pub reversed: bool,
}

#[derive(Default)]
pub(super) struct ScrollbarState {
    grab: Option<f32>,
    wheel: ui_runtime::GridWheelState,
}

impl SheetScrollbar {
    fn coordinate(&self, point: Point) -> f32 {
        match self.axis {
            Axis::Row => point.y,
            Axis::Column => point.x,
        }
    }

    fn thumb(&self, bounds: Rectangle) -> (f32, f32, f32) {
        let length = match self.axis {
            Axis::Row => bounds.height,
            Axis::Column => bounds.width,
        };
        let (start, size) =
            ui_runtime::sheet_scroll_thumb(self.offset, self.maximum, length, self.reversed);
        (start, size, length - size)
    }
}

impl canvas::Program<Message> for SheetScrollbar {
    type State = ScrollbarState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let local = |point: Point| Point::new(point.x - bounds.x, point.y - bounds.y);
        let seek = |coordinate: f32, grab: f32, travel: f32| {
            let offset = ui_runtime::sheet_scroll_seek(
                coordinate,
                grab,
                travel,
                self.maximum,
                self.reversed,
            );
            if self.offset == offset || travel <= 0. {
                canvas::Action::request_redraw()
            } else {
                canvas::Action::publish(Message::ScrollSheetTo(self.axis, offset))
            }
            .and_capture()
        };
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let point = cursor.position_in(bounds)?;
                let position = self.coordinate(point);
                let (start, size, travel) = self.thumb(bounds);
                let anchor = if (start..=start + size).contains(&position) {
                    position - start
                } else {
                    size / 2.
                };
                state.grab = Some(anchor);
                Some(seek(position, anchor, travel))
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let anchor = state.grab?;
                let (_, _, travel) = self.thumb(bounds);
                Some(seek(self.coordinate(local(*position)), anchor, travel))
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.grab.take()?;
                Some(canvas::Action::request_redraw().and_capture())
            }
            canvas::Event::Mouse(mouse::Event::WheelScrolled { delta })
                if cursor.is_over(bounds) =>
            {
                if state.grab.is_some() {
                    return Some(canvas::Action::capture());
                }
                let orient = |x: f32, y: f32| match self.axis {
                    Axis::Row => (0., y),
                    Axis::Column if x.abs() > y.abs() => (x, 0.),
                    Axis::Column => (if self.reversed { -y } else { y }, 0.),
                };
                let delta = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => {
                        let (x, y) = orient(x, y);
                        mouse::ScrollDelta::Lines { x, y }
                    }
                    mouse::ScrollDelta::Pixels { x, y } => {
                        let (x, y) = orient(x, y);
                        mouse::ScrollDelta::Pixels { x, y }
                    }
                };
                let [columns, rows] = ui_runtime::grid_wheel_axes(
                    delta,
                    &mut state.wheel,
                    ui_runtime::GridWheelMode::Scroll,
                    self.reversed,
                );
                Some(if (rows, columns) == (0, 0) {
                    canvas::Action::capture()
                } else {
                    canvas::Action::publish(Message::Scroll(rows, columns)).and_capture()
                })
            }
            canvas::Event::Mouse(mouse::Event::CursorLeft)
            | canvas::Event::Window(iced::window::Event::Unfocused) => {
                state.wheel = Default::default();
                state.grab.take()?;
                Some(canvas::Action::request_redraw())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(
            Point::ORIGIN,
            bounds.size(),
            Color::from_rgb8(239, 244, 242),
        );
        let (start, size, _) = self.thumb(bounds);
        let (point, size) = match self.axis {
            Axis::Row => (Point::new(2., start), iced::Size::new(THICKNESS - 4., size)),
            Axis::Column => (Point::new(start, 2.), iced::Size::new(size, THICKNESS - 4.)),
        };
        let color = if state.grab.is_some() || cursor.is_over(bounds) {
            Color::from_rgb8(93, 137, 121)
        } else {
            Color::from_rgb8(147, 174, 164)
        };
        frame.fill_rectangle(point, size, color);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.grab.is_some() {
            mouse::Interaction::Grabbing
        } else if let Some(point) = cursor.position_in(bounds) {
            let (start, size, _) = self.thumb(bounds);
            if (start..=start + size).contains(&self.coordinate(point)) {
                mouse::Interaction::Grab
            } else {
                mouse::Interaction::Pointer
            }
        } else {
            mouse::Interaction::default()
        }
    }
}
