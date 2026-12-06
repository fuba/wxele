use super::charts::{
    anchor_xml, drawing_skips_print, read_anchor, relpath, replace_drawing_anchor_geometry,
    set_drawing_skip_print,
};
use super::*;

const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

const MAX_TEXT_OFFSET: f32 = 4032.;

pub(super) fn drawing_text_offset(value: &str, signed: bool) -> Option<f32> {
    let value = value.trim();
    let points = value
        .parse::<i32>()
        .ok()
        .map(|emu| emu as f32 / 12_700.)
        .or_else(|| crate::paper::universal_points(value, None))?;
    let min = if signed { -MAX_TEXT_OFFSET } else { 0. };
    (min..=MAX_TEXT_OFFSET).contains(&points).then_some(points)
}

pub(super) fn drawing_text_measure(spacing: &Element) -> Option<DrawingTextMeasure> {
    let points = spacing
        .child_ns("spcPts", DRAWING_NS)
        .and_then(|node| node.attr("val"))
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|value| *value <= 158_400);
    if let Some(points) = points {
        return Some(DrawingTextMeasure::Points(points as f32 / 100.));
    }
    super::colors::drawing_percentage(spacing.child_ns("spcPct", DRAWING_NS)?.attr("val")?)
        .filter(|ratio| (0. ..=132.).contains(ratio))
        .map(|ratio| DrawingTextMeasure::Ratio(ratio as f32))
}

pub(super) fn drawing_line_spacing(spacing: &Element) -> Option<ParagraphLineSpacing> {
    Some(match drawing_text_measure(spacing)? {
        DrawingTextMeasure::Points(points) => ParagraphLineSpacing::Exact(points.max(0.1)),
        DrawingTextMeasure::Ratio(ratio) => ParagraphLineSpacing::Multiple(ratio.max(0.001)),
    })
}

pub(super) fn stroke_style(lines: &[Option<&Element>]) -> StrokeStyle {
    let cap = lines
        .iter()
        .flatten()
        .find_map(|line| match line.attr("cap")?.trim() {
            "flat" => Some(StrokeCap::Flat),
            "rnd" => Some(StrokeCap::Round),
            "sq" => Some(StrokeCap::Square),
            _ => None,
        });
    let mut joins = lines
        .iter()
        .flatten()
        .filter_map(|line| {
            line.elements().find(|element| {
                element.namespace_uri() == Some(DRAWING_NS)
                    && matches!(element.local(), "miter" | "round" | "bevel")
            })
        })
        .peekable();
    let join = joins.peek().map(|element| match element.local() {
        "round" => StrokeJoin::Round,
        "bevel" => StrokeJoin::Bevel,
        _ => StrokeJoin::Miter,
    });
    let miter_limit = joins
        .take_while(|element| element.local() == "miter")
        .find_map(|element| element.attr("lim"))
        .and_then(super::colors::drawing_percentage)
        .filter(|limit| *limit >= 1. && *limit <= f64::from(i32::MAX) / 100_000.)
        .map(|limit| limit as f32);
    StrokeStyle {
        cap,
        join,
        miter_limit,
        ..Default::default()
    }
}

pub(super) fn write_stroke_style(line: &mut Element, style: StrokeStyle) {
    write_stroke_style_xml(line, style, None, false);
}

fn write_stroke_style_xml(
    line: &mut Element,
    style: StrokeStyle,
    previous: Option<StrokeStyle>,
    declare_namespace: bool,
) {
    if previous.is_none_or(|old| old.cap != style.cap) {
        if let Some(cap) = style.cap {
            line.set(
                "cap",
                match cap {
                    StrokeCap::Flat => "flat",
                    StrokeCap::Round => "rnd",
                    StrokeCap::Square => "sq",
                },
            );
        } else {
            line.remove_attribute("cap");
        }
    }
    if previous.is_some_and(|old| old.join == style.join && old.miter_limit == style.miter_limit) {
        return;
    }
    line.children.retain(|node| {
        !matches!(node, Node::Element(element)
        if element.namespace_uri() == Some(DRAWING_NS)
            && matches!(element.local(), "miter" | "round" | "bevel"))
    });
    let mut join = match style.join {
        Some(StrokeJoin::Bevel) => Element::new("a:bevel"),
        Some(StrokeJoin::Round) => Element::new("a:round"),
        Some(StrokeJoin::Miter) | None if style.join.is_some() || style.miter_limit.is_some() => {
            let mut join = Element::new("a:miter");
            if let Some(limit) = style.miter_limit {
                join.set("lim", &((limit * 100_000.).round() as i32).to_string());
            }
            join
        }
        _ => return,
    };
    if declare_namespace {
        join.set("xmlns:a", DRAWING_NS);
    }
    let position = line
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(element)
        if matches!(element.local(), "headEnd" | "tailEnd" | "extLst"))
        })
        .unwrap_or(line.children.len());
    line.children.insert(position, Node::Element(join));
}

pub(super) fn theme(p: &Package) -> BTreeMap<String, [u8; 3]> {
    theme_colors(p.get(&super::colors::theme_part(p)).ok().as_ref())
}

fn theme_colors(theme: Option<&Element>) -> BTreeMap<String, [u8; 3]> {
    let mut colors = BTreeMap::from([
        ("dk1".into(), [0, 0, 0]),
        ("lt1".into(), [255, 255, 255]),
        ("accent1".into(), [68, 114, 196]),
        ("accent2".into(), [237, 125, 49]),
    ]);
    for (i, color) in CHART_COLORS.into_iter().enumerate() {
        colors.insert(format!("accent{}", i + 1), color);
    }
    if let Some(scheme) = theme
        .and_then(|root| root.child("themeElements"))
        .and_then(|e| e.child("clrScheme"))
    {
        for e in scheme.elements() {
            if let Some(c) = e.elements().next()
                && let Some(rgb) = super::colors::drawing_palette_color(c)
            {
                colors.insert(e.local().into(), rgb);
            }
        }
    }
    for (alias, name) in [
        ("bg1", "lt1"),
        ("tx1", "dk1"),
        ("bg2", "lt2"),
        ("tx2", "dk2"),
    ] {
        if let Some(c) = colors.get(name).copied() {
            colors.insert(alias.into(), c);
        }
    }
    colors
}

#[test]
fn sheet_theme_colors_resolve_hsl_and_linear_rgb() {
    let theme = super::xml::parse(format!(r#"<a:theme xmlns:a="{DRAWING_NS}">
        <a:themeElements><a:clrScheme>
          <a:dk1><a:hslClr hue="7200000" sat="100%" lum="50%"/></a:dk1>
          <a:accent1><a:scrgbClr r="100%" g="0%" b="0%"><a:shade val="50%"/></a:scrgbClr></a:accent1>
        </a:clrScheme></a:themeElements></a:theme>"#).as_bytes()).unwrap();
    let palette = theme_colors(Some(&theme));
    assert_eq!(palette["tx1"], [0, 255, 0]);
    assert_eq!(palette["accent1"], [127, 0, 0]);
    let mut package = Package::default();
    package.put("xl/theme/theme1.xml", &theme);
    let cells = super::colors::WorkbookColors::read(&package, None);
    for (index, name) in [("1", "tx1"), ("4", "accent1")] {
        let color = Element::new("color").with("theme", index);
        assert_eq!(cells.resolve(&color, [0; 3]), palette[name]);
    }
}
pub(super) fn color(e: &Element, colors: &BTreeMap<String, [u8; 3]>) -> Option<[u8; 4]> {
    color_with_placeholder(e, colors, None)
}

fn drawing_color_node(e: &Element) -> Option<&Element> {
    e.elements().find(|c| {
        matches!(
            c.local(),
            "srgbClr" | "schemeClr" | "sysClr" | "hslClr" | "scrgbClr" | "prstClr"
        )
    })
}

fn color_with_placeholder(
    e: &Element,
    colors: &BTreeMap<String, [u8; 3]>,
    placeholder: Option<[u8; 4]>,
) -> Option<[u8; 4]> {
    let c = drawing_color_node(e)?;
    let normalize = |rgb: [u8; 3]| rgb.map(|channel| f64::from(channel) / 255.);
    let (rgb, alpha) = if c.local() == "schemeClr" {
        match c.attr("val")? {
            "phClr" => {
                let [r, g, b, a] = placeholder?;
                (normalize([r, g, b]), f64::from(a) / 255.)
            }
            key => (normalize(*colors.get(key)?), 1.),
        }
    } else {
        (super::colors::drawing_rgb(c)?, 1.)
    };
    let rgba = |[r, g, b]: [f64; 3], alpha| [r, g, b, alpha];
    if let Some((rgb, alpha)) = super::colors::drawing_transforms(c, (rgb, alpha)) {
        return Some(rgba(rgb, alpha).map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
    }
    let mut out = rgba(rgb, alpha).map(|v| v * 255.);
    for transform in c.elements() {
        let v = transform
            .attr("val")
            .and_then(super::colors::drawing_percentage)
            .unwrap_or(1.);
        match transform.local() {
            "alpha" => out[3] = 255. * v,
            "alphaMod" => out[3] *= v,
            "alphaOff" => out[3] += 255. * v,
            "lumMod" | "shade" => {
                for c in &mut out[..3] {
                    *c *= v
                }
            }
            "lumOff" => {
                for c in &mut out[..3] {
                    *c += 255. * v
                }
            }
            "tint" => {
                for c in &mut out[..3] {
                    *c = *c * v + 255. * (1. - v)
                }
            }
            _ => {}
        }
    }
    Some(out.map(|v| v.clamp(0., 255.).round() as u8))
}
fn paint(e: &Element, colors: &BTreeMap<String, [u8; 3]>) -> Option<[u8; 4]> {
    e.child("solidFill").and_then(|e| color(e, colors))
}

fn line_paint(
    lines: [Option<&Element>; 2],
    reference: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
) -> Option<[u8; 4]> {
    let placeholder = reference.and_then(|reference| color(reference, colors));
    let inherited = lines[1].and_then(|line| line.child("solidFill"));
    for line in lines.into_iter().flatten() {
        if line.child("noFill").is_some() {
            return None;
        }
        if let Some(fill) = line.child("solidFill") {
            return solid_fill_color(fill, inherited, colors, placeholder);
        }
    }
    placeholder
}

fn solid_fill_color(
    fill: &Element,
    inherited: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    placeholder: Option<[u8; 4]>,
) -> Option<[u8; 4]> {
    let source = std::iter::once(fill)
        .chain(inherited)
        .find(|source| drawing_color_node(source).is_some());
    match source {
        Some(source) => color_with_placeholder(source, colors, placeholder),
        None => {
            let [r, g, b] = colors.get("bg1").copied().unwrap_or([255; 3]);
            Some([r, g, b, 255])
        }
    }
}

#[test]
fn shape_line_paint_resolves_theme_placeholder_and_explicit_overrides() {
    let colors = BTreeMap::new();
    let mut reference = Element::new("a:lnRef").with("idx", "1");
    reference.push(Element::new("a:srgbClr").with("val", "804020"));
    let mut theme = Element::new("a:ln");
    let mut fill = Element::new("a:solidFill");
    let mut placeholder = Element::new("a:schemeClr").with("val", "phClr");
    placeholder.push(Element::new("a:shade").with("val", "50%"));
    fill.push(placeholder);
    theme.push(fill);
    assert_eq!(
        line_paint([None, Some(&theme)], Some(&reference), &colors),
        Some([64, 32, 16, 255])
    );
    let mut local = Element::new("a:ln");
    local.push(Element::new("a:solidFill"));
    assert_eq!(
        line_paint([Some(&local), Some(&theme)], Some(&reference), &colors),
        Some([64, 32, 16, 255])
    );
    local.remove("solidFill");
    local.push(Element::new("a:noFill"));
    assert_eq!(
        line_paint([Some(&local), Some(&theme)], Some(&reference), &colors),
        None
    );
    theme.remove("solidFill");
    theme.push(Element::new("a:noFill"));
    assert_eq!(
        line_paint([None, Some(&theme)], Some(&reference), &colors),
        None
    );
    let mut local = Element::new("a:ln");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "00FF00"));
    local.push(fill);
    assert_eq!(
        line_paint([Some(&local), Some(&theme)], Some(&reference), &colors),
        Some([0, 255, 0, 255])
    );
}
fn theme_effect_style<'a>(reference: &Element, theme: Option<&'a Element>) -> Option<&'a Element> {
    let index = reference
        .attr("idx")?
        .parse::<usize>()
        .ok()?
        .checked_sub(1)?;
    theme?
        .child_ns("themeElements", DRAWING_NS)?
        .child_ns("fmtScheme", DRAWING_NS)?
        .child_ns("effectStyleLst", DRAWING_NS)?
        .elements()
        .filter(|e| e.local() == "effectStyle" && e.namespace_uri() == Some(DRAWING_NS))
        .nth(index)
}

fn theme_fill_style<'a>(reference: &Element, theme: Option<&'a Element>) -> Option<&'a Element> {
    let index = reference.attr("idx")?.parse::<usize>().ok()?;
    let (list, index) = if index >= 1001 {
        ("bgFillStyleLst", index - 1001)
    } else if (1..=999).contains(&index) {
        ("fillStyleLst", index - 1)
    } else {
        return None;
    };
    theme?
        .child_ns("themeElements", DRAWING_NS)?
        .child_ns("fmtScheme", DRAWING_NS)?
        .child_ns(list, DRAWING_NS)?
        .elements()
        .filter(|fill| fill.namespace_uri() == Some(DRAWING_NS))
        .nth(index)
}

#[test]
fn sheet_picture_bullet_keeps_its_relationship_and_size_after_paragraph_edit() {
    use image::ImageEncoder;
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    sheets[0].shapes.push(Shape::new(
        "Picture bullet",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 160.,
            height: 70.,
        },
        0,
    ));
    let mut package = super::xlsx::write(&source).unwrap();
    let part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/drawings/wxele-drawing") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = package.get(&part).unwrap();
    let p = drawing
        .elements_mut()
        .find_map(|anchor| anchor.child_mut("sp"))
        .unwrap()
        .child_mut("txBody")
        .unwrap()
        .child_mut("p")
        .unwrap();
    let properties = p.child_mut("pPr").unwrap();
    properties.push(Element::new("a:buSzPts").with("val", "3200"));
    properties.push(super::xml::parse(format!(r#"<a:buBlip xmlns:a="{DRAWING_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><a:blip r:embed="testBullet"/></a:buBlip>"#).as_bytes()).unwrap());
    package.put(&part, &drawing);
    let media = "xl/media/test-bullet.png";
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[255, 0, 0, 255, 255, 0, 0, 255],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    package.parts.insert(media.into(), png.clone());
    super::add_type(&mut package, media, "image/png").unwrap();
    let mut relationships = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    relationships.push(
        Element::new("Relationship")
            .with("Id", "testBullet")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            )
            .with("Target", "../media/test-bullet.png"),
    );
    package.put(&relpath(&part), &relationships);
    let mut doc = super::xlsx::read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].shapes[0].text[0].format.indent.left = 72.;
    let saved = super::xlsx::write(&doc).unwrap();
    assert_eq!(saved.parts[media], png);
    let mut reopened = super::xlsx::read(saved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let format = &sheets[0].shapes[0].text[0].format;
    assert_eq!(format.indent.left, 72.);
    assert!(matches!(
        format.drawing_bullet,
        Some(DrawingBullet::Image {
            size: Some(DrawingTextMeasure::Points(32.)),
            ..
        })
    ));
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw, crate::layout::Draw::Image { w, h, .. } if *w == 64. && *h == 32.
            ))
    );
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    GroupTextAlignment {
        picture_bullet_sizes: [(0, DrawingTextMeasure::Ratio(0.75))].into(),
        ..Default::default()
    }
    .apply(&mut sheets[0].shapes[0]);
    let saved = super::xlsx::write(&reopened).unwrap();
    assert_eq!(saved.parts[media], png);
    let resized = super::xlsx::read(saved).unwrap();
    let Content::Sheets(sheets) = &resized.content else {
        unreachable!()
    };
    assert!(matches!(
        sheets[0].shapes[0].text[0].format.drawing_bullet,
        Some(DrawingBullet::Image {
            size: Some(DrawingTextMeasure::Ratio(0.75)),
            ..
        })
    ));
}

#[test]
fn shape_text_rotation_does_not_hide_or_rewrite_the_shape() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    sheets[0].shapes.push(Shape::new(
        "Rotation",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 100.,
            height: 40.,
        },
        0,
    ));
    let base = super::xlsx::write(&source).unwrap();
    let part = base
        .parts
        .keys()
        .find(|part| part.starts_with("xl/drawings/wxele-drawing") && part.ends_with(".xml"))
        .unwrap();
    for (value, expected) in [(" 5400000 ", Some(5_400_000)), ("invalid", None)] {
        let mut package = base.clone();
        let mut drawing = package.get(part).unwrap();
        let text_body = |drawing: &Element| {
            drawing
                .elements()
                .find_map(|anchor| anchor.child("sp"))
                .and_then(|shape| shape.child("txBody"))
                .unwrap()
                .clone()
        };
        let body = drawing
            .elements_mut()
            .find_map(|anchor| anchor.child_mut("sp"))
            .unwrap()
            .child_mut("txBody")
            .unwrap();
        body.child_mut("bodyPr").unwrap().set("rot", value);
        let original_body = text_body(&drawing);
        package.put(part, &drawing);
        let mut loaded = super::xlsx::read(package).unwrap();
        let Content::Sheets(sheets) = &mut loaded.content else {
            unreachable!()
        };
        let shape = &mut sheets[0].shapes[0];
        assert_eq!(shape.text_rotation, expected);
        assert_eq!(shape.text_layout_unsupported, expected.is_none());
        assert_eq!(shape.text[0].text, "図形");
        shape.fill = Some([12, 60, 90, 255]);
        let pages =
            crate::layout::pages(&loaded, &mut crate::layout::TextEngine::default()).unwrap();
        assert!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| { matches!(draw, crate::layout::Draw::Glyph(_)) })
        );
        assert!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| matches!(
                    draw,
                    crate::layout::Draw::Path {
                        fill: Some([12, 60, 90, 255]),
                        ..
                    }
                ))
        );
        let saved = super::xlsx::write(&loaded).unwrap();
        assert_eq!(
            text_body(&saved.get(part).unwrap()).bytes(),
            original_body.bytes()
        );
    }
}

#[test]
fn sheet_shape_paragraph_uses_drawingml_spacing_children_only() {
    let shape = super::xml::parse(
        format!(r#"<sp xmlns:a="{DRAWING_NS}" xmlns:e="urn:other">
            <nvSpPr><cNvPr id="1"/></nvSpPr><spPr><a:prstGeom prst="rect"/></spPr>
            <txBody><a:bodyPr/><a:p><a:pPr marL=" 24pt " indent=" -152400 " defTabSz=" 36pt ">
                <e:lnSpc><e:spcPts val="1200"/></e:lnSpc>
                <a:lnSpc><e:spcPts val="1300"/><a:spcPts val=" 2400 "/></a:lnSpc>
                <a:spcBef><a:spcPct val="25%"/></a:spcBef>
                <a:spcAft><a:spcPts val=" 600 "/></a:spcAft>
                <e:tabLst><e:tab pos="12700"/></e:tabLst>
                <a:tabLst><e:tab pos="25400"/><a:tab pos=" 72pt " algn="r"/></a:tabLst>
            </a:pPr><a:r><a:t>印刷</a:t></a:r></a:p></txBody>
        </sp>"#).as_bytes(),
    )
    .unwrap();
    let [width, height] = [100., 60.];
    let shape = parse_shape(
        &shape,
        &BTreeMap::new(),
        ShapeResources {
            theme: None,
            group_fill: None,
            images: (
                "xl/drawings/drawing1.xml",
                &Element::new("Relationships"),
                &Package::default(),
            ),
        },
        DrawingAnchor::Absolute {
            x: 0.,
            y: 0.,
            width,
            height,
        },
        [width, height],
        0,
        false,
    )
    .unwrap();
    let format = &shape.text[0].format;
    assert_eq!(
        format.line,
        Some(ParagraphLineSpacing::Exact(24.))
    );
    assert_eq!(
        format.drawing_spacing,
        [Some(DrawingTextMeasure::Ratio(0.25)), Some(DrawingTextMeasure::Points(6.))]
    );
    assert_eq!(format.indent.left, 24.);
    assert_eq!(format.indent.first_line, -12.);
    assert_eq!(format.drawing_tab_interval, Some(36.));
    assert_eq!(format.tabs.len(), 1);
    assert_eq!(format.tabs[0].position, 72.);
    assert_eq!(format.tabs[0].alignment, TabAlignment::End);
}

#[test]
fn sheet_shape_theme_picture_uses_themes_relationships() {
    use image::ImageEncoder;
    let mut package = Package::default();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[255, 0, 0, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    package
        .parts
        .insert("xl/media/theme.png".into(), png.clone());
    package.parts.insert("xl/theme/_rels/theme1.xml.rels".into(), br#"
        <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
          <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/theme.png"/>
        </Relationships>"#.to_vec());
    let theme = super::xml::parse(format!(r#"
        <a:theme xmlns:a="{DRAWING_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
          <a:themeElements><a:fmtScheme><a:fillStyleLst><a:blipFill>
            <a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch>
          </a:blipFill></a:fillStyleLst><a:lnStyleLst><a:ln w="25400" cap="rnd"><a:solidFill>
            <a:srgbClr val="000000"/></a:solidFill><a:prstDash val="dash"/><a:bevel/><a:tailEnd type="triangle"/>
          </a:ln></a:lnStyleLst></a:fmtScheme></a:themeElements>
        </a:theme>"#).as_bytes()).unwrap();
    let shape = super::xml::parse(
        format!(
            r#"
        <sp xmlns:a="{DRAWING_NS}"><nvSpPr><cNvPr id="1"/></nvSpPr>
          <spPr><a:prstGeom prst="rect"/></spPr><style><a:fillRef idx="1"/></style>
        </sp>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let relationships = Element::new("Relationships");
    let shape = parse_shape(
        &shape,
        &BTreeMap::new(),
        ShapeResources {
            theme: Some(&theme),
            group_fill: None,
            images: ("xl/drawings/drawing1.xml", &relationships, &package),
        },
        DrawingAnchor::Absolute {
            x: 0.,
            y: 0.,
            width: 100.,
            height: 40.,
        },
        [100., 40.],
        0,
        false,
    )
    .unwrap();
    assert_eq!(shape.picture_fill.unwrap().data.as_ref(), &png);

    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let mut shape = Shape::new(
        "Theme image",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 100.,
            height: 40.,
        },
        0,
    );
    shape.text.clear();
    sheets[0].shapes.push(shape);
    let mut workbook = super::xlsx::write(&book).unwrap();
    workbook.parts.extend(package.parts);
    workbook.put("xl/theme/theme1.xml", &theme);
    let part = workbook
        .parts
        .keys()
        .find(|part| part.starts_with("xl/drawings/wxele-drawing") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = workbook.get(&part).unwrap();
    let shape = drawing
        .elements_mut()
        .find_map(|anchor| anchor.child_mut("sp"))
        .unwrap();
    let properties = shape.child_mut("spPr").unwrap();
    properties.remove("solidFill");
    properties.remove("noFill");
    properties.remove("ln");
    let mut line = Element::new("a:ln");
    line.push(Element::new("a:solidFill"));
    properties.push(line);
    shape.remove("style");
    let mut style = Element::new("xdr:style");
    style.push(Element::new("a:fillRef").with("idx", "1"));
    style.push(Element::new("a:lnRef").with("idx", "1"));
    shape.push(style);
    workbook.put(&part, &drawing);

    let book = super::xlsx::read(workbook).unwrap();
    let saved = super::xlsx::write(&book).unwrap();
    let reopened = super::xlsx::read(saved).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    let pages = crate::layout::pages(&reopened, &mut engine).unwrap();
    let (_, _, rgba) = engine.raster(&pages[0], 1.);
    assert!(rgba.chunks_exact(4).any(|pixel| pixel == [255, 0, 0, 255]));

    let mut edited = reopened;
    let Content::Sheets(sheets) = &mut edited.content else {
        unreachable!()
    };
    sheets[0].shapes[0].picture_fill = None;
    sheets[0].shapes[0].fill = Some([0, 128, 0, 255]);
    let stroke = sheets[0].shapes[0].stroke.as_mut().unwrap();
    assert_eq!(stroke.color, [0, 0, 0, 255]);
    assert_eq!(stroke.dash, [8., 6.]);
    assert_eq!(stroke.style.cap, Some(StrokeCap::Round));
    assert_eq!(stroke.style.join, Some(StrokeJoin::Bevel));
    stroke.width = 3.;
    stroke.dash = vec![12., 9.];
    stroke.color = [64, 32, 16, 255];
    stroke.style.join = Some(StrokeJoin::Miter);
    stroke.style.miter_limit = Some(2.);
    let resized = super::xlsx::write(&edited).unwrap();
    let drawing = resized.get(&part).unwrap();
    let shape = drawing
        .elements()
        .find_map(|anchor| anchor.child("sp"))
        .unwrap();
    let line = shape
        .child("spPr")
        .unwrap()
        .child_ns("ln", DRAWING_NS)
        .unwrap();
    assert!(line.child("prstDash").is_none());
    assert!(line.child("custDash").is_none());
    assert_eq!(line.attr("cap"), None);
    assert_eq!(line.child("miter").unwrap().attr("lim"), Some("200000"));
    let mut edited = super::xlsx::read(resized).unwrap();
    let Content::Sheets(sheets) = &mut edited.content else {
        unreachable!()
    };
    let stroke = sheets[0].shapes[0].stroke.as_mut().unwrap();
    assert_eq!(stroke.width, 3.);
    assert_eq!(stroke.color, [64, 32, 16, 255]);
    assert_eq!(stroke.dash, [12., 9.]);
    assert_eq!(stroke.style.cap, Some(StrokeCap::Round));
    assert_eq!(stroke.style.join, Some(StrokeJoin::Miter));
    stroke.dash.clear();
    assert_eq!(
        sheets[0].shapes[0].line_ends[1].as_ref().unwrap().kind,
        "triangle"
    );
    sheets[0].shapes[0].line_ends[1] = None;
    let edited = super::xlsx::read(super::xlsx::write(&edited).unwrap()).unwrap();
    let Content::Sheets(sheets) = &edited.content else {
        unreachable!()
    };
    assert!(sheets[0].shapes[0].stroke.as_ref().unwrap().dash.is_empty());
    assert!(sheets[0].shapes[0].line_ends[1].is_none());
    let pages = crate::layout::pages(&edited, &mut engine).unwrap();
    let (_, _, rgba) = engine.raster(&pages[0], 1.);
    assert!(rgba.chunks_exact(4).any(|pixel| pixel == [0, 128, 0, 255]));
    assert!(!rgba.chunks_exact(4).any(|pixel| pixel == [255, 0, 0, 255]));
}

#[test]
fn sheet_shape_theme_fill_resolves_gradient_and_local_override() {
    let theme = super::xml::parse(format!(r#"
        <a:theme xmlns:a="{DRAWING_NS}"><a:themeElements><a:fmtScheme><a:bgFillStyleLst>
            <a:gradFill><a:gsLst><a:gs pos="0%"><a:schemeClr val="phClr"/></a:gs>
            <a:gs pos="100%"><a:srgbClr val="FFFFFF"/></a:gs></a:gsLst><a:lin ang="0"/><a:tileRect l="0%"/></a:gradFill>
        </a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#).as_bytes()).unwrap();
    let package = Package::default();
    let relationships = Element::new("Relationships");
    for (local, has_gradient) in [("", true), ("<a:noFill/>", false)] {
        let shape = super::xml::parse(
            format!(
                r#"
            <sp xmlns:a="{DRAWING_NS}"><nvSpPr><cNvPr id="1"/></nvSpPr>
            <spPr><a:prstGeom prst="rect"/>{local}</spPr>
            <style><a:fillRef idx="1001"><a:srgbClr val="008000"/></a:fillRef></style></sp>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let shape = parse_shape(
            &shape,
            &BTreeMap::new(),
            ShapeResources {
                theme: Some(&theme),
                group_fill: None,
                images: ("", &relationships, &package),
            },
            DrawingAnchor::Absolute {
                x: 0.,
                y: 0.,
                width: 100.,
                height: 40.,
            },
            [100., 40.],
            0,
            false,
        )
        .unwrap();
        assert_eq!(shape.fill, None);
        assert_eq!(shape.gradient_fill.is_some(), has_gradient);
    }
}

#[test]
fn sheet_shape_solid_fill_inherits_theme_color_and_respects_overrides() {
    let theme = super::xml::parse(
        format!(
            r#"
        <a:theme xmlns:a="{DRAWING_NS}"><a:themeElements><a:fmtScheme><a:fillStyleLst>
            <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
            <a:gradFill/>
        </a:fillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let colors = BTreeMap::from([("bg1".into(), [210, 220, 230])]);
    let package = Package::default();
    let relationships = Element::new("Relationships");
    for (index, local, expected) in [
        (1, "", Some([255, 0, 0, 255])),
        (1, "<a:solidFill/>", Some([255, 0, 0, 255])),
        (
            1,
            "<a:solidFill><a:srgbClr val='0000FF'/></a:solidFill>",
            Some([0, 0, 255, 255]),
        ),
        (1, "<a:noFill/>", None),
        (2, "<a:solidFill/>", Some([210, 220, 230, 255])),
    ] {
        let node = super::xml::parse(
            format!(
                r#"
            <sp xmlns:a="{DRAWING_NS}"><nvSpPr><cNvPr id="1"/></nvSpPr>
            <spPr><a:prstGeom prst="rect"/>{local}</spPr>
            <style><a:fillRef idx="{index}"><a:srgbClr val="FF0000"/></a:fillRef></style>
            </sp>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let shape = parse_shape(
            &node,
            &colors,
            ShapeResources {
                theme: Some(&theme),
                group_fill: None,
                images: ("", &relationships, &package),
            },
            DrawingAnchor::Absolute {
                x: 0.,
                y: 0.,
                width: 100.,
                height: 40.,
            },
            [100., 40.],
            0,
            false,
        )
        .unwrap();
        assert_eq!(shape.fill, expected, "{local}");
        if let Some(expected) = expected {
            let mut book = Document::new(Kind::Spreadsheet);
            let Content::Sheets(sheets) = &mut book.content else {
                unreachable!()
            };
            sheets[0].shapes.push(shape);
            let mut engine = crate::layout::TextEngine::default();
            let pages = crate::layout::pages(&book, &mut engine).unwrap();
            let (_, _, pixels) = engine.raster(&pages[0], 1.);
            assert!(pixels.chunks_exact(4).any(|pixel| pixel == expected));
        }
    }
}

fn shape_effects<'a>(
    shape: &Element,
    sp: &'a Element,
    colors: &BTreeMap<String, [u8; 3]>,
    theme: Option<&'a Element>,
) -> Option<(&'a Element, Option<[u8; 4]>)> {
    Some(
        if let Some(effects) = sp.child_ns("effectLst", DRAWING_NS) {
            (effects, None)
        } else {
            if sp.child_ns("effectDag", DRAWING_NS).is_some() {
                return None;
            }
            let reference = shape.child("style")?.child_ns("effectRef", DRAWING_NS)?;
            let effects =
                theme_effect_style(reference, theme)?.child_ns("effectLst", DRAWING_NS)?;
            (effects, color(reference, colors))
        },
    )
}

fn shape_glow(
    effects: Option<(&Element, Option<[u8; 4]>)>,
    colors: &BTreeMap<String, [u8; 3]>,
) -> Option<ShapeGlow> {
    let (effects, placeholder) = effects?;
    let glow = effects.child_ns("glow", DRAWING_NS)?;
    let radius = glow.attr("rad")?.trim().parse::<i64>().ok()? as f32 / 12_700.;
    (0. ..=144.).contains(&radius).then_some(())?;
    Some(ShapeGlow {
        radius,
        color: color_with_placeholder(glow, colors, placeholder)?,
    })
}

pub(super) fn outer_shadow(
    effects: Option<(&Element, Option<[u8; 4]>)>,
    colors: &BTreeMap<String, [u8; 3]>,
) -> Option<ShapeShadow> {
    let (effects, placeholder) = effects?;
    let shadow = effects.child_ns("outerShdw", DRAWING_NS)?;
    let number = |name, default| {
        shadow
            .attr(name)
            .map_or(Some(default), |v| v.trim().parse::<i64>().ok())
    };
    let scale = ["sx", "sy"].map(|name| {
        shadow
            .attr(name)
            .map_or(Some(1.), super::colors::drawing_percentage)
            .map(|value| value as f32)
            .filter(|value| value.is_finite())
    });
    let scale = [scale[0]?, scale[1]?];
    let skew_angle = |name| {
        let degrees = number(name, 0)? as f32 / 60_000.;
        (-85. ..=85.)
            .contains(&degrees)
            .then(|| degrees.to_radians().tan())
    };
    let skew = [skew_angle("kx")?, skew_angle("ky")?];
    let alignment = match shadow.attr("algn").unwrap_or("b") {
        "tl" => [0., 0.],
        "t" => [0.5, 0.],
        "tr" => [1., 0.],
        "l" => [0., 0.5],
        "ctr" => [0.5, 0.5],
        "r" => [1., 0.5],
        "bl" => [0., 1.],
        "b" => [0.5, 1.],
        "br" => [1., 1.],
        _ => return None,
    };
    let distance = number("dist", 0)? as f32 / 12_700.;
    let blur = number("blurRad", 0)? as f32 / 12_700.;
    if !(0. ..=1000.).contains(&distance) || !(0. ..=144.).contains(&blur) {
        return None;
    }
    let angle = (number("dir", 0)?.rem_euclid(21_600_000) as f32 / 60_000.).to_radians();
    Some(ShapeShadow {
        offset: [distance * angle.cos(), distance * angle.sin()],
        scale,
        skew,
        alignment,
        blur,
        color: color_with_placeholder(shadow, colors, placeholder)?,
        rotate_with_shape: !matches!(
            shadow.attr("rotWithShape").map(str::trim),
            Some("0" | "false")
        ),
    })
}

#[test]
fn sheet_shape_shadow_accepts_percentage_scale() {
    let effects = super::xml::parse(format!(r#"
        <d:effectLst xmlns:d="{DRAWING_NS}">
            <d:outerShdw sx="-50%" sy="125%" dist=" 25400 " dir=" 5400000 " blurRad=" 12700 " kx=" 600000 ">
                <d:srgbClr val="112233"/>
            </d:outerShdw>
        </d:effectLst>"#).as_bytes()).unwrap();
    let shadow = outer_shadow(Some((&effects, None)), &BTreeMap::new()).unwrap();
    assert_eq!(shadow.scale, [-0.5, 1.25]);
    assert_eq!(shadow.color, [17, 34, 51, 255]);
    assert!(shadow.offset[0].abs() < 0.0001);
    assert_eq!(shadow.offset[1], 2.);
    assert_eq!(shadow.blur, 1.);
    assert!((shadow.skew[0] - 10_f32.to_radians().tan()).abs() < 0.0001);
}

fn shape_node(node: &Element) -> Option<&Element> {
    node.child("sp").or_else(|| node.child("cxnSp"))
}
fn source_id(node: &Element) -> Option<&str> {
    let shape = shape_node(node)?;
    shape
        .child("nvSpPr")
        .or_else(|| shape.child("nvCxnSpPr"))?
        .child("cNvPr")?
        .attr("id")
}

pub(super) fn detach_removed_connections(
    drawing: &mut Element,
    removed: &std::collections::BTreeSet<u32>,
) {
    if removed.is_empty() {
        return;
    }
    for child in drawing.elements_mut() {
        match child.local() {
            "oneCellAnchor" | "twoCellAnchor" | "absoluteAnchor" | "grpSp" => {
                detach_removed_connections(child, removed);
            }
            "cxnSp" => {
                let Some(connection) = child
                    .child_mut("nvCxnSpPr")
                    .and_then(|props| props.child_mut("cNvCxnSpPr"))
                else {
                    continue;
                };
                connection.children.retain(|node| {
                    !matches!(node, Node::Element(endpoint)
                        if matches!(endpoint.local(), "stCxn" | "endCxn")
                        && endpoint.attr("id").and_then(|id| id.parse::<u32>().ok())
                            .is_some_and(|id| removed.contains(&id)))
                });
            }
            _ => {}
        }
    }
}

fn guide_value(guides: &BTreeMap<&str, f64>, token: &str) -> Option<f64> {
    guides
        .get(token)
        .copied()
        .or_else(|| token.parse::<f64>().ok().filter(|v| v.is_finite()))
}

fn guide_elements<'a>(custom: &'a Element, list: &str) -> impl Iterator<Item = &'a Element> {
    custom.child(list).into_iter().flat_map(Element::elements)
}

fn guide_formula(guide: &Element) -> Result<(&str, &str)> {
    Ok((
        guide.attr("name").ok_or("図形ガイド名がありません")?,
        guide.attr("fmla").ok_or("図形ガイド式がありません")?,
    ))
}

const ANGLE_GUIDES: [(&str, f64); 7] = [
    ("cd2", 10_800_000.),
    ("cd4", 5_400_000.),
    ("cd8", 2_700_000.),
    ("3cd4", 16_200_000.),
    ("3cd8", 8_100_000.),
    ("5cd8", 13_500_000.),
    ("7cd8", 18_900_000.),
];

fn geometry_guides<'a>(
    formulas: impl IntoIterator<Item = Result<(&'a str, &'a str)>>,
    w: f64,
    h: f64,
) -> Result<BTreeMap<&'a str, f64>> {
    let (ss, ls) = (w.min(h), w.max(h));
    let mut guides = BTreeMap::from([
        ("l", 0.),
        ("t", 0.),
        ("r", w),
        ("b", h),
        ("w", w),
        ("h", h),
        ("hc", w / 2.),
        ("vc", h / 2.),
        ("ss", ss),
        ("ls", ls),
        ("wd2", w / 2.),
        ("wd3", w / 3.),
        ("wd4", w / 4.),
        ("wd5", w / 5.),
        ("wd6", w / 6.),
        ("wd8", w / 8.),
        ("wd10", w / 10.),
        ("wd12", w / 12.),
        ("wd32", w / 32.),
        ("hd2", h / 2.),
        ("hd3", h / 3.),
        ("hd4", h / 4.),
        ("hd5", h / 5.),
        ("hd6", h / 6.),
        ("hd8", h / 8.),
        ("hd10", h / 10.),
        ("ssd2", ss / 2.),
        ("ssd4", ss / 4.),
        ("ssd6", ss / 6.),
        ("ssd8", ss / 8.),
        ("ssd16", ss / 16.),
        ("ssd32", ss / 32.),
    ]);
    guides.extend(ANGLE_GUIDES);
    evaluate_guides(formulas, guides)
}

fn evaluate_guides<'a>(
    formulas: impl IntoIterator<Item = Result<(&'a str, &'a str)>>,
    mut guides: BTreeMap<&'a str, f64>,
) -> Result<BTreeMap<&'a str, f64>> {
    let radians = |angle: f64| (angle / 60_000.).to_radians();
    for formula in formulas {
        let (name, formula) = formula?;
        let mut tokens = formula.split_ascii_whitespace();
        let op = tokens.next().ok_or("図形ガイド式が空です")?;
        let mut args = [0.; 3];
        let mut count = 0;
        for token in tokens {
            let slot = args
                .get_mut(count)
                .ok_or("図形ガイド式の引数が多すぎます")?;
            *slot = guide_value(&guides, token)
                .ok_or_else(|| format!("図形ガイド式の参照先がありません: {token}"))?;
            count += 1;
        }
        let [x, y, z] = args;
        let value = match (op, count) {
            ("val", 1) => x,
            ("abs", 1) => x.abs(),
            ("sqrt", 1) => x.sqrt(),
            ("max", 2) => x.max(y),
            ("min", 2) => x.min(y),
            ("at2", 2) => y.atan2(x).to_degrees() * 60_000.,
            ("sin", 2) => x * radians(y).sin(),
            ("cos", 2) => x * radians(y).cos(),
            ("tan", 2) => x * radians(y).tan(),
            ("*/", 3) => {
                let product = x * y;
                if product.is_infinite() && z.abs() > 1. {
                    if x.abs() >= y.abs() {
                        (x / z) * y
                    } else {
                        x * (y / z)
                    }
                } else if product.abs() < f64::MIN_POSITIVE
                    && x != 0.
                    && y != 0.
                    && z != 0.
                    && z.abs() < 1.
                {
                    if x.abs() <= y.abs() {
                        (x / z) * y
                    } else {
                        x * (y / z)
                    }
                } else {
                    product / z
                }
            }
            ("+-", 3) => {
                let sum = x + y;
                if sum.is_infinite() && y.is_sign_positive() == z.is_sign_positive() {
                    x + (y - z)
                } else {
                    sum - z
                }
            }
            ("+/", 3) => {
                let sum = x + y;
                if sum.is_infinite() && z.abs() > 1. {
                    x / z + y / z
                } else {
                    sum / z
                }
            }
            ("?:", 3) => {
                if x > 0. {
                    y
                } else {
                    z
                }
            }
            ("cat2", 3) => x * z.atan2(y).cos(),
            ("sat2", 3) => x * z.atan2(y).sin(),
            ("mod", 3) => x.hypot(y).hypot(z),
            ("pin", 3) => {
                if y < x {
                    x
                } else if y > z {
                    z
                } else {
                    y
                }
            }
            _ => return Err(format!("図形ガイド式が不正です: {op}")),
        };
        if !value.is_finite() {
            return Err(format!("図形ガイド式の結果が不正です: {name}"));
        }
        guides.insert(name, value);
    }
    Ok(guides)
}

#[test]
fn guide_arithmetic_keeps_finite_results_when_intermediates_overflow() {
    let guides = geometry_guides(
        [
            Ok(("product", "*/ 1e308 1e308 1e308")),
            Ok(("sum", "+/ 1e308 1e308 2")),
            Ok(("difference", "+- 1e308 1e308 1e308")),
            Ok(("negative", "+- -1e308 -1e308 -1e308")),
            Ok(("tiny", "*/ 1e-200 1e-200 1e-300")),
        ],
        120.,
        80.,
    )
    .unwrap();
    assert_eq!(guides["product"], 1e308);
    assert_eq!(guides["sum"], 1e308);
    assert_eq!(guides["difference"], 1e308);
    assert_eq!(guides["negative"], -1e308);
    assert!((guides["tiny"] / 1e-100 - 1.).abs() < 1e-14);
    assert!(geometry_guides([Ok(("invalid", "+- 1e308 1e308 -1e308"))], 120., 80.).is_err());
    assert!(geometry_guides([Ok(("invalid", "*/ 1 2 0"))], 120., 80.).is_err());
}

fn append_path_arc(
    command: &Element,
    current: [f32; 2],
    [width, height]: [f64; 2],
    guides: &BTreeMap<&str, f64>,
    commands: &mut Vec<PathCommand>,
) -> Result<[f32; 2]> {
    let number = |name| guide_value(guides, command.attr(name)?);
    let rx = number("wR")
        .filter(|r| *r >= 0.)
        .ok_or("円弧の横半径が不正です")?;
    let ry = number("hR")
        .filter(|r| *r >= 0.)
        .ok_or("円弧の縦半径が不正です")?;
    let start = number("stAng").ok_or("円弧の開始角が不正です")?;
    let sweep = number("swAng")
        .filter(|s| s.abs() <= 21_600_000.)
        .ok_or("円弧の掃引角が不正です")?;
    let radius = rx.max(ry);
    if sweep == 0. || radius == 0. {
        return Ok(current);
    }
    // A zero radius flattens the arc onto its remaining axis. Use the
    // limiting ray angles but keep the actual radius zero in the path.
    let angle_radii = match (rx, ry) {
        (0., _) => [1e-12, 1.],
        (_, 0.) => [1., 1e-12],
        _ => [rx, ry],
    };
    let (a, delta) = crate::shapes::ellipse_ray_angles(angle_radii, start, sweep);
    let radii = [(rx / width) as f32, (ry / height) as f32];
    let center = [
        current[0] - radii[0] * a.cos() as f32,
        current[1] - radii[1] * a.sin() as f32,
    ];
    crate::shapes::ellipse_arc(commands, center, radii, a, delta);
    match commands.last() {
        Some(PathCommand::Cubic([_, _, _, _, x, y])) => Ok([*x, *y]),
        _ => Err("円弧の終点が不正です".into()),
    }
}

#[test]
fn flat_drawingml_arcs_keep_motion_on_the_remaining_axis() {
    for (radii, start, expected) in [
        (["100", "0"], "10800000", [0.75, 0.5]),
        (["0", "50"], "16200000", [0.25, 1.5]),
        (["0", "0"], "0", [0.25, 0.5]),
    ] {
        let arc = Element::new("a:arcTo")
            .with("wR", radii[0])
            .with("hR", radii[1])
            .with("stAng", start)
            .with("swAng", "10800000");
        let mut commands = Vec::new();
        let end = append_path_arc(
            &arc,
            [0.25, 0.5],
            [400., 100.],
            &BTreeMap::new(),
            &mut commands,
        )
        .unwrap();
        assert!(
            (end[0] - expected[0]).abs() < 1e-5 && (end[1] - expected[1]).abs() < 1e-5,
            "{radii:?}: {end:?}"
        );
        assert_eq!(commands.is_empty(), radii == ["0", "0"]);
    }
}

#[test]
fn custom_ellipse_arc_follows_path_space_angles_in_both_directions() {
    for (sweep, expected) in [
        ("5400000", [0.25, 0.8]),
        ("-5400000", [0.25, 0.2]),
        ("16200000", [0.25, 0.2]),
        ("-21600000", [0.75, 0.5]),
    ] {
        let arc = Element::new("a:arcTo")
            .with("wR", "100")
            .with("hR", "30")
            .with("stAng", "0")
            .with("swAng", sweep);
        let mut commands = Vec::new();
        let end = append_path_arc(
            &arc,
            [0.75, 0.5],
            [200., 100.],
            &BTreeMap::new(),
            &mut commands,
        )
        .unwrap();
        for (actual, expected) in end.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-6, "{sweep}: {end:?}");
        }
        let PathCommand::Cubic([_, first_y, ..]) = commands[0] else {
            panic!("arc should start with a cubic curve");
        };
        assert_eq!(first_y < 0.5, sweep.starts_with('-'));
    }
}

pub(super) fn parse_geometry(sp: &Element, [width, height]: [f32; 2]) -> Result<ShapeGeometry> {
    if let Some(g) = sp.child("prstGeom") {
        return preset_geometry(g, local_extent(sp, [width, height]));
    }
    geometry_from_paths(parse_custom_paths(sp, [width, height])?)
}

fn preset_geometry(g: &Element, [width, height]: [f64; 2]) -> Result<ShapeGeometry> {
    let preset = g.attr("prst").ok_or("図形の種類がありません")?;
    let formulas: Vec<_> = guide_elements(g, "avLst")
        .map(guide_formula)
        .collect::<Result<_>>()?;
    let literals = formulas.iter().map(|&(name, formula)| {
        let mut tokens = formula.split_ascii_whitespace();
        match (tokens.next(), tokens.next(), tokens.next()) {
            (Some("val"), Some(value), None) => Some((name.to_owned(), value.parse::<i32>().ok()?)),
            _ => None,
        }
    });
    let adjustments = if let Some(adjustments) = literals.collect::<Option<BTreeMap<_, _>>>() {
        adjustments
    } else {
        let mut defaults = Vec::new();
        if let Some(definition) = standard_preset_definitions()?.child(preset) {
            for guide in guide_elements(definition, "avLst") {
                let (name, formula) = guide_formula(guide)?;
                if !formulas.iter().any(|&(overridden, _)| overridden == name) {
                    defaults.push((name, formula));
                }
            }
        }
        let values = geometry_guides(
            defaults.into_iter().chain(formulas.iter().copied()).map(Ok),
            width,
            height,
        )?;
        formulas
            .into_iter()
            .map(|(name, _)| {
                // Round only the final preset parameter, after dependent guides
                // have used the full precision of the formula result.
                let value = values[name].round();
                if value < f64::from(i32::MIN) || value > f64::from(i32::MAX) {
                    return Err("図形の調整値が整数の範囲を超えています".into());
                }
                Ok((name.to_owned(), value as i32))
            })
            .collect::<Result<BTreeMap<_, _>>>()?
    };
    let geometry = if adjustments.is_empty() {
        ShapeGeometry::Preset(preset.into())
    } else {
        ShapeGeometry::AdjustedPreset {
            name: preset.into(),
            adjustments,
        }
    };
    crate::shapes::geometry(&geometry)?;
    Ok(geometry)
}

fn geometry_from_paths(mut paths: Vec<SlideShapePath>) -> Result<ShapeGeometry> {
    let geometry =
        if paths.len() == 1 && paths[0].fill && paths[0].stroke && paths[0].shading.is_normal() {
            ShapeGeometry::Custom(paths.remove(0).commands)
        } else {
            ShapeGeometry::Layered(paths)
        };
    crate::shapes::geometry(&geometry)?;
    Ok(geometry)
}

fn local_extent(sp: &Element, [width, height]: [f32; 2]) -> [f64; 2] {
    let extent = sp.child("xfrm").and_then(|xfrm| xfrm.child("ext"));
    let dimension = |name, fallback: f32| {
        extent
            .and_then(|ext| ext.attr(name)?.parse::<f64>().ok())
            .filter(|size| size.is_finite() && *size > 0.)
            .unwrap_or(f64::from(fallback) * 12_700.)
    };
    [dimension("cx", width), dimension("cy", height)]
}

fn text_rectangle(sp: &Element, size: [f32; 2]) -> Option<ShapeTextRectangle> {
    let custom = sp.child("custGeom")?;
    let rect = custom.child("rect")?;
    let edge = |name| rect.attr(name).map(str::to_owned);
    let read_list = |list| {
        guide_elements(custom, list)
            .map(|guide| {
                let (name, formula) = guide_formula(guide)?;
                Ok((name.to_owned(), formula.to_owned()))
            })
            .collect::<Result<Vec<_>>>()
            .ok()
    };
    Some(ShapeTextRectangle::Guided(Box::new(
        GuidedShapeTextRectangle {
            edges: [edge("l")?, edge("t")?, edge("r")?, edge("b")?],
            guides: [read_list("avLst")?, read_list("gdLst")?],
            source_extent: local_extent(sp, size),
            source_size: size,
            grouped: false,
        },
    )))
}

impl GuidedShapeTextRectangle {
    pub(crate) fn evaluate(&self, size: [f32; 2]) -> Option<[f32; 4]> {
        let [w, h] = if self.grouped || size == self.source_size {
            self.source_extent
        } else {
            size.map(|dimension| f64::from(dimension) * 12_700.)
        };
        let formulas = self
            .guides
            .iter()
            .flatten()
            .map(|(name, formula)| Ok((name.as_str(), formula.as_str())));
        let guides = geometry_guides(formulas, w, h).ok()?;
        let edge = |index: usize, extent| {
            Some((guide_value(&guides, &self.edges[index])? / extent) as f32)
        };
        let bounds @ [l, t, r, b] = [edge(0, w)?, edge(1, h)?, edge(2, w)?, edge(3, h)?];
        (bounds.into_iter().all(f32::is_finite) && l < r && t < b).then_some(bounds)
    }
}

pub(super) fn parse_custom_paths(sp: &Element, size: [f32; 2]) -> Result<Vec<SlideShapePath>> {
    let custom = sp.child("custGeom").ok_or("図形の幾何形状がありません")?;
    custom_paths(custom, size.map(|value| f64::from(value) * 12_700.))
}

fn path_guides(custom: &Element, [width, height]: [f64; 2]) -> Result<BTreeMap<&str, f64>> {
    geometry_guides(
        ["avLst", "gdLst"]
            .into_iter()
            .flat_map(|list| guide_elements(custom, list))
            .map(guide_formula),
        width,
        height,
    )
}

fn standard_preset_definition(shape: &ShapeGeometry) -> Option<std::borrow::Cow<'static, Element>> {
    use std::borrow::Cow;
    let (name, adjustments) = match shape {
        ShapeGeometry::Preset(name) => (name, None),
        ShapeGeometry::AdjustedPreset { name, adjustments } => (name, Some(adjustments)),
        _ => return None,
    };
    let preset = standard_preset_definitions().ok()?.child(name)?;
    let Some(adjustments) = adjustments.filter(|values| !values.is_empty()) else {
        return Some(Cow::Borrowed(preset));
    };
    let mut preset = preset.clone();
    let list = preset.child_mut("avLst")?;
    for (name, value) in adjustments {
        let guide = list
            .elements_mut()
            .find(|guide| guide.attr("name") == Some(name.as_str()))?;
        guide.set("fmla", &format!("val {value}"));
    }
    Some(Cow::Owned(preset))
}

fn standard_preset_definitions() -> Result<&'static Element> {
    static DEFINITIONS: std::sync::OnceLock<Result<Element>> = std::sync::OnceLock::new();
    DEFINITIONS
        .get_or_init(|| {
            let mut root = super::xml::parse(include_bytes!(
                "../../vendor/ecma376-drawingml/presetShapeDefinitions.xml"
            ))?;
            // The bundled circular-arrow definitions contain a trailing zero in
            // a few three-operand sum formulas. Keep imported formulas strict.
            for name in [
                "circularArrow",
                "leftCircularArrow",
                "leftRightCircularArrow",
            ] {
                let guides = root
                    .child_mut(name)
                    .and_then(|preset| preset.child_mut("gdLst"))
                    .ok_or("円形矢印の標準図形定義がありません")?;
                for guide in guides.elements_mut() {
                    if let Some(formula) = guide.attr("fmla")
                        && formula.starts_with("+- ")
                        && formula.split_ascii_whitespace().count() == 5
                        && let Some(formula) = formula.strip_suffix(" 0")
                    {
                        let corrected = formula.to_owned();
                        guide.set("fmla", &corrected);
                    }
                }
            }
            Ok(root)
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn standard_preset_adjustments(shape: &ShapeGeometry) -> Vec<(&'static str, i32)> {
    let name = match shape {
        ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } => name,
        _ => return Vec::new(),
    };
    let Some(preset) = standard_preset_definitions()
        .ok()
        .and_then(|root| root.child(name))
    else {
        return Vec::new();
    };
    guide_elements(preset, "avLst")
        .filter_map(|guide| {
            let (name, formula) = guide_formula(guide).ok()?;
            let value = formula.strip_prefix("val ")?.trim().parse().ok()?;
            Some((name, value))
        })
        .collect()
}

#[test]
fn standard_preset_defaults_render_at_three_aspect_ratios() {
    let definitions = standard_preset_definitions().unwrap();
    assert_eq!(definitions.elements().count(), 187);
    let mut failures = Vec::new();
    for preset in definitions.elements() {
        let name = preset.local();
        let shape = ShapeGeometry::Preset(name.into());
        for (w, h) in [(80., 80.), (120., 54.), (54., 120.)] {
            match crate::shapes::paths_for_size(&shape, w, h) {
                Ok(paths) if paths.iter().any(|path| !path.commands.is_empty()) => {}
                Ok(_) => failures.push(format!("{name} {w}x{h}: empty")),
                Err(error) => failures.push(format!("{name} {w}x{h}: {error}")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

pub(crate) fn standard_preset_paths(
    shape: &ShapeGeometry,
    w: f32,
    h: f32,
) -> Option<Result<Vec<SlideShapePath>>> {
    let preset = standard_preset_definition(shape)?;
    Some(custom_paths(&preset, [w, h].map(f64::from)))
}

#[test]
fn standard_preset_fallback_renders_adjusted_ribbons_scrolls_and_gears() {
    for name in [
        "ribbon",
        "ribbon2",
        "verticalScroll",
        "horizontalScroll",
        "gear6",
        "gear9",
    ] {
        let shape = ShapeGeometry::Preset(name.into());
        let paths = crate::shapes::paths_for_size(&shape, 120., 54.)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(!paths.is_empty());
        assert!(paths.iter().any(|path| path.fill));
        assert!(crate::shapes::preset_text_rectangle(&shape, 120., 54.).is_some());
    }
    let adjusted = |value| ShapeGeometry::AdjustedPreset {
        name: "ribbon".into(),
        adjustments: [("adj1".into(), value)].into(),
    };
    assert_ne!(
        crate::shapes::paths_for_size(&adjusted(12_000), 120., 54.).unwrap(),
        crate::shapes::paths_for_size(&adjusted(30_000), 120., 54.).unwrap(),
    );
}

pub(crate) fn standard_preset_text_rectangle(
    shape: &ShapeGeometry,
    w: f32,
    h: f32,
) -> Option<[f32; 4]> {
    let preset = standard_preset_definition(shape)?;
    let rect = preset.child("rect")?;
    let guides = path_guides(&preset, [w, h].map(f64::from)).ok()?;
    let edge = |name, dimension| {
        let coordinate = guide_value(&guides, rect.attr(name)?)? / f64::from(dimension);
        coordinate.is_finite().then_some(coordinate as f32)
    };
    Some([edge("l", w)?, edge("t", h)?, edge("r", w)?, edge("b", h)?])
}

fn custom_paths(custom: &Element, [width, height]: [f64; 2]) -> Result<Vec<SlideShapePath>> {
    let guides = path_guides(custom, [width, height])?;
    let mut paths = Vec::new();
    for path in custom
        .child("pathLst")
        .ok_or("図形のパスがありません")?
        .elements()
    {
        let (fill, shading) = match path.attr("fill") {
            None | Some("norm") => (true, PathShading::Normal),
            Some("none") => (false, PathShading::Normal),
            Some("lighten") => (true, PathShading::Lighten),
            Some("lightenLess") => (true, PathShading::LightenLess),
            Some("darken") => (true, PathShading::Darken),
            Some("darkenLess") => (true, PathShading::DarkenLess),
            _ => return Err("パス別の塗り指定は未対応です".into()),
        };
        let stroke = !matches!(path.attr("stroke"), Some("0" | "false"));
        let mut commands = Vec::new();
        // CT_Path2D uses zero as the default for each independent axis.
        let dimension = |name, extent: f64| -> Result<f64> {
            let Some(value) = path.attr(name) else {
                return Ok(extent);
            };
            let value = value
                .parse::<f64>()
                .map_err(|_| "図形のパス寸法が不正です")?;
            Ok(if value == 0. { extent } else { value })
        };
        let (w, h) = (dimension("w", width)?, dimension("h", height)?);
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return Err("図形のパス寸法が不正です".into());
        }
        let mut current = None;
        let mut start = None;
        for cmd in path.elements() {
            if cmd.local() == "arcTo" {
                current = Some(append_path_arc(
                    cmd,
                    current.ok_or("円弧の始点がありません")?,
                    [w, h],
                    &guides,
                    &mut commands,
                )?);
                continue;
            }
            let points = cmd
                .elements()
                .filter(|e| e.local() == "pt")
                .map(|e| -> Result<[f32; 2]> {
                    Ok([
                        (e.attr("x")
                            .and_then(|v| guide_value(&guides, v))
                            .ok_or("図形の横座標が不正です")?
                            / w) as f32,
                        (e.attr("y")
                            .and_then(|v| guide_value(&guides, v))
                            .ok_or("図形の縦座標が不正です")?
                            / h) as f32,
                    ])
                })
                .collect::<Result<Vec<_>>>()?;
            let command = match (cmd.local(), points.as_slice()) {
                ("moveTo", [p]) => PathCommand::Move(*p),
                ("lnTo", [p]) => PathCommand::Line(*p),
                ("quadBezTo", [a, b]) => PathCommand::Quad([a[0], a[1], b[0], b[1]]),
                ("cubicBezTo", [a, b, c]) => {
                    PathCommand::Cubic([a[0], a[1], b[0], b[1], c[0], c[1]])
                }
                ("close", []) => PathCommand::Close,
                _ => return Err("図形のパス命令が未対応です".into()),
            };
            current = match command {
                PathCommand::Move(point) => {
                    start = Some(point);
                    Some(point)
                }
                PathCommand::Line(point) | PathCommand::Quad([_, _, point @ ..]) => Some(point),
                PathCommand::Cubic([_, _, _, _, x, y]) => Some([x, y]),
                PathCommand::Close => start,
            };
            commands.push(command);
        }
        let geometry = ShapeGeometry::Custom(commands);
        let commands = crate::shapes::geometry(&geometry)?;
        paths.push(SlideShapePath {
            commands,
            shading,
            fill,
            stroke,
        });
    }
    Ok(paths)
}

pub(crate) fn sheet_shape_paths(shape: &Shape, w: f32, h: f32) -> Result<Vec<SlideShapePath>> {
    if matches!(
        shape.geometry,
        ShapeGeometry::Preset(_) | ShapeGeometry::AdjustedPreset { .. }
    ) {
        return crate::shapes::paths_for_size(sheet_preset_geometry(shape, w, h)?.as_ref(), w, h);
    }
    if let Some(source) = &shape.custom_source
        && source.size != [w, h]
    {
        let custom = super::xml::parse(source.xml.as_bytes())?;
        let extent = [w, h].map(|value| f64::from(value) * 12_700.);
        return custom_paths(&custom, extent);
    }
    crate::shapes::paths_for_size(&shape.geometry, w, h)
}

pub(crate) fn override_preset_guide(
    source: &mut CustomShapeSource,
    key: &str,
    value: i32,
) -> Result<Option<ShapeGeometry>> {
    let mut preset = super::xml::parse(source.xml.as_bytes())?;
    if preset.child("avLst").is_none() {
        preset.push(preset.new_child("avLst"));
    }
    let list = preset
        .child_mut("avLst")
        .ok_or("図形の調整リストがありません")?;
    let formula = format!("val {value}");
    if let Some(guide) = list
        .elements_mut()
        .find(|guide| guide.local() == "gd" && guide.attr("name") == Some(key))
    {
        if guide.attr("fmla").is_some_and(|existing| {
            existing
                .split_ascii_whitespace()
                .eq(formula.split_ascii_whitespace())
        }) {
            return Ok(None);
        }
        guide.set("fmla", &formula);
    } else {
        list.push(
            list.new_child("gd")
                .with("name", key)
                .with("fmla", &formula),
        );
    }
    let geometry = preset_geometry(&preset, source.size.map(|v| f64::from(v) * 12_700.))?;
    source.xml = String::from_utf8(preset.bytes()).expect("XML serializer emits UTF-8");
    Ok(Some(geometry))
}

#[test]
fn overriding_preset_guide_recomputes_dependent_formulas() {
    let mut source = CustomShapeSource {
        xml: r#"<prstGeom prst="hexagon"><avLst><gd name="vf" fmla="val 100000"/><gd name="adj" fmla="*/ vf 1 4"/></avLst></prstGeom>"#.into(),
        size: [120., 80.],
    };
    let geometry = override_preset_guide(&mut source, "vf", 50_000)
        .unwrap()
        .unwrap();
    let ShapeGeometry::AdjustedPreset { adjustments, .. } = geometry else {
        panic!()
    };
    assert_eq!(adjustments["adj"], 12_500);
    assert!(source.xml.contains("*/ vf 1 4"));
    assert!(
        override_preset_guide(&mut source, "vf", 50_000)
            .unwrap()
            .is_none()
    );
}

pub(crate) fn sheet_preset_geometry(
    shape: &Shape,
    w: f32,
    h: f32,
) -> Result<std::borrow::Cow<'_, ShapeGeometry>> {
    use std::borrow::Cow;
    if let Some(source) = &shape.custom_source
        && source.size != [w, h]
        && matches!(shape.geometry, ShapeGeometry::AdjustedPreset { .. })
    {
        let preset = super::xml::parse(source.xml.as_bytes())?;
        let extent = [w, h].map(|value| f64::from(value) * 12_700.);
        return preset_geometry(&preset, extent).map(Cow::Owned);
    }
    Ok(Cow::Borrowed(&shape.geometry))
}

pub(crate) fn sheet_preset_text_rectangle(shape: &Shape, w: f32, h: f32) -> Option<[f32; 4]> {
    crate::shapes::preset_text_rectangle(sheet_preset_geometry(shape, w, h).ok()?.as_ref(), w, h)
}

#[derive(Clone, Copy)]
struct ShapeResources<'a> {
    theme: Option<&'a Element>,
    group_fill: Option<&'a Element>,
    images: (&'a str, &'a Element, &'a Package),
}

fn parse(
    node: &Element,
    colors: &BTreeMap<String, [u8; 3]>,
    resources: ShapeResources<'_>,
    z_order: u32,
    sheet: &Sheet,
) -> Result<Shape> {
    let e = shape_node(node).ok_or("図形がありません")?;
    let anchor = read_anchor(node, sheet).ok_or("図形のアンカー形式は未対応です")?;
    let bounds = anchor.bounds(sheet).ok_or("図形の位置が不正です")?;
    let size = [bounds[2], bounds[3]];
    let mut shape = parse_shape(
        e,
        colors,
        resources,
        anchor,
        size,
        z_order,
        drawing_skips_print(node),
    )?;
    if let Some(custom) = e.child("spPr").and_then(|sp| {
        sp.child("custGeom").or_else(|| {
            sp.child("prstGeom").filter(|preset| {
                guide_elements(preset, "avLst").any(|guide| {
                    guide.attr("fmla").is_some_and(|formula| {
                        let mut tokens = formula.split_ascii_whitespace();
                        tokens.next() != Some("val")
                            || tokens
                                .next()
                                .is_none_or(|value| value.parse::<i32>().is_err())
                    })
                })
            })
        })
    }) {
        shape.custom_source = Some(CustomShapeSource {
            xml: String::from_utf8(custom.bytes()).expect("XML serializer emits UTF-8"),
            size,
        });
    }
    Ok(shape)
}

fn theme_line_style<'a>(reference: &Element, theme: Option<&'a Element>) -> Option<&'a Element> {
    let index = reference
        .attr("idx")?
        .parse::<usize>()
        .ok()?
        .checked_sub(1)?;
    theme?
        .child("themeElements")?
        .child("fmtScheme")?
        .child("lnStyleLst")?
        .elements()
        .filter(|line| line.local() == "ln")
        .nth(index)
}

fn shape_stroke_with_theme(lines: [Option<&Element>; 2], color: [u8; 4]) -> Result<ShapeStroke> {
    let width = lines
        .iter()
        .flatten()
        .find_map(|line| line.attr("w"))
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(9_525.)
        / 12_700.;
    let dash_element = lines
        .iter()
        .flatten()
        .find_map(|line| line.child("prstDash").or_else(|| line.child("custDash")));
    let dash_width = if width == 0. { 1. } else { width };
    let mut dash = crate::shapes::preset_line_dash(
        dash_element.and_then(|e| e.attr("val")).unwrap_or("solid"),
        dash_width,
    );
    if let Some(custom) = dash_element.filter(|e| e.local() == "custDash") {
        dash.clear();
        for d in custom.elements() {
            for key in ["d", "sp"] {
                dash.push(
                    (d.attr(key)
                        .and_then(super::colors::drawing_percentage)
                        .ok_or("破線の間隔が不正です")?
                        * f64::from(dash_width)) as f32,
                );
            }
        }
    }
    if !width.is_finite()
        || !(0.0..=1000.).contains(&width)
        || !dash.len().is_multiple_of(2)
        || !dash.iter().all(|v| v.is_finite() && *v > 0.)
    {
        return Err("図形の線書式が不正です".into());
    }
    // Width-relative dash lengths collapse at zero width. Keep the XML
    // pattern for round trips, but draw the hairline without a dash.
    if width == 0. {
        dash.clear();
    }
    Ok(ShapeStroke {
        color,
        width,
        dash,
        style: stroke_style(&lines),
    })
}

#[test]
fn stroke_style_inherits_miter_limit_only_across_matching_joins() {
    let read_line = |join| {
        super::xml::parse(format!(r#"<a:ln xmlns:a="{DRAWING_NS}">{join}</a:ln>"#).as_bytes())
            .unwrap()
    };
    let theme = read_line(r#"<a:miter lim="350%"/>"#);
    for (local, join, limit) in [
        ("<a:miter/>", StrokeJoin::Miter, Some(3.5)),
        (r#"<a:miter lim="500000"/>"#, StrokeJoin::Miter, Some(5.)),
        ("<a:bevel/>", StrokeJoin::Bevel, None),
    ] {
        let local = read_line(local);
        let style = stroke_style(&[Some(&local), Some(&theme)]);
        assert_eq!(style.join, Some(join));
        assert_eq!(style.miter_limit, limit);
    }
    let local = read_line("<a:miter/>");
    let intervening = read_line("<a:round/>");
    let style = stroke_style(&[Some(&local), Some(&intervening), Some(&theme)]);
    assert_eq!(style.miter_limit, None);
}

#[test]
fn sheet_shape_stroke_applies_drawingml_defaults_after_theme_inheritance() {
    let theme = super::xml::parse(
        format!(r#"<a:ln xmlns:a="{DRAWING_NS}"><a:prstDash val="dash"/></a:ln>"#).as_bytes(),
    )
    .unwrap();
    let local = super::xml::parse(
        format!(r#"<a:ln xmlns:a="{DRAWING_NS}" w=" 25400 "><a:miter/></a:ln>"#).as_bytes(),
    )
    .unwrap();
    let stroke = shape_stroke_with_theme([None, Some(&theme)], [0, 0, 0, 255]).unwrap();
    assert_eq!(stroke.width, 0.75);
    assert_eq!(stroke.dash, [3., 2.25]);
    assert_eq!(stroke.style.join, None);
    assert_eq!(
        stroke.style.with_drawingml_defaults().join,
        Some(StrokeJoin::Round)
    );
    let stroke = shape_stroke_with_theme([Some(&local), Some(&theme)], [0, 0, 0, 255]).unwrap();
    assert_eq!(stroke.width, 2.);
    assert_eq!(stroke.dash, [8., 6.]);
    assert_eq!(stroke.style.join, Some(StrokeJoin::Miter));
    assert_eq!(stroke.style.with_drawingml_defaults().miter_limit, Some(8.));
}

#[test]
fn shape_custom_dashes_accept_both_percentage_encodings() {
    for (dash, space) in [("150000", "25000"), ("150%", "25%")] {
        let mut line = Element::new("a:ln").with("w", "25400");
        let mut custom = Element::new("a:custDash");
        custom.push(Element::new("a:ds").with("d", dash).with("sp", space));
        line.push(custom);
        let stroke = shape_stroke_with_theme([Some(&line), None], [0, 0, 0, 255]).unwrap();
        assert_eq!(stroke.dash, [3., 0.5]);
    }
}

#[test]
fn sheet_shape_dash_save_checks_xml_limits() {
    let mut book = Document::new(Kind::Spreadsheet);
    let mut shape = Shape::new(
        "Dash",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 30.,
            height: 24.,
        },
        0,
    );
    for (width, dash, valid) in [
        (1., [0.00001, 4.], true),
        (1., [0.000001, 4.], false),
        (1., [4., 30_000.], false),
        (0.00001, [0.00001, 0.00001], false),
    ] {
        let Content::Sheets(sheets) = &mut book.content else {
            unreachable!()
        };
        let stroke = shape.stroke.as_mut().unwrap();
        stroke.width = width;
        stroke.dash = dash.into();
        sheets[0].shapes = vec![shape.clone()];
        let saved = super::xlsx::write(&book);
        if valid {
            let reopened = super::xlsx::read(saved.unwrap()).unwrap();
            let Content::Sheets(sheets) = reopened.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].shapes[0].stroke.as_ref().unwrap().dash, dash);
        } else {
            assert!(saved.is_err(), "width={width} dash={dash:?}");
        }
    }
}

#[test]
fn shape_stroke_inherits_theme_dash_at_local_width() {
    let mut theme_line = Element::new("a:ln").with("w", "25400").with("cap", "rnd");
    theme_line.push(Element::new("a:prstDash").with("val", "dash"));
    let mut local = Element::new("a:ln").with("w", "38100");
    let stroke = shape_stroke_with_theme([Some(&local), Some(&theme_line)], [0; 4]).unwrap();
    assert_eq!(stroke.width, 3.);
    assert_eq!(stroke.dash, [12., 9.]);
    assert_eq!(stroke.style.cap, Some(StrokeCap::Round));
    local.set("w", "0");
    let hairline = shape_stroke_with_theme([Some(&local), Some(&theme_line)], [0; 4]).unwrap();
    assert_eq!(hairline.width, 0.);
    assert!(hairline.dash.is_empty());
    assert_eq!(
        theme_line.child("prstDash").unwrap().attr("val"),
        Some("dash")
    );
    local.push(Element::new("a:prstDash").with("val", "solid"));
    let stroke = shape_stroke_with_theme([Some(&local), Some(&theme_line)], [0; 4]).unwrap();
    assert!(stroke.dash.is_empty());
}

fn shape_text_style(
    rpr: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    wrap: bool,
) -> Style {
    let mut style = Style {
        wrap,
        ..Default::default()
    };
    if let Some(r) = rpr {
        style.size = r
            .attr("sz")
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 10. && *v <= 100000.)
            .unwrap_or(1100.)
            / 100.;
        style.bold = matches!(r.attr("b"), Some("1" | "true"));
        style.italic = matches!(r.attr("i"), Some("1" | "true"));
        style.strike = matches!(r.attr("strike"), Some("sngStrike" | "dblStrike"));
        style.underline = match r.attr("u") {
            Some("sng") => "single",
            Some("dbl") => "double",
            Some("words") => "words",
            _ => "none",
        }
        .into();
        style.font = r
            .child("latin")
            .and_then(|e| e.attr("typeface"))
            .filter(|s| !s.starts_with('+'))
            .unwrap_or("sans-serif")
            .into();
        if let Some(c) = paint(r, colors) {
            style.color = [c[0], c[1], c[2]];
        }
    }
    style
}

fn inherit_shape_run_properties(target: &mut Element, defaults: &Element) {
    for name in [
        "sz", "b", "i", "strike", "u", "lang", "altLang", "spc", "baseline",
    ] {
        if target.attr(name).is_none()
            && let Some(value) = defaults.attr(name)
        {
            target.set(name, value);
        }
    }
    for names in [&["highlight"][..], &["uFillTx", "uFill"][..]] {
        if target.elements().any(|node| names.contains(&node.local())) {
            continue;
        }
        if let Some(node) = defaults
            .elements()
            .find(|node| names.contains(&node.local()))
        {
            let index = target.children.iter().position(|child| matches!(child, Node::Element(e)
                if matches!(e.local(), "latin" | "ea" | "cs" | "sym" | "hlinkClick" | "hlinkMouseOver" | "rtl" | "extLst")
                    || (names == ["highlight"] && matches!(e.local(), "uLnTx" | "uLn" | "uFillTx" | "uFill"))
            )).unwrap_or(target.children.len());
            target.children.insert(index, Node::Element(node.clone()));
        }
    }
    const FILLS: [&str; 6] = [
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
    ];
    if !target.elements().any(|node| FILLS.contains(&node.local()))
        && let Some(fill) = defaults
            .elements()
            .find(|node| FILLS.contains(&node.local()))
    {
        let index = target
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(e) if e.local() != "ln"))
            .unwrap_or(target.children.len());
        target.children.insert(index, Node::Element(fill.clone()));
    }
    if target.child("latin").is_none()
        && let Some(font) = defaults.child("latin")
    {
        let index = target.children.iter().position(|node| matches!(node, Node::Element(e) if matches!(
            e.local(), "ea" | "cs" | "sym" | "hlinkClick" | "hlinkMouseOver" | "rtl" | "extLst"
        ))).unwrap_or(target.children.len());
        target.children.insert(index, Node::Element(font.clone()));
    }
    if target.child("ea").is_none()
        && let Some(font) = defaults.child("ea")
    {
        let index = target
            .children
            .iter()
            .position(|node| {
                matches!(node, Node::Element(e) if matches!(
                    e.local(), "cs" | "sym" | "hlinkClick" | "hlinkMouseOver" | "rtl" | "extLst"
                ))
            })
            .unwrap_or(target.children.len());
        target.children.insert(index, Node::Element(font.clone()));
    }
}

#[derive(Clone, Copy)]
struct ShapeFontTheme<'a> {
    scheme: Option<&'a Element>,
    reference: Option<(&'static str, &'static str)>,
}

fn shape_run_style(
    properties: Option<&Element>,
    defaults: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    wrap: bool,
    theme: ShapeFontTheme<'_>,
) -> (Style, Option<ShapeEastAsianFonts>) {
    let effective = if let (Some(properties), Some(defaults)) = (properties, defaults) {
        let mut effective = properties.clone();
        inherit_shape_run_properties(&mut effective, defaults);
        Some(effective)
    } else {
        None
    };
    let props = effective.as_ref().or(properties).or(defaults);
    let mut style = shape_text_style(props, colors, wrap);
    let face = |region| {
        props?
            .child(region)?
            .attr("typeface")
            .filter(|name| !name.is_empty())
    };
    let resolve = |name, script| super::pptx::drawing_theme_font(theme.scheme, name, script);
    let latin_script = props
        .and_then(|props| props.attr("lang").or_else(|| props.attr("altLang")))
        .and_then(super::docx_theme::language_script)
        .filter(|script| *script == "Viet");
    if let Some(font) = face("latin")
        .or(theme.reference.map(|pair| pair.0))
        .and_then(|font| resolve(font, latin_script))
    {
        style.font = font.into();
    }
    let scripts = super::pptx::EAST_ASIAN_SCRIPTS;
    let east_asian_face = face("ea").or(theme.reference.map(|pair| pair.1));
    let faces = scripts.map(|script| resolve(east_asian_face?, Some(script)).map(str::to_owned));
    let language_index = ["lang", "altLang"]
        .into_iter()
        .filter_map(|attribute| props?.attr(attribute))
        .filter_map(super::docx_theme::language_script)
        .find_map(|language| scripts.iter().position(|script| *script == language));
    let east_asian = (language_index.is_some() || faces.iter().any(Option::is_some)).then_some(
        ShapeEastAsianFonts {
            faces,
            language_index,
        },
    );
    (style, east_asian)
}

pub(crate) fn preserve_shape_run_defaults(template: &str, runs: &mut [ShapeTextRun]) -> Result<()> {
    let paragraph = super::xml::parse(template.as_bytes())?;
    let Some(defaults) = paragraph
        .child("pPr")
        .and_then(|props| props.child("defRPr"))
        .or_else(|| paragraph.child("endParaRPr"))
    else {
        return Ok(());
    };
    for run in runs {
        let Some(xml) = run
            .break_xml
            .as_mut()
            .filter(|xml| !xml.is_empty())
            .or(run.source_xml.as_mut())
        else {
            continue;
        };
        let mut node = super::xml::parse(xml.as_bytes())?;
        if node.child("rPr").is_none() {
            let props = node.new_child("rPr");
            node.children.insert(0, Node::Element(props));
        }
        inherit_shape_run_properties(node.child_mut("rPr").unwrap(), defaults);
        *xml = String::from_utf8(node.bytes()).expect("XML serializer emits UTF-8");
    }
    Ok(())
}

fn pattern_picture(
    fill: &Element,
    theme_fill: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    placeholder: Option<[u8; 4]>,
) -> Option<ShapePictureFill> {
    use image::ImageEncoder;
    let pixels = pattern_pixels(fill, theme_fill, |color| {
        color_with_placeholder(color, colors, placeholder)
    })?;
    let mut data = Vec::new();
    image::codecs::png::PngEncoder::new(&mut data)
        .write_image(&pixels, 8, 8, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(ShapePictureFill {
        data: data.into(),
        crop: [0; 4],
        inset: [0; 4],
        tile: Some(PATTERN_TILE),
        grayscale: false,
        bilevel_thresholds: Vec::new(),
        alpha_multipliers: Vec::new(),
        alpha_effects: Vec::new(),
        color_pipeline: None,
    })
}

pub(crate) const PATTERN_TILE: PictureTile = PictureTile {
    points_per_pixel: [0.75; 2],
    offset: [0.; 2],
    alignment: [0.; 2],
    flip: [false; 2],
};

pub(crate) fn pattern_pixels(
    fill: &Element,
    theme_fill: Option<&Element>,
    resolve_color: impl Fn(&Element) -> Option<[u8; 4]>,
) -> Option<Vec<u8>> {
    let preset = fill
        .attr("prst")
        .or_else(|| theme_fill.and_then(|theme| theme.attr("prst")))
        .unwrap_or("pct5")
        .trim();
    let percentage = preset
        .strip_prefix("pct")
        .and_then(|value| value.parse::<u32>().ok());
    if !matches!(
        percentage,
        Some(5 | 10 | 20 | 25 | 30 | 40 | 50 | 60 | 70 | 75 | 80 | 90)
    ) && !matches!(
        preset,
        "horz"
            | "vert"
            | "ltHorz"
            | "ltVert"
            | "dkHorz"
            | "dkVert"
            | "narHorz"
            | "narVert"
            | "dashHorz"
            | "dashVert"
            | "cross"
            | "upDiag"
            | "dnDiag"
            | "diagCross"
            | "ltUpDiag"
            | "ltDnDiag"
            | "dkUpDiag"
            | "dkDnDiag"
            | "wdUpDiag"
            | "wdDnDiag"
            | "dashUpDiag"
            | "dashDnDiag"
            | "smGrid"
            | "lgGrid"
            | "smCheck"
            | "lgCheck"
            | "dotGrid"
            | "dotDmnd"
            | "solidDmnd"
            | "openDmnd"
            | "smConfetti"
            | "lgConfetti"
            | "horzBrick"
            | "diagBrick"
            | "plaid"
            | "sphere"
            | "weave"
            | "divot"
            | "shingle"
            | "wave"
            | "trellis"
            | "zigZag"
    ) {
        return None;
    }
    let foreground = fill
        .child("fgClr")
        .or_else(|| theme_fill.and_then(|theme| theme.child("fgClr")))
        .and_then(&resolve_color)
        .unwrap_or([0, 0, 0, 255]);
    let background = fill
        .child("bgClr")
        .or_else(|| theme_fill.and_then(|theme| theme.child("bgClr")))
        .and_then(resolve_color)
        .unwrap_or([255; 4]);
    // Ordered dithering distributes the requested coverage across a repeating tile.
    let matrix = [
        0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38,
        60, 28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57,
        25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21,
    ];
    let threshold = percentage.map(|value| (value * 64 + 50) / 100);
    let pixels: Vec<_> = matrix
        .into_iter()
        .enumerate()
        .flat_map(|(index, value)| {
            let (x, y) = (index % 8, index / 8);
            let up = (x + y) % 8;
            let down = (x + 8 - y) % 8;
            let marked = match preset {
                "horz" => y % 4 == 0,
                "vert" => x % 4 == 0,
                "ltHorz" => y == 0,
                "ltVert" => x == 0,
                "dkHorz" => y % 4 < 2,
                "dkVert" => x % 4 < 2,
                "narHorz" => y % 2 == 0,
                "narVert" => x % 2 == 0,
                "dashHorz" => y % 4 == 0 && (x + y) % 8 < 4,
                "dashVert" => x % 4 == 0 && (x + y) % 8 < 4,
                "cross" | "smGrid" => x % 4 == 0 || y % 4 == 0,
                "lgGrid" => x == 0 || y == 0,
                "upDiag" => up % 4 == 0,
                "dnDiag" => down % 4 == 0,
                "diagCross" => up % 4 == 0 || down % 4 == 0,
                "ltUpDiag" => up == 0,
                "ltDnDiag" => down == 0,
                "dkUpDiag" => up % 4 < 2,
                "dkDnDiag" => down % 4 < 2,
                "wdUpDiag" => up < 3,
                "wdDnDiag" => down < 3,
                "dashUpDiag" => up % 4 == 0 && (x + up) % 8 < 4,
                "dashDnDiag" => down % 4 == 0 && (x + down) % 8 < 4,
                "smCheck" => (x / 2 + y / 2) % 2 == 0,
                "lgCheck" => (x / 4 + y / 4) % 2 == 0,
                "dotGrid" => x % 4 == 0 && y % 4 == 0,
                "dotDmnd" => x % 4 == 0 && y % 4 == 0 && x != y,
                "solidDmnd" => x.abs_diff(4) + y.abs_diff(4) <= 3,
                "openDmnd" => x.abs_diff(4) + y.abs_diff(4) == 3,
                "smConfetti" => matches!(
                    (x, y),
                    (1, 0) | (5, 1) | (3, 3) | (7, 4) | (0, 5) | (5, 6) | (2, 7)
                ),
                "lgConfetti" => matches!(
                    (x, y),
                    (1..=2, 0..=1) | (5..=6, 2..=3) | (2..=3, 5..=6) | (7, 7)
                ),
                "horzBrick" => y % 4 == 0 || x == 4 * (y / 4),
                "diagBrick" => down % 4 == 0 || up == 4 * (down / 4),
                "plaid" => (x < 4 && y < 4) || ((x < 4 || y < 4) && (x + y) % 2 == 0),
                "sphere" => {
                    x.abs_diff(4).pow(2) + y.abs_diff(4).pow(2) <= 9
                        && !matches!((x, y), (3, 2) | (2..=3, 3))
                }
                "weave" => (x % 4 < 2) == (y % 4 < 2) && (x / 4 + y / 4) % 2 == (x + y) % 2,
                "divot" => matches!((x, y), (1 | 3, 1) | (2, 2) | (5 | 7, 5) | (6, 6)),
                "shingle" => (y + x.abs_diff(4)) % 4 == 0 || (x == 4 && y < 4),
                "wave" => y % 4 == [1, 0, 0, 0, 1, 2, 2, 2][x],
                "trellis" => up % 4 < 2 || down % 4 < 2,
                "zigZag" => y % 4 == x.abs_diff(4) % 4,
                _ => threshold.is_some_and(|threshold| value < threshold),
            };
            if marked { foreground } else { background }
        })
        .collect();
    Some(pixels)
}

#[test]
fn percentage_pattern_tile_resolves_theme_colors_and_coverage() {
    let fill = super::xml::parse(br#"<a:pattFill xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" prst="pct25">
        <a:fgClr><a:schemeClr val="phClr"/></a:fgClr>
        <a:bgClr><a:prstClr val="aliceBlue"/></a:bgClr>
    </a:pattFill>"#).unwrap();
    let picture = pattern_picture(&fill, None, &BTreeMap::new(), Some([128, 0, 0, 255])).unwrap();
    let pixels = image::load_from_memory(&picture.data).unwrap().into_rgba8();
    assert_eq!(
        pixels
            .pixels()
            .filter(|pixel| pixel.0 == [128, 0, 0, 255])
            .count(),
        16
    );
    assert_eq!(
        pixels
            .pixels()
            .filter(|pixel| pixel.0 == [240, 248, 255, 255])
            .count(),
        48
    );
    let empty = Element::new("a:pattFill");
    let default_pattern = pattern_picture(&empty, None, &BTreeMap::new(), None).unwrap();
    let pixels = image::load_from_memory(&default_pattern.data)
        .unwrap()
        .into_rgba8();
    assert_eq!(pixels.pixels().filter(|p| p.0 == [0, 0, 0, 255]).count(), 3);
    assert_eq!(pixels.pixels().filter(|p| p.0 == [255; 4]).count(), 61);
}

#[test]
fn xlsx_print_anchor_uses_explicit_column_visibility_overrides() {
    let mut package = super::xlsx::write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut xml = package.get(&part).unwrap();
    let mut columns = xml.new_child("cols");
    for (first, last, width, hidden) in [
        (" 2 ", " 4 ", " 8 ", " true "),
        (" 3 ", " 3 ", " 6 ", " false "),
        (" 4 ", " 4 ", " 0 ", " false "),
    ] {
        let mut column = columns
            .new_child("col")
            .with("min", first)
            .with("max", last)
            .with("width", width)
            .with("hidden", hidden);
        match first.trim() {
            "2" => column.set("outlineLevel", "1"),
            "3" => column.set("collapsed", "1"),
            "4" => column.set("outlineLevel", "2"),
            _ => unreachable!(),
        }
        columns.push(column);
    }
    super::xlsx::replace_ordered(&mut xml, columns);
    package.put(&part, &xml);
    let book = super::xlsx::read(package).unwrap();
    let saved = super::xlsx::write(&book).unwrap();
    let xml = saved.get(&part).unwrap();
    let columns: Vec<_> = xml.child("cols").unwrap().elements().collect();
    assert_eq!(columns[1].attr("min"), Some("3"));
    assert_eq!(columns[1].attr("outlineLevel"), Some("1"));
    assert_eq!(columns[1].attr("collapsed"), Some("1"));
    assert_eq!(columns[2].attr("outlineLevel"), Some("2"));
    assert_eq!(columns[2].attr("hidden"), Some("0"));
    for doc in [book, super::xlsx::read(saved).unwrap()] {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        assert_eq!(sheet.column_width(2), 0.);
        assert_eq!(sheet.column_width(3), 31.5);
        assert_eq!(sheet.column_width(4), 0.);
        let anchor = DrawingAnchor::OneCell {
            from: AnchorPoint {
                row: 1,
                column: 5,
                x_offset: 0.,
                y_offset: 0.,
            },
            width: 20.,
            height: 10.,
        };
        assert_eq!(
            anchor.bounds(sheet).unwrap()[0],
            sheet.column_width(1) + 31.5
        );
    }
}

#[test]
fn xlsx_print_preserves_drawing_positions_with_xml_whitespace() {
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let from = AnchorPoint {
        row: 2,
        column: 2,
        x_offset: 2.,
        y_offset: 1.,
    };
    for (index, anchor) in [
        DrawingAnchor::TwoCell {
            from,
            to: AnchorPoint {
                row: 4,
                column: 3,
                x_offset: 0.,
                y_offset: 0.,
            },
        },
        DrawingAnchor::OneCell {
            from,
            width: 50.,
            height: 25.,
        },
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 50.,
            height: 25.,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let mut shape = Shape::new(&format!("Shape {index}"), "rect", anchor, index as u32);
        shape.text.clear();
        sheets[0].shapes.push(shape);
    }
    let mut package = super::xlsx::write(&book).unwrap();
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/drawings/wxele-drawing") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let original = super::xlsx::read(package.clone()).unwrap();
    let mut drawing = package.get(&part).unwrap();
    for anchor in drawing.elements_mut() {
        for node in anchor.elements_mut() {
            match node.local() {
                "from" | "to" => {
                    for coordinate in node.elements_mut() {
                        coordinate.children =
                            vec![Node::Text(format!("\n  {}\t", coordinate.text()))];
                    }
                }
                "ext" | "pos" => {
                    for (_, value) in &mut node.attrs {
                        *value = format!(" {value} ");
                    }
                }
                _ => {}
            }
        }
    }
    package.put(&part, &drawing);
    let imported = super::xlsx::read(package).unwrap();
    let saved = super::xlsx::write(&imported).unwrap();
    let reopened = super::xlsx::read(saved).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    let expected = crate::layout::pages(&original, &mut engine).unwrap();
    let actual = crate::layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(expected.len(), actual.len());
    assert_eq!(
        engine.raster(&expected[0], 1.),
        engine.raster(&actual[0], 1.)
    );
    let Content::Sheets(after) = &reopened.content else {
        unreachable!()
    };
    let Content::Sheets(before) = &original.content else {
        unreachable!()
    };
    assert_eq!(after[0].shapes.len(), 3);
    for (before, after) in before[0].shapes.iter().zip(&after[0].shapes) {
        assert_eq!(before.anchor, after.anchor);
    }
}

#[test]
fn sheet_shape_pattern_survives_xlsx_round_trip_and_print_layout() {
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let mut shape = Shape::new(
        "Pattern",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 30.,
            height: 24.,
        },
        0,
    );
    shape.text.clear();
    shape.stroke = None;
    sheets[0].shapes.push(shape);
    let mut package = super::xlsx::write(&book).unwrap();
    let part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/drawings/wxele-drawing") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = package.get(&part).unwrap();
    let shape = drawing
        .elements_mut()
        .find_map(|anchor| anchor.child_mut("sp"))
        .unwrap();
    let theme = super::xml::parse(
        format!(
            r#"<a:theme xmlns:a="{DRAWING_NS}"><a:themeElements><a:fmtScheme><a:fillStyleLst>
            <a:pattFill prst="plaid"><a:fgClr><a:schemeClr val="phClr"/></a:fgClr>
            <a:bgClr><a:srgbClr val="00FF00"/></a:bgClr></a:pattFill>
            </a:fillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
        )
        .as_bytes(),
    )
    .unwrap();
    package.put(&super::colors::theme_part(&package), &theme);
    let mut style = Element::new("xdr:style");
    let mut reference = Element::new("a:fillRef").with("idx", "1");
    reference.push(Element::new("a:srgbClr").with("val", "FF0000"));
    style.push(reference);
    shape.push(style);
    let mut pattern = Element::new("a:pattFill");
    let mut background = Element::new("a:bgClr");
    background.push(Element::new("a:srgbClr").with("val", "0000FF"));
    pattern.push(background);
    patch_fill_element(shape.child_mut("spPr").unwrap(), pattern);
    let drawing = String::from_utf8(drawing.bytes())
        .unwrap()
        .replace("xmlns:a=", "xmlns:d=")
        .replace("<a:", "<d:")
        .replace("</a:", "</d:");
    package.parts.insert(part.clone(), drawing.into_bytes());
    let book = super::xlsx::read(package).unwrap();
    let saved = super::xlsx::write(&book).unwrap();
    let drawing = saved.get(&part).unwrap();
    let shape = drawing
        .elements()
        .find_map(|anchor| anchor.child("sp"))
        .unwrap();
    let pattern = shape.child("spPr").unwrap().child("pattFill").unwrap();
    assert_eq!(pattern.attr("prst"), None);
    assert!(pattern.child("fgClr").is_none());
    let mut reopened = super::xlsx::read(saved).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    let pages = crate::layout::pages(&reopened, &mut engine).unwrap();
    let (_, _, rgba) = engine.raster(&pages[0], 4.);
    assert!(rgba.chunks_exact(4).any(|pixel| pixel == [255, 0, 0, 255]));
    assert!(rgba.chunks_exact(4).any(|pixel| pixel == [0, 0, 255, 255]));
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    let shape = &mut sheets[0].shapes[0];
    let green = [0, 128, 0, 255];
    shape.picture_fill = None;
    shape.fill = Some(green);
    let outline = [255, 0, 128, 255];
    shape.stroke = Some(ShapeStroke {
        color: outline,
        width: 2.,
        dash: vec![4., 2.],
        style: StrokeStyle {
            join: Some(StrokeJoin::Round),
            ..Default::default()
        },
    });
    let glow = ShapeGlow {
        radius: 2.,
        color: [255, 128, 0, 255],
    };
    shape.glow = Some(glow.clone());
    let saved = super::xlsx::write(&reopened).unwrap();
    let drawing = saved.get(&part).unwrap();
    let shape = drawing
        .elements()
        .find_map(|anchor| anchor.child("sp"))
        .unwrap();
    let props = shape.child("spPr").unwrap();
    let fill = drawing_fill(props).unwrap();
    assert_eq!(fill.local(), "solidFill");
    assert_eq!(color(fill, &BTreeMap::new()), Some(green));
    let line = props.child_ns("ln", DRAWING_NS).unwrap();
    for name in ["solidFill", "custDash", "round"] {
        assert!(line.child_ns(name, DRAWING_NS).is_some(), "{name}");
    }
    let effects = props.child_ns("effectLst", DRAWING_NS).unwrap();
    assert!(effects.child_ns("glow", DRAWING_NS).is_some());
    let reopened = super::xlsx::read(saved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let stroke = sheets[0].shapes[0].stroke.as_ref().unwrap();
    assert_eq!(sheets[0].shapes[0].glow, Some(glow));
    assert_eq!(stroke.color, outline);
    assert_eq!(stroke.dash, [4., 2.]);
    assert_eq!(stroke.style.join, Some(StrokeJoin::Round));
    let pages = crate::layout::pages(&reopened, &mut engine).unwrap();
    let (_, _, rgba) = engine.raster(&pages[0], 4.);
    assert!(rgba.chunks_exact(4).any(|pixel| pixel == green));
    assert!(rgba.chunks_exact(4).any(|pixel| pixel == outline));
    assert!(!rgba.chunks_exact(4).any(|pixel| pixel == [0, 0, 255, 255]));
}

#[test]
fn dot_and_diamond_pattern_tiles_preserve_geometry() {
    for (preset, count, foreground, background) in [
        ("dotGrid", 4, (4, 4), (1, 0)),
        ("dotDmnd", 2, (4, 0), (4, 4)),
        ("solidDmnd", 25, (4, 4), (0, 0)),
        ("openDmnd", 12, (4, 1), (4, 4)),
    ] {
        let fill = Element::new("a:pattFill").with("prst", preset);
        let tile = pattern_picture(&fill, None, &BTreeMap::new(), None).unwrap();
        let pixels = image::load_from_memory(&tile.data).unwrap().into_rgba8();
        let ink = [0, 0, 0, 255];
        assert_eq!(
            pixels.pixels().filter(|pixel| pixel.0 == ink).count(),
            count,
            "{preset}"
        );
        assert_eq!(
            pixels.get_pixel(foreground.0, foreground.1).0,
            ink,
            "{preset}"
        );
        assert_eq!(
            pixels.get_pixel(background.0, background.1).0,
            [255; 4],
            "{preset}"
        );
    }
}

#[test]
fn line_pattern_tile_preserves_direction() {
    let fill = Element::new("a:pattFill").with("prst", "horz");
    let picture = pattern_picture(&fill, None, &BTreeMap::new(), None).unwrap();
    let pixels = image::load_from_memory(&picture.data).unwrap().into_rgba8();
    assert_eq!(pixels.get_pixel(1, 0).0, [0, 0, 0, 255]);
    assert_eq!(pixels.get_pixel(0, 1).0, [255; 4]);
    assert_eq!(pixels.get_pixel(1, 4).0, [0, 0, 0, 255]);
    for (preset, coverage) in [
        ("ltVert", 8),
        ("dkHorz", 32),
        ("dashHorz", 8),
        ("ltUpDiag", 8),
        ("dkDnDiag", 32),
        ("wdUpDiag", 24),
        ("dashDnDiag", 8),
    ] {
        let fill = Element::new("a:pattFill").with("prst", preset);
        let tile = pattern_picture(&fill, None, &BTreeMap::new(), None).unwrap();
        let pixels = image::load_from_memory(&tile.data).unwrap().into_rgba8();
        assert_eq!(
            pixels
                .pixels()
                .filter(|pixel| pixel.0 == [0, 0, 0, 255])
                .count(),
            coverage
        );
    }
}

pub(super) fn drawing_fill(props: &Element) -> Option<&Element> {
    props.elements().find(|fill| {
        fill.namespace_uri() == Some(DRAWING_NS)
            && matches!(
                fill.local(),
                "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill"
            )
    })
}

const SHAPE_TEXT_LAYOUT_WARNING: &str = "図形内の文字方向または回転角度を表示できません";

fn parse_shape(
    e: &Element,
    colors: &BTreeMap<String, [u8; 3]>,
    resources: ShapeResources<'_>,
    anchor: DrawingAnchor,
    size: [f32; 2],
    z_order: u32,
    skip_print: bool,
) -> Result<Shape> {
    let ShapeResources {
        theme,
        group_fill,
        images: (drawing, relationships, package),
    } = resources;
    let props = e
        .child("nvSpPr")
        .or_else(|| e.child("nvCxnSpPr"))
        .and_then(|p| p.child("cNvPr"))
        .ok_or("図形の属性がありません")?;
    let id = props.attr("id").ok_or("図形のIDがありません")?;
    let sp = e.child("spPr").ok_or("図形の書式がありません")?;
    let transform = sp.child("xfrm");
    let rotation = super::pictures::drawing_rotation_degrees(
        transform
            .and_then(|x| x.attr("rot"))
            .map(|s| {
                s.trim()
                    .parse::<i64>()
                    .map_err(|_| "図形の回転値が不正です")
            })
            .transpose()?
            .unwrap_or(0),
    );
    let flip_horizontal = super::pictures::picture_flip(transform, "flipH");
    let flip_vertical = super::pictures::picture_flip(transform, "flipV");
    let geometry = match (sp.child("prstGeom"), sp.child("custGeom")) {
        (None, Some(custom)) => geometry_from_paths(custom_paths(custom, local_extent(sp, size))?)?,
        _ => parse_geometry(sp, size)?,
    };
    let fill_reference = e
        .child("style")
        .and_then(|style| style.child("fillRef"))
        .filter(|reference| !matches!(reference.attr("idx"), Some("0" | "1000")));
    let theme_fill = fill_reference.and_then(|reference| theme_fill_style(reference, theme));
    let placeholder = fill_reference.and_then(|reference| color(reference, colors));
    let explicit_fill = drawing_fill(sp);
    let selected_fill = match explicit_fill {
        Some(fill) if fill.local() == "grpFill" => group_fill,
        _ => explicit_fill.or(theme_fill),
    };
    let gradient = selected_fill
        .filter(|fill| fill.local() == "gradFill")
        .and_then(|gradient| {
            super::pptx::sheet_shape_gradient_with_placeholder(gradient, theme, placeholder)
        });
    let picture_fill = {
        let read = || {
            let fill = selected_fill.filter(|fill| fill.local() == "blipFill")?;
            let target = if explicit_fill.is_some() {
                super::pptx::embedded_image_part(relationships, drawing, fill)?
            } else {
                let part = super::colors::theme_part(package);
                let relationships = package.get(&super::pptx::relationship_part(&part)).ok()?;
                super::pptx::embedded_image_part(&relationships, &part, fill)?
            };
            let data = package.parts.get(&target)?;
            let (inset, tile) = if let Some(tile) = fill.child_ns("tile", DRAWING_NS) {
                ([0; 4], Some(super::pptx::picture_tile(fill, tile, data)?))
            } else {
                let stretch = fill.child_ns("stretch", DRAWING_NS)?;
                (
                    super::pptx::picture_insets(stretch.child_ns("fillRect", DRAWING_NS))?,
                    None,
                )
            };
            if matches!(
                fill.attr("rotWithShape").map(str::trim),
                Some("0" | "false")
            ) || i64::from(inset[0]) + i64::from(inset[2]) >= 100_000
                || i64::from(inset[1]) + i64::from(inset[3]) >= 100_000
            {
                return None;
            }
            crate::pictures::dimensions(data).ok()?;
            let mut crop = super::pptx::picture_insets(fill.child_ns("srcRect", DRAWING_NS))?;
            if tile.is_some() {
                crop = crop.map(|value| value.max(0));
            }
            if i64::from(crop[0]) + i64::from(crop[2]) >= 100_000
                || i64::from(crop[1]) + i64::from(crop[3]) >= 100_000
            {
                return None;
            }
            let effects = super::pictures::blip_color_effects_with_theme(
                fill.child_ns("blip", DRAWING_NS)?,
                colors,
            );
            Some(ShapePictureFill {
                data: std::sync::Arc::new(data.clone()),
                crop,
                inset,
                tile,
                grayscale: effects.grayscale,
                bilevel_thresholds: effects.bilevel_thresholds,
                alpha_multipliers: effects.alpha_multipliers,
                alpha_effects: effects.alpha_effects,
                color_pipeline: effects.color_pipeline,
            })
        };
        read().or_else(|| {
            let fill = selected_fill.filter(|fill| fill.local() == "pattFill")?;
            let inherited = theme_fill.filter(|theme| theme.local() == "pattFill");
            pattern_picture(fill, inherited, colors, placeholder)
        })
    };
    let fill = match selected_fill {
        Some(fill) if fill.local() == "solidFill" => {
            let inherited = theme_fill.filter(|theme| theme.local() == "solidFill");
            solid_fill_color(fill, inherited, colors, placeholder)
        }
        Some(fill) if fill.local() == "noFill" => None,
        Some(_)
            if theme_fill.is_some()
                || picture_fill.is_some()
                || gradient.is_some()
                || sp.child("noFill").is_some() =>
        {
            None
        }
        None if explicit_fill.is_some_and(|fill| fill.local() == "grpFill") => None,
        _ => paint(sp, colors).or(placeholder),
    };
    let ln = sp.child("ln");
    let line_reference = e
        .child("style")
        .and_then(|style| style.child("lnRef"))
        .filter(|reference| reference.attr("idx") != Some("0"));
    let theme_line = line_reference.and_then(|reference| theme_line_style(reference, theme));
    let line_color = line_paint([ln, theme_line], line_reference, colors);
    let line_template =
        shape_stroke_with_theme([ln, theme_line], line_color.unwrap_or([0, 0, 0, 255]))?;
    let stroke = line_color.map(|_| line_template);
    let body = e.child("txBody");
    let bp = body.and_then(|b| b.child("bodyPr"));
    let vertical = bp.and_then(|body| body.attr("vert")).map(str::trim);
    let text_rotation = bp
        .and_then(|body| body.attr("rot"))
        .map(|rotation| rotation.trim().parse::<i32>())
        .transpose();
    let unsupported_direction = vertical.is_some_and(|value| {
        !matches!(
            value,
            "horz" | "eaVert" | "vert" | "vert270" | "wordArtVert" | "wordArtVertRtl"
        )
    });
    let text_layout_unsupported = unsupported_direction || text_rotation.is_err();
    let body = body.filter(|_| !unsupported_direction);
    let bp = body.and_then(|b| b.child("bodyPr"));
    let mut paragraphs = vec![];
    let mut paragraph_alignments = vec![];
    let mut paragraph_templates = vec![];
    let mut text_runs = vec![];
    let mut alignment = "left";
    let wrap = bp.and_then(|e| e.attr("wrap")) != Some("none");
    let font_theme = ShapeFontTheme {
        scheme: theme
            .and_then(|theme| theme.child("themeElements"))
            .and_then(|elements| elements.child("fontScheme")),
        reference: e
            .child("style")
            .and_then(|style| style.child("fontRef"))
            .and_then(|font| match font.attr("idx") {
                Some("major") => Some(("+mj-lt", "+mj-ea")),
                Some("minor") => Some(("+mn-lt", "+mn-ea")),
                _ => None,
            }),
    };
    if let Some(body) = body {
        let list = body.child("lstStyle");
        for p in body.elements().filter(|e| e.local() == "p") {
            let ppr = p.child("pPr");
            let level = ppr
                .and_then(|props| props.attr("lvl"))
                .and_then(|level| level.parse::<u8>().ok())
                .filter(|level| *level < 9)
                .unwrap_or(0);
            let level_props = list.and_then(|list| list.child(&format!("lvl{}pPr", level + 1)));
            let list_defaults = list.and_then(|list| list.child("defPPr"));
            let align = [ppr, level_props, list_defaults]
                .into_iter()
                .flatten()
                .find_map(|props| props.attr("algn"));
            paragraph_alignments.push(match align {
                Some("ctr") => ParagraphAlignment::Center,
                Some("r") => ParagraphAlignment::Right,
                Some("just") => ParagraphAlignment::Justify,
                Some("dist") => ParagraphAlignment::Distributed,
                _ => ParagraphAlignment::Left,
            });
            if let Some(align) = align {
                alignment = match align {
                    "ctr" => "center",
                    "r" => "right",
                    _ => "left",
                };
            }
            let mut text = String::new();
            for child in p.elements() {
                match child.local() {
                    "r" | "fld" => {
                        let mut ts = vec![];
                        child.all("t", &mut ts);
                        for t in ts {
                            text.push_str(&t.text());
                        }
                    }
                    "br" => text.push('\n'),
                    _ => {}
                }
            }
            let rpr = p.child("r").and_then(|r| r.child("rPr"));
            let paragraph_defaults = ppr
                .and_then(|p| p.child("defRPr"))
                .or_else(|| p.child("endParaRPr"));
            let mut cascade = [
                paragraph_defaults,
                level_props.and_then(|props| props.child("defRPr")),
                list_defaults.and_then(|props| props.child("defRPr")),
            ]
            .into_iter()
            .flatten();
            let defaults = cascade.next().cloned().map(|mut defaults| {
                for inherited in cascade {
                    inherit_shape_run_properties(&mut defaults, inherited);
                }
                defaults
            });
            let (style, _) = shape_run_style(rpr, defaults.as_ref(), colors, wrap, font_theme);
            text_runs.push(read_shape_runs(
                p,
                defaults.as_ref(),
                colors,
                wrap,
                font_theme,
            ));
            let mut template = p.clone();
            for name in ["r", "fld", "br"] {
                template.remove(name);
            }
            if (level_props.is_some() || list_defaults.is_some())
                && let Some(mut defaults) = defaults
            {
                if template.child("pPr").is_none() {
                    let props = template.new_child("pPr");
                    template.children.insert(0, Node::Element(props));
                }
                let props = template.child_mut("pPr").unwrap();
                defaults.name = props.new_child("defRPr").name;
                if let Some(existing) = props.child_mut("defRPr") {
                    *existing = defaults;
                } else {
                    let index = props
                        .children
                        .iter()
                        .position(|node| matches!(node, Node::Element(e) if e.local() == "extLst"))
                        .unwrap_or(props.children.len());
                    props.children.insert(index, Node::Element(defaults));
                }
            }
            paragraph_templates
                .push(String::from_utf8(template.bytes()).expect("XML serializer emits UTF-8"));
            let paragraph_layers = [ppr, level_props, list_defaults];
            let margin = |name| {
                paragraph_layers
                    .into_iter()
                    .flatten()
                    .find_map(|props| props.attr(name))
                    .and_then(|value| drawing_text_offset(value, false))
                    .unwrap_or(0.)
            };
            let line = paragraph_layers
                .into_iter()
                .flatten()
                .find_map(|props| props.child_ns("lnSpc", DRAWING_NS))
                .and_then(drawing_line_spacing);
            let drawing_spacing = ["spcBef", "spcAft"].map(|name| {
                paragraph_layers
                    .into_iter()
                    .flatten()
                    .find_map(|props| props.child_ns(name, DRAWING_NS))
                    .and_then(drawing_text_measure)
            });
            let mut tabs: Vec<_> = paragraph_layers
                .into_iter()
                .flatten()
                .find_map(|props| props.child_ns("tabLst", DRAWING_NS))
                .map(|list| {
                    list.elements()
                        .filter(|tab| tab.local() == "tab" && tab.namespace_uri() == Some(DRAWING_NS))
                        .take(32)
                        .filter_map(|tab| {
                            let position = drawing_text_offset(tab.attr("pos")?, true)?;
                            let alignment = match tab.attr("algn").unwrap_or("l") {
                                "l" => TabAlignment::Start,
                                "ctr" => TabAlignment::Center,
                                "r" => TabAlignment::End,
                                "dec" => TabAlignment::Decimal,
                                _ => return None,
                            };
                            Some(TabStop {
                                position,
                                alignment,
                                leader: None,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            tabs.sort_by(|a, b| a.position.total_cmp(&b.position));
            let bullet_property = |names: &[&str]| {
                paragraph_layers.into_iter().flatten().find_map(|props| {
                    props
                        .elements()
                        .find(|child| names.contains(&child.local()))
                })
            };
            let bullet_size = bullet_property(&["buSzTx", "buSzPct", "buSzPts"])
                .and_then(super::pptx::drawing_bullet_size);
            let drawing_bullet = bullet_property(&["buNone", "buChar", "buAutoNum", "buBlip"])
                .and_then(|bullet| match bullet.local() {
                    "buNone" => Some(DrawingBullet::None),
                    "buBlip" => {
                        let part =
                            super::pptx::embedded_image_part(relationships, drawing, bullet)?;
                        let data = package.parts.get(&part)?;
                        crate::pictures::dimensions(data).ok()?;
                        let effects = super::pictures::blip_color_effects_with_theme(
                            bullet.child_ns("blip", DRAWING_NS)?,
                            colors,
                        );
                        Some(DrawingBullet::Image {
                            xml: String::from_utf8(bullet.bytes())
                                .expect("XML serializer emits UTF-8"),
                            data: std::sync::Arc::new(data.clone()),
                            size: bullet_size,
                            grayscale: effects.grayscale,
                            alpha_multipliers: effects.alpha_multipliers,
                            bilevel_thresholds: effects.bilevel_thresholds,
                            alpha_effects: effects.alpha_effects,
                            color_pipeline: effects.color_pipeline,
                        })
                    }
                    "buChar" | "buAutoNum" => {
                        let (text, numbering) = if bullet.local() == "buChar" {
                            (bullet.attr("char")?.to_owned(), None)
                        } else {
                            (
                                String::new(),
                                Some(DrawingNumbering {
                                    scheme: bullet.attr("type")?.to_owned(),
                                    start: bullet
                                        .attr("startAt")
                                        .and_then(super::pptx::drawing_list_start),
                                }),
                            )
                        };
                        let font = bullet_property(&["buFontTx", "buFont"])
                            .and_then(|font| font.attr("typeface"))
                            .and_then(|font| {
                                super::pptx::drawing_theme_font(font_theme.scheme, font, None)
                            })
                            .map(str::to_owned);
                        let color = bullet_property(&["buClrTx", "buClr"])
                            .and_then(|fill| color(fill, colors))
                            .map(|[r, g, b, _]| [r, g, b]);
                        Some(DrawingBullet::Marker {
                            text,
                            numbering,
                            font,
                            color,
                            size: bullet_size,
                        })
                    }
                    _ => None,
                });
            paragraphs.push(Paragraph {
                format: ParagraphFormat {
                    line,
                    kinsoku: paragraph_layers.into_iter().flatten().find_map(|props| {
                        match props.attr("eaLnBrk")? {
                            "1" | "true" => Some(true),
                            "0" | "false" => Some(false),
                            _ => None,
                        }
                    }),
                    drawing_spacing,
                    drawing_tab_interval: paragraph_layers
                        .into_iter()
                        .flatten()
                        .find_map(|props| props.attr("defTabSz"))
                        .and_then(|value| drawing_text_offset(value, false))
                        .filter(|size| *size > 0.),
                    tabs,
                    drawing_bullet,
                    drawing_list_level: level,
                    indent: ParagraphIndent {
                        left: margin("marL"),
                        right: margin("marR"),
                        first_line: paragraph_layers
                            .into_iter()
                            .flatten()
                            .find_map(|props| props.attr("indent"))
                            .and_then(|value| drawing_text_offset(value, true))
                            .unwrap_or(0.),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                page_break_before: false,
                text,
                style,
            });
        }
    }
    let margin = |key, default| {
        bp.and_then(|e| e.attr(key))
            .and_then(|s| s.parse::<f32>().ok())
            .map(|v| v / 12700.)
            .unwrap_or(default)
    };
    let effects = shape_effects(e, sp, colors, theme);
    Ok(Shape {
        name: props.attr("name").unwrap_or("図形").into(),
        rotation,
        flip_horizontal,
        flip_vertical,
        geometry,
        group_shear: None,
        anchor,
        gradient_fill: gradient,
        picture_fill,
        fill,
        stroke,
        shadow_locked: inherited_effects(e, sp, theme, &["outerShdw"]).is_err(),
        glow_locked: inherited_effects(e, sp, theme, &["glow"]).is_err(),
        soft_edge_locked: inherited_effects(e, sp, theme, &["softEdge"]).is_err(),
        shadow: outer_shadow(effects, colors),
        glow: shape_glow(effects, colors),
        soft_edge: effects
            .and_then(|(effects, _)| {
                let value = effects
                    .child_ns("softEdge", DRAWING_NS)?
                    .attr("rad")?
                    .trim()
                    .parse::<i64>()
                    .ok()? as f32
                    / 12_700.;
                (0. ..=144.).contains(&value).then_some(value)
            })
            .unwrap_or(0.),
        line_ends: ["headEnd", "tailEnd"].map(|name| {
            let end = [ln, theme_line]
                .into_iter()
                .flatten()
                .find_map(|line| line.child(name))?;
            let kind = end.attr("type").unwrap_or("none");
            if kind == "none" {
                return None;
            }
            Some(SlideLineEnd {
                kind: kind.into(),
                width: end.attr("w").unwrap_or("med").into(),
                length: end.attr("len").unwrap_or("med").into(),
            })
        }),
        text: paragraphs,
        text_layout_unsupported,
        paragraph_alignments,
        paragraph_templates,
        text_runs,
        alignment: alignment.into(),
        vertical_alignment: match bp.and_then(|b| b.attr("anchor")) {
            Some("ctr") => "center",
            Some("b") => "bottom",
            _ => "top",
        }
        .into(),
        text_margins: [
            margin("lIns", 7.2),
            margin("tIns", 3.6),
            margin("rIns", 7.2),
            margin("bIns", 3.6),
        ],
        text_font_scale: bp.and_then(|props| props.child("normAutofit")).map(|fit| {
            fit.attr("fontScale")
                .and_then(super::colors::drawing_percentage)
                .filter(|scale| (0.01..=1.).contains(scale))
                .unwrap_or(1.) as f32
        }),
        text_line_reduction: bp
            .and_then(|props| props.child("normAutofit"))
            .and_then(|fit| fit.attr("lnSpcReduction"))
            .and_then(super::colors::drawing_percentage)
            .filter(|value| (0. ..=1.).contains(value))
            .map(|value| value as f32),
        text_rotation: text_rotation.ok().flatten(),
        text_upright: bp.is_some_and(|b| matches!(b.attr("upright"), Some("1" | "true"))),
        hidden: matches!(props.attr("hidden").map(str::trim), Some("1" | "true")),
        text_east_asian_vertical: vertical == Some("eaVert"),
        text_word_art_rtl: match vertical {
            Some("wordArtVert") => Some(false),
            Some("wordArtVertRtl") => Some(true),
            _ => None,
        },
        text_sideways: match vertical {
            Some("vert") => 90,
            Some("vert270") => 270,
            _ => 0,
        },
        text_rectangle: text_rectangle(sp, size),
        custom_source: None,
        source_id: Some(id.into()),
        z_order,
        skip_print,
    })
}
struct GroupRead<'a> {
    orientation: Option<GroupOrientation>,
    anchor: &'a DrawingAnchor,
    size: [f32; 2],
    colors: &'a BTreeMap<String, [u8; 3]>,
    theme: Option<&'a Element>,
    z_order: u32,
    skip_print: bool,
    images: (&'a str, &'a Element, &'a Package),
    sheet: &'a Sheet,
    font_theme: Option<&'a Element>,
}

#[derive(Default)]
pub(super) struct GroupMembers {
    pub shapes: Vec<GroupedSheetShape>,
    pub pictures: Vec<GroupedSheetPicture>,
    pub charts: Vec<GroupedSheetChart>,
    media: BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    warnings: Vec<String>,
}

fn drawing_rect(transform: &Element, off: &str, ext: &str) -> Option<[f64; 4]> {
    let off = transform.child_ns(off, DRAWING_NS)?;
    let ext = transform.child_ns(ext, DRAWING_NS)?;
    let number =
        |element: &Element, name| element.attr(name)?.parse::<i64>().ok().map(|v| v as f64);
    Some([
        number(off, "x")?,
        number(off, "y")?,
        number(ext, "cx")?,
        number(ext, "cy")?,
    ])
}

#[derive(Clone, Copy)]
struct GroupTransform {
    origin: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl GroupTransform {
    const IDENTITY: Self = Self {
        origin: [0., 0.],
        x: [1., 0.],
        y: [0., 1.],
    };

    fn vector(self, [x, y]: [f64; 2]) -> [f64; 2] {
        [self.x[0] * x + self.y[0] * y, self.x[1] * x + self.y[1] * y]
    }

    fn point(self, point: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.vector(point);
        [self.origin[0] + x, self.origin[1] + y]
    }

    fn child_group(
        self,
        transform: &Element,
        [x, y, w, h]: [f64; 4],
        orientation: Option<GroupOrientation>,
    ) -> Result<Self> {
        let orientation = match orientation {
            Some(value) => value,
            None => read_group_orientation(transform)?,
        };
        let (sin, cos) = (orientation.rotation as f64 / 60_000.)
            .to_radians()
            .sin_cos();
        let [cx, cy, cw, ch] = drawing_rect(transform, "chOff", "chExt")
            .filter(|[_, _, width, height]| *width > 0. && *height > 0.)
            .ok_or("図形グループの子座標範囲が不正です")?;
        let [fx, fy] = orientation.flips.map(|flip| if flip { -1. } else { 1. });
        let (sx, sy) = (w / cw * fx, h / ch * fy);
        let x_axis = self.vector([cos * sx, sin * sx]);
        let y_axis = self.vector([-sin * sy, cos * sy]);
        let [mx, my] = self.point([x + w / 2., y + h / 2.]);
        let (u, v) = (cx + cw / 2., cy + ch / 2.);
        Ok(Self {
            origin: [
                mx - x_axis[0] * u - y_axis[0] * v,
                my - x_axis[1] * u - y_axis[1] * v,
            ],
            x: x_axis,
            y: y_axis,
        })
    }

    fn shape_axes(self, rotation: f32) -> Result<GroupShapeAxes> {
        let (sin, cos) = f64::from(rotation).to_radians().sin_cos();
        let [ux, uy] = self.vector([cos, sin]);
        let [vx, vy] = self.vector([-sin, cos]);
        let sx = ux.hypot(uy);
        let cross = ux * vy - uy * vx;
        let sy = cross.abs() / sx;
        if sx <= 0. || sy <= 0. || !sx.is_finite() || !sy.is_finite() {
            return Err("図形グループの変換が退化しています".into());
        }
        let flip_h =
            self.x[0] < 0. && self.x[1].abs() <= sx * 0.00001 && self.y[0].abs() <= sy * 0.00001;
        let flip_v = (cross < 0.) ^ flip_h;
        let angle = if flip_h {
            (-uy).atan2(-ux)
        } else {
            uy.atan2(ux)
        };
        let skew = (ux * vx + uy * vy) / (sx * sy);
        if !(-100. ..=100.).contains(&skew) {
            return Err("図形グループのせん断が大きすぎます".into());
        }
        let (ex, ey) = (ux / sx, uy / sx);
        let (fx, fy) = (-ey * cross.signum(), ex * cross.signum());
        let shear = (skew.abs() > 0.00001).then(|| {
            [
                1. + skew * ex * fx,
                skew * ex * fy,
                skew * ey * fx,
                1. + skew * ey * fy,
            ]
            .map(|v| v as f32)
        });
        Ok(GroupShapeAxes {
            scale: [sx, sy],
            rotation: angle.to_degrees().rem_euclid(360.) as f32,
            flips: [flip_h, flip_v],
            shear,
        })
    }
}

struct GroupShapeAxes {
    scale: [f64; 2],
    rotation: f32,
    flips: [bool; 2],
    shear: Option<[f32; 4]>,
}

fn read_group(
    group: &Element,
    context: &GroupRead<'_>,
    parent: GroupTransform,
    bounds: [f64; 4],
    depth: u8,
    (parent_hidden, parent_fill): (bool, Option<&Element>),
    members: &mut GroupMembers,
) -> Result<()> {
    if depth >= 32 {
        return Err("図形グループの入れ子が深すぎます".into());
    }
    let hidden = parent_hidden
        || group
            .child_in_vocabulary("nvGrpSpPr")
            .and_then(|props| props.child_in_vocabulary("cNvPr"))
            .is_some_and(|props| matches!(props.attr("hidden").map(str::trim), Some("1" | "true")));
    let transform = group_transform(group)?;
    let group_fill = match group.child_in_vocabulary("grpSpPr").and_then(drawing_fill) {
        Some(fill) if fill.local() == "grpFill" => parent_fill,
        fill => fill,
    };
    let orientation = if depth == 0 {
        context.orientation
    } else {
        None
    };
    let mapping = parent.child_group(transform, bounds, orientation)?;
    for child in group.elements() {
        if child.namespace_uri() != group.namespace_uri()
            || matches!(child.local(), "nvGrpSpPr" | "grpSpPr" | "extLst")
        {
            continue;
        }
        if let Err(error) = read_group_member(
            child,
            context,
            mapping,
            depth,
            (hidden, group_fill),
            members,
        ) {
            members.warnings.push(error);
        }
    }
    Ok(())
}

fn read_group_member(
    child: &Element,
    context: &GroupRead<'_>,
    mapping: GroupTransform,
    depth: u8,
    (hidden, group_fill): (bool, Option<&Element>),
    members: &mut GroupMembers,
) -> Result<()> {
    let transform = match child.local() {
        "sp" | "cxnSp" | "pic" => child.child_in_vocabulary("spPr"),
        "grpSp" => child.child_in_vocabulary("grpSpPr"),
        "graphicFrame" => Some(child),
        _ => return Err("グループ内の図形以外の要素は未対応です".into()),
    };
    let transform = transform
        .and_then(|e| {
            if child.local() == "graphicFrame" {
                e.child_in_vocabulary("xfrm")
            } else {
                e.child_ns("xfrm", DRAWING_NS)
            }
        })
        .ok_or("グループ内の図形位置が不正です")?;
    let bounds @ [x, y, w, h] = drawing_rect(transform, "off", "ext")
        .filter(|[_, _, w, h]| *w >= 0. && *h >= 0.)
        .ok_or("グループ内の図形位置が不正です")?;
    if child.local() == "grpSp" {
        return read_group(
            child,
            context,
            mapping,
            bounds,
            depth + 1,
            (hidden, group_fill),
            members,
        );
    }
    let rotation = super::drawing_rotation_degrees(
        transform
            .attr("rot")
            .map_or(Some(0), |v| v.trim().parse::<i64>().ok())
            .ok_or("図形の回転値が不正です")?,
    );
    let axes = mapping.shape_axes(rotation)?;
    let [sx, sy] = axes.scale;
    let (width, height) = ((w * sx) as f32, (h * sy) as f32);
    if !width.is_finite() || !height.is_finite() || width == 0. && height == 0. {
        return Err("グループ内の図形寸法が不正です".into());
    }
    let [mx, my] = mapping.point([x + w / 2., y + h / 2.]).map(|v| v as f32);
    let [group_w, group_h] = context.size;
    let relative = [
        (mx - width / 2.) / group_w,
        (my - height / 2.) / group_h,
        width / group_w,
        height / group_h,
    ];
    let anchor = DrawingAnchor::Absolute {
        x: 0.,
        y: 0.,
        width,
        height,
    };
    let order = members.shapes.len() + members.pictures.len() + members.charts.len();
    if child.local() == "graphicFrame" {
        let chart = child
            .child("graphic")
            .and_then(|graphic| graphic.child("graphicData"))
            .and_then(|data| {
                data.child_ns(
                    "chart",
                    "http://schemas.openxmlformats.org/drawingml/2006/chart",
                )
            })
            .ok_or("グループ内のグラフ以外のフレームは未対応です")?;
        let source_sheet = super::charts::grouped_chart_source(chart, context.images)?
            .filter(|name| !name.eq_ignore_ascii_case(&context.sheet.name));
        let series_sources = super::charts::grouped_chart_series_sources(chart, context.images)?;
        let reference_sheet = source_sheet.as_deref().map(Sheet::new);
        let mut chart = super::charts::read_chart(
            chart,
            context.images,
            (context.colors, context.font_theme),
            reference_sheet.as_ref().unwrap_or(context.sheet),
            (Some(anchor), context.z_order, context.skip_print),
            false,
        )?
        .ok_or("グループ内のグラフ形式は未対応です")?;
        chart.hidden = hidden || super::charts::chart_frame_hidden(child);
        members.charts.push(GroupedSheetChart {
            group_anchor: context.anchor.clone(),
            relative,
            chart,
            source_sheet,
            series_sources,
            rotation: axes.rotation,
            flips: axes.flips,
            shear: axes.shear,
            order,
        });
        return Ok(());
    }
    if child.local() == "pic" {
        let mut picture = super::pictures::read_picture(
            child,
            context.images,
            &mut members.media,
            anchor,
            context.z_order,
            context.skip_print,
            context.colors,
        )?;
        picture.hidden |= hidden;
        picture.rotation = axes.rotation;
        if let Some(grayscale) = picture.source_id.as_ref().and_then(|id| {
            context
                .sheet
                .group_picture_grayscale_edits
                .get(&context.z_order)?
                .get(id)
        }) {
            picture.grayscale = Some(*grayscale);
        }
        if let Some(alpha) = picture.source_id.as_ref().and_then(|id| {
            context
                .sheet
                .group_picture_alpha_edits
                .get(&context.z_order)?
                .get(id)
        }) {
            picture.alpha_multipliers.clone_from(alpha);
        }
        if let Some(adjustment) = picture.source_id.as_ref().and_then(|id| {
            context
                .sheet
                .group_picture_luminance_edits
                .get(&context.z_order)?
                .get(id)
        }) {
            picture.set_luminance(*adjustment);
        }
        picture.flip_horizontal ^= axes.flips[0];
        picture.flip_vertical ^= axes.flips[1];
        members.pictures.push(GroupedSheetPicture {
            group_anchor: context.anchor.clone(),
            relative,
            picture,
            shear: axes.shear,
            order,
        });
        return Ok(());
    }
    let mut shape = parse_shape(
        child,
        context.colors,
        ShapeResources {
            theme: context.theme,
            group_fill,
            images: context.images,
        },
        anchor,
        [width, height],
        context.z_order,
        context.skip_print,
    )?;
    shape.hidden |= hidden;
    if let Some(ShapeTextRectangle::Guided(rect)) = &mut shape.text_rectangle {
        rect.grouped = true;
    }
    if let Some(fill) = context
        .sheet
        .group_fill_edits
        .get(&context.z_order)
        .and_then(|edits| shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        shape.fill = *fill;
        shape.gradient_fill = None;
        shape.picture_fill = None;
    }
    let local_line = child.child("spPr").and_then(|props| props.child("ln"));
    let theme_line = child
        .child("style")
        .and_then(|style| style.child("lnRef"))
        .and_then(|reference| theme_line_style(reference, context.theme));
    let mut line_template = match &shape.stroke {
        Some(stroke) => stroke.clone(),
        None => shape_stroke_with_theme([local_line, theme_line], [0, 0, 0, 255])?,
    };
    if let Some(width) = context
        .sheet
        .group_line_width_edits
        .get(&context.z_order)
        .and_then(|edits| shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        let mut ln = local_line.cloned().unwrap_or_else(|| Element::new("a:ln"));
        if context
            .sheet
            .group_line_dash_edits
            .get(&context.z_order)
            .is_some_and(|edits| {
                shape
                    .source_id
                    .as_ref()
                    .is_some_and(|id| edits.contains_key(id))
            })
        {
            ln.remove("prstDash");
            ln.remove("custDash");
            ln.push(Element::new("a:prstDash").with("val", "solid"));
        }
        ln.set("w", &width.to_string());
        line_template = shape_stroke_with_theme([Some(&ln), theme_line], line_template.color)?;
        if shape.stroke.is_some() {
            shape.stroke = Some(line_template.clone());
        }
    }
    if let Some(dash) = context
        .sheet
        .group_line_dash_edits
        .get(&context.z_order)
        .and_then(|edits| shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        line_template.dash = dash.segments(line_template.width);
        if let Some(stroke) = &mut shape.stroke {
            stroke.dash.clone_from(&line_template.dash);
        }
    }
    if let Some(color) = context
        .sheet
        .group_line_color_edits
        .get(&context.z_order)
        .and_then(|edits| shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        shape.stroke = color.map(|color| {
            line_template.color = color;
            line_template.clone()
        });
    }
    if let Some(style) = context
        .sheet
        .group_stroke_style_edits
        .get(&context.z_order)
        .and_then(|edits| shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        line_template.style = *style;
        if let Some(stroke) = &mut shape.stroke {
            stroke.style = *style;
        }
    }
    if let Some(ends) = context
        .sheet
        .group_line_end_edits
        .get(&context.z_order)
        .and_then(|edits| shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        for (target, edit) in shape.line_ends.iter_mut().zip(ends) {
            match edit {
                GroupLineEnd::Keep => {}
                GroupLineEnd::Clear => *target = None,
                GroupLineEnd::Set(end) => *target = Some(end.clone()),
            }
        }
    }
    shape.rotation = axes.rotation;
    shape.flip_horizontal ^= axes.flips[0];
    shape.flip_vertical ^= axes.flips[1];
    shape.group_shear = axes.shear;
    let mut member = GroupedSheetShape {
        line_template: Some(line_template),
        text_editable: !shape.text_layout_unsupported && group_shape_text_editable(child),
        group_anchor: context.anchor.clone(),
        relative,
        shape,
        order,
    };
    if let Some(text) = context
        .sheet
        .group_shape_text_edits
        .get(&context.z_order)
        .and_then(|edits| member.shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        for (index, runs) in text.clone().into_runs() {
            for (run, text) in runs {
                member.replace_text(index, run, text);
            }
        }
    }
    if let Some(alignment) = context
        .sheet
        .group_text_alignment_edits
        .get(&context.z_order)
        .and_then(|edits| member.shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        alignment.apply(&mut member.shape);
    }
    if let Some(paragraphs) = context
        .sheet
        .group_text_run_style_edits
        .get(&context.z_order)
        .and_then(|edits| member.shape.source_id.as_ref().and_then(|id| edits.get(id)))
    {
        for (&paragraph, runs) in paragraphs {
            for (&run, edit) in runs {
                member.apply_text_run_style(paragraph, run, edit);
            }
        }
    }
    if member.shape.text_layout_unsupported {
        members.warnings.push(SHAPE_TEXT_LAYOUT_WARNING.into());
    }
    members.shapes.push(member);
    Ok(())
}

pub fn read(
    p: &Package,
    part: &str,
    root: &Element,
    sheet: &Sheet,
) -> (Vec<Shape>, GroupMembers, Vec<String>) {
    read_drawings(p, part, root, sheet, None)
}

pub(crate) fn relocate_group(
    doc: &Document,
    sheet_index: usize,
    order: u32,
    anchor: &DrawingAnchor,
    orientation: Option<GroupOrientation>,
) -> Result<impl FnOnce(&mut Sheet) + use<>> {
    let Content::Sheets(sheets) = &doc.content else {
        return Err("シートを選択してください".into());
    };
    let sheet = sheets.get(sheet_index).ok_or("シートがありません")?;
    let p = doc.package.as_deref().ok_or("元の図形データがありません")?;
    let part = sheet
        .source_part
        .as_deref()
        .ok_or("元のシートがありません")?;
    let root = p.get(part)?;
    let print = sheet.group_print(order).ok_or("図形グループがありません")?;
    let (_, members, warnings) = read_drawings(
        p,
        part,
        &root,
        sheet,
        Some((
            order,
            anchor,
            print,
            orientation.or_else(|| sheet.group_orientation_edits.get(&order).copied()),
        )),
    );
    if members.shapes.is_empty() && members.pictures.is_empty() && members.charts.is_empty() {
        return Err(warnings
            .into_iter()
            .next()
            .unwrap_or_else(|| "図形グループを読み込めません".into()));
    }
    Ok(move |sheet: &mut Sheet| {
        if let Some(orientation) = orientation {
            sheet.group_orientation_edits.insert(order, orientation);
        }
        sheet.grouped_shapes.retain(|m| m.shape.z_order != order);
        sheet
            .grouped_pictures
            .retain(|m| m.picture.z_order != order);
        sheet.grouped_charts.retain(|m| m.chart.z_order != order);
        sheet.grouped_shapes.extend(members.shapes);
        sheet.grouped_pictures.extend(members.pictures);
        sheet.grouped_charts.extend(members.charts);
    })
}

fn load_sheet_drawing(p: &Package, part: &str, root: &Element) -> Result<(String, Element)> {
    let rid = root
        .child_in_vocabulary("drawing")
        .and_then(|e| e.attr("r:id"))
        .ok_or("no drawing")?;
    let drawing = super::charts::drawing_target(p, part, rid, "drawing")?;
    let root = p.get(&drawing)?;
    Ok((drawing, root))
}

pub(super) fn group_transform(group: &Element) -> Result<&Element> {
    group
        .child_in_vocabulary("grpSpPr")
        .and_then(|props| props.child_ns("xfrm", DRAWING_NS))
        .ok_or_else(|| "図形グループの変換がありません".into())
}

pub(super) fn read_group_orientation(transform: &Element) -> Result<GroupOrientation> {
    let rotation = transform
        .attr("rot")
        .map_or(Some(0), |v| v.trim().parse::<i64>().ok())
        .ok_or("図形グループの回転値が不正です")?
        .rem_euclid(21_600_000);
    Ok(GroupOrientation {
        rotation,
        flips: ["flipH", "flipV"].map(|key| super::pictures::picture_flip(Some(transform), key)),
    })
}

pub(crate) fn group_orientation(
    doc: &Document,
    sheet: &Sheet,
    order: u32,
) -> Result<GroupOrientation> {
    if let Some(edit) = sheet.group_orientation_edits.get(&order) {
        return Ok(*edit);
    }
    let p = doc.package.as_deref().ok_or("元の図形データがありません")?;
    let part = sheet
        .source_part
        .as_deref()
        .ok_or("元のシートがありません")?;
    let (_, draw) = load_sheet_drawing(p, part, &p.get(part)?)?;
    let group = draw
        .elements()
        .nth(order as usize)
        .and_then(|anchor| anchor.child_in_vocabulary("grpSp"))
        .ok_or("図形グループがありません")?;
    read_group_orientation(group_transform(group)?)
}

fn read_drawings(
    p: &Package,
    part: &str,
    root: &Element,
    sheet: &Sheet,
    placement: Option<(u32, &DrawingAnchor, bool, Option<GroupOrientation>)>,
) -> (Vec<Shape>, GroupMembers, Vec<String>) {
    let Ok((drawing, draw)) = load_sheet_drawing(p, part, root) else {
        return (vec![], GroupMembers::default(), vec![]);
    };
    let relationships = p
        .get(&relpath(&drawing))
        .unwrap_or_else(|_| Element::new("Relationships"));
    let theme = p.get(&super::colors::theme_part(p)).ok();
    let colors = theme_colors(theme.as_ref());
    let (mut shapes, mut grouped, mut warnings) = (vec![], GroupMembers::default(), vec![]);
    let font_theme = super::charts::chart_font_theme(p);
    for (z, node) in draw.elements().enumerate() {
        if placement.is_some_and(|(order, _, _, _)| z as u32 != order) {
            continue;
        }
        if let Some(group) = node.child_in_vocabulary("grpSp") {
            let result = (|| {
                let anchor = match placement {
                    Some((_, anchor, _, _)) => anchor.clone(),
                    None => {
                        read_anchor(node, sheet).ok_or("図形グループのアンカー形式は未対応です")?
                    }
                };
                let [_, _, w, h] = anchor.bounds(sheet).ok_or("図形グループの位置が不正です")?;
                let context = GroupRead {
                    orientation: placement.and_then(|(_, _, _, value)| value),
                    anchor: &anchor,
                    size: [w, h],
                    colors: &colors,
                    theme: theme.as_ref(),
                    z_order: z as u32,
                    skip_print: placement
                        .map_or_else(|| drawing_skips_print(node), |(_, _, print, _)| !print),
                    images: (&drawing, &relationships, p),
                    sheet,
                    font_theme: font_theme.as_ref(),
                };
                let mut members = GroupMembers::default();
                read_group(
                    group,
                    &context,
                    GroupTransform::IDENTITY,
                    [0., 0., f64::from(w), f64::from(h)],
                    0,
                    (false, None),
                    &mut members,
                )?;
                grouped.shapes.extend(members.shapes);
                grouped.pictures.extend(members.pictures);
                grouped.charts.extend(members.charts);
                warnings.extend(
                    members
                        .warnings
                        .into_iter()
                        .map(|error| format!("図形グループ: {error}（元パーツは保持します）")),
                );
                Ok::<_, String>(())
            })();
            if let Err(error) = result {
                warnings.push(format!("図形グループ: {error}（元パーツは保持します）"));
            }
        } else if shape_node(node).is_some() {
            let resources = ShapeResources {
                theme: theme.as_ref(),
                group_fill: None,
                images: (&drawing, &relationships, p),
            };
            match parse(node, &colors, resources, z as u32, sheet) {
                Ok(s) => {
                    if s.text_layout_unsupported {
                        warnings.push(format!(
                            "図形: {SHAPE_TEXT_LAYOUT_WARNING}（元パーツは保持します）"
                        ));
                    }
                    shapes.push(s);
                }
                Err(e) => warnings.push(format!("図形: {e}（元パーツは保持します）")),
            }
        }
    }
    (shapes, grouped, warnings)
}
fn solid(color: [u8; 4]) -> Element {
    let mut fill = Element::new("a:solidFill");
    let mut c = Element::new("a:srgbClr").with(
        "val",
        &format!("{:02X}{:02X}{:02X}", color[0], color[1], color[2]),
    );
    if color[3] != 255 {
        c.push(Element::new("a:alpha").with(
            "val",
            &((color[3] as f32 / 255. * 100000.).round() as u32).to_string(),
        ));
    }
    fill.push(c);
    fill
}
pub(super) fn geometry_xml(geometry: &ShapeGeometry) -> Element {
    match geometry {
        ShapeGeometry::Preset(name) => {
            let mut e = Element::new("a:prstGeom").with("prst", name);
            e.push(Element::new("a:avLst"));
            e
        }
        ShapeGeometry::AdjustedPreset { name, adjustments } => {
            let mut preset = Element::new("a:prstGeom").with("prst", name);
            let mut values = Element::new("a:avLst");
            for (name, value) in adjustments {
                values.push(
                    Element::new("a:gd")
                        .with("name", name)
                        .with("fmla", &format!("val {value}")),
                );
            }
            preset.push(values);
            preset
        }
        ShapeGeometry::Custom(commands) => {
            custom_geometry_xml([path_xml(commands, true, true, PathShading::Normal)])
        }
        ShapeGeometry::Layered(paths) => custom_geometry_xml(
            paths
                .iter()
                .map(|path| path_xml(&path.commands, path.fill, path.stroke, path.shading)),
        ),
    }
}

fn custom_geometry_xml(paths: impl IntoIterator<Item = Element>) -> Element {
    let mut e = Element::new("a:custGeom");
    for name in ["a:avLst", "a:gdLst", "a:ahLst", "a:cxnLst"] {
        e.push(Element::new(name));
    }
    e.push(
        Element::new("a:rect")
            .with("l", "0")
            .with("t", "0")
            .with("r", "r")
            .with("b", "b"),
    );
    let mut list = Element::new("a:pathLst");
    for path in paths {
        list.push(path);
    }
    e.push(list);
    e
}

pub(super) fn path_xml(
    commands: &[PathCommand],
    fill: bool,
    stroke: bool,
    shading: PathShading,
) -> Element {
    let mut path = Element::new("a:path")
        .with("w", "1000000")
        .with("h", "1000000");
    let fill_mode = match (fill, shading) {
        (false, _) => Some("none"),
        (_, PathShading::Normal) => None,
        (_, PathShading::Lighten) => Some("lighten"),
        (_, PathShading::LightenLess) => Some("lightenLess"),
        (_, PathShading::Darken) => Some("darken"),
        (_, PathShading::DarkenLess) => Some("darkenLess"),
    };
    if let Some(mode) = fill_mode {
        path.set("fill", mode);
    }
    if !stroke {
        path.set("stroke", "0");
    }
    for cmd in commands {
        let (name, pts): (&str, &[f32]) = match cmd {
            PathCommand::Move(p) => ("a:moveTo", p),
            PathCommand::Line(p) => ("a:lnTo", p),
            PathCommand::Quad(p) => ("a:quadBezTo", p),
            PathCommand::Cubic(p) => ("a:cubicBezTo", p),
            PathCommand::Close => ("a:close", &[]),
        };
        let mut c = Element::new(name);
        for p in pts.chunks_exact(2) {
            c.push(
                Element::new("a:pt")
                    .with("x", &((p[0] * 1000000.).round() as i64).to_string())
                    .with("y", &((p[1] * 1000000.).round() as i64).to_string()),
            );
        }
        path.push(c);
    }
    path
}
fn numbering_xml(mut element: Element, numbering: &DrawingNumbering) -> Element {
    element.set("type", &numbering.scheme);
    if let Some(start) = numbering.start {
        element.set("startAt", &start.to_string());
    }
    element
}

fn bullet_size_xml(size: DrawingTextMeasure) -> Element {
    let (name, value) = match size {
        DrawingTextMeasure::Points(points) => ("a:buSzPts", points * 100.),
        DrawingTextMeasure::Ratio(ratio) => ("a:buSzPct", ratio * 100_000.),
    };
    Element::new(name).with("val", &(value.round() as u32).to_string())
}

fn set_picture_bullet_size(props: &mut Element, size: DrawingTextMeasure) {
    for name in ["buSzPct", "buSzPts", "buSzTx"] {
        props.remove(name);
    }
    let position = props
        .children
        .iter()
        .position(|node| {
            matches!(
                node, Node::Element(element) if drawing_paragraph_child_rank(element.local()) > 4
            )
        })
        .unwrap_or(props.children.len());
    props.children.insert(
        position,
        Node::Element(bullet_size_xml(size).with("xmlns:a", DRAWING_NS)),
    );
}

fn text_xml(shape: &Shape, original: Option<&Shape>) -> Result<Element> {
    let mut body = Element::new("xdr:txBody");
    let mut pr = Element::new("a:bodyPr").with(
        "anchor",
        match shape.vertical_alignment.as_str() {
            "center" => "ctr",
            "bottom" => "b",
            _ => "t",
        },
    );
    for (key, v) in ["lIns", "tIns", "rIns", "bIns"]
        .into_iter()
        .zip(shape.text_margins)
    {
        pr.set(key, &((v * 12700.).round() as i64).to_string());
    }
    pr.set(
        "wrap",
        if shape.text.first().is_some_and(|p| !p.style.wrap) {
            "none"
        } else {
            "square"
        },
    );
    if let Some(rotation) = shape.text_rotation {
        pr.set("rot", &rotation.to_string());
    }
    if shape.text_upright {
        pr.set("upright", "1");
    }
    if shape.text_direction_xml() != "horz" {
        pr.set("vert", shape.text_direction_xml());
    }
    if shape.text_font_scale.is_some() || shape.text_line_reduction.is_some() {
        let mut fit = Element::new("a:normAutofit");
        for (name, value) in [
            ("fontScale", shape.text_font_scale),
            ("lnSpcReduction", shape.text_line_reduction),
        ] {
            if let Some(value) = value {
                let value = (f64::from(value) * 100_000.).round() as u32;
                fit.set(name, &value.to_string());
            }
        }
        pr.push(fit);
    }
    body.push(pr);
    body.push(Element::new("a:lstStyle"));
    let empty = Paragraph {
        format: Default::default(),
        page_break_before: false,
        text: String::new(),
        style: Style::default(),
    };
    let paragraphs = if shape.text.is_empty() {
        std::slice::from_ref(&empty)
    } else {
        &shape.text
    };
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let mut p = Element::new("a:p");
        let mut properties = Element::new("a:pPr").with(
            "algn",
            match shape.paragraph_alignments.get(index) {
                Some(ParagraphAlignment::Center) => "ctr",
                Some(ParagraphAlignment::Right) => "r",
                Some(ParagraphAlignment::Justify) => "just",
                Some(ParagraphAlignment::Distributed) => "dist",
                Some(ParagraphAlignment::Left) => "l",
                None => match shape.alignment.as_str() {
                    "center" => "ctr",
                    "right" => "r",
                    _ => "l",
                },
            },
        );
        if let Some(enabled) = paragraph.format.kinsoku {
            properties.set("eaLnBrk", if enabled { "1" } else { "0" });
        }
        if paragraph.format.drawing_list_level != 0 {
            properties.set("lvl", &paragraph.format.drawing_list_level.to_string());
        }
        for (name, margin) in [
            ("marL", paragraph.format.indent.left),
            ("marR", paragraph.format.indent.right),
        ] {
            properties.set(
                name,
                &((f64::from(margin) * 12_700.).round() as u32).to_string(),
            );
        }
        if paragraph.format.indent.first_line != 0. {
            let indent = (f64::from(paragraph.format.indent.first_line) * 12_700.).round() as i32;
            properties.set("indent", &indent.to_string());
        }
        if let Some(interval) = paragraph.format.drawing_tab_interval {
            properties.set(
                "defTabSz",
                &((f64::from(interval) * 12_700.).round() as u32).to_string(),
            );
        }
        if let Some(line) = paragraph.format.line {
            let (unit, value) = match line {
                ParagraphLineSpacing::Multiple(ratio) => ("a:spcPct", ratio * 100_000.),
                ParagraphLineSpacing::Exact(points) | ParagraphLineSpacing::AtLeast(points) => {
                    ("a:spcPts", points * 100.)
                }
            };
            let mut spacing = Element::new("a:lnSpc");
            spacing.push(Element::new(unit).with("val", &(value.round() as u32).to_string()));
            properties.push(spacing);
        }
        for (name, value) in ["a:spcBef", "a:spcAft"]
            .into_iter()
            .zip(paragraph.format.drawing_spacing)
        {
            if let Some(value) = value {
                let (unit, value) = match value {
                    DrawingTextMeasure::Points(points) => ("a:spcPts", points * 100.),
                    DrawingTextMeasure::Ratio(ratio) => ("a:spcPct", ratio * 100_000.),
                };
                let mut spacing = Element::new(name);
                spacing.push(Element::new(unit).with("val", &(value.round() as u32).to_string()));
                properties.push(spacing);
            }
        }
        if let Some(bullet) = &paragraph.format.drawing_bullet {
            match bullet {
                DrawingBullet::None => properties.push(Element::new("a:buNone")),
                DrawingBullet::Image { xml, size, .. } => {
                    if let Some(size) = size {
                        properties.push(bullet_size_xml(*size));
                    }
                    properties.push(super::xml::parse(xml.as_bytes())?);
                }
                DrawingBullet::Marker {
                    text,
                    numbering,
                    font,
                    color,
                    size,
                } => {
                    if let Some([r, g, b]) = color {
                        let mut fill = Element::new("a:buClr");
                        fill.push(
                            Element::new("a:srgbClr")
                                .with("val", &format!("{r:02X}{g:02X}{b:02X}")),
                        );
                        properties.push(fill);
                    }
                    if let Some(size) = size {
                        properties.push(bullet_size_xml(*size));
                    }
                    if let Some(font) = font {
                        properties.push(Element::new("a:buFont").with("typeface", font));
                    }
                    if let Some(numbering) = numbering {
                        properties.push(numbering_xml(Element::new("a:buAutoNum"), numbering));
                    } else {
                        properties.push(Element::new("a:buChar").with("char", text));
                    }
                }
            }
        }
        if !paragraph.format.tabs.is_empty() {
            let mut tabs = Element::new("a:tabLst");
            for tab in &paragraph.format.tabs {
                let alignment = match tab.alignment {
                    TabAlignment::Start => "l",
                    TabAlignment::Center => "ctr",
                    TabAlignment::End => "r",
                    TabAlignment::Decimal => "dec",
                    TabAlignment::Bar => continue,
                };
                let position = (f64::from(tab.position) * 12_700.).round() as i32;
                tabs.push(
                    Element::new("a:tab")
                        .with("pos", &position.to_string())
                        .with("algn", alignment),
                );
            }
            properties.push(tabs);
        }
        p.push(properties);
        for (i, line) in paragraph.text.split('\n').enumerate() {
            if i > 0 {
                p.push(Element::new("a:br"));
            }
            let mut r = Element::new("a:r");
            let mut pr = Element::new("a:rPr")
                .with(
                    "sz",
                    &((paragraph.style.size * 100.).round() as u32).to_string(),
                )
                .with("b", if paragraph.style.bold { "1" } else { "0" })
                .with("i", if paragraph.style.italic { "1" } else { "0" })
                .with(
                    "strike",
                    if paragraph.style.strike {
                        "sngStrike"
                    } else {
                        "noStrike"
                    },
                )
                .with(
                    "u",
                    match paragraph.style.underline.as_str() {
                        "single" => "sng",
                        "double" => "dbl",
                        "words" => "words",
                        _ => "none",
                    },
                );
            pr.push(solid([
                paragraph.style.color[0],
                paragraph.style.color[1],
                paragraph.style.color[2],
                255,
            ]));
            pr.push(Element::new("a:latin").with("typeface", &paragraph.style.font));
            r.push(pr);
            r.push(Element::value("a:t", line).with("xml:space", "preserve"));
            p.push(r);
        }
        if let Some(runs) = shape.text_runs.get(index)
            && !runs.is_empty()
            && runs
                .iter()
                .flat_map(|run| run.text.chars())
                .eq(paragraph.text.chars())
            && !original.is_some_and(|before| {
                before.text_runs.get(index) == Some(runs)
                    && before
                        .text
                        .get(index)
                        .is_some_and(|old| old.style != paragraph.style)
            })
        {
            patch_shape_text_runs(&mut p, &[], runs);
        }
        body.push(p);
    }
    Ok(body)
}

pub(crate) fn initialize_drawing_text_runs(shape: &mut Shape) -> Result<()> {
    if shape.text.is_empty() || !shape.text_runs.is_empty() {
        return Ok(());
    }
    let body = text_xml(shape, None)?;
    let colors = BTreeMap::new();
    shape.paragraph_templates.clear();
    for (paragraph, source) in shape
        .text
        .iter()
        .zip(body.elements().filter(|e| e.local() == "p"))
    {
        shape.text_runs.push(read_shape_runs(
            source,
            None,
            &colors,
            paragraph.style.wrap,
            ShapeFontTheme {
                scheme: None,
                reference: None,
            },
        ));
        shape
            .paragraph_templates
            .push(String::from_utf8(source.bytes()).expect("XML serializer emits UTF-8"));
    }
    Ok(())
}
pub fn append(
    p: &Package,
    draw: &mut Element,
    relationships: &Element,
    drawing: &str,
    sheet: &Sheet,
) -> Result<BTreeMap<String, u32>> {
    let theme = p.get(&super::colors::theme_part(p)).ok();
    let resources = ShapeResources {
        theme: theme.as_ref(),
        group_fill: None,
        images: (drawing, relationships, p),
    };
    let colors = theme_colors(theme.as_ref());
    let mut order = BTreeMap::new();
    for shape in &sheet.shapes {
        if !shape.text_margins.iter().all(|v| v.is_finite() && *v >= 0.)
            || !shape
                .text
                .iter()
                .all(|p| p.style.size.is_finite() && (0.1..=1000.).contains(&p.style.size))
        {
            return Err("図形内の文字書式が不正です".into());
        }
        let bounds = shape.anchor.bounds(sheet).ok_or("図形の配置が不正です")?;
        crate::shapes::geometry(&shape.geometry)?;
        let existing = shape
            .source_id
            .as_ref()
            .and_then(|id| draw.elements_mut().find(|node| source_id(node) == Some(id)));
        if let Some(node) = existing {
            set_drawing_skip_print(node, shape.skip_print);
            let original = parse(node, &colors, resources, shape.z_order, sheet).ok();
            let sp_index = node
                .children
                .iter()
                .position(|n| matches!(n,Node::Element(e)if matches!(e.local(),"sp"|"cxnSp")))
                .unwrap();
            let Node::Element(sp) = &mut node.children[sp_index] else {
                unreachable!()
            };
            patch(sp, shape, original.as_ref(), theme.as_ref(), bounds)?;
            let size = [bounds[2], bounds[3]];
            let custom_extent_changed = shape
                .custom_source
                .as_ref()
                .is_some_and(|source| source.size != size)
                || matches!(&shape.text_rectangle, Some(ShapeTextRectangle::Guided(rect)) if rect.source_size != size);
            if custom_extent_changed || original.as_ref().is_none_or(|s| s.anchor != shape.anchor) {
                patch_transform(sp, bounds)?;
            }
            if read_anchor(node, sheet).as_ref() != Some(&shape.anchor) {
                replace_drawing_anchor_geometry(node, &shape.anchor);
            }
            order.insert(shape.source_id.clone().unwrap(), shape.z_order);
        } else {
            let mut ids = vec![];
            draw.all("cNvPr", &mut ids);
            let id = (1u32..)
                .find(|id| {
                    !ids.iter()
                        .any(|e| e.attr("id").and_then(|s| s.parse::<u32>().ok()) == Some(*id))
                })
                .unwrap()
                .to_string();
            let mut sp = Element::new("xdr:sp");
            let mut nv = Element::new("xdr:nvSpPr");
            nv.push(
                Element::new("xdr:cNvPr")
                    .with("id", &id)
                    .with("name", &shape.name),
            );
            nv.push(Element::new("xdr:cNvSpPr"));
            sp.push(nv);
            sp.push(Element::new("xdr:spPr"));
            patch(&mut sp, shape, None, None, bounds)?;
            patch_transform(&mut sp, bounds)?;
            let mut anchor = anchor_xml(&shape.anchor, sp);
            set_drawing_skip_print(&mut anchor, shape.skip_print);
            draw.push(anchor);
            order.insert(id, shape.z_order);
        }
    }
    Ok(order)
}
fn patch_transform(sp: &mut Element, bounds: [f32; 4]) -> Result<()> {
    let props = sp.child_mut("spPr").ok_or("図形の書式がありません")?;
    if props.child("xfrm").is_none() {
        props
            .children
            .insert(0, Node::Element(Element::new("a:xfrm")));
    }
    set_transform_bounds(props.child_mut("xfrm").unwrap(), bounds);
    Ok(())
}

pub(super) fn set_transform_bounds(transform: &mut Element, bounds: [f32; 4]) {
    for (name, keys, values) in [
        ("off", ["x", "y"], [bounds[0], bounds[1]]),
        ("ext", ["cx", "cy"], [bounds[2], bounds[3]]),
    ] {
        let namespace = transform.namespace_uri();
        if namespace
            .map_or_else(|| transform.child(name), |ns| transform.child_ns(name, ns))
            .is_none()
        {
            let element = Node::Element(transform.new_child(name));
            if name == "off" {
                transform.children.insert(0, element);
            } else {
                transform.children.push(element);
            }
        }
        let element = if transform.namespace_uri().is_some() {
            transform.child_in_vocabulary_mut(name)
        } else {
            transform.child_mut(name)
        }
        .unwrap();
        for (key, value) in keys.into_iter().zip(values) {
            element.set(key, &((value as f64 * 12700.).round() as i64).to_string());
        }
    }
}
pub(super) fn shadow_xml(shadow: &ShapeShadow) -> Result<Element> {
    let [x, y] = shadow.offset;
    let distance = x.hypot(y);
    let alignment = match shadow.alignment {
        [0., 0.] => "tl",
        [0.5, 0.] => "t",
        [1., 0.] => "tr",
        [0., 0.5] => "l",
        [0.5, 0.5] => "ctr",
        [1., 0.5] => "r",
        [0., 1.] => "bl",
        [0.5, 1.] => "b",
        [1., 1.] => "br",
        _ => return Err("図形の影の基準位置が不正です".into()),
    };
    if !(0. ..=1000.).contains(&distance)
        || !(0. ..=144.).contains(&shadow.blur)
        || !shadow
            .scale
            .iter()
            .chain(&shadow.skew)
            .all(|v| (-10. ..=10.).contains(v))
    {
        return Err("図形の影の寸法または傾斜が範囲外です".into());
    }
    let mut node = Element::new("a:outerShdw").with("algn", alignment).with(
        "rotWithShape",
        if shadow.rotate_with_shape { "1" } else { "0" },
    );
    for (name, value) in [
        ("dist", distance * 12_700.),
        ("dir", y.atan2(x).to_degrees().rem_euclid(360.) * 60_000.),
        ("blurRad", shadow.blur * 12_700.),
        ("sx", shadow.scale[0] * 100_000.),
        ("sy", shadow.scale[1] * 100_000.),
        ("kx", shadow.skew[0].atan().to_degrees() * 60_000.),
        ("ky", shadow.skew[1].atan().to_degrees() * 60_000.),
    ] {
        node.set(name, &(value.round() as i64).to_string());
    }
    node.children = solid(shadow.color).children;
    Ok(node)
}

fn inherited_effects(
    shape: &Element,
    props: &Element,
    theme: Option<&Element>,
    replaced: &[&str],
) -> Result<Option<Element>> {
    if props.child_ns("effectLst", DRAWING_NS).is_some() {
        return Ok(None);
    }
    let reference = shape
        .child("style")
        .and_then(|style| style.child_ns("effectRef", DRAWING_NS));
    let style = reference.and_then(|reference| theme_effect_style(reference, theme));
    if props.child_ns("effectDag", DRAWING_NS).is_some()
        || style.is_some_and(|style| style.child_ns("effectDag", DRAWING_NS).is_some())
    {
        return Err("他の効果を保持するため、この図形の効果の変更は保存できません".into());
    }
    let Some(mut effects) = style
        .and_then(|style| style.child_ns("effectLst", DRAWING_NS))
        .cloned()
    else {
        return Ok(None);
    };
    for name in replaced {
        effects.remove_ns(name, DRAWING_NS);
    }
    let color = reference.and_then(|reference| {
        reference.elements().find(|element| {
            element.namespace_uri() == Some(DRAWING_NS)
                && matches!(
                    element.local(),
                    "srgbClr" | "scrgbClr" | "hslClr" | "sysClr" | "schemeClr" | "prstClr"
                )
                && !(element.local() == "schemeClr" && element.attr("val") == Some("phClr"))
        })
    });
    substitute_effect_color(&mut effects, color)?;
    Ok(Some(effects))
}

fn substitute_effect_color(element: &mut Element, color: Option<&Element>) -> Result<()> {
    if element.namespace_uri() == Some(DRAWING_NS)
        && element.local() == "schemeClr"
        && element.attr("val") == Some("phClr")
    {
        let mut base = color
            .ok_or("テーマの効果色を解決できないため、効果を変更できません")?
            .clone();
        base.children.append(&mut element.children);
        *element = base;
    } else {
        for child in element.elements_mut() {
            substitute_effect_color(child, color)?;
        }
    }
    Ok(())
}

fn glow_xml(glow: &ShapeGlow) -> Result<Element> {
    if !(0. ..=144.).contains(&glow.radius) {
        return Err("図形の光彩の半径が範囲外です".into());
    }
    let mut node =
        Element::new("a:glow").with("rad", &((glow.radius * 12_700.).round() as i64).to_string());
    node.children = solid(glow.color).children;
    Ok(node)
}

pub(super) fn patch_effects(
    props: &mut Element,
    changes: Vec<(&str, Option<Element>)>,
    inherited: Option<Element>,
) {
    let replace = |effects: &mut Element| {
        for (name, node) in changes {
            effects.remove_ns(name, DRAWING_NS);
            if let Some(node) = node {
                let pos = effects.children.iter().position(|child| matches!(child,
                    Node::Element(e) if e.local() == "extLst"
                        || name != "softEdge" && matches!(e.local(), "prstShdw" | "reflection" | "softEdge")
                        || name == "glow" && matches!(e.local(), "innerShdw" | "outerShdw")
                )).unwrap_or(effects.children.len());
                effects
                    .children
                    .insert(pos, Node::Element(node.with("xmlns:a", DRAWING_NS)));
            }
        }
    };
    if let Some(effects) = props.child_ns_mut("effectLst", DRAWING_NS) {
        replace(effects);
        return;
    }
    let mut effects =
        inherited.unwrap_or_else(|| Element::new("a:effectLst").with("xmlns:a", DRAWING_NS));
    replace(&mut effects);
    let pos = props
        .children
        .iter()
        .position(|node| {
            matches!(node,
                Node::Element(e) if matches!(e.local(), "scene3d" | "sp3d" | "extLst")
            )
        })
        .unwrap_or(props.children.len());
    props.children.insert(pos, Node::Element(effects));
}

fn patch_fill(props: &mut Element, color: Option<[u8; 4]>) {
    let fill = color.map(solid).unwrap_or_else(|| Element::new("a:noFill"));
    patch_fill_element(props, fill.with("xmlns:a", DRAWING_NS));
}

fn patch_fill_element(props: &mut Element, fill: Element) {
    for name in [
        "solidFill",
        "noFill",
        "gradFill",
        "pattFill",
        "blipFill",
        "grpFill",
    ] {
        props.remove(name);
    }
    let index = props.children.iter().position(|node| {
        matches!(node, Node::Element(e) if !matches!(e.local(), "xfrm" | "prstGeom" | "custGeom"))
    }).unwrap_or(props.children.len());
    props.children.insert(index, Node::Element(fill));
}

fn group_shape_text_editable(shape: &Element) -> bool {
    if shape.local() != "sp" {
        return false;
    }
    let Some(body) = shape.child("txBody") else {
        return true;
    };
    let mut paragraphs = body.elements().filter(|e| e.local() == "p").peekable();
    paragraphs.peek().is_some() && paragraphs.all(group_text_paragraph_editable)
}

fn read_shape_runs(
    p: &Element,
    default: Option<&Element>,
    colors: &BTreeMap<String, [u8; 3]>,
    wrap: bool,
    theme: ShapeFontTheme<'_>,
) -> Vec<ShapeTextRun> {
    if !group_text_paragraph_editable(p) {
        return vec![];
    }
    p.elements()
        .filter_map(|part| {
            let text = match part.local() {
                "br" => "\n".to_string(),
                "r" | "fld" => {
                    let mut texts = vec![];
                    part.all("t", &mut texts);
                    texts.into_iter().map(Element::text).collect()
                }
                _ => return None,
            };
            let (style, east_asian) =
                shape_run_style(part.child("rPr"), default, colors, wrap, theme);
            let attribute = |name| {
                part.child("rPr")
                    .and_then(|props| props.attr(name))
                    .or_else(|| default.and_then(|props| props.attr(name)))
            };
            let metric = |name| {
                attribute(name)
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(0) as f32
            };
            Some(ShapeTextRun {
                text,
                style,
                spacing: metric("spc") / 100.,
                baseline_ratio: metric("baseline").clamp(-100_000., 100_000.) / 100_000.,
                double_strike: attribute("strike") == Some("dblStrike"),
                highlight: part
                    .child("rPr")
                    .into_iter()
                    .chain(default)
                    .find_map(|props| props.child("highlight"))
                    .and_then(|highlight| color(highlight, colors))
                    .filter(|color| color[3] != 0),
                underline_color: part
                    .child("rPr")
                    .into_iter()
                    .chain(default)
                    .find(|props| {
                        props.child("uFillTx").is_some() || props.child("uFill").is_some()
                    })
                    .and_then(|props| paint(props.child("uFill")?, colors))
                    .map(|[r, g, b, _]| [r, g, b]),
                east_asian,
                protected: part.local() != "r",
                break_xml: (part.local() == "br")
                    .then(|| String::from_utf8(part.bytes()).expect("XML serializer emits UTF-8")),
                source_xml: (part.local() != "br")
                    .then(|| String::from_utf8(part.bytes()).expect("XML serializer emits UTF-8")),
            })
        })
        .collect()
}

fn patch_shape_text_runs(
    paragraph: &mut Element,
    before: &[ShapeTextRun],
    after: &[ShapeTextRun],
) -> bool {
    let is_run = |node: &Element| matches!(node.local(), "r" | "fld" | "br");
    let mut source = paragraph
        .elements()
        .filter(|node| matches!(node.local(), "r" | "fld"));
    let mut old = before.iter().filter(|run| run.break_xml.is_none());
    let has_templates = after
        .iter()
        .all(|run| run.break_xml.is_some() || run.source_xml.is_some());
    let mut children = Vec::new();
    for new in after {
        if let Some(xml) = &new.break_xml {
            let line_break = if xml.is_empty() {
                let mut line_break = paragraph.new_child("br");
                if let Some(props) = new
                    .source_xml
                    .as_deref()
                    .and_then(|xml| super::xml::parse(xml.as_bytes()).ok())
                    .and_then(|source| source.child("rPr").cloned())
                {
                    line_break.push(props);
                }
                line_break
            } else {
                let Ok(line_break) = super::xml::parse(xml.as_bytes()) else {
                    return false;
                };
                line_break
            };
            children.push(Node::Element(line_break));
            continue;
        }
        let (mut node, changed) = if has_templates {
            let Ok(node) = super::xml::parse(new.source_xml.as_ref().unwrap().as_bytes()) else {
                return false;
            };
            let changed =
                !new.protected && node.child("t").is_some_and(|text| text.text() != new.text);
            (node, changed)
        } else {
            let (Some(old), Some(node)) = (old.next(), source.next()) else {
                return false;
            };
            if old.style != new.style || old.protected != new.protected {
                return false;
            }
            (node.clone(), old.text != new.text)
        };
        if changed {
            if new.protected || node.local() != "r" {
                return false;
            }
            let Some(text) = node.child_mut("t") else {
                return false;
            };
            text.children = vec![Node::Text(new.text.clone())];
            text.set("xml:space", "preserve");
        }
        children.push(Node::Element(node));
    }
    let remaining = source.count();
    if !has_templates && (remaining != 0 || old.next().is_some()) {
        return false;
    }
    let start = paragraph
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if is_run(e)))
        .or_else(|| {
            paragraph
                .children
                .iter()
                .position(|node| matches!(node, Node::Element(e) if e.local() == "endParaRPr"))
        })
        .unwrap_or(paragraph.children.len());
    paragraph
        .children
        .retain(|node| !matches!(node, Node::Element(e) if is_run(e)));
    paragraph.children.splice(start..start, children);
    true
}

fn group_text_paragraph_editable(p: &Element) -> bool {
    p.elements()
        .filter(|e| !matches!(e.local(), "pPr" | "endParaRPr"))
        .all(|run| {
            if matches!(run.local(), "br" | "fld") {
                return true;
            }
            if run.local() != "r" {
                return false;
            }
            let mut texts = run.elements().filter(|e| e.local() == "t");
            texts.next().is_some_and(|t| t.elements().next().is_none()) && texts.next().is_none()
        })
}

pub(super) fn patch_group_text(group: &mut Element, edits: &GroupShapeTextEdits) -> Result<()> {
    fn apply(group: &mut Element, edits: &mut GroupShapeTextEdits) -> Result<()> {
        for shape in group.elements_mut() {
            if shape.local() == "grpSp" {
                apply(shape, edits)?;
                continue;
            }
            if shape.local() != "sp" {
                continue;
            }
            let text = shape
                .child("nvSpPr")
                .and_then(|props| props.child("cNvPr"))
                .and_then(|props| props.attr("id"))
                .and_then(|id| edits.remove(id));
            let Some(text) = text else { continue };
            if !group_shape_text_editable(shape) {
                return Err("図形の文字書式を保持できません".into());
            }
            if shape.child("txBody").is_none() {
                let mut body = shape.new_child("txBody");
                let mut props = Element::new("a:bodyPr").with("xmlns:a", DRAWING_NS);
                props.set("wrap", "square");
                body.push(props);
                body.push(Element::new("a:p").with("xmlns:a", DRAWING_NS));
                let index = shape
                    .children
                    .iter()
                    .position(|node| matches!(node, Node::Element(e) if e.local() == "extLst"))
                    .unwrap_or(shape.children.len());
                shape.children.insert(index, Node::Element(body));
            }
            let body = shape.child_mut("txBody").unwrap();
            for (index, runs) in text.into_runs() {
                let p = body
                    .elements_mut()
                    .filter(|e| e.local() == "p")
                    .nth(index)
                    .ok_or("編集する段落が見つかりません")?;
                if p.child("r").is_none() {
                    if p.child("fld").is_some() || p.child("br").is_some() {
                        return Err("フィールドや改行は直接編集できません".into());
                    }
                    let mut run = p.new_child("r");
                    if p.child("pPr")
                        .and_then(|props| props.child("defRPr"))
                        .is_none()
                        && let Some(mut props) = p.child("endParaRPr").cloned()
                    {
                        props.name = run.new_child("rPr").name;
                        run.push(props);
                    }
                    run.push(run.new_child("t"));
                    let index = p
                        .children
                        .iter()
                        .position(
                            |node| matches!(node, Node::Element(e) if e.local() == "endParaRPr"),
                        )
                        .unwrap_or(p.children.len());
                    p.children.insert(index, Node::Element(run));
                }
                for (run, text) in runs {
                    let node = p
                        .elements_mut()
                        .filter(|e| e.local() == "r")
                        .nth(run)
                        .and_then(|r| r.child_mut("t"))
                        .ok_or("編集する文字列が見つかりません")?;
                    node.children = vec![Node::Text(text)];
                    node.set("xml:space", "preserve");
                }
            }
        }
        Ok(())
    }
    let mut remaining = edits.clone();
    apply(group, &mut remaining)?;
    if !remaining.is_empty() {
        return Err("文字の編集先の図形がありません".into());
    }
    Ok(())
}

pub(super) fn patch_group_text_run_styles(
    group: &mut Element,
    edits: &GroupTextRunStyleEdits,
) -> Result<()> {
    fn apply(group: &mut Element, edits: &mut GroupTextRunStyleEdits) -> Result<()> {
        for shape in group.elements_mut() {
            if shape.local() == "grpSp" {
                apply(shape, edits)?;
                continue;
            }
            if shape.local() != "sp" {
                continue;
            }
            let paragraphs = shape
                .child("nvSpPr")
                .and_then(|props| props.child("cNvPr"))
                .and_then(|props| props.attr("id"))
                .and_then(|id| edits.remove(id));
            let Some(paragraphs) = paragraphs else {
                continue;
            };
            let body = shape
                .child_mut("txBody")
                .ok_or("図形のテキストがありません")?;
            for (index, runs) in paragraphs {
                let p = body
                    .elements_mut()
                    .filter(|e| e.local() == "p")
                    .nth(index)
                    .ok_or("書式を変更する段落がありません")?;
                let defaults = p
                    .child("pPr")
                    .and_then(|props| props.child("defRPr"))
                    .or_else(|| p.child("endParaRPr"))
                    .cloned();
                for (index, edit) in runs {
                    let run = p
                        .elements_mut()
                        .filter(|e| e.local() == "r")
                        .nth(index)
                        .ok_or("書式を変更する文字列がありません")?;
                    if run.child("rPr").is_none() {
                        let mut props = defaults.clone().unwrap_or_else(|| run.new_child("rPr"));
                        props.name = run.new_child("rPr").name;
                        run.children.insert(0, Node::Element(props));
                    }
                    let props = run.child_mut("rPr").unwrap();
                    apply_drawing_run_style(props, &edit);
                }
            }
        }
        Ok(())
    }
    let mut remaining = edits.clone();
    apply(group, &mut remaining)?;
    if !remaining.is_empty() {
        return Err("文字書式を変更する図形がありません".into());
    }
    Ok(())
}

pub(crate) fn edit_drawing_run_template(
    template: &str,
    edit: &GroupTextRunStyle,
) -> Result<String> {
    let mut run = super::xml::parse(template.as_bytes())?;
    if run.child("rPr").is_none() {
        run.children.insert(0, Node::Element(run.new_child("rPr")));
    }
    apply_drawing_run_style(run.child_mut("rPr").unwrap(), edit);
    Ok(String::from_utf8(run.bytes()).expect("XML serializer emits UTF-8"))
}

pub(crate) fn drawing_run_template_from_boundary(source: &ShapeTextRun) -> Result<String> {
    let template = source
        .break_xml
        .as_deref()
        .filter(|xml| !xml.is_empty())
        .or(source.source_xml.as_deref())
        .ok_or("図形内の書式を読み取れません")?;
    let source = super::xml::parse(template.as_bytes())?;
    let mut run = source.new_child("r");
    run.attrs.extend(
        source
            .attrs
            .iter()
            .filter(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"))
            .cloned(),
    );
    if let Some(props) = source.child("rPr") {
        let mut props = props.clone();
        props.remove("hlinkClick");
        props.remove("hlinkMouseOver");
        run.push(props);
    }
    run.push(run.new_child("t"));
    Ok(String::from_utf8(run.bytes()).expect("XML serializer emits UTF-8"))
}

fn apply_drawing_run_style(props: &mut Element, edit: &GroupTextRunStyle) {
    if let Some(bold) = edit.bold {
        props.set("b", if bold { "1" } else { "0" });
    }
    if let Some(italic) = edit.italic {
        props.set("i", if italic { "1" } else { "0" });
    }
    if let Some(size) = edit.size {
        props.set("sz", &size.to_string());
    }
    if let Some(spacing) = edit.spacing {
        props.set("spc", &spacing.to_string());
    }
    if let Some(baseline) = edit.baseline {
        props.set("baseline", &baseline.to_string());
    }
    if let Some(color) = edit.highlight {
        props.remove("highlight");
        let mut highlight = Element::new("a:highlight").with("xmlns:a", DRAWING_NS);
        highlight.children = solid(color).children;
        let index = props
            .children
            .iter()
            .position(|node| {
                matches!(node,
                    Node::Element(element) if matches!(element.local(),
                        "uLnTx" | "uLn" | "uFillTx" | "uFill" | "latin" | "ea" | "cs"
                        | "sym" | "hlinkClick" | "hlinkMouseOver" | "rtl" | "extLst")
                )
            })
            .unwrap_or(props.children.len());
        props.children.insert(index, Node::Element(highlight));
    }
    if let Some(underline) = edit.underline_style() {
        props.set(
            "u",
            match underline {
                "single" => "sng",
                "double" => "dbl",
                "words" => "words",
                _ => "none",
            },
        );
    }
    if let Some(color) = edit.underline_color {
        props.remove("uFill");
        props.remove("uFillTx");
        let node = match color {
            GroupUnderlineColor::Text => Element::new("a:uFillTx"),
            GroupUnderlineColor::Color([r, g, b]) => {
                let mut fill = Element::new("a:uFill");
                fill.push(solid([r, g, b, 255]));
                fill
            }
        }
        .with("xmlns:a", DRAWING_NS);
        let index = props.children.iter().position(|node| matches!(node,
            Node::Element(element) if matches!(element.local(),
                "latin" | "ea" | "cs" | "sym" | "hlinkClick" | "hlinkMouseOver" | "rtl" | "extLst")
        )).unwrap_or(props.children.len());
        props.children.insert(index, Node::Element(node));
    }
    if let Some(strike) = edit.strike {
        props.set("strike", if strike { "sngStrike" } else { "noStrike" });
    }
    if let Some(color) = edit.color {
        for name in [
            "solidFill",
            "noFill",
            "gradFill",
            "pattFill",
            "blipFill",
            "grpFill",
        ] {
            props.remove(name);
        }
        let index = props
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(e) if e.local() != "ln"))
            .unwrap_or(props.children.len());
        let mut fill = solid([color[0], color[1], color[2], 255]);
        fill.set("xmlns:a", DRAWING_NS);
        props.children.insert(index, Node::Element(fill));
    }
    if let Some(font) = &edit.font {
        for (position, name) in ["latin", "ea", "cs"].into_iter().enumerate() {
            if let Some(node) = props.child_mut(name) {
                node.set("typeface", font);
            } else {
                let following = &[
                    "latin",
                    "ea",
                    "cs",
                    "sym",
                    "hlinkClick",
                    "hlinkMouseOver",
                    "rtl",
                    "extLst",
                ][position + 1..];
                let index = props
                    .children
                    .iter()
                    .position(
                        |node| matches!(node, Node::Element(e) if following.contains(&e.local())),
                    )
                    .unwrap_or(props.children.len());
                let node = Element::new(&format!("a:{name}"))
                    .with("xmlns:a", DRAWING_NS)
                    .with("typeface", font);
                props.children.insert(index, Node::Element(node));
            }
        }
    }
}

fn drawing_paragraph_child_rank(name: &str) -> u8 {
    match name {
        "lnSpc" => 0,
        "spcBef" => 1,
        "spcAft" => 2,
        "buClr" | "buClrTx" => 3,
        "buSzPct" | "buSzPts" | "buSzTx" => 4,
        "buFont" | "buFontTx" => 5,
        "buNone" | "buChar" | "buAutoNum" | "buBlip" => 6,
        "tabLst" => 7,
        _ => 8,
    }
}

fn drawing_tabs_xml(props: &Element, tabs: &[TabStop]) -> Element {
    let mut list = props.new_child("tabLst");
    for tab in tabs {
        let alignment = match tab.alignment {
            TabAlignment::Start => "l",
            TabAlignment::Center => "ctr",
            TabAlignment::End => "r",
            TabAlignment::Decimal => "dec",
            TabAlignment::Bar => continue,
        };
        let position = (f64::from(tab.position) * 12_700.).round() as i32;
        list.push(
            list.new_child("tab")
                .with("pos", &position.to_string())
                .with("algn", alignment),
        );
    }
    list
}

fn set_drawing_tabs(props: &mut Element, tabs: &[TabStop]) {
    let list = drawing_tabs_xml(props, tabs);
    if let Some(previous) = props.child_mut("tabLst") {
        *previous = list;
    } else {
        let position = props.children.iter().position(|node| matches!(
            node, Node::Element(element) if drawing_paragraph_child_rank(element.local()) > 7
        )).unwrap_or(props.children.len());
        props.children.insert(position, Node::Element(list));
    }
}

pub(super) fn patch_group_text_alignment(
    group: &mut Element,
    edits: &GroupTextAlignmentEdits,
) -> Result<()> {
    fn set_spacing(props: &mut Element, name: &str, unit: &str, value: f32) {
        let mut spacing = props.new_child(name);
        spacing.push(
            spacing
                .new_child(unit)
                .with("val", &(value.round() as u32).to_string()),
        );
        if let Some(old) = props.child_mut(name) {
            *old = spacing;
        } else {
            let preceding = match name {
                "spcAft" => &["lnSpc", "spcBef"][..],
                "spcBef" => &["lnSpc"][..],
                _ => &[],
            };
            let position = props
                .children
                .iter()
                .position(|node| {
                    matches!(
                        node, Node::Element(element) if !preceding.contains(&element.local())
                    )
                })
                .unwrap_or(props.children.len());
            props.children.insert(position, Node::Element(spacing));
        }
    }
    fn apply(group: &mut Element, edits: &mut GroupTextAlignmentEdits) -> Result<()> {
        for shape in group.elements_mut() {
            if shape.local() == "grpSp" {
                apply(shape, edits)?;
            } else if shape.local() == "sp" {
                let edit = shape
                    .child("nvSpPr")
                    .and_then(|props| props.child("cNvPr"))
                    .and_then(|props| props.attr("id"))
                    .and_then(|id| edits.remove(id));
                let Some(edit) = edit else { continue };
                let body = shape
                    .child_mut("txBody")
                    .ok_or("図形のテキストがありません")?;
                if edit.vertical.is_some()
                    || edit.wrap.is_some()
                    || edit.rotation.is_some()
                    || edit.upright.is_some()
                    || edit.direction.is_some()
                    || edit.autofit.is_some()
                    || edit.margins.iter().any(Option::is_some)
                {
                    if body.child("bodyPr").is_none() {
                        let props = Element::new("a:bodyPr").with("xmlns:a", DRAWING_NS);
                        body.children.insert(0, Node::Element(props));
                    }
                    let props = body.child_mut("bodyPr").unwrap();
                    if let Some(scale) = edit.autofit {
                        if scale != 0
                            && let Some(existing) = props.child_mut("normAutofit")
                        {
                            existing.set("fontScale", &scale.to_string());
                        } else {
                            for name in ["noAutofit", "normAutofit", "spAutoFit"] {
                                props.remove(name);
                            }
                            let fit = if scale == 0 {
                                props.new_child("noAutofit")
                            } else {
                                props
                                    .new_child("normAutofit")
                                    .with("fontScale", &scale.to_string())
                            };
                            let position = props.children.iter().position(|node| matches!(
                                node, Node::Element(element)
                                    if matches!(element.local(), "scene3d" | "sp3d" | "flatTx" | "extLst")
                            )).unwrap_or(props.children.len());
                            props.children.insert(position, Node::Element(fit));
                        }
                    }
                    if let Some(direction) = edit.direction {
                        props.set("vert", &direction);
                    }
                    if let Some(rotation) = edit.rotation {
                        if rotation == 0 {
                            props.remove_attribute("rot");
                        } else {
                            props.set("rot", &rotation.to_string());
                        }
                    }
                    if let Some(upright) = edit.upright {
                        if upright {
                            props.set("upright", "1");
                        } else {
                            props.remove_attribute("upright");
                        }
                    }
                    if let Some(vertical) = edit.vertical {
                        props.set(
                            "anchor",
                            match vertical.as_str() {
                                "center" => "ctr",
                                "bottom" => "b",
                                _ => "t",
                            },
                        );
                    }
                    if let Some(wrap) = edit.wrap {
                        props.set("wrap", if wrap { "square" } else { "none" });
                    }
                    for (key, margin) in ["lIns", "tIns", "rIns", "bIns"]
                        .into_iter()
                        .zip(edit.margins)
                    {
                        if let Some(margin) = margin {
                            props.set(key, &margin.to_string());
                        }
                    }
                }
                for (index, alignment) in edit.paragraphs {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("配置を変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    p.child_mut("pPr").unwrap().set(
                        "algn",
                        match alignment {
                            ParagraphAlignment::Left => "l",
                            ParagraphAlignment::Center => "ctr",
                            ParagraphAlignment::Right => "r",
                            ParagraphAlignment::Justify => "just",
                            ParagraphAlignment::Distributed => "dist",
                        },
                    );
                }
                for (index, enabled) in edit.kinsoku {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("禁則を変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    p.child_mut("pPr")
                        .unwrap()
                        .set("eaLnBrk", if enabled { "1" } else { "0" });
                }
                for (index, spacing) in edit.line_spacing {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("行間を変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    let props = p.child_mut("pPr").unwrap();
                    let (unit, value) = match spacing {
                        ParagraphLineSpacing::Multiple(ratio) => ("spcPct", ratio * 100_000.),
                        ParagraphLineSpacing::Exact(points)
                        | ParagraphLineSpacing::AtLeast(points) => ("spcPts", points * 100.),
                    };
                    set_spacing(props, "lnSpc", unit, value);
                }
                for (index, spacing) in edit.paragraph_spacing {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("前後の間隔を変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    let props = p.child_mut("pPr").unwrap();
                    for (name, measure) in ["spcBef", "spcAft"].into_iter().zip(spacing) {
                        if let Some(measure) = measure {
                            let (unit, value) = match measure {
                                DrawingTextMeasure::Points(points) => ("spcPts", points * 100.),
                                DrawingTextMeasure::Ratio(ratio) => ("spcPct", ratio * 100_000.),
                            };
                            set_spacing(props, name, unit, value);
                        }
                    }
                }
                for (index, indents) in edit.indents {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("インデントを変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    let props = p.child_mut("pPr").unwrap();
                    for (name, value) in ["marL", "marR", "indent"].into_iter().zip(indents) {
                        if let Some(value) = value {
                            props.set(name, &value.to_string());
                        }
                    }
                }
                for (index, level) in edit.list_levels {
                    let p = body
                        .elements_mut()
                        .filter(|element| element.local() == "p")
                        .nth(index)
                        .ok_or("図形内の段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    p.child_mut("pPr").unwrap().set("lvl", &level.to_string());
                }
                for (index, size) in edit.picture_bullet_sizes {
                    let paragraph = body
                        .elements_mut()
                        .filter(|element| element.local() == "p")
                        .nth(index)
                        .ok_or("図形内の段落がありません")?;
                    if paragraph.child("pPr").is_none() {
                        paragraph
                            .children
                            .insert(0, Node::Element(paragraph.new_child("pPr")));
                    }
                    set_picture_bullet_size(paragraph.child_mut("pPr").unwrap(), size);
                }
                for (index, bullet) in edit.bullets {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("箇条書きを変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    let props = p.child_mut("pPr").unwrap();
                    let node = match bullet {
                        DrawingBullet::None => props.new_child("buNone"),
                        DrawingBullet::Marker {
                            numbering: Some(numbering),
                            ..
                        } => numbering_xml(props.new_child("buAutoNum"), &numbering),
                        DrawingBullet::Marker { text, .. } => {
                            props.new_child("buChar").with("char", &text)
                        }
                        DrawingBullet::Image { .. } => {
                            return Err("画像の箇条書きは設定できません".into());
                        }
                    };
                    for name in ["buNone", "buChar", "buAutoNum", "buBlip"] {
                        props.remove(name);
                    }
                    let position = props.children.iter().position(|node| matches!(
                        node, Node::Element(element) if matches!(element.local(), "tabLst" | "defRPr" | "extLst")
                    )).unwrap_or(props.children.len());
                    props.children.insert(position, Node::Element(node));
                }
                for (index, tabs) in edit.tabs {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("タブ位置を変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    set_drawing_tabs(p.child_mut("pPr").unwrap(), &tabs);
                }
                for (index, interval) in edit.tab_intervals {
                    let p = body
                        .elements_mut()
                        .filter(|e| e.local() == "p")
                        .nth(index)
                        .ok_or("既定タブ間隔を変更する段落がありません")?;
                    if p.child("pPr").is_none() {
                        p.children.insert(0, Node::Element(p.new_child("pPr")));
                    }
                    p.child_mut("pPr")
                        .unwrap()
                        .set("defTabSz", &interval.to_string());
                }
            }
        }
        Ok(())
    }
    let mut remaining = edits.clone();
    apply(group, &mut remaining)?;
    if !remaining.is_empty() {
        return Err("配置を変更する図形がありません".into());
    }
    Ok(())
}

pub(super) fn patch_group_paint(
    group: &mut Element,
    fills: Option<&GroupFillEdits>,
    lines: Option<&GroupLineColorEdits>,
    widths: Option<&GroupLineWidthEdits>,
    dashes: Option<&GroupLineDashEdits>,
    ends: Option<&GroupLineEndEdits>,
    styles: Option<&GroupStrokeStyleEdits>,
) -> Result<()> {
    fn apply(
        group: &mut Element,
        fills: &mut GroupFillEdits,
        lines: &mut GroupLineColorEdits,
        widths: &mut GroupLineWidthEdits,
        dashes: &mut GroupLineDashEdits,
        ends: &mut GroupLineEndEdits,
        styles: &mut GroupStrokeStyleEdits,
    ) -> Result<()> {
        for child in group.elements_mut() {
            match child.local() {
                "grpSp" => apply(child, fills, lines, widths, dashes, ends, styles)?,
                "sp" | "cxnSp" => {
                    let Some(id) = child
                        .child("nvSpPr")
                        .or_else(|| child.child("nvCxnSpPr"))
                        .and_then(|props| props.child("cNvPr"))
                        .and_then(|props| props.attr("id"))
                    else {
                        continue;
                    };
                    let (fill, line, width, dash, end, style) = (
                        fills.remove(id),
                        lines.remove(id),
                        widths.remove(id),
                        dashes.remove(id),
                        ends.remove(id),
                        styles.remove(id),
                    );
                    if fill.is_none()
                        && line.is_none()
                        && width.is_none()
                        && dash.is_none()
                        && end.is_none()
                        && style.is_none()
                    {
                        continue;
                    }
                    let props = child.child_mut("spPr").ok_or("図形の書式がありません")?;
                    if let Some(fill) = fill {
                        patch_fill(props, fill);
                    }
                    if line.is_some()
                        || width.is_some()
                        || dash.is_some()
                        || end.is_some()
                        || style.is_some()
                    {
                        if props.child_ns("ln", DRAWING_NS).is_none() {
                            let prefix = props.ensure_namespace("a", DRAWING_NS);
                            let ln = Element::new(&format!("{prefix}:ln"));
                            let index = props.children.iter().position(|node| {
                                matches!(node, Node::Element(e) if matches!(e.local(), "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"))
                            }).unwrap_or(props.children.len());
                            props.children.insert(index, Node::Element(ln));
                        }
                        let ln = props.child_mut("ln").ok_or("図形の線書式がありません")?;
                        if let Some(width) = width {
                            ln.set("w", &width.to_string());
                        }
                        if let Some(dash) = dash {
                            ln.remove("prstDash");
                            ln.remove("custDash");
                            let mut node = match dash {
                                GroupLineDash::Preset(preset) => {
                                    Element::new("a:prstDash").with("val", &preset)
                                }
                                GroupLineDash::Custom(pairs) => {
                                    let mut node = Element::new("a:custDash");
                                    for [dash, gap] in pairs {
                                        node.push(
                                            Element::new("a:ds")
                                                .with("d", &dash.to_string())
                                                .with("sp", &gap.to_string()),
                                        );
                                    }
                                    node
                                }
                            };
                            node.set("xmlns:a", DRAWING_NS);
                            let index = ln.children.iter().position(|child| {
                                matches!(child, Node::Element(e) if matches!(e.local(), "round" | "bevel" | "miter" | "headEnd" | "tailEnd" | "extLst"))
                            }).unwrap_or(ln.children.len());
                            ln.children.insert(index, Node::Element(node));
                        }
                        if let Some(style) = style {
                            write_stroke_style_xml(ln, style, None, true);
                        }
                        if let Some(ends) = end {
                            for (name, edit) in ["headEnd", "tailEnd"].into_iter().zip(ends) {
                                match edit {
                                    GroupLineEnd::Keep => {}
                                    edit => {
                                        if ln.child(name).is_none() {
                                            let index = ln.children.iter().position(|node| {
                                                matches!(node, Node::Element(e) if e.local() == "extLst"
                                                    || (name == "headEnd" && e.local() == "tailEnd"))
                                            }).unwrap_or(ln.children.len());
                                            let marker = Element::new(&format!("a:{name}"))
                                                .with("xmlns:a", DRAWING_NS);
                                            ln.children.insert(index, Node::Element(marker));
                                        }
                                        let marker = ln.child_mut(name).unwrap();
                                        if let GroupLineEnd::Set(end) = edit {
                                            marker.set("type", &end.kind);
                                            marker.set("w", &end.width);
                                            marker.set("len", &end.length);
                                        } else {
                                            marker.set("type", "none");
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(color) = line {
                            for key in ["solidFill", "noFill", "gradFill", "pattFill"] {
                                ln.remove(key);
                            }
                            let mut fill =
                                color.map(solid).unwrap_or_else(|| Element::new("a:noFill"));
                            fill.set("xmlns:a", DRAWING_NS);
                            ln.children.insert(0, Node::Element(fill));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    let (mut fills, mut lines, mut widths, mut dashes, mut ends, mut styles) = (
        fills.cloned().unwrap_or_default(),
        lines.cloned().unwrap_or_default(),
        widths.cloned().unwrap_or_default(),
        dashes.cloned().unwrap_or_default(),
        ends.cloned().unwrap_or_default(),
        styles.cloned().unwrap_or_default(),
    );
    apply(
        group,
        &mut fills,
        &mut lines,
        &mut widths,
        &mut dashes,
        &mut ends,
        &mut styles,
    )?;
    if !fills.is_empty()
        || !lines.is_empty()
        || !widths.is_empty()
        || !dashes.is_empty()
        || !ends.is_empty()
        || !styles.is_empty()
    {
        return Err("グループ内の元の図形がありません".into());
    }
    Ok(())
}

fn patch(
    sp: &mut Element,
    shape: &Shape,
    original: Option<&Shape>,
    theme: Option<&Element>,
    [_, _, width, height]: [f32; 4],
) -> Result<()> {
    let id_name = if sp.local() == "cxnSp" {
        "nvCxnSpPr"
    } else {
        "nvSpPr"
    };
    if let Some(props) = sp.child_mut(id_name).and_then(|e| e.child_mut("cNvPr")) {
        props.set("name", &shape.name);
    }
    if !shape.rotation.is_finite() {
        return Err("図形の回転角度が不正です".into());
    }
    if original.is_none_or(|s| {
        s.rotation != shape.rotation
            || s.flip_horizontal != shape.flip_horizontal
            || s.flip_vertical != shape.flip_vertical
    }) {
        let props = sp.child_mut("spPr").ok_or("図形の書式がありません")?;
        if props.child("xfrm").is_none() {
            props
                .children
                .insert(0, Node::Element(Element::new("a:xfrm")));
        }
        let transform = props.child_mut("xfrm").unwrap();
        if original.is_none_or(|old| old.rotation != shape.rotation) {
            transform.set(
                "rot",
                &super::pictures::drawing_rotation_units(shape.rotation).to_string(),
            );
        }
        for (attribute, enabled) in [
            ("flipH", shape.flip_horizontal),
            ("flipV", shape.flip_vertical),
        ] {
            if super::pictures::picture_flip(Some(transform), attribute) != enabled {
                transform.set(attribute, if enabled { "1" } else { "0" });
            }
        }
    }
    let mut changes = Vec::new();
    if original.and_then(|old| old.glow.as_ref()) != shape.glow.as_ref() {
        changes.push(("glow", shape.glow.as_ref().map(glow_xml).transpose()?));
    }
    if original.and_then(|old| old.shadow.as_ref()) != shape.shadow.as_ref() {
        changes.push((
            "outerShdw",
            shape.shadow.as_ref().map(shadow_xml).transpose()?,
        ));
    }
    if original.map_or(0., |old| old.soft_edge) != shape.soft_edge {
        let radius = shape.soft_edge;
        if !(0. ..=144.).contains(&radius) {
            return Err("図形の輪郭ぼかしの半径が範囲外です".into());
        }
        changes.push((
            "softEdge",
            (radius > 0.).then(|| {
                Element::new("a:softEdge")
                    .with("rad", &((radius * 12_700.).round() as i64).to_string())
            }),
        ));
    }
    let inherited = if changes.is_empty() {
        None
    } else {
        let props = sp.child("spPr").ok_or("図形の書式がありません")?;
        let replaced = changes.iter().map(|(name, _)| *name).collect::<Vec<_>>();
        inherited_effects(sp, props, theme, &replaced)?
    };
    let props = sp.child_mut("spPr").ok_or("図形の書式がありません")?;
    if original.is_none_or(|s| match (&s.custom_source, &shape.custom_source) {
        (Some(before), Some(after)) => before.xml != after.xml,
        _ => s.geometry != shape.geometry,
    }) {
        props.remove("prstGeom");
        props.remove("custGeom");
        let pos = props
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e)if !matches!(e.local(),"xfrm")))
            .unwrap_or(props.children.len());
        let mut geometry = geometry_xml(&shape.geometry);
        if let Some(source) = &shape.custom_source {
            geometry = super::xml::parse(source.xml.as_bytes())?;
        } else if let Some(ShapeTextRectangle::Guided(definition)) = &shape.text_rectangle
            && geometry.local() == "custGeom"
        {
            let rect = geometry.child_mut("rect").unwrap();
            for (name, edge) in ["l", "t", "r", "b"].into_iter().zip(&definition.edges) {
                rect.set(name, edge);
            }
            for (list, guides) in ["avLst", "gdLst"].into_iter().zip(&definition.guides) {
                let target = geometry.child_mut(list).unwrap();
                for (name, formula) in guides {
                    target.push(
                        Element::new("a:gd")
                            .with("name", name)
                            .with("fmla", formula),
                    );
                }
            }
        } else if let (Some(rect), Some(edges)) = (
            geometry.child_mut("rect"),
            shape.text_rectangle_at(width, height),
        ) {
            for ((name, edge), extent) in ["l", "t", "r", "b"]
                .into_iter()
                .zip(edges)
                .zip([width, height, width, height])
            {
                let emu = (f64::from(edge) * f64::from(extent) * 12_700.).round() as i64;
                rect.set(name, &emu.to_string());
            }
        }
        props.children.insert(pos, Node::Element(geometry));
    }
    if shape.picture_fill.is_none()
        && original.is_none_or(|s| {
            s.fill != shape.fill
                || s.gradient_fill != shape.gradient_fill
                || s.picture_fill.is_some()
        })
    {
        if let Some(gradient) = &shape.gradient_fill {
            patch_fill_element(props, gradient.to_shape_xml().with("xmlns:a", DRAWING_NS));
        } else {
            patch_fill(props, shape.fill);
        }
    }
    if original.is_none_or(|s| s.stroke != shape.stroke || s.line_ends != shape.line_ends) {
        let mut ln = props
            .child("ln")
            .cloned()
            .unwrap_or_else(|| Element::new("a:ln").with("xmlns:a", DRAWING_NS));
        props.remove("ln");
        let original_stroke = original.and_then(|shape| shape.stroke.as_ref());
        if shape.stroke.as_ref().map(|stroke| stroke.color)
            != original_stroke.map(|stroke| stroke.color)
            || original.is_none()
        {
            for key in ["solidFill", "noFill", "gradFill", "pattFill"] {
                ln.remove(key);
            }
            if let Some(stroke) = &shape.stroke {
                ln.children.insert(
                    0,
                    Node::Element(solid(stroke.color).with("xmlns:a", DRAWING_NS)),
                );
            }
        }
        if let Some(stroke) = &shape.stroke {
            if !stroke.width.is_finite() || !(0.0..=1000.).contains(&stroke.width) {
                return Err("図形の線幅が不正です".into());
            }
            let width_emu = (stroke.width * 12_700.).round() as u32;
            if stroke.dash.len() % 2 != 0
                || !stroke.dash.iter().all(|v| v.is_finite() && *v > 0.)
                || (!stroke.dash.is_empty() && width_emu == 0)
            {
                return Err("図形の破線書式が不正です".into());
            }
            if original_stroke.is_none_or(|old| old.width != stroke.width) {
                ln.set("w", &width_emu.to_string());
            }
            let same_dash = original_stroke.is_some_and(|old| {
                if old.width == stroke.width {
                    return old.dash == stroke.dash;
                }
                old.dash.len() == stroke.dash.len()
                    && old.dash.iter().zip(&stroke.dash).all(|(&before, &after)| {
                        let scaled = before / old.width * stroke.width;
                        (scaled - after).abs() <= after * f32::EPSILON * 4.
                    })
            });
            if !same_dash {
                ln.remove("prstDash");
                ln.remove("custDash");
                let dash = if stroke.dash.is_empty() {
                    Element::new("a:prstDash").with("val", "solid")
                } else {
                    let mut dash = Element::new("a:custDash");
                    let units = |length: f32| -> Result<String> {
                        let ratio =
                            (f64::from(length) / f64::from(stroke.width) * 100_000.).round();
                        if !(1. ..=f64::from(i32::MAX)).contains(&ratio) {
                            return Err("図形の破線間隔が XLSX の保存範囲外です".into());
                        }
                        Ok((ratio as i32).to_string())
                    };
                    for pair in stroke.dash.chunks_exact(2) {
                        dash.push(
                            Element::new("a:ds")
                                .with("d", &units(pair[0])?)
                                .with("sp", &units(pair[1])?),
                        );
                    }
                    dash
                };
                let index = ln
                    .children
                    .iter()
                    .position(|node| {
                        matches!(node, Node::Element(e) if matches!(
                            e.local(), "round" | "bevel" | "miter" | "headEnd" | "tailEnd" | "extLst"
                        ))
                    })
                    .unwrap_or(ln.children.len());
                ln.children
                    .insert(index, Node::Element(dash.with("xmlns:a", DRAWING_NS)));
            }
            if original_stroke.is_none_or(|original| original.style != stroke.style) {
                if stroke.style.miter_limit.is_some_and(|limit| {
                    !limit.is_finite() || !(1. ..=i32::MAX as f32 / 100_000.).contains(&limit)
                }) {
                    return Err("図形のマイター制限が不正です".into());
                }
                write_stroke_style_xml(
                    &mut ln,
                    stroke.style,
                    original_stroke.map(|original| original.style),
                    true,
                );
            }
        } else if original_stroke.is_some() || original.is_none() {
            ln.children.insert(
                0,
                Node::Element(Element::new("a:noFill").with("xmlns:a", DRAWING_NS)),
            );
        }
        if original.is_none_or(|s| s.line_ends != shape.line_ends) {
            for (index, name) in ["headEnd", "tailEnd"].into_iter().enumerate() {
                if original.is_some_and(|s| s.line_ends[index] == shape.line_ends[index]) {
                    continue;
                }
                ln.remove(name);
                if shape.line_ends[index].is_some() || original.is_some() {
                    let position = ln
                        .children
                        .iter()
                        .position(|node| {
                            matches!(node, Node::Element(e) if e.local() == "extLst"
                            || (name == "headEnd" && e.local() == "tailEnd"))
                        })
                        .unwrap_or(ln.children.len());
                    let mut marker = Element::new(&format!("a:{name}")).with("xmlns:a", DRAWING_NS);
                    if let Some(end) = &shape.line_ends[index] {
                        marker = marker
                            .with("type", &end.kind)
                            .with("w", &end.width)
                            .with("len", &end.length);
                    } else {
                        marker.set("type", "none");
                    }
                    ln.children.insert(position, Node::Element(marker));
                }
            }
        }
        let pos=props.children.iter().position(|n|matches!(n,Node::Element(e)if !matches!(e.local(),"xfrm"|"prstGeom"|"custGeom"|"solidFill"|"noFill"|"gradFill"|"pattFill"|"blipFill"|"grpFill"))).unwrap_or(props.children.len());
        props.children.insert(pos, Node::Element(ln));
    }
    if !changes.is_empty() {
        patch_effects(props, changes, inherited);
    }
    if !shape.text_layout_unsupported
        && original.is_none_or(|s| {
            s.text != shape.text
                || s.alignment != shape.alignment
                || s.paragraph_alignments != shape.paragraph_alignments
                || s.vertical_alignment != shape.vertical_alignment
                || s.text_margins != shape.text_margins
                || s.text_font_scale != shape.text_font_scale
                || s.text_direction_xml() != shape.text_direction_xml()
                || s.text_rotation != shape.text_rotation
                || s.text_upright != shape.text_upright
                || s.text_runs != shape.text_runs
        })
    {
        if sp.local() == "cxnSp" && !shape.text.is_empty() {
            return Err("コネクタへの文字挿入は未対応です".into());
        }
        let old_body = sp.child("txBody").cloned();
        sp.remove("txBody");
        if sp.local() != "cxnSp" {
            let pos = sp
                .children
                .iter()
                .position(|n| matches!(n,Node::Element(e)if e.local()=="extLst"))
                .unwrap_or(sp.children.len());
            let mut body = text_xml(shape, original)?;
            if let Some(old) = old_body {
                if let Some(old_pr) = old.child("bodyPr")
                    && let Some(pr) = body.child_mut("bodyPr")
                {
                    let mut merged = old_pr.clone();
                    for (key, value) in &pr.attrs {
                        merged.set(key, value);
                    }
                    if original.is_some_and(|before| {
                        before.text_direction_xml() != shape.text_direction_xml()
                    }) {
                        merged.set("vert", shape.text_direction_xml());
                    }
                    if original.is_some_and(|before| before.text_rotation != shape.text_rotation)
                        && shape.text_rotation.is_none()
                    {
                        merged.remove_attribute("rot");
                    }
                    if original.is_some_and(|before| before.text_upright != shape.text_upright)
                        && !shape.text_upright
                    {
                        merged.remove_attribute("upright");
                    }
                    if original
                        .is_some_and(|before| before.text_font_scale != shape.text_font_scale)
                    {
                        let next = pr.child("normAutofit");
                        if let (Some(current), Some(next)) = (merged.child_mut("normAutofit"), next)
                        {
                            for (key, value) in &next.attrs {
                                current.set(key, value);
                            }
                        } else {
                            for name in ["noAutofit", "normAutofit", "spAutoFit"] {
                                merged.remove(name);
                            }
                            let position = merged.children.iter().position(|node| matches!(node,
                                Node::Element(e) if matches!(e.local(), "scene3d" | "sp3d" | "flatTx" | "extLst")
                            )).unwrap_or(merged.children.len());
                            let fit = next
                                .cloned()
                                .unwrap_or_else(|| merged.new_child("noAutofit"));
                            merged.children.insert(position, Node::Element(fit));
                        }
                    }
                    *pr = merged;
                }
                if let Some(old_list) = old.child("lstStyle")
                    && let Some(list) = body.child_mut("lstStyle")
                {
                    *list = old_list.clone();
                }
                if let Some(before) = original {
                    let same_paragraphs = before.text.len() == shape.text.len()
                        && (before.paragraph_templates == shape.paragraph_templates
                            || before.paragraph_templates.is_empty()
                            || shape.paragraph_templates.is_empty());
                    let sources: Vec<_> = old.elements().filter(|e| e.local() == "p").collect();
                    let mut next_source = 0;
                    for (index, target) in
                        body.elements_mut().filter(|e| e.local() == "p").enumerate()
                    {
                        let Some(new_text) = shape.text.get(index) else {
                            continue;
                        };
                        let (mut paragraph, source_index) = if same_paragraphs {
                            let Some(source) = sources.get(index) else {
                                continue;
                            };
                            ((*source).clone(), index)
                        } else {
                            let Some(template) = shape.paragraph_templates.get(index) else {
                                continue;
                            };
                            let Some(source_index) = before
                                .paragraph_templates
                                .iter()
                                .enumerate()
                                .skip(next_source)
                                .find_map(|(index, source)| (source == template).then_some(index))
                                .or_else(|| {
                                    next_source.checked_sub(1).filter(|&index| {
                                        before.paragraph_templates.get(index) == Some(template)
                                    })
                                })
                            else {
                                let mut paragraph = super::xml::parse(template.as_bytes())?;
                                if let Some(runs) = shape.text_runs.get(index)
                                    && runs
                                        .iter()
                                        .flat_map(|run| run.text.chars())
                                        .eq(new_text.text.chars())
                                    && patch_shape_text_runs(&mut paragraph, &[], runs)
                                {
                                    *target = paragraph;
                                }
                                continue;
                            };
                            next_source = source_index + 1;
                            let Some(source) = sources.get(source_index) else {
                                continue;
                            };
                            ((*source).clone(), source_index)
                        };
                        let old_text = &before.text[source_index];
                        let runs_changed =
                            before.text_runs.get(source_index) != shape.text_runs.get(index);
                        if (old_text.text != new_text.text
                            || old_text.style != new_text.style
                            || runs_changed)
                            && !before
                                .text_runs
                                .get(source_index)
                                .zip(shape.text_runs.get(index))
                                .is_some_and(|(old, new)| {
                                    (old_text.style == new_text.style || runs_changed)
                                        && new
                                            .iter()
                                            .flat_map(|run| run.text.chars())
                                            .eq(shape.text[index].text.chars())
                                        && patch_shape_text_runs(&mut paragraph, old, new)
                                })
                        {
                            continue;
                        }
                        let align = target
                            .child("pPr")
                            .and_then(|p| p.attr("algn"))
                            .unwrap_or("l")
                            .to_owned();
                        let old_format = &old_text.format;
                        let new_format = &new_text.format;
                        if old_format.line != new_format.line
                            || old_format.drawing_list_level != new_format.drawing_list_level
                            || old_format.kinsoku != new_format.kinsoku
                            || old_format.drawing_spacing != new_format.drawing_spacing
                            || old_format.indent != new_format.indent
                            || old_format.drawing_bullet != new_format.drawing_bullet
                            || old_format.tabs != new_format.tabs
                            || old_format.drawing_tab_interval != new_format.drawing_tab_interval
                        {
                            let next = target.child("pPr");
                            if paragraph.child("pPr").is_none() {
                                paragraph
                                    .children
                                    .insert(0, Node::Element(paragraph.new_child("pPr")));
                            }
                            let props = paragraph.child_mut("pPr").unwrap();
                            if old_format.kinsoku != new_format.kinsoku {
                                match new_format.kinsoku {
                                    Some(enabled) => {
                                        props.set("eaLnBrk", if enabled { "1" } else { "0" })
                                    }
                                    None => props.remove_attribute("eaLnBrk"),
                                }
                            }
                            if old_format.tabs != new_format.tabs {
                                set_drawing_tabs(props, &new_format.tabs);
                            }
                            if old_format.drawing_tab_interval != new_format.drawing_tab_interval {
                                if let Some(value) = next.and_then(|node| node.attr("defTabSz")) {
                                    props.set("defTabSz", value);
                                } else {
                                    props.remove_attribute("defTabSz");
                                }
                            }
                            for (name, changed) in ["marL", "marR", "indent"].into_iter().zip([
                                old_format.indent.left != new_format.indent.left,
                                old_format.indent.right != new_format.indent.right,
                                old_format.indent.first_line != new_format.indent.first_line,
                            ]) {
                                if changed {
                                    props.set(
                                        name,
                                        next.and_then(|node| node.attr(name)).unwrap_or("0"),
                                    );
                                }
                            }
                            if old_format.drawing_list_level != new_format.drawing_list_level {
                                props.set("lvl", &new_format.drawing_list_level.to_string());
                            }
                            let resized_picture =
                                match (&old_format.drawing_bullet, &new_format.drawing_bullet) {
                                    (
                                        Some(DrawingBullet::Image { size: old, .. }),
                                        Some(DrawingBullet::Image {
                                            size: Some(size), ..
                                        }),
                                    ) if *old != Some(*size) => {
                                        set_picture_bullet_size(props, *size);
                                        true
                                    }
                                    _ => false,
                                };
                            for (names, changed) in [
                                (&["lnSpc"][..], old_format.line != new_format.line),
                                (
                                    &["spcBef"][..],
                                    old_format.drawing_spacing[0] != new_format.drawing_spacing[0],
                                ),
                                (
                                    &["spcAft"][..],
                                    old_format.drawing_spacing[1] != new_format.drawing_spacing[1],
                                ),
                                (
                                    &["buNone", "buChar", "buAutoNum", "buBlip"][..],
                                    old_format.drawing_bullet != new_format.drawing_bullet
                                        && !resized_picture,
                                ),
                            ] {
                                if !changed {
                                    continue;
                                }
                                for name in names {
                                    props.remove(name);
                                }
                                if let Some(next) = next.and_then(|node| {
                                    node.elements().find(|e| names.contains(&e.local()))
                                }) {
                                    let position = props.children.iter().position(|node| matches!(
                                        node, Node::Element(element) if drawing_paragraph_child_rank(element.local())
                                            > drawing_paragraph_child_rank(next.local())
                                    )).unwrap_or(props.children.len());
                                    props.children.insert(position, Node::Element(next.clone()));
                                }
                            }
                        }
                        *target = paragraph;
                        if before.alignment != shape.alignment
                            || before.paragraph_alignments.get(source_index)
                                != shape.paragraph_alignments.get(index)
                        {
                            if let Some(props) = target.child_mut("pPr") {
                                props.set("algn", &align);
                            } else {
                                let props = target.new_child("pPr").with("algn", &align);
                                target.children.insert(0, Node::Element(props));
                            }
                        }
                    }
                } else {
                    for (index, target) in
                        body.elements_mut().filter(|e| e.local() == "p").enumerate()
                    {
                        let (Some(template), Some(runs), Some(text)) = (
                            shape.paragraph_templates.get(index),
                            shape.text_runs.get(index),
                            shape.text.get(index),
                        ) else {
                            continue;
                        };
                        if !runs
                            .iter()
                            .flat_map(|run| run.text.chars())
                            .eq(text.text.chars())
                        {
                            continue;
                        }
                        let mut paragraph = super::xml::parse(template.as_bytes())?;
                        if patch_shape_text_runs(&mut paragraph, &[], runs) {
                            *target = paragraph;
                        }
                    }
                }
            }
            sp.children.insert(pos, Node::Element(body));
        }
    }
    Ok(())
}
