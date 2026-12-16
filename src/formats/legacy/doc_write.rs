use super::*;
use docx::{LineNumberDetails, LineNumberMode};
use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};
use std::ops::Range;

const FALLBACK: &str = "この編集は旧 DOC に保存できません。DOCX で保存してください。";

struct Piece {
    text: Range<usize>,
    bytes: Range<usize>,
    compressed: bool,
}

fn fib_end(word: &[u8], fib: usize) -> Result<usize> {
    let tail = fib + 2 + usize::from(u16at(word, fib)?) * 8;
    Ok(tail + 2 + usize::from(u16at(word, tail)?) * 2)
}

fn pieces(word: &[u8], table: &[u8], fib: usize, main_end: usize) -> Result<Vec<Piece>> {
    let DocPieceTable { plc, count, .. } = doc_piece_table(word, table, fib)?;
    if u32at(plc, 0)? != 0 || (u32at(plc, count * 4)? as usize) < main_end {
        return Err(FALLBACK.into());
    }
    let fib_end = fib_end(word, fib)?;
    let mut pieces = Vec::with_capacity(count);
    for index in 0..count {
        let start = u32at(plc, index * 4)? as usize;
        let end = u32at(plc, (index + 1) * 4)? as usize;
        let fc = u32at(plc, 4 * (count + 1) + index * 8 + 2)?;
        let compressed = fc & 0x4000_0000 != 0;
        if fc & 0x8000_0000 != 0 || (compressed && fc & 1 != 0) {
            return Err(FALLBACK.into());
        }
        let stride = if compressed { 1 } else { 2 };
        let offset = (fc & 0x3fff_ffff) as usize / if compressed { 2 } else { 1 };
        let size = end
            .checked_sub(start)
            .filter(|count| *count > 0)
            .and_then(|count| count.checked_mul(stride))
            .ok_or(FALLBACK)?;
        let limit = offset
            .checked_add(size)
            .filter(|end| *end <= word.len())
            .ok_or(FALLBACK)?;
        if offset < fib_end {
            return Err(FALLBACK.into());
        }
        pieces.push(Piece {
            text: start..end,
            bytes: offset..limit,
            compressed,
        });
    }
    let mut ranges = pieces.iter().map(|piece| &piece.bytes).collect::<Vec<_>>();
    ranges.sort_unstable_by_key(|range| range.start);
    if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return Err(FALLBACK.into());
    }
    Ok(pieces)
}

fn visible_unit(raw: u16) -> u16 {
    char::from_u32(u32::from(raw)).map_or(raw, |ch| doc_visible_character(ch) as u16)
}

fn replacement_unit(raw: u16, old: u16, new: u16, protected: bool) -> Result<u16> {
    let shown = visible_unit(raw);
    if shown != old || ((protected || raw < 32 || new < 32) && shown != new) {
        return Err(FALLBACK.into());
    }
    if surrogate_class(raw) != surrogate_class(new) {
        return Err(FALLBACK.into());
    }
    Ok(if shown == new { raw } else { new })
}

fn surrogate_class(unit: u16) -> u8 {
    match unit {
        0xd800..=0xdbff => 1,
        0xdc00..=0xdfff => 2,
        _ => 0,
    }
}

// Find a contiguous replacement using Unicode scalar boundaries. Word's
// character positions count UTF-16 units, including both halves of a pair.
fn paragraph_edit_span(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
    let mut before = old.chars();
    let mut after = new.chars();
    let mut prefix_bytes = 0;
    let mut prefix_units = 0;
    while let (Some(left), Some(right)) = (before.next(), after.next()) {
        if left != right {
            break;
        }
        prefix_bytes += left.len_utf8();
        prefix_units += left.len_utf16();
    }
    let old_tail = &old[prefix_bytes..];
    let new_tail = &new[prefix_bytes..];
    let suffix_units: usize = old_tail
        .chars()
        .rev()
        .zip(new_tail.chars().rev())
        .take_while(|(left, right)| left == right)
        .map(|(character, _)| character.len_utf16())
        .sum();
    let old_end = prefix_units + old_tail.encode_utf16().count() - suffix_units;
    let new_end = prefix_units + new_tail.encode_utf16().count() - suffix_units;
    (prefix_units..old_end, prefix_units..new_end)
}

fn remap_story_boundary(position: u32, edits: &[(Range<u32>, u32)]) -> Result<u32> {
    let mut displacement = 0i64;
    let mut previous = 0;
    for (removed, inserted) in edits {
        if removed.start < previous || removed.start > removed.end {
            return Err(FALLBACK.into());
        }
        previous = removed.end;
        if position < removed.start {
            break;
        }
        if position < removed.end {
            if position != removed.start {
                return Err(FALLBACK.into());
            }
            break;
        }
        displacement += i64::from(*inserted) - i64::from(removed.end - removed.start);
    }
    let changed = i64::from(position) + displacement;
    u32::try_from(changed)
        .ok()
        .filter(|&cp| cp <= i32::MAX as u32)
        .ok_or_else(|| FALLBACK.into())
}

fn remap_section_positions(plc: &mut [u8], edits: &[(Range<u32>, u32)]) -> Result<()> {
    if plc.len() < 20 || !(plc.len() - 4).is_multiple_of(16) || u32at(plc, 0)? != 0 {
        return Err(FALLBACK.into());
    }
    let entries = (plc.len() - 4) / 16;
    // CP zero always starts the main story, even for an insertion at zero.
    let mut replacements = Vec::with_capacity(entries);
    let mut previous = 0;
    for index in 1..=entries {
        // A section starts after its preceding mark. Insertions at that CP
        // belong to the new section, so track the mark on the left.
        let cp = u32at(plc, index * 4)?;
        let mut position = remap_story_boundary(cp, edits)?;
        if index < entries
            && let Ok(edit) = edits.binary_search_by_key(&cp, |(removed, _)| removed.start)
            && edits[edit].0.is_empty()
        {
            position = position.checked_sub(edits[edit].1).ok_or(FALLBACK)?;
        }
        if position <= previous {
            return Err(FALLBACK.into());
        }
        previous = position;
        replacements.push(position);
    }
    for (index, position) in replacements.into_iter().enumerate() {
        let offset = (index + 1) * 4;
        plc[offset..offset + 4].copy_from_slice(&position.to_le_bytes());
    }
    Ok(())
}

fn remap_bookmarks(
    word: &mut [u8],
    table: &mut Vec<u8>,
    fib: usize,
    story_end: u32,
    edits: &[(Range<u32>, u32)],
    annotations: bool,
) -> Result<()> {
    let indexes = if annotations {
        [37, 42, 43]
    } else {
        [21, 22, 23]
    };
    let pairs = indexes.map(|index| fib + 2 + index * 8);
    let read = |pair| -> Result<&[u8]> {
        let length = u32at(word, pair + 4)? as usize;
        if length == 0 {
            return Ok(&[]);
        }
        let offset = u32at(word, pair)? as usize;
        table
            .get(offset..)
            .and_then(|tail| tail.get(..length))
            .ok_or_else(|| FALLBACK.into())
    };
    let [names, starts, ends] = [read(pairs[0])?, read(pairs[1])?, read(pairs[2])?];
    if names.is_empty() && starts.is_empty() && ends.is_empty() {
        return Ok(());
    }
    if annotations {
        doc_comments::annotation_bookmarks(names, starts, ends, story_end as usize)?;
    }
    if starts.len() < 12 || !(starts.len() - 4).is_multiple_of(8) {
        return Err(FALLBACK.into());
    }
    let count = (starts.len() - 4) / 8;
    let cp_bytes = (count + 1) * 4;
    if ends.len() != cp_bytes
        || u16at(names, 0)? != 0xffff
        || usize::from(u16at(names, 2)?) != count
    {
        return Err(FALLBACK.into());
    }
    let remap =
        |data: &[u8]| -> Result<Vec<u8>> {
            let mut relocated = data.to_vec();
            let mut previous = 0;
            for index in 0..=count {
                let offset = index * 4;
                let cp = u32at(data, offset)?;
                if cp < previous
                    || (index < count && cp > story_end)
                    || (index == count
                        && if annotations {
                            cp <= story_end
                        } else {
                            cp != story_end + 1
                        })
                {
                    return Err(FALLBACK.into());
                }
                // The editor places markers swallowed by a replacement after the
                // inserted text, while markers at its start stay before it.
                let position =
                    if annotations {
                        let index = edits.partition_point(|(removed, _)| removed.end <= cp);
                        edits.get(index).map_or(cp, |(removed, _)| {
                            if removed.start < cp { removed.end } else { cp }
                        })
                    } else {
                        cp
                    };
                let mapped = remap_story_boundary(position, edits)?;
                relocated[offset..offset + 4].copy_from_slice(&mapped.to_le_bytes());
                previous = cp;
            }
            Ok(relocated)
        };
    let next_starts = remap(starts)?;
    let next_ends = remap(ends)?;
    let mut seen = vec![false; count];
    for index in 0..count {
        let end = usize::from(u16at(starts, cp_bytes + index * 4)?);
        let used = seen.get_mut(end).ok_or(FALLBACK)?;
        if *used
            || u32at(starts, index * 4)? > u32at(ends, end * 4)?
            || u32at(&next_starts, index * 4)? > u32at(&next_ends, end * 4)?
        {
            return Err(FALLBACK.into());
        }
        *used = true;
    }
    if annotations {
        let next_end = remap_story_boundary(story_end, edits)? as usize;
        doc_comments::annotation_bookmarks(names, &next_starts, &next_ends, next_end)?;
    }
    for (pair, data) in [pairs[1], pairs[2]]
        .into_iter()
        .zip([next_starts, next_ends])
    {
        let offset = u32::try_from(table.len()).map_err(|_| FALLBACK)?;
        table.extend(data);
        word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
    }
    Ok(())
}

#[test]
fn doc_remaps_section_positions_without_changing_section_descriptors() {
    let mut plc: Vec<_> = [0u32, 8, 14]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    plc.extend(0..24);
    let original = plc.clone();
    assert!(remap_section_positions(&mut plc, &[(7..9, 0)]).is_err());
    assert_eq!(plc, original);
    remap_section_positions(&mut plc, &[(0..0, 2), (10..12, 1)]).unwrap();
    assert_eq!(
        [
            u32at(&plc, 0).unwrap(),
            u32at(&plc, 4).unwrap(),
            u32at(&plc, 8).unwrap()
        ],
        [0, 10, 15]
    );
    assert_eq!(&plc[12..], &original[12..]);
}

#[test]
fn doc_story_boundary_remap_preserves_order_and_rejects_deleted_anchors() {
    let edits = [(2..2, 3), (5..7, 1)];
    assert_eq!(remap_story_boundary(0, &edits).unwrap(), 0);
    assert_eq!(remap_story_boundary(2, &edits).unwrap(), 5);
    assert_eq!(remap_story_boundary(5, &edits).unwrap(), 8);
    assert!(remap_story_boundary(6, &edits).is_err());
    assert_eq!(remap_story_boundary(7, &edits).unwrap(), 9);
    assert_eq!(remap_story_boundary(10, &edits).unwrap(), 12);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableMark {
    Cell,
    Row,
}

fn table_mark_at(rows: &[DocTableRow], cp: usize) -> Option<TableMark> {
    let row = rows.get(rows.partition_point(|row| row.end < cp))?;
    if row.end == cp {
        Some(TableMark::Row)
    } else {
        row.marks.binary_search(&cp).ok().map(|_| TableMark::Cell)
    }
}

fn editable_table_rows(word: &[u8], table: &[u8], data: &[u8]) -> Result<Vec<DocTableRow>> {
    let mut rows = Vec::new();
    read_doc_streams_with_table_rows(word, table, data, Some(&mut rows))?;
    Ok(rows)
}

#[derive(Default)]
struct CoveredTableText {
    ranges: Vec<Range<usize>>,
    suffixes: BTreeMap<usize, String>,
}

impl CoveredTableText {
    fn read(main: &[u16], rows: &[DocTableRow]) -> Self {
        let mut covered = Self::default();
        for row in rows {
            let mut column = 0;
            while column < row.marks.len() {
                let end = row.horizontal_end(column);
                if end > column + 1 {
                    let mark = row.marks[column];
                    let range = mark + 1..row.marks[end - 1] + 1;
                    let mut suffix = String::new();
                    for paragraph in main[range.clone()].split(|unit| matches!(unit, 7 | 13)) {
                        let text = doc_visible_text(&String::from_utf16_lossy(paragraph));
                        if !text.is_empty() {
                            suffix.push('\n');
                            suffix.push_str(&text);
                        }
                    }
                    covered.ranges.push(range);
                    covered.suffixes.insert(mark, suffix);
                }
                column = end;
            }
        }
        covered
    }

    fn contains(&self, cp: usize) -> bool {
        self.ranges
            .get(self.ranges.partition_point(|range| range.end <= cp))
            .is_some_and(|range| range.contains(&cp))
    }

    fn visible_text<'a>(&self, mark: usize, text: &'a str) -> Result<&'a str> {
        self.suffixes.get(&mark).map_or(Ok(text), |suffix| {
            text.strip_suffix(suffix).ok_or_else(|| FALLBACK.into())
        })
    }
}

fn update_paragraphs<'a>(
    word: &[u8],
    table: &[u8],
    fib: usize,
    main: &[u16],
    updated: &mut [u16],
    (has_notes, table_rows): (bool, &[DocTableRow]),
    mut paragraphs: impl Iterator<Item = (&'a Paragraph, &'a Paragraph)>,
) -> Result<()> {
    let covered = CoveredTableText::read(main, table_rows);
    let sections = doc_sections(word, table, fib + 2, main, &mut Vec::new())?;
    let mut ranges = sections
        .into_iter()
        .map(|(range, _)| range)
        .collect::<Vec<_>>();
    if ranges.is_empty() {
        ranges.push(0..main.len());
    }
    let mut sections = ranges.into_iter().peekable();
    let mut positions = Vec::new();
    while let Some(range) = sections.next() {
        let final_section = sections.peek().is_none();
        let mut fields = DocFields::default();
        let mut visible = main[range.clone()]
            .iter()
            .enumerate()
            .filter_map(|(index, &unit)| {
                let cp = range.start + index;
                if covered.contains(cp) {
                    return None;
                }
                let unit = if unit == 7 {
                    match table_mark_at(table_rows, cp) {
                        Some(TableMark::Row) => return None,
                        Some(TableMark::Cell) => 13,
                        None => unit,
                    }
                } else {
                    unit
                };
                fields
                    .visible(unit.into())
                    .filter(|_| !has_notes || unit != 0x02)
                    .map(|protected| (cp, unit, protected))
            })
            .peekable();
        loop {
            let (old, new) = paragraphs.next().ok_or(FALLBACK)?;
            positions.clear();
            let mut mark = usize::MAX;
            for (index, raw, protected) in visible.by_ref() {
                if raw == 13 {
                    mark = index;
                    break;
                }
                positions.push((index, raw, protected));
            }
            let old = covered.visible_text(mark, &old.text)?;
            let new = covered.visible_text(mark, &new.text)?;
            let changed = old != new;
            let mut units = old.encode_utf16().zip(new.encode_utf16());
            if changed {
                let (removed, inserted) = paragraph_edit_span(old, new);
                if removed.len() != inserted.len() {
                    return Err(FALLBACK.into());
                }
            }
            for &(index, raw, protected) in &positions {
                if changed {
                    let (before, after) = units.next().ok_or(FALLBACK)?;
                    updated[index] = replacement_unit(raw, before, after, protected)?;
                }
            }
            if changed && units.next().is_some() {
                return Err(FALLBACK.into());
            }
            // The last visible paragraph mark in the main story is a terminator.
            if mark == usize::MAX || (final_section && visible.peek().is_none()) {
                break;
            }
        }
        fields.finish()?;
    }
    if paragraphs.next().is_some() {
        return Err(FALLBACK.into());
    }
    Ok(())
}

fn compressed_text_byte(unit: u16) -> Option<u8> {
    if unit <= 0x7f || (0xa0..=0xff).contains(&unit) {
        return Some(unit as u8);
    }
    DOC_COMPRESSED_C1
        .iter()
        .position(|&mapped| mapped == unit)
        .map(|index| 0x80 + index as u8)
}

#[test]
fn doc_cell_text_edits_leave_binary_table_marks_untouched() {
    let text = "甲\u{7}乙\u{7}\u{7}後";
    let raw: Vec<_> = format!("{text}\r").encode_utf16().collect();
    let base = doc_paragraphs(&raw, true).unwrap();
    let (word, table) = initial_document_streams(&base, &PrintSettings::default()).unwrap();
    let (_, _, fib, _) = doc_fib(&word).unwrap();
    let row = doc_table_row(&raw, 4, &[0, 1200, 2400], |_| false).unwrap();
    let old = doc_paragraphs(&"甲\r乙\r後\r".encode_utf16().collect::<Vec<_>>(), true).unwrap();
    let new = doc_paragraphs(&"甲\r丙\r先\r".encode_utf16().collect::<Vec<_>>(), true).unwrap();
    let mut updated = raw.clone();
    update_paragraphs(
        &word,
        &table,
        fib,
        &raw,
        &mut updated,
        (false, &[row]),
        old.iter().zip(&new),
    )
    .unwrap();
    assert_eq!(
        String::from_utf16(&updated).unwrap(),
        "甲\u{7}丙\u{7}\u{7}先\r"
    );
}

#[test]
fn doc_merged_cell_text_edits_exclude_covered_content() {
    let raw: Vec<_> = "甲\u{7}裏\r隠\u{7}\u{7}後\r".encode_utf16().collect();
    let (word, table) = initial_document_streams(
        &doc_paragraphs(&raw, true).unwrap(),
        &PrintSettings::default(),
    )
    .unwrap();
    let (_, _, fib, _) = doc_fib(&word).unwrap();
    let mut row = doc_table_row(&raw, 6, &[0, 1200, 2400], |cp| cp == 3).unwrap();
    row.horizontal_merges.extend([(0, 2), (1, 1)]);
    let old = doc_paragraphs(&"甲\n裏\n隠\r後\r".encode_utf16().collect::<Vec<_>>(), true).unwrap();
    let new = doc_paragraphs(&"乙\n裏\n隠\r先\r".encode_utf16().collect::<Vec<_>>(), true).unwrap();
    let mut updated = raw.clone();
    update_paragraphs(
        &word,
        &table,
        fib,
        &raw,
        &mut updated,
        (false, std::slice::from_ref(&row)),
        old.iter().zip(&new),
    )
    .unwrap();
    assert_eq!(
        String::from_utf16(&updated).unwrap(),
        "乙\u{7}裏\r隠\u{7}\u{7}先\r"
    );
    let mut changed_covered = new;
    changed_covered[0].text = "乙\n表\n隠".into();
    assert!(
        update_paragraphs(
            &word,
            &table,
            fib,
            &raw,
            &mut updated,
            (false, &[row]),
            old.iter().zip(&changed_covered)
        )
        .is_err()
    );
}

#[test]
fn doc_edit_span_keeps_surrogate_pairs_intact() {
    assert_eq!(paragraph_edit_span("甲😀末", "甲😁末"), (1..3, 1..3));
    assert_eq!(paragraph_edit_span("😀末", "😀増😀末"), (2..2, 2..5));
    assert_eq!(paragraph_edit_span("同じ😀", "同じ😀"), (4..4, 4..4));
}

#[test]
fn legacy_doc_hyphens_keep_visible_text_and_original_codes() {
    let text = "A\u{1e}B\u{1f}C\u{13} EQ \\o(\\s\\up 10(かわ),川)\u{14}川\u{15}\r";
    let paragraphs = doc_paragraphs(&text.encode_utf16().collect::<Vec<_>>(), true).unwrap();
    assert_eq!(paragraphs[0].text, "A\u{2011}B\u{ad}C川");
    let fields = doc_ruby_fields(text);
    assert_eq!(fields.len(), 1);
    assert_eq!(&paragraphs[0].text[fields[0].0.clone()], "川");
    assert_eq!(replacement_unit(0x1e, 0x2011, 0x2011, false).unwrap(), 0x1e);
    assert_eq!(replacement_unit(0x1f, 0xad, 0xad, false).unwrap(), 0x1f);
}

#[test]
fn legacy_doc_ruby_distinguishes_both_distribution_styles() {
    use crate::formats::word_runs::RubyAlignment;

    let original = "前😀\u{13} EQ \\* jc1 \\* hps10 \\o\\ad(\\s\\up 9(ねこ),猫)\u{14}猫\u{15}後";
    let paragraphs = [Paragraph {
        text: original.into(),
        style: Style::default(),
        format: ParagraphFormat::default(),
        page_break_before: false,
    }];
    let (mut word, table) = initial_document_streams(&paragraphs, &PrintSettings::default()).unwrap();
    let before = read_doc_streams(&word, &table, &[]).unwrap();
    let mut readings = docx::body_ruby_readings(&before).unwrap();
    assert_eq!(readings[0].alignment, RubyAlignment::DistributeLetter);
    assert_eq!(before.text(), "前😀猫後");
    readings[0].alignment = RubyAlignment::DistributeSpace;
    readings[0].size = Some(12);
    let units: Vec<_> = format!("{original}\r").encode_utf16().collect();
    let piece = Piece {
        text: 0..units.len(),
        bytes: 1024..1024 + 2 * units.len(),
        compressed: false,
    };
    update_ruby_instructions(&mut word, &[piece], &units, 0..units.len(), &readings).unwrap();

    let saved = read_doc_streams(&word, &table, &[]).unwrap();
    assert_eq!(docx::body_ruby_readings(&saved).unwrap(), readings);
    assert_eq!(saved.text(), before.text());
    let modern = docx::read(docx::write(&saved).unwrap()).unwrap();
    assert_eq!(docx::body_ruby_readings(&modern).unwrap(), readings);
}

#[test]
fn doc_appends_unicode_paragraphs_to_an_external_word_document() {
    let source = include_bytes!("../../../research/compatibility-fixtures/apache-poi/simple.doc");
    let path = std::env::temp_dir().join(format!("wxele-doc-append-{}.doc", std::process::id()));
    std::fs::write(&path, source).unwrap();
    let mut doc = crate::formats::open(&path).unwrap();
    let original = doc.clone();
    let original_text = doc.text();
    let blank = format!("{original_text}\n");
    doc.set_text_edit(&blank, Some(original_text.len()..original_text.len()));
    let edited = format!("{blank}東京 🦀\n한글 Tiếng Việt");
    doc.set_text_edit(&edited, Some(blank.len()..blank.len()));
    let result = crate::formats::save(&mut doc, &path);
    let reopened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    result.unwrap();
    assert_eq!(reopened.text(), edited);
    assert_eq!(reopened.print, original.print);
    let (Content::Text(before), Content::Text(after)) = (&original.content, &reopened.content)
    else {
        panic!("expected text");
    };
    assert!(after.starts_with(before));
}

#[test]
fn doc_resizes_an_external_word_document_with_cached_layout() {
    let source = include_bytes!("../../../research/compatibility-fixtures/apache-poi/simple.doc");
    let input = std::env::temp_dir().join(format!("wxele-doc-source-{}.doc", new_chart_id()));
    let output = std::env::temp_dir().join(format!("wxele-doc-roundtrip-{}.doc", new_chart_id()));
    std::fs::write(&input, source).unwrap();
    let mut document = crate::formats::open(&input).unwrap();
    let expected = format!("日本語😀 {}", document.text());
    assert!(document.set_text_edit(&expected, Some(0..0)));
    crate::formats::save(&mut document, &output).unwrap();
    assert_eq!(crate::formats::open(&output).unwrap().text(), expected);
    assert_eq!(std::fs::read(&input).unwrap(), source);
    let mut saved = cfb::open(&output).unwrap();
    let word = compound_stream(&mut saved, "/WordDocument").unwrap();
    let (_, _, fib, _) = doc_fib(&word).unwrap();
    for index in [30, 55, 63, 64, 86, 90] {
        assert_eq!(u32at(&word, fib + 6 + index * 8).unwrap(), 0);
    }
    assert_ne!(u32at(&word, fib + 6 + 87 * 8).unwrap(), 0);
    drop(saved);
    let mut document = crate::formats::open(&input).unwrap();
    let original = document.text();
    let expected = original.replace("simple", "日本語 🦀");
    assert_ne!(original, expected);
    assert_eq!(
        original.encode_utf16().count(),
        expected.encode_utf16().count()
    );
    assert!(document.set_text_edit(&expected, None));
    crate::formats::save(&mut document, &output).unwrap();
    assert_eq!(crate::formats::open(&output).unwrap().text(), expected);
    assert_eq!(std::fs::read(&input).unwrap(), source);
    std::fs::remove_file(input).unwrap();
    std::fs::remove_file(output).unwrap();
}

#[test]
fn doc_resizes_unicode_paragraphs_and_preserves_formatting() {
    let input = std::env::temp_dir().join(format!("wxele-plain-{}.doc", new_chart_id()));
    let output = std::env::temp_dir().join(format!("wxele-resized-{}.doc", new_chart_id()));
    let text: Vec<_> = "元の文😀\u{13} PAGE \u{14}7\u{15}\u{13} EQ \\o(\\s\\up 10(かわ),川)\u{14}川\u{15}\r次の段落\r"
        .encode_utf16()
        .collect();
    let header: Vec<_> = "\u{13} EQ \\o(\\s\\up 10(やま),山)\u{14}山\u{15}\r\r\r"
        .encode_utf16()
        .collect();
    let header_count = header.len() as u32;
    let mut word = vec![0; 512];
    word[..2].copy_from_slice(&0xa5ecu16.to_le_bytes());
    word[34..36].copy_from_slice(&22u16.to_le_bytes());
    word[48..52].copy_from_slice(&(text.len() as u32).to_le_bytes());
    word[56..60].copy_from_slice(&header_count.to_le_bytes());
    word[124..126].copy_from_slice(&34u16.to_le_bytes());
    let mut descriptor = vec![0; 8];
    descriptor[2..6].copy_from_slice(&512u32.to_le_bytes());
    let clx = encode_clx(
        Vec::new(),
        &[],
        vec![0, text.len() as u32 + header_count + 1],
        descriptor,
    )
    .unwrap();
    let mut offsets = [0u32; 14];
    offsets[8..13].fill(header_count - 1);
    offsets[13] = header_count;
    let mut table: Vec<_> = offsets.into_iter().flat_map(u32::to_le_bytes).collect();
    word[218..222].copy_from_slice(&(table.len() as u32).to_le_bytes());
    let section_pair = 126 + 6 * 8;
    word[section_pair..section_pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
    word[section_pair + 4..section_pair + 8].copy_from_slice(&20u32.to_le_bytes());
    let mut section = [0; 20];
    section[4..8].copy_from_slice(&(text.len() as u32).to_le_bytes());
    section[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
    table.extend(section);
    let field_pair = 126 + 16 * 8;
    word[field_pair..field_pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
    word[field_pair + 4..field_pair + 8].copy_from_slice(&40u32.to_le_bytes());
    let positions: Vec<_> = text
        .iter()
        .enumerate()
        .filter_map(|(cp, &unit)| matches!(unit, 0x13..=0x15).then_some(cp as u32))
        .collect();
    table.extend(
        positions
            .into_iter()
            .chain([text.len() as u32])
            .flat_map(u32::to_le_bytes),
    );
    let field_records = [0x13, 33, 0x14, 0, 0x15, 0, 0x13, 49, 0x14, 0, 0x15, 0];
    table.extend(field_records);
    let mut bookmark_name: Vec<_> = [0xffffu16, 1, 0, 2]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    bookmark_name.extend("絵字".encode_utf16().flat_map(u16::to_le_bytes));
    let bookmark_limit = text.len() as u32 + header_count + 1;
    let bookmark_start: Vec<_> = [3u32, bookmark_limit, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let bookmark_end: Vec<_> = [5u32, bookmark_limit]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    for (index, data) in (21..=23).zip([&bookmark_name, &bookmark_start, &bookmark_end]) {
        let pair = 126 + index * 8;
        word[pair..pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[pair + 4..pair + 8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        table.extend_from_slice(data);
    }
    let assoc_pair = 126 + 32 * 8;
    let mut association: Vec<_> = [0xffffu16, 18, 0]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    association.resize(42, 0);
    word[assoc_pair..assoc_pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
    word[assoc_pair + 4..assoc_pair + 8].copy_from_slice(&(association.len() as u32).to_le_bytes());
    table.extend_from_slice(&association);
    append_clx(&mut word, &mut table, 124, clx).unwrap();
    word.extend(text.into_iter().flat_map(u16::to_le_bytes));
    word.extend(
        header
            .iter()
            .chain(&[13])
            .flat_map(|unit| unit.to_le_bytes()),
    );
    let character_pair = 126 + 12 * 8;
    word[character_pair..character_pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
    word[character_pair + 4..character_pair + 8].copy_from_slice(&12u32.to_le_bytes());
    let text_end = word.len() as u32;
    table.extend([512, text_end, 2].into_iter().flat_map(u32::to_le_bytes));
    let mut page = [0; 512];
    for (slot, fc) in page.chunks_exact_mut(4).zip([512, 518, 522, text_end]) {
        slot.copy_from_slice(&fc.to_le_bytes());
    }
    page[17] = 250;
    page[500..504].copy_from_slice(&[3, 0x35, 0x08, 1]); // sprmCFBold
    page[511] = 3;
    word.resize(1024, 0);
    word.extend(page);
    let paragraph_pair = 126 + 13 * 8;
    word[paragraph_pair..paragraph_pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
    word[paragraph_pair + 4..paragraph_pair + 8].copy_from_slice(&12u32.to_le_bytes());
    let paragraph_ends: Vec<_> = word[512..text_end as usize - 2]
        .chunks_exact(2)
        .enumerate()
        .filter_map(|(cp, bytes)| (bytes == [13, 0]).then_some(514 + cp as u32 * 2))
        .collect();
    assert_eq!(paragraph_ends.len(), 5);
    table.extend(
        [512, *paragraph_ends.last().unwrap(), 3]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    let mut page = [0; 512];
    for (slot, fc) in page
        .chunks_exact_mut(4)
        .zip([512].into_iter().chain(paragraph_ends))
    {
        slot.copy_from_slice(&fc.to_le_bytes());
    }
    page[24] = 250;
    page[500..506].copy_from_slice(&[3, 0, 0, 0x03, 0x24, 1]); // sprmPJc
    page[511] = 5;
    word.extend(page);
    let size = word.len() as u32;
    word[36..40].copy_from_slice(&size.to_le_bytes());
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("/WordDocument")
        .unwrap()
        .write_all(&word)
        .unwrap();
    file.create_stream("/0Table")
        .unwrap()
        .write_all(&table)
        .unwrap();
    std::fs::write(&input, file.into_inner().into_inner()).unwrap();
    let original = std::fs::read(&input).unwrap();
    let mut document = crate::formats::open(&input).unwrap();
    assert!(document.set_text_edit("日本語を追加😀7川\n次の段落", Some(0.."元の文".len())));
    let prefix = "日本語を追加😀7川\n".len();
    assert!(document.set_text_edit(
        "日本語を追加😀7川\n短",
        Some(prefix..prefix + "次の段落".len())
    ));
    let desired_ruby = docx::body_ruby_markup(&document).unwrap();
    let desired_characters = normalized_characters(&docx::write(&document).unwrap()).unwrap();
    assert!(desired_characters.iter().any(|(range, run)| {
        range == &("日本語を追加".len().."日本語を追加😀".len())
            && run.properties != doc_character_grid::RunProperties::default()
    }));
    assert_eq!(desired_ruby.len(), 1);
    assert_eq!(desired_ruby[0].1, "日本語を追加😀7".encode_utf16().count());
    crate::formats::save(&mut document, &output).unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    let Content::Text(paragraphs) = &reopened.content else {
        panic!()
    };
    assert_eq!(
        paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>(),
        ["日本語を追加😀7川", "短"]
    );
    assert_eq!(docx::body_ruby_markup(&reopened).unwrap(), desired_ruby);
    assert_eq!(paragraphs[0].format.alignment, ParagraphAlignment::Center);
    assert_eq!(
        normalized_characters(&docx::write(&reopened).unwrap()).unwrap(),
        desired_characters
    );
    assert_eq!(std::fs::read(&input).unwrap(), original);
    let mut saved = cfb::open(&output).unwrap();
    let mut word = Vec::new();
    saved
        .open_stream("/WordDocument")
        .unwrap()
        .read_to_end(&mut word)
        .unwrap();
    let mut table = Vec::new();
    saved
        .open_stream("/0Table")
        .unwrap()
        .read_to_end(&mut table)
        .unwrap();
    let (_, _, fib, main_end) = doc_fib(&word).unwrap();
    let end = main_end as usize + header.len() + 1;
    let pieces = pieces(&word, &table, fib, end).unwrap();
    let units = main_units(&word, &pieces, end);
    assert_eq!(&units[main_end as usize..end - 1], header);
    let field = u32at(&word, field_pair).unwrap() as usize;
    assert_eq!(
        u32at(&table, field).unwrap(),
        "日本語を追加😀".encode_utf16().count() as u32
    );
    assert_eq!(&table[field + 28..field + 40], field_records);
    let bookmark_names = u32at(&word, 126 + 21 * 8).unwrap() as usize;
    let bookmark_start = u32at(&word, 126 + 22 * 8).unwrap() as usize;
    let bookmark_end = u32at(&word, 126 + 23 * 8).unwrap() as usize;
    assert_eq!(
        &table[bookmark_names..bookmark_names + bookmark_name.len()],
        bookmark_name
    );
    assert_eq!(u32at(&table, bookmark_start).unwrap(), 6);
    assert_eq!(u32at(&table, bookmark_end).unwrap(), 8);
    assert_eq!(u32at(&table, bookmark_start + 4).unwrap(), end as u32);
    assert_eq!(u32at(&table, bookmark_end + 4).unwrap(), end as u32);
    assert_eq!(&units[6..8], "😀".encode_utf16().collect::<Vec<_>>());
    let assoc = u32at(&word, assoc_pair).unwrap() as usize;
    assert_eq!(&table[assoc..assoc + association.len()], association);
    drop(saved);
    std::fs::remove_file(input).unwrap();
    std::fs::remove_file(output).unwrap();
}

#[test]
fn doc_compressed_text_round_trips_all_bytes() {
    for byte in 0..=u8::MAX {
        assert_eq!(compressed_text_byte(compressed_text_unit(byte)), Some(byte));
    }
    assert_eq!(compressed_text_unit(0x80), 0x20ac);
    assert_eq!(compressed_text_unit(0x8e), 0x017d);
    assert_eq!(compressed_text_unit(0x92), 0x2019);
    assert_eq!(compressed_text_byte(0x0080), None);
}

fn main_units(word: &[u8], pieces: &[Piece], main_end: usize) -> Vec<u16> {
    let mut main = Vec::with_capacity(main_end);
    for piece in pieces
        .iter()
        .take_while(|piece| piece.text.start < main_end)
    {
        let count = piece.text.end.min(main_end) - piece.text.start;
        let data = &word[piece.bytes.clone()];
        if piece.compressed {
            main.extend(data[..count].iter().copied().map(compressed_text_unit));
        } else {
            main.extend(
                data[..count * 2]
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
            );
        }
    }
    main
}

fn update_text(
    word: &mut [u8],
    table: &[u8],
    data: &[u8],
    old: &[Paragraph],
    new: &[Paragraph],
    has_notes: bool,
) -> Result<()> {
    let (flags, _, fib, main_end) = doc_fib(word)?;
    let main_end = main_end as usize;
    if flags & 0x8100 != 0 || main_end > 128 * 1024 * 1024 {
        return Err(FALLBACK.into());
    }
    let pieces = pieces(word, table, fib, main_end)?;
    let main = main_units(word, &pieces, main_end);
    if old.len() != new.len() {
        return Err(FALLBACK.into());
    }
    let mut updated = main.clone();
    let table_rows = if main.contains(&7) {
        editable_table_rows(word, table, data)?
    } else {
        Vec::new()
    };
    update_paragraphs(
        word,
        table,
        fib,
        &main,
        &mut updated,
        (has_notes, &table_rows),
        old.iter().zip(new),
    )?;
    for piece in pieces
        .iter()
        .take_while(|piece| piece.text.start < main_end)
    {
        let range = piece.text.start..piece.text.end.min(main_end);
        if main[range.clone()] == updated[range.clone()] {
            continue;
        }
        if piece.compressed {
            for (byte, (&before, &after)) in word[piece.bytes.clone()]
                .iter_mut()
                .zip(main[range.clone()].iter().zip(&updated[range]))
            {
                if before != after {
                    *byte = compressed_text_byte(after).ok_or(
                        "旧 DOC の圧縮本文で表現できない文字です。DOCX で保存してください。",
                    )?;
                }
            }
            continue;
        }
        for (pair, unit) in word[piece.bytes.clone()]
            .chunks_exact_mut(2)
            .zip(&updated[range])
        {
            pair.copy_from_slice(&unit.to_le_bytes());
        }
    }
    Ok(())
}

fn relocate_character_runs(
    runs: Vec<(Range<usize>, Vec<u8>)>,
    pieces: &[Piece],
    story_end: usize,
    new_fc: usize,
    edits: &[(Range<u32>, u32)],
) -> Result<Vec<(Range<usize>, Vec<u8>)>> {
    let mut logical: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    for piece in pieces
        .iter()
        .take_while(|piece| piece.text.start < story_end)
    {
        let stride = if piece.compressed { 1 } else { 2 };
        let fc_start = piece.bytes.start;
        let fc_end = fc_start + (piece.text.end.min(story_end) - piece.text.start) * stride;
        let first = runs.partition_point(|(range, _)| range.end <= fc_start);
        let mut cursor = fc_start;
        for (range, properties) in &runs[first..] {
            if range.start >= fc_end {
                break;
            }
            let start = range.start.max(fc_start);
            let end = range.end.min(fc_end);
            if start != cursor || !((end - fc_start).is_multiple_of(stride)) {
                return Err(FALLBACK.into());
            }
            let from = piece.text.start + (start - fc_start) / stride;
            let to = piece.text.start + (end - fc_start) / stride;
            if let Some((previous, style)) = logical.last_mut()
                && *style == *properties
            {
                previous.end = to;
            } else {
                logical.push((from..to, properties.clone()));
            }
            cursor = end;
        }
        if cursor != fc_end {
            return Err(FALLBACK.into());
        }
    }
    let mut relocated = Vec::with_capacity(logical.len());
    let mut cursor = new_fc;
    for (range, properties) in logical {
        let end = new_fc + remap_story_boundary(range.end as u32, edits)? as usize * 2;
        if cursor < end {
            relocated.push((cursor..end, properties));
        }
        cursor = end;
    }
    Ok(relocated)
}

fn relocated_paragraph_ends(
    story: &[u16],
    main_end: usize,
    pieces: &[Piece],
    new_start: usize,
    edits: &[(Range<u32>, u32)],
    table_rows: &[DocTableRow],
) -> Result<Vec<(usize, usize)>> {
    let mut ends = Vec::new();
    let mut fields = DocFields::default();
    let mut last = 0;
    for (cp, &unit) in story.iter().enumerate() {
        let Some(protected) = fields.visible(unit.into()) else {
            continue;
        };
        let table_mark = unit == 7 && table_mark_at(table_rows, cp).is_some();
        if unit == 7 && !table_mark {
            return Err(FALLBACK.into());
        }
        if !table_mark && unit != 13 && (unit != 12 || cp >= main_end) {
            continue;
        }
        if protected {
            return Err(FALLBACK.into());
        }
        let index = pieces.partition_point(|piece| piece.text.end <= cp);
        let piece = pieces.get(index).ok_or(FALLBACK)?;
        let stride = if piece.compressed { 1 } else { 2 };
        let old_end = piece.bytes.start + (cp + 1 - piece.text.start) * stride;
        let new_end = new_start + (remap_story_boundary(cp as u32, edits)? as usize + 1) * 2;
        ends.push((old_end, new_end));
        last = cp + 1;
    }
    fields.finish()?;
    if last != story.len() {
        return Err(FALLBACK.into());
    }
    Ok(ends)
}

#[test]
fn doc_cell_resize_relocates_papx_for_cell_and_row_marks() {
    let story: Vec<_> = "A\u{7}B\u{7}\u{7}Z\r".encode_utf16().collect();
    let row = doc_table_row(&story, 4, &[0, 1200, 2400], |_| false).unwrap();
    let pieces = [Piece {
        text: 0..story.len(),
        bytes: 100..100 + story.len(),
        compressed: true,
    }];
    let ends =
        relocated_paragraph_ends(&story, story.len(), &pieces, 200, &[(2..3, 3)], &[row]).unwrap();
    assert_eq!(ends, [(102, 204), (104, 212), (105, 214), (107, 218)]);
}

fn prepare_resize_tables(
    word: &mut [u8],
    table: &mut [u8],
    fib: usize,
    has_comments: bool,
) -> Result<()> {
    let fields = usize::from(u16at(word, fib)?);
    for index in 0..fields {
        let pair = fib + 2 + index * 8;
        // Pair 87 is the last-saved FILETIME, not a stream reference.
        if matches!(index, 0..=3 | 6 | 11..=13 | 15..=17 | 21..=23 | 27..=29 | 31..=33 | 46..=47 | 71 | 87)
            || (has_comments && matches!(index, 4 | 5 | 19 | 36 | 37 | 42 | 43 | 112))
        {
            continue;
        }
        let length = u32at(word, pair + 4)? as usize;
        if length == 0 {
            continue;
        }
        // An empty Tcg contains only its version and terminator.
        if index == 24 && length == 2 {
            let offset = u32at(word, pair)? as usize;
            if table
                .get(offset..)
                .is_some_and(|tail| tail.starts_with(&[0xff, 0x40]))
            {
                continue;
            }
        }
        // The last selection and the layout, numbering and proofing caches
        // refer to the previous body. Word can recreate them when needed.
        if matches!(index, 8 | 30 | 55 | 63..=68 | 86 | 90 | 93) {
            word[pair..pair + 8].fill(0);
        } else {
            return Err(FALLBACK.into());
        }
    }
    if let Some(range) = doc_dop_range(word, table.len(), fib + 2)? {
        let dop = &mut table[range];
        if let Some(flags) = dop.get_mut(4) {
            *flags &= !0xc0; // fSplAllDone, fSplAllClean (DopBase).
        }
        if let Some(flags) = dop.get_mut(410) {
            *flags &= !0x60; // fGramAllDone, fGramAllClean (Dop97).
        }
    }
    Ok(())
}

fn relocate_note_references(
    word: &mut [u8],
    table: &mut Vec<u8>,
    pair: usize,
    main: &[u16],
    next: &[u16],
    edits: &[(Range<u32>, u32)],
) -> Result<()> {
    let length = u32at(word, pair + 4)? as usize;
    if length == 0 {
        return Ok(());
    }
    let offset = u32at(word, pair)? as usize;
    let mut refs = table
        .get(offset..)
        .and_then(|bytes| bytes.get(..length))
        .filter(|bytes| bytes.len() >= 10 && (bytes.len() - 4).is_multiple_of(6))
        .ok_or(FALLBACK)?
        .to_vec();
    let count = (refs.len() - 4) / 6;
    let mut previous = None;
    for index in 0..count {
        let offset = index * 4;
        let cp = u32at(&refs, offset)?;
        let mapped = remap_story_boundary(cp, edits)?;
        let automatic = u16at(&refs, (count + 1) * 4 + index * 2)? != 0;
        let mark = main.get(cp as usize).copied().ok_or(FALLBACK)?;
        let supported = if automatic {
            mark == 0x02
        } else {
            doc_footnotes::plain_custom_mark(mark).is_some()
        };
        if !supported
            || next.get(mapped as usize) != Some(&mark)
            || previous.is_some_and(|last| last >= mapped)
        {
            return Err(FALLBACK.into());
        }
        refs[offset..offset + 4].copy_from_slice(&mapped.to_le_bytes());
        previous = Some(mapped);
    }
    // The final CP in a note reference table is ignored by readers.
    let offset = u32::try_from(table.len()).map_err(|_| FALLBACK)?;
    table.extend(refs);
    word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
    Ok(())
}

fn relocate_comment_references(
    word: &mut [u8],
    table: &mut Vec<u8>,
    pair: usize,
    main: &[u16],
    next: &[u16],
    edits: &[(Range<u32>, u32)],
) -> Result<()> {
    let offset = u32at(word, pair)? as usize;
    let length = u32at(word, pair + 4)? as usize;
    let mut references = table
        .get(offset..)
        .and_then(|tail| tail.get(..length))
        .filter(|bytes| bytes.len() >= 38 && (bytes.len() - 4).is_multiple_of(34))
        .ok_or(FALLBACK)?
        .to_vec();
    let count = (references.len() - 4) / 34;
    let mut previous = None;
    for index in 0..count {
        let offset = index * 4;
        let cp = u32at(&references, offset)?;
        let mapped = remap_story_boundary(cp, edits)?;
        if main.get(cp as usize) != Some(&0x05)
            || next.get(mapped as usize) != Some(&0x05)
            || previous.is_some_and(|last| last >= mapped)
            // An insertion at the start of the first run or just after a
            // reference could inherit that reference's special character formatting.
            || edits.iter().any(|(removed, inserted)| {
                *inserted != 0
                    && ((cp == 0 && removed.start == 0) || removed.start == cp + 1)
            })
        {
            return Err(FALLBACK.into());
        }
        references[offset..offset + 4].copy_from_slice(&mapped.to_le_bytes());
        previous = Some(mapped);
    }
    // The last CP is ignored. Keep the parallel comment metadata intact.
    let offset = u32::try_from(table.len()).map_err(|_| FALLBACK)?;
    table.extend(references);
    word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
    Ok(())
}

fn resize_main_story(
    word: &mut Vec<u8>,
    table: &mut Vec<u8>,
    (data, has_tables): (&[u8], bool),
    old: &[Paragraph],
    new: &[Paragraph],
) -> Result<()> {
    let (flags, lw, fib, main_end) = doc_fib(word)?;
    let appended = if new.len() > old.len() {
        new.strip_prefix(old).ok_or(FALLBACK)?
    } else if new.len() == old.len() {
        &[]
    } else {
        return Err(FALLBACK.into());
    };
    if flags & 0x8100 != 0 {
        return Err(FALLBACK.into());
    }
    let table_rows = if has_tables {
        let rows = editable_table_rows(word, table, data)?;
        if rows.is_empty() || !appended.is_empty() {
            return Err(FALLBACK.into());
        }
        rows
    } else {
        Vec::new()
    };
    // Comment text positions are story-relative. Point references in the
    // main story can move without rewriting annotation bookmark ranges.
    let comments = if u32at(word, lw + 2 + 7 * 4)? != 0 {
        let unsupported =
            "コメント付きの旧 DOC では、この本文編集を保存できません。DOCX で保存してください。";
        let comments =
            doc_comments::Comments::read(word, table, fib + 2, lw + 2, main_end as usize)
                .ok()
                .flatten()
                .filter(doc_comments::Comments::has_complete_anchors)
                .ok_or(unsupported)?;
        Some(comments)
    } else {
        None
    };
    prepare_resize_tables(word, table, fib, comments.is_some())?;
    for index in [9, 10] {
        if u32at(word, lw + 2 + index * 4)? != 0 {
            return Err(FALLBACK.into());
        }
    }
    let header = DocHeaderStories::read(word, table, fib + 2, lw + 2, main_end)?;
    if header.is_none() && u32at(word, lw + 22)? != 0 {
        return Err(FALLBACK.into());
    }
    use crate::formats::word_notes::NoteKind;
    let note_story = |kind, length| -> Result<_> {
        let notes = doc_footnotes::Notes::read(word, table, fib + 2, lw + 2, main_end, kind)?;
        if notes.is_some() != (length != 0) {
            return Err(FALLBACK.into());
        }
        Ok(notes)
    };
    let mut footnotes = note_story(NoteKind::Footnote, u32at(word, lw + 18)?)?;
    let mut endnotes = note_story(NoteKind::Endnote, u32at(word, lw + 34)?)?;
    let has_notes = footnotes.is_some() || endnotes.is_some();
    let story_end = [
        main_end,
        header.as_ref().map_or(0, |header| header.end),
        footnotes.as_ref().map_or(0, |notes| notes.end as u32),
        endnotes.as_ref().map_or(0, |notes| notes.end as u32),
        comments.as_ref().map_or(0, |comments| comments.end as u32),
    ]
    .into_iter()
    .max()
    .unwrap();
    let descriptors = doc_piece_table(word, table, fib)?;
    let final_cp = u32at(descriptors.plc, descriptors.count * 4)?;
    if !descriptors.groups.is_empty()
        || !(final_cp == story_end
            || story_end > main_end && final_cp.checked_sub(1) == Some(story_end))
        || descriptors.plc[(descriptors.count + 1) * 4..]
            .chunks_exact(8)
            .any(|pcd| pcd[6..8] != [0, 0])
    {
        return Err(FALLBACK.into());
    }
    let original_pieces = pieces(word, table, fib, final_cp as usize)?;
    let original = main_units(word, &original_pieces, final_cp as usize);
    let (main, tail) = original.split_at(main_end as usize);
    let covered = CoveredTableText::read(main, &table_rows);
    let mut shown_notes = Vec::new();
    if has_notes && main.contains(&0x28) {
        use doc_character_grid::{FontTable, RunProperties, Runs};
        let properties = Runs::read(word, table, fib + 2)?;
        let fonts = FontTable::read(word, table, fib + 2)?;
        let mut runs = Vec::new();
        for piece in &original_pieces {
            properties.map_piece(
                piece.bytes.clone(),
                piece.text.start,
                if piece.compressed { 1 } else { 2 },
                RunProperties::default(),
                &mut runs,
            );
        }
        shown_notes.clone_from(&original);
        for notes in [&mut footnotes, &mut endnotes].into_iter().flatten() {
            notes.mark(
                &mut shown_notes,
                &mut Vec::new(),
                |cp| RunProperties::symbol_at(&runs, cp),
                &fonts,
            )?;
            notes.restore_custom_marks(&mut shown_notes);
        }
    }
    let shown_unit = |cp, unit| shown_notes.get(cp).copied().unwrap_or(unit);
    let mut next = Vec::with_capacity(original.len());
    let mut edits = Vec::new();
    let mut fields = DocFields::default();
    let mut visible = main.iter().enumerate().filter_map(|(cp, &unit)| {
        if covered.contains(cp) {
            return None;
        }
        if unit == 7 && table_mark_at(&table_rows, cp) == Some(TableMark::Row) {
            return None;
        }
        fields
            .visible(unit.into())
            .filter(|_| !has_notes || unit != 0x02)
            .map(|protected| (cp, unit, protected))
    });
    let mut raw_start = 0;
    let mut positions = Vec::new();
    for (old, new) in old.iter().zip(new) {
        positions.clear();
        let (end, mark, protected) = loop {
            let entry = visible.next().ok_or(FALLBACK)?;
            if matches!(entry.1, 12 | 13)
                || entry.1 == 7 && table_mark_at(&table_rows, entry.0) == Some(TableMark::Cell)
            {
                break entry;
            }
            positions.push(entry);
        };
        let old = covered.visible_text(end, &old.text)?;
        let new = covered.visible_text(end, &new.text)?;
        if protected
            || positions
                .iter()
                .map(|&(cp, unit, _)| visible_unit(shown_unit(cp, unit)))
                .ne(old.encode_utf16())
        {
            return Err(FALLBACK.into());
        }
        if old == new {
            next.extend_from_slice(&main[raw_start..=end]);
        } else {
            let (removed, inserted) = paragraph_edit_span(old, new);
            let mut from = positions.get(removed.start).map_or(end, |&(cp, _, _)| cp);
            let to = if removed.is_empty() {
                // A visible field result has no editable insertion point before it.
                // Insert after the preceding plain character, before the field opens.
                if positions.get(removed.start).is_some_and(|entry| entry.2) {
                    from = if let Some(previous) = removed.start.checked_sub(1) {
                        let (cp, _, protected) = positions[previous];
                        if protected {
                            return Err(FALLBACK.into());
                        }
                        cp + 1
                    } else {
                        raw_start
                    };
                }
                from
            } else {
                let changed = &positions[removed];
                if changed
                    .iter()
                    .enumerate()
                    .any(|(offset, &(cp, unit, protected))| {
                        cp != from + offset
                            || protected
                            || shown_unit(cp, unit) != unit
                            || (unit < 32 && !matches!(unit, 9 | 11))
                    })
                {
                    return Err(FALLBACK.into());
                }
                from + changed.len()
            };
            next.extend_from_slice(&main[raw_start..from]);
            for unit in new.encode_utf16().skip(inserted.start).take(inserted.len()) {
                next.push(match unit {
                    10 => 11,
                    9 | 32.. => unit,
                    _ => return Err(FALLBACK.into()),
                });
            }
            edits.push((from as u32..to as u32, inserted.len() as u32));
            next.extend_from_slice(&main[to..end]);
            next.push(mark);
        }
        raw_start = end + 1;
    }
    if visible.next().is_some()
        || main[raw_start..].iter().enumerate().any(|(offset, &unit)| {
            let cp = raw_start + offset;
            !covered.contains(cp)
                && (unit != 7 || table_mark_at(&table_rows, cp) != Some(TableMark::Row))
        })
    {
        return Err(FALLBACK.into());
    }
    next.extend_from_slice(&main[raw_start..]);
    fields.finish()?;
    let mut appended_marks = Vec::new();
    if !appended.is_empty() {
        // Keep existing anchors in the old body and append after its final
        // paragraph mark. New marks inherit the last paragraph's properties.
        if next.last() != Some(&13) {
            return Err(FALLBACK.into());
        }
        for paragraph in appended {
            for unit in paragraph.text.encode_utf16() {
                next.push(match unit {
                    10 => 11,
                    9 | 32.. => unit,
                    _ => return Err(FALLBACK.into()),
                });
            }
            next.push(13);
            appended_marks.push(next.len());
        }
        let added = u32::try_from(next.len() - main.len()).map_err(|_| FALLBACK)?;
        edits.push((main_end..main_end, added));
    }
    let count = u32::try_from(next.len()).map_err(|_| FALLBACK)?;
    if count != remap_story_boundary(main_end, &edits)? || count == 0 {
        return Err(FALLBACK.into());
    }
    if comments.is_some() && edits.iter().any(|(removed, _)| removed.start < main_end) {
        relocate_comment_references(word, table, fib + 2 + 4 * 8, main, &next, &edits)?;
    }
    for (index, notes) in [(2, footnotes), (46, endnotes)] {
        if notes.is_some() {
            relocate_note_references(word, table, fib + 2 + index * 8, main, &next, &edits)?;
        }
    }
    let field_pair = fib + 2 + 16 * 8;
    let field_length = u32at(word, field_pair + 4)? as usize;
    if field_length != 0 {
        let offset = u32at(word, field_pair)? as usize;
        let mut fields = table
            .get(offset..)
            .and_then(|bytes| bytes.get(..field_length))
            .filter(|plc| plc.len() >= 4 && (plc.len() - 4).is_multiple_of(6))
            .ok_or(FALLBACK)?
            .to_vec();
        let entries = (fields.len() - 4) / 6;
        let mut previous = None;
        for index in 0..=entries {
            let offset = index * 4;
            let cp = u32at(&fields, offset)?;
            let mapped = remap_story_boundary(cp, &edits)?;
            if cp > main_end || mapped > count || previous.is_some_and(|cp| mapped <= cp) {
                return Err(FALLBACK.into());
            }
            if index < entries {
                let unit = u16::from(fields[(entries + 1) * 4 + index * 2] & 0x1f);
                if !matches!(unit, 0x13..=0x15)
                    || main.get(cp as usize) != Some(&unit)
                    || next.get(mapped as usize) != Some(&unit)
                {
                    return Err(FALLBACK.into());
                }
            }
            previous = Some(mapped);
            fields[offset..offset + 4].copy_from_slice(&mapped.to_le_bytes());
        }
        let new_offset = u32::try_from(table.len()).map_err(|_| FALLBACK)?;
        table.extend(fields);
        word[field_pair..field_pair + 4].copy_from_slice(&new_offset.to_le_bytes());
    }
    next.extend_from_slice(tail);
    let final_count = u32::try_from(next.len()).map_err(|_| FALLBACK)?;
    remap_bookmarks(word, table, fib, story_end, &edits, false)?;
    if comments.is_some() {
        remap_bookmarks(word, table, fib, main_end, &edits, true)?;
    }
    let pair = fib + 2 + 6 * 8;
    let length = u32at(word, pair + 4)? as usize;
    if length != 0 {
        let offset = u32at(word, pair)? as usize;
        let mut sections = table
            .get(offset..)
            .and_then(|bytes| bytes.get(..length))
            .ok_or(FALLBACK)?
            .to_vec();
        remap_section_positions(&mut sections, &edits)?;
        let new_offset = u32::try_from(table.len()).map_err(|_| FALLBACK)?;
        table.extend(sections);
        word[pair..pair + 4].copy_from_slice(&new_offset.to_le_bytes());
    }
    let offset = word.len().next_multiple_of(2);
    let limit = offset
        .checked_add(next.len().checked_mul(2).ok_or(FALLBACK)?)
        .ok_or(FALLBACK)?;
    if limit > 128 * 1024 * 1024 {
        return Err(FALLBACK.into());
    }
    let mut descriptor = vec![0; 8];
    descriptor[2..6].copy_from_slice(&(offset as u32).to_le_bytes());
    let clx = encode_clx(Vec::new(), &[], vec![0, final_count], descriptor)?;
    if table.len().saturating_add(clx.len()) > 128 * 1024 * 1024 {
        return Err(FALLBACK.into());
    }
    word.resize(offset, 0);
    word.extend(next.into_iter().flat_map(u16::to_le_bytes));
    doc_character_grid::relocate(word, table, fib + 2, |runs| {
        relocate_character_runs(runs, &original_pieces, story_end as usize, offset, &edits)
    })?;
    doc_paragraph_grid::relocate(word, table, fib, offset, || {
        let mut ends = relocated_paragraph_ends(
            &original[..story_end as usize],
            main_end as usize,
            &original_pieces,
            offset,
            &edits,
            &table_rows,
        )?;
        if !appended_marks.is_empty() {
            let (index, &(old_end, _)) = ends
                .iter()
                .enumerate()
                .find(|(_, (_, end))| *end == offset + main_end as usize * 2)
                .ok_or(FALLBACK)?;
            ends.splice(
                index + 1..index + 1,
                appended_marks
                    .into_iter()
                    .map(|mark| (old_end, offset + mark * 2)),
            );
        }
        Ok(ends)
    })?;
    if word.len() > LEGACY_STREAM_LIMIT as usize
        || table.len().saturating_add(clx.len()) > LEGACY_STREAM_LIMIT as usize
    {
        return Err(FALLBACK.into());
    }
    let size = word.len() as u32;
    word[lw + 2..lw + 6].copy_from_slice(&size.to_le_bytes());
    word[lw + 14..lw + 18].copy_from_slice(&count.to_le_bytes());
    append_clx(word, table, fib, clx)
}

// Preserve each EQ field's UTF-16 offsets and use only its existing space.
fn ruby_number(region: &str, value: u16) -> Result<Vec<u16>> {
    let capacity = region.encode_utf16().count();
    let number = value.to_string();
    let leading = region.len() - region.trim_start().len();
    let mut units: Vec<_> = region[..leading].encode_utf16().collect();
    units.extend(number.encode_utf16());
    if units.len() > capacity {
        return Err(FALLBACK.into());
    }
    units.resize(capacity, u16::from(b' '));
    Ok(units)
}

fn update_ruby_instructions(
    word: &mut [u8],
    pieces: &[Piece],
    units: &[u16],
    story: Range<usize>,
    readings: &[docx::RubyReadingValue],
) -> Result<()> {
    let raw =
        String::from_utf16(units.get(story.clone()).ok_or(FALLBACK)?).map_err(|_| FALLBACK)?;
    let fields = doc_ruby_fields(&raw);
    if fields.len() != readings.len() {
        return Err(FALLBACK.into());
    }
    let mut replacements = Vec::new();
    let mut previous_byte = 0;
    let mut start = story.start;
    let mut edits = Vec::new();
    for ((_, before), after) in fields.into_iter().zip(readings) {
        let (reading, base) = (&after.reading, &after.base);
        if let (Some(region), Some(size)) = (before.size_region, after.size)
            && before.size != Some(size)
        {
            if !(1..=200).contains(&size) {
                return Err(FALLBACK.into());
            }
            edits.push((region, ruby_number(region, size)?));
        }
        let mut deferred_switch = None;
        let first_operand_edit = edits.len();
        if before.alignment != after.alignment.word_value() {
            use super::super::word_runs::RubyAlignment as A;
            let (switch, justification) = match after.alignment {
                A::Center => (r"\ac", 0),
                A::DistributeLetter => (r"\ad", 1),
                A::DistributeSpace if before.justification_region.is_some() => (r"\ad", 2),
                A::Left | A::Start => (r"\al", 3),
                A::End => (r"\ar", 4),
                A::DistributeSpace | A::RightVertical | A::LineLeft => return Err(FALLBACK.into()),
            };
            if let Some(region) = before.justification_region {
                edits.push((region, ruby_number(region, justification)?));
            }
            let region = before.alignment_region;
            let mut replacement: Vec<_> = region.encode_utf16().collect();
            let offset = region
                .find(r"\a")
                .map_or(0, |index| region[..index].encode_utf16().count());
            if let Some(destination) = replacement.get_mut(offset..offset + 3) {
                for (unit, value) in destination.iter_mut().zip(switch.encode_utf16()) {
                    *unit = value;
                }
                edits.push((region, replacement));
            } else {
                deferred_switch = Some(switch);
            }
        }
        if let Some(raise) = after.raise_half_points
            && raise != before.raise_half_points
        {
            if raise % 2 != 0 {
                return Err(FALLBACK.into());
            }
            let region = before.raise_region;
            edits.push((region, ruby_number(region, raise / 2)?));
        }
        let (argument_region, base_operand) = (before.argument_region, before.base_operand);
        let new_base = base.trim();
        let base_changed = eq_ruby_operand(base_operand).is_none_or(|value| value != new_base);
        let base_units = base_changed.then(|| ruby_units(new_base, true));
        let base_size_changed = base_units
            .as_ref()
            .is_some_and(|units| units.len() != base_operand.encode_utf16().count());
        let mut rewrote_base = false;
        for (before, region, after, escape) in [
            (
                before.operand,
                Some(before.reading_region),
                reading.as_str(),
                true,
            ),
            (before.base_operand, None, base.trim(), true),
            (before.cached, None, base.as_str(), false),
        ] {
            if rewrote_base && escape {
                continue;
            }
            let unchanged = if escape {
                eq_ruby_operand(before).is_some_and(|value| value == after)
            } else {
                before == after
            };
            if unchanged && !(region.is_some() && base_size_changed) {
                continue;
            }
            if !crate::formats::word_selection::valid_ruby_text(after) {
                return Err(FALLBACK.into());
            }
            let mut replacement = if unchanged {
                before.encode_utf16().collect()
            } else {
                ruby_units(after, escape)
            };
            let mut capacity = region.unwrap_or(before).encode_utf16().count();
            if let Some(region) = region {
                replacement.push(u16::from(b')'));
                if replacement.len() > capacity || base_size_changed {
                    // Rewrite both operands within the original argument span.
                    if !crate::formats::word_selection::valid_ruby_text(new_base) {
                        return Err(FALLBACK.into());
                    }
                    let tail = argument_region.get(region.len()..).ok_or(FALLBACK)?;
                    let base_start = base_operand
                        .as_ptr()
                        .addr()
                        .checked_sub(tail.as_ptr().addr())
                        .ok_or(FALLBACK)?;
                    let (separator, base_and_padding) =
                        tail.split_at_checked(base_start).ok_or(FALLBACK)?;
                    let padding = base_and_padding
                        .strip_prefix(base_operand)
                        .ok_or(FALLBACK)?;
                    replacement.extend(separator.encode_utf16());
                    match &base_units {
                        Some(units) => replacement.extend(units),
                        None => replacement.extend(base_operand.encode_utf16()),
                    }
                    replacement.extend(padding.trim_end_matches(' ').encode_utf16());
                    capacity = argument_region.encode_utf16().count();
                    rewrote_base = true;
                }
                if replacement.len() > capacity {
                    return Err(FALLBACK.into());
                }
                replacement.resize(capacity, u16::from(b' '));
            } else if replacement.len() != capacity {
                return Err(FALLBACK.into());
            }
            edits.push((before, replacement));
        }
        if let Some(switch) = deferred_switch {
            let region = before.overlay_region;
            let mut replacement: Vec<_> = region.encode_utf16().collect();
            let mut cached_edit = None;
            for (original, units) in edits.drain(first_operand_edit..) {
                if std::ptr::eq(original, before.cached) {
                    cached_edit = Some((original, units));
                    continue;
                }
                let byte = original
                    .as_ptr()
                    .addr()
                    .checked_sub(region.as_ptr().addr())
                    .ok_or(FALLBACK)?;
                let start = region.get(..byte).ok_or(FALLBACK)?.encode_utf16().count();
                replacement
                    .get_mut(start..start + units.len())
                    .ok_or(FALLBACK)?
                    .copy_from_slice(&units);
            }
            let capacity = replacement.len();
            let extra = 3 - before.alignment_region.encode_utf16().count();
            if !replacement.ends_with(&[u16::from(b' '); 3][..extra]) {
                return Err(FALLBACK.into());
            }
            replacement.truncate(capacity - extra);
            replacement.splice(..3 - extra, switch.encode_utf16());
            edits.push((region, replacement));
            edits.extend(cached_edit);
        }
    }
    edits.sort_unstable_by_key(|(original, _)| original.as_ptr().addr());
    for (original, replacement) in edits {
        // Each region borrows the original story and the edits are ordered.
        let byte = original
            .as_ptr()
            .addr()
            .checked_sub(raw.as_ptr().addr())
            .ok_or(FALLBACK)?;
        start += raw
            .get(previous_byte..byte)
            .ok_or(FALLBACK)?
            .encode_utf16()
            .count();
        previous_byte = byte;
        for (cp, unit) in (start..).zip(replacement) {
            if surrogate_class(*units.get(cp).ok_or(FALLBACK)?) != surrogate_class(unit) {
                return Err(FALLBACK.into());
            }
            let index = pieces.partition_point(|piece| piece.text.end <= cp);
            let piece = pieces.get(index).ok_or(FALLBACK)?;
            let stride = if piece.compressed { 1 } else { 2 };
            let offset = piece.bytes.start + (cp - piece.text.start) * stride;
            let bytes = if piece.compressed {
                [compressed_text_byte(unit).ok_or(FALLBACK)?, 0]
            } else {
                unit.to_le_bytes()
            };
            replacements.push((offset, stride, bytes));
        }
    }
    for (offset, stride, bytes) in replacements {
        word[offset..offset + stride].copy_from_slice(&bytes[..stride]);
    }
    Ok(())
}

fn ruby_units(text: &str, escape: bool) -> Vec<u16> {
    let mut units = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if escape && EQ_RUBY_PUNCTUATION.contains(&ch) {
            units.push(u16::from(b'\\'));
        }
        units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
    }
    units
}

fn header_ruby_edits(
    original: &Package,
    edited: &Package,
) -> Result<BTreeMap<String, Vec<docx::RubyReadingValue>>> {
    let mut edits = BTreeMap::new();
    for (path, bytes) in &edited.parts {
        if !(path.starts_with("word/header") || path.starts_with("word/footer"))
            || !path.ends_with(".xml")
            || original.parts.get(path) == Some(bytes)
        {
            continue;
        }
        let before = if original.parts.contains_key(path) {
            docx::ruby_readings(&original.get(path)?)
        } else {
            Vec::new()
        };
        let after = docx::ruby_readings(&edited.get(path)?);
        if before != after {
            edits.insert(path.clone(), after);
        }
    }
    Ok(edits)
}

fn update_story_rubies(
    word: &mut [u8],
    table: &[u8],
    body: Option<&[docx::RubyReadingValue]>,
    mut headers: BTreeMap<String, Vec<docx::RubyReadingValue>>,
) -> Result<()> {
    let (_, lw, fib, main_end) = doc_fib(word)?;
    let stories = if headers.is_empty() {
        None
    } else {
        Some(DocHeaderStories::read(word, table, fib + 2, lw + 2, main_end)?.ok_or(FALLBACK)?)
    };
    let pieces = pieces(word, table, fib, main_end as usize)?;
    let end = stories.as_ref().map_or(main_end, |stories| stories.end) as usize;
    if pieces.last().is_none_or(|piece| piece.text.end < end) {
        return Err(FALLBACK.into());
    }
    let units = main_units(word, &pieces, end);
    if let Some(readings) = body {
        update_ruby_instructions(word, &pieces, &units, 0..main_end as usize, readings)?;
    }
    if let Some(stories) = stories {
        let slots = stories.offsets.len() / 4 - 2;
        for slot in 6..slots {
            let (kind, _) = DOC_HEADER_VARIANTS[(slot - 6) % 6];
            if let Some(readings) = headers.remove(&doc_header_part(slot, kind)) {
                let start = u32at(stories.offsets, slot * 4)?;
                let end = u32at(stories.offsets, (slot + 1) * 4)?;
                let absolute = |cp: u32| stories.start.checked_add(cp).ok_or(FALLBACK);
                update_ruby_instructions(
                    word,
                    &pieces,
                    &units,
                    absolute(start)? as usize..absolute(end)? as usize,
                    &readings,
                )?;
            }
        }
    }
    if !headers.is_empty() {
        return Err(FALLBACK.into());
    }
    Ok(())
}

type CharacterRanges = Vec<(Range<usize>, doc_character_grid::RunProperties)>;

#[derive(Clone, Debug, PartialEq)]
struct ProjectedRun {
    properties: doc_character_grid::RunProperties,
    fonts: [Option<String>; 4],
}

impl ProjectedRun {
    fn changed_font(&self, before: &Self) -> Option<&str> {
        let name = self.fonts[0].as_deref()?;
        (self.fonts != before.fonts && self.fonts.iter().all(|font| font.as_deref() == Some(name)))
            .then_some(name)
    }
}

struct CharacterEdit {
    range: Range<usize>,
    properties: doc_character_grid::RunProperties,
    font: Option<String>,
}

fn character_differences(before: &Package, after: &Package) -> Result<Vec<CharacterEdit>> {
    let original = character_ranges(before)?;
    let mut edits = Vec::new();
    for (range, properties) in character_ranges(after)? {
        let first = original.partition_point(|(span, _)| span.end <= range.start);
        for (span, before) in &original[first..] {
            if span.start >= range.end {
                break;
            }
            let changes = properties.properties.changed(before.properties);
            let font = properties.changed_font(before).map(str::to_owned);
            if changes != doc_character_grid::RunProperties::default() || font.is_some() {
                edits.push(CharacterEdit {
                    range: span.start.max(range.start)..span.end.min(range.end),
                    properties: changes,
                    font,
                });
            }
        }
    }
    Ok(edits)
}

fn character_ranges(package: &Package) -> Result<Vec<(Range<usize>, ProjectedRun)>> {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let root = package.get("word/document.xml")?;
    let body = root.child_ns("body", W).ok_or(FALLBACK)?;
    let mut offset = 0;
    let mut ranges = Vec::new();
    let mut paragraphs = Vec::new();
    docx::body_paragraphs(body, &mut paragraphs);
    for paragraph in paragraphs {
        for run in paragraph.elements().filter(|r| r.local() == "r") {
            let end = offset + docx::paragraph_text(run).len();
            if offset < end {
                ranges.push((
                    offset..end,
                    ProjectedRun {
                        properties: doc_character_grid::RunProperties::from_xml(run),
                        fonts: ["w:ascii", "w:eastAsia", "w:hAnsi", "w:cs"].map(|attribute| {
                            run.child_ns("rPr", W)
                                .and_then(|props| props.child_ns("rFonts", W))
                                .and_then(|fonts| fonts.attr(attribute))
                                .filter(|name| *name != "sans-serif")
                                .map(str::to_owned)
                        }),
                    },
                ));
            }
            offset = end;
        }
        offset += 1;
    }
    Ok(ranges)
}

fn normalized_characters(package: &Package) -> Result<Vec<(Range<usize>, ProjectedRun)>> {
    Ok(merge_character_ranges(character_ranges(package)?))
}

#[test]
fn doc_character_ranges_follow_table_cells_in_body_order() {
    let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
        <w:p><w:r><w:t>Start</w:t></w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <w:p><w:r><w:t>End</w:t></w:r></w:p>
        </w:body></w:document>"#.to_vec(),
    );
    let ranges: Vec<_> = character_ranges(&package)
        .unwrap()
        .into_iter()
        .map(|(range, _)| range)
        .collect();
    assert_eq!(ranges, [0..5, 6..10, 11..14]);
}

fn merge_character_ranges(
    ranges: Vec<(Range<usize>, ProjectedRun)>,
) -> Vec<(Range<usize>, ProjectedRun)> {
    let mut output: Vec<(Range<usize>, ProjectedRun)> = Vec::new();
    for (range, properties) in ranges {
        if let Some((previous, value)) = output.last_mut()
            && previous.end == range.start
            && *value == properties
        {
            previous.end = range.end;
        } else {
            output.push((range, properties));
        }
    }
    output
}

fn comment_positions(package: &Package) -> Result<Vec<(usize, usize, String, String)>> {
    let root = package.get("word/document.xml")?;
    let body = root.child("body").ok_or(FALLBACK)?;
    let mut positions = Vec::new();
    for (paragraph_index, paragraph) in body.elements().filter(|e| e.local() == "p").enumerate() {
        let mut offset = 0;
        for child in paragraph.elements() {
            let mut record = |marker: &Element, offset| -> Result<()> {
                positions.push((
                    paragraph_index,
                    offset,
                    marker.local().into(),
                    marker.attr("w:id").ok_or(FALLBACK)?.into(),
                ));
                Ok(())
            };
            match child.local() {
                "commentRangeStart" | "commentRangeEnd" => record(child, offset)?,
                "r" => {
                    let mut run_offset = offset;
                    for part in child.elements() {
                        if part.local() == "commentReference" {
                            record(part, run_offset)?;
                        } else {
                            run_offset += docx::paragraph_text(part).encode_utf16().count();
                        }
                    }
                }
                _ => {}
            }
            offset += docx::paragraph_text(child).encode_utf16().count();
        }
    }
    Ok(positions)
}

struct TablePropertyEdit {
    index: usize,
    row: doc_paragraph_grid::Overrides,
    cells: Vec<(usize, TableCellEdit)>,
}

#[derive(Default, PartialEq)]
struct TableCellEdit {
    layout: doc_paragraph_grid::TableCellLayout,
    borders: [Option<[u8; 8]>; 6],
}

fn stage_table_layouts(expected: &mut Package, target: &Package) -> Result<Vec<TablePropertyEdit>> {
    const PART: &str = "word/document.xml";
    const TABLE_PROPERTIES: [&str; 4] = ["jc", "tblLayout", "tblInd", "tblW"];
    const PROPERTIES: [&str; 3] = ["cantSplit", "trHeight", "tblHeader"];
    const CELL_PROPERTIES: [&str; 8] = [
        "vAlign",
        "textDirection",
        "tcFitText",
        "noWrap",
        "shd",
        "tcMar",
        "tcBorders",
        "tcW",
    ];
    let mut root = expected.get(PART)?;
    let desired = target.get(PART)?;
    let old = super::super::docx_tables::read(&root)?;
    let new = super::super::docx_tables::read(&desired)?;
    let mut changes = Vec::new();
    if old.tables.len() != new.tables.len() {
        return Err(FALLBACK.into());
    }
    let mut placements = Vec::new();
    for (old, new) in old.tables.iter().zip(&new.tables) {
        if old.rows.len() != new.rows.len() {
            return Err(FALLBACK.into());
        }
        let placement = table_placement_edit(old, new)?;
        placements.extend(std::iter::repeat_n(placement, old.rows.len()));
    }
    let old_rows = old.tables.iter().flat_map(|table| &table.rows);
    let new_rows = new.tables.iter().flat_map(|table| &table.rows);
    if old_rows.clone().count() != new_rows.clone().count() {
        return Err(FALLBACK.into());
    }
    for (index, (before, after)) in old_rows.zip(new_rows).enumerate() {
        let height = if before.height != after.height || before.exact != after.exact {
            let twips = (after.height * 20.).round();
            if !(0.0..=31680.).contains(&twips) {
                return Err(FALLBACK.into());
            }
            Some(if after.exact {
                -(twips as i16)
            } else {
                twips as i16
            })
        } else {
            None
        };
        let mut overrides = doc_paragraph_grid::Overrides::table_row(
            height,
            (before.header != after.header).then_some(after.header),
            (before.cant_split != after.cant_split).then_some(after.cant_split),
        );
        overrides.append_table_placement(placements[index]);
        if before.cells.len() != after.cells.len() {
            return Err(FALLBACK.into());
        }
        let mut cells = Vec::new();
        for (column, (before, after)) in before.cells.iter().zip(&after.cells).enumerate() {
            let edit = table_cell_edit(Some(before), before.margins, after)?;
            if edit != TableCellEdit::default() {
                cells.push((column, edit));
            }
        }
        if !overrides.is_empty() || !cells.is_empty() {
            changes.push(TablePropertyEdit {
                index,
                row: overrides,
                cells,
            });
        }
    }
    let body = root.child_mut("body").ok_or(FALLBACK)?;
    let desired_body = desired.child("body").ok_or(FALLBACK)?;
    for (table, desired) in body
        .elements_mut()
        .filter(|e| e.local() == "tbl")
        .zip(desired_body.elements().filter(|e| e.local() == "tbl"))
    {
        stage_table_properties(
            table,
            desired,
            "tblPr",
            "tblGrid",
            &TABLE_PROPERTIES,
            docx::order_table_properties,
        );
    }
    let target_rows = desired_body
        .elements()
        .filter(|e| e.local() == "tbl")
        .flat_map(|table| table.elements().filter(|e| e.local() == "tr"));
    let staged_rows = body
        .elements_mut()
        .filter(|e| e.local() == "tbl")
        .flat_map(|table| table.elements_mut().filter(|e| e.local() == "tr"));
    for (row, desired) in staged_rows.zip(target_rows) {
        let cells = row.elements_mut().filter(|e| e.local() == "tc");
        let desired_cells = desired.elements().filter(|e| e.local() == "tc");
        for (cell, desired) in cells.zip(desired_cells) {
            stage_table_properties(
                cell,
                desired,
                "tcPr",
                "p",
                &CELL_PROPERTIES,
                docx::order_cell_properties,
            );
        }
        stage_table_properties(
            row,
            desired,
            "trPr",
            "tc",
            &PROPERTIES,
            docx::order_row_properties,
        );
    }
    expected.put(PART, &root);
    Ok(changes)
}

fn table_placement_edit(
    before: &super::super::docx_tables::Table,
    after: &super::super::docx_tables::Table,
) -> Result<doc_paragraph_grid::TablePlacement> {
    let alignment = |value: &str| match value {
        "left" | "start" => Some(0),
        "center" => Some(1),
        "right" | "end" => Some(2),
        _ => None,
    };
    let mut placement = doc_paragraph_grid::TablePlacement::default();
    if alignment(&before.align) != alignment(&after.align) {
        placement.alignment = Some(alignment(&after.align).ok_or(FALLBACK)?);
    }
    if before.indent != after.indent {
        let twips = (after.indent * 20.).round();
        if !(-31560.0..=31680.).contains(&twips)
            || twips + after.grid.iter().sum::<f32>() * 20. > 31680.
        {
            return Err(FALLBACK.into());
        }
        placement.indent = Some(twips as i16);
    }
    placement.autofit = (before.autofit != after.autofit).then_some(after.autofit);
    if before.width != after.width {
        placement.width = Some(preferred_legacy_table_width(after.width, 30000)?);
    }
    Ok(placement)
}

fn preferred_legacy_table_width(
    width: Option<(f32, bool)>,
    max_percent: u16,
) -> Result<doc_paragraph_grid::TableWidth> {
    use doc_paragraph_grid::TableWidth;
    match width {
        None => Ok(TableWidth::Auto),
        Some((ratio, true)) => {
            let units = (ratio * 5000.).round();
            if !(1.0..=f32::from(max_percent)).contains(&units) {
                return Err(FALLBACK.into());
            }
            Ok(TableWidth::Percent(units as u16))
        }
        Some((points, false)) => {
            let twips = (points * 20.).round();
            if !(1.0..=31680.).contains(&twips) {
                return Err(FALLBACK.into());
            }
            Ok(TableWidth::Twips(twips as u16))
        }
    }
}

fn table_cell_edit(
    before: Option<&super::super::docx_tables::Cell>,
    before_margins: [f32; 4],
    after: &super::super::docx_tables::Cell,
) -> Result<TableCellEdit> {
    use super::super::docx_tables::CellTextDirection;
    use doc_paragraph_grid::{CellShading, TableCellLayout};
    let mut layout = TableCellLayout::default();
    if before.map_or(CellTextDirection::Horizontal, |cell| cell.text_direction)
        != after.text_direction
    {
        layout.direction = Some(match after.text_direction {
            CellTextDirection::Horizontal => 0,
            CellTextDirection::Clockwise => 1,
            CellTextDirection::Counterclockwise => 3,
            CellTextDirection::Vertical => 5,
            CellTextDirection::Other => return Err(FALLBACK.into()),
        });
    }
    if before.map_or("top", |cell| cell.vertical.as_str()) != after.vertical {
        layout.vertical = Some(match after.vertical.as_str() {
            "top" => 0,
            "center" => 1,
            "bottom" => 2,
            _ => return Err(FALLBACK.into()),
        });
    }
    layout.fit_text =
        (before.is_some_and(|cell| cell.fit_text) != after.fit_text).then_some(after.fit_text);
    layout.no_wrap =
        (before.is_some_and(|cell| cell.no_wrap) != after.no_wrap).then_some(after.no_wrap);
    if before.and_then(|cell| cell.preferred_width) != after.preferred_width {
        layout.width = Some(preferred_legacy_table_width(after.preferred_width, 5000)?);
    }
    for (index, original) in [0, 3, 2, 1].into_iter().enumerate() {
        if before_margins[original] != after.margins[original] {
            let width = (after.margins[original] * 20.).round();
            if !(0.0..=31680.).contains(&width) {
                return Err(FALLBACK.into());
            }
            layout.margins[index] = Some(width as u16);
        }
    }
    if before
        .and_then(|cell| cell.fill)
        .map(|fill| (fill.background, fill.pattern))
        != after.fill.map(|fill| (fill.background, fill.pattern))
    {
        let mut bytes = [0xff; 10];
        if let Some(fill) = after.fill {
            if fill.pattern.is_some() {
                return Err(FALLBACK.into());
            }
            let color = fill.background.ok_or(FALLBACK)?;
            bytes[4..7].copy_from_slice(&color);
            bytes[7..].fill(0);
        }
        layout.shading = Some(CellShading::Rgb(bytes));
    }
    let mut borders = [None; 6];
    let contour = |cell: Option<&super::super::docx_tables::Cell>| {
        std::array::from_fn::<_, 6, _>(|index| {
            let cell = cell?;
            if index < 4 {
                cell.borders[[0, 3, 2, 1][index]].clone()
            } else {
                cell.diagonals[index - 4].clone()
            }
        })
    };
    for (index, (original, after)) in contour(before)
        .into_iter()
        .zip(contour(Some(after)))
        .enumerate()
    {
        let original = original.filter(|border| border.width > 0.);
        let visible = after.as_ref().filter(|border| border.width > 0.);
        if original.as_ref() == visible
            && !(before.is_none() && after.is_some() && visible.is_none())
        {
            continue;
        }
        borders[index] = Some(if let Some(border) = visible {
            legacy_cell_border(border)?
        } else {
            [255; 8]
        });
    }
    Ok(TableCellEdit { layout, borders })
}

fn legacy_cell_border(border: &WordBorder) -> Result<[u8; 8]> {
    let kind = DOC_PAGE_BORDER_STYLES
        .iter()
        .find(|(_, style)| *style == border.style)
        .ok_or(FALLBACK)?
        .0;
    let width = (border.width * 8.).round();
    if !(2.0..=255.).contains(&width) {
        return Err(FALLBACK.into());
    }
    let [red, green, blue] = border.color;
    Ok([red, green, blue, 0, width as u8, kind, 0, 0])
}

fn stage_table_properties(
    row: &mut Element,
    desired: &Element,
    property_element: &str,
    first_child: &str,
    names: &[&str],
    order: fn(&mut Element),
) {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let elements: Vec<_> = desired
        .child(property_element)
        .into_iter()
        .flat_map(Element::elements)
        .filter(|p| names.contains(&p.local()))
        .cloned()
        .collect();
    let existing = row
        .child(property_element)
        .into_iter()
        .flat_map(Element::elements)
        .filter(|p| names.contains(&p.local()))
        .map(Element::bytes);
    if existing.eq(elements.iter().map(Element::bytes)) {
        return;
    }
    if row.child(property_element).is_none() && !elements.is_empty() {
        let index = row
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(e) if e.local() == first_child))
            .unwrap_or(row.children.len());
        row.children
            .insert(index, Node::Element(row.new_child(property_element)));
    }
    if let Some(props) = row.child_mut(property_element) {
        for name in names {
            props.remove_ns(name, W);
        }
        for p in elements {
            props.push(p);
        }
        order(props);
        if props.children.is_empty() && desired.child(property_element).is_none() {
            row.remove_ns(property_element, W);
        }
    }
}

fn same_legacy_projection(expected: &Package, target: &Package) -> Result<bool> {
    const PART: &str = "word/document.xml";
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    if expected.parts == target.parts {
        return Ok(true);
    }
    if expected.parts.contains_key("word/styles.xml")
        || expected.parts.len() != target.parts.len()
        || expected
            .parts
            .iter()
            .any(|(name, bytes)| name != PART && target.parts.get(name) != Some(bytes))
    {
        return Ok(false);
    }
    let normalize = |package: &Package| -> Result<Vec<u8>> {
        let mut root = package.get(PART)?;
        let body = root.child_ns_mut("body", W).ok_or(FALLBACK)?;
        for paragraph in body.elements_mut().filter(|e| e.local() == "p") {
            let Some(properties) = paragraph.child_ns_mut("pPr", W) else {
                continue;
            };
            let Some(tabs) = properties.child_ns_mut("tabs", W) else {
                continue;
            };
            // Without inherited styles, a clear marker for an absent tab is redundant.
            tabs.children.retain(|node| {
                !matches!(node,
                Node::Element(tab) if tab.namespace_uri() == Some(W)
                    && tab.local() == "tab" && tab.attr("w:val") == Some("clear"))
            });
            if tabs.children.is_empty() && tabs.attrs.is_empty() {
                properties.remove_ns("tabs", W);
                if properties.children.is_empty() && properties.attrs.is_empty() {
                    paragraph.remove_ns("pPr", W);
                }
            }
        }
        Ok(root.bytes())
    };
    Ok(normalize(expected)? == normalize(target)?)
}

fn remove_empty_appended_runs(package: &mut Package, original_paragraphs: usize) -> Result<()> {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const PART: &str = "word/document.xml";
    let mut root = package.get(PART)?;
    let body = root.child_ns_mut("body", W).ok_or(FALLBACK)?;
    for paragraph in body
        .elements_mut()
        .filter(|node| node.namespace_uri() == Some(W) && node.local() == "p")
        .skip(original_paragraphs)
    {
        // Enter creates an empty editable run before the next insertion.
        // It carries no text, formatting, or structural position in DOC.
        paragraph.children.retain(|node| {
            !matches!(node, Node::Element(run)
            if run.namespace_uri() == Some(W) && run.local() == "r" && run.attrs.is_empty()
                && run.children.iter().all(|child|
                    matches!(child, Node::Element(element)
                        if element.namespace_uri() == Some(W) && element.children.is_empty()
                            && match element.local() {
                                "rPr" => element.attrs.is_empty(),
                                "t" => element.attrs.iter().all(|(name, value)| {
                                    name == "xml:space" && value == "preserve"
                                }),
                                _ => false,
                            })
                ))
        });
    }
    package.put(PART, &root);
    Ok(())
}

fn plain_run_projection(package: &Package) -> Result<Option<Package>> {
    const PART: &str = "word/document.xml";
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let mut root = package.get(PART)?;
    let body = root.child_ns_mut("body", W).ok_or(FALLBACK)?;
    for paragraph in body
        .elements_mut()
        .filter(|p| p.namespace_uri() == Some(W) && p.local() == "p")
    {
        let mut text = String::new();
        for run in paragraph
            .elements()
            .filter(|e| e.namespace_uri() == Some(W) && e.local() == "r")
        {
            if !run.attrs.is_empty()
                || !run.children.iter().all(|node| matches!(node, Node::Element(part)
                    if part.namespace_uri() == Some(W) && match part.local() {
                        "t" => part.attrs.iter().all(|(key, value)| key == "xml:space" && value == "preserve")
                            && part.children.iter().all(|node| matches!(node, Node::Text(_))),
                        "br" | "tab" | "noBreakHyphen" | "softHyphen" => part.attrs.is_empty() && part.children.is_empty(),
                        "rPr" => part.attrs.is_empty() && part.children.iter().all(|node| matches!(node, Node::Element(property)
                            if property.namespace_uri() == Some(W)
                                && property.children.is_empty()
                                && match property.local() {
                                    "rFonts" => property.attrs.iter().all(|(key, value)| {
                                        match key.as_str() {
                                            "w:ascii" | "w:eastAsia" | "w:hAnsi" | "w:cs" =>
                                                !value.is_empty() && !value.chars().any(char::is_control),
                                            "w:hint" => doc_character_grid::RunProperties::supports_font_hint(value),
                                            _ => false,
                                        }
                                    }),
                                    "b" | "i" | "strike" | "sz" | "color" =>
                                        property.attrs.iter().all(|(key, _)| key == "w:val"),
                                    "u" | "dstrike" | "vertAlign" | "highlight" | "position" | "spacing" =>
                                        doc_character_grid::RunProperties::supports_effect(property),
                                    _ => false,
                                })),
                        _ => false,
                    }))
            {
                return Ok(None);
            }
            text.push_str(&docx::paragraph_text(run));
        }
        paragraph.remove_ns("r", W);
        // Keep paragraph and section markup in the comparison. Characters are
        // compared with their binary round-trip separately.
        paragraph.push(paragraph.value_child("r", &text));
    }
    let mut projection = package.clone();
    projection.put(PART, &root);
    Ok(Some(projection))
}

fn resolve_conversion_run_theme(target: &mut Package, plain: &Package) -> Result<()> {
    const PART: &str = "word/document.xml";
    const RELS: &str = "word/_rels/document.xml.rels";
    const TYPES: &str = "[Content_Types].xml";
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const THEME: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
    let Some(path) =
        super::super::docx_theme::related_part(target, "theme", "word/theme/theme1.xml")?
    else {
        return Ok(());
    };
    let theme = super::super::docx_theme::Theme::read(target)?;
    let mut root = target.get(PART)?;
    let body = root.child_ns_mut("body", W).ok_or(FALLBACK)?;
    let mut resolved = false;
    for paragraph in body
        .elements_mut()
        .filter(|node| node.namespace_uri() == Some(W) && node.local() == "p")
    {
        for run in paragraph
            .elements_mut()
            .filter(|node| node.namespace_uri() == Some(W) && node.local() == "r")
        {
            let Some(properties) = run.child_ns_mut("rPr", W) else {
                continue;
            };
            for (element, rgb_attribute) in [("u", "w:color"), ("color", "w:val")] {
                let Some(color) = properties.child_ns_mut(element, W) else {
                    continue;
                };
                if color.attr("w:themeColor").is_none() {
                    continue;
                }
                if ["w:themeTint", "w:themeShade"].iter().any(|key| {
                    color.attr(key).is_some_and(|value| {
                        value.len() != 2 || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
                }) {
                    return Err(FALLBACK.into());
                }
                let [red, green, blue] = theme.color(color).ok_or(FALLBACK)?;
                color.set(rgb_attribute, &format!("{red:02X}{green:02X}{blue:02X}"));
                for key in ["w:themeColor", "w:themeTint", "w:themeShade"] {
                    color.remove_attribute(key);
                }
                resolved = true;
            }
            if let Some(fonts) = properties.child_ns_mut("rFonts", W) {
                for (attribute, theme_attribute) in super::super::docx_theme::FONT_ATTRIBUTES {
                    let Some(token) = fonts.attr(theme_attribute) else {
                        continue;
                    };
                    let face = theme.font(token).ok_or(FALLBACK)?;
                    fonts.set(attribute, face);
                    fonts.remove_attribute(theme_attribute);
                    resolved = true;
                }
            }
        }
    }
    if !resolved {
        return Ok(());
    }
    target.put(PART, &root);
    let part_name = format!("/{path}");
    for (name, namespace, element, attribute, value) in [
        (
            RELS,
            "http://schemas.openxmlformats.org/package/2006/relationships",
            "Relationship",
            "Type",
            THEME,
        ),
        (
            TYPES,
            "http://schemas.openxmlformats.org/package/2006/content-types",
            "Override",
            "PartName",
            part_name.as_str(),
        ),
    ] {
        let mut markup = target.get(name)?;
        markup.children.retain(|node| {
            !matches!(node, Node::Element(child)
                if child.namespace_uri() == Some(namespace) && child.local() == element
                    && child.attr(attribute) == Some(value)
                    && (name == RELS || child.attr("ContentType") == Some("application/vnd.openxmlformats-officedocument.theme+xml")))
        });
        let expected = plain.parts.get(name).ok_or(FALLBACK)?;
        if !super::super::xml::same_markup(&markup.bytes(), expected) {
            return Err(FALLBACK.into());
        }
        target.parts.insert(name.into(), expected.clone());
    }
    target.parts.remove(&path);
    Ok(())
}

struct ParagraphFileEdits {
    positions: Vec<(usize, doc_paragraph_grid::Overrides)>,
    boundaries: Vec<usize>,
    marks: Vec<(usize, doc_paragraph_grid::Overrides)>,
}

fn piece_offset(piece: &Piece, cp: usize) -> usize {
    let stride = if piece.compressed { 1 } else { 2 };
    piece.bytes.start + (cp - piece.text.start) * stride
}

fn reconstruct_paragraph_boundaries(
    word: &[u8],
    pieces: &[Piece],
    sections: &[Range<usize>],
) -> Result<Vec<usize>> {
    let first = pieces.first().ok_or(FALLBACK)?;
    let last = pieces.last().ok_or(FALLBACK)?;
    if last.text.end > 128 * 1024 * 1024
        || pieces
            .windows(2)
            .any(|pair| pair[0].bytes.end > pair[1].bytes.start)
    {
        return Err(FALLBACK.into());
    }
    let units = main_units(word, pieces, last.text.end);
    let mut boundaries = vec![first.bytes.start];
    let mut section_ends = sections
        .iter()
        .take(sections.len().saturating_sub(1))
        .map(|range| range.end)
        .peekable();
    for piece in pieces {
        for (cp, &unit) in piece.text.clone().zip(&units[piece.text.clone()]) {
            let section_end = section_ends.next_if_eq(&cp).is_some();
            // Hidden field instructions still occupy physical paragraphs.
            if matches!(unit, 7 | 13) || section_end {
                boundaries.push(piece_offset(piece, cp + 1));
            }
        }
    }
    if boundaries.last() != Some(&last.bytes.end) {
        return Err(FALLBACK.into());
    }
    Ok(boundaries)
}

fn paragraph_option_file_positions(
    word: &[u8],
    table: &[u8],
    (data, has_tables): (&[u8], bool),
    edits: &BTreeMap<usize, doc_paragraph_grid::Overrides>,
    row_edits: &[TablePropertyEdit],
) -> Result<ParagraphFileEdits> {
    let (_, _, fib, end) = doc_fib(word)?;
    let end = end as usize;
    let pieces = pieces(word, table, fib, end)?;
    let main = main_units(word, &pieces, end);
    let table_rows = if has_tables {
        editable_table_rows(word, table, data)?
    } else {
        Vec::new()
    };
    let covered = CoveredTableText::read(&main, &table_rows);
    let mut projected = main.clone();
    for row in &table_rows {
        for &mark in &row.marks {
            if !covered.contains(mark) {
                projected[mark] = 13;
            }
        }
    }
    for range in &covered.ranges {
        projected[range.clone()].fill(u16::from(b' '));
    }
    let sections = doc_sections(word, table, fib + 2, &main, &mut Vec::new())?;
    let ranges: Vec<_> = if sections.is_empty() {
        std::iter::once(0..end).collect()
    } else {
        sections.into_iter().map(|(range, _)| range).collect()
    };
    let mut positions = Vec::with_capacity(edits.len());
    let mut marks = Vec::with_capacity(edits.len());
    let mut paragraph = 0;
    for (index, range) in ranges.iter().enumerate() {
        let last = index + 1 == ranges.len();
        let mut range = range.clone();
        if last {
            while range.end > range.start {
                let cp = range.end - 1;
                if covered.contains(cp) || table_mark_at(&table_rows, cp) == Some(TableMark::Row) {
                    range.end -= 1;
                } else {
                    break;
                }
            }
        }
        let count = doc_paragraphs(&projected[range.clone()], last)?.len();
        for cp in doc_paragraph_grid::paragraph_marks(&projected, range, last).take(count) {
            if let Some(changes) = edits.get(&paragraph) {
                let index = pieces.partition_point(|piece| piece.text.end <= cp);
                let piece = pieces
                    .get(index)
                    .filter(|p| p.text.contains(&cp))
                    .ok_or(FALLBACK)?;
                let fc = piece_offset(piece, cp);
                positions.push((fc, changes.clone()));
                marks.push((cp, changes.clone()));
            }
            paragraph += 1;
        }
    }
    if positions.len() != edits.len() {
        return Err(FALLBACK.into());
    }
    for edit in row_edits {
        let row = table_rows.get(edit.index).ok_or(FALLBACK)?;
        let cp = row.end;
        let piece = pieces
            .get(pieces.partition_point(|piece| piece.text.end <= cp))
            .filter(|piece| piece.text.contains(&cp))
            .ok_or(FALLBACK)?;
        let mut changes = edit.row.clone();
        let mut columns = Vec::new();
        let mut column = 0;
        while column < row.marks.len() {
            columns.push(column);
            column = row.horizontal_end(column);
        }
        for (column, cell) in &edit.cells {
            let raw = u8::try_from(*columns.get(*column).ok_or(FALLBACK)?).map_err(|_| FALLBACK)?;
            changes.append_cell_layout(raw, cell.layout);
            changes.append_cell_borders(raw, cell.borders);
        }
        positions.push((piece_offset(piece, cp), changes.clone()));
        marks.push((cp, changes));
    }
    positions.sort_unstable_by_key(|&(fc, _)| fc);
    marks.sort_unstable_by_key(|&(cp, _)| cp);
    let boundaries = if u32at(word, fib + 6 + 13 * 8)? == 0 {
        reconstruct_paragraph_boundaries(word, &pieces, &ranges)?
    } else {
        Vec::new()
    };
    Ok(ParagraphFileEdits {
        positions,
        boundaries,
        marks,
    })
}

fn relocated_piece(pcd: &[u8], delta: usize, prm: u16, paragraph_mark: bool) -> Result<[u8; 8]> {
    let mut result: [u8; 8] = pcd.try_into().map_err(|_| FALLBACK)?;
    let fc = u32at(pcd, 2)?;
    let offset = usize::try_from(fc & 0x3fff_ffff).map_err(|_| FALLBACK)? + delta * 2;
    if offset > 0x3fff_ffff {
        return Err(FALLBACK.into());
    }
    result[2..6].copy_from_slice(&((fc & 0x4000_0000) | offset as u32).to_le_bytes());
    result[6..8].copy_from_slice(&prm.to_le_bytes());
    if paragraph_mark {
        result[0] &= !1;
    }
    Ok(result)
}

fn update_paragraph_piece_options(
    word: &mut [u8],
    table: &mut Vec<u8>,
    data: &[u8],
    fib: usize,
    marks: &[(usize, doc_paragraph_grid::Overrides)],
) -> Result<()> {
    let DocPieceTable { plc, count, groups } = doc_piece_table(word, table, fib)?;
    let mut new_groups = BTreeMap::<(u16, doc_paragraph_grid::Overrides), u16>::new();
    let mut appended = Vec::<Vec<u8>>::new();
    let mut positions = Vec::new();
    let mut descriptors = Vec::new();
    let mut marks = marks.iter().peekable();
    for i in 0..count {
        let start = u32at(plc, i * 4)? as usize;
        let end = u32at(plc, (i + 1) * 4)? as usize;
        let offset = (count + 1) * 4 + i * 8;
        let pcd = &plc[offset..offset + 8];
        let prm = u16at(pcd, 6)?;
        let mut cursor = start;
        while let Some((cp, changes)) = marks.next_if(|(cp, _)| *cp < end) {
            let changes =
                doc_paragraph_grid::conflicting_piece_options(prm, &groups, data, changes)?;
            if changes.is_empty() {
                continue;
            }
            let mark = relocated_piece(pcd, cp - start, prm, true)?;
            let encoded = u32at(&mark, 2)?;
            let fc = (encoded & 0x3fff_ffff) as usize;
            let unit = if encoded & 0x4000_0000 != 0 {
                u16::from(*word.get(fc / 2).ok_or(FALLBACK)?)
            } else {
                u16at(word, fc)?
            };
            if !matches!(unit, 7 | 12 | 13) {
                return Err(FALLBACK.into());
            }
            let key = (prm, changes);
            let updated = if let Some(&known) = new_groups.get(&key) {
                known
            } else {
                let index = groups.len() + appended.len();
                if index > 0x7fff {
                    return Err(FALLBACK.into());
                }
                let value = ((index as u16) << 1) | 1;
                appended.push(doc_paragraph_grid::updated_piece_group(
                    prm, &groups, &key.1,
                )?);
                new_groups.insert(key, value);
                value
            };
            if cursor < *cp {
                positions.push(cursor as u32);
                descriptors.extend(relocated_piece(pcd, cursor - start, prm, false)?);
            }
            positions.push(*cp as u32);
            let mut mark = mark;
            mark[6..8].copy_from_slice(&updated.to_le_bytes());
            descriptors.extend(mark);
            cursor = cp + 1;
        }
        if cursor < end {
            positions.push(cursor as u32);
            descriptors.extend(relocated_piece(pcd, cursor - start, prm, false)?);
        }
    }
    if appended.is_empty() {
        return Ok(());
    }
    positions.push(u32at(plc, count * 4)?);
    let clx = encode_clx(groups, &appended, positions, descriptors)?;
    append_clx(word, table, fib, clx)
}

fn encode_clx(
    groups: Vec<&[u8]>,
    appended: &[Vec<u8>],
    positions: Vec<u32>,
    descriptors: Vec<u8>,
) -> Result<Vec<u8>> {
    let piece_count = positions.len().checked_sub(1).ok_or(FALLBACK)?;
    if piece_count == 0
        || piece_count.checked_mul(8) != Some(descriptors.len())
        || positions.first() != Some(&0)
        || !positions.windows(2).all(|window| window[0] < window[1])
    {
        return Err(FALLBACK.into());
    }
    let size = positions
        .len()
        .checked_mul(4)
        .and_then(|size| size.checked_add(descriptors.len()))
        .and_then(|size| u32::try_from(size).ok())
        .ok_or(FALLBACK)?;
    let mut clx = Vec::new();
    for group in groups.into_iter().chain(appended.iter().map(Vec::as_slice)) {
        clx.push(1);
        clx.extend(
            u16::try_from(group.len())
                .map_err(|_| FALLBACK)?
                .to_le_bytes(),
        );
        clx.extend(group);
    }
    clx.push(2);
    clx.extend(size.to_le_bytes());
    clx.extend(positions.into_iter().flat_map(u32::to_le_bytes));
    clx.extend(descriptors);
    Ok(clx)
}

#[test]
fn doc_piece_table_writer_rejects_inconsistent_boundaries_and_descriptors() {
    for (positions, descriptors) in [
        (vec![0], vec![]),
        (vec![1, 2], vec![0; 8]),
        (vec![0, 2, 2], vec![0; 16]),
        (vec![0, 2, 1], vec![0; 16]),
        (vec![0, 2], vec![0; 16]),
    ] {
        assert!(encode_clx(Vec::new(), &[], positions, descriptors).is_err());
    }
    assert!(encode_clx(Vec::new(), &[], vec![0, 2, 7], vec![0; 16]).is_ok());
}

fn append_clx(word: &mut [u8], table: &mut Vec<u8>, fib: usize, clx: Vec<u8>) -> Result<()> {
    append_table_entry(word, table, fib, 33, &clx)
}

fn append_table_entry(
    word: &mut [u8],
    table: &mut Vec<u8>,
    fib: usize,
    index: usize,
    bytes: &[u8],
) -> Result<()> {
    let pair = fib + 2 + index * 8;
    let offset = u32::try_from(table.len()).map_err(|_| FALLBACK)?;
    let size = u32::try_from(bytes.len()).map_err(|_| FALLBACK)?;
    word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
    word[pair + 4..pair + 8].copy_from_slice(&size.to_le_bytes());
    table.extend_from_slice(bytes);
    Ok(())
}

fn section_table(sections: &[(u32, u32)]) -> Result<Vec<u8>> {
    // PlcfSed stores all character positions first and then the Sed records.
    // Each tuple contains the section's exclusive end CP and its Sepx offset.
    if sections.is_empty() {
        return Err(FALLBACK.into());
    }
    let mut table = vec![0; 4];
    let mut previous = 0;
    for &(end, _) in sections {
        if end <= previous || end >= i32::MAX as u32 {
            return Err(FALLBACK.into());
        }
        table.extend_from_slice(&end.to_le_bytes());
        previous = end;
    }
    for &(_, offset) in sections {
        if offset > i32::MAX as u32 {
            return Err(FALLBACK.into());
        }
        table.extend_from_slice(&[0; 2]);
        table.extend_from_slice(&offset.to_le_bytes());
        table.extend_from_slice(&[0; 6]);
    }
    Ok(table)
}

#[test]
fn section_table_preserves_exclusive_utf16_boundaries_and_property_offsets() {
    let mut main: Vec<u16> = "東京🦀".encode_utf16().collect();
    main.push(12);
    let boundary = main.len();
    main.extend("한국어\r".encode_utf16());
    let mut word = vec![0; 64];
    let mut properties = Vec::new();
    for (opcode, value) in [(0xB01Fu16, 15840u16), (0xB020, 12240)] {
        properties.extend_from_slice(&opcode.to_le_bytes());
        properties.extend_from_slice(&value.to_le_bytes());
    }
    word.extend_from_slice(&0u16.to_le_bytes());
    let landscape = word.len() as u32;
    word.extend_from_slice(&(properties.len() as u16).to_le_bytes());
    word.extend_from_slice(&properties);
    let mut table = Vec::new();
    append_table_entry(
        &mut word,
        &mut table,
        0,
        6,
        &section_table(&[(boundary as u32, 64), (main.len() as u32, landscape)]).unwrap(),
    )
    .unwrap();
    assert_eq!(table.len(), 36);
    let sections = doc_sections(&word, &table, 2, &main, &mut Vec::new()).unwrap();
    assert_eq!(sections[0].0, 0..boundary - 1);
    assert_eq!(sections[1].0, boundary..main.len());
    let size = sections[1].1.child("pgSz").unwrap();
    assert_eq!(size.attr("w:w"), Some("15840"));
    assert_eq!(size.attr("w:h"), Some("12240"));
    assert!(section_table(&[(boundary as u32, 64), (boundary as u32, landscape)]).is_err());
}

fn initial_stylesheet() -> Vec<u8> {
    const FIXED_STYLE_SLOTS: u16 = 15;
    // Stshif, the complex-script font index, and one latent style entry.
    let mut sheet: Vec<_> = [
        26u16,
        FIXED_STYLE_SLOTS,
        10,
        1,
        1,
        FIXED_STYLE_SLOTS,
        0,
        0,
        0,
        0,
        0,
        4,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u16::to_le_bytes)
    .collect();
    let mut normal: Vec<_> = [0u16, 0xfff1, 2, 0, 0]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    normal.extend(
        [6u16]
            .into_iter()
            .chain("Normal".encode_utf16())
            .chain([0, 2, 0, 0])
            .flat_map(u16::to_le_bytes),
    );
    let size = (normal.len() as u16).to_le_bytes();
    normal[6..8].copy_from_slice(&size);
    sheet.extend(size);
    sheet.extend(normal);
    sheet.resize(sheet.len() + usize::from(FIXED_STYLE_SLOTS - 1) * 2, 0);
    sheet
}

#[cfg(test)]
fn initial_document_streams(
    paragraphs: &[Paragraph],
    settings: &PrintSettings,
) -> Result<(Vec<u8>, Vec<u8>)> {
    initial_document_streams_with_runs(
        paragraphs,
        settings,
        InitialWordOptions::default(),
        None,
        None,
        &[],
        &mut Vec::new(),
    )
}

impl Default for InitialWordOptions<'_> {
    fn default() -> Self {
        Self {
            tab_twips: 720,
            binding: word_headers::BindingLayout::Standard,
            gutter: 0,
            rtl_gutter: false,
            alignment: PageAlignment::Top,
            page_start: None,
            page_format: docx::PageNumberFormat::Decimal,
            fixed_vertical_margins: [false; 2],
            following_sections: &[],
            section_edits: &[],
            page_borders: &[],
            ruby_fields: false,
            headers: None,
            even_headers: false,
        }
    }
}

struct InitialWordOptions<'a> {
    tab_twips: u16,
    binding: word_headers::BindingLayout,
    gutter: u16,
    rtl_gutter: bool,
    alignment: PageAlignment,
    page_start: Option<u32>,
    page_format: docx::PageNumberFormat,
    fixed_vertical_margins: [bool; 2],
    following_sections: &'a [(usize, Vec<u8>)],
    section_edits: &'a [(u16, u32)],
    page_borders: &'a [u8],
    ruby_fields: bool,
    headers: Option<&'a [Vec<Paragraph>]>,
    even_headers: bool,
}

fn doc_page_alignment_code(alignment: PageAlignment) -> u8 {
    match alignment {
        PageAlignment::Top => 0,
        PageAlignment::Center => 1,
        PageAlignment::Justify => 2,
        PageAlignment::Bottom => 3,
    }
}

pub(super) fn doc_page_number_format_code(format: docx::PageNumberFormat) -> u8 {
    use docx::PageNumberFormat::*;
    match format {
        Decimal => 0,
        UpperRoman => 1,
        LowerRoman => 2,
        UpperLetter => 3,
        LowerLetter => 4,
        IdeographDigital => 0x0A,
        JapaneseCounting => 0x0B,
        FullWidth => 0x0E,
        JapaneseLegal => 0x10,
        AiueoFullWidth => 0x14,
        IrohaFullWidth => 0x15,
        Ganada => 0x18,
        Chosung => 0x19,
    }
}

fn set_dop_binding(dop: &mut [u8], binding: word_headers::BindingLayout) {
    use word_headers::BindingLayout;
    dop[6] = (dop[6] & !0x20) | (u8::from(binding == BindingLayout::Facing) << 5);
    dop[83] = (dop[83] & !0x80) | (u8::from(binding == BindingLayout::Top) << 7);
}

fn initial_section_properties(
    settings: &PrintSettings,
    options: &InitialWordOptions<'_>,
) -> Result<Vec<u8>> {
    let mut properties = Vec::new();
    for (opcode, value) in page_edits(None, settings)? {
        let value = encode_section_operand(opcode, value, options.fixed_vertical_margins);
        properties.extend(opcode.to_le_bytes());
        properties
            .extend_from_slice(&value.to_le_bytes()[..doc_section_operand_length(opcode, &[])?]);
    }
    if options.gutter != 0 {
        properties.extend(0xB025u16.to_le_bytes());
        properties.extend(options.gutter.to_le_bytes());
    }
    if options.rtl_gutter {
        properties.extend(0x322Au16.to_le_bytes());
        properties.push(1);
    }
    if options.alignment != PageAlignment::Top {
        properties.extend(0x301Au16.to_le_bytes());
        properties.push(doc_page_alignment_code(options.alignment));
    }
    if let Some(start) = options.page_start {
        properties.extend(0x3011u16.to_le_bytes());
        properties.push(1);
        properties.extend(0x501Cu16.to_le_bytes());
        properties.extend((start.min(32766) as u16).to_le_bytes());
        properties.extend(0x7044u16.to_le_bytes());
        properties.extend(start.to_le_bytes());
    }
    if options.page_format != docx::PageNumberFormat::Decimal {
        properties.extend(0x300Eu16.to_le_bytes());
        properties.push(doc_page_number_format_code(options.page_format));
    }
    for &(opcode, value) in options.section_edits {
        properties.extend(opcode.to_le_bytes());
        properties
            .extend_from_slice(&value.to_le_bytes()[..doc_section_operand_length(opcode, &[])?]);
    }
    properties.extend_from_slice(options.page_borders);
    Ok(properties)
}

#[test]
fn section_table_in_initial_streams_preserves_breaks_and_geometry() {
    let settings = PrintSettings::default();
    let next = PrintSettings {
        landscape: true,
        custom_paper: Some([612., 792.]),
        ..settings.clone()
    };
    let next = initial_section_properties(&next, &InitialWordOptions::default()).unwrap();
    let (word, table) = initial_document_streams_with_runs(
        &[
            initial_header_paragraph("東京🦀"),
            initial_header_paragraph("한국어"),
        ],
        &settings,
        InitialWordOptions {
            following_sections: &[(1, next)],
            ..InitialWordOptions::default()
        },
        None,
        None,
        &[],
        &mut Vec::new(),
    )
    .unwrap();
    let (_, _, fib, _) = doc_fib(&word).unwrap();
    let main: Vec<u16> = word[1024..1024 + 18]
        .chunks_exact(2)
        .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
        .collect();
    assert_eq!(main[4], 12);
    assert_eq!(u32at(&word, 76).unwrap(), 9);
    let sections = doc_sections(&word, &table, fib + 2, &main, &mut Vec::new()).unwrap();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].0, 0..4);
    assert_eq!(sections[1].0, 5..9);
    let size = sections[1].1.child("pgSz").unwrap();
    assert_eq!(size.attr("w:w"), Some("15840"));
    assert_eq!(size.attr("w:h"), Some("12240"));
}

fn initial_document_streams_with_runs(
    paragraphs: &[Paragraph],
    settings: &PrintSettings,
    options: InitialWordOptions<'_>,
    runs: Option<&[(Range<usize>, ProjectedRun)]>,
    default_font: Option<&str>,
    marks: &[doc_paragraph_grid::InitialParagraphMark],
    data: &mut Vec<u8>,
) -> Result<(Vec<u8>, Vec<u8>)> {
    const FIB_PAIRS: usize = 64 + 22 * 4;
    const TEXT_OFFSET: usize = 1024;
    let mut units = Vec::new();
    let mut section_boundaries = Vec::with_capacity(options.following_sections.len());
    let mut following = options.following_sections.iter().peekable();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let mark = marks.get(index);
        let section_ends = following
            .peek()
            .is_some_and(|(before, _)| *before == index + 1);
        if section_ends
            && (index + 1 == paragraphs.len()
                || mark.is_some_and(|mark| mark.in_table || mark.unit != 13))
        {
            return Err(FALLBACK.into());
        }
        units.extend(
            paragraph
                .text
                .encode_utf16()
                .map(|unit| if unit == 10 { 11 } else { unit }),
        );
        units.push(if section_ends {
            12
        } else {
            mark.map_or(13, |mark| mark.unit)
        });
        units.extend(std::iter::repeat_n(
            7,
            mark.map_or(0, |mark| mark.covered_cells),
        ));
        units.extend(mark.and_then(|mark| mark.row.as_ref()).map(|_| 7));
        if section_ends {
            section_boundaries.push(units.len());
            following.next();
        }
    }
    if following.next().is_some()
        || options.headers.is_some_and(|headers| headers.len() != 6 * (section_boundaries.len() + 1))
    {
        return Err(FALLBACK.into());
    }
    let main_end = units.len();
    let mut header_offsets = vec![0; 6 * 4]; // Empty note separators.
    let mut header_paragraphs = Vec::new();
    if let Some(headers) = options.headers {
        for story in headers {
            header_offsets.extend(((units.len() - main_end) as u32).to_le_bytes());
            for paragraph in story {
                units.extend(
                    paragraph
                        .text
                        .encode_utf16()
                        .map(|unit| if unit == 10 { 11 } else { unit }),
                );
                units.push(13);
                header_paragraphs.push(paragraph.clone());
            }
            if !story.is_empty() {
                units.push(13);
                header_paragraphs.push(initial_header_paragraph(""));
            }
        }
        header_offsets.extend(((units.len() - main_end) as u32).to_le_bytes());
        units.push(13);
        header_paragraphs.push(initial_header_paragraph(""));
        header_offsets.extend(((units.len() - main_end) as u32).to_le_bytes());
    }
    let header_end = units.len();
    if options.headers.is_some() {
        // The piece table includes one additional paragraph mark when a
        // secondary subdocument exists (MS-DOC PlcPcd).
        units.push(13);
        header_paragraphs.push(initial_header_paragraph(""));
    }
    if main_end == 0 || units.len() > (LEGACY_STREAM_LIMIT as usize - TEXT_OFFSET) / 2 {
        return Err(FALLBACK.into());
    }
    let cp_end = units.len() as u32;
    let mut word = vec![0; TEXT_OFFSET];
    word[..2].copy_from_slice(&0xA5ECu16.to_le_bytes());
    word[2..4].copy_from_slice(&0x00C1u16.to_le_bytes()); // Word 97 FIB.
    word[6..8].copy_from_slice(&0x0409u16.to_le_bytes());
    word[10..12].copy_from_slice(&0x1000u16.to_le_bytes()); // fExtChar
    word[12..14].copy_from_slice(&0x00BFu16.to_le_bytes());
    word[32..34].copy_from_slice(&14u16.to_le_bytes());
    word[62..64].copy_from_slice(&22u16.to_le_bytes());
    word[76..80].copy_from_slice(&(main_end as u32).to_le_bytes());
    word[84..88].copy_from_slice(&((header_end - main_end) as u32).to_le_bytes());
    word[FIB_PAIRS..FIB_PAIRS + 2].copy_from_slice(&93u16.to_le_bytes());
    word.extend(units.iter().copied().flat_map(u16::to_le_bytes));
    let text_end = word.len() as u32;
    let properties = initial_section_properties(settings, &options)?;
    let mut sections = Vec::with_capacity(section_boundaries.len() + 1);
    for (end, properties) in section_boundaries.iter().copied().chain([main_end]).zip(
        std::iter::once(properties.as_slice()).chain(
            options
                .following_sections
                .iter()
                .map(|(_, properties)| properties.as_slice()),
        ),
    ) {
        sections.push((end as u32, word.len() as u32));
        let length = u16::try_from(properties.len()).map_err(|_| FALLBACK)?;
        word.extend(length.to_le_bytes());
        word.extend_from_slice(properties);
    }
    let mut table = Vec::new();
    let sections = section_table(&sections)?;
    append_table_entry(&mut word, &mut table, FIB_PAIRS, 6, &sections)?;

    append_table_entry(&mut word, &mut table, FIB_PAIRS, 1, &initial_stylesheet())?;
    let mut dop = [0; 500]; // Dop97
    dop[0] = u8::from(options.even_headers); // fFacingPages
    dop[10..12].copy_from_slice(&options.tab_twips.to_le_bytes());
    set_dop_binding(&mut dop, options.binding);
    append_table_entry(&mut word, &mut table, FIB_PAIRS, 31, &dop)?;
    let mut association = [0; 42];
    association[..4].copy_from_slice(&[0xff, 0xff, 18, 0]);
    append_table_entry(&mut word, &mut table, FIB_PAIRS, 32, &association)?;
    if options.headers.is_some() {
        append_table_entry(&mut word, &mut table, FIB_PAIRS, 11, &header_offsets)?;
    }

    // An unformatted character run covers the entire piece before edits.
    const FKP_SIZE: usize = 512;
    let page_offset = word.len().next_multiple_of(FKP_SIZE);
    word.resize(page_offset + FKP_SIZE, 0);
    word[page_offset..page_offset + 4].copy_from_slice(&(TEXT_OFFSET as u32).to_le_bytes());
    word[page_offset + 4..page_offset + 8].copy_from_slice(&text_end.to_le_bytes());
    word[page_offset + FKP_SIZE - 1] = 1;
    let character_pair = FIB_PAIRS + 2 + 12 * 8;
    word[character_pair..character_pair + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
    word[character_pair + 4..character_pair + 8].copy_from_slice(&12u32.to_le_bytes());
    table.extend(
        [
            TEXT_OFFSET as u32,
            text_end,
            (page_offset / FKP_SIZE) as u32,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes),
    );
    let all_paragraphs = if header_paragraphs.is_empty() {
        std::borrow::Cow::Borrowed(paragraphs)
    } else {
        std::borrow::Cow::Owned(paragraphs.iter().cloned().chain(header_paragraphs).collect())
    };
    doc_paragraph_grid::append_initial_paragraph_table(
        &mut word,
        &mut table,
        FIB_PAIRS + 2 + 13 * 8,
        TEXT_OFFSET,
        &all_paragraphs,
        marks,
        data,
    )?;
    let word_size = word.len() as u32;
    word[64..68].copy_from_slice(&word_size.to_le_bytes());
    let mut font_table = doc_character_grid::FontTable::default();
    font_table.register(
        &mut word,
        &mut table,
        FIB_PAIRS + 2,
        default_font
            .into_iter()
            .chain(
                runs.into_iter()
                    .flatten()
                    .flat_map(|(_, run)| run.fonts.iter().filter_map(Option::as_deref)),
            )
            .chain(
                paragraphs
                    .iter()
                    .filter(|p| p.text.is_empty() && p.style.font != "sans-serif")
                    .map(|p| p.style.font.as_str()),
            ),
    )?;
    let mut start = TEXT_OFFSET;
    let mut byte = 0;
    let mut character_edits = Vec::new();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        // Include the paragraph mark so an empty paragraph keeps its typing style.
        let end = start + (paragraph.text.encode_utf16().count() + 1) * 2;
        if let Some(runs) = runs.filter(|_| !paragraph.text.is_empty()) {
            let limit = byte + paragraph.text.len();
            let first = runs.partition_point(|(range, _)| range.end <= byte);
            let mut cursor = byte;
            let mut fc = start;
            for (range, run) in runs[first..]
                .iter()
                .take_while(|(range, _)| range.start < limit)
            {
                if range.start != cursor || range.end > limit {
                    return Err(FALLBACK.into());
                }
                let text = paragraph
                    .text
                    .get(range.start - byte..range.end - byte)
                    .ok_or(FALLBACK)?;
                let next = fc + text.encode_utf16().count() * 2;
                let mut properties = run.properties;
                let mut indices = [None; 4];
                for (slot, name) in indices.iter_mut().zip(&run.fonts) {
                    if let Some(name) = name {
                        *slot = Some(font_table.index(name).ok_or(FALLBACK)?);
                    }
                }
                properties.set_font_indices(indices);
                character_edits.push((fc..next, properties));
                cursor = range.end;
                fc = next;
            }
            if cursor != limit {
                return Err(FALLBACK.into());
            }
        } else if paragraph.style != Style::default() {
            let markup = docx::paragraph(paragraph);
            let run = markup.child("r").ok_or(FALLBACK)?;
            let mut properties = doc_character_grid::RunProperties::from_xml(run);
            if paragraph.text.is_empty() && paragraph.style.font != "sans-serif" {
                properties.set_font_index(font_table.index(&paragraph.style.font).ok_or(FALLBACK)?);
            }
            character_edits.push((start..end, properties));
        }
        start = end
            + marks.get(index).map_or(0, |mark| {
                (mark.covered_cells + usize::from(mark.row.is_some())) * 2
            });
        byte += paragraph.text.len() + 1;
    }
    doc_character_grid::rewrite(
        &mut word,
        &mut table,
        FIB_PAIRS + 2,
        &character_edits,
        TEXT_OFFSET..text_end as usize,
    )?;
    let mut special_runs = Vec::new();
    for (pair, offset, story) in [
        (16, 0, &units[..main_end]),
        (17, main_end, &units[main_end..header_end]),
    ] {
        if pair == 16 && !options.ruby_fields {
            continue;
        }
        let mut positions = Vec::new();
        let mut fields = Vec::new();
        let mut end_flags = 0x80; // fHasSep
        for (cp, &unit) in story.iter().enumerate() {
            let field = match unit {
                0x13 => {
                    let name: String = story[cp + 1..]
                        .iter()
                        .copied()
                        .map(|unit| char::from_u32(u32::from(unit)).unwrap_or('\u{fffd}'))
                        .skip_while(char::is_ascii_whitespace)
                        .take_while(char::is_ascii_alphabetic)
                        .collect();
                    let kind = if name.eq_ignore_ascii_case("EQ") {
                        end_flags = 0x80;
                        0x31
                    } else {
                        end_flags = 0x84; // fHasSep | fResultsDirty
                        doc_pagination_field_type(&name).ok_or(FALLBACK)?
                    };
                    [0x13, kind]
                }
                0x14 => [0x14, 0],
                0x15 => [0x15, end_flags],
                _ => continue,
            };
            positions.extend((cp as u32).to_le_bytes());
            fields.extend(field);
            let fc = TEXT_OFFSET + (offset + cp) * 2;
            special_runs.push((
                fc..fc + 2,
                doc_character_grid::RunProperties::field_character(),
            ));
        }
        if !fields.is_empty() {
            positions.extend((story.len() as u32).to_le_bytes());
            positions.extend(fields);
            append_table_entry(&mut word, &mut table, FIB_PAIRS, pair, &positions)?;
        }
    }
    if !special_runs.is_empty() {
        doc_character_grid::rewrite(
            &mut word,
            &mut table,
            FIB_PAIRS + 2,
            &special_runs,
            TEXT_OFFSET..text_end as usize,
        )?;
    }
    if word.len() > LEGACY_STREAM_LIMIT as usize || table.len() > LEGACY_STREAM_LIMIT as usize {
        return Err(FALLBACK.into());
    }
    let mut descriptor = vec![0; 8];
    descriptor[2..6].copy_from_slice(&(TEXT_OFFSET as u32).to_le_bytes());
    let clx = encode_clx(Vec::new(), &[], vec![0, cp_end], descriptor)?;
    append_clx(&mut word, &mut table, FIB_PAIRS, clx)?;
    Ok((word, table))
}

fn initial_header_paragraph(text: &str) -> Paragraph {
    Paragraph {
        text: text.to_owned(),
        style: Style::default(),
        format: ParagraphFormat::default(),
        page_break_before: false,
    }
}

#[test]
fn generated_doc_streams_keep_header_ruby_outside_the_main_story() {
    let headers = [
        vec![],
        vec![initial_header_paragraph(
            "😀 \u{13}EQ \\o(\\s\\up(とうきょう),東京)\u{14}東京\u{15}",
        )],
        vec![],
        vec![initial_header_paragraph("末尾 \u{13}PAGE\u{14}1\u{15}")],
        vec![],
        vec![],
    ];
    let mut data = Vec::new();
    let (word, table) = initial_document_streams_with_runs(
        &[initial_header_paragraph("本文")],
        &PrintSettings::default(),
        InitialWordOptions {
            headers: Some(&headers),
            ..InitialWordOptions::default()
        },
        None,
        None,
        &[],
        &mut data,
    )
    .unwrap();
    assert_eq!(u32at(&word, 76).unwrap(), 3);
    let (_, _, fib, _) = doc_fib(&word).unwrap();
    let field_pair = fib + 2 + 17 * 8;
    let field_offset = u32at(&word, field_pair).unwrap() as usize;
    assert_eq!(u32at(&word, field_pair + 4).unwrap(), 40);
    assert_eq!(u32at(&table, field_offset).unwrap(), 3); // Emoji plus space.
    assert_eq!(
        &table[field_offset + 28..field_offset + 40],
        &[
            0x13, 0x31, 0x14, 0, 0x15, 0x80, 0x13, 0x21, 0x14, 0, 0x15, 0x84
        ]
    );
    let saved = read_doc_streams(&word, &table, &data).unwrap();
    let Content::Text(body) = &saved.content else {
        panic!("expected a Word document");
    };
    assert_eq!(body.len(), 1);
    assert_eq!(body[0].text, "本文");
    let projected = docx::write(&saved).unwrap();
    let header = projected.get(&doc_header_part(7, "header")).unwrap();
    assert_eq!(docx::ruby_readings(&header)[0].reading, "とうきょう");
    assert_eq!(docx::paragraph_text(header.child("p").unwrap()), "😀 東京");
    let footer = projected.get(&doc_header_part(9, "footer")).unwrap();
    assert_eq!(docx::paragraph_text(footer.child("p").unwrap()), "末尾 1");
}

#[test]
fn saves_docx_header_and_footer_ruby_to_doc() {
    use word_headers::{Edit, Field, Target, Variant};
    let mut doc = Document::new(Kind::Document);
    let Content::Text(body) = &mut doc.content else {
        panic!("expected a Word document");
    };
    body[0].text = "本文".into();
    for (footer, base, reading) in [(false, "東京", "とうきょう"), (true, "京都", "きょうと")]
    {
        let target = Target {
            footer,
            variant: Variant::Default,
        };
        word_headers::edit(&mut doc, target, 0, Edit::Text(base.into())).unwrap();
        word_headers::edit(
            &mut doc,
            target,
            0,
            Edit::Align(if footer {
                ParagraphAlignment::Right
            } else {
                ParagraphAlignment::Center
            }),
        )
        .unwrap();
        word_headers::edit(
            &mut doc,
            target,
            0,
            Edit::RubyReading {
                selection: 0..base.len(),
                reading: reading.into(),
                base: None,
            },
        )
        .unwrap();
        word_headers::edit(
            &mut doc,
            target,
            0,
            Edit::InsertField {
                selection: base.len()..base.len(),
                field: if footer {
                    Field::SectionTotal
                } else {
                    Field::PageAndTotal
                },
            },
        )
        .unwrap();
    }
    // Word also represents page numbers as a sequence of run-level markers
    // and may split the instruction into multiple runs.
    let mut source = docx::write(&doc).unwrap();
    let mut header = source.get("word/header1.xml").unwrap();
    let paragraph = header.child_ns_mut("p", WORD_NS).unwrap();
    let mut format = docx::paragraph_format(paragraph);
    format.indent.left = 36.;
    format.indent.right = 8.;
    format.indent.first_line = 4.;
    format.before = 5.;
    format.after = Some(3.);
    format.line = Some(ParagraphLineSpacing::Exact(18.));
    docx::patch_paragraph_format(paragraph, &format);
    docx::patch_paragraph_tab(
        paragraph,
        2880,
        Some((TabAlignment::End, Some(TabLeader::Dot))),
    );
    let page = paragraph.children.iter().position(|node| matches!(node,
        Node::Element(field) if field.attr("w:instr").is_some_and(|text| text.trim() == "PAGE")
    )).unwrap();
    let mut start = paragraph.new_child("r");
    start.push(start.new_child("fldChar").with("w:fldCharType", "begin"));
    start.push(
        start
            .value_child("instrText", " PA")
            .with("xml:space", "preserve"),
    );
    let mut result = paragraph.new_child("r");
    result.push(
        result
            .value_child("instrText", "GE ")
            .with("xml:space", "preserve"),
    );
    result.push(
        result
            .new_child("fldChar")
            .with("w:fldCharType", "separate"),
    );
    result.push(result.value_child("t", "1"));
    result.push(result.new_child("fldChar").with("w:fldCharType", "end"));
    let mut tab = paragraph.new_child("r");
    tab.push(tab.new_child("tab"));
    paragraph.children.splice(
        page..=page,
        [
            Node::Element(tab),
            Node::Element(start),
            Node::Element(result),
        ],
    );
    source.put("word/header1.xml", &header);
    let mut doc = docx::read(source).unwrap();
    let path = std::env::temp_dir().join(format!("wxele-header-ruby-{}.doc", std::process::id()));
    let modern_path = path.with_extension("docx");
    crate::formats::save(&mut doc, &modern_path).unwrap();
    let mut doc = crate::formats::open(&modern_path).unwrap();
    std::fs::remove_file(modern_path).unwrap();
    let print_positions = |document: &Document| {
        let pages =
            crate::layout::pages(document, &mut crate::layout::TextEngine::default()).unwrap();
        ["東", "都"].map(|text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == text => {
                        Some([glyph.x, glyph.y])
                    }
                    _ => None,
                })
                .unwrap()
        })
    };
    let expected = print_positions(&doc);
    crate::formats::save(&mut doc, &path).unwrap();
    let saved = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    for (actual, expected) in print_positions(&saved).into_iter().zip(expected) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 1.,
                "print position: {actual} versus {expected}"
            );
        }
    }
    let package = docx::write(&saved).unwrap();
    for (slot, kind, reading, fields) in [
        (7, "header", "とうきょう", &["PAGE", "NUMPAGES"][..]),
        (9, "footer", "きょうと", &["SECTIONPAGES"][..]),
    ] {
        let part = package.get(&doc_header_part(slot, kind)).unwrap();
        assert_eq!(docx::ruby_readings(&part)[0].reading, reading);
        if kind == "header" {
            let paragraph = part.child("p").unwrap();
            let format = docx::paragraph_format(paragraph);
            assert_eq!(
                (
                    format.indent.left,
                    format.indent.right,
                    format.indent.first_line
                ),
                (36., 8., 4.)
            );
            assert_eq!(
                (format.before, format.after, format.line),
                (5., Some(3.), Some(ParagraphLineSpacing::Exact(18.)))
            );
            assert_eq!(
                format.tabs,
                vec![TabStop {
                    position: 144.,
                    alignment: TabAlignment::End,
                    leader: Some(TabLeader::Dot),
                }]
            );
            assert!(docx::paragraph_text(paragraph).contains('\t'));
        }
        assert_eq!(
            docx::paragraph_format(part.child("p").unwrap()).alignment,
            if kind == "header" {
                ParagraphAlignment::Center
            } else {
                ParagraphAlignment::Right
            }
        );
        assert_eq!(
            part.child("p")
                .unwrap()
                .elements()
                .filter_map(|node| node.attr("w:instr"))
                .collect::<Vec<_>>(),
            fields
        );
    }
}

#[test]
fn generated_doc_can_add_and_remove_header_and_footer_ruby() {
    use word_headers::{Edit, Field, Target, Variant};

    let path = std::env::temp_dir().join(format!("wxele-add-header-ruby-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("本文😀");
    crate::formats::save(&mut doc, &path).unwrap();
    let mut doc = crate::formats::open(&path).unwrap();
    let cases = [(false, "東京", "とうきょう"), (true, "京都", "きょうと")];
    let target = |footer| Target {
        footer,
        variant: Variant::Default,
    };
    for (footer, base, reading) in cases {
        let story = target(footer);
        word_headers::edit(&mut doc, story, 0, Edit::Text(base.into())).unwrap();
        word_headers::edit(
            &mut doc,
            story,
            0,
            Edit::RubyReading {
                selection: 0..base.len(),
                reading: reading.into(),
                base: None,
            },
        )
        .unwrap();
        word_headers::edit(
            &mut doc,
            story,
            0,
            Edit::InsertField {
                selection: base.len()..base.len(),
                field: Field::Page,
            },
        )
        .unwrap();
    }
    crate::formats::save(&mut doc, &path).unwrap();
    let mut doc = crate::formats::open(&path).unwrap();
    for remove in [false, true] {
        let package = docx::write(&doc).unwrap();
        assert_eq!(doc.text(), "本文😀");
        for ((footer, base, reading), (slot, kind)) in
            cases.into_iter().zip([(7, "header"), (9, "footer")])
        {
            let part = package.get(&doc_header_part(slot, kind)).unwrap();
            assert_eq!(
                docx::ruby_readings(&part).first().map(|ruby| ruby.reading.as_str()),
                (!remove).then_some(reading)
            );
            let paragraph = part.child("p").unwrap();
            assert!(docx::paragraph_text(paragraph).starts_with(base));
            assert!(paragraph.elements().any(|node| node.attr("w:instr") == Some("PAGE")));
            if !remove {
                word_headers::edit(
                    &mut doc,
                    target(footer),
                    0,
                    Edit::RemoveRuby { selection: 0..base.len() },
                )
                .unwrap();
            }
        }
        if !remove {
            crate::formats::save(&mut doc, &path).unwrap();
            doc = crate::formats::open(&path).unwrap();
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn keeps_first_and_even_header_ruby_and_blank_variants_in_doc() {
    use word_headers::{Edit, Target, Variant};
    let mut doc = Document::new(Kind::Document);
    doc.set_text("本文");
    for (footer, variant, base, reading) in [
        (false, Variant::Default, "東京", "とうきょう"),
        (false, Variant::First, "京都", "きょうと"),
        (true, Variant::Even, "大阪", "おおさか"),
    ] {
        let target = Target { footer, variant };
        word_headers::edit(&mut doc, target, 0, Edit::Text(base.into())).unwrap();
        word_headers::edit(
            &mut doc,
            target,
            0,
            Edit::RubyReading {
                selection: 0..base.len(),
                reading: reading.into(),
                base: None,
            },
        )
        .unwrap();
    }
    word_headers::set_flags(&mut doc, true, true).unwrap();
    let path =
        std::env::temp_dir().join(format!("wxele-header-variants-{}.doc", std::process::id()));
    crate::formats::save(&mut doc, &path).unwrap();
    let saved = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let package = docx::write(&saved).unwrap();
    let root = package.get("word/document.xml").unwrap();
    assert_eq!(
        word_headers::flags(&package, &root, 0).unwrap(),
        (true, true)
    );
    for (slot, kind, reading) in [
        (7, "header", "とうきょう"),
        (10, "header", "きょうと"),
        (8, "footer", "おおさか"),
    ] {
        let part = package.get(&doc_header_part(slot, kind)).unwrap();
        assert_eq!(docx::ruby_readings(&part)[0].reading, reading);
    }
    for (slot, kind) in [(6, "header"), (11, "footer")] {
        let part = package.get(&doc_header_part(slot, kind)).unwrap();
        assert!(docx::paragraph_text(part.child("p").unwrap()).is_empty());
    }
}

fn page_border_operands(borders: &Element) -> Result<Vec<u8>> {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    if borders
        .attrs
        .iter()
        .any(|(name, _)| !matches!(name.as_str(), "w:display" | "w:zOrder" | "w:offsetFrom"))
    {
        return Err(FALLBACK.into());
    }
    let display = match borders.attr("w:display") {
        None | Some("allPages") => 0,
        Some("firstPage") => 1,
        Some("notFirstPage") => 2,
        _ => return Err(FALLBACK.into()),
    };
    let z_order = match borders.attr("w:zOrder") {
        None | Some("front") => 0,
        Some("back") => 8,
        _ => return Err(FALLBACK.into()),
    };
    let offset = match borders.attr("w:offsetFrom") {
        None | Some("text") => 0,
        Some("page") => 32,
        _ => return Err(FALLBACK.into()),
    };
    let mut bytes = Vec::from(0x522Fu16.to_le_bytes());
    bytes.extend(u16::to_le_bytes(display | z_order | offset));
    let mut edges = [None; 4];
    for border in borders.elements() {
        let index = ["top", "left", "bottom", "right"]
            .iter()
            .position(|side| *side == border.local())
            .ok_or(FALLBACK)?;
        if border.namespace_uri() != Some(W)
            || edges[index].replace(border).is_some()
            || border.elements().next().is_some()
            || border.attrs.iter().any(|(name, _)| {
                !matches!(
                    name.as_str(),
                    "w:val" | "w:sz" | "w:space" | "w:color" | "w:shadow" | "w:frame"
                )
            })
        {
            return Err(FALLBACK.into());
        }
    }
    if edges.iter().all(Option::is_none) {
        return Err(FALLBACK.into());
    }
    for (index, border) in edges.into_iter().enumerate() {
        let Some(border) = border else { continue };
        let kind = DOC_PAGE_BORDER_STYLES
            .iter()
            .find_map(|&(code, style)| (border.attr("w:val") == Some(style)).then_some(code))
            .ok_or(FALLBACK)?;
        let width = border
            .attr("w:sz")
            .and_then(|value| value.parse::<u8>().ok())
            .filter(|width| *width >= 2)
            .ok_or(FALLBACK)?;
        let spacing = border
            .attr("w:space")
            .unwrap_or("0")
            .parse::<u8>()
            .ok()
            .filter(|space| *space <= 31)
            .ok_or(FALLBACK)?;
        let color = match border.attr("w:color").unwrap_or("auto") {
            "auto" => [0, 0, 0, 255],
            hex if hex.len() == 6 => {
                let rgb = u32::from_str_radix(hex, 16)
                    .map_err(|_| FALLBACK)?
                    .to_be_bytes();
                [rgb[1], rgb[2], rgb[3], 0]
            }
            _ => return Err(FALLBACK.into()),
        };
        let flag = |name| match border.attr(name) {
            None | Some("0" | "false" | "off") => Ok(0),
            Some("1" | "true" | "on") => Ok(1),
            _ => Err(FALLBACK),
        };
        bytes.extend((0xD234 + index as u16).to_le_bytes());
        bytes.push(8);
        bytes.extend(color);
        bytes.extend([
            width,
            kind,
            spacing | (flag("w:shadow")? << 5) | (flag("w:frame")? << 6),
            0,
        ]);
    }
    Ok(bytes)
}

fn first_page_borders(doc: &Document) -> Result<Option<Element>> {
    Ok(word_document(doc)?.as_ref().and_then(|root| {
        docx::page_sections(root)
            .first()
            .and_then(|(_, section)| page_borders(section))
            .cloned()
    }))
}

const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn page_borders(section: &Element) -> Option<&Element> {
    section.child_ns("pgBorders", WORD_NS)
}

fn replace_page_borders(
    doc: &mut Document,
    paragraph: usize,
    borders: Option<&Element>,
) -> Result<()> {
    docx::edit_section(doc, paragraph, |section| {
        section.remove_ns("pgBorders", WORD_NS);
        if let Some(borders) = borders {
            section.push(borders.clone());
            docx::order_section_properties(section);
        }
        true
    })?;
    Ok(())
}

fn initial_paragraphs(paragraphs: &[Paragraph]) -> Vec<Paragraph> {
    let mut paragraphs = paragraphs.to_vec();
    for paragraph in &mut paragraphs {
        paragraph.format.after.get_or_insert_with(|| {
            if paragraph.text.is_empty() {
                0.
            } else {
                (paragraph.style.size * 0.35 * 20.).round() / 20.
            }
        });
        paragraph
            .format
            .line
            .get_or_insert(ParagraphLineSpacing::Multiple(1.));
    }
    paragraphs
}

fn generated_table_marks(
    target: &mut Package,
    paragraph_count: usize,
) -> Result<Vec<doc_paragraph_grid::InitialParagraphMark>> {
    use super::super::docx_tables::{self, read_border};
    use doc_paragraph_grid::{InitialParagraphMark, Overrides, TablePlacement};
    const PART: &str = "word/document.xml";
    let mut root = target.get(PART)?;
    let metadata = docx_tables::read(&root)?;
    if metadata.tables.is_empty() {
        return Ok(Vec::new());
    }
    if metadata.paragraphs != paragraph_count {
        return Err(FALLBACK.into());
    }
    let mut marks: Vec<_> = (0..paragraph_count)
        .map(|_| InitialParagraphMark {
            unit: 13,
            in_table: false,
            covered_cells: 0,
            row: None,
        })
        .collect();
    let body = root.child_mut("body").ok_or(FALLBACK)?;
    let table_nodes: Vec<_> = body.elements().filter(|e| e.local() == "tbl").collect();
    if table_nodes.len() != metadata.tables.len() {
        return Err(FALLBACK.into());
    }
    for (table, xml) in metadata.tables.iter().zip(table_nodes) {
        if table.grid.is_empty() || table.grid.len() > 63 {
            return Err(FALLBACK.into());
        }
        let props = xml.child("tblPr").ok_or(FALLBACK)?;
        if props.elements().any(|e| {
            !matches!(
                e.local(),
                "tblW" | "tblLayout" | "tblBorders" | "tblCellMar" | "jc" | "tblInd"
            )
        }) {
            return Err(FALLBACK.into());
        }
        let mut placement = TablePlacement::default();
        placement.alignment = Some(match table.align.as_str() {
            "left" | "start" => 0,
            "center" => 1,
            "right" | "end" => 2,
            _ => return Err(FALLBACK.into()),
        });
        placement.autofit = Some(table.autofit);
        let indent = (table.indent * 20.).round();
        if !(-31560.0..=31680.).contains(&indent) {
            return Err(FALLBACK.into());
        }
        placement.indent = Some(indent as i16);
        placement.width = Some(preferred_legacy_table_width(table.width, 30000)?);
        let mut edges = vec![0_i16];
        for width in &table.grid {
            let width = (width * 20.).round();
            if !(1.0..=31680.).contains(&width) {
                return Err(FALLBACK.into());
            }
            let next = edges
                .last()
                .unwrap()
                .checked_add(width as i16)
                .filter(|&edge| edge <= 31680)
                .ok_or(FALLBACK)?;
            edges.push(next);
        }
        for (row, row_xml) in table
            .rows
            .iter()
            .zip(xml.elements().filter(|e| e.local() == "tr"))
        {
            if row_xml
                .elements()
                .any(|e| !matches!(e.local(), "tblPrEx" | "trPr" | "tc"))
                || row_xml.child("tblPrEx").is_some_and(|properties| {
                    properties
                        .elements()
                        .any(|e| !matches!(e.local(), "tblBorders" | "tblCellMar"))
                })
                || row_xml.child("trPr").is_some_and(|p| {
                    p.elements()
                        .any(|e| !matches!(
                            e.local(),
                            "trHeight" | "cantSplit" | "tblHeader"
                                | "gridBefore" | "gridAfter" | "wBefore" | "wAfter"
                        ))
                })
                || row_xml
                    .elements()
                    .filter(|e| e.local() == "tc")
                    .any(|cell| {
                        cell.elements()
                            .any(|e| e.local() != "p" && e.local() != "tcPr")
                            || cell.child("tcPr").is_some_and(|p| {
                                p.elements().any(|e| {
                                    !matches!(
                                        e.local(),
                                        "gridSpan"
                                            | "vMerge"
                                            | "tcW"
                                            | "vAlign"
                                            | "textDirection"
                                            | "noWrap"
                                            | "tcFitText"
                                            | "tcMar"
                                            | "tcBorders"
                                            | "shd"
                                    )
                                })
                            })
                    })
            {
                return Err(FALLBACK.into());
            }
            let exceptions = row_xml.child("tblPrEx");
            let mut margins = row.cells[0].margins;
            if let Some(padding) = exceptions.and_then(|e| e.child("tblCellMar")) {
                let sides = ["top", "right", "bottom", "left"];
                if padding.elements().count() != sides.len() {
                    return Err(FALLBACK.into());
                }
                for (margin, side) in margins.iter_mut().zip(sides) {
                    let width = padding
                        .child(side)
                        .filter(|e| e.attr("w:type") == Some("dxa"))
                        .and_then(|e| e.attr("w:w")?.parse::<u16>().ok())
                        .filter(|&width| width <= 31680)
                        .ok_or(FALLBACK)?;
                    *margin = f32::from(width) / 20.;
                }
            }
            let mut row_layout = Overrides::table_row(
                Some(if row.exact {
                    -(row.height * 20.).round() as i16
                } else {
                    (row.height * 20.).round() as i16
                }),
                Some(row.header),
                Some(row.cant_split),
            );
            row_layout.append_table_placement(placement);
            let [before, after] = row.omitted_widths
                .map(|width| width.map(|w| preferred_legacy_table_width(Some(w), 5000)).transpose());
            row_layout.append_omitted_widths([before?, after?]);
            let mut end = 0;
            // DOC stores absolute edge coordinates per row, but cell property
            // indices are relative to that row's first physical cell.
            let first = row.cells[0].column;
            let last = table.grid.len() - row.grid_after;
            let row_edges = &edges[first..=last];
            let count = last - first;
            let mut column = 0;
            for (cell, xml_cell) in row
                .cells
                .iter()
                .zip(row_xml.elements().filter(|e| e.local() == "tc"))
            {
                if cell.column != first + column || cell.span == 0 || column + cell.span > count {
                    return Err(FALLBACK.into());
                }
                let vertical = if cell.continuation {
                    Some(1)
                } else if cell.row_span > 1 {
                    Some(3)
                } else {
                    None
                };
                row_layout.append_cell_merges(column as u8, (column + cell.span) as u8, vertical);
                let changes = table_cell_edit(None, margins, cell)?;
                row_layout.append_cell_layout(column as u8, changes.layout);
                if xml_cell
                    .child("tcPr")
                    .and_then(|p| p.child("tcBorders"))
                    .is_some()
                {
                    row_layout.append_cell_borders(column as u8, changes.borders);
                }
                end = cell.paragraphs.end;
                for mark in marks.get_mut(cell.paragraphs.clone()).ok_or(FALLBACK)? {
                    mark.in_table = true;
                }
                marks[end - 1].unit = 7;
                marks[end - 1].covered_cells = cell.span - 1;
                column += cell.span;
            }
            if column != count {
                return Err(FALLBACK.into());
            }
            let width_count = u16::try_from(row_edges.len() * 2 + 2).map_err(|_| FALLBACK)?;
            let mut records = vec![8, 0xd6];
            records.extend(width_count.to_le_bytes());
            records.push(count as u8);
            records.extend(row_edges.iter().flat_map(|edge| edge.to_le_bytes()));
            if let Some(outline) = exceptions
                .and_then(|e| e.child("tblBorders"))
                .or_else(|| props.child("tblBorders"))
            {
                records.extend([0x13, 0xd6, 48]);
                for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                    let border = outline.child(side).map(read_border);
                    if let Some(border) = border.filter(|border| border.width > 0.) {
                        records.extend(legacy_cell_border(&border)?);
                    } else {
                        records.extend([0; 8]);
                    }
                }
            }
            records.extend([0x35, 0xd6, 5, 0, count as u8, 1, 0, 0]);
            records.extend(row_layout.table_records()?);
            for (index, side) in [0, 3, 2, 1].into_iter().enumerate() {
                let twips = (margins[side] * 20.).round();
                if !(0.0..=31680.).contains(&twips) {
                    return Err(FALLBACK.into());
                }
                let [low, high] = (twips as u16).to_le_bytes();
                records.extend([0x34, 0xd6, 6, 0, 1, 1 << index, 3, low, high]);
            }
            marks[end - 1].row = Some(records);
        }
    }
    let mut flattened = Vec::new();
    let empty = docx::paragraph(&Paragraph {
        text: String::new(),
        style: Style::default(),
        format: ParagraphFormat::default(),
        page_break_before: false,
    });
    let default_mark = empty.child("pPr").and_then(|p| p.child("rPr")).unwrap();
    let is_default_mark = |mark: &Element| {
        mark.attrs
            .iter()
            .all(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"))
            && mark.elements().count() == default_mark.elements().count()
            && mark
                .elements()
                .zip(default_mark.elements())
                .all(|(actual, expected)| {
                    actual.local() == expected.local()
                        && actual.namespace_uri() == expected.namespace_uri()
                        && actual.attr("w:val") == expected.attr("w:val")
                        && actual.attrs.iter().all(|(name, _)| {
                            name == "w:val" || name == "xmlns" || name.starts_with("xmlns:")
                        })
                        && actual.children.is_empty()
                })
    };
    for node in std::mem::take(&mut body.children) {
        if let Node::Element(element) = &node
            && element.local() == "tbl"
        {
            let mut paragraphs = Vec::new();
            docx::body_paragraphs(element, &mut paragraphs);
            for mut paragraph in paragraphs.into_iter().cloned() {
                // A new blank cell can carry the typing style on its single
                // empty run. The DOC projection also puts it on the paragraph
                // mark. Keep explicit marks and ambiguous runs untouched.
                const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
                let empty_cell = docx::paragraph_text(&paragraph).is_empty();
                if empty_cell
                    && paragraph.elements().filter(|e| e.local() == "r").count() == 1
                    && let Some(mark) = paragraph.child_ns("r", W)
                        .and_then(|run| run.child_ns("rPr", W)).cloned()
                    && let Some(props) = paragraph.child_ns_mut("pPr", W)
                    && props.child_ns("rPr", W).is_none()
                {
                    props.push(mark);
                    docx::order_paragraph_properties(props);
                }
                if !empty_cell
                    && let Some(properties) = paragraph.child_mut("pPr")
                    && properties.child("rPr").is_some_and(is_default_mark)
                {
                    // Inserting text in a new cell can leave the empty cell's
                    // default typing style on its paragraph mark.
                    properties.remove_ns(
                        "rPr",
                        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                    );
                }
                flattened.push(Node::Element(paragraph));
            }
        } else {
            flattened.push(node);
        }
    }
    body.children = flattened;
    target.put(PART, &root);
    Ok(marks)
}

const GENERATED_DOC_MARKER: &str = "/WxeleGenerated";

fn generated_doc_marker(word: &[u8], table: &[u8], data: &[u8]) -> Vec<u8> {
    use md4::{Digest, Md4};

    let mut digest = Md4::new();
    for stream in [word, table, data] {
        digest.update((stream.len() as u64).to_le_bytes());
        digest.update(stream);
    }
    let mut record = b"Wxele DOC 1\0".to_vec();
    record.extend_from_slice(&digest.finalize());
    record
}

fn is_generated_doc(bytes: &[u8]) -> Result<bool> {
    let mut file =
        cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    if !file.is_stream(GENERATED_DOC_MARKER)
        || file.walk().any(|entry| {
            !matches!(
                entry.path().to_str(),
                Some("/" | "/WordDocument" | "/0Table" | "/Data" | GENERATED_DOC_MARKER)
            )
        })
    {
        return Ok(false);
    }
    let word = compound_stream(&mut file, "/WordDocument")?;
    let table = compound_stream(&mut file, "/0Table")?;
    let data = if file.is_stream("/Data") {
        compound_stream(&mut file, "/Data")?
    } else {
        Vec::new()
    };
    Ok(compound_stream(&mut file, GENERATED_DOC_MARKER)?
        == generated_doc_marker(&word, &table, &data))
}

fn matches_generated_doc_without_marker(bytes: &[u8], doc: &Document, path: &Path) -> Result<bool> {
    let mut source =
        cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    if source.walk().any(|entry| {
        !matches!(
            entry.path().to_str(),
            Some("/" | "/WordDocument" | "/0Table" | "/Data")
        )
    }) {
        return Ok(false);
    }
    let Ok((_, rebuilt)) = generated_edit_document(doc).and_then(|mut doc| {
        doc.path = Some(path.to_path_buf());
        build_generated_document(&doc)
    }) else {
        return Ok(false);
    };
    let mut regenerated =
        cfb::CompoundFile::open(Cursor::new(rebuilt)).map_err(|error| error.to_string())?;
    for name in ["/WordDocument", "/0Table", "/Data"] {
        match (source.is_stream(name), regenerated.is_stream(name)) {
            (false, false) => (),
            (true, true)
                if compound_stream(&mut source, name)?
                    == compound_stream(&mut regenerated, name)? =>
            {
                ()
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn generated_table_shape(doc: &Document) -> Result<Vec<Vec<Vec<(usize, usize, usize, bool)>>>> {
    let Some(root) = word_document(doc)? else {
        return Ok(Vec::new());
    };
    let tables = super::super::docx_tables::read(&root)?;
    Ok(tables
        .tables
        .into_iter()
        .map(|table| {
            table
                .rows
                .into_iter()
                .map(|row| {
                    row.cells
                        .into_iter()
                        .map(|cell| (cell.column, cell.span, cell.row_span, cell.continuation))
                        .collect()
                })
                .collect()
        })
        .collect())
}

fn generated_edit_document(doc: &Document) -> Result<Document> {
    const PART: &str = "word/document.xml";
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let mut source = docx::write(doc)?;
    let mut root = source.get(PART)?;
    let normal = doc_paragraph_grid::ParagraphProperties::style_id(0);
    fn remove_normal(element: &mut Element, normal: &str) {
        if element.local() == "pPr"
            && element
                .child_ns("pStyle", W)
                .and_then(|style| style.attr("w:val"))
                == Some(normal)
        {
            element.remove_ns("pStyle", W);
        }
        // With only the generated Normal style these explicit defaults
        // cancel no inherited properties. The binary reader omits them.
        if element.local() == "pPr" && element.child_ns("pStyle", W).is_none() {
            element.children.retain(|node| !matches!(node, Node::Element(e)
                if e.namespace_uri() == Some(W) && e.attrs.len() == 1
                    && e.children.is_empty() && matches!((e.local(), e.attr("w:val")),
                        ("outlineLvl", Some("9")) | ("keepNext" | "keepLines", Some("0")))));
        }
        for child in element.elements_mut() {
            remove_normal(child, normal);
        }
        if element
            .child_ns("pPr", W)
            .is_some_and(|p| p.children.is_empty() && p.attrs.is_empty())
        {
            element.remove_ns("pPr", W);
        }
    }
    remove_normal(&mut root, &normal);
    source.put(PART, &root);

    let styles = source.get("word/styles.xml")?;
    let default_paragraph = Paragraph {
        text: String::new(),
        style: Style::default(),
        format: ParagraphFormat::default(),
        page_break_before: false,
    };
    let projected_normal = initial_paragraphs(std::slice::from_ref(&default_paragraph));
    let normal_properties =
        docx::projected_paragraph_properties(&projected_normal[0], &default_paragraph, None);
    let default_properties = |element: &Element| {
        element
            .elements()
            .map(Element::bytes)
            .eq(normal_properties.elements().map(Element::bytes))
    };
    if styles.elements().any(|style| {
        style.local() != "style"
            || style.attr("w:styleId") != Some(&normal)
            || style.elements().any(|child| match child.local() {
                "name" => child.attr("w:val") != Some("Normal"),
                "pPr" => !default_properties(child),
                _ => true,
            })
    }) {
        return Err(FALLBACK.into());
    }
    source.parts.remove("word/styles.xml");
    for (path, key) in [
        ("word/_rels/document.xml.rels", "Target"),
        ("[Content_Types].xml", "PartName"),
    ] {
        let mut markup = source.get(path)?;
        markup.children.retain(|node| {
            !matches!(node, Node::Element(element) if element.attr(key) == Some("/word/styles.xml"))
        });
        source.put(path, &markup);
    }
    let converted = docx::read(source)?;
    if converted.text() != doc.text() || converted.print != doc.print {
        return Err(FALLBACK.into());
    }
    let mut rebuilt = doc.clone();
    let Content::Text(paragraphs) = &mut rebuilt.content else {
        return Err(FALLBACK.into());
    };
    for paragraph in paragraphs {
        if paragraph.format.paragraph_style_id.as_deref() == Some(&normal) {
            paragraph.format.paragraph_style_id = None;
        }
    }
    rebuilt.package = converted.package;
    rebuilt.word_document_xml = converted.word_document_xml;
    rebuilt.word_parts = converted.word_parts;
    Ok(rebuilt)
}

fn normalize_generated_doc_projection(package: &mut Package) -> Result<()> {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const PART: &str = "word/document.xml";
    const RELS: &str = "word/_rels/document.xml.rels";
    const TYPES: &str = "[Content_Types].xml";
    const SETTINGS_REL: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";
    // The binary round trip verifies these settings separately. Allow the
    // reader and writer to use different part names and omit default values.
    if let Some(path) =
        super::super::docx_theme::related_part(package, "settings", "word/settings.xml")?
    {
        let settings = package.get(&path)?;
        let supported = settings.namespace_uri() == Some(W)
            && settings.local() == "settings"
            && settings.attrs.iter().all(|(name, _)| name.starts_with("xmlns:"))
            && settings.children.iter().all(|node| matches!(node, Node::Element(child)
                if child.namespace_uri() == Some(W) && child.children.is_empty()
                    && match child.local() {
                        "defaultTabStop" => child.attrs.len() == 1
                            && child.attr("w:val").and_then(|value| value.parse::<u16>().ok()).is_some_and(|value| value > 0),
                        "mirrorMargins" | "gutterAtTop" => child.attrs.is_empty(),
                        _ => false,
                    }));
        if supported {
            package.parts.remove(&path);
            let mut rels = package.get(RELS)?;
            rels.children.retain(|node| !matches!(node, Node::Element(rel)
                if rel.attr("Type") == Some(SETTINGS_REL)
                    && rel.attr("Target").and_then(|target| super::super::resolve_part(PART, target).ok()).as_ref() == Some(&path)));
            package.put(RELS, &rels);
            let mut types = package.get(TYPES)?;
            let name = format!("/{path}");
            types.children.retain(|node| {
                !matches!(node, Node::Element(part)
                if part.attr("PartName") == Some(&name))
            });
            package.put(TYPES, &types);
        }
    }
    let mut root = package.get(PART)?;
    // Imported DOCX tables can come from a minimal document without an
    // explicit final section. Compare its defaults to the same generated
    // defaults as a new document, without discarding explicit page settings.
    root.ensure_namespace("r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships");
    root.children.retain(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()));
    let body = root.child_ns_mut("body", W).ok_or(FALLBACK)?;
    body.children.retain(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()));
    if body.child_ns("sectPr", W).is_none_or(|section| {
        section.child_ns("pgSz", W).is_none() || section.child_ns("pgMar", W).is_none()
    }) {
        let defaults = docx::write(&Document::new(Kind::Document))?.get(PART)?;
        let section = defaults.child_ns("body", W)
            .and_then(|b| b.child_ns("sectPr", W)).ok_or(FALLBACK)?;
        if let Some(explicit) = body.child_ns_mut("sectPr", W) {
            // Paper size and margins can independently use document defaults.
            for name in ["pgSz", "pgMar"] {
                if explicit.child_ns(name, W).is_none() {
                    explicit.push(section.child_ns(name, W).ok_or(FALLBACK)?.clone());
                }
            }
            docx::order_section_properties(explicit);
        } else {
            body.push(section.clone());
        }
    }
    for paragraph in body
        .elements_mut()
        .filter(|e| e.namespace_uri() == Some(W) && e.local() == "p")
    {
        paragraph
            .attrs
            .retain(|(name, value)| name != "xmlns:w" || value != W);
        // The binary reader emits East Asian fonts before hAnsi, while
        // generated paragraph marks emit them last. Attribute order is immaterial.
        if let Some(mark) = paragraph.child_ns_mut("pPr", W)
            .and_then(|props| props.child_ns_mut("rPr", W))
        {
            if let Some(fonts) = mark.child_ns_mut("rFonts", W) {
                fonts.attrs.sort();
            }
            // A present toggle with no value means enabled, just like w:val="1".
            for name in ["b", "i", "strike"] {
                if let Some(toggle) = mark.child_ns_mut(name, W)
                    && matches!(toggle.attr("w:val"), Some("1" | "true" | "on"))
                {
                    toggle.remove_attribute("w:val");
                }
            }
        }
        if docx::paragraph_text(paragraph).is_empty()
            && let Some(properties) = paragraph.child_ns_mut("pPr", W)
            && properties.child_ns("rPr", W).is_some_and(|mark| {
                mark.attrs.is_empty()
                    && mark.children.len() == 2
                    && ["color", "sz"]
                        .into_iter()
                        .zip(["192332", "22"])
                        .all(|(name, value)| {
                            mark.child_ns(name, W).is_some_and(|e| {
                                e.attrs.len() == 1
                                    && e.attr("w:val") == Some(value)
                                    && e.children.is_empty()
                            })
                        })
            })
        {
            properties.remove_ns("rPr", W);
        }
        if paragraph.child_ns("pPr", W).is_some_and(|p| p.attrs.is_empty() && p.children.is_empty()) {
            paragraph.remove_ns("pPr", W);
        }
    }
    if let Some(section) = body.child_ns_mut("sectPr", W) {
        section
            .attrs
            .retain(|(name, value)| name != "xmlns:w" || value != W);
        if section.child_ns("type", W).is_some_and(|kind| {
            kind.attrs.len() == 1
                && kind.attr("w:val") == Some("nextPage")
                && kind.children.is_empty()
        }) {
            section.remove_ns("type", W);
        }
        if let Some(margins) = section.child_ns_mut("pgMar", W) {
            if margins.attr("w:gutter") == Some("0") {
                margins.remove_attribute("w:gutter");
            }
            margins.attrs.sort();
        }
    }
    package.put(PART, &root);
    for path in [TYPES, "_rels/.rels", RELS] {
        if package.parts.contains_key(path) {
            let markup = package.get(path)?;
            package.put(path, &markup);
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct GeneratedRuby {
    paragraph: usize,
    base: Range<usize>,
    instruction: String,
}

fn generated_ruby_projection(package: &mut Package) -> Result<Vec<GeneratedRuby>> {
    const PART: &str = "word/document.xml";
    let styles = super::super::docx_styles::Styles::read(package)?;
    let mut root = package.get(PART)?;
    let body = root.child_ns_mut("body", WORD_NS).ok_or(FALLBACK)?;
    let fields = project_generated_ruby(body, &styles)?;
    if !fields.is_empty() {
        package.put(PART, &root);
    }
    Ok(fields)
}

fn project_generated_ruby(
    story: &mut Element,
    styles: &super::super::docx_styles::Styles,
) -> Result<Vec<GeneratedRuby>> {
    fn paragraphs_mut<'a>(element: &'a mut Element, paragraphs: &mut Vec<&'a mut Element>) {
        if element.namespace_uri() == Some(WORD_NS) && element.local() == "p" {
            paragraphs.push(element);
            return;
        }
        for child in element.elements_mut() {
            paragraphs_mut(child, paragraphs);
        }
    }
    let mut paragraphs = Vec::new();
    paragraphs_mut(story, &mut paragraphs);
    let mut fields = Vec::new();
    for (index, paragraph) in paragraphs.into_iter().enumerate() {
        let mut offset = 0;
        let mut children = Vec::new();
        for node in std::mem::take(&mut paragraph.children) {
            let Node::Element(run) = &node else {
                children.push(node);
                continue;
            };
            if run.namespace_uri() == Some(WORD_NS) && run.local() == "pPr" {
                children.push(node);
                continue;
            }
            if run.child_ns("ruby", WORD_NS).is_none() {
                offset += docx::paragraph_text(run).len();
                children.push(node);
                continue;
            }
            if run.namespace_uri() != Some(WORD_NS)
                || run.local() != "r"
                || run.attrs.iter().any(|(name, _)| !name.starts_with("xmlns:"))
            {
                return Err(FALLBACK.into());
            }
            let outer = run.child_ns("rPr", WORD_NS);
            let mut ordinary = Vec::new();
            let flush = |ordinary: &mut Vec<Node>, children: &mut Vec<Node>| {
                if !ordinary.is_empty() {
                    let mut parts = std::mem::take(ordinary);
                    if let Some(properties) = outer {
                        parts.insert(0, Node::Element(properties.clone()));
                    }
                    children.push(Node::Element(run.clone_with_children(parts)));
                }
            };
            for part in &run.children {
                let Node::Element(ruby) = part else {
                    if matches!(part, Node::Text(text) if text.trim().is_empty()) {
                        continue;
                    }
                    return Err(FALLBACK.into());
                };
                if ruby.namespace_uri() != Some(WORD_NS) || ruby.local() != "ruby" {
                    if ruby.namespace_uri() != Some(WORD_NS) || ruby.local() != "rPr" {
                        offset += docx::paragraph_text(ruby).len();
                        ordinary.push(part.clone());
                    }
                    continue;
                }
                flush(&mut ordinary, &mut children);
                if ruby.attrs.iter().any(|(name, _)| !name.starts_with("xmlns:"))
                    || ruby.elements().count() != 3
                {
                    return Err(FALLBACK.into());
                }
                let properties = ruby.child_ns("rubyPr", WORD_NS).ok_or(FALLBACK)?;
                if properties.elements().any(|property| {
                    property.namespace_uri() != Some(WORD_NS)
                        || !matches!(
                            property.local(),
                            "rubyAlign" | "hps" | "hpsRaise" | "hpsBaseText" | "lid"
                        )
                        || property.attrs.iter().any(|(name, _)| name != "w:val")
                        || property.elements().next().is_some()
                        || property.local() == "lid" && property.attr("w:val") != Some("ja-JP")
                }) {
                    return Err(FALLBACK.into());
                }
                let mut readings = docx::ruby_readings(ruby);
                let reading = readings.pop().ok_or(FALLBACK)?;
                let instruction = generated_ruby_instruction(ruby, &reading)?;
                let end = offset + reading.base.len();
                fields.push(GeneratedRuby {
                    paragraph: index,
                    base: offset..end,
                    instruction,
                });
                let mut parent = ruby.child_ns("rubyBase", WORD_NS).ok_or(FALLBACK)?.clone();
                let base_size = super::super::word_runs::ruby_base_size(Some(properties));
                super::super::word_selection::apply_ruby_base_properties(
                    &mut parent,
                    outer,
                    base_size,
                    styles,
                )?;
                children.extend(parent.children);
                offset = end;
            }
            flush(&mut ordinary, &mut children);
        }
        paragraph.children = children;
    }
    Ok(fields)
}

fn generated_ruby_instruction(ruby: &Element, reading: &docx::RubyReadingValue) -> Result<String> {
    use super::super::{word_runs::RubyAlignment as A, word_selection::valid_ruby_text};
    if !valid_ruby_text(&reading.reading)
        || !valid_ruby_text(&reading.base)
        || reading.base.trim() != reading.base
    {
        return Err(FALLBACK.into());
    }
    let (justification, overlay) = match reading.alignment {
        A::Center => (0, r"\ac"),
        A::DistributeLetter => (1, r"\ad"),
        A::DistributeSpace => (2, r"\ad"),
        A::Start | A::Left => (3, r"\al"),
        A::End => (4, r"\ar"),
        _ => return Err(FALLBACK.into()),
    };
    let size = reading
        .size
        .filter(|size| (1..=200).contains(size))
        .ok_or(FALLBACK)?;
    let raise = reading
        .raise_half_points
        .filter(|raise| raise % 2 == 0)
        .ok_or(FALLBACK)? / 2;
    let rt = ruby.child_ns("rt", WORD_NS).ok_or(FALLBACK)?;
    let run = rt.child_ns("r", WORD_NS).ok_or(FALLBACK)?;
    if rt.elements().count() != 1
        || run.attrs.iter().any(|(name, _)| !name.starts_with("xmlns:"))
        || run.elements().any(|element| {
            element.namespace_uri() != Some(WORD_NS) || !matches!(element.local(), "t" | "rPr")
        })
    {
        return Err(FALLBACK.into());
    }
    let mut font = None;
    if let Some(properties) = run.child_ns("rPr", WORD_NS) {
        for property in properties.elements() {
            match property.local() {
                "sz" if property.attr("w:val").and_then(|value| value.parse().ok()) == Some(size) => {
                }
                "rFonts" => {
                    for (name, value) in &property.attrs {
                        if name == "w:hint" && value == "eastAsia" {
                            continue;
                        }
                        if !matches!(name.as_str(), "w:eastAsia" | "w:ascii" | "w:hAnsi" | "w:cs")
                            || !valid_ruby_text(value)
                            || value.len() > 128
                            || value.contains(['"', '\\'])
                            || font.is_some_and(|previous| previous != value)
                        {
                            return Err(FALLBACK.into());
                        }
                        font = Some(value);
                    }
                }
                _ => return Err(FALLBACK.into()),
            }
        }
    }
    let font = font.map_or_else(String::new, |font| format!(r#" \* "Font:{font}""#));
    let reading_text = String::from_utf16(&ruby_units(&reading.reading, true)).map_err(|_| FALLBACK)?;
    let base = String::from_utf16(&ruby_units(&reading.base, true)).map_err(|_| FALLBACK)?;
    Ok(format!(
        r#" EQ \* jc{justification}{font} \* hps{size} \o{overlay}(\s\up {raise}({reading_text}),{base})"#
    ))
}

fn simplify_generated_header_fields(
    paragraph: &mut Element,
    valid_run: impl Fn(&Element) -> bool,
) -> Result<()> {
    let is =
        |node: &Element, name: &str| node.namespace_uri() == Some(WORD_NS) && node.local() == name;
    if !paragraph
        .elements()
        .any(|run| is(run, "r") && run.elements().any(|node| is(node, "fldChar")))
    {
        return Ok(());
    }
    let mut output = Vec::new();
    let mut field: Option<(Element, String, bool)> = None;
    for node in std::mem::take(&mut paragraph.children) {
        let Node::Element(run) = &node else {
            if matches!(&node, Node::Text(text) if text.trim().is_empty()) {
                continue;
            }
            return Err(FALLBACK.into());
        };
        if !is(run, "r") {
            if field.is_some() {
                return Err(FALLBACK.into());
            }
            output.push(node);
            continue;
        }
        let properties = run.child_ns("rPr", WORD_NS).cloned().map(Node::Element);
        for item in &run.children {
            let Node::Element(child) = item else {
                if matches!(item, Node::Text(text) if text.trim().is_empty()) {
                    continue;
                }
                return Err(FALLBACK.into());
            };
            if is(child, "rPr") {
                continue;
            }
            if is(child, "fldChar") {
                if !child.children.is_empty()
                    || !valid_run(
                        &run.clone_with_children(properties.clone().into_iter().collect()),
                    )
                    || child.attrs.iter().any(|(name, value)| match name.as_str() {
                        "w:fldCharType" => false,
                        "w:dirty" => !matches!(value.as_str(), "1" | "0" | "true" | "false"),
                        "w:fldLock" => !matches!(value.as_str(), "0" | "false"),
                        _ => !name.starts_with("xmlns:"),
                    })
                {
                    return Err(FALLBACK.into());
                }
                match child.attr("w:fldCharType") {
                    Some("begin") if field.is_none() => {
                        field = Some((paragraph.new_child("fldSimple"), String::new(), false));
                    }
                    Some("separate") => {
                        let (_, _, separated) = field.as_mut().ok_or(FALLBACK)?;
                        if std::mem::replace(separated, true) {
                            return Err(FALLBACK.into());
                        }
                    }
                    Some("end") => {
                        let (element, instruction, _) = field.take().ok_or(FALLBACK)?;
                        output.push(Node::Element(element.with("w:instr", &instruction)));
                    }
                    _ => return Err(FALLBACK.into()),
                }
            } else if is(child, "instrText") {
                let (_, instruction, false) = field.as_mut().ok_or(FALLBACK)? else {
                    return Err(FALLBACK.into());
                };
                if child.elements().next().is_some() {
                    return Err(FALLBACK.into());
                }
                instruction.push_str(&child.text());
            } else {
                let fragment = run.clone_with_children(
                    properties
                        .clone()
                        .into_iter()
                        .chain([item.clone()])
                        .collect(),
                );
                match field.as_mut() {
                    Some((element, _, true)) => element.push(fragment),
                    Some(_) => return Err(FALLBACK.into()),
                    None => output.push(Node::Element(fragment)),
                }
            }
        }
    }
    if field.is_some() {
        return Err(FALLBACK.into());
    }
    paragraph.children = output;
    Ok(())
}

fn generated_header_properties_supported(properties: &Element) -> bool {
    let mut seen = BTreeSet::new();
    properties.elements().all(|property| {
        property.namespace_uri() == Some(WORD_NS)
            && seen.insert(property.local())
            && match property.local() {
                "jc" => {
                    property.children.is_empty()
                        && property.attrs.len() == 1
                        && matches!(
                            property.attr("w:val"),
                            Some(
                                "left"
                                    | "start"
                                    | "center"
                                    | "right"
                                    | "end"
                                    | "both"
                                    | "distribute"
                            )
                        )
                }
                "tabs" => {
                    let mut positions = BTreeSet::new();
                    property.attrs.is_empty()
                        && property.elements().all(|tab| {
                            tab.namespace_uri() == Some(WORD_NS)
                                && tab.local() == "tab"
                                && tab.children.is_empty()
                                && tab.attrs.iter().all(|(name, _)| {
                                    matches!(name.as_str(), "w:pos" | "w:val" | "w:leader")
                                })
                                && tab
                                    .attr("w:pos")
                                    .and_then(docx::measure_twips)
                                    .is_some_and(|pos| positions.insert(pos))
                                && matches!(
                                    tab.attr("w:val"),
                                    Some(
                                        "left"
                                            | "start"
                                            | "center"
                                            | "right"
                                            | "end"
                                            | "decimal"
                                            | "bar"
                                    )
                                )
                                && matches!(
                                    tab.attr("w:leader"),
                                    None | Some(
                                        "none"
                                            | "dot"
                                            | "hyphen"
                                            | "underscore"
                                            | "heavy"
                                            | "middleDot"
                                    )
                                )
                        })
                }
                "ind" => {
                    property.children.is_empty()
                        && property.attrs.iter().all(|(name, value)| {
                            matches!(
                                name.as_str(),
                                "w:left"
                                    | "w:right"
                                    | "w:start"
                                    | "w:end"
                                    | "w:firstLine"
                                    | "w:hanging"
                            ) && docx::page_measure_points(value).is_some()
                        })
                }
                "spacing" => {
                    property.children.is_empty()
                        && property
                            .attrs
                            .iter()
                            .all(|(name, value)| match name.as_str() {
                                "w:before" | "w:after" => docx::page_measure_points(value)
                                    .is_some_and(|points| points >= 0.),
                                "w:lineRule" => {
                                    matches!(value.as_str(), "auto" | "exact" | "atLeast")
                                }
                                "w:line"
                                    if matches!(
                                        property.attr("w:lineRule"),
                                        Some("exact" | "atLeast")
                                    ) =>
                                {
                                    docx::page_measure_points(value)
                                        .is_some_and(|points| points >= 0.)
                                }
                                "w:line" => value.parse::<u16>().is_ok(),
                                "w:beforeAutospacing" | "w:afterAutospacing" => matches!(
                                    value.as_str(),
                                    "0" | "false" | "off" | "1" | "true" | "on"
                                ),
                                "w:beforeLines" | "w:afterLines" => value.parse::<u32>().is_ok(),
                                _ => false,
                            })
                }
                _ => false,
            }
    })
}

fn generated_header_text(
    package: &Package,
    mut part: Element,
    strict: bool,
) -> Result<Vec<Paragraph>> {
    let base_size = ((Style::default().size * 2.).round() as u16).to_string();
    if strict
        && part.elements().flat_map(Element::elements).any(|run| {
            run.elements()
                .filter(|node| node.local() == "ruby")
                .any(|ruby| {
                    ruby.child_ns("rubyPr", WORD_NS)
                        .and_then(|props| props.child_ns("hpsBaseText", WORD_NS))
                        .and_then(|size| size.attr("w:val"))
                        .is_some_and(|size| size != base_size)
                })
        })
    {
        return Err(FALLBACK.into());
    }
    let valid_run = |run: &Element| {
        run.namespace_uri() == Some(WORD_NS)
            && run.local() == "r"
            && run.elements().all(|node| {
                node.namespace_uri() == Some(WORD_NS)
                    && match node.local() {
                        "t" | "tab" | "br" => {
                            node.elements().next().is_none()
                                && (node.local() != "br" || node.attrs.is_empty())
                        }
                        "rPr" => node.elements().all(|property| {
                            property.namespace_uri() == Some(WORD_NS)
                                && matches!(property.local(), "sz" | "szCs")
                                && property.attr("w:val") == Some(base_size.as_str())
                        }),
                        _ => false,
                    }
            })
    };
    for paragraph in part.elements_mut() {
        simplify_generated_header_fields(paragraph, valid_run)?;
    }
    let styles = super::super::docx_styles::Styles::read(package)?;
    let fields = project_generated_ruby(&mut part, &styles)?;
    let mut fields = fields.into_iter().peekable();
    let mut story = Vec::new();
    for (index, paragraph) in part.elements().enumerate() {
        if paragraph.namespace_uri() != Some(WORD_NS) || paragraph.local() != "p" {
            return Err(FALLBACK.into());
        }
        if strict
            && paragraph.elements().any(|run| {
                if run.namespace_uri() != Some(WORD_NS) {
                    return true;
                }
                match run.local() {
                    "pPr" => !generated_header_properties_supported(run),
                    "r" => !valid_run(run),
                    "fldSimple" => !run.elements().all(valid_run),
                    _ => true,
                }
            })
        {
            return Err(FALLBACK.into());
        }
        let text = docx::paragraph_text(paragraph);
        if text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n'))
        {
            return Err(FALLBACK.into());
        }
        let mut encoded = String::new();
        let mut cursor = 0;
        let mut paragraph_fields = Vec::new();
        while fields.peek().is_some_and(|field| field.paragraph == index) {
            let field = fields.next().unwrap();
            paragraph_fields.push((field.base, std::borrow::Cow::Owned(field.instruction)));
        }
        let mut offset = 0;
        for child in paragraph.elements().filter(|child| child.local() != "pPr") {
            let end = offset + docx::paragraph_text(child).len();
            if child.namespace_uri() == Some(WORD_NS) && child.local() == "fldSimple" {
                let instruction = child.attr("w:instr").ok_or(FALLBACK)?.trim();
                if !doc_pagination_instruction(instruction)
                    || instruction.chars().any(char::is_control)
                    || child.attrs.iter().any(|(name, value)| {
                        name != "w:instr"
                            && !name.starts_with("xmlns:")
                            && !(name == "w:dirty"
                                && matches!(value.as_str(), "true" | "1" | "false" | "0"))
                    })
                {
                    return Err(FALLBACK.into());
                }
                paragraph_fields.push((offset..end, std::borrow::Cow::Borrowed(instruction)));
            }
            offset = end;
        }
        paragraph_fields.sort_by_key(|(range, _)| (range.start, range.end));
        for (range, instruction) in paragraph_fields {
            encoded.push_str(text.get(cursor..range.start).ok_or(FALLBACK)?);
            encoded.push('\u{13}');
            encoded.push_str(&instruction);
            encoded.push('\u{14}');
            encoded.push_str(text.get(range.clone()).ok_or(FALLBACK)?);
            encoded.push('\u{15}');
            cursor = range.end;
        }
        encoded.push_str(text.get(cursor..).ok_or(FALLBACK)?);
        let mut output = initial_header_paragraph(&encoded);
        let format = docx::paragraph_format(paragraph);
        output.format.alignment = format.alignment;
        output.format.tabs = format.tabs;
        output.format.indent = format.indent;
        output.format.before = format.before;
        output.format.after = format.after.filter(|&value| value != 0.);
        output.format.before_lines = format.before_lines;
        output.format.after_lines = format.after_lines;
        output.format.before_auto = format.before_auto;
        output.format.after_auto = format.after_auto;
        output.format.line = format
            .line
            .filter(|&line| line != ParagraphLineSpacing::Multiple(1.));
        story.push(output);
    }
    if story.is_empty() || fields.peek().is_some() {
        return Err(FALLBACK.into());
    }
    Ok(story)
}

struct GeneratedHeaders {
    stories: Vec<Vec<Paragraph>>,
    first: Vec<bool>,
    even: bool,
}

fn take_generated_headers(package: &mut Package) -> Result<Option<GeneratedHeaders>> {
    const DOCUMENT: &str = "word/document.xml";
    const RELS: &str = "word/_rels/document.xml.rels";
    const TYPES: &str = "[Content_Types].xml";
    let mut root = package.get(DOCUMENT)?;
    let refs = |node: &Element| {
        node.namespace_uri() == Some(WORD_NS)
            && matches!(node.local(), "headerReference" | "footerReference")
    };
    let sections = docx::page_sections(&root);
    let (_, even) = word_headers::flags(package, &root, 0)?;
    if sections.is_empty()
        || (!even
            && !sections.iter().any(|(_, section)| {
                section.elements().any(refs)
                    || section.child_ns("titlePg", WORD_NS).is_some()
            }))
    {
        return Ok(None);
    }
    let mut rels = word_headers::relationships(package)?;
    let mut types = package.get(TYPES)?;
    let mut stories = vec![Vec::new(); sections.len() * 6];
    let mut first = Vec::with_capacity(sections.len());
    let mut paths = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut inherited = [false; 6];
    for (section_index, (_, section)) in sections.into_iter().enumerate() {
        let (title_page, _) = word_headers::flags(package, &root, section_index)?;
        first.push(title_page);
        for reference in section.elements().filter(|node| refs(node)) {
            let kind = reference
                .local()
                .strip_suffix("Reference")
                .ok_or(FALLBACK)?;
            if reference.attrs.iter().any(|(name, _)| {
                !matches!(name.as_str(), "w:type" | "r:id") && !name.starts_with("xmlns:")
            }) || reference.elements().next().is_some()
            {
                return Err(FALLBACK.into());
            }
            let variant = reference.attr("w:type").unwrap_or("default");
            let variant_index = DOC_HEADER_VARIANTS
                .iter()
                .position(|&slot| slot == (kind, variant))
                .ok_or(FALLBACK)?;
            let index = section_index * 6 + variant_index;
            let id = reference.attr("r:id").ok_or(FALLBACK)?;
            let mut matches = rels.elements().filter(|rel| rel.attr("Id") == Some(id));
            let rel = matches.next().ok_or(FALLBACK)?;
            if matches.next().is_some()
                || rel.attr("TargetMode").is_some()
                || rel.attr("Type")
                    != Some(&format!(
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}"
                    ))
                || !stories[index].is_empty()
            {
                return Err(FALLBACK.into());
            }
            let path = super::super::resolve_part(DOCUMENT, rel.attr("Target").ok_or(FALLBACK)?)?;
            let part = package.get(&path).map_err(|_| FALLBACK)?;
            let tag = if kind == "header" { "hdr" } else { "ftr" };
            if part.namespace_uri() != Some(WORD_NS) || part.local() != tag {
                return Err(FALLBACK.into());
            }
            stories[index] = generated_header_text(package, part, true)?;
            ids.insert(id.to_owned());
            paths.insert(path);
        }
        // An absent slot in a later section inherits a preceding story.
        for variant in 0..6 {
            let story = &mut stories[section_index * 6 + variant];
            let active = (even && matches!(variant, 0 | 2)) || (title_page && variant >= 4);
            if active && !inherited[variant] && story.is_empty() {
                story.push(initial_header_paragraph(""));
            }
            inherited[variant] |= !story.is_empty();
        }
    }
    rels.children.retain(|node| !matches!(node, Node::Element(rel) if rel.attr("Id").is_some_and(|id| ids.contains(id))));
    types.children.retain(|node| !matches!(node, Node::Element(entry) if entry.attr("PartName").and_then(|name| name.strip_prefix('/')).is_some_and(|path| paths.contains(path))));
    for path in paths {
        package.parts.remove(&path);
    }
    let body = root.child_ns_mut("body", WORD_NS).ok_or(FALLBACK)?;
    let strip_references = |section: &mut Element| -> Result<()> {
        section.children.retain(|node| !matches!(node, Node::Element(reference) if refs(reference)));
        remove_generated_header_flag(section, "titlePg")
    };
    strip_references(body.child_ns_mut("sectPr", WORD_NS).ok_or(FALLBACK)?)?;
    for paragraph in body.elements_mut().filter(|node| node.local() == "p") {
        if let Some(section) = paragraph.child_ns_mut("pPr", WORD_NS)
            .and_then(|properties| properties.child_ns_mut("sectPr", WORD_NS))
        {
            strip_references(section)?;
        }
    }
    package.put(DOCUMENT, &root);
    package.put(RELS, &rels);
    package.put(TYPES, &types);
    if let Some(path) =
        super::super::docx_theme::related_part(package, "settings", "word/settings.xml")?
    {
        let mut settings = package.get(&path)?;
        remove_generated_header_flag(&mut settings, "evenAndOddHeaders")?;
        package.put(&path, &settings);
    }
    Ok(Some(GeneratedHeaders {
        stories,
        first,
        even,
    }))
}

fn remove_generated_header_flag(parent: &mut Element, name: &str) -> Result<()> {
    let mut flags = parent
        .elements()
        .filter(|element| element.namespace_uri() == Some(WORD_NS) && element.local() == name);
    if let Some(flag) = flags.next() {
        if flags.next().is_some()
            || !flag.children.is_empty()
            || flag.attrs.iter().any(|(key, value)| {
                key != "w:val"
                    || !matches!(value.as_str(), "1" | "0" | "true" | "false" | "on" | "off")
            })
        {
            return Err(FALLBACK.into());
        }
        drop(flags);
        parent.remove_ns(name, WORD_NS);
    }
    Ok(())
}

fn expand_generated_ruby(
    paragraphs: &mut [Paragraph],
    runs: &mut [(Range<usize>, ProjectedRun)],
    fields: &[GeneratedRuby],
) -> Result<()> {
    let mut fields = fields.iter().peekable();
    let mut insertions = Vec::new();
    let mut extra = 0;
    let mut start = 0;
    let mut paragraph_starts = BTreeSet::new();
    for (index, paragraph) in paragraphs.iter_mut().enumerate() {
        paragraph_starts.insert(start);
        let original = &paragraph.text;
        let mut text = String::new();
        let mut end = 0;
        while let Some(field) = fields.next_if(|field| field.paragraph == index) {
            text.push_str(original.get(end..field.base.start).ok_or(FALLBACK)?);
            text.push('\u{13}');
            text.push_str(&field.instruction);
            text.push('\u{14}');
            extra += field.instruction.len() + 2;
            insertions.push((start + field.base.start, extra));
            text.push_str(original.get(field.base.clone()).ok_or(FALLBACK)?);
            text.push('\u{15}');
            extra += 1;
            insertions.push((start + field.base.end, extra));
            end = field.base.end;
        }
        start += original.len() + 1;
        if end > 0 {
            text.push_str(&original[end..]);
            paragraph.text = text;
        }
    }
    if fields.peek().is_some() {
        return Err(FALLBACK.into());
    }
    let expanded = |offset, include_boundary| {
        let count = insertions.partition_point(|&(position, _)| {
            position < offset || (include_boundary && position == offset)
        });
        offset + count.checked_sub(1).map_or(0, |index| insertions[index].1)
    };
    for (range, _) in runs {
        range.start = expanded(range.start, !paragraph_starts.contains(&range.start));
        range.end = expanded(range.end, true);
    }
    Ok(())
}

fn normalize_ruby_projection_geometry(package: &mut Package) -> Result<()> {
    // The saved DOC is separately checked for the effective paper and margins.
    const PART: &str = "word/document.xml";
    let mut root = package.get(PART)?;
    root.ensure_namespace(
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    root.children.retain(|node| {
        !matches!(node, Node::Text(text) if text.trim().is_empty())
    });
    let body = root.child_ns_mut("body", WORD_NS).ok_or(FALLBACK)?;
    body.children.retain(|node| {
        !matches!(node, Node::Text(text) if text.trim().is_empty())
    });
    if let Some(section) = body.child_ns_mut("sectPr", WORD_NS) {
        section.children.retain(|node| {
            !matches!(node, Node::Element(element)
                if element.namespace_uri() == Some(WORD_NS) && element.children.is_empty()
                && match element.local() {
                    "pgSz" => element.attrs.iter().all(|(name, _)| {
                        matches!(name.as_str(), "w:w" | "w:h" | "w:orient")
                    }),
                    "pgMar" => element.attrs.iter().all(|(name, _)| {
                        matches!(name.as_str(), "w:top" | "w:right" | "w:bottom" | "w:left"
                            | "w:header" | "w:footer" | "w:gutter")
                    }),
                    _ => false,
                })
        });
    }
    package.put(PART, &root);
    Ok(())
}

struct GeneratedSectionLayout {
    end: usize,
    print: PrintSettings,
    start: SectionStart,
    fixed_margins: [bool; 2],
    gutter: u16,
    rtl_gutter: bool,
    paper_sources: [Option<u16>; 2],
    paper_code: Option<u16>,
    alignment: PageAlignment,
    page_start: Option<u32>,
    page_format: docx::PageNumberFormat,
    columns: docx::SectionColumns,
    vertical: bool,
    grid: SectionGrid,
    lines: Option<(LineNumberMode, LineNumberDetails)>,
    borders: Vec<u8>,
}

fn paper_source_edits(codes: [Option<u16>; 2]) -> impl Iterator<Item = (u16, u32)> {
    [0x5007, 0x5008]
        .into_iter()
        .zip(codes)
        .filter_map(|(opcode, code)| code.map(|code| (opcode, u32::from(code))))
}

fn word_boolean(value: &str) -> bool {
    matches!(value, "0" | "1" | "true" | "false" | "on" | "off")
}

fn generated_section_columns_supported(columns: &Element) -> bool {
    let equal = !matches!(columns.attr("w:equalWidth"), Some("0" | "false" | "off"));
    columns.attrs.iter().all(|(name, value)| match name.as_str() {
        "w:num" => value.parse::<usize>().is_ok(),
        "w:space" => docx::page_measure_points(value).is_some_and(|points| points >= 0.),
        "w:sep" | "w:equalWidth" => word_boolean(value),
        _ => false,
    }) && if equal {
        columns.children.is_empty()
    } else {
        columns.children.iter().all(|node| matches!(node, Node::Element(column)
            if column.namespace_uri() == Some(WORD_NS)
                && column.local() == "col"
                && column.children.is_empty()
                && column.attrs.iter().all(|(name, _)| matches!(name.as_str(), "w:w" | "w:space"))))
    }
}

fn explicit_paper_code(section: &Element) -> Option<&str> {
    section.child_ns("pgSz", WORD_NS)?.attr("w:code")
}

fn generated_paper_code(section: &Element) -> Result<Option<u16>> {
    let Some(value) = explicit_paper_code(section) else {
        return Ok(None);
    };
    let code = value.parse::<u16>().map_err(|_| FALLBACK)?;
    if code == 0 || docx::section_paper_code(section) != Some(u32::from(code)) {
        return Err(FALLBACK.into());
    }
    Ok(Some(code))
}

fn take_generated_section_layout(
    package: &mut Package,
    final_print: &PrintSettings,
    paragraph_count: usize,
) -> Result<Vec<GeneratedSectionLayout>> {
    const PART: &str = "word/document.xml";
    let mut root = package.get(PART)?;
    let sections = docx::page_sections(&root);
    let mut layout = Vec::with_capacity(sections.len());
    for ((end, section), print) in sections
        .iter()
        .zip(docx::section_prints(&sections, final_print))
    {
        // Only remove properties whose DOC encoding and read-back are checked.
        if !section
            .attrs
            .iter()
            .all(|(name, value)| name == "xmlns:w" && value == WORD_NS)
            || section.children.iter().any(|node| {
                let Node::Element(child) = node else {
                    return true;
                };
                if child.namespace_uri() != Some(WORD_NS) {
                    return true;
                }
                if child.local() == "cols" {
                    return !generated_section_columns_supported(child);
                }
                if child.local() == "pgBorders" {
                    return false; // Checked by page_border_operands below.
                }
                if !child.children.is_empty() {
                    return true;
                }
                let allowed = match child.local() {
                    "type" | "vAlign" | "bidi" | "textDirection" => &["w:val"][..],
                    "lnNumType" => &["w:start", "w:countBy", "w:distance", "w:restart"],
                    "pgNumType" => &["w:start", "w:fmt"],
                    "docGrid" => &["w:type", "w:linePitch", "w:charSpace"],
                    "paperSrc" => &["w:first", "w:other"],
                    "rtlGutter" => &[],
                    "pgSz" => &["w:w", "w:h", "w:orient", "w:code"],
                    "pgMar" => &[
                        "w:left", "w:right", "w:top", "w:bottom", "w:header", "w:footer",
                        "w:gutter",
                    ],
                    _ => return true,
                };
                child.attrs.iter().any(|(name, value)| {
                    !allowed.contains(&name.as_str())
                        || match name.as_str() {
                            "w:val" if child.local() == "vAlign" => {
                                !matches!(value.as_str(), "top" | "center" | "bottom" | "both")
                            }
                            "w:val" if child.local() == "bidi" => !word_boolean(value),
                            "w:val" if child.local() == "textDirection" => {
                                !matches!(value.as_str(), "lrTb" | "lr" | "tbRl" | "rl")
                            }
                            "w:type" => !matches!(
                                value.as_str(), "default" | "lines" | "linesAndChars" | "snapToChars"
                            ),
                            "w:charSpace" => value.parse::<i32>().is_err(),
                            "w:restart" => !matches!(
                                value.as_str(), "newPage" | "newSection" | "continuous"
                            ),
                            "w:start" if child.local() == "lnNumType" => value.parse::<u16>().is_err(),
                            "w:val" | "w:fmt" => false,
                            "w:start" => value.parse::<u32>().map_or(true, |start| start > 2_147_483_646),
                            "w:orient" => !matches!(value.as_str(), "portrait" | "landscape"),
                            "w:top" | "w:bottom" => value.parse::<i16>().is_err(),
                            _ => value.parse::<u16>().is_err(),
                        }
                })
            })
        {
            return Err(FALLBACK.into());
        }
        let (page_start, page_format) = docx::section_number_properties(section);
        layout.push(GeneratedSectionLayout {
            end: *end,
            print,
            start: docx::section_start(section).ok_or(FALLBACK)?,
            fixed_margins: docx_headers::Headers::section_fixed_vertical_margins(section),
            gutter: u16::try_from(docx_headers::Headers::section_gutter_twips(section))
                .map_err(|_| FALLBACK)?,
            rtl_gutter: docx_headers::Headers::section_rtl_gutter(section),
            paper_sources: docx::section_paper_source_codes(section),
            paper_code: generated_paper_code(section)?,
            alignment: PageAlignment::read(section),
            page_start,
            page_format: page_format.ok_or(FALLBACK)?,
            columns: docx::section_columns(Some(section))?,
            vertical: docx::vertical_section(section),
            grid: (
                docx_headers::Headers::section_line_grid_twips(section),
                docx_headers::Headers::section_character_grid(section),
            ),
            lines: section_line_numbers(section),
            borders: page_borders(section).map(page_border_operands).transpose()?.unwrap_or_default(),
        });
    }
    if layout.last().map(|section| section.end) != Some(paragraph_count)
        || layout.first().is_none_or(|section| section.end == 0)
        || layout.windows(2).any(|pair| pair[0].end >= pair[1].end)
    {
        return Err(FALLBACK.into());
    }
    let body = root.child_ns_mut("body", WORD_NS).ok_or(FALLBACK)?;
    if body.child_ns("sectPr", WORD_NS).is_none()
        || body.elements().any(|child| {
            child.namespace_uri() != Some(WORD_NS)
                || !matches!(child.local(), "p" | "tbl" | "sectPr")
        })
    {
        return Err(FALLBACK.into());
    }
    body.remove_ns("sectPr", WORD_NS);
    for paragraph in body.elements_mut().filter(|child| child.local() == "p") {
        if let Some(properties) = paragraph.child_ns_mut("pPr", WORD_NS) {
            properties.remove_ns("sectPr", WORD_NS);
            if properties.children.is_empty() && properties.attrs.is_empty() {
                paragraph.remove_ns("pPr", WORD_NS);
            }
        }
    }
    if !docx::page_sections(&root).is_empty() {
        return Err(FALLBACK.into());
    }
    package.put(PART, &root);
    Ok(layout)
}

fn section_line_numbers(section: &Element) -> Option<(LineNumberMode, LineNumberDetails)> {
    let mode = docx::line_number_mode(section);
    (mode != LineNumberMode::Off).then(|| (mode, LineNumberDetails::read(section)))
}

fn doc_section_break_code(kind: SectionStart) -> u32 {
    match kind {
        SectionStart::Continuous => 0,
        SectionStart::Column => 1,
        SectionStart::Next => 2,
        SectionStart::Even => 3,
        SectionStart::Odd => 4,
    }
}

fn build_generated_document(doc: &Document) -> Result<(Document, Vec<u8>)> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err(FALLBACK.into());
    };
    let geometry = PrintSettings {
        landscape: doc.print.landscape,
        paper: doc.print.paper.clone(),
        margin: doc.print.margin,
        margins: doc.print.margins,
        custom_paper: doc.print.custom_paper,
        ..Default::default()
    };
    if geometry != doc.print
        || paragraphs.is_empty()
        || paragraphs.iter().any(|paragraph| {
            paragraph.format.paragraph_style_id.is_some()
                || paragraph
                    .text
                    .chars()
                    .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n'))
        })
    {
        return Err(FALLBACK.into());
    }
    let has_named_font = paragraphs
        .iter()
        .any(|paragraph| paragraph.style.font != "sans-serif");
    let interval = word_headers::default_tab_interval(doc)?;
    let tab_twips = (interval * 20.).round();
    if !(1. ..=f32::from(u16::MAX)).contains(&tab_twips) {
        return Err(FALLBACK.into());
    }
    let binding = word_headers::binding_layout(doc)?;
    let alignment = docx::section_page_alignment(doc, 0)?;
    let (_, page_start, page_format) = docx::section_page_number(doc, 0)?;
    let page_format = page_format.ok_or(FALLBACK)?;
    let line_settings = |doc: &Document| -> Result<_> {
        Ok(docx::section_line_number_settings(doc, 0)?
            .filter(|(_, mode, _)| *mode != LineNumberMode::Off)
            .map(|(_, mode, details)| (mode, details)))
    };
    let line_numbers = line_settings(doc)?;
    let vertical = docx::section_vertical(doc, 0)?;
    let fixed_vertical_margins = docx::section_fixed_vertical_margins(doc, 0)?;
    let grid = |doc: &Document| -> Result<SectionGrid> {
        Ok((
            docx::section_line_grid(doc, 0)?.1,
            docx::section_character_grid(doc, 0)?.1,
        ))
    };
    let source_grid = grid(doc)?;
    let borders = first_page_borders(doc)?;
    let first_border_bytes = borders
        .as_ref()
        .map(page_border_operands)
        .transpose()?
        .unwrap_or_default();
    let (_, columns) = docx::section_column_settings(doc, 0)?;
    let paper_sources = |doc: &Document| -> Result<_> {
        Ok(word_document(doc)?.as_ref().map_or([None; 2], |root| {
            docx::page_sections(root).first().map_or([None; 2], |(_, section)| {
                docx::section_paper_source_codes(section)
            })
        }))
    };
    let paper_code = |doc: &Document| -> Result<Option<u16>> {
        word_document(doc)?.as_ref()
            .and_then(|root| docx::page_sections(root).first().map(|(_, section)| *section))
            .map(generated_paper_code)
            .transpose()
            .map(Option::flatten)
    };
    let first_paper_code = paper_code(doc)?;
    let source_codes = paper_sources(doc)?;
    let mut section_edits = Vec::new();
    let mut section_layout = Vec::new();
    let mut following_sections = Vec::new();
    let (_, gutter, rtl_gutter) = docx::section_gutter(doc, 0)?;
    let gutter = u16::try_from(gutter).map_err(|_| FALLBACK)?;
    let mut mixed_runs = None;
    let mut ruby_fields = Vec::new();
    let mut headers = None;
    let mut table_marks = Vec::new();
    let mut table_target = None;
    if doc.package.is_some() || doc.word_document_xml.is_some() || !doc.word_parts.is_empty() {
        // A plain paragraph model can also represent the visible text of a richer
        // DOCX. Only compare a patched source, so rebuilding the body cannot
        // hide unsupported content before the comparison.
        if crate::formats::docx_text_edit::source_paragraph_count(doc)? != Some(paragraphs.len()) {
            return Err(FALLBACK.into());
        }
        let mut plain = Document::new(Kind::Document);
        plain.content = doc.content.clone();
        plain.print = geometry.clone();
        if let Some(code) = first_paper_code {
            let print = docx::section_page_settings(doc, 0)?.1;
            docx::set_section_paper(&mut plain, 0, &print, Some(u32::from(code)))?;
            section_edits.push((0x5026, u32::from(code)));
        }
        word_headers::set_default_tab_interval(&mut plain, interval)?;
        word_headers::set_binding_layout(&mut plain, binding)?;
        if gutter != 0 {
            docx::write_section_gutter(&mut plain, 0, u32::from(gutter))?;
        }
        if rtl_gutter {
            docx::set_section_rtl_gutter(&mut plain, 0, true)?;
        }
        if source_codes.iter().any(Option::is_some) {
            docx::write_section_paper_sources(&mut plain, 0, source_codes)?;
            section_edits.extend(paper_source_edits(source_codes));
        }
        docx::set_section_page_alignment(&mut plain, 0, alignment)?;
        docx::set_section_page_number(&mut plain, 0, page_start)?;
        docx::set_section_page_number_format(&mut plain, 0, page_format)?;
        if vertical {
            docx::set_section_vertical(&mut plain, 0, true)?;
            section_edits.push((0x5033, 1));
        }
        for (side, fixed) in fixed_vertical_margins.into_iter().enumerate() {
            if fixed {
                docx::set_section_fixed_vertical_margin(&mut plain, 0, side == 1, true)?;
            }
        }
        if line_numbers.is_some() {
            section_edits.extend(line_number_edits(&mut plain, 0, None, line_numbers)?);
        }
        section_edits.extend(column_edits(
            &mut plain,
            0,
            &docx::SectionColumns::default(),
            &columns,
        )?);
        section_edits.extend(grid_edits(&mut plain, 0, (0, None), source_grid)?);
        if borders.is_some() {
            replace_page_borders(&mut plain, 0, borders.as_ref())?;
        }
        let mut plain = docx::write(&plain)?;
        let mut target = docx::write(doc)?;
        headers = take_generated_headers(&mut target)?;
        if headers.as_ref().is_some_and(|headers| headers.first[0]) {
            section_edits.push((0x300A, 1)); // sprmSFTitlePage
        }
        if docx::page_sections(&target.get("word/document.xml")?).len() > 1 {
            section_layout =
                take_generated_section_layout(&mut target, &geometry, paragraphs.len())?;
            {
                let mut root = plain.get("word/document.xml")?;
                root.child_ns_mut("body", WORD_NS)
                    .ok_or(FALLBACK)?
                    .remove_ns("sectPr", WORD_NS);
                plain.put("word/document.xml", &root);
            }
            for (index, section) in section_layout.iter().enumerate() {
                let mut edits = Vec::new();
                if let Some(next) = section_layout.get(index + 1) {
                    edits.push((0x3009, doc_section_break_code(next.start)));
                }
                if index > 0 && headers.as_ref().is_some_and(|headers| headers.first[index]) {
                    edits.push((0x300A, 1)); // sprmSFTitlePage
                }
                if index == 0 {
                    section_edits.extend(edits);
                } else {
                    edits.extend(paper_source_edits(section.paper_sources));
                    edits.extend(section.paper_code.map(|code| (0x5026, u32::from(code))));
                    let default_columns = docx::SectionColumns::default();
                    if section.vertical {
                        edits.push((0x5033, 1));
                    }
                    if section.columns != default_columns || section.grid != (0, None) || section.lines.is_some() {
                        let mut template = Document::new(Kind::Document);
                        template.print = section.print.clone();
                        if section.gutter != 0 {
                            docx::write_section_gutter(&mut template, 0, u32::from(section.gutter))?;
                        }
                        word_headers::set_binding_layout(&mut template, binding)?;
                        if section.vertical {
                            docx::set_section_vertical(&mut template, 0, true)?;
                        }
                        edits.extend(column_edits(
                            &mut template,
                            0,
                            &default_columns,
                            &section.columns,
                        )?);
                        edits.extend(grid_edits(&mut template, 0, (0, None), section.grid)?);
                        if section.lines.is_some() {
                            edits.extend(line_number_edits(&mut template, 0, None, section.lines)?);
                        }
                    }
                    following_sections.push((
                        section_layout[index - 1].end,
                        initial_section_properties(
                            &section.print,
                            &InitialWordOptions {
                                fixed_vertical_margins: section.fixed_margins,
                                gutter: section.gutter,
                                rtl_gutter: section.rtl_gutter,
                                alignment: section.alignment,
                                page_start: section.page_start,
                                page_format: section.page_format,
                                page_borders: &section.borders,
                                section_edits: edits.as_slice(),
                                ..InitialWordOptions::default()
                            },
                        )?,
                    ));
                }
            }
        }
        if docx::document_has_ruby(doc)? {
            ruby_fields = generated_ruby_projection(&mut target)?;
            if (ruby_fields.is_empty() && headers.is_none())
                || ruby_fields.len() != docx::body_ruby_markup(doc)?.len()
            {
                return Err(FALLBACK.into());
            }
        }
        let original_target = target.clone();
        table_marks = generated_table_marks(&mut target, paragraphs.len())?;
        if !table_marks.is_empty() {
            table_target = Some(original_target);
        }
        resolve_conversion_run_theme(&mut target, &plain)?;
        if doc
            .path
            .as_deref()
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("doc"))
            || table_target.is_some()
            || !ruby_fields.is_empty()
            || headers.is_some()
            || !section_layout.is_empty()
        {
            normalize_generated_doc_projection(&mut plain)?;
            normalize_generated_doc_projection(&mut target)?;
        }
        if !ruby_fields.is_empty() || headers.is_some() {
            normalize_ruby_projection_geometry(&mut plain)?;
            normalize_ruby_projection_geometry(&mut target)?;
        }
        if !same_legacy_projection(&plain, &target)? {
            let plain = plain_run_projection(&plain)?.ok_or(FALLBACK)?;
            let projection = plain_run_projection(&target)?.ok_or(FALLBACK)?;
            if !same_legacy_projection(&plain, &projection)? {
                return Err(format!("文書の段落またはページ設定を維持できません。{FALLBACK}"));
            }
            mixed_runs = Some(normalized_characters(&target)?);
        } else if has_named_font || !ruby_fields.is_empty() {
            mixed_runs = Some(normalized_characters(&target)?);
        }
    } else if has_named_font {
        mixed_runs = Some(normalized_characters(&docx::write(doc)?)?);
    }
    let mut default_font = None;
    if let Some(runs) = &mut mixed_runs
        && (has_named_font
            || runs
                .iter()
                .any(|(_, run)| run.fonts.iter().any(Option::is_some)))
        && runs
            .iter()
            .any(|(_, run)| run.fonts[..3].iter().any(Option::is_none))
    {
        let family = doc_character_grid::default_document_font()?;
        for (_, run) in runs.iter_mut() {
            for slot in &mut run.fonts[..3] {
                slot.get_or_insert_with(|| family.clone());
            }
        }
        *runs = merge_character_ranges(std::mem::take(runs));
        default_font = Some(family);
    }
    let expected = initial_paragraphs(paragraphs);
    let encoded = if ruby_fields.is_empty() {
        None
    } else {
        let mut paragraphs = expected.clone();
        let mut runs = mixed_runs.clone().ok_or(FALLBACK)?;
        expand_generated_ruby(&mut paragraphs, &mut runs, &ruby_fields)?;
        Some((paragraphs, runs))
    };
    let (encoded_paragraphs, encoded_runs) = encoded.as_ref().map_or(
        (expected.as_slice(), mixed_runs.as_deref()),
        |(paragraphs, runs)| (paragraphs.as_slice(), Some(runs.as_slice())),
    );
    let mut data = Vec::new();
    let (word, table) = initial_document_streams_with_runs(
        encoded_paragraphs,
        section_layout
            .first()
            .map_or(&geometry, |section| &section.print),
        InitialWordOptions {
            tab_twips: tab_twips as u16,
            binding,
            gutter,
            rtl_gutter,
            alignment,
            page_start,
            page_format,
            fixed_vertical_margins,
            following_sections: &following_sections,
            section_edits: &section_edits,
            page_borders: &first_border_bytes,
            ruby_fields: !ruby_fields.is_empty(),
            headers: headers.as_ref().map(|headers| headers.stories.as_slice()),
            even_headers: headers.as_ref().is_some_and(|headers| headers.even),
        },
        encoded_runs,
        default_font.as_deref(),
        &table_marks,
        &mut data,
    )?;
    let saved = read_doc_streams(&word, &table, &data)?;
    if !section_layout.is_empty() {
        let root = word_document(&saved)?.ok_or(FALLBACK)?;
        let sections = docx::page_sections(&root);
        if sections.len() != section_layout.len() {
            return Err(FALLBACK.into());
        }
        for ((end, section), expected) in sections.iter().zip(&section_layout) {
            let mut geometry = PrintSettings::default();
            docx::section_print(section, &mut geometry);
            if *end != expected.end
                || docx::section_start(section) != Some(expected.start)
                || docx_headers::Headers::section_fixed_vertical_margins(section)
                    != expected.fixed_margins
                || docx_headers::Headers::section_gutter_twips(section) != u32::from(expected.gutter)
                || docx_headers::Headers::section_rtl_gutter(section) != expected.rtl_gutter
                || docx::section_paper_source_codes(section) != expected.paper_sources
                || generated_paper_code(section)? != expected.paper_code
                || PageAlignment::read(section) != expected.alignment
                || docx::section_columns(Some(section))? != expected.columns
                || docx::vertical_section(section) != expected.vertical
                || (
                    docx_headers::Headers::section_line_grid_twips(section),
                    docx_headers::Headers::section_character_grid(section),
                ) != expected.grid
                || section_line_numbers(section) != expected.lines
                || page_borders(section).map(page_border_operands).transpose()?.unwrap_or_default()
                    != expected.borders
                || docx::section_number_properties(section)
                    != (expected.page_start, Some(expected.page_format))
                || page_edits(None, &geometry)? != page_edits(None, &expected.print)?
            {
                return Err(FALLBACK.into());
            }
        }
    }
    if let Some(headers) = &headers {
        let projected = docx::write(&saved)?;
        let root = projected.get("word/document.xml")?;
        let sections = docx::page_sections(&root);
        if sections.len() != headers.first.len() {
            return Err(FALLBACK.into());
        }
        for (index, first) in headers.first.iter().enumerate() {
            if word_headers::flags(&projected, &root, index)? != (*first, headers.even) {
                return Err(FALLBACK.into());
            }
        }
        for (index, story) in headers
            .stories
            .iter()
            .enumerate()
            .filter(|(_, story)| !story.is_empty())
        {
            let path = doc_header_part(6 + index, DOC_HEADER_VARIANTS[index % 6].0);
            if generated_header_text(&projected, projected.get(&path)?, false)? != *story {
                return Err(FALLBACK.into());
            }
        }
    }
    if let Some(target) = &table_target {
        let mut projected = docx::write(&saved)?;
        let target_document = target.get("word/document.xml")?;
        let projected_document = projected.get("word/document.xml")?;
        let requested = super::super::docx_tables::read(&target_document)?;
        let recovered = super::super::docx_tables::read(&projected_document)?;
        if requested.tables.len() != recovered.tables.len()
            || requested
                .tables
                .iter()
                .zip(&recovered.tables)
                .any(|(before, after)| {
                    before.grid != after.grid
                        || before.rows.len() != after.rows.len()
                        || before.rows.iter().zip(&after.rows).any(|(before, after)| {
                            before.cells.len() != after.cells.len()
                                || before
                                    .cells
                                    .iter()
                                    .zip(&after.cells)
                                    .any(|(before, after)| {
                                        before.column != after.column
                                            || before.span != after.span
                                            || before.row_span != after.row_span
                                            || before.continuation != after.continuation
                                            || before.paragraphs != after.paragraphs
                                    })
                        })
                })
        {
            return Err(format!("表の列幅またはセルの位置を維持できません。{FALLBACK}"));
        }
        if !stage_table_layouts(&mut projected, target)?.is_empty() {
            return Err(format!("表の書式を維持できません。{FALLBACK}"));
        }
    }
    let Content::Text(reopened) = &saved.content else {
        return Err(FALLBACK.into());
    };
    let normal = doc_paragraph_grid::ParagraphProperties::style_id(0);
    let matches = reopened.len() == expected.len()
        && reopened.iter().zip(expected).all(|(actual, mut expected)| {
            expected.format.paragraph_style_id = Some(normal.clone());
            if !ruby_fields.is_empty() && !expected.text.is_empty() {
                // The DOC reader exposes the first visible run as the paragraph
                // style. Character formatting on these runs is verified below.
                expected.style = actual.style.clone();
            }
            if expected.style.font == "sans-serif"
                && let Some(family) = &default_font
                && actual.style.font == *family
            {
                expected.style.font.clone_from(family);
            }
            *actual == expected
        });
    let (_, saved_gutter, saved_rtl_gutter) = docx::section_gutter(&saved, 0)?;
    let (_, saved_start, saved_format) = docx::section_page_number(&saved, 0)?;
    if !matches
        || page_edits(None, &saved.print)? != page_edits(None, &geometry)?
        || word_headers::default_tab_interval(&saved)? != interval
        || word_headers::binding_layout(&saved)? != binding
        || (saved_gutter, saved_rtl_gutter) != (u32::from(gutter), rtl_gutter)
        || paper_sources(&saved)? != source_codes
        || paper_code(&saved)? != first_paper_code
        || docx::section_page_alignment(&saved, 0)? != alignment
        || (saved_start, saved_format) != (page_start, Some(page_format))
        || line_settings(&saved)? != line_numbers
        || grid(&saved)? != source_grid
        || first_page_borders(&saved)?
            .as_ref()
            .map(page_border_operands)
            .transpose()?
            .unwrap_or_default()
            != first_border_bytes
        || docx::section_vertical(&saved, 0)? != vertical
        || docx::section_fixed_vertical_margins(&saved, 0)? != fixed_vertical_margins
        || docx::section_column_settings(&saved, 0)?.1 != columns
    {
        return Err(FALLBACK.into());
    }
    if let Some(runs) = mixed_runs {
        let mut projected = docx::write(&saved)?;
        if !ruby_fields.is_empty() && generated_ruby_projection(&mut projected)? != ruby_fields {
            return Err(FALLBACK.into());
        }
        // DOC materializes default color and size on runs whose DOCX
        // properties were implicit. All other character properties and the
        // UTF-16 ranges still have to agree after reopening.
        let defaults = !ruby_fields.is_empty() || table_target.is_some();
        let expected_runs = normalized_generated_runs(runs, defaults);
        let saved_runs = normalized_generated_runs(normalized_characters(&projected)?, defaults);
        if saved_runs != expected_runs {
            return Err(format!("文字の書式を維持できません。{FALLBACK}"));
        }
    }
    let mut file =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new()))
            .map_err(|error| error.to_string())?;
    for (stream, bytes) in [("/WordDocument", &word), ("/0Table", &table)] {
        file.create_stream(stream)
            .and_then(|mut stream| stream.write_all(bytes))
            .map_err(|error| error.to_string())?;
    }
    if !data.is_empty() {
        file.create_stream("/Data")
            .and_then(|mut stream| stream.write_all(&data))
            .map_err(|error| error.to_string())?;
    }
    file.create_stream(GENERATED_DOC_MARKER)
        .and_then(|mut stream| stream.write_all(&generated_doc_marker(&word, &table, &data)))
        .map_err(|error| error.to_string())?;
    file.flush().map_err(|error| error.to_string())?;
    Ok((saved, file.into_inner().into_inner()))
}

#[test]
fn generated_doc_preserves_page_variants_without_header_references() {
    use word_headers::{Target, Variant};

    let mut source = Document::new(Kind::Document);
    source.set_text("First section\nSecond section");
    docx::set_section_break_before(&mut source, 1, SectionStart::Next).unwrap();
    word_headers::set_flags_at(&mut source, true, true, 1).unwrap();
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let root = word_document(&source).unwrap().unwrap();
    assert!(docx::page_sections(&root).iter().all(|(_, section)| {
        section.child_ns("headerReference", WORD_NS).is_none()
            && section.child_ns("footerReference", WORD_NS).is_none()
    }));

    let (reopened, _) = build_generated_document(&source).unwrap();
    let package = docx::write(&reopened).unwrap();
    let root = package.get("word/document.xml").unwrap();
    assert_eq!(word_headers::flags(&package, &root, 0).unwrap(), (false, true));
    assert_eq!(word_headers::flags(&package, &root, 1).unwrap(), (true, true));
    for footer in [false, true] {
        for variant in [Variant::First, Variant::Even] {
            let target = Target { footer, variant };
            let view = word_headers::view_at(&reopened, target, 0, 1).unwrap();
            assert!(view.paragraphs.iter().all(String::is_empty));
        }
    }
    assert_eq!(reopened.text(), source.text());
}

#[test]
fn generated_doc_roundtrips_section_headers_and_footers() {
    use word_headers::{Edit, Target, Variant};

    let mut source = Document::new(Kind::Document);
    source.set_text("First section\nSecond section\nContinued");
    let Content::Text(paragraphs) = &mut source.content else {
        panic!();
    };
    paragraphs[2].page_break_before = true;
    docx::set_section_break_before(&mut source, 1, SectionStart::Next).unwrap();
    let paper = PrintSettings {
        custom_paper: Some([595.3, 841.9]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut source, 0, &paper, None).unwrap();
    docx::set_section_paper(&mut source, 1, &paper, None).unwrap();
    let header = Target { footer: false, variant: Variant::Default };
    let footer = Target { footer: true, variant: Variant::Default };
    let first_header = Target { footer: false, variant: Variant::First };
    word_headers::set_flags_at(&mut source, true, false, 1).unwrap();
    for (target, section, text) in [
        (header, 0, "Shared 東京🦀"),
        (footer, 0, "First footer"),
        (footer, 1, "Tiếng Việt"),
        (first_header, 1, "Second title page"),
    ] {
        word_headers::edit_at(&mut source, target, 0, section, Edit::Text(text.into())).unwrap();
    }
    let path = std::env::temp_dir().join(format!("wxele-section-headers-{}.doc", new_chart_id()));
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let mut converted = source.clone();
    crate::formats::save(&mut converted, &path).unwrap();
    let reopened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let view = |target, section| word_headers::view_at(&reopened, target, 0, section).unwrap();
    assert_eq!(view(header, 1).paragraphs, ["Shared 東京🦀"]);
    assert_eq!(view(footer, 0).paragraphs, ["First footer"]);
    assert_eq!(view(footer, 1).paragraphs, ["Tiếng Việt"]);
    assert_eq!(view(first_header, 1).paragraphs, ["Second title page"]);
    let print = |document: &Document, label: &str| {
        use crate::layout::Draw;

        let mut engine = crate::layout::TextEngine::default();
        let pages = crate::layout::pages(document, &mut engine).unwrap();
        assert_eq!(pages.len(), 3);
        for (page, expected_header) in pages.iter().zip(["Shared", "Second title page", "Shared"]) {
            let text: String = page.draws.iter().filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            }).collect();
            assert!(text.contains(expected_header), "expected {expected_header} in {text}");
        }
        let pdf = path.with_extension(format!("{label}.pdf"));
        assert_eq!(crate::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
        let bytes = std::fs::read(&pdf).unwrap();
        std::fs::remove_file(pdf).unwrap();
        bytes
    };
    assert!(
        print(&source, "source") == print(&reopened, "converted"),
        "printed headers or footers differ after DOC conversion"
    );
}

#[test]
fn generated_doc_roundtrips_section_layout_from_docx() {
    let mut source = Document::new(Kind::Document);
    source.set_text_edit(
        "東京🦀
한국어",
        None,
    );
    docx::set_section_break_before(&mut source, 1, SectionStart::Next).unwrap();
    let portrait = PrintSettings {
        custom_paper: Some([595.3, 841.9]),
        ..PrintSettings::default()
    };
    let landscape = PrintSettings {
        landscape: true,
        custom_paper: Some([612., 792.]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut source, 0, &portrait, None).unwrap();
    docx::set_section_paper(&mut source, 1, &landscape, None).unwrap();
    docx::set_section_margin(&mut source, 1, 0, 48.).unwrap();
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let (saved, bytes) = build_generated_document(&source).unwrap();
    assert!(!bytes.is_empty());
    assert_eq!(saved.text(), source.text());
    assert_eq!(
        docx::section_break_before(&saved, 1).unwrap(),
        Some(SectionStart::Next)
    );
    assert_eq!(
        docx::section_page_settings(&saved, 0).unwrap().1.size(),
        portrait.size()
    );
    assert_eq!(
        docx::section_page_settings(&saved, 1).unwrap().1.size(),
        landscape.size()
    );
    assert_eq!(docx::section_margins(&saved, 1).unwrap().1.left, 48.);
}

fn normalized_generated_runs(
    mut runs: Vec<(Range<usize>, ProjectedRun)>,
    apply_defaults: bool,
) -> Vec<(Range<usize>, ProjectedRun)> {
    if !apply_defaults {
        return runs;
    }
    for (_, run) in &mut runs {
        run.properties = run.properties.with_default_text_format();
    }
    merge_character_ranges(runs)
}

fn save_generated_document(doc: &mut Document, path: &Path) -> Result<()> {
    let (saved, bytes) = match build_generated_document(doc) {
        Err(error) if error == FALLBACK && docx::document_has_ruby(doc)? => {
            return Err("このルビを保持するには DOCX 形式で保存してください".into());
        }
        result => result?,
    };
    write_generated_document(doc, path, saved, &bytes)
}

fn write_generated_document(
    doc: &mut Document,
    path: &Path,
    saved: Document,
    bytes: &[u8],
) -> Result<()> {
    if let Some(source) = doc.path.as_deref().filter(|source| {
        source
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("doc"))
    }) && !crate::formats::source_matches(doc, source)
    {
        return Err("保存中に元の DOC ファイルが変更されました。".into());
    }
    crate::formats::write_document_bytes(doc, path, bytes)?;
    doc.content = saved.content;
    doc.package = saved.package;
    doc.word_parts = saved.word_parts;
    doc.word_document_xml = saved.word_document_xml;
    doc.print = saved.print;
    Ok(())
}

#[test]
fn generated_doc_roundtrips_docx_body_ruby_as_an_eq_field() {
    let path = std::env::temp_dir().join(format!("wxele-body-ruby-{}.doc", new_chart_id()));
    let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
        <w:p><w:r><w:t>前😀</w:t></w:r><w:r><w:ruby>
          <w:rubyPr><w:rubyAlign w:val="distributeSpace"/><w:hps w:val="12"/><w:hpsRaise w:val="20"/><w:hpsBaseText w:val="22"/><w:lid w:val="ja-JP"/></w:rubyPr>
          <w:rt><w:r><w:rPr><w:rFonts w:eastAsia="Noto Sans CJK JP"/><w:sz w:val="12"/></w:rPr><w:t>とうきょう</w:t></w:r></w:rt>
          <w:rubyBase><w:r><w:t>東京</w:t></w:r></w:rubyBase>
        </w:ruby></w:r><w:r><w:t>後</w:t></w:r></w:p><w:sectPr/>
        </w:body></w:document>"#.as_bytes().to_vec(),
    );
    let mut original = docx::read(package).unwrap();
    let ruby = docx::body_ruby_readings(&original).unwrap();
    crate::formats::save(&mut original, &path).unwrap();
    let mut reopened = crate::formats::open(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(reopened.text(), "前😀東京後");
    assert_eq!(docx::body_ruby_readings(&reopened).unwrap(), ruby);
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    let word = compound_stream(&mut file, "WordDocument").unwrap();
    let table = compound_stream(&mut file, "0Table").unwrap();
    let (_, _, fib, _) = doc_fib(&word).unwrap();
    let pair = fib + 2 + 16 * 8;
    let start = u32at(&word, pair).unwrap() as usize;
    let len = u32at(&word, pair + 4).unwrap() as usize;
    assert_eq!(len, 22);
    assert_eq!(
        &table[start + 16..start + len],
        &[0x13, 0x31, 0x14, 0, 0x15, 0x80]
    );

    super::super::word_selection::edit_ruby_reading(
        &mut reopened,
        "前😀".len().."前😀東京".len(),
        Some("とうきょうとしんぶ"),
    )
    .unwrap();
    let edited = docx::body_ruby_readings(&reopened).unwrap();
    assert_eq!(edited[0].reading, "とうきょうとしんぶ");
    crate::formats::save(&mut reopened, &path).unwrap();
    let mut saved = crate::formats::open(&path).unwrap();
    assert_eq!(saved.text(), "前😀東京後");
    assert_eq!(docx::body_ruby_readings(&saved).unwrap(), edited);

    super::super::word_selection::edit_ruby_reading(
        &mut saved,
        "前😀".len().."前😀東京".len(),
        None,
    )
    .unwrap();
    crate::formats::save(&mut saved, &path).unwrap();
    let removed = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(removed.text(), "前😀東京後");
    assert!(docx::body_ruby_readings(&removed).unwrap().is_empty());
}

#[test]
fn generated_doc_preserves_ruby_in_table_cells_and_after_the_table() {
    let path = std::env::temp_dir().join(format!("wxele-table-ruby-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表の前\n東京");
    let first = crate::formats::insert_word_table(&mut doc, 0, 2, 2).unwrap();
    let Content::Text(paragraphs) = &mut doc.content else {
        unreachable!();
    };
    paragraphs[first].text = "😀東京".into();
    paragraphs[first + 3].text = "東京".into();
    let positions = [first, first + 3, paragraphs.len() - 1].map(|index| {
        let paragraph = &paragraphs[index].text;
        let end = paragraphs[..index]
            .iter()
            .map(|p| p.text.len() + 1)
            .sum::<usize>()
            + paragraph.len();
        end - "東京".len()..end
    });
    for (position, reading) in positions.into_iter().zip(["とうきょう", "ひがしきょう", "とうけい"]) {
        assert!(
            super::super::word_selection::edit_ruby_reading(&mut doc, position, Some(reading))
                .unwrap()
        );
    }
    let modern_path = path.with_extension("docx");
    crate::formats::save(&mut doc, &modern_path).unwrap();
    let mut doc = crate::formats::open(&modern_path).unwrap();
    std::fs::remove_file(modern_path).unwrap();
    let text = doc.text();
    let readings = docx::body_ruby_readings(&doc).unwrap();
    let positions = |doc: &Document| {
        docx::body_ruby_markup(doc)
            .unwrap()
            .into_iter()
            .map(|(paragraph, offset, _)| (paragraph, offset))
            .collect::<Vec<_>>()
    };
    let source_positions = positions(&doc);
    let printed = |doc: &Document| {
        use crate::layout::{Draw, TextEngine, pages};
        let pages = pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let mut glyphs: Vec<_> = pages
            .into_iter()
            .flat_map(|page| page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode),
                _ => None,
            })
            .collect();
        glyphs.sort();
        glyphs
    };
    let source_glyphs = printed(&doc);
    assert!(source_glyphs.iter().any(|glyph| glyph == "ひ"));
    crate::formats::save(&mut doc, &path).unwrap();
    let reopened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(reopened.text(), text);
    assert_eq!(docx::body_ruby_readings(&reopened).unwrap(), readings);
    assert_eq!(positions(&reopened), source_positions);
    assert_eq!(generated_table_shape(&reopened).unwrap()[0].len(), 2);
    assert_eq!(printed(&reopened), source_glyphs);
}

#[test]
fn generated_doc_roundtrips_tables_on_both_sides_of_a_section_break() {
    use crate::formats::docx_tables;

    let output = std::env::temp_dir().join(format!("wxele-section-tables-{}.doc", new_chart_id()));
    let mut source = Document::new(Kind::Document);
    source.set_text("Start\nEnd of first section\nStart of second section\nEnd");
    let first = docx_tables::insert(&mut source, 0, 2, 2).unwrap();
    docx::set_section_break_before(&mut source, first + 5, SectionStart::Next).unwrap();
    let portrait = PrintSettings {
        custom_paper: Some([595.3, 841.9]),
        ..PrintSettings::default()
    };
    let landscape = PrintSettings {
        landscape: true,
        custom_paper: Some([612., 792.]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut source, 0, &portrait, None).unwrap();
    docx::set_section_paper(&mut source, first + 5, &landscape, None).unwrap();
    let second = docx_tables::insert(&mut source, first + 5, 2, 2).unwrap();
    let Content::Text(paragraphs) = &mut source.content else {
        panic!();
    };
    paragraphs[first].text = "東京🦀".into();
    paragraphs[second + 3].text = "Tiếng Việt".into();
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let expected_shape = generated_table_shape(&source).unwrap();
    let mut converted = source.clone();
    crate::formats::save(&mut converted, &output).unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(&output).unwrap();
    assert_eq!(reopened.text(), source.text());
    assert_eq!(generated_table_shape(&reopened).unwrap(), expected_shape);
    assert_eq!(
        docx::section_break_before(&reopened, first + 5).unwrap(),
        Some(SectionStart::Next)
    );
    let print = |document: &Document, label: &str| {
        let mut engine = crate::layout::TextEngine::default();
        let pages = crate::layout::pages(document, &mut engine).unwrap();
        let sizes: Vec<_> = pages.iter().map(|page| (page.width, page.height)).collect();
        assert_eq!(sizes, [portrait.size(), landscape.size()]);
        let pdf = output.with_extension(format!("{label}.pdf"));
        assert_eq!(crate::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
        let bytes = std::fs::read(&pdf).unwrap();
        std::fs::remove_file(pdf).unwrap();
        bytes
    };
    assert!(
        print(&source, "source") == print(&reopened, "converted"),
        "printed PDF differs after DOC conversion"
    );
}

#[test]
fn generated_doc_preserves_tables_and_unicode_cells() {
    use crate::formats::docx_tables;

    let output = std::env::temp_dir().join(format!("wxele-new-doc-table-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表の前\n表の後");
    let first = docx_tables::insert(&mut doc, 0, 2, 2).unwrap();
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[first].text = "東京😀".into();
    paragraphs[first + 3].text = "Tiếng Việt".into();
    let text = doc.text();
    let result = crate::formats::save(&mut doc, &output);
    result.unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(output).unwrap();
    assert_eq!(reopened.text(), text);
    let root = reopened
        .package
        .as_ref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let tables = docx_tables::read(&root).unwrap();
    let table = &tables.tables[0];
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[0].cells.len(), 2);
    assert_eq!(table.rows[1].cells[1].margins, [3.; 4]);
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
}

#[test]
fn reopened_doc_preserves_table_when_a_unicode_cell_grows() {
    let path = std::env::temp_dir().join(format!("wxele-doc-table-text-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表の前\n表の後");
    let first = crate::formats::insert_word_table(&mut doc, 0, 2, 2).unwrap();
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!();
    };
    paragraphs[first].text = "旧".into();
    paragraphs[first + 1].text = "隣".into();
    crate::formats::save(&mut doc, &path).unwrap();

    let mut reopened = crate::formats::open(&path).unwrap();
    let mut before = docx::write(&reopened).unwrap();
    let Content::Text(paragraphs) = &mut reopened.content else {
        panic!();
    };
    let replacement = "日本語・中文・한국어・Tiếng Việt 🦀";
    paragraphs[first].text = replacement.into();
    let expected = reopened.text();
    crate::formats::save(&mut reopened, &path).unwrap();
    let reopened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();

    assert_eq!(reopened.text(), expected);
    let after = docx::write(&reopened).unwrap();
    assert!(stage_table_layouts(&mut before, &after).unwrap().is_empty());
}

#[test]
fn generated_doc_saves_structural_table_edits_after_reopening() {
    use crate::formats::{
        docx_tables, edit_word_table_column, edit_word_table_row, insert_word_table,
    };

    let path =
        std::env::temp_dir().join(format!("wxele-doc-table-structure-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表の前\n表の後");
    let first = insert_word_table(&mut doc, 0, 2, 2).unwrap();
    word_headers::set_default_tab_interval(&mut doc, 27.5).unwrap();
    word_headers::set_binding_layout(&mut doc, word_headers::BindingLayout::Facing).unwrap();
    docx::write_section_gutter(&mut doc, 0, 240).unwrap();
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[first].text = "保持😀".into();
    crate::formats::save(&mut doc, &path).unwrap();
    let mut reopened = crate::formats::open(&path).unwrap();
    edit_word_table_row(&mut reopened, first, WordTableRowEdit::Below).unwrap();
    edit_word_table_column(&mut reopened, first, WordTableColumnEdit::Right).unwrap();
    crate::formats::save(&mut reopened, &path).unwrap();
    let mut reopened = crate::formats::open(&path).unwrap();
    let root = reopened
        .package
        .as_ref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let tables = docx_tables::read(&root).unwrap();
    let table = &tables.tables[0];
    assert_eq!((table.rows.len(), table.grid.len()), (3, 3));
    assert_eq!(table.rows[1].cells[1].margins, [3.; 4]);
    assert!(table.rows[1].outer_borders[0].is_some());
    assert_eq!(word_headers::default_tab_interval(&reopened).unwrap(), 27.5);
    assert_eq!(
        word_headers::binding_layout(&reopened).unwrap(),
        word_headers::BindingLayout::Facing,
    );
    assert_eq!(docx::section_gutter(&reopened, 0).unwrap().1, 240);
    assert!(reopened.text().contains("保持😀"));
    let last_row = table.rows[2].cells[0].paragraphs.start;
    edit_word_table_row(&mut reopened, last_row, WordTableRowEdit::Delete).unwrap();
    let root = word_document(&reopened).unwrap().unwrap();
    let tables = docx_tables::read(&root).unwrap();
    let last_column = tables.tables[0].rows[0].cells[2].paragraphs.start;
    edit_word_table_column(&mut reopened, last_column, WordTableColumnEdit::Delete).unwrap();
    crate::formats::save(&mut reopened, &path).unwrap();
    let reopened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let root = reopened
        .package
        .as_ref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let tables = docx_tables::read(&root).unwrap();
    assert_eq!(
        (tables.tables[0].rows.len(), tables.tables[0].grid.len()),
        (2, 2)
    );
    assert!(reopened.text().contains("保持😀"));
}

#[test]
fn generated_doc_without_marker_can_save_a_new_table_row() {
    let path = std::env::temp_dir().join(format!("wxele-doc-unmarked-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表");
    let first = crate::formats::insert_word_table(&mut doc, 0, 2, 2).unwrap();
    crate::formats::save(&mut doc, &path).unwrap();
    {
        let mut file = cfb::open_rw(&path).unwrap();
        file.remove_stream(GENERATED_DOC_MARKER).unwrap();
        file.flush().unwrap();
    }
    let mut doc = crate::formats::open(&path).unwrap();
    crate::formats::edit_word_table_row(&mut doc, first, WordTableRowEdit::Below).unwrap();
    let result = crate::formats::save(&mut doc, &path);
    let written = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    result.unwrap();
    assert!(is_generated_doc(&written).unwrap());
    assert_eq!(generated_table_shape(&doc).unwrap()[0].len(), 3);
}

#[test]
fn doc_ruby_rebuild_requires_a_lossless_match_without_the_marker() {
    use super::super::word_selection::edit_ruby_reading;

    for opaque_stream in [false, true] {
        let path = std::env::temp_dir().join(format!("wxele-unmarked-ruby-{}.doc", new_chart_id()));
        let mut doc = Document::new(Kind::Document);
        doc.set_text("😀東京");
        crate::formats::save(&mut doc, &path).unwrap();
        {
            let mut file = cfb::open_rw(&path).unwrap();
            file.remove_stream(GENERATED_DOC_MARKER).unwrap();
            if opaque_stream {
                file.create_stream("/Unrecognized")
                    .unwrap()
                    .write_all(b"keep this data")
                    .unwrap();
            }
            file.flush().unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let mut doc = crate::formats::open(&path).unwrap();
        edit_ruby_reading(&mut doc, "😀".len().."😀東京".len(), Some("とうきょう")).unwrap();
        let result = crate::formats::save(&mut doc, &path);
        if opaque_stream {
            assert!(result.unwrap_err().contains("DOCX"));
            assert_eq!(std::fs::read(&path).unwrap(), before);
        } else {
            result.unwrap();
            let reopened = crate::formats::open(&path).unwrap();
            assert_eq!(reopened.text(), "😀東京");
            assert_eq!(docx::body_ruby_readings(&reopened).unwrap()[0].reading, "とうきょう");
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn generated_doc_writes_wide_styled_table_rows_to_the_data_stream() {
    use super::super::docx_tables::{self, CellBorderTarget, CellTextDirection, TableLayoutEdit};

    let output =
        std::env::temp_dir().join(format!("wxele-new-doc-styled-table-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表の前\n表の後");
    let first = docx_tables::insert(&mut doc, 0, 1, 16).unwrap();
    for index in first..first + 16 {
        for edit in [
            TableLayoutEdit::CellFill(Some([40, 70, 110])),
            TableLayoutEdit::CellOutline("double"),
            TableLayoutEdit::CellTextDirection(CellTextDirection::Vertical),
            TableLayoutEdit::CellVertical("center"),
        ] {
            assert!(
                docx_tables::edit_layout(&mut doc, index, edit, CellBorderTarget::All).unwrap()
            );
        }
    }
    assert!(
        docx_tables::edit_layout(
            &mut doc,
            first + 15,
            TableLayoutEdit::CellMargins(120),
            CellBorderTarget::All
        )
        .unwrap()
    );
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[first + 15].text = "日本語".into();
    let text = doc.text();
    crate::formats::save(&mut doc, &output).unwrap();
    let mut binary = cfb::open(&output).unwrap();
    assert!(compound_stream(&mut binary, "/Data").unwrap().len() > 512);
    drop(binary);
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(output).unwrap();
    assert_eq!(reopened.text(), text);
    let root = reopened
        .package
        .as_ref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let tables = docx_tables::read(&root).unwrap();
    let cells = &tables.tables[0].rows[0].cells;
    assert_eq!(cells[15].fill.unwrap().background, Some([40, 70, 110]));
    assert_eq!(cells[15].text_direction, CellTextDirection::Vertical);
    assert_eq!(cells[15].vertical, "center");
    assert_eq!(cells[15].borders[0].as_ref().unwrap().style, "double");
    assert_eq!(cells[0].margins, [3.; 4]);
    assert_eq!(cells[15].margins, [6.; 4]);
}

#[test]
fn generated_table_accepts_missing_paper_or_margins_and_preserves_explicit_geometry() {
    use crate::formats::docx_tables;
    for missing in ["pgSz", "pgMar"] {
        let mut doc = Document::new(Kind::Document);
        doc.set_text("納品一覧\n以上");
        docx_tables::insert(&mut doc, 0, 2, 3).unwrap();
        let mut package = docx::write(&doc).unwrap();
        let mut root = package.get("word/document.xml").unwrap();
        let section = root.child_mut("body").unwrap().child_mut("sectPr").unwrap();
        section.child_mut("pgSz").unwrap().set("w:w", "10500");
        section.child_mut("pgMar").unwrap().set("w:left", "1140");
        section.remove_ns(missing, WORD_NS);
        package.put("word/document.xml", &root);
        let mut source = docx::read(package).unwrap();
        let expected = source.print.clone();
        let path = std::env::temp_dir().join(format!("wxele-{}.doc", new_chart_id()));
        crate::formats::save(&mut source, &path).unwrap();
        let saved = crate::formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(saved.print.page_margins(), expected.page_margins());
        let (w, h) = saved.print.size();
        let (ew, eh) = expected.size();
        assert!((w - ew).abs() < 0.026 && (h - eh).abs() < 0.026);
        if missing == "pgMar" {
            assert_eq!(w, 525.);
        } else {
            assert_eq!(saved.print.page_margins().left, 57.);
        }
    }
}

#[test]
fn omitted_row_widths_keep_repeated_headings_and_printed_rules_aligned() {
    use crate::formats::docx_tables;
    use crate::layout::{Draw, TextEngine, pages};
    let mut doc = Document::new(Kind::Document);
    doc.set_text("前\n後");
    docx_tables::insert(&mut doc, 0, 41, 3).unwrap();
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
    let props = table.child_mut("tblPr").unwrap();
    props.remove_ns("tblW", WORD_NS);
    props.child_mut("tblLayout").unwrap().set("w:type", "autofit");
    for (i, row) in table.elements_mut().filter(|e| e.local() == "tr").enumerate() {
        let mut props = row.new_child("trPr");
        if i == 0 {
            props.push(row.new_child("tblHeader"));
        } else {
            let mut column = 0;
            row.children.retain(|node| {
                if !matches!(node, Node::Element(e) if e.local() == "tc") {
                    return true;
                }
                column += 1;
                column == 2
            });
            for name in ["gridBefore", "gridAfter"] {
                props.push(row.new_child(name).with("w:val", "1"));
            }
            props.push(row.new_child("wBefore").with("w:type", "dxa").with("w:w", "1800"));
            props.push(row.new_child("wAfter").with("w:type", "pct").with("w:w", "1000"));
            props.push(row.new_child("trHeight").with("w:val", "600").with("w:hRule", "atLeast"));
        }
        for cell in row.elements_mut().filter(|e| e.local() == "tc") {
            cell.child_mut("tcPr").unwrap().remove_ns("tcW", WORD_NS);
        }
        row.children.insert(0, Node::Element(props));
    }
    package.put("word/document.xml", &root);
    let mut source = docx::read(package).unwrap();
    let Content::Text(parts) = &mut source.content else { panic!() };
    for (i, p) in parts[1..44].iter_mut().enumerate() {
        p.text = match i {
            0 => "A".into(),
            1 => "H".into(),
            2 => "Z".into(),
            _ => format!("M{:02}", i - 2),
        };
    }
    let path = std::env::temp_dir().join(format!("wxele-{}.docx", new_chart_id()));
    crate::formats::save(&mut source, &path).unwrap();
    let mut modern = crate::formats::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let print = |doc: &Document| {
        let pages = pages(doc, &mut TextEngine::default()).unwrap();
        let mut details = 0;
        let mut result = Vec::new();
        for page in pages {
            let mut text = String::new();
            let mut lines = Vec::new();
            let mut headings = Vec::new();
            let mut rows = Vec::new();
            for draw in page.draws {
                match draw {
                    Draw::Glyph(g) => {
                        text.push_str(&g.unicode);
                        match g.unicode.as_str() {
                            "A" | "H" | "Z" => headings.push(g.x),
                            "M" => rows.push(g.x),
                            _ => {}
                        }
                    }
                    Draw::Line { x, y, x2, y2, width, color } => {
                        lines.push(([x, y, x2, y2, width].map(|v| (v * 100.).round() as i32), color));
                    }
                    _ => {}
                }
            }
            if !rows.is_empty() {
                assert_eq!(headings.len(), 3);
                assert!((headings[1] - headings[0] - 90.).abs() < 0.1, "{headings:?}");
                assert!(rows.iter().all(|x| (*x - headings[1]).abs() < 0.1));
                assert!(lines.len() >= rows.len() * 2);
                details += rows.len();
            }
            result.push((text, lines));
        }
        assert_eq!(details, 40);
        assert!(result.len() > 1);
        result
    };
    let expected = print(&modern);
    let legacy = path.with_extension("doc");
    crate::formats::save(&mut modern, &legacy).unwrap();
    let saved = crate::formats::open(&legacy).unwrap();
    std::fs::remove_file(legacy).unwrap();
    let plan = docx_tables::read(&word_document(&saved).unwrap().unwrap()).unwrap();
    assert_eq!(plan.tables[0].rows[1].omitted_widths, [Some((90., false)), Some((0.2, true))]);
    assert_eq!(print(&saved), expected);
}

#[test]
fn generated_doc_roundtrips_omitted_edges_and_row_relative_styles() {
    use crate::formats::docx_tables;
    let output = std::env::temp_dir().join(format!("wxele-edges-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表の前\n表の後");
    docx_tables::insert(&mut doc, 0, 3, 4).unwrap();
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
    for (index, row) in table.elements_mut().filter(|n| n.local() == "tr").enumerate() {
        // No row covers all four columns. Their combined edges define the grid.
        let (left, right) = [(0, 1), (1, 1), (2, 0)][index];
        let mut column = 0;
        row.children.retain(|node| {
            if !matches!(node, Node::Element(e) if e.local() == "tc") {
                return true;
            }
            column += 1;
            column > left && column <= 4 - right
        });
        let mut props = row.new_child("trPr");
        for (name, count) in [("gridBefore", left), ("gridAfter", right)] {
            if count > 0 {
                props.push(row.new_child(name).with("w:val", &count.to_string()));
            }
        }
        row.children.insert(0, Node::Element(props));
        if index == 1 {
            let cell = row.child_mut("tc").unwrap();
            let properties = cell.child_mut("tcPr").unwrap();
            properties.push(properties.new_child("shd").with("w:fill", "123456"));
        }
    }
    package.put("word/document.xml", &root);
    let mut source = docx::read(package).unwrap();
    let Content::Text(parts) = &mut source.content else { panic!() };
    parts[4].text = "東京😀".into();
    parts[7].text = "Tiếng Việt".into();
    let shape = generated_table_shape(&source).unwrap();
    let text = source.text();
    crate::formats::save(&mut source, &output).unwrap();
    let mut reopened = crate::formats::open(&output).unwrap();
    assert_eq!(reopened.text(), text);
    assert_eq!(generated_table_shape(&reopened).unwrap(), shape);
    let Content::Text(parts) = &mut reopened.content else { panic!() };
    parts[4].text = "大阪".into();
    reopened.dirty = true;
    crate::formats::save(&mut reopened, &output).unwrap();
    let saved = crate::formats::open(&output).unwrap();
    std::fs::remove_file(output).unwrap();
    assert_eq!(saved.text(), text.replace("東京😀", "大阪"));
    assert_eq!(generated_table_shape(&saved).unwrap(), shape);
    let plan = docx_tables::read(&word_document(&saved).unwrap().unwrap()).unwrap();
    let rows = &plan.tables[0].rows;
    assert_eq!(rows[1].cells[0].column, 1);
    assert_eq!(rows[1].cells[0].fill.and_then(|f| f.background), Some([0x12, 0x34, 0x56]));
    assert!(rows[1].cells[1].fill.is_none());
}

#[test]
fn generated_doc_preserves_combined_horizontal_and_vertical_table_merges() {
    use crate::formats::docx_tables;

    let output =
        std::env::temp_dir().join(format!("wxele-new-doc-merged-table-{}.doc", new_chart_id()));
    let mut doc = Document::new(Kind::Document);
    doc.set_text("表の前\n表の後");
    docx_tables::insert(&mut doc, 0, 2, 3).unwrap();
    let mut package = docx::write(&doc).unwrap();
    let mut root = package.get("word/document.xml").unwrap();
    let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
    for (index, row) in table
        .elements_mut()
        .filter(|e| e.local() == "tr")
        .enumerate()
    {
        let first_two: Vec<_> = row
            .children
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                matches!(node, Node::Element(cell) if cell.local() == "tc").then_some(index)
            })
            .take(2)
            .collect();
        row.children.remove(first_two[1]);
        let Node::Element(cell) = &mut row.children[first_two[0]] else {
            panic!()
        };
        let mut properties = cell.new_child("tcPr");
        properties.push(cell.new_child("gridSpan").with("w:val", "2"));
        properties.push(
            cell.new_child("vMerge")
                .with("w:val", if index == 0 { "restart" } else { "continue" }),
        );
        cell.children.insert(0, Node::Element(properties));
    }
    package.put("word/document.xml", &root);
    let mut doc = docx::read(package).unwrap();
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[1].text = "結合😀".into();
    paragraphs[4].text = "四".into();
    let expected = doc.text();
    crate::formats::save(&mut doc, &output).unwrap();
    let reopened = crate::formats::open(&output).unwrap();
    std::fs::remove_file(output).unwrap();
    assert_eq!(reopened.text(), expected);
    let root = reopened
        .package
        .as_ref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let tables = docx_tables::read(&root).unwrap();
    let table = &tables.tables[0];
    assert_eq!(table.grid.len(), 3);
    assert_eq!(table.rows[0].cells[0].span, 2);
    assert_eq!(table.rows[0].cells[0].row_span, 2);
    assert!(table.rows[1].cells[0].continuation);
    assert_eq!(
        crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn initial_doc_streams_reopen_with_utf16_text_and_landscape_page_geometry() {
    let settings = PrintSettings {
        paper: "A5".into(),
        landscape: true,
        margin: 36.,
        ..Default::default()
    };
    let paragraphs = ["日本語 🦀", "", "Tiếng Việt"].repeat(21);
    let units: Vec<_> = paragraphs
        .iter()
        .flat_map(|text| text.encode_utf16().chain([13]))
        .collect();
    let mut document = Document::new(Kind::Document);
    document.set_text(&paragraphs.join("\n"));
    let Content::Text(model) = &document.content else {
        unreachable!()
    };
    let (word, table) = initial_document_streams(&initial_paragraphs(model), &settings).unwrap();
    let (_, _, fib, _) = doc_fib(&word).unwrap();
    let pair = fib + 2 + 12 * 8;
    let offset = u32at(&word, pair).unwrap() as usize;
    assert_eq!(u32at(&word, pair + 4).unwrap(), 12);
    let text_start = u32at(&table, offset).unwrap();
    let text_end = u32at(&table, offset + 4).unwrap();
    assert_eq!(text_end - text_start, 2 * units.len() as u32);
    let page = 512 * u32at(&table, offset + 8).unwrap() as usize;
    assert_eq!(u32at(&word, page).unwrap(), text_start);
    assert_eq!(u32at(&word, page + 4).unwrap(), text_end);
    assert_eq!((word[page + 8], word[page + 511]), (0, 1));
    let pair = fib + 2 + 13 * 8;
    let offset = u32at(&word, pair).unwrap() as usize;
    let page_count = (u32at(&word, pair + 4).unwrap() as usize - 4) / 8;
    assert_eq!(page_count, 4);
    let paragraph_ends: Vec<_> = units
        .iter()
        .enumerate()
        .filter_map(|(i, unit)| (*unit == 13).then_some(text_start + 2 * (i + 1) as u32))
        .collect();
    let mut run_offset = 0;
    for index in 0..page_count {
        let pn = u32at(&table, offset + (page_count + 1 + index) * 4).unwrap();
        let page = pn as usize * 512;
        let start = if index == 0 {
            text_start
        } else {
            paragraph_ends[run_offset - 1]
        };
        assert_eq!(u32at(&table, offset + index * 4).unwrap(), start);
        assert_eq!(u32at(&word, page).unwrap(), start);
        let runs = usize::from(word[page + 511]);
        let boundaries = &paragraph_ends[run_offset..run_offset + runs];
        for (run, end) in boundaries.iter().enumerate() {
            assert_eq!(u32at(&word, page + (run + 1) * 4).unwrap(), *end);
        }
        run_offset += runs;
    }
    assert_eq!(run_offset, paragraphs.len());
    assert_eq!(u32at(&table, offset + page_count * 4).unwrap(), text_end);
    let path = std::env::temp_dir().join(format!("wxele-initial-streams-{}.doc", new_chart_id()));
    let mut file =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new())).unwrap();
    file.create_stream("/WordDocument")
        .unwrap()
        .write_all(&word)
        .unwrap();
    file.create_stream("/0Table")
        .unwrap()
        .write_all(&table)
        .unwrap();
    std::fs::write(&path, file.into_inner().into_inner()).unwrap();
    let reopened = read_doc(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    assert_eq!(reopened.text(), paragraphs.join("\n"));
    let styles = word_package(&reopened)
        .unwrap()
        .get("word/styles.xml")
        .unwrap();
    let normal = styles
        .elements()
        .find(|style| style.attr("w:styleId") == Some("LegacyDocStyle0"))
        .unwrap();
    assert_eq!(normal.child("name").unwrap().attr("w:val"), Some("Normal"));
    assert!(reopened.print.landscape);
    let (expected_w, expected_h) = settings.size();
    let (width, height) = reopened.print.size();
    assert!((width - expected_w).abs() < 0.05 && (height - expected_h).abs() < 0.05);
    assert_eq!(reopened.print.page_margins().left, 36.);
}

#[test]
fn east_asian_page_number_formats_survive_doc_conversion_and_editing() {
    use docx::PageNumberFormat::*;

    let dir = std::env::temp_dir().join(format!("wxele-doc-page-number-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("numbering.docx");
    let target = dir.join("numbering.doc");
    let mut document = Document::new(Kind::Document);
    document.set_text("日本語のページ番号");
    docx::set_section_page_number(&mut document, 0, Some(3)).unwrap();
    docx::set_section_page_number_format(&mut document, 0, JapaneseCounting).unwrap();
    crate::formats::save(&mut document, &source).unwrap();
    let mut document = crate::formats::open(&source).unwrap();
    crate::formats::save(&mut document, &target).unwrap();
    let mut document = crate::formats::open(&target).unwrap();
    assert_eq!(
        docx::section_page_number(&document, 0).unwrap().2,
        Some(JapaneseCounting)
    );
    for format in [
        JapaneseLegal,
        AiueoFullWidth,
        IrohaFullWidth,
        IdeographDigital,
        Ganada,
        Chosung,
        JapaneseCounting,
    ] {
        docx::set_section_page_number_format(&mut document, 0, format).unwrap();
        crate::formats::save(&mut document, &target).unwrap();
        document = crate::formats::open(&target).unwrap();
        let (_, start, actual) = docx::section_page_number(&document, 0).unwrap();
        assert_eq!((start, actual), (Some(3), Some(format)));
    }
    std::fs::remove_file(source).unwrap();
    std::fs::remove_file(target).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn plain_docx_can_save_as_doc_but_an_extra_package_part_prevents_conversion() {
    let dir = std::env::temp_dir().join(format!("wxele-docx-conversion-{}", new_chart_id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("source.docx");
    let target = dir.join("target.doc");
    let mut document = Document::new(Kind::Document);
    document.set_text("日本語\t🦀\n\n한국어 · Tiếng Việt");
    let Content::Text(paragraphs) = &mut document.content else {
        unreachable!()
    };
    paragraphs[0].format.alignment = ParagraphAlignment::Center;
    paragraphs[0].format.before = 6.;
    paragraphs[0].format.after = Some(12.);
    paragraphs[0].style.bold = true;
    paragraphs[0].style.size = 16.;
    paragraphs[0].style.color = [17, 85, 153];
    paragraphs[2].format.indent.left = 18.;
    paragraphs[2].format.line = Some(ParagraphLineSpacing::Exact(20.));
    paragraphs[2].page_break_before = true;
    if let Ok(font) = doc_character_grid::default_document_font() {
        paragraphs[2].style.font = font;
    }
    let expected_font = paragraphs[2].style.font.clone();
    document.print.paper = "A5".into();
    document.print.landscape = true;
    word_headers::set_default_tab_interval(&mut document, 24.).unwrap();
    word_headers::set_binding_layout(&mut document, word_headers::BindingLayout::Facing).unwrap();
    docx::set_section_gutter(&mut document, 0, 240).unwrap();
    docx::set_section_rtl_gutter(&mut document, 0, true).unwrap();
    docx::set_section_fixed_vertical_margin(&mut document, 0, false, true).unwrap();
    docx::set_section_page_alignment(&mut document, 0, PageAlignment::Bottom).unwrap();
    docx::set_section_page_number(&mut document, 0, Some(7)).unwrap();
    docx::set_section_page_number_format(&mut document, 0, docx::PageNumberFormat::UpperRoman)
        .unwrap();
    let line_details = LineNumberDetails {
        first: 4,
        interval: 2,
        distance: Some(180),
    };
    docx::edit_section_line_numbers(
        &mut document,
        0,
        LineNumberMode::Continuous,
        Some(line_details),
    )
    .unwrap();
    docx::set_section_equal_columns(&mut document, 0, 2).unwrap();
    docx::set_section_equal_column_gap(&mut document, 0, 360).unwrap();
    docx::set_section_column_options(&mut document, 0, Some(true), None).unwrap();
    for edit in [
        docx::PageBorderEdit::Display(BorderDisplay::First),
        docx::PageBorderEdit::Behind(true),
        docx::PageBorderEdit::Color(docx::PageBorderColor::Rgb([17, 85, 153])),
    ] {
        docx::set_section_page_borders(&mut document, 0, docx::PageBorderTarget::All, edit)
            .unwrap();
    }
    for (side, line) in [
        (docx::PageBorderTarget::Top, docx::PageBorderLine::Wave),
        (
            docx::PageBorderTarget::Left,
            docx::PageBorderLine::DoubleWave,
        ),
        (
            docx::PageBorderTarget::Bottom,
            docx::PageBorderLine::ThinThickMediumGap,
        ),
    ] {
        docx::set_section_page_borders(&mut document, 0, side, docx::PageBorderEdit::Line(line))
            .unwrap();
    }
    docx::set_section_page_borders(
        &mut document,
        0,
        docx::PageBorderTarget::Right,
        docx::PageBorderEdit::Line(docx::PageBorderLine::ThinThickThinMediumGap),
    )
    .unwrap();
    super::super::save(&mut document, &source).unwrap();
    let source_bytes = std::fs::read(&source).unwrap();
    let mut converted = super::super::open(&source).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    let before_pages = crate::layout::pages(&converted, &mut engine).unwrap();
    super::super::save(&mut converted, &target).unwrap();
    let reopened = super::super::open(&target).unwrap();
    let after_pages = crate::layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(before_pages.len(), 2);
    assert_eq!(after_pages.len(), before_pages.len());
    for pages in [&before_pages, &after_pages] {
        let waves =
            |page: &crate::layout::Page| {
                page.draws.iter().filter(|draw| {
                matches!(draw, crate::layout::Draw::Path { commands, stroke: Some(stroke), .. }
                    if stroke.color == [17, 85, 153, 255]
                        && commands.iter().any(|command| matches!(command, PathCommand::Quad(_))))
            }).count()
            };
        assert_eq!(waves(&pages[0]), 3);
        assert_eq!(waves(&pages[1]), 0);
        let thin_strokes = |page: &crate::layout::Page| {
            page.draws
                .iter()
                .filter(|draw| {
                    matches!(draw, crate::layout::Draw::Line {
                x, x2, width, color: [17, 85, 153], ..
            } if x == x2 && *width == 0.5)
                })
                .count()
        };
        assert_eq!(thin_strokes(&pages[0]), 2);
        assert_eq!(thin_strokes(&pages[1]), 0);
        let bottom_position = |stroke_width| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Line {
                        y,
                        y2,
                        width,
                        color: [17, 85, 153],
                        ..
                    } if y == y2 && *y > pages[0].height / 2. && *width == stroke_width => Some(*y),
                    _ => None,
                })
                .unwrap()
        };
        assert!(bottom_position(0.5) > bottom_position(1.));
        assert!(
            pages[0].draws.iter().any(
                |draw| matches!(draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode == "4")
            )
        );
    }
    let first_glyph_position = |page: &crate::layout::Page| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) => Some((glyph.x, glyph.y)),
                _ => None,
            })
            .unwrap()
    };
    for (before, after) in before_pages.iter().zip(&after_pages) {
        let (before_x, before_y) = first_glyph_position(before);
        let (after_x, after_y) = first_glyph_position(after);
        assert!(before_y > before.height / 2.);
        assert!((before_x - after_x).abs() < 0.05);
        assert!(
            (before_y - after_y).abs() < 0.05,
            "baseline {before_y} became {after_y}"
        );
    }
    assert_eq!(reopened.text(), document.text());
    assert_eq!(word_headers::default_tab_interval(&reopened).unwrap(), 24.);
    assert_eq!(
        word_headers::binding_layout(&reopened).unwrap(),
        word_headers::BindingLayout::Facing
    );
    let (_, gutter, rtl_gutter) = docx::section_gutter(&reopened, 0).unwrap();
    assert_eq!(gutter, 240);
    assert!(rtl_gutter);
    assert_eq!(
        docx::section_fixed_vertical_margins(&reopened, 0).unwrap(),
        [true, false]
    );
    let (_, start, format) = docx::section_page_number(&reopened, 0).unwrap();
    assert_eq!(start, Some(7));
    assert_eq!(format, Some(docx::PageNumberFormat::UpperRoman));
    let (_, mode, details) = docx::section_line_number_settings(&reopened, 0)
        .unwrap()
        .unwrap();
    assert_eq!(mode, LineNumberMode::Continuous);
    assert_eq!(details, line_details);
    let (_, columns) = docx::section_column_settings(&reopened, 0).unwrap();
    assert_eq!(columns.count, 2);
    assert_eq!(columns.gap, 18.);
    assert!(columns.separator);
    let borders = docx::section_page_borders(&reopened, 0, docx::PageBorderTarget::All).unwrap();
    assert_eq!(borders.display, BorderDisplay::First);
    assert_eq!(
        docx::section_page_borders(&reopened, 0, docx::PageBorderTarget::Bottom)
            .unwrap()
            .line,
        Some(docx::PageBorderLine::ThinThickMediumGap)
    );
    assert!(borders.behind);
    assert!(borders.from_page);
    assert_eq!(
        borders.color,
        Some(docx::PageBorderColor::Rgb([17, 85, 153]))
    );
    assert_eq!(
        docx::section_page_alignment(&reopened, 0).unwrap(),
        PageAlignment::Bottom
    );
    let Content::Text(paragraphs) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(paragraphs[0].format.alignment, ParagraphAlignment::Center);
    assert_eq!(paragraphs[0].format.before, 6.);
    assert_eq!(paragraphs[0].format.after, Some(12.));
    assert!(paragraphs[0].style.bold);
    assert_eq!(paragraphs[0].style.size, 16.);
    assert_eq!(paragraphs[0].style.color, [17, 85, 153]);
    assert_eq!(paragraphs[2].format.indent.left, 18.);
    assert_eq!(
        paragraphs[2].format.line,
        Some(ParagraphLineSpacing::Exact(20.))
    );
    assert!(paragraphs[2].page_break_before);
    assert_eq!(paragraphs[2].style.font, expected_font);
    assert_eq!(
        page_edits(None, &reopened.print).unwrap(),
        page_edits(None, &document.print).unwrap()
    );
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);

    let mut rich = super::super::open(&source).unwrap();
    rich.word_parts
        .insert("customXml/item1.xml".into(), b"<custom/>".to_vec());
    let original = std::fs::read(&target).unwrap();
    assert!(super::super::save(&mut rich, &target).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), original);
    assert_eq!(rich.path.as_deref(), Some(source.as_path()));
    let mut legacy = reopened;
    let bottom = docx::PageBorderTarget::Bottom;
    docx::set_section_page_borders(
        &mut legacy,
        0,
        bottom,
        docx::PageBorderEdit::Line(docx::PageBorderLine::Thick),
    )
    .unwrap();
    super::super::save(&mut legacy, &target).unwrap();
    legacy = super::super::open(&target).unwrap();
    assert_eq!(
        docx::section_page_borders(&legacy, 0, bottom).unwrap().line,
        Some(docx::PageBorderLine::Thick)
    );
    for edit in [
        docx::PageBorderEdit::Color(docx::PageBorderColor::Rgb([80, 32, 17])),
        docx::PageBorderEdit::Display(BorderDisplay::Off),
    ] {
        docx::set_section_page_borders(&mut legacy, 0, docx::PageBorderTarget::All, edit).unwrap();
        super::super::save(&mut legacy, &target).unwrap();
        legacy = super::super::open(&target).unwrap();
        let borders = docx::section_page_borders(&legacy, 0, docx::PageBorderTarget::All).unwrap();
        match edit {
            docx::PageBorderEdit::Color(color) => {
                assert_eq!(borders.color, Some(color));
                let edges = first_page_borders(&legacy).unwrap().unwrap();
                assert_eq!(
                    edges.child_ns("top", WORD_NS).unwrap().attr("w:val"),
                    Some("wave")
                );
            }
            _ => assert_eq!(borders.display, BorderDisplay::Off),
        }
    }
    std::fs::remove_file(target).unwrap();
    std::fs::remove_file(source).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn generated_doc_preserves_number_restarts_and_vertical_page_alignment() {
    use crate::layout::{Draw, TextEngine, pages};
    use docx::PageNumberFormat;
    use word_headers::{Edit, Field, Target, Variant};

    let mut source = Document::new(Kind::Document);
    source.set_text("Alpha\nBeta");
    docx::set_section_break_before(&mut source, 1, SectionStart::Next).unwrap();
    let paper = PrintSettings {
        custom_paper: Some([595.3, 841.9]),
        ..PrintSettings::default()
    };
    for (index, number, format, alignment) in [
        (0, 4, PageNumberFormat::Decimal, PageAlignment::Center),
        (1, 9, PageNumberFormat::UpperRoman, PageAlignment::Bottom),
    ] {
        docx::set_section_paper(&mut source, index, &paper, None).unwrap();
        docx::set_section_page_number(&mut source, index, Some(number)).unwrap();
        docx::set_section_page_number_format(&mut source, index, format).unwrap();
        docx::set_section_page_alignment(&mut source, index, alignment).unwrap();
    }
    word_headers::edit_at(
        &mut source,
        Target { footer: true, variant: Variant::Default },
        0,
        0,
        Edit::InsertField { selection: 0..0, field: Field::Page },
    ).unwrap();
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let (saved, _) = build_generated_document(&source).unwrap();
    let print = |doc: &Document| {
        pages(doc, &mut TextEngine::default()).unwrap().into_iter().map(|page| {
            page.draws.into_iter().filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some((glyph.unicode, glyph.x, glyph.y)),
                _ => None,
            }).collect::<Vec<_>>()
        }).collect::<Vec<_>>()
    };
    let source_print = print(&source);
    assert_eq!(source_print.len(), 2);
    assert!(source_print[0].iter().any(|(text, _, _)| text == "4"));
    let second_text: String = source_print[1].iter().map(|(text, _, _)| text.as_str()).collect();
    assert!(second_text.contains("IX"));
    assert_eq!(print(&saved), source_print);
}

#[test]
fn generated_doc_preserves_different_column_layouts_per_section() {
    use crate::layout::{Draw, TextEngine, pages};

    let mut source = Document::new(Kind::Document);
    source.set_text("First column\nFirst section\nSecond column\nSecond section");
    docx::set_section_break_before(&mut source, 2, SectionStart::Next).unwrap();
    let paper = PrintSettings {
        custom_paper: Some([595.3, 841.9]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut source, 0, &paper, None).unwrap();
    docx::set_section_paper(&mut source, 2, &paper, None).unwrap();
    docx::set_section_equal_columns(&mut source, 0, 2).unwrap();
    docx::set_section_equal_column_gap(&mut source, 0, 400).unwrap();
    docx::set_section_custom_columns(&mut source, 2, &[(4000, 400), (5000, 0)]).unwrap();
    docx::set_section_column_options(&mut source, 2, Some(true), Some(true)).unwrap();
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let (saved, _) = build_generated_document(&source).unwrap();
    for paragraph in [0, 2] {
        assert!(
            docx::section_column_settings(&saved, paragraph).unwrap()
                == docx::section_column_settings(&source, paragraph).unwrap(),
            "column settings changed at paragraph {paragraph}"
        );
    }
    let print = |doc: &Document| {
        pages(doc, &mut TextEngine::default()).unwrap().into_iter().map(|page| {
            page.draws.into_iter().filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some((glyph.unicode, glyph.x, glyph.y)),
                _ => None,
            }).collect::<Vec<_>>()
        }).collect::<Vec<_>>()
    };
    let source_print = print(&source);
    assert_eq!(source_print.len(), 2);
    assert_eq!(print(&saved), source_print);
}

#[test]
fn generated_doc_preserves_section_line_numbers_and_page_borders() {
    use crate::layout::{TextEngine, pages};
    use docx::{PageBorderColor, PageBorderEdit, PageBorderLine, PageBorderTarget};

    let mut source = Document::new(Kind::Document);
    source.set_text("First paragraph\nSecond paragraph\nThird paragraph\nFourth paragraph");
    docx::set_section_break_before(&mut source, 2, SectionStart::Next).unwrap();
    let paper = PrintSettings {
        custom_paper: Some([595.3, 841.9]),
        ..PrintSettings::default()
    };
    for (index, first, mode, side, line, color) in [
        (0, 4, LineNumberMode::Page, PageBorderTarget::Top, PageBorderLine::Wave, [17, 85, 153]),
        (2, 7, LineNumberMode::Section, PageBorderTarget::Bottom, PageBorderLine::DoubleWave, [153, 51, 17]),
    ] {
        docx::set_section_paper(&mut source, index, &paper, None).unwrap();
        docx::edit_section_line_numbers(
            &mut source, index, mode,
            Some(LineNumberDetails { first, interval: 1, distance: Some(180) }),
        ).unwrap();
        docx::set_section_page_borders(&mut source, index, side, PageBorderEdit::Line(line)).unwrap();
        docx::set_section_page_borders(
            &mut source, index, side, PageBorderEdit::Color(PageBorderColor::Rgb(color)),
        ).unwrap();
    }
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let (saved, _) = build_generated_document(&source).unwrap();
    let base = std::env::temp_dir().join(format!("wxele-section-border-print-{}", new_chart_id()));
    let print = |doc: &Document, label: &str| {
        let mut engine = TextEngine::default();
        let pages = pages(doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        let path = base.with_extension(format!("{label}.pdf"));
        assert_eq!(crate::pdf::export(&pages, &mut engine, &path).unwrap(), 0);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        bytes
    };
    assert!(
        print(&source, "source") == print(&saved, "converted"),
        "printed line numbers or page borders differ after DOC conversion"
    );
}

#[test]
fn reopened_generated_doc_can_add_and_remove_a_section_break() {
    let path = std::env::temp_dir().join(format!("wxele-edit-section-{}.doc", new_chart_id()));
    let mut source = Document::new(Kind::Document);
    let text = "Before 東京🦀\nAfter Tiếng Việt";
    source.set_text(text);
    crate::formats::save(&mut source, &path).unwrap();
    let mut legacy = crate::formats::open(&path).unwrap();
    assert!(docx::set_section_break_before(&mut legacy, 1, SectionStart::Next).unwrap());
    let landscape = PrintSettings {
        landscape: true,
        custom_paper: Some([612., 792.]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut legacy, 1, &landscape, None).unwrap();
    crate::formats::save(&mut legacy, &path).unwrap();
    let mut reopened = crate::formats::open(&path).unwrap();
    assert_eq!(reopened.text(), text);
    assert_eq!(docx::section_break_before(&reopened, 1).unwrap(), Some(SectionStart::Next));
    assert_eq!(docx::section_page_settings(&reopened, 1).unwrap().1.size(), landscape.size());

    assert!(docx::remove_section_break_before(&mut reopened, 1).unwrap());
    crate::formats::save(&mut reopened, &path).unwrap();
    let reopened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(reopened.text(), text);
    assert_eq!(docx::section_break_before(&reopened, 1).unwrap(), None);
    assert_eq!(reopened.print.size(), landscape.size());
}

#[test]
fn reopened_doc_can_edit_paper_stocks_without_a_size_change() {
    let mut source = Document::new(Kind::Document);
    source.set_text("First section\nSecond section");
    docx::set_section_break_before(&mut source, 1, SectionStart::Next).unwrap();
    let paper = PrintSettings {
        custom_paper: Some([612., 792.]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut source, 0, &paper, Some(2)).unwrap();
    docx::set_section_paper(&mut source, 1, &paper, Some(54)).unwrap();
    let path = std::env::temp_dir().join(format!("wxele-edit-stock-{}.doc", new_chart_id()));
    crate::formats::save(&mut source, &path).unwrap();
    let mut legacy = crate::formats::open(&path).unwrap();
    assert!(docx::set_section_paper(&mut legacy, 0, &paper, Some(54)).unwrap());
    assert!(docx::set_section_paper(&mut legacy, 1, &paper, Some(2)).unwrap());
    crate::formats::save(&mut legacy, &path).unwrap();
    let reopened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    for (index, code) in [(0, 54), (1, 2)] {
        let (_, saved_paper, saved_code) = docx::section_page_settings(&reopened, index).unwrap();
        assert_eq!(saved_paper.size(), paper.size());
        assert_eq!(saved_code, Some(code));
    }
}

#[test]
fn generated_doc_keeps_distinct_paper_stocks_with_the_same_dimensions() {
    use crate::layout::{Draw, PrintScope, TextEngine, print_pages_for};

    let mut source = Document::new(Kind::Document);
    source.set_text("Letter Small\nLetter Transverse");
    docx::set_section_break_before(&mut source, 1, SectionStart::Next).unwrap();
    let paper = PrintSettings {
        custom_paper: Some([612., 792.]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut source, 0, &paper, Some(2)).unwrap();
    docx::set_section_paper(&mut source, 1, &paper, Some(54)).unwrap();
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let (saved, _) = build_generated_document(&source).unwrap();
    let stocks = |doc: &Document| {
        let pages = print_pages_for(doc, &mut TextEngine::default(), PrintScope::Workbook).unwrap();
        assert_eq!(pages.len(), 2);
        pages.iter().map(|page| {
            assert_eq!((page.width, page.height), paper.size());
            page.draws.iter().find_map(|draw| match draw {
                Draw::PrintPaper(code) => Some(*code),
                _ => None,
            })
        }).collect::<Vec<_>>()
    };
    assert_eq!(stocks(&source), [Some(2), Some(54)]);
    assert_eq!(stocks(&saved), stocks(&source));
}

#[test]
fn generated_doc_preserves_section_trays_and_gutters() {
    use crate::layout::{Draw, PrintScope, TextEngine, print_pages_for};

    let mut source = Document::new(Kind::Document);
    source.set_text("First\nSecond\nThird\nFourth");
    let Content::Text(paragraphs) = &mut source.content else {
        panic!();
    };
    paragraphs[1].page_break_before = true;
    paragraphs[3].page_break_before = true;
    docx::set_section_break_before(&mut source, 2, SectionStart::Next).unwrap();
    docx::write_section_paper_sources(&mut source, 0, [Some(4), Some(2)]).unwrap();
    docx::write_section_paper_sources(&mut source, 2, [Some(1), Some(5)]).unwrap();
    docx::write_section_gutter(&mut source, 0, 180).unwrap();
    docx::write_section_gutter(&mut source, 2, 360).unwrap();
    docx::set_section_rtl_gutter(&mut source, 2, true).unwrap();
    let path = std::env::temp_dir().join(format!("wxele-section-trays-{}.doc", new_chart_id()));
    crate::formats::save(&mut source, &path).unwrap();
    let saved = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();

    assert_eq!(docx::section_gutter(&saved, 0).unwrap(), (2, 180, false));
    assert_eq!(docx::section_gutter(&saved, 2).unwrap(), (4, 360, true));
    let pages = print_pages_for(&saved, &mut TextEngine::default(), PrintScope::Workbook).unwrap();
    assert_eq!(pages.len(), 4);
    let trays: Vec<_> = pages.iter().map(|page| {
        page.draws.iter().find_map(|draw| match draw {
            Draw::PrintPaperSource(tray) => Some(*tray),
            _ => None,
        })
    }).collect();
    assert_eq!(trays, [Some(4), Some(2), Some(1), Some(5)]);
}

#[test]
fn word_paper_sources_survive_conversion_and_drive_print_pages() {
    use crate::layout::{Draw, PrintScope, TextEngine, print_pages_for};

    let mut source = Document::new(Kind::Document);
    source.set_text(&vec!["給紙トレイの確認"; 100].join("\n"));
    docx::write_section_paper_sources(&mut source, 0, [Some(4), Some(2)]).unwrap();
    let base = std::env::temp_dir().join(format!("wxele-word-trays-{}", new_chart_id()));
    let legacy = base.with_extension("doc");
    let modern = base.with_extension("docx");
    crate::formats::save(&mut source, &legacy).unwrap();
    let mut reopened = crate::formats::open(&legacy).unwrap();
    crate::formats::save(&mut reopened, &modern).unwrap();
    for path in [legacy, modern] {
        let doc = crate::formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let pages = print_pages_for(&doc, &mut TextEngine::default(), PrintScope::Workbook).unwrap();
        assert!(pages.len() >= 2);
        for (index, page) in pages.iter().enumerate() {
            let source = page.draws.iter().find_map(|draw| match draw {
                Draw::PrintPaperSource(source) => Some(*source),
                _ => None,
            });
            assert_eq!(source, Some(if index == 0 { 4 } else { 2 }));
        }
    }
}

#[test]
fn generated_doc_preserves_mixed_writing_directions_and_section_grids() {
    use crate::layout::{Draw, TextEngine, pages};
    use docx::CharacterGridMode;

    let mut source = Document::new(Kind::Document);
    source.set_text("横書き A\n縦書き B");
    docx::set_section_break_before(&mut source, 1, SectionStart::Next).unwrap();
    let paper = PrintSettings {
        custom_paper: Some([595.3, 841.9]),
        ..PrintSettings::default()
    };
    docx::set_section_paper(&mut source, 0, &paper, None).unwrap();
    docx::set_section_paper(&mut source, 1, &paper, None).unwrap();
    docx::set_section_vertical(&mut source, 1, true).unwrap();
    for (index, pitch, mode, delta) in [
        (0, 360, CharacterGridMode::AddSpacing, 2048),
        (1, 480, CharacterGridMode::Snap, 4096),
    ] {
        docx::set_section_line_grid(&mut source, index, pitch).unwrap();
        docx::set_section_character_grid(&mut source, index, Some((mode, delta))).unwrap();
    }
    let source = docx::read(docx::write(&source).unwrap()).unwrap();
    let (saved, _) = build_generated_document(&source).unwrap();
    assert_eq!(saved.text(), source.text());
    assert!(!docx::section_vertical(&saved, 0).unwrap());
    assert!(docx::section_vertical(&saved, 1).unwrap());
    assert_eq!(docx::section_line_grid(&saved, 0).unwrap().1, 360);
    assert_eq!(docx::section_line_grid(&saved, 1).unwrap().1, 480);
    assert_eq!(
        docx::section_character_grid(&saved, 0).unwrap().1,
        Some((CharacterGridMode::AddSpacing, 2048))
    );
    assert_eq!(
        docx::section_character_grid(&saved, 1).unwrap().1,
        Some((CharacterGridMode::Snap, 4096))
    );
    let print = |doc: &Document| {
        pages(doc, &mut TextEngine::default()).unwrap().into_iter().map(|page| {
            page.draws.into_iter().filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some((glyph.unicode, glyph.x, glyph.y, glyph.rotation)),
                _ => None,
            }).collect::<Vec<_>>()
        }).collect::<Vec<_>>()
    };
    let printed = print(&source);
    assert_eq!(printed.len(), 2);
    assert!(printed.iter().all(|glyphs| !glyphs.is_empty()));
    assert_eq!(print(&saved), printed);
}

#[test]
fn docx_vertical_section_and_grid_convert_to_doc() {
    let mut source = Document::new(Kind::Document);
    source.set_text("縦書きの確認");
    docx::set_section_vertical(&mut source, 0, true).unwrap();
    docx::set_section_line_grid(&mut source, 0, 400).unwrap();
    let character_grid = Some((docx::CharacterGridMode::Snap, 4096));
    docx::set_section_character_grid(&mut source, 0, character_grid).unwrap();
    let mut source = docx::read(docx::write(&source).unwrap()).unwrap();
    let target = std::env::temp_dir().join(format!("wxele-doc-vertical-{}.doc", new_chart_id()));
    super::super::save(&mut source, &target).unwrap();
    let reopened = super::super::open(&target).unwrap();
    std::fs::remove_file(target).unwrap();
    assert!(docx::section_vertical(&reopened, 0).unwrap());
    assert_eq!(docx::section_line_grid(&reopened, 0).unwrap().1, 400);
    assert_eq!(
        docx::section_character_grid(&reopened, 0).unwrap().1,
        character_grid
    );
    assert_eq!(reopened.text(), "縦書きの確認");
}

#[test]
fn docx_custom_columns_convert_to_doc_in_right_to_left_order() {
    let mut source = Document::new(Kind::Document);
    source.set_text("段組みの確認");
    docx::set_section_custom_columns(&mut source, 0, &[(2_400, 360), (3_600, 0)]).unwrap();
    docx::set_section_column_options(&mut source, 0, Some(true), Some(true)).unwrap();
    let mut source = docx::read(docx::write(&source).unwrap()).unwrap();
    let target = std::env::temp_dir().join(format!("wxele-doc-columns-{}.doc", new_chart_id()));
    super::super::save(&mut source, &target).unwrap();
    let reopened = super::super::open(&target).unwrap();
    std::fs::remove_file(target).unwrap();
    let (_, settings) = docx::section_column_settings(&reopened, 0).unwrap();
    assert_eq!(settings.custom, vec![(120., 18.), (180., 0.)]);
    assert!(settings.separator);
    assert!(settings.right_to_left);
    assert_eq!(reopened.text(), source.text());
}

#[test]
fn docx_mixed_character_runs_convert_to_doc_at_utf16_boundaries() {
    use cosmic_text::fontdb;

    let mut fonts = fontdb::Database::new();
    fonts.load_system_fonts();
    crate::font_assets::load_portable_fonts(&mut fonts);
    let named = ["Arial", "Liberation Sans", "DejaVu Sans", "Times New Roman"]
        .into_iter()
        .filter(|name| {
            crate::font_assets::query_named_face(&fonts, name, fontdb::Query::default()).is_some()
        })
        .take(2)
        .collect::<Vec<_>>();
    let path = std::env::temp_dir().join(format!("wxele-doc-mixed-{}.doc", new_chart_id()));
    let mut document = Document::new(Kind::Document);
    document.set_text("前🦀東京·後");
    let mut package = docx::write(&document).unwrap();
    let plain_package = package.clone();
    let mut root = package.get("word/document.xml").unwrap();
    let paragraph = root.child_mut("body").unwrap().child_mut("p").unwrap();
    let original = paragraph.child("r").unwrap().clone();
    paragraph.remove("r");
    for (text, bold) in [("前🦀", false), ("東京·", true), ("後", false)] {
        let mut run = original.clone();
        run.remove("t");
        if bold && let [first, second] = named.as_slice() {
            let mut fonts = run.new_child("rFonts");
            for key in ["w:ascii", "w:hAnsi", "w:cs"] {
                fonts.set(key, first);
            }
            fonts.set("w:eastAsia", second);
            fonts.set("w:asciiTheme", "majorAscii");
            fonts.set("w:hAnsiTheme", "majorHAnsi");
            fonts.set("w:eastAsiaTheme", "majorEastAsia");
            fonts.set("w:cstheme", "majorBidi");
            fonts.set("w:hint", "eastAsia");
            run.child_mut("rPr").unwrap().push(fonts);
        }
        if bold {
            let bold = run.new_child("b");
            let script = run.new_child("vertAlign").with("w:val", "superscript");
            let highlight = run.new_child("highlight").with("w:val", "yellow");
            let strike = run.new_child("dstrike");
            let position = run.new_child("position").with("w:val", "3");
            let spacing = run.new_child("spacing").with("w:val", "12");
            let underline = run
                .new_child("u")
                .with("w:val", "single")
                .with("w:color", "000000")
                .with("w:themeColor", "accent1");
            let properties = run.child_mut("rPr").unwrap();
            properties.push(bold);
            properties.push(script);
            properties.push(highlight);
            properties.push(strike);
            properties.push(position);
            properties.push(spacing);
            properties.push(underline);
            let color = properties.child_mut("color").unwrap();
            color.set("w:val", "115599");
            color.set("w:themeColor", "accent2");
            color.set("w:themeShade", "80");
        }
        if text == "後" {
            let script = run.new_child("vertAlign").with("w:val", "subscript");
            run.child_mut("rPr").unwrap().push(script);
        }
        run.push(run.value_child("t", text).with("xml:space", "preserve"));
        paragraph.push(run);
    }
    package.put("word/document.xml", &root);
    let theme_path = "word/theme/theme1.xml";
    let font_scheme = if let [first, second] = named.as_slice() {
        format!(
            r#"<a:fontScheme><a:majorFont><a:latin typeface="{second}"/><a:ea typeface="{first}"/><a:cs typeface="{second}"/></a:majorFont></a:fontScheme>"#
        )
    } else {
        String::new()
    };
    package.parts.insert(theme_path.into(), format!(r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme><a:accent1><a:srgbClr val="992244"/></a:accent1><a:accent2><a:srgbClr val="2266AA"/></a:accent2></a:clrScheme>{font_scheme}</a:themeElements></a:theme>"#).into_bytes());
    let mut rels = word_headers::relationships(&package).unwrap();
    word_headers::add_relation(&mut rels, "theme", theme_path);
    package.put("word/_rels/document.xml.rels", &rels);
    super::super::add_type(
        &mut package,
        "/word/theme/theme1.xml",
        "application/vnd.openxmlformats-officedocument.theme+xml",
    )
    .unwrap();

    let mut projected = package.clone();
    resolve_conversion_run_theme(&mut projected, &plain_package).unwrap();
    let projected_markup = projected.get("word/document.xml").unwrap().bytes();
    assert!(String::from_utf8_lossy(&projected_markup).contains("w:color=\"992244\""));
    assert!(String::from_utf8_lossy(&projected_markup).contains("w:val=\"113355\""));
    let mut desired = normalized_characters(&projected).unwrap();
    if let [first, second] = named.as_slice() {
        assert_eq!(
            desired[1].1.fonts.each_ref().map(Option::as_deref),
            [Some(*second), Some(*first), Some(*second), Some(*second)],
        );
    }
    if named.len() == 2 {
        let default = doc_character_grid::default_document_font().unwrap();
        for index in [0, 2] {
            assert!(desired[index].1.fonts.iter().all(Option::is_none));
            for slot in &mut desired[index].1.fonts[..3] {
                *slot = Some(default.clone());
            }
        }
    }
    let mut parsed = docx::read(package).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    let source_pages = crate::layout::pages(&parsed, &mut engine).unwrap();
    super::super::save(&mut parsed, &path).unwrap();
    let reopened = super::super::open(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    assert_eq!(reopened.text(), document.text());
    assert_eq!(
        normalized_characters(&docx::write(&reopened).unwrap()).unwrap(),
        desired
    );
    assert_eq!(desired[1].0, "前🦀".len().."前🦀東京·".len());
    let converted_pages = crate::layout::pages(&reopened, &mut engine).unwrap();
    assert_eq!(source_pages.len(), 1);
    assert_eq!(converted_pages.len(), source_pages.len());
    let (width, height, source_pixels) = engine.raster(&source_pages[0], 1.5);
    let (converted_width, converted_height, converted_pixels) =
        engine.raster(&converted_pages[0], 1.5);
    assert_eq!((converted_width, converted_height), (width, height));
    assert!(
        source_pixels == converted_pixels,
        "inline formatting changed the rasterized print page"
    );
}

#[test]
fn new_plain_document_saves_as_doc_and_preserves_the_destination_on_unsupported_input() {
    let path = std::env::temp_dir().join(format!("wxele-new-document-{}.doc", new_chart_id()));
    let mut document = Document::new(Kind::Document);
    document.set_text("日本語 🦀\n\n한국어 · Tiếng Việt");
    let named_font = doc_character_grid::default_document_font().ok();
    let Content::Text(paragraphs) = &mut document.content else {
        unreachable!()
    };
    paragraphs[1].style.size = 16.;
    paragraphs[1].style.bold = true;
    if let Some(font) = &named_font {
        paragraphs[1].style.font.clone_from(font);
    }
    document.print.paper = "A5".into();
    document.print.landscape = true;
    super::super::save(&mut document, &path).unwrap();
    let reopened = super::super::open(&path).unwrap();
    assert_eq!(reopened.text(), document.text());
    assert_eq!(reopened.print.size(), document.print.size());
    assert!(reopened.print.landscape);
    let Content::Text(paragraphs) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(paragraphs[0].format.after, Some(3.85));
    assert_eq!(paragraphs[1].format.after, Some(0.));
    assert_eq!(paragraphs[2].format.after, Some(3.85));
    assert!(paragraphs[1].text.is_empty());
    assert!(paragraphs[1].style.bold);
    assert_eq!(paragraphs[1].style.size, 16.);
    if let Some(font) = named_font {
        assert_eq!(paragraphs[1].style.font, font);
    }
    assert_eq!(document.path.as_deref(), Some(path.as_path()));
    assert!(document.source_stamp.is_some());

    let mut styled = Document::new(Kind::Document);
    let Content::Text(paragraphs) = &mut styled.content else {
        unreachable!()
    };
    paragraphs[0].text = "missing font".into();
    paragraphs[0].style.font = "wxele test font that does not exist".into();
    let original = std::fs::read(&path).unwrap();
    let result = super::super::save(&mut styled, &path);
    let remaining = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(result.is_err());
    assert_eq!(remaining, original);
    assert!(styled.path.is_none());
}

fn update_character_piece_options(
    word: &mut [u8],
    table: &mut Vec<u8>,
    fib: usize,
    edits: &[(Range<usize>, doc_character_grid::RunProperties)],
) -> Result<()> {
    let DocPieceTable { plc, count, groups } = doc_piece_table(word, table, fib)?;
    let end = u32at(plc, count * 4)? as usize;
    let pieces = pieces(word, table, fib, end)?;
    let mut positions = Vec::new();
    let mut descriptors = Vec::new();
    let mut appended: Vec<Vec<u8>> = Vec::new();
    let mut ids = BTreeMap::<Vec<u8>, u16>::new();
    for (i, piece) in pieces.iter().enumerate() {
        let offset = (count + 1) * 4 + i * 8;
        let pcd = &plc[offset..offset + 8];
        let prm = u16at(pcd, 6)?;
        let stride = if piece.compressed { 1 } else { 2 };
        let mut cursor = piece.text.start;
        let first = edits.partition_point(|(range, _)| range.end <= piece.bytes.start);
        for (range, properties) in &edits[first..] {
            if range.start >= piece.bytes.end {
                break;
            }
            let Some(updated) = properties.updated_piece_group(prm, &groups)? else {
                continue;
            };
            let from = range.start.max(piece.bytes.start) - piece.bytes.start;
            let to = range.end.min(piece.bytes.end) - piece.bytes.start;
            if !from.is_multiple_of(stride) || !to.is_multiple_of(stride) {
                return Err(FALLBACK.into());
            }
            let start = piece.text.start + from / stride;
            let end = piece.text.start + to / stride;
            if cursor < start {
                positions.push(cursor as u32);
                descriptors.extend(relocated_piece(pcd, cursor - piece.text.start, prm, false)?);
            }
            let updated_prm = if let Some(&known) = ids.get(&updated) {
                known
            } else {
                let index = groups.len() + appended.len();
                if index > 0x7fff || updated.len() > 0x3fa2 {
                    return Err(FALLBACK.into());
                }
                let value = ((index as u16) << 1) | 1;
                appended.push(updated.clone());
                ids.insert(updated, value);
                value
            };
            positions.push(start as u32);
            descriptors.extend(relocated_piece(
                pcd,
                start - piece.text.start,
                updated_prm,
                false,
            )?);
            cursor = end;
        }
        if cursor < piece.text.end {
            positions.push(cursor as u32);
            descriptors.extend(relocated_piece(pcd, cursor - piece.text.start, prm, false)?);
        }
    }
    if appended.is_empty() {
        return Ok(());
    }
    positions.push(end as u32);
    let clx = encode_clx(groups, &appended, positions, descriptors)?;
    append_clx(word, table, fib, clx)
}

struct CharacterFileEdits {
    edits: CharacterRanges,
    text_bytes: Range<usize>,
}

fn character_file_ranges(
    word: &[u8],
    table: &[u8],
    (data, has_tables): (&[u8], bool),
    doc: &Document,
    edits: &[(Range<usize>, doc_character_grid::RunProperties)],
    has_notes: bool,
) -> Result<CharacterFileEdits> {
    let (_, _, fib, end) = doc_fib(word)?;
    let end = end as usize;
    let pieces = pieces(word, table, fib, end)?;
    let main = main_units(word, &pieces, end);
    let table_rows = if has_tables {
        editable_table_rows(word, table, data)?
    } else {
        Vec::new()
    };
    let covered = CoveredTableText::read(&main, &table_rows);
    let sections = doc_sections(word, table, fib + 2, &main, &mut Vec::new())?;
    let ranges: Vec<_> = if sections.is_empty() {
        std::iter::once(0..end).collect()
    } else {
        sections.into_iter().map(|(range, _)| range).collect()
    };
    let text = doc.text();
    let mut positions = Vec::with_capacity(edits.len());
    let mut byte = 0;
    let mut position = 0;
    for (range, properties) in edits {
        position += text
            .get(byte..range.start)
            .ok_or(FALLBACK)?
            .encode_utf16()
            .count();
        let count = text
            .get(range.clone())
            .ok_or(FALLBACK)?
            .encode_utf16()
            .count();
        positions.push((position..position + count, *properties));
        position += count;
        byte = range.end;
    }
    let mut output: CharacterRanges = Vec::new();
    let mut visible = 0;
    let mut piece = 0;
    let mut edit = 0;
    let mut matched = 0;
    for (index, range) in ranges.iter().enumerate() {
        let mut fields = DocFields::default();
        for cp in range.clone() {
            let mark = (main[cp] == 7)
                .then(|| table_mark_at(&table_rows, cp))
                .flatten();
            if covered.contains(cp)
                || mark == Some(TableMark::Row)
                || fields.visible(main[cp].into()).is_none()
                || (has_notes && main[cp] == 0x02)
            {
                continue;
            }
            if let Some(suffix) = covered.suffixes.get(&cp) {
                visible += suffix.encode_utf16().count();
            }
            while positions
                .get(edit)
                .is_some_and(|(span, _)| span.end <= visible)
            {
                edit += 1;
            }
            if let Some((span, properties)) = positions.get(edit)
                && span.contains(&visible)
            {
                if main[cp] == 13 || mark == Some(TableMark::Cell) {
                    return Err(FALLBACK.into());
                }
                while pieces[piece].text.end <= cp {
                    piece += 1;
                }
                let source = &pieces[piece];
                let stride = if source.compressed { 1 } else { 2 };
                let fc = source.bytes.start + (cp - source.text.start) * stride;
                if let Some((previous, value)) = output.last_mut()
                    && previous.end == fc
                    && value == properties
                {
                    previous.end += stride;
                } else {
                    output.push((fc..fc + stride, *properties));
                }
                matched += 1;
            }
            visible += 1;
        }
        fields.finish()?;
        if index + 1 < ranges.len() {
            visible += 1;
        }
    }
    if matched
        != positions
            .iter()
            .map(|(range, _)| range.len())
            .sum::<usize>()
    {
        return Err(FALLBACK.into());
    }
    output.sort_unstable_by_key(|(range, _)| range.start);
    let first = pieces
        .iter()
        .map(|piece| piece.bytes.start)
        .min()
        .ok_or(FALLBACK)?;
    let last = pieces
        .iter()
        .map(|piece| piece.bytes.end)
        .max()
        .ok_or(FALLBACK)?;
    Ok(CharacterFileEdits {
        edits: output,
        text_bytes: first..last,
    })
}

fn page_edits(before: Option<&PrintSettings>, after: &PrintSettings) -> Result<Vec<(u16, u32)>> {
    let write_all = before.is_none();
    let before = before.unwrap_or(after);
    let (w0, h0) = before.size();
    let (w, h) = after.size();
    let m0 = before.page_margins();
    let m = after.page_margins();
    let mut edits = Vec::new();
    let dimensions = |w: f32, h: f32| [(w.min(h) * 20.).round(), (w.max(h) * 20.).round()];
    if !write_all && dimensions(w0, h0) != dimensions(w, h) {
        edits.push((0x5026, 0));
    }
    if write_all || before.landscape != after.landscape {
        edits.push((0x301D, if after.landscape { 2 } else { 1 }));
    }
    for (opcode, previous, value, min, max) in [
        (0xB01F, w0, w, 144., 31680.),
        (0xB020, h0, h, 144., 31680.),
        (0xB021, m0.left, m.left, 0., 31680.),
        (0xB022, m0.right, m.right, 0., 31680.),
        (0x9023, m0.top, m.top, 0., 31665.),
        (0x9024, m0.bottom, m.bottom, 0., 31665.),
        (0xB017, m0.header, m.header, 0., 31680.),
        (0xB018, m0.footer, m.footer, 0., 31680.),
    ] {
        let twips = (value * 20.).round();
        if write_all || twips != (previous * 20.).round() {
            if !(min..=max).contains(&twips) {
                return Err(FALLBACK.into());
            }
            edits.push((opcode, twips as u32));
        }
    }
    Ok(edits)
}

fn encode_section_operand(opcode: u16, value: u32, fixed_vertical_margins: [bool; 2]) -> u32 {
    if matches!(opcode, 0x9023 | 0x9024) && fixed_vertical_margins[usize::from(opcode == 0x9024)] {
        u32::from((-(value as i16)) as u16)
    } else {
        value
    }
}

fn update_page(
    word: &mut Vec<u8>,
    table: &mut Vec<u8>,
    section: usize,
    edits: &[(u16, u32)],
    desired: &PrintSettings,
    fixed_vertical_margins: [bool; 2],
    page_border_replacement: Option<&[u8]>,
) -> Result<bool> {
    let (_, cslw_pos, fib, main_end) = doc_fib(word)?;
    let pair = fib + 2 + 6 * 8;
    let offset = u32at(word, pair)? as usize;
    let length = u32at(word, pair + 4)? as usize;
    let (plc, count) = if length == 0 {
        (&[][..], 0)
    } else {
        if length < 20 || !(length - 4).is_multiple_of(16) {
            return Err(FALLBACK.into());
        }
        (
            table
                .get(offset..)
                .and_then(|bytes| bytes.get(..length))
                .ok_or(FALLBACK)?,
            (length - 4) / 16,
        )
    };
    let sepx_field = |index| (count + 1) * 4 + index * 12 + 2;
    let fib_end = fib_end(word, fib)?;
    let property_range = |index| -> Result<Option<Range<usize>>> {
        let start = u32at(plc, sepx_field(index))?;
        if start == u32::MAX {
            return Ok(None);
        }
        let start = start as usize;
        let size = usize::from(u16at(word, start)?);
        let end = start + 2 + size;
        if start < fib_end || size > i16::MAX as usize || end > word.len() {
            return Err(FALLBACK.into());
        }
        Ok(Some(start..end))
    };
    if section >= count.max(1) {
        return Err(FALLBACK.into());
    }
    let current = if count == 0 {
        None
    } else {
        property_range(section)?
    };
    let pieces = pieces(word, table, fib, main_end as usize)?;
    let mut shared = false;
    let mut meaningful_end = pieces
        .iter()
        .map(|piece| piece.bytes.end)
        .max()
        .unwrap_or(fib_end);
    for index in 0..count {
        if let Some(range) = property_range(index)? {
            meaningful_end = meaningful_end.max(range.end);
            if index != section
                && let Some(current) = &current
            {
                if range == *current {
                    shared = true;
                } else if range.start < current.end && current.start < range.end {
                    return Err(FALLBACK.into());
                }
            }
        }
    }
    let original_properties = if let Some(range) = &current {
        if pieces
            .iter()
            .any(|piece| range.start < piece.bytes.end && piece.bytes.start < range.end)
        {
            return Err(FALLBACK.into());
        }
        &word[range.start + 2..range.end]
    } else {
        &[]
    };
    let replace_columns = edits.iter().any(|&(opcode, _)| opcode == 0x3005);
    let mut properties = Vec::with_capacity(original_properties.len());
    let mut operands = BTreeMap::new();
    let mut pos = 0;
    while pos < original_properties.len() {
        let bytes = &original_properties[pos..];
        let opcode = u16at(bytes, 0)?;
        let length = doc_section_operand_length(opcode, bytes)?;
        if pos + 2 + length > original_properties.len() {
            return Err(FALLBACK.into());
        }
        // These properties repeat once per column. Replace the whole list when
        // changing the column layout so removed indices cannot survive.
        let replace_border = page_border_replacement.is_some()
            && matches!(opcode, 0x522F | 0x702B..=0x702E | 0xD234..=0xD237);
        if !replace_border && (!replace_columns || !matches!(opcode, 0xF203 | 0xF204)) {
            operands.insert(opcode, properties.len() + 2);
            properties.extend_from_slice(&bytes[..2 + length]);
        }
        pos += 2 + length;
    }
    let mut complete;
    let edits = if count == 0 {
        complete = page_edits(None, desired)?;
        complete.extend(edits.iter().copied().filter(|(opcode, _)| {
            matches!(
                opcode,
                0x3005
                    | 0x5026
                    | 0x500B
                    | 0x900C
                    | 0x3019
                    | 0x3228
                    | 0xF203
                    | 0xF204
                    | 0x300E
                    | 0x3011
                    | 0x3013
                    | 0x5015
                    | 0x9016
                    | 0x301A
                    | 0x501B
                    | 0x501C
                    | 0x7044
                    | 0xB025
                    | 0x322A
                    | 0x9031
                    | 0x5032
                    | 0x5033
                    | 0x7030
            )
        }));
        &complete
    } else {
        edits
    };
    for &(opcode, value) in edits {
        if opcode == 0x501C && operands.contains_key(&0x7044) && !operands.contains_key(&0x501C) {
            continue;
        }
        let width = doc_section_operand_length(opcode, &[])?;
        let at = if let Some(&at) = operands.get(&opcode) {
            at
        } else {
            properties.extend_from_slice(&opcode.to_le_bytes());
            let at = properties.len();
            properties.resize(at + width, 0);
            at
        };
        let encoded = encode_section_operand(opcode, value, fixed_vertical_margins);
        properties[at..at + width].copy_from_slice(&encoded.to_le_bytes()[..width]);
    }
    if let Some(borders) = page_border_replacement {
        properties.extend_from_slice(borders);
    }
    if let Some(range) = current
        && !shared
        && range.len() == properties.len() + 2
    {
        word[range.start + 2..range.end].copy_from_slice(&properties);
        return Ok(false);
    }

    // Keep existing offsets stable. Only the ignored padding at cbMac moves.
    let cb_mac = u32at(word, cslw_pos + 2)? as usize;
    if u16at(word, 8)? != 0 || !(meaningful_end..=word.len()).contains(&cb_mac) {
        return Err(FALLBACK.into());
    }
    let property_size = i16::try_from(properties.len()).map_err(|_| FALLBACK)?;
    let padding = cb_mac % 2;
    let growth = padding + 2 + properties.len();
    if word
        .len()
        .checked_add(growth)
        .is_none_or(|len| len > i32::MAX as usize)
    {
        return Err(FALLBACK.into());
    }
    let start = cb_mac + padding;
    let mut appended = vec![0; padding];
    appended.extend_from_slice(&property_size.to_le_bytes());
    appended.extend_from_slice(&properties);
    word.splice(cb_mac..cb_mac, appended);
    word[cslw_pos + 2..cslw_pos + 6].copy_from_slice(&((cb_mac + growth) as u32).to_le_bytes());
    if count == 0 {
        let sections = section_table(&[(main_end, start as u32)])?;
        if table.len() > i32::MAX as usize - sections.len() {
            return Err(FALLBACK.into());
        }
        append_table_entry(word, table, fib, 6, &sections)?;
    } else {
        let pointer = offset + sepx_field(section);
        table[pointer..pointer + 4].copy_from_slice(&(start as u32).to_le_bytes());
    }
    Ok(true)
}

#[derive(PartialEq)]
struct SectionPrint {
    end: usize,
    vertical: bool,
    fixed_vertical_margins: [bool; 2],
    gutter: u32,
    rtl_gutter: bool,
    break_kind: Option<SectionStart>,
    alignment: PageAlignment,
    start: Option<u32>,
    format: Option<docx::PageNumberFormat>,
    lines: Option<(LineNumberMode, LineNumberDetails)>,
    columns: docx::SectionColumns,
    line_grid: u32,
    character_grid: Option<(docx::CharacterGridMode, i32)>,
}

fn section_print(doc: &Document, paragraphs: usize) -> Result<Vec<SectionPrint>> {
    let mut sections = if let Some(root) = word_document(doc)? {
        docx::page_sections(&root)
            .into_iter()
            .map(|(end, section)| {
                let (start, format) = docx::section_number_properties(section);
                let mode = docx::line_number_mode(section);
                Ok(SectionPrint {
                    end,
                    vertical: docx::vertical_section(section),
                    fixed_vertical_margins: docx_headers::Headers::section_fixed_vertical_margins(
                        section,
                    ),
                    gutter: docx_headers::Headers::section_gutter_twips(section),
                    rtl_gutter: docx_headers::Headers::section_rtl_gutter(section),
                    break_kind: docx::section_start(section),
                    alignment: PageAlignment::read(section),
                    start,
                    format,
                    lines: (mode != LineNumberMode::Off)
                        .then(|| (mode, LineNumberDetails::read(section))),
                    columns: docx::section_columns(Some(section))?,
                    line_grid: docx_headers::Headers::section_line_grid_twips(section),
                    character_grid: docx_headers::Headers::section_character_grid(section),
                })
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    if sections.is_empty() {
        sections.push(SectionPrint {
            end: paragraphs,
            vertical: false,
            fixed_vertical_margins: [false; 2],
            gutter: 0,
            rtl_gutter: false,
            break_kind: Some(SectionStart::Next),
            alignment: PageAlignment::Top,
            start: None,
            format: Some(docx::PageNumberFormat::Decimal),
            lines: None,
            columns: docx::SectionColumns::default(),
            line_grid: 0,
            character_grid: None,
        });
    }
    Ok(sections)
}

fn column_edits(
    expected: &mut Document,
    paragraph: usize,
    previous: &docx::SectionColumns,
    next: &docx::SectionColumns,
) -> Result<Vec<(u16, u32)>> {
    let mut edits = Vec::new();
    if previous.count != next.count || previous.custom != next.custom {
        if next.custom.is_empty() {
            docx::set_section_equal_columns(expected, paragraph, next.count)?;
            edits.extend([(0x500B, (next.count - 1) as u32), (0x3005, 1)]);
        } else {
            if !(2..=44).contains(&next.custom.len()) {
                return Err("旧 DOC の不等幅段組は 2〜44 段で指定してください。".into());
            }
            let columns = next.custom.iter().map(|&(width, gap)| {
                let width = (width * 20.).round();
                let gap = (gap * 20.).round();
                if !(718. ..=31680.).contains(&width) || !(0. ..=31680.).contains(&gap) {
                    return Err("旧 DOC の不等幅段組は段幅を 35.9〜1584 pt、間隔を 0〜1584 pt で指定してください。".into());
                }
                Ok((width as u32, gap as u32))
            }).collect::<Result<Vec<_>>>()?;
            docx::set_section_custom_columns(expected, paragraph, &columns)?;
            edits.extend([(0x500B, (columns.len() - 1) as u32), (0x3005, 0)]);
            for (index, &(width, gap)) in columns.iter().enumerate() {
                edits.push((0xF203, (width << 8) | index as u32));
                if index + 1 < columns.len() {
                    edits.push((0xF204, (gap << 8) | index as u32));
                }
            }
        }
    }
    if next.custom.is_empty() && (previous.gap != next.gap || !previous.custom.is_empty()) {
        let gap = (next.gap * 20.).round();
        if !(0. ..=31680.).contains(&gap) {
            return Err(FALLBACK.into());
        }
        let gap = gap as u32;
        if next.count > 1 {
            docx::set_section_equal_column_gap(expected, paragraph, gap)?;
        }
        edits.push((0x900C, gap));
    }
    let separator = (previous.separator != next.separator).then_some(next.separator);
    let rtl = (previous.right_to_left != next.right_to_left).then_some(next.right_to_left);
    if separator.is_some() || rtl.is_some() {
        docx::set_section_column_options(expected, paragraph, separator, rtl)?;
        edits.extend(separator.map(|enabled| (0x3019, u32::from(enabled))));
        edits.extend(rtl.map(|enabled| (0x3228, u32::from(enabled))));
    }
    Ok(edits)
}

type SectionGrid = (u32, Option<(docx::CharacterGridMode, i32)>);

fn grid_edits(
    expected: &mut Document,
    paragraph: usize,
    (old_line, old_character): SectionGrid,
    (line, character): SectionGrid,
) -> Result<Vec<(u16, u32)>> {
    let mut edits = Vec::new();
    if line > 31680 && (old_line, old_character) != (line, character) {
        return Err("旧 DOC の行グリッドは 0〜1584 pt で指定してください".into());
    }
    if old_line != line {
        docx::set_section_line_grid(expected, paragraph, line)?;
        if line > 0 {
            edits.push((0x9031, line));
        }
    }
    if old_character != character {
        if let Some((_, delta)) = character {
            if !(-670925..=6488064).contains(&delta) {
                return Err("旧 DOC の文字グリッドの加算幅が範囲外です".into());
            }
            edits.push((0x7030, delta as u32));
        }
        docx::set_section_character_grid(expected, paragraph, character)?;
    }
    if old_character != character || (old_line != line && (old_line == 0 || line == 0)) {
        let mode = match (line, character) {
            (0, _) => 0,
            (_, Some((docx::CharacterGridMode::Snap, _))) => 3,
            (_, Some((docx::CharacterGridMode::AddSpacing, _))) => 1,
            (_, None) => 2,
        };
        edits.push((0x5032, mode));
    }
    Ok(edits)
}

fn line_number_edits(
    expected: &mut Document,
    paragraph: usize,
    previous: Option<(LineNumberMode, LineNumberDetails)>,
    next: Option<(LineNumberMode, LineNumberDetails)>,
) -> Result<Vec<(u16, u32)>> {
    use LineNumberMode::*;
    let Some((mode, details)) = next else {
        docx::set_section_line_numbers(expected, paragraph, Off)?;
        return Ok(vec![(0x5015, 0)]);
    };
    let baseline = previous.map_or(
        LineNumberDetails {
            first: 1,
            interval: 1,
            distance: None,
        },
        |(_, details)| details,
    );
    let detail_change = (baseline != details).then_some(details);
    docx::edit_section_line_numbers(expected, paragraph, mode, detail_change)?;
    let mut edits = Vec::new();
    if previous.is_none_or(|(old, _)| old != mode) {
        let restart = match mode {
            Page => 0,
            Section => 1,
            Continuous => 2,
            Off => unreachable!(),
        };
        edits.push((0x3013, restart));
    }
    if previous.is_none() || baseline.interval != details.interval {
        if !(1..=100).contains(&details.interval) {
            return Err(FALLBACK.into());
        }
        edits.push((0x5015, u32::from(details.interval)));
    }
    if previous.is_none() || baseline.first != details.first {
        if !(1..=32767).contains(&details.first) {
            return Err(FALLBACK.into());
        }
        edits.push((0x501B, u32::from(details.first - 1)));
    }
    if previous.is_none() || baseline.distance != details.distance {
        if details
            .distance
            .is_some_and(|value| !(1..=31680).contains(&value))
        {
            return Err(
                "旧 DOC の行番号の距離は空欄または 0.05〜1584 pt で指定してください。".into(),
            );
        }
        edits.push((0x9016, u32::from(details.distance.unwrap_or(0))));
    }
    Ok(edits)
}

fn relocated_body_ruby(
    source: &Document,
    edited: &Document,
) -> Result<Vec<(usize, usize, Vec<u8>)>> {
    let mut markup = docx::body_ruby_markup(source)?;
    let (Content::Text(old), Content::Text(new)) = (&source.content, &edited.content) else {
        return Err(FALLBACK.into());
    };
    if old.len() == new.len() {
        let changes: Vec<_> = old
            .iter()
            .zip(new)
            .map(|(before, after)| paragraph_edit_span(&before.text, &after.text))
            .collect();
        for (paragraph, offset, _) in &mut markup {
            let (removed, inserted) = changes.get(*paragraph).ok_or(FALLBACK)?;
            if *offset >= removed.end {
                *offset = *offset - removed.len() + inserted.len();
            }
        }
    }
    Ok(markup)
}

pub(in crate::formats) fn save(doc: &mut Document, path: &Path) -> Result<()> {
    if let Content::Text(ps) = &doc.content
        && ps.iter().any(|p| p.format.word_numbering.is_some())
    {
        return Err("段落番号と箇条書きを保持するため、DOCX で保存してください".into());
    }
    let extension = doc.path.as_deref().and_then(Path::extension);
    if doc.path.is_none() || extension.is_some_and(|ext| ext.eq_ignore_ascii_case("docx")) {
        return save_generated_document(doc, path);
    }
    let source = doc
        .path
        .as_deref()
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("doc"))
        })
        .ok_or("旧 DOC で保存するには元の DOC ファイルが必要です。")?;
    if doc.source_stamp.is_none() || !crate::formats::source_matches(doc, source) {
        return Err(
            "元の DOC ファイルが変更されたか見つかりません。DOCX で保存してください。".into(),
        );
    }
    let mut original = read_doc(source)?;
    let mut bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let generated = is_generated_doc(&bytes)?;
    let section_boundaries = |doc: &Document| -> Result<Vec<usize>> {
        Ok(word_document(doc)?.as_ref().map_or_else(Vec::new, |root| {
            let sections = docx::page_sections(root);
            sections.iter().take(sections.len().saturating_sub(1))
                .map(|(end, _)| *end).collect()
        }))
    };
    // Inserting or deleting paragraphs changes the paragraph marks in the
    // middle of the piece table. Only rebuild verified Wxele documents.
    let changed_paragraph_structure = matches!((&original.content, &doc.content),
        (Content::Text(old), Content::Text(new))
            if old.len() != new.len() && !new.starts_with(old));
    // Manual breaks and tabs are binary control units. A change in their
    // positions can invalidate the in-place edit even at the same cell count.
    // Use the checked full writer only for our own documents with tables.
    let changed_controls = generated && matches!((&original.content, &doc.content),
        (Content::Text(old), Content::Text(new)) if old.iter().zip(new).any(|(a, b)| {
            let controls = |text: &str| text.encode_utf16().enumerate()
                .filter(|(_, unit)| matches!(*unit, 9 | 10)).collect::<Vec<_>>();
            a.text != b.text && controls(&a.text) != controls(&b.text)
        })) && !generated_table_shape(&original)?.is_empty();
    if (section_boundaries(&original)? != section_boundaries(doc)?
        || generated_table_shape(&original)? != generated_table_shape(doc)?
        || changed_paragraph_structure || changed_controls)
        && (generated || matches_generated_doc_without_marker(&bytes, &original, source)?)
    {
        let mut rebuilt = generated_edit_document(doc)?;
        save_generated_document(&mut rebuilt, path)?;
        *doc = rebuilt;
        return Ok(());
    }
    use crate::formats::word_notes;
    let has_notes = !word_notes::read(&original)?.references.is_empty();
    let notes_error = "脚注の参照位置を保持できない変更は DOCX 形式で保存してください。";
    let desired_ruby = docx::body_ruby_markup(doc)?;
    let body_ruby_changed = desired_ruby != relocated_body_ruby(&original, doc)?;
    let header_edits = match (word_package(&original), word_package(doc)) {
        (Some(original), Some(edited)) => header_ruby_edits(&original, &edited)?,
        _ => BTreeMap::new(),
    };
    let ruby_changed = body_ruby_changed || !header_edits.is_empty();
    if ruby_changed
        && (generated || matches_generated_doc_without_marker(&bytes, &original, source)?)
        && let Ok(mut rebuilt) = generated_edit_document(doc)
        && let Ok((saved, bytes)) = build_generated_document(&rebuilt)
    {
        write_generated_document(&mut rebuilt, path, saved, &bytes)?;
        *doc = rebuilt;
        return Ok(());
    }
    let ruby_error = "このルビの編集内容を保持するには DOCX 形式で保存してください";
    if ruby_changed {
        let readings = if body_ruby_changed {
            let readings = docx::body_ruby_readings(doc)?;
            if readings == docx::body_ruby_readings(&original)? {
                return Err(ruby_error.into());
            }
            Some(readings)
        } else {
            None
        };
        let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let mut word = compound_stream(&mut file, "/WordDocument")?;
        let flags = doc_fib(&word)?.0;
        if flags & 0x8100 != 0 {
            return Err(ruby_error.into());
        }
        let table = compound_stream(&mut file, doc_table_name(flags))?;
        let data = if file.is_stream("/Data") {
            compound_stream(&mut file, "/Data")?
        } else {
            Vec::new()
        };
        update_story_rubies(&mut word, &table, readings.as_deref(), header_edits)
            .map_err(|_| ruby_error)?;
        original = read_doc_streams(&word, &table, &data)?;
        if desired_ruby != relocated_body_ruby(&original, doc)? {
            return Err(ruby_error.into());
        }
        file.open_stream("/WordDocument")
            .and_then(|mut stream| stream.write_all(&word))
            .map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        bytes = file.into_inner().into_inner();
    }
    let (Content::Text(old), Content::Text(new)) = (&original.content, &doc.content) else {
        return Err(FALLBACK.into());
    };
    let appended = new.len() > old.len() && new.starts_with(old);
    let text_changed = old.len() != new.len()
        || old
            .iter()
            .zip(new)
            .any(|(before, after)| before.text != after.text);
    let previous_root = word_document(&original)?;
    let has_tables = previous_root
        .as_ref()
        .and_then(|root| root.child("body"))
        .is_some_and(|body| body.elements().any(|element| element.local() == "tbl"));
    let mut target = docx::write(doc)?;
    if appended {
        remove_empty_appended_runs(&mut target, old.len())?;
    }
    let edited_comments = target
        .parts
        .get("word/comments.xml")
        .filter(|_| text_changed);
    let target_comment_positions = edited_comments
        .map(|_| comment_positions(&target))
        .transpose()?;
    let moved_comments = if let Some(positions) = &target_comment_positions {
        comment_positions(&docx::write(&original)?)? != *positions
    } else {
        false
    };
    let appended_target = appended.then(|| docx::read(target.clone())).transpose()?;
    let desired_document = appended_target.as_ref().unwrap_or(doc);
    let mut expected = original.clone();
    if appended {
        let end = original.text().len();
        let change = doc.word_document_xml.is_some().then_some(end..end);
        expected.set_text_edit(&doc.text(), change);
    } else if edited_comments.is_some() || has_tables && text_changed {
        // Apply each paragraph edit separately so that the expected markup
        // moves its anchors without combining unrelated paragraphs into one edit.
        let mut text = original.text();
        let mut start = 0;
        for (before, after) in old.iter().zip(new) {
            if before.text != after.text {
                text.replace_range(start..start + before.text.len(), &after.text);
                if !expected.set_text_edit(&text, None) {
                    return Err(FALLBACK.into());
                }
            }
            start += after.text.len() + 1;
        }
    }
    let interval = word_headers::default_tab_interval(doc)?;
    let tab_changed = word_headers::set_default_tab_interval(&mut expected, interval)?;
    let binding = word_headers::binding_layout(doc)?;
    let binding_changed = word_headers::set_binding_layout(&mut expected, binding)?;
    let mut sections = BTreeMap::<usize, Vec<(u16, u32)>>::new();
    let previous = section_print(&original, old.len())?;
    let desired = section_print(desired_document, new.len())?;
    let desired_root = word_document(desired_document)?;
    let desired_sections = desired_root
        .as_ref()
        .map_or_else(Vec::new, docx::page_sections);
    let desired_prints = docx::section_prints(&desired_sections, &doc.print);
    let previous_sections = previous_root
        .as_ref()
        .map_or_else(Vec::new, docx::page_sections);
    let previous_prints = docx::section_prints(&previous_sections, &original.print);
    let margin_opcodes = [0xB021, 0xB022, 0x9023, 0x9024, 0xB017, 0xB018];
    let mut border_replacements = BTreeMap::new();
    let mut paper_code_changes = BTreeMap::new();
    if previous.len() != desired.len() {
        return Err(FALLBACK.into());
    }
    for (index, (previous, next)) in previous.into_iter().zip(&desired).enumerate() {
        if previous.end != next.end
            && !(appended
                && index + 1 == desired.len()
                && previous.end == old.len()
                && next.end == new.len())
        {
            return Err(FALLBACK.into());
        }
        let paragraph = next.end.saturating_sub(1);
        let section_borders = |sections: &[(usize, &'_ Element)]| {
            sections
                .get(index)
                .and_then(|(_, section)| page_borders(section))
                .cloned()
        };
        let old_borders = section_borders(&previous_sections);
        let new_borders = section_borders(&desired_sections);
        if old_borders.as_ref().map(Element::bytes) != new_borders.as_ref().map(Element::bytes) {
            let replacement = new_borders
                .as_ref()
                .map(page_border_operands)
                .transpose()?
                .unwrap_or_default();
            replace_page_borders(&mut expected, paragraph, new_borders.as_ref())?;
            border_replacements.insert(index, replacement);
            sections.entry(index).or_default();
        }
        if index + 1 < desired.len() {
            let next_print = &desired_prints[index];
            for (opcode, twips) in page_edits(Some(&previous_prints[index]), next_print)? {
                if let Some(side) = margin_opcodes.iter().position(|&value| value == opcode) {
                    docx::set_section_margin(&mut expected, paragraph, side, twips as f32 / 20.)?;
                } else {
                    docx::set_section_paper(&mut expected, paragraph, next_print, None)?;
                }
                sections.entry(index).or_default().push((opcode, twips));
            }
        }
        let old_code = previous_sections.get(index).and_then(|(_, section)| explicit_paper_code(section));
        if let Some((_, section)) = desired_sections.get(index)
            && explicit_paper_code(section) != old_code
            && let Some(code) = generated_paper_code(section)?
        {
            docx::set_section_paper(&mut expected, paragraph, &desired_prints[index], Some(u32::from(code)))?;
            paper_code_changes.insert(index, code);
        }
        let margins = desired_prints[index].page_margins();
        for (side, points) in [margins.top, margins.bottom].into_iter().enumerate() {
            let fixed = next.fixed_vertical_margins[side];
            if previous.fixed_vertical_margins[side] != fixed {
                docx::set_section_fixed_vertical_margin(
                    &mut expected,
                    paragraph,
                    side == 1,
                    fixed,
                )?;
                let twips = (points * 20.).round();
                if !(0. ..=31665.).contains(&twips) || (fixed && twips == 0.) {
                    return Err(FALLBACK.into());
                }
                sections
                    .entry(index)
                    .or_default()
                    .push((0x9023 + side as u16, twips as u32));
            }
        }
        if previous.vertical != next.vertical {
            docx::set_section_vertical(&mut expected, paragraph, next.vertical)?;
            sections
                .entry(index)
                .or_default()
                .push((0x5033, u32::from(next.vertical)));
        }
        if previous.gutter != next.gutter {
            let gutter = u16::try_from(next.gutter).map_err(|_| FALLBACK)?;
            docx::write_section_gutter(&mut expected, paragraph, gutter.into())?;
            sections
                .entry(index)
                .or_default()
                .push((0xB025, gutter.into()));
        }
        if previous.rtl_gutter != next.rtl_gutter {
            docx::set_section_rtl_gutter(&mut expected, paragraph, next.rtl_gutter)?;
            sections
                .entry(index)
                .or_default()
                .push((0x322A, u32::from(next.rtl_gutter)));
        }
        if previous.break_kind != next.break_kind {
            let preceding = index.checked_sub(1).ok_or(FALLBACK)?;
            let kind = next.break_kind.ok_or(FALLBACK)?;
            docx::set_section_break_before(&mut expected, desired[preceding].end, kind)?;
            let value = doc_section_break_code(kind);
            // DOC stores the kind at the end of the preceding section.
            sections.entry(preceding).or_default().push((0x3009, value));
        }
        if previous.alignment != next.alignment {
            docx::set_section_page_alignment(&mut expected, paragraph, next.alignment)?;
            sections
                .entry(index)
                .or_default()
                .push((0x301A, u32::from(doc_page_alignment_code(next.alignment))));
        }
        if previous.start != next.start {
            docx::set_section_page_number(&mut expected, paragraph, next.start)?;
            let edits = sections.entry(index).or_default();
            edits.push((0x3011, u32::from(next.start.is_some())));
            if let Some(start) = next.start {
                edits.push((0x501C, start.min(32766)));
                edits.push((0x7044, start));
            }
        }
        if previous.format != next.format {
            let format = next.format.ok_or(FALLBACK)?;
            docx::set_section_page_number_format(&mut expected, paragraph, format)?;
            sections
                .entry(index)
                .or_default()
                .push((0x300E, u32::from(doc_page_number_format_code(format))));
        }
        if previous.lines != next.lines {
            sections.entry(index).or_default().extend(line_number_edits(
                &mut expected,
                paragraph,
                previous.lines,
                next.lines,
            )?);
        }
        if previous.columns != next.columns {
            sections.entry(index).or_default().extend(column_edits(
                &mut expected,
                paragraph,
                &previous.columns,
                &next.columns,
            )?);
        }
        let grid_edits = grid_edits(
            &mut expected,
            paragraph,
            (previous.line_grid, previous.character_grid),
            (next.line_grid, next.character_grid),
        )?;
        if !grid_edits.is_empty() {
            sections.entry(index).or_default().extend(grid_edits);
        }
    }
    let paper_changes = page_edits(Some(&original.print), &doc.print)?;
    if !paper_changes.is_empty() {
        sections
            .entry(desired.len() - 1)
            .or_default()
            .extend(paper_changes);
    }
    for (&index, &code) in &paper_code_changes {
        let edits = sections.entry(index).or_default();
        edits.retain(|(opcode, _)| *opcode != 0x5026);
        edits.push((0x5026, u32::from(code)));
    }
    expected.print.paper.clone_from(&doc.print.paper);
    expected.print.custom_paper = doc.print.custom_paper;
    expected.print.landscape = doc.print.landscape;
    expected.print.margin = doc.print.margin;
    expected.print.margins = doc.print.margins;
    let Content::Text(paragraphs) = &mut expected.content else {
        unreachable!()
    };
    if paragraphs.len() != new.len() {
        return Err(FALLBACK.into());
    }
    let mut paragraph_options = BTreeMap::new();
    for (index, (paragraph, edited)) in paragraphs.iter_mut().zip(new).take(old.len()).enumerate() {
        let options = doc_paragraph_grid::stage_options(paragraph, edited)?;
        if !options.is_empty() {
            paragraph_options.insert(index, options);
        }
    }
    for &index in paragraph_options.keys() {
        let before = &old[index].format.tabs;
        let after = &new[index].format.tabs;
        for tab in before {
            if !after.iter().any(|next| next.position == tab.position) {
                docx::set_paragraph_tabs(&mut expected, index..index + 1, tab.position, None)?;
            }
        }
        for tab in after {
            if !before.contains(tab) {
                docx::set_paragraph_tabs(
                    &mut expected,
                    index..index + 1,
                    tab.position,
                    Some((tab.alignment, tab.leader)),
                )?;
            }
        }
    }
    let Content::Text(paragraphs) = &mut expected.content else {
        unreachable!()
    };
    for (paragraph, edited) in paragraphs.iter_mut().zip(new) {
        paragraph.text.clone_from(&edited.text);
    }
    let mut character_edits = Vec::new();
    let mut baseline = docx::write(&expected)?;
    let row_edits = if has_tables {
        stage_table_layouts(&mut baseline, &target)?
    } else {
        Vec::new()
    };
    if appended {
        remove_empty_appended_runs(&mut baseline, old.len())?;
    }
    if !same_legacy_projection(&baseline, &target)? {
        for edit in character_differences(&baseline, &target)? {
            let mut formats = edit.properties.formats();
            formats.extend(
                edit.font
                    .iter()
                    .cloned()
                    .map(super::super::word_headers::Format::Font),
            );
            if !formats.is_empty()
                && super::super::word_selection::edit_run_formats(
                    &mut expected,
                    edit.range.clone(),
                    formats,
                )?
            {
                character_edits.push(edit);
            }
        }
    }
    let mut expected_projection = docx::write(&expected)?;
    if has_tables {
        stage_table_layouts(&mut expected_projection, &target)?;
    }
    if appended {
        remove_empty_appended_runs(&mut expected_projection, old.len())?;
    }
    let paragraphs_match = |content: &Content| {
        let Content::Text(paragraphs) = content else {
            return false;
        };
        if paragraphs.len() != new.len() {
            return false;
        }
        paragraphs.iter().zip(new).all(|(actual, desired)| {
            if row_edits.is_empty() {
                actual == desired
            } else {
                let mut desired = desired.clone();
                desired.format.table_header = actual.format.table_header;
                desired.format.table_cant_split = actual.format.table_cant_split;
                actual == &desired
            }
        })
    };
    if !paragraphs_match(&expected.content)
        || expected.print != doc.print
        || !same_legacy_projection(&expected_projection, &target)?
    {
        return Err("旧 DOC に保存できない書式の変更があります。DOCX で保存してください。".into());
    }
    let section_changed = !sections.is_empty();
    let mut character_changed = !character_edits.is_empty();
    let paragraph_options_changed = !paragraph_options.is_empty() || !row_edits.is_empty();
    let word_changed =
        old != new || section_changed || character_changed || paragraph_options_changed;
    let settings_changed = tab_changed || binding_changed;
    let mut saved_projection =
        (ruby_changed && !word_changed && !settings_changed).then(|| original.clone());
    let bytes = if !word_changed && !settings_changed {
        bytes
    } else {
        let mut file =
            cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|error| error.to_string())?;
        let mut read = |name| {
            let mut bytes = Vec::new();
            file.open_stream(name)?.read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(bytes)
        };
        let mut word = read("/WordDocument").map_err(|error| error.to_string())?;
        let (flags, _, fib, _) = doc_fib(&word)?;
        if flags & 0x8100 != 0 {
            return Err(FALLBACK.into());
        }
        let table_name = doc_table_name(flags);
        let mut table = read(table_name).map_err(|error| error.to_string())?;
        let mut data = if file.is_stream("/Data") {
            compound_stream(&mut file, "/Data")?
        } else {
            Vec::new()
        };
        let data_len = data.len();
        let mut resized = appended
            || moved_comments
            || old.iter().zip(new).any(|(old, new)| {
                old.text.encode_utf16().count() != new.text.encode_utf16().count()
            });
        let had_character_runs = u32at(&word, fib + 6 + 12 * 8)? != 0;
        if old != new {
            if resized {
                resize_main_story(&mut word, &mut table, (&data, has_tables), old, new)?;
            } else if let Err(in_place_error) =
                update_text(&mut word, &table, &data, old, new, has_notes)
            {
                // The same number of UTF-16 units can still require a new text
                // stream, for example when a compressed piece gains Japanese.
                word = compound_stream(&mut file, "/WordDocument")?;
                resize_main_story(&mut word, &mut table, (&data, has_tables), old, new)
                    .map_err(|_| in_place_error)?;
                resized = true;
            }
        }
        if appended {
            let relocated = read_doc_streams(&word, &table, &data)?;
            character_edits = character_differences(&docx::write(&relocated)?, &target)?;
            character_changed = !character_edits.is_empty();
        }
        let relocated_characters = resized && had_character_runs;
        let mut page_table_changed = false;
        for (index, edits) in sections {
            page_table_changed |= update_page(
                &mut word,
                &mut table,
                index,
                &edits,
                &doc.print,
                desired[index].fixed_vertical_margins,
                border_replacements.get(&index).map(Vec::as_slice),
            )?;
        }
        if character_changed {
            let mut fonts = if character_edits.iter().any(|edit| edit.font.is_some()) {
                doc_character_grid::FontTable::read(&word, &table, fib + 2)?
            } else {
                doc_character_grid::FontTable::default()
            };
            fonts.register(
                &mut word,
                &mut table,
                fib + 2,
                character_edits
                    .iter()
                    .filter_map(|edit| edit.font.as_deref()),
            )?;
            let edits = character_edits
                .into_iter()
                .map(|mut edit| {
                    if let Some(font) = edit.font {
                        edit.properties
                            .set_font_index(fonts.index(&font).ok_or(FALLBACK)?);
                    }
                    Ok((edit.range, edit.properties))
                })
                .collect::<Result<CharacterRanges>>()?;
            let edits =
                character_file_ranges(&word, &table, (&data, has_tables), doc, &edits, has_notes)?;
            doc_character_grid::rewrite(
                &mut word,
                &mut table,
                fib + 2,
                &edits.edits,
                edits.text_bytes,
            )?;
            update_character_piece_options(&mut word, &mut table, fib, &edits.edits)?;
        }
        if paragraph_options_changed {
            let edits = paragraph_option_file_positions(
                &word,
                &table,
                (&data, has_tables),
                &paragraph_options,
                &row_edits,
            )?;
            doc_paragraph_grid::rewrite(
                &mut word,
                &mut table,
                fib,
                &edits.positions,
                &edits.boundaries,
                &mut data,
            )?;
            update_paragraph_piece_options(&mut word, &mut table, &data, fib, &edits.marks)?;
        }
        if word_changed {
            file.open_stream("/WordDocument")
                .and_then(|mut stream| stream.write_all(&word))
                .map_err(|error| error.to_string())?;
        }
        if settings_changed {
            let range = doc_dop_range(&word, table.len(), fib + 2)?
                .filter(|range| range.len() >= 84)
                .ok_or("元の DOC に文書設定の領域がありません。DOCX で保存してください。")?;
            let dop = &mut table[range];
            if tab_changed {
                dop[10..12].copy_from_slice(&((interval * 20.).round() as u16).to_le_bytes());
            }
            if binding_changed {
                set_dop_binding(dop, binding);
            }
        }
        if resized
            || has_tables && text_changed
            || edited_comments.is_some()
            || ruby_changed
            || section_changed
            || binding_changed
            || character_changed
            || paragraph_options_changed
            || has_notes
        {
            let saved = read_doc_streams(&word, &table, &data)?;
            let saved_root = word_document(&saved)?;
            let saved_sections = saved_root
                .as_ref()
                .map_or_else(Vec::new, docx::page_sections);
            let saved_prints = docx::section_prints(&saved_sections, &saved.print);
            for (&index, &code) in &paper_code_changes {
                let (_, section) = saved_sections.get(index).ok_or(FALLBACK)?;
                if generated_paper_code(section)? != Some(code) {
                    return Err(FALLBACK.into());
                }
            }
            for (&index, replacement) in &border_replacements {
                let saved = saved_sections
                    .get(index)
                    .and_then(|(_, section)| page_borders(section))
                    .map(page_border_operands)
                    .transpose()?
                    .unwrap_or_default();
                if &saved != replacement {
                    return Err(FALLBACK.into());
                }
            }
            if (ruby_changed || resized) && docx::body_ruby_markup(&saved)? != desired_ruby {
                return Err(ruby_error.into());
            }
            if let Some((comments, positions)) =
                edited_comments.zip(target_comment_positions.as_ref())
            {
                let saved_package = docx::write(&saved)?;
                if saved_package.parts.get("word/comments.xml") != Some(comments)
                    || comment_positions(&saved_package)? != *positions
                {
                    return Err(
                        "旧 DOC に書き込んだコメントを再読込で確認できませんでした。".into(),
                    );
                }
            }
            let table_layout_matches = if has_tables && (text_changed || paragraph_options_changed)
            {
                let mut projected = docx::write(&saved)?;
                stage_table_layouts(&mut projected, &target)?.is_empty()
                    && same_legacy_projection(&projected, &target)?
            } else {
                true
            };
            if !paragraphs_match(&saved.content)
                || !page_edits(Some(&saved.print), &doc.print)?.is_empty()
                || saved_prints.iter().zip(&desired_prints).take(desired.len() - 1)
                    .any(|(old, new)| !matches!(page_edits(Some(old), new), Ok(edits) if edits.is_empty()))
                || section_print(&saved, new.len())? != desired
                || word_headers::binding_layout(&saved)? != binding
                || !table_layout_matches
                || ((character_changed || relocated_characters)
                    && normalized_characters(&docx::write(&saved)?)?
                        != normalized_characters(&target)?)
            {
                // Resizing a table cell can move character runs across FKP pages.
                // Only a Wxele-generated file may be rebuilt, and the full writer
                // must independently verify the result before replacing the source.
                if generated && has_tables && resized && text_changed {
                    let mut rebuilt = generated_edit_document(doc)?;
                    save_generated_document(&mut rebuilt, path)?;
                    *doc = rebuilt;
                    return Ok(());
                }
                return Err("旧 DOC に書き込んだ設定を再読込で確認できませんでした。".into());
            }
            saved_projection = Some(saved);
        }
        if resized
            || settings_changed
            || page_table_changed
            || character_changed
            || paragraph_options_changed
        {
            file.open_stream(table_name)
                .and_then(|mut stream| stream.write_all(&table))
                .map_err(|error| error.to_string())?;
        }
        if data.len() != data_len {
            let stream = if file.is_stream("/Data") {
                file.open_stream("/Data")
            } else {
                file.create_stream("/Data")
            };
            stream
                .and_then(|mut stream| {
                    if std::io::Seek::seek(&mut stream, std::io::SeekFrom::End(0))?
                        != data_len as u64
                    {
                        return Err(std::io::Error::other(
                            "doc の Data ストリーム長が一致しません",
                        ));
                    }
                    stream.write_all(&data[data_len..])
                })
                .map_err(|error| error.to_string())?;
        }
        if generated {
            file.open_stream(GENERATED_DOC_MARKER)
                .and_then(|mut stream| {
                    stream.write_all(&generated_doc_marker(&word, &table, &data))
                })
                .map_err(|error| error.to_string())?;
        }
        file.flush().map_err(|error| error.to_string())?;
        file.into_inner().into_inner()
    };
    if has_notes && let Some(saved) = &saved_projection {
        let actual = word_notes::read(saved)?;
        let desired = word_notes::read_from(&target.get("word/document.xml")?, Some(&target));
        if actual.references != desired.references
            || actual.stories.len() != desired.stories.len()
            || actual.stories.iter().any(|(key, story)| {
                desired
                    .stories
                    .get(key)
                    .is_none_or(|expected| story.markup.bytes() != expected.markup.bytes())
            })
        {
            return Err(notes_error.into());
        }
    }
    if !crate::formats::source_matches(doc, source) {
        return Err("保存中に元の DOC ファイルが変更されました。".into());
    }
    crate::formats::write_document_bytes(doc, path, &bytes)?;
    if let Some(saved) = saved_projection {
        doc.package = saved.package;
        doc.word_parts = saved.word_parts;
        doc.word_document_xml = saved.word_document_xml;
        doc.print = saved.print;
    }
    Ok(())
}
