use super::*;

type PointRC = (u32, u32);

fn plan(
    sheet: &Sheet,
    (top, left, bottom, right): (u32, u32, u32, u32),
    limits: PointRC,
    visible: Option<&std::collections::BTreeSet<u32>>,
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
    if visible.is_none() && top == bottom && left == right && blank(top, left) {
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
    if visible.is_none() && top == bottom && right > left {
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
        if numeric(r, c)
            && visible.is_none_or(|rows| rows.contains(&r) && sheet.column_width(c) > 0.)
        {
            let first = starts.entry(c).or_insert(r);
            *first = (*first).min(r);
        }
    }
    let first = *starts.keys().next().ok_or("選択範囲に数値がありません")?;
    // A filtered selection can end before the last underlying record.
    // Never put a total into a blank amount cell belonging to a hidden record.
    let mut dest = last + 1;
    if let Some(rows) = visible {
        let anchor = (*starts.get(&first).unwrap(), first);
        let region = crate::sheet_clipboard::sorting::current_region(sheet, anchor, limits)
            .map_err(|_| "合計欄を置く表の末尾を確認できません。範囲を確認してください")?;
        if region.2 > last {
            if rows.range(last + 1..=region.2).next().is_some() {
                return Err("下に表示中の明細があります。表の末尾まで選択してください".into());
            }
            for r in last + 1..=region.2 {
                for &c in starts.keys() {
                    if let Some(cell) = sheet.cell(r, c) {
                        let formula = cell.input.trim_start().to_ascii_uppercase();
                        if formula.starts_with("=SUM(")
                            || formula.starts_with("=SUBTOTAL(")
                            || formula.starts_with("=AGGREGATE(")
                        {
                            return Err(format!("{} に集計式があります", address(r, c)));
                        }
                    }
                }
            }
            dest = region.2 + 1;
        }
    }
    let mut formulas = Vec::new();
    for (column, start) in starts {
        if column != first + formulas.len() as u32 {
            return Err("数値の列を連続して選択してください".into());
        }
        check(dest, column)?;
        formulas.push(if let Some(rows) = visible {
            filtered_formula(rows, start, last, column, limits.0 == 65536)?
        } else {
            formula(start, column, last, column)
        });
    }
    Ok(((dest, first), formulas.join("\t")))
}

impl App {
    pub(super) fn insert_auto_sum(&mut self) -> crate::Result<()> {
        if self.doc().read_only || !self.cell_clipboard_available() {
            return Err("編集可能なセルを選択してください".into());
        }

        self.check_cell_input()?;
        self.commit();
        let Content::Sheets(ss) = &self.doc().content else {
            unreachable!()
        };
        let visible = self.filtered_sheet_rows(&ss[self.sheet]);
        let (at, formulas) = plan(
            &ss[self.sheet],
            self.selected_range(),
            self.doc().sheet_cell_limits(),
            visible.as_deref(),
        )?;
        let mut next = self.doc().clone();
        let (row, col, last, right) =
            crate::sheet_clipboard::paste_text(&mut next, self.sheet, at, &formulas)?;
        self.validate_transfer(&next, (row, col, last, right), None)?;
        self.checkpoint_sheet_selection();
        self.tabs[self.active].doc = next;
        if visible.is_none() {
            self.selected = (row, col);
            self.end = (last, right);
        }
        self.refresh_automatic_sheet_dimensions();
        self.sync_cell();
        self.reveal_grid_cell(self.selected);
        self.persist();
        self.status = if visible.is_some() {
            let Content::Sheets(ss) = &self.doc().content else {
                unreachable!()
            };
            let totals = (col..=right)
                .take(4)
                .map(|c| {
                    format!(
                        "{} = {}",
                        address(row, c),
                        ss[self.sheet]
                            .cell(row, c)
                            .map_or("", |v| v.display.as_str())
                    )
                })
                .collect::<Vec<_>>()
                .join("、");
            format!(
                "表示行の合計（参照行固定） {totals}{}",
                if right - col >= 4 { " ほか" } else { "" }
            )
        } else {
            "合計式を挿入しました（非表示の行・列を含む）".into()
        };
        Ok(())
    }
}

fn filtered_formula(
    rows: &std::collections::BTreeSet<u32>,
    start: u32,
    last: u32,
    col: u32,
    legacy: bool,
) -> crate::Result<String> {
    // The view filter is not stored in the workbook. Keep real references so
    // edits recalculate in other spreadsheet applications as well.
    let max_len = if legacy { 1024 } else { 8192 };
    let mut refs = Vec::new();
    let mut it = rows.range(start..=last).copied().peekable();
    let mut bytes = 0;
    while let Some(a) = it.next() {
        let mut z = a;
        while it.peek() == Some(&(z + 1)) {
            z = it.next().unwrap();
        }
        let mut part = address(a, col);
        if z > a {
            part.push(':');
            part.push_str(&address(z, col));
        }
        bytes += part.len() + 1;
        if bytes > max_len {
            return Err("合計式が長すぎます。範囲を小さくしてください".into());
        }
        refs.push(part);
    }
    // BIFF8 SUM supports at most 30 arguments.
    let limit = if legacy { 30 } else { 255 };
    let parts = refs
        .chunks(limit)
        .map(|chunk| format!("SUM({})", chunk.join(",")))
        .collect::<Vec<_>>();
    let result = format!("={}", parts.join("+"));
    if result.len() > max_len {
        return Err("合計式が長すぎます。範囲を小さくしてください".into());
    }
    Ok(result)
}
