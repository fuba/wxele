use super::*;

impl App {
    pub(super) fn commit_range(&mut self) -> crate::Result<()> {
        self.check_cell_input()?;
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
                    .map_or(input.is_empty(), |cell| cell.has_user_input(&input))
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
                changes.push((r, c, input));
            }
        }
        if count == 0 {
            return Err("表示中のセルを選択してください".into());
        }
        let changed = changes.len();
        if changed > 0 {
            self.checkpoint_sheet_selection();
            let Content::Sheets(sheets) = &mut self.doc_mut().content else {
                unreachable!()
            };
            let sheet = &mut sheets[index];
            for (r, c, input) in changes {
                sheet.ensure_cell(r, c).set_user_input(input);
                sheet.track_cell_autofit_row(r, c);
            }
            self.recalculate_with_sheet_dimensions();
            self.persist();
        }
        self.formula_reference = None;
        self.grid_text_selection = None;
        self.sync_cell();
        self.status = format!("{changed} セルを更新しました");
        Ok(())
    }
}
