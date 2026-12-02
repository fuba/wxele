use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats,
    layout::{self, Draw, TextEngine},
    model::*,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-xls-print-names-{}-{}",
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
fn sm(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    &mut s[0]
}
fn sheet(d: &Document) -> &Sheet {
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    &s[0]
}

#[test]
fn sparse_fixed_print_range_round_trips_in_biff8() {
    let temp = Temp::new();
    let path = temp.0.join("sparse-print.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let target = sm(&mut doc);
    target.default_rows_hidden = true;
    target.print.range = "A1:Q65000".into();
    target.print.fit_width = true;
    target.print.fit_pages = Some([1, 1]);
    for (row, text) in [(1, "First"), (65000, "Last")] {
        target.heights.insert(row, 20.);
        target.ensure_cell(row, 1).input = text.into();
    }
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert_eq!(sheet(&reopened).print.range, "A1:Q65000");
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "FirstLast");
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    sm(&mut d).cells.insert(
        "A1".into(),
        Cell {
            input: "日本語 🦀".into(),
            ..Default::default()
        },
    );
    d
}
fn records(path: &std::path::Path) -> Vec<(u16, Vec<u8>)> {
    let mut c = cfb::open(path).unwrap();
    let mut b = vec![];
    c.open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut b)
        .unwrap();
    let mut out = vec![];
    let mut at = 0;
    while at + 4 <= b.len() {
        let id = u16::from_le_bytes([b[at], b[at + 1]]);
        let n = u16::from_le_bytes([b[at + 2], b[at + 3]]) as usize;
        out.push((id, b[at + 4..at + 4 + n].to_vec()));
        at += n + 4;
    }
    out
}
fn mutate(path: &std::path::Path, action: impl FnOnce(&mut Vec<(u16, Vec<u8>)>)) {
    let mut rs = records(path);
    let global_size = |rs: &[(u16, Vec<u8>)]| {
        rs.iter()
            .take_while(|(id, _)| *id != 0xa)
            .map(|(_, b)| b.len() + 4)
            .sum::<usize>()
            + 4
    };
    let before = global_size(&rs);
    action(&mut rs);
    let delta = global_size(&rs) as i64 - before as i64;
    // Only global records are changed by these fixtures. Repair all absolute
    // worksheet/INDEX pointers; row-local DBCell distances stay unchanged.
    for (id, data) in &mut rs {
        let positions: Vec<usize> = match *id {
            0x85 => vec![0],
            0x20b => (12..data.len()).step_by(4).collect(),
            _ => vec![],
        };
        for at in positions {
            let old = u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
            if old != 0 {
                let new = u32::try_from(i64::from(old) + delta).unwrap();
                data[at..at + 4].copy_from_slice(&new.to_le_bytes());
            }
        }
    }
    let mut b = vec![];
    for (id, data) in rs {
        b.extend(id.to_le_bytes());
        b.extend((data.len() as u16).to_le_bytes());
        b.extend(data);
    }
    let mut c = cfb::open_rw(path).unwrap();
    let mut stream = c.open_stream("/Workbook").unwrap();
    stream.set_len(0).unwrap();
    stream.write_all(&b).unwrap();
}
#[test]
fn builtin_name_payloads_are_absolute_sheet_scoped_and_share_formula_links() {
    let t = Temp::new();
    let p = t.0.join("names.xls");
    let mut d = book();
    sm(&mut d).name = "売上, O'Brien 😀".into();
    sm(&mut d).print.range = "B2:D9,F2:G3".into();
    sm(&mut d).print.repeat_rows = "1:2".into();
    sm(&mut d).print.repeat_columns = "A:B".into();
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    let mut other = Sheet::new("別の基準");
    other.cells.insert(
        "A1".into(),
        Cell {
            input: "3".into(),
            ..Default::default()
        },
    );
    s.push(other);
    sm(&mut d).cells.insert(
        "C3".into(),
        Cell {
            input: "='別の基準'!A1".into(),
            ..Default::default()
        },
    );
    formats::save(&mut d, &p).unwrap();
    let rs = records(&p);
    let names = rs
        .iter()
        .filter(|(id, _)| *id == 0x18)
        .map(|(_, b)| b)
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 2);
    assert_eq!(
        &names[0][..16],
        &[0x20, 0, 0, 1, 23, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 6]
    );
    // Formula used sheet 1 first (XTI 0); this name must refer to sheet 0 (XTI 1).
    assert_eq!(&names[0][16..27], &[0x3b, 1, 0, 1, 0, 8, 0, 1, 0, 3, 0]);
    assert_eq!(names[0].last(), Some(&0x10));
    assert_eq!(&names[1][16..27], &[0x3b, 1, 0, 0, 0, 1, 0, 0, 0, 255, 0]);
    assert_eq!(&names[1][27..38], &[0x3b, 1, 0, 0, 0, 255, 255, 0, 0, 1, 0]);
    for _ in 0..3 {
        let rd = formats::open(&p).unwrap();
        assert_eq!(sheet(&rd).print.range, "B2:D9,F2:G3");
        assert_eq!(sheet(&rd).print.repeat_rows, "1:2");
        assert_eq!(sheet(&rd).print.repeat_columns, "A:B");
        assert_eq!(sheet(&rd).cells["C3"].value, "3");
        d = rd;
        formats::save(&mut d, &p).unwrap();
    }
}
#[test]
fn omitted_count_arguments_keep_the_print_range_through_biff8() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let target = sm(&mut doc);
    target.print.range =
        r#"OFFSET($A$1,0,0,1+COUNT(,TRUE,,)+COUNTA("",,)+COUNT()+COUNTA(),1)"#.into();
    for (row, text) in [(1, "One"), (2, "Two"), (3, "Three"), (4, "Outside")] {
        target.ensure_cell(row, 1).input = text.into();
    }
    let mut engine = TextEngine::default();
    for name in ["source.xlsx", "legacy.xls", "restored.xlsx"] {
        let path = temp.0.join(name);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1, "{name}");
        let text: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "OneTwoThree", "{name}");
        assert!(sheet(&doc).print.range.contains("COUNT("), "{name}");
    }
}

#[test]
fn xls_conversion_keeps_destination_when_dynamic_print_bounds_would_change() {
    let temp = Temp::new();
    let path = temp.0.join("dynamic-bounds.xls");
    let mut doc = book();
    formats::save(&mut doc, &path).unwrap();
    let previous = std::fs::read(&path).unwrap();

    for formula in [
        "OFFSET($A$1,0,0,1+COUNTBLANK($D:$D)/65536,1)",
        "OFFSET($A$1,0,0,1+COLUMNS($1:$1)/256,1)",
        "OFFSET($A$1,0,0,1+ROWS($D:$D)/65536,1)",
    ] {
        let mut converted = book();
        sm(&mut converted).print.range = formula.into();
        let error = formats::save(&mut converted, &path).unwrap_err();
        assert!(
            error.contains("印刷範囲の計算結果が変わります"),
            "{formula}: {error}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), previous);
    }
}

#[test]
fn offset_print_titles_repeat_after_a_page_break() {
    let temp = Temp::new();
    let path = temp.0.join("offset-print-titles.xls");
    let mut doc = book();
    let target = sm(&mut doc);
    target.print.range = "A3:B6".into();
    target.print.repeat_rows = "2:3".into();
    target.print.repeat_columns = "A:A".into();
    target.print.row_breaks = vec![5];
    target.ensure_cell(3, 2).input = "見".into();
    target.ensure_cell(6, 2).input = "末".into();
    formats::save(&mut doc, &path).unwrap();
    mutate(&path, |records| {
        let name = &mut records
            .iter_mut()
            .find(|(id, data)| *id == 0x18 && data.get(15) == Some(&7))
            .unwrap()
            .1;
        let following = name.split_off(27);
        name.extend([
            0x1e, 1, 0, // Row offset
            0x1e, 0, 0, // Column offset
            0x1e, 1, 0, // Height
            0x22, 4, 78, 0, // OFFSET
        ]);
        name.extend(following);
        let count = (name.len() - 16) as u16;
        name[4..6].copy_from_slice(&count.to_le_bytes());
    });
    let mut reopened = formats::open(&path).unwrap();
    assert_eq!(sheet(&reopened).print.repeat_rows, "3:3");
    assert_eq!(sheet(&reopened).print.repeat_columns, "A:A");
    assert_eq!(
        sheet(&reopened).print.print_title_formula.as_deref(),
        Some("OFFSET($2:$3,1,0,1),A:A")
    );
    let assert_second_page = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for text in ["見", "末"] {
            assert!(pages[1].draws.iter().any(|draw| matches!(
                draw, Draw::Glyph(glyph) if glyph.unicode == text
            )));
        }
    };
    assert_second_page(&reopened);
    formats::save(&mut reopened, &path).unwrap();
    let mut saved = formats::open(&path).unwrap();
    assert_eq!(
        sheet(&saved).print.print_title_formula.as_deref(),
        Some("OFFSET($2:$3,1,0,1),A:A")
    );
    assert_second_page(&saved);

    let mut shifted = saved.clone();
    wxele::sheet_edit::apply(
        &mut shifted,
        0,
        wxele::sheet_edit::Axis::Row,
        wxele::sheet_edit::Action::Insert,
        2,
        1,
    )
    .unwrap();
    let shifted_path = temp.0.join("shifted-print-titles.xls");
    formats::save(&mut shifted, &shifted_path).unwrap();
    let shifted = formats::open(&shifted_path).unwrap();
    let settings = &sheet(&shifted).print;
    assert_eq!(settings.range, "A4:B7");
    assert_eq!(settings.repeat_rows, "4:4");
    assert_eq!(settings.repeat_columns, "A:A");
    assert_eq!(settings.row_breaks, [6]);
    assert_second_page(&shifted);

    let settings = &mut sm(&mut saved).print;
    settings.repeat_rows = "2:3".into();
    settings.print_title_formula = Some("OFFSET($2:$3,0,0,ROWS($A:$A)/524288),A:A".into());
    formats::save(&mut saved, &path).unwrap();
    let saved = formats::open(&path).unwrap();
    assert_eq!(sheet(&saved).print.repeat_rows, "2:3");
    assert!(sheet(&saved).print.print_title_formula.is_none());
}

#[test]
fn repeated_rows_columns_and_print_areas_match_layout_before_and_after_save() {
    let t = Temp::new();
    let p = t.0.join("pages.xls");
    let mut d = book();
    let s = sm(&mut d);
    s.print.range = "A1:E4".into();
    s.print.fit_width = false;
    s.print.repeat_rows = "1:1".into();
    s.print.repeat_columns = "A:A".into();
    s.print.row_breaks = vec![2];
    for c in 1..=5 {
        // Choose an exactly representable BIFF8 column width for pixel equality.
        s.widths.insert(c, 179.994_14);
        for r in 1..=4 {
            s.cells.insert(
                address(r, c),
                Cell {
                    input: if c == 1 {
                        "列見出し".into()
                    } else if r == 1 {
                        "行見出し".into()
                    } else {
                        format!("{r}:{c}")
                    },
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let before = layout::pages(&d, &mut engine).unwrap();
    formats::save(&mut d, &p).unwrap();
    let rd = formats::open(&p).unwrap();
    let after = layout::pages(&rd, &mut engine).unwrap();
    assert_eq!(before.len(), 8);
    assert_eq!(before.len(), after.len());
    for page in &after {
        let text = page
            .draws
            .iter()
            .filter_map(|x| {
                if let Draw::Glyph(g) = x {
                    Some(g.unicode.as_str())
                } else {
                    None
                }
            })
            .collect::<String>();
        assert!(text.contains("列見出し") && text.contains("行見出し"));
    }
    let (w, h, a) = engine.raster(&before[0], 1.);
    let (w2, h2, b) = engine.raster(&after[0], 1.);
    assert_eq!((w, h), (w2, h2));
    assert!(a == b, "print raster changed after BIFF8 roundtrip");
}
#[test]
fn multi_area_and_independent_sheet_scopes_survive_xlsx_conversion() {
    let t = Temp::new();
    let p = t.0.join("multi.xls");
    let out = t.0.join("multi.xlsx");
    let mut d = book();
    sm(&mut d).print.range = "A1:B2,D4:E5".into();
    sm(&mut d).print.repeat_rows = "1:1".into();
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    let mut other = Sheet::new("中文・한국어・Tiếng Việt");
    other.print.range = "C3:D4".into();
    other.print.repeat_columns = "A:A".into();
    s.push(other);
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    formats::save(&mut d, &out).unwrap();
    let rd = formats::open(&out).unwrap();
    let Content::Sheets(s) = rd.content else {
        panic!()
    };
    assert_eq!(s[0].print.range, "A1:B2,D4:E5");
    assert_eq!(s[1].print.range, "C3:D4");
    assert_eq!(s[0].print.repeat_rows, "1:1");
    assert_eq!(s[1].print.repeat_columns, "A:A");
}
#[test]
fn clearing_names_removes_records_and_prevents_old_settings_returning() {
    let t = Temp::new();
    let p = t.0.join("clear.xls");
    let mut d = book();
    sm(&mut d).print.range = "A1:B2".into();
    sm(&mut d).print.repeat_columns = "A:A".into();
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    sm(&mut d).print.range.clear();
    sm(&mut d).print.repeat_columns.clear();
    formats::save(&mut d, &p).unwrap();
    assert!(!records(&p).iter().any(|(id, _)| *id == 0x18));
    let rd = formats::open(&p).unwrap();
    assert!(sheet(&rd).print.range.is_empty());
    assert!(sheet(&rd).print.repeat_columns.is_empty());
}
#[test]
fn out_of_grid_invalid_and_excessive_print_names_are_atomic() {
    let t = Temp::new();
    let p = t.0.join("limits.xls");
    let mut d = book();
    formats::save(&mut d, &p).unwrap();
    let original = std::fs::read(&p).unwrap();
    for (area, rows, cols) in [
        ("A1:IW3", "", ""),
        ("A1:A65537", "", ""),
        ("bad", "", ""),
        ("", "65536:65537", ""),
        ("", "", "IV:IW"),
        ("", "2:1", ""),
    ] {
        let mut bad = d.clone();
        let p2 = &mut sm(&mut bad).print;
        p2.range = area.into();
        p2.repeat_rows = rows.into();
        p2.repeat_columns = cols.into();
        assert!(formats::save(&mut bad, &p).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), original);
    }
    sm(&mut d).print.range = vec!["A1:A1"; 128].join(",");
    assert!(formats::save(&mut d, &p).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), original);
}
#[test]
fn memory_wrapped_name_and_continued_externsheet_are_read_without_index_drift() {
    let t = Temp::new();
    let p = t.0.join("wrapped.xls");
    let mut d = book();
    sm(&mut d).print.range = "A1:B2,D4:E5".into();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let mut other = Sheet::new("source");
    other.cells.insert(
        "A1".into(),
        Cell {
            input: "5".into(),
            ..Default::default()
        },
    );
    ss.push(other);
    sm(&mut d).cells.get_mut("A1").unwrap().input = "=source!A1".into();
    formats::save(&mut d, &p).unwrap();
    mutate(&p, |rs| {
        let n = &mut rs.iter_mut().find(|(id, _)| *id == 0x18).unwrap().1;
        let size = u16::from_le_bytes([n[4], n[5]]);
        let tokens = n.split_off(16);
        n[4..6].copy_from_slice(&(size + 3).to_le_bytes());
        n.push(0x29);
        n.extend(size.to_le_bytes());
        n.extend(tokens);
        let i = rs.iter().position(|(id, _)| *id == 0x17).unwrap();
        let rest = rs[i].1.split_off(5);
        rs.insert(i + 1, (0x3c, rest));
    });
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).print.range, "A1:B2,D4:E5");
    assert_eq!(sheet(&rd).cells["A1"].value, "5");
    mutate(&p, |rs| {
        let n = &mut rs.iter_mut().find(|(id, _)| *id == 0x1ae).unwrap().1;
        n[2..4].copy_from_slice(&0x3a01u16.to_le_bytes());
    });
    let mut rd = formats::open(&p).unwrap();
    assert!(
        rd.warnings
            .iter()
            .any(|warning| warning.contains("外部ブック"))
    );
    let mut engine = TextEngine::default();
    let error = layout::pages(&rd, &mut engine).unwrap_err();
    assert!(
        error.contains("Sheet1") && error.contains("外部ブック"),
        "{error}"
    );
    assert!(
        layout::print_pages_for(
            &rd,
            &mut engine,
            layout::PrintScope::Selection {
                sheet: 0,
                area: (1, 1, 1, 1)
            },
        )
        .is_ok()
    );
    let original = std::fs::read(&p).unwrap();
    assert!(formats::save(&mut rd, &p).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), original);
}
#[test]
fn malformed_scope_relative_reference_and_unsupported_name_do_not_silently_print_everything() {
    for mode in 0..5 {
        let t = Temp::new();
        let p = t.0.join("bad.xls");
        let mut d = book();
        sm(&mut d).print.range = "A1:B2".into();
        formats::save(&mut d, &p).unwrap();
        mutate(&p, |rs| {
            let n = &mut rs.iter_mut().find(|(id, _)| *id == 0x18).unwrap().1;
            match mode {
                0 => n[8..10].copy_from_slice(&2u16.to_le_bytes()),
                1 => n[24] |= 0x40,
                2 => n[16] = 0x1e,
                3 => n[17..19].copy_from_slice(&99u16.to_le_bytes()),
                _ => n[4..6].copy_from_slice(&65535u16.to_le_bytes()),
            }
        });
        let loaded = formats::open(&p);
        if matches!(mode, 0 | 4) {
            assert!(loaded.is_err(), "mode {mode}");
        } else {
            let loaded = loaded.unwrap();
            assert!(
                sheet(&loaded)
                    .print
                    .unsupported_legacy_print_range
                    .is_some(),
                "mode {mode}"
            );
            assert!(
                layout::pages(&loaded, &mut TextEngine::default()).is_err(),
                "mode {mode}"
            );
        }
    }
}
#[test]
fn full_unicode_builtin_spelling_and_global_scope_infer_the_single_sheet() {
    let t = Temp::new();
    let p = t.0.join("full-name.xls");
    let mut d = book();
    sm(&mut d).print.range = "C3:D4".into();
    formats::save(&mut d, &p).unwrap();
    mutate(&p, |rs| {
        let n = &mut rs.iter_mut().find(|(id, _)| *id == 0x18).unwrap().1;
        let tokens = n.split_off(16);
        n.truncate(14);
        n[3] = 10;
        n[8..10].copy_from_slice(&0u16.to_le_bytes());
        n.push(1);
        for u in "Print_Area".encode_utf16() {
            n.extend(u.to_le_bytes());
        }
        n.extend(tokens);
    });
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).print.range, "C3:D4");
}
#[test]
fn xls_partial_print_titles_keep_cells_and_definition_through_both_formats() {
    let temp = Temp::new();
    let source = temp.0.join("partial-titles.xls");
    let mut original = book();
    sm(&mut original).print.repeat_rows = "1:2".into();
    sm(&mut original).print.repeat_columns = "D:D".into();
    formats::save(&mut original, &source).unwrap();
    mutate(&source, |records| {
        let name = &mut records.iter_mut().find(|(id, _)| *id == 0x18).unwrap().1;
        assert_eq!(name[15], 7);
        assert_eq!(&name[25..27], &255u16.to_le_bytes());
        name[25..27].copy_from_slice(&1u16.to_le_bytes());
    });

    let mut loaded = formats::open(&source).unwrap();
    let sheet_name = &sheet(&loaded).name;
    let formula = format!("'{sheet_name}'!$A$1:$B$2,'{sheet_name}'!$D:$D");
    assert_eq!(
        sheet(&loaded).print.unsupported_print_titles,
        std::slice::from_ref(&formula)
    );
    assert!(
        loaded
            .warnings
            .iter()
            .any(|warning| warning.contains("繰り返し見出し"))
    );
    assert!(layout::pages(&loaded, &mut TextEngine::default()).is_err());

    sm(&mut loaded).ensure_cell(3, 1).input = "編集済み".into();
    loaded.recalculate();
    for name in ["edited.xls", "converted.xlsx"] {
        let path = temp.0.join(name);
        formats::save(&mut loaded.clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        assert_eq!(sheet(&reopened).cells["A1"].input, "日本語 🦀");
        assert_eq!(sheet(&reopened).cells["A3"].input, "編集済み");
        assert_eq!(
            sheet(&reopened).print.unsupported_print_titles,
            std::slice::from_ref(&formula)
        );
        assert!(layout::pages(&reopened, &mut TextEngine::default()).is_err());
        let selected = layout::pages_for(
            &reopened,
            &mut TextEngine::default(),
            layout::PrintScope::Selection {
                sheet: 0,
                area: (3, 1, 3, 1),
            },
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        let text: String = selected[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "編集済み");
    }
}

#[test]
fn xls_foreign_print_titles_keep_their_scope_and_reference_in_both_formats() {
    let temp = Temp::new();
    let source = temp.0.join("foreign-titles.xls");
    let mut original = book();
    let Content::Sheets(sheets) = &mut original.content else {
        unreachable!()
    };
    let mut other = Sheet::new("別, O'Brien");
    other.print.repeat_rows = "1:2".into();
    sheets.push(other);
    formats::save(&mut original, &source).unwrap();
    mutate(&source, |records| {
        let name = &mut records.iter_mut().find(|(id, _)| *id == 0x18).unwrap().1;
        assert_eq!(name[15], 7);
        assert_eq!(name[8..10], 2u16.to_le_bytes());
        name[8..10].copy_from_slice(&1u16.to_le_bytes());
    });

    let original_bytes = std::fs::read(&source).unwrap();
    let mut opened = formats::open(&source).unwrap();
    let definition = "'別, O''Brien'!$1:$2";
    assert_eq!(sheet(&opened).print.unsupported_print_titles, [definition]);
    assert!(layout::pages(&opened, &mut TextEngine::default()).is_err());
    sm(&mut opened).ensure_cell(3, 1).input = "編集済み".into();
    opened.recalculate();
    for name in ["edited.xls", "converted.xlsx"] {
        let converted = temp.0.join(name);
        formats::save(&mut opened.clone(), &converted).unwrap();
        let reopened = formats::open(&converted).unwrap();
        assert_eq!(
            sheet(&reopened).print.unsupported_print_titles,
            [definition]
        );
        assert_eq!(sheet(&reopened).cells["A1"].input, "日本語 🦀");
        assert_eq!(sheet(&reopened).cells["A3"].input, "編集済み");
        assert!(layout::pages(&reopened, &mut TextEngine::default()).is_err());
    }
    assert_eq!(std::fs::read(&source).unwrap(), original_bytes);
}

#[test]
fn truncated_margin_record_recovers_workbook_and_prints_with_other_margins() {
    let temp = Temp::new();
    let source = temp.0.join("short-margin.xls");
    let mut original = book();
    let print = &mut sm(&mut original).print;
    print.margins = Some(PageMargins {
        left: 72.,
        right: 48.,
        ..print.page_margins()
    });
    formats::save(&mut original, &source).unwrap();
    mutate(&source, |records| {
        let left = records.iter().position(|(id, _)| *id == 0x26).unwrap();
        assert_eq!(records[left].1.len(), 8);
        records[left].1.truncate(4);
        records.insert(left + 1, (0x1337, vec![]));
    });
    let mut loaded = formats::open(&source).unwrap();
    let margins = sheet(&loaded).print.page_margins();
    assert_eq!(margins.left, 50.4);
    assert_eq!(margins.right, 48.);
    assert_eq!(sheet(&loaded).cells["A1"].input, "日本語 🦀");
    assert!(loaded.warnings.iter().any(|warning| {
        warning.starts_with(&format!("{}: ", sheet(&loaded).name))
            && warning.contains("印刷余白（左）を 50.4 pt")
    }));
    assert_eq!(
        layout::pages(&loaded, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );

    let repaired = temp.0.join("repaired.xls");
    formats::save(&mut loaded, &repaired).unwrap();
    let reopened = formats::open(&repaired).unwrap();
    assert_eq!(sheet(&reopened).print.page_margins(), margins);
    assert_eq!(sheet(&reopened).cells["A1"].input, "日本語 🦀");
    assert!(
        !reopened
            .warnings
            .iter()
            .any(|warning| warning.contains("不正な印刷余白"))
    );
}

#[test]
fn truncated_page_setup_keeps_cells_and_prints_with_other_settings() {
    let temp = Temp::new();
    let source = temp.0.join("short-setup.xls");
    let mut original = book();
    let print = &mut sm(&mut original).print;
    print.paper = "A4".into();
    print.landscape = true;
    print.range = "A1:B2".into();
    print.margins = Some(PageMargins {
        left: 72.,
        right: 48.,
        ..print.page_margins()
    });
    formats::save(&mut original, &source).unwrap();
    mutate(&source, |records| {
        let (_, setup) = records.iter_mut().find(|(id, _)| *id == 0xa1).unwrap();
        assert_eq!(setup.len(), 34);
        setup.truncate(24);
    });
    let mut loaded = formats::open(&source).unwrap();
    let assert_print = |doc: &Document| {
        let sheet = sheet(doc);
        assert_eq!(sheet.cells["A1"].input, "日本語 🦀");
        assert_eq!(sheet.print.range, "A1:B2");
        let margins = sheet.print.page_margins();
        assert_eq!((margins.left, margins.right), (72., 48.));
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!((pages[0].width, pages[0].height), (612., 792.));
    };
    assert_print(&loaded);
    assert!(loaded.warnings.iter().any(|warning| {
        warning.starts_with(&format!("{}: ", sheet(&loaded).name))
            && warning.contains("印刷設定レコードの長さが不正")
    }));
    let repaired = temp.0.join("repaired.xls");
    formats::save(&mut loaded, &repaired).unwrap();
    let reopened = formats::open(&repaired).unwrap();
    assert_print(&reopened);
    assert!(
        !reopened
            .warnings
            .iter()
            .any(|warning| warning.contains("印刷設定レコードの長さが不正"))
    );
}

#[test]
fn truncated_printer_record_keeps_the_valid_page_setup() {
    let temp = Temp::new();
    let source = temp.0.join("short-printer.xls");
    let mut original = book();
    let print = &mut sm(&mut original).print;
    print.paper = "A4".into();
    print.landscape = true;
    print.paper_source = Some(4);
    formats::save(&mut original, &source).unwrap();
    mutate(&source, |records| {
        let (_, printer) = records.iter_mut().find(|(id, _)| *id == 0x004d).unwrap();
        printer.truncate(1);
    });
    let mut loaded = formats::open(&source).unwrap();
    assert!(loaded.warnings.iter().any(|warning| {
        warning.contains("プリンター設定レコードが短すぎます")
    }));
    let repaired = temp.0.join("repaired.xls");
    formats::save(&mut loaded, &repaired).unwrap();
    let reopened = formats::open(&repaired).unwrap();
    for doc in [&loaded, &reopened] {
        assert_eq!(sheet(doc).cells["A1"].input, "日本語 🦀");
        assert_eq!(sheet(doc).print.paper_source, None);
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!((pages[0].width, pages[0].height), (841.89, 595.28));
    }
}

#[test]
fn truncated_headers_keep_the_footer_and_saved_page_setup() {
    let temp = Temp::new();
    let source = temp.0.join("short-header.xls");
    let mut original = book();
    let print = &mut sm(&mut original).print;
    print.paper = "A4".into();
    print.header = "&L見出し".into();
    print.footer = "&RPage &P".into();
    print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        first_header: "&L最初の見出し".into(),
        ..Default::default()
    });
    formats::save(&mut original, &source).unwrap();
    mutate(&source, |records| {
        for id in [0x14, 0x089c] {
            let (_, record) = records.iter_mut().find(|(kind, _)| *kind == id).unwrap();
            record.truncate(1);
        }
    });
    let mut loaded = formats::open(&source).unwrap();
    assert_eq!(
        loaded
            .warnings
            .iter()
            .filter(|warning| warning.contains("ヘッダー・フッターを読み込めません"))
            .count(),
        2
    );
    let repaired = temp.0.join("repaired.xls");
    formats::save(&mut loaded, &repaired).unwrap();
    let reopened = formats::open(&repaired).unwrap();
    for doc in [&loaded, &reopened] {
        assert_eq!(sheet(doc).cells["A1"].input, "日本語 🦀");
        let print = &sheet(doc).print;
        assert!(print.header.is_empty());
        assert!(print.header_footer_variants.is_none());
        assert_eq!(print.footer, "&RPage &P");
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!((pages[0].width, pages[0].height), (595.28, 841.89));
        let footer = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.y > 780. => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert!(footer.contains("Page 1"), "{footer}");
    }
}

#[test]
fn truncated_row_breaks_keep_column_breaks_and_print_area() {
    let temp = Temp::new();
    let path = temp.0.join("short-row-break.xls");
    let mut doc = book();
    sm(&mut doc).ensure_cell(4, 4).input = "右端".into();
    let print = &mut sm(&mut doc).print;
    print.range = "A1:D4".into();
    print.fit_width = false;
    print.row_breaks = vec![2];
    print.column_breaks = vec![2];
    formats::save(&mut doc, &path).unwrap();
    mutate(&path, |records| {
        records
            .iter_mut()
            .find(|(id, _)| *id == 0x1b)
            .unwrap()
            .1
            .truncate(5);
    });
    let mut recovered = formats::open(&path).unwrap();
    assert!(
        recovered
            .warnings
            .iter()
            .any(|warning| warning.contains("行の改ページを読み込めません"))
    );
    let repaired = temp.0.join("repaired.xls");
    formats::save(&mut recovered, &repaired).unwrap();
    let reopened = formats::open(&repaired).unwrap();
    for doc in [&recovered, &reopened] {
        let sheet = sheet(doc);
        assert_eq!(sheet.cells["A1"].input, "日本語 🦀");
        assert_eq!(sheet.print.range, "A1:D4");
        assert!(sheet.print.row_breaks.is_empty());
        assert_eq!(sheet.print.column_breaks, [2]);
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let text = |page: &layout::Page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>()
        };
        assert!(text(&pages[0]).contains("日本語"));
        assert!(text(&pages[1]).contains("右端"));
    }
}

#[test]
fn truncated_print_option_keeps_the_other_options() {
    let temp = Temp::new();
    let source = temp.0.join("print-options.xls");
    let mut doc = book();
    let print = &mut sm(&mut doc).print;
    print.range = "A1:D4".into();
    print.headings = true;
    print.grid = true;
    print.center_horizontal = true;
    print.center_vertical = true;
    formats::save(&mut doc, &source).unwrap();
    for (record, label) in [
        (0x2a, "行列見出し"),
        (0x2b, "枠線"),
        (0x83, "水平中央"),
        (0x84, "垂直中央"),
    ] {
        let path = temp.0.join(format!("short-{record:x}.xls"));
        std::fs::copy(&source, &path).unwrap();
        mutate(&path, |records| {
            records
                .iter_mut()
                .find(|(id, _)| *id == record)
                .unwrap()
                .1
                .truncate(1);
        });
        let mut recovered = formats::open(&path).unwrap();
        let warning = format!("印刷オプション（{label}）が短すぎます");
        assert!(
            recovered
                .warnings
                .iter()
                .any(|item| item.contains(&warning))
        );
        let repaired = temp.0.join(format!("repaired-{record:x}.xls"));
        formats::save(&mut recovered, &repaired).unwrap();
        let reopened = formats::open(&repaired).unwrap();
        for doc in [&recovered, &reopened] {
            let sheet = sheet(doc);
            assert_eq!(sheet.cells["A1"].input, "日本語 🦀");
            let print = &sheet.print;
            assert_eq!(print.range, "A1:D4");
            assert_eq!(print.headings, record != 0x2a);
            assert_eq!(print.grid, record != 0x2b);
            assert_eq!(print.center_horizontal, record != 0x83);
            assert_eq!(print.center_vertical, record != 0x84);
            assert_eq!(
                layout::pages(doc, &mut TextEngine::default())
                    .unwrap()
                    .len(),
                1
            );
        }
    }
}

#[test]
fn truncated_sheet_options_keep_manual_print_breaks_and_outline_groups() {
    let temp = Temp::new();
    let source = temp.0.join("short-sheet-options.xls");
    let mut doc = book();
    let target = sm(&mut doc);
    target.print.range = "A1:D4".into();
    target.print.fit_width = false;
    target.print.column_breaks = vec![2];
    target.row_outline_levels.insert(2, 1);
    formats::save(&mut doc, &source).unwrap();
    mutate(&source, |records| {
        records
            .iter_mut()
            .find(|(id, _)| *id == 0x81)
            .unwrap()
            .1
            .truncate(1);
    });
    let mut recovered = formats::open(&source).unwrap();
    assert!(
        recovered
            .warnings
            .iter()
            .any(|warning| warning.contains("シート設定（改ページ・アウトライン）が短すぎます"))
    );
    let repaired = temp.0.join("repaired.xls");
    formats::save(&mut recovered, &repaired).unwrap();
    let reopened = formats::open(&repaired).unwrap();
    for doc in [&recovered, &reopened] {
        let sheet = sheet(doc);
        assert_eq!(sheet.cells["A1"].input, "日本語 🦀");
        assert_eq!(sheet.row_outline_levels.get(&2), Some(&1));
        assert_eq!(sheet.print.range, "A1:D4");
        assert_eq!(sheet.print.column_breaks, [2]);
        assert_eq!(
            layout::pages(doc, &mut TextEngine::default())
                .unwrap()
                .len(),
            2
        );
    }
}

#[test]
fn adjacent_title_bands_coalesce_and_disjoint_bands_remain_separate() {
    let t = Temp::new();
    let p = t.0.join("bands.xls");
    let mut d = book();
    sm(&mut d).print.repeat_rows = "1:2".into();
    formats::save(&mut d, &p).unwrap();
    mutate(&p, |rs| {
        let n = &mut rs.iter_mut().find(|(id, _)| *id == 0x18).unwrap().1;
        let mut band = n[16..27].to_vec();
        band[3..5].copy_from_slice(&2u16.to_le_bytes());
        band[5..7].copy_from_slice(&3u16.to_le_bytes());
        n[4..6].copy_from_slice(&23u16.to_le_bytes());
        n.extend(band);
        n.push(0x10);
    });
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).print.repeat_rows, "1:4");
    mutate(&p, |rs| {
        let n = &mut rs.iter_mut().find(|(id, _)| *id == 0x18).unwrap().1;
        n[30..32].copy_from_slice(&4u16.to_le_bytes());
        n[32..34].copy_from_slice(&5u16.to_le_bytes());
    });
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).print.repeat_rows, "1:2,5:6");
}
#[test]
fn large_sst_continuations_are_not_appended_to_print_names() {
    let t = Temp::new();
    let p = t.0.join("sst.xls");
    let mut d = book();
    sm(&mut d).print.range = "A1:B2".into();
    let text = "日本語😀".repeat(3000);
    sm(&mut d).cells.insert(
        "B2".into(),
        Cell {
            input: text.clone(),
            ..Default::default()
        },
    );
    formats::save(&mut d, &p).unwrap();
    assert!(records(&p).iter().any(|(id, _)| *id == 0x3c));
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).print.range, "A1:B2");
    assert_eq!(sheet(&rd).cells["B2"].value, text);
}
