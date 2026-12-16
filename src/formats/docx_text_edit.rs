//! Preserve run properties and wrapper metadata around a contiguous text edit.
mod structure;
use super::{Element, Node};
use crate::text_search::Search;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

struct Replacements<'a> {
    ranges: Vec<Vec<Range<usize>>>,
    value: &'a str,
}
pub(crate) fn source_paragraph_count(doc: &crate::model::Document) -> crate::Result<Option<usize>> {
    super::word_document(doc).map(|root| {
        root.map(|root| {
            let mut source = Vec::new();
            super::docx::body_paragraphs(&root, &mut source);
            source.len()
        })
    })
}

/// Advance the source overlay after each editor operation so separate edits
/// stay separate without an intervening save. Structural edits use the writer.
#[cfg(test)]
pub(crate) fn synchronize(
    doc: &mut crate::model::Document,
    previous: &[crate::model::Paragraph],
) -> bool {
    synchronize_edit(doc, previous, None)
}
/// Validate a rectangular edit against the current document, including
/// unsaved typing, before committing any change to the table.
pub(crate) fn synchronize_table_cells(
    original: &crate::model::Document,
    staged: &mut crate::model::Document,
    ruby: &std::collections::BTreeMap<usize, Vec<crate::model::PhoneticRun>>,
) -> crate::Result<()> {
    use crate::model::Content;
    let (Content::Text(old), Content::Text(new)) = (&original.content, &staged.content) else {
        return Err("文書の表を選択してください".into());
    };
    let root = super::docx::write(original)?.get("word/document.xml")?;
    let mut source = Vec::new();
    super::docx::body_paragraphs(root.child_ns("body", W).ok_or("文書の本文がありません")?, &mut source);
    if source.len() != old.len() || new.len() != old.len() {
        return Err("表の段落構成が変更されています".into());
    }
    let mut ranges = vec![Vec::new(); old.len()];
    for (i, ((before, after), node)) in old.iter().zip(new).zip(source.iter()).enumerate() {
        if before.text == after.text && !ruby.contains_key(&i) {
            continue;
        }
        // Empty cells often have no text runs at all. Allow ordinary empty
        // paragraphs, but never synthesize text inside a field or drawing.
        let safe = if before.text.is_empty() {
            node.elements().all(|e| e.namespace_uri() == Some(W) && match e.local() {
                "pPr" => true,
                "r" => e.elements().all(|child| child.namespace_uri() == Some(W)
                    && matches!(child.local(), "rPr" | "t")),
                _ => false,
            })
        } else {
            editable_text(node, &before.text, false)
        };
        if !safe {
            return Err("セルの書式やフィールドを保持できないため貼り付けを中止しました".into());
        }
        ranges[i].push(0..before.text.len());
    }
    if !fields_allow_replacement(&source, old, &ranges) {
        return Err("フィールドを含む範囲には貼り付けできません".into());
    }
    // The regular writer can create the first run in a blank cell and
    // preserve the existing paragraph and cell properties.
    let mut package = super::docx::write(staged)?;
    let mut root = package.get("word/document.xml")?;
    if !ruby.is_empty() {
        use super::word_selection::{RubyReading, patch_ruby_reading, valid_ruby_text};
        let styles = super::docx_styles::Styles::read(&package)?;
        let body = root.child_ns_mut("body", W).ok_or("文書の本文がありません")?;
        let mut index = 0;
        super::docx::visit_body_paragraphs_mut(body, &mut |p| {
            let i = index;
            index += 1;
            let Some(runs) = ruby.get(&i) else { return Ok(()) };
            let paragraph = new.get(i).ok_or("表の段落構成が変更されています")?;
            let mut offsets = std::collections::BTreeMap::new();
            let mut units = 0;
            for (byte, ch) in paragraph.text.char_indices() {
                offsets.insert(units, byte);
                units += ch.len_utf16();
            }
            offsets.insert(units, paragraph.text.len());
            clear_matching_ruby(p, &|_| true, &mut 0, Some(&styles));
            for run in runs {
                let error = "表のルビを保持できないため貼り付けを中止しました";
                let range = *offsets.get(&run.start).ok_or(error)?..*offsets.get(&run.end).ok_or(error)?;
                if !valid_ruby_text(&run.text) || !paragraph.text.get(range.clone()).is_some_and(valid_ruby_text) {
                    return Err(error.into());
                }
                let reading = RubyReading {
                    text: &run.text, size: None, raise_half_points: 0, font: None,
                    alignment: "center", base_sizes: &[], format_only: false,
                };
                patch_ruby_reading(p, &range, Some(reading),
                    (paragraph.style.size * 2.).round() as u16, &mut 0, None, Some(&styles))?
                    .ok_or(error)?;
            }
            Ok(())
        })?;
        package.put("word/document.xml", &root);
    }
    let mut written = Vec::new();
    super::docx::body_paragraphs(root.child_ns("body", W).ok_or("文書の本文がありません")?, &mut written);
    if written.len() != new.len()
        || written.iter().zip(new).any(|(p, model)| super::docx::paragraph_text(p) != model.text)
    {
        return Err("表の内容を保存できないため貼り付けを中止しました".into());
    }
    let bytes = package.parts.get("word/document.xml").ok_or("文書の本文がありません")?;
    staged.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(bytes.clone()).map_err(|e| e.to_string())?,
    ));
    Ok(())
}

pub(crate) fn synchronize_edit(
    doc: &mut crate::model::Document,
    previous: &[crate::model::Paragraph],
    edit: Option<std::ops::Range<usize>>,
) -> bool {
    synchronize_changes(doc, previous, edit, None)
}

pub(crate) fn crosses_paragraph_boundary(
    paragraphs: &[crate::model::Paragraph],
    edit: &Range<usize>,
) -> bool {
    let mut offset = 0;
    paragraphs
        .iter()
        .take(paragraphs.len().saturating_sub(1))
        .any(|p| {
            offset += p.text.len();
            let crosses = edit.contains(&offset);
            offset += 1;
            crosses
        })
}

pub(crate) fn replace_all(
    doc: &mut crate::model::Document,
    search: &Search<'_>,
    replacement: &str,
) -> crate::Result<usize> {
    replace_matches(doc, search, replacement, None)
}

pub(crate) fn replace_selected(
    doc: &mut crate::model::Document,
    search: &Search<'_>,
    replacement: &str,
    selection: Range<usize>,
) -> crate::Result<usize> {
    replace_matches(doc, search, replacement, Some(selection))
}

fn replace_matches(
    doc: &mut crate::model::Document,
    search: &Search<'_>,
    replacement: &str,
    selection: Option<Range<usize>>,
) -> crate::Result<usize> {
    use crate::model::Content;
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if replacement.contains('\r') {
        return Err("段落内改行には LF を指定してください".into());
    }
    let Content::Text(previous) = &doc.content else {
        return Ok(0);
    };
    let mut offset = 0;
    let mut ranges = Vec::with_capacity(previous.len());
    for paragraph in previous {
        let text = &paragraph.text;
        let end = offset + text.len();
        let mut matches = Vec::new();
        if selection
            .as_ref()
            .is_none_or(|range| range.start >= offset && range.end <= end)
        {
            matches = search.ranges(text);
            matches.retain(|range| {
                selection
                    .as_ref()
                    .is_none_or(|selected| *selected == (offset + range.start..offset + range.end))
                    && &text[range.clone()] != replacement
            });
        }
        ranges.push(matches);
        offset = end + 1;
    }
    let count = ranges.iter().map(Vec::len).sum();
    if count == 0 {
        return Ok(0);
    }
    let mut staged = doc.clone();
    if let Content::Text(paragraphs) = &mut staged.content {
        for (paragraph, ranges) in paragraphs.iter_mut().zip(&ranges) {
            if ranges.is_empty() {
                continue;
            }
            let mut text = String::with_capacity(paragraph.text.len());
            let mut start = 0;
            for range in ranges {
                text.push_str(&paragraph.text[start..range.start]);
                text.push_str(replacement);
                start = range.end;
            }
            text.push_str(&paragraph.text[start..]);
            paragraph.text = text;
        }
    }
    let replacements = Replacements {
        ranges,
        value: replacement,
    };
    if super::word_document(doc)?.is_some()
        && !synchronize_changes(&mut staged, previous, None, Some(&replacements))
    {
        return Err("この段落構造では、元の書式を保った置換に対応していません".into());
    }
    staged.dirty = true;
    *doc = staged;
    Ok(count)
}

fn synchronize_changes(
    doc: &mut crate::model::Document,
    previous: &[crate::model::Paragraph],
    edit: Option<std::ops::Range<usize>>,
    replace: Option<&Replacements<'_>>,
) -> bool {
    use crate::model::Content;
    let Content::Text(current) = &doc.content else {
        return false;
    };
    if let Some(edit) = &edit
        && crosses_paragraph_boundary(previous, edit)
    {
        return structure::replace_across(doc, previous, edit.clone());
    }
    if current.len() != previous.len() {
        return edit.is_some_and(|edit| structure::split(doc, previous, edit));
    }
    let Ok(Some(mut root)) = super::word_document(doc) else {
        return false;
    };
    let Some(body) = root.child_ns_mut("body", W) else {
        return false;
    };
    let mut source = Vec::new();
    super::docx::body_paragraphs(body, &mut source);
    if source.len() != previous.len()
        || source
            .iter()
            .zip(previous)
            .any(|(p, old)| super::docx::paragraph_text(p) != old.text)
    {
        return false;
    }
    if let Some(replace) = replace
        && !fields_allow_replacement(&source, previous, &replace.ranges)
    {
        return false;
    }
    let Ok(package) = super::word_headers::source(doc) else {
        return false;
    };
    let Ok(styles) = super::docx_styles::Styles::read(&package) else {
        return false;
    };
    let old_styles = source
        .iter()
        .map(|p| {
            styles
                .resolve(p)
                .map(|effective| super::docx::style(&effective, &super::docx::paragraph_text(p)))
        })
        .collect::<crate::Result<Vec<_>>>();
    let Ok(old_styles) = old_styles else {
        return false;
    };
    fn update(
        e: &mut Element,
        (old, new): (&[crate::model::Paragraph], &[crate::model::Paragraph]),
        index: &mut usize,
        offset: &mut usize,
        edit: &Option<std::ops::Range<usize>>,
        replace: Option<&Replacements<'_>>,
        styles: &super::docx_styles::Styles,
    ) -> bool {
        if e.namespace_uri() == Some(W) && e.local() == "p" {
            let i = *index;
            *index += 1;
            let local = edit.as_ref().map(|range| {
                range.start.saturating_sub(*offset).min(old[i].text.len())
                    ..range.end.saturating_sub(*offset).min(old[i].text.len())
            });
            *offset += old[i].text.len() + 1;
            if old[i].text == new[i].text {
                return true;
            }
            if let Some(replace) = replace {
                return patch_matches(
                    e,
                    &old[i].text,
                    &new[i].text,
                    &replace.ranges[i],
                    replace.value,
                    Some(styles),
                );
            }
            return patch_at(e, &old[i].text, &new[i].text, local, Some(styles));
        }
        e.elements_mut()
            .all(|child| update(child, (old, new), index, offset, edit, replace, styles))
    }
    if !update(
        body,
        (previous, current),
        &mut 0,
        &mut 0,
        &edit,
        replace,
        &styles,
    ) {
        return false;
    }
    let mut source = Vec::new();
    super::docx::body_paragraphs(body, &mut source);
    let new_styles = source
        .iter()
        .map(|p| {
            styles
                .resolve(p)
                .map(|effective| super::docx::style(&effective, &super::docx::paragraph_text(p)))
        })
        .collect::<crate::Result<Vec<_>>>();
    let Ok(new_styles) = new_styles else {
        return false;
    };
    let Ok(xml) = String::from_utf8(root.bytes()) else {
        return false;
    };
    doc.word_document_xml = Some(std::sync::Arc::new(xml));
    if let Content::Text(paragraphs) = &mut doc.content {
        for ((paragraph, old), new) in paragraphs.iter_mut().zip(old_styles).zip(new_styles) {
            remap_style(&mut paragraph.style, &old, new);
        }
    }
    true
}
fn remap_style(
    style: &mut crate::model::Style,
    old: &crate::model::Style,
    new: crate::model::Style,
) {
    if style.font == old.font {
        style.font = new.font;
    }
    if style.size == old.size {
        style.size = new.size;
    }
    if style.bold == old.bold {
        style.bold = new.bold;
    }
    if style.italic == old.italic {
        style.italic = new.italic;
    }
    if style.underline == old.underline {
        style.underline = new.underline;
    }
    if style.strike == old.strike {
        style.strike = new.strike;
    }
    if style.color == old.color {
        style.color = new.color;
    }
}

pub(super) fn patch(paragraph: &mut Element, old: &str, new: &str) -> bool {
    patch_at(paragraph, old, new, None, None)
}

pub(super) fn patch_ruby(paragraph: &mut Element, old: &str, new: &str) -> bool {
    let boundaries = |text: &str| {
        text.grapheme_indices(true)
            .map(|(offset, _)| offset)
            .chain(std::iter::once(text.len()))
            .collect::<Vec<_>>()
    };
    let before = boundaries(old);
    let after = boundaries(new);
    if !editable_text(paragraph, old, false) {
        return patch(paragraph, old, new);
    }
    let old_clusters = before.len() - 1;
    let new_clusters = after.len() - 1;
    let prefix = old
        .graphemes(true)
        .zip(new.graphemes(true))
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = old[before[prefix]..]
        .graphemes(true)
        .rev()
        .zip(new[after[prefix]..].graphemes(true).rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = old_clusters - suffix;
    let new_end = new_clusters - suffix;
    if prefix == old_end || new_clusters == 0 {
        return patch(paragraph, old, new);
    }
    // Preserve unchanged edges and distribute changed graphemes across the original runs.
    let mapped = |index| {
        if index <= prefix {
            index
        } else if index >= old_end {
            new_end + index - old_end
        } else {
            prefix
                + ((index - prefix) as u64 * (new_end - prefix) as u64)
                    .div_ceil((old_end - prefix) as u64) as usize
        }
    };
    // If a grapheme crosses a run boundary, use the ordinary contiguous edit instead.
    let mut staged = paragraph.clone();
    let mut complete = true;
    visit_replacement_tokens(&mut staged, &mut 0, None, &mut |text, start| match (
        before.binary_search(&start),
        before.binary_search(&(start + text.len())),
    ) {
        (Ok(first), Ok(last)) => new[after[mapped(first)]..after[mapped(last)]].to_owned(),
        _ => {
            complete = false;
            text.to_owned()
        }
    });
    if complete && super::docx::paragraph_text(&staged) == new {
        *paragraph = staged;
        true
    } else {
        patch(paragraph, old, new)
    }
}
fn patch_at(
    paragraph: &mut Element,
    old: &str,
    new: &str,
    edit: Option<std::ops::Range<usize>>,
    styles: Option<&super::docx_styles::Styles>,
) -> bool {
    if !editable_text(paragraph, old, false) {
        return false;
    }
    if let Some(range) = &edit
        && (range.start > range.end
            || range.end > old.len()
            || !old.is_char_boundary(range.start)
            || !old.is_char_boundary(range.end)
            || new.len() < old.len() - range.len()
            || !new.starts_with(&old[..range.start])
            || !new.ends_with(&old[range.end..]))
    {
        return false;
    }
    let prefix: usize = edit.as_ref().map(|range| range.start).unwrap_or_else(|| {
        old.graphemes(true)
            .zip(new.graphemes(true))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len())
            .sum()
    });
    let suffix: usize = edit
        .as_ref()
        .map(|range| old.len() - range.end)
        .unwrap_or_else(|| {
            old[prefix..]
                .graphemes(true)
                .rev()
                .zip(new[prefix..].graphemes(true).rev())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len())
                .sum()
        });
    let end = old.len() - suffix;
    let replacement = &new[prefix..new.len() - suffix];
    if replacement.contains(['\n', '\r', '\u{c}', '\u{e}'])
        || old[prefix..end].contains(['\n', '\r', '\u{c}', '\u{e}'])
    {
        let controls = ['\n', '\r', '\u{c}', '\u{e}'];
        if !old
            .chars()
            .filter(|ch| controls.contains(ch))
            .eq(new.chars().filter(|ch| controls.contains(ch)))
        {
            return false;
        }
        let mut staged = paragraph.clone();
        let mut current = old.to_owned();
        let mut offset = 0;
        for (before, after) in old.split(controls).zip(new.split(controls)) {
            if before != after {
                let mut desired = current.clone();
                desired.replace_range(offset..offset + before.len(), after);
                if !patch_at(&mut staged, &current, &desired, None, styles) {
                    return false;
                }
                current = desired;
            }
            offset += after.len();
            if offset < current.len() {
                offset += 1;
            }
        }
        *paragraph = staged;
        return current == new;
    }
    let insertion = prefix..prefix + replacement.len();
    if old == new {
        return true;
    }
    clear_matching_ruby(
        paragraph,
        &|range| range.start < end && prefix < range.end,
        &mut 0,
        styles,
    );
    let mut inserted = false;
    visit_replacement_tokens(
        paragraph,
        &mut 0,
        (prefix == end).then_some(prefix),
        &mut |text, from| {
            let to = from + text.len();
            let mut value = String::new();
            if from < prefix {
                value.push_str(&text[..(prefix - from).min(text.len())]);
            }
            if !inserted && (to > prefix || (to == prefix && prefix == end)) {
                value.push_str(replacement);
                inserted = true;
            }
            if to > end {
                value.push_str(&text[end.saturating_sub(from)..]);
            }
            value
        },
    );
    clear_ruby_at_edit_boundaries(paragraph, new, [insertion.start, insertion.end], styles);
    super::docx::paragraph_text(paragraph) == new
}

fn clear_ruby_at_edit_boundaries(
    paragraph: &mut Element,
    text: &str,
    boundaries: impl IntoIterator<Item = usize>,
    styles: Option<&super::docx_styles::Styles>,
) {
    let bytes = text.as_bytes();
    let mut joined: std::collections::BTreeSet<_> = boundaries
        .into_iter()
        .filter(|&offset| {
            if offset == 0 || offset >= bytes.len() {
                return false;
            }
            let (before, after) = (bytes[offset - 1], bytes[offset]);
            // ASCII characters only form a shared grapheme at CRLF.
            !before.is_ascii() || !after.is_ascii() || (before == b'\r' && after == b'\n')
        })
        .collect();
    if joined.is_empty() {
        return;
    }
    let last = *joined.last().unwrap();
    for (offset, _) in text.grapheme_indices(true) {
        if offset > last {
            break;
        }
        joined.remove(&offset);
        if joined.is_empty() {
            return;
        }
    }
    if !joined.is_empty() {
        clear_matching_ruby(
            paragraph,
            &|range| joined.contains(&range.start) || joined.contains(&range.end),
            &mut 0,
            styles,
        );
    }
}

fn clear_matching_ruby(
    parent: &mut Element,
    matches: &impl Fn(&Range<usize>) -> bool,
    offset: &mut usize,
    styles: Option<&super::docx_styles::Styles>,
) {
    let children = std::mem::take(&mut parent.children);
    for mut node in children {
        if let Node::Element(child) = &mut node {
            match (child.namespace_uri() == Some(W), child.local()) {
                (true, "p" | "pPr" | "rPr") => {}
                (true, "t") => *offset += child.text().len(),
                (true, "r") if child.child_ns("ruby", W).is_some() => {
                    let start = *offset;
                    *offset += super::docx::paragraph_text(child).len();
                    let mut at = start;
                    let joined = child.elements().find_map(|part| {
                        let range = at..at + super::docx::paragraph_text(part).len();
                        at = range.end;
                        (part.namespace_uri() == Some(W)
                            && part.local() == "ruby"
                            && matches(&range))
                        .then_some(range)
                    });
                    if let Some(range) = joined
                        && let Ok(Some(runs)) =
                            super::word_selection::unwrap_ruby(child, &range, start, styles)
                    {
                        let mut fragment = parent.clone_with_children(runs);
                        clear_matching_ruby(&mut fragment, matches, &mut { start }, styles);
                        parent.children.extend(fragment.children);
                        continue;
                    }
                    clear_matching_ruby(child, matches, &mut { start }, styles);
                }
                (true, "ruby") => {
                    let base = super::docx::paragraph_text(child);
                    let range = *offset..*offset + base.len();
                    *offset = range.end;
                    if matches(&range) {
                        parent
                            .children
                            .extend(super::docx::text_nodes(child, &base, &[]));
                        continue;
                    }
                }
                _ => {
                    if let Some(control) = super::docx::text_control(child) {
                        *offset += control.len_utf8();
                    } else {
                        clear_matching_ruby(child, matches, offset, styles);
                    }
                }
            }
        }
        parent.children.push(node);
    }
}

fn fields_allow_replacement(
    paragraphs: &[&Element],
    previous: &[crate::model::Paragraph],
    ranges: &[Vec<Range<usize>>],
) -> bool {
    fn walk(
        e: &Element,
        offset: &mut usize,
        fields: &mut Vec<bool>,
        intersects: &impl Fn(usize, usize) -> bool,
    ) -> bool {
        if e.namespace_uri() == Some(W) {
            match e.local() {
                "pPr" | "rPr" | "p" => return true,
                "ruby" => {
                    let start = *offset;
                    *offset += super::docx::paragraph_text(e).len();
                    return fields.is_empty() || !intersects(start, *offset);
                }
                "fldSimple" => {
                    let start = *offset;
                    *offset += super::docx::paragraph_text(e).len();
                    return !intersects(start, *offset);
                }
                "fldChar" => {
                    if intersects(*offset, *offset) {
                        return false;
                    }
                    return match e.attr("w:fldCharType") {
                        Some("begin") => {
                            fields.push(false);
                            true
                        }
                        Some("separate") => fields
                            .last_mut()
                            .is_some_and(|separated| !std::mem::replace(separated, true)),
                        Some("end") => fields.pop().is_some(),
                        _ => false,
                    };
                }
                "instrText" => return !fields.is_empty(),
                "t" => {
                    let start = *offset;
                    *offset += e.text().len();
                    return fields.is_empty() || !intersects(start, *offset);
                }
                _ => {}
            }
        }
        if let Some(control) = super::docx::text_control(e) {
            let start = *offset;
            *offset += control.len_utf8();
            if !fields.is_empty() && intersects(start, *offset) {
                return false;
            }
        }
        e.elements()
            .all(|child| walk(child, offset, fields, intersects))
    }

    // Complex fields can span paragraph boundaries.
    let mut fields = Vec::new();
    for ((paragraph, model), matches) in paragraphs.iter().zip(previous).zip(ranges) {
        let intersects = |start, end| {
            let index = matches.partition_point(|range| range.end <= start);
            matches.get(index).is_some_and(|range| range.start < end)
        };
        let mut offset = 0;
        if !paragraph
            .elements()
            .all(|child| walk(child, &mut offset, &mut fields, &intersects))
            || offset != model.text.len()
        {
            return false;
        }
    }
    fields.is_empty()
}

fn editable_text(paragraph: &Element, old: &str, replacement: bool) -> bool {
    fn collect(e: &Element, text: &mut String, replacement: bool) -> bool {
        if let Some(control) = super::docx::text_control(e) {
            text.push(control);
            return true;
        }
        if e.namespace_uri() == Some(W) {
            match e.local() {
                "pPr" | "rPr" => return true,
                "ruby" => {
                    text.push_str(&super::docx::paragraph_text(e));
                    return true;
                }
                "t" => {
                    text.push_str(&e.text());
                    return true;
                }
                "fldChar" | "instrText" | "fldSimple" if !replacement => return false,
                "drawing" if super::docx::inline_picture::is_picture(e) => return true,
                "drawing" | "pict" | "object" | "del" | "ins" => return false,
                _ => {}
            }
        }
        e.elements().all(|child| collect(child, text, replacement))
    }
    let mut source = String::new();
    collect(paragraph, &mut source, replacement) && source == old && !source.is_empty()
}

fn patch_matches(
    paragraph: &mut Element,
    old: &str,
    new: &str,
    ranges: &[Range<usize>],
    replacement: &str,
    styles: Option<&super::docx_styles::Styles>,
) -> bool {
    if !editable_text(paragraph, old, true) {
        return false;
    }
    clear_matching_ruby(
        paragraph,
        &|ruby| {
            let index = ranges.partition_point(|range| range.end <= ruby.start);
            ranges
                .get(index)
                .is_some_and(|range| range.start < ruby.end)
        },
        &mut 0,
        styles,
    );
    let mut matches = ranges.iter().peekable();
    visit_replacement_tokens(paragraph, &mut 0, None, &mut |text, from| {
        let to = from + text.len();
        let mut cursor = from;
        let mut value = String::new();
        while let Some(&&Range { start, end }) = matches.peek() {
            if start >= to {
                break;
            }
            if start >= from {
                value.push_str(&text[cursor - from..start - from]);
                value.push_str(replacement);
            }
            cursor = end.min(to);
            if end > to {
                break;
            }
            matches.next();
        }
        value.push_str(&text[cursor - from..]);
        value
    });
    let mut old_end = 0;
    let mut new_end = 0;
    let boundaries = ranges.iter().flat_map(|range| {
        let start = new_end + (range.start - old_end);
        new_end = start + replacement.len();
        old_end = range.end;
        [start, new_end]
    });
    clear_ruby_at_edit_boundaries(paragraph, new, boundaries, styles);
    super::docx::paragraph_text(paragraph) == new
}

fn visit_replacement_tokens(
    parent: &mut Element,
    offset: &mut usize,
    insertion_at: Option<usize>,
    edit: &mut impl FnMut(&str, usize) -> String,
) {
    let children = std::mem::take(&mut parent.children);
    for mut node in children {
        if let Node::Element(child) = &mut node {
            let word = child.namespace_uri() == Some(W);
            if word && child.local() == "ruby" {
                let text = super::docx::paragraph_text(child);
                let start = *offset;
                let replacement = edit(&text, *offset);
                *offset += text.len();
                if replacement != text {
                    if insertion_at == Some(start)
                        && let Some(prefix) = replacement.strip_suffix(&text)
                    {
                        parent
                            .children
                            .extend(super::docx::text_nodes(child, prefix, &[]));
                        parent.children.push(node);
                        continue;
                    }
                    if insertion_at == Some(*offset)
                        && let Some(suffix) = replacement.strip_prefix(&text)
                    {
                        let nodes = super::docx::text_nodes(child, suffix, &[]);
                        parent.children.push(node);
                        parent.children.extend(nodes);
                        continue;
                    }
                    // A changed base invalidates its reading.
                    parent
                        .children
                        .extend(super::docx::text_nodes(child, &replacement, &[]));
                    continue;
                }
                parent.children.push(node);
                continue;
            }
            let control = super::docx::text_control(child);
            let is_text = word && child.local() == "t";
            if is_text || control.is_some() {
                let text = control.map_or_else(|| child.text(), |c| c.to_string());
                let value = edit(&text, *offset);
                *offset += text.len();
                if value != text {
                    let vocabulary = if word { &*child } else { &*parent };
                    let retained = if control == Some('\u{5}') {
                        std::slice::from_ref(child)
                    } else {
                        &[]
                    };
                    let mut nodes = super::docx::text_nodes(vocabulary, &value, retained);
                    if is_text
                        && let Some(Node::Element(first)) = nodes
                            .iter_mut()
                            .find(|node| matches!(node, Node::Element(e) if e.local() == "t"))
                    {
                        child.children = std::mem::take(&mut first.children);
                        child.set("xml:space", "preserve");
                        *first = child.clone();
                    }
                    if is_text || !value.is_empty() {
                        parent.children.extend(nodes);
                    }
                    continue;
                }
            } else if !word || !matches!(child.local(), "pPr" | "rPr" | "drawing") {
                visit_replacement_tokens(child, offset, insertion_at, edit);
            }
        }
        parent.children.push(node);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn editing_word_hyphens_preserves_standard_elements() {
        use super::*;
        let xml = format!(
            r#"<w:p xmlns:w="{W}"><w:r><w:t>北</w:t><w:noBreakHyphen/><w:t>京</w:t><w:softHyphen/><w:t>語</w:t></w:r></w:p>"#
        );
        let mut paragraph = crate::formats::xml::parse(xml.as_bytes()).unwrap();
        let old = super::super::docx::paragraph_text(&paragraph);
        assert_eq!(old, "北\u{2011}京\u{ad}語");
        let new = "北\u{2011}京\u{ad}語\u{2011}文";
        assert!(patch(&mut paragraph, &old, new));
        assert_eq!(super::super::docx::paragraph_text(&paragraph), new);
        let run = paragraph.child_ns("r", W).unwrap();
        assert_eq!(
            run.elements()
                .filter(|e| e.local() == "noBreakHyphen")
                .count(),
            2
        );
        assert!(run.child_ns("softHyphen", W).is_some());
    }

    #[test]
    fn editing_before_an_imported_comment_keeps_its_reference_at_the_marker() {
        use super::*;
        let xml = format!(
            r#"<w:p xmlns:w="{W}" xmlns:wxeleComment="urn:wxele:legacy-word-comments:1"><w:r><w:t>左</w:t><w:commentReference w:id="7" wxeleComment:legacy="1"/><w:t>右</w:t></w:r></w:p>"#
        );
        let mut paragraph = crate::formats::xml::parse(xml.as_bytes()).unwrap();
        assert!(patch_at(
            &mut paragraph,
            "左\u{5}右",
            "東京🦀\u{5}右",
            Some(0.."左".len()),
            None,
        ));
        assert_eq!(
            super::super::docx::paragraph_text(&paragraph),
            "東京🦀\u{5}右"
        );
        let references = paragraph
            .elements()
            .flat_map(|run| run.elements())
            .filter(|element| element.local() == "commentReference")
            .collect::<Vec<_>>();
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].attr("w:id"), Some("7"));
    }

    #[test]
    fn editing_ruby_base_text_keeps_link_and_parent_formatting() {
        use super::*;
        let xml = format!(
            r#"<w:p xmlns:w="{W}"><w:r><w:rPr><w:b/></w:rPr><w:t>前</w:t><w:ruby><w:rt><w:r><w:t>とうきょう</w:t></w:r></w:rt><w:rubyBase><w:hyperlink w:anchor="city"><w:r><w:rPr><w:i/></w:rPr><w:t>東京</w:t></w:r></w:hyperlink></w:rubyBase></w:ruby><w:t>後</w:t></w:r></w:p>"#
        );
        for replace_all in [false, true] {
            let mut paragraph = crate::formats::xml::parse(xml.as_bytes()).unwrap();
            let range = "前東".len().."前東京".len();
            assert!(if replace_all {
                patch_matches(&mut paragraph, "前東京後", "前東都後", &[range], "都", None)
            } else {
                patch_at(&mut paragraph, "前東京後", "前東都後", Some(range), None)
            });
            let link = paragraph.child_ns("hyperlink", W).unwrap();
            assert_eq!(link.attr("w:anchor"), Some("city"));
            assert_eq!(crate::formats::docx::paragraph_text(link), "東都");
            let style = crate::formats::docx::style(link, "東都");
            assert!(style.bold && style.italic);
        }
    }

    #[test]
    fn unchanged_ruby_replacement_preserves_document_xml() {
        use super::*;
        use crate::model::{Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("👩‍💻東京");
        crate::formats::word_selection::edit_ruby_reading(
            &mut doc,
            0.."👩‍💻東京".len(),
            Some("とうきょう"),
        )
        .unwrap();
        let before = doc.word_document_xml.clone();
        assert_eq!(
            replace_all(&mut doc, &Search::new("東京", false), "東京").unwrap(),
            0
        );
        assert_eq!(doc.word_document_xml, before);
        let mut root = crate::formats::word_document(&doc).unwrap().unwrap();
        let paragraph = root
            .child_ns_mut("body", W)
            .unwrap()
            .child_ns_mut("p", W)
            .unwrap();
        let before = paragraph.bytes();
        // The edit begins at a scalar boundary inside the initial emoji grapheme.
        assert!(patch_at(
            paragraph,
            "👩‍💻東京",
            "👩‍💻東京",
            Some("👩".len().."👩‍💻".len()),
            None
        ));
        assert_eq!(paragraph.bytes(), before);
    }

    #[test]
    fn replace_all_clears_ruby_at_joined_boundaries_only() {
        use crate::model::{Content, Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("かX かX 東京");
        for (start, base, reading) in [
            (0, "か", "か"),
            ("かX ".len(), "か", "か"),
            ("かX かX ".len(), "東京", "とうきょう"),
        ] {
            crate::formats::word_selection::edit_ruby_reading(
                &mut doc,
                start..start + base.len(),
                Some(reading),
            )
            .unwrap();
        }
        assert_eq!(
            replace_all(&mut doc, &Search::new("X", false), "\u{3099}").unwrap(),
            2
        );
        let reopened = super::super::docx::read(super::super::docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "か\u{3099} か\u{3099} 東京");
        let Content::Text(paragraphs) = &reopened.content else {
            unreachable!()
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        let readings: Vec<_> = spans[0]
            .iter()
            .filter_map(|span| span.ruby.as_ref().map(|ruby| ruby.reading.as_str()))
            .collect();
        assert_eq!(readings, ["とうきょう"]);
    }

    #[test]
    fn replace_keeps_untouched_ruby_and_clears_changed_reading() {
        use crate::model::{Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("前東京と京都後");
        for (start, end, reading) in [
            ("前", "前東京", "とうきょう"),
            ("前東京と", "前東京と京都", "きょうと"),
        ] {
            crate::formats::word_selection::edit_ruby_reading(
                &mut doc,
                start.len()..end.len(),
                Some(reading),
            )
            .unwrap();
        }
        let mut typed = doc.clone();
        let end = "前東京".len();
        assert!(typed.set_text_edit("前東京都と京都後", Some(end..end)));
        assert!(
            typed
                .word_document_xml
                .as_ref()
                .unwrap()
                .contains("とうきょう")
        );
        assert_eq!(
            replace_all(&mut doc, &Search::new("東京", true), "東京都").unwrap(),
            1
        );
        assert_eq!(doc.text(), "前東京都と京都後");
        let xml = doc.word_document_xml.as_ref().unwrap();
        assert!(!xml.contains("とうきょう"));
        assert!(xml.contains("きょうと"));
    }

    #[test]
    fn joining_emoji_before_ruby_clears_reading_across_run_boundary() {
        use crate::model::{Content, Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("👩💻");
        let at = "👩".len();
        crate::formats::word_selection::edit_ruby_reading(
            &mut doc,
            at.."👩💻".len(),
            Some("パソコン"),
        )
        .unwrap();
        assert!(doc.set_text_edit("👩‍💻", Some(at..at)));
        let reopened = super::super::docx::read(super::super::docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "👩‍💻");
        let Content::Text(paragraphs) = &reopened.content else {
            unreachable!()
        };
        assert!(
            super::super::word_runs::read(&reopened, paragraphs).unwrap()[0]
                .iter()
                .all(|span| span.ruby.is_none())
        );
    }

    #[test]
    fn inserting_combining_mark_at_ruby_end_clears_stale_reading() {
        use crate::model::{Document, Kind};
        let mut package = super::super::docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/styles.xml".into(), format!(r#"<w:styles xmlns:w="{W}">
            <w:style w:type="character" w:styleId="Parent"><w:rPr><w:sz w:val="34"/><w:b/></w:rPr></w:style>
            <w:style w:type="character" w:styleId="RubyBase"><w:basedOn w:val="Parent"/></w:style>
        </w:styles>"#).into_bytes());
        package.parts.insert("word/document.xml".into(), format!(r#"<w:document xmlns:w="{W}"><w:body><w:p>
            <w:r><w:ruby><w:rubyPr><w:hpsBaseText w:val="44"/></w:rubyPr>
            <w:rt><w:r><w:t>か</w:t></w:r></w:rt>
            <w:rubyBase><w:r><w:rPr><w:rStyle w:val="RubyBase"/></w:rPr><w:t>か</w:t></w:r></w:rubyBase>
            </w:ruby></w:r><w:r><w:t>駅</w:t></w:r></w:p></w:body></w:document>"#).into_bytes());
        let mut doc = super::super::docx::read(package).unwrap();
        let at = "か".len();
        assert!(doc.set_text_edit("か\u{3099}駅", Some(at..at)));
        let reopened = super::super::docx::read(super::super::docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "か\u{3099}駅");
        let crate::model::Content::Text(paragraphs) = &reopened.content else {
            unreachable!()
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        assert!(spans[0].iter().all(|span| span.ruby.is_none()));
        assert!(spans[0][0].style.bold);
        assert_eq!(spans[0][0].style.size, 17.);
    }

    #[test]
    fn inserting_before_initial_ruby_preserves_reading() {
        use crate::model::{Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("東京駅");
        crate::formats::word_selection::edit_ruby_reading(
            &mut doc,
            0.."東京".len(),
            Some("とうきょう"),
        )
        .unwrap();
        assert!(doc.set_text_edit("新東京駅", Some(0..0)));
        let reopened = super::super::docx::read(super::super::docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "新東京駅");
        let crate::model::Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        assert!(spans[0].iter().any(|span| {
            span.range.start == "新".len()
                && span
                    .ruby
                    .as_ref()
                    .is_some_and(|ruby| ruby.reading == "とうきょう")
        }));
        let mut doc = reopened;
        let at = "新".len();
        assert!(doc.set_text_edit("新\n東京駅", Some(at..at)));
        let reopened = super::super::docx::read(super::super::docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "新\n東京駅");
        let crate::model::Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        assert!(spans[1].iter().any(|span| {
            span.range.start == 0
                && span
                    .ruby
                    .as_ref()
                    .is_some_and(|ruby| ruby.reading == "とうきょう")
        }));
    }
    #[test]
    fn joining_paragraphs_preserves_ruby_and_its_inherited_color() {
        use crate::model::{Content, Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("前\n東京");
        let Content::Text(paragraphs) = &mut doc.content else {
            panic!()
        };
        paragraphs[1].style.color = [15, 90, 160];
        crate::formats::word_selection::edit_ruby_reading(
            &mut doc,
            "前\n".len().."前\n東京".len(),
            Some("とうきょう"),
        )
        .unwrap();
        let at = "前".len();
        assert!(doc.set_text_edit("前東京", Some(at..at + 1)));
        let reopened = super::super::docx::read(super::super::docx::write(&doc).unwrap()).unwrap();
        assert_eq!(reopened.text(), "前東京");
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        let spans = super::super::word_runs::read(&reopened, paragraphs).unwrap();
        let span = spans[0].iter().find(|span| span.ruby.is_some()).unwrap();
        assert_eq!(span.range.start, at);
        assert_eq!(span.style.color, [15, 90, 160]);
        assert_eq!(span.ruby.as_ref().unwrap().reading, "とうきょう");
    }

    use super::*;
    fn run(text: &str) -> Element {
        super::super::xml::parse(format!(r#"<w:p xmlns:w="{W}" xmlns:r="urn:rel"><w:r><w:rPr><w:b/></w:rPr><w:t>日本</w:t></w:r><w:hyperlink r:id="link"><w:r><w:rPr><w:i/></w:rPr><w:t>{text}</w:t></w:r></w:hyperlink><w:r><w:t>末尾🦀</w:t></w:r></w:p>"#).as_bytes()).unwrap()
    }
    fn texts(e: &Element, out: &mut Vec<String>) {
        if e.local() == "t" {
            out.push(e.text());
        }
        for child in e.elements() {
            texts(child, out);
        }
    }
    #[test]
    fn edit_preserves_runs_hyperlink_and_unicode() {
        let mut p = run("語e\u{301}");
        assert!(patch(&mut p, "日本語e\u{301}末尾🦀", "日本語é追加末尾🦀"));
        let mut values = vec![];
        texts(&p, &mut values);
        assert_eq!(values, ["日本", "語é追加", "末尾🦀"]);
        let runs: Vec<_> = p.elements().collect();
        assert!(
            runs[0]
                .child_ns("rPr", W)
                .unwrap()
                .child_ns("b", W)
                .is_some()
        );
        assert!(
            runs[1]
                .attrs
                .iter()
                .any(|(key, value)| key == "r:id" && value == "link")
        );
        assert!(
            runs[1]
                .child_ns("r", W)
                .unwrap()
                .child_ns("rPr", W)
                .unwrap()
                .child_ns("i", W)
                .is_some()
        );
    }
    #[test]
    fn insertion_and_cross_run_deletion() {
        for (new, expected) in [
            ("日本追加語末尾🦀", vec!["日本追加", "語", "末尾🦀"]),
            ("日🦀", vec!["日", "", "🦀"]),
            ("", vec!["", "", ""]),
        ] {
            let mut p = run("語");
            assert!(patch(&mut p, "日本語末尾🦀", new));
            let mut values = vec![];
            texts(&p, &mut values);
            assert_eq!(values, expected);
        }
    }
    #[test]
    fn control_characters_use_structural_writer() {
        let mut p = run("語");
        assert!(!patch(&mut p, "日本語末尾🦀", "日本\n語末尾🦀"));
        let mut values = vec![];
        texts(&p, &mut values);
        assert_eq!(values, ["日本", "語", "末尾🦀"]);
    }

    #[test]
    fn replace_all_keeps_each_match_in_its_own_run_and_commits_atomically() {
        use crate::model::{Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("猫\t中 猫猫\n猫末");
        let xml = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>猫</w:t></w:r><w:r><w:tab/><w:t>中 </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>猫猫</w:t></w:r></w:p><w:p><w:fldSimple w:instr="PAGE"><w:r><w:t>猫</w:t></w:r></w:fldSimple><w:r><w:t>末</w:t></w:r></w:p></w:body></w:document>"#
        );
        doc.word_document_xml = Some(std::sync::Arc::new(xml));
        let original = doc.word_document_xml.clone();
        doc.dirty = false;
        assert!(replace_all(&mut doc, &Search::new("猫", false), "犬").is_err());
        assert_eq!(doc.word_document_xml, original);
        assert_eq!(doc.text(), "猫\t中 猫猫\n猫末");
        assert!(!doc.dirty);

        let mut paragraph = run("猫猫");
        assert!(patch_matches(
            &mut paragraph,
            "日本猫猫末尾🦀",
            "日本犬犬末尾🦀",
            &Search::new("猫", false).ranges("日本猫猫末尾🦀"),
            "犬",
            None,
        ));
        let mut values = Vec::new();
        texts(&paragraph, &mut values);
        assert_eq!(values, ["日本", "犬犬", "末尾🦀"]);
        assert_eq!(
            replace_all(&mut doc, &Search::new("猫猫", false), "犬🦀").unwrap(),
            1
        );
        assert_eq!(doc.text(), "猫\t中 犬🦀\n猫末");
        let root = super::super::word_document(&doc).unwrap().unwrap();
        let mut values = Vec::new();
        texts(&root, &mut values);
        assert_eq!(values, ["猫", "中 ", "犬🦀", "猫", "末"]);
        assert_eq!(
            replace_all(&mut doc, &Search::new("末", false), "終").unwrap(),
            1
        );
        assert_eq!(doc.text(), "猫\t中 犬🦀\n猫終");
        let mut paragraph = super::super::xml::parse(format!(
            r#"<w:p xmlns:w="{W}"><w:r><w:t>猫</w:t><w:br w:type="textWrapping" w:clear="all"/><w:t>猫</w:t><w:br w:type="page"/><w:t>猫</w:t><w:cr/><w:t>猫</w:t></w:r></w:p>"#
        ).as_bytes()).unwrap();
        assert!(patch_matches(
            &mut paragraph,
            "猫\n猫\u{c}猫\n猫",
            "犬\n犬\u{c}犬\n犬",
            &Search::new("猫", false).ranges("猫\n猫\u{c}猫\n猫"),
            "犬",
            None,
        ));
        assert!(
            String::from_utf8(paragraph.bytes())
                .unwrap()
                .contains("w:clear=\"all\"")
        );
    }

    #[test]
    fn canonical_replacement_preserves_runs_and_rejects_protected_source_ranges() {
        use crate::model::{Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("a\u{301} / á / e\u{301}");
        doc.word_document_xml = Some(std::sync::Arc::new(format!(
            "<w:document xmlns:w=\"{W}\"><w:body><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>a</w:t></w:r><w:r><w:t>\u{301} / </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>á</w:t></w:r><w:r><w:t> / </w:t></w:r><w:fldSimple w:instr=\"PAGE\"><w:r><w:t>e\u{301}</w:t></w:r></w:fldSimple></w:p></w:body></w:document>"
        )));
        let original = doc.word_document_xml.clone();
        assert!(replace_all(&mut doc, &Search::new("é", true), "犬").is_err());
        assert_eq!(doc.word_document_xml, original);
        assert_eq!(
            replace_all(&mut doc, &Search::new("á", true), "犬").unwrap(),
            2
        );
        assert_eq!(doc.text(), "犬 / 犬 / e\u{301}");
        let root = super::super::word_document(&doc).unwrap().unwrap();
        let mut runs = Vec::new();
        root.all("r", &mut runs);
        assert_eq!(runs[0].text(), "犬");
        assert!(runs[0].child("rPr").unwrap().child("b").is_some());
        assert_eq!(runs[1].text(), " / ");
        assert_eq!(runs[2].text(), "犬");
        assert!(runs[2].child("rPr").unwrap().child("i").is_some());
    }

    #[test]
    fn replace_all_protects_complex_fields_spanning_paragraphs() {
        use crate::model::{Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("外\n結\t果外");
        doc.word_document_xml = Some(std::sync::Arc::new(format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>外</w:t><w:fldChar w:fldCharType="begin"/><w:instrText> PAGE </w:instrText><w:fldChar w:fldCharType="separate"/></w:r></w:p><w:p><w:r><w:t>結</w:t><w:tab/><w:t>果</w:t><w:fldChar w:fldCharType="end"/><w:t>外</w:t></w:r></w:p></w:body></w:document>"#
        )));
        let original = doc.word_document_xml.clone();
        assert!(replace_all(&mut doc, &Search::new("果外", false), "犬").is_err());
        assert!(replace_all(&mut doc, &Search::new("\t", false), "\n").is_err());
        assert_eq!(doc.word_document_xml, original);
        assert_eq!(
            replace_all(&mut doc, &Search::new("外", false), "内").unwrap(),
            2
        );
        assert_eq!(doc.text(), "内\n結\t果内");
        let xml = doc.word_document_xml.as_deref().unwrap();
        assert!(xml.contains("<w:instrText> PAGE </w:instrText>"));
        assert!(xml.contains("<w:t>結</w:t><w:tab/><w:t>果</w:t>"));
        assert_eq!(xml.matches("w:fldCharType=").count(), 3);
    }

    #[test]
    fn unsupported_or_stale_model_changes_do_not_partially_update_overlay() {
        use crate::model::{Content, Document, Kind};
        let mut doc = Document::new(Kind::Document);
        doc.set_text("日本語末尾🦀\n次");
        let root = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>日本語末尾🦀</w:t></w:r></w:p><w:p><w:r><w:t>次</w:t></w:r></w:p></w:body></w:document>"#
        );
        let mut root = super::super::xml::parse(root.as_bytes()).unwrap();
        let body = root.child_ns_mut("body", W).unwrap();
        assert_eq!(body.elements().count(), 2);
        doc.word_document_xml = Some(std::sync::Arc::new(
            String::from_utf8(root.bytes()).unwrap(),
        ));
        let original = doc.word_document_xml.clone();
        let Content::Text(old) = &doc.content else {
            panic!()
        };
        let old = old.clone();
        if let Content::Text(current) = &mut doc.content {
            current[0].text = "日本追加語末尾🦀".into();
            current[1].text = "次\n行".into();
        }
        assert!(!synchronize(&mut doc, &old));
        assert_eq!(doc.word_document_xml, original);
        if let Content::Text(current) = &mut doc.content {
            current[1].text = "次".into();
        }
        let mut stale = old.clone();
        stale[0].text = "別の内容".into();
        assert!(!synchronize(&mut doc, &stale));
        assert_eq!(doc.word_document_xml, original);
        assert!(synchronize(&mut doc, &old));
        assert_ne!(doc.word_document_xml, original);
    }
}
