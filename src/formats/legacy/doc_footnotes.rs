use super::*;
use crate::formats::word_notes::NoteKind;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

pub(super) struct Notes {
    kind: NoteKind,
    pub end: usize,
    entries: Vec<Entry>,
}

struct Entry {
    cp: usize,
    text: std::ops::Range<usize>,
    automatic: bool,
    mark: Option<char>,
}

pub(super) fn plain_custom_mark(unit: u16) -> Option<char> {
    char::from_u32(unit.into()).filter(|mark| !mark.is_control() && !mark.is_whitespace())
}

fn symbol_mark(font: &str, code: u16) -> Option<char> {
    if font.eq_ignore_ascii_case("Symbol") {
        // Unicode equivalents for common note marks in Adobe Symbol encoding.
        let slot = code.checked_sub(0xF000).unwrap_or(code);
        match slot {
            0x2A => return Some('∗'),
            0xA7 => return Some('♣'),
            0xA8 => return Some('♦'),
            0xA9 => return Some('♥'),
            0xAA => return Some('♠'),
            0xB7 => return Some('•'),
            0xE0 => return Some('◊'),
            _ => {}
        }
    }
    plain_custom_mark(code).filter(|_| code > 0xff && !(0xE000..=0xF8FF).contains(&code))
}

impl Notes {
    pub(super) fn read(
        word: &[u8],
        table: &[u8],
        pairs: usize,
        lw: usize,
        main_end: u32,
        kind: NoteKind,
    ) -> Result<Option<Self>> {
        let pair = |index: usize| -> Result<&[u8]> {
            let offset = u32at(word, pairs + index * 8)? as usize;
            let length = u32at(word, pairs + index * 8 + 4)? as usize;
            if length == 0 {
                return Ok(&[]);
            }
            table
                .get(offset..)
                .and_then(|bytes| bytes.get(..length))
                .ok_or("doc の脚注位置一覧が切れています".into())
        };
        let pair_index = match kind {
            NoteKind::Footnote => 2,
            NoteKind::Endnote if u16at(word, pairs - 2)? >= 48 => 46,
            NoteKind::Endnote => return Ok(None),
        };
        let references = pair(pair_index)?;
        let positions = pair(pair_index + 1)?;
        if references.is_empty() && positions.is_empty() {
            return Ok(None);
        }
        let count = references
            .len()
            .checked_sub(4)
            .filter(|n| n % 6 == 0)
            .ok_or("doc の脚注参照一覧が不正です")?
            / 6;
        let length = u32at(word, lw + if kind == NoteKind::Footnote { 16 } else { 32 })? as usize;
        if count == 0
            || positions.len() != (count + 2) * 4
            || length < 2
            || u32at(positions, count * 4)? as usize != length - 1
        {
            return Err("doc の脚注本文の位置一覧が不正です".into());
        }
        let mut start = main_end as usize;
        if kind == NoteKind::Endnote {
            // Endnotes follow the footnote, header and comment subdocuments.
            for offset in [16, 20, 28] {
                start = start
                    .checked_add(u32at(word, lw + offset)? as usize)
                    .ok_or("doc の文末脚注の開始位置が不正です")?;
            }
        }
        let end = start
            .checked_add(length)
            .ok_or("doc の脚注の長さが不正です")?;
        let mut entries = Vec::new();
        let mut previous = None;
        for index in 0..count {
            let cp = u32at(references, index * 4)? as usize;
            let lower = u32at(positions, index * 4)? as usize;
            let upper = u32at(positions, (index + 1) * 4)? as usize;
            if cp >= main_end as usize
                || previous.is_some_and(|last| last >= cp)
                || lower >= upper
                || upper >= length
            {
                return Err("doc の脚注の参照範囲が不正です".into());
            }
            previous = Some(cp);
            entries.push(Entry {
                cp,
                text: start + lower..start + upper,
                automatic: u16at(references, (count + 1) * 4 + index * 2)? != 0,
                mark: None,
            });
        }
        Ok(Some(Self { kind, end, entries }))
    }

    pub(super) fn mark(
        &mut self,
        units: &mut [u16],
        warnings: &mut Vec<String>,
        symbol_at: impl Fn(usize) -> Option<(u16, u16)>,
        fonts: &super::doc_character_grid::FontTable,
    ) -> Result<Option<char>> {
        let count = self.entries.len();
        let mut missing_symbol = false;
        self.entries.retain_mut(|entry| {
            if entry.automatic {
                return true;
            }
            if units.get(entry.cp) == Some(&0x28)
                && let Some((font, code)) = symbol_at(entry.cp)
            {
                if units.get(entry.text.start) != Some(&0x28)
                    || symbol_at(entry.text.start) != Some((font, code))
                {
                    return false;
                }
                entry.mark = Some(
                    fonts
                        .name(font)
                        .and_then(|name| symbol_mark(name, code))
                        .unwrap_or_else(|| {
                            missing_symbol = true;
                            '\u{FFFD}'
                        }),
                );
                return true;
            }
            entry.mark = units
                .get(entry.cp)
                .copied()
                .filter(|unit| units.get(entry.text.start) == Some(unit))
                .and_then(plain_custom_mark);
            entry.mark.is_some()
        });
        if self.entries.len() < count || missing_symbol {
            warnings.push("旧 DOC の一部の独自脚注記号を読み込めませんでした。".into());
        }
        if self.entries.is_empty() {
            return Ok(None);
        }
        let used: std::collections::BTreeSet<_> = units.iter().copied().collect();
        let marker = (0xE000..=0xF8FF)
            .find(|value| !used.contains(value))
            .ok_or("doc の脚注位置を確保できません")?;
        for entry in &self.entries {
            if (entry.automatic && units.get(entry.cp) != Some(&2))
                || units.get(entry.text.end - 1) != Some(&13)
            {
                return Err("doc の脚注参照が不正です".into());
            }
        }
        for entry in &self.entries {
            units[entry.cp] = marker;
            if let Some(mark) = entry.mark {
                units[entry.text.start] = mark as u16;
            }
        }
        Ok(char::from_u32(marker.into()))
    }

    pub(super) fn restore_custom_marks(&self, units: &mut [u16]) {
        for entry in &self.entries {
            if let Some(mark) = entry.mark {
                units[entry.cp] = mark as u16;
            }
        }
    }

    pub(super) fn project(
        &self,
        doc: &Document,
        units: &[u16],
        marker: char,
        format_paragraphs: impl Fn(&mut [Paragraph], std::ops::Range<usize>, bool),
        format_runs: impl Fn(&mut Element, std::ops::Range<usize>, usize) -> Result<()>,
    ) -> Result<Document> {
        let mut package = docx::write(doc)?;
        let mut root = package.get("word/document.xml")?;
        let label = self.kind.element();
        let reference_name = format!("{label}Reference");
        let mut next = 1;
        fn references(
            element: &mut Element,
            marker: char,
            entries: &[Entry],
            name: &str,
            next: &mut usize,
        ) {
            let mut children = Vec::new();
            for mut node in std::mem::take(&mut element.children) {
                if let Node::Element(child) = &mut node {
                    if child.namespace_uri() == Some(W)
                        && child.local() == "t"
                        && child.text().contains(marker)
                    {
                        let text = child.text();
                        for (index, chunk) in text.split(marker).enumerate() {
                            if index != 0 {
                                let mut reference =
                                    child.new_child(name).with("w:id", &next.to_string());
                                let custom = entries.get(*next - 1).and_then(|entry| entry.mark);
                                if custom.is_some() {
                                    reference.set("w:customMarkFollows", "1");
                                }
                                children.push(Node::Element(reference));
                                if let Some(custom) = custom {
                                    children.push(Node::Element(
                                        child.value_child("t", &custom.to_string()),
                                    ));
                                }
                                *next += 1;
                            }
                            if !chunk.is_empty() {
                                children.push(Node::Element(
                                    child.value_child("t", chunk).with("xml:space", "preserve"),
                                ));
                            }
                        }
                        continue;
                    }
                    references(child, marker, entries, name, next);
                }
                children.push(node);
            }
            element.children = children;
        }
        references(&mut root, marker, &self.entries, &reference_name, &mut next);
        if next - 1 != self.entries.len() {
            return Err("doc の脚注の参照位置を復元できません".into());
        }
        let plural = format!("{label}s");
        let mut story = Element::new(&format!("w:{plural}")).with("xmlns:w", W);
        let mut note_styles = None;
        for (index, entry) in self.entries.iter().enumerate() {
            let mut range = entry.text.clone();
            if entry.automatic && units.get(range.start) == Some(&2) {
                range.start += 1;
            }
            let mut note = story
                .new_child(label)
                .with("w:id", &(index + 1).to_string());
            let mut paragraphs = doc_paragraphs(&units[range.clone()], true)?;
            format_paragraphs(&mut paragraphs, range.clone(), true);
            for paragraph in &paragraphs {
                note.push(docx::paragraph(paragraph));
            }
            format_runs(&mut note, range.clone(), paragraphs.len())?;
            if units[range.clone()].contains(&0x13) {
                let raw = String::from_utf16_lossy(&units[range]);
                let rubies = doc_ruby_fields(&raw);
                if !rubies.is_empty() {
                    if note_styles.is_none() {
                        let mut styles = super::super::docx_styles::Styles::read(&package)?;
                        styles.note_default_size();
                        note_styles = Some(styles);
                    }
                    let styles = note_styles.as_ref().unwrap();
                    project_doc_rubies(&mut note, rubies, |index, paragraph, _, offset| {
                        let model = paragraphs.get(index).ok_or("doc の脚注段落が不正です")?;
                        let spans =
                            super::super::word_runs::read_paragraph(paragraph, &[], styles, model)?;
                        Ok(super::super::word_selection::ruby_base_size_at(
                            model, &spans, offset,
                        ))
                    })?;
                }
            }
            story.push(note);
        }
        let part = format!("word/{plural}.xml");
        package.put(&part, &story);
        package.put("word/document.xml", &root);
        let mut relations = package.get("word/_rels/document.xml.rels")?;
        let mut id = relations.elements().count() + 1;
        while relations
            .elements()
            .any(|rel| rel.attr("Id") == Some(&format!("rId{id}")))
        {
            id += 1;
        }
        relations.push(
            Element::new("Relationship")
                .with("Id", &format!("rId{id}"))
                .with("Type", &format!("{REL}/{plural}"))
                .with("Target", &format!("{plural}.xml")),
        );
        package.put("word/_rels/document.xml.rels", &relations);
        let mut types = package.get("[Content_Types].xml")?;
        types.push(
            Element::new("Override")
                .with("PartName", &format!("/{part}"))
                .with(
                    "ContentType",
                    &format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{plural}+xml"),
                ),
        );
        package.put("[Content_Types].xml", &types);
        docx::read(package)
    }
}

#[test]
fn opens_an_automatic_footnote_from_doc_streams_and_prints_it() {
    let main: Vec<_> = "山🦀\u{2}\r".encode_utf16().collect();
    let footnote: Vec<_> = "\u{2}注意 Việt\r\r".encode_utf16().collect();
    let mut word = vec![0; 512];
    word[..2].copy_from_slice(&0xA5EC_u16.to_le_bytes());
    word[34..36].copy_from_slice(&22_u16.to_le_bytes());
    word[48..52].copy_from_slice(&(main.len() as u32).to_le_bytes());
    word[52..56].copy_from_slice(&(footnote.len() as u32).to_le_bytes());
    word[124..126].copy_from_slice(&34_u16.to_le_bytes());
    word.extend(
        main.iter()
            .chain(&footnote)
            .flat_map(|unit| unit.to_le_bytes()),
    );

    let mut table = vec![2];
    table.extend(16_u32.to_le_bytes());
    table.extend(0_u32.to_le_bytes());
    table.extend(((main.len() + footnote.len()) as u32).to_le_bytes());
    table.extend([0, 0]);
    table.extend(512_u32.to_le_bytes());
    table.extend([0, 0]);
    let put = |word: &mut [u8], index: usize, offset: usize, length: usize| {
        let pair = 126 + index * 8;
        word[pair..pair + 4].copy_from_slice(&(offset as u32).to_le_bytes());
        word[pair + 4..pair + 8].copy_from_slice(&(length as u32).to_le_bytes());
    };
    put(&mut word, 33, 0, table.len());
    put(&mut word, 2, table.len(), 10);
    table.extend(3_u32.to_le_bytes());
    table.extend((main.len() as u32).to_le_bytes());
    table.extend(1_u16.to_le_bytes());
    put(&mut word, 3, table.len(), 12);
    table.extend(0_u32.to_le_bytes());
    table.extend(((footnote.len() - 1) as u32).to_le_bytes());
    table.extend((footnote.len() as u32).to_le_bytes());

    let doc = read_doc_streams(&word, &table, &[]).unwrap();
    assert_eq!(doc.text(), "山🦀");
    let notes = crate::formats::word_notes::read(&doc).unwrap();
    assert_eq!(notes.references.len(), 1);
    assert_eq!(notes.references[0].offset, "山🦀".len());
    assert_eq!(
        notes.stories.values().next().unwrap().paragraphs,
        ["注意 Việt"]
    );
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.contains("山🦀1") && text.contains("注意 Việt"),
        "{text}"
    );

    let mut custom_word = word.clone();
    let mut custom_table = table.clone();
    custom_word[518..520].copy_from_slice(&0x2020_u16.to_le_bytes());
    let story_start = 512 + main.len() * 2;
    custom_word[story_start..story_start + 2].copy_from_slice(&0x2020_u16.to_le_bytes());
    custom_table[29..31].copy_from_slice(&0_u16.to_le_bytes());
    let doc = read_doc_streams(&custom_word, &custom_table, &[]).unwrap();
    assert_eq!(doc.text(), "山🦀†");
    let doc = docx::read(docx::write(&doc).unwrap()).unwrap();
    let notes = crate::formats::word_notes::read(&doc).unwrap();
    assert_eq!(notes.references.len(), 1);
    assert!(notes.references[0].custom_mark);
    assert_eq!(notes.references[0].offset, "山🦀".len());
    assert_eq!(
        notes.stories.values().next().unwrap().paragraphs,
        ["†注意 Việt"]
    );

    custom_word[518..520].copy_from_slice(&0x28_u16.to_le_bytes());
    custom_word[story_start..story_start + 2].copy_from_slice(&0x28_u16.to_le_bytes());
    let ffn_name: Vec<_> = "Symbol\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let font_start = custom_table.len();
    custom_table.extend([1, 0, 0, 0, (39 + ffn_name.len()) as u8]);
    custom_table.extend([0; 39]);
    custom_table.extend(ffn_name);
    let bin_start = custom_table.len();
    put(&mut custom_word, 15, font_start, bin_start - font_start);
    put(&mut custom_word, 12, bin_start, 12);
    let boundaries = [
        512,
        518,
        520,
        story_start as u32,
        story_start as u32 + 2,
        custom_word.len() as u32,
    ];
    for value in [boundaries[0], boundaries[5], 2] {
        custom_table.extend(value.to_le_bytes());
    }
    custom_word.resize(1536, 0);
    let page = &mut custom_word[1024..];
    for (index, value) in boundaries.into_iter().enumerate() {
        page[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    page[24..29].copy_from_slice(&[0, 16, 0, 16, 0]);
    page[32..39].copy_from_slice(&[6, 0x09, 0x6A, 0, 0, 0xB7, 0xF0]);
    page[511] = 5;
    let doc = read_doc_streams(&custom_word, &custom_table, &[]).unwrap();
    assert_eq!(doc.text(), "山🦀•");
    let doc = docx::read(docx::write(&doc).unwrap()).unwrap();
    let notes = crate::formats::word_notes::read(&doc).unwrap();
    assert!(notes.references[0].custom_mark);
    assert_eq!(
        notes.stories.values().next().unwrap().paragraphs,
        ["•注意 Việt"]
    );

    use std::io::{Cursor, Write};
    let id = crate::model::new_chart_id();
    let input = std::env::temp_dir().join(format!("wxele-symbol-note-{id}.doc"));
    let output = std::env::temp_dir().join(format!("wxele-symbol-note-edited-{id}.doc"));
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("/WordDocument")
        .unwrap()
        .write_all(&custom_word)
        .unwrap();
    file.create_stream("/0Table")
        .unwrap()
        .write_all(&custom_table)
        .unwrap();
    std::fs::write(&input, file.into_inner().into_inner()).unwrap();
    let mut opened = crate::formats::open(&input).unwrap();
    assert!(opened.set_text_edit("日本山🦀•", Some(0..0)));
    crate::formats::save(&mut opened, &output).unwrap();
    let saved = crate::formats::open(&output).unwrap();
    assert_eq!(saved.text(), "日本山🦀•");
    let saved_notes = crate::formats::word_notes::read(&saved).unwrap();
    assert_eq!(saved_notes.references[0].offset, "日本山🦀".len());
    assert!(saved_notes.references[0].custom_mark);
    assert_eq!(
        saved_notes.stories.values().next().unwrap().paragraphs,
        ["•注意 Việt"]
    );
    let mut engine = crate::layout::TextEngine::default();
    let pages = crate::layout::pages(&saved, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let marks: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) if glyph.unicode == "•" => Some(glyph),
            _ => None,
        })
        .collect();
    assert_eq!(marks.len(), 2);
    assert!(marks.iter().all(|glyph| glyph.id != 0));
    assert!((marks[0].y - marks[1].y).abs() > 100.);
    let pdf = output.with_extension("pdf");
    crate::pdf::export(&pages, &mut engine, &pdf).unwrap();
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    std::fs::remove_file(pdf).unwrap();
    std::fs::remove_file(input).unwrap();
    std::fs::remove_file(output).unwrap();

    word[2..4].copy_from_slice(&0x00C1_u16.to_le_bytes());
    let mut dop = vec![0; 500];
    dop[0] = 2 << 5;
    dop[2..4].copy_from_slice(&((6_u16 << 2) | 2).to_le_bytes());
    dop[492..494].copy_from_slice(&1_u16.to_le_bytes());
    put(&mut word, 31, table.len(), dop.len());
    table.extend(dop);
    let doc = read_doc_streams(&word, &table, &[]).unwrap();
    let settings =
        crate::formats::word_notes::settings(&doc, crate::formats::word_notes::NoteKind::Footnote)
            .unwrap();
    let (_, settings) = &settings[0];
    assert_eq!(
        (settings.start, settings.format.as_str()),
        (6, "upperRoman")
    );
    assert!(settings.each_page && settings.beneath_text);
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("山🦀VI"), "{text}");

    // A later FIB version takes note settings from the section rather than the DOP.
    word[398..400].copy_from_slice(&2_u16.to_le_bytes());
    word[400..402].copy_from_slice(&0x0101_u16.to_le_bytes());
    put(&mut word, 6, table.len(), 20);
    table.extend(0_u32.to_le_bytes());
    table.extend((main.len() as u32).to_le_bytes());
    table.extend(0_u16.to_le_bytes());
    table.extend((word.len() as u32).to_le_bytes());
    table.extend([0; 6]);
    word.extend([4, 0, 0x3F, 0x50, 6, 0]);
    let doc = read_doc_streams(&word, &table, &[]).unwrap();
    let doc = docx::read(docx::write(&doc).unwrap()).unwrap();
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.contains("山🦀6") && text.contains("注意 Việt"),
        "{text}"
    );
}

#[test]
fn imports_word_notes_with_an_empty_header_position_table() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("research/compatibility-fixtures/apache-poi/footnote.doc");
    let mut doc = read_doc(&path).unwrap();
    let original_notes = crate::formats::word_notes::read(&doc).unwrap();
    let before = doc.text();
    assert!(before.starts_with('\u{5}'));
    let edited = format!("{before}\n東京 🦀\nTiếng Việt");
    assert!(doc.set_text_edit(&edited, Some(before.len()..before.len())));
    let package = docx::write(&doc).unwrap();
    let body = &package.parts["word/document.xml"];
    assert!(!body.contains(&0x05));
    let comments = package.get("word/comments.xml").unwrap();
    let comment = comments.child("comment").unwrap();
    assert_eq!(comment.attr("w:id"), Some("0"));
    assert_eq!(comment.attr("w:author"), Some("Maxim Valyanskiy"));
    assert_eq!(comment.attr("w:initials"), Some("Maxim Val"));
    assert_eq!(comment.attr("w:date"), Some("2009-06-22T14:46:00Z"));
    assert_eq!(
        docx::paragraph_text(comment.child("p").unwrap()),
        "TestComment"
    );
    assert!(
        std::str::from_utf8(body)
            .unwrap()
            .contains("w:commentReference w:id=\"0\"")
    );
    assert!(
        std::str::from_utf8(body)
            .unwrap()
            .contains("wxeleComment:legacy=\"1\"")
    );
    let doc = docx::read(package).unwrap();
    assert_eq!(doc.text(), edited);
    let notes = crate::formats::word_notes::read(&doc).unwrap();
    assert_eq!(notes.references, original_notes.references);
    assert_eq!(
        notes
            .references
            .iter()
            .map(|note| note.kind)
            .collect::<Vec<_>>(),
        [NoteKind::Footnote, NoteKind::Endnote]
    );
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let mut glyphs = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        });
    let first = glyphs.next().unwrap();
    assert_eq!(first.unicode, "T");
    assert!((first.x - 56.7).abs() < 0.01, "{}", first.x);
    let text: String = glyphs.map(|glyph| glyph.unicode.as_str()).collect();
    assert!(
        text.contains("TestFootnote")
            && text.contains("TestEndnote")
            && text.contains("Tiếng Việt"),
        "{text}"
    );
    assert!(!text.contains('\u{5}'));

    let output = std::env::temp_dir().join(format!("wxele-doc-comments-{}.doc", new_chart_id()));
    let mut original = crate::formats::open(&path).unwrap();
    let text = original.text();
    let start = text.find("Test text").unwrap();
    let replaced = text.replace("Test text", "Test body");
    assert!(original.set_text_edit(&replaced, Some(start..start + "Test text".len())));
    crate::formats::save(&mut original, &output).unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(&output).unwrap();
    assert_eq!(reopened.text(), replaced);
    let reopened_package = docx::write(&reopened).unwrap();
    assert_eq!(
        reopened_package.parts["word/comments.xml"],
        comments.bytes()
    );
    let mut appended = crate::formats::open(&path).unwrap();
    let edit = format!("{}\n追記した本文😀", appended.text());
    let end = appended.text().len();
    assert!(appended.set_text_edit(&edit, Some(end..end)));
    crate::formats::save(&mut appended, &output).unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(output).unwrap();
    assert_eq!(reopened.text(), edit);
    assert_eq!(
        docx::write(&reopened).unwrap().parts["word/comments.xml"],
        comments.bytes()
    );
    let reopened_notes = word_notes::read(&reopened).unwrap();
    assert_eq!(reopened_notes.references, original_notes.references);

    let output =
        std::env::temp_dir().join(format!("wxele-doc-comment-insert-{}.doc", new_chart_id()));
    let mut inserted = crate::formats::open(&path).unwrap();
    let mut expected = inserted.text();
    let position = expected.find("text").unwrap();
    expected.insert_str(position, "追加😀");
    assert!(inserted.set_text_edit(&expected, Some(position..position)));
    crate::formats::save(&mut inserted, &output).unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(output).unwrap();
    assert_eq!(reopened.text(), expected);
    assert_eq!(
        docx::write(&reopened).unwrap().parts["word/comments.xml"],
        comments.bytes()
    );
}

#[test]
fn imports_footnote_and_endnote_stories_from_the_same_doc() {
    let units = [
        "本文\u{2}末尾\u{2}\r",
        "\u{2}脚注 Việt\r\r",
        "Comment\r",
        "\u{2}文末脚注🦀\r\r",
    ]
    .map(|s| s.encode_utf16().collect::<Vec<_>>());
    let mut word = vec![0; 512];
    word[..2].copy_from_slice(&0xA5EC_u16.to_le_bytes());
    word[34..36].copy_from_slice(&22_u16.to_le_bytes());
    word[124..126].copy_from_slice(&48_u16.to_le_bytes());
    for (offset, part) in [48, 52, 64, 68].into_iter().zip(&units) {
        word[offset..offset + 4].copy_from_slice(&(part.len() as u32).to_le_bytes());
    }
    word.extend(units.iter().flatten().flat_map(|unit| unit.to_le_bytes()));
    let mut table = vec![2];
    table.extend(16_u32.to_le_bytes());
    table.extend(0_u32.to_le_bytes());
    table.extend((units.iter().map(Vec::len).sum::<usize>() as u32).to_le_bytes());
    table.extend([0, 0]);
    table.extend(512_u32.to_le_bytes());
    table.extend([0, 0]);
    let mut put = |index: usize, offset: usize, length: usize| {
        let pair = 126 + index * 8;
        word[pair..pair + 4].copy_from_slice(&(offset as u32).to_le_bytes());
        word[pair + 4..pair + 8].copy_from_slice(&(length as u32).to_le_bytes());
    };
    put(33, 0, table.len());
    for (pair, cp, story) in [(2, 2_u32, &units[1]), (46, 5, &units[3])] {
        put(pair, table.len(), 10);
        table.extend(cp.to_le_bytes());
        table.extend((units[0].len() as u32).to_le_bytes());
        table.extend(1_u16.to_le_bytes());
        put(pair + 1, table.len(), 12);
        table.extend(0_u32.to_le_bytes());
        table.extend(((story.len() - 1) as u32).to_le_bytes());
        table.extend((story.len() as u32).to_le_bytes());
    }
    let mut dop = vec![0; 500];
    dop[0] = 1 << 5;
    dop[2..4].copy_from_slice(&(10_u16 << 2).to_le_bytes());
    dop[492..494].copy_from_slice(&0x0A_u16.to_le_bytes());
    dop[494..496].copy_from_slice(&1_u16.to_le_bytes());
    dop[52..54].copy_from_slice(&((6_u16 << 2) | 2).to_le_bytes());
    put(31, table.len(), dop.len());
    table.extend(dop);
    let doc = read_doc_streams(&word, &table, &[]).unwrap();
    assert_eq!(doc.text(), "本文末尾");
    let doc = docx::read(docx::write(&doc).unwrap()).unwrap();
    let notes = crate::formats::word_notes::read(&doc).unwrap();
    assert_eq!(
        notes
            .references
            .iter()
            .map(|note| (note.kind, note.offset))
            .collect::<Vec<_>>(),
        [
            (NoteKind::Footnote, "本文".len()),
            (NoteKind::Endnote, "本文末尾".len())
        ],
    );
    assert_eq!(
        notes.stories[&(NoteKind::Footnote, 1)].paragraphs,
        ["脚注 Việt"]
    );
    assert_eq!(
        notes.stories[&(NoteKind::Endnote, 1)].paragraphs,
        ["文末脚注🦀"]
    );
    let endnotes = crate::formats::word_notes::settings(&doc, NoteKind::Endnote).unwrap();
    assert!(endnotes[0].1.section_end && endnotes[0].1.each_page);
    assert_eq!(endnotes[0].1.start, 6);
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.contains("本文一〇末尾VI") && text.contains("文末脚注🦀"),
        "{text}"
    );

    use std::io::{Cursor, Write};
    let id = crate::model::new_chart_id();
    let input = std::env::temp_dir().join(format!("wxele-notes-source-{id}.doc"));
    let output = std::env::temp_dir().join(format!("wxele-notes-saved-{id}.doc"));
    let write_fixture = |word: &[u8], table: &[u8]| {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        file.create_stream("/WordDocument")
            .unwrap()
            .write_all(word)
            .unwrap();
        file.create_stream("/0Table")
            .unwrap()
            .write_all(table)
            .unwrap();
        std::fs::write(&input, file.into_inner().into_inner()).unwrap();
    };
    write_fixture(&word, &table);
    let mut opened = crate::formats::open(&input).unwrap();
    assert!(opened.set_text_edit("日文末尾", Some(0.."本".len())));
    crate::formats::save(&mut opened, &output).unwrap();
    let mut saved = crate::formats::open(&output).unwrap();
    assert_eq!(saved.text(), "日文末尾");
    let saved_notes = crate::formats::word_notes::read(&saved).unwrap();
    assert_eq!(saved_notes.references, notes.references);
    for (key, note) in &saved_notes.stories {
        assert_eq!(note.paragraphs, notes.stories[key].paragraphs);
    }
    let original_output = std::fs::read(&output).unwrap();
    assert!(saved.set_text_edit("日本文末尾", Some(0..0)));
    let error = crate::formats::save(&mut saved, &output).unwrap_err();
    assert!(error.contains("コメント付きの旧 DOC"));
    assert!(error.ends_with("DOCX で保存してください。"));
    assert_eq!(saved.text(), "日本文末尾");
    assert_eq!(std::fs::read(&output).unwrap(), original_output);

    // A separate file without a comment story can relocate both note tables.
    let comment_start = 512 + (units[0].len() + units[1].len()) * 2;
    word.drain(comment_start..comment_start + units[2].len() * 2);
    word[64..68].fill(0);
    let final_cp = (units[0].len() + units[1].len() + units[3].len()) as u32;
    table[9..13].copy_from_slice(&final_cp.to_le_bytes());
    write_fixture(&word, &table);
    let mut opened = crate::formats::open(&input).unwrap();
    assert!(opened.set_text_edit("😀本文末尾", Some(0..0)));
    crate::formats::save(&mut opened, &output).unwrap();
    let mut saved = crate::formats::open(&output).unwrap();
    let relocated = crate::formats::word_notes::read(&saved).unwrap();
    assert_eq!(saved.text(), "😀本文末尾");
    assert_eq!(relocated.references.len(), 2);
    for (before, after) in notes.references.iter().zip(&relocated.references) {
        assert_eq!(after.kind, before.kind);
        assert_eq!(after.offset, before.offset + "😀".len());
    }
    assert_eq!(
        relocated.stories[&(NoteKind::Endnote, 1)].paragraphs,
        ["文末脚注🦀"]
    );
    let selection = "😀本".len().."😀本文末".len();
    assert!(
        crate::formats::word_selection::edit_run_formats(
            &mut saved,
            selection.clone(),
            vec![crate::formats::word_headers::Format::Bold(true)],
        )
        .unwrap()
    );
    crate::formats::save(&mut saved, &output).unwrap();
    let saved = crate::formats::open(&output).unwrap();
    let Content::Text(paragraphs) = &saved.content else {
        panic!("expected Word document")
    };
    let spans = crate::formats::word_runs::read(&saved, paragraphs).unwrap();
    for (offset, _) in paragraphs[0].text.char_indices() {
        let bold = spans[0]
            .iter()
            .any(|span| span.range.contains(&offset) && span.style.bold);
        assert_eq!(bold, selection.contains(&offset));
    }
    assert_eq!(
        crate::formats::word_notes::read(&saved).unwrap().references,
        relocated.references
    );
    let reference_pair = 126 + 2 * 8;
    let reference_offset = u32at(&word, reference_pair).unwrap() as usize;
    table[reference_offset + 8..reference_offset + 10].fill(0);
    let mark = 0x2020_u16.to_le_bytes();
    word[516..518].copy_from_slice(&mark);
    let footnote_start = 512 + units[0].len() * 2;
    word[footnote_start..footnote_start + 2].copy_from_slice(&mark);
    write_fixture(&word, &table);
    let mut opened = crate::formats::open(&input).unwrap();
    assert!(opened.set_text_edit("😀本文†末尾", Some(0..0)));
    crate::formats::save(&mut opened, &output).unwrap();
    let mut saved = crate::formats::open(&output).unwrap();
    assert_eq!(saved.text(), "😀本文†末尾");
    let relocated = crate::formats::word_notes::read(&saved).unwrap();
    assert_eq!(relocated.references.len(), 2);
    assert!(relocated.references[0].custom_mark);
    assert_eq!(relocated.references[0].offset, "😀本文".len());
    assert_eq!(relocated.references[1].offset, "😀本文†末尾".len());
    assert_eq!(
        relocated.stories[&(NoteKind::Footnote, 1)].paragraphs,
        ["†脚注 Việt"]
    );
    assert!(saved.set_text_edit("本文†末尾", Some(0.."😀".len())));
    crate::formats::save(&mut saved, &output).unwrap();
    let saved = crate::formats::open(&output).unwrap();
    let relocated = crate::formats::word_notes::read(&saved).unwrap();
    assert_eq!(relocated.references[0].offset, "本文".len());
    assert_eq!(relocated.references[1].offset, "本文†末尾".len());

    let field = "\u{13} EQ \\o(\\s\\up 10(ほん),本)\u{14}本\u{15}";
    let extra = field.encode_utf16().count() as u32 - 1;
    word.splice(512..514, field.encode_utf16().flat_map(u16::to_le_bytes));
    word[48..52].copy_from_slice(&(units[0].len() as u32 + extra).to_le_bytes());
    table[9..13].copy_from_slice(&(final_cp + extra).to_le_bytes());
    for pair in [2, 46] {
        let offset = u32at(&word, 126 + pair * 8).unwrap() as usize;
        let cp = u32at(&table, offset).unwrap() + extra;
        table[offset..offset + 4].copy_from_slice(&cp.to_le_bytes());
    }
    write_fixture(&word, &table);
    let mut opened = crate::formats::open(&input).unwrap();
    assert_eq!(opened.text(), "本文†末尾");
    assert!(crate::formats::word_selection::edit_ruby_reading(
        &mut opened,
        0.."本".len(),
        Some("もと"),
    ).unwrap());
    crate::formats::save(&mut opened, &output).unwrap();
    let saved = crate::formats::open(&output).unwrap();
    assert_eq!(docx::body_ruby_readings(&saved).unwrap()[0].reading, "もと");
    let saved_notes = crate::formats::word_notes::read(&saved).unwrap();
    assert_eq!(saved_notes.references, relocated.references);
    assert_eq!(
        saved_notes.stories[&(NoteKind::Footnote, 1)].paragraphs,
        ["†脚注 Việt"]
    );

    let styled = footnote_start + extra as usize * 2 + 2;
    let mut ruby_word = word.clone();
    let mut ruby_table = table.clone();
    let field = "\u{13} EQ \\o(\\s\\up 9(きゃく),脚)\u{14}脚\u{15}";
    let note_extra = field.encode_utf16().count() as u32 - 1;
    ruby_word.splice(
        styled..styled + 2,
        field.encode_utf16().flat_map(u16::to_le_bytes),
    );
    let count = units[1].len() as u32 + note_extra;
    ruby_word[52..56].copy_from_slice(&count.to_le_bytes());
    ruby_table[9..13].copy_from_slice(&(final_cp + extra + note_extra).to_le_bytes());
    let text_table = u32at(&ruby_word, 126 + 3 * 8).unwrap() as usize;
    ruby_table[text_table + 4..text_table + 8].copy_from_slice(&(count - 1).to_le_bytes());
    ruby_table[text_table + 8..text_table + 12].copy_from_slice(&count.to_le_bytes());
    write_fixture(&ruby_word, &ruby_table);
    let opened = crate::formats::open(&input).unwrap();
    let converted = docx::read(docx::write(&opened).unwrap()).unwrap();
    let stories = crate::formats::word_notes::read(&converted).unwrap();
    let note = &stories.stories[&(NoteKind::Footnote, 1)];
    assert_eq!(note.paragraphs, ["†脚注 Việt"]);
    assert_eq!(docx::ruby_readings(&note.markup)[0].reading, "きゃく");
    let pages =
        crate::layout::pages(&converted, &mut crate::layout::TextEngine::default()).unwrap();
    let printed: String = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(printed.contains("きゃく"), "{printed}");
    let end = word.len();
    let properties = doc_character_grid::RunProperties::read(&[
        0x35, 0x08, 1, // bold
        0x43, 0x4a, 30, 0, // 15 pt
        0x70, 0x68, 150, 20, 40, 0, // RGB
    ])
    .unwrap();
    doc_character_grid::rewrite(
        &mut word,
        &mut table,
        126,
        &[(styled..styled + 2, properties)],
        512..end,
    )
    .unwrap();
    let mut original = doc_paragraphs(&"†脚注 Việt\r".encode_utf16().collect::<Vec<_>>(), true)
        .unwrap()
        .remove(0);
    let mut edited = original.clone();
    edited.format.alignment = ParagraphAlignment::Right;
    edited.format.before = 12.;
    let options = doc_paragraph_grid::stage_options(&mut original, &edited).unwrap();
    let footnote_start = styled - 2;
    let footnote_end = footnote_start + units[1].len() * 2;
    let mut data = Vec::new();
    doc_paragraph_grid::rewrite(
        &mut word,
        &mut table,
        124,
        &[(footnote_end - 4, options)],
        &[512, footnote_start, footnote_end, end],
        &mut data,
    )
    .unwrap();
    assert!(data.is_empty());
    write_fixture(&word, &table);
    let opened = crate::formats::open(&input).unwrap();
    let doc = docx::read(docx::write(&opened).unwrap()).unwrap();
    let notes = crate::formats::word_notes::read(&doc).unwrap();
    let paragraph = notes.stories[&(NoteKind::Footnote, 1)]
        .markup
        .child_ns("p", W)
        .unwrap();
    let ppr = paragraph.child_ns("pPr", W).unwrap();
    assert_eq!(ppr.child_ns("jc", W).unwrap().attr("w:val"), Some("right"));
    assert_eq!(
        ppr.child_ns("spacing", W).unwrap().attr("w:before"),
        Some("240")
    );
    assert!(paragraph.elements().any(|run| {
        docx::paragraph_text(run) == "脚"
            && run
                .child_ns("rPr", W)
                .and_then(|props| props.child_ns("b", W))
                .is_some_and(crate::formats::docx_styles::on)
    }));
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let styled_glyph = pages.iter().any(|page| {
        page.draws.iter().any(|draw| {
            let crate::layout::Draw::Glyph(glyph) = draw else {
                return false;
            };
            glyph.unicode == "脚"
                && glyph.color == [150, 20, 40]
                && (glyph.size - 15.).abs() < 0.1
                && glyph.x > page.width / 2.
        })
    });
    assert!(styled_glyph);
    std::fs::remove_file(input).unwrap();
    std::fs::remove_file(output).unwrap();
}

#[test]
fn reads_section_note_settings() {
    let properties = [
        0x3C, 0x30, 1, 0x40, 0x50, 0x14, 0, 0x3B, 0x30, 2, 0x12, 0x30, 0, 0x3E, 0x30, 0, 0x41,
        0x50, 6, 0, 0x42, 0x50, 0x0A, 0,
    ];
    let mut word = (properties.len() as u16).to_le_bytes().to_vec();
    word.extend(properties);
    let mut warnings = Vec::new();
    let (section, _) = doc_section_properties(&word, 0, &mut warnings).unwrap();
    let notes = section.child_ns("footnotePr", W).unwrap();
    for (key, value) in [
        ("pos", "beneathText"),
        ("numFmt", "aiueoFullWidth"),
        ("numRestart", "eachSect"),
    ] {
        assert_eq!(notes.child_ns(key, W).unwrap().attr("w:val"), Some(value));
    }
    assert!(warnings.is_empty());
    let endnotes = section.child_ns("endnotePr", W).unwrap();
    assert_eq!(
        endnotes.child_ns("numFmt", W).unwrap().attr("w:val"),
        Some("ideographDigital")
    );
    assert_eq!(
        endnotes.child_ns("numRestart", W).unwrap().attr("w:val"),
        Some("continuous")
    );
    assert_eq!(
        endnotes
            .child_ns(
                "continuousNumberOffset",
                crate::formats::word_notes::LEGACY_NOTE_NS
            )
            .unwrap()
            .attr("value"),
        Some("5")
    );
    assert_eq!(
        section.child_ns("noEndnote", W).unwrap().attr("w:val"),
        Some("1")
    );
}
