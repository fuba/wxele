use wxele::{model::format_number, number_format};

#[test]
fn signs_zero_and_omitted_sections_select_distinct_displays() {
    for (raw, format, expected) in [
        ("1234.5", "#,##0.00;(#,##0.00);\"zero\"", "1,234.50"),
        ("-1234.5", "#,##0.00;(#,##0.00);\"zero\"", "(1,234.50)"),
        ("0", "#,##0.00;(#,##0.00);\"zero\"", "zero"),
        ("-12", "0;\"負数\"", "負数"),
        ("0", "0;\"負数\"", "0"),
        ("123", ";;;", ""),
        ("-123", "0;;0", ""),
        ("0", "0;0;", ""),
    ] {
        assert_eq!(format_number(raw, format), expected, "{raw} {format}");
    }
}

#[test]
fn quoted_and_escaped_semicolons_are_literals_not_section_delimiters() {
    assert_eq!(format_number("2", "0\";項目\";(0)"), "2;項目");
    assert_eq!(format_number("-2", "0\\;;(0)"), "(2)");
    assert_eq!(format_number("2", "0\\;;(0)"), "2;");
}

#[test]
fn explicit_currency_symbols_are_unicode_literals_in_their_original_positions() {
    for (raw, format, expected) in [
        ("12", "[$¥-411]#,##0", "¥12"),
        ("12", "#,##0.00 [$US$-en-US]", "12.00 US$"),
        ("12", "#,##0 [$₩-412]", "12 ₩"),
        ("12", "#,##0 [$₫-42A]", "12 ₫"),
        ("0", r#"0;0;[$US$-409]"-""#, "US$-"),
        ("12", r#"0"[$US$-409]""#, "12[$US$-409]"),
    ] {
        number_format::validate(format).unwrap();
        assert_eq!(format_number(raw, format), expected);
    }
    assert_eq!(
        number_format::text("明細", "0;0;0;@ [$NT$-404]"),
        "明細 NT$"
    );
}

#[test]
fn conditions_are_compared_with_the_signed_value_before_rendering() {
    for (raw, expected) in [("1000", "1.0k"), ("-2", "(2)"), ("25", "25")] {
        assert_eq!(format_number(raw, "[>=1000]0.0,\"k\";[<0](0);0"), expected);
    }
    assert_eq!(format_number("-2", "[<0]0.0;0"), "2.0");
    assert_eq!(format_number("-2", "[<0]-0.0;0"), "-2.0");
    assert_eq!(format_number("-2", "0;[<0](0);\"zero\""), "(2)");
    assert_eq!(format_number("0", "0;[<0](0);\"zero\""), "zero");
    assert_eq!(format_number("5", "[>10]0;[<0]0"), "####");
    assert_eq!(format_number("1", "[=1]\"one\";[<>1]\"other\""), "one");
    assert_eq!(format_number("2", "[=1]\"one\";[<>1]\"other\""), "other");
}

#[test]
fn numeric_placeholders_preserve_literals_scaling_optional_decimals_and_extremes() {
    for (raw, format, expected) in [
        ("12.5", "\"¥\"#,##0.00", "¥12.50"),
        ("12.5", "0.##", "12.5"),
        ("1234567", "0.0,,\"M\"", "1.2M"),
        ("0.125", "0.0%", "12.5%"),
        ("12", "0\"%\"", "12%"),
        ("12345", "0.00E+00", "1.23E+04"),
    ] {
        assert_eq!(format_number(raw, format), expected, "{raw} {format}");
    }
    assert_eq!(format_number("1e300", "General"), "1E+300");
    assert_eq!(format_number("1e-300", "General"), "1E-300");
    assert!(!format_number("1e300", "0.00").contains("NaN"));
    assert_eq!(
        format_number("1e300", "0.00").parse::<f64>().unwrap(),
        1e300
    );
    assert_eq!(format_number("1.5", "[h]"), "36");
}

#[test]
fn date_sections_and_text_section_use_the_same_selection_rules() {
    assert_eq!(
        format_number("45292", "yyyy/mm/dd;\"negative\";\"zero\""),
        "2024/01/01"
    );
    assert_eq!(
        format_number("-1", "yyyy/mm/dd;\"negative\";\"zero\""),
        "negative"
    );
    let fmt = "0;(0);\"zero\";\"項目: \"@";
    assert_eq!(
        number_format::text("日本語 中文 한국어 Tiếng Việt 🦀", fmt),
        "項目: 日本語 中文 한국어 Tiếng Việt 🦀"
    );
    assert_eq!(number_format::text("123", "0;0;0;"), "");
    assert_eq!(number_format::text("123", "0.00"), "123");
    assert_eq!(number_format::text("abc", "\"id;\"@"), "id;abc");
    assert_eq!(number_format::text("abc", "\"@\""), "abc");
    assert_eq!(number_format::text("abc", "\\@"), "abc");
}

#[test]
fn malformed_formats_do_not_change_stored_or_displayed_raw_values() {
    for format in ["0;0;0;@;0", "0\"", "[>=abc]0;0", "[>1]0;[<1]0;[=1]0", "0\\"] {
        assert_eq!(format_number("123", format), "123", "{format}");
    }
}

#[test]
fn user_format_validation_accepts_supported_unicode_dates_conditions_and_hidden_sections() {
    for code in [
        "General",
        "@",
        "0.00",
        "#,##0;[Red](#,##0);\"-\"",
        ";;;",
        "0;0;0;[Blue]\"項目: \"@",
        "yyyy\"年\"m\"月\"d\"日\" aaaa",
        "[Color3]yyyy/mm/dd",
        "[h]:mm:ss",
        "[>=1000]0.0,\"k\";[<0](0);0",
    ] {
        assert_eq!(number_format::validate(code), Ok(()), "{code}");
    }
    let code = format!("\"{}\"", "🦀".repeat(126));
    assert_eq!(number_format::validate(&code), Ok(()));
}

#[test]
fn invalid_drafts_are_rejected_before_any_format_is_applied() {
    for code in [
        "",
        "0\"",
        "0\\",
        "0;0;0;@;0",
        "[>=abc]0",
        "[>1][<2]0",
        "0;0;[<0]0",
        "[Color0]0",
        "[Color57]0",
        "0\n",
        "0\u{0}",
    ] {
        assert!(number_format::validate(code).is_err(), "{code:?}");
    }
    assert!(number_format::validate(&format!("\"{}\"", "🦀".repeat(127))).is_err());
}

#[test]
fn display_rounding_uses_decimal_halves_without_changing_numeric_inputs() {
    for (raw, format, expected) in [
        ("1250.5", "0", "1251"),
        ("-1250.5", "0", "-1251"),
        ("1.005", "0.00", "1.01"),
        ("2.675", "0.00", "2.68"),
        ("0.125", "0%", "13%"),
        ("1.005", "0%", "101%"),
        ("12550", "0.00E+00", "1.26E+04"),
    ] {
        assert_eq!(format_number(raw, format), expected, "{raw} {format}");
    }
}

#[test]
fn fraction_formats_round_to_the_requested_denominator() {
    for (raw, format, expected) in [
        ("123.456", "# ?/?", "123 1/2"),
        ("123.456", "# ??/??", "123 26/57"),
        ("123.456", "# ???/???", "123  57/125"),
        ("123.456", "# ?/16", "123 7/16"),
        ("1.25", "# ?/16", "1 4/16"),
        ("1.15", "# ?/10", "1 2/10"),
        ("1.14999999999999", "# ?/10", "1 1/10"),
        ("5e-324", "0/99999", "0/99999"),
        ("0.9999999999999999", "0/99999", "99999/99999"),
        ("-1.15", "?/10", "-12/10"),
        ("0.125", "# ?/4", "1/4"),
        ("1.99", "# ?/?", "2    "),
        ("-1.5", "# ?/?", "-1 1/2"),
        ("-1.5", "# ?/?;(# ?/?)", "(1 1/2)"),
        ("1.5", "?/?", "3/2"),
        ("0.5", "# ??/??", " 1/2 "),
        ("0.5", "?? ?/?", "   1/2"),
        ("0.5", "0? ?/?", "0  1/2"),
        ("0.5", "?0 ?/?", " 0 1/2"),
        ("0.5", "# ?/0??", "1/02 "),
        ("0.5", "# ?/?00", "1/02 "),
        ("1.25", "# ?/16\" kg\"", "1 4/16 kg"),
        ("0.0125", "# ?/16%", "1 4/16%"),
        ("1.25", "# ?/16\"%\"", "1 4/16%"),
        ("0.0115", "# ?/10%", "1 2/10%"),
        ("1250", "# ?/16,\" kg\"", "1 4/16 kg"),
        ("1250", "# ?/16\",\"", "1250     ,"),
        ("1234.25", "#,##0 ?/16\" kg\"", "1,234 4/16 kg"),
        ("999.999", "#,##0 ?/16", "1,000     "),
        ("999.999", "#,##0  0/16", "1,000  0/16"),
        ("1234.25", "#,##0  ?/16", "1,234  4/16"),
        ("1234.25", "#,##0_)?/16", "1,234 4/16"),
        ("1.25", "#_/ ?/16", "1  4/16"),
        ("1.25", "#_0?/16", "1 4/16"),
        ("1.25", "#_??/16", "1 4/16"),
        ("1.25", "#\" / \"?/16", "1 / 4/16"),
        ("1.5", "[$¥-411]# ?/?", "¥1 1/2"),
        ("-1.5", "# ?/?;(\"比率: \"# ?/?)", "(比率: 1 1/2)"),
    ] {
        assert_eq!(number_format::validate(format), Ok(()));
        assert_eq!(format_number(raw, format), expected, "{raw} {format}");
    }
}

#[test]
fn engineering_formats_use_mantissa_width_and_carry_at_the_group_boundary() {
    for (raw, format, expected) in [
        ("12200000", "#0.0E+0", "12.2E+6"),
        ("12345", "##0.0E+0", "12.3E+3"),
        ("0.000123", "##0.0E+00", "123.0E-06"),
        ("999.95", "##0.0E+0", "1.0E+3"),
        ("-12345", "##0.0E-0", "-12.3E3"),
        ("0", "##0.0E+0", "0.0E+0"),
        ("5e-324", "##0.0E+0", "5.0E-324"),
        ("1e308", "##0.0E+0", "100.0E+306"),
        ("5e-324", "0.00E+00", "5.00E-324"),
        ("9.995e307", "0.00E+00", "1.00E+308"),
        ("0.000123", "0.0E-00", "1.2E-04"),
        ("9.995e307", "0.00E+00\" V\"", "1.00E+308 V"),
        ("12345", "##0.0E+0\" Ω\"", "12.3E+3 Ω"),
        ("5e-324", "\"EUR \"0.00E+00", "EUR 5.00E-324"),
        ("-12345", "\"¥\"0.0E+00", "-¥1.2E+04"),
        ("-12345", "0.0E+00;(\"¥\"0.0E+00)", "(¥1.2E+04)"),
        ("12300", "0.0##E+00", "1.23E+04"),
        ("12000", "0.0??E+00", "1.2  E+04"),
        ("12345", "0.0,E+00", "1.2E+01"),
        ("5e-324", "0.0,E+00", "5.0E-327"),
        ("0", "0.0,E+00", "0.0E+00"),
        ("1e308", "0.0E+00%", "1.0E+310%"),
        ("0.0123", "0.00E+00\"%\"", "1.23E-02%"),
        ("0", "0.0E+00%", "0.0E+00%"),
        ("12345000", "#,##0.0E+00", "1,234.5E+04"),
        ("12345000", "#,##0.0,E+00", "1.2E+04"),
        ("12345", "0.0E+00,", "1.2E+01"),
        ("12345", "0.0E+00\",\"", "1.2E+04,"),
    ] {
        assert_eq!(number_format::validate(format), Ok(()));
        assert_eq!(format_number(raw, format), expected, "{raw} {format}");
    }
}

#[test]
fn section_formats_preserve_values_and_formulas_through_save_recovery_and_printing() {
    use calamine::{Data, Reader};
    use wxele::{
        formats,
        layout::{self, Draw, TextEngine},
        model::*,
    };
    let path =
        std::env::temp_dir().join(format!("wxele-format-sections-{}.xlsx", std::process::id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut doc.content {
        let s = &mut ss[0];
        s.default_column_width = 200.;
        for (r, input, format) in [
            (1, "=12.5*100", "#,##0.00;(#,##0.00);\"zero\""),
            (2, "=-12.5*100", "#,##0.00;(#,##0.00);\"zero\""),
            (3, "0", "0;(0);\"zero\""),
            (4, "日本語", "0;(0);\"zero\";\"項目: \"@"),
            (5, "123", ";;;"),
            (6, "=3/2", "# ?/16"),
            (7, "=122*100000", "##0.0E+0"),
            (8, "=995/1000*10^308", "[$¥-411]0.0E+00\"／秒\""),
            (9, "=5*250", "# ?/16,\" kg\""),
        ] {
            s.cells.insert(
                address(r, 1),
                Cell {
                    input: input.into(),
                    style: Style {
                        number_format: format.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
    }
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(ss) = &doc.content else {
            panic!()
        };
        for (r, expected) in [
            (1, "1,250.00"),
            (2, "(1,250.00)"),
            (3, "zero"),
            (4, "項目: 日本語"),
            (5, ""),
            (6, "1 8/16"),
            (7, "12.2E+6"),
            (8, "¥1.0E+308／秒"),
            (9, "1 4/16 kg"),
        ] {
            assert_eq!(ss[0].cells[&address(r, 1)].display, expected);
        }
        let mut independent = calamine::open_workbook_auto(&path).unwrap();
        let range = independent.worksheet_range_at(0).unwrap().unwrap();
        assert_eq!(range.get_value((1, 0)), Some(&Data::Float(-1250.)));
        assert_eq!(
            range.get_value((3, 0)),
            Some(&Data::String("日本語".into()))
        );
        assert_eq!(range.get_value((4, 0)), Some(&Data::Float(123.)));
        assert_eq!(range.get_value((5, 0)), Some(&Data::Float(1.5)));
        assert_eq!(range.get_value((6, 0)), Some(&Data::Float(12_200_000.)));
        let Some(Data::Float(value)) = range.get_value((7, 0)) else {
            panic!("scientific display format changed the cached value type");
        };
        assert!((*value / 1e308 - 0.995).abs() < 1e-14);
        assert_eq!(range.get_value((8, 0)), Some(&Data::Float(1250.)));
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        recovered.recalculate();
        let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
        let text = pages
            .iter()
            .flat_map(|p| &p.draws)
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g.unicode.as_str())
                } else {
                    None
                }
            })
            .collect::<String>();
        assert!(text.contains("(1,250.00)"));
        assert!(text.contains("項目: 日本語"));
        assert!(text.contains("1 8/16"));
        assert!(text.contains("12.2E+6"));
        assert!(text.contains("¥1.0E+308／秒"));
        assert!(text.contains("1 4/16 kg"));
        assert!(!text.contains("123"));
    }
    std::fs::remove_file(path).unwrap();
}
