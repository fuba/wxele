use crate::model::{AnchorPoint, DrawingAnchor, PrintArea, Sheet};

// Normalize the offset into the cell containing the top-left of the picture.
// This also skips zero-width columns and hidden rows at the edge of the frame.
fn locate(start: u32, end: u32, offset: f32, span: impl Fn(u32) -> f32) -> (u32, f32) {
    let (mut low, mut high) = (start, end);
    while low < high {
        let mid = low + (high - low) / 2;
        if span(mid + 1) <= offset {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    (low, (offset - span(low)).max(0.))
}

pub(super) fn placement(
    sheet: &Sheet,
    area: PrintArea,
    pixels: (u32, u32),
) -> crate::Result<DrawingAnchor> {
    let (top, left, bottom, right) = if area.0 == area.2 && area.1 == area.3 {
        sheet.merged_area_at(area.0, area.1).unwrap_or(area)
    } else {
        area
    };
    let x = |end| sheet.column_span_width(left, end);
    let y = |end| sheet.row_span_height(top, end);
    let (w, h) = (x(right + 1), y(bottom + 1));
    let scale = (w / pixels.0 as f32).min(h / pixels.1 as f32);
    let width = pixels.0 as f32 * scale;
    let height = pixels.1 as f32 * scale;
    if !width.is_finite()
        || !height.is_finite()
        || width.min(height) < 1.
        || width.max(height) > 100000.
    {
        return Err("画像が収まるセル範囲を選択してください".into());
    }
    let (column, x_offset) = locate(left, right, (w - width) * 0.5, x);
    let (row, y_offset) = locate(top, bottom, (h - height) * 0.5, y);
    Ok(DrawingAnchor::OneCell {
        from: AnchorPoint {
            row,
            column,
            x_offset,
            y_offset,
        },
        width,
        height,
    })
}

#[test]
fn fit_skips_hidden_cells_and_centers_in_merged_frame() {
    let mut sheet = Sheet::new("画像");
    sheet.merges.push("A1:D2".into());
    sheet.hidden_rows.insert(1);
    sheet.hidden_columns.insert(1);
    sheet.heights.insert(2, 20.);
    for c in 2..=4 {
        sheet.widths.insert(c, 50.);
    }
    let DrawingAnchor::OneCell {
        from,
        width,
        height,
    } = placement(&sheet, (1, 1, 1, 1), (50, 50)).unwrap()
    else {
        panic!()
    };
    assert_eq!((from.row, from.column), (2, 3));
    assert_eq!(
        (width, height, from.x_offset, from.y_offset),
        (20., 20., 15., 0.)
    );
    sheet.hidden_rows.insert(2);
    assert!(placement(&sheet, (1, 1, 2, 4), (50, 50)).is_err());
}
