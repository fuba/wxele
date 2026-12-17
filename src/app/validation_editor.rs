use super::*;
use formats::{Element as Xml, Node};

pub(super) const TYPES: [&str; 6] = ["リスト", "整数", "小数", "日付", "時刻", "文字数"];

#[derive(Default)]
pub(super) struct Draft {
    pub kind: usize,
    pub first: String,
    pub last: String,
}

fn area_text(areas: &[PrintArea]) -> String {
    areas.iter().map(|&(a,c,z,d)| format!("{}:{}", address(a,c), address(z,d)))
        .collect::<Vec<_>>().join(" ")
}

// OOXML expressions are relative to the first listed cell. The surviving
// pieces stay in source order, which matters for disjoint validation ranges.
fn reanchor(
    rule: &mut Xml, doc: &Document, sheet: &str, old: PrintArea, new: PrintArea,
) -> crate::Result<()> {
    if old.0 == new.0 && old.1 == new.1 { return Ok(()); }
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let mut parser = crate::sheet_clipboard::formulas::Parser::with_limits(
        sheets.iter().map(|s| s.name.clone()).collect(), doc.sheet_cell_limits(),
    );
    for key in ["formula1", "formula2"] {
        let Some(formula) = rule.child_mut(key) else { continue };
        let value = formula.text();
        let text = value.trim();
        if text.is_empty() || text.parse::<f64>().is_ok()
            || text.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                .is_some_and(|s| !s.contains('"'))
        {
            continue;
        }
        if formula.elements().next().is_some() {
            return Err("拡張された入力規則の数式は分割できません".into());
        }
        let input = if text.starts_with('=') { text.to_owned() } else { format!("={text}") };
        let shifted = parser.shift_cell(&input, (sheet, old.0, old.1), (sheet, new.0, new.1), true, true)
            .map_err(|_| "入力規則の参照先を維持できません。規則の適用範囲全体を選択してください")?;
        if shifted.contains("#REF!") {
            return Err("入力規則の参照がシートの範囲外になるため分割できません".into());
        }
        let output = if text.starts_with('=') { shifted.as_str() } else { &shifted[1..] };
        if output != text { formula.children = vec![Node::Text(output.to_owned())]; }
    }
    Ok(())
}

fn list_source(doc: &mut Document, owner: usize, text: &str) -> crate::Result<String> {
    use crate::defined_names::{self, Entry, Key};
    let validate = |input: &str| -> crate::Result<PrintArea> {
        let area = range(input).ok_or("リストにはセル範囲または範囲名を指定してください")?;
        let (a,c,z,d) = area;
        if (a != z && c != d) || (z-a).max(d-c) >= 32767 {
            return Err("候補は1行または1列で32,767セル以内にしてください".into());
        }
        Ok(area)
    };
    if range(text).is_some() {
        validate(text)?;
        return Ok(text.into());
    }
    let Content::Sheets(sheets) = &doc.content else { return Err("表計算専用です".into()) };
    let entries = defined_names::list(doc)?;
    let lookup = |name: &str| sheets.iter().enumerate()
        .find(|(_, sheet)| crate::model::sheet_names_match(&sheet.name, name))
        .ok_or_else(|| format!("候補シート「{name}」がありません"));
    let Some((name, input)) = crate::model::split_sheet_reference(text) else {
        let entry = [Some(owner), None].into_iter().find_map(|scope| {
            entries.iter().find(|e| e.key.scope == scope
                && crate::model::sheet_names_match(&e.key.name, text))
        }).ok_or("候補の範囲名がありません")?;
        let source = entry.formula.as_deref().ok_or("候補の参照範囲がありません")?
            .trim().trim_start_matches('=').trim();
        let cells = if let Some((name, cells)) = crate::model::split_sheet_reference(source) {
            lookup(&name)?;
            cells
        } else { source };
        validate(cells)?;
        return Ok(entry.key.name.clone());
    };
    let (index, sheet) = lookup(&name)?;
    let (a,c,z,d) = validate(input)?;
    if owner == index { return Ok(input.into()); }
    // A workbook name keeps a cross-sheet list usable in Excel. Bind the
    // master range absolutely so every input row offers the same choices.
    let formula = format!("'{}'!${}${}:${}${}", sheet.name.replace('\'', "''"),
        crate::model::column_heading(c, false), a, crate::model::column_heading(d, false), z);
    let occupied: std::collections::HashSet<_> = entries.iter()
        .map(|e| e.key.name.to_lowercase()).collect();
    for entry in &entries {
        if entry.hidden && entry.key.scope.is_none()
            && entry.key.name.starts_with("_WxeleList_")
            && entry.formula.as_deref() == Some(formula.as_str())
            && !entries.iter().any(|e| e.key.scope == Some(owner)
                && e.key.name.eq_ignore_ascii_case(&entry.key.name))
        {
            return Ok(entry.key.name.clone());
        }
    }
    let name = (1..).map(|i| format!("_WxeleList_{i}"))
        .find(|n| !occupied.contains(&n.to_lowercase())).unwrap();
    if doc.is_legacy_xls() && doc.package.is_none() {
        if doc.xls_workbook_protection.is_some_and(|p| p.structure_locked()) {
            return Err("ブック構造が保護されています".into());
        }
        doc.xls_defined_names.push(XlsDefinedName {
            name: name.clone(), scope: None, formula: Some(formula), hidden: true,
        });
    } else {
        defined_names::apply(doc, None, Entry {
            key: Key { name: name.clone(), scope: None }, formula: Some(formula), hidden: true,
        })?;
    }
    Ok(name)
}

impl Draft {
    fn formulas(&self, doc: &mut Document, index: usize) -> crate::Result<(String, String)> {
        let first = self.first.trim();
        if self.kind == 0 {
            if let Some(text) = first.strip_prefix('=') {
                let text = text.trim();
                return Ok((list_source(doc, index, text)?, String::new()));
            }
            let items = first.split([',','、','，']).map(str::trim).collect::<Vec<_>>();
            let text = items.join(",");
            if items.contains(&"") || text.contains(['"', '\n', '\r']) || text.encode_utf16().count() > 255 {
                return Err("候補をカンマで区切り、空欄や引用符を含めず255文字以内で入力してください".into());
            }
            return Ok((format!("\"{text}\""), String::new()));
        }
        let bound = |input: &str| -> crate::Result<String> {
            let text = input.trim();
            if text.is_empty() { return Ok(String::new()); }
            let text = text.strip_prefix('=').unwrap_or(text).trim();
            if parse_address(text).is_some() { return Ok(text.to_owned()); }
            let number = match self.kind {
                3 => crate::date_format::imported_date(text, doc.date_system).map(|v| v.0),
                4 => crate::date_format::typed_time(text).map(|v| v.0),
                _ => None,
            };
            let x = number.as_deref().unwrap_or(text).parse::<f64>()
                .ok().filter(|x| x.is_finite()).ok_or("上下限の値またはセル参照を確認してください")?;
            if matches!(self.kind, 1 | 5) && x.fract() != 0. {
                return Err("整数で指定してください".into());
            }
            if self.kind == 5 && x < 0. { return Err("文字数は0以上にしてください".into()); }
            if self.kind == 4 && !(0.0..1.0).contains(&x) { return Err("時刻は0:00から23:59:59で指定してください".into()); }
            Ok(x.to_string())
        };
        let pair = (bound(first)?, bound(&self.last)?);
        if pair.0.is_empty() && pair.1.is_empty() {
            return Err("下限または上限を指定してください".into());
        }
        if let (Ok(a), Ok(b)) = (pair.0.parse::<f64>(), pair.1.parse::<f64>()) && a > b {
            return Err("下限が上限を超えています".into());
        }
        Ok(pair)
    }

    fn rule(&self, parent: &Xml, pair: (String, String), selected: &[PrintArea]) -> crate::Result<Xml> {
        let (first, last) = pair;
        let mut node = parent.new_child("dataValidation");
        node.set("type", ["list","whole","decimal","date","time","textLength"][self.kind]);
        node.set("allowBlank", "1");
        node.set("showErrorMessage", "1");
        node.set("sqref", &area_text(selected));
        if self.kind != 0 {
            node.set("operator", if first.is_empty() { "lessThanOrEqual" }
                else if last.is_empty() { "greaterThanOrEqual" } else { "between" });
        }
        for (key, text) in ["formula1","formula2"].into_iter().zip(
            [first, last].into_iter().filter(|s| !s.is_empty())
        ) {
            let mut child = node.new_child(key);
            child.children.push(Node::Text(text));
            node.push(child);
        }
        Ok(node)
    }

    fn edit(&self, doc: &Document, index: usize, selected: &[PrintArea], clear: bool) -> crate::Result<Document> {
        let Content::Sheets(ss) = &doc.content else { return Err("表計算専用です".into()) };
        let sheet = &ss[index];
        if doc.read_only || sheet.cells_protected() || sheet.chart_sheet_print.is_some() {
            return Err("読み取り専用・保護中・グラフのシートでは入力規則を変更できません".into());
        }
        let legacy = doc.is_legacy_xls() && doc.package.is_none();
        let mut next = if !legacy && (doc.package.is_none() || sheet.source_part.is_none()) {
            formats::materialize_sheet_edit(doc)?
        } else { doc.clone() };
        let pair = if clear { None } else { Some(self.formulas(&mut next, index)?) };
        let Content::Sheets(ss) = &mut next.content else { unreachable!() };
        let sheet = &mut ss[index];
        let mut root = if legacy { Xml::new("worksheet") } else {
            next.package.as_ref().unwrap().get(sheet.source_part.as_deref().ok_or("シートがありません")?)?
        };
        if root.child("extLst").is_some_and(|ext| ext.elements().any(|e|
            e.elements().any(|v| v.local() == "dataValidations"))) {
            return Err("拡張入力規則があるシートは変更できません".into());
        }
        let mut rules = if legacy && !sheet.xls_validation.is_empty() {
            formats::xls_validation::rules_named(sheet, &root, &next.xls_defined_names)?
        } else {
            root.child("dataValidations").cloned().unwrap_or_else(|| root.new_child("dataValidations"))
        };
        let mut removed = 0;
        let mut kept = Vec::new();
        let mut raw = Vec::new();
        let mut ordinal = 0;
        for mut child in std::mem::take(&mut rules.children) {
            if let Node::Element(rule) = &mut child && rule.local() == "dataValidation" {
                ordinal += 1;
                let areas = rule.attr("sqref").ok_or("適用範囲がありません")?.split_whitespace()
                    .map(range).collect::<Option<Vec<_>>>().ok_or("適用範囲を解釈できません")?;
                let remaining: Vec<_> = areas.iter()
                    .flat_map(|&area| uncovered_print_areas(area, selected)).collect();
                if remaining != areas {
                    removed += 1;
                    if remaining.is_empty() { continue; }
                    if legacy {
                        raw.push(formats::xls_validation::retarget(
                            &sheet.xls_validation[ordinal], areas.len(), &remaining,
                        ).ok_or("分割後の入力規則が旧 XLS の上限を超えます")?);
                    } else {
                        reanchor(rule, doc, &sheet.name, areas[0], remaining[0])?;
                        rule.set("sqref", &area_text(&remaining));
                    }
                } else if legacy {
                    raw.push(sheet.xls_validation[ordinal].clone());
                }
            }
            kept.push(child);
        }
        rules.children = kept;
        if let Some(pair) = pair {
            let rule = self.rule(&rules, pair, selected)?;
            if legacy { raw.push(formats::xls_validation::encode_named(&rule, &next.xls_defined_names).ok_or("旧 XLS の参照や範囲の制限を確認してください")?); }
            rules.push(rule);
        } else if removed == 0 {
            return Err("選択範囲に入力規則はありません".into());
        }
        if legacy {
            let mut header = sheet.xls_validation.first().cloned().unwrap_or_else(|| vec![0; 18]);
            header[10..14].fill(255);
            header[14..].copy_from_slice(&(raw.len() as u32).to_le_bytes());
            sheet.xls_validation.clear();
            if !raw.is_empty() {
                sheet.xls_validation.push(header);
                sheet.xls_validation.extend(raw);
                formats::xls_validation::rules_named(sheet, &root, &next.xls_defined_names)?;
            }
        } else {
            let count = rules.elements().count();
            if count == 0 { root.remove("dataValidations"); }
            else {
                rules.set("count", &count.to_string());
                formats::xlsx::replace_ordered(&mut root, rules);
            }
            std::sync::Arc::make_mut(next.package.as_mut().unwrap()).put(sheet.source_part.as_ref().unwrap(), &root);
        }
        Ok(next)
    }
}

impl App {
    pub(super) fn apply_validation(&mut self, clear: bool) {
        self.commit();
        match self.validation_draft.edit(self.doc(), self.sheet, &self.selected_areas(), clear) {
            Err(message) => self.status = message,
            Ok(next) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = next;
                self.persist();
                self.status = if clear { "入力規則を解除しました" }
                    else { "入力規則を設定しました（空白を許可・無効な入力は停止）" }.into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_details_rebases_rules_and_keeps_existing_restrictions() {
        use crate::sheet_clipboard::CopyBuffer;
        for ext in ["xls","xlsx"] {
            let path = std::env::temp_dir().join(format!("wxele-dv-copy-{}.{ext}", new_chart_id()));
            let mut doc = Document::new(Kind::Spreadsheet);
            let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
            for row in 1..=7 {
                ss[0].ensure_cell(row, 7).set_user_input(format!("地域{row}"));
                ss[0].ensure_cell(row, 8).set_user_input(row.to_string());
            }
            ss[0].ensure_cell(2, 2).set_user_input("1".into());
            doc.recalculate();
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            for (kind, first, last, area) in [
                (0, "=$G1:$H1", "", (1,1,2,1)),
                (1, "1", "$H1", (1,2,2,2)),
                (0, "継続、完了", "", (1,3,2,3)),
                (1, "1", "2", (5,2,5,2)),
            ] {
                doc = Draft { kind, first: first.into(), last: last.into() }
                    .edit(&doc, 0, &[area], false).unwrap();
            }
            let buffer = CopyBuffer::copy(&doc, 0, (2,1,2,3)).unwrap();
            let visible = [4,5,7].into_iter().collect();
            buffer.paste_in_selection(&mut doc, 0, (4,1,7,3), (4,1), true, Some(&visible)).unwrap();
            formats::save(&mut doc, &path).unwrap();
            let mut app = App::from_tabs(
                vec![Tab::new(formats::open(&path).unwrap())], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-dv-copy.png")),
            );
            std::fs::remove_file(path).unwrap();
            for row in [4,5,7] {
                app.select_cells((row,1), (row,1));
                assert_eq!(app.list_choices().unwrap(), [format!("地域{row}"), row.to_string()]);
                app.select_cells((row,3), (row,3));
                assert_eq!(app.list_choices().unwrap(), ["継続","完了"]);
                let limit = if row == 5 { 2 } else { row };
                assert!(app.check_list_value(0,row,2,&limit.to_string()).is_ok());
                assert!(app.check_list_value(0,row,2,&(limit+1).to_string()).is_err());
            }
            app.select_cells((6,1), (6,1));
            assert!(app.list_choices().is_none());
            assert!(app.check_list_value(0,6,2,"999").is_ok());
            let mut other = Document::new(Kind::Spreadsheet);
            buffer.paste(&mut other, 0, (3,1), false).unwrap();
            app.tabs[0].doc = other;
            app.sync_cell();
            app.select_cells((3,3), (3,3));
            assert_eq!(app.list_choices().unwrap(), ["継続","完了"]);
        }
    }

    #[test]
    fn cut_tracks_validation_sources_and_keeps_relative_offsets_per_piece() {
        use crate::sheet_clipboard::{move_range, move_range_between};
        for ext in ["xls", "xlsx"] {
            let path = std::env::temp_dir().join(format!("wxele-dv-ref-{}.{ext}", new_chart_id()));
            let mut doc = Document::new(Kind::Spreadsheet);
            let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
            ss.push(Sheet::new("転記先"));
            for row in 1..=3 {
                ss[0].ensure_cell(row,7).set_user_input(format!("地域{row}"));
                ss[0].ensure_cell(row,8).set_user_input(row.to_string());
            }
            doc.recalculate();
            formats::save(&mut doc, &path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            for (kind, first, last, area) in [
                (0, "=$G1:$H1", "", (1,1,3,1)),
                (1, "1", "$H1", (1,2,3,2)),
                (0, "=$G$1:$G$3", "", (1,3,3,3)),
            ] {
                doc = Draft { kind, first: first.into(), last: last.into() }
                    .edit(&doc, 0, &[area], false).unwrap();
            }
            assert!(move_range(&mut doc, 0, (1,7,1,7), (9,7)).is_err());
            assert!(move_range_between(&mut doc, 0, 1, (1,3,3,3), (1,3)).is_err());
            move_range(&mut doc, 0, (1,1,1,2), (6,4)).unwrap();
            move_range(&mut doc, 0, (1,7,3,8), (4,10)).unwrap();
            move_range(&mut doc, 0, (9,1,9,1), (10,1)).unwrap();
            formats::save(&mut doc, &path).unwrap();
            let doc = formats::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            let mut app = App::from_tabs(
                vec![Tab::new(doc)], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-dv-ref.png")),
            );
            for (r,c,n) in [(6,4,1), (2,1,2), (3,1,3)] {
                app.select_cells((r,c), (r,c));
                assert_eq!(app.list_choices().unwrap(), [format!("地域{n}"), n.to_string()]);
                assert!(app.check_list_value(0,r,c+1,&n.to_string()).is_ok());
                assert!(app.check_list_value(0,r,c+1,&(n+1).to_string()).is_err());
            }
            app.select_cells((2,3), (2,3));
            assert_eq!(app.list_choices().unwrap(), ["地域1", "地域2", "地域3"]);
            assert!(app.check_list_value(0,1,1,"別").is_ok());
        }
    }

    #[test]
    fn cut_moves_partial_rules_across_overlaps_and_sheets() {
        for ext in ["xls", "xlsx"] {
            let path = std::env::temp_dir().join(format!("wxele-dv-transfer-{}.{ext}", new_chart_id()));
            let mut doc = Document::new(Kind::Spreadsheet);
            let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
            ss.push(Sheet::new("転記先"));
            ss[0].ensure_cell(2, 1).set_user_input("確認".into());
            doc.recalculate();
            formats::save(&mut doc, &path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            let list = Draft { first: "確認、確定".into(), ..Draft::default() };
            doc = list.edit(&doc, 0, &[(1,1,5,1)], false).unwrap();
            let limit = Draft { kind: 1, first: "1".into(), last: "10".into() };
            doc = limit.edit(&doc, 1, &[(3,2,3,2)], false).unwrap();
            crate::sheet_clipboard::move_range(&mut doc, 0, (2,1,3,1), (3,1)).unwrap();
            crate::sheet_clipboard::move_range_between(&mut doc, 0, 1, (3,1,5,1), (2,2)).unwrap();
            formats::save(&mut doc, &path).unwrap();
            let doc = formats::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            let app = App::from_tabs(
                vec![Tab::new(doc)], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-dv-transfer.png")),
            );
            let Content::Sheets(ss) = &app.doc().content else { unreachable!() };
            assert_eq!(ss[1].cells["B2"].input, "確認");
            assert!(app.check_list_value(0,1,1,"別").is_err());
            for row in 2..=5 {
                assert!(app.check_list_value(0,row,1,"別").is_ok(), "{ext} A{row}");
            }
            for row in [2,4] {
                assert!(app.check_list_value(1,row,2,"確認").is_ok());
                assert!(app.check_list_value(1,row,2,"別").is_err(), "{ext} B{row}");
            }
            assert!(app.check_list_value(1,3,2,"9").is_ok());
            assert!(app.check_list_value(1,3,2,"11").is_err());
        }
    }

    #[test]
    fn cut_into_fixed_limits_can_retry_after_rejection_and_undo() {
        for ext in ["xls","xlsx"] {
            let path = std::env::temp_dir().join(format!("wxele-dv-cut-{}.{ext}", new_chart_id()));
            let mut doc = Document::new(Kind::Spreadsheet);
            let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
            ss[0].ensure_cell(1,1).set_user_input("12".into());
            doc.recalculate();
            formats::save(&mut doc, &path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            for (col, limit) in [(2, "10"), (3, "12")] {
                let draft = Draft { kind: 1, first: "1".into(), last: limit.into() };
                doc = draft.edit(&doc, 0, &[(1,col,4,col)], false).unwrap();
            }
            let list = Draft { first: "未確認、確定".into(), ..Draft::default() };
            doc = list.edit(&doc, 0, &[(1,4,4,4)], false).unwrap();
            let mut app = App::from_tabs(
                vec![Tab::new(doc)], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-dv-cut.png")),
            );
            app.select_cells((1,1), (1,1));
            let _ = app.update(Message::Cut);
            let (_, token, buffer) = app.sheet_clipboard.as_ref().unwrap();
            let paste = Message::PastedRich(buffer.text().into(), Some(buffer.html(token)));
            for col in [2,4] {
                app.select_cells((1,col), (1,col));
                let _ = app.update(paste.clone());
                assert!(app.status.contains(&address(1,col)), "{ext}: {}", app.status);
                assert!(app.tabs[0].undo.is_empty());
                assert!(!app.sheet_clipboard.as_ref().unwrap().2.cut_finished);
            }
            app.select_cells((1,3), (1,3));
            let _ = app.update(paste);
            assert_eq!(app.tabs[0].undo.len(), 1, "{ext}: {}", app.status);
            let Content::Sheets(ss) = &app.doc().content else { unreachable!() };
            assert_eq!(ss[0].cells["C1"].input, "12");
            assert!(ss[0].cell(1,1).is_none());
            assert!(app.check_list_value(0,1,3,"13").is_err());
            let _ = app.update(Message::Undo);
            let Content::Sheets(ss) = &app.doc().content else { unreachable!() };
            assert_eq!(ss[0].cells["A1"].input, "12");
            assert!(ss[0].cell(1,3).is_none());
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn insert_and_delete_invoice_details_keep_validation_after_save() {
        use crate::sheet_edit::{Action::*, Axis::*, apply};
        for ext in ["xls", "xlsx"] {
            let path = std::env::temp_dir().join(format!("wxele-dv-rows-{}.{ext}", new_chart_id()));
            let mut doc = Document::new(Kind::Spreadsheet);
            let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
            for row in 2..=5 {
                ss[0].ensure_cell(row, 6).set_user_input(format!("商品{row}"));
                ss[0].ensure_cell(row, 7).set_user_input(row.to_string());
            }
            doc.recalculate();
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            for (kind, first, last, col) in [
                (0, "未確認、確定", "", 1),
                (0, "=$F2:$G2", "", 2),
                (1, "1", "G2", 3),
            ] {
                let draft = Draft { kind, first: first.into(), last: last.into() };
                doc = draft.edit(&doc, 0, &[(2,col,5,col)], false).unwrap();
            }
            apply(&mut doc, 0, Row, Insert, 3, 2).unwrap();
            apply(&mut doc, 0, Column, Insert, 5, 1).unwrap();
            apply(&mut doc, 0, Row, Delete, 2, 1).unwrap();
            apply(&mut doc, 0, Column, Delete, 4, 2).unwrap();
            formats::save(&mut doc, &path).unwrap();
            let mut app = App::from_tabs(
                vec![Tab::new(formats::open(&path).unwrap())], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-dv-rows.png")),
            );
            for row in 2..=6 {
                app.select_cells((row,1), (row,1));
                assert_eq!(app.list_choices().unwrap(), ["未確認","確定"], "{ext} {row}");
            }
            app.select_cells((7,1), (7,1));
            assert!(app.list_choices().is_none());
            for row in 4..=6 {
                app.select_cells((row,2), (row,2));
                assert_eq!(app.list_choices().unwrap(), [format!("商品{}", row-1), (row-1).to_string()]);
                assert!(app.check_list_value(0, row, 3, &(row-1).to_string()).is_ok());
                assert!(app.check_list_value(0, row, 3, &row.to_string()).is_err(), "{ext} {row}");
            }
            apply(&mut app.tabs[0].doc, 0, Column, Delete, 1, 1).unwrap();
            formats::save(&mut app.tabs[0].doc, &path).unwrap();
            app.tabs[0].doc = formats::open(&path).unwrap();
            app.sync_cell();
            app.select_cells((4,1), (4,1));
            assert_eq!(app.list_choices().unwrap(), ["商品3","3"]);
            assert!(app.check_list_value(0, 4, 2, "4").is_err());
            apply(&mut app.tabs[0].doc, 0, Row, Delete, 2, 5).unwrap();
            formats::save(&mut app.tabs[0].doc, &path).unwrap();
            app.tabs[0].doc = formats::open(&path).unwrap();
            assert!(app.list_choices().is_none());
            assert!(app.check_list_value(0, 4, 2, "4").is_ok());
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn splitting_disjoint_validation_cannot_turn_a_relative_bound_into_ref_error() {
        let doc = Document::new(Kind::Spreadsheet);
        let draft = Draft { kind: 1, first: "A1".into(), last: String::new() };
        let doc = draft.edit(&doc, 0, &[(4,4,4,4), (1,1,1,1)], false).unwrap();
        assert!(draft.edit(&doc, 0, &[(4,4,4,4)], true).is_err());
        assert!(draft.edit(&doc, 0, &[(1,1,1,1)], true).is_ok());
    }

    #[test]
    fn split_validation_preserves_relative_limits_and_choices_after_roundtrip() {
        for ext in ["xlsx", "xls"] {
            let path = std::env::temp_dir().join(format!("wxele-dv-split-{}.{ext}", new_chart_id()));
            let mut doc = Document::new(Kind::Spreadsheet);
            let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
            for row in 2..=6 {
                ss[0].ensure_cell(row, 7).set_user_input(format!("地域{row}"));
                ss[0].ensure_cell(row, 8).set_user_input(row.to_string());
                ss[0].ensure_cell(row, 9).set_user_input((row+2).to_string());
            }
            doc.recalculate();
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let bounds = Draft { kind: 1, first: "$H2".into(), last: "I2".into() };
            doc = bounds.edit(&doc, 0, &[(2,2,6,2)], false).unwrap();
            let options = Draft { first: "=$G2:$H2".into(), ..Draft::default() };
            doc = options.edit(&doc, 0, &[(2,3,6,3)], false).unwrap();
            doc = Draft::default().edit(&doc, 0, &[(2,2,2,3),(4,2,4,3)], true).unwrap();
            let replacement = Draft { first: "仮,確定".into(), ..Draft::default() };
            doc = replacement.edit(&doc, 0, &[(5,2,5,3)], false).unwrap();
            formats::save(&mut doc, &path).unwrap();
            let mut app = App::from_tabs(
                vec![Tab::new(formats::open(&path).unwrap())], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-split-test.png")),
            );
            std::fs::remove_file(path).unwrap();
            for row in [2,4] {
                app.select_cells((row,3), (row,3));
                assert!(app.list_choices().is_none());
                assert!(app.check_list_value(0, row, 2, "99").is_ok());
            }
            for row in [3,6] {
                app.select_cells((row,3), (row,3));
                assert_eq!(app.list_choices().unwrap(), [format!("地域{row}"), row.to_string()]);
                for n in [row, row+2] {
                    assert!(app.check_list_value(0, row, 2, &n.to_string()).is_ok(), "{ext} {row} {n}");
                }
                for n in [row-1, row+3] {
                    assert!(app.check_list_value(0, row, 2, &n.to_string()).is_err(), "{ext} {row} {n}");
                }
            }
            for col in [2,3] {
                app.select_cells((5,col), (5,col));
                assert_eq!(app.list_choices().unwrap(), ["仮","確定"]);
            }
        }
    }

    #[test]
    fn xls_master_list_survives_biff_and_conversion() {
        let base = std::env::temp_dir().join(format!("wxele-master-{}", new_chart_id()));
        let path = base.with_extension("xls");
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
        ss.push(Sheet::new("店舗一覧"));
        ss[1].ensure_cell(2,1).set_user_input("東京".into());
        ss[1].ensure_cell(3,1).set_user_input("大阪".into());
        doc.recalculate();
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let mut doc = Draft { first: "=店舗一覧!A2:A3".into(), ..Draft::default() }
            .edit(&doc, 0, &[(1,1,3,1)], false).unwrap();
        for ext in ["xls", "xls", "xlsx", "xls"] {
            let file = base.with_extension(ext);
            formats::save(&mut doc, &file).unwrap();
            doc = formats::open(&file).unwrap();
            let mut app = App::from_tabs(
                vec![Tab::new(doc.clone())], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-biff-master.png")),
            );
            app.select_cells((3,1), (3,1));
            assert_eq!(app.list_choices().unwrap_or_default(), ["東京", "大阪"], "{ext}");
            assert!(app.check_list_value(0,3,1,"福岡").is_err());
            assert_eq!(crate::defined_names::list(&doc).unwrap().len(), 1);
            if ext == "xlsx" { std::fs::remove_file(&path).unwrap(); }
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(base.with_extension("xlsx")).unwrap();
    }

    #[test]
    fn master_lists_reuse_names_and_follow_edits_after_reopen() {
        use crate::defined_names::{self, Entry, Key};
        let path = std::env::temp_dir().join(format!("wxele-master-{}.xlsx", new_chart_id()));
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
        ss.push(Sheet::new("営業' 部署"));
        ss[1].ensure_cell(2,1).set_user_input("東京".into());
        ss[1].ensure_cell(3,1).set_user_input("大阪".into());
        doc.recalculate();
        let mut app = App::from_tabs(
            vec![Tab::new(doc)], 0, String::new(), PathBuf::new(),
            Some(PathBuf::from("isolated-master-test.png")),
        );
        app.select_cells((1,1), (3,1));
        let _ = app.update(Message::ValidationFirst("='営業'' 部署'!A2:A3".into()));
        let _ = app.update(Message::ApplyValidation(false));
        assert_eq!(app.list_choices().unwrap_or_default(), ["東京","大阪"], "{}", app.status);
        let _ = app.update(Message::Undo);
        assert!(defined_names::list(app.doc()).unwrap().is_empty());
        let _ = app.update(Message::Redo);
        app.select_cells((2,2), (3,2));
        let _ = app.update(Message::ValidationFirst("='営業'' 部署'!$A$2:$A$3".into()));
        let _ = app.update(Message::ApplyValidation(false));
        let entries = defined_names::list(app.doc()).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].hidden);
        assert_eq!(entries[0].formula.as_deref(), Some("'営業'' 部署'!$A$2:$A$3"));
        defined_names::apply(app.doc_mut(), None, Entry {
            key: Key { scope: None, name: "部署一覧".into() },
            hidden: false, formula: entries[0].formula.clone(),
        }).unwrap();
        app.select_cells((1,3), (3,3));
        let _ = app.update(Message::ValidationFirst("=部署一覧".into()));
        let _ = app.update(Message::ApplyValidation(false));
        assert_eq!(app.list_choices().unwrap_or_default(), ["東京","大阪"], "{}", app.status);
        for invalid in ["=未登録", "=不明!A1:A3", "='営業'' 部署'!A1:B2"] {
            assert!(Draft { first: invalid.into(), ..Draft::default() }
                .edit(app.doc(), 0, &[(1,1,3,1)], false).is_err());
        }
        crate::sheet_clipboard::move_range(app.doc_mut(), 0, (1,1,1,1), (5,4)).unwrap();
        crate::sheet_clipboard::move_range(app.doc_mut(), 1, (2,1,3,1), (2,2)).unwrap();
        formats::save(app.doc_mut(), &path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
        ss[1].ensure_cell(3,2).set_user_input("福岡".into());
        doc.recalculate();
        let mut app = App::from_tabs(
            vec![Tab::new(doc)], 0, String::new(), PathBuf::new(),
            Some(PathBuf::from("isolated-master-reopen.png")),
        );
        app.select_cells((5,4), (5,4));
        assert_eq!(app.list_choices().unwrap(), ["東京", "福岡"]);
        for col in 1..=3 {
            app.select_cells((3,col), (3,col));
            assert_eq!(app.list_choices().unwrap(), ["東京", "福岡"]);
            assert!(app.check_list_value(0,3,col,"大阪").is_err());
            assert!(app.check_list_value(0,3,col,"福岡").is_ok());
        }
    }

    #[test]
    fn author_rules_from_ribbon_save_reopen_and_clear_with_undo() {
        for ext in ["xlsx", "xls"] {
            let path = std::env::temp_dir().join(format!("wxele-create-dv-{}.{ext}", new_chart_id()));
            let mut doc = Document::new(Kind::Spreadsheet);
            if ext == "xls" {
                formats::save(&mut doc, &path).unwrap();
                doc = formats::open(&path).unwrap();
            }
            let mut app = App::from_tabs(
                vec![Tab::new(doc)], 0, String::new(), PathBuf::new(),
                Some(PathBuf::from("isolated-dv-test.png")),
            );
            app.select_cells((1, 2), (5, 2));
            let _ = app.update(Message::DataPage(crate::ui_abi::DataPage::Validation));
            let _ = app.update(Message::ValidationFirst("東京、 大阪".into()));
            let _ = app.update(Message::ApplyValidation(false));
            assert_eq!(app.list_choices().unwrap(), ["東京", "大阪"]);
            app.select_cells((1, 3), (5, 3));
            let _ = app.update(Message::ValidationKind("整数"));
            let _ = app.update(Message::ValidationFirst("1".into()));
            let _ = app.update(Message::ValidationLast("9".into()));
            let _ = app.update(Message::ApplyValidation(false));
            assert!(app.check_list_value(0, 1, 3, "10").is_err(), "{}", app.status);
            formats::save(&mut app.tabs[0].doc, &path).unwrap();
            app.tabs[0].doc = formats::open(&path).unwrap();
            app.sync_cell();
            assert!(app.check_list_value(0, 5, 3, "10").is_err());
            app.select_cells((1, 2), (1, 2));
            let _ = app.update(Message::ApplyValidation(true));
            assert!(app.list_choices().is_none(), "{}", app.status);
            app.select_cells((2, 2), (2, 2));
            assert_eq!(app.list_choices().unwrap(), ["東京", "大阪"]);
            let _ = app.update(Message::Undo);
            app.select_cells((1, 2), (1, 2));
            assert_eq!(app.list_choices().unwrap(), ["東京", "大阪"]);
            app.select_cells((1, 2), (5, 2));
            let _ = app.update(Message::ApplyValidation(true));
            assert!(app.list_choices().is_none(), "{}", app.status);
            assert!(app.check_list_value(0, 1, 3, "10").is_err());
            let _ = app.update(Message::Undo);
            assert_eq!(app.list_choices().unwrap(), ["東京", "大阪"]);
            std::fs::remove_file(path).unwrap();
        }
    }
}
