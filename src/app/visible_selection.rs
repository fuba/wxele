use super::*;

fn runs(indices: impl Iterator<Item = u32>) -> crate::Result<Vec<(u32, u32)>> {
    let mut spans: Vec<(u32, u32)> = Vec::new();
    for index in indices {
        if let Some(last) = spans.last_mut() && last.1 + 1 == index {
            last.1 = index;
        } else {
            if spans.len() == MAX_PARTS {
                return Err(TOO_MANY.into());
            }
            spans.push((index, index));
        }
    }
    Ok(spans)
}

// Bound the number of independent selection outlines passed to the canvas.
const MAX_PARTS: usize = 8192;
const TOO_MANY: &str = "表示範囲が多すぎます。範囲を絞ってください";

impl App {
    // Rejoin only an exact visible selection. An omitted visible cell may
    // have been deliberately deselected and must never become a paste target.
    pub(super) fn visible_paste_block(&self) -> Option<PrintArea> {
        if self.extra_areas.is_empty() { return None; }
        let mut areas = self.selected_areas();
        if areas.len() < 2 { return None; }
        let bounds = areas.iter().copied().reduce(|(a,b,z,d), (r,c,y,x)| {
            (a.min(r), b.min(c), z.max(y), d.max(x))
        })?;
        areas.sort_unstable();
        let expected = self.visible_parts([bounds]).ok()?;
        (expected == areas).then_some(bounds)
    }

    fn visible_parts(&self, areas: impl IntoIterator<Item = PrintArea>) -> crate::Result<Vec<PrintArea>> {
        let Content::Sheets(sheets) = &self.doc().content else { return Ok(Vec::new()) };
        let sheet = &sheets[self.sheet];
        let filter = self.filtered_sheet_rows(sheet);
        let limits = self.doc().sheet_cell_limits();
        let mut parts = Vec::new();
        for area in areas {
            let (top, left, bottom, right) = expand_grid_selection(sheet, area, limits);
            let cols = runs((left..=right).filter(|&c| !sheet.column_hidden(c)))?;
            if cols.is_empty() { continue; }
            let visible = |r: &u32| !sheet.row_hidden(*r) && !sheet.filtered_print_rows.contains(r);
            let rows = match &filter {
                Some(set) => runs(set.range(top..=bottom).copied().filter(visible))?,
                None => runs((top..=bottom).filter(visible))?,
            };
            if rows.len() * cols.len() > MAX_PARTS - parts.len() {
                return Err(TOO_MANY.into());
            }
            for (a, z) in rows {
                for &(b, d) in &cols {
                    parts.push((a, b, z, d));
                }
            }
        }
        parts.sort_unstable();
        parts.dedup();
        // A later copy or format command could expand a partial merge back
        // into the hidden cells. Reject the entire operation before mutation.
        for (top, left, bottom, right) in sheet.merges.iter().filter_map(|m| range(m)) {
            if parts.iter().any(|&(a,b,z,d)| {
                a <= bottom && b <= right && z >= top && d >= left
                    && !(a <= top && b <= left && z >= bottom && d >= right)
            }) {
                return Err("非表示の行や列で結合セルが分かれるため、選択を変更しませんでした".into());
            }
        }
        if parts.is_empty() { return Err("選択範囲に表示セルがありません".into()); }
        Ok(parts)
    }

    pub(super) fn select_visible_cells(&mut self) -> crate::Result<usize> {
        let mut parts = self.visible_parts(self.selected_areas())?;
        if parts.is_empty() { return Ok(0); }
        let (row, col) = self.selected;
        let active = parts.iter().position(|&(a,b,z,d)| {
            (a..=z).contains(&row) && (b..=d).contains(&col)
        }).unwrap_or(0);
        let (a,b,z,d) = parts.remove(active);
        let start = (if row == z { z } else { a }, if col == d { d } else { b });
        let end = (if start.0 == a { z } else { a }, if start.1 == b { d } else { b });
        self.select_cells(start, end);
        self.extra_areas = parts;
        self.selection_summary_cache.replace(None);
        Ok(1 + self.extra_areas.len())
    }
}
