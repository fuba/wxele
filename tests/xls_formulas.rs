use calamine::{Data, Reader};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{formats, model::*};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-xls-formulas-{}-{}",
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
fn book() -> Document {
    Document::new(Kind::Spreadsheet)
}
fn sm(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    &mut ss[0]
}
fn sheet(d: &Document) -> &Sheet {
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    &ss[0]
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
fn records(p: &std::path::Path) -> Vec<(u16, Vec<u8>)> {
    let mut c = cfb::open(p).unwrap();
    let mut b = vec![];
    c.open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut b)
        .unwrap();
    let mut at = 0;
    let mut out = vec![];
    while at + 4 <= b.len() {
        let id = u16::from_le_bytes([b[at], b[at + 1]]);
        let n = u16::from_le_bytes([b[at + 2], b[at + 3]]) as usize;
        out.push((id, b[at + 4..at + 4 + n].to_vec()));
        at += n + 4;
    }
    out
}
#[test]
fn biff_tokens_and_mixed_reference_flags_match_specification() {
    let t = Temp::new();
    let p = t.0.join("refs.xls");
    let mut d = book();
    put(&mut d, "A1", "2");
    put(&mut d, "B2", "=A1+$A1+A$1+$A$1");
    sm(&mut d).cells.get_mut("B2").unwrap().style.horizontal = "fill".into();
    formats::save(&mut d, &p).unwrap();
    let rs = records(&p);
    let f = &rs.iter().find(|(id, _)| *id == 6).unwrap().1;
    assert_eq!(&f[14..16], &[5, 0]); // fAlwaysCalc + fFill
    // Four PtgRefV operands have independent ColRelU bits 14 and 15.
    assert_eq!(&f[22..27], &[0x44, 0, 0, 0, 0xc0]);
    assert_eq!(&f[27..32], &[0x44, 0, 0, 0, 0x80]);
    assert_eq!(&f[34..39], &[0x44, 0, 0, 0, 0x40]);
    assert_eq!(&f[41..46], &[0x44, 0, 0, 0, 0]);
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).cells["B2"].value, "8");
    let mut xl = calamine::open_workbook_auto(&p).unwrap();
    let formulas = xl.worksheet_formula("Sheet1").unwrap();
    assert_eq!(formulas.get_value((1, 1)).unwrap(), "(((A1+$A1)+A$1)+$A$1)");
}
#[test]
fn biff_east_asian_text_functions_preserve_identifiers_and_arguments() {
    let temp = Temp::new();
    let path = temp.0.join("byte-functions.xls");
    let mut doc = book();
    let cases: [(&str, &str, &[u8]); 8] = [
        (r#"=FINDB("b","Abcb",3)"#, "4", &[0x42, 3, 205, 0]),
        (r#"=SEARCHB("A","ba")"#, "2", &[0x42, 2, 206, 0]),
        (r#"=REPLACEB("abc",2,1,"x")"#, "axc", &[0x41, 207, 0]),
        (r#"=LEFTB("日本語",99)"#, "日本語", &[0x42, 2, 208, 0]),
        (r#"=RIGHTB("abc")"#, "c", &[0x42, 1, 209, 0]),
        (r#"=MIDB("abc",2,1)"#, "b", &[0x41, 210, 0]),
        (r#"=LENB("abc")"#, "3", &[0x41, 211, 0]),
        (
            r#"=ASC("Ａ１　ガパヴ。「」中한Việt🙂")"#,
            "A1 ｶﾞﾊﾟｳﾞ｡｢｣中한Việt🙂",
            &[0x41, 214, 0],
        ),
    ];
    for (index, (formula, _, _)) in cases.iter().enumerate() {
        put(&mut doc, &format!("A{}", index + 1), formula);
    }
    formats::save(&mut doc, &path).unwrap();
    let records = records(&path);
    let formula_records: Vec<_> = records.iter().filter(|(id, _)| *id == 6).collect();
    assert_eq!(formula_records.len(), cases.len());
    let mut reopened = formats::open(&path).unwrap();
    reopened.recalculate();
    for (index, (formula, value, token)) in cases.iter().enumerate() {
        let body = &formula_records[index].1;
        let len = u16::from_le_bytes([body[20], body[21]]) as usize;
        assert!(body[22..22 + len].ends_with(token));
        let cell = &sheet(&reopened).cells[&format!("A{}", index + 1)];
        assert_eq!(cell.input, *formula);
        assert_eq!(cell.value, *value);
    }
}

#[test]
fn dbcs_and_jis_compose_katakana_and_round_trip_in_both_excel_formats() {
    let temp = Temp::new();
    for extension in ["xls", "xlsx"] {
        let path = temp.0.join(format!("width.{extension}"));
        let mut doc = book();
        put(&mut doc, "A1", r#"=DBCS("A1 ｶﾞﾊﾟｳﾞ｡｢｣中한Việt🙂")"#);
        put(&mut doc, "A2", r#"="JIS("&jis("ﾃｽﾄ")"#);
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        reopened.recalculate();
        assert_eq!(
            sheet(&reopened).cells["A1"].value,
            "Ａ１　ガパヴ。「」中한Ｖｉệｔ🙂"
        );
        assert_eq!(sheet(&reopened).cells["A2"].value, "JIS(テスト");
        assert!(sheet(&reopened).cells["A2"].input.contains(r#""JIS("#));
        assert!(
            sheet(&reopened).cells["A2"]
                .input
                .contains(r#"DBCS("ﾃｽﾄ")"#)
        );
    }
}

#[test]
fn xls_phonetic_survives_shared_string_continuations_and_resave() {
    let temp = Temp::new();
    let path = temp.0.join("phonetic.xls");
    let mut doc = book();
    let readings = ["トウキョウ".repeat(1000), "とうきょう".to_owned()];
    for (index, reading) in readings.iter().enumerate() {
        let row = index + 1;
        let address = format!("A{row}");
        put(&mut doc, &address, "東京");
        let cell = sm(&mut doc).cells.get_mut(&address).unwrap();
        cell.original_input = Some(cell.input.clone());
        cell.phonetic_text = Some(reading.clone());
        cell.style.size = 18.;
        if index == 1 {
            cell.phonetic_font = Some(Style {
                size: 9.,
                ..cell.style.clone()
            });
        }
        put(&mut doc, &format!("B{row}"), &format!("=PHONETIC(A{row})"));
    }
    formats::save(&mut doc, &path).unwrap();
    let biff = records(&path);
    let sst = biff.iter().position(|(id, _)| *id == 0xfc).unwrap();
    assert_eq!(&biff[sst].1[..8], &[2, 0, 0, 0, 2, 0, 0, 0]);
    assert_eq!(biff[sst + 1].0, 0x3c);
    let formula = &biff.iter().find(|(id, _)| *id == 6).unwrap().1;
    assert_eq!(&formula[22..30], &[0x24, 0, 0, 0, 0xc0, 0x41, 0x68, 1]);
    let mut reopened = formats::open(&path).unwrap();
    reopened.recalculate();
    for (index, reading) in readings.iter().enumerate() {
        let row = index + 1;
        let cells = &sheet(&reopened).cells;
        assert_eq!(
            cells[&format!("A{row}")].phonetic_text.as_ref(),
            Some(reading)
        );
        let base = &cells[&format!("A{row}")];
        assert_eq!(base.style.size, 18.);
        // 18 pt at 42% reaches the 7.5 pt default cap. Explicit sizes survive.
        let expected_ruby_size = if index == 0 { 7.5 } else { 9. };
        assert_eq!(base.phonetic_font.as_ref().unwrap().size, expected_ruby_size);
        assert_eq!(&cells[&format!("B{row}")].value, reading);
    }
    sm(&mut reopened).cells.get_mut("A1").unwrap().style.bold = true;
    sm(&mut reopened).cells.get_mut("A2").unwrap().input = "大阪".into();
    for extension in ["xls", "xlsx"] {
        let dest = temp.0.join(format!("edited.{extension}"));
        formats::save(&mut reopened, &dest).unwrap();
        let mut edited = formats::open(&dest).unwrap();
        edited.recalculate();
        let cells = &sheet(&edited).cells;
        assert_eq!(cells["B1"].value, readings[0]);
        assert_eq!(cells["A2"].phonetic_text, None);
        assert_eq!(cells["B2"].value, "大阪");
    }
}

#[test]
fn date_functions_and_japanese_text_keep_biff_tokens_and_cached_results() {
    let t = Temp::new();
    let path = t.0.join("dates.xls");
    let mut doc = book();
    put(&mut doc, "A1", "=DATE(2019,5,1)");
    let formulas = [
        (
            r##"=TEXT(A1,"[$-ja-JP-x-gannen]ggge""年""m""月""d""日""")"##,
            "令和元年5月1日",
            &[0x41, 0x30, 0x00][..],
        ),
        ("=WEEKDAY(A1)", "4", &[0x42, 1, 0x46, 0]),
        ("=WEEKDAY(A1,2)", "3", &[0x42, 2, 0x46, 0]),
        ("=DAYS360(A1,DATE(2019,6,1))", "30", &[0x42, 2, 0xdc, 0]),
        (
            "=DAYS360(A1,DATE(2019,6,1),TRUE)",
            "30",
            &[0x42, 3, 0xdc, 0],
        ),
    ];
    for (row, (formula, _, _)) in formulas.iter().enumerate() {
        put(&mut doc, &address(row as u32 + 1, 2), formula);
    }
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        let raw = records(&path);
        let mut independent = calamine::open_workbook_auto(&path).unwrap();
        let values = independent.worksheet_range("Sheet1").unwrap();
        assert_eq!(
            values.get_value((0, 1)),
            Some(&Data::String("令和元年5月1日".into()))
        );
        doc = formats::open(&path).unwrap();
        for (row, (formula, expected, token)) in formulas.iter().enumerate() {
            let (_, data) = raw
                .iter()
                .find(|(id, data)| *id == 6 && data[..4] == [row as u8, 0, 1, 0])
                .unwrap();
            assert!(data.ends_with(token), "{formula}: {data:02x?}");
            let cell = &sheet(&doc).cells[&address(row as u32 + 1, 2)];
            assert_eq!(&cell.value, expected, "{}", cell.input);
        }
    }
}

#[test]
fn functions_arithmetic_and_precedence_survive_multiple_saves() {
    let t = Temp::new();
    let p = t.0.join("arithmetic.xls");
    let mut d = book();
    for (a, v) in [
        ("A1", "2"),
        ("A2", "5"),
        ("B1", "=(A1+A2)*3"),
        ("B2", "=SUM(A1:$A$2)"),
        ("B3", "=SQRT(16)+ROUND(1.25,1)"),
        ("B4", "=COUNT(A1:A2)"),
        ("B5", "=MOD(7,3)"),
        ("B6", "=2^3^2"),
        ("B7", "=-2^2"),
        ("B8", "=25%+1e-5"),
    ] {
        put(&mut d, a, v);
    }
    d.recalculate();
    let before = (1..=8)
        .map(|r| sheet(&d).cells[&address(r, 2)].value.clone())
        .collect::<Vec<_>>();
    for _ in 0..3 {
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        for r in 1..=8 {
            assert_eq!(
                sheet(&d).cells[&address(r, 2)].value,
                before[r as usize - 1],
                "row {r}"
            );
        }
    }
    put(&mut d, "A1", "10");
    d.recalculate();
    assert_eq!(sheet(&d).cells["B1"].value, "45");
    assert_eq!(sheet(&d).cells["B2"].value, "15");
}
#[test]
fn typed_formula_caches_and_unicode_quotes_are_preserved() {
    let t = Temp::new();
    let p = t.0.join("types.xls");
    let mut d = book();
    for (a, v) in [
        ("A1", "=\"日本語 中文 한국어 Tiếng Việt 😀\""),
        ("A2", "=\"a\"\"b\"&\"!\""),
        ("A3", "=\"\""),
        ("A4", "=1<2"),
        ("A5", "=1/0"),
        ("A6", "=#REF!"),
    ] {
        put(&mut d, a, v);
    }
    formats::save(&mut d, &p).unwrap();
    let mut xl = calamine::open_workbook_auto(&p).unwrap();
    let values = xl.worksheet_range("Sheet1").unwrap();
    assert_eq!(
        values.get_value((0, 0)),
        Some(&Data::String("日本語 中文 한국어 Tiếng Việt 😀".into()))
    );
    assert_eq!(
        values.get_value((1, 0)),
        Some(&Data::String("a\"b!".into()))
    );
    assert_eq!(values.get_value((2, 0)), Some(&Data::String("".into())));
    assert_eq!(values.get_value((3, 0)), Some(&Data::Bool(true)));
    assert!(matches!(values.get_value((4, 0)), Some(Data::Error(_))));
    let mut rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).cells["A2"].value, "a\"b!");
    assert_eq!(sheet(&rd).cells["A4"].value_type, 4);
    formats::save(&mut rd, &p).unwrap();
    let rd = formats::open(&p).unwrap();
    assert_eq!(
        sheet(&rd).cells["A1"].value,
        "日本語 中文 한국어 Tiếng Việt 😀"
    );
}
#[test]
fn cross_sheet_cells_and_ranges_keep_quoted_names_and_axes() {
    let t = Temp::new();
    let p = t.0.join("cross.xls");
    let mut d = book();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let mut other = Sheet::new("別 ' 😀");
    for (a, v) in [("B2", "3"), ("C3", "7")] {
        other.cells.insert(
            a.into(),
            Cell {
                input: v.into(),
                ..Default::default()
            },
        );
    }
    ss.push(other);
    put(&mut d, "A1", "='別 '' 😀'!$B2+'別 '' 😀'!C$3");
    put(&mut d, "A2", "=SUM('別 '' 😀'!B$2:$C3)");
    formats::save(&mut d, &p).unwrap();
    let mut rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).cells["A1"].value, "10");
    assert!(sheet(&rd).cells["A1"].input.contains("!$B2"));
    assert!(sheet(&rd).cells["A1"].input.contains("!C$3"));
    assert!(sheet(&rd).cells["A2"].input.contains("!B$2:$C3"));
    assert_eq!(sheet(&rd).cells["A2"].value, "10");
    formats::save(&mut rd, &p).unwrap();
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).cells["A2"].value, "10");
    let rs = records(&p);
    assert!(
        rs.iter()
            .any(|(id, data)| *id == 0x01ae && data == &[0, 0, 1, 4])
    );
    assert!(
        rs.iter()
            .any(|(id, data)| *id == 0x0017 && data == &[1, 0, 0, 0, 1, 0, 1, 0])
    );
}
#[test]
fn conditional_branches_have_valid_jump_offsets_and_lazy_values() {
    let t = Temp::new();
    let p = t.0.join("if.xls");
    let mut d = book();
    for (a, v) in [
        ("A1", "=IF(TRUE,7,1/0)"),
        ("A2", "=IF(FALSE,1/0,IF(2>1,9,0))"),
        ("A3", "=IF(FALSE,7)"),
        ("A4", "=IF(TRUE,,9)"),
    ] {
        put(&mut d, a, v);
    }
    formats::save(&mut d, &p).unwrap();
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).cells["A1"].value, "7");
    assert_eq!(sheet(&rd).cells["A2"].value, "9");
    assert_eq!(sheet(&rd).cells["A3"].value, "FALSE");
    assert_eq!(sheet(&rd).cells["A4"].value, "0");
    let rs = records(&p);
    let f = &rs.iter().find(|(id, _)| *id == 6).unwrap().1;
    let tokens = &f[22..];
    assert_eq!(&tokens[..6], &[0x1d, 1, 0x19, 2, 7, 0]);
    // AttrIf skips true expression and its Goto; final Goto skips the IF token.
    assert!(tokens.ends_with(&[0x19, 8, 3, 0, 0x42, 3, 1, 0]));
}
#[test]
fn cached_string_continue_records_do_not_split_surrogate_pairs() {
    let t = Temp::new();
    let p = t.0.join("long.xls");
    let mut d = book();
    put(&mut d, "A1", "=REPT(\"😀日本語\",2500)");
    formats::save(&mut d, &p).unwrap();
    let mut xl = calamine::open_workbook_auto(&p).unwrap();
    let data = xl.worksheet_range("Sheet1").unwrap();
    assert_eq!(
        data.get_value((0, 0)),
        Some(&Data::String("😀日本語".repeat(2500)))
    );
    let rs = records(&p);
    assert!(rs.iter().any(|(id, _)| *id == 0x3c));
    for (_, data) in &rs {
        assert!(data.len() <= 8224);
    }
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).cells["A1"].value, "😀日本語".repeat(2500));
}
#[test]
fn row_65536_and_column_iv_are_valid_formula_references() {
    let t = Temp::new();
    let p = t.0.join("edge.xls");
    let mut d = book();
    put(&mut d, "IV65536", "6");
    put(&mut d, "A1", "=IV65536+$IV$65536");
    formats::save(&mut d, &p).unwrap();
    let rd = formats::open(&p).unwrap();
    assert_eq!(sheet(&rd).cells["A1"].value, "12");
    assert!(sheet(&rd).cells["A1"].input.contains("IV65536"));
}
#[test]
fn unsupported_expressions_and_limits_never_overwrite_existing_file() {
    let t = Temp::new();
    let p = t.0.join("protected.xls");
    let mut d = book();
    put(&mut d, "A1", "2");
    formats::save(&mut d, &p).unwrap();
    let before = std::fs::read(&p).unwrap();
    let expressions = vec![
        "=SUM(A65537)".into(),
        "=SUM(IW1)".into(),
        "=LAMBDA(x,x)(2)".into(),
        "=unknown_name+1".into(),
        "={1,2}".into(),
        format!("=\"{}\"", "😀".repeat(128)),
        format!("=SUM({})", vec!["1"; 31].join(",")),
        format!("={}1{}", "ABS(".repeat(9), ")".repeat(9)),
    ];
    for formula in expressions {
        put(&mut d, "A1", &formula);
        assert!(formats::save(&mut d, &p).is_err(), "{formula}");
        assert_eq!(std::fs::read(&p).unwrap(), before);
    }
}
#[test]
fn lookup_reference_functions_and_aggregates_roundtrip() {
    let t = Temp::new();
    let p = t.0.join("lookup.xls");
    let mut d = book();
    for (a, v) in [
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "3"),
        ("B1", "10"),
        ("B2", "20"),
        ("B3", "30"),
        ("D1", "=VLOOKUP(2,A1:B3,2,FALSE)"),
        ("D2", "=INDEX(B1:B3,2)"),
        ("D3", "=MATCH(2,A1:A3,0)"),
        ("D4", "=SUM(OFFSET(B1,0,0,3,1))"),
        ("D5", "=SUMIF(A1:A3,\">1\",B1:B3)"),
        ("D6", "=COUNTIF(A1:A3,\">1\")"),
        ("D7", "=SUM(INDIRECT(\"B1:B3\"))"),
        ("D8", "=LEFT(\"日本語\",2)"),
        ("D9", "=CONCATENATE(\"a\",\"b\")"),
        ("D10", "=SUM(INDEX(B1:B3,2))"),
    ] {
        put(&mut d, a, v);
    }
    d.recalculate();
    let expected = (1..=10)
        .map(|r| sheet(&d).cells[&address(r, 4)].value.clone())
        .collect::<Vec<_>>();
    assert_eq!(&expected[..7], &["20", "20", "2", "60", "50", "2", "60"]);
    for _ in 0..2 {
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        for r in 1..=10 {
            assert_eq!(
                sheet(&d).cells[&address(r, 4)].value,
                expected[r as usize - 1],
                "D{r}"
            );
        }
    }
}
#[test]
fn defined_name_ranges_quote_unicode_sheet_names_and_apostrophes() {
    let temp = Temp::new();
    let path = temp.0.join("quoted-name.xls");
    let mut document = book();
    sm(&mut document).name = "売上 O'Brien".into();
    sm(&mut document).print.range = "A1:A2".into();
    put(&mut document, "A1", "10");
    put(&mut document, "A2", "20");
    formats::save(&mut document, &path).unwrap();
    let independent = calamine::open_workbook_auto(&path).unwrap();
    assert!(
        independent
            .defined_names()
            .iter()
            .any(|(_, formula)| { formula == "'売上 O''Brien'!$A$1:$A$2" }),
        "{:?}",
        independent.defined_names()
    );
    let reopened = formats::open(&path).unwrap();
    assert_eq!(sheet(&reopened).print.range, "A1:A2");
}

#[test]
fn truncated_defined_name_error_references_return_errors_without_panicking() {
    let temp = Temp::new();
    let path = temp.0.join("name-error.xls");
    formats::save(&mut book(), &path).unwrap();
    let original = {
        let mut compound = cfb::open(&path).unwrap();
        let mut bytes = Vec::new();
        compound
            .open_stream("/Workbook")
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    for (token, size) in [
        (0x3c, 7),
        (0x5c, 7),
        (0x7c, 7),
        (0x3d, 11),
        (0x5d, 11),
        (0x7d, 11),
    ] {
        for length in 1..size {
            let mut name = vec![0; 14];
            name[3] = 1;
            name[4..6].copy_from_slice(&(length as u16).to_le_bytes());
            name.extend([0, b'N', token]);
            name.resize(16 + length, 0);
            let mut record = vec![0x18, 0];
            record.extend((name.len() as u16).to_le_bytes());
            record.extend(name);
            let workbook = insert_global_record(&original, record);
            {
                let mut compound = cfb::create(&path).unwrap();
                compound
                    .create_stream("/Workbook")
                    .unwrap()
                    .write_all(&workbook)
                    .unwrap();
            }
            let result = std::panic::catch_unwind(|| calamine::open_workbook_auto(&path));
            assert!(result.is_ok(), "token {token:#x}, length {length} panicked");
            assert!(
                result.unwrap().is_err(),
                "token {token:#x}, length {length} was accepted"
            );
        }
    }
}
fn insert_global_record(original: &[u8], record: Vec<u8>) -> Vec<u8> {
    let mut workbook = original.to_vec();
    let mut at = 0;
    loop {
        let id = u16::from_le_bytes([workbook[at], workbook[at + 1]]);
        let count = u16::from_le_bytes([workbook[at + 2], workbook[at + 3]]) as usize;
        if id == 0x85 {
            let offset = u32::from_le_bytes(workbook[at + 4..at + 8].try_into().unwrap());
            workbook[at + 4..at + 8].copy_from_slice(&(offset + record.len() as u32).to_le_bytes());
        }
        if id == 0x0a {
            workbook.splice(at..at, record);
            return workbook;
        }
        at += count + 4;
    }
}

#[test]
fn workbook_and_sheet_scoped_names_recalculate_and_survive_both_excel_formats() {
    let temp = Temp::new();
    let xls = temp.0.join("named.xls");
    let xlsx = temp.0.join("named.xlsx");
    let mut document = book();
    sm(&mut document).name = "売上 O'Brien".into();
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    sheets.push(Sheet::new("別紙"));
    document.xls_defined_names = vec![
        XlsDefinedName {
            name: "売上範囲".into(),
            formula: Some("'売上 O''Brien'!$A$1:$A$2".into()),
            scope: None,
            hidden: false,
        },
        XlsDefinedName {
            name: "税率".into(),
            formula: Some("0.25".into()),
            scope: None,
            hidden: true,
        },
        XlsDefinedName {
            name: "税率".into(),
            formula: Some("0.5".into()),
            scope: Some(1),
            hidden: false,
        },
        XlsDefinedName {
            name: "地元税率".into(),
            formula: Some("税率".into()),
            scope: Some(1),
            hidden: false,
        },
        XlsDefinedName {
            name: "文字定数".into(),
            formula: Some("\"東京 \"\"😀\"\"\"".into()),
            scope: None,
            hidden: false,
        },
        XlsDefinedName {
            name: "有効".into(),
            formula: Some("TRUE".into()),
            scope: None,
            hidden: false,
        },
        XlsDefinedName {
            name: "負数".into(),
            formula: Some("-2".into()),
            scope: None,
            hidden: false,
        },
        XlsDefinedName {
            name: "失敗".into(),
            formula: Some("#DIV/0!".into()),
            scope: None,
            hidden: false,
        },
    ];
    put(&mut document, "A1", "10");
    put(&mut document, "A2", "20");
    put(&mut document, "B1", "=SUM(売上範囲)*税率");
    put(&mut document, "B2", "=文字定数");
    put(&mut document, "B3", "=IF(有効,負数,0)");
    put(&mut document, "B4", "=失敗");
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    sheets[1].ensure_cell(1, 1).input = "=SUM(売上範囲)*税率".into();
    sheets[1].ensure_cell(2, 1).input = "=地元税率".into();
    document.recalculate();
    assert_eq!(
        sheet(&document).cells["B1"].number(),
        Some(7.5),
        "{:?}",
        sheet(&document).cells["B1"]
    );
    for path in [&xls, &xls, &xlsx, &xls] {
        formats::save(&mut document, path).unwrap();
        document = formats::open(path).unwrap();
        document.recalculate();
        let Content::Sheets(sheets) = &document.content else {
            unreachable!()
        };
        assert!(matches!(
            sheets[0].cells["B1"].input.as_str(),
            "=SUM(売上範囲)*税率" | "=(SUM(売上範囲)*税率)"
        ));
        assert_eq!(sheets[0].cells["B1"].number(), Some(7.5));
        assert_eq!(sheets[1].cells["A1"].number(), Some(15.));
        assert_eq!(sheets[1].cells["A2"].number(), Some(0.5));
        assert_eq!(sheets[0].cells["B2"].value, "東京 \"😀\"");
        assert_eq!(sheets[0].cells["B3"].number(), Some(-2.));
        assert_eq!(sheets[0].cells["B4"].value, "#DIV/0!");
    }
    put(&mut document, "A1", "30");
    document.recalculate();
    assert_eq!(sheet(&document).cells["B1"].number(), Some(12.5));
    formats::save(&mut document, &xls).unwrap();
    let reopened = formats::open(&xls).unwrap();
    assert_eq!(sheet(&reopened).cells["B1"].number(), Some(12.5));
    assert!(
        reopened
            .xls_defined_names
            .iter()
            .any(|name| name.name == "税率" && name.scope.is_none() && name.hidden)
    );
    // Native BIFF names must enter the same reference-update path as OOXML
    // names, including when the document has never had an OOXML package.
    let mut pasted = reopened.clone();
    wxele::sheet_clipboard::paste_text(&mut pasted, 1, (2, 1), "=SUM(売上範囲)*税率").unwrap();
    pasted.recalculate();
    let pasted_path = temp.0.join("pasted-names.xls");
    formats::save(&mut pasted, &pasted_path).unwrap();
    let pasted = formats::open(&pasted_path).unwrap();
    let Content::Sheets(sheets) = &pasted.content else {
        unreachable!()
    };
    assert_eq!(sheets[1].cells["A2"].number(), Some(25.));

    let mut edited = reopened.clone();
    wxele::sheet_rename::apply(&mut edited, 0, "改名 '😀' 済").unwrap();
    wxele::sheet_edit::apply(
        &mut edited,
        0,
        wxele::sheet_edit::Axis::Row,
        wxele::sheet_edit::Action::Insert,
        1,
        1,
    )
    .unwrap();
    formats::save(&mut edited, &temp.0.join("inserted-names.xls")).unwrap();
    wxele::sheet_order::apply(&mut edited, 1, 0).unwrap();
    let edited_path = temp.0.join("edited-names.xls");
    formats::save(&mut edited, &edited_path).unwrap();
    let edited = formats::open(&edited_path).unwrap();
    assert_eq!(edited.first_sheet_name.as_deref(), Some("改名 '😀' 済"));
    let Content::Sheets(sheets) = &edited.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].number(), Some(25.));
    assert_eq!(sheets[0].cells["A2"].number(), Some(0.5));
    assert_eq!(sheets[1].cells["B2"].number(), Some(12.5));
    assert!(
        edited
            .xls_defined_names
            .iter()
            .any(|name| name.name == "税率" && name.scope == Some(0))
    );
    assert!(
        edited
            .xls_defined_names
            .iter()
            .any(|name| name.name == "売上範囲"
                && name.formula.as_deref() == Some("'改名 ''😀'' 済'!$A$2:$A$3"))
    );

    let mut deleted = reopened.clone();
    wxele::sheet_delete::apply(&mut deleted, 0).unwrap();
    let deleted_path = temp.0.join("deleted-names.xls");
    formats::save(&mut deleted, &deleted_path).unwrap();
    let deleted = formats::open(&deleted_path).unwrap();
    assert_eq!(sheet(&deleted).cells["A1"].value, "#REF!");
    assert_eq!(sheet(&deleted).cells["A2"].number(), Some(0.5));
    assert!(
        deleted
            .xls_defined_names
            .iter()
            .any(|name| name.name == "税率" && name.scope == Some(0))
    );

    let original = std::fs::read(&xls).unwrap();
    let unknown_path = temp.0.join("unknown-sheet-attribute.xlsx");
    formats::save(&mut edited.clone(), &unknown_path).unwrap();
    let mut package = formats::Package::read(&unknown_path).unwrap();
    let clean_package = package.clone();
    let mut workbook = package.get("xl/workbook.xml").unwrap();
    workbook
        .child_mut("sheets")
        .unwrap()
        .elements_mut()
        .next()
        .unwrap()
        .set("unknownSheetAttribute", "preserve-me");
    package.put("xl/workbook.xml", &workbook);
    package.write(&unknown_path).unwrap();
    let mut unknown = formats::open(&unknown_path).unwrap();
    assert!(formats::save(&mut unknown, &xls).is_err());
    assert_eq!(std::fs::read(&xls).unwrap(), original);
    for kind in ["container", "comment", "foreign", "builtin"] {
        let mut package = clean_package.clone();
        let mut workbook = package.get("xl/workbook.xml").unwrap();
        let definitions = workbook.child_mut("definedNames").unwrap();
        match kind {
            "container" => definitions.set("unknownMetadata", "preserve-me"),
            "comment" => definitions
                .elements_mut()
                .next()
                .unwrap()
                .set("comment", "保持する注記"),
            "foreign" => definitions.push(
                definitions
                    .value_child("definedName", "1")
                    .with("name", "ForeignName")
                    .with("xmlns", "urn:foreign-names"),
            ),
            _ => definitions.push(
                definitions
                    .value_child("definedName", "'別紙'!$A$1:$A$2")
                    .with("name", "_xlnm._FilterDatabase")
                    .with("localSheetId", "0")
                    .with("hidden", "1"),
            ),
        }
        package.put("xl/workbook.xml", &workbook);
        let source = temp.0.join(format!("unknown-{kind}.xlsx"));
        package.write(&source).unwrap();
        let mut unknown = formats::open(&source).unwrap();
        assert!(formats::save(&mut unknown, &xls).is_err(), "{kind}");
        assert_eq!(std::fs::read(&xls).unwrap(), original);
    }

    let mut unsupported = reopened.clone();
    unsupported.xls_defined_names[0].formula = None;
    assert!(formats::save(&mut unsupported, &xls).is_err());
    assert_eq!(std::fs::read(&xls).unwrap(), original);
    for formula in [
        "1,2",
        "\"東京\",'売上 O''Brien'!$A$1",
        "SEQUENCE(2)",
        "'売上 O''Brien'!A1:A2",
    ] {
        let mut unsupported = reopened.clone();
        unsupported.xls_defined_names[0].formula = Some(formula.into());
        assert!(formats::save(&mut unsupported, &xls).is_err(), "{formula}");
        assert_eq!(std::fs::read(&xls).unwrap(), original);
    }
}

#[test]
fn named_expressions_and_aliases_recalculate_after_round_trips_without_cycles() {
    let temp = Temp::new();
    let mut document = book();
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    sheets.push(Sheet::new("別紙"));
    for (index, sheet) in sheets.iter_mut().enumerate() {
        sheet.ensure_cell(1, 1).input = if index == 0 { "10" } else { "100" }.into();
        sheet.ensure_cell(2, 1).input = if index == 0 { "20" } else { "200" }.into();
        sheet.ensure_cell(1, 3).input = "1".into();
        sheet.ensure_cell(1, 2).input = "=SUM(動的範囲)".into();
        sheet.ensure_cell(2, 2).input = "=集計".into();
    }
    sheets[1].ensure_cell(3, 2).input = "=現地集計".into();
    document.xls_defined_names = [
        ("基準", "'Sheet1'!$A$1:$A$2", None),
        ("別名", "基準", None),
        ("高さ", "'Sheet1'!$C$1", None),
        ("動的範囲", "OFFSET('Sheet1'!$A$1,0,0,高さ,1)", None),
        ("集計", "SUM(別名)+1", None),
        ("現地集計", "SUM($A$1:$A$2)+1", Some(1)),
    ]
    .into_iter()
    .map(|(name, formula, scope)| XlsDefinedName {
        name: name.into(),
        formula: Some(formula.into()),
        scope,
        hidden: true,
    })
    .collect();
    for extension in ["xls", "xlsx", "xls"] {
        document.recalculate();
        let Content::Sheets(sheets) = &document.content else {
            unreachable!()
        };
        for sheet in sheets {
            assert_eq!(
                sheet.cells["B1"].number(),
                Some(10.),
                "{:?}",
                sheet.cells["B1"]
            );
            assert_eq!(
                sheet.cells["B2"].number(),
                Some(31.),
                "before {extension}: {:?}; names: {:?}",
                sheet.cells["B2"],
                document.xls_defined_names
            );
        }
        assert_eq!(sheets[1].cells["B3"].number(), Some(301.));
        let path = temp.0.join(format!("named-expression.{extension}"));
        formats::save(&mut document, &path).unwrap();
        document = formats::open(&path).unwrap();
    }
    put(&mut document, "C1", "2");
    document.recalculate();
    assert_eq!(sheet(&document).cells["B1"].number(), Some(30.));
    assert!(
        document
            .xls_defined_names
            .iter()
            .any(|name| name.name == "別名" && name.formula.as_deref() == Some("基準"))
    );

    for (name, formula) in [("循環甲", "循環乙"), ("循環乙", "循環甲")] {
        document.xls_defined_names.push(XlsDefinedName {
            name: name.into(),
            formula: Some(formula.into()),
            scope: None,
            hidden: false,
        });
    }
    put(&mut document, "B4", "=循環甲");
    document.recalculate();
    assert_eq!(sheet(&document).cells["B4"].value, "#CIRC!");
    let path = temp.0.join("circular-name.xls");
    assert!(formats::save(&mut document, &path).is_err());
    assert!(!path.exists());
}

#[test]
fn qualified_local_names_keep_owner_through_conversion_and_sheet_edits() {
    let temp = Temp::new();
    let owner = "設定 O'Brien😀";
    let qualifier = "'設定 O''Brien😀'";
    let mut document = book();
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    sheets[0].name = "本体".into();
    sheets.push(Sheet::new(owner));
    sheets.push(Sheet::new("別設定"));
    sheets[1].ensure_cell(1, 1).input = "2".into();
    sheets[1].ensure_cell(2, 1).input = "3".into();
    for (address, input) in [
        ("B1", "=共有合計".to_owned()),
        ("B2", format!("={qualifier}!税率")),
        ("B3", format!("=SUM({qualifier}!範囲)")),
        ("B4", "='別設定'!税率".into()),
        ("B5", format!("={qualifier}!A1_total")),
        ("C1", format!("=ROW({qualifier}!範囲)")),
    ] {
        sheets[0].cells.insert(
            address.into(),
            Cell {
                input,
                ..Default::default()
            },
        );
    }
    sheets[2].ensure_cell(1, 2).input = "=地元計算".into();
    document.xls_defined_names = [
        ("税率", "0.25".into(), None),
        ("税率", "0.5".into(), Some(1)),
        ("税率", "0.8".into(), Some(2)),
        ("範囲", format!("{qualifier}!$A$1:$A$2"), Some(1)),
        ("先頭", format!("{qualifier}!$A$1"), Some(1)),
        ("A1_total", "9".into(), Some(1)),
        ("共有税率", format!("{qualifier}!税率"), None),
        ("共有合計", format!("SUM({qualifier}!範囲)*共有税率"), None),
        ("地元計算", format!("{qualifier}!税率+税率"), Some(2)),
    ]
    .into_iter()
    .map(|(name, formula, scope)| XlsDefinedName {
        name: name.into(),
        formula: Some(formula),
        scope,
        hidden: false,
    })
    .collect();
    let check = |document: &Document, owner_row: usize, total: f64| {
        let Content::Sheets(sheets) = &document.content else {
            unreachable!()
        };
        let main = sheets.iter().find(|sheet| sheet.name == "本体").unwrap();
        for (address, expected) in [
            ("B1", total),
            ("B2", 0.5),
            ("B3", total * 2.),
            ("B4", 0.8),
            ("B5", 9.),
            ("C1", owner_row as f64),
        ] {
            assert_eq!(
                main.cells[address].number(),
                Some(expected),
                "{address}: {:?}",
                main.cells[address]
            );
        }
        let other = sheets.iter().find(|sheet| sheet.name == "別設定").unwrap();
        assert!((other.cells["B1"].number().unwrap() - 1.3).abs() < 1e-10);
    };
    // ROW of the two-cell local range spills. Verify both results in XLSX
    // and ensure the legacy export cannot silently discard the second row.
    let mut array = document.clone();
    array.recalculate();
    let array_path = temp.0.join("qualified-array.xlsx");
    formats::save(&mut array, &array_path).unwrap();
    let mut array = formats::open(&array_path).unwrap();
    array.recalculate();
    check(&array, 1, 2.5);
    assert_eq!(sheet(&array).cells["C2"].number(), Some(2.));
    let blocked = temp.0.join("qualified-array.xls");
    assert!(formats::save(&mut array, &blocked).unwrap_err().contains("配列数式"));
    assert!(!blocked.exists());

    // Use a single-cell local name for the editable BIFF round trips.
    sm(&mut document).ensure_cell(1, 3).input = format!("=ROW({qualifier}!先頭)");
    let mut information = document.clone();
    let Content::Sheets(sheets) = &mut information.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(2, 3).input = format!("=SHEET({qualifier}!範囲)");
    information.recalculate();
    assert_eq!(sheet(&information).cells["C2"].number(), Some(2.));
    let information_path = temp.0.join("qualified-sheet-function.xlsx");
    formats::save(&mut information, &information_path).unwrap();
    let information = formats::open(&information_path).unwrap();
    assert_eq!(sheet(&information).cells["C2"].number(), Some(2.));
    for extension in ["xlsx", "xls", "xlsx", "xls"] {
        document.recalculate();
        check(&document, 1, 2.5);
        let path = temp.0.join(format!("qualified-names.{extension}"));
        formats::save(&mut document, &path).unwrap();
        document = formats::open(&path).unwrap();
    }
    document.recalculate();
    check(&document, 1, 2.5);
    wxele::sheet_edit::apply(
        &mut document,
        1,
        wxele::sheet_edit::Axis::Row,
        wxele::sheet_edit::Action::Insert,
        1,
        1,
    )
    .unwrap();
    wxele::sheet_order::apply(&mut document, 1, 0).unwrap();
    wxele::sheet_rename::apply(&mut document, 0, "新設定 '済' 🈁").unwrap();
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(2, 1).input = "7".into();
    document.recalculate();
    check(&document, 2, 5.);
    let path = temp.0.join("qualified-edited.xls");
    formats::save(&mut document, &path).unwrap();
    document = formats::open(&path).unwrap();
    document.recalculate();
    check(&document, 2, 5.);
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    let main = sheets.iter().find(|sheet| sheet.name == "本体").unwrap();
    assert!(main.cells["B2"].input.contains("新設定 ''済'' 🈁"));
    wxele::sheet_delete::apply(&mut document, 0).unwrap();
    let path = temp.0.join("qualified-deleted.xls");
    formats::save(&mut document, &path).unwrap();
    let document = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    let main = sheets.iter().find(|sheet| sheet.name == "本体").unwrap();
    assert_eq!(main.cells["B1"].value, "#REF!");
    assert_eq!(main.cells["B2"].value, "#REF!");
    assert_eq!(main.cells["C1"].value, "#REF!");
    assert_eq!(main.cells["B4"].number(), Some(0.8));
}

#[test]
fn missing_qualified_sheet_cannot_be_replaced_by_a_global_name_on_xls_save() {
    let temp = Temp::new();
    let mut document = book();
    document.xls_defined_names.push(XlsDefinedName {
        name: "共有範囲".into(),
        formula: Some("'Sheet1'!$C$1".into()),
        scope: None,
        hidden: false,
    });
    put(&mut document, "C1", "42");
    put(&mut document, "A1", "=消えた設定!共有範囲");
    document.recalculate();
    assert_eq!(sheet(&document).cells["A1"].value, "#REF!");
    let path = temp.0.join("missing-qualifier.xls");
    assert!(formats::save(&mut document, &path).is_err());
    assert!(!path.exists());
    put(&mut document, "A2", "=SHEET(消えた設定!共有範囲)");
    put(&mut document, "A3", "=SHEET(Sheet1!未定義名)");
    put(&mut document, "A4", "=Sheet1!未定義名");
    document.recalculate();
    let path = temp.0.join("missing-qualifier.xlsx");
    formats::save(&mut document, &path).unwrap();
    let mut document = formats::open(&path).unwrap();
    document.recalculate();
    let sheet = sheet(&document);
    assert_eq!(sheet.cells["A1"].value, "#REF!");
    assert_eq!(sheet.cells["A2"].value, "#REF!");
    assert_eq!(sheet.cells["A3"].value, "#NAME?");
    assert_eq!(sheet.cells["A4"].value, "#NAME?");
    assert!(sheet.cells["A1"].input.contains("消えた設定!"));
}

#[test]
fn defined_name_constants_restore_numbers_booleans_and_unicode_string_literals() {
    let temp = Temp::new();
    let path = temp.0.join("name-constant.xls");
    formats::save(&mut book(), &path).unwrap();
    let mut original = Vec::new();
    cfb::open(&path)
        .unwrap()
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut original)
        .unwrap();
    let mut decimal = vec![0x1f];
    decimal.extend(0.125f64.to_le_bytes());
    let text = "日本語 \"😀\"";
    let units = text.encode_utf16().collect::<Vec<_>>();
    let mut literal = vec![0x17, units.len() as u8, 1];
    for unit in units {
        literal.extend(unit.to_le_bytes());
    }
    for (tokens, expected) in [
        (vec![0x1e, 42, 0], "42"),
        (decimal, "0.125"),
        (vec![0x1d, 1], "TRUE"),
        (vec![0x1d, 0], "FALSE"),
        (literal, "\"日本語 \"\"😀\"\"\""),
    ] {
        let mut name = vec![0; 14];
        name[3] = 1;
        name[4..6].copy_from_slice(&(tokens.len() as u16).to_le_bytes());
        name.extend([0, b'N']);
        name.extend(tokens);
        let mut record = vec![0x18, 0];
        record.extend((name.len() as u16).to_le_bytes());
        record.extend(name);
        let workbook = insert_global_record(&original, record);
        {
            let mut compound = cfb::create(&path).unwrap();
            compound
                .create_stream("/Workbook")
                .unwrap()
                .write_all(&workbook)
                .unwrap();
        }
        let independent = calamine::open_workbook_auto(&path).unwrap();
        assert_eq!(
            independent.defined_names(),
            &[("N".into(), expected.into())]
        );
    }
}

#[test]
fn financial_rounding_and_replacement_functions_survive_xls_roundtrip() {
    let t = Temp::new();
    let p = t.0.join("functions.xls");
    let mut d = book();
    for (cell, value) in [
        ("A1", "10"),
        ("A2", "20"),
        ("B1", "0"),
        ("B2", "-25"),
        ("B3", "-100"),
        ("C1", "-100"),
        ("C2", "125"),
    ] {
        put(&mut d, cell, value);
    }
    let cases = [
        ("=NPV(B1,A1:A2)", "30"),
        ("=PV(0,4,B2)", "100"),
        ("=FV(0,4,B2)", "100"),
        ("=NPER(0,B2,100)", "4"),
        ("=PMT(0,4,100)", "-25"),
        ("=RATE(1,0,B3,125,0,0.25)", "0.25"),
        ("=FLOOR(7,3)", "6"),
        ("=CEILING(7,3)", "9"),
        ("=REPLACE(\"東京港\",3,1,\"駅\")", "東京駅"),
        ("=SLN(1000,100,5)", "180"),
        ("=SYD(9000,0,5,1)", "3000"),
        ("=DDB(1000,0,5,1)", "400"),
        ("=DDB(1000,0,5,1,1)", "200"),
        ("=DB(1000,0,5,1)", "1000"),
        ("=DB(1000,0,5,1,6)", "500"),
        ("=IPMT(0.1,1,2,100)", "-10"),
        ("=IPMT(0.1,1,2,100,0,1)", "0"),
        ("=PPMT(0,1,4,100)", "-25"),
        ("=PPMT(0,1,4,100,0,1)", "-25"),
        ("=ROUND(IRR(C1:C2),6)", "0.25"),
        ("=ROUND(IRR(C1:C2,0.25),6)", "0.25"),
        ("=MIRR(C1:C2,0.1,0.1)", "0.25"),
        ("=SLN(1000,100,0)", "#DIV/0!"),
        ("=NPER(0,0,100)", "#DIV/0!"),
        ("=IRR(A1:A2)", "#NUM!"),
        ("=MIRR(A1:A2,0.1,0.1)", "#DIV/0!"),
    ];
    for (row, (formula, _)) in cases.iter().enumerate() {
        put(&mut d, &address(row as u32 + 1, 4), formula);
    }
    formats::save(&mut d, &p).unwrap();
    let formula_records = records(&p)
        .into_iter()
        .filter(|(id, _)| *id == 6)
        .map(|(_, record)| record)
        .collect::<Vec<_>>();
    let tokens = &formula_records[0][22..];
    assert_eq!(tokens[0], 0x44); // PtgRefV for the discount rate
    assert_eq!(tokens[5], 0x25); // PtgArea for the cash flows
    assert_eq!(&tokens[14..], &[0x42, 2, 11, 0]); // PtgFuncVarV NPV
    let mut reopened = formats::open(&p).unwrap();
    reopened.recalculate();
    for (row, (formula, value)) in cases.iter().enumerate() {
        let cell = &sheet(&reopened).cells[&address(row as u32 + 1, 4)];
        assert_eq!(cell.input, *formula);
        assert_eq!(cell.value, *value, "{formula}");
    }
    formats::save(&mut reopened, &p).unwrap();
    let mut independent = calamine::open_workbook_auto(&p).unwrap();
    let values = independent.worksheet_range("Sheet1").unwrap();
    for (row, (_, expected)) in cases.iter().enumerate() {
        if expected.starts_with('#') {
            assert!(
                matches!(values.get_value((row as u32, 3)), Some(Data::Error(_))),
                "D{} must keep its error result",
                row + 1,
            );
        }
    }
}
#[test]
fn empty_aggregates_emit_one_missing_argument_and_invalid_ref_arguments_stop() {
    let t = Temp::new();
    let p = t.0.join("empty.xls");
    let mut d = book();
    for (a, v) in [
        ("A1", "=SUM()"),
        ("A2", "=COUNT()"),
        ("A3", "=COUNTA()"),
        ("A4", "=MIN()"),
        ("A5", "=MAX()"),
    ] {
        put(&mut d, a, v);
    }
    formats::save(&mut d, &p).unwrap();
    let rs = records(&p);
    for (_, data) in rs.iter().filter(|(id, _)| *id == 6) {
        assert_eq!(data[22], 0x16);
        assert_eq!(data[23], 0x42);
        assert_eq!(data[24], 1);
    }
    let rd = formats::open(&p).unwrap();
    for r in 1..=5 {
        assert_eq!(sheet(&rd).cells[&address(r, 1)].value, "0");
    }
    let before = std::fs::read(&p).unwrap();
    put(&mut d, "A1", "=OFFSET(3,0,0)");
    assert!(formats::save(&mut d, &p).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), before);
}
#[test]
fn every_comparison_operator_keeps_its_meaning_at_equal_and_unequal_boundaries() {
    let t = Temp::new();
    let p = t.0.join("comparisons.xls");
    let mut d = book();
    let cases = [
        ("=1<1", false),
        ("=1<=1", true),
        ("=1=1", true),
        ("=1>=1", true),
        ("=1>1", false),
        ("=1<>1", false),
        ("=1<2", true),
        ("=2<=1", false),
        ("=1=2", false),
        ("=1>=2", false),
        ("=2>1", true),
        ("=1<>2", true),
    ];
    for (i, (f, _)) in cases.iter().enumerate() {
        put(&mut d, &address(i as u32 + 1, 1), f);
    }
    for _ in 0..3 {
        formats::save(&mut d, &p).unwrap();
        let rs = records(&p);
        let f = rs
            .iter()
            .filter(|(id, _)| *id == 6)
            .map(|(_, b)| b[28])
            .collect::<Vec<_>>();
        assert_eq!(&f[..6], &[9, 10, 11, 12, 13, 14]);
        d = formats::open(&p).unwrap();
        for (i, (formula, expected)) in cases.iter().enumerate() {
            assert_eq!(
                sheet(&d).cells[&address(i as u32 + 1, 1)].value,
                if *expected { "TRUE" } else { "FALSE" },
                "{formula}"
            );
        }
    }
}
