use wxele::{
    date_format::{DateSystem, format_date},
    model::format_number,
};

#[test]
fn scaling_keeps_date_overflow_and_hash_count_consistent() {
    use wxele::{
        cells::text_draws,
        layout::{Draw, TextEngine},
        model::Cell,
    };
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        value_type: 1,
        ..Cell::default()
    };
    cell.style.number_format = "yyyy-mm-dd".into();
    for (value, width) in [("45292", 100.), ("45292", 48.), ("-1", 48.)] {
        cell.value = value.into();
        cell.display = format_number(value, &cell.style.number_format);
        let mut render = |scale| {
            text_draws(
                &cell,
                &mut engine,
                [0., 0., width * scale, 24. * scale],
                scale,
            )
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
        };
        let normal = render(1.);
        if width == 100. {
            assert_eq!(normal, "2024-01-01");
        } else {
            assert!(
                !normal.is_empty() && normal.chars().all(|c| c == '#'),
                "{normal}"
            );
        }
        for scale in [0.1, 0.5, 2., 4.] {
            assert_eq!(render(scale), normal, "{value}, {width}, {scale}");
        }
    }
}

#[test]
fn formula_engine_calendar_functions_use_the_configured_epoch() {
    use ironcalc_base::{Model, cell::CellValue};
    let mut model = Model::new_empty("epoch", "en", "UTC", "en").unwrap();
    model.set_date_system_1904(true);
    let cases = [
        ("=DATE(1904,1,1)", 0.),
        ("=DATEVALUE(\"1904-02-29\")", 59.),
        ("=YEAR(A1)", 1904.),
        ("=MONTH(A2)", 2.),
        ("=DAY(A2+0.5)", 29.),
        ("=EDATE(A2,1)", 88.),
        ("=EOMONTH(A1,1)", 59.),
        ("=DAY(0)", 1.),
        ("=YEAR(\"1904-02-29\")", 1904.),
        ("=VALUE(\"1904-02-29\")", 59.),
    ];
    for (row, (formula, _)) in cases.iter().enumerate() {
        model
            .set_user_input(0, row as i32 + 1, 1, (*formula).into())
            .unwrap();
    }
    model
        .set_user_input(0, 11, 1, "=INT(NOW())=TODAY()".into())
        .unwrap();
    model.evaluate();
    for (row, (_, expected)) in cases.into_iter().enumerate() {
        let address = format!("Sheet1!A{}", row + 1);
        let actual = model.get_cell_value_by_ref(&address).unwrap();
        assert!(
            matches!(actual, CellValue::Number(value) if value == expected),
            "{address}: {actual:?}"
        );
    }
    let actual = model.get_cell_value_by_ref("Sheet1!A11").unwrap();
    assert!(matches!(actual, CellValue::Boolean(true)), "{actual:?}");
}

#[test]
fn formula_engine_uses_1904_epoch_for_workdays_and_date_differences() {
    use ironcalc_base::{Model, cell::CellValue};
    let mut model = Model::new_empty("epoch", "en", "UTC", "en").unwrap();
    model.set_date_system_1904(true);
    model.set_user_input(0, 1, 2, "3".into()).unwrap();
    model.set_user_input(0, 2, 2, "2".into()).unwrap();
    let cases = [
        ("=WEEKDAY(0)", 6.),
        ("=WEEKNUM(3)", 2.),
        ("=ISOWEEKNUM(3)", 1.),
        ("=WORKDAY(0,1,B1:B1)", 4.),
        ("=WORKDAY.INTL(0,1,7,B2)", 3.),
        ("=NETWORKDAYS(0,4,B1:B1)", 2.),
        ("=NETWORKDAYS.INTL(0,4,7,B2)", 2.),
        ("=DATEDIF(\"1904-01-01\",60,\"M\")", 2.),
        ("=DAYS(60,0)", 60.),
        ("=DAYS360(0,60)", 60.),
        ("=YEARFRAC(0,60,2)", 60. / 360.),
    ];
    for (row, (formula, _)) in cases.iter().enumerate() {
        model
            .set_user_input(0, row as i32 + 1, 1, (*formula).into())
            .unwrap();
    }
    model.evaluate();
    for (row, (_, expected)) in cases.into_iter().enumerate() {
        let address = format!("Sheet1!A{}", row + 1);
        let actual = model.get_cell_value_by_ref(&address).unwrap();
        assert!(
            matches!(actual, CellValue::Number(value) if (value - expected).abs() < 1e-10),
            "{address}: {actual:?}"
        );
    }
}

#[test]
fn financial_calendar_functions_agree_between_workbook_epochs() {
    use ironcalc_base::{Model, cell::CellValue};
    let formulas = [
        ("=COUPNCD(A1,A2,2,1)", 1462.),
        ("=COUPPCD(A1,A2,2,1)", 1462.),
        ("=COUPDAYS(A1,A2,2,1)", 0.),
        ("=PRICE(A1,A2,0.06,0.05,100,2,1)", 0.),
        ("=DURATION(A1,A2,0.06,0.05,2,1)", 0.),
        ("=ACCRINT(A1,A3,A4,0.06,1000,2,1)", 0.),
        ("=ACCRINTM(A1,A4,0.06,1000,1)", 0.),
        ("=TBILLPRICE(A1,A4,0.05)", 0.),
        ("=AMORLINC(1000,A1,A4,100,0,0.1,1)", 0.),
        ("=XNPV(0.05,C1:C2,A1:A2)", 0.),
        ("=XIRR(C1:C2,A1:A2)", 0.),
    ];
    let evaluate = |is_1904| {
        let mut model = Model::new_empty("epoch", "en", "UTC", "en").unwrap();
        model.set_date_system_1904(is_1904);
        model.set_user_input(0, 1, 3, "-100".into()).unwrap();
        model.set_user_input(0, 2, 3, "110".into()).unwrap();
        for (row, input) in [
            "=DATE(1904,1,1)",
            "=DATE(1906,1,1)",
            "=DATE(1904,2,29)",
            "=DATE(1904,3,31)",
        ]
        .into_iter()
        .enumerate()
        {
            model
                .set_user_input(0, row as i32 + 1, 1, input.into())
                .unwrap();
        }
        for (row, (formula, _)) in formulas.iter().enumerate() {
            model
                .set_user_input(0, row as i32 + 1, 2, (*formula).into())
                .unwrap();
        }
        model.evaluate();
        formulas
            .iter()
            .enumerate()
            .map(|(row, (formula, _))| {
                let value = model
                    .get_cell_value_by_ref(&format!("Sheet1!B{}", row + 1))
                    .unwrap();
                let CellValue::Number(number) = value else {
                    panic!("{formula} ({is_1904}): {value:?}")
                };
                number
            })
            .collect::<Vec<_>>()
    };
    let original = evaluate(false);
    let shifted = evaluate(true);
    for ((original, shifted), (formula, offset)) in original.into_iter().zip(shifted).zip(formulas)
    {
        assert!(
            (original - shifted - offset).abs() < 1e-9,
            "{formula}: {original} vs {shifted}"
        );
    }
}

#[test]
fn calendar_formats_keep_order_names_literals_and_excel_leap_day() {
    for (value, format, expected) in [
        ("45292", "dd/mm/yyyy", "01/01/2024"),
        ("45292", "d-mmm-yy", "1-Jan-24"),
        ("45292", "mmmm d, yyyy", "January 1, 2024"),
        ("45292", "[$-411]mmm d dddd", "1月 1 月曜日"),
        (
            "45292",
            "yyyy\"年\"m\"月\"d\"日\" aaaa",
            "2024年1月1日 月曜日",
        ),
        ("60", "yyyy/mm/dd ddd", "1900/02/29 Wed"),
        ("61", "yyyy/mm/dd ddd", "1900/03/01 Thu"),
        ("0", "yyyy-mm-dd", "1900-01-00"),
        ("45292", "yyyy\\y-mm\\m-dd\\d", "2024y-01m-01d"),
    ] {
        assert_eq!(format_number(value, format), expected, "{value} {format}");
    }
}

#[test]
fn month_and_minute_tokens_use_their_time_context() {
    let value = 45292. + (13. * 3600. + 5. * 60. + 9.) / 86400.;
    for (format, expected) in [
        ("yyyy-mm-dd hh:mm:ss", "2024-01-01 13:05:09"),
        ("h:mm:ss AM/PM", "1:05:09 PM"),
        ("h:mm A/P", "1:05 P"),
        ("mm:ss", "05:09"),
        ("mmss.0", "0509.0"),
        ("m/d/yy h:mm", "1/1/24 13:05"),
    ] {
        assert_eq!(
            format_date(value, format, DateSystem::Excel1900).as_deref(),
            Some(expected),
            "{format}"
        );
    }
    assert_eq!(format_number("0", "h:mm AM/PM"), "12:00 AM");
    assert_eq!(format_number("0.5", "h:mm AM/PM"), "12:00 PM");
    assert_eq!(
        format_date(45292. + 13. / 24., "hh:mm", DateSystem::Excel1900).as_deref(),
        Some("13:00")
    );
}

#[test]
fn elapsed_time_and_fractional_seconds_keep_days_and_round_carries() {
    assert_eq!(format_number("1.5", "[h]:mm:ss"), "36:00:00");
    assert_eq!(format_number("1.5", "[mm]:ss"), "2160:00");
    assert_eq!(format_number("1.5", "[ss].00"), "129600.00");
    let value = (3600. + 12.345) / 86400.;
    assert_eq!(
        format_date(value, "hh:mm:ss.000", DateSystem::Excel1900).as_deref(),
        Some("01:00:12.345")
    );
    assert_eq!(
        format_date(
            1. - 0.00001 / 86400.,
            "yyyy-mm-dd hh:mm:ss.000",
            DateSystem::Excel1900
        )
        .as_deref(),
        Some("1900-01-01 00:00:00.000")
    );
}

#[test]
fn unsupported_calendar_directives_and_numeric_formats_are_not_misclassified() {
    for format in [
        "0.00%",
        "0 \"days\"",
        "General",
        "@",
        "[>=1]yyyy-mm-dd",
        "[$-F800]dddd",
        "gggge\"年\"m\"月\"d\"日\"",
        "yyyy-mm-dd;yyyy-mm-dd",
    ] {
        assert_eq!(
            format_date(45292., format, DateSystem::Excel1900),
            None,
            "{format}"
        );
    }
    assert_eq!(format_number("-1", "yyyy-mm-dd"), "####");
    assert_eq!(format_number("2958466", "yyyy-mm-dd"), "####");
}

#[test]
fn japanese_eras_change_on_the_effective_day_and_support_gannen() {
    let epoch = chrono::NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
    for ((year, month, day), expected) in [
        ((1912, 7, 29), "明治45"),
        ((1912, 7, 30), "大正元"),
        ((1926, 12, 24), "大正15"),
        ((1926, 12, 25), "昭和元"),
        ((1989, 1, 7), "昭和64"),
        ((1989, 1, 8), "平成元"),
        ((2019, 4, 30), "平成31"),
        ((2019, 5, 1), "令和元"),
    ] {
        let date = chrono::NaiveDate::from_ymd_opt(year, month, day).unwrap();
        let serial = (date - epoch).num_days().to_string();
        assert_eq!(format_number(&serial, "[$-ja-JP-x-gannen]ggge"), expected);
    }
    assert_eq!(
        format_number("43586", "ggg gg g ee yyyy"),
        "令和 令 R 01 2019"
    );
    assert_eq!(format_number("43586", "[$-409]ee"), "2019");
    assert_eq!(
        format_number("43586", "[$-411]ggge年m月d日"),
        "令和1年5月1日"
    );
}

#[test]
fn date_display_can_represent_both_epochs_without_enabling_1904_calculation() {
    assert_eq!(
        format_date(0., "yyyy-mm-dd ddd", DateSystem::Excel1904).as_deref(),
        Some("1904-01-01 Fri")
    );
    assert_eq!(
        format_date(45292. - 1462., "yyyy-mm-dd", DateSystem::Excel1904),
        format_date(45292., "yyyy-mm-dd", DateSystem::Excel1900)
    );
}

#[test]
fn date_formula_format_survives_save_reopen_recovery_and_print_layout() {
    use wxele::{
        formats,
        layout::{self, Draw, TextEngine},
        model::{Cell, Content, Document, Kind, Style},
    };
    let dir = std::env::temp_dir().join(format!("wxele-dates-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("dates.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut doc.content {
        ss[0].widths.insert(1, 300.);
        ss[0].widths.insert(2, 180.);
        ss[0].cells.insert(
            "A1".into(),
            Cell {
                input: "=DATE(2024,1,1)+TIME(13,5,9)".into(),
                style: Style {
                    number_format: "yyyy-mm-dd hh:mm:ss".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        ss[0].cells.insert(
            "A2".into(),
            Cell {
                input: "43586".into(),
                style: Style {
                    number_format: "[$-ja-JP-x-gannen]ggge\"年\"m\"月\"d\"日\"".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        ss[0].cells.entry("B2".into()).or_default().input =
            r#"="発行日 "&TEXT(A2,"[$-ja-JP-x-gannen]ggge年m月d日")"#.into();
        ss[0].cells.entry("B3".into()).or_default().input = r##"=TEXT(1234.5,"#,##0.00")"##.into();
        for (address, formula) in [
            ("A4", "=DATE(1900,1,1)"),
            ("A5", "=DATE(1900,2,28)"),
            ("A6", "=DATE(1900,2,29)"),
            ("A7", "=DATE(1900,2,30)"),
            ("A8", "=DATEVALUE(\"2/27/1900\")"),
            ("A9", "=EOMONTH(A4,0)"),
            ("A10", "=EOMONTH(A6,0)"),
            ("A11", "=EOMONTH(A7,0)"),
            ("A12", "=EDATE(A9,1)"),
            ("A13", "=EDATE(A6,-1)"),
            ("A14", "=EDATE(DATE(2024,1,31),1.9)"),
        ] {
            let cell = ss[0].cells.entry(address.into()).or_default();
            cell.input = formula.into();
            cell.style.number_format = "yyyy-mm-dd".into();
        }
        for row in 4..=8 {
            ss[0].cells.entry(format!("B{row}")).or_default().input =
                format!("=YEAR(A{row})*10000+MONTH(A{row})*100+DAY(A{row})");
        }
        ss[0].cells.entry("B12".into()).or_default().input = "=EDATE(A9,1E15)".into();
    }
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(ss) = &doc.content else {
            panic!()
        };
        assert_eq!(ss[0].cells["A1"].display, "2024-01-01 13:05:09");
        assert!((ss[0].cells["A1"].number().unwrap() - (45292. + 47109. / 86400.)).abs() < 1e-9);
        let mut engine = TextEngine::default();
        let pages = layout::pages(&doc, &mut engine).unwrap();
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
        assert!(text.contains("2024-01-01 13:05:09"), "{text}");
        for (address, serial, date) in [
            ("A4", 1., "1900-01-01"),
            ("A5", 59., "1900-02-28"),
            ("A6", 60., "1900-02-29"),
            ("A7", 61., "1900-03-01"),
            ("A8", 58., "1900-02-27"),
            ("A9", 31., "1900-01-31"),
            ("A10", 60., "1900-02-29"),
            ("A11", 91., "1900-03-31"),
            ("A12", 60., "1900-02-29"),
            ("A13", 29., "1900-01-29"),
            ("A14", 45351., "2024-02-29"),
        ] {
            assert_eq!(ss[0].cells[address].number(), Some(serial));
            assert_eq!(ss[0].cells[address].display, date);
            assert!(text.contains(date), "{text}");
        }
        assert_eq!(ss[0].cells["B12"].display, "#NUM!");
        for (row, expected) in [
            (4, 19000101.),
            (5, 19000228.),
            (6, 19000229.),
            (7, 19000301.),
            (8, 19000227.),
        ] {
            assert_eq!(ss[0].cells[&format!("B{row}")].number(), Some(expected));
        }
        assert_eq!(ss[0].cells["A2"].display, "令和元年5月1日");
        assert_eq!(ss[0].cells["B2"].display, "発行日 令和元年5月1日");
        assert_eq!(ss[0].cells["B3"].display, "1,234.50");
        assert!(text.contains("令和元年5月1日"), "{text}");
        assert!(text.contains("発行日 令和元年5月1日"), "{text}");
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        recovered.recalculate();
        let Content::Sheets(ss) = &recovered.content else {
            panic!()
        };
        assert_eq!(ss[0].cells["A1"].display, "2024-01-01 13:05:09");
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn builtin_time_formats_are_loaded_instead_of_becoming_general_numbers() {
    use wxele::{
        formats::{self, Package},
        model::{Cell, Content, Document, Kind},
    };
    let path = std::env::temp_dir().join(format!("wxele-builtin-time-{}.xlsx", std::process::id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut doc.content {
        ss[0].cells.insert(
            "A1".into(),
            Cell {
                input: "1.5".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut doc, &path).unwrap();
    for (id, expected) in [
        (18, "12:00 PM"),
        (19, "12:00:00 PM"),
        (20, "12:00"),
        (21, "12:00:00"),
        (22, "1/1/00 12:00"),
        (45, "00:00"),
        (46, "36:00:00"),
        (47, "0000.0"),
    ] {
        let mut package = Package::read(&path).unwrap();
        let mut styles = package.get("xl/styles.xml").unwrap();
        for xf in styles.child_mut("cellXfs").unwrap().elements_mut() {
            xf.set("numFmtId", &id.to_string());
        }
        package.put("xl/styles.xml", &styles);
        package.write(&path).unwrap();
        let loaded = formats::open(&path).unwrap();
        let Content::Sheets(ss) = &loaded.content else {
            panic!()
        };
        assert_eq!(ss[0].cells["A1"].display, expected, "builtin {id}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xlsx_1904_dates_survive_edit_save_and_reopen() {
    use wxele::{
        formats::{self, Package},
        layout::{self, Draw, TextEngine},
        model::{Content, Document, Kind},
    };
    let path = std::env::temp_dir().join(format!("wxele-1904-{}.xlsx", std::process::id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    doc.date_system = DateSystem::Excel1904;
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (row, input) in [
        (1, "0"),
        (2, "=DATE(1904,2,29)"),
        (3, "=EDATE(A2,1)"),
        (4, "=TEXT(A2,\"yyyy-mm-dd\")"),
    ] {
        let cell = sheets[0].ensure_cell(row, 1);
        cell.input = input.into();
        if row < 4 {
            cell.style.number_format = "yyyy-mm-dd".into();
        }
    }
    sheets[0].widths.insert(1, 100.);
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for (input, value, display) in [
        ("=EDATE(A2,1)", "88", "1904-03-29"),
        ("=EOMONTH(A2,1)", "90", "1904-03-31"),
    ] {
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 1).input = input.into();
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert_eq!(doc.date_system, DateSystem::Excel1904);
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        for (row, expected_value, expected_display) in [
            (1, "0", "1904-01-01"),
            (2, "59", "1904-02-29"),
            (3, value, display),
            (4, "1904-02-29", "1904-02-29"),
        ] {
            let cell = sheets[0].cell(row, 1).unwrap();
            assert_eq!(cell.value, expected_value);
            assert_eq!(cell.display, expected_display);
        }
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let text: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains(display), "{text}");
    }
    let book = Package::read(&path)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    assert_eq!(
        book.child("workbookPr").unwrap().attr("date1904"),
        Some("1")
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn xls_preserves_1904_dates_across_edit_print_and_xlsx_conversion() {
    use calamine::{Xls, open_workbook};
    use wxele::{
        formats::{self, Package},
        layout::{self, Draw, TextEngine},
        model::{Content, Document, Kind},
    };

    let xls = std::env::temp_dir().join(format!("wxele-1904-{}.xls", std::process::id()));
    let xlsx = xls.with_file_name(format!("wxele-from-xls-1904-{}.xlsx", std::process::id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    doc.date_system = DateSystem::Excel1904;
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (row, input) in [(1, "0"), (2, "=DATE(1904,2,28)"), (3, "=DAY(A2)")] {
        let cell = sheets[0].ensure_cell(row, 1);
        cell.input = input.into();
        if row < 3 {
            cell.style.number_format = "yyyy-mm-dd".into();
        }
    }
    sheets[0].widths.insert(1, 100.);
    formats::save(&mut doc, &xls).unwrap();

    let mut doc = formats::open(&xls).unwrap();
    assert_eq!(doc.date_system, DateSystem::Excel1904);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cell(2, 1).unwrap().display, "1904-02-28");
    sheets[0].ensure_cell(2, 1).input = "=DATE(1904,2,29)".into();
    formats::save(&mut doc, &xls).unwrap();

    let book: Xls<_> = open_workbook(&xls).unwrap();
    assert!(book.has_1904_epoch());
    let mut doc = formats::open(&xls).unwrap();
    formats::save(&mut doc, &xlsx).unwrap();
    let workbook = Package::read(&xlsx)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    assert_eq!(
        workbook.child("workbookPr").unwrap().attr("date1904"),
        Some("1")
    );
    for doc in [doc, formats::open(&xlsx).unwrap()] {
        assert_eq!(doc.date_system, DateSystem::Excel1904);
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        for (row, input, value, display) in [
            (1, "0", "0", "1904-01-01"),
            (2, "=DATE(1904,2,29)", "59", "1904-02-29"),
            (3, "=DAY(A2)", "29", "29"),
        ] {
            let cell = sheets[0].cell(row, 1).unwrap();
            assert_eq!(cell.input, input);
            assert_eq!(cell.value, value);
            assert_eq!(cell.display, display);
        }
        let pages = layout::print_pages_for(
            &doc,
            &mut TextEngine::default(),
            layout::PrintScope::Workbook,
        )
        .unwrap();
        let text: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("1904-02-29"), "{text}");
    }
    std::fs::remove_file(xls).unwrap();
    std::fs::remove_file(xlsx).unwrap();
}

#[test]
fn xlsx_iso_dates_supply_numeric_values_and_keep_unedited_source() {
    use wxele::{
        formats::{self, Package},
        model::{Content, Document, Kind},
    };
    let path = std::env::temp_dir().join(format!("wxele-iso-date-{}.xlsx", std::process::id()));
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (address, input) in [("A1", "1"), ("A2", "2"), ("A3", "=A1+1")] {
        sheets[0].cells.entry(address.into()).or_default().input = input.into();
    }
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let data = root.child_mut("sheetData").unwrap();
    let values = ["2024-01-01", "2024-01-02T10:30:00+02:00"];
    for (row, value) in data.elements_mut().zip(values) {
        let cell = row.child_mut("c").unwrap();
        cell.set("t", "d");
        *cell.child_mut("v").unwrap() = cell.value_child("v", value);
    }
    package.put(part, &root);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cells["A1"].display, "2024-01-01");
    assert_eq!(sheets[0].cells["A2"].display, "2024-01-02 08:30:00");
    assert_eq!(sheets[0].cells["A3"].value, "45293");
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path).unwrap().get(part).unwrap();
    for (row, value) in root.child("sheetData").unwrap().elements().zip(values) {
        let cell = row.child("c").unwrap();
        assert_eq!(cell.attr("t"), Some("d"));
        assert_eq!(cell.child("v").unwrap().text(), value);
    }
    std::fs::remove_file(path).unwrap();
}
