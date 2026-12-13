use super::*;

impl App {
    pub(super) fn fill_blanks(&mut self) -> crate::Result<usize> {
        let doc = self.doc();
        let Content::Sheets(sheets) = &doc.content else {
            return Ok(0);
        };
        let sheet = &sheets[self.sheet];
        let area = self.selected_range();
        let (top, left, bottom, right) = area;
        let filter = self.filtered_sheet_rows(sheet);
        let columns: Vec<_> = (left..=right)
            .filter(|&c| sheet.column_width(c) > 0.)
            .collect();
        if columns.is_empty() {
            return Ok(0);
        }
        let mut sources = vec![None; columns.len()];
        let mut parser = crate::sheet_clipboard::formulas::Parser::with_limits(
            sheets.iter().map(|s| s.name.clone()).collect(),
            doc.sheet_cell_limits(),
        );
        let mut legacy = None;
        let mut count = 0u64;
        let mut bytes = 0usize;
        let mut changes = Vec::new();
        for r in top..=bottom {
            if filter.as_ref().is_some_and(|rows| !rows.contains(&r)) || sheet.row_height(r) <= 0. {
                continue;
            }
            count += columns.len() as u64;
            if count > crate::sheet_clipboard::MAX_CELLS {
                return Err("空欄補完は表示中の10万セルまでです".into());
            }
            for (&c, source) in columns.iter().zip(&mut sources) {
                if sheet.merged_area_at(r, c).is_some() {
                    return Err("空欄補完の前にセル結合を解除してください".into());
                }
                if let Some(cell) = sheet.cell(r, c).filter(|cell| !cell.input.is_empty()) {
                    let extra = if cell.phonetic_text.is_some() || !cell.rich_text_runs.is_empty() {
                        serde_json::to_vec(cell).map_err(|e| e.to_string())?.len()
                    } else {
                        cell.style.number_format.len()
                    };
                    *source = Some((r, cell, extra));
                    continue;
                }
                let Some((from, cell, extra)) = *source else {
                    continue;
                };
                let input = if cell.input.starts_with('=') {
                    let shifted = parser.shift_cell(
                        &cell.input,
                        (&sheet.name, from, c),
                        (&sheet.name, r, c),
                        true,
                        doc.is_legacy_xls(),
                    )?;
                    if doc.is_legacy_xls() {
                        if legacy.is_none() {
                            legacy = Some(formats::XlsFormulaCompiler::for_document(doc, sheets)?);
                        }
                        if let Some(compiler) = &mut legacy {
                            compiler.check_cell(&shifted, &sheet.name, r, c)?;
                        }
                    }
                    shifted
                } else {
                    cell.input.clone()
                };
                bytes += input.len() + extra;
                if bytes > 32 * 1024 * 1024 {
                    return Err("空欄補完のデータが大きすぎます".into());
                }
                changes.push((r, c, cell, input));
            }
        }
        let n = changes.len();
        if n == 0 {
            return Ok(0);
        }
        crate::sheet_clipboard::sorting::source_guard(doc, sheet, area)?;
        let mut next = doc.clone();
        let Content::Sheets(sheets) = &mut next.content else {
            unreachable!()
        };
        let target = &mut sheets[self.sheet];
        for (r, c, src, input) in changes {
            let cell = target.ensure_cell(r, c);
            if cell.style.number_format == "General" || cell.style.number_format.is_empty() {
                cell.style
                    .number_format
                    .clone_from(&src.style.number_format);
            }
            cell.set_input(input);
            if src.original_input.as_ref() == Some(&cell.input) && src.input == cell.input {
                if !src.rich_text_runs.is_empty() {
                    cell.original_input = Some(cell.input.clone());
                    cell.rich_text_runs.clone_from(&src.rich_text_runs);
                    cell.rich_text_edited = true;
                }
                if src.phonetic_text.is_some() {
                    cell.original_input = Some(cell.input.clone());
                    cell.phonetic_text.clone_from(&src.phonetic_text);
                    cell.phonetic_runs.clone_from(&src.phonetic_runs);
                    cell.phonetic_font.clone_from(&src.phonetic_font);
                    cell.show_phonetic = src.show_phonetic;
                    cell.phonetic_visibility = src.phonetic_visibility;
                    cell.phonetic_alignment = src.phonetic_alignment;
                    cell.phonetic_type = src.phonetic_type;
                    cell.xls_phonetic_extension
                        .clone_from(&src.xls_phonetic_extension);
                    cell.phonetic_edited = true;
                }
            }
            target.track_cell_autofit_row(r, c);
        }
        next.recalculate();
        if self.has_validation_in(area) {
            self.validate_block(self.sheet, &next, area, filter.as_deref(), true)?;
        }
        self.checkpoint_sheet_selection();
        next.dirty = true;
        self.tabs[self.active].doc = next;
        self.refresh_automatic_sheet_dimensions();
        self.sync_cell();
        self.persist();
        Ok(n)
    }
}
