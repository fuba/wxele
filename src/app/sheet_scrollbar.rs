use super::*;
use crate::sheet_edit::Axis;

pub(super) const THICKNESS: f32 = 11.;

pub(super) struct SheetScrollbar<'a> {
    pub axis: Axis,
    pub offset: u32,
    pub maximum: u32,
    pub reversed: bool,
    pub page: &'a std::cell::Cell<(i32, i32)>,
}

#[derive(Default)]
pub(super) struct ScrollbarState {
    grab: Option<f32>,
    track: Option<TrackHold>,
    wheel: ui_runtime::GridWheelState,
}

struct TrackHold {
    direction: i32,
    deadline: iced::time::Instant,
    previous_offset: u32,
}

impl SheetScrollbar<'_> {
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

    fn page_message(&self, direction: i32) -> Message {
        let (rows, columns) = self.page.get();
        match self.axis {
            Axis::Row => Message::Scroll(rows * direction, 0),
            Axis::Column => Message::Scroll(0, columns * direction),
        }
    }
}

impl canvas::Program<Message> for SheetScrollbar<'_> {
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
        let track_direction = || {
            let point = cursor.position_in(bounds)?;
            let (start, size, _) = self.thumb(bounds);
            Some(ui_runtime::sheet_scroll_track(
                self.coordinate(point),
                start,
                size,
                self.reversed,
            ))
        };
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let point = cursor.position_in(bounds)?;
                let position = self.coordinate(point);
                let (start, size, _) = self.thumb(bounds);
                let direction =
                    ui_runtime::sheet_scroll_track(position, start, size, self.reversed);
                if direction == 0 {
                    state.track = None;
                    state.grab = Some(position - start);
                    return Some(canvas::Action::request_redraw().and_capture());
                }
                state.grab = None;
                state.track = Some(TrackHold {
                    direction,
                    deadline: iced::time::Instant::now() + iced::time::Duration::from_millis(350),
                    previous_offset: self.offset,
                });
                Some(canvas::Action::publish(self.page_message(direction)).and_capture())
            }
            canvas::Event::Window(iced::window::Event::RedrawRequested(now)) => {
                let track = state.track.as_mut()?;
                if track_direction() != Some(track.direction) {
                    state.track = None;
                    return None;
                }
                if *now < track.deadline {
                    return Some(canvas::Action::request_redraw_at(track.deadline));
                }
                if self.offset == track.previous_offset {
                    state.track = None;
                    return None;
                }
                track.previous_offset = self.offset;
                track.deadline = *now + iced::time::Duration::from_millis(85);
                Some(canvas::Action::publish(self.page_message(track.direction)))
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if state.track.is_some() => {
                if state.track.as_ref().map(|track| track.direction) != track_direction() {
                    state.track = None;
                }
                Some(canvas::Action::capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let anchor = state.grab?;
                let (_, _, travel) = self.thumb(bounds);
                Some(seek(self.coordinate(local(*position)), anchor, travel))
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | canvas::Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                let active = state.grab.take().is_some() | state.track.take().is_some();
                active.then(|| canvas::Action::request_redraw().and_capture())
            }
            canvas::Event::Mouse(mouse::Event::WheelScrolled { delta })
                if cursor.is_over(bounds) =>
            {
                if state.grab.is_some() || state.track.is_some() {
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
                let active = state.grab.take().is_some() | state.track.take().is_some();
                active.then(canvas::Action::request_redraw)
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

#[test]
fn scrollbar_track_pages_without_grabbing_the_thumb() {
    let page = std::cell::Cell::new((17, 8));
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(200., 200.));
    let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    for (axis, reversed, point, expected) in [
        (Axis::Row, false, Point::new(5., 190.), (17, 0)),
        (Axis::Column, false, Point::new(190., 5.), (0, 8)),
        (Axis::Column, true, Point::new(190., 5.), (0, -8)),
        (Axis::Column, true, Point::new(5., 5.), (0, 8)),
    ] {
        let bar = SheetScrollbar {
            axis,
            offset: 25,
            maximum: 100,
            reversed,
            page: &page,
        };
        let mut state = ScrollbarState::default();
        let (message, _, status) = canvas::Program::update(
            &bar,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(point),
        )
        .unwrap()
        .into_inner();
        assert!(
            matches!(message, Some(Message::Scroll(rows, columns)) if (rows, columns) == expected)
        );
        assert_eq!(status, iced::event::Status::Captured);
        assert!(state.grab.is_none());

        let (start, size, _) = bar.thumb(bounds);
        let coord = start + size / 2.;
        let point = match axis {
            Axis::Row => Point::new(5., coord),
            Axis::Column => Point::new(coord, 5.),
        };
        let message = canvas::Program::update(
            &bar,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(point),
        )
        .unwrap()
        .into_inner()
        .0;
        assert!(message.is_none());
        assert!(state.grab.is_some());
    }
}

#[test]
fn scrollbar_track_hold_repeats_toward_the_pointer_then_stops() {
    let page = std::cell::Cell::new((17, 8));
    let mut bar = SheetScrollbar {
        axis: Axis::Row,
        offset: 25,
        maximum: 100,
        reversed: false,
        page: &page,
    };
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(11., 200.));
    let cursor = mouse::Cursor::Available(Point::new(5., 110.));
    let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let release = canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    let mut state = ScrollbarState::default();
    let send = |bar: &SheetScrollbar<'_>, event, state: &mut ScrollbarState| {
        let action = canvas::Program::update(bar, state, &event, bounds, cursor);
        action.and_then(|action| action.into_inner().0)
    };
    assert!(matches!(
        send(&bar, press.clone(), &mut state),
        Some(Message::Scroll(17, 0))
    ));
    let deadline = state.track.as_ref().unwrap().deadline;
    let redraw = |time| canvas::Event::Window(iced::window::Event::RedrawRequested(time));
    bar.offset = 42;
    assert!(
        send(
            &bar,
            redraw(deadline - iced::time::Duration::from_millis(1)),
            &mut state
        )
        .is_none()
    );
    assert!(matches!(
        send(&bar, redraw(deadline), &mut state),
        Some(Message::Scroll(17, 0))
    ));
    let next = state.track.as_ref().unwrap().deadline;
    bar.offset = 59;
    assert!(send(&bar, redraw(next), &mut state).is_none());
    assert!(state.track.is_none());

    bar.offset = 25;
    send(&bar, press.clone(), &mut state);
    let due = state.track.as_ref().unwrap().deadline;
    assert!(send(&bar, redraw(due), &mut state).is_none());
    assert!(
        state.track.is_none(),
        "stop if scrolling was rejected or reached the limit"
    );

    send(&bar, press, &mut state);
    let due = state.track.as_ref().unwrap().deadline;
    send(&bar, release, &mut state);
    bar.offset = 42;
    assert!(send(&bar, redraw(due), &mut state).is_none());
    assert!(state.track.is_none());
}
