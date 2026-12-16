use super::*;

// A space in both columns is an explicit boundary. Excel stores offsets in
// UTF-16 units, and the reading itself is the concatenation of the runs.
fn aligned_runs(base: &str, reading: &str) -> Vec<PhoneticRun> {
    use unicode_segmentation::UnicodeSegmentation;

    let whole = || vec![PhoneticRun {
        start: 0,
        end: base.encode_utf16().count(),
        text: reading.to_owned(),
    }];
    if !base.contains([' ', '　']) || !reading.contains([' ', '　'])
        || base.contains(['\n', '\r', '\t'])
    {
        return whole();
    }
    let mut parts = reading.split([' ', '　']).filter(|s| !s.is_empty());
    let mut runs = Vec::new();
    let mut start = None;
    let mut offset = 0;
    for cluster in base.graphemes(true).chain(std::iter::once(" ")) {
        if matches!(cluster, " " | "　") {
            if let Some(begin) = start.take() {
                let Some(text) = parts.next() else { return whole() };
                runs.push(PhoneticRun { start: begin, end: offset, text: text.to_owned() });
            }
        } else if start.is_none() {
            start = Some(offset);
        }
        offset += cluster.encode_utf16().count();
    }
    if runs.len() < 2 || parts.next().is_some() { whole() } else { runs }
}

impl App {
    pub(super) fn add_column_ruby(&mut self) -> crate::Result<()> {
        self.apply_column_ruby(false)
    }

    pub(super) fn apply_column_ruby(&mut self, update: bool) -> crate::Result<()> {
        if !self.cell_clipboard_available() || self.doc().read_only {
            return Ok(());
        }
        self.check_cell_input()?;
        self.commit();
        let (top, left, bottom, right) = self.selected_range();
        if right != left + 1 {
            return Err("親文字と読みの2列を選択してください".into());
        }
        let index = self.sheet;
        let legacy = self.is_legacy_xls();
        let Content::Sheets(sheets) = &self.doc().content else {
            return Ok(());
        };
        let sheet = &sheets[index];
        if sheet.column_width(left) <= 0. || sheet.column_width(right) <= 0. {
            return Err("両方の列を表示してください".into());
        }
        let visible = self.filtered_sheet_rows(sheet);
        let first_visible = match &visible {
            Some(rows) => rows.range(top..=bottom).copied().find(|&row| sheet.row_height(row) > 0.),
            None => sheet.visible_row_bounds(top, bottom).map(|(row, _)| row),
        };
        let mut changes = Vec::new();
        let mut unmatched = 0;
        for (key, cell) in &sheet.cells {
            let Some((row, col)) = parse_address(key) else {
                continue;
            };
            if col != left
                || !(top..=bottom).contains(&row)
                || cell.value_type != 2
                || cell.input.starts_with('=')
                || cell.has_current_phonetic() != update
                || sheet.row_height(row) <= 0.
                || visible.as_ref().is_some_and(|rows| !rows.contains(&row))
            {
                continue;
            }
            let Some(source) = sheet.cell(row, right) else {
                continue;
            };
            let reading = source.display.trim();
            if source.value_type != 2
                || reading.is_empty()
                || (Some(row) == first_visible
                    && matches!(
                        cell.display.trim(),
                        "氏名" | "名前" | "名称" | "親文字" | "商品名"
                    )
                    && matches!(
                        reading,
                        "よみ" | "読み" | "読み仮名" | "ふりがな" | "フリガナ" | "カナ" | "ルビ"
                    ))
            {
                continue;
            }
            let base = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
            if base.trim().is_empty() {
                continue;
            }
            let runs = aligned_runs(base, reading);
            if update {
                // A whole-cell reading may have no explicit offsets in BIFF.
                let same_spans = if cell.phonetic_runs.is_empty() {
                    runs.len() == 1 && runs[0].start == 0 && runs[0].end == base.encode_utf16().count()
                } else {
                    runs.iter().map(|r| (r.start, r.end))
                        .eq(cell.phonetic_runs.iter().map(|r| (r.start, r.end)))
                };
                if !same_spans {
                    unmatched += 1;
                    continue;
                }
                if cell.phonetic_runs == runs || whole_cell_phonetic(cell) == Some(reading) {
                    continue;
                }
            }
            let units: usize = runs.iter().map(|run| run.text.encode_utf16().count()).sum();
            if !valid_sheet_phonetic_reading(reading)
                || (legacy && 10 + 6 * runs.len() + 2 * units > usize::from(u16::MAX))
            {
                return Err(format!(
                    "{} の読み仮名を確認してください",
                    address(row, right)
                ));
            }
            if sheet.merged_area_at(row, left).is_some()
                || sheet.merged_area_at(row, right).is_some()
            {
                return Err(format!("{} 行目の結合を解除してください", row));
            }
            sheet.check_cell_write(row, left)?;
            changes.push((row, runs));
        }
        let count = changes.len();
        if count == 0 && update {
            return Err(format!("更新できるルビがありません（親文字の範囲が異なるセル {unmatched} 件）"));
        }
        if count == 0 {
            return Err("追加できるルビがありません。左列に未設定の文字列、右列に読み仮名を用意してください".into());
        }
        self.checkpoint_sheet_selection();
        let Content::Sheets(sheets) = &mut self.doc_mut().content else {
            unreachable!()
        };
        let sheet = &mut sheets[index];
        let defaults = sheet.phonetic_defaults.clone();
        for (row, runs) in changes {
            let cell = sheet.ensure_cell(row, left);
            cell.original_input = Some(cell.input.clone());
            cell.xls_phonetic_extension = None;
            cell.phonetic_text = Some(runs.iter().map(|run| run.text.as_str()).collect());
            cell.phonetic_runs = runs;
            if !update {
                if let Some(defaults) = defaults.clone() {
                    defaults.apply_to_new_reading(cell);
                }
                if legacy && cell.phonetic_font.is_none() {
                    cell.phonetic_font = Some(cell.default_phonetic_font());
                }
                cell.show_phonetic = true;
                cell.phonetic_visibility = Some(true);
            }
            cell.phonetic_edited = true;
            sheet.track_cell_autofit_row(row, left);
        }
        self.doc_mut().recalculate();
        self.sync_cell();
        self.refresh_sheet_dimensions(Some(index));
        self.clear_output_pagination();
        self.persist();
        self.status = if !update {
            format!("{count} 件のルビを追加しました")
        } else if unmatched > 0 {
            format!("{count} 件更新、親文字の範囲が異なる {unmatched} 件は変更しませんでした")
        } else {
            format!("{count} 件のルビを更新しました")
        };
        Ok(())
    }
}
