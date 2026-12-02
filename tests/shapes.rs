use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    layout::{self, Draw, Page, TextEngine},
    model::*,
    shapes,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-shape-{}-{}",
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
fn shape(kind: &str) -> Shape {
    Shape::new(
        "図形",
        kind,
        DrawingAnchor::Absolute {
            x: 100.,
            y: 100.,
            width: 200.,
            height: 120.,
        },
        1,
    )
}
fn book(shape: Shape) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.fit_width = false;
    ss[0].print.grid = false;
    ss[0].shapes.push(shape);
    d
}
fn drawing(pkg: &Package) -> Element {
    pkg.get("xl/drawings/wxele-drawing0.xml").unwrap()
}

#[test]
fn bevel_faces_and_inset_survive_resize_and_xlsx_printing() {
    let temp = Temp::new();
    let path = temp.0.join("bevel.xlsx");
    let mut bevel = shape("bevel");
    bevel.geometry = ShapeGeometry::AdjustedPreset {
        name: "bevel".into(),
        adjustments: [("adj".into(), 25_000)].into(),
    };
    bevel.fill = Some([100, 100, 100, 255]);
    bevel.text.clear();
    let mut doc = book(bevel);
    let mut engine = TextEngine::default();
    for [width, height] in [[200., 120.], [120., 200.]] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].shapes[0].anchor = DrawingAnchor::Absolute {
            x: 100.,
            y: 100.,
            width,
            height,
        };
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let figure = &sheets[0].shapes[0];
        let (_, surface) = layout::shape_surface(&sheets[0], figure, &mut engine).unwrap();
        let paths: Vec<_> = surface
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill,
                    stroke,
                } => Some((commands, fill, stroke)),
                _ => None,
            })
            .collect();
        assert_eq!(paths.len(), 6);
        let (PathCommand::Move(inner), PathCommand::Move(outer)) = (&paths[0].0[0], &paths[5].0[0])
        else {
            panic!("missing bevel contour");
        };
        for axis in 0..2 {
            assert!((inner[axis] - outer[axis] - 30.).abs() < 0.001);
        }
        assert_eq!(paths[5].0.len(), 18);
        assert!(paths[5].2.is_some());
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let margins = sheets[0].print.page_margins();
        let (raster_width, _, rgba) = engine.raster(&pages[0], 1.);
        for ([x, y], expected) in [
            ([width / 2., height / 2.], 100),
            ([width / 2., 15.], 131),
            ([width - 15., height / 2.], 60),
            ([width / 2., height - 15.], 80),
            ([15., height / 2.], 162),
        ] {
            let x = (margins.left + 100. + x) as usize;
            let y = (margins.top + 100. + y) as usize;
            let offset = (y * raster_width as usize + x) * 4;
            assert_eq!(
                &rgba[offset..offset + 4],
                &[expected, expected, expected, 255]
            );
        }
    }
}

#[test]
fn rectangular_callout_prints_filled_tail_on_each_side_after_roundtrip() {
    let temp = Temp::new();
    let path = temp.0.join("rectangular-callout.xlsx");
    let mut engine = TextEngine::default();
    for (dx, dy, tip, probe) in [
        (-80_000, 0, [-0.3, 0.5], [65, 150]),
        (80_000, 0, [1.3, 0.5], [330, 150]),
        (0, -80_000, [0.5, -0.3], [183, 80]),
        (0, 80_000, [0.5, 1.3], [183, 240]),
    ] {
        let mut figure = shape("wedgeRectCallout");
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: "wedgeRectCallout".into(),
            adjustments: [("adj1".into(), dx), ("adj2".into(), dy)].into(),
        };
        figure.stroke = None;
        figure.fill = Some([160, 60, 80, 255]);
        figure.text.clear();
        let mut doc = book(figure);
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let geometry = &sheets[0].shapes[0].geometry;
        let outline = shapes::geometry_for_size(geometry, 200., 120.).unwrap();
        assert!(
            outline
                .iter()
                .any(|command| matches!(command, PathCommand::Line(point)
            if (point[0] - tip[0]).abs() < 0.001 && (point[1] - tip[1]).abs() < 0.001))
        );
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        let margins = sheets[0].print.page_margins();
        let [x, y] = probe;
        let offset = ((margins.top as usize + y) * width as usize + margins.left as usize + x) * 4;
        assert_eq!(&pixels[offset..offset + 4], &[160, 60, 80, 255], "{tip:?}");
    }
}

#[test]
fn zero_width_connector_prints_as_a_hairline_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let path = temp.0.join("hairline.xlsx");
    let mut figure = shape("line");
    figure.anchor = DrawingAnchor::Absolute {
        x: 10.,
        y: 10.,
        width: 50.,
        height: 2.,
    };
    figure.text.clear();
    figure.stroke.as_mut().unwrap().width = 0.;
    let mut doc = book(figure);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Path { stroke: Some(stroke), .. } if stroke.width == 0.
    )));
    let (_, _, pixels) = engine.raster_transparent(&pages[0], 1.);
    assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] > 0));
    let pdf = temp.0.join("hairline.pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    assert!(
        std::fs::read(pdf)
            .unwrap()
            .windows(4)
            .any(|bytes| bytes == b"0 w\n")
    );
    let mut pages = pages;
    let stroke = pages[0]
        .draws
        .iter_mut()
        .find_map(|draw| match draw {
            Draw::Path {
                stroke: Some(stroke),
                ..
            } => Some(stroke),
            _ => None,
        })
        .unwrap();
    stroke.dash = vec![2., 3.];
    stroke.style.dash_offset = Some(f32::NAN);
    let pdf = temp.0.join("hairline-invalid-dash.pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    let bytes = std::fs::read(pdf).unwrap();
    assert!(bytes.windows(7).any(|window| window == b"[] 0 d\n"));
    assert!(!bytes.windows(3).any(|window| window == b"NaN"));
    let stroke = pages[0]
        .draws
        .iter_mut()
        .find_map(|draw| match draw {
            Draw::Path {
                stroke: Some(stroke),
                ..
            } => Some(stroke),
            _ => None,
        })
        .unwrap();
    stroke.style.dash_offset = Some(-1.);
    let pdf = temp.0.join("hairline-negative-dash.pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    let bytes = std::fs::read(pdf).unwrap();
    let command = b"[2 3] 4 d\n";
    assert!(bytes.windows(command.len()).any(|window| window == command));
}

#[test]
fn dashed_connector_skips_unpainted_print_range_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let file = temp.0.join("dashed-connector.xlsx");
    let mut figure = shape("line");
    figure.anchor = DrawingAnchor::Absolute {
        x: 10.,
        y: 10.,
        width: 110.,
        height: 2.,
    };
    figure.text.clear();
    let stroke = figure.stroke.as_mut().unwrap();
    stroke.width = 2.;
    stroke.dash = vec![18., 42.];
    let mut doc = book(figure);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].default_column_width = 20.;
    formats::save(&mut doc, &file).unwrap();
    let mut doc = formats::open(&file).unwrap();
    let mut engine = TextEngine::default();
    for (range, painted) in [("A1", true), ("C1", false), ("D1:E1", true)] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert_eq!(
            sheets[0].shapes[0].stroke.as_ref().unwrap().dash,
            [18., 42.]
        );
        sheets[0].print.range = range.into();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let found = pages[0].draws.iter().any(|draw| {
            matches!(
                draw, Draw::Path { stroke: Some(stroke), .. } if !stroke.dash.is_empty()
            )
        });
        assert_eq!(found, painted, "{range}");
    }
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "A1:E1".into();
    sheet.print.column_breaks = vec![2, 3];
    sheet.print.header = "&C&P".into();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 3);
    for (page, (number, painted)) in pages.iter().zip([("1", true), ("2", false), ("3", true)]) {
        assert!(page.draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == number
        )));
        assert_eq!(
            page.draws.iter().any(|draw| matches!(
                draw, Draw::Path { stroke: Some(stroke), .. } if !stroke.dash.is_empty()
            )),
            painted,
            "page {number}"
        );
    }
    for (index, page) in pages.iter().enumerate() {
        let pdf = temp.0.join(format!("dashed-page-{}.pdf", index + 1));
        wxele::pdf::export(std::slice::from_ref(page), &mut engine, &pdf).unwrap();
        let bytes = std::fs::read(pdf).unwrap();
        let pattern = b"[18 42] 0 d\n";
        assert_eq!(
            bytes.windows(pattern.len()).any(|window| window == pattern),
            index != 1,
            "PDF page {}",
            index + 1,
        );
    }
}

#[test]
fn partial_arc_shapes_print_only_on_the_painted_side_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for preset in ["arc", "chord", "pie", "blockArc"] {
        let mut figure = shape(preset);
        figure.anchor = DrawingAnchor::Absolute {
            x: 0.,
            y: 5.,
            width: 100.,
            height: 65.,
        };
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: preset.into(),
            adjustments: [("adj1".into(), 16_200_000), ("adj2".into(), 0)].into(),
        };
        let fill = [40, 90, 150, 255];
        figure.fill = Some(fill);
        figure.stroke = None;
        figure.text.clear();
        let mut doc = book(figure);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].default_column_width = 30.;
        let file = temp.0.join(format!("{preset}.xlsx"));
        formats::save(&mut doc, &file).unwrap();
        let mut doc = formats::open(&file).unwrap();
        for (range, painted) in [("A1:A4", false), ("C1:C4", true)] {
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].print.range = range.into();
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(pages.len(), 1, "{preset}: {range}");
            let found = pages[0].draws.iter().any(|draw| {
                matches!(
                    draw, Draw::Path { fill: Some(color), .. } if *color == fill
                )
            });
            assert_eq!(found, painted, "{preset}: {range}");
        }
    }
}

#[test]
fn soft_edge_shape_uses_painted_print_extent_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let path = temp.0.join("soft-edge.xlsx");
    let mut figure = shape("rect");
    figure.anchor = DrawingAnchor::Absolute {
        x: 70.,
        y: 20.,
        width: 45.,
        height: 20.,
    };
    figure.geometry = ShapeGeometry::Custom(vec![
        PathCommand::Move([0., 0.]),
        PathCommand::Line([0.5, 0.]),
        PathCommand::Line([0.5, 1.]),
        PathCommand::Line([0., 1.]),
        PathCommand::Close,
    ]);
    figure.fill = Some([200, 0, 0, 255]);
    figure.stroke = None;
    figure.text.clear();
    figure.soft_edge = 8.;
    let mut doc = book(figure);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].default_column_width = 20.;
    sheets[0].print.custom_paper = Some([120., 120.]);
    sheets[0].print.margin = 10.;
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].shapes[0].soft_edge, 8.);
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Image { image, .. } if image.pixels.chunks_exact(4)
            .any(|pixel| pixel[0] > 0 && (1..255).contains(&pixel[3]))
    )));
}

#[test]
fn off_sheet_drawing_does_not_create_blank_print_pages_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let path = temp.0.join("off-sheet.xlsx");
    let mut figure = shape("rect");
    figure.anchor = DrawingAnchor::Absolute {
        x: Sheet::new("Sheet1").column_x(16_385) + 20.,
        y: 100.,
        width: 40.,
        height: 30.,
    };
    let mut doc = book(figure);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "印刷するセル".into();
    sheets[0].print.grid = true;
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Path { .. }))
    );
}

#[test]
fn cell_anchored_shape_at_last_row_does_not_bleed_across_break() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.default_row_height = 16.;
    sheet.heights.insert(1_048_575, 0.25);
    sheet.print.range = "A1048575:A1048576".into();
    sheet.print.row_breaks.push(1_048_575);
    let mut shape = Shape::new(
        "Edge",
        "rect",
        DrawingAnchor::OneCell {
            from: AnchorPoint {
                row: 1_048_575,
                column: 1,
                x_offset: 0.,
                y_offset: 0.,
            },
            width: 10.,
            height: 0.25,
        },
        0,
    );
    shape.fill = Some([31, 62, 93, 255]);
    shape.stroke = None;
    shape.text.clear();
    sheet.shapes.push(shape);
    let pages = wxele::layout::pages(&doc, &mut wxele::layout::TextEngine::default()).unwrap();
    let has_shape = |page: &wxele::layout::Page| {
        page.draws.iter().any(|draw| {
            matches!(
                draw,
                wxele::layout::Draw::Path {
                    fill: Some([31, 62, 93, 255]),
                    ..
                }
            )
        })
    };
    assert_eq!(pages.len(), 2);
    assert!(has_shape(&pages[0]));
    assert!(!has_shape(&pages[1]));
}

#[test]
fn drawing_positions_follow_print_grid_past_nonpositive_cell_sizes() {
    let mut sheet = Sheet::new("Print");
    sheet.default_column_width = 20.;
    sheet.default_row_height = 12.;
    sheet.widths.extend([(2, 0.), (3, -50.)]);
    sheet.heights.extend([(2, 0.), (3, -50.)]);
    assert_eq!(sheet.column_x(4), 20.);
    assert_eq!(sheet.row_y(4), 12.);
    let from = AnchorPoint {
        row: 4,
        column: 4,
        x_offset: 1.,
        y_offset: 2.,
    };
    let anchor = DrawingAnchor::OneCell {
        from,
        width: 5.,
        height: 6.,
    };
    let bounds = anchor.bounds(&sheet).unwrap();
    assert_eq!(bounds, [21., 14., 5., 6.]);
    assert_eq!(sheet.drawing_extent(bounds), (4, 4));
}

#[test]
fn drawing_extent_stops_at_last_visible_row_when_trailing_rows_are_hidden() {
    let mut sheet = Sheet::new("Print");
    sheet.default_rows_hidden = true;
    sheet.heights.insert(2, 20.);
    sheet.heights.insert(5, 10.);
    assert_eq!(sheet.drawing_extent([0., 0., 1., 90.]), (5, 1));
    assert_eq!(sheet.drawing_extent([0., 0., 1., 20.]), (2, 1));
    assert_eq!(sheet.drawing_extent([0., 20., 1., 1.]), (5, 1));
}

#[test]
fn drawing_overflow_does_not_print_hidden_bands_after_manual_breaks() {
    let temp = Temp::new();
    let path = temp.0.join("hidden-print-rows.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.default_rows_hidden = true;
    sheet.heights.extend([(2, 20.), (5, 10.)]);
    sheet.print.row_breaks.extend([3, 8, 100]);
    let mut figure = shape("rect");
    figure.anchor = DrawingAnchor::OneCell {
        from: AnchorPoint {
            row: 2,
            column: 1,
            x_offset: 0.,
            y_offset: 0.,
        },
        width: 10.,
        height: 90.,
    };
    let color = [31, 62, 93, 255];
    figure.fill = Some(color);
    figure.stroke = None;
    figure.text.clear();
    sheet.shapes.push(figure);
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for page in pages {
        let (_, _, pixels) = engine.raster(&page, 1.);
        assert!(pixels.chunks_exact(4).any(|pixel| pixel == color));
    }
}

#[test]
fn drawing_extent_keeps_thin_overhangs_across_row_and_column_boundaries() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.hidden_rows.insert(2);
    sheet.hidden_columns.insert(2);
    let x = sheet.column_x(2);
    let y = sheet.row_y(2);
    assert_eq!(sheet.drawing_extent([0., 0., x, y]), (1, 1));
    assert_eq!(
        sheet.drawing_extent([0., 0., x + 0.0005, y + 0.0005]),
        (3, 3)
    );
    let row = 1_048_575;
    let col = 16_383;
    assert_eq!(
        sheet.drawing_extent([sheet.column_x(col), sheet.row_y(row), 0.001, 0.001]),
        (row, col)
    );
}

#[test]
fn cloud_callout_prints_three_circles_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let path = temp.0.join("cloud.xlsx");
    let mut figure = shape("cloudCallout");
    figure.geometry = ShapeGeometry::AdjustedPreset {
        name: "cloudCallout".into(),
        adjustments: [("adj1".into(), 0), ("adj2".into(), 100_000)].into(),
    };
    figure.stroke = None;
    figure.fill = Some([160, 60, 80, 255]);
    figure.text.clear();
    let mut doc = book(figure);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let margins = sheets[0].print.page_margins();
    for (y, filled) in [
        (160, true),
        (239, true),
        (262, true),
        (280, true),
        (273, false),
    ] {
        let offset =
            ((margins.top as usize + y) * width as usize + margins.left as usize + 200) * 4;
        let expected = if filled { [160, 60, 80, 255] } else { [255; 4] };
        assert_eq!(&pixels[offset..offset + 4], &expected, "at y={y}");
    }
}

#[test]
fn curved_callouts_keep_tail_and_curved_corners_in_print() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for (name, adjustments, tail_x) in [
        ("wedgeRoundRectCallout", vec![("adj3".into(), 25_000)], 160),
        ("wedgeEllipseCallout", vec![("adj1".into(), 0)], 200),
    ] {
        let path = temp.0.join(format!("{name}.xlsx"));
        let mut figure = shape(name);
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: name.into(),
            adjustments: adjustments.into_iter().collect(),
        };
        figure.stroke = None;
        figure.fill = Some([160, 60, 80, 255]);
        figure.text.clear();
        let mut doc = book(figure);
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        let margins = sheets[0].print.page_margins();
        for ([x, y], expected) in [
            ([tail_x, 226], [160, 60, 80, 255]),
            ([200, 160], [160, 60, 80, 255]),
            ([102, 102], [255; 4]),
        ] {
            let offset =
                ((margins.top as usize + y) * width as usize + margins.left as usize + x) * 4;
            assert_eq!(&pixels[offset..offset + 4], &expected, "{name} at {x}, {y}");
        }
    }
}

#[test]
fn line_callout_prints_its_leader_outside_the_saved_text_box() {
    let temp = Temp::new();
    let path = temp.0.join("callout.xlsx");
    let mut figure = shape("accentBorderCallout2");
    figure.geometry = ShapeGeometry::AdjustedPreset {
        name: "accentBorderCallout2".into(),
        adjustments: [("adj6".into(), -30_000)].into(),
    };
    figure.fill = Some([220, 220, 220, 255]);
    figure.stroke.as_mut().unwrap().width = 4.;
    figure.text.clear();
    let mut doc = book(figure);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let figure = &sheets[0].shapes[0];
    let mut engine = TextEngine::default();
    let (bounds, surface) = layout::shape_surface(&sheets[0], figure, &mut engine).unwrap();
    assert!(bounds[0] < 40.);
    assert!(bounds[1] + bounds[3] > 235.);
    let paths: Vec<_> = surface
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                commands,
                fill,
                stroke,
            } => Some((commands, fill, stroke)),
            _ => None,
        })
        .collect();
    assert_eq!(paths.len(), 2);
    assert!(paths[0].1.is_some() && paths[0].2.is_some());
    assert!(paths[1].1.is_none() && paths[1].2.is_some());
    assert_eq!(paths[1].0.len(), 5);
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let margins = sheets[0].print.page_margins();
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let x = margins.left as usize + 83;
    let y = margins.top as usize + 160;
    let offset = (y * width as usize + x) * 4;
    assert_eq!(&pixels[offset..offset + 4], &[35, 100, 165, 255]);
}

#[test]
fn preset_curved_and_angular_silhouettes_survive_xlsx_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for (name, probes) in [
        (
            "heart",
            [
                ([100, 55], true),
                ([100, 12], false),
                ([40, 30], true),
                ([20, 105], false),
            ],
        ),
        (
            "lightningBolt",
            [
                ([90, 47], true),
                ([118, 61], true),
                ([50, 90], false),
                ([160, 30], false),
            ],
        ),
        (
            "pieWedge",
            [
                ([100, 55], true),
                ([185, 12], true),
                ([20, 10], false),
                ([25, 35], false),
            ],
        ),
        (
            "funnel",
            [
                ([100, 30], false),
                ([100, 3], true),
                ([100, 95], true),
                ([20, 95], false),
            ],
        ),
        (
            "squareTabs",
            [
                ([8, 8], true),
                ([192, 112], true),
                ([15, 8], false),
                ([100, 60], false),
            ],
        ),
        (
            "cornerTabs",
            [
                ([3, 3], true),
                ([196, 116], true),
                ([8, 8], false),
                ([100, 60], false),
            ],
        ),
        (
            "plaqueTabs",
            [
                ([7, 7], true),
                ([192, 112], true),
                ([10, 10], false),
                ([100, 60], false),
            ],
        ),
        (
            "teardrop",
            [
                ([180, 10], true),
                ([100, 60], true),
                ([20, 10], false),
                ([180, 110], false),
            ],
        ),
        (
            "doubleWave",
            [
                ([25, 5], true),
                ([75, 5], false),
                ([125, 5], true),
                ([175, 5], false),
            ],
        ),
        (
            "sun",
            [
                ([100, 60], true),
                ([100, 12], true),
                ([42, 25], true),
                ([100, 29], false),
            ],
        ),
        (
            "irregularSeal1",
            [
                ([100, 60], true),
                ([180, 72], true),
                ([180, 37], false),
                ([20, 110], false),
            ],
        ),
        (
            "irregularSeal2",
            [
                ([100, 60], true),
                ([180, 37], true),
                ([180, 72], false),
                ([20, 110], false),
            ],
        ),
        (
            "stripedRightArrow",
            [
                ([1, 60], true),
                ([10, 60], true),
                ([17, 60], false),
                ([100, 60], true),
            ],
        ),
        (
            "notchedRightArrow",
            [
                ([10, 60], false),
                ([10, 35], true),
                ([40, 60], true),
                ([180, 30], false),
            ],
        ),
        (
            "rightArrowCallout",
            [
                ([100, 10], true),
                ([145, 10], false),
                ([145, 60], true),
                ([180, 45], true),
            ],
        ),
        (
            "leftArrowCallout",
            [
                ([100, 10], true),
                ([55, 10], false),
                ([55, 60], true),
                ([20, 45], true),
            ],
        ),
        (
            "upArrowCallout",
            [
                ([10, 60], true),
                ([10, 32], false),
                ([100, 32], true),
                ([112, 15], true),
            ],
        ),
        (
            "downArrowCallout",
            [
                ([10, 60], true),
                ([10, 88], false),
                ([100, 88], true),
                ([112, 105], true),
            ],
        ),
        (
            "leftRightArrowCallout",
            [
                ([10, 60], true),
                ([190, 60], true),
                ([100, 10], true),
                ([40, 10], false),
            ],
        ),
        (
            "upDownArrowCallout",
            [
                ([100, 10], true),
                ([100, 110], true),
                ([10, 60], true),
                ([10, 20], false),
            ],
        ),
        (
            "quadArrow",
            [
                ([15, 60], true),
                ([100, 15], true),
                ([100, 105], true),
                ([50, 25], false),
            ],
        ),
        (
            "leftUpArrow",
            [
                ([15, 90], true),
                ([170, 15], true),
                ([170, 90], true),
                ([100, 40], false),
            ],
        ),
        (
            "bentUpArrow",
            [
                ([20, 105], true),
                ([170, 45], true),
                ([180, 24], true),
                ([100, 70], false),
            ],
        ),
        (
            "bentArrow",
            [
                ([10, 95], true),
                ([70, 30], true),
                ([15, 20], false),
                ([80, 85], false),
            ],
        ),
        (
            "uturnArrow",
            [
                ([15, 100], true),
                ([100, 15], true),
                ([170, 78], true),
                ([100, 65], false),
            ],
        ),
        (
            "swooshArrow",
            [
                ([170, 24], true),
                ([100, 45], true),
                ([100, 95], false),
                ([30, 20], false),
            ],
        ),
        (
            "leftRightUpArrow",
            [
                ([15, 90], true),
                ([185, 90], true),
                ([100, 15], true),
                ([100, 110], false),
            ],
        ),
        (
            "quadArrowCallout",
            [
                ([15, 60], true),
                ([100, 15], true),
                ([60, 35], true),
                ([45, 35], false),
            ],
        ),
        (
            "noSmoking",
            [
                ([100, 60], true),
                ([100, 5], true),
                ([100, 30], false),
                ([100, 90], false),
            ],
        ),
    ] {
        let mut figure = shape(name);
        figure.fill = Some([140, 70, 30, 255]);
        figure.stroke = None;
        figure.text.clear();
        let mut doc = book(figure);
        let path = temp.0.join(format!("{name}.xlsx"));
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            sheets[0].shapes[0].geometry,
            ShapeGeometry::Preset(name.into())
        );
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for ([x, y], filled) in probes {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let offset = (y * width as usize + x) * 4;
            let color = if filled { [140, 70, 30, 255] } else { [255; 4] };
            assert_eq!(&pixels[offset..offset + 4], &color, "{name} at ({x}, {y})");
        }
    }
}

#[test]
fn polygon_corner_adjustment_changes_print_outline_after_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let fill = [140, 70, 30, 255];
    for (name, default, [x, y]) in [
        ("hexagon", 25_000, [20, 10]),
        ("octagon", 29_289, [14, 12]),
        ("snip1Rect", 16_667, [191, 5]),
    ] {
        for adj in [default, default / 2] {
            let mut figure = shape(name);
            let geometry = ShapeGeometry::AdjustedPreset {
                name: name.into(),
                adjustments: [("adj".into(), adj)].into(),
            };
            figure.geometry = geometry.clone();
            figure.fill = Some(fill);
            figure.stroke = None;
            figure.text.clear();
            let path = temp.0.join(format!("{name}-corner-{adj}.xlsx"));
            formats::save(&mut book(figure), &path).unwrap();
            let doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].shapes[0].geometry, geometry);
            let margins = sheets[0].print.page_margins();
            let pages = layout::pages(&doc, &mut engine).unwrap();
            let (width, _, pixels) = engine.raster(&pages[0], 1.);
            let px = margins.left as usize + 100 + x;
            let py = margins.top as usize + 100 + y;
            let at = (py * width as usize + px) * 4;
            let expected = if adj == default { [255; 4] } else { fill };
            assert_eq!(pixels[at..at + 4], expected, "{name}, adj={adj}");
        }
    }
}

#[test]
fn paired_rounded_corners_keep_their_independent_print_geometry() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let fill = [140, 70, 30, 255];
    let mut text_y = Vec::new();
    for (top, bottom) in [(25_000, 0), (0, 25_000)] {
        let mut figure = shape("round2SameRect");
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: "round2SameRect".into(),
            adjustments: [("adj1".into(), top), ("adj2".into(), bottom)].into(),
        };
        figure.fill = Some(fill);
        figure.stroke = None;
        figure.vertical_alignment = "top".into();
        figure.text[0].text = "山".into();
        let path = temp.0.join(format!("paired-rounded-{top}-{bottom}.xlsx"));
        formats::save(&mut book(figure), &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        text_y.push(
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.y),
                    _ => None,
                })
                .unwrap(),
        );
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for (y, rounded) in [(2, top != 0), (117, bottom != 0)] {
            let x = margins.left as usize + 102;
            let y = margins.top as usize + 100 + y;
            let at = (y * width as usize + x) * 4;
            assert_eq!(pixels[at..at + 4], if rounded { [255; 4] } else { fill });
        }
    }
    assert!(text_y[0] > text_y[1] + 5.);
}

#[test]
fn single_rounded_corner_insets_only_the_right_edge_of_the_text_rectangle() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let mut baselines = Vec::new();
    for radius in [0, 25_000] {
        let mut figure = shape("round1Rect");
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: "round1Rect".into(),
            adjustments: [("adj".into(), radius)].into(),
        };
        figure.alignment = "right".into();
        figure.vertical_alignment = "top".into();
        figure.text[0].text = "山".into();
        let path = temp.0.join(format!("single-rounded-{radius}.xlsx"));
        formats::save(&mut book(figure), &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        baselines.push(
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "山" => Some([glyph.x, glyph.y]),
                    _ => None,
                })
                .unwrap(),
        );
    }
    assert!(baselines[1][0] < baselines[0][0] - 5.);
    assert!((baselines[1][1] - baselines[0][1]).abs() < 0.001);
}

#[test]
fn rounded_and_snipped_corners_print_independently_after_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let fill = [140, 70, 30, 255];
    for (radius, cut) in [(16_667, 0), (0, 16_667)] {
        let mut figure = shape("snipRoundRect");
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: "snipRoundRect".into(),
            adjustments: [("adj1".into(), radius), ("adj2".into(), cut)].into(),
        };
        figure.fill = Some(fill);
        figure.stroke = None;
        figure.text.clear();
        let path = temp.0.join(format!("snip-round-{radius}-{cut}.xlsx"));
        formats::save(&mut book(figure), &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for (x, y, removed) in [(2, 2, radius != 0), (191, 5, cut != 0)] {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let at = (y * width as usize + x) * 4;
            assert_eq!(pixels[at..at + 4], if removed { [255; 4] } else { fill });
        }
    }
}

#[test]
fn polygon_horizontal_factor_moves_outline_and_text_after_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for (name, full, sample_y) in [("pentagon", 105_146, 45), ("heptagon", 102_572, 60)] {
        let mut positions = Vec::new();
        for hf in [full, full / 2, -full / 2] {
            let mut figure = shape(name);
            let geometry = ShapeGeometry::AdjustedPreset {
                name: name.into(),
                adjustments: [("hf".into(), hf)].into(),
            };
            figure.geometry = geometry.clone();
            figure.text[0].text = "山".into();
            figure.alignment = "left".into();
            let path = temp.0.join(format!("{name}-horizontal-{hf}.xlsx"));
            formats::save(&mut book(figure), &path).unwrap();
            let doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].shapes[0].geometry, geometry);
            let pages = layout::pages(&doc, &mut engine).unwrap();
            let text_x = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.x),
                    _ => None,
                })
                .unwrap();
            let (width, _, pixels) = engine.raster(&pages[0], 1.);
            let margins = sheets[0].print.page_margins();
            let x = margins.left as usize + 130;
            let y = margins.top as usize + 100 + sample_y;
            let at = (y * width as usize + x) * 4;
            positions.push((text_x, pixels[at..at + 4] == [255; 4]));
        }
        assert!(positions[1].0 > positions[0].0 + 20., "{name}");
        assert!(!positions[0].1 && positions[1].1, "{name}");
        assert_eq!(positions[1], positions[2], "{name}");
    }
}

#[test]
fn polygon_vertical_factor_moves_outline_and_text_after_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for (name, full, sample_y, top_moves_down) in [
        ("hexagon", 115_470, 12, true),
        ("pentagon", 110_557, 90, false),
        ("heptagon", 105_210, 90, false),
        ("decagon", 105_146, 12, true),
    ] {
        let mut positions = Vec::new();
        for vf in [full, full / 2, -(full / 2)] {
            let mut figure = shape(name);
            let geometry = ShapeGeometry::AdjustedPreset {
                name: name.into(),
                adjustments: [("vf".into(), vf)].into(),
            };
            figure.geometry = geometry.clone();
            figure.text[0].text = "山".into();
            figure.vertical_alignment = "top".into();
            let path = temp.0.join(format!("{name}-{vf}.xlsx"));
            formats::save(&mut book(figure), &path).unwrap();
            let doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].shapes[0].geometry, geometry);
            let pages = layout::pages(&doc, &mut engine).unwrap();
            let baseline = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.y),
                    _ => None,
                })
                .unwrap();
            let (width, _, pixels) = engine.raster(&pages[0], 1.);
            let margins = sheets[0].print.page_margins();
            let x = margins.left as usize + 200;
            let y = margins.top as usize + 100 + sample_y;
            let at = (y * width as usize + x) * 4;
            positions.push((baseline, pixels[at..at + 4] == [255; 4]));
        }
        let delta = positions[1].0 - positions[0].0;
        assert!(
            if top_moves_down {
                delta > 8.
            } else {
                delta < -8.
            },
            "{name}: {delta}"
        );
        assert!(!positions[0].1 && positions[1].1, "{name}");
        assert_eq!(positions[1], positions[2], "{name}");
    }
}

#[test]
fn wave_prints_opposite_side_slants_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let fill = [140, 70, 30, 255];
    for offset in [-10_000, 10_000] {
        let mut figure = shape("wave");
        let geometry = ShapeGeometry::AdjustedPreset {
            name: "wave".into(),
            adjustments: [("adj1".into(), 15_000), ("adj2".into(), offset)].into(),
        };
        figure.geometry = geometry.clone();
        figure.fill = Some(fill);
        figure.stroke = None;
        figure.text.clear();
        let path = temp.0.join(format!("wave-{offset}.xlsx"));
        formats::save(&mut book(figure), &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].shapes[0].geometry, geometry);
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for ([x, y], filled) in [
            ([15, 35], offset > 0),
            ([15, 85], offset < 0),
            ([100, 60], true),
        ] {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let start = (y * width as usize + x) * 4;
            let expected = if filled { fill } else { [255; 4] };
            assert_eq!(
                &pixels[start..start + 4],
                &expected,
                "offset={offset}, ({x}, {y})"
            );
        }
    }
}

#[test]
fn elongated_teardrop_prints_beyond_its_anchor_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let path = temp.0.join("teardrop.xlsx");
    let mut figure = shape("teardrop");
    let geometry = ShapeGeometry::AdjustedPreset {
        name: "teardrop".into(),
        adjustments: [("adj".into(), 180_000)].into(),
    };
    let fill = [140, 70, 30, 255];
    figure.geometry = geometry.clone();
    figure.fill = Some(fill);
    figure.stroke = None;
    figure.text.clear();
    let mut doc = book(figure);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].shapes[0].geometry, geometry);
    let margins = sheets[0].print.page_margins();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    for ([x, y], expected) in [
        ([215, -12], fill),
        ([240, 0], [255; 4]),
        ([280, -23], [255; 4]),
    ] {
        let x = margins.left as usize + 100 + x as usize;
        let y = (margins.top as i32 + 100 + y) as usize;
        let offset = (y * width as usize + x) * 4;
        assert_eq!(&pixels[offset..offset + 4], &expected, "({x}, {y})");
    }
}

#[test]
fn prohibition_symbol_keeps_thickness_and_hole_strokes_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let fill = [140, 70, 30, 255];
    for (adjustment, band_color) in [(10_000, [255; 4]), (25_000, fill)] {
        let mut figure = shape("noSmoking");
        let geometry = ShapeGeometry::AdjustedPreset {
            name: "noSmoking".into(),
            adjustments: [("adj".into(), adjustment)].into(),
        };
        figure.geometry = geometry.clone();
        figure.fill = Some(fill);
        figure.text.clear();
        let stroke = figure.stroke.as_mut().unwrap();
        stroke.width = 4.;
        let ink = stroke.color;
        let mut doc = book(figure);
        let path = temp.0.join(format!("prohibition-{adjustment}.xlsx"));
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].shapes[0].geometry, geometry);
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for ([x, y], expected) in [
            ([100, 1], ink),
            ([100, adjustment as usize * 120 / 100_000], ink),
            ([100, 25], band_color),
            ([100, 60], fill),
        ] {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let offset = (y * width as usize + x) * 4;
            assert_eq!(
                &pixels[offset..offset + 4],
                &expected,
                "adj={adjustment} ({x}, {y})"
            );
        }
    }
}

#[test]
fn moon_print_keeps_the_adjusted_crescent_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for (adjustment, middle_filled) in [(25_000, false), (65_000, true)] {
        let mut figure = shape("moon");
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: "moon".into(),
            adjustments: [("adj".into(), adjustment)].into(),
        };
        let geometry = figure.geometry.clone();
        let fill = [140, 70, 30, 255];
        figure.fill = Some(fill);
        figure.stroke = None;
        figure.text.clear();
        let mut doc = book(figure);
        let path = temp.0.join("moon.xlsx");
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].shapes[0].geometry, geometry);
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for ([x, y], filled) in [
            ([20, 60], true),
            ([90, 60], middle_filled),
            ([175, 60], false),
            ([20, 10], false),
        ] {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let offset = (y * width as usize + x) * 4;
            let expected = if filled { fill } else { [255; 4] };
            assert_eq!(
                &pixels[offset..offset + 4],
                &expected,
                "adj={adjustment}, ({x}, {y})"
            );
        }
    }
}

#[test]
fn smiley_print_preserves_eyes_and_mouth_adjustment_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for adjustment in [-4653, 4653] {
        let mut figure = shape("smileyFace");
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: "smileyFace".into(),
            adjustments: [("adj".into(), adjustment)].into(),
        };
        let geometry = figure.geometry.clone();
        let fill = [200, 150, 100, 255];
        let outline = [25, 40, 60, 255];
        figure.fill = Some(fill);
        let stroke = figure.stroke.as_mut().unwrap();
        stroke.color = outline;
        stroke.width = 4.;
        figure.text.clear();
        let mut doc = book(figure);
        let path = temp.0.join("face.xlsx");
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].shapes[0].geometry, geometry);
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        let (mouth, clear) = if adjustment < 0 { (86, 97) } else { (97, 86) };
        for ([x, y], expected) in [
            ([68, 42], [160, 120, 80, 255]),
            ([132, 42], [160, 120, 80, 255]),
            ([100, mouth], outline),
            ([100, clear], fill),
        ] {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let offset = (y * width as usize + x) * 4;
            assert_eq!(
                &pixels[offset..offset + 4],
                &expected,
                "adj={adjustment}, ({x}, {y})"
            );
        }
    }
}

#[test]
fn chart_symbol_shapes_print_their_strokes_without_a_border_after_roundtrip() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let fill = [200, 150, 100, 255];
    for (name, vertical, horizontal, diagonal) in [
        ("chartPlus", true, true, false),
        ("chartX", false, false, true),
        ("chartStar", true, false, true),
    ] {
        let mut figure = shape(name);
        figure.fill = Some(fill);
        figure.text.clear();
        let stroke = figure.stroke.as_mut().unwrap();
        stroke.width = 4.;
        let ink = stroke.color;
        let mut doc = book(figure);
        let path = temp.0.join(format!("{name}.xlsx"));
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            sheets[0].shapes[0].geometry,
            ShapeGeometry::Preset(name.into())
        );
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for ([x, y], expected) in [
            ([100, 25], if vertical { ink } else { fill }),
            ([30, 60], if horizontal { ink } else { fill }),
            ([50, 30], if diagonal { ink } else { fill }),
            ([50, 90], if diagonal { ink } else { fill }),
            ([1, 25], fill),
            ([30, 1], fill),
        ] {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let offset = (y * width as usize + x) * 4;
            assert_eq!(
                &pixels[offset..offset + 4],
                &expected,
                "{name} at ({x}, {y})"
            );
        }
    }
}

#[test]
fn cylinder_preserves_cap_radius_and_shading_after_xlsx_resize() {
    let temp = Temp::new();
    let path = temp.0.join("cylinder.xlsx");
    let mut figure = shape("can");
    let geometry = ShapeGeometry::AdjustedPreset {
        name: "can".into(),
        adjustments: [("adj".into(), 50_000)].into(),
    };
    figure.geometry = geometry.clone();
    figure.fill = Some([100, 100, 100, 255]);
    figure.text.clear();
    let mut doc = book(figure);
    let mut engine = TextEngine::default();
    for [width, height] in [[200., 120.], [120., 200.]] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].shapes[0].anchor = DrawingAnchor::Absolute {
            x: 100.,
            y: 100.,
            width,
            height,
        };
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].shapes[0].geometry, geometry);
        let outline = shapes::geometry_for_size(&geometry, width, height).unwrap();
        assert_eq!(outline[0], PathCommand::Move([0., 30. / height]));
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let margins = sheets[0].print.page_margins();
        let (raster_width, _, rgba) = engine.raster(&pages[0], 1.);
        for ([x, y], expected) in [
            ([width / 2., 30.], [162, 162, 162, 255]),
            ([width / 2., 60.], [35, 100, 165, 255]),
            ([width / 2., 75.], [100, 100, 100, 255]),
            ([5., 5.], [255; 4]),
        ] {
            let x = (margins.left + 100. + x) as usize;
            let y = (margins.top + 100. + y) as usize;
            let offset = (y * raster_width as usize + x) * 4;
            let pixel = &rgba[offset..offset + 4];
            if y == (margins.top + 160.) as usize {
                assert!(pixel[0] < 100 && pixel[2] > 100, "{pixel:?}");
            } else {
                assert_eq!(pixel, expected);
            }
        }
    }
}

#[test]
fn cube_preserves_depth_and_three_faces_in_print_after_resize() {
    let temp = Temp::new();
    let path = temp.0.join("cube.xlsx");
    let mut figure = shape("cube");
    figure.geometry = ShapeGeometry::AdjustedPreset {
        name: "cube".into(),
        adjustments: [("adj".into(), 25_000)].into(),
    };
    figure.fill = Some([100, 100, 100, 255]);
    figure.text.clear();
    let mut doc = book(figure);
    let mut engine = TextEngine::default();
    for [width, height] in [[200., 120.], [120., 200.]] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].shapes[0].anchor = DrawingAnchor::Absolute {
            x: 100.,
            y: 100.,
            width,
            height,
        };
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let geometry = &sheets[0].shapes[0].geometry;
        let outline = shapes::geometry_for_size(geometry, width, height).unwrap();
        assert_eq!(outline[0], PathCommand::Move([0., 30. / height]));
        assert_eq!(outline[1], PathCommand::Line([30. / width, 0.]));
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let margins = sheets[0].print.page_margins();
        let (raster_width, _, rgba) = engine.raster(&pages[0], 1.);
        for ([x, y], gray) in [
            ([width / 2., 60.], 100),
            ([width / 2., 15.], 131),
            ([width - 10., height / 2.], 80),
            ([5., 5.], 255),
        ] {
            let x = (margins.left + 100. + x) as usize;
            let y = (margins.top + 100. + y) as usize;
            let offset = (y * raster_width as usize + x) * 4;
            assert_eq!(&rgba[offset..offset + 4], &[gray, gray, gray, 255]);
        }
    }
}

#[test]
fn math_symbols_keep_adjusted_geometry_and_print_without_filling_gaps() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for (name, extra, probes) in [
        (
            "mathPlus",
            vec![],
            [([100, 25], true), ([50, 60], true), ([50, 25], false)],
        ),
        (
            "mathMinus",
            vec![],
            [([100, 60], true), ([50, 60], true), ([100, 25], false)],
        ),
        (
            "mathEqual",
            vec![("adj2", 20_000)],
            [([100, 30], true), ([100, 90], true), ([100, 60], false)],
        ),
        (
            "mathMultiply",
            vec![],
            [([100, 60], true), ([55, 35], true), ([100, 25], false)],
        ),
        (
            "mathNotEqual",
            vec![("adj2", 5_400_000), ("adj3", 16_000)],
            [([100, 60], true), ([55, 30], true), ([55, 60], false)],
        ),
        (
            "mathDivide",
            vec![("adj2", 5_000), ("adj3", 9_000)],
            [([100, 25], true), ([100, 60], true), ([100, 40], false)],
        ),
    ] {
        let mut figure = shape(name);
        figure.stroke = None;
        figure.fill = Some([30, 60, 90, 255]);
        figure.text.clear();
        figure.geometry = ShapeGeometry::AdjustedPreset {
            name: name.into(),
            adjustments: std::iter::once(("adj1", 30_000))
                .chain(extra)
                .map(|(key, value)| (key.into(), value))
                .collect(),
        };
        let expected = figure.geometry.clone();
        let mut doc = book(figure);
        let path = temp.0.join(format!("{name}.xlsx"));
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].shapes[0].geometry, expected);
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let (width, _, pixels) = engine.raster(&pages[0], 1.);
        for ([x, y], filled) in probes {
            let x = margins.left as usize + 100 + x;
            let y = margins.top as usize + 100 + y;
            let offset = (y * width as usize + x) * 4;
            let color = if filled { [30, 60, 90, 255] } else { [255; 4] };
            assert_eq!(&pixels[offset..offset + 4], &color, "{name} at ({x}, {y})");
        }
    }
}

#[test]
fn tall_not_equal_symbol_keeps_its_overhang_without_a_stroke() {
    let mut figure = shape("mathNotEqual");
    figure.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 100.,
        width: 60.,
        height: 200.,
    };
    figure.stroke = None;
    figure.text.clear();
    let mut engine = TextEngine::default();
    let ([left, _, width, _], _) =
        layout::shape_surface(&Sheet::new("Sheet1"), &figure, &mut engine).unwrap();
    assert!(left < 100., "{left}");
    assert!(left + width > 160., "{left} + {width}");
}

#[test]
fn xlsx_picture_fill_keeps_effects_and_clips_to_the_shape_after_save() {
    use image::ImageEncoder;
    let temp = Temp::new();
    let path = temp.0.join("shape-picture-fill.xlsx");
    let mut figure = shape("rect");
    figure.text[0].text = "写真".into();
    let mut doc = book(figure);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let drawing_part = "xl/drawings/wxele-drawing0.xml";
    let mut root = drawing(&package);
    let props = root
        .elements_mut()
        .next()
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("spPr")
        .unwrap();
    let position = props
        .children
        .iter()
        .position(|node| {
            matches!(node,
                formats::Node::Element(element) if element.local() == "solidFill"
            )
        })
        .unwrap();
    let mut fill = Element::new("a:blipFill");
    let mut blip = Element::new("a:blip").with("r:embed", "image");
    blip.push(Element::new("a:grayscl"));
    blip.push(Element::new("a:biLevel").with("thresh", "75%"));
    blip.push(Element::new("a:alphaRepl").with("a", "40%"));
    blip.push(Element::new("a:alphaModFix").with("amt", "50000"));
    let mut change = Element::new("a:clrChange").with("useA", "0");
    let mut from = Element::new("a:clrFrom");
    from.push(Element::new("a:srgbClr").with("val", "000000"));
    let mut to = Element::new("a:clrTo");
    to.push(Element::new("a:schemeClr").with("val", "accent1"));
    change.push(from);
    change.push(to);
    blip.push(change);
    package.parts.insert("xl/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="Test"><a:accent1><a:srgbClr val="123456"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#.to_vec());
    fill.push(blip);
    fill.push(Element::new("a:srcRect").with("l", "50000"));
    let mut stretch = Element::new("a:stretch");
    stretch.push(Element::new("a:fillRect"));
    fill.push(stretch);
    props.children[position] = formats::Node::Element(fill);
    package.put(drawing_part, &root);
    package.parts.insert("xl/drawings/_rels/wxele-drawing0.xml.rels".into(),
        br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="image" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/shape.png"/></Relationships>"#.to_vec());
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[255, 0, 0, 255, 0, 255, 0, 128],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    package
        .parts
        .insert("xl/media/shape.png".into(), png.clone());
    formats::add_type(&mut package, "xl/media/shape.png", "image/png").unwrap();
    package.write(&path).unwrap();
    let check = |doc: &Document, clipped: bool| {
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let (_, page) =
            layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
                .unwrap();
        let Draw::Image { w, h, image, .. } = &page.draws[0] else {
            panic!()
        };
        assert_eq!([*w, *h], [200., 120.]);
        let center = ((image.height / 2 * image.width + image.width / 2) * 4) as usize;
        assert_eq!(&image.pixels[center..center + 4], &[0x12, 0x34, 0x56, 51]);
        if clipped {
            assert_eq!(image.pixels[3], 0);
            assert!(
                image
                    .pixels
                    .chunks_exact(4)
                    .any(|pixel| (1..51).contains(&pixel[3]))
            );
        } else {
            assert_eq!(image.width, 1);
        }
        assert!(page.draws[1..].iter().any(|draw| matches!(
            draw,
            Draw::Path {
                stroke: Some(_),
                ..
            }
        )));
        assert!(
            page.draws[1..]
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(_)))
        );
    };
    let mut doc = formats::open(&path).unwrap();
    check(&doc, false);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw, Draw::Image { image, .. } if image.pixels == [0x12, 0x34, 0x56, 51]
            ))
    );
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].shapes[0].text_margins[0] = 12.;
    formats::save(&mut doc, &path).unwrap();
    check(&formats::open(&path).unwrap(), false);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].shapes[0].geometry = ShapeGeometry::Preset("ellipse".into());
    formats::save(&mut doc, &path).unwrap();
    check(&formats::open(&path).unwrap(), true);
    let mut package = Package::read(&path).unwrap();
    let mut root = drawing(&package);
    let destination = root
        .elements_mut()
        .next()
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("blipFill")
        .unwrap()
        .child_mut("stretch")
        .unwrap()
        .child_mut("fillRect")
        .unwrap();
    destination.set("l", "-25%");
    destination.set("r", "25000");
    package.put(drawing_part, &root);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let (_, page) =
        layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
            .unwrap();
    let Draw::Image { image, .. } = &page.draws[0] else {
        panic!()
    };
    let alpha = |x: u32| image.pixels[((image.height / 2 * image.width + x) * 4 + 3) as usize];
    assert_eq!(alpha(image.width / 8), 51);
    assert_eq!(alpha(image.width / 2), 51);
    assert_eq!(alpha(image.width * 7 / 8), 0);
    let mut package = Package::read(&path).unwrap();
    let mut root = drawing(&package);
    let fill = root
        .elements_mut()
        .next()
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("blipFill")
        .unwrap();
    fill.remove("srcRect");
    fill.remove("stretch");
    fill.push(Element::new("a:srcRect").with("l", "-50000"));
    let blip = fill.child_mut("blip").unwrap();
    blip.remove("grayscl");
    blip.remove("biLevel");
    blip.remove("alphaRepl");
    blip.remove("clrChange");
    blip.remove("alphaModFix");
    fill.push(
        Element::new("a:tile")
            .with("sx", "4000000")
            .with("sy", "4000000")
            .with("flip", "x"),
    );
    package.put(drawing_part, &root);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let (_, page) =
        layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
            .unwrap();
    let Draw::Image { image, .. } = &page.draws[0] else {
        panic!()
    };
    let pixel = |x: u32| {
        let start = ((image.height / 2 * image.width + x) * 4) as usize;
        &image.pixels[start..start + 4]
    };
    assert!(pixel(image.width / 20)[0] > pixel(image.width / 20)[1]);
    assert!(pixel(image.width / 4)[1] > pixel(image.width / 4)[0]);
    assert!(pixel(image.width * 7 / 20)[1] > pixel(image.width * 7 / 20)[0]);
    assert!(pixel(image.width * 11 / 20)[0] > pixel(image.width * 11 / 20)[1]);
    assert_eq!(image.pixels[3], 0);
    // A pHYs chunk with 7559 pixels/metre, approximately 192 DPI.
    png.splice(
        33..33,
        [
            0, 0, 0, 9, 112, 72, 89, 115, 0, 0, 29, 135, 0, 0, 29, 135, 1, 143, 229, 241, 101,
        ],
    );
    let mut package = Package::read(&path).unwrap();
    package
        .parts
        .insert("xl/media/shape.png".into(), png.clone());
    for (override_dpi, expected_channel) in [(None, 0), (Some("96"), 1)] {
        let mut root = drawing(&package);
        let fill = root
            .elements_mut()
            .next()
            .unwrap()
            .child_mut("sp")
            .unwrap()
            .child_mut("spPr")
            .unwrap()
            .child_mut("blipFill")
            .unwrap();
        if let Some(dpi) = override_dpi {
            fill.set("dpi", dpi);
        }
        package.put(drawing_part, &root);
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let (_, page) =
            layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
                .unwrap();
        let Draw::Image { image, .. } = &page.draws[0] else {
            panic!()
        };
        let start = ((image.height / 2 * image.width + image.width / 4) * 4) as usize;
        let pixel = &image.pixels[start..start + 4];
        assert!(pixel[expected_channel] > pixel[1 - expected_channel]);
    }
    assert_eq!(
        Package::read(&path).unwrap().parts["xl/media/shape.png"],
        png
    );
}

#[test]
fn east_asian_vertical_shape_keeps_columns_and_source_punctuation_after_save() {
    let temp = Temp::new();
    let path = temp.0.join("vertical.xlsx");
    let mut figure = shape("rect");
    figure.text[0].text = "日本、\n縦書き。".into();
    let mut doc = book(figure);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = package
        .parts
        .get_mut("xl/drawings/wxele-drawing0.xml")
        .unwrap();
    *part = std::str::from_utf8(part)
        .unwrap()
        .replacen("<a:bodyPr", "<a:bodyPr vert=\"eaVert\"", 1)
        .replacen("<a:pPr ", "<a:pPr eaLnBrk=\"false\" ", 1)
        .replacen("algn=\"ctr\"", "algn=\"dist\"", 1)
        .into_bytes();
    package.write(&path).unwrap();
    let check = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        let figure = &sheet.shapes[0];
        assert_eq!(figure.text[0].format.kinsoku, Some(false));
        let (_, page) = layout::shape_surface(sheet, figure, &mut TextEngine::default()).unwrap();
        let glyph = |text| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        assert!((glyph("日").x - glyph("本").x).abs() < 2.);
        assert!(glyph("日").y < glyph("本").y && glyph("本").y < glyph("、").y);
        assert!(glyph("縦").x + 10. < glyph("日").x);
        assert!(glyph("縦").y < glyph("書").y && glyph("書").y < glyph("。").y);
        assert_eq!(glyph("日").rotation, 0.);
    };
    let mut doc = formats::open(&path).unwrap();
    check(&doc);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].shapes[0].text_margins[0] = 12.;
    formats::save(&mut doc, &path).unwrap();
    check(&formats::open(&path).unwrap());
    let mut paragraphs = Vec::new();
    let xml = drawing(&Package::read(&path).unwrap());
    xml.all("pPr", &mut paragraphs);
    assert_eq!(paragraphs[0].attr("algn"), Some("dist"));
}

#[test]
fn shape_text_rotation_and_upright_survive_xlsx_roundtrip() {
    let temp = Temp::new();
    for (angle, body, expected) in [
        (0., r#"rot="5400000""#, 90.),
        (90., r#"rot="-5400000""#, 0.),
        (90., r#"upright="1""#, 0.),
        (0., r#"vert="vert""#, 90.),
        (0., r#"vert="vert270""#, 270.),
    ] {
        let path = temp.0.join(format!("rotation-{expected}-{angle}.xlsx"));
        let mut figure = shape("rect");
        figure.rotation = angle;
        figure.text[0].text = "AB".into();
        let mut doc = book(figure);
        formats::save(&mut doc, &path).unwrap();
        let mut package = Package::read(&path).unwrap();
        let part = package
            .parts
            .get_mut("xl/drawings/wxele-drawing0.xml")
            .unwrap();
        let xml = std::str::from_utf8(part).unwrap();
        *part = xml
            .replacen("<a:bodyPr", &format!("<a:bodyPr {body}"), 1)
            .into_bytes();
        package.write(&path).unwrap();
        let check = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            let sheet = &sheets[0];
            let figure = &sheet.shapes[0];
            assert_eq!(figure.rotation, angle);
            let (_, page) =
                layout::shape_surface(sheet, figure, &mut TextEngine::default()).unwrap();
            let glyphs: Vec<_> = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph),
                    _ => None,
                })
                .collect();
            assert_eq!(glyphs.len(), 2);
            assert!(
                glyphs
                    .iter()
                    .all(|glyph| (glyph.rotation - expected).abs() < 0.01)
            );
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Path { .. }))
            );
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::ClipPolygon(_)))
            );
            if expected != 0. {
                assert!((glyphs[0].x - glyphs[1].x).abs() < 0.05);
                assert_eq!(glyphs[1].y > glyphs[0].y, expected == 90.);
            } else {
                assert!((glyphs[0].y - glyphs[1].y).abs() < 0.05);
                assert!(glyphs[1].x > glyphs[0].x);
            }
            if body.starts_with("vert=") {
                let clip = page
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::ClipPolygon(points) => Some(points),
                        _ => None,
                    })
                    .unwrap();
                let xs = clip.map(|point| point[0]);
                let ys = clip.map(|point| point[1]);
                let extent = |values: [f32; 4]| {
                    values.into_iter().fold(f32::NEG_INFINITY, f32::max)
                        - values.into_iter().fold(f32::INFINITY, f32::min)
                };
                assert!(
                    (extent(xs) - (200. - figure.text_margins[0] - figure.text_margins[2])).abs()
                        < 0.05
                );
                assert!(
                    (extent(ys) - (120. - figure.text_margins[1] - figure.text_margins[3])).abs()
                        < 0.05
                );
            }
        };
        let mut doc = formats::open(&path).unwrap();
        check(&doc);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].shapes[0].text_margins[0] = 12.;
        formats::save(&mut doc, &path).unwrap();
        check(&formats::open(&path).unwrap());
    }
}

#[test]
fn standalone_shape_draws_mixed_runs_and_keeps_them_when_margins_change() {
    let temp = Temp::new();
    let path = temp.0.join("rich.xlsx");
    let mut figure = shape("rect");
    figure.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 100.,
        width: 200.,
        height: 220.,
    };
    let mut doc = book(figure);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &[0, 128, 64, 255, 0, 128, 64, 255],
        2,
        1,
        image::ExtendedColorType::Rgba8,
    )
    .unwrap();
    package.parts.insert("xl/media/bullet.png".into(), png);
    formats::add_type(&mut package, "/xl/media/bullet.png", "image/png").unwrap();
    let mut relationships = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    relationships.push(
        Element::new("Relationship")
            .with("Id", "rIdBullet")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            )
            .with("Target", "../media/bullet.png"),
    );
    package.put("xl/drawings/_rels/wxele-drawing0.xml.rels", &relationships);
    let part = package
        .parts
        .get_mut("xl/drawings/wxele-drawing0.xml")
        .unwrap();
    let mut xml = String::from_utf8(part.clone()).unwrap();
    let start = xml.find("<xdr:txBody").unwrap();
    let end = xml.find("</xdr:txBody>").unwrap() + "</xdr:txBody>".len();
    xml.replace_range(start..end, r#"<xdr:txBody><a:bodyPr><a:normAutofit fontScale="50%" lnSpcReduction="10000"/></a:bodyPr><a:lstStyle><a:lvl2pPr marL="508000" indent="-152400"><a:buAutoNum type="alphaLcPeriod"/></a:lvl2pPr></a:lstStyle>
        <a:p><a:pPr algn="l" marL="254000"/><a:r><a:rPr sz="1200"><a:solidFill><a:srgbClr val="CC3300"/></a:solidFill></a:rPr><a:t>A</a:t></a:r>
        <a:r><a:rPr sz="2000"><a:solidFill><a:srgbClr val="0033CC"/></a:solidFill></a:rPr><a:t>B</a:t></a:r></a:p>
        <a:p><a:pPr algn="r" marR="317500"><a:lnSpc><a:spcPts val="2000"/></a:lnSpc></a:pPr><a:r><a:t>C</a:t></a:r><a:br/><a:r><a:t>D</a:t></a:r></a:p>
        <a:p><a:pPr indent="152400"><a:lnSpc><a:spcPct val="120%"/></a:lnSpc><a:defRPr sz="1200"/></a:pPr><a:r><a:t>E</a:t></a:r><a:br/><a:r><a:t>F</a:t></a:r></a:p>
        <a:p><a:pPr marL="254000" indent="-127000"><a:spcAft><a:spcPts val="700"/></a:spcAft><a:defRPr sz="1200"/></a:pPr><a:r><a:t>G</a:t></a:r><a:br/><a:r><a:t>H</a:t></a:r></a:p>
        <a:p><a:pPr defTabSz="381000"><a:spcBef><a:spcPct val="50%"/></a:spcBef><a:tabLst><a:tab pos="762000" algn="l"/><a:tab pos="1460500" algn="dec"/></a:tabLst><a:defRPr sz="1200"/></a:pPr><a:r><a:t>日&#9;I&#9;1.25</a:t></a:r></a:p>
        <a:p><a:pPr marL="304800" indent="-152400"><a:buClr><a:srgbClr val="CC3300"/></a:buClr><a:buSzPct val="100000"/><a:buChar char="◆"/><a:defRPr sz="1200"/></a:pPr><a:r><a:t>項</a:t></a:r></a:p>
        <a:p><a:pPr marL="254000" indent="-152400"><a:buAutoNum type="arabicPeriod" startAt="7"/></a:pPr><a:r><a:t>J</a:t></a:r></a:p>
        <a:p><a:pPr lvl="1"/><a:r><a:t>K</a:t></a:r></a:p>
        <a:p><a:pPr lvl="1"/><a:r><a:t>L</a:t></a:r></a:p>
        <a:p><a:pPr marL="254000" indent="-152400"><a:buAutoNum type="arabicPeriod" startAt="7"/></a:pPr><a:r><a:t>M</a:t></a:r></a:p>
        <a:p><a:pPr lvl="1"/><a:r><a:t>N</a:t></a:r></a:p>
        <a:p><a:pPr marL="304800" indent="-152400"><a:buBlip><a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="rIdBullet"><a:grayscl/><a:biLevel thresh="60000"/><a:alphaModFix amt="25000"/><a:alphaInv/><a:clrChange useA="0"><a:clrFrom><a:srgbClr val="000000"/></a:clrFrom><a:clrTo><a:srgbClr val="123456"/></a:clrTo></a:clrChange></a:blip></a:buBlip></a:pPr><a:r><a:t>O</a:t></a:r></a:p></xdr:txBody>"#);
    *part = xml.into_bytes();
    package.write(&path).unwrap();
    let check = |doc: &Document, c_size: f32| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let (_, page) =
            layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
                .unwrap();
        let glyph = |value: &str| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(glyph("A").color, [204, 51, 0]);
        assert_eq!(glyph("B").color, [0, 51, 204]);
        assert!((glyph("A").size - 6.).abs() < 0.01);
        assert!((glyph("B").size - 10.).abs() < 0.01);
        assert!((glyph("C").size - c_size / 2.).abs() < 0.01);
        assert_eq!(sheets[0].shapes[0].text[1].style.size, c_size);
        let shape = &sheets[0].shapes[0];
        assert_eq!(shape.text[0].format.indent.left, 20.);
        assert_eq!(shape.text[1].format.indent.right, 25.);
        assert!(
            (20. + shape.text_margins[0]..=24. + shape.text_margins[0]).contains(&glyph("A").x)
        );
        assert!((150. ..170.).contains(&glyph("C").x));
        assert!((glyph("D").y - glyph("C").y - 20.).abs() < 0.05);
        assert!((glyph("F").y - glyph("E").y - 6. * 1.45 * 1.1).abs() < 0.05);
        assert!((glyph("E").x - glyph("F").x - 12.).abs() < 0.05);
        assert!((glyph("H").x - glyph("G").x - 10.).abs() < 0.05);
        // The mixed CJK/Latin line can have a different natural baseline on
        // each OS. Verify the explicit spacing against the same unspaced text.
        let mut unspaced = shape.clone();
        for paragraph in &mut unspaced.text {
            paragraph.format.drawing_spacing = [None; 2];
        }
        let (_, plain_page) =
            layout::shape_surface(&sheets[0], &unspaced, &mut TextEngine::default()).unwrap();
        let plain_y = |text: &str| {
            plain_page
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        };
        let spacing_delta = (glyph("I").y - glyph("H").y) - (plain_y("I") - plain_y("H"));
        assert!((spacing_delta - (7. + 3.)).abs() < 0.05, "{spacing_delta}");
        assert!((glyph("I").x - glyph("日").x - 60.).abs() < 0.05);
        assert!((glyph(".").x - glyph("日").x - 115.).abs() < 0.05);
        assert_eq!(glyph("◆").color, [204, 51, 0]);
        assert!((glyph("項").x - glyph("◆").x - 12.).abs() < 0.05);
        assert!((glyph("項").y - glyph("◆").y).abs() < 0.05);
        let markers = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "7" | "8" | "a" | "b") => {
                    Some(glyph.unicode.as_str())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(markers, ["7", "a", "b", "8", "a"]);
        let (x, y, w, h, image) = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image {
                    x, y, w, h, image, ..
                } => Some((*x, *y, *w, *h, image)),
                _ => None,
            })
            .unwrap();
        assert_eq!(&image.pixels[..4], &[0x12, 0x34, 0x56, 191]);
        assert_eq!(w, h * 2.);
        assert!((glyph("O").y - y - h).abs() < 0.05);
        assert!((glyph("O").x - x - 12.).abs() < 0.05);
    };
    let mut doc = formats::open(&path).unwrap();
    check(&doc, 11.);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].shapes[0].text_margins[0] = 12.;
    sheets[0].shapes[0].text[1].style.size = 16.;
    sheets[0].shapes[0].text[10].style.size = 16.;
    sheets[0].shapes[0].text[11].style.size = 16.;
    formats::save(&mut doc, &path).unwrap();
    check(&formats::open(&path).unwrap(), 16.);
    let package = Package::read(&path).unwrap();
    let mut fits = Vec::new();
    let draw = drawing(&package);
    draw.all("normAutofit", &mut fits);
    assert_eq!(fits[0].attr("fontScale"), Some("50%"));
    assert_eq!(fits[0].attr("lnSpcReduction"), Some("10000"));
}

#[test]
fn inverse_line_keeps_its_direction_and_printed_endpoints_after_xlsx_roundtrip() {
    let temp = Temp::new();
    let path = temp.0.join("inverse-line.xlsx");
    let mut line = shape("lineInv");
    assert!(line.fill.is_none());
    assert!(line.text.is_empty());
    let stroke = line.stroke.as_mut().unwrap();
    stroke.width = 4.;
    let color = stroke.color;
    let mut doc = book(line);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let geometry = &sheets[0].shapes[0].geometry;
    assert_eq!(*geometry, ShapeGeometry::Preset("lineInv".into()));
    assert_eq!(
        shapes::geometry_for_size(geometry, 200., 120.).unwrap(),
        [PathCommand::Move([0., 1.]), PathCommand::Line([1., 0.])]
    );
    let margins = sheets[0].print.page_margins();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    for ([x, y], expected) in [
        ([20, 108], color),
        ([180, 12], color),
        ([20, 12], [255; 4]),
        ([180, 108], [255; 4]),
    ] {
        let x = margins.left as usize + 100 + x;
        let y = margins.top as usize + 100 + y;
        let offset = (y * width as usize + x) * 4;
        assert_eq!(&pixels[offset..offset + 4], &expected, "({x}, {y})");
    }
}

#[test]
fn line_end_markers_follow_flipped_rotated_xlsx_paths_and_survive_edits() {
    let t = Temp::new();
    let p = t.0.join("arrows.xlsx");
    let mut s = shape("line");
    s.flip_horizontal = true;
    s.rotation = 90.;
    s.line_ends = [
        Some(SlideLineEnd {
            kind: "triangle".into(),
            width: "lg".into(),
            length: "sm".into(),
        }),
        Some(SlideLineEnd {
            kind: "arrow".into(),
            width: "sm".into(),
            length: "lg".into(),
        }),
    ];
    let mut d = book(s.clone());
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    let Content::Sheets(sheets) = &mut d.content else {
        panic!()
    };
    assert_eq!(sheets[0].shapes[0].line_ends, s.line_ends);
    let (_, page) =
        layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
            .unwrap();
    let [
        Draw::Path { commands: line, .. },
        Draw::Path {
            commands: head,
            fill: Some(_),
            ..
        },
        Draw::Path {
            commands: tail,
            stroke: Some(_),
            ..
        },
        ..,
    ] = page.draws.as_slice()
    else {
        panic!("expected line and two markers")
    };
    assert_eq!(head[0], line[0]);
    assert_eq!(tail[1], line[1]);
    sheets[0].shapes[0].line_ends[0] = None;
    formats::save(&mut d, &p).unwrap();
    let d = formats::open(&p).unwrap();
    let Content::Sheets(sheets) = &d.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].shapes[0].line_ends,
        [None, s.line_ends[1].clone()]
    );
}

#[test]
fn dense_shape_dashes_are_averaged_in_layout_but_preserved_in_xlsx() {
    let t = Temp::new();
    let mut s = shape("rect");
    let stroke = s.stroke.as_mut().unwrap();
    stroke.width = 1.;
    stroke.color[3] = 200;
    stroke.dash = vec![0.001, 0.003];
    let expected = stroke.clone();
    let mut d = book(s);
    let p = t.0.join("dense.xlsx");
    formats::save(&mut d, &p).unwrap();
    let d = formats::open(&p).unwrap();
    let Content::Sheets(sheets) = &d.content else {
        panic!()
    };
    let s = &sheets[0].shapes[0];
    assert_eq!(s.stroke.as_ref(), Some(&expected));
    let (_, page) = layout::shape_surface(&sheets[0], s, &mut TextEngine::default()).unwrap();
    let Draw::Path {
        stroke: Some(stroke),
        ..
    } = &page.draws[0]
    else {
        panic!()
    };
    assert!(stroke.dash.is_empty());
    assert_eq!(stroke.color[3], 50);
}

#[test]
fn preset_shapes_and_unicode_text_styles_survive_save_and_edit() {
    let t = Temp::new();
    let mut s = shape("roundRect");
    s.text = vec![
        Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "日本語 中文 한국어 Tiếng Việt 🦀".into(),
            style: Style {
                font: "sans-serif".into(),
                size: 14.,
                bold: true,
                ..Default::default()
            },
        },
        Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "Second line".into(),
            style: Style::default(),
        },
    ];
    s.fill = Some([20, 100, 180, 128]);
    s.stroke = Some(ShapeStroke {
        color: [180, 40, 20, 220],
        width: 2.,
        dash: vec![6., 4.],
        style: StrokeStyle {
            cap: Some(StrokeCap::Square),
            join: Some(StrokeJoin::Miter),
            miter_limit: Some(2.5),
            ..Default::default()
        },
    });
    let mut d = book(s.clone());
    let p = t.0.join("source.xlsx");
    formats::save(&mut d, &p).unwrap();
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    let read = &ss[0].shapes[0];
    assert_eq!(read.geometry, s.geometry);
    assert_eq!(read.fill, s.fill);
    assert_eq!(read.stroke, s.stroke);
    assert_eq!(read.text, s.text);
    assert_eq!(read.alignment, "center");
    let mut pkg = Package::read(&p).unwrap();
    let mut xml = drawing(&pkg);
    let sp = xml.elements_mut().next().unwrap().child_mut("sp").unwrap();
    sp.push(Element::new("xdr:extLst").with("sentinel", "retain"));
    sp.child_mut("txBody")
        .unwrap()
        .child_mut("bodyPr")
        .unwrap()
        .set("rtlCol", "1");
    sp.child_mut("spPr")
        .unwrap()
        .child_mut("ln")
        .unwrap()
        .set("cap", "rnd");
    pkg.put("xl/drawings/wxele-drawing0.xml", &xml);
    pkg.write(&p).unwrap();
    d = formats::open(&p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].shapes[0].anchor = DrawingAnchor::OneCell {
        from: AnchorPoint {
            row: 7,
            column: 4,
            x_offset: 2.,
            y_offset: 3.,
        },
        width: 240.,
        height: 160.,
    };
    ss[0].shapes[0].fill = Some([40, 150, 80, 255]);
    ss[0].shapes[0].stroke.as_mut().unwrap().color = [120, 20, 40, 255];
    ss[0].shapes[0].text[0].text.push_str(" 編集");
    let expected_text = ss[0].shapes[0].text.clone();
    let p2 = t.0.join("edited.xlsx");
    formats::save(&mut d, &p2).unwrap();
    let pkg = Package::read(&p2).unwrap();
    let xml = drawing(&pkg);
    assert_eq!(xml.elements().count(), 1);
    let node = xml.elements().next().unwrap();
    assert_eq!(node.local(), "oneCellAnchor");
    let sp = node.child("sp").unwrap();
    assert_eq!(sp.child("extLst").unwrap().attr("sentinel"), Some("retain"));
    assert_eq!(
        sp.child("txBody")
            .unwrap()
            .child("bodyPr")
            .unwrap()
            .attr("rtlCol"),
        Some("1")
    );
    let loaded = formats::open(&p2).unwrap();
    let Content::Sheets(ss) = &loaded.content else {
        panic!()
    };
    assert_eq!(ss[0].shapes[0].text, expected_text);
    let line = sp.child("spPr").unwrap().child("ln").unwrap();
    assert_eq!(line.attr("cap"), Some("rnd"));
    assert_eq!(line.child("miter").unwrap().attr("lim"), Some("250000"));
    assert_eq!(
        ss[0].shapes[0].stroke.as_ref().unwrap().style,
        StrokeStyle {
            cap: Some(StrokeCap::Round),
            join: Some(StrokeJoin::Miter),
            miter_limit: Some(2.5),
            ..Default::default()
        }
    );
    assert_eq!(ss[0].shapes[0].fill, Some([40, 150, 80, 255]));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&loaded, &mut engine).unwrap();
    let pdf = t.0.join("styled-line.pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    let bytes = std::fs::read(pdf).unwrap();
    for command in [b"1 J\n".as_slice(), b"2.5 M\n"] {
        assert!(bytes.windows(command.len()).any(|window| window == command));
    }
}

#[test]
fn cubic_and_quadratic_custom_geometry_are_kept_as_searchable_vector_pdf() {
    let t = Temp::new();
    let mut s = shape("rect");
    s.geometry = ShapeGeometry::Custom(vec![
        PathCommand::Move([0., 1.]),
        PathCommand::Cubic([0., 0., 0.5, 0., 0.5, 0.5]),
        PathCommand::Quad([1., 0., 1., 1.]),
        PathCommand::Close,
    ]);
    s.fill = Some([0, 120, 200, 128]);
    s.text[0].text = "Vector curve".into();
    let expected = s.geometry.clone();
    let mut d = book(s);
    let p = t.0.join("curve.xlsx");
    formats::save(&mut d, &p).unwrap();
    let d = formats::open(&p).unwrap();
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    assert_eq!(ss[0].shapes[0].geometry, expected);
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d, Draw::Path { .. }))
    );
    let p = t.0.join("curve.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &p).unwrap(), 0);
    let bytes = std::fs::read(&p).unwrap();
    for token in [
        b"/ExtGState".as_slice(),
        b"/ca ",
        b"/CA ",
        b"/ToUnicode",
        b"c\n",
    ] {
        assert!(bytes.windows(token.len()).any(|w| w == token));
    }
    assert!(!bytes.windows(15).any(|w| w == b"/Subtype /Image"));
}

#[test]
fn custom_outline_overhang_is_rendered_on_the_correct_side_of_the_anchor() {
    let mut s = shape("rect");
    s.geometry = ShapeGeometry::Custom(vec![
        PathCommand::Move([0., 0.]),
        PathCommand::Line([1.25, 0.]),
        PathCommand::Line([1.25, 1.]),
        PathCommand::Line([0., 1.]),
        PathCommand::Close,
    ]);
    s.fill = Some([200, 30, 40, 255]);
    s.stroke = None;
    s.text.clear();
    let sheet = Sheet::new("Sheet");
    let mut engine = TextEngine::default();
    for (rotation, flipped, expected, pixel) in [
        (0., false, [100., 100., 250., 120.], [225, 60]),
        (90., false, [140., 60., 120., 250.], [60, 225]),
        (90., true, [140., 10., 120., 250.], [60, 25]),
    ] {
        s.rotation = rotation;
        s.flip_horizontal = flipped;
        let (bounds, page) = layout::shape_surface(&sheet, &s, &mut engine).unwrap();
        for (actual, expected) in bounds.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 0.01, "{bounds:?}");
        }
        assert_eq!(s.visual_bounds(&sheet), Some(bounds));
        let (width, _, rgba) = engine.raster_transparent(&page, 1.);
        let offset = ((pixel[1] * width + pixel[0]) * 4) as usize;
        assert_eq!(&rgba[offset..offset + 4], &[200, 30, 40, 255]);
    }
}

#[test]
fn preset_triangle_miter_survives_rotation_and_flip() {
    let mut s = shape("triangle");
    s.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 100.,
        width: 20.,
        height: 100.,
    };
    s.fill = None;
    s.text.clear();
    s.stroke = Some(ShapeStroke {
        color: [200, 30, 40, 255],
        width: 12.,
        dash: vec![],
        style: StrokeStyle {
            join: Some(StrokeJoin::Miter),
            miter_limit: Some(20.),
            ..Default::default()
        },
    });
    s.rotation = 90.;
    let sheet = Sheet::new("Sheet");
    let mut engine = TextEngine::default();
    for (flip, x) in [(false, 185.), (true, 35.)] {
        s.flip_vertical = flip;
        let (bounds, page) = layout::shape_surface(&sheet, &s, &mut engine).unwrap();
        assert_eq!(s.visual_bounds(&sheet), Some(bounds));
        let (width, _, rgba) = engine.raster_transparent(&page, 1.);
        let offset = (((150. - bounds[1]) as u32 * width + (x - bounds[0]) as u32) * 4) as usize;
        assert_eq!(&rgba[offset..offset + 4], &[200, 30, 40, 255]);
    }
}

#[test]
fn square_dash_cap_at_a_diagonal_corner_is_not_cropped() {
    let mut s = shape("rect");
    s.anchor = DrawingAnchor::Absolute {
        x: 20.,
        y: 30.,
        width: 100.,
        height: 200.,
    };
    s.geometry = ShapeGeometry::Custom(vec![
        PathCommand::Move([0., 0.]),
        PathCommand::Line([1., 0.5]),
        PathCommand::Line([0., 1.]),
    ]);
    s.fill = None;
    s.text.clear();
    s.stroke = Some(ShapeStroke {
        color: [200, 30, 40, 255],
        width: 20.,
        dash: vec![100. * std::f32::consts::SQRT_2, 1000.],
        style: StrokeStyle {
            cap: Some(StrokeCap::Square),
            join: Some(StrokeJoin::Bevel),
            ..Default::default()
        },
    });
    let mut engine = TextEngine::default();
    let (bounds, page) = layout::shape_surface(&Sheet::new("Sheet"), &s, &mut engine).unwrap();
    assert!(bounds[0] + bounds[2] > 134.);
    let (width, _, rgba) = engine.raster_transparent(&page, 1.);
    let (x, y) = ((132. - bounds[0]) as u32, (130. - bounds[1]) as u32);
    let offset = ((y * width + x) * 4) as usize;
    assert_eq!(&rgba[offset..offset + 4], &[200, 30, 40, 255]);
}

#[test]
fn custom_miter_tip_crosses_a_manual_print_break_and_clips_at_the_margin() {
    let mut s = shape("rect");
    s.anchor = DrawingAnchor::Absolute {
        x: 20.,
        y: 30.,
        width: 100.,
        height: 60.,
    };
    s.geometry = ShapeGeometry::Custom(vec![
        PathCommand::Move([0., 0.2]),
        PathCommand::Line([1., 0.5]),
        PathCommand::Line([0., 0.8]),
    ]);
    s.text.clear();
    s.fill = None;
    s.stroke = Some(ShapeStroke {
        color: [200, 30, 40, 255],
        width: 12.,
        dash: vec![],
        style: StrokeStyle {
            join: Some(StrokeJoin::Miter),
            miter_limit: Some(10.),
            ..Default::default()
        },
    });
    let mut doc = book(s);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].default_column_width = 64.;
    sheets[0].print.column_breaks = vec![2];
    let margins = sheets[0].print.page_margins();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    let (width, _, rgba) = engine.raster(&pages[1], 1.);
    let y = (margins.top + 60.) as usize;
    let x = margins.left as usize;
    let pixel = |column| {
        let offset = (y * width as usize + column) * 4;
        &rgba[offset..offset + 4]
    };
    assert_eq!(pixel(x + 8), [200, 30, 40, 255]);
    assert_eq!(pixel(x - 3), [255, 255, 255, 255]);
}

#[test]
fn vector_alpha_and_nested_clip_match_transparent_and_opaque_raster_output() {
    let page = Page {
        width: 20.,
        height: 20.,
        label: "vector".into(),
        draws: vec![
            Draw::Clip {
                x: 5.,
                y: 5.,
                w: 10.,
                h: 10.,
            },
            Draw::Path {
                commands: vec![
                    PathCommand::Move([0., 0.]),
                    PathCommand::Line([20., 0.]),
                    PathCommand::Line([20., 20.]),
                    PathCommand::Line([0., 20.]),
                    PathCommand::Close,
                ],
                fill: Some([0, 0, 255, 128]),
                stroke: None,
            },
            Draw::EndClip,
        ],
    };
    let mut engine = TextEngine::default();
    let (_, _, data) = engine.raster_transparent(&page, 1.);
    let offset = (10 * 20 + 10) * 4;
    assert_eq!(&data[offset..offset + 4], [0, 0, 255, 128]);
    assert_eq!(&data[..4], [0, 0, 0, 0]);
    let (_, _, data) = engine.raster(&page, 1.);
    assert!(data[offset] <= 128 && data[offset] >= 126);
    assert_eq!(data[offset + 2], 255);
    assert_eq!(&data[..4], [255, 255, 255, 255]);
}

#[test]
fn vector_shapes_follow_page_breaks_and_do_not_spill_into_margins() {
    let mut s = shape("ellipse");
    s.anchor = DrawingAnchor::Absolute {
        x: 100.,
        y: 100.,
        width: 500.,
        height: 250.,
    };
    s.text.clear();
    let mut d = book(s);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.range = "A1:J20".into();
    ss[0].print.row_breaks = vec![10];
    ss[0].print.column_breaks = vec![5];
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(pages.len(), 4);
    for p in pages {
        assert!(p.draws.iter().any(|d| matches!(d, Draw::Path { .. })));
        let (w, _, data) = engine.raster(&p, 1.);
        let offset = ((150 * w + 400) * 4) as usize;
        assert_eq!(&data[offset..offset + 4], [255, 255, 255, 255]);
    }
}

#[test]
fn all_builtin_shapes_render_and_round_rect_has_circular_corners() {
    let mut engine = TextEngine::default();
    let sheet = Sheet::new("Sheet");
    for (_, kind) in shapes::PRESETS {
        let s = shape(kind);
        let (_, page) = layout::shape_surface(&sheet, &s, &mut engine).unwrap();
        assert!(!page.draws.is_empty());
        let (w, h, data) = engine.raster_transparent(&page, 1.);
        assert_eq!(data.len(), (w * h * 4) as usize);
        assert!(data.chunks_exact(4).any(|p| p[3] > 0));
    }
    let p =
        shapes::geometry_for_size(&ShapeGeometry::Preset("roundRect".into()), 200., 100.).unwrap();
    let PathCommand::Move([x, _]) = p[0] else {
        panic!()
    };
    assert!((x * 200. - 100. / 6.).abs() < 0.01);
}

#[test]
fn deleting_shapes_keeps_other_drawing_objects_and_never_restores_deleted_shapes() {
    let t = Temp::new();
    let mut d = book(shape("diamond"));
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let mut other = shape("triangle");
    other.name = "keep".into();
    other.z_order = 2;
    ss[0].shapes.push(other);
    let p = t.0.join("source.xlsx");
    formats::save(&mut d, &p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].shapes.remove(0);
    for i in 0..2 {
        let p = t.0.join(format!("deleted-{i}.xlsx"));
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        let Content::Sheets(ss) = &d.content else {
            panic!()
        };
        assert_eq!(ss[0].shapes.len(), 1);
        assert_eq!(ss[0].shapes[0].name, "keep");
    }
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].shapes.clear();
    let p = t.0.join("empty.xlsx");
    formats::save(&mut d, &p).unwrap();
    let Content::Sheets(ss) = d.content else {
        panic!()
    };
    assert!(ss[0].shapes.is_empty());
    assert_eq!(drawing(&Package::read(&p).unwrap()).elements().count(), 0);
}

#[test]
fn unsupported_shape_geometry_is_reported_and_preserved_instead_of_rewritten() {
    let t = Temp::new();
    let p = t.0.join("unsupported.xlsx");
    let mut d = book(shape("rect"));
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let mut xml = drawing(&pkg);
    xml.elements_mut()
        .next()
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("prstGeom")
        .unwrap()
        .set("prst", "wxeleUnsupportedPreset");
    pkg.put("xl/drawings/wxele-drawing0.xml", &xml);
    pkg.write(&p).unwrap();
    let original = pkg.parts["xl/drawings/wxele-drawing0.xml"].clone();
    d = formats::open(&p).unwrap();
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    assert!(ss[0].shapes.is_empty());
    assert!(
        d.warnings
            .iter()
            .any(|w| w.contains("wxeleUnsupportedPreset"))
    );
    let out = t.0.join("preserved.xlsx");
    formats::save(&mut d, &out).unwrap();
    assert_eq!(
        Package::read(&out).unwrap().parts["xl/drawings/wxele-drawing0.xml"],
        original
    );
}

#[test]
fn scheme_colors_resolve_through_the_workbook_theme_and_keep_alpha() {
    let t = Temp::new();
    let mut deck = Document::new(Kind::Presentation);
    let pptx = t.0.join("theme.pptx");
    formats::save(&mut deck, &pptx).unwrap();
    let mut theme = Package::read(&pptx)
        .unwrap()
        .get("ppt/theme/wxeleTheme.xml")
        .unwrap();
    let accent = theme
        .child_mut("themeElements")
        .unwrap()
        .child_mut("clrScheme")
        .unwrap()
        .child_mut("accent1")
        .unwrap();
    accent.children.clear();
    accent.push(Element::new("a:srgbClr").with("val", "3C78B4"));
    let p = t.0.join("theme.xlsx");
    let mut d = book(shape("rect"));
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    pkg.put("xl/theme/customTheme.xml", &theme);
    formats::add_type(
        &mut pkg,
        "/xl/theme/customTheme.xml",
        "application/vnd.openxmlformats-officedocument.theme+xml",
    )
    .unwrap();
    let mut rels = pkg.get("xl/_rels/workbook.xml.rels").unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", "themeRef")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
            )
            .with("Target", "theme/customTheme.xml"),
    );
    pkg.put("xl/_rels/workbook.xml.rels", &rels);
    let mut xml = drawing(&pkg);
    let props = xml
        .elements_mut()
        .next()
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("spPr")
        .unwrap();
    let fill = props.child_mut("solidFill").unwrap();
    fill.children.clear();
    let mut color = Element::new("a:schemeClr").with("val", "accent1");
    color.push(Element::new("a:alpha").with("val", "50000"));
    fill.push(color.clone());
    let line = props.child_mut("ln").unwrap();
    let line_fill = line.child_mut("solidFill").unwrap();
    line_fill.children.clear();
    line_fill.push(color);
    line.remove("prstDash");
    line.push(Element::new("a:prstDash").with("val", "dash"));
    pkg.put("xl/drawings/wxele-drawing0.xml", &xml);
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    assert_eq!(ss[0].shapes[0].fill, Some([60, 120, 180, 128]));
    let stroke = ss[0].shapes[0].stroke.as_mut().unwrap();
    assert_eq!(stroke.color, [60, 120, 180, 128]);
    stroke.style.cap = Some(StrokeCap::Round);
    formats::save(&mut d, &p).unwrap();
    let xml = drawing(&Package::read(&p).unwrap());
    let line = xml
        .elements()
        .next()
        .unwrap()
        .child("sp")
        .unwrap()
        .child("spPr")
        .unwrap()
        .child("ln")
        .unwrap();
    assert_eq!(line.attr("cap"), Some("rnd"));
    assert_eq!(line.child("prstDash").unwrap().attr("val"), Some("dash"));
    assert!(
        line.child("solidFill")
            .unwrap()
            .child("schemeClr")
            .is_some()
    );
}

#[test]
fn malformed_unicode_color_and_invalid_geometry_do_not_panic() {
    let t = Temp::new();
    let p = t.0.join("unicode.xlsx");
    let mut d = book(shape("rect"));
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let mut xml = drawing(&pkg);
    xml.elements_mut()
        .next()
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("solidFill")
        .unwrap()
        .child_mut("srgbClr")
        .unwrap()
        .set("val", "😀ab");
    pkg.put("xl/drawings/wxele-drawing0.xml", &xml);
    pkg.write(&p).unwrap();
    assert!(formats::open(&p).is_ok());
    assert!(
        shapes::geometry(&ShapeGeometry::Custom(vec![PathCommand::Move([
            f32::NAN,
            0.
        ])]))
        .is_err()
    );
}

#[test]
fn invalid_shape_style_is_rejected_before_overwriting_the_source() {
    let t = Temp::new();
    let p = t.0.join("valid.xlsx");
    let mut d = book(shape("rect"));
    formats::save(&mut d, &p).unwrap();
    let original = std::fs::read(&p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].shapes[0].stroke.as_mut().unwrap().width = -1.;
    assert!(formats::save(&mut d, &p).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), original);
    assert!(layout::pages(&d, &mut TextEngine::default()).is_err());
}

#[test]
fn whitespace_in_drawing_visibility_hides_the_shape_from_print() {
    let temp = Temp::new();
    let path = temp.0.join("hidden-shape.xlsx");
    let mut figure = shape("rect");
    figure.text[0].text = "非表示".into();
    formats::save(&mut book(figure), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "xl/drawings/wxele-drawing0.xml";
    let mut xml = package.get(part).unwrap();
    let props = xml
        .elements_mut()
        .next()
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("nvSpPr")
        .unwrap()
        .child_mut("cNvPr")
        .unwrap();
    props.set("hidden", " true ");
    package.put(part, &xml);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].shapes.len(), 1);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(
        !pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "非"))
    );
}

#[test]
fn shape_picture_and_chart_keep_their_joint_stacking_order() {
    use image::ImageEncoder;
    let t = Temp::new();
    let mut s = shape("rect");
    s.fill = Some([255, 0, 0, 255]);
    s.stroke = None;
    s.text.clear();
    let anchor = s.anchor.clone();
    let mut d = book(s);
    let mut png = vec![];
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[0, 0, 255, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].cells.insert(
        "A1".into(),
        Cell {
            input: "Alpha".into(),
            ..Default::default()
        },
    );
    ss[0].cells.insert(
        "B1".into(),
        Cell {
            input: "10".into(),
            ..Default::default()
        },
    );
    ss[0].pictures.push(Picture {
        name: "blue".into(),
        data: png.into(),
        grayscale: None,
        bilevel_thresholds: Vec::new(),
        alpha_multipliers: Vec::new(),
        alpha_effects: Vec::new(),
        color_pipeline: None,
        anchor: anchor.clone(),
        rotation: 0.,
        crop: [0.; 4],
        flip_horizontal: false,
        flip_vertical: false,
        source_part: None,
        source_id: None,
        hidden: false,
        skip_print: false,
        z_order: 2,
    });
    ss[0].charts.push({
        let mut chart = Chart::new("Chart", "棒", "A1:B1");
        chart.anchor = Some(anchor);
        chart.z_order = 1;
        chart
    });
    for (i, shape_z, chart_z, expected) in
        [(0, 3, 1, [255, 0, 0, 255]), (1, 1, 3, [248, 250, 252, 255])]
    {
        let Content::Sheets(ss) = &mut d.content else {
            panic!()
        };
        ss[0].shapes[0].z_order = shape_z;
        ss[0].charts[0].z_order = chart_z;
        ss[0].pictures[0].z_order = 2;
        let p = t.0.join(format!("layer-{i}.xlsx"));
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        let mut engine = TextEngine::default();
        let pages = layout::pages(&d, &mut engine).unwrap();
        let (w, _, data) = engine.raster(&pages[0], 1.);
        let offset = ((137 * w + 137) * 4) as usize;
        assert_eq!(&data[offset..offset + 4], expected);
    }
    let Content::Sheets(sheets) = &mut d.content else {
        unreachable!()
    };
    sheets[0].shapes[0].skip_print = true;
    sheets[0].pictures[0].skip_print = true;
    sheets[0].charts[0].skip_print = true;
    let path = t.0.join("skip-drawings.xlsx");
    formats::save(&mut d, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "xl/drawings/wxele-drawing0.xml";
    let mut xml = package.get(part).unwrap();
    let mut changed = 0;
    for anchor in xml.elements_mut() {
        if let Some(data) = anchor.child_mut("clientData")
            && data.attr("fPrintsWithSheet") == Some("0")
        {
            data.set("fPrintsWithSheet", " false ");
            changed += 1;
        }
    }
    assert_eq!(changed, 3);
    package.put(part, &xml);
    package.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut d.content else {
        unreachable!()
    };
    assert!(
        sheets[0].shapes[0].skip_print
            && sheets[0].pictures[0].skip_print
            && sheets[0].charts[0].skip_print
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let offset = ((137 * width + 137) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 4], &[255; 4]);
    let Content::Sheets(sheets) = &mut d.content else {
        unreachable!()
    };
    sheets[0].shapes[0].skip_print = false;
    sheets[0].pictures[0].skip_print = false;
    sheets[0].charts[0].skip_print = false;
    sheets[0].print.draft = true;
    let path = t.0.join("draft.xlsx");
    formats::save(&mut d, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].print.draft);
    assert!(
        !sheets[0].shapes[0].skip_print
            && !sheets[0].pictures[0].skip_print
            && !sheets[0].charts[0].skip_print
    );
    assert_eq!(
        (
            sheets[0].shapes.len(),
            sheets[0].pictures.len(),
            sheets[0].charts.len()
        ),
        (1, 1, 1)
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == "A"))
    );
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. } | Draw::Path { .. }))
    );
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let offset = ((137 * width + 137) * 4) as usize;
    assert_eq!(&pixels[offset..offset + 4], &[255; 4]);
}
