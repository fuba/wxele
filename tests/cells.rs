use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    cells,
    formats::{self, Element, Package},
    layout::{Draw, TextEngine},
    model::*,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-cells-{}-{}",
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
fn sheet(doc: &mut Document) -> &mut Sheet {
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    &mut ss[0]
}

#[test]
fn xlsx_preserves_unedited_automatic_and_default_row_heights() {
    let temp = Temp::new();
    let path = temp.0.join("automatic-row-height.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let target = sheet(&mut doc);
    target.print.range = "A1:A2".into();
    target.print.fit_width = false;
    target.heights.insert(1, 24.5);
    target.ensure_cell(1, 1).style.fill = Some([23, 61, 109]);
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&mut doc).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let defaults = xml.child_mut("sheetFormatPr").unwrap();
    defaults.set("defaultRowHeight", "15.000");
    defaults.remove_attribute("customHeight");
    let row = xml
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap();
    row.set("ht", "24.500");
    row.set("customHeight", "0");
    package.put(&part, &xml);
    package.write(&path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    sheet(&mut reopened).ensure_cell(2, 1).input = "次の行".into();
    formats::save(&mut reopened, &path).unwrap();
    let read_xml = || Package::read(&path).unwrap().get(&part).unwrap();
    let xml = read_xml();
    let defaults = xml.child("sheetFormatPr").unwrap();
    assert_eq!(defaults.attr("defaultRowHeight"), Some("15.000"));
    assert_eq!(defaults.attr("customHeight"), None);
    let row = xml.child("sheetData").unwrap().child("row").unwrap();
    assert_eq!(row.attr("ht"), Some("24.500"));
    assert_eq!(row.attr("customHeight"), Some("0"));
    let pages = wxele::layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| {
        matches!(draw, Draw::Rect { h, color: [23, 61, 109], .. } if (*h - 24.5).abs() < 0.01)
    }));

    let target = sheet(&mut reopened);
    target.heights.insert(1, 31.);
    target.default_row_height = 22.;
    target.default_row_height_custom = Some(true);
    formats::save(&mut reopened, &path).unwrap();
    let xml = read_xml();
    let defaults = xml.child("sheetFormatPr").unwrap();
    assert_eq!(defaults.attr("defaultRowHeight"), Some("22"));
    assert_eq!(defaults.attr("customHeight"), Some("1"));
    let row = xml.child("sheetData").unwrap().child("row").unwrap();
    assert_eq!(row.attr("ht"), Some("31"));
    assert_eq!(row.attr("customHeight"), Some("1"));
    let mut restored = formats::open(&path).unwrap();
    assert_eq!(sheet(&mut restored).row_height(1), 31.);
    assert_eq!(sheet(&mut restored).row_height(2), 22.);
}

#[test]
fn xlsx_columns_without_explicit_width_follow_the_sheet_default() {
    let temp = Temp::new();
    let path = temp.0.join("column-default.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let target = sheet(&mut doc);
    target.default_column_width = 72.;
    target.print.range = "A1:D1".into();
    target.print.fit_width = false;
    target.column_styles.insert(
        2,
        Style {
            bold: true,
            fill: Some([23, 61, 109]),
            ..Style::default()
        },
    );
    target.hidden_columns.insert(3);
    target.widths.insert(4, 90.);
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&mut doc).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    xml.child_mut("cols").unwrap().push(
        Element::new("col")
            .with("min", "5")
            .with("max", "5")
            .with("outlineLevel", "1"),
    );
    package.put(&part, &xml);
    package.write(&path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let target = sheet(&mut reopened);
    assert!(target.column_styles[&2].bold);
    assert_eq!(target.column_width(2), 72.);
    assert_eq!(target.column_width(3), 0.);
    assert_eq!(target.column_width(4), 90.);
    assert_eq!(target.column_width(5), 72.);
    assert!(!target.widths.contains_key(&2) && !target.widths.contains_key(&3));
    target.default_column_width = 60.;
    target.hidden_columns.remove(&3);
    formats::save(&mut reopened, &path).unwrap();
    let mut restored = formats::open(&path).unwrap();
    let target = sheet(&mut restored);
    assert_eq!(target.column_width(2), 60.);
    assert_eq!(target.column_width(3), 60.);
    assert_eq!(target.column_width(4), 90.);

    let pages = wxele::layout::pages(&restored, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| {
        matches!(draw, Draw::Rect { w, color: [23, 61, 109], .. } if (*w - 60.).abs() < 0.01)
    }));
    let xml = Package::read(&path).unwrap().get(&part).unwrap();
    let cols = xml.child("cols").unwrap();
    for (column, attribute) in [("2", "style"), ("5", "outlineLevel")] {
        let record = cols
            .elements()
            .find(|col| col.attr("min") == Some(column))
            .unwrap();
        assert!(record.attr(attribute).is_some());
        assert!(record.attr("width").is_none());
    }
}

#[test]
fn xlsx_unedited_column_width_keeps_its_original_value_and_best_fit_flag() {
    let temp = Temp::new();
    let path = temp.0.join("column-best-fit.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    sheet(&mut doc).widths.insert(2, 72.);
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&mut doc).source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut xml = package.get(&part).unwrap();
    let defaults = xml.child_mut("sheetFormatPr").unwrap();
    defaults.remove_attribute("defaultColWidth");
    defaults.set("baseColWidth", "12");
    let cols = xml.child_mut("cols").unwrap();
    cols.remove("col");
    cols.push(
        Element::new("col")
            .with("min", "2")
            .with("max", "2")
            .with("width", "9.140625000000")
            .with("bestFit", "1")
            .with("customWidth", "0"),
    );
    package.put(&part, &xml);
    package.write(&path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    assert_eq!(sheet(&mut reopened).column_width(1), 66.75);
    sheet(&mut reopened).ensure_cell(1, 1).input = "編集".into();
    formats::save(&mut reopened, &path).unwrap();
    let read_xml = || Package::read(&path).unwrap().get(&part).unwrap();
    let xml = read_xml();
    assert_eq!(
        xml.child("sheetFormatPr").unwrap().attr("defaultColWidth"),
        None
    );
    assert_eq!(
        xml.child("sheetFormatPr").unwrap().attr("baseColWidth"),
        Some("12")
    );
    let col = xml.child("cols").unwrap().child("col").unwrap();
    assert_eq!(col.attr("width"), Some("9.140625000000"));
    assert_eq!(col.attr("bestFit"), Some("1"));
    assert_eq!(col.attr("customWidth"), Some("0"));

    sheet(&mut reopened).widths.insert(2, 90.);
    sheet(&mut reopened).default_column_width = 72.;
    formats::save(&mut reopened, &path).unwrap();
    let xml = read_xml();
    let col = xml.child("cols").unwrap().child("col").unwrap();
    assert_eq!(col.attr("bestFit"), None);
    assert_eq!(col.attr("customWidth"), Some("1"));
    let mut restored = formats::open(&path).unwrap();
    assert_eq!(sheet(&mut restored).column_width(1), 72.);
    assert_eq!(sheet(&mut restored).column_width(2), 90.);
}

#[test]
fn accounting_spacing_reserves_glyph_width_and_fills_the_cell() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        value: "42".into(),
        value_type: 1,
        ..Cell::default()
    };
    let mut draw = |format: &str, width| {
        cell.style.number_format = format.into();
        cell.display = format_number(&cell.value, format);
        cells::text_draws(&cell, &mut engine, [0., 0., width, 22.], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) => Some((g.unicode, g.x, g.advance)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let plain = draw("0", 120.);
    let visible = draw("0\\)", 120.);
    let reserved = draw("0_)", 120.);
    assert_eq!(reserved.len(), 2);
    assert!((reserved[0].1 - visible[0].1).abs() < 0.1);
    assert!((plain[0].1 - reserved[0].1 - visible[2].2).abs() < 0.1);
    let narrow = draw("\\$*-0", 70.);
    let wide = draw("\\$*-0", 120.);
    assert_eq!(wide.first().unwrap().0, "$");
    assert_eq!(wide.last().unwrap().0, "2");
    assert!(narrow.iter().any(|glyph| glyph.0 == "-"));
    assert!(wide.len() > narrow.len());
    assert!((wide.last().unwrap().1 - narrow.last().unwrap().1 - 50.).abs() < 0.1);
    let filled_spaces = draw("[$¥-411]* 0_);([$¥-411]* 0);\"—\";@", 120.);
    assert_eq!(filled_spaces.first().unwrap().0, "¥");
    assert_eq!(filled_spaces.last().unwrap().0, "2");
    assert!((filled_spaces.last().unwrap().1 - reserved.last().unwrap().1).abs() < 0.1);
}

#[test]
fn optional_digit_padding_uses_digit_advance_without_drawing_a_zero() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        value: "12.5".into(),
        value_type: 1,
        ..Cell::default()
    };
    let mut render = |format: &str| {
        cell.style.number_format = format.into();
        cell.display = format_number(&cell.value, format);
        cells::text_draws(&cell, &mut engine, [0., 0., 110., 22.], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) => Some(g),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let padded = render("0.0?");
    let fixed = render("0.00");
    assert_eq!(padded.len() + 1, fixed.len());
    for (padded, fixed) in padded.iter().zip(&fixed) {
        assert_eq!(padded.unicode, fixed.unicode);
        assert!((padded.x - fixed.x).abs() < 0.1);
    }
    assert_eq!(fixed.last().unwrap().unicode, "0");
    let fraction = render("# ??/??");
    assert_eq!(
        fraction
            .iter()
            .map(|g| g.unicode.trim())
            .collect::<String>(),
        "121/2"
    );
}

#[test]
fn suppressed_fraction_keeps_the_integer_aligned_with_visible_fractions() {
    let mut engine = TextEngine::default();
    for format in ["# ??/??", "# ??/16", "(# ??/??)"] {
        let mut render = |value: &str| {
            let cell = Cell {
                value: value.into(),
                value_type: 1,
                display: format_number(value, format),
                style: Style {
                    number_format: format.into(),
                    wrap: false,
                    ..Style::default()
                },
                ..Cell::default()
            };
            cells::text_draws(&cell, &mut engine, [0., 0., 120., 22.], 1.)
                .into_iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(g) => Some(g),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let integer = render("12");
        let fractional = render("12.5");
        assert!(integer.iter().all(|glyph| glyph.unicode != "/"));
        assert!(fractional.iter().any(|glyph| glyph.unicode == "/"));
        for digit in ["1", "2"] {
            let x = |glyphs: &[wxele::layout::Glyph]| {
                glyphs.iter().find(|g| g.unicode == digit).unwrap().x
            };
            assert!((x(&integer) - x(&fractional)).abs() < 0.1, "{format}");
        }
    }
}

#[test]
fn overwide_numeric_cells_use_hashes_when_shrink_to_fit_reaches_its_minimum() {
    let mut engine = TextEngine::default();
    for format in ["yyyy-mm-dd", "0.00_)", "0.00"] {
        let value = "45292";
        let mut cell = Cell {
            input: value.into(),
            value: value.into(),
            value_type: 1,
            display: format_number(value, format),
            style: Style {
                number_format: format.into(),
                shrink_to_fit: true,
                wrap: false,
                ..Style::default()
            },
            ..Cell::default()
        };
        let mut render = |cell: &Cell, width| {
            cells::text_draws(cell, &mut engine, [0., 0., width, 22.], 1.)
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>()
        };
        assert!(!render(&cell, 28.).contains('#'), "{format}");
        let shrunk = render(&cell, 6.);
        assert!(
            !shrunk.is_empty() && shrunk.chars().all(|c| c == '#'),
            "{format}: {shrunk}"
        );
        cell.style.shrink_to_fit = false;
        assert_eq!(shrunk, render(&cell, 6.), "{format}");
    }
}

#[test]
fn accounting_autofit_measures_fixed_parts_and_shrink_keeps_the_digits() {
    let mut engine = TextEngine::default();
    let mut sheet = Sheet::new("会計書式");
    for (address, format) in [("A1", "0"), ("B1", "0_)"), ("C1", "0*界_)"), ("D1", "0_界")] {
        sheet.cells.insert(
            address.into(),
            Cell {
                input: "123456".into(),
                value: "123456".into(),
                value_type: 1,
                display: format_number("123456", format),
                style: Style {
                    number_format: format.into(),
                    wrap: false,
                    ..Style::default()
                },
                ..Cell::default()
            },
        );
    }
    cells::autofit_columns(&mut sheet, 1, 4, &mut engine).unwrap();
    assert!(sheet.widths[&1] < sheet.widths[&2]);
    assert_eq!(sheet.widths[&2], sheet.widths[&3]);
    assert!(sheet.widths[&3] < sheet.widths[&4]);

    let cell = sheet.cells.get_mut("D1").unwrap();
    let width = sheet.widths[&1] / 2.;
    let mut render = |cell: &Cell| {
        cells::text_draws(cell, &mut engine, [0., 0., width, 22.], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) => Some(g),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(render(cell).iter().all(|glyph| glyph.unicode == "#"));
    cell.style.shrink_to_fit = true;
    let glyphs = render(cell);
    assert_eq!(
        glyphs
            .iter()
            .map(|g| g.unicode.as_str())
            .collect::<String>(),
        "123456"
    );
    assert!(
        glyphs
            .iter()
            .all(|g| g.x >= 1.9 && g.size < cell.style.size)
    );
}

#[test]
fn rotated_accounting_measures_reserved_space_and_fills_along_the_baseline() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        value: "42".into(),
        value_type: 1,
        ..Cell::default()
    };
    cell.style.text_rotation = 90;
    let mut render = |format: &str, height| {
        cell.style.number_format = format.into();
        cell.display = format_number(&cell.value, format);
        let required = cells::required_height(&cell, &mut engine, 60.);
        let glyphs = cells::text_draws(&cell, &mut engine, [0., 0., 60., height], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) => Some(g),
                _ => None,
            })
            .collect::<Vec<_>>();
        (required, glyphs)
    };
    let (base, _) = render("0", 75.);
    let (reserved, glyphs) = render("0_界", 75.);
    assert!(reserved > base);
    assert_eq!(glyphs.len(), 2);
    let (filled, short) = render("0*-_界", 75.);
    let (_, tall) = render("0*-_界", 110.);
    assert!((filled - reserved).abs() < 0.1);
    assert!(short.len() > 2 && tall.len() > short.len());
    assert!(tall.iter().all(|glyph| glyph.rotation == -90.));
    assert!(tall.windows(2).all(|pair| pair[0].y > pair[1].y));
    assert!(tall.iter().all(|g| (g.x - tall[0].x).abs() < 0.1));
}

#[test]
fn stacked_accounting_preserves_graphemes_and_fills_vertically() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        value: "e\u{301}字".into(),
        value_type: 2,
        ..Cell::default()
    };
    cell.style.text_rotation = 255;
    let mut render = |format: &str, height| {
        cell.style.number_format = format.into();
        cell.display = wxele::number_format::text(&cell.value, format);
        let required = cells::required_height(&cell, &mut engine, 60.);
        let glyphs = cells::text_draws(&cell, &mut engine, [0., 0., 60., height], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if !g.unicode.is_empty() => Some(g),
                _ => None,
            })
            .collect::<Vec<_>>();
        (required, glyphs)
    };
    let (base, _) = render("@", 85.);
    let (reserved, fixed) = render("@_界", 85.);
    assert!(reserved > base);
    assert_eq!(fixed.len(), 2);
    assert_eq!(fixed[0].unicode, "e\u{301}");
    assert_eq!(fixed[1].unicode, "字");
    let (filled, short) = render("*-@_界", 85.);
    let (_, tall) = render("*-@_界", 120.);
    assert!((filled - reserved).abs() < 0.1);
    assert!(short.len() > 2 && tall.len() > short.len());
    assert!(tall.iter().all(|glyph| glyph.rotation == 0.));
    assert!(tall.windows(2).all(|pair| pair[0].y < pair[1].y));
    assert_eq!(tall.last().unwrap().unicode, "字");
}

#[test]
fn sheet_right_to_left_reverses_columns_and_headings_in_both_formats() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("sheet-direction.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let target = sheet(&mut doc);
        target.right_to_left = true;
        target.show_gridlines = false;
        target.show_auto_page_breaks = false;
        target.show_headings = false;
        target.show_zeros = false;
        target.print.fit_width = false;
        target.print.headings = true;
        target.print.range = "A1:C1".into();
        target.ensure_cell(1, 1).input = "X".into();
        target.ensure_cell(1, 2).input = "Y".into();
        target.merges.push("B1:C1".into());
        target.ensure_cell(1, 2).style.horizontal = "center".into();
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert!(sheet(&mut reopened).right_to_left);
        assert!(!sheet(&mut reopened).show_gridlines);
        assert!(!sheet(&mut reopened).show_auto_page_breaks);
        assert!(!sheet(&mut reopened).show_headings);
        assert!(!sheet(&mut reopened).show_zeros);
        let pages = wxele::layout::pages(&reopened, &mut engine).unwrap();
        let x = |key| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == key => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        assert!(x("1") > x("A") && x("A") > x("B") && x("B") > x("C"));
        assert!(x("X") > x("Y"));
        assert!((x("Y") - (x("B") + x("C")) / 2.).abs() < 3.);
        sheet(&mut reopened).right_to_left = false;
        sheet(&mut reopened).show_gridlines = true;
        sheet(&mut reopened).show_auto_page_breaks = true;
        sheet(&mut reopened).show_headings = true;
        sheet(&mut reopened).show_zeros = true;
        formats::save(&mut reopened, &path).unwrap();
        let mut restored = formats::open(&path).unwrap();
        let restored = sheet(&mut restored);
        assert!(!restored.right_to_left);
        assert!(restored.show_auto_page_breaks);
        assert!(restored.show_gridlines && restored.show_headings && restored.show_zeros);
    }
}

#[test]
fn hiding_zero_values_only_affects_numeric_zero_in_the_editing_grid() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.show_zeros = false;
    for (col, input, value, value_type) in [
        (1, "0", "0", 1),
        (2, "=1-1", "0", 1),
        (3, "'0", "0", 2),
        (4, "0.1", "0.1", 1),
    ] {
        let cell = sheet.ensure_cell(1, col);
        cell.input = input.into();
        cell.value = value.into();
        cell.value_type = value_type;
        cell.display = "0".into();
    }
    let mut engine = TextEngine::default();
    let rows = [(1, 0., 24.)];
    let cols = [(1, 0., 80.), (2, 80., 80.), (3, 160., 80.), (4, 240., 80.)];
    let zeros = |draws: Vec<Draw>| {
        draws
            .into_iter()
            .filter(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "0"))
            .count()
    };
    assert_eq!(
        zeros(cells::sheet_draws(
            &sheet,
            &rows,
            &cols,
            &mut engine,
            1.,
            false
        )),
        2
    );
    assert_eq!(
        zeros(cells::sheet_draws_with_print_errors(
            &sheet,
            &rows,
            &cols,
            &mut engine,
            1.,
            false,
            PrintErrors::Displayed,
        )),
        4
    );
}

#[test]
fn show_formulas_round_trips_and_reaches_the_editing_grid_and_print_layout() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let text = |draws: &[Draw]| {
        draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    let last_cell_x = |draws: &[Draw]| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "7" => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("show-formulas.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let target = sheet(&mut doc);
        target.show_formulas = true;
        target.show_zeros = false;
        target.widths.insert(1, 40.);
        target.hidden_columns.insert(4);
        target.print.range = "A1:C1".into();
        target.print.fit_width = false;
        target.print.errors = PrintErrors::Blank;
        target.ensure_cell(1, 1).input = "=1-1".into();
        target.ensure_cell(1, 2).input = "=1/0".into();
        target.ensure_cell(1, 3).input = "7".into();
        formats::save(&mut doc, &path).unwrap();

        let mut reopened = formats::open(&path).unwrap();
        let target = sheet(&mut reopened);
        assert!(target.show_formulas);
        assert_eq!(target.cell(1, 1).unwrap().number(), Some(0.));
        let stored_width = target.widths[&1];
        assert_eq!(target.column_width(1), 2. * stored_width);
        assert_eq!(target.column_width(4), 0.);
        let displayed_x = target.column_x(4);
        let displayed_columns =
            [1, 2, 3].map(|col| (col, target.column_x(col), target.column_width(col)));
        let grid = cells::sheet_draws(
            target,
            &[(1, 0., 24.)],
            &displayed_columns,
            &mut engine,
            1.,
            false,
        );
        let expected = if extension == "xls" {
            "=(1-1)=(1/0)7"
        } else {
            "=1-1=1/07"
        };
        assert_eq!(text(&grid), expected);
        let pages = wxele::layout::pages(&reopened, &mut engine).unwrap();
        assert_eq!(text(&pages[0].draws), expected);
        let expanded_x = last_cell_x(&pages[0].draws);

        sheet(&mut reopened).show_formulas = false;
        formats::save(&mut reopened, &path).unwrap();
        let mut restored = formats::open(&path).unwrap();
        let target = sheet(&mut restored);
        assert!(!target.show_formulas);
        assert_eq!(target.widths[&1], stored_width);
        assert_eq!(target.column_width(1), stored_width);
        assert_eq!(target.column_width(4), 0.);
        assert_eq!(target.column_x(4) * 2., displayed_x);
        let pages = wxele::layout::pages(&restored, &mut engine).unwrap();
        assert_eq!(text(&pages[0].draws), "7");
        assert!(expanded_x > last_cell_x(&pages[0].draws));
    }
}

#[test]
fn xlsx_uses_the_visible_workbook_windows_sheet_view_for_editing_and_printing() {
    let temp = Temp::new();
    let path = temp.0.join("multiple-views.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    sheet(&mut doc).ensure_cell(1, 1).input = "=1+2".into();
    formats::save(&mut doc, &path).unwrap();

    let mut package = Package::read(&path).unwrap();
    let workbook_part = "xl/workbook.xml";
    let mut workbook = package.get(workbook_part).unwrap();
    let mut book_views = workbook.new_child("bookViews");
    book_views.push(
        book_views
            .new_child("workbookView")
            .with("visibility", "hidden"),
    );
    book_views.push(book_views.new_child("workbookView"));
    workbook.remove("bookViews");
    workbook.push(book_views);
    package.put(workbook_part, &workbook);

    let sheet_part = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = package.get(sheet_part).unwrap();
    let mut views = worksheet.new_child("sheetViews");
    views.push(
        views
            .new_child("sheetView")
            .with("workbookViewId", "0")
            .with("zoomScale", "140"),
    );
    views.push(
        views
            .new_child("sheetView")
            .with("workbookViewId", "1")
            .with("showFormulas", "1"),
    );
    worksheet.remove("sheetViews");
    worksheet.push(views);
    package.put(sheet_part, &worksheet);
    package.write(&path).unwrap();
    let original_other_view = package
        .get(sheet_part)
        .unwrap()
        .child("sheetViews")
        .unwrap()
        .elements()
        .next()
        .unwrap()
        .bytes();

    let print_text = |doc: &Document| {
        wxele::layout::pages(doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    let mut doc = formats::open(&path).unwrap();
    assert!(sheet(&mut doc).show_formulas);
    assert_eq!(print_text(&doc), "=1+2");
    sheet(&mut doc).show_formulas = false;
    formats::save(&mut doc, &path).unwrap();
    let worksheet = Package::read(&path).unwrap().get(sheet_part).unwrap();
    let mut views = worksheet.child("sheetViews").unwrap().elements();
    assert_eq!(views.next().unwrap().bytes(), original_other_view);
    assert_eq!(views.next().unwrap().attr("showFormulas"), Some("0"));
    assert_eq!(print_text(&formats::open(&path).unwrap()), "3");
}

#[test]
fn bidirectional_cell_distribution_adds_space_without_splitting_words() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        display: "ABC אָבג DEF".into(),
        ..Default::default()
    };
    cell.style.horizontal = "distributed".into();
    let points = |draws: &[Draw]| {
        draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if !glyph.unicode.trim().is_empty() => {
                    Some((glyph.unicode.clone(), glyph.x))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let x = |points: &[(String, f32)], key: char| {
        points
            .iter()
            .find(|(text, _)| text.starts_with(key))
            .unwrap()
            .1
    };
    for direction in [CellReadingOrder::LeftToRight, CellReadingOrder::RightToLeft] {
        cell.style.reading_order = direction;
        cell.style.justify_last_line = false;
        let natural = points(&cells::text_draws(
            &cell,
            &mut engine,
            [0., 0., 180., 30.],
            1.,
        ));
        cell.style.justify_last_line = true;
        let spread = points(&cells::text_draws(
            &cell,
            &mut engine,
            [0., 0., 180., 30.],
            1.,
        ));
        for (a, b) in [('A', 'C'), ('א', 'ג'), ('D', 'F')] {
            assert!(
                ((x(&spread, b) - x(&spread, a)) - (x(&natural, b) - x(&natural, a))).abs() < 0.1
            );
        }
        for (a, b) in [('A', 'א'), ('א', 'D')] {
            let before = x(&natural, b) - x(&natural, a);
            let after = x(&spread, b) - x(&spread, a);
            assert_eq!(before.signum(), after.signum());
            assert!(after.abs() > before.abs() + 20.);
        }
        assert_eq!(
            natural.iter().map(|g| &g.0).collect::<Vec<_>>(),
            spread.iter().map(|g| &g.0).collect::<Vec<_>>()
        );
    }
}

#[test]
fn cell_reading_order_changes_mixed_text_layout_and_roundtrips() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        display: "ABC אבג\nDEF דהו".into(),
        ..Default::default()
    };
    cell.style.horizontal = "left".into();
    let glyphs = |draws: &[Draw]| {
        draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some((glyph.unicode.clone(), glyph.x)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let x = |glyphs: &[(String, f32)], key: &str| {
        glyphs.iter().find(|(text, _)| text == key).unwrap().1
    };
    cell.style.reading_order = CellReadingOrder::LeftToRight;
    let ltr = glyphs(&cells::text_draws(
        &cell,
        &mut engine,
        [0., 0., 150., 55.],
        1.,
    ));
    cell.style.reading_order = CellReadingOrder::RightToLeft;
    let rtl = glyphs(&cells::text_draws(
        &cell,
        &mut engine,
        [0., 0., 150., 55.],
        1.,
    ));
    for (latin, hebrew) in [("A", "א"), ("D", "ד")] {
        assert!(x(&ltr, latin) < x(&ltr, hebrew));
        assert!(x(&rtl, latin) > x(&rtl, hebrew));
    }
    assert!(
        ltr.iter()
            .chain(&rtl)
            .all(|(text, _)| !text.contains(['\u{200e}', '\u{200f}']))
    );
    cell.style.horizontal = "general".into();
    assert_eq!(cells::horizontal(&cell), "right");
    cell.style.reading_order = CellReadingOrder::Context;
    assert_eq!(cells::horizontal(&cell), "left");
    cell.display = "  אבג ABC".into();
    assert_eq!(cells::horizontal(&cell), "right");

    cell.input = "ABC אבג".into();
    cell.style.reading_order = CellReadingOrder::RightToLeft;
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("reading-order.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let target = sheet(&mut doc);
        target.widths.insert(1, 150.);
        target.cells.insert("A1".into(), cell.clone());
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert_eq!(
            sheet(&mut reopened).cells["A1"].style.reading_order,
            CellReadingOrder::RightToLeft
        );
        let pages = wxele::layout::pages(&reopened, &mut engine).unwrap();
        let printed = glyphs(&pages[0].draws);
        assert!(x(&printed, "A") > x(&printed, "א"));
    }
}

#[test]
fn fill_alignment_repeats_whole_values_across_empty_matching_cells() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let full = [(1, 0., 48.), (2, 48., 48.), (3, 96., 48.)];
    let glyphs = |draws: &[Draw]| {
        draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "A" | "B") => {
                    Some((glyph.unicode.clone(), glyph.x))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("fill-alignment.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let target = sheet(&mut doc);
        for column in 1..=3 {
            target.widths.insert(column, 48.);
            target.ensure_cell(1, column).style.horizontal = "fill".into();
        }
        target.ensure_cell(1, 1).input = "AB".into();
        target.ensure_cell(1, 3).input = "stop".into();
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        let target = sheet(&mut reopened);
        assert_eq!(target.cells["B1"].style.horizontal, "fill");
        assert!(target.cells["B1"].input.is_empty());
        let full_draws = cells::sheet_draws(target, &[(1, 0., 20.)], &full, &mut engine, 1., false);
        let repeated = glyphs(&full_draws);
        assert!(repeated.len() >= 6);
        assert!(
            repeated
                .chunks(2)
                .all(|pair| pair.len() == 2 && pair[0].0 == "A" && pair[1].0 == "B")
        );
        assert!(repeated.iter().any(|(_, x)| *x > 48.));
        assert!(repeated.iter().all(|(_, x)| *x < 96.));
        let crop = glyphs(&cells::sheet_draws(
            target,
            &[(1, 0., 20.)],
            &[(2, 0., 48.)],
            &mut engine,
            1.,
            false,
        ));
        assert!(!crop.is_empty());
        for (text, x) in crop {
            assert!(repeated.iter().any(|(full_text, full_x)| *full_text == text && (full_x - x - 48.).abs() < 0.1));
        }
    }
}

#[test]
fn center_across_selection_keeps_geometry_without_merging() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let full = [(1, 0., 48.), (2, 48., 48.), (3, 96., 48.), (4, 144., 48.)];
    let cropped = [(2, 0., 48.), (3, 48., 48.)];
    let glyph_x = |draws: &[Draw]| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "X" => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("center-across.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let target = sheet(&mut doc);
        for c in 1..=4 {
            target.widths.insert(c, 48.);
            target.ensure_cell(1, c).style.horizontal = "centerContinuous".into();
        }
        target.ensure_cell(1, 1).input = "X".into();
        target.ensure_cell(1, 4).input = "Y".into();
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        let target = sheet(&mut reopened);
        assert!(target.merges.is_empty());
        assert_eq!(target.cells["C1"].style.horizontal, "centerContinuous");
        let draws = cells::sheet_draws(target, &[(1, 0., 20.)], &full, &mut engine, 1., false);
        let x = glyph_x(&draws);
        assert!((65. ..72.).contains(&x), "{x}");
        let part = cells::sheet_draws(target, &[(1, 0., 20.)], &cropped, &mut engine, 1., false);
        assert!((glyph_x(&part) + 48. - x).abs() < 0.1);
        assert!(
            part.iter()
                .any(|draw| matches!(draw, Draw::Clip { x, w, .. } if *x == 0. && *w == 96.))
        );
        target.ensure_cell(1, 2).input = "stop".into();
        reopened.recalculate();
        let blocked = cells::sheet_draws(
            sheet(&mut reopened),
            &[(1, 0., 20.)],
            &full,
            &mut engine,
            1.,
            false,
        );
        assert!((glyph_x(&blocked) + 48. - x).abs() < 0.1);
    }
}

#[test]
fn distributed_alignment_preserves_words_and_spreads_lines_in_both_excel_formats() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        display: "AB CD\n日本語".into(),
        ..Default::default()
    };
    cell.style.underline = "single".into();
    cell.style.vertical = "top".into();
    let positions = |draws: &[Draw]| {
        draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if !glyph.unicode.trim().is_empty() => {
                    Some((glyph.unicode.clone(), glyph.x, glyph.y))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let plain = positions(&cells::text_draws(
        &cell,
        &mut engine,
        [0., 0., 140., 80.],
        1.,
    ));
    cell.style.horizontal = "distributed".into();
    cell.style.vertical = "distributed".into();
    cell.style.indent = 1;
    let natural_last = positions(&cells::text_draws(
        &cell,
        &mut engine,
        [0., 0., 140., 80.],
        1.,
    ));
    cell.style.justify_last_line = true;
    let draws = cells::text_draws(&cell, &mut engine, [0., 0., 140., 80.], 1.);
    let spread = positions(&draws);
    assert_eq!(
        spread.iter().map(|g| g.0.as_str()).collect::<String>(),
        "ABCD日本語"
    );
    assert!(((spread[1].1 - spread[0].1) - (plain[1].1 - plain[0].1)).abs() < 0.1);
    assert!(spread[2].1 - spread[1].1 > 60.);
    assert!(spread[6].1 - spread[4].1 > 75.);
    assert!(natural_last[6].1 - natural_last[4].1 < 45.);
    assert!((natural_last[2].1 - spread[2].1).abs() < 0.1);
    assert!(spread[4].2 - spread[0].2 > 55.);
    assert!(
        draws
            .iter()
            .any(|draw| matches!(draw, Draw::Line { x, x2, y, .. }
        if x2 - x > 95. && *y > 55.))
    );

    let temp = Temp::new();
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("distributed.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let target = sheet(&mut doc);
        target.print.fit_width = false;
        target.widths.insert(1, 140.);
        target.heights.insert(1, 80.);
        cell.input.clone_from(&cell.display);
        target.cells.insert("A1".into(), cell.clone());
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        let stored = &sheet(&mut reopened).cells["A1"].style;
        assert_eq!(stored.horizontal, "distributed");
        assert_eq!(stored.vertical, "distributed");
        assert!(stored.justify_last_line);
        let pages = wxele::layout::pages(&reopened, &mut engine).unwrap();
        let printed = positions(&pages[0].draws);
        assert!(printed[2].1 - printed[1].1 > 60.);
        assert!(printed[4].2 - printed[0].2 > 55.);
    }
}

#[test]
fn formatting_and_hidden_dimensions_survive_multiple_saves_and_recovery() {
    let temp = Temp::new();
    let path = temp.0.join("format.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut doc);
    s.default_row_height = 23.;
    s.default_column_width = 72.;
    s.hidden_rows.insert(7);
    s.hidden_columns.insert(5);
    s.heights.insert(7, 31.);
    s.widths.insert(5, 80.);
    let mut c = Cell {
        input: "日本語 Tiếng Việt 🦀".into(),
        ..Default::default()
    };
    c.style.font = "Calibri".into();
    c.style.horizontal = "center".into();
    c.style.vertical = "top".into();
    c.style.wrap = true;
    c.style.text_rotation = 135;
    c.style.indent = 2;
    c.style.borders.bottom = Some(CellBorder {
        style: "double".into(),
        color: [12, 34, 56],
    });
    c.style.borders.diagonal_up = true;
    c.style.borders.diagonal = Some(CellBorder {
        style: "dotted".into(),
        color: [90, 80, 70],
    });
    let expected = c.style.clone();
    s.cells.insert("A1".into(), c);
    for _ in 0..3 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let s = sheet(&mut doc);
        assert_eq!(s.cell(1, 1).unwrap().style, expected);
        assert_eq!(s.default_row_height, 23.);
        assert!((s.default_column_width - 72.).abs() < 0.001);
        assert_eq!(s.row_height(7), 0.);
        assert_eq!(s.column_width(5), 0.);
        assert_eq!(s.heights[&7], 31.);
        assert!((s.widths[&5] - 80.).abs() < 0.001);
    }
    doc.package = None;
    let recovered = temp.0.join("recovered.xlsx");
    formats::save(&mut doc, &recovered).unwrap();
    let mut doc = formats::open(&recovered).unwrap();
    assert_eq!(sheet(&mut doc).cell(1, 1).unwrap().style, expected);
}

#[test]
fn editing_implicit_style_zero_preserves_unknown_font_and_xf_properties() {
    let temp = Temp::new();
    let path = temp.0.join("implicit.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    sheet(&mut doc).cells.insert(
        "A1".into(),
        Cell {
            input: "原文".into(),
            ..Default::default()
        },
    );
    formats::save(&mut doc, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut styles = p.get("xl/styles.xml").unwrap();
    let font = styles
        .child_mut("fonts")
        .unwrap()
        .children
        .iter_mut()
        .find_map(|n| {
            if let formats::Node::Element(e) = n {
                Some(e)
            } else {
                None
            }
        })
        .unwrap();
    font.push(Element::new("i"));
    font.push(Element::new("u").with("val", "double"));
    let xfs = styles.child_mut("cellXfs").unwrap();
    let xf = xfs
        .children
        .iter_mut()
        .find_map(|n| {
            if let formats::Node::Element(e) = n {
                Some(e)
            } else {
                None
            }
        })
        .unwrap();
    xf.set("quotePrefix", "1");
    xf.push(Element::new("protection").with("locked", "0"));
    p.put("xl/styles.xml", &styles);
    let part = sheet(&mut doc).source_part.clone().unwrap();
    let mut xml = p.get(&part).unwrap();
    let data = xml.child_mut("sheetData").unwrap();
    for row in &mut data.children {
        if let formats::Node::Element(row) = row {
            for c in &mut row.children {
                if let formats::Node::Element(c) = c {
                    c.attrs.retain(|(k, _)| k != "s");
                }
            }
        }
    }
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    sheet(&mut doc)
        .cells
        .get_mut("A1")
        .unwrap()
        .style
        .horizontal = "right".into();
    formats::save(&mut doc, &path).unwrap();
    let p = Package::read(&path).unwrap();
    let xml = p.get(&part).unwrap();
    let c = xml
        .child("sheetData")
        .unwrap()
        .elements()
        .next()
        .unwrap()
        .elements()
        .next()
        .unwrap();
    let styles = p.get("xl/styles.xml").unwrap();
    let xf = styles
        .child("cellXfs")
        .unwrap()
        .elements()
        .nth(c.attr("s").unwrap().parse().unwrap())
        .unwrap();
    assert_eq!(xf.attr("quotePrefix"), Some("1"));
    assert_eq!(xf.child("protection").unwrap().attr("locked"), Some("0"));
    let font = styles
        .child("fonts")
        .unwrap()
        .elements()
        .nth(xf.attr("fontId").unwrap().parse().unwrap())
        .unwrap();
    assert!(font.child("i").is_some());
    assert_eq!(font.child("u").unwrap().attr("val"), Some("double"));
}

#[test]
fn general_alignment_uses_value_type_instead_of_numeric_text() {
    let mut c = Cell {
        display: "123".into(),
        value_type: 2,
        ..Default::default()
    };
    assert_eq!(cells::horizontal(&c), "left");
    assert_eq!(c.number(), None);
    c.value_type = 1;
    assert_eq!(cells::horizontal(&c), "right");
    c.value_type = 4;
    assert_eq!(cells::horizontal(&c), "center");
}

fn overflow_sheet(align: &str) -> Sheet {
    let mut s = Sheet::new("Overflow");
    s.default_column_width = 40.;
    s.default_row_height = 24.;
    let text = "ABCDEFGHIJKLMNO 日本語 Tiếng Việt";
    let mut cell = Cell {
        input: text.into(),
        value: text.into(),
        display: text.into(),
        value_type: 2,
        ..Default::default()
    };
    cell.style.horizontal = align.into();
    s.cells.insert("C1".into(), cell);
    s
}
fn overflow_draws(s: &Sheet, columns: &[(u32, f32, f32)]) -> Vec<Draw> {
    cells::sheet_draws(
        s,
        &[(1, 0., 24.)],
        columns,
        &mut TextEngine::default(),
        1.,
        false,
    )
}
fn first_clip(draws: &[Draw]) -> [f32; 4] {
    draws
        .iter()
        .find_map(|d| {
            if let Draw::Clip { x, y, w, h } = d {
                Some([*x, *y, *w, *h])
            } else {
                None
            }
        })
        .unwrap()
}
fn five_columns() -> Vec<(u32, f32, f32)> {
    (1..=5).map(|c| (c, (c - 1) as f32 * 40., 40.)).collect()
}

#[test]
fn unwrapped_text_overflows_in_its_alignment_direction_and_keeps_its_anchor() {
    let cols = five_columns();
    for (align, expected) in [
        ("left", [80., 0., 120., 24.]),
        ("right", [0., 0., 120., 24.]),
        ("center", [0., 0., 200., 24.]),
    ] {
        let s = overflow_sheet(align);
        let draws = overflow_draws(&s, &cols);
        assert_eq!(first_clip(&draws), expected, "{align}");
        let glyphs = draws
            .iter()
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert!(glyphs.len() > 10);
        if align == "left" {
            assert!(glyphs.iter().any(|g| g.x > 120.));
        }
        if align == "right" {
            assert!(glyphs.iter().any(|g| g.x < 80.));
        }
        // Blocking only the left side must not move a centered text run.
        if align == "center" {
            let mut blocked = s.clone();
            blocked.cells.insert(
                "B1".into(),
                Cell {
                    input: "=\"\"".into(),
                    value_type: 2,
                    ..Default::default()
                },
            );
            let blocked = overflow_draws(&blocked, &cols);
            assert!(
                blocked.iter().any(
                    |d| matches!(d, Draw::Clip{x,y,w,h} if [*x,*y,*w,*h] == [80.,0.,120.,24.])
                )
            );
            let positions = |ds: &[Draw]| {
                ds.iter()
                    .filter_map(|d| {
                        if let Draw::Glyph(g) = d {
                            Some(g.x)
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(positions(&draws), positions(&blocked));
            let mut both = s.clone();
            for addr in ["B1", "D1"] {
                both.cells.insert(
                    addr.into(),
                    Cell {
                        input: "=\"\"".into(),
                        value_type: 2,
                        ..Default::default()
                    },
                );
            }
            let both = overflow_draws(&both, &cols);
            for (a, b) in positions(&draws).iter().zip(positions(&both)) {
                assert!(
                    (a - b).abs() < 0.01,
                    "a blocker clips centered text without moving it"
                );
            }
        }
    }
}

#[test]
fn values_formulas_and_merges_block_overflow_but_styled_blank_cells_do_not() {
    let cols = five_columns();
    for blocker in [" ", "=\"\"", "0"] {
        let mut s = overflow_sheet("left");
        s.cells.insert(
            "D1".into(),
            Cell {
                input: blocker.into(),
                ..Default::default()
            },
        );
        assert_eq!(first_clip(&overflow_draws(&s, &cols)), [80., 0., 40., 24.]);
    }
    let mut s = overflow_sheet("left");
    s.cells.entry("D1".into()).or_default().style.fill = Some([240, 240, 250]);
    assert_eq!(first_clip(&overflow_draws(&s, &cols)), [80., 0., 120., 24.]);
    s.merges.push("D1:E1".into());
    assert_eq!(first_clip(&overflow_draws(&s, &cols)), [80., 0., 40., 24.]);
}

#[test]
fn overflow_stops_at_print_mapping_gaps_and_crosses_hidden_columns() {
    let mut s = overflow_sheet("left");
    assert_eq!(
        first_clip(&overflow_draws(&s, &[(3, 0., 40.), (5, 40., 40.)])),
        [0., 0., 40., 24.]
    );
    s.hidden_columns.insert(4);
    s.cells.insert(
        "D1".into(),
        Cell {
            input: "hidden content".into(),
            ..Default::default()
        },
    );
    assert_eq!(
        first_clip(&overflow_draws(
            &s,
            &[(3, 0., 40.), (4, 40., 0.), (5, 40., 40.)]
        )),
        [0., 0., 80., 24.]
    );
    assert_eq!(
        first_clip(&overflow_draws(&s, &[(3, 0., 40.)])),
        [0., 0., 40., 24.]
    );
}

#[test]
fn overflow_respects_an_omitted_narrow_column_near_the_sheet_edge() {
    let mut sheet = Sheet::new("Sheet");
    sheet.default_column_width = 1000.;
    sheet
        .widths
        .extend([(16_382, 40.), (16_383, 0.25), (16_384, 40.)]);
    let source = sheet.ensure_cell(1, 16_382);
    source.display = "日本語の長い文字列が続きます".into();
    source.input.clone_from(&source.display);
    source.style.horizontal = "left".into();
    let columns = [(16_382, 0., 40.), (16_384, 40., 40.)];
    assert_eq!(
        first_clip(&overflow_draws(&sheet, &columns)),
        [0., 0., 40., 24.]
    );
    sheet.hidden_columns.insert(16_383);
    assert_eq!(
        first_clip(&overflow_draws(&sheet, &columns)),
        [0., 0., 80., 24.]
    );
}

#[test]
fn overflow_suppresses_crossed_gridlines_but_keeps_explicit_borders() {
    let mut s = overflow_sheet("left");
    s.cells.get_mut("C1").unwrap().style.borders.right = Some(CellBorder {
        style: "thin".into(),
        color: [220, 0, 0],
    });
    let draws = cells::sheet_draws(
        &s,
        &[(1, 0., 24.)],
        &five_columns(),
        &mut TextEngine::default(),
        1.,
        true,
    );
    assert!(
        !draws
            .iter()
            .any(|d| matches!(d, Draw::Line{x,x2,..} if *x == 120. && *x2 == 120.))
    );
    assert!(
        draws
            .iter()
            .any(|d| matches!(d, Draw::Path{stroke:Some(s),..} if s.color == [220,0,0,255]))
    );
    assert!(
        draws
            .iter()
            .any(|d| matches!(d, Draw::Line{y,y2,..} if *y == 24. && *y2 == 24.))
    );
}

#[test]
fn merged_outer_borders_follow_hidden_rows_and_columns_into_print() {
    let temp = Temp::new();
    let path = temp.0.join("hidden-merge.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut doc);
    s.merges.push("A1:C3".into());
    s.hidden_rows.extend([1, 3]);
    s.hidden_columns.extend([1, 3]);
    s.widths.insert(2, 40.);
    s.heights.insert(2, 20.);
    s.print.range = "A1:C3".into();
    s.print.grid = false;
    s.print.fit_width = false;
    let border = |color| {
        Some(CellBorder {
            style: "thin".into(),
            color,
        })
    };
    s.ensure_cell(1, 2).style.borders.top = border([160, 0, 0]);
    s.ensure_cell(3, 2).style.borders.bottom = border([0, 160, 0]);
    s.ensure_cell(2, 1).style.borders.left = border([0, 0, 160]);
    s.ensure_cell(2, 3).style.borders.right = border([160, 0, 160]);
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let s = sheet(&mut doc);
    let width = s.column_width(2);
    let height = s.row_height(2);
    let margins = s.print.page_margins();
    let mut engine = TextEngine::default();
    let assert_outline =
        |draws: &[Draw], x, y, inset| {
            for (color, start, end) in [
                ([160, 0, 0, 255], [x, y + inset], [x + width, y + inset]),
                ([0, 160, 0, 255], [x, y + height], [x + width, y + height]),
                ([0, 0, 160, 255], [x + inset, y], [x + inset, y + height]),
                ([160, 0, 160, 255], [x + width, y], [x + width, y + height]),
            ] {
                assert!(draws.iter().any(|draw| matches!(draw,
                Draw::Path { commands, stroke: Some(stroke), .. }
                if stroke.color == color
                    && stroke.width == 0.5
                    && commands.as_slice() == [PathCommand::Move(start), PathCommand::Line(end)]
            )), "missing border {color:?} from {start:?} to {end:?}");
            }
        };
    let draws = cells::sheet_draws(
        s,
        &[(2, 0., height)],
        &[(2, 0., width)],
        &mut engine,
        1.,
        false,
    );
    assert_outline(&draws, 0., 0., 0.);
    let pages = wxele::layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert_outline(&pages[0].draws, margins.left, margins.top, 0.25);
}

#[test]
fn merged_diagonal_survives_hidden_zero_and_is_clipped_at_page_break() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut doc);
    s.merges.push("A1:C4".into());
    s.show_zeros = false;
    s.hidden_rows.insert(1);
    s.hidden_columns.insert(1);
    s.widths.extend([(2, 40.), (3, 40.)]);
    s.heights.extend([(2, 20.), (3, 20.), (4, 20.)]);
    s.print.range = "A1:C4".into();
    s.print.fit_width = false;
    s.print.row_breaks.push(2);
    let owner = s.ensure_cell(1, 1);
    owner.input = "0".into();
    owner.style.borders.diagonal_down = true;
    owner.style.borders.diagonal = Some(CellBorder {
        style: "thin".into(),
        color: [144, 16, 115],
    });
    doc.recalculate();
    let mut engine = TextEngine::default();
    let s = sheet(&mut doc);
    let draws = cells::sheet_draws(
        s,
        &[(2, 0., 20.), (3, 20., 20.), (4, 40., 20.)],
        &[(2, 0., 40.), (3, 40., 40.)],
        &mut engine,
        1.,
        false,
    );
    let diagonal = |draw: &Draw, start, end| {
        matches!(draw, Draw::Path { commands, stroke: Some(stroke), .. }
            if stroke.color == [144, 16, 115, 255]
                && commands.as_slice() == [PathCommand::Move(start), PathCommand::Line(end)])
    };
    assert!(
        draws
            .iter()
            .any(|draw| diagonal(draw, [0., 0.], [80., 60.]))
    );
    assert!(!draws.iter().any(|draw| matches!(draw, Draw::Glyph(_))));
    let m = s.print.page_margins();
    let pages = wxele::layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, offset, clip_height) in [(&pages[0], 0., 20.), (&pages[1], 20., 40.)] {
        assert!(
            page.draws.windows(3).any(|draws| {
                let Draw::Path {
                    commands,
                    stroke: Some(stroke),
                    ..
                } = &draws[1]
                else {
                    return false;
                };
                let [PathCommand::Move(start), PathCommand::Line(end)] = commands.as_slice() else {
                    return false;
                };
                let on_diagonal = |point: &[f32; 2]| {
                    ((point[0] - m.left) * 0.75 + m.top - offset - point[1]).abs() < 0.001
                };
                matches!(&draws[0], Draw::Clip { x, y, w, h }
                if *x == m.left && *y == m.top && *w == 80. && *h == clip_height)
                    && stroke.color == [144, 16, 115, 255]
                    && on_diagonal(start)
                    && on_diagonal(end)
                    && start[1] <= m.top
                    && end[1] >= m.top + clip_height
                    && matches!(draws[2], Draw::EndClip)
            }),
            "offset {offset}: {:?}",
            page.draws
        );
    }
}

#[test]
fn wrapping_shrink_stacked_text_and_numeric_values_keep_cell_clipping() {
    let cols = five_columns();
    for mode in 0..4 {
        let mut s = overflow_sheet("left");
        let c = s.cells.get_mut("C1").unwrap();
        match mode {
            0 => c.style.wrap = true,
            1 => c.style.shrink_to_fit = true,
            2 => c.style.text_rotation = 255,
            _ => {
                c.value_type = 1;
                c.value = "12345678901234567890".into();
            }
        }
        assert_eq!(first_clip(&overflow_draws(&s, &cols)), [80., 0., 40., 24.]);
    }
}

#[test]
fn rotated_text_spills_into_empty_cells_within_saved_print_area() {
    let temp = Temp::new();
    let path = temp.0.join("rotated-overflow.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let s = sheet(&mut doc);
    s.default_column_width = 30.;
    s.default_row_height = 48.;
    s.print.range = "A1:C1".into();
    s.print.fit_width = false;
    s.print.scale = 1.;
    s.print.margins = Some(PageMargins {
        left: 36.,
        right: 36.,
        top: 36.,
        bottom: 36.,
        header: 18.,
        footer: 18.,
    });
    let cell = s.ensure_cell(1, 1);
    cell.input = "Rotated heading".into();
    cell.style.text_rotation = 15;
    cell.style.wrap = false;
    cell.style.color = [255, 0, 0];

    let mut engine = TextEngine::default();
    for (range, blocker, should_spill) in [
        ("A1:C1", "", true),
        ("A1", "", false),
        ("A1:C1", "=\"\"", false),
    ] {
        let s = sheet(&mut doc);
        s.print.range = range.into();
        if !blocker.is_empty() {
            s.ensure_cell(1, 2).input = blocker.into();
        }
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = wxele::layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        let is_text = |pixel: &[u8]| pixel[0] > 200 && pixel[1] < 128 && pixel[2] < 128;
        let red_pixels = || {
            pixels
                .chunks_exact(4)
                .enumerate()
                .filter(|(_, pixel)| is_text(pixel))
                .map(|(index, _)| index % width as usize)
        };
        assert!(red_pixels().any(|x| (36..66).contains(&x)));
        assert_eq!(
            red_pixels().any(|x| x >= 66),
            should_spill,
            "{range}, {blocker}"
        );
    }
}

#[test]
fn overflow_raster_ink_is_clipped_by_a_formula_returning_empty_after_save_and_reopen() {
    let temp = Temp::new();
    let path = temp.0.join("overflow.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    doc.content = Content::Sheets(vec![overflow_sheet("left")]);
    let ink = |s: &Sheet| {
        let mut engine = TextEngine::default();
        let page = wxele::layout::Page {
            width: 200.,
            height: 24.,
            label: String::new(),
            draws: cells::sheet_draws(s, &[(1, 0., 24.)], &five_columns(), &mut engine, 1., false),
        };
        let (w, _, rgba) = engine.raster(&page, 2.);
        (0..48)
            .flat_map(|y| (250..390).map(move |x| (y * w as usize + x) * 4))
            .filter(|&p| rgba[p..p + 3].iter().any(|&v| v < 180))
            .count()
    };
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    assert!(
        ink(sheet(&mut doc)) > 20,
        "text must visibly reach the empty neighboring cell"
    );
    sheet(&mut doc).cells.insert(
        "D1".into(),
        Cell {
            input: "=\"\"".into(),
            ..Default::default()
        },
    );
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let s = sheet(&mut doc);
        assert_eq!(s.cells["D1"].display, "");
        assert_eq!(s.cells["D1"].input, "=\"\"");
        assert_eq!(
            ink(s),
            0,
            "the invisible formula must stop actual raster ink"
        );
    }
}

#[test]
fn general_numbers_fit_cell_width_without_rounding_the_stored_value() {
    let value = (1f64 / 3.).to_string();
    let cell = Cell {
        input: "=1/3".into(),
        value: value.clone(),
        display: value.clone(),
        value_type: 1,
        ..Default::default()
    };
    let draws = cells::text_draws(&cell, &mut TextEngine::default(), [0., 0., 64., 20.], 1.);
    let text = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.unicode.as_str())
            } else {
                None
            }
        })
        .collect::<String>();
    assert!(!text.contains('#'));
    let number = text.parse::<f64>().unwrap();
    assert!((number - 1. / 3.).abs() < 0.0001);
    assert_eq!(cell.value, value);
}

#[test]
fn hidden_dimensions_do_not_move_drawing_anchors() {
    let mut s = Sheet::new("Sheet1");
    s.default_column_width = 50.;
    s.default_row_height = 18.;
    s.widths.insert(2, 80.);
    s.heights.insert(2, 30.);
    s.hidden_columns.insert(2);
    s.hidden_rows.insert(2);
    assert_eq!(s.column_x(3), 50.);
    assert_eq!(s.row_y(3), 18.);
    assert_eq!(s.column_width(2), 0.);
    assert_eq!(s.row_height(2), 0.);
}

#[test]
fn rotated_distributed_alignment_moves_words_and_lines_before_rotation() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        display: "AB CD\n日本語".into(),
        ..Default::default()
    };
    cell.style.text_rotation = 90;
    cell.style.underline = "single".into();
    cell.style.horizontal = "distributed".into();
    cell.style.vertical = "distributed".into();
    cell.style.justify_last_line = true;
    let draws = cells::text_draws(&cell, &mut engine, [0., 0., 100., 140.], 1.);
    let glyphs = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if !glyph.unicode.trim().is_empty() => Some(glyph),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        glyphs
            .iter()
            .map(|g| g.unicode.as_str())
            .collect::<String>(),
        "ABCD日本語"
    );
    assert!(glyphs.iter().all(|g| g.rotation == -90.));
    assert!((glyphs[0].y - glyphs[1].y).abs() < 15.);
    assert!(glyphs[1].y - glyphs[2].y > 65.);
    assert!(glyphs[4].x - glyphs[0].x > 70.);
    assert!(
        draws
            .iter()
            .any(|draw| matches!(draw, Draw::Line { x, y, x2, y2, .. }
        if (x - x2).abs() < 0.1 && (y - y2).abs() > 120.))
    );
    assert!(matches!(draws.first(), Some(Draw::Clip { w, h, .. }) if *w == 100. && *h == 140.));
}

#[test]
fn explicit_borders_render_without_print_grid_and_rotated_text_stays_clipped() {
    let mut s = Sheet::new("Sheet1");
    let mut c = Cell {
        display: "日本語 Tiếng Việt 🦀".into(),
        ..Default::default()
    };
    c.style.text_rotation = 45;
    c.style.borders.bottom = Some(CellBorder {
        style: "thick".into(),
        color: [255, 0, 0],
    });
    s.cells.insert("A1".into(), c);
    let mut engine = TextEngine::default();
    let draws = cells::sheet_draws(
        &s,
        &[(1, 0., 40.)],
        &[(1, 0., 160.)],
        &mut engine,
        1.,
        false,
    );
    assert!(
        draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if g.rotation == -45.))
    );
    assert!(
        draws
            .iter()
            .any(|d| matches!(d,Draw::Clip {w,h,..} if *w == 160. && *h == 40.))
    );
    assert!(draws.iter().any(
        |d| matches!(d, Draw::Path {stroke:Some(stroke),..} if stroke.color == [255,0,0,255])
    ));
}

#[test]
fn border_commands_expand_merges_and_remove_conflicting_neighbor_edges() {
    use cells::BorderPreset::*;
    let mut s = Sheet::new("Sheet1");
    let line = CellBorder {
        style: "thin".into(),
        color: [0, 0, 0],
    };
    s.merges.push("B2:C3".into());
    let mut neighbor = Cell::default();
    neighbor.style.borders.right = Some(CellBorder {
        style: "thick".into(),
        color: [255, 0, 0],
    });
    s.cells.insert("A2".into(), neighbor);
    cells::apply_borders(&mut s, (2, 2, 2, 2), Outer, line.clone()).unwrap();
    assert!(s.cell(2, 1).unwrap().style.borders.right.is_none());
    assert!(s.cell(2, 2).unwrap().style.borders.top.is_some());
    assert!(s.cell(3, 3).unwrap().style.borders.bottom.is_some());
    assert!(s.cell(2, 2).unwrap().style.borders.right.is_none());
    cells::apply_borders(&mut s, (2, 2, 3, 3), None, line).unwrap();
    for r in 2..=3 {
        for c in 2..=3 {
            assert_eq!(s.cell(r, c).unwrap().style.borders, CellBorders::default());
        }
    }
}

#[test]
fn autofit_uses_wrapping_and_keeps_manually_hidden_rows() {
    let mut s = Sheet::new("Sheet1");
    s.widths.insert(1, 55.);
    let mut c = Cell {
        display: "日本語 中文 한국어 Tiếng Việt 🦀 日本語 中文 한국어".into(),
        ..Default::default()
    };
    c.style.wrap = true;
    s.cells.insert("A1".into(), c.clone());
    s.cells.insert("A2".into(), c);
    s.hidden_rows.insert(2);
    s.heights.insert(2, 35.);
    let mut engine = TextEngine::default();
    cells::autofit_rows(&mut s, 1, 2, &mut engine).unwrap();
    assert!(s.row_height(1) > 50.);
    assert_eq!(s.row_height(2), 0.);
    assert_eq!(s.heights[&2], 35.);
    s.widths.insert(1, 600.);
    cells::autofit_rows(&mut s, 1, 1, &mut engine).unwrap();
    assert!(s.row_height(1) <= s.default_row_height + 0.01);
}

#[test]
fn autofit_multirow_merges_distributes_height_only_to_selected_visible_rows() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let mut engine = TextEngine::default();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.merges.push("A1:B4".into());
    sheet.widths.extend([(1, 24.), (2, 24.)]);
    sheet.hidden_rows.insert(2);
    sheet.heights.extend([(1, 24.), (2, 38.)]);
    let owner = sheet.ensure_cell(1, 1);
    owner.input = "日本語 中文 한국어 Tiếng Việt 😀\n".repeat(3);
    owner.display.clone_from(&owner.input);
    owner.style.wrap = true;
    let required = cells::required_height(owner, &mut engine, 48.);
    assert!(required > 60.);
    cells::autofit_rows(sheet, 2, 4, &mut engine).unwrap();
    assert_eq!(sheet.row_height(1), 24.);
    assert_eq!(sheet.row_height(2), 0.);
    assert_eq!(sheet.heights[&2], 38.);
    let height = sheet.row_height(3);
    assert!((height - sheet.row_height(4)).abs() < 0.01);
    assert!((24. + height * 2. - required).abs() < 0.01);
    cells::autofit_rows(sheet, 2, 4, &mut engine).unwrap();
    assert_eq!(sheet.row_height(3), height);
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("merged-autofit.{extension}"));
        formats::save(&mut doc.clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].merges, ["A1:B4"]);
        assert_eq!(sheets[0].row_height(1), 24.);
        assert_eq!(sheets[0].heights[&2], 38.);
        assert!((sheets[0].row_height(3) - height).abs() <= 0.06);
        assert!((sheets[0].row_height(4) - height).abs() <= 0.06);
    }
}

#[test]
fn formula_caches_preserve_string_boolean_and_error_types_after_recalculation() {
    use calamine::{Data, Reader};
    let t = Temp::new();
    let p = t.0.join("typed.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    for (addr, input) in [
        ("A1", "1"),
        ("B1", "=IF(A1=1,12,\"123\")"),
        ("C1", "=\"TRUE\""),
        ("D1", "=TRUE()"),
        ("E1", "=1/0"),
        ("F1", "=\"#VALUE!\""),
    ] {
        sheet(&mut doc).cells.insert(
            addr.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut doc, &p).unwrap();
    let mut doc = formats::open(&p).unwrap();
    sheet(&mut doc).cells.get_mut("A1").unwrap().input = "2".into();
    formats::save(&mut doc, &p).unwrap();
    let mut reader = calamine::open_workbook_auto(&p).unwrap();
    let range = reader.worksheet_range("Sheet1").unwrap();
    assert_eq!(range.get_value((0, 1)), Some(&Data::String("123".into())));
    assert_eq!(range.get_value((0, 2)), Some(&Data::String("TRUE".into())));
    assert_eq!(range.get_value((0, 3)), Some(&Data::Bool(true)));
    assert!(matches!(range.get_value((0, 4)), Some(Data::Error(_))));
    assert_eq!(
        range.get_value((0, 5)),
        Some(&Data::String("#VALUE!".into()))
    );
}

#[test]
fn workbook_theme_and_custom_indexed_colors_resolve_and_remain_linked_after_edit() {
    let t = Temp::new();
    let path = t.0.join("theme.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    sheet(&mut doc).cells.insert(
        "A1".into(),
        Cell {
            input: "色の検証".into(),
            ..Default::default()
        },
    );
    formats::save(&mut doc, &path).unwrap();
    let part = sheet(&mut doc).source_part.clone().unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut theme = Element::new("a:theme").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    let mut elements = Element::new("a:themeElements");
    let mut scheme = Element::new("a:clrScheme").with("name", "Test");
    let mut accent = Element::new("a:accent1");
    accent.push(Element::new("a:srgbClr").with("val", "646464"));
    scheme.push(accent);
    elements.push(scheme);
    theme.push(elements);
    p.put("xl/theme/custom.xml", &theme);
    let mut rels = p.get("xl/_rels/workbook.xml.rels").unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", "testTheme")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
            )
            .with("Target", "theme/custom.xml"),
    );
    p.put("xl/_rels/workbook.xml.rels", &rels);
    let mut styles = p.get("xl/styles.xml").unwrap();
    let mut font = Element::new("font");
    font.push(Element::new("color").with("theme", "4").with("tint", "0.5"));
    styles.child_mut("fonts").unwrap().push(font);
    let font_id = styles.child("fonts").unwrap().elements().count() - 1;
    styles
        .child_mut("fonts")
        .unwrap()
        .set("count", &(font_id + 1).to_string());
    let mut fill = Element::new("fill");
    let mut pattern = Element::new("patternFill").with("patternType", "solid");
    pattern.push(Element::new("fgColor").with("indexed", "0"));
    fill.push(pattern);
    styles.child_mut("fills").unwrap().push(fill);
    let fill_id = styles.child("fills").unwrap().elements().count() - 1;
    styles
        .child_mut("fills")
        .unwrap()
        .set("count", &(fill_id + 1).to_string());
    let mut colors = Element::new("colors");
    let mut indexed = Element::new("indexedColors");
    indexed.push(Element::new("rgbColor").with("rgb", "FF0A141E"));
    colors.push(indexed);
    styles.push(colors);
    let xf = Element::new("xf")
        .with("fontId", &font_id.to_string())
        .with("fillId", &fill_id.to_string())
        .with("borderId", "0")
        .with("numFmtId", "0");
    styles.child_mut("cellXfs").unwrap().push(xf);
    let xf_id = styles.child("cellXfs").unwrap().elements().count() - 1;
    styles
        .child_mut("cellXfs")
        .unwrap()
        .set("count", &(xf_id + 1).to_string());
    p.put("xl/styles.xml", &styles);
    let mut xml = p.get(&part).unwrap();
    for row in &mut xml.child_mut("sheetData").unwrap().children {
        if let formats::Node::Element(row) = row {
            for c in &mut row.children {
                if let formats::Node::Element(c) = c {
                    c.set("s", &xf_id.to_string());
                }
            }
        }
    }
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let c = sheet(&mut doc).cells.get_mut("A1").unwrap();
    assert_eq!(c.style.color, [178, 178, 178]);
    assert_eq!(c.style.fill, Some([10, 20, 30]));
    c.style.wrap = true;
    formats::save(&mut doc, &path).unwrap();
    let p = Package::read(&path).unwrap();
    let styles = p.get("xl/styles.xml").unwrap();
    assert_eq!(
        styles.child("fonts").unwrap().elements().count(),
        font_id + 1
    );
    assert_eq!(
        styles.child("fills").unwrap().elements().count(),
        fill_id + 1
    );
    assert!(
        styles
            .child("fonts")
            .unwrap()
            .elements()
            .nth(font_id)
            .unwrap()
            .child("color")
            .unwrap()
            .attr("theme")
            .is_some()
    );
}

#[test]
fn autofitted_column_width_keeps_its_fit_flag_in_xlsx_and_xls() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("column-autofit.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        sheet(&mut doc).ensure_cell(1, 1).input = "日本語の長い見出しを自動調整します".into();
        doc.recalculate();
        let target = sheet(&mut doc);
        cells::autofit_columns(target, 1, 1, &mut engine).unwrap();
        let width = target.widths[&1];
        target.widths.insert(2, width);
        formats::save(&mut doc, &path).unwrap();

        let mut reopened = formats::open(&path).unwrap();
        let target = sheet(&mut reopened);
        assert_eq!(target.widths[&1], target.widths[&2]);
        assert!((target.widths[&1] - width).abs() < 0.02);
        assert_eq!(
            target.automatic_column_widths.get(&1),
            target.widths.get(&1)
        );
        assert!(!target.automatic_column_widths.contains_key(&2));
        target.automatic_column_widths.remove(&1);
        formats::save(&mut reopened, &path).unwrap();
        let mut restored = formats::open(&path).unwrap();
        assert!(sheet(&mut restored).automatic_column_widths.is_empty());
    }
}

#[test]
fn formula_view_autofit_measures_formula_text_in_display_coordinates() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let formula = "=SUM(1,2,3,4,5,6,7,8,9,10,11,12)";
    let target = sheet(&mut doc);
    target.widths.insert(1, 32.);
    let cell = target.ensure_cell(1, 1);
    cell.input = formula.into();
    cell.style.wrap = true;
    doc.recalculate();
    let target = sheet(&mut doc);
    target.show_formulas = true;
    let mut plain = target.clone();
    plain.show_formulas = false;
    plain.widths.insert(1, 64.);
    let cell = plain.ensure_cell(1, 1);
    cell.input = format!("'{formula}");
    cell.display = formula.into();
    cell.value = formula.into();
    cell.value_type = 2;
    let mut engine = TextEngine::default();
    cells::autofit_rows(target, 1, 1, &mut engine).unwrap();
    cells::autofit_rows(&mut plain, 1, 1, &mut engine).unwrap();
    assert!(target.row_height(1) > target.default_row_height);
    assert_eq!(target.row_height(1), plain.row_height(1));
    cells::autofit_columns(target, 1, 1, &mut engine).unwrap();
    cells::autofit_columns(&mut plain, 1, 1, &mut engine).unwrap();
    assert!((0. ..0.75 + f32::EPSILON).contains(&(target.column_width(1) - plain.column_width(1))));
    assert_eq!(target.column_width(1), 2. * target.widths[&1]);
}

#[test]
fn autofit_columns_measures_unicode_formatted_values_and_explicit_lines() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    for (a, input, format) in [
        ("A1", "日本語 中文 한국어 Tiếng Việt 😀", "General"),
        ("B1", "1234.5", "#,##0.00"),
        ("C1", "1234.5", "0"),
        ("D1", "small\nlonger explicit line", "General"),
    ] {
        ss[0].cells.insert(
            a.into(),
            Cell {
                input: input.into(),
                style: Style {
                    wrap: false,
                    number_format: format.into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    doc.recalculate();
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let mut engine = TextEngine::default();
    cells::autofit_columns(&mut ss[0], 1, 4, &mut engine).unwrap();
    assert!(ss[0].column_width(1) > 160.);
    assert!(ss[0].column_width(2) > ss[0].column_width(3));
    let width = ss[0].column_width(4);
    let mut single = ss[0].cells["D1"].clone();
    single.display = "longer explicit line".into();
    ss[0].cells.insert("E1".into(), single);
    cells::autofit_columns(&mut ss[0], 5, 5, &mut engine).unwrap();
    assert_eq!(width, ss[0].column_width(5));
    let before = ss[0].widths.clone();
    cells::autofit_columns(&mut ss[0], 1, 5, &mut engine).unwrap();
    assert_eq!(ss[0].widths, before);
}

#[test]
fn autofit_columns_respects_hidden_cells_merges_limits_and_failed_operation_atomicity() {
    let mut s = Sheet::new("Sheet1");
    let cell = |text: &str| Cell {
        display: text.into(),
        ..Default::default()
    };
    s.cells.insert("A1".into(), cell("visible"));
    s.cells.insert("A2".into(), cell(&"hidden".repeat(100)));
    s.hidden_rows.insert(2);
    s.hidden_columns.insert(2);
    s.widths.insert(2, 125.);
    s.cells.insert("B1".into(), cell("hidden column"));
    s.cells.insert("C1".into(), cell(&"merged".repeat(100)));
    s.merges.push("C1:D1".into());
    s.cells.insert("E1".into(), cell(&"limit".repeat(500)));
    let mut engine = TextEngine::default();
    cells::autofit_columns(&mut s, 1, 6, &mut engine).unwrap();
    assert!(s.column_width(1) < 100.);
    assert_eq!(s.widths[&2], 125.);
    assert_eq!(s.column_width(2), 0.);
    assert!(s.column_width(3) > s.default_column_width);
    assert!(s.column_width(4) > s.default_column_width);
    assert!((s.column_width(3) - s.column_width(4)).abs() <= 0.75);
    assert_eq!(s.column_width(5), (255. * 7. + 5.) * 0.75);
    assert_eq!(s.cells["E1"].display.len(), 2500);
    let before = serde_json::to_vec(&s).unwrap();
    for (a, z) in [(0, 1), (2, 1), (1, 16385)] {
        assert!(cells::autofit_columns(&mut s, a, z, &mut engine).is_err());
        assert_eq!(serde_json::to_vec(&s).unwrap(), before);
    }
    s.cells.insert(
        "F1".into(),
        Cell {
            display: "invalid".into(),
            style: Style {
                size: f32::NAN,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let before = s.widths.clone();
    assert!(cells::autofit_columns(&mut s, 1, 6, &mut engine).is_err());
    assert_eq!(s.widths, before);
}
#[test]
fn autofit_merged_columns_preserves_unselected_and_hidden_widths() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.merges.push("A1:E1".into());
    sheet.widths.extend([(1, 30.), (2, 120.), (5, 30.)]);
    sheet.hidden_columns.insert(2);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "日本語 中文 한국어 Tiếng Việt 😀".repeat(3);
    cell.display.clone_from(&cell.input);
    let mut engine = TextEngine::default();
    cells::autofit_columns(sheet, 2, 4, &mut engine).unwrap();
    let widths = [sheet.column_width(3), sheet.column_width(4)];
    assert_eq!(
        [sheet.widths[&1], sheet.widths[&2], sheet.widths[&5]],
        [30., 120., 30.]
    );
    assert!(
        widths
            .iter()
            .all(|&width| width > sheet.default_column_width)
    );
    assert!((widths[0] - widths[1]).abs() <= 0.75);
    cells::autofit_columns(sheet, 2, 4, &mut engine).unwrap();
    assert_eq!([sheet.column_width(3), sheet.column_width(4)], widths);
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("merged-widths.{extension}"));
        formats::save(&mut doc.clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].merges, ["A1:E1"]);
        assert!(sheets[0].hidden_columns.contains(&2));
        for (column, expected) in [3, 4].into_iter().zip(widths) {
            assert!((sheets[0].column_width(column) - expected).abs() <= 0.75);
        }
    }
}

#[test]
fn autofit_rows_measures_shrunk_text_at_its_rendered_width() {
    let mut engine = TextEngine::default();
    for (rotation, format) in [(45, "General"), (90, "0_界"), (255, "@")] {
        let mut cell = Cell {
            input: "1234567890".into(),
            value: "1234567890".into(),
            value_type: if rotation == 255 { 2 } else { 1 },
            display: "1234567890".into(),
            ..Default::default()
        };
        cell.style.size = 24.;
        cell.style.text_rotation = rotation;
        cell.style.number_format = format.into();
        let width = 9.;
        let unshrunk = cells::required_height(&cell, &mut engine, width);
        cell.style.shrink_to_fit = true;
        let fitted = cells::required_height(&cell, &mut engine, width);
        assert!(
            fitted < unshrunk / 2.,
            "{rotation}: {fitted} >= {unshrunk}/2"
        );
        let mut sheet = Sheet::new("Sheet");
        sheet.widths.insert(1, width);
        sheet.cells.insert("A1".into(), cell.clone());
        cells::autofit_rows(&mut sheet, 1, 1, &mut engine).unwrap();
        let height = sheet.row_height(1);
        assert!((height - fitted.max(sheet.default_row_height)).abs() < 0.01);
        let glyphs = cells::text_draws(&cell, &mut engine, [0., 0., width, height], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(!glyphs.is_empty());
        assert!(glyphs.iter().all(|glyph| glyph.size < 24.));
    }
}

#[test]
fn autofit_columns_uses_indentation_rotation_and_grapheme_stacking() {
    let mut s = Sheet::new("Sheet1");
    let mut base = Cell {
        display: "日本語 ABCDEFGHIJ".into(),
        style: Style {
            wrap: false,
            horizontal: "left".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    s.cells.insert("A1".into(), base.clone());
    base.style.indent = 3;
    s.cells.insert("B1".into(), base.clone());
    base.style.indent = 0;
    base.style.text_rotation = 90;
    s.cells.insert("C1".into(), base);
    for (a, rotation) in [("D1", 0), ("E1", 255)] {
        s.cells.insert(
            a.into(),
            Cell {
                display: "👩‍👩‍👧‍👦👩‍👩‍👧‍👦".into(),
                style: Style {
                    text_rotation: rotation,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    let mut engine = TextEngine::default();
    cells::autofit_columns(&mut s, 1, 5, &mut engine).unwrap();
    assert!(s.column_width(2) > s.column_width(1) + 10.);
    assert!(s.column_width(3) < s.column_width(1) / 2.);
    assert!(s.column_width(5) < s.column_width(4));
}
#[test]
fn autofit_column_dimensions_and_text_survive_xlsx_and_xls_saves() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].cells.insert(
        "A1".into(),
        Cell {
            input: "日本語 中文 한국어 Tiếng Việt 😀".into(),
            style: Style {
                wrap: false,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    ss[0].print.range = "A1:B2".into();
    d.recalculate();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let mut engine = TextEngine::default();
    cells::autofit_columns(&mut ss[0], 1, 2, &mut engine).unwrap();
    let width = ss[0].column_width(1);
    for ext in ["xlsx", "xls"] {
        let path = t.0.join(format!("autofit.{ext}"));
        let mut output = d.clone();
        formats::save(&mut output, &path).unwrap();
        let rd = formats::open(&path).unwrap();
        let Content::Sheets(ss) = &rd.content else {
            panic!()
        };
        assert!((ss[0].column_width(1) - width).abs() < 0.03);
        assert_eq!(
            ss[0].cells["A1"].display,
            "日本語 中文 한국어 Tiếng Việt 😀"
        );
        let pages = wxele::layout::pages(&rd, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
    }
}

#[test]
fn autofit_uses_icon_geometry_and_omits_hidden_values() {
    let mut sheet = Sheet::new("アイコン");
    let mut engine = TextEngine::default();
    for addr in ["A1", "B1", "C1", "D1", "E1", "F1", "A2", "B2", "C3"] {
        sheet.cells.insert(
            addr.into(),
            Cell {
                display: "1234 5678 1234 5678".into(),
                style: Style {
                    wrap: true,
                    ..Style::default()
                },
                ..Cell::default()
            },
        );
    }
    let icon = ConditionalIcon {
        level: 2,
        levels: 3,
        family: IconFamily::Arrows { gray: false },
        show_value: true,
    };
    sheet.conditional_icons = std::sync::Arc::new(
        [
            ("B1".into(), icon),
            (
                "C1".into(),
                ConditionalIcon {
                    show_value: false,
                    ..icon
                },
            ),
            (
                "D1".into(),
                ConditionalIcon {
                    family: IconFamily::None,
                    ..icon
                },
            ),
            (
                "E1".into(),
                ConditionalIcon {
                    family: IconFamily::None,
                    show_value: false,
                    ..icon
                },
            ),
            ("B2".into(), icon),
            (
                "C3".into(),
                ConditionalIcon {
                    show_value: false,
                    ..icon
                },
            ),
        ]
        .into(),
    );
    sheet.conditional_bars = std::sync::Arc::new(
        [(
            "F1".into(),
            ConditionalBar {
                length: 0.5,
                color: [32, 64, 128],
                show_value: false,
                layout: None,
            },
        )]
        .into(),
    );
    cells::autofit_columns(&mut sheet, 1, 6, &mut engine).unwrap();
    assert_eq!(sheet.column_width(2) - sheet.column_width(1), 12.);
    assert_eq!(sheet.column_width(4), sheet.column_width(1));
    assert_eq!(sheet.column_width(5), sheet.default_column_width);
    assert_eq!(sheet.column_width(6), sheet.default_column_width);
    assert!((14. ..=15.).contains(&sheet.column_width(3)));

    sheet.widths.extend([(1, 39.), (2, 39.), (3, 39.)]);
    cells::autofit_rows(&mut sheet, 1, 3, &mut engine).unwrap();
    assert_eq!(sheet.row_height(3), sheet.default_row_height);
    let icon_height = sheet.row_height(2);
    std::sync::Arc::make_mut(&mut sheet.conditional_icons).remove("B2");
    cells::autofit_rows(&mut sheet, 2, 2, &mut engine).unwrap();
    assert!(icon_height > sheet.row_height(2));
}

#[test]
fn autofit_measures_the_effective_conditional_number_format() {
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].cells.insert(
        "A1".into(),
        Cell {
            input: "1".into(),
            style: Style {
                wrap: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    d.recalculate();
    let mut engine = TextEngine::default();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    cells::autofit_columns(&mut ss[0], 1, 1, &mut engine).unwrap();
    let plain = ss[0].column_width(1);
    cells::autofit_rows(&mut ss[0], 1, 1, &mut engine).unwrap();
    let plain_height = ss[0].row_height(1);
    ss[0].conditional_rules.push(ConditionalRule {
        range: "A1".into(),
        kind: "expression".into(),
        formulas: vec!["TRUE".into()],
        format: DifferentialStyle {
            number_format: Some("0.000000000000".into()),
            ..Default::default()
        },
        ..Default::default()
    });
    d.recalculate();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    assert_eq!(ss[0].display_cell(1, 1).unwrap().display, "1.000000000000");
    cells::autofit_rows(&mut ss[0], 1, 1, &mut engine).unwrap();
    assert!(ss[0].row_height(1) > plain_height * 2.);
    cells::autofit_columns(&mut ss[0], 1, 1, &mut engine).unwrap();
    assert!(ss[0].column_width(1) > plain * 3.);
    assert_eq!(ss[0].cells["A1"].input, "1");
}
