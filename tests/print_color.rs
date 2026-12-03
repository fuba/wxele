use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use wxele::{
    formats,
    layout::{self, Draw, Page, PrintScope, TextEngine},
    model::*,
    pictures::RasterImage,
    print_color::{self, GrayImages},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-print-color-{}-{}",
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
        std::fs::remove_dir_all(p).unwrap();
    }
}
fn sm(d: &mut Document) -> &mut Sheet {
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    &mut s[0]
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let s = sm(&mut d);
    s.print.range = "A1:C4".into();
    s.print.fit_width = false;
    s.print.grid = true;
    s.print.header = "&L&K0000FFHeader 日本語".into();
    s.cells.insert(
        "A1".into(),
        Cell {
            input: "Unicode 日本語".into(),
            style: Style {
                color: [255; 3],
                fill: Some([255, 0, 0]),
                underline: "single".into(),
                borders: CellBorders {
                    bottom: Some(CellBorder {
                        style: "double".into(),
                        color: [0, 0, 255],
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
    );
    d.recalculate();
    d
}
fn colored(data: &[u8]) -> usize {
    data.chunks_exact(4)
        .filter(|p| p[0] != p[1] || p[1] != p[2])
        .count()
}

#[test]
fn inferred_print_range_ignores_empty_cell_records_but_keeps_printed_styles() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.print.fit_width = false;
    sheet.print.grid = true;
    sheet.ensure_cell(1, 1).input = "内容".into();
    sheet.ensure_cell(1_048_576, 16_384).style.number_format = "0.00".into();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);

    sm(&mut doc).ensure_cell(100, 1).style.fill = Some([23, 61, 109]);
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages.len() > 1);
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(
            draw,
            Draw::Rect {
                color: [23, 61, 109],
                ..
            }
        )
    }));

    let sheet = sm(&mut doc);
    sheet.print.black_and_white = true;
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    sm(&mut doc).print.range = "A1:A100".into();
    assert!(layout::pages(&doc, &mut engine).unwrap().len() > 1);
}

#[test]
fn inferred_print_range_skips_empty_merges_but_keeps_merged_borders() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.print.fit_width = false;
    sheet.ensure_cell(1, 1).input = "内容".into();
    sheet.merges.push("B2:XFD1048576".into());
    sheet.merges.push("A100:A102".into());
    let mut engine = TextEngine::default();
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);

    let sheet = sm(&mut doc);
    sheet.hidden_rows.insert(101);
    sheet
        .row_style_cells
        .entry(101)
        .or_default()
        .style
        .borders
        .bottom = Some(CellBorder {
        style: "thin".into(),
        color: [23, 61, 109],
    });
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);

    // The same interior edge stays invisible when its row is visible.
    sm(&mut doc).hidden_rows.remove(&101);
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);

    let sheet = sm(&mut doc);
    sheet.ensure_cell(102, 1).style.borders.bottom = Some(CellBorder {
        style: "thin".into(),
        color: [23, 61, 109],
    });
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages.len() > 1);
    assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
        matches!(draw, Draw::Path { stroke: Some(stroke), .. }
            if stroke.color == [23, 61, 109, 255])
    }));
}

#[test]
fn automatic_print_area_keeps_content_from_hidden_merge_origin() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.range.clear();
    sheet.print.grid = false;
    sheet.hidden_rows.insert(100);
    sheet.merges.push("A100:A101".into());
    sheet.ensure_cell(100, 1).input = "Z".into();
    doc.recalculate();

    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages.len() > 1);
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "Z"))
    );
    sm(&mut doc).hidden_rows.insert(101);
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
}

#[test]
fn merged_print_preserves_fractional_column_width_at_sheet_edge() {
    for rtl in [false, true] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let sheet = sm(&mut doc);
        sheet.right_to_left = rtl;
        sheet.print.range = "XFB1:XFD1".into();
        sheet.print.column_breaks.push(16_383);
        sheet.hidden_columns.insert(16_383);
        sheet
            .widths
            .extend([(16_382, 15.015625), (16_384, 19.03125)]);
        sheet.merges.push("XFB1:XFD1".into());
        sheet.ensure_cell(1, 16_382).style.borders.top = Some(CellBorder {
            style: "dashed".into(),
            color: [31, 62, 93],
        });
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let phases: Vec<_> = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Path {
                    stroke: Some(stroke),
                    ..
                } if stroke.color == [31, 62, 93, 255] => stroke.style.dash_offset,
                _ => None,
            })
            .collect();
        assert_eq!(phases, if rtl { [1.53125, 0.] } else { [0., 1.015625] });
    }
}

#[test]
fn merged_print_preserves_fractional_border_and_fill_geometry_near_last_row() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.print.range = "A1048574:A1048576".into();
    sheet.print.row_breaks.push(1_048_575);
    sheet.hidden_rows.insert(1_048_575);
    sheet.heights.insert(1_048_574, 15.25);
    sheet.heights.insert(1_048_576, 15.);
    sheet.merges.push("A1048574:A1048576".into());
    let style = &mut sheet.ensure_cell(1_048_574, 1).style;
    style.borders.left = Some(CellBorder {
        style: "dashed".into(),
        color: [31, 62, 93],
    });
    style.gradient_fill = Some(CellGradient {
        angle: 90.,
        path: None,
        stops: vec![(0, [0; 3]), (100_000, [255; 3])],
    });
    let top = sheet.print.page_margins().top;
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let offsets: Vec<_> = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Path {
                stroke: Some(stroke),
                ..
            } if stroke.color == [31, 62, 93, 255] => stroke.style.dash_offset,
            _ => None,
        })
        .collect();
    assert_eq!(offsets, [0., 1.25]);
    for (page, expected_start) in pages.iter().zip([top, top - 15.25]) {
        let (start, end) = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::GradientFill {
                    geometry: layout::GradientGeometry::Linear([start, end]),
                    ..
                } => Some((start[1], end[1])),
                _ => None,
            })
            .unwrap();
        assert!((start - expected_start).abs() < 0.01);
        assert!((end - start - 30.25).abs() < 0.01);
    }
}

#[test]
fn automatic_print_area_keeps_conditional_border_on_hidden_merge_boundary() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.ensure_cell(1, 1).input = "Data".into();
    sheet.hidden_rows.insert(100);
    sheet.merges.push("A100:B101".into());
    let mut cell = Cell::default();
    cell.style.borders.top = Some(CellBorder {
        style: "thin".into(),
        color: [31, 62, 93],
    });
    Arc::make_mut(&mut sheet.conditional_cells).insert("B100".into(), cell);
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages.len() > 1);
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw, Draw::Path { stroke: Some(stroke), .. } if stroke.color == [31, 62, 93, 255]
            ))
    );
    sm(&mut doc).hidden_columns.insert(2);
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
}

#[test]
fn new_sheets_show_gridlines_on_screen_but_only_print_them_on_request() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("grid-default.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        sm(&mut doc).ensure_cell(1, 1).input = "Grid".into();
        for print_grid in [false, true, false] {
            assert!(sm(&mut doc).show_gridlines);
            assert_eq!(sm(&mut doc).print.grid, print_grid);
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            assert!(sm(&mut doc).show_gridlines);
            assert_eq!(sm(&mut doc).print.grid, print_grid);
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(
                pages[0]
                    .draws
                    .iter()
                    .any(|d| matches!(d, Draw::Line { .. })),
                print_grid
            );
            sm(&mut doc).print.grid = !print_grid;
        }
    }
}

#[test]
fn hidden_zero_with_legacy_data_bar_does_not_extend_print_area() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.range.clear();
    sheet.print.grid = false;
    sheet.show_zeros = false;
    sheet.ensure_cell(100, 1).input = "0".into();
    doc.recalculate();
    let color = [23, 91, 156];
    let sheet = sm(&mut doc);
    Arc::make_mut(&mut sheet.conditional_bars).insert(
        "A100".into(),
        ConditionalBar {
            length: 0.5,
            color,
            show_value: false,
            layout: None,
        },
    );
    let mut engine = TextEngine::default();
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    sm(&mut doc).show_zeros = true;
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages.len() > 1);
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw, Draw::GradientRect { start, .. } if *start == color
            ))
    );
}

#[test]
fn hidden_formula_text_with_a_data_bar_leaves_print_gridlines_visible() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.print.range = "A1:C1".into();
    sheet.print.grid = true;
    sheet.show_formulas = true;
    sheet.widths.extend([(1, 25.), (2, 25.), (3, 25.)]);
    sheet.ensure_cell(1, 1).input = "=123456789+123456789".into();
    let grid_color = [12, 45, 78];
    sheet.gridline_color = Some(grid_color);
    doc.recalculate();
    let sheet = sm(&mut doc);
    let edge = sheet.print.page_margins().left + sheet.column_width(1);
    Arc::make_mut(&mut sheet.conditional_bars).insert(
        "A1".into(),
        ConditionalBar {
            length: 0.5,
            color: [100, 150, 190],
            show_value: false,
            layout: None,
        },
    );
    let mut engine = TextEngine::default();
    let shared_gridline = |pages: &[Page]| {
        pages[0].draws.iter().any(|draw| {
            matches!(draw, Draw::Line { x, x2, color, .. }
                if *color == grid_color && (*x - edge).abs() < 0.01 && (*x2 - edge).abs() < 0.01)
        })
    };
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(shared_gridline(&pages));
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::GradientRect { .. }))
    );
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );

    Arc::make_mut(&mut sm(&mut doc).conditional_bars)
        .get_mut("A1")
        .unwrap()
        .show_value = true;
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(!shared_gridline(&pages));
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );
}

#[test]
fn automatic_print_area_counts_only_drawable_data_bars() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.range.clear();
    sheet.print.grid = false;
    sheet.ensure_cell(100, 1).input = "1".into();
    doc.recalculate();
    let mut engine = TextEngine::default();
    let color = [23, 91, 156];
    for (length, axis, height, merged, paints) in [
        (0., None, 15., false, false),
        (0., Some((0.5, color)), 15., false, true),
        (0.5, None, 15., false, true),
        (0.5, None, 4., false, false),
        (0.5, None, 4., true, true),
    ] {
        let sheet = sm(&mut doc);
        sheet.heights.insert(100, height);
        if merged {
            sheet.merges.push("A100:A101".into());
        }
        Arc::make_mut(&mut sheet.conditional_bars).insert(
            "A100".into(),
            ConditionalBar {
                length,
                color,
                show_value: false,
                layout: Some(ConditionalBarLayout {
                    start: 0.,
                    axis,
                    border: None,
                    gradient: false,
                    toward_left: false,
                }),
            },
        );
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len() > 1, paints);
        assert_eq!(
            pages.iter().flat_map(|page| &page.draws).any(|draw| matches!(
                draw, Draw::Rect { color: rgb, .. } | Draw::Line { color: rgb, .. } if *rgb == color
            )),
            paints,
        );
    }
}

#[test]
fn automatic_print_area_counts_only_drawable_conditional_icons() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.range.clear();
    sheet.print.grid = false;
    sheet.ensure_cell(100, 2).input = "1".into();
    doc.recalculate();
    let icon = ConditionalIcon {
        level: 0,
        levels: 3,
        family: IconFamily::None,
        show_value: false,
    };
    Arc::make_mut(&mut sm(&mut doc).conditional_icons).insert("B100".into(), icon);
    let mut engine = TextEngine::default();
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    Arc::make_mut(&mut sm(&mut doc).conditional_icons)
        .get_mut("B100")
        .unwrap()
        .family = IconFamily::Flags;
    assert!(layout::pages(&doc, &mut engine).unwrap().len() > 1);
    sm(&mut doc).widths.insert(2, 1.);
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    sm(&mut doc).merges.push("B100:C100".into());
    let merged_pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(merged_pages.len() > 1);
    assert!(
        merged_pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| {
                matches!(
                    draw,
                    Draw::Path {
                        fill: Some([195, 52, 45, 255]),
                        ..
                    }
                )
            })
    );
}

#[test]
fn hidden_number_format_does_not_extend_the_automatic_print_area() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.range.clear();
    sheet.print.grid = false;
    let cell = sheet.ensure_cell(100, 1);
    cell.input = "=1+1".into();
    cell.style.number_format = ";;;".into();
    doc.recalculate();
    let cell = sm(&mut doc).cell(100, 1).unwrap();
    assert_eq!(cell.number(), Some(2.));
    assert!(cell.display.is_empty());
    let mut engine = TextEngine::default();
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    sm(&mut doc).show_formulas = true;
    assert!(layout::pages(&doc, &mut engine).unwrap().len() > 1);
}

#[test]
fn blank_print_errors_do_not_extend_the_automatic_print_area() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.range.clear();
    sheet.print.grid = false;
    sheet.ensure_cell(100, 1).input = "=1/0".into();
    doc.recalculate();
    assert_eq!(sm(&mut doc).cell(100, 1).unwrap().value_type, 16);
    let mut engine = TextEngine::default();
    assert!(layout::pages(&doc, &mut engine).unwrap().len() > 1);
    sm(&mut doc).print.errors = PrintErrors::Blank;
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    sm(&mut doc).show_formulas = true;
    assert!(layout::pages(&doc, &mut engine).unwrap().len() > 1);
    sm(&mut doc).show_formulas = false;
    sm(&mut doc).ensure_cell(100, 1).style.fill = Some([255, 0, 0]);
    assert!(layout::pages(&doc, &mut engine).unwrap().len() > 1);
}

#[test]
fn draft_printing_suppresses_gridlines_without_clearing_the_saved_option() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("draft-grid.{extension}"));
        for grid in [false, true] {
            let mut doc = Document::new(Kind::Spreadsheet);
            let sheet = sm(&mut doc);
            sheet.ensure_cell(1, 1).input = "Grid".into();
            sheet.print.draft = true;
            sheet.print.grid = grid;
            formats::save(&mut doc, &path).unwrap();
            let mut reopened = formats::open(&path).unwrap();
            assert!(sm(&mut reopened).print.draft);
            assert_eq!(sm(&mut reopened).print.grid, grid);
            let pages = layout::pages(&reopened, &mut engine).unwrap();
            assert_eq!(pages.len(), 1);
            let has_grid = |page: &Page| {
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Line { width, .. } if *width == 0.35))
            };
            assert!(!has_grid(&pages[0]), "{extension} draft gridlines");
            sm(&mut reopened).print.draft = false;
            let pages = layout::pages(&reopened, &mut engine).unwrap();
            assert_eq!(has_grid(&pages[0]), grid, "{extension} normal gridlines");
        }
    }
}

#[test]
fn print_mode_removes_cell_fill_and_forces_text_and_borders_black_without_mutating_styles() {
    let mut d = book();
    let before = sm(&mut d).cells.clone();
    let mut e = TextEngine::default();
    let color = layout::pages(&d, &mut e).unwrap();
    assert!(!print_color::is_grayscale(&color[0]));
    assert!(color[0].draws.iter().any(|d| matches!(
        d,
        Draw::Rect {
            color: [255, 0, 0],
            ..
        }
    )));
    sm(&mut d).print.black_and_white = true;
    let mono = layout::pages(&d, &mut e).unwrap();
    assert!(print_color::is_grayscale(&mono[0]));
    assert!(!mono[0].draws.iter().any(|d| matches!(
        d,
        Draw::Rect {
            color: [255, 0, 0],
            ..
        }
    )));
    assert!(
        mono[0]
            .draws
            .iter()
            .filter_map(|d| if let Draw::Glyph(g) = d {
                Some(g.color)
            } else {
                None
            })
            .all(|c| c == [0; 3])
    );
    let (_, _, rgb) = e.raster(&mono[0], 1.);
    assert_eq!(colored(&rgb), 0);
    assert_eq!(
        serde_json::to_value(&sm(&mut d).cells).unwrap(),
        serde_json::to_value(before).unwrap()
    );
    let native = wxele::cells::sheet_draws(
        sm(&mut d),
        &[(1, 0., 20.)],
        &[(1, 0., 100.)],
        &mut e,
        1.,
        false,
    );
    assert!(native.iter().any(|d| matches!(
        d,
        Draw::Rect {
            color: [255, 0, 0],
            ..
        }
    )));
}
#[test]
fn draft_pages_omit_cell_shading_in_raster_and_pdf() {
    let mut doc = book();
    let mut draft = sm(&mut doc).clone();
    draft.name = "Draft".into();
    draft.print.draft = true;
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets.push(draft);
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(!print_color::is_grayscale(&pages[0]));
    assert!(!print_color::is_grayscale(&pages[1]));
    assert!(
        pages[1]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::DraftPrintQuality))
    );
    for (page, expected) in pages.iter().zip([[255, 0, 0, 255], [255; 4]]) {
        let (width, _, pixels) = engine.raster(page, 1.);
        let offset = ((37 * width + 55) * 4) as usize;
        assert_eq!(pixels[offset..offset + 4], expected);
    }
    let path = Temp::new();
    wxele::pdf::export(&pages, &mut engine, &path.0.join("draft.pdf")).unwrap();
    let bytes = std::fs::read(path.0.join("draft.pdf")).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert_eq!(text.lines().filter(|&line| line == "1 0 0 rg").count(), 1);
}

#[test]
fn draft_printing_excludes_distant_shapes_from_automatic_pagination() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.range.clear();
    sheet.print.grid = false;
    let mut shape = Shape::new(
        "Outside first page",
        "rect",
        DrawingAnchor::Absolute {
            x: 50.,
            y: 900.,
            width: 100.,
            height: 80.,
        },
        0,
    );
    shape.fill = Some([120, 60, 30, 255]);
    sheet.shapes.push(shape);

    let mut engine = TextEngine::default();
    let preview = |doc: &Document, engine: &mut TextEngine| {
        layout::print_pages_for(doc, engine, PrintScope::Workbook).unwrap()
    };
    let normal = preview(&doc, &mut engine);
    assert!(normal.len() > 1);
    assert!(
        normal
            .iter()
            .any(|page| page.draws.iter().any(|draw| matches!(
                draw,
                Draw::Path {
                    fill: Some([120, 60, 30, 255]),
                    ..
                }
            )))
    );
    sm(&mut doc).print.draft = true;
    let draft = preview(&doc, &mut engine);
    assert_eq!(draft.len(), 1);
    assert!(
        draft[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::DraftPrintQuality))
    );
    assert!(
        draft[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );
}

#[test]
fn filled_cells_hide_shared_gridlines_but_keep_explicit_borders() {
    let mut doc = book();
    let sheet = sm(&mut doc);
    sheet.print.header.clear();
    let style = &mut sheet.cells.get_mut("A1").unwrap().style;
    style.fill = Some([255; 3]);
    style.wrap = true;
    let width = sheet.column_width(1);
    let height = sheet.row_height(1);
    let margins = sheet.print.page_margins();
    let mut engine = TextEngine::default();
    let has_vertical_grid = |draws: &[Draw], left: f32, top: f32| {
        draws.iter().any(|draw| {
            matches!(draw, Draw::Line { x, y, x2, y2, width, .. }
                if (*x - left).abs() < 0.001 && (*x2 - left).abs() < 0.001
                    && (*y - top).abs() < 0.001 && (*y2 - top - height).abs() < 0.001
                    && *width == 0.35)
        })
    };
    let draws = wxele::cells::sheet_draws(
        sheet,
        &[(1, 0., height)],
        &[(1, 0., width), (2, width, width), (3, width * 2., width)],
        &mut engine,
        1.,
        true,
    );
    assert!(!has_vertical_grid(&draws, width, 0.));
    assert!(has_vertical_grid(&draws, width * 2., 0.));

    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(!has_vertical_grid(
        &pages[0].draws,
        margins.left + width,
        margins.top
    ));
    assert!(has_vertical_grid(
        &pages[0].draws,
        margins.left + width * 2.,
        margins.top
    ));
    assert!(pages[0].draws.iter().any(|draw| {
        matches!(draw, Draw::Path { stroke: Some(stroke), .. } if stroke.color == [0, 0, 255, 255])
    }));

    sm(&mut doc).print.black_and_white = true;
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(has_vertical_grid(
        &pages[0].draws,
        margins.left + width,
        margins.top
    ));
}

#[test]
fn inside_vertical_border_prints_on_both_sides_of_a_column_break() {
    for (rtl, extension) in [false, true]
        .into_iter()
        .flat_map(|rtl| ["xls", "xlsx"].map(|extension| (rtl, extension)))
    {
        let mut doc = Document::new(Kind::Spreadsheet);
        let sheet = sm(&mut doc);
        sheet.right_to_left = rtl;
        sheet.print.range = "A1:B2".into();
        sheet.print.column_breaks.push(1);
        sheet.merges.push("A2:B2".into());
        let color = [31, 62, 93];
        wxele::cells::apply_borders(
            sheet,
            (1, 1, 2, 2),
            wxele::cells::BorderPreset::InsideVertical,
            CellBorder {
                style: "dashed".into(),
                color,
            },
        )
        .unwrap();
        assert!(sheet.cell(1, 1).unwrap().style.borders.left.is_none());
        assert!(sheet.cell(1, 2).unwrap().style.borders.right.is_none());
        assert!(sheet.cell(2, 1).is_none());
        assert!(sheet.cell(2, 2).is_none());
        let temp = Temp::new();
        let path = temp.0.join(format!("inside-vertical.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for page in pages {
            assert_eq!(
                page.draws
                    .iter()
                    .filter(|draw| matches!(
                        draw, Draw::Path { stroke: Some(stroke), .. }
                            if stroke.color == [31, 62, 93, 255] && !stroke.dash.is_empty()
                    ))
                    .count(),
                1
            );
        }
    }
}

#[test]
fn inside_horizontal_border_prints_on_both_sides_of_a_page_break() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.print.range = "A1:B2".into();
    sheet.print.row_breaks.push(1);
    sheet.merges.push("B1:B2".into());
    let color = [31, 62, 93];
    wxele::cells::apply_borders(
        sheet,
        (1, 1, 2, 2),
        wxele::cells::BorderPreset::InsideHorizontal,
        CellBorder {
            style: "dashed".into(),
            color,
        },
    )
    .unwrap();
    assert!(sheet.cell(1, 1).unwrap().style.borders.top.is_none());
    assert!(sheet.cell(2, 1).unwrap().style.borders.bottom.is_none());
    assert!(sheet.cell(1, 2).is_none());
    assert!(sheet.cell(2, 2).is_none());
    let temp = Temp::new();
    let path = temp.0.join("inside.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for page in pages {
        assert_eq!(
            page.draws
                .iter()
                .filter(|draw| matches!(
                    draw, Draw::Path { stroke: Some(stroke), .. }
                        if stroke.color == [31, 62, 93, 255] && !stroke.dash.is_empty()
                ))
                .count(),
            1
        );
    }
}

#[test]
fn disabled_cell_borders_do_not_paint_or_hide_print_gridlines() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.print.range = "A1".into();
    sheet.print.grid = true;
    let disabled = CellBorder {
        style: "none".into(),
        color: [31, 62, 93],
    };
    let borders = &mut sheet.ensure_cell(1, 1).style.borders;
    borders.bottom = Some(disabled.clone());
    borders.diagonal = Some(disabled);
    borders.diagonal_down = true;
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    assert!(!draws.iter().any(|draw| matches!(
        draw, Draw::Path { stroke: Some(stroke), .. }
            if stroke.color == [31, 62, 93, 255]
    )));
    assert_eq!(
        draws
            .iter()
            .filter(|draw| matches!(
                draw, Draw::Line { width, .. } if *width == 0.35
            ))
            .count(),
        4
    );
}

#[test]
fn print_grid_does_not_fill_gaps_in_explicit_cell_borders() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let sheet = sm(&mut doc);
    sheet.print.range = "A1:B2".into();
    sheet.print.grid = true;
    let x = sheet.print.page_margins().left;
    let y = sheet.print.page_margins().top + sheet.row_height(1);
    let boundary = x + sheet.column_width(1);
    sheet.cells.insert(
        "A1".into(),
        Cell {
            input: "日本語".into(),
            style: Style {
                borders: CellBorders {
                    bottom: Some(CellBorder {
                        style: "dashed".into(),
                        color: [30, 60, 90],
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
    );
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    let near = |actual: f32, expected: f32| (actual - expected).abs() < 0.01;
    assert!(draws.iter().any(|draw| matches!(
        draw, Draw::Path { stroke: Some(stroke), .. }
            if stroke.color == [30, 60, 90, 255] && !stroke.dash.is_empty()
    )));
    let grid_starts: Vec<_> = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line {
                x,
                y: top,
                y2,
                width,
                ..
            } if near(*top, y) && near(*y2, y) && near(*width, 0.35) => Some(*x),
            _ => None,
        })
        .collect();
    assert_eq!(grid_starts.len(), 1);
    assert!(near(grid_starts[0], boundary));
}

#[test]
fn custom_gridline_color_survives_xlsx_and_xls_and_prints_in_color() {
    let temp = Temp::new();
    let color = [36, 95, 171];
    let mut doc = book();
    doc.indexed_colors = vec![[0; 3]; 64];
    doc.indexed_colors[12] = color;
    sm(&mut doc).gridline_color = Some(color);
    let mut engine = TextEngine::default();
    for extension in ["xls", "xlsx", "xlsx"] {
        let path = temp.0.join(format!("gridlines.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert_eq!(sm(&mut doc).gridline_color, Some(color));
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert!(pages[0].draws.iter().any(|draw| {
            matches!(draw, Draw::Line { color: actual, width, .. }
                if *actual == color && *width == 0.35)
        }));
    }
    sm(&mut doc).print.black_and_white = true;
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| {
        matches!(draw, Draw::Line { color: [0, 0, 0], width, .. } if *width == 0.35)
    }));
}

#[test]
fn grayscale_assets_preserve_alpha_share_storage_and_keep_pointer_keys_alive() {
    assert_eq!(print_color::gray([255, 0, 0]), [77; 3]);
    assert_eq!(print_color::gray([0, 255, 0]), [149; 3]);
    assert_eq!(print_color::gray([0, 0, 255]), [29; 3]);
    let image = Arc::new(RasterImage {
        width: 2,
        height: 1,
        pixels: vec![255, 0, 0, 128, 0, 255, 0, 0],
    });
    let weak = Arc::downgrade(&image);
    let source = image.pixels.clone();
    let mut cache = GrayImages::new();
    let make = || Draw::Image {
        x: 0.,
        y: 0.,
        w: 20.,
        h: 10.,
        rotation: 33.,
        image: image.clone(),
    };
    let a = print_color::grayscale_draw(make(), &mut cache);
    let b = print_color::grayscale_draw(make(), &mut cache);
    let (
        Draw::Image {
            image: a, rotation, ..
        },
        Draw::Image { image: b, .. },
    ) = (a, b)
    else {
        panic!()
    };
    assert_eq!(rotation, 33.);
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(a.pixels, [77, 77, 77, 128, 149, 149, 149, 0]);
    assert_eq!(image.pixels, source);
    drop(image);
    assert!(weak.upgrade().is_some());
    drop(cache);
    assert!(weak.upgrade().is_none());
}
#[test]
fn raster_grays_rotated_unicode_emoji_images_gradients_and_paths_after_clipping() {
    let mut e = TextEngine::default();
    let mut page = Page {
        width: 100.,
        height: 100.,
        label: "gray".into(),
        draws: vec![
            Draw::ClipPolygon([[20., 0.], [100., 20.], [80., 100.], [0., 80.]]),
            Draw::GradientRect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 100.,
                start: [255, 0, 0],
                end: [0, 0, 255],
            },
            Draw::Image {
                x: 20.,
                y: 40.,
                w: 40.,
                h: 15.,
                rotation: 35.,
                image: Arc::new(RasterImage {
                    width: 1,
                    height: 1,
                    pixels: vec![0, 255, 0, 128],
                }),
            },
        ],
    };
    let mut glyphs = e
        .shape(
            "日本語 😀",
            &Style {
                color: [200, 0, 100],
                size: 12.,
                ..Default::default()
            },
            20.,
            20.,
            70.,
            40.,
        )
        .0;
    for d in &mut glyphs {
        if let Draw::Glyph(g) = d {
            g.rotation = 15.;
        }
    }
    page.draws.extend(glyphs);
    page.draws.push(Draw::EndClip);
    let (_, _, color) = e.raster_transparent(&page, 2.);
    assert!(colored(&color) > 100);
    page.draws.push(Draw::Grayscale);
    let (_, _, gray) = e.raster_transparent(&page, 2.);
    assert_eq!(colored(&gray), 0);
    assert!(
        color
            .chunks_exact(4)
            .zip(gray.chunks_exact(4))
            .all(|(a, b)| a[3] == b[3])
    );
    assert_eq!(gray[3], 0);
}
#[test]
fn color_policy_stays_per_page_and_pdf_shares_images_with_compatible_masks() {
    let t = Temp::new();
    let mut d = book();
    let mut png = vec![];
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &[255, 0, 0, 128, 0, 0, 255, 255],
        2,
        1,
        image::ExtendedColorType::Rgba8,
    )
    .unwrap();
    let s = sm(&mut d);
    s.pictures.push(Picture {
        name: "RGBA".into(),
        data: png.into(),
        grayscale: None,
        bilevel_thresholds: Vec::new(),
        alpha_multipliers: Vec::new(),
        alpha_effects: Vec::new(),
        color_pipeline: None,
        anchor: DrawingAnchor::Absolute {
            x: 60.,
            y: 80.,
            width: 100.,
            height: 40.,
        },
        rotation: 25.,
        crop: [0.; 4],
        flip_horizontal: false,
        flip_vertical: false,
        source_id: None,
        source_part: None,
        hidden: false,
        skip_print: false,
        z_order: 1,
    });
    let mut mono = s.clone();
    mono.name = "Mono".into();
    mono.print.black_and_white = true;
    let mut last = s.clone();
    last.name = "Color again".into();
    if let Content::Sheets(ss) = &mut d.content {
        ss.extend([mono, last]);
    }
    let before = serde_json::to_value(&d.content).unwrap();
    let mut e = TextEngine::default();
    let pages = layout::pages(&d, &mut e).unwrap();
    assert_eq!(pages.len(), 3);
    for (p, monochrome) in pages.iter().zip([false, true, false]) {
        let (_, _, pixels) = e.raster(p, 1.);
        assert_eq!(colored(&pixels) == 0, monochrome);
    }
    let pdf = t.0.join("mixed.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut e, &pdf).unwrap(), 0);
    let bytes = std::fs::read(pdf).unwrap();
    assert!(bytes.windows(6).any(|w| w == b"/Type0"));
    assert!(!bytes.windows(9).any(|w| w == b"PageImage"));
    assert_eq!(
        bytes
            .windows(15)
            .filter(|w| *w == b"/Subtype /Image")
            .count(),
        4 // RGB and grayscale image resources, each with its own matte-specific mask.
    );
    assert!(
        bytes
            .windows(b"stream\n\x27\x1d\nendstream".len())
            .any(|window| { window == b"stream\n\x27\x1d\nendstream" })
    );
    assert_eq!(
        bytes
            .windows(b"/ColorSpace /DeviceGray".len())
            .filter(|window| { *window == b"/ColorSpace /DeviceGray" })
            .count(),
        3
    );
    assert_eq!(
        bytes
            .windows(6)
            .filter(|window| *window == b"/SMask")
            .count(),
        2
    );
    assert_eq!(serde_json::to_value(&d.content).unwrap(), before);
}
#[test]
fn monochrome_pdf_uses_gray_operators_for_text_and_vector_paint() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let mut color = Page {
        label: "Color".into(),
        width: 100.,
        height: 100.,
        draws: vec![
            Draw::Rect {
                x: 5.,
                y: 5.,
                w: 20.,
                h: 20.,
                color: [255, 0, 0],
            },
            Draw::Line {
                x: 5.,
                y: 30.,
                x2: 25.,
                y2: 30.,
                width: 1.,
                color: [0, 0, 255],
            },
            Draw::Path {
                commands: vec![PathCommand::Move([5., 40.]), PathCommand::Line([25., 55.])],
                fill: Some([255, 0, 0, 80]),
                stroke: Some(ShapeStroke {
                    color: [0, 0, 255, 120],
                    width: 1.,
                    dash: vec![],
                    style: Default::default(),
                }),
            },
        ],
    };
    color
        .draws
        .extend(engine.shape("Test", &Style::default(), 5., 60., 90., 30.).0);
    let mut mono = color.clone();
    mono.draws.push(Draw::Grayscale);
    let path = temp.0.join("paint.pdf");
    wxele::pdf::export(&[color, mono], &mut engine, &path).unwrap();
    let pdf = std::fs::read(path).unwrap();
    let contents = String::from_utf8_lossy(&pdf);
    let count = |suffix: &str| {
        contents
            .lines()
            .filter(|line| line.ends_with(suffix))
            .count()
    };
    assert_eq!(count(" rg"), 6);
    assert_eq!(count(" RG"), 2);
    assert_eq!(count(" g"), 6);
    assert_eq!(count(" G"), 2);
}

#[test]
fn monochrome_pdf_keeps_linear_and_radial_gradients_as_vector_shadings() {
    use wxele::layout::GradientGeometry;
    let temp = Temp::new();
    let color = Page {
        label: "Color".into(),
        width: 100.,
        height: 100.,
        draws: vec![
            Draw::GradientRect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 20.,
                start: [40; 3],
                end: [200; 3],
            },
            Draw::GradientFill {
                bounds: [0., 20., 100., 40.],
                geometry: GradientGeometry::Linear([[0., 20.], [100., 20.]]),
                stops: vec![(0, [255, 0, 0, 80]), (100_000, [0, 0, 255, 255])],
                clip_path: None,
            },
            Draw::GradientFill {
                bounds: [0., 60., 100., 40.],
                geometry: GradientGeometry::Radial {
                    center: [50., 80.],
                    edges: [[100., 80.], [50., 100.]],
                },
                stops: vec![(0, [0, 255, 0, 255]), (100_000, [0, 0, 255, 0])],
                clip_path: None,
            },
        ],
    };
    let mut mono = color.clone();
    mono.draws.push(Draw::Grayscale);
    let path = temp.0.join("gradients.pdf");
    let mut engine = TextEngine::default();
    wxele::pdf::export(&[color, mono], &mut engine, &path).unwrap();
    let pdf = std::fs::read(path).unwrap();
    let count = |needle: &[u8]| {
        pdf.windows(needle.len())
            .filter(|part| *part == needle)
            .count()
    };
    assert_eq!(count(b"/ColorSpace /DeviceRGB"), 3);
    assert_eq!(count(b"/ColorSpace /DeviceGray"), 7);
    assert_eq!(count(b"/ShadingType 3"), 4);
    assert_eq!(count(b"/SMask"), 4);
    assert_eq!(count(b"/Subtype /Image"), 0);
}

#[test]
fn black_white_pdf_images_pack_each_row_and_keep_the_alpha_mask() {
    let temp = Temp::new();
    let pixels = (0..18)
        .flat_map(|index| {
            let shade = if index % 2 == 0 { 220 } else { 40 };
            [shade, shade, shade, if index == 0 { 128 } else { 255 }]
        })
        .collect();
    let page = Page {
        label: "Black and white image".into(),
        width: 160.,
        height: 100.,
        draws: vec![
            Draw::BlackWhite,
            Draw::Image {
                x: 0.,
                y: 0.,
                w: 90.,
                h: 20.,
                rotation: 0.,
                image: std::sync::Arc::new(RasterImage {
                    width: 9,
                    height: 2,
                    pixels,
                }),
            },
        ],
    };
    let mut color = page.clone();
    color.draws.retain(|draw| !matches!(draw, Draw::BlackWhite));
    let path = temp.0.join("binary-image.pdf");
    wxele::pdf::export(&[page, color], &mut TextEngine::default(), &path).unwrap();
    let pdf = std::fs::read(path).unwrap();
    let dictionaries = String::from_utf8_lossy(&pdf);
    assert!(dictionaries.contains("/BitsPerComponent 1\n"));
    assert!(dictionaries.contains("/BitsPerComponent 8\n"));
    assert_eq!(dictionaries.matches("/Interpolate false").count(), 2);
    assert_eq!(dictionaries.matches("/Interpolate true").count(), 2);
    assert_eq!(dictionaries.matches("/SMask ").count(), 2);
    let packed = b"stream\n\xaa\x80\x55\x00\nendstream";
    assert!(pdf.windows(packed.len()).any(|bytes| bytes == packed));
}

#[test]
fn black_white_pdf_gradient_shadings_split_at_the_original_luminance_threshold() {
    use wxele::layout::GradientGeometry;
    let temp = Temp::new();
    let page = Page {
        label: "Black and white gradients".into(),
        width: 160.,
        height: 100.,
        draws: vec![
            Draw::BlackWhite,
            Draw::GradientRect {
                x: 0.,
                y: 0.,
                w: 160.,
                h: 40.,
                start: [64; 3],
                end: [224; 3],
            },
            Draw::GradientFill {
                bounds: [0., 40., 160., 60.],
                geometry: GradientGeometry::Radial {
                    center: [80., 70.],
                    edges: [[160., 70.], [80., 100.]],
                },
                stops: vec![(0, [224, 224, 224, 255]), (100_000, [64, 64, 64, 80])],
                clip_path: None,
            },
        ],
    };
    let path = temp.0.join("binary-gradients.pdf");
    wxele::pdf::export(&[page], &mut TextEngine::default(), &path).unwrap();
    let pdf = std::fs::read(path).unwrap();
    let contents = String::from_utf8_lossy(&pdf);
    assert!(contents.contains("/Bounds [0.39688]"));
    assert!(contents.contains("/Bounds [0.60313]"));
    assert!(contents.contains("/ShadingType 2"));
    assert!(contents.contains("/ShadingType 3"));
    assert!(contents.contains("/SMask"));
    assert!(!contents.contains("/Subtype /Image"));
    assert_eq!(contents.matches("/C0 [0]").count(), 2);
    assert_eq!(contents.matches("/C1 [0]").count(), 2);
    assert_eq!(contents.matches("/C0 [1]").count(), 3);
    assert_eq!(contents.matches("/C1 [1]").count(), 2);
}

#[test]
fn grayscale_vector_conversion_keeps_geometry_opacity_and_gradient_endpoints() {
    let mut cache = GrayImages::new();
    let path = Draw::Path {
        commands: vec![PathCommand::Move([1., 2.]), PathCommand::Line([4., 6.])],
        fill: Some([255, 0, 0, 80]),
        stroke: Some(ShapeStroke {
            color: [0, 0, 255, 128],
            width: 2.,
            dash: vec![3., 2.],
            style: Default::default(),
        }),
    };
    let Draw::Path {
        commands,
        fill,
        stroke,
    } = print_color::grayscale_draw(path, &mut cache)
    else {
        panic!()
    };
    assert_eq!(commands.len(), 2);
    assert_eq!(fill, Some([77, 77, 77, 80]));
    let s = stroke.unwrap();
    assert_eq!(s.color, [29, 29, 29, 128]);
    assert_eq!(s.dash, [3., 2.]);
    assert_eq!(s.width, 2.);
    let Draw::GradientRect { start, end, .. } = print_color::grayscale_draw(
        Draw::GradientRect {
            x: 0.,
            y: 0.,
            w: 2.,
            h: 2.,
            start: [255, 0, 0],
            end: [0, 0, 255],
        },
        &mut cache,
    ) else {
        panic!()
    };
    assert_eq!(start, [77; 3]);
    assert_eq!(end, [29; 3]);
}
#[test]
fn xlsx_and_xls_roundtrip_print_flag_without_changing_cell_colors() {
    let t = Temp::new();
    for ext in ["xlsx", "xls"] {
        let mut d = book();
        sm(&mut d).print.black_and_white = true;
        let path = t.0.join(format!("color.{ext}"));
        for _ in 0..2 {
            formats::save(&mut d, &path).unwrap();
            d = formats::open(&path).unwrap();
            assert!(sm(&mut d).print.black_and_white);
            assert_eq!(sm(&mut d).cells["A1"].style.fill, Some([255, 0, 0]));
        }
        sm(&mut d).print.black_and_white = false;
        formats::save(&mut d, &path).unwrap();
        assert!(!sm(&mut formats::open(&path).unwrap()).print.black_and_white);
    }
    let mut value = serde_json::to_value(PrintSettings::default()).unwrap();
    value.as_object_mut().unwrap().remove("black_and_white");
    let p: PrintSettings = serde_json::from_value(value).unwrap();
    assert!(!p.black_and_white);
}
#[test]
fn selected_sheet_and_selection_keep_monochrome_and_document_state() {
    let mut d = book();
    let mut mono = sm(&mut d).clone();
    mono.name = "Mono".into();
    mono.print.black_and_white = true;
    if let Content::Sheets(ss) = &mut d.content {
        ss[0].visibility = SheetVisibility::Hidden;
        ss.push(mono);
    }
    let before = serde_json::to_value(&d.content).unwrap();
    let mut e = TextEngine::default();
    for scope in [
        PrintScope::Workbook,
        PrintScope::Sheet(1),
        PrintScope::Selection {
            sheet: 1,
            area: (1, 1, 2, 2),
        },
    ] {
        let pages = layout::pages_for(&d, &mut e, scope).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(print_color::is_grayscale(&pages[0]));
        let (_, _, pixels) = e.raster(&pages[0], 1.);
        assert_eq!(colored(&pixels), 0);
    }
    assert_eq!(serde_json::to_value(&d.content).unwrap(), before);
}
