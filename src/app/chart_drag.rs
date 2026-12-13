use super::*;

#[derive(Clone, Copy)]
pub(super) struct ChartDrag {
    pub index: usize,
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
        let left = (x + delta.x * if sheet.right_to_left { -0.75 } else { 0.75 }).max(0.);
        let top = (y + delta.y * 0.75).max(0.);
        if (left == x && top == y)
            || left + w > sheet.column_x(limits.1 + 1)
            || top + h > sheet.row_y(limits.0 + 1)
        {
            return None;
        }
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
