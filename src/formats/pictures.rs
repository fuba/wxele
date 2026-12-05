use super::charts::{
    anchor_xml, drawing_skips_print, drawing_target, drawing_target_in, read_anchor, relpath,
    replace_drawing_anchor_geometry, set_drawing_skip_print,
};
use super::*;
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

pub fn read(
    p: &Package,
    part: &str,
    root: &Element,
    sheet: &Sheet,
) -> (Vec<Picture>, Vec<String>, u32) {
    let mut pictures = vec![];
    let mut warnings = vec![];
    let mut media = BTreeMap::new();
    let Some(rid) = root
        .child_in_vocabulary("drawing")
        .and_then(|e| e.attr("r:id"))
    else {
        return (pictures, warnings, 0);
    };
    let load = || -> Result<(String, Element, Element)> {
        let drawing = drawing_target(p, part, rid, "drawing")?;
        Ok((
            drawing.clone(),
            p.get(&drawing)?,
            if p.parts.contains_key(&relpath(&drawing)) {
                p.get(&relpath(&drawing))?
            } else {
                Element::new("Relationships")
            },
        ))
    };
    let (drawing, draw, rels) = match load() {
        Ok(v) => v,
        Err(e) => {
            warnings.push(e);
            return (pictures, warnings, 0);
        }
    };
    let theme = super::shapes::theme(p);
    for (z_order, node) in draw.elements().enumerate() {
        let Some(pic) = node.child_ns("pic", XDR) else {
            continue;
        };
        let mut load = || -> Result<Picture> {
            let anchor = read_anchor(node, sheet).ok_or("画像のアンカー形式が未対応です")?;
            anchor.bounds(sheet).ok_or("画像の位置が不正です")?;
            read_picture(
                pic,
                (&drawing, &rels, p),
                &mut media,
                anchor,
                z_order as u32,
                drawing_skips_print(node),
                &theme,
            )
        };
        match load() {
            Ok(pic) => pictures.push(pic),
            Err(e) => warnings.push(format!("画像: {e}")),
        }
    }
    (pictures, warnings, draw.elements().count() as u32)
}

pub(super) fn read_picture(
    pic: &Element,
    (drawing, rels, p): (&str, &Element, &Package),
    media: &mut BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    anchor: DrawingAnchor,
    z_order: u32,
    skip_print: bool,
    theme: &BTreeMap<String, [u8; 3]>,
) -> Result<Picture> {
    let fill = pic
        .child_ns("blipFill", XDR)
        .ok_or("画像参照がありません")?;
    let blip = fill.child_ns("blip", A).ok_or("画像参照がありません")?;
    let rid = blip.attr("r:embed").ok_or("外部リンク画像は取得しません")?;
    let source = drawing_target_in(rels, drawing, rid, "image")?;
    let data = p.parts.get(&source).ok_or("画像パーツがありません")?;
    crate::pictures::dimensions(data)?;
    let xfrm = pic
        .child_ns("spPr", XDR)
        .and_then(|e| e.child_ns("xfrm", A));
    let rotation = xfrm
        .and_then(|e| e.attr("rot"))
        .map(|s| {
            s.trim()
                .parse::<i64>()
                .map(drawing_rotation_degrees)
                .map_err(|_| "画像の回転角度が不正です".to_string())
        })
        .transpose()?
        .unwrap_or(0.);
    let props = pic
        .child_ns("nvPicPr", XDR)
        .and_then(|e| e.child_ns("cNvPr", XDR));
    Ok(Picture {
        hidden: props
            .is_some_and(|e| matches!(e.attr("hidden").map(str::trim), Some("1" | "true"))),
        name: props.and_then(|e| e.attr("name")).unwrap_or("画像").into(),
        grayscale: blip.child_ns("grayscl", A).is_some().then_some(true),
        bilevel_thresholds: read_bilevel_thresholds(blip).collect(),
        alpha_multipliers: read_alpha_multipliers(blip).collect(),
        alpha_effects: read_alpha_effects(blip).collect(),
        color_pipeline: read_color_pipeline(blip, |color| resolve_blip_color(color, theme)),
        data: media
            .entry(source.clone())
            .or_insert_with(|| std::sync::Arc::new(data.clone()))
            .clone(),
        anchor,
        rotation,
        crop: picture_crop(fill.child_ns("srcRect", A)),
        flip_horizontal: picture_flip(xfrm, "flipH"),
        flip_vertical: picture_flip(xfrm, "flipV"),
        source_part: Some(source),
        source_id: props.and_then(|e| e.attr("id")).map(String::from),
        z_order,
        skip_print,
    })
}

pub fn append(
    p: &mut Package,
    draw: &mut Element,
    rels: &mut Element,
    sheet: &Sheet,
    drawing: &str,
) -> Result<BTreeMap<String, u32>> {
    let mut order = BTreeMap::new();
    for picture in &sheet.pictures {
        if !picture.rotation.is_finite() {
            return Err("画像の回転角度が不正です".into());
        }
        let bounds = picture
            .anchor
            .bounds(sheet)
            .ok_or("画像の配置またはサイズが不正です")?;
        crate::pictures::dimensions(&picture.data)?;
        if picture
            .bilevel_thresholds
            .iter()
            .any(|&threshold| threshold > 100_000)
        {
            return Err("白黒2値化のしきい値が不正です".into());
        }
        let unchanged = picture
            .source_part
            .as_ref()
            .is_some_and(|part| p.parts.get(part) == Some(picture.data.as_ref()));
        let source =
            if unchanged {
                picture.source_part.clone().unwrap()
            } else if let Some((part, _)) = p.parts.iter().find(|(part, bytes)| {
                part.starts_with("xl/media/") && *bytes == picture.data.as_ref()
            }) {
                part.clone()
            } else {
                let format = image::guess_format(&picture.data).map_err(|e| e.to_string())?;
                let extension = if format == image::ImageFormat::Png {
                    "png"
                } else {
                    "jpg"
                };
                let part = (0..)
                    .map(|n| format!("xl/media/wxele-image{n}.{extension}"))
                    .find(|s| !p.parts.contains_key(s))
                    .unwrap();
                p.parts.insert(part.clone(), picture.data.as_ref().clone());
                add_type(
                    p,
                    &format!("/{part}"),
                    if extension == "png" {
                        "image/png"
                    } else {
                        "image/jpeg"
                    },
                )?;
                part
            };
        let existing_rid = rels
            .elements()
            .find(|e| {
                e.attr("Target")
                    .and_then(|t| resolve_part(drawing, t).ok())
                    .as_ref()
                    == Some(&source)
            })
            .and_then(|e| e.attr("Id"))
            .map(String::from);
        let rid = existing_rid.unwrap_or_else(|| {
            let id = (0..)
                .map(|n| format!("wxeleImage{n}"))
                .find(|id| !rels.elements().any(|e| e.attr("Id") == Some(id)))
                .unwrap();
            rels.push(
                Element::new("Relationship")
                    .with("Id", &id)
                    .with("Type", &format!("{R}/image"))
                    .with("Target", &format!("/{source}")),
            );
            id
        });
        let existing = picture.source_id.as_ref().and_then(|id| {
            draw.elements_mut().find(|node| {
                node.child_ns("pic", XDR)
                    .and_then(|pic| pic.child_ns("nvPicPr", XDR))
                    .and_then(|e| e.child_ns("cNvPr", XDR))
                    .and_then(|e| e.attr("id"))
                    == Some(id)
            })
        });
        if let Some(node) = existing {
            set_drawing_skip_print(node, picture.skip_print);
            let id = picture.source_id.clone().unwrap();
            order.insert(id, picture.z_order);
            let pic = node.child_ns_mut("pic", XDR).unwrap();
            patch_picture(pic, picture, &rid, bounds, false);
            if read_anchor(node, sheet).as_ref() != Some(&picture.anchor) {
                replace_drawing_anchor_geometry(node, &picture.anchor);
            }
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
            let mut pic = Element::new("xdr:pic").with("xmlns:xdr", XDR);
            let mut nv = pic.new_child("nvPicPr");
            nv.push(
                nv.new_child("cNvPr")
                    .with("id", &id)
                    .with("name", &picture.name),
            );
            nv.push(nv.new_child("cNvPicPr"));
            pic.push(nv);
            let mut fill = pic.new_child("blipFill");
            fill.push(
                Element::new("a:blip")
                    .with("xmlns:a", A)
                    .with("r:embed", &rid),
            );
            let mut stretch = Element::new("a:stretch").with("xmlns:a", A);
            stretch.push(Element::new("a:fillRect"));
            fill.push(stretch);
            pic.push(fill);
            let mut sp = pic.new_child("spPr");
            let mut geom = Element::new("a:prstGeom").with("prst", "rect");
            geom.push(Element::new("a:avLst"));
            sp.push(geom);
            pic.push(sp);
            patch_picture(&mut pic, picture, &rid, bounds, true);
            let mut anchor = anchor_xml(&picture.anchor, pic);
            set_drawing_skip_print(&mut anchor, picture.skip_print);
            draw.push(anchor);
            order.insert(id, picture.z_order);
        }
    }
    draw.ensure_namespace("r", R);
    Ok(order)
}
pub(crate) fn drawing_rotation_degrees(units: i64) -> f32 {
    (units.rem_euclid(21_600_000) as f64 / 60_000.) as f32
}

pub(super) fn drawing_rotation_units(degrees: f32) -> i64 {
    ((f64::from(degrees) * 60_000.).round() as i64).rem_euclid(21_600_000)
}

pub(super) fn picture_flip(transform: Option<&Element>, attribute: &str) -> bool {
    matches!(
        transform
            .and_then(|element| element.attr(attribute))
            .map(str::trim),
        Some("1" | "true"),
    )
}

pub(super) fn picture_crop(rect: Option<&Element>) -> [f32; 4] {
    ["l", "t", "r", "b"].map(|key| {
        rect.and_then(|element| element.attr(key))
            .and_then(super::colors::drawing_percentage)
            .map(|value| value as f32)
            .filter(|value| value.is_finite())
            .unwrap_or(0.)
    })
}

fn patch_picture(pic: &mut Element, picture: &Picture, rid: &str, bounds: [f32; 4], new: bool) {
    if let Some(props) = pic
        .child_ns_mut("nvPicPr", XDR)
        .and_then(|e| e.child_ns_mut("cNvPr", XDR))
    {
        props.set("name", &picture.name);
        if new && picture.hidden {
            props.set("hidden", "1");
        }
    }
    if let Some(fill) = pic.child_ns_mut("blipFill", XDR) {
        if let Some(blip) = fill.child_ns_mut("blip", A) {
            blip.set("r:embed", rid);
            if let Some(pipeline) = &picture.color_pipeline
                && new
            {
                write_color_pipeline(blip, &pipeline.with_picture_edits(picture));
            } else {
                patch_picture_effects(blip, picture);
                patch_luminance(blip, picture.luminance());
            }
        }
        if picture_crop(fill.child_ns("srcRect", A)) != picture.crop {
            if fill.child_ns("srcRect", A).is_none() {
                let pos = fill.children.iter().position(|node| {
                    matches!(node, Node::Element(e) if e.namespace_uri() == Some(A) && matches!(e.local(), "stretch" | "tile"))
                }).unwrap_or(fill.children.len());
                fill.children.insert(
                    pos,
                    Node::Element(Element::new("a:srcRect").with("xmlns:a", A)),
                );
            }
            let rect = fill.child_ns_mut("srcRect", A).unwrap();
            let original = picture_crop(Some(rect));
            for ((key, value), old) in ["l", "t", "r", "b"]
                .into_iter()
                .zip(picture.crop)
                .zip(original)
            {
                if old != value {
                    rect.set(key, &((value * 100_000.).round() as i32).to_string());
                }
            }
        }
    }
    if let Some(sp) = pic.child_ns_mut("spPr", XDR) {
        let mut xfrm = sp
            .child_ns("xfrm", A)
            .cloned()
            .unwrap_or_else(|| Element::new("a:xfrm").with("xmlns:a", A));
        let existing_rotation = xfrm
            .attr("rot")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .map(drawing_rotation_degrees)
            .unwrap_or(0.);
        if existing_rotation.rem_euclid(360.) != picture.rotation.rem_euclid(360.) {
            xfrm.set("rot", &drawing_rotation_units(picture.rotation).to_string());
        }
        for (attribute, enabled) in [
            ("flipH", picture.flip_horizontal),
            ("flipV", picture.flip_vertical),
        ] {
            if picture_flip(Some(&xfrm), attribute) != enabled {
                xfrm.set(attribute, if enabled { "1" } else { "0" });
            }
        }
        let mut off = xfrm
            .child_ns("off", A)
            .cloned()
            .unwrap_or_else(|| xfrm.new_child("off"));
        off.set("x", &((bounds[0] * 12700.).round() as i64).to_string());
        off.set("y", &((bounds[1] * 12700.).round() as i64).to_string());
        xfrm.remove_ns("off", A);
        xfrm.children.insert(0, Node::Element(off));
        xfrm.remove_ns("ext", A);
        xfrm.push(
            xfrm.new_child("ext")
                .with("cx", &((bounds[2] * 12700.).round() as i64).to_string())
                .with("cy", &((bounds[3] * 12700.).round() as i64).to_string()),
        );
        sp.remove_ns("xfrm", A);
        sp.children.insert(0, Node::Element(xfrm));
    }
}

fn patch_luminance(blip: &mut Element, luminance: Option<[i32; 2]>) {
    let index = blip.children.iter().position(|node| {
        matches!(node,
        Node::Element(element) if element.namespace_uri() == Some(A)
            && element.local() == "lum" && read_luminance(element).is_some())
    });
    if let Some(index) = index {
        let Node::Element(element) = &mut blip.children[index] else {
            unreachable!()
        };
        if read_luminance(element) != luminance {
            if let Some([brightness, contrast]) = luminance {
                element.set("bright", &brightness.to_string());
                element.set("contrast", &contrast.to_string());
            } else {
                blip.children.remove(index);
            }
        }
    } else if let Some([brightness, contrast]) = luminance {
        insert_blip_effect(
            blip,
            blip.new_child("lum")
                .with("bright", &brightness.to_string())
                .with("contrast", &contrast.to_string()),
        );
    }
}

fn write_alpha_effect(blip: &mut Element, effect: PictureAlphaEffect) {
    let (name, value) = match effect {
        PictureAlphaEffect::Multiply(amount) => ("alphaModFix", Some(("amt", amount))),
        PictureAlphaEffect::Threshold(threshold) => ("alphaBiLevel", Some(("thresh", threshold))),
        PictureAlphaEffect::Invert => ("alphaInv", None),
        PictureAlphaEffect::Ceiling => ("alphaCeiling", None),
        PictureAlphaEffect::Floor => ("alphaFloor", None),
        PictureAlphaEffect::Replace(amount) => ("alphaRepl", Some(("a", amount))),
    };
    let mut element = blip.new_child(name);
    if let Some((attribute, amount)) = value {
        element.set(attribute, &amount.to_string());
    }
    insert_blip_effect(blip, element);
}

fn patch_picture_effects(blip: &mut Element, picture: &Picture) {
    if let Some(grayscale) = picture.grayscale {
        patch_grayscale(blip, grayscale);
    }
    if !picture.alpha_effects.is_empty() && read_alpha_effects(blip).next().is_none() {
        for &effect in crate::pictures::picture_alpha_effects(picture).iter() {
            write_alpha_effect(blip, effect);
        }
    } else {
        patch_alpha_multipliers(blip, &picture.alpha_multipliers);
    }
    if !read_bilevel_thresholds(blip).eq(picture.bilevel_thresholds.iter().copied()) {
        blip.remove_ns("biLevel", A);
        for threshold in &picture.bilevel_thresholds {
            insert_blip_effect(
                blip,
                blip.new_child("biLevel")
                    .with("thresh", &threshold.to_string()),
            );
        }
    }
}

fn write_color_pipeline(blip: &mut Element, pipeline: &PictureColorPipeline) {
    let write_stage = |blip: &mut Element, stage: &PictureEffectStage| {
        if stage.grayscale {
            insert_blip_effect(blip, blip.new_child("grayscl"));
        }
        for threshold in &stage.bilevel {
            insert_blip_effect(
                blip,
                blip.new_child("biLevel")
                    .with("thresh", &threshold.to_string()),
            );
        }
        for &effect in &stage.alpha {
            write_alpha_effect(blip, effect);
        }
    };
    let write_color = |parent: &Element, [r, g, b, alpha]: [u8; 4]| {
        let mut color = parent
            .new_child("srgbClr")
            .with("val", &format!("{r:02X}{g:02X}{b:02X}"));
        if alpha != 255 {
            let amount = (u32::from(alpha) * 100_000 + 127) / 255;
            color.push(color.new_child("alpha").with("val", &amount.to_string()));
        }
        color
    };
    for (stage, effect) in &pipeline.changes {
        write_stage(blip, stage);
        let element = match effect {
            PictureColorEffect::Replace(change) => {
                let mut element = blip
                    .new_child("clrChange")
                    .with("useA", if change.use_alpha { "1" } else { "0" });
                for (name, rgba) in [("clrFrom", change.from), ("clrTo", change.to)] {
                    let mut wrapper = element.new_child(name);
                    wrapper.push(write_color(&wrapper, rgba));
                    element.push(wrapper);
                }
                element
            }
            PictureColorEffect::Duotone { dark, light } => {
                let mut element = blip.new_child("duotone");
                element.push(write_color(&element, *dark));
                element.push(write_color(&element, *light));
                element
            }
            PictureColorEffect::Solid { rgb: [r, g, b] } => {
                let mut element = blip.new_child("clrRepl");
                element.push(write_color(&element, [*r, *g, *b, 255]));
                element
            }
            PictureColorEffect::Luminance {
                brightness,
                contrast,
            } => blip
                .new_child("lum")
                .with("bright", &brightness.to_string())
                .with("contrast", &contrast.to_string()),
        };
        insert_blip_effect(blip, element);
    }
    write_stage(blip, &pipeline.final_stage);
}

fn insert_blip_effect(blip: &mut Element, effect: Element) {
    let index = blip
        .children
        .iter()
        .position(|child| matches!(child, Node::Element(element) if element.local() == "extLst"))
        .unwrap_or(blip.children.len());
    blip.children.insert(index, Node::Element(effect));
}

fn is_alpha_multiplier(element: &Element) -> bool {
    element.local() == "alphaModFix" && element.namespace_uri() == Some(A)
}

fn patch_alpha_multipliers(blip: &mut Element, amounts: &[u32]) {
    if read_alpha_multipliers(blip).eq(amounts.iter().copied()) {
        return;
    }
    let position = blip
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(element) if is_alpha_multiplier(element)));
    blip.remove_ns("alphaModFix", A);
    for (offset, amount) in amounts.iter().enumerate() {
        let effect = blip
            .new_child("alphaModFix")
            .with("amt", &amount.to_string());
        if let Some(position) = position {
            blip.children
                .insert(position + offset, Node::Element(effect));
        } else {
            insert_blip_effect(blip, effect);
        }
    }
}

fn patch_grayscale(blip: &mut Element, grayscale: bool) {
    if grayscale {
        if blip.child_ns("grayscl", A).is_none() {
            insert_blip_effect(blip, blip.new_child("grayscl"));
        }
    } else {
        blip.remove_ns("grayscl", A);
    }
}

pub(super) fn patch_group_picture_effects(
    group: &mut Element,
    alpha: Option<&BTreeMap<String, Vec<u32>>>,
    grayscale: Option<&BTreeMap<String, bool>>,
    luminance: Option<&BTreeMap<String, [i32; 2]>>,
) -> Result<()> {
    fn apply(
        group: &mut Element,
        alpha: &mut BTreeMap<String, Vec<u32>>,
        grayscale: &mut BTreeMap<String, bool>,
        luminance: &mut BTreeMap<String, [i32; 2]>,
    ) -> Result<()> {
        for child in group.elements_mut() {
            if child.namespace_uri() != Some(XDR) {
                continue;
            }
            if child.local() == "grpSp" {
                apply(child, alpha, grayscale, luminance)?;
            } else if child.local() == "pic"
                && let Some(id) = child
                    .child_ns("nvPicPr", XDR)
                    .and_then(|e| e.child_ns("cNvPr", XDR))
                    .and_then(|e| e.attr("id"))
            {
                let amounts = alpha.remove(id);
                let gray = grayscale.remove(id);
                let adjustment = luminance.remove(id);
                if amounts.is_none() && gray.is_none() && adjustment.is_none() {
                    continue;
                }
                let blip = child
                    .child_ns_mut("blipFill", XDR)
                    .and_then(|e| e.child_ns_mut("blip", A))
                    .ok_or("グループ内の画像参照がありません")?;
                if let Some(amounts) = amounts {
                    patch_alpha_multipliers(blip, &amounts);
                }
                if let Some(gray) = gray {
                    patch_grayscale(blip, gray);
                }
                if let Some(adjustment) = adjustment {
                    patch_luminance(blip, Some(adjustment));
                }
            }
        }
        Ok(())
    }
    let mut alpha = alpha.cloned().unwrap_or_default();
    let mut grayscale = grayscale.cloned().unwrap_or_default();
    let mut luminance = luminance.cloned().unwrap_or_default();
    apply(group, &mut alpha, &mut grayscale, &mut luminance)?;
    if !alpha.is_empty() || !grayscale.is_empty() || !luminance.is_empty() {
        return Err("グループ内の画像が見つかりません".into());
    }
    Ok(())
}

pub(super) fn read_bilevel_thresholds(blip: &Element) -> impl Iterator<Item = u32> + '_ {
    blip.elements()
        .filter(|e| e.local() == "biLevel" && e.namespace_uri() == Some(A))
        .filter_map(|e| super::colors::drawing_percentage(e.attr("thresh")?))
        .filter(|threshold| (0. ..=1.).contains(threshold))
        .map(|threshold| (threshold * 100_000.).round() as u32)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct BlipColorEffects {
    pub grayscale: bool,
    pub alpha_multipliers: Vec<u32>,
    pub bilevel_thresholds: Vec<u32>,
    pub alpha_effects: Vec<PictureAlphaEffect>,
    pub color_pipeline: Option<PictureColorPipeline>,
}

impl PictureColorEffect {
    fn read(
        element: &Element,
        resolve: &impl Fn(&Element) -> Option<([f64; 3], f64)>,
    ) -> Option<Self> {
        let read = |color: &Element| {
            if color.namespace_uri() != Some(A) {
                return None;
            }
            let ([r, g, b], alpha) = resolve(color)?;
            Some([r, g, b, alpha].map(|value| (value * 255.).round() as u8))
        };
        if element.local() == "duotone" {
            let mut colors = element.elements();
            let dark = read(colors.next()?)?;
            let light = read(colors.next()?)?;
            return colors
                .next()
                .is_none()
                .then_some(Self::Duotone { dark, light });
        }
        if element.local() == "clrRepl" {
            let mut colors = element.elements();
            let [r, g, b, _] = read(colors.next()?)?;
            return colors
                .next()
                .is_none()
                .then_some(Self::Solid { rgb: [r, g, b] });
        }
        if element.local() == "lum" {
            let [brightness, contrast] = read_luminance(element)?;
            return Some(Self::Luminance {
                brightness,
                contrast,
            });
        }
        Some(Self::Replace(PictureColorChange {
            from: read(element.child_ns("clrFrom", A)?.elements().next()?)?,
            to: read(element.child_ns("clrTo", A)?.elements().next()?)?,
            use_alpha: !matches!(element.attr("useA"), Some("0" | "false")),
        }))
    }
}

fn read_luminance(element: &Element) -> Option<[i32; 2]> {
    let read = |name| match element.attr(name) {
        Some(value) => super::colors::drawing_percentage(value)
            .filter(|value| (-1. ..=1.).contains(value))
            .map(|value| (value * 100_000.).round() as i32),
        None => Some(0),
    };
    Some([read("bright")?, read("contrast")?])
}

impl BlipColorEffects {
    pub(super) fn apply(&self, image: &mut std::sync::Arc<crate::pictures::RasterImage>) {
        if let Some(pipeline) = &self.color_pipeline {
            pipeline.apply(image);
            return;
        }
        crate::pictures::apply_color_effects(image, self.grayscale, &[], &self.bilevel_thresholds);
        crate::pictures::apply_alpha_effects(image, &self.alpha_effects);
    }
}

pub(super) fn blip_color_effects_with_theme(
    blip: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
) -> BlipColorEffects {
    blip_color_effects_with_resolver(blip, |color| resolve_blip_color(color, theme))
}

fn resolve_blip_color(
    color: &Element,
    theme: &BTreeMap<String, [u8; 3]>,
) -> Option<([f64; 3], f64)> {
    let rgb = if color.local() == "schemeClr" {
        theme
            .get(color.attr("val")?)?
            .map(|channel| f64::from(channel) / 255.)
    } else {
        super::colors::drawing_rgb(color)?
    };
    super::colors::drawing_transforms(color, (rgb, 1.))
}

pub(super) fn blip_color_effects_with_resolver(
    blip: &Element,
    resolve: impl Fn(&Element) -> Option<([f64; 3], f64)>,
) -> BlipColorEffects {
    BlipColorEffects {
        grayscale: blip.child_ns("grayscl", A).is_some(),
        alpha_multipliers: read_alpha_multipliers(blip).collect(),
        bilevel_thresholds: read_bilevel_thresholds(blip).collect(),
        alpha_effects: read_alpha_effects(blip).collect(),
        color_pipeline: read_color_pipeline(blip, resolve),
    }
}

fn read_color_pipeline(
    blip: &Element,
    resolve: impl Fn(&Element) -> Option<([f64; 3], f64)>,
) -> Option<PictureColorPipeline> {
    let mut color_changes = Vec::new();
    let mut stage = PictureEffectStage::default();
    if blip.elements().any(|element| {
        element.namespace_uri() == Some(A)
            && matches!(element.local(), "clrChange" | "duotone" | "clrRepl" | "lum")
    }) {
        for element in blip.elements().filter(|e| e.namespace_uri() == Some(A)) {
            match element.local() {
                "grayscl" => stage.grayscale = true,
                "biLevel" => stage.bilevel.extend(fixed_percentage(element, "thresh")),
                "clrChange" | "duotone" | "clrRepl" | "lum" => {
                    if let Some(change) = PictureColorEffect::read(element, &resolve) {
                        color_changes.push((std::mem::take(&mut stage), change));
                    }
                }
                _ => stage.alpha.extend(read_alpha_effect(element)),
            }
        }
    }
    (!color_changes.is_empty()).then_some(PictureColorPipeline {
        changes: color_changes,
        final_stage: stage,
    })
}

fn read_alpha_effects(blip: &Element) -> impl Iterator<Item = PictureAlphaEffect> + '_ {
    blip.elements()
        .filter(|e| e.namespace_uri() == Some(A))
        .filter_map(read_alpha_effect)
}

fn read_alpha_effect(e: &Element) -> Option<PictureAlphaEffect> {
    match e.local() {
        "alphaModFix" => alpha_multiplier(e).map(PictureAlphaEffect::Multiply),
        "alphaBiLevel" => fixed_percentage(e, "thresh").map(PictureAlphaEffect::Threshold),
        "alphaInv" if e.elements().next().is_none() => Some(PictureAlphaEffect::Invert),
        "alphaCeiling" => Some(PictureAlphaEffect::Ceiling),
        "alphaFloor" => Some(PictureAlphaEffect::Floor),
        "alphaRepl" => fixed_percentage(e, "a").map(PictureAlphaEffect::Replace),
        _ => None,
    }
}

fn fixed_percentage(element: &Element, attribute: &str) -> Option<u32> {
    let value = super::colors::drawing_percentage(element.attr(attribute)?)?;
    (0. ..=1.)
        .contains(&value)
        .then(|| (value * 100_000.).round() as u32)
}

pub(super) fn can_flatten_blip_effect(element: &Element) -> bool {
    match element.local() {
        "grayscl" => true,
        "biLevel" => fixed_percentage(element, "thresh").is_some(),
        "lum" => read_luminance(element).is_some(),
        _ => read_alpha_effect(element).is_some(),
    }
}

fn read_alpha_multipliers(blip: &Element) -> impl Iterator<Item = u32> + '_ {
    blip.elements()
        .filter(|element| is_alpha_multiplier(element))
        .filter_map(alpha_multiplier)
}

fn alpha_multiplier(e: &Element) -> Option<u32> {
    let amount = super::colors::drawing_percentage(e.attr("amt")?)?;
    (amount >= 0.).then(|| (amount * 100_000.).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictures::RasterImage;
    use std::sync::Arc;

    #[test]
    fn picture_rotation_near_full_turn_is_stable_after_serialization() {
        for units in [20_000_003, 21_599_999, -1] {
            let degrees = drawing_rotation_degrees(units);
            let saved = drawing_rotation_units(degrees);
            assert_ne!(saved, 0);
            assert_eq!(drawing_rotation_degrees(saved), degrees);
        }
    }

    #[test]
    fn worksheet_picture_reads_percentage_crop_insets() {
        use image::ImageEncoder;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[255; 4], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let mut package = Package::default();
        package.parts.insert("xl/media/test.png".into(), png);
        let mut source = super::super::xml::parse(
            format!(
                r#"<pic xmlns="{XDR}" xmlns:a="{A}" xmlns:r="{R}" xmlns:x="urn:wxele:test"><x:blipFill/><x:nvPicPr><x:cNvPr hidden="1"/></x:nvPicPr><nvPicPr><cNvPr name="写真"/></nvPicPr><blipFill>
                <x:blip/><x:srcRect t="10000"/>
                <a:blip r:embed="rId1"/><a:srcRect l=" 12.5% " t=" 25000 " r="-5%"/>
            </blipFill><spPr><x:xfrm rot="0"/><a:xfrm rot=" -16200000 " flipH=" true " flipV=" 1 "/></spPr></pic>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let mut rels = Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        );
        rels.push(
            Element::new("x:Relationship")
                .with("xmlns:x", "urn:wxele:test")
                .with("Id", "rId1")
                .with("Type", &format!("{R}/image"))
                .with("Target", "../media/foreign.png"),
        );
        rels.push(
            rels.new_child("Relationship")
                .with("Id", "rId1")
                .with("Type", &format!("{R}/image"))
                .with("Target", "../media/test.png"),
        );
        let mut picture = read_picture(
            &source,
            ("xl/drawings/drawing1.xml", &rels, &package),
            &mut BTreeMap::new(),
            DrawingAnchor::Absolute {
                x: 0.,
                y: 0.,
                width: 20.,
                height: 20.,
            },
            0,
            false,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(picture.name, "写真");
        assert!(!picture.hidden);
        assert_eq!(picture.crop, [0.125, 0.25, -0.05, 0.]);
        assert_eq!(picture.rotation, 90.);
        assert!(picture.flip_horizontal && picture.flip_vertical);
        picture.crop[1] = 0.5;
        picture.flip_vertical = false;
        patch_picture(&mut source, &picture, "rId1", [0., 0., 20., 20.], false);
        let fill = source.child_ns("blipFill", XDR).unwrap();
        assert_eq!(
            fill.child_ns("srcRect", "urn:wxele:test")
                .unwrap()
                .attr("t"),
            Some("10000")
        );
        assert!(
            fill.child_ns("blip", "urn:wxele:test")
                .unwrap()
                .attr("r:embed")
                .is_none()
        );
        let rect = fill.child_ns("srcRect", A).unwrap();
        assert_eq!(rect.attr("l"), Some(" 12.5% "));
        assert_eq!(rect.attr("t"), Some("50000"));
        assert_eq!(rect.attr("r"), Some("-5%"));
        assert_eq!(rect.attr("b"), None);
        let sp = source.child_ns("spPr", XDR).unwrap();
        assert_eq!(
            sp.child_ns("xfrm", "urn:wxele:test").unwrap().attr("rot"),
            Some("0")
        );
        let transform = sp.child_ns("xfrm", A).unwrap();
        assert_eq!(transform.attr("rot"), Some(" -16200000 "));
        assert_eq!(transform.attr("flipH"), Some(" true "));
        assert_eq!(transform.attr("flipV"), Some("0"));
    }

    #[test]
    fn duotone_preserves_preset_colors_and_opacity_after_serialization() {
        let blip = super::super::xml::parse(
            format!(
                r#"<a:blip xmlns:a="{A}"><a:duotone>
                <a:prstClr val="dkBlue"><a:alpha val="50%"/></a:prstClr>
                <a:prstClr val="aliceBlue"><a:alpha val="25%"/></a:prstClr>
            </a:duotone></a:blip>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let effects = blip_color_effects_with_theme(&blip, &BTreeMap::new());
        let mut saved =
            super::super::xml::parse(format!(r#"<a:blip xmlns:a="{A}"/>"#).as_bytes()).unwrap();
        write_color_pipeline(&mut saved, effects.color_pipeline.as_ref().unwrap());
        let reopened = super::super::xml::parse(&saved.bytes()).unwrap();
        let mut image = Arc::new(RasterImage {
            width: 2,
            height: 1,
            pixels: vec![0, 0, 0, 255, 255, 255, 255, 128],
        });
        blip_color_effects_with_theme(&reopened, &BTreeMap::new()).apply(&mut image);
        assert_eq!(image.pixels, [0, 0, 139, 128, 240, 248, 255, 32]);
    }

    #[test]
    fn unsupported_picture_color_does_not_interrupt_remaining_effects() {
        let blip = super::super::xml::parse(
            format!(
                r#"<a:blip xmlns:a="{A}">
                <a:alphaModFix amt="50000"/>
                <a:clrRepl><a:prstClr val="notAColor"/></a:clrRepl>
                <a:clrRepl><a:prstClr val="dkBlue"/></a:clrRepl>
                <a:alphaModFix amt="50000"/>
            </a:blip>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let mut image = Arc::new(RasterImage {
            width: 1,
            height: 1,
            pixels: vec![255, 0, 0, 255],
        });
        blip_color_effects_with_theme(&blip, &BTreeMap::new()).apply(&mut image);
        assert_eq!(image.pixels, [0, 0, 139, 64]);
    }

    #[test]
    fn image_color_replacement_resolves_workbook_theme_and_local_transforms() {
        let mut package = Package::default();
        let theme = format!(
            r#"
            <a:theme xmlns:a="{A}"><a:themeElements><a:clrScheme>
                <a:accent1><a:prstClr val="mediumPurple"><a:shade val="50%"/></a:prstClr></a:accent1>
            </a:clrScheme></a:themeElements></a:theme>
        "#
        );
        package
            .parts
            .insert("xl/theme/theme1.xml".into(), theme.into_bytes());
        let blip = super::super::xml::parse(
            format!(
                r#"<a:blip xmlns:a="{A}"><a:clrRepl>
                <a:schemeClr val="accent1"><a:blueOff val="10%"/></a:schemeClr>
            </a:clrRepl></a:blip>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let mut image = Arc::new(RasterImage {
            width: 1,
            height: 1,
            pixels: vec![255, 0, 0, 128],
        });
        blip_color_effects_with_theme(&blip, &super::super::shapes::theme(&package))
            .apply(&mut image);
        assert_eq!(image.pixels, [74, 56, 136, 128]);
    }

    #[test]
    fn preset_color_replacement_keeps_image_alpha() {
        let blip = super::super::xml::parse(
            format!(
                r#"<a:blip xmlns:a="{A}"><a:clrRepl><a:prstClr val="dkBlue"/></a:clrRepl></a:blip>"#
            )
            .as_bytes(),
        )
        .unwrap();
        let mut image = Arc::new(RasterImage {
            width: 2,
            height: 1,
            pixels: vec![255, 0, 0, 128, 255, 255, 255, 255],
        });
        blip_color_effects_with_theme(&blip, &BTreeMap::new()).apply(&mut image);
        assert_eq!(image.pixels, [0, 0, 139, 128, 0, 0, 139, 255]);
    }

    #[test]
    fn alpha_floor_ceiling_and_replacement_follow_blip_order() {
        for (markup, expected) in [
            ("<a:alphaCeiling/>", [0, 255, 255]),
            ("<a:alphaFloor/>", [0, 0, 255]),
            (
                r#"<a:alphaRepl a="20%"/><a:alphaModFix amt="50000"/>"#,
                [26; 3],
            ),
            (
                r#"<a:alphaModFix amt="50000"/><a:alphaCeiling/><a:alphaFloor/>"#,
                [0, 255, 255],
            ),
            (
                r#"<a:alphaModFix amt="50000"/><a:alphaFloor/><a:alphaCeiling/>"#,
                [0; 3],
            ),
            (r#"<a:alphaRepl a="101%"/>"#, [0, 128, 255]),
        ] {
            let blip = super::super::xml::parse(
                format!(r#"<a:blip xmlns:a="{A}">{markup}</a:blip>"#).as_bytes(),
            )
            .unwrap();
            let mut image = Arc::new(RasterImage {
                width: 3,
                height: 1,
                pixels: [0, 128, 255]
                    .into_iter()
                    .flat_map(|alpha| [12, 34, 56, alpha])
                    .collect(),
            });
            blip_color_effects_with_theme(&blip, &BTreeMap::new()).apply(&mut image);
            let pixels = expected
                .into_iter()
                .flat_map(|alpha| [12, 34, 56, alpha])
                .collect::<Vec<_>>();
            assert_eq!(image.pixels, pixels, "{markup}");
        }
    }
}
