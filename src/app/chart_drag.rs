use super::*;

#[derive(Clone, Copy)]
pub(super) struct ChartDrag {
    pub index: usize,
    // Physical edges: -1 = left/top, +1 = right/bottom, [0, 0] = move.
    pub edges: [i8; 2],
    pub start: Point,
    pub current: Point,
}

impl ChartDrag {
    pub fn target(&self, sheet: &Sheet, limits: (u32, u32)) -> Option<DrawingAnchor> {
        let delta = self.current - self.start;
        if delta.x.hypot(delta.y) < 4. {
            return None;
        }
        let anchor = sheet.charts.get(self.index)?.placement(sheet, self.index);
        let [x, y, w, h] = anchor.bounds(sheet)?;
        // Grid coordinates are logical pixels. Worksheet drawing units are points.
        let rtl = sheet.right_to_left;
        let horizontal = if rtl { -self.edges[0] } else { self.edges[0] };
        let dx = delta.x * if rtl { -0.75 } else { 0.75 };
        let dy = delta.y * 0.75;
        let (left, top, width, height) = if self.edges == [0, 0] {
            ((x + dx).max(0.), (y + dy).max(0.), w, h)
        } else {
            let (left, width) = resize_axis(x, w, horizontal, dx, 64.);
            let (top, height) = resize_axis(y, h, self.edges[1], dy, 72.);
            (left, top, width, height)
        };
        if [left, top, width, height] == [x, y, w, h]
            || left + width > sheet.column_x(limits.1 + 1)
            || top + height > sheet.row_y(limits.0 + 1)
        {
            return None;
        }
        let (w, h) = (width, height);
        let point = |x, y| {
            let (row, column) = sheet.drawing_extent([x, y, 0.001, 0.001]);
            AnchorPoint {
                row,
                column,
                x_offset: x - sheet.column_x(column),
                y_offset: y - sheet.row_y(row),
            }
        };
        Some(match anchor {
            DrawingAnchor::TwoCell { .. } => DrawingAnchor::TwoCell {
                from: point(left, top),
                to: point(left + w, top + h),
            },
            DrawingAnchor::OneCell { .. } => DrawingAnchor::OneCell {
                from: point(left, top),
                width: w,
                height: h,
            },
            DrawingAnchor::Absolute { .. } => DrawingAnchor::Absolute {
                x: left,
                y: top,
                width: w,
                height: h,
            },
        })
    }
}

// Keep the opposite edge fixed. Out-of-range imported sizes may move toward
// the supported range without jumping on the first pointer movement.
fn resize_axis(origin: f32, size: f32, edge: i8, delta: f32, min: f32) -> (f32, f32) {
    let lower = min.min(size);
    let upper = 10000_f32.max(size);
    match edge {
        -1 => {
            let new_size = (size - delta).clamp(lower, upper).min(origin + size);
            ((origin + size - new_size).max(0.), new_size)
        }
        1 => (origin, (size + delta).clamp(lower, upper)),
        _ => (origin, size),
    }
}

pub(super) fn interaction(edges: [i8; 2]) -> mouse::Interaction {
    match edges {
        [0, 0] => mouse::Interaction::Grabbing,
        [0, _] => mouse::Interaction::ResizingVertically,
        [_, 0] => mouse::Interaction::ResizingHorizontally,
        [x, y] if x == y => mouse::Interaction::ResizingDiagonallyDown,
        _ => mouse::Interaction::ResizingDiagonallyUp,
    }
}

impl Grid<'_> {
    pub(super) fn chart_handles(&self, viewport: iced::Size) -> Option<[(Point, [i8; 2]); 8]> {
        if !self.resize_enabled || self.selected_group.is_some() || self.formula_picking {
            return None;
        }
        let index = self.selected_chart?;
        let rect = self.chart_rect(index, viewport.width)?;
        let clip = self.drawing_clip(GridDrawing::Chart(index), viewport)?;
        let center = rect.center();
        let mut handles = [(Point::ORIGIN, [0, 0]); 8];
        for (slot, [x, y]) in handles.iter_mut().zip([
            [-1, -1],
            [0, -1],
            [1, -1],
            [-1, 0],
            [1, 0],
            [-1, 1],
            [0, 1],
            [1, 1],
        ]) {
            let pt = Point::new(
                center.x + f32::from(x) * rect.width / 2.,
                center.y + f32::from(y) * rect.height / 2.,
            );
            if clip.contains(pt) {
                *slot = (pt, [x, y]);
            }
        }
        Some(handles)
    }

    pub(super) fn chart_edge(&self, point: Point, viewport: iced::Size) -> Option<[i8; 2]> {
        self.chart_handles(viewport)?
            .into_iter()
            .find_map(|(p, edge)| {
                (edge != [0, 0] && (p.x - point.x).abs() <= 6. && (p.y - point.y).abs() <= 6.)
                    .then_some(edge)
            })
    }
}

#[test]
fn resize_handles_fix_opposite_edges_for_both_sheet_directions() {
    for rtl in [false, true] {
        let mut sheet = Sheet::new("月報");
        sheet.right_to_left = rtl;
        let mut chart = Chart::new("売上", "棒", "A1:B2");
        chart.anchor = Some(DrawingAnchor::Absolute {
            x: 120.,
            y: 100.,
            width: 240.,
            height: 160.,
        });
        sheet.charts.push(chart);
        for x in -1..=1 {
            for y in -1..=1 {
                if [x, y] == [0, 0] {
                    continue;
                }
                let drag = ChartDrag {
                    index: 0,
                    start: Point::ORIGIN,
                    current: Point::new(40., 20.),
                    edges: [x, y],
                };
                let anchor = drag.target(&sheet, (65536, 256)).unwrap();
                let [left, top, width, height] = anchor.bounds(&sheet).unwrap();
                let physical_left = if rtl { 480. - left - width } else { left };
                assert_eq!(physical_left, if x == -1 { 150. } else { 120. });
                assert_eq!(physical_left + width, if x == 1 { 390. } else { 360. });
                assert_eq!(top, if y == -1 { 115. } else { 100. });
                assert_eq!(top + height, if y == 1 { 275. } else { 260. });
            }
        }
    }
}

#[test]
fn resizing_stops_at_sheet_origin_and_minimum_size() {
    assert_eq!(resize_axis(10., 100., -1, -40., 64.), (0., 110.));
    assert_eq!(resize_axis(10., 100., -1, 200., 64.), (46., 64.));
    assert_eq!(resize_axis(10., 100., 1, -100., 72.), (10., 72.));
    assert_eq!(resize_axis(10., 100., 1, 20000., 72.), (10., 10000.));
}
