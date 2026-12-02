use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    layout::{self, TextEngine},
    model::*,
    sheet_order,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "wxele-order-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let target = self.0.canonicalize().unwrap();
        assert!(target.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        let _ = std::fs::remove_dir_all(target);
    }
}
fn sheets(d: &Document) -> &Vec<Sheet> {
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    ss
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].name = "日本語 😀".into();
    ss.push(Sheet::new("中文 한국어"));
    ss.push(Sheet::new("Tiếng Việt"));
    for (i, s) in ss.iter_mut().enumerate() {
        s.cells.insert(
            "A1".into(),
            Cell {
                input: (i + 7).to_string(),
                ..Default::default()
            },
        );
        s.print.range = "A1:B2".into();
        s.print.repeat_rows = "1:1".into();
        s.cells.get_mut("A1").unwrap().style.bold = i == 0;
    }
    ss[1].cells.insert(
        "B2".into(),
        Cell {
            input: "='日本語 😀'!$A$1+2".into(),
            ..Default::default()
        },
    );
    d.recalculate();
    d
}
fn names(d: &Document) -> Vec<&str> {
    sheets(d).iter().map(|s| s.name.as_str()).collect()
}
#[test]
fn memory_move_preserves_sheet_contents_references_and_legacy_print_names() {
    let t = Temp::new();
    let path = t.0.join("order.xls");
    let mut d = book();
    assert!(sheet_order::apply(&mut d, 0, 2).unwrap());
    assert_eq!(names(&d), vec!["中文 한국어", "Tiếng Việt", "日本語 😀"]);
    assert!(d.package.is_none());
    assert_eq!(sheets(&d)[0].cells["B2"].value, "9");
    assert!(sheets(&d)[2].cells["A1"].style.bold);
    formats::save(&mut d, &path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert_eq!(names(&d), vec!["中文 한국어", "Tiếng Việt", "日本語 😀"]);
    assert_eq!(sheets(&d)[0].cells["B2"].value, "9");
    for s in sheets(&d) {
        assert_eq!(s.print.range, "A1:B2");
        assert_eq!(s.print.repeat_rows, "1:1");
    }
    sheet_order::apply(&mut d, 2, 0).unwrap();
    formats::save(&mut d, &path).unwrap();
    assert_eq!(
        names(&formats::open(&path).unwrap()),
        vec!["日本語 😀", "中文 한국어", "Tiếng Việt"]
    );
}
#[test]
fn package_order_remaps_local_names_and_view_indices_without_changing_identities() {
    let t = Temp::new();
    let path = t.0.join("order.xlsx");
    let mut d = book();
    formats::save(&mut d, &path).unwrap();
    let original_parts = sheets(&d)
        .iter()
        .map(|s| s.source_part.clone().unwrap())
        .collect::<Vec<_>>();
    let mut p = Package::read(&path).unwrap();
    let mut wb = p.get("xl/workbook.xml").unwrap();
    wb.set("xmlns:x", "urn:order-test");
    for (i, s) in wb.child_mut("sheets").unwrap().elements_mut().enumerate() {
        s.set("sheetId", &(10 + i * 7).to_string());
        s.set("x:identity", &format!("old-{i}"));
    }
    let local = wb.child_mut("definedNames").unwrap();
    for i in 0..3 {
        local.push(
            local
                .value_child("definedName", "42")
                .with("name", &format!("Local{i}"))
                .with("localSheetId", &format!(" {i:02} ")),
        );
    }
    let mut views = wb.new_child("bookViews");
    views.push(
        wb.new_child("workbookView")
            .with("activeTab", "1")
            .with("firstSheet", "2"),
    );
    views.push(wb.new_child("workbookView"));
    let slot = wb
        .children
        .iter()
        .position(|n| matches!(n,formats::Node::Element(e) if e.local()=="sheets"))
        .unwrap();
    wb.children.insert(slot, formats::Node::Element(views));
    p.put("xl/workbook.xml", &wb);
    let foreign = b"<foreign xmlns='urn:custom'>keep bytes</foreign>".to_vec();
    p.parts.insert("xl/foreign.xml".into(), foreign.clone());
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sheet_order::apply(&mut d, 0, 2).unwrap();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let pkg = Package::read(&path).unwrap();
        let wb = pkg.get("xl/workbook.xml").unwrap();
        assert_eq!(pkg.parts["xl/foreign.xml"], foreign);
        assert_eq!(
            wb.child("sheets")
                .unwrap()
                .elements()
                .map(|s| s.attr("sheetId").unwrap())
                .collect::<Vec<_>>(),
            vec!["17", "24", "10"]
        );
        assert_eq!(
            wb.child("sheets")
                .unwrap()
                .elements()
                .map(|s| s.attr("x:identity").unwrap())
                .collect::<Vec<_>>(),
            vec!["old-1", "old-2", "old-0"]
        );
        for (i, mapped) in [(0, "2"), (1, "0"), (2, "1")] {
            assert_eq!(
                wb.child("definedNames")
                    .unwrap()
                    .elements()
                    .find(|n| n.attr("name") == Some(format!("Local{i}").as_str()))
                    .unwrap()
                    .attr("localSheetId"),
                Some(mapped)
            );
        }
        let views = wb
            .child("bookViews")
            .unwrap()
            .elements()
            .collect::<Vec<_>>();
        assert_eq!(views[0].attr("activeTab"), Some("0"));
        assert_eq!(views[0].attr("firstSheet"), Some("1"));
        assert_eq!(views[1].attr("activeTab"), Some("2"));
        assert_eq!(views[1].attr("firstSheet"), Some("2"));
        assert_eq!(
            sheets(&d)
                .iter()
                .map(|s| s.source_part.as_deref().unwrap())
                .collect::<Vec<_>>(),
            vec![
                original_parts[1].as_str(),
                original_parts[2].as_str(),
                original_parts[0].as_str()
            ]
        );
        assert_eq!(sheets(&d)[0].cells["B2"].value, "9");
        d = formats::open(&path).unwrap();
    }
}
#[test]
fn invalid_and_protected_moves_are_atomic_and_identity_move_is_clean() {
    let mut d = book();
    d.dirty = false;
    let before = serde_json::to_vec(&d).unwrap();
    assert!(!sheet_order::apply(&mut d, 1, 1).unwrap());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    for (from, to) in [(3, 0), (0, 3), (usize::MAX, 1)] {
        assert!(sheet_order::apply(&mut d, from, to).is_err());
        assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    }
    let t = Temp::new();
    let path = t.0.join("locked.xlsx");
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut wb = p.get("xl/workbook.xml").unwrap();
    wb.push(
        wb.new_child("workbookProtection")
            .with("lockStructure", "1"),
    );
    p.put("xl/workbook.xml", &wb);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let before = serde_json::to_vec(&d).unwrap();
    assert!(sheet_order::apply(&mut d, 0, 2).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    wb.child_mut("workbookProtection")
        .unwrap()
        .set("lockStructure", "0");
    wb.child_mut("definedNames").unwrap().push(
        formats::Element::new("definedName")
            .with(
                "xmlns",
                "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
            )
            .with("name", "Broken")
            .with("localSheetId", "99"),
    );
    p.put("xl/workbook.xml", &wb);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let before = serde_json::to_vec(&d).unwrap();
    assert!(sheet_order::apply(&mut d, 2, 0).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
}
#[test]
fn common_print_layout_follows_the_new_sheet_order() {
    let mut d = book();
    let mut engine = TextEngine::default();
    let before = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(before.len(), 3);
    sheet_order::apply(&mut d, 2, 0).unwrap();
    let after = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].label, before[2].label);
    assert_eq!(after[1].label, before[0].label);
    assert_eq!(after[2].label, before[1].label);
}

#[test]
fn absent_book_views_and_pending_chart_edits_follow_sheet_identity() {
    let t = Temp::new();
    let path = t.0.join("chart.xlsx");
    let mut d = book();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].charts.push(
        serde_json::from_value(serde_json::json!({"title":"Before","kind":"棒","range":"A1:B2"}))
            .unwrap(),
    );
    formats::save(&mut d, &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let mut wb = pkg.get("xl/workbook.xml").unwrap();
    wb.remove("bookViews");
    pkg.put("xl/workbook.xml", &wb);
    pkg.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let part = ss[0].charts[0].source_part.clone();
    ss[0].charts[0].title = "保留した編集 😀".into();
    ss[0].charts[0].edits.title = true;
    sheet_order::apply(&mut d, 0, 2).unwrap();
    formats::save(&mut d, &path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert_eq!(sheets(&d)[2].charts[0].title, "保留した編集 😀");
    assert_eq!(sheets(&d)[2].charts[0].source_part, part);
    let pkg = Package::read(&path).unwrap();
    let wb = pkg.get("xl/workbook.xml").unwrap();
    let view = wb
        .child("bookViews")
        .unwrap()
        .child("workbookView")
        .unwrap();
    assert_eq!(view.attr("activeTab"), Some("2"));
    assert_eq!(view.attr("firstSheet"), Some("2"));
    sheet_order::apply(&mut d, 2, 0).unwrap();
    formats::save(&mut d, &path).unwrap();
    assert_eq!(
        sheets(&formats::open(&path).unwrap())[0].charts[0].title,
        "保留した編集 😀"
    );
}
