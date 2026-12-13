use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragObject {
    Chart(usize),
    Picture(usize),
    Shape(usize),
}

impl DragObject {
    pub(super) fn selected(
        chart: Option<usize>,
        picture: Option<usize>,
        shape: Option<usize>,
    ) -> Option<Self> {
        match (chart, picture, shape) {
            (Some(i), None, None) => Some(Self::Chart(i)),
            (None, Some(i), None) => Some(Self::Picture(i)),
            (None, None, Some(i)) => Some(Self::Shape(i)),
            _ => None,
        }
    }

    pub(super) fn preview(self, sheet: &Sheet, bounds: [f32; 4]) -> [f32; 4] {
        match self {
            Self::Chart(_) => bounds,
            Self::Shape(i) => rotated_bounds(bounds, sheet.shapes[i].rotation),
            Self::Picture(i) => rotated_bounds(bounds, sheet.pictures[i].rotation),
        }
    }
}

fn rotated_bounds([x, y, w, h]: [f32; 4], rotation: f32) -> [f32; 4] {
    let (s, c) = layout::rotation_trig(rotation);
    let width = w * c.abs() + h * s.abs();
    let height = h * c.abs() + w * s.abs();
    [x + (w - width) / 2., y + (h - height) / 2., width, height]
}

#[derive(Clone, Copy, Debug)]
pub struct DrawingDrag {
    pub object: DragObject,
    // Physical edges: -1 = left/top, +1 = right/bottom, [0, 0] = move.
    pub edges: [i8; 2],
    pub start: Point,
    pub current: Point,
}

impl DrawingDrag {
    pub fn target(&self, sheet: &Sheet, limits: (u32, u32)) -> Option<DrawingAnchor> {
        let delta = self.current - self.start;
        if delta.x.hypot(delta.y) < 4. {
            return None;
        }
        let anchor = match self.object {
            DragObject::Chart(i) => sheet.charts.get(i)?.placement(sheet, i),
            DragObject::Picture(i) => sheet.pictures.get(i)?.anchor.clone(),
            DragObject::Shape(i) => sheet.shapes.get(i)?.anchor.clone(),
        };
        let [x, y, w, h] = anchor.bounds(sheet)?;
        // Grid coordinates are logical pixels. Worksheet drawing units are points.
        let rtl = sheet.right_to_left;
        let horizontal = if rtl { -self.edges[0] } else { self.edges[0] };
        let dx = delta.x * if rtl { -0.75 } else { 0.75 };
        let dy = delta.y * 0.75;
        let (left, top, width, height) = if self.edges == [0, 0] {
            ((x + dx).max(0.), (y + dy).max(0.), w, h)
        } else if let DragObject::Picture(i) | DragObject::Shape(i) = self.object {
            let picture = matches!(self.object, DragObject::Picture(_));
            let rotation = if picture {
                sheet.pictures[i].rotation
            } else {
                sheet.shapes[i].rotation
            };
            let [vx, vy, vw, vh] = rotated_bounds([x, y, w, h], rotation);
            if !rotation.is_finite() || w <= 0. || h <= 0. {
                return None;
            }
            let vertical = self.edges[1];
            if horizontal != 0 && vertical != 0 && (picture || rotation.rem_euclid(90.) != 0.) {
                // Project onto the displayed diagonal so a logo keeps its proportions.
                let sx = f32::from(horizontal);
                let sy = f32::from(vertical);
                let scale = 1. + (sx * dx * vw + sy * dy * vh) / (vw * vw + vh * vh);
                let scale = scale.clamp((1. / w.min(h)).min(1.), (10000. / w.max(h)).max(1.));
                let cx = x + w / 2. + sx * vw * (scale - 1.) / 2.;
                let cy = y + h / 2. + sy * vh * (scale - 1.) / 2.;
                (
                    cx - w * scale / 2.,
                    cy - h * scale / 2.,
                    w * scale,
                    h * scale,
                )
            } else {
                if rotation.rem_euclid(90.) != 0. {
                    return None;
                }
                let (left, width) = resize_axis(vx, vw, horizontal, dx, 1.);
                let (top, height) = resize_axis(vy, vh, vertical, dy, 1.);
                if rotation.rem_euclid(180.) == 0. {
                    (left, top, width, height)
                } else {
                    (
                        left + (width - height) / 2.,
                        top + (height - width) / 2.,
                        height,
                        width,
                    )
                }
            }
        } else {
            let (left, width) = resize_axis(x, w, horizontal, dx, 64.);
            let (top, height) = resize_axis(y, h, self.edges[1], dy, 72.);
            (left, top, width, height)
        };
        if ![left, top, width, height].into_iter().all(f32::is_finite)
            || left < 0.
            || top < 0.
            || [left, top, width, height] == [x, y, w, h]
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
    pub(super) fn selection_rect(&self, drawing: GridDrawing, viewport: f32) -> Option<Rectangle> {
        if let GridDrawing::Shape(i) = drawing {
            let shape = self.sheet.shapes.get(i)?;
            let anchor = shape.anchor.bounds(self.sheet)?;
            return Some(self.drawing_visual_rect(
                anchor,
                rotated_bounds(anchor, shape.rotation),
                viewport,
            ));
        }
        self.object_rect(drawing, viewport)
    }

    pub(super) fn drawing_handles(&self, viewport: iced::Size) -> Option<[(Point, [i8; 2]); 8]> {
        if !self.resize_enabled || self.selected_group.is_some() || self.formula_picking {
            return None;
        }
        let (drawing, corners_only) = match DragObject::selected(
            self.selected_chart,
            self.selected_picture,
            self.selected_shape,
        )? {
            DragObject::Chart(i) => (GridDrawing::Chart(i), false),
            DragObject::Shape(i) => (
                GridDrawing::Shape(i),
                self.sheet.shapes.get(i)?.rotation.rem_euclid(90.) != 0.,
            ),
            DragObject::Picture(i) => (
                GridDrawing::Picture(i),
                self.sheet.pictures.get(i)?.rotation.rem_euclid(90.) != 0.,
            ),
        };
        let rect = self.selection_rect(drawing, viewport.width)?;
        let clip = self.drawing_clip(drawing, viewport)?;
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
            if (corners_only || rect.width < 24. || rect.height < 24.) && (x == 0 || y == 0) {
                continue;
            }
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

    pub(super) fn drawing_edge(&self, point: Point, viewport: iced::Size) -> Option<[i8; 2]> {
        self.drawing_handles(viewport)?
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
                let drag = DrawingDrag {
                    object: DragObject::Chart(0),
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

#[test]
fn shape_resize_tracks_visual_corners_and_preserves_diagonal_proportions() {
    for rotation in [0., 45., 90., 180., 270.] {
        for rtl in [false, true] {
            let mut sheet = Sheet::new("帳票");
            sheet.right_to_left = rtl;
            let mut shape = Shape::new(
                "備考",
                "rect",
                DrawingAnchor::Absolute {
                    x: 150.,
                    y: 120.,
                    width: 100.,
                    height: 60.,
                },
                1,
            );
            shape.rotation = rotation;
            sheet.shapes.push(shape);
            let drag = DrawingDrag {
                object: DragObject::Shape(0),
                edges: [1, 1],
                start: Point::ORIGIN,
                current: Point::new(40., 20.),
            };
            let before = drag.object.preview(&sheet, [150., 120., 100., 60.]);
            let resized = drag
                .target(&sheet, (65536, 256))
                .unwrap()
                .bounds(&sheet)
                .unwrap();
            let after = drag.object.preview(&sheet, resized);
            let fixed = |b: [f32; 4]| if rtl { b[0] + b[2] } else { b[0] };
            assert!((fixed(before) - fixed(after)).abs() < 0.001);
            assert!((before[1] - after[1]).abs() < 0.001);
            if rotation == 45. {
                assert!((resized[2] / resized[3] - 100. / 60.).abs() < 0.001);
                assert!(after[2] > before[2]);
            } else {
                assert_eq!(after[2] - before[2], 30.);
                assert_eq!(after[3] - before[3], 15.);
            }
        }
    }
}

impl App {
    pub(super) fn drawing_size_points(
        &self,
        w: f32,
        h: f32,
        min: [f32; 2],
    ) -> crate::Result<[f32; 2]> {
        let parse = |text: &str, old: f32| {
            if text.trim().is_empty() {
                Ok(None)
            } else if text == format!("{old:.1}") {
                // Keep the full precision of an untouched ribbon field.
                Ok(Some(old))
            } else {
                crate::paper::margin_input_points(text)
                    .map(Some)
                    .ok_or("幅と高さは数値または単位付きで入力してください（例 18mm）")
            }
        };
        let size = match (parse(&self.chart_width, w)?, parse(&self.chart_height, h)?) {
            (Some(width), Some(height)) => [width, height],
            (Some(width), None) => [width, h * (width / w)],
            (None, Some(height)) => [w * (height / h), height],
            (None, None) => return Err("幅または高さを指定してください".into()),
        };
        if size
            .iter()
            .zip(min)
            .any(|(v, lower)| !(lower..=10000.).contains(v))
        {
            return Err(format!(
                "幅は {}〜10000 pt、高さは {}〜10000 pt で指定してください",
                min[0], min[1]
            ));
        }
        Ok(size)
    }

    pub(super) fn apply_drawing_size(&mut self) -> crate::Result<()> {
        if self.doc().read_only || self.selected_group.is_some() || self.on_chart_sheet() {
            return Ok(());
        }
        let Content::Sheets(ss) = &self.doc().content else {
            return Ok(());
        };
        let Some([_, _, w, h]) = self
            .selected_anchor()
            .and_then(|a| a.bounds(&ss[self.sheet]))
        else {
            return Ok(());
        };
        let min = if self.selected_chart.is_some() {
            [64., 72.]
        } else {
            [1., 1.]
        };
        let [width, height] = self.drawing_size_points(w, h, min)?;
        if [w, h] != [width, height] {
            self.resize_selected_drawing(Some(width), Some(height));
        }
        self.chart_width = format!("{width:.1}");
        self.chart_height = format!("{height:.1}");
        self.status = format!(
            "大きさ  {width:.2} × {height:.2} pt（{:.2} × {:.2} mm）",
            width * 25.4 / 72.,
            height * 25.4 / 72.
        );
        Ok(())
    }
}
