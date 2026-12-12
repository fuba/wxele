use super::*;

type PointRC = (u32, u32);

fn plan(
    sheet: &Sheet,
    (top, left, bottom, right): (u32, u32, u32, u32),
    limits: PointRC,
) -> crate::Result<(PointRC, String)> {
    let blank = |r, c| {
        sheet
            .display_cell(r, c)
            .is_none_or(|cell| cell.input.is_empty() && cell.display.is_empty())
    };
    let numeric = |r, c| sheet.display_cell(r, c).and_then(Cell::number).is_some();
    let check = |r, c| -> crate::Result<()> {
        if r > limits.0 || c > limits.1 {
            return Err("合計を入れる空きセルがありません".into());
        }
        if !blank(r, c)
            || sheet.merged_area_at(r, c).is_some()
            || sheet.row_height(r) <= 0.
            || sheet.column_width(c) <= 0.
        {
            return Err(format!(
                "{} に合計を入れられません。表示中の未結合の空きセルを使ってください",
                address(r, c)
            ));
        }
        Ok(())
    };
    let formula = |r, c, y, x| format!("=SUM({}:{})", address(r, c), address(y, x));
    if top == bottom && left == right && blank(top, left) {
        check(top, left)?;
        let mut start = top;
        while start > 1 && numeric(start - 1, left) {
            start -= 1;
        }
        if start < top {
            return Ok(((top, left), formula(start, left, top - 1, left)));
        }
        let mut start = left;
        while start > 1 && numeric(top, start - 1) {
            start -= 1;
        }
        if start < left {
            return Ok(((top, left), formula(top, start, top, left - 1)));
        }
        return Err("上または左に連続した数値がありません".into());
    }
    if top == bottom && right > left {
        let dest = if blank(top, right) { right } else { right + 1 };
        let first = (left..dest)
            .find(|&c| numeric(top, c))
            .ok_or("数値がありません")?;
        check(top, dest)?;
        return Ok(((top, dest), formula(top, first, top, dest - 1)));
    }
    // Only scan populated cells, including for a selection of entire columns.
    let mut starts = std::collections::BTreeMap::new();
    let mut last = top;
    for key in sheet.cells.keys().chain(sheet.pivot_missing_cells.keys()) {
        let Some((r, c)) = parse_address(key) else {
            continue;
        };
        if !(top..=bottom).contains(&r) || !(left..=right).contains(&c) || blank(r, c) {
            continue;
        }
        last = last.max(r);
        if numeric(r, c) {
            let first = starts.entry(c).or_insert(r);
            *first = (*first).min(r);
        }
    }
    let first = *starts.keys().next().ok_or("選択範囲に数値がありません")?;
    let dest = last + 1;
    let mut formulas = Vec::new();
    for (column, start) in starts {
        if column != first + formulas.len() as u32 {
            return Err("数値の列を連続して選択してください".into());
        }
        check(dest, column)?;
        formulas.push(formula(start, column, last, column));
    }
    Ok(((dest, first), formulas.join("\t")))
}

impl App {
    pub(super) fn insert_auto_sum(&mut self) -> crate::Result<()> {
        if self.doc().read_only || !self.cell_clipboard_available() {
            return Err("編集可能なセルを選択してください".into());
        }
        if self.filter_active && !self.filter.is_empty() {
            return Err("SUM は絞り込み対象外の行も含みます。表示行だけの合計は画面下の「合計」をクリックしてコピーできます".into());
        }
        self.check_cell_input()?;
        self.commit();
        let Content::Sheets(ss) = &self.doc().content else {
            unreachable!()
        };
        let (at, formulas) = plan(
            &ss[self.sheet],
            self.selected_range(),
            self.doc().sheet_cell_limits(),
        )?;
        let mut next = self.doc().clone();
        let (row, col, last, right) =
            crate::sheet_clipboard::paste_text(&mut next, self.sheet, at, &formulas)?;
        self.checkpoint_sheet_selection();
        self.tabs[self.active].doc = next;
        self.selected = (row, col);
        self.end = (last, right);
        self.refresh_automatic_sheet_dimensions();
        self.sync_cell();
        self.reveal_grid_cell(self.selected);
        self.persist();
        self.status = "合計式を挿入しました（非表示の行・列を含む）".into();
        Ok(())
    }
}
