use wxele::{
    layout::{self, Draw, Page, PrintScope, TextEngine},
    model::*,
};
fn ss(d: &mut Document) -> &mut Vec<Sheet> {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    s
}

#[test]
fn worksheet_unicode_functions_accept_ranges_and_arrays_after_xlsx_roundtrip() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.widths.insert(2, 180.);
    sheet.ensure_cell(1, 1).input = "日本語".into();
    sheet.ensure_cell(2, 1).input = "😀絵文字".into();
    sheet.ensure_cell(3, 1).input = "=1/0".into();
    sheet.ensure_cell(1, 3).input = "1".into();
    sheet.ensure_cell(2, 3).input = "2".into();
    sheet.ensure_cell(1, 4).input = "日本".into();
    sheet.ensure_cell(2, 4).input = "Tiếng Việt".into();
    for (index, formula) in [
        "=INDEX(UNICODE(A1:A3),1)",
        "=INDEX(UNICODE(A1:A3),2)",
        "=INDEX(UNICODE(A1:A3),3)",
        "=INDEX(UNICHAR({26085,128512}),1,2)",
        "=INDEX(UNICHAR({26085,55296}),1,2)",
        "=INDEX(UNICODE(A1:A4),4)",
        "=UNICHAR(26085)&\"UNICODE(😀)\"&_xlfn.UNICHAR(128512)",
        "=textjoin(\"-\",TRUE,\"中文\",\"한국어\")",
        "=IFNA(XLOOKUP(2,C1:C2,D1:D2),\"missing\")",
        "=SUM(INDEX(SORT({3;1;2}),1),2)",
        r#"=LET(phrase,A1,LAMBDA(s,s&phrase&UNICHAR(128512))("越"))"#,
        "=LET(amount,7,LAMBDA(amount,amount*2)(3)+amount)",
        r#"=_xlfn.LET(_xlpm.note,"LAMBDA(😀)",_xlpm.note)"#,
    ]
    .into_iter()
    .enumerate()
    {
        sheet.ensure_cell(index as u32 + 1, 2).input = formula.into();
    }
    let path = std::env::temp_dir().join(format!(
        "wxele-unicode-formulas-{}.xlsx",
        std::process::id()
    ));
    wxele::formats::save(&mut doc, &path).unwrap();
    let reopened = wxele::formats::open(&path);
    let package = wxele::formats::Package::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let worksheet_part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .unwrap();
    let worksheet = package.get(worksheet_part).unwrap();
    let formula = |address| {
        worksheet
            .child("sheetData")
            .unwrap()
            .elements()
            .flat_map(|row| row.elements())
            .find(|cell| cell.attr("r") == Some(address))
            .unwrap()
            .child("f")
            .unwrap()
            .text()
    };
    assert_eq!(formula("B1"), "INDEX(_xlfn.UNICODE(A1:A3),1)");
    assert_eq!(formula("B4"), "INDEX(_xlfn.UNICHAR({26085,128512}),1,2)");
    assert_eq!(
        formula("B7"),
        "_xlfn.UNICHAR(26085)&\"UNICODE(😀)\"&_xlfn.UNICHAR(128512)"
    );
    assert_eq!(
        formula("B8"),
        "_xlfn.TEXTJOIN(\"-\",TRUE,\"中文\",\"한국어\")"
    );
    assert_eq!(
        formula("B9"),
        "_xlfn.IFNA(_xlfn.XLOOKUP(2,C1:C2,D1:D2),\"missing\")"
    );
    assert_eq!(formula("B10"), "SUM(INDEX(_xlfn._xlws.SORT({3;1;2}),1),2)");
    assert_eq!(
        formula("B11"),
        r#"_xlfn.LET(_xlpm.phrase,A1,_xlfn.LAMBDA(_xlpm.s,_xlpm.s&_xlpm.phrase&_xlfn.UNICHAR(128512))("越"))"#
    );
    assert_eq!(
        formula("B12"),
        "_xlfn.LET(_xlpm.amount,7,_xlfn.LAMBDA(_xlpm.amount,_xlpm.amount*2)(3)+_xlpm.amount)"
    );
    assert_eq!(
        formula("B13"),
        r#"_xlfn.LET(_xlpm.note,"LAMBDA(😀)",_xlpm.note)"#
    );
    for mut book in [doc, reopened.unwrap()] {
        book.recalculate();
        let sheet = &ss(&mut book)[0];
        for (i, expected) in [
            "26085",
            "128512",
            "#DIV/0!",
            "😀",
            "#N/A",
            "#VALUE!",
            "日UNICODE(😀)😀",
            "中文-한국어",
            "Tiếng Việt",
            "3",
            "越日本語😀",
            "13",
            "LAMBDA(😀)",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(sheet.cell(i as u32 + 1, 2).unwrap().value, expected);
        }
        let pages = layout::pages(&book, &mut TextEngine::default()).unwrap();
        let text: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("128512"), "{text}");
        assert!(text.contains("越日本語😀"), "{text}");
        assert_eq!(text.matches('😀').count(), 6, "{text}");
    }
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = ss(&mut d);
    s[0].name = "First".into();
    s.push(Sheet::new("Second"));
    s.push(Sheet::new("Hidden"));
    s[2].visibility = SheetVisibility::Hidden;
    for (i, a, input) in [
        (0, "A1", "WHOLE"),
        (0, "B2", "SELECTED 😀"),
        (0, "C2", "=Hidden!A1+Second!A2"),
        (0, "B3", "日本語 中文 한국어 Tiếng Việt"),
        (0, "C3", "1.25"),
        (1, "A1", "OTHER"),
        (1, "A2", "5"),
        (2, "A1", "7"),
    ] {
        s[i].cells.insert(
            a.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    s[0].print.range = "A1:A1".into();
    s[0].print.repeat_rows = "1:1".into();
    s[0].print.repeat_columns = "A:A".into();
    s[0].widths.extend([(1, 100.), (2, 180.), (3, 100.)]);
    s[0].print.footer = "&P / &N".into();
    s[1].print.range = "A1:A2".into();
    d.recalculate();
    d
}

#[test]
fn selection_fit_does_not_reserve_repeating_titles() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.print.custom_paper = Some([200., 200.]);
    sheet.print.margin = 10.;
    sheet.print.fit_width = true;
    sheet.print.fit_pages = Some([1, 1]);
    sheet.print.repeat_columns = "A:A".into();
    sheet.print.repeat_rows = "1:1".into();
    sheet.widths.insert(1, 2000.);
    sheet.heights.insert(1, 2000.);
    sheet.ensure_cell(2, 2).input = "Selected".into();
    doc.recalculate();
    let pages = layout::pages_for(
        &doc,
        &mut TextEngine::default(),
        PrintScope::Selection {
            sheet: 0,
            area: (2, 2, 2, 2),
        },
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(text(&pages), "Selected");
}

#[test]
fn workbook_print_omits_empty_sheets_without_numbering_them() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let mut data = Sheet::new("データ");
    data.ensure_cell(1, 1).input = "東京".into();
    data.print.header = "&P/&N".into();
    let mut explicit = Sheet::new("明示範囲");
    explicit.print.range = "A1:A1".into();
    let mut header = Sheet::new("ヘッダー");
    header.print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        first_header: "&P/&N".into(),
        ..Default::default()
    });
    *ss(&mut doc) = vec![
        Sheet::new("空白先頭"),
        data,
        Sheet::new("空白中間"),
        explicit,
        header,
        Sheet::new("空白末尾"),
    ];
    doc.recalculate();
    let mut engine = TextEngine::default();
    for pages in [
        layout::pages_for(&doc, &mut engine, PrintScope::Workbook).unwrap(),
        layout::print_pages_for(&doc, &mut engine, PrintScope::Sheets(&[0, 1, 2, 3, 4, 5]))
            .unwrap(),
    ] {
        let labels: Vec<_> = pages.iter().map(|page| page.label.as_str()).collect();
        assert_eq!(labels, ["データ", "明示範囲", "ヘッダー"]);
        assert!(text(&pages[..1]).contains("1/3"));
        assert_eq!(text(&pages[2..]), "3/3");
    }
    assert_eq!(
        layout::pages_for(&doc, &mut engine, PrintScope::Sheet(0))
            .unwrap()
            .len(),
        1
    );
    assert!(layout::pages_for(&doc, &mut engine, PrintScope::Sheets(&[0, 2])).is_err());
}

#[test]
fn omitted_blank_worksheet_does_not_consume_the_last_print_page_slot() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let mut report = Sheet::new("帳票");
    report.print.range = "A1:A2000".into();
    report.print.fit_width = false;
    report.print.row_breaks = (1..2000).collect();
    *ss(&mut doc) = vec![report, Sheet::new("空白")];
    let mut engine = TextEngine::default();
    let pages = layout::pages_for(&doc, &mut engine, PrintScope::Workbook).unwrap();
    assert_eq!(pages.len(), 2000);
    assert!(pages.iter().all(|page| page.label == "帳票"));

    ss(&mut doc)[1].print.header = "印刷対象".into();
    let error = layout::pages_for(&doc, &mut engine, PrintScope::Workbook).unwrap_err();
    assert!(error.contains("2000"));
}

#[test]
fn workbook_print_only_counts_the_header_variant_that_will_be_printed() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let even_only = |name| {
        let mut sheet = Sheet::new(name);
        sheet.print.header_footer_variants = Some(HeaderFooterVariants {
            different_odd_even: true,
            even_header: "&P/&N".into(),
            ..Default::default()
        });
        sheet
    };
    let mut data = Sheet::new("集計");
    data.print.range = "A1".into();
    data.print.header = "&P/&N".into();
    let first = data.clone();
    let mut final_sheet = data;
    final_sheet.name = "合計".into();
    let mut odd_restart = even_only("奇数指定");
    odd_restart.print.first_page_number = Some(7);
    let mut first_variant = even_only("先頭は空白");
    first_variant.print.first_page_number = Some(8);
    first_variant
        .print
        .header_footer_variants
        .as_mut()
        .unwrap()
        .different_first = true;
    let mut formatting_only = Sheet::new("ヘッダー書式のみ");
    formatting_only.print.header = "&L&B&14".into();
    let mut missing_picture = Sheet::new("画像なし");
    missing_picture.print.footer = "&C&G".into();
    *ss(&mut doc) = vec![
        even_only("奇数ページでは空白"),
        formatting_only,
        first,
        missing_picture,
        even_only("偶数ページのヘッダー"),
        odd_restart,
        first_variant,
        final_sheet,
    ];
    let pages =
        layout::print_pages_for(&doc, &mut TextEngine::default(), PrintScope::Workbook).unwrap();
    assert_eq!(
        pages
            .iter()
            .map(|page| page.label.as_str())
            .collect::<Vec<_>>(),
        ["集計", "偶数ページのヘッダー", "合計"]
    );
    for (page, value) in pages.iter().zip(["1/3", "2/3", "3/3"]) {
        assert_eq!(text(std::slice::from_ref(page)), value);
    }
}

#[test]
fn end_notes_do_not_add_a_blank_worksheet_page_when_they_are_the_only_output() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.print.print_notes = PrintNotes::AtEnd;
    sheet.print.grid = true;
    sheet.print.footer = "&P/&N".into();
    let mut sheet = serde_json::to_value(sheet).unwrap();
    sheet["legacy_notes"] = serde_json::json!({"B2": {"author": "", "text": "Note"}});
    ss(&mut doc)[0] = serde_json::from_value(sheet).unwrap();
    let pages = layout::pages_for(&doc, &mut TextEngine::default(), PrintScope::Sheet(0)).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(text(&pages), "B2Note1/1");
    let mut engine = TextEngine::default();
    let pages = layout::print_pages_for(&doc, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(text(&pages), "B2Note1/1");
    let pdf_path =
        std::env::temp_dir().join(format!("wxele-print-notes-{}.pdf", std::process::id()));
    wxele::pdf::export(&pages, &mut engine, &pdf_path).unwrap();
    let pdf = std::fs::read(&pdf_path).unwrap();
    std::fs::remove_file(&pdf_path).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&pdf)
            .matches("/Type /Page\n")
            .count(),
        1
    );

    let pages = layout::pages_for(
        &doc,
        &mut TextEngine::default(),
        PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 1),
        },
    )
    .unwrap();
    assert_eq!(text(&pages), "1/1");
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Line { .. }))
    );
}

#[test]
fn independent_header_margins_fit_narrow_custom_paper() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.print.margin = 10.;
    sheet.print.header = "&L左&C中&R右".into();
    sheet.print.header_align_with_margins = false;
    for (width, expected_left, expected_width) in
        [(90., 10., 70.), (110., 10., 90.), (125., 50.4, 24.2)]
    {
        ss(&mut doc)[0].print.custom_paper = Some([width, 200.]);
        let pages =
            layout::pages_for(&doc, &mut TextEngine::default(), PrintScope::Sheet(0)).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(text(&pages), "左中右");
        assert!(pages[0].draws.iter().any(|draw| {
            matches!(draw, Draw::Clip { x, w, y: 0., .. }
                if (*x - expected_left).abs() < 0.001 && (*w - expected_width).abs() < 0.001)
        }));
    }
}
fn text(pages: &[Page]) -> String {
    pages
        .iter()
        .flat_map(|p| &p.draws)
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.unicode.as_str())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn automatic_print_grid_does_not_extend_to_distant_shapes() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.default_column_width = 40.;
    sheet.print.custom_paper = Some([100., 100.]);
    sheet.print.margin = 10.;
    sheet.print.grid = true;
    sheet.gridline_color = Some([51, 102, 153]);
    sheet.ensure_cell(1, 1).input = "Data".into();
    let mut shape = Shape::new(
        "Shape beyond the data",
        "rect",
        DrawingAnchor::Absolute {
            x: 90.,
            y: 3.,
            width: 10.,
            height: 8.,
        },
        0,
    );
    shape.fill = Some([120, 60, 30, 255]);
    sheet.shapes.push(shape);
    doc.recalculate();
    let mut engine = TextEngine::default();
    let grid_lines = |page: &Page| {
        page.draws
            .iter()
            .filter(|draw| {
                matches!(
                    draw,
                    Draw::Line {
                        color: [51, 102, 153],
                        ..
                    }
                )
            })
            .count()
    };
    let pages = layout::pages_for(&doc, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(grid_lines(&pages[0]), 4);
    assert_eq!(grid_lines(&pages[1]), 0);
    assert!(pages[1].draws.iter().any(|draw| matches!(
        draw,
        Draw::Path {
            fill: Some([120, 60, 30, 255]),
            ..
        }
    )));
    ss(&mut doc)[0].print.range = "A1:C1".into();
    let pages = layout::pages_for(&doc, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(grid_lines(&pages[1]), 4);
}

#[test]
fn selection_print_clips_overlapping_shapes_and_honors_hidden_objects() {
    let mut doc = book();
    let sheet = &mut ss(&mut doc)[0];
    for (x, color) in [(90., [120, 60, 30, 255]), (5., [5, 60, 120, 255])] {
        let mut shape = Shape::new(
            "Print selection",
            "rect",
            DrawingAnchor::Absolute {
                x,
                y: sheet.row_y(2),
                width: 25.,
                height: 12.,
            },
            0,
        );
        shape.fill = Some(color);
        sheet.shapes.push(shape);
    }
    let scope = PrintScope::Selection {
        sheet: 0,
        area: (2, 2, 2, 2),
    };
    let mut engine = TextEngine::default();
    let paints = |pages: &[Page], color| {
        pages.iter().any(|page| {
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Path { fill: Some(fill), .. } if *fill == color))
        })
    };
    let pages = layout::print_pages_for(&doc, &mut engine, scope).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(paints(&pages, [120, 60, 30, 255]));
    assert!(!paints(&pages, [5, 60, 120, 255]));
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let painted_columns: Vec<_> = pixels
        .chunks_exact(4)
        .enumerate()
        .filter_map(|(index, pixel)| {
            (pixel == [120, 60, 30, 255]).then_some(index % width as usize)
        })
        .collect();
    let left = *painted_columns.iter().min().unwrap();
    let right = *painted_columns.iter().max().unwrap();
    assert!(
        (14..=15).contains(&(right - left + 1)),
        "only the 15-point overlap should print"
    );
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Clip { .. }))
    );

    doc.sheet_object_display = SheetObjectDisplay::Hidden;
    let pages = layout::print_pages_for(&doc, &mut engine, scope).unwrap();
    assert!(!paints(&pages, [120, 60, 30, 255]));
    assert!(text(&pages).contains("SELECTED"));
}

#[test]
fn new_sheets_print_at_actual_size_until_fit_is_selected() {
    let mut engine = TextEngine::default();
    for extension in ["xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-print-scale-{}.{extension}",
            std::process::id()
        ));
        let mut doc = Document::new(Kind::Spreadsheet);
        let sheet = &mut ss(&mut doc)[0];
        sheet.widths.extend([(1, 360.), (2, 360.)]);
        sheet.ensure_cell(1, 1).input = "LEFT".into();
        sheet.ensure_cell(1, 2).input = "RIGHT".into();
        assert!(!sheet.print.fit_width);
        assert_eq!(sheet.print.scale, 1.);
        for fit in [false, true] {
            let print = &mut ss(&mut doc)[0].print;
            print.fit_width = fit;
            print.fit_pages = Some([1, 0]);
            wxele::formats::save(&mut doc, &path).unwrap();
            doc = wxele::formats::open(&path).unwrap();
            assert_eq!(ss(&mut doc)[0].print.fit_width, fit);
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(pages.len(), if fit { 1 } else { 2 });
            assert_eq!(text(&pages), "LEFTRIGHT");
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn manual_break_inside_repeating_rows_does_not_duplicate_the_title_cells() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.print.range = "A1:A4".into();
    sheet.print.fit_width = false;
    sheet.print.repeat_rows = "1:2".into();
    sheet.print.row_breaks = vec![1, 3];
    for (row, value) in [(1, "ONE"), (2, "TWO"), (3, "BODY"), (4, "END")] {
        sheet.ensure_cell(row, 1).input = value.into();
    }
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let contents: Vec<_> = pages
        .iter()
        .map(|page| text(std::slice::from_ref(page)))
        .collect();
    assert_eq!(contents, ["ONE", "ONETWOBODY", "ONETWOEND"]);
}

#[test]
fn hidden_bands_between_partial_breaks_keep_print_titles_in_both_formats() {
    for extension in ["xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-breaks-with-titles-{}.{extension}",
            std::process::id()
        ));
        let mut doc = Document::new(Kind::Spreadsheet);
        let sheet = &mut ss(&mut doc)[0];
        sheet.print.range = "A1:D4".into();
        sheet.print.repeat_rows = "1:1".into();
        sheet.print.repeat_columns = "A:A".into();
        sheet.print.fit_width = false;
        sheet.print.over_then_down = true;
        sheet.hidden_rows.extend([2, 3]);
        sheet.hidden_columns.extend([2, 3]);
        let breaks = vec![
            PartialPageBreak {
                position: 1,
                first: 1,
                last: 2,
            },
            PartialPageBreak {
                position: 3,
                first: 3,
                last: 4,
            },
        ];
        sheet.print.partial_row_breaks = breaks.clone();
        sheet.print.partial_column_breaks = breaks;
        for (row, column, input) in [
            (1, 1, "表"),
            (1, 4, "列"),
            (4, 1, "行"),
            (4, 4, "値"),
            (2, 1, "隠"),
            (1, 3, "秘"),
        ] {
            sheet.ensure_cell(row, column).input = input.into();
        }
        doc.recalculate();
        wxele::formats::save(&mut doc, &path).unwrap();
        let reopened = wxele::formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let reopened = reopened.unwrap();
        let pages =
            layout::print_pages_for(&reopened, &mut TextEngine::default(), PrintScope::Workbook)
                .unwrap();
        let contents: Vec<_> = pages
            .iter()
            .map(|page| text(std::slice::from_ref(page)))
            .collect();
        assert_eq!(contents, ["表", "表列", "表行", "表列行値"], "{extension}");
    }
}

#[test]
fn inferred_print_area_trims_only_the_blank_tail_in_page_order() {
    let mut d = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut d)[0];
    sheet.print.fit_width = false;
    sheet.print.grid = false;
    sheet.print.row_breaks.push(2);
    sheet.print.column_breaks.push(2);
    sheet.ensure_cell(1, 1).input = "START".into();
    sheet.ensure_cell(3, 1).input = "DOWN".into();
    sheet.ensure_cell(1, 3).input = "ACROSS".into();
    d.recalculate();
    let mut engine = TextEngine::default();
    for (across_first, second, third) in [(false, "DOWN", "ACROSS"), (true, "ACROSS", "DOWN")] {
        ss(&mut d)[0].print.over_then_down = across_first;
        let pages = layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).unwrap();
        assert_eq!(pages.len(), 3);
        assert_eq!(text(&pages[1..2]), second);
        assert_eq!(text(&pages[2..3]), third);
    }

    ss(&mut d)[0].print.range = "A1:C3".into();
    let explicit = layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(explicit.len(), 4);
    assert!(text(&explicit[3..]).is_empty());

    let sheet = &mut ss(&mut d)[0];
    sheet.print.range.clear();
    sheet.ensure_cell(3, 3).input = "=EXP(1000)".into();
    sheet.print.errors = PrintErrors::Blank;
    d.recalculate();
    let error = ss(&mut d)[0].cell(3, 3).unwrap();
    assert_eq!((error.value_type, error.value.as_str()), (16, "#NUM!"));
    let hidden_error = layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(hidden_error.len(), 3);
    ss(&mut d)[0].print.errors = PrintErrors::Dash;
    let visible_error = layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(visible_error.len(), 4);
    assert_eq!(text(&visible_error[3..]), "--");

    for (formula, expected) in [
        ("=POWER(2,1024)", "#NUM!"),
        ("=2^1024", "#NUM!"),
        ("=POWER(0,-1)", "#DIV/0!"),
        ("=1E308+1E308", "#NUM!"),
        ("=1E308-(-1E308)", "#NUM!"),
        ("=1E308*2", "#NUM!"),
        ("=1E308/0.5", "#NUM!"),
        ("=IFERROR(1E308*2,1/0)", "#DIV/0!"),
        ("=INDEX({1E308,3}*2,1,1)", "#NUM!"),
        ("=SUM(1E308,1E308)", "#NUM!"),
        ("=PRODUCT(1E308,2)", "#NUM!"),
        ("=SUMSQ(1E308)", "#NUM!"),
        ("=SUBTOTAL(9,1E308,1E308)", "#NUM!"),
        ("=SUBTOTAL(11,-1E308,1E308)", "#NUM!"),
        ("=VAR.P(-1E308,1E308)", "#NUM!"),
        ("=VARA(-1E308,1E308)", "#NUM!"),
        ("=VARPA(-1E308,1E308)", "#NUM!"),
        ("=VARA(1,\"文字\")", "#VALUE!"),
        ("=VAR.S(1,\"文字\")", "#VALUE!"),
        ("=SUMPRODUCT({1E308},{2})", "#NUM!"),
    ] {
        ss(&mut d)[0].ensure_cell(3, 3).input = formula.into();
        d.recalculate();
        let path =
            std::env::temp_dir().join(format!("wxele-print-power-{}.xlsx", std::process::id()));
        // Each round trip deletes its temporary output. Preserve the in-memory
        // source so subsequent iterations do not overwrite a missing original.
        wxele::formats::save(&mut d.clone(), &path).unwrap();
        let mut reopened = wxele::formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        reopened.recalculate();
        let cell = ss(&mut reopened)[0].cell(3, 3).unwrap();
        assert_eq!((cell.value_type, cell.value.as_str()), (16, expected));
    }
    ss(&mut d)[0].ensure_cell(3, 3).input = "=SUM(IFERROR({1E308,3}*2,10))".into();
    d.recalculate();
    assert_eq!(ss(&mut d)[0].cell(3, 3).unwrap().number(), Some(16.));
    for (formula, expected) in [
        ("=PRODUCT(1E308,2,0.25)", 5e307),
        ("=PRODUCT(1E-200,1E-200,1E200)", 1e-200),
        ("=PRODUCT(1E308,2,0)", 0.),
        ("=SUBTOTAL(6,1E308,2,0.25)", 5e307),
        ("=SUBTOTAL(8,-1E308,1E308)", 1e308),
        ("=STDEV.P(-1E308,1E308)", 1e308),
        ("=VAR.P(2^52,2^52+1,2^52+2)", 2. / 3.),
        ("=SUBTOTAL(11,2^52,2^52+1,2^52+2)", 2. / 3.),
        ("=SUBTOTAL(107,2^52+2,2^52,2^52+1)", 1.),
        ("=VAR.S(2^52+2,2^52,2^52+1)", 1.),
        ("=STDEVPA(-1E308,1E308)", 1e308),
        ("=STDEVA(-1E308,1E308)", 2_f64.sqrt() * 1e308),
        ("=VARA(TRUE,FALSE,\"3\")", 7. / 3.),
        ("=VARPA(TRUE,FALSE,\"3\")", 14. / 9.),
        ("=STDEVA(TRUE,FALSE,\"3\")", (7_f64 / 3.).sqrt()),
        ("=STDEVPA(TRUE,FALSE,\"3\")", (14_f64 / 9.).sqrt()),
        ("=VAR.S(TRUE,FALSE,\"3\")", 7. / 3.),
        ("=VAR.P(TRUE,FALSE,\"3\")", 14. / 9.),
        ("=STDEV.S(TRUE,FALSE,\"3\")", (7_f64 / 3.).sqrt()),
        ("=STDEV.P(TRUE,FALSE,\"3\")", (14_f64 / 9.).sqrt()),
        ("=STDEV.S(1E308,1E308)", 0.),
        ("=VAR.S(-1E154,1E154,0)", 1e308),
        ("=SUBTOTAL(10,-1E154,1E154,0)", 1e308),
        ("=SUMPRODUCT({1E308},{2},{0.25})", 5e307),
        ("=SUMPRODUCT({1E308,1E308,-1E308},{1,1,1})", 1e308),
        ("=SUMPRODUCT({1E308,3,-1E308},{2,2,2})", 6.),
        ("=SUMPRODUCT({1E308,-1E308,3},{4,2,2},{1,2,1})", 6.),
        ("=SUM(1E308,1E308,-1E308)", 1e308),
        ("=SUM({1E308,1E308,1,-1E308,-1E308})", 1.),
        ("=AVERAGE(1E308,1E308)", 1e308),
        ("=AVERAGEA(1E308,1E308)", 1e308),
        ("=AVERAGEA(TRUE,FALSE,A1,5)", 1.5),
        ("=AVERAGE(-1E308,-1E308,1E308,1E308)", 0.),
    ] {
        ss(&mut d)[0].ensure_cell(3, 3).input = formula.into();
        d.recalculate();
        let actual = ss(&mut d)[0].cell(3, 3).unwrap().number().unwrap();
        assert!((actual - expected).abs() <= expected.abs() * 1e-14);
    }
    for (function, expected) in [
        ("VARA", 2.),
        ("VARPA", 1.5),
        ("STDEVA", 2_f64.sqrt()),
        ("STDEVPA", 1.5_f64.sqrt()),
        ("VAR.P", 0.),
        ("STDEV.P", 0.),
    ] {
        let sheet = &mut ss(&mut d)[0];
        for (row, input) in [(1, "文字"), (2, "TRUE"), (3, "FALSE"), (4, "3")] {
            sheet.ensure_cell(row, 6).input = input.into();
        }
        sheet.ensure_cell(3, 3).input = format!("={function}(F1:F4)");
        d.recalculate();
        let actual = ss(&mut d)[0].cell(3, 3).unwrap().number().unwrap();
        assert!((actual - expected).abs() < 1e-14, "{function}: {actual}");
    }
    ss(&mut d)[0].cells.remove("F4");
    for formula in [
        "=AVERAGEIF(F1:F3,\">0\")",
        "=AVERAGEIFS(F1:F3,F1:F3,\">0\")",
        "=SUMIF(F1:F3,\"<>0\")",
        "=SUMIFS(F1:F3,F1:F3,\"<>0\")",
        "=SUBTOTAL(9,F1:F3)",
    ] {
        let sheet = &mut ss(&mut d)[0];
        for (row, input) in [(1, "1E308"), (2, "1E308"), (3, "-1E308")] {
            sheet.ensure_cell(row, 6).input = input.into();
        }
        sheet.ensure_cell(3, 3).input = formula.into();
        d.recalculate();
        assert_eq!(ss(&mut d)[0].cell(3, 3).unwrap().number(), Some(1e308));
    }
    ss(&mut d)[0].ensure_cell(3, 3).input =
        "=SUM(IFERROR(SUMIF(F1:F3,{\">0\",\"<0\"}),7))/1E308".into();
    d.recalculate();
    assert_eq!(ss(&mut d)[0].cell(3, 3).unwrap().number(), Some(-1.));
    let sheet = &mut ss(&mut d)[0];
    sheet.hidden_rows.insert(3);
    sheet.ensure_cell(3, 3).input = "=SUBTOTAL(101,F1:F3)".into();
    d.recalculate();
    let sheet = &mut ss(&mut d)[0];
    assert_eq!(sheet.cell(3, 3).unwrap().number(), Some(1e308));
    sheet.hidden_rows.remove(&3);
    for row in 1..=3 {
        ss(&mut d)[0].cells.remove(&format!("F{row}"));
    }

    let sheet = &mut ss(&mut d)[0];
    sheet.cells.remove("A3");
    sheet.cells.remove("C1");
    sheet.ensure_cell(3, 3).input = "END".into();
    d.recalculate();
    let with_gap = layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(with_gap.len(), 4);
    assert!(text(&with_gap[1..3]).is_empty());
    assert_eq!(text(&with_gap[3..]), "END");
}

#[test]
fn inferred_print_tail_checks_whether_row_and_column_styles_paint() {
    let mut d = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut d)[0];
    sheet.print.fit_width = false;
    sheet.print.grid = false;
    sheet.print.row_breaks.push(2);
    sheet.print.column_breaks.push(2);
    sheet.ensure_cell(3, 1).input = "DOWN".into();
    sheet.ensure_cell(1, 3).input = "ACROSS".into();
    sheet.row_styles.insert(
        3,
        Style {
            bold: true,
            ..Style::default()
        },
    );
    sheet.column_styles.insert(
        3,
        Style {
            italic: true,
            ..Style::default()
        },
    );
    let mut engine = TextEngine::default();
    let mut pages = |d: &mut Document| {
        d.recalculate();
        layout::pages_for(d, &mut engine, PrintScope::Sheet(0)).unwrap()
    };
    assert_eq!(pages(&mut d).len(), 3);

    ss(&mut d)[0].row_styles.get_mut(&3).unwrap().fill = Some([240, 80, 0]);
    assert_eq!(pages(&mut d).len(), 4);
    // The only cell on the trailing tile explicitly clears the row's fill.
    ss(&mut d)[0].cells.insert("C3".into(), Cell::default());
    assert_eq!(pages(&mut d).len(), 3);
    let sheet = &mut ss(&mut d)[0];
    sheet.ensure_cell(1, 4).input = "WIDER".into();
    sheet.merges.push("C3:D3".into());
    assert_eq!(pages(&mut d).len(), 3);
    let path = std::env::temp_dir().join(format!("wxele-print-style-{}.xlsx", std::process::id()));
    wxele::formats::save(&mut d, &path).unwrap();
    let mut reopened = wxele::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(pages(&mut reopened).len(), 3);
    let sheet = &mut ss(&mut d)[0];
    sheet.cells.remove("C3");
    sheet.cells.remove("D1");
    sheet.merges.clear();
    ss(&mut d)[0].print.black_and_white = true;
    assert_eq!(pages(&mut d).len(), 3);

    ss(&mut d)[0]
        .column_styles
        .get_mut(&3)
        .unwrap()
        .borders
        .left = Some(CellBorder {
        style: "thin".into(),
        color: [120, 0, 0],
    });
    // A row style overrides the column style at their intersection.
    assert_eq!(pages(&mut d).len(), 3);
    ss(&mut d)[0].row_styles.clear();
    assert_eq!(pages(&mut d).len(), 4);
}
#[test]
fn scope_selects_visible_sheets_and_selection_overrides_print_area_without_losing_calculation() {
    let d = book();
    let before = serde_json::to_vec(&d).unwrap();
    let mut engine = TextEngine::default();
    let all = layout::pages_for(&d, &mut engine, PrintScope::Workbook).unwrap();
    assert_eq!(all.len(), 2);
    assert!(text(&all).contains("WHOLE"));
    assert!(text(&all).contains("OTHER"));
    let sheet = layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).unwrap();
    assert_eq!(sheet.len(), 1);
    assert!(text(&sheet).contains("WHOLE"));
    assert!(!text(&sheet).contains("OTHER"));
    let chosen = layout::pages_for(&d, &mut engine, PrintScope::Sheets(&[1, 0, 1])).unwrap();
    assert_eq!(
        chosen
            .iter()
            .map(|page| page.label.as_str())
            .collect::<Vec<_>>(),
        ["First", "Second"]
    );
    for invalid in [&[][..], &[0, 2][..], &[0, 99][..]] {
        assert!(layout::pages_for(&d, &mut engine, PrintScope::Sheets(invalid)).is_err());
    }
    let selected = layout::pages_for(
        &d,
        &mut engine,
        PrintScope::Selection {
            sheet: 0,
            area: (2, 2, 3, 3),
        },
    )
    .unwrap();
    let content = text(&selected);
    assert_eq!(selected.len(), 1);
    assert!(content.contains("SELECTED"));
    assert!(content.contains("12"));
    assert!(!content.contains("WHOLE"));
    assert!(!content.contains("OTHER"));
    assert!(content.contains("1 / 1"));
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
}
#[test]
fn disjoint_areas_include_titles_outside_either_side_and_fit_their_dimensions() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.print.range = "A1:B2,H8:H8".into();
    sheet.print.repeat_rows = "4:5".into();
    sheet.print.repeat_columns = "D:E".into();
    sheet.print.fit_width = true;
    sheet.print.fit_pages = Some([1, 1]);
    sheet
        .widths
        .extend([(1, 220.), (2, 220.), (4, 220.), (8, 120.)]);
    sheet.hidden_rows.insert(5);
    sheet.hidden_columns.insert(5);
    for (row, column, label) in [
        (1, 1, "X"),
        (8, 8, "Y"),
        (4, 1, "EARLY ROW TITLE"),
        (1, 4, "EARLY COLUMN TITLE"),
        (4, 8, "LATE ROW TITLE"),
        (8, 4, "LATE COLUMN TITLE"),
        (4, 4, "CORNER"),
        (5, 1, "HIDDEN ROW TITLE"),
        (1, 5, "HIDDEN COLUMN TITLE"),
        (5, 8, "HIDDEN ROW TITLE"),
        (8, 5, "HIDDEN COLUMN TITLE"),
    ] {
        sheet.ensure_cell(row, column).input = label.into();
    }
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, label) in pages.iter().zip(["EARLY", "LATE"]) {
        let contents = text(std::slice::from_ref(page));
        assert!(contents.contains(&format!("{label} ROW TITLE")));
        assert!(contents.contains(&format!("{label} COLUMN TITLE")));
        assert_eq!(contents.matches("CORNER").count(), 1);
        assert!(!contents.contains("HIDDEN"));
    }
    let glyph_size = |page: &Page, label| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == label => Some(glyph.size),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph_size(&pages[0], "X") < glyph_size(&pages[1], "Y"));
    for extension in ["xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-disjoint-titles-{}.{extension}",
            std::process::id()
        ));
        wxele::formats::save(&mut doc.clone(), &path).unwrap();
        let reopened = wxele::formats::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let restored = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        assert_eq!(restored.len(), pages.len(), "{extension}");
        for (before, after) in pages.iter().zip(&restored) {
            assert_eq!(
                text(std::slice::from_ref(before)),
                text(std::slice::from_ref(after))
            );
            assert_eq!([before.width, before.height], [after.width, after.height]);
        }
        for (index, label) in ["X", "Y"].into_iter().enumerate() {
            assert!(
                (glyph_size(&pages[index], label) - glyph_size(&restored[index], label)).abs()
                    < 0.05
            );
        }
    }
}

#[test]
fn hidden_cells_at_sheet_limits_do_not_expand_inferred_print_ranges() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut doc)[0];
    sheet.ensure_cell(1, 1).input = "VISIBLE".into();
    sheet.ensure_cell(2, 16_384).input = "HIDDEN COLUMN".into();
    sheet.ensure_cell(1_048_576, 1).input = "HIDDEN ROW".into();
    sheet.hidden_columns.insert(16_384);
    sheet.hidden_rows.insert(1_048_576);
    sheet.print.fit_width = false;
    doc.recalculate();
    let mut engine = TextEngine::default();
    for range in ["", "1:2", "A:A"] {
        ss(&mut doc)[0].print.range = range.into();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(text(&pages).contains("VISIBLE"));
        assert!(!text(&pages).contains("HIDDEN"));
    }
    ss(&mut doc)[0].print.range = "A1:XFD100".into();
    assert!(layout::pages(&doc, &mut engine).is_err());
}

#[test]
fn print_headers_follow_source_sheet_when_page_labels_match() {
    let mut doc = book();
    let sheets = ss(&mut doc);
    sheets[1].name = sheets[0].name.clone();
    for (sheet, (number, marker)) in sheets.iter_mut().zip([(7, "ONE"), (41, "TWO")]) {
        sheet.print.first_page_number = Some(number);
        sheet.print.header_footer_variants = Some(HeaderFooterVariants {
            different_first: true,
            first_header: format!("{marker} &P/&N"),
            ..Default::default()
        });
    }
    sheets[1].print.black_and_white = true;
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].label, pages[1].label);
    assert!(text(&pages[..1]).contains("ONE 7/2"));
    assert!(text(&pages[1..]).contains("TWO 41/2"));
    assert!(!wxele::print_color::is_grayscale(&pages[0]));
    assert!(wxele::print_color::is_grayscale(&pages[1]));
    let selected = layout::pages_for(&doc, &mut engine, PrintScope::Sheet(1)).unwrap();
    assert!(text(&selected).contains("TWO 41/1"));
}

#[test]
fn displayed_note_keeps_partial_print_style_across_xls_conversion() {
    let mut workbook = Document::new(Kind::Spreadsheet);
    let sheet = &mut ss(&mut workbook)[0];
    sheet.ensure_cell(1, 1).input = "本文".into();
    sheet.print.print_notes = PrintNotes::AsDisplayed;
    let mut serialized = serde_json::to_value(&*sheet).unwrap();
    serialized["legacy_notes"] = serde_json::json!({
        "A1": {"author": "作成者", "text": "確認事項 🦀", "visible": true}
    });
    *sheet = serde_json::from_value(serialized).unwrap();

    let path =
        std::env::temp_dir().join(format!("wxele-displayed-note-style-{}", std::process::id()));
    let source = path.with_extension("xlsx");
    wxele::formats::save(&mut workbook, &source).unwrap();
    let mut package = wxele::formats::Package::read(&source).unwrap();
    let part = "xl/wxele-comments1.xml";
    let mut comments = package.get(part).unwrap();
    let text = comments
        .child_mut("commentList")
        .unwrap()
        .child_mut("comment")
        .unwrap()
        .child_mut("text")
        .unwrap();
    text.children.clear();
    use wxele::formats::Element;
    let mut colored = Element::new("r");
    let mut properties = Element::new("rPr");
    properties.push(Element::new("color").with("rgb", "FF9A3124"));
    colored.push(properties);
    colored.push(Element::value("t", "確認"));
    text.push(colored);
    let mut plain = Element::new("r");
    plain.push(Element::value("t", "事項 🦀"));
    text.push(plain);
    package.put(part, &comments);
    package.write(&source).unwrap();
    workbook = wxele::formats::open(&source).unwrap();
    std::fs::remove_file(&source).unwrap();

    let mut engine = TextEngine::with_locale("ja-JP".into());
    for (stage, extension) in [(0, "xlsx"), (1, "xls"), (2, "xlsx")] {
        if stage != 0 {
            let file = path.with_extension(extension);
            wxele::formats::save(&mut workbook, &file).unwrap();
            let reopened = wxele::formats::open(&file);
            std::fs::remove_file(file).unwrap();
            workbook = reopened.unwrap();
        }
        let pages = layout::print_pages_for(&workbook, &mut engine, PrintScope::Workbook).unwrap();
        assert_eq!(pages.len(), 1, "{extension}");
        for character in ["確", "認", "事", "項", "🦀"] {
            let color = if matches!(character, "確" | "認") {
                [154, 49, 36]
            } else {
                [0; 3]
            };
            assert!(
                pages[0].draws.iter().any(|draw| matches!(
                    draw,
                    Draw::Glyph(glyph)
                        if glyph.unicode == character && glyph.size == 9. && glyph.color == color
                )),
                "{extension}: {character} must print in 9 pt with color {color:?}"
            );
        }
    }
    let data = package.parts.get_mut(part).unwrap();
    *data = std::str::from_utf8(data)
        .unwrap()
        .replace("<rPr>", "<rPr><shadow/>")
        .into_bytes();
    package.write(&source).unwrap();
    let mut unsupported = wxele::formats::open(&source).unwrap();
    std::fs::remove_file(source).unwrap();
    let xls = path.with_extension("xls");
    std::fs::write(&xls, b"existing output").unwrap();
    let result = wxele::formats::save(&mut unsupported, &xls);
    let destination = std::fs::read(&xls).unwrap();
    std::fs::remove_file(xls).unwrap();
    assert!(result.unwrap_err().contains(part));
    assert_eq!(destination, b"existing output");
}

#[test]
fn printed_note_pages_advance_numbering_across_worksheets_after_reopen() {
    let mut source = book();
    let sheets = ss(&mut source);
    sheets[0].print.first_page_number = Some(8);
    sheets[0].print.print_notes = PrintNotes::AtEnd;
    sheets[0].print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        different_odd_even: true,
        first_footer: "先頭 &P/&N".into(),
        even_footer: "偶数 &P/&N".into(),
        ..Default::default()
    });
    let mut sheet_with_note = serde_json::to_value(&sheets[0]).unwrap();
    sheet_with_note["legacy_notes"] =
        serde_json::json!({"A1": {"author": "作成者", "text": "確認事項"}});
    sheets[0] = serde_json::from_value(sheet_with_note).unwrap();
    sheets[1].print.footer = "通常 &P/&N".into();
    sheets[1].print.header_footer_variants = Some(HeaderFooterVariants {
        different_odd_even: true,
        even_footer: "偶数 &P/&N".into(),
        ..Default::default()
    });
    for format in ["xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-print-note-numbering-{}.{format}",
            std::process::id()
        ));
        wxele::formats::save(&mut source.clone(), &path).unwrap();
        let reopened = wxele::formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let reopened = reopened.unwrap();
        let mut engine = TextEngine::default();
        let pages = layout::pages(&reopened, &mut engine).unwrap();
        assert_eq!(pages.len(), 3, "{format}");
        assert!(text(&pages[..1]).contains("先頭 8/3"), "{format}");
        let notes = text(&pages[1..2]);
        assert!(
            notes.contains("作成者") && notes.contains("確認事項"),
            "{format}"
        );
        assert!(
            pages[1].draws.iter().any(|draw| matches!(
                draw,
                Draw::Glyph(glyph)
                    if glyph.unicode == "確" && glyph.size == 11. && glyph.color == [0; 3]
            )),
            "{format}: unformatted note body must print in 11 pt black"
        );
        assert!(notes.contains("9 / 3"), "{format}");
        assert!(text(&pages[2..]).contains("偶数 10/3"), "{format}");
        let selected = layout::pages_for(&reopened, &mut engine, PrintScope::Sheet(1)).unwrap();
        assert_eq!(selected.len(), 1, "{format}");
        assert!(text(&selected).contains("通常 1/1"), "{format}");
    }
}

#[test]
fn selected_sheet_does_not_validate_or_render_other_sheets_print_settings() {
    let mut d = book();
    ss(&mut d)[1].print.range = "not a range".into();
    let mut engine = TextEngine::default();
    assert!(layout::pages(&d, &mut engine).is_err());
    assert!(layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).is_ok());
    ss(&mut d)[0].print.range = "not a range".into();
    assert!(
        layout::pages_for(
            &d,
            &mut engine,
            PrintScope::Selection {
                sheet: 0,
                area: (2, 2, 3, 3)
            }
        )
        .is_ok()
    );
}
#[test]
fn selection_includes_the_entire_intersecting_merge_without_other_cells() {
    let mut d = book();
    let s = &mut ss(&mut d)[0];
    s.cells.get_mut("B2").unwrap().input = "MERGED".into();
    s.cells.remove("C2");
    s.cells.remove("B3");
    s.cells.remove("C3");
    s.cells.insert(
        "D3".into(),
        Cell {
            input: "OUTSIDE".into(),
            ..Default::default()
        },
    );
    s.merges.push("B2:C3".into());
    // This unrelated merge exceeds the selection budget on its own.
    s.merges.push("F10:XFD1000".into());
    d.recalculate();
    let before = serde_json::to_vec(&d).unwrap();
    let mut engine = TextEngine::default();
    let selected = layout::pages_for(
        &d,
        &mut engine,
        PrintScope::Selection {
            sheet: 0,
            area: (3, 3, 3, 3),
        },
    )
    .unwrap();
    assert!(text(&selected).contains("MERGED"));
    assert!(!text(&selected).contains("OUTSIDE"));
    assert!(!text(&selected).contains("WHOLE"));
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
}
#[test]
fn invalid_hidden_non_spreadsheet_and_excessive_selection_scopes_fail() {
    let mut d = book();
    let mut engine = TextEngine::default();
    for scope in [
        PrintScope::Sheet(99),
        PrintScope::Sheet(2),
        PrintScope::Selection {
            sheet: 0,
            area: (0, 1, 2, 2),
        },
        PrintScope::Selection {
            sheet: 0,
            area: (2, 2, 1, 1),
        },
        PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 2000, 2000),
        },
        PrintScope::Selection {
            sheet: 2,
            area: (1, 1, 2, 2),
        },
    ] {
        assert!(layout::pages_for(&d, &mut engine, scope).is_err());
    }
    ss(&mut d)[0].merges.push("A1:XFD1048576".into());
    assert!(
        layout::pages_for(
            &d,
            &mut engine,
            PrintScope::Selection {
                sheet: 0,
                area: (1, 1, 1, 1)
            }
        )
        .is_err()
    );
    let d = Document::new(Kind::Document);
    assert!(layout::pages_for(&d, &mut engine, PrintScope::Sheet(0)).is_err());
    assert!(layout::pages(&d, &mut engine).is_ok());
}

#[test]
fn pdf_page_range_keeps_original_navigation_labels() {
    let path =
        std::env::temp_dir().join(format!("wxele-pdf-page-labels-{}.pdf", std::process::id()));
    let mut pages: Vec<_> = (1..=6)
        .map(|number| Page {
            width: 200.,
            height: 200.,
            label: number.to_string(),
            draws: vec![],
        })
        .collect();
    let mut engine = TextEngine::default();
    assert_eq!(
        wxele::pdf::export_page_range(&pages, &mut engine, &path, "５：、２，５").unwrap(),
        (3, 0)
    );
    let pdf = std::fs::read(&path).unwrap();
    let content = String::from_utf8_lossy(&pdf);
    assert!(content.contains("/Count 3"));
    assert!(content.contains("/PageLabels"));
    assert!(content.contains("/Nums [0 "));
    assert!(content.contains("/St 2"));
    assert!(content.contains("/St 5"));
    assert_eq!(content.matches("/Type /PageLabel").count(), 2);
    assert!(wxele::pdf::export_page_range(&pages, &mut engine, &path, "7").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), pdf);
    pages[5].width = f32::NAN;
    let error = wxele::pdf::export_page_range(&pages, &mut engine, &path, "5:").unwrap_err();
    assert!(error.to_string().contains("6ページ目"));
    assert!(wxele::pdf::export(&[], &mut engine, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), pdf);
    // A bad page outside the selected range does not prevent export.
    assert_eq!(
        wxele::pdf::export_page_range(&pages, &mut engine, &path, "1-3").unwrap(),
        (3, 0)
    );
    let default = std::fs::read(&path).unwrap();
    assert!(!String::from_utf8_lossy(&default).contains("/PageLabels"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn pdf_outline_targets_first_exported_page_of_each_sheet() {
    let path = std::env::temp_dir().join(format!("wxele-pdf-outline-{}.pdf", std::process::id()));
    let pages = ["売上", "売上", "売上", "明細", "明細"].map(|label| Page {
        width: 200.,
        height: 200.,
        label: label.into(),
        draws: vec![],
    });
    let mut engine = TextEngine::default();
    assert_eq!(
        wxele::pdf::export_page_range(&pages, &mut engine, &path, "2,3,5").unwrap(),
        (3, 0)
    );
    let pdf = std::fs::read(&path).unwrap();
    let content = String::from_utf8_lossy(&pdf);
    assert!(content.contains("/Type /Outlines"));
    let kids = content
        .split_once("/Kids [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0;
    let parts: Vec<_> = kids.split_whitespace().collect();
    assert_eq!(parts.len(), 9);
    let targets: Vec<_> = content
        .split("/Dest [")
        .skip(1)
        .map(|destination| destination.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(targets, [parts[0], parts[6]]);
    std::fs::remove_file(path).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn misplaced_batch_commands_never_start_the_desktop_or_restore_sessions() {
    let root = std::env::temp_dir().join(format!("wxele-cli-order-{}", new_chart_id()));
    std::fs::create_dir(&root).unwrap();
    let output = root.join("output.pdf");
    std::fs::write(&output, b"existing").unwrap();
    for mode in [
        "--export-print", "--render", "--inspect", "--export", "--demo-dir",
        "--verify-printer-pdf", "--print-cups",
    ] {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_wxele"))
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("XDG_STATE_HOME", &root)
            .env("XDG_CONFIG_HOME", &root)
            .args(["--locale", "ja-JP", mode, "input.xlsx"])
            .arg(&output)
            .output().unwrap();
        let error = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1), "{mode}: {error}");
        assert!(error.contains(mode) && error.contains("--portable-fonts"), "{error}");
        assert_eq!(std::fs::read(&output).unwrap(), b"existing");
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    std::fs::remove_file(output).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn export_cli_scopes_and_invalid_options_use_the_same_plan_and_leave_existing_output_on_error() {
    let root = std::env::temp_dir().join(format!(
        "wxele-print-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let input = root.join("input.xlsx");
    let output = root.join("output.pdf");
    let mut d = book();
    ss(&mut d)[0].print.row_breaks = vec![1];
    ss(&mut d)[0].print.copies = 2;
    let mut third = Sheet::new("集計, 🦀");
    third.ensure_cell(1, 1).input = "Third".into();
    ss(&mut d).push(third);
    wxele::formats::save(&mut d, &input).unwrap();
    let run_to = |mode: &str, destination: &std::path::Path, extra: &[&str]| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_wxele"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.arg(mode)
            .arg(&input)
            .arg(destination)
            .args(extra)
            .output()
            .unwrap()
    };
    let run = |extra: &[&str]| run_to("--export", &output, extra);
    let original = std::fs::read(&input).unwrap();
    let alias = root.join("alias.png");
    std::fs::hard_link(&input, &alias).unwrap();
    for (mode, destination) in [("--export-print", &input), ("--render", &alias)] {
        let result = run_to(mode, destination, &[]);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("元の文書と別のファイル"),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(std::fs::read(&input).unwrap(), original);
        assert_eq!(std::fs::read(&alias).unwrap(), original);
    }
    for (args, count) in [
        (vec![], "3 pages"),
        (vec!["--pages", "2,2"], "1 pages"),
        (
            vec!["--include-sheet", "集計, 🦀", "--include-sheet", "First"],
            "2 pages",
        ),
        (
            vec!["--include-sheet", "Second", "--include-sheet", "Second"],
            "1 pages",
        ),
        (
            vec![
                "--include-sheet",
                "集計, 🦀",
                "--include-sheet",
                "First",
                "--pages",
                "2",
            ],
            "1 pages",
        ),
        (vec!["--sheet", "First"], "1 pages"),
        (vec!["--sheet", "First", "--pages", "1"], "1 pages"),
        (vec!["--sheet", "First", "--selection", "B2:C3"], "1 pages"),
        (vec!["--sheet", "First", "--ignore-print-area"], "2 pages"),
    ] {
        let result = run(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).starts_with(count));
        assert!(std::fs::read(&output).unwrap().starts_with(b"%PDF-"));
    }
    for args in [
        vec!["--sheet"],
        vec!["--selection"],
        vec!["--ignore-print-area", "--ignore-print-area"],
        vec!["--pages"],
        vec!["--pages", "0"],
        vec!["--pages", "1-4"],
        vec!["--include-sheet"],
        vec!["--include-sheet", "First", "--include-sheet", "Hidden"],
        vec!["--include-sheet", "First", "--include-sheet", "Missing"],
        vec!["--include-sheet", "First", "--sheet", "Second"],
        vec!["--include-sheet", "First", "--selection", "A1"],
        vec!["--include-sheet", "First", "--pages", "2"],
        vec!["--pages", "2", "--pages", "1"],
        vec!["--sheet", "First", "--pages", "2"],
        vec!["--sheet", "First", "--sheet", "Second"],
        vec!["--locale"],
        vec!["--locale", "ja--JP"],
        vec!["--locale", "ja-JP", "--locale", "zh-CN"],
        vec!["--unknown", "x"],
        vec!["--sheet", "Hidden"],
        vec!["--selection", "bad"],
        vec!["--chart"],
        vec!["--chart", "0"],
        vec!["--chart", "1"],
        vec!["--grouped-chart", "1", "--chart", "1"],
        vec!["--chart", "1", "--selection", "A1"],
        vec!["--chart", "1", "--include-sheet", "First"],
    ] {
        std::fs::write(&output, b"unchanged").unwrap();
        assert!(!run(&args).status.success());
        assert_eq!(std::fs::read(&output).unwrap(), b"unchanged");
    }
    let png = root.join("output.png");
    let render = |extra: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_wxele"))
            .arg("--render")
            .arg(&input)
            .arg(&png)
            .args(extra)
            .output()
            .unwrap()
    };
    assert!(render(&["--sheet", "集計, 🦀"]).status.success());
    let expected = std::fs::read(&png).unwrap();
    let selected = ["--include-sheet", "集計, 🦀", "--include-sheet", "First"];
    assert!(
        render(&[selected.as_slice(), &["--page", "2"]].concat())
            .status
            .success()
    );
    assert_eq!(std::fs::read(&png).unwrap(), expected);
    assert!(
        !render(&[selected.as_slice(), &["--page", "3"]].concat())
            .status
            .success()
    );
    assert_eq!(std::fs::read(&png).unwrap(), expected);
    assert!(
        render(&["--sheet", "集計, 🦀", "--locale", "zh-Hant-TW"])
            .status
            .success()
    );
    let localized = std::fs::read(&png).unwrap();
    assert!(!render(&["--locale", "日本語"]).status.success());
    assert_eq!(std::fs::read(&png).unwrap(), localized);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let spool = root.join("lpr");
        let capture = root.join("spool-args");
        std::fs::write(
            &spool,
            concat!(
                "#!/bin/sh\n",
                "for pdf do :; done\n",
                "dir=${pdf%/*}\n",
                "test -s \"$pdf\" && test \"$(find \"$dir\" -prune -perm 0700)\" = \"$dir\" || exit 2\n",
                "printf '%s\\n' \"$@\" >> \"$WXELE_TEST_SPOOL_ARGS\"\n",
            ),
        )
        .unwrap();
        std::fs::set_permissions(&spool, std::fs::Permissions::from_mode(0o700)).unwrap();
        let run_cups = |args: &[&str]| {
            let paths = std::env::var_os("PATH").unwrap_or_default();
            let path = std::env::join_paths(
                std::iter::once(root.clone()).chain(std::env::split_paths(&paths)),
            )
            .unwrap();
            std::process::Command::new(env!("CARGO_BIN_EXE_wxele"))
                .arg("--print-cups")
                .arg(&input)
                .arg("test-queue")
                .args(args)
                .env("PATH", path)
                .env("WXELE_TEST_SPOOL_ARGS", &capture)
                .output()
                .unwrap()
        };
        for (args, copies) in [
            (vec!["--sheet", "First"], "-#2"),
            (vec!["--sheet", "First", "--copies", "4"], "-#4"),
        ] {
            let result = run_cups(&args);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(
                std::fs::read_to_string(&capture)
                    .unwrap()
                    .lines()
                    .any(|line| line == copies)
            );
            std::fs::remove_file(&capture).unwrap();
        }
        let jobs = |args: &[&str]| {
            let result = run_cups(args);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let contents = std::fs::read_to_string(&capture).unwrap();
            std::fs::remove_file(&capture).unwrap();
            let counts = contents
                .lines()
                .filter(|line| line.starts_with("-#"))
                .count();
            let files: Vec<_> = contents
                .lines()
                .filter(|line| line.ends_with(".pdf"))
                .map(str::to_owned)
                .collect();
            assert_eq!(files.len(), counts);
            for file in &files {
                let directory = std::path::Path::new(file).parent().unwrap();
                assert!(!directory.exists(), "{}", directory.display());
            }
            files
        };
        let files = jobs(&["--include-sheet", "Second", "--include-sheet", "First"]);
        assert_eq!(files.len(), 3);
        assert_eq!(files[0], files[2]);
        assert_ne!(files[0], files[1]);
        assert_eq!(jobs(&["--pages", "2"]).len(), 1);
        ss(&mut d)[0].print.paper = "Letter".into();
        ss(&mut d)[1].print.duplex = Some(PrintDuplex::LongEdge);
        wxele::formats::save(&mut d, &input).unwrap();
        let result = run_cups(&["--include-sheet", "First", "--include-sheet", "Second"]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let contents = std::fs::read_to_string(&capture).unwrap();
        let options: Vec<_> = contents
            .lines()
            .filter(|line| line.starts_with("media=") || line.starts_with("sides="))
            .collect();
        assert_eq!(
            options,
            [
                "media=na_letter_8.5x11in",
                "media=iso_a4_210x297mm",
                "sides=two-sided-long-edge",
                "media=na_letter_8.5x11in",
            ]
        );
        std::fs::remove_file(&capture).unwrap();
        assert!(!run_cups(&["--copies", "32768"]).status.success());
        assert!(!capture.exists());

        std::fs::write(
            &spool,
            concat!(
                "#!/bin/sh\n",
                "printf '%s\\n' \"$@\" >> \"$WXELE_TEST_SPOOL_ARGS\"\n",
                "for arg do\n",
                "  if [ \"$arg\" = 'sides=two-sided-long-edge' ]; then\n",
                "    printf '%s\\n' 'test queue rejected this job' >&2\n",
                "    exit 1\n",
                "  fi\n",
                "done\n",
            ),
        )
        .unwrap();
        let result = run_cups(&["--include-sheet", "First", "--include-sheet", "Second"]);
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("1 件を印刷キューに送信済み"), "{error}");
        assert!(
            error.contains("ページ 2 の印刷キューへの送信に失敗"),
            "{error}"
        );
        assert!(error.contains("test queue rejected this job"), "{error}");
        let contents = std::fs::read_to_string(&capture).unwrap();
        assert_eq!(
            contents
                .lines()
                .filter(|line| line.ends_with(".pdf"))
                .count(),
            2
        );
        for file in contents.lines().filter(|line| line.ends_with(".pdf")) {
            let directory = std::path::Path::new(file).parent().unwrap();
            assert!(!directory.exists(), "{}", directory.display());
        }
    }
    let resolved = root.canonicalize().unwrap();
    assert!(resolved.starts_with(std::env::temp_dir().canonicalize().unwrap()));
    std::fs::remove_dir_all(resolved).unwrap();
}
