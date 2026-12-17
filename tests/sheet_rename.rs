use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    model::*,
    sheet_rename,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-rename-{}-{}",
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
fn ss(d: &Document) -> &Vec<Sheet> {
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    s
}
fn sm(d: &mut Document) -> &mut Vec<Sheet> {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    s
}
fn put(d: &mut Document, i: usize, a: &str, v: &str) {
    sm(d)[i].cells.insert(
        a.into(),
        Cell {
            input: v.into(),
            ..Default::default()
        },
    );
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    sm(&mut d)[0].name = "Old".into();
    sm(&mut d).push(Sheet::new("集計"));
    put(&mut d, 0, "A1", "7");
    put(&mut d, 0, "A2", "11");
    put(&mut d, 1, "A1", "=SUM(Old!A1:A2)");
    put(&mut d, 1, "A2", "=\"Old!A1\"");
    d.recalculate();
    d
}
#[test]
fn memory_and_legacy_formulas_keep_refs_and_literal_text() {
    let t = Temp::new();
    let p = t.0.join("rename.xls");
    let mut d = book();
    assert!(sheet_rename::apply(&mut d, 0, "新 O'Brien 😀").unwrap());
    assert!(d.package.is_none());
    assert_eq!(ss(&d)[1].cells["A1"].value, "18");
    assert_eq!(ss(&d)[1].cells["A2"].value, "Old!A1");
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    assert_eq!(ss(&d)[1].cells["A1"].value, "18");
    sheet_rename::apply(&mut d, 0, "次の名前").unwrap();
    formats::save(&mut d, &p).unwrap();
    let d = formats::open(&p).unwrap();
    assert_eq!(ss(&d)[1].cells["A1"].value, "18");
    assert!(ss(&d)[1].cells["A1"].input.contains("次の名前"));
}
#[test]
fn xlsx_metadata_formula_sites_and_foreign_payloads_roundtrip() {
    let t = Temp::new();
    let p = t.0.join("metadata.xlsx");
    let mut d = book();
    put(&mut d, 1, "A1", "=SUM(Old!A1:A2)");
    formats::save(&mut d, &p).unwrap();
    let part = ss(&d)[1].source_part.clone().unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let mut root = pkg.get(&part).unwrap();
    let mut links = root.new_child("hyperlinks");
    links.push(
        root.new_child("hyperlink")
            .with("ref", "C1")
            .with("location", "Old!A1")
            .with("display", "Old!A1"),
    );
    root.push(links);
    pkg.put(&part, &root);
    let mut wb = pkg.get("xl/workbook.xml").unwrap();
    let mut names = wb.new_child("definedNames");
    names.push(
        wb.value_child("definedName", "Old!$A$1:$A$2")
            .with("name", "Source"),
    );
    names.push(
        wb.value_child("definedName", "\"Old!A1\"")
            .with("name", "Literal"),
    );
    wb.push(names);
    pkg.put("xl/workbook.xml", &wb);
    pkg.parts.insert("xl/tables/extra.xml".into(),b"<table xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><calculatedColumnFormula>Old!A1+1</calculatedColumnFormula></table>".to_vec());
    pkg.parts.insert("xl/pivotCache/extra.xml".into(),b"<pivotCacheDefinition xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><cacheSource><worksheetSource sheet=\"oLD\" ref=\"A1:A2\"/></cacheSource></pivotCacheDefinition>".to_vec());
    let local_sheet_part = ss(&d)[0].source_part.as_deref().unwrap();
    for (suffix, target, external) in [
        ("linked", format!("/{local_sheet_part}"), ""),
        (
            "external",
            "file:///source.xlsx".into(),
            r#"TargetMode="External""#,
        ),
    ] {
        pkg.parts.insert(format!("xl/pivotCache/{suffix}.xml"), br#"<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><cacheSource type="worksheet"><worksheetSource sheet="oLD" ref="A1:A2" r:id="source"/></cacheSource></pivotCacheDefinition>"#.to_vec());
        pkg.parts.insert(
            format!("xl/pivotCache/_rels/{suffix}.xml.rels"),
            format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="source" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="{target}" {external}/></Relationships>"#).into_bytes(),
        );
    }
    let foreign = b"<f xmlns=\"urn:foreign\">Old!A1</f>".to_vec();
    pkg.parts.insert("xl/foreign.xml".into(), foreign.clone());
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    sheet_rename::apply(&mut d, 0, "売上 ' 😀").unwrap();
    assert_eq!(ss(&d)[1].cells["A1"].value, "18");
    formats::save(&mut d, &p).unwrap();
    let pkg = Package::read(&p).unwrap();
    assert_eq!(pkg.parts["xl/foreign.xml"], foreign);
    let wb = pkg.get("xl/workbook.xml").unwrap();
    let names = wb.child("definedNames").unwrap();
    assert!(
        names
            .elements()
            .any(|n| n.attr("name") == Some("Source") && n.text() == "'売上 '' 😀'!$A$1:$A$2")
    );
    assert!(
        names
            .elements()
            .any(|n| n.attr("name") == Some("Literal") && n.text() == "\"Old!A1\"")
    );
    assert_eq!(
        pkg.get("xl/tables/extra.xml")
            .unwrap()
            .child("calculatedColumnFormula")
            .unwrap()
            .text(),
        "'売上 '' 😀'!A1+1"
    );
    assert_eq!(
        pkg.get("xl/pivotCache/extra.xml")
            .unwrap()
            .child("cacheSource")
            .unwrap()
            .child("worksheetSource")
            .unwrap()
            .attr("sheet"),
        Some("売上 ' 😀")
    );
    for (suffix, expected) in [("linked", "売上 ' 😀"), ("external", "oLD")] {
        let pivot = pkg.get(&format!("xl/pivotCache/{suffix}.xml")).unwrap();
        let source = pivot
            .child("cacheSource")
            .unwrap()
            .child("worksheetSource")
            .unwrap();
        assert_eq!(source.attr("sheet"), Some(expected));
        assert_eq!(source.attr("r:id"), Some("source"));
    }
    let link = pkg.get(&part).unwrap();
    let link = link
        .child("hyperlinks")
        .unwrap()
        .child("hyperlink")
        .unwrap();
    assert_eq!(link.attr("location"), Some("'売上 '' 😀'!A1"));
    assert_eq!(link.attr("display"), Some("Old!A1"));
    let mut d = formats::open(&p).unwrap();
    sheet_rename::apply(&mut d, 0, "Final").unwrap();
    formats::save(&mut d, &p).unwrap();
    assert_eq!(ss(&formats::open(&p).unwrap())[1].cells["A1"].value, "18");
}
#[test]
fn chart_pending_edits_and_conditional_formulas_follow_renames() {
    let t = Temp::new();
    let p = t.0.join("chart.xlsx");
    let mut d = book();
    put(&mut d, 0, "B1", "売上");
    put(&mut d, 0, "B2", "5");
    put(&mut d, 0, "B3", "9");
    put(&mut d, 0, "A3", "15");
    sm(&mut d)[0].charts.push(
        serde_json::from_value(serde_json::json!({"title":"Original","kind":"棒","range":"A2:B3"}))
            .unwrap(),
    );
    sm(&mut d)[1].conditional_rules.push(ConditionalRule {
        range: "A1:A2".into(),
        kind: "expression".into(),
        formulas: vec!["Old!$B$2>0".into()],
        format: DifferentialStyle {
            fill: Some([255, 180, 0]),
            ..Default::default()
        },
        ..Default::default()
    });
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    let c = &mut sm(&mut d)[0].charts[0];
    c.title = "Pending title".into();
    c.edits.title = true;
    sheet_rename::apply(&mut d, 0, "売上 新").unwrap();
    assert_eq!(ss(&d)[0].charts[0].title, "Pending title");
    assert_eq!(
        ss(&d)[1].conditional_rules[0].formulas,
        vec!["'売上 新'!$B$2>0"]
    );
    assert_eq!(
        ss(&d)[1].display_cell(1, 1).unwrap().style.fill,
        Some([255, 180, 0])
    );
    for _ in 0..2 {
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        let c = &ss(&d)[0].charts[0];
        let pkg = Package::read(&p).unwrap();
        let xml = pkg.get(c.source_part.as_ref().unwrap()).unwrap();
        let mut fs = vec![];
        xml.all("f", &mut fs);
        assert!(!fs.is_empty());
        assert!(
            fs.iter()
                .all(|f| f.text().contains("'売上 新'!") && !f.text().contains("Old!"))
        );
    }
}
#[test]
fn validation_and_lexical_failure_are_atomic_and_exact_name_is_noop() {
    let mut d = book();
    sm(&mut d).push(Sheet::new("Ä"));
    let before = serde_json::to_string(&d).unwrap();
    for name in [
        "",
        "bad/name",
        "'bad",
        "bad'",
        "History",
        "ä",
        &"😀".repeat(16),
    ] {
        assert!(sheet_rename::apply(&mut d, 0, name).is_err(), "{name}");
        assert_eq!(serde_json::to_string(&d).unwrap(), before);
    }
    assert!(!sheet_rename::apply(&mut d, 0, "Old").unwrap());
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
    put(&mut d, 1, "A3", "=\"unterminated");
    let before = serde_json::to_string(&d).unwrap();
    assert!(sheet_rename::apply(&mut d, 0, "New").is_err());
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
}

#[test]
fn relationship_hyperlinks_encode_unicode_and_ref_errors_and_preserve_external_targets() {
    let t = Temp::new();
    let path = t.0.join("links.xlsx");
    let mut d = book();
    formats::save(&mut d, &path).unwrap();
    let part = ss(&d)[1].source_part.clone().unwrap();
    let (dir, file) = part.rsplit_once('/').unwrap();
    let rels = format!("{dir}/_rels/{file}.rels");
    let mut p = Package::read(&path).unwrap();
    let mut sheet = p.get(&part).unwrap();
    sheet.set(
        "xmlns:r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    let mut links = sheet.new_child("hyperlinks");
    links.push(
        sheet
            .new_child("hyperlink")
            .with("ref", "C1")
            .with("r:id", "Internal"),
    );
    links.push(
        sheet
            .new_child("hyperlink")
            .with("ref", "C2")
            .with("location", "Old!C7").with("r:id", "External"),
    );
    sheet.push(links);
    p.put(&part, &sheet);
    p.parts.insert(rels.clone(), br##"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="Internal" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="#%4Fld!A1"/><Relationship Id="External" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/report#Old!A1" TargetMode="External"/></Relationships>"##.to_vec());
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sheet_rename::apply(&mut d, 0, "売上 % # + 😀").unwrap();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let pkg = Package::read(&path).unwrap();
        let saved = pkg.get(&part).unwrap();
        let external = saved.child("hyperlinks").unwrap().elements()
            .find(|link| link.attr("r:id") == Some("External")).unwrap();
        assert_eq!(external.attr("location"), Some("Old!C7"));
        let rel = pkg.get(&rels).unwrap();
        let internal = rel
            .elements()
            .find(|r| r.attr("Id") == Some("Internal"))
            .unwrap();
        assert_eq!(
            internal.attr("Target"),
            Some("#'%E5%A3%B2%E4%B8%8A%20%25%20%23%20+%20%F0%9F%98%80'!A1")
        );
        assert_eq!(
            rel.elements()
                .find(|r| r.attr("Id") == Some("External"))
                .unwrap()
                .attr("Target"),
            Some("https://example.org/report#Old!A1")
        );
        d = formats::open(&path).unwrap();
    }
    // Decoding is required again when the already-escaped target is renamed.
    sheet_rename::apply(&mut d, 0, "Final").unwrap();
    formats::save(&mut d, &path).unwrap();
    assert_eq!(
        Package::read(&path)
            .unwrap()
            .get(&rels)
            .unwrap()
            .elements()
            .find(|r| r.attr("Id") == Some("Internal"))
            .unwrap()
            .attr("Target"),
        Some("#'Final'!A1")
    );
    wxele::sheet_delete::apply(&mut d, 0).unwrap();
    formats::save(&mut d, &path).unwrap();
    let pkg = Package::read(&path).unwrap();
    let rel = pkg.get(&rels).unwrap();
    assert_eq!(
        rel.elements()
            .find(|r| r.attr("Id") == Some("Internal"))
            .unwrap()
            .attr("Target"),
        Some("#%23REF!")
    );
    let sheet = pkg.get(ss(&d)[0].source_part.as_deref().unwrap()).unwrap();
    let c = sheet
        .child("sheetData")
        .unwrap()
        .elements()
        .flat_map(|r| r.elements())
        .find(|c| c.attr("r") == Some("A1"))
        .unwrap();
    assert_eq!(c.attr("t"), Some("e"));
    assert_eq!(c.child("v").unwrap().text(), "#REF!");
}
