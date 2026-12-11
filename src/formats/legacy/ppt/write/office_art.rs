use super::{
    CLIENT_TEXTBOX, DRAWING, Replacement, Result, STYLE_TEXT_PROP, TEXT_CHARS, TEXT_HEADER, append,
};
use crate::model::{LegacySlideEmphasis, Slide};
use std::{collections::BTreeMap, ops::Range};

type TextEmphasis<'a> = (
    &'a [Range<usize>],
    &'a LegacySlideEmphasis,
    &'a BTreeMap<&'a str, u16>,
    usize,
);

const DRAWING_GROUP: u16 = 1035;
const SP_CONTAINER: u16 = 0xf004;
const SP: u16 = 0xf00a;
const FILL_COLOR: u16 = 0x0181;
const TEXT_BOX: u16 = 202;

#[derive(Clone, Copy, Default)]
pub(super) struct TextFrame {
    pub bounds: [i16; 4],
    pub rotation: i32,
    pub flow: u8,
    pub insets: [Option<i32>; 4],
    pub alignment: u8,
    pub no_wrap: bool,
}

#[cfg(test)]
fn text_box(
    [left, top, right, bottom]: [i16; 4],
    title: bool,
    text: &str,
) -> Result<(u16, Vec<u8>)> {
    text_shape(
        TextFrame {
            bounds: [left, top, right, bottom],
            ..TextFrame::default()
        },
        u32::from(!title),
        text,
        None,
        (&[], &[]),
        None,
    )
}

pub(super) fn title_box(
    placement: TextFrame,
    slide: &Slide,
    fonts: &BTreeMap<&str, u16>,
) -> Result<(u16, Vec<u8>)> {
    text_shape(
        placement,
        0,
        &slide.title,
        None,
        (&[], &[]),
        Some((
            &slide.legacy_text_underlines[0],
            &slide.legacy_text_emphasis[0],
            fonts,
            0,
        )),
    )
}

pub(super) fn body_box(
    placement: TextFrame,
    slide: &Slide,
    fonts: &BTreeMap<&str, u16>,
    lines: Range<usize>,
    text: Range<usize>,
) -> Result<(u16, Vec<u8>)> {
    text_shape(
        placement,
        1,
        &slide.body[text.clone()],
        None,
        (
            slide.legacy_outline_levels.get(lines.clone()).unwrap_or(&[]),
            slide.legacy_outline_bullets.get(lines).unwrap_or(&[]),
        ),
        Some((
            &slide.legacy_text_underlines[1],
            &slide.legacy_text_emphasis[1],
            fonts,
            text.start,
        )),
    )
}

fn text_shape(
    TextFrame {
        bounds: [left, top, right, bottom],
        rotation,
        flow,
        insets,
        alignment,
        no_wrap,
    }: TextFrame,
    text_type: u32,
    text: &str,
    placeholder: Option<(u32, u8)>,
    (levels, bullets): (&[u8], &[Option<char>]),
    emphasis: Option<TextEmphasis<'_>>,
) -> Result<(u16, Vec<u8>)> {
    if left >= right || top >= bottom {
        return Err("ppt のテキスト枠の寸法が不正です".into());
    }
    if insets.iter().flatten().any(|value| !(0..=0x0132_f540).contains(value)) {
        return Err("旧 ppt で保存できないテキスト枠の余白です".into());
    }
    let mut properties = Vec::new();
    // Set the fill and line flags explicitly so document defaults cannot paint the box.
    let flags: Vec<_> = (rotation != 0)
        .then_some((4u16, rotation as u32))
        .into_iter()
        .chain(
            (0x81..=0x84)
                .zip(insets)
                .filter_map(|(id, value)| value.map(|value| (id, value as u32))),
        )
        .chain(no_wrap.then_some((0x85, 2)))
        .chain((alignment != 0).then_some((0x87, u32::from(alignment))))
        .chain((flow != 0).then_some((0x0088, u32::from(flow))))
        .chain([(0x01bf, 0x0010_0000), (0x01ff, 0x0008_0000)])
        .flat_map(|(id, value)| id.to_le_bytes().into_iter().chain(value.to_le_bytes()))
        .collect();
    append(
        &mut properties,
        0xf00b,
        ((flags.len() as u16 / 6) << 4) | 3,
        &flags,
    )?;
    let anchor: Vec<_> = [top, left, right, bottom]
        .into_iter()
        .flat_map(i16::to_le_bytes)
        .collect();
    append(&mut properties, 0xf010, 0, &anchor)?;
    if let Some((position, kind)) = placeholder {
        let mut data = [0; 8];
        data[..4].copy_from_slice(&position.to_le_bytes());
        data[4] = kind;
        let mut client_data = Vec::new();
        append(&mut client_data, 3011, 0, &data)?;
        append(&mut properties, 0xf011, 0xf, &client_data)?;
    }
    let mut contents = Vec::new();
    append(&mut contents, TEXT_HEADER, 0, &text_type.to_le_bytes())?;
    let replacement = Replacement::new(text)?;
    if !replacement.bytes.is_empty() {
        append(&mut contents, TEXT_CHARS, 0, &replacement.bytes)?;
    }
    let count = u32::try_from(replacement.bytes.len() / 2 + 1)
        .map_err(|_| "ppt のテキスト枠の文字数が範囲外です")?;
    let (size, bold) = match text_type {
        0 => (32u16, true),
        2 => (12, false),
        _ => (20, false),
    };
    let mut style = Vec::new();
    // Both runs include the implicit paragraph terminator.
    if levels.is_empty() && bullets.is_empty() {
        style.extend(count.to_le_bytes());
        style.extend(0u16.to_le_bytes());
        style.extend(0u32.to_le_bytes());
    } else {
        for (index, line) in text.split('\n').enumerate() {
            let level = u16::from(levels.get(index).copied().unwrap_or_default());
            let bullet = bullets.get(index).copied().flatten();
            let length = u32::try_from(line.encode_utf16().count() + 1)
                .map_err(|_| "ppt の段落が長すぎます")?;
            style.extend(length.to_le_bytes());
            style.extend(level.to_le_bytes());
            if let Some(bullet) = bullet {
                let character = u16::try_from(u32::from(bullet))
                    .map_err(|_| "旧 ppt に保存できない箇条書き記号です")?;
                style.extend(0x81u32.to_le_bytes());
                style.extend(1u16.to_le_bytes());
                style.extend(character.to_le_bytes());
            } else {
                style.extend(1u32.to_le_bytes());
                style.extend(0u16.to_le_bytes());
            }
        }
    }
    append_character_runs(&mut style, text, emphasis, size, bold, count)?;
    append(&mut contents, STYLE_TEXT_PROP, 0, &style)?;
    append(&mut properties, CLIENT_TEXTBOX, 0xf, &contents)?;
    Ok((TEXT_BOX, properties))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CharacterStyle {
    flags: u16,
    size: u16,
    color: Option<[u8; 3]>,
    baseline: i16,
    typefaces: [Option<u16>; 2],
}

fn append_character_runs(
    output: &mut Vec<u8>,
    text: &str,
    emphasis: Option<TextEmphasis<'_>>,
    size: u16,
    default_bold: bool,
    total: u32,
) -> Result<()> {
    let append_run = |output: &mut Vec<u8>,
                      count: u32,
                      CharacterStyle {
                          flags,
                          size,
                          color,
                          baseline,
                          typefaces,
                      }| {
        use super::styles::{EAST_ASIAN_TYPEFACE_MASK, TYPEFACE_MASK};
        let mask = flags | u16::from(default_bold);
        let font_mask = typefaces
            .into_iter()
            .zip([TYPEFACE_MASK, EAST_ASIAN_TYPEFACE_MASK])
            .filter_map(|(face, mask)| face.map(|_| mask))
            .fold(0, |flags, mask| flags | mask);
        let properties = super::styles::FONT_SIZE_MASK
            | font_mask
            | u32::from(mask)
            | if color.is_some() {
                super::styles::FONT_COLOR_MASK
            } else {
                0
            }
            | if baseline != 0 {
                super::styles::BASELINE_MASK
            } else {
                0
            };
        output.extend(count.to_le_bytes());
        output.extend(properties.to_le_bytes());
        if mask != 0 {
            output.extend(flags.to_le_bytes());
        }
        for font in typefaces.into_iter().flatten() {
            output.extend(font.to_le_bytes());
        }
        output.extend(size.to_le_bytes());
        if let Some([r, g, b]) = color {
            output.extend([r, g, b, 0xfe]);
        }
        if baseline != 0 {
            output.extend(baseline.to_le_bytes());
        }
    };
    let default = CharacterStyle {
        flags: u16::from(default_bold),
        size,
        color: None,
        baseline: 0,
        typefaces: [None; 2],
    };
    let Some((underlines, emphasis, fonts, offset)) =
        emphasis.filter(|(u, e, _, _)| !u.is_empty() || !e.is_empty())
    else {
        append_run(output, total, default);
        return Ok(());
    };
    let sizes = &emphasis.font_sizes;
    if sizes
        .iter()
        .any(|(_, size)| size % 100 != 0 || !(100..=400_000).contains(size))
    {
        return Err("旧 PPT では整数ポイントの文字サイズだけを保存できます".into());
    }
    let colors = &emphasis.text_colors;
    let baselines = &emphasis.baseline_shifts;
    if baselines
        .iter()
        .any(|(_, value)| value % 1000 != 0 || !(-100_000..=100_000).contains(value))
    {
        return Err(
            "旧 PPT の上付き・下付き文字の位置は −100% から 100% の整数で指定してください".into(),
        );
    }
    let mut previous = default;
    let mut count = 0;
    for (index, ch) in text.char_indices() {
        let index = index + offset;
        let contains = |ranges: &[Range<usize>]| {
            ranges
                .get(ranges.partition_point(|range| range.end <= index))
                .is_some_and(|range| range.contains(&index))
        };
        let bold = (default_bold || contains(&emphasis.bold)) && !contains(&emphasis.regular);
        let flags = u16::from(bold)
            | (u16::from(contains(&emphasis.italic)) << 1)
            | (u16::from(contains(underlines)) << 2);
        let run_size = sizes
            .get(sizes.partition_point(|(range, _)| range.end <= index))
            .filter(|(range, _)| range.contains(&index))
            .map_or(size, |(_, size)| (size / 100) as u16);
        let color = colors
            .get(colors.partition_point(|(range, _)| range.end <= index))
            .filter(|(range, _)| range.contains(&index))
            .map(|(_, color)| *color);
        let baseline = baselines
            .get(baselines.partition_point(|(range, _)| range.end <= index))
            .filter(|(range, _)| range.contains(&index))
            .map_or(0, |(_, baseline)| (baseline / 1000) as i16);
        let style = CharacterStyle {
            flags,
            size: run_size,
            color,
            baseline,
            typefaces: emphasis.typefaces.each_ref().map(|faces| {
                faces
                    .get(faces.partition_point(|(range, _)| range.end <= index))
                    .filter(|(range, _)| range.contains(&index))
                    .and_then(|(_, name)| fonts.get(name.as_str()).copied())
            }),
        };
        if style != previous && count != 0 {
            append_run(output, count, previous);
            count = 0;
        }
        previous = style;
        count += ch.len_utf16() as u32;
    }
    append_run(output, count + 1, previous);
    Ok(())
}

pub(super) const NOTES_SIZE: [i16; 2] = [4896, 6336];

pub(super) fn notes_placeholders(master: bool, notes: &str) -> Result<Vec<(u16, Vec<u8>)>> {
    let [width, height] = NOTES_SIZE;
    let left = width / 12;
    let right = width - left;
    Ok(vec![
        text_shape(
            TextFrame {
                bounds: [left, height / 12, right, height / 2],
                ..TextFrame::default()
            },
            4,
            "",
            Some((0, if master { 5 } else { 11 })),
            (&[], &[]),
            None,
        )?,
        text_shape(
            TextFrame {
                bounds: [left, height / 2, right, height - height / 12],
                ..TextFrame::default()
            },
            2,
            notes,
            Some((1, if master { 6 } else { 12 })),
            (&[], &[]),
            None,
        )?,
    ])
}

pub(super) fn master_placeholders(
    title: [i16; 4],
    body: [i16; 4],
    width: i16,
    height: i16,
) -> Result<Vec<(u16, Vec<u8>)>> {
    let [left, top, right, bottom] = [width / 20, height - height / 12, width - width / 20, height];
    let third = (right - left) / 3;
    [
        (1, title),
        (2, body),
        (7, [left, top, left + third, bottom]),
        (9, [left + third, top, right - third, bottom]),
        (8, [right - third, top, right, bottom]),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (kind, bounds))| {
        text_shape(
            TextFrame {
                bounds,
                ..TextFrame::default()
            },
            u32::from(index != 0),
            "",
            Some((index as u32, kind)),
            (&[], &[]),
            None,
        )
    })
    .collect()
}

pub(super) struct Drawing<'a> {
    pub id: u16,
    pub bounds: [i32; 4],
    pub background: [u8; 3],
    pub shapes: &'a [(u16, Vec<u8>)],
}

impl Drawing<'_> {
    fn count(&self) -> Result<u32> {
        if !(1..=0xffe).contains(&self.id) || self.shapes.len() > 1022 {
            return Err("ppt の描画 ID または図形数が範囲外です".into());
        }
        Ok(self.shapes.len() as u32 + 2)
    }

    fn base(&self) -> u32 {
        u32::from(self.id) << 10
    }

    pub fn append(&self, output: &mut Vec<u8>) -> Result<()> {
        let count = self.count()?;
        let mut drawing = Vec::new();
        let info = [count.to_le_bytes(), (self.base() + count - 1).to_le_bytes()].concat();
        append(&mut drawing, 0xf008, self.id << 4, &info)?;

        let rect: Vec<_> = self.bounds.into_iter().flat_map(i32::to_le_bytes).collect();
        let mut root = Vec::new();
        append(&mut root, 0xf009, 1, &rect)?;
        shape_atom(&mut root, 0, self.base(), 0x0005)?;
        let mut group = Vec::new();
        append(&mut group, SP_CONTAINER, 0xf, &root)?;
        for (index, (shape_type, properties)) in self.shapes.iter().enumerate() {
            let mut child = Vec::new();
            shape_atom(
                &mut child,
                *shape_type,
                self.base() + index as u32 + 1,
                0x0a00, // fHaveAnchor | fHaveSpt
            )?;
            child.extend(properties);
            append(&mut group, SP_CONTAINER, 0xf, &child)?;
        }
        append(&mut drawing, 0xf003, 0xf, &group)?;

        let [r, g, b] = self.background;
        let mut background = Vec::new();
        shape_atom(&mut background, 0, self.base() + count - 1, 0x0400)?;
        let fill = [FILL_COLOR.to_le_bytes().as_slice(), &[r, g, b, 0]].concat();
        append(&mut background, 0xf00b, 0x13, &fill)?;
        append(&mut drawing, SP_CONTAINER, 0xf, &background)?;

        let mut container = Vec::new();
        append(&mut container, 0xf002, 0xf, &drawing)?;
        append(output, DRAWING, 0xf, &container)
    }
}

fn shape_atom(output: &mut Vec<u8>, shape_type: u16, id: u32, flags: u32) -> Result<()> {
    let data = [id.to_le_bytes(), flags.to_le_bytes()].concat();
    append(output, SP, (shape_type << 4) | 2, &data)
}

pub(super) fn append_group(output: &mut Vec<u8>, drawings: &[Drawing<'_>]) -> Result<()> {
    let mut group = Vec::new();
    let mut total = 0;
    let mut max = 0;
    let mut clusters = Vec::new();
    for (index, drawing) in drawings.iter().enumerate() {
        let count = drawing.count()?;
        if usize::from(drawing.id) != index + 1 {
            return Err("ppt の描画 ID が連続していません".into());
        }
        total += count;
        max = drawing.base() + count;
        clusters.extend(u32::from(drawing.id).to_le_bytes());
        clusters.extend(count.to_le_bytes());
    }
    let saved = drawings.len() as u32;
    let mut info: Vec<_> = [max, saved + 1, total, saved]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    info.extend(clusters);
    append(&mut group, 0xf006, 0, &info)?;
    let mut container = Vec::new();
    append(&mut container, 0xf000, 0xf, &group)?;
    append(output, DRAWING_GROUP, 0xf, &container)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::legacy::ppt::{Record, u32at};

    #[test]
    fn text_boxes_reopen_with_unicode_and_slide_coordinates() {
        use crate::formats::legacy::ppt::{TextBodies, drawing, drawing_text};

        let title = "日本語 中文 한국어 Tiếng Việt 👩‍💻";
        let body = "第一段\n第二段 🦀";
        let shapes = [
            text_box([120, 180, 5600, 680], true, title).unwrap(),
            text_box([240, 760, 5500, 3000], false, body).unwrap(),
        ];
        let mut bytes = Vec::new();
        Drawing {
            id: 1,
            bounds: [0, 0, 5760, 3240],
            background: [255; 3],
            shapes: &shapes,
        }
        .append(&mut bytes)
        .unwrap();
        let drawing = Record::at(&bytes, 0, DRAWING).unwrap();
        let mut text = TextBodies::default();
        drawing_text(
            drawing.data,
            0,
            false,
            (Default::default(), drawing::GroupTransform::IDENTITY),
            &mut text,
        )
        .unwrap();
        assert_eq!(text.bodies, [(0, title.to_owned()), (1, body.to_owned())]);
        assert_eq!(
            text.direct_properties[&0].anchor,
            Some([120, 180, 5480, 500])
        );
        assert_eq!(
            text.direct_properties[&1].anchor,
            Some([240, 760, 5260, 2240])
        );
        assert!(text_box([10, 20, 10, 30], false, "text").is_err());
        assert!(text_box([10, 20, 30, 40], false, "bad\0text").is_err());
    }

    #[test]
    fn text_styles_match_title_body_and_notes_and_count_utf16_units() {
        use crate::formats::legacy::ppt::u16at;
        let bounds = [10, 20, 3000, 1000];
        for (kind, size, bold) in [(0, 32, true), (1, 20, false), (2, 12, false)] {
            let (_, records) = text_shape(
                TextFrame {
                    bounds,
                    ..TextFrame::default()
                },
                kind,
                "🦀\n文",
                None,
                (&[], &[]),
                None,
            )
            .unwrap();
            let mut tail = records.as_slice();
            Record::take(&mut tail).unwrap();
            Record::take(&mut tail).unwrap();
            let textbox = Record::take(&mut tail).unwrap();
            let mut tail = textbox.data;
            Record::take(&mut tail).unwrap();
            Record::take(&mut tail).unwrap();
            let style = Record::take(&mut tail).unwrap();
            assert_eq!(style.kind, STYLE_TEXT_PROP);
            assert_eq!(u32at(style.data, 0).unwrap(), 5);
            assert_eq!(u32at(style.data, 10).unwrap(), 5);
            assert_eq!(
                u32at(style.data, 14).unwrap(),
                0x0002_0000 | u32::from(bold)
            );
            assert_eq!(u16at(style.data, style.data.len() - 2).unwrap(), size);
            assert!(tail.is_empty());
        }
    }

    #[test]
    fn drawing_group_matches_child_drawing_ids_and_shape_counts() {
        let make_drawing = |id| Drawing {
            id,
            bounds: [0, 0, 5760, 3240],
            background: [255; 3],
            shapes: &[],
        };
        let mut bytes = Vec::new();
        append_group(&mut bytes, &[make_drawing(1), make_drawing(2)]).unwrap();
        make_drawing(2).append(&mut bytes).unwrap();
        let mut tail = bytes.as_slice();
        let group = Record::take(&mut tail).unwrap();
        let container = Record::at(group.data, 0, 0xf000).unwrap();
        let info = Record::at(container.data, 0, 0xf006).unwrap();
        assert_eq!(
            (0..8)
                .map(|i| u32at(info.data, i * 4).unwrap())
                .collect::<Vec<_>>(),
            [2050, 3, 4, 2, 1, 2, 2, 2]
        );
        let drawing = Record::take(&mut tail).unwrap();
        let container = Record::at(drawing.data, 0, 0xf002).unwrap();
        let info = Record::at(container.data, 0, 0xf008).unwrap();
        assert_eq!(info.options, 2 << 4);
        assert_eq!(u32at(info.data, 0).unwrap(), 2);
        assert_eq!(u32at(info.data, 4).unwrap(), 2049);
        assert!(tail.is_empty());
    }
}
