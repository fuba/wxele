use super::*;

impl App {
    pub(super) fn add_column_ruby(&mut self) -> crate::Result<()> {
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
        let mut changes = Vec::new();
        for (key, cell) in &sheet.cells {
            let Some((row, col)) = parse_address(key) else {
                continue;
            };
            if col != left
                || !(top..=bottom).contains(&row)
                || cell.value_type != 2
                || cell.input.starts_with('=')
                || cell.has_current_phonetic()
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
                || (row == top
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
            if !valid_sheet_phonetic_reading(reading)
                || (legacy && 16 + 2 * reading.encode_utf16().count() > usize::from(u16::MAX))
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
            changes.push((
                row,
                PhoneticRun {
                    start: 0,
                    end: base.encode_utf16().count(),
                    text: reading.to_owned(),
                },
            ));
        }
        let count = changes.len();
        if count == 0 {
            return Err("追加できるルビがありません。左列に未設定の文字列、右列に読み仮名を用意してください".into());
        }
        self.checkpoint_sheet_selection();
        let Content::Sheets(sheets) = &mut self.doc_mut().content else {
            unreachable!()
        };
        let sheet = &mut sheets[index];
        let defaults = sheet.phonetic_defaults.clone();
        for (row, run) in changes {
            let cell = sheet.ensure_cell(row, left);
            cell.original_input = Some(cell.input.clone());
            cell.xls_phonetic_extension = None;
            cell.phonetic_text = Some(run.text.clone());
            cell.phonetic_runs = vec![run];
            if let Some(defaults) = defaults.clone() {
                defaults.apply_to_new_reading(cell);
            }
            if legacy && cell.phonetic_font.is_none() {
                cell.phonetic_font = Some(cell.default_phonetic_font());
            }
            cell.show_phonetic = true;
            cell.phonetic_visibility = Some(true);
            cell.phonetic_edited = true;
            sheet.track_cell_autofit_row(row, left);
        }
        self.doc_mut().recalculate();
        self.sync_cell();
        self.refresh_sheet_dimensions(Some(index));
        self.clear_output_pagination();
        self.persist();
        self.status = format!("{count} 件のルビを追加しました");
        Ok(())
    }
}
