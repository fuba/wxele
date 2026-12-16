mod columns;
use super::Element;
use crate::Result;
pub(crate) use columns::{PasteColumns, append_paste_columns, edit_column};
use std::ops::Range;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
fn range_markers(e: &Element, result: &mut std::collections::BTreeMap<(u8, String), usize>) {
    if e.namespace_uri() == Some(W) {
        let group = match e.local() {
            "bookmarkStart" | "bookmarkEnd" => Some(0),
            "commentRangeStart" | "commentRangeEnd" | "commentReference" => Some(1),
            "permStart" | "permEnd" => Some(2),
            "moveFromRangeStart" | "moveFromRangeEnd" => Some(3),
            "moveToRangeStart" | "moveToRangeEnd" => Some(4),
            "customXmlInsRangeStart" | "customXmlInsRangeEnd" => Some(5),
            "customXmlDelRangeStart" | "customXmlDelRangeEnd" => Some(6),
            "customXmlMoveFromRangeStart" | "customXmlMoveFromRangeEnd" => Some(7),
            "customXmlMoveToRangeStart" | "customXmlMoveToRangeEnd" => Some(8),
            _ => None,
        };
        if let Some(group) = group
            && let Some(id) = e.attr("w:id")
        {
            *result.entry((group, id.to_owned())).or_default() += 1;
        }
    }
    for child in e.elements() {
        range_markers(child, result);
    }
}
pub(super) fn markers(e: &Element) -> std::collections::BTreeMap<(u8, String), usize> {
    let mut result = std::collections::BTreeMap::new();
    range_markers(e, &mut result);
    result
}
pub(super) fn validate_removal(
    e: &Element,
    all: &std::collections::BTreeMap<(u8, String), usize>,
) -> Result<()> {
    let mut inside = std::collections::BTreeMap::new();
    range_markers(e, &mut inside);
    if inside.iter().any(|(id, count)| all.get(id) != Some(count)) {
        return Err(
            "削除範囲をまたぐブックマーク・注釈等の削除は未対応です。文書は変更していません".into(),
        );
    }
    validate_fields(e)
}
fn validate_fields(e: &Element) -> Result<()> {
    fn fields(e: &Element, depth: &mut usize) -> Result<()> {
        if e.namespace_uri() == Some(W) && e.local() == "fldChar" {
            match e.attr("w:fldCharType") {
                Some("begin") => *depth += 1,
                Some("end") => {
                    *depth = depth
                        .checked_sub(1)
                        .ok_or("削除範囲をまたぐフィールドの削除は未対応です")?
                }
                Some("separate") if *depth == 0 => {
                    return Err("削除範囲をまたぐフィールドの削除は未対応です".into());
                }
                _ => {}
            }
        }
        for child in e.elements() {
            fields(child, depth)?;
        }
        Ok(())
    }
    let mut depth = 0;
    fields(e, &mut depth)?;
    if depth != 0 {
        return Err("削除範囲をまたぐフィールドの削除は未対応です".into());
    }
    Ok(())
}
fn empty_paragraph(parent: &Element, source: &Element) -> Result<Element> {
    fn strip_history(e: &mut Element) {
        e.children.retain(|n| !matches!(n,super::Node::Element(c) if (c.namespace_uri()==Some(W)&&matches!(c.local(),"ins"|"del"|"numberingChange"|"pPrChange"|"rPrChange")) || matches!(c.local(),"conflictIns"|"conflictDel")));
        for child in e.elements_mut() {
            strip_history(child);
        }
    }
    fn first(e: &Element) -> Option<&Element> {
        if e.namespace_uri() == Some(W) && e.local() == "p" {
            return Some(e);
        }
        e.elements().find_map(first)
    }
    let source = first(source).ok_or("セルの段落がありません")?;
    let mut p = parent.new_child("p");
    if let Some(properties) = source.child_ns("pPr", W) {
        let mut properties = properties.clone();
        properties.remove_ns("sectPr", W);
        properties.remove_ns("pPrChange", W);
        strip_history(&mut properties);
        if let Some(mark) = properties.child_ns_mut("rPr", W) {
            mark.remove_ns("rPrChange", W);
        }
        p.push(properties);
    }
    let mut run = p.new_child("r");
    if let Some(properties) = super::docx_styles::first_run(source)
        .and_then(|r| r.child_ns("rPr", W))
        .or_else(|| source.child_ns("pPr", W).and_then(|p| p.child_ns("rPr", W)))
    {
        let mut properties = properties.clone();
        properties.remove_ns("rPrChange", W);
        strip_history(&mut properties);
        run.push(properties);
    }
    run.push(run.value_child("t", ""));
    p.push(run);
    Ok(p)
}
fn table_at<'a>(e: &'a mut Element, ordinal: &mut usize) -> Option<&'a mut Element> {
    if e.namespace_uri() == Some(W) {
        if e.local() == "p" {
            return None;
        }
        if e.local() == "tbl" {
            if *ordinal == 0 {
                return Some(e);
            }
            *ordinal -= 1;
            return None;
        }
    }
    for child in e.elements_mut() {
        if let Some(found) = table_at(child, ordinal) {
            return Some(found);
        }
    }
    None
}
fn promote_vertical_origins(
    table: &mut Element,
    metadata: &Table,
    row_index: usize,
    position: usize,
    markers: &std::collections::BTreeMap<(u8, String), usize>,
) -> Result<()> {
    // Only ordinary empty continuation paragraphs may be replaced. In particular,
    // drawings, fields and foreign content must never disappear as a side effect.
    fn placeholder(e: &Element) -> bool {
        e.namespace_uri() == Some(W)
            && match e.local() {
                "tcPr" | "pPr" | "rPr" => true,
                "t" => e.text().is_empty(),
                "tc" | "p" | "r" => e.children.iter().all(|n| match n {
                    super::Node::Element(e) => placeholder(e),
                    super::Node::Text(t) => t.trim().is_empty(),
                    _ => false,
                }),
                _ => false,
            }
    }
    let super::Node::Element(source_row) = &table.children[position] else {
        unreachable!()
    };
    let mut removed = source_row.clone();
    let sources: Vec<_> = source_row
        .elements()
        .filter(|c| c.namespace_uri() == Some(W) && c.local() == "tc")
        .cloned()
        .collect();
    let mut moved = Vec::new();
    for (ci, cell) in metadata.rows[row_index].cells.iter().enumerate() {
        if cell.row_span <= 1 {
            continue;
        }
        // Promotion changes document order. External ranges would need their
        // endpoints reconstructed rather than merely moving one endpoint.
        validate_removal(&sources[ci], markers)?;
        let next_position = table.children.iter().enumerate().skip(position + 1)
            .find_map(|(i, n)| matches!(n, super::Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "tr").then_some(i))
            .ok_or("縦結合の継続行がありません")?;
        let next_geometry = &metadata.rows[row_index + 1];
        let target_index = next_geometry
            .cells
            .iter()
            .position(|c| c.column == cell.column && c.span == cell.span && c.continuation)
            .ok_or("縦結合の継続セルがありません")?;
        let super::Node::Element(next_row) = &mut table.children[next_position] else {
            unreachable!()
        };
        let target = next_row
            .elements_mut()
            .filter(|c| c.namespace_uri() == Some(W) && c.local() == "tc")
            .nth(target_index)
            .ok_or("縦結合の継続セルがありません")?;
        if !placeholder(target) {
            return Err("継続セルに本文や図形等がある縦結合の開始行は削除できません。文書は変更していません".into());
        }
        validate_removal(target, markers)?;
        let mut promoted = sources[ci].clone();
        let properties = promoted
            .child_ns_mut("tcPr", W)
            .ok_or("縦結合のセル属性がありません")?;
        properties.remove_ns("vMerge", W);
        if cell.row_span > 2 {
            properties.push(properties.new_child("vMerge").with("w:val", "restart"));
        } else {
            // The old bottom edge belongs to the continuation, not the origin.
            let bottom = target
                .child_ns("tcPr", W)
                .and_then(|p| p.child_ns("tcBorders", W))
                .and_then(|b| b.child_ns("bottom", W))
                .cloned();
            if let Some(borders) = properties.child_ns_mut("tcBorders", W) {
                borders.remove_ns("bottom", W);
            }
            if let Some(bottom) = bottom {
                if properties.child_ns("tcBorders", W).is_none() {
                    properties.push(properties.new_child("tcBorders"));
                }
                let borders = properties.child_ns_mut("tcBorders", W).unwrap();
                let position = borders.children.iter().position(|n| {
                    matches!(n, super::Node::Element(e) if e.namespace_uri() == Some(W) && matches!(e.local(), "end" | "right" | "insideH" | "insideV" | "tl2br" | "tr2bl"))
                }).unwrap_or(borders.children.len());
                borders
                    .children
                    .insert(position, super::Node::Element(bottom));
            }
        }
        // Keep destination extensions as well as the origin's properties.
        if let Some(destination) = target.child_ns("tcPr", W) {
            for extension in destination
                .elements()
                .filter(|e| e.namespace_uri() != Some(W))
            {
                properties.push(extension.clone());
            }
            for (name, value) in &destination.attrs {
                if !properties.attrs.iter().any(|(key, _)| key == name) {
                    properties.attrs.push((name.clone(), value.clone()));
                }
            }
        }
        super::docx::order_cell_properties(properties);
        for (name, value) in &target.attrs {
            if !promoted.attrs.iter().any(|(key, _)| key == name) {
                promoted.attrs.push((name.clone(), value.clone()));
            }
        }
        *target = promoted;
        moved.push(ci);
    }
    let mut ci = 0;
    removed.children.retain(|n| {
        if matches!(n, super::Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "tc")
        {
            let keep = !moved.contains(&ci);
            ci += 1;
            keep
        } else {
            true
        }
    });
    validate_removal(&removed, markers)
}
pub(crate) fn edit_row(
    doc: &mut crate::model::Document,
    paragraph: usize,
    edit: crate::model::WordTableRowEdit,
) -> Result<usize> {
    edit_rows(doc, paragraph, edit, None)
}

pub(crate) fn append_paste_rows(
    doc: &mut crate::model::Document,
    paragraph: usize,
    count: usize,
) -> Result<usize> {
    edit_rows(doc, paragraph, crate::model::WordTableRowEdit::Below, Some(count))
}

fn edit_rows(
    doc: &mut crate::model::Document,
    paragraph: usize,
    edit: crate::model::WordTableRowEdit,
    paste_count: Option<usize>,
) -> Result<usize> {
    use crate::model::*;
    let Content::Text(_) = &doc.content else {
        return Err("行の編集は文書の表で使えます".into());
    };
    let mut package = super::docx::write(doc)?;
    let mut root = package.get("word/document.xml")?;
    let plan = read(&root)?;
    let (table_index, row_index) = plan
        .tables
        .iter()
        .enumerate()
        .find_map(|(ti, t)| {
            t.rows
                .iter()
                .position(|r| r.cells.iter().any(|c| c.paragraphs.contains(&paragraph)))
                .map(|ri| (ti, ri))
        })
        .ok_or("表のセルにカーソルを置いてください")?;
    let metadata = &plan.tables[table_index];
    let row = &metadata.rows[row_index];
    if let Some(count) = paste_count {
        if row_index + 1 != metadata.rows.len() || count == 0 {
            return Err("表の末尾に行を追加できません".into());
        }
        if count > 1000 || count * row.cells.len() > 10000 {
            return Err("一度に追加できるのは1000行、合計10000セルまでです".into());
        }
    }
    let mut cursor = row.cells[0].paragraphs.start;
    let mut markers = std::collections::BTreeMap::new();
    if edit == WordTableRowEdit::Delete {
        range_markers(&root, &mut markers);
    }
    let mut ordinal = table_index;
    if edit == WordTableRowEdit::Delete && metadata.rows.len() == 1 {
        let target = table_at(&mut root, &mut ordinal).ok_or("表が見つかりません")?;
        validate_removal(target, &markers)?;
        *target = empty_paragraph(target, target)?;
    } else {
        let table = table_at(&mut root, &mut ordinal).ok_or("表が見つかりません")?;
        normalize_horizontal_table(table)?;
        let position = table
            .children
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                if let super::Node::Element(e) = n {
                    if e.namespace_uri() == Some(W) && e.local() == "tr" {
                        Some(i)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .nth(row_index)
            .ok_or("表の行が見つかりません")?;
        if edit == WordTableRowEdit::Delete {
            promote_vertical_origins(table, metadata, row_index, position, &markers)?;
            table.children.remove(position);
            if row_index + 1 == metadata.rows.len() {
                cursor = metadata.rows[row_index - 1].cells[0].paragraphs.start;
            }
        } else {
            let super::Node::Element(template) = &table.children[position] else {
                unreachable!()
            };
            let mut new_row = table.new_child("tr");
            if let Some(exceptions) = template.child_ns("tblPrEx", W) {
                let mut copied = exceptions.clone();
                copied.children.retain(|node| {
                    matches!(node, super::Node::Element(e) if e.namespace_uri() == Some(W)
                        && matches!(e.local(), "tblBorders" | "tblCellMar" | "tblCellSpacing" | "shd"))
                });
                if !copied.children.is_empty() {
                    new_row.push(copied);
                }
            }
            if let Some(properties) = template.child_ns("trPr", W) {
                let mut copied = new_row.new_child("trPr");
                for p in properties.elements().filter(|p| {
                    p.namespace_uri() == Some(W)
                        && matches!(
                            p.local(),
                            "cnfStyle"
                                | "gridBefore"
                                | "gridAfter"
                                | "wBefore"
                                | "wAfter"
                                | "trHeight"
                                | "hidden"
                                | "cantSplit"
                                | "tblHeader"
                                | "tblCellSpacing"
                                | "jc"
                        )
                }) {
                    copied.push(p.clone());
                }
                new_row.push(copied);
            }
            let boundary = row_index + usize::from(edit == WordTableRowEdit::Below);
            let continued: Vec<_> = metadata
                .rows
                .iter()
                .enumerate()
                .flat_map(|(ri, r)| {
                    r.cells
                        .iter()
                        .filter(move |c| ri < boundary && boundary < ri + c.row_span)
                        .map(|c| (c.column, c.span))
                })
                .collect();
            for (cell_index, source) in template
                .elements()
                .filter(|c| c.namespace_uri() == Some(W) && c.local() == "tc")
                .enumerate()
            {
                let mut tc = new_row.new_child("tc");
                if let Some(properties) = source.child_ns("tcPr", W) {
                    let mut copied = tc.new_child("tcPr");
                    for p in properties.elements().filter(|p| {
                        p.namespace_uri() == Some(W)
                            && matches!(
                                p.local(),
                                "cnfStyle"
                                    | "tcW"
                                    | "gridSpan"
                                    | "tcBorders"
                                    | "shd"
                                    | "noWrap"
                                    | "tcMar"
                                    | "textDirection"
                                    | "tcFitText"
                                    | "vAlign"
                                    | "hideMark"
                            )
                    }) {
                        copied.push(p.clone());
                    }
                    tc.push(copied);
                }
                let geometry = &row.cells[cell_index];
                if continued.contains(&(geometry.column, geometry.span)) {
                    if tc.child_ns("tcPr", W).is_none() {
                        tc.push(tc.new_child("tcPr"));
                    }
                    let properties = tc.child_ns_mut("tcPr", W).unwrap();
                    properties.push(properties.new_child("vMerge"));
                    super::docx::order_cell_properties(properties);
                }
                tc.push(empty_paragraph(&tc, source)?);
                new_row.push(tc);
            }
            if edit == WordTableRowEdit::Below {
                cursor = row.cells.last().unwrap().paragraphs.end;
            }
            if paste_count.is_some() && let Some(pr) = new_row.child_ns_mut("trPr", W) {
                pr.remove_ns("tblHeader", W);
                pr.remove_ns("hidden", W);
            }
            let at = position + usize::from(edit == WordTableRowEdit::Below);
            table.children.splice(at..at, std::iter::repeat_n(
                super::Node::Element(new_row), paste_count.unwrap_or(1),
            ));
        }
    }
    read(&root)?;
    package.put("word/document.xml", &root);
    let xml =
        String::from_utf8(package.parts["word/document.xml"].clone()).map_err(|e| e.to_string())?;
    let parsed = super::docx::read(package)?;
    doc.content = parsed.content;
    doc.word_document_xml = Some(std::sync::Arc::new(xml));
    doc.dirty = true;
    Ok(cursor)
}
pub(crate) fn insert(
    doc: &mut crate::model::Document,
    after: usize,
    rows: usize,
    columns: usize,
) -> Result<usize> {
    insert_cells(doc, after, rows, columns, None, None)
}

pub(crate) fn paste_table(
    doc: &mut crate::model::Document,
    after: usize,
    text: &str,
    html: Option<&str>,
) -> Result<(usize, usize, usize)> {
    if text.is_empty() {
        return Err("貼り付ける表をコピーしてください".into());
    }
    let values = crate::sheet_clipboard::parse_text(text)?;
    let rows = values.len();
    let columns = values.first().map_or(0, Vec::len);
    let first = insert_cells(doc, after, rows, columns, Some(values), html)?;
    Ok((first, rows, columns))
}

#[test]
fn pasted_rows_retain_manual_minimums_and_alignment_after_filtering() {
    use crate::model::{Content, Document, Kind};
    use crate::sheet_clipboard::CopyBuffer;
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else { unreachable!() };
    let sheet = &mut sheets[0];
    sheet.default_row_height_custom = Some(true);
    sheet.default_row_height = 24.;
    sheet.heights.extend([(1, 42.25), (2, 91.), (4, 60.)]);
    sheet.automatic_row_heights.insert(4, 60.);
    sheet.print.repeat_rows = "1:1".into();
    for (r, position) in [(1, "center"), (2, "top"), (3, "bottom"), (4, "top")] {
        let cell = sheet.ensure_cell(r, 1);
        cell.input = format!("品名{r}");
        cell.style.vertical = position.into();
    }
    source.recalculate();
    let selected = [1, 3, 4].into_iter().collect();
    let copy = CopyBuffer::copy_visible(&source, 0, (1, 1, 4, 1), Some(&selected)).unwrap();
    let html = copy.html("test");
    for invalid in [false, true] {
        let data = if invalid {
            html.replace(r#"data-wxele-min-twips="845""#, r#"data-wxele-min-twips="9000""#)
        } else {
            html.clone()
        };
        let mut doc = Document::new(Kind::Document);
        paste_table(&mut doc, 0, copy.text(), Some(&data)).unwrap();
        let package = super::docx::write(&doc).unwrap();
        let tables = read(&package.get("word/document.xml").unwrap()).unwrap();
        let rows = &tables.tables[0].rows;
        assert!(rows[0].header);
        assert_eq!(rows[0].height, if invalid { 0. } else { 42.25 });
        assert_eq!(rows[1].height, 24.);
        assert_eq!(rows[2].height, 0.);
        assert!(rows.iter().all(|row| !row.exact));
        assert_eq!(rows.iter().map(|row| row.cells[0].vertical.as_str()).collect::<Vec<_>>(),
            ["center", "bottom", "top"]);
    }
}

#[test]
fn pasted_print_titles_only_repeat_a_complete_leading_block() {
    use crate::model::{Content, Document, Kind};
    use crate::sheet_clipboard::CopyBuffer;
    let check = |titles: &str, visible: &[u32], merge: Option<&str>, expected: usize| {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else { unreachable!() };
        let sheet = &mut sheets[0];
        sheet.print.repeat_rows = titles.into();
        for row in 1..=6 {
            sheet.ensure_cell(row, 1).input = format!("項目{row}");
            sheet.ensure_cell(row, 2).input = row.to_string();
        }
        if let Some(area) = merge {
            sheet.merges.push(area.into());
        }
        source.recalculate();
        let selected = visible.iter().copied().collect();
        let copy = CopyBuffer::copy_visible(&source, 0, (1, 1, 6, 2), Some(&selected)).unwrap();
        let html = copy.html("test");
        let mut doc = Document::new(Kind::Document);
        paste_table(&mut doc, 0, copy.text(), Some(&html)).unwrap();
        let package = super::docx::write(&doc).unwrap();
        let tables = read(&package.get("word/document.xml").unwrap()).unwrap();
        let rows = &tables.tables[0].rows;
        assert_eq!(rows.len(), visible.len());
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(row.header, index < expected, "{titles} {visible:?} {merge:?} row {index}");
        }
    };
    check("1:2", &[1, 2, 3, 6], Some("A1:A2"), 2);
    check("1:2", &[1, 3, 6], None, 1);
    check("2:3", &[2, 3, 5], None, 2);
    check("2:3", &[1, 2, 3, 5], None, 0);
    check("1:2", &[1, 2, 3, 4], Some("A2:A3"), 0);
    check("1:2", &[1, 2], None, 0);
    check("1:1,3:3", &[1, 2, 3, 6], None, 1);
}

#[test]
fn pasted_sheet_table_round_trips_merged_cells_shading_and_ruby() {
    use crate::model::{Content, Document, Kind, PhoneticRun, Style, ParagraphAlignment};
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else { panic!() };
    let sheet = &mut sheets[0];
    sheet.merges.push("A1:B2".into());
    let title = sheet.ensure_cell(1, 1);
    title.input = "😀東京支店".into();
    title.original_input = Some(title.input.clone());
    title.style.bold = true;
    title.style.horizontal = "center".into();
    title.style.fill = Some([221, 238, 255]);
    title.style.color = [10, 20, 30];
    title.rich_text_runs = vec![crate::model::CellTextRun {
        range: "😀東".len().."😀東京".len(),
        color: Some([255, 128, 64]),
        italic: Some(true),
        underline: Some("doubleAccounting".into()),
        ..Default::default()
    }];
    title.phonetic_text = Some("とうきょう".into());
    title.show_phonetic = true;
    title.phonetic_font = Some(Style { size: 6., ..Default::default() });
    title.phonetic_runs = vec![PhoneticRun { start: 2, end: 4, text: "とうきょう".into() }];
    sheet.ensure_cell(1, 2).style.borders.right = Some(crate::model::CellBorder {
        style: "mediumDashDot".into(), color: [125, 34, 50],
    });
    sheet.ensure_cell(2, 1).style.borders.bottom = Some(crate::model::CellBorder {
        style: "double".into(), color: [9, 15, 23],
    });
    sheet.ensure_cell(1, 3).input = "売上".into();
    sheet.ensure_cell(2, 3).input = "=12*3".into();
    source.recalculate();
    let copy = crate::sheet_clipboard::CopyBuffer::copy(&source, 0, (1, 1, 2, 3)).unwrap();
    let html = copy.html("test");
    let mut doc = Document::new(Kind::Document);
    paste_table(&mut doc, 0, copy.text(), Some(&html)).unwrap();
    let package = super::docx::write(&doc).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let tables = read(&root).unwrap();
    let cell = &tables.tables[0].rows[0].cells[0];
    assert_eq!((cell.span, cell.row_span), (2, 2));
    assert!(cell.fill.is_some());
    let right = cell.borders[1].as_ref().unwrap();
    assert_eq!((right.style.as_str(), right.width, right.color), ("dotDash", 1.5, [125, 34, 50]));
    let xml = std::str::from_utf8(&package.parts["word/document.xml"]).unwrap();
    assert!(xml.contains("とうきょう") && xml.contains("w:rubyBase") && xml.contains("DDEEFF"), "{xml}");
    let base = xml.split_once("<w:rubyBase>").unwrap().1.split_once("</w:rubyBase>").unwrap().0;
    assert!(base.contains("FF8040") && base.contains("double") && base.contains(">京<"), "{base}");
    assert!(xml.contains("090F17") && xml.contains("w:bottom w:val=\"double\""), "{xml}");
    let reopened = super::docx::read(package).unwrap();
    let Content::Text(p) = reopened.content else { panic!() };
    assert_eq!(p[1].text, "😀東京支店");
    assert!(p[1].style.bold);
    assert_eq!(p[1].style.color, [10, 20, 30]);
    assert_eq!(p[1].format.alignment, ParagraphAlignment::Center);
    assert_eq!(p[4].text, "36");

    let mut plain = Document::new(Kind::Document);
    paste_table(&mut plain, 0, "別の表", Some(&html)).unwrap();
    let Content::Text(p) = plain.content else { panic!() };
    assert_eq!(p[1].text, "別の表");
    assert!(!p[1].style.bold);
}

fn pasted_borders(props: &mut Element, edges: &crate::model::CellBorders) {
    let mut borders = props.new_child("tcBorders");
    for (tag, edge) in [
        ("top", edges.top.as_ref()),
        ("left", edges.left.as_ref()),
        ("bottom", edges.bottom.as_ref()),
        ("right", edges.right.as_ref()),
        ("tl2br", edges.diagonal.as_ref().filter(|_| edges.diagonal_down)),
        ("tr2bl", edges.diagonal.as_ref().filter(|_| edges.diagonal_up)),
    ] {
        let Some(edge) = edge else { continue };
        let kind = match edge.style.as_str() {
            "none" => "none",
            "double" => "double",
            "dotted" => "dotted",
            "dashed" | "mediumDashed" => "dashed",
            "dashDot" | "mediumDashDot" => "dotDash",
            "dashDotDot" | "mediumDashDotDot" => "dotDotDash",
            "slantDashDot" => "dashDotStroked",
            _ => "single",
        };
        // DOCX specifies each stroke in eighths of a point. Match the
        // outside width of both spreadsheet strokes and their gap.
        let points = if kind == "double" {
            (2. * crate::cells::DOUBLE_BORDER_OFFSET + crate::cells::DOUBLE_BORDER_STROKE_WIDTH) / 3.
        } else {
            crate::cells::border_width(&edge.style)
        };
        let width = (points * 8.).round() as u16;
        let [r, g, b] = edge.color;
        borders.push(borders.new_child(tag)
            .with("w:val", kind)
            .with("w:sz", &width.to_string())
            .with("w:color", &format!("{r:02X}{g:02X}{b:02X}")));
    }
    if !borders.children.is_empty() {
        props.push(borders);
    }
}

fn pasted_runs(
    run: &Element,
    cell: &crate::model::Paragraph,
    styles: &[crate::model::CellTextRun],
    range: Range<usize>,
) -> Vec<super::Node> {
    use crate::model::CellTextScript;
    use super::Node;
    let mut runs = Vec::new();
    let mut start = range.start;
    let mut index = styles.partition_point(|part| part.range.end <= start);
    while start < range.end {
        let mut style = cell.style.clone();
        let mut end = range.end;
        if let Some(part) = styles.get(index) {
            if start < part.range.start {
                end = end.min(part.range.start);
            } else {
                end = end.min(part.range.end);
                style = crate::layout::cell_run_style(&cell.style, part, 1.);
                index += 1;
            }
        }
        style.size = style.size.max(0.5);
        match style.underline.as_str() {
            "singleAccounting" => style.underline = "single".into(),
            "doubleAccounting" => style.underline = "double".into(),
            _ => {}
        }
        let mut props = super::docx::run_properties(run, &style);
        if style.cell_script != CellTextScript::Baseline {
            let script = if style.cell_script == CellTextScript::Superscript {
                "superscript"
            } else {
                "subscript"
            };
            props.push(props.new_child("vertAlign").with("w:val", script));
            super::docx::order_run_properties(&mut props);
        }
        let mut children = vec![Node::Element(props)];
        let text = cell.text[start..end].replace("\r\n", "\n").replace('\r', "\n");
        children.extend(super::docx::text_nodes(run, &text, &[]));
        runs.push(Node::Element(run.clone_with_children(children)));
        start = end;
    }
    runs
}

fn pasted_paragraph(
    cell: &crate::model::Paragraph,
    format: &crate::sheet_clipboard::WordCellFormat,
) -> Element {
    use super::{Node, word_selection::{RubyReading, new_ruby, valid_ruby_text}};
    use crate::model::PhoneticAlignment;
    let mut p = super::docx::paragraph(cell);
    if cell.text.is_empty() || (format.readings.is_empty() && format.rich_text.is_empty()
        && cell.style.cell_script == crate::model::CellTextScript::Baseline && !cell.text.contains('\r'))
    {
        return p;
    }
    // Clipboard readings use UTF-16 offsets. Split only at whole scalar boundaries.
    let mut units = 0;
    let mut offsets = std::collections::BTreeMap::new();
    for (byte, ch) in cell.text.char_indices() {
        offsets.insert(units, byte);
        units += ch.len_utf16();
    }
    offsets.insert(units, cell.text.len());
    let Some(Node::Element(run)) = p.children.pop() else { return p };
    let fragments = |range| pasted_runs(&run, cell, &format.rich_text, range);
    let base_size = (cell.style.size * 2.).round().clamp(1., 2000.) as u16;
    let font = format.reading_font.as_ref();
    let mut cursor = 0;
    for reading in &format.readings {
        let (Some(&start), Some(&end)) = (offsets.get(&reading.start), offsets.get(&reading.end))
            else { continue };
        if start < cursor || start >= end || !valid_ruby_text(&reading.text)
            || cell.text[start..end].contains(['\n', '\t'])
        {
            continue;
        }
        if cursor < start {
            p.children.extend(fragments(cursor..start));
        }
        let ruby = new_ruby(&run, RubyReading {
            text: &reading.text,
            size: font.map(|f| (f.size * 2.).round() as u16),
            raise_half_points: 0,
            font: font.map(|f| f.font.as_str()).filter(|f| !f.is_empty()),
            alignment: match format.alignment {
                Some(PhoneticAlignment::Left) => "left",
                Some(PhoneticAlignment::Distributed) => "distributeSpace",
                _ => "center",
            },
            base_sizes: &[],
            format_only: false,
        }, base_size, fragments(start..end));
        p.push(run.clone_with_children(vec![Node::Element(ruby)]));
        cursor = end;
    }
    if cursor < cell.text.len() {
        p.children.extend(fragments(cursor..cell.text.len()));
    }
    p
}

#[test]
fn table_grid_preserves_total_width_and_reserves_space_for_narrow_cells() {
    assert_eq!(table_grid(12000, 3, Some(&[2., 1., 1.])), [6000, 3000, 3000]);
    assert_eq!(table_grid(12000, 3, Some(&[0., 1., 1.])), [140, 5930, 5930]);
    assert_eq!(table_grid(420, 3, Some(&[0., 0., 0.])), [140; 3]);
    for columns in 1..=63 {
        let hints = (0..columns).map(|i| (i * i) as f32).collect::<Vec<_>>();
        for total in [columns as u32 * 140, 9823, 15007] {
            let grid = table_grid(total, columns, Some(&hints));
            assert_eq!(grid.iter().sum::<u32>(), total);
            assert!(grid.iter().all(|&width| width >= 140));
        }
    }
}

#[test]
fn pasted_table_uses_destination_columns_and_gutter_and_rejects_invalid_hints() {
    use crate::model::{Content, Document, Kind};
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else { panic!() };
    sheets[0].widths.insert(3, 120.);
    sheets[0].widths.insert(4, 60.);
    sheets[0].ensure_cell(2, 3).input = "品名".into();
    sheets[0].ensure_cell(2, 4).input = "数量".into();
    source.recalculate();
    let copy = crate::sheet_clipboard::CopyBuffer::copy(&source, 0, (2, 3, 2, 4)).unwrap();
    let html = copy.html("width");
    for (hints, ratio) in [("120 60", 2.), ("NaN 60", 1.), ("45 -5", 1.), ("12", 1.)] {
        let mut doc = Document::new(Kind::Document);
        super::docx::set_section_equal_columns(&mut doc, 0, 2).unwrap();
        super::docx::set_section_equal_column_gap(&mut doc, 0, 360).unwrap();
        super::docx::set_section_gutter(&mut doc, 0, 240).unwrap();
        let page = &doc.print;
        let margins = page.page_margins();
        let expected = (page.size().0 - margins.left - margins.right - 12. - 18.) / 2.;
        let fragment = html.replace("120 60", hints);
        paste_table(&mut doc, 0, copy.text(), Some(&fragment)).unwrap();
        let package = super::docx::write(&doc).unwrap();
        let tables = read(&package.get("word/document.xml").unwrap()).unwrap();
        let grid = &tables.tables[0].grid;
        assert!((grid.iter().sum::<f32>() - expected).abs() < 0.1, "{grid:?}, {expected}");
        assert!((grid[0] / grid[1] - ratio).abs() < 0.002, "{hints}: {grid:?}");
    }
}

// Widths are twips. Reserve the cell padding plus one point of content
// for narrow columns, then distribute the remainder proportionally.
fn table_grid(total: u32, columns: usize, hints: Option<&[f32]>) -> Vec<u32> {
    const MIN: u32 = 140;
    let weights = hints.filter(|v| v.len() == columns && v.iter().any(|&x| x > 0.))
        .map(|v| v.iter().map(|&x| f64::from(x)).collect::<Vec<_>>())
        .unwrap_or_else(|| vec![1.; columns]);
    let mut remaining = total;
    let mut widths = vec![0; columns];
    loop {
        let sum = weights.iter().zip(&widths).filter(|(_, w)| **w == 0)
            .map(|(weight, _)| *weight).sum::<f64>();
        let scale = f64::from(remaining) / sum;
        let mut fixed = false;
        for (&weight, width) in weights.iter().zip(&mut widths) {
            if *width == 0 && weight * scale < f64::from(MIN) {
                *width = MIN;
                remaining -= MIN;
                fixed = true;
            }
        }
        if !fixed || remaining == 0 {
            break;
        }
    }
    let sum = weights.iter().zip(&widths).filter(|(_, w)| **w == 0)
        .map(|(weight, _)| *weight).sum::<f64>();
    let mut used = 0;
    let mut cumulative = 0.;
    for (&weight, width) in weights.iter().zip(&mut widths) {
        if *width == 0 {
            cumulative += weight;
            let next = (cumulative / sum * f64::from(remaining)).round() as u32;
            *width = next - used;
            used = next;
        }
    }
    widths
}

fn insert_cells(
    doc: &mut crate::model::Document,
    after: usize,
    rows: usize,
    columns: usize,
    values: Option<Vec<Vec<String>>>,
    html: Option<&str>,
) -> Result<usize> {
    use crate::model::*;
    if doc.read_only {
        return Err("読み取り専用の文書には表を挿入できません".into());
    }
    let Content::Text(paragraphs) = &doc.content else {
        return Err("表の挿入は文書で使えます".into());
    };
    if !(1..=1000).contains(&rows) || !(1..=63).contains(&columns) || rows * columns > 10000 {
        return Err("表は1〜1000行、1〜63列、合計10000セル以内で指定してください".into());
    }
    let current = paragraphs.get(after).ok_or("挿入先の段落がありません")?;
    let mut style = current.style.clone();
    style.bold = false;
    let mut cell = Paragraph {
        text: String::new(),
        style,
        format: ParagraphFormat {
            after: Some(0.),
            line: Some(ParagraphLineSpacing::Multiple(1.)),
            ..Default::default()
        },
        page_break_before: false,
    };
    // The paragraph can end a section. The inserted table belongs to the next one.
    let width = super::docx::table_inline_extent(doc, after + 1)?;
    if !width.is_finite() || width / (columns as f32) < 7. {
        return Err("用紙の本文幅に対して列が多すぎます".into());
    }
    let mut package = super::docx::write(doc)?;
    let mut root = package.get("word/document.xml")?;
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    fn paragraph_count(e: &Element) -> usize {
        if e.namespace_uri() == Some(W) && e.local() == "p" {
            1
        } else {
            e.elements().map(paragraph_count).sum()
        }
    }
    let mut index = 0;
    let mut position = None;
    for (i, node) in body.children.iter().enumerate() {
        if let super::Node::Element(e) = node {
            let count = paragraph_count(e);
            if (index..index + count).contains(&after) {
                if e.namespace_uri() != Some(W) || e.local() != "p" {
                    return Err(
                        "表やコンテンツ枠の中への表挿入は未対応です。本文の段落を選んでください"
                            .into(),
                    );
                }
                position = Some(i + 1);
                break;
            }
            index += count;
        }
    }
    let position = position.ok_or("挿入先の本文段落が見つかりません")?;
    let mut table = body.new_child("tbl");
    let mut properties = table.new_child("tblPr");
    properties.push(
        properties
            .new_child("tblW")
            .with("w:type", "dxa")
            .with("w:w", &((width * 20.).round() as u32).to_string()),
    );
    let formats = html.and_then(|html| {
        crate::sheet_clipboard::word_cell_formats(html, values.as_deref()?)
    }).unwrap_or_default();
    let has_lines = formats.cells.iter().any(|cell| cell.borders != CellBorders::default());
    // Keep the default grid for unformatted lists, but do not invent lines
    // between cells when the source has an explicit border layout.
    let mut borders = properties.new_child("tblBorders");
    for edge in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        let side = borders.new_child(edge);
        borders.push(if has_lines {
            // "nil" also suppresses the adjacent cell's explicit stroke.
            side.with("w:val", "none")
        } else {
            side.with("w:val", "single").with("w:sz", "4").with("w:color", "808080")
        });
    }
    properties.push(borders);
    properties.push(properties.new_child("tblLayout").with("w:type", "fixed"));
    let mut padding = properties.new_child("tblCellMar");
    for edge in ["top", "left", "bottom", "right"] {
        padding.push(
            padding
                .new_child(edge)
                .with("w:type", "dxa")
                .with("w:w", "60"),
        );
    }
    properties.push(padding);
    table.push(properties);
    let mut grid = table.new_child("tblGrid");
    let total = (width * 20.).round() as u32;
    let widths = table_grid(total, columns, formats.widths.as_deref());
    for width in &widths {
        grid.push(grid.new_child("gridCol").with("w:w", &width.to_string()));
    }
    table.push(grid);
    let header_rows = formats.header_rows;
    let row_layouts = formats.row_layouts;
    let mut formats = formats.cells.into_iter();
    let default_style = cell.style.clone();
    let mut values = values.into_iter().flatten().flatten();
    for index in 0..rows {
        let mut row = table.new_child("tr");
        let layout = row_layouts.get(index).copied().unwrap_or_default();
        if index < header_rows || layout.height > 0 || layout.cant_split {
            let mut properties = row.new_child("trPr");
            if layout.cant_split {
                properties.push(properties.new_child("cantSplit"));
            }
            if layout.height > 0 {
                properties.push(properties.new_child("trHeight")
                    .with("w:val", &layout.height.to_string())
                    .with("w:hRule", if layout.exact { "exact" } else { "atLeast" }));
            }
            if index < header_rows {
                properties.push(properties.new_child("tblHeader"));
            }
            row.push(properties);
        }
        for column in 0..columns {
            cell.text = values.next().unwrap_or_default();
            let format = formats.next().unwrap_or_default();
            if format.covered {
                continue;
            }
            cell.style = format.style.clone().unwrap_or_else(|| default_style.clone());
            cell.format.alignment = match cell.style.horizontal.as_str() {
                "center" | "centerContinuous" => ParagraphAlignment::Center,
                "right" => ParagraphAlignment::Right,
                "justify" => ParagraphAlignment::Justify,
                "distributed" => ParagraphAlignment::Distributed,
                _ => ParagraphAlignment::Left,
            };
            cell.style.underline = match cell.style.underline.as_str() {
                "singleAccounting" => "single".into(),
                "doubleAccounting" => "double".into(),
                _ => cell.style.underline.clone(),
            };
            if cell.text.chars().any(|c| matches!(c as u32, 0..=8 | 11..=12 | 14..=31 | 65534..=65535)) {
                return Err("表に文書で使用できない制御文字があります".into());
            }
            let mut tc = row.new_child("tc");
            let mut props = tc.new_child("tcPr");
            let preferred = widths[column..column + format.span.max(1)].iter().sum::<u32>();
            props.push(props.new_child("tcW").with("w:type", "dxa")
                .with("w:w", &preferred.to_string()));
            if format.span > 1 {
                props.push(props.new_child("gridSpan").with("w:val", &format.span.to_string()));
            }
            if let Some(kind) = format.vertical {
                props.push(props.new_child("vMerge").with("w:val", kind));
            }
            pasted_borders(&mut props, &format.borders);
            if let Some([r, g, b]) = format.style.as_ref().and_then(|s| s.fill) {
                props.push(props.new_child("shd").with("w:val", "clear")
                    .with("w:fill", &format!("{r:02X}{g:02X}{b:02X}")));
            }
            if let Some(style) = &format.style {
                let align = match style.vertical.as_str() {
                    "top" => "top",
                    "center" => "center",
                    _ => "bottom",
                };
                props.push(props.new_child("vAlign").with("w:val", align));
            }
            if !props.children.is_empty() {
                tc.push(props);
            }
            tc.push(pasted_paragraph(&cell, &format));
            row.push(tc);
        }
        table.push(row);
    }
    let escape = body.children[position..]
        .iter()
        .find_map(|n| {
            if let super::Node::Element(e) = n {
                Some(e.local() != "p" || e.namespace_uri() != Some(W))
            } else {
                None
            }
        })
        .unwrap_or(true);
    body.children.insert(position, super::Node::Element(table));
    if escape {
        body.children.insert(
            position + 1,
            super::Node::Element(super::docx::paragraph(&cell)),
        );
    }
    package.put("word/document.xml", &root);
    let xml =
        String::from_utf8(package.parts["word/document.xml"].clone()).map_err(|e| e.to_string())?;
    let parsed = super::docx::read(package)?;
    doc.content = parsed.content;
    doc.word_document_xml = Some(std::sync::Arc::new(xml));
    doc.dirty = true;
    Ok(after + 1)
}
pub(crate) fn header_at(
    doc: &crate::model::Document,
    paragraph: usize,
) -> Result<Option<(usize, bool)>> {
    row_flag_at(doc, paragraph, false)
}

fn cell_at_paragraph(table: &Table, paragraph: usize) -> Option<(usize, usize)> {
    let (row, column) = table.rows.iter().enumerate().find_map(|(row, info)| {
        info.cells
            .iter()
            .position(|cell| cell.paragraphs.contains(&paragraph))
            .map(|column| (row, column))
    })?;
    let cell = &table.rows[row].cells[column];
    if !cell.continuation {
        return Some((row, column));
    }
    table.rows[..row]
        .iter()
        .enumerate()
        .rev()
        .find_map(|(origin, info)| {
            info.cells
                .iter()
                .position(|candidate| {
                    candidate.column == cell.column
                        && candidate.span == cell.span
                        && !candidate.continuation
                        && candidate.row_span > row - origin
                })
                .map(|column| (origin, column))
        })
}

fn row_at_paragraph(table: &Table, paragraph: usize) -> Option<usize> {
    table.rows.iter().position(|row| {
        row.cells
            .iter()
            .any(|cell| cell.paragraphs.contains(&paragraph))
    })
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CellBorderTarget {
    #[default]
    All,
    Top,
    Right,
    Bottom,
    Left,
    DownDiagonal,
    UpDiagonal,
}

impl CellBorderTarget {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Top,
        Self::Right,
        Self::Bottom,
        Self::Left,
        Self::DownDiagonal,
        Self::UpDiagonal,
    ];

    fn includes(self, edge: usize) -> bool {
        (self == Self::All && edge < 4) || self as usize == edge + 1
    }

    pub(crate) fn line_styles(self) -> &'static [super::PageBorderLine] {
        use super::PageBorderLine::*;
        match self {
            Self::DownDiagonal | Self::UpDiagonal => &[
                Single,
                Double,
                Dotted,
                Dashed,
                DashSmallGap,
                DotDash,
                DotDotDash,
            ],
            _ => super::PageBorderLine::PARAGRAPH_STYLES,
        }
    }
}

impl std::fmt::Display for CellBorderTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::All => "外枠全体",
            Self::Top => "上辺",
            Self::Right => "右辺",
            Self::Bottom => "下辺",
            Self::Left => "左辺",
            Self::DownDiagonal => "右下がり斜線",
            Self::UpDiagonal => "右上がり斜線",
        })
    }
}

fn cell_outline_borders(
    table: &Table,
    first: usize,
    column: usize,
    target: CellBorderTarget,
) -> impl Iterator<Item = Option<&Border>> {
    let origin = &table.rows[first].cells[column];
    table.rows[first..first + origin.row_span]
        .iter()
        .enumerate()
        .flat_map(move |(row, info)| {
            info.cells
                .iter()
                .find(|cell| cell.column == origin.column && cell.span == origin.span)
                .into_iter()
                .flat_map(move |cell| {
                    cell.borders
                        .iter()
                        .chain(&cell.diagonals)
                        .enumerate()
                        .filter_map(move |(edge, border)| {
                            let outer = match edge {
                                0 => row == 0,
                                2 => row + 1 == origin.row_span,
                                4 | 5 => row == 0,
                                _ => true,
                            };
                            if !outer || !target.includes(edge) {
                                return None;
                            }
                            Some(border.as_ref().filter(|border| border.width > 0.))
                        })
                })
        })
}

fn cell_outline_value<T: PartialEq>(
    table: &Table,
    first: usize,
    column: usize,
    target: CellBorderTarget,
    value: impl Fn(&Border) -> T + Copy,
) -> Option<T> {
    let mut values =
        cell_outline_borders(table, first, column, target).map(|border| border.map(value));
    let first = values.next()??;
    values
        .all(|value| value.as_ref() == Some(&first))
        .then_some(first)
}

pub(crate) struct TableLayout {
    pub end: usize,
    pub cell_vertical: Option<String>,
    pub cell_text_direction: Option<CellTextDirection>,
    pub cell_no_wrap: Option<bool>,
    pub cell_fit_text: Option<bool>,
    pub cell_width: Option<(f32, bool)>,
    pub cell_margins: Option<[f32; 4]>,
    pub cell_fill: Option<Shading>,
    outline_present: [bool; 7],
    outline_lines: [Option<super::PageBorderLine>; 7],
    outline_widths: [Option<f32>; 7],
    outline_colors: [Option<[u8; 3]>; 7],
    cell_end: Option<usize>,
    pub autofit: bool,
    pub alignment: String,
    pub indent: f32,
    pub width: Option<(f32, bool)>,
    pub row_height: Option<(f32, bool)>,
    pub row_end: Option<usize>,
}

impl TableLayout {
    pub fn has_cell_outline(&self, target: CellBorderTarget) -> bool {
        self.outline_present[target as usize]
    }

    pub fn cell_outline_line(&self, target: CellBorderTarget) -> Option<super::PageBorderLine> {
        self.outline_lines[target as usize].filter(|line| target.line_styles().contains(line))
    }

    pub fn cell_outline_width(&self, target: CellBorderTarget) -> Option<f32> {
        self.outline_widths[target as usize]
    }

    pub fn cell_color_field(
        &self,
        outline: bool,
        target: CellBorderTarget,
    ) -> Option<(usize, String)> {
        let end = self.cell_end?;
        let color = if outline {
            self.outline_colors[target as usize]
        } else {
            self.cell_fill.and_then(|fill| fill.background)
        };
        let text = color.map_or_else(String::new, |[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"));
        Some((end, text))
    }

    pub fn width_field(&self, cell: bool) -> Option<(usize, String)> {
        let (end, width) = if cell {
            (self.cell_end?, self.cell_width)
        } else {
            (self.end, self.width)
        };
        let text = match width {
            Some((width, true)) => format!("{}%", (width * 5000.).round() / 50.),
            Some((width, false)) => format!("{width} pt"),
            None => String::new(),
        };
        Some((end, text))
    }
}

pub(crate) fn table_layout_at(
    doc: &crate::model::Document,
    paragraph: usize,
) -> Result<Option<TableLayout>> {
    let Some(root) = super::word_document(doc)? else {
        return Ok(None);
    };
    let package = super::word_package(doc);
    Ok(read_for_layout(&root, package.as_deref())?
        .tables
        .iter()
        .find(|table| table.paragraphs.contains(&paragraph))
        .map(|table| {
            let location = cell_at_paragraph(table, paragraph);
            let cell = location.map(|(row, col)| &table.rows[row].cells[col]);
            TableLayout {
                end: table.paragraphs.end,
                cell_vertical: cell.map(|cell| cell.vertical.clone()),
                cell_text_direction: cell.map(|cell| cell.text_direction),
                cell_no_wrap: cell.map(|cell| cell.no_wrap),
                cell_fit_text: cell.map(|cell| cell.fit_text),
                cell_width: cell.and_then(|cell| cell.preferred_width),
                cell_margins: cell.map(|cell| cell.margins),
                cell_fill: cell.and_then(|cell| cell.fill),
                outline_present: CellBorderTarget::ALL.map(|target| {
                    location.is_some_and(|(row, col)| {
                        cell_outline_borders(table, row, col, target).any(|border| border.is_some())
                    })
                }),
                outline_lines: CellBorderTarget::ALL.map(|target| {
                    let (row, col) = location?;
                    cell_outline_value(table, row, col, target, |border| {
                        super::PageBorderLine::PARAGRAPH_STYLES
                            .iter()
                            .copied()
                            .find(|line| line.xml() == border.style)
                    })?
                }),
                outline_widths: CellBorderTarget::ALL.map(|target| {
                    let (row, col) = location?;
                    cell_outline_value(table, row, col, target, |border| border.width)
                }),
                outline_colors: CellBorderTarget::ALL.map(|target| {
                    let (row, col) = location?;
                    cell_outline_value(table, row, col, target, |border| border.color)
                }),
                cell_end: cell.map(|cell| cell.paragraphs.end),
                autofit: table.autofit,
                alignment: table.align.clone(),
                indent: table.indent,
                width: table.width,
                row_height: row_at_paragraph(table, paragraph).map(|row| {
                    let row = &table.rows[row];
                    (row.height, row.exact)
                }),
                row_end: row_at_paragraph(table, paragraph)
                    .and_then(|row| table.rows[row].cells.last())
                    .map(|cell| cell.paragraphs.end),
            }
        }))
}

#[derive(Debug, Clone, Copy)]
pub enum TableLayoutEdit {
    Autofit(bool),
    Align(&'static str),
    CellVertical(&'static str),
    CellTextDirection(CellTextDirection),
    CellFitText(bool),
    CellNoWrap(bool),
    CellWidthRatio(Option<u16>),
    CellWidthPoints(u32),
    CellMargins(u16),
    CellFill(Option<[u8; 3]>),
    CellOutline(&'static str),
    CellOutlineWidth(u8),
    CellOutlineColor([u8; 3]),
    RowHeight(Option<(u16, bool)>),
    Indent(i32),
    // DOCX stores percentage widths in fiftieths of one percent.
    WidthRatio(Option<u16>),
    WidthPoints(u32),
}

pub(crate) fn edit_layout(
    doc: &mut crate::model::Document,
    paragraph: usize,
    edit: TableLayoutEdit,
    border_target: CellBorderTarget,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let Some(mut root) = super::word_document(doc)? else {
        return Ok(false);
    };
    let package = super::word_package(doc);
    let plan = read_for_layout(&root, package.as_deref())?;
    if !matches!(&doc.content, crate::model::Content::Text(paragraphs) if paragraphs.len() == plan.paragraphs)
    {
        return Err("表の段落数が変わっています".into());
    }
    let Some((mut ordinal, metadata)) = plan.tables.iter().enumerate().find(|(_, table)| {
        table.paragraphs.contains(&paragraph)
            && match edit {
                TableLayoutEdit::Autofit(autofit) => table.autofit != autofit,
                TableLayoutEdit::Align(align) => table.align != align,
                TableLayoutEdit::CellVertical(align) => cell_at_paragraph(table, paragraph)
                    .is_some_and(|(row, col)| table.rows[row].cells[col].vertical != align),
                TableLayoutEdit::CellTextDirection(direction) => {
                    cell_at_paragraph(table, paragraph).is_some_and(|(row, col)| {
                        table.rows[row].cells[col].text_direction != direction
                    })
                }
                TableLayoutEdit::CellNoWrap(enabled) => cell_at_paragraph(table, paragraph)
                    .is_some_and(|(row, col)| table.rows[row].cells[col].no_wrap != enabled),
                TableLayoutEdit::CellFitText(enabled) => cell_at_paragraph(table, paragraph)
                    .is_some_and(|(row, col)| table.rows[row].cells[col].fit_text != enabled),
                TableLayoutEdit::CellWidthRatio(ratio) => cell_at_paragraph(table, paragraph)
                    .is_some_and(|(row, col)| {
                        table.rows[row].cells[col].preferred_width
                            != ratio.map(|width| (f32::from(width) / 5000., true))
                    }),
                TableLayoutEdit::CellWidthPoints(twips) => cell_at_paragraph(table, paragraph)
                    .is_some_and(|(row, col)| {
                        table.rows[row].cells[col].preferred_width
                            != Some((twips as f32 / 20., false))
                    }),
                TableLayoutEdit::CellMargins(twips) => cell_at_paragraph(table, paragraph)
                    .is_some_and(|(row, col)| {
                        table.rows[row].cells[col].margins != [f32::from(twips) / 20.; 4]
                    }),
                TableLayoutEdit::CellFill(color) => cell_at_paragraph(table, paragraph)
                    .is_some_and(|(row, col)| {
                        let fill = table.rows[row].cells[col].fill;
                        fill.and_then(|fill| fill.background) != color
                            || fill.is_some_and(|fill| fill.pattern.is_some())
                    }),
                TableLayoutEdit::CellOutline(_)
                | TableLayoutEdit::CellOutlineWidth(_)
                | TableLayoutEdit::CellOutlineColor(_) => {
                    cell_at_paragraph(table, paragraph).is_some()
                }
                TableLayoutEdit::RowHeight(value) => row_at_paragraph(table, paragraph)
                    .is_some_and(|row| {
                        let row = &table.rows[row];
                        (row.height, row.exact)
                            != value.map_or((0., false), |(twips, exact)| {
                                (f32::from(twips) / 20., exact)
                            })
                    }),
                TableLayoutEdit::Indent(twips) => table.indent != twips as f32 / 20.,
                TableLayoutEdit::WidthRatio(percent) => {
                    table.width != percent.map(|p| (f32::from(p) / 5000., true))
                }
                TableLayoutEdit::WidthPoints(twips) => {
                    table.width != Some((twips as f32 / 20., false))
                }
            }
    }) else {
        return Ok(false);
    };
    let before = matches!(
        edit,
        TableLayoutEdit::CellOutline(_)
            | TableLayoutEdit::CellOutlineWidth(_)
            | TableLayoutEdit::CellOutlineColor(_)
    )
    .then(|| root.bytes());
    let table = table_at(&mut root, &mut ordinal).ok_or("表が見つかりません")?;
    if matches!(
        edit,
        TableLayoutEdit::CellOutline(_)
            | TableLayoutEdit::CellOutlineWidth(_)
            | TableLayoutEdit::CellOutlineColor(_)
    ) {
        let (style, width, color) = match edit {
            TableLayoutEdit::CellOutline(style)
                if style == "nil"
                    || border_target
                        .line_styles()
                        .iter()
                        .any(|line| line.xml() == style) =>
            {
                (Some(style), None, None)
            }
            TableLayoutEdit::CellOutlineWidth(width @ 2..=96) => (None, Some(width), None),
            TableLayoutEdit::CellOutlineColor([r, g, b]) => {
                (None, None, Some(format!("{r:02X}{g:02X}{b:02X}")))
            }
            _ => return Err("セルの外枠の指定が不正です".into()),
        };
        let mut border_changed = false;
        let (first, column) =
            cell_at_paragraph(metadata, paragraph).ok_or("表のセルが見つかりません")?;
        let origin = &metadata.rows[first].cells[column];
        let end = first + origin.row_span;
        for (index, row) in table
            .elements_mut()
            .filter(|row| row.local() == "tr" && row.namespace_uri() == Some(W))
            .enumerate()
            .take(end)
            .skip(first)
        {
            if (border_target == CellBorderTarget::Top && index != first)
                || (border_target == CellBorderTarget::Bottom && index + 1 != end)
            {
                continue;
            }
            let col = metadata.rows[index]
                .cells
                .iter()
                .position(|cell| cell.column == origin.column && cell.span == origin.span)
                .ok_or("結合セルが見つかりません")?;
            let props = cell_properties_mut(row, col)?;
            if props.child_ns("tcBorders", W).is_none() {
                props.push(props.new_child("tcBorders"));
            }
            let borders = props.child_ns_mut("tcBorders", W).unwrap();
            for (physical, logical, outer) in [
                ("top", "top", index == first),
                ("left", "start", true),
                ("bottom", "bottom", index + 1 == end),
                ("right", "end", true),
                ("tl2br", "tl2br", index == first),
                ("tr2bl", "tr2bl", index == first),
            ] {
                if !outer {
                    continue;
                }
                let name = if borders.child_ns(logical, W).is_some() {
                    logical
                } else {
                    physical
                };
                let edge_index = match physical {
                    "top" => 0,
                    "right" => 1,
                    "bottom" => 2,
                    "left" => 3,
                    "tl2br" => 4,
                    _ => 5,
                };
                if !border_target.includes(edge_index) {
                    continue;
                }
                let cell = &metadata.rows[index].cells[col];
                let effective = cell
                    .borders
                    .iter()
                    .chain(&cell.diagonals)
                    .nth(edge_index)
                    .and_then(Option::as_ref)
                    .filter(|border| border.width > 0.);
                if style.is_none() {
                    let Some(effective) = effective else {
                        continue;
                    };
                    if width.is_some_and(|value| effective.width == f32::from(value) / 8.) {
                        continue;
                    }
                    let mut edge = borders
                        .child_ns(name, W)
                        .filter(|edge| !matches!(edge.attr("w:val"), Some("none" | "nil")))
                        .cloned()
                        .unwrap_or_else(|| {
                            effective_cell_border(
                                borders,
                                name,
                                effective,
                                cell.border_theme[edge_index].as_deref(),
                            )
                        });
                    if let Some(width) = width {
                        edge.set("w:sz", &width.to_string());
                    }
                    if let Some(color) = &color {
                        if edge
                            .attr("w:color")
                            .is_some_and(|old| old.eq_ignore_ascii_case(color))
                            && BORDER_THEME_ATTRIBUTES
                                .iter()
                                .all(|attribute| edge.attr(attribute).is_none())
                        {
                            continue;
                        }
                        for attribute in BORDER_THEME_ATTRIBUTES {
                            edge.remove_attribute(attribute);
                        }
                        edge.set("w:color", color);
                    }
                    borders.remove_ns(name, W);
                    borders.push(edge);
                    border_changed = true;
                    continue;
                }
                let style = style.unwrap();
                if borders
                    .child_ns(name, W)
                    .is_some_and(|edge| edge.attr("w:val").unwrap_or("single") == style)
                    && (physical == logical
                        || borders.child_ns(physical, W).is_none()
                        || borders.child_ns(logical, W).is_none())
                {
                    continue;
                }
                let previous = borders.child_ns(name, W).cloned();
                borders.remove_ns(physical, W);
                borders.remove_ns(logical, W);
                let mut edge = previous.unwrap_or_else(|| {
                    if style == "nil" && effective.is_none() {
                        borders.new_child(name)
                    } else {
                        effective.map_or_else(
                            || {
                                borders
                                    .new_child(name)
                                    .with("w:sz", "4")
                                    .with("w:color", "000000")
                            },
                            |border| {
                                effective_cell_border(
                                    borders,
                                    name,
                                    border,
                                    cell.border_theme[edge_index].as_deref(),
                                )
                            },
                        )
                    }
                });
                if style != "nil"
                    && edge.attr("w:sz").is_none()
                    && matches!(edge.attr("w:val"), Some("nil" | "none"))
                {
                    edge.set("w:sz", "4");
                }
                edge.set("w:val", style);
                borders.push(edge);
                border_changed = true;
            }
            super::docx::order_properties(
                borders,
                &[
                    "top", "left", "start", "bottom", "right", "end", "insideH", "insideV",
                    "tl2br", "tr2bl",
                ],
            );
            super::docx::order_cell_properties(props);
        }
        if !border_changed {
            return Ok(false);
        }
    } else if matches!(
        edit,
        TableLayoutEdit::CellVertical(_)
            | TableLayoutEdit::CellTextDirection(_)
            | TableLayoutEdit::CellFitText(_)
            | TableLayoutEdit::CellNoWrap(_)
            | TableLayoutEdit::CellWidthRatio(_)
            | TableLayoutEdit::CellWidthPoints(_)
            | TableLayoutEdit::CellMargins(_)
            | TableLayoutEdit::CellFill(_)
    ) {
        let (row, col) =
            cell_at_paragraph(metadata, paragraph).ok_or("表のセルが見つかりません")?;
        let row = table
            .elements_mut()
            .filter(|row| row.local() == "tr" && row.namespace_uri() == Some(W))
            .nth(row)
            .ok_or("表の行が見つかりません")?;
        let props = cell_properties_mut(row, col)?;
        match edit {
            TableLayoutEdit::CellVertical(align @ ("top" | "center" | "bottom")) => {
                super::docx::set_value_property(props, "vAlign", align);
            }
            TableLayoutEdit::CellVertical(_) => return Err("セルの上下位置が不正です".into()),
            TableLayoutEdit::CellTextDirection(direction) => {
                set_cell_direction(props, direction)?;
            }
            TableLayoutEdit::CellFitText(enabled) => set_cell_fit_text(props, enabled),
            TableLayoutEdit::CellNoWrap(enabled) => {
                super::docx::set_value_property(props, "noWrap", if enabled { "1" } else { "0" });
            }
            TableLayoutEdit::CellWidthRatio(_) | TableLayoutEdit::CellWidthPoints(_) => {
                let (kind, width) = match edit {
                    TableLayoutEdit::CellWidthRatio(None) => ("auto", 0),
                    TableLayoutEdit::CellWidthRatio(Some(ratio @ 50..=5000)) => {
                        ("pct", u32::from(ratio))
                    }
                    TableLayoutEdit::CellWidthPoints(twips @ 20..=2_000_000) => ("dxa", twips),
                    _ => return Err("セルの優先幅が不正です".into()),
                };
                props.remove_ns("tcW", W);
                props.push(
                    props
                        .new_child("tcW")
                        .with("w:type", kind)
                        .with("w:w", &width.to_string()),
                );
            }
            TableLayoutEdit::CellMargins(twips) => {
                if props.child_ns("tcMar", W).is_none() {
                    props.push(props.new_child("tcMar"));
                }
                let margins = props.child_ns_mut("tcMar", W).unwrap();
                let left = if margins.child_ns("start", W).is_some() {
                    "start"
                } else {
                    "left"
                };
                let right = if margins.child_ns("end", W).is_some() {
                    "end"
                } else {
                    "right"
                };
                for name in ["top", "left", "start", "bottom", "right", "end"] {
                    margins.remove_ns(name, W);
                }
                let width = twips.to_string();
                for name in ["top", left, "bottom", right] {
                    margins.push(
                        margins
                            .new_child(name)
                            .with("w:type", "dxa")
                            .with("w:w", &width),
                    );
                }
            }
            TableLayoutEdit::CellFill(color) => {
                let mut shading = props
                    .new_child("shd")
                    .with("w:val", if color.is_some() { "clear" } else { "nil" });
                if let Some([r, g, b]) = color {
                    shading.set("w:fill", &format!("{r:02X}{g:02X}{b:02X}"));
                }
                props.remove_ns("shd", W);
                props.push(shading);
            }
            _ => unreachable!(),
        }
        super::docx::order_cell_properties(props);
    } else if let TableLayoutEdit::RowHeight(value) = edit {
        let (twips, rule) = match value {
            None => (0, "auto"),
            Some((twips @ 1..=31680, true)) => (twips, "exact"),
            Some((twips @ 1..=31680, false)) => (twips, "atLeast"),
            Some(_) => return Err("行の高さが不正です".into()),
        };
        let ordinal = row_at_paragraph(metadata, paragraph).ok_or("表の行が見つかりません")?;
        let row = table
            .elements_mut()
            .filter(|row| row.local() == "tr" && row.namespace_uri() == Some(W))
            .nth(ordinal)
            .ok_or("表の行が見つかりません")?;
        if row.child_ns("trPr", W).is_none() {
            let position = row.children.iter().position(|node| matches!(node, super::Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "tc"))
                .unwrap_or(row.children.len());
            row.children
                .insert(position, super::Node::Element(row.new_child("trPr")));
        }
        let props = row.child_ns_mut("trPr", W).unwrap();
        props.remove_ns("trHeight", W);
        props.push(
            props
                .new_child("trHeight")
                .with("w:val", &twips.to_string())
                .with("w:hRule", rule),
        );
        super::docx::order_row_properties(props);
    } else {
        edit_table_properties(table, edit)?;
    }
    let xml = root.bytes();
    if before.as_ref() == Some(&xml) {
        return Ok(false);
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(xml).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(true)
}
fn effective_cell_border(
    borders: &Element,
    name: &str,
    effective: &Border,
    theme: Option<&[Option<String>; 3]>,
) -> Element {
    let [r, g, b] = effective.color;
    let mut edge = borders
        .new_child(name)
        .with("w:val", &effective.style)
        .with("w:sz", &(effective.width * 8.).round().to_string())
        .with("w:color", &format!("{r:02X}{g:02X}{b:02X}"));
    if let Some(theme) = theme {
        for (attribute, value) in BORDER_THEME_ATTRIBUTES.into_iter().zip(theme) {
            if let Some(value) = value {
                edge.set(attribute, value);
            }
        }
    }
    edge
}

fn cell_properties_mut(row: &mut Element, column: usize) -> Result<&mut Element> {
    if has_horizontal_merges(row) {
        normalize_horizontal_row(row)?;
    }
    let cell = row
        .elements_mut()
        .filter(|cell| cell.local() == "tc" && cell.namespace_uri() == Some(W))
        .nth(column)
        .ok_or("表のセルが見つかりません")?;
    if cell.child_ns("tcPr", W).is_none() {
        cell.children
            .insert(0, super::Node::Element(cell.new_child("tcPr")));
    }
    Ok(cell.child_ns_mut("tcPr", W).unwrap())
}

fn edit_table_properties(table: &mut Element, edit: TableLayoutEdit) -> Result<()> {
    let (property, attribute, value, width) = match edit {
        TableLayoutEdit::Autofit(autofit) => (
            "tblLayout",
            "w:type",
            if autofit { "autofit" } else { "fixed" },
            None,
        ),
        TableLayoutEdit::Align(align @ ("left" | "center" | "right")) => {
            ("jc", "w:val", align, None)
        }
        TableLayoutEdit::CellVertical(_)
        | TableLayoutEdit::CellTextDirection(_)
        | TableLayoutEdit::CellFitText(_)
        | TableLayoutEdit::CellNoWrap(_)
        | TableLayoutEdit::CellWidthRatio(_)
        | TableLayoutEdit::CellWidthPoints(_)
        | TableLayoutEdit::CellMargins(_)
        | TableLayoutEdit::CellFill(_)
        | TableLayoutEdit::CellOutline(_)
        | TableLayoutEdit::CellOutlineWidth(_)
        | TableLayoutEdit::CellOutlineColor(_)
        | TableLayoutEdit::RowHeight(_) => unreachable!(),
        TableLayoutEdit::Align(_) => return Err("表の配置が不正です".into()),
        TableLayoutEdit::Indent(twips) => ("tblInd", "w:type", "dxa", Some(twips.to_string())),
        TableLayoutEdit::WidthRatio(None) => ("tblW", "w:type", "auto", Some("0".into())),
        TableLayoutEdit::WidthRatio(Some(units @ 50..=5000)) => {
            ("tblW", "w:type", "pct", Some(units.to_string()))
        }
        TableLayoutEdit::WidthRatio(Some(_)) => {
            return Err("表の幅は1〜100%で指定してください".into());
        }
        TableLayoutEdit::WidthPoints(twips @ 20..=2_000_000) => {
            ("tblW", "w:type", "dxa", Some(twips.to_string()))
        }
        TableLayoutEdit::WidthPoints(_) => return Err("表の幅が不正です".into()),
    };
    if let Some(width) = &width
        && let Some(exception) = table
            .elements_mut()
            .find(|row| row.local() == "tr" && row.namespace_uri() == Some(W))
            .and_then(|row| row.child_ns_mut("tblPrEx", W))
            .and_then(|properties| properties.child_ns_mut(property, W))
    {
        exception.set(attribute, value);
        exception.set("w:w", width);
    } else {
        if table.child_ns("tblPr", W).is_none() {
            table
                .children
                .insert(0, super::Node::Element(table.new_child("tblPr")));
        }
        let properties = table.child_ns_mut("tblPr", W).unwrap();
        let mut replacement = properties.new_child(property).with(attribute, value);
        if let Some(width) = &width {
            replacement.set("w:w", width);
        }
        properties.remove_ns(property, W);
        properties.push(replacement);
        super::docx::order_table_properties(properties);
    }
    if matches!(edit, TableLayoutEdit::Autofit(true))
        && let Some(exceptions) = table
            .elements_mut()
            .find(|row| row.local() == "tr" && row.namespace_uri() == Some(W))
            .and_then(|row| row.child_ns_mut("tblPrEx", W))
        && exceptions
            .child_ns("tblLayout", W)
            .is_some_and(|layout| layout.attr("w:type") == Some("fixed"))
    {
        exceptions.remove_ns("tblLayout", W);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn cant_split_at(
    doc: &crate::model::Document,
    paragraph: usize,
) -> Result<Option<(usize, bool)>> {
    row_flag_at(doc, paragraph, true)
}
fn row_flag_at(
    doc: &crate::model::Document,
    paragraph: usize,
    split: bool,
) -> Result<Option<(usize, bool)>> {
    Ok(row_flags(doc, paragraph..paragraph + 1, split, None)?
        .and_then(|rows| rows.into_iter().next()))
}

pub(crate) fn header_rows_in(
    doc: &crate::model::Document,
    selection: Range<usize>,
    header_edit: Option<bool>,
) -> Result<Option<Vec<(usize, bool)>>> {
    row_flags(doc, selection, false, header_edit)
}

pub(crate) fn cant_split_rows_in(
    doc: &crate::model::Document,
    selection: Range<usize>,
) -> Result<Option<Vec<(usize, bool)>>> {
    row_flags(doc, selection, true, None)
}

pub(crate) fn page_break_targets(
    doc: &crate::model::Document,
    paragraph: usize,
    enabling: bool,
) -> Result<Vec<usize>> {
    Ok(table_page_break_targets(doc, paragraph, enabling)?.unwrap_or_else(|| vec![paragraph]))
}

pub(crate) fn table_page_break_targets(
    doc: &crate::model::Document,
    paragraph: usize,
    enabling: bool,
) -> Result<Option<Vec<usize>>> {
    let crate::model::Content::Text(paragraphs) = &doc.content else {
        return Ok(None);
    };
    let Some(root) = super::word_document(doc)? else {
        return Ok(None);
    };
    let package = super::word_package(doc);
    let plan = read_for_layout(&root, package.as_deref())?;
    if plan.paragraphs != paragraphs.len() {
        return Err("表の段落数が変わっています".into());
    }
    let Some(table) = plan
        .tables
        .iter()
        .find(|table| table.paragraphs.contains(&paragraph))
    else {
        return Ok(None);
    };
    let Some(index) = row_at_paragraph(table, paragraph) else {
        return Ok(None);
    };
    let row = &table.rows[index];
    let mut active: Vec<_> = row
        .cells
        .iter()
        .filter(|cell| !cell.continuation)
        .map(|cell| cell.paragraphs.start)
        .filter(|&anchor| paragraphs[anchor].page_break_before)
        .collect();
    if !enabling {
        // An imported break inside a cell can still be cleared at its source.
        if paragraphs[paragraph].page_break_before && !active.contains(&paragraph) {
            active.push(paragraph);
        }
        return Ok(Some(active));
    }
    if !active.is_empty() {
        return Ok(Some(active));
    }
    let headers = table
        .rows
        .iter()
        .take_while(|row| {
            paragraphs[row.cells[0].paragraphs.start]
                .format
                .table_header
                .unwrap_or(row.header)
        })
        .count();
    if row.cells.iter().any(|cell| cell.continuation)
        || (index > 0 && index < headers && headers < table.rows.len())
    {
        return Err("縦結合や繰り返し見出しの途中には改ページを設定できません".into());
    }
    Ok(Some(vec![row.cells[0].paragraphs.start]))
}

fn row_flags(
    doc: &crate::model::Document,
    selection: Range<usize>,
    split: bool,
    header_edit: Option<bool>,
) -> Result<Option<Vec<(usize, bool)>>> {
    use crate::model::Content;
    let Content::Text(paragraphs) = &doc.content else {
        return Ok(None);
    };
    let Some(root) = super::word_document(doc)? else {
        return Ok(None);
    };
    let package = super::word_package(doc);
    let plan = read_for_layout(&root, package.as_deref())?;
    if plan.paragraphs != paragraphs.len() {
        return Err("表の段落数が変わっています".into());
    }
    let Some(table) = plan.tables.iter().find(|table| {
        !selection.is_empty()
            && table.paragraphs.start <= selection.start
            && selection.end <= table.paragraphs.end
    }) else {
        return Ok(None);
    };
    let Some(first) = row_at_paragraph(table, selection.start) else {
        return Ok(None);
    };
    let Some(last) = row_at_paragraph(table, selection.end - 1) else {
        return Ok(None);
    };
    let flag = |row: &Row| {
        let anchor = row.cells[0].paragraphs.start;
        let format = &paragraphs[anchor].format;
        (
            anchor,
            if split {
                format.table_cant_split.unwrap_or(row.cant_split)
            } else {
                format.table_header.unwrap_or(row.header)
            },
        )
    };
    let mut end = last + 1;
    if let Some(enable) = header_edit {
        let prefix = table.rows.iter().take_while(|row| flag(row).1).count();
        if enable && first > prefix {
            return Err("見出しにするには表の先頭から連続する行を選んでください".into());
        }
        // Clearing a middle header must also clear its dependent suffix.
        // Otherwise re-enabling it unexpectedly restores the later rows.
        if !enable && first < prefix {
            end = end.max(prefix);
        }
        let headers = table.rows.iter().enumerate().take_while(|(i, row)| {
            if (first..end).contains(i) { enable } else { flag(row).1 }
        }).count();
        if headers != prefix && headers < table.rows.len() {
            for (i, row) in table.rows[..headers].iter().enumerate() {
                if row.cells.iter().any(|cell| i + cell.row_span > headers) {
                    return Err("縦結合を分割できません。結合された行全体を含めて見出しを指定してください".into());
                }
                if i > 0 && row.cells.iter().any(|cell| {
                    paragraphs[cell.paragraphs.clone()].iter().any(|p| p.page_break_before)
                }) {
                    return Err("見出しの途中に改ページがあります。改ページを解除してください".into());
                }
            }
        }
    }
    Ok(Some(table.rows[first..end].iter().map(flag).collect()))
}
pub(crate) fn patch_row_flags(
    root: &mut Element,
    paragraphs: &[crate::model::Paragraph],
) -> Result<()> {
    if !paragraphs
        .iter()
        .any(|p| p.format.table_header.is_some() || p.format.table_cant_split.is_some())
    {
        return Ok(());
    }
    let plan = read(root)?;
    if plan.paragraphs != paragraphs.len() {
        return Err("表の段落数が変わっています".into());
    }
    fn walk(e: &mut Element, index: &mut usize, paragraphs: &[crate::model::Paragraph]) {
        if e.namespace_uri() == Some(W) {
            if e.local() == "p" {
                *index += 1;
                return;
            }
            if e.local() == "tr"
                && let Some(p) = paragraphs.get(*index)
            {
                let flags = [
                    ("tblHeader", p.format.table_header),
                    ("cantSplit", p.format.table_cant_split),
                ];
                if flags.iter().all(|(_, v)| v.is_none()) {
                    return walk_children(e, index, paragraphs);
                }
                if e.child_ns("trPr", W).is_none() {
                    e.children
                        .insert(0, super::Node::Element(e.new_child("trPr")));
                }
                let properties = e.child_ns_mut("trPr", W).unwrap();
                for (name, value) in flags {
                    if let Some(value) = value {
                        super::docx::set_value_property(
                            properties,
                            name,
                            if value { "1" } else { "0" },
                        );
                    }
                }
                super::docx::order_row_properties(properties);
            }
        }
        walk_children(e, index, paragraphs);
    }
    fn walk_children(e: &mut Element, index: &mut usize, paragraphs: &[crate::model::Paragraph]) {
        for child in e.elements_mut() {
            walk(child, index, paragraphs);
        }
    }
    walk(root, &mut 0, paragraphs);
    Ok(())
}
pub(crate) struct Tables {
    pub paragraphs: usize,
    pub tables: Vec<Table>,
}
#[derive(Clone)]
pub(crate) struct Table {
    pub paragraphs: Range<usize>,
    pub grid: Vec<f32>,
    pub width: Option<(f32, bool)>,
    pub indent: f32,
    pub align: String,
    pub rows: Vec<Row>,
    pub autofit: bool,
    width_hints: std::collections::BTreeMap<(usize, usize), [f32; 2]>,
}
impl Table {
    pub(crate) fn clipboard_widths(&self, doc: &crate::model::Document) -> Option<Vec<f32>> {
        if self.grid.iter().all(|&width| width > 0.) {
            return Some(self.grid.clone());
        }
        let available = super::docx::table_inline_extent(doc, self.paragraphs.start).ok()?;
        self.column_widths(available).ok().map(|(_, widths)| widths)
    }

    pub(crate) fn column_widths(&self, available: f32) -> Result<(f32, Vec<f32>)> {
        let mut grid = self.grid.clone();
        let mut preferred = self
            .width
            .map(|(width, pct)| if pct { width * available } else { width });
        if preferred.is_none() && self.width_hints.values().any(|hint| hint[1] > 0.) {
            preferred = Some(available);
        }
        if grid.contains(&0.) {
            let missing: Vec<_> = grid.iter().map(|&width| width == 0.).collect();
            // Apply narrow hints first so merged cells can fill remaining widths.
            for (&(span, start), &[points, ratio]) in &self.width_hints {
                let widths = &mut grid[start..start + span];
                let inferred = &missing[start..start + span];
                let unknown = widths.iter().filter(|&&width| width == 0.).count();
                let count = if unknown > 0 {
                    unknown
                } else {
                    inferred.iter().filter(|&&value| value).count()
                };
                let target = points.max(ratio * preferred.unwrap_or(0.));
                let deficit = target - widths.iter().sum::<f32>();
                if count > 0 && deficit > 0. {
                    let share = deficit / count as f32;
                    for (width, &inferred) in widths.iter_mut().zip(inferred) {
                        if (unknown > 0 && *width == 0.) || (unknown == 0 && inferred) {
                            *width += share;
                        }
                    }
                }
            }
            let unknown = grid.iter().filter(|&&width| width == 0.).count();
            let known = grid.len() - unknown;
            if unknown > 0 && known > 0 {
                let sum = grid.iter().sum::<f32>();
                let remaining = preferred
                    .filter(|width| *width > sum)
                    .map_or(sum / known as f32, |width| (width - sum) / unknown as f32);
                for column in grid.iter_mut().filter(|width| **width == 0.) {
                    *column = remaining;
                }
            }
        }
        let sum = grid.iter().sum::<f32>();
        let width = preferred.unwrap_or(if sum > 0. { sum } else { available });
        if !width.is_finite() || !(1.0..=100000.).contains(&width) {
            return Err("表の幅が不正です".into());
        }
        if sum > 0. {
            for column in &mut grid {
                *column = *column / sum * width;
            }
        } else {
            let equal = width / grid.len() as f32;
            grid.fill(equal);
        }
        Ok((width, grid))
    }
}
#[derive(Clone)]
pub(crate) struct Row {
    pub cells: Vec<Cell>,
    pub grid_after: usize,
    pub omitted_widths: [Option<(f32, bool)>; 2],
    pub spacing: f32,
    pub outer_borders: [Option<Border>; 4],
    pub spacing_fill: Option<Shading>,
    pub height: f32,
    pub exact: bool,
    pub cant_split: bool,
    pub header: bool,
}

impl Row {
    pub(crate) fn current_header(&self, parts: &[crate::model::Paragraph]) -> bool {
        self.cells.first().and_then(|cell| parts.get(cell.paragraphs.start))
            .and_then(|p| p.format.table_header).unwrap_or(self.header)
    }

    pub(crate) fn current_cant_split(&self, parts: &[crate::model::Paragraph]) -> bool {
        self.cells.first().and_then(|cell| parts.get(cell.paragraphs.start))
            .and_then(|p| p.format.table_cant_split).unwrap_or(self.cant_split)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellTextDirection {
    Horizontal,
    Vertical,
    Clockwise,
    Counterclockwise,
    Other,
}

impl CellTextDirection {
    fn read(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            None | Some("lrTb" | "tb") => Self::Horizontal,
            Some("tbRl" | "rl") => Self::Vertical,
            Some("tbLrV" | "tbRlV" | "lrV" | "rlV") => Self::Clockwise,
            Some("btLr" | "lr") => Self::Counterclockwise,
            Some(_) => Self::Other,
        }
    }

    fn xml(self) -> Option<&'static str> {
        match self {
            Self::Horizontal => Some("lrTb"),
            Self::Vertical => Some("tbRl"),
            Self::Clockwise => Some("tbLrV"),
            Self::Counterclockwise => Some("btLr"),
            Self::Other => None,
        }
    }

    pub(crate) fn rotation(self) -> Option<f32> {
        match self {
            Self::Vertical | Self::Clockwise => Some(90.),
            Self::Counterclockwise => Some(270.),
            Self::Horizontal | Self::Other => None,
        }
    }
}

fn set_cell_direction(props: &mut Element, direction: CellTextDirection) -> Result<()> {
    let value = direction.xml().ok_or("セルの文字方向が未対応です")?;
    set_ordered_cell_property(props, "textDirection", value);
    Ok(())
}

pub(super) fn set_cell_fit_text(props: &mut Element, enabled: bool) {
    set_ordered_cell_property(props, "tcFitText", if enabled { "1" } else { "0" });
}

fn set_ordered_cell_property(props: &mut Element, name: &str, value: &str) {
    if let Some(current) = props.child_ns_mut(name, W) {
        current.set("w:val", value);
    } else {
        let index = props.children.iter().position(|node| {
            matches!(node, super::Node::Element(element)
                if element.namespace_uri() == Some(W)
                    && (matches!(element.local(), "vAlign" | "hideMark" | "headers" | "cellIns" | "cellDel" | "cellMerge" | "tcPrChange")
                        || (name == "textDirection" && element.local() == "tcFitText")))
        }).unwrap_or(props.children.len());
        let property = props.new_child(name).with("w:val", value);
        props.children.insert(index, super::Node::Element(property));
    }
}

#[derive(Clone)]
pub(crate) struct Cell {
    pub paragraphs: Range<usize>,
    pub column: usize,
    pub span: usize,
    pub margins: [f32; 4],
    pub side_spacing: f32,
    pub no_wrap: bool,
    pub fit_text: bool,
    pub text_direction: CellTextDirection,
    pub preferred_width: Option<(f32, bool)>,
    pub fill: Option<Shading>,
    pub borders: [Option<Border>; 4],
    pub diagonals: [Option<Border>; 2],
    direct_borders: [bool; 4],
    border_theme: [Option<Box<[Option<String>; 3]>>; 6],
    pub vertical: String,
    pub row_span: usize,
    pub continuation: bool,
}
pub(crate) use crate::model::WordBorder as Border;
#[derive(Clone, Copy)]
pub(crate) struct Shading {
    pub background: Option<[u8; 3]>,
    pub pattern: Option<([u8; 8], [u8; 3])>,
}
fn number(e: &Element, attr: &str) -> Option<f32> {
    e.attr(attr)?.parse::<f32>().ok().filter(|v| v.is_finite())
}
fn measure(e: &Element, attr: &str) -> Option<f32> {
    super::docx::page_measure_points(e.attr(attr)?)
}
fn preferred_width(element: &Element) -> Option<(f32, bool)> {
    let (width, pct) = match element.attr("w:type")? {
        "dxa" => (measure(element, "w:w")?, false),
        "pct" => {
            let value = element.attr("w:w")?;
            let ratio = if let Some(percent) = value.strip_suffix('%') {
                percent.parse::<f32>().ok()? / 100.
            } else {
                value.parse::<f32>().ok()? / 5000.
            };
            (ratio, true)
        }
        _ => return None,
    };
    (width.is_finite() && width > 0.).then_some((width, pct))
}
fn color(value: &str) -> Option<[u8; 3]> {
    if value.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(value, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}
pub(super) fn shading_fill(shading: &Element, theme: &super::docx_theme::Theme) -> Option<Shading> {
    let kind = shading.attr("w:val").unwrap_or("clear");
    if kind == "nil" {
        return None;
    }
    let foreground = theme
        .color(shading)
        .or_else(|| shading.attr("w:color").and_then(color));
    let background = if kind == "solid" {
        foreground
    } else {
        theme
            .fill(shading)
            .or_else(|| shading.attr("w:fill").and_then(color))
    };
    let pattern = shading_mask(kind).map(|tile| (tile, foreground.unwrap_or([0; 3])));
    (background.is_some() || pattern.is_some()).then_some(Shading {
        background,
        pattern,
    })
}

pub(crate) fn shading_mask(kind: &str) -> Option<[u8; 8]> {
    if let Some(percent) = kind.strip_prefix("pct").and_then(|v| v.parse::<u8>().ok()) {
        let count = match percent {
            12 | 37 | 62 | 87 => usize::from(percent / 25) * 16 + 8,
            5..=95 if percent % 5 == 0 => (usize::from(percent) * 64 + 50) / 100,
            _ => return None,
        };
        // Ordered thresholds keep sparse dots distributed across the tile.
        const DITHER: [[usize; 8]; 8] = [
            [0, 32, 8, 40, 2, 34, 10, 42],
            [48, 16, 56, 24, 50, 18, 58, 26],
            [12, 44, 4, 36, 14, 46, 6, 38],
            [60, 28, 52, 20, 62, 30, 54, 22],
            [3, 35, 11, 43, 1, 33, 9, 41],
            [51, 19, 59, 27, 49, 17, 57, 25],
            [15, 47, 7, 39, 13, 45, 5, 37],
            [63, 31, 55, 23, 61, 29, 53, 21],
        ];
        return Some(DITHER.map(|row| {
            row.into_iter().enumerate().fold(0, |mask, (x, threshold)| {
                mask | (u8::from(threshold < count) << x)
            })
        }));
    }
    let (kind, thickness) = kind
        .strip_prefix("thin")
        .map_or((kind, 2), |kind| (kind, 1));
    let tile = |includes: fn(usize, usize, usize) -> bool| {
        std::array::from_fn(|y| {
            (0..8).fold(0, |mask, x| {
                mask | (u8::from(includes(x, y, thickness)) << x)
            })
        })
    };
    Some(match kind {
        "horzStripe" | "HorzStripe" => tile(|_, y, n| y % 4 < n),
        "vertStripe" | "VertStripe" => tile(|x, _, n| x % 4 < n),
        "diagStripe" | "DiagStripe" => tile(|x, y, n| (x + 8 - y) % 4 < n),
        "reverseDiagStripe" | "ReverseDiagStripe" => tile(|x, y, n| (x + y) % 4 < n),
        "horzCross" | "HorzCross" => tile(|x, y, n| x % 4 < n || y % 4 < n),
        "diagCross" | "DiagCross" => tile(|x, y, n| (x + y) % 4 < n || (x + 8 - y) % 4 < n),
        _ => return None,
    })
}
const BORDER_THEME_ATTRIBUTES: [&str; 3] = ["w:themeColor", "w:themeTint", "w:themeShade"];

fn border_element<'a>(parent: Option<&'a Element>, name: &str) -> Option<&'a Element> {
    let parent = parent?;
    let logical = match name {
        "left" => "start",
        "right" => "end",
        other => other,
    };
    parent
        .child_ns(logical, W)
        .or_else(|| parent.child_ns(name, W))
}

fn border(e: Option<&Element>, name: &str, theme: &super::docx_theme::Theme) -> Option<Border> {
    Some(resolve_border(border_element(e, name)?, theme))
}

fn resolve_border(e: &Element, theme: &super::docx_theme::Theme) -> Border {
    let mut border = read_border(e);
    if let Some(color) = theme.color(e) {
        border.color = color;
    }
    border
}
pub(super) fn read_border(e: &Element) -> Border {
    let style = e.attr("w:val").unwrap_or("single");
    Border {
        width: if matches!(style, "nil" | "none") {
            0.
        } else {
            number(e, "w:sz").unwrap_or(4.).clamp(0., 768.) / 8.
        },
        color: e.attr("w:color").and_then(color).unwrap_or([0; 3]),
        style: style.into(),
    }
}
fn margins(e: Option<&Element>, mut values: [f32; 4]) -> [f32; 4] {
    if let Some(e) = e {
        for (i, name) in ["top", "right", "bottom", "left"].into_iter().enumerate() {
            let logical = match name {
                "left" => "start",
                "right" => "end",
                other => other,
            };
            if let Some(edge) = e.child_ns(logical, W).or_else(|| e.child_ns(name, W))
                && matches!(edge.attr("w:type"), None | Some("dxa"))
                && let Some(n) = measure(edge, "w:w")
            {
                values[i] = n.max(0.);
            }
        }
    }
    values
}
pub(super) fn horizontal_merge(cell: &Element) -> Option<&str> {
    cell.child_ns("tcPr", W)?
        .child_ns("hMerge", W)
        .map(|merge| merge.attr("w:val").unwrap_or("continue"))
}

fn has_horizontal_merges(row: &Element) -> bool {
    row.elements().any(|cell| {
        cell.namespace_uri() == Some(W) && cell.local() == "tc" && horizontal_merge(cell).is_some()
    })
}

fn normalize_horizontal_table(table: &mut Element) -> Result<()> {
    for row in table
        .elements_mut()
        .filter(|e| e.namespace_uri() == Some(W) && e.local() == "tr")
    {
        if has_horizontal_merges(row) {
            normalize_horizontal_row(row)?;
        }
    }
    Ok(())
}

fn normalize_horizontal_row(row: &mut Element) -> Result<()> {
    use super::Node;
    let span = |cell: &Element| -> Result<usize> {
        let value = cell
            .child_ns("tcPr", W)
            .and_then(|p| p.child_ns("gridSpan", W))
            .and_then(|s| s.attr("w:val"))
            .unwrap_or("1");
        value
            .parse()
            .ok()
            .filter(|n| (1..=1024).contains(n))
            .ok_or_else(|| "横結合セルの列幅が不正です".into())
    };
    let vertical = |cell: &Element| {
        cell.child_ns("tcPr", W)
            .and_then(|p| p.child_ns("vMerge", W))
            .map(|m| m.attr("w:val").unwrap_or("continue").to_owned())
    };
    let mut origin: Option<usize> = None;
    for node in std::mem::take(&mut row.children) {
        let Node::Element(mut cell) = node else {
            row.children.push(node);
            continue;
        };
        if cell.namespace_uri() != Some(W) || cell.local() != "tc" {
            row.push(cell);
            continue;
        }
        match horizontal_merge(&cell) {
            None => {
                origin = None;
                row.push(cell);
            }
            Some("restart") => {
                cell.child_ns_mut("tcPr", W).unwrap().remove_ns("hMerge", W);
                origin = Some(row.children.len());
                row.push(cell);
            }
            Some("continue") => {
                let index = origin.ok_or("横結合の開始セルが見つかりません")?;
                let Node::Element(start) = &mut row.children[index] else {
                    unreachable!()
                };
                if vertical(&cell).is_some_and(|value| vertical(start).as_ref() != Some(&value)) {
                    return Err("横結合セルの縦結合指定が一致しません".into());
                }
                let width = span(start)? + span(&cell)?;
                if width > 1024 {
                    return Err("横結合セルの列数が多すぎます".into());
                }
                let p = start.child_ns_mut("tcPr", W).unwrap();
                p.remove_ns("tcW", W);
                p.remove_ns("gridSpan", W);
                p.push(p.new_child("gridSpan").with("w:val", &width.to_string()));
                super::docx::order_cell_properties(p);
                for mut child in cell.children {
                    if let Node::Element(element) = &mut child {
                        if element.namespace_uri() == Some(W) && element.local() == "tcPr" {
                            continue;
                        }
                        for (key, value) in &cell.attrs {
                            if (key == "xmlns" || key.starts_with("xmlns:"))
                                && !element.attrs.iter().any(|(own, _)| own == key)
                            {
                                element.set(key, value);
                            }
                        }
                    }
                    start.children.push(child);
                }
            }
            Some(_) => return Err("横結合の値が不正です".into()),
        }
    }
    Ok(())
}

// Style precedence order paired with each named flag and its position in w:val.
const CONDITIONAL_REGIONS: [(&str, &str, usize); 12] = [
    ("band1Horz", "w:oddHBand", 6),
    ("band2Horz", "w:evenHBand", 7),
    ("band1Vert", "w:oddVBand", 4),
    ("band2Vert", "w:evenVBand", 5),
    ("firstCol", "w:firstColumn", 2),
    ("lastCol", "w:lastColumn", 3),
    ("firstRow", "w:firstRow", 0),
    ("lastRow", "w:lastRow", 1),
    ("nwCell", "w:firstRowFirstColumn", 9),
    ("neCell", "w:firstRowLastColumn", 8),
    ("swCell", "w:lastRowFirstColumn", 11),
    ("seCell", "w:lastRowLastColumn", 10),
];

pub(super) fn conditional_flags(properties: Option<&Element>) -> [Option<bool>; 12] {
    let Some(format) = properties.and_then(|p| p.child_ns("cnfStyle", W)) else {
        return [None; 12];
    };
    let named = CONDITIONAL_REGIONS.map(|(_, name, _)| format.attr(name));
    if named.iter().any(Option::is_some) {
        return named.map(|flag| match flag {
            Some("true" | "1" | "on") => Some(true),
            Some("false" | "0" | "off") => Some(false),
            _ => None,
        });
    }
    let Some(mask) = format
        .attr("w:val")
        .filter(|value| value.len() == 12 && value.bytes().all(|bit| matches!(bit, b'0' | b'1')))
    else {
        return [None; 12];
    };
    CONDITIONAL_REGIONS.map(|(_, _, index)| Some(mask.as_bytes()[index] == b'1'))
}

pub(super) fn conditional_layers<'a>(chain: &[&'a Element]) -> [Vec<&'a Element>; 12] {
    CONDITIONAL_REGIONS.map(|(region, _, _)| {
        chain
            .iter()
            .flat_map(|style| style.elements())
            .filter(|p| {
                p.namespace_uri() == Some(W)
                    && p.local() == "tblStylePr"
                    && p.attr("w:type") == Some(region)
            })
            .collect()
    })
}

pub(super) struct TableRegions {
    first: [bool; 2],
    last: [bool; 2],
    bands: [bool; 2],
    sizes: [usize; 2],
}

impl TableRegions {
    pub(super) fn new<'a>(property: impl Fn(&str) -> Option<&'a Element>) -> Self {
        let look = property("tblLook");
        let mask = look
            .and_then(|e| e.attr("w:val"))
            .and_then(|value| u16::from_str_radix(value, 16).ok())
            .unwrap_or(0);
        let enabled = |name, bit| {
            look.and_then(|e| e.attr(name))
                .map_or(mask & bit != 0, |value| {
                    matches!(value, "1" | "true" | "on")
                })
        };
        let band_size = |name| {
            property(name)
                .and_then(|e| e.attr("w:val"))
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|&size| size > 0)
                .unwrap_or(1)
        };
        Self {
            first: [enabled("w:firstRow", 0x20), enabled("w:firstColumn", 0x80)],
            last: [enabled("w:lastRow", 0x40), enabled("w:lastColumn", 0x100)],
            bands: [!enabled("w:noHBand", 0x200), !enabled("w:noVBand", 0x400)],
            sizes: [
                band_size("tblStyleRowBandSize"),
                band_size("tblStyleColBandSize"),
            ],
        }
    }

    pub(super) fn resolve(
        &self,
        [row, column]: [usize; 2],
        last: [bool; 2],
        row_flags: [Option<bool>; 12],
        cell_flags: [Option<bool>; 12],
        paragraph_flags: [Option<bool>; 12],
    ) -> [bool; 12] {
        let first_r = self.first[0] && row == 0;
        let first_c = self.first[1] && column == 0;
        let last_r = self.last[0] && last[0];
        let last_c = self.last[1] && last[1];
        let row_band = row.saturating_sub(usize::from(self.first[0])) / self.sizes[0] % 2;
        let col_band = column.saturating_sub(usize::from(self.first[1])) / self.sizes[1] % 2;
        let band_r = self.bands[0] && !first_r && !last_r;
        let band_c = self.bands[1] && !first_c && !last_c;
        let mut regions = [
            band_r && row_band == 0,
            band_r && row_band == 1,
            band_c && col_band == 0,
            band_c && col_band == 1,
            first_c,
            last_c,
            first_r,
            last_r,
            false,
            false,
            false,
            false,
        ];
        for i in 0..8 {
            let row_flag = if matches!(i, 0 | 1 | 6 | 7) {
                row_flags[i]
            } else {
                None
            };
            regions[i] = paragraph_flags[i]
                .or(cell_flags[i])
                .or(row_flag)
                .unwrap_or(regions[i]);
        }
        for (i, r, c) in [(8, 6, 4), (9, 6, 5), (10, 7, 4), (11, 7, 5)] {
            regions[i] = paragraph_flags[i]
                .or(cell_flags[i])
                .unwrap_or(regions[r] && regions[c]);
        }
        regions
    }
}

pub(crate) fn read(root: &Element) -> Result<Tables> {
    read_styled(root, &super::docx_styles::Styles::default())
}

pub(crate) fn read_for_layout(root: &Element, package: Option<&super::Package>) -> Result<Tables> {
    let styles = package
        .map(super::docx_styles::Styles::read)
        .transpose()?
        .unwrap_or_default();
    read_styled(root, &styles)
}

pub(super) fn cell_at(table: &Table, paragraph: usize) -> Option<&Cell> {
    let (row, col) = cell_at_paragraph(table, paragraph)?;
    Some(&table.rows[row].cells[col])
}

pub(super) fn edit_cell_direction(
    table: &mut Element,
    metadata: &Table,
    paragraph: usize,
    direction: CellTextDirection,
) -> Result<()> {
    let (row, col) = cell_at_paragraph(metadata, paragraph).ok_or("表のセルが見つかりません")?;
    if metadata.rows[row].cells[col].text_direction == direction {
        return Ok(());
    }
    set_cell_direction(
        cell_properties_at_mut(table, metadata, paragraph)?,
        direction,
    )
}

pub(super) fn cell_properties_at_mut<'a>(
    table: &'a mut Element,
    metadata: &Table,
    paragraph: usize,
) -> Result<&'a mut Element> {
    let (row, col) = cell_at_paragraph(metadata, paragraph).ok_or("表のセルが見つかりません")?;
    let row = table
        .elements_mut()
        .filter(|row| row.local() == "tr" && row.namespace_uri() == Some(W))
        .nth(row)
        .ok_or("表の行が見つかりません")?;
    cell_properties_mut(row, col)
}

#[test]
fn word_table_reads_dimensions_with_explicit_units() {
    let source = format!(
        r#"<w:tbl xmlns:w="{W}">
          <w:tblPr>
            <w:tblW w:type="dxa" w:w="3in"/>
            <w:tblInd w:type="dxa" w:w="-1pc"/>
            <w:tblCellSpacing w:type="dxa" w:w="0.1in"/>
            <w:tblCellMar><w:start w:type="dxa" w:w="2.54mm"/></w:tblCellMar>
          </w:tblPr>
          <w:tblGrid><w:gridCol w:w="3in"/></w:tblGrid>
          <w:tr>
            <w:trPr><w:trHeight w:val="1pi" w:hRule="exact"/></w:trPr>
            <w:tc><w:tcPr><w:tcW w:type="dxa" w:w="216pt"/></w:tcPr><w:p/></w:tc>
          </w:tr>
        </w:tbl>"#
    );
    let root = super::xml::parse(source.as_bytes()).unwrap();
    let tables = read_styled(&root, &super::docx_styles::Styles::default()).unwrap();
    let table = &tables.tables[0];
    assert_eq!(table.width, Some((216., false)));
    assert_eq!(table.grid, [216.]);
    assert_eq!(table.indent, -12.);
    let row = &table.rows[0];
    assert_eq!(row.spacing, 7.2);
    assert_eq!(row.height, 12.);
    assert!(row.exact);
    assert_eq!(row.cells[0].margins[3], 7.2);
}

pub(super) fn read_styled(root: &Element, styles: &super::docx_styles::Styles) -> Result<Tables> {
    fn count(e: &Element, index: &mut usize) -> Result<()> {
        if e.namespace_uri() == Some(W) {
            if e.local() == "tbl" {
                return Err("入れ子の表のレイアウトは未対応です".into());
            }
            if e.local() == "p" {
                *index += 1;
                return Ok(());
            }
        }
        for c in e.elements() {
            count(c, index)?;
        }
        Ok(())
    }
    fn table(e: &Element, index: &mut usize, styles: &super::docx_styles::Styles) -> Result<Table> {
        let theme = &styles.theme;
        let start = *index;
        let properties = e.child_ns("tblPr", W);
        let chain = styles.table_chain(
            properties
                .and_then(|p| p.child_ns("tblStyle", W))
                .and_then(|s| s.attr("w:val")),
        )?;
        let style_layers = |name| {
            let layers = chain.iter().flat_map(|style| {
                std::iter::once(*style).chain(style.elements().filter(|e| {
                    e.namespace_uri() == Some(W)
                        && e.local() == "tblStylePr"
                        && e.attr("w:type") == Some("wholeTable")
                }))
            });
            layers
                .filter_map(|layer| layer.child_ns(name, W))
                .collect::<Vec<_>>()
        };
        let table_layers = style_layers("tblPr");
        let base_cells = style_layers("tcPr");
        let base_rows = style_layers("trPr");
        let conditional = conditional_layers(&chain);
        let conditional_cells = conditional.each_ref().map(|layers| {
            layers
                .iter()
                .filter_map(|p| p.child_ns("tcPr", W))
                .collect::<Vec<_>>()
        });
        let table_sources = || {
            properties
                .into_iter()
                .chain(table_layers.iter().rev().copied())
        };
        let table_property = |name: &str| table_sources().find_map(|p| p.child_ns(name, W));
        let conditions = TableRegions::new(table_property);
        let table_border_element = |edge| {
            table_sources()
                .filter_map(|p| p.child_ns("tblBorders", W))
                .find_map(|b| border_element(Some(b), edge))
        };
        let table_border = |edge| table_border_element(edge).map(|e| resolve_border(e, theme));
        if table_property("tblpPr").is_some() {
            return Err("浮動配置の表のレイアウトは未対応です".into());
        }
        let mut grid: Vec<f32> = e
            .child_ns("tblGrid", W)
            .map(|g| {
                g.elements()
                    .filter(|c| c.local() == "gridCol" && c.namespace_uri() == Some(W))
                    .map(|c| measure(c, "w:w").unwrap_or(0.).max(0.))
                    .collect()
            })
            .unwrap_or_default();
        let default_margins = table_layers
            .iter()
            .copied()
            .chain(properties)
            .fold([0., 5.4, 0., 5.4], |current, p| {
                margins(p.child_ns("tblCellMar", W), current)
            });
        let shading = table_property("shd");
        let source_rows: Vec<_> = e
            .elements()
            .filter(|r| r.local() == "tr" && r.namespace_uri() == Some(W))
            .collect();
        let first_row_properties = source_rows
            .first()
            .and_then(|row| row.child_ns("tblPrEx", W));
        let table_or_first_row_property = |name| {
            first_row_properties
                .and_then(|properties| properties.child_ns(name, W))
                .or_else(|| table_property(name))
        };
        let width = table_or_first_row_property("tblW").and_then(preferred_width);
        let first_row_fixed = first_row_properties
            .and_then(|properties| properties.child_ns("tblLayout", W))
            .is_some_and(|layout| layout.attr("w:type") == Some("fixed"));
        let mut rows: Vec<Row> = Vec::new();
        let infer_widths = grid.is_empty() || grid.contains(&0.);
        let mut width_hints = std::collections::BTreeMap::<(usize, usize), [f32; 2]>::new();
        let mut hint = |start, span, property: Option<&Element>| {
            if infer_widths
                && span > 0
                && let Some((width, pct)) = property.and_then(preferred_width)
                && width <= if pct { 1. } else { 100000. }
            {
                let slot = &mut width_hints.entry((span, start)).or_default()[usize::from(pct)];
                *slot = slot.max(width);
            }
        };
        let mut active = std::collections::BTreeMap::<(usize, usize), (usize, usize)>::new();
        for (ri, row) in source_rows.iter().enumerate() {
            let mut normalized;
            let row = if has_horizontal_merges(row) {
                normalized = (*row).clone();
                normalize_horizontal_row(&mut normalized)?;
                &normalized
            } else {
                row
            };
            let rp = row.child_ns("trPr", W);
            let row_flags = conditional_flags(rp);
            let row_regions = conditions.resolve(
                [ri, 0],
                [ri + 1 == source_rows.len(), false],
                row_flags,
                [None; 12],
                [None; 12],
            );
            let row_styles = || {
                [0, 1, 6, 7]
                    .into_iter()
                    .rev()
                    .filter(|&i| row_regions[i])
                    .flat_map(|i| conditional[i].iter().rev())
                    .filter_map(|style| style.child_ns("trPr", W))
                    .chain(base_rows.iter().rev().copied())
            };
            let row_property = |name| {
                rp.into_iter()
                    .chain(row_styles())
                    .find_map(|p| p.child_ns(name, W))
            };
            let exceptions = row.child_ns("tblPrEx", W);
            let cell_spacing = [rp, exceptions]
                .into_iter()
                .flatten()
                .find_map(|p| p.child_ns("tblCellSpacing", W))
                .or_else(|| row_styles().find_map(|p| p.child_ns("tblCellSpacing", W)))
                .or_else(|| table_property("tblCellSpacing"))
                .filter(|spacing| matches!(spacing.attr("w:type"), None | Some("dxa")))
                .and_then(|spacing| measure(spacing, "w:w"))
                .unwrap_or(0.)
                .max(0.);
            let row_margins = margins(
                exceptions.and_then(|p| p.child_ns("tblCellMar", W)),
                default_margins,
            );
            let row_borders = exceptions.and_then(|p| p.child_ns("tblBorders", W));
            let omitted = |name| -> Result<usize> {
                let Some(property) = rp.and_then(|p| p.child_ns(name, W)) else {
                    return Ok(0);
                };
                property
                    .attr("w:val")
                    .and_then(|value| value.parse::<usize>().ok())
                    .filter(|count| *count <= 1024)
                    .ok_or_else(|| format!("表の {name} の値が不正です"))
            };
            let grid_before = omitted("gridBefore")?;
            let grid_after = omitted("gridAfter")?;
            let height =
                row_property("trHeight").filter(|height| height.attr("w:hRule") != Some("auto"));
            let mut cells = Vec::new();
            let mut column = grid_before;
            let mut next_active = std::collections::BTreeMap::new();
            let mut row_cells = row
                .elements()
                .filter(|c| c.local() == "tc" && c.namespace_uri() == Some(W))
                .peekable();
            while let Some(tc) = row_cells.next() {
                let cp = tc.child_ns("tcPr", W);
                let span = cp
                    .and_then(|p| p.child_ns("gridSpan", W))
                    .and_then(|s| s.attr("w:val"))
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1);
                if span == 0 || span > 1024 || column + span > 1024 {
                    return Err("表の列数が不正です".into());
                }
                hint(column, span, cp.and_then(|p| p.child_ns("tcW", W)));
                let merge = cp.and_then(|p| p.child_ns("vMerge", W));
                let mut origin = None;
                let continuation = match merge.map(|m| m.attr("w:val").unwrap_or("continue")) {
                    None => false,
                    Some("restart") => {
                        next_active.insert((column, span), (ri, cells.len()));
                        false
                    }
                    Some("continue") => {
                        let &(origin_row, origin_cell) = active
                            .get(&(column, span))
                            .ok_or("縦結合の継続セルに同じ列範囲の開始セルがありません")?;
                        rows[origin_row].cells[origin_cell].row_span += 1;
                        origin = Some(&rows[origin_row].cells[origin_cell]);
                        next_active.insert((column, span), (origin_row, origin_cell));
                        true
                    }
                    Some(_) => return Err("縦結合の値が不正です".into()),
                };
                let a = *index;
                count(tc, index)?;
                if *index == a {
                    return Err("段落のない表セルです".into());
                }
                let cb = cp.and_then(|p| p.child_ns("tcBorders", W));
                let regions = conditions.resolve(
                    [ri, column],
                    [
                        ri + 1 == source_rows.len(),
                        grid_after == 0 && row_cells.peek().is_none(),
                    ],
                    row_flags,
                    conditional_flags(cp),
                    [None; 12],
                );
                let cell_layers = || {
                    base_cells.iter().copied().chain(
                        regions
                            .into_iter()
                            .zip(&conditional_cells)
                            .filter(|(enabled, _)| *enabled)
                            .flat_map(|(_, layers)| layers.iter().copied()),
                    )
                };
                let cell_property = |name| {
                    cp.into_iter()
                        .chain(cell_layers().rev())
                        .find_map(|p| p.child_ns(name, W))
                };
                let edges = ["top", "right", "bottom", "left"];
                let explicit = edges.map(|edge| {
                    border_element(cb, edge).filter(|e| e.attr("w:val") != Some("none"))
                });
                let direct_borders = explicit.map(|edge| edge.is_some());
                let fallbacks = [
                    if ri == 0 { "top" } else { "insideH" },
                    if row_cells.peek().is_none() {
                        "right"
                    } else {
                        "insideV"
                    },
                    if ri + 1 == source_rows.len() {
                        "bottom"
                    } else {
                        "insideH"
                    },
                    if cells.is_empty() { "left" } else { "insideV" },
                ];
                let mut border_theme = std::array::from_fn(|_| None);
                let cell_borders = std::array::from_fn(|i| {
                    let source = explicit[i].or_else(|| {
                        cell_layers()
                            .rev()
                            .filter_map(|p| p.child_ns("tcBorders", W))
                            .find_map(|b| {
                                border_element(Some(b), edges[i])
                                    .filter(|e| e.attr("w:val") != Some("none"))
                            })
                    });
                    if source.is_none()
                        && let Some(origin) =
                            origin.filter(|cell| matches!(i, 1 | 3) && cell.direct_borders[i])
                        && let Some(border) = &origin.borders[i]
                    {
                        border_theme[i].clone_from(&origin.border_theme[i]);
                        return Some(border.clone());
                    }
                    let source = source.or_else(|| {
                        let edge = fallbacks[i];
                        if cell_spacing > 0. && !matches!(edge, "insideV" | "insideH") {
                            return None;
                        }
                        border_element(row_borders, edge).or_else(|| table_border_element(edge))
                    })?;
                    if source.attr("w:themeColor").is_some() {
                        border_theme[i] = Some(Box::new(
                            BORDER_THEME_ATTRIBUTES
                                .map(|attr| source.attr(attr).map(str::to_owned)),
                        ));
                    }
                    Some(resolve_border(source, theme))
                });
                let diagonals = std::array::from_fn(|index| {
                    let edge = ["tl2br", "tr2bl"][index];
                    let source = cp
                        .into_iter()
                        .chain(cell_layers().rev())
                        .filter_map(|p| p.child_ns("tcBorders", W))
                        .find_map(|p| border_element(Some(p), edge))?;
                    if source.attr("w:themeColor").is_some() {
                        border_theme[index + 4] = Some(Box::new(
                            BORDER_THEME_ATTRIBUTES
                                .map(|attr| source.attr(attr).map(str::to_owned)),
                        ));
                    }
                    Some(resolve_border(source, theme))
                });
                cells.push(Cell {
                    paragraphs: a..*index,
                    row_span: 1,
                    continuation,
                    column,
                    span,
                    margins: cell_layers().chain(cp).fold(row_margins, |current, p| {
                        margins(p.child_ns("tcMar", W), current)
                    }),
                    side_spacing: origin.map_or(cell_spacing, |cell| cell.side_spacing),
                    no_wrap: cell_property("noWrap").is_some_and(super::docx_styles::on),
                    fit_text: cell_property("tcFitText").is_some_and(super::docx_styles::on),
                    text_direction: CellTextDirection::read(
                        cell_property("textDirection").and_then(|p| p.attr("w:val")),
                    ),
                    preferred_width: cell_property("tcW").and_then(preferred_width),
                    fill: cell_property("shd").and_then(|shading| shading_fill(shading, theme)),
                    borders: cell_borders,
                    diagonals,
                    direct_borders,
                    border_theme,
                    vertical: cell_property("vAlign")
                        .and_then(|a| a.attr("w:val"))
                        .unwrap_or("top")
                        .into(),
                });
                column += span;
            }
            let columns = column + grid_after;
            if grid.is_empty() && columns <= 1024 {
                grid = vec![0.; columns];
            }
            if cells.is_empty() || columns != grid.len() || columns > 1024 {
                return Err("表のグリッドとセルの列数が一致しません".into());
            }
            hint(0, grid_before, rp.and_then(|p| p.child_ns("wBefore", W)));
            hint(column, grid_after, rp.and_then(|p| p.child_ns("wAfter", W)));
            active = next_active;
            rows.push(Row {
                header: row_property("tblHeader").is_some_and(super::docx_styles::on),
                cells,
                grid_after,
                omitted_widths: [(grid_before, "wBefore"), (grid_after, "wAfter")]
                    .map(|(span, name)| {
                        if span == 0 {
                            return None;
                        }
                        rp.and_then(|p| p.child_ns(name, W)).and_then(preferred_width)
                            .filter(|&(w, pct)| w <= if pct { 1. } else { 100000. })
                    }),
                spacing: cell_spacing,
                outer_borders: ["top", "right", "bottom", "left"]
                    .map(|edge| border(row_borders, edge, theme).or_else(|| table_border(edge))),
                spacing_fill: exceptions
                    .and_then(|p| p.child_ns("shd", W))
                    .or(shading)
                    .and_then(|shading| shading_fill(shading, theme)),
                height: height
                    .and_then(|h| measure(h, "w:val"))
                    .unwrap_or(0.)
                    .max(0.),
                exact: height.is_some_and(|h| h.attr("w:hRule") == Some("exact")),
                cant_split: row_property("cantSplit").is_some_and(super::docx_styles::on),
            });
        }
        if rows.is_empty() {
            return Err("行のない表です".into());
        }
        Ok(Table {
            width_hints,
            autofit: !first_row_fixed
                && table_property("tblLayout").and_then(|p| p.attr("w:type")) != Some("fixed"),
            paragraphs: start..*index,
            grid,
            width,
            indent: table_or_first_row_property("tblInd")
                .filter(|i| matches!(i.attr("w:type"), None | Some("dxa")))
                .and_then(|i| measure(i, "w:w"))
                .unwrap_or(0.),
            align: table_property("jc")
                .and_then(|j| j.attr("w:val"))
                .unwrap_or("left")
                .into(),
            rows,
        })
    }
    fn walk(e: &Element, result: &mut Tables, styles: &super::docx_styles::Styles) -> Result<()> {
        if e.namespace_uri() == Some(W) {
            if e.local() == "p" {
                result.paragraphs += 1;
                return Ok(());
            }
            if e.local() == "tbl" {
                result
                    .tables
                    .push(table(e, &mut result.paragraphs, styles)?);
                return Ok(());
            }
        }
        for c in e.elements() {
            walk(c, result, styles)?;
        }
        Ok(())
    }
    let mut result = Tables {
        paragraphs: 0,
        tables: vec![],
    };
    walk(root, &mut result, styles)?;
    Ok(result)
}
