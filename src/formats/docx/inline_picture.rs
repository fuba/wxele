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

fn attach(package: &mut Package, data: Vec<u8>) -> Result<String> {
    let (ext, mime) = if data.starts_with(b"\x89PNG") {
        ("png", "image/png")
    } else {
        ("jpg", "image/jpeg")
    };
    let mut rels = word_headers::relationships(package)?;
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
    package.put("word/_rels/document.xml.rels", &rels);
    add_type(package, &format!("/{path}"), mime)?;
    package.parts.insert(path, data);
    Ok(rid)
}

fn store_parts(doc: &mut Document, package: &Package) {
    for (name, bytes) in &package.parts {
        if name != "word/document.xml"
            && doc.package.as_ref().and_then(|p| p.parts.get(name)) != Some(bytes)
        {
            doc.word_parts.insert(name.clone(), bytes.clone());
        }
    }
}

pub(crate) fn insert(
    doc: &mut Document,
    index: usize,
    offset: usize,
    data: Vec<u8>,
    requested: Option<f32>,
) -> Result<u32> {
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
    let rid = attach(&mut package, data)?;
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
    store_parts(doc, &package);
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(id)
}

pub(crate) struct Selection {
    pub paragraph: usize,
    pub ordinal: usize,
    pub count: usize,
    pub offset: usize,
    pub layout_index: usize,
    pub image: crate::header_footer::InlineImage,
    pub description: String,
    source: Vec<u8>,
}

fn pictures(p: &Element) -> impl Iterator<Item = (usize, &Element)> {
    p.children.iter().enumerate().filter_map(|(index, node)| {
        let Node::Element(run) = node else {
            return None;
        };
        if run.namespace_uri() != Some(W)
            || run.local() != "r"
            || run
                .elements()
                .any(|e| e.namespace_uri() != Some(W) || !matches!(e.local(), "rPr" | "drawing"))
            || run.elements().filter(|e| e.local() == "drawing").count() != 1
        {
            return None;
        }
        let drawing = run.child_ns("drawing", W)?;
        is_picture(drawing).then_some((index, drawing))
    })
}

pub(crate) fn select(
    doc: &Document,
    paragraph: usize,
    ordinal: usize,
    id: Option<u32>,
) -> Result<Selection> {
    let package = write(doc)?;
    let root = package.get("word/document.xml")?;
    let mut ps = Vec::new();
    body_paragraphs(root.child_ns("body", W).ok_or(UNSUPPORTED)?, &mut ps);
    let p = *ps.get(paragraph).ok_or(UNSUPPORTED)?;
    let choices: Vec<_> = pictures(p).collect();
    let ordinal = if let Some(id) = id {
        choices
            .iter()
            .position(|(_, d)| {
                d.child_ns("inline", WP)
                    .and_then(|i| i.child_ns("docPr", WP))
                    .and_then(|pr| pr.attr("id")?.parse::<u32>().ok())
                    == Some(id)
            })
            .ok_or(UNSUPPORTED)?
    } else {
        ordinal
    };
    let &(index, drawing) = choices
        .get(ordinal)
        .ok_or("この段落に編集できる行内画像はありません")?;
    let colors = super::super::docx_theme::Theme::read(&package)
        .map(|theme| theme.drawing_colors())
        .unwrap_or_default();
    let mut decoded = super::super::docx_headers::note_inline_pictures(
        &package,
        "word/document.xml",
        &colors,
        drawing,
    );
    let image = decoded
        .inline
        .pop()
        .and_then(|(_, image)| image)
        .ok_or("この画像は表示できません")?;
    let offset = p.children[..index]
        .iter()
        .filter_map(|n| match n {
            Node::Element(e) => Some(paragraph_text(e).chars().count()),
            _ => None,
        })
        .sum();
    // Count rendered inline objects, including those nested in links, before this run.
    let mut prefix = p.clone();
    prefix.children.truncate(index);
    let layout_index = super::super::docx_headers::note_inline_pictures(
        &package,
        "word/document.xml",
        &colors,
        &prefix,
    )
    .inline
    .len();
    Ok(Selection {
        layout_index,
        paragraph,
        ordinal,
        count: choices.len(),
        offset,
        image,
        description: drawing.child_ns("inline", WP)
            .and_then(|i| i.child_ns("docPr", WP))
            .and_then(|pr| pr.attr("descr"))
            .unwrap_or_default().to_owned(),
        source: drawing.bytes(),
    })
}

pub(crate) fn change(doc: &mut Document, selection: &Selection, width: Option<f32>) -> Result<()> {
    edit(doc, selection, width, None)
}

pub(crate) fn replace(doc: &mut Document, selection: &Selection, data: Vec<u8>) -> Result<()> {
    let image = crate::pictures::decode_embedded(&data)?;
    let ratio = image.height as f32 / image.width as f32;
    let width = selection.image.width.min(selection.image.height / ratio);
    edit(doc, selection, Some(width), Some((data, ratio)))
}

fn edit(
    doc: &mut Document,
    selection: &Selection,
    width: Option<f32>,
    replacement: Option<(Vec<u8>, f32)>,
) -> Result<()> {
    let index = selection.paragraph;
    if doc.read_only || section_vertical(doc, index)? {
        return Err(UNSUPPORTED.into());
    }
    let dimensions = if let Some(width) = width {
        let height = match &replacement {
            Some((_, ratio)) => width * ratio,
            None => width * selection.image.height / selection.image.width,
        };
        let available = crate::layout::paragraph_widths(doc, index..index + 1)?[0];
        let (_, page_height) = section_body_size(doc, index)?;
        if !(1.0..=available).contains(&width) || !(0.01..=page_height - 18.).contains(&height) {
            return Err("画像の幅または高さが印刷領域に収まりません".into());
        }
        Some((
            (width * 12700.).round() as u32,
            (height * 12700.).round() as u32,
        ))
    } else {
        None
    };
    let mut package = write(doc)?;
    let new_id = replacement.map(|(data, _)| attach(&mut package, data)).transpose()?;
    let mut root = package.get("word/document.xml")?;
    let mut removed = None;
    let mut position = 0;
    let mut changed = false;
    visit_body_paragraphs_mut(root.child_ns_mut("body", W).ok_or(UNSUPPORTED)?, &mut |p| {
        if position == index {
            let (child, drawing) = pictures(p).nth(selection.ordinal).ok_or(UNSUPPORTED)?;
            if drawing.bytes() != selection.source {
                return Err("画像が変更されました。選択し直してください".into());
            }
            if let Some((cx, cy)) = dimensions {
                let Node::Element(run) = &mut p.children[child] else {
                    unreachable!()
                };
                let inline = run
                    .child_ns_mut("drawing", W)
                    .and_then(|d| d.child_ns_mut("inline", WP))
                    .ok_or(UNSUPPORTED)?;
                let extent = inline.child_ns_mut("extent", WP).ok_or(UNSUPPORTED)?;
                extent.set("cx", &cx.to_string());
                extent.set("cy", &cy.to_string());
                let picture = inline
                    .child_ns_mut("graphic", A)
                    .and_then(|g| g.child_ns_mut("graphicData", A))
                    .and_then(|g| g.child_ns_mut("pic", PIC))
                    .ok_or(UNSUPPORTED)?;
                if let Some(id) = &new_id {
                    let blip = picture.child_ns_mut("blipFill", PIC)
                        .and_then(|f| f.child_ns_mut("blip", A))
                        .ok_or(UNSUPPORTED)?;
                    if blip.attr("r:link").is_some() || blip.elements().any(|e| e.local() == "extLst") {
                        return Err("リンク画像や代替画像を含む図は差し替えできません".into());
                    }
                    removed = Some(blip.attr("r:embed").ok_or(UNSUPPORTED)?.to_owned());
                    blip.set("r:embed", id);
                }
                let transform = picture
                    .child_ns_mut("spPr", PIC)
                    .and_then(|g| g.child_ns_mut("xfrm", A))
                    .and_then(|g| g.child_ns_mut("ext", A))
                    .ok_or(UNSUPPORTED)?;
                transform.set("cx", &cx.to_string());
                transform.set("cy", &cy.to_string());
            } else {
                let mut blips = Vec::new();
                drawing.all("blip", &mut blips);
                removed = blips
                    .first()
                    .and_then(|b| b.attr("r:embed"))
                    .map(str::to_owned);
                p.children.remove(child);
            }
            changed = true;
        }
        position += 1;
        Ok(())
    })?;
    if !changed {
        return Err(UNSUPPORTED.into());
    }
    if new_id.is_some() {
        store_parts(doc, &package);
    }
    if let Some(id) = removed {
        discard_unshared_image(doc, &package, &root, &id)?;
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(())
}

// Other drawings may reuse either the relationship or the same media part.
fn discard_unshared_image(
    doc: &mut Document,
    package: &Package,
    root: &Element,
    id: &str,
) -> Result<()> {
    fn references(e: &Element, id: &str) -> bool {
        e.attrs.iter().any(|(_, value)| value == id)
            || e.elements().any(|child| references(child, id))
    }
    if references(root, id) {
        return Ok(());
    }
    const RELS: &str = "word/_rels/document.xml.rels";
    let mut rels = word_headers::relationships(package)?;
    let Some(target) = rels
        .elements()
        .find(|r| {
            r.attr("Id") == Some(id)
                && r.attr("Type").is_some_and(|t| t.ends_with("/image"))
                && r.attr("TargetMode") != Some("External")
        })
        .and_then(|r| r.attr("Target"))
        .map(str::to_owned)
    else {
        return Ok(());
    };
    let path = super::super::resolve_part("word/document.xml", &target)?;
    if !path.starts_with("word/media/") || !package.parts.contains_key(&path) {
        return Ok(());
    }
    rels.children
        .retain(|n| !matches!(n, Node::Element(e) if e.attr("Id")==Some(id)));
    for name in package.parts.keys().filter(|name| name.ends_with(".rels")) {
        let base = name.replace("/_rels/", "/");
        let other;
        let links = if name == RELS {
            &rels
        } else {
            let Ok(tree) = package.get(name) else {
                return Ok(());
            };
            other = tree;
            &other
        };
        for link in links.elements() {
            if link.attr("TargetMode") == Some("External") {
                continue;
            }
            let Some(target) = link.attr("Target") else {
                return Ok(());
            };
            let Ok(other) =
                super::super::resolve_part(if name == "_rels/.rels" { "" } else { &base }, target)
            else {
                return Ok(());
            };
            if target.contains('%')
                || other
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .eq_ignore_ascii_case(&path)
            {
                return Ok(());
            }
        }
    }
    let mut types = package.get("[Content_Types].xml")?;
    let part = format!("/{path}");
    types.children.retain(|n| !matches!(n,Node::Element(e) if e.local()=="Override" && e.attr("PartName")==Some(&part)));
    doc.word_parts.insert(RELS.into(), rels.bytes());
    doc.word_parts
        .insert("[Content_Types].xml".into(), types.bytes());
    doc.word_parts.remove(&path);
    if let Some(base) = &mut doc.package {
        std::sync::Arc::make_mut(base).parts.remove(&path);
    }
    Ok(())
}

pub(crate) fn caption(doc: &mut Document, selection: &Selection, label: &str) -> Result<()> {
    let index = selection.paragraph;
    let label = label.trim();
    if label.is_empty() || label.chars().any(char::is_control) {
        return Err("図の説明を1行で入力してください".into());
    }
    if doc.read_only || section_vertical(doc, index)? {
        return Err("横書きの編集可能な本文で図の説明を追加してください".into());
    }
    let mut package = write(doc)?;
    let mut root = package.get("word/document.xml")?;
    let body = root.child_ns_mut("body", W).ok_or(UNSUPPORTED)?;
    let mut paragraphs = Vec::new();
    body_paragraphs(body, &mut paragraphs);
    let target = *paragraphs.get(index).ok_or(UNSUPPORTED)?;
    let pos = body.children.iter().position(|node| {
        matches!(node, Node::Element(e) if std::ptr::eq(e, target))
    }).ok_or("表やコンテンツ枠の中には図の説明を追加できません")?;
    if target.child_ns("pPr", W).is_some_and(|p| p.child_ns("sectPr", W).is_some()) {
        return Err("セクション区切りと同じ段落には図の説明を追加できません".into());
    }
    let (_, drawing) = pictures(target).nth(selection.ordinal).ok_or(UNSUPPORTED)?;
    if drawing.bytes() != selection.source {
        return Err("画像が変更されました。選択し直してください".into());
    }
    let mut depth = 0usize;
    for p in &paragraphs[..=index] {
        let mut fields = Vec::new();
        p.all("fldChar", &mut fields);
        for field in fields {
            match field.attr("w:fldCharType") {
                Some("begin") => depth += 1,
                Some("end") => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    if depth != 0 {
        return Err("フィールドの途中には図の説明を追加できません".into());
    }
    let Node::Element(p) = &mut body.children[pos] else { unreachable!() };
    if p.child_ns("pPr", W).is_none() {
        p.children.insert(0, Node::Element(p.new_child("pPr")));
    }
    let props = p.child_ns_mut("pPr", W).unwrap();
    set_value_property(props, "keepNext", "1");
    order_paragraph_properties(props);
    let mut format = ParagraphFormat::default();
    format.alignment = ParagraphAlignment::Center;
    format.pagination.keep_lines = true;
    let caption = paragraph(&Paragraph {
        text: label.into(),
        style: Style { size: 10., ..Default::default() },
        format,
        page_break_before: false,
    });
    body.children.insert(pos + 1, Node::Element(caption));
    package.put("word/document.xml", &root);
    let xml = String::from_utf8(root.bytes()).expect("XML is UTF-8");
    let parsed = read(package)?;
    doc.content = parsed.content;
    doc.word_document_xml = Some(std::sync::Arc::new(xml));
    doc.dirty = true;
    Ok(())
}

pub(crate) fn describe(doc: &mut Document, selection: &Selection, text: &str) -> Result<()> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if text.chars().any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}')) {
        return Err("代替テキストは制御文字を含まない1行で入力してください".into());
    }
    let mut root = write(doc)?.get("word/document.xml")?;
    let mut position = 0;
    let mut found = false;
    visit_body_paragraphs_mut(root.child_ns_mut("body", W).ok_or(UNSUPPORTED)?, &mut |p| {
        if position == selection.paragraph {
            let (child, drawing) = pictures(p).nth(selection.ordinal).ok_or(UNSUPPORTED)?;
            if drawing.bytes() != selection.source {
                return Err("画像が変更されました。選択し直してください".into());
            }
            let Node::Element(run) = &mut p.children[child] else { unreachable!() };
            let props = run.child_ns_mut("drawing", W)
                .and_then(|d| d.child_ns_mut("inline", WP))
                .and_then(|i| i.child_ns_mut("docPr", WP))
                .ok_or("この画像の代替テキストは編集できません")?;
            if text.is_empty() {
                props.remove_attribute("descr");
            } else {
                props.set("descr", text);
            }
            found = true;
        }
        position += 1;
        Ok(())
    })?;
    if !found {
        return Err(UNSUPPORTED.into());
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(())
}
