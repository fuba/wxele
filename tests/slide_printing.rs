use wxele::{
    formats::{self, Element, Package},
    layout::{self, Draw, Page, TextEngine},
    model::*,
    printing,
};
fn page(width: f32, height: f32) -> Page {
    Page {
        width,
        height,
        label: "slide".into(),
        draws: vec![Draw::Rect {
            x: 0.,
            y: 0.,
            w: width,
            h: height,
            color: [10, 20, 30],
        }],
    }
}
#[test]
fn actual_size_print_aligns_an_oversized_axis_and_centers_the_axis_that_fits() {
    let mut settings = PrintSettings {
        landscape: false,
        custom_paper: Some([300., 400.]),
        margin: 25.,
        slide_print_fit: false,
        ..Default::default()
    };
    let render = |settings: &PrintSettings| {
        let mut source = page(400., 200.);
        source.draws.push(Draw::OutlineHeading {
            title: "Slide".into(),
            level: 0,
            position: [0., 0.],
        });
        printing::prepare(vec![source], Kind::Presentation, settings).unwrap()
    };
    let actual = render(&settings);
    assert!(actual[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { x, y, w, h, .. } if [*x, *y, *w, *h] == [25., 100., 400., 200.]
    )));
    assert!(actual[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::OutlineHeading {
            position: [25., 100.],
            ..
        }
    )));
    let (width, _, pixels) = TextEngine::default().raster(&actual[0], 1.);
    let pixel = |x, y| {
        let i = (y * width as usize + x) * 4;
        &pixels[i..i + 3]
    };
    assert_eq!(pixel(24, 200), [255, 255, 255]);
    assert_eq!(pixel(25, 200), [10, 20, 30]);
    assert_eq!(pixel(274, 200), [10, 20, 30]);
    assert_eq!(pixel(275, 200), [255, 255, 255]);
    settings.slide_print_fit = true;
    assert!(render(&settings)[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { x, y, w, h, .. } if [*x, *y, *w, *h] == [25., 137.5, 250., 125.]
    )));
}

#[test]
fn black_white_slide_printing_thresholds_solid_colors_and_migrates_grayscale() {
    let mut old = serde_json::to_value(PrintSettings::default()).unwrap();
    old.as_object_mut().unwrap().remove("slide_print_color");
    old["slide_print_grayscale"] = true.into();
    let mut settings: PrintSettings = serde_json::from_value(old).unwrap();
    assert_eq!(settings.slide_print_color, SlidePrintColor::Grayscale);
    settings.slide_print_color = SlidePrintColor::BlackWhite;
    let mut source = page(200., 200.);
    source.draws.push(Draw::Rect {
        x: 100.,
        y: 0.,
        w: 100.,
        h: 200.,
        color: [20, 250, 20],
    });
    let pages = printing::prepare(vec![source], Kind::Presentation, &settings).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::BlackWhite))
    );
    let mut engine = TextEngine::default();
    let (width, height, pixels) = engine.raster(&pages[0], 1.);
    let pixel = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        &pixels[i..i + 3]
    };
    assert_eq!(pixel(width / 4, height / 2), [0; 3]);
    assert_eq!(pixel(width * 3 / 4, height / 2), [255; 3]);
    let path = std::env::temp_dir().join(format!("wxele-bw-slide-{}.pdf", std::process::id()));
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &path).unwrap(), 0);
    let pdf = std::fs::read(&path).unwrap();
    assert!(pdf.windows(4).any(|bytes| bytes == b"0 g\n"));
    assert!(pdf.windows(4).any(|bytes| bytes == b"1 g\n"));
    std::fs::remove_file(path).unwrap();
}
#[test]
fn rotated_slide_title_follows_the_saved_text_direction() {
    let path =
        std::env::temp_dir().join(format!("wxele-rotated-title-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "山川".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    for (direction, angle) in [("vert", 90.), ("vert270", 270.)] {
        slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .child_mut("sp")
            .unwrap()
            .child_mut("txBody")
            .unwrap()
            .child_mut("bodyPr")
            .unwrap()
            .set("vert", direction);
        package.put(part, &slide);
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let (first, second) = (glyph("山"), glyph("川"));
        assert_eq!([first.rotation, second.rotation], [angle; 2]);
        assert_eq!(first.y < second.y, angle == 90.);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn east_asian_vertical_slide_title_keeps_kinsoku_after_text_edit() {
    let path =
        std::env::temp_dir().join(format!("wxele-vertical-slide-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "山川。".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let title = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap();
    title
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap()
        .child_mut("ext")
        .unwrap()
        .set("cy", "470000");
    let body = title.child_mut("txBody").unwrap();
    let body_properties = body.child_mut("bodyPr").unwrap();
    body_properties.set("vert", "eaVert");
    body_properties.set("anchorCtr", "1");
    body_properties.set("tIns", "0");
    body_properties.set("bIns", "0");
    let paragraph = body.child_mut("p").unwrap();
    paragraph.remove("pPr");
    paragraph.children.insert(
        0,
        formats::Node::Element(Element::new("a:pPr").with("eaLnBrk", "1")),
    );
    package.put(part, &slide);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    let check = |doc: &Document, second, mark| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let glyph = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let (first, second, stop) = (glyph("山"), glyph(second), glyph(mark));
        assert!(second.x < first.x - 8.);
        assert!((second.x - stop.x).abs() < 8.);
        assert!(stop.y > second.y + 8.);
        if mark == "〻" {
            assert_eq!(stop.rotation, 0.);
        }
    };
    check(&doc, "川", "。");
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "山海〻".into();
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(part).unwrap();
    let mut properties = Vec::new();
    saved.all("pPr", &mut properties);
    assert!(properties.iter().any(|p| p.attr("eaLnBrk") == Some("1")));
    check(&formats::open(&path).unwrap(), "海", "〻");
    let mut package = Package::read(&path).unwrap();
    let mut slide = package.get(part).unwrap();
    let title = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap();
    title
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap()
        .child_mut("ext")
        .unwrap()
        .set("cy", "2540000");
    let title_y = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    package.put(part, &slide);
    package.write(&path).unwrap();
    let centered = title_y(&formats::open(&path).unwrap());
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("bodyPr")
        .unwrap()
        .set("anchorCtr", "0");
    package.put(part, &slide);
    package.write(&path).unwrap();
    let uncentered = title_y(&formats::open(&path).unwrap());
    assert!(centered > uncentered + 0.1);
    let body = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    body.child_mut("bodyPr").unwrap().set("anchorCtr", "1");
    body.child_mut("p")
        .unwrap()
        .child_mut("pPr")
        .unwrap()
        .set("algn", "r");
    package.put(part, &slide);
    package.write(&path).unwrap();
    let right_aligned = title_y(&formats::open(&path).unwrap());
    assert!((centered - right_aligned).abs() < 0.1);

    let body = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    body.child_mut("bodyPr").unwrap().set("anchorCtr", "0");
    body.child_mut("p")
        .unwrap()
        .child_mut("pPr")
        .unwrap()
        .set("algn", "dist");
    package.put(part, &slide);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "山湖。".into();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph_y = |text| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph_y("湖") - glyph_y("山") > 60.);
    assert!(glyph_y("。") - glyph_y("湖") > 60.);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_text_uses_explicit_text_box_coordinates_and_insets() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-text-position-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let title = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap();
    let transform = title.child_mut("spPr").unwrap().child_mut("xfrm").unwrap();
    let off = transform.child_mut("off").unwrap();
    off.set("x", "2540000");
    off.set("y", "1270000");
    let ext = transform.child_mut("ext").unwrap();
    ext.set("cx", "3810000");
    ext.set("cy", "1270000");
    let properties = title.child_mut("spPr").unwrap();
    properties.remove("noFill");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "6688AA"));
    properties.push(fill);
    let mut outline = Element::new("a:ln").with("w", "25400");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "112233"));
    outline.push(fill);
    let mut dash = Element::new("a:custDash");
    dash.push(Element::new("a:ds").with("d", "400000").with("sp", "300%"));
    dash.push(Element::new("a:ds").with("d", "50%").with("sp", "200000"));
    outline.push(dash);
    properties.push(outline);
    let body = title
        .child_mut("txBody")
        .unwrap()
        .child_mut("bodyPr")
        .unwrap();
    for inset in ["lIns", "tIns", "rIns", "bIns"] {
        body.set(inset, "127000");
    }
    body.set("rIns", "254000");
    body.set("horzOverflow", "clip");
    body.set("vertOverflow", "clip");
    let mut highlight = Element::new("a:highlight");
    let mut highlight_color = Element::new("a:srgbClr").with("val", "FFFF00");
    highlight_color.push(Element::new("a:alpha").with("val", "80000"));
    highlight_color.push(Element::new("a:alphaMod").with("val", "50000"));
    highlight_color.push(Element::new("a:alphaOff").with("val", "10000"));
    highlight.push(highlight_color);
    title
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("r")
        .unwrap()
        .child_mut("rPr")
        .unwrap()
        .push(highlight);
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Clip { x, y, w, h } if [*x,*y,*w,*h] == [210.,110.,270.,80.]
    )));
    let first = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert!(first.x >= 210. && first.y >= 110.);
    let body = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    body.child_mut("bodyPr").unwrap().set("anchor", "b");
    let paragraph = body.child_mut("p").unwrap();
    let alignment = paragraph.new_child("pPr").with("algn", "ctr");
    paragraph
        .children
        .insert(0, wxele::formats::Node::Element(alignment));
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let aligned = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let moved = aligned[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert!(moved.x > first.x + 50.);
    assert!(moved.y > first.y + 20. && moved.y <= 190.);

    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap()
        .set("rot", "5400000");
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let rotated = layout::pages(&doc, &mut engine).unwrap();
    assert!(matches!(&rotated[0].draws[1], Draw::Path {
        commands, fill: Some([102, 136, 170, 255]), stroke: Some(stroke)
    } if matches!(commands.first(), Some(PathCommand::Move([400., 0.])))
        && stroke.width == 2. && stroke.color == [17, 34, 51, 255] && stroke.dash == [8., 6., 1., 4.]));
    assert!(rotated[0].draws.iter().any(|draw| matches!(draw,
        Draw::ClipPolygon(points) if *points == [[390., 10.], [390., 280.], [310., 280.], [310., 10.]]
    )));
    let glyph = rotated[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert!((glyph.x - (500. - moved.y)).abs() < 0.01);
    assert!((glyph.y - (moved.x - 200.)).abs() < 0.01);
    assert_eq!(glyph.rotation, 90.);
    let (index, commands) = rotated[0]
        .draws
        .iter()
        .enumerate()
        .find_map(|(index, draw)| match draw {
            Draw::Path {
                commands,
                fill: Some([255, 255, 0, 128]),
                ..
            } => Some((index, commands)),
            _ => None,
        })
        .unwrap();
    assert!(
        !rotated[0].draws[..index]
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );
    let [PathCommand::Move([x1, y1]), PathCommand::Line([x2, y2]), ..] = commands.as_slice() else {
        panic!("expected a highlight rectangle")
    };
    assert_eq!(x1, x2);
    assert!(y2 > y1);
    assert!(
        engine
            .raster(&rotated[0], 1.)
            .2
            .chunks_exact(4)
            .any(|pixel| (178..=180).contains(&pixel[0])
                && (195..=197).contains(&pixel[1])
                && (84..=86).contains(&pixel[2]))
    );
    let pdf = path.with_extension("pdf");
    wxele::pdf::export(&rotated, &mut engine, &pdf).unwrap();
    assert!(
        std::fs::read(&pdf)
            .unwrap()
            .windows(b"/ca 0.5".len())
            .any(|bytes| bytes == b"/ca 0.5")
    );
    std::fs::remove_file(&pdf).unwrap();
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("bodyPr")
        .unwrap()
        .set("rot", "-5400000");
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let counter_rotated = layout::pages(&doc, &mut engine).unwrap();
    assert!(counter_rotated[0].draws.iter().any(|draw| matches!(draw,
        Draw::Clip { x, y, w, h } if [*x,*y,*w,*h] == [210.,110.,270.,80.]
    )));
    let glyph = counter_rotated[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert_eq!([glyph.x, glyph.y, glyph.rotation], [moved.x, moved.y, 0.]);
    let tree = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap();
    let index = tree
        .children
        .iter()
        .position(|node| {
            matches!(node,
                wxele::formats::Node::Element(e) if e.local() == "sp"
            )
        })
        .unwrap();
    let title = tree.children.remove(index);
    let mut group = Element::new("p:grpSp");
    let mut properties = Element::new("p:grpSpPr");
    let mut transform = Element::new("a:xfrm").with("rot", "5400000");
    transform.push(
        Element::new("a:off")
            .with("x", "635000")
            .with("y", "381000"),
    );
    transform.push(
        Element::new("a:ext")
            .with("cx", "5080000")
            .with("cy", "3810000"),
    );
    transform.push(
        Element::new("a:chOff")
            .with("x", "2540000")
            .with("y", "1270000"),
    );
    transform.push(
        Element::new("a:chExt")
            .with("cx", "2540000")
            .with("cy", "1905000"),
    );
    properties.push(transform);
    group.push(properties);
    group.children.push(title);
    tree.children
        .insert(index, wxele::formats::Node::Element(group));
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let grouped = layout::pages(&doc, &mut engine).unwrap();
    assert!(grouped[0].draws.iter().any(|draw| matches!(draw,
        Draw::ClipPolygon(points) if *points == [[380., 0.], [380., 540.], [220., 540.], [220., 0.]]
    )));
    let glyph = grouped[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert!((glyph.x - (600. - 2. * moved.y)).abs() < 0.01);
    assert!((glyph.y - (2. * moved.x - 420.)).abs() < 0.01);
    assert_eq!([glyph.size, glyph.rotation], [2. * moved.size, 90.]);
    wxele::pdf::export(&grouped, &mut engine, &pdf).unwrap();
    std::fs::remove_file(pdf).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_paragraph_spacing_respects_style_precedence_and_text_box_edges() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-spacing-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    fn title_body(slide: &mut Element) -> &mut Element {
        slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .child_mut("sp")
            .unwrap()
            .child_mut("txBody")
            .unwrap()
    }
    let before = |unit, value| {
        let mut before = Element::new("a:spcBef");
        before.push(Element::new(unit).with("val", value));
        before
    };
    let body = title_body(&mut slide);
    let style = body.child_mut("lstStyle").unwrap();
    let fill = |rgb| {
        let mut fill = Element::new("a:solidFill");
        fill.push(Element::new("a:srgbClr").with("val", rgb));
        fill
    };
    for (name, points, rgb) in [
        ("a:defPPr", "600", "FF0000"),
        ("a:lvl2pPr", "1200", "0000FF"),
    ] {
        let mut props = Element::new(name);
        props.push(before("a:spcPts", points));
        let mut run_defaults = Element::new("a:defRPr");
        run_defaults.push(fill(rgb));
        props.push(run_defaults);
        style.push(props);
    }
    body.child_mut("p")
        .unwrap()
        .children
        .insert(0, wxele::formats::Node::Element(Element::new("a:pPr")));
    let mut engine = TextEngine::default();
    let mut baseline = None;
    for (edges, level, direct, expected, color) in [
        ("0", "1", Some(("a:spcPts", "1800")), 0., [0, 255, 0]),
        ("1", "0", None, 6., [255, 0, 0]),
        ("1", "1", None, 12., [0, 0, 255]),
        ("1", "1", Some(("a:spcPts", "1800")), 18., [0, 255, 0]),
        ("1", "1", Some(("a:spcPct", "50000")), 16., [0, 255, 0]),
        ("1", "1", Some(("a:spcPts", "0")), 0., [255, 255, 0]),
    ] {
        let body = title_body(&mut slide);
        body.child_mut("bodyPr")
            .unwrap()
            .set("spcFirstLastPara", edges);
        let paragraph = body.child_mut("p").unwrap();
        let props = paragraph.child_mut("pPr").unwrap();
        props.set("lvl", level);
        props.children.clear();
        if let Some((unit, value)) = direct {
            props.push(before(unit, value));
            let mut run_defaults = Element::new("a:defRPr");
            run_defaults.push(fill("00FF00"));
            props.push(run_defaults);
        }
        if direct == Some(("a:spcPts", "0")) {
            paragraph
                .child_mut("r")
                .unwrap()
                .child_mut("rPr")
                .unwrap()
                .push(fill("FFFF00"));
        }
        package.put(part, &slide);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let glyph = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph),
                _ => None,
            })
            .unwrap();
        assert!((glyph.y - *baseline.get_or_insert(glyph.y) - expected).abs() < 0.01);
        assert_eq!(glyph.color, color);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_placeholder_geometry_and_body_properties_follow_inheritance() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-placeholder-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let layout_part = "ppt/slideLayouts/wxeleBlankLayout.xml";
    let master_part = "ppt/slideMasters/wxeleBlankMaster.xml";
    let mut slide = package.get(part).unwrap();
    let mut layout = package.get(layout_part).unwrap();
    let mut master = package.get(master_part).unwrap();
    fn tree(root: &mut Element) -> &mut Element {
        root.child_mut("cSld").unwrap().child_mut("spTree").unwrap()
    }
    fn mark(shape: &mut Element, kind: &str, index: &str, x: &str) {
        let nonvisual = shape
            .child_mut("nvSpPr")
            .unwrap()
            .child_mut("nvPr")
            .unwrap();
        nonvisual.remove("ph");
        nonvisual.push(Element::new("p:ph").with("type", kind).with("idx", index));
        shape
            .child_mut("spPr")
            .unwrap()
            .child_mut("xfrm")
            .unwrap()
            .child_mut("off")
            .unwrap()
            .set("x", x);
    }
    fn body_properties(shape: &mut Element) -> &mut Element {
        shape
            .child_mut("txBody")
            .unwrap()
            .child_mut("bodyPr")
            .unwrap()
    }
    let shape = tree(&mut slide).child_mut("sp").unwrap();
    mark(shape, "ctrTitle", "7", "1270000");
    let mut layout_shape = shape.clone();
    mark(&mut layout_shape, "ctrTitle", "7", "2540000");
    let mut master_shape = shape.clone();
    mark(&mut master_shape, "title", "9", "3810000");
    body_properties(shape).set("lIns", "0");
    body_properties(shape).set("anchor", "t");
    body_properties(&mut layout_shape).set("lIns", "127000");
    body_properties(&mut master_shape).set("lIns", "254000");
    body_properties(&mut master_shape).set("anchor", "b");
    for (shape, size) in [(&mut layout_shape, "3000"), (&mut master_shape, "2800")] {
        let mut level = Element::new("a:lvl1pPr");
        level.push(Element::new("a:defRPr").with("sz", size));
        shape
            .child_mut("txBody")
            .unwrap()
            .child_mut("lstStyle")
            .unwrap()
            .push(level);
    }
    tree(&mut layout).push(layout_shape);
    tree(&mut master).push(master_shape);
    package.put(master_part, &master);
    let mut engine = TextEngine::default();
    let mut top = None;
    for (x, size) in [(100., 32.), (210., 30.), (320., 28.)] {
        package.put(part, &slide);
        package.put(layout_part, &layout);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let glyph = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph),
                _ => None,
            })
            .unwrap();
        assert!((glyph.x - x).abs() < 0.1, "{}", glyph.x);
        assert_eq!(glyph.size, size);
        if let Some(top) = top {
            assert!(glyph.y > top + 5., "{}", glyph.y);
        } else {
            top = Some(glyph.y);
        }
        let source = if x < 200. { &mut slide } else { &mut layout };
        let shape = tree(source).child_mut("sp").unwrap();
        shape.child_mut("spPr").unwrap().remove("xfrm");
        body_properties(shape).remove_attribute("lIns");
        body_properties(shape).remove_attribute("anchor");
        let body = shape.child_mut("txBody").unwrap();
        if x < 200. {
            body.child_mut("p")
                .unwrap()
                .child_mut("r")
                .unwrap()
                .child_mut("rPr")
                .unwrap()
                .remove_attribute("sz");
        } else {
            body.remove("lstStyle");
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_text_inherits_master_style_by_placeholder_type() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-master-text-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let master_part = "ppt/slideMasters/wxeleBlankMaster.xml";
    let mut master = package.get(master_part).unwrap();
    let styles = master.child_mut("txStyles").unwrap();
    for (name, size) in [
        ("otherStyle", "2900"),
        ("titleStyle", "4300"),
        ("bodyStyle", "2400"),
    ] {
        let mut level = Element::new("a:lvl1pPr");
        let mut defaults = Element::new("a:defRPr").with("sz", size);
        if name == "bodyStyle" {
            defaults.set("u", "dbl");
            defaults.set("strike", "dblStrike");
            let mut underline = Element::new("a:uFill");
            let mut fill = Element::new("a:solidFill");
            fill.push(Element::new("a:srgbClr").with("val", "FF00AA"));
            underline.push(fill);
            defaults.push(underline);
        }
        level.push(defaults);
        styles.child_mut(name).unwrap().push(level);
    }
    package.put(master_part, &master);
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let presentation_part = "ppt/presentation.xml";
    let mut presentation = package.get(presentation_part).unwrap();
    let mut defaults = Element::new("p:defaultTextStyle");
    for (name, size) in [("a:defPPr", "1700"), ("a:lvl2pPr", "1900")] {
        let mut props = Element::new(name);
        props.push(Element::new("a:defRPr").with("sz", size));
        defaults.push(props);
    }
    presentation.push(defaults);
    package.put(presentation_part, &presentation);
    let mut engine = TextEngine::default();
    for (placeholder, level, direct, expected) in [
        (None, "0", None, 29.),
        (Some("title"), "0", None, 43.),
        (Some("body"), "0", None, 24.),
        (Some("obj"), "0", None, 24.),
        (Some("body"), "0", Some("3600"), 36.),
        (Some("body"), "1", None, 19.),
        (Some("body"), "2", None, 17.),
    ] {
        let shape = slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .child_mut("sp")
            .unwrap();
        let props = shape
            .child_mut("nvSpPr")
            .unwrap()
            .child_mut("nvPr")
            .unwrap();
        props.remove("ph");
        if let Some(kind) = placeholder {
            props.push(Element::new("p:ph").with("type", kind));
        }
        let paragraph = shape.child_mut("txBody").unwrap().child_mut("p").unwrap();
        paragraph.remove("pPr");
        paragraph.children.insert(
            0,
            wxele::formats::Node::Element(Element::new("a:pPr").with("lvl", level)),
        );
        let run = paragraph.child_mut("r").unwrap().child_mut("rPr").unwrap();
        run.remove_attribute("sz");
        run.remove("uFillTx");
        if placeholder == Some("obj") {
            run.push(Element::new("a:uFillTx"));
        }
        if let Some(size) = direct {
            run.set("sz", size);
            run.set("u", "none");
            run.set("strike", "noStrike");
        }
        package.put(part, &slide);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let glyph = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph),
                _ => None,
            })
            .unwrap();
        assert_eq!(glyph.size, expected);
        let lines: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        if expected == 24. {
            let underline = if placeholder == Some("obj") {
                glyph.color
            } else {
                [255, 0, 170]
            };
            assert_eq!(lines, [underline, underline, glyph.color, glyph.color]);
        } else {
            assert!(lines.is_empty());
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_superscript_and_subscript_apply_inherited_and_direct_baselines() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-baseline-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].title = "AAA".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let paragraph = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap();
    paragraph.children.clear();
    let mut defaults = Element::new("a:pPr");
    defaults.push(
        Element::new("a:defRPr")
            .with("baseline", "30000")
            .with("sz", "3000"),
    );
    paragraph.push(defaults);
    for baseline in [None, Some("-25000"), Some("0")] {
        let mut run = Element::new("a:r");
        if let Some(baseline) = baseline {
            run.push(Element::new("a:rPr").with("baseline", baseline));
        }
        run.push(Element::value("a:t", "A"));
        paragraph.push(run);
    }
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "A" => Some(glyph),
            _ => None,
        })
        .collect();
    let [sup, sub, normal] = glyphs.as_slice() else {
        panic!("expected three glyphs")
    };
    assert_eq!(normal.size, 30.);
    assert!((sup.size - 17.4).abs() < 0.01 && (sub.size - 17.4).abs() < 0.01);
    assert!((normal.y - sup.y - 9.).abs() < 0.01);
    assert!((sub.y - normal.y - 7.5).abs() < 0.01);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn outline_keeps_a_soft_break_inside_an_inherited_bullet() {
    let path = std::env::temp_dir().join(format!(
        "wxele-outline-soft-break-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!();
    };
    slides[0].title = "見出し".into();
    slides[0].body = "語甲\n終".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let body = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .elements_mut()
        .filter(|element| element.local() == "sp")
        .nth(1)
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    let mut level = Element::new("a:lvl3pPr");
    level.push(Element::new("a:buChar").with("char", "◆"));
    body.child_mut("lstStyle").unwrap().push(level);
    let paragraph = body.child_mut("p").unwrap();
    paragraph.children.insert(
        0,
        wxele::formats::Node::Element(Element::new("a:pPr").with("lvl", "2")),
    );
    let mut run = Element::new("a:r");
    let mut text = Element::new("a:t");
    text.children
        .push(wxele::formats::Node::Text("語乙".into()));
    run.push(text);
    let insertion = paragraph
        .children
        .iter()
        .position(|node| matches!(node, wxele::formats::Node::Element(child) if child.local() == "endParaRPr"))
        .unwrap_or(paragraph.children.len());
    paragraph.children.insert(
        insertion,
        wxele::formats::Node::Element(Element::new("a:br")),
    );
    paragraph
        .children
        .insert(insertion + 1, wxele::formats::Node::Element(run));
    package.put(part, &slide);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    doc.print.slide_handout = wxele::slides::Handout::Outline;
    let pages = layout::print_pages_for(
        &doc,
        &mut TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    let glyphs = |text| {
        pages[0]
            .draws
            .iter()
            .filter_map(move |draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let marker = glyphs("◆");
    assert_eq!(marker.len(), 1);
    let word = glyphs("語");
    assert_eq!(word.len(), 2);
    let next = glyphs("終")[0];
    assert!(word[0].y < word[1].y && word[1].y < next.y);
    assert_eq!(word[0].x, word[1].x);
    assert!(marker[0].x > next.x);
}

#[test]
fn slide_character_bullets_follow_hanging_indent_and_explicit_none() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-bullets-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let shape = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap();
    let body = shape.child_mut("txBody").unwrap();
    let mut list = Element::new("a:lvl1pPr")
        .with("marL", "508000")
        .with("indent", "-254000");
    let mut color = Element::new("a:buClr");
    color.push(Element::new("a:srgbClr").with("val", "CC2200"));
    list.push(color);
    list.push(Element::new("a:buSzPct").with("val", "50000"));
    list.push(Element::new("a:buChar").with("char", "*"));
    body.child_mut("lstStyle").unwrap().push(list);
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let mut glyphs = pages[0].draws.iter().filter_map(|draw| match draw {
        Draw::Glyph(glyph) => Some(glyph),
        _ => None,
    });
    let marker = glyphs.next().unwrap();
    let body_glyph = glyphs.next().unwrap();
    assert_eq!(marker.unicode, "*");
    assert_eq!(marker.color, [204, 34, 0]);
    assert_eq!(marker.size, body_glyph.size * 0.5);
    assert!((body_glyph.x - marker.x - 20.).abs() < 0.1);
    assert!((body_glyph.y - marker.y).abs() < 0.01);
    let paragraph = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap();
    let mut direct = Element::new("a:pPr");
    direct.push(Element::new("a:buClrTx"));
    direct.push(Element::new("a:buSzPts").with("val", "1200"));
    paragraph
        .children
        .insert(0, wxele::formats::Node::Element(direct));
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let glyphs: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .take(2)
        .collect();
    assert_eq!(glyphs[0].unicode, "*");
    assert_eq!(glyphs[0].size, 12.);
    assert_eq!(glyphs[0].color, glyphs[1].color);
    let props = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("pPr")
        .unwrap();
    props.push(Element::new("a:buNone"));
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == "*"))
    );
    let mut png = std::io::Cursor::new(Vec::new());
    let mut image = image::RgbaImage::from_pixel(2, 1, image::Rgba([20, 40, 60, 255]));
    image.put_pixel(1, 0, image::Rgba([200, 40, 60, 255]));
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    package
        .parts
        .insert("ppt/media/bullet.png".into(), png.into_inner());
    let rel_part = "ppt/slides/_rels/wxele-slide1.xml.rels";
    let mut rels = package.get(rel_part).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdPictureBullet")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            )
            .with("Target", "../media/bullet.png"),
    );
    package.put(rel_part, &rels);
    let shape = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap();
    shape
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap()
        .set("rot", "5400000");
    let props = shape
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("pPr")
        .unwrap();
    props.remove("buNone");
    let mut bullet = Element::new("a:buBlip");
    bullet.push(Element::new("a:blip").with("r:embed", "rIdPictureBullet"));
    props.push(bullet);
    let body = shape.child_mut("txBody").unwrap();
    let mut gray_bullet = body.child("p").unwrap().clone();
    let blip = gray_bullet
        .child_mut("pPr")
        .unwrap()
        .child_mut("buBlip")
        .unwrap()
        .child_mut("blip")
        .unwrap();
    blip.push(Element::new("a:grayscl"));
    blip.push(Element::new("a:alphaModFix").with("amt", "50000"));
    body.push(gray_bullet);
    let mut picture = Element::new("p:pic");
    let mut fill = Element::new("p:blipFill");
    fill.push(Element::new("a:blip").with("r:embed", "rIdPictureBullet"));
    fill.push(Element::new("a:srcRect").with("l", " 50% "));
    picture.push(fill);
    let mut picture_props = Element::new("p:spPr");
    let mut transform = Element::new("a:xfrm").with("rot", " -16200000 ");
    transform.push(
        Element::new("a:off")
            .with("x", "1270000")
            .with("y", "2540000"),
    );
    transform.push(
        Element::new("a:ext")
            .with("cx", "762000")
            .with("cy", "381000"),
    );
    picture_props.push(transform);
    picture.push(picture_props);
    let mut effected = picture.clone();
    let blip = effected
        .child_mut("blipFill")
        .unwrap()
        .child_mut("blip")
        .unwrap();
    blip.push(Element::new("a:grayscl"));
    blip.push(Element::new("a:alphaModFix").with("amt", "50000"));
    effected
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap()
        .child_mut("off")
        .unwrap()
        .set("x", "2540000");
    let mut bilevel = effected.clone();
    let blip = bilevel
        .child_mut("blipFill")
        .unwrap()
        .child_mut("blip")
        .unwrap();
    blip.push(Element::new("a:biLevel").with("thresh", "20000"));
    let mut change = Element::new("a:clrChange").with("useA", "0");
    let mut from = Element::new("a:clrFrom");
    from.push(Element::new("a:srgbClr").with("val", "FFFFFF"));
    let mut to = Element::new("a:clrTo");
    to.push(Element::new("a:schemeClr").with("val", "bg1"));
    change.push(from);
    change.push(to);
    blip.push(change);
    let map = slide.child_mut("clrMapOvr").unwrap();
    map.children.clear();
    map.push(Element::new("a:overrideClrMapping").with("bg1", "accent2"));
    bilevel
        .child_mut("spPr")
        .unwrap()
        .child_mut("xfrm")
        .unwrap()
        .child_mut("off")
        .unwrap()
        .set("x", "3810000");
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .push(picture);
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .push(effected);
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .push(bilevel);
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    assert_eq!(
        saved.parts["ppt/media/bullet.png"],
        package.parts["ppt/media/bullet.png"]
    );
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image {
        w, h, rotation, image, ..
    } if *w == 24. && *h == 12. && *rotation == 90. && image.pixels[..4] == [20, 40, 60, 255]))
    );
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Image { w, h, rotation, image, .. }
            if [*w, *h, *rotation] == [24., 12., 90.]
                && matches!(&image.pixels[..4], [r, g, b, 128] if r == g && g == b)
    )));
    let (index, _) = pages[0].draws.iter().enumerate().find(|(_, draw)| matches!(draw,
        Draw::Image { x, y, w, h, rotation, image } if [*x, *y, *w, *h, *rotation] == [100., 200., 60., 30., 90.] && image.width == 1 && image.pixels == [200, 40, 60, 255]
    )).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Image { x, y, w, h, rotation, image }
            if [*x, *y, *w, *h, *rotation] == [200., 200., 60., 30., 90.]
                && matches!(image.pixels.as_slice(), [r, g, b, 128] if r == g && g == b && *r < 255)
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Image { x, y, w, h, rotation, image }
            if [*x, *y, *w, *h, *rotation] == [300., 200., 60., 30., 90.]
                && image.pixels == [67, 133, 190, 128]
    )));
    let mut recolored = saved;
    let mut alternate = recolored.get(part).unwrap();
    alternate
        .child_mut("clrMapOvr")
        .unwrap()
        .child_mut("overrideClrMapping")
        .unwrap()
        .set("bg1", "accent1");
    recolored.put(part, &alternate);
    let alternate_path = path.with_extension("alternate.pptx");
    recolored.write(&alternate_path).unwrap();
    let alternate = formats::open(&alternate_path).unwrap();
    let alternate_pages = layout::pages(&alternate, &mut engine).unwrap();
    assert!(alternate_pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Image { x, image, .. } if *x == 300. && image.pixels == [18, 125, 109, 128]
    )));
    std::fs::remove_file(alternate_path).unwrap();
    assert!(
        pages[0].draws[..index]
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );
    let pdf = path.with_extension("pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    std::fs::remove_file(pdf).unwrap();
    let layout_part = "ppt/slideLayouts/wxeleBlankLayout.xml";
    let mut layout = package.get(layout_part).unwrap();
    let mut master = package
        .get("ppt/slideMasters/wxeleBlankMaster.xml")
        .unwrap();
    let picture = slide
        .child("cSld")
        .unwrap()
        .child("spTree")
        .unwrap()
        .child("pic")
        .unwrap();
    for (root, rel_part, id, x) in [
        (
            &mut master,
            "ppt/slideMasters/_rels/wxeleBlankMaster.xml.rels",
            "rIdMasterLogo",
            "2540000",
        ),
        (
            &mut layout,
            "ppt/slideLayouts/_rels/wxeleBlankLayout.xml.rels",
            "rIdLayoutLogo",
            "3810000",
        ),
    ] {
        let mut logo = picture.clone();
        logo.child_mut("blipFill")
            .unwrap()
            .child_mut("blip")
            .unwrap()
            .set("r:embed", id);
        logo.child_mut("spPr")
            .unwrap()
            .child_mut("xfrm")
            .unwrap()
            .child_mut("off")
            .unwrap()
            .set("x", x);
        let mut properties = logo.child("spPr").unwrap().clone();
        properties.push(Element::new("a:prstGeom").with("prst", "rect"));
        let mut fill = Element::new("a:solidFill");
        fill.push(Element::new("a:srgbClr").with("val", "13579B"));
        properties.push(fill);
        let mut decoration = Element::new("p:sp");
        decoration.push(properties);
        let mut body = Element::new("p:txBody");
        body.push(Element::new("a:bodyPr"));
        let mut paragraph = Element::new("a:p");
        let mut run = Element::new("a:r");
        run.push(Element::new("a:rPr").with("sz", "1800"));
        run.push(Element::value(
            "a:t",
            if id == "rIdMasterLogo" { "M" } else { "L" },
        ));
        paragraph.push(run);
        body.push(paragraph);
        decoration.push(body);
        let mut placeholder = decoration.clone();
        let mut nonvisual = Element::new("p:nvSpPr");
        let mut nv = Element::new("p:nvPr");
        nv.push(Element::new("p:ph").with("type", "body"));
        nonvisual.push(nv);
        placeholder
            .children
            .insert(0, wxele::formats::Node::Element(nonvisual));
        let tree = root.child_mut("cSld").unwrap().child_mut("spTree").unwrap();
        tree.push(decoration);
        tree.push(logo);
        tree.push(placeholder);
        let mut rels = package.get(rel_part).unwrap();
        rels.push(
            rels.new_child("Relationship")
                .with("Id", id)
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
                )
                .with("Target", "../media/bullet.png"),
        );
        package.put(rel_part, &rels);
    }
    package.put("ppt/slideMasters/wxeleBlankMaster.xml", &master);
    for (slide_visible, master_visible, expected) in [
        ("1", "1", &[-200., -201., 200., -300., -301., 300.][..]),
        ("1", "0", &[-300., -301., 300.][..]),
        ("0", "1", &[][..]),
    ] {
        slide.set("showMasterSp", slide_visible);
        layout.set("showMasterSp", master_visible);
        package.put(part, &slide);
        package.put(layout_part, &layout);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let inherited: Vec<_> = pages[0]
            .draws
            .iter()
            .take_while(|draw| !matches!(draw, Draw::Glyph(glyph) if !matches!(glyph.unicode.as_str(), "M" | "L")))
            .filter_map(|draw| match draw {
                Draw::Image { x, w, .. } if *w == 60. => Some(*x),
                Draw::Glyph(glyph) if glyph.size == 18. => match glyph.unicode.as_str() {
                    "M" => Some(-201.),
                    "L" => Some(-301.),
                    _ => None,
                },
                Draw::Path {
                    fill: Some([19, 87, 155, 255]),
                    commands,
                    ..
                } => match commands.first() {
                    Some(PathCommand::Move([x, _])) => Some(45. - x),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(inherited, expected);
    }
    let mut bg = Element::new("p:bg");
    let mut props = Element::new("p:bgPr");
    let mut fill = Element::new("a:blipFill");
    fill.push(Element::new("a:blip").with("r:embed", "rIdMasterLogo"));
    fill.push(Element::new("a:srcRect").with("l", "50000"));
    let mut stretch = Element::new("a:stretch");
    stretch.push(Element::new("a:fillRect").with("l", "10000"));
    fill.push(stretch);
    props.push(fill);
    bg.push(props);
    master
        .child_mut("cSld")
        .unwrap()
        .children
        .insert(0, wxele::formats::Node::Element(bg));
    package.put("ppt/slideMasters/wxeleBlankMaster.xml", &master);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(matches!(&pages[0].draws[1], Draw::Image {
        x, y, w, h, image, ..
    } if [*x, *y, *w, *h] == [72., 0., 648., 405.] && image.width == 1));
    let (w, _, pixels) = engine.raster(&pages[0], 1.);
    let sample = |x| ((350 * w + x) * 4) as usize;
    assert_eq!(&pixels[sample(20)..sample(20) + 3], &[255, 255, 255]);
    assert_eq!(&pixels[sample(400)..sample(400) + 3], &[200, 40, 60]);
    let pdf = path.with_extension("pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    std::fs::remove_file(&pdf).unwrap();
    let fill = master
        .child_mut("cSld")
        .unwrap()
        .child_mut("bg")
        .unwrap()
        .child_mut("bgPr")
        .unwrap()
        .child_mut("blipFill")
        .unwrap();
    fill.remove("srcRect");
    fill.remove("stretch");
    fill.set("dpi", "72");
    fill.push(
        Element::new("a:tile")
            .with("sx", "1000000")
            .with("sy", "1000000")
            .with("tx", "63500")
            .with("algn", "tl")
            .with("flip", "x"),
    );
    package.put("ppt/slideMasters/wxeleBlankMaster.xml", &master);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Image {
            x: 5.,
            y: 0.,
            w: 20.,
            h: 10.,
            ..
        }
    )));
    let (_, _, pixels) = engine.raster(&pages[0], 1.);
    assert_eq!(&pixels[sample(6)..sample(6) + 3], &[20, 40, 60]);
    assert_eq!(&pixels[sample(26)..sample(26) + 3], &[200, 40, 60]);
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    std::fs::remove_file(pdf).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_numbered_bullets_continue_and_restart_by_level() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-numbering-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].title = "見出し".into();
    slides[0].body = "甲\n乙\n丙\n丁\n戊\n己\n庚\n辛".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let tree = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap();
    let body = tree
        .elements_mut()
        .filter(|e| e.local() == "sp")
        .nth(1)
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    let list = body.child_mut("lstStyle").unwrap();
    for (level, scheme, start) in [
        ("a:lvl1pPr", "arabicPeriod", "3"),
        ("a:lvl2pPr", "alphaLcParenBoth", "27"),
    ] {
        let mut props = Element::new(level);
        props.push(
            Element::new("a:buAutoNum")
                .with("type", scheme)
                .with("startAt", start),
        );
        list.push(props);
    }
    for (index, paragraph) in body.elements_mut().filter(|e| e.local() == "p").enumerate() {
        let level = if matches!(index, 1 | 2 | 4) { "1" } else { "0" };
        let mut props = Element::new("a:pPr").with("lvl", level);
        if index == 5 {
            props.push(Element::new("a:buNone"));
        }
        if index == 7 {
            props.push(
                Element::new("a:buAutoNum")
                    .with("type", "ea1JpnChsDbPeriod")
                    .with("startAt", "11"),
            );
        }
        paragraph
            .children
            .insert(0, wxele::formats::Node::Element(props));
    }
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let markers: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph)
                if glyph.unicode.is_ascii()
                    || matches!(glyph.unicode.as_str(), "十" | "一" | "．") =>
            {
                Some(glyph.unicode.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(markers, "3.(aa)(bb)4.(aa)3.十一．");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_justification_stretches_wrapped_lines_but_leaves_final_line_natural() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-justify-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].title = "AA BB CC DD EE".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let title = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap();
    let transform = title.child_mut("spPr").unwrap().child_mut("xfrm").unwrap();
    transform.child_mut("off").unwrap().set("x", "1270000");
    transform.child_mut("ext").unwrap().set("cx", "1524000");
    let body = title.child_mut("txBody").unwrap();
    let body_props = body.child_mut("bodyPr").unwrap();
    body_props.set("lIns", "0");
    body_props.set("rIns", "0");
    let props = Element::new("a:pPr").with("algn", "just");
    body.child_mut("p")
        .unwrap()
        .children
        .insert(0, wxele::formats::Node::Element(props));
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "A" | "B" | "C" | "D" | "E") => {
                Some(glyph)
            }
            _ => None,
        })
        .collect();
    let first = glyphs.first().unwrap();
    let last = glyphs.last().unwrap();
    let edge = |y: f32| {
        glyphs
            .iter()
            .filter(|glyph| (glyph.y - y).abs() < 0.01)
            .map(|glyph| glyph.x + glyph.advance)
            .fold(0., f32::max)
    };
    assert!(last.y > first.y);
    assert!((edge(first.y) - 220.).abs() < 1., "{}", edge(first.y));
    assert!(edge(last.y) < 200., "{}", edge(last.y));
    let text = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("r")
        .unwrap()
        .child_mut("t")
        .unwrap();
    text.children = vec![wxele::formats::Node::Text("甲乙丙丁戊".into())];
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph)
                if !glyph.unicode.is_empty() && "甲乙丙丁戊".contains(&glyph.unicode) =>
            {
                Some(glyph)
            }
            _ => None,
        })
        .collect();
    assert_eq!(glyphs.len(), 5);
    let edge = |y: f32| {
        glyphs
            .iter()
            .filter(|glyph| (glyph.y - y).abs() < 0.01)
            .map(|glyph| glyph.x + glyph.advance)
            .fold(0., f32::max)
    };
    assert!(
        (edge(glyphs[0].y) - 220.).abs() < 1.,
        "{}",
        edge(glyphs[0].y)
    );
    assert!(edge(glyphs[4].y) < 210., "{}", edge(glyphs[4].y));
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("pPr")
        .unwrap()
        .set("algn", "dist");
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let final_glyph = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "戊" => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert!((final_glyph.x + final_glyph.advance - 220.).abs() < 1.);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_text_overflow_uses_independent_axes() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-overflow-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].title = "ABCDEFGHIJKLMN".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let title = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap();
    let transform = title.child_mut("spPr").unwrap().child_mut("xfrm").unwrap();
    transform.child_mut("off").unwrap().set("x", "1270000");
    transform.child_mut("off").unwrap().set("y", "1270000");
    transform.child_mut("ext").unwrap().set("cx", "635000");
    transform.child_mut("ext").unwrap().set("cy", "254000");
    let body = title
        .child_mut("txBody")
        .unwrap()
        .child_mut("bodyPr")
        .unwrap();
    body.set("wrap", "none");
    for inset in ["lIns", "tIns", "rIns", "bIns"] {
        body.set(inset, "0");
    }
    let mut engine = TextEngine::default();
    for (horizontal, vertical) in [
        ("overflow", "overflow"),
        ("clip", "overflow"),
        ("overflow", "clip"),
    ] {
        let body = slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .child_mut("sp")
            .unwrap()
            .child_mut("txBody")
            .unwrap()
            .child_mut("bodyPr")
            .unwrap();
        body.set("horzOverflow", horizontal);
        body.set("vertOverflow", vertical);
        package.put(part, &slide);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let clips: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Clip { x, y, w, h } => Some([*x, *y, *w, *h]),
                _ => None,
            })
            .collect();
        assert!(pages[0].draws.iter().any(|draw| matches!(draw,
            Draw::Glyph(glyph) if glyph.x > 150. && glyph.y > 120.
        )));
        if horizontal == "clip" {
            assert_eq!(clips.len(), 2);
            assert_eq!([clips[1][0], clips[1][2]], [100., 50.]);
            assert!(clips[1][1] < 0. && clips[1][3] > pages[0].height);
        } else if vertical == "clip" {
            assert_eq!(clips.len(), 2);
            assert_eq!([clips[1][1], clips[1][3]], [100., 20.]);
            assert!(clips[1][0] < 0. && clips[1][2] > pages[0].width);
        } else {
            assert_eq!(clips.len(), 1);
        }
    }
    let body = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    let body_props = body.child_mut("bodyPr").unwrap();
    body_props.set("wrap", "square");
    body_props.set("vertOverflow", "overflow");
    let paragraph = body.child_mut("p").unwrap();
    let props = Element::new("a:pPr")
        .with("marL", "127000")
        .with("marR", "63500")
        .with("indent", "127000");
    paragraph
        .children
        .insert(0, wxele::formats::Node::Element(props));
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let glyphs: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph)
                if glyph.unicode.chars().all(|c| ('A'..='N').contains(&c))
                    && !glyph.unicode.is_empty() =>
            {
                Some(glyph)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        glyphs
            .iter()
            .map(|glyph| glyph.unicode.as_str())
            .collect::<String>(),
        "ABCDEFGHIJKLMN"
    );
    let first = glyphs[0];
    let wrapped = glyphs.iter().find(|glyph| glyph.y > first.y + 1.).unwrap();
    assert!((first.x - 120.).abs() < 0.01);
    assert!((wrapped.x - 110.).abs() < 0.01);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_tables_render_cell_text_fills_and_borders_in_grid_positions() {
    let path = std::env::temp_dir().join(format!("wxele-slide-table-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let mut frame = Element::new("p:graphicFrame");
    let mut nonvisual = Element::new("p:nvGraphicFramePr");
    nonvisual.push(
        Element::new("p:cNvPr")
            .with("id", "200")
            .with("name", "Table"),
    );
    nonvisual.push(Element::new("p:cNvGraphicFramePr"));
    nonvisual.push(Element::new("p:nvPr"));
    frame.push(nonvisual);
    let mut transform = Element::new("p:xfrm");
    transform.push(
        Element::new("a:off")
            .with("x", "1270000")
            .with("y", "2540000"),
    );
    transform.push(
        Element::new("a:ext")
            .with("cx", "1905000")
            .with("cy", "1651000"),
    );
    frame.push(transform);
    let mut table = Element::new("a:tbl");
    let style_id = "{92BEB069-9F26-4C91-88D9-F9B8CE992ED9}";
    let mut table_properties = Element::new("a:tblPr")
        .with("firstRow", "1")
        .with("firstCol", "1")
        .with("bandRow", "true");
    table_properties.push(Element::value("a:tableStyleId", style_id));
    table.push(table_properties);
    let mut styles = Element::new("a:tblStyleLst").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    let mut style = Element::new("a:tblStyle").with("styleId", style_id);
    let mut background = Element::new("a:tblBg");
    let mut fill = Element::new("a:fill");
    let mut solid = Element::new("a:solidFill");
    solid.push(Element::new("a:srgbClr").with("val", "336633"));
    fill.push(solid);
    background.push(fill);
    style.push(background);
    for (region, rgb) in [
        ("wholeTbl", "555555"),
        ("firstRow", "FFEE00"),
        ("band1H", "336699"),
        ("firstCol", ""),
    ] {
        let mut part = Element::new(&format!("a:{region}"));
        if matches!(region, "wholeTbl" | "firstRow") {
            let mut text = Element::new("a:tcTxStyle").with("b", "on");
            let color = if region == "firstRow" {
                "AA0033"
            } else {
                "224466"
            };
            text.push(Element::new("a:srgbClr").with("val", color));
            part.push(text);
        }
        let mut cell = Element::new("a:tcStyle");
        if region != "band1H" {
            let mut borders = Element::new("a:tcBdr");
            let edges: &[_] = match region {
                "wholeTbl" => &["a:left", "a:insideV"],
                "firstRow" => &["a:tr2bl"],
                _ => &["a:insideH"],
            };
            for &name in edges {
                let mut edge = Element::new(name);
                let mut line = Element::new("a:ln").with("w", "50800");
                let mut paint = Element::new("a:solidFill");
                paint.push(Element::new("a:srgbClr").with("val", "112233"));
                line.push(paint);
                if name == "a:tr2bl" {
                    line.push(Element::new("a:prstDash").with("val", "dot"));
                }
                edge.push(line);
                borders.push(edge);
            }
            cell.push(borders);
        }
        if !rgb.is_empty() {
            let mut fill = Element::new("a:fill");
            let mut solid = Element::new("a:solidFill");
            solid.push(Element::new("a:srgbClr").with("val", rgb));
            fill.push(solid);
            cell.push(fill);
        }
        part.push(cell);
        style.push(part);
    }
    styles.push(style);
    package.put("ppt/styles/table.xml", &styles);
    let relationships = "ppt/_rels/presentation.xml.rels";
    let mut rels = package.get(relationships).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdTestTableStyle")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles",
            )
            .with("Target", "styles/table.xml"),
    );
    package.put(relationships, &rels);
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([30, 60, 90, 255]),
    ))
    .write_to(&mut png, image::ImageFormat::Png)
    .unwrap();
    package
        .parts
        .insert("ppt/media/table-fill.png".into(), png.into_inner());
    let slide_relationships = "ppt/slides/_rels/wxele-slide1.xml.rels";
    let mut rels = package.get(slide_relationships).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdTableImage")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            )
            .with("Target", "../media/table-fill.png"),
    );
    package.put(slide_relationships, &rels);
    let mut grid = Element::new("a:tblGrid");
    grid.push(Element::new("a:gridCol").with("w", "762000"));
    grid.push(Element::new("a:gridCol").with("w", "1143000"));
    table.push(grid);
    let make_cell = |mut cell: Element, label| {
        let mut body = Element::new("a:txBody");
        body.push(Element::new("a:bodyPr"));
        let mut paragraph = Element::new("a:p");
        let mut run = Element::new("a:r");
        let mut run_properties = Element::new("a:rPr").with("sz", "1400");
        if label == "X" {
            let mut fill = Element::new("a:solidFill");
            fill.push(Element::new("a:srgbClr").with("val", "006600"));
            run_properties.push(fill);
        }
        run.push(run_properties);
        run.push(Element::value(
            "a:t",
            if label == "W" { "WZ" } else { label },
        ));
        paragraph.push(run);
        body.push(paragraph);
        cell.push(body);
        let mut props = Element::new("a:tcPr").with("marL", "127000");
        if label == "U" {
            props.set("anchorCtr", "1");
        }
        if label == "W" {
            props.set("vert", "vert270");
            let mut edge = Element::new("a:lnL");
            edge.push(Element::new("a:noFill"));
            props.push(edge);
        }
        let mut fill = Element::new("a:solidFill");
        fill.push(Element::new("a:srgbClr").with("val", "AABBCC"));
        if label == "M" {
            let mut edge = Element::new("a:lnTlToBr").with("w", "25400");
            edge.push(fill.clone());
            let mut dash = Element::new("a:custDash");
            dash.push(Element::new("a:ds").with("d", "350000").with("sp", "125%"));
            edge.push(dash);
            props.push(edge);
        }
        if matches!(label, "X" | "Y" | "U") {
            let (name, width) = match label {
                "X" => ("a:lnR", "12700"),
                "Y" => ("a:lnL", "12700"),
                _ => ("a:lnT", "38100"),
            };
            let mut edge = Element::new(name).with("w", width);
            let mut edge_fill = Element::new("a:solidFill");
            let mut color = Element::new("a:srgbClr").with("val", "00AA00");
            color.push(Element::new("a:alpha").with("val", "50000"));
            edge_fill.push(color);
            edge.push(edge_fill);
            props.push(edge);
        }
        let mut border = Element::new("a:lnB").with("w", "25400");
        if label == "B" {
            let mut edge_fill = Element::new("a:solidFill");
            edge_fill.push(Element::new("a:srgbClr").with("val", "FF0000"));
            border.push(edge_fill);
        } else {
            border.push(fill.clone());
        }
        if label != "X" {
            props.push(border);
        }
        match label {
            "Y" | "U" => {}
            "W" => {
                let mut picture = Element::new("a:blipFill");
                picture.push(Element::new("a:blip").with("r:embed", "rIdTableImage"));
                picture.push(Element::new("a:srcRect").with("l", "50000"));
                let mut stretch = Element::new("a:stretch");
                stretch.push(
                    Element::new("a:fillRect")
                        .with("l", "10000")
                        .with("t", "25000"),
                );
                picture.push(stretch);
                props.push(picture);
            }
            "M" => {
                let mut gradient = Element::new("a:gradFill").with("rotWithShape", "1");
                let mut stops = Element::new("a:gsLst");
                for (pos, rgb) in [("0", "FF0000"), ("100000", "0000FF")] {
                    let mut stop = Element::new("a:gs").with("pos", pos);
                    stop.push(Element::new("a:srgbClr").with("val", rgb));
                    stops.push(stop);
                }
                gradient.push(stops);
                gradient.push(Element::new("a:lin").with("ang", "0"));
                props.push(gradient);
            }
            _ => props.push(fill),
        }
        cell.push(props);
        cell
    };
    let mut row = Element::new("a:tr").with("h", "508000");
    for label in ["X", "Y"] {
        row.push(make_cell(Element::new("a:tc"), label));
    }
    table.push(row);
    let mut row = Element::new("a:tr").with("h", "381000");
    row.push(make_cell(
        Element::new("a:tc")
            .with("gridSpan", "2")
            .with("rowSpan", "2"),
        "M",
    ));
    row.push(make_cell(
        Element::new("a:tc")
            .with("hMerge", "1")
            .with("rowSpan", "2"),
        "H",
    ));
    table.push(row);
    let mut row = Element::new("a:tr").with("h", "254000");
    row.push(make_cell(
        Element::new("a:tc")
            .with("vMerge", "true")
            .with("gridSpan", "2"),
        "V",
    ));
    row.push(make_cell(
        Element::new("a:tc")
            .with("hMerge", "true")
            .with("vMerge", "1"),
        "B",
    ));
    table.push(row);
    let mut row = Element::new("a:tr").with("h", "508000");
    row.push(make_cell(Element::new("a:tc"), "U"));
    row.push(make_cell(Element::new("a:tc"), "W"));
    table.push(row);
    let mut graphic = Element::new("a:graphic");
    let mut data = Element::new("a:graphicData").with(
        "uri",
        "http://schemas.openxmlformats.org/drawingml/2006/table",
    );
    data.push(table);
    graphic.push(data);
    frame.push(graphic);
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .push(frame);
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    for (label, color) in [
        ("X", [0, 102, 0]),
        ("Y", [170, 0, 51]),
        ("U", [34, 68, 102]),
    ] {
        assert!(pages[0].draws.iter().any(|draw| matches!(draw,
            Draw::Glyph(glyph) if glyph.unicode == label && glyph.color == color
        )));
    }
    let backdrop = pages[0]
        .draws
        .iter()
        .position(|draw| {
            matches!(draw,
                Draw::Path { commands, fill: Some([51, 102, 51, 255]), .. }
                    if commands.as_slice() == [
                        PathCommand::Move([100., 200.]), PathCommand::Line([250., 200.]),
                        PathCommand::Line([250., 330.]), PathCommand::Line([100., 330.]),
                        PathCommand::Close,
                    ]
            )
        })
        .expect("missing table background");
    let first_cell = pages[0]
        .draws
        .iter()
        .position(|draw| {
            matches!(draw,
                Draw::Path { commands, fill: Some([170, 187, 204, 255]), .. }
                    if commands.first() == Some(&PathCommand::Move([100., 200.]))
            )
        })
        .unwrap();
    assert!(backdrop < first_cell);
    let glyph = |label| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == label => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (w, z) = (glyph("W"), glyph("Z"));
    assert_eq!((w.rotation, z.rotation), (270., 270.));
    assert!((w.x - z.x).abs() < 0.01 && w.y > z.y);
    assert!(w.x > 170. && w.x < 243. && w.y > 293. && w.y < 330.);
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Image { x: 169., y: 300., w: 81., h: 30., image, .. }
            if image.width == 1 && image.height == 2
    )));
    for (label, x) in [("X", 110.), ("Y", 170.)] {
        assert!(pages[0].draws.iter().any(|draw| matches!(draw,
            Draw::Glyph(glyph) if glyph.unicode == label && (glyph.x - x).abs() < 0.1
                && glyph.y > 200. && glyph.y < 240. && glyph.size == 14.
        )));
    }
    for (origin, color) in [
        ([100., 200.], [170, 187, 204, 255]),
        ([160., 200.], [255, 238, 0, 255]),
        ([100., 290.], [51, 102, 153, 255]),
    ] {
        assert!(pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
            commands, fill: Some(fill), ..
        } if *fill == color && commands.first() == Some(&PathCommand::Move(origin)))));
    }
    assert!(
        !pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
        commands, fill: Some(_), ..
    } if commands.first() == Some(&PathCommand::Move([160., 290.]))))
    );
    assert!(pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
        commands, stroke: Some(stroke), ..
    } if stroke.width == 2. && matches!(commands.as_slice(), [
        PathCommand::Move([160., 240.]), PathCommand::Line([250., 240.])
    ]))));
    let merged = glyph("M");
    assert!((merged.x - 110.).abs() < 0.1 && merged.y > 240. && merged.y < 265.);
    let centered = glyph("U");
    let inner_center = (110. + 160. - 7.2) / 2.;
    assert!((centered.x + centered.advance / 2. - inner_center).abs() < 0.1);
    assert!(centered.y > 290. && centered.y < 315.);
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::GradientFill {
            bounds: [100., 240., 150., 50.],
            geometry: layout::GradientGeometry::Linear(axis),
            clip_path: Some(clip),
            ..
        } if *axis == [[100., 265.], [250., 265.]]
            && clip.first() == Some(&PathCommand::Move([100., 240.]))
    )));
    assert!(!pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "H" | "V" | "B") && glyph.y >= 240.
    )));
    for (from, to, color, width) in [
        ([100., 200.], [100., 240.], [17, 34, 51, 255], 4.),
        ([100., 240.], [160., 240.], [17, 34, 51, 255], 4.),
        ([160., 200.], [160., 240.], [0, 170, 0, 128], 1.),
        ([100., 290.], [160., 290.], [0, 170, 0, 128], 3.),
        ([160., 290.], [250., 290.], [255, 0, 0, 255], 2.),
    ] {
        let mut strokes = pages[0].draws.iter().filter_map(|draw| match draw {
            Draw::Path {
                commands,
                stroke: Some(stroke),
                ..
            } if commands == &[PathCommand::Move(from), PathCommand::Line(to)] => Some(stroke),
            _ => None,
        });
        let stroke = strokes.next().expect("missing table border");
        assert_eq!((stroke.color, stroke.width), (color, width));
        assert!(strokes.next().is_none(), "duplicate table border");
    }
    for (from, to, dash) in [
        ([250., 200.], [160., 240.], [4., 8.]),
        ([100., 240.], [250., 290.], [7., 2.5]),
    ] {
        assert!(pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
            commands, stroke: Some(stroke), ..
        } if commands == &[PathCommand::Move(from), PathCommand::Line(to)]
            && stroke.dash == dash)));
    }
    assert!(
        !pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
        commands, stroke: Some(_), ..
    } if commands == &[PathCommand::Move([160., 290.]), PathCommand::Line([160., 330.])]))
    );
    assert!(
        !pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
            commands, stroke: Some(_), ..
        } if matches!(commands.as_slice(), [
            PathCommand::Move([_, 270.]), PathCommand::Line([_, 270.])
        ])))
    );
    let background = styles
        .child_mut("tblStyle")
        .unwrap()
        .child_mut("tblBg")
        .unwrap();
    background.remove("fill");
    background.push(Element::new("a:fillRef").with("idx", "1001"));
    package.put("ppt/styles/table.xml", &styles);
    let theme_part = "ppt/theme/wxeleTheme.xml";
    let mut theme = package.get(theme_part).unwrap();
    let backgrounds = theme
        .child_mut("themeElements")
        .unwrap()
        .child_mut("fmtScheme")
        .unwrap()
        .child_mut("bgFillStyleLst")
        .unwrap();
    backgrounds.remove("solidFill");
    let mut picture = Element::new("a:blipFill").with(
        "xmlns:r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    picture.push(Element::new("a:blip").with("r:embed", "rIdThemeImage"));
    let mut stretch = Element::new("a:stretch");
    stretch.push(Element::new("a:fillRect"));
    picture.push(stretch);
    backgrounds.push(picture);
    package.put(theme_part, &theme);
    let mut rels = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdThemeImage")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            )
            .with("Target", "../media/table-fill.png"),
    );
    package.put("ppt/theme/_rels/wxeleTheme.xml.rels", &rels);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Image { x: 100., y: 200., w: 150., h: 130., image, .. }
            if image.width == 2 && image.height == 2
    )));
    let picture = theme
        .child_mut("themeElements")
        .unwrap()
        .child_mut("fmtScheme")
        .unwrap()
        .child_mut("bgFillStyleLst")
        .unwrap()
        .child_mut("blipFill")
        .unwrap();
    picture.set("dpi", "72");
    picture.remove("stretch");
    picture.push(
        Element::new("a:tile")
            .with("sx", "3000%")
            .with("sy", "3000000")
            .with("tx", "127000")
            .with("flip", "x"),
    );
    package.put(theme_part, &theme);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let clip = pages[0].draws.iter().position(|draw| matches!(draw,
        Draw::ClipPolygon(points) if *points == [[100., 200.], [250., 200.], [250., 330.], [100., 330.]]
    )).expect("missing table tile clip");
    let tiles: Vec<_> = pages[0].draws[clip + 1..]
        .iter()
        .take_while(|draw| !matches!(draw, Draw::EndClip))
        .collect();
    assert_eq!(tiles.len(), 12);
    assert!(matches!(
        tiles[0],
        Draw::Image {
            x: 50.,
            y: 200.,
            w: 60.,
            h: 60.,
            ..
        }
    ));
    let pdf = path.with_extension("pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    let table = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("graphicFrame")
        .unwrap()
        .child_mut("graphic")
        .unwrap()
        .child_mut("graphicData")
        .unwrap()
        .child_mut("tbl")
        .unwrap();
    let properties = table.child_mut("tblPr").unwrap();
    properties.remove("tableStyleId");
    properties.set("rtl", "1");
    package.put(part, &slide);
    styles.remove("tblStyle");
    styles.set("def", "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}");
    package.put("ppt/styles/table.xml", &styles);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Path { commands, fill: Some([18, 125, 109, 255]), .. }
            if commands.first() == Some(&PathCommand::Move([100., 200.]))
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Glyph(glyph) if glyph.unicode == "Y" && glyph.color == [255; 3]
            && (glyph.x - 110.).abs() < 0.1
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Glyph(glyph) if glyph.unicode == "X" && (glyph.x - 200.).abs() < 0.1
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::GradientFill {
            bounds: [100., 240., 150., 50.],
            ..
        }
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Path { commands, stroke: Some(stroke), .. }
        if commands == &[PathCommand::Move([250., 200.]), PathCommand::Line([250., 240.])]
            && stroke.color == [0, 170, 0, 128]
    )));
    let frame = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("graphicFrame")
        .unwrap();
    frame.child_mut("xfrm").unwrap().set("rot", "5400000");
    package.put(part, &slide);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Glyph(glyph) if glyph.unicode == "X" && glyph.rotation == 90.
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Path { commands, stroke: Some(stroke), .. }
        if commands == &[PathCommand::Move([240., 340.]), PathCommand::Line([200., 340.])]
            && stroke.color == [0, 170, 0, 128]
    )));
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("graphicFrame")
        .unwrap()
        .child_mut("nvGraphicFramePr")
        .unwrap()
        .child_mut("cNvPr")
        .unwrap()
        .set("hidden", "1");
    package.put(part, &slide);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(!pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Glyph(glyph) if glyph.unicode == "X"
    )));
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. } | Draw::GradientFill { .. }))
    );
    let mut doc = doc;
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].body.push_str("\nQ");
    let fallback = layout::pages(&doc, &mut engine).unwrap();
    assert!(fallback[0].draws.iter().any(|draw| matches!(draw,
        Draw::Glyph(glyph) if glyph.unicode == "Q"
    )));
    assert!(!fallback[0].draws.iter().any(|draw| matches!(draw,
        Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "X" | "Y" | "M" | "W" | "Z")
    )));
    wxele::pdf::export(&fallback, &mut engine, &pdf).unwrap();
    std::fs::remove_file(pdf).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_shape_styles_resolve_theme_paint_and_direct_overrides() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-shape-theme-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    fn title(slide: &mut Element) -> &mut Element {
        slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .child_mut("sp")
            .unwrap()
    }
    let shape = title(&mut slide);
    let mut style = Element::new("p:style");
    for (name, color) in [("a:lnRef", "accent1"), ("a:fillRef", "accent2")] {
        let mut reference = Element::new(name).with("idx", "1");
        reference.push(Element::new("a:schemeClr").with("val", color));
        style.push(reference);
    }
    shape
        .children
        .insert(2, wxele::formats::Node::Element(style));
    shape.child_mut("spPr").unwrap().remove("noFill");
    let mut engine = TextEngine::default();
    for (fill, width) in [(Some([67, 133, 190, 255]), 1.), (None, 2.)] {
        package.put(part, &slide);
        package.write(&path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(draw,
            Draw::Path { fill: actual, stroke: Some(stroke), .. }
                if *actual == fill && stroke.color == [18, 125, 109, 255] && stroke.width == width
        )));
        let properties = title(&mut slide).child_mut("spPr").unwrap();
        if width == 1. {
            properties.push(Element::new("a:noFill"));
            properties.push(Element::new("a:ln").with("w", "25400"));
        }
    }
    let base = package.get("ppt/theme/wxeleTheme.xml").unwrap();
    let mut colors = base
        .child("themeElements")
        .unwrap()
        .child("clrScheme")
        .unwrap()
        .clone();
    colors
        .child_mut("accent2")
        .unwrap()
        .child_mut("srgbClr")
        .unwrap()
        .set("val", "AA5500");
    let mut overrides = Element::new("a:themeOverride").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    overrides.push(colors);
    package.put("ppt/theme/wxeleOverride.xml", &overrides);
    let relationships = "ppt/slideLayouts/_rels/wxeleBlankLayout.xml.rels";
    let mut rels = package.get(relationships).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdThemeOverride")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/themeOverride",
            )
            .with("Target", "../theme/wxeleOverride.xml"),
    );
    package.put(relationships, &rels);
    title(&mut slide)
        .child_mut("spPr")
        .unwrap()
        .remove("noFill");
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Path { fill: Some([170, 85, 0, 255]), stroke: Some(stroke), .. }
            if stroke.width == 2. && stroke.color == [18, 125, 109, 255]
    )));
    title(&mut slide)
        .child_mut("spPr")
        .unwrap()
        .children
        .insert(2, wxele::formats::Node::Element(Element::new("a:noFill")));
    let properties = title(&mut slide).child_mut("spPr").unwrap();
    let transform = properties.child_mut("xfrm").unwrap();
    transform.set("rot", "5400000");
    let off = transform.child_mut("off").unwrap();
    off.set("x", "1270000");
    off.set("y", "2540000");
    let ext = transform.child_mut("ext").unwrap();
    ext.set("cx", "762000");
    ext.set("cy", "381000");
    let point = |x, y| Element::new("a:pt").with("x", x).with("y", y);
    let mut path_xml = Element::new("a:path").with("w", "10").with("h", "20");
    let mut start = Element::new("a:moveTo");
    start.push(point("0", "0"));
    path_xml.push(start);
    let mut curve = Element::new("a:cubicBezTo");
    for (x, y) in [("0", "20"), ("10", "20"), ("10", "0")] {
        curve.push(point(x, y));
    }
    path_xml.push(curve);
    path_xml.push(
        Element::new("a:arcTo")
            .with("wR", "5")
            .with("hR", "10")
            .with("stAng", "0")
            .with("swAng", "5400000"),
    );
    path_xml.push(Element::new("a:close"));
    let mut paths = Element::new("a:pathLst");
    paths.push(path_xml);
    let mut geometry = Element::new("a:custGeom");
    geometry.push(paths);
    properties.remove("prstGeom");
    properties
        .children
        .insert(1, wxele::formats::Node::Element(geometry));
    let tree = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap();
    for (preset, height) in [
        ("straightConnector1", "0"),
        ("bentConnector3", "381000"),
        ("curvedConnector3", "381000"),
    ] {
        let mut connector = Element::new("p:cxnSp");
        let mut properties = Element::new("p:spPr");
        let mut transform = Element::new("a:xfrm");
        transform.push(
            Element::new("a:off")
                .with("x", "2540000")
                .with("y", "2540000"),
        );
        transform.push(
            Element::new("a:ext")
                .with("cx", "1270000")
                .with("cy", height),
        );
        properties.push(transform);
        let mut geometry = Element::new("a:prstGeom").with("prst", preset);
        if preset != "straightConnector1" {
            let mut adjustments = Element::new("a:avLst");
            adjustments.push(
                Element::new("a:gd")
                    .with("name", "adj1")
                    .with("fmla", "val 25000"),
            );
            geometry.push(adjustments);
        }
        properties.push(geometry);
        let mut line = Element::new("a:ln");
        let mut fill = Element::new("a:solidFill");
        fill.push(Element::new("a:srgbClr").with("val", "000000"));
        line.push(fill);
        if preset == "curvedConnector3" {
            line.set("w", "25400");
            line.push(
                Element::new("a:headEnd")
                    .with("type", "diamond")
                    .with("w", "sm"),
            );
            line.push(Element::new("a:tailEnd").with("type", "triangle"));
        }
        properties.push(line);
        connector.push(properties);
        tree.push(connector);
    }
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Path { commands, .. }
                if matches!(commands.as_slice(), [
                    PathCommand::Move([145., 185.]),
                    PathCommand::Cubic([115., 185., 115., 245., 145., 245.]),
                    PathCommand::Cubic([_, _, _, _, 130., 215.]),
                    PathCommand::Close
                ])
            ))
    );
    for expected in [
        &[
            PathCommand::Move([200., 200.]),
            PathCommand::Line([300., 200.]),
        ][..],
        &[
            PathCommand::Move([200., 200.]),
            PathCommand::Line([225., 200.]),
            PathCommand::Line([225., 230.]),
            PathCommand::Line([300., 230.]),
        ][..],
        &[
            PathCommand::Move([200., 200.]),
            PathCommand::Cubic([212.5, 200., 225., 207.5, 225., 215.]),
            PathCommand::Cubic([225., 222.5, 262.5, 230., 300., 230.]),
        ][..],
    ] {
        assert!(pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
            commands, fill: None, stroke: Some(_)
        } if commands == expected)));
    }
    for expected in [
        &[
            PathCommand::Move([197., 200.]),
            PathCommand::Line([200., 198.]),
            PathCommand::Line([203., 200.]),
            PathCommand::Line([200., 202.]),
            PathCommand::Close,
        ][..],
        &[
            PathCommand::Move([300., 230.]),
            PathCommand::Line([294., 233.]),
            PathCommand::Line([294., 227.]),
            PathCommand::Close,
        ][..],
    ] {
        assert!(pages[0].draws.iter().any(|draw| matches!(draw, Draw::Path {
            commands, fill: Some([0, 0, 0, 255]), stroke: None
        } if commands == expected)));
    }
    let pdf = path.with_extension("pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    std::fs::remove_file(pdf).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_linear_background_gradient_renders_multiple_stops_in_preview_and_pdf() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-gradient-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(part).unwrap();
    let mut gradient = Element::new("a:gradFill");
    let mut stops = Element::new("a:gsLst");
    for (position, rgb) in [("0", "FF0000"), ("50000", "00FF00"), ("100000", "0000FF")] {
        let mut stop = Element::new("a:gs").with("pos", position);
        stop.push(Element::new("a:srgbClr").with("val", rgb));
        stops.push(stop);
    }
    gradient.push(stops);
    gradient.push(Element::new("a:lin").with("ang", "5400000"));
    let mut shape_gradient = gradient.clone();
    shape_gradient.child_mut("lin").unwrap().set("ang", "0");
    shape_gradient.set("rotWithShape", "1");
    let mut bg = Element::new("p:bg");
    let mut props = Element::new("p:bgPr");
    props.push(gradient);
    bg.push(props);
    let common = slide.child_mut("cSld").unwrap();
    common.remove("bg");
    common.children.insert(0, wxele::formats::Node::Element(bg));
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let (w, h, pixels) = engine.raster(&pages[0], 1.);
    let color = |y| &pixels[(y * w * 4) as usize..(y * w * 4 + 3) as usize];
    assert!(color(0)[0] >= 253);
    assert!(color(h / 2)[1] >= 253);
    assert!(color(h - 1)[2] >= 253);
    let mut shape = Element::new("p:sp");
    let mut properties = Element::new("p:spPr");
    let mut transform = Element::new("a:xfrm").with("rot", "5400000");
    transform.push(
        Element::new("a:off")
            .with("x", "3810000")
            .with("y", "3175000"),
    );
    transform.push(
        Element::new("a:ext")
            .with("cx", "1270000")
            .with("cy", "762000"),
    );
    properties.push(transform);
    properties.push(Element::new("a:prstGeom").with("prst", "ellipse"));
    properties.push(shape_gradient);
    shape.push(properties);
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .push(shape);
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::GradientFill { geometry: layout::GradientGeometry::Linear(axis), clip_path: Some(_), .. }
            if *axis == [[350., 230.], [350., 330.]]
    )));
    let (_, _, with_shape) = engine.raster(&pages[0], 1.);
    let sample = |x: usize, y: usize| (y * w as usize + x) * 4;
    let corner = sample(321, 231);
    assert_eq!(&with_shape[corner..corner + 4], &pixels[corner..corner + 4]);
    assert!(with_shape[sample(350, 280) + 1] >= 251);
    let pdf = path.with_extension("pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    assert!(
        std::fs::read(&pdf)
            .unwrap()
            .windows(b"/FunctionType 3".len())
            .any(|bytes| bytes == b"/FunctionType 3")
    );
    std::fs::remove_file(&pdf).unwrap();
    let stops = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("bg")
        .unwrap()
        .child_mut("bgPr")
        .unwrap()
        .child_mut("gradFill")
        .unwrap()
        .child_mut("gsLst")
        .unwrap();
    stops.children.clear();
    for (position, rgb) in [
        ("0", "FF0000"),
        ("50000", "FF0000"),
        ("50000", "0000FF"),
        ("100000", "0000FF"),
    ] {
        let mut stop = Element::new("a:gs").with("pos", position);
        stop.push(Element::new("a:srgbClr").with("val", rgb));
        stops.push(stop);
    }
    let shape_stops = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .elements_mut()
        .filter(|shape| shape.local() == "sp")
        .last()
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("gradFill")
        .unwrap()
        .child_mut("gsLst")
        .unwrap();
    for (stop, alpha) in shape_stops.elements_mut().zip(["0", "50000", "100000"]) {
        stop.child_mut("srgbClr")
            .unwrap()
            .push(Element::new("a:alpha").with("val", alpha));
    }
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let (_, _, pixels) = engine.raster(&pages[0], 1.);
    let above = sample(0, h as usize / 2 - 1);
    let below = sample(0, h as usize / 2);
    assert_eq!(&pixels[above..above + 3], &[255, 0, 0]);
    assert_eq!(&pixels[below..below + 3], &[0, 0, 255]);
    let center = sample(350, 280);
    assert!(
        pixels[center] <= 1
            && (123..=130).contains(&pixels[center + 1])
            && (123..=132).contains(&pixels[center + 2])
    );
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    let bytes = std::fs::read(&pdf).unwrap();
    assert!(
        bytes
            .windows(b"/Bounds [0.5]".len())
            .any(|window| window == b"/Bounds [0.5]")
    );
    for tag in [b"/SMask".as_slice(), b"/Luminosity", b"/DeviceGray"] {
        assert!(bytes.windows(tag.len()).any(|window| window == tag));
    }
    std::fs::remove_file(&pdf).unwrap();
    let gradient = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .elements_mut()
        .filter(|shape| shape.local() == "sp")
        .last()
        .unwrap()
        .child_mut("spPr")
        .unwrap()
        .child_mut("gradFill")
        .unwrap();
    gradient.remove("lin");
    let mut radial = Element::new("a:path").with("path", "circle");
    radial.push(
        Element::new("a:fillToRect")
            .with("l", "25000")
            .with("t", "50000")
            .with("r", "75000")
            .with("b", "50000"),
    );
    gradient.push(radial);
    let stops = gradient.child_mut("gsLst").unwrap();
    for (stop, rgb) in stops.elements_mut().zip(["FF0000", "00FF00", "FFFF00"]) {
        let color = stop.child_mut("srgbClr").unwrap();
        color.remove("alpha");
        color.set("val", rgb);
    }
    package.put(part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::GradientFill {
            geometry: layout::GradientGeometry::Radial {
                center: [350., 255.],
                ..
            },
            clip_path: Some(_),
            ..
        }
    )));
    let (_, _, pixels) = engine.raster(&pages[0], 1.);
    let focus = sample(350, 255);
    assert!(pixels[focus] > 246 && pixels[focus + 1] > 246 && pixels[focus + 2] < 4);
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    assert!(
        std::fs::read(&pdf)
            .unwrap()
            .windows(b"/ShadingType 3".len())
            .any(|bytes| bytes == b"/ShadingType 3")
    );
    std::fs::remove_file(pdf).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_background_reference_resolves_theme_placeholder_and_color_map() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-theme-bg-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let Content::Slides(slides) = &doc.content else {
        panic!()
    };
    let part = slides[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut slide = package.get(&part).unwrap();
    let common = slide.child_mut("cSld").unwrap();
    let mut bg = common.new_child("bg");
    let mut reference = bg.new_child("bgRef").with("idx", "1001");
    reference.push(Element::new("a:schemeClr").with("val", "bg1"));
    bg.push(reference);
    common.children.insert(0, wxele::formats::Node::Element(bg));
    let map = slide.child_mut("clrMapOvr").unwrap();
    map.children.clear();
    map.push(Element::new("a:overrideClrMapping").with("bg1", "accent2"));
    let title = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap()
        .child_mut("sp")
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("r")
        .unwrap()
        .child_mut("rPr")
        .unwrap();
    let mut fill = title.new_child("solidFill");
    let mut color = fill.new_child("schemeClr").with("val", "bg1");
    color.push(color.new_child("shade").with("val", "50000"));
    fill.push(color);
    title
        .children
        .insert(0, wxele::formats::Node::Element(fill));
    package.put(&part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &doc.content else {
        panic!()
    };
    assert_eq!(slides[0].background, None);
    assert_eq!(slides[0].inherited_background, Some([67, 133, 190]));
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(&part).unwrap();
    let reference = saved
        .child("cSld")
        .unwrap()
        .child("bg")
        .unwrap()
        .child("bgRef")
        .unwrap();
    assert_eq!(reference.attr("idx"), Some("1001"));
    assert_eq!(
        reference.child("schemeClr").unwrap().attr("val"),
        Some("bg1")
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(&engine.raster(&pages[0], 1.).2[..3], &[67, 133, 190]);
    let first_glyph = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert_eq!(first_glyph.color, [34, 67, 95]);
    let mut package = Package::read(&path).unwrap();
    let mut slide = package.get(&part).unwrap();
    let color = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("bg")
        .unwrap()
        .child_mut("bgRef")
        .unwrap()
        .child_mut("schemeClr")
        .unwrap();
    color.push(color.new_child("tint").with("val", "50000"));
    package.put(&part, &slide);
    let theme_part = "ppt/theme/wxeleTheme.xml";
    let mut theme = package.get(theme_part).unwrap();
    let placeholder = theme
        .child_mut("themeElements")
        .unwrap()
        .child_mut("fmtScheme")
        .unwrap()
        .child_mut("bgFillStyleLst")
        .unwrap()
        .child_mut("solidFill")
        .unwrap()
        .child_mut("schemeClr")
        .unwrap();
    placeholder.push(placeholder.new_child("shade").with("val", "50000"));
    package.put(theme_part, &theme);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(&engine.raster(&pages[0], 1.).2[..3], &[81, 97, 111]);
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    assert_eq!(saved.parts[theme_part], package.parts[theme_part]);
    let mut overrides = Element::new("a:themeOverride").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    let mut scheme = Element::new("a:clrScheme").with("name", "Slide colors");
    let mut accent = Element::new("a:accent2");
    accent.push(Element::new("a:srgbClr").with("val", "FF0000"));
    scheme.push(accent);
    overrides.push(scheme);
    let override_part = "ppt/theme/slideOverride.xml";
    package.put(override_part, &overrides);
    let rel_part = "ppt/slides/_rels/wxele-slide1.xml.rels";
    let mut rels = package.get(rel_part).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdThemeOverride")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/themeOverride",
            )
            .with("Target", "../theme/slideOverride.xml"),
    );
    package.put(rel_part, &rels);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(&engine.raster(&pages[0], 1.).2[..3], &[128, 64, 64]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn saving_slide_without_color_map_preserves_layout_background_colors() {
    let path = std::env::temp_dir().join(format!(
        "wxele-layout-color-map-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let slide_part = "ppt/slides/wxele-slide1.xml";
    let mut slide = package.get(slide_part).unwrap();
    slide.remove("clrMapOvr");
    package.put(slide_part, &slide);
    let layout_part = "ppt/slideLayouts/wxeleBlankLayout.xml";
    let mut layout = package.get(layout_part).unwrap();
    layout.remove("clrMapOvr");
    let mut map = layout.new_child("clrMapOvr");
    map.push(Element::new("a:overrideClrMapping").with("bg1", "accent2"));
    layout.push(map);
    let common = layout.child_mut("cSld").unwrap();
    let mut bg = common.new_child("bg");
    let mut properties = bg.new_child("bgPr");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:schemeClr").with("val", "bg1"));
    properties.push(fill);
    bg.push(properties);
    common.children.insert(0, wxele::formats::Node::Element(bg));
    package.put(layout_part, &layout);
    package.write(&path).unwrap();

    doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let before = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(&engine.raster(&before[0], 1.).2[..3], &[67, 133, 190]);
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let after = layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(
        engine.raster(&before[0], 1.).2,
        engine.raster(&after[0], 1.).2
    );
    let saved = Package::read(&path).unwrap().get(slide_part).unwrap();
    assert!(saved.child("clrMapOvr").is_none());
    layout.remove("clrMapOvr");
    layout
        .child_mut("cSld")
        .unwrap()
        .child_mut("bg")
        .unwrap()
        .child_mut("bgPr")
        .unwrap()
        .child_mut("solidFill")
        .unwrap()
        .child_mut("schemeClr")
        .unwrap()
        .set("val", "tx2");
    package.put(layout_part, &layout);
    let master_part = "ppt/slideMasters/wxeleBlankMaster.xml";
    let mut master = package.get(master_part).unwrap();
    master.remove("clrMap");
    package.put(master_part, &master);
    package.write(&path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(&engine.raster(&pages[0], 1.).2[..3], &[52, 72, 88]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_background_inherits_layout_then_master_without_writing_an_override() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-inherited-bg-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let master = "ppt/slideMasters/wxeleBlankMaster.xml";
    let layout_part = "ppt/slideLayouts/wxeleBlankLayout.xml";
    let set_background = |package: &mut Package, part: &str, value: &str| {
        let mut root = package.get(part).unwrap();
        let common = root.child_mut("cSld").unwrap();
        let mut bg = common.new_child("bg");
        let mut props = bg.new_child("bgPr");
        let mut fill = Element::new("d:solidFill").with(
            "xmlns:d",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        );
        fill.push(Element::new("d:srgbClr").with("val", value));
        props.push(fill);
        bg.push(props);
        common.children.insert(0, wxele::formats::Node::Element(bg));
        package.put(part, &root);
    };
    let mut package = Package::read(&path).unwrap();
    set_background(&mut package, master, "F0E8D8");
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &doc.content else {
        panic!()
    };
    assert_eq!(slides[0].inherited_background, Some([240, 232, 216]));
    set_background(&mut package, layout_part, "D8E8F0");
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &doc.content else {
        panic!()
    };
    assert_eq!(slides[0].inherited_background, Some([216, 232, 240]));
    let part = slides[0].source_part.clone().unwrap();
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    assert!(
        saved
            .get(&part)
            .unwrap()
            .child("cSld")
            .unwrap()
            .child("bg")
            .is_none()
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let (_, _, pixels) = engine.raster(&pages[0], 1.);
    assert_eq!(&pixels[..3], &[216, 232, 240]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn clearing_direct_slide_background_reveals_layout_gradient_before_save() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-clear-to-gradient-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].background = Some([255, 255, 0]);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "ppt/slideLayouts/wxeleBlankLayout.xml";
    let mut layout = package.get(part).unwrap();
    let common = layout.child_mut("cSld").unwrap();
    let mut stops = Element::new("a:gsLst");
    for (position, rgb) in [("0", "FF0000"), ("100000", "0000FF")] {
        let mut stop = Element::new("a:gs").with("pos", position);
        stop.push(Element::new("a:srgbClr").with("val", rgb));
        stops.push(stop);
    }
    let mut gradient = Element::new("a:gradFill");
    gradient.push(stops);
    gradient.push(Element::new("a:lin").with("ang", "0"));
    let mut bg = common.new_child("bg").with(
        "xmlns:a",
        "http://schemas.openxmlformats.org/drawingml/2006/main",
    );
    let mut properties = bg.new_child("bgPr");
    properties.push(gradient);
    bg.push(properties);
    common.children.insert(0, wxele::formats::Node::Element(bg));
    package.put(part, &layout);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    assert_eq!(slides[0].background, Some([255, 255, 0]));
    slides[0].background = None;
    let mut engine = TextEngine::default();
    let before = layout::print_pages_for(&doc, &mut engine, layout::PrintScope::Workbook).unwrap();
    assert!(
        before[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::GradientFill { .. }))
    );
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let after =
        layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook).unwrap();
    assert_eq!(
        engine.raster(&before[0], 1.).2,
        engine.raster(&after[0], 1.).2
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn translucent_slide_background_survives_save_and_reaches_print_pdf() {
    let path =
        std::env::temp_dir().join(format!("wxele-slide-alpha-bg-{}.pptx", std::process::id()));
    let pdf = path.with_extension("pdf");
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].background = Some([255, 0, 0]);
    formats::save(&mut doc, &path).unwrap();
    let part = match &doc.content {
        Content::Slides(slides) => slides[0].source_part.clone().unwrap(),
        _ => panic!(),
    };
    let mut package = Package::read(&path).unwrap();
    let mut slide = package.get(&part).unwrap();
    let color = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("bg")
        .unwrap()
        .child_mut("bgPr")
        .unwrap()
        .child_mut("solidFill")
        .unwrap()
        .child_mut("srgbClr")
        .unwrap();
    color.push(Element::new("a:alpha").with("val", "50000"));
    package.put(&part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let printed =
        layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook).unwrap();
    let (_, _, pixels) = engine.raster(&printed[0], 1.);
    assert_eq!(&pixels[..3], &[255; 3]);
    assert!(
        pixels
            .chunks_exact(4)
            .any(|pixel| pixel[..3] == [255, 127, 127])
    );
    wxele::pdf::export(&printed, &mut engine, &pdf).unwrap();
    assert!(
        std::fs::read(&pdf)
            .unwrap()
            .windows(b"/ca 0.5".len())
            .any(|bytes| bytes == b"/ca 0.5")
    );
    std::fs::remove_file(pdf).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[test]
fn layout_tiled_slide_background_mirrors_and_stays_inside_print_margins() {
    let path =
        std::env::temp_dir().join(format!("wxele-tiled-slide-bg-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let layout_part = "ppt/slideLayouts/wxeleBlankLayout.xml";
    let rel_part = "ppt/slideLayouts/_rels/wxeleBlankLayout.xml.rels";
    let mut layout = package.get(layout_part).unwrap();
    let mut rels = package.get(rel_part).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdBackground")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            )
            .with("Target", "../media/background.png"),
    );
    let mut image = image::RgbaImage::from_pixel(2, 1, image::Rgba([255, 0, 0, 255]));
    image.put_pixel(1, 0, image::Rgba([0, 0, 255, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    package
        .parts
        .insert("ppt/media/background.png".into(), png.into_inner());
    let common = layout.child_mut("cSld").unwrap();
    let mut bg = common
        .new_child("bg")
        .with(
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        )
        .with(
            "xmlns:r",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        );
    let mut properties = bg.new_child("bgPr");
    let mut picture = Element::new("a:blipFill").with("dpi", "72");
    picture.push(Element::new("a:blip").with("r:embed", "rIdBackground"));
    picture.push(
        Element::new("a:tile")
            .with("sx", "2000000")
            .with("sy", "2000000")
            .with("flip", "x"),
    );
    properties.push(picture);
    bg.push(properties);
    common.children.insert(0, wxele::formats::Node::Element(bg));
    package.put(layout_part, &layout);
    package.put(rel_part, &rels);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let slides = layout::pages(&reopened, &mut engine).unwrap();
    let (_, _, pixels) = engine.raster(&slides[0], 1.);
    let rgb = |x: usize| &pixels[x * 4..x * 4 + 3];
    assert_eq!(rgb(0), &[255, 0, 0]);
    assert_eq!(rgb(39), &[0, 0, 255]);
    assert_eq!(rgb(40), &[0, 0, 255]);
    assert_eq!(rgb(79), &[255, 0, 0]);
    let printed =
        layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook).unwrap();
    let (_, _, pixels) = engine.raster(&printed[0], 1.);
    assert_eq!(&pixels[..3], &[255; 3]);
    assert!(
        pixels
            .chunks_exact(4)
            .any(|pixel| pixel[..3] == [255, 0, 0])
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_background_resolves_direct_color_without_layout() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-no-layout-bg-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].background = Some([255, 0, 0]);
    formats::save(&mut doc, &path).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut package = Package::read(&path).unwrap();
    let mut slide = package.get(part).unwrap();
    slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("bg")
        .unwrap()
        .child_mut("bgPr")
        .unwrap()
        .child_mut("solidFill")
        .unwrap()
        .child_mut("srgbClr")
        .unwrap()
        .push(Element::new("a:shade").with("val", "50000"));
    package.put(part, &slide);
    assert!(
        package
            .parts
            .remove("ppt/slides/_rels/wxele-slide1.xml.rels")
            .is_some()
    );
    package.write(&path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(&engine.raster(&pages[0], 1.).2[..3], &[128, 0, 0]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn slide_solid_background_roundtrips_and_stays_inside_print_margins() {
    let path = std::env::temp_dir().join(format!(
        "wxele-slide-background-{}.pptx",
        std::process::id()
    ));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    let background = [232, 240, 248];
    slides[0].background = Some(background);
    doc.print.slide_print_color = SlidePrintColor::Grayscale;
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    assert_eq!(slides[0].background, Some(background));
    slides[0].title = "Edited slide".into();
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    assert_eq!(reopened.print.slide_print_color, SlidePrintColor::Grayscale);
    let mut engine = TextEngine::default();
    let raw = layout::pages(&reopened, &mut engine).unwrap();
    let (_, _, pixels) = engine.raster(&raw[0], 1.);
    assert_eq!(&pixels[..3], &background);
    let printed =
        layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook).unwrap();
    let (_, _, pixels) = engine.raster(&printed[0], 1.);
    assert_eq!(&pixels[..3], &[255, 255, 255]);
    assert!(printed[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { color, x, y, .. } if color == &background && *x >= 36. && *y >= 36.
    )));
    let gray = wxele::print_color::gray(background);
    assert!(pixels.chunks_exact(4).any(|pixel| pixel[..3] == gray));
    reopened.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    let notes =
        layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook).unwrap();
    assert!(notes.iter().all(wxele::print_color::is_grayscale));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn speaker_notes_continue_on_paper_without_appearing_on_raw_slides() {
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    doc.print.paper = "Letter Small".into();
    doc.print.slide_print_frame = true;
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].title = "Slide title".into();
    slides[0].notes = (1..=55)
        .map(|i| format!("Note {i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut engine = TextEngine::default();
    let printed = layout::print_pages_for(&doc, &mut engine, layout::PrintScope::Workbook).unwrap();
    assert!(printed.len() > 1);
    let frame_count = |page: &Page| {
        page.draws
            .iter()
            .filter(|draw| {
                matches!(draw, Draw::Path { commands, fill: None, stroke: Some(stroke) }
            if commands.len() == 5 && stroke.width == 0.5 && stroke.color == [0, 0, 0, 255])
            })
            .count()
    };
    assert_eq!(frame_count(&printed[0]), 1);
    assert!(printed[1..].iter().all(|page| frame_count(page) == 0));
    let margins = doc.print.page_margins();
    for page in &printed {
        assert!(matches!(page.draws[1], Draw::Clip { x, y, w, h }
            if x == margins.left && y == margins.top
                && w == page.width - margins.left - margins.right
                && h == page.height - margins.bottom - margins.top));
        assert!(matches!(page.draws.last(), Some(Draw::EndClip)));
    }
    let draws = &printed[0].draws;
    assert!(matches!(draws[2], Draw::Clip { .. }));
    let slide_end = draws[..draws.len() - 1]
        .iter()
        .rposition(|draw| matches!(draw, Draw::EndClip))
        .unwrap();
    assert!(
        draws[3..slide_end]
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );
    assert!(
        draws[slide_end + 1..]
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );
    assert!(
        printed
            .iter()
            .all(|page| matches!(page.draws.first(), Some(Draw::PrintPaper(2))))
    );
    assert!(
        printed
            .iter()
            .all(|page| (page.width, page.height) == doc.print.size())
    );
    let text = |pages: &[Page]| {
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert!(text(&printed[1..]).contains("Note 55"));
    for i in 1..=55 {
        assert_eq!(text(&printed).matches(&format!("Note {i:02}")).count(), 1);
    }
    let raw = layout::pages(&doc, &mut engine).unwrap();
    assert!(!text(&raw).contains("Note"));
    assert_eq!(frame_count(&raw[0]), 0);
    assert!(
        raw.iter()
            .flat_map(|page| &page.draws)
            .all(|draw| !matches!(draw, Draw::PrintPaper(_)))
    );
}

#[test]
fn three_slide_handouts_keep_notes_separate_and_skip_empty_slots() {
    for landscape in [false, true] {
        let settings = PrintSettings {
            landscape,
            slide_handout: wxele::slides::Handout::ThreeWithNotes,
            ..Default::default()
        };
        let slides = vec![page(960., 540.); 4];
        let printed = printing::prepare(slides, Kind::Presentation, &settings).unwrap();
        assert_eq!(printed.len(), 2);
        for (sheet, occupied) in printed.iter().zip([3, 1]) {
            let right_edge = sheet
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Rect { x, w, .. } => Some(x + w),
                    _ => None,
                })
                .fold(0., f32::max);
            let lines: Vec<_> = sheet
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line { x, y, x2, y2, .. } => Some((*x, *y, *x2, *y2)),
                    _ => None,
                })
                .collect();
            assert_eq!(lines.len(), occupied * 7);
            assert!(lines.windows(2).all(|pair| pair[0].1 < pair[1].1));
            assert!(lines.iter().all(|&(x, y, x2, y2)| {
                x > right_edge && x2 <= sheet.width - 36. && y == y2 && y < sheet.height - 36.
            }));
        }
    }
}

#[test]
fn handout_pdf_bookmarks_follow_visible_slides_into_their_slots() {
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = wxele::slides::Handout::Six;
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    let slide = slides[0].clone();
    *slides = [("概要", false), ("隠し", true), ("結果", false)]
        .into_iter()
        .map(|(title, hidden)| Slide {
            title: title.into(),
            hidden,
            ..slide.clone()
        })
        .collect();
    let mut engine = TextEngine::default();
    let pages = layout::slide_output_pages(&doc, &mut engine, true, false, None, false).unwrap();
    assert_eq!(pages.len(), 1);
    let outlines: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::OutlineHeading {
                title, position, ..
            } => Some((title.as_str(), *position)),
            _ => None,
        })
        .collect();
    assert_eq!(
        outlines.iter().map(|(title, _)| *title).collect::<Vec<_>>(),
        ["スライド 1  概要", "スライド 3  結果",]
    );
    assert_ne!(outlines[0].1, outlines[1].1);
    let pdf_path = std::env::temp_dir().join(format!(
        "wxele-handout-bookmarks-{}.pdf",
        std::process::id()
    ));
    wxele::pdf::export(&pages, &mut engine, &pdf_path).unwrap();
    let pdf = std::fs::read(&pdf_path).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/XYZ ").count(), 2);
    std::fs::remove_file(pdf_path).unwrap();
}

#[test]
fn handouts_pack_slides_in_rows_and_keep_the_last_sheet_partial() {
    let settings = PrintSettings {
        landscape: true,
        custom_paper: Some([595.4, 841.9]),
        slide_handout: wxele::slides::Handout::Six,
        slide_print_frame: true,
        ..Default::default()
    };
    let slides = (1..=7)
        .map(|number| {
            let mut slide = page(960., 540.);
            if let Draw::Rect { color, .. } = &mut slide.draws[0] {
                color[0] = number;
            }
            slide
        })
        .collect();
    let printed = printing::prepare(slides, Kind::Presentation, &settings).unwrap();
    assert_eq!(printed.len(), 2);
    for (page, expected) in printed.iter().zip([6, 1]) {
        assert_eq!(page.draws.iter().filter(|draw| matches!(draw, Draw::Path { fill: None, stroke: Some(stroke), .. } if stroke.width == 0.5)).count(), expected);
    }
    assert!(printed.iter().all(|page| {
        page.draws
            .iter()
            .any(|draw| matches!(draw, Draw::PrintPaper(0)))
    }));
    let positions = |sheet: &Page| {
        sheet
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Rect { x, y, w, h, color } => Some((*x, *y, *w, *h, color[0])),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = positions(&printed[0]);
    let second = positions(&printed[1]);
    assert_eq!(
        first.iter().map(|p| p.4).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6]
    );
    assert_eq!(second.len(), 1);
    assert_eq!(
        (second[0].0, second[0].1, second[0].4),
        (first[0].0, first[0].1, 7)
    );
    assert!(first[0].0 + first[0].2 < first[1].0);
    assert!(first[0].1 + first[0].3 < first[3].1);
    assert!((first[0].2 / first[0].3 - 960. / 540.).abs() < 0.00001);
}

#[test]
fn slide_fits_inside_asymmetric_margins_without_stretching_or_changing_source() {
    let settings = PrintSettings {
        landscape: true,
        margins: Some(PageMargins {
            left: 20.,
            right: 40.,
            top: 30.,
            bottom: 50.,
            header: 0.,
            footer: 0.,
        }),
        ..Default::default()
    };
    let original = page(960., 540.);
    let printed = printing::prepare(vec![original.clone()], Kind::Presentation, &settings).unwrap();
    let p = &printed[0];
    let (w, h) = settings.size();
    assert_eq!((p.width, p.height), (w, h));
    let Draw::Rect {
        x, y, w: rw, h: rh, ..
    } = &p.draws[1]
    else {
        panic!()
    };
    assert!((*rw / *rh - 960. / 540.).abs() < 0.00001);
    assert!(*x >= 20. && *y >= 30. && *x + *rw <= w - 40. + 0.001 && *y + *rh <= h - 50. + 0.001);
    assert!((*x - 20. - (w - 60. - rw) / 2.).abs() < 0.001);
    assert!((*y - 30. - (h - 80. - rh) / 2.).abs() < 0.001);
    assert!(matches!(p.draws[0], Draw::Clip { .. }));
    assert!(matches!(
        p.draws.as_slice(),
        [.., Draw::EndClip, Draw::PrintPaper(_)]
    ));
    assert_eq!((original.width, original.height), (960., 540.));
    for kind in [Kind::Document, Kind::Spreadsheet] {
        let pages = printing::prepare(vec![original.clone()], kind, &settings).unwrap();
        assert_eq!((pages[0].width, pages[0].height), (960., 540.));
        assert_eq!(pages[0].draws.len(), 1);
    }
}
#[test]
fn portrait_landscape_and_mixed_slide_aspects_use_one_paper_and_reject_invalid_geometry() {
    for landscape in [false, true] {
        let settings = PrintSettings {
            landscape,
            ..Default::default()
        };
        let pages = printing::prepare(
            vec![page(960., 540.), page(540., 960.)],
            Kind::Presentation,
            &settings,
        )
        .unwrap();
        for p in pages {
            assert_eq!((p.width, p.height), settings.size());
            let Draw::Rect { x, y, w, h, .. } = p.draws[1] else {
                panic!()
            };
            assert!(
                x >= 36.
                    && y >= 36.
                    && x + w <= p.width - 36. + 0.001
                    && y + h <= p.height - 36. + 0.001
            );
        }
    }
    for settings in [
        PrintSettings {
            margin: f32::NAN,
            ..Default::default()
        },
        PrintSettings {
            margin: 500.,
            ..Default::default()
        },
        PrintSettings {
            margin: -1.,
            ..Default::default()
        },
        PrintSettings {
            custom_paper: Some([0., 600.]),
            ..Default::default()
        },
    ] {
        assert!(printing::prepare(vec![page(960., 540.)], Kind::Presentation, &settings).is_err());
    }
    assert!(
        printing::prepare(
            vec![page(f32::NAN, 540.)],
            Kind::Presentation,
            &PrintSettings::default()
        )
        .is_err()
    );
}
#[test]
fn native_pptx_print_layout_round_trips_and_keeps_other_properties() {
    let path = std::env::temp_dir().join(format!("wxele-native-print-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    doc.print.slide_handout = wxele::slides::Handout::Six;
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut presentation = package.get("ppt/presentation.xml").unwrap();
    presentation.remove("extLst");
    package.put("ppt/presentation.xml", &presentation);
    let part = "ppt/wxele-presProps1.xml";
    let types = package.get("[Content_Types].xml").unwrap();
    assert!(types.elements().any(|entry| {
        entry.attr("PartName") == Some("/ppt/wxele-presProps1.xml")
            && entry.attr("ContentType")
                == Some(
                    "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml",
                )
    }));
    let mut properties = package.get(part).unwrap();
    let print = properties.child_mut("prnPr").unwrap();
    assert_eq!(print.attr("prnWhat"), Some("handouts6"));
    print.set("frameSlides", "1");
    print.set("hiddenSlides", "true");
    print.set("scaleToFitPaper", "false");
    print.set("clrMode", "gray");
    package.put(part, &properties);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    assert_eq!(doc.print.slide_handout, wxele::slides::Handout::Six);
    assert!(doc.print.slide_print_frame);
    assert!(doc.print.slide_print_hidden);
    assert!(!doc.print.slide_print_fit);
    assert_eq!(doc.print.slide_print_color, SlidePrintColor::Grayscale);
    doc.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    doc.print.margin = 31.;
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut properties = package.get(part).unwrap();
    let print = properties.child("prnPr").unwrap();
    assert_eq!(print.attr("prnWhat"), Some("notes"));
    assert_eq!(print.attr("frameSlides"), Some("1"));
    assert_eq!(print.attr("hiddenSlides"), Some("true"));
    assert_eq!(print.attr("scaleToFitPaper"), Some("false"));
    assert_eq!(print.attr("clrMode"), Some("gray"));
    properties
        .child_mut("prnPr")
        .unwrap()
        .set("prnWhat", "handouts4");
    package.put(part, &properties);
    package.write(&path).unwrap();
    let changed = formats::open(&path).unwrap();
    assert_eq!(changed.print.slide_handout, wxele::slides::Handout::Four);
    assert_eq!(changed.print.margin, 31.);
    let mut presentation = package.get("ppt/presentation.xml").unwrap();
    presentation
        .child_mut("extLst")
        .unwrap()
        .child_mut("ext")
        .unwrap()
        .child_mut("settings")
        .unwrap()
        .remove_attribute("nativeHandout");
    package.put("ppt/presentation.xml", &presentation);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    assert_eq!(
        doc.print.slide_handout,
        wxele::slides::Handout::SpeakerNotes
    );
    doc.print.slide_print_hidden = false;
    doc.print.slide_print_fit = true;
    doc.print.slide_print_color = SlidePrintColor::BlackWhite;
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut properties = package.get(part).unwrap();
    assert_eq!(
        properties.child("prnPr").unwrap().attr("hiddenSlides"),
        Some("0")
    );
    assert!(!formats::open(&path).unwrap().print.slide_print_hidden);
    assert_eq!(
        properties.child("prnPr").unwrap().attr("clrMode"),
        Some("bw")
    );
    assert_eq!(
        properties.child("prnPr").unwrap().attr("scaleToFitPaper"),
        Some("1")
    );
    // External editors can reset the native option by omitting its attribute.
    properties
        .child_mut("prnPr")
        .unwrap()
        .remove_attribute("scaleToFitPaper");
    package.put(part, &properties);
    package.write(&path).unwrap();
    let reset = formats::open(&path).unwrap();
    assert!(!reset.print.slide_print_fit);
    assert_eq!(reset.print.margin, 31.);
    assert_eq!(reset.print.slide_print_color, SlidePrintColor::BlackWhite);

    let mut presentation = package.get("ppt/presentation.xml").unwrap();
    let settings = presentation
        .child_mut("extLst")
        .unwrap()
        .child_mut("ext")
        .unwrap()
        .child_mut("settings")
        .unwrap();
    settings.remove_attribute("nativeHandout");
    settings.children = vec![formats::Node::Text("{truncated".into())];
    package.put("ppt/presentation.xml", &presentation);
    package.write(&path).unwrap();
    let mut recovered = formats::open(&path).unwrap();
    assert_eq!(
        recovered.print.slide_handout,
        wxele::slides::Handout::SpeakerNotes
    );
    assert!(!recovered.print.slide_print_fit);
    assert_eq!(
        recovered.print.slide_print_color,
        SlidePrintColor::BlackWhite
    );
    assert!(
        recovered
            .warnings
            .iter()
            .any(|warning| warning.contains("標準の印刷設定"))
    );
    recovered.print.copies = 32768;
    formats::save(&mut recovered, &path).unwrap();
    let mut repaired = formats::open(&path).unwrap();
    assert_eq!(repaired.print.copies, 1);
    assert_eq!(
        repaired.print.slide_handout,
        wxele::slides::Handout::SpeakerNotes
    );
    formats::save(&mut repaired, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert_eq!(reopened.print, repaired.print);
    assert!(!reopened.warnings.iter().any(|warning| {
        warning.contains("標準の印刷設定") || warning.contains("範囲外")
    }));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn hidden_slide_print_setting_includes_notes_but_excludes_raw_slides() {
    let path = std::env::temp_dir().join(format!("wxele-hidden-print-{}.pptx", std::process::id()));
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    let mut hidden = slides[0].clone();
    hidden.hidden = true;
    hidden.title = "Hidden slide".into();
    hidden.notes = "Hidden slide notes".into();
    slides.push(hidden);
    doc.print.slide_print_hidden = true;
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    assert!(doc.print.slide_print_hidden);
    doc.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    let mut engine = TextEngine::default();
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    let scope = layout::PrintScope::Workbook;
    assert_eq!(
        layout::print_pages_for(&doc, &mut engine, scope)
            .unwrap()
            .len(),
        2
    );
    doc.print.slide_print_hidden = false;
    assert_eq!(
        layout::print_pages_for(&doc, &mut engine, scope)
            .unwrap()
            .len(),
        1
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn print_settings_survive_repeated_pptx_saves_without_changing_slide_size_or_foreign_extensions() {
    let path = std::env::temp_dir().join(format!("wxele-slide-paper-{}.pptx", std::process::id()));
    let mut d = Document::new(Kind::Presentation);
    assert!(d.print.landscape);
    formats::save(&mut d, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut root = package.get("ppt/presentation.xml").unwrap();
    let size = root.child("sldSz").unwrap().bytes();
    let ext = root.child_mut("extLst").unwrap();
    let mut foreign = ext.new_child("ext").with("uri", "urn:test:foreign");
    foreign.push(
        Element::new("custom:metadata")
            .with("xmlns:custom", "urn:test:metadata")
            .with("value", "kept"),
    );
    ext.push(foreign);
    package.put("ppt/presentation.xml", &root);
    package.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    d.print.paper = "Letter".into();
    d.print.landscape = false;
    d.print.margin = 24.;
    d.print.slide_handout = wxele::slides::Handout::Four;
    for _ in 0..3 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        assert_eq!(d.print.paper, "Letter");
        assert!(!d.print.landscape);
        assert_eq!(d.print.margin, 24.);
        assert_eq!(d.print.slide_handout, wxele::slides::Handout::Four);
        let root = Package::read(&path)
            .unwrap()
            .get("ppt/presentation.xml")
            .unwrap();
        assert_eq!(root.child("sldSz").unwrap().bytes(), size);
        let ext = root.child("extLst").unwrap();
        assert_eq!(
            ext.elements()
                .filter(|e| e.attr("uri") == Some("urn:wxele:presentation-print:1"))
                .count(),
            1
        );
        let foreign = ext
            .elements()
            .find(|e| e.attr("uri") == Some("urn:test:foreign"))
            .unwrap();
        assert_eq!(
            foreign.child("metadata").unwrap().attr("value"),
            Some("kept")
        );
    }
    let mut engine = TextEngine::default();
    let raw = layout::pages(&d, &mut engine).unwrap();
    assert_eq!((raw[0].width, raw[0].height), (720., 405.));
    let printed = printing::prepare(raw, Kind::Presentation, &d.print).unwrap();
    assert_eq!((printed[0].width, printed[0].height), (612., 792.));
    std::fs::remove_file(path).unwrap();
}
