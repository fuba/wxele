pub(crate) mod paragraph_styles;
pub(crate) mod inline_picture;
pub(crate) mod lists;
use super::docx_styles::{Styles, first_run, on};
use super::*;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

pub(crate) fn vertical_section(section: &Element) -> bool {
    matches!(
        section
            .child_ns("textDirection", W)
            .and_then(|direction| direction.attr("w:val")),
        Some("tbRl" | "rl")
    )
}

pub(crate) fn section_vertical(doc: &Document, index: usize) -> Result<bool> {
    let Some(root) = super::word_document(doc)? else {
        return Ok(false);
    };
    Ok(paragraph_section_is_vertical(&root, index))
}

pub(super) fn paragraph_section_is_vertical(root: &Element, index: usize) -> bool {
    let sections = page_sections(root);
    sections
        .iter()
        .find(|(end, _)| index < *end)
        .or_else(|| sections.last())
        .is_some_and(|(_, section)| vertical_section(section))
}

pub(crate) fn set_section_vertical(
    doc: &mut Document,
    index: usize,
    vertical: bool,
) -> Result<bool> {
    edit_section(doc, index, |section| {
        let value = if vertical { "tbRl" } else { "lrTb" };
        if let Some(direction) = section.child_ns_mut("textDirection", W) {
            let old = direction.attr("w:val");
            if old == Some(value) || (vertical && old == Some("rl")) {
                return false;
            }
            direction.set("w:val", value);
        } else if vertical {
            section.push(section.new_child("textDirection").with("w:val", value));
        } else {
            return false;
        }
        order_section_properties(section);
        true
    })
}
pub(super) fn body_paragraphs<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    if e.namespace_uri() == Some(W) && e.local() == "p" {
        out.push(e);
        return;
    }
    for child in e.elements() {
        body_paragraphs(child, out);
    }
}
pub(crate) fn page_sections(root: &Element) -> Vec<(usize, &Element)> {
    let Some(body) = root.child_ns("body", W) else {
        return vec![];
    };
    let mut paragraphs = vec![];
    body_paragraphs(body, &mut paragraphs);
    let mut sections = paragraphs
        .iter()
        .enumerate()
        .filter_map(|(index, p)| {
            p.child_ns("pPr", W)
                .and_then(|properties| properties.child_ns("sectPr", W))
                .map(|section| (index + 1, section))
        })
        .collect::<Vec<_>>();
    if let Some(final_section) = body.child_ns("sectPr", W) {
        sections.push((paragraphs.len(), final_section));
    }
    sections
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionStart {
    Next,
    Odd,
    Even,
    Continuous,
    Column,
}
impl SectionStart {
    fn xml_value(self) -> &'static str {
        match self {
            Self::Next => "nextPage",
            Self::Odd => "oddPage",
            Self::Even => "evenPage",
            Self::Continuous => "continuous",
            Self::Column => "nextColumn",
        }
    }
}
impl std::fmt::Display for SectionStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Next => "次ページ",
            Self::Odd => "奇数ページ",
            Self::Even => "偶数ページ",
            Self::Continuous => "同じページ",
            Self::Column => "次の段",
        })
    }
}

pub(crate) fn section_start(section: &Element) -> Option<SectionStart> {
    match section
        .child_ns("type", W)
        .and_then(|kind| kind.attr("w:val"))
    {
        None | Some("nextPage") => Some(SectionStart::Next),
        Some("oddPage") => Some(SectionStart::Odd),
        Some("evenPage") => Some(SectionStart::Even),
        Some("continuous") => Some(SectionStart::Continuous),
        Some("nextColumn") => Some(SectionStart::Column),
        _ => None,
    }
}

pub(crate) fn page_sections_supported(sections: &[(usize, &Element)]) -> bool {
    sections
        .iter()
        .skip(1)
        .all(|(_, section)| section_start(section).is_some())
}

fn section_after_boundary(root: &Element, index: usize) -> Option<&Element> {
    page_sections(root)
        .windows(2)
        .find(|sections| sections[0].0 == index)
        .map(|sections| sections[1].1)
}

pub(crate) fn section_break_before(doc: &Document, index: usize) -> Result<Option<SectionStart>> {
    Ok(super::word_document(doc)?
        .as_ref()
        .and_then(|root| section_after_boundary(root, index))
        .and_then(section_start))
}

pub(crate) fn remove_section_break_before(doc: &mut Document, index: usize) -> Result<bool> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    let Some(mut root) = super::word_document(doc)? else {
        return Ok(false);
    };
    let sections = page_sections(&root);
    let Some(pair) = sections.windows(2).find(|pair| pair[0].0 == index) else {
        return Ok(false);
    };
    let mut source = vec![];
    body_paragraphs(&root, &mut source);
    if source.len() != paragraphs.len() {
        return Err("セクションと本文の段落数が一致しません。".into());
    }
    let (mut end, following) = pair[1];
    let previous = pair[0].1;
    let is_final = root
        .child_ns("body", W)
        .and_then(|body| body.child_ns("sectPr", W))
        .is_some_and(|last| std::ptr::eq(last, following));
    let start = previous.child_ns("type", W).cloned();
    let inherited = previous
        .elements()
        .filter(|reference| {
            reference.namespace_uri() == Some(W)
                && matches!(reference.local(), "headerReference" | "footerReference")
                && !following.elements().any(|other| {
                    other.namespace_uri() == Some(W)
                        && other.local() == reference.local()
                        && other.attr("w:type").unwrap_or("default")
                            == reference.attr("w:type").unwrap_or("default")
                })
        })
        .cloned()
        .collect::<Vec<_>>();
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    let paragraph =
        paragraph_at_mut(body, &mut { index }).ok_or("セクションの直前の段落が見つかりません。")?;
    paragraph
        .child_ns_mut("pPr", W)
        .ok_or("段落の設定が見つかりません。")?
        .remove_ns("sectPr", W);
    let following = if is_final {
        body.child_ns_mut("sectPr", W).unwrap()
    } else {
        paragraph_section_mut(body, &mut end).ok_or("次のセクションが見つかりません。")?
    };
    // The merged section keeps the following formatting and the surviving entry boundary.
    following.remove_ns("type", W);
    if let Some(start) = start {
        following.push(start);
    }
    for reference in inherited {
        following.push(reference);
    }
    order_section_properties(following);
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(true)
}

pub(crate) fn set_section_break_before(
    doc: &mut Document,
    index: usize,
    start: SectionStart,
) -> Result<bool> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    if index == 0 || index >= paragraphs.len() {
        return Err("セクション区切りは文書の先頭以外の段落の前に挿入できます。".into());
    }
    if let Some(root) = super::word_document(doc)?
        && page_sections(&root).len() > 1
    {
        let mut source = vec![];
        body_paragraphs(&root, &mut source);
        if source.len() != paragraphs.len() {
            return Err("セクションと本文の段落数が一致しません。".into());
        }
        if let Some(section) = section_after_boundary(&root, index) {
            if section_start(section) == Some(start) {
                return Ok(false);
            }
            return edit_section(doc, index, |section| {
                set_value_property(section, "type", start.xml_value());
                order_section_properties(section);
                true
            });
        }
    }
    let package = write(doc)?;
    let mut root = package.get("word/document.xml")?;
    let body = root.child_ns("body", W).ok_or("文書本文がありません")?;
    let mut source = vec![];
    body_paragraphs(body, &mut source);
    let direct_child = |index: usize| {
        let paragraph: &Element = source.get(index).copied()?;
        body.children
            .iter()
            .position(|node| matches!(node, Node::Element(child) if std::ptr::eq::<Element>(child, paragraph)))
    };
    if direct_child(index).is_none() {
        return Err("表や埋め込み要素の途中にはセクション区切りを挿入できません。".into());
    }
    let previous_node = direct_child(index - 1)
        .ok_or("表や埋め込み要素の途中にはセクション区切りを挿入できません。")?;
    let sections = page_sections(&root);
    if sections.iter().any(|(end, _)| *end == index) {
        return Err("この段落の前にはセクション区切りがあります。".into());
    }
    let (end, section) = sections
        .iter()
        .find(|(end, _)| index < *end)
        .ok_or("現在のセクションが見つかりません。")?;
    let mut end = *end;
    let is_final = root
        .child_ns("body", W)
        .and_then(|body| body.child_ns("sectPr", W))
        .is_some_and(|last| std::ptr::eq(last, *section));
    let mut previous_section = (*section).clone();
    previous_section.remove_ns("sectPrChange", W);
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    let Node::Element(previous) = &mut body.children[previous_node] else {
        unreachable!();
    };
    if previous.child_ns("pPr", W).is_none() {
        previous
            .children
            .insert(0, Node::Element(previous.new_child("pPr")));
    }
    let properties = previous.child_ns_mut("pPr", W).unwrap();
    properties.push(previous_section);
    order_paragraph_properties(properties);
    let following = if is_final {
        body.child_ns_mut("sectPr", W).unwrap()
    } else {
        paragraph_section_mut(body, &mut end).ok_or("次のセクションが見つかりません。")?
    };
    set_value_property(following, "type", start.xml_value());
    following.remove_ns("headerReference", W);
    following.remove_ns("footerReference", W);
    if let Some(number) = following.child_ns_mut("pgNumType", W) {
        number.remove_attribute("w:start");
    }
    order_section_properties(following);
    if doc.package.is_none() && doc.word_parts.is_empty() {
        doc.word_parts.extend(
            package
                .parts
                .into_iter()
                .filter(|(name, _)| name != "word/document.xml"),
        );
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineNumberMode {
    Off,
    Continuous,
    Page,
    Section,
}
impl std::fmt::Display for LineNumberMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "なし",
            Self::Continuous => "通し番号",
            Self::Page => "ページごと",
            Self::Section => "セクションごと",
        })
    }
}

pub(super) fn line_number_mode(section: &Element) -> LineNumberMode {
    let Some(numbering) = section.child_ns("lnNumType", W) else {
        return LineNumberMode::Off;
    };
    match numbering.attr("w:restart") {
        Some("continuous") => LineNumberMode::Continuous,
        Some("newSection") => LineNumberMode::Section,
        _ => LineNumberMode::Page,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineNumberDetails {
    pub first: u16,
    pub interval: u16,
    pub distance: Option<u16>,
}
impl LineNumberDetails {
    pub(super) fn read(section: &Element) -> Self {
        let numbering = section.child_ns("lnNumType", W);
        let number = |name| {
            numbering
                .and_then(|n| n.attr(name))
                .and_then(|v| v.parse::<u16>().ok())
        };
        Self {
            first: number("w:start").unwrap_or(0).saturating_add(1),
            interval: number("w:countBy").filter(|n| *n != 0).unwrap_or(1),
            distance: number("w:distance"),
        }
    }
    pub(crate) fn inputs(self) -> [String; 3] {
        [
            self.first.to_string(),
            self.interval.to_string(),
            self.distance.map_or_else(String::new, |distance| {
                (f32::from(distance) / 20.).to_string()
            }),
        ]
    }
}

pub(crate) fn section_line_number_settings(
    doc: &Document,
    index: usize,
) -> Result<Option<(usize, LineNumberMode, LineNumberDetails)>> {
    let Some(root) = super::word_document(doc)? else {
        return Ok(None);
    };
    let sections = page_sections(&root);
    Ok(sections
        .iter()
        .find(|(end, _)| index < *end)
        .or_else(|| sections.last())
        .map(|(end, section)| {
            (
                *end,
                line_number_mode(section),
                LineNumberDetails::read(section),
            )
        }))
}

#[cfg(test)]
pub(crate) fn section_line_number_mode(doc: &Document, index: usize) -> Result<LineNumberMode> {
    Ok(section_line_number_settings(doc, index)?.map_or(LineNumberMode::Off, |(_, mode, _)| mode))
}

pub(super) fn paragraph_section_mut<'a>(
    element: &'a mut Element,
    remaining: &mut usize,
) -> Option<&'a mut Element> {
    paragraph_at_mut(element, remaining)?
        .child_ns_mut("pPr", W)?
        .child_ns_mut("sectPr", W)
}

fn paragraph_at_mut<'a>(
    element: &'a mut Element,
    remaining: &mut usize,
) -> Option<&'a mut Element> {
    if element.namespace_uri() == Some(W) && element.local() == "p" {
        *remaining -= 1;
        return (*remaining == 0).then_some(element);
    }
    for child in element.elements_mut() {
        if let Some(section) = paragraph_at_mut(child, remaining) {
            return Some(section);
        }
        if *remaining == 0 {
            break;
        }
    }
    None
}

pub(crate) fn set_section_line_numbers(
    doc: &mut Document,
    index: usize,
    mode: LineNumberMode,
) -> Result<bool> {
    edit_section_line_numbers(doc, index, mode, None)
}

pub(crate) fn edit_section_line_numbers(
    doc: &mut Document,
    index: usize,
    mode: LineNumberMode,
    details: Option<LineNumberDetails>,
) -> Result<bool> {
    if details.is_some_and(|details| {
        !(1..=32768).contains(&details.first) || !(1..=100).contains(&details.interval)
    }) {
        return Err("行番号の開始値または表示間隔が不正です。".into());
    }
    if mode == LineNumberMode::Off && super::word_document(doc)?.is_none() {
        return Ok(false);
    }
    edit_section(doc, index, |section| {
        if line_number_mode(section) == mode
            && details.is_none_or(|details| LineNumberDetails::read(section) == details)
        {
            return false;
        }
        if mode == LineNumberMode::Off {
            section.remove_ns("lnNumType", W);
        } else {
            if section.child_ns("lnNumType", W).is_none() {
                section.push(section.new_child("lnNumType").with("w:countBy", "1"));
            }
            section.child_ns_mut("lnNumType", W).unwrap().set(
                "w:restart",
                match mode {
                    LineNumberMode::Continuous => "continuous",
                    LineNumberMode::Page => "newPage",
                    LineNumberMode::Section => "newSection",
                    LineNumberMode::Off => unreachable!(),
                },
            );
            if let Some(details) = details {
                let numbering = section.child_ns_mut("lnNumType", W).unwrap();
                numbering.set("w:start", &(details.first - 1).to_string());
                numbering.set("w:countBy", &details.interval.to_string());
                if let Some(distance) = details.distance {
                    numbering.set("w:distance", &distance.to_string());
                } else {
                    numbering.remove_attribute("w:distance");
                }
            }
            order_section_properties(section);
        }
        true
    })
}

pub(super) fn edit_section(
    doc: &mut Document,
    index: usize,
    edit: impl FnOnce(&mut Element) -> bool,
) -> Result<bool> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    let mut new_parts = None;
    let mut root = match super::word_document(doc)? {
        Some(root) => root,

        None => {
            let package = write(doc)?;
            let root = package.get("word/document.xml")?;
            new_parts = Some(package.parts);
            root
        }
    };
    let sections = page_sections(&root);
    let final_section = root
        .child_ns("body", W)
        .and_then(|body| body.child_ns("sectPr", W));
    if sections.iter().any(|(_, section)| {
        final_section.is_none_or(|final_section| !std::ptr::eq(*section, final_section))
    }) {
        let mut source = vec![];
        body_paragraphs(&root, &mut source);
        if source.len() != paragraphs.len() {
            return Err("セクションと本文の段落数が一致しません。".into());
        }
    }
    let target = sections
        .iter()
        .find(|(end, _)| index < *end)
        .or_else(|| sections.last());
    let boundary = target
        .filter(|(_, section)| final_section.is_none_or(|last| !std::ptr::eq(*section, last)))
        .map(|(end, _)| *end);
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    let section = if let Some(mut end) = boundary {
        paragraph_section_mut(body, &mut end).ok_or("Word セクションが見つかりません")?
    } else {
        if body.child_ns("sectPr", W).is_none() {
            body.push(body.new_child("sectPr"));
        }
        body.child_ns_mut("sectPr", W).unwrap()
    };
    if !edit(section) {
        return Ok(false);
    }
    if let Some(parts) = new_parts {
        doc.word_parts.extend(
            parts
                .into_iter()
                .filter(|(name, _)| name != "word/document.xml"),
        );
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(true)
}

pub(crate) fn section_line_grid(doc: &Document, index: usize) -> Result<(usize, u32)> {
    if let Some(root) = super::word_document(doc)? {
        let sections = page_sections(&root);
        if let Some(&(end, section)) = sections
            .iter()
            .find(|(end, _)| index < *end)
            .or_else(|| sections.last())
        {
            return Ok((end, docx_headers::Headers::section_line_grid_twips(section)));
        }
    }
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    Ok((paragraphs.len(), 0))
}

pub(crate) fn set_section_line_grid(doc: &mut Document, index: usize, twips: u32) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if section_line_grid(doc, index)?.1 == twips {
        return Ok(false);
    }
    let (width, height) = section_body_size(doc, index)?;
    let block_extent = if section_vertical(doc, index)? {
        width
    } else {
        height
    };
    if twips > 0 && twips as f32 / 20. > block_extent {
        return Err("行グリッドの間隔が本文の高さを超えています".into());
    }
    edit_section_grid(doc, index, |grid| {
        let mode = match (twips, grid.attr("w:type")) {
            (0, _) => "default",
            (_, Some("linesAndChars")) => "linesAndChars",
            (_, Some("snapToChars")) => "snapToChars",
            _ => "lines",
        };
        grid.set("w:type", mode);
        if twips > 0 {
            grid.set("w:linePitch", &twips.to_string());
        }
    })
}

pub(crate) use docx_headers::CharacterGridMode;
pub(crate) fn section_character_grid(
    doc: &Document,
    index: usize,
) -> Result<(usize, Option<(CharacterGridMode, i32)>)> {
    if let Some(root) = super::word_document(doc)? {
        let sections = page_sections(&root);
        if let Some(&(end, section)) = sections
            .iter()
            .find(|(end, _)| index < *end)
            .or_else(|| sections.last())
        {
            let delta = docx_headers::Headers::section_character_grid(section);
            return Ok((end, delta));
        }
    }
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    Ok((paragraphs.len(), None))
}

pub(crate) fn set_section_character_grid(
    doc: &mut Document,
    index: usize,
    setting: Option<(CharacterGridMode, i32)>,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if section_character_grid(doc, index)?.1 == setting {
        return Ok(false);
    }
    let (_, line_pitch) = section_line_grid(doc, index)?;
    if let Some((_, delta)) = setting {
        if line_pitch == 0 {
            return Err("先にセクションの行グリッドを設定してください".into());
        }
        let package = super::word_package(doc).ok_or("文書の書式が見つかりません")?;
        let root = super::word_document(doc)?.ok_or("文書の書式が見つかりません")?;
        let pitch =
            docx_headers::Headers::normal_grid_font_size(&package, &root)? + delta as f32 / 4096.;
        let width = section_inline_extent(doc, index)?.min(1584.);
        if !(0.1..=width).contains(&pitch) {
            return Err("文字グリッドの幅は 0.1 pt 以上、本文幅以下にしてください".into());
        }
    }
    edit_section_grid(doc, index, |grid| {
        grid.set(
            "w:type",
            match setting {
                Some((CharacterGridMode::Snap, _)) => "snapToChars",
                Some((CharacterGridMode::AddSpacing, _)) => "linesAndChars",
                None if line_pitch > 0 => "lines",
                None => "default",
            },
        );
        if let Some((_, delta)) = setting {
            grid.set("w:charSpace", &delta.to_string());
        }
    })
}

fn edit_section_grid(
    doc: &mut Document,
    index: usize,
    edit: impl FnOnce(&mut Element),
) -> Result<bool> {
    edit_section(doc, index, |section| {
        let mut grid = section
            .child_ns("docGrid", W)
            .cloned()
            .unwrap_or_else(|| section.new_child("docGrid"));
        edit(&mut grid);
        section.remove_ns("docGrid", W);
        section.push(grid);
        order_section_properties(section);
        true
    })
}

pub(crate) fn section_gutter(doc: &Document, index: usize) -> Result<(usize, u32, bool)> {
    if let Some(root) = super::word_document(doc)? {
        let sections = page_sections(&root);
        if let Some(&(end, section)) = sections
            .iter()
            .find(|(end, _)| index < *end)
            .or_else(|| sections.last())
        {
            return Ok((
                end,
                docx_headers::Headers::section_gutter_twips(section),
                docx_headers::Headers::section_rtl_gutter(section),
            ));
        }
    }
    let count = match &doc.content {
        Content::Text(paragraphs) => paragraphs.len(),
        _ => 0,
    };
    Ok((count, 0, false))
}

pub(crate) fn section_fixed_vertical_margins(doc: &Document, index: usize) -> Result<[bool; 2]> {
    let Some(root) = super::word_document(doc)? else {
        return Ok([false; 2]);
    };
    let sections = page_sections(&root);
    Ok(sections
        .get(section_page_index(&sections, index))
        .map_or([false; 2], |(_, section)| {
            docx_headers::Headers::section_fixed_vertical_margins(section)
        }))
}

pub(crate) fn section_margins(doc: &Document, index: usize) -> Result<(usize, PageMargins)> {
    let (target, print, _) = section_page_settings(doc, index)?;
    Ok((target, print.page_margins()))
}

pub(crate) fn section_page_settings(
    doc: &Document,
    index: usize,
) -> Result<(usize, PrintSettings, Option<u32>)> {
    let root = super::word_document(doc)?;
    let sections = root.as_ref().map_or_else(Vec::new, page_sections);
    let target = section_page_index(&sections, index);
    let print = section_prints(&sections, &doc.print).swap_remove(target);
    let code = sections
        .get(target)
        .and_then(|(_, section)| section_paper_code(section));
    Ok((target, print, code))
}

pub(crate) fn set_section_paper(
    doc: &mut Document,
    index: usize,
    print: &PrintSettings,
    code: Option<u32>,
) -> Result<bool> {
    let code = code.filter(|code| {
        *code != 0 || !doc.path
            .as_ref()
            .and_then(|path| path.extension())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("doc"))
    });
    let root = super::word_document(doc)?;
    let sections = root.as_ref().map_or_else(Vec::new, page_sections);
    let target = section_page_index(&sections, index);
    let previous = &section_prints(&sections, &doc.print)[target];
    let previous_code = sections
        .get(target)
        .and_then(|(_, section)| section_paper_code(section))
        .or_else(|| previous.print_paper_code());
    if previous.size() == print.size()
        && previous.landscape == print.landscape
        && code.is_none_or(|code| Some(code) == previous_code)
    {
        return Ok(false);
    }
    let (width, height) = print.size();
    if !crate::paper::valid([width, height]) {
        return Err("用紙の寸法が不正または未対応です".into());
    }
    let final_section = target + 1 >= sections.len();
    if !final_section || code.is_some() {
        edit_section(doc, index, |section| {
            write_section_paper(section, print, code);
            order_section_properties(section);
            true
        })?;
    }
    if final_section {
        doc.print.paper.clone_from(&print.paper);
        doc.print.custom_paper = print.custom_paper;
        doc.print.landscape = print.landscape;
        doc.print.automatic_paper = false;
    }
    Ok(true)
}

const MARGIN_ATTRIBUTES: [&str; 6] = [
    "w:left", "w:right", "w:top", "w:bottom", "w:header", "w:footer",
];

pub(crate) fn set_section_margin(
    doc: &mut Document,
    index: usize,
    side: usize,
    points: f32,
) -> Result<bool> {
    set_section_margins(doc, index, &[(side, points)])
}

pub(crate) fn set_section_margins(
    doc: &mut Document,
    index: usize,
    updates: &[(usize, f32)],
) -> Result<bool> {
    let root = super::word_document(doc)?;
    let sections = root.as_ref().map_or_else(Vec::new, page_sections);
    let target = section_page_index(&sections, index);
    let mut margins = section_prints(&sections, &doc.print)[target].page_margins();
    let before = margins;
    let mut changes = Vec::new();
    for &(side, points) in updates {
        let field = match side {
            0 => &mut margins.left,
            1 => &mut margins.right,
            2 => &mut margins.top,
            3 => &mut margins.bottom,
            4 => &mut margins.header,
            5 => &mut margins.footer,
            _ => return Err("余白の位置が不正です".into()),
        };
        let distance = (points * 20.).round();
        let rounded = distance / 20.;
        if *field != rounded {
            *field = rounded;
            changes.push((side, distance as i32));
        }
    }
    if changes.is_empty() {
        return Ok(false);
    }
    if target + 1 >= sections.len() {
        for &(side, distance) in &changes {
            if distance == 0 && matches!(side, 2 | 3) {
                set_section_fixed_vertical_margin(doc, index, side == 3, false)?;
            }
        }
        doc.print.margins = Some(margins);
        doc.dirty = true;
        return Ok(true);
    }
    edit_section(doc, index, |section| {
        let fixed = docx_headers::Headers::section_fixed_vertical_margins(section);
        if section.child_ns("pgMar", W).is_none() {
            let mut element = section.new_child("pgMar");
            write_page_margins(&mut element, before);
            section.push(element);
            order_section_properties(section);
        }
        let element = section.child_ns_mut("pgMar", W).unwrap();
        for (side, distance) in changes {
            let distance = if matches!(side, 2 | 3) && fixed[side - 2] {
                -distance
            } else {
                distance
            };
            element.set(MARGIN_ATTRIBUTES[side], &distance.to_string());
        }
        true
    })
}

pub(crate) fn set_section_fixed_vertical_margin(
    doc: &mut Document,
    index: usize,
    bottom: bool,
    fixed: bool,
) -> Result<bool> {
    if section_fixed_vertical_margins(doc, index)?[usize::from(bottom)] == fixed {
        return Ok(false);
    }
    let root = super::word_document(doc)?;
    let sections = root.as_ref().map_or_else(Vec::new, page_sections);
    let target = section_page_index(&sections, index);
    let prints = section_prints(&sections, &doc.print);
    let margins = prints.get(target).unwrap_or(&doc.print).page_margins();
    let points = if bottom { margins.bottom } else { margins.top };
    let distance = (points * 20.).round() as u32;
    if fixed && distance == 0 {
        return Err("固定余白には0より大きい距離を指定してください".into());
    }
    edit_section(doc, index, |section| {
        if section.child_ns("pgMar", W).is_none() {
            let mut element = section.new_child("pgMar");
            write_page_margins(&mut element, margins);
            section.push(element);
        }
        let attribute = if bottom { "w:bottom" } else { "w:top" };
        let value = if fixed {
            format!("-{distance}")
        } else {
            distance.to_string()
        };
        section
            .child_ns_mut("pgMar", W)
            .unwrap()
            .set(attribute, &value);
        order_section_properties(section);
        true
    })
}

pub(crate) fn set_section_rtl_gutter(
    doc: &mut Document,
    index: usize,
    enabled: bool,
) -> Result<bool> {
    if section_gutter(doc, index)?.2 == enabled {
        return Ok(false);
    }
    edit_section(doc, index, |section| {
        if enabled {
            if let Some(existing) = section.child_ns_mut("rtlGutter", W) {
                existing.remove_attribute("w:val");
            } else {
                section.push(section.new_child("rtlGutter"));
            }
        } else {
            section.remove_ns("rtlGutter", W);
        }
        order_section_properties(section);
        true
    })
}

pub(crate) fn set_section_gutter(doc: &mut Document, index: usize, twips: u32) -> Result<bool> {
    if twips > u32::from(u16::MAX) {
        return Err("綴じ代は 0〜3276.75 pt で指定してください。".into());
    }
    let (_, previous, _) = section_gutter(doc, index)?;
    if previous == twips {
        return Ok(false);
    }
    if twips > previous {
        let (width, height) = section_body_size(doc, index)?;
        let added = (twips - previous) as f32 / 20.;
        if document_top_gutter(doc)? {
            if height - added < 12. {
                return Err("綴じ代を含めると本文の高さが不足します。".into());
            }
        } else {
            let (_, columns) = section_column_settings(doc, index)?;
            let required = if columns.custom.is_empty() {
                columns.count as f32 + columns.gap * columns.count.saturating_sub(1) as f32
            } else {
                columns.custom.iter().map(|(width, gap)| width + gap).sum()
            };
            if width - added + 0.001 < required.max(12.) {
                return Err("綴じ代を含めると本文幅が不足します。".into());
            }
        }
    }
    write_section_gutter(doc, index, twips)
}

pub(super) fn write_section_gutter(doc: &mut Document, index: usize, twips: u32) -> Result<bool> {
    let root = super::word_document(doc)?;
    let properties = root.as_ref().map_or_else(Vec::new, page_sections);
    let target = section_page_index(&properties, index);
    let prints = section_prints(&properties, &doc.print);
    let margins = prints.get(target).unwrap_or(&doc.print).page_margins();
    edit_section(doc, index, |section| {
        if section.child_ns("pgMar", W).is_none() {
            let mut element = section.new_child("pgMar");
            write_page_margins(&mut element, margins);
            section.push(element);
        }
        section
            .child_ns_mut("pgMar", W)
            .unwrap()
            .set("w:gutter", &twips.to_string());
        order_section_properties(section);
        true
    })
}

pub(crate) struct PageBorderSettings {
    pub end: usize,
    pub display: super::BorderDisplay,
    pub from_page: bool,
    pub behind: bool,
    pub has_lines: bool,
    pub edge_visible: bool,
    pub line: Option<PageBorderLine>,
    pub measures: [Option<u32>; 2],
    pub color: Option<PageBorderColor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageBorderColor {
    Automatic,
    Rgb([u8; 3]),
}

impl PageBorderColor {
    fn read(edge: &Element) -> Option<Self> {
        if edge.attr("w:themeColor").is_some() {
            return None;
        }
        match edge.attr("w:color") {
            None | Some("auto") => Some(Self::Automatic),
            Some(value) => super::colors::rgb(value).map(Self::Rgb),
        }
    }
}

impl std::fmt::Display for PageBorderColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Automatic => f.write_str("自動"),
            Self::Rgb([r, g, b]) => write!(f, "#{r:02X}{g:02X}{b:02X}"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum PageBorderMeasure {
    Width,
    Spacing,
}

impl PageBorderMeasure {
    pub(crate) const ALL: [Self; 2] = [Self::Width, Self::Spacing];

    fn attribute(self) -> &'static str {
        match self {
            Self::Width => "w:sz",
            Self::Spacing => "w:space",
        }
    }

    fn scale(self) -> f64 {
        match self {
            Self::Width => 8.,
            Self::Spacing => 1.,
        }
    }

    fn range(self) -> std::ops::RangeInclusive<u32> {
        match self {
            Self::Width => 2..=96,
            Self::Spacing => 0..=31,
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Width => "太さ pt",
            Self::Spacing => "間隔 pt",
        }
    }

    pub(crate) fn parse(self, input: &str) -> Option<u32> {
        let value = input.trim().parse::<f64>().ok()? * self.scale();
        let units = value as u32;
        (value == f64::from(units) && self.range().contains(&units)).then_some(units)
    }

    pub(crate) fn text(self, settings: &PageBorderSettings) -> String {
        settings.measures[self as usize]
            .map(|value| (f64::from(value) / self.scale()).to_string())
            .unwrap_or_default()
    }

    fn read(self, edge: &Element) -> u32 {
        edge.attr(self.attribute())
            .and_then(|value| value.parse().ok())
            .unwrap_or(match self {
                Self::Width => 4,
                Self::Spacing => 0,
            })
    }
}

const PAGE_BORDER_EDGES: [&str; 4] = ["top", "left", "bottom", "right"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PageBorderTarget {
    #[default]
    All,
    Top,
    Left,
    Bottom,
    Right,
}

impl PageBorderTarget {
    pub(crate) const ALL: [Self; 5] = [Self::All, Self::Top, Self::Left, Self::Bottom, Self::Right];

    fn edges(self) -> &'static [&'static str] {
        match self {
            Self::All => &PAGE_BORDER_EDGES,
            Self::Top => &["top"],
            Self::Left => &["left"],
            Self::Bottom => &["bottom"],
            Self::Right => &["right"],
        }
    }
}

impl std::fmt::Display for PageBorderTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::All => "四辺",
            Self::Top => "上辺",
            Self::Left => "左辺",
            Self::Bottom => "下辺",
            Self::Right => "右辺",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageBorderLine {
    Single,
    Thick,
    Double,
    Triple,
    Dotted,
    Dashed,
    DashSmallGap,
    DotDash,
    DotDotDash,
    Wave,
    DoubleWave,
    ThinThickSmallGap,
    ThickThinSmallGap,
    ThinThickThinSmallGap,
    ThinThickMediumGap,
    ThickThinMediumGap,
    ThinThickThinMediumGap,
    ThinThickLargeGap,
    ThickThinLargeGap,
    ThinThickThinLargeGap,
}

impl PageBorderLine {
    pub(crate) const PAGE_STYLES: [Self; 20] = [
        Self::Single,
        Self::Thick,
        Self::Double,
        Self::Triple,
        Self::Dotted,
        Self::Dashed,
        Self::DashSmallGap,
        Self::DotDash,
        Self::DotDotDash,
        Self::Wave,
        Self::DoubleWave,
        Self::ThinThickSmallGap,
        Self::ThickThinSmallGap,
        Self::ThinThickThinSmallGap,
        Self::ThinThickMediumGap,
        Self::ThickThinMediumGap,
        Self::ThinThickThinMediumGap,
        Self::ThinThickLargeGap,
        Self::ThickThinLargeGap,
        Self::ThinThickThinLargeGap,
    ];
    pub(crate) const PARAGRAPH_STYLES: &'static [Self] = Self::PAGE_STYLES.split_at(9).0;

    pub(crate) fn xml(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Thick => "thick",
            Self::Double => "double",
            Self::Triple => "triple",
            Self::Dotted => "dotted",
            Self::Dashed => "dashed",
            Self::DashSmallGap => "dashSmallGap",
            Self::DotDash => "dotDash",
            Self::DotDotDash => "dotDotDash",
            Self::Wave => "wave",
            Self::DoubleWave => "doubleWave",
            Self::ThinThickSmallGap => "thinThickSmallGap",
            Self::ThickThinSmallGap => "thickThinSmallGap",
            Self::ThinThickThinSmallGap => "thinThickThinSmallGap",
            Self::ThinThickMediumGap => "thinThickMediumGap",
            Self::ThickThinMediumGap => "thickThinMediumGap",
            Self::ThinThickThinMediumGap => "thinThickThinMediumGap",
            Self::ThinThickLargeGap => "thinThickLargeGap",
            Self::ThickThinLargeGap => "thickThinLargeGap",
            Self::ThinThickThinLargeGap => "thinThickThinLargeGap",
        }
    }

    pub(super) fn read(edge: &Element) -> Option<Self> {
        let value = edge.attr("w:val").unwrap_or("single");
        Self::PAGE_STYLES
            .into_iter()
            .find(|line| line.xml() == value)
    }
}

impl std::fmt::Display for PageBorderLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Single => "実線",
            Self::Thick => "太線",
            Self::Double => "二重線",
            Self::Triple => "三重線",
            Self::Dotted => "点線",
            Self::Dashed => "破線",
            Self::DashSmallGap => "短い破線",
            Self::DotDash => "一点鎖線",
            Self::DotDotDash => "二点鎖線",
            Self::Wave => "波線",
            Self::DoubleWave => "二重波線",
            Self::ThinThickSmallGap => "細太（狭）",
            Self::ThickThinSmallGap => "太細（狭）",
            Self::ThinThickThinSmallGap => "細太細（狭）",
            Self::ThinThickMediumGap => "細太（中）",
            Self::ThickThinMediumGap => "太細（中）",
            Self::ThinThickThinMediumGap => "細太細（中）",
            Self::ThinThickLargeGap => "細太（広）",
            Self::ThickThinLargeGap => "太細（広）",
            Self::ThinThickThinLargeGap => "細太細（広）",
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub enum PageBorderEdit {
    Display(super::BorderDisplay),
    FromPage(bool),
    Behind(bool),
    Line(PageBorderLine),
    Measure(PageBorderMeasure, u32),
    Color(PageBorderColor),
    Edge(bool),
}

pub(crate) fn section_page_borders(
    doc: &Document,
    index: usize,
    target: PageBorderTarget,
) -> Result<PageBorderSettings> {
    let Some(root) = super::word_document(doc)? else {
        return Ok(page_border_settings(0, None, target));
    };
    let sections = page_sections(&root);
    Ok(sections
        .iter()
        .find(|(end, _)| index < *end)
        .or_else(|| sections.last())
        .map_or_else(
            || page_border_settings(0, None, target),
            |(end, section)| page_border_settings(*end, section.child_ns("pgBorders", W), target),
        ))
}

fn page_border_settings(
    end: usize,
    element: Option<&Element>,
    target: PageBorderTarget,
) -> PageBorderSettings {
    let edges = || {
        target.edges().iter().filter_map(|name| {
            let edge = element?.child_ns(name, W)?;
            Some((edge, PageBorderLine::read(edge)?))
        })
    };
    let mut lines = edges().map(|(_, line)| line);
    let first = lines.next();
    let line = first.filter(|first| lines.all(|line| line == *first));
    let mut colors = edges().map(|(edge, _)| PageBorderColor::read(edge));
    let color = colors
        .next()
        .flatten()
        .filter(|first| colors.all(|color| color == Some(*first)));
    PageBorderSettings {
        end,
        display: element.map_or(super::BorderDisplay::Off, super::BorderDisplay::read),
        from_page: element.and_then(|borders| borders.attr("w:offsetFrom")) == Some("page"),
        behind: element.and_then(|borders| borders.attr("w:zOrder")) == Some("back"),
        has_lines: first.is_some(),
        edge_visible: target != PageBorderTarget::All
            && element
                .and_then(|borders| borders.child_ns(target.edges()[0], W))
                .is_some_and(|edge| !matches!(edge.attr("w:val"), Some("nil" | "none"))),
        line,
        color,
        measures: PageBorderMeasure::ALL.map(|measure| {
            let mut values = edges().map(|(edge, _)| measure.read(edge));
            values
                .next()
                .filter(|first| values.all(|value| value == *first))
        }),
    }
}

pub(crate) fn set_section_page_borders(
    doc: &mut Document,
    index: usize,
    target: PageBorderTarget,
    edit: PageBorderEdit,
) -> Result<bool> {
    let current = section_page_borders(doc, index, target)?;
    let unchanged = match edit {
        PageBorderEdit::Display(display) => current.display == display,
        PageBorderEdit::FromPage(value) => current.from_page == value,
        PageBorderEdit::Behind(value) => current.behind == value,
        PageBorderEdit::Line(line) => !current.has_lines || current.line == Some(line),
        PageBorderEdit::Measure(measure, value) => {
            if !measure.range().contains(&value) {
                return Err("ページ枠線の太さまたは間隔が範囲外です。".into());
            }
            !current.has_lines || current.measures[measure as usize] == Some(value)
        }
        PageBorderEdit::Color(color) => !current.has_lines || current.color == Some(color),
        PageBorderEdit::Edge(visible) => {
            target == PageBorderTarget::All || current.edge_visible == visible
        }
    };
    if unchanged
        || (current.display == super::BorderDisplay::Off
            && !matches!(edit, PageBorderEdit::Display(_)))
    {
        return Ok(false);
    }
    edit_section(doc, index, |section| {
        let display = match edit {
            PageBorderEdit::Display(display) => display,
            PageBorderEdit::FromPage(value) => {
                let Some(borders) = section.child_ns_mut("pgBorders", W) else {
                    return false;
                };
                borders.set("w:offsetFrom", if value { "page" } else { "text" });
                return true;
            }
            PageBorderEdit::Behind(value) => {
                let Some(borders) = section.child_ns_mut("pgBorders", W) else {
                    return false;
                };
                borders.set("w:zOrder", if value { "back" } else { "front" });
                return true;
            }
            PageBorderEdit::Line(line) => {
                let Some(borders) = section.child_ns_mut("pgBorders", W) else {
                    return false;
                };
                for name in target.edges() {
                    if let Some(edge) = borders.child_ns_mut(name, W)
                        && PageBorderLine::read(edge).is_some_and(|current| current != line)
                    {
                        edge.set("w:val", line.xml());
                    }
                }
                return true;
            }
            PageBorderEdit::Measure(measure, value) => {
                let Some(borders) = section.child_ns_mut("pgBorders", W) else {
                    return false;
                };
                let xml = value.to_string();
                for name in target.edges() {
                    if let Some(edge) = borders.child_ns_mut(name, W)
                        && PageBorderLine::read(edge).is_some()
                        && measure.read(edge) != value
                    {
                        edge.set(measure.attribute(), &xml);
                    }
                }
                return true;
            }
            PageBorderEdit::Color(color) => {
                let Some(borders) = section.child_ns_mut("pgBorders", W) else {
                    return false;
                };
                let xml = match color {
                    PageBorderColor::Automatic => "auto".into(),
                    PageBorderColor::Rgb([r, g, b]) => format!("{r:02X}{g:02X}{b:02X}"),
                };
                for name in target.edges() {
                    if let Some(edge) = borders.child_ns_mut(name, W)
                        && PageBorderLine::read(edge).is_some()
                        && PageBorderColor::read(edge) != Some(color)
                    {
                        edge.set("w:color", &xml);
                        for attribute in ["w:themeColor", "w:themeTint", "w:themeShade"] {
                            edge.remove_attribute(attribute);
                        }
                    }
                }
                return true;
            }
            PageBorderEdit::Edge(visible) => {
                let Some(borders) = section.child_ns_mut("pgBorders", W) else {
                    return false;
                };
                let name = target.edges()[0];
                if !visible {
                    borders.remove_ns(name, W);
                } else if let Some(edge) = borders.child_ns_mut(name, W) {
                    edge.set("w:val", "single");
                } else {
                    let later = &PAGE_BORDER_EDGES[PAGE_BORDER_EDGES
                        .iter()
                        .position(|edge| *edge == name)
                        .unwrap()
                        + 1..];
                    let index = borders.children.iter().position(|node| {
                        matches!(node, Node::Element(edge) if edge.namespace_uri() == Some(W) && later.contains(&edge.local()))
                    }).unwrap_or(borders.children.len());
                    let edge = default_page_border_edge(borders, name);
                    borders.children.insert(index, Node::Element(edge));
                }
                return true;
            }
        };
        if let Some(display) = display.xml() {
            if let Some(borders) = section.child_ns_mut("pgBorders", W) {
                borders.set("w:display", display);
            } else {
                let mut borders = section
                    .new_child("pgBorders")
                    .with("w:display", display)
                    .with("w:offsetFrom", "page");
                for edge in PAGE_BORDER_EDGES {
                    borders.push(default_page_border_edge(&borders, edge));
                }
                section.push(borders);
                order_section_properties(section);
            }
        } else {
            section.remove_ns("pgBorders", W);
        }
        true
    })
}

fn default_page_border_edge(borders: &Element, name: &str) -> Element {
    borders
        .new_child(name)
        .with("w:val", "single")
        .with("w:sz", "8")
        .with("w:space", "24")
        .with("w:color", "000000")
}

pub(crate) fn section_page_alignment(doc: &Document, index: usize) -> Result<PageAlignment> {
    let Some(root) = super::word_document(doc)? else {
        return Ok(PageAlignment::Top);
    };
    let sections = page_sections(&root);
    Ok(sections
        .iter()
        .find(|(end, _)| index < *end)
        .or_else(|| sections.last())
        .map_or(PageAlignment::Top, |(_, section)| {
            PageAlignment::read(section)
        }))
}

pub(crate) fn set_section_page_alignment(
    doc: &mut Document,
    index: usize,
    alignment: PageAlignment,
) -> Result<bool> {
    if section_page_alignment(doc, index)? == alignment {
        return Ok(false);
    }
    edit_section(doc, index, |section| {
        set_value_property(
            section,
            "vAlign",
            match alignment {
                PageAlignment::Top => "top",
                PageAlignment::Center => "center",
                PageAlignment::Bottom => "bottom",
                PageAlignment::Justify => "both",
            },
        );
        order_section_properties(section);
        true
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageNumberFormat {
    Decimal,
    FullWidth,
    UpperRoman,
    LowerRoman,
    UpperLetter,
    LowerLetter,
    JapaneseCounting,
    JapaneseLegal,
    AiueoFullWidth,
    IrohaFullWidth,
    IdeographDigital,
    Ganada,
    Chosung,
}
impl PageNumberFormat {
    pub(crate) const ALL: [Self; 13] = [
        Self::Decimal,
        Self::FullWidth,
        Self::UpperRoman,
        Self::LowerRoman,
        Self::UpperLetter,
        Self::LowerLetter,
        Self::JapaneseCounting,
        Self::JapaneseLegal,
        Self::AiueoFullWidth,
        Self::IrohaFullWidth,
        Self::IdeographDigital,
        Self::Ganada,
        Self::Chosung,
    ];
    pub(super) fn xml(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::FullWidth => "decimalFullWidth",
            Self::UpperRoman => "upperRoman",
            Self::LowerRoman => "lowerRoman",
            Self::UpperLetter => "upperLetter",
            Self::LowerLetter => "lowerLetter",
            Self::JapaneseCounting => "japaneseCounting",
            Self::JapaneseLegal => "japaneseLegal",
            Self::AiueoFullWidth => "aiueoFullWidth",
            Self::IrohaFullWidth => "irohaFullWidth",
            Self::IdeographDigital => "ideographDigital",
            Self::Ganada => "ganada",
            Self::Chosung => "chosung",
        }
    }
}
impl std::fmt::Display for PageNumberFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Decimal => "1, 2, 3",
            Self::FullWidth => "１, ２, ３",
            Self::UpperRoman => "I, II, III",
            Self::LowerRoman => "i, ii, iii",
            Self::UpperLetter => "A, B, C",
            Self::LowerLetter => "a, b, c",
            Self::JapaneseCounting => "一、二、三",
            Self::JapaneseLegal => "壱、弐、参",
            Self::AiueoFullWidth => "ア、イ、ウ",
            Self::IrohaFullWidth => "イ、ロ、ハ",
            Self::IdeographDigital => "一、二、一〇",
            Self::Ganada => "가, 나, 다",
            Self::Chosung => "ㄱ, ㄴ, ㄷ",
        })
    }
}

pub(crate) fn section_page_number(
    doc: &Document,
    index: usize,
) -> Result<(usize, Option<u32>, Option<PageNumberFormat>)> {
    if let Some(root) = super::word_document(doc)? {
        let sections = page_sections(&root);
        if let Some((end, section)) = sections
            .iter()
            .find(|(end, _)| index < *end)
            .or_else(|| sections.last())
        {
            let (start, format) = section_number_properties(section);
            return Ok((*end, start, format));
        }
    }
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    Ok((paragraphs.len(), None, Some(PageNumberFormat::Decimal)))
}

pub(super) fn section_number_properties(
    section: &Element,
) -> (Option<u32>, Option<PageNumberFormat>) {
    let number = section.child_ns("pgNumType", W);
    let format = number
        .and_then(|number| number.attr("w:fmt"))
        .unwrap_or("decimal");
    (
        number
            .and_then(|number| number.attr("w:start"))
            .and_then(|start| start.parse().ok()),
        PageNumberFormat::ALL
            .into_iter()
            .find(|kind| kind.xml() == format),
    )
}

pub(crate) fn set_section_page_number(
    doc: &mut Document,
    index: usize,
    start: Option<u32>,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if start.is_some_and(|start| start > 2_147_483_646) {
        return Err("ページ開始番号は 0〜2147483646 で指定してください".into());
    }
    if section_page_number(doc, index)?.1 == start {
        return Ok(false);
    }
    edit_page_number_attribute(
        doc,
        index,
        "w:start",
        start.map(|start| start.to_string()).as_deref(),
    )
}

pub(crate) fn set_section_page_number_format(
    doc: &mut Document,
    index: usize,
    format: PageNumberFormat,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if section_page_number(doc, index)?.2 == Some(format) {
        return Ok(false);
    }
    edit_page_number_attribute(doc, index, "w:fmt", Some(format.xml()))
}

fn edit_page_number_attribute(
    doc: &mut Document,
    index: usize,
    attribute: &str,
    value: Option<&str>,
) -> Result<bool> {
    edit_section(doc, index, |section| {
        if section.child_ns("pgNumType", W).is_none() {
            section.push(section.new_child("pgNumType"));
        }
        let number = section.child_ns_mut("pgNumType", W).unwrap();
        if let Some(value) = value {
            number.set(attribute, value);
        } else {
            number.remove_attribute(attribute);
        }
        order_section_properties(section);
        true
    })
}

#[derive(PartialEq)]
pub(crate) struct SectionColumns {
    pub count: usize,
    pub gap: f32,
    pub separator: bool,
    pub custom: Vec<(f32, f32)>,
    pub right_to_left: bool,
}

pub(crate) fn section_column_settings(
    doc: &Document,
    index: usize,
) -> Result<(usize, SectionColumns)> {
    let root = super::word_document(doc)?;
    let sections = root.as_ref().map_or_else(Vec::new, page_sections);
    let target = sections
        .iter()
        .find(|(end, _)| index < *end)
        .or_else(|| sections.last());
    Ok((
        target.map_or(0, |(end, _)| *end),
        section_columns(target.map(|(_, section)| *section))?,
    ))
}

pub(crate) fn section_equal_column_count(doc: &Document, index: usize) -> Result<Option<usize>> {
    let (_, columns) = section_column_settings(doc, index)?;
    Ok(columns.custom.is_empty().then_some(columns.count))
}

impl SectionColumns {
    pub(crate) fn equal_gap_input(&self) -> Option<String> {
        (self.custom.is_empty() && self.count > 1).then(|| self.gap.to_string())
    }
    pub(crate) fn custom_input(&self) -> String {
        self.custom
            .iter()
            .enumerate()
            .map(|(index, (width, gap))| {
                if index + 1 == self.custom.len() || *gap == 0. {
                    width.to_string()
                } else {
                    format!("{width}:{gap}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub(crate) fn section_prints(
    properties: &[(usize, &Element)],
    final_print: &PrintSettings,
) -> Vec<PrintSettings> {
    let mut prints = vec![final_print.clone()];
    for (_, section) in properties.iter().rev().skip(1) {
        let mut print = if matches!(section_start(section), Some(SectionStart::Continuous)) {
            prints.last().unwrap().clone()
        } else {
            PrintSettings::default()
        };
        section_print(section, &mut print);
        prints.push(print);
    }
    prints.reverse();
    prints
}

pub(crate) fn set_section_custom_columns(
    doc: &mut Document,
    index: usize,
    columns: &[(u32, u32)],
) -> Result<bool> {
    if !(2..=45).contains(&columns.len())
        || columns.iter().any(|(width, _)| *width < 20)
        || columns.last().is_some_and(|(_, gap)| *gap != 0)
    {
        return Err(
            "段幅は1 pt以上で2～45段を指定し、最後の段の後には間隔を入れないでください。".into(),
        );
    }
    let available = section_inline_extent(doc, index)?;
    let required = columns
        .iter()
        .map(|(width, gap)| f64::from(*width) + f64::from(*gap))
        .sum::<f64>()
        / 20.;
    if !available.is_finite() || required > f64::from(available) + 0.001 {
        return Err(format!(
            "段幅と間隔の合計が本文幅 {available:.2} pt を超えています。"
        ));
    }
    edit_section(doc, index, |section| {
        if section_columns(Some(section)).is_ok_and(|current| {
            current.custom.len() == columns.len()
                && current
                    .custom
                    .iter()
                    .zip(columns)
                    .all(|((w, g), (width, gap))| {
                        (*w * 20.).round() as u32 == *width && (*g * 20.).round() as u32 == *gap
                    })
        }) {
            return false;
        }
        if section.child_ns("cols", W).is_none() {
            section.push(section.new_child("cols"));
        }
        let container = section.child_ns_mut("cols", W).unwrap();
        container.set("w:num", &columns.len().to_string());
        container.set("w:equalWidth", "0");
        let previous = container
            .elements()
            .filter(|column| column.namespace_uri() == Some(W) && column.local() == "col")
            .cloned()
            .collect::<Vec<_>>();
        container.remove_ns("col", W);
        for (index, (width, gap)) in columns.iter().enumerate() {
            let mut column = previous
                .get(index)
                .cloned()
                .unwrap_or_else(|| container.new_child("col"));
            for (attribute, twips) in [("w:w", width), ("w:space", gap)] {
                if !column
                    .attr(attribute)
                    .and_then(page_measure_points)
                    .is_some_and(|points| points >= 0. && (points * 20.).round() as u32 == *twips)
                {
                    column.set(attribute, &twips.to_string());
                }
            }
            container.push(column);
        }
        order_section_properties(section);
        true
    })
}

fn document_top_gutter(doc: &Document) -> Result<bool> {
    if let Some(package) = super::word_package(doc)
        && let Some(path) = docx_theme::related_part(&package, "settings", "word/settings.xml")?
    {
        return Ok(docx_headers::Headers::gutter_at_top(&package.get(&path)?));
    }
    Ok(false)
}

pub(super) fn table_inline_extent(doc: &Document, index: usize) -> Result<f32> {
    let extent = section_inline_extent(doc, index)?;
    let (_, columns) = section_column_settings(doc, index)?;
    if columns.custom.is_empty() {
        let count = columns.count.max(1) as f32;
        Ok((extent - columns.gap * (count - 1.)) / count)
    } else {
        // A table may continue in any subsequent column.
        Ok(columns.custom.iter().map(|&(width, _)| width).fold(extent, f32::min))
    }
}

fn section_inline_extent(doc: &Document, index: usize) -> Result<f32> {
    let (width, height) = section_body_size(doc, index)?;
    Ok(if section_vertical(doc, index)? {
        height
    } else {
        width
    })
}

fn section_body_size(doc: &Document, index: usize) -> Result<(f32, f32)> {
    let root = super::word_document(doc)?;
    let properties = root.as_ref().map_or_else(Vec::new, page_sections);
    let target = section_page_index(&properties, index);
    let prints = section_prints(&properties, &doc.print);
    let print = prints.get(target).unwrap_or(&doc.print);
    let margins = print.page_margins();
    let gutter = properties.get(target).map_or(0., |(_, section)| {
        docx_headers::Headers::section_gutter(section)
    });
    let (width, height) = print.size();
    let width = width - margins.left - margins.right;
    let height = height - margins.top - margins.bottom;
    if gutter > 0. && document_top_gutter(doc)? {
        Ok((width, height - gutter))
    } else {
        Ok((width - gutter, height))
    }
}

fn section_page_index(properties: &[(usize, &Element)], index: usize) -> usize {
    properties
        .iter()
        .position(|(end, _)| index < *end)
        .unwrap_or(properties.len().saturating_sub(1))
}

pub(crate) fn set_section_equal_column_gap(
    doc: &mut Document,
    index: usize,
    gap: u32,
) -> Result<bool> {
    let (_, columns) = section_column_settings(doc, index)?;
    if !columns.custom.is_empty() || columns.count < 2 {
        return Err("段間隔は2段以上の等幅段組で指定してください。".into());
    }
    let available = section_inline_extent(doc, index)?;
    let width = (f64::from(available) - f64::from(gap) / 20. * (columns.count - 1) as f64)
        / columns.count as f64;
    if !width.is_finite() || width < 1. {
        return Err(format!(
            "各段の幅が1 pt以上になる段間隔を指定してください。本文幅は {available:.2} pt です。"
        ));
    }
    if (columns.gap * 20.).round() as u32 == gap {
        return Ok(false);
    }
    edit_section(doc, index, |section| {
        section
            .child_ns_mut("cols", W)
            .unwrap()
            .set("w:space", &gap.to_string());
        true
    })
}

pub(crate) fn set_section_equal_columns(
    doc: &mut Document,
    index: usize,
    count: usize,
) -> Result<bool> {
    if !(1..=3).contains(&count) {
        return Err("段数は1～3の範囲で指定してください。".into());
    }
    if section_equal_column_count(doc, index).ok() == Some(Some(count)) {
        return Ok(false);
    }
    edit_section(doc, index, |section| {
        if section.child_ns("cols", W).is_none() {
            section.push(section.new_child("cols"));
        }
        let columns = section.child_ns_mut("cols", W).unwrap();
        columns.set("w:num", &count.to_string());
        columns.set("w:equalWidth", "1");
        columns.remove_ns("col", W);
        order_section_properties(section);
        true
    })
}
impl Default for SectionColumns {
    fn default() -> Self {
        Self {
            count: 1,
            gap: 0.,
            separator: false,
            custom: vec![],
            right_to_left: false,
        }
    }
}
fn section_right_to_left(section: Option<&Element>) -> bool {
    section
        .and_then(|section| section.child_ns("bidi", W))
        .is_some_and(super::docx_styles::on)
}

pub(crate) fn set_section_column_options(
    doc: &mut Document,
    index: usize,
    separator: Option<bool>,
    right_to_left: Option<bool>,
) -> Result<bool> {
    if let Ok((_, current)) = section_column_settings(doc, index)
        && separator.is_none_or(|value| value == current.separator)
        && right_to_left.is_none_or(|value| value == current.right_to_left)
    {
        return Ok(false);
    }
    edit_section(doc, index, |section| {
        if let Some(separator) = separator {
            if section.child_ns("cols", W).is_none() {
                section.push(section.new_child("cols"));
            }
            section
                .child_ns_mut("cols", W)
                .unwrap()
                .set("w:sep", if separator { "1" } else { "0" });
        }
        if let Some(right_to_left) = right_to_left {
            set_value_property(section, "bidi", if right_to_left { "1" } else { "0" });
        }
        order_section_properties(section);
        true
    })
}

pub(crate) fn section_columns(section: Option<&Element>) -> Result<SectionColumns> {
    let right_to_left = section_right_to_left(section);
    let Some(columns) = section.and_then(|section| section.child_ns("cols", W)) else {
        return Ok(SectionColumns {
            right_to_left,
            ..SectionColumns::default()
        });
    };
    let separator = matches!(columns.attr("w:sep"), Some("1" | "true" | "on"));
    if matches!(columns.attr("w:equalWidth"), Some("0" | "false" | "off")) {
        let mut custom = Vec::new();
        for column in columns
            .elements()
            .filter(|col| col.namespace_uri() == Some(W) && col.local() == "col")
        {
            let points = |value: &str| {
                page_measure_points(value)
                    .filter(|points| *points >= 0.)
                    .ok_or("Word の段幅または段間隔が不正です")
            };
            let width = points(
                column
                    .attr("w:w")
                    .ok_or("Word の段幅が指定されていません")?,
            )?;
            let gap = points(column.attr("w:space").unwrap_or("0"))?;
            custom.push((width, gap));
        }
        if !(1..=45).contains(&custom.len()) {
            return Err("Word の段数が不正です".into());
        }
        return Ok(SectionColumns {
            count: custom.len(),
            gap: 0.,
            separator,
            custom,
            right_to_left,
        });
    }
    let count = columns
        .attr("w:num")
        .unwrap_or("1")
        .parse::<usize>()
        .ok()
        .filter(|count| (1..=45).contains(count))
        .ok_or("Word の段数が不正です")?;
    let gap = page_measure_points(columns.attr("w:space").unwrap_or("720"))
        .filter(|points| *points >= 0.)
        .ok_or("Word の段間隔が不正です")?;
    Ok(SectionColumns {
        count,
        gap,
        separator,
        custom: vec![],
        right_to_left,
    })
}

#[test]
fn word_columns_read_unit_qualified_widths_and_gaps() {
    let mut section = super::xml::parse(
        format!(
            r#"<w:sectPr xmlns:w="{W}"><w:cols w:num="2" w:space="0.5in" w:sep="1"/></w:sectPr>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let equal = section_columns(Some(&section)).unwrap();
    assert_eq!(equal.count, 2);
    assert_eq!(equal.gap, 36.);
    assert!(equal.separator);
    let columns = section.child_ns_mut("cols", W).unwrap();
    columns.set("w:equalWidth", "0");
    columns.push(
        columns
            .new_child("col")
            .with("w:w", "2.5in")
            .with("w:space", "0.635cm"),
    );
    columns.push(columns.new_child("col").with("w:w", "2880"));
    let custom = section_columns(Some(&section)).unwrap();
    assert_eq!(custom.custom, [(180., 18.), (144., 0.)]);
    let columns = section.child_ns_mut("cols", W).unwrap();
    columns.child_ns_mut("col", W).unwrap().set("w:w", "-2in");
    assert!(section_columns(Some(&section)).is_err());
}

pub(crate) fn numbering_root(package: &Package) -> Result<Option<Element>> {
    super::docx_theme::related_part(package, "numbering", "word/numbering.xml")?
        .map(|path| package.get(&path))
        .transpose()
}

pub fn read(p: Package) -> Result<Document> {
    let root = p.get("word/document.xml")?;
    let styles = Styles::read(&p)?;
    let paragraphs = styles.body_styles(&root)?;
    let effective_paragraphs = paragraphs
        .iter()
        .map(|(e, table)| styles.resolve_table_run(e, first_run(e), table))
        .collect::<Result<Vec<_>>>()?;
    let content = paragraphs
        .iter()
        .zip(effective_paragraphs.iter())
        .map(|((e, _), effective)| {
            let properties = effective.child_ns("pPr", W);
            Paragraph {
                format: effective_paragraph_format(effective, &styles.theme),
                page_break_before: properties
                    .and_then(|p| p.child_ns("pageBreakBefore", W))
                    .is_some_and(on),
                text: paragraph_text(e),
                style: style(effective, &paragraph_text(e)),
            }
        })
        .collect();
    let mut d = Document::new(Kind::Document);
    d.content = Content::Text(content);
    if let Some(sec) = root
        .child_ns("body", W)
        .and_then(|e| e.child_ns("sectPr", W))
    {
        section_print(sec, &mut d.print);
    }
    d.warnings.push("本文・表セルのテキストと選択文字の基本書式を編集できます。プレビュー・PDF・印刷は文字区間ごとのフォント・サイズ・色・装飾を描画し、編集欄は太字・斜体・色を表示します。基本表のグリッド・横/縦結合・直接指定の余白/塗り/罫線/行高、対応する行のページ分割を描画します。表スタイルの条件付き指定の一部（表・行の構造や配置など）、自動幅の厳密計算、入れ子/浮動配置や一部の図形には制限があります。本文の横書き・縦書きとルビは印刷レイアウトに表示します。表を含む文書では段落数の変更を制限します。".into());
    let sections = page_sections(&root);
    if sections.len() > 1 && !page_sections_supported(&sections) {
        d.warnings.push("複数セクションの用紙・余白・ヘッダー/フッターの切替は未対応です。末尾のセクション設定で描画し、元のセクションは保持します。".into());
    }
    let mut previous = None;
    let inspect = if page_sections_supported(&sections) {
        sections.as_slice()
    } else {
        &sections[sections.len() - 1..]
    };
    for (_, section) in inspect {
        match super::docx_headers::Headers::read_section(&p, Some(section), previous.as_ref()) {
            Ok(mut headers) => {
                d.warnings.append(&mut headers.warnings);
                previous = Some(headers);
            }
            Err(error) => {
                d.warnings.push(format!("Word ヘッダー/フッターを描画できないためプレビュー・印刷・PDF出力を停止します: {error}。本文の編集・保存では元のパーツを保持します。"));
                break;
            }
        }
    }
    let notes = super::word_notes::read_from(&root, Some(&p));
    d.warnings.extend(notes.issues);
    if !notes.references.is_empty() {
        d.warnings.push(
            "脚注・文末脚注のデータは保存時に保持します。通常の1段横書き本文の脚注と文末脚注は印刷・PDFに表示します。表中の脚注、一部の参照や高度な注の書式には制限があります。"
                .into(),
        );
    }
    d.package = Some(p.into());
    Ok(d)
}
pub(crate) fn section_paper_code(sec: &Element) -> Option<u32> {
    let size = sec.child_ns("pgSz", W)?;
    let [width, height] = [
        page_measure_points(size.attr("w:w")?)?,
        page_measure_points(size.attr("w:h")?)?,
    ];
    let sides = [width.min(height), width.max(height)];
    if let Some(code) = size.attr("w:code").and_then(|code| code.trim().parse::<u32>().ok()) {
        if code == 0 {
            return Some(0);
        }
        // The code can distinguish stocks with matching dimensions.
        if let Some([w, h]) = crate::paper::dimensions_for_code(code)
            && (w.min(h) - sides[0]).abs() < 0.2
            && (w.max(h) - sides[1]).abs() < 0.2
        {
            return Some(code);
        }
    }
    // Producers differ by one twip when converting standard paper sizes.
    let dimensions = sides.map(|points| (points * 20.).round());
    crate::paper::PAPERS
        .iter()
        .find(|(_, _, [w, h])| {
            [w.min(*h), w.max(*h)]
                .into_iter()
                .zip(dimensions)
                .all(|(stock, actual)| ((stock * 20.).round() - actual).abs() <= 1.)
        })
        .map(|(_, code, _)| *code)
}

pub(crate) fn section_paper_sources(sec: &Element) -> [Option<i16>; 2] {
    section_paper_source_codes(sec).map(|code| code.and_then(|code| i16::try_from(code).ok()))
}

pub(super) fn section_paper_source_codes(sec: &Element) -> [Option<u16>; 2] {
    ["w:first", "w:other"].map(|name| {
        sec.child_ns("paperSrc", W)?
            .attr(name)?
            .parse::<u16>()
            .ok()
            .filter(|code| *code > 0)
    })
}

pub(super) fn write_section_paper_sources(
    doc: &mut Document,
    index: usize,
    codes: [Option<u16>; 2],
) -> Result<bool> {
    edit_section(doc, index, |section| {
        if section_paper_source_codes(section) == codes {
            return false;
        }
        section.remove_ns("paperSrc", W);
        if codes.iter().any(Option::is_some) {
            let mut source = section.new_child("paperSrc");
            for (name, code) in ["w:first", "w:other"].into_iter().zip(codes) {
                if let Some(code) = code {
                    source.set(name, &code.to_string());
                }
            }
            section.push(source);
            order_section_properties(section);
        }
        true
    })
}

pub(super) fn page_measure_points(value: &str) -> Option<f32> {
    let value = value.trim();
    if let Ok(twips) = value.parse::<f32>() {
        return twips.is_finite().then_some(twips / 20.);
    }
    crate::paper::universal_points(value, None)
}

pub(super) fn measure_twips(value: &str) -> Option<i32> {
    if let Ok(twips) = value.trim().parse::<i32>() {
        return Some(twips);
    }
    let twips = (f64::from(page_measure_points(value)?) * 20.).round();
    i32::try_from(twips as i64).ok()
}

#[test]
fn docx_save_keeps_implicit_page_settings_until_edited() {
    let mut package = base_package(
        "word/document.xml",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
    );
    package.parts.insert(
        "word/document.xml".into(),
        format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>帳票</w:t></w:r></w:p>
               <w:sectPr/></w:body></w:document>"#,
        )
        .into_bytes(),
    );
    let mut document = read(package).unwrap();
    let expected_size = document.print.size();
    let saved = write(&document).unwrap();
    let xml = saved.get("word/document.xml").unwrap();
    let section = xml
        .child_ns("body", W)
        .unwrap()
        .child_ns("sectPr", W)
        .unwrap();
    assert!(section.child_ns("pgSz", W).is_none());
    assert!(section.child_ns("pgMar", W).is_none());
    assert_eq!(read(saved).unwrap().print.size(), expected_size);

    document.print.landscape = true;
    let saved = write(&document).unwrap();
    let xml = saved.get("word/document.xml").unwrap();
    let section = xml
        .child_ns("body", W)
        .unwrap()
        .child_ns("sectPr", W)
        .unwrap();
    assert_eq!(
        section.child_ns("pgSz", W).unwrap().attr("w:orient"),
        Some("landscape"),
    );
    assert!(section.child_ns("pgMar", W).is_none());
}

#[test]
fn padded_false_page_break_does_not_add_a_print_page() {
    let document = Document::new(Kind::Document);
    let mut package = write(&document).unwrap();
    let body = format!(
        r#"<w:document xmlns:w="{W}"><w:body>
        <w:p><w:r><w:t>Before</w:t></w:r></w:p>
        <w:p><w:pPr><w:pageBreakBefore w:val=" false "/></w:pPr>
        <w:r><w:t>After</w:t></w:r></w:p>
        <w:sectPr/></w:body></w:document>"#
    );
    package
        .parts
        .insert("word/document.xml".into(), body.into_bytes());
    let document = read(package).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    assert_eq!(
        crate::layout::pages(&document, &mut engine).unwrap().len(),
        1
    );

    let reopened = read(write(&document).unwrap()).unwrap();
    assert_eq!(
        crate::layout::pages(&reopened, &mut engine).unwrap().len(),
        1
    );
}

#[test]
fn split_page_break_and_paragraph_mark_moves_only_a_trailing_mark() {
    use crate::layout::{Draw, TextEngine, pages};
    let mut engine = TextEngine::default();
    for trailing in [false, true] {
        let mut positions = Vec::new();
        for option in [
            "",
            r#"<w:splitPgBreakAndParaMark w:val="false"/>"#,
            "<w:splitPgBreakAndParaMark/>",
        ] {
            let next = if trailing {
                "</w:r></w:p><w:p><w:r>"
            } else {
                ""
            };
            let mut package = write(&Document::new(Kind::Document)).unwrap();
            package.parts.insert(
                "word/document.xml".into(),
                format!(
                    r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>前</w:t><w:br w:type="page"/>{next}<w:t>後</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#,
                ).into_bytes(),
            );
            package.parts.insert(
                "word/settings.xml".into(),
                format!(r#"<w:settings xmlns:w="{W}"><w:compat>{option}</w:compat></w:settings>"#)
                    .into_bytes(),
            );
            let doc = read(package).unwrap();
            let reopened = read(write(&doc).unwrap()).unwrap();
            let position = |doc: &Document, engine: &mut TextEngine| {
                let output = pages(doc, engine).unwrap();
                assert_eq!(output.len(), 2);
                output[1]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == "後" => Some(glyph.y),
                        _ => None,
                    })
                    .unwrap()
            };
            let y = position(&doc, &mut engine);
            assert_eq!(position(&reopened, &mut engine), y);
            positions.push(y);
        }
        assert_eq!(positions[0], positions[1]);
        if trailing {
            assert!(positions[2] > positions[0] + 8., "{positions:?}");
        } else {
            assert_eq!(positions[2], positions[0]);
        }
    }
}

#[test]
fn leading_page_break_postpones_before_spacing_unless_suppressed() {
    use crate::layout::{Draw, TextEngine, pages};
    let mut engine = TextEngine::default();
    for before_break in ["", "<w:t>前</w:t>"] {
        let mut positions = Vec::new();
        for option in [
            "",
            r#"<w:suppressSpBfAfterPgBrk w:val="false"/>"#,
            "<w:suppressSpBfAfterPgBrk/>",
        ] {
            let mut package = write(&Document::new(Kind::Document)).unwrap();
            package.parts.insert(
                "word/document.xml".into(),
                format!(
                    r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:spacing w:before="1000"/></w:pPr><w:r>{before_break}<w:br w:type="page"/><w:t>後</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#,
                ).into_bytes(),
            );
            package.parts.insert(
                "word/settings.xml".into(),
                format!(r#"<w:settings xmlns:w="{W}"><w:compat>{option}</w:compat></w:settings>"#)
                    .into_bytes(),
            );
            let doc = read(package).unwrap();
            let reopened = read(write(&doc).unwrap()).unwrap();
            let position = |doc: &Document, engine: &mut TextEngine| {
                let output = pages(doc, engine).unwrap();
                assert_eq!(output.len(), 2);
                output[1]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == "後" => Some(glyph.y),
                        _ => None,
                    })
                    .unwrap()
            };
            let y = position(&doc, &mut engine);
            assert_eq!(position(&reopened, &mut engine), y);
            positions.push(y);
        }
        assert_eq!(positions[0], positions[1]);
        let expected = if before_break.is_empty() { 50. } else { 0. };
        assert!(
            (positions[0] - positions[2] - expected).abs() < 0.01,
            "{positions:?}"
        );
    }
}

#[test]
fn top_line_spacing_compatibility_applies_on_each_page() {
    use crate::layout::{Draw, TextEngine, pages};
    let mut engine = TextEngine::default();
    for rule in ["exact", "atLeast", "auto"] {
        let mut positions = Vec::new();
        for option in [
            "",
            "<w:suppressSpacingAtTopOfPage/>",
            "<w:suppressTopSpacing/>",
        ] {
            let mut package = write(&Document::new(Kind::Document)).unwrap();
            let line = if rule == "auto" { 480 } else { 960 };
            package.parts.insert(
                "word/document.xml".into(),
                format!(
                    r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:spacing w:line="{line}" w:lineRule="{rule}"/></w:pPr><w:r><w:t>東</w:t><w:br/><w:t>京</w:t><w:br/><w:t>都</w:t><w:br w:type="page"/><w:t>大</w:t><w:br/><w:t>阪</w:t><w:br/><w:t>市</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#,
                ).into_bytes(),
            );
            package.parts.insert(
                "word/settings.xml".into(),
                format!(r#"<w:settings xmlns:w="{W}"><w:compat>{option}</w:compat></w:settings>"#)
                    .into_bytes(),
            );
            let doc = read(package).unwrap();
            let reopened = read(write(&doc).unwrap()).unwrap();
            let rows = |doc: &Document, engine: &mut TextEngine| {
                let output = pages(doc, engine).unwrap();
                assert_eq!(output.len(), 2);
                output
                    .iter()
                    .map(|page| {
                        page.draws
                            .iter()
                            .filter_map(|draw| match draw {
                                Draw::Glyph(glyph) => Some(glyph.y),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>()
            };
            let y = rows(&doc, &mut engine);
            assert_eq!(rows(&reopened, &mut engine), y);
            positions.push(y);
        }
        for (option, enabled) in [(1, rule == "atLeast"), (2, rule != "auto")] {
            for (base, changed) in positions[0].iter().zip(&positions[option]) {
                assert_eq!(base.len(), 3);
                assert_eq!(changed.len(), 3);
                if enabled {
                    assert!(base[0] - changed[0] > 8., "{rule}: {base:?} {changed:?}");
                    assert!((changed[2] - changed[1] - 48.).abs() < 0.01);
                } else {
                    assert_eq!(changed, base);
                }
            }
        }
    }
}

#[test]
fn suppress_bottom_spacing_fits_the_final_line_without_its_trailing_leading() {
    use crate::layout::{Draw, TextEngine, pages};
    let mut engine = TextEngine::default();
    for separate in [false, true] {
        let spacing = r#"<w:pPr><w:widowControl w:val="0"/><w:spacing w:before="0" w:after="0" w:line="960" w:lineRule="exact"/></w:pPr>"#;
        let text = ["東", "京", "都", "大", "阪"];
        let paragraphs = if separate {
            text.iter()
                .map(|value| format!("<w:p>{spacing}<w:r><w:t>{value}</w:t></w:r></w:p>"))
                .collect::<String>()
        } else {
            let runs = text
                .map(|value| format!("<w:t>{value}</w:t>"))
                .join("<w:br/>");
            format!("<w:p>{spacing}<w:r>{runs}</w:r></w:p>")
        };
        let mut first_page_positions = Vec::new();
        for (enabled, expected) in [
            (false, &["東京", "都大", "阪"][..]),
            (true, &["東京都", "大阪"][..]),
        ] {
            let mut package = write(&Document::new(Kind::Document)).unwrap();
            package.parts.insert(
                "word/document.xml".into(),
                format!(
                    r#"<w:document xmlns:w="{W}"><w:body>{paragraphs}<w:sectPr><w:pgSz w:w="11906" w:h="4000"/><w:pgMar w:top="700" w:bottom="700" w:left="1440" w:right="1440"/></w:sectPr></w:body></w:document>"#,
                ).into_bytes(),
            );
            package.parts.insert(
                "word/settings.xml".into(),
                format!(r#"<w:settings xmlns:w="{W}"><w:compat><w:suppressBottomSpacing w:val="{}"/></w:compat></w:settings>"#, u8::from(enabled))
                    .into_bytes(),
            );
            let doc = read(package).unwrap();
            let reopened = read(write(&doc).unwrap()).unwrap();
            for doc in [doc, reopened] {
                let output = pages(&doc, &mut engine).unwrap();
                let glyphs: Vec<Vec<_>> = output
                    .iter()
                    .map(|page| {
                        page.draws
                            .iter()
                            .filter_map(|draw| match draw {
                                Draw::Glyph(glyph) => Some(glyph),
                                _ => None,
                            })
                            .collect()
                    })
                    .collect();
                let lines: Vec<String> = glyphs
                    .iter()
                    .map(|page| page.iter().map(|glyph| glyph.unicode.as_str()).collect())
                    .collect();
                assert_eq!(lines, expected, "separate={separate}, enabled={enabled}");
                let initial: Vec<_> = glyphs[0].iter().take(2).map(|glyph| glyph.y).collect();
                if first_page_positions.is_empty() {
                    first_page_positions = initial;
                } else {
                    assert_eq!(initial, first_page_positions);
                }
            }
        }
    }
}

#[test]
fn changing_paper_kind_at_identical_dimensions_saves_the_selected_code() {
    let mut doc = Document::new(Kind::Document);
    doc.set_text("本文");
    let mut print = doc.print.clone();
    for (paper, custom, code) in [
        ("Letter", None, 1),
        ("Letter Small", None, 2),
        ("Letter Small", Some([612., 792.]), 0),
    ] {
        print.paper = paper.into();
        print.custom_paper = custom;
        assert!(set_section_paper(&mut doc, 0, &print, Some(code)).unwrap());
        let saved = write(&doc).unwrap();
        let xml = saved.get("word/document.xml").unwrap();
        let sections = page_sections(&xml);
        assert_eq!(section_paper_code(sections[0].1), Some(code));
        doc = read(saved).unwrap();
        assert_eq!(doc.print.size(), (612., 792.));
        assert_eq!(section_page_settings(&doc, 0).unwrap().2, Some(code));
    }
}

#[test]
fn word_section_reads_paper_and_margins_with_explicit_units() {
    let mut section = super::xml::parse(
        format!(
            r#"<w:sectPr xmlns:w="{W}"><w:pgSz w:w="11in" w:h="8.5in" w:orient="landscape" w:code="1"/><w:pgMar w:left="2.54cm" w:right="25.4mm" w:top="-3pc" w:bottom="720" w:header="0pt" w:footer="1pi" w:gutter="0.5in"/></w:sectPr>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let mut print = PrintSettings::default();
    section_print(&section, &mut print);
    assert!(print.landscape);
    assert_eq!(print.size(), (792., 612.));
    write_section_paper(&mut section, &print, None);
    let paper = section.child_ns("pgSz", W).unwrap();
    assert_eq!(paper.attr("w:w"), Some("11in"));
    assert_eq!(paper.attr("w:h"), Some("8.5in"));
    assert_eq!(paper.attr("w:orient"), Some("landscape"));
    assert_eq!(docx_headers::Headers::section_gutter(&section), 36.);
    assert_eq!(docx_headers::Headers::section_gutter_twips(&section), 720);
    assert_eq!(
        docx_headers::Headers::section_fixed_vertical_margins(&section),
        [true, false]
    );
    let margins = print.margins.unwrap();
    assert_eq!(
        [
            margins.left,
            margins.right,
            margins.top,
            margins.bottom,
            margins.header,
            margins.footer
        ],
        [72., 72., 36., 36., 0., 12.]
    );
    print.landscape = false;
    write_section_paper(&mut section, &print, None);
    assert_eq!(section_paper_code(&section), Some(1));
    section_print(&section, &mut print);
    assert_eq!(print.size(), (612., 792.));
    let element = section.child_ns_mut("pgMar", W).unwrap();
    let mut updated = margins;
    updated.left = 54.;
    write_page_margins(element, updated);
    assert_eq!(element.attr("w:left"), Some("1080"));
    assert_eq!(element.attr("w:right"), Some("25.4mm"));
    assert_eq!(element.attr("w:top"), Some("-3pc"));
    assert_eq!(element.attr("w:gutter"), Some("0.5in"));
    updated.top = 24.;
    write_page_margins(element, updated);
    assert_eq!(element.attr("w:top"), Some("-480"));
}

pub(crate) fn section_print(sec: &Element, print: &mut PrintSettings) {
    if let Some(size) = sec.child_ns("pgSz", W) {
        print.landscape = size.attr("w:orient") == Some("landscape");
        if let (Some(w), Some(h)) = (
            size.attr("w:w").and_then(page_measure_points),
            size.attr("w:h").and_then(page_measure_points),
        ) && w > 0.
            && h > 0.
        {
            print.custom_paper = Some(if print.landscape { [h, w] } else { [w, h] });
        }
    }
    if let Some(m) = sec.child_ns("pgMar", W) {
        let get = |key: &str, default, signed| {
            m.attr(key)
                .and_then(page_measure_points)
                .filter(|v| signed || *v >= 0.)
                .map(f32::abs)
                .unwrap_or(default)
        };
        print.margin = get("w:left", 36., false);
        print.margins = Some(PageMargins {
            left: get("w:left", 36., false),
            right: get("w:right", 36., false),
            top: get("w:top", 36., true),
            bottom: get("w:bottom", 36., true),
            header: get("w:header", 18., false),
            footer: get("w:footer", 18., false),
        });
    }
}
const LEGACY_COMMENT_NS: &str = "urn:wxele:legacy-word-comments:1";

pub(super) fn text_control(e: &Element) -> Option<char> {
    if e.namespace_uri() == Some(LEGACY_COMMENT_NS) && e.local() == "reference" {
        return Some('\u{5}');
    }
    if e.namespace_uri() != Some(W) {
        return None;
    }
    match e.local() {
        "commentReference" if e.attr("wxeleComment:legacy") == Some("1") => Some('\u{5}'),
        "tab" => Some('\t'),
        "noBreakHyphen" => Some('\u{2011}'),
        "softHyphen" => Some('\u{ad}'),
        "br" if e.attr("w:type") == Some("page") => Some('\u{c}'),
        "br" if e.attr("w:type") == Some("column") => Some('\u{e}'),
        "br" | "cr" => Some('\n'),
        _ => None,
    }
}

pub(super) fn paragraph_text(e: &Element) -> String {
    paragraph_text_with(e, &|_| None)
}

pub(super) fn paragraph_text_with(
    e: &Element,
    reference: &impl Fn(&Element) -> Option<char>,
) -> String {
    let mut s = String::new();
    fn walk(e: &Element, s: &mut String, reference: &impl Fn(&Element) -> Option<char>) {
        match if e.namespace_uri() == Some(W) {
            e.local()
        } else {
            ""
        } {
            "t" => {
                s.push_str(&e.text());
                return;
            }
            "ruby" => {
                if let Some(base) = e.child_ns("rubyBase", W) {
                    walk(base, s, reference);
                }
                return;
            }
            _ => s.extend(text_control(e).or_else(|| reference(e))),
        }
        for c in e.elements() {
            if !(c.namespace_uri() == Some(W) && matches!(c.local(), "p" | "pPr" | "rPr")) {
                walk(c, s, reference)
            }
        }
    }
    walk(e, &mut s, reference);
    s
}
pub(super) fn font_attribute_order(text: &str, hint: Option<&str>) -> [&'static str; 4] {
    let east_asian_hint = hint == Some("eastAsia")
        && !text.contains(['\u{fe0f}', '\u{200d}'])
        && text.chars().next().is_some_and(|character| {
            matches!(character as u32,
                0x00A1 | 0x00A4 | 0x00A7..=0x00A8 | 0x00AA | 0x00AD | 0x00AF
                | 0x00B0..=0x00B4 | 0x00B6..=0x00BA | 0x00BC..=0x00BF
                | 0x00D7 | 0x00F7 | 0x2000..=0x27BF
            )
        });
    let mut characters = text.chars().peekable();
    if east_asian_hint || text.is_empty() || std::iter::from_fn(|| {
        let ch = characters.next()?;
        Some((ch, characters.peek() == Some(&'\u{fe0f}')))
    }).any(|(c, emoji)| matches!(c as u32,
        0x1100..=0x11FF | 0x2E80..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x1AFF0..=0x1B2FF
        | 0x20000..=0x3347F
    ) || (!emoji && matches!(c as u32, 0x1F200..=0x1F251))) {
                    ["w:eastAsia", "w:hAnsi", "w:ascii", "w:cs"]
                } else if text.chars().any(|c| matches!(c as u32, 0x0590..=0x0FFF | 0x1780..=0x17FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)) {
                    ["w:cs", "w:hAnsi", "w:ascii", "w:eastAsia"]
                } else if !text.is_ascii() {
                    ["w:hAnsi", "w:ascii", "w:eastAsia", "w:cs"]
                } else { ["w:ascii", "w:hAnsi", "w:eastAsia", "w:cs"] }
}

pub(super) fn half_point_measure(value: &str) -> Option<f32> {
    let value = value.trim();
    let size = if let Ok(half_points) = value.parse::<f32>() {
        half_points / 2.
    } else {
        crate::paper::universal_points(value, None)?
    };
    (size.is_finite() && size >= 0.).then_some(size)
}

pub(super) fn style(e: &Element, text: &str) -> Style {
    let mut s = Style::default();
    let properties = first_run(e).and_then(|r| r.child_ns("rPr", W)).or_else(|| {
        if first_run(e).is_none() {
            e.child_ns("pPr", W).and_then(|p| p.child_ns("rPr", W))
        } else {
            None
        }
    });
    if let Some(r) = properties {
        s.bold = r
            .child_ns("b", W)
            .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")));
        s.italic = r
            .child_ns("i", W)
            .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")));
        s.strike = r
            .child_ns("strike", W)
            .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")));
        s.underline = r
            .child_ns("u", W)
            .map(|e| e.attr("w:val").unwrap_or("single"))
            .unwrap_or("none")
            .into();
        s.size = r
            .child_ns("sz", W)
            .and_then(|e| e.attr("w:val"))
            .and_then(half_point_measure)
            .unwrap_or(11.);
        s.drawing_letter_spacing = r
            .child_ns("spacing", W)
            .and_then(|spacing| spacing.attr("w:val"))
            .and_then(page_measure_points)
            .filter(|points| {
                (f32::from(i16::MIN) / 20. ..=f32::from(i16::MAX) / 20.).contains(points)
            })
            .unwrap_or(0.);
        s.font = r
            .child_ns("rFonts", W)
            .and_then(|e| {
                let keys = font_attribute_order(text, e.attr("w:hint"));
                keys.into_iter()
                    .find_map(|key| e.attr(key).filter(|s| !s.is_empty()))
            })
            .unwrap_or("sans-serif")
            .into();
        if let Some(value) = r.child_ns("color", W).and_then(|c| c.attr("w:val"))
            && value.len() == 6
            && value.is_ascii()
            && let (Ok(red), Ok(green), Ok(blue)) = (
                u8::from_str_radix(&value[..2], 16),
                u8::from_str_radix(&value[2..4], 16),
                u8::from_str_radix(&value[4..], 16),
            )
        {
            s.color = [red, green, blue];
        }
    }
    s
}
pub(super) fn effective_paragraph_format(
    e: &Element,
    theme: &super::docx_theme::Theme,
) -> ParagraphFormat {
    let properties = e.child_ns("pPr", W);
    let shading_property = properties.and_then(|p| p.child_ns("shd", W));
    let shading = shading_property.and_then(|shading| docx_tables::shading_fill(shading, theme));
    ParagraphFormat {
        word_shading: shading.and_then(|shading| shading.background),
        word_shading_pattern: shading.and_then(|shading| shading.pattern),
        word_shading_pattern_kind: shading
            .and_then(|shading| shading.pattern)
            .and_then(|_| shading_property?.attr("w:val"))
            .map(str::to_owned),
        word_borders: properties
            .and_then(|properties| properties.child_ns("pBdr", W))
            .and_then(|borders| read_paragraph_borders(borders, theme)),
        ..paragraph_format(e)
    }
}

pub(super) fn paragraph_format(e: &Element) -> ParagraphFormat {
    let mut format = ParagraphFormat::default();
    let Some(properties) = e.child_ns("pPr", W) else {
        return format;
    };
    format.word_numbering = properties.child_ns("numPr", W).and_then(|num| {
        let id = num.child_ns("numId", W)?.attr("w:val")?.parse::<u32>().ok()?;
        let level = num.child_ns("ilvl", W).and_then(|e| e.attr("w:val"))
            .unwrap_or("0").parse::<u8>().ok()?;
        (id != 0 && level < 9).then_some((id, level))
    });
    format.word_right_to_left = properties
        .child_ns("bidi", W)
        .is_some_and(super::docx_styles::on);
    format.paragraph_style_id = properties
        .child_ns("pStyle", W)
        .and_then(|style| style.attr("w:val"))
        .map(str::to_owned);
    format.outline_level = properties
        .child_ns("outlineLvl", W)
        .and_then(|level| level.attr("w:val")?.trim().parse::<u8>().ok())
        .filter(|&level| level < 9);
    format.contextual_spacing = properties
        .child_ns("contextualSpacing", W)
        .is_some_and(super::docx_styles::on);
    format.ignore_document_grid = properties
        .child_ns("snapToGrid", W)
        .is_some_and(|setting| !super::docx_styles::on(setting));
    format.word_wrap = properties
        .child_ns("wordWrap", W)
        .map(super::docx_styles::on);
    format.kinsoku = properties
        .child_ns("kinsoku", W)
        .map(super::docx_styles::on);
    format.tabs = properties
        .child_ns("tabs", W)
        .into_iter()
        .flat_map(Element::elements)
        .filter(|tab| tab.namespace_uri() == Some(W) && tab.local() == "tab")
        .filter_map(|tab| {
            let position = measure_twips(tab.attr("w:pos")?)? as f32 / 20.;
            let alignment = match tab.attr("w:val")? {
                "left" | "start" => TabAlignment::Start,
                "center" => TabAlignment::Center,
                "right" | "end" => TabAlignment::End,
                "decimal" => TabAlignment::Decimal,
                "bar" => TabAlignment::Bar,
                _ => return None,
            };
            Some(TabStop {
                position,
                alignment,
                leader: match tab.attr("w:leader") {
                    Some("dot") => Some(TabLeader::Dot),
                    Some("hyphen") => Some(TabLeader::Hyphen),
                    Some("underscore") => Some(TabLeader::Underscore),
                    Some("heavy") => Some(TabLeader::Heavy),
                    Some("middleDot") => Some(TabLeader::MiddleDot),
                    _ => None,
                },
            })
        })
        .collect();
    format
        .tabs
        .sort_by(|a, b| a.position.total_cmp(&b.position));
    format.pagination = ParagraphPagination {
        keep_next: properties
            .child_ns("keepNext", W)
            .is_some_and(super::docx_styles::on),
        keep_lines: properties
            .child_ns("keepLines", W)
            .is_some_and(super::docx_styles::on),
        widow_control: properties
            .child_ns("widowControl", W)
            .is_none_or(super::docx_styles::on),
    };
    format.suppress_line_numbers = properties
        .child_ns("suppressLineNumbers", W)
        .is_some_and(super::docx_styles::on);
    if let Some(ind) = properties.child_ns("ind", W) {
        let number = |name| {
            ind.attr(name)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
        };
        let points = |name| ind.attr(name).and_then(page_measure_points);
        format.indent.left = points("w:start").or_else(|| points("w:left")).unwrap_or(0.);
        format.indent.right = points("w:end").or_else(|| points("w:right")).unwrap_or(0.);
        format.indent.left_chars = number("w:startChars")
            .or_else(|| number("w:leftChars"))
            .map(|v| v / 100.);
        format.indent.right_chars = number("w:endChars")
            .or_else(|| number("w:rightChars"))
            .map(|v| v / 100.);
        if format.word_right_to_left {
            format.indent.swap_sides();
        }
        format.indent.first_line_chars = number("w:hangingChars")
            .map(|v| -v)
            .or_else(|| number("w:firstLineChars"))
            .map(|v| v / 100.);
        format.indent.first_line = points("w:hanging")
            .map(|v| -v)
            .or_else(|| points("w:firstLine"))
            .unwrap_or(0.);
    }
    format.alignment = match properties.child_ns("jc", W).and_then(|e| e.attr("w:val")) {
        Some("center") => ParagraphAlignment::Center,
        Some("right" | "end") if format.word_right_to_left => ParagraphAlignment::Left,
        Some("right" | "end") => ParagraphAlignment::Right,
        Some("both") => ParagraphAlignment::Justify,
        Some("distribute") => ParagraphAlignment::Distributed,
        _ if format.word_right_to_left => ParagraphAlignment::Right,
        _ => ParagraphAlignment::Left,
    };
    if let Some(spacing) = properties.child_ns("spacing", W) {
        let points = |name| {
            spacing
                .attr(name)
                .and_then(page_measure_points)
                .filter(|n| *n >= 0.)
        };
        format.before = points("w:before").unwrap_or(0.);
        format.after = points("w:after");
        let automatic = |name| {
            spacing
                .attr(name)
                .is_some_and(|value| !matches!(value, "0" | "false" | "off"))
        };
        let lines = |name| spacing.attr(name).and_then(|value| value.parse().ok());
        format.before_lines = lines("w:beforeLines");
        format.after_lines = lines("w:afterLines");
        format.before_auto = automatic("w:beforeAutospacing");
        format.after_auto = automatic("w:afterAutospacing");
        format.line = match spacing.attr("w:lineRule") {
            Some("exact") => points("w:line").map(ParagraphLineSpacing::Exact),
            Some("atLeast") => points("w:line").map(ParagraphLineSpacing::AtLeast),
            _ => spacing
                .attr("w:line")
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| value.is_finite() && *value >= 0.)
                .map(|value| ParagraphLineSpacing::Multiple(value / 240.)),
        };
    }
    format
}

#[test]
fn paragraph_lengths_read_units_without_reinterpreting_line_multiples() {
    let mut paragraph = super::xml::parse(
        format!(
            r#"<w:p xmlns:w="{W}"><w:pPr><w:ind w:start="0.5in" w:end="-1pc" w:hanging="6pt" w:startChars="150"/><w:spacing w:before="2.54mm" w:after="240" w:line="1pi" w:lineRule="exact"/></w:pPr></w:p>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let theme = super::docx_theme::Theme::default();
    let format = effective_paragraph_format(&paragraph, &theme);
    assert_eq!((format.indent.left, format.indent.right), (36., -12.));
    assert_eq!(format.indent.first_line, -6.);
    assert_eq!(format.indent.left_chars, Some(1.5));
    assert_eq!((format.before, format.after), (7.2, Some(12.)));
    assert_eq!(format.line, Some(ParagraphLineSpacing::Exact(12.)));
    let spacing = paragraph
        .child_ns_mut("pPr", W)
        .unwrap()
        .child_ns_mut("spacing", W)
        .unwrap();
    spacing.set("w:lineRule", "auto");
    spacing.set("w:line", "360");
    assert_eq!(
        effective_paragraph_format(&paragraph, &theme).line,
        Some(ParagraphLineSpacing::Multiple(1.5))
    );
}

fn read_paragraph_borders(
    borders: &Element,
    theme: &super::docx_theme::Theme,
) -> Option<WordParagraphBorders> {
    let read = |name| {
        let edge = borders.child_ns(name, W)?;
        let mut border = docx_tables::read_border(edge);
        if border.width <= 0.
            || !matches!(
                border.style.as_str(),
                "single"
                    | "thick"
                    | "double"
                    | "triple"
                    | "dotted"
                    | "dashed"
                    | "dashSmallGap"
                    | "dotDash"
                    | "dotDotDash"
            )
        {
            return None;
        }
        if let Some(color) = theme.color(edge) {
            border.color = color;
        }
        let space = edge
            .attr("w:space")
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0)
            .min(31);
        Some((border, space as f32))
    };
    let edges = ["top", "right", "bottom", "left", "between"].map(read);
    let bar = read("bar");
    (bar.is_some() || edges.iter().any(Option::is_some))
        .then_some(WordParagraphBorders { edges, bar })
}

pub(crate) fn set_paragraph_tabs(
    doc: &mut Document,
    range: std::ops::Range<usize>,
    points: f32,
    kind: Option<(TabAlignment, Option<TabLeader>)>,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if !(0. ..=3276.75).contains(&points) {
        return Err("タブ位置は 0〜3276.75 pt で指定してください".into());
    }
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    let selected = paragraphs
        .get(range.clone())
        .ok_or("段落が見つかりません")?;
    let position = (points * 20.).round() as i32;
    let points = position as f32 / 20.;
    let leader = kind
        .filter(|(alignment, _)| *alignment != TabAlignment::Bar)
        .and_then(|(_, leader)| leader);
    let kind = kind.map(|(alignment, _)| (alignment, leader));
    let needs_change = |paragraph: &Paragraph| {
        paragraph
            .format
            .tabs
            .iter()
            .find(|tab| tab.position == points)
            .map(|tab| (tab.alignment, tab.leader))
            != kind
    };
    if !selected.iter().any(needs_change) {
        return Ok(false);
    }
    let package = super::word_headers::source(doc)?;
    let mut root = package.get("word/document.xml")?;
    let styles = Styles::read(&package)?;
    let table_styles: Vec<_> = styles
        .body_styles(&root)?
        .into_iter()
        .map(|(_, table)| table)
        .collect();
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    let mut updates = Vec::new();
    let mut count = 0;
    visit_body_paragraphs_mut(body, &mut |paragraph| {
        let index = count;
        count += 1;
        if range.contains(&index) && needs_change(&paragraphs[index]) {
            if paragraph_text(paragraph) != paragraphs[index].text {
                return Err("元の文書と段落の対応が一致しません".into());
            }
            patch_paragraph_tab(paragraph, position, kind);
            let table = table_styles
                .get(index)
                .ok_or("元の文書と段落の対応が一致しません")?;
            let effective = paragraph_format(&styles.resolve_table_run(
                paragraph,
                first_run(paragraph),
                table,
            )?);
            updates.push((index, effective.tabs));
        }
        Ok(())
    })?;
    if count != paragraphs.len() {
        return Err("元の文書と段落の対応が一致しません".into());
    }
    let Content::Text(paragraphs) = &mut doc.content else {
        unreachable!()
    };
    for (index, tabs) in updates {
        paragraphs[index].format.tabs = tabs;
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(true)
}

pub(super) fn visit_body_paragraphs_mut(
    element: &mut Element,
    edit: &mut impl FnMut(&mut Element) -> Result<()>,
) -> Result<()> {
    if element.namespace_uri() == Some(W) && element.local() == "p" {
        return edit(element);
    }
    element
        .elements_mut()
        .try_for_each(|child| visit_body_paragraphs_mut(child, edit))
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ParagraphLineBreaking {
    WordWrap,
    Kinsoku,
}

impl ParagraphLineBreaking {
    fn property(self) -> &'static str {
        match self {
            Self::WordWrap => "wordWrap",
            Self::Kinsoku => "kinsoku",
        }
    }

    fn value(self, format: &mut ParagraphFormat) -> &mut Option<bool> {
        match self {
            Self::WordWrap => &mut format.word_wrap,
            Self::Kinsoku => &mut format.kinsoku,
        }
    }
}

pub(crate) fn set_paragraph_line_breaking(
    doc: &mut Document,
    range: std::ops::Range<usize>,
    setting: ParagraphLineBreaking,
    value: Option<bool>,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    paragraphs
        .get(range.clone())
        .ok_or("段落が見つかりません")?;
    let package = super::word_headers::source(doc)?;
    let mut root = package.get("word/document.xml")?;
    let styles = Styles::read(&package)?;
    let table_styles: Vec<_> = styles
        .body_styles(&root)?
        .into_iter()
        .map(|(_, table)| table)
        .collect();
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    let mut index = 0;
    let mut updates = Vec::new();
    visit_body_paragraphs_mut(body, &mut |paragraph| {
        let current = index;
        index += 1;
        let direct = paragraph
            .child_ns("pPr", W)
            .and_then(|properties| properties.child_ns(setting.property(), W))
            .map(super::docx_styles::on);
        if !range.contains(&current) || direct == value {
            return Ok(());
        }
        if paragraphs
            .get(current)
            .is_none_or(|p| paragraph_text(paragraph) != p.text)
        {
            return Err("元の文書と段落の対応が一致しません".into());
        }
        if paragraph.child_ns("pPr", W).is_none() {
            paragraph
                .children
                .insert(0, Node::Element(paragraph.new_child("pPr")));
        }
        let properties = paragraph.child_ns_mut("pPr", W).unwrap();
        if let Some(enabled) = value {
            set_value_property(
                properties,
                setting.property(),
                if enabled { "1" } else { "0" },
            );
            order_paragraph_properties(properties);
        } else {
            properties.remove_ns(setting.property(), W);
        }
        let table = table_styles
            .get(current)
            .ok_or("元の文書と段落の対応が一致しません")?;
        let mut effective =
            paragraph_format(&styles.resolve_table_run(paragraph, first_run(paragraph), table)?);
        updates.push((current, *setting.value(&mut effective)));
        Ok(())
    })?;
    if index != paragraphs.len() {
        return Err("元の文書と段落の対応が一致しません".into());
    }
    if updates.is_empty() {
        return Ok(false);
    }
    let Content::Text(paragraphs) = &mut doc.content else {
        unreachable!()
    };
    for (index, value) in updates {
        *setting.value(&mut paragraphs[index].format) = value;
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
    Ok(true)
}

pub(super) fn patch_paragraph_tab(
    paragraph: &mut Element,
    position: i32,
    kind: Option<(TabAlignment, Option<TabLeader>)>,
) {
    if paragraph.child_ns("pPr", W).is_none() {
        paragraph
            .children
            .insert(0, Node::Element(paragraph.new_child("pPr")));
    }
    let properties = paragraph.child_ns_mut("pPr", W).unwrap();
    if properties.child_ns("tabs", W).is_none() {
        properties.push(properties.new_child("tabs"));
    }
    let tabs = properties.child_ns_mut("tabs", W).unwrap();
    let tab_position = |tab: &Element| {
        (tab.namespace_uri() == Some(W) && tab.local() == "tab")
            .then(|| measure_twips(tab.attr("w:pos")?))
            .flatten()
    };
    let mut tab = tabs
        .elements()
        .find(|tab| tab_position(tab) == Some(position))
        .cloned()
        .unwrap_or_else(|| tabs.new_child("tab").with("w:pos", &position.to_string()));
    tab.set(
        "w:val",
        match kind.map(|(alignment, _)| alignment) {
            Some(TabAlignment::Start) => "left",
            Some(TabAlignment::Center) => "center",
            Some(TabAlignment::End) => "right",
            Some(TabAlignment::Decimal) => "decimal",
            Some(TabAlignment::Bar) => "bar",
            None => "clear",
        },
    );
    if let Some(leader) = kind.and_then(|(_, leader)| leader) {
        tab.set(
            "w:leader",
            match leader {
                TabLeader::Dot => "dot",
                TabLeader::Hyphen => "hyphen",
                TabLeader::Underscore => "underscore",
                TabLeader::Heavy => "heavy",
                TabLeader::MiddleDot => "middleDot",
            },
        );
    } else {
        tab.remove_attribute("w:leader");
    }
    tabs.children
        .retain(|node| !matches!(node, Node::Element(tab) if tab_position(tab) == Some(position)));
    let insert = tabs.children.iter().position(|node| matches!(node, Node::Element(tab) if tab_position(tab).is_some_and(|value| value > position))).unwrap_or(tabs.children.len());
    tabs.children.insert(insert, Node::Element(tab));
    order_paragraph_properties(properties);
}
// CT_PPr is a sequence. Reorder only recognized Word properties, retaining
// extension nodes and whitespace in their original slots.
pub(super) fn order_paragraph_properties(properties: &mut Element) {
    const ORDER: &[&str] = &[
        "pStyle",
        "keepNext",
        "keepLines",
        "pageBreakBefore",
        "framePr",
        "widowControl",
        "numPr",
        "suppressLineNumbers",
        "pBdr",
        "shd",
        "tabs",
        "suppressAutoHyphens",
        "kinsoku",
        "wordWrap",
        "overflowPunct",
        "topLinePunct",
        "autoSpaceDE",
        "autoSpaceDN",
        "bidi",
        "adjustRightInd",
        "snapToGrid",
        "spacing",
        "ind",
        "contextualSpacing",
        "mirrorIndents",
        "suppressOverlap",
        "jc",
        "textDirection",
        "textAlignment",
        "textboxTightWrap",
        "outlineLvl",
        "divId",
        "cnfStyle",
        "rPr",
        "sectPr",
        "pPrChange",
    ];
    order_properties(properties, ORDER);
}
pub(super) fn order_run_properties(properties: &mut Element) {
    order_properties(
        properties,
        &[
            "rStyle",
            "rFonts",
            "b",
            "bCs",
            "i",
            "iCs",
            "caps",
            "smallCaps",
            "strike",
            "dstrike",
            "outline",
            "shadow",
            "emboss",
            "imprint",
            "noProof",
            "snapToGrid",
            "vanish",
            "webHidden",
            "color",
            "spacing",
            "w",
            "kern",
            "position",
            "sz",
            "szCs",
            "highlight",
            "u",
            "effect",
            "bdr",
            "shd",
            "fitText",
            "vertAlign",
            "rtl",
            "cs",
            "em",
            "lang",
            "eastAsianLayout",
            "specVanish",
            "rPrChange",
        ],
    );
}
pub(super) fn order_section_properties(properties: &mut Element) {
    order_properties(
        properties,
        &[
            "headerReference",
            "footerReference",
            "footnotePr",
            "endnotePr",
            "type",
            "pgSz",
            "pgMar",
            "paperSrc",
            "pgBorders",
            "lnNumType",
            "pgNumType",
            "cols",
            "formProt",
            "vAlign",
            "noEndnote",
            "titlePg",
            "textDirection",
            "bidi",
            "rtlGutter",
            "docGrid",
            "printerSettings",
            "sectPrChange",
        ],
    );
}
pub(super) fn order_properties(properties: &mut Element, order: &[&str]) {
    let mut slots = Vec::new();
    let mut nodes = Vec::new();
    let namespace = properties.namespace_uri().map(str::to_owned);
    for (index, node) in properties.children.iter_mut().enumerate() {
        if let Node::Element(e) = node
            && e.namespace_uri() == namespace.as_deref()
            && let Some(rank) = order.iter().position(|name| *name == e.local())
        {
            slots.push(index);
            nodes.push((rank, std::mem::replace(node, Node::Text(String::new()))));
        }
    }
    nodes.sort_by_key(|(rank, _)| *rank);
    for (slot, (_, node)) in slots.into_iter().zip(nodes) {
        properties.children[slot] = node;
    }
}
pub(super) fn order_row_properties(properties: &mut Element) {
    order_properties(
        properties,
        &[
            "cnfStyle",
            "divId",
            "gridBefore",
            "gridAfter",
            "wBefore",
            "wAfter",
            "trHeight",
            "hidden",
            "cantSplit",
            "tblHeader",
            "tblCellSpacing",
            "jc",
            "ins",
            "del",
            "trPrChange",
        ],
    );
}
pub(super) fn order_cell_properties(properties: &mut Element) {
    order_properties(
        properties,
        &[
            "cnfStyle",
            "tcW",
            "gridSpan",
            "hMerge",
            "vMerge",
            "tcBorders",
            "shd",
            "noWrap",
            "tcMar",
            "textDirection",
            "tcFitText",
            "vAlign",
            "hideMark",
            "cellIns",
            "cellDel",
            "cellMerge",
            "tcPrChange",
        ],
    );
}
pub(super) fn order_table_properties(properties: &mut Element) {
    order_properties(
        properties,
        &[
            "tblStyle",
            "tblpPr",
            "tblOverlap",
            "bidiVisual",
            "tblW",
            "jc",
            "tblCellSpacing",
            "tblInd",
            "tblBorders",
            "shd",
            "tblLayout",
            "tblCellMar",
            "tblLook",
            "tblCaption",
            "tblDescription",
            "tblPrChange",
        ],
    );
}
pub(super) fn patch_paragraph_format(e: &mut Element, format: &ParagraphFormat) {
    let original = paragraph_format(e);
    patch_paragraph_format_from(e, format, &original, None, None);
}
pub(super) fn set_value_property(properties: &mut Element, name: &str, value: &str) {
    let mut property = properties
        .child_ns(name, W)
        .cloned()
        .unwrap_or_else(|| properties.new_child(name));
    property.set("w:val", value);
    properties.remove_ns(name, W);
    properties.push(property);
}
fn patch_paragraph_format_from(
    e: &mut Element,
    format: &ParagraphFormat,
    original: &ParagraphFormat,
    original_shading: Option<(&Element, docx_tables::Shading)>,
    original_borders: Option<&Element>,
) {
    let mut comparable = format.clone();
    comparable.table_header = original.table_header;
    comparable.table_cant_split = original.table_cant_split;
    comparable.tabs.clone_from(&original.tabs);
    if !format.word_borders_edited {
        comparable.word_borders.clone_from(&original.word_borders);
    }
    comparable
        .paragraph_style_id
        .clone_from(&original.paragraph_style_id);
    if !format.word_shading_edited {
        comparable.word_shading = original.word_shading;
        comparable.word_shading_pattern = original.word_shading_pattern;
        comparable
            .word_shading_pattern_kind
            .clone_from(&original.word_shading_pattern_kind);
    }
    if original == &comparable {
        return;
    }
    if e.child_ns("pPr", W).is_none() {
        e.children.insert(0, Node::Element(e.new_child("pPr")));
    }
    let properties = e.child_ns_mut("pPr", W).unwrap();
    if original.word_numbering != format.word_numbering {
        let mut numbering = properties.child_ns("numPr", W).cloned()
            .unwrap_or_else(|| properties.new_child("numPr"));
        let (id, level) = format.word_numbering.unwrap_or_default();
        set_value_property(&mut numbering, "ilvl", &level.to_string());
        set_value_property(&mut numbering, "numId", &id.to_string());
        properties.remove_ns("numPr", W);
        properties.push(numbering);
    }
    if original.outline_level != format.outline_level {
        set_value_property(
            properties,
            "outlineLvl",
            &format.outline_level.unwrap_or(9).to_string(),
        );
    }
    if original.word_right_to_left != format.word_right_to_left {
        set_value_property(
            properties,
            "bidi",
            if format.word_right_to_left { "1" } else { "0" },
        );
    }
    if format.word_borders_edited {
        let mut borders = properties.new_child("pBdr");
        for (name, index) in [
            ("top", 0),
            ("left", 3),
            ("bottom", 2),
            ("right", 1),
            ("between", 4),
            ("bar", 5),
        ] {
            let mut edge = borders.new_child(name);
            let desired = format.word_borders.as_ref().and_then(|borders| {
                if name == "bar" {
                    borders.bar.as_ref()
                } else {
                    borders.edges[index].as_ref()
                }
            });
            if let Some((border, space)) = desired {
                let [r, g, b] = border.color;
                edge.set("w:val", &border.style);
                edge.set("w:sz", &((border.width * 8.).round() as u32).to_string());
                if index != WordParagraphBorders::BETWEEN || *space != 0. {
                    edge.set("w:space", &(space.round() as u32).to_string());
                }
                edge.set("w:color", &format!("{r:02X}{g:02X}{b:02X}"));
            } else {
                edge.set("w:val", "nil");
            }
            borders.push(edge);
        }
        properties.remove_ns("pBdr", W);
        properties.push(borders);
    } else if (format.word_border_line_override.is_some()
        || format
            .word_border_measure_overrides
            .iter()
            .any(Option::is_some)
        || format.word_border_color_override.is_some())
        && let Some(source) = original_borders
        && let Some(desired) = &format.word_borders
    {
        let mut borders = properties
            .child_ns("pBdr", W)
            .cloned()
            .unwrap_or_else(|| properties.new_child("pBdr"));
        for (name, edge) in ["top", "right", "bottom", "left", "between", "bar"]
            .into_iter()
            .zip(desired.iter_edges())
        {
            if edge.is_none() {
                continue;
            }
            let Some(original_edge) = source.child_ns(name, W) else {
                continue;
            };
            let mut updated = original_edge.clone();
            let mut changed = false;
            if let Some(line) = &format.word_border_line_override
                && original_edge.attr("w:val").unwrap_or("single") != line
            {
                updated.set("w:val", line);
                changed = true;
            }
            for measure in PageBorderMeasure::ALL {
                if name == "between" && matches!(measure, PageBorderMeasure::Spacing) {
                    continue;
                }
                if let Some(value) = format.word_border_measure_overrides[measure as usize]
                    && measure.read(original_edge) != value
                {
                    updated.set(measure.attribute(), &value.to_string());
                    changed = true;
                }
            }
            if let Some(color @ [r, g, b]) = format.word_border_color_override
                && PageBorderColor::read(original_edge) != Some(PageBorderColor::Rgb(color))
            {
                updated.set("w:color", &format!("{r:02X}{g:02X}{b:02X}"));
                for attribute in ["w:themeColor", "w:themeTint", "w:themeShade"] {
                    updated.remove_attribute(attribute);
                }
                changed = true;
            }
            if changed {
                borders.remove_ns(name, W);
                borders.push(updated);
            }
        }
        order_properties(
            &mut borders,
            &["top", "left", "bottom", "right", "between", "bar"],
        );
        properties.remove_ns("pBdr", W);
        properties.push(borders);
    }
    if format.word_bar_edited && !format.word_borders_edited {
        let mut borders = properties
            .child_ns("pBdr", W)
            .cloned()
            .unwrap_or_else(|| properties.new_child("pBdr"));
        let mut bar = borders.new_child("bar");
        if let Some((border, space)) = format
            .word_borders
            .as_ref()
            .and_then(|borders| borders.bar.as_ref())
        {
            let [r, g, b] = border.color;
            bar.set("w:val", &border.style);
            bar.set("w:sz", &((border.width * 8.).round() as u32).to_string());
            bar.set("w:space", &(space.round() as u32).to_string());
            bar.set("w:color", &format!("{r:02X}{g:02X}{b:02X}"));
        } else {
            bar.set("w:val", "nil");
        }
        borders.remove_ns("bar", W);
        borders.push(bar);
        properties.remove_ns("pBdr", W);
        properties.push(borders);
    }
    if format.word_shading_edited {
        let mut shading = properties.new_child("shd");
        if let (Some(kind), Some((_, [r, g, b]))) = (
            &format.word_shading_pattern_kind,
            format.word_shading_pattern,
        ) {
            shading.set("w:val", kind);
            shading.set("w:color", &format!("{r:02X}{g:02X}{b:02X}"));
        } else {
            shading.set(
                "w:val",
                if format.word_shading.is_some() {
                    "clear"
                } else {
                    "nil"
                },
            );
        }
        if let Some([r, g, b]) = format.word_shading {
            shading.set("w:fill", &format!("{r:02X}{g:02X}{b:02X}"));
        }
        if let Some((source, effective)) = original_shading {
            let mut preserve = |attributes: &[&str]| {
                for &attribute in attributes {
                    if let Some(value) = source.attr(attribute) {
                        shading.set(attribute, value);
                    } else {
                        shading.remove_attribute(attribute);
                    }
                }
            };
            if format.word_shading.is_some()
                && format.word_shading == effective.background
                && source.attr("w:val") != Some("solid")
            {
                preserve(&[
                    "w:fill",
                    "w:themeFill",
                    "w:themeFillTint",
                    "w:themeFillShade",
                ]);
            }
            if let Some((_, foreground)) = format.word_shading_pattern
                && effective
                    .pattern
                    .is_some_and(|(_, color)| color == foreground)
            {
                preserve(&["w:color", "w:themeColor", "w:themeTint", "w:themeShade"]);
            }
        }
        properties.remove_ns("shd", W);
        properties.push(shading);
    }
    if original.contextual_spacing != format.contextual_spacing {
        set_value_property(
            properties,
            "contextualSpacing",
            if format.contextual_spacing { "1" } else { "0" },
        );
    }
    if original.ignore_document_grid != format.ignore_document_grid {
        set_value_property(
            properties,
            "snapToGrid",
            if format.ignore_document_grid {
                "0"
            } else {
                "1"
            },
        );
    }
    if original.word_wrap != format.word_wrap {
        if let Some(enabled) = format.word_wrap {
            set_value_property(properties, "wordWrap", if enabled { "1" } else { "0" });
        } else {
            properties.remove_ns("wordWrap", W);
        }
    }
    if original.kinsoku != format.kinsoku {
        if let Some(enabled) = format.kinsoku {
            set_value_property(properties, "kinsoku", if enabled { "1" } else { "0" });
        } else {
            properties.remove_ns("kinsoku", W);
        }
    }
    let logical_indent = |format: &ParagraphFormat| {
        let mut indent = format.indent;
        if format.word_right_to_left {
            indent.swap_sides();
        }
        indent
    };
    let (old_indent, new_indent) = (logical_indent(original), logical_indent(format));
    if old_indent != new_indent {
        if properties.child_ns("ind", W).is_none() {
            properties.push(properties.new_child("ind"));
        }
        let ind = properties.child_ns_mut("ind", W).unwrap();
        if original.indent.first_line != format.indent.first_line
            || original.indent.first_line_chars != format.indent.first_line_chars
        {
            for name in [
                "w:firstLine",
                "w:hanging",
                "w:firstLineChars",
                "w:hangingChars",
            ] {
                ind.remove_attribute(name);
            }
            let first = format.indent.first_line;
            ind.set(
                if first < 0. {
                    "w:hanging"
                } else {
                    "w:firstLine"
                },
                &((first.abs() * 20.).round() as u32).to_string(),
            );
            if let Some(chars) = format.indent.first_line_chars {
                ind.set(
                    if chars.is_sign_negative() {
                        "w:hangingChars"
                    } else {
                        "w:firstLineChars"
                    },
                    &((chars.abs() * 100.).round() as u32).to_string(),
                );
            } else if original.indent.first_line_chars.is_some() {
                ind.set("w:firstLineChars", "0");
                ind.set("w:hangingChars", "0");
            }
        }
        let side_attributes = [
            ["w:left", "w:start", "w:leftChars", "w:startChars"],
            ["w:right", "w:end", "w:rightChars", "w:endChars"],
        ];
        let sides = [
            (
                old_indent.left,
                new_indent.left,
                old_indent.left_chars,
                new_indent.left_chars,
            ),
            (
                old_indent.right,
                new_indent.right,
                old_indent.right_chars,
                new_indent.right_chars,
            ),
        ];
        for ([name, logical, chars, logical_chars], (old, value, old_chars, new_chars)) in
            side_attributes.into_iter().zip(sides)
        {
            if old != value || old_chars != new_chars {
                for attribute in [name, logical, chars, logical_chars] {
                    ind.remove_attribute(attribute);
                }
                let points = ((value * 20.).round() as i32).to_string();
                ind.set(name, &points);
                ind.set(logical, &points);
                if let Some(characters) = new_chars {
                    let raw = ((characters * 100.).round() as i32).to_string();
                    ind.set(chars, &raw);
                    ind.set(logical_chars, &raw);
                } else if old_chars.is_some() {
                    ind.set(chars, "0");
                    ind.set(logical_chars, "0");
                }
            }
        }
    }
    for (name, previous, value) in [
        (
            "suppressLineNumbers",
            original.suppress_line_numbers,
            format.suppress_line_numbers,
        ),
        (
            "keepNext",
            original.pagination.keep_next,
            format.pagination.keep_next,
        ),
        (
            "keepLines",
            original.pagination.keep_lines,
            format.pagination.keep_lines,
        ),
        (
            "widowControl",
            original.pagination.widow_control,
            format.pagination.widow_control,
        ),
    ] {
        if previous != value {
            set_value_property(properties, name, if value { "1" } else { "0" });
        }
    }
    let logical_alignment = |format: &ParagraphFormat| {
        if format.word_right_to_left {
            format.alignment.mirrored()
        } else {
            format.alignment
        }
    };
    if logical_alignment(original) != logical_alignment(format) {
        set_value_property(
            properties,
            "jc",
            match format.alignment {
                ParagraphAlignment::Left if format.word_right_to_left => "end",
                ParagraphAlignment::Left => "left",
                ParagraphAlignment::Center => "center",
                ParagraphAlignment::Right if format.word_right_to_left => "start",
                ParagraphAlignment::Right => "right",
                ParagraphAlignment::Justify => "both",
                ParagraphAlignment::Distributed => "distribute",
            },
        );
    }
    let before_changed = original.before != format.before
        || original.before_lines != format.before_lines
        || original.before_auto != format.before_auto;
    let after_changed = original.after != format.after
        || original.after_lines != format.after_lines
        || original.after_auto != format.after_auto;
    if before_changed || after_changed || original.line != format.line {
        if properties.child_ns("spacing", W).is_none() {
            properties.push(properties.new_child("spacing"));
        }
        let spacing = properties.child_ns_mut("spacing", W).unwrap();
        if before_changed {
            spacing.remove_attribute("w:beforeLines");
            spacing.set(
                "w:beforeAutospacing",
                if format.before_auto { "1" } else { "0" },
            );
            spacing.set(
                "w:before",
                &((format.before * 20.).round() as u32).to_string(),
            );
            if let Some(lines) = format.before_lines {
                spacing.set("w:beforeLines", &lines.to_string());
            }
        }
        if after_changed {
            spacing.remove_attribute("w:afterLines");
            spacing.set(
                "w:afterAutospacing",
                if format.after_auto { "1" } else { "0" },
            );
            spacing.set(
                "w:after",
                &((format.after.unwrap_or(0.) * 20.).round() as u32).to_string(),
            );
            if let Some(lines) = format.after_lines {
                spacing.set("w:afterLines", &lines.to_string());
            }
        }
        if original.line != format.line {
            let (rule, value) = match format.line.unwrap_or(ParagraphLineSpacing::Multiple(1.)) {
                ParagraphLineSpacing::Multiple(n) => ("auto", n * 240.),
                ParagraphLineSpacing::Exact(n) => ("exact", n * 20.),
                ParagraphLineSpacing::AtLeast(n) => ("atLeast", n * 20.),
            };
            spacing.set("w:lineRule", rule);
            spacing.set("w:line", &(value.round() as u32).to_string());
        }
    }
    order_paragraph_properties(properties);
}
pub(super) fn projected_paragraph_properties(
    paragraph: &Paragraph,
    inherited: &Paragraph,
    style: Option<&str>,
) -> Element {
    let mut element = Element::new("w:p").with("xmlns:w", W);
    patch_paragraph_format_from(
        &mut element,
        &paragraph.format,
        &inherited.format,
        None,
        None,
    );
    for tab in &inherited.format.tabs {
        if !paragraph
            .format
            .tabs
            .iter()
            .any(|current| current.position == tab.position)
        {
            patch_paragraph_tab(&mut element, (tab.position * 20.).round() as i32, None);
        }
    }
    for tab in &paragraph.format.tabs {
        if !inherited.format.tabs.contains(tab) {
            patch_paragraph_tab(
                &mut element,
                (tab.position * 20.).round() as i32,
                Some((tab.alignment, tab.leader)),
            );
        }
    }
    let mut properties = element
        .child_ns("pPr", W)
        .cloned()
        .unwrap_or_else(|| element.new_child("pPr"));
    if paragraph.page_break_before != inherited.page_break_before {
        properties.push(properties.new_child("pageBreakBefore").with(
            "w:val",
            if paragraph.page_break_before {
                "1"
            } else {
                "0"
            },
        ));
    }
    if let Some(style) = style {
        properties.push(properties.new_child("pStyle").with("w:val", style));
    }
    order_paragraph_properties(&mut properties);
    properties
}

#[test]
fn edits_unit_qualified_tab_without_creating_a_second_stop() {
    let mut paragraph = super::xml::parse(
        format!(
            r#"<w:p xmlns:w="{W}"><w:pPr><w:tabs><w:tab w:val="left" w:pos="1in"/></w:tabs></w:pPr></w:p>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let theme = super::docx_theme::Theme::default();
    let format = effective_paragraph_format(&paragraph, &theme);
    assert_eq!(format.tabs[0].position, 72.);
    patch_paragraph_tab(&mut paragraph, 1440, Some((TabAlignment::End, None)));
    let format = effective_paragraph_format(&paragraph, &theme);
    assert_eq!(format.tabs.len(), 1);
    assert_eq!(format.tabs[0].position, 72.);
    assert_eq!(format.tabs[0].alignment, TabAlignment::End);
    let settings = super::xml::parse(
        format!(r#"<w:settings xmlns:w="{W}"><w:defaultTabStop w:val="0.5in"/></w:settings>"#)
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(docx_headers::tab_interval_twips(&settings), Some(720));
}

pub(super) fn run_properties(e: &Element, style: &crate::model::Style) -> Element {
    let mut props = e.new_child("rPr");
    props.push(e.new_child("color").with(
        "w:val",
        &format!(
            "{:02X}{:02X}{:02X}",
            style.color[0], style.color[1], style.color[2]
        ),
    ));
    if style.bold {
        props.push(e.new_child("b"))
    }
    if style.italic {
        props.push(e.new_child("i"));
    }
    if style.strike {
        props.push(e.new_child("strike"));
    }
    if style.underline != "none" {
        props.push(e.new_child("u").with("w:val", &style.underline));
    }
    props.push(
        e.new_child("sz")
            .with("w:val", &((style.size * 2.) as u32).to_string()),
    );
    if style.font != "sans-serif" {
        props.push(
            e.new_child("rFonts")
                .with("w:ascii", &style.font)
                .with("w:hAnsi", &style.font)
                .with("w:cs", &style.font)
                .with("w:eastAsia", &style.font),
        )
    }
    order_run_properties(&mut props);
    props
}

pub(super) fn paragraph(p: &Paragraph) -> Element {
    let mut e = Element::new("w:p").with("xmlns:w", W);
    patch_paragraph_format(&mut e, &p.format);
    for tab in &p.format.tabs {
        patch_paragraph_tab(
            &mut e,
            (tab.position * 20.).round() as i32,
            Some((tab.alignment, tab.leader)),
        );
    }
    if p.page_break_before {
        if e.child_ns("pPr", W).is_none() {
            e.push(e.new_child("pPr"));
        }
        let properties = e.child_ns_mut("pPr", W).unwrap();
        properties.push(properties.new_child("pageBreakBefore"));
        order_paragraph_properties(properties);
    }
    let mut r = e.new_child("r");
    let props = run_properties(&e, &p.style);
    if p.text.is_empty() {
        if e.child_ns("pPr", W).is_none() {
            e.children.insert(0, Node::Element(e.new_child("pPr")));
        }
        let paragraph_props = e.child_ns_mut("pPr", W).unwrap();
        paragraph_props.push(props.clone());
        order_paragraph_properties(paragraph_props);
    }
    r.push(props);
    r.children.extend(text_nodes(&r, &p.text, &[]));
    e.push(r);
    e.resolve_created_namespaces();
    e
}
pub(super) fn text_nodes(parent: &Element, text: &str, breaks: &[Element]) -> Vec<Node> {
    let mut nodes = Vec::new();
    let mut start = 0;
    let mut soft_breaks = breaks.iter().filter(|b| {
        matches!(b.local(), "br" | "cr") && !matches!(b.attr("w:type"), Some("page" | "column"))
    });
    let mut page_breaks = breaks.iter().filter(|b| b.attr("w:type") == Some("page"));
    let mut column_breaks = breaks.iter().filter(|b| b.attr("w:type") == Some("column"));
    let mut comments = breaks
        .iter()
        .filter(|node| node.local() == "commentReference" && text_control(node) == Some('\u{5}'));
    for (index, ch) in text.char_indices() {
        if !matches!(
            ch,
            '\n' | '\t' | '\u{5}' | '\u{c}' | '\u{e}' | '\u{2011}' | '\u{ad}'
        ) {
            continue;
        }
        if index > start {
            nodes.push(Node::Element(
                parent
                    .value_child("t", &text[start..index])
                    .with("xml:space", "preserve"),
            ));
        }
        let control = if ch == '\t' {
            parent.new_child("tab")
        } else if ch == '\u{2011}' {
            parent.new_child("noBreakHyphen")
        } else if ch == '\u{ad}' {
            parent.new_child("softHyphen")
        } else if ch == '\u{5}' {
            comments.next().cloned().unwrap_or_else(|| {
                Element::new("wxeleComment:reference")
                    .with("xmlns:wxeleComment", LEGACY_COMMENT_NS)
                    .with(
                        "xmlns:mc",
                        "http://schemas.openxmlformats.org/markup-compatibility/2006",
                    )
                    .with("mc:Ignorable", "wxeleComment")
            })
        } else {
            let (existing, kind) = match ch {
                '\u{c}' => (page_breaks.next(), Some("page")),
                '\u{e}' => (column_breaks.next(), Some("column")),
                _ => (soft_breaks.next(), None),
            };
            existing.cloned().unwrap_or_else(|| {
                let mut b = parent.new_child("br");
                if let Some(kind) = kind {
                    b.set("w:type", kind);
                }
                b
            })
        };
        nodes.push(Node::Element(control));
        start = index + ch.len_utf8();
    }
    if start < text.len() || nodes.is_empty() {
        nodes.push(Node::Element(
            parent
                .value_child("t", &text[start..])
                .with("xml:space", "preserve"),
        ));
    }
    nodes
}
fn patch_text(e: &mut Element, replacement: &[Node], used: &mut bool) {
    let mut children = Vec::with_capacity(e.children.len());
    for mut node in std::mem::take(&mut e.children) {
        if let Node::Element(child) = &mut node {
            if child.namespace_uri() == Some(W) || child.namespace_uri() == Some(LEGACY_COMMENT_NS)
            {
                if child.local() == "t" || text_control(child).is_some() {
                    if !*used {
                        children.extend_from_slice(replacement);
                        *used = true;
                    }
                    continue;
                }
                if matches!(child.local(), "p" | "pPr" | "rPr") {
                    children.push(node);
                    continue;
                }
            }
            patch_text(child, replacement, used);
        }
        children.push(node);
    }
    e.children = children;
}
fn patch_paragraphs(
    e: &mut Element,
    ps: &[Paragraph],
    index: &mut usize,
    styles: &Styles,
    table_styles: &[std::rc::Rc<[&Element]>],
) -> Result<()> {
    if e.local() == "p" && e.namespace_uri() == Some(W) {
        if let Some(p) = ps.get(*index) {
            let effective = styles.resolve_table_run(e, first_run(e), &table_styles[*index])?;
            let original_shading = effective
                .child_ns("pPr", W)
                .and_then(|properties| properties.child_ns("shd", W))
                .and_then(|shading| {
                    docx_tables::shading_fill(shading, &styles.theme)
                        .map(|effective| (shading, effective))
                });
            patch_paragraph_format_from(
                e,
                &p.format,
                &paragraph_format(&effective),
                original_shading,
                effective
                    .child_ns("pPr", W)
                    .and_then(|properties| properties.child_ns("pBdr", W)),
            );
            let old_break = effective
                .child_ns("pPr", W)
                .and_then(|p| p.child_ns("pageBreakBefore", W))
                .is_some_and(on);
            if old_break != p.page_break_before {
                if e.child_ns("pPr", W).is_none() {
                    e.children.insert(0, Node::Element(e.new_child("pPr")));
                }
                let properties = e.child_ns_mut("pPr", W).unwrap();
                set_value_property(
                    properties,
                    "pageBreakBefore",
                    if p.page_break_before { "1" } else { "0" },
                );
                order_paragraph_properties(properties);
            }
            let original_style = style(&effective, &paragraph_text(e));
            if original_style != p.style {
                fn apply(e: &mut Element, s: &Style, old: &Style) {
                    if e.local() == "r" && e.namespace_uri() == Some(W) {
                        let mut props = e
                            .child_ns("rPr", W)
                            .cloned()
                            .unwrap_or_else(|| e.new_child("rPr"));
                        for (name, value, previous) in [
                            ("b", s.bold, old.bold),
                            ("i", s.italic, old.italic),
                            ("strike", s.strike, old.strike),
                        ] {
                            if value == previous {
                                continue;
                            }
                            set_value_property(&mut props, name, if value { "1" } else { "0" });
                        }
                        if s.underline != old.underline {
                            set_value_property(&mut props, "u", &s.underline);
                        }
                        if s.size != old.size {
                            set_value_property(
                                &mut props,
                                "sz",
                                &((s.size * 2.).round() as u32).to_string(),
                            );
                        }
                        if s.font != old.font {
                            let mut fonts = props
                                .child_ns("rFonts", W)
                                .cloned()
                                .unwrap_or_else(|| props.new_child("rFonts"));
                            for theme in [
                                "w:asciiTheme",
                                "w:hAnsiTheme",
                                "w:eastAsiaTheme",
                                "w:cstheme",
                            ] {
                                fonts.remove_attribute(theme);
                            }
                            for name in ["w:ascii", "w:hAnsi", "w:eastAsia", "w:cs"] {
                                fonts.set(name, &s.font);
                            }
                            props.remove_ns("rFonts", W);
                            props.push(fonts);
                        }
                        if s.color != old.color {
                            let mut color = props
                                .child_ns("color", W)
                                .cloned()
                                .unwrap_or_else(|| props.new_child("color"));
                            for attribute in ["w:themeColor", "w:themeTint", "w:themeShade"] {
                                color.remove_attribute(attribute);
                            }
                            color.set(
                                "w:val",
                                &format!("{:02X}{:02X}{:02X}", s.color[0], s.color[1], s.color[2]),
                            );
                            props.remove_ns("color", W);
                            props.push(color);
                        }
                        order_run_properties(&mut props);
                        e.remove_ns("rPr", W);
                        e.children.insert(0, Node::Element(props));
                    }
                    for c in e.elements_mut() {
                        if !(c.namespace_uri() == Some(W)
                            && matches!(c.local(), "rPr" | "pPr" | "p"))
                        {
                            apply(c, s, old)
                        }
                    }
                }
                apply(e, &p.style, &original_style);
                if p.text.is_empty() {
                    let mut mark = e.new_child("r");
                    if let Some(props) = e.child_ns("pPr", W).and_then(|p| p.child_ns("rPr", W)) {
                        mark.push(props.clone());
                    }
                    apply(&mut mark, &p.style, &original_style);
                    if let Some(props) = mark.child_ns("rPr", W) {
                        if e.child_ns("pPr", W).is_none() {
                            e.children.insert(0, Node::Element(e.new_child("pPr")));
                        }
                        let ppr = e.child_ns_mut("pPr", W).unwrap();
                        ppr.remove_ns("rPr", W);
                        ppr.push(props.clone());
                        order_paragraph_properties(ppr);
                    }
                }
            }
            let previous_text = paragraph_text(e);
            if previous_text != p.text && !super::docx_text_edit::patch(e, &previous_text, &p.text)
            {
                if contains_ruby(e) {
                    return Err("ルビを含む段落の構造を変更できません".into());
                }
                // Keep explicit page/column break attributes when editing text
                // without changing the corresponding break's ordinal position.
                fn collect_breaks(e: &Element, out: &mut Vec<Element>) {
                    for child in e.elements() {
                        if child.namespace_uri() == Some(W) {
                            if matches!(child.local(), "p" | "pPr" | "rPr") {
                                continue;
                            }
                            if matches!(child.local(), "br" | "cr")
                                || text_control(child) == Some('\u{5}')
                            {
                                out.push(child.clone());
                                continue;
                            }
                        }
                        collect_breaks(child, out);
                    }
                }
                let mut breaks = Vec::new();
                collect_breaks(e, &mut breaks);
                let replacement = text_nodes(e, &p.text, &breaks);
                let mut used = false;
                patch_text(e, &replacement, &mut used);
                if !used {
                    let mut r = e.new_child("r");
                    if let Some(properties) = paragraph(p)
                        .child_ns("r", W)
                        .and_then(|run| run.child_ns("rPr", W))
                    {
                        r.push(properties.clone());
                    }
                    r.children.extend(replacement);
                    e.push(r)
                }
            }
        }
        *index += 1;
        return Ok(());
    }
    for c in e.elements_mut() {
        patch_paragraphs(c, ps, index, styles, table_styles)?;
    }
    Ok(())
}

pub(super) fn document_has_ruby(doc: &Document) -> Result<bool> {
    if super::word_document(doc)?
        .as_ref()
        .is_some_and(contains_ruby)
    {
        return Ok(true);
    }
    let Some(package) = super::word_package(doc) else {
        return Ok(false);
    };
    let relationships = "word/_rels/document.xml.rels";
    if !package.parts.contains_key(relationships) {
        return Ok(false);
    }
    for rel in package.get(relationships)?.elements() {
        const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
        let kind = rel.attr("Type").and_then(|value| value.strip_prefix(REL));
        if !matches!(kind, Some("header" | "footer" | "footnotes" | "endnotes"))
            || rel.attr("TargetMode") == Some("External")
        {
            continue;
        }
        let target = rel
            .attr("Target")
            .ok_or("Word パーツの参照先がありません")?;
        let path = super::resolve_part("word/document.xml", target)?;
        if contains_ruby(&package.get(&path)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

type PositionedRubyMarkup = (usize, usize, Vec<u8>);

#[test]
fn ruby_markup_distinguishes_repeated_parent_text() {
    let mut first = Document::new(Kind::Document);
    first.set_text("🦀山山");
    let mut second = first.clone();
    super::word_selection::edit_ruby_reading(&mut first, "🦀".len().."🦀山".len(), Some("やま"))
        .unwrap();
    super::word_selection::edit_ruby_reading(
        &mut second,
        "🦀山".len().."🦀山山".len(),
        Some("やま"),
    )
    .unwrap();
    let first = body_ruby_markup(&first).unwrap();
    let second = body_ruby_markup(&second).unwrap();
    assert_eq!(first[0].2, second[0].2);
    assert_eq!((first[0].1, second[0].1), (2, 3));
}

pub(super) fn body_ruby_markup(doc: &Document) -> Result<Vec<PositionedRubyMarkup>> {
    fn collect(
        element: &Element,
        paragraph: usize,
        offset: &mut usize,
        output: &mut Vec<PositionedRubyMarkup>,
    ) {
        if element.namespace_uri() == Some(W) {
            match element.local() {
                "ruby" => {
                    output.push((paragraph, *offset, element.bytes()));
                    *offset += paragraph_text(element).encode_utf16().count();
                    return;
                }
                "t" => {
                    *offset += element.text().encode_utf16().count();
                    return;
                }
                "p" | "pPr" | "rPr" => return,
                _ => {}
            }
        }
        if let Some(control) = text_control(element) {
            *offset += control.len_utf16();
        }
        for child in element.elements() {
            collect(child, paragraph, offset, output);
        }
    }
    let mut output = Vec::new();
    if let Some(root) = super::word_document(doc)? {
        let mut paragraphs = Vec::new();
        body_paragraphs(&root, &mut paragraphs);
        for (index, paragraph) in paragraphs.into_iter().enumerate() {
            let mut offset = 0;
            for child in paragraph.elements() {
                collect(child, index, &mut offset, &mut output);
            }
        }
    }
    Ok(output)
}

fn contains_ruby(element: &Element) -> bool {
    element.elements().any(|child| {
        (child.namespace_uri() == Some(W) && child.local() == "ruby") || contains_ruby(child)
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RubyReadingValue {
    pub reading: String,
    pub base: String,
    pub size: Option<u16>,
    pub raise_half_points: Option<u16>,
    pub alignment: super::word_runs::RubyAlignment,
}

pub(super) fn body_ruby_readings(doc: &Document) -> Result<Vec<RubyReadingValue>> {
    Ok(super::word_document(doc)?
        .as_ref()
        .map_or_else(Vec::new, ruby_readings))
}

pub(super) fn ruby_readings(root: &Element) -> Vec<RubyReadingValue> {
    fn collect(e: &Element, readings: &mut Vec<RubyReadingValue>) {
        if e.namespace_uri() == Some(W) && e.local() == "ruby" {
            let [reading, base] = ["rt", "rubyBase"]
                .map(|name| e.child_ns(name, W).map_or_else(String::new, paragraph_text));
            let properties = e.child_ns("rubyPr", W);
            let number = |name| {
                let value = properties?.child_ns(name, W)?.attr("w:val")?;
                let half_points = (half_point_measure(value)? * 2.).round();
                (half_points <= f32::from(u16::MAX)).then_some(half_points as u16)
            };
            let alignment = super::word_runs::RubyAlignment::read(properties);
            readings.push(RubyReadingValue {
                reading,
                base,
                size: number("hps"),
                raise_half_points: number("hpsRaise"),
                alignment,
            });
        } else {
            for child in e.elements() {
                collect(child, readings);
            }
        }
    }
    let mut readings = Vec::new();
    collect(root, &mut readings);
    readings
}
pub fn write(d: &Document) -> Result<Package> {
    let Content::Text(ps) = &d.content else {
        return Err("文書ではありません".into());
    };
    for paragraph in ps {
        paragraph.format.validate()?;
    }
    let mut p = d.package.as_deref().cloned().unwrap_or_else(|| {
        base_package(
            "word/document.xml",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
        )
    });
    p.parts.extend(d.word_parts.clone());
    if let Some(source) = &d.word_document_xml {
        p.parts
            .insert("word/document.xml".into(), source.as_bytes().to_vec());
    }
    let has_source = d.package.is_some() || p.parts.contains_key("word/document.xml");
    let mut root = if has_source {
        let source = p.get("word/document.xml").map_err(|error| {
            format!("DOCX の元の本文を読み込めないため保存を中止しました: {error}")
        })?;
        if source.namespace_uri() != Some(W) || source.local() != "document" {
            return Err("DOCX の元の本文のルート要素が不正なため保存を中止しました".into());
        }
        source
    } else {
        let mut e = Element::new("w:document").with("xmlns:w", W).with(
            "xmlns:r",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        );
        e.push(e.new_child("body"));
        e
    };
    let styles = Styles::read(&p)?;
    let table_styles: Vec<_> = styles
        .body_styles(root.child_ns("body", W).ok_or("文書本文がありません")?)?
        .into_iter()
        .map(|(_, table)| table)
        .collect();
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    if has_source && table_styles.len() == ps.len() {
        patch_paragraphs(body, ps, &mut 0, &styles, &table_styles)?;
    } else {
        if has_source
            && body.elements().any(|paragraph| {
                paragraph
                    .child_ns("pPr", W)
                    .is_some_and(|properties| properties.child_ns("sectPr", W).is_some())
            })
        {
            return Err(
                "段落の変更とセクション区切りを対応付けられないため、保存を中止しました。".into(),
            );
        }
        let mut embedded = vec![];
        for name in ["drawing", "pict", "object", "altChunk"] {
            body.all(name, &mut embedded);
        }
        if has_source
            && (!embedded.is_empty()
                || body
                    .elements()
                    .any(|e| e.namespace_uri() != Some(W) || !matches!(e.local(), "p" | "sectPr")))
        {
            return Err("表等を含む文書の段落追加・削除は未対応です。元ファイルを保持するため保存を中止しました。段落数を戻すか、新規文書に本文をコピーしてください。".into());
        }
        let sec = body.child_ns("sectPr", W).cloned();
        body.children.clear();
        for para in ps {
            body.push(paragraph(para))
        }
        if let Some(sec) = sec {
            body.push(sec)
        }
    }
    let (w, h) = d.print.size();
    if !crate::paper::valid([w, h]) {
        return Err("用紙の寸法が不正または未対応です".into());
    }
    let original = body.child_ns("sectPr", W);
    let mut original_print = PrintSettings::default();
    if let Some(original) = original {
        section_print(original, &mut original_print);
    }
    let paper_changed = !has_source
        || original_print.size() != (w, h)
        || original_print.landscape != d.print.landscape;
    let m = d.print.page_margins();
    let margins_changed = !has_source || original_print.page_margins() != m;
    if paper_changed || margins_changed {
        let mut sec = original
            .cloned()
            .unwrap_or_else(|| body.new_child("sectPr"));
        if paper_changed {
            write_section_paper(&mut sec, &d.print, None);
        }
        if margins_changed {
            let mut margins = sec
                .child_ns("pgMar", W)
                .cloned()
                .unwrap_or_else(|| sec.new_child("pgMar").with("w:gutter", "0"));
            write_page_margins(&mut margins, m);
            sec.remove_ns("pgMar", W);
            sec.push(margins);
        }
        order_section_properties(&mut sec);
        body.remove_ns("sectPr", W);
        body.push(sec);
    }
    super::docx_tables::patch_row_flags(&mut root, ps)?;
    p.put("word/document.xml", &root);
    if !p.parts.contains_key("word/_rels/document.xml.rels") {
        p.put(
            "word/_rels/document.xml.rels",
            &Element::new("Relationships").with(
                "xmlns",
                "http://schemas.openxmlformats.org/package/2006/relationships",
            ),
        );
    }
    Ok(p)
}

fn write_section_paper(sec: &mut Element, print: &PrintSettings, code: Option<u32>) {
    let (w, h) = print.size();
    let original = sec.child_ns("pgSz", W);
    let dimensions = original
        .and_then(|size| size.attr("w:w").zip(size.attr("w:h")))
        .and_then(|(width, height)| page_measure_points(width).zip(page_measure_points(height)));
    if dimensions == Some((w, h))
        && original
            .is_some_and(|size| (size.attr("w:orient") == Some("landscape")) == print.landscape)
    {
        if let Some(code) = code {
            sec.child_ns_mut("pgSz", W)
                .unwrap()
                .set("w:code", &code.to_string());
        }
        return;
    }
    let mut sz = original.cloned().unwrap_or_else(|| sec.new_child("pgSz"));
    let width = (w * 20.).round() as u32;
    let height = (h * 20.).round() as u32;
    let original = dimensions.map(|(w, h)| ((w * 20.).round() as u32, (h * 20.).round() as u32));
    if !matches!(original, Some((a, b)) if (a == width && b == height) || (a == height && b == width))
    {
        // A device-specific paper code is stale when selecting another size.
        sz.remove_attribute("w:code");
    }
    if let Some(code) = code {
        sz.set("w:code", &code.to_string());
    }
    sz.set("w:w", &width.to_string());
    sz.set("w:h", &height.to_string());
    sz.remove_attribute("w:orient");
    if print.landscape {
        sz.set("w:orient", "landscape")
    }
    sec.remove_ns("pgSz", W);
    sec.push(sz);
}

fn write_page_margins(element: &mut Element, margins: PageMargins) {
    for (key, value) in [
        ("w:top", margins.top),
        ("w:left", margins.left),
        ("w:right", margins.right),
        ("w:bottom", margins.bottom),
        ("w:header", margins.header),
        ("w:footer", margins.footer),
    ] {
        let previous = element.attr(key).and_then(page_measure_points);
        let vertical = matches!(key, "w:top" | "w:bottom");
        if previous.is_some_and(|points| (vertical || points >= 0.) && points.abs() == value) {
            continue;
        }
        let distance = (value * 20.).round() as u32;
        let fixed = vertical && previous.is_some_and(|points| points < 0.);
        element.set(
            key,
            &if fixed && distance != 0 {
                format!("-{distance}")
            } else {
                distance.to_string()
            },
        );
    }
}
