use super::*;
use formats::{Element as Xml, Node};

pub(super) const TYPES: [&str; 6] = ["リスト", "整数", "小数", "日付", "時刻", "文字数"];

#[derive(Default)]
pub(super) struct Draft {
    pub kind: usize,
    pub first: String,
    pub last: String,
}

impl Draft {
    fn formulas(&self, doc: &Document) -> crate::Result<(String, String)> {
        let first = self.first.trim();
        if self.kind == 0 {
            if let Some(text) = first.strip_prefix('=') {
                let text = text.trim();
                let (a,c,z,d) = range(text).ok_or("候補範囲は例のように指定してください（=$A$1:$A$5）")?;
                if (a != z && c != d) || (z-a).max(d-c) >= 32767 {
                    return Err("候補は1行または1列で32,767セル以内にしてください".into());
                }
                return Ok((text.to_owned(), String::new()));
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

    fn rule(&self, parent: &Xml, doc: &Document, selected: &[PrintArea]) -> crate::Result<Xml> {
        let (first, last) = self.formulas(doc)?;
        let mut node = parent.new_child("dataValidation");
        node.set("type", ["list","whole","decimal","date","time","textLength"][self.kind]);
        node.set("allowBlank", "1");
        node.set("showErrorMessage", "1");
        let areas = selected.iter().map(|&(a,c,z,d)| format!("{}:{}", address(a,c), address(z,d)))
            .collect::<Vec<_>>().join(" ");
        node.set("sqref", &areas);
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
            formats::xls_validation::rules(sheet, &root)?
        } else {
            root.child("dataValidations").cloned().unwrap_or_else(|| root.new_child("dataValidations"))
        };
        let mut removed = 0;
        let mut kept = Vec::new();
        let mut raw = Vec::new();
        let mut ordinal = 0;
        for child in std::mem::take(&mut rules.children) {
            if let Node::Element(rule) = &child && rule.local() == "dataValidation" {
                ordinal += 1;
                let mut touches = false;
                let mut covered = true;
                for value in rule.attr("sqref").ok_or("適用範囲がありません")?.split_whitespace() {
                    let area @ (a,c,z,d) = range(value).ok_or("適用範囲を解釈できません")?;
                    touches |= selected.iter().any(|&(t,l,b,r)| t <= z && l <= d && b >= a && r >= c);
                    covered &= uncovered_print_areas(area, selected).is_empty();
                }
                if touches {
                    if !covered {
                        return Err(format!("既存の規則の範囲全体を選択してください（{}）", rule.attr("sqref").unwrap()));
                    }
                    removed += 1;
                    continue;
                }
                if legacy { raw.push(sheet.xls_validation[ordinal].clone()); }
            }
            kept.push(child);
        }
        rules.children = kept;
        if !clear {
            let rule = self.rule(&rules, doc, selected)?;
            if legacy { raw.push(formats::xls_validation::encode(&rule).ok_or("旧 XLS の参照や範囲の制限を確認してください")?); }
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
                formats::xls_validation::rules(sheet, &root)?;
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
            assert!(app.status.contains("範囲全体"), "{}", app.status);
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
