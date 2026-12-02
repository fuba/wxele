use calamine::{Data, Reader};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    layout::{self, TextEngine},
    model::*,
    sheet_edit::{self, Action, Axis},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-insert-styles-{}-{}",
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
fn sheet(d: &Document) -> &Sheet {
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    &s[0]
}
fn sheet_mut(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    &mut s[0]
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet_mut(&mut d);
    s.default_column_width = 42.;
    s.default_row_height = 18.;
    s.print.range = "A1:D6".into();
    s.print.fit_width = false;
    s.print.grid = false;
    for r in 1..=4 {
        for c in 1..=3 {
            s.cells.insert(
                address(r, c),
                Cell {
                    input: (r * c).to_string(),
                    style: Style {
                        bold: r == 2,
                        italic: c == 1,
                        fill: Some([180 + r as u8 * 10, 220, 230]),
                        number_format: if c == 2 {
                            "0.00".into()
                        } else {
                            "General".into()
                        },
                        borders: CellBorders {
                            left: Some(CellBorder {
                                style: "thin".into(),
                                color: [30, 50, 70],
                            }),
                            right: Some(CellBorder {
                                style: "thin".into(),
                                color: [30, 50, 70],
                            }),
                            top: Some(CellBorder {
                                style: "thin".into(),
                                color: [30, 50, 70],
                            }),
                            bottom: Some(CellBorder {
                                style: "thin".into(),
                                color: [30, 50, 70],
                            }),
                            ..Default::default()
                        },
                        ..Cell::default().style
                    },
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    d
}
fn compare_save(d: &mut Document, t: &Temp, name: &str) {
    let mut engine = TextEngine::default();
    let pages = layout::pages(d, &mut engine).unwrap();
    let want: Vec<_> = pages.iter().map(|p| engine.raster(p, 1.)).collect();
    let path = t.0.join(format!("{name}.xlsx"));
    formats::save(d, &path).unwrap();
    *d = formats::open(&path).unwrap();
    let pages = layout::pages(d, &mut engine).unwrap();
    assert_eq!(pages.len(), want.len());
    for (p, w) in pages.iter().zip(want) {
        assert_eq!(engine.raster(p, 1.), w);
    }
}
#[test]
fn inserted_rows_and_columns_inherit_cell_formats_without_values_or_conditional_overlays() {
    let t = Temp::new();
    let mut d = book();
    let donor = sheet(&d).cells["B2"].style.clone();
    sheet_mut(&mut d).conditional_rules.push(ConditionalRule {
        range: "A2:C4".into(),
        kind: "expression".into(),
        formulas: vec!["TRUE".into()],
        format: DifferentialStyle {
            fill: Some([255, 80, 80]),
            ..Default::default()
        },
        ..Default::default()
    });
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 2).unwrap();
    for r in 3..=4 {
        let cell = &sheet(&d).cells[&address(r, 2)];
        assert_eq!(cell.style, donor);
        assert!(cell.input.is_empty() && cell.value.is_empty());
        assert!(cell.source_address.is_none() && cell.original_input.is_none());
        assert_eq!(
            sheet(&d).display_cell(r, 2).unwrap().style.fill,
            Some([255, 80, 80])
        );
    }
    assert_eq!(sheet(&d).cells["B5"].input, "6");
    compare_save(&mut d, &t, "rows");
    let donors: Vec<_> = (1..=6)
        .map(|r| sheet(&d).cells[&address(r, 1)].style.clone())
        .collect();
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 2).unwrap();
    for r in 1..=6 {
        for c in 2..=3 {
            assert_eq!(
                sheet(&d).cells[&address(r, c)].style,
                donors[(r - 1) as usize]
            );
            assert!(sheet(&d).cells[&address(r, c)].input.is_empty());
        }
    }
    assert_eq!(sheet(&d).cells["D5"].input, "6");
    compare_save(&mut d, &t, "columns");
}
#[test]
fn inherited_xf_properties_survive_but_cell_identity_attributes_are_not_duplicated() {
    let t = Temp::new();
    let path = t.0.join("source.xlsx");
    let mut d = book();
    sheet_mut(&mut d).cells.get_mut("A2").unwrap().input = "=1+2".into();
    sheet_mut(&mut d).cells.get_mut("B2").unwrap().input = "=A2*2".into();
    formats::save(&mut d, &path).unwrap();
    let part = sheet(&d).source_part.clone().unwrap();
    let donor_style = sheet(&d).cells["A2"]
        .source_style
        .as_ref()
        .unwrap()
        .parse::<usize>()
        .unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut styles = p.get("xl/styles.xml").unwrap();
    styles
        .child_mut("cellXfs")
        .unwrap()
        .elements_mut()
        .nth(donor_style)
        .unwrap()
        .set("preserved-xf", "donor");
    p.put("xl/styles.xml", &styles);
    let mut root = p.get(&part).unwrap();
    for row in root.child_mut("sheetData").unwrap().elements_mut() {
        for cell in row.elements_mut() {
            if matches!(cell.attr("r"), Some("A2" | "A3" | "B2")) {
                cell.set(
                    "cell-identity",
                    cell.attr("r").unwrap().to_string().as_str(),
                );
            }
        }
    }
    p.put(&part, &root);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    let target = t.0.join("inserted.xlsx");
    formats::save(&mut d, &target).unwrap();
    let p = Package::read(&target).unwrap();
    let root = p.get(&part).unwrap();
    let mut cells = vec![];
    root.all("c", &mut cells);
    for addr in ["A3", "B2", "B3"] {
        let cell = cells.iter().find(|c| c.attr("r") == Some(addr)).unwrap();
        assert!(cell.attr("cell-identity").is_none(), "{addr}");
        assert!(
            cell.child("v").is_none() && cell.child("is").is_none() && cell.child("f").is_none()
        );
        let xf = cell.attr("s").unwrap().parse::<usize>().unwrap();
        assert_eq!(
            p.get("xl/styles.xml")
                .unwrap()
                .child("cellXfs")
                .unwrap()
                .elements()
                .nth(xf)
                .unwrap()
                .attr("preserved-xf"),
            Some("donor")
        );
    }
    for (addr, identity) in [("A2", "A2"), ("A4", "A3"), ("C2", "B2")] {
        assert_eq!(
            cells
                .iter()
                .find(|c| c.attr("r") == Some(addr))
                .unwrap()
                .attr("cell-identity"),
            Some(identity)
        );
    }
    let mut independent: calamine::Xlsx<_> = calamine::open_workbook(&target).unwrap();
    let values = independent.worksheet_range_at(0).unwrap().unwrap();
    assert!(matches!(values.get_value((2, 0)), None | Some(Data::Empty)));
    assert!(matches!(values.get_value((1, 1)), None | Some(Data::Empty)));
}
#[test]
fn first_row_and_column_use_the_original_first_band_as_the_format_donor() {
    let mut d = book();
    let donor = sheet(&d).cells["A1"].style.clone();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    assert_eq!(sheet(&d).cells["A1"].style, donor);
    assert!(sheet(&d).cells["A1"].input.is_empty());
    assert_eq!(sheet(&d).cells["A2"].input, "1");
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
    assert_eq!(sheet(&d).cells["A2"].style, donor);
    assert!(sheet(&d).cells["A2"].input.is_empty());
    assert_eq!(sheet(&d).cells["B2"].input, "1");
}
#[test]
fn legacy_insertion_rejects_references_pushed_past_the_sheet_edge() {
    let temp = Temp::new();
    let path = temp.0.join("references.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].name = "元データ".into();
    let mut summary = Sheet::new("集計");
    summary.ensure_cell(1, 1).input = "='元データ'!$IV$1".into();
    summary.ensure_cell(2, 1).input = "='元データ'!$A$65536".into();
    sheets.push(summary);
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let before = serde_json::to_string(&doc).unwrap();

    for (axis, position, address) in [(Axis::Column, 256, "A1"), (Axis::Row, 65_536, "A2")] {
        let error = sheet_edit::apply(&mut doc, 0, axis, Action::Insert, position, 1).unwrap_err();
        assert!(error.contains(&format!("集計!{address}")), "{error}");
        assert!(error.contains("数式参照"), "{error}");
    }
    assert_eq!(serde_json::to_string(&doc).unwrap(), before);

    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 255, 1).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 65_535, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert!(sheets[1].cell(1, 1).unwrap().input.ends_with("!$IU$1"));
    assert!(sheets[1].cell(2, 1).unwrap().input.ends_with("!$A$65535"));
}

#[test]
fn legacy_insertion_preserves_cells_at_the_last_row_and_column() {
    let temp = Temp::new();
    let path = temp.0.join("sheet.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let cell = sheet_mut(&mut doc).ensure_cell(65_535, 255);
    cell.input = "東京".into();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("とうきょう".into());
    cell.show_phonetic = true;
    cell.style.bold = true;
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 65_535, 1).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 255, 1).unwrap();
    let snapshot = serde_json::to_string(&doc).unwrap();
    for (axis, last) in [(Axis::Row, 65_536), (Axis::Column, 256)] {
        let error = sheet_edit::apply(&mut doc, 0, axis, Action::Insert, last, 1).unwrap_err();
        assert!(error.contains("末尾のセル"), "{error}");
        assert!(sheet_edit::apply(&mut doc, 0, axis, Action::Delete, last + 1, 1).is_err());
    }
    assert_eq!(serde_json::to_string(&doc).unwrap(), snapshot);

    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let cell = sheet(&reopened).cell(65_536, 256).unwrap();
    assert_eq!(cell.input, "東京");
    assert_eq!(cell.phonetic_text.as_deref(), Some("とうきょう"));
    assert!(cell.style.bold);
}

#[test]
fn inherited_blanks_survive_legacy_xls_as_blank_records_with_formats() {
    let t = Temp::new();
    let path = t.0.join("legacy.xls");
    let mut d = book();
    sheet_mut(&mut d).print.range.clear();
    formats::save(&mut d, &path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let donor = sheet(&d).cells["B2"].style.clone();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    formats::save(&mut d, &path).unwrap();
    let d = formats::open(&path).unwrap();
    assert_eq!(sheet(&d).cells["B3"].style, donor);
    assert!(sheet(&d).cells["B3"].input.is_empty());
    let mut independent: calamine::Xls<_> = calamine::open_workbook(&path).unwrap();
    let values = independent.worksheet_range_at(0).unwrap().unwrap();
    assert!(matches!(values.get_value((2, 1)), None | Some(Data::Empty)));
}
#[test]
fn excessive_format_inheritance_is_rejected_atomically() {
    let mut d = book();
    let before = serde_json::to_vec(&d).unwrap();
    assert!(sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 400_000).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
}

#[test]
fn explicit_cell_formats_override_inherited_row_and_column_defaults() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet_mut(&mut d);
    s.print.range = "A1:F5".into();
    s.print.fit_width = false;
    s.row_styles.insert(
        2,
        Style {
            fill: Some([250, 210, 120]),
            ..Cell::default().style
        },
    );
    s.column_styles.insert(
        5,
        Style {
            fill: Some([200, 160, 250]),
            ..Cell::default().style
        },
    );
    s.cells.insert(
        "A2".into(),
        Cell {
            input: "5".into(),
            style: Style {
                fill: Some([160, 240, 180]),
                ..Cell::default().style
            },
            ..Default::default()
        },
    );
    s.cells.insert(
        "C2".into(),
        Cell {
            input: "7".into(),
            ..Default::default()
        },
    );
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    assert_eq!(
        sheet(&d).display_cell(3, 1).unwrap().style.fill,
        Some([160, 240, 180])
    );
    assert_eq!(sheet(&d).display_cell(3, 3).unwrap().style.fill, None);
    assert_eq!(
        sheet(&d).display_cell(3, 4).unwrap().style.fill,
        Some([250, 210, 120])
    );
    assert_eq!(
        sheet(&d).display_cell(3, 5).unwrap().style.fill,
        Some([250, 210, 120])
    );
    compare_save(&mut d, &t, "defaults");
    assert_eq!(sheet(&d).display_cell(3, 3).unwrap().style.fill, None);
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 6, 1).unwrap();
    assert_eq!(
        sheet(&d).display_cell(1, 6).unwrap().style.fill,
        Some([200, 160, 250])
    );
    assert_eq!(
        sheet(&d).display_cell(3, 6).unwrap().style.fill,
        Some([250, 210, 120])
    );
    compare_save(&mut d, &t, "column-defaults");
}
#[test]
fn blank_cells_and_explicit_empty_strings_remain_distinct_in_xls_and_xlsx() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet_mut(&mut d);
    s.cells.insert(
        "A1".into(),
        Cell {
            style: Style {
                fill: Some([180, 220, 250]),
                ..Cell::default().style
            },
            ..Default::default()
        },
    );
    s.cells.insert(
        "A2".into(),
        Cell {
            input: "'".into(),
            ..Default::default()
        },
    );
    for ext in ["xls", "xlsx"] {
        let path = t.0.join(format!("empty.{ext}"));
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        assert_eq!(sheet(&d).cells["A1"].input, "");
        assert_eq!(sheet(&d).cells["A2"].input, "'");
        assert_eq!(sheet(&d).cells["A1"].value_type, 0);
        assert_eq!(sheet(&d).cells["A2"].value_type, 2);
        let mut independent = calamine::open_workbook_auto(&path).unwrap();
        let range = independent.worksheet_range_at(0).unwrap().unwrap();
        assert!(matches!(range.get_value((0, 0)), None | Some(Data::Empty)));
        assert!(matches!(range.get_value((1,0)),Some(Data::String(text))if text.is_empty()));
    }
    sheet_mut(&mut d).cells.insert(
        "B1".into(),
        Cell {
            input: "=COUNTA(A1:A2)".into(),
            ..Default::default()
        },
    );
    sheet_mut(&mut d).cells.insert(
        "B2".into(),
        Cell {
            input: "=COUNTBLANK(A1:A2)".into(),
            ..Default::default()
        },
    );
    d.recalculate();
    assert_eq!(sheet(&d).cells["B1"].value, "1");
    assert_eq!(sheet(&d).cells["B2"].value, "2");
    compare_save(&mut d, &t, "count-empty");
    assert_eq!(sheet(&d).cells["B1"].value, "1");
    assert_eq!(sheet(&d).cells["B2"].value, "2");
}
#[test]
fn inserted_formatted_blanks_allow_text_overflow_but_empty_text_values_block_it() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sheet_mut(&mut d);
    s.default_column_width = 30.;
    s.default_row_height = 24.;
    s.print.range = "A1:C2".into();
    s.print.grid = false;
    s.print.fit_width = false;
    s.print.margins = Some(PageMargins {
        left: 36.,
        right: 36.,
        top: 36.,
        bottom: 36.,
        header: 0.,
        footer: 0.,
    });
    s.cells.insert(
        "A1".into(),
        Cell {
            input: "ABCDEFGHIJKLMNOPQRSTUVWXYZ".into(),
            style: Style {
                size: 14.,
                ..Cell::default().style
            },
            ..Default::default()
        },
    );
    s.cells.insert(
        "B1".into(),
        Cell {
            input: "停止".into(),
            ..Default::default()
        },
    );
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    assert_eq!(sheet(&d).cells["B1"].value_type, 0);
    let ink = |d: &Document| {
        let mut engine = TextEngine::default();
        let pages = layout::pages(d, &mut engine).unwrap();
        let (w, _, rgba) = engine.raster(&pages[0], 1.);
        let mut count = 0;
        for y in 38..59 {
            for x in 67..95 {
                let i = ((y * w + x) * 4) as usize;
                if rgba[i..i + 3].iter().all(|c| *c < 200) {
                    count += 1;
                }
            }
        }
        count
    };
    assert!(ink(&d) > 0);
    compare_save(&mut d, &t, "overflow-insert");
    assert!(ink(&d) > 0);
    sheet_mut(&mut d).cells.get_mut("B1").unwrap().input = "'".into();
    d.recalculate();
    assert_eq!(sheet(&d).cells["B1"].value_type, 2);
    assert_eq!(ink(&d), 0);
    compare_save(&mut d, &t, "overflow-empty-text");
    assert_eq!(ink(&d), 0);
}
