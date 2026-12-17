use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Node, Package},
    model::*,
    sheet_delete,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-delete-{}-{}",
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
    sm(&mut d)[0].name = "Summary".into();
    sm(&mut d).push(Sheet::new("Data"));
    sm(&mut d).push(Sheet::new("Keep"));
    for (i, a, v) in [
        (0, "A1", "=SUM(Data!A1:A2)"),
        (0, "A2", "=\"Data!A1\""),
        (0, "B1", "10"),
        (0, "B2", "20"),
        (1, "A1", "7"),
        (1, "A2", "11"),
        (1, "B1", "3"),
        (1, "B2", "5"),
        (2, "A1", "keep"),
    ] {
        put(&mut d, i, a, v);
    }
    d.recalculate();
    d
}
fn chart() -> Chart {
    serde_json::from_value(serde_json::json!({"title":"Chart","kind":"棒","range":"A1:B2"}))
        .unwrap()
}
fn replace_chart_refs(root: &mut Element) {
    if root.local() == "f" {
        root.children = vec![Node::Text("Data!$A$1:$A$2".into())];
    }
    for e in root.elements_mut() {
        replace_chart_refs(e);
    }
}
#[test]
fn basic_deletion_invalidates_whole_ranges_but_preserves_literals_and_external_refs() {
    let t = Temp::new();
    let p = t.0.join("deleted.xls");
    let mut d = book();
    put(&mut d, 0, "A3", "=Data!$A$1+2");
    let info = sheet_delete::apply(&mut d, 1).unwrap();
    assert_eq!(info.name, "Data");
    assert_eq!(ss(&d).len(), 2);
    assert!(d.package.is_none());
    assert_eq!(ss(&d)[0].cells["A1"].input, "=SUM(#REF!)");
    assert_eq!(ss(&d)[0].cells["A1"].value, "#REF!");
    assert_eq!(ss(&d)[0].cells["A3"].input, "=#REF!+2");
    assert_eq!(ss(&d)[0].cells["A2"].value, "Data!A1");
    formats::save(&mut d, &p).unwrap();
    let rd = formats::open(&p).unwrap();
    assert_eq!(ss(&rd)[0].cells["A1"].value, "#REF!");
    assert_eq!(ss(&rd)[1].name, "Keep");
}
#[test]
fn package_cleanup_keeps_shared_and_foreign_parts_and_remaps_names_views() {
    let t = Temp::new();
    let p = t.0.join("parts.xlsx");
    let mut d = book();
    sm(&mut d)[1].charts.push(chart());
    formats::save(&mut d, &p).unwrap();
    let target = ss(&d)[1].source_part.clone().unwrap();
    let keep = ss(&d)[2].source_part.clone().unwrap();
    let owned_chart = ss(&d)[1].charts[0].source_part.clone().unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let mut wb = pkg.get("xl/workbook.xml").unwrap();
    let mut names = wb.new_child("definedNames");
    names.push(
        wb.value_child("definedName", "Data!$A$1:$A$2")
            .with("name", "GlobalData"),
    );
    names.push(
        wb.value_child("definedName", "7")
            .with("name", "GoneLocal")
            .with("localSheetId", " 01 "),
    );
    names.push(
        wb.value_child("definedName", "A1")
            .with("name", "KeepLocal")
            .with("localSheetId", " 02 "),
    );
    wb.remove("definedNames");
    wb.push(names);
    let mut views = wb.new_child("bookViews");
    views.push(
        wb.new_child("workbookView")
            .with("activeTab", "2")
            .with("firstSheet", "1"),
    );
    wb.children.insert(0, Node::Element(views));
    pkg.put("xl/workbook.xml", &wb);
    let relpath = |part: &str| {
        let (dir, file) = part.rsplit_once('/').unwrap();
        format!("{dir}/_rels/{file}.rels")
    };
    let relation = |id: &str, target: &str| {
        Element::new("Relationship")
            .with("Id", id)
            .with("Type", "urn:wxele:test/asset")
            .with("Target", target)
    };
    let mut r = pkg.get(&relpath(&target)).unwrap();
    r.push(relation("ownedAsset", "../custom/owned.xml"));
    pkg.put(&relpath(&target), &r);
    pkg.parts
        .insert("xl/custom/owned.xml".into(), b"<asset/>".to_vec());
    pkg.parts.insert("xl/custom/_rels/owned.xml.rels".into(),b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"shared\" Type=\"urn:test\" Target=\"../media/shared.bin\"/><Relationship Id=\"private\" Type=\"urn:test\" Target=\"private.bin\"/></Relationships>".to_vec());
    pkg.parts
        .insert("xl/media/shared.bin".into(), b"shared".to_vec());
    pkg.parts
        .insert("xl/custom/private.bin".into(), b"private".to_vec());
    let mut r = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    r.push(relation("liveShared", "../media/shared.bin"));
    pkg.put(&relpath(&keep), &r);
    let foreign = b"<f xmlns=\"urn:foreign\">Data!A1</f>".to_vec();
    pkg.parts.insert("xl/foreign.xml".into(), foreign.clone());
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    sheet_delete::apply(&mut d, 1).unwrap();
    formats::save(&mut d, &p).unwrap();
    let pkg = Package::read(&p).unwrap();
    for part in [
        &target,
        &owned_chart,
        "xl/custom/owned.xml",
        "xl/custom/_rels/owned.xml.rels",
        "xl/custom/private.bin",
    ] {
        assert!(!pkg.parts.contains_key(part), "{part}");
    }
    assert_eq!(pkg.parts["xl/media/shared.bin"], b"shared");
    assert_eq!(pkg.parts["xl/foreign.xml"], foreign);
    let wb = pkg.get("xl/workbook.xml").unwrap();
    let ns = wb.child("definedNames").unwrap();
    assert!(!ns.elements().any(|e| e.attr("name") == Some("GoneLocal")));
    assert!(
        ns.elements()
            .any(|e| e.attr("name") == Some("GlobalData") && e.text() == "#REF!")
    );
    assert!(
        ns.elements()
            .any(|e| e.attr("name") == Some("KeepLocal") && e.attr("localSheetId") == Some("1"))
    );
    let v = wb
        .child("bookViews")
        .unwrap()
        .child("workbookView")
        .unwrap();
    assert_eq!(v.attr("activeTab"), Some("1"));
    assert_eq!(v.attr("firstSheet"), Some("1"));
    assert_eq!(
        pkg.get(&keep)
            .unwrap()
            .child("sheetViews")
            .unwrap()
            .child("sheetView")
            .unwrap()
            .attr("tabSelected"),
        Some("1")
    );
    let rd = formats::open(&p).unwrap();
    assert_eq!(ss(&rd)[0].cells["A1"].value, "#REF!");
    assert_eq!(ss(&rd)[1].name, "Keep");
}
#[test]
fn surviving_chart_and_conditional_rule_keep_ref_errors_without_stale_cache_values() {
    let t = Temp::new();
    let p = t.0.join("chart.xlsx");
    let mut d = book();
    sm(&mut d)[0].charts.push(chart());
    sm(&mut d)[0].conditional_rules.push(ConditionalRule {
        range: "B1:B2".into(),
        kind: "expression".into(),
        formulas: vec!["Data!A1>0".into()],
        format: DifferentialStyle {
            fill: Some([250, 0, 0]),
            ..Default::default()
        },
        ..Default::default()
    });
    formats::save(&mut d, &p).unwrap();
    let part = ss(&d)[0].charts[0].source_part.clone().unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let mut root = pkg.get(&part).unwrap();
    replace_chart_refs(&mut root);
    pkg.put(&part, &root);
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    sheet_delete::apply(&mut d, 1).unwrap();
    assert_eq!(ss(&d)[0].conditional_rules[0].formulas, vec!["#REF!>0"]);
    assert_ne!(
        ss(&d)[0].display_cell(1, 2).unwrap().style.fill,
        Some([250, 0, 0])
    );
    for _ in 0..2 {
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        assert_eq!(ss(&d)[0].charts.len(), 1);
        let pkg = Package::read(&p).unwrap();
        let root = pkg.get(&part).unwrap();
        let mut fs = vec![];
        root.all("f", &mut fs);
        assert!(fs.iter().all(|e| e.text() == "#REF!"));
        let mut pts = vec![];
        root.all("pt", &mut pts);
        assert!(pts.is_empty());
    }
}
#[test]
fn last_visible_protected_and_invalid_operations_leave_document_unchanged() {
    let mut one = Document::new(Kind::Spreadsheet);
    let before = serde_json::to_string(&one).unwrap();
    assert!(sheet_delete::apply(&mut one, 0).is_err());
    assert_eq!(serde_json::to_string(&one).unwrap(), before);
    for protection in [false, true] {
        let t = Temp::new();
        let p = t.0.join("guard.xlsx");
        let mut d = book();
        formats::save(&mut d, &p).unwrap();
        let mut pkg = Package::read(&p).unwrap();
        let mut wb = pkg.get("xl/workbook.xml").unwrap();
        if protection {
            let e = wb
                .new_child("workbookProtection")
                .with("lockStructure", "1");
            wb.children.insert(0, Node::Element(e));
        } else {
            for (i, s) in wb.child_mut("sheets").unwrap().elements_mut().enumerate() {
                if i != 1 {
                    s.set("state", "hidden");
                }
            }
        }
        pkg.put("xl/workbook.xml", &wb);
        pkg.write(&p).unwrap();
        let mut d = formats::open(&p).unwrap();
        let before = serde_json::to_string(&d).unwrap();
        assert!(sheet_delete::apply(&mut d, 1).is_err());
        assert_eq!(serde_json::to_string(&d).unwrap(), before);
    }
    let mut d = book();
    put(&mut d, 0, "A4", "=\"unterminated");
    let before = serde_json::to_string(&d).unwrap();
    assert!(sheet_delete::apply(&mut d, 1).is_err());
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
}

#[test]
fn deleting_a_table_sheet_preserves_lexical_bindings_and_removes_structured_references() {
    let t = Temp::new();
    let path = t.0.join("tables.xlsx");
    let mut d = book();
    put(&mut d, 1, "A1", "Amount");
    put(&mut d, 1, "B1", "Category");
    let formulas = [
        ("C1", "=SUM(DataTable[Amount])", "=SUM(#REF!)"),
        (
            "C2",
            "=LET(DataTable,1,DataTable)",
            "=_xlfn.LET(_xlpm.DataTable,1,_xlpm.DataTable)",
        ),
        (
            "C3",
            "=LET(DataTable,DataTable,DataTable)",
            "=_xlfn.LET(_xlpm.DataTable,#REF!,_xlpm.DataTable)",
        ),
        (
            "C4",
            "=LAMBDA(DataTable,DataTable+1)(3)",
            "=_xlfn.LAMBDA(_xlpm.DataTable,_xlpm.DataTable+1)(3)",
        ),
        (
            "C5",
            "=LET(x,1,SUM(DataTable[Amount])+x)",
            "=LET(x,1,SUM(#REF!)+x)",
        ),
        (
            "C6",
            "=SUM(OtherTable[DataTable])",
            "=SUM(OtherTable[DataTable])",
        ),
    ];
    for (addr, input, _) in formulas {
        put(&mut d, 0, addr, input);
    }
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
    let mut tables = sheet.new_child("tableParts").with("count", "1");
    tables.push(sheet.new_child("tablePart").with("r:id", "Table"));
    sheet.push(tables);
    p.put(&part, &sheet);
    p.parts.insert(rels.clone(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="Table" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#.to_vec());
    p.parts.insert("xl/tables/table1.xml".into(), br#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="DataTable" displayName="DataTable" ref="A1:B2" totalsRowShown="0"><autoFilter ref="A1:B2"/><tableColumns count="2"><tableColumn id="1" name="Amount"/><tableColumn id="2" name="Category"/></tableColumns></table>"#.to_vec());
    let mut types = p.get("[Content_Types].xml").unwrap();
    types.push(
        types
            .new_child("Override")
            .with("PartName", "/xl/tables/table1.xml")
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml",
            ),
    );
    p.put("[Content_Types].xml", &types);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let removed = sheet_delete::apply(&mut d, 1).unwrap();
    assert!(removed.tables.iter().any(|n| n == "DataTable"));
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let pkg = Package::read(&path).unwrap();
        assert!(!pkg.parts.contains_key("xl/tables/table1.xml"));
        assert!(!pkg.parts.contains_key(&rels));
        // XLSX qualifies functions and lexical bindings, but not the table
        // argument in the initializer. Verify the surviving bindings still work.
        d.recalculate();
        assert_eq!(ss(&d)[0].cells["C2"].value, "1");
        assert_eq!(ss(&d)[0].cells["C4"].value, "4");
        for (addr, _, expected) in formulas {
            assert_eq!(ss(&d)[0].cells[addr].input, expected, "{addr}");
        }
        d = formats::open(&path).unwrap();
    }
}
