use calamine::{Reader, SheetVisible};
use std::{
    io::Read,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    layout::{self, TextEngine},
    model::*,
    sheet_visibility,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-visibility-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let p = self.0.canonicalize().unwrap();
        assert!(p.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        let _ = std::fs::remove_dir_all(p);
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
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sm(&mut d);
    s[0].name = "元データ 😀".into();
    s[0].visibility = SheetVisibility::Hidden;
    s.push(Sheet::new("公開用"));
    s.push(Sheet::new("補助"));
    s[2].visibility = SheetVisibility::VeryHidden;
    for (i, text) in [(0, "7"), (1, "='元データ 😀'!A1+'補助'!A1"), (2, "5")] {
        s[i].cells.insert(
            "A1".into(),
            Cell {
                input: text.into(),
                ..Default::default()
            },
        );
        s[i].print.range = "A1:B2".into();
    }
    d.recalculate();
    d
}
#[test]
fn hidden_sheets_are_calculated_but_excluded_from_print_and_pdf_pages() {
    let mut d = book();
    let mut engine = TextEngine::default();
    assert_eq!(ss(&d)[1].cells["A1"].value, "12");
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].label, "公開用");
    sheet_visibility::apply(&mut d, 0, SheetVisibility::Visible).unwrap();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(
        pages.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
        vec!["元データ 😀", "公開用"]
    );
}
#[test]
fn xlsx_and_xls_preserve_all_three_states_and_choose_a_visible_initial_tab() {
    let t = Temp::new();
    let source = book();
    for ext in ["xlsx", "xls"] {
        let path = t.0.join(format!("visibility.{ext}"));
        let mut d = source.clone();
        formats::save(&mut d, &path).unwrap();
        let independent = calamine::open_workbook_auto(&path).unwrap();
        assert_eq!(
            independent
                .sheets_metadata()
                .iter()
                .map(|s| s.visible)
                .collect::<Vec<_>>(),
            vec![
                SheetVisible::Hidden,
                SheetVisible::Visible,
                SheetVisible::VeryHidden
            ]
        );
        let mut d = formats::open(&path).unwrap();
        assert_eq!(
            ss(&d).iter().map(|s| s.visibility).collect::<Vec<_>>(),
            vec![
                SheetVisibility::Hidden,
                SheetVisibility::Visible,
                SheetVisibility::VeryHidden
            ]
        );
        assert_eq!(ss(&d)[1].cells["A1"].value, "12");
        formats::save(&mut d, &path).unwrap();
        if ext == "xlsx" {
            let p = Package::read(&path).unwrap();
            let wb = p.get("xl/workbook.xml").unwrap();
            assert_eq!(
                wb.child("bookViews")
                    .unwrap()
                    .child("workbookView")
                    .unwrap()
                    .attr("activeTab"),
                Some("1")
            );
        } else {
            let mut c = cfb::open(&path).unwrap();
            let mut bytes = vec![];
            c.open_stream("/Workbook")
                .unwrap()
                .read_to_end(&mut bytes)
                .unwrap();
            let mut at = 0;
            let mut states = vec![];
            let mut active = None;
            while at + 4 <= bytes.len() {
                let id = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
                let len = u16::from_le_bytes(bytes[at + 2..at + 4].try_into().unwrap()) as usize;
                let data = &bytes[at + 4..at + 4 + len];
                if id == 0x85 {
                    states.push(data[4] & 3);
                }
                if id == 0x3d {
                    active = Some(u16::from_le_bytes(data[10..12].try_into().unwrap()));
                }
                at += 4 + len;
            }
            assert_eq!(states, vec![1, 0, 2]);
            assert_eq!(active, Some(1));
        }
    }
}
#[test]
fn package_visibility_edits_preserve_pending_charts_foreign_parts_and_view_selection() {
    let t = Temp::new();
    let path = t.0.join("views.xlsx");
    let mut d = book();
    sm(&mut d)[0].charts.push(
        serde_json::from_value(serde_json::json!({"title":"before","kind":"棒","range":"A1:B2"}))
            .unwrap(),
    );
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let foreign = b"<custom xmlns='urn:foreign'>unchanged</custom>".to_vec();
    p.parts.insert("xl/foreign.xml".into(), foreign.clone());
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sm(&mut d)[0].charts[0].title = "保留した変更 😀".into();
    sm(&mut d)[0].charts[0].edits.title = true;
    sheet_visibility::apply(&mut d, 0, SheetVisibility::Visible).unwrap();
    sheet_visibility::apply(&mut d, 1, SheetVisibility::Hidden).unwrap();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let p = Package::read(&path).unwrap();
        assert_eq!(p.parts["xl/foreign.xml"], foreign);
        let wb = p.get("xl/workbook.xml").unwrap();
        assert_eq!(
            wb.child("bookViews")
                .unwrap()
                .child("workbookView")
                .unwrap()
                .attr("activeTab"),
            Some("0")
        );
        let hidden = p.get(ss(&d)[1].source_part.as_deref().unwrap()).unwrap();
        assert!(
            hidden
                .child("sheetViews")
                .unwrap()
                .elements()
                .all(|v| v.attr("tabSelected") != Some("1"))
        );
        assert_eq!(ss(&d)[0].charts[0].title, "保留した変更 😀");
        assert_eq!(ss(&d)[1].cells["A1"].value, "12");
        d = formats::open(&path).unwrap();
    }
}
#[test]
fn last_visible_protection_bad_indices_and_noops_do_not_mutate_the_document() {
    let mut d = book();
    d.dirty = false;
    let before = serde_json::to_vec(&d).unwrap();
    assert!(!sheet_visibility::apply(&mut d, 0, SheetVisibility::Hidden).unwrap());
    assert_eq!(before, serde_json::to_vec(&d).unwrap());
    for (index, state) in [
        (1, SheetVisibility::Hidden),
        (1, SheetVisibility::VeryHidden),
        (9, SheetVisibility::Visible),
    ] {
        assert!(sheet_visibility::apply(&mut d, index, state).is_err());
        assert_eq!(before, serde_json::to_vec(&d).unwrap());
    }
    assert!(wxele::sheet_delete::apply(&mut d, 1).is_err());
    let t = Temp::new();
    let path = t.0.join("protected.xlsx");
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
    assert!(sheet_visibility::apply(&mut d, 0, SheetVisibility::Visible).is_err());
    assert_eq!(before, serde_json::to_vec(&d).unwrap());
}
#[test]
fn older_recovery_defaults_to_visible_and_all_hidden_exports_fail_atomically() {
    let mut old = serde_json::to_value(Sheet::new("old")).unwrap();
    old.as_object_mut().unwrap().remove("visibility");
    let old: Sheet = serde_json::from_value(old).unwrap();
    assert_eq!(old.visibility, SheetVisibility::Visible);
    let t = Temp::new();
    let mut d = book();
    sm(&mut d)[1].visibility = SheetVisibility::Hidden;
    let mut engine = TextEngine::default();
    assert!(layout::pages(&d, &mut engine).is_err());
    for ext in ["xls", "xlsx"] {
        let path = t.0.join(format!("unchanged.{ext}"));
        std::fs::write(&path, b"original").unwrap();
        assert!(formats::save(&mut d, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
    }
}
