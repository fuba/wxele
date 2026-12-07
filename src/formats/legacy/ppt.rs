use super::*;
use crate::{
    model::{LegacySlideEmphasis, PrintSettings, SlidePrintColor},
    slides::{Handout, SlideSize},
};
use std::collections::{HashMap, HashSet};

mod background;
mod drawing;

const DOCUMENT: u16 = 1000;
const DOCUMENT_ATOM: u16 = 1001;
const DOCUMENT_TEXT_INFO: u16 = 0x03f2;
const FONT_COLLECTION: u16 = 0x07d5;
const FONT_ENTITY: u16 = 0x0fb7;
const DOCUMENT_RIGHT_TO_LEFT: usize = 38;
const DOCUMENT_FIRST_SLIDE_NUMBER: std::ops::Range<usize> = 32..34;
const END_DOCUMENT: u16 = 1002;
const ROUND_TRIP_TABLE_STYLES: u16 = 0x0428;
const PRINT_OPTIONS: u16 = 0x1770;
const PRINT_PAPER_MAX_BYTES: usize = 4096;
const PRINT_PAPER_STREAM: &str = "/Wxele.PrintPaper";
const PRINT_PAPER_SIGNATURE: &[u8] = b"WXPP\x01";
const HANDOUT_ORDER_STREAM: &str = "/Wxele.HandoutOrder";
const VERTICAL_HANDOUT_ORDER: &[u8] = b"WXHO\x01\x01";
const PRINT_COLORS: [SlidePrintColor; 3] = [
    SlidePrintColor::BlackWhite,
    SlidePrintColor::Grayscale,
    SlidePrintColor::Color,
];
const SLIDE: u16 = 1006;
const SLIDE_ATOM: u16 = 1007;
const NOTES: u16 = 1008;
const NOTES_ATOM: u16 = 1009;
const SLIDE_PERSIST: u16 = 1011;
const MAIN_MASTER: u16 = 1016;
const SLIDE_SHOW_INFO: u16 = 1017;
const DRAWING: u16 = 1036;
const OUTLINE_TEXT_REF: u16 = 3998;
const TEXT_HEADER: u16 = 3999;
const TEXT_CHARS: u16 = 4000;
const TEXT_BYTES: u16 = 4008;
const SLIDE_LIST: u16 = 4080;
const NAMED_SHOWS: u16 = 0x0410;
const NAMED_SHOW: u16 = 0x0411;
const NAMED_SHOW_SLIDES: u16 = 0x0412;
const SLIDE_SHOW_DOC_INFO: u16 = 0x0401;
const C_STRING: u16 = 0x0fba;
const USER_EDIT: u16 = 4085;
const CURRENT_USER: u16 = 4086;
const PERSIST_DIRECTORY: u16 = 6002;
const CLIENT_TEXTBOX: u16 = 0xf00d;

// PrintWhatEnum values are not ordered by slides per page.
const PRINT_MODES: [Option<Handout>; 10] = {
    use Handout::*;
    [
        Some(Single),
        None, // Animation builds.
        Some(Two),
        Some(ThreeWithNotes),
        Some(Six),
        Some(SpeakerNotes),
        Some(Outline),
        Some(Four),
        Some(Nine),
        Some(OnePerPage),
    ]
};

fn print_option_bytes(record: Record<'_>) -> Result<[u8; 5]> {
    if record.options != 0 {
        return Err("ppt の印刷設定レコードのヘッダーが不正です".into());
    }
    record
        .data
        .try_into()
        .map_err(|_| "ppt の印刷設定レコードの長さが不正です".into())
}

#[derive(Clone, Copy)]
struct Record<'a> {
    options: u16,
    kind: u16,
    data: &'a [u8],
}

impl<'a> Record<'a> {
    fn take(bytes: &mut &'a [u8]) -> Result<Self> {
        let options = u16at(bytes, 0)?;
        let kind = u16at(bytes, 2)?;
        let size = u32at(bytes, 4)? as usize;
        let (data, remaining) = bytes[8..]
            .split_at_checked(size)
            .ok_or("ppt レコードが切れています")?;
        *bytes = remaining;
        Ok(Self {
            options,
            kind,
            data,
        })
    }

    fn at(bytes: &'a [u8], offset: usize, kind: u16) -> Result<Self> {
        let mut tail = bytes.get(offset..).ok_or("ppt のレコード位置が不正です")?;
        let record = Self::take(&mut tail)?;
        if record.kind != kind {
            return Err("ppt の参照先のレコード種別が不正です".into());
        }
        Ok(record)
    }

    fn container(self) -> bool {
        self.options & 0xf == 0xf
    }
}

fn current_document(bytes: &[u8], current_user: &[u8]) -> Result<(u32, HashMap<u32, usize>)> {
    let user = Record::at(current_user, 0, CURRENT_USER)?.data;
    match u32at(user, 4)? {
        0xe391_c05f => {}
        0xf3d1_c4df => return Err("暗号化された ppt は開けません".into()),
        _ => return Err("ppt の Current User が不正です".into()),
    }
    let mut offset = u32at(user, 8)? as usize;
    let latest = Record::at(bytes, offset, USER_EDIT)?;
    let document_id = u32at(latest.data, 16)?;
    let mut directory = HashMap::new();
    loop {
        let edit = Record::at(bytes, offset, USER_EDIT)?.data;
        let previous = u32at(edit, 8)? as usize;
        let directory_offset = u32at(edit, 12)? as usize;
        if directory_offset >= offset || (previous != 0 && previous >= directory_offset) {
            return Err("ppt の編集履歴の参照順序が不正です".into());
        }
        let mut entries = Record::at(bytes, directory_offset, PERSIST_DIRECTORY)?.data;
        while !entries.is_empty() {
            let entry = u32at(entries, 0)?;
            let start = entry & 0xfffff;
            let count = entry >> 20;
            if start == 0 || count == 0 || start + count > 0x100000 {
                return Err("ppt の永続 ID の範囲が不正です".into());
            }
            entries = &entries[4..];
            for id in start..start + count {
                let target = u32at(entries, 0)? as usize;
                if target >= directory_offset {
                    return Err("ppt の永続レコード位置が不正です".into());
                }
                directory.entry(id).or_insert(target);
                entries = &entries[4..];
            }
        }
        if previous == 0 {
            return Ok((document_id, directory));
        }
        offset = previous;
    }
}

#[derive(Default)]
struct TextBodies {
    bodies: Vec<(u32, String)>,
    pending_text: bool,
    style_target: Option<usize>,
    hidden: HashSet<usize>,
    outline_refs: [HashSet<usize>; 2],
    direct_properties: HashMap<usize, TextProperties>,
    outline_properties: HashMap<usize, TextProperties>,
    paragraph_formats: HashMap<usize, Vec<(u8, write::BulletProperties)>>,
    emphasis: HashMap<usize, write::EmphasisRanges>,
}

#[derive(Clone, Copy, Default)]
struct TextProperties {
    flow: u8,
    rotation: i32,
    insets: [Option<i32>; 4],
    anchor: Option<[i32; 4]>,
    alignment: u8,
    no_wrap: bool,
    font_scale: Option<u32>,
    placeholder: bool,
}

impl TextBodies {
    fn visible(&self) -> impl Iterator<Item = (usize, &(u32, String))> + Clone {
        self.bodies
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.hidden.contains(index))
    }

    fn add(&mut self, record: Record<'_>) -> Result<()> {
        match record.kind {
            TEXT_HEADER => {
                self.bodies.push((u32at(record.data, 0)?, String::new()));
                self.pending_text = true;
                self.style_target = None;
            }
            TEXT_CHARS | TEXT_BYTES => {
                if std::mem::take(&mut self.pending_text) {
                    let value = if record.kind == TEXT_CHARS {
                        if !record.data.len().is_multiple_of(2) {
                            return Err("ppt の UTF-16 文字列が切れています".into());
                        }
                        utf16(record.data)
                    } else {
                        record.data.iter().copied().map(char::from).collect()
                    };
                    self.bodies.last_mut().unwrap().1 = value.replace(['\r', '\u{b}'], "\n");
                    self.style_target = Some(self.bodies.len() - 1);
                }
            }
            write::STYLE_TEXT_PROP => {
                if let Some(index) = self.style_target.take() {
                    let text = &self.bodies[index].1;
                    if let Some(paragraphs) = write::outline_paragraphs(record.data, text)
                        && paragraphs
                            .iter()
                            .any(|(level, bullet)| *level != 0 || bullet.is_specified())
                    {
                        self.paragraph_formats.insert(index, paragraphs);
                    }
                    if let Some(ranges) = write::outline_emphasis(record.data, text)
                        && (!ranges.sizes.is_empty()
                            || !ranges.colors.is_empty()
                            || !ranges.baselines.is_empty()
                            || ranges.typefaces.iter().any(|ranges| !ranges.is_empty())
                            || ranges.flags.iter().any(|ranges| !ranges.is_empty()))
                    {
                        self.emphasis.insert(index, ranges);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn resolve_character_property<T: Copy + PartialEq>(
        &self,
        index: usize,
        text: &str,
        direct: &[(std::ops::Range<usize>, T)],
        inherited: [Option<T>; 5],
        selected: impl Fn(T) -> bool,
    ) -> Vec<(std::ops::Range<usize>, T)> {
        let mut result: Vec<(std::ops::Range<usize>, T)> = Vec::new();
        if direct.is_empty() && !inherited.into_iter().flatten().any(&selected) {
            return result;
        }
        let mut direct = direct.iter().peekable();
        let paragraphs = self.paragraph_formats.get(&index);
        let mut offset = 0;
        for (line, value) in text.split_inclusive('\n').enumerate() {
            let level = paragraphs
                .and_then(|paragraphs| paragraphs.get(line))
                .map_or(0, |(level, _)| usize::from(*level));
            let inherited = inherited[level];
            for (byte, ch) in value.char_indices() {
                let start = offset + byte;
                while direct.peek().is_some_and(|(range, _)| range.end <= start) {
                    direct.next();
                }
                let value = direct
                    .peek()
                    .filter(|(range, _)| range.contains(&start))
                    .map(|(_, value)| *value)
                    .or(inherited);
                if let Some(style) = value.filter(|value| selected(*value)) {
                    let end = start + ch.len_utf8();
                    if let Some((last, _)) = result
                        .last_mut()
                        .filter(|(last, prior)| last.end == start && *prior == style)
                    {
                        last.end = end;
                    } else {
                        result.push((start..end, style));
                    }
                }
            }
            offset += value.len();
        }
        result
    }
}

fn drawing_text(
    mut bytes: &[u8],
    depth: usize,
    hidden: bool,
    (properties, transform): (TextProperties, drawing::GroupTransform),
    output: &mut TextBodies,
) -> Result<()> {
    if depth > 64 {
        return Err("ppt の図形の入れ子が深すぎます".into());
    }
    while !bytes.is_empty() {
        let record = Record::take(&mut bytes)?;
        if record.kind == CLIENT_TEXTBOX {
            let mut children = record.data;
            let first = output.bodies.len();
            output.pending_text = false;
            output.style_target = None;
            while !children.is_empty() {
                let child = Record::take(&mut children)?;
                if child.kind == OUTLINE_TEXT_REF {
                    let index = u32at(child.data, 0)? as usize;
                    output.outline_refs[usize::from(hidden)].insert(index);
                    if !hidden {
                        output.outline_properties.entry(index).or_insert(properties);
                    }
                }
                output.add(child)?;
            }
            if hidden {
                output.hidden.extend(first..output.bodies.len());
            } else {
                output
                    .direct_properties
                    .extend((first..output.bodies.len()).map(|index| (index, properties)));
            }
        } else if record.container() {
            let (properties, own_hidden) = if record.kind == 0xf004 {
                let (mut properties, hidden) = text_properties(record.data)?;
                if let Some(anchor) = properties.anchor {
                    if let Some((anchor, rotation, scales)) =
                        transform.text_anchor(anchor, properties.rotation)
                    {
                        properties.anchor = Some(anchor);
                        properties.rotation = rotation;
                        for (edge, (inset, default)) in properties
                            .insets
                            .iter_mut()
                            .zip([91_440, 45_720, 91_440, 45_720])
                            .enumerate()
                        {
                            let scale = scales[edge % 2];
                            if scale != 1. {
                                *inset =
                                    Some((f64::from(inset.unwrap_or(default)) * scale).round()
                                        as i32);
                            }
                        }
                        let scale = scales[usize::from(properties.flow == 0)];
                        if scale != 1. {
                            properties.font_scale = Some((scale * 1_000_000.).round() as u32);
                        }
                    } else {
                        properties.anchor = None;
                    }
                }
                (properties, hidden)
            } else {
                (properties, !hidden && hidden_container(record)?)
            };
            let mut contents = record.data;
            let transform = if record.kind == 0xf003 && !contents.is_empty() {
                let header = Record::take(&mut contents)?;
                if header.kind == 0xf004 {
                    drawing::group_transform(header.data)?
                        .map_or(transform, |child| transform.compose(child))
                } else {
                    transform
                }
            } else {
                transform
            };
            drawing_text(
                record.data,
                depth + 1,
                hidden || own_hidden,
                (properties, transform),
                output,
            )?;
        }
    }
    Ok(())
}

fn text_properties(mut bytes: &[u8]) -> Result<(TextProperties, bool)> {
    let mut result = TextProperties::default();
    let mut seen_anchor = false;
    let mut hidden = false;
    while !bytes.is_empty() {
        let record = Record::take(&mut bytes)?;
        hidden = drawing::shape_visibility(record).unwrap_or(hidden);
        if record.kind == 0xf011 {
            let mut children = record.data;
            while let Ok(child) = Record::take(&mut children) {
                if child.kind == 3011 && child.data.len() == 8 {
                    result.placeholder = true;
                    break;
                }
            }
        }
        if matches!(record.kind, 0xf010 | 0xf00f) && !seen_anchor {
            seen_anchor = true;
            result.anchor = (if record.kind == 0xf010 {
                drawing::bounds(record.data)
            } else {
                drawing::office_bounds(record.data)
            })
            .filter(|[_, _, width, height]| *width > 0. && *height > 0.)
            .map(|bounds| bounds.map(|value| value as i32));
        } else if matches!(record.kind, 0xf00b | 0xf121 | 0xf122) {
            for property in record
                .data
                .chunks_exact(6)
                .take(usize::from(record.options >> 4))
            {
                let id = u16at(property, 0)?;
                if id == 0x0088 {
                    result.flow = match u32at(property, 2)? {
                        // PowerPoint 97–2003 also treats the legacy HorzA value as TtoBA.
                        1 | 3 | 4 | 5 => 1,
                        2 => 2,
                        _ => 0,
                    };
                } else if id == 4 {
                    result.rotation = u32at(property, 2)? as i32;
                } else if (0x81..=0x84).contains(&id) {
                    result.insets[usize::from(id - 0x81)] = Some(u32at(property, 2)? as i32);
                } else if id == 0x85 {
                    result.no_wrap = u32at(property, 2)? == 2;
                } else if id == 0x87 {
                    result.alignment = match u32at(property, 2)? {
                        value @ 1..=5 => value as u8,
                        _ => 0,
                    };
                }
            }
        }
    }
    Ok((result, hidden))
}

#[cfg(test)]
fn test_record(kind: u16, options: u16, data: &[u8]) -> Vec<u8> {
    [
        options.to_le_bytes().as_slice(),
        &kind.to_le_bytes(),
        &(data.len() as u32).to_le_bytes(),
        data,
    ]
    .concat()
}

#[test]
fn legacy_placeholder_underlines_respect_indent_and_explicit_off() {
    let mut master = 2u16.to_le_bytes().to_vec();
    for (flags, size, baseline) in [(5u16, 24u16, 30i16), (2, 18, -25)] {
        master.extend(0u32.to_le_bytes());
        master.extend((0x002f_0000u32 | 7).to_le_bytes());
        master.extend(flags.to_le_bytes());
        master.extend(7u16.to_le_bytes());
        master.extend(9u16.to_le_bytes());
        master.extend(size.to_le_bytes());
        master.extend([0, 0, 0, 5]);
        master.extend(baseline.to_le_bytes());
    }
    let master = write::master_text_styles(&master, false).unwrap();
    let text = "前😀後\n本文";
    let mut style = Vec::new();
    for (count, level) in [(5u32, 0u16), (3, 1)] {
        style.extend(count.to_le_bytes());
        style.extend(level.to_le_bytes());
        style.extend(0u32.to_le_bytes());
    }
    for (count, mask) in [(1u32, 0u32), (2, 0x004c_0004), (5, 0)] {
        style.extend(count.to_le_bytes());
        style.extend(mask.to_le_bytes());
        if mask != 0 {
            style.extend(0u16.to_le_bytes());
            style.extend(11u16.to_le_bytes());
            style.extend([178, 12, 65, 0xfe]);
            style.extend(0i16.to_le_bytes());
        }
    }
    let mut bodies = TextBodies::default();
    let encoded: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for record in [
        test_record(TEXT_HEADER, 0, &1u32.to_le_bytes()),
        test_record(TEXT_CHARS, 0, &encoded),
        test_record(write::STYLE_TEXT_PROP, 0, &style),
    ] {
        bodies
            .add(Record::take(&mut record.as_slice()).unwrap())
            .unwrap();
    }
    bodies.outline_properties.insert(
        0,
        TextProperties {
            placeholder: true,
            ..TextProperties::default()
        },
    );
    let masters = MasterStyles::from([((9, 1), master)]);
    let mut appearance = background::Background::default();
    let mut scheme = [0; 32];
    scheme[20..23].copy_from_slice(&[21, 97, 165]);
    let record = test_record(0x07f0, 0x10, &scheme);
    appearance
        .add(Record::take(&mut record.as_slice()).unwrap())
        .unwrap();
    let mut atom = [0; 24];
    atom[12..16].copy_from_slice(&9u32.to_le_bytes());
    atom[20] = 2;
    let font_records: Vec<_> = [(7, "Arial"), (9, "ＭＳ 明朝"), (11, "Tahoma")]
        .into_iter()
        .flat_map(|(id, name)| {
            let mut data = [0; 68];
            let bytes: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            data[..bytes.len()].copy_from_slice(&bytes);
            test_record(FONT_ENTITY, id << 4, &data)
        })
        .collect();
    let fonts = document_fonts(&test_record(FONT_COLLECTION, 0xf, &font_records)).unwrap();
    let (slide, ..) = slide(
        &test_record(SLIDE_ATOM, 2, &atom),
        bodies,
        &masters,
        &HashMap::from([(9, appearance)]),
        &fonts,
    )
    .unwrap();
    assert_eq!(slide.legacy_text_underlines[1], [0..3, 7..11]);
    assert_eq!(slide.legacy_text_emphasis[1].bold, [0..11]);
    assert_eq!(slide.legacy_text_emphasis[1].italic, [11..17]);
    assert_eq!(
        slide.legacy_text_emphasis[1].typefaces,
        [
            vec![
                (0..3, "Arial".into()),
                (3..7, "Tahoma".into()),
                (7..17, "Arial".into())
            ],
            vec![(0..17, "ＭＳ 明朝".into())],
        ]
    );
    assert_eq!(
        slide.legacy_text_emphasis[1].baseline_shifts,
        [(0..3, 30_000), (7..11, 30_000), (11..17, -25_000)]
    );
    assert_eq!(
        slide.legacy_text_emphasis[1].font_sizes,
        [(0..11, 2400), (11..17, 1800)]
    );
    assert_eq!(
        slide.legacy_text_emphasis[1].text_colors,
        [
            (0..3, [21, 97, 165]),
            (3..7, [178, 12, 65]),
            (7..17, [21, 97, 165])
        ]
    );
}

#[test]
fn legacy_text_emphasis_survives_pptx_conversion_and_keeps_emoji_intact() {
    let mut text = TextBodies::default();
    for (kind, input, underlined_units) in [(0u32, "前😀後", 2u32), (1, "A字B", 1)] {
        let encoded: Vec<_> = input.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut style = Vec::new();
        style.extend((encoded.len() as u32 / 2 + 1).to_le_bytes());
        style.extend(0u16.to_le_bytes());
        style.extend(0u32.to_le_bytes());
        for (units, mask, flags) in [(1u32, 0u32, 0u16), (underlined_units, 7, 7), (2, 1, 0)] {
            style.extend(units.to_le_bytes());
            style.extend(mask.to_le_bytes());
            if mask != 0 {
                style.extend(flags.to_le_bytes());
            }
        }
        for record in [
            test_record(TEXT_HEADER, 0, &kind.to_le_bytes()),
            test_record(TEXT_CHARS, 0, &encoded),
            test_record(write::STYLE_TEXT_PROP, 0, &style),
        ] {
            text.add(Record::take(&mut record.as_slice()).unwrap())
                .unwrap();
        }
    }
    let (mut slide, ..) = slide(
        &[],
        text,
        &MasterStyles::new(),
        &HashMap::new(),
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(slide.legacy_text_underlines, [vec![3..7], vec![1..4]]);
    slide.set_title("追加😀後".into());
    let mut doc = Document::new(crate::model::Kind::Presentation);
    doc.content = Content::Slides(vec![slide]);
    let package = crate::formats::pptx::write(&doc).unwrap();
    let root = package.get("ppt/slides/wxele-slide1.xml").unwrap();
    let runs: Vec<_> = root
        .child("cSld")
        .unwrap()
        .child("spTree")
        .unwrap()
        .elements()
        .filter_map(|e| e.child("txBody"))
        .flat_map(|body| body.elements().filter(|e| e.local() == "p"))
        .flat_map(|paragraph| paragraph.elements().filter(|e| e.local() == "r"))
        .map(|run| {
            let props = run.child("rPr").unwrap();
            (
                run.child("t").unwrap().text(),
                props.attr("u"),
                props.attr("b"),
                props.attr("i"),
            )
        })
        .collect();
    assert_eq!(
        runs.iter()
            .map(|(text, ..)| text.as_str())
            .collect::<Vec<_>>(),
        ["追加", "😀", "後", "A", "字", "B"]
    );
    assert_eq!(
        runs.iter()
            .filter(|(_, underline, _, _)| underline.is_some())
            .cloned()
            .collect::<Vec<_>>(),
        [
            ("😀".into(), Some("sng"), Some("1"), Some("1")),
            ("字".into(), Some("sng"), Some("1"), Some("1")),
        ]
    );
    assert!(runs.contains(&("後".into(), None, Some("0"), None)));
    let converted = crate::formats::pptx::read(package).unwrap();
    let pages =
        crate::layout::pages(&converted, &mut crate::layout::TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .filter(|draw| matches!(draw, crate::layout::Draw::Line { .. }))
            .count()
            >= 2
    );
}

#[test]
fn outline_levels_follow_visible_legacy_text_and_utf16_offsets() {
    let mut text = TextBodies::default();
    let body = "A 日本語🦀\rA 한국어\rA Tiếng Việt";
    let encoded: Vec<_> = body.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for record in [
        test_record(TEXT_HEADER, 0, &1u32.to_le_bytes()),
        test_record(TEXT_CHARS, 0, &encoded),
        test_record(write::STYLE_TEXT_PROP, 0, &{
            let mut style = Vec::new();
            for (length, level) in [(8u32, 0u16), (6, 2), (13, 1)] {
                style.extend(length.to_le_bytes());
                style.extend(level.to_le_bytes());
                style.extend(0u32.to_le_bytes());
            }
            style
        }),
    ] {
        text.add(Record::take(&mut record.as_slice()).unwrap())
            .unwrap();
    }
    let (mut slide, ..) = slide(
        &[],
        text,
        &MasterStyles::new(),
        &HashMap::new(),
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(slide.legacy_outline_levels, [0, 2, 1]);
    slide.set_body(slide.body.replace("한국어", "한국어\n中文"));
    // The existing separator is part of the common prefix. The inserted
    // paragraph inherits the formatting of the following run at that boundary.
    assert_eq!(slide.legacy_outline_levels, [0, 2, 1, 1]);
    let mut document = Document::new(crate::model::Kind::Presentation);
    document.content = Content::Slides(vec![slide]);
    document.print.slide_handout = crate::slides::Handout::Outline;
    let pages = crate::layout::print_pages_for(
        &document,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Workbook,
    )
    .unwrap();
    let positions: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) if glyph.unicode.starts_with('A') => Some(glyph.x),
            _ => None,
        })
        .collect();
    assert_eq!(positions.len(), 3);
    assert!(positions[0] + 8. < positions[2] && positions[2] + 8. < positions[1]);
}

#[test]
fn rotated_group_preserves_text_box_in_pptx() {
    let record = test_record;
    let rectangle =
        |coords: [i32; 4]| -> Vec<u8> { coords.into_iter().flat_map(i32::to_le_bytes).collect() };
    let mut header = record(0xf009, 0, &rectangle([0, 0, 1000, 1000]));
    header.extend(record(0xf010, 0, &rectangle([800, 1600, 4600, 2800])));
    header.extend(record(0xf00b, 0x13, &[4, 0, 0, 0, 90, 0]));
    let mut group = record(0xf004, 0xf, &header);
    let mut child = record(0xf00f, 0, &rectangle([100, 200, 400, 600]));
    let mut insets = Vec::new();
    for (id, value) in [(0x81u16, 25_400i32), (0x82, 12_700), (0x84, 0)] {
        insets.extend(id.to_le_bytes());
        insets.extend(value.to_le_bytes());
    }
    child.extend(record(0xf00b, 0x33, &insets));
    let mut textbox = record(TEXT_HEADER, 0, &0u32.to_le_bytes());
    textbox.extend(record(TEXT_BYTES, 0, b"Group\r\rText"));
    child.extend(record(CLIENT_TEXTBOX, 0, &textbox));
    group.extend(record(0xf004, 0xf, &child));
    let drawing = record(DRAWING, 0xf, &record(0xf003, 0xf, &group));
    let (slide, ..) = slide(
        &drawing,
        TextBodies::default(),
        &MasterStyles::new(),
        &HashMap::new(),
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(slide.legacy_text_rotations, [90 << 16]);
    assert_eq!(slide.legacy_text_font_scales, [3_000_000]);
    let expected_insets = [[Some(50_800), Some(38_100), Some(182_880), Some(0)]];
    assert_eq!(slide.legacy_text_insets, expected_insets);
    assert_eq!(slide.legacy_text_bounds, [Some([2800, 1000, 1200, 600])]);
    let mut doc = Document::new(Kind::Presentation);
    doc.content = Content::Slides(vec![slide]);
    let package = crate::formats::pptx::write(&doc).unwrap();
    let root = package.get("ppt/slides/wxele-slide1.xml").unwrap();
    let shape = root
        .child("cSld")
        .unwrap()
        .child("spTree")
        .unwrap()
        .child("sp")
        .unwrap();
    let body = shape.child("txBody").unwrap().child("bodyPr").unwrap();
    assert_eq!(
        ["lIns", "tIns", "rIns", "bIns"].map(|name| body.attr(name)),
        [Some("50800"), Some("38100"), Some("182880"), Some("0")],
    );
    let converted = crate::formats::pptx::read(package).unwrap();
    let Content::Slides(slides) = &converted.content else {
        unreachable!()
    };
    assert_eq!(slides[0].title, "Group\n\nText");
    let saved = crate::formats::pptx::write(&converted).unwrap();
    let reread = crate::formats::pptx::read(saved).unwrap();
    let Content::Slides(slides) = &reread.content else {
        unreachable!()
    };
    assert_eq!(slides[0].title, "Group\n\nText");
    let mut edited = reread.clone();
    for title in ["Group\nText\n追加\n", "Group\nText\n追加\n末尾", "Group"] {
        let Content::Slides(slides) = &mut edited.content else {
            unreachable!()
        };
        slides[0].title = title.into();
        slides[0].body = "本文".into();
        edited = crate::formats::pptx::read(crate::formats::pptx::write(&edited).unwrap()).unwrap();
        let Content::Slides(slides) = &edited.content else {
            unreachable!()
        };
        assert_eq!(slides[0].title, title);
        assert_eq!(slides[0].body, "本文");
        let projected =
            crate::formats::pptx::slide_text(&edited, &slides[0], &mut Default::default());
        assert_eq!(
            projected.spans[title.split('\n').count() - 1][0].style.size,
            96.
        );
    }
    let mut engine = crate::layout::TextEngine::default();
    let glyph = |doc: &Document, engine: &mut crate::layout::TextEngine| {
        let pages = crate::layout::pages(doc, engine).unwrap();
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) if glyph.unicode == "G" => {
                    Some((glyph.rotation, glyph.x, glyph.y, glyph.size))
                }
                _ => None,
            })
            .unwrap()
    };
    let original = glyph(&doc, &mut engine);
    assert_eq!(original.0, 90.);
    assert_eq!(original.3, 96.);
    assert_eq!(glyph(&converted, &mut engine), original);
}

#[test]
fn slide_text_flow_is_read_from_the_containing_shape() {
    let record = test_record;
    let mut children = Vec::new();
    for (kind, flow, word) in [
        (0u32, 2, "東京"),
        (4, 1, "本文"),
        (4, 4, "重複"),
        (4, 0, "横書"),
    ] {
        let mut textbox = record(TEXT_HEADER, 0, &kind.to_le_bytes());
        let text: Vec<_> = word.encode_utf16().flat_map(u16::to_le_bytes).collect();
        textbox.extend(record(TEXT_CHARS, 0, &text));
        let rotation = if kind == 0 { 60i32 << 16 } else { 0 };
        let properties = [
            &[4, 0][..],
            &rotation.to_le_bytes(),
            &[0x88, 0, flow, 0, 0, 0],
            &[0x81, 0],
            &127_000i32.to_le_bytes(),
            &[0x82, 0],
            &25_400i32.to_le_bytes(),
            &[0x83, 0],
            &63_500i32.to_le_bytes(),
            &[0x84, 0],
            &0i32.to_le_bytes(),
            &[0x87, 0],
            &(if kind == 0 {
                1u32
            } else if flow == 0 {
                5
            } else {
                2
            })
            .to_le_bytes(),
            &[0x85, 0],
            &(if matches!(flow, 1 | 4) { 2u32 } else { 0 }).to_le_bytes(),
        ]
        .concat();
        let mut shape = record(0xf00b, 0x83, &properties);
        {
            let left = if flow == 0 { 3001 } else { 961 };
            let bottom = if kind == 0 { 2042 } else { 2242 };
            let anchor: Vec<_> = [801i16, left, left + 1441, bottom]
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect();
            shape.extend(record(0xf010, 0, &anchor));
        }
        shape.extend(record(CLIENT_TEXTBOX, 0, &textbox));
        children.extend(record(0xf004, 0xf, &shape));
    }
    let (slide, ..) = slide(
        &record(DRAWING, 0xf, &children),
        TextBodies::default(),
        &MasterStyles::new(),
        &HashMap::new(),
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(slide.legacy_text_flow, [2, 0]);
    assert_eq!(slide.legacy_text_rotations, [60 << 16, 0, 0, 0]);
    assert_eq!(slide.legacy_text_alignment, [1, 2, 2, 5]);
    assert_eq!(slide.legacy_text_no_wrap, [false, true, true, false]);
    assert_eq!(
        slide.legacy_text_insets,
        [[Some(127_000), Some(25_400), Some(63_500), Some(0)]; 4]
    );
    assert_eq!(slide.legacy_body_line_flows, [1, 1, 0]);
    assert_eq!(slide.legacy_body_box_starts, [0, 1, 2]);
    assert_eq!(
        slide.legacy_text_bounds,
        [
            Some([961, 801, 1441, 1241]),
            Some([961, 801, 1441, 1441]),
            Some([961, 801, 1441, 1441]),
            Some([3001, 801, 1441, 1441])
        ]
    );
    assert_eq!(
        (slide.title.as_str(), slide.body.as_str()),
        ("東京", "本文\n重複\n横書")
    );
    let mut edited = slide.clone();
    edited.set_body("本\n文\n重複\n横書".into());
    assert_eq!(edited.legacy_body_box_starts, [0, 2, 3]);
    assert_eq!(edited.legacy_body_line_flows, [1, 1, 1, 0]);
    assert_eq!(edited.legacy_text_no_wrap, [false, true, true, true, false]);
    assert_eq!(edited.legacy_text_bounds[1], edited.legacy_text_bounds[2]);
    edited.set_body(slide.body.clone());
    assert_eq!(edited.legacy_body_box_starts, slide.legacy_body_box_starts);
    edited.set_body("本文・\n追記\n重複\n横書".into());
    assert_eq!(edited.legacy_body_box_starts, [0, 2, 3]);
    let mut edited_doc = Document::new(Kind::Presentation);
    edited_doc.content = Content::Slides(vec![edited]);
    let edited_package = crate::formats::pptx::write(&edited_doc).unwrap();
    let root = edited_package.get("ppt/slides/wxele-slide1.xml").unwrap();
    let tree = root.child("cSld").unwrap().child("spTree").unwrap();
    let bodies: Vec<_> = tree
        .elements()
        .filter_map(|shape| shape.child("txBody"))
        .collect();
    assert_eq!(bodies.len(), 4);
    assert_eq!(
        bodies[1].child("bodyPr").unwrap().attr("vert"),
        Some("vert")
    );
    let paragraphs: Vec<_> = bodies[1]
        .elements()
        .filter(|element| element.local() == "p")
        .collect();
    assert_eq!(paragraphs.len(), 2);
    assert_eq!(
        paragraphs[1].child("r").unwrap().child("t").unwrap().text(),
        "追記"
    );
    assert_eq!(bodies[3].child("bodyPr").unwrap().attr("vert"), None);
    let mut joined = slide.clone();
    joined.set_body("本文重複\n横書".into());
    assert_eq!(joined.legacy_body_box_starts, [0, 1]);
    assert_eq!(joined.legacy_body_line_flows, [1, 0]);
    assert_eq!(joined.legacy_text_bounds[2], slide.legacy_text_bounds[3]);
    let mut replaced = slide.clone();
    replaced.set_body("本文を追記\n差し替え\n横書".into());
    assert_eq!(
        replaced.legacy_body_box_starts,
        slide.legacy_body_box_starts
    );
    assert_eq!(
        replaced.legacy_body_line_flows,
        slide.legacy_body_line_flows
    );
    assert_eq!(replaced.legacy_text_bounds, slide.legacy_text_bounds);
    let mut doc = Document::new(Kind::Presentation);
    doc.content = Content::Slides(vec![slide]);
    let mut engine = crate::layout::TextEngine::default();
    let package = crate::formats::pptx::write(&doc).unwrap();
    let root = package.get("ppt/slides/wxele-slide1.xml").unwrap();
    let tree = root.child("cSld").unwrap().child("spTree").unwrap();
    let shapes: Vec<_> = tree
        .elements()
        .filter(|element| element.local() == "sp")
        .collect();
    assert_eq!(shapes.len(), 4);
    for (shape, [x, y, width]) in shapes.into_iter().zip([
        ["1684338", "1112838", "1970088"],
        ["1525588", "1271588", "2287588"],
        ["1525588", "1271588", "2287588"],
        ["4764088", "1271588", "2287588"],
    ]) {
        let transform = shape.child("spPr").unwrap().child("xfrm").unwrap();
        let body = shape.child("txBody").unwrap().child("bodyPr").unwrap();
        assert_eq!(
            body.attr("wrap"),
            Some(if body.attr("vert") == Some("vert") {
                "none"
            } else {
                "square"
            })
        );
        assert_eq!(
            body.attr("anchor"),
            Some(if width == "1970088" { "ctr" } else { "b" })
        );
        assert_eq!(body.attr("anchorCtr"), (x == "4764088").then_some("1"));
        assert_eq!(
            ["lIns", "tIns", "rIns", "bIns"].map(|name| body.attr(name)),
            [Some("127000"), Some("25400"), Some("63500"), Some("0")]
        );
        let offset = transform.child("off").unwrap();
        let extent = transform.child("ext").unwrap();
        assert_eq!([offset.attr("x"), offset.attr("y")], [Some(x), Some(y)]);
        assert_eq!(
            [extent.attr("cx"), extent.attr("cy")],
            [Some(width), Some("2287588")]
        );
    }
    let exported = crate::formats::pptx::read(package).unwrap();
    for document in [&doc, &exported] {
        let pages = crate::layout::pages(document, &mut engine).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode == "重" && glyph.rotation == 90.
        )));
    }
    let positions = |document: &Document, engine: &mut crate::layout::TextEngine| {
        let pages = crate::layout::pages(document, engine).unwrap();
        [("東", 330.), ("本", 90.), ("横", 0.)].map(|(text, angle)| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph)
                        if glyph.unicode == text && glyph.rotation == angle =>
                    {
                        Some([glyph.x, glyph.y])
                    }
                    _ => None,
                })
                .unwrap()
        })
    };
    let original = positions(&doc, &mut engine);
    assert!(
        original[2][0] > 420.,
        "bottom-centered text: {:?}",
        original[2]
    );
    let converted = positions(&exported, &mut engine);
    for (before, after) in original.into_iter().zip(converted) {
        assert!((before[0] - after[0]).abs() < 0.01 && (before[1] - after[1]).abs() < 0.01);
    }
    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].legacy_text_insets[2][0] = Some(5_000_000);
    let package = crate::formats::pptx::write(&doc).unwrap();
    let reopened = crate::formats::pptx::read(package).unwrap();
    let Content::Slides(slides) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(slides[0].body, "本文\n重複\n横書");
    for document in [&doc, &reopened] {
        let pages = crate::layout::pages(document, &mut engine).unwrap();
        assert!(!pages[0].draws.iter().any(|draw| matches!(
            draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode == "重"
        )));
        assert_eq!(positions(document, &mut engine), original);
    }

    let Content::Slides(slides) = &mut doc.content else {
        unreachable!()
    };
    slides[0].set_body(format!("本文\n重複\n横{}終", "書".repeat(18)));
    let mut last_baselines = Vec::new();
    for no_wrap in [false, true] {
        let Content::Slides(slides) = &mut doc.content else {
            unreachable!()
        };
        slides[0].legacy_text_no_wrap[3] = no_wrap;
        let package = crate::formats::pptx::write(&doc).unwrap();
        let reopened = crate::formats::pptx::read(package).unwrap();
        let baselines = |document: &Document, engine: &mut crate::layout::TextEngine| {
            let pages = crate::layout::pages(document, engine).unwrap();
            ["横", "終"].map(|text| {
                pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        crate::layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                        _ => None,
                    })
                    .unwrap()
            })
        };
        let before = baselines(&doc, &mut engine);
        assert_eq!(baselines(&reopened, &mut engine), before);
        assert_eq!((before[0] - before[1]).abs() < 0.01, no_wrap);
        last_baselines.push(before);
    }
    assert_ne!(last_baselines[0], last_baselines[1]);
}

fn hidden_container(container: Record<'_>) -> Result<bool> {
    let mut bytes = container.data;
    if container.kind == 0xf003 && !bytes.is_empty() {
        let header = Record::take(&mut bytes)?;
        if header.kind != 0xf004 {
            return Ok(false);
        }
        bytes = header.data;
    } else {
        return Ok(false);
    }
    let mut hidden = false;
    while !bytes.is_empty() {
        if let Some(value) = drawing::shape_visibility(Record::take(&mut bytes)?) {
            hidden = value;
        }
    }
    Ok(hidden)
}

type MasterStyles = HashMap<(u32, u32), [write::MasterTextStyle; 5]>;

fn slide(
    mut children: &[u8],
    mut text: TextBodies,
    master_styles: &MasterStyles,
    masters: &HashMap<u32, background::Background>,
    fonts: &HashMap<u16, String>,
) -> Result<(Slide, u32, TextBodies, background::Background)> {
    let mut hidden = false;
    let mut notes_id = 0;
    let mut master_id = 0;
    let mut background = background::Background::default();
    let outline_count = text.bodies.len();
    while !children.is_empty() {
        let record = Record::take(&mut children)?;
        background.add(record)?;
        match record.kind {
            DRAWING => drawing_text(
                record.data,
                0,
                false,
                (TextProperties::default(), drawing::GroupTransform::IDENTITY),
                &mut text,
            )?,
            SLIDE_ATOM => {
                master_id = u32at(record.data, 12)?;
                notes_id = u32at(record.data, 16)?;
            }
            SLIDE_SHOW_INFO => hidden = u16at(record.data, 10)? & 4 != 0,
            _ => {}
        }
    }
    let mut title = String::new();
    let mut body = Vec::new();
    text.hidden.extend(
        text.outline_refs[1]
            .difference(&text.outline_refs[0])
            .copied()
            .filter(|index| *index < outline_count),
    );
    let mut flows = [0; 2];
    let mut body_flows = Vec::new();
    let mut body_levels = Vec::new();
    let mut body_bullets = Vec::new();
    let mut body_box_starts = Vec::new();
    let mut title_bounds = None;
    let mut body_bounds = Vec::new();
    let mut title_rotation = 0;
    let mut body_rotations = Vec::new();
    let mut title_insets = [None; 4];
    let mut body_insets = Vec::new();
    let mut title_alignment = 0;
    let mut body_alignments = Vec::new();
    let mut title_no_wrap = false;
    let mut body_no_wrap = Vec::new();
    let mut title_font_scale = None;
    let mut body_font_scales = Vec::new();
    let mut legacy_text_underlines = [Vec::new(), Vec::new()];
    let mut legacy_text_emphasis: [LegacySlideEmphasis; 2] = Default::default();
    let mut body_offset = 0;
    for (index, (text_type, value)) in text.visible().filter(|(_, (_, s))| !s.is_empty()) {
        let properties = if index < outline_count {
            &text.outline_properties
        } else {
            &text.direct_properties
        };
        let TextProperties {
            flow,
            anchor: bounds,
            rotation,
            insets,
            alignment,
            no_wrap,
            font_scale,
            placeholder,
        } = properties.get(&index).copied().unwrap_or_default();
        let inherited = placeholder
            .then(|| master_styles.get(&(master_id, *text_type)))
            .flatten();
        let direct = text.emphasis.get(&index);
        let master = inherited.copied().unwrap_or_default();
        let resolve = |property: usize, enabled| {
            text.resolve_character_property(
                index,
                value,
                direct.map_or(&[], |ranges| ranges.flags[property].as_slice()),
                master.map(|style| style.emphasis[property]),
                |setting| setting == enabled,
            )
            .into_iter()
            .map(|(range, _)| range)
            .collect()
        };
        let underlines = resolve(write::UNDERLINE, true);
        let is_title = matches!(text_type, 0 | 6) && title.is_empty();
        let mut text_colors: Vec<(std::ops::Range<usize>, [u8; 3])> = Vec::new();
        for (range, color) in text.resolve_character_property(
            index,
            value,
            direct.map_or(&[], |ranges| ranges.colors.as_slice()),
            master.map(|style| style.color),
            |_| true,
        ) {
            let Some(color) = background.resolve_text_color(color, masters) else {
                continue;
            };
            if let Some((previous, _)) = text_colors
                .last_mut()
                .filter(|(previous, current)| previous.end == range.start && *current == color)
            {
                previous.end = range.end;
            } else {
                text_colors.push((range, color));
            }
        }
        let emphasis = LegacySlideEmphasis {
            bold: if is_title {
                Vec::new()
            } else {
                resolve(write::BOLD, true)
            },
            regular: if is_title {
                resolve(write::BOLD, false)
            } else {
                Vec::new()
            },
            italic: resolve(write::ITALIC, true),
            font_sizes: text.resolve_character_property(
                index,
                value,
                direct.map_or(&[], |ranges| ranges.sizes.as_slice()),
                master.map(|style| style.size),
                |size| size != if is_title { 3200 } else { 2000 },
            ),
            text_colors,
            baseline_shifts: text.resolve_character_property(
                index,
                value,
                direct.map_or(&[], |ranges| ranges.baselines.as_slice()),
                master.map(|style| style.baseline),
                |baseline| baseline != 0,
            ),
            typefaces: std::array::from_fn(|script| {
                text.resolve_character_property(
                    index,
                    value,
                    direct.map_or(&[], |ranges| ranges.typefaces[script].as_slice()),
                    master.map(|style| style.typefaces[script]),
                    |id| fonts.contains_key(&id),
                )
                .into_iter()
                .filter_map(|(range, id)| fonts.get(&id).map(|face| (range, face.clone())))
                .collect()
            }),
        };
        if is_title {
            title = value.clone();
            flows[0] = flow;
            title_bounds = bounds;
            title_rotation = rotation;
            title_insets = insets;
            title_alignment = alignment;
            title_no_wrap = no_wrap;
            title_font_scale = font_scale;
            legacy_text_underlines[0] = underlines;
            legacy_text_emphasis[0] = emphasis;
        } else {
            if body.is_empty() {
                flows[1] = flow;
            } else if flows[1] != flow {
                flows[1] = 0;
            }
            body.push(value.as_str());
            let body_emphasis = &mut legacy_text_emphasis[1];
            for (target, ranges) in [
                (&mut legacy_text_underlines[1], underlines),
                (&mut body_emphasis.bold, emphasis.bold),
                (&mut body_emphasis.regular, emphasis.regular),
                (&mut body_emphasis.italic, emphasis.italic),
            ] {
                target.extend(
                    ranges
                        .into_iter()
                        .map(|range| body_offset + range.start..body_offset + range.end),
                );
            }
            body_emphasis.font_sizes.extend(
                emphasis.font_sizes.into_iter().map(|(range, size)| {
                    (body_offset + range.start..body_offset + range.end, size)
                }),
            );
            body_emphasis.text_colors.extend(
                emphasis.text_colors.into_iter().map(|(range, color)| {
                    (body_offset + range.start..body_offset + range.end, color)
                }),
            );
            body_emphasis
                .baseline_shifts
                .extend(
                    emphasis
                        .baseline_shifts
                        .into_iter()
                        .map(|(range, baseline)| {
                            (body_offset + range.start..body_offset + range.end, baseline)
                        }),
                );
            for (target, faces) in body_emphasis.typefaces.iter_mut().zip(emphasis.typefaces) {
                target.extend(faces.into_iter().map(|(range, face)| {
                    (body_offset + range.start..body_offset + range.end, face)
                }));
            }
            body_offset += value.len() + 1;
            let paragraphs = text.paragraph_formats.get(&index);
            for (line, _) in value.split('\n').enumerate() {
                let (level, bullet) = paragraphs
                    .and_then(|paragraphs| paragraphs.get(line))
                    .copied()
                    .unwrap_or_default();
                let master = inherited
                    .and_then(|styles| styles.get(usize::from(level)))
                    .copied()
                    .unwrap_or_default();
                body_levels.push(level);
                body_bullets.push(bullet.resolve(master.bullets));
            }
            body_box_starts.push(body_flows.len());
            body_flows.extend(std::iter::repeat_n(flow, value.split('\n').count()));
            body_bounds.extend(std::iter::repeat_n(bounds, value.split('\n').count()));
            body_rotations.extend(std::iter::repeat_n(rotation, value.split('\n').count()));
            body_insets.extend(std::iter::repeat_n(insets, value.split('\n').count()));
            body_alignments.extend(std::iter::repeat_n(alignment, value.split('\n').count()));
            body_no_wrap.extend(std::iter::repeat_n(no_wrap, value.split('\n').count()));
            body_font_scales.extend(std::iter::repeat_n(font_scale, value.split('\n').count()));
        }
    }
    let has_body_insets = body_insets.iter().flatten().any(Option::is_some);
    let has_body_alignment = body_alignments.iter().any(|&value| value != 0);
    let has_unwrapped_body = body_no_wrap.contains(&true);
    let preserve_body_boxes = has_unwrapped_body
        || has_body_alignment
        || has_body_insets
        || body_bounds.iter().any(Option::is_some)
        || body_rotations.iter().any(|&angle| angle != 0)
        || body_flows.iter().any(|flow| *flow != flows[1]);
    Ok((
        Slide {
            background: None,
            inherited_background: None,
            hidden,
            title,
            body: body.join("\n"),
            notes: String::new(),
            legacy_text_underlines,
            legacy_text_emphasis,
            legacy_text_font_scales: if title_font_scale.is_some()
                || body_font_scales.iter().any(Option::is_some)
            {
                std::iter::once(title_font_scale)
                    .chain(body_font_scales)
                    .map(|scale| scale.unwrap_or(1_000_000))
                    .collect()
            } else {
                Vec::new()
            },
            legacy_text_no_wrap: if title_no_wrap || has_unwrapped_body {
                std::iter::once(title_no_wrap).chain(body_no_wrap).collect()
            } else {
                Vec::new()
            },
            legacy_text_alignment: if title_alignment != 0 || has_body_alignment {
                std::iter::once(title_alignment)
                    .chain(body_alignments)
                    .collect()
            } else {
                Vec::new()
            },
            legacy_text_insets: if has_body_insets || title_insets.iter().any(Option::is_some) {
                std::iter::once(title_insets).chain(body_insets).collect()
            } else {
                Vec::new()
            },
            legacy_text_rotations: if title_rotation != 0
                || body_rotations.iter().any(|&angle| angle != 0)
            {
                std::iter::once(title_rotation)
                    .chain(body_rotations)
                    .collect()
            } else {
                Vec::new()
            },
            legacy_text_bounds: if title_bounds.is_some() || body_bounds.iter().any(Option::is_some)
            {
                std::iter::once(title_bounds)
                    .chain(body_bounds.iter().copied())
                    .collect()
            } else {
                Vec::new()
            },
            legacy_body_line_flows: if preserve_body_boxes {
                body_flows
            } else {
                Vec::new()
            },
            legacy_outline_levels: if body_levels.iter().any(|&level| level != 0) {
                body_levels
            } else {
                Vec::new()
            },
            legacy_outline_bullets: if body_bullets.iter().any(Option::is_some) {
                body_bullets
            } else {
                Vec::new()
            },
            legacy_text_flow: flows,
            legacy_body_box_starts: if preserve_body_boxes {
                body_box_starts
            } else {
                Vec::new()
            },
            legacy_gradient: None,
            legacy_shapes: Vec::new(),
            legacy_ppt_id: None,
            source_part: None,
        },
        notes_id,
        text,
        background,
    ))
}

fn speaker_notes(mut children: &[u8], slide_id: u32) -> Result<(String, TextBodies)> {
    let mut owner = None;
    let mut text = TextBodies::default();
    while !children.is_empty() {
        let record = Record::take(&mut children)?;
        match record.kind {
            NOTES_ATOM => owner = Some(u32at(record.data, 0)?),
            DRAWING => drawing_text(
                record.data,
                0,
                false,
                (TextProperties::default(), drawing::GroupTransform::IDENTITY),
                &mut text,
            )?,
            _ => {}
        }
    }
    if slide_id == 0 || owner != Some(slide_id) {
        return Err("ppt の発表者ノートとスライドの参照が一致しません".into());
    }
    let notes = text
        .visible()
        .filter_map(|(_, (kind, value))| {
            (*kind == 2 && !value.is_empty()).then_some(value.as_str())
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok((notes, text))
}

struct NoteObject {
    persist: (u32, usize),
    text: TextBodies,
}

struct Presentation {
    document: Document,
    document_object: (u32, usize),
    slide_objects: Vec<(u32, usize)>,
    slide_text: Vec<TextBodies>,
    note_objects: Vec<Option<NoteObject>>,
}

fn show_name(bytes: &[u8]) -> String {
    let units: Vec<_> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn document_fonts(mut records: &[u8]) -> Result<HashMap<u16, String>> {
    let mut fonts = HashMap::new();
    while !records.is_empty() {
        let collection = Record::take(&mut records)?;
        if collection.kind != FONT_COLLECTION || !collection.container() {
            continue;
        }
        let mut entries = collection.data;
        while !entries.is_empty() {
            let font = Record::take(&mut entries)?;
            if font.kind == FONT_ENTITY && font.data.len() == 68 {
                let name = show_name(&font.data[..64]);
                if !name.is_empty() && !name.chars().any(char::is_control) {
                    fonts.entry(font.options >> 4).or_insert(name);
                }
            }
        }
    }
    Ok(fonts)
}

fn read_named_shows(mut records: &[u8]) -> Result<Vec<(String, Vec<u32>)>> {
    let mut shows = Vec::new();
    while !records.is_empty() {
        let show = Record::take(&mut records)?;
        if show.kind != NAMED_SHOW {
            continue;
        }
        let mut children = show.data;
        let mut name = None;
        let mut ids = Vec::new();
        while !children.is_empty() {
            let child = Record::take(&mut children)?;
            match child.kind {
                C_STRING if name.is_none() => name = Some(show_name(child.data)),
                NAMED_SHOW_SLIDES => {
                    for offset in (0..child.data.len()).step_by(4) {
                        ids.push(u32at(child.data, offset)?);
                    }
                }
                _ => {}
            }
        }
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            shows.push((name, ids));
        }
    }
    Ok(shows)
}

fn master_units_to_emu(units: u32) -> u32 {
    (units * 3175).div_ceil(2)
}

const GENERATED_CURRENT_USER: &[u8] = b"wxele";

fn generated_current_user(user: &[u8]) -> bool {
    let Ok(record) = Record::at(user, 0, CURRENT_USER) else {
        return false;
    };
    u32at(record.data, 0).ok() == Some(20)
        && u16at(record.data, 12).ok() == Some(GENERATED_CURRENT_USER.len() as u16)
        && record.data.get(14..20) == Some(&[0xf4, 0x03, 3, 0, 0, 0])
        && record.data.get(20..20 + GENERATED_CURRENT_USER.len()) == Some(GENERATED_CURRENT_USER)
        && record.data.get(20 + GENERATED_CURRENT_USER.len()..)
            == Some(8u32.to_le_bytes().as_slice())
}

fn parse(bytes: &[u8], current_user: &[u8]) -> Result<Presentation> {
    let (document_id, directory) = current_document(bytes, current_user)?;
    let resolve = |id, kind| {
        let offset = *directory.get(&id).ok_or("ppt の永続 ID が見つかりません")?;
        Record::at(bytes, offset, kind)
    };
    let mut children = resolve(document_id, DOCUMENT)?.data;
    let mut size = None;
    let mut right_to_left = false;
    let mut first_slide_number = None;
    let mut print = None;
    let mut slides = Vec::new();
    let mut slide_objects = Vec::new();
    let mut notes = HashMap::new();
    let mut masters = HashMap::new();
    let mut master_styles = MasterStyles::new();
    let mut fonts = HashMap::new();
    let mut named_shows = Vec::new();
    let mut show_info = None;
    while !children.is_empty() {
        let record = Record::take(&mut children)?;
        match record.kind {
            DOCUMENT_TEXT_INFO => fonts.extend(document_fonts(record.data).unwrap_or_default()),
            NAMED_SHOWS => named_shows = read_named_shows(record.data)?,
            SLIDE_SHOW_DOC_INFO if record.data.len() == 80 => show_info = Some(record.data),
            DOCUMENT_ATOM => {
                // A master unit is 1/576 inch and an inch is 914400 EMU.
                let width = u32at(record.data, 0)?;
                let height = u32at(record.data, 4)?;
                if ![width, height]
                    .into_iter()
                    .all(|n| (576..=32256).contains(&n))
                {
                    return Err("ppt のスライド寸法が不正です".into());
                }
                size = Some(SlideSize {
                    width: master_units_to_emu(width),
                    height: master_units_to_emu(height),
                });
                right_to_left = record.data.get(DOCUMENT_RIGHT_TO_LEFT) == Some(&1);
                first_slide_number = record
                    .data
                    .get(DOCUMENT_FIRST_SLIDE_NUMBER)
                    .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
                    .filter(|&number| number < 10_000)
                    .map(i32::from);
            }
            PRINT_OPTIONS => {
                if print.replace(print_option_bytes(record)?).is_some() {
                    return Err("ppt の印刷設定レコードが重複しています".into());
                }
            }
            SLIDE_LIST if record.options == 0xf => {
                let mut entries = record.data;
                let mut pending = None;
                let mut seen = HashSet::new();
                while !entries.is_empty() {
                    let entry = Record::take(&mut entries)?;
                    if entry.kind == SLIDE_PERSIST {
                        let id = u32at(entry.data, 0)?;
                        if !seen.insert(id) {
                            return Err("ppt のスライド参照が重複しています".into());
                        }
                        let target = resolve(id, SLIDE)?;
                        slide_objects.push((id, directory[&id]));
                        let slide_id = u32at(entry.data, 12)?;
                        if let Some((data, text, owner)) =
                            pending.replace((target.data, TextBodies::default(), slide_id))
                        {
                            slides.push((data, text, owner));
                        }
                    } else if let Some((_, text, _)) = &mut pending {
                        text.add(entry)?;
                    }
                }
                if let Some((data, text, owner)) = pending {
                    slides.push((data, text, owner));
                }
            }
            SLIDE_LIST if record.options == 0x1f => {
                let mut entries = record.data;
                while !entries.is_empty() {
                    let entry = Record::take(&mut entries)?;
                    if entry.kind != SLIDE_PERSIST {
                        continue;
                    }
                    let persist = u32at(entry.data, 0)?;
                    let master_id = u32at(entry.data, 12)?;
                    let Some(&offset) = directory.get(&persist) else {
                        continue;
                    };
                    let mut tail = &bytes[offset..];
                    let master = Record::take(&mut tail)?;
                    if matches!(master.kind, MAIN_MASTER | SLIDE) {
                        let mut children = master.data;
                        let mut style = background::Background::default();
                        while !children.is_empty() {
                            let child = Record::take(&mut children)?;
                            if child.kind == 0x0fa3 {
                                let instance = child.options >> 4;
                                if let Some(bullets) =
                                    write::master_text_styles(child.data, instance >= 5)
                                {
                                    master_styles.insert((master_id, u32::from(instance)), bullets);
                                }
                            }
                            style.add(child)?;
                        }
                        masters.insert(master_id, style);
                    }
                }
            }
            SLIDE_LIST if record.options == 0x2f => {
                let mut entries = record.data;
                while !entries.is_empty() {
                    let entry = Record::take(&mut entries)?;
                    if entry.kind == SLIDE_PERSIST
                        && notes
                            .insert(u32at(entry.data, 12)?, u32at(entry.data, 0)?)
                            .is_some()
                    {
                        return Err("ppt の発表者ノートの参照が重複しています".into());
                    }
                }
            }
            _ => {}
        }
    }
    let mut document = Document::new(Kind::Presentation);
    document.slide_size = size.ok_or("ppt にスライド寸法がありません")?;
    document.legacy_ppt_generated = generated_current_user(current_user);
    document.slide_right_to_left = right_to_left;
    document.slide_first_number = first_slide_number;
    if let Some([mode, color, hidden, fit, frame]) = print {
        document.print.slide_handout = PRINT_MODES
            .get(usize::from(mode))
            .copied()
            .flatten()
            .unwrap_or_default();
        document.print.slide_print_hidden = hidden != 0;
        document.print.slide_print_fit = fit != 0;
        document.print.slide_print_color = print_color(color);
        document.print.slide_print_frame = frame != 0;
    }
    let mut result = Vec::with_capacity(slides.len());
    let mut note_objects = Vec::with_capacity(slides.len());
    let mut slide_text = Vec::with_capacity(slides.len());
    for (index, (data, text, slide_id)) in slides.into_iter().enumerate() {
        let (mut slide, notes_id, text, background) =
            slide(data, text, &master_styles, &masters, &fonts)?;
        let (_, offset) = slide_objects[index];
        slide.legacy_shapes = drawing::read(Record::at(bytes, offset, SLIDE)?.data, |color| {
            background.resolve_fill(color, &masters)
        })?;
        let color = background.color(&masters);
        slide.legacy_gradient = background.gradient(&masters);
        if background.inherited() {
            slide.inherited_background = color;
        } else {
            slide.background = color;
            if color.is_some() {
                slide.inherited_background = background.inherited_color(&masters);
            }
        }
        slide_text.push(text);
        slide.legacy_ppt_id = Some(slide_id);
        let object = if notes_id != 0 {
            let persist = *notes
                .get(&notes_id)
                .ok_or("ppt の発表者ノートの参照先が見つかりません")?;
            let (notes, text) = speaker_notes(resolve(persist, NOTES)?.data, slide_id)?;
            slide.notes = notes;
            Some(NoteObject {
                persist: (persist, directory[&persist]),
                text,
            })
        } else {
            None
        };
        result.push(slide);
        note_objects.push(object);
    }
    use crate::slides::{LegacyPptShowSelection as Selection, LegacyPptShows};
    let selection = if let Some(info) = show_info {
        let flags = u16at(info, 76)?;
        if flags & 4 != 0 {
            let start = u16at(info, 8)?;
            let end = u16at(info, 10)?;
            result
                .get(usize::from(start.saturating_sub(1))..usize::from(end))
                .filter(|slides| start != 0 && !slides.is_empty())
                .map(|slides| {
                    Selection::Range(
                        slides
                            .iter()
                            .filter_map(|slide| slide.legacy_ppt_id)
                            .collect(),
                    )
                })
        } else if flags & 8 != 0 {
            Some(Selection::Named(show_name(&info[12..76])))
        } else {
            None
        }
    } else {
        None
    };
    if !named_shows.is_empty() || selection.is_some() {
        document.legacy_ppt_shows = Some(LegacyPptShows {
            named: named_shows,
            selection,
        });
    }
    document.content = Content::Slides(result);
    document.warnings.push("旧 ppt はスライドの並べ替え・削除、スライド寸法、表示・非表示、既存の単色背景・タイトル・本文・ノートと一部の印刷設定を保存できます。未対応の拡張書式は既定値に戻る場合があります。".into());
    Ok(Presentation {
        document,
        document_object: (document_id, directory[&document_id]),
        slide_objects,
        slide_text,
        note_objects,
    })
}

fn print_color(value: u8) -> SlidePrintColor {
    PRINT_COLORS
        .get(usize::from(value))
        .copied()
        .unwrap_or_default()
}

pub(in crate::formats) fn read(path: &Path) -> Result<Document> {
    let mut file = cfb::open(path).map_err(|e| e.to_string())?;
    let bytes = compound_stream(&mut file, "/PowerPoint Document")?;
    let user = compound_stream(&mut file, "/Current User")?;
    let mut document = parse(&bytes, &user)?.document;
    document.print.slide_handout_vertical = has_vertical_handout_order(&mut file)?;
    if let Some(paper) = read_print_paper(&mut file)? {
        paper.apply(&mut document.print);
    }
    Ok(document)
}

fn has_vertical_handout_order<F: Read + std::io::Seek>(
    file: &mut cfb::CompoundFile<F>,
) -> Result<bool> {
    if !file.is_stream(HANDOUT_ORDER_STREAM) {
        return Ok(false);
    }
    let mut stream = file
        .open_stream(HANDOUT_ORDER_STREAM)
        .map_err(|e| e.to_string())?;
    if stream.len() != VERTICAL_HANDOUT_ORDER.len() as u64 {
        return Ok(false);
    }
    let mut value = [0; VERTICAL_HANDOUT_ORDER.len()];
    stream.read_exact(&mut value).map_err(|e| e.to_string())?;
    Ok(value == VERTICAL_HANDOUT_ORDER)
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
struct PrintPaper {
    paper: String,
    landscape: bool,
    custom_paper: Option<[f32; 2]>,
    margin: f32,
    margins: Option<crate::model::PageMargins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copies: Option<u16>,
}

impl From<&crate::model::PrintSettings> for PrintPaper {
    fn from(print: &crate::model::PrintSettings) -> Self {
        Self {
            paper: print.paper.clone(),
            landscape: print.landscape,
            custom_paper: print.custom_paper,
            margin: print.margin,
            margins: print.margins,
            copies: (print.copies != 1).then_some(print.copies),
        }
    }
}

impl PrintPaper {
    fn apply(self, print: &mut crate::model::PrintSettings) {
        print.paper = self.paper;
        print.landscape = self.landscape;
        print.custom_paper = self.custom_paper;
        print.margin = self.margin;
        print.margins = self.margins;
        print.copies = self.copies.unwrap_or(1);
    }

    fn is_valid(&self) -> bool {
        self.custom_paper
            .or_else(|| crate::paper::dimensions(&self.paper))
            .is_some_and(crate::paper::valid)
            && self
                .copies
                .is_none_or(|copies| (1..=32767).contains(&copies))
            && self.margin.is_finite()
            && self.margin >= 0.
            && self.margins.as_ref().is_none_or(|m| {
                [m.left, m.right, m.top, m.bottom, m.header, m.footer]
                    .into_iter()
                    .all(|value| value.is_finite() && value >= 0.)
            })
    }
}

fn read_print_paper<F: Read + std::io::Seek>(
    file: &mut cfb::CompoundFile<F>,
) -> Result<Option<PrintPaper>> {
    if !file.is_stream(PRINT_PAPER_STREAM) {
        return Ok(None);
    }
    let mut stream = file
        .open_stream(PRINT_PAPER_STREAM)
        .map_err(|e| e.to_string())?;
    if stream.len() > PRINT_PAPER_MAX_BYTES as u64 {
        return Ok(None);
    }
    let mut data = Vec::new();
    stream.read_to_end(&mut data).map_err(|e| e.to_string())?;
    let Some(data) = data.strip_prefix(PRINT_PAPER_SIGNATURE) else {
        return Ok(None);
    };
    let paper = serde_json::from_slice::<PrintPaper>(data)
        .ok()
        .filter(PrintPaper::is_valid);
    Ok(paper)
}

mod write;
pub(in crate::formats) use write::{save as write, validate_update};
