use super::*;
use crate::sheet_rename::{self, references::References};
use unicode_segmentation::UnicodeSegmentation;
use xlsx::{NS, is_sheet_element};

fn copy_name(sheets: &[Sheet], original: &str) -> String {
    for n in 2.. {
        let suffix = format!(" ({n})");
        let mut name = String::new();
        let mut remaining = 31 - suffix.len();
        for cluster in original.graphemes(true) {
            let Some(left) = remaining.checked_sub(cluster.encode_utf16().count()) else {
                break;
            };
            remaining = left;
            name.push_str(cluster);
        }
        name.push_str(&suffix);
        if !sheets.iter().any(|s| sheet_names_match(&s.name, &name)) {
            return name;
        }
    }
    unreachable!()
}

// Copy only the sheet's owned parts. Shared workbook resources (styles,
// strings, theme) remain in place. Abort before committing an unknown graph.
fn clone_tree(
    package: &mut Package,
    source: &str,
    refs: &References,
    name: &str,
    copied: &mut BTreeMap<String, String>,
    depth: usize,
) -> Result<String> {
    if let Some(part) = copied.get(source) {
        return Ok(part.clone());
    }
    if depth > 32 || copied.len() >= 10_000 {
        return Err("シートの関連ファイルが多すぎます".into());
    }
    let target = unique_part(package, source)?;
    copied.insert(source.into(), target.clone());
    copy_type(package, source, &target)?;
    if source.ends_with(".xml") || source.ends_with(".vml") {
        let mut root = package.get(source)?;
        sheet_rename::xml(&mut root, refs, Some(name))?;
        if depth == 0 {
            if let Some(views) = root.child_ns_mut("sheetViews", NS) {
                for view in views.elements_mut() {
                    view.remove_attribute("tabSelected");
                }
            }
            if let Some(props) = root.child_ns_mut("sheetPr", NS) {
                props.remove_attribute("codeName");
            }
            root.remove_attribute("xr:uid");
        }
        package.put(&target, &root);
    } else {
        let bytes = package
            .parts
            .get(source)
            .ok_or("関連ファイルが見つかりません")?
            .clone();
        package.parts.insert(target.clone(), bytes);
    }
    if let Some(mut links) = relations(package, source)? {
        for link in links
            .elements_mut()
            .filter(|r| r.namespace_uri() == Some(P) && r.local() == "Relationship")
        {
            let kind = link
                .attr("Type")
                .unwrap_or_default()
                .rsplit('/')
                .next()
                .unwrap_or_default();
            if link.attr("TargetMode") == Some("External") {
                continue;
            }
            if kind == "hyperlink" {
                sheet_rename::xml(link, refs, Some(name))?;
                continue;
            }
            if !matches!(kind, "drawing" | "comments" | "vmlDrawing")
                && !chart_asset(link.attr("Type").unwrap_or_default())
            {
                return Err(format!("関連要素 {kind} を含むシートの複製には未対応です"));
            }
            let part = resolve_part(
                source,
                link.attr("Target").ok_or("シートの関連先がありません")?,
            )?;
            let dest = clone_tree(package, &part, refs, name, copied, depth + 1)?;
            link.set("Target", &format!("/{dest}"));
        }
        package.put(&relpath(&target), &links);
    }
    Ok(target)
}

pub(crate) fn duplicate_sheet(doc: &Document, index: usize) -> Result<Document> {
    if doc.read_only {
        return Err("読み取り専用です".into());
    }
    xlsx::ensure_workbook_structure_editable(doc)?;
    let Content::Sheets(sheets) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    let sheet = sheets.get(index).ok_or("シートがありません")?;
    if !sheet.visibility.visible()
        || sheet.chart_sheet_print.is_some()
        || sheet.unsupported_xls_charts
        || sheet.unsupported_xls_conditional
    {
        return Err("このシートは複製できません".into());
    }
    let name = copy_name(sheets, &sheet.name);
    let refs = References::new(sheets.iter().map(|s| s.name.clone()), &sheet.name, &name);
    let staged = materialize_sheet_edit(doc)?;
    let mut package = staged
        .package
        .as_deref()
        .ok_or("複製用のブックがありません")?
        .clone();
    let mut book = package.get("xl/workbook.xml")?;
    let mut links = package.get("xl/_rels/workbook.xml.rels")?;
    let list = book
        .child_ns_mut("sheets", NS)
        .ok_or("シート一覧がありません")?;
    let mut entry = list
        .elements()
        .filter(|e| is_sheet_element(e, "sheet"))
        .nth(index)
        .ok_or("シートがありません")?
        .clone();
    if entry.attr("name") != Some(sheet.name.as_str()) {
        return Err("シート順が一致しません".into());
    }
    let old_id = entry.attr("r:id").ok_or("シートの関連情報がありません")?;
    let mut link = links
        .elements()
        .find(|r| {
            r.attr("Id") == Some(old_id)
                && r.attr("Type").is_some_and(|t| t.ends_with("/worksheet"))
        })
        .ok_or("ワークシートが見つかりません")?
        .clone();
    let source = resolve_part(
        "xl/workbook.xml",
        link.attr("Target").ok_or("シートの参照先がありません")?,
    )?;
    let target = clone_tree(&mut package, &source, &refs, &name, &mut BTreeMap::new(), 0)?;
    let id = (1..)
        .map(|i| format!("rId{i}"))
        .find(|id| !links.elements().any(|e| e.attr("Id") == Some(id.as_str())))
        .unwrap();
    link.set("Id", &id);
    link.set("Target", &format!("/{target}"));
    links.push(link);
    let ids = list
        .elements()
        .filter_map(|e| e.attr("sheetId")?.parse::<u32>().ok())
        .collect::<BTreeSet<_>>();
    let num = (1..=65534)
        .find(|id| !ids.contains(id))
        .ok_or("シート数が上限です")?;
    entry.set("r:id", &id);
    entry.set("sheetId", &num.to_string());
    entry.set("name", &name);
    list.push(entry);
    if let Some(names) = book.child_ns_mut("definedNames", NS) {
        let local = names
            .elements()
            .filter(|e| {
                is_sheet_element(e, "definedName")
                    && e.attr("localSheetId").and_then(|v| v.parse::<usize>().ok()) == Some(index)
            })
            .cloned()
            .collect::<Vec<_>>();
        for mut item in local {
            item.set("localSheetId", &sheets.len().to_string());
            sheet_rename::xml(&mut item, &refs, Some(&name))?;
            names.push(item);
        }
    }
    package.put("xl/workbook.xml", &book);
    package.put("xl/_rels/workbook.xml.rels", &links);
    let mut next = reload_sheet_edit(&staged, package)?;
    let Content::Sheets(result) = &next.content else {
        unreachable!()
    };
    if result.len() != sheets.len() + 1 || result.last().unwrap().name != name {
        return Err("複製したシートを確認できません".into());
    }
    next.active_sheet_name = Some(name);
    next.dirty = true;
    Ok(next)
}

#[test]
fn sheet_clone_redirects_explicit_self_references_and_keeps_other_sheets() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].name = "見積書".into();
    sheets[0].print.range = "A1:C10".into();
    sheets[0].ensure_cell(1, 1).input = "7".into();
    sheets[0].ensure_cell(1, 2).input = "='見積書'!A1+'単価'!A1".into();
    sheets.push(Sheet::new("単価"));
    sheets[1].ensure_cell(1, 1).input = "5".into();
    let mut copy = duplicate_sheet(&doc, 0).unwrap();
    let Content::Sheets(sheets) = &mut copy.content else {
        unreachable!()
    };
    assert_eq!(sheets[2].name, "見積書 (2)");
    assert_eq!(sheets[2].print.range, sheets[0].print.range);
    assert!(!sheets[2].print.range.is_empty());
    assert_ne!(sheets[0].source_part, sheets[2].source_part);
    sheets[2].ensure_cell(1, 1).input = "10".into();
    copy.recalculate();
    let mut copy = xlsx::read(xlsx::write(&copy).unwrap()).unwrap();
    copy.recalculate();
    let Content::Sheets(sheets) = &copy.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["B1"].display, "12");
    assert_eq!(sheets[2].cells["B1"].display, "15");
    assert_eq!(sheets[2].print.range, sheets[0].print.range);
    assert_eq!(copy_name(sheets, "見積書"), "見積書 (3)");
    let long = copy_name(sheets, &"🚀".repeat(15));
    assert!(long.encode_utf16().count() <= 31);
}

#[test]
fn monthly_sheet_clone_keeps_its_own_chart_ranges() {
    let doc = crate::formats::open(std::path::Path::new("examples/売上月報.xlsx")).unwrap();
    let next = duplicate_sheet(&doc, 1).unwrap();
    let saved = xlsx::write(&next).unwrap();
    let mut formulas = Vec::new();
    for (path, bytes) in &saved.parts {
        if path.starts_with("xl/charts/") && path.ends_with(".xml") {
            let xml = String::from_utf8_lossy(bytes);
            if xml.contains("$B$2:$B$4") {
                formulas.push(xml.contains("月報 (2)"));
            }
        }
    }
    formulas.sort();
    assert_eq!(formulas, [false, true]);
    let reopened = xlsx::read(saved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[1].charts.len(), 1);
    assert_eq!(sheets[2].charts.len(), 1);
}
