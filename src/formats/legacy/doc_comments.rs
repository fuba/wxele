use super::*;
use std::collections::BTreeSet;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const INVALID: &str = "旧 DOC のコメントの位置またはテキストが不正です。";

pub(super) struct Comments {
    pub end: usize,
    entries: Vec<Comment>,
}

struct Comment {
    reference: usize,
    point: bool,
    anchor: Option<std::ops::Range<usize>>,
    body: std::ops::Range<usize>,
    author: String,
    initials: String,
    date: Option<chrono::NaiveDateTime>,
}

impl Comments {
    pub(super) fn has_complete_anchors(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.point == entry.anchor.is_none())
    }

    pub(super) fn read(
        word: &[u8],
        table: &[u8],
        pairs: usize,
        lengths: usize,
        main_end: usize,
    ) -> Result<Option<Self>> {
        let length = u32at(word, lengths + 28)? as usize;
        if length == 0 {
            return Ok(None);
        }
        let part = |index: usize| -> Result<&[u8]> {
            let offset = u32at(word, pairs + index * 8)? as usize;
            let length = u32at(word, pairs + index * 8 + 4)? as usize;
            table
                .get(offset..)
                .and_then(|tail| tail.get(..length))
                .ok_or_else(|| INVALID.into())
        };
        let references = part(4)?;
        let positions = part(5)?;
        let count = references
            .len()
            .checked_sub(4)
            .filter(|n| n.is_multiple_of(34))
            .ok_or(INVALID)?
            / 34;
        if count == 0
            || length < 2
            || positions.len() != (count + 2) * 4
            || u32at(positions, count * 4)? as usize != length - 1
        {
            return Err(INVALID.into());
        }
        let start = main_end
            .checked_add(u32at(word, lengths + 16)? as usize)
            .and_then(|cp| cp.checked_add(u32at(word, lengths + 20).ok()? as usize))
            .ok_or(INVALID)?;
        let end = start.checked_add(length).ok_or(INVALID)?;

        let mut authors = Vec::new();
        let mut names = part(36)?;
        while !names.is_empty() {
            let length = u16at(names, 0)? as usize;
            let end = 2 + length * 2;
            let name = names.get(2..end).ok_or(INVALID)?;
            authors.push(decode(name)?);
            names = &names[end..];
        }
        // Word 2002 and later can store a parallel array of 18-byte ATRDPost10 records.
        let dates = if u16at(word, pairs - 2)? > 112 {
            part(112).ok().filter(|data| data.len() == count * 18)
        } else {
            None
        };
        let bookmarks = if u16at(word, pairs - 2)? > 43 {
            (|| annotation_bookmarks(part(37)?, part(42)?, part(43)?, main_end))()
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        let mut entries = Vec::with_capacity(count);
        for index in 0..count {
            let reference = u32at(references, index * 4)? as usize;
            let begin = u32at(positions, index * 4)? as usize;
            let finish = u32at(positions, (index + 1) * 4)? as usize;
            if reference >= main_end
                || entries
                    .last()
                    .is_some_and(|entry: &Comment| entry.reference >= reference)
                || begin >= finish
                || finish >= length
            {
                return Err(INVALID.into());
            }
            let record = (count + 1) * 4 + index * 30;
            let tag = u32at(references, record + 26)?;
            let author = u16at(references, record + 20)? as usize;
            let initials_len = usize::from(u16at(references, record)?);
            if initials_len > 9 {
                return Err(INVALID.into());
            }
            let initials = decode(&references[record + 2..record + 2 + initials_len * 2])?;
            entries.push(Comment {
                reference,
                point: tag == u32::MAX,
                anchor: bookmarks.get(&tag).cloned(),
                body: start + begin..start + finish,
                author: authors.get(author).ok_or(INVALID)?.clone(),
                initials,
                date: dates
                    .and_then(|records| u32at(records, index * 18).ok())
                    .and_then(comment_date),
            });
        }
        Ok(Some(Self { end, entries }))
    }

    pub(super) fn project(
        self,
        doc: &Document,
        units: &[u16],
        main_end: usize,
        note_markers: [Option<char>; 2],
        format_paragraphs: impl Fn(&mut [Paragraph], std::ops::Range<usize>, bool),
        format_runs: impl Fn(&mut Element, std::ops::Range<usize>, usize) -> Result<()>,
    ) -> Result<Document> {
        let markers = units[..main_end]
            .iter()
            .enumerate()
            .filter_map(|(cp, &unit)| (unit == 5).then_some(cp));
        if !markers.eq(self.entries.iter().map(|entry| entry.reference)) {
            return Err(INVALID.into());
        }
        let mut comments = Element::new("w:comments").with("xmlns:w", W);
        let mut package = docx::write(doc)?;
        let mut root = package.get("word/document.xml")?;
        let body = root.child_ns_mut("body", W).ok_or(INVALID)?;
        let paragraph_offsets = std::iter::once(0)
            .chain(
                units[..main_end]
                    .iter()
                    .enumerate()
                    .filter_map(|(index, unit)| {
                        (*unit == 13 && index + 1 < main_end).then_some(index + 1)
                    }),
            )
            .collect::<Vec<_>>();
        let mut main_paragraphs: Vec<_> = body
            .elements_mut()
            .filter(|element| element.namespace_uri() == Some(W) && element.local() == "p")
            .collect();
        let mut converted = BTreeSet::new();
        for (id, entry) in self.entries.iter().enumerate() {
            if !entry.point
                && !entry.anchor.as_ref().is_some_and(|anchor| {
                    attach_range(
                        &mut main_paragraphs,
                        &paragraph_offsets,
                        &units[..main_end],
                        anchor,
                        id,
                        note_markers,
                    )
                })
            {
                continue;
            }
            let raw = units.get(entry.body.clone()).ok_or(INVALID)?;
            let raw = raw.strip_prefix(&[5]).ok_or(INVALID)?;
            let mut comment = Element::new("w:comment")
                .with("w:id", &id.to_string())
                .with("w:author", &entry.author);
            if !entry.initials.is_empty() {
                comment.set("w:initials", &entry.initials);
            }
            if let Some(date) = entry.date {
                // Word stores its local clock value with a literal Z on this attribute.
                comment.set("w:date", &date.format("%Y-%m-%dT%H:%M:%SZ").to_string());
            }
            let range = entry.body.start + 1..entry.body.end;
            let mut paragraphs = doc_paragraphs(raw, true)?;
            format_paragraphs(&mut paragraphs, range.clone(), true);
            for paragraph in &paragraphs {
                if paragraph.text.chars().any(|c| {
                    (c.is_control() && !matches!(c, '\n' | '\t'))
                        || matches!(c, '\u{fffe}' | '\u{ffff}')
                }) {
                    return Err(INVALID.into());
                }
                comment.push(docx::paragraph(paragraph));
            }
            format_runs(&mut comment, range, paragraphs.len())?;
            comments.push(comment);
            converted.insert(id);
        }
        let warn = |document: &mut Document| {
            let skipped = self.entries.len() - converted.len();
            if skipped > 0 {
                document.warnings.push(format!(
                    "範囲に付いた旧 DOC のコメント {skipped} 件を読み込めませんでした。"
                ));
            }
        };
        if converted.is_empty() {
            let mut document = doc.clone();
            warn(&mut document);
            return Ok(document);
        }
        let mut next = 0;
        attach_references(&mut root, &converted, &mut next);
        if next != self.entries.len() {
            return Err(INVALID.into());
        }
        package.put("word/document.xml", &root);
        package.put("word/comments.xml", &comments);
        let mut relations = package.get("word/_rels/document.xml.rels")?;
        let id = (1..)
            .map(|n| format!("rId{n}"))
            .find(|id| !relations.elements().any(|rel| rel.attr("Id") == Some(id)))
            .unwrap();
        relations.push(
            relations
                .new_child("Relationship")
                .with("Id", &id)
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments",
                )
                .with("Target", "comments.xml"),
        );
        package.put("word/_rels/document.xml.rels", &relations);
        let mut types = package.get("[Content_Types].xml")?;
        types.push(
            types
                .new_child("Override")
                .with("PartName", "/word/comments.xml")
                .with(
                    "ContentType",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml",
                ),
        );
        package.put("[Content_Types].xml", &types);
        let mut document = docx::read(package)?;
        warn(&mut document);
        Ok(document)
    }
}

fn attach_range(
    paragraphs: &mut [&mut Element],
    offsets: &[usize],
    units: &[u16],
    anchor: &std::ops::Range<usize>,
    id: usize,
    note_markers: [Option<char>; 2],
) -> bool {
    if paragraphs.len() != offsets.len() || anchor.start >= anchor.end {
        return false;
    }
    let position_text = |element: &Element| {
        docx::paragraph_text_with(element, &|element| {
            if element.namespace_uri() != Some(W)
                || matches!(element.attr("w:customMarkFollows"), Some("1" | "true"))
            {
                return None;
            }
            match element.local() {
                "footnoteReference" => note_markers[0],
                "endnoteReference" => note_markers[1],
                _ => None,
            }
        })
    };
    let boundary = |cp: usize| {
        let index = offsets
            .partition_point(|offset| *offset <= cp)
            .checked_sub(1)?;
        let start = offsets[index];
        let end = offsets.get(index + 1).copied().unwrap_or(units.len());
        let raw = units.get(start..end)?;
        let raw = raw.strip_suffix(&[13]).unwrap_or(raw);
        let position = cp - start;
        if position > raw.len()
            || raw
                .iter()
                .any(|unit| *unit < 32 && !matches!(*unit, 5 | 9 | 11))
        {
            return None;
        }
        let text = String::from_utf16(raw).ok()?;
        (position_text(paragraphs[index]) == super::doc_visible_text(&text))
            .then_some((index, position))
    };
    let Some((first, from)) = boundary(anchor.start) else {
        return false;
    };
    let Some((last, to)) = boundary(anchor.end) else {
        return false;
    };
    let id = id.to_string();
    let mut tail = paragraphs[last].clone();
    if !insert_range_marker(&mut tail, to, "commentRangeEnd", &id, &position_text) {
        return false;
    }
    if first == last {
        if !insert_range_marker(&mut tail, from, "commentRangeStart", &id, &position_text) {
            return false;
        }
    } else {
        let mut head = paragraphs[first].clone();
        if !insert_range_marker(&mut head, from, "commentRangeStart", &id, &position_text) {
            return false;
        }
        *paragraphs[first] = head;
    }
    *paragraphs[last] = tail;
    true
}

fn insert_range_marker(
    paragraph: &mut Element,
    mut cp: usize,
    name: &str,
    id: &str,
    position_text: &impl Fn(&Element) -> String,
) -> bool {
    let marker = Node::Element(paragraph.new_child(name).with("w:id", id));
    for (index, node) in paragraph.children.iter().enumerate() {
        let Node::Element(run) = node else { continue };
        let size = position_text(run).encode_utf16().count();
        if size == 0 {
            continue;
        }
        if cp == 0 {
            paragraph.children.insert(index, marker);
            return true;
        }
        if cp >= size {
            cp -= size;
            continue;
        }
        if run.namespace_uri() != Some(W) || run.local() != "r" {
            return false;
        }
        let mut left = Vec::new();
        let mut right = Vec::new();
        for child in &run.children {
            let Node::Element(element) = child else {
                continue;
            };
            if element.namespace_uri() == Some(W) && element.local() == "rPr" {
                left.push(child.clone());
                right.push(child.clone());
                continue;
            }
            let text = position_text(element);
            let size = text.encode_utf16().count();
            if cp == 0 {
                right.push(child.clone());
            } else if cp >= size {
                cp -= size;
                left.push(child.clone());
            } else if element.namespace_uri() == Some(W) && element.local() == "t" {
                let mut units = 0;
                let split = text.char_indices().find_map(|(index, character)| {
                    let matched = (units == cp).then_some(index);
                    units += character.len_utf16();
                    matched
                });
                let Some(split) = split else { return false };
                let fragment = |value: &str| {
                    let mut fragment = element.clone_with_children(vec![Node::Text(value.into())]);
                    fragment.set("xml:space", "preserve");
                    Node::Element(fragment)
                };
                left.push(fragment(&text[..split]));
                right.push(fragment(&text[split..]));
                cp = 0;
            } else {
                return false;
            }
        }
        if cp != 0 {
            return false;
        }
        let left = Node::Element(run.clone_with_children(left));
        let right = Node::Element(run.clone_with_children(right));
        paragraph
            .children
            .splice(index..=index, [left, marker, right]);
        return true;
    }
    if cp == 0 {
        paragraph.children.push(marker);
        return true;
    }
    false
}

pub(super) fn annotation_bookmarks(
    tags: &[u8],
    starts: &[u8],
    ends: &[u8],
    main_end: usize,
) -> Result<BTreeMap<u32, std::ops::Range<usize>>> {
    let count = usize::from(u16at(tags, 2)?);
    if u16at(tags, 0)? != 0xffff
        || u16at(tags, 4)? != 10
        || count > 0x3ffb
        || tags.len() != 6 + count * 12
        || starts.len() != 4 + count * 8
        || ends.len() != 4 + count * 4
    {
        return Err(INVALID.into());
    }
    let mut ranges = BTreeMap::new();
    let mut end_indexes = BTreeSet::new();
    for index in 0..count {
        let tag_offset = 6 + index * 12;
        let start = u32at(starts, index * 4)? as usize;
        let end_index = usize::from(u16at(starts, (count + 1) * 4 + index * 4)?);
        if u16at(tags, tag_offset)? != 0
            || u16at(tags, tag_offset + 2)? != 0x100
            || end_index >= count
            || !end_indexes.insert(end_index)
        {
            return Err(INVALID.into());
        }
        let end = u32at(ends, end_index * 4)? as usize;
        let tag = u32at(tags, tag_offset + 4)?;
        if start >= end || end > main_end || ranges.insert(tag, start..end).is_some() {
            return Err(INVALID.into());
        }
    }
    Ok(ranges)
}

fn comment_date(value: u32) -> Option<chrono::NaiveDateTime> {
    if value >> 29 == 7 {
        return None;
    }
    let year = 1900 + ((value >> 20) & 0x1ff) as i32;
    let month = (value >> 16) & 0xf;
    let day = (value >> 11) & 0x1f;
    let hour = (value >> 6) & 0x1f;
    let minute = value & 0x3f;
    // DTTM stores local clock fields without a UTC offset.
    chrono::NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, minute, 0)
}

fn decode(bytes: &[u8]) -> Result<String> {
    let name = String::from_utf16(
        &bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect::<Vec<_>>(),
    )
    .map_err(|_| INVALID)?;
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
    {
        return Err(INVALID.into());
    }
    Ok(name)
}

fn attach_references(element: &mut Element, converted: &BTreeSet<usize>, next: &mut usize) {
    if element.namespace_uri() == Some(W) && element.local() == "r" {
        let mut children = Vec::new();
        for child in std::mem::take(&mut element.children) {
            let marker = matches!(&child, Node::Element(child) if docx::text_control(child) == Some('\u{5}'));
            if marker && converted.contains(next) {
                children.push(Node::Element(
                    element
                        .new_child("commentReference")
                        .with("w:id", &next.to_string())
                        .with("xmlns:wxeleComment", "urn:wxele:legacy-word-comments:1")
                        .with(
                            "xmlns:mc",
                            "http://schemas.openxmlformats.org/markup-compatibility/2006",
                        )
                        .with("mc:Ignorable", "wxeleComment")
                        .with("wxeleComment:legacy", "1"),
                ));
            } else {
                children.push(child);
            }
            if marker {
                *next += 1;
            }
        }
        element.children = children;
    } else {
        for child in element.elements_mut() {
            attach_references(child, converted, next);
        }
    }
}

#[test]
fn projects_point_comments_after_skipping_a_range_comment() {
    let main = "甲\u{5}乙\u{5}";
    let mut document = Document::new(Kind::Document);
    document.set_text(main);
    let mut units = main.encode_utf16().collect::<Vec<_>>();
    let main_end = units.len();
    let entries = [(1, false, "省略"), (3, true, "東京🦀")].map(|(reference, point, text)| {
        let start = units.len();
        units.extend(format!("\u{5}{text}\r").encode_utf16());
        Comment {
            reference,
            point,
            anchor: None,
            body: start..units.len(),
            author: "著者".into(),
            initials: String::new(),
            date: None,
        }
    });
    let projected = Comments {
        end: units.len(),
        entries: entries.into(),
    }
    .project(
        &document,
        &units,
        main_end,
        [None; 2],
        |_, _, _| {},
        |comment, range, count| {
            let run = format!(r#"<w:r xmlns:w="{W}"><w:rPr><w:b/></w:rPr></w:r>"#);
            let run = crate::formats::xml::parse(run.as_bytes())?;
            let bold = doc_character_grid::RunProperties::from_xml(&run);
            doc_character_grid::apply(
                comment,
                &units,
                [(range.clone(), count)],
                &[(range, bold)],
                &doc_character_grid::FontTable::default(),
                None,
            )
        },
    )
    .unwrap();
    assert_eq!(projected.text(), main);
    assert!(
        projected
            .warnings
            .iter()
            .any(|warning| warning.contains("1 件"))
    );
    let package = docx::write(&projected).unwrap();
    let body = String::from_utf8_lossy(&package.parts["word/document.xml"]);
    assert!(body.contains("w:commentReference w:id=\"1\""));
    assert!(!body.contains("w:commentReference w:id=\"0\""));
    let comments = package.get("word/comments.xml").unwrap();
    let comment = comments.child("comment").unwrap();
    assert_eq!(comment.attr("w:id"), Some("1"));
    assert_eq!(
        comment.child("p").map(docx::paragraph_text).as_deref(),
        Some("東京🦀")
    );
    assert_eq!(comments.elements().count(), 1);
    assert!(
        comment
            .child("p")
            .unwrap()
            .child("r")
            .unwrap()
            .child("rPr")
            .unwrap()
            .child("b")
            .is_some()
    );
}

#[test]
fn annotation_bookmark_targets_text_without_splitting_an_emoji() {
    let mut tags: Vec<_> = [0xffff_u16, 1, 10, 0, 0x100]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    tags.extend(27_u32.to_le_bytes());
    tags.extend(u32::MAX.to_le_bytes());
    let starts: Vec<_> = [1_u32, 8, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let ends: Vec<_> = [3_u32, 8].into_iter().flat_map(u32::to_le_bytes).collect();
    let range = annotation_bookmarks(&tags, &starts, &ends, 7)
        .unwrap()
        .remove(&27)
        .unwrap();
    let text = "甲🦀乙\u{5}";
    let main: Vec<_> = format!("{text}\r").encode_utf16().collect();
    let story: Vec<_> = "\u{5}注釈\r\r".encode_utf16().collect();
    let mut word = vec![0; 512];
    word[..2].copy_from_slice(&0xa5ec_u16.to_le_bytes());
    word[2..4].copy_from_slice(&0xc1_u16.to_le_bytes());
    word[34..36].copy_from_slice(&22_u16.to_le_bytes());
    word[48..52].copy_from_slice(&(main.len() as u32).to_le_bytes());
    word[64..68].copy_from_slice(&(story.len() as u32).to_le_bytes());
    word[124..126].copy_from_slice(&44_u16.to_le_bytes());
    word.extend(main.iter().chain(&story).flat_map(|cp| cp.to_le_bytes()));

    let mut table = Vec::new();
    let mut put = |index: usize, bytes: &[u8]| {
        let pair = 126 + index * 8;
        word[pair..pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[pair + 4..pair + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        table.extend(bytes);
    };
    let mut clx = vec![2];
    for number in [16_u32, 0, (main.len() + story.len()) as u32] {
        clx.extend(number.to_le_bytes());
    }
    clx.extend([0, 0]);
    clx.extend(512_u32.to_le_bytes());
    clx.extend([0, 0]);
    put(33, &clx);
    let mut references = vec![0; 38];
    references[..4].copy_from_slice(&4_u32.to_le_bytes());
    references[4..8].copy_from_slice(&(main.len() as u32).to_le_bytes());
    references[34..38].copy_from_slice(&27_u32.to_le_bytes());
    put(4, &references);
    let positions: Vec<_> = [0_u32, (story.len() - 1) as u32, story.len() as u32]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    put(5, &positions);
    let author: Vec<_> = std::iter::once(2_u16)
        .chain("著者".encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    put(36, &author);
    put(37, &tags);
    put(42, &starts);
    put(43, &ends);
    assert_eq!(range, 1..3);

    use std::io::{Cursor, Write};
    let mut compound = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    compound
        .create_stream("/WordDocument")
        .unwrap()
        .write_all(&word)
        .unwrap();
    compound
        .create_stream("/0Table")
        .unwrap()
        .write_all(&table)
        .unwrap();
    let id = new_chart_id();
    let input = std::env::temp_dir().join(format!("wxele-range-comment-{id}.doc"));
    let output = input.with_extension("docx");
    let bytes = compound.into_inner().into_inner();
    std::fs::write(&input, &bytes).unwrap();
    let mut projected = crate::formats::open(&input).unwrap();
    assert_eq!(projected.text(), text);
    crate::formats::save(&mut projected, &output).unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(&input).unwrap();
    std::fs::remove_file(&output).unwrap();
    assert_eq!(reopened.text(), text);
    let package = docx::write(&reopened).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let paragraph = root.child("body").unwrap().child("p").unwrap();
    let markers: Vec<_> = paragraph
        .elements()
        .filter(|node| node.local() != "pPr")
        .collect();
    assert_eq!(docx::paragraph_text(markers[0]), "甲");
    assert_eq!(markers[1].local(), "commentRangeStart");
    assert_eq!(docx::paragraph_text(markers[2]), "🦀");
    assert_eq!(markers[3].local(), "commentRangeEnd");
    assert_eq!(markers[1].attr("w:id"), Some("0"));
    assert_eq!(markers[3].attr("w:id"), Some("0"));
    assert!(package.parts.contains_key("word/comments.xml"));

    std::fs::write(&input, bytes).unwrap();
    let mut edited = crate::formats::open(&input).unwrap();
    assert!(edited.set_text_edit(&format!("追記{text}"), Some(0..0)));
    crate::formats::save(&mut edited, &input).unwrap();
    let saved = crate::formats::open(&input).unwrap();
    let saved = docx::write(&saved).unwrap();
    let expected = docx::write(&edited).unwrap();
    assert_eq!(
        saved.parts.get("word/comments.xml"),
        package.parts.get("word/comments.xml")
    );
    assert_eq!(
        saved.parts.get("word/document.xml"),
        expected.parts.get("word/document.xml")
    );

    let replacement_range = "追記甲".len().."追記甲🦀乙".len();
    assert!(edited.set_text_edit("追記甲範囲拡張\u{5}", Some(replacement_range)));
    crate::formats::save(&mut edited, &input).unwrap();
    let check_range = |expected: &str| {
        let saved = crate::formats::open(&input).unwrap();
        let saved = docx::write(&saved).unwrap();
        let root = saved.get("word/document.xml").unwrap();
        let paragraph = root.child("body").unwrap().child("p").unwrap();
        let selected: String = paragraph
            .elements()
            .skip_while(|node| node.local() != "commentRangeStart")
            .skip(1)
            .take_while(|node| node.local() != "commentRangeEnd")
            .map(docx::paragraph_text)
            .collect();
        assert_eq!(selected, expected);
        assert_eq!(
            saved.parts.get("word/comments.xml"),
            package.parts.get("word/comments.xml")
        );
    };
    check_range("範囲拡張");

    let replacement_range = "追記".len().."追記甲範".len();
    assert!(edited.set_text_edit("追記改訂囲拡張\u{5}", Some(replacement_range)));
    crate::formats::save(&mut edited, &input).unwrap();
    check_range("囲拡張");
    std::fs::remove_file(&input).unwrap();
}

#[test]
fn annotation_range_crosses_paragraphs_without_changing_the_text() {
    let units: Vec<_> = "甲乙\r東京🦀末\u{5}\r".encode_utf16().collect();
    let mut paragraphs = doc_paragraphs(&units, true)
        .unwrap()
        .iter()
        .map(docx::paragraph)
        .collect::<Vec<_>>();
    let original = paragraphs.clone();
    assert!(!attach_range(
        &mut paragraphs.iter_mut().collect::<Vec<_>>(),
        &[0, 3],
        &units,
        &(1..6),
        7,
        [None; 2],
    ));
    assert_eq!(paragraphs[0].bytes(), original[0].bytes());
    assert_eq!(paragraphs[1].bytes(), original[1].bytes());
    assert!(attach_range(
        &mut paragraphs.iter_mut().collect::<Vec<_>>(),
        &[0, 3],
        &units,
        &(1..7),
        7,
        [None; 2],
    ));
    for (index, kind, left) in [
        (0, "commentRangeStart", "甲"),
        (1, "commentRangeEnd", "東京🦀"),
    ] {
        let paragraph = &paragraphs[index];
        assert_eq!(
            docx::paragraph_text(paragraph),
            docx::paragraph_text(&original[index])
        );
        let children = paragraph.elements().collect::<Vec<_>>();
        let position = children
            .iter()
            .position(|child| child.local() == kind)
            .unwrap();
        assert_eq!(children[position].attr("w:id"), Some("7"));
        assert_eq!(docx::paragraph_text(children[position - 1]), left);
    }
}

#[test]
fn annotation_range_counts_automatic_note_references_in_source_positions() {
    let xml = format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:t>甲</w:t><w:footnoteReference w:id="1"/><w:t>🦀</w:t><w:endnoteReference w:id="2"/><w:t>乙</w:t></w:r></w:p>"#
    );
    let mut paragraph = crate::formats::xml::parse(xml.as_bytes()).unwrap();
    let units: Vec<_> = "甲\u{e000}🦀\u{e001}乙\r".encode_utf16().collect();
    assert!(attach_range(
        &mut [&mut paragraph],
        &[0],
        &units,
        &(2..4),
        3,
        [Some('\u{e000}'), Some('\u{e001}')],
    ));
    assert_eq!(docx::paragraph_text(&paragraph), "甲🦀乙");
    let parts: Vec<_> = paragraph.elements().collect();
    assert_eq!(parts.len(), 5);
    assert!(parts[0].child_ns("footnoteReference", W).is_some());
    assert_eq!(parts[1].local(), "commentRangeStart");
    assert_eq!(docx::paragraph_text(parts[2]), "🦀");
    assert_eq!(parts[3].local(), "commentRangeEnd");
    assert!(parts[4].child_ns("endnoteReference", W).is_some());
}

#[test]
fn annotation_range_keeps_custom_note_marks_beside_their_references() {
    let xml = format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:t>甲</w:t><w:footnoteReference w:id="1" w:customMarkFollows="1"/><w:t>†</w:t><w:t>🦀</w:t><w:endnoteReference w:id="2" w:customMarkFollows="1"/><w:t>‡</w:t><w:t>乙</w:t></w:r></w:p>"#
    );
    let mut paragraph = crate::formats::xml::parse(xml.as_bytes()).unwrap();
    let units: Vec<_> = "甲†🦀‡乙\r".encode_utf16().collect();
    assert!(attach_range(
        &mut [&mut paragraph],
        &[0],
        &units,
        &(2..4),
        3,
        [Some('\u{e000}'), Some('\u{e001}')],
    ));
    let parts: Vec<_> = paragraph.elements().collect();
    assert_eq!(parts.len(), 5);
    assert!(parts[0].child_ns("footnoteReference", W).is_some());
    assert_eq!(docx::paragraph_text(parts[0]), "甲†");
    assert_eq!(parts[1].local(), "commentRangeStart");
    assert_eq!(docx::paragraph_text(parts[2]), "🦀");
    assert_eq!(parts[3].local(), "commentRangeEnd");
    assert!(parts[4].child_ns("endnoteReference", W).is_some());
    assert_eq!(docx::paragraph_text(parts[4]), "‡乙");
}
