use wxele::{
    model::*,
    sheet_clipboard::{CopyBuffer, parse_text, paste_text},
};
fn sheet(d: &Document) -> &Sheet {
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    &s[0]
}
fn sm(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    &mut s[0]
}
fn book() -> Document {
    Document::new(Kind::Spreadsheet)
}
fn put(d: &mut Document, a: &str, input: &str) {
    sm(d).cells.insert(
        a.into(),
        Cell {
            input: input.into(),
            ..Default::default()
        },
    );
}
#[test]
fn mixed_references_styles_and_overlapping_snapshot() {
    let mut d = book();
    put(&mut d, "B2", "=A1+$A2+A$1+$A$1");
    put(&mut d, "C2", "9");
    sm(&mut d).cells.get_mut("B2").unwrap().style.bold = true;
    d.recalculate();
    let b = CopyBuffer::copy(&d, 0, (2, 2, 2, 3)).unwrap();
    b.paste(&mut d, 0, (3, 3), true).unwrap();
    assert_eq!(sheet(&d).cells["C3"].input, "=B2+$A3+B$1+$A$1");
    assert!(sheet(&d).cells["C3"].style.bold);
    assert_eq!(sheet(&d).cells["D3"].input, "9");
    b.paste(&mut d, 0, (2, 3), true).unwrap();
    assert_eq!(sheet(&d).cells["C2"].input, "=B1+$A2+B$1+$A$1");
    assert_eq!(sheet(&d).cells["D2"].input, "9");
}
#[test]
fn unicode_quoted_tsv_and_marker_ownership() {
    let mut d = book();
    put(&mut d, "A1", "日本語\t中文\nTiếng Việt 😀 \"quoted\"");
    d.recalculate();
    let b = CopyBuffer::copy(&d, 0, (1, 1, 2, 2)).unwrap();
    let html = b.html("nonce");
    assert!(b.matches("nonce", b.text(), Some(&html)));
    assert!(!b.matches("other", b.text(), Some(&html)));
    assert!(!b.matches("nonce", b.text(), None));
    let rows = parse_text(b.text()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0], sheet(&d).cells["A1"].display);
    assert_eq!(parse_text("a\r\n\r\n").unwrap(), vec![vec!["a"], vec![""]]);
    assert_eq!(
        parse_text("\"a\tb\"\t\"c\"\"d\"\n").unwrap(),
        vec![vec!["a\tb", "c\"d"]]
    );
    assert!(parse_text("\"bad").is_err());
    assert!(parse_text("\"bad\"tail").is_err());
}
#[test]
fn failures_are_atomic_and_missing_cells_inherit_destination_format() {
    let mut d = book();
    put(&mut d, "A1", "7");
    sm(&mut d).row_styles.insert(
        2,
        Style {
            bold: true,
            ..Default::default()
        },
    );
    paste_text(&mut d, 0, (2, 2), "3\t4").unwrap();
    assert!(sheet(&d).cells["B2"].style.bold);
    let before = serde_json::to_string(&d).unwrap();
    assert!(paste_text(&mut d, 0, (1048576, 16384), "a\tb").is_err());
    assert!(paste_text(&mut d, 0, (1, 1), &"x\t".repeat(100000)).is_err());
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
}
#[test]
fn pasting_at_legacy_sheet_boundaries_is_atomic() {
    let mut source = book();
    put(&mut source, "A1", "東京");
    let copy = CopyBuffer::copy(&source, 0, (1, 1, 2, 2)).unwrap();
    let mut destination = book();
    destination.path = Some("limits.XLS".into());
    put(&mut destination, "IV65536", "既存");
    let before = serde_json::to_string(&destination).unwrap();

    for position in [(65_536, 255), (65_535, 256)] {
        let error = copy
            .paste(&mut destination, 0, position, false)
            .unwrap_err();
        assert!(error.contains("IV65536"));
        assert!(paste_text(&mut destination, 0, position, "a\tb\nc\td").is_err());
    }
    assert_eq!(serde_json::to_string(&destination).unwrap(), before);
    assert_eq!(
        copy.paste(&mut destination, 0, (65_535, 255), false)
            .unwrap(),
        (65_535, 255, 65_536, 256)
    );
    assert_eq!(sheet(&destination).cell(65_535, 255).unwrap().input, "東京");
    paste_text(&mut destination, 0, (65_536, 256), "京都").unwrap();
    assert_eq!(sheet(&destination).cell(65_536, 256).unwrap().input, "京都");

    destination.path = Some("limits.xlsx".into());
    paste_text(&mut destination, 0, (65_536, 256), "a\tb\nc\td").unwrap();
    assert_eq!(sheet(&destination).cell(65_537, 257).unwrap().input, "d");
}

#[test]
fn legacy_paste_rejects_unrepresentable_formula_references() {
    let mut source = book();
    put(&mut source, "A1", "=B1");
    let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 1)).unwrap();
    let mut destination = book();
    destination.path = Some("references.xls".into());
    put(&mut destination, "IV1", "既存");
    let before = serde_json::to_string(&destination).unwrap();
    let error = copy
        .paste(&mut destination, 0, (1, 256), false)
        .unwrap_err();
    assert!(error.contains("IV1"), "{error}");
    assert!(error.contains("数式参照"), "{error}");
    put(&mut source, "A1", "=SUM(XFD1:XFD2)");
    let wide_reference = CopyBuffer::copy(&source, 0, (1, 1, 1, 1)).unwrap();
    let error = wide_reference
        .paste(&mut destination, 0, (1, 256), false)
        .unwrap_err();
    assert!(
        error.contains("IV1") && error.contains("数式参照"),
        "{error}"
    );
    assert!(paste_text(&mut destination, 0, (1, 1), "上書き\t=A65537").is_err());
    assert_eq!(serde_json::to_string(&destination).unwrap(), before);

    copy.paste(&mut destination, 0, (1, 255), false).unwrap();
    assert_eq!(sheet(&destination).cell(1, 255).unwrap().input, "=IV1");
    paste_text(&mut destination, 0, (2, 1), "=A65536").unwrap();
    assert_eq!(sheet(&destination).cell(2, 1).unwrap().input, "=A65536");
}

#[test]
fn merges_expand_copy_and_partial_destination_is_rejected() {
    let mut d = book();
    put(&mut d, "A1", "merged");
    sm(&mut d).merges = vec!["A1:B2".into()];
    d.recalculate();
    let b = CopyBuffer::copy(&d, 0, (2, 2, 2, 2)).unwrap();
    assert_eq!(b.area, (1, 1, 2, 2));
    b.paste(&mut d, 0, (4, 4), true).unwrap();
    assert!(sheet(&d).merges.contains(&"D4:E5".into()));
    let before = serde_json::to_string(&d).unwrap();
    assert!(b.paste(&mut d, 0, (5, 5), true).is_err());
    assert_eq!(serde_json::to_string(&d).unwrap(), before);
}
#[test]
fn cross_book_local_formulas_shift_but_explicit_links_do_not_silently_retarget() {
    let mut d = book();
    put(&mut d, "B2", "=A1");
    d.recalculate();
    let b = CopyBuffer::copy(&d, 0, (2, 2, 2, 2)).unwrap();
    let mut dest = book();
    b.paste(&mut dest, 0, (3, 3), false).unwrap();
    assert_eq!(sheet(&dest).cells["C3"].input, "=B2");
    let name = sheet(&d).name.clone();
    put(&mut d, "B2", &format!("='{name}'!A1"));
    d.recalculate();
    let b = CopyBuffer::copy(&d, 0, (2, 2, 2, 2)).unwrap();
    let before = serde_json::to_string(&dest).unwrap();
    assert!(b.paste(&mut dest, 0, (3, 3), false).is_err());
    assert_eq!(serde_json::to_string(&dest).unwrap(), before);
}
#[test]
fn out_of_grid_formula_reference_becomes_ref() {
    let mut d = book();
    put(&mut d, "B2", "=A1");
    d.recalculate();
    let b = CopyBuffer::copy(&d, 0, (2, 2, 2, 2)).unwrap();
    b.paste(&mut d, 0, (1, 1), true).unwrap();
    assert_eq!(sheet(&d).cells["A1"].input, "=#REF!");
}
#[test]
fn conditional_rules_clip_rebase_and_replace_only_pasted_area() {
    let mut d = book();
    sm(&mut d).conditional_rules.push(ConditionalRule {
        range: "A1:C5".into(),
        kind: "expression".into(),
        formulas: vec!["A1>0".into()],
        priority: 1,
        format: DifferentialStyle {
            fill: Some([255, 0, 0]),
            ..Default::default()
        },
        ..Default::default()
    });
    let b = CopyBuffer::copy(&d, 0, (2, 2, 3, 3)).unwrap();
    b.paste(&mut d, 0, (4, 2), true).unwrap();
    let rules = &sheet(&d).conditional_rules;
    let added = rules.last().unwrap();
    assert_eq!(added.range, "B4:C5");
    assert_eq!(added.formulas, vec!["B4>0"]);
    assert!(
        rules[..rules.len() - 1]
            .iter()
            .all(|r| !r.range.split_whitespace().any(|a| a == "B4:C5"))
    );
    assert!(added.priority > 1);
}
#[test]
fn copy_replaces_different_xf_with_same_input_and_roundtrips() {
    let dir = std::env::temp_dir().join(format!("wxele-clipboard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("source.xlsx");
    let out = dir.join("copied.xlsx");
    let mut d = book();
    put(&mut d, "A1", "5");
    put(&mut d, "B1", "5");
    sm(&mut d).cells.get_mut("A1").unwrap().style.bold = true;
    wxele::formats::save(&mut d, &path).unwrap();
    let mut d = wxele::formats::open(&path).unwrap();
    let b = CopyBuffer::copy(&d, 0, (1, 1, 1, 1)).unwrap();
    b.paste(&mut d, 0, (1, 2), true).unwrap();
    wxele::formats::save(&mut d, &out).unwrap();
    let mut d = wxele::formats::open(&out).unwrap();
    assert!(sheet(&d).cells["B1"].style.bold);
    // Source-style IDs remain usable after an append-only save of the same book.
    b.paste(&mut d, 0, (2, 2), true).unwrap();
    wxele::formats::save(&mut d, &out).unwrap();
    let d = wxele::formats::open(&out).unwrap();
    assert!(sheet(&d).cells["B2"].style.bold);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(out).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
