use super::*;
use unicode_segmentation::UnicodeSegmentation;

const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const UNSUPPORTED: &str =
    "この位置には画像を挿入できません。通常の本文または空の段落を選んでください";

pub(crate) fn is_picture(drawing: &Element) -> bool {
    drawing.elements().count() == 1
        && drawing
            .child_ns("inline", WP)
            .and_then(|inline| inline.child_ns("graphic", A))
            .and_then(|graphic| graphic.child_ns("graphicData", A))
            .and_then(|data| data.child_ns("pic", PIC))
            .is_some()
}

fn place(p: &mut Element, text: &str, offset: usize, run: Element) -> Result<()> {
    if paragraph_text(p) != text
        || !(offset == text.len() || text.grapheme_indices(true).any(|(i, _)| i == offset))
    {
        return Err(UNSUPPORTED.into());
    }
    let mut cursor = 0;
    let mut fields = vec![];
    p.all("fldChar", &mut fields);
    if !fields.is_empty() {
        return Err(UNSUPPORTED.into());
    }
    for (index, node) in p.children.iter().enumerate() {
        let Node::Element(child) = node else { continue };
        if child.namespace_uri() == Some(W) && child.local() == "pPr" {
            continue;
        }
        let content = paragraph_text(child);
        if content.is_empty() {
            continue;
        }
        if cursor == offset {
            p.children.insert(index, Node::Element(run));
            return Ok(());
        }
        if offset < cursor + content.len() {
            // Only split a plain text run. Never duplicate drawings, field instructions,
            // comments, revision metadata or nested content controls.
            if child.namespace_uri() != Some(W)
                || child.local() != "r"
                || child
                    .elements()
                    .any(|c| c.namespace_uri() != Some(W) || !matches!(c.local(), "rPr" | "t"))
                || child.elements().filter(|c| c.local() == "t").count() != 1
            {
                return Err(UNSUPPORTED.into());
            }
            let half = |value: &str| {
                let mut piece = child.clone();
                let t = piece.child_ns_mut("t", W).unwrap();
                t.set("xml:space", "preserve");
                t.children = vec![Node::Text(value.into())];
                Node::Element(piece)
            };
            let (left, right) = content.split_at(offset - cursor);
            let pieces = [half(left), Node::Element(run), half(right)];
            p.children.splice(index..=index, pieces);
            return Ok(());
        }
        cursor += content.len();
    }
    if cursor != offset {
        return Err(UNSUPPORTED.into());
    }
    p.push(run);
    Ok(())
}

pub(crate) fn insert(
    doc: &mut Document,
    index: usize,
    offset: usize,
    data: Vec<u8>,
    requested: Option<f32>,
) -> Result<()> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err(UNSUPPORTED.into());
    };
    let text = &paragraphs.get(index).ok_or(UNSUPPORTED)?.text;
    if doc.read_only || section_vertical(doc, index)? {
        return Err(UNSUPPORTED.into());
    }
    let image = crate::pictures::decode_embedded(&data)?;
    let (_, page_height) = section_body_size(doc, index)?;
    let page_width = crate::layout::paragraph_widths(doc, index..index + 1)?[0];
    let ratio = image.height as f32 / image.width as f32;
    let limit = page_width.min((page_height - 18.) / ratio);
    let width = requested.unwrap_or_else(|| (image.width as f32 * 0.75).min(limit));
    let height = width * ratio;
    if !(1.0..=limit).contains(&width) || !(0.01..=14400.).contains(&height) {
        return Err("画像の幅または高さが印刷領域に収まりません".into());
    }
    let (cx, cy) = (
        (width * 12700.).round() as u32,
        (height * 12700.).round() as u32,
    );
    let (ext, mime) = if data.starts_with(b"\x89PNG") {
        ("png", "image/png")
    } else {
        ("jpg", "image/jpeg")
    };
    let mut package = write(doc)?;
    let mut root = package.get("word/document.xml")?;
    let mut properties = vec![];
    root.all("docPr", &mut properties);
    let ids: std::collections::HashSet<u32> = properties
        .iter()
        .filter_map(|p| p.attr("id")?.parse().ok())
        .collect();
    let id = (1..=u32::MAX)
        .find(|id| !ids.contains(id))
        .ok_or(UNSUPPORTED)?;
    let mut rels = word_headers::relationships(&package)?;
    let path = (1..)
        .map(|i| format!("word/media/wxele-picture-{i}.{ext}"))
        .find(|path| {
            !package
                .parts
                .keys()
                .any(|key| key.eq_ignore_ascii_case(path))
        })
        .unwrap();
    let rid = word_headers::add_relation(&mut rels, "image", &path);
    let run = xml::parse(format!(r#"<w:r xmlns:w="{W}" xmlns:wp="{WP}" xmlns:a="{A}" xmlns:pic="{PIC}" xmlns:r="{R}">
<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/>
<wp:docPr id="{id}" name="Picture {id}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr>
<a:graphic><a:graphicData uri="{PIC}"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr>
<pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#).as_bytes())?;
    let body = root.child_ns_mut("body", W).ok_or(UNSUPPORTED)?;
    let mut position = 0;
    let mut pending = Some(run);
    visit_body_paragraphs_mut(body, &mut |p| {
        if position == index {
            place(p, text, offset, pending.take().unwrap())?;
        }
        position += 1;
        Ok(())
    })?;
    if pending.is_some() || position != paragraphs.len() {
        return Err(UNSUPPORTED.into());
    }
    package.put("word/_rels/document.xml.rels", &rels);
    add_type(&mut package, &format!("/{path}"), mime)?;
    package.parts.insert(path, data);
    for (name, bytes) in package.parts {
        if name != "word/document.xml"
            && doc.package.as_ref().and_then(|p| p.parts.get(&name)) != Some(&bytes)
        {
            doc.word_parts.insert(name, bytes);
        }
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(())
}
