use wxele::{
    model::{
        Cell, ConditionalRule, Content, DifferentialStyle, Document, Kind, Sheet, Style, address,
    },
    sheet_clipboard::sorting::{Options, apply},
};
fn book() -> Document {
    Document::new(Kind::Spreadsheet)
}
fn s(d: &Document) -> &Sheet {
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    &ss[0]
}
fn sm(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    &mut ss[0]
}
fn put(d: &mut Document, a: &str, v: &str) {
    sm(d).cells.insert(
        a.into(),
        Cell {
            input: v.into(),
            ..Default::default()
        },
    );
}
fn options() -> Options {
    Options {
        column: 1,
        ascending: true,
        header: false,
    }
}
#[test]
fn sort_formula_results_preserves_header_styles_and_relative_references() {
    let mut d = book();
    for (a, v) in [
        ("A1", "見出し"),
        ("A2", "=3*2"),
        ("B2", "=A2+$A$5"),
        ("A3", "2"),
        ("B3", "=A3+$A$5"),
        ("A4", "2"),
        ("B4", "同じ値の2行目"),
        ("A5", "10"),
        ("D2", "=B2"),
    ] {
        put(&mut d, a, v);
    }
    sm(&mut d).cells.get_mut("B2").unwrap().style.bold = true;
    assert!(
        apply(
            &mut d,
            0,
            (1, 1, 4, 2),
            Options {
                header: true,
                ..options()
            }
        )
        .unwrap()
    );
    assert_eq!(s(&d).cells["A1"].input, "見出し");
    assert_eq!(s(&d).cells["A2"].input, "2");
    assert_eq!(s(&d).cells["B2"].input, "=A2+$A$5");
    assert_eq!(s(&d).cells["B3"].input, "同じ値の2行目");
    assert_eq!(s(&d).cells["A4"].input, "=3*2");
    assert_eq!(s(&d).cells["B4"].input, "=A4+$A$5");
    assert!(s(&d).cells["B4"].style.bold);
    assert_eq!(s(&d).cells["D2"].input, "=B2");
    assert!(
        !apply(
            &mut d,
            0,
            (1, 1, 4, 2),
            Options {
                header: true,
                ..options()
            }
        )
        .unwrap()
    );
}
#[test]
fn typed_order_and_blanks_last_in_both_directions() {
    let mut d = book();
    for (i, v) in ["😀", "TRUE", "=1/0", "'5", "3", "", "2", "abc", "ABC"]
        .into_iter()
        .enumerate()
    {
        put(&mut d, &address(i as u32 + 1, 1), v);
        put(&mut d, &address(i as u32 + 1, 2), &(i + 1).to_string());
    }
    apply(&mut d, 0, (1, 1, 9, 2), options()).unwrap();
    assert_eq!(s(&d).cells["A1"].input, "2");
    assert_eq!(s(&d).cells["A2"].input, "3");
    assert_eq!(s(&d).cells["A3"].input, "'5");
    assert_eq!(s(&d).cells["A4"].input, "abc");
    assert_eq!(s(&d).cells["A5"].input, "ABC");
    assert_eq!(s(&d).cells["A9"].input, "");
    apply(
        &mut d,
        0,
        (1, 1, 9, 2),
        Options {
            ascending: false,
            ..options()
        },
    )
    .unwrap();
    assert_eq!(s(&d).cells["A1"].input, "=1/0");
    assert_eq!(s(&d).cells["A2"].input, "TRUE");
    assert_eq!(s(&d).cells["A9"].input, "");
}
#[test]
fn key_column_and_row_inherited_formats_move_without_row_dimensions() {
    let mut d = book();
    put(&mut d, "A1", "first");
    put(&mut d, "B1", "2");
    put(&mut d, "A2", "second");
    put(&mut d, "B2", "1");
    sm(&mut d).row_styles.insert(
        1,
        Style {
            italic: true,
            ..Default::default()
        },
    );
    sm(&mut d).heights.insert(1, 40.);
    apply(
        &mut d,
        0,
        (1, 1, 2, 3),
        Options {
            column: 2,
            ..options()
        },
    )
    .unwrap();
    assert_eq!(s(&d).cells["A1"].input, "second");
    assert!(s(&d).cells["C2"].style.italic);
    assert!(!s(&d).cells["C1"].style.italic);
    assert_eq!(s(&d).heights[&1], 40.);
}
#[test]
fn horizontal_merges_and_cf_follow_records_and_outside_parts_stay() {
    let mut d = book();
    put(&mut d, "A1", "2");
    put(&mut d, "A2", "1");
    sm(&mut d).merges = vec!["B1:C1".into(), "F5:G6".into()];
    sm(&mut d).conditional_rules.push(ConditionalRule {
        range: "A1:C1 E5:F6".into(),
        kind: "expression".into(),
        formulas: vec!["A1>0".into()],
        priority: 1,
        format: DifferentialStyle {
            fill: Some([200, 0, 0]),
            ..Default::default()
        },
        ..Default::default()
    });
    apply(&mut d, 0, (1, 1, 2, 3), options()).unwrap();
    assert!(s(&d).merges.contains(&"B2:C2".into()));
    assert!(s(&d).merges.contains(&"F5:G6".into()));
    let rules = &s(&d).conditional_rules;
    assert!(
        rules
            .iter()
            .any(|r| r.range == "A2:C2" && r.formulas == vec!["A2>0"])
    );
    assert!(
        rules
            .iter()
            .any(|r| r.range == "E5:F6" && r.formulas == vec!["E5>0"])
    );
    assert_eq!(
        s(&d).display_cell(2, 1).unwrap().style.fill,
        Some([200, 0, 0])
    );
    assert_ne!(
        s(&d).display_cell(1, 1).unwrap().style.fill,
        Some([200, 0, 0])
    );
}
#[test]
fn unsupported_or_invalid_sort_is_atomic() {
    let mut d = book();
    put(&mut d, "A1", "2");
    put(&mut d, "A2", "1");
    sm(&mut d).merges = vec!["B1:B2".into()];
    let before = serde_json::to_string(&d).unwrap();
    assert!(apply(&mut d, 0, (1, 1, 2, 2), options()).is_err());
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
    sm(&mut d).merges.clear();
    put(&mut d, "B1", "=unimplemented_name");
    let before = serde_json::to_string(&d).unwrap();
    assert!(apply(&mut d, 0, (1, 1, 2, 2), options()).is_err());
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
    assert!(
        apply(
            &mut d,
            0,
            (1, 1, 2, 2),
            Options {
                column: 3,
                ..options()
            }
        )
        .is_err()
    );
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
}
#[test]
fn sorting_twice_roundtrips_source_cells_and_cf() {
    let dir = std::env::temp_dir().join(format!("wxele-sort-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sort.xlsx");
    let mut d = book();
    for (a, v) in [
        ("A1", "3"),
        ("B1", "=A1*10"),
        ("A2", "1"),
        ("B2", "=A2*10"),
        ("A3", "2"),
        ("B3", "=A3*10"),
    ] {
        put(&mut d, a, v);
    }
    sm(&mut d).cells.get_mut("B1").unwrap().style.bold = true;
    wxele::formats::save(&mut d, &path).unwrap();
    let mut d = wxele::formats::open(&path).unwrap();
    apply(&mut d, 0, (1, 1, 3, 2), options()).unwrap();
    wxele::formats::save(&mut d, &path).unwrap();
    let mut d = wxele::formats::open(&path).unwrap();
    assert_eq!(s(&d).cells["B3"].input, "=A3*10");
    assert_eq!(s(&d).cells["B3"].value, "30");
    assert!(s(&d).cells["B3"].style.bold);
    apply(
        &mut d,
        0,
        (1, 1, 3, 2),
        Options {
            ascending: false,
            ..options()
        },
    )
    .unwrap();
    wxele::formats::save(&mut d, &path).unwrap();
    let d = wxele::formats::open(&path).unwrap();
    assert!(s(&d).cells["B1"].style.bold);
    assert_eq!(s(&d).cells["B1"].value, "30");
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn raw_identity_and_array_formula_protection() {
    use wxele::formats::{self, Package};
    let dir = std::env::temp_dir().join(format!("wxele-sort-xml-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("source.xlsx");
    let mut d = book();
    put(&mut d, "A1", "2");
    put(&mut d, "A2", "1");
    put(&mut d, "B1", "=A1+1");
    formats::save(&mut d, &path).unwrap();
    let part = s(&d).source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut root = p.get(&part).unwrap();
    for row in root.child_mut("sheetData").unwrap().elements_mut() {
        for cell in row.elements_mut() {
            if cell.attr("r") == Some("B1") {
                cell.set("identity-test", "source-B1");
            }
        }
    }
    p.put(&part, &root);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    apply(&mut d, 0, (1, 1, 2, 2), options()).unwrap();
    formats::save(&mut d, &path).unwrap();
    let p = Package::read(&path).unwrap();
    let root = p.get(&part).unwrap();
    let mut cells = vec![];
    root.all("c", &mut cells);
    assert_eq!(
        cells
            .iter()
            .find(|c| c.attr("r") == Some("B2"))
            .unwrap()
            .attr("identity-test"),
        Some("source-B1")
    );
    let mut p = p;
    let mut root = root;
    for row in root.child_mut("sheetData").unwrap().elements_mut() {
        for cell in row.elements_mut() {
            if let Some(f) = cell.child_mut("f") {
                f.set("t", "array");
                f.set("ref", "B1:B2");
            }
        }
    }
    p.put(&part, &root);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let before = serde_json::to_string(&d).unwrap();
    assert!(
        apply(
            &mut d,
            0,
            (1, 1, 2, 2),
            Options {
                ascending: false,
                ..options()
            }
        )
        .is_err()
    );
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
#[test]
fn signed_zero_keys_are_equal_and_keep_original_order() {
    let mut d = book();
    put(&mut d, "A1", "0");
    put(&mut d, "B1", "first");
    put(&mut d, "A2", "-0");
    put(&mut d, "B2", "second");
    put(&mut d, "A3", "-1");
    apply(&mut d, 0, (1, 1, 3, 2), options()).unwrap();
    assert_eq!(s(&d).cells["B2"].input, "first");
    assert_eq!(s(&d).cells["B3"].input, "second");
    apply(
        &mut d,
        0,
        (1, 1, 3, 2),
        Options {
            ascending: false,
            ..options()
        },
    )
    .unwrap();
    assert_eq!(s(&d).cells["B1"].input, "first");
    assert_eq!(s(&d).cells["B2"].input, "second");
}
