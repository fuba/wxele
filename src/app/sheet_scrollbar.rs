use super::*;
use crate::sheet_edit::Axis;

pub(super) const THICKNESS: f32 = 11.;

pub(super) struct SheetScrollbar<'a> {
    pub sheet_identity: (&'a str, &'a str),
    pub axis: Axis,
    pub offset: u32,
    pub maximum: u32,
    pub reversed: bool,
    pub page: &'a std::cell::Cell<(i32, i32)>,
    pub row_order: Option<(std::rc::Rc<[u32]>, usize)>,
}

#[derive(Default)]
pub(super) struct ScrollbarState {
    sheet_identity: Option<(String, String)>,
    grab: Option<ThumbGrab>,
    track: Option<TrackHold>,
    wheel: ui_runtime::GridWheelState,
    zoom_down: bool,
    pending_pointer: Option<Point>,
}

#[derive(Clone, Copy)]
struct ThumbGrab {
    anchor: f32,
    pressed_at: f32,
    pressed_offset: u32,
    maximum: u32,
    // Several moves may queue messages before the view's offset is updated.
    last_offset: u32,
}

struct TrackHold {
    direction: i32,
    deadline: iced::time::Instant,
    previous_offset: u32,
}

impl SheetScrollbar<'_> {
    fn scrollable(&self) -> bool {
        self.maximum != 0 || self.row_order.is_none()
    }

    fn coordinate(&self, point: Point) -> f32 {
        match self.axis {
            Axis::Row => point.y,
            Axis::Column => point.x,
        }
    }

    fn thumb(&self, bounds: Rectangle, maximum: u32) -> (f32, f32, f32) {
        let length = match self.axis {
            Axis::Row => bounds.height,
            Axis::Column => bounds.width,
        };
        if maximum == 0 && self.row_order.is_some() {
            return (0., length, 0.);
        }
        let (start, size) =
            ui_runtime::sheet_scroll_thumb(self.offset, maximum, length, self.reversed);
        (start, size, length - size)
    }

    fn displayed_thumb(&self, bounds: Rectangle, state: &ScrollbarState) -> (f32, f32, f32) {
        let maximum = state
            .grab
            .filter(|_| self.scrollable())
            .map_or(self.maximum, |grab| grab.maximum);
        self.thumb(bounds, maximum)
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
        let (workbook, sheet) = self.sheet_identity;
        if state
            .sheet_identity
            .as_ref()
            .is_none_or(|(id, name)| id != workbook || name != sheet)
        {
            *state = ScrollbarState {
                sheet_identity: Some((workbook.to_owned(), sheet.to_owned())),
                zoom_down: state.zoom_down,
                ..ScrollbarState::default()
            };
        }
        if !self.scrollable() {
            state.grab = None;
            state.track = None;
        }
        let cursor = canvas_event_cursor(
            event,
            cursor,
            bounds,
            state.grab.is_some() || state.track.is_some(),
            &mut state.pending_pointer,
        );
        let local = |point: Point| Point::new(point.x - bounds.x, point.y - bounds.y);
        let seek = |coordinate: f32, grab: &mut ThumbGrab| {
            let (_, _, travel) = self.thumb(bounds, grab.maximum);
            let offset = if coordinate == grab.pressed_at {
                grab.pressed_offset
            } else {
                ui_runtime::sheet_scroll_seek(
                    coordinate,
                    grab.anchor,
                    travel,
                    grab.maximum,
                    self.reversed,
                )
            };
            if grab.last_offset == offset || travel <= 0. {
                canvas::Action::request_redraw()
            } else {
                let row_offset = self.row_order.as_ref().and_then(|(rows, first)| {
                    rows.get(first + offset as usize).map(|&row| row - 1)
                });
                match (&self.row_order, row_offset) {
                    (Some(_), None) => canvas::Action::capture(),
                    (_, row) => {
                        grab.last_offset = offset;
                        canvas::Action::publish(Message::ScrollSheetTo(
                            self.axis,
                            row.unwrap_or(offset),
                        ))
                    }
                }
            }
            .and_capture()
        };
        let track_direction = || {
            let point = cursor.position_in(bounds)?;
            let (start, size, _) = self.thumb(bounds, self.maximum);
            Some(ui_runtime::sheet_scroll_track(
                self.coordinate(point),
                start,
                size,
                self.reversed,
            ))
        };
        match event {
            canvas::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                let zoom_down = modifiers.control() || modifiers.command();
                if state.zoom_down != zoom_down {
                    state.zoom_down = zoom_down;
                    state.wheel = Default::default();
                }
                None
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let point = cursor.position_in(bounds)?;
                if !self.scrollable() {
                    return Some(canvas::Action::capture());
                }
                let position = self.coordinate(point);
                let (start, size, _) = self.thumb(bounds, self.maximum);
                let direction =
                    ui_runtime::sheet_scroll_track(position, start, size, self.reversed);
                if direction == 0 {
                    state.track = None;
                    // Scrolling can grow the sheet's reachable range on the
                    // next view. Keep the pressed thumb's scale until release.
                    state.grab = Some(ThumbGrab {
                        anchor: position - start,
                        pressed_at: position,
                        pressed_offset: self.offset,
                        maximum: self.maximum,
                        last_offset: self.offset,
                    });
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
                if !cursor.is_over(bounds) {
                    state.wheel = Default::default();
                }
                let grab = state.grab.as_mut()?;
                let coordinate = self.coordinate(local(*position));
                Some(seek(coordinate, grab))
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let active_track = state.track.take().is_some();
                if let Some(mut grab) = state.grab.take() {
                    if let Some(point) = cursor.position() {
                        return Some(seek(self.coordinate(local(point)), &mut grab));
                    }
                    return Some(canvas::Action::request_redraw().and_capture());
                }
                active_track.then(|| canvas::Action::request_redraw().and_capture())
            }
            canvas::Event::Keyboard(keyboard::Event::KeyPressed {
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
                if state.zoom_down {
                    let [_, steps] = ui_runtime::grid_wheel_axes(
                        *delta,
                        &mut state.wheel,
                        ui_runtime::GridWheelMode::Zoom,
                        self.reversed,
                    );
                    return Some(if steps == 0 {
                        canvas::Action::capture()
                    } else {
                        canvas::Action::publish(Message::StepUiScale(steps.saturating_neg()))
                            .and_capture()
                    });
                }
                let mode = match self.axis {
                    Axis::Row => ui_runtime::GridWheelMode::RowScrollbar,
                    Axis::Column => ui_runtime::GridWheelMode::ColumnScrollbar,
                };
                let [columns, rows] =
                    ui_runtime::grid_wheel_axes(*delta, &mut state.wheel, mode, self.reversed);
                Some(if (rows, columns) == (0, 0) {
                    canvas::Action::capture()
                } else {
                    canvas::Action::publish(Message::Scroll(rows, columns)).and_capture()
                })
            }
            canvas::Event::Mouse(mouse::Event::CursorLeft)
            | canvas::Event::Window(iced::window::Event::Unfocused) => {
                if matches!(event, canvas::Event::Window(_)) {
                    state.zoom_down = false;
                }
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
        let (start, size, _) = self.displayed_thumb(bounds, state);
        let (point, size) = match self.axis {
            Axis::Row => (Point::new(2., start), iced::Size::new(THICKNESS - 4., size)),
            Axis::Column => (Point::new(start, 2.), iced::Size::new(size, THICKNESS - 4.)),
        };
        let color = if !self.scrollable() {
            Color::from_rgb8(211, 223, 217)
        } else if state.grab.is_some() || cursor.is_over(bounds) {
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
        if !self.scrollable() {
            mouse::Interaction::default()
        } else if state.grab.is_some() {
            mouse::Interaction::Grabbing
        } else if let Some(point) = cursor.position_in(bounds) {
            let (start, size, _) = self.displayed_thumb(bounds, state);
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
fn scrollbar_control_wheel_zooms_on_both_axes_and_resets_on_focus_loss() {
    let page = std::cell::Cell::new((10, 10));
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(100., 100.));
    let cursor = mouse::Cursor::Available(Point::new(5., 5.));
    for (axis, reversed) in [(Axis::Row, false), (Axis::Column, true)] {
        let bar = SheetScrollbar {
            sheet_identity: ("book", "sheet"),
            axis,
            offset: 25,
            maximum: 100,
            reversed,
            page: &page,
            row_order: None,
        };
        let mut state = ScrollbarState::default();
        let mut send_at = |event, cursor| {
            canvas::Program::update(&bar, &mut state, &event, bounds, cursor)
                .and_then(|action| action.into_inner().0)
        };
        let mut send = |event| send_at(event, cursor);
        let wheel = |x, y| {
            canvas::Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x, y },
            })
        };
        for modifier in [keyboard::Modifiers::CTRL, keyboard::Modifiers::COMMAND] {
            send(canvas::Event::Keyboard(keyboard::Event::ModifiersChanged(
                modifier,
            )));
            assert!(send(wheel(80., 0.)).is_none());
            assert!(send(wheel(0., 20.)).is_none());
            assert!(matches!(
                send(wheel(0., 20.)),
                Some(Message::StepUiScale(1))
            ));
        }
        send(canvas::Event::Window(iced::window::Event::Unfocused));
        let expected = match axis {
            Axis::Row => (-3, 0),
            Axis::Column => (0, -1),
        };
        assert!(matches!(
            send(wheel(0., if axis == Axis::Column { 32. } else { 30. })),
            Some(Message::Scroll(rows, columns)) if (rows, columns) == expected
        ));
        assert!(send(wheel(16., 0.)).is_none());
        let second = send(wheel(16., 0.));
        match axis {
            Axis::Row => assert!(second.is_none()),
            Axis::Column => assert!(matches!(second, Some(Message::Scroll(0, 1)))),
        }
        send(canvas::Event::Keyboard(keyboard::Event::ModifiersChanged(
            keyboard::Modifiers::CTRL,
        )));
        assert!(send(wheel(0., 20.)).is_none());
        let outside = Point::new(101., 101.);
        for position in [outside, cursor.position().unwrap()] {
            send_at(
                canvas::Event::Mouse(mouse::Event::CursorMoved { position }),
                mouse::Cursor::Available(position),
            );
        }
        assert!(send_at(wheel(0., 20.), cursor).is_none());
        assert!(matches!(
            send_at(wheel(0., 20.), cursor),
            Some(Message::StepUiScale(1))
        ));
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
            sheet_identity: ("book", "sheet"),
            axis,
            offset: 25,
            maximum: 100,
            reversed,
            page: &page,
            row_order: None,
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

        let (start, size, _) = bar.displayed_thumb(bounds, &state);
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
fn scrollbar_grab_uses_the_original_scale_when_the_range_grows() {
    let page = std::cell::Cell::new((17, 8));
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(200., 11.));
    for reversed in [false, true] {
        let mut bar = SheetScrollbar {
            sheet_identity: ("book", "sheet"),
            axis: Axis::Column,
            offset: 25,
            maximum: 100,
            reversed,
            page: &page,
            row_order: None,
        };
        let mut state = ScrollbarState::default();
        let (start, _, travel) = bar.displayed_thumb(bounds, &state);
        let pointer = Point::new(start + 10., 5.);
        let moved = Point::new(if reversed { 10. } else { travel + 10. }, 5.);
        let cursor = mouse::Cursor::Available(moved);
        let approach = canvas::Event::Mouse(mouse::Event::CursorMoved { position: pointer });
        let _ = canvas::Program::update(&bar, &mut state, &approach, bounds, cursor);
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let _ = canvas::Program::update(&bar, &mut state, &press, bounds, cursor);
        assert!(state.grab.is_some());
        let motion = canvas::Event::Mouse(mouse::Event::CursorMoved { position: moved });
        let message = canvas::Program::update(&bar, &mut state, &motion, bounds, cursor)
            .unwrap()
            .into_inner()
            .0;
        assert!(matches!(
            message,
            Some(Message::ScrollSheetTo(Axis::Column, 100))
        ));
        // The view still reports offset 25. Returning to that position must
        // publish a new offset after the move to 100 already queued above.
        let back = canvas::Event::Mouse(mouse::Event::CursorMoved { position: pointer });
        let message = canvas::Program::update(&bar, &mut state, &back, bounds, cursor)
            .and_then(|action| action.into_inner().0);
        assert!(matches!(
            message,
            Some(Message::ScrollSheetTo(Axis::Column, 25))
        ));
        let _ = canvas::Program::update(&bar, &mut state, &motion, bounds, cursor);

        bar.offset = 100;
        bar.maximum = 127;
        let start = bar.displayed_thumb(bounds, &state).0;
        assert_eq!(start + 10., moved.x);
        let message = canvas::Program::update(&bar, &mut state, &motion, bounds, cursor)
            .unwrap()
            .into_inner()
            .0;
        assert!(
            message.is_none(),
            "a stationary pointer must not scroll again"
        );
        let release = canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let _ = canvas::Program::update(&bar, &mut state, &release, bounds, cursor);
        assert_ne!(bar.displayed_thumb(bounds, &state).0, start);
        let pointer = Point::new(bar.displayed_thumb(bounds, &state).0 + 4., 5.);
        let approach = canvas::Event::Mouse(mouse::Event::CursorMoved { position: pointer });
        let _ = canvas::Program::update(
            &bar, &mut state, &approach, bounds, mouse::Cursor::Available(pointer),
        );
        let _ = canvas::Program::update(
            &bar,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(pointer),
        );
        assert!(state.grab.is_some());
        let end = Point::new(if reversed { bounds.width } else { 0. }, 5.);
        let end_cursor = mouse::Cursor::Available(end);
        let motion = canvas::Event::Mouse(mouse::Event::CursorMoved { position: end });
        let message = canvas::Program::update(&bar, &mut state, &motion, bounds, end_cursor)
            .and_then(|action| action.into_inner().0);
        assert!(matches!(message, Some(Message::ScrollSheetTo(Axis::Column, 0))));
        assert!(canvas::Program::update(
            &bar,
            &mut state,
            &release,
            bounds,
            end_cursor,
        )
        .and_then(|action| action.into_inner().0)
        .is_none());
        let _ = canvas::Program::update(
            &bar, &mut state, &approach, bounds, mouse::Cursor::Available(pointer),
        );
        let _ = canvas::Program::update(
            &bar,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(pointer),
        );
        assert!(state.grab.is_some());
        bar.sheet_identity = ("book", "other sheet");
        assert!(canvas::Program::update(&bar, &mut state, &motion, bounds, cursor).is_none());
        assert!(state.grab.is_none());
    }
}

#[test]
fn filtered_scrollbar_drags_by_matching_row_position() {
    let page = std::cell::Cell::new((1, 8));
    let mut sheet = Sheet::new("検索結果");
    sheet.default_row_height = 15.;
    let rows: std::rc::Rc<[u32]> = std::rc::Rc::from([1, 5, 100, 1000, 2000, 3000]);
    let (offset, maximum, first) = indexed_scrollbar_position(&sheet, &rows, 1, 4, 45.);
    assert_eq!((offset, maximum, first), (0, 3, 1));
    assert_eq!(
        indexed_scrollbar_position(&sheet, &rows, 1, 999, 45.),
        (2, 3, 1)
    );
    let mut bar = SheetScrollbar {
        sheet_identity: ("book", "sheet"),
        axis: Axis::Row,
        offset,
        maximum,
        reversed: false,
        page: &page,
        row_order: Some((rows, first)),
    };
    let bounds = Rectangle::new(Point::ORIGIN, iced::Size::new(11., 200.));
    let mut state = ScrollbarState::default();
    let start = mouse::Cursor::Available(Point::new(5., 10.));
    let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let _ = canvas::Program::update(&bar, &mut state, &press, bounds, start);
    let (_, _, travel) = bar.displayed_thumb(bounds, &state);
    let position = Point::new(5., 10. + travel / 3.);
    let movement = canvas::Event::Mouse(mouse::Event::CursorMoved { position });
    let message = canvas::Program::update(
        &bar,
        &mut state,
        &movement,
        bounds,
        mouse::Cursor::Available(position),
    )
    .unwrap()
    .into_inner()
    .0;
    assert!(matches!(
        message,
        Some(Message::ScrollSheetTo(Axis::Row, 99))
    ));
    bar.maximum = 0;
    assert_eq!(bar.displayed_thumb(bounds, &state), (0., bounds.height, 0.));
    assert_eq!(
        canvas::Program::mouse_interaction(&bar, &state, bounds, start),
        mouse::Interaction::default()
    );
    let release = canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert!(
        canvas::Program::update(&bar, &mut state, &release, bounds, start).is_none()
    );
    assert!(state.grab.is_none());
}

#[test]
fn scrollbar_track_hold_repeats_toward_the_pointer_then_stops() {
    let page = std::cell::Cell::new((17, 8));
    let mut bar = SheetScrollbar {
        sheet_identity: ("book", "sheet"),
        axis: Axis::Row,
        offset: 25,
        maximum: 100,
        reversed: false,
        page: &page,
        row_order: None,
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

    send(&bar, press.clone(), &mut state);
    let due = state.track.as_ref().unwrap().deadline;
    send(&bar, release, &mut state);
    bar.offset = 42;
    assert!(send(&bar, redraw(due), &mut state).is_none());
    assert!(state.track.is_none());

    bar.offset = 25;
    assert!(matches!(
        send(&bar, press, &mut state),
        Some(Message::Scroll(17, 0))
    ));
    let due = state.track.as_ref().unwrap().deadline;
    bar.offset = 42;
    bar.sheet_identity = ("other book", "sheet");
    assert!(send(&bar, redraw(due), &mut state).is_none());
    assert!(state.track.is_none());
}
