use super::*;
use crate::model::SlidePrintColor;
use unicode_segmentation::UnicodeSegmentation;
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const OPC_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const PRINT_URI: &str = "urn:wxele:presentation-print:1";
const PRINT_NS: &str = "urn:wxele:print-settings:1";
const PRESENTATION: &str = "ppt/presentation.xml";
const GENERATED_TITLE_NAME: &str = "Wxele Title";
const PRES_PROPS_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps";
pub fn read(p: Package) -> Result<Document> {
    let root = p.get("ppt/presentation.xml")?;
    let rels = p.get("ppt/_rels/presentation.xml.rels")?;
    let mut slides = vec![];
    let mut warnings = Vec::new();
    let mut themes = SlideThemeCache::default();
    if let Some(ids) = root.child("sldIdLst") {
        for id in ids.elements() {
            let rel = rels
                .elements()
                .find(|e| e.attr("Id") == id.attr("r:id"))
                .ok_or("スライド参照がありません")?;
            let part = resolve_part(
                "ppt/presentation.xml",
                rel.attr("Target").ok_or("スライド参照先がありません")?,
            )?;
            let slide = p.get(&part)?;
            let unsupported_frames = slide_shapes(&slide)
                .into_iter()
                .filter(|(shape, group)| {
                    shape.local() == "graphicFrame"
                        && !group.hidden
                        && slide_table(shape).is_none()
                        && slide_chart_reference(shape).is_none()
                })
                .count();
            if unsupported_frames != 0 {
                warnings.push(format!(
                    "スライド {}: 表示・印刷に対応していないグラフィックが {unsupported_frames} 件あります。元のデータは保存時に保持します。",
                    slides.len() + 1
                ));
            }
            let (title, body) = slide_text_paragraphs(&slide, &part);
            let (title_underlines, title_emphasis) = direct_slide_emphasis(&title, true);
            let (body_underlines, body_emphasis) = direct_slide_emphasis(&body, false);
            let join = |paragraphs: &[&Element]| {
                paragraphs
                    .iter()
                    .map(|p| paragraph_text(p))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let (mut outline_levels, mut outline_bullets) = (Vec::new(), Vec::new());
            for paragraph in &body {
                let properties = paragraph.child_ns("pPr", A);
                let level = properties
                    .and_then(|p| p.attr("lvl"))
                    .and_then(|level| level.parse::<u8>().ok())
                    .filter(|level| *level <= 4)
                    .unwrap_or(0);
                let bullet = properties
                    .and_then(|p| p.child_ns("buChar", A))
                    .and_then(|bullet| bullet.attr("char"))
                    .and_then(|text| {
                        let mut chars = text.chars();
                        let first = chars.next()?;
                        (chars.next().is_none() && first.len_utf16() == 1).then_some(first)
                    });
                for _ in paragraph_text(paragraph).split('\n') {
                    outline_levels.push(level);
                    outline_bullets.push(bullet);
                }
            }
            if outline_levels.iter().all(|&level| level == 0) {
                outline_levels.clear();
            }
            if outline_bullets.iter().all(Option::is_none) {
                outline_bullets.clear();
            }
            let notes = match speaker_notes(&p, &part) {
                Ok(notes) => notes,
                Err(error) => {
                    warnings.push(format!(
                        "スライド {} の発表者ノート: {error}",
                        slides.len() + 1
                    ));
                    String::new()
                }
            };
            let background = solid_background(&slide);
            let context = themes.get(&p, &part);
            let colors = context.colors(&slide);
            let inherited_background = match context.theme {
                Some(theme) => theme.color(&slide, background.is_some(), &colors),
                None if background.is_none() => {
                    background_node(&slide).and_then(|node| colors.opaque_background_color(node))
                }
                None => None,
            };
            slides.push(Slide {
                background,
                inherited_background,
                hidden: matches!(slide.attr("show"), Some("0" | "false")),
                title: join(&title),
                body: join(&body),
                notes,
                legacy_body_box_starts: Vec::new(),
                legacy_text_font_scales: Vec::new(),
                legacy_text_underlines: [title_underlines, body_underlines],
                legacy_text_emphasis: [title_emphasis, body_emphasis],
                legacy_text_no_wrap: Vec::new(),
                legacy_text_alignment: Vec::new(),
                legacy_text_insets: Vec::new(),
                legacy_text_rotations: Vec::new(),
                legacy_text_bounds: Default::default(),
                legacy_body_line_flows: Vec::new(),
                legacy_outline_levels: outline_levels,
                legacy_outline_bullets: outline_bullets,
                legacy_text_flow: [0; 2],
                legacy_gradient: None,
                legacy_shapes: Vec::new(),
                legacy_ppt_id: None,
                source_part: Some(part),
            });
        }
    }
    let mut d = Document::new(Kind::Presentation);
    d.slide_right_to_left = matches!(root.attr("rtl"), Some("1" | "true"));
    d.slide_first_number = explicit_first_slide_number(&root);
    d.content = Content::Slides(slides);
    d.warnings.extend(warnings);
    let sizes = root
        .elements()
        .filter(|e| e.namespace_uri() == Some(P) && e.local() == "sldSz")
        .collect::<Vec<_>>();
    if sizes.len() > 1 {
        return Err("スライド寸法が重複しています".into());
    }
    if let Some(size) = sizes.first() {
        let coordinate = |name| {
            size.attr(name)
                .ok_or("スライド寸法の幅・高さがありません")?
                .parse::<u32>()
                .map_err(|_| "スライド寸法は整数EMUで指定してください".to_string())
        };
        d.slide_size = crate::slides::SlideSize {
            width: coordinate("cx")?,
            height: coordinate("cy")?,
        }
        .validate()?;
    } else {
        d.warnings
            .push("スライド寸法がないため、標準の16:9寸法で表示します。".into());
    }
    let settings = root
        .child_ns("extLst", P)
        .and_then(|list| {
            list.elements()
                .find(|e| e.namespace_uri() == Some(P) && e.attr("uri") == Some(PRINT_URI))
        })
        .and_then(|ext| ext.child_ns("settings", PRINT_NS));
    d.print.slide_print_fit = false;
    let settings = settings.filter(|settings| match serde_json::from_str(&settings.text()) {
        Ok(print) => {
            d.print = print;
            if !(1..=32767).contains(&d.print.copies) {
                d.print.copies = 1;
                d.warnings
                    .push("スライドの印刷部数が範囲外のため、1部に戻しました。".into());
            }
            true
        }
        Err(error) => {
            d.warnings.push(format!(
                "Wxele のスライド印刷設定を読めないため、標準の印刷設定を使います: {error}"
            ));
            false
        }
    });
    if let Some(part) = related_part(&p, PRESENTATION, "presProps")
        && let Ok(properties) = p.get(&part)
        && properties.local() == "presentationPr"
        && properties.namespace_uri() == Some(P)
    {
        let print = properties.child_ns("prnPr", P);
        d.print.slide_print_frame = matches!(
            print.and_then(|node| node.attr("frameSlides")),
            Some("1" | "true")
        );
        d.print.slide_print_hidden = matches!(
            print.and_then(|node| node.attr("hiddenSlides")),
            Some("1" | "true")
        );
        d.print.slide_print_fit = matches!(
            print.and_then(|node| node.attr("scaleToFitPaper")),
            Some("1" | "true")
        );
        d.print.slide_print_color = read_print_color(print.and_then(|node| node.attr("clrMode")));
        if settings.is_none_or(|settings| settings.attr("nativeHandout") == Some("1"))
            && let Some(handout) = print
                .and_then(|node| node.attr("prnWhat"))
                .map_or(Some(crate::slides::Handout::Single), read_handout)
        {
            d.print.slide_handout = handout;
        }
    }
    d.warnings.push("本文テキストを編集します。既存の画像・図形・アニメーションのパーツは保持しますが、表示・印刷への再現は未対応部分があります。".into());
    d.package = Some(p.into());
    Ok(d)
}

const HANDOUTS: [(crate::slides::Handout, &str); 9] = {
    use crate::slides::Handout::*;
    [
        (Single, "slides"),
        (OnePerPage, "handouts1"),
        (Two, "handouts2"),
        (ThreeWithNotes, "handouts3"),
        (Four, "handouts4"),
        (Six, "handouts6"),
        (Nine, "handouts9"),
        (SpeakerNotes, "notes"),
        (Outline, "outline"),
    ]
};

fn read_handout(value: &str) -> Option<crate::slides::Handout> {
    HANDOUTS
        .iter()
        .find(|(_, name)| *name == value)
        .map(|(handout, _)| *handout)
}

fn read_print_color(value: Option<&str>) -> SlidePrintColor {
    match value {
        Some("gray") => SlidePrintColor::Grayscale,
        Some("bw") => SlidePrintColor::BlackWhite,
        _ => SlidePrintColor::Color,
    }
}

fn write_print_properties(
    package: &mut Package,
    rels: &mut Element,
    settings: &crate::model::PrintSettings,
    show: Option<Element>,
    removed_shows: &std::collections::HashSet<String>,
) -> Result<bool> {
    use crate::slides::Handout::Single;
    let handout = settings.slide_handout;
    let frame = settings.slide_print_frame;
    let hidden = settings.slide_print_hidden;
    let fit = settings.slide_print_fit;
    let color = settings.slide_print_color;
    let (part, mut properties) =
        if let Some(part) = related_part(package, PRESENTATION, "presProps") {
            let Ok(properties) = package.get(&part) else {
                return Ok(false);
            };
            if properties.local() != "presentationPr" || properties.namespace_uri() != Some(P) {
                return Ok(false);
            }
            (part, properties)
        } else {
            if rels
                .elements()
                .any(|link| link.attr("Type") == Some(PRES_PROPS_REL))
            {
                return Ok(false);
            }
            if handout == Single
                && !frame
                && !hidden
                && !fit
                && color == SlidePrintColor::Color
                && show.is_none()
            {
                return Ok(true);
            }
            let name = (1..)
                .map(|i| format!("wxele-presProps{i}.xml"))
                .find(|name| !package.parts.contains_key(&format!("ppt/{name}")))
                .unwrap();
            let part = format!("ppt/{name}");
            let id = (1..)
                .map(|i| format!("rId{i}"))
                .find(|id| !rels.elements().any(|link| link.attr("Id") == Some(id)))
                .unwrap();
            rels.push(
                rels.new_child("Relationship")
                    .with("Id", &id)
                    .with("Type", PRES_PROPS_REL)
                    .with("Target", &name),
            );
            add_type(
                package,
                &format!("/{part}"),
                "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml",
            )?;
            (part, Element::new("p:presentationPr").with("xmlns:p", P))
        };
    let mut show_changed = show.is_some();
    if let Some(show) = show {
        properties.remove_ns("showPr", P);
        let index = properties.children.iter().position(|node| {
            matches!(node, Node::Element(element) if element.namespace_uri() == Some(P) && matches!(element.local(), "clrMru" | "extLst"))
        }).unwrap_or(properties.children.len());
        properties.children.insert(index, Node::Element(show));
    } else if !removed_shows.is_empty()
        && let Some(show) = properties.child_ns_mut("showPr", P)
    {
        let all = show.new_child("sldAll");
        for node in &mut show.children {
            if matches!(node, Node::Element(reference) if reference.namespace_uri() == Some(P)
                && reference.local() == "custShow"
                && reference.attr("id").is_some_and(|id| removed_shows.contains(id)))
            {
                *node = Node::Element(all);
                show_changed = true;
                break;
            }
        }
    }
    let existing = properties.child_ns("prnPr", P);
    let value = existing.and_then(|print| print.attr("prnWhat"));
    let mode = value.and_then(read_handout);
    let update_mode = mode != Some(handout) && (handout != Single || mode.is_some());
    let synchronized = update_mode || value.is_none() || mode.is_some();
    let update_frame = frame
        != matches!(
            existing.and_then(|print| print.attr("frameSlides")),
            Some("1" | "true")
        );
    let update_hidden = hidden
        != matches!(
            existing.and_then(|print| print.attr("hiddenSlides")),
            Some("1" | "true")
        );
    let update_fit = fit
        != matches!(
            existing.and_then(|print| print.attr("scaleToFitPaper")),
            Some("1" | "true")
        );
    let update_color = color != read_print_color(existing.and_then(|print| print.attr("clrMode")));
    if !update_mode && !update_frame && !update_hidden && !update_fit && !update_color {
        if show_changed {
            package.put(&part, &properties);
        }
        return Ok(synchronized);
    }
    let name = HANDOUTS
        .iter()
        .find(|(mode, _)| *mode == handout)
        .unwrap()
        .1;
    if existing.is_none() {
        let print = properties.new_child("prnPr");
        let index = properties.children.iter().position(|node| {
            matches!(node, Node::Element(element) if element.namespace_uri() == Some(P) && matches!(element.local(), "showPr" | "clrMru" | "extLst"))
        }).unwrap_or(properties.children.len());
        properties.children.insert(index, Node::Element(print));
    }
    let print = properties.child_ns_mut("prnPr", P).unwrap();
    if update_mode {
        print.set("prnWhat", name);
    }
    if update_frame {
        print.set("frameSlides", if frame { "1" } else { "0" });
    }
    if update_hidden {
        print.set("hiddenSlides", if hidden { "1" } else { "0" });
    }
    if update_fit {
        print.set("scaleToFitPaper", if fit { "1" } else { "0" });
    }
    if update_color {
        print.set(
            "clrMode",
            match color {
                SlidePrintColor::Color => "clr",
                SlidePrintColor::Grayscale => "gray",
                SlidePrintColor::BlackWhite => "bw",
            },
        );
    }
    package.put(&part, &properties);
    Ok(synchronized)
}

fn background_node(slide: &Element) -> Option<&Element> {
    slide.child_ns("cSld", P)?.child_ns("bg", P)
}

fn solid_background(slide: &Element) -> Option<[u8; 3]> {
    let color = background_node(slide)?
        .child_ns("bgPr", P)?
        .child_ns("solidFill", A)?
        .child_ns("srgbClr", A)?;
    if color.elements().next().is_some() {
        return None;
    }
    super::colors::rgb(color.attr("val")?)
}

fn related_part(package: &Package, source: &str, relationship: &str) -> Option<String> {
    let rels = package.get(&relationship_part(source)).ok()?;
    let kind = format!("{R}/{relationship}");
    let mut matches = rels.elements().filter(|rel| {
        rel.local() == "Relationship"
            && rel.namespace_uri() == Some(OPC_REL)
            && rel.attr("Type") == Some(&kind)
    });
    let rel = matches.next()?;
    if matches.next().is_some() || rel.attr("TargetMode") == Some("External") {
        return None;
    }
    resolve_part(source, rel.attr("Target")?).ok()
}

fn custom_shows(root: &Element) -> impl Iterator<Item = &Element> {
    root.child_ns("custShowLst", P)
        .into_iter()
        .flat_map(Element::elements)
        .filter(|item| item.namespace_uri() == Some(P) && item.local() == "custShow")
}

pub(crate) fn saved_show_names(doc: &Document) -> Vec<String> {
    if let Some(shows) = &doc.legacy_ppt_shows {
        return shows.named.iter().map(|(name, _)| name.clone()).collect();
    }
    doc.package
        .as_deref()
        .and_then(|package| package.get(PRESENTATION).ok())
        .map(|root| {
            custom_shows(&root)
                .filter_map(|item| item.attr("name").map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn has_saved_show_selection(doc: &Document) -> bool {
    if let Some(settings) = &doc.legacy_ppt_shows {
        return settings.selection.is_some();
    }
    doc.package.as_deref().is_some_and(|package| {
        related_part(package, PRESENTATION, "presProps")
            .and_then(|part| package.get(&part).ok())
            .and_then(|properties| {
                properties.child_ns("showPr", P).map(|show| {
                    show.child_ns("sldRg", P).is_some() || show.child_ns("custShow", P).is_some()
                })
            })
            .unwrap_or(false)
    })
}

pub(crate) fn saved_show_order(
    doc: &Document,
    slides: &[Slide],
    name: Option<&str>,
) -> Result<Option<Vec<usize>>> {
    use crate::slides::LegacyPptShowSelection as Selection;
    let requested = name.map(|name| Selection::Named(name.into()));
    if let Some(settings) = &doc.legacy_ppt_shows {
        return Ok(match requested.as_ref().or(settings.selection.as_ref()) {
            Some(Selection::Range(ids)) => Some(
                slides
                    .iter()
                    .enumerate()
                    .filter_map(|(index, slide)| {
                        slide
                            .legacy_ppt_id
                            .filter(|id| ids.contains(id))
                            .map(|_| index)
                    })
                    .collect(),
            ),
            Some(Selection::Named(name)) => {
                let indices: BTreeMap<_, _> = slides
                    .iter()
                    .enumerate()
                    .filter_map(|(index, slide)| Some((slide.legacy_ppt_id?, index)))
                    .collect();
                let (_, ids) = settings
                    .named
                    .iter()
                    .find(|(candidate, _)| candidate.to_lowercase() == name.to_lowercase())
                    .ok_or("保存済みのスライドショーが見つかりません")?;
                Some(
                    ids.iter()
                        .filter_map(|id| indices.get(id).copied())
                        .collect(),
                )
            }
            None => None,
        });
    }
    let Some(package) = doc.package.as_deref() else {
        return if name.is_some() {
            Err("保存済みのスライドショーが見つかりません".into())
        } else {
            Ok(None)
        };
    };
    let properties = if name.is_none() {
        related_part(package, PRESENTATION, "presProps")
            .map(|path| package.get(&path))
            .transpose()?
    } else {
        None
    };
    let show = properties
        .as_ref()
        .and_then(|properties| properties.child_ns("showPr", P));
    if name.is_none() && show.is_none() {
        return Ok(None);
    }
    let root = package.get(PRESENTATION)?;
    let range = show.and_then(|show| show.child_ns("sldRg", P));
    let ids = if let Some(range) = range {
        let first = range
            .attr("st")
            .and_then(|v| v.parse::<usize>().ok())
            .and_then(|v| v.checked_sub(1))
            .ok_or("保存済みの再生範囲が不正です")?;
        let last = range
            .attr("end")
            .and_then(|v| v.parse::<usize>().ok())
            .ok_or("保存済みの再生範囲が不正です")?;
        let ids: Vec<_> = root
            .child_ns("sldIdLst", P)
            .into_iter()
            .flat_map(Element::elements)
            .filter(|entry| entry.namespace_uri() == Some(P) && entry.local() == "sldId")
            .collect();
        ids.get(first..last)
            .filter(|entries| !entries.is_empty())
            .ok_or("保存済みの再生範囲が不正です")?
            .to_vec()
    } else if let Some(definition) = if let Some(name) = name {
        Some(custom_shows(&root).find(|item| {
            item.attr("name")
                .is_some_and(|candidate| candidate.to_lowercase() == name.to_lowercase())
        }))
    } else {
        show.and_then(|show| show.child_ns("custShow", P))
            .map(|selection| {
                let id = selection.attr("id");
                custom_shows(&root).find(|item| id.is_some() && item.attr("id") == id)
            })
    } {
        let definition = definition.ok_or("保存済みのスライドショーが見つかりません")?;
        definition
            .child_ns("sldLst", P)
            .into_iter()
            .flat_map(Element::elements)
            .filter(|entry| entry.namespace_uri() == Some(P) && entry.local() == "sld")
            .collect()
    } else {
        return Ok(None);
    };
    let rels = package.get(&relationship_part(PRESENTATION))?;
    let indices: BTreeMap<_, _> = slides
        .iter()
        .enumerate()
        .filter_map(|(index, slide)| Some((slide.source_part.as_deref()?, index)))
        .collect();
    let mut targets = BTreeMap::new();
    for rel in rels.elements().filter(|rel| {
        rel.namespace_uri() == Some(OPC_REL)
            && rel.attr("Type")
                == Some(concat!(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                    "/slide"
                ))
            && rel.attr("TargetMode") != Some("External")
    }) {
        if let (Some(id), Some(target)) = (rel.attr("Id"), rel.attr("Target")) {
            let part = resolve_part(PRESENTATION, target)?;
            if let Some(&index) = indices.get(part.as_str()) {
                targets.insert(id, index);
            }
        }
    }
    let mut order: Vec<_> = ids
        .into_iter()
        .filter_map(|entry| targets.get(entry.attr("r:id")?).copied())
        .collect();
    if range.is_some() {
        order.sort_unstable();
    }
    Ok(Some(order))
}

pub(super) fn embedded_image_part(rels: &Element, source: &str, fill: &Element) -> Option<String> {
    let id = fill.child_ns("blip", A)?.attr("r:embed")?;
    let rel = rels.elements().find(|rel| {
        rel.namespace_uri() == Some(OPC_REL)
            && rel.local() == "Relationship"
            && rel.attr("Id") == Some(id)
            && rel.attr("Type")
                == Some(concat!(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                    "/image"
                ))
            && rel.attr("TargetMode") != Some("External")
    })?;
    resolve_part(source, rel.attr("Target")?).ok()
}

#[derive(Default)]
pub(crate) struct SlideThemeCache {
    layouts: BTreeMap<String, Option<SlideTheme>>,
    slide_overrides: BTreeMap<String, Option<(String, Element)>>,
    default_text: std::cell::OnceCell<Option<Element>>,
    first_slide_number: std::cell::OnceCell<i32>,
    background_images: BackgroundImageCache,
}

type SlideImageKey = (
    String,
    [i32; 4],
    [bool; 2],
    super::pictures::BlipColorEffects,
);
type SlideRaster = std::sync::Arc<crate::pictures::RasterImage>;
type SlideImages = BTreeMap<SlideImageKey, Option<SlideRaster>>;
type BackgroundImageCache = std::cell::RefCell<SlideImages>;

fn cached_slide_image(
    cache: &mut SlideImages,
    package: &Package,
    target: &str,
    crop: [i32; 4],
    flip: [bool; 2],
    fill: &Element,
    resolve: impl Fn(&Element) -> Option<([f64; 3], f64)>,
) -> Option<SlideRaster> {
    let effects =
        super::pictures::blip_color_effects_with_resolver(fill.child_ns("blip", A)?, resolve);
    let crop = if fill.child_ns("tile", A).is_some() {
        crop.map(|value| value.max(0))
    } else {
        crop
    };
    cache
        .entry((target.to_owned(), crop, flip, effects))
        .or_insert_with_key(|(target, crop, flip, effects)| {
            crate::pictures::decode_with_effects(
                package.parts.get(target)?,
                crop.map(|value| value as f32 / 100_000.),
                *flip,
                |image| effects.apply(image),
            )
            .ok()
        })
        .clone()
}

impl SlideThemeCache {
    fn slide_number(&self, doc: &Document, slide: &Slide) -> Option<String> {
        let index = slide_index(doc, slide)?;
        let first = self
            .first_slide_number
            .get_or_init(|| presentation_first_slide_number(doc));
        Some((i64::from(*first) + index as i64).to_string())
    }

    fn get(&mut self, package: &Package, slide: &str) -> SlideTextContext<'_> {
        let theme = related_part(package, slide, "slideLayout").and_then(|layout| {
            self.layouts
                .entry(layout.clone())
                .or_insert_with(|| SlideTheme::read(package, &layout))
                .as_ref()
        });
        let default_text = self
            .default_text
            .get_or_init(|| {
                package
                    .get("ppt/presentation.xml")
                    .ok()?
                    .child_ns("defaultTextStyle", P)
                    .cloned()
            })
            .as_ref();
        SlideTextContext {
            theme,
            slide_override: self
                .slide_overrides
                .entry(slide.into())
                .or_insert_with(|| {
                    let part = related_part(package, slide, "themeOverride")?;
                    let root = package.get(&part).ok()?;
                    (root.local() == "themeOverride" && root.namespace_uri() == Some(A))
                        .then_some((part, root))
                })
                .as_ref(),
            default_text,
            background_images: &self.background_images,
        }
    }
}

#[derive(Clone, Copy)]
struct SlideTextContext<'a> {
    theme: Option<&'a SlideTheme>,
    slide_override: Option<&'a (String, Element)>,
    default_text: Option<&'a Element>,
    background_images: &'a BackgroundImageCache,
}

impl SlideTextContext<'_> {
    fn colors<'a>(&'a self, slide: &'a Element) -> ThemeColors<'a> {
        let mut colors = self
            .theme
            .map(|theme| theme.colors(slide))
            .unwrap_or_default();
        if let Some((part, root)) = self.slide_override {
            if root.child_ns("fmtScheme", A).is_some() {
                colors.format_part = Some(part);
            }
            colors.slide_override = Some(root);
        }
        colors
    }
}

struct SlideTheme {
    layout: Element,
    layout_part: String,
    master: Option<Element>,
    master_part: Option<String>,
    theme: Option<Element>,
    theme_part: Option<String>,
    theme_override: Option<Element>,
    theme_override_part: Option<String>,
    layout_objects: std::cell::OnceCell<Vec<InheritedSlideObject>>,
    master_objects: std::cell::OnceCell<Vec<InheritedSlideObject>>,
}

impl SlideTheme {
    fn read(package: &Package, layout_part: &str) -> Option<Self> {
        let layout = package.get(layout_part).ok()?;
        if layout.local() != "sldLayout" || layout.namespace_uri() != Some(P) {
            return None;
        }
        let master_part = related_part(package, layout_part, "slideMaster");
        let master = master_part
            .as_ref()
            .and_then(|part| package.get(part).ok())
            .filter(|master| master.local() == "sldMaster" && master.namespace_uri() == Some(P));
        let theme_part = master_part
            .as_ref()
            .and_then(|part| related_part(package, part, "theme"));
        let theme = theme_part
            .as_ref()
            .and_then(|part| package.get(part).ok())
            .filter(|theme| theme.local() == "theme" && theme.namespace_uri() == Some(A));
        let theme_override_part = related_part(package, layout_part, "themeOverride");
        let theme_override = theme_override_part
            .as_ref()
            .and_then(|part| package.get(part).ok())
            .filter(|theme| theme.local() == "themeOverride" && theme.namespace_uri() == Some(A));
        Some(Self {
            layout,
            layout_part: layout_part.into(),
            master,
            master_part,
            theme,
            theme_part,
            theme_override,
            theme_override_part,
            layout_objects: Default::default(),
            master_objects: Default::default(),
        })
    }

    fn inherited_objects(
        &self,
        package: &Package,
        slide: &Element,
        context: SlideTextContext<'_>,
        number: Option<&str>,
    ) -> Vec<InheritedSlideObject> {
        if matches!(slide.attr("showMasterSp"), Some("0" | "false")) {
            return Vec::new();
        }
        let load = |root: &Element, part, colors: &ThemeColors<'_>| {
            let mut shapes = slide_shapes(root);
            shapes.retain(|(shape, group)| {
                !group.hidden
                    && drawing_nonvisual(shape)
                        .and_then(|props| props.child_ns("nvPr", P))
                        .and_then(|props| props.child_ns("ph", P))
                        .is_none()
            });
            let mut drawings = slide_objects(package, part, &shapes, colors)
                .into_iter()
                .peekable();
            let mut charts = slide_charts(package, part, &shapes, colors)
                .into_iter()
                .peekable();
            let table_styles = shapes
                .iter()
                .any(|(shape, _)| slide_table(shape).is_some())
                .then(|| slide_table_styles(package))
                .flatten();
            let mut objects = Vec::new();
            for (order, &(shape, group)) in shapes.iter().enumerate() {
                while drawings.peek().is_some_and(|(index, _)| *index <= order) {
                    objects.push(InheritedSlideObject::Drawing(drawings.next().unwrap().1));
                }
                if charts.peek().is_some_and(|chart| chart.order == order) {
                    objects.push(InheritedSlideObject::Chart(std::sync::Arc::new(
                        charts.next().unwrap(),
                    )));
                }
                let refreshed_shape = number.and_then(|number| {
                    if !contains_slide_number_field(shape) {
                        return None;
                    }
                    let mut refreshed = shape.clone();
                    refresh_slide_number_fields(&mut refreshed, number);
                    Some(refreshed)
                });
                let shape = refreshed_shape.as_ref().unwrap_or(shape);
                if let Some(text) =
                    inherited_shape_text(shape, group, context, colors, package, part)
                {
                    objects.push(InheritedSlideObject::Text(std::sync::Arc::new(text)));
                }
                if slide_table(shape).is_some() {
                    objects.extend(
                        inherited_table_text(
                            shape,
                            group,
                            context,
                            colors,
                            package,
                            part,
                            table_styles.as_ref(),
                        )
                        .into_iter()
                        .map(|text| InheritedSlideObject::Text(std::sync::Arc::new(text))),
                    );
                }
            }
            objects
        };
        let mut objects = Vec::new();
        let mut append = |root: &Element,
                          part,
                          colors: &ThemeColors<'_>,
                          cache: &std::cell::OnceCell<Vec<InheritedSlideObject>>| {
            if number.is_some() && contains_slide_number_field(root) {
                objects.extend(load(root, part, colors));
            } else {
                objects.extend(
                    cache
                        .get_or_init(|| load(root, part, colors))
                        .iter()
                        .cloned(),
                );
            }
        };
        if !matches!(self.layout.attr("showMasterSp"), Some("0" | "false"))
            && let Some((master, part)) = self.master.as_ref().zip(self.master_part.as_deref())
        {
            let colors = ThemeColors {
                theme: self
                    .theme
                    .as_ref()
                    .and_then(|theme| theme.child_ns("themeElements", A)),
                map: master.child_ns("clrMap", P),
                overrides: None,
                slide_override: None,
                format_part: self.theme_part.as_deref(),
            };
            append(master, part, &colors, &self.master_objects);
        }
        append(
            &self.layout,
            &self.layout_part,
            &self.colors(&self.layout),
            &self.layout_objects,
        );
        objects
    }

    fn colors<'a>(&'a self, slide: &'a Element) -> ThemeColors<'a> {
        let master_map = self
            .master
            .as_ref()
            .and_then(|master| master.child_ns("clrMap", P));
        let mut map = master_map;
        for item in [&self.layout, slide] {
            if let Some(override_map) = item.child_ns("clrMapOvr", P) {
                map = override_map
                    .child_ns("overrideClrMapping", A)
                    .or(master_map);
            }
        }
        let theme = self
            .theme
            .as_ref()
            .and_then(|e| e.child_ns("themeElements", A));
        ThemeColors {
            theme,
            map,
            overrides: self.theme_override.as_ref(),
            slide_override: None,
            format_part: self.format_theme_part(),
        }
    }

    fn format_theme_part(&self) -> Option<&str> {
        if self
            .theme_override
            .as_ref()
            .is_some_and(|theme| theme.child_ns("fmtScheme", A).is_some())
        {
            self.theme_override_part.as_deref()
        } else {
            self.theme_part.as_deref()
        }
    }

    fn placeholder_ancestors(&self, shape: &Element) -> [Option<&Element>; 2] {
        let Some(index) = placeholder(shape).and_then(placeholder_index) else {
            return [None, None];
        };
        let layout = find_placeholder(&self.layout, |ph| placeholder_index(ph) == Some(index));
        let master = layout.and_then(|shape| {
            let kind = placeholder(shape)?.attr("type").unwrap_or("obj");
            let master = self.master.as_ref()?;
            find_placeholder(master, |ph| ph.attr("type").unwrap_or("obj") == kind).or_else(|| {
                let fallback = match kind {
                    "ctrTitle" => "title",
                    "subTitle" | "obj" => "body",
                    _ => return None,
                };
                find_placeholder(master, |ph| ph.attr("type") == Some(fallback))
            })
        });
        [layout, master]
    }

    fn color(
        &self,
        slide: &Element,
        editable_background: bool,
        colors: &ThemeColors<'_>,
    ) -> Option<[u8; 3]> {
        let master = self.master.as_ref();
        let background = (!editable_background)
            .then(|| background_node(slide))
            .flatten()
            .or_else(|| background_node(&self.layout))
            .or_else(|| master.and_then(background_node))?;
        colors.opaque_background_color(background)
    }
}

#[derive(Default)]
struct ThemeColors<'a> {
    theme: Option<&'a Element>,
    map: Option<&'a Element>,
    overrides: Option<&'a Element>,
    slide_override: Option<&'a Element>,
    format_part: Option<&'a str>,
}

struct BackgroundPaint<'a> {
    element: &'a Element,
    placeholder: Option<([f64; 3], f64)>,
    theme_reference: bool,
}

impl ThemeColors<'_> {
    fn pattern(
        &self,
        fill: &Element,
        placeholder: Option<([f64; 3], f64)>,
    ) -> Option<crate::pictures::RasterImage> {
        let pixels = super::shapes::pattern_pixels(fill, None, |color| {
            let (rgb, alpha) = self.resolve_alpha(color.elements().next()?, placeholder)?;
            let [r, g, b] = to_rgb(rgb);
            Some([r, g, b, (alpha * 255.).round() as u8])
        })?;
        Some(crate::pictures::RasterImage {
            width: 8,
            height: 8,
            pixels,
        })
    }

    fn background_paint<'a>(&'a self, background: &'a Element) -> Option<BackgroundPaint<'a>> {
        if let Some(props) = background.child_ns("bgPr", P) {
            return Some(BackgroundPaint {
                element: drawing_fill(props)?,
                placeholder: None,
                theme_reference: false,
            });
        }
        let reference = background.child_ns("bgRef", P)?;
        Some(BackgroundPaint {
            element: self.fill_matrix_style(reference)?,
            placeholder: reference
                .elements()
                .next()
                .and_then(|color| self.resolve_alpha(color, None)),
            theme_reference: true,
        })
    }

    fn opaque_background_color(&self, background: &Element) -> Option<[u8; 3]> {
        let paint = self.background_paint(background)?;
        if paint.element.local() != "solidFill" {
            return None;
        }
        let (rgb, alpha) =
            self.resolve_alpha(paint.element.elements().next()?, paint.placeholder)?;
        (alpha == 1.).then(|| to_rgb(rgb))
    }

    fn component(&self, name: &str) -> Option<&Element> {
        self.slide_override
            .and_then(|theme| theme.child_ns(name, A))
            .or_else(|| self.overrides.and_then(|theme| theme.child_ns(name, A)))
            .or_else(|| self.theme?.child_ns(name, A))
    }

    fn matrix_style(&self, list: &str, offset: usize) -> Option<&Element> {
        self.component("fmtScheme")?
            .child_ns(list, A)?
            .elements()
            .filter(|item| item.namespace_uri() == Some(A))
            .nth(offset)
    }

    fn fill_matrix_style(&self, reference: &Element) -> Option<&Element> {
        match reference.attr("idx")?.parse::<usize>().ok()? {
            index @ 1..=999 => self.matrix_style("fillStyleLst", index - 1),
            index @ 1001.. => self.matrix_style("bgFillStyleLst", index - 1001),
            _ => None,
        }
    }

    fn font<'a>(&'a self, name: &'a str, script: Option<&str>) -> Option<&'a str> {
        drawing_theme_font(self.component("fontScheme"), name, script)
    }
    fn resolve(&self, color: &Element, placeholder: Option<[f64; 3]>) -> Option<[f64; 3]> {
        let (rgb, alpha) = self.resolve_alpha(color, placeholder.map(|rgb| (rgb, 1.)))?;
        (alpha == 1.).then_some(rgb)
    }

    fn resolve_alpha(
        &self,
        color: &Element,
        placeholder: Option<([f64; 3], f64)>,
    ) -> Option<([f64; 3], f64)> {
        if color.namespace_uri() != Some(A) {
            return None;
        }
        let source = match color.local() {
            "schemeClr" => {
                let key = color.attr("val")?;
                if key == "phClr" {
                    return super::colors::drawing_transforms(color, placeholder?);
                }
                let key = self.map.and_then(|map| map.attr(key)).unwrap_or(match key {
                    "bg1" => "lt1",
                    "bg2" => "lt2",
                    "tx1" => "dk1",
                    "tx2" => "dk2",
                    _ => key,
                });
                self.component("clrScheme")?
                    .child_ns(key, A)?
                    .elements()
                    .next()?
            }
            _ => color,
        };
        if source.namespace_uri() != Some(A) {
            return None;
        }
        let rgb = super::colors::drawing_rgb(source)?;
        let resolved = super::colors::drawing_transforms(source, (rgb, 1.))?;
        if color.local() == "schemeClr" {
            super::colors::drawing_transforms(color, resolved)
        } else {
            Some(resolved)
        }
    }
}

fn supplemental_font<'a>(fonts: &'a Element, script: &str) -> Option<&'a str> {
    fonts
        .elements()
        .find(|font| {
            font.local() == "font"
                && font.namespace_uri() == Some(A)
                && font.attr("script") == Some(script)
        })?
        .attr("typeface")
        .filter(|face| !face.is_empty())
}

fn to_rgb(color: [f64; 3]) -> [u8; 3] {
    color.map(|value| (value * 255.).round().clamp(0., 255.) as u8)
}

pub(crate) fn check_slide_background(
    doc: &Document,
    slide: &Slide,
    color: Option<[u8; 3]>,
) -> Result<()> {
    if let Some((package, part)) = doc.package.as_deref().zip(slide.source_part.as_deref()) {
        set_background(&mut package.get(part)?, color)?;
    }
    Ok(())
}

fn set_background(slide: &mut Element, color: Option<[u8; 3]>) -> Result<()> {
    let old = solid_background(slide);
    if old == color {
        return Ok(());
    }
    let common = slide
        .child_ns_mut("cSld", P)
        .ok_or("スライドの共通データがありません")?;
    let index = common.children.iter().position(|node| {
        matches!(node, Node::Element(e) if e.local() == "bg" && e.namespace_uri() == Some(P))
    });
    if let Some(index) = index {
        if old.is_none() {
            return Err("テーマ・画像・グラデーションなどの背景は変更できません".into());
        }
        let Node::Element(background) = &mut common.children[index] else {
            unreachable!()
        };
        if let Some([r, g, b]) = color {
            background
                .child_ns_mut("bgPr", P)
                .unwrap()
                .child_ns_mut("solidFill", A)
                .unwrap()
                .child_ns_mut("srgbClr", A)
                .unwrap()
                .set("val", &format!("{r:02X}{g:02X}{b:02X}"));
        } else {
            fn plain(e: &Element) -> bool {
                let known = matches!(
                    (e.namespace_uri(), e.local()),
                    (Some(P), "bg" | "bgPr") | (Some(A), "solidFill" | "srgbClr" | "effectLst")
                );
                known
                    && e.attrs.iter().all(|(name, _)| {
                        name == "xmlns"
                            || name.starts_with("xmlns:")
                            || (e.local() == "srgbClr" && name == "val")
                    })
                    && e.elements().all(plain)
            }
            if !plain(background) {
                return Err("追加設定がある背景は解除できません".into());
            }
            common.children.remove(index);
        }
    } else if let Some(color) = color {
        common
            .children
            .insert(0, Node::Element(rgb_background(color)));
    }
    Ok(())
}

fn rgb_background([r, g, b]: [u8; 3]) -> Element {
    let mut bg = Element::new("p:bg").with("xmlns:p", P).with("xmlns:a", A);
    let mut props = Element::new("p:bgPr");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}")));
    props.push(fill);
    props.push(Element::new("a:effectLst"));
    bg.push(props);
    bg
}

pub(super) fn relationship_part(slide_part: &str) -> String {
    let (directory, name) = slide_part.rsplit_once('/').unwrap_or(("", slide_part));
    let directory = if directory.is_empty() {
        String::new()
    } else {
        format!("{directory}/")
    };
    format!("{directory}_rels/{name}.rels")
}
fn notes_part(package: &Package, slide_part: &str) -> Result<Option<String>> {
    let rels_part = relationship_part(slide_part);
    if !package.parts.contains_key(&rels_part) {
        return Ok(None);
    }
    let rels = package.get(&rels_part)?;
    let mut targets = rels.elements().filter(|rel| {
        rel.namespace_uri() == Some(OPC_REL)
            && rel.local() == "Relationship"
            && rel.attr("Type")
                == Some(concat!(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                    "/notesSlide"
                ))
    });
    let Some(rel) = targets.next() else {
        return Ok(None);
    };
    if targets.next().is_some() || rel.attr("TargetMode") == Some("External") {
        return Err("ノートへの参照が不正です".into());
    }
    resolve_part(
        slide_part,
        rel.attr("Target").ok_or("ノートの参照先がありません")?,
    )
    .map(Some)
}
fn notes_tree(notes: &Element) -> Option<&Element> {
    notes
        .child_ns("cSld", P)
        .and_then(|e| e.child_ns("spTree", P))
}
fn is_notes_body_shape(shape: &Element) -> bool {
    shape.local() == "sp"
        && shape.namespace_uri() == Some(P)
        && shape
            .child_ns("nvSpPr", P)
            .and_then(|e| e.child_ns("nvPr", P))
            .and_then(|e| e.child_ns("ph", P))
            .is_some_and(|e| e.attr("type") == Some("body"))
}
fn speaker_notes(package: &Package, slide_part: &str) -> Result<String> {
    Ok(load_speaker_notes(package, slide_part)?
        .map_or_else(String::new, |(_, notes)| notes_text(&notes)))
}

fn load_speaker_notes(package: &Package, slide_part: &str) -> Result<Option<(String, Element)>> {
    let Some(part) = notes_part(package, slide_part)? else {
        return Ok(None);
    };
    let notes = package.get(&part)?;
    if notes.local() != "notes" || notes.namespace_uri() != Some(P) {
        return Err("ノートの XML が不正です".into());
    }
    Ok(Some((part, notes)))
}

fn notes_text(notes: &Element) -> String {
    notes_paragraphs(notes)
        .into_iter()
        .map(|(_, paragraph)| paragraph_text_with_breaks(paragraph))
        .collect::<Vec<_>>()
        .join("\n")
}

fn notes_paragraphs(notes: &Element) -> Vec<(&Element, &Element)> {
    let mut shapes = Vec::new();
    if let Some(tree) = notes_tree(notes) {
        tree.all("sp", &mut shapes);
    }
    shapes
        .into_iter()
        .filter(|shape| is_notes_body_shape(shape))
        .filter_map(|shape| shape.child_ns("txBody", P))
        .flat_map(|body| {
            body.elements()
                .filter(|e| e.local() == "p" && e.namespace_uri() == Some(A))
                .map(move |paragraph| (body, paragraph))
        })
        .collect()
}

fn paragraph_text_with_breaks(paragraph: &Element) -> String {
    let mut text = String::new();
    for child in paragraph
        .elements()
        .filter(|e| e.namespace_uri() == Some(A))
    {
        if child.local() == "br" {
            text.push('\n');
        } else if let Some(run) = child.child_ns("t", A) {
            text.push_str(&run.text());
        }
    }
    text
}

pub(crate) struct SpeakerNoteLine {
    pub text: String,
    pub spans: Vec<word_runs::Span>,
    pub alignment: Option<cosmic_text::Align>,
    pub format: crate::model::ParagraphFormat,
    pub before: f32,
    pub after: f32,
    pub bullet: Option<SlideBullet>,
    pub paragraph_start: bool,
}

pub(crate) fn speaker_note_lines(
    doc: &Document,
    slide: &Slide,
    style: &Style,
) -> Option<Vec<SpeakerNoteLine>> {
    let package = doc.package.as_deref()?;
    let (part, master_part, mut notes) = notes_for_print(package, slide)?;
    if notes_text(&notes) != slide.notes {
        check_editable_notes(&notes).ok()?;
        // Use the same XML update as Save, on a local copy for print layout.
        patch_speaker_notes(&mut notes, &slide.notes).ok()?;
        if notes_text(&notes) != slide.notes {
            return None;
        }
    }
    if contains_slide_number_field(&notes)
        && let Some(index) = slide_index(doc, slide)
    {
        let first = presentation_first_slide_number(doc);
        refresh_slide_number_fields(&mut notes, &(i64::from(first) + index as i64).to_string());
    }
    let master = master_part.as_ref().and_then(|part| package.get(part).ok());
    let master_body_style = master
        .as_ref()
        .and_then(|root| find_placeholder(root, |ph| ph.attr("type") == Some("body")))
        .and_then(|shape| shape.child_ns("txBody", P))
        .and_then(|body| body.child_ns("lstStyle", A));
    let theme = master_part
        .as_deref()
        .and_then(|part| related_part(package, part, "theme"))
        .and_then(|part| package.get(&part).ok());
    let colors = ThemeColors {
        theme: theme.as_ref(),
        map: master
            .as_ref()
            .and_then(|master| master.child_ns("clrMap", P)),
        slide_override: notes
            .child_ns("clrMapOvr", P)
            .and_then(|map| map.child_ns("overrideClrMapping", A)),
        ..Default::default()
    };
    let mut lines = Vec::new();
    let mut numbers = [None; 9];
    let mut previous_body: Option<&Element> = None;
    let mut images = SlideBulletImages {
        package,
        parts: [part, master_part.clone(), master_part, None],
        decoded: BTreeMap::new(),
        colors: &colors,
    };
    for (body, paragraph) in notes_paragraphs(&notes) {
        let original = paragraph_text_with_breaks(paragraph);
        let properties = slide_paragraph_properties(
            paragraph,
            body.child_ns("lstStyle", A),
            [
                master_body_style,
                None,
                master
                    .as_ref()
                    .and_then(|master| master.child_ns("notesStyle", P)),
                None,
            ],
        );
        if previous_body.is_none_or(|previous| !std::ptr::eq(previous, body)) {
            numbers.fill(None);
        }
        previous_body = Some(body);
        let paragraph_layout =
            resolve_slide_paragraph_layout(properties, &mut numbers, &colors, &mut images);
        let spans = slide_run_spans(
            paragraph,
            properties,
            &original,
            style.clone(),
            &colors,
            None,
            false,
        );
        let mut start = 0;
        let font_size = spans.first().map_or(style.size, |span| span.style.size);
        let gap = |measure: Option<DrawingTextMeasure>| measure.map_or(0., |v| v.points(font_size));
        for text in original.split('\n') {
            let end = start + text.len();
            let spans = spans
                .iter()
                .filter_map(|span| {
                    let left = span.range.start.max(start);
                    let right = span.range.end.min(end);
                    if left >= right {
                        return None;
                    }
                    let mut span = span.clone();
                    span.range = left - start..right - start;
                    Some(span)
                })
                .collect();
            let mut format = paragraph_layout.format.clone();
            if start != 0 {
                format.indent.first_line = 0.;
            }
            lines.push(SpeakerNoteLine {
                text: text.into(),
                spans,
                alignment: paragraph_layout.alignment,
                format,
                before: if start == 0 {
                    gap(paragraph_layout.before)
                } else {
                    0.
                },
                after: if end == original.len() {
                    gap(paragraph_layout.after)
                } else {
                    0.
                },
                bullet: if start == 0 {
                    paragraph_layout.bullet.clone()
                } else {
                    None
                },
                paragraph_start: start == 0,
            });
            start = end + 1;
        }
    }
    Some(lines)
}

pub(crate) struct NotesPageLayout {
    pub size: [f32; 2],
    pub slide: [f32; 4],
    pub body: [f32; 4],
    pub body_anchor: f32,
}

fn notes_size(presentation: &Element) -> Option<crate::slides::SlideSize> {
    let size = presentation.child_ns("notesSz", P)?;
    crate::slides::SlideSize {
        width: size.attr("cx")?.parse().ok()?,
        height: size.attr("cy")?.parse().ok()?,
    }
    .validate()
    .ok()
}

pub(crate) fn notes_page_layout(doc: &Document, slide: &Slide) -> Option<NotesPageLayout> {
    let package = doc.package.as_deref()?;
    let size = notes_size(&package.get(PRESENTATION).ok()?)?
        .points()
        .ok()?;
    let (_, master, notes) = notes_for_print(package, slide)?;
    let master = master.and_then(|part| package.get(&part).ok());
    let shapes = |kind| {
        let matches = |ph: &Element| ph.attr("type") == Some(kind);
        let shape = find_placeholder(&notes, matches)?;
        let inherited = master
            .as_ref()
            .and_then(|master| find_placeholder(master, matches));
        Some((shape, inherited))
    };
    let bounds = |(shape, inherited): (&Element, Option<&Element>)| {
        let transform =
            slide_object_transform(shape).or_else(|| inherited.and_then(slide_object_transform))?;
        if transform.attr("rot").is_some_and(|value| value != "0") {
            return None;
        }
        let [x, y, w, h] = shape_bounds(transform)?.map(|value| value as f32);
        (x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= size[0] && y + h <= size[1])
            .then_some([x, y, w, h])
    };
    let (body_shape, inherited_body) = shapes("body")?;
    let properties = [Some(body_shape), inherited_body]
        .map(|shape| shape?.child_ns("txBody", P)?.child_ns("bodyPr", A));
    let attr = |name| properties.iter().flatten().find_map(|body| body.attr(name));
    let inset = |name, default| text_points(attr(name).unwrap_or(default));
    let left = inset("lIns", "91440")?;
    let top = inset("tIns", "45720")?;
    let right = inset("rIns", "91440")?;
    let bottom = inset("bIns", "45720")?;
    let [x, y, w, h] = bounds((body_shape, inherited_body))?;
    let body = [x + left, y + top, w - left - right, h - top - bottom];
    if body[2] <= 0. || body[3] <= 0. {
        return None;
    }
    let body_anchor = match attr("anchor") {
        Some("ctr") => 0.5,
        Some("b") => 1.,
        _ => 0.,
    };
    Some(NotesPageLayout {
        size,
        slide: bounds(shapes("sldImg")?)?,
        body,
        body_anchor,
    })
}

fn editable_notes(package: &Package, slide_part: &str) -> Result<(String, Element)> {
    let part = notes_part(package, slide_part)?.ok_or("発表者ノートの新規作成には未対応です")?;
    let notes = package.get(&part)?;
    check_editable_notes(&notes)?;
    Ok((part, notes))
}

fn check_editable_notes(notes: &Element) -> Result<()> {
    if notes.local() != "notes" || notes.namespace_uri() != Some(P) {
        return Err("ノートの XML が不正です".into());
    }
    let tree = notes_tree(notes).ok_or("発表者ノートの本文がありません")?;
    let mut shapes = Vec::new();
    tree.all("sp", &mut shapes);
    if shapes
        .iter()
        .filter(|shape| is_notes_body_shape(shape))
        .count()
        != 1
    {
        return Err("複数の本文欄があるか、本文欄がない発表者ノートは編集できません".into());
    }
    let body = tree
        .elements()
        .find(|e| is_notes_body_shape(e))
        .and_then(|e| e.child_ns("txBody", P))
        .ok_or("発表者ノートの本文を編集できません")?;
    let paragraphs = body
        .elements()
        .filter(|e| e.local() == "p" && e.namespace_uri() == Some(A));
    let mut count = 0;
    for paragraph in paragraphs {
        count += 1;
        if paragraph.elements().any(|e| {
            e.namespace_uri() != Some(A) || !matches!(e.local(), "pPr" | "r" | "br" | "endParaRPr")
        }) {
            return Err("フィールドや未対応要素を含むノートは読み取り専用です".into());
        }
    }
    if count == 0 {
        return Err("発表者ノートの本文に段落がありません".into());
    }
    Ok(())
}

pub(crate) fn notes_editable(doc: &Document, slide: &Slide) -> bool {
    !doc.read_only
        && doc
            .package
            .as_deref()
            .zip(slide.source_part.as_deref())
            .is_none_or(|(package, part)| match notes_part(package, part) {
                Ok(None) => true,
                Ok(Some(_)) => editable_notes(package, part).is_ok(),
                Err(_) => false,
            })
}

pub(crate) fn validate_notes_edit(doc: &Document, slide: &Slide, value: &str) -> Result<()> {
    if let Some((package, part)) = doc.package.as_deref().zip(slide.source_part.as_deref())
        && notes_part(package, part)?.is_some()
    {
        let (_, mut notes) = editable_notes(package, part)?;
        patch_speaker_notes(&mut notes, value)?;
    }
    Ok(())
}

fn write_speaker_notes(
    package: &mut Package,
    slide_part: &str,
    slide: &Slide,
    presentation: &Element,
    presentation_rels: &Element,
    slide_number: &str,
) -> Result<()> {
    let value = slide.notes.as_str();
    let (part, mut notes) = match load_speaker_notes(package, slide_part) {
        Ok(Some(notes)) => notes,
        Ok(None) if value.is_empty() => return Ok(()),
        Ok(None) => {
            return create_speaker_notes(package, slide_part, slide, presentation, presentation_rels);
        }
        Err(_) if value.is_empty() => return Ok(()),
        Err(error) => return Err(error),
    };
    let edited = notes_text(&notes) != value;
    if edited {
        check_editable_notes(&notes)?;
        patch_speaker_notes(&mut notes, value)?;
    }
    if refresh_slide_number_fields(&mut notes, slide_number) || edited {
        package.put(&part, &notes);
    }
    Ok(())
}

fn patch_speaker_notes(notes: &mut Element, value: &str) -> Result<()> {
    let body = notes
        .child_ns_mut("cSld", P)
        .and_then(|e| e.child_ns_mut("spTree", P))
        .and_then(|e| e.elements_mut().find(|e| is_notes_body_shape(e)))
        .and_then(|e| e.child_ns_mut("txBody", P))
        .ok_or("発表者ノートの本文がありません")?;
    let count = body
        .elements()
        .filter(|e| e.local() == "p" && e.namespace_uri() == Some(A))
        .count();
    let lines: Vec<_> = value.split('\n').map(String::from).collect();
    let soft_breaks = body
        .elements()
        .filter(|e| e.local() == "p" && e.namespace_uri() == Some(A))
        .flat_map(Element::elements)
        .filter(|e| e.local() == "br" && e.namespace_uri() == Some(A))
        .count();
    if soft_breaks == 0 {
        if lines.len() < count {
            remove_trailing_paragraphs(body, lines.len(), &mut 0)?;
        }
        patch_slide(body, &lines, &mut 0)?;
        if lines.len() > count {
            append_to_last_text_body(body, &lines[count..]);
        }
    } else {
        if lines.len() != count + soft_breaks {
            return Err("段落内改行がある発表者ノートでは行数を変更できません".into());
        }
        let mut lines = lines.iter().map(String::as_str);
        for paragraph in body
            .elements_mut()
            .filter(|e| e.local() == "p" && e.namespace_uri() == Some(A))
        {
            patch_notes_lines(paragraph, &mut lines)?;
        }
    }
    Ok(())
}

fn patch_notes_lines<'a>(
    paragraph: &mut Element,
    lines: &mut impl Iterator<Item = &'a str>,
) -> Result<()> {
    let mut segment = Element::new("a:p").with("xmlns:a", A);
    let mut patch_segment = |segment: &mut Element, output: &mut Vec<Node>| -> Result<()> {
        let text = lines.next().ok_or("発表者ノートの行数が一致しません")?;
        let old = paragraph_text(segment);
        if old != text {
            patch_paragraph(segment, &old, text)?;
        }
        output.append(&mut segment.children);
        Ok(())
    };
    for node in std::mem::take(&mut paragraph.children) {
        if matches!(&node, Node::Element(e) if e.local() == "br" && e.namespace_uri() == Some(A)) {
            patch_segment(&mut segment, &mut paragraph.children)?;
            paragraph.children.push(node);
        } else {
            segment.children.push(node);
        }
    }
    patch_segment(&mut segment, &mut paragraph.children)
}

fn notes_master_for_new_page(
    package: &Package,
    presentation_rels: &Element,
) -> Result<Option<(String, Element)>> {
    if let Some(master) = presentation_rels
        .elements()
        .find(|rel| rel.attr("Type") == Some(&format!("{R}/notesMaster")))
    {
        if master.attr("TargetMode") == Some("External") {
            return Err("ノートマスターの参照が不正です".into());
        }
        let target = resolve_part(
            "ppt/presentation.xml",
            master
                .attr("Target")
                .ok_or("ノートマスターの参照先がありません")?,
        )?;
        let root = package.get(&target)?;
        if root.local() != "notesMaster" || root.namespace_uri() != Some(P) {
            return Err("ノートマスターの XML が不正です".into());
        }
        Ok(Some((target, root)))
    } else {
        Ok(None)
    }
}

fn new_speaker_notes_xml(slide: &Slide, presentation: &Element, master: Option<&Element>) -> Element {
    let size = notes_size(presentation).unwrap_or(crate::slides::SlideSize {
        width: 6_858_000,
        height: 9_144_000,
    });
    let inherited_shape = |kind| {
        master.and_then(|root| {
            find_placeholder(root, |ph| ph.attr("type") == Some(kind))
                .filter(|shape| slide_object_transform(shape).is_some())
        })
    };
    let make_placeholder = |id, text, kind, inherited: Option<&Element>| {
        let mut shape = shape(id, text, false, size);
        let properties = shape.child_mut("nvSpPr").unwrap();
        properties
            .child_mut("cNvSpPr")
            .unwrap()
            .remove_attribute("txBox");
        let mut ph = Element::new("p:ph").with("type", kind);
        if let Some(idx) = inherited
            .and_then(placeholder)
            .and_then(|ph| ph.attr("idx"))
        {
            ph.set("idx", idx);
        } else if kind == "body" && inherited.is_none() {
            ph.set("idx", "1");
        }
        properties.child_mut("nvPr").unwrap().push(ph);
        if inherited.is_some() {
            shape.child_mut("spPr").unwrap().remove("xfrm");
        }
        if kind == "body" && (master.is_some() || slide.legacy_ppt_id.is_some()) {
            for paragraph in shape.child_mut("txBody").unwrap().elements_mut() {
                if let Some(properties) = paragraph
                    .child_mut("r")
                    .and_then(|run| run.child_mut("rPr"))
                {
                    if master.is_some() {
                        properties.remove_attribute("sz");
                    } else {
                        // Match the plain-text note size used to print the original PPT.
                        let size = crate::slides::SPEAKER_NOTES_FALLBACK_POINTS * 100;
                        properties.set("sz", &size.to_string());
                        properties.remove_attribute("lang");
                    }
                }
            }
        }
        shape
    };
    let mut tree = empty_shape_tree();
    if let Some(inherited) = inherited_shape("sldImg") {
        let mut image = make_placeholder(2, "", "sldImg", Some(inherited));
        image.remove("txBody");
        tree.push(image);
    }
    tree.push(make_placeholder(3, &slide.notes, "body", inherited_shape("body")));
    let mut common = Element::new("p:cSld");
    common.push(tree);
    let mut notes = Element::new("p:notes")
        .with("xmlns:p", P)
        .with("xmlns:a", A);
    notes.push(common);
    notes
}

fn notes_for_print(
    package: &Package,
    slide: &Slide,
) -> Option<(Option<String>, Option<String>, Element)> {
    let slide_part = slide.source_part.as_deref()?;
    if let Some(part) = notes_part(package, slide_part).ok()? {
        let notes = package.get(&part).ok()?;
        let master = related_part(package, &part, "notesMaster");
        return Some((Some(part), master, notes));
    }
    let presentation = package.get(PRESENTATION).ok()?;
    let rels = package.get(&relationship_part(PRESENTATION)).ok()?;
    let master = notes_master_for_new_page(package, &rels).ok()?;
    if slide.notes.is_empty() && master.is_none() {
        return None;
    }
    let notes = new_speaker_notes_xml(
        slide,
        &presentation,
        master.as_ref().map(|(_, root)| root),
    );
    // The writer builds prefixed elements. Resolve namespace bindings as
    // Package::get does when the same XML is read from a saved file.
    let notes = super::xml::parse(&notes.bytes()).ok()?;
    Some((None, master.map(|(part, _)| part), notes))
}

fn create_speaker_notes(
    package: &mut Package,
    slide_part: &str,
    slide: &Slide,
    presentation: &Element,
    presentation_rels: &Element,
) -> Result<()> {
    let part = (1..)
        .map(|i| format!("ppt/notesSlides/wxele-notes{i}.xml"))
        .find(|part| {
            !package.parts.contains_key(part)
                && !package.parts.contains_key(&relationship_part(part))
        })
        .unwrap();
    let rels_part = relationship_part(slide_part);
    let new_rels = || Element::new("Relationships").with("xmlns", OPC_REL);
    let mut slide_rels = if package.parts.contains_key(&rels_part) {
        package.get(&rels_part)?
    } else {
        new_rels()
    };
    let add_rel = |rels: &mut Element, kind: &str, part: &str| {
        let id = (1..)
            .map(|i| format!("rId{i}"))
            .find(|id| !rels.elements().any(|e| e.attr("Id") == Some(id)))
            .unwrap();
        rels.push(
            rels.new_child("Relationship")
                .with("Id", &id)
                .with("Type", &format!("{R}/{kind}"))
                .with("Target", &format!("/{part}")),
        );
    };
    let mut notes_rels = new_rels();
    add_rel(&mut notes_rels, "slide", slide_part);
    let master = notes_master_for_new_page(package, presentation_rels)?;
    if let Some((target, _)) = &master {
        add_rel(&mut notes_rels, "notesMaster", target);
    }
    let notes = new_speaker_notes_xml(slide, presentation, master.as_ref().map(|(_, root)| root));
    add_rel(&mut slide_rels, "notesSlide", &part);
    package.put(&rels_part, &slide_rels);
    package.put(&relationship_part(&part), &notes_rels);
    package.put(&part, &notes);
    add_type(
        package,
        &format!("/{part}"),
        "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml",
    )
}
fn legacy_export_frame_id(node: &Element) -> Option<u32> {
    if node.namespace_uri() != Some(P) || node.local() != "sp" {
        return None;
    }
    let properties = node.child_ns("nvSpPr", P)?.child_ns("cNvPr", P)?;
    let id = properties.attr("id")?.parse::<u32>().ok()?;
    let expected_name = if id == 2 { GENERATED_TITLE_NAME } else { "Body" };
    (id >= 2 && properties.attr("name") == Some(expected_name)).then_some(id)
}

fn legacy_export_frames(root: &Element) -> impl Iterator<Item = (&Element, u32)> {
    root.child_ns("cSld", P)
        .and_then(|slide| slide.child_ns("spTree", P))
        .into_iter()
        .flat_map(Element::elements)
        .filter_map(|node| Some((node, legacy_export_frame_id(node)?)))
}

fn legacy_export_frame_coordinates(shape: &Element) -> Option<[&str; 4]> {
    let transform = shape.child_ns("spPr", P)?.child_ns("xfrm", A)?;
    let offset = transform.child_ns("off", A)?;
    let extent = transform.child_ns("ext", A)?;
    Some([
        offset.attr("x")?,
        offset.attr("y")?,
        extent.attr("cx")?,
        extent.attr("cy")?,
    ])
}

fn legacy_export_autofit(properties: Option<&Element>) -> Option<(&Element, u32)> {
    let properties = properties?;
    let mut choices = properties.elements().filter(|element| {
        element.namespace_uri() == Some(A)
            && matches!(element.local(), "noAutofit" | "normAutofit" | "spAutoFit")
    });
    let fit = choices.next()?;
    if choices.next().is_some() || !fit.children.is_empty() {
        return None;
    }
    if fit.local() == "noAutofit" && fit.attrs.is_empty() {
        return Some((fit, 1_000_000));
    }
    if fit.local() != "normAutofit" {
        return None;
    }
    let scale = match fit.attr("fontScale") {
        Some(value) => super::colors::drawing_percentage(value)?,
        None => 1.,
    };
    if !(0.01..=1.).contains(&scale)
        || fit.attrs.iter().any(|(name, value)| {
            name != "fontScale"
                && (name != "lnSpcReduction"
                    || super::colors::drawing_percentage(value) != Some(0.))
        })
    {
        return None;
    }
    Some((fit, (scale * 1_000_000.).round() as u32))
}

fn legacy_export_rotation(node: &Element) -> i32 {
    node.child_ns("spPr", P)
        .and_then(|properties| properties.child_ns("xfrm", A))
        .and_then(|transform| transform.attr("rot"))
        .and_then(|value| value.parse::<i32>().ok())
        .map_or(0, |angle| {
            let angle = i64::from(angle.rem_euclid(21_600_000));
            ((angle * 65_536 + 30_000) / 60_000) as i32
        })
}

fn legacy_export_anchor(
    node: &Element,
    size: crate::slides::SlideSize,
    id: u32,
    rotation: i32,
) -> Option<[i32; 4]> {
    let [Ok(x), Ok(y), Ok(w), Ok(h)] =
        legacy_export_frame_coordinates(node)?.map(str::parse::<i64>)
    else {
        return None;
    };
    let defaults = crate::slides::default_text_bounds(
        f64::from(size.width),
        f64::from(size.height),
        id == 2,
    )
    .map(|value| value.round() as i64);
    if (rotation == 0 && id <= 3 && [x, y, w, h] == defaults) || w <= 0 || h <= 0 {
        return None;
    }
    // The OfficeArt anchor swaps its axes around the frame center in the
    // steep rotation quadrants. The same transform converts it back.
    let [x, y, w, h] = crate::model::legacy_rotated_anchor(
        [x, y, w, h].map(|value| value as f64),
        (f64::from(rotation) / 65_536.) as f32,
    );
    let [left, top, right, bottom] = [x, y, x + w, y + h].map(|value| {
        let units = (value / 1587.5).round();
        (f64::from(i16::MIN)..=f64::from(i16::MAX))
            .contains(&units)
            .then_some(units as i32)
    });
    let (left, top, right, bottom) = (left?, top?, right?, bottom?);
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

/// Project the generated slide text frames into native PPT master units.
pub(super) fn project_legacy_export_frames(
    slide: &mut Slide,
    root: &Element,
    size: crate::slides::SlideSize,
) {
    let mut anchors = vec![None];
    let mut rotations = vec![0];
    let mut flows = vec![0];
    let mut insets = vec![[None; 4]];
    let mut alignments = vec![0];
    let mut no_wrap = vec![false];
    let mut font_scales = vec![1_000_000];
    let mut starts = Vec::new();
    let mut source_body = Vec::new();
    for (node, id) in legacy_export_frames(root) {
        let angle = legacy_export_rotation(node);
        let anchor = legacy_export_anchor(node, size, id, angle);
        let text_body = node.child_ns("txBody", P);
        let properties = text_body.and_then(|body| body.child_ns("bodyPr", A));
        let flow = match properties.and_then(|properties| properties.attr("vert")) {
            Some("vert") => 1,
            Some("vert270") => 2,
            _ => 0,
        };
        let margins = ["lIns", "tIns", "rIns", "bIns"].map(|name| {
            properties?.attr(name)?.parse::<i32>().ok()
        });
        let alignment = match properties.and_then(|properties| properties.attr("anchor")) {
            Some("ctr") => 1,
            Some("b") => 2,
            _ => 0,
        } + if properties
            .and_then(|properties| properties.attr("anchorCtr"))
            .is_some_and(|value| matches!(value, "1" | "true"))
        {
            3
        } else {
            0
        };
        let unwrapped = properties.and_then(|properties| properties.attr("wrap")) == Some("none");
        let scale = legacy_export_autofit(properties).map_or(1_000_000, |(_, scale)| scale);
        if id == 2 {
            anchors[0] = anchor;
            rotations[0] = angle;
            flows[0] = flow;
            insets[0] = margins;
            alignments[0] = alignment;
            no_wrap[0] = unwrapped;
            font_scales[0] = scale;
            continue;
        }
        let paragraphs = text_body
            .into_iter()
            .flat_map(Element::elements)
            .filter(|element| element.local() == "p" && element.namespace_uri() == Some(A))
            .map(paragraph_text)
            .collect::<Vec<_>>();
        if id >= 4 {
            starts.push(anchors.len() - 1);
        }
        let lines = paragraphs.iter().map(|text| text.split('\n').count()).sum();
        anchors.extend(std::iter::repeat_n(anchor, lines));
        rotations.extend(std::iter::repeat_n(angle, lines));
        flows.extend(std::iter::repeat_n(flow, lines));
        insets.extend(std::iter::repeat_n(margins, lines));
        alignments.extend(std::iter::repeat_n(alignment, lines));
        no_wrap.extend(std::iter::repeat_n(unwrapped, lines));
        font_scales.extend(std::iter::repeat_n(scale, lines));
        source_body.extend(paragraphs);
    }
    if anchors.iter().all(Option::is_none) {
        anchors.clear();
    }
    slide.legacy_text_flow = [flows[0], flows.get(1).copied().unwrap_or(0)];
    if !starts.is_empty() {
        let mut layout = Slide {
            body: source_body.join("\n"),
            legacy_body_line_flows: flows[1..].to_vec(),
            legacy_text_bounds: anchors,
            legacy_text_rotations: rotations,
            legacy_text_insets: insets,
            legacy_text_alignment: alignments,
            legacy_text_no_wrap: no_wrap,
            legacy_text_font_scales: font_scales,
            legacy_body_box_starts: starts,
            ..slide.clone()
        };
        if layout.body != slide.body {
            layout.set_body(slide.body.clone());
        }
        slide.legacy_text_bounds = layout.legacy_text_bounds;
        slide.legacy_text_rotations = layout.legacy_text_rotations;
        slide.legacy_text_insets = layout.legacy_text_insets;
        slide.legacy_text_alignment = layout.legacy_text_alignment;
        slide.legacy_text_no_wrap = layout.legacy_text_no_wrap;
        slide.legacy_text_font_scales = layout.legacy_text_font_scales;
        slide.legacy_body_box_starts = layout.legacy_body_box_starts;
        slide.legacy_body_line_flows = layout.legacy_body_line_flows;
        if let Some(&first) = slide.legacy_body_line_flows.first() {
            slide.legacy_text_flow[1] =
                if slide.legacy_body_line_flows.iter().all(|&flow| flow == first) {
                    first
                } else {
                    0
                };
        }
    } else {
        let title = anchors.first().copied().flatten();
        let body = anchors.get(1).copied().flatten();
        slide.legacy_text_bounds = if title.is_some() || body.is_some() {
            std::iter::once(title)
                .chain(std::iter::repeat_n(body, slide.body.split('\n').count()))
                .collect()
        } else {
            Vec::new()
        };
        slide.legacy_text_rotations = std::iter::once(rotations[0])
            .chain(std::iter::repeat_n(
                rotations.get(1).copied().unwrap_or(0),
                slide.body.split('\n').count(),
            ))
            .collect();
        slide.legacy_text_insets = std::iter::once(insets[0])
            .chain(std::iter::repeat_n(
                insets.get(1).copied().unwrap_or_default(),
                slide.body.split('\n').count(),
            ))
            .collect();
        slide.legacy_text_alignment = std::iter::once(alignments[0])
            .chain(std::iter::repeat_n(
                alignments.get(1).copied().unwrap_or(0),
                slide.body.split('\n').count(),
            ))
            .collect();
        slide.legacy_text_no_wrap = std::iter::once(no_wrap[0])
            .chain(std::iter::repeat_n(
                no_wrap.get(1).copied().unwrap_or(false),
                slide.body.split('\n').count(),
            ))
            .collect();
        slide.legacy_text_font_scales = std::iter::once(font_scales[0])
            .chain(std::iter::repeat_n(
                font_scales.get(1).copied().unwrap_or(1_000_000),
                slide.body.split('\n').count(),
            ))
            .collect();
    }
    if slide.legacy_text_rotations.iter().all(|&angle| angle == 0) {
        slide.legacy_text_rotations.clear();
    }
    if slide.legacy_text_insets.iter().flatten().all(Option::is_none) {
        slide.legacy_text_insets.clear();
    }
    if slide.legacy_text_alignment.iter().all(|&alignment| alignment == 0) {
        slide.legacy_text_alignment.clear();
    }
    if !slide.legacy_text_no_wrap.contains(&true) {
        slide.legacy_text_no_wrap.clear();
    }
    if slide.legacy_text_font_scales.iter().all(|&scale| scale == 1_000_000) {
        slide.legacy_text_font_scales.clear();
    }
}

/// Restore equivalent frame properties and supported autofit settings for the
/// package comparison. The native writer verifies the projected result.
pub(super) fn restore_legacy_export_frame_properties(
    canonical: &mut Element,
    source: &Element,
    size: crate::slides::SlideSize,
) {
    let Some(tree) = canonical
        .child_ns_mut("cSld", P)
        .and_then(|slide| slide.child_ns_mut("spTree", P))
    else {
        return;
    };
    for (shape, id) in legacy_export_frames(source) {
        let Some(canonical_shape) = tree
            .elements_mut()
            .find(|shape| legacy_export_frame_id(shape) == Some(id))
        else {
            continue;
        };
        let source_properties = shape
            .child_ns("txBody", P)
            .and_then(|body| body.child_ns("bodyPr", A));
        if let Some(source_properties) = source_properties
            && let Some(properties) = canonical_shape
                .child_ns_mut("txBody", P)
                .and_then(|body| body.child_ns_mut("bodyPr", A))
        {
            for (name, value) in &source_properties.attrs {
                if matches!(
                    (name.as_str(), properties.attr(name), value.as_str()),
                    ("vert", None, "horz")
                        | ("anchor", None, "t")
                        | ("wrap", None, "square")
                        | ("anchorCtr", None, "0" | "false")
                        | ("anchorCtr", Some("1"), "true")
                ) {
                    properties.set(name, value);
                }
            }
            if let Some((fit, _)) = legacy_export_autofit(Some(source_properties)) {
                properties.push(fit.clone());
            }
        }
        let angle = legacy_export_rotation(shape);
        if legacy_export_anchor(shape, size, id, angle).is_none() {
            continue;
        }
        let coordinates = legacy_export_frame_coordinates(shape);
        let transform = canonical_shape
            .child_ns_mut("spPr", P)
            .and_then(|properties| properties.child_ns_mut("xfrm", A));
        if let (Some([x, y, width, height]), Some(transform)) = (coordinates, transform) {
            let rotation = shape
                .child_ns("spPr", P)
                .and_then(|properties| properties.child_ns("xfrm", A))
                .and_then(|source_transform| source_transform.attr("rot"));
            if let Some(rotation) = rotation.filter(|_| angle != 0) {
                transform.set("rot", rotation);
            }
            if let Some(offset) = transform.child_ns_mut("off", A) {
                offset.set("x", x);
                offset.set("y", y);
            }
            if let Some(extent) = transform.child_ns_mut("ext", A) {
                extent.set("cx", width);
                extent.set("cy", height);
            }
        }
    }
}

fn shape(id: u32, text: &str, title: bool, size: crate::slides::SlideSize) -> Element {
    let [offset_x, y, width, height] =
        crate::slides::default_text_bounds(f64::from(size.width), f64::from(size.height), title)
            .map(|value| value.round() as u32);
    let mut sp = Element::new("p:sp").with("xmlns:p", P).with("xmlns:a", A);
    let mut nv = Element::new("p:nvSpPr");
    nv.push(
        Element::new("p:cNvPr")
            .with("id", &id.to_string())
            .with("name", if title { GENERATED_TITLE_NAME } else { "Body" }),
    );
    nv.push(Element::new("p:cNvSpPr").with("txBox", "1"));
    nv.push(Element::new("p:nvPr"));
    sp.push(nv);
    let mut props = Element::new("p:spPr");
    let mut x = Element::new("a:xfrm");
    x.push(
        Element::new("a:off")
            .with("x", &offset_x.to_string())
            .with("y", &y.to_string()),
    );
    x.push(
        Element::new("a:ext")
            .with("cx", &width.to_string())
            .with("cy", &height.to_string()),
    );
    props.push(x);
    let mut geom = Element::new("a:prstGeom").with("prst", "rect");
    geom.push(Element::new("a:avLst"));
    props.push(geom);
    props.push(Element::new("a:noFill"));
    sp.push(props);
    let mut body = Element::new("p:txBody");
    body.push(Element::new("a:bodyPr").with("wrap", "square"));
    body.push(Element::new("a:lstStyle"));
    for line in text.split('\n') {
        body.push(text_paragraph(line, title))
    }
    sp.push(body);
    sp
}
fn text_paragraph(line: &str, title: bool) -> Element {
    let mut p = Element::new("a:p").with("xmlns:a", A);
    let mut r = Element::new("a:r");
    let mut pr = Element::new("a:rPr")
        .with("lang", "ja-JP")
        .with("sz", if title { "3200" } else { "2000" });
    if title {
        pr.set("b", "1")
    }
    r.push(pr);
    r.push(Element::value("a:t", line));
    p.push(r);
    p
}

fn slide_style_ranges<T: Clone>(
    ranges: &[(std::ops::Range<usize>, T)],
    line: &str,
    start: usize,
    boundaries: &mut Vec<usize>,
) -> Vec<(std::ops::Range<usize>, T)> {
    let end = start + line.len();
    let first = ranges.partition_point(|(range, _)| range.end <= start);
    ranges[first..]
        .iter()
        .take_while(|(range, _)| range.start < end)
        .filter_map(|(range, value)| {
            let from = range.start.max(start) - start;
            let to = range.end.min(end) - start;
            if from < to && line.is_char_boundary(from) && line.is_char_boundary(to) {
                boundaries.extend([from, to]);
                Some((from..to, value.clone()))
            } else {
                None
            }
        })
        .collect()
}

fn apply_legacy_emphasis(
    shape: &mut Element,
    text: &str,
    underlines: &[std::ops::Range<usize>],
    emphasis: &crate::model::LegacySlideEmphasis,
    mut offset: usize,
) {
    if underlines.is_empty() && emphasis.is_empty() {
        return;
    }
    let styles = [
        (underlines, "u", "sng"),
        (emphasis.bold.as_slice(), "b", "1"),
        (emphasis.regular.as_slice(), "b", "0"),
        (emphasis.italic.as_slice(), "i", "1"),
    ];
    let body = shape.child_mut("txBody").unwrap();
    for (paragraph, line) in body
        .elements_mut()
        .filter(|e| e.local() == "p")
        .zip(text.split('\n'))
    {
        let start = offset;
        let end = start + line.len();
        offset = end + 1;
        let mut boundaries = vec![0, line.len()];
        let active = styles.map(|(ranges, _, _)| {
            let first = ranges.partition_point(|range| range.end <= start);
            ranges[first..]
                .iter()
                .take_while(|range| range.start < end)
                .filter_map(|range| {
                    let from = range.start.max(start) - start;
                    let to = range.end.min(end) - start;
                    if from < to && line.is_char_boundary(from) && line.is_char_boundary(to) {
                        boundaries.extend([from, to]);
                        Some(from..to)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        });
        let sizes = slide_style_ranges(&emphasis.font_sizes, line, start, &mut boundaries);
        let colors = slide_style_ranges(&emphasis.text_colors, line, start, &mut boundaries);
        let baselines = slide_style_ranges(&emphasis.baseline_shifts, line, start, &mut boundaries);
        let fonts = emphasis
            .typefaces
            .each_ref()
            .map(|faces| slide_style_ranges(faces, line, start, &mut boundaries));
        if boundaries.len() == 2 {
            continue;
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        let original = paragraph.child("r").unwrap().clone();
        paragraph.remove("r");
        for segment in boundaries.windows(2) {
            let [from, to] = [segment[0], segment[1]];
            let mut run = original.clone();
            let properties = run.child_mut("rPr").unwrap();
            for (ranges, (_, name, value)) in active.iter().zip(styles) {
                let first = ranges.partition_point(|range| range.end <= from);
                if ranges.get(first).is_some_and(|range| range.contains(&from)) {
                    properties.set(name, value);
                }
            }
            let size = sizes.partition_point(|(range, _)| range.end <= from);
            if let Some((_, value)) = sizes.get(size).filter(|(range, _)| range.contains(&from)) {
                properties.set("sz", &value.to_string());
            }
            let baseline = baselines.partition_point(|(range, _)| range.end <= from);
            if let Some((_, value)) = baselines
                .get(baseline)
                .filter(|(range, _)| range.contains(&from))
            {
                properties.set("baseline", &value.to_string());
            }
            let color = colors.partition_point(|(range, _)| range.end <= from);
            if let Some((_, [r, g, b])) =
                colors.get(color).filter(|(range, _)| range.contains(&from))
            {
                let mut fill = Element::new("a:solidFill");
                fill.push(Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}")));
                properties.push(fill);
            }
            for (faces, tag) in fonts.iter().zip(["a:latin", "a:ea"]) {
                let index = faces.partition_point(|(range, _)| range.end <= from);
                if let Some((_, font)) = faces.get(index).filter(|(range, _)| range.contains(&from))
                {
                    properties.push(Element::new(tag).with("typeface", font));
                }
            }
            run.child_mut("t").unwrap().children = vec![Node::Text(line[from..to].into())];
            paragraph.push(run);
        }
    }
}
#[test]
fn unsupported_graphic_frames_report_the_slide_and_skip_hidden_frames() {
    let document = Document::new(Kind::Presentation);
    let mut package = write(&document).unwrap();
    let loaded = read(package.clone()).unwrap();
    let Content::Slides(slides) = &loaded.content else {
        unreachable!()
    };
    let part = slides[0].source_part.as_deref().unwrap();
    let mut slide = package.get(part).unwrap();
    let tree = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap();
    for (id, hidden) in [("99", "0"), ("100", "1")] {
        let mut frame = Element::new("p:graphicFrame");
        let mut properties = Element::new("p:nvGraphicFramePr");
        properties.push(
            Element::new("p:cNvPr")
                .with("id", id)
                .with("hidden", hidden),
        );
        frame.push(properties);
        let mut graphic = Element::new("a:graphic");
        graphic.push(Element::new("a:graphicData").with("uri", "urn:example:diagram"));
        frame.push(graphic);
        tree.push(frame);
    }
    package.put(part, &slide);
    let loaded = read(package).unwrap();
    assert!(loaded.warnings.iter().any(|warning| {
        warning.starts_with("スライド 1:") && warning.contains("グラフィックが 1 件")
    }));
}

#[test]
fn scaled_legacy_blank_paragraph_retains_its_font_size() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "Title".into();
    slides[0].body = "Before\n\nAfter".into();
    slides[0].legacy_body_line_flows = vec![0; 3];
    slides[0].legacy_body_box_starts = vec![0];
    slides[0].legacy_text_font_scales = vec![1_000_000, 3_000_000, 3_000_000, 3_000_000];
    let converted = read(write(&doc).unwrap()).unwrap();
    let Content::Slides(slides) = &converted.content else {
        unreachable!()
    };
    let text = slide_text(&converted, &slides[0], &mut Default::default());
    assert_eq!(slides[0].body, "Before\n\nAfter");
    assert_eq!(text.spans[2][0].style.size, 60.);
    let mut package = write(&converted).unwrap();
    let part = slides[0].source_part.as_deref().unwrap();
    let mut root = package.get(part).unwrap();
    let tree = root.child_mut("cSld").unwrap().child_mut("spTree").unwrap();
    let body = tree
        .elements_mut()
        .filter(|element| element.local() == "sp")
        .nth(1)
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    let blank = body
        .elements_mut()
        .filter(|element| is_text_paragraph(element))
        .nth(1)
        .unwrap();
    blank.remove_ns("endParaRPr", A);
    package.put(part, &root);
    let reopened = read(package).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    let text = slide_text(&reopened, &slides[0], &mut Default::default());
    assert_eq!(text.spans[2][0].style.size, 60.);
}

#[test]
fn edited_body_preview_keeps_the_saved_text_box() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "タイトル".into();
    slides[0].body = "本文".into();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].body.push_str("\n\n追記");
    let Content::Slides(slides) = &doc.content else {
        unreachable!()
    };
    let preview = slide_text(&doc, &slides[0], &mut Default::default());
    let saved = read(write(&doc).unwrap()).unwrap();
    let Content::Slides(slides) = &saved.content else {
        unreachable!()
    };
    let rendered = slide_text(&saved, &slides[0], &mut Default::default());
    assert_eq!(preview.boxes.len(), 2);
    assert_eq!(preview.boxes[1].lines, 1..4);
    assert_eq!(preview.boxes[1].lines, rendered.boxes[1].lines);
    assert_eq!(preview.boxes[1].bounds, rendered.boxes[1].bounds);
    assert_eq!(
        preview.spans[3][0].style.size,
        rendered.spans[3][0].style.size
    );
}

#[test]
fn deleting_a_trailing_text_box_keeps_its_shape() {
    let doc = Document::new(Kind::Presentation);
    let mut package = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let tree = root.child_mut("cSld").unwrap().child_mut("spTree").unwrap();
    tree.push(shape(9, "削除する本文", false, doc.slide_size));
    package.put(part, &root);
    let mut doc = read(package).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].body.clear();
    let saved = write(&doc).unwrap();
    let root = saved.get(part).unwrap();
    let tree = root.child("cSld").unwrap().child("spTree").unwrap();
    let trailing = tree
        .elements()
        .find(|shape| {
            shape
                .child("nvSpPr")
                .and_then(|p| p.child("cNvPr"))
                .and_then(|p| p.attr("id"))
                == Some("9")
        })
        .unwrap();
    assert!(trailing.child("spPr").unwrap().child("xfrm").is_some());
    assert!(trailing.child("txBody").is_none());
    let reopened = read(saved).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    assert!(slides[0].body.is_empty());
}

#[test]
fn multiline_title_can_be_added_after_existing_nontext_shapes() {
    let doc = Document::new(Kind::Presentation);
    let mut package = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let tree = root.child_mut("cSld").unwrap().child_mut("spTree").unwrap();
    tree.remove_ns("sp", P);
    let mut decoration = shape(9, "", false, doc.slide_size);
    decoration.remove("txBody");
    tree.push(decoration);
    package.put(part, &root);
    let mut doc = read(package).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "日本語\n\nタイトル".into();
    slides[0].body = "本文".into();
    let Content::Slides(slides) = &doc.content else {
        unreachable!()
    };
    let preview = slide_text(&doc, &slides[0], &mut Default::default());
    assert_eq!(preview.boxes[0].lines, 0..3);
    let saved = write(&doc).unwrap();
    let root = saved.get(part).unwrap();
    let tree = root.child("cSld").unwrap().child("spTree").unwrap();
    let ids: Vec<_> = tree
        .elements()
        .filter_map(|element| element.child("nvSpPr")?.child("cNvPr")?.attr("id"))
        .collect();
    assert_eq!(ids, ["9", "10", "11"]);
    let reopened = read(saved).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(slides[0].title, "日本語\n\nタイトル");
    assert_eq!(slides[0].body, "本文");
}

#[test]
fn slide_number_fields_follow_presentation_order_and_start_number() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "9".into();
    slides[0].body = "印刷テスト".into();
    slides.push(slides[0].clone());
    let mut package = write(&doc).unwrap();
    let mut main = package.get(PRESENTATION).unwrap();
    main.set("firstSlideNum", "9");
    package.put(PRESENTATION, &main);
    for index in 1..=2 {
        let part = format!("ppt/slides/wxele-slide{index}.xml");
        let mut root = package.get(&part).unwrap();
        let paragraph = root
            .child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .child_ns_mut("sp", P)
            .unwrap()
            .child_ns_mut("txBody", P)
            .unwrap()
            .child_ns_mut("p", A)
            .unwrap();
        let run = paragraph.child_ns_mut("r", A).unwrap();
        let mut field = run.new_child("fld");
        field.set("type", "slidenum");
        field.set("id", "{19AC5400-753B-4737-ACED-B513C9D161C2}");
        field.children = std::mem::take(&mut run.children);
        *run = field;
        package.put(&part, &root);
    }
    let mut doc = read(package).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides.swap(0, 1);
    let Content::Slides(slides) = &doc.content else {
        unreachable!()
    };
    let mut themes = SlideThemeCache::default();
    assert_eq!(
        slides[0].source_part.as_deref(),
        Some("ppt/slides/wxele-slide2.xml")
    );
    let text = slide_text(&doc, &slides[1], &mut themes);
    assert_eq!(text.paragraphs.first().map(String::as_str), Some("10"));
    assert_eq!(slides[1].title, "9");
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages[0].label, "スライド 9");
    assert_eq!(pages[1].label, "スライド 10");
    let printed_number: String = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(printed_number, "10印刷テスト");

    let saved = write(&doc).unwrap();
    let reopened = read(saved.clone()).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(slides[0].title, "9");
    assert_eq!(slides[1].title, "10");
    let part = slides[1].source_part.as_deref().unwrap();
    let root = saved.get(part).unwrap();
    let mut fields = Vec::new();
    root.all("fld", &mut fields);
    let field = fields
        .into_iter()
        .find(|field| is_slide_number_field(field))
        .unwrap();
    assert_eq!(
        field.attr("id"),
        Some("{19AC5400-753B-4737-ACED-B513C9D161C2}")
    );
    assert!(field.child_ns("rPr", A).is_some());
    assert_eq!(field.child_ns("t", A).unwrap().text(), "10");
    assert_eq!(
        write(&reopened).unwrap().get(part).unwrap().bytes(),
        root.bytes()
    );

    doc.print.slide_handout = crate::slides::Handout::Outline;
    let outline = crate::layout::print_pages_for(
        &doc,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Workbook,
    )
    .unwrap();
    let headings: Vec<_> = outline
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            crate::layout::Draw::OutlineHeading { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(headings, ["9. 9", "10. 10"]);
}

#[test]
fn inherited_slide_numbers_are_resolved_for_each_slide() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides.push(slides[0].clone());
    let mut package = write(&doc).unwrap();
    for (part, label) in [
        ("ppt/slideMasters/wxeleBlankMaster.xml", "M"),
        ("ppt/slideLayouts/wxeleBlankLayout.xml", "L"),
    ] {
        let mut root = package.get(part).unwrap();
        let mut text_box = shape(2, label, false, doc.slide_size);
        let mut field = Element::new("a:fld")
            .with("type", "slidenum")
            .with("id", "{19AC5400-753B-4737-ACED-B513C9D161C2}");
        field.push(Element::value("a:t", "99"));
        text_box
            .child_mut("txBody")
            .unwrap()
            .child_mut("p")
            .unwrap()
            .push(field);
        root.child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .push(text_box);
        package.put(part, &root);
    }
    let doc = read(package).unwrap();
    let Content::Slides(slides) = &doc.content else {
        unreachable!()
    };
    let mut themes = SlideThemeCache::default();
    for (slide, expected) in slides.iter().zip([["M1", "L1"], ["M2", "L2"]]) {
        let text = slide_text(&doc, slide, &mut themes);
        let inherited: Vec<_> = text
            .inherited_objects
            .iter()
            .filter_map(|object| match object {
                InheritedSlideObject::Text(text) => Some(text.paragraphs.join("\n")),
                _ => None,
            })
            .collect();
        assert_eq!(inherited, expected);
    }
}

#[test]
fn ordinary_text_box_named_title_keeps_following_lines_in_body() {
    let doc = Document::new(Kind::Presentation);
    let mut package = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let tree = root.child_mut("cSld").unwrap().child_mut("spTree").unwrap();
    tree.remove_ns("sp", P);
    let mut text_box = shape(2, "先頭\n続き", true, doc.slide_size);
    text_box
        .child_mut("nvSpPr")
        .unwrap()
        .child_mut("cNvPr")
        .unwrap()
        .set("name", "Title");
    tree.push(text_box);
    let mut rels = package.get("ppt/_rels/presentation.xml.rels").unwrap();
    let relationship = rels
        .elements_mut()
        .find(|element| element.attr("Target") == Some("slides/wxele-slide1.xml"))
        .unwrap();
    relationship.set("Target", "slides/slide1.xml");
    package.put("ppt/_rels/presentation.xml.rels", &rels);
    package.put("ppt/slides/slide1.xml", &root);
    let external = read(package.clone()).unwrap();
    let Content::Slides(slides) = &external.content else {
        unreachable!()
    };
    assert_eq!(slides[0].title, "先頭");
    assert_eq!(slides[0].body, "続き");
    let original = write(&doc)
        .unwrap()
        .get("ppt/_rels/presentation.xml.rels")
        .unwrap();
    package.put("ppt/_rels/presentation.xml.rels", &original);
    package.put(part, &root);
    let reopened = read(package).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(slides[0].title, "先頭\n続き");
    assert!(slides[0].body.is_empty());
}

fn blank_slide(slide: &Slide, size: crate::slides::SlideSize, generated_legacy: bool) -> Element {
    let mut e = Element::new("p:sld")
        .with("xmlns:p", P)
        .with("xmlns:a", A)
        .with("xmlns:r", R);
    let mut common = Element::new("p:cSld");
    if let Some(color) = slide.background.or(slide.inherited_background) {
        common.push(rgb_background(color));
    } else if let Some(gradient) = &slide.legacy_gradient {
        let fill = legacy_gradient_xml(gradient);
        let mut bg = Element::new("p:bg");
        let mut properties = Element::new("p:bgPr");
        properties.push(fill);
        properties.push(Element::new("a:effectLst"));
        bg.push(properties);
        common.push(bg);
    }
    let mut tree = empty_shape_tree();
    let mut shape_indices = std::collections::HashMap::new();
    for (index, object) in slide.legacy_shapes.iter().enumerate() {
        if object.legacy_id != 0 {
            shape_indices
                .entry(object.legacy_id)
                .and_modify(|index| *index = None)
                .or_insert(Some(index));
        }
    }
    for (index, object) in slide.legacy_shapes.iter().enumerate() {
        let connections = object.connections.each_ref().map(|connection| {
            let connection = connection.as_ref()?;
            let target_index = (*shape_indices.get(&connection.shape_id)?)?;
            let target = &slide.legacy_shapes[target_index];
            // These presets share the legacy top, left, bottom, right site order.
            let valid_site = if let Some(sites) = &target.connection_sites {
                (connection.site as usize) < sites.len()
            } else {
                target.outline.is_none()
                    && matches!(target.preset(), "rect" | "roundRect" | "diamond")
                    && connection.site < 4
            };
            valid_site.then_some((target_index + 4, connection.site))
        });
        tree.push(legacy_shape(index + 4, object, connections));
    }
    let text_shape = |id, text: &str, title, flow| {
        let mut text_shape = shape(id, text, title, size);
        if let Some(direction) = match flow {
            1 => Some("vert"),
            2 => Some("vert270"),
            _ => None,
        } {
            text_shape
                .child_mut("txBody")
                .unwrap()
                .child_mut("bodyPr")
                .unwrap()
                .set("vert", direction);
        }
        text_shape
    };
    let set_bounds = |shape: &mut Element, anchor: [i32; 4], angle: i32| {
        let [x, y, width, height] = crate::model::legacy_rotated_anchor(
            anchor.map(f64::from),
            (f64::from(angle) / 65_536.) as f32,
        )
        .map(|value| (value * 1587.5).round() as i64);
        let transform = shape.child_mut("spPr").unwrap().child_mut("xfrm").unwrap();
        let offset = transform.child_mut("off").unwrap();
        offset.set("x", &x.to_string());
        offset.set("y", &y.to_string());
        let extent = transform.child_mut("ext").unwrap();
        extent.set("cx", &width.to_string());
        extent.set("cy", &height.to_string());
    };
    // Native PPT rounds the four frame edges to master units. Only restore
    // the finer layout for matching default frames from our native writer.
    let default_anchor = |anchor, angle, title| {
        generated_legacy
            && angle == 0
            && anchor
                == crate::slides::legacy_default_text_anchor(
                    (size.width * 2 + 1587) / 3175,
                    (size.height * 2 + 1587) / 3175,
                    title,
                )
    };
    let mut title = text_shape(2, &slide.title, true, slide.legacy_text_flow[0]);
    apply_legacy_emphasis(
        &mut title,
        &slide.title,
        &slide.legacy_text_underlines[0],
        &slide.legacy_text_emphasis[0],
        0,
    );
    let rotation = |index| {
        slide
            .legacy_text_rotations
            .get(index)
            .copied()
            .unwrap_or_default()
    };
    let insets = |index: usize| {
        slide
            .legacy_text_insets
            .get(index)
            .copied()
            .unwrap_or_default()
    };
    let alignment = |index: usize| {
        slide
            .legacy_text_alignment
            .get(index)
            .copied()
            .unwrap_or_default()
    };
    let no_wrap = |index: usize| {
        slide
            .legacy_text_no_wrap
            .get(index)
            .copied()
            .unwrap_or_default()
    };
    let font_scale = |index: usize| {
        slide
            .legacy_text_font_scales
            .get(index)
            .copied()
            .unwrap_or(1_000_000)
    };
    let set_insets = |shape: &mut Element, index| {
        let properties = shape
            .child_mut("txBody")
            .unwrap()
            .child_mut("bodyPr")
            .unwrap();
        for (name, value) in ["lIns", "tIns", "rIns", "bIns"]
            .into_iter()
            .zip(insets(index))
        {
            if let Some(value) = value {
                properties.set(name, &value.to_string());
            }
        }
        let anchor = alignment(index);
        match anchor {
            1 | 4 => properties.set("anchor", "ctr"),
            2 | 5 => properties.set("anchor", "b"),
            _ => {}
        }
        if (3..=5).contains(&anchor) {
            properties.set("anchorCtr", "1");
        }
        if no_wrap(index) {
            properties.set("wrap", "none");
        }
        let scale = font_scale(index);
        if scale != 1_000_000 {
            let default_size = if index == 0 { 3200 } else { 2000 };
            let scaled =
                |size: u64| ((u64::from(scale) * size + 500_000) / 1_000_000).clamp(100, 400_000);
            for paragraph in shape
                .child_mut("txBody")
                .unwrap()
                .elements_mut()
                .filter(|node| node.local() == "p")
            {
                for properties in paragraph
                    .elements_mut()
                    .filter(|node| node.local() == "r")
                    .filter_map(|run| run.child_mut("rPr"))
                {
                    let size = properties
                        .attr("sz")
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(default_size);
                    properties.set("sz", &scaled(size).to_string());
                }
                paragraph.push(
                    Element::new("a:endParaRPr").with("sz", &scaled(default_size).to_string()),
                );
            }
        }
    };
    set_insets(&mut title, 0);
    let set_rotation = |shape: &mut Element, angle: i32| {
        if angle != 0 {
            let units = (f64::from(angle) * (60_000. / 65_536.)).round() as i64;
            shape
                .child_mut("spPr")
                .unwrap()
                .child_mut("xfrm")
                .unwrap()
                .set("rot", &units.rem_euclid(21_600_000).to_string());
        }
    };
    set_rotation(&mut title, rotation(0));
    if let Some(&Some(anchor)) = slide.legacy_text_bounds.first()
        && !default_anchor(anchor, rotation(0), true)
    {
        set_bounds(&mut title, anchor, rotation(0));
    }
    tree.push(title);
    let lines: Vec<_> = slide.body.split('\n').collect();
    let line_offsets: Vec<_> = lines
        .iter()
        .scan(0, |offset, line| {
            let start = *offset;
            *offset += line.len() + 1;
            Some(start)
        })
        .collect();
    let body_shape = |id, text: &str, flow, start: usize| {
        let mut body = text_shape(id, text, false, flow);
        apply_legacy_emphasis(
            &mut body,
            text,
            &slide.legacy_text_underlines[1],
            &slide.legacy_text_emphasis[1],
            line_offsets[start],
        );
        if !slide.legacy_outline_levels.is_empty() || !slide.legacy_outline_bullets.is_empty() {
            for (index, paragraph) in body
                .child_mut("txBody")
                .unwrap()
                .elements_mut()
                .filter(|element| element.local() == "p")
                .enumerate()
            {
                let index = start + index;
                let level = slide.legacy_outline_levels.get(index).copied().unwrap_or(0);
                let bullet = slide.legacy_outline_bullets.get(index).copied().flatten();
                let mut properties = Element::new("a:pPr");
                if (1..=4).contains(&level) {
                    properties.set("lvl", &level.to_string());
                }
                if let Some(bullet) = bullet {
                    properties.push(Element::new("a:buChar").with("char", &bullet.to_string()));
                }
                if level != 0 || bullet.is_some() {
                    paragraph.children.insert(0, Node::Element(properties));
                }
            }
        }
        body
    };
    if slide.legacy_body_line_flows.len() == lines.len() {
        let mut start = 0;
        let mut id = slide.legacy_shapes.len() as u32 + 4;
        let bounds = |index| slide.legacy_text_bounds.get(index + 1).copied().flatten();
        while start < lines.len() {
            let flow = slide.legacy_body_line_flows[start];
            let anchor = bounds(start);
            let mut end = start + 1;
            while end < lines.len()
                && slide.legacy_body_line_flows[end] == flow
                && bounds(end) == anchor
                && rotation(end + 1) == rotation(start + 1)
                && insets(end + 1) == insets(start + 1)
                && alignment(end + 1) == alignment(start + 1)
                && no_wrap(end + 1) == no_wrap(start + 1)
                && font_scale(end + 1) == font_scale(start + 1)
                && slide.legacy_body_box_starts.binary_search(&end).is_err()
            {
                end += 1;
            }
            let mut body = body_shape(id, &lines[start..end].join("\n"), flow, start);
            set_rotation(&mut body, rotation(start + 1));
            set_insets(&mut body, start + 1);
            if let Some(anchor) = anchor {
                if start != 0
                    || end != lines.len()
                    || !default_anchor(anchor, rotation(start + 1), false)
                {
                    set_bounds(&mut body, anchor, rotation(start + 1));
                }
            } else {
                let transform = body.child_mut("spPr").unwrap().child_mut("xfrm").unwrap();
                let y: u64 = transform
                    .child("off")
                    .unwrap()
                    .attr("y")
                    .unwrap()
                    .parse()
                    .unwrap();
                let height: u64 = transform
                    .child("ext")
                    .unwrap()
                    .attr("cy")
                    .unwrap()
                    .parse()
                    .unwrap();
                let top = height * start as u64 / lines.len() as u64;
                let bottom = height * end as u64 / lines.len() as u64;
                transform
                    .child_mut("off")
                    .unwrap()
                    .set("y", &(y + top).to_string());
                transform
                    .child_mut("ext")
                    .unwrap()
                    .set("cy", &(bottom - top).to_string());
            }
            tree.push(body);
            start = end;
            id += 1;
        }
    } else {
        let mut body = body_shape(3, &slide.body, slide.legacy_text_flow[1], 0);
        set_rotation(&mut body, rotation(1));
        set_insets(&mut body, 1);
        if let Some(&Some(anchor)) = slide.legacy_text_bounds.get(1)
            && !default_anchor(anchor, rotation(1), false)
        {
            set_bounds(&mut body, anchor, rotation(1));
        }
        tree.push(body);
    }
    common.push(tree);
    e.push(common);
    let mut map = Element::new("p:clrMapOvr");
    map.push(Element::new("a:masterClrMapping"));
    e.push(map);
    e
}

fn legacy_shape(
    id: usize,
    shape: &LegacySlideShape,
    connections: [Option<(usize, u32)>; 2],
) -> Element {
    let bounds = shape.unrotated_bounds();
    let emu = bounds.map(|n| (n * 1587.5).round() as i64);
    let [x, y, w, h] = emu.map(|n| n.to_string());
    let (element_name, nonvisual_name, shape_properties_name) = if shape.is_connector() {
        ("p:cxnSp", "p:nvCxnSpPr", "p:cNvCxnSpPr")
    } else {
        ("p:sp", "p:nvSpPr", "p:cNvSpPr")
    };
    let mut element = Element::new(element_name);
    let mut nv = Element::new(nonvisual_name);
    let mut nonvisual = Element::new("p:cNvPr")
        .with("id", &id.to_string())
        .with("name", shape.preset());
    if shape.hidden {
        nonvisual.set("hidden", "1");
    }
    nv.push(nonvisual);
    let mut drawing_properties = Element::new(shape_properties_name);
    if shape.is_connector() {
        for (connection, name) in connections.into_iter().zip(["a:stCxn", "a:endCxn"]) {
            if let Some((target, site)) = connection {
                drawing_properties.push(
                    Element::new(name)
                        .with("id", &target.to_string())
                        .with("idx", &site.to_string()),
                );
            }
        }
    }
    nv.push(drawing_properties);
    nv.push(Element::new("p:nvPr"));
    element.push(nv);
    let mut properties = Element::new("p:spPr");
    let mut transform = Element::new("a:xfrm");
    for (flipped, attribute) in shape.flip.into_iter().zip(["flipH", "flipV"]) {
        if flipped {
            transform.set(attribute, "1");
        }
    }
    if shape.rotation != 0. {
        transform.set(
            "rot",
            &((shape.rotation * 60_000.).round() as i32).to_string(),
        );
    }
    transform.push(Element::new("a:off").with("x", &x).with("y", &y));
    transform.push(Element::new("a:ext").with("cx", &w).with("cy", &h));
    properties.push(transform);
    let mut geometry = if shape.paths.is_empty() {
        shape.geometry()
    } else {
        ShapeGeometry::Custom(Vec::new())
    };
    if shape
        .connection_sites
        .as_ref()
        .is_some_and(|sites| !sites.is_empty())
        && matches!(geometry, ShapeGeometry::Preset(_))
        && let Ok(path) =
            crate::shapes::geometry_for_size(&geometry, bounds[2] as f32, bounds[3] as f32)
    {
        geometry = ShapeGeometry::Custom(path);
    }
    let mut geometry = super::shapes::geometry_xml(&geometry);
    if !shape.paths.is_empty()
        && let Some(list) = geometry.child_mut("pathLst")
    {
        list.children.clear();
        for path in &shape.paths {
            list.push(super::shapes::path_xml(
                &path.commands,
                path.fill,
                path.stroke,
                path.shading,
            ));
        }
    }
    if let Some(sites) = geometry.child_mut("cxnLst") {
        for site in shape.connection_sites.iter().flatten() {
            let angle = ((site.angle * 60_000.).round() as u32 % 21_600_000).to_string();
            let [x, y] = [0, 1].map(|axis| {
                ((f64::from(site.position[axis]) * emu[axis + 2] as f64).round() as i64).to_string()
            });
            let mut node = Element::new("a:cxn").with("ang", &angle);
            node.push(Element::new("a:pos").with("x", &x).with("y", &y));
            sites.push(node);
        }
    }
    properties.push(geometry);
    properties.push(if let Some(gradient) = &shape.gradient {
        legacy_gradient_xml(gradient).with(
            "rotWithShape",
            if gradient.center.is_some() { "1" } else { "0" },
        )
    } else {
        legacy_shape_fill(shape.color.map(|[r, g, b]| [r, g, b, shape.opacity]))
    });
    let mut line = Element::new("a:ln");
    if let Some(stroke) = &shape.stroke {
        line.set("w", &((stroke.width * 12_700.).round() as u32).to_string());
        line.push(legacy_shape_fill(Some(stroke.color)));
        if !stroke.dash.is_empty() {
            let mut dash = Element::new("a:custDash");
            for pair in stroke.dash.chunks_exact(2) {
                let percentage =
                    |value: f32| ((value / stroke.width * 100_000.).round() as u32).to_string();
                dash.push(
                    Element::new("a:ds")
                        .with("d", &percentage(pair[0]))
                        .with("sp", &percentage(pair[1])),
                );
            }
            line.push(dash);
        }
        super::shapes::write_stroke_style(&mut line, stroke.style);
        for (marker, name) in shape.line_ends.iter().zip(["a:headEnd", "a:tailEnd"]) {
            if let Some(marker) = marker {
                line.push(
                    Element::new(name)
                        .with("type", &marker.kind)
                        .with("w", &marker.width)
                        .with("len", &marker.length),
                );
            }
        }
    } else {
        line.push(Element::new("a:noFill"));
    }
    properties.push(line);
    element.push(properties);
    element
}

fn legacy_gradient_xml(gradient: &SlideBackgroundGradient) -> Element {
    let mut fill = Element::new("a:gradFill");
    let mut stops = Element::new("a:gsLst");
    for index in 0..gradient.stops.len() {
        let (position, [r, g, b, alpha]) = if gradient.center.is_some() {
            let (position, color) = gradient.stops[gradient.stops.len() - 1 - index];
            (100_000 - position, color)
        } else {
            gradient.stops[index]
        };
        let mut stop = Element::new("a:gs").with("pos", &position.to_string());
        let mut color = Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}"));
        if alpha != 255 {
            color.push(
                Element::new("a:alpha")
                    .with("val", &(u32::from(alpha) * 100_000 / 255).to_string()),
            );
        }
        stop.push(color);
        stops.push(stop);
    }
    fill.push(stops);
    if let Some([x, y]) = gradient.center {
        let left = (x * 100_000.).round() as u32;
        let top = (y * 100_000.).round() as u32;
        let mut path = Element::new("a:path").with("path", "circle");
        path.push(
            Element::new("a:fillToRect")
                .with("l", &left.to_string())
                .with("t", &top.to_string())
                .with("r", &(100_000 - left).to_string())
                .with("b", &(100_000 - top).to_string()),
        );
        fill.push(path);
    } else {
        fill.push(
            Element::new("a:lin")
                .with(
                    "ang",
                    &((gradient.angle * 60_000.).round() as u32 % 21_600_000).to_string(),
                )
                .with("scaled", if gradient.scaled { "1" } else { "0" }),
        );
    }
    fill
}

fn legacy_shape_fill(color: Option<[u8; 4]>) -> Element {
    let Some([r, g, b, alpha]) = color else {
        return Element::new("a:noFill");
    };
    let mut fill = Element::new("a:solidFill");
    let mut color = Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}"));
    if alpha != 255 {
        color.push(
            Element::new("a:alpha").with("val", &(u32::from(alpha) * 100_000 / 255).to_string()),
        );
    }
    fill.push(color);
    fill
}
fn empty_shape_tree() -> Element {
    let mut tree = Element::new("p:spTree");
    let mut nv = Element::new("p:nvGrpSpPr");
    nv.push(Element::new("p:cNvPr").with("id", "1").with("name", ""));
    nv.push(Element::new("p:cNvGrpSpPr"));
    nv.push(Element::new("p:nvPr"));
    tree.push(nv);
    tree.push(Element::new("p:grpSpPr"));
    tree
}
fn is_text_paragraph(element: &Element) -> bool {
    element.local() == "p" && element.namespace_uri() == Some(A)
}

fn slide_text_paragraphs<'a>(
    root: &'a Element,
    part: &str,
) -> (Vec<&'a Element>, Vec<&'a Element>) {
    let mut paragraphs = Vec::new();
    root.all("p", &mut paragraphs);
    paragraphs.retain(|p| is_text_paragraph(p));
    let title_count = title_body_path(root, part).map_or(1, |path| {
        let body = path.iter().fold(root, |element, &index| {
            let Node::Element(child) = &element.children[index] else {
                unreachable!()
            };
            child
        });
        body.elements().filter(|p| is_text_paragraph(p)).count()
    });
    let body = paragraphs.split_off(title_count.min(paragraphs.len()));
    (paragraphs, body)
}

pub(crate) type OutlineParagraph = (String, usize, Option<SlideBullet>);

pub(crate) fn outline_text(
    doc: &Document,
    slide: &Slide,
    themes: &mut SlideThemeCache,
) -> Option<(String, Vec<OutlineParagraph>)> {
    let (package, part) = doc.package.as_deref().zip(slide.source_part.as_deref())?;
    let mut root = package.get(part).ok()?;
    let (title, body) = slide_text_paragraphs(&root, part);
    let read_text = |paragraphs: &[&Element]| {
        paragraphs
            .iter()
            .map(|p| paragraph_text(p))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let body = if read_text(&title) == slide.title && read_text(&body) == slide.body {
        body
    } else {
        edit_slide_text(&mut root, slide, doc.slide_size, part).ok()?;
        slide_text_paragraphs(&root, part).1
    };
    if read_text(&body) != slide.body {
        return None;
    }
    let refreshed = themes
        .slide_number(doc, slide)
        .is_some_and(|number| refresh_slide_number_fields(&mut root, &number));
    let (title, body) = slide_text_paragraphs(&root, part);
    let mut hidden_paragraphs = std::collections::HashSet::new();
    visit_slide_paragraphs(&root, false, &mut |paragraph, hidden| {
        if hidden {
            hidden_paragraphs.insert(std::ptr::from_ref(paragraph));
        }
    });
    let visible = |paragraph: &&Element| !hidden_paragraphs.contains(&std::ptr::from_ref(*paragraph));
    let title: Vec<_> = title.into_iter().filter(visible).collect();
    let context = themes.get(package, part);
    let colors = context.colors(&root);
    let mut images = SlideBulletImages::for_slide(package, part, &colors);
    let mut bullets = std::collections::HashMap::new();
    for (shape, _) in slide_shapes(&root) {
        let Some(text) = shape.child_ns("txBody", P) else {
            continue;
        };
        let list = text.child_ns("lstStyle", A);
        let ancestors = context
            .theme
            .map_or([None, None], |theme| theme.placeholder_ancestors(shape));
        let inherited = inherited_list_styles(shape, ancestors, context);
        let mut numbers = [None; 9];
        for paragraph in text.elements().filter(|p| is_text_paragraph(p)) {
            let layout = slide_paragraph_layout(
                paragraph,
                list,
                inherited,
                &mut numbers,
                &colors,
                &mut images,
            );
            if let Some(bullet) = layout.bullet {
                bullets.insert(std::ptr::from_ref(paragraph), bullet);
            }
        }
    }
    let mut paragraphs: Vec<_> = body
        .into_iter()
        .filter(visible)
        .map(|p| {
            (
                if p.child_ns("br", A).is_some() {
                    paragraph_text_with_breaks(p)
                } else {
                    paragraph_text(p)
                },
                slide_paragraph_level(p.child_ns("pPr", A)),
                bullets.remove(&std::ptr::from_ref(p)),
            )
        })
        .collect();
    if !refreshed
        && hidden_paragraphs.is_empty()
        && !paragraphs
            .iter()
            .any(|(text, level, bullet)| text.contains('\n') || *level > 0 || bullet.is_some())
    {
        return None;
    }
    paragraphs.truncate(
        paragraphs
            .iter()
            .rposition(|(text, _, bullet)| !text.trim().is_empty() || bullet.is_some())
            .map_or(0, |index| index + 1),
    );
    Some((read_text(&title), paragraphs))
}

fn title_body_path(root: &Element, part: &str) -> Option<Vec<usize>> {
    fn first_paragraph(element: &Element, path: &mut Vec<usize>) -> bool {
        for (index, node) in element.children.iter().enumerate() {
            let Node::Element(child) = node else { continue };
            path.push(index);
            if is_text_paragraph(child) || first_paragraph(child, path) {
                return true;
            }
            path.pop();
        }
        false
    }

    let mut path = Vec::new();
    if !first_paragraph(root, &mut path) {
        return None;
    }
    path.pop();
    let (&body_index, shape_path) = path.split_last()?;
    let shape = shape_path.iter().fold(root, |element, &index| {
        let Node::Element(child) = &element.children[index] else {
            unreachable!()
        };
        child
    });
    let Node::Element(body) = &shape.children[body_index] else {
        unreachable!()
    };
    if shape.local() != "sp"
        || shape.namespace_uri() != Some(P)
        || body.local() != "txBody"
        || body.namespace_uri() != Some(P)
    {
        return None;
    }
    let generated_title = shape.child_ns("nvSpPr", P).is_some_and(|properties| {
        let identity = properties.child_ns("cNvPr", P);
        let name = identity.and_then(|node| node.attr("name"));
        let text_box = properties
            .child_ns("cNvSpPr", P)
            .and_then(|shape| shape.attr("txBox"));
        text_box == Some("1")
            && (name == Some(GENERATED_TITLE_NAME)
                || (name == Some("Title")
                    && identity.and_then(|node| node.attr("id")) == Some("2")
                    && part
                        .strip_prefix("ppt/slides/wxele-slide")
                        .and_then(|name| name.strip_suffix(".xml"))
                        .is_some_and(|index| index.parse::<u32>().is_ok())))
    });
    let title_placeholder = placeholder(shape).and_then(|ph| ph.attr("type"));
    (generated_title || matches!(title_placeholder, Some("title" | "ctrTitle"))).then_some(path)
}

fn resize_title_body(root: &mut Element, title: &str, part: &str) -> Result<()> {
    let lines: Vec<_> = title.split('\n').map(String::from).collect();
    let count = lines.len();
    let Some(path) = title_body_path(root, part) else {
        let mut paragraphs = Vec::new();
        root.all("p", &mut paragraphs);
        return if count > 1 && paragraphs.into_iter().any(is_text_paragraph) {
            Err("複数行にできるタイトル枠がありません".into())
        } else {
            Ok(())
        };
    };
    let body = path.into_iter().fold(root, |element, index| {
        let Node::Element(child) = &mut element.children[index] else {
            unreachable!()
        };
        child
    });
    let old_count = body.elements().filter(|e| is_text_paragraph(e)).count();
    if count < old_count {
        remove_trailing_paragraphs(body, count, &mut 0)?;
    } else if count > old_count {
        // Seed new paragraphs with their actual text so their inherited runs
        // do not disappear when empty text nodes are normalized.
        append_to_last_text_body(body, &lines[old_count..]);
    }
    Ok(())
}

fn paragraph_text(paragraph: &Element) -> String {
    let mut runs = Vec::new();
    paragraph.all("t", &mut runs);
    runs.into_iter()
        .filter(|run| run.namespace_uri() == Some(A))
        .map(Element::text)
        .collect()
}

fn direct_slide_emphasis(
    paragraphs: &[&Element],
    title: bool,
) -> (
    Vec<std::ops::Range<usize>>,
    crate::model::LegacySlideEmphasis,
) {
    let mut underlines = Vec::new();
    let mut emphasis = crate::model::LegacySlideEmphasis::default();
    let mut offset = 0;
    for paragraph in paragraphs {
        for run in paragraph
            .elements()
            .filter(|run| run.namespace_uri() == Some(A))
        {
            let Some(text) = run.child_ns("t", A) else {
                continue;
            };
            let end = offset + text.text().len();
            if let Some(properties) = run.child_ns("rPr", A)
                && end > offset
            {
                let append = |ranges: &mut Vec<std::ops::Range<usize>>| {
                    if let Some(previous) =
                        ranges.last_mut().filter(|previous| previous.end == offset)
                    {
                        previous.end = end;
                    } else {
                        ranges.push(offset..end);
                    }
                };
                if properties.attr("u") == Some("sng") {
                    append(&mut underlines);
                }
                if !title && matches!(properties.attr("b"), Some("1" | "true")) {
                    append(&mut emphasis.bold);
                }
                if title && matches!(properties.attr("b"), Some("0" | "false")) {
                    append(&mut emphasis.regular);
                }
                if matches!(properties.attr("i"), Some("1" | "true")) {
                    append(&mut emphasis.italic);
                }
                for (faces, tag) in emphasis.typefaces.iter_mut().zip(["latin", "ea"]) {
                    if let Some(font) = properties
                        .child_ns(tag, A)
                        .and_then(|font| font.attr("typeface"))
                        .filter(|font| !font.is_empty() && !font.starts_with('+'))
                    {
                        if let Some((range, _)) = faces
                            .last_mut()
                            .filter(|(range, previous)| range.end == offset && previous == font)
                        {
                            range.end = end;
                        } else {
                            faces.push((offset..end, font.into()));
                        }
                    }
                }
                if let Some(baseline) = properties
                    .attr("baseline")
                    .and_then(|value| value.parse::<i32>().ok())
                    .filter(|baseline| *baseline != 0)
                {
                    if let Some((range, _)) = emphasis
                        .baseline_shifts
                        .last_mut()
                        .filter(|(range, value)| range.end == offset && *value == baseline)
                    {
                        range.end = end;
                    } else {
                        emphasis.baseline_shifts.push((offset..end, baseline));
                    }
                }
                if let Some(color) = properties
                    .child_ns("solidFill", A)
                    .and_then(|fill| fill.child_ns("srgbClr", A))
                    && color.elements().next().is_none()
                    && let Some(rgb) = color.attr("val").and_then(super::colors::rgb)
                {
                    if let Some((range, _)) = emphasis
                        .text_colors
                        .last_mut()
                        .filter(|(range, value)| range.end == offset && *value == rgb)
                    {
                        range.end = end;
                    } else {
                        emphasis.text_colors.push((offset..end, rgb));
                    }
                }
                if let Some(size) = properties
                    .attr("sz")
                    .and_then(|value| value.parse::<u32>().ok())
                    && (100..=400_000).contains(&size)
                    && size != if title { 3200 } else { 2000 }
                {
                    if let Some((range, _)) = emphasis
                        .font_sizes
                        .last_mut()
                        .filter(|(range, value)| range.end == offset && *value == size)
                    {
                        range.end = end;
                    } else {
                        emphasis.font_sizes.push((offset..end, size));
                    }
                }
            }
            offset = end;
        }
        offset += 1;
    }
    (underlines, emphasis)
}

fn paragraph_end_properties(paragraph: &Element) -> Option<&Element> {
    paragraph.child_ns("endParaRPr", A).or_else(|| {
        paragraph
            .elements()
            .filter(|run| run.namespace_uri() == Some(A) && matches!(run.local(), "r" | "br"))
            .filter_map(|run| run.child_ns("rPr", A))
            .last()
    })
}

#[derive(Default)]
pub(crate) struct SlideText {
    pub paragraphs: Vec<String>,
    pub hidden_fallback_lines: Vec<usize>,
    pub spans: Vec<Vec<word_runs::Span>>,
    pub boxes: Vec<SlideTextBox>,
    pub objects: Vec<(usize, crate::layout::Draw)>,
    pub charts: Vec<SlideChart>,
    pub inherited_objects: Vec<InheritedSlideObject>,
    pub background_fill: Option<SlideBackgroundFill>,
}

pub(crate) struct SlideChart {
    order: usize,
    chart: Chart,
    bounds: [f32; 4],
    group: TextGroupTransform,
    flips: [bool; 2],
    sheets: Vec<Sheet>,
}

impl SlideChart {
    pub(crate) fn draws(
        &self,
        engine: &mut crate::layout::TextEngine,
    ) -> Vec<(usize, crate::layout::Draw)> {
        use crate::layout::{
            Draw, chart_surface_in_workbook, shear_draws, transform_draw, transform_shape_draw,
        };
        let [x, y, w, h] = self.bounds;
        let mut data = Sheet::new("Slide chart cache");
        if let Some(sheet) = self.sheets.first() {
            data.date_system = sheet.date_system;
        }
        let page = chart_surface_in_workbook(&data, &self.sheets, &self.chart, engine, w, h);
        let [flip_x, flip_y] = self.flips;
        if let Some(affine) = self.group.group_affine {
            let point = |[u, v]: [f32; 2]| {
                affine.map([
                    x + if flip_x { w - u } else { u },
                    y + if flip_y { h - v } else { v },
                ])
            };
            let [a, b, c, d] = affine.linear;
            let sx = if flip_x { -1. } else { 1. };
            let sy = if flip_y { -1. } else { 1. };
            let draws = shear_draws(&page.draws, &point, [a * sx, b * sy, c * sx, d * sy])
                .unwrap_or_else(|| {
                    let scale = (2048. / w.max(h)).min(2.);
                    let (width, height, pixels) = engine.raster_transparent(&page, scale);
                    vec![Draw::AffineImage {
                        corners: [[0., 0.], [w, 0.], [0., h]].map(point),
                        image: std::sync::Arc::new(crate::pictures::RasterImage {
                            width,
                            height,
                            pixels,
                        }),
                    }]
                });
            return draws.into_iter().map(|draw| (self.order, draw)).collect();
        }
        let scale = self.group.scale;
        let origin = self.group.map_scaled([x * scale, y * scale]);
        let point = |[u, v]: [f32; 2]| {
            let u = if flip_x { w * scale - u } else { u };
            let v = if flip_y { h * scale - v } else { v };
            self.group.map_scaled([u + x * scale, v + y * scale])
        };
        page.draws
            .into_iter()
            .filter_map(|draw| {
                let draw = transform_draw(draw, scale, 0., 0.);
                if self.group.rotation == 0. && !flip_x && !flip_y {
                    Some(transform_draw(draw, 1., origin[0], origin[1]))
                } else {
                    transform_shape_draw(
                        draw,
                        &point,
                        self.group.rotation + if flip_y { 180. } else { 0. },
                        flip_x ^ flip_y,
                    )
                    .ok()
                }
            })
            .map(|draw| (self.order, draw))
            .collect()
    }
}

pub(crate) enum SlideBackgroundFill {
    TranslucentSolid([u8; 4]),
    Gradient(SlideGradient),
    Pattern(crate::pictures::RasterImage),
    Picture {
        image: std::sync::Arc<crate::pictures::RasterImage>,
        inset: [f32; 4],
    },
    Tiles(BackgroundTiles),
}

pub(crate) struct BackgroundTiles {
    images: [Option<std::sync::Arc<crate::pictures::RasterImage>>; 4],
    size: [f32; 2],
    tile: PictureTile,
}

impl SlideBackgroundFill {
    pub fn draws(self, width: f32, height: f32) -> Vec<crate::layout::Draw> {
        match self {
            Self::TranslucentSolid(color) => vec![crate::layout::Draw::Path {
                commands: vec![
                    PathCommand::Move([0., 0.]),
                    PathCommand::Line([width, 0.]),
                    PathCommand::Line([width, height]),
                    PathCommand::Line([0., height]),
                    PathCommand::Close,
                ],
                fill: Some(color),
                stroke: None,
            }],
            Self::Gradient(gradient) => vec![gradient.draw(width, height)],
            Self::Pattern(pattern) => rectangular_pattern(&pattern, [width, height])
                .map(|image| crate::layout::Draw::Image {
                    x: 0.,
                    y: 0.,
                    w: width,
                    h: height,
                    rotation: 0.,
                    image,
                })
                .into_iter()
                .collect(),
            Self::Picture {
                image,
                inset: [left, top, right, bottom],
            } => vec![crate::layout::Draw::Image {
                x: left * width,
                y: top * height,
                w: (1. - left - right) * width,
                h: (1. - top - bottom) * height,
                rotation: 0.,
                image,
            }],
            Self::Tiles(tiles) => tiles.draws(width, height),
        }
    }
}

fn rectangular_pattern(
    pattern: &crate::pictures::RasterImage,
    size: [f32; 2],
) -> Option<std::sync::Arc<crate::pictures::RasterImage>> {
    if size
        .iter()
        .any(|extent| !extent.is_finite() || *extent <= 0.)
    {
        return None;
    }
    let rectangle = SlideShapePath {
        commands: vec![
            PathCommand::Move([0., 0.]),
            PathCommand::Line([1., 0.]),
            PathCommand::Line([1., 1.]),
            PathCommand::Line([0., 1.]),
            PathCommand::Close,
        ],
        fill: true,
        stroke: false,
        shading: Default::default(),
    };
    crate::layout::clip_shape_picture(
        pattern,
        &[rectangle],
        size,
        [false; 2],
        [0.; 4],
        Some(super::shapes::PATTERN_TILE),
    )
    .ok()
    .map(|(_, image)| image)
}

impl BackgroundTiles {
    fn draws(self, width: f32, height: f32) -> Vec<crate::layout::Draw> {
        let axis = |index, extent: f32, tile: f32| {
            let origin = self.tile.origin(index, extent, tile);
            let (extent, tile) = (f64::from(extent), f64::from(tile));
            let start = (-origin / tile).floor();
            let end = ((extent - origin) / tile).ceil();
            (origin, start, end)
        };
        let [w, h] = self.size;
        let (x, x0, x1) = axis(0, width, w);
        let (y, y0, y1) = axis(1, height, h);
        let count = (x1 - x0) * (y1 - y0);
        if !(0. ..=65_536.).contains(&count) {
            return Vec::new();
        }
        let mut draws = Vec::with_capacity(count as usize);
        for row in y0 as i32..y1 as i32 {
            for column in x0 as i32..x1 as i32 {
                let index = usize::from(self.tile.flip[0] && column % 2 != 0)
                    + 2 * usize::from(self.tile.flip[1] && row % 2 != 0);
                if let Some(image) = &self.images[index] {
                    draws.push(crate::layout::Draw::Image {
                        x: (x + f64::from(column) * f64::from(w)) as f32,
                        y: (y + f64::from(row) * f64::from(h)) as f32,
                        w,
                        h,
                        rotation: 0.,
                        image: image.clone(),
                    });
                }
            }
        }
        draws
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SlideGradient {
    kind: SlideGradientKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    focus_insets: Option<[i32; 4]>,
    rotate_with_shape: bool,
    stops: Vec<(u32, [u8; 4])>,
}

pub(crate) const MAX_GRADIENT_STOPS: usize = 258;

impl std::hash::Hash for SlideGradient {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let bits = |value: f32| if value == 0. { 0 } else { value.to_bits() };
        match self.kind {
            SlideGradientKind::Linear { angle, scaled } => (0, bits(angle), scaled).hash(state),
            SlideGradientKind::Radial { center } => (1, center.map(bits)).hash(state),
            SlideGradientKind::Rectangular => 2u8.hash(state),
        }
        self.rotate_with_shape.hash(state);
        self.focus_insets.hash(state);
        self.stops.hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
enum SlideGradientKind {
    Linear { angle: f32, scaled: bool },
    Radial { center: [f32; 2] },
    Rectangular,
}

fn radial_focus([left, top, right, bottom]: [i32; 4]) -> [f32; 2] {
    let focus = |near, far| {
        if near + far == 0 {
            0.
        } else {
            near as f32 / (near + far) as f32
        }
    };
    [focus(left, right), focus(top, bottom)]
}

impl SlideGradient {
    pub(crate) fn stops(&self) -> &[(u32, [u8; 4])] {
        &self.stops
    }

    pub(crate) fn linear_angle(&self) -> Option<f32> {
        match self.kind {
            SlideGradientKind::Linear { angle, .. } => Some(angle),
            SlideGradientKind::Radial { .. } | SlideGradientKind::Rectangular => None,
        }
    }

    pub(crate) fn radial_center(&self) -> Option<[f32; 2]> {
        match self.kind {
            SlideGradientKind::Linear { .. } | SlideGradientKind::Rectangular => None,
            SlideGradientKind::Radial { center } => Some(center),
        }
    }

    pub(crate) fn rectangular_insets(&self) -> Option<[i32; 4]> {
        matches!(self.kind, SlideGradientKind::Rectangular)
            .then(|| self.focus_insets.unwrap_or_default())
    }

    pub(crate) fn with_rectangular_insets(mut self, insets: [i32; 4]) -> Self {
        self.kind = SlideGradientKind::Rectangular;
        self.focus_insets = Some(insets);
        self
    }

    pub(crate) fn with_chart_stops(
        prior: Option<&Self>,
        stops: Vec<(u32, [u8; 4])>,
        angle: Option<f32>,
        center: Option<[f32; 2]>,
    ) -> Self {
        let mut gradient = prior.cloned().unwrap_or(Self {
            kind: SlideGradientKind::Linear {
                angle: 0.,
                scaled: true,
            },
            rotate_with_shape: true,
            focus_insets: None,
            stops: Vec::new(),
        });
        if let Some(center) = center {
            if gradient.radial_center() != Some(center) {
                gradient.focus_insets = gradient.focus_insets.map(|[left, top, right, bottom]| {
                    let horizontal = left + right;
                    let vertical = top + bottom;
                    // A full-width or full-height focus has no movable origin on that axis.
                    let horizontal = if horizontal == 0 && center[0] != 0. {
                        100_000
                    } else {
                        horizontal
                    };
                    let vertical = if vertical == 0 && center[1] != 0. {
                        100_000
                    } else {
                        vertical
                    };
                    let left = (center[0] * horizontal as f32).round() as i32;
                    let top = (center[1] * vertical as f32).round() as i32;
                    [left, top, horizontal - left, vertical - top]
                });
            }
            let center = gradient.focus_insets.map_or_else(
                || center.map(|axis| (axis * 100_000.).round() / 100_000.),
                radial_focus,
            );
            gradient.kind = SlideGradientKind::Radial { center };
        } else if let Some(angle) = angle {
            gradient.focus_insets = None;
            let scaled = match gradient.kind {
                SlideGradientKind::Linear { scaled, .. } => scaled,
                SlideGradientKind::Radial { .. } | SlideGradientKind::Rectangular => true,
            };
            gradient.kind = SlideGradientKind::Linear { angle, scaled };
        }
        gradient.stops = stops;
        gradient
    }

    pub(crate) fn has_visible_stops(&self) -> bool {
        self.stops.iter().any(|(_, color)| color[3] != 0)
    }

    pub(crate) fn rotates_with_shape(&self) -> bool {
        self.rotate_with_shape
    }

    pub(super) fn to_shape_xml(&self) -> Element {
        let (angle, scaled, center) = match self.kind {
            SlideGradientKind::Linear { angle, scaled } => (angle, scaled, None),
            SlideGradientKind::Radial { center } => (0., false, Some(center)),
            SlideGradientKind::Rectangular => (0., false, Some([0.5; 2])),
        };
        let mut fill = legacy_gradient_xml(&SlideBackgroundGradient {
            angle,
            scaled,
            center,
            stops: self.stops.clone(),
        })
        .with(
            "rotWithShape",
            if self.rotate_with_shape { "1" } else { "0" },
        );
        if matches!(self.kind, SlideGradientKind::Rectangular)
            && let Some(path) = fill.child_mut("path")
        {
            path.set("path", "rect");
        }
        if let Some(insets) = self.focus_insets
            && let Some(rect) = fill
                .child_mut("path")
                .and_then(|path| path.child_mut("fillToRect"))
        {
            for (key, inset) in ["l", "t", "r", "b"].into_iter().zip(insets) {
                rect.set(key, &inset.to_string());
            }
        }
        fill
    }

    pub(crate) fn shaded(mut self, shading: PathShading) -> Self {
        if !shading.is_normal() {
            for (_, color) in &mut self.stops {
                *color = shading.apply(*color);
            }
        }
        self
    }

    pub(crate) fn from_legacy_shape(gradient: &SlideBackgroundGradient) -> Self {
        let mut fill = Self::from_legacy(gradient);
        fill.rotate_with_shape = gradient.center.is_some();
        fill
    }

    pub(crate) fn from_legacy(gradient: &SlideBackgroundGradient) -> Self {
        Self {
            kind: gradient.center.map_or(
                SlideGradientKind::Linear {
                    angle: gradient.angle,
                    scaled: gradient.scaled,
                },
                |center| SlideGradientKind::Radial { center },
            ),
            rotate_with_shape: false,
            focus_insets: None,
            stops: gradient.stops.clone(),
        }
    }

    pub fn draw(mut self, width: f32, height: f32) -> crate::layout::Draw {
        use crate::layout::GradientGeometry;
        let geometry = match self.kind {
            SlideGradientKind::Rectangular => GradientGeometry::Rectangular {
                corners: [[0., 0.], [width, 0.], [0., height]],
                insets: self
                    .focus_insets
                    .unwrap_or_default()
                    .map(|v| v as f32 / 100_000.),
            },
            SlideGradientKind::Linear { angle, scaled } => {
                let (sin, cos) = crate::layout::rotation_trig(angle);
                let (dx, dy) = if scaled {
                    (cos * width, sin * height)
                } else {
                    (cos, sin)
                };
                let length = dx.hypot(dy);
                let (dx, dy) = (dx / length, dy / length);
                let extent = (width * dx.abs() + height * dy.abs()) / 2.;
                let (cx, cy) = (width / 2., height / 2.);
                GradientGeometry::Linear([
                    [cx - dx * extent, cy - dy * extent],
                    [cx + dx * extent, cy + dy * extent],
                ])
            }
            SlideGradientKind::Radial { center: [x, y] } => {
                if let Some([left, top, right, bottom]) = self.focus_insets
                    && left + right == top + bottom
                    && let Some(&(_, inner_color)) = self.stops.first()
                {
                    let transition = (left + right).clamp(0, 100_000) as u64;
                    let inner = 100_000 - transition;
                    if transition == 0 {
                        self.stops = vec![(0, inner_color), (100_000, inner_color)];
                    } else if inner > 0 {
                        for (position, _) in &mut self.stops {
                            *position = (inner
                                + (u64::from(*position) * transition + 50_000) / 100_000)
                                as u32;
                        }
                        self.stops.insert(0, (0, inner_color));
                    }
                }
                let radius = x.max(1. - x).hypot(y.max(1. - y));
                let center = [x * width, y * height];
                let edges = [
                    [center[0] + radius * width, center[1]],
                    [center[0], center[1] + radius * height],
                ];
                match self.focus_insets {
                    Some([left, top, right, bottom]) if left + right != top + bottom => {
                        GradientGeometry::RadialWithFocus {
                            center,
                            edges,
                            scale: [left + right, top + bottom]
                                .map(|inset| 1. - inset as f32 / 100_000.),
                        }
                    }
                    _ => GradientGeometry::Radial { center, edges },
                }
            }
        };
        crate::layout::Draw::GradientFill {
            bounds: [0., 0., width, height],
            geometry,
            stops: self.stops,
            clip_path: None,
        }
    }
}

fn slide_background_fill(
    root: &Element,
    part: &str,
    package: &Package,
    context: SlideTextContext<'_>,
    colors: &ThemeColors<'_>,
) -> Option<SlideBackgroundFill> {
    // The model can clear an editable direct RGB fill before the package is saved.
    let (background, source) = background_node(root)
        .filter(|_| solid_background(root).is_none())
        .map(|bg| (bg, part))
        .or_else(|| {
            let theme = context.theme?;
            Some((background_node(&theme.layout)?, theme.layout_part.as_str()))
        })
        .or_else(|| {
            let theme = context.theme?;
            Some((
                background_node(theme.master.as_ref()?)?,
                theme.master_part.as_deref()?,
            ))
        })?;
    let BackgroundPaint {
        element: fill,
        placeholder,
        theme_reference,
    } = colors.background_paint(background)?;
    match fill.local() {
        "solidFill" => {
            let (rgb, alpha) = colors.resolve_alpha(fill.elements().next()?, placeholder)?;
            let [r, g, b] = to_rgb(rgb);
            return (0. < alpha && alpha < 1.).then_some(SlideBackgroundFill::TranslucentSolid([
                r,
                g,
                b,
                (alpha * 255.).round() as u8,
            ]));
        }
        "gradFill" => {
            return parse_gradient(fill, colors, placeholder).map(SlideBackgroundFill::Gradient);
        }
        "pattFill" => {
            return colors
                .pattern(fill, placeholder)
                .map(SlideBackgroundFill::Pattern);
        }
        "blipFill" => {}
        _ => return None,
    }
    let source = if theme_reference {
        colors.format_part?
    } else {
        source
    };
    let crop = picture_insets(fill.child_ns("srcRect", A))?;
    let rels = package.get(&relationship_part(source)).ok()?;
    let target = embedded_image_part(&rels, source, fill)?;
    let decode = |flip| {
        cached_slide_image(
            &mut context.background_images.borrow_mut(),
            package,
            &target,
            crop,
            flip,
            fill,
            |color| colors.resolve_alpha(color, placeholder),
        )
    };
    if let Some(tile) = fill.child_ns("tile", A) {
        return background_tiles(fill, tile, package.parts.get(&target)?, decode)
            .map(SlideBackgroundFill::Tiles);
    }
    let image = decode([false; 2])?;
    let inset = picture_insets(
        fill.child_ns("stretch", A)
            .and_then(|stretch| stretch.child_ns("fillRect", A)),
    )?
    .map(|value| value as f32 / 100_000.);
    if inset[0] + inset[2] >= 1. || inset[1] + inset[3] >= 1. {
        return None;
    }
    Some(SlideBackgroundFill::Picture { image, inset })
}

pub(super) fn picture_tile(fill: &Element, tile: &Element, data: &[u8]) -> Option<PictureTile> {
    let alignment = match tile.attr("algn").unwrap_or("tl") {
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
    let flip = match tile.attr("flip").unwrap_or("none") {
        "none" => [false, false],
        "x" => [true, false],
        "y" => [false, true],
        "xy" => [true, true],
        _ => return None,
    };
    let scale = |key| {
        super::colors::drawing_percentage(tile.attr(key).unwrap_or("100000"))
            .map(|value| value as f32)
            .filter(|value| value.is_finite() && *value > 0.)
    };
    let offset = |key| text_points(tile.attr(key).unwrap_or("0"));
    let dpi = fill
        .attr("dpi")
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|value| *value != 0)
        .map(|value| [value as f32; 2])
        .or_else(|| crate::pictures::embedded_dpi(data))
        .unwrap_or([96.; 2]);
    let points_per_pixel = [72. / dpi[0] * scale("sx")?, 72. / dpi[1] * scale("sy")?];
    if points_per_pixel
        .iter()
        .any(|&size| !(f32::MIN_POSITIVE..=f32::MAX / 16_384.).contains(&size))
    {
        return None;
    }
    Some(PictureTile {
        points_per_pixel,
        offset: [offset("tx")?, offset("ty")?],
        alignment,
        flip,
    })
}

fn background_tiles(
    fill: &Element,
    tile: &Element,
    data: &[u8],
    decode: impl Fn([bool; 2]) -> Option<std::sync::Arc<crate::pictures::RasterImage>>,
) -> Option<BackgroundTiles> {
    let image = decode([false; 2])?;
    let tile = picture_tile(fill, tile, data)?;
    let size = [
        image.width as f32 * tile.points_per_pixel[0],
        image.height as f32 * tile.points_per_pixel[1],
    ];
    let flip = tile.flip;
    let images = [
        Some(image),
        if flip[0] {
            Some(decode([true, false])?)
        } else {
            None
        },
        if flip[1] {
            Some(decode([false, true])?)
        } else {
            None
        },
        if flip == [true, true] {
            Some(decode(flip)?)
        } else {
            None
        },
    ];
    Some(BackgroundTiles { images, size, tile })
}

pub(super) fn picture_insets(rect: Option<&Element>) -> Option<[i32; 4]> {
    let offset = |key| {
        let value = rect.and_then(|rect| rect.attr(key)).unwrap_or("0").trim();
        if value.ends_with('%') {
            let units = (super::colors::drawing_percentage(value)? * 100_000.).round();
            (f64::from(i32::MIN)..=f64::from(i32::MAX))
                .contains(&units)
                .then_some(units as i32)
        } else {
            value.parse().ok()
        }
    };
    Some([offset("l")?, offset("t")?, offset("r")?, offset("b")?])
}

pub(super) fn sheet_shape_gradient(
    gradient: &Element,
    theme: Option<&Element>,
) -> Option<SlideGradient> {
    sheet_shape_gradient_with_placeholder(gradient, theme, None)
}

pub(super) fn sheet_shape_gradient_with_placeholder(
    gradient: &Element,
    theme: Option<&Element>,
    placeholder: Option<[u8; 4]>,
) -> Option<SlideGradient> {
    parse_gradient(
        gradient,
        &ThemeColors {
            theme: theme.and_then(|theme| theme.child_ns("themeElements", A)),
            map: None,
            overrides: None,
            slide_override: None,
            format_part: None,
        },
        placeholder.map(|[r, g, b, a]| {
            (
                [r, g, b].map(|value| f64::from(value) / 255.),
                f64::from(a) / 255.,
            )
        }),
    )
}

#[test]
fn rectangular_gradient_survives_xlsx_save_and_pdf_export() {
    let xml = format!(
        r#"<a:gradFill xmlns:a="{A}"><a:gsLst>
      <a:gs pos="0"><a:srgbClr val="0000FF"/></a:gs>
      <a:gs pos="100000"><a:srgbClr val="FF0000"/></a:gs>
    </a:gsLst><a:path path="rect"><a:fillToRect l="20000" t="30000" r="40000" b="10000"/>
    </a:path></a:gradFill>"#
    );
    let gradient = sheet_shape_gradient(&super::xml::parse(xml.as_bytes()).unwrap(), None).unwrap();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let mut shape = Shape::new(
        "矩形グラデーション",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 100.,
            height: 50.,
        },
        0,
    );
    shape.text.clear();
    shape.fill = None;
    shape.gradient_fill = Some(gradient.clone());
    sheets[0].shapes.push(shape);
    let reopened = super::xlsx::read(super::xlsx::write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let fill = sheets[0].shapes[0].gradient_fill.as_ref().unwrap();
    assert_eq!(fill, &gradient);
    let mut engine = crate::layout::TextEngine::default();
    let surface = crate::layout::Page {
        width: 100.,
        height: 50.,
        label: String::new(),
        draws: vec![fill.clone().draw(100., 50.)],
    };
    let (width, _, pixels) = engine.raster(&surface, 1.);
    let pixel = |x, y| {
        let index = (y * width as usize + x) * 4;
        &pixels[index..index + 4]
    };
    assert_eq!(pixel(22, 17), [255, 0, 0, 255]);
    assert!(pixel(0, 20)[2] > 240);
    assert!(pixel(99, 20)[2] > 240);
    let pages = crate::layout::pages(&reopened, &mut engine).unwrap();
    let path = std::env::temp_dir().join(format!("wxele-rect-gradient-{}.pdf", std::process::id()));
    crate::pdf::export(&pages, &mut engine, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("/Subtype /Image"));
}

#[test]
fn radial_gradient_accepts_percentage_focus() {
    let gradient = super::xml::parse(format!(r#"
        <a:gradFill xmlns:a="{A}"><a:gsLst>
          <a:gs pos="0%"><a:prstClr val="lime"><a:gray/><a:alpha val="50%"/></a:prstClr></a:gs>
          <a:gs pos="100%"><a:srgbClr val="FFFFFF"><a:inv/><a:greenOff val="50%"/></a:srgbClr></a:gs>
        </a:gsLst><a:path path="circle"><a:fillToRect l="10%" t="30%" r="30%" b="10%"/>
        </a:path></a:gradFill>"#).as_bytes()).unwrap();
    let gradient = sheet_shape_gradient(&gradient, None).unwrap();
    assert!(
        matches!(gradient.kind, SlideGradientKind::Radial { center } if center == [0.25, 0.75])
    );
    assert_eq!(gradient.stops[0].1, [0, 128, 0, 255]);
    assert_eq!(gradient.stops[1].1, [184, 184, 184, 128]);
    let crate::layout::Draw::GradientFill { stops, .. } = gradient.clone().draw(100., 50.) else {
        panic!("expected radial gradient");
    };
    assert_eq!(
        stops,
        vec![
            (0, [0, 128, 0, 255]),
            (60_000, [0, 128, 0, 255]),
            (100_000, [184, 184, 184, 128])
        ]
    );
    let page = crate::layout::Page {
        width: 100.,
        height: 50.,
        draws: vec![gradient.clone().draw(100., 50.)],
        label: "Gradient".into(),
    };
    let mut engine = crate::layout::TextEngine::default();
    let (width, _, rgba) = engine.raster(&page, 1.);
    let pixel = |x, y| {
        let offset = ((y * width + x) * 4) as usize;
        &rgba[offset..offset + 4]
    };
    assert_eq!(pixel(25, 37), &[0, 128, 0, 255]);
    assert_eq!(pixel(50, 37), pixel(25, 37));
    assert_ne!(pixel(95, 2), pixel(25, 37));
    let path =
        std::env::temp_dir().join(format!("wxele-gradient-focus-{}.pdf", std::process::id()));
    assert_eq!(crate::pdf::export(&[page], &mut engine, &path).unwrap(), 0);
    let pdf = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/ShadingType 3"));
    assert!(pdf.contains("/Bounds [0.6]"));
    let mut unequal = gradient.clone();
    unequal.focus_insets = Some([10_000, 60_000, 30_000, 20_000]);
    let page = crate::layout::Page {
        width: 100.,
        height: 100.,
        label: "Unequal focus".into(),
        draws: vec![unequal.draw(100., 100.)],
    };
    let (width, _, rgba) = engine.raster(&page, 1.);
    let pixel = |x, y| {
        let offset = ((y * width + x) * 4) as usize;
        &rgba[offset..offset + 4]
    };
    assert_eq!(pixel(55, 75), &[0, 128, 0, 255]);
    assert_ne!(pixel(25, 45), pixel(55, 75));
    let path =
        std::env::temp_dir().join(format!("wxele-gradient-unequal-{}.pdf", std::process::id()));
    crate::pdf::export(std::slice::from_ref(&page), &mut engine, &path).unwrap();
    let pdf = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(String::from_utf8_lossy(&pdf).contains("/Subtype /Image"));
    let edited = SlideGradient::with_chart_stops(
        Some(&gradient),
        vec![(0, [255; 4]), (100_000, [0, 0, 0, 255])],
        None,
        Some([0.25, 0.75]),
    );
    let xml = edited.to_shape_xml();
    let xml = xml.with("xmlns:a", A);
    let reopened = super::xml::parse(&xml.bytes()).unwrap();
    assert_eq!(sheet_shape_gradient(&reopened, None), Some(edited));
    let moved = SlideGradient::with_chart_stops(
        Some(&gradient),
        gradient.stops.clone(),
        None,
        Some([0.75001, 0.25001]),
    );
    assert_eq!(moved.focus_insets, Some([30_000, 10_000, 10_000, 30_000]));
    let xml = moved.to_shape_xml().with("xmlns:a", A);
    let reopened = super::xml::parse(&xml.bytes()).unwrap();
    assert_eq!(sheet_shape_gradient(&reopened, None), Some(moved));
    let point = SlideGradient::with_chart_stops(
        None,
        gradient.stops.clone(),
        None,
        Some([0.335678, 0.123456]),
    );
    assert_eq!(point.radial_center(), Some([0.33568, 0.12346]));
    let xml = point.to_shape_xml().with("xmlns:a", A);
    let reopened = super::xml::parse(&xml.bytes()).unwrap();
    assert_eq!(sheet_shape_gradient(&reopened, None), Some(point));
}

#[test]
fn imported_gradient_preserves_final_color_through_xml_round_trip() {
    let xml = format!(
        r#"<a:gradFill xmlns:a="{A}" rotWithShape=" false "><a:gsLst>
        <a:gs pos="0"><a:srgbClr val="FFFFFF"/></a:gs>
        <a:gs pos="100000"><a:srgbClr val="FFFFFF"/></a:gs>
        <a:gs pos="100000"><a:srgbClr val="FF0000"/></a:gs>
        <a:gs pos="100000"><a:srgbClr val="000000"/></a:gs>
    </a:gsLst><a:lin ang="0" scaled=" true "/></a:gradFill>"#
    );
    let element = super::xml::parse(xml.as_bytes()).unwrap();
    let gradient = sheet_shape_gradient(&element, None).unwrap();
    assert!(!gradient.rotates_with_shape());
    assert!(matches!(
        gradient.kind,
        SlideGradientKind::Linear { scaled: true, .. }
    ));
    assert_eq!(
        gradient.stops(),
        &[
            (0, [255; 4]),
            (100_000, [255; 4]),
            (100_000, [0, 0, 0, 255])
        ],
    );
    let saved = gradient.to_shape_xml().with("xmlns:a", A);
    let reopened = super::xml::parse(&saved.bytes()).unwrap();
    assert_eq!(sheet_shape_gradient(&reopened, None), Some(gradient));
}

#[test]
fn gradient_with_synthesized_endpoints_reopens() {
    let parse = |count| {
        let stops = (1..=count)
            .map(|index| {
                format!(
                    r#"<a:gs pos="{}"><a:srgbClr val="336699"/></a:gs>"#,
                    index * 300
                )
            })
            .collect::<String>();
        let xml = format!(r#"<a:gradFill xmlns:a="{A}"><a:gsLst>{stops}</a:gsLst></a:gradFill>"#);
        super::xml::parse(xml.as_bytes()).unwrap()
    };
    let element = parse(MAX_GRADIENT_STOPS - 2);
    let gradient = sheet_shape_gradient(&element, None).unwrap();
    assert_eq!(gradient.stops().len(), 258);
    assert!(matches!(
        gradient.kind,
        SlideGradientKind::Linear {
            angle: 0.,
            scaled: false
        }
    ));
    let saved = gradient.to_shape_xml().with("xmlns:a", A);
    let reopened = super::xml::parse(&saved.bytes()).unwrap();
    assert_eq!(sheet_shape_gradient(&reopened, None), Some(gradient));
    assert!(sheet_shape_gradient(&parse(MAX_GRADIENT_STOPS - 1), None).is_none());
}

#[test]
fn gradient_without_stop_list_renders_black() {
    let xml = format!(r#"<a:gradFill xmlns:a="{A}"/>"#);
    let element = super::xml::parse(xml.as_bytes()).unwrap();
    let gradient = sheet_shape_gradient(&element, None).unwrap();
    let page = crate::layout::Page {
        width: 4.,
        height: 2.,
        label: String::new(),
        draws: vec![gradient.draw(4., 2.)],
    };
    let (_, _, pixels) = crate::layout::TextEngine::default().raster(&page, 1.);
    assert_eq!(pixels, [0, 0, 0, 255].repeat(8));
}

fn parse_gradient(
    gradient: &Element,
    colors: &ThemeColors<'_>,
    placeholder: Option<([f64; 3], f64)>,
) -> Option<SlideGradient> {
    if gradient.local() != "gradFill"
        || gradient.child_ns("tileRect", A).is_some_and(|rect| {
            ["l", "t", "r", "b"].iter().any(|key| {
                rect.attr(key)
                    .is_some_and(|value| super::colors::drawing_percentage(value) != Some(0.))
            })
        })
    {
        return None;
    }
    let mut focus_insets = None;
    let kind = if let Some(linear) = gradient.child_ns("lin", A) {
        SlideGradientKind::Linear {
            angle: super::drawing_rotation_degrees(text_angle(linear.attr("ang"))?),
            scaled: matches!(linear.attr("scaled").map(str::trim), Some("1" | "true")),
        }
    } else if let Some(path) = gradient.child_ns("path", A) {
        let rectangular = path.attr("path") == Some("rect");
        if !rectangular && path.attr("path") != Some("circle") {
            return None;
        }
        let center = if let Some(focus) = path.child_ns("fillToRect", A) {
            let offsets = picture_insets(Some(focus))?;
            if !offsets.iter().all(|value| (0..=100_000).contains(value)) {
                return None;
            }
            let [left, top, right, bottom] = offsets;
            if left + right > 100_000 || top + bottom > 100_000 {
                return None;
            }
            if rectangular || left + right != 100_000 || top + bottom != 100_000 {
                focus_insets = Some(offsets);
            }
            // The focus is the fixed point of the transform from the outer
            // rectangle to the inset rectangle, independently on each axis.
            radial_focus(offsets)
        } else {
            [0., 0.]
        };
        if rectangular {
            focus_insets.get_or_insert([0; 4]);
            SlideGradientKind::Rectangular
        } else {
            SlideGradientKind::Radial { center }
        }
    } else {
        SlideGradientKind::Linear {
            angle: 0.,
            scaled: false,
        }
    };
    let rotate_with_shape = !matches!(
        gradient.attr("rotWithShape").map(str::trim),
        Some("0" | "false")
    );
    let Some(stop_list) = gradient.child_ns("gsLst", A) else {
        return Some(SlideGradient {
            kind,
            focus_insets,
            rotate_with_shape,
            stops: vec![(0, [0, 0, 0, 255]), (100_000, [0, 0, 0, 255])],
        });
    };
    let mut stops: Vec<_> = stop_list
        .elements()
        .filter(|stop| stop.namespace_uri() == Some(A) && stop.local() == "gs")
        .take(MAX_GRADIENT_STOPS + 1)
        .map(|stop| {
            let position = super::colors::drawing_percentage(stop.attr("pos")?)
                .filter(|position| (0. ..=1.).contains(position))?;
            let position = (position * 100_000.).round() as u32;
            let (rgb, alpha) = colors.resolve_alpha(stop.elements().next()?, placeholder)?;
            let [r, g, b] = to_rgb(rgb);
            Some((position, [r, g, b, (alpha * 255.).round() as u8]))
        })
        .collect::<Option<_>>()?;
    if !(2..=MAX_GRADIENT_STOPS).contains(&stops.len()) {
        return None;
    }
    // XML order determines the colors on either side of a coincident stop.
    stops.sort_by_key(|(position, _)| *position);
    if matches!(
        kind,
        SlideGradientKind::Radial { .. } | SlideGradientKind::Rectangular
    ) {
        // DrawingML path gradients specify colors from the outside in.
        stops.reverse();
        for (position, _) in &mut stops {
            *position = 100_000 - *position;
        }
    }
    let leading = stops.partition_point(|(position, _)| *position == 0);
    if leading > 1 {
        stops.drain(..leading - 1);
    }
    let trailing = stops.partition_point(|(position, _)| *position < 100_000);
    if trailing + 1 < stops.len() {
        let last = *stops.last()?;
        stops.truncate(trailing + 1);
        if stops[trailing] != last {
            stops.push(last);
        }
    }
    if stops[0].0 != 0 {
        stops.insert(0, (0, stops[0].1));
    }
    let &(position, color) = stops.last()?;
    if position != 100_000 {
        stops.push((100_000, color));
    }
    if stops.len() > MAX_GRADIENT_STOPS {
        return None;
    }
    Some(SlideGradient {
        kind,
        focus_insets,
        rotate_with_shape,
        stops,
    })
}

#[derive(Clone)]
pub(crate) enum InheritedSlideObject {
    Drawing(crate::layout::Draw),
    Chart(std::sync::Arc<SlideChart>),
    Text(std::sync::Arc<InheritedSlideText>),
}

pub(crate) struct InheritedSlideText {
    pub text_box: SlideTextBox,
    pub paragraphs: Vec<String>,
    pub spans: Vec<Vec<word_runs::Span>>,
}

fn inherited_shape_text(
    shape: &Element,
    group: TextGroupTransform,
    context: SlideTextContext<'_>,
    colors: &ThemeColors<'_>,
    package: &Package,
    part: &str,
) -> Option<InheritedSlideText> {
    if shape.local() != "sp"
        || drawing_nonvisual(shape)
            .and_then(|props| props.child_ns("cNvPr", P))
            .is_some_and(|props| matches!(props.attr("hidden"), Some("1" | "true")))
    {
        return None;
    }
    let body = shape.child_ns("txBody", P)?;
    let paragraphs: Vec<_> = body
        .elements()
        .filter(|paragraph| paragraph.namespace_uri() == Some(A) && paragraph.local() == "p")
        .collect();
    let lines: Vec<_> = paragraphs
        .iter()
        .map(|paragraph| paragraph_text_with_breaks(paragraph))
        .collect();
    if lines.iter().all(String::is_empty) {
        return None;
    }
    let text_box = slide_text_boxes(
        &[(shape, group)],
        paragraphs.len(),
        context,
        colors,
        package,
        part,
    )?
    .into_iter()
    .next()?;
    let list = body.child_ns("lstStyle", A);
    let inherited = inherited_list_styles(shape, [None; 2], context);
    let spans = paragraphs
        .into_iter()
        .zip(&lines)
        .map(|(paragraph, line)| {
            let properties = slide_paragraph_properties(paragraph, list, inherited);
            slide_run_spans(paragraph, properties, line, Style::default(), colors, None, true)
        })
        .collect();
    Some(InheritedSlideText {
        text_box,
        paragraphs: lines,
        spans,
    })
}

fn inherited_table_text(
    frame: &Element,
    group: TextGroupTransform,
    context: SlideTextContext<'_>,
    colors: &ThemeColors<'_>,
    package: &Package,
    part: &str,
    styles: Option<&Element>,
) -> Vec<InheritedSlideText> {
    let mut paragraphs = Vec::new();
    collect_slide_paragraphs(
        frame,
        context,
        [None, None, None, context.default_text],
        &mut paragraphs,
        styles,
        colors,
    );
    let boxes = slide_text_boxes(
        &[(frame, group)],
        paragraphs.len(),
        context,
        colors,
        package,
        part,
    )
    .unwrap_or_default();
    boxes
        .into_iter()
        .filter_map(move |text_box| {
            let paragraphs = paragraphs.get(text_box.lines.clone())?;
            let lines: Vec<_> = paragraphs
                .iter()
                .map(|(paragraph, _, _)| paragraph_text_with_breaks(paragraph))
                .collect();
            if text_box.hidden || lines.iter().all(String::is_empty) {
                return None;
            }
            let spans = paragraphs
                .iter()
                .zip(&lines)
                .map(|((paragraph, properties, table_style), line)| {
                    slide_run_spans(
                        paragraph,
                        *properties,
                        line,
                        Style::default(),
                        colors,
                        *table_style,
                        true,
                    )
                })
                .collect();
            Some(InheritedSlideText {
                text_box,
                paragraphs: lines,
                spans,
            })
        })
        .collect()
}
pub(crate) struct SlideTextBox {
    pub order: usize,
    pub hidden: bool,
    pub lines: std::ops::Range<usize>,
    pub bounds: [f32; 4],
    pub rotation: f32,
    pub center: [f32; 2],
    pub group: TextGroupTransform,
    pub font_scale: f32,
    pub wrap: bool,
    pub vertical_text: Option<SlideVerticalText>,
    pub clip_horizontal: bool,
    pub clip_vertical: bool,
    pub vertical_anchor: f32,
    pub center_text_block: bool,
    pub paragraphs: Vec<SlideParagraphLayout>,
}

#[derive(Clone, Copy)]
pub(crate) enum SlideVerticalText {
    EastAsian,
    Stacked { right_to_left: bool },
}

impl SlideVerticalText {
    fn from_xml(direction: Option<&str>) -> Option<Self> {
        match direction {
            Some("eaVert") => Some(Self::EastAsian),
            Some("wordArtVert") => Some(Self::Stacked {
                right_to_left: false,
            }),
            Some("wordArtVertRtl") => Some(Self::Stacked {
                right_to_left: true,
            }),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct SlideParagraphLayout {
    pub alignment: Option<cosmic_text::Align>,
    pub distributed: bool,
    pub format: crate::model::ParagraphFormat,
    pub before: Option<DrawingTextMeasure>,
    pub after: Option<DrawingTextMeasure>,
    pub bullet: Option<SlideBullet>,
}

fn slide_autofit<'a>(
    bodies: impl IntoIterator<Item = &'a Element>,
    paragraphs: &mut [SlideParagraphLayout],
) -> f32 {
    let fit = bodies.into_iter().find_map(|body| {
        body.elements().find(|child| {
            child.namespace_uri() == Some(A)
                && matches!(child.local(), "noAutofit" | "normAutofit" | "spAutoFit")
        })
    });
    let Some(fit) = fit.filter(|fit| fit.local() == "normAutofit") else {
        return 1.;
    };
    let percentage = |attribute, min| {
        fit.attr(attribute)
            .and_then(super::colors::drawing_percentage)
            .filter(|value| (min..=1.).contains(value))
            .map(|value| value as f32)
    };
    if let Some(reduction) = percentage("lnSpcReduction", 0.) {
        use crate::model::ParagraphLineSpacing::Multiple;
        for paragraph in paragraphs {
            if let Some(Multiple(ratio)) = paragraph.format.line {
                paragraph.format.line = Some(Multiple((ratio - reduction).max(0.001)));
            }
        }
    }
    percentage("fontScale", 0.01).unwrap_or(1.)
}

#[derive(Clone)]
pub(crate) struct SlideBullet {
    pub marker: SlideBulletMarker,
    pub font: Option<String>,
    pub color: Option<[u8; 3]>,
    pub size: Option<DrawingTextMeasure>,
    pub left_margin: Option<f32>,
    pub indent: Option<f32>,
}

impl SlideBullet {
    pub(crate) fn from_character(character: char) -> Self {
        Self {
            marker: SlideBulletMarker::Text(character.to_string()),
            font: None,
            color: None,
            size: None,
            left_margin: None,
            indent: None,
        }
    }
}

#[derive(Clone)]
pub(crate) enum SlideBulletMarker {
    Text(String),
    Image(std::sync::Arc<crate::pictures::RasterImage>),
}

struct SlideBulletImages<'a> {
    package: &'a Package,
    parts: [Option<String>; 4],
    decoded: SlideImages,
    colors: &'a ThemeColors<'a>,
}

impl<'a> SlideBulletImages<'a> {
    fn for_slide(package: &'a Package, part: &str, colors: &'a ThemeColors<'a>) -> Self {
        let layout = related_part(package, part, "slideLayout");
        let master = layout
            .as_deref()
            .and_then(|layout| related_part(package, layout, "slideMaster"));
        Self {
            package,
            colors,
            parts: [Some(part.into()), layout, master, Some(PRESENTATION.into())],
            decoded: SlideImages::new(),
        }
    }

    fn get(&mut self, property: usize, bullet: &Element) -> Option<SlideBulletMarker> {
        let slot = match property {
            0..=2 => 0,
            3..=4 => 1,
            5..=8 => 2,
            _ => 3,
        };
        let source = self.parts[slot].as_deref()?;
        let rels = self.package.get(&relationship_part(source)).ok()?;
        let target = embedded_image_part(&rels, source, bullet)?;
        cached_slide_image(
            &mut self.decoded,
            self.package,
            &target,
            [0; 4],
            [false; 2],
            bullet,
            |color| self.colors.resolve_alpha(color, None),
        )
        .map(SlideBulletMarker::Image)
    }
}

type SlideParagraphProperties<'a> = [Option<&'a Element>; 11];

fn slide_paragraph_level(direct: Option<&Element>) -> usize {
    direct
        .and_then(|props| props.attr("lvl")?.parse::<usize>().ok())
        .filter(|level| *level < 9)
        .unwrap_or(0)
}

fn slide_paragraph_properties<'a>(
    paragraph: &'a Element,
    list_style: Option<&'a Element>,
    inherited: [Option<&'a Element>; 4],
) -> SlideParagraphProperties<'a> {
    let direct = paragraph.child_ns("pPr", A);
    let level = slide_paragraph_level(direct);
    let level_name = [
        "lvl1pPr", "lvl2pPr", "lvl3pPr", "lvl4pPr", "lvl5pPr", "lvl6pPr", "lvl7pPr", "lvl8pPr",
        "lvl9pPr",
    ][level];
    let mut properties = [None; 11];
    properties[0] = direct;
    for (pair, list) in properties[1..]
        .chunks_exact_mut(2)
        .zip(std::iter::once(list_style).chain(inherited))
    {
        pair[0] = list.and_then(|list| list.child_ns(level_name, A));
        pair[1] = list.and_then(|list| list.child_ns("defPPr", A));
    }
    properties
}

fn slide_text_alignment(value: Option<&str>) -> Option<cosmic_text::Align> {
    use cosmic_text::Align;
    match value {
        Some("l" | "dist") => Some(Align::Left),
        Some("ctr") => Some(Align::Center),
        Some("r") => Some(Align::Right),
        Some("just") => Some(Align::Justified),
        _ => None,
    }
}

fn slide_text_indent(properties: SlideParagraphProperties<'_>) -> crate::model::ParagraphIndent {
    let points = |name, signed| {
        properties
            .iter()
            .flatten()
            .find_map(|props| props.attr(name))
            .and_then(|value| super::shapes::drawing_text_offset(value, signed))
            .unwrap_or(0.)
    };
    crate::model::ParagraphIndent {
        left: points("marL", false),
        right: points("marR", false),
        first_line: points("indent", true),
        ..Default::default()
    }
}

fn placeholder(shape: &Element) -> Option<&Element> {
    shape
        .child_ns("nvSpPr", P)
        .and_then(|props| props.child_ns("nvPr", P))
        .and_then(|props| props.child_ns("ph", P))
}

fn placeholder_index(ph: &Element) -> Option<u32> {
    ph.attr("idx")
        .unwrap_or("0")
        .parse()
        .ok()
        .filter(|index| *index != u32::MAX)
}

fn find_placeholder(root: &Element, matches: impl Fn(&Element) -> bool) -> Option<&Element> {
    root.child_ns("cSld", P)?
        .child_ns("spTree", P)?
        .elements()
        .filter(|shape| shape.namespace_uri() == Some(P) && shape.local() == "sp")
        .find(|shape| placeholder(shape).is_some_and(&matches))
}

fn master_style_for<'a>(
    shape: &Element,
    layout: Option<&Element>,
    styles: Option<&'a Element>,
) -> Option<&'a Element> {
    let kind = placeholder(shape).map(|ph| {
        ph.attr("type")
            .or_else(|| layout.and_then(placeholder)?.attr("type"))
            .unwrap_or("obj")
    });
    let name = match kind {
        Some("title" | "ctrTitle") => "titleStyle",
        Some("body" | "subTitle" | "obj") => "bodyStyle",
        _ => "otherStyle",
    };
    styles?.child_ns(name, P)
}

fn inherited_list_styles<'a>(
    shape: &Element,
    ancestors: [Option<&'a Element>; 2],
    context: SlideTextContext<'a>,
) -> [Option<&'a Element>; 4] {
    let master_styles = context
        .theme
        .and_then(|theme| theme.master.as_ref()?.child_ns("txStyles", P));
    let [layout, master] =
        ancestors.map(|shape| shape?.child_ns("txBody", P)?.child_ns("lstStyle", A));
    [
        layout,
        master,
        master_style_for(shape, ancestors[0], master_styles),
        context.default_text,
    ]
}

#[derive(Clone, Copy)]
pub(crate) struct DrawingListNumber<'a> {
    scheme: &'a str,
    start: u32,
    value: u32,
}

pub(super) fn drawing_list_start(value: &str) -> Option<u32> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|n| (1..=32_767).contains(n))
}

impl<'a> DrawingListNumber<'a> {
    pub(crate) fn advance(slot: &mut Option<Self>, scheme: &'a str, start: Option<u32>) -> u32 {
        let number = slot
            .filter(|prior| {
                prior.scheme == scheme && start.is_none_or(|start| prior.start == start)
            })
            .map_or_else(
                || Self {
                    scheme,
                    start: start.unwrap_or(1),
                    value: start.unwrap_or(1),
                },
                |prior| Self {
                    value: prior.value.saturating_add(1),
                    ..prior
                },
            );
        *slot = Some(number);
        number.value
    }
}

pub(crate) fn numbered_marker(scheme: &str, value: u32) -> Option<String> {
    let digits = |zero: char| {
        value
            .to_string()
            .bytes()
            .map(|digit| char::from_u32(u32::from(zero) + u32::from(digit - b'0')).unwrap())
            .collect::<String>()
    };
    match scheme {
        "arabicDbPlain" => return Some(digits('０')),
        "circleNumDbPlain" => {
            let code = match value {
                0 => Some(0x24ea),
                1..=20 => Some(0x2460 + value - 1),
                21..=35 => Some(0x3251 + value - 21),
                36..=50 => Some(0x32b1 + value - 36),
                _ => None,
            };
            return Some(
                code.and_then(char::from_u32)
                    .map_or_else(|| format!("({value})"), |marker| marker.to_string()),
            );
        }
        _ => {}
    }
    let (han, punctuation) = match scheme {
        "ea1ChsPlain" => (Some("simplified"), ""),
        "ea1ChsPeriod" => (Some("simplified"), "."),
        "ea1ChtPlain" => (Some("traditional"), ""),
        "ea1ChtPeriod" => (Some("traditional"), "."),
        "ea1JpnKorPlain" => (Some("japanese"), ""),
        "ea1JpnKorPeriod" => (Some("japanese"), "."),
        "ea1JpnChsDbPeriod" => (Some("japanese"), "．"),
        _ => (None, ""),
    };
    if let Some(style) = han {
        let mut label = han_number(value, style);
        label.push_str(punctuation);
        return Some(label);
    }
    let (kind, suffix) = ["ParenBoth", "ParenR", "Period", "Plain"]
        .into_iter()
        .find_map(|suffix| Some((scheme.strip_suffix(suffix)?, suffix)))?;
    let label = match kind {
        "arabic" => value.to_string(),
        "thaiNum" => digits('๐'),
        "hindiNum" => digits('०'),
        "alphaLc" | "alphaUc" => {
            let alphabet = if kind == "alphaLc" { b'a' } else { b'A' };
            let index = value - 1;
            char::from(alphabet + (index % 26) as u8)
                .to_string()
                .repeat((index / 26 + 1).min(1261) as usize)
        }
        "romanLc" | "romanUc" => {
            let mut remaining = value.min(32_767);
            let mut roman = String::new();
            for (amount, symbol) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                roman.push_str(&symbol.repeat((remaining / amount) as usize));
                remaining %= amount;
            }
            if kind == "romanLc" {
                roman.to_ascii_lowercase()
            } else {
                roman
            }
        }
        _ => return None,
    };
    Some(match suffix {
        "ParenBoth" => format!("({label})"),
        "ParenR" => format!("{label})"),
        "Period" => format!("{label}."),
        _ => label,
    })
}

fn han_number(value: u32, style: &str) -> String {
    const DIGITS: [char; 10] = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    const UNITS: [&str; 4] = ["", "十", "百", "千"];
    let chinese = style != "japanese";
    let large_units = match style {
        "traditional" => ["", "萬", "億"],
        "simplified" => ["", "万", "亿"],
        _ => ["", "万", "億"],
    };
    let mut label = String::new();
    let mut zero_pending = false;
    for (group, large_unit) in [value % 10_000, value / 10_000 % 10_000, value / 100_000_000]
        .into_iter()
        .zip(large_units)
        .rev()
    {
        if group == 0 {
            zero_pending |= !label.is_empty();
            continue;
        }
        zero_pending |= !label.is_empty() && group < 1000;
        let mut remaining = group;
        for (power, unit) in [1, 10, 100, 1000].into_iter().zip(UNITS).rev() {
            let digit = remaining / power;
            remaining %= power;
            if digit == 0 {
                zero_pending |= !label.is_empty() && remaining != 0;
                continue;
            }
            if chinese && zero_pending {
                label.push(DIGITS[0]);
            }
            zero_pending = false;
            if digit != 1 || power == 1 || (chinese && !(power == 10 && label.is_empty())) {
                label.push(DIGITS[digit as usize]);
            }
            label.push_str(unit);
        }
        label.push_str(large_unit);
    }
    label
}

pub(super) fn drawing_bullet_size(size: &Element) -> Option<DrawingTextMeasure> {
    let value = size.attr("val")?;
    match size.local() {
        "buSzPct" => super::colors::drawing_percentage(value)
            .filter(|ratio| (0.25..=4.).contains(ratio))
            .map(|ratio| DrawingTextMeasure::Ratio(ratio as f32)),
        "buSzPts" => value
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|points| (100..=400_000).contains(points))
            .map(|points| DrawingTextMeasure::Points(points as f32 / 100.)),
        _ => None,
    }
}

fn slide_text_spacing(
    properties: SlideParagraphProperties<'_>,
) -> (
    Option<crate::model::ParagraphLineSpacing>,
    Option<DrawingTextMeasure>,
    Option<DrawingTextMeasure>,
) {
    let child = |name| {
        properties
            .iter()
            .flatten()
            .find_map(|props| props.child_ns(name, A))
    };
    (
        child("lnSpc").and_then(super::shapes::drawing_line_spacing),
        child("spcBef").and_then(super::shapes::drawing_text_measure),
        child("spcAft").and_then(super::shapes::drawing_text_measure),
    )
}

fn slide_paragraph_layout<'a>(
    paragraph: &'a Element,
    list_style: Option<&'a Element>,
    inherited: [Option<&'a Element>; 4],
    numbers: &mut [Option<DrawingListNumber<'a>>; 9],
    colors: &ThemeColors<'_>,
    images: &mut SlideBulletImages<'_>,
) -> SlideParagraphLayout {
    let properties = slide_paragraph_properties(paragraph, list_style, inherited);
    resolve_slide_paragraph_layout(properties, numbers, colors, images)
}

fn resolve_slide_paragraph_layout<'a>(
    properties: SlideParagraphProperties<'a>,
    numbers: &mut [Option<DrawingListNumber<'a>>; 9],
    colors: &ThemeColors<'_>,
    images: &mut SlideBulletImages<'_>,
) -> SlideParagraphLayout {
    let attribute = |name| {
        properties
            .iter()
            .flatten()
            .find_map(|props| props.attr(name))
    };
    let bullet = properties
        .iter()
        .copied()
        .enumerate()
        .find_map(|(index, props)| {
            props?
                .elements()
                .find(|item| {
                    item.namespace_uri() == Some(A)
                        && matches!(item.local(), "buNone" | "buChar" | "buAutoNum" | "buBlip")
                })
                .map(|bullet| (index, bullet))
        });
    let level = slide_paragraph_level(properties[0]);
    numbers[level + 1..].fill(None);
    let marker = match bullet {
        Some((_, bullet)) if bullet.local() == "buAutoNum" => {
            bullet.attr("type").and_then(|scheme| {
                let start = bullet.attr("startAt").and_then(drawing_list_start);
                let value = DrawingListNumber::advance(&mut numbers[level], scheme, start);
                numbered_marker(scheme, value).map(SlideBulletMarker::Text)
            })
        }
        _ => {
            numbers[level] = None;
            match bullet {
                Some((_, bullet)) if bullet.local() == "buChar" => bullet
                    .attr("char")
                    .filter(|text| !text.is_empty())
                    .map(|text| SlideBulletMarker::Text(text.into())),
                Some((index, bullet)) if bullet.local() == "buBlip" => images.get(index, bullet),
                _ => None,
            }
        }
    };
    let (line, before, after) = slide_text_spacing(properties);
    SlideParagraphLayout {
        alignment: slide_text_alignment(attribute("algn")),
        distributed: attribute("algn") == Some("dist"),
        before,
        after,
        bullet: marker.map(|marker| {
            let choice = |names: &[&str]| {
                properties
                    .iter()
                    .flatten()
                    .find_map(|props| names.iter().find_map(|name| props.child_ns(name, A)))
            };
            let font = choice(&["buFontTx", "buFont"])
                .and_then(|font| font.attr("typeface"))
                .and_then(|font| colors.font(font, None))
                .map(String::from);
            let color = choice(&["buClrTx", "buClr"])
                .filter(|color| color.local() == "buClr")
                .and_then(|color| colors.resolve(color.elements().next()?, None))
                .map(to_rgb);
            let size = choice(&["buSzTx", "buSzPct", "buSzPts"]).and_then(drawing_bullet_size);
            SlideBullet {
                marker,
                font,
                color,
                size,
                left_margin: attribute("marL")
                    .and_then(|value| super::shapes::drawing_text_offset(value, false)),
                indent: attribute("indent")
                    .and_then(|value| super::shapes::drawing_text_offset(value, true)),
            }
        }),
        format: crate::model::ParagraphFormat {
            line,
            kinsoku: match attribute("eaLnBrk") {
                Some("1" | "true") => Some(true),
                Some("0" | "false") => Some(false),
                _ => None,
            },
            indent: slide_text_indent(properties),
            tabs: super::shapes::drawing_text_tabs(
                properties
                    .iter()
                    .flatten()
                    .find_map(|props| props.child_ns("tabLst", A)),
            ),
            drawing_tab_interval: attribute("defTabSz")
                .and_then(|value| super::shapes::drawing_text_offset(value, false))
                .filter(|size| *size > 0.),
            ..Default::default()
        },
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TextGroupTransform {
    pub scale: f32,
    pub rotation: f32,
    pub origin: [f32; 2],
    pub(crate) group_affine: Option<SlideAffineTransform>,
    hidden: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct SlideAffineTransform {
    pub(crate) linear: [f32; 4],
    origin: [f32; 2],
}

impl SlideAffineTransform {
    fn rotation_scale(rotation: f32, [sx, sy]: [f32; 2], origin: [f32; 2]) -> Self {
        let (sin, cos) = crate::layout::rotation_trig(rotation);
        Self {
            linear: [cos * sx, -sin * sy, sin * sx, cos * sy],
            origin,
        }
    }

    fn map_vector(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [a, b, c, d] = self.linear;
        [a * x + b * y, c * x + d * y]
    }

    pub(crate) fn map(self, point: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.map_vector(point);
        [x + self.origin[0], y + self.origin[1]]
    }

    fn compose(self, local: Self) -> Option<Self> {
        let [a, b, c, d] = local.linear;
        let [a, c] = self.map_vector([a, c]);
        let [b, d] = self.map_vector([b, d]);
        let linear = [a, b, c, d];
        let origin = self.map(local.origin);
        let det = a * d - b * c;
        (det.is_finite() && det != 0. && origin.into_iter().all(f32::is_finite))
            .then_some(Self { linear, origin })
    }

    fn about(center: [f32; 2], rotation: f32, scale: [f32; 2]) -> Self {
        let mut local = Self::rotation_scale(rotation, scale, [0.; 2]);
        let [x, y] = local.map_vector(center);
        local.origin = [center[0] - x, center[1] - y];
        local
    }

    pub(crate) fn rotate_about(self, center: [f32; 2], rotation: f32) -> Option<Self> {
        self.compose(Self::about(center, rotation, [1.; 2]))
    }

    pub(crate) fn minimum_scale(self) -> f32 {
        let [a, b, c, d] = self.linear;
        (a * d - b * c).abs() / a.hypot(b).hypot(c.hypot(d))
    }
}

struct SlideGroupGeometry {
    offset: [f32; 2],
    extent: [f32; 2],
    child_offset: [f32; 2],
    scale: [f32; 2],
    rotation: f32,
    flips: [bool; 2],
}

impl SlideGroupGeometry {
    fn read(node: &Element) -> Option<Self> {
        let transform = node.child_ns("grpSpPr", P)?.child_ns("xfrm", A)?;
        let pair = |name, x, y| {
            let child = transform.child_ns(name, A)?;
            Some([text_points(child.attr(x)?)?, text_points(child.attr(y)?)?])
        };
        let offset = pair("off", "x", "y")?;
        let extent = pair("ext", "cx", "cy")?;
        let child_offset = pair("chOff", "x", "y")?;
        let child_extent = pair("chExt", "cx", "cy")?;
        if extent
            .into_iter()
            .chain(child_extent)
            .any(|size| size <= 0.)
        {
            return None;
        }
        Some(Self {
            offset,
            extent,
            child_offset,
            scale: [extent[0] / child_extent[0], extent[1] / child_extent[1]],
            rotation: super::drawing_rotation_degrees(text_angle(transform.attr("rot"))?),
            flips: ["flipH", "flipV"]
                .map(|key| super::pictures::picture_flip(Some(transform), key)),
        })
    }

    fn affine(&self) -> SlideAffineTransform {
        let [w, h] = self.extent;
        let [x, y] = self.offset;
        let [child_x, child_y] = self.child_offset;
        let [sx, sy] = self.scale;
        let [flip_x, flip_y] = self.flips;
        let (sign_x, sign_y) = (if flip_x { -1. } else { 1. }, if flip_y { -1. } else { 1. });
        let mut transform = SlideAffineTransform::rotation_scale(
            self.rotation,
            [sign_x * sx, sign_y * sy],
            [0.; 2],
        );
        let (sin, cos) = crate::layout::rotation_trig(self.rotation);
        let dx = (-child_x * sx - w / 2.) * sign_x;
        let dy = (-child_y * sy - h / 2.) * sign_y;
        transform.origin = [
            x + w / 2. + cos * dx - sin * dy,
            y + h / 2. + sin * dx + cos * dy,
        ];
        transform
    }
}

fn text_points(value: &str) -> Option<f32> {
    let emu = value.parse::<i64>().ok()?;
    Some(emu as f32 / 12_700.)
}

fn text_angle(value: Option<&str>) -> Option<i64> {
    value
        .unwrap_or("0")
        .trim()
        .parse::<i32>()
        .ok()
        .map(i64::from)
}

impl TextGroupTransform {
    pub fn map_scaled(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = crate::layout::rotation_trig(self.rotation);
        [
            self.origin[0] + cos * x - sin * y,
            self.origin[1] + sin * x + cos * y,
        ]
    }

    fn rotated_frame(self, frame: &Element) -> Option<Self> {
        let transform = frame.child_ns("xfrm", P)?;
        let angle = text_angle(transform.attr("rot"))?.rem_euclid(21_600_000);
        if angle == 0 {
            return Some(self);
        }
        let off = transform.child_ns("off", A)?;
        let ext = transform.child_ns("ext", A)?;
        let center = [
            (text_points(off.attr("x")?)? + text_points(ext.attr("cx")?)? / 2.) * self.scale,
            (text_points(off.attr("y")?)? + text_points(ext.attr("cy")?)? / 2.) * self.scale,
        ];
        let old_center = self.map_scaled(center);
        let mut rotated = Self {
            scale: self.scale,
            rotation: (self.rotation + angle as f32 / 60_000.).rem_euclid(360.),
            origin: [0.; 2],
            group_affine: None,
            hidden: self.hidden,
        };
        let new_center = rotated.map_scaled(center);
        rotated.origin = [old_center[0] - new_center[0], old_center[1] - new_center[1]];
        Some(rotated)
    }

    fn graphic_frame(self, frame: &Element) -> Option<Self> {
        let transform = frame.child_ns("xfrm", P);
        let table = slide_table(frame).is_some();
        let [flip_x, flip_y] =
            ["flipH", "flipV"].map(|axis| table && super::pictures::picture_flip(transform, axis));
        if self.group_affine.is_none() && !flip_x && !flip_y {
            return Some(self.rotated_frame(frame).unwrap_or(self));
        }
        if !table && slide_chart_reference(frame).is_none() {
            return None;
        }
        let transform = transform?;
        let [x, y, w, h] = shape_bounds(transform)?.map(|value| value as f32);
        let local = SlideAffineTransform::about(
            [x + w / 2., y + h / 2.],
            super::drawing_rotation_degrees(text_angle(transform.attr("rot"))?),
            [if flip_x { -1. } else { 1. }, if flip_y { -1. } else { 1. }],
        );
        let affine = self
            .group_affine
            .unwrap_or_else(|| self.affine())
            .compose(local)?;
        Some(Self {
            scale: 1.,
            rotation: 0.,
            origin: [0.; 2],
            group_affine: Some(affine),
            hidden: self.hidden,
        })
    }

    fn nested(self, geometry: &SlideGroupGeometry) -> Option<Self> {
        let [scale_x, scale_y] = geometry.scale;
        if geometry.flips != [false; 2] || (scale_x - scale_y).abs() > scale_x * 1e-6 {
            return None;
        }
        let origin = self.map_scaled(geometry.affine().origin.map(|value| value * self.scale));
        let scale = scale_x * self.scale;
        if !scale.is_finite() || scale <= 0. || !origin.iter().all(|value| value.is_finite()) {
            return None;
        }
        Some(Self {
            scale,
            rotation: (self.rotation + geometry.rotation).rem_euclid(360.),
            origin,
            group_affine: None,
            hidden: self.hidden,
        })
    }

    fn affine(self) -> SlideAffineTransform {
        SlideAffineTransform::rotation_scale(self.rotation, [self.scale; 2], self.origin)
    }
}

fn slide_shapes(root: &Element) -> Vec<(&Element, TextGroupTransform)> {
    let mut shapes = Vec::new();
    if let Some(tree) = root
        .child_ns("cSld", P)
        .and_then(|common| common.child_ns("spTree", P))
    {
        slide_scene_shapes(
            tree,
            TextGroupTransform {
                scale: 1.,
                rotation: 0.,
                origin: [0.; 2],
                group_affine: None,
                hidden: false,
            },
            &mut shapes,
        );
    }
    shapes
}

fn drawing_nonvisual(shape: &Element) -> Option<&Element> {
    let name = match shape.local() {
        "sp" => "nvSpPr",
        "pic" => "nvPicPr",
        "cxnSp" => "nvCxnSpPr",
        "graphicFrame" => "nvGraphicFramePr",
        "grpSp" => "nvGrpSpPr",
        _ => return None,
    };
    shape.child_ns(name, P)
}

pub(crate) struct SlideEditableObject {
    pub picture: bool,
    pub id: u32,
    pub label: String,
    pub guides: Vec<(&'static str, i32)>,
    pub bounds: [f64; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideShapeCoordinate {
    Left,
    Top,
    Width,
    Height,
}

impl SlideShapeCoordinate {
    pub(crate) const ALL: [Self; 4] = [Self::Left, Self::Top, Self::Width, Self::Height];

    fn attribute(self) -> (&'static str, &'static str) {
        match self {
            Self::Left => ("off", "x"),
            Self::Top => ("off", "y"),
            Self::Width => ("ext", "cx"),
            Self::Height => ("ext", "cy"),
        }
    }

    pub(crate) fn value(self, bounds: [f64; 4]) -> f64 {
        bounds[self as usize]
    }
}

impl std::fmt::Display for SlideShapeCoordinate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Left => "左",
            Self::Top => "上",
            Self::Width => "幅",
            Self::Height => "高さ",
        })
    }
}

fn shape_bounds(transform: &Element) -> Option<[f64; 4]> {
    let mut bounds = [0.; 4];
    for (coordinate, value) in SlideShapeCoordinate::ALL.into_iter().zip(&mut bounds) {
        let (child, attr) = coordinate.attribute();
        *value = transform
            .child_ns(child, A)?
            .attr(attr)?
            .parse::<i64>()
            .ok()? as f64
            / 12_700.;
    }
    Some(bounds)
}

fn slide_shape_id(shape: &Element) -> Option<u32> {
    drawing_nonvisual(shape)?
        .child_ns("cNvPr", P)?
        .attr("id")?
        .parse()
        .ok()
}

pub(crate) fn slide_editable_objects(doc: &Document, index: usize) -> Vec<SlideEditableObject> {
    let Some((package, part)) = slide_source(doc, index) else {
        return Vec::new();
    };
    let Ok(root) = package.get(part) else {
        return Vec::new();
    };
    slide_shapes(&root)
        .into_iter()
        .filter_map(|(shape, _)| {
            let id = slide_shape_id(shape)?;
            let mut bounds = shape_bounds(slide_object_transform(shape)?)?;
            if let Some(table) = slide_table(shape) {
                for (index, axis) in [SlideShapeCoordinate::Width, SlideShapeCoordinate::Height]
                    .into_iter()
                    .enumerate()
                {
                    bounds[index + 2] =
                        table_axis(table, axis)?.into_iter().sum::<i64>() as f64 / 12_700.;
                }
            }
            if bounds[2] <= 0. || bounds[3] <= 0. {
                return None;
            }
            let mut guides = Vec::new();
            if matches!(shape.local(), "sp" | "cxnSp") {
                let geometry = super::shapes::parse_geometry(
                    shape.child_ns("spPr", P)?,
                    [bounds[2] as f32, bounds[3] as f32],
                )
                .ok()?;
                guides = super::standard_preset_adjustments(&geometry);
                if let ShapeGeometry::AdjustedPreset { adjustments, .. } = &geometry {
                    for (key, value) in &mut guides {
                        *value = adjustments.get(*key).copied().unwrap_or(*value);
                    }
                }
            }
            let name = drawing_nonvisual(shape)?
                .child_ns("cNvPr", P)?
                .attr("name")
                .unwrap_or("図形");
            Some(SlideEditableObject {
                picture: replaceable_picture(shape),
                id,
                label: format!("{name} ({id})"),
                guides,
                bounds,
            })
        })
        .collect()
}

fn slide_object_transform(shape: &Element) -> Option<&Element> {
    match shape.local() {
        "sp" | "cxnSp" | "pic" => shape.child_ns("spPr", P)?.child_ns("xfrm", A),
        "graphicFrame" => shape.child_ns("xfrm", P),
        _ => None,
    }
}

fn table_axis_kind(axis: SlideShapeCoordinate) -> (&'static str, &'static str) {
    if axis == SlideShapeCoordinate::Width {
        ("gridCol", "w")
    } else {
        ("tr", "h")
    }
}

fn table_axis(table: &Element, axis: SlideShapeCoordinate) -> Option<Vec<i64>> {
    let parent = if axis == SlideShapeCoordinate::Width {
        table.child_ns("tblGrid", A)?
    } else {
        table
    };
    let (name, attr) = table_axis_kind(axis);
    let dimensions: Vec<i64> = parent
        .elements()
        .filter(|element| element.namespace_uri() == Some(A) && element.local() == name)
        .map(|element| {
            element
                .attr(attr)?
                .parse::<i64>()
                .ok()
                .filter(|&value| value > 0 && value <= i64::from(i32::MAX))
        })
        .collect::<Option<_>>()?;
    (!dimensions.is_empty()).then_some(dimensions)
}

fn resize_table_axis(frame: &mut Element, axis: SlideShapeCoordinate, units: i64) -> Result<bool> {
    let Some(table) = frame
        .child_ns_mut("graphic", A)
        .and_then(|graphic| graphic.child_ns_mut("graphicData", A))
        .and_then(|data| data.child_ns_mut("tbl", A))
    else {
        return Ok(false);
    };
    let dimensions = table_axis(table, axis).ok_or("表の行列寸法が不正です")?;
    let total = dimensions.iter().sum::<i64>();
    if total == units {
        return Ok(false);
    }
    let parent = if axis == SlideShapeCoordinate::Width {
        table
            .child_ns_mut("tblGrid", A)
            .ok_or("表に列がありません")?
    } else {
        table
    };
    let (name, attr) = table_axis_kind(axis);
    let mut offset = 0_i128;
    let mut previous = 0_i128;
    for (entry, extent) in parent
        .elements_mut()
        .filter(|element| element.namespace_uri() == Some(A) && element.local() == name)
        .zip(dimensions)
    {
        offset += i128::from(extent) * i128::from(units);
        let edge = (offset + i128::from(total) / 2) / i128::from(total);
        if edge <= previous {
            return Err("すべての行・列を収めるには表の寸法が小さすぎます".into());
        }
        entry.set(attr, &(edge - previous).to_string());
        previous = edge;
    }
    Ok(true)
}

fn slide_source(doc: &Document, index: usize) -> Option<(&Package, &str)> {
    let Content::Slides(slides) = &doc.content else {
        return None;
    };
    Some((
        doc.package.as_deref()?,
        slides.get(index)?.source_part.as_deref()?,
    ))
}

pub(crate) fn edit_slide_preset_guide(
    doc: &mut Document,
    index: usize,
    id: u32,
    key: &str,
    value: i32,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let editable = slide_editable_objects(doc, index)
        .into_iter()
        .filter(|shape| shape.id == id && shape.guides.iter().any(|&(name, _)| name == key))
        .count()
        == 1;
    if !editable {
        return Err("調整できる図形が見つかりません".into());
    }
    let (package, part) = slide_source(doc, index).ok_or("元のスライドがありません")?;
    let part = part.to_owned();
    let mut root = package.get(&part)?;
    let props = editable_slide_object(&mut root, id)?
        .child_ns_mut("spPr", P)
        .ok_or("図形が見つかりません")?;
    let bounds = props
        .child_ns("xfrm", A)
        .and_then(shape_bounds)
        .ok_or("図形の寸法が不正です")?;
    let size = [bounds[2] as f32, bounds[3] as f32];
    let preset = props
        .child_ns_mut("prstGeom", A)
        .ok_or("図形の定義がありません")?;
    let mut source = CustomShapeSource {
        xml: String::from_utf8(preset.bytes()).expect("XML serializer emits UTF-8"),
        size,
    };
    let Some(geometry) = super::override_preset_guide(&mut source, key, value)? else {
        return Ok(false);
    };
    crate::shapes::paths_for_size(&geometry, size[0], size[1])?;
    *preset = super::xml::parse(source.xml.as_bytes())?;
    put_edited_slide(doc, &part, &root);
    Ok(true)
}

fn editable_slide_object(root: &mut Element, id: u32) -> Result<&mut Element> {
    fn find(tree: &mut Element, id: u32) -> Option<&mut Element> {
        for shape in tree
            .elements_mut()
            .filter(|shape| shape.namespace_uri() == Some(P))
        {
            if shape.local() == "grpSp" {
                if let Some(found) = find(shape, id) {
                    return Some(found);
                }
            } else if slide_shape_id(shape) == Some(id) {
                return Some(shape);
            }
        }
        None
    }
    root.child_ns_mut("cSld", P)
        .and_then(|root| root.child_ns_mut("spTree", P))
        .and_then(|tree| find(tree, id))
        .ok_or_else(|| "図形が見つかりません".into())
}

fn put_edited_slide(doc: &mut Document, part: &str, root: &Element) {
    std::sync::Arc::make_mut(doc.package.as_mut().expect("source package")).put(part, root);
    doc.dirty = true;
}

fn replaceable_picture(shape: &Element) -> bool {
    shape.local() == "pic"
        && shape.child_ns("nvPicPr", P).and_then(|nv| nv.child_ns("nvPr", P))
            .is_some_and(|nv| nv.elements().all(|e| e.local() == "ph"))
        && shape.child_ns("blipFill", P).and_then(|f| f.child_ns("blip", A))
            .is_some_and(|b| b.attr("r:embed").is_some() && b.attr("r:link").is_none()
                && b.child_ns("extLst", A).is_none_or(|ext| {
                    // Office may store an alternative SVG or an editable image here.
                    ext.elements().all(|e| e.elements().all(|v| v.local() == "useLocalDpi"))
                }))
}

/// Attach a standalone image so the deck does not depend on the source workbook.
pub(crate) fn put_slide_picture(
    doc: &mut Document,
    index: usize,
    data: Vec<u8>,
    chart: bool,
    replace: Option<u32>,
) -> Result<u32> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if doc.path.as_ref().and_then(|p| p.extension()).is_some_and(|e| e.eq_ignore_ascii_case("ppt")) {
        return Err("画像を追加するには、先に PPTX で別名保存してください".into());
    }
    let (w, h) = crate::pictures::dimensions(&data)?;
    let (ext, mime) = if data.starts_with(b"\x89PNG") {
        ("png", "image/png")
    } else {
        ("jpg", "image/jpeg")
    };
    // A new slide has no package part until serialization. Adopt just the
    // generated part references, keeping the live editor text and notes.
    let generated = if slide_source(doc, index).is_none() {
        Some(read(write(doc)?)?)
    } else {
        None
    };
    let (source, part) = slide_source(generated.as_ref().unwrap_or(doc), index)
        .ok_or("スライドが見つかりません")?;
    let mut root = source.get(part)?;
    let mut ids = Vec::new();
    root.all("cNvPr", &mut ids);
    let used = ids.iter().filter_map(|e| e.attr("id")?.parse::<u32>().ok())
        .collect::<std::collections::HashSet<_>>();
    let id = (1..=u32::MAX).find(|n| !used.contains(n)).ok_or("図形番号が不足しています")?;
    let path = relationship_part(part);
    let mut rels = if source.parts.contains_key(&path) {
        source.get(&path)?
    } else {
        Element::new("Relationships").with("xmlns", OPC_REL)
    };
    let rid = (1..).map(|n| format!("rId{n}"))
        .find(|id| !rels.elements().any(|e| e.attr("Id") == Some(id))).unwrap();
    let media = (1..).map(|n| format!("ppt/media/wxele-picture-{n}.{ext}"))
        .find(|name| !source.parts.contains_key(name)).unwrap();
    rels.push(rels.new_child("Relationship").with("Id", &rid)
        .with("Type", &format!("{R}/image")).with("Target", &format!("/{media}")));
    let previous = if let Some(target) = replace {
        if ids.iter().filter(|e| e.attr("id").and_then(|v| v.parse::<u32>().ok()) == Some(target)).count() != 1 {
            return Err("画像を一意に特定できません".into());
        }
        let shape = editable_slide_object(&mut root, target)?;
        if !replaceable_picture(shape) {
            return Err("差し替え可能な埋め込み画像を選んでください".into());
        }
        let fill = shape.child_ns_mut("blipFill", P).ok_or("画像がありません")?;
        embedded_image_part(&rels, part, fill)
            .filter(|p| p.starts_with("ppt/media/") && source.parts.contains_key(p))
            .ok_or("元の画像を確認できません")?;
        let blip = fill.child_ns_mut("blip", A).ok_or("画像がありません")?;
        let old = blip.attr("r:embed").ok_or("埋め込み画像がありません")?.to_owned();
        blip.set("r:embed", &rid);
        Some(old)
    } else {
        let sw = f64::from(doc.slide_size.width);
        let sh = f64::from(doc.slide_size.height);
        let scale = (sw * 0.9 / f64::from(w)).min(sh * 0.7 / f64::from(h));
        let cx = (f64::from(w) * scale).round().max(1.);
        let cy = (f64::from(h) * scale).round().max(1.);
        let x = ((sw - cx) / 2.).round();
        let y = (sh * 0.57 - cy / 2.).round();
        let name = if chart { "グラフ" } else { "画像" };
        let pic = super::xml::parse(format!(r#"<p:pic xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}">
            <p:nvPicPr><p:cNvPr id="{id}" name="{name} {id}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>
            <p:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>
            <p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>
            <a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#).as_bytes())?;
        let tree = root.child_ns_mut("cSld", P).and_then(|s| s.child_ns_mut("spTree", P))
            .ok_or("スライドに図形の格納先がありません")?;
        let at = tree.children.iter().position(|n| matches!(n, Node::Element(e)
            if e.namespace_uri() == Some(P) && e.local() == "extLst")).unwrap_or(tree.children.len());
        tree.children.insert(at, Node::Element(pic));
        None
    };
    let mut package = source.clone();
    add_type(&mut package, &format!("/{media}"), mime)?;
    package.parts.insert(media, data);
    package.put(&path, &rels);
    package.put(part, &root);
    if let Some(old) = previous {
        super::charts::remove_unused_drawing_assets(
            &mut package, part, &std::collections::BTreeSet::from([old.as_str()]), &root, &["image"],
        )?;
    }
    if let Some(generated) = generated {
        let (Content::Slides(slides), Content::Slides(parts)) = (&mut doc.content, generated.content)
            else { return Err("スライドがありません".into()) };
        if slides.len() != parts.len() {
            return Err("スライドの枚数が変わりました".into());
        }
        for (slide, part) in slides.iter_mut().zip(parts) {
            slide.source_part = part.source_part;
        }
    }
    doc.package = Some(package.into());
    doc.dirty = true;
    Ok(replace.unwrap_or(id))
}

pub(crate) fn edit_slide_shape_coordinate(
    doc: &mut Document,
    index: usize,
    id: u32,
    coordinate: SlideShapeCoordinate,
    points: f64,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let (element, attribute) = coordinate.attribute();
    let units = (points * 12_700.).round();
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&units)
        || (element == "ext" && units <= 0.)
    {
        return Err("図形の座標または寸法が範囲外です".into());
    }
    if slide_editable_objects(doc, index)
        .iter()
        .filter(|shape| shape.id == id)
        .count()
        != 1
    {
        return Err("調整できる図形が見つかりません".into());
    }
    let (package, part) = slide_source(doc, index).ok_or("元のスライドがありません")?;
    let part = part.to_owned();
    let mut root = package.get(&part)?;
    let shape = editable_slide_object(&mut root, id)?;
    let units = units as i64;
    let table_changed = element == "ext" && resize_table_axis(shape, coordinate, units)?;
    let is_shape = matches!(shape.local(), "sp" | "cxnSp");
    let transform = if shape.local() == "graphicFrame" {
        shape.child_ns_mut("xfrm", P)
    } else {
        shape
            .child_ns_mut("spPr", P)
            .and_then(|props| props.child_ns_mut("xfrm", A))
    }
    .ok_or("図形の座標がありません")?;
    let target = transform
        .child_ns_mut(element, A)
        .ok_or("図形の座標がありません")?;
    if target
        .attr(attribute)
        .and_then(|value| value.parse::<i64>().ok())
        == Some(units)
        && !table_changed
    {
        return Ok(false);
    }
    target.set(attribute, &units.to_string());
    if element == "ext" && is_shape {
        let [_, _, w, h] = shape_bounds(transform).ok_or("図形の寸法が不正です")?;
        let (w, h) = (w as f32, h as f32);
        let props = shape.child_ns("spPr", P).ok_or("図形が見つかりません")?;
        let geometry = super::shapes::parse_geometry(props, [w, h])?;
        crate::shapes::paths_for_size(&geometry, w, h)?;
    }
    put_edited_slide(doc, &part, &root);
    Ok(true)
}

#[test]
fn slide_frame_resize_updates_table_grid_and_preserves_other_object_metadata() {
    let mut package = write(&Document::new(Kind::Presentation)).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let objects = super::xml::parse(br#"
        <p:spTree xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
          xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
          xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
          xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart">
          <p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="81" name="Table"/></p:nvGraphicFramePr>
            <p:xfrm><a:off x="127000" y="254000"/><a:ext cx="762000" cy="254000"/></p:xfrm>
            <a:graphic><a:graphicData><a:tbl>
              <a:tblGrid><a:gridCol w="254000"/><a:gridCol w="508000"/></a:tblGrid>
              <a:tr h="254000"><a:tc><a:tcPr><a:solidFill><a:srgbClr val="123456"/></a:solidFill></a:tcPr></a:tc><a:tc/></a:tr>
            </a:tbl></a:graphicData></a:graphic>
          </p:graphicFrame>
          <p:pic><p:nvPicPr><p:cNvPr id="82" name="Picture"/></p:nvPicPr>
            <p:blipFill><a:blip r:embed="rIdImage"/><a:srcRect l="1000"/></p:blipFill>
            <p:spPr><a:xfrm rot="1800000"><a:off x="0" y="0"/><a:ext cx="254000" cy="254000"/></a:xfrm></p:spPr>
          </p:pic>
          <p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="83" name="Chart"/></p:nvGraphicFramePr>
            <p:xfrm><a:off x="0" y="0"/><a:ext cx="254000" cy="254000"/></p:xfrm>
            <a:graphic><a:graphicData><c:chart r:id="rIdChart"/></a:graphicData></a:graphic>
          </p:graphicFrame>
        </p:spTree>"#).unwrap();
    root.child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .children
        .extend(objects.children);
    package.put(part, &root);
    let mut doc = read(package).unwrap();
    for (id, coordinate, value) in [
        (81, SlideShapeCoordinate::Width, 90.),
        (81, SlideShapeCoordinate::Height, 30.),
        (82, SlideShapeCoordinate::Left, 15.),
        (83, SlideShapeCoordinate::Height, 45.),
    ] {
        assert!(edit_slide_shape_coordinate(&mut doc, 0, id, coordinate, value).unwrap());
    }
    let saved = write(&doc).unwrap();
    let root = saved.get(part).unwrap();
    let objects = slide_shapes(&root);
    let object = |id| {
        objects
            .iter()
            .find(|(node, _)| slide_shape_id(node) == Some(id))
            .unwrap()
            .0
    };
    let table = slide_table(object(81)).unwrap();
    assert_eq!(
        table_axis(table, SlideShapeCoordinate::Width).unwrap(),
        [381000, 762000]
    );
    assert_eq!(
        table_axis(table, SlideShapeCoordinate::Height).unwrap(),
        [381000]
    );
    let (cells, _) = slide_table_cells(object(81)).unwrap();
    assert_eq!(cells[0].bounds, [10., 20., 30., 30.]);
    assert_eq!(cells[1].bounds, [40., 20., 60., 30.]);
    let reopened = read(saved).unwrap();
    let entries = slide_editable_objects(&reopened, 0);
    assert_eq!(
        entries
            .iter()
            .find(|object| object.id == 81)
            .unwrap()
            .bounds,
        [10., 20., 90., 30.]
    );
    assert_eq!(
        entries
            .iter()
            .find(|object| object.id == 82)
            .unwrap()
            .bounds[0],
        15.
    );
    assert_eq!(
        entries
            .iter()
            .find(|object| object.id == 83)
            .unwrap()
            .bounds[3],
        45.
    );
    let xml = String::from_utf8(root.bytes()).unwrap();
    assert!(xml.contains("rIdImage") && xml.contains("rIdChart"));
    assert!(xml.contains(r#"l="1000""#) && xml.contains(r#"rot="1800000""#));
}

fn frame_hidden(frame: &Element) -> bool {
    drawing_nonvisual(frame)
        .and_then(|properties| properties.child_ns("cNvPr", P))
        .is_some_and(|properties| matches!(properties.attr("hidden"), Some("1" | "true")))
}

fn slide_chart_reference(frame: &Element) -> Option<&Element> {
    frame
        .child_ns("graphic", A)?
        .child_ns("graphicData", A)?
        .child_ns("chart", CHART_NS)
}

fn slide_charts(
    package: &Package,
    part: &str,
    shapes: &[(&Element, TextGroupTransform)],
    colors: &ThemeColors<'_>,
) -> Vec<SlideChart> {
    let Some(rels) = package.get(&relationship_part(part)).ok() else {
        return Vec::new();
    };
    let mut theme = BTreeMap::new();
    for key in [
        "dk1", "dk2", "lt1", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "tx1", "tx2", "bg1", "bg2", "hlink", "folHlink",
    ] {
        let scheme = Element::new("a:schemeClr")
            .with("xmlns:a", A)
            .with("val", key);
        if let Some(rgb) = colors.resolve(&scheme, None) {
            theme.insert(key.into(), to_rgb(rgb));
        }
    }
    let data = Sheet::new("Slide chart cache");
    shapes.iter().enumerate().filter_map(|(order, &(frame, group))| {
        if frame.local() != "graphicFrame" || group.hidden {
            return None;
        }
        let chart = slide_chart_reference(frame)?;
        let id = chart.attr("r:id")?;
        if !rels.elements().any(|rel| rel.attr("Id") == Some(id) && rel.attr("Type") == Some("http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart")) {
            return None;
        }
        let transform = frame.child_ns("xfrm", P)?;
        let bounds = shape_bounds(transform)?.map(|value| value as f32);
        let flips = ["flipH", "flipV"].map(|key| super::pictures::picture_flip(Some(transform), key));
        if bounds[2] <= 0. || bounds[3] <= 0. || group.scale <= 0. {
            return None;
        }
        let chart = super::charts::read_chart(chart, (part, &rels, package), (&theme, colors.theme), &data, (None, order as u32, false), true).ok()??;
        let sheets = chart.source_part.as_deref()
            .and_then(|part| embedded_chart_workbook(package, part))
            .unwrap_or_default();
        Some(SlideChart { order, chart, bounds, group, flips, sheets })
    }).collect()
}

fn embedded_chart_workbook(package: &Package, chart_part: &str) -> Option<Vec<Sheet>> {
    let chart = package.get(chart_part).ok()?;
    fn cache_has_no_points(element: &Element) -> bool {
        if element.namespace_uri() == Some(CHART_NS) {
            let cache = match element.local() {
                "numRef" => Some("numCache"),
                "strRef" => Some("strCache"),
                "multiLvlStrRef" => Some("multiLvlStrCache"),
                _ => None,
            };
            if let Some(cache) = cache {
                return !element
                    .child_ns(cache, CHART_NS)
                    .is_some_and(super::charts::has_cached_points);
            }
        }
        element.elements().any(cache_has_no_points)
    }
    if !chart
        .child_ns("chart", CHART_NS)
        .is_some_and(cache_has_no_points)
    {
        return None;
    }
    let id = chart.child_ns("externalData", CHART_NS)?.attr("r:id")?;
    let rels = package.get(&relationship_part(chart_part)).ok()?;
    let rel = rels.elements().find(|rel| {
        rel.attr("Id") == Some(id)
            && rel.attr("Type")
                == Some(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package",
                )
            && matches!(rel.attr("TargetMode"), None | Some("Internal"))
    })?;
    let part = resolve_part(chart_part, rel.attr("Target")?).ok()?;
    let workbook = Package::read_from(std::io::Cursor::new(package.parts.get(&part)?)).ok()?;
    let book = super::xlsx::read(workbook).ok()?;
    let Content::Sheets(mut sheets) = book.content else {
        return None;
    };
    for sheet in &mut sheets {
        for (address, cell) in &mut sheet.cells {
            // XLSX keeps the stored value separate from the decoded input.
            // Populate labels without evaluating any of the embedded formulas.
            cell.display = match cell.value_type {
                1 => crate::number_format::numeric_in(
                    &cell.value,
                    &cell.style.number_format,
                    sheet.date_system,
                ),
                2 => {
                    let text = if cell.input.starts_with('=') {
                        sheet
                            .saved_formula_filter_values
                            .get(address)
                            .and_then(Option::as_deref)
                            .unwrap_or_default()
                    } else {
                        &cell.input
                    };
                    cell.value = text.strip_prefix('\'').unwrap_or(text).to_owned();
                    crate::number_format::text(&cell.value, &cell.style.number_format)
                }
                4 if cell.value == "1" => "TRUE".into(),
                4 if cell.value == "0" => "FALSE".into(),
                _ => cell.value.clone(),
            };
        }
    }
    Some(sheets)
}

#[test]
fn slide_chart_uses_cached_series_at_the_saved_frame_size() {
    use crate::layout::{self, Draw, TextEngine};
    let mut package = write(&Document::new(Kind::Presentation)).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let rel_part = relationship_part(part);
    let mut rels = package.get(&rel_part).unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", "rIdChart")
            .with("Type", &format!("{R}/chart"))
            .with("Target", "../charts/chart1.xml"),
    );
    package.put(&rel_part, &rels);
    let mut root = package.get(part).unwrap();
    let frame = super::xml::parse(
        br#"
        <p:graphicFrame xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
          xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
          xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
          xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart">
          <p:nvGraphicFramePr><p:cNvPr id="91" name="Chart"/></p:nvGraphicFramePr>
          <p:xfrm><a:off x="254000" y="381000"/><a:ext cx="3810000" cy="2540000"/></p:xfrm>
          <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart">
            <c:chart r:id="rIdChart"/>
          </a:graphicData></a:graphic>
        </p:graphicFrame>"#,
    )
    .unwrap();
    root.child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .push(frame);
    package.put(part, &root);
    let chart_part = "ppt/charts/chart1.xml";
    package.parts.insert(chart_part.into(), r#"
        <c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
         xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <c:chart><c:title><c:tx><c:strRef><c:f>Sheet1!$C$1</c:f><c:strCache>
          <c:pt idx="0"><c:v>売上</c:v></c:pt></c:strCache></c:strRef></c:tx></c:title>
          <c:plotArea><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>
          <c:ser><c:idx val="0"/><c:order val="0"/>
          <c:tx><c:strRef><c:f>Sheet1!$C$2</c:f><c:strCache>
          <c:pt idx="0"><c:v>実績</c:v></c:pt></c:strCache></c:strRef></c:tx>
          <c:spPr><a:solidFill><a:srgbClr val="A03456"/></a:solidFill></c:spPr>
          <c:cat><c:strRef><c:f>Sheet1!$A$1:$A$2</c:f><c:strCache><c:ptCount val="2"/>
          <c:pt idx="0"><c:v>北</c:v></c:pt><c:pt idx="1"><c:v>南</c:v></c:pt></c:strCache></c:strRef></c:cat>
          <c:val><c:numRef><c:f>Sheet1!$B$1:$B$2</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="2"/>
          <c:pt idx="0"><c:v>4</c:v></c:pt><c:pt idx="1"><c:v>9</c:v></c:pt></c:numCache></c:numRef></c:val>
          </c:ser></c:barChart></c:plotArea><c:legend><c:legendPos val="b"/></c:legend></c:chart>
        </c:chartSpace>"#.as_bytes().to_vec());
    add_type(
        &mut package,
        &format!("/{chart_part}"),
        "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
    )
    .unwrap();
    let mut doc = read(package).unwrap();
    assert!(
        edit_slide_shape_coordinate(&mut doc, 0, 91, SlideShapeCoordinate::Width, 320.).unwrap()
    );
    let reopened = read(write(&doc).unwrap()).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    assert!(
        draws
            .iter()
            .any(|draw| matches!(draw, Draw::Clip { x, y, w, h }
        if [*x, *y, *w, *h] == [20., 30., 320., 200.]))
    );
    assert!(
        draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "北"))
    );
    let bar_heights = |draws: &[Draw]| {
        draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Rect {
                    w,
                    h,
                    color: [160, 52, 86],
                    ..
                } if *w > 8. => Some(*h),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let cached_heights = bar_heights(draws);
    assert_eq!(cached_heights.len(), 2);

    let mut inherited = write(&reopened).unwrap();
    let layout_part = "ppt/slideLayouts/wxeleBlankLayout.xml";
    let master_part = "ppt/slideMasters/wxeleBlankMaster.xml";
    let mut source = inherited.get(part).unwrap();
    let source_frame = source
        .child_ns("cSld", P)
        .unwrap()
        .child_ns("spTree", P)
        .unwrap()
        .child_ns("graphicFrame", P)
        .unwrap()
        .clone();
    for (owner, x) in [(master_part, "508000"), (layout_part, "762000")] {
        let rel_part = relationship_part(owner);
        let mut rels = inherited.get(&rel_part).unwrap();
        rels.push(
            Element::new("Relationship")
                .with("Id", "rIdChart")
                .with("Type", &format!("{R}/chart"))
                .with("Target", "../charts/chart1.xml"),
        );
        inherited.put(&rel_part, &rels);
        let mut frame = source_frame.clone();
        frame
            .child_ns_mut("xfrm", P)
            .unwrap()
            .child_ns_mut("off", A)
            .unwrap()
            .set("x", x);
        let mut root = inherited.get(owner).unwrap();
        root.child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .push(frame);
        inherited.put(owner, &root);
    }
    let mut layout_root = inherited.get(layout_part).unwrap();
    for (slide_visibility, master_visibility, expected) in [
        ("1", "1", &[40., 60., 20.][..]),
        ("1", "0", &[60., 20.][..]),
        ("0", "1", &[20.][..]),
    ] {
        source.set("showMasterSp", slide_visibility);
        layout_root.set("showMasterSp", master_visibility);
        inherited.put(part, &source);
        inherited.put(layout_part, &layout_root);
        let doc = read(write(&read(inherited.clone()).unwrap()).unwrap()).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let positions: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Clip {
                    x,
                    y: 30.,
                    w: 320.,
                    h: 200.,
                } => Some(*x),
                _ => None,
            })
            .collect();
        assert_eq!(positions, expected);
    }

    let mut package = write(&reopened).unwrap();
    let mut chart = package.get(chart_part).unwrap();
    chart.ensure_namespace("r", R);
    chart.push(chart.new_child("externalData").with("r:id", "rIdBook"));
    let mut workbook = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut workbook.content else {
        unreachable!()
    };
    sheets[0].name = "Sheet1".into();
    for (address, input) in [
        ("A1", "東"),
        ("A2", "西"),
        ("B1", "3"),
        ("B2", "8"),
        ("C1", "収益"),
        ("C2", "予測"),
    ] {
        sheets[0].cells.insert(
            address.into(),
            Cell {
                input: input.into(),
                ..Cell::default()
            },
        );
    }
    for (address, input, value_type) in [("A2", "=\"未計算\"", 2), ("B2", "=1/0", 1)] {
        let cell = sheets[0].cells.get_mut(address).unwrap();
        cell.value = std::mem::replace(&mut cell.input, input.into());
        cell.value_type = value_type;
    }
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (part, bytes) in super::xlsx::write(&workbook).unwrap().parts {
        zip.start_file(part, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut zip, &bytes).unwrap();
    }
    package.parts.insert(
        "ppt/embeddings/data.xlsx".into(),
        zip.finish().unwrap().into_inner(),
    );

    let rel_part = relationship_part(chart_part);
    for (target_mode, cache_state) in [
        ("Internal", "populated"),
        ("Internal", "omitted"),
        ("Internal", "empty"),
        ("Internal", "category only"),
        ("Internal", "value only"),
        ("External", "omitted"),
    ] {
        let cached_categories = matches!(cache_state, "populated" | "category only");
        let cached_values = matches!(cache_state, "populated" | "value only");
        let mut chart = chart.clone();
        if cache_state != "populated" {
            let plot = chart.child_ns_mut("chart", CHART_NS).unwrap();
            if cache_state == "empty" {
                plot.child_ns_mut("title", CHART_NS)
                    .unwrap()
                    .child_ns_mut("tx", CHART_NS)
                    .unwrap()
                    .child_ns_mut("strRef", CHART_NS)
                    .unwrap()
                    .remove_ns("strCache", CHART_NS);
            }
            let series = plot
                .child_ns_mut("plotArea", CHART_NS)
                .unwrap()
                .child_ns_mut("barChart", CHART_NS)
                .unwrap()
                .child_ns_mut("ser", CHART_NS)
                .unwrap();
            if cache_state == "empty" {
                series
                    .child_ns_mut("tx", CHART_NS)
                    .unwrap()
                    .child_ns_mut("strRef", CHART_NS)
                    .unwrap()
                    .remove_ns("strCache", CHART_NS);
            }
            for (container, reference, cache, populated) in [
                ("cat", "strRef", "strCache", cached_categories),
                ("val", "numRef", "numCache", cached_values),
            ] {
                if populated {
                    continue;
                }
                let reference = series
                    .child_ns_mut(container, CHART_NS)
                    .unwrap()
                    .child_ns_mut(reference, CHART_NS)
                    .unwrap();
                if cache_state == "empty" {
                    let cache = reference.child_ns_mut(cache, CHART_NS).unwrap();
                    cache.remove_ns("pt", CHART_NS);
                    cache
                        .child_ns_mut("ptCount", CHART_NS)
                        .unwrap()
                        .set("val", "0");
                } else {
                    reference.remove_ns(cache, CHART_NS);
                }
            }
        }
        package.put(chart_part, &chart);
        let mut rels = Element::new("Relationships").with("xmlns", OPC_REL);
        rels.push(
            Element::new("Relationship")
                .with("Id", "rIdBook")
                .with("Type", &format!("{R}/package"))
                .with("Target", "../embeddings/data.xlsx")
                .with("TargetMode", target_mode),
        );
        package.put(&rel_part, &rels);
        let expect_workbook_data = target_mode == "Internal" && cache_state != "populated";
        let embedded = embedded_chart_workbook(&package, chart_part);
        assert_eq!(embedded.is_some(), expect_workbook_data);
        if let Some(sheets) = embedded {
            assert_eq!(sheets[0].cell(1, 1).unwrap().value, "東");
            assert_eq!(sheets[0].cell(2, 1).unwrap().value, "西");
        }
        let doc = read(write(&read(package.clone()).unwrap()).unwrap()).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let draws = &pages[0].draws;
        for (label, expected) in [
            ("東", expect_workbook_data && !cached_categories),
            ("西", expect_workbook_data && !cached_categories),
            ("北", cached_categories),
        ] {
            assert_eq!(
                draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == label)),
                expected,
                "label {label} with TargetMode={target_mode}, cache={cache_state}"
            );
        }
        if target_mode == "Internal" {
            for (glyph, fallback) in [("売", false), ("実", false), ("収", true), ("予", true)]
            {
                assert_eq!(
                    draws
                        .iter()
                        .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == glyph)),
                    fallback == (cache_state == "empty"),
                    "glyph {glyph}, cache={cache_state}"
                );
            }
        }
        let heights = bar_heights(draws);
        assert_eq!(heights.len(), if target_mode == "Internal" { 2 } else { 0 });
        assert_eq!(
            heights == cached_heights,
            cached_values,
            "cache={cache_state}"
        );
    }

    let mut rels = package.get(&rel_part).unwrap();
    rels.elements_mut()
        .next()
        .unwrap()
        .set("TargetMode", "Internal");
    package.put(&rel_part, &rels);
    let pie = format!(
        r#"
        <c:chartSpace xmlns:c="{CHART_NS}" xmlns:r="{R}">
          <c:chart><c:plotArea><c:pieChart><c:ser>
            <c:idx val="0"/><c:order val="0"/>
            <c:cat><c:strLit><c:ptCount val="2"/>
              <c:pt idx="0"><c:v>北</c:v></c:pt><c:pt idx="1"><c:v>南</c:v></c:pt>
            </c:strLit></c:cat>
            <c:val><c:numLit><c:formatCode>General</c:formatCode><c:ptCount val="2"/>
              <c:pt idx="0"><c:v>4</c:v></c:pt><c:pt idx="1"><c:v>9</c:v></c:pt>
            </c:numLit></c:val>
          </c:ser><c:dLbls>
            <c:dLbl><c:idx val="0"/><c:tx><c:strRef><c:f>Sheet1!$C$1</c:f>
              <c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>確定</c:v></c:pt></c:strCache>
            </c:strRef></c:tx><c:dLblPos val="ctr"/></c:dLbl>
            <c:dLbl><c:idx val="1"/><c:tx><c:strRef><c:f>Sheet1!$C$2</c:f>
            </c:strRef></c:tx><c:dLblPos val="ctr"/></c:dLbl>
          </c:dLbls></c:pieChart></c:plotArea></c:chart>
          <c:externalData r:id="rIdBook"/>
        </c:chartSpace>"#
    );
    package.parts.insert(chart_part.into(), pie.into_bytes());
    let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    for (glyph, expected) in [("確", true), ("予", true), ("収", false)] {
        assert_eq!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == glyph)),
            expected,
            "pie label {glyph}"
        );
    }

    let mut package = write(&doc).unwrap();
    let mut root = package.get(part).unwrap();
    let tree = root
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap();
    let mut frame = tree.child_ns("graphicFrame", P).unwrap().clone();
    frame.child_ns_mut("xfrm", P).unwrap().set("flipH", "1");
    tree.remove_ns("graphicFrame", P);
    let mut group = super::xml::parse(
        format!(
            r#"
        <p:grpSp xmlns:p="{P}" xmlns:a="{A}">
          <p:nvGrpSpPr><p:cNvPr id="92" name="Rotated group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
          <p:grpSpPr><a:xfrm rot="5400000">
            <a:off x="1524000" y="1651000"/><a:ext cx="4064000" cy="2540000"/>
            <a:chOff x="254000" y="381000"/><a:chExt cx="4064000" cy="2540000"/>
          </a:xfrm></p:grpSpPr>
        </p:grpSp>"#
        )
        .as_bytes(),
    )
    .unwrap();
    group.push(frame);
    tree.push(group);
    package.put(part, &root);
    let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::ClipPolygon(corners)
            if *corners == [[380., 390.], [380., 70.], [180., 70.], [180., 390.]]
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph)
            if glyph.unicode == "確" && glyph.mirrored && glyph.rotation == 90.
    )));

    let mut package = write(&doc).unwrap();
    let mut root = package.get(part).unwrap();
    root.child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .child_ns_mut("grpSp", P)
        .unwrap()
        .child_ns_mut("grpSpPr", P)
        .unwrap()
        .child_ns_mut("xfrm", A)
        .unwrap()
        .child_ns_mut("ext", A)
        .unwrap()
        .set("cx", "2032000");
    package.put(part, &root);
    let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::ClipPolygon(corners)
            if *corners == [[300., 310.], [300., 150.], [100., 150.], [100., 310.]]
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph)
            if glyph.unicode == "確" && glyph.affine == Some([0., -0.5, -1., 0.])
    )));
    let mut package = write(&doc).unwrap();
    let mut root = package.get(part).unwrap();
    root.child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .child_ns_mut("grpSp", P)
        .unwrap()
        .child_ns_mut("nvGrpSpPr", P)
        .unwrap()
        .child_ns_mut("cNvPr", P)
        .unwrap()
        .set("hidden", "1");
    package.put(part, &root);
    let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(!pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph) if glyph.unicode == "確"
    )));
}

fn slide_objects(
    package: &Package,
    part: &str,
    shapes: &[(&Element, TextGroupTransform)],
    colors: &ThemeColors<'_>,
) -> Vec<(usize, crate::layout::Draw)> {
    let mut objects = slide_pictures(package, part, shapes, colors);
    objects.extend(
        shapes
            .iter()
            .enumerate()
            .filter_map(|(order, &(shape, group))| {
                if !matches!(shape.local(), "sp" | "cxnSp") || group.hidden {
                    return None;
                }
                Some((order, slide_shape(shape, group, colors)?))
            })
            .flat_map(|(order, draws)| draws.into_iter().map(move |draw| (order, draw))),
    );
    let tables = shapes
        .iter()
        .enumerate()
        .filter(|(_, (_, group))| !group.hidden)
        .filter_map(|(order, &(shape, group))| Some((order, shape, slide_table(shape)?, group)));
    let mut tables = tables.peekable();
    let styles = tables.peek().and_then(|_| {
        let source = related_part(package, "ppt/presentation.xml", "tableStyles")?;
        Some((package.get(&source).ok()?, source))
    });
    let paint = TablePaint {
        package,
        part,
        styles_part: styles.as_ref().map(|(_, source)| source.as_str()),
        colors,
        images: BackgroundImageCache::default(),
    };
    for (order, shape, table, group) in tables {
        if let Some((cells, columns)) = slide_table_cells(shape) {
            let mut draws = Vec::new();
            let properties = table.child_ns("tblPr", A);
            let style = properties.and_then(|properties| {
                TableStyle::new(properties, styles.as_ref().map(|(root, _)| root))
            });
            let background = properties
                .and_then(drawing_fill)
                .map(|fill| (fill, part))
                .or_else(|| {
                    let style = style?;
                    let background = style.definition.child_ns("tblBg", A)?;
                    background
                        .child_ns("fill", A)
                        .and_then(drawing_fill)
                        .or_else(|| background.child_ns("fillRef", A))
                        .map(|fill| (fill, paint.style_source(style)))
                });
            if let Some((fill, source)) = background
                && let Some(first) = cells.first()
                && let Some(last) = cells.last()
            {
                let [first_x, y, first_width, _] = first.slot;
                let [last_x, bottom, last_width, height] = last.slot;
                let left = first_x.min(last_x);
                let right = (first_x + first_width).max(last_x + last_width);
                let bounds = [left, y, right - left, bottom + height - y];
                draws.extend(
                    table_fill(fill, source, bounds, group, &paint)
                        .into_iter()
                        .flatten(),
                );
            }
            draws.extend(table_draws(&cells, columns, group, &paint, style));
            if let Some(affine) = group.group_affine {
                let Some(transformed) =
                    crate::layout::shear_draws(&draws, &|point| affine.map(point), affine.linear)
                else {
                    continue;
                };
                draws = transformed;
            }
            objects.extend(draws.into_iter().map(|draw| (order, draw)));
        }
    }
    objects.sort_by_key(|(order, _)| *order);
    objects
}

fn slide_scene_shapes<'a>(
    tree: &'a Element,
    group: TextGroupTransform,
    out: &mut Vec<(&'a Element, TextGroupTransform)>,
) {
    for shape in tree
        .elements()
        .filter(|shape| shape.namespace_uri() == Some(P))
    {
        let group = TextGroupTransform {
            hidden: group.hidden || frame_hidden(shape),
            ..group
        };
        match shape.local() {
            "sp" | "pic" | "cxnSp" => out.push((shape, group)),
            "graphicFrame" => {
                if let Some(frame) = group.graphic_frame(shape).or(group.hidden.then_some(group)) {
                    out.push((shape, frame));
                }
            }
            "grpSp" => {
                let Some(geometry) = SlideGroupGeometry::read(shape) else {
                    if group.hidden {
                        // The descendants still occupy source paragraph indices.
                        slide_scene_shapes(shape, group, out);
                    }
                    continue;
                };
                if let Some(nested) = group
                    .group_affine
                    .is_none()
                    .then(|| group.nested(&geometry))
                    .flatten()
                {
                    slide_scene_shapes(shape, nested, out);
                } else if let Some(affine) = group
                    .group_affine
                    .unwrap_or_else(|| group.affine())
                    .compose(geometry.affine())
                {
                    slide_scene_shapes(
                        shape,
                        TextGroupTransform {
                            scale: 1.,
                            rotation: 0.,
                            origin: [0.; 2],
                            group_affine: Some(affine),
                            hidden: group.hidden,
                        },
                        out,
                    );
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
struct SlideTableCell<'a> {
    node: &'a Element,
    bounds: [f32; 4],
    slot: [f32; 4],
    span: [usize; 2],
    continuation: bool,
    rtl: bool,
}

fn slide_table(frame: &Element) -> Option<&Element> {
    if frame.local() != "graphicFrame" {
        return None;
    }
    frame
        .child_ns("graphic", A)?
        .child_ns("graphicData", A)?
        .child_ns("tbl", A)
}

fn slide_table_styles(package: &Package) -> Option<Element> {
    let path = related_part(package, "ppt/presentation.xml", "tableStyles")?;
    package.get(&path).ok()
}

fn slide_table_cells(frame: &Element) -> Option<(Vec<SlideTableCell<'_>>, usize)> {
    let table = slide_table(frame)?;
    let transform = frame.child_ns("xfrm", P)?;
    let off = transform.child_ns("off", A)?;
    let left = text_points(off.attr("x")?)?;
    let mut y = text_points(off.attr("y")?)?;
    let widths: Vec<_> = table
        .child_ns("tblGrid", A)?
        .elements()
        .filter(|column| column.namespace_uri() == Some(A) && column.local() == "gridCol")
        .map(|column| text_points(column.attr("w")?).filter(|width| *width > 0.))
        .collect::<Option<_>>()?;
    if widths.is_empty() {
        return None;
    }
    let rtl = matches!(
        table.child_ns("tblPr", A).and_then(|p| p.attr("rtl")),
        Some("1" | "true" | "on")
    );
    let table_width: f32 = widths.iter().sum();
    let rows: Vec<_> = table
        .elements()
        .filter(|row| row.namespace_uri() == Some(A) && row.local() == "tr")
        .map(|row| {
            let height = text_points(row.attr("h")?).filter(|height| *height > 0.)?;
            let cells: Vec<_> = row
                .elements()
                .filter(|cell| cell.namespace_uri() == Some(A) && cell.local() == "tc")
                .collect();
            (cells.len() == widths.len()).then_some((cells, height))
        })
        .collect::<Option<_>>()?;
    let mut cells = Vec::new();
    let mut covered = BTreeMap::new();
    for (r, (row, height)) in rows.iter().enumerate() {
        let height = *height;
        let mut x = left;
        for (c, (&cell, &width)) in row.iter().zip(&widths).enumerate() {
            let horizontal = matches!(cell.attr("hMerge"), Some("1" | "true"));
            let vertical = matches!(cell.attr("vMerge"), Some("1" | "true"));
            let continuation = horizontal || vertical;
            if covered.remove(&(r, c)).unwrap_or_default() != (horizontal, vertical) {
                return None;
            }
            let mut slot = [x, y, width, height];
            let mut bounds = slot;
            let mut span = [1, 1];
            if !continuation {
                let span_end = |key, start: usize, limit| {
                    let span = cell.attr(key).unwrap_or("1").parse::<usize>().ok()?;
                    start
                        .checked_add(span)
                        .filter(|end| span > 0 && *end <= limit)
                };
                let col_end = span_end("gridSpan", c, widths.len())?;
                let row_end = span_end("rowSpan", r, rows.len())?;
                span = [col_end - c, row_end - r];
                bounds[2] = widths[c..col_end].iter().sum();
                bounds[3] = rows[r..row_end].iter().map(|(_, h)| h).sum();
                for mr in r..row_end {
                    for mc in c..col_end {
                        if (mr != r || mc != c)
                            && covered.insert((mr, mc), (mc != c, mr != r)).is_some()
                        {
                            return None;
                        }
                    }
                }
            }
            if rtl {
                // Keep XML order for style selection and text spans.
                slot[0] = left + table_width - (x - left) - width;
                bounds[0] = left + table_width - (x - left) - bounds[2];
            }
            cells.push(SlideTableCell {
                node: cell,
                bounds,
                slot,
                span,
                continuation,
                rtl,
            });
            x += width;
        }
        y += height;
    }
    Some((cells, widths.len()))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TableEdgeKind {
    Horizontal,
    Vertical,
    DownDiagonal,
    UpDiagonal,
}

// Grid row, grid column, and orientation.
type TableEdge = (usize, usize, TableEdgeKind);

#[derive(Clone, Copy)]
struct TableStyle<'a> {
    properties: &'a Element,
    definition: &'a Element,
}

impl<'a> TableStyle<'a> {
    fn new(properties: &'a Element, styles: Option<&'a Element>) -> Option<Self> {
        let definition = if let Some(inline) = properties.child_ns("tableStyle", A) {
            inline
        } else {
            let styles = styles
                .filter(|root| root.namespace_uri() == Some(A) && root.local() == "tblStyleLst");
            let id = properties.child_ns("tableStyleId", A).map(Element::text);
            let id = id.as_deref().or_else(|| styles?.attr("def"))?.trim();
            styles
                .into_iter()
                .flat_map(Element::elements)
                .find(|style| {
                    style.namespace_uri() == Some(A)
                        && style.local() == "tblStyle"
                        && style
                            .attr("styleId")
                            .is_some_and(|value| value.eq_ignore_ascii_case(id))
                })
                .or_else(|| builtin_table_style(id))?
        };
        Some(Self {
            properties,
            definition,
        })
    }

    fn regions(
        self,
        row: usize,
        col: usize,
        rows: usize,
        cols: usize,
    ) -> impl Iterator<Item = (&'static str, &'a Element)> {
        let enabled = |name| matches!(self.properties.attr(name), Some("1" | "true"));
        let first_row = row == 0 && enabled("firstRow");
        let last_row = row + 1 == rows && enabled("lastRow");
        let first_col = col == 0 && enabled("firstCol");
        let last_col = col + 1 == cols && enabled("lastCol");
        let band = |index: usize, header, first, second| {
            if index.saturating_sub(usize::from(header)).is_multiple_of(2) {
                first
            } else {
                second
            }
        };
        [
            (first_row && first_col, "nwCell"),
            (first_row && last_col, "neCell"),
            (last_row && first_col, "swCell"),
            (last_row && last_col, "seCell"),
            (first_row, "firstRow"),
            (last_row, "lastRow"),
            (first_col, "firstCol"),
            (last_col, "lastCol"),
            (
                enabled("bandRow") && !first_row && !last_row,
                band(row, enabled("firstRow"), "band1H", "band2H"),
            ),
            (
                enabled("bandCol") && !first_col && !last_col,
                band(col, enabled("firstCol"), "band1V", "band2V"),
            ),
            (true, "wholeTbl"),
        ]
        .into_iter()
        .filter(|(active, _)| *active)
        .filter_map(move |(_, name)| Some((name, self.definition.child_ns(name, A)?)))
    }

    fn edge(
        self,
        slot: usize,
        columns: usize,
        rows: usize,
        key: TableEdge,
        side: &str,
    ) -> Option<(u8, &'a Element)> {
        let (row, col, kind) = key;
        let (slot_row, slot_col) = (slot / columns, slot % columns);
        let neighbor = match kind {
            TableEdgeKind::Vertical if col > 0 && col < columns => {
                let other_col = if slot_col == col { col - 1 } else { col };
                Some((row, other_col, "insideV"))
            }
            TableEdgeKind::Horizontal if row > 0 && row < rows => {
                let other_row = if slot_row == row { row - 1 } else { row };
                Some((other_row, col, "insideH"))
            }
            _ => None,
        };
        self.regions(slot_row, slot_col, rows, columns)
            .find_map(|(region, cell)| {
                let whole = region == "wholeTbl";
                let edge_name = neighbor
                    .filter(|(r, c, _)| {
                        whole
                            || self
                                .regions(*r, *c, rows, columns)
                                .any(|(other, _)| other == region)
                    })
                    .map_or(side, |(_, _, inside)| inside);
                let edge = cell
                    .child_ns("tcStyle", A)?
                    .child_ns("tcBdr", A)?
                    .child_ns(edge_name, A)?;
                let line = edge
                    .child_ns("ln", A)
                    .or_else(|| edge.child_ns("lnRef", A))?;
                Some((u8::from(!whole), line))
            })
    }
}

const MEDIUM_2_ACCENT_1: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";
const NO_STYLE_GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";

fn builtin_table_style(id: &str) -> Option<&'static Element> {
    use std::sync::OnceLock;
    static MEDIUM: OnceLock<Element> = OnceLock::new();
    static GRID: OnceLock<Element> = OnceLock::new();
    let medium = id.eq_ignore_ascii_case(MEDIUM_2_ACCENT_1);
    let cache = if medium {
        &MEDIUM
    } else if id.eq_ignore_ascii_case(NO_STYLE_GRID) {
        &GRID
    } else {
        return None;
    };
    Some(cache.get_or_init(|| {
        let solid = |color: &str, tint: Option<u32>| {
            let tint = tint.map_or_else(String::new, |value| format!("<a:tint val=\"{value}\"/>"));
            format!("<a:solidFill><a:schemeClr val=\"{color}\">{tint}</a:schemeClr></a:solidFill>")
        };
        let border = |edge, width, color| {
            let paint = solid(color, None);
            format!("<a:{edge}><a:ln w=\"{width}\">{paint}</a:ln></a:{edge}>")
        };
        let mut xml = format!("<a:tblStyle xmlns:a=\"{A}\">");
        let grid_color = if medium { "lt1" } else { "tx1" };
        let grid: String = ["left", "right", "top", "bottom", "insideH", "insideV"]
            .into_iter().map(|edge| border(edge, 12700, grid_color)).collect();
        let text = if medium { "dk1" } else { "tx1" };
        let body = if medium { solid("accent1", Some(20_000)) } else { "<a:noFill/>".into() };
        xml.push_str(&format!(
            "<a:wholeTbl><a:tcTxStyle><a:fontRef idx=\"minor\"/><a:schemeClr val=\"{text}\"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{grid}</a:tcBdr><a:fill>{body}</a:fill></a:tcStyle></a:wholeTbl>"
        ));
        if medium {
            let band = solid("accent1", Some(40_000));
            for region in ["band1H", "band1V"] {
                xml.push_str(&format!("<a:{region}><a:tcStyle><a:fill>{band}</a:fill></a:tcStyle></a:{region}>"));
            }
            let accent = solid("accent1", None);
            for (region, edge) in [("firstCol", None), ("lastCol", None), ("firstRow", Some("bottom")), ("lastRow", Some("top"))] {
                let edge = edge.map_or_else(String::new, |edge| border(edge, 38100, "lt1"));
                xml.push_str(&format!(
                    "<a:{region}><a:tcTxStyle b=\"on\"><a:fontRef idx=\"minor\"/><a:schemeClr val=\"lt1\"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{edge}</a:tcBdr><a:fill>{accent}</a:fill></a:tcStyle></a:{region}>"
                ));
            }
        }
        xml.push_str("</a:tblStyle>");
        super::xml::parse(xml.as_bytes()).expect("built-in table style XML")
    }))
}

struct TablePaint<'a> {
    package: &'a Package,
    part: &'a str,
    styles_part: Option<&'a str>,
    colors: &'a ThemeColors<'a>,
    images: BackgroundImageCache,
}

impl<'a> TablePaint<'a> {
    fn style_source(&self, style: TableStyle<'_>) -> &'a str {
        if style.definition.local() == "tblStyle" {
            self.styles_part.unwrap_or(self.part)
        } else {
            self.part
        }
    }
}

fn table_draws(
    cells: &[SlideTableCell<'_>],
    columns: usize,
    group: TextGroupTransform,
    paint: &TablePaint<'_>,
    style: Option<TableStyle<'_>>,
) -> impl Iterator<Item = crate::layout::Draw> {
    use crate::{
        layout::Draw,
        model::PathCommand::{Line, Move},
    };
    let mut fills = Vec::new();
    let mut borders = BTreeMap::new();
    for (index, _) in cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| !cell.continuation)
    {
        fills.extend(
            table_cell_draws(cells, index, columns, group, paint, &mut borders, style)
                .into_iter()
                .flatten(),
        );
    }
    fills
        .into_iter()
        .chain(borders.into_values().filter_map(|(_, from, to, stroke)| {
            Some(Draw::Path {
                commands: vec![Move(from), Line(to)],
                fill: None,
                stroke: Some(stroke?),
            })
        }))
}

type TableBorder = (u8, [f32; 2], [f32; 2], Option<crate::model::ShapeStroke>);

fn table_cell_draws(
    cells: &[SlideTableCell<'_>],
    index: usize,
    columns: usize,
    group: TextGroupTransform,
    paint: &TablePaint<'_>,
    borders: &mut BTreeMap<TableEdge, TableBorder>,
    style: Option<TableStyle<'_>>,
) -> Option<Vec<crate::layout::Draw>> {
    use TableEdgeKind::{DownDiagonal, Horizontal, UpDiagonal, Vertical};
    let cell = cells[index];
    let properties = cell.node.child_ns("tcPr", A);
    let [x, y, w, h] = cell.bounds;
    let map = |point: [f32; 2]| group.map_scaled(point.map(|v| v * group.scale));
    let table_rows = cells.len() / columns;
    let mut edge = |key, slot_index: usize, name, from, to| {
        // An explicit edge (including noFill) on the perimeter takes precedence.
        let line = cells[slot_index]
            .node
            .child_ns("tcPr", A)
            .and_then(|p| p.child_ns(name, A))
            .or_else(|| properties.and_then(|p| p.child_ns(name, A)));
        if let Some((priority, line)) = line.map(|line| (2, line)).or_else(|| {
            let side = match name {
                "lnL" => "left",
                "lnR" => "right",
                "lnT" => "top",
                "lnB" => "bottom",
                "lnTlToBr" => "tl2br",
                "lnBlToTr" => "tr2bl",
                _ => return None,
            };
            style?.edge(slot_index, columns, table_rows, key, side)
        }) {
            let stroke = table_border_stroke(line, group.scale, paint.colors);
            let width = stroke.as_ref().map_or(0., |stroke| stroke.width);
            // Resolve the style cascade before comparing same-priority lines.
            // Equal widths retain the first line in grid traversal order.
            if borders.get(&key).is_none_or(|(old_priority, _, _, old)| {
                (priority, width)
                    > (
                        *old_priority,
                        old.as_ref().map_or(0., |stroke| stroke.width),
                    )
            }) {
                borders.insert(key, (priority, map(from), map(to), stroke));
            }
        }
    };
    let [cols, rows] = cell.span;
    let (grid_row, grid_col) = (index / columns, index % columns);
    for row in 0..rows {
        let first = index + row * columns;
        let last = first + cols - 1;
        let (left, right, left_edge, right_edge) = if cell.rtl {
            (last, first, grid_col + cols, grid_col)
        } else {
            (first, last, grid_col, grid_col + cols)
        };
        let [_, sy, _, sh] = cells[left].slot;
        edge(
            (grid_row + row, left_edge, Vertical),
            left,
            "lnL",
            [x, sy],
            [x, sy + sh],
        );
        edge(
            (grid_row + row, right_edge, Vertical),
            right,
            "lnR",
            [x + w, sy],
            [x + w, sy + sh],
        );
    }
    for col in 0..cols {
        let top = index + col;
        let bottom = top + (rows - 1) * columns;
        let [sx, _, sw, _] = cells[top].slot;
        edge(
            (grid_row, grid_col + col, Horizontal),
            top,
            "lnT",
            [sx, y],
            [sx + sw, y],
        );
        edge(
            (grid_row + rows, grid_col + col, Horizontal),
            bottom,
            "lnB",
            [sx, y + h],
            [sx + sw, y + h],
        );
    }
    edge(
        (grid_row, grid_col, DownDiagonal),
        index,
        "lnTlToBr",
        [x, y],
        [x + w, y + h],
    );
    edge(
        (grid_row, grid_col, UpDiagonal),
        index,
        "lnBlToTr",
        [x + w, y],
        [x, y + h],
    );
    let (fill, source) = properties
        .and_then(drawing_fill)
        .map(|fill| (fill, paint.part))
        .or_else(|| {
            let style = style?;
            style
                .regions(grid_row, grid_col, table_rows, columns)
                .find_map(|(_, cell)| {
                    let cell = cell.child_ns("tcStyle", A)?;
                    cell.child_ns("fill", A)
                        .and_then(drawing_fill)
                        .or_else(|| cell.child_ns("fillRef", A))
                        .map(|fill| (fill, paint.style_source(style)))
                })
        })?;
    table_fill(fill, source, cell.bounds, group, paint)
}

fn table_fill(
    fill: &Element,
    source: &str,
    [x, y, w, h]: [f32; 4],
    group: TextGroupTransform,
    paint: &TablePaint<'_>,
) -> Option<Vec<crate::layout::Draw>> {
    use crate::{
        layout::Draw,
        model::PathCommand::{Close, Line, Move},
    };
    let map = |point: [f32; 2]| group.map_scaled(point.map(|v| v * group.scale));
    let [a, b, c, d] = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(map);
    let colors = paint.colors;
    let referenced = fill.local() == "fillRef";
    let (fill, placeholder) = if referenced {
        let placeholder = fill
            .elements()
            .next()
            .and_then(|c| colors.resolve_alpha(c, None));
        (colors.fill_matrix_style(fill)?, placeholder)
    } else {
        (fill, None)
    };
    if fill.local() == "blipFill" {
        let source = if referenced {
            colors.format_part?
        } else {
            source
        };
        return table_image_fill(fill, source, [x, y, w, h], group, paint, placeholder);
    }
    if fill.local() == "pattFill" {
        let pattern = colors.pattern(fill, placeholder)?;
        let image = rectangular_pattern(&pattern, [w * group.scale, h * group.scale])?;
        return Some(vec![Draw::AffineImage {
            corners: [a, b, d],
            image,
        }]);
    }
    let commands = vec![Move(a), Line(b), Line(c), Line(d), Close];
    if fill.local() == "gradFill" {
        let gradient = parse_gradient(fill, colors, placeholder)?;
        return positioned_gradient(gradient, &commands, [w, h], |[u, v]| {
            map([x + u * w, y + v * h])
        })
        .map(|draw| vec![draw]);
    }
    if fill.local() != "solidFill" {
        return None;
    }
    let (rgb, alpha) = colors.resolve_alpha(fill.elements().next()?, placeholder)?;
    let [red, green, blue] = to_rgb(rgb);
    Some(vec![Draw::Path {
        commands,
        fill: Some([red, green, blue, (alpha * 255.).round() as u8]),
        stroke: None,
    }])
}

#[test]
fn table_pattern_fill_follows_cell_bounds() {
    let fill = super::xml::parse(
        br#"
        <a:pattFill xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" prst="lgCheck">
          <a:fgClr><a:srgbClr val="112233"/></a:fgClr>
          <a:bgClr><a:srgbClr val="DDEEFF"/></a:bgClr>
        </a:pattFill>"#,
    )
    .unwrap();
    let paint = TablePaint {
        package: &Package::default(),
        part: "",
        styles_part: None,
        colors: &ThemeColors {
            theme: None,
            map: None,
            overrides: None,
            slide_override: None,
            format_part: None,
        },
        images: BackgroundImageCache::default(),
    };
    let group = TextGroupTransform {
        scale: 1.,
        rotation: 0.,
        origin: [0.; 2],
        group_affine: None,
        hidden: false,
    };
    let draws = table_fill(&fill, "", [10., 20., 60., 40.], group, &paint).unwrap();
    let [crate::layout::Draw::AffineImage { corners, image }] = draws.as_slice() else {
        panic!("expected one pattern image in the cell");
    };
    assert_eq!(*corners, [[10., 20.], [70., 20.], [10., 60.]]);
    assert!(image.pixels.chunks_exact(4).any(|p| p == [17, 34, 51, 255]));
    assert!(
        image
            .pixels
            .chunks_exact(4)
            .any(|p| p == [221, 238, 255, 255])
    );
}

fn table_image_fill(
    fill: &Element,
    source: &str,
    [x, y, width, height]: [f32; 4],
    group: TextGroupTransform,
    paint: &TablePaint<'_>,
    placeholder: Option<([f64; 3], f64)>,
) -> Option<Vec<crate::layout::Draw>> {
    use crate::layout::Draw;
    if group.rotation != 0.
        && matches!(
            fill.attr("rotWithShape").map(str::trim),
            Some("0" | "false")
        )
    {
        return None;
    }
    let crop = picture_insets(fill.child_ns("srcRect", A))?;
    let rels = paint.package.get(&relationship_part(source)).ok()?;
    let target = embedded_image_part(&rels, source, fill)?;
    let decode = |flip: [bool; 2]| {
        cached_slide_image(
            &mut paint.images.borrow_mut(),
            paint.package,
            &target,
            crop,
            flip,
            fill,
            |color| paint.colors.resolve_alpha(color, placeholder),
        )
    };
    if let Some(tile) = fill.child_ns("tile", A) {
        let mut draws = background_tiles(fill, tile, paint.package.parts.get(&target)?, decode)?
            .draws(width, height);
        if draws.is_empty() {
            return None;
        }
        let map =
            |[u, v]: [f32; 2]| group.map_scaled([(x + u) * group.scale, (y + v) * group.scale]);
        for draw in &mut draws {
            if let Draw::Image {
                x,
                y,
                w,
                h,
                rotation,
                ..
            } = draw
            {
                let center = map([*x + *w / 2., *y + *h / 2.]);
                *w *= group.scale;
                *h *= group.scale;
                *x = center[0] - *w / 2.;
                *y = center[1] - *h / 2.;
                *rotation = group.rotation;
            }
        }
        draws.insert(
            0,
            Draw::ClipPolygon([[0., 0.], [width, 0.], [width, height], [0., height]].map(map)),
        );
        draws.push(Draw::EndClip);
        return Some(draws);
    }
    let inset = picture_insets(
        fill.child_ns("stretch", A)
            .and_then(|stretch| stretch.child_ns("fillRect", A)),
    )?;
    if inset.iter().any(|offset| *offset < 0) {
        return None;
    }
    let [left, top, right, bottom] = inset.map(|value| value as f32 / 100_000.);
    let w = width * (1. - left - right) * group.scale;
    let h = height * (1. - top - bottom) * group.scale;
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return None;
    }
    let center = group.map_scaled([
        (x + width * left) * group.scale + w / 2.,
        (y + height * top) * group.scale + h / 2.,
    ]);
    Some(vec![Draw::Image {
        x: center[0] - w / 2.,
        y: center[1] - h / 2.,
        w,
        h,
        image: decode([false; 2])?,
        rotation: group.rotation,
    }])
}

fn table_border_stroke(
    line: &Element,
    scale: f32,
    colors: &ThemeColors<'_>,
) -> Option<crate::model::ShapeStroke> {
    let (line, placeholder) = if line.local() == "lnRef" {
        let index = line.attr("idx")?.parse::<usize>().ok()?.checked_sub(1)?;
        let placeholder = line
            .elements()
            .next()
            .and_then(|color| colors.resolve_alpha(color, None));
        (colors.matrix_style("lnStyleLst", index)?, placeholder)
    } else {
        (line, None)
    };
    let color = line.child_ns("solidFill", A)?.elements().next()?;
    let (rgb, alpha) = colors.resolve_alpha(color, placeholder)?;
    let [r, g, b] = to_rgb(rgb);
    let alpha = (alpha * 255.).round() as u8;
    let width = text_points(line.attr("w").unwrap_or("12700"))? * scale;
    let dash = line_dash(dash_properties(line), width)?;
    (width.is_finite() && width > 0. && alpha != 0).then_some(crate::model::ShapeStroke {
        color: [r, g, b, alpha],
        width,
        dash,
        style: super::shapes::stroke_style(&[Some(line)]),
    })
}

fn dash_properties(line: &Element) -> Option<&Element> {
    line.child_ns("prstDash", A)
        .or_else(|| line.child_ns("custDash", A))
}

fn line_dash(dash: Option<&Element>, width: f32) -> Option<Vec<f32>> {
    if let Some(custom) = dash.filter(|dash| dash.local() == "custDash") {
        let mut lengths = Vec::new();
        for stop in custom
            .elements()
            .filter(|stop| stop.local() == "ds" && stop.namespace_uri() == Some(A))
        {
            for attr in ["d", "sp"] {
                let ratio = super::colors::drawing_percentage(stop.attr(attr)?)?;
                let length = (ratio * f64::from(width)) as f32;
                if !length.is_finite() || length <= 0. {
                    return None;
                }
                lengths.push(length);
            }
        }
        return lengths.iter().sum::<f32>().is_finite().then_some(lengths);
    }
    Some(match dash.and_then(|dash| dash.attr("val")) {
        None | Some("solid") => Vec::new(),
        Some("dot" | "sysDot") => vec![width, width * 2.],
        Some("dash" | "sysDash") => vec![width * 4., width * 3.],
        Some("lgDash") => vec![width * 8., width * 3.],
        Some("dashDot" | "sysDashDot") => vec![width * 4., width * 3., width, width * 3.],
        Some("lgDashDot") => vec![width * 8., width * 3., width, width * 3.],
        Some("lgDashDotDot") => vec![width * 8., width * 3., width, width * 3., width, width * 3.],
        Some("sysDashDotDot") => vec![width * 4., width * 3., width, width * 3., width, width * 3.],
        _ => return None,
    })
}

#[test]
fn slide_table_prints_vertical_cells_after_reopening() {
    use crate::layout::{self, Draw, PrintScope, TextEngine};

    let part = "ppt/slides/wxele-slide1.xml";
    for direction in ["eaVert", "wordArtVert", "wordArtVertRtl"] {
        let (first, next, column) = if direction == "eaVert" {
            ("東", "京", "都")
        } else {
            ("A", "1", "B")
        };
        let mut package = write(&Document::new(Kind::Presentation)).unwrap();
        let mut slide = package.get(part).unwrap();
        let table = super::xml::parse(format!(r#"
        <p:graphicFrame xmlns:p="{P}" xmlns:a="{A}">
          <p:nvGraphicFramePr><p:cNvPr id="42" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
          <p:xfrm><a:off x="1270000" y="1270000"/><a:ext cx="2540000" cy="1270000"/></p:xfrm>
          <a:graphic><a:graphicData uri="{A}/table"><a:tbl><a:tblPr/>
            <a:tblGrid><a:gridCol w="1270000"/><a:gridCol w="1270000"/></a:tblGrid>
            <a:tr h="1270000">
              <a:tc><a:txBody><a:bodyPr vert="eaVert"/><a:lstStyle/>
                <a:p><a:r><a:rPr lang="ja-JP" sz="1800"/><a:t>大阪</a:t></a:r></a:p>
              </a:txBody><a:tcPr vert="horz"/></a:tc>
              <a:tc><a:txBody><a:bodyPr/><a:lstStyle/>
                <a:p><a:r><a:rPr lang="ja-JP" sz="1800"/><a:t>{first}{next}</a:t></a:r></a:p>
                <a:p><a:r><a:rPr lang="ja-JP" sz="1800"/><a:t>{column}</a:t></a:r></a:p>
              </a:txBody><a:tcPr vert="{direction}"/></a:tc>
            </a:tr>
          </a:tbl></a:graphicData></a:graphic>
        </p:graphicFrame>"#).as_bytes()).unwrap();
        slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .push(table);
        package.put(part, &slide);
        let doc = read(package).unwrap();
        let reopened = read(write(&doc).unwrap()).unwrap();
        let mut edited = reopened.clone();
        let Content::Slides(slides) = &mut edited.content else {
            unreachable!()
        };
        slides[0].body.push_str("\n追");
        let edited = read(write(&edited).unwrap()).unwrap();
        let mut trimmed = edited.clone();
        let Content::Slides(slides) = &mut trimmed.content else {
            unreachable!()
        };
        let body = &mut slides[0].body;
        body.truncate(body.strip_suffix("\n追").unwrap().len());
        let trimmed = read(write(&trimmed).unwrap()).unwrap();
        for (doc, has_added_paragraph) in [
            (doc, false),
            (reopened, false),
            (edited, true),
            (trimmed, false),
        ] {
            let pages =
                layout::print_pages_for(&doc, &mut TextEngine::default(), PrintScope::Workbook)
                    .unwrap();
            let glyph = |text| {
                pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing printed glyph {text}"))
            };
            assert!(glyph(first).y < glyph(next).y);
            assert_eq!(glyph(first).x > glyph(column).x, direction != "wordArtVert");
            assert_eq!(glyph(first).rotation, 0.);
            assert_eq!(glyph(next).rotation, 0.);
            assert!(glyph("大").x < glyph("阪").x);
            assert!((glyph("大").y - glyph("阪").y).abs() < 0.01);
            if has_added_paragraph {
                assert_eq!(glyph(column).x > glyph("追").x, direction != "wordArtVert");
            } else {
                assert!(
                    !pages[0]
                        .draws
                        .iter()
                        .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "追"))
                );
            }
        }
    }
}

#[test]
fn trailing_paragraph_is_printed_when_last_table_slot_is_merged() {
    use crate::layout::{self, Draw, TextEngine};

    let part = "ppt/slides/wxele-slide1.xml";
    let mut package = write(&Document::new(Kind::Presentation)).unwrap();
    let mut slide = package.get(part).unwrap();
    let table = super::xml::parse(format!(r#"
        <p:graphicFrame xmlns:p="{P}" xmlns:a="{A}">
          <p:nvGraphicFramePr><p:cNvPr id="42" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
          <p:xfrm><a:off x="1270000" y="1270000"/><a:ext cx="2540000" cy="1270000"/></p:xfrm>
          <a:graphic><a:graphicData uri="{A}/table"><a:tbl><a:tblPr/>
            <a:tblGrid><a:gridCol w="1270000"/><a:gridCol w="1270000"/></a:tblGrid>
            <a:tr h="1270000">
              <a:tc gridSpan="2"><a:txBody><a:bodyPr/><a:p><a:r><a:t>表</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
              <a:tc hMerge="1"><a:txBody><a:bodyPr/><a:p><a:r><a:t>隠</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
            </a:tr>
          </a:tbl></a:graphicData></a:graphic>
        </p:graphicFrame>"#).as_bytes()).unwrap();
    let mut lower_table = table.clone();
    lower_table
        .child_ns_mut("nvGraphicFramePr", P)
        .unwrap()
        .child_ns_mut("cNvPr", P)
        .unwrap()
        .set("id", "43");
    lower_table
        .child_ns_mut("xfrm", P)
        .unwrap()
        .child_ns_mut("off", A)
        .unwrap()
        .set("y", "3302000");
    let tree = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap();
    tree.push(lower_table);
    tree.push(table);
    package.put(part, &slide);
    let mut doc = read(package).unwrap();
    let mut wrapped = doc.clone();
    let Content::Slides(slides) = &mut wrapped.content else {
        unreachable!()
    };
    slides[0].body.push('\n');
    slides[0].body.push_str(&"続".repeat(52));
    let wrapped = read(write(&wrapped).unwrap()).unwrap();
    let pages = layout::pages(&wrapped, &mut TextEngine::default()).unwrap();
    let line_positions: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "続" => Some(glyph.y),
            _ => None,
        })
        .collect();
    assert_eq!(line_positions.len(), 52);
    assert!(line_positions.windows(2).any(|pair| pair[0] < pair[1]));
    assert!(
        line_positions.iter().all(|&y| y < 100.),
        "{line_positions:?}"
    );
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].body.push_str("\n追");
    let reopened = read(write(&doc).unwrap()).unwrap();
    for doc in [doc, reopened] {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let printed: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            printed.contains('表') && printed.contains('追') && !printed.contains('隠'),
            "{printed}"
        );
        let added = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "追" => Some(glyph),
                _ => None,
            })
            .unwrap();
        assert!(
            (200. ..260.).contains(&added.y),
            "new paragraph does not fit between the tables: {}",
            added.y
        );
    }
}

#[test]
fn pptx_prints_patterned_underlines_after_round_trip() {
    use crate::layout::{Draw, TextEngine, pages};
    let mut package = write(&Document::new(Kind::Presentation)).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let shape = super::xml::parse(
        format!(
            r#"<p:sp xmlns:a="{A}" xmlns:p="{P}">
              <p:nvSpPr><p:cNvPr id="90" name="Underlines"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>
              <p:spPr><a:xfrm><a:off x="508000" y="1270000"/><a:ext cx="5080000" cy="1270000"/></a:xfrm>
                <a:prstGeom prst="rect"><a:avLst/></a:prstGeom>
              </p:spPr>
              <p:txBody><a:bodyPr/><a:lstStyle/>
                <a:p><a:r><a:rPr sz="1800" u="wavyDbl"><a:solidFill><a:srgbClr val="1280AB"/></a:solidFill></a:rPr>
                  <a:t>Wave 東京</a:t></a:r></a:p>
                <a:p><a:r><a:rPr sz="1800" u="dottedHeavy"><a:uFill><a:solidFill><a:srgbClr val="991234"/></a:solidFill></a:uFill></a:rPr>
                  <a:t>Dot 東京</a:t></a:r></a:p>
              </p:txBody>
            </p:sp>"#
        )
        .as_bytes(),
    )
    .unwrap();
    root.child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .push(shape);
    package.put(part, &root);
    let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
    let print = pages(&doc, &mut TextEngine::default()).unwrap();
    let draws = &print[0].draws;
    assert!(
        draws
            .iter()
            .filter(|draw| matches!(
                draw,
                Draw::Path { commands, stroke: Some(stroke), .. }
                    if stroke.color == [18, 128, 171, 255]
                        && commands.iter().any(|command| matches!(command, PathCommand::Quad(_)))
            ))
            .count()
            >= 2
    );
    assert!(
        draws
            .iter()
            .filter(|draw| matches!(
                draw,
                Draw::Line {
                    color: [153, 18, 52],
                    ..
                }
            ))
            .count()
            > 2
    );
}

#[test]
fn slide_group_affine_preserves_drawings_and_table_text() {
    use crate::layout::{self, Draw, TextEngine};
    use image::ImageEncoder;
    let mut package = write(&Document::new(Kind::Presentation)).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let rel_part = relationship_part(part);
    let mut rels = package.get(&rel_part).unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", "rIdImage")
            .with("Type", &format!("{R}/image"))
            .with("Target", "../media/crop.png"),
    );
    package.put(&rel_part, &rels);
    add_type(&mut package, "/ppt/media/crop.png", "image/png").unwrap();
    let colors = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 0, 255],
    ];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(colors.as_flattened(), 4, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    package.parts.insert("ppt/media/crop.png".into(), png);

    let group = super::xml::parse(
        format!(
            r#"
      <p:grpSp xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}">
        <p:nvGrpSpPr><p:cNvPr id="90" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
        <p:grpSpPr><a:xfrm rot="5400000">
          <a:off x="254000" y="381000"/><a:ext cx="1016000" cy="254000"/>
          <a:chOff x="0" y="0"/><a:chExt cx="508000" cy="254000"/>
        </a:xfrm></p:grpSpPr>
        <p:pic>
          <p:nvPicPr><p:cNvPr id="91" name="Picture"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>
          <p:blipFill><a:blip r:embed="rIdImage"/><a:srcRect l="25000"/>
            <a:stretch><a:fillRect/></a:stretch></p:blipFill>
          <p:spPr><a:xfrm rot="5400000" flipH="true">
            <a:off x="127000" y="63500"/><a:ext cx="254000" cy="127000"/>
          </a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr>
        </p:pic>
        <p:sp>
          <p:nvSpPr><p:cNvPr id="92" name="Text shape"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
          <p:spPr><a:xfrm flipH="1"><a:off x="63500" y="25400"/><a:ext cx="254000" cy="152400"/></a:xfrm>
            <a:prstGeom prst="rect"><a:avLst/></a:prstGeom>
            <a:solidFill><a:srgbClr val="12ABCD"/></a:solidFill>
          </p:spPr>
          <p:txBody><a:bodyPr lIns="12700" rIns="38100" tIns="0" bIns="0" horzOverflow="clip" vertOverflow="clip"/><a:lstStyle/>
            <a:p><a:r><a:rPr sz="800"/><a:t>回</a:t></a:r></a:p>
          </p:txBody>
        </p:sp>
        <p:cxnSp>
          <p:nvCxnSpPr><p:cNvPr id="93" name="Connector"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr>
          <p:spPr><a:xfrm><a:off x="63500" y="215900"/><a:ext cx="254000" cy="0"/></a:xfrm>
            <a:prstGeom prst="line"><a:avLst/></a:prstGeom>
            <a:ln w="12700"><a:solidFill><a:srgbClr val="AB4321"/></a:solidFill>
              <a:tailEnd type="triangle"/>
            </a:ln>
          </p:spPr>
        </p:cxnSp>
        <p:graphicFrame>
          <p:nvGraphicFramePr><p:cNvPr id="94" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
          <p:xfrm flipV="1"><a:off x="381000" y="25400"/><a:ext cx="127000" cy="127000"/></p:xfrm>
          <a:graphic><a:graphicData uri="{A}/table"><a:tbl>
            <a:tblPr/><a:tblGrid><a:gridCol w="127000"/></a:tblGrid>
            <a:tr h="127000"><a:tc>
              <a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz="600"/><a:t>表</a:t></a:r></a:p></a:txBody>
              <a:tcPr marL="0" marR="0" marT="0" marB="0">
                <a:lnT w="12700"><a:solidFill><a:srgbClr val="B51936"/></a:solidFill></a:lnT>
                <a:solidFill><a:srgbClr val="E6DC85"/></a:solidFill>
              </a:tcPr>
            </a:tc></a:tr>
          </a:tbl></a:graphicData></a:graphic>
        </p:graphicFrame>
      </p:grpSp>
    "#
        )
        .as_bytes(),
    )
    .unwrap();
    let mut root = package.get(part).unwrap();
    root.child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .push(group);
    package.put(part, &root);
    let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let (corners, image) = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::AffineImage { corners, image } => Some((corners, image)),
            _ => None,
        })
        .unwrap();
    assert_eq!(*corners, [[70., 50.], [50., 50.], [70., 30.]]);
    assert_eq!([image.width, image.height], [3, 1]);
    assert_eq!(
        image.pixels,
        [colors[3], colors[2], colors[1]].as_flattened()
    );
    use crate::model::PathCommand::{Close, Line, Move};
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Path { commands, fill: Some([18, 171, 205, 255]), .. }
            if commands.contains(&Move([68., 50.])) && commands.contains(&Line([56., 10.]))
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Path { commands, fill: Some([171, 67, 33, 255]), .. }
            if matches!(commands.as_slice(), [Move([53., 50.]), Line(_), Line(_), Close])
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph)
            if glyph.unicode == "回" && glyph.affine == Some([0., 2., -1., 0.])
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::ClipPolygon(corners)
            if *corners == [[68., 16.], [68., 48.], [56., 48.], [56., 16.]]
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Path { commands, fill: Some([230, 220, 133, 255]), .. }
            if commands.contains(&Move([58., 60.])) && commands.contains(&Line([68., 80.]))
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Path { commands, fill: Some([181, 25, 54, 255]), .. }
            if gradient_path_bounds(commands) == Some([57.5, 60., 1., 20.])
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph)
            if glyph.unicode == "表" && glyph.affine == Some([0., 2., 1., 0.])
    )));

    let glyph_position = |page: &layout::Page, character: &str| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == character => Some([glyph.x, glyph.y]),
                _ => None,
            })
            .unwrap()
    };
    for option in ["anchorCtr", "upright"] {
        let mut package = write(&doc).unwrap();
        let mut root = package.get(part).unwrap();
        root.child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .child_ns_mut("grpSp", P)
            .unwrap()
            .child_ns_mut("sp", P)
            .unwrap()
            .child_ns_mut("txBody", P)
            .unwrap()
            .child_ns_mut("bodyPr", A)
            .unwrap()
            .set(option, "1");
        package.put(part, &root);
        let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
        let changed = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        if option == "upright" {
            assert!(changed[0].draws.iter().any(|draw| matches!(
                draw, Draw::ClipPolygon(corners)
                    if *corners == [[56., 16.], [68., 16.], [68., 48.], [56., 48.]]
            )));
            assert!(changed[0].draws.iter().any(|draw| matches!(
                draw, Draw::Glyph(glyph)
                    if glyph.unicode == "回" && glyph.affine == Some([1., 0., 0., 2.])
            )));
        } else {
            assert!(glyph_position(&changed[0], "回")[1] > glyph_position(&pages[0], "回")[1] + 2.);
        }
        assert_eq!(
            glyph_position(&changed[0], "表"),
            glyph_position(&pages[0], "表")
        );
    }

    let mut package = write(&doc).unwrap();
    let mut slide = package.get(part).unwrap();
    let group = slide
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .child_ns_mut("grpSp", P)
        .unwrap();
    let mut table_group = group.clone();
    group.remove_ns("graphicFrame", P);
    for name in ["sp", "pic", "cxnSp"] {
        table_group.remove_ns(name, P);
    }
    let master_part = "ppt/slideMasters/wxeleBlankMaster.xml";
    let mut master = package.get(master_part).unwrap();
    master
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .push(table_group);
    package.put(part, &slide);
    package.put(master_part, &master);
    let doc = read(write(&read(package).unwrap()).unwrap()).unwrap();
    let inherited = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(
        glyph_position(&inherited[0], "表"),
        glyph_position(&pages[0], "表")
    );
    let order = |character: &str| {
        inherited[0]
            .draws
            .iter()
            .position(|draw| {
                matches!(
                    draw, Draw::Glyph(glyph) if glyph.unicode == character
                )
            })
            .unwrap()
    };
    assert!(order("表") < order("回"));
}

fn slide_pictures(
    package: &Package,
    part: &str,
    shapes: &[(&Element, TextGroupTransform)],
    colors: &ThemeColors<'_>,
) -> Vec<(usize, crate::layout::Draw)> {
    if !shapes.iter().any(|(shape, _)| shape.local() == "pic") {
        return Vec::new();
    }
    let Ok(rels) = package.get(&relationship_part(part)) else {
        return Vec::new();
    };
    let mut decoded = BTreeMap::new();
    shapes
        .iter()
        .enumerate()
        .filter_map(|(order, &(shape, group))| {
            if shape.local() != "pic" || group.hidden {
                return None;
            }
            let fill = shape.child_ns("blipFill", P)?;
            let target = embedded_image_part(&rels, part, fill)?;
            let properties = shape.child_ns("spPr", P)?;
            if fill.child_ns("tile", A).is_some()
                || properties.child_ns("custGeom", A).is_some()
                || properties
                    .child_ns("prstGeom", A)
                    .and_then(|geometry| geometry.attr("prst"))
                    .is_some_and(|preset| preset != "rect")
            {
                return None;
            }
            let transform = properties.child_ns("xfrm", A)?;
            let off = transform.child_ns("off", A)?;
            let ext = transform.child_ns("ext", A)?;
            let x = text_points(off.attr("x")?)?;
            let y = text_points(off.attr("y")?)?;
            let w = text_points(ext.attr("cx")?)? * group.scale;
            let h = text_points(ext.attr("cy")?)? * group.scale;
            if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
                return None;
            }
            let center = group.map_scaled([x * group.scale + w / 2., y * group.scale + h / 2.]);
            if !center.iter().all(|value| value.is_finite()) {
                return None;
            }
            let rotation = super::drawing_rotation_degrees(text_angle(transform.attr("rot"))?);
            let crop = picture_insets(fill.child_ns("srcRect", A))?;
            let flip =
                ["flipH", "flipV"].map(|axis| super::pictures::picture_flip(Some(transform), axis));
            let image =
                cached_slide_image(&mut decoded, package, &target, crop, flip, fill, |color| {
                    colors.resolve_alpha(color, None)
                })?;
            let draw = crate::layout::Draw::Image {
                x: center[0] - w / 2.,
                y: center[1] - h / 2.,
                w,
                h,
                image,
                rotation: (rotation + group.rotation).rem_euclid(360.),
            };
            let draw = if let Some(affine) = group.group_affine {
                let corners = draw.image_corners().map(|point| affine.map(point));
                let crate::layout::Draw::Image { image, .. } = draw else {
                    unreachable!()
                };
                crate::layout::Draw::AffineImage { corners, image }
            } else {
                draw
            };
            Some((order, draw))
        })
        .collect()
}

fn drawing_fill(node: &Element) -> Option<&Element> {
    node.elements().find(|item| {
        item.namespace_uri() == Some(A)
            && matches!(
                item.local(),
                "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill"
            )
    })
}

fn connector_marker(
    marker: &Element,
    tip: [f32; 2],
    inward: [f32; 2],
    stroke: &crate::model::ShapeStroke,
) -> Option<crate::layout::Draw> {
    crate::layout::line_marker(
        marker.attr("type")?,
        [
            marker.attr("w").unwrap_or("med"),
            marker.attr("len").unwrap_or("med"),
        ],
        tip,
        inward,
        stroke,
    )
}

#[test]
fn slide_background_pattern_covers_the_page_with_one_image() {
    let mut package = write(&Document::new(Kind::Presentation)).unwrap();
    let loaded = read(package.clone()).unwrap();
    let Content::Slides(slides) = &loaded.content else {
        unreachable!()
    };
    let part = slides[0].source_part.as_deref().unwrap();
    let mut root = package.get(part).unwrap();
    let background = super::xml::parse(
        br#"
        <p:bg xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
              xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <p:bgPr><a:pattFill prst="lgCheck"><a:fgClr><a:srgbClr val="112233"/></a:fgClr>
            <a:bgClr><a:srgbClr val="DDEEFF"/></a:bgClr></a:pattFill></p:bgPr>
        </p:bg>"#,
    )
    .unwrap();
    let common = root.child_mut("cSld").unwrap();
    common.children.insert(0, Node::Element(background));
    package.put(part, &root);
    let loaded = read(package).unwrap();
    let Content::Slides(slides) = &loaded.content else {
        unreachable!()
    };
    let scene = slide_text(&loaded, &slides[0], &mut Default::default());
    let draws = scene.background_fill.unwrap().draws(120., 90.);
    let [
        crate::layout::Draw::Image {
            x, y, w, h, image, ..
        },
    ] = draws.as_slice()
    else {
        panic!("expected one background image");
    };
    assert_eq!((*x, *y, *w, *h), (0., 0., 120., 90.));
    assert!(image.pixels.chunks_exact(4).any(|p| p == [17, 34, 51, 255]));
    assert!(
        image
            .pixels
            .chunks_exact(4)
            .any(|p| p == [221, 238, 255, 255])
    );
}

#[test]
fn slide_pattern_fill_draws_both_colors_and_clips_to_the_shape() {
    let slide = super::xml::parse(
        br#"
        <p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
               xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <p:cSld><p:spTree><p:sp><p:spPr>
            <a:xfrm><a:off x="0" y="0"/><a:ext cx="762000" cy="762000"/></a:xfrm>
            <a:prstGeom prst="ellipse"/>
            <a:pattFill prst="lgCheck"><a:fgClr><a:srgbClr val="CC2200"/></a:fgClr>
              <a:bgClr><a:srgbClr val="F0E090"/></a:bgClr></a:pattFill>
          </p:spPr></p:sp></p:spTree></p:cSld>
        </p:sld>"#,
    )
    .unwrap();
    let (shape, transform) = slide_shapes(&slide)[0];
    let colors = ThemeColors {
        theme: None,
        map: None,
        overrides: None,
        slide_override: None,
        format_part: None,
    };
    let draws = slide_shape(shape, transform, &colors).unwrap();
    let crate::layout::Draw::AffineImage { image, .. } = &draws[0] else {
        panic!("expected the clipped pattern image");
    };
    let pixels = || image.pixels.chunks_exact(4);
    assert_eq!(pixels().next().unwrap()[3], 0);
    assert!(pixels().any(|pixel| pixel == [204, 34, 0, 255]));
    assert!(pixels().any(|pixel| pixel == [240, 224, 144, 255]));
}

fn slide_shape(
    shape: &Element,
    group: TextGroupTransform,
    colors: &ThemeColors<'_>,
) -> Option<Vec<crate::layout::Draw>> {
    use crate::{layout::Draw, model::ShapeStroke};
    let properties = shape.child_ns("spPr", P)?;
    let connector = shape.local() == "cxnSp";
    let paint = |fill: &Element, placeholder| {
        if fill.namespace_uri() != Some(A) || fill.local() != "solidFill" {
            return None;
        }
        let (rgb, alpha) = colors.resolve_alpha(fill.elements().next()?, placeholder)?;
        let [r, g, b] = to_rgb(rgb);
        Some([r, g, b, (alpha * 255.).round() as u8])
    };
    let style = shape.child_ns("style", P);
    let reference_color =
        |reference: &Element| colors.resolve_alpha(reference.elements().next()?, None);
    let fill_source = if connector {
        None
    } else if let Some(direct) = drawing_fill(properties) {
        Some((direct, None))
    } else {
        style.and_then(|style| {
            let reference = style.child_ns("fillRef", A)?;
            Some((
                colors.fill_matrix_style(reference)?,
                reference_color(reference),
            ))
        })
    };
    let fill = fill_source.and_then(|(source, placeholder)| paint(source, placeholder));
    let gradient =
        fill_source.and_then(|(source, placeholder)| parse_gradient(source, colors, placeholder));
    let pattern = fill_source.and_then(|(source, placeholder)| {
        (source.local() == "pattFill")
            .then(|| colors.pattern(source, placeholder))
            .flatten()
    });
    let line_reference = style.and_then(|style| style.child_ns("lnRef", A));
    let theme_line = line_reference.and_then(|reference| {
        let index = reference
            .attr("idx")?
            .parse::<usize>()
            .ok()?
            .checked_sub(1)?;
        colors
            .matrix_style("lnStyleLst", index)
            .filter(|line| line.local() == "ln")
    });
    let direct_line = properties.child_ns("ln", A);
    let stroke = (|| {
        let lines = [direct_line, theme_line];
        let width = lines
            .iter()
            .flatten()
            .find_map(|line| line.attr("w"))
            .unwrap_or("12700");
        let width = text_points(width)? * group.scale;
        let color = if let Some(direct) = direct_line.and_then(drawing_fill) {
            paint(direct, None)?
        } else {
            paint(
                drawing_fill(theme_line?)?,
                line_reference.and_then(reference_color),
            )?
        };
        let dash = line_dash(lines.into_iter().flatten().find_map(dash_properties), width)?;
        (width.is_finite() && width > 0.).then_some(ShapeStroke {
            color,
            width,
            dash,
            style: super::shapes::stroke_style(&lines),
        })
    })();
    if fill.is_none() && gradient.is_none() && pattern.is_none() && stroke.is_none() {
        return None;
    }
    let transform = properties.child_ns("xfrm", A)?;
    let off = transform.child_ns("off", A)?;
    let ext = transform.child_ns("ext", A)?;
    let x = text_points(off.attr("x")?)? * group.scale;
    let y = text_points(off.attr("y")?)? * group.scale;
    let width = text_points(ext.attr("cx")?)?;
    let height = text_points(ext.attr("cy")?)?;
    let w = width * group.scale;
    let h = height * group.scale;
    if ![x, y, w, h].iter().all(|v| v.is_finite())
        || w < 0.
        || h < 0.
        || (!connector && (w == 0. || h == 0.))
        || (w == 0. && h == 0.)
    {
        return None;
    }
    let paths = if properties.child_ns("custGeom", A).is_some() {
        super::shapes::parse_custom_paths(properties, [width, height]).ok()?
    } else {
        let geometry = super::shapes::parse_geometry(properties, [width, height]).ok()?;
        crate::shapes::paths_for_size(&geometry, w, h).ok()?
    };
    let rotation = super::drawing_rotation_degrees(text_angle(transform.attr("rot"))?);
    let (sin, cos) = crate::layout::rotation_trig(rotation);
    let direction = |axis| {
        if super::pictures::picture_flip(Some(transform), axis) {
            -1.
        } else {
            1.
        }
    };
    let (sx, sy) = (direction("flipH"), direction("flipV"));
    let point = |[u, v]: [f32; 2]| {
        let dx = (u - 0.5) * w * sx;
        let dy = (v - 0.5) * h * sy;
        group.map_scaled([
            x + w / 2. + cos * dx - sin * dy,
            y + h / 2. + sin * dx + cos * dy,
        ])
    };
    let mut draws = Vec::new();
    if let Some(pattern) = pattern
        && paths.iter().any(|path| path.fill)
        && let Ok(([left, top, width, height], image)) = crate::layout::clip_shape_picture(
            &pattern,
            &paths,
            [w, h],
            [false; 2],
            [0.; 4],
            Some(super::shapes::PATTERN_TILE),
        )
    {
        draws.push(Draw::AffineImage {
            corners: [
                point([left / w, top / h]),
                point([(left + width) / w, top / h]),
                point([left / w, (top + height) / h]),
            ],
            image,
        });
    }
    for path in paths {
        let body = crate::layout::rotate_shape_draw(
            Draw::Path {
                commands: path.commands,
                fill: fill
                    .filter(|_| path.fill)
                    .map(|color| path.shading.apply(color)),
                stroke: stroke.clone().filter(|_| path.stroke),
            },
            &point,
            0.,
        )
        .ok()?;
        let mut markers = Vec::new();
        if connector
            && let Draw::Path {
                commands,
                stroke: Some(stroke),
                ..
            } = &body
        {
            let lines = [direct_line, theme_line];
            let ends = crate::layout::path_end_directions(commands);
            for (name, direction) in ["headEnd", "tailEnd"].into_iter().zip(ends) {
                if let Some((tip, inward)) = direction
                    && let Some(end) = lines
                        .iter()
                        .flatten()
                        .find_map(|line| line.child_ns(name, A))
                    && let Some(marker) = connector_marker(end, tip, inward, stroke)
                {
                    markers.push(marker);
                }
            }
        }
        if path.fill
            && let Draw::Path { commands, .. } = &body
        {
            draws.extend(gradient.clone().and_then(|gradient| {
                positioned_gradient(gradient.shaded(path.shading), commands, [w, h], point)
            }));
        }
        draws.push(body);
        draws.extend(markers);
    }
    if let Some(affine) = group.group_affine {
        crate::layout::shear_draws(&draws, &|point| affine.map(point), affine.linear)
    } else {
        Some(draws)
    }
}

pub(crate) fn positioned_gradient(
    gradient: SlideGradient,
    commands: &[crate::model::PathCommand],
    [width, height]: [f32; 2],
    point: impl Fn([f32; 2]) -> [f32; 2],
) -> Option<crate::layout::Draw> {
    use crate::layout::Draw;
    let [left, top, bw, bh] = gradient_path_bounds(commands)?;
    let rotate = gradient.rotate_with_shape;
    let (gw, gh) = if rotate { (width, height) } else { (bw, bh) };
    let mut draw = gradient.draw(gw, gh);
    if let Draw::GradientFill {
        bounds,
        geometry,
        clip_path,
        ..
    } = &mut draw
    {
        *bounds = [left, top, bw, bh];
        *geometry = if rotate {
            geometry.map(|[x, y]| point([x / width, y / height]))
        } else {
            geometry.map(|[x, y]| [left + x, top + y])
        };
        *clip_path = Some(commands.to_vec());
    }
    Some(draw)
}

pub(crate) fn gradient_path_bounds(commands: &[crate::model::PathCommand]) -> Option<[f32; 4]> {
    use crate::model::PathCommand;
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for command in commands {
        let values: &[f32] = match command {
            PathCommand::Move(p) | PathCommand::Line(p) => p,
            PathCommand::Quad(p) => p,
            PathCommand::Cubic(p) => p,
            PathCommand::Close => &[],
        };
        for p in values.chunks_exact(2) {
            bounds = [
                bounds[0].min(p[0]),
                bounds[1].min(p[1]),
                bounds[2].max(p[0]),
                bounds[3].max(p[1]),
            ];
        }
    }
    let [left, top, right, bottom] = bounds;
    let (w, h) = (right - left, bottom - top);
    (w > 0. && h > 0. && w.is_finite() && h.is_finite()).then_some([left, top, w, h])
}

fn slide_text_boxes(
    shapes: &[(&Element, TextGroupTransform)],
    expected: usize,
    context: SlideTextContext<'_>,
    colors: &ThemeColors<'_>,
    package: &Package,
    part: &str,
) -> Option<Vec<SlideTextBox>> {
    let mut boxes = Vec::new();
    let mut start = 0;
    let layout = related_part(package, part, "slideLayout");
    let master = layout
        .as_deref()
        .and_then(|layout| related_part(package, layout, "slideMaster"));
    let mut images = SlideBulletImages {
        package,
        colors,
        parts: [
            Some(part.into()),
            layout,
            master,
            Some("ppt/presentation.xml".into()),
        ],
        decoded: BTreeMap::new(),
    };
    for (order, &(shape, group)) in shapes.iter().enumerate() {
        if shape.local() == "graphicFrame" {
            if group.hidden {
                visit_slide_paragraphs(shape, true, &mut |_, _| start += 1);
                continue;
            }
            if let Some((cells, _)) = slide_table_cells(shape) {
                for cell in cells {
                    let Some(body) = cell.node.child_ns("txBody", A) else {
                        continue;
                    };
                    let inherited = [None, None, None, context.default_text];
                    let mut numbers = [None; 9];
                    let mut paragraphs: Vec<_> = body
                        .elements()
                        .filter(|p| p.namespace_uri() == Some(A) && p.local() == "p")
                        .map(|p| {
                            slide_paragraph_layout(
                                p,
                                body.child_ns("lstStyle", A),
                                inherited,
                                &mut numbers,
                                colors,
                                &mut images,
                            )
                        })
                        .collect();
                    let count = paragraphs.len();
                    if count == 0 {
                        continue;
                    }
                    if cell.continuation {
                        start += count;
                        continue;
                    }
                    let properties = cell.node.child_ns("tcPr", A);
                    let body_properties = body.child_ns("bodyPr", A);
                    let direction = properties
                        .and_then(|p| p.attr("vert"))
                        .or_else(|| body_properties.and_then(|p| p.attr("vert")));
                    let inset = |key, default| {
                        properties
                            .and_then(|p| p.attr(key))
                            .and_then(text_points)
                            .unwrap_or(default)
                    };
                    let [x, y, w, h] = cell.bounds;
                    let left = inset("marL", 7.2);
                    let right = inset("marR", 7.2);
                    let top = inset("marT", 3.6);
                    let bottom = inset("marB", 3.6);
                    let center = [x + w / 2., y + h / 2.];
                    let (rotation, [x, y, w, h], [left, top, right, bottom]) = match direction {
                        Some("vert") => (
                            90.,
                            [center[0] - h / 2., center[1] - w / 2., h, w],
                            [top, right, bottom, left],
                        ),
                        Some("vert270") => (
                            270.,
                            [center[0] - h / 2., center[1] - w / 2., h, w],
                            [bottom, left, top, right],
                        ),
                        _ => (0., [x, y, w, h], [left, top, right, bottom]),
                    };
                    let vertical_anchor = match properties.and_then(|p| p.attr("anchor")) {
                        Some("ctr") => 0.5,
                        Some("b") => 1.,
                        _ => 0.,
                    };
                    let font_scale = slide_autofit(body_properties, &mut paragraphs);
                    boxes.push(SlideTextBox {
                        order,
                        hidden: group.hidden,
                        lines: start..start + count,
                        bounds: [
                            x + left,
                            y + top,
                            (w - left - right).max(0.),
                            (h - top - bottom).max(0.),
                        ],
                        rotation,
                        center,
                        group,
                        font_scale,
                        vertical_text: SlideVerticalText::from_xml(direction),
                        wrap: body_properties.and_then(|p| p.attr("wrap")) != Some("none"),
                        clip_horizontal: true,
                        clip_vertical: true,
                        vertical_anchor,
                        center_text_block: matches!(
                            properties.and_then(|p| p.attr("anchorCtr")),
                            Some("1" | "true" | "on")
                        ),
                        paragraphs,
                    });
                    start += count;
                }
            }
            continue;
        }
        if shape.local() != "sp" {
            continue;
        }
        let Some(text) = shape.child_ns("txBody", P) else {
            continue;
        };
        let list_style = text.child_ns("lstStyle", A);
        let ancestors = context
            .theme
            .map_or([None, None], |theme| theme.placeholder_ancestors(shape));
        let inherited = inherited_list_styles(shape, ancestors, context);
        let mut numbers = [None; 9];
        let mut paragraphs: Vec<_> = text
            .elements()
            .filter(|p| p.namespace_uri() == Some(A) && p.local() == "p")
            .map(|paragraph| {
                slide_paragraph_layout(
                    paragraph,
                    list_style,
                    inherited,
                    &mut numbers,
                    colors,
                    &mut images,
                )
            })
            .collect();
        let count = paragraphs.len();
        if count == 0 {
            continue;
        }
        if group.hidden {
            // Keep the later boxes' paragraph indices without requiring usable
            // positioning information for a shape that will never be drawn.
            start += count;
            continue;
        }
        let transform = std::iter::once(shape)
            .chain(ancestors.into_iter().flatten())
            .find_map(|shape| shape.child_ns("spPr", P)?.child_ns("xfrm", A))?;
        let body_properties = [
            text.child_ns("bodyPr", A),
            ancestors[0].and_then(|shape| shape.child_ns("txBody", P)?.child_ns("bodyPr", A)),
            ancestors[1].and_then(|shape| shape.child_ns("txBody", P)?.child_ns("bodyPr", A)),
        ];
        let body_attr = |name| {
            body_properties
                .iter()
                .flatten()
                .find_map(|body| body.attr(name))
        };
        let font_scale = slide_autofit(body_properties.into_iter().flatten(), &mut paragraphs);
        if !matches!(body_attr("spcFirstLastPara"), Some("1" | "true")) {
            paragraphs[0].before = None;
            paragraphs[count - 1].after = None;
        }
        let shape_angle = text_angle(transform.attr("rot"))?;
        let text_angle = text_angle(body_attr("rot"))?;
        let direction = body_attr("vert");
        let text_flow_angle = match direction {
            Some("vert") => 90.,
            Some("vert270") => 270.,
            None | Some("horz") => 0.,
            _ if SlideVerticalText::from_xml(direction).is_some() => 0.,
            _ => return None,
        };
        let upright = matches!(body_attr("upright"), Some("1" | "true"));
        if body_attr("numCol").is_some_and(|value| value != "1") {
            return None;
        }
        let vertical_anchor = match body_attr("anchor") {
            None | Some("t") => 0.,
            Some("ctr") => 0.5,
            Some("b") => 1.,
            _ => return None,
        };
        let off = transform.child_ns("off", A)?;
        let ext = transform.child_ns("ext", A)?;
        let inset = |name, default| text_points(body_attr(name).unwrap_or(default));
        let mut left = inset("lIns", "91440")?;
        let mut right = inset("rIns", "91440")?;
        let mut top = inset("tIns", "45720")?;
        let mut bottom = inset("bIns", "45720")?;
        // Flip the text area with the shape while keeping characters readable.
        if super::pictures::picture_flip(Some(transform), "flipH") {
            std::mem::swap(&mut left, &mut right);
        }
        if super::pictures::picture_flip(Some(transform), "flipV") {
            std::mem::swap(&mut top, &mut bottom);
        }
        let x = text_points(off.attr("x")?)?;
        let y = text_points(off.attr("y")?)?;
        let outer_width = text_points(ext.attr("cx")?)?;
        let outer_height = text_points(ext.attr("cy")?)?;
        let width = outer_width - left - right;
        let height = outer_height - top - bottom;
        // Keep the paragraph indices for the remaining boxes when these
        // insets consume the entire text area.
        let hidden = outer_width <= 0. || outer_height <= 0. || width <= 0. || height <= 0.;
        let center = [x + outer_width / 2., y + outer_height / 2.];
        let bounds = [x + left, y + top, width, height];
        let (bounds, center, group, rotation) = if upright && !hidden {
            let transform = group
                .group_affine
                .unwrap_or_else(|| group.affine())
                .rotate_about(center, super::drawing_rotation_degrees(shape_angle))?;
            let [a, b, c, d] = transform.linear;
            let angle = c.atan2(a).to_degrees().rem_euclid(360.);
            let [mut scale_x, mut scale_y] = [a.hypot(c), b.hypot(d)];
            let [mut width, mut height] = [width, height];
            if (45.0..135.0).contains(&angle) || (225.0..315.0).contains(&angle) {
                std::mem::swap(&mut width, &mut height);
                std::mem::swap(&mut scale_x, &mut scale_y);
            }
            let origin = transform.map([bounds[0] + bounds[2] / 2., bounds[1] + bounds[3] / 2.]);
            let group = TextGroupTransform {
                scale: 1.,
                rotation: 0.,
                origin: [0.; 2],
                group_affine: Some(SlideAffineTransform::rotation_scale(
                    0.,
                    [scale_x, scale_y],
                    origin,
                )),
                hidden,
            };
            (
                [-width / 2., -height / 2., width, height],
                [0.; 2],
                group,
                0.,
            )
        } else {
            (
                bounds,
                center,
                group,
                super::drawing_rotation_degrees(shape_angle + text_angle),
            )
        };
        let [x, y, width, height] = bounds;
        let bounds = match direction {
            Some("vert") => [
                center[0] + (y - center[1]),
                center[1] - (x + width - center[0]),
                height,
                width,
            ],
            Some("vert270") => [
                center[0] - (y + height - center[1]),
                center[1] + (x - center[0]),
                height,
                width,
            ],
            _ => bounds,
        };
        boxes.push(SlideTextBox {
            order,
            hidden,
            lines: start..start + count,
            bounds,
            rotation: (rotation + text_flow_angle).rem_euclid(360.),
            center,
            group,
            font_scale,
            wrap: body_attr("wrap") != Some("none"),
            vertical_text: SlideVerticalText::from_xml(direction),
            clip_horizontal: body_attr("horzOverflow") == Some("clip"),
            clip_vertical: matches!(body_attr("vertOverflow"), Some("clip" | "ellipsis")),
            vertical_anchor,
            center_text_block: matches!(body_attr("anchorCtr"), Some("1" | "true" | "on")),
            paragraphs,
        });
        start += count;
    }
    (start == expected).then_some(boxes)
}

#[derive(Clone, Copy, Default)]
struct TableTextStyle<'a> {
    bold: Option<bool>,
    italic: Option<bool>,
    color: Option<[u8; 3]>,
    latin: Option<&'a str>,
    east_asian: [Option<&'a str>; 4],
}

pub(crate) const EAST_ASIAN_SCRIPTS: [&str; 4] = ["Jpan", "Hang", "Hans", "Hant"];

pub(crate) fn drawing_theme_font<'a>(
    theme: Option<&'a Element>,
    name: &'a str,
    script: Option<&str>,
) -> Option<&'a str> {
    if !name.starts_with('+') {
        return (!name.is_empty()).then_some(name);
    }
    let (collection, region) = name.split_once('-')?;
    let collection = match collection {
        "+mj" => "majorFont",
        "+mn" => "minorFont",
        _ => return None,
    };
    let region = match region {
        "lt" => "latin",
        "ea" => "ea",
        "cs" => "cs",
        _ => return None,
    };
    let fonts = theme?.child_ns(collection, A)?;
    if (region != "latin" || script == Some("Viet"))
        && let Some(face) = script.and_then(|script| supplemental_font(fonts, script))
    {
        return Some(face);
    }
    fonts
        .child_ns(region, A)?
        .attr("typeface")
        .filter(|face| !face.is_empty())
}

type SlideParagraph<'a> = (
    &'a Element,
    SlideParagraphProperties<'a>,
    Option<TableTextStyle<'a>>,
);

fn collect_slide_paragraphs<'a>(
    parent: &'a Element,
    context: SlideTextContext<'a>,
    inherited: [Option<&'a Element>; 4],
    out: &mut Vec<SlideParagraph<'a>>,
    styles: Option<&'a Element>,
    colors: &ThemeColors<'_>,
) {
    if let Some(style) = slide_table(parent)
        .and_then(|table| table.child_ns("tblPr", A))
        .and_then(|props| TableStyle::new(props, styles))
        && let Some((cells, columns)) = slide_table_cells(parent)
    {
        for (index, cell) in cells.iter().enumerate() {
            let Some(body) = cell.node.child_ns("txBody", A) else {
                continue;
            };
            let mut text_style = TableTextStyle::default();
            for (_, region) in style.regions(
                index / columns,
                index % columns,
                cells.len() / columns,
                columns,
            ) {
                let Some(text) = region.child_ns("tcTxStyle", A) else {
                    continue;
                };
                let toggle = |name| match text.attr(name) {
                    Some("on") => Some(true),
                    Some("off") => Some(false),
                    _ => None,
                };
                text_style.bold = text_style.bold.or_else(|| toggle("b"));
                text_style.italic = text_style.italic.or_else(|| toggle("i"));
                text_style.color = text_style.color.or_else(|| {
                    text.elements()
                        .find_map(|color| colors.resolve(color, None).map(to_rgb))
                });
                let theme_font =
                    text.child_ns("fontRef", A)
                        .and_then(|font| match font.attr("idx") {
                            Some("major") => Some(("+mj-lt", "+mj-ea")),
                            Some("minor") => Some(("+mn-lt", "+mn-ea")),
                            _ => None,
                        });
                let explicit = |name| {
                    text.child_ns("font", A)?
                        .child_ns(name, A)?
                        .attr("typeface")
                        .filter(|face| !face.is_empty())
                };
                text_style.latin = text_style
                    .latin
                    .or_else(|| explicit("latin").or(theme_font.map(|(latin, _)| latin)));
                let fonts = text.child_ns("font", A);
                for (face, script) in text_style.east_asian.iter_mut().zip(EAST_ASIAN_SCRIPTS) {
                    *face = face.or_else(|| {
                        fonts
                            .and_then(|fonts| supplemental_font(fonts, script))
                            .or_else(|| explicit("ea"))
                            .or(theme_font.map(|(_, east_asian)| east_asian))
                    });
                }
            }
            for paragraph in body
                .elements()
                .filter(|p| p.namespace_uri() == Some(A) && p.local() == "p")
            {
                let props =
                    slide_paragraph_properties(paragraph, body.child_ns("lstStyle", A), inherited);
                out.push((paragraph, props, Some(text_style)));
            }
        }
        return;
    }
    let list_style = parent.child_ns("lstStyle", A);
    let inherited = if parent.namespace_uri() == Some(P) && parent.local() == "sp" {
        let ancestors = context
            .theme
            .map_or([None, None], |theme| theme.placeholder_ancestors(parent));
        inherited_list_styles(parent, ancestors, context)
    } else {
        inherited
    };
    for child in parent.elements() {
        if child.namespace_uri() == Some(A) && child.local() == "p" {
            out.push((
                child,
                slide_paragraph_properties(child, list_style, inherited),
                None,
            ));
        }
        collect_slide_paragraphs(child, context, inherited, out, styles, colors);
    }
}

fn visit_slide_paragraphs<'a>(
    element: &'a Element,
    hidden: bool,
    visit: &mut impl FnMut(&'a Element, bool),
) {
    if is_text_paragraph(element) {
        visit(element, hidden);
        return;
    }
    let hidden = hidden || frame_hidden(element) || unprinted_table_node(element);
    for child in element.elements() {
        visit_slide_paragraphs(child, hidden, visit);
    }
}

fn hidden_slide_paragraph_lines(root: &Element) -> Vec<usize> {
    let mut out = Vec::new();
    let mut index = 0;
    visit_slide_paragraphs(root, false, &mut |paragraph, hidden| {
        // Fallback body indices are offset by every line in the slide title.
        let count = paragraph_text(paragraph).split('\n').count();
        if hidden {
            out.extend(index..index + count);
        }
        index += count;
    });
    out
}

#[test]
fn slide_print_keeps_soft_breaks_and_the_following_run_style() {
    use crate::layout::{self, Draw, TextEngine};
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "Title".into();
    slides[0].body = "A".into();
    let mut package = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let text_body = root
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .elements_mut()
        .filter(|shape| shape.local() == "sp")
        .nth(1)
        .unwrap()
        .child_ns_mut("txBody", P)
        .unwrap();
    let body = text_body.child_ns_mut("p", A).unwrap();
    body.push(body.new_child("br"));
    let mut run = body.new_child("r");
    run.push(body.new_child("rPr").with("sz", "1400"));
    run.push(body.value_child("t", "B"));
    body.push(run);
    let mut positioned = package.clone();
    positioned.put(part, &root);
    root.child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .elements_mut()
        .filter(|shape| shape.local() == "sp")
        .nth(1)
        .unwrap()
        .child_ns_mut("txBody", P)
        .unwrap()
        .child_ns_mut("bodyPr", A)
        .unwrap()
        .set("numCol", "2");
    package.put(part, &root);
    let mut hidden_columns = package.clone();
    let tree = root
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap();
    tree.elements_mut()
        .filter(|shape| shape.local() == "sp")
        .nth(1)
        .unwrap()
        .child_ns_mut("nvSpPr", P)
        .unwrap()
        .child_ns_mut("cNvPr", P)
        .unwrap()
        .set("hidden", "1");
    tree.push(shape(100, "Visible", false, doc.slide_size));
    hidden_columns.put(part, &root);
    let tree = root
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap();
    let body = tree
        .elements_mut()
        .filter(|shape| shape.local() == "sp")
        .nth(1)
        .unwrap();
    let mut grouped_shape = body.clone();
    grouped_shape
        .child_ns_mut("nvSpPr", P)
        .unwrap()
        .child_ns_mut("cNvPr", P)
        .unwrap()
        .set("hidden", "0");
    let mut group = Element::new("p:grpSp");
    let mut properties = Element::new("p:nvGrpSpPr");
    properties.push(
        Element::new("p:cNvPr")
            .with("id", "101")
            .with("name", "Hidden group")
            .with("hidden", "1"),
    );
    properties.push(Element::new("p:cNvGrpSpPr"));
    properties.push(Element::new("p:nvPr"));
    group.push(properties);
    group.push(Element::new("p:grpSpPr"));
    group.push(grouped_shape);
    *body = group;
    let mut hidden_group = package.clone();
    hidden_group.put(part, &root);
    for hidden_package in [hidden_columns, hidden_group] {
        let hidden_doc = read(hidden_package).unwrap();
        let Content::Slides(hidden_slides) = &hidden_doc.content else {
            unreachable!()
        };
        let text = slide_text(
            &hidden_doc,
            &hidden_slides[0],
            &mut SlideThemeCache::default(),
        );
        assert_eq!(text.boxes.len(), 2);
        assert_eq!(text.boxes[1].lines, 2..3);
        assert_eq!(text.paragraphs[2], "Visible");
    }
    for (package, fallback) in [(positioned, false), (package, true)] {
        let doc = read(package).unwrap();
        let Content::Slides(slides) = &doc.content else {
            unreachable!()
        };
        let mut themes = SlideThemeCache::default();
        assert_eq!(
            slide_text(&doc, &slides[0], &mut themes).boxes.is_empty(),
            fallback
        );
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph = |letter| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == letter => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let first = glyph("A");
        let second = glyph("B");
        assert!(second.y > first.y + 5., "{} then {}", first.y, second.y);
        assert_eq!((first.size, second.size), (20., 14.));
    }
}

#[test]
fn slide_print_preserves_visible_positions_after_hidden_table_without_geometry() {
    let template = Document::new(Kind::Presentation);
    let mut package = write(&template).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let tree = root
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap();
    let table = super::xml::parse(format!(r#"
        <p:graphicFrame xmlns:p="{P}" xmlns:a="{A}">
          <p:nvGraphicFramePr><p:cNvPr id="42" name="Hidden table" hidden="1"/>
            <p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
          <a:graphic><a:graphicData uri="{A}/table"><a:tbl><a:tblPr/>
            <a:tblGrid><a:gridCol w="1270000"/></a:tblGrid><a:tr h="1270000">
              <a:tc><a:txBody><a:bodyPr/><a:lstStyle/>
                <a:p><a:r><a:t>Hidden cell</a:t></a:r></a:p>
              </a:txBody><a:tcPr/></a:tc>
            </a:tr>
          </a:tbl></a:graphicData></a:graphic>
        </p:graphicFrame>"#).as_bytes()).unwrap();
    tree.push(table);
    tree.push(shape(43, "Visible after table", false, template.slide_size));
    package.put(part, &root);
    let doc = read(package).unwrap();
    let Content::Slides(slides) = &doc.content else {
        unreachable!()
    };
    let text = slide_text(&doc, &slides[0], &mut SlideThemeCache::default());
    assert_eq!(text.boxes.len(), 3);
    assert_eq!(text.boxes[2].lines, 3..4);
    assert_eq!(text.paragraphs[3], "Visible after table");
}

#[test]
fn slide_fallback_counts_embedded_newlines_before_hidden_body_text() {
    use crate::layout::{self, Draw, TextEngine};
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "TITLE FIRST".into();
    slides[0].body = "PRIVATE".into();
    let mut package = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let mut root = package.get(part).unwrap();
    let tree = root
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap();
    let mut shapes = tree.elements_mut().filter(|shape| shape.local() == "sp");
    let title = shapes.next().unwrap();
    title
        .child_ns_mut("nvSpPr", P)
        .unwrap()
        .child_ns_mut("cNvPr", P)
        .unwrap()
        .set("name", "Imported text");
    title
        .child_ns_mut("txBody", P)
        .unwrap()
        .child_ns_mut("p", A)
        .unwrap()
        .child_ns_mut("r", A)
        .unwrap()
        .child_ns_mut("t", A)
        .unwrap()
        .children = vec![Node::Text("TITLE FIRST\nTITLE SECOND".into())];
    shapes
        .next()
        .unwrap()
        .child_ns_mut("nvSpPr", P)
        .unwrap()
        .child_ns_mut("cNvPr", P)
        .unwrap()
        .set("hidden", "1");
    drop(shapes);
    tree.push(shape(100, "VISIBLE", false, doc.slide_size));
    package.put(part, &root);
    let doc = read(package).unwrap();
    let Content::Slides(slides) = &doc.content else {
        unreachable!()
    };
    assert_eq!(slides[0].title, "TITLE FIRST\nTITLE SECOND");
    assert_eq!(slides[0].body, "PRIVATE\nVISIBLE");
    let mut themes = SlideThemeCache::default();
    let text = slide_text(&doc, &slides[0], &mut themes);
    assert!(text.boxes.is_empty());
    assert_eq!(text.hidden_fallback_lines, [2]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("VISIBLE"));
    assert!(!text.contains("PRIVATE"));
}

fn unprinted_table_node(element: &Element) -> bool {
    (slide_table(element).is_some() && frame_hidden(element))
        || (element.namespace_uri() == Some(A)
            && element.local() == "tc"
            && ["hMerge", "vMerge"]
                .iter()
                .any(|name| matches!(element.attr(name), Some("1" | "true"))))
}

fn is_slide_number_field(element: &Element) -> bool {
    element.local() == "fld"
        && element.namespace_uri() == Some(A)
        && element.attr("type") == Some("slidenum")
}

pub(crate) fn presentation_first_slide_number(doc: &Document) -> i32 {
    doc.slide_first_number.unwrap_or_else(|| {
        doc.package
            .as_deref()
            .and_then(|package| package.get(PRESENTATION).ok())
            .map_or(1, |root| first_slide_number(&root))
    })
}

fn first_slide_number(presentation: &Element) -> i32 {
    explicit_first_slide_number(presentation).unwrap_or(1)
}

fn explicit_first_slide_number(presentation: &Element) -> Option<i32> {
    presentation
        .attr("firstSlideNum")
        .and_then(|number| number.parse().ok())
}

fn slide_index(doc: &Document, slide: &Slide) -> Option<usize> {
    let Content::Slides(slides) = &doc.content else {
        return None;
    };
    slides
        .iter()
        .position(|candidate| std::ptr::eq(candidate, slide))
        .or_else(|| {
            let part = slide.source_part.as_deref()?;
            slides
                .iter()
                .position(|candidate| candidate.source_part.as_deref() == Some(part))
        })
}

fn contains_slide_number_field(element: &Element) -> bool {
    is_slide_number_field(element) || element.elements().any(contains_slide_number_field)
}

fn refresh_slide_number_fields(element: &mut Element, number: &str) -> bool {
    if is_slide_number_field(element) {
        if let Some(text) = element.child_ns_mut("t", A) {
            if text.text() == number {
                return false;
            }
            text.children = vec![Node::Text(number.into())];
        } else {
            let mut text = element.new_child("t");
            text.children.push(Node::Text(number.into()));
            element.push(text);
        }
        return true;
    }
    let mut changed = false;
    for child in element.elements_mut() {
        changed |= refresh_slide_number_fields(child, number);
    }
    changed
}

pub(crate) fn slide_text(doc: &Document, slide: &Slide, themes: &mut SlideThemeCache) -> SlideText {
    let Some((package, part)) = doc.package.as_deref().zip(slide.source_part.as_deref()) else {
        if (doc.path.is_none() && slide.legacy_ppt_id.is_none() && slide.source_part.is_none())
            || slide.legacy_text_flow != [0; 2]
            || !slide.legacy_body_line_flows.is_empty()
            || !slide.legacy_text_bounds.is_empty()
            || !slide.legacy_text_rotations.is_empty()
            || !slide.legacy_text_insets.is_empty()
            || !slide.legacy_text_alignment.is_empty()
            || !slide.legacy_text_no_wrap.is_empty()
            || !slide.legacy_text_font_scales.is_empty()
            || slide
                .legacy_text_emphasis
                .iter()
                .any(|style| !style.is_empty())
            || slide
                .legacy_text_underlines
                .iter()
                .any(|ranges| !ranges.is_empty())
        {
            let mut projected = slide.clone();
            projected.legacy_shapes.clear();
            // The legacy renderer has already drawn the background.
            projected.background = None;
            projected.inherited_background = None;
            projected.legacy_gradient = None;
            let part = "ppt/slides/wxele-preview.xml";
            let mut package = Package::default();
            package.put(
                part,
                &blank_slide(&projected, doc.slide_size, doc.legacy_ppt_generated),
            );
            projected.source_part = Some(part.into());
            let mut preview = Document::new(Kind::Presentation);
            preview.slide_size = doc.slide_size;
            preview.package = Some(std::sync::Arc::new(package));
            return slide_text(&preview, &projected, &mut SlideThemeCache::default());
        }
        return SlideText::default();
    };
    let Ok(mut root) = package.get(part) else {
        return SlideText::default();
    };
    let edited = edit_slide_text(&mut root, slide, doc.slide_size, part);
    if edited.is_err() {
        let Ok(original) = package.get(part) else {
            return SlideText::default();
        };
        root = original;
    }
    let number = themes.slide_number(doc, slide);
    let refreshed = number
        .as_deref()
        .is_some_and(|number| edited.is_ok() && refresh_slide_number_fields(&mut root, number));
    let hidden_fallback_lines = hidden_slide_paragraph_lines(&root);
    let shapes = slide_shapes(&root);
    let context = themes.get(package, part);
    let inherited_objects = context.theme.map_or_else(Vec::new, |theme| {
        theme.inherited_objects(package, &root, context, number.as_deref())
    });
    let colors = context.colors(&root);
    let background_fill = slide
        .background
        .is_none()
        .then(|| slide_background_fill(&root, part, package, context, &colors))
        .flatten();
    let objects = slide_objects(package, part, &shapes, &colors);
    let charts = slide_charts(package, part, &shapes, &colors);
    let Ok(mut lines) = edited else {
        return SlideText {
            hidden_fallback_lines,
            objects,
            charts,
            inherited_objects,
            background_fill,
            ..Default::default()
        };
    };
    let mut paragraphs = Vec::new();
    let styles = shapes
        .iter()
        .any(|(shape, _)| slide_table(shape).is_some())
        .then(|| slide_table_styles(package))
        .flatten();
    collect_slide_paragraphs(
        &root,
        context,
        [None, None, None, context.default_text],
        &mut paragraphs,
        styles.as_ref(),
        &colors,
    );
    let paragraph_count = paragraphs.len();
    let title_lines = slide.title.split('\n').count();
    let aligned = paragraph_count == lines.len();
    if refreshed && aligned {
        for (line, (paragraph, _, _)) in lines.iter_mut().zip(&paragraphs) {
            if paragraph.elements().any(is_slide_number_field) {
                *line = paragraph_text(paragraph);
            }
        }
    }
    let boxes = if aligned {
        slide_text_boxes(&shapes, paragraph_count, context, &colors, package, part)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    if aligned {
        for (line, (paragraph, _, _)) in lines.iter_mut().zip(&paragraphs) {
            if paragraph.child_ns("br", A).is_some() {
                *line = paragraph_text_with_breaks(paragraph);
            }
        }
    }
    let mut spans: Vec<_> = paragraphs
        .into_iter()
        .zip(&lines)
        .enumerate()
        .map(|(index, ((paragraph, properties, table_style), line))| {
            let default = Style {
                size: if index < title_lines { 32. } else { 20. },
                bold: index < title_lines,
                ..Default::default()
            };
            slide_run_spans(paragraph, properties, line, default, &colors, table_style, true)
        })
        .collect();
    for text_box in boxes.iter().filter(|text_box| text_box.font_scale != 1.) {
        for span in spans[text_box.lines.clone()].iter_mut().flatten() {
            span.style.size *= text_box.font_scale;
            span.style.drawing_letter_spacing *= text_box.font_scale;
            span.baseline_shift *= text_box.font_scale;
        }
    }
    SlideText {
        paragraphs: if aligned { lines } else { Vec::new() },
        hidden_fallback_lines,
        spans,
        boxes,
        objects,
        charts,
        inherited_objects,
        background_fill,
    }
}

fn slide_run_spans(
    paragraph: &Element,
    properties: SlideParagraphProperties<'_>,
    line: &str,
    mut default: Style,
    colors: &ThemeColors<'_>,
    table_style: Option<TableTextStyle<'_>>,
    infer_generic_language: bool,
) -> Vec<word_runs::Span> {
    let defaults = properties.map(|props| props.and_then(|p| p.child_ns("defRPr", A)));
    let (local_defaults, presentation_defaults) = defaults.split_at(defaults.len() - 2);
    for (index, props) in defaults.into_iter().enumerate().rev() {
        // Table styles override the presentation defaults, then paragraph and
        // run formatting can override the table style.
        if index == local_defaults.len() - 1
            && let Some(style) = table_style
        {
            default.bold = style.bold.unwrap_or(default.bold);
            default.italic = style.italic.unwrap_or(default.italic);
            default.color = style.color.unwrap_or(default.color);
            if let Some(font) = style.latin.and_then(|font| colors.font(font, None)) {
                default.font = font.into();
            }
        }
        if let Some(props) = props {
            apply_run_properties(props, &mut default, colors);
        }
    }
    if line.is_empty() {
        if let Some(props) = paragraph_end_properties(paragraph) {
            apply_run_properties(props, &mut default, colors);
        }
        return vec![word_runs::Span {
            range: 0..0,
            style: default,
            double_strike: false,
            underline_color: None,
            baseline_shift: 0.,
            highlight: None,
            hidden: false,
            ignore_character_grid: false,
            horizontal_in_vertical: None,
            image: None,
            anchor: false,
            ruby: None,
        }];
    }
    let mut offset = 0;
    let mut spans = Vec::new();
    let paragraph_script = infer_east_asian_script(line);
    for run in paragraph
        .elements()
        .filter(|run| run.namespace_uri() == Some(A))
    {
        let text = if run.local() == "br" && line.as_bytes().get(offset) == Some(&b'\n') {
            "\n".to_owned()
        } else if let Some(text) = run.child_ns("t", A) {
            text.text()
        } else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let end = offset + text.len();
        if line.get(offset..end) != Some(text.as_str()) {
            return Vec::new();
        }
        let mut style = default.clone();
        let props = run.child_ns("rPr", A);
        if let Some(props) = props {
            apply_run_properties(props, &mut style, colors);
        }
        let strike = props
            .into_iter()
            .chain(defaults.into_iter().flatten())
            .find_map(|props| props.attr("strike"));
        style.strike = matches!(strike, Some("sngStrike" | "dblStrike"));
        let double_strike = strike == Some("dblStrike");
        let baseline = props
            .into_iter()
            .chain(defaults.into_iter().flatten())
            .find_map(|props| props.attr("baseline"))
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or(0);
        let baseline_shift = style.size * baseline as f32 / 100_000.;
        if baseline != 0 {
            // Approximate the reduced script size used by Office.
            style.size *= 0.58;
        }
        let underline_color = props
            .into_iter()
            .chain(defaults.into_iter().flatten())
            .find(|props| {
                props.child_ns("uFillTx", A).is_some() || props.child_ns("uFill", A).is_some()
            })
            .and_then(|props| {
                let fill = props.child_ns("uFill", A)?.child_ns("solidFill", A)?;
                colors.resolve(fill.elements().next()?, None).map(to_rgb)
            });
        let highlight = props
            .into_iter()
            .chain(defaults.into_iter().flatten())
            .find_map(|props| props.child_ns("highlight", A))
            .and_then(|highlight| colors.resolve_alpha(highlight.elements().next()?, None))
            .map(|(rgb, alpha)| {
                let [r, g, b] = to_rgb(rgb);
                [r, g, b, (alpha * 255.).round() as u8]
            });
        fn east_asian_face(p: &Element) -> Option<&str> {
            p.child_ns("ea", A)?
                .attr("typeface")
                .filter(|name| !name.is_empty())
        }
        let direct_east_asian = props
            .into_iter()
            .chain(local_defaults.iter().copied().flatten())
            .find_map(east_asian_face);
        let presentation_east_asian = presentation_defaults
            .iter()
            .copied()
            .flatten()
            .find_map(east_asian_face);
        let table_east_asian = table_style.map_or([None; 4], |style| style.east_asian);
        let language_script = props
            .into_iter()
            .chain(defaults.into_iter().flatten())
            .flat_map(|p| [p.attr("lang"), p.attr("altLang")])
            .flatten()
            .filter_map(super::docx_theme::language_script)
            .find(|script| EAST_ASIAN_SCRIPTS.contains(script))
            .or_else(|| {
                // Unlabelled generic notes use the same contextual fallback as plain PPT
                // notes. Explicit East Asian faces still need their script resolved.
                (infer_generic_language
                    || direct_east_asian.is_some()
                    || presentation_east_asian.is_some()
                    || table_east_asian.iter().any(Option::is_some))
                    .then(|| infer_east_asian_script(&text).or(paragraph_script))
                    .flatten()
            });
        if direct_east_asian.is_some()
            || presentation_east_asian.is_some()
            || table_east_asian.iter().any(Option::is_some)
            || (style.font == "sans-serif" && language_script.is_some())
        {
            let mut start = 0;
            let mut current: Option<&str> = None;
            for (at, cluster) in text.grapheme_indices(true) {
                let font = east_asian_script(cluster, language_script)
                    .and_then(|script| {
                        let table_font = EAST_ASIAN_SCRIPTS
                            .iter()
                            .position(|name| *name == script)
                            .and_then(|index| table_east_asian[index]);
                        direct_east_asian
                            .or(table_font)
                            .or(presentation_east_asian)
                            .and_then(|name| colors.font(name, Some(script)))
                            .or_else(|| east_asian_default_font(script, &style.font))
                    })
                    .unwrap_or(&style.font);
                if let Some(previous) = current
                    && previous != font
                {
                    let mut piece = style.clone();
                    piece.font = previous.to_string();
                    spans.push(word_runs::Span {
                        range: offset + start..offset + at,
                        style: piece,
                        double_strike,
                        underline_color,
                        baseline_shift,
                        highlight,
                        hidden: false,
                        ignore_character_grid: false,
                        horizontal_in_vertical: None,
                        image: None,
                        anchor: false,
                        ruby: None,
                    });
                    start = at;
                }
                current = Some(font);
            }
            if let Some(font) = current {
                let mut piece = style.clone();
                piece.font = font.to_string();
                spans.push(word_runs::Span {
                    range: offset + start..end,
                    style: piece,
                    double_strike,
                    underline_color,
                    baseline_shift,
                    highlight,
                    hidden: false,
                    ignore_character_grid: false,
                    horizontal_in_vertical: None,
                    image: None,
                    anchor: false,
                    ruby: None,
                });
            }
        } else {
            spans.push(word_runs::Span {
                range: offset..end,
                style,
                double_strike,
                underline_color,
                baseline_shift,
                highlight,
                hidden: false,
                ignore_character_grid: false,
                horizontal_in_vertical: None,
                image: None,
                anchor: false,
                ruby: None,
            });
        }
        offset = end;
    }
    if offset == line.len() {
        spans
    } else {
        Vec::new()
    }
}

pub(crate) fn infer_east_asian_script(text: &str) -> Option<&'static str> {
    text.graphemes(true)
        .filter_map(|cluster| east_asian_script(cluster, None))
        .find(|script| matches!(*script, "Jpan" | "Hang" | "Hant"))
}

pub(crate) fn east_asian_script(
    cluster: &str,
    language: Option<&'static str>,
) -> Option<&'static str> {
    cluster.chars().find_map(|ch| match ch as u32 {
        0x3040..=0x30ff
        | 0x31f0..=0x31ff
        | 0xff66..=0xff9f
        | 0x1aff0..=0x1afff
        | 0x1b000..=0x1b16f => Some("Jpan"),
        0x1100..=0x11ff | 0x3130..=0x318f | 0xa960..=0xa97f | 0xac00..=0xd7ff | 0xffa0..=0xffdc => {
            Some("Hang")
        }
        0x3100..=0x312f | 0x31a0..=0x31bf => Some("Hant"),
        // Spacing tone marks used with Bopomofo follow the Traditional Chinese face.
        0x02c7 | 0x02c9..=0x02cb | 0x02d9 if language == Some("Hant") => Some("Hant"),
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x323af => {
            Some(language.unwrap_or("Hans"))
        }
        // Fullwidth letters, digits and symbols use the East Asian face just like CJK punctuation.
        0x3000..=0x303f
        | 0xfe10..=0xfe19
        | 0xfe30..=0xfe4f
        | 0xfe50..=0xfe6b
        | 0xff01..=0xff65
        | 0xffe0..=0xffe6 => Some(language.unwrap_or("Hans")),
        _ => None,
    })
}

pub(crate) fn east_asian_default_font(script: &str, generic: &str) -> Option<&'static str> {
    if generic != "sans-serif" {
        return None;
    }
    let family = match script {
        "Jpan" => "Noto Sans CJK JP",
        "Hang" => "Noto Sans CJK KR",
        "Hans" => "Noto Sans CJK SC",
        "Hant" => "Noto Sans CJK TC",
        _ => return None,
    };
    crate::font_assets::canonical_family(family)
}

fn apply_run_properties(props: &Element, style: &mut Style, colors: &ThemeColors<'_>) {
    if let Some(size) = props
        .attr("sz")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|s| (100..=400_000).contains(s))
    {
        style.size = size as f32 / 100.;
    }
    if let Some(spacing) = props
        .attr("spc")
        .and_then(|value| value.trim().parse::<i32>().ok())
        .filter(|value| (-400_000..=400_000).contains(value))
    {
        style.drawing_letter_spacing = spacing as f32 / 100.;
    }
    if let Some(bold) = props.attr("b") {
        style.bold = matches!(bold, "1" | "true");
    }
    if let Some(italic) = props.attr("i") {
        style.italic = matches!(italic, "1" | "true");
    }
    if let Some(underline) = props.attr("u") {
        style.underline = match underline {
            "sng" => "single",
            "dbl" => "double",
            "dash" => "dashed",
            "dashHeavy" => "dashedHeavy",
            "dotDashHeavy" => "dashDotHeavy",
            "dotDotDashHeavy" => "dashDotDotHeavy",
            "wavy" => "wave",
            "wavyDbl" => "wavyDouble",
            "words" | "heavy" | "dotted" | "dottedHeavy" | "dashLong" | "dashLongHeavy"
            | "dotDash" | "dotDotDash" | "wavyHeavy" => underline,
            _ => "none",
        }
        .into();
    }
    if let Some(font) = props
        .child_ns("latin", A)
        .and_then(|e| e.attr("typeface"))
        .and_then(|font| colors.font(font, None))
    {
        style.font = font.into();
    }
    if let Some(color) = props
        .child_ns("solidFill", A)
        .and_then(|fill| fill.elements().next())
        .and_then(|color| colors.resolve(color, None))
    {
        style.color = to_rgb(color);
    }
}

#[test]
fn converted_ppt_notes_keep_the_legacy_print_size() {
    for (legacy_id, size) in [(None, 20.), (Some(256), 12.)] {
        let mut doc = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut doc.content else {
            unreachable!()
        };
        slides[0].legacy_ppt_id = legacy_id;
        slides[0].notes = "発表者ノート\nTiếng Việt".into();
        let doc = read(write(&doc).unwrap()).unwrap();
        let Content::Slides(slides) = &doc.content else {
            unreachable!()
        };
        let lines = speaker_note_lines(&doc, &slides[0], &Style::default()).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| !line.spans.is_empty()
            && line.spans.iter().all(|span| span.style.size == size)));
        let first_font = &lines[0].spans[0].style.font;
        if legacy_id.is_some() {
            assert_eq!(first_font, "sans-serif");
        } else {
            assert_eq!(first_font, "Noto Sans CJK JP");
        }
    }
}

#[test]
fn printed_speaker_notes_resolve_number_fields_without_cached_text() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title.clear();
    slides[0].body.clear();
    slides.push(slides[0].clone());
    slides[1].notes = "99".into();
    let mut package = write(&doc).unwrap();
    let mut main = package.get(PRESENTATION).unwrap();
    main.set("firstSlideNum", "9");
    package.put(PRESENTATION, &main);

    let part = notes_part(&package, "ppt/slides/wxele-slide2.xml")
        .unwrap()
        .unwrap();
    let mut notes = package.get(&part).unwrap();
    let paragraph = notes
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .elements_mut()
        .find(|shape| is_notes_body_shape(shape))
        .unwrap()
        .child_ns_mut("txBody", P)
        .unwrap()
        .child_ns_mut("p", A)
        .unwrap();
    let run = paragraph.child_ns_mut("r", A).unwrap();
    *run = run
        .new_child("fld")
        .with("type", "slidenum")
        .with("id", "{19AC5400-753B-4737-ACED-B513C9D161C2}");
    package.put(&part, &notes);

    let mut doc = read(package).unwrap();
    doc.print.slide_handout = crate::slides::Handout::SpeakerNotes;
    doc.slide_first_number = Some(12);
    let pages = crate::layout::print_pages_for(
        &doc,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Workbook,
    )
    .unwrap();
    let text: String = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(pages[1].label, "スライド 13");
    assert_eq!(text, "13");

    let saved = write(&doc).unwrap();
    let mut reopened = read(saved).unwrap();
    let Content::Slides(slides) = &mut reopened.content else {
        unreachable!()
    };
    assert_eq!(slides[1].notes, "13");
    slides.swap(0, 1);
    let saved = write(&reopened).unwrap();
    let mut fields = Vec::new();
    let notes = saved.get(&part).unwrap();
    notes.all("fld", &mut fields);
    let field = fields
        .into_iter()
        .find(|field| is_slide_number_field(field))
        .unwrap();
    assert_eq!(field.child_ns("t", A).unwrap().text(), "12");
}

#[test]
fn printed_speaker_notes_fit_an_oversized_line_on_a_continuation_page() {
    use crate::layout::{Draw, PrintScope, TextEngine, print_pages_for};
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].notes = "I\n次".into();
    let mut package = write(&doc).unwrap();
    let part = notes_part(&package, "ppt/slides/wxele-slide1.xml")
        .unwrap()
        .unwrap();
    let mut notes = package.get(&part).unwrap();
    let run = notes
        .child_ns_mut("cSld", P)
        .unwrap()
        .child_ns_mut("spTree", P)
        .unwrap()
        .elements_mut()
        .find(|shape| is_notes_body_shape(shape))
        .unwrap()
        .child_ns_mut("txBody", P)
        .unwrap()
        .child_ns_mut("p", A)
        .unwrap()
        .child_ns_mut("r", A)
        .unwrap();
    run.remove_ns("rPr", A);
    let properties = run.new_child("rPr").with("sz", "400000");
    run.children.insert(0, Node::Element(properties));
    package.put(&part, &notes);

    let mut doc = read(package).unwrap();
    doc.print.slide_handout = crate::slides::Handout::SpeakerNotes;
    let pages = print_pages_for(&doc, &mut TextEngine::default(), PrintScope::Workbook).unwrap();
    assert_eq!(pages.len(), 3);
    assert!(
        pages
            .iter()
            .all(|page| (page.width, page.height) == doc.print.size())
    );
    let page = &pages[1];
    let (top, height) = page
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Clip { y, h, .. } => Some((*y, *h)),
            _ => None,
        })
        .unwrap();
    assert!(page.draws.iter().any(|draw| matches!(draw, Draw::Glyph(glyph)
        if glyph.unicode == "I" && glyph.y > top && glyph.y < top + height && glyph.size < height)));
    assert!(pages[2].draws.iter().any(|draw| matches!(draw, Draw::Glyph(glyph)
        if glyph.unicode == "次")));
}

#[test]
fn printed_speaker_notes_keep_the_saved_tab_stop_after_reopening() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].notes = "A\tB".into();
    let package = write(&doc).unwrap();
    let part = notes_part(&package, "ppt/slides/wxele-slide1.xml")
        .unwrap()
        .unwrap();
    let gap = |doc: &mut Document| {
        doc.print.slide_handout = crate::slides::Handout::SpeakerNotes;
        let pages = crate::layout::print_pages_for(
            doc,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Workbook,
        )
        .unwrap();
        let glyph_x = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        glyph_x("B") - glyph_x("A")
    };
    let measure = |position| {
        let mut package = package.clone();
        let mut notes = package.get(&part).unwrap();
        let paragraph = notes
            .child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .elements_mut()
            .find(|shape| is_notes_body_shape(shape))
            .unwrap()
            .child_ns_mut("txBody", P)
            .unwrap()
            .child_ns_mut("p", A)
            .unwrap();
        paragraph.remove_ns("pPr", A);
        let mut properties = paragraph.new_child("pPr");
        let mut tabs = properties.new_child("tabLst");
        tabs.push(tabs.new_child("tab").with("pos", position));
        properties.push(tabs);
        paragraph.children.insert(0, Node::Element(properties));
        package.put(&part, &notes);
        let mut doc = read(package).unwrap();
        let before = gap(&mut doc);
        let mut reopened = read(write(&doc).unwrap()).unwrap();
        assert_eq!(gap(&mut reopened), before);
        before
    };
    let first_step = measure("144pt") - measure("72pt");
    let second_step = measure("216pt") - measure("144pt");
    assert!(first_step > 40.);
    assert!((first_step - second_step).abs() < 0.1);
}

#[test]
fn slide_print_positions_text_at_the_saved_tab_stop() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "A\tB".into();
    let package = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let root = package.get(part).unwrap();
    let measure_gap = |tab_position: &str, vertical: bool| {
        let mut root = root.clone();
        let shape = root
            .child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .child_ns_mut("sp", P)
            .unwrap();
        if vertical {
            shape
                .child_ns_mut("spPr", P)
                .unwrap()
                .child_ns_mut("xfrm", A)
                .unwrap()
                .child_ns_mut("ext", A)
                .unwrap()
                .set("cy", "3600000");
        }
        let body = shape.child_ns_mut("txBody", P).unwrap();
        if vertical {
            body.child_ns_mut("bodyPr", A).unwrap().set("vert", "eaVert");
        }
        let paragraph = body.child_ns_mut("p", A).unwrap();
        paragraph.remove_ns("pPr", A);
        let mut properties = paragraph.new_child("pPr");
        let mut tabs = properties.new_child("tabLst");
        tabs.push(tabs.new_child("tab").with("pos", tab_position));
        properties.push(tabs);
        paragraph.children.insert(0, Node::Element(properties));
        let mut package = package.clone();
        package.put(part, &root);
        let doc = read(package).unwrap();
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let position = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == text => {
                        Some(if vertical { glyph.y } else { glyph.x })
                    }
                    _ => None,
                })
                .unwrap()
        };
        position("B") - position("A")
    };
    for vertical in [false, true] {
        let delta = measure_gap("144pt", vertical) - measure_gap("72pt", vertical);
        assert!((delta - 72.).abs() < 0.1, "{delta}");
    }
}

#[test]
fn slide_print_honors_inherited_and_explicit_character_spacing() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "日本日".into();
    let package = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let glyph_distance = |vertical: bool, direct: Option<&str>, scale: Option<&str>| {
        let mut package = package.clone();
        let mut root = package.get(part).unwrap();
        let shape = root
            .child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .child_ns_mut("sp", P)
            .unwrap();
        if vertical {
            shape
                .child_ns_mut("spPr", P)
                .unwrap()
                .child_ns_mut("xfrm", A)
                .unwrap()
                .child_ns_mut("ext", A)
                .unwrap()
                .set("cy", "3600000");
        }
        let body = shape.child_ns_mut("txBody", P).unwrap();
        let properties = body.child_ns_mut("bodyPr", A).unwrap();
        if vertical {
            properties.set("vert", "eaVert");
        }
        if let Some(scale) = scale {
            properties.push(properties.new_child("normAutofit").with("fontScale", scale));
        }
        let title = body.child_ns_mut("p", A).unwrap();
        let mut defaults = title.new_child("pPr");
        defaults.push(defaults.new_child("defRPr").with("spc", "250"));
        title.remove_ns("pPr", A);
        title.children.insert(0, Node::Element(defaults));
        if let Some(value) = direct {
            title
                .child_ns_mut("r", A)
                .unwrap()
                .child_ns_mut("rPr", A)
                .unwrap()
                .set("spc", value);
        }
        package.put(part, &root);
        let mut doc = read(package).unwrap();
        let measure = |doc: &Document| {
            let pages = crate::layout::pages(doc, &mut crate::layout::TextEngine::default()).unwrap();
            let positions: Vec<_> = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == "日" => {
                        Some(if vertical { glyph.y } else { glyph.x })
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(positions.len(), 2);
            positions[1] - positions[0]
        };
        let before = measure(&doc);
        let Content::Slides(slides) = &mut doc.content else {
            unreachable!()
        };
        slides[0].set_body("変更した本文".into());
        let reopened = read(write(&doc).unwrap()).unwrap();
        assert_eq!(measure(&reopened), before);
        before
    };
    for vertical in [false, true] {
        let normal = glyph_distance(vertical, Some("0"), None);
        assert!(glyph_distance(vertical, None, None) > normal + 2.);
        assert!(glyph_distance(vertical, Some("-200"), None) < normal - 2.);
        assert!(glyph_distance(vertical, None, Some("50%")) < normal * 0.75);
    }
}

#[test]
fn slide_autofit_reduces_percentage_line_spacing_and_respects_an_explicit_opt_out() {
    use crate::model::ParagraphLineSpacing::{Exact, Multiple};
    let inherited = super::xml::parse(
        format!(r#"<a:bodyPr xmlns:a="{A}"><a:normAutofit fontScale="50000" lnSpcReduction="20%"/></a:bodyPr>"#)
            .as_bytes(),
    )
    .unwrap();
    let mut direct = inherited.new_child("bodyPr");
    direct.push(direct.new_child("noAutofit"));
    let mut paragraphs = [SlideParagraphLayout::default(), SlideParagraphLayout::default()];
    paragraphs[0].format.line = Some(Multiple(1.2));
    paragraphs[1].format.line = Some(Exact(20.));
    assert_eq!(slide_autofit([&direct, &inherited], &mut paragraphs), 1.);
    assert_eq!(paragraphs[0].format.line, Some(Multiple(1.2)));
    assert_eq!(slide_autofit([&inherited], &mut paragraphs), 0.5);
    assert_eq!(paragraphs[0].format.line, Some(Multiple(1.)));
    assert_eq!(paragraphs[1].format.line, Some(Exact(20.)));
}

#[test]
fn slide_print_applies_autofit_to_both_percentage_line_spacing_encodings() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].title = "日\n日".into();
    let original = write(&doc).unwrap();
    let part = "ppt/slides/wxele-slide1.xml";
    let distance = |unit: &str, value: &str, reduction: &str| {
        let mut package = original.clone();
        let mut root = package.get(part).unwrap();
        let title = root
            .child_ns_mut("cSld", P)
            .unwrap()
            .child_ns_mut("spTree", P)
            .unwrap()
            .child_ns_mut("sp", P)
            .unwrap()
            .child_ns_mut("txBody", P)
            .unwrap();
        let body = title.child_ns_mut("bodyPr", A).unwrap();
        body.push(body.new_child("normAutofit").with("lnSpcReduction", reduction));
        for paragraph in title.elements_mut().filter(|child| child.local() == "p") {
            let mut properties = paragraph.new_child("pPr");
            let mut spacing = properties.new_child("lnSpc");
            spacing.push(spacing.new_child(unit).with("val", value));
            properties.push(spacing);
            paragraph.children.insert(0, Node::Element(properties));
        }
        package.put(part, &root);
        let doc = read(package).unwrap();
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let positions: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) if glyph.unicode == "日" => Some(glyph.y),
                _ => None,
            })
            .collect();
        assert_eq!(positions.len(), 2);
        positions[1] - positions[0]
    };
    let reduced = distance("spcPct", "120000", "20%");
    assert_eq!(distance("spcPct", "120%", "20%"), reduced);
    assert!(distance("spcPct", "120%", "0%") > reduced + 2.);
    assert_eq!(distance("spcPts", "4400", "20%"), distance("spcPts", "4400", "0%"));
}

fn plain_run(line: &str) -> Element {
    let mut run = Element::new("a:r").with("xmlns:a", A);
    run.push(Element::value("a:t", line));
    run.resolve_created_namespaces();
    run
}

fn rename_text_properties(properties: &mut Element, local: &str) {
    properties.name = properties.name.rsplit_once(':').map_or_else(
        || local.to_owned(),
        |(prefix, _)| format!("{prefix}:{local}"),
    );
}

#[test]
fn appended_paragraph_preserves_source_namespace_bindings() {
    let source = format!(
        r#"<p:txBody xmlns:p="{P}" xmlns:d="{A}" xmlns:a="urn:extension">
        <d:p><d:pPr><d:lnSpc><d:spcPts val="2400"/></d:lnSpc></d:pPr>
        <d:r><d:rPr sz="2400"/><d:t>元</d:t></d:r>
        <d:endParaRPr sz="4800"><d:latin typeface="Example"/><a:extension/></d:endParaRPr></d:p>
        </p:txBody>"#
    );
    let mut body = super::xml::parse(source.as_bytes()).unwrap();
    assert_eq!(
        append_to_last_text_body(&mut body, &[String::new()]),
        Some(true)
    );
    let mut package = Package::default();
    package.put("body.xml", &body);
    let mut body = package.get("body.xml").unwrap();
    let blank = body.elements_mut().nth(1).unwrap();
    let end = blank.child_ns("endParaRPr", A).unwrap();
    assert_eq!(end.attr("sz"), Some("4800"));
    assert_eq!(
        end.child_ns("latin", A).unwrap().attr("typeface"),
        Some("Example")
    );
    assert!(end.child_ns("extension", "urn:extension").is_some());
    assert!(
        blank
            .child_ns("pPr", A)
            .unwrap()
            .child_ns("lnSpc", A)
            .is_some()
    );
    let mut empty_runs = super::xml::parse(
        format!(
            r#"<d:p xmlns:d="{A}">
        <d:r><d:rPr sz="2400"/><d:t/></d:r>
        <d:r><d:rPr sz="3600"/><d:t/></d:r></d:p>"#
        )
        .as_bytes(),
    )
    .unwrap();
    blank
        .children
        .splice(0..0, std::mem::take(&mut empty_runs.children));
    patch_paragraph(blank, "", "追記").unwrap();
    package.put("body.xml", &body);
    let body = package.get("body.xml").unwrap();
    let added = body.elements().nth(1).unwrap();
    assert_eq!(paragraph_text(added), "追記");
    assert!(
        added
            .elements()
            .filter_map(|run| run.child_ns("rPr", A))
            .any(|props| {
                props.child_ns("latin", A).is_some()
                    && props.child_ns("extension", "urn:extension").is_some()
            })
    );
}

#[test]
fn typing_in_blank_paragraph_uses_the_last_formatted_run() {
    let source = format!(
        r#"<a:p xmlns:a="{A}">
        <a:r><a:rPr sz="2400"/><a:t/></a:r>
        <a:r><a:rPr sz="3600"><a:hlinkClick/></a:rPr><a:t/></a:r>
    </a:p>"#
    );
    let mut paragraph = super::xml::parse(source.as_bytes()).unwrap();
    assert_eq!(
        paragraph_end_properties(&paragraph).unwrap().attr("sz"),
        Some("3600")
    );
    patch_paragraph(&mut paragraph, "", "追記").unwrap();
    let run = paragraph
        .elements()
        .find(|run| paragraph_text(run) == "追記")
        .unwrap();
    let properties = run.child_ns("rPr", A).unwrap();
    assert_eq!(properties.attr("sz"), Some("3600"));
    assert!(properties.child_ns("hlinkClick", A).is_none());
}

fn editable_slide_text_body(element: &Element) -> bool {
    element.local() == "txBody" && matches!(element.namespace_uri(), Some(P | A))
}

fn append_to_last_text_body(root: &mut Element, lines: &[String]) -> Option<bool> {
    if unprinted_table_node(root) {
        let mut paragraphs = Vec::new();
        root.all("p", &mut paragraphs);
        return paragraphs
            .into_iter()
            .any(is_text_paragraph)
            .then_some(false);
    }
    for index in (0..root.children.len()).rev() {
        let Node::Element(child) = &mut root.children[index] else {
            continue;
        };
        if child.local() == "p" && child.namespace_uri() == Some(A) {
            if !editable_slide_text_body(root) {
                return Some(false);
            }
            let Node::Element(previous) = &root.children[index] else {
                unreachable!()
            };
            let properties = previous.child_ns("pPr", A).cloned();
            let mut run_properties = paragraph_end_properties(previous).cloned();
            if let Some(properties) = &mut run_properties {
                rename_text_properties(properties, "rPr");
                properties.children.retain(|node| {
                    !matches!(node, Node::Element(e)
                    if e.namespace_uri() == Some(A)
                        && matches!(e.local(), "hlinkClick" | "hlinkMouseOver"))
                });
            }
            let paragraphs = lines.iter().map(|line| {
                let mut paragraph = Element::new("a:p").with("xmlns:a", A);
                paragraph.resolve_created_namespaces();
                if let Some(properties) = &properties {
                    paragraph.push(properties.clone());
                }
                let mut run = plain_run(line);
                if let Some(properties) = &run_properties {
                    run.children.insert(0, Node::Element(properties.clone()));
                }
                paragraph.push(run);
                if let Some(mut end) = run_properties.clone() {
                    rename_text_properties(&mut end, "endParaRPr");
                    paragraph.push(end);
                }
                Node::Element(paragraph)
            });
            root.children.splice(index + 1..index + 1, paragraphs);
            return Some(true);
        }
        if let Some(appended) = append_to_last_text_body(child, lines) {
            return Some(appended);
        }
    }
    None
}

fn patch_paragraph(paragraph: &mut Element, old: &str, line: &str) -> Result<()> {
    let prefix: usize = old
        .graphemes(true)
        .zip(line.graphemes(true))
        .take_while(|(old, new)| old == new)
        .map(|(text, _)| text.len())
        .sum();
    let suffix: usize = old[prefix..]
        .graphemes(true)
        .rev()
        .zip(line[prefix..].graphemes(true).rev())
        .take_while(|(old, new)| old == new)
        .map(|(text, _)| text.len())
        .sum();
    let end = old.len() - suffix;
    let mut replacement = Some(&line[prefix..line.len() - suffix]);
    let mut offset = 0;
    fn walk(
        e: &mut Element,
        offset: &mut usize,
        range: &std::ops::Range<usize>,
        replacement: &mut Option<&str>,
        protected: bool,
        total: usize,
    ) -> Result<()> {
        let drawing = e.namespace_uri() == Some(A);
        let protected = protected || (drawing && e.local() == "fld");
        if drawing && e.local() == "t" {
            let text = e.text();
            let from = *offset;
            let to = from + text.len();
            *offset = to;
            let begins_here =
                from <= range.start && (range.start < to || (to == total && range.start == to));
            let insert = if begins_here {
                replacement.take()
            } else {
                None
            };
            let start = range.start.saturating_sub(from).min(text.len());
            let end = range.end.saturating_sub(from).min(text.len());
            if start != end || insert.is_some_and(|s| !s.is_empty()) {
                if protected {
                    return Err("スライドのフィールド内の文字は編集できません".into());
                }
                let value = [&text[..start], insert.unwrap_or(""), &text[end..]].concat();
                e.children = vec![Node::Text(value)];
            }
            return Ok(());
        }
        for child in e.elements_mut() {
            walk(child, offset, range, replacement, protected, total)?;
        }
        Ok(())
    }
    if !old.is_empty() || paragraph_end_properties(paragraph).is_none() {
        walk(
            paragraph,
            &mut offset,
            &(prefix..end),
            &mut replacement,
            false,
            old.len(),
        )?;
    }
    if let Some(text) = replacement.filter(|s| !s.is_empty()) {
        let end = paragraph.children.iter().position(|node| {
            matches!(node, Node::Element(e) if e.local() == "endParaRPr" && e.namespace_uri() == Some(A))
        });
        let mut run = plain_run(text);
        let properties = if old.is_empty() {
            paragraph_end_properties(paragraph)
        } else {
            paragraph.child_ns("endParaRPr", A)
        };
        if let Some(mut properties) = properties.cloned() {
            rename_text_properties(&mut properties, "rPr");
            properties.remove_ns("hlinkClick", A);
            properties.remove_ns("hlinkMouseOver", A);
            run.children.insert(0, Node::Element(properties));
        }
        paragraph
            .children
            .insert(end.unwrap_or(paragraph.children.len()), Node::Element(run));
    }
    Ok(())
}

fn patch_slide(e: &mut Element, lines: &[String], index: &mut usize) -> Result<()> {
    if e.local() == "p" && e.namespace_uri() == Some(A) {
        let line = lines.get(*index).map(String::as_str).unwrap_or("");
        let old = paragraph_text(e);
        if old != line {
            patch_paragraph(e, &old, line)?;
        }
        *index += 1;
        return Ok(());
    }
    for c in e.elements_mut() {
        patch_slide(c, lines, index)?;
    }
    Ok(())
}

fn remove_trailing_paragraphs(e: &mut Element, keep: usize, index: &mut usize) -> Result<()> {
    let text_body = editable_slide_text_body(e);
    let shape = e.local() == "sp" && e.namespace_uri() == Some(P);
    let mut kept_in_body = false;
    for node in std::mem::take(&mut e.children) {
        let Node::Element(mut child) = node else {
            e.children.push(node);
            continue;
        };
        if child.local() == "p" && child.namespace_uri() == Some(A) {
            let remove = *index >= keep;
            *index += 1;
            if remove {
                if !text_body || !kept_in_body {
                    return Err(
                        "別の図形や表にまたがるスライド段落の削除には対応していません".into(),
                    );
                }
                let mut fields = Vec::new();
                child.all("fld", &mut fields);
                if fields.iter().any(|field| field.namespace_uri() == Some(A)) {
                    return Err("スライドのフィールドを含む段落は削除できません".into());
                }
                continue;
            }
            kept_in_body = true;
        } else {
            if shape
                && *index >= keep
                && child.local() == "txBody"
                && child.namespace_uri() == Some(P)
            {
                let mut paragraphs = Vec::new();
                child.all("p", &mut paragraphs);
                if paragraphs.iter().any(|p| is_text_paragraph(p)) {
                    let mut fields = Vec::new();
                    child.all("fld", &mut fields);
                    if fields.iter().any(|field| field.namespace_uri() == Some(A)) {
                        return Err("スライドのフィールドを含む段落は削除できません".into());
                    }
                    *index += paragraphs.iter().filter(|p| is_text_paragraph(p)).count();
                    continue;
                }
            }
            remove_trailing_paragraphs(&mut child, keep, index)?;
        }
        e.children.push(Node::Element(child));
    }
    Ok(())
}
pub(crate) fn validate_slide_text_update(doc: &Document, slide: &Slide) -> Result<()> {
    if let Some((package, part)) = doc.package.as_deref().zip(slide.source_part.as_deref()) {
        let mut root = package.get(part)?;
        edit_slide_text(&mut root, slide, doc.slide_size, part)?;
    }
    Ok(())
}

fn edit_slide_text(
    old: &mut Element,
    s: &Slide,
    size: crate::slides::SlideSize,
    part: &str,
) -> Result<Vec<String>> {
    fn push_shape(
        tree: &mut Element,
        id: u32,
        text: &str,
        title: bool,
        size: crate::slides::SlideSize,
    ) {
        let mut new_shape = shape(id, text, title, size);
        new_shape.resolve_created_namespaces();
        tree.push(new_shape);
    }

    resize_title_body(old, &s.title, part)?;
    let title_count = s.title.split('\n').count();
    let mut ps = vec![];
    old.all("p", &mut ps);
    let count = ps.iter().filter(|e| e.namespace_uri() == Some(A)).count();
    let mut lines = Vec::new();
    if count > 0 || !s.title.is_empty() || !s.body.is_empty() {
        lines.extend(s.title.split('\n').map(String::from));
    }
    if count > title_count || !s.body.is_empty() {
        lines.extend(s.body.split('\n').map(String::from));
    }
    if lines.len() < count {
        remove_trailing_paragraphs(old, lines.len(), &mut 0)?;
    }
    patch_slide(old, &lines, &mut 0)?;
    if lines.len() > count
        && (count <= title_count || append_to_last_text_body(old, &lines[count..]) != Some(true))
    {
        let table_safe_bounds = (count > 0)
            .then(|| appended_body_bounds(old, size, &lines[count..]))
            .flatten();
        let mut properties = Vec::new();
        old.all("cNvPr", &mut properties);
        let id = properties
            .iter()
            .filter(|e| e.namespace_uri() == Some(P))
            .filter_map(|e| e.attr("id")?.parse::<u32>().ok())
            .max()
            .unwrap_or(1)
            .checked_add(1)
            .ok_or("スライドに図形 ID を追加できません")?;
        let tree = old
            .child_ns_mut("cSld", P)
            .and_then(|e| e.child_ns_mut("spTree", P))
            .ok_or("スライドのテキスト追加先がありません")?;
        if count == 0 {
            push_shape(tree, id, &s.title, true, size);
            if !s.body.is_empty() {
                let id = id
                    .checked_add(1)
                    .ok_or("スライドに図形 ID を追加できません")?;
                push_shape(tree, id, &s.body, false, size);
            }
        } else {
            let mut added = shape(id, &lines[count..].join("\n"), false, size);
            added.resolve_created_namespaces();
            if let Some([top, height]) = table_safe_bounds
                && let Some(transform) = added
                    .child_ns_mut("spPr", P)
                    .and_then(|properties| properties.child_ns_mut("xfrm", A))
            {
                transform
                    .child_ns_mut("off", A)
                    .unwrap()
                    .set("y", &top.to_string());
                transform
                    .child_ns_mut("ext", A)
                    .unwrap()
                    .set("cy", &height.to_string());
            }
            tree.push(added);
        }
    }
    Ok(lines)
}

fn appended_body_bounds(
    root: &Element,
    size: crate::slides::SlideSize,
    paragraphs: &[String],
) -> Option<[u32; 2]> {
    let [x, y, width, height] =
        crate::slides::default_text_bounds(f64::from(size.width), f64::from(size.height), false)
            .map(|value| (value / 12_700.) as f32);
    let slide_bottom = size.height as f32 / 12_700.;
    let mut occupied: Vec<_> = slide_shapes(root)
        .into_iter()
        .filter(|(_, group)| !group.hidden)
        .filter_map(|(frame, group)| {
            let (cells, _) = slide_table_cells(frame)?;
            let group = group.graphic_frame(frame)?;
            let transform = group.group_affine.unwrap_or_else(|| group.affine());
            let mut bounds = [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ];
            for cell in cells {
                let [x, y, width, height] = cell.slot;
                for point in [
                    [x, y],
                    [x + width, y],
                    [x, y + height],
                    [x + width, y + height],
                ] {
                    let [x, y] = transform.map(point);
                    bounds[0] = bounds[0].min(x);
                    bounds[1] = bounds[1].min(y);
                    bounds[2] = bounds[2].max(x);
                    bounds[3] = bounds[3].max(y);
                }
            }
            let [left, top, right, bottom] = bounds;
            (right > x && left < x + width && bottom > 0. && top < slide_bottom)
                .then_some((top, bottom))
        })
        .collect();
    if !occupied
        .iter()
        .any(|&(top, bottom)| bottom > y && top < y + height)
    {
        return None;
    }
    occupied.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut engine = crate::layout::TextEngine::default();
    let style = Style {
        size: 20.,
        wrap: true,
        text_language: Some("ja-JP".into()),
        ..Style::default()
    };
    // The generated text box uses the default DrawingML insets.
    let line_width = (width - 14.4).max(1.);
    let minimum_height = 7.2
        + paragraphs
            .iter()
            .map(|paragraph| {
                engine
                    .shape(paragraph, &style, 0., 0., line_width, f32::MAX)
                    .1
                    .max(style.size * 1.45)
            })
            .sum::<f32>();
    let locate = |mut top: f32| {
        for &(blocked_top, blocked_bottom) in &occupied {
            let bottom = blocked_top - 8.;
            if bottom - top >= minimum_height {
                return Some((top, bottom));
            }
            top = top.max(blocked_bottom + 8.);
        }
        (slide_bottom - top >= minimum_height).then_some((top, slide_bottom))
    };
    let (top, bottom) = locate(y).or_else(|| locate(8.))?;
    let top = (top * 12_700.).ceil() as u32;
    let bottom = (bottom * 12_700.).floor() as u32;
    Some([top, bottom - top])
}

fn remove_deleted_slides_from_shows(
    root: &mut Element,
    ids: &Element,
) -> std::collections::HashSet<String> {
    let slide_rids = |list: &Element| {
        list.elements()
            .filter(|entry| entry.namespace_uri() == Some(P) && entry.local() == "sldId")
            .filter_map(|entry| entry.attr("r:id").map(str::to_owned))
            .collect::<std::collections::HashSet<_>>()
    };
    let mut removed = std::collections::HashSet::new();
    let Some(old) = root.child_ns("sldIdLst", P) else {
        return removed;
    };
    let old = slide_rids(old);
    let new = slide_rids(ids);
    let deleted: std::collections::HashSet<_> = old.difference(&new).map(String::as_str).collect();
    if deleted.is_empty() {
        return removed;
    }
    let Some(shows) = root.child_ns_mut("custShowLst", P) else {
        return removed;
    };
    shows.children.retain_mut(|node| {
        let Node::Element(show) = node else { return true };
        if show.namespace_uri() != Some(P) || show.local() != "custShow" {
            return true;
        }
        let Some(slides) = show.child_ns_mut("sldLst", P) else { return true };
        let before = slides.children.len();
        slides.children.retain(|node| {
            !matches!(node, Node::Element(slide) if slide.namespace_uri() == Some(P)
                && slide.local() == "sld" && slide.attr("r:id").is_some_and(|id| deleted.contains(id)))
        });
        if slides.children.len() == before || slides.child_ns("sld", P).is_some() {
            return true;
        }
        if let Some(id) = show.attr("id") {
            removed.insert(id.into());
        }
        false
    });
    if shows.children.is_empty() {
        root.remove_ns("custShowLst", P);
    }
    removed
}

fn insert_custom_show_list(root: &mut Element, shows: Element) {
    let index = root.children.iter().position(|node| {
        matches!(node, Node::Element(element) if element.namespace_uri() == Some(P) &&
            matches!(element.local(), "photoAlbum" | "custDataLst" | "kinsoku" | "defaultTextStyle" | "modifyVerifier" | "extLst"))
    }).unwrap_or(root.children.len());
    root.children.insert(index, Node::Element(shows));
}

fn remap_slide_show_range(package: &mut Package, root: &mut Element, ids: &Element) -> Result<()> {
    let Some(path) = related_part(package, PRESENTATION, "presProps") else {
        return Ok(());
    };
    let Ok(mut properties) = package.get(&path) else {
        return Ok(());
    };
    let Some(show) = properties.child_ns_mut("showPr", P) else {
        return Ok(());
    };
    let Some(range_index) = show.children.iter().position(|node| {
        matches!(node, Node::Element(element) if element.namespace_uri() == Some(P) && element.local() == "sldRg")
    }) else { return Ok(()); };
    let Node::Element(range) = &show.children[range_index] else {
        unreachable!()
    };
    let Some((first, last)) = range
        .attr("st")
        .and_then(|v| v.parse::<usize>().ok())
        .zip(range.attr("end").and_then(|v| v.parse::<usize>().ok()))
        .filter(|&(first, last)| first != 0 && first <= last)
    else {
        return Ok(());
    };
    let slide_ids = |list: &Element| {
        list.elements()
            .filter(|entry| entry.namespace_uri() == Some(P) && entry.local() == "sldId")
            .map(|entry| entry.attr("r:id").unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    let Some(previous) = root.child_ns("sldIdLst", P).map(slide_ids) else {
        return Ok(());
    };
    let current = slide_ids(ids);
    if previous == current || last > previous.len() {
        return Ok(());
    }
    let previous_indices: BTreeMap<_, _> = previous
        .iter()
        .enumerate()
        .map(|(index, rid)| (rid.as_str(), index))
        .collect();
    let retained: Vec<_> = current
        .iter()
        .enumerate()
        .filter_map(|(index, rid)| previous_indices.get(rid.as_str()).map(|&old| (index, old)))
        .collect();
    let mut selected: Vec<_> = retained
        .iter()
        .filter_map(|&(index, old)| (first - 1..last).contains(&old).then_some(index))
        .collect();
    if selected.is_empty() {
        selected.push(
            retained
                .iter()
                .min_by_key(|&&(_, old)| (old < last, old.abs_diff(last)))
                .map_or(0, |&(index, _)| index),
        );
    }
    let start = selected[0];
    let end = selected[selected.len() - 1];
    if end - start + 1 == selected.len() {
        let mut range = range.clone();
        range.set("st", &(start + 1).to_string());
        range.set("end", &(end + 1).to_string());
        show.children[range_index] = Node::Element(range);
    } else {
        let mut shows = root
            .child_ns("custShowLst", P)
            .cloned()
            .unwrap_or_else(|| root.new_child("custShowLst"));
        let existing: Vec<_> = shows
            .elements()
            .filter(|element| element.namespace_uri() == Some(P) && element.local() == "custShow")
            .collect();
        let name = (1..)
            .map(|index| format!("Wxele range {index}"))
            .find(|name| {
                !existing.iter().any(|show| {
                    show.attr("name")
                        .is_some_and(|old| old.eq_ignore_ascii_case(name))
                })
            })
            .unwrap();
        let id = (0..)
            .map(|index| index.to_string())
            .find(|id| !existing.iter().any(|show| show.attr("id") == Some(id)))
            .unwrap();
        let mut definition = shows
            .new_child("custShow")
            .with("name", &name)
            .with("id", &id);
        let mut list = definition.new_child("sldLst");
        for index in selected {
            list.push(list.new_child("sld").with("r:id", &current[index]));
        }
        definition.push(list);
        shows.push(definition);
        root.remove_ns("custShowLst", P);
        insert_custom_show_list(root, shows);
        show.children[range_index] = Node::Element(show.new_child("custShow").with("id", &id));
    }
    package.put(&path, &properties);
    Ok(())
}

fn import_legacy_shows(
    root: &mut Element,
    ids: &Element,
    slides: &[Slide],
    settings: &crate::slides::LegacyPptShows,
) -> Option<Element> {
    use crate::slides::LegacyPptShowSelection as Selection;
    let ids_by_slide: BTreeMap<_, _> = slides
        .iter()
        .zip(ids.elements())
        .filter_map(|(slide, entry)| Some((slide.legacy_ppt_id?, entry.attr("r:id")?)))
        .collect();
    let mut shows = root.new_child("custShowLst");
    let mut selection = None;
    let mut append_show = |name: &str, ids: &[u32]| {
        let mut list = Element::new("p:sldLst");
        for rid in ids.iter().filter_map(|id| ids_by_slide.get(id)) {
            list.push(Element::new("p:sld").with("r:id", rid));
        }
        list.elements().next()?;
        let id = shows.children.len().to_string();
        let mut show = shows
            .new_child("custShow")
            .with("name", name)
            .with("id", &id);
        show.push(list);
        shows.push(show);
        Some(Element::new("p:custShow").with("id", &id))
    };
    for (name, ids) in &settings.named {
        let show = append_show(name, ids);
        if matches!(&settings.selection, Some(Selection::Named(active)) if active.to_lowercase() == name.to_lowercase())
        {
            selection = show;
        }
    }
    if let Some(Selection::Range(range)) = &settings.selection {
        let indices: Vec<_> = slides
            .iter()
            .enumerate()
            .filter(|(_, slide)| slide.legacy_ppt_id.is_some_and(|id| range.contains(&id)))
            .map(|(index, _)| index)
            .collect();
        if let (Some(&first), Some(&last)) = (indices.first(), indices.last()) {
            selection = if last - first + 1 == indices.len() {
                Some(
                    Element::new("p:sldRg")
                        .with("st", &(first + 1).to_string())
                        .with("end", &(last + 1).to_string()),
                )
            } else {
                let name = (1..)
                    .map(|index| format!("Wxele range {index}"))
                    .find(|name| {
                        !settings
                            .named
                            .iter()
                            .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
                    })
                    .unwrap();
                let slides: Vec<_> = indices
                    .iter()
                    .filter_map(|&index| slides[index].legacy_ppt_id)
                    .collect();
                append_show(&name, &slides)
            };
        }
    }
    if !shows.children.is_empty() {
        insert_custom_show_list(root, shows);
    }
    selection.map(|selection| {
        let mut show = Element::new("p:showPr");
        show.push(selection);
        show
    })
}

pub fn write(d: &Document) -> Result<Package> {
    let Content::Slides(slides) = &d.content else {
        return Err("プレゼンテーションではありません".into());
    };
    if slides.is_empty() {
        return Err("スライドが必要です".into());
    }
    d.slide_size.validate()?;
    let mut p = d.package.as_deref().cloned().unwrap_or_else(|| {
        base_package(
            "ppt/presentation.xml",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
        )
    });
    let mut root = p.get("ppt/presentation.xml").unwrap_or_else(|_| {
        Element::new("p:presentation")
            .with("xmlns:p", P)
            .with("xmlns:a", A)
            .with("xmlns:r", R)
    });
    let mut rels = p
        .get("ppt/_rels/presentation.xml.rels")
        .unwrap_or_else(|_| {
            Element::new("Relationships").with(
                "xmlns",
                "http://schemas.openxmlformats.org/package/2006/relationships",
            )
        });
    root.ensure_namespace("p", P);
    root.ensure_namespace("a", A);
    root.ensure_namespace("r", R);
    rels.ensure_namespace(
        "",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    if slides.iter().any(|s| s.source_part.is_none()) {
        super::pptx_templates::ensure(&mut p, &mut root, &mut rels)?;
    }
    if let Some(number) = d.slide_first_number {
        root.set("firstSlideNum", &number.to_string());
    }
    let first_slide_number = i64::from(first_slide_number(&root));
    let mut ids = root.new_child("sldIdLst");
    for (i, s) in slides.iter().enumerate() {
        let part = s.source_part.clone().unwrap_or_else(|| {
            (1..)
                .map(|n| format!("ppt/slides/wxele-slide{n}.xml"))
                .find(|name| !p.parts.contains_key(name))
                .unwrap()
        });
        let existing = rels
            .elements()
            .find(|e| {
                e.attr("Type").is_some_and(|s| s.ends_with("/slide"))
                    && e.attr("Target")
                        .and_then(|t| resolve_part("ppt/presentation.xml", t).ok())
                        .as_deref()
                        == Some(&part)
            })
            .and_then(|e| e.attr("Id"))
            .map(String::from);
        let rid = existing.unwrap_or_else(|| {
            let id = (1..)
                .map(|n| format!("rId{n}"))
                .find(|id| !rels.elements().any(|r| r.attr("Id") == Some(id)))
                .unwrap();
            rels.push(
                Element::new("Relationship")
                    .with("Id", &id)
                    .with("Type", &format!("{R}/slide"))
                    .with("Target", part.trim_start_matches("ppt/")),
            );
            id
        });
        let prior_ids = root.child_ns("sldIdLst", P);
        if let Some(entry) = prior_ids.and_then(|list| {
            list.elements().find(|e| {
                e.namespace_uri() == Some(P)
                    && e.local() == "sldId"
                    && e.attr("r:id") == Some(&rid)
                    && e.attr("id").is_some()
            })
        }) {
            ids.push(entry.clone());
        } else {
            let max = prior_ids
                .into_iter()
                .flat_map(Element::elements)
                .filter(|e| e.namespace_uri() == Some(P) && e.local() == "sldId")
                .filter_map(|e| e.attr("id")?.parse::<u32>().ok())
                .max()
                .unwrap_or(255);
            let sid = max
                .checked_add(i as u32 + 1)
                .ok_or("スライド ID が範囲外です")?;
            ids.push(
                ids.new_child("sldId")
                    .with("id", &sid.to_string())
                    .with("r:id", &rid),
            );
        }
        let mut slide = if let Ok(mut old) = p.get(&part) {
            edit_slide_text(&mut old, s, d.slide_size, &part)?;
            set_background(&mut old, s.background)?;
            old
        } else {
            blank_slide(s, d.slide_size, d.legacy_ppt_generated)
        };
        if s.source_part.is_none() {
            super::pptx_templates::attach(&mut p, &part);
        }
        if s.hidden != matches!(slide.attr("show"), Some("0" | "false")) {
            slide.set("show", if s.hidden { "0" } else { "1" });
        }
        let slide_number = (first_slide_number + i as i64).to_string();
        refresh_slide_number_fields(&mut slide, &slide_number);
        p.put(&part, &slide);
        write_speaker_notes(&mut p, &part, s, &root, &rels, &slide_number)?;
        add_type(
            &mut p,
            &format!("/{part}"),
            "application/vnd.openxmlformats-officedocument.presentationml.slide+xml",
        )?;
    }
    let removed_shows = remove_deleted_slides_from_shows(&mut root, &ids);
    remap_slide_show_range(&mut p, &mut root, &ids)?;
    root.remove("sldIdLst");
    let pos = root
        .children
        .iter()
        .position(|n| {
            matches!(n, Node::Element(e) if !matches!(e.local(),
            "sldMasterIdLst" | "notesMasterIdLst" | "handoutMasterIdLst"))
        })
        .unwrap_or(root.children.len());
    root.children.insert(pos, Node::Element(ids.clone()));
    if matches!(root.attr("rtl"), Some("1" | "true")) != d.slide_right_to_left {
        root.set("rtl", if d.slide_right_to_left { "1" } else { "0" });
    }
    let existing = root.child_ns("sldSz", P);
    let unchanged = existing.is_some_and(|e| {
        e.attr("cx").and_then(|v| v.parse::<u32>().ok()) == Some(d.slide_size.width)
            && e.attr("cy").and_then(|v| v.parse::<u32>().ok()) == Some(d.slide_size.height)
    });
    if !unchanged {
        let mut size = existing.cloned().unwrap_or_else(|| root.new_child("sldSz"));
        size.set("cx", &d.slide_size.width.to_string());
        size.set("cy", &d.slide_size.height.to_string());
        size.set("type", "custom");
        let index = root.children.iter().position(|n| matches!(n, Node::Element(e) if e.namespace_uri() == Some(P) && matches!(e.local(), "sldSz" | "notesSz" | "smartTags" | "embeddedFontLst" | "custShowLst" | "photoAlbum" | "custDataLst" | "kinsoku" | "defaultTextStyle" | "modifyVerifier" | "extLst"))).unwrap_or(root.children.len());
        root.remove_ns("sldSz", P);
        root.children
            .insert(index.min(root.children.len()), Node::Element(size));
    }
    if root.child("notesSz").is_none() {
        root.push(
            Element::new("p:notesSz")
                .with("cx", "6858000")
                .with("cy", "9144000"),
        )
    }
    let show = d
        .legacy_ppt_shows
        .as_ref()
        .and_then(|settings| import_legacy_shows(&mut root, &ids, slides, settings));
    let mut list = root
        .child_ns("extLst", P)
        .cloned()
        .unwrap_or_else(|| root.new_child("extLst"));
    list.children.retain(|n| !matches!(n, Node::Element(e) if e.namespace_uri() == Some(P) && e.attr("uri") == Some(PRINT_URI)));
    let mut extension = list.new_child("ext").with("uri", PRINT_URI);
    let mut settings = Element::new("wxele:settings").with("xmlns:wxele", PRINT_NS);
    if write_print_properties(&mut p, &mut rels, &d.print, show, &removed_shows)? {
        settings.set("nativeHandout", "1");
    }
    settings.children.push(Node::Text(
        serde_json::to_string(&d.print).map_err(|e| e.to_string())?,
    ));
    extension.push(settings);
    list.push(extension);
    root.remove_ns("extLst", P);
    root.push(list);
    p.put("ppt/presentation.xml", &root);
    p.put("ppt/_rels/presentation.xml.rels", &rels);
    Ok(p)
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbered_markers_preserve_script_and_punctuation() {
        for (scheme, value, expected) in [
            ("ea1ChsPlain", 11, "十一"),
            ("ea1ChsPeriod", 101, "一百零一."),
            ("ea1ChtPeriod", 10_010, "一萬零一十."),
            ("ea1JpnKorPeriod", 101, "百一."),
            ("ea1JpnKorPlain", 1_020, "千二十"),
            ("ea1JpnChsDbPeriod", 12_345, "一万二千三百四十五．"),
            ("arabicDbPlain", 103, "１０３"),
            ("circleNumDbPlain", 20, "⑳"),
            ("circleNumDbPlain", 21, "㉑"),
            ("circleNumDbPlain", 36, "㊱"),
            ("circleNumDbPlain", 50, "㊿"),
            ("circleNumDbPlain", 51, "(51)"),
            ("thaiNumParenBoth", 12, "(๑๒)"),
            ("thaiNumPeriod", 30, "๓๐."),
            ("hindiNumParenR", 12, "१२)"),
            ("hindiNumPeriod", 30, "३०."),
        ] {
            assert_eq!(
                super::numbered_marker(scheme, value).as_deref(),
                Some(expected)
            );
        }
    }

    use super::*;

    #[test]
    fn slide_picture_bullets_use_inherited_percentages_and_direct_points() {
        use image::ImageEncoder;
        let doc = Document::new(Kind::Presentation);
        let mut package = write(&doc).unwrap();
        let part = "ppt/slides/wxele-slide1.xml";
        let mut slide = package.get(part).unwrap();
        let shape = super::super::xml::parse(format!(r#"
            <p:sp xmlns:p="{P}" xmlns:a="{A}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
              <p:nvSpPr><p:cNvPr id="501" name="Image bullets"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>
              <p:spPr><a:xfrm><a:off x="127000" y="127000"/><a:ext cx="2540000" cy="1270000"/></a:xfrm></p:spPr>
              <p:txBody><a:bodyPr/><a:lstStyle><a:lvl1pPr><a:buSzPct val="50%"/>
                <a:buBlip><a:blip r:embed="testBullet"/></a:buBlip>
              </a:lvl1pPr></a:lstStyle>
              <a:p><a:r><a:rPr sz="2000"/><a:t>Ratio</a:t></a:r></a:p>
              <a:p><a:pPr><a:buSzPts val="4400"/></a:pPr><a:r><a:rPr sz="2000"/><a:t>Points</a:t></a:r></a:p>
              </p:txBody>
            </p:sp>"#).as_bytes()).unwrap();
        slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .push(shape);
        package.put(part, &slide);
        let rel_part = relationship_part(part);
        let mut relationships = package.get(&rel_part).unwrap_or_else(|_| {
            Element::new("Relationships").with(
                "xmlns",
                "http://schemas.openxmlformats.org/package/2006/relationships",
            )
        });
        relationships.push(
            Element::new("Relationship")
                .with("Id", "testBullet")
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
                )
                .with("Target", "../media/test-bullet.png"),
        );
        package.put(&rel_part, &relationships);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[255; 8], 2, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        package
            .parts
            .insert("ppt/media/test-bullet.png".into(), png);
        let doc = read(package).unwrap();
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let images: Vec<_> = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| {
                if let crate::layout::Draw::Image { y, w, h, .. } = draw {
                    Some((*y, *w, *h))
                } else {
                    None
                }
            })
            .collect();
        let [(first_y, first_w, first_h), (second_y, second_w, second_h)] = images.as_slice()
        else {
            panic!("unexpected picture bullets: {images:?}");
        };
        assert_eq!((*first_w, *first_h), (20., 10.));
        assert_eq!((*second_w, *second_h), (88., 44.));
        assert!(*second_y >= *first_y + *first_h);
    }

    #[test]
    fn table_font_reference_selects_script_fonts_and_respects_direct_formatting() {
        let doc = Document::new(Kind::Presentation);
        let mut package = write(&doc).unwrap();
        let part = "ppt/slides/wxele-slide1.xml";
        let mut slide = package.get(part).unwrap();
        let frame = super::super::xml::parse(
            br#"<p:graphicFrame xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
                xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
              <p:xfrm><a:off x="0" y="0"/><a:ext cx="2540000" cy="508000"/></p:xfrm>
              <a:graphic><a:graphicData><a:tbl>
                <a:tblPr firstRow="1"><a:tableStyle styleId="{92BEB069-9F26-4C91-88D9-F9B8CE992ED9}">
                  <a:wholeTbl><a:tcTxStyle><a:fontRef idx="minor"/></a:tcTxStyle></a:wholeTbl>
                  <a:firstRow><a:tcTxStyle><a:font>
                    <a:latin typeface=""/><a:ea typeface=""/><a:cs typeface=""/>
                    <a:font script="Jpan" typeface="Table Japanese"/>
                    <a:font script="Hant" typeface="Table Traditional"/>
                  </a:font></a:tcTxStyle></a:firstRow>
                </a:tableStyle></a:tblPr>
                <a:tblGrid><a:gridCol w="2540000"/></a:tblGrid>
                <a:tr h="508000"><a:tc><a:txBody><a:bodyPr/><a:p>
                  <a:r><a:rPr lang="ja-JP"/><a:t>A&#x65E5;&#x672C;&#xD55C;&#xAD6D;</a:t></a:r>
                  <a:r><a:rPr><a:latin typeface="Direct Latin"/></a:rPr><a:t>B</a:t></a:r>
                  <a:r><a:t>&#x570B;&#x310D;</a:t></a:r>
                </a:p></a:txBody></a:tc></a:tr>
              </a:tbl></a:graphicData></a:graphic>
            </p:graphicFrame>"#,
        ).unwrap();
        slide
            .child_mut("cSld")
            .unwrap()
            .child_mut("spTree")
            .unwrap()
            .push(frame);
        package.put(part, &slide);
        let doc = read(package).unwrap();
        let Content::Slides(slides) = &doc.content else {
            panic!()
        };
        let text = slide_text(&doc, &slides[0], &mut SlideThemeCache::default());
        let fonts: Vec<_> = text
            .spans
            .last()
            .unwrap()
            .iter()
            .map(|span| span.style.font.as_str())
            .collect();
        assert_eq!(
            fonts,
            [
                "Arial",
                "Table Japanese",
                "Malgun Gothic",
                "Direct Latin",
                "Table Traditional"
            ]
        );
    }

    #[test]
    fn language_only_runs_select_regional_faces_without_overriding_explicit_fonts() {
        let mut doc = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut doc.content else {
            panic!()
        };
        slides[0].title = "A東京、Ａ１￥B".into();
        let mut package = write(&doc).unwrap();
        let part = "ppt/slides/wxele-slide1.xml";
        let mut slide = package.get(part).unwrap();
        for explicit in [None, Some("Custom Japanese")] {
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
                .child_mut("r")
                .unwrap()
                .child_mut("rPr")
                .unwrap();
            props.set("lang", "ja-JP");
            if let Some(explicit) = explicit {
                props.push(props.new_child("ea").with("typeface", explicit));
            }
            package.put(part, &slide);
            let reopened = read(package.clone()).unwrap();
            let Content::Slides(slides) = &reopened.content else {
                panic!()
            };
            let output = slide_text(&reopened, &slides[0], &mut SlideThemeCache::default());
            let font =
                explicit.or_else(|| crate::font_assets::canonical_family("Noto Sans CJK JP"));
            let spans: Vec<_> = output.spans[0]
                .iter()
                .map(|span| {
                    (
                        &slides[0].title[span.range.clone()],
                        span.style.font.as_str(),
                    )
                })
                .collect();
            if let Some(font) = font {
                assert_eq!(
                    spans,
                    [("A", "sans-serif"), ("東京、Ａ１￥", font), ("B", "sans-serif")]
                );
            } else {
                assert_eq!(spans, [("A東京、Ａ１￥B", "sans-serif")]);
            }
        }
    }

    #[test]
    fn theme_fonts_follow_mixed_latin_japanese_and_korean_runs() {
        let mut doc = Document::new(Kind::Presentation);
        let Content::Slides(slides) = &mut doc.content else {
            panic!()
        };
        slides[0].title = "A日本かな한국🦀".into();
        let mut package = write(&doc).unwrap();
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
        let run = paragraph.child_mut("r").unwrap();
        let props = run.child_mut("rPr").unwrap();
        props.push(props.new_child("latin").with("typeface", "+mj-lt"));
        props.push(props.new_child("ea").with("typeface", "+mn-ea"));
        props.remove_attribute("lang");
        let mut next_run = run.clone();
        run.child_mut("t").unwrap().children = vec![Node::Text("A日本".into())];
        next_run.child_mut("t").unwrap().children = vec![Node::Text("かな한국🦀".into())];
        paragraph.push(next_run);
        package.put(part, &slide);
        let doc = read(package).unwrap();
        let Content::Slides(slides) = &doc.content else {
            panic!()
        };
        let spans = slide_text(&doc, &slides[0], &mut SlideThemeCache::default()).spans;
        let fonts: Vec<_> = spans[0]
            .iter()
            .map(|span| {
                (
                    &slides[0].title[span.range.clone()],
                    span.style.font.as_str(),
                )
            })
            .collect();
        assert_eq!(
            fonts,
            [
                ("A", "Arial"),
                ("日本", "Yu Gothic"),
                ("かな", "Yu Gothic"),
                ("한국", "Malgun Gothic"),
                ("🦀", "Arial")
            ]
        );
    }
}

#[test]
fn duplicate_slide_detaches_notes_after_reordering() {
    let mut doc = Document::new(Kind::Presentation);
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].set_title("会議".into());
    slides[0].notes = "原本".into();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    super::duplicate_slide(&mut doc, 0).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[1].set_title("会議の複製".into());
    slides[1].notes = "別のノート".into();
    slides.swap(0, 1);
    let saved = write(&doc).unwrap();
    let reopened = read(saved.clone()).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(slides.len(), 2);
    for (slide, (title, note)) in slides.iter().zip([("会議の複製", "別のノート"), ("会議", "原本")]) {
        assert_eq!(slide.title, title);
        assert_eq!(slide.notes, note);
        let part = slide.source_part.as_deref().unwrap();
        let notes = notes_part(&saved, part).unwrap().unwrap();
        let links = saved.get(&relationship_part(&notes)).unwrap();
        let link = links.elements().find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/slide"))).unwrap();
        assert_eq!(resolve_part(&notes, link.attr("Target").unwrap()).unwrap(), part);
    }
}
