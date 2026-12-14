use super::*;

impl App {
    pub(super) fn commit_range(&mut self) -> crate::Result<()> {
        if self.doc().is_legacy_xls() {
            self.check_xls_cell_input()?;
        }
        self.restore_formula_origin();
        let index = self.sheet;
        let doc = self.doc();
        let Content::Sheets(sheets) = &doc.content else {
            return Ok(());
        };
        let sheet = &sheets[index];
        let (top, left, bottom, right) = self.selected_range();
        let anchor = self.selected;
        if self.selected == self.end
            || sheet.merged_area_at(top, left) == Some((top, left, bottom, right))
        {
            self.check_cell_input()?;
            self.commit();
            self.sync_cell();
            return Ok(());
        }
        let filter = self.filtered_sheet_rows(sheet);
        let columns: Vec<_> = (left..=right)
            .filter(|&c| sheet.column_width(c) > 0.)
            .collect();
        let mut parser = crate::sheet_clipboard::formulas::Parser::with_limits(
            sheets.iter().map(|s| s.name.clone()).collect(),
            doc.sheet_cell_limits(),
        );
        let mut legacy = (doc.is_legacy_xls() && self.cell_input.starts_with('='))
            .then(|| formats::XlsFormulaCompiler::for_document(doc, sheets))
            .transpose()?;
        let mut changes = Vec::new();

        let mut count = 0u64;
        let mut bytes = 0usize;
        for r in top..=bottom {
            if filter.as_ref().is_some_and(|rows| !rows.contains(&r)) || sheet.row_height(r) <= 0. {
                continue;
            }
            count += columns.len() as u64;
            if count > crate::sheet_clipboard::MAX_CELLS {
                return Err("一括入力は表示中の10万セルまでです".into());
            }
            for &c in &columns {
                if sheet.merged_area_at(r, c).is_some() {
                    return Err("一括入力する範囲のセル結合を解除してください".into());
                }
                let input = if (r, c) == anchor {
                    self.cell_input.clone()
                } else {
                    parser.shift_cell(
                        &self.cell_input,
                        (&sheet.name, anchor.0, anchor.1),
                        (&sheet.name, r, c),
                        true,
                        doc.is_legacy_xls(),
                    )?
                };
                if sheet
                    .cell(r, c)
                    .map_or(input.is_empty(), |cell| cell.matches_editor(&input, doc.date_system))
                {
                    continue;
                }

                if let Some(compiler) = &mut legacy {
                    compiler.check_cell(&input, &sheet.name, r, c)?;
                }
                bytes += input.len();
                if bytes > 32 * 1024 * 1024 {
                    return Err("一括入力する文字量が多すぎます。範囲を小さくしてください".into());
                }
                let date = self.entry_date(index, r, c, &input);
                changes.push((r, c, input, date));
            }
        }
        if count == 0 {
            return Err("表示中のセルを選択してください".into());
        }
        let changed = changes.len();
        if changed > 0 {
            let dates = changes
                .iter()
                .filter_map(|(r, c, _, date)| date.is_some().then_some((*r, *c)))
                .collect();
            let apply = |next: &mut Document| {
                let Content::Sheets(sheets) = &mut next.content else {
                    unreachable!()
                };
                let sheet = &mut sheets[index];
                for (r, c, input, date) in changes {
                    let cell = sheet.ensure_cell(r, c);
                    if let Some((serial, format)) = date {
                        cell.style.number_format = format;
                        cell.set_input(serial);
                    } else {
                        cell.set_user_input(input);
                    }
                    sheet.track_cell_autofit_row(r, c);
                }
                next.recalculate();
            };
            let area = (top, left, bottom, right);
            if self.has_validation_in(area) {
                let mut next = doc.clone();
                apply(&mut next);
                self.validate_block(index, &next, area, filter.as_deref(), true)?;
                self.checkpoint_sheet_selection();
                next.dirty = true;
                self.tabs[self.active].doc = next;
            } else {
                self.checkpoint_sheet_selection();
                apply(self.doc_mut());
            }
            self.refresh_automatic_sheet_dimensions();
            self.fit_typed_dates(index, &dates);
            self.persist();
        }
        self.formula_reference = None;
        self.grid_text_selection = None;
        self.sync_cell();
        self.status = format!("{changed} セルを更新しました");
        Ok(())
    }
}

impl App {
    // Only the current cell is selected while cycling. Copy, delete and
    // formatting must not accidentally affect the entire input block.
    /// Tab wraps between records. Extending the table is a separate undo step
    /// from the cell edit that was just committed.
    pub(super) fn table_tab_step(&mut self, dx: i32) -> crate::Result<Option<(u32, u32)>> {
        if dx == 0 || self.selected != self.end || self.entry_area.is_some()
            || self.filter_active || self.doc().read_only
        {
            return Ok(None);
        }
        let index = self.sheet;
        let doc = self.doc();
        let (Content::Sheets(sheets), Some(package)) = (&doc.content, doc.package.as_deref()) else {
            return Ok(None);
        };
        let sheet = &sheets[index];
        let Some(part) = sheet.source_part.as_deref() else { return Ok(None) };
        // Avoid parsing the sheet XML on every Tab in workbooks without tables.
        if !package.parts.contains_key(&formats::charts::relpath(part)) {
            return Ok(None);
        }
        let (row, col) = self.selected;
        let Ok(Some(table)) = crate::sheet_clipboard::sorting::table_sort_body(
            doc, sheet, (row, col, row, col),
        ) else { return Ok(None) };
        let (first, left, last, right) = table.body;
        if row < first || sheet.merged_area_at(row, col).is_some() {
            return Ok(None);
        }
        let mut columns = (left..=right).filter(|&c| !sheet.column_hidden(c));
        let Some(start) = columns.next() else { return Ok(None) };
        let end = columns.next_back().unwrap_or(start);
        if dx < 0 && col == start {
            return Ok((first..row).rev().find(|&r| !sheet.row_hidden(r)).map(|r| (r, end)));
        }
        if dx < 0 || col != end {
            return Ok(None);
        }
        if row < last {
            return Ok((row + 1..=last).find(|&r| !sheet.row_hidden(r)).map(|r| (r, start)));
        }
        let (top, _, bottom, _) = table.area;
        let target = bottom + 1;
        if target > doc.sheet_cell_limits().0 || sheet.row_hidden(target) || sheet.row_hidden(last + 1) {
            return Err("テーブルの下に表示できる行がありません".into());
        }
        if (left..=right).any(|c| sheet.cell(target, c).is_some_and(formats::pivot_cache::has_table_cell_data))
            || formats::xlsx::has_cell_annotations(package, sheet, (target, left, target, right))?
        {
            return Err("テーブル直下にデータ、メモまたはリンクがあるため行を追加できません".into());
        }
        let Some(resize) = formats::pivot_cache::resize_table_rows(
            doc, index, (top, left, target, right),
        )? else { return Ok(None) };
        let next = last + 1;
        let styles: Vec<_> = (left..=right)
            .filter(|&c| next != target || sheet.cell(next, c).is_none())
            .filter_map(|c| sheet.cell_style(last, c).map(|style| (c, style.clone())))
            .collect();
        self.checkpoint_sheet_selection();
        resize.apply(self.doc_mut(), index);
        if let Content::Sheets(sheets) = &mut self.doc_mut().content {
            for (c, style) in styles {
                sheets[index].ensure_cell(next, c).style = style;
            }
        }
        self.recalculate_with_sheet_dimensions();
        self.persist();
        self.status = "テーブルに明細行を追加しました".into();
        Ok(Some((next, start)))
    }

    pub(super) fn range_entry_step(&self, (dy, dx): (i32, i32)) -> Option<(PrintArea, (u32, u32))> {
        let area @ (top, left, bottom, right) =
            self.entry_area.unwrap_or_else(|| self.selected_range());
        let (row, col) = self.selected;
        if !(top..=bottom).contains(&row)
            || !(left..=right).contains(&col)
            || (top == bottom && left == right)
        {
            return None;
        }
        let Content::Sheets(ss) = &self.doc().content else {
            return None;
        };
        let sheet = &ss[self.sheet];
        if sheet.merged_area_at(row, col) == Some(area) {
            return None;
        }
        let filtered = self.filtered_sheet_rows(sheet);
        let vertical = dy != 0;
        let backwards = dy < 0 || dx < 0;
        let (major, minor, first, last, low, high) = if vertical {
            (col, row, left, right, top, bottom)
        } else {
            (row, col, top, bottom, left, right)
        };
        let visible = |is_row: bool, i| {
            if is_row {
                filtered.as_ref().is_none_or(|rows| rows.contains(&i)) && sheet.row_height(i) > 0.
            } else {
                sheet.column_width(i) > 0.
            }
        };
        let span = last - first + 1;
        let inner = high - low + 1;
        // Walk the remaining part of this row/column first, then wrap
        // once. Never materialize the cells of a whole selected sheet.
        let advance = |pos: u32, start: u32, size: u32, n: u32| {
            start + (pos - start + if backwards { size - n } else { n }) % size
        };
        let first_inner = if backwards { high } else { low };
        let start_offset = if backwards { high - minor } else { minor - low };
        let first_visible =
            (0..inner).find(|&n| visible(vertical, advance(first_inner, low, inner, n)))?;
        for outer in 0..=span {
            let x = advance(major, first, span, outer);
            if !visible(!vertical, x) {
                continue;
            }
            let end = if outer == span { start_offset } else { inner };
            let mut n = if outer == 0 {
                start_offset + 1
            } else {
                first_visible
            };
            while n < end {
                let y = advance(first_inner, low, inner, n);
                n += 1;
                if !visible(vertical, y) {
                    continue;
                }
                let next = if vertical { (y, x) } else { (x, y) };
                if let Some((r, c, z, d)) = sheet.merged_area_at(next.0, next.1)
                    && (r, c) != next
                {
                    // A merged block has a single editable anchor.
                    let (a, b) = if vertical { (r, z) } else { (c, d) };
                    n = n.max(if backwards {
                        high.saturating_sub(a)
                    } else {
                        b - low + 1
                    });
                    continue;
                }
                return Some((area, next));
            }
        }
        None
    }
}
