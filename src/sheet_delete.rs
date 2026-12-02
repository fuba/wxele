//! Transactional worksheet deletion and invalidation of references to its cells.
use crate::sheet_rename::{self, references::References};
use crate::{
    Result,
    formats::{
        self,
        xlsx::{NS, is_sheet_element},
    },
    model::*,
};
mod package;
pub(crate) use package::prune_parts;
#[derive(Clone)]
pub struct Deleted {
    pub name: String,
    pub previous_names: Vec<String>,
    pub index: usize,
    pub tables: Vec<String>,
}
pub fn apply(doc: &mut Document, index: usize) -> Result<Deleted> {
    let Content::Sheets(ss) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    if ss.len() <= 1 {
        return Err("シートを最低1枚残してください".into());
    }
    let name = ss.get(index).ok_or("シートがありません")?.name.clone();
    if !ss
        .iter()
        .enumerate()
        .any(|(i, s)| i != index && s.visibility.visible())
    {
        return Err("表示されるシートを最低1枚残してください".into());
    }
    if doc.package.is_none() {
        formats::xlsx::ensure_workbook_structure_editable(doc)?;
    }
    let names = ss.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    let needs_package = doc.package.is_some()
        || !doc.xls_defined_names.is_empty()
        || ss.iter().any(|s| {
            !s.charts.is_empty()
                || s.conditional_rules
                    .iter()
                    .any(|r| r.source_rule.is_some() || r.source_group.is_some())
        });
    let (mut next, tables) = if needs_package {
        let mut staged = formats::materialize_sheet_edit(doc)?;
        let Content::Sheets(ss) = &staged.content else {
            unreachable!()
        };
        let part = ss[index]
            .source_part
            .clone()
            .ok_or("削除シートのパーツがありません")?;
        let mut p = staged
            .package
            .as_deref()
            .ok_or("変更用パッケージがありません")?
            .clone();
        let part_name = "xl/workbook.xml";
        let mut book = p.get(part_name)?;
        let mut updates = Vec::new();
        if let Some(definitions) = book.child_ns("definedNames", NS) {
            for (position, node) in definitions.children.iter().enumerate() {
                let formats::Node::Element(entry) = node else {
                    continue;
                };
                if !is_sheet_element(entry, "definedName") {
                    continue;
                }
                let Some(scope) = entry
                    .attr("localSheetId")
                    .and_then(|scope| scope.trim().parse::<usize>().ok())
                    .filter(|scope| *scope != index && *scope < names.len())
                else {
                    continue;
                };
                let kind = entry.attr("name").unwrap_or_default();
                let area = kind.eq_ignore_ascii_case("_xlnm.Print_Area");
                if !area && !kind.eq_ignore_ascii_case("_xlnm.Print_Titles") {
                    continue;
                }
                let formula = entry.text();
                let updated =
                    formats::xlsx::remapped_print_control_cells(&formula, &name, true, |_| None)?
                        .and_then(|direct| {
                            formats::xlsx::remove_print_regions_with_deleted_control_sheet(
                                &book,
                                scope,
                                &names[scope],
                                &direct,
                                &name,
                            )
                        });
                if area && updated.is_none() {
                    return Err("参照シートを削除すると別シートの印刷範囲がすべて失われます".into());
                }
                if updated.as_ref() != Some(&formula) {
                    updates.push((position, updated));
                }
            }
        }
        if !updates.is_empty() {
            let definitions = book.child_ns_mut("definedNames", NS).unwrap();
            for (position, updated) in updates.into_iter().rev() {
                if let Some(updated) = updated {
                    if let formats::Node::Element(entry) = &mut definitions.children[position] {
                        entry.children = vec![formats::Node::Text(updated)];
                    }
                } else {
                    definitions.children.remove(position);
                }
            }
            p.put(part_name, &book);
        }
        let Content::Sheets(ss) = &mut staged.content else {
            unreachable!()
        };
        let removed = ss.remove(index);
        formats::xlsx::remove_unreferenced_moved_threads(&p, ss, &removed)?;
        formats::xlsx::write_note_part_edits(&mut p, ss)?;
        formats::xlsx::transfer_surviving_threads(&mut p, ss, &removed)?;
        let tables = remove_sheet_part(&mut p, &names, index, &part)?;
        (formats::reload_sheet_edit(&staged, p)?, tables)
    } else {
        let refs = References::deleting(&names, index, &[]);
        let mut next = doc.clone();
        let Content::Sheets(ss) = &mut next.content else {
            unreachable!()
        };
        ss.remove(index);
        let mut changed_titles = Vec::new();
        for (index, s) in ss.iter_mut().enumerate() {
            s.print.range =
                formats::xlsx::move_print_control_cells(&s.print.range, &name, true, |_| None)?;
            if let Some(formula) = &s.print.print_title_formula {
                let updated =
                    formats::xlsx::remapped_print_control_cells(formula, &name, true, |_| None)?;
                if updated.as_ref() != Some(formula) {
                    s.print.print_title_formula = updated;
                    changed_titles.push(index);
                }
            }
            for c in s.cells.values_mut() {
                if c.input.starts_with('=') {
                    c.input = refs.formula(&c.input)?;
                }
            }
            for r in &mut s.conditional_rules {
                sheet_rename::rewrite_rule(r, &refs)?;
            }
        }
        formats::xlsx::sync_print_title_ranges(ss, None, changed_titles)?;
        (next, vec![])
    };
    let Content::Sheets(ss) = &next.content else {
        unreachable!()
    };
    if ss.len() + 1 != names.len()
        || ss
            .iter()
            .enumerate()
            .any(|(i, s)| s.name != names[if i >= index { i + 1 } else { i }])
    {
        return Err("シート削除結果の整合性を確認できません".into());
    }
    if next.active_sheet_name.as_deref() == Some(&name) {
        next.active_sheet_name = ss
            .iter()
            .find(|sheet| sheet.visibility.visible())
            .map(|sheet| sheet.name.clone());
    }
    if next.first_sheet_name.as_deref() == Some(&name) {
        next.first_sheet_name = ss
            .iter()
            .find(|sheet| sheet.visibility.visible())
            .map(|sheet| sheet.name.clone());
    }
    next.dirty = true;
    next.recalculate();
    *doc = next;
    Ok(Deleted {
        name,
        previous_names: names,
        index,
        tables,
    })
}

pub(crate) fn remove_sheet_part(
    p: &mut formats::Package,
    names: &[String],
    index: usize,
    part: &str,
) -> Result<Vec<String>> {
    let tables = package::collect_tables(p, part)?;
    package::book(p, index, part)?;
    package::clean(p, part)?;
    let refs = References::deleting(names, index, &tables);
    let parts = p
        .parts
        .keys()
        .filter(|n| {
            n.starts_with("xl/")
                && !n.starts_with("xl/externalLinks/")
                && (n.ends_with(".xml") || n.ends_with(".rels") || n.ends_with(".vml"))
        })
        .cloned()
        .collect::<Vec<_>>();
    for part in parts {
        let mut root = p.get(&part)?;
        if sheet_rename::xml(&mut root, &refs, None)? {
            p.put(&part, &root);
        }
    }
    Ok(tables)
}

#[test]
fn deleting_print_controls_keeps_unaffected_print_ranges_and_titles() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    sheets[0].print.range = "OFFSET($A$2,0,0,'設定'!$C$1,1),$D$2:$E$4".into();
    sheets[0].print.print_title_formula = Some("INDEX($1:$4,'設定'!$C$1,0),$D:$D".into());
    sheets[0].print.repeat_rows = "2:2".into();
    sheets[0].print.repeat_columns = "D:D".into();
    let mut control = Sheet::new("設定");
    control.ensure_cell(1, 3).input = "2".into();
    sheets.push(control);
    source.recalculate();
    let path = std::env::temp_dir().join(format!("wxele-delete-print-{}.xls", std::process::id()));
    let mut legacy = source.clone();
    formats::save(&mut legacy, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(&path).unwrap();
    let package = formats::xlsx::write(&source).unwrap();
    let mut modern = formats::xlsx::read(package.clone()).unwrap();
    modern.recalculate();
    let mut named_package = package;
    let part = "xl/workbook.xml";
    let mut workbook = named_package.get(part).unwrap();
    let definitions = workbook.child_mut("definedNames").unwrap();
    for entry in definitions.elements_mut() {
        let formula = match entry.attr("name") {
            Some("_xlnm.Print_Area") => "DynamicArea,$D$2:$E$4",
            Some("_xlnm.Print_Titles") => "INDEX($1:$4,PrintHeight,0),$D:$D",
            _ => continue,
        };
        entry.children = vec![formats::Node::Text(formula.into())];
    }
    for (name, formula) in [
        ("DynamicArea", "OFFSET($A$2,0,0,PrintHeight+1,1)"),
        ("HeightCell", "'設定'!$C$1"),
        ("PrintHeight", "HeightCell"),
    ] {
        let mut entry = definitions
            .value_child("definedName", formula)
            .with("name", name);
        if name != "HeightCell" {
            entry.set("localSheetId", "0");
        }
        definitions.push(entry);
    }
    named_package.put(part, &workbook);
    let mut named = formats::xlsx::read(named_package.clone()).unwrap();
    named.recalculate();
    let height_cell = workbook
        .child_mut("definedNames")
        .unwrap()
        .elements_mut()
        .find(|entry| entry.attr("name") == Some("HeightCell"))
        .unwrap();
    height_cell.children = vec![formats::Node::Text("'Sheet1'!$G$1".into())];
    named_package.put(part, &workbook);
    let mut local = formats::xlsx::read(named_package).unwrap();
    let Content::Sheets(sheets) = &mut local.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 7).input = "2".into();
    local.recalculate();
    use crate::sheet_edit::{self, Action, Axis};
    for (mut doc, control_edit) in [
        (reopened.unwrap(), None),
        (modern, None),
        (named.clone(), None),
        (named.clone(), Some((1, Axis::Row, 1))),
        (named, Some((1, Axis::Column, 3))),
        (local, Some((0, Axis::Column, 7))),
    ] {
        let remaining = if let Some((sheet, axis, at)) = control_edit {
            sheet_edit::apply(&mut doc, sheet, axis, Action::Delete, at, 1).unwrap();
            2
        } else {
            apply(&mut doc, 1).unwrap();
            1
        };
        let saved = formats::xlsx::read(formats::xlsx::write(&doc).unwrap()).unwrap();
        for doc in [&doc, &saved] {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets.len(), remaining);
            assert_eq!(
                crate::model::sheet_print_areas(&sheets[0].print.range, &sheets[0]).unwrap(),
                [PrintRegion::Cells((2, 4, 4, 5))]
            );
            assert!(sheets[0].print.repeat_rows.is_empty());
            assert_eq!(sheets[0].print.repeat_columns, "D:D");
        }
    }
}
