use super::*;
use crate::model::{Content, Document, Paragraph};
use std::ops::Range;
fn plain(e: &Element) -> bool {
    e.children.iter().all(|node| match node {
        Node::Text(t) => t.trim().is_empty(),
        Node::Element(c) if c.namespace_uri() == Some(W) => match (e.local(), c.local()) {
            ("p", "pPr") => c.child_ns("pPrChange", W).is_none(),
            ("p", "r") => plain(c),
            ("r", "rPr") => c.child_ns("rPrChange", W).is_none(),
            ("r", "t" | "tab" | "noBreakHyphen" | "softHyphen") => true,
            ("r", "ruby") | ("ruby", "rt" | "rubyBase") | ("rt" | "rubyBase", "r") => plain(c),
            ("ruby", "rubyPr") => true,
            _ => false,
        },
        _ => false,
    })
}

fn section_break(paragraph: &Element) -> Option<&Element> {
    paragraph.child_ns("pPr", W)?.child_ns("sectPr", W)
}

fn matching_paragraphs<'a>(body: &'a Element, previous: &[Paragraph]) -> Option<Vec<&'a Element>> {
    let mut source = Vec::new();
    super::super::docx::body_paragraphs(body, &mut source);
    (source.len() == previous.len()
        && source
            .iter()
            .zip(previous)
            .all(|(p, model)| super::super::docx::paragraph_text(p) == model.text))
    .then_some(source)
}

/// Find a paragraph directly in the body or in an ordinary table cell.
fn paragraph_path(parent: &Element, paragraph: &Element) -> Option<Vec<usize>> {
    let container = match parent.local() {
        "body" => "tbl",
        "tbl" => "tr",
        "tr" => "tc",
        _ => "",
    };
    for (index, node) in parent.children.iter().enumerate() {
        let Node::Element(child) = node else {
            continue;
        };
        if std::ptr::eq(child, paragraph) {
            return Some(vec![index]);
        }
        if child.namespace_uri() == Some(W)
            && child.local() == container
            && let Some(mut path) = paragraph_path(child, paragraph)
        {
            path.insert(0, index);
            return Some(path);
        }
    }
    None
}

fn parent_at<'a>(mut parent: &'a mut Element, path: &[usize]) -> &'a mut Element {
    for &index in path {
        let Node::Element(child) = &mut parent.children[index] else {
            unreachable!("paragraph_path only traverses elements");
        };
        parent = child;
    }
    parent
}

fn source_styles(doc: &Document) -> crate::Result<super::super::docx_styles::Styles> {
    use super::super::{Package, docx_styles::Styles, word_headers};
    if doc.package.is_none() && doc.word_parts.is_empty() {
        // An XML-only overlay has no external styles. Building a full package
        // here would try to save the new model against the old paragraph count.
        return Styles::read(&Package::default());
    }
    Styles::read(&word_headers::source(doc)?)
}

fn append_text_run(paragraph: &mut Element, properties: Option<&Element>, value: &str) {
    if value.is_empty() {
        return;
    }
    let mut run = paragraph.new_child("r");
    if let Some(properties) = properties {
        run.push(properties.clone());
    }
    run.children
        .extend(super::super::docx::text_nodes(&run, value, &[]));
    paragraph.push(run);
}

/// Split a plain paragraph or add paragraphs at its end without flattening its runs.
pub(super) fn split(doc: &mut Document, previous: &[Paragraph], edit: Range<usize>) -> bool {
    let Content::Text(current) = &doc.content else {
        return false;
    };
    if current.len() <= previous.len() {
        return false;
    }
    let mut offset = 0;
    let mut target = None;
    for (i, p) in previous.iter().enumerate() {
        let end = offset + p.text.len();
        if edit.start >= offset && edit.end <= end {
            target = Some((i, edit.start - offset..edit.end - offset));
            break;
        }
        offset = end + 1;
    }
    let Some((index, local)) = target else {
        return false;
    };
    let Ok(Some(mut root)) = super::super::word_document(doc) else {
        return false;
    };
    let Some(body) = root.child_ns_mut("body", W) else {
        return false;
    };
    let Some(paragraphs) = matching_paragraphs(body, previous) else {
        return false;
    };
    let source = paragraphs[index];
    let Some(path) = paragraph_path(body, source) else {
        return false;
    };
    let (&position, parent) = path.split_last().unwrap();
    let old = &previous[index].text;
    let is_plain = plain(source);
    let append_only = !is_plain
        && local.start == old.len()
        && local.is_empty()
        && current[index].text == *old
        && section_break(source).is_none()
        && source
            .child_ns("pPr", W)
            .is_none_or(|properties| properties.child_ns("pPrChange", W).is_none());
    if (!append_only && !is_plain) || (!parent.is_empty() && section_break(source).is_some()) {
        return false;
    }
    let Ok(styles) = source_styles(doc) else {
        return false;
    };
    let Ok(effective) = styles.resolve(source) else {
        return false;
    };
    let old_style = super::super::docx::style(&effective, &previous[index].text);
    let last = current.len() - previous.len();
    let mut run_end = 0;
    let insertion_properties = source
        .elements()
        .filter(|e| e.namespace_uri() == Some(W) && e.local() == "r")
        .find(|run| {
            run_end += super::super::docx::paragraph_text(run).len();
            run_end >= local.start
        })
        .and_then(|run| run.child_ns("rPr", W));
    let mut middle = source.clone();
    middle.children.retain(|node| {
        matches!(node, Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "pPr")
    });
    let mut nodes = Vec::with_capacity(last + 1);
    let mut new_styles = Vec::with_capacity(last + 1);
    for (part, model) in current[index..=index + last].iter().enumerate() {
        let value = &model.text;
        if value.contains(['\n', '\r', '\u{c}', '\u{e}']) {
            return false;
        }
        let mut paragraph = if part == 0 || (!append_only && part == last) {
            source.clone()
        } else {
            middle.clone()
        };
        if append_only {
            if part != 0 {
                append_text_run(&mut paragraph, insertion_properties, value);
            }
        } else if part != 0 && part != last || old.is_empty() {
            append_text_run(&mut paragraph, insertion_properties, value);
        } else {
            let range = if part == 0 {
                local.start..old.len()
            } else {
                0..local.end
            };
            if !patch_at(&mut paragraph, old, value, Some(range), Some(&styles)) {
                return false;
            }
        }
        // The last fragment still ends the original section.
        if part != last
            && let Some(properties) = paragraph.child_ns_mut("pPr", W)
        {
            properties.children.retain(|node| {
                !matches!(node, Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "sectPr")
            });
        }
        if part != 0 {
            paragraph.attrs.clear();
        }
        let Ok(effective) = styles.resolve(&paragraph) else {
            return false;
        };
        new_styles.push(super::super::docx::style(&effective, value));
        nodes.push(Node::Element(paragraph));
    }
    parent_at(body, parent)
        .children
        .splice(position..position + 1, nodes);
    let Ok(xml) = String::from_utf8(root.bytes()) else {
        return false;
    };
    doc.word_document_xml = Some(std::sync::Arc::new(xml));
    if let Content::Text(current) = &mut doc.content {
        for (paragraph, style) in current[index..=index + last].iter_mut().zip(new_styles) {
            if !paragraph.text.is_empty() {
                remap_style(&mut paragraph.style, &old_style, style);
            }
        }
    }
    true
}

pub(super) fn replace_across(
    doc: &mut Document,
    previous: &[Paragraph],
    edit: Range<usize>,
) -> bool {
    let old = previous
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let desired = doc.text();
    let inserted_end = desired.len() - (old.len() - edit.end);
    if !desired[edit.start..inserted_end].contains('\n') {
        return merge(doc, previous, edit);
    }

    // Stage both operations so a failed split cannot leave the deletion behind.
    let mut staged = doc.clone();
    staged.content = Content::Text(previous.to_vec());
    let after_delete = format!("{}{}", &old[..edit.start], &old[edit.end..]);
    if !staged.set_text_edit(&after_delete, Some(edit.clone()))
        || !staged.set_text_edit(&desired, Some(edit.start..edit.start))
    {
        return false;
    }
    *doc = staged;
    true
}

fn merge(doc: &mut Document, previous: &[Paragraph], edit: Range<usize>) -> bool {
    let Content::Text(current) = &doc.content else {
        return false;
    };
    let locate = |target| {
        let mut offset = 0;
        previous.iter().enumerate().find_map(|(index, p)| {
            let start = offset;
            offset += p.text.len() + 1;
            (start..offset)
                .contains(&target)
                .then(|| (index, target - start))
        })
    };
    let (Some((index, from)), Some((last, to))) = (locate(edit.start), locate(edit.end)) else {
        return false;
    };
    if last <= index || previous.len() - current.len() != last - index {
        return false;
    }
    let left_text = &previous[index].text;
    let right_text = &previous[last].text;
    let Some(prefix) = left_text.get(..from) else {
        return false;
    };
    let Some(suffix) = right_text.get(to..) else {
        return false;
    };
    let value = &current[index].text;
    let Some(left_value) = value.strip_suffix(suffix) else {
        return false;
    };
    if !left_value.starts_with(prefix) {
        return false;
    }
    let Ok(Some(mut root)) = super::super::word_document(doc) else {
        return false;
    };
    let Some(body) = root.child_ns_mut("body", W) else {
        return false;
    };
    let Some(paragraphs) = matching_paragraphs(body, previous) else {
        return false;
    };
    let (Some(left_path), Some(right_path)) = (
        paragraph_path(body, paragraphs[index]),
        paragraph_path(body, paragraphs[last]),
    ) else {
        return false;
    };
    let (&left, parent) = left_path.split_last().unwrap();
    let (&right, right_parent) = right_path.split_last().unwrap();
    if parent != right_parent {
        return false;
    }
    if !paragraphs[index..=last].iter().all(|p| plain(p))
        || paragraphs[index..last]
            .iter()
            .any(|p| section_break(p).is_some())
        || (!parent.is_empty() && section_break(paragraphs[last]).is_some())
    {
        return false;
    }
    let Ok(styles) = source_styles(doc) else {
        return false;
    };
    let Ok(old_effective) = styles.resolve(paragraphs[index]) else {
        return false;
    };
    let old_style = super::super::docx::style(&old_effective, &previous[index].text);
    let mut merged = paragraphs[index].clone();
    if left_value != left_text {
        if left_text.is_empty() {
            if left_value.contains(['\n', '\r', '\u{c}', '\u{e}']) {
                return false;
            }
            append_text_run(&mut merged, None, left_value);
        } else if !patch_at(
            &mut merged,
            left_text,
            left_value,
            Some(from..left_text.len()),
            Some(&styles),
        ) {
            return false;
        }
    }
    if let Some(section) = section_break(paragraphs[last]) {
        if merged.child_ns("pPr", W).is_none() {
            let properties = merged.new_child("pPr");
            merged.children.insert(0, Node::Element(properties));
        }
        merged.child_ns_mut("pPr", W).unwrap().push(section.clone());
    }
    if !suffix.is_empty() {
        let mut remainder = paragraphs[last].clone();
        if to != 0
            && !patch_at(
                &mut remainder,
                right_text,
                suffix,
                Some(0..to),
                Some(&styles),
            )
        {
            return false;
        }
        for child in remainder.elements().filter(|e| e.local() == "r") {
            let Ok(moved) = materialize_run(&remainder, paragraphs[index], child, &styles) else {
                return false;
            };
            merged.push(moved);
        }
    }
    let Ok(new_effective) = styles.resolve(&merged) else {
        return false;
    };
    let new_style = super::super::docx::style(&new_effective, &current[index].text);
    let parent = parent_at(body, parent);
    if !parent.children[left + 1..right]
        .iter()
        .all(|node| match node {
            Node::Text(text) => text.trim().is_empty(),
            Node::Element(e) => e.namespace_uri() == Some(W) && e.local() == "p",
            Node::Raw(_) => false,
        })
    {
        return false;
    }
    parent
        .children
        .splice(left..=right, [Node::Element(merged)]);
    let Ok(xml) = String::from_utf8(root.bytes()) else {
        return false;
    };
    doc.word_document_xml = Some(std::sync::Arc::new(xml));
    if let Content::Text(current) = &mut doc.content {
        remap_style(&mut current[index].style, &old_style, new_style);
    }
    true
}
/// Moving a run changes its paragraph-style context. Freeze the effective
/// character properties that would change, including false values for toggles,
/// while leaving unknown direct run properties/attributes in their source XML.
fn materialize_run(
    paragraph: &Element,
    destination: &Element,
    run: &Element,
    styles: &super::super::docx_styles::Styles,
) -> crate::Result<Element> {
    use super::super::word_headers::{self, Format};
    let effective = styles.resolve_run(paragraph, Some(run))?;
    let style = super::super::docx::style(&effective, &super::super::docx::paragraph_text(run));
    let destination_effective = styles.resolve_run(destination, Some(run))?;
    let destination_style = super::super::docx::style(
        &destination_effective,
        &super::super::docx::paragraph_text(run),
    );
    let fonts = |p: &Element| {
        p.child_ns("r", W)
            .and_then(|r| r.child_ns("rPr", W))
            .and_then(|r| r.child_ns("rFonts", W))
            .cloned()
    };
    let original_fonts = fonts(&effective);
    let destination_fonts = fonts(&destination_effective);
    let font_keys = [
        "w:ascii",
        "w:hAnsi",
        "w:eastAsia",
        "w:cs",
        "w:asciiTheme",
        "w:hAnsiTheme",
        "w:eastAsiaTheme",
        "w:cstheme",
    ];
    let font_changed = style.font != destination_style.font
        || font_keys.iter().any(|key| {
            original_fonts.as_ref().and_then(|fonts| fonts.attr(key))
                != destination_fonts.as_ref().and_then(|fonts| fonts.attr(key))
        });
    let mut formats = Vec::new();
    if font_changed {
        formats.push(Format::Font(style.font));
    }
    if style.size != destination_style.size {
        formats.push(Format::Size(style.size));
    }
    if style.bold != destination_style.bold {
        formats.push(Format::Bold(style.bold));
    }
    if style.italic != destination_style.italic {
        formats.push(Format::Italic(style.italic));
    }
    if style.underline != destination_style.underline {
        formats.push(Format::UnderlineStyle(style.underline));
    }
    if style.strike != destination_style.strike {
        formats.push(Format::Strike(style.strike));
    }
    if style.color != destination_style.color {
        formats.push(Format::Color(style.color));
    }
    let mut moved = run.clone();
    for format in formats {
        word_headers::format_runs(&mut moved, &format)?;
    }
    // Retain distinct Latin/CJK/complex-script families and theme roles rather
    // than replacing all four scripts with the family chosen for this text.
    if font_changed
        && let Some(fonts) = original_fonts
        && let Some(props) = moved.child_ns_mut("rPr", W)
    {
        if let Some(target) = props.child_ns_mut("rFonts", W) {
            for key in font_keys {
                if let Some(value) = fonts.attr(key) {
                    target.set(key, value);
                }
            }
        }
        super::super::docx::order_run_properties(props);
    }
    for ruby in moved
        .elements_mut()
        .filter(|e| e.namespace_uri() == Some(W) && e.local() == "ruby")
    {
        for container in ruby
            .elements_mut()
            .filter(|e| e.namespace_uri() == Some(W) && matches!(e.local(), "rt" | "rubyBase"))
        {
            for inner in container
                .elements_mut()
                .filter(|e| e.namespace_uri() == Some(W) && e.local() == "r")
            {
                *inner = materialize_run(paragraph, destination, inner, styles)?;
            }
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        formats::{self, Package},
        layout::{self, Draw, TextEngine},
        model::Kind,
    };
    const STYLES: &str = r#"<s:styles xmlns:s="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><s:docDefaults><s:rPrDefault><s:rPr><s:rFonts s:ascii="Arial" s:hAnsi="Arial" s:eastAsia="Yu Gothic" s:cs="Tahoma"/><s:sz s:val="22"/><s:color s:val="112233"/></s:rPr></s:rPrDefault></s:docDefaults><s:style s:type="paragraph" s:styleId="Left"><s:rPr><s:sz s:val="40"/><s:b/><s:i/><s:strike/><s:u s:val="double"/><s:color s:val="CC2233"/></s:rPr></s:style><s:style s:type="paragraph" s:styleId="Right"><s:rPr><s:sz s:val="24"/><s:rFonts s:ascii="Times New Roman" s:hAnsi="Calibri" s:eastAsia="Yu Gothic" s:cs="Tahoma"/></s:rPr></s:style><s:style s:type="character" s:styleId="Emphasis"><s:rPr><s:b/><s:i/><s:color s:val="2255AA"/></s:rPr></s:style></s:styles>"#;
    fn fixture() -> Document {
        let mut package = super::super::super::docx::write(&Document::new(Kind::Document)).unwrap();
        package
            .parts
            .insert("word/styles.xml".into(), STYLES.as_bytes().to_vec());
        let mut types = package.get("[Content_Types].xml").unwrap();
        types.push(
            types
                .new_child("Override")
                .with("PartName", "/word/styles.xml")
                .with(
                    "ContentType",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
                ),
        );
        types.push(
            types
                .new_child("Default")
                .with("Extension", "bin")
                .with("ContentType", "application/octet-stream"),
        );
        package.put("[Content_Types].xml", &types);
        package.parts.insert("word/_rels/document.xml.rels".into(),br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="style" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.to_vec());
        package.parts.insert("word/document.xml".into(),format!(r#"<a:document xmlns:a="{W}" xmlns:w="urn:foreign-word" xmlns:m="urn:metadata"><a:body><a:p><a:pPr><a:pStyle a:val="Left"/></a:pPr><a:r><a:t>A</a:t></a:r></a:p><a:p><a:pPr><a:pStyle a:val="Right"/></a:pPr><a:r m:keep="run"><a:rPr><a:rFonts a:ascii="Georgia" m:keep="fonts"/><m:keep m:id="B"/></a:rPr><a:t>B</a:t></a:r><a:r><a:rPr><a:rStyle a:val="Emphasis"/></a:rPr><a:t>C</a:t></a:r></a:p></a:body></a:document>"#).into_bytes());
        package
            .parts
            .insert("word/media/retained.bin".into(), vec![1, 2, 255]);
        super::super::super::docx::read(package).unwrap()
    }
    fn typography(
        doc: &Document,
        engine: &mut TextEngine,
    ) -> Vec<(String, f32, u16, [u8; 3], String)> {
        layout::pages(doc, engine)
            .unwrap()
            .into_iter()
            .flat_map(|p| p.draws)
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some((
                        g.unicode,
                        g.size,
                        g.weight.0,
                        g.color,
                        format!("{:?}", g.font),
                    ))
                } else {
                    None
                }
            })
            .collect()
    }
    #[test]
    fn splitting_and_rejoining_a_section_end_preserves_the_boundary_on_save() {
        use crate::formats::docx;
        let mut package = docx::write(&fixture()).unwrap();
        package.parts.insert(
            "word/document.xml".into(),
            format!(
                r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:t>日本語</w:t></w:r></w:p><w:p><w:r><w:t>次節</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>表内</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:body></w:document>"#
            )
            .into_bytes(),
        );
        let original = docx::read(package).unwrap();
        let mut doc = original.clone();
        let boundary = "日本".len();
        doc.set_text_edit("日本\n語\n次節\n表内", Some(boundary..boundary));
        let verify = |doc: &Document, ends: [usize; 2]| {
            let package = docx::write(doc).unwrap();
            let root = package.get("word/document.xml").unwrap();
            let table = root
                .child_ns("body", W)
                .unwrap()
                .child_ns("tbl", W)
                .unwrap();
            let mut cells = Vec::new();
            docx::body_paragraphs(table, &mut cells);
            assert_eq!(cells.len(), 1);
            assert_eq!(docx::paragraph_text(cells[0]), "表内");
            let sections = docx::page_sections(&root);
            assert_eq!(
                sections
                    .iter()
                    .map(|(end, section)| (*end, section.child_ns("pgSz", W).unwrap().attr("w:w")))
                    .collect::<Vec<_>>(),
                [(ends[0], Some("11906")), (ends[1], Some("12240"))]
            );
            docx::read(package).unwrap()
        };
        let mut doc = verify(&doc, [2, 4]);
        doc.set_text_edit("日本語\n次節\n表内", Some(boundary..boundary + 1));
        verify(&doc, [1, 3]);

        let mut unsupported = original;
        unsupported.set_text_edit("日本語次節\n表内", Some("日本語".len().."日本語".len() + 1));
        let Err(error) = docx::write(&unsupported) else {
            panic!("saving a merge across a section boundary must fail");
        };
        assert!(error.contains("セクション区切り"));
    }

    #[test]
    fn paragraph_merge_keeps_inherited_typography_and_foreign_run_metadata_after_save() {
        let mut doc = fixture();
        let original = doc.clone();
        let mut engine = TextEngine::default();
        let before = typography(&doc, &mut engine);
        assert_eq!(
            before.iter().map(|g| g.1).collect::<Vec<_>>(),
            [20., 12., 12.]
        );
        assert!(before[0].2 >= 600 && before[1].2 < 600 && before[2].2 >= 600);
        doc.set_text_edit("ABC", Some(1..2));
        assert_eq!(typography(&doc, &mut engine), before);
        for i in 0..3 {
            let path = std::env::temp_dir()
                .join(format!("wxele-merge-style-{}-{i}.docx", std::process::id()));
            formats::save(&mut doc, &path).unwrap();
            let package = Package::read(&path).unwrap();
            assert_eq!(package.parts["word/styles.xml"], STYLES.as_bytes());
            assert_eq!(package.parts["word/media/retained.bin"], [1, 2, 255]);
            let root = package.get("word/document.xml").unwrap();
            let body = root.child_ns("body", W).unwrap();
            let p = body.child_ns("p", W).unwrap();
            assert_eq!(
                p.child_ns("pPr", W)
                    .unwrap()
                    .child_ns("pStyle", W)
                    .unwrap()
                    .attr("w:val"),
                Some("Left")
            );
            let runs: Vec<_> = p
                .elements()
                .filter(|e| e.local() == "r" && e.namespace_uri() == Some(W))
                .collect();
            let props = runs[1].child_ns("rPr", W).unwrap();
            assert!(
                props
                    .elements()
                    .any(|e| e.namespace_uri() == Some("urn:metadata") && e.local() == "keep")
            );
            let fonts = props.child_ns("rFonts", W).unwrap();
            assert!(
                fonts
                    .attrs
                    .iter()
                    .any(|(key, value)| key == "m:keep" && value == "fonts")
            );
            assert_eq!(fonts.attr("w:ascii"), Some("Georgia"));
            assert_eq!(fonts.attr("w:hAnsi"), Some("Calibri"));
            assert_eq!(fonts.attr("w:eastAsia"), Some("Yu Gothic"));
            assert_eq!(fonts.attr("w:cs"), Some("Tahoma"));
            doc = formats::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!(typography(&doc, &mut engine), before);
        }
        if let Some(output) = std::env::var_os("WXELE_WORD_MERGE_QA_DIR") {
            let output = std::path::PathBuf::from(output);
            std::fs::create_dir_all(&output).unwrap();
            for (name, mut document) in [("before", original), ("merged", doc.clone())] {
                let path = output.join(format!("{name}.docx"));
                formats::save(&mut document, &path).unwrap();
                let document = formats::open(&path).unwrap();
                let pages = layout::pages(&document, &mut engine).unwrap();
                assert_eq!(pages.len(), 1);
                assert_eq!(
                    crate::pdf::export(&pages, &mut engine, &output.join(format!("{name}.pdf")))
                        .unwrap(),
                    0
                );
                let (w, h, pixels) = engine.raster(&pages[0], 4.);
                ::image::save_buffer(
                    output.join(format!("{name}-engine.png")),
                    &pixels,
                    w,
                    h,
                    ::image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
        // Unaffected character-style properties keep their live style link.
        doc.word_parts.insert(
            "word/styles.xml".into(),
            STYLES.replace("2255AA", "00AA00").into_bytes(),
        );
        assert_eq!(typography(&doc, &mut engine)[2].3, [0, 170, 0]);
    }
}
