use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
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
            "wxele-shape-rotation-{}-{}",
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
        let _ = std::fs::remove_dir_all(p);
    }
}
fn shape() -> Shape {
    let mut s = Shape::new(
        "Rotate",
        "rtTriangle",
        DrawingAnchor::Absolute {
            x: 100.,
            y: 100.,
            width: 120.,
            height: 60.,
        },
        1,
    );
    s.stroke = None;
    s.text = vec![Paragraph {
        format: Default::default(),
        page_break_before: false,
        text: "ABC 日本語".into(),
        style: Style {
            size: 14.,
            ..Default::default()
        },
    }];
    s
}
fn book(shape: Shape) -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.range = "A1:F20".into();
    ss[0].print.fit_width = false;
    ss[0].shapes.push(shape);
    d
}
fn sm(d: &mut Document) -> &mut Shape {
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    &mut ss[0].shapes[0]
}
fn first_path(p: &Page) -> &Vec<PathCommand> {
    p.draws
        .iter()
        .find_map(|d| {
            if let Draw::Path { commands, .. } = d {
                Some(commands)
            } else {
                None
            }
        })
        .unwrap()
}
fn drawing(p: &Package) -> String {
    p.parts
        .keys()
        .find(|s| s.starts_with("xl/drawings/") && s.ends_with(".xml") && !s.contains("/_rels/"))
        .unwrap()
        .clone()
}
fn visit(e: &mut Element, f: &mut impl FnMut(&mut Element)) {
    f(e);
    for c in e.elements_mut() {
        visit(c, f);
    }
}
#[test]
fn quarter_turn_rotates_paths_text_clip_and_visual_bounds() {
    let sheet = Sheet::new("S");
    let mut s = shape();
    s.rotation = 90.;
    let mut engine = TextEngine::default();
    let (bounds, p) = layout::shape_surface(&sheet, &s, &mut engine).unwrap();
    assert_eq!(bounds, [130., 70., 60., 120.]);
    assert_eq!([p.width, p.height], [60., 120.]);
    assert!(matches!(first_path(&p)[0], PathCommand::Move([60., 0.])));
    assert!(p.draws.iter().any(|d| matches!(d, Draw::ClipPolygon(_))));
    assert!(
        p.draws
            .iter()
            .filter_map(|d| if let Draw::Glyph(g) = d {
                Some(g.rotation)
            } else {
                None
            })
            .all(|a| a == 90.)
    );
}
#[test]
fn flipping_changes_geometry_but_keeps_text_readable() {
    let sheet = Sheet::new("S");
    let mut s = shape();
    let mut engine = TextEngine::default();
    let (_, before) = layout::shape_surface(&sheet, &s, &mut engine).unwrap();
    s.flip_horizontal = true;
    s.flip_vertical = true;
    let (_, after) = layout::shape_surface(&sheet, &s, &mut engine).unwrap();
    assert_ne!(
        format!("{:?}", first_path(&before)),
        format!("{:?}", first_path(&after))
    );
    assert!(matches!(
        first_path(&after)[0],
        PathCommand::Move([120., 60.])
    ));
    let glyphs = |p: &Page| {
        p.draws
            .iter()
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some((g.unicode.clone(), g.x, g.y, g.rotation))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(glyphs(&before), glyphs(&after));
}
#[test]
fn polygon_clips_apply_to_pixels_paths_images_and_restore_nested_state() {
    let mut engine = TextEngine::default();
    let poly = [[12., 2.], [22., 12.], [12., 22.], [2., 12.]];
    let image = Arc::new(wxele::pictures::RasterImage {
        width: 1,
        height: 1,
        pixels: vec![220, 0, 0, 255],
    });
    for primitive in [
        Draw::Rect {
            x: 0.,
            y: 0.,
            w: 24.,
            h: 24.,
            color: [220, 0, 0],
        },
        Draw::Path {
            commands: vec![
                PathCommand::Move([0., 0.]),
                PathCommand::Line([24., 0.]),
                PathCommand::Line([24., 24.]),
                PathCommand::Line([0., 24.]),
                PathCommand::Close,
            ],
            fill: Some([220, 0, 0, 255]),
            stroke: None,
        },
        Draw::Image {
            rotation: 0.,
            x: 0.,
            y: 0.,
            w: 24.,
            h: 24.,
            image,
        },
        Draw::GradientRect {
            x: 0.,
            y: 0.,
            w: 24.,
            h: 24.,
            start: [220, 0, 0],
            end: [220, 0, 0],
        },
    ] {
        let p = Page {
            width: 24.,
            height: 24.,
            label: "Clip".into(),
            draws: vec![
                Draw::ClipPolygon(poly),
                primitive,
                Draw::Clip {
                    x: 0.,
                    y: 0.,
                    w: 12.,
                    h: 24.,
                },
                Draw::Rect {
                    x: 0.,
                    y: 0.,
                    w: 24.,
                    h: 24.,
                    color: [0, 0, 220],
                },
                Draw::EndClip,
                Draw::EndClip,
                Draw::Rect {
                    x: 22.,
                    y: 22.,
                    w: 2.,
                    h: 2.,
                    color: [0, 200, 0],
                },
            ],
        };
        let (w, _, px) = engine.raster(&p, 1.);
        let pixel =
            |x: usize, y: usize| &px[(y * w as usize + x) * 4..(y * w as usize + x) * 4 + 3];
        assert_eq!(pixel(12, 12), [220, 0, 0]);
        assert_eq!(pixel(10, 12), [0, 0, 220]);
        assert_eq!(pixel(0, 0), [255, 255, 255]);
        assert_eq!(pixel(23, 23), [0, 200, 0]);
    }
}
#[test]
fn rotated_shapes_roundtrip_preserve_unknown_transform_metadata_and_stay_vector_pdf() {
    let t = Temp::new();
    let path = t.0.join("rotated.xlsx");
    let mut s = shape();
    s.rotation = 45.5;
    s.flip_horizontal = true;
    let mut d = book(s);
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let part = drawing(&p);
    let mut xml = p.get(&part).unwrap();
    visit(&mut xml, &mut |e| {
        if e.local() == "xfrm" {
            e.set("xmlns:z", "urn:rotation-test");
            e.set("z:keep", "preserved");
            e.set("rot", " 21599999 ");
        }
    });
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert!((359.99..360.).contains(&sm(&mut d).rotation));
    assert!(sm(&mut d).flip_horizontal);
    sm(&mut d).flip_vertical = true;
    formats::save(&mut d, &path).unwrap();
    let mut saved = Package::read(&path).unwrap().get(&part).unwrap();
    visit(&mut saved, &mut |element| {
        if element.local() == "xfrm" {
            assert_eq!(element.attr("rot"), Some(" 21599999 "));
            assert_eq!(element.attr("flipV"), Some("1"));
        }
    });
    sm(&mut d).rotation = 132.25;
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let mut p = Package::read(&path).unwrap().get(&part).unwrap();
        let mut checked = false;
        visit(&mut p, &mut |e| {
            if e.local() == "xfrm" {
                assert_eq!(e.attr("rot"), Some("7935000"));
                assert_eq!(e.attr("flipH"), Some("1"));
                assert_eq!(e.attr("flipV"), Some("1"));
                assert_eq!(e.attr("z:keep"), Some("preserved"));
                checked = true;
            }
        });
        assert!(checked);
        d = formats::open(&path).unwrap();
        assert_eq!(sm(&mut d).rotation, 132.25);
    }
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let pdf = t.0.join("rotation.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    let bytes = std::fs::read(pdf).unwrap();
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("/Subtype /Type0"));
    assert!(raw.contains("W\n"));
    assert!(
        pages
            .iter()
            .flat_map(|p| &p.draws)
            .any(|d| matches!(d, Draw::ClipPolygon(_)))
    );
}
#[test]
fn rotated_shape_text_is_clipped_when_the_text_box_has_no_height() {
    let mut shape = shape();
    shape.rotation = 25.;
    let doc = book(shape.clone());
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let mut engine = TextEngine::default();
    let (_, page) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
    assert!(page.draws.iter().any(|draw| matches!(draw, Draw::Glyph(_))));

    shape.text_margins = [0., 20., 0., 20.];
    let (_, page) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
    assert!(
        page.draws
            .iter()
            .any(|draw| matches!(draw, Draw::Path { fill: Some(_), .. }))
    );
    assert!(!page.draws.iter().any(|draw| matches!(draw, Draw::Glyph(_))));

    // A collapsed text box must not contribute to the rotated surface bounds.
    shape.text_margins = [0., 100., 0., 20.];
    let (with_text, _) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
    shape.text.clear();
    let (without_text, _) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
    assert_eq!(with_text, without_text);
}

#[test]
fn independently_rotated_text_box_only_expands_bounds_when_visible() {
    let temp = Temp::new();
    let path = temp.0.join("text-rotation.xlsx");
    let mut original = shape();
    original.text_margins = [0.; 4];
    let mut doc = book(original);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = drawing(&package);
    let mut xml = package.get(&part).unwrap();
    visit(&mut xml, &mut |element| {
        if element.local() == "bodyPr" {
            element.set("rot", "5400000");
        }
    });
    package.put(&part, &xml);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let mut shape = sheets[0].shapes[0].clone();
    let mut engine = TextEngine::default();
    let (visible, page) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
    assert!(
        page.draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.rotation == 90.))
    );

    shape.text_margins = [0., 100., 0., 20.];
    let (collapsed, page) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
    assert!(!page.draws.iter().any(|draw| matches!(draw, Draw::Glyph(_))));
    shape.text.clear();
    let (empty, _) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
    assert_eq!(collapsed, empty);
    assert!(visible[3] > empty[3]);
}

#[test]
fn upright_shape_text_survives_rotation_and_invalid_angles_are_atomic() {
    let t = Temp::new();
    let path = t.0.join("upright.xlsx");
    let mut d = book(shape());
    formats::save(&mut d, &path).unwrap();
    let before = std::fs::read(&path).unwrap();
    sm(&mut d).rotation = f32::NAN;
    assert!(formats::save(&mut d, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let mut p = Package::read(&path).unwrap();
    let part = drawing(&p);
    let mut xml = p.get(&part).unwrap();
    visit(&mut xml, &mut |e| {
        if e.local() == "bodyPr" {
            e.set("upright", "1")
        }
    });
    p.put(&part, &xml);
    p.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &d.content else {
        panic!()
    };
    assert_eq!(ss[0].shapes.len(), 1);
    sm(&mut d).rotation = 25.;
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    let glyphs = pages
        .iter()
        .flat_map(|page| page.draws.iter())
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!glyphs.is_empty());
    assert!(glyphs.iter().all(|glyph| glyph.rotation == 0.));
    formats::save(&mut d, &path).unwrap();
    let mut xml = Package::read(&path).unwrap().get(&part).unwrap();
    let mut kept = false;
    visit(&mut xml, &mut |e| {
        if e.local() == "bodyPr" {
            kept = e.attr("upright") == Some("1")
        }
    });
    assert!(kept);
}
