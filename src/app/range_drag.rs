//! Move or duplicate a selection by its frame, without replacing the clipboard.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Grab {
    point: Point,
    inside: Point,
    row: u32,
    column: u32,
}

impl Grab {
    // Keep the stationary axis inside the grabbed cell even on the outside
    // of its stroke. Resolve screen coordinates again after auto-scroll.
    pub(super) fn hit_point(self, mut hit: Point, pointer: Point) -> Point {
        if (pointer.x - self.point.x).abs() < 4. { hit.x = self.inside.x; }
        if (pointer.y - self.point.y).abs() < 4. { hit.y = self.inside.y; }
        hit
    }
}

impl Grid<'_> {
    pub(super) fn frame_grab(&self, bounds: Rectangle, point: Point) -> Option<Grab> {
        let (top, left, bottom, right) = self.fill_source?;
        if self.formula_picking || !self.grid_body(bounds).contains(point)
            || self.fill_handle_hit(bounds, point)
        {
            return None;
        }
        let rtl = self.sheet.right_to_left;
        // Only actual selection edges are handles, never viewport clipping edges.
        let edge = |items: Vec<(u32, f32, f32)>, lo, hi, pos: f32, reversed| {
            items.into_iter().filter_map(|(index, start, size)| {
                if index < lo || index > hi || pos < start - 2. || pos > start + size + 2. {
                    return None;
                }
                let leading = if reversed { start + size } else { start };
                let trailing = if reversed { start } else { start + size };
                let on_edge = (index == lo && (pos - leading).abs() <= 2.)
                    || (index == hi && (pos - trailing).abs() <= 2.);
                let middle = start + size * 0.5;
                let radius = (size * 0.5 - 1.).max(0.);
                let inside = pos.clamp(middle - radius, middle + radius);
                let distance = (start - pos).max(pos - start - size).max(0.);
                Some((index, on_edge, inside, distance))
            }).min_by(|a, b| a.3.total_cmp(&b.3).then_with(|| b.0.cmp(&a.0)))
        };
        let (row, y, iy, _) = edge(self.visible_rows(bounds.height), top, bottom, point.y, false)?;
        let (column, x, ix, _) = edge(self.columns(bounds.width), left, right, point.x, rtl)?;
        (x || y).then_some(Grab { point, inside: Point::new(ix, iy), row: row - top, column: column - left })
    }

    pub(super) fn frame_target(&self, source: PrintArea, grab: Grab, cell: (u32,u32), point: Point)
        -> Option<PrintArea>
    {
        if self.fill_source != Some(source) || point.distance(grab.point) < 4. { return None; }
        let top = cell.0.checked_sub(grab.row)?;
        let left = cell.1.checked_sub(grab.column)?;
        let bottom = top + source.2 - source.0;
        let right = left + source.3 - source.1;
        let area = (top, left, bottom, right);
        (top > 0 && left > 0 && bottom <= self.row_limit && right <= self.column_limit
            && area != source).then_some(area)
    }
}

pub(super) struct PendingDrop {
    pub tab: String,
    pub sheet: usize,
    pub source: PrintArea,
    pub target: PrintArea,
    pub copy: bool,
    pub count: usize,
}

impl App {
    // A single click stores only the anchor. Use the same rectangle as the
    // painted selection frame when checking a drop or a delayed confirmation.
    pub(super) fn frame_source(&self) -> Option<PrintArea> {
        let Content::Sheets(sheets) = &self.doc().content else { return None };
        visible_fill_source(sheets.get(self.sheet)?, self.selected_range(), self.doc().sheet_cell_limits())
    }

    pub(super) fn drop_confirmation(&self, pending: &PendingDrop) -> Element<'_, Message> {
        let style = ui_runtime::close_confirmation();
        let action = if pending.copy { "コピー" } else { "移動" };
        let area = PrintRegion::from_selection(pending.target, self.doc().sheet_cell_limits())
            .reference(false);
        let prompt = format!("{action}先 {area} に値または数式があるセルが {} 件あります。", pending.count);
        let controls = row![
            button(text("キャンセル").size(style.button_size))
                .on_press(Message::FrameOverwrite(false)),
            button(text(format!("上書きして{action}")).size(style.button_size))
                .style(button::danger)
                .on_press(Message::FrameOverwrite(true)),
            text(prompt).size(style.prompt_size),
        ]
        .spacing(style.spacing)
        .align_y(iced::Alignment::Center);
        container(controls).padding(style.padding).into()
    }

    pub(super) fn transfer_frame(&mut self, source: PrintArea, target: PrintArea, copy: bool, overwrite: bool)
        -> crate::Result<()>
    {
        use crate::sheet_clipboard::{CopyBuffer, MAX_CELLS, move_range, paste_range_is_visible};
        if self.doc().read_only || !self.cell_clipboard_available() || self.grid_inline_edit
            || self.frame_source() != Some(source) || source == target
        {
            return Ok(());
        }
        let Content::Sheets(sheets) = &self.doc().content else { return Ok(()) };
        let sheet = &sheets[self.sheet];
        let limits = self.doc().sheet_cell_limits();
        let filtered = self.filtered_sheet_rows(sheet);
        for area @ (a,b,z,d) in [source, target] {
            if a == 0 || b == 0 || z < a || d < b || z > limits.0 || d > limits.1
                || u64::from(z-a+1) * u64::from(d-b+1) > MAX_CELLS
            {
                return Err("ドラッグできるセル範囲を超えています".into());
            }
            if self.paste_crosses_saved_filter(area)
                || filtered.as_ref().is_some_and(|rows| !paste_range_is_visible(rows, area))
                || (a..=z).any(|r| sheet.row_height(r) <= 0.)
                || (b..=d).any(|c| sheet.column_width(c) <= 0.)
            {
                return Err("非表示の行や列を含む範囲はドラッグできません".into());
            }
        }
        let (a,b,z,d) = target;
        if z-a != source.2-source.0 || d-b != source.3-source.1 {
            return Err("移動先の範囲が一致しません".into());
        }
        if sheet.cells_protected() {
            return Err("保護されたシートでは選択枠をドラッグできません".into());
        }
        sheet.check_result_range(target)?;
        let mut occupied = 0;
        let mut first = None;
        for r in a..=z {
            for c in b..=d {
                if !copy && (source.0..=source.2).contains(&r) && (source.1..=source.3).contains(&c) {
                    continue;
                }
                if !sheet.legacy_notes.is_empty() && sheet.legacy_notes.contains_key(&address(r,c)) {
                    return Err("移動先にメモがあるため変更しませんでした".into());
                }
                if sheet.cell(r,c).is_some_and(|cell| !cell.input.is_empty()) {
                    first.get_or_insert((r,c));
                    occupied += 1;
                }
            }
        }
        let intersects = |(r, c, y, x): PrintArea| r <= z && y >= a && c <= d && x >= b;
        let merges = crate::sheet_clipboard::merge_ranges(sheet)?;
        let inside_source = |&(r,c,y,x): &PrintArea| {
            source.0 <= r && source.1 <= c && y <= source.2 && x <= source.3
        };
        // A moved merge vacates its old footprint, including when shifted by
        // only one column. Other merges must match an incoming span exactly.
        let incoming: std::collections::BTreeSet<_> = merges.iter().copied()
            .filter(inside_source)
            .map(|(r,c,y,x)| (a + (r-source.0), b + (c-source.1),
                               a + (y-source.0), b + (x-source.1)))
            .collect();
        for area in merges.into_iter().filter(|&area| intersects(area)) {
            if !copy && inside_source(&area) {
                continue;
            }
            if !incoming.contains(&area) {
                return Err("移動先の結合範囲が一致しないため変更しませんでした".into());
            }
        }
        if let Some(package) = self.doc().package.as_deref()
            && formats::xlsx::has_cell_annotations_matching(package, sheet, intersects)?
        {
            return Err("移動先にメモまたはリンクがあるため変更しませんでした".into());
        }
        if !overwrite && let Some((row, col)) = first {
            self.pending_drop = Some(PendingDrop {
                tab: self.tabs[self.active].id.clone(),
                sheet: self.sheet,
                source,
                target,
                copy,
                count: occupied,
            });
            self.status = format!("{} にデータがあります。上書きするか選択してください", address(row, col));
            return Ok(());
        }
        let mut next = self.doc().clone();
        if copy {
            CopyBuffer::copy(self.doc(), self.sheet, source)?.paste(&mut next, self.sheet, (a,b), true)?;
        } else {
            move_range(&mut next, self.sheet, source, (a,b))?;
        }
        self.validate_transfer(&next, target, None)?;
        self.checkpoint_sheet_selection();
        self.tabs[self.active].doc = next;
        self.selected = (a,b);
        self.end = (z,d);
        self.refresh_automatic_sheet_dimensions();
        self.sync_cell();
        self.persist();
        self.status = if copy { "セルをコピーしました" } else { "セルを移動しました" }.into();
        Ok(())
    }
}
