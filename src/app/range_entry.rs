use super::*;

// Resolve each merged field once, before checking protection or translating
// formulas. Covered cells can contain independent data in imported workbooks.
fn range_entry_targets(
    sheet: &Sheet,
    (top, left, bottom, right): PrintArea,
    filter: Option<&std::collections::BTreeSet<u32>>,
) -> crate::Result<Vec<(u32, u32)>> {
    let columns: Vec<_> = (left..=right).filter(|&c| !sheet.column_hidden(c)).collect();
    if columns.is_empty() {
        return Ok(Vec::new());
    }
    let limit = crate::sheet_clipboard::MAX_CELLS as usize / columns.len();
    let shown = |r: &u32| !sheet.row_hidden(*r) && !sheet.filtered_print_rows.contains(r);
    let rows: Vec<_> = match filter {
        Some(mask) => mask.range(top..=bottom).copied().filter(shown).take(limit + 1).collect(),
        None => (top..=bottom).filter(shown).take(limit + 1).collect(),
    };
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    if rows.len() > limit {
        return Err("一括入力は表示中の10万セルまでです".into());
    }
    let span = |axis: &[u32], start, end| {
        axis.partition_point(|&v| v < start)..axis.partition_point(|&v| v <= end)
    };
    for &area in sheet.result_ranges.values() {
        let (a, b, z, d) = area;
        if !span(&rows, a, z).is_empty() && !span(&columns, b, d).is_empty() {
            sheet.check_result_range(area)?;
        }
    }
    let mut covered = vec![false; rows.len() * columns.len()];
    for (a, b, z, d) in crate::sheet_clipboard::merge_ranges(sheet)? {
        let ys = span(&rows, a, z);
        let xs = span(&columns, b, d);
        if ys.is_empty() || xs.is_empty() {
            continue;
        }
        if ys.len() as u32 != z - a + 1 || xs.len() as u32 != d - b + 1 {
            return Err(format!("結合セル {}:{} の全体を表示して選択してください",
                address(a, b), address(z, d)));
        }
        for y in ys {
            for x in xs.clone() {
                if rows[y] != a || columns[x] != b {
                    covered[y * columns.len() + x] = true;
                }
            }
        }
    }
    let mut targets = Vec::with_capacity(covered.len());
    for (y, row) in rows.into_iter().enumerate() {
        for (x, &col) in columns.iter().enumerate() {
            if !covered[y * columns.len() + x] {
                sheet.check_cell_write(row, col)?;
                targets.push((row, col));
            }
        }
    }
    Ok(targets)
}

impl App {
    /// Keep opposite endpoints so copying and formatting still use the entire range.
    pub(super) fn next_range_corner(&self) -> ((u32, u32), (u32, u32)) {
        let Content::Sheets(sheets) = &self.doc().content else { return (self.selected, self.end) };
        let sheet = &sheets[self.sheet];
        let area @ (top, left, bottom, right) =
            self.entry_area.unwrap_or_else(|| self.selected_range());
        let corners = [(top, left), (top, right), (bottom, right), (bottom, left)];
        let current = corners.iter().position(|&p| p == self.selected);
        let filtered = self.filtered_sheet_rows(sheet);
        for step in 1..=4 {
            let i = current.map_or(step - 1, |i| if sheet.right_to_left {
                (i + 4 - step) % 4
            } else {
                (i + step) % 4
            });
            let (row, col) = corners[i];
            if (row, col) == self.selected || sheet.row_height(row) <= 0.
                || sheet.column_width(col) <= 0.
                || filtered.as_ref().is_some_and(|rows| !rows.contains(&row))
            {
                continue;
            }
            let active = sheet.merged_area_at(row, col)
                .map_or((row, col), |(r, c, _, _)| (r, c));
            let opposite = corners[(i + 2) % 4];
            if active != self.selected
                && expand_grid_selection(sheet, grid_rect(active, opposite), self.doc().sheet_cell_limits()) == area
            {
                return (active, opposite);
            }
        }
        (self.selected, self.end)
    }

    pub(super) fn commit_array(&mut self, clear: bool) -> crate::Result<()> {
        self.restore_formula_origin();
        let doc = self.doc();
        if doc.is_legacy_xls() || doc.read_only {
            return Err("配列数式の編集には書き込み可能な XLSX が必要です".into());
        }
        let index = self.sheet;
        let Content::Sheets(sheets) = &doc.content else { return Ok(()) };
        let sheet = &sheets[index];
        let area @ (a, b, z, d) = self.selected_range();
        let anchor = address(a, b);
        let replacing = sheet.fixed_arrays.contains(&anchor)
            && sheet.result_ranges.get(&anchor) == Some(&area);
        if !replacing {
            sheet.check_result_range(area)?;
        }
        if clear && !replacing {
            return Err("配列数式の範囲全体を選んでください".into());
        }
        let count = u64::from(z-a+1) * u64::from(d-b+1);
        if count > crate::sheet_clipboard::MAX_CELLS {
            return Err("配列数式の範囲は10万セル以内にしてください".into());
        }
        if sheet.cells_protected() {
            for row in a..=z {
                for col in b..=d {
                    sheet.check_cell_write(row, col)?;
                }
            }
        }
        let formula = self.cell_input.trim();
        if !clear && !formula.strip_prefix('=').is_some_and(|f| !f.trim().is_empty()) {
            return Err("配列数式は = から入力してください".into());
        }
        let filtered = self.filtered_sheet_rows(sheet);
        if self.paste_crosses_saved_filter(area)
            || filtered.as_ref().is_some_and(|rows| !crate::sheet_clipboard::paste_range_is_visible(rows, area))
            || (a..=z).any(|r| sheet.row_height(r) <= 0.)
            || (b..=d).any(|c| sheet.column_width(c) <= 0.)
        {
            return Err("非表示の行や列を含む範囲には配列数式を設定できません".into());
        }
        if crate::sheet_clipboard::merge_ranges(sheet)?.iter()
            .any(|&(r, c, y, x)| r <= z && y >= a && c <= d && x >= b)
        {
            return Err("配列数式の範囲に結合セルがあります".into());
        }
        if !replacing {
            for r in a..=z {
                for c in b..=d {
                    if sheet.cell(r, c).is_some_and(|cell| !cell.input.is_empty()) {
                        return Err(format!("{} にデータがあります。空の範囲を選んでください", address(r, c)));
                    }
                }
            }
        }
        let mut next = doc.clone();
        let Content::Sheets(out) = &mut next.content else { unreachable!() };
        let target = &mut out[index];
        if clear {
            target.fixed_arrays.remove(&anchor);
            target.result_ranges.remove(&anchor);
            target.saved_formula_filter_values.remove(&anchor);
            for r in a..=z {
                for c in b..=d {
                    if let Some(cell) = target.cells.get_mut(&address(r, c)) {
                        cell.set_input(String::new());
                        cell.original_input = None;
                        cell.source_address = None;
                    }
                }
            }
        } else {
            target.fixed_arrays.insert(anchor.clone());
            target.result_ranges.insert(anchor.clone(), area);
            target.saved_formula_filter_values.remove(&anchor);
            let cell = target.ensure_cell(a, b);
            cell.set_input(formula.to_owned());
            cell.original_input = Some(formula.to_owned());
            cell.source_address = Some(anchor.clone());
        }
        next.recalculate();
        let Content::Sheets(out) = &next.content else { unreachable!() };
        if !clear && !out[index].calculated_array_cells.contains(&anchor) {
            return Err("この配列数式を計算できません。参照と範囲の大きさを確認してください".into());
        }
        self.validate_block_values(index, &next, area, None, false)?;
        next.dirty = true;
        self.checkpoint_sheet_selection();
        self.tabs[self.active].doc = next;
        self.refresh_automatic_sheet_dimensions();
        self.formula_reference = None;
        self.grid_text_selection = None;
        self.sync_cell();
        self.persist();
        self.status = if clear { "配列数式を削除しました".into() }
            else { format!("{anchor}:{} に配列数式を設定しました", address(z, d)) };
        Ok(())
    }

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
        let anchor = self.selected;
        if self.selected == self.end && self.extra_areas.is_empty() {
            self.check_cell_input()?;
            self.commit();
            self.sync_cell();
            return Ok(());
        }
        let areas = self.selected_areas();
        let filter = self.filtered_sheet_rows(sheet);
        let mut targets = std::collections::BTreeSet::new();
        for &area in &areas {
            targets.extend(range_entry_targets(sheet, area, filter.as_deref())?);
            if targets.len() > crate::sheet_clipboard::MAX_CELLS as usize {
                return Err("一括入力は表示中の10万セルまでです".into());
            }
        }
        if targets.is_empty() {
            return Err("表示中のセルを選択してください".into());
        }
        let mut parser = crate::sheet_clipboard::formulas::Parser::with_limits(
            sheets.iter().map(|s| s.name.clone()).collect(),
            doc.sheet_cell_limits(),
        );
        let mut legacy = (doc.is_legacy_xls() && self.cell_input.starts_with('='))
            .then(|| formats::XlsFormulaCompiler::for_document(doc, sheets))
            .transpose()?;
        let mut changes = Vec::new();

        let mut bytes = 0usize;
        for (r, c) in targets {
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
                        cell.wrap_multiline_text();
                    }
                    sheet.track_cell_autofit_row(r, c);
                }
                next.recalculate();
            };
            if areas.iter().any(|&area| self.has_validation_in(area)) {
                // Evaluate dependent rules against the entire proposed edit.
                let mut next = doc.clone();
                apply(&mut next);
                for &area in &areas {
                    self.validate_block_values(index, &next, area, filter.as_deref(), true)?;
                }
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
        let append = plan_table_append(doc, index, table, 1)?;
        let next = last + 1;
        self.checkpoint_sheet_selection();
        append.apply(self.doc_mut(), index);
        self.recalculate_with_sheet_dimensions();
        self.persist();
        self.status = "テーブルに明細行を追加しました".into();
        Ok(Some((next, start)))
    }

    // Return true when protection owns Tab, even when no other input exists.
    // Never fall through to table expansion or a locked adjacent cell.
    pub(super) fn first_input_field(&mut self) -> Task<Message> {
        if self.doc().read_only || self.on_chart_sheet() { return Task::none(); }
        if let Some(task) = self.rejected_cell_input() { return task; }
        self.commit();
        let Content::Sheets(sheets) = &self.doc().content else { return Task::none() };
        let sheet = &sheets[self.sheet];
        if !sheet.cells_protected() { return Task::none(); }
        let (rows, columns) = self.doc().sheet_cell_limits();
        let visible = self.filtered_sheet_rows(sheet);
        // Start before A1, including when A1 itself is the only input field.
        let Some(next) = unlocked_entry_target(
            sheet, &[(1, 1, rows, columns)], (0, 0), (0, 1), visible.as_deref(),
        ) else {
            self.status = "入力できる表示セルがありません".into();
            return Task::none();
        };
        self.grid_extend_mode = false;
        self.select_cells(next, next);
        self.reveal_grid_cell(next);
        self.grid_quick_entry = true;
        self.status = "Enter で縦方向、Tab で横方向の入力欄へ移動します".into();
        self.focus_cell_input()
    }

    pub(super) fn protected_entry(&mut self, direction: (i32, i32)) -> bool {
        let Content::Sheets(sheets) = &self.doc().content else { return false };
        let sheet = &sheets[self.sheet];
        if !sheet.cells_protected() { return false; }
        let selected = self.entry_area.unwrap_or_else(|| self.selected_range());
        let (r, c) = self.selected;
        let multiple = !self.extra_areas.is_empty();
        let within = !multiple && (selected.0 != selected.2 || selected.1 != selected.3)
            && sheet.merged_area_at(r, c) != Some(selected);
        let limits = self.doc().sheet_cell_limits();
        let areas = if multiple {
            self.selected_areas()
        } else if within {
            vec![selected]
        } else {
            vec![(1, 1, limits.0, limits.1)]
        };
        let visible = self.filtered_sheet_rows(sheet);
        if let Some(next) = unlocked_entry_target(sheet, &areas, self.selected, direction, visible.as_deref()) {
            self.reveal_grid_cell(next);
            self.selected = next;
        } else {
            self.status = "ほかに入力できる表示セルがありません".into();
        }
        if !within { self.end = self.selected; }
        self.sync_cell();
        if multiple { self.extra_areas = areas; }
        self.entry_area = within.then_some(selected);
        true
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

// Enter sorts by column then row, Tab by row then column. Rank candidates
// relative to the cursor so overlapping selections never duplicate a stop.
fn unlocked_entry_target(
    sheet: &Sheet,
    areas: &[PrintArea],
    current: (u32, u32),
    (dy, dx): (i32, i32),
    filtered: Option<&std::collections::BTreeSet<u32>>,
) -> Option<(u32, u32)> {
    let backwards = dy < 0 || dx < 0;
    let order = |(r, c)| {
        let (a, b) = if dy != 0 { (c, r) } else { (r, c) };
        if backwards { (u32::MAX - a, u32::MAX - b) } else { (a, b) }
    };
    let rank = |pos| (order(pos) < order(current), order(pos));
    let row_visible = |r| filtered.is_none_or(|rows| rows.contains(&r))
        && !sheet.filtered_print_rows.contains(&r) && sheet.row_height(r) > 0.;
    let valid = |(r, c)| (r, c) != current && row_visible(r) && sheet.column_width(c) > 0.
        && sheet.input_field(r, c)
        && sheet.merged_area_at(r, c).is_none_or(|(a, b, _, _)| (a, b) == (r, c));
    let mut best = None;
    let mut offer = |pos| {
        if best.is_none_or(|old| rank(pos) < rank(old)) { best = Some(pos); }
    };
    for (address, cell) in &sheet.cells {
        if cell.style.unlocked && let Some(pos @ (r, c)) = parse_address(address)
            && areas.iter().any(|&(a,b,z,d)| (a..=z).contains(&r) && (b..=d).contains(&c))
            && valid(pos)
        {
            offer(pos);
        }
    }

    // Blank input fields can inherit an entire row or column. Along each
    // line the navigation order is monotone except where it wraps at the
    // cursor. Inspect just the first eligible field on either side.
    let mut line = |column: bool, fixed: u32, start: u32, end: u32| {
        let pivot = if column { current.0 } else { current.1 };
        let pos = |n| if column { (n, fixed) } else { (fixed, n) };
        // At the same row (Tab) or column (Enter) the other coordinate
        // decides whether the field precedes the cursor. Check it separately.
        if (start..=end).contains(&pivot) && valid(pos(pivot)) { offer(pos(pivot)); }
        for (lo, hi) in [(start, end.min(pivot.saturating_sub(1))), (start.max(pivot + 1), end)] {
            if lo > hi { continue; }
            let mut indices: Box<dyn DoubleEndedIterator<Item = u32> + '_> = if !column {
                Box::new(lo..=hi)
            } else if let Some(rows) = filtered {
                Box::new(rows.range(lo..=hi).copied())
            } else if sheet.has_sparse_visible_rows() {
                Box::new(sheet.heights.range(lo..=hi).map(|(&r, _)| r))
            } else {
                Box::new(lo..=hi)
            };
            let eligible = |&n: &u32| valid(pos(n));
            let next = if backwards { indices.rfind(eligible) } else { indices.find(eligible) };
            if let Some(n) = next { offer(pos(n)); }
        }
    };
    for &(top, left, bottom, right) in areas {
        for (&r, style) in sheet.row_styles.range(top..=bottom) {
            if style.unlocked && row_visible(r) { line(false, r, left, right); }
        }
        for (&c, style) in sheet.column_styles.range(left..=right) {
            if style.unlocked && sheet.column_width(c) > 0. { line(true, c, top, bottom); }
        }
    }
    best
}

#[test]
fn protected_entry_matches_visible_fields_for_both_axes_and_directions() {
    let mut sheet = Sheet::new("明細");
    sheet.sheet_protection = Some([1, 1, 1, 0]);
    for c in [2, 4] { sheet.column_styles.entry(c).or_default().unlocked = true; }
    for r in [2, 5] { sheet.row_styles.entry(r).or_default().unlocked = true; }
    sheet.ensure_cell(3, 1).style.unlocked = true;
    sheet.ensure_cell(2, 4).style.unlocked = false;
    sheet.row_styles.entry(4).or_default().unlocked = false;
    sheet.hidden_columns.insert(3);
    let filter = [1, 2, 3, 4, 5].into_iter().collect();
    let areas = [(1, 1, 6, 2), (2, 2, 5, 5)];
    for direction in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let mut fields = vec![(1,2), (2,1), (2,2), (2,5), (3,1), (3,2), (3,4),
                              (5,1), (5,2), (5,4), (5,5)];
        if direction.0 != 0 { fields.sort_by_key(|&(r,c)| (c,r)); }
        if direction.0 < 0 || direction.1 < 0 { fields.reverse(); }
        for (i, &pos) in fields.iter().enumerate() {
            assert_eq!(unlocked_entry_target(&sheet, &areas, pos, direction, Some(&filter)),
                Some(fields[(i + 1) % fields.len()]), "{direction:?} from {pos:?}");
        }
    }
}

struct TableAppend {
    resize: formats::pivot_cache::TableResize,
    styles: Vec<(u32, u32, Style)>,
}

impl TableAppend {
    fn apply(self, doc: &mut Document, index: usize) {
        self.resize.apply(doc, index);
        if let Content::Sheets(sheets) = &mut doc.content {
            for (row, col, style) in self.styles {
                sheets[index].ensure_cell(row, col).style = style;
            }
        }
    }
}

fn plan_table_append(
    doc: &Document,
    index: usize,
    table: crate::sheet_clipboard::sorting::SortTable,
    count: u32,
) -> crate::Result<TableAppend> {
    let (Content::Sheets(sheets), Some(package)) = (&doc.content, doc.package.as_deref()) else {
        return Err("XLSX テーブルを選択してください".into());
    };
    let sheet = &sheets[index];
    let (_, left, bottom, right) = table.area;
    let last = table.body.2;
    let target = bottom.checked_add(count).ok_or("行数が上限を超えています")?;
    if target > doc.sheet_cell_limits().0 || (last + 1..=target).any(|r| sheet.row_hidden(r)) {
        return Err("テーブルの下に表示できる行がありません".into());
    }
    if u64::from(count) * u64::from(right - left + 1) > crate::sheet_clipboard::MAX_CELLS {
        return Err("一度に追加できる明細は10万セルまでです".into());
    }
    if (bottom + 1..=target).any(|r| (left..=right).any(|c| {
        sheet.cell(r, c).is_some_and(formats::pivot_cache::has_table_cell_data)
    })) || formats::xlsx::has_cell_annotations(package, sheet, (bottom + 1, left, target, right))? {
        return Err("テーブル直下にデータ、メモまたはリンクがあるため行を追加できません".into());
    }
    let resize = formats::pivot_cache::resize_table_records(doc, index, table.area, target)?
        .ok_or("テーブルの行数を変更できません")?;
    let mut styles = Vec::new();
    for c in left..=right {
        if let Some(style) = sheet.cell_style(last, c) {
            for r in last + 1..=last + count {
                if r <= bottom || sheet.cell(r, c).is_none() {
                    styles.push((r, c, style.clone()));
                }
            }
        }
    }
    Ok(TableAppend { resize, styles })
}

/// Expand only for a block starting immediately after the last data row.
/// The caller passes a working copy so later validation can reject the entire paste.
pub(super) fn prepare_table_paste(
    doc: &mut Document,
    index: usize,
    at: (u32, u32),
    buffer: Option<&crate::sheet_clipboard::CopyBuffer>,
    text: &str,
) -> crate::Result<Vec<ConditionalRule>> {
    let (row, col) = at;
    let (Content::Sheets(sheets), Some(package)) = (&doc.content, doc.package.as_deref()) else {
        return Ok(Vec::new());
    };
    let sheet = &sheets[index];
    if row < 2 || !sheet.source_part.as_deref().is_some_and(|part| {
        package.parts.contains_key(&formats::charts::relpath(part))
    }) {
        return Ok(Vec::new());
    }
    let above = (row - 1, col, row - 1, col);
    let Ok(Some(table)) = crate::sheet_clipboard::sorting::table_sort_body(doc, sheet, above)
        else { return Ok(Vec::new()) };
    if table.body.2 + 1 != row || (table.area.2 < row && col != table.body.1) {
        return Ok(Vec::new());
    }
    let (height, width) = if let Some(buffer) = buffer {
        let area = buffer.area_at(at)?;
        (area.2 - row + 1, area.3 - col + 1)
    } else {
        let rows = crate::sheet_clipboard::parse_text(text)?;
        (rows.len() as u32, rows[0].len() as u32)
    };
    if height == 1 && width == 1 {
        return Ok(Vec::new());
    }
    if width > table.body.3 - col + 1 {
        return Err("貼り付ける明細がテーブルの右端を超えます".into());
    }
    let plan = plan_table_append(doc, index, table, height)?;
    let ranges = buffer.filter(|copy| copy.rules.is_empty()).map(|_| {
        sheet.conditional_rules.iter().map(|rule| rule.range.clone()).collect::<Vec<_>>()
    });
    plan.apply(doc, index);
    // Ordinary full-cell paste removes destination rules. Set aside the
    // newly extended ones when the clipboard supplies no replacement rules.
    let mut extended = Vec::new();
    if let Some(ranges) = ranges && let Content::Sheets(sheets) = &mut doc.content {
        let rules = &mut sheets[index].conditional_rules;
        for (rule, old) in std::mem::take(rules).into_iter().zip(ranges) {
            if rule.range == old {
                rules.push(rule);
            } else {
                extended.push(rule);
            }
        }
    }
    Ok(extended)
}

#[test]
fn range_targets_check_protection_and_array_results_only_on_visible_fields() {
    let doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(mut sheets) = doc.content else { unreachable!() };
    let sheet = &mut sheets[0];
    sheet.sheet_protection = Some([1, 0, 0, 0]);
    sheet.merges.push("A1:B1".into());
    sheet.ensure_cell(1, 1).style.unlocked = true;
    sheet.result_ranges.insert("A2".into(), (2, 1, 2, 3));
    let visible = [1].into_iter().collect();
    let area = (1, 1, 2, 3);
    let error = range_entry_targets(sheet, area, Some(&visible)).unwrap_err();
    assert!(error.contains("C1"), "{error}");
    sheet.ensure_cell(1, 3).style.unlocked = true;
    assert_eq!(range_entry_targets(sheet, area, Some(&visible)).unwrap(), [(1, 1), (1, 3)]);
    let error = range_entry_targets(sheet, area, None).unwrap_err();
    assert!(error.contains("A2:C2"), "{error}");
}
