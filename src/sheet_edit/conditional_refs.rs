use super::*;
use ironcalc_base::{
    expressions::{
        parser::{
            DefinedNameS, Node, Parser, new_parser_english,
            stringify::{DisplaceData, to_english_string, to_string_displaced},
        },
        types::CellReferenceRC,
    },
    language::get_default_language,
    locale::get_default_locale,
};

fn invalid(node: &Node) -> bool {
    match node {
        Node::ParseErrorKind { .. }
        | Node::WrongReferenceKind { .. }
        | Node::WrongRangeKind { .. }
        | Node::NamedVariableKind { id: None, .. } => true,
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => invalid(left) || invalid(right),
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            args.iter().any(invalid)
        }
        Node::LambdaDefKind { body, .. } => invalid(body),
        Node::LambdaCallKind { lambda, args } => invalid(lambda) || args.iter().any(invalid),
        Node::ImplicitIntersection { child, .. } | Node::SpillRangeOperator { child } => {
            invalid(child)
        }
        Node::UnaryKind { right, .. } => invalid(right),
        _ => false,
    }
}

fn old_position(edit: Edit, value: u32) -> u32 {
    if edit.delete {
        if value >= edit.at {
            value + edit.count
        } else {
            value
        }
    } else if value >= edit.at + edit.count {
        value - edit.count
    } else {
        value
    }
}
fn displacement(edited_sheet: usize, edit: Edit) -> DisplaceData {
    let delta = if edit.delete {
        -(edit.count as i32)
    } else {
        edit.count as i32
    };
    match edit.axis {
        Axis::Row => DisplaceData::Row {
            sheet: edited_sheet as u32,
            row: edit.at as i32,
            delta,
        },
        Axis::Column => DisplaceData::Column {
            sheet: edited_sheet as u32,
            column: edit.at as i32,
            delta,
        },
    }
}

fn move_formula(
    parser: &mut Parser<'_>,
    value: &str,
    context: &CellReferenceRC,
    surviving: &CellReferenceRC,
    after: &CellReferenceRC,
    displacement: &DisplaceData,
) -> Option<String> {
    let trimmed = value.trim();
    let body = trimmed.strip_prefix('=').unwrap_or(trimmed);
    let node = parser.parse(body, context);
    if invalid(&node) {
        return None;
    }
    let moved = to_string_displaced(
        &node,
        surviving,
        displacement,
        get_default_locale(),
        get_default_language(),
    );
    (!invalid(&parser.parse(&moved, after))).then(|| {
        if trimmed.starts_with('=') {
            format!("={moved}")
        } else {
            moved
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn move_table_formulas(
    table: &mut crate::formats::Element,
    old: PrintArea,
    sheets: &[Sheet],
    names: &[DefinedNameS],
    (sheet, edited_sheet): (usize, usize),
    edit: Edit,
    deleted: &DeletedTableColumns,
    inserted: &mut Vec<(u32, u32, String)>,
) -> Result<bool> {
    use crate::formats::Node;
    use crate::sheet_clipboard::formulas::mask_table_references;

    let new = table
        .attr("ref")
        .and_then(range)
        .ok_or("テーブル範囲が不正です")?;
    let header = table
        .attr("headerRowCount")
        .unwrap_or("1")
        .trim()
        .parse::<u32>()
        .map_err(|_| "テーブルの見出し設定が不正です")?;
    let totals = table
        .attr("totalsRowCount")
        .unwrap_or("0")
        .trim()
        .parse::<u32>()
        .map_err(|_| "テーブルの集計行設定が不正です")?;
    let table_name = table
        .attr("displayName")
        .or_else(|| table.attr("name"))
        .map(str::to_lowercase);
    let Some(columns) = table.child_mut("tableColumns") else {
        return Ok(false);
    };
    let sheet_names = || sheets.iter().map(|sheet| sheet.name.clone()).collect();
    let mut parser = new_parser_english(sheet_names(), names.to_vec(), Default::default());
    let displacement = displacement(edited_sheet, edit);
    let name = &sheets[sheet].name;
    let context = |row, column| CellReferenceRC {
        sheet: name.clone(),
        row: row as i32,
        column: column as i32,
    };
    let mut changed = false;
    for (offset, column) in columns
        .elements_mut()
        .filter(|node| node.local() == "tableColumn")
        .enumerate()
    {
        let offset = offset as u32;
        if sheet == edited_sheet
            && edit.delete
            && matches!(edit.axis, Axis::Column)
            && edit.position(old.1 + offset).is_none()
        {
            continue;
        }
        for formula in column
            .elements_mut()
            .filter(|node| matches!(node.local(), "calculatedColumnFormula" | "totalsRowFormula"))
        {
            let is_total = formula.local() == "totalsRowFormula";
            if offset > old.3 - old.1
                || header > 1
                || totals > 1
                || (is_total && totals == 0)
                || new.2 - new.0 < header + totals
                || formula.elements().next().is_some()
                || formula
                    .attr("array")
                    .is_some_and(|value| !matches!(value, "0" | "false"))
            {
                return Err(
                    "配列式・拡張・無効な範囲を含むテーブル数式は行列編集できません".into(),
                );
            }
            let before = context(
                if is_total { old.2 } else { old.0 + header },
                old.1 + offset,
            );
            let after_column = if sheet == edited_sheet && matches!(edit.axis, Axis::Column) {
                edit.position(old.1 + offset)
                    .ok_or("テーブル数式の列が失われます")?
            } else {
                new.1 + offset
            };
            let after = context(if is_total { new.2 } else { new.0 + header }, after_column);
            let mut surviving = before.clone();
            if sheet == edited_sheet
                && edit.delete
                && matches!(edit.axis, Axis::Row)
                && edit.position(before.row as u32).is_none()
            {
                surviving.row = old_position(edit, after.row as u32) as i32;
            }
            let value = formula.text();
            let rewritten = invalidate_deleted_columns(&value, deleted, table_name.as_deref())?;
            let (masked, references) = mask_table_references(&rewritten)?;
            let mut moved_anchor = surviving.clone();
            if sheet == edited_sheet {
                match edit.axis {
                    Axis::Row => {
                        moved_anchor.row = edit
                            .position(surviving.row as u32)
                            .ok_or("計算列の基準行が失われます")?
                            as i32
                    }
                    Axis::Column => {
                        moved_anchor.column = edit
                            .position(surviving.column as u32)
                            .ok_or("計算列の基準列が失われます")?
                            as i32
                    }
                }
            }
            let updated = move_formula(
                &mut parser,
                &masked,
                &before,
                &surviving,
                &moved_anchor,
                &displacement,
            )
            .ok_or("計算列の数式が範囲外または未対応です")?;
            let node = parser.parse(updated.trim_start_matches('='), &moved_anchor);
            let at = |target: &CellReferenceRC| to_english_string(&node, target);
            let restore = |mut text: String| {
                for (placeholder, reference) in &references {
                    text = text.replace(placeholder, reference);
                }
                text
            };
            let translated = at(&after);
            let restored = restore(if value.trim_start().starts_with('=') {
                format!("={translated}")
            } else {
                translated
            });
            if restored != value {
                formula
                    .children
                    .retain(|node| !matches!(node, Node::Text(_)));
                formula.children.insert(0, Node::Text(restored));
                changed = true;
            }
            if !is_total
                && sheet == edited_sheet
                && !edit.delete
                && matches!(edit.axis, Axis::Row)
                && new != old
            {
                let first = edit.at.max(new.0 + header);
                let end = (edit.at + edit.count).min(new.2 - totals + 1);
                if inserted.len() + end.saturating_sub(first) as usize > 100_000 {
                    return Err("一度に展開できる計算列は10万セルまでです".into());
                }
                let column = after.column as u32;
                for row in first..end {
                    let translated = at(&context(row, column));
                    inserted.push((row, column, restore(format!("={translated}"))));
                }
            }
        }
    }
    Ok(changed)
}

pub(super) fn formula_names(
    package: &crate::formats::Package,
    sheet_count: usize,
) -> Vec<DefinedNameS> {
    let Ok(book) = package.get("xl/workbook.xml") else {
        return Vec::new();
    };
    let Some(names) = book.child("definedNames") else {
        return Vec::new();
    };
    let mut definitions = BTreeMap::new();
    for node in names
        .elements()
        .filter(|node| node.local() == "definedName")
    {
        let Some(name) = node.attr("name").filter(|name| !name.is_empty()) else {
            continue;
        };
        let key = name.to_lowercase();
        if key.starts_with("_xlnm.") {
            continue;
        }
        let scope = if let Some(raw) = node.attr("localSheetId") {
            let Some(index) = raw
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|&index| (index as usize) < sheet_count)
            else {
                continue;
            };
            Some(index)
        } else {
            None
        };
        let formula = node.text();
        let formula = formula.trim().trim_start_matches('=').trim();
        if !formula.is_empty() {
            definitions
                .entry((scope, key))
                .and_modify(|entry| *entry = None)
                .or_insert_with(|| Some((name.to_owned(), scope, formula.to_owned())));
        }
    }
    definitions.into_values().flatten().collect()
}

// Legacy rules supported by the BIFF reader refer only to their own sheet.
// Use the same displacement as OOXML without converting the rest of the book.
pub(super) fn move_legacy_validations(
    sheets: &[Sheet], index: usize, edit: Edit,
) -> Result<Vec<Vec<u8>>> {
    use crate::formats::{Element, xls_validation};
    let sheet = &sheets[index];
    let mut root = Element::new("worksheet");
    let rules = xls_validation::rules(sheet, &root)?;
    let mut retained = Vec::new();
    for (rule, data) in rules.elements().zip(&sheet.xls_validation[1..]) {
        let areas = rule.attr("sqref").unwrap_or_default().split_whitespace()
            .map(range).collect::<Option<Vec<_>>>().ok_or("旧 XLS の入力規則の範囲が不正です")?;
        if areas.iter().any(|&area| edit.rect(area).is_some()) {
            retained.push((areas, data));
        }
    }
    root.push(rules);
    if !move_validations(&mut root, sheets, &[], index, index, edit)? {
        return Ok(sheet.xls_validation.clone());
    }
    let Some(rules) = root.child("dataValidations") else { return Ok(Vec::new()) };
    let invalid = "入力規則の参照先を旧 XLS で保持できないため行列の変更を中止しました";
    if rules.elements().count() != retained.len() { return Err(invalid.into()); }
    let mut header = sheet.xls_validation[0].clone();
    header[14..].copy_from_slice(&(retained.len() as u32).to_le_bytes());
    let mut records = vec![header];
    for (rule, (old, data)) in rules.elements().zip(retained) {
        let areas = rule.attr("sqref").ok_or(invalid)?.split_whitespace()
            .map(range).collect::<Option<Vec<_>>>().ok_or(invalid)?;
        // Fixed literals do not need recompiling. Preserve the original record
        // even for long prompts, compressed strings and signed numeric tokens.
        let fixed = rule.elements().all(|node| {
            let text = node.text();
            text.starts_with('"') || text.parse::<f64>().is_ok()
        });
        let updated = if fixed {
            xls_validation::retarget(data, old.len(), &areas)
        } else {
            xls_validation::encode(rule)
        };
        records.push(updated.filter(|r| r.len() <= 8224).ok_or(invalid)?);
    }
    Ok(records)
}

pub(super) fn move_validations(
    xml: &mut crate::formats::Element,
    sheets: &[Sheet],
    names: &[DefinedNameS],
    sheet: usize,
    edited_sheet: usize,
    edit: Edit,
) -> Result<bool> {
    use crate::formats::Node;

    let Some(validations) = xml.child_mut("dataValidations") else {
        return Ok(false);
    };
    let mut parser = new_parser_english(
        sheets.iter().map(|sheet| sheet.name.clone()).collect(),
        names.to_vec(),
        Default::default(),
    );
    let displacement = displacement(edited_sheet, edit);
    let mut changed = false;
    let mut count = 0;
    let mut children = Vec::new();
    for mut child in std::mem::take(&mut validations.children) {
        if let Node::Element(rule) = &mut child
            && rule.local() == "dataValidation"
        {
            let raw = rule.attr("sqref").ok_or("入力規則の適用範囲がありません")?;
            let old = raw
                .split_whitespace()
                .map(|value| range(value).ok_or_else(|| "入力規則の適用範囲が不正です".to_owned()))
                .collect::<Result<Vec<_>>>()?;
            let first = old.first().ok_or("入力規則の適用範囲がありません")?;
            let mut moved = Vec::new();
            for &area in &old {
                if sheet != edited_sheet {
                    moved.push(area);
                } else if let Some(area) = edit.rect(area) {
                    moved.push(area);
                } else if !edit.delete {
                    return Err("入力規則の範囲が末尾を超えるため挿入できません".into());
                }
            }
            let Some(&new_first) = moved.first() else {
                changed = true;
                continue;
            };
            let cell = |row, column| CellReferenceRC {
                sheet: sheets[sheet].name.clone(),
                row: row as i32,
                column: column as i32,
            };
            let before = cell(first.0, first.1);
            let after = cell(new_first.0, new_first.1);
            let surviving = if sheet != edited_sheet {
                after.clone()
            } else {
                match edit.axis {
                    Axis::Row => cell(old_position(edit, new_first.0), new_first.1),
                    Axis::Column => cell(new_first.0, old_position(edit, new_first.1)),
                }
            };
            for formula in rule
                .elements_mut()
                .filter(|node| matches!(node.local(), "formula1" | "formula2"))
            {
                let value = formula.text();
                if value.trim().is_empty() {
                    continue;
                }
                let updated = move_formula(
                    &mut parser,
                    &value,
                    &before,
                    &surviving,
                    &after,
                    &displacement,
                )
                .ok_or("入力規則の数式が範囲外または未対応です")?;
                if updated != value {
                    if formula.elements().next().is_some() {
                        return Err("拡張付きの入力規則の数式は行列編集できません".into());
                    }
                    formula
                        .children
                        .retain(|node| !matches!(node, Node::Text(_)));
                    formula.children.insert(0, Node::Text(updated));
                    changed = true;
                }
            }
            if moved != old {
                let ranges = moved
                    .into_iter()
                    .map(|area| {
                        if area.0 == area.2 && area.1 == area.3 {
                            address(area.0, area.1)
                        } else {
                            rect_text(area)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                rule.set("sqref", &ranges);
                changed = true;
            }
            count += 1;
        }
        children.push(child);
    }
    if changed && count == 0 {
        xml.remove("dataValidations");
    } else {
        validations.children = children;
        if changed && validations.attr("count").is_some() {
            validations.set("count", &count.to_string());
        }
    }
    Ok(changed)
}

pub(super) fn apply(
    doc: &mut Document,
    defined_names: Vec<DefinedNameS>,
    edited_sheet: usize,
    edit: Edit,
) -> Result<()> {
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let names = sheets.iter().map(|s| s.name.clone()).collect();
    let mut parser = new_parser_english(names, defined_names, Default::default());
    let displacement = displacement(edited_sheet, edit);
    for (si, sheet) in sheets.iter_mut().enumerate() {
        let mut rules = vec![];
        for mut rule in std::mem::take(&mut sheet.conditional_rules) {
            let old = rule
                .range
                .split_whitespace()
                .map(|s| range(s).ok_or_else(|| "条件付き書式の適用範囲が不正です".to_string()))
                .collect::<Result<Vec<_>>>()?;
            let anchor = rule
                .range
                .split_whitespace()
                .next()
                .and_then(|area| area.split(':').next())
                .and_then(parse_address)
                .ok_or("条件付き書式の適用範囲がありません")?;
            let areas = if si == edited_sheet {
                let mut out = vec![];
                for area in &old {
                    if let Some(area) = edit.rect(*area) {
                        out.push(area);
                    } else if !edit.delete {
                        return Err("条件付き書式の範囲が末尾を超えるため挿入できません".into());
                    }
                }
                out
            } else {
                old.clone()
            };
            let Some(new_first) = areas.first() else {
                continue;
            };
            let context = CellReferenceRC {
                sheet: sheet.name.clone(),
                row: anchor.0 as i32,
                column: anchor.1 as i32,
            };
            // Parse relative references at the old anchor, then resolve them at
            // the original location of the first surviving cell before shifting.
            let mut surviving = CellReferenceRC {
                sheet: sheet.name.clone(),
                row: new_first.0 as i32,
                column: new_first.1 as i32,
            };
            if si == edited_sheet {
                match edit.axis {
                    Axis::Row => surviving.row = old_position(edit, new_first.0) as i32,
                    Axis::Column => surviving.column = old_position(edit, new_first.1) as i32,
                }
            }
            let mut formula = |value: &str, anchored: bool| -> Result<String> {
                let fixed = CellReferenceRC {
                    sheet: sheet.name.clone(),
                    row: 1,
                    column: 1,
                };
                let after = CellReferenceRC {
                    sheet: sheet.name.clone(),
                    row: new_first.0 as i32,
                    column: new_first.1 as i32,
                };
                let (context, surviving, after) = if anchored {
                    (&context, &surviving, &after)
                } else {
                    (&fixed, &fixed, &fixed)
                };
                move_formula(&mut parser, value, context, surviving, after, &displacement)
                    .ok_or_else(|| "条件付き書式の数式が範囲外または未対応です".into())
            };
            if let Some(source) = &rule.source_group {
                let xml = crate::formats::xml_for_structural_edit(source)?;
                if xml.child("extLst").is_some() {
                    return Err("条件付き書式のグループ拡張の行列編集は対応中です".into());
                }
            }
            if let Some(source) = &mut rule.source_rule {
                let mut xml = crate::formats::xml_for_structural_edit(source)?;
                if xml.child("extLst").is_some() {
                    return Err("条件付き書式の拡張の行列編集は対応中です".into());
                }
                // Icon sets have no editable IR yet; retain and move their raw
                // formula thresholds instead of silently leaving stale references.
                if let Some(icons) = xml.child_mut("iconSet") {
                    for threshold in icons
                        .elements_mut()
                        .filter(|e| e.local() == "cfvo" && e.attr("type") == Some("formula"))
                    {
                        let value = formula(threshold.attr("val").unwrap_or(""), false)?;
                        threshold.set("val", &value);
                    }
                }
                *source = String::from_utf8(xml.bytes()).map_err(|e| e.to_string())?;
            }
            for value in &mut rule.formulas {
                *value = formula(value, true)?;
            }
            if let Some(scale) = &mut rule.color_scale {
                for threshold in &mut scale.thresholds {
                    if threshold.kind == "formula" {
                        threshold.value = formula(&threshold.value, false)?;
                    }
                }
            }
            if let Some(bar) = &mut rule.data_bar {
                for threshold in [&mut bar.minimum, &mut bar.maximum] {
                    if threshold.kind == "formula" {
                        threshold.value = formula(&threshold.value, false)?;
                    }
                }
            }
            rule.range = areas
                .into_iter()
                .map(rect_text)
                .collect::<Vec<_>>()
                .join(" ");
            rules.push(rule);
        }
        sheet.conditional_rules = rules;
    }
    Ok(())
}
