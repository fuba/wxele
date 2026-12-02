use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    layout::{self, TextEngine},
    model::*,
};
const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-namespace-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn sheet_mut(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    &mut s[0]
}
fn prefix(e: &mut Element, p: &str) {
    e.name = format!("{p}:{}", e.local());
    for c in e.elements_mut() {
        prefix(c, p);
    }
}
fn assert_namespaces(bytes: &[u8]) {
    use quick_xml::{events::Event, name::ResolveResult};
    let mut reader = quick_xml::NsReader::from_reader(bytes);
    loop {
        let (namespace, event) = reader.read_resolved_event().unwrap();
        if let Event::Start(e) | Event::Empty(e) = &event {
            let local = e.local_name();
            let local = local.as_ref();
            if local == "foreign" {
                assert_eq!(namespace, ResolveResult::Unbound);
            } else {
                assert_eq!(
                    namespace,
                    ResolveResult::Bound(quick_xml::name::Namespace(NS)),
                    "{} has wrong namespace",
                    local
                );
            }
        }
        if matches!(event, Event::Eof) {
            break;
        }
    }
}
#[test]
fn worksheet_outline_and_fit_flags_use_their_own_namespace() {
    let temp = Temp::new();
    let path = temp.0.join("page-properties.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        part.clone(),
        format!(
            r#"<s:worksheet xmlns:s="{NS}" xmlns:x="urn:example">
            <x:sheetPr><x:outlinePr summaryBelow="1"/></x:sheetPr>
            <s:sheetPr><x:outlinePr summaryBelow="1" x:marker="keep"/><s:outlinePr summaryBelow="0" showOutlineSymbols="0"/>
            <x:pageSetUpPr fitToPage="0"/><s:pageSetUpPr fitToPage="1" autoPageBreaks="0"/></s:sheetPr>
            <s:sheetData><s:row r="1"><s:c r="A1"><s:v>1</s:v></s:c></s:row><s:row r="2"><s:c r="A2"><s:v>2</s:v></s:c></s:row></s:sheetData>
            <s:pageSetup fitToWidth="1" fitToHeight="1"/><s:rowBreaks count="1" manualBreakCount="1"><s:brk id="1" man="1"/></s:rowBreaks>
            </s:worksheet>"#
        ).into_bytes(),
    );
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let sheet = sheet_mut(&mut doc);
    let view = serde_json::to_value(&*sheet).unwrap();
    assert_eq!(view["outline_summary_below"], false);
    assert_eq!(view["show_outline_symbols"], false);
    assert!(sheet.print.fit_width && !sheet.show_auto_page_breaks);
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    let sheet = sheet_mut(&mut doc);
    sheet.print.fit_width = false;
    sheet.show_auto_page_breaks = true;
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    assert!(sheet_mut(&mut reopened).show_auto_page_breaks);
    assert_eq!(
        serde_json::to_value(sheet_mut(&mut reopened)).unwrap()["outline_summary_below"],
        false
    );
    assert_eq!(
        layout::pages(&reopened, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
    let package = Package::read(&path).unwrap();
    let xml = String::from_utf8_lossy(&package.parts[&part]);
    assert!(xml.contains(r#"<x:outlinePr summaryBelow="1" x:marker="keep""#));
    assert!(xml.contains(r#"<x:pageSetUpPr fitToPage="0""#));
}

#[test]
fn worksheet_print_copies_respect_excel_limits() {
    let temp = Temp::new();
    let path = temp.0.join("copies.xlsx");
    let mut document = Document::new(Kind::Spreadsheet);
    sheet_mut(&mut document).print.copies = 32767;
    formats::save(&mut document, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    assert_eq!(sheet_mut(&mut reopened).print.copies, 32767);

    let original = std::fs::read(&path).unwrap();
    let part = sheet_mut(&mut reopened).source_part.clone().unwrap();
    sheet_mut(&mut reopened).print.copies = 32768;
    assert!(formats::save(&mut reopened, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);

    let mut package = Package::read(&path).unwrap();
    let mut worksheet = package.get(&part).unwrap();
    worksheet
        .child_mut("pageSetup")
        .unwrap()
        .set("copies", " 32768 ");
    package.put(&part, &worksheet);
    package.write(&path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    assert_eq!(sheet_mut(&mut reopened).print.copies, 1);
    assert!(
        reopened
            .warnings
            .iter()
            .any(|warning| warning.contains("不正な印刷部数"))
    );
}

#[test]
fn worksheet_print_start_number_uses_excel_signed_boundaries() {
    let temp = Temp::new();
    let path = temp.0.join("start-number.xlsx");
    let mut document = Document::new(Kind::Spreadsheet);
    for number in [-32767, 32767] {
        sheet_mut(&mut document).print.first_page_number = Some(number);
        formats::save(&mut document, &path).unwrap();
        document = formats::open(&path).unwrap();
        assert_eq!(
            sheet_mut(&mut document).print.first_page_number,
            Some(number)
        );
    }
    let original = std::fs::read(&path).unwrap();
    let part = sheet_mut(&mut document).source_part.clone().unwrap();
    for number in [-32768i32, 32768] {
        sheet_mut(&mut document).print.first_page_number = Some(number);
        assert!(formats::save(&mut document, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let mut package = Package::read(&path).unwrap();
        let mut worksheet = package.get(&part).unwrap();
        worksheet
            .child_mut("pageSetup")
            .unwrap()
            .set("firstPageNumber", &(number as u32).to_string());
        package.put(&part, &worksheet);
        let invalid = temp.0.join(format!("{number}.xlsx"));
        package.write(&invalid).unwrap();
        let mut reopened = formats::open(&invalid).unwrap();
        assert_eq!(sheet_mut(&mut reopened).print.first_page_number, Some(1));
        assert!(
            reopened
                .warnings
                .iter()
                .any(|warning| warning.contains("不正な開始ページ番号"))
        );
    }
}

#[test]
fn worksheet_fit_dimensions_keep_unlimited_axes_and_reject_overflow() {
    let temp = Temp::new();
    let path = temp.0.join("fit-pages.xlsx");
    let mut document = Document::new(Kind::Spreadsheet);
    sheet_mut(&mut document).print.fit_width = true;
    for dimensions in [[0, 32767], [32767, 0]] {
        sheet_mut(&mut document).print.fit_pages = Some(dimensions);
        formats::save(&mut document, &path).unwrap();
        document = formats::open(&path).unwrap();
        assert!(sheet_mut(&mut document).print.fit_width);
        assert_eq!(sheet_mut(&mut document).print.fit_pages, Some(dimensions));
    }

    let original = std::fs::read(&path).unwrap();
    let part = sheet_mut(&mut document).source_part.clone().unwrap();
    sheet_mut(&mut document).print.fit_pages = Some([32768, 0]);
    assert!(formats::save(&mut document, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);

    let mut package = Package::read(&path).unwrap();
    let mut worksheet = package.get(&part).unwrap();
    worksheet
        .child_mut("pageSetup")
        .unwrap()
        .set("fitToWidth", " 32768 ");
    package.put(&part, &worksheet);
    package.write(&path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    assert_eq!(sheet_mut(&mut reopened).print.fit_pages, Some([1, 0]));
    assert!(
        reopened
            .warnings
            .iter()
            .any(|warning| warning.contains("fitToWidth"))
    );
}

#[test]
fn tabular_pivot_print_repeats_parent_labels_on_continuation_pages() {
    let temp = Temp::new();
    let path = temp.0.join("pivot-labels.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    let sheet = sheet_mut(&mut original);
    for (row, col, value) in [
        (1, 1, "地域"),
        (1, 2, "季節"),
        (2, 1, "東京"),
        (2, 2, "春"),
        (2, 3, "1"),
        (3, 2, "夏"),
        (3, 3, "2"),
    ] {
        sheet.ensure_cell(row, col).input = value.into();
    }
    sheet.print.range = "A1:C3".into();
    sheet.print.fit_width = false;
    sheet.print.row_breaks.push(2);
    sheet.ensure_cell(2, 1).style.color = [200, 30, 70];
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let (directory, name) = part.rsplit_once('/').unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        format!("{directory}/_rels/{name}.rels"),
        br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="pivot" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivot.xml"/></Relationships>"#.to_vec(),
    );
    for enabled in [false, true] {
        let flag = u8::from(enabled);
        package.parts.insert("xl/pivotTables/pivot.xml".into(), format!(
            r#"<pivotTableDefinition xmlns="{NS}" name="Pivot" cacheId="1" compact="0" outline="0" itemPrintTitles="{flag}">
            <location ref="A1:C3" firstDataRow="1" firstDataCol="2"/>
            <rowFields count="2"><field x="0"/><field x="1"/></rowFields>
            <rowItems count="2"><i><x v="0"/><x v="0"/></i><i r="1"><x v="1"/></i></rowItems>
            </pivotTableDefinition>"#
        ).into_bytes());
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let text: String = pages[1]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text.contains("東京"), enabled, "{text}");
        assert!(text.contains("夏"));
        assert!(sheet_mut(&mut doc).cell(3, 1).is_none());
        if enabled {
            let label_color = |page: &layout::Page| {
                page.draws.iter().find_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) if glyph.unicode == "東" => Some(glyph.color),
                    _ => None,
                })
            };
            assert_eq!(label_color(&pages[1]), Some([200, 30, 70]));
            let sheet = sheet_mut(&mut doc);
            let mut displayed = sheet.cell(2, 1).unwrap().clone();
            displayed.style.color = [30, 110, 180];
            std::sync::Arc::make_mut(&mut sheet.conditional_cells).insert("A2".into(), displayed);
            let conditional = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(label_color(&conditional[0]), Some([30, 110, 180]));
            assert_eq!(label_color(&conditional[1]), label_color(&conditional[0]));
            sheet_mut(&mut doc).print.black_and_white = true;
            let monochrome = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(label_color(&monochrome[1]), Some([0; 3]));
            sheet_mut(&mut doc).merges.push("A3:A4".into());
            let merged = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(label_color(&merged[1]), None);
        }
    }
}

#[test]
fn pivot_row_items_generate_print_breaks_without_a_sheet_break_record() {
    let temp = Temp::new();
    let path = temp.0.join("pivot-item-print.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    let sheet = sheet_mut(&mut original);
    for (row, value) in [
        (1, "項目"),
        (2, "甲"),
        (3, "春"),
        (4, "乙"),
        (5, "夏"),
        (6, "合計"),
    ] {
        sheet.ensure_cell(row, 1).input = value.into();
    }
    sheet.print.range = "A1:A6".into();
    sheet.print.fit_width = false;
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let (directory, name) = part.rsplit_once('/').unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        format!("{directory}/_rels/{name}.rels"),
        br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="pivot" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivot.xml"/></Relationships>"#.to_vec(),
    );
    package.parts.insert(
        "xl/pivotTables/pivot.xml".into(),
        format!(
            r#"<pivotTableDefinition xmlns="{NS}" name="Pivot" cacheId="1">
        <location ref="A1:A6" firstDataRow="1" firstDataCol="0"/>
        <pivotFields count="2"><pivotField axis="axisRow" insertPageBreak="1"/><pivotField axis="axisRow"/></pivotFields>
        <rowFields count="2"><field x="0"/><field x="1"/></rowFields>
        <rowItems count="5"><i><x v="0"/><x v="0"/></i><i r="1"><x v="1"/></i><i><x v="1"/><x v="0"/></i><i r="1"><x v="1"/></i><i t="grand"/></rowItems>
        </pivotTableDefinition>"#
        )
        .into_bytes(),
    );
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    for scope in [
        layout::PrintScope::Workbook,
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 6, 1),
        },
    ] {
        let pages = layout::pages_for(&doc, &mut TextEngine::default(), scope).unwrap();
        assert_eq!(pages.len(), 2);
        for (page, expected) in pages.iter().zip([["甲", "春"], ["乙", "夏"]]) {
            for expected in expected {
                assert!(
                    page.draws.iter().any(
                        |draw| matches!(draw, layout::Draw::Glyph(g) if g.unicode == expected)
                    )
                );
            }
        }
    }
    let pivot_part = "xl/pivotTables/pivot.xml";
    let hierarchical_xml = String::from_utf8(package.parts[pivot_part].clone()).unwrap();
    let mut table = package.get(pivot_part).unwrap();
    let mut fields = table.child_mut("pivotFields").unwrap().elements_mut();
    fields.next().unwrap().remove_attribute("insertPageBreak");
    fields.next().unwrap().set("insertPageBreak", "1");
    drop(fields);
    package.put(pivot_part, &table);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    let with_values = hierarchical_xml
        .replace(r#"<rowFields count="2">"#, r#"<rowFields count="3"><field x="-2"/>"#)
        .replace(
            r#"<i><x v="0"/><x v="0"/></i><i r="1"><x v="1"/></i><i><x v="1"/><x v="0"/></i><i r="1"><x v="1"/></i>"#,
            r#"<i><x v="0"/><x v="0"/><x v="0"/></i><i i="1"><x v="1"/><x v="0"/><x v="1"/></i><i r="1" i="1"><x v="1"/><x v="0"/></i><i><x v="0"/><x v="1"/><x v="1"/></i>"#,
        );
    package
        .parts
        .insert(pivot_part.into(), with_values.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, expected) in pages.iter().zip([["甲", "春"], ["乙", "夏"]]) {
        for expected in expected {
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, layout::Draw::Glyph(g) if g.unicode == expected))
            );
        }
    }
}

#[test]
fn pivot_created_breaks_split_print_pages_without_becoming_manual_breaks() {
    let temp = Temp::new();
    let path = temp.0.join("pivot-print.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        part.clone(),
        format!(
            r#"<worksheet xmlns="{NS}"><sheetData>
            <row r="1"><c r="A1" t="inlineStr"><is><t>前</t></is></c></row>
            <row r="2"><c r="A2" t="inlineStr"><is><t>後</t></is></c></row>
            </sheetData><pageSetup scale="100"/><rowBreaks count="2" manualBreakCount="0"><brk id="1" pt="1"/><brk id="2"/></rowBreaks></worksheet>"#
        ).into_bytes(),
    );
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let check = |doc: &mut Document| {
        assert!(sheet_mut(doc).print.row_breaks.is_empty());
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for (page, expected) in pages.iter().zip(["前", "後"]) {
            assert!(page.draws.iter().any(|draw| {
                matches!(draw, layout::Draw::Glyph(glyph) if glyph.unicode == expected)
            }));
        }
    };
    check(&mut doc);
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path).unwrap().get(&part).unwrap();
    let group = root.child("rowBreaks").unwrap();
    assert_eq!(group.attr("manualBreakCount"), Some("0"));
    assert_eq!(group.child("brk").unwrap().attr("pt"), Some("1"));
    let mut doc = formats::open(&path).unwrap();
    check(&mut doc);
    sheet_mut(&mut doc).print.row_breaks.push(1);
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path).unwrap().get(&part).unwrap();
    let group = root.child("rowBreaks").unwrap();
    assert_eq!(group.attr("manualBreakCount"), Some("1"));
    assert!(group.elements().any(|b| b.attr("pt") == Some("1")));
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(sheet_mut(&mut doc).print.row_breaks, [1]);
    sheet_mut(&mut doc).print.row_breaks.clear();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    check(&mut doc);
    sheet_mut(&mut doc).print.fit_width = true;
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn print_uses_native_merged_ranges_and_save_preserves_extensions() {
    let temp = Temp::new();
    let path = temp.0.join("merged.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        part.clone(),
        format!(
            r#"<s:worksheet xmlns:s="{NS}" xmlns:x="urn:example">
            <s:cols><s:col min="1" max="2" width="5"/></s:cols>
            <s:sheetData><s:row r="1"><s:c r="A1"><s:v>123456</s:v></s:c></s:row></s:sheetData>
            <x:mergeCells><x:mergeCell ref="A1:A2"/></x:mergeCells>
            <s:mergeCells count="1"><x:mergeCell ref="C1:C2"/><s:mergeCell ref=" A1:B1 "/></s:mergeCells>
            </s:worksheet>"#
        ).into_bytes(),
    );
    package.write(&path).unwrap();
    let printed = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(sheet_mut(&mut doc).merges, ["A1:B1"]);
    assert_eq!(printed(&doc), "123456");
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let xml = String::from_utf8_lossy(&package.parts[&part]);
    assert!(xml.contains(r#"<x:mergeCell ref="A1:A2""#));
    assert!(xml.contains(r#"<x:mergeCell ref="C1:C2""#));
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(printed(&doc), "123456");
    sheet_mut(&mut doc).merges.clear();
    assert_ne!(printed(&doc), "123456");
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let xml = String::from_utf8_lossy(&package.parts[&part]);
    assert!(xml.contains(r#"<x:mergeCell ref="A1:A2""#));
    assert!(!xml.contains("<s:mergeCells"));
}

#[test]
fn multiple_column_groups_control_printing_and_survive_save() {
    let temp = Temp::new();
    let path = temp.0.join("column-groups.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        part.clone(),
        format!(
            r#"<s:worksheet xmlns:s="{NS}" xmlns:x="urn:example">
            <x:sheetFormatPr defaultRowHeight="99"/><s:sheetFormatPr defaultRowHeight="24"/>
            <x:cols><x:col min="1" max="1" hidden="1"/></x:cols>
            <s:cols><s:col min="1" max="1" width="13" customWidth="1"/></s:cols>
            <s:cols><s:col min="2" max="2" hidden="1"/><s:col min="3" max="3" width="26" customWidth="1"/></s:cols>
            <s:sheetData><s:row r="1"><s:c r="A1"><s:v>1</s:v></s:c><s:c r="B1"><s:v>2</s:v></s:c><s:c r="C1"><s:v>3</s:v></s:c></s:row></s:sheetData>
            </s:worksheet>"#
        ).into_bytes(),
    );
    package.write(&path).unwrap();
    let check = |doc: &mut Document| {
        let sheet = sheet_mut(doc);
        assert_eq!(sheet.row_height(1), 24.);
        assert!(sheet.column_width(1) > 0.);
        assert_eq!(sheet.column_width(2), 0.);
        assert_eq!(sheet.column_width(3), 2. * sheet.column_width(1));
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let printed: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(printed, "13");
    };
    let mut doc = formats::open(&path).unwrap();
    check(&mut doc);
    formats::save(&mut doc, &path).unwrap();
    check(&mut formats::open(&path).unwrap());
    let package = Package::read(&path).unwrap();
    let xml = String::from_utf8_lossy(&package.parts[&part]);
    assert!(xml.contains(r#"<x:cols><x:col min="1" max="1" hidden="1""#));
    assert!(xml.contains(r#"<x:sheetFormatPr defaultRowHeight="99""#));
}

#[test]
fn print_uses_zero_and_formula_flags_from_the_native_sheet_view() {
    let temp = Temp::new();
    let path = temp.0.join("zero-view.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        part.clone(),
        format!(
            r#"<s:worksheet xmlns:s="{NS}" xmlns:x="urn:example">
            <x:sheetViews><x:sheetView workbookViewId="0" showZeros="true"/></x:sheetViews>
            <s:sheetViews><s:sheetView workbookViewId=" 0 " showZeros=" false " showFormulas=" 0 "/><x:sheetView workbookViewId="0" showZeros="true"/></s:sheetViews>
            <s:sheetData><s:row r="1"><s:c r="A1"><s:v>0</s:v></s:c><s:c r="B1"><s:f>1-1</s:f><s:v>0</s:v></s:c><s:c r="C1" t="inlineStr"><s:is><s:t>表示</s:t></s:is></s:c></s:row></s:sheetData>
            </s:worksheet>"#
        ).into_bytes(),
    );
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let printed = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert!(!sheet_mut(&mut doc).show_zeros);
    assert_eq!(printed(&doc), "表示");
    sheet_mut(&mut doc).show_zeros = true;
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert_eq!(printed(&reopened), "00表示");
    let package = Package::read(&path).unwrap();
    let xml = String::from_utf8_lossy(&package.parts[&part]);
    assert_eq!(
        xml.matches(r#"<x:sheetView workbookViewId="0" showZeros="true""#)
            .count(),
        2
    );
}

#[test]
fn whitespace_in_typed_values_does_not_change_display_or_print() {
    let temp = Temp::new();
    let path = temp.0.join("typed-values.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    formats::save(&mut original, &path).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        part,
        format!(
            r#"<worksheet xmlns="{NS}"><cols><col min="1" max="1" width="20" customWidth="1"/></cols><sheetData>
            <row r="1"><c r="A1" t="b"><v> true </v></c><c r="B1" t="b"><v> false </v></c><c r="C1"><v> 12.5 </v></c></row>
            <row r="2"><c r="A2" t="d"><v> 2024-01-01 </v></c><c r="B2"><f>C1*2</f><v> 25 </v></c><c r="C2" t="str"><v> text </v></c></row>
            </sheetData></worksheet>"#
        ).into_bytes(),
    );
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let check = |doc: &mut Document| {
        let sheet = sheet_mut(doc);
        for (address, display) in [
            ("A1", "TRUE"),
            ("B1", "FALSE"),
            ("C1", "12.5"),
            ("A2", "2024-01-01"),
            ("B2", "25"),
            ("C2", " text "),
        ] {
            assert_eq!(sheet.cells[address].display, display, "{address}");
        }
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let printed: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        for expected in ["TRUE", "FALSE", "12.5", "2024-01-01"] {
            assert!(printed.contains(expected), "{printed}");
        }
    };
    check(&mut doc);
    let copy = temp.0.join("copy.xlsx");
    formats::save(&mut doc, &copy).unwrap();
    check(&mut formats::open(&copy).unwrap());
}

#[test]
fn omitted_row_and_cell_addresses_survive_printing_and_editing() {
    let temp = Temp::new();
    let source = temp.0.join("implicit.xlsx");
    let mut original = Document::new(Kind::Spreadsheet);
    formats::save(&mut original, &source).unwrap();
    let part = sheet_mut(&mut original).source_part.clone().unwrap();
    let mut package = Package::read(&source).unwrap();
    package.parts.insert(
        part.clone(),
        format!(
            r#"<s:worksheet xmlns:s="{NS}" xmlns:x="urn:example"><s:sheetData>
            <x:row r="1" hidden="1"/>
            <s:row ht="27" customHeight="1"><x:c r="A1"><x:f t="shared"/></x:c><s:c t="inlineStr"><x:is/><s:is><x:t>無視</x:t><s:t>東京</s:t></s:is></s:c><s:c r="C1"><x:v>99</x:v><s:v>2</s:v></s:c><s:c><x:f t="shared">99</x:f><s:f>C1+1</s:f><x:v>99</x:v><s:v>3</s:v></s:c></s:row>
            <s:row r="4" hidden="1"><s:c><s:v>9999</s:v></s:c></s:row>
            <s:row><s:c t="inlineStr"><s:is><s:t>大阪</s:t></s:is></s:c></s:row>
            </s:sheetData></s:worksheet>"#
        ).into_bytes(),
    );
    package.write(&source).unwrap();
    let mut doc = formats::open(&source).unwrap();
    let sheet = sheet_mut(&mut doc);
    assert_eq!(sheet.cells["A1"].input, "東京");
    assert_eq!(sheet.cells["D1"].input, "=C1+1");
    assert_eq!(sheet.cells["D1"].value, "3");
    assert_eq!(sheet.cells["A5"].input, "大阪");
    assert_eq!(sheet.row_height(1), 27.);
    assert_eq!(sheet.row_height(4), 0.);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let printed: String = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        printed.contains("東京") && printed.contains("大阪"),
        "{printed}"
    );
    assert!(!printed.contains("9999"), "{printed}");
    let sheet = sheet_mut(&mut doc);
    sheet.cells.get_mut("A5").unwrap().input = "京都".into();
    sheet.cells.get_mut("D1").unwrap().input = "=C1+2".into();
    let output = temp.0.join("edited.xlsx");
    formats::save(&mut doc, &output).unwrap();
    let package = Package::read(&output).unwrap();
    let xml = String::from_utf8_lossy(&package.parts[&part]);
    assert!(xml.contains(r#"<x:row r="1" hidden="1""#), "{xml}");
    assert!(xml.contains(r#"<x:c r="A1"><x:f t="shared""#), "{xml}");
    assert!(xml.contains(r#"<x:f t="shared">99</x:f>"#), "{xml}");
    assert_eq!(xml.matches("<x:v>99</x:v>").count(), 2, "{xml}");
    assert!(xml.contains("<x:t>無視</x:t>"), "{xml}");
    let mut reopened = formats::open(&output).unwrap();
    let sheet = sheet_mut(&mut reopened);
    assert_eq!(sheet.cells["A5"].input, "京都");
    assert_eq!(sheet.cells["D1"].input, "=C1+2");
    assert_eq!(sheet.cells["D1"].value, "4");
    assert_eq!(sheet.cells.len(), 5);
}

#[test]
fn prefixed_cells_conditional_rules_and_differential_styles_keep_namespace_on_edit_and_recovery() {
    let t = Temp::new();
    let path = t.0.join("prefixed.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet_mut(&mut d);
    s.print.range = "A1:D4".into();
    s.print.fit_width = false;
    for (a, v) in [
        ("A1", "1"),
        ("A2", "=A1+2"),
        ("B1", "日本語 😀"),
        ("B2", "20"),
    ] {
        s.cells.insert(
            a.into(),
            Cell {
                input: v.into(),
                ..Default::default()
            },
        );
    }
    s.conditional_rules.push(ConditionalRule {
        range: "A1:A2".into(),
        kind: "expression".into(),
        formulas: vec!["A1>0".into()],
        format: DifferentialStyle {
            fill: Some([180, 240, 200]),
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    });
    s.conditional_rules.push(ConditionalRule {
        range: "B1:B2".into(),
        kind: "dataBar".into(),
        priority: 2,
        formulas: vec![],
        data_bar: Some(ConditionalDataBar {
            minimum: ConditionalThreshold {
                kind: "min".into(),
                value: "0".into(),
            },
            maximum: ConditionalThreshold {
                kind: "max".into(),
                value: "0".into(),
            },
            color: [20, 130, 120],
            min_length: 0,
            max_length: 100,
            show_value: true,
        }),
        ..Default::default()
    });
    formats::save(&mut d, &path).unwrap();
    let part = sheet_mut(&mut d).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    for (name, p) in [
        (part.as_str(), "s"),
        ("xl/styles.xml", "style"),
        ("xl/workbook.xml", "book"),
    ] {
        let mut xml = package.get(name).unwrap();
        prefix(&mut xml, p);
        xml.set("xmlns", "");
        xml.set(&format!("xmlns:{p}"), NS);
        if name == part.as_str() {
            let row = xml
                .child_mut("sheetData")
                .unwrap()
                .elements_mut()
                .next()
                .unwrap();
            row.set("xmlns", "");
            for cell in row.elements_mut() {
                cell.set("xmlns", "");
            }
        }
        package.put(name, &xml);
    }
    package.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let s = sheet_mut(&mut d);
    s.cells.get_mut("A1").unwrap().input = "4".into();
    s.cells.get_mut("A2").unwrap().input = "=A1+3".into();
    s.cells.get_mut("B1").unwrap().input = "中文 / 한국어 / Tiếng Việt 😀".into();
    s.cells.insert(
        "C1".into(),
        Cell {
            input: "9".into(),
            ..Default::default()
        },
    );
    s.conditional_rules[0].formulas = vec!["A1>1".into()];
    s.conditional_rules[0].format.italic = Some(true);
    s.conditional_rules[0].format.number_format = Some("0.00".into());
    s.conditional_rules[1].data_bar.as_mut().unwrap().color = [40, 80, 180];
    // An extension payload in no namespace must retain its original meaning.
    let mut scratch = Package::default();
    scratch.parts.insert(
        "rule.xml".into(),
        s.conditional_rules[0]
            .source_rule
            .as_ref()
            .unwrap()
            .as_bytes()
            .to_vec(),
    );
    let mut raw = scratch.get("rule.xml").unwrap();
    let mut ext = Element::new("s:extLst");
    let mut item = Element::new("s:ext").with("uri", "urn:wxele:namespace-test");
    item.push(
        Element::new("foreign")
            .with("xmlns", "")
            .with("preserved", "yes"),
    );
    ext.push(item);
    raw.push(ext);
    s.conditional_rules[0].source_rule = Some(String::from_utf8(raw.bytes()).unwrap());
    d.recalculate();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let want = engine.raster(&pages[0], 1.);
    for round in 0..2 {
        let target = t.0.join(format!("saved-{round}.xlsx"));
        formats::save(&mut d, &target).unwrap();
        let p = Package::read(&target).unwrap();
        for name in [&part, "xl/styles.xml", "xl/workbook.xml"] {
            assert_namespaces(&p.parts[name]);
        }
        d = formats::open(&target).unwrap();
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(engine.raster(&pages[0], 1.), want);
    }
    d = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
    d.recalculate();
    let target = t.0.join("recovered.xlsx");
    formats::save(&mut d, &target).unwrap();
    let p = Package::read(&target).unwrap();
    for (name, bytes) in &p.parts {
        if name.starts_with("xl/worksheets/") && name.ends_with(".xml") || name == "xl/styles.xml" {
            assert_namespaces(bytes);
        }
    }
}
