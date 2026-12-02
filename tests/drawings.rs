use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    layout::{self, Draw, Page, TextEngine},
    model::*,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-drawing-{}-{}",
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
fn book(anchor: DrawingAnchor) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    for (a, input) in [("A1", "Alpha"), ("B1", "10"), ("A2", "Beta"), ("B2", "20")] {
        ss[0].cells.insert(
            a.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    ss[0].charts.push({
        let mut chart = Chart::new("CROSS", "棒", "A1:B2");
        chart.series_legend = false;
        chart.anchor = Some(anchor);
        chart
    });
    d.recalculate();
    d
}
fn marker(row: u32, column: u32) -> AnchorPoint {
    AnchorPoint {
        row,
        column,
        x_offset: 3.5,
        y_offset: 2.5,
    }
}

#[test]
fn charts_scale_large_and_tiny_values_before_converting_to_drawing_coordinates() {
    for (positive, negative) in [("1e300", "-5e299"), ("1e-300", "-5e-301")] {
        let mut d = book(DrawingAnchor::Absolute {
            x: 0.,
            y: 0.,
            width: 300.,
            height: 180.,
        });
        let Content::Sheets(ss) = &mut d.content else {
            panic!()
        };
        ss[0].cells.get_mut("B1").unwrap().input = positive.into();
        ss[0].cells.get_mut("B2").unwrap().input = negative.into();
        d.recalculate();
        let Content::Sheets(ss) = &d.content else {
            panic!()
        };
        let page = layout::chart_surface(
            &ss[0],
            &ss[0].charts[0],
            &mut TextEngine::default(),
            300.,
            180.,
        );
        let heights = page
            .draws
            .iter()
            .filter_map(|d| {
                if let Draw::Rect {
                    color: [20, 130, 120],
                    h,
                    ..
                } = d
                {
                    Some(*h)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(heights.len(), 2);
        // Automatic linear bounds now span -0.5*max .. max, using all 120 plot points.
        assert!((heights[0] - 80.).abs() < 0.001);
        assert!((heights[1] - 40.).abs() < 0.001);
        for draw in page.draws {
            match draw {
                Draw::Rect { x, y, w, h, .. } => {
                    assert!([x, y, w, h].iter().all(|v| v.is_finite()))
                }
                Draw::Line { x, y, x2, y2, .. } => {
                    assert!([x, y, x2, y2].iter().all(|v| v.is_finite()))
                }
                _ => {}
            }
        }
    }
}

#[test]
fn chart_anchors_keep_emu_coordinates_and_existing_graphic_extensions_when_moved() {
    let t = Temp::new();
    let p = t.0.join("anchors.xlsx");
    let anchor = DrawingAnchor::TwoCell {
        from: marker(3, 2),
        to: marker(18, 8),
    };
    let mut d = book(anchor.clone());
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let drawing = "xl/drawings/wxele-drawing0.xml";
    let mut xml = pkg.get(drawing).unwrap();
    let node = xml.elements_mut().next().unwrap();
    assert_eq!(node.local(), "twoCellAnchor");
    assert_eq!(
        node.child("from").unwrap().child("row").unwrap().text(),
        "2"
    );
    assert_eq!(
        node.child("from").unwrap().child("colOff").unwrap().text(),
        "44450"
    );
    node.child_mut("graphicFrame")
        .unwrap()
        .push(Element::new("xdr:extLst").with("sentinel", "retain"));
    pkg.put(drawing, &xml);
    pkg.write(&p).unwrap();
    d = formats::open(&p).unwrap();
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    assert_eq!(ss[0].charts[0].anchor, Some(anchor));
    ss[0].charts[0].anchor = Some(DrawingAnchor::OneCell {
        from: marker(5, 4),
        width: 320.,
        height: 240.,
    });
    let p2 = t.0.join("moved.xlsx");
    formats::save(&mut d, &p2).unwrap();
    let pkg = Package::read(&p2).unwrap();
    let xml = pkg.get(drawing).unwrap();
    let node = xml.elements().next().unwrap();
    assert_eq!(node.local(), "oneCellAnchor");
    assert_eq!(node.child("ext").unwrap().attr("cx"), Some("4064000"));
    assert_eq!(
        node.child("graphicFrame")
            .unwrap()
            .child("extLst")
            .unwrap()
            .attr("sentinel"),
        Some("retain")
    );
    assert_eq!(xml.elements().count(), 1);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let absolute = DrawingAnchor::Absolute {
        x: 100.,
        y: 200.,
        width: 400.,
        height: 300.,
    };
    ss[0].charts[0].anchor = Some(absolute.clone());
    let p3 = t.0.join("absolute.xlsx");
    formats::save(&mut d, &p3).unwrap();
    let d = formats::open(&p3).unwrap();
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    assert_eq!(ss[0].charts[0].anchor, Some(absolute));
    assert_eq!(ss[0].charts.len(), 1);
}

#[test]
fn two_cell_anchors_follow_resized_rows_and_columns() {
    let mut s = Sheet::new("Sheet");
    let anchor = DrawingAnchor::TwoCell {
        from: marker(2, 2),
        to: marker(4, 4),
    };
    assert_eq!(anchor.bounds(&s), Some([67.5, 22.5, 128., 40.]));
    s.widths.insert(2, 100.);
    s.heights.insert(2, 60.);
    assert_eq!(anchor.bounds(&s), Some([67.5, 22.5, 164., 80.]));
}

#[test]
fn fit_width_does_not_add_a_spurious_page_due_to_float_rounding() {
    let mut d = book(DrawingAnchor::OneCell {
        from: AnchorPoint {
            row: 2,
            column: 6,
            x_offset: 0.,
            y_offset: 0.,
        },
        width: 320.,
        height: 220.,
    });
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    for (c, w) in [(1, 160.), (2, 70.), (3, 90.), (4, 100.)] {
        ss[0].widths.insert(c, w);
    }
    ss[0].print.landscape = true;
    ss[0].print.fit_width = true;
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
}

#[test]
fn embedded_chart_crosses_pages_without_creating_a_separate_chart_page() {
    let mut d = book(DrawingAnchor::Absolute {
        x: 100.,
        y: 100.,
        width: 500.,
        height: 250.,
    });
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.range = "A1:J20".into();
    ss[0].print.fit_width = false;
    ss[0].print.row_breaks = vec![10];
    ss[0].print.column_breaks = vec![5];
    ss[0].print.grid = false;
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(pages.len(), 4);
    for p in &pages {
        assert!(p.draws.iter().any(|d| matches!(
            d,
            Draw::Rect {
                color: [248, 250, 252],
                ..
            }
        )));
        // The chart's own bounds, inside the sheet tile and the paper margins.
        let mut active_clips = Vec::new();
        for draw in &p.draws {
            match draw {
                Draw::Clip { w, h, .. } => active_clips.push((*w, *h)),
                Draw::EndClip => {
                    active_clips.pop();
                }
                Draw::Rect {
                    color: [248, 250, 252],
                    ..
                } => break,
                _ => {}
            }
        }
        assert_eq!(active_clips.len(), 3);
        assert_eq!(active_clips[2], (500., 250.));
        assert!(active_clips[0].0 > active_clips[1].0);
        assert!(active_clips[0].1 > active_clips[1].1);
        let (w, _, pixels) = engine.raster(p, 1.);
        let pixel = |x, y| &pixels[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize];
        assert_eq!(
            pixel(400, 150),
            [255, 255, 255, 255],
            "chart must not spill beyond the page's printed column tile"
        );
        assert_eq!(pixel(5, 100), [255, 255, 255, 255]);
    }
    let t = Temp::new();
    let p = t.0.join("embedded.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &p).unwrap(), 0);
    let bytes = std::fs::read(&p).unwrap();
    assert!(bytes.windows(2).any(|w| w == b"W\n"));
}

#[test]
fn drawing_bounds_extend_automatic_print_extent_but_respect_explicit_range() {
    let mut d = book(DrawingAnchor::OneCell {
        from: marker(45, 1),
        width: 300.,
        height: 180.,
    });
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert!(pages.len() > 1);
    assert!(pages.iter().any(|p| p.draws.iter().any(|d| matches!(
        d,
        Draw::Rect {
            color: [248, 250, 252],
            ..
        }
    ))));
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.range = "A1:B2".into();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(!pages[0].draws.iter().any(|d| matches!(
        d,
        Draw::Rect {
            color: [248, 250, 252],
            ..
        }
    )));
}

#[test]
fn nested_raster_clipping_is_restored_and_long_lines_are_bounded() {
    let page = Page {
        width: 50.,
        height: 50.,
        label: "clip".into(),
        draws: vec![
            Draw::Clip {
                x: 10.,
                y: 10.,
                w: 30.,
                h: 30.,
            },
            Draw::Clip {
                x: 20.,
                y: 20.,
                w: 10.,
                h: 10.,
            },
            Draw::Rect {
                x: -1000.,
                y: -1000.,
                w: 2000.,
                h: 2000.,
                color: [255, 0, 0],
            },
            Draw::EndClip,
            Draw::Line {
                x: -10000.,
                y: 35.,
                x2: 10000.,
                y2: 35.,
                width: 1.,
                color: [0, 0, 255],
            },
            Draw::EndClip,
            Draw::Rect {
                x: 1.,
                y: 1.,
                w: 2.,
                h: 2.,
                color: [0, 255, 0],
            },
        ],
    };
    let (_, _, data) = TextEngine::default().raster(&page, 1.);
    let pixel = |x: usize, y: usize| &data[(y * 50 + x) * 4..(y * 50 + x) * 4 + 4];
    assert_eq!(pixel(25, 25), [255, 0, 0, 255]);
    assert_eq!(pixel(15, 25), [255, 255, 255, 255]);
    // A one-pixel stroke centered at y=35 covers half of each adjacent row.
    for y in [34, 35] {
        let p = pixel(15, y);
        assert!((127..=128).contains(&p[0]) && p[0] == p[1]);
        assert_eq!(&p[2..], &[255, 255]);
    }
    assert_eq!(
        u16::from(pixel(15, 34)[0]) + u16::from(pixel(15, 35)[0]),
        255
    );
    assert_eq!(pixel(15, 36), [255, 255, 255, 255]);
    assert_eq!(pixel(5, 35), [255, 255, 255, 255]);
    assert_eq!(pixel(1, 1), [0, 255, 0, 255]);
}
