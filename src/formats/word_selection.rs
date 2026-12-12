use super::{
    Element, Node, docx,
    docx_styles::Styles,
    word_headers::{self, Format},
};
use crate::{Result, model::*};
use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RubyReading<'a> {
    pub text: &'a str,
    pub size: Option<u16>,
    pub raise_half_points: u16,
    pub font: Option<&'a str>,
    pub alignment: &'static str,
    pub base_sizes: &'a [(usize, u16)],
    pub format_only: bool,
}

pub(crate) fn valid_ruby_text(text: &str) -> bool {
    !text.trim().is_empty()
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{fffe}' | '\u{ffff}')
        })
}

pub(crate) fn ruby_range_is_whole(text: &str, range: &Range<usize>) -> bool {
    let boundary = |offset| {
        offset == text.len()
            || text
                .grapheme_indices(true)
                .any(|(start, _)| start == offset)
    };
    range.start <= range.end && boundary(range.start) && boundary(range.end)
}

pub(super) fn validate_ruby_replacement(
    mut text: String,
    range: Range<usize>,
    base: &str,
) -> Result<()> {
    text.replace_range(range.clone(), base);
    if !ruby_range_is_whole(&text, &(range.start..range.start + base.len())) {
        return Err("新しい親文字が前後の文字と結合します".into());
    }
    Ok(())
}

pub(crate) fn edit_ruby_reading(
    doc: &mut Document,
    selection: Range<usize>,
    reading: Option<&str>,
) -> Result<bool> {
    edit_ruby(doc, selection, reading, None)
}

pub(crate) fn edit_ruby(
    doc: &mut Document,
    selection: Range<usize>,
    reading: Option<&str>,
    base: Option<&str>,
) -> Result<bool> {
    edit_ruby_with_format(doc, selection, reading, base, None)
}

pub(crate) fn edit_ruby_alignment(
    doc: &mut Document,
    selection: Range<usize>,
    reading: &str,
    alignment: super::word_runs::RubyAlignment,
) -> Result<bool> {
    if !ruby_alignment_supported(doc, alignment) {
        return Err("ルビの配置を変更するには DOCX で保存してください".into());
    }
    edit_ruby_with_format(
        doc,
        selection,
        Some(reading),
        None,
        Some(RubyFormat::Alignment(alignment)),
    )
}

pub(crate) fn ruby_alignment_supported(
    doc: &Document,
    alignment: super::word_runs::RubyAlignment,
) -> bool {
    use super::word_runs::RubyAlignment as A;
    !matches!(alignment, A::DistributeSpace | A::RightVertical)
        || !doc
            .path
            .as_ref()
            .and_then(|path| path.extension())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("doc"))
}

pub(crate) fn edit_ruby_size(
    doc: &mut Document,
    selection: Range<usize>,
    reading: &str,
    size: Option<u16>,
) -> Result<bool> {
    edit_ruby_with_format(
        doc,
        selection,
        Some(reading),
        None,
        Some(RubyFormat::Size(size)),
    )
}

#[derive(Clone, Copy)]
enum RubyFormat {
    Alignment(super::word_runs::RubyAlignment),
    Size(Option<u16>),
}

fn edit_ruby_with_format(
    doc: &mut Document,
    selection: Range<usize>,
    reading: Option<&str>,
    base: Option<&str>,
    format: Option<RubyFormat>,
) -> Result<bool> {
    if doc.read_only || doc.kind() != Kind::Document {
        return Err("編集可能な Word 文書でルビを変更してください".into());
    }
    if selection.is_empty()
        || base.is_some_and(|base| !valid_ruby_text(base))
        || reading.is_some_and(|reading| !valid_ruby_text(reading))
    {
        return Err("ルビの親文字全体を選択し、読み仮名を入力してください".into());
    }
    let text = doc.text();
    if !ruby_range_is_whole(&text, &selection) {
        return Err("文字の選択範囲が不正です".into());
    }
    if reading.is_some() && !valid_ruby_text(&text[selection.clone()]) {
        return Err("ルビを付ける文字を選択してください".into());
    }
    if let Some(base) = base {
        validate_ruby_replacement(text, selection.clone(), base)?;
    }
    let mut staged = doc.clone();
    staged.package = Some(Arc::new(word_headers::source(doc)?));
    let package = docx::write(&staged)?;
    let styles = Styles::read(&package)?;
    let mut root = package.get("word/document.xml")?;
    let mut base_sizes = Vec::new();
    let (base_size, alignment) = if reading.is_some() {
        staged.package = Some(Arc::new(package));
        staged.word_document_xml = None;
        let Content::Text(paragraphs) = &staged.content else {
            return Err("文書ではありません".into());
        };
        let (paragraph_index, paragraph_start) = paragraphs
            .iter()
            .scan(0, |offset, paragraph| {
                let start = *offset;
                *offset += paragraph.text.len() + 1;
                Some((start, *offset))
            })
            .enumerate()
            .find(|(_, (_, end))| selection.start < *end)
            .map(|(index, (start, _))| (index, start))
            .ok_or("ルビを付ける文字を選択してください")?;
        let spans = super::word_runs::read(&staged, paragraphs)?;
        let paragraph = &paragraphs[paragraph_index];
        let spans = &spans[paragraph_index];
        let base_size = ruby_base_size_at(paragraph, spans, selection.start - paragraph_start)
            .ok_or("ルビを付ける文字を選択してください")?;
        base_sizes.extend(spans.iter().filter_map(|span| {
            let start = paragraph_start + span.range.start;
            (selection.start < start && start < selection.end)
                .then_some((start, ruby_half_points(span.style.size)))
        }));
        let vertical = {
            let index = paragraph_index;
            let cell_direction = super::docx_tables::read_styled(&root, &styles)
                .ok()
                .and_then(|tables| {
                    tables.tables.iter().find_map(|table| {
                        super::docx_tables::cell_at(table, index).map(|cell| cell.text_direction)
                    })
                });
            cell_direction.map_or_else(
                || docx::paragraph_section_is_vertical(&root, index),
                |direction| direction == super::docx_tables::CellTextDirection::Vertical,
            )
        };
        let alignment = if vertical { "rightVertical" } else { "center" };
        (base_size, alignment)
    } else {
        (22, "center")
    };
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    let changed = patch_ruby_reading(
        body,
        &selection,
        reading.map(|text| RubyReading {
            text,
            size: match format {
                Some(RubyFormat::Size(size)) => {
                    Some(size.unwrap_or_else(|| default_edit_ruby_size(f32::from(base_size) / 2.)))
                }
                _ => None,
            },
            raise_half_points: 0,
            font: None,
            alignment: match format {
                Some(RubyFormat::Alignment(value)) => value.word_value(),
                _ => alignment,
            },
            base_sizes: &base_sizes,
            format_only: format.is_some(),
        }),
        base_size,
        &mut 0,
        base,
        Some(&styles),
    )?
    .ok_or("一続きの文字列、または既存のルビの親文字全体を選択してください")?;
    if changed {
        let summaries = styles
            .body_styles(&root)?
            .into_iter()
            .map(|(paragraph, table)| {
                let text = docx::paragraph_text(paragraph);
                let style = docx::style(
                    &styles.resolve_table_run(
                        paragraph,
                        super::docx_styles::first_run(paragraph),
                        &table,
                    )?,
                    &text,
                );
                Ok((text, style))
            })
            .collect::<Result<Vec<_>>>()?;
        doc.word_document_xml = Some(Arc::new(
            String::from_utf8(root.bytes()).map_err(|error| error.to_string())?,
        ));
        if let Content::Text(paragraphs) = &mut doc.content {
            for (paragraph, (text, style)) in paragraphs.iter_mut().zip(summaries) {
                paragraph.text = text;
                paragraph.style = style;
            }
        }
        doc.dirty = true;
    }
    Ok(changed)
}

pub(super) fn ruby_base_sizes(
    doc: &Document,
    starts: impl IntoIterator<Item = usize>,
) -> Result<Vec<Option<u16>>> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    let spans = super::word_runs::read(doc, paragraphs)?;
    let offsets: Vec<_> = paragraphs
        .iter()
        .scan(0, |offset, paragraph| {
            let start = *offset;
            *offset += paragraph.text.len() + 1;
            Some(start)
        })
        .collect();
    Ok(starts
        .into_iter()
        .map(|start| {
            let index = offsets
                .partition_point(|&offset| offset <= start)
                .checked_sub(1)?;
            let local = start - offsets[index];
            ruby_base_size_at(&paragraphs[index], &spans[index], local)
        })
        .collect())
}

fn ruby_half_points(size: f32) -> u16 {
    (size * 2.).round().clamp(1., 2000.) as u16
}

pub(super) fn default_edit_ruby_size(base_points: f32) -> u16 {
    ruby_half_points(crate::model::default_ruby_size(base_points))
}

pub(super) fn ruby_base_size_at(
    paragraph: &Paragraph,
    spans: &[super::word_runs::Span],
    local: usize,
) -> Option<u16> {
    if local >= paragraph.text.len() {
        return None;
    }
    let index = spans.partition_point(|span| span.range.end <= local);
    let size = spans
        .get(index)
        .filter(|span| span.range.contains(&local))
        .map_or(paragraph.style.size, |span| span.style.size);
    Some(ruby_half_points(size))
}

pub(super) fn patch_ruby_reading(
    element: &mut Element,
    selection: &Range<usize>,
    reading: Option<RubyReading<'_>>,
    base_size: u16,
    offset: &mut usize,
    base: Option<&str>,
    styles: Option<&Styles>,
) -> Result<Option<bool>> {
    let word = element.namespace_uri() == Some(W);
    if word {
        match element.local() {
            "pPr" | "rPr" => return Ok(None),
            "fldSimple" | "drawing" | "pict" | "object" | "ins" | "del" => {
                *offset += docx::paragraph_text(element).len();
                return Ok(None);
            }
            "r" => {
                if reading.is_none() {
                    *offset += docx::paragraph_text(element).len();
                    return Ok(None);
                }
                let reading = reading.unwrap();
                if !reading.format_only {
                    let mut cursor = *offset;
                    for (index, node) in element.children.iter().enumerate() {
                        let Node::Element(child) = node else { continue };
                        let value = docx::paragraph_text(child);
                        let start = cursor;
                        cursor += value.len();
                        if child.namespace_uri() != Some(W)
                            || child.local() != "t"
                            || base.is_some()
                            || !(start..cursor).contains(&selection.start)
                        {
                            continue;
                        }
                        let from = selection.start - start;
                        let mut base = String::new();
                        let mut base_nodes = Vec::new();
                        let mut last = index;
                        let mut end = start;
                        let mut suffix = None;
                        for (position, node) in element.children.iter().enumerate().skip(index) {
                            let Node::Element(text) = node else {
                                if matches!(node, Node::Text(value) if value.trim().is_empty()) {
                                    continue;
                                }
                                break;
                            };
                            if text.namespace_uri() != Some(W) || text.local() != "t" {
                                break;
                            }
                            let value = text.text();
                            let next = end + value.len();
                            let from = selection.start.saturating_sub(end);
                            let to = selection.end.min(next) - end;
                            let part = value.get(from..to).ok_or("文字の選択範囲が不正です")?;
                            base.push_str(part);
                            base_nodes.push(ruby_text_node(text, part));
                            last = position;
                            end = next;
                            if end >= selection.end {
                                if to < value.len() {
                                    suffix = Some(ruby_text_node(text, &value[to..]));
                                }
                                break;
                            }
                        }
                        if end < selection.end {
                            break;
                        }
                        if !valid_ruby_text(&base) {
                            return Err("ルビを付ける文字を選択してください".into());
                        }
                        let mut base_run = element.clone_with_children(base_nodes);
                        if let Some(properties) = element.child_ns("rPr", W) {
                            base_run
                                .children
                                .insert(0, Node::Element(properties.clone()));
                        }
                        let ruby =
                            new_ruby(element, reading, base_size, vec![Node::Element(base_run)]);
                        let mut replacement = Vec::new();
                        if from != 0 {
                            replacement.push(ruby_text_node(child, &value[..from]));
                        }
                        replacement.push(Node::Element(ruby));
                        replacement.extend(suffix);
                        element.children.splice(index..=last, replacement);
                        return Ok(Some(true));
                    }
                }
            }
            "ruby" => {
                let start = *offset;
                *offset += docx::paragraph_text(element).len();
                if *selection != (start..*offset) {
                    return Ok(None);
                }
                let Some(reading) = reading else {
                    return Ok(None);
                };
                if reading.format_only {
                    if let Some(size) = reading.size {
                        let styles = styles.ok_or("ルビの書式を読み込めません")?;
                        return update_ruby_size(element, size, styles).map(Some);
                    }
                    return Ok(Some(update_ruby_alignment(element, reading.alignment)));
                }
                return update_ruby_text(element, reading.text, base).map(Some);
            }
            "t" => {
                *offset += element.text().len();
                return Ok(None);
            }
            _ => {}
        }
    }
    if let Some(control) = docx::text_control(element) {
        *offset += control.len_utf8();
    }
    let paragraph = word && element.local() == "p";
    if base.is_none()
        && let Some(reading) = reading
        && !reading.format_only
        && wrap_ruby_across_runs(element, selection, reading, base_size, *offset, styles)
    {
        return Ok(Some(true));
    }
    for index in 0..element.children.len() {
        let Node::Element(child) = &mut element.children[index] else {
            continue;
        };
        if paragraph && child.namespace_uri() == Some(W) && child.local() == "p" {
            continue;
        }
        if reading.is_none()
            && child.namespace_uri() == Some(W)
            && child.local() == "r"
            && let Some(runs) = unwrap_ruby(child, selection, *offset, styles)?
        {
            element.children.splice(index..=index, runs);
            return Ok(Some(true));
        }
        if let Some(changed) =
            patch_ruby_reading(child, selection, reading, base_size, offset, base, styles)?
        {
            return Ok(Some(changed));
        }
    }
    *offset += usize::from(paragraph);
    Ok(None)
}

fn wrap_ruby_across_runs(
    parent: &mut Element,
    selection: &Range<usize>,
    reading: RubyReading<'_>,
    base_size: u16,
    mut offset: usize,
    styles: Option<&Styles>,
) -> bool {
    if parent.namespace_uri() != Some(W)
        || !matches!(parent.local(), "p" | "hyperlink" | "sdtContent")
    {
        return false;
    }
    let mut selected = Vec::new();
    for (index, node) in parent.children.iter().enumerate() {
        let Node::Element(run) = node else { continue };
        if run.namespace_uri() == Some(W) && run.local() == "pPr" {
            continue;
        }
        let value = docx::paragraph_text(run);
        let start = offset;
        offset += value.len();
        if offset <= selection.start || start >= selection.end {
            continue;
        }
        if run.namespace_uri() != Some(W) || run.local() != "r" {
            return false;
        }
        selected.push((index, start, offset));
    }
    let [first, .., last] = selected.as_slice() else {
        return false;
    };
    if first.1 > selection.start || last.2 < selection.end {
        return false;
    }
    let mut base_runs = Vec::new();
    let mut before = None;
    let mut after = None;
    for (index, node) in parent
        .children
        .iter()
        .enumerate()
        .take(last.0 + 1)
        .skip(first.0)
    {
        let Node::Element(run) = node else {
            if matches!(node, Node::Text(text) if text.trim().is_empty()) {
                continue;
            }
            return false;
        };
        let Ok(position) = selected.binary_search_by_key(&index, |entry| entry.0) else {
            return false;
        };
        let (_, start, end) = selected[position];
        let from = start.max(selection.start);
        let to = end.min(selection.end);
        let Some(mut fragment) = slice_ruby_run(run, start, from..to, false) else {
            return false;
        };
        let index = reading
            .base_sizes
            .partition_point(|&(start, _)| start <= from);
        if let Some(&(_, size)) = reading.base_sizes[..index].last()
            && size != base_size
            && styles
                .is_some_and(|styles| styles.has_explicit_ruby_run_size(&fragment) == Ok(false))
        {
            super::word_runs::apply_ruby_base_size(&mut fragment, &size.to_string());
        }
        base_runs.push(Node::Element(fragment));
        if start < from {
            before = slice_ruby_run(run, start, start..from, true).map(Node::Element);
            if before.is_none() {
                return false;
            }
        }
        if end > to {
            after = slice_ruby_run(run, start, to..end, true).map(Node::Element);
            if after.is_none() {
                return false;
            }
        }
    }
    let Node::Element(source) = &parent.children[first.0] else {
        return false;
    };
    let ruby = new_ruby(source, reading, base_size, base_runs);
    let outer = source.clone_with_children(vec![Node::Element(ruby)]);
    parent.children.splice(
        first.0..=last.0,
        before
            .into_iter()
            .chain([Node::Element(outer)])
            .chain(after),
    );
    true
}

fn slice_ruby_run(
    run: &Element,
    mut offset: usize,
    range: Range<usize>,
    preserve_ruby: bool,
) -> Option<Element> {
    let mut children = Vec::new();
    for node in &run.children {
        match node {
            Node::Text(text) if text.trim().is_empty() => {}
            Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "rPr" => {
                children.push(node.clone());
            }
            Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "t" => {
                let text = e.text();
                let end = offset + text.len();
                let from = offset.max(range.start);
                let to = end.min(range.end);
                if from < to {
                    children.push(ruby_text_node(e, text.get(from - offset..to - offset)?));
                }
                offset = end;
            }
            Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "ruby" => {
                let end = offset + docx::paragraph_text(e).len();
                if offset == end {
                    return None;
                }
                if offset < range.end && range.start < end {
                    if !preserve_ruby || offset < range.start || end > range.end {
                        return None;
                    }
                    children.push(node.clone());
                }
                offset = end;
            }
            _ => return None,
        }
    }
    Some(run.clone_with_children(children))
}

pub(super) fn update_ruby_alignment(element: &mut Element, alignment: &str) -> bool {
    let properties = element.child_ns("rubyPr", W);
    if super::word_runs::RubyAlignment::read(properties).word_value() == alignment {
        return false;
    }
    if properties.is_none() {
        let properties = element.new_child("rubyPr");
        element.children.insert(0, Node::Element(properties));
    }
    let properties = element.child_ns_mut("rubyPr", W).unwrap();
    if let Some(align) = properties.child_ns_mut("rubyAlign", W) {
        align.set("w:val", alignment);
    } else {
        let align = properties.new_child("rubyAlign").with("w:val", alignment);
        properties.children.insert(0, Node::Element(align));
    }
    true
}

pub(super) fn update_ruby_size(element: &mut Element, size: u16, styles: &Styles) -> Result<bool> {
    if !(1..=200).contains(&size) {
        return Err("ルビの文字サイズは0.5〜100 ptで指定してください".into());
    }
    fn set_property(parent: &mut Element, name: &str, value: u16) -> bool {
        if let Some(property) = parent.child_ns_mut(name, W) {
            if property.attr("w:val").and_then(docx::half_point_measure)
                == Some(f32::from(value) / 2.)
            {
                return false;
            }
            property.set("w:val", &value.to_string());
        } else {
            parent.push(parent.new_child(name).with("w:val", &value.to_string()));
        }
        true
    }
    fn resize_reading_runs(element: &mut Element, size: u16, styles: &Styles) -> Result<bool> {
        if element.namespace_uri() == Some(W) && element.local() == "r" {
            let mut changed = false;
            for name in ["sz", "szCs"] {
                if styles.has_ruby_run_property(element, name)? {
                    let properties = element
                        .child_ns_mut("rPr", W)
                        .ok_or("ルビの書式がありません")?;
                    if set_property(properties, name, size) {
                        docx::order_run_properties(properties);
                        changed = true;
                    }
                }
            }
            return Ok(changed);
        }
        let mut changed = false;
        for child in element.elements_mut() {
            changed |= resize_reading_runs(child, size, styles)?;
        }
        Ok(changed)
    }
    if element.child_ns("rubyPr", W).is_none() {
        element
            .children
            .insert(0, Node::Element(element.new_child("rubyPr")));
    }
    let properties = element.child_ns_mut("rubyPr", W).unwrap();
    let mut changed = set_property(properties, "hps", size);
    // hps follows rubyAlign and precedes the other ruby properties.
    if changed
        && let Some(index) = properties.children.iter().position(|node|
            matches!(node, Node::Element(property) if property.namespace_uri() == Some(W) && property.local() == "hps"))
    {
        let insertion = properties.children.iter().position(|node|
            matches!(node, Node::Element(property) if property.namespace_uri() == Some(W)
                && matches!(property.local(), "hpsRaise" | "hpsBaseText" | "lid" | "dirty")));
        if let Some(insertion) = insertion.filter(|&insertion| insertion < index) {
            let property = properties.children.remove(index);
            properties.children.insert(insertion, property);
        }
    }
    if let Some(reading) = element.child_ns_mut("rt", W) {
        changed |= resize_reading_runs(reading, size, styles)?;
    }
    Ok(changed)
}

pub(super) fn update_ruby_text(
    ruby: &mut Element,
    reading: &str,
    base: Option<&str>,
) -> Result<bool> {
    let mut updates = Vec::new();
    for (tag, value, missing, unsupported) in [
        (
            "rt",
            Some(reading),
            "読み仮名がありません",
            "このルビの読み仮名の構造は編集できません",
        ),
        (
            "rubyBase",
            base,
            "ルビの親文字がありません",
            "このルビの親文字の構造は編集できません",
        ),
    ] {
        let Some(value) = value else { continue };
        let element = ruby.child_ns(tag, W).ok_or(missing)?;
        let old = docx::paragraph_text(element);
        if old != value {
            let mut updated = element.clone();
            if !super::docx_text_edit::patch_ruby(&mut updated, &old, value) {
                return Err(unsupported.into());
            }
            updates.push((tag, updated));
        }
    }
    let changed = !updates.is_empty();
    for (tag, updated) in updates {
        *ruby.child_ns_mut(tag, W).expect("validated ruby child") = updated;
    }
    Ok(changed)
}

pub(super) fn new_ruby(
    element: &Element,
    RubyReading {
        text,
        size,
        raise_half_points,
        font,
        alignment,
        base_sizes: _,
        format_only: _,
    }: RubyReading<'_>,
    base_size: u16,
    base_runs: Vec<Node>,
) -> Element {
    let mut ruby = element.new_child("ruby");
    let mut properties = ruby.new_child("rubyPr");
    properties.push(properties.new_child("rubyAlign").with("w:val", alignment));
    let reading_size = size
        .unwrap_or_else(|| {
            (2. * crate::model::default_ruby_size(f32::from(base_size) / 2.)).round() as u16
        })
        .clamp(1, 2000);
    for (name, value) in [
        ("hps", reading_size),
        ("hpsRaise", raise_half_points),
        ("hpsBaseText", base_size),
    ] {
        properties.push(properties.new_child(name).with("w:val", &value.to_string()));
    }
    properties.push(properties.new_child("lid").with("w:val", "ja-JP"));
    ruby.push(properties);
    let mut rt = ruby.new_child("rt");
    let mut run = rt.new_child("r");
    if let Some(font) = font {
        let mut properties = run.new_child("rPr");
        properties.push(
            properties
                .new_child("rFonts")
                .with("w:ascii", font)
                .with("w:hAnsi", font)
                .with("w:eastAsia", font)
                .with("w:cs", font),
        );
        run.push(properties);
    }
    run.push(run.value_child("t", text).with("xml:space", "preserve"));
    rt.push(run);
    ruby.push(rt);
    let mut ruby_base = ruby.new_child("rubyBase");
    ruby_base.children = base_runs;
    ruby.push(ruby_base);
    ruby
}

fn ruby_text_node(source: &Element, value: &str) -> Node {
    let mut text = source.clone_with_children(vec![Node::Text(value.into())]);
    text.set("xml:space", "preserve");
    Node::Element(text)
}

pub(super) fn unwrap_ruby(
    run: &Element,
    selection: &Range<usize>,
    mut offset: usize,
    styles: Option<&Styles>,
) -> Result<Option<Vec<Node>>> {
    for (index, node) in run.children.iter().enumerate() {
        let Node::Element(child) = node else { continue };
        if child.namespace_uri() == Some(W) && child.local() == "rPr" {
            continue;
        }
        let start = offset;
        offset += docx::paragraph_text(child).len();
        if child.namespace_uri() != Some(W)
            || child.local() != "ruby"
            || *selection != (start..offset)
        {
            continue;
        }
        let base = child
            .child_ns("rubyBase", W)
            .ok_or("ルビの親文字がありません")?;
        let properties = run.child_ns("rPr", W);
        let base_size = super::word_runs::ruby_base_size(child.child_ns("rubyPr", W));
        let mut output = Vec::new();
        let fragment = |nodes: &[Node]| {
            let mut fragment = run.clone_with_children(nodes.to_vec());
            if fragment.child_ns("rPr", W).is_none()
                && let Some(properties) = properties
            {
                fragment
                    .children
                    .insert(0, Node::Element(properties.clone()));
            }
            Node::Element(fragment)
        };
        if run.children[..index]
            .iter()
            .any(|node| matches!(node, Node::Element(e) if e.local() != "rPr"))
        {
            output.push(fragment(&run.children[..index]));
        }
        let prepare_run = |run: &mut Element| -> Result<()> {
            if let Some(properties) = properties {
                inherit_ruby_base_properties(run, properties, styles)?;
            }
            if let Some(size) = base_size
                && !styles
                    .map(|styles| styles.has_explicit_ruby_run_size(run))
                    .transpose()?
                    .unwrap_or(false)
            {
                super::word_runs::apply_ruby_base_size(run, size);
            }
            Ok(())
        };
        for node in &base.children {
            let mut node = node.clone();
            match &mut node {
                Node::Text(text) if text.trim().is_empty() => continue,
                Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "r" => {
                    prepare_run(e)?;
                }
                Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "hyperlink" => {
                    for child in &mut e.children {
                        match child {
                            Node::Text(text) if text.trim().is_empty() => {}
                            Node::Element(run)
                                if run.namespace_uri() == Some(W) && run.local() == "r" =>
                            {
                                prepare_run(run)?;
                            }
                            Node::Element(marker) if is_ruby_bookmark(marker) => {}
                            _ => return Err("このルビの親文字の構造は解除できません".into()),
                        }
                    }
                }
                Node::Element(marker) if is_ruby_bookmark(marker) => {}
                _ => return Err("このルビの親文字の構造は解除できません".into()),
            }
            output.push(node);
        }
        if !run.children[index + 1..].is_empty() {
            output.push(fragment(&run.children[index + 1..]));
        }
        return Ok(Some(output));
    }
    Ok(None)
}

fn is_ruby_bookmark(element: &Element) -> bool {
    element.namespace_uri() == Some(W) && matches!(element.local(), "bookmarkStart" | "bookmarkEnd")
}

pub(super) fn apply_ruby_base_properties(
    base: &mut Element,
    outer: Option<&Element>,
    size: Option<&str>,
    styles: &Styles,
) -> Result<()> {
    for child in base
        .elements_mut()
        .filter(|child| child.namespace_uri() == Some(W))
    {
        match child.local() {
            "hyperlink" => apply_ruby_base_properties(child, outer, size, styles)?,
            "r" => {
                if let Some(outer) = outer {
                    inherit_ruby_base_properties(child, outer, Some(styles))?;
                }
                if let Some(size) = size
                    && !styles.has_explicit_ruby_run_size(child)?
                {
                    super::word_runs::apply_ruby_base_size(child, size);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn inherit_ruby_base_properties(
    run: &mut Element,
    outer: &Element,
    styles: Option<&Styles>,
) -> Result<()> {
    let (font_slots, has_font_hint) = styles
        .map(|styles| styles.ruby_run_font_attributes(run))
        .transpose()?
        .unwrap_or_default();
    let mut styled_properties = Vec::new();
    if let Some(styles) = styles {
        for property in outer
            .elements()
            .filter(|property| property.namespace_uri() == Some(W))
        {
            let name = property.local();
            if name != "rFonts" && styles.has_ruby_run_property(run, name)? {
                styled_properties.push(name);
            }
        }
    }
    if let Some(inner) = run.child_ns_mut("rPr", W) {
        for property in outer.elements() {
            if styles.is_some()
                && property.namespace_uri() == Some(W)
                && property.local() == "rFonts"
            {
                let mut fonts = inner
                    .child_ns("rFonts", W)
                    .cloned()
                    .unwrap_or_else(|| inner.new_child("rFonts"));
                for ((font, theme), supplied) in super::docx_styles::RUN_FONT_SLOTS
                    .into_iter()
                    .zip(font_slots)
                {
                    if !supplied {
                        for name in [font, theme] {
                            if let Some(value) = property.attr(name) {
                                fonts.set(name, value);
                            }
                        }
                    }
                }
                if !has_font_hint && let Some(hint) = property.attr("w:hint") {
                    fonts.set("w:hint", hint);
                }
                if !fonts.attrs.is_empty() {
                    inner.remove_ns("rFonts", W);
                    inner.push(fonts);
                }
                continue;
            }
            let present = inner.elements().any(|own| {
                own.local() == property.local() && own.namespace_uri() == property.namespace_uri()
            });
            let styled = property.namespace_uri() == Some(W)
                && styled_properties.contains(&property.local());
            if !present && !styled {
                inner.push(property.clone());
            }
        }
        docx::order_run_properties(inner);
    } else {
        run.children.insert(0, Node::Element(outer.clone()));
    }
    Ok(())
}

pub(crate) fn edit(
    doc: &mut Document,
    selection: Range<usize>,
    change: impl Fn(&mut Style),
) -> Result<bool> {
    edit_formats(doc, selection.clone(), |root, styles| {
        style_formats(root, styles, &selection, change)
    })
}

pub(crate) fn edit_character_grid(
    doc: &mut Document,
    selection: Range<usize>,
    snap: bool,
) -> Result<bool> {
    edit_formats(doc, selection, |_, _| Ok(vec![Format::SnapToGrid(snap)]))
}

pub(crate) fn edit_run_formats(
    doc: &mut Document,
    selection: Range<usize>,
    formats: Vec<Format>,
) -> Result<bool> {
    edit_formats(doc, selection, |_, _| Ok(formats))
}

fn style_formats(
    root: &Element,
    styles: &Styles,
    selection: &Range<usize>,
    change: impl Fn(&mut Style),
) -> Result<Vec<Format>> {
    let ps = styles.body_styles(root)?;
    let mut offset = 0;
    let mut representative = None;
    for (p, table) in &ps {
        let value = docx::paragraph_text(p);
        if selection.start < offset + value.len() && selection.end > offset {
            // Resolve the run containing the first selected text byte.
            fn find(
                e: &Element,
                p: &Element,
                styles: &Styles,
                table: &[&Element],
                at: usize,
                offset: &mut usize,
            ) -> Result<Option<Style>> {
                if e.namespace_uri() == Some(W) && matches!(e.local(), "pPr" | "rPr" | "p") {
                    return Ok(None);
                }
                if e.namespace_uri() == Some(W) && e.local() == "r" {
                    let text = docx::paragraph_text(e);
                    let start = *offset;
                    *offset += text.len();
                    if at >= start && at < *offset {
                        let mut cursor = start;
                        for child in e.elements().filter(|child| child.local() != "rPr") {
                            let end = cursor + docx::paragraph_text(child).len();
                            if child.namespace_uri() == Some(W)
                                && child.local() == "ruby"
                                && (cursor..end).contains(&at)
                                && let Some(base) = child.child_ns("rubyBase", W)
                            {
                                let mut base = base.clone();
                                let size =
                                    super::word_runs::ruby_base_size(child.child_ns("rubyPr", W));
                                apply_ruby_base_properties(
                                    &mut base,
                                    e.child_ns("rPr", W),
                                    size,
                                    styles,
                                )?;
                                if let Some(style) = find(&base, p, styles, table, at, &mut cursor)?
                                {
                                    return Ok(Some(style));
                                }
                                break;
                            }
                            cursor = end;
                        }
                        return Ok(Some(docx::style(
                            &styles.resolve_table_run(p, Some(e), table)?,
                            &text,
                        )));
                    }
                    return Ok(None);
                }
                for c in e.elements() {
                    if let Some(style) = find(c, p, styles, table, at, offset)? {
                        return Ok(Some(style));
                    }
                }
                Ok(None)
            }
            let at = selection.start.saturating_sub(offset);
            let mut cursor = 0;
            for child in p.elements() {
                if let Some(style) = find(child, p, styles, table, at, &mut cursor)? {
                    representative = Some(style);
                    break;
                }
            }
            break;
        }
        offset += value.len() + 1;
    }
    let Some(before) = representative else {
        return Ok(Vec::new());
    };
    let mut after = before.clone();
    change(&mut after);
    // A requested font/size may equal the first selected run but differ from
    // later runs. Detect which fields the command assigns as well as changes.
    let mut probe = before.clone();
    probe.font.push('\0');
    probe.size += 0.5;
    probe.bold = !probe.bold;
    probe.italic = !probe.italic;
    probe.strike = !probe.strike;
    probe.underline = if probe.underline == "none" {
        "single"
    } else {
        "none"
    }
    .into();
    probe.color = probe.color.map(|v| v ^ 255);
    let initial_probe = probe.clone();
    change(&mut probe);
    let mut formats = Vec::new();
    // The editor's generic default is inherited, not a literal Word font name.
    if before.font != after.font
        || (probe.font != initial_probe.font && after.font != "sans-serif")
    {
        formats.push(Format::Font(after.font))
    }
    if before.size != after.size || probe.size != initial_probe.size {
        formats.push(Format::Size(after.size))
    }
    if before.bold != after.bold || probe.bold != initial_probe.bold {
        formats.push(Format::Bold(after.bold))
    }
    if before.italic != after.italic || probe.italic != initial_probe.italic {
        formats.push(Format::Italic(after.italic))
    }
    if before.underline != after.underline || probe.underline != initial_probe.underline {
        formats.push(Format::UnderlineStyle(after.underline.clone()))
    }
    if before.strike != after.strike || probe.strike != initial_probe.strike {
        formats.push(Format::Strike(after.strike))
    }
    if before.color != after.color || probe.color != initial_probe.color {
        formats.push(Format::Color(after.color))
    }
    Ok(formats)
}

fn edit_formats(
    doc: &mut Document,
    selection: Range<usize>,
    formats_for: impl FnOnce(&Element, &Styles) -> Result<Vec<Format>>,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let text = doc.text();
    let boundary = |i| i == text.len() || text.grapheme_indices(true).any(|(start, _)| start == i);
    if selection.start > selection.end
        || selection.end > text.len()
        || !boundary(selection.start)
        || !boundary(selection.end)
    {
        return Err("文字の選択範囲が不正です".into());
    }
    if selection.is_empty() {
        return Ok(false);
    }
    // Materialize pending model edits in an XML-only package while keeping the original media.
    let mut staged = doc.clone();
    staged.package = Some(Arc::new(word_headers::source(doc)?));
    let package = docx::write(&staged)?;
    let mut root = package.get("word/document.xml")?;
    let styles = Styles::read(&package)?;
    let formats = formats_for(&root, &styles)?;
    if formats.is_empty() {
        return Ok(false);
    }
    type TableLayers<'a> = HashMap<*const Element, Rc<[&'a Element]>>;
    fn patch(
        e: &Element,
        selection: &Range<usize>,
        offset: &mut usize,
        formats: &[Format],
        styles: &Styles,
        layers: &TableLayers<'_>,
        paragraph: Option<&Element>,
    ) -> Result<Element> {
        if e.namespace_uri() == Some(W) && matches!(e.local(), "pPr" | "rPr") {
            return Ok(e.clone());
        }
        let is_paragraph = e.namespace_uri() == Some(W) && e.local() == "p";
        let paragraph = if is_paragraph { Some(e) } else { paragraph };
        let mut output = Vec::new();
        for node in &e.children {
            let Node::Element(run) = node else {
                output.push(node.clone());
                continue;
            };
            if run.namespace_uri() != Some(W) || run.local() != "r" {
                let child = if is_paragraph && run.namespace_uri() == Some(W) && run.local() == "p"
                {
                    run.clone()
                } else {
                    patch(run, selection, offset, formats, styles, layers, paragraph)?
                };
                output.push(Node::Element(child));
                continue;
            }
            let value = docx::paragraph_text(run);
            let start = *offset;
            let end = start + value.len();
            *offset = end;
            let a = selection.start.max(start);
            let b = selection.end.min(end);
            if a >= b {
                output.push(node.clone());
                continue;
            }
            let is_note_reference = |child: &Element| {
                child.namespace_uri() == Some(W)
                    && matches!(child.local(), "footnoteReference" | "endnoteReference")
            };
            if run.elements().any(is_note_reference) {
                let mut wrapper = run.new_child("runs");
                let fragment = |children: &[Node]| {
                    let mut part = run.clone_with_children(Vec::new());
                    if let Some(properties) = run.child_ns("rPr", W) {
                        part.push(properties.clone());
                    }
                    part.children.extend(children.iter().filter(|node|
                        !matches!(node, Node::Element(e) if e.namespace_uri() == Some(W) && e.local() == "rPr")
                    ).cloned());
                    part
                };
                let mut previous = 0;
                for (index, node) in run.children.iter().enumerate() {
                    if matches!(node, Node::Element(child) if is_note_reference(child)) {
                        if previous < index {
                            wrapper.push(fragment(&run.children[previous..index]));
                        }
                        wrapper.push(fragment(std::slice::from_ref(node)));
                        previous = index + 1;
                    }
                }
                if previous < run.children.len() {
                    wrapper.push(fragment(&run.children[previous..]));
                }
                let mut position = start;
                output.extend(
                    patch(
                        &wrapper,
                        selection,
                        &mut position,
                        formats,
                        styles,
                        layers,
                        paragraph,
                    )?
                    .children,
                );
                continue;
            }
            if formats
                .iter()
                .any(|format| matches!(format, Format::HorizontalInVertical(true)))
                && let Some(paragraph) = paragraph
            {
                let table = layers
                    .get(&std::ptr::from_ref(paragraph))
                    .map_or(&[][..], |layers| layers.as_ref());
                let effective = styles.resolve_table_run(paragraph, Some(run), table)?;
                if effective
                    .child_ns("r", W)
                    .and_then(|run| run.child_ns("rPr", W))
                    .and_then(|properties| properties.child_ns("fitText", W))
                    .is_some()
                {
                    return Err(
                        "選択範囲の文字幅が固定されているため、縦中横を適用できません".into(),
                    );
                }
            }
            if let [Format::SnapToGrid(snap)] = formats
                && run.child_ns("ruby", W).is_none()
                && run
                    .child_ns("rPr", W)
                    .and_then(|p| p.child_ns("snapToGrid", W))
                    .is_some_and(|value| super::docx_styles::on(value) == *snap)
            {
                output.push(node.clone());
                continue;
            }
            for child in &run.children {
                match child {
                    Node::Element(c)
                        if c.namespace_uri() == Some(W)
                            && matches!(
                                c.local(),
                                "rPr"
                                    | "t"
                                    | "tab"
                                    | "br"
                                    | "cr"
                                    | "ruby"
                                    | "noBreakHyphen"
                                    | "softHyphen"
                            ) => {}
                    Node::Text(t) if t.trim().is_empty() => {}
                    _ => {
                        return Err("画像・フィールド等を含む文字区間の部分書式は未対応です".into());
                    }
                }
            }
            if run.child_ns("ruby", W).is_some() {
                let mut cursor = start;
                let mut intact = run.clone();
                let mut patched_inside = false;
                for child in intact.elements_mut().filter(|child| child.local() != "rPr") {
                    let end = cursor + docx::paragraph_text(child).len();
                    if child.namespace_uri() == Some(W)
                        && child.local() == "ruby"
                        && a >= cursor
                        && b <= end
                        && let Some(base) = child.child_ns_mut("rubyBase", W)
                    {
                        *base = patch(
                            base,
                            selection,
                            &mut cursor,
                            formats,
                            styles,
                            layers,
                            paragraph,
                        )?;
                        patched_inside = true;
                        break;
                    }
                    cursor = end;
                }
                if patched_inside {
                    output.push(Node::Element(intact));
                    continue;
                }
                let mut cursor = start;
                for child in run.elements().filter(|child| child.local() != "rPr") {
                    let mut isolated = run.clone_with_children(Vec::new());
                    if let Some(properties) = run.child_ns("rPr", W) {
                        isolated.push(properties.clone());
                    }
                    if child.local() == "ruby" {
                        let mut ruby = child.clone();
                        if let Some(base) = ruby.child_ns_mut("rubyBase", W) {
                            let mut base_offset = cursor;
                            *base = patch(
                                base,
                                selection,
                                &mut base_offset,
                                formats,
                                styles,
                                layers,
                                paragraph,
                            )?;
                        }
                        cursor += docx::paragraph_text(child).len();
                        isolated.push(ruby);
                        output.push(Node::Element(isolated));
                    } else {
                        isolated.push(child.clone());
                        let mut wrapper = run.new_child("rubyBase");
                        wrapper.push(isolated);
                        output.extend(
                            patch(
                                &wrapper,
                                selection,
                                &mut cursor,
                                formats,
                                styles,
                                layers,
                                paragraph,
                            )?
                            .children,
                        );
                    }
                }
                continue;
            }
            for (range, selected) in [(start..a, false), (a..b, true), (b..end, false)] {
                if range.is_empty() {
                    continue;
                }
                let mut fragment = run.clone_with_children(Vec::new());
                let mut cursor = start;
                for child in run.elements() {
                    if child.local() == "rPr" {
                        fragment.push(child.clone());
                        continue;
                    }
                    let text = docx::paragraph_text(child);
                    let token_end = cursor + text.len();
                    let from = range.start.max(cursor);
                    let to = range.end.min(token_end);
                    if from < to {
                        let mut token = child.clone();
                        if child.local() == "t" && (from != cursor || to != token_end) {
                            token.children =
                                vec![Node::Text(text[from - cursor..to - cursor].into())];
                            token.set("xml:space", "preserve");
                        }
                        fragment.push(token);
                    }
                    cursor = token_end;
                }
                if selected {
                    for format in formats {
                        if matches!(format, Format::VisibleUnderlineColor(_))
                            && fragment
                                .child_ns("rPr", W)
                                .and_then(|p| p.child_ns("u", W))
                                .is_none()
                            && let Some(paragraph) = paragraph
                        {
                            let table = layers
                                .get(&std::ptr::from_ref(paragraph))
                                .map_or(&[][..], |layers| layers.as_ref());
                            let effective =
                                styles.resolve_table_run(paragraph, Some(run), table)?;
                            if let Some(kind) = effective
                                .child_ns("r", W)
                                .and_then(|r| r.child_ns("rPr", W))
                                .and_then(|p| p.child_ns("u", W))
                                .and_then(|u| u.attr("w:val"))
                                .filter(|kind| *kind != "none")
                            {
                                word_headers::format_runs(
                                    &mut fragment,
                                    &Format::UnderlineStyle(kind.into()),
                                )?;
                            }
                        }
                        word_headers::format_runs(&mut fragment, format)?;
                    }
                }
                output.push(Node::Element(fragment));
            }
        }
        if is_paragraph {
            *offset += 1
        }
        Ok(e.clone_with_children(output))
    }
    let before = root.bytes();
    let body = root.child_ns("body", W).ok_or("文書本文がありません")?;
    let mut layers = HashMap::new();
    if formats.iter().any(|format| {
        matches!(
            format,
            Format::VisibleUnderlineColor(_) | Format::HorizontalInVertical(true)
        )
    }) {
        layers.extend(
            styles
                .body_styles(body)?
                .into_iter()
                .map(|(p, table)| (std::ptr::from_ref(p), table)),
        );
    }
    let patched = patch(body, &selection, &mut 0, &formats, &styles, &layers, None)?;
    *root.child_ns_mut("body", W).unwrap() = patched;
    let bytes = root.bytes();
    if bytes == before {
        return Ok(false);
    }
    // The model's summary style must follow the new first run; otherwise the
    // existing writer would interpret it as a paragraph-wide override on save.
    let source = styles.body_styles(&root)?;
    let Content::Text(paragraphs) = &mut staged.content else {
        return Err("文書ではありません".into());
    };
    if source.len() != paragraphs.len() {
        return Err("段落の対応が不正です".into());
    }
    for (p, (xml, table)) in paragraphs.iter_mut().zip(source) {
        p.style = docx::style(
            &styles.resolve_table_run(xml, super::docx_styles::first_run(xml), &table)?,
            &p.text,
        );
    }
    staged.package = doc.package.clone().or_else(|| Some(Arc::new(package)));
    staged.word_document_xml = Some(Arc::new(
        String::from_utf8(bytes).map_err(|e| e.to_string())?,
    ));
    staged.dirty = true;
    *doc = staged;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{self, Draw, TextEngine};
    #[test]
    fn adds_ruby_across_runs_between_existing_ruby() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p>
                <w:r><w:rPr><w:b/></w:rPr><w:ruby><w:rt><w:r><w:t>しん</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>新</w:t></w:r></w:rubyBase></w:ruby><w:t>東</w:t></w:r>
                <w:r><w:rPr><w:i/></w:rPr><w:t>京</w:t><w:ruby><w:rt><w:r><w:t>えき</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>駅</w:t></w:r></w:rubyBase></w:ruby></w:r>
            </w:p><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        let selection = "新".len().."新東京".len();
        assert!(edit_ruby_reading(&mut doc, selection, Some("とうきょう")).unwrap());
        let reopened = docx::read(docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "新東京駅");
        assert_eq!(
            docx::body_ruby_readings(&reopened)
                .unwrap()
                .into_iter()
                .map(|ruby| (ruby.reading, ruby.base))
                .collect::<Vec<_>>(),
            [
                ("しん".into(), "新".into()),
                ("とうきょう".into(), "東京".into()),
                ("えき".into(), "駅".into()),
            ]
        );
        let Content::Text(paragraphs) = &reopened.content else {
            unreachable!()
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        for (index, span) in spans[0].iter().enumerate() {
            assert_eq!(
                (span.style.bold, span.style.italic),
                (index < 2, index >= 2)
            );
        }
        assert_eq!(spans[0].len(), 4);
    }

    #[test]
    fn removing_ruby_preserves_outer_and_inner_run_properties() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:ruby><w:rubyPr><w:hpsBaseText w:val="36"/></w:rubyPr><w:rt><w:r><w:t>とう</w:t></w:r></w:rt><w:rubyBase><w:r><w:rPr><w:color w:val="0000FF"/></w:rPr><w:t>東</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        let verify = |doc: &Document| {
            let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
            assert!(pages[0].draws.iter().any(|draw| matches!(
                draw, Draw::Glyph(g) if g.unicode == "東" && g.weight.0 >= 600 && g.color == [0, 0, 255] && g.size == 18.
            )));
        };
        verify(&doc);
        assert!(edit_ruby_reading(&mut doc, 0.."東".len(), None).unwrap());
        verify(&docx::read(docx::write(&doc).unwrap()).unwrap());
    }
    #[test]
    fn removing_ruby_preserves_parent_text_hyperlink_after_reopen() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>前</w:t><w:ruby><w:rubyPr><w:hpsBaseText w:val="36"/></w:rubyPr><w:rt><w:r><w:t>とう</w:t></w:r></w:rt><w:rubyBase><w:bookmarkStart w:id="1" w:name="parent"/><w:hyperlink w:anchor="target"><w:r><w:rPr><w:i/></w:rPr><w:t>東</w:t></w:r></w:hyperlink><w:bookmarkEnd w:id="1"/></w:rubyBase></w:ruby><w:t>後</w:t></w:r></w:p></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(g) if g.unicode == "東" && g.weight.0 >= 600 && g.size == 18.
        )));
        assert!(edit_ruby_reading(&mut doc, "前".len().."前東".len(), None).unwrap());
        let reopened = docx::read(docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "前東後");
        let root = super::super::word_document(&reopened).unwrap().unwrap();
        let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
        let elements: Vec<_> = paragraph.elements().map(Element::local).collect();
        assert_eq!(
            elements,
            ["r", "bookmarkStart", "hyperlink", "bookmarkEnd", "r"]
        );
        assert_eq!(
            paragraph
                .child_ns("bookmarkStart", W)
                .unwrap()
                .attr("w:name"),
            Some("parent")
        );
        assert_eq!(
            paragraph.child_ns("bookmarkEnd", W).unwrap().attr("w:id"),
            Some("1")
        );
        let link = paragraph.child_ns("hyperlink", W).unwrap();
        assert_eq!(link.attr("w:anchor"), Some("target"));
        assert_eq!(docx::paragraph_text(link), "東");
        let style = docx::style(link, "東");
        assert!(style.bold && style.italic);
        assert_eq!(style.size, 18.);
    }

    #[test]
    fn ruby_on_emoji_and_decomposed_kana_survives_replacement_and_reopen() {
        let mut doc = Document::new(Kind::Document);
        let base = "👩‍💻か\u{3099}";
        doc.set_text(&format!("前{base}後"));
        let start = "前".len();
        assert!(edit_ruby_reading(&mut doc, start..start + "👩".len(), Some("よみ")).is_err());
        assert!(edit_ruby_reading(&mut doc, start..start + base.len(), Some("よみ")).unwrap());
        let replacement = "👨‍👩‍👧‍👦は\u{309a}";
        assert!(
            edit_ruby(
                &mut doc,
                start..start + base.len(),
                Some("かぞく"),
                Some(replacement)
            )
            .unwrap()
        );
        let mut reopened = docx::read(docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), format!("前{replacement}後"));
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        let text: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("かぞく"), "{text}");
        assert!(edit_ruby_reading(&mut reopened, start..start + replacement.len(), None).unwrap());
        assert_eq!(reopened.text(), format!("前{replacement}後"));
    }

    #[test]
    fn ruby_replacement_cannot_join_adjacent_grapheme() {
        let mut doc = Document::new(Kind::Document);
        doc.set_text("か東京");
        let range = "か".len().."か東京".len();
        assert!(edit_ruby_reading(&mut doc, range.clone(), Some("とうきょう")).unwrap());
        let before = doc.word_document_xml.clone();
        assert!(edit_ruby(&mut doc, range.clone(), Some("きょう"), Some("\u{3099}京")).is_err());
        assert_eq!(doc.word_document_xml, before);
        assert_eq!(doc.text(), "か東京");
        assert!(edit_ruby(&mut doc, range, Some("きょう"), Some("京")).unwrap());
    }

    #[test]
    fn ruby_rejects_line_breaks_and_invalid_xml_before_editing() {
        let mut doc = Document::new(Kind::Document);
        doc.set_text("東京");
        let range = 0.."東京".len();
        for invalid in [
            "とう\tきょう",
            "とう\u{2028}きょう",
            "とう\u{2029}きょう",
            "とう\u{ffff}きょう",
            "とう\u{fffe}きょう",
        ] {
            assert!(edit_ruby_reading(&mut doc, range.clone(), Some(invalid)).is_err());
            assert!(doc.word_document_xml.is_none());
        }
        assert!(edit_ruby_reading(&mut doc, range.clone(), Some("とうきょう")).unwrap());
        let before = doc.word_document_xml.clone();
        for invalid in ["東\u{2028}京", "東\u{2029}京", "東\u{ffff}"] {
            assert!(edit_ruby(&mut doc, range.clone(), Some("ひがし"), Some(invalid)).is_err());
            assert_eq!(doc.word_document_xml, before);
        }
        let reopened = docx::read(docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "東京");
        assert_eq!(
            docx::body_ruby_readings(&reopened).unwrap()[0].reading,
            "とうきょう"
        );
    }

    #[test]
    fn changing_reading_preserves_run_properties_and_rejects_partial_updates() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:ruby><w:rubyPr><w:hps w:val="6pt"/></w:rubyPr><w:rt><w:r><w:rPr><w:b/><w:sz w:val="6pt"/></w:rPr><w:t>とう</w:t></w:r><w:hyperlink w:anchor="reading"><w:r><w:rPr><w:i/></w:rPr><w:t>きょう</w:t></w:r></w:hyperlink></w:rt><w:rubyBase><w:r><w:t>東京</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        assert!(!edit_ruby_size(&mut doc, 0.."東京".len(), "とうきょう", Some(12)).unwrap());
        assert!(edit_ruby_reading(&mut doc, 0.."東京".len(), Some("ひがしきょう")).unwrap());
        let saved = docx::write(&doc).unwrap();
        let root = saved.get("word/document.xml").unwrap();
        let mut ruby = ["body", "p", "r", "ruby"]
            .into_iter()
            .fold(&root, |node, tag| node.child_ns(tag, W).unwrap())
            .clone();
        let ruby_properties = ruby.child_ns("rubyPr", W).unwrap();
        assert_eq!(
            ruby_properties.child_ns("hps", W).unwrap().attr("w:val"),
            Some("6pt")
        );
        let runs: Vec<_> = ruby.child_ns("rt", W).unwrap().elements().collect();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[1].attr("w:anchor"), Some("reading"));
        let linked = runs[1].child_ns("r", W).unwrap();
        for (run, text, property) in [(runs[0], "ひがし", "b"), (linked, "きょう", "i")] {
            assert_eq!(docx::paragraph_text(run), text);
            assert!(
                run.child_ns("rPr", W)
                    .unwrap()
                    .child_ns(property, W)
                    .is_some()
            );
        }
        let before = ruby.bytes();
        assert!(update_ruby_text(&mut ruby, "とうきょう", Some("東\n京")).is_err());
        assert_eq!(ruby.bytes(), before);
        assert!(update_ruby_text(&mut ruby, "むらさきいろ", None).unwrap());
        let reading = ruby.child_ns("rt", W).unwrap();
        assert_eq!(
            docx::paragraph_text(reading.child_ns("r", W).unwrap()),
            "むらさ"
        );
        let linked = reading.child_ns("hyperlink", W).unwrap();
        assert_eq!(linked.attr("w:anchor"), Some("reading"));
        assert_eq!(docx::paragraph_text(linked), "きいろ");
        assert!(update_ruby_text(&mut ruby, "あいうえおかきく", None).unwrap());
        let reading = ruby.child_ns("rt", W).unwrap();
        assert_eq!(
            docx::paragraph_text(reading.child_ns("r", W).unwrap()),
            "あいうえ"
        );
        assert_eq!(
            docx::paragraph_text(reading.child_ns("hyperlink", W).unwrap()),
            "おかきく"
        );
        assert!(edit_ruby_reading(&mut doc, 0.."東京".len(), Some("あいうえおかきく")).unwrap());
        let reopened = docx::read(docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "東京");
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        let reading = |weight| {
            pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph)
                        if glyph.weight == weight
                            && glyph
                                .unicode
                                .chars()
                                .all(|c| ('\u{3040}'..='\u{309f}').contains(&c)) =>
                    {
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect::<String>()
        };
        assert_eq!(reading(cosmic_text::Weight::BOLD), "あいうえ");
        assert_eq!(reading(cosmic_text::Weight::NORMAL), "おかきく");
        assert!(update_ruby_text(&mut ruby, "ん", None).unwrap());
        let reading = ruby.child_ns("rt", W).unwrap();
        assert_eq!(
            docx::paragraph_text(reading.child_ns("r", W).unwrap()),
            "ん"
        );
        assert_eq!(docx::paragraph_text(reading), "ん");
    }

    #[test]
    fn ruby_formatting_uses_the_effective_base_font_size() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:ruby><w:rubyPr><w:hpsBaseText w:val="36"/></w:rubyPr><w:rt><w:r><w:t>とう</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>東</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        assert!(edit(&mut doc, 0.."東".len(), |style| style.size += 2.).unwrap());
        let reopened = docx::read(docx::write(&doc).unwrap()).unwrap();
        let Content::Text(paragraphs) = &reopened.content else {
            unreachable!()
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        assert_eq!(spans[0][0].style.size, 20.);
        assert_eq!(spans[0][0].ruby.as_ref().unwrap().reading, "とう");
    }

    #[test]
    fn ruby_across_runs_preserves_mixed_formatting_after_reopen() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/styles.xml".into(), format!(
            r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="32"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#
        ).into_bytes());
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:rPr><w:sz w:val="48"/></w:rPr><w:t>前東</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>京後</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        let selection = "前".len().."前東京".len();
        assert!(edit_ruby_reading(&mut doc, selection.clone(), Some("とうきょう")).unwrap());
        let mut doc = docx::read(docx::write(&doc).unwrap()).unwrap();
        assert_eq!(doc.text(), "前東京後");
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let spans = super::super::word_runs::read(&doc, paragraphs).unwrap();
        assert_eq!(spans[0][1].ruby.as_ref().unwrap().reading, "とうきょう");
        assert_eq!(spans[0][1].ruby.as_ref().unwrap().size, Some(7.5));
        assert_eq!((spans[0][1].style.size, spans[0][2].style.size), (24., 16.));
        assert!(!spans[0][1].style.bold && spans[0][2].style.bold);
        assert!(edit_ruby(&mut doc, selection, Some("おおさか"), Some("大阪")).unwrap());
        let mut doc = docx::read(docx::write(&doc).unwrap()).unwrap();
        assert_eq!(doc.text(), "前大阪後");
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let spans = super::super::word_runs::read(&doc, paragraphs).unwrap();
        assert_eq!(spans[0][1].ruby.as_ref().unwrap().reading, "おおさか");
        assert_eq!(spans[0][1].ruby.as_ref().unwrap().size, Some(7.5));
        assert_eq!((spans[0][1].style.size, spans[0][2].style.size), (24., 16.));
        assert!(!spans[0][1].style.bold && spans[0][2].style.bold);
        assert!(edit_ruby_reading(&mut doc, "前".len().."前大阪".len(), None).unwrap());
        assert_eq!(
            docx::read(docx::write(&doc).unwrap()).unwrap().text(),
            "前大阪後"
        );
    }
    #[test]
    fn new_ruby_uses_cell_direction_and_keeps_it_on_reading_edits() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body>
              <w:tbl><w:tblGrid><w:gridCol w:w="1800"/><w:gridCol w:w="1800"/></w:tblGrid><w:tr>
                <w:tc><w:tcPr><w:textDirection w:val="tbRl"/></w:tcPr><w:p><w:r><w:t>山</w:t></w:r></w:p></w:tc>
                <w:tc><w:tcPr><w:textDirection w:val="lrTb"/></w:tcPr><w:p><w:r><w:t>川</w:t></w:r></w:p></w:tc>
              </w:tr></w:tbl>
              <w:sectPr><w:textDirection w:val="tbRl"/></w:sectPr>
            </w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        for (base, reading) in [("山", "やま"), ("川", "かわ"), ("山", "さん")] {
            let start = doc.text().find(base).unwrap();
            assert!(edit_ruby_reading(&mut doc, start..start + base.len(), Some(reading)).unwrap());
            doc = docx::read(docx::write(&doc).unwrap()).unwrap();
        }
        let root = super::super::word_document(&doc).unwrap().unwrap();
        let mut paragraphs = Vec::new();
        docx::body_paragraphs(root.child_ns("body", W).unwrap(), &mut paragraphs);
        for (paragraph, alignment, reading) in [
            (paragraphs[0], "rightVertical", "さん"),
            (paragraphs[1], "center", "かわ"),
        ] {
            let ruby = paragraph
                .child_ns("r", W)
                .unwrap()
                .child_ns("ruby", W)
                .unwrap();
            let align = ruby
                .child_ns("rubyPr", W)
                .unwrap()
                .child_ns("rubyAlign", W)
                .unwrap();
            assert_eq!(align.attr("w:val"), Some(alignment));
            assert_eq!(
                docx::paragraph_text(ruby.child_ns("rt", W).unwrap()),
                reading
            );
        }
    }

    #[test]
    fn adds_ruby_across_runs_in_an_inline_content_control() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>前</w:t></w:r><w:sdt><w:sdtPr><w:tag w:val="place"/></w:sdtPr><w:sdtContent><w:r><w:t>東</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>京</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t>後</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        let selection = "前".len().."前東京".len();
        assert!(edit_ruby_reading(&mut doc, selection, Some("とうきょう")).unwrap());

        let saved = docx::write(&doc).unwrap();
        let xml = String::from_utf8_lossy(&saved.parts["word/document.xml"]);
        assert!(xml.contains(r#"w:val="place""#));
        assert!(xml.contains("<w:sdtContent><w:r><w:ruby>"));
        let reopened = docx::read(saved).unwrap();
        assert_eq!(reopened.text(), "前東京後");
        let Content::Text(paragraphs) = &reopened.content else {
            panic!("expected Word paragraphs");
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        let ruby = spans[0].iter().find_map(|span| span.ruby.as_ref()).unwrap();
        assert_eq!(ruby.reading, "とうきょう");
        assert!(
            spans[0].iter().any(|span| {
                &paragraphs[0].text[span.range.clone()] == "京" && span.style.bold
            })
        );
    }

    #[test]
    fn creates_ruby_on_selected_substring_and_round_trips() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>前東</w:t><w:t>京後</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        let selection = "前".len().."前東京".len();
        assert!(edit_ruby_reading(&mut doc, selection.clone(), Some("とうきょう")).unwrap());
        let mut legacy = doc.clone();
        let path = std::env::temp_dir().join(format!("wxele-ruby-{}.doc", std::process::id()));
        assert!(!path.exists());
        crate::formats::save(&mut legacy, &path).unwrap();
        let reopened = crate::formats::open(&path).unwrap();
        assert_eq!(
            docx::body_ruby_readings(&reopened).unwrap(),
            docx::body_ruby_readings(&doc).unwrap()
        );
        std::fs::remove_file(&path).unwrap();
        let mut header = Document::new(Kind::Document);
        header.word_parts.insert(
            "word/_rels/document.xml.rels".into(),
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="header" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="custom/header.xml"/></Relationships>"#.to_vec(),
        );
        header.word_parts.insert("word/custom/header.xml".into(), format!(
            r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:ruby><w:rt/><w:rubyBase/></w:ruby></w:r></w:p></w:hdr>"#
        ).into_bytes());
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        std::io::Write::write_all(&mut file, b"existing DOC").unwrap();
        drop(file);
        let result = crate::formats::save(&mut header, &path);
        let contents = std::fs::read(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(result.unwrap_err().contains("ルビを保持するには DOCX"));
        assert_eq!(contents.unwrap(), b"existing DOC");
        let mut removed = doc.clone();
        assert!(edit_ruby_reading(&mut removed, selection, None).unwrap());
        let removed = docx::write(&removed).unwrap();
        assert!(!String::from_utf8_lossy(&removed.parts["word/document.xml"]).contains("<w:ruby"));
        assert_eq!(docx::read(removed).unwrap().text(), "前東京後");
        let package = docx::write(&doc).unwrap();
        let reopened = docx::read(package).unwrap();
        assert_eq!(reopened.text(), "前東京後");
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == "と"))
        );
    }
    fn document(text: &str) -> Document {
        let mut d = Document::new(Kind::Document);
        d.set_text(text);
        d
    }
    fn glyphs(d: &Document) -> Vec<crate::layout::Glyph> {
        layout::pages(d, &mut TextEngine::default())
            .unwrap()
            .into_iter()
            .flat_map(|p| p.draws)
            .filter_map(|draw| {
                if let Draw::Glyph(g) = draw {
                    Some(g)
                } else {
                    None
                }
            })
            .collect()
    }
    #[test]
    fn character_grid_changes_only_selected_graphemes_and_survives_save() {
        let mut d = document("甲👩‍💻漢字");
        let selected = "甲".len().."甲👩‍💻漢".len();
        assert!(edit_character_grid(&mut d, selected.clone(), false).unwrap());
        assert!(!edit_character_grid(&mut d, selected.clone(), false).unwrap());
        let package = docx::write(&d).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let mut paragraphs = Vec::new();
        docx::body_paragraphs(&root, &mut paragraphs);
        let runs: Vec<_> = paragraphs[0]
            .elements()
            .filter(|run| run.local() == "r")
            .map(|run| {
                (
                    docx::paragraph_text(run),
                    run.child_ns("rPr", W)
                        .and_then(|props| props.child_ns("snapToGrid", W))
                        .map(super::super::docx_styles::on),
                )
            })
            .collect();
        assert_eq!(
            runs,
            [
                ("甲".into(), None),
                ("👩‍💻漢".into(), Some(false)),
                ("字".into(), None)
            ]
        );
        assert!(edit_character_grid(&mut d, selected.clone(), true).unwrap());
        assert!(!edit_character_grid(&mut d, selected, true).unwrap());
        assert_eq!(d.text(), "甲👩‍💻漢字");
    }
    #[test]
    fn horizontal_in_vertical_keeps_fixed_width_runs_and_rejects_conflicting_selection() {
        let mut d = document("前42");
        d.word_document_xml = Some(Arc::new(format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>前</w:t></w:r>
            <w:r><w:rPr><w:rStyle w:val="Fixed"/><w:eastAsianLayout w:vert="1"/></w:rPr><w:t>42</w:t></w:r>
            </w:p></w:body></w:document>"#
        )));
        let mut package = word_headers::source(&d).unwrap();
        package.parts.insert(
            "word/styles.xml".into(),
            format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Fixed"><w:rPr><w:fitText w:val="400"/></w:rPr></w:style></w:styles>"#).into_bytes(),
        );
        let mut d = docx::read(package).unwrap();
        let before = docx::write(&d).unwrap().parts["word/document.xml"].clone();
        let error = edit_run_formats(
            &mut d,
            0.."前42".len(),
            vec![Format::HorizontalInVertical(true)],
        )
        .unwrap_err();
        assert!(error.contains("文字幅が固定"));
        assert_eq!(docx::write(&d).unwrap().parts["word/document.xml"], before);
        assert!(
            edit_run_formats(
                &mut d,
                "前".len().."前42".len(),
                vec![Format::HorizontalInVertical(false)],
            )
            .unwrap()
        );
        let saved = docx::write(&d).unwrap();
        let xml = std::str::from_utf8(&saved.parts["word/document.xml"]).unwrap();
        assert!(xml.contains(r#"w:vert="0""#));
        assert!(xml.contains(r#"w:val="Fixed""#));
    }

    #[test]
    fn underline_color_preserves_style_and_only_changes_selected_graphemes() {
        let mut d = document("甲👩‍💻乙丙");
        d.word_document_xml = Some(Arc::new(format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:rPr><w:u w:val="double" w:themeColor="accent1"/></w:rPr><w:t>甲👩‍💻</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Emphasis"/></w:rPr><w:t>乙</w:t></w:r><w:r><w:t>丙</w:t></w:r></w:p></w:body></w:document>"#
        )));
        let mut package = word_headers::source(&d).unwrap();
        package.parts.insert(
            "word/styles.xml".into(),
            format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Emphasis"><w:rPr><w:u w:val="wave"/></w:rPr></w:style></w:styles>"#).into_bytes(),
        );
        d = docx::read(package).unwrap();
        assert!(
            edit_run_formats(
                &mut d,
                "甲".len().."甲👩‍💻乙丙".len(),
                vec![Format::VisibleUnderlineColor([190, 25, 40])],
            )
            .unwrap()
        );
        let root = docx::write(&d).unwrap().get("word/document.xml").unwrap();
        let mut paragraphs = Vec::new();
        docx::body_paragraphs(&root, &mut paragraphs);
        let runs = paragraphs[0].elements().filter(|run| run.local() == "r");
        let actual: Vec<_> = runs
            .map(|run| {
                let underline = run.child_ns("rPr", W).unwrap().child_ns("u", W).unwrap();
                (
                    docx::paragraph_text(run),
                    underline.attr("w:val"),
                    underline.attr("w:color"),
                    underline.attr("w:themeColor"),
                )
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("甲".into(), Some("double"), None, Some("accent1")),
                ("👩‍💻".into(), Some("double"), Some("BE1928"), None),
                ("乙".into(), Some("wave"), Some("BE1928"), None),
                ("丙".into(), Some("single"), Some("BE1928"), None),
            ]
        );
    }
    #[test]
    fn first_run_format_does_not_spread_on_repeated_save() {
        let mut d = document("日本 同じ 日本");
        assert!(edit(&mut d, 0.."日本".len(), |s| s.bold = !s.bold).unwrap());
        let end = d.text().len();
        assert!(edit(&mut d, end - "日本".len()..end, |s| s.italic = !s.italic).unwrap());
        for i in 0..3 {
            let g = glyphs(&d);
            let japanese: Vec<_> = g.iter().filter(|g| g.unicode == "日").collect();
            assert_eq!(japanese.len(), 2);
            assert!(japanese[0].weight.0 >= 600);
            assert!(japanese[1].weight.0 < 600);
            let root = super::super::word_document(&d).unwrap().unwrap();
            let mut ps = Vec::new();
            docx::body_paragraphs(&root, &mut ps);
            assert!(
                docx::style(
                    &Styles::read(&word_headers::source(&d).unwrap())
                        .unwrap()
                        .resolve(ps[0])
                        .unwrap(),
                    &d.text()
                )
                .bold
            );
            let path = std::env::temp_dir()
                .join(format!("wxele-selected-{}-{i}.docx", std::process::id()));
            super::super::save(&mut d, &path).unwrap();
            d = super::super::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!(d.text(), "日本 同じ 日本");
        }
    }
    #[test]
    fn uniform_assignment_reaches_later_runs_even_if_first_already_matches() {
        let mut d = document("ABC");
        edit(&mut d, 1..2, |s| s.size = 24.).unwrap();
        let original = if let Content::Text(ps) = &d.content {
            ps[0].style.size
        } else {
            panic!()
        };
        edit(&mut d, 0..3, |s| s.size = original).unwrap();
        assert!(glyphs(&d).iter().all(|g| g.size == original));
        edit(&mut d, 1..2, |s| s.bold = true).unwrap();
        edit(&mut d, 0..3, |s| s.bold = !s.bold).unwrap();
        assert!(glyphs(&d).iter().all(|g| g.weight.0 >= 600));
    }
    #[test]
    fn tabs_hyperlinks_and_paragraphs_keep_structure_and_foreign_metadata() {
        let mut d = document("A\tB\nC");
        d.word_document_xml = Some(Arc::new(format!(
            r#"<w:document xmlns:w="{W}" xmlns:x="urn:retained"><w:body><w:p><w:hyperlink x:id="link"><w:r x:keep="run"><w:rPr><x:keep/></w:rPr><w:t>A</w:t><w:tab/><w:t>B</w:t></w:r></w:hyperlink></w:p><w:p><w:r><w:t>C</w:t></w:r></w:p></w:body></w:document>"#
        )));
        edit(&mut d, 1..5, |s| {
            s.bold = true;
            s.color = [12, 34, 56]
        })
        .unwrap();
        assert_eq!(d.text(), "A\tB\nC");
        let xml = d.word_document_xml.as_ref().unwrap();
        assert!(xml.contains("x:id=\"link\""));
        assert!(xml.contains("x:keep=\"run\""));
        assert!(xml.contains("<x:keep"));
        assert!(xml.contains("<w:tab"));
        let g = glyphs(&d);
        assert!(g.iter().find(|g| g.unicode == "A").unwrap().weight.0 < 600);
        for token in ["B", "C"] {
            let glyph = g.iter().find(|g| g.unicode == token).unwrap();
            assert!(glyph.weight.0 >= 600);
            assert_eq!(glyph.color, [12, 34, 56]);
        }
    }
    #[test]
    fn invalid_clusters_read_only_and_unsupported_runs_are_atomic() {
        let mut d = document("e\u{301}🦀");
        assert!(edit(&mut d, 0..1, |s| s.bold = true).is_err());
        assert!(d.word_document_xml.is_none());
        assert!(edit(&mut d, 0..2, |s| s.bold = true).is_err());
        d.read_only = true;
        let end = d.text().len();
        assert!(edit(&mut d, 0..end, |s| s.bold = true).is_err());
        d.read_only = false;
        d = document("AB");
        d.word_document_xml = Some(Arc::new(format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>A</w:t></w:r><w:r><w:drawing/><w:t>B</w:t></w:r></w:p></w:body></w:document>"#
        )));
        let original = d.word_document_xml.clone();
        assert!(edit(&mut d, 0..2, |s| s.bold = true).is_err());
        assert_eq!(d.word_document_xml, original);
        assert_eq!(d.text(), "AB");
    }
}
