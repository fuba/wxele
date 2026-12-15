use super::*;
use cosmic_text::fontdb;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const GRID: u16 = 0x0868;
const SPACING: u16 = 0x8840;
const INVALID: &str = "doc の文字書式範囲が不正です";

#[derive(Default)]
pub(super) struct FontTable {
    names: Vec<String>,
    defaults: [Option<u16>; 4],
    record_end: usize,
}

impl FontTable {
    pub(super) fn read(word: &[u8], table: &[u8], fib_pairs: usize) -> Result<Self> {
        let pair = fib_pairs + 15 * 8;
        let size = u32at(word, pair + 4)? as usize;
        if size == 0 {
            return Ok(Self::default());
        }
        let offset = u32at(word, pair)? as usize;
        let bytes = table
            .get(offset..)
            .and_then(|bytes| bytes.get(..size))
            .ok_or(INVALID)?;
        let count = usize::from(u16at(bytes, 0)?);
        if count > 0x7ff0 || u16at(bytes, 2)? != 0 {
            return Err(INVALID.into());
        }
        let mut names = Vec::with_capacity(count);
        let mut cursor = 4;
        for _ in 0..count {
            let length = usize::from(*bytes.get(cursor).ok_or(INVALID)?);
            cursor += 1;
            let ffn = bytes.get(cursor..cursor + length).ok_or(INVALID)?;
            cursor += length;
            let name = ffn.get(39..).ok_or(INVALID)?;
            let utf16: Vec<_> = name
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .take_while(|&unit| unit != 0)
                .collect();
            let name = String::from_utf16_lossy(&utf16);
            names.push(name);
        }
        let style_size = u32at(word, fib_pairs + 12)? as usize;
        let mut defaults = [None; 4];
        if style_size != 0 {
            let offset = u32at(word, fib_pairs + 8)? as usize;
            if let Some(sheet) = table
                .get(offset..)
                .and_then(|bytes| bytes.get(..style_size))
                && u16at(sheet, 0).is_ok_and(|size| size >= 18)
            {
                for (index, default) in defaults[..3].iter_mut().enumerate() {
                    *default = u16at(sheet, 14 + index * 2).ok();
                }
            }
        }
        Ok(Self {
            names,
            defaults,
            record_end: cursor,
        })
    }

    pub(super) fn has_defaults(&self) -> bool {
        self.defaults
            .iter()
            .flatten()
            .any(|&index| self.name(index).is_some())
    }

    pub(super) fn name(&self, index: u16) -> Option<&str> {
        self.names
            .get(usize::from(index))
            .map(String::as_str)
            .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
    }

    pub(super) fn index(&self, name: &str) -> Option<u16> {
        self.names
            .iter()
            .position(|entry| entry == name)
            .and_then(|index| u16::try_from(index).ok())
    }

    pub(super) fn register<'a>(
        &mut self,
        word: &mut [u8],
        table: &mut Vec<u8>,
        fib_pairs: usize,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Result<()> {
        let pair = fib_pairs + 15 * 8;
        let mut added = Vec::new();
        let mut installed = None;
        for name in names {
            if self.index(name).is_some() {
                continue;
            }
            if self.names.len() >= 0x7ff0 {
                return Err(INVALID.into());
            }
            let installed = installed.get_or_insert_with(installed_fonts);
            added.extend(font_record(installed, name)?);
            self.names.push(name.to_owned());
        }
        if added.is_empty() {
            return Ok(());
        }
        let offset = u32at(word, pair)? as usize;
        let size = u32at(word, pair + 4)? as usize;
        let mut updated = if size == 0 {
            vec![0; 4]
        } else {
            table
                .get(offset..)
                .and_then(|bytes| bytes.get(..self.record_end.min(size)))
                .ok_or(INVALID)?
                .to_vec()
        };
        updated[..2].copy_from_slice(&(self.names.len() as u16).to_le_bytes());
        updated.extend(added);
        let offset = u32::try_from(table.len()).map_err(|_| INVALID)?;
        let size = u32::try_from(updated.len()).map_err(|_| INVALID)?;
        word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
        word[pair + 4..pair + 8].copy_from_slice(&size.to_le_bytes());
        self.record_end = updated.len();
        table.extend(updated);
        Ok(())
    }

    fn apply(
        &self,
        run: &mut Element,
        indexes: [Option<u16>; 4],
        hint: Option<&str>,
        defaults: bool,
    ) {
        let props = run
            .child_ns_mut("rPr", W)
            .expect("generated DOCX run has properties");
        let mut fonts = props.new_child("rFonts");
        if let Some(hint) = hint {
            fonts.set("w:hint", hint);
        }
        for (i, attribute) in ["w:ascii", "w:eastAsia", "w:hAnsi", "w:cs"]
            .into_iter()
            .enumerate()
        {
            if let Some(name) = indexes[i]
                .or(if defaults { self.defaults[i] } else { None })
                .and_then(|index| self.name(index))
            {
                fonts.set(attribute, name);
            }
        }
        if !fonts.attrs.is_empty() {
            props.push(fonts);
            docx::order_run_properties(props);
        }
    }

    fn text_spans<'a>(
        &self,
        text: &'a str,
        indexes: [Option<u16>; 4],
        hint: Option<&str>,
    ) -> Vec<&'a str> {
        let attributes = ["w:ascii", "w:eastAsia", "w:hAnsi", "w:cs"];
        let names: [Option<&str>; 4] = std::array::from_fn(|i| {
            indexes[i]
                .or(self.defaults[i])
                .and_then(|index| self.name(index))
        });
        if names.iter().flatten().count() < 2 {
            return vec![text];
        }
        let font = |cluster: &str| {
            docx::font_attribute_order(cluster, hint)
                .into_iter()
                .find_map(|key| {
                    attributes
                        .iter()
                        .position(|&attribute| attribute == key)
                        .and_then(|i| names[i])
                })
        };
        let mut spans = Vec::new();
        let mut start = 0;
        let mut previous = None;
        for (offset, cluster) in text.grapheme_indices(true) {
            let current = font(cluster);
            if offset > start && previous != current {
                spans.push(&text[start..offset]);
                start = offset;
            }
            previous = current;
        }
        spans.push(&text[start..]);
        spans
    }
}

fn installed_fonts() -> fontdb::Database {
    crate::font_assets::document_database()
}

pub(super) fn default_document_font() -> Result<String> {
    let fonts = crate::font_assets::font_system();
    crate::font_assets::document_sans_serif(fonts.db())
        .map(str::to_owned)
        .ok_or_else(|| "旧 DOC の既定フォントが見つかりません。".into())
}

fn font_record(database: &fontdb::Database, name: &str) -> Result<Vec<u8>> {
    let Some(id) = crate::font_assets::query_named_face(database, name, fontdb::Query::default())
    else {
        // Spreadsheet clipboard runs commonly request Calibri. Preserve the
        // family even without Carlito, without inventing PANOSE or coverage
        // from an unrelated system font. Use regular weight and default charset.
        if name.eq_ignore_ascii_case("Calibri") {
            let mut record = vec![0u8; 40];
            record[2..4].copy_from_slice(&400u16.to_le_bytes());
            record[4] = 1;
            record.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            record[0] = (record.len() - 1) as u8;
            return Ok(record);
        }
        return Err(format!("「{name}」のフォント情報が見つかりません。DOCX で保存してください。"));
    };
    database
        .with_face_data(id, |bytes, index| {
            let face = ttf_parser::Face::parse(bytes, index).map_err(|_| INVALID)?;
            let mut ffn = vec![0; 39];
            let mono = face.is_monospaced();
            let mut family = if mono { 3 } else { 0 };
            let mut charset = 1;
            if let Some(os2) = face.raw_face().table(ttf_parser::Tag::from_bytes(b"OS/2")) {
                if let Some(panose) = os2.get(32..42) {
                    ffn[5..15].copy_from_slice(panose);
                    if !mono {
                        family = match (panose[0], panose[1]) {
                            (2, 2..=10) => 1,
                            (2, 11..=15) => 2,
                            (3, _) => 4,
                            (4, _) => 5,
                            _ => 0,
                        };
                    }
                }
                for (output, start) in [42, 46, 50, 54, 78, 82].into_iter().enumerate() {
                    if let Some(bytes) = os2.get(start..start + 4) {
                        let word = u32::from_be_bytes(bytes.try_into().unwrap());
                        ffn[15 + output * 4..19 + output * 4].copy_from_slice(&word.to_le_bytes());
                        if start == 78 && word & (1 << 31) != 0 {
                            charset = 2;
                        }
                    }
                }
            }
            let pitch = if mono { 1 } else { 2 };
            let true_type = u8::from(face.tables().glyf.is_some()) << 2;
            ffn[0] = pitch | true_type | (family << 4);
            ffn[1..3].copy_from_slice(&face.weight().to_number().min(1000).to_le_bytes());
            ffn[3] = charset;
            ffn.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            let length = u8::try_from(ffn.len()).map_err(|_| INVALID)?;
            ffn.insert(0, length);
            Ok(ffn)
        })
        .ok_or(INVALID)?
}

#[test]
fn calibri_record_without_installed_metrics_preserves_family_only() {
    let db = fontdb::Database::new();
    let record = font_record(&db, "Calibri").unwrap();
    assert_eq!(record.len(), usize::from(record[0]) + 1);
    assert_eq!(&record[1..5], &[0, 144, 1, 1]);
    assert!(record[5..40].iter().all(|&b| b == 0));
    assert_eq!(record[40..], "Calibri".encode_utf16().chain([0])
        .flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    assert!(font_record(&db, "Unknown family").is_err());
}

fn page_table(table: &[u8], offset: usize, size: usize) -> Result<&[u8]> {
    table
        .get(offset..)
        .and_then(|bytes| bytes.get(..size))
        .filter(|bytes| bytes.len() >= 12 && (bytes.len() - 4).is_multiple_of(8))
        .ok_or("doc の文字書式ページ一覧が不正です".into())
}

fn page_runs(word: &[u8], pn: u32) -> Result<impl Iterator<Item = Result<(Range<usize>, &[u8])>>> {
    let page = word
        .get((pn & 0x003f_ffff) as usize * 512..)
        .and_then(|bytes| bytes.get(..512))
        .ok_or("doc の文字書式ページが切れています")?;
    let count = usize::from(page[511]);
    if !(1..=101).contains(&count) {
        return Err("doc の文字書式件数が不正です".into());
    }
    let offsets = 4 * (count + 1);
    Ok((0..count).map(move |i| {
        let start = u32at(page, i * 4)? as usize;
        let end = u32at(page, (i + 1) * 4)? as usize;
        if start >= end {
            return Err(INVALID.into());
        }
        let property = 2 * usize::from(page[offsets + i]);
        let bytes = if property == 0 {
            &[][..]
        } else {
            page.get(property + 1..511)
                .and_then(|bytes| bytes.get(..usize::from(page[property])))
                .filter(|_| property >= offsets + count)
                .ok_or(INVALID)?
        };
        Ok((start..end, bytes))
    }))
}

fn property_records(bytes: &[u8], mut visit: impl FnMut(u16, &[u8])) -> Result<()> {
    super::doc_paragraph_grid::records(bytes, |opcode, record| {
        visit(opcode, record);
        Ok(())
    })
}

struct Page {
    data: [u8; 512],
    count: usize,
    tail: usize,
}

impl Page {
    fn new() -> Self {
        Self {
            data: [0; 512],
            count: 0,
            tail: 510,
        }
    }

    fn push(&mut self, range: Range<usize>, properties: &[u8]) -> Result<bool> {
        let len = u8::try_from(properties.len()).map_err(|_| INVALID)?;
        let offset = if properties.is_empty() {
            self.tail
        } else {
            self.tail.saturating_sub(properties.len() + 1) & !1
        };
        if 4 + 5 * (self.count + 1) > offset {
            return Ok(false);
        }
        let bounds = 4 * (self.count + 1);
        self.data
            .copy_within(bounds..bounds + self.count, bounds + 4);
        self.data[bounds - 4..bounds].copy_from_slice(&(range.start as u32).to_le_bytes());
        self.data[bounds..bounds + 4].copy_from_slice(&(range.end as u32).to_le_bytes());
        if !properties.is_empty() {
            self.data[offset] = len;
            self.data[offset + 1..offset + 1 + properties.len()].copy_from_slice(properties);
            self.data[bounds + 4 + self.count] = (offset / 2) as u8;
            self.tail = offset;
        } else {
            self.data[bounds + 4 + self.count] = 0;
        }
        self.count += 1;
        self.data[511] = self.count as u8;
        Ok(true)
    }

    fn append(self, word: &mut Vec<u8>, index: &mut Vec<(u32, u32)>) -> Result<()> {
        let start = u32at(&self.data, 0)?;
        let aligned = word.len().next_multiple_of(512);
        let pn = u32::try_from(aligned / 512).map_err(|_| INVALID)?;
        if pn > 0x003f_ffff {
            return Err(INVALID.into());
        }
        word.resize(aligned, 0);
        word.extend(self.data);
        index.push((start, pn));
        Ok(())
    }
}

fn rewrite_page(
    word: &mut Vec<u8>,
    index: &mut Vec<(u32, u32)>,
    old: impl IntoIterator<Item = (Range<usize>, Vec<u8>)>,
    edits: &[(Range<usize>, RunProperties)],
) -> Result<usize> {
    let mut page = Page::new();
    let mut push = |range: Range<usize>, properties: &[u8]| -> Result<()> {
        if !page.push(range.clone(), properties)? {
            std::mem::replace(&mut page, Page::new()).append(word, index)?;
            if !page.push(range, properties)? {
                return Err(INVALID.into());
            }
        }
        Ok(())
    };
    let mut covered = 0;
    for (range, properties) in old {
        let mut position = range.start;
        let first = edits.partition_point(|(edit, _)| edit.end <= position);
        for (edit, changes) in &edits[first..] {
            if edit.start >= range.end {
                break;
            }
            let from = edit.start.max(range.start);
            let to = edit.end.min(range.end);
            if position < from {
                push(position..from, &properties)?;
            }
            let edited = changes.rewrite(&properties)?;
            push(from..to, &edited)?;
            covered += to - from;
            position = to;
        }
        if position < range.end {
            push(position..range.end, &properties)?;
        }
    }
    page.append(word, index)?;
    Ok(covered)
}

pub(super) fn relocate(
    word: &mut Vec<u8>,
    table: &mut Vec<u8>,
    fib_pairs: usize,
    project: impl FnOnce(Vec<(Range<usize>, Vec<u8>)>) -> Result<Vec<(Range<usize>, Vec<u8>)>>,
) -> Result<()> {
    let pair = fib_pairs + 12 * 8;
    let size = u32at(word, pair + 4)? as usize;
    if size == 0 {
        return Ok(());
    }
    let plc = page_table(table, u32at(word, pair)? as usize, size)?;
    let count = (size - 4) / 8;
    let mut runs = Vec::new();
    for index in 0..count {
        let start = u32at(plc, index * 4)? as usize;
        let end = u32at(plc, (index + 1) * 4)? as usize;
        let pn = u32at(plc, (count + 1 + index) * 4)?;
        let mut cursor = start;
        for run in page_runs(word, pn)? {
            let (range, properties) = run?;
            if range.start != cursor || range.end > end {
                return Err(INVALID.into());
            }
            cursor = range.end;
            runs.push((range, properties.to_vec()));
        }
        if cursor != end {
            return Err(INVALID.into());
        }
    }
    let relocated = project(runs)?;
    let final_fc = u32::try_from(relocated.last().ok_or(INVALID)?.0.end).map_err(|_| INVALID)?;
    let mut index = Vec::new();
    rewrite_page(word, &mut index, relocated, &[])?;
    let offset = u32::try_from(table.len()).map_err(|_| INVALID)?;
    let size = u32::try_from(index.len() * 8 + 4).map_err(|_| INVALID)?;
    table.extend(
        index
            .iter()
            .map(|&(fc, _)| fc)
            .chain([final_fc])
            .flat_map(u32::to_le_bytes),
    );
    table.extend(index.into_iter().flat_map(|(_, pn)| pn.to_le_bytes()));
    word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
    word[pair + 4..pair + 8].copy_from_slice(&size.to_le_bytes());
    Ok(())
}

// Edits are sorted, nonoverlapping file-offset ranges. Only intersecting
// pages are replaced, and every unrelated SPRM stays byte-for-byte intact.
pub(super) fn rewrite(
    word: &mut Vec<u8>,
    table: &mut Vec<u8>,
    fib_pairs: usize,
    edits: &[(Range<usize>, RunProperties)],
    text_bytes: Range<usize>,
) -> Result<()> {
    if edits.is_empty() {
        return Ok(());
    }
    let (_, lw, _, _) = doc_fib(word)?;
    let pair = fib_pairs + 12 * 8;
    let offset = u32at(word, pair)? as usize;
    let size = u32at(word, pair + 4)? as usize;
    let mut index = Vec::new();
    let (covered, final_fc) = if size == 0 {
        let final_fc = u32::try_from(text_bytes.end).map_err(|_| INVALID)?;
        let covered = rewrite_page(word, &mut index, [(text_bytes, Vec::new())], edits)?;
        (covered, final_fc)
    } else {
        let plc = page_table(table, offset, size)?;
        let pages = (size - 4) / 8;
        let mut covered = 0;
        for i in 0..pages {
            let start = u32at(plc, i * 4)?;
            let end = u32at(plc, (i + 1) * 4)?;
            if start >= end {
                return Err(INVALID.into());
            }
            let pn = u32at(plc, (pages + 1 + i) * 4)?;
            let first = edits.partition_point(|(range, _)| range.end <= start as usize);
            if edits
                .get(first)
                .is_none_or(|(range, _)| range.start >= end as usize)
            {
                index.push((start, pn));
                continue;
            }
            let old = page_runs(word, pn)?
                .map(|entry| entry.map(|(range, props)| (range, props.to_vec())))
                .collect::<Result<Vec<_>>>()?;
            if old[0].0.start != start as usize || old.last().unwrap().0.end != end as usize {
                return Err(INVALID.into());
            }
            covered += rewrite_page(word, &mut index, old, edits)?;
        }
        (covered, u32at(plc, pages * 4)?)
    };
    if covered != edits.iter().map(|(range, _)| range.len()).sum::<usize>() {
        return Err(INVALID.into());
    }
    let offset = u32::try_from(table.len()).map_err(|_| INVALID)?;
    let size = u32::try_from(index.len() * 8 + 4).map_err(|_| INVALID)?;
    table.extend(
        index
            .iter()
            .map(|&(fc, _)| fc)
            .chain([final_fc])
            .flat_map(u32::to_le_bytes),
    );
    table.extend(index.into_iter().flat_map(|(_, pn)| pn.to_le_bytes()));
    word[pair..pair + 4].copy_from_slice(&offset.to_le_bytes());
    word[pair + 4..pair + 8].copy_from_slice(&size.to_le_bytes());
    // New FKPs are meaningful bytes beyond the old end of WordDocument.
    let length = u32::try_from(word.len()).map_err(|_| INVALID)?;
    word[lw + 2..lw + 6].copy_from_slice(&length.to_le_bytes());
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct RunProperties {
    field_character: bool,
    snap: Option<bool>,
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    underline: Option<&'static str>,
    size: Option<u16>,
    color: Option<[u8; 3]>,
    fonts: [Option<u16>; 4],
    font_hint: Option<&'static str>,
    style: Option<u16>,
    symbol: Option<(u16, u16)>,
    effects: RunEffects,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RunEffects {
    double_strike: Option<bool>,
    script: Option<&'static str>,
    position: Option<i16>,
    spacing: Option<i16>,
    highlight: Option<&'static str>,
    underline_color: Option<[u8; 3]>,
}

const SCRIPTS: [&str; 3] = ["baseline", "superscript", "subscript"];
const FONT_HINTS: [&str; 3] = ["default", "eastAsia", "cs"];
const HIGHLIGHTS: [&str; 17] = [
    "none",
    "black",
    "blue",
    "cyan",
    "green",
    "magenta",
    "red",
    "yellow",
    "white",
    "darkBlue",
    "darkCyan",
    "darkGreen",
    "darkMagenta",
    "darkRed",
    "darkYellow",
    "darkGray",
    "lightGray",
];

impl RunProperties {
    pub(super) fn supports_font_hint(value: &str) -> bool {
        FONT_HINTS.contains(&value)
    }

    pub(super) fn supports_effect(property: &Element) -> bool {
        if property.local() == "u" {
            return property
                .attr("w:val")
                .is_some_and(|value| UNDERLINES.iter().any(|&(_, style)| style == value))
                && property
                    .attrs
                    .iter()
                    .all(|(key, value)| match key.as_str() {
                        "w:val" => true,
                        "w:color" => {
                            value.len() == 6 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                        }
                        _ => false,
                    });
        }
        if !property.attrs.iter().all(|(key, _)| key == "w:val") {
            return false;
        }
        let value = property.attr("w:val");
        match property.local() {
            "dstrike" => matches!(
                value,
                None | Some("0" | "1" | "true" | "false" | "on" | "off")
            ),
            "vertAlign" => value.is_some_and(|value| SCRIPTS.contains(&value)),
            "highlight" => value.is_some_and(|value| HIGHLIGHTS.contains(&value)),
            "position" => value
                .and_then(|value| value.parse::<i16>().ok())
                .is_some_and(|value| (-3168..=3168).contains(&value)),
            "spacing" => value.is_some_and(|value| value.parse::<i16>().is_ok()),
            _ => false,
        }
    }

    pub(super) fn piece(prm: u16, groups: &[&[u8]]) -> Result<Self> {
        if prm & 1 != 0 {
            return Self::read(groups.get(usize::from(prm >> 1)).ok_or(INVALID)?);
        }
        Self::simple_piece(prm).map_or(Ok(Self::default()), |record| Self::read(&record))
    }

    fn simple_piece(prm: u16) -> Option<[u8; 3]> {
        let opcode: u16 = match (prm >> 1) & 0x7f {
            0x4d => 0x2a0c,
            0x55 => 0x0835,
            0x56 => 0x0836,
            0x57 => 0x0837,
            0x5e => 0x2a3e,
            0x62 => 0x2a42,
            0x68 => 0x2a48,
            0x73 => 0x2a53,
            _ => return None,
        };
        let [low, high] = opcode.to_le_bytes();
        Some([low, high, (prm >> 8) as u8])
    }

    pub(super) fn updated_piece_group(self, prm: u16, groups: &[&[u8]]) -> Result<Option<Vec<u8>>> {
        let simple;
        let records = if prm & 1 != 0 {
            *groups.get(usize::from(prm >> 1)).ok_or(INVALID)?
        } else if let Some(record) = Self::simple_piece(prm) {
            simple = record;
            &simple
        } else {
            return Ok(None);
        };
        let mut overlaps = false;
        property_records(records, |opcode, _| overlaps |= self.affects(opcode))?;
        overlaps.then(|| self.rewrite(records)).transpose()
    }

    fn affects(self, opcode: u16) -> bool {
        match opcode {
            0x0855 => self.field_character,
            GRID => self.snap.is_some(),
            0x0835 => self.bold.is_some(),
            0x0836 => self.italic.is_some(),
            0x0837 => self.strike.is_some(),
            0x2a53 => self.effects.double_strike.is_some(),
            0x2a48 => self.effects.script.is_some(),
            0x4845 => self.effects.position.is_some(),
            SPACING => self.effects.spacing.is_some(),
            0x2a0c => self.effects.highlight.is_some(),
            0x6877 => self.effects.underline_color.is_some(),
            0x2a3e => self.underline.is_some(),
            0x4a43 => self.size.is_some(),
            0x2a42 | 0x6870 => self.color.is_some(),
            0x4a4f..=0x4a51 => self.fonts[usize::from(opcode - 0x4a4f)].is_some(),
            0x4a5e => self.fonts[3].is_some(),
            0x286f => self.font_hint.is_some(),
            _ => false,
        }
    }

    fn overlay(self, piece: Self) -> Self {
        Self {
            field_character: piece.field_character || self.field_character,
            snap: piece.snap.or(self.snap),
            bold: piece.bold.or(self.bold),
            italic: piece.italic.or(self.italic),
            strike: piece.strike.or(self.strike),
            underline: piece.underline.or(self.underline),
            size: piece.size.or(self.size),
            color: piece.color.or(self.color),
            fonts: std::array::from_fn(|i| piece.fonts[i].or(self.fonts[i])),
            font_hint: piece.font_hint.or(self.font_hint),
            style: piece.style.or(self.style),
            symbol: piece.symbol.or(self.symbol),
            effects: RunEffects {
                double_strike: piece.effects.double_strike.or(self.effects.double_strike),
                script: piece.effects.script.or(self.effects.script),
                position: piece.effects.position.or(self.effects.position),
                spacing: piece.effects.spacing.or(self.effects.spacing),
                highlight: piece.effects.highlight.or(self.effects.highlight),
                underline_color: piece
                    .effects
                    .underline_color
                    .or(self.effects.underline_color),
            },
        }
    }
    pub(super) fn set_font_index(&mut self, index: u16) {
        self.set_font_indices([Some(index); 4]);
    }

    pub(super) fn field_character() -> Self {
        Self {
            field_character: true,
            ..Self::default()
        }
    }

    pub(super) fn with_default_text_format(mut self) -> Self {
        let default = Style::default();
        self.size.get_or_insert((default.size * 2.) as u16);
        self.color.get_or_insert(default.color);
        self
    }

    pub(super) fn set_font_indices(&mut self, indices: [Option<u16>; 4]) {
        self.fonts = indices;
    }

    pub(super) fn from_xml(run: &Element) -> Self {
        let Some(props) = run.child_ns("rPr", W) else {
            return Self::default();
        };
        let toggle = |name| props.child_ns(name, W).map(super::super::docx_styles::on);
        let value = |name| props.child_ns(name, W).and_then(|p| p.attr("w:val"));
        Self {
            field_character: false,
            snap: toggle("snapToGrid"),
            bold: toggle("b"),
            italic: toggle("i"),
            strike: toggle("strike"),
            underline: UNDERLINES
                .iter()
                .copied()
                .find_map(|(_, style)| (value("u") == Some(style)).then_some(style)),
            size: value("sz").and_then(|size| size.parse().ok()),
            color: value("color").and_then(super::super::colors::rgb),
            fonts: [None; 4],
            font_hint: props
                .child_ns("rFonts", W)
                .and_then(|fonts| fonts.attr("w:hint"))
                .and_then(|value| FONT_HINTS.into_iter().find(|&hint| hint == value)),
            style: None,
            symbol: None,
            effects: RunEffects {
                double_strike: toggle("dstrike"),
                script: SCRIPTS
                    .into_iter()
                    .find(|&script| value("vertAlign") == Some(script)),
                position: value("position").and_then(|value| value.parse().ok()),
                spacing: value("spacing").and_then(|value| value.parse().ok()),
                highlight: HIGHLIGHTS
                    .into_iter()
                    .find(|&color| value("highlight") == Some(color)),
                underline_color: props
                    .child_ns("u", W)
                    .and_then(|u| u.attr("w:color"))
                    .and_then(super::super::colors::rgb),
            },
        }
    }

    pub(super) fn changed(self, before: Self) -> Self {
        fn field<T: Copy + PartialEq>(new: Option<T>, old: Option<T>) -> Option<T> {
            (new != old).then_some(new).flatten()
        }
        Self {
            field_character: false,
            snap: field(self.snap, before.snap),
            bold: field(self.bold, before.bold),
            italic: field(self.italic, before.italic),
            strike: field(self.strike, before.strike),
            underline: field(self.underline, before.underline),
            size: field(self.size, before.size),
            color: field(self.color, before.color),
            fonts: [None; 4],
            font_hint: field(self.font_hint, before.font_hint),
            style: None,
            symbol: None,
            effects: RunEffects {
                double_strike: field(self.effects.double_strike, before.effects.double_strike),
                script: field(self.effects.script, before.effects.script),
                position: field(self.effects.position, before.effects.position),
                spacing: field(self.effects.spacing, before.effects.spacing),
                highlight: field(self.effects.highlight, before.effects.highlight),
                underline_color: field(
                    self.effects.underline_color,
                    before.effects.underline_color,
                ),
            },
        }
    }

    fn rewrite(self, original: &[u8]) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        property_records(original, |opcode, record| {
            if !self.affects(opcode) {
                bytes.extend_from_slice(record);
            }
        })?;
        for (opcode, toggle) in [
            (0x0855, self.field_character.then_some(true)),
            (GRID, self.snap),
            (0x0835, self.bold),
            (0x0836, self.italic),
            (0x0837, self.strike),
            (0x2a53, self.effects.double_strike),
        ] {
            if let Some(toggle) = toggle {
                bytes.extend(opcode.to_le_bytes());
                bytes.push(u8::from(toggle));
            }
        }
        if let Some(underline) = self.underline {
            let code = UNDERLINES
                .iter()
                .find_map(|&(code, style)| (style == underline).then_some(code))
                .ok_or(INVALID)?;
            bytes.extend([0x3e, 0x2a, code]);
        }
        if let Some(size) = self.size {
            bytes.extend([0x43, 0x4a]);
            bytes.extend(size.to_le_bytes());
        }
        if let Some([red, green, blue]) = self.color {
            bytes.extend([0x70, 0x68, red, green, blue, 0]);
        }
        if let Some(script) = self.effects.script {
            let value = SCRIPTS
                .iter()
                .position(|&name| name == script)
                .ok_or(INVALID)?;
            bytes.extend([0x48, 0x2a, value as u8]);
        }
        if let Some(spacing) = self.effects.spacing {
            bytes.extend(SPACING.to_le_bytes());
            bytes.extend(spacing.to_le_bytes());
        }
        if let Some(position) = self.effects.position {
            if !(-3168..=3168).contains(&position) {
                return Err(INVALID.into());
            }
            bytes.extend([0x45, 0x48]);
            bytes.extend(position.to_le_bytes());
        }
        if let Some(highlight) = self.effects.highlight {
            let value = HIGHLIGHTS
                .iter()
                .position(|&name| name == highlight)
                .ok_or(INVALID)?;
            bytes.extend([0x0c, 0x2a, value as u8]);
        }
        if let Some([red, green, blue]) = self.effects.underline_color {
            bytes.extend([0x77, 0x68, red, green, blue, 0]);
        }
        for (opcode, index) in [0x4a4f_u16, 0x4a50, 0x4a51, 0x4a5e]
            .into_iter()
            .zip(self.fonts)
        {
            if let Some(index) = index {
                bytes.extend(opcode.to_le_bytes());
                bytes.extend(index.to_le_bytes());
            }
        }
        if let Some(hint) = self.font_hint {
            let index = FONT_HINTS
                .iter()
                .position(|&value| value == hint)
                .ok_or(INVALID)?;
            bytes.extend([0x6f, 0x28, index as u8]);
        }
        Ok(bytes)
    }

    pub(super) fn read(bytes: &[u8]) -> Result<Self> {
        let mut run = Self::default();
        let toggle = |value| match value {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        property_records(bytes, |opcode, record| match opcode {
            GRID => run.snap = toggle(record[2]),
            0x0835 => run.bold = toggle(record[2]),
            0x0836 => run.italic = toggle(record[2]),
            0x0837 => run.strike = toggle(record[2]),
            0x2a53 => run.effects.double_strike = toggle(record[2]),
            0x2a48 => run.effects.script = SCRIPTS.get(usize::from(record[2])).copied(),
            0x286f => run.font_hint = FONT_HINTS.get(usize::from(record[2])).copied(),
            0x2a0c => run.effects.highlight = HIGHLIGHTS.get(usize::from(record[2])).copied(),
            0x4845 => {
                let position = i16::from_le_bytes([record[2], record[3]]);
                run.effects.position = (-3168..=3168).contains(&position).then_some(position);
            }
            SPACING => run.effects.spacing = Some(i16::from_le_bytes([record[2], record[3]])),
            0x6877 => {
                run.effects.underline_color =
                    (record[5] == 0).then_some([record[2], record[3], record[4]]);
            }
            0x2a3e => {
                run.underline = UNDERLINES
                    .iter()
                    .find_map(|&(code, style)| (code == record[2]).then_some(style));
            }
            0x4a43 => {
                let half_points = u16::from_le_bytes([record[2], record[3]]);
                run.size = (2..=818).contains(&half_points).then_some(half_points);
            }
            0x2a42 => {
                const PALETTE: [u32; 17] = [
                    0x000000, 0x000000, 0x0000ff, 0x00ffff, 0x00ff00, 0xff00ff, 0xff0000, 0xffff00,
                    0xffffff, 0x000080, 0x008080, 0x008000, 0x800080, 0x800000, 0x808000, 0x808080,
                    0xc0c0c0,
                ];
                run.color = PALETTE.get(usize::from(record[2])).map(|rgb| {
                    let [_, red, green, blue] = rgb.to_be_bytes();
                    [red, green, blue]
                });
            }
            0x6870 => {
                run.color = match record[5] {
                    0 => Some([record[2], record[3], record[4]]),
                    0xff => Some([0; 3]),
                    _ => None,
                };
            }
            0x4a4f..=0x4a51 | 0x4a5e => {
                let slot = if opcode == 0x4a5e {
                    3
                } else {
                    usize::from(opcode - 0x4a4f)
                };
                run.fonts[slot] = Some(u16::from_le_bytes([record[2], record[3]]));
            }
            0x4a30 => run.style = Some(u16::from_le_bytes([record[2], record[3]])),
            0x6a09 => {
                run.symbol = Some((
                    u16::from_le_bytes([record[2], record[3]]),
                    u16::from_le_bytes([record[4], record[5]]),
                ));
            }
            _ => {}
        })?;
        Ok(run)
    }

    pub(super) fn symbol_at(runs: &[(Range<usize>, Self)], cp: usize) -> Option<(u16, u16)> {
        let (range, props) = runs.get(runs.partition_point(|(range, _)| range.end <= cp))?;
        range.contains(&cp).then_some(props.symbol).flatten()
    }

    pub(super) fn formats(self) -> Vec<super::super::word_headers::Format> {
        use super::super::word_headers::Format;
        [
            self.snap.map(Format::SnapToGrid),
            self.bold.map(Format::Bold),
            self.italic.map(Format::Italic),
            self.strike.map(Format::Strike),
            self.underline
                .map(|style| Format::UnderlineStyle(style.into())),
            self.size
                .map(|half_points| Format::Size(f32::from(half_points) / 2.)),
            self.color.map(Format::Color),
            self.effects.double_strike.map(Format::DoubleStrike),
            self.effects.script.map(Format::Script),
            self.effects.position.map(Format::Position),
            self.effects.spacing.map(Format::CharacterSpacing),
            self.effects.highlight.map(Format::Highlight),
            self.effects.underline_color.map(Format::UnderlineColor),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn apply(self, run: &mut Element) -> Result<()> {
        for format in self.formats() {
            super::super::word_headers::format_runs(run, &format)?;
        }
        Ok(())
    }

    pub(super) fn style_xml(self, fonts: &FontTable, defaults: bool) -> Result<Option<Element>> {
        let mut run = Element::new("w:r").with("xmlns:w", W);
        run.push(run.new_child("rPr"));
        self.apply(&mut run)?;
        fonts.apply(&mut run, self.fonts, self.font_hint, defaults);
        Ok(run
            .child_ns("rPr", W)
            .filter(|properties| !properties.children.is_empty())
            .cloned())
    }
}

const UNDERLINES: [(u8, &str); 18] = [
    (0x00, "none"),
    (0x01, "single"),
    (0x02, "words"),
    (0x03, "double"),
    (0x04, "dotted"),
    (0x06, "heavy"),
    (0x07, "dashed"),
    (0x09, "dotDash"),
    (0x0A, "dotDotDash"),
    (0x0B, "wave"),
    (0x14, "dottedHeavy"),
    (0x17, "dashedHeavy"),
    (0x19, "dashDotHeavy"),
    (0x1A, "dashDotDotHeavy"),
    (0x1B, "wavyHeavy"),
    (0x27, "dashLong"),
    (0x2B, "wavyDouble"),
    (0x37, "dashLongHeavy"),
];

#[derive(Default)]
pub(super) struct Runs(Vec<(Range<usize>, RunProperties)>);

impl Runs {
    pub(super) fn read(word: &[u8], table: &[u8], fib_pairs: usize) -> Result<Self> {
        let pair = fib_pairs + 12 * 8;
        let size = u32at(word, pair + 4)? as usize;
        if size == 0 {
            return Ok(Self(Vec::new()));
        }
        let offset = u32at(word, pair)? as usize;
        let plc = page_table(table, offset, size)?;
        let pages = (plc.len() - 4) / 8;
        let mut runs = Vec::new();
        for index in 0..pages {
            let pn = u32at(plc, (pages + 1 + index) * 4)?;
            for entry in page_runs(word, pn)? {
                let (range, bytes) = entry?;
                let properties = RunProperties::read(bytes)?;
                if properties != RunProperties::default() {
                    runs.push((range, properties));
                }
            }
        }
        runs.sort_unstable_by_key(|(range, _)| range.start);
        if runs.windows(2).any(|pair| pair[0].0.end > pair[1].0.start) {
            return Err("doc の文字書式範囲が重複しています".into());
        }
        Ok(Self(runs))
    }

    pub(super) fn map_piece(
        &self,
        bytes: Range<usize>,
        cp: usize,
        stride: usize,
        piece: RunProperties,
        output: &mut Vec<(Range<usize>, RunProperties)>,
    ) {
        let start = self.0.partition_point(|(run, _)| run.end <= bytes.start);
        let mut cursor = 0;
        let mut push = |start, end, properties| {
            if start == end || properties == RunProperties::default() {
                return;
            }
            let range = cp + start / stride..cp + end / stride;
            if let Some((previous, value)) = output.last_mut()
                && previous.end == range.start
                && *value == properties
            {
                previous.end = range.end;
            } else {
                output.push((range, properties));
            }
        };
        for (run, properties) in &self.0[start..] {
            if run.start >= bytes.end {
                break;
            }
            let first = run.start.max(bytes.start) - bytes.start;
            let last = run.end.min(bytes.end) - bytes.start;
            if first.is_multiple_of(stride) && last.is_multiple_of(stride) {
                push(cursor, first, piece);
                push(first, last, properties.overlay(piece));
                cursor = last;
            }
        }
        push(cursor, bytes.len(), piece);
    }
}

pub(super) fn apply(
    body: &mut Element,
    main: &[u16],
    sections: impl IntoIterator<Item = (Range<usize>, usize)>,
    runs: &[(Range<usize>, RunProperties)],
    fonts: &FontTable,
    styles: Option<&super::doc_paragraph_grid::ParagraphProperties>,
) -> Result<()> {
    let inherited = styles.is_some_and(|styles| styles.has_character_formatting());
    if runs.is_empty() && !fonts.has_defaults() && !inherited {
        return Ok(());
    }
    let mut paragraphs = body.elements_mut().filter(|e| e.local() == "p");
    for (range, count) in sections {
        let mut fields = DocFields::default();
        let first = runs.partition_point(|(run, _)| run.end <= range.start);
        let mut active = runs[first..].iter().peekable();
        let mut visible =
            range.filter_map(|cp| fields.visible(main[cp].into()).map(|_| (cp, main[cp])));
        for _ in 0..count {
            let paragraph = paragraphs.next().ok_or("doc の段落位置が不正です")?;
            let mut spans: Vec<(Option<RunProperties>, Vec<u16>)> = Vec::new();
            let mut empty_mark = false;
            for (cp, unit) in visible.by_ref() {
                while active.peek().is_some_and(|(run, _)| run.end <= cp) {
                    active.next();
                }
                let properties = active
                    .peek()
                    .filter(|(run, _)| run.contains(&cp))
                    .map(|(_, properties)| *properties);
                if unit == 13 {
                    if spans.is_empty() && properties.is_some() {
                        spans.push((properties, Vec::new()));
                        empty_mark = true;
                    }
                    break;
                }
                if let Some((previous, units)) = spans.last_mut()
                    && (*previous == properties
                        || ((0xdc00..=0xdfff).contains(&unit)
                            && units
                                .last()
                                .is_some_and(|previous| (0xd800..=0xdbff).contains(previous))))
                {
                    units.push(unit);
                } else {
                    spans.push((properties, vec![unit]));
                }
            }
            if !inherited
                && !fonts.has_defaults()
                && !spans.iter().any(|(properties, _)| properties.is_some())
            {
                continue;
            }
            let mut replacement = Vec::new();
            for (properties, units) in spans {
                let Ok(text) = String::from_utf16(&units) else {
                    // A malformed run boundary can split a surrogate pair.
                    replacement.clear();
                    break;
                };
                let properties = properties.unwrap_or_default();
                for span in fonts.text_spans(&text, properties.fonts, properties.font_hint) {
                    let generated = docx::paragraph(&Paragraph {
                        text: super::doc_visible_text(span),
                        format: ParagraphFormat::default(),
                        style: Style::default(),
                        page_break_before: false,
                    });
                    let mut run = generated
                        .child_ns("r", W)
                        .ok_or("doc の文字区間がありません")?
                        .clone();
                    if inherited {
                        let props = run.child_ns_mut("rPr", W).ok_or(INVALID)?;
                        props.remove_ns("color", W);
                        props.remove_ns("sz", W);
                        if let Some(index) = properties.style.map(usize::from)
                            && styles.is_some_and(|styles| styles.is_character_style(index))
                        {
                            props.push(props.new_child("rStyle").with(
                                "w:val",
                                &super::doc_paragraph_grid::ParagraphProperties::style_id(index),
                            ));
                        }
                    }
                    properties.apply(&mut run)?;
                    fonts.apply(&mut run, properties.fonts, properties.font_hint, !inherited);
                    replacement.push(run);
                }
            }
            if !replacement.is_empty() {
                if empty_mark {
                    let mark = replacement[0].child_ns("rPr", W).ok_or(INVALID)?.clone();
                    if paragraph.child_ns("pPr", W).is_none() {
                        paragraph
                            .children
                            .insert(0, Node::Element(paragraph.new_child("pPr")));
                    }
                    let properties = paragraph.child_ns_mut("pPr", W).ok_or(INVALID)?;
                    properties.remove_ns("rPr", W);
                    properties.push(mark);
                    docx::order_paragraph_properties(properties);
                }
                paragraph.remove_ns("r", W);
                for run in replacement {
                    paragraph.push(run);
                }
            }
        }
        // Consume trailing field markers after a visible final paragraph mark.
        if visible.next().is_some() {
            return Err("doc の段落位置が不正です".into());
        }
        fields.finish()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_mapping_ignores_hidden_field_text_and_paragraph_marks() {
        let source = "甲\u{13}hidden\r\u{14}乙\u{15}丙\r丁\r";
        let units: Vec<_> = source.encode_utf16().collect();
        let start = source.split('乙').next().unwrap().encode_utf16().count();
        let mut doc = Document::new(Kind::Document);
        doc.content = Content::Text(doc_paragraphs(&units, true).unwrap());
        let package = docx::write(&doc).unwrap();
        let mut root = package.get("word/document.xml").unwrap();
        let body = root.child_ns_mut("body", W).unwrap();
        apply(
            body,
            &units,
            [(0..units.len(), 2)],
            &[
                (
                    1..start,
                    RunProperties {
                        snap: Some(true),
                        ..RunProperties::default()
                    },
                ),
                (
                    start..start + 1,
                    RunProperties {
                        snap: Some(false),
                        ..RunProperties::default()
                    },
                ),
            ],
            &FontTable::default(),
            None,
        )
        .unwrap();
        let paragraphs: Vec<_> = body.elements().filter(|p| p.local() == "p").collect();
        assert_eq!(docx::paragraph_text(paragraphs[0]), "甲乙丙");
        assert_eq!(docx::paragraph_text(paragraphs[1]), "丁");
        let formatted: Vec<_> = paragraphs[0]
            .elements()
            .filter_map(|run| {
                let snap = run.child_ns("rPr", W)?.child_ns("snapToGrid", W)?;
                Some((docx::paragraph_text(run), snap.attr("w:val")))
            })
            .collect();
        assert_eq!(formatted, [("乙".into(), Some("0"))]);
    }

    fn legacy_fixture() -> (Vec<u8>, Vec<u8>) {
        let mut word = vec![0; 1536];
        word[..2].copy_from_slice(&0xa5ec_u16.to_le_bytes());
        word[34..36].copy_from_slice(&22_u16.to_le_bytes());
        word[48..52].copy_from_slice(&5_u32.to_le_bytes());
        word[124..126].copy_from_slice(&34_u16.to_le_bytes());
        for (index, unit) in "甲🦀乙\r".encode_utf16().enumerate() {
            word[512 + index * 2..514 + index * 2].copy_from_slice(&unit.to_le_bytes());
        }
        let mut plc: Vec<u8> = [0_u32, 2, 5]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for offset in [512_u32, 516] {
            plc.extend([0, 0]);
            plc.extend(offset.to_le_bytes());
            plc.extend([0, 0]);
        }
        let mut table = vec![2];
        table.extend((plc.len() as u32).to_le_bytes());
        table.extend(plc);
        word[394..398].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[222..226].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[226..230].copy_from_slice(&12_u32.to_le_bytes());
        table.extend([512_u32, 522, 2].into_iter().flat_map(u32::to_le_bytes));
        let page = &mut word[1024..];
        for (index, fc) in [512_u32, 514, 518, 522].into_iter().enumerate() {
            page[index * 4..index * 4 + 4].copy_from_slice(&fc.to_le_bytes());
        }
        page[17] = 250;
        page[500..507].copy_from_slice(&[6, 0x35, 0x08, 1, 0x68, 0x08, 0]);
        page[511] = 3;
        (word, table)
    }

    #[test]
    fn legacy_character_style_chain_is_retained_with_direct_override() {
        let (mut word, mut table) = legacy_fixture();
        word[512..514].copy_from_slice(&65_u16.to_le_bytes());
        let mut fonts = vec![2, 0, 0, 0];
        for name in ["Arial", "游明朝"] {
            let mut ffn = vec![0; 39];
            ffn.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            fonts.push(ffn.len() as u8);
            fonts.extend(ffn);
        }
        word[246..250].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[250..254].copy_from_slice(&(fonts.len() as u32).to_le_bytes());
        table.extend(fonts);
        let mut sheet = vec![0; 20 + 30];
        sheet[..2].copy_from_slice(&18_u16.to_le_bytes());
        sheet[2..4].copy_from_slice(&17_u16.to_le_bytes());
        sheet[4..6].copy_from_slice(&10_u16.to_le_bytes());
        for (parent, name, records) in [
            (
                0xfff_u16,
                "Emphasis Base",
                &[
                    0x35, 0x08, 1, 0x43, 0x4a, 34, 0, 0x4f, 0x4a, 0, 0, 0x50, 0x4a, 1, 0, 0x51,
                    0x4a, 0, 0,
                ][..],
            ),
            (15, "強調", &[0x70, 0x68, 155, 25, 70, 0][..]),
        ] {
            let mut style = vec![0; 10];
            style[..2].copy_from_slice(&0xffe_u16.to_le_bytes());
            style[2..4].copy_from_slice(&((parent << 4) | 2).to_le_bytes());
            style[4..6].copy_from_slice(&1_u16.to_le_bytes());
            let name: Vec<_> = name.encode_utf16().collect();
            style.extend((name.len() as u16).to_le_bytes());
            style.extend(name.into_iter().chain([0]).flat_map(u16::to_le_bytes));
            style.extend((records.len() as u16).to_le_bytes());
            style.extend(records);
            style.resize(style.len().next_multiple_of(2), 0);
            let length = (style.len() as u16).to_le_bytes();
            style[6..8].copy_from_slice(&length);
            sheet.extend(length);
            sheet.extend(style);
        }
        word[134..138].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[138..142].copy_from_slice(&(sheet.len() as u32).to_le_bytes());
        table.extend(sheet);
        let page = &mut word[1024..];
        page[..4].copy_from_slice(&512_u32.to_le_bytes());
        page[4..8].copy_from_slice(&522_u32.to_le_bytes());
        page[8] = 240;
        page[511] = 1;
        page[480..488].copy_from_slice(&[7, 0x30, 0x4a, 16, 0, 0x35, 0x08, 0]);
        let doc = read_doc_streams(&word, &table, &[]).unwrap();
        let package = docx::write(&doc).unwrap();
        let styles = package.get("word/styles.xml").unwrap();
        let style = styles
            .elements()
            .find(|style| style.attr("w:styleId") == Some("LegacyDocStyle16"))
            .unwrap();
        assert_eq!(style.attr("w:type"), Some("character"));
        assert_eq!(style.child("name").unwrap().attr("w:val"), Some("強調"));
        assert_eq!(
            style.child("basedOn").unwrap().attr("w:val"),
            Some("LegacyDocStyle15")
        );
        let root = package.get("word/document.xml").unwrap();
        let run = root
            .child("body")
            .unwrap()
            .child("p")
            .unwrap()
            .child("r")
            .unwrap();
        let props = run.child("rPr").unwrap();
        assert_eq!(
            props.child("rStyle").unwrap().attr("w:val"),
            Some("LegacyDocStyle16")
        );
        assert!(props.child("color").is_none());
        assert!(props.child("rFonts").is_none());
        assert_eq!(docx::paragraph_text(run), "A🦀乙");
        let doc = docx::read(package).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let spans = super::super::super::word_runs::read(&doc, paragraphs).unwrap();
        let effective = &spans[0][0].style;
        assert_eq!(effective.color, [155, 25, 70]);
        assert_eq!(effective.size, 17.);
        assert!(!effective.bold);
        assert_eq!(spans[0][0].range, 0.."A🦀".len());
        assert_eq!(spans[0][0].style.font, "Arial");
        assert_eq!(spans[0][1].range, "A🦀".len().."A🦀乙".len());
        assert_eq!(spans[0][1].style.font, "游明朝");
    }

    #[test]
    fn legacy_piece_character_options_override_chpx_without_splitting_emoji() {
        let (mut word, mut table) = legacy_fixture();
        word[1024 + 16] = 250;
        let length = u32at(&word, 394).unwrap() as usize;
        let mut clx = table[..length].to_vec();
        clx[23..25].copy_from_slice(&0x00aa_u16.to_le_bytes());
        clx[31..33].copy_from_slice(&1_u16.to_le_bytes());
        let group = [0x36, 0x08, 1, 0x70, 0x68, 12, 65, 190, 0];
        let mut with_group = vec![1];
        with_group.extend((group.len() as u16).to_le_bytes());
        with_group.extend(group);
        with_group.extend(clx);
        word[390..394].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[394..398].copy_from_slice(&(with_group.len() as u32).to_le_bytes());
        table.extend(with_group);
        let doc = read_doc_streams(&word, &table, &[]).unwrap();
        assert_eq!(doc.text(), "甲🦀乙");
        let root = super::super::super::word_document(&doc).unwrap().unwrap();
        let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
        let runs: Vec<_> = paragraph
            .elements()
            .filter(|run| run.local() == "r")
            .collect();
        assert_eq!(docx::paragraph_text(runs[0]), "甲🦀");
        assert_eq!(RunProperties::from_xml(runs[0]).bold, Some(false));
        assert_eq!(docx::paragraph_text(runs[1]), "乙");
        assert_eq!(RunProperties::from_xml(runs[1]).italic, Some(true));
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(draw,
            crate::layout::Draw::Glyph(g) if g.unicode == "乙" && g.color == [12, 65, 190])));
        use std::io::Write;
        let path =
            std::env::temp_dir().join(format!("wxele-piece-character-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        for (name, bytes) in [("/WordDocument", &word), ("/0Table", &table)] {
            file.create_stream(name).unwrap().write_all(bytes).unwrap();
        }
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            super::super::super::word_selection::edit(&mut doc, 0.."甲".len(), |style| {
                style.bold = true;
            })?;
            super::super::super::word_selection::edit(
                &mut doc,
                "甲🦀".len().."甲🦀乙".len(),
                |style| {
                    style.italic = false;
                    style.color = [150, 40, 25];
                },
            )?;
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            assert_eq!(reopened.text(), "甲🦀乙");
            let root = super::super::super::word_document(&reopened)?.unwrap();
            let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
            let run = |text| {
                paragraph
                    .elements()
                    .find(|run| docx::paragraph_text(run) == text)
                    .unwrap()
            };
            assert_eq!(RunProperties::from_xml(run("甲")).bold, Some(true));
            assert_eq!(RunProperties::from_xml(run("🦀")).bold, Some(false));
            assert_eq!(RunProperties::from_xml(run("乙")).italic, Some(false));
            assert_eq!(
                RunProperties::from_xml(run("乙")).color,
                Some([150, 40, 25])
            );
            let saved_word = stream(&path, "/WordDocument")?;
            let saved_table = stream(&path, "/0Table")?;
            let saved = doc_piece_table(&saved_word, &saved_table, 124)?;
            assert_eq!(saved.groups[0], group);
            assert_eq!(saved.count, 5);
            let boundaries = (0..=saved.count)
                .map(|index| u32at(saved.plc, index * 4))
                .collect::<Result<Vec<_>>>()?;
            assert_eq!(boundaries, [0, 1, 2, 3, 4, 5]);
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn legacy_font_table_preserves_script_specific_names_in_a_mixed_run() {
        let (mut word, mut table) = legacy_fixture();
        word[512..514].copy_from_slice(&65_u16.to_le_bytes());
        let mut fonts = vec![2, 0, 0, 0];
        for name in ["Arial", "游明朝"] {
            let mut ffn = vec![0; 39];
            ffn.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            fonts.push(ffn.len() as u8);
            fonts.extend(ffn);
        }
        word[246..250].copy_from_slice(&(table.len() as u32).to_le_bytes());
        word[250..254].copy_from_slice(&(fonts.len() as u32).to_le_bytes());
        table.extend(fonts);
        let page = &mut word[1024..];
        page[..4].copy_from_slice(&512_u32.to_le_bytes());
        page[4..8].copy_from_slice(&522_u32.to_le_bytes());
        page[8] = 240;
        page[480..493].copy_from_slice(&[12, 0x4f, 0x4a, 0, 0, 0x50, 0x4a, 1, 0, 0x51, 0x4a, 0, 0]);
        page[511] = 1;

        let legacy = read_doc_streams(&word, &table, &[]).unwrap();
        let doc = docx::read(docx::write(&legacy).unwrap()).unwrap();
        assert_eq!(doc.text(), "A🦀乙");
        let root = super::super::super::word_document(&doc).unwrap().unwrap();
        let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
        for run in paragraph.elements().filter(|run| run.local() == "r") {
            let fonts = run
                .child_ns("rPr", W)
                .unwrap()
                .child_ns("rFonts", W)
                .unwrap();
            assert_eq!(fonts.attr("w:ascii"), Some("Arial"));
            assert_eq!(fonts.attr("w:eastAsia"), Some("游明朝"));
        }
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let spans = super::super::super::word_runs::read(&doc, paragraphs).unwrap();
        assert_eq!(spans[0][0].style.font, "Arial");
        assert_eq!(spans[0].last().unwrap().style.font, "游明朝");

        use std::io::Write;
        let path = std::env::temp_dir().join(format!("wxele-doc-fonts-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        for (name, bytes) in [("/WordDocument", &word), ("/0Table", &table)] {
            file.create_stream(name).unwrap().write_all(bytes).unwrap();
        }
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut edited = super::super::super::open(&path)?;
            let range = "A🦀".len().."A🦀乙".len();
            super::super::super::word_selection::edit(&mut edited, range.clone(), |style| {
                style.font = "Arial".into();
            })?;
            super::super::super::save(&mut edited, &path)?;
            let mut reopened = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &reopened.content else {
                panic!()
            };
            let spans = super::super::super::word_runs::read(&reopened, paragraphs)?;
            assert_eq!(spans[0].last().unwrap().style.font, "Arial");
            let root = super::super::super::word_document(&reopened)?.unwrap();
            let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
            let first = paragraph.child_ns("r", W).unwrap();
            assert_eq!(
                first
                    .child_ns("rPr", W)
                    .unwrap()
                    .child_ns("rFonts", W)
                    .unwrap()
                    .attr("w:eastAsia"),
                Some("游明朝")
            );
            let mut system = fontdb::Database::new();
            system.load_system_fonts();
            if let Some(name) = system
                .faces()
                .flat_map(|face| &face.families)
                .map(|(name, _)| name)
                .find(|name| {
                    name.is_ascii()
                        && !matches!(name.as_str(), "Arial" | "游明朝")
                        && system
                            .query(&fontdb::Query {
                                families: &[fontdb::Family::Name(name)],
                                ..Default::default()
                            })
                            .is_some()
                })
            {
                super::super::super::word_selection::edit(&mut reopened, range.clone(), |style| {
                    style.font = name.clone();
                })?;
                super::super::super::save(&mut reopened, &path)?;
                reopened = super::super::super::open(&path)?;
                let Content::Text(paragraphs) = &reopened.content else {
                    panic!()
                };
                let spans = super::super::super::word_runs::read(&reopened, paragraphs)?;
                assert_eq!(spans[0].last().unwrap().style.font, *name);
                let saved_word = stream(&path, "/WordDocument")?;
                let saved_table = stream(&path, "/0Table")?;
                let fonts = FontTable::read(&saved_word, &saved_table, 126)?;
                assert_eq!(fonts.names, ["Arial", "游明朝", name]);
                let before_offset = u32at(&word, 246)? as usize;
                let before_size = u32at(&word, 250)? as usize;
                let after_offset = u32at(&saved_word, 246)? as usize;
                assert_eq!(
                    &saved_table[after_offset + 4..after_offset + before_size],
                    &table[before_offset + 4..before_offset + before_size],
                );
            }
            let original = std::fs::read(&path).unwrap();
            super::super::super::word_selection::edit(&mut reopened, range, |style| {
                style.font = "Unavailable DOC font".into();
            })?;
            assert!(super::super::super::save(&mut reopened, &path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), original);
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn legacy_direct_character_format_reaches_docx_and_print() {
        let (mut word, table) = legacy_fixture();
        let page = &mut word[1024..];
        page[16] = 240;
        page[17] = 0;
        let properties = [
            0x35, 0x08, 1, 0x36, 0x08, 1, 0x37, 0x08, 1, 0x3e, 0x2a, 3, 0x43, 0x4a, 36, 0, 0x42,
            0x2a, 2, 0x70, 0x68, 192, 32, 64, 0,
        ];
        page[480] = properties.len() as u8;
        page[481..481 + properties.len()].copy_from_slice(&properties);
        let legacy = read_doc_streams(&word, &table, &[]).unwrap();
        let package = docx::write(&legacy).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
        let first = paragraph.child_ns("r", W).unwrap();
        assert_eq!(docx::paragraph_text(first), "甲");
        let props = first.child_ns("rPr", W).unwrap();
        for tag in ["b", "i", "strike"] {
            assert_eq!(props.child_ns(tag, W).unwrap().attr("w:val"), Some("1"));
        }
        assert_eq!(
            props.child_ns("u", W).unwrap().attr("w:val"),
            Some("double")
        );
        assert_eq!(props.child_ns("sz", W).unwrap().attr("w:val"), Some("36"));
        assert_eq!(
            props.child_ns("color", W).unwrap().attr("w:val"),
            Some("C02040")
        );
        let doc = docx::read(package).unwrap();
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let glyph = |name| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(g) if g.unicode == name => Some(g),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(glyph("甲").color, [192, 32, 64]);
        assert!(glyph("甲").weight.0 >= 600);
        assert_ne!(glyph("乙").color, [192, 32, 64]);
        assert!(glyph("乙").weight.0 < 600);
    }

    #[test]
    fn legacy_script_and_decoration_records_reach_print() {
        let (mut word, table) = legacy_fixture();
        let page = &mut word[1024..];
        page[16] = 225;
        page[17] = 0;
        let properties = [
            0x53, 0x2a, 1, 0x48, 0x2a, 1, 0x45, 0x48, 4, 0, 0x0c, 0x2a, 7, 0x3e, 0x2a, 0x0b, 0x77,
            0x68, 0, 128, 0, 0, 0x40, 0x88, 60, 0,
        ];
        page[450] = properties.len() as u8;
        page[451..451 + properties.len()].copy_from_slice(&properties);
        let legacy = read_doc_streams(&word, &table, &[]).unwrap();
        let doc = docx::read(docx::write(&legacy).unwrap()).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let spans = super::super::super::word_runs::read(&doc, paragraphs).unwrap();
        assert_eq!(spans[0][0].range, 0.."甲".len());
        assert!(spans[0][0].double_strike);
        assert!(spans[0][0].baseline_shift > 5.);
        assert_eq!(spans[0][0].highlight, Some([255, 255, 0, 255]));
        assert_eq!(spans[0][0].style.underline, "wave");
        assert_eq!(spans[0][0].underline_color, Some([0, 128, 0]));
        assert_eq!(spans[0][0].style.drawing_letter_spacing, 3.);
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let draws = &pages[0].draws;
        let baseline = |text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(g) if g.unicode == text => Some(g.y),
                    _ => None,
                })
                .unwrap()
        };
        assert!(baseline("甲") < baseline("乙"));
        let mut default_spacing = word.clone();
        let operand = 1024 + 451 + properties.len() - 2;
        default_spacing[operand..operand + 2].fill(0);
        let plain = read_doc_streams(&default_spacing, &table, &[]).unwrap();
        let plain_pages =
            crate::layout::pages(&plain, &mut crate::layout::TextEngine::default()).unwrap();
        let following_x = |draws: &[crate::layout::Draw]| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) if glyph.unicode == "乙" => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        assert!(following_x(draws) - following_x(&plain_pages[0].draws) > 2.5);
        assert!(draws.iter().any(|draw| matches!(
            draw,
            crate::layout::Draw::Path {
                stroke: Some(stroke),
                ..
            } if stroke.color == [0, 128, 0, 255]
        )));
        use std::io::Write;
        let path =
            std::env::temp_dir().join(format!("wxele-doc-effects-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        for (name, bytes) in [("/WordDocument", &word), ("/0Table", &table)] {
            file.create_stream(name).unwrap().write_all(bytes).unwrap();
        }
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            use super::super::super::word_headers::Format;
            let mut doc = super::super::super::open(&path)?;
            super::super::super::word_selection::edit_run_formats(
                &mut doc,
                0.."甲".len(),
                vec![
                    Format::Script("subscript"),
                    Format::Position(-4),
                    Format::CharacterSpacing(-20),
                    Format::Highlight("none"),
                    Format::UnderlineStyle("dashLong".into()),
                    Format::UnderlineColor([150, 20, 40]),
                    Format::DoubleStrike(false),
                ],
            )?;
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            let Content::Text(paragraphs) = &reopened.content else {
                panic!()
            };
            let spans = super::super::super::word_runs::read(&reopened, paragraphs)?;
            assert!(spans[0][0].baseline_shift < -4.);
            assert!(!spans[0][0].double_strike);
            assert_eq!(spans[0][0].highlight, None);
            assert_eq!(spans[0][0].style.underline, "dashLong");
            assert_eq!(spans[0][0].underline_color, Some([150, 20, 40]));
            assert_eq!(spans[0][0].style.drawing_letter_spacing, -1.);
            assert_eq!(spans[0].last().unwrap().style.drawing_letter_spacing, 0.);
            assert_eq!(spans[0].last().unwrap().baseline_shift, 0.);
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn legacy_grid_creates_missing_character_table() {
        use std::io::Write;
        let (mut word, table) = legacy_fixture();
        word[222..230].fill(0);
        let path = std::env::temp_dir().join(format!("wxele-no-chpx-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        file.create_stream("/WordDocument")
            .unwrap()
            .write_all(&word)
            .unwrap();
        file.create_stream("/0Table")
            .unwrap()
            .write_all(&table)
            .unwrap();
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            let selection = "甲".len().."甲🦀".len();
            super::super::super::word_selection::edit_character_grid(&mut doc, selection, false)?;
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            assert_eq!(reopened.text(), "甲🦀乙");
            let saved_word = super::super::stream(&path, "/WordDocument")?;
            let saved_table = super::super::stream(&path, "/0Table")?;
            let grid = Runs::read(&saved_word, &saved_table, 126)?;
            assert_eq!(
                grid.0,
                [(
                    514..518,
                    RunProperties {
                        snap: Some(false),
                        ..RunProperties::default()
                    }
                )]
            );
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }

    #[test]
    fn legacy_chpx_grid_keeps_a_surrogate_pair_across_pieces() {
        let (word, table) = legacy_fixture();
        let doc = super::super::read_doc_streams(&word, &table, &[]).unwrap();
        assert_eq!(doc.text(), "甲🦀乙");
        let root = doc.package.unwrap().get("word/document.xml").unwrap();
        let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
        let runs: Vec<_> = paragraph
            .elements()
            .filter(|run| run.local() == "r")
            .map(|run| {
                (
                    docx::paragraph_text(run),
                    run.child_ns("rPr", W)
                        .and_then(|props| props.child_ns("snapToGrid", W))
                        .and_then(|snap| snap.attr("w:val")),
                )
            })
            .collect();
        assert_eq!(
            runs,
            [
                ("甲".into(), None),
                ("🦀".into(), Some("0")),
                ("乙".into(), None)
            ]
        );
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("wxele-chpx-{}.doc", std::process::id()));
        let mut file = cfb::create(&path).unwrap();
        file.create_stream("/WordDocument")
            .unwrap()
            .write_all(&word)
            .unwrap();
        file.create_stream("/0Table")
            .unwrap()
            .write_all(&table)
            .unwrap();
        file.flush().unwrap();
        drop(file);
        let result = (|| {
            let mut doc = super::super::super::open(&path)?;
            super::super::super::word_selection::edit_character_grid(
                &mut doc,
                0.."甲".len(),
                true,
            )?;
            super::super::super::save(&mut doc, &path)?;
            let reopened = super::super::super::open(&path)?;
            let root = super::super::super::word_document(&reopened)?.unwrap();
            let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
            let flags: Vec<_> = paragraph
                .elements()
                .filter_map(|run| {
                    let flag = run.child_ns("rPr", W)?.child_ns("snapToGrid", W)?;
                    Some((docx::paragraph_text(run), flag.attr("w:val")))
                })
                .collect();
            assert_eq!(flags, [("甲".into(), Some("1")), ("🦀".into(), Some("0"))]);
            assert_eq!(reopened.text(), "甲🦀乙");
            let saved_word = super::super::stream(&path, "/WordDocument")?;
            let saved_table = super::super::stream(&path, "/0Table")?;
            let size = u32at(&saved_word, 226)? as usize;
            let offset = u32at(&saved_word, 222)? as usize;
            let plc = page_table(&saved_table, offset, size)?;
            let page = u32at(plc, 8)?;
            assert_eq!(u32at(&saved_word, 36)? as usize, saved_word.len());
            let crab = page_runs(&saved_word, page)?
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .find(|(range, _)| range.start == 514)
                .unwrap();
            assert_eq!(crab.1, [0x35, 0x08, 1, 0x68, 0x08, 0]);
            let mut edited = super::super::super::open(&path)?;
            super::super::super::word_selection::edit(
                &mut edited,
                "甲🦀".len().."甲🦀乙".len(),
                |style| {
                    style.bold = true;
                    style.italic = true;
                    style.strike = true;
                    style.underline = "double".into();
                    style.color = [20, 60, 180];
                    style.size = 18.;
                },
            )?;
            super::super::super::save(&mut edited, &path)?;
            let reopened = super::super::super::open(&path)?;
            let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default())?;
            let glyph = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(g) if g.unicode == "乙" => Some(g),
                    _ => None,
                })
                .unwrap();
            assert_eq!(glyph.color, [20, 60, 180]);
            assert!(glyph.weight.0 >= 600);
            let root = super::super::super::word_document(&reopened)?.unwrap();
            let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
            let run = paragraph
                .elements()
                .find(|run| docx::paragraph_text(run) == "乙")
                .unwrap();
            let props = RunProperties::from_xml(run);
            assert_eq!(props.italic, Some(true));
            assert_eq!(props.strike, Some(true));
            assert_eq!(props.underline, Some("double"));
            assert_eq!(props.size, Some(36));
            Ok::<_, String>(())
        })();
        std::fs::remove_file(path).unwrap();
        result.unwrap();
    }
}
