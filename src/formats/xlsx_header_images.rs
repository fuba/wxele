use super::{Element, Package, add_type, charts::relpath, resolve_part};
use crate::{
    header_footer::InlineImage,
    model::{HeaderImageEdit, PrintSettings, Sheet},
};

const VML: &str = "urn:schemas-microsoft-com:vml";
const PICTURE_TEMPLATE: &[u8] = br#"<v:shapetype xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" id="_x0000_t75" coordsize="21600,21600" o:spt="75" filled="f" stroked="f" path="m,l21600,0,21600,21600,0,21600xe"/>"#;
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const SLOTS: [&str; 6] = ["LH", "CH", "RH", "LF", "CF", "RF"];
const DRAWING_SLOTS: [[&str; 6]; 3] = [
    ["lho", "cho", "rho", "lfo", "cfo", "rfo"],
    ["lhf", "chf", "rhf", "lff", "cff", "rff"],
    ["lhe", "che", "rhe", "lfe", "cfe", "rfe"],
];

fn drawing_slot_number(value: &str) -> Option<u32> {
    value.trim().parse().ok()
}

#[derive(Clone, Copy)]
pub(crate) enum Variant {
    Ordinary,
    First,
    Even,
}

type Slots = [[Option<InlineImage>; 6]; 3];

#[derive(Default)]
pub(crate) struct HeaderImages {
    vml: Slots,
    drawing: Slots,
}

impl HeaderImages {
    pub(crate) fn apply_xls(&mut self, groups: &[Vec<u8>], pictures: &[Vec<u8>]) {
        for (id, image) in super::xls_print::header_pictures::read(groups, pictures) {
            if let Some((variant, slot)) = image_slot(&id) {
                self.vml[variant as usize][slot] = Some(image);
            }
        }
    }

    pub(crate) fn apply_edits(&mut self, sheet: &Sheet) {
        for (slot, inherited) in sheet.inherited_even_images.into_iter().enumerate() {
            if inherited {
                self.vml[Variant::Even as usize][slot] =
                    self.vml[Variant::Ordinary as usize][slot].clone();
            }
        }
        for id in &sheet.removed_header_images {
            if let Some((variant, slot)) = image_slot(id) {
                self.vml[variant as usize][slot] = None;
                self.drawing[variant as usize][slot] = None;
            }
        }
        for (id, edit) in &sheet.header_images {
            if let Some((variant, slot)) = image_slot(id)
                && let Ok(image) = render_header_bitmap(&edit.data, edit.crop, edit.flip)
            {
                self.drawing[variant as usize][slot] = None;
                self.vml[variant as usize][slot] = Some(InlineImage {
                    width: edit.width,
                    height: edit.height,
                    rotation: edit.rotation,
                    effect_padding: [0.; 4],
                    image,
                });
            }
        }
    }

    pub(crate) fn section(
        &self,
        page: Variant,
        text: Variant,
        footer: usize,
        value: &str,
    ) -> ([Option<InlineImage>; 3], [bool; 3]) {
        let mut standalone = [false; 3];
        let images = std::array::from_fn(|align| {
            let slot = footer * 3 + align;
            let has_picture_code = crate::header_footer::has_picture_at(value, align);
            if has_picture_code && let Some(image) = &self.vml[text as usize][slot] {
                return Some(image.clone());
            }
            let image = self.drawing[page as usize][slot].as_ref()?;
            // A DrawingML image can fill an explicit marker or appear on
            // its own. In the former case the inline parser already adds it.
            standalone[align] = !has_picture_code;
            Some(image.clone())
        });
        (images, standalone)
    }
}

pub(super) fn render_header_bitmap(
    bytes: &[u8],
    crop: [i32; 4],
    flip: [bool; 2],
) -> crate::Result<std::sync::Arc<crate::pictures::RasterImage>> {
    let crop = validated_header_crop(crop)?;
    if crop.iter().any(|value| *value < 0.) {
        let original = crate::pictures::decode_embedded(bytes)?;
        return Ok(std::sync::Arc::new(pad_crop(&original, crop, [0; 4], flip)));
    }
    crate::pictures::decode_with_options(bytes, crop, flip[0], flip[1])
}

fn validated_header_crop(crop: [i32; 4]) -> crate::Result<[f32; 4]> {
    let crop = crop.map(|value| value as f32 / 65_536.);
    if !crop.iter().all(|value| (-1. ..1.).contains(value))
        || crop[0] + crop[2] >= 1.
        || crop[1] + crop[3] >= 1.
    {
        return Err("ヘッダー／フッター画像の切り抜き範囲が不正です".into());
    }
    Ok(crop)
}

pub(crate) fn insert(
    sheet: &mut Sheet,
    variant: Variant,
    footer: bool,
    align: usize,
    mut data: Vec<u8>,
) -> crate::Result<()> {
    use image::{ImageDecoder, ImageEncoder, metadata::Orientation};
    let (id, _) = slot_id(variant, footer, align)?;
    let mut decoder = crate::pictures::embedded_decoder(&data)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image =
        image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    let mut dpi = crate::pictures::embedded_dpi(&data).unwrap_or([96.; 2]);
    image.apply_orientation(orientation);
    let size = [image.width(), image.height()];
    if orientation != Orientation::NoTransforms {
        if matches!(
            orientation,
            Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH
        ) {
            dpi.swap(0, 1);
        }
        let rgba = image.into_rgba8();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                rgba.as_raw(),
                size[0],
                size[1],
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|error| error.to_string())?;
        crate::pictures::dimensions(&png)?;
        data = png;
    }
    let (width, height) = (size[0] as f32 * 72. / dpi[0], size[1] as f32 * 72. / dpi[1]);
    let scale = (144. / width).min(54. / height).min(1.);
    let mut print = sheet.print.clone();
    let text = editable_text(&mut print, variant, footer, true);
    if !crate::header_footer::has_picture_at(text, align) {
        text.push_str(["&L&G", "&C&G", "&R&G"][align]);
    }
    if crate::header_footer::field_codes(text).encode_utf16().count() > 255 {
        return Err("画像を含むヘッダー/フッターは255 UTF-16単位以内にしてください".into());
    }
    snapshot_even_images(sheet, variant, footer, align);
    sheet.print = print;
    sheet.removed_header_images.remove(&id);
    sheet.header_images.insert(
        id,
        HeaderImageEdit {
            data: data.into(),
            width: width * scale,
            height: height * scale,
            rotation: 0.,
            crop: [0; 4],
            flip: [false; 2],
        },
    );
    Ok(())
}

pub(crate) fn remove(
    sheet: &mut Sheet,
    package: Option<&Package>,
    groups: &[Vec<u8>],
    variant: Variant,
    footer: bool,
    align: usize,
) -> crate::Result<bool> {
    remove_with_xls_images(sheet, package, (variant, footer, align), groups, None)
}

pub(super) fn remove_with_xls_images(
    sheet: &mut Sheet,
    package: Option<&Package>,
    (variant, footer, align): (Variant, bool, usize),
    groups: &[Vec<u8>],
    pictures: Option<&[Vec<u8>]>,
) -> crate::Result<bool> {
    let pictures = pictures.unwrap_or(&sheet.xls_header_pictures);
    let (id, slot) = slot_id(variant, footer, align)?;
    if sheet.removed_header_images.contains(&id) {
        return Ok(false);
    }
    let mut print = sheet.print.clone();
    let drawing = package
        .zip(sheet.source_part.as_deref())
        .and_then(|(p, part)| p.get(part).ok())
        .is_some_and(|root| {
            header_drawing_reference(&root, "drawingHF").is_some_and(|reference| {
                reference
                    .attr(DRAWING_SLOTS[variant as usize][slot])
                    .is_some_and(|id| drawing_slot_number(id) != Some(0))
            })
        });
    let inherited = inherits_even_text(&print, variant, footer);
    let text = editable_text(&mut print, variant, footer, inherited);
    let removed_code = crate::header_footer::remove_pictures_at(text, align);
    if !removed_code
        && !drawing
        && !sheet.header_images.contains_key(&id)
        && !package
            .zip(sheet.source_part.as_deref())
            .is_some_and(|(package, part)| {
                read(package, part).vml[variant as usize][slot].is_some()
            })
        && (pictures.is_empty()
            || !super::xls_print::header_pictures::read(groups, pictures)
                .iter()
                .any(|(slot, _)| slot.eq_ignore_ascii_case(&id)))
    {
        return Ok(false);
    }
    if removed_code {
        snapshot_even_images(sheet, variant, footer, align);
        sheet.print = print;
    }
    sheet.header_images.remove(&id);
    sheet.removed_header_images.insert(id);
    Ok(true)
}

fn snapshot_even_images(sheet: &mut Sheet, variant: Variant, footer: bool, align: usize) {
    if !inherits_even_text(&sheet.print, variant, footer) {
        return;
    }
    let text = if footer {
        &sheet.print.footer
    } else {
        &sheet.print.header
    };
    for other in 0..3 {
        if other == align || !crate::header_footer::has_picture_at(text, other) {
            continue;
        }
        let slot = usize::from(footer) * 3 + other;
        let ordinary = SLOTS[slot];
        let even = format!("{ordinary}EVEN");
        sheet.inherited_even_images[slot] = true;
        if let Some(edit) = sheet.header_images.get(ordinary).cloned() {
            sheet.header_images.insert(even, edit);
        } else if sheet.removed_header_images.contains(ordinary) {
            sheet.removed_header_images.insert(even);
        }
    }
}

fn inherits_even_text(print: &PrintSettings, variant: Variant, footer: bool) -> bool {
    matches!(variant, Variant::Even)
        && print.header_footer_variants.as_ref().is_some_and(|fields| {
            if footer {
                fields.inherit_even_footer
            } else {
                fields.inherit_even_header
            }
        })
}

fn slot_id(variant: Variant, footer: bool, align: usize) -> crate::Result<(String, usize)> {
    if align >= 3 {
        return Err("ヘッダー/フッターの画像位置が不正です".into());
    }
    let slot = align + usize::from(footer) * 3;
    let suffix = match variant {
        Variant::Ordinary => "",
        Variant::First => "FIRST",
        Variant::Even => "EVEN",
    };
    Ok((format!("{}{suffix}", SLOTS[slot]), slot))
}

fn editable_text(
    print: &mut PrintSettings,
    variant: Variant,
    footer: bool,
    enable: bool,
) -> &mut String {
    match variant {
        Variant::Ordinary => {
            if footer {
                &mut print.footer
            } else {
                &mut print.header
            }
        }
        Variant::First => {
            let fields = print
                .header_footer_variants
                .get_or_insert_with(Default::default);
            fields.different_first |= enable;
            if footer {
                &mut fields.first_footer
            } else {
                &mut fields.first_header
            }
        }
        Variant::Even => {
            let fields = print
                .header_footer_variants
                .get_or_insert_with(Default::default);
            if enable && !fields.different_odd_even {
                if footer {
                    fields.inherit_even_header = false;
                } else {
                    fields.inherit_even_footer = false;
                }
                fields.different_odd_even = true;
            }
            if footer {
                if fields.inherit_even_footer {
                    fields.even_footer.clone_from(&print.footer);
                    fields.inherit_even_footer = false;
                }
                &mut fields.even_footer
            } else {
                if fields.inherit_even_header {
                    fields.even_header.clone_from(&print.header);
                    fields.inherit_even_header = false;
                }
                &mut fields.even_header
            }
        }
    }
}

pub(super) fn write(
    package: &mut Package,
    sheet_part: &str,
    sheet_xml: &mut Element,
    sheet: &Sheet,
) -> crate::Result<Option<String>> {
    let mut empty_drawing = None;
    let worksheet = sheet_xml.local() == "worksheet";
    let supports_removing_empty_drawing = worksheet || sheet_xml.local() == "printSettings";
    if let Some(reference) = sheet_xml.child_in_vocabulary_mut("drawingHF") {
        let mut changed = false;
        for id in sheet
            .removed_header_images
            .iter()
            .chain(sheet.header_images.keys())
        {
            if let Some((variant, slot)) = image_slot(id) {
                let name = DRAWING_SLOTS[variant as usize][slot];
                changed |= reference.attr(name).is_some();
                reference.remove_attribute(name);
            }
        }
        if changed
            && supports_removing_empty_drawing
            && reference.attrs.iter().all(|(key, value)| {
                key == "xmlns"
                    || key.starts_with("xmlns:")
                    || reference.matches_attribute_name(key, "r:id")
                    || DRAWING_SLOTS
                        .iter()
                        .flatten()
                        .any(|name| key == name && drawing_slot_number(value) == Some(0))
            })
            && reference
                .children
                .iter()
                .all(|node| matches!(node, super::Node::Text(text) if text.trim().is_empty()))
        {
            empty_drawing = reference.attr("r:id").map(str::to_owned);
        }
    }
    if let Some(id) = empty_drawing
        && let Some(namespace) = sheet_xml.namespace_uri().map(str::to_owned)
    {
        sheet_xml.remove_ns("drawingHF", &namespace);
        if worksheet {
            super::charts::remove_unused_drawing_assets(
                package,
                sheet_part,
                &[id.as_str()].into_iter().collect(),
                sheet_xml,
                &["drawing"],
            )?;
        }
    }
    if sheet.header_images.is_empty()
        && (sheet_xml.child_in_vocabulary("legacyDrawingHF").is_none()
            || (sheet.removed_header_images.is_empty()
                && !sheet.inherited_even_images.contains(&true)))
    {
        return Ok(None);
    }
    let (mut drawing, previous) = if let Some(reference) =
        sheet_xml.child_in_vocabulary("legacyDrawingHF")
    {
        let id = reference
            .attr("r:id")
            .ok_or("ヘッダー画像の参照 ID がありません")?
            .to_owned();
        let part = target(package, sheet_part, &id, "vmlDrawing")
            .ok_or("ヘッダー画像の描画パーツが見つかりません")?;
        (package.get(&part)?, Some((id, part)))
    } else {
        (super::xml::parse(br#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"/>"#)?, None)
    };
    let previous_image_ids: Vec<_> = drawing
        .elements()
        .filter(|shape| {
            shape.namespace_uri() == Some(VML)
                && shape.local() == "shape"
                && shape.attr("id").and_then(image_slot).is_some()
        })
        .filter_map(|shape| vml_image_id(shape.child_ns("imagedata", VML)?))
        .map(str::to_owned)
        .collect();
    for (slot, inherited) in sheet.inherited_even_images.into_iter().enumerate() {
        if !inherited {
            continue;
        }
        let ordinary = SLOTS[slot];
        let even = format!("{ordinary}EVEN");
        let source = drawing
            .elements()
            .find(|shape| is_vml_shape(shape, ordinary))
            .cloned();
        drawing.children.retain(
            |node| !matches!(node, super::Node::Element(shape) if is_vml_shape(shape, &even)),
        );
        if let Some(mut shape) = source {
            shape.set("id", &even);
            shape.set("o:spid", &next_shape_id(&drawing));
            drawing.push(shape);
        }
    }
    drawing.children.retain(|node| {
        !matches!(node, super::Node::Element(shape)
        if shape.namespace_uri() == Some(VML) && shape.local() == "shape"
            && shape.attr("id").is_some_and(|id| sheet.removed_header_images.contains(id)))
    });
    if let Some((id, part)) = &previous
        && sheet.header_images.is_empty()
        && disposable_empty_picture_drawing(package, part, &drawing, &previous_image_ids)?
        && sheet_xml
            .child_in_vocabulary("legacyDrawingHF")
            .is_some_and(|reference| {
                reference
                    .attrs
                    .iter()
                    .filter(|(key, _)| key != "xmlns" && !key.starts_with("xmlns:"))
                    .count()
                    == 1
                    && reference.children.is_empty()
            })
    {
        let namespace = sheet_xml.namespace_uri().unwrap().to_owned();
        sheet_xml.remove_ns("legacyDrawingHF", &namespace);
        return finish_header_drawing_edit(package, sheet_part, sheet_xml, Some(id.clone()));
    }
    let part = if let Some((_, old_part)) = &previous {
        let prefix = old_part.rsplit_once('/').map_or_else(
            || "wxele-header".to_owned(),
            |(folder, _)| format!("{folder}/wxele-header"),
        );
        let part = unique_part(package, &prefix, "vml");
        if let Some(relationships) = package.parts.get(&relpath(old_part)).cloned() {
            package.parts.insert(relpath(&part), relationships);
        }
        let id = add_relationship(package, sheet_part, &part, "vmlDrawing")?;
        sheet_xml
            .child_in_vocabulary_mut("legacyDrawingHF")
            .unwrap()
            .set("r:id", &id);
        part
    } else {
        let part = unique_part(package, "xl/drawings/wxele-header", "vml");
        let id = add_relationship(package, sheet_part, &part, "vmlDrawing")?;
        super::xlsx::replace_ordered(
            sheet_xml,
            sheet_xml.new_child("legacyDrawingHF").with("r:id", &id),
        );
        part
    };
    if !drawing.elements().any(|shape| {
        shape.namespace_uri() == Some(VML)
            && shape.local() == "shapetype"
            && shape.attr("id") == Some("_x0000_t75")
    }) {
        let template = super::xml::parse(PICTURE_TEMPLATE)?;
        drawing.children.insert(0, super::Node::Element(template));
    }
    let mut image_ids: std::collections::HashMap<&[u8], String> = {
        let relationships = package.get(&relpath(&part)).ok();
        let existing: std::collections::HashMap<_, _> = previous_image_ids
            .iter()
            .filter_map(|id| {
                let media = resolve_target(relationships.as_ref()?, &part, id, "image")?;
                Some((package.parts.get(&media)?.as_slice(), id))
            })
            .collect();
        sheet
            .header_images
            .values()
            .filter_map(|edit| {
                let bytes = edit.data.as_slice();
                let id = existing.get(bytes)?;
                // An existing relationship must not bypass validation of an edit.
                crate::pictures::dimensions(bytes).ok()?;
                Some((bytes, (*id).clone()))
            })
            .collect()
    };
    for (slot, edit) in &sheet.header_images {
        if image_slot(slot).is_none() || !crate::paper::valid([edit.width, edit.height]) {
            return Err("ヘッダー/フッター画像の位置または寸法が不正です".into());
        }
        let id = match image_ids.entry(edit.data.as_slice()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                crate::pictures::dimensions(&edit.data)?;
                let (extension, mime) = if edit.data.starts_with(b"\x89PNG\r\n\x1a\n") {
                    ("png", "image/png")
                } else {
                    ("jpg", "image/jpeg")
                };
                let media = unique_part(package, "xl/media/wxele-header", extension);
                package
                    .parts
                    .insert(media.clone(), edit.data.as_ref().clone());
                add_type(package, &format!("/{media}"), mime)?;
                entry.insert(add_relationship(package, &part, &media, "image")?)
            }
        };
        let spid = next_shape_id(&drawing);
        let mut shape = super::xml::parse(br##"<v:shape xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" type="#_x0000_t75"><v:imagedata/></v:shape>"##)?;
        shape.set("id", slot);
        shape.set("o:spid", &spid);
        let [flip_x, flip_y] = edit.flip;
        let angle = if flip_x ^ flip_y {
            -edit.rotation
        } else {
            edit.rotation
        };
        let flip = match edit.flip {
            [true, true] => ";flip:x y",
            [true, false] => ";flip:x",
            [false, true] => ";flip:y",
            _ => "",
        };
        shape.set(
            "style",
            &format!(
                "position:absolute;margin-left:0;margin-top:0;width:{}pt;height:{}pt;rotation:{angle}{flip}",
                edit.width, edit.height
            ),
        );
        let image_data = shape.child_mut("imagedata").unwrap();
        image_data.set("o:relid", id);
        for (name, value) in ["cropleft", "croptop", "cropright", "cropbottom"]
            .into_iter()
            .zip(edit.crop)
        {
            if value != 0 {
                image_data.set(name, &format!("{value}f"));
            }
        }
        drawing.children.retain(|node| {
            !matches!(node, super::Node::Element(shape)
            if shape.namespace_uri() == Some(VML) && shape.local() == "shape"
                && shape.attr("id") == Some(slot))
        });
        drawing.push(shape);
    }
    package.put(&part, &drawing);
    add_type(
        package,
        &format!("/{part}"),
        "application/vnd.openxmlformats-officedocument.vmlDrawing",
    )?;
    super::charts::remove_unused_drawing_assets(
        package,
        &part,
        &previous_image_ids.iter().map(String::as_str).collect(),
        &drawing,
        &["image"],
    )?;
    finish_header_drawing_edit(package, sheet_part, sheet_xml, previous.map(|(id, _)| id))
}

fn finish_header_drawing_edit(
    package: &mut Package,
    sheet_part: &str,
    sheet_xml: &Element,
    previous_id: Option<String>,
) -> crate::Result<Option<String>> {
    if sheet_xml.local() == "printSettings" {
        // The chart writer checks the entire relationship owner before pruning.
        return Ok(previous_id);
    }
    if let Some(previous_id) = previous_id.as_deref() {
        super::charts::remove_unused_drawing_assets(
            package,
            sheet_part,
            &[previous_id].into_iter().collect(),
            sheet_xml,
            &["vmlDrawing"],
        )?;
    }
    Ok(None)
}

fn disposable_empty_picture_drawing(
    package: &Package,
    part: &str,
    drawing: &Element,
    removed_ids: &[String],
) -> crate::Result<bool> {
    use super::Node;
    let picture_template = super::xml::parse(PICTURE_TEMPLATE)?.bytes();
    if !drawing
        .attrs
        .iter()
        .all(|(key, _)| key == "xmlns" || key.starts_with("xmlns:"))
        || !drawing.children.iter().all(|node| match node {
            Node::Text(text) => text.trim().is_empty(),
            Node::Element(template) => {
                super::xml::same_markup(&template.bytes(), &picture_template)
            }
            Node::Raw(_) => false,
        })
    {
        return Ok(false);
    }
    let path = relpath(part);
    if !package.parts.contains_key(&path) {
        return Ok(true);
    }
    let relationships = package.get(&path)?;
    Ok(relationships.elements().all(|rel| {
        rel.local() == "Relationship"
            && rel.namespace_uri() == relationships.namespace_uri()
            && rel
                .attr("Type")
                .is_some_and(|kind| kind.ends_with("/image"))
            && rel
                .attr("Id")
                .is_some_and(|id| removed_ids.iter().any(|removed| removed == id))
    }))
}

fn is_vml_shape(element: &Element, id: &str) -> bool {
    element.namespace_uri() == Some(VML)
        && element.local() == "shape"
        && element.attr("id") == Some(id)
}

fn vml_image_id(data: &Element) -> Option<&str> {
    data.attr("o:relid").or_else(|| data.attr("r:id"))
}

/// Convert ordinary-page DrawingML images whose complete drawing vocabulary is supported.
pub(super) fn convert_drawing_for_xls(
    package: &mut Package,
    part: &str,
    print: &PrintSettings,
    removed: &std::collections::BTreeSet<String>,
) -> crate::Result<Option<PrintSettings>> {
    let mut root = package.get(part)?;
    let chart = root.local() == "chartSpace";
    let Some(reference) = header_drawing_reference(&root, "drawingHF") else {
        return Ok(None);
    };
    let unsupported = "DrawingML ヘッダー画像の書式を保持するには XLSX で保存してください";
    let id = reference.attr("r:id").ok_or(unsupported)?.to_owned();
    let drawing = target(package, part, &id, "drawing").ok_or(unsupported)?;
    let drawing_root = package.get(&drawing)?;
    let relationships = package.get(&relpath(&drawing))?;
    let mut picture_ids = std::collections::BTreeSet::new();
    let mut media_ids = std::collections::BTreeSet::new();
    for anchor in drawing_root.elements() {
        let picture = anchor.child_ns("pic", XDR).ok_or(unsupported)?;
        let image_id = picture
            .child_ns("nvPicPr", XDR)
            .and_then(|p| p.child_ns("cNvPr", XDR))
            .and_then(|p| p.attr("id"))
            .and_then(drawing_slot_number)
            .ok_or(unsupported)?;
        let media_id = picture
            .child_ns("blipFill", XDR)
            .and_then(|p| p.child_ns("blip", A))
            .and_then(|p| p.attr("r:embed"))
            .ok_or(unsupported)?;
        if !picture_ids.insert(image_id)
            || resolve_target(&relationships, &drawing, media_id, "image").is_none()
        {
            return Err(unsupported.into());
        }
        media_ids.insert(media_id);
    }
    let slots = DRAWING_SLOTS[0];
    let attrs = [
        "r:id", slots[0], slots[1], slots[2], slots[3], slots[4], slots[5],
    ];
    let referenced_pictures = slots
        .iter()
        .filter_map(|slot| reference.attr(slot).and_then(drawing_slot_number))
        .filter(|&id| id != 0)
        .collect::<std::collections::BTreeSet<_>>();
    if picture_ids.is_empty()
        || picture_ids != referenced_pictures
        || !plain_header_element(reference, &attrs, &[])
        || slots.iter().any(|slot| {
            reference
                .attr(slot)
                .is_some_and(|value| drawing_slot_number(value).is_none())
        })
        || !plain_header_image_drawing(&drawing_root)
        || relationships.elements().count() != media_ids.len()
        || relationships.elements().any(|link| {
            !link.attr("Id").is_some_and(|id| media_ids.contains(id))
                || !plain_header_element(link, &["Id", "Target", "Type", "TargetMode"], &[])
        })
    {
        return Err(unsupported.into());
    }
    let converted = drawing_as_vml(package, part, reference, print, removed)?;
    let settings = if chart {
        root.child_in_vocabulary_mut("printSettings")
            .ok_or(unsupported)?
    } else {
        &mut root
    };
    let namespace = settings.namespace_uri().ok_or(unsupported)?.to_owned();
    settings.remove_ns("drawingHF", &namespace);
    if chart {
        set_chart_header(settings, &converted.print);
    } else {
        let header = super::xlsx::header_footer_element(settings, &converted.print);
        super::xlsx::replace_ordered(settings, header);
    }
    let previous = write(package, part, settings, &converted)?;
    let previous_ids = [Some(id), previous];
    let ids = previous_ids.iter().flatten().map(String::as_str).collect();
    super::charts::remove_unused_drawing_assets(
        package,
        part,
        &ids,
        &root,
        &["drawing", "vmlDrawing"],
    )?;
    package.put(part, &root);
    Ok(Some(converted.print))
}

pub(super) fn set_chart_header(settings: &mut Element, print: &PrintSettings) {
    let mut header = super::xlsx::header_footer_element(settings, print);
    header.remove_attribute("scaleWithDoc");
    if let Some(old) = settings.child_in_vocabulary_mut("headerFooter") {
        *old = header;
    } else {
        settings.children.insert(0, super::Node::Element(header));
    }
}

fn plain_header_element(element: &Element, attrs: &[&str], children: &[(&str, &str)]) -> bool {
    element.attrs.iter().all(|(key, _)| {
        key == "xmlns"
            || key.starts_with("xmlns:")
            || attrs
                .iter()
                .any(|name| element.matches_attribute_name(key, name))
    }) && element.children.iter().all(|node| match node {
        super::Node::Text(text) => text.trim().is_empty(),
        super::Node::Element(child) => children.iter().any(|&(namespace, name)| {
            child.local() == name && child.namespace_uri() == Some(namespace)
        }),
        super::Node::Raw(_) => false,
    })
}

fn plain_header_image_drawing(root: &Element) -> bool {
    const PICTURE_LOCKS: &[&str] = &[
        "noGrp",
        "noSelect",
        "noRot",
        "noChangeAspect",
        "noMove",
        "noResize",
        "noEditPoints",
        "noAdjustHandles",
        "noChangeArrowheads",
        "noChangeShapeType",
        "noCrop",
    ];
    if root.local() != "wsDr" || root.namespace_uri() != Some(XDR) {
        return false;
    }
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        let (attrs, children): (&[&str], &[(&str, &str)]) =
            match (node.namespace_uri(), node.local()) {
                (Some(XDR), "wsDr") => (
                    &[],
                    &[
                        (XDR, "oneCellAnchor"),
                        (XDR, "absoluteAnchor"),
                        (XDR, "twoCellAnchor"),
                    ],
                ),
                (Some(XDR), "oneCellAnchor") => (
                    &[],
                    &[
                        (XDR, "from"),
                        (XDR, "ext"),
                        (XDR, "pic"),
                        (XDR, "clientData"),
                    ],
                ),
                (Some(XDR), "absoluteAnchor") => (
                    &[],
                    &[
                        (XDR, "pos"),
                        (XDR, "ext"),
                        (XDR, "pic"),
                        (XDR, "clientData"),
                    ],
                ),
                (Some(XDR), "twoCellAnchor")
                    if node.attr("editAs").is_none_or(|value| {
                        matches!(value, "twoCell" | "oneCell" | "absolute")
                    }) =>
                {
                    (
                        &["editAs"],
                        &[
                            (XDR, "from"),
                            (XDR, "to"),
                            (XDR, "pic"),
                            (XDR, "clientData"),
                        ],
                    )
                }
                (Some(XDR), "from" | "to") => (
                    &[],
                    &[(XDR, "col"), (XDR, "colOff"), (XDR, "row"), (XDR, "rowOff")],
                ),
                (Some(XDR), "col" | "colOff" | "row" | "rowOff")
                    if node.attrs.is_empty()
                        && node.elements().next().is_none()
                        && node.text().trim().parse::<i64>().is_ok() =>
                {
                    continue;
                }
                (Some(XDR), "pic") => (&[], &[(XDR, "nvPicPr"), (XDR, "blipFill"), (XDR, "spPr")]),
                (Some(XDR), "nvPicPr") => (&[], &[(XDR, "cNvPr"), (XDR, "cNvPicPr")]),
                (Some(XDR), "cNvPr") => (&["id", "name"], &[]),
                (Some(XDR), "cNvPicPr") => (&[], &[(A, "picLocks")]),
                (Some(A), "picLocks")
                    if PICTURE_LOCKS.iter().all(|name| {
                        node.attr(name).is_none_or(|value| {
                            matches!(value.trim(), "0" | "1" | "true" | "false")
                        })
                    }) =>
                {
                    (PICTURE_LOCKS, &[])
                }
                (Some(XDR), "clientData") => (&[], &[]),
                (Some(XDR), "ext") | (Some(A), "ext") => (&["cx", "cy"], &[]),
                (Some(XDR), "pos") | (Some(A), "off") => (&["x", "y"], &[]),
                (Some(XDR), "blipFill") => (&[], &[(A, "blip"), (A, "srcRect"), (A, "stretch")]),
                (Some(A), "blip")
                    if node.attr("cstate").is_none_or(|value| {
                        matches!(
                            value.trim(),
                            "email" | "screen" | "print" | "hqprint" | "none"
                        )
                    }) =>
                {
                    (
                        &["r:embed", "cstate"],
                        &[
                            (A, "grayscl"),
                            (A, "biLevel"),
                            (A, "lum"),
                            (A, "alphaModFix"),
                            (A, "alphaBiLevel"),
                            (A, "alphaInv"),
                            (A, "alphaCeiling"),
                            (A, "alphaFloor"),
                            (A, "alphaRepl"),
                            (A, "clrRepl"),
                            (A, "duotone"),
                            (A, "clrChange"),
                        ],
                    )
                }
                (Some(A), "grayscl" | "alphaInv" | "alphaCeiling" | "alphaFloor")
                    if super::pictures::can_flatten_blip_effect(node) =>
                {
                    (&[], &[])
                }
                (Some(A), "biLevel" | "alphaBiLevel")
                    if super::pictures::can_flatten_blip_effect(node) =>
                {
                    (&["thresh"], &[])
                }
                (Some(A), "lum") if super::pictures::can_flatten_blip_effect(node) => {
                    (&["bright", "contrast"], &[])
                }
                (Some(A), "alphaModFix") if super::pictures::can_flatten_blip_effect(node) => {
                    (&["amt"], &[])
                }
                (Some(A), "alphaRepl") if super::pictures::can_flatten_blip_effect(node) => {
                    (&["a"], &[])
                }
                (Some(A), "clrRepl" | "clrFrom" | "clrTo") if node.elements().count() == 1 => {
                    (&[], &[(A, "srgbClr")])
                }
                (Some(A), "duotone") if node.elements().count() == 2 => (&[], &[(A, "srgbClr")]),
                (Some(A), "clrChange")
                    if node.elements().count() == 2
                        && node
                            .attr("useA")
                            .is_none_or(|value| matches!(value, "0" | "1" | "true" | "false")) =>
                {
                    (&["useA"], &[(A, "clrFrom"), (A, "clrTo")])
                }
                (Some(A), "srgbClr")
                    if node.attr("val").is_some_and(|value| {
                        value.len() == 6 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                    }) =>
                {
                    (&["val"], &[])
                }
                (Some(A), "srcRect") => (&["l", "t", "r", "b"], &[]),
                (Some(A), "fillRect")
                    if ["l", "t", "r", "b"].iter().all(|name| {
                        node.attr(name)
                            .is_none_or(|value| value.parse::<i32>() == Ok(0))
                    }) =>
                {
                    (&["l", "t", "r", "b"], &[])
                }
                (Some(A), "stretch") => (&[], &[(A, "fillRect")]),
                (Some(XDR), "spPr") => (&[], &[(A, "xfrm"), (A, "prstGeom")]),
                (Some(A), "xfrm") => (&["rot", "flipH", "flipV"], &[(A, "off"), (A, "ext")]),
                (Some(A), "prstGeom") if node.attr("prst") == Some("rect") => {
                    (&["prst"], &[(A, "avLst")])
                }
                (Some(A), "avLst") => (&[], &[]),
                _ => return false,
            };
        if !plain_header_element(node, attrs, children)
            || !matches!(node.local(), "wsDr" | "duotone")
                && children.iter().any(|&(namespace, name)| {
                    node.elements()
                        .filter(|child| {
                            child.local() == name && child.namespace_uri() == Some(namespace)
                        })
                        .nth(1)
                        .is_some()
                })
        {
            return false;
        }
        pending.extend(node.elements());
    }
    true
}

pub(super) fn take_vml_for_xls(
    package: &mut Package,
    sheet_part: &str,
    chart: bool,
) -> crate::Result<Option<std::collections::BTreeMap<String, HeaderImageEdit>>> {
    let mut sheet = package.get(sheet_part)?;
    let owner = if chart {
        sheet.child_in_vocabulary_mut("printSettings")
    } else {
        Some(&mut sheet)
    };
    let Some(owner) = owner else {
        return Ok(None);
    };
    let Some(reference) = owner.child_in_vocabulary("legacyDrawingHF") else {
        return Ok(None);
    };
    let unsupported = "ヘッダー／フッター画像の書式を保持するには XLSX 形式で保存してください";
    let only_attrs = |element: &Element, known: &[&str]| {
        element.attrs.iter().all(|(key, _)| {
            key == "xmlns"
                || key.starts_with("xmlns:")
                || known
                    .iter()
                    .any(|canonical| element.matches_attribute_name(key, canonical))
        })
    };
    let is_space =
        |node: &super::Node| matches!(node, super::Node::Text(text) if text.trim().is_empty());
    if !only_attrs(reference, &["r:id"]) || !reference.children.iter().all(is_space) {
        return Err(unsupported.into());
    }
    let relation = reference.attr("r:id").ok_or(unsupported)?.to_owned();
    let drawing_part = target(package, sheet_part, &relation, "vmlDrawing").ok_or(unsupported)?;
    let mut drawing = package.get(&drawing_part)?;
    let relationships = package.get(&relpath(&drawing_part))?;
    let template = super::xml::parse(PICTURE_TEMPLATE)?.bytes();
    if !drawing
        .elements()
        .any(|element| super::xml::same_markup(&element.bytes(), &template))
    {
        return Err(unsupported.into());
    }
    let mut images = std::collections::BTreeMap::new();
    let mut image_ids = Vec::new();
    let shapes = drawing
        .elements()
        .filter(|element| element.namespace_uri() == Some(VML) && element.local() == "shape");
    for shape in shapes {
        let id = shape.attr("id").ok_or(unsupported)?;
        if !SLOTS.contains(&id)
            || !only_attrs(
                shape,
                &["id", "o:spid", "type", "style", "filled", "fillcolor"],
            )
            || shape.attr("type") != Some("#_x0000_t75")
        {
            return Err(unsupported.into());
        }
        let mut data = None;
        let mut fill_element = None;
        for node in shape.children.iter().filter(|node| !is_space(node)) {
            let super::Node::Element(element) = node else {
                return Err(unsupported.into());
            };
            match (element.namespace_uri(), element.local()) {
                (Some(VML), "imagedata") if data.is_none() => data = Some(element),
                (Some(VML), "fill")
                    if fill_element.is_none()
                        && only_attrs(element, &["on", "color", "type"])
                        && element.attr("type").is_none_or(|kind| kind == "solid")
                        && element.children.iter().all(is_space) =>
                {
                    fill_element = Some(element);
                }
                _ => return Err(unsupported.into()),
            }
        }
        let data = data.ok_or(unsupported)?;
        let mut style = std::collections::BTreeMap::new();
        for entry in shape
            .attr("style")
            .ok_or(unsupported)?
            .split(';')
            .filter(|s| !s.trim().is_empty())
        {
            let (name, value) = entry.split_once(':').ok_or(unsupported)?;
            if style
                .insert(name.trim().to_ascii_lowercase(), value.trim())
                .is_some()
            {
                return Err(unsupported.into());
            }
        }
        if !style.keys().all(|key| {
            matches!(
                key.as_str(),
                "position"
                    | "margin-left"
                    | "margin-top"
                    | "width"
                    | "height"
                    | "rotation"
                    | "flip"
            )
        }) || style
            .get("position")
            .is_some_and(|position| !position.eq_ignore_ascii_case("absolute"))
            || ["margin-left", "margin-top"].iter().any(|key| {
                style.get(*key).is_some_and(|value| {
                    let value =
                        value.trim_end_matches(|character: char| character.is_ascii_alphabetic());
                    !matches!(value.parse::<f32>(), Ok(value) if value == 0.)
                })
            })
        {
            return Err(unsupported.into());
        }
        let size = |key| crate::paper::measure(style.get(key).copied()?, Some("pt"));
        let angle = match style.get("rotation") {
            Some(value) => value
                .parse::<f32>()
                .ok()
                .filter(|angle| angle.is_finite())
                .ok_or(unsupported)?,
            None => 0.,
        };
        let mut flip = [false; 2];
        for axis in style
            .get("flip")
            .copied()
            .unwrap_or_default()
            .split_ascii_whitespace()
        {
            let index = match axis {
                "x" | "X" => 0,
                "y" | "Y" => 1,
                _ => return Err(unsupported.into()),
            };
            flip[index] = true;
        }
        let rotation = if flip[0] ^ flip[1] { -angle } else { angle }.rem_euclid(360.);
        let crop_attrs = ["cropleft", "croptop", "cropright", "cropbottom"];
        if !data.children.iter().all(is_space)
            || !only_attrs(
                data,
                &[
                    "o:relid",
                    "r:id",
                    "cropleft",
                    "croptop",
                    "cropright",
                    "cropbottom",
                    "grayscale",
                    "bilevel",
                    "chromakey",
                ],
            )
        {
            return Err(unsupported.into());
        }
        let mut crop = [0; 4];
        for (side, key) in crop_attrs.into_iter().enumerate() {
            if let Some(value) = data.attr(key) {
                let fraction = crop_fraction(value).ok_or(unsupported)?;
                crop[side] = (fraction * 65_536.).round() as i32;
            }
        }
        let image_id = vml_image_id(data).ok_or(unsupported)?;
        let media =
            resolve_target(&relationships, &drawing_part, image_id, "image").ok_or(unsupported)?;
        let bytes = package.parts.get(&media).ok_or(unsupported)?;
        let grayscale = vml_switch(data.attr("grayscale")).ok_or(unsupported)?;
        let bilevel = vml_switch(data.attr("bilevel")).ok_or(unsupported)?;
        let chromakey = match data.attr("chromakey") {
            Some(value) => Some(super::colors::vml_rgb(value).ok_or(unsupported)?),
            None => None,
        };
        let fill_property = |name, fallback| {
            fill_element
                .and_then(|fill| fill.attr(name))
                .or_else(|| shape.attr(fallback))
        };
        let fill = if vml_switch(fill_property("on", "filled")).ok_or(unsupported)? {
            let [r, g, b] = match fill_property("color", "fillcolor") {
                Some(color) => super::colors::vml_rgb(color).ok_or(unsupported)?,
                None => [255; 3],
            };
            [r, g, b, 255]
        } else {
            [0; 4]
        };
        let bake_padding = fill[3] != 0 && crop.iter().any(|&value| value < 0);
        let bytes = if grayscale || bilevel || chromakey.is_some() || bake_padding {
            use image::ImageEncoder;
            let mut raster = crate::pictures::decode_embedded(bytes)?;
            apply_vml_color(&mut raster, grayscale, bilevel, chromakey, fill);
            if bake_padding {
                let fractions = validated_header_crop(crop)?;
                raster = std::sync::Arc::new(pad_crop(&raster, fractions, fill, [false; 2]));
                crop = [0; 4];
            }
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(
                    &raster.pixels,
                    raster.width,
                    raster.height,
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(|error| error.to_string())?;
            png
        } else {
            bytes.clone()
        };
        render_header_bitmap(&bytes, crop, flip)?;
        let edit = HeaderImageEdit {
            data: bytes.into(),
            width: size("width").ok_or(unsupported)?,
            height: size("height").ok_or(unsupported)?,
            rotation,
            crop,
            flip,
        };
        if images.insert(id.to_owned(), edit).is_some() {
            return Err(unsupported.into());
        }
        image_ids.push(image_id.to_owned());
    }
    drawing.children.retain(|node| {
        !matches!(node, super::Node::Element(element)
        if element.namespace_uri() == Some(VML) && element.local() == "shape")
    });
    if images.is_empty()
        || !disposable_empty_picture_drawing(package, &drawing_part, &drawing, &image_ids)?
    {
        return Err(unsupported.into());
    }
    let namespace = owner.namespace_uri().ok_or(unsupported)?.to_owned();
    owner.remove_ns("legacyDrawingHF", &namespace);
    package.put(sheet_part, &sheet);
    finish_header_drawing_edit(package, sheet_part, &sheet, Some(relation))?;
    let rel_part = relpath(sheet_part);
    if let Ok(remaining) = package.get(&rel_part)
        && remaining
            .attrs
            .iter()
            .all(|(key, _)| key == "xmlns" || key.starts_with("xmlns:"))
        && remaining
            .children
            .iter()
            .all(|node| matches!(node, super::Node::Text(text) if text.trim().is_empty()))
    {
        package.parts.remove(&rel_part);
    }
    Ok(Some(images))
}

#[test]
fn inserted_header_png_preserves_alpha_when_applying_exif_orientation() {
    use image::ImageEncoder;
    let mut png = Vec::new();
    let mut encoder = image::codecs::png::PngEncoder::new(&mut png);
    // EXIF IFD0 orientation 2, a horizontal reflection.
    encoder
        .set_exif_metadata(
            b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x02\0\0\0\0\0\0\0".to_vec(),
        )
        .unwrap();
    encoder
        .write_image(
            &[255, 0, 0, 128, 0, 0, 255, 255],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    let mut sheet = Sheet::new("Sheet1");
    insert(&mut sheet, Variant::Ordinary, false, 0, png).unwrap();
    let header = &sheet.header_images["LH"];
    assert_eq!((header.width, header.height), (1.5, 0.75));
    let raster = crate::pictures::decode_embedded(&header.data).unwrap();
    assert_eq!(raster.pixels, [0, 0, 255, 255, 255, 0, 0, 128]);
}

#[test]
fn inserted_header_jpeg_applies_exif_rotation_before_sizing() {
    let mut jpeg = Vec::new();
    let rgb: Vec<_> = (0..128)
        .flat_map(|index| if index < 64 { [255, 0, 0] } else { [0, 0, 255] })
        .collect();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
        .encode(&rgb, 8, 16, image::ExtendedColorType::Rgb8)
        .unwrap();
    // EXIF IFD0 orientation 6, a clockwise quarter turn.
    jpeg.splice(
        2..2,
        *b"\xff\xe1\0\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0",
    );
    let mut sheet = Sheet::new("Sheet1");
    insert(&mut sheet, Variant::Ordinary, false, 0, jpeg).unwrap();
    let header = &sheet.header_images["LH"];
    assert_eq!((header.width, header.height), (12., 6.));
    let raster = crate::pictures::decode_embedded(&header.data).unwrap();
    assert_eq!((raster.width, raster.height), (16, 8));
    assert!(raster.pixels[2] > 220);
    assert!(raster.pixels[15 * 4] > 220);
}

#[test]
fn named_logo_keeps_its_inline_slot_when_saved_and_printed() {
    use crate::layout::{Draw, TextEngine, pages};
    use crate::model::{Content, Document, Kind, new_chart_id};
    use image::ImageEncoder;

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[75, 80, 190, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else { unreachable!() };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "明細".into();
    sheet.print.header = "&L見積&[図]書&R&[Page]".into();
    insert(sheet, Variant::Ordinary, false, 0, png.clone()).unwrap();
    assert_eq!(sheet.print.header, "&L見積&[図]書&R&[Page]");
    book.recalculate();
    let mut engine = TextEngine::default();
    for ext in ["xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!("wxele-logo-{}.{ext}", new_chart_id()));
        crate::formats::save(&mut book.clone(), &path).unwrap();
        let reopened = crate::formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(ss) = &reopened.content else { unreachable!() };
        assert_eq!(ss[0].print.header, "&L見積&G書&R&P", "{ext}");
        for doc in [&book, &reopened] {
            let output = pages(doc, &mut engine).unwrap();
            let draws = &output[0].draws;
            let logos = draws.iter().filter(|d| matches!(d, Draw::Image { .. })).count();
            assert_eq!(logos, 1, "{ext}");
        }
    }
    let Content::Sheets(sheets) = &mut book.content else { unreachable!() };
    let sheet = &mut sheets[0];
    assert!(remove(sheet, None, &[], Variant::Ordinary, false, 0).unwrap());
    assert_eq!(sheet.print.header, "&L見積書&R&[Page]");
    sheet.print.header = format!("&L&[Picture]{}", "a".repeat(251));
    insert(sheet, Variant::Ordinary, false, 0, png.clone()).unwrap();
    sheet.print.header.push('a');
    assert!(insert(sheet, Variant::Ordinary, false, 0, png).is_err());
}

#[test]
fn inserted_header_picture_uses_embedded_horizontal_and_vertical_density() {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[255; 8 * 8 * 4], 8, 8, image::ExtendedColorType::Rgba8)
        .unwrap();
    let mut sheet = Sheet::new("Sheet1");
    insert(&mut sheet, Variant::Ordinary, false, 0, png.clone()).unwrap();
    assert_eq!(
        (
            sheet.header_images["LH"].width,
            sheet.header_images["LH"].height
        ),
        (6., 6.)
    );
    // pHYs after IHDR: 3,780 horizontal and 7,560 vertical pixels per metre.
    png.splice(
        33..33,
        *b"\0\0\0\x09pHYs\0\0\x0e\xc4\0\0\x1d\x88\x01\xd7\x87\x13\x3b",
    );
    insert(&mut sheet, Variant::Ordinary, false, 0, png).unwrap();
    let image = &sheet.header_images["LH"];
    assert!((image.width - 6.).abs() < 0.002);
    assert!((image.height - 3.).abs() < 0.002);
}

#[test]
fn replacing_a_header_picture_keeps_only_live_vml_parts() {
    use crate::model::{Document, Kind};
    use image::ImageEncoder;

    let mut package = super::xlsx::write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = package.get(part).unwrap();
    let mut sheet = Sheet::new("Sheet1");
    for red in [12, 78, 140] {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[red, 34, 56, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        insert(&mut sheet, Variant::Ordinary, false, 0, png).unwrap();
        write(&mut package, part, &mut worksheet, &sheet).unwrap();
        package.put(part, &worksheet);
        worksheet = package.get(part).unwrap();
        let images = read(&package, part);
        let image = images.vml[Variant::Ordinary as usize][0].as_ref().unwrap();
        assert_eq!(image.image.pixels, [red, 34, 56, 255]);
        assert_eq!(
            package
                .parts
                .keys()
                .filter(|name| name.ends_with(".vml"))
                .count(),
            1
        );
        assert_eq!(
            package
                .parts
                .keys()
                .filter(|name| name.starts_with("xl/media/"))
                .count(),
            1
        );
    }
    assert!(remove(&mut sheet, None, &[], Variant::Ordinary, false, 0).unwrap());
    write(&mut package, part, &mut worksheet, &sheet).unwrap();
    package.put(part, &worksheet);
    assert!(
        package
            .get(part)
            .unwrap()
            .child_in_vocabulary("legacyDrawingHF")
            .is_none()
    );
    assert!(!package.parts.keys().any(|name| name.ends_with(".vml")
        || name.ends_with(".vml.rels")
        || name.starts_with("xl/media/")));
}

#[test]
fn inherited_even_picture_replaces_the_previous_media_reference() {
    use crate::model::{Document, Kind};
    use image::ImageEncoder;

    let mut package = super::xlsx::write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = package.get(part).unwrap();
    let mut sheet = Sheet::new("Sheet1");
    for (variant, red) in [(Variant::Ordinary, 12), (Variant::Even, 78)] {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[red, 34, 56, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        insert(&mut sheet, variant, false, 0, png).unwrap();
    }
    write(&mut package, part, &mut worksheet, &sheet).unwrap();
    package.put(part, &worksheet);
    assert_eq!(
        read(&package, part).vml[Variant::Even as usize][0]
            .as_ref()
            .unwrap()
            .image
            .pixels[0],
        78
    );

    sheet.header_images.clear();
    sheet.inherited_even_images[0] = true;
    write(&mut package, part, &mut worksheet, &sheet).unwrap();
    package.put(part, &worksheet);
    let images = read(&package, part);
    for variant in [Variant::Ordinary, Variant::Even] {
        assert_eq!(
            images.vml[variant as usize][0]
                .as_ref()
                .unwrap()
                .image
                .pixels[0],
            12
        );
    }
    assert_eq!(
        package
            .parts
            .keys()
            .filter(|name| name.starts_with("xl/media/"))
            .count(),
        1
    );
}

#[test]
fn preview_does_not_revive_replaced_drawingml_picture_when_marker_is_removed() {
    use image::ImageEncoder;

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[12, 34, 56, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    let mut images = HeaderImages::default();
    let source = InlineImage {
        width: 1.,
        height: 1.,
        rotation: 0.,
        effect_padding: [0.; 4],
        image: crate::pictures::decode_embedded(&png).unwrap(),
    };
    images.drawing[Variant::Ordinary as usize][0] = Some(source.clone());
    images.drawing[Variant::Ordinary as usize][1] = Some(source);
    let mut sheet = Sheet::new("Sheet1");
    insert(&mut sheet, Variant::Ordinary, false, 0, png).unwrap();
    images.apply_edits(&sheet);
    let section = |value| images.section(Variant::Ordinary, Variant::Ordinary, 0, value);
    let (shown, standalone) = section(&sheet.print.header);
    assert!(shown[0].is_some() && !standalone[0]);
    let (shown, standalone) = section("");
    assert!(shown[0].is_none() && !standalone[0]);
    assert!(shown[1].is_some() && standalone[1]);
}

#[test]
fn editing_header_pictures_preserves_foreign_drawing_references() {
    use crate::model::{Document, Kind};
    use image::ImageEncoder;

    let mut package = super::xlsx::write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = super::xml::parse(
        br#"<s:worksheet xmlns:s="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:e="urn:test"><e:legacyDrawingHF/><e:drawingHF lho="11" cho="12"/><s:drawingHF cho=" 23 " rho=" 000 "/></s:worksheet>"#,
    )
    .unwrap();
    package.put(part, &worksheet);
    let mut sheet = Sheet::new("Sheet1");
    sheet.source_part = Some(part.into());
    assert!(!remove(&mut sheet, Some(&package), &[], Variant::Ordinary, false, 0).unwrap());
    assert!(!remove(&mut sheet, Some(&package), &[], Variant::Ordinary, false, 2).unwrap());
    assert!(remove(&mut sheet, Some(&package), &[], Variant::Ordinary, false, 1).unwrap());
    worksheet
        .child_in_vocabulary_mut("drawingHF")
        .unwrap()
        .set("lho", "24");

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[12, 34, 56, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    insert(&mut sheet, Variant::Ordinary, false, 0, png).unwrap();
    write(&mut package, part, &mut worksheet, &sheet).unwrap();
    package.put(part, &worksheet);

    let reopened = package.get(part).unwrap();
    let foreign = reopened.child_ns("drawingHF", "urn:test").unwrap();
    assert_eq!(foreign.attr("lho"), Some("11"));
    assert_eq!(foreign.attr("cho"), Some("12"));
    assert!(reopened.child_ns("legacyDrawingHF", "urn:test").is_some());
    let drawing = reopened.child_in_vocabulary("drawingHF").unwrap();
    assert_eq!(drawing.attr("lho"), None);
    assert_eq!(drawing.attr("cho"), None);
    assert_eq!(drawing.attr("rho"), Some(" 000 "));
    let converted =
        drawing_as_vml(&package, part, drawing, &sheet.print, &Default::default()).unwrap();
    assert!(converted.header_images.is_empty());
    assert!(read(&package, part).vml[Variant::Ordinary as usize][0].is_some());
}

#[test]
fn shared_vml_picture_survives_removing_one_header_slot() {
    use crate::model::{Document, Kind};
    use image::ImageEncoder;
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut package = super::xlsx::write(&Document::new(Kind::Spreadsheet)).unwrap();
    let mut worksheet = package.get(part).unwrap();
    let mut sheet = Sheet::new("Sheet1");
    sheet.source_part = Some(part.into());
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[12, 34, 56, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    for align in 0..2 {
        insert(&mut sheet, Variant::Ordinary, false, align, png.clone()).unwrap();
    }
    sheet.header_images.get_mut("CH").unwrap().width = 30.;
    write(&mut package, part, &mut worksheet, &sheet).unwrap();
    package.put(part, &worksheet);
    let media_count = |package: &Package| {
        package
            .parts
            .keys()
            .filter(|name| name.starts_with("xl/media/"))
            .count()
    };
    assert_eq!(media_count(&package), 1);
    sheet.header_images.clear();
    insert(&mut sheet, Variant::Ordinary, false, 2, png).unwrap();
    sheet.header_images.get_mut("RH").unwrap().flip[0] = true;
    write(&mut package, part, &mut worksheet, &sheet).unwrap();
    package.put(part, &worksheet);
    assert_eq!(media_count(&package), 1);
    let before = read(&package, part);
    let raster = |slot: usize| &before.vml[0][slot].as_ref().unwrap().image;
    assert!(std::sync::Arc::ptr_eq(raster(0), raster(1)));
    assert!(!std::sync::Arc::ptr_eq(raster(0), raster(2)));
    sheet.header_images.clear();
    assert!(remove(&mut sheet, Some(&package), &[], Variant::Ordinary, false, 0).unwrap());
    write(&mut package, part, &mut worksheet, &sheet).unwrap();
    package.put(part, &worksheet);
    assert_eq!(media_count(&package), 1);
    let images = read(&package, part);
    assert!(images.vml[0][0].is_none());
    let remaining = images.vml[0][1].as_ref().unwrap();
    assert_eq!(remaining.width, 30.);
    assert_eq!(remaining.image.pixels, [12, 34, 56, 255]);
    assert_eq!(
        images.vml[0][2].as_ref().unwrap().image.pixels,
        remaining.image.pixels
    );
}

#[test]
fn worksheet_drawingml_footer_roundtrips_as_an_xls_picture() {
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
    use crate::model::{Content, Document, Kind, Sheet, new_chart_id};
    use image::ImageEncoder;
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let owner = "xl/worksheets/wxele-sheet1.xml";
    let drawing = "xl/drawings/footer.xml";
    let media = "xl/media/footer.png";
    let original = Document::new(Kind::Spreadsheet);
    let mut package = super::xlsx::write(&original).unwrap();
    let drawing_id = add_relationship(&mut package, owner, drawing, "drawing").unwrap();
    let image_id = add_relationship(&mut package, drawing, media, "image").unwrap();
    let rgba = [31, 71, 141, 255];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    package.parts.insert(media.into(), png);
    let mut sheet = package.get(owner).unwrap();
    sheet.ensure_namespace("r", R);
    sheet.push(
        sheet
            .new_child("drawingHF")
            .with("r:id", &drawing_id)
            .with("rfo", "1"),
    );
    package.put(owner, &sheet);
    let path = std::env::temp_dir().join(format!("wxele-worksheet-footer-{}.xls", new_chart_id()));
    let extent = r#"<xdr:ext cx="381000" cy="190500"/>"#;
    let marker = "<xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff>";
    for (anchor, placement, properties, effects, visible) in [
        (
            "oneCellAnchor",
            format!("<xdr:from>{marker}</xdr:from>{extent}"),
            "",
            r#"<a:grayscl/><a:clrRepl><a:srgbClr val="179ABC"/></a:clrRepl>"#,
            true,
        ),
        (
            "absoluteAnchor",
            format!(r#"<xdr:pos x="12700" y="25400"/>{extent}"#),
            "",
            r#"<a:biLevel thresh="70000"/><a:duotone><a:srgbClr val="19282D"/><a:srgbClr val="F0EAD0"/></a:duotone><a:alphaModFix amt="50000"/>"#,
            true,
        ),
        (
            "twoCellAnchor",
            format!("<xdr:from>{marker}</xdr:from><xdr:to>{marker}</xdr:to>"),
            r#"<xdr:spPr><a:xfrm><a:ext cx="381000" cy="190500"/></a:xfrm></xdr:spPr>"#,
            r#"<a:clrChange useA="0"><a:clrFrom><a:srgbClr val="1F478D"/></a:clrFrom><a:clrTo><a:srgbClr val="FFE100"/></a:clrTo></a:clrChange>"#,
            true,
        ),
        (
            "oneCellAnchor",
            format!("<xdr:from>{marker}</xdr:from>{extent}"),
            "",
            r#"<a:alphaModFix amt="0"/>"#,
            false,
        ),
    ] {
        let drawing_xml = format!(
            r#"<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}" xmlns:r="{R}"><xdr:{anchor}>{placement}<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="1"/><xdr:cNvPicPr><a:picLocks noChangeAspect="1" noCrop="true"/></xdr:cNvPicPr></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="{image_id}" cstate="print">{effects}</a:blip></xdr:blipFill>{properties}</xdr:pic><xdr:clientData/></xdr:{anchor}></xdr:wsDr>"#
        );
        package
            .parts
            .insert(drawing.into(), drawing_xml.into_bytes());
        let mut doc = super::xlsx::read(package.clone()).unwrap();
        let images = read(&package, owner);
        let pixels = &images.drawing[0][5].as_ref().unwrap().image.pixels;
        assert_ne!(*pixels, rgba, "{anchor}");
        let mut workbook = doc.clone();
        let Content::Sheets(sheets) = &mut workbook.content else {
            unreachable!()
        };
        let mut body = Sheet::new("明細");
        body.ensure_cell(1, 1).input = "印刷".into();
        sheets.push(body);
        workbook.recalculate();
        let output = pages_for(&workbook, &mut TextEngine::default(), PrintScope::Workbook).unwrap();
        assert_eq!(output.len(), if visible { 2 } else { 1 }, "{anchor}");
        assert_eq!(
            output[0].draws.iter().any(
                |draw| matches!(draw, Draw::Image { image, .. } if &image.pixels == pixels)
            ),
            visible,
            "{anchor}"
        );
        assert_eq!(output.last().unwrap().label, "明細");
        crate::formats::save(&mut doc, &path).unwrap_or_else(|error| panic!("{anchor}: {error}"));
        let reopened = crate::formats::open(&path).unwrap();
        let pages = pages_for(&reopened, &mut TextEngine::default(), PrintScope::Sheet(0)).unwrap();
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { image, w, h, y, .. }
            if &image.pixels == pixels && *w == 30. && *h == 15. && *y > pages[0].height / 2.)),
            "{anchor}"
        );
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn embedded_chart_header_drawing_can_be_printed_and_removed_without_header_text() {
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
    use crate::model::{ChartPrintHeaderVariant, ChartPrintOption, Content, Document, Kind};
    use image::ImageEncoder;
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    let owner = "xl/charts/wxele-chart0-0.xml";
    let drawing = "xl/drawings/header-chart.xml";
    let media = "xl/media/header-chart.png";
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (row, col, value) in [(1, 1, "地域"), (1, 2, "件数"), (2, 1, "東京"), (2, 2, "3")] {
        sheets[0].ensure_cell(row, col).set_user_input(value.into());
    }
    sheets[0].charts.push(
        serde_json::from_value(serde_json::json!({"title":"集計", "kind":"棒", "range":"A1:B2", "legend_position":"Right"}))
            .unwrap(),
    );
    doc.recalculate();
    let mut package = super::xlsx::write(&doc).unwrap();
    let drawing_id = add_relationship(&mut package, owner, drawing, "drawing").unwrap();
    let image_id = add_relationship(&mut package, drawing, media, "image").unwrap();
    let drawing_xml = format!(
        r#"<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}" xmlns:r="{R}"><xdr:oneCellAnchor><xdr:ext cx="254000" cy="127000"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="7"/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="{image_id}"/></xdr:blipFill></xdr:pic></xdr:oneCellAnchor></xdr:wsDr>"#
    );
    let mut chart_xml = package.get(owner).unwrap();
    chart_xml.ensure_namespace("r", R);
    super::charts::ensure_chart_print_settings(&mut chart_xml);
    let settings = chart_xml.child_ns_mut("printSettings", C).unwrap();
    settings.push(
        settings
            .new_child("drawingHF")
            .with("r:id", &drawing_id)
            .with("lho", "7"),
    );
    package
        .parts
        .insert(drawing.into(), drawing_xml.into_bytes());
    package.put(owner, &chart_xml);
    let rgba = [12, 34, 56, 255];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    package.parts.insert(media.into(), png);
    let doc = super::xlsx::read(package).unwrap();
    let pages = pages_for(
        &doc,
        &mut TextEngine::default(),
        PrintScope::Chart { sheet: 0, chart: 0 },
    )
    .unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { image, .. } if image.pixels == rgba))
    );
    let xls = std::env::temp_dir().join(format!(
        "wxele-chart-drawing-header-{}.xls",
        crate::model::new_chart_id()
    ));
    crate::formats::save(&mut doc.clone(), &xls).unwrap();
    let reopened = crate::formats::open(&xls).unwrap();
    std::fs::remove_file(xls).unwrap();
    let printed = pages_for(
        &reopened,
        &mut TextEngine::default(),
        PrintScope::Chart { sheet: 0, chart: 0 },
    )
    .unwrap();
    assert!(
        printed[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { image, .. } if image.pixels == rgba))
    );
    let removed = super::charts::edit_chart_print_picture(
        &doc,
        0,
        (0, false),
        (ChartPrintHeaderVariant::Ordinary, false, 0),
        None,
    )
    .unwrap()
    .unwrap();
    let inherited = super::charts::edit_chart_print_option(
        &doc,
        0,
        (0, false),
        ChartPrintOption::InheritSheetHeader,
    )
    .unwrap()
    .unwrap();
    for edited in [removed, inherited] {
        let package = edited.package.as_deref().unwrap();
        assert!(!package.parts.contains_key(drawing));
        assert!(!package.parts.contains_key(media));
        let pages = pages_for(
            &edited,
            &mut TextEngine::default(),
            PrintScope::Chart { sheet: 0, chart: 0 },
        )
        .unwrap();
        assert!(
            !pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { image, .. } if image.pixels == rgba))
        );
    }
}

#[test]
fn deleting_the_last_modern_header_picture_releases_only_unshared_drawings() {
    use crate::model::{Document, Kind};

    let part = "xl/worksheets/wxele-sheet1.xml";
    let target = "xl/drawings/print-header.xml";
    for shared in [false, true] {
        let mut package = super::xlsx::write(&Document::new(Kind::Spreadsheet)).unwrap();
        let mut worksheet = package.get(part).unwrap();
        let relation = add_relationship(&mut package, part, target, "drawing").unwrap();
        package.parts.insert(target.into(), b"<drawing/>".to_vec());
        worksheet.push(
            worksheet
                .new_child("drawingHF")
                .with("r:id", &relation)
                .with("lho", "7")
                .with("cho", " 000 "),
        );
        if shared {
            worksheet.push(worksheet.new_child("drawing").with("r:id", &relation));
        }
        package.put(part, &worksheet);
        let mut sheet = Sheet::new("Sheet1");
        sheet.source_part = Some(part.into());
        assert!(remove(&mut sheet, Some(&package), &[], Variant::Ordinary, false, 0).unwrap());
        write(&mut package, part, &mut worksheet, &sheet).unwrap();
        assert!(worksheet.child_in_vocabulary("drawingHF").is_none());
        assert_eq!(package.parts.contains_key(target), shared);
    }
}

fn next_shape_id(drawing: &Element) -> String {
    (1025..)
        .map(|n| format!("_x0000_s{n}"))
        .find(|id| {
            !drawing
                .elements()
                .any(|shape| shape.attr("o:spid") == Some(id.as_str()))
        })
        .unwrap()
}

pub(super) fn unique_part(package: &Package, prefix: &str, extension: &str) -> String {
    (1..)
        .map(|index| format!("{prefix}{index}.{extension}"))
        .find(|part| {
            !package.parts.contains_key(part) && !package.parts.contains_key(&relpath(part))
        })
        .unwrap()
}

pub(super) fn add_relationship(
    package: &mut Package,
    from: &str,
    to: &str,
    kind: &str,
) -> crate::Result<String> {
    add_relationship_with_type(
        package,
        from,
        to,
        &format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}"),
    )
}

pub(super) fn add_relationship_with_type(
    package: &mut Package,
    from: &str,
    to: &str,
    kind: &str,
) -> crate::Result<String> {
    let path = relpath(from);
    let mut relationships = if package.parts.contains_key(&path) {
        package.get(&path)?
    } else {
        Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        )
    };
    let id = (1..)
        .map(|index| format!("rId{index}"))
        .find(|id| {
            !relationships
                .elements()
                .any(|rel| rel.attr("Id") == Some(id.as_str()))
        })
        .unwrap();
    relationships.push(
        relationships
            .new_child("Relationship")
            .with("Id", &id)
            .with("Type", kind)
            .with("Target", &format!("/{to}")),
    );
    package.put(&path, &relationships);
    Ok(id)
}

fn header_drawing_reference<'a>(root: &'a Element, name: &str) -> Option<&'a Element> {
    let namespace = root.namespace_uri()?;
    root.child_ns(name, namespace).or_else(|| {
        root.child_ns("printSettings", namespace)?
            .child_ns(name, namespace)
    })
}

pub(crate) fn read(package: &Package, sheet: &str) -> HeaderImages {
    let Some(sheet_xml) = package.get(sheet).ok() else {
        return HeaderImages::default();
    };
    let mut images = HeaderImages::default();
    if let Some(reference) = header_drawing_reference(&sheet_xml, "legacyDrawingHF") {
        read_vml(package, sheet, reference, &mut images.vml);
    }
    if let Some(reference) = header_drawing_reference(&sheet_xml, "drawingHF") {
        read_drawing(package, sheet, reference, &mut images.drawing);
    }
    images
}

pub(super) fn drawing_as_vml(
    package: &Package,
    source_part: &str,
    reference: &Element,
    print: &PrintSettings,
    removed: &std::collections::BTreeSet<String>,
) -> crate::Result<Sheet> {
    use image::ImageEncoder;
    let images = read(package, source_part);
    let mut sheet = Sheet::new("");
    sheet.print = print.clone();
    // Freeze inherited even-page text before changing the ordinary slots.
    for variant in [Variant::Even, Variant::First, Variant::Ordinary] {
        let index = variant as usize;
        for (slot, &key) in DRAWING_SLOTS[index].iter().enumerate() {
            if reference
                .attr(key)
                .is_none_or(|id| drawing_slot_number(id) == Some(0))
            {
                continue;
            }
            let footer = slot >= 3;
            let align = slot % 3;
            let (id, _) = slot_id(variant, footer, align)?;
            if removed.contains(&id) {
                continue;
            }
            let inherited = inherits_even_text(&sheet.print, variant, footer);
            let text_variant = if inherited {
                Variant::Ordinary
            } else {
                variant
            };
            let value = match (text_variant, sheet.print.header_footer_variants.as_ref()) {
                (Variant::First, Some(v)) => {
                    if footer {
                        &v.first_footer
                    } else {
                        &v.first_header
                    }
                }
                (Variant::Even, Some(v)) => {
                    if footer {
                        &v.even_footer
                    } else {
                        &v.even_header
                    }
                }
                _ => {
                    if footer {
                        &sheet.print.footer
                    } else {
                        &sheet.print.header
                    }
                }
            };
            if crate::header_footer::has_picture_at(value, align)
                && images.vml[text_variant as usize][slot].is_some()
            {
                continue;
            }
            let image = images.drawing[index][slot]
                .as_ref()
                .ok_or("DrawingML のヘッダー画像を読み込めません")?;
            if matches!(variant, Variant::Ordinary)
                && inherits_even_text(&sheet.print, Variant::Even, footer)
            {
                snapshot_even_images(&mut sheet, Variant::Even, footer, usize::MAX);
                editable_text(&mut sheet.print, Variant::Even, footer, false);
            }
            snapshot_even_images(&mut sheet, variant, footer, align);
            let value = editable_text(&mut sheet.print, variant, footer, false);
            if !crate::header_footer::has_picture_at(value, align) {
                value.push_str(["&L&G", "&C&G", "&R&G"][align]);
            }
            if crate::header_footer::field_codes(value).encode_utf16().count() > 255 {
                return Err("画像を含むヘッダー/フッターは255 UTF-16単位以内にしてください".into());
            }
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(
                    &image.image.pixels,
                    image.image.width,
                    image.image.height,
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(|error| error.to_string())?;
            sheet.header_images.insert(
                id,
                HeaderImageEdit {
                    data: png.into(),
                    width: image.width,
                    height: image.height,
                    rotation: image.rotation,
                    crop: [0; 4],
                    flip: [false; 2],
                },
            );
        }
    }
    Ok(sheet)
}

fn read_vml(package: &Package, sheet: &str, reference: &Element, images: &mut Slots) {
    let drawing = || {
        let id = reference.attr("r:id")?;
        let part = target(package, sheet, id, "vmlDrawing")?;
        let xml = package.get(&part).ok()?;
        let relationships = package.get(&relpath(&part)).ok()?;
        Some((part, xml, relationships))
    };
    let Some((part, xml, relationships)) = drawing() else {
        return;
    };
    let mut rasters = VmlRasters::new();
    for shape in xml
        .elements()
        .filter(|shape| shape.local() == "shape" && shape.namespace_uri() == Some(VML))
    {
        let Some((variant, slot)) = shape.attr("id").and_then(image_slot) else {
            continue;
        };
        let template = shape
            .attr("type")
            .and_then(|id| id.strip_prefix('#'))
            .and_then(|id| {
                xml.elements().find(|element| {
                    element.namespace_uri() == Some(VML)
                        && element.local() == "shapetype"
                        && element.attr("id") == Some(id)
                })
            });
        images[variant as usize][slot] = read_image(
            package,
            &part,
            &relationships,
            shape,
            template,
            &mut rasters,
        );
    }
}

fn read_drawing(package: &Package, sheet: &str, reference: &Element, images: &mut Slots) {
    let drawing = || {
        let part = target(package, sheet, reference.attr("r:id")?, "drawing")?;
        let xml = package.get(&part).ok()?;
        let relationships = package.get(&relpath(&part)).ok()?;
        Some((part, xml, relationships))
    };
    let Some((part, xml, relationships)) = drawing() else {
        return;
    };
    let pictures: std::collections::BTreeMap<_, _> = xml
        .elements()
        .filter_map(|anchor| {
            let picture = anchor.child_ns("pic", XDR)?;
            let id = picture
                .child_ns("nvPicPr", XDR)?
                .child_ns("cNvPr", XDR)?
                .attr("id")?
                .trim()
                .parse::<u32>()
                .ok()?;
            Some((id, (anchor, picture)))
        })
        .collect();
    let mut decoded = std::collections::BTreeMap::new();
    let theme = super::shapes::theme(package);
    for (slots, keys) in images.iter_mut().zip(DRAWING_SLOTS) {
        for (slot, key) in slots.iter_mut().zip(keys) {
            let Some(id) = reference
                .attr(key)
                .and_then(drawing_slot_number)
                .filter(|&id| id != 0)
            else {
                continue;
            };
            if let Some(&(anchor, picture)) = pictures.get(&id) {
                *slot = decoded
                    .entry(id)
                    .or_insert_with(|| {
                        read_drawing_image(package, &part, &relationships, anchor, picture, &theme)
                    })
                    .clone();
            }
        }
    }
}

fn read_drawing_image(
    package: &Package,
    part: &str,
    relationships: &Element,
    anchor: &Element,
    picture: &Element,
    theme: &std::collections::BTreeMap<String, [u8; 3]>,
) -> Option<InlineImage> {
    let transform = picture
        .child_ns("spPr", XDR)
        .and_then(|p| p.child_ns("xfrm", A));
    let ext = transform
        .and_then(|t| t.child_ns("ext", A))
        .or_else(|| anchor.child_ns("ext", XDR))?;
    let size = |name| {
        ext.attr(name)?
            .trim()
            .parse::<i64>()
            .ok()
            .map(|emu| (emu as f64 / 12_700.) as f32)
    };
    let [width, height] = [size("cx")?, size("cy")?];
    if !crate::paper::valid([width, height]) {
        return None;
    }
    let fill = picture.child_ns("blipFill", XDR)?;
    let blip = fill.child_ns("blip", A)?;
    let id = blip.attr("r:embed")?;
    let media = resolve_target(relationships, part, id, "image")?;
    let crop = super::pictures::picture_crop(fill.child_ns("srcRect", A));
    let flip =
        |name| transform.is_some_and(|t| matches!(t.attr(name).map(str::trim), Some("1" | "true")));
    let rotation = transform
        .and_then(|t| t.attr("rot"))
        .and_then(|angle| angle.trim().parse::<i64>().ok())
        .map_or(0., |angle| angle.rem_euclid(21_600_000) as f32 / 60_000.);
    let effects = super::pictures::blip_color_effects_with_theme(blip, theme);
    let image = crate::pictures::decode_with_effects(
        package.parts.get(&media)?,
        crop,
        [flip("flipH"), flip("flipV")],
        |image| effects.apply(image),
    )
    .ok()?;
    Some(InlineImage {
        width,
        height,
        rotation,
        effect_padding: [0.; 4],
        image,
    })
}

fn image_slot(id: &str) -> Option<(Variant, usize)> {
    let (base, variant) = if let Some(base) = id.strip_suffix("FIRST") {
        (base, Variant::First)
    } else if let Some(base) = id.strip_suffix("EVEN") {
        (base, Variant::Even)
    } else {
        (id, Variant::Ordinary)
    };
    SLOTS
        .iter()
        .position(|slot| *slot == base)
        .map(|slot| (variant, slot))
}

fn target(package: &Package, part: &str, id: &str, kind: &str) -> Option<String> {
    resolve_target(&package.get(&relpath(part)).ok()?, part, id, kind)
}

fn resolve_target(rels: &Element, part: &str, id: &str, kind: &str) -> Option<String> {
    let relationship = rels.elements().find(|rel| {
        rel.attr("Id") == Some(id)
            && rel.attr("TargetMode") != Some("External")
            && rel.attr("Type").and_then(|uri| uri.rsplit('/').next()) == Some(kind)
    })?;
    resolve_part(part, relationship.attr("Target")?).ok()
}

#[derive(PartialEq, Eq, Hash)]
struct VmlRasterKey {
    media: String,
    crop: [u32; 4],
    flip: [bool; 2],
    grayscale: bool,
    bilevel: bool,
    chromakey: Option<[u8; 3]>,
    fill: [u8; 4],
}

type VmlRasters =
    std::collections::HashMap<VmlRasterKey, Option<std::sync::Arc<crate::pictures::RasterImage>>>;

fn read_image(
    package: &Package,
    part: &str,
    relationships: &Element,
    shape: &Element,
    template: Option<&Element>,
    rasters: &mut VmlRasters,
) -> Option<InlineImage> {
    let style = shape.attr("style")?;
    let property = |name: &str| {
        style
            .split(';')
            .filter_map(|item| item.split_once(':'))
            .filter(|(key, _)| key.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
            .next_back()
    };
    let width = crate::paper::measure(property("width")?, Some("pt"))?;
    let height = crate::paper::measure(property("height")?, Some("pt"))?;
    let flip = property("flip").unwrap_or_default();
    let [flip_x, flip_y] = ["x", "y"].map(|axis| {
        flip.split_ascii_whitespace()
            .any(|value| value.eq_ignore_ascii_case(axis))
    });
    let angle = property("rotation")
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(0.);
    // VML flips after rotation. Moving a single reflection before rotation
    // lets the raster decoder perform it, with the opposite rotation angle.
    let rotation = if flip_x ^ flip_y { -angle } else { angle }.rem_euclid(360.);
    let data = shape.child_ns("imagedata", VML)?;
    let id = vml_image_id(data)?;
    let media = resolve_target(relationships, part, id, "image")?;
    let bytes = package.parts.get(&media)?;
    let crop = ["cropleft", "croptop", "cropright", "cropbottom"]
        .map(|name| data.attr(name).and_then(crop_fraction).unwrap_or(0.));
    let bilevel = vml_switch(data.attr("bilevel")).unwrap_or(false);
    let grayscale = vml_switch(data.attr("grayscale")).unwrap_or(false);
    let chromakey = data.attr("chromakey").and_then(super::colors::vml_rgb);
    let fill = vml_fill(shape, template);
    let key = VmlRasterKey {
        media,
        crop: crop.map(f32::to_bits),
        flip: [flip_x, flip_y],
        grayscale,
        bilevel,
        chromakey,
        fill,
    };
    let adjust_color = |image: &mut std::sync::Arc<crate::pictures::RasterImage>| {
        apply_vml_color(image, grayscale, bilevel, chromakey, fill);
    };
    let image = rasters
        .entry(key)
        .or_insert_with(|| {
            Some(if crop[0] + crop[2] >= 1. || crop[1] + crop[3] >= 1. {
                std::sync::Arc::new(crate::pictures::RasterImage {
                    width: 1,
                    height: 1,
                    pixels: vec![0; 4],
                })
            } else if crop.iter().any(|value| *value < 0.) {
                let mut original = crate::pictures::decode_embedded(bytes).ok()?;
                adjust_color(&mut original);
                std::sync::Arc::new(pad_crop(&original, crop, fill, [flip_x, flip_y]))
            } else {
                let mut image =
                    crate::pictures::decode_with_options(bytes, crop, flip_x, flip_y).ok()?;
                adjust_color(&mut image);
                image
            })
        })
        .clone()?;
    Some(InlineImage {
        width,
        height,
        rotation,
        effect_padding: [0.; 4],
        image,
    })
}

fn vml_switch(value: Option<&str>) -> Option<bool> {
    match value
        .unwrap_or("false")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "true" | "t" | "1" => Some(true),
        "false" | "f" | "0" => Some(false),
        _ => None,
    }
}

fn apply_vml_color(
    image: &mut std::sync::Arc<crate::pictures::RasterImage>,
    grayscale: bool,
    bilevel: bool,
    chromakey: Option<[u8; 3]>,
    fill: [u8; 4],
) {
    let keyed = chromakey.map(|color| {
        image
            .pixels
            .chunks_exact(4)
            .map(|pixel| pixel[..3] == color)
            .collect::<Vec<_>>()
    });
    apply_vml_tone(image, grayscale, bilevel);
    if let Some(keyed) = keyed {
        for (pixel, keyed) in std::sync::Arc::make_mut(image)
            .pixels
            .chunks_exact_mut(4)
            .zip(keyed)
        {
            if keyed {
                pixel.copy_from_slice(&fill);
            }
        }
    }
}

fn apply_vml_tone(
    image: &mut std::sync::Arc<crate::pictures::RasterImage>,
    grayscale: bool,
    bilevel: bool,
) {
    crate::pictures::apply_color_effects(image, grayscale || bilevel, &[], &[]);
    if bilevel {
        crate::print_color::rgba_to_monochrome(&mut std::sync::Arc::make_mut(image).pixels, true);
    }
}

fn crop_fraction(value: &str) -> Option<f32> {
    let value = value.trim();
    let fraction = if let Some(fixed) = value.strip_suffix('f') {
        fixed.parse::<i32>().ok()? as f32 / 65536.
    } else if let Some(percent) = value.strip_suffix('%') {
        percent.parse::<f32>().ok()? / 100.
    } else {
        value.parse().ok()?
    };
    (-1. ..=1.).contains(&fraction).then_some(fraction)
}

fn vml_fill(shape: &Element, template: Option<&Element>) -> [u8; 4] {
    let property = |element: &Element, fill_name, shape_name| {
        element
            .child_ns("fill", VML)
            .and_then(|fill| fill.attr(fill_name))
            .or_else(|| element.attr(shape_name))
            .map(str::to_owned)
    };
    let get = |fill_name, shape_name| {
        property(shape, fill_name, shape_name)
            .or_else(|| template.and_then(|element| property(element, fill_name, shape_name)))
    };
    if get("on", "filled").is_some_and(|value| vml_switch(Some(&value)) == Some(false)) {
        return [0; 4];
    }
    let [r, g, b] = get("color", "fillcolor")
        .as_deref()
        .and_then(super::colors::vml_rgb)
        .unwrap_or([255; 3]);
    [r, g, b, 255]
}

fn pad_crop(
    image: &crate::pictures::RasterImage,
    [left, top, right, bottom]: [f32; 4],
    fill: [u8; 4],
    [flip_x, flip_y]: [bool; 2],
) -> crate::pictures::RasterImage {
    let source_width = image.width as f32;
    let source_height = image.height as f32;
    let span_x = (1. - left - right) * source_width;
    let span_y = (1. - top - bottom) * source_height;
    let scale = 1_f32
        .min(16384. / span_x)
        .min(16384. / span_y)
        .min((32_000_000. / (span_x * span_y)).sqrt());
    let width = (span_x * scale).floor().max(1.) as u32;
    let height = (span_y * scale).floor().max(1.) as u32;
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let y = if flip_y { height - 1 - y } else { y };
        let sy = top * source_height + (y as f32 + 0.5) * span_y / height as f32;
        for x in 0..width {
            let x = if flip_x { width - 1 - x } else { x };
            let sx = left * source_width + (x as f32 + 0.5) * span_x / width as f32;
            let pixel = if (0. ..source_width).contains(&sx) && (0. ..source_height).contains(&sy) {
                image.sample(sx - 0.5, sy - 0.5)
            } else {
                fill
            };
            pixels.extend_from_slice(&pixel);
        }
    }
    crate::pictures::RasterImage {
        width,
        height,
        pixels,
    }
}
