//! BIFF8 cell notes link NoteSh metadata to an Obj and its TxO text.
mod write;
pub(super) use write::Writer;

use super::xls_print::{next, word};
use crate::{
    Result,
    model::{
        AnchorPoint, CellReadingOrder, DrawingAnchor, LegacyCellNote, LegacyNoteAppearance,
        LegacyNoteRun, NoteTextAlignment, NoteTextOrientation, NoteVerticalAlignment,
        ParagraphAlignment, Sheet,
    },
};
use std::collections::BTreeMap;

struct NoteBody {
    text: String,
    runs: Vec<(usize, u16)>,
    alignment: NoteTextAlignment,
}

#[derive(Default)]
pub(super) struct Notes {
    pending: Option<u16>,
    pub(super) drawing: Vec<u8>,
    pub(super) picture_objects: BTreeMap<usize, bool>,
    pub(super) unsupported_picture_object: bool,
    drawing_continues: bool,
    drawing_objects: BTreeMap<usize, u16>,
    bodies: BTreeMap<u16, NoteBody>,
    nonprinting: std::collections::BTreeSet<u16>,
    cells: Vec<(u32, u32, u16, bool, String)>,
}

impl Notes {
    pub(super) fn record(
        &mut self,
        id: u16,
        data: &[u8],
        workbook: &[u8],
        pos: &mut usize,
    ) -> Result<()> {
        let follows_drawing = std::mem::replace(&mut self.drawing_continues, false);
        match id {
            0x00ec | 0x003c if id == 0x00ec || follows_drawing => {
                self.drawing.extend_from_slice(data);
                self.drawing_continues = true;
            }
            0x005d => {
                self.pending = None;
                if data.starts_with(&[0x15, 0, 0x12, 0, 8, 0]) {
                    // A linked or embedded OLE object can carry a preview bitmap.
                    // Rendering the preview does not preserve the object's data.
                    let simple = data.len() == 38
                        && data[22..26] == [7, 0, 2, 0]
                        && data[28..32] == [8, 0, 2, 0]
                        && word(data, 32)? & !1 == 0
                        && data[34..] == [0; 4];
                    let old = self.picture_objects.insert(self.drawing.len(), word(data, 8)? & 0x10 == 0);
                    self.unsupported_picture_object |= !simple || !follows_drawing || old.is_some();
                }
                if data.starts_with(&[0x15, 0, 0x12, 0, 0x19, 0]) {
                    let object = word(data, 6)?;
                    self.pending = Some(object);
                    if word(data, 8)? & 0x10 == 0 {
                        self.nonprinting.insert(object);
                    }
                    if follows_drawing {
                        self.drawing_objects.insert(self.drawing.len(), object);
                    }
                }
            }
            0x01b6 => {
                if let Some(object) = self.pending.take() {
                    let mut remaining = usize::from(word(data, 10)?);
                    let mut units = Vec::with_capacity(remaining);
                    while remaining != 0 {
                        let (kind, chunk) = next(workbook, pos)?;
                        if kind != 0x003c {
                            return Err("xls 注釈の文字列が途中で切れています".into());
                        }
                        let count = append_units(chunk, &mut units)?;
                        if count == 0 || count > remaining {
                            return Err("xls 注釈の文字数が不正です".into());
                        }
                        remaining -= count;
                    }
                    let mut body = read_runs(&units, usize::from(word(data, 12)?), workbook, pos)?;
                    let flags = word(data, 0)?;
                    body.alignment = NoteTextAlignment {
                        orientation: match word(data, 2)? {
                            1 => NoteTextOrientation::Vertical,
                            2 => NoteTextOrientation::Counterclockwise,
                            3 => NoteTextOrientation::Clockwise,
                            _ => NoteTextOrientation::Horizontal,
                        },
                        horizontal: match (flags >> 1) & 7 {
                            1 => Some(ParagraphAlignment::Left),
                            2 => Some(ParagraphAlignment::Center),
                            3 => Some(ParagraphAlignment::Right),
                            4 => Some(ParagraphAlignment::Justify),
                            7 => Some(ParagraphAlignment::Distributed),
                            _ => None,
                        },
                        vertical: match (flags >> 4) & 7 {
                            2 => NoteVerticalAlignment::Center,
                            3 => NoteVerticalAlignment::Bottom,
                            4 => NoteVerticalAlignment::Justify,
                            7 => NoteVerticalAlignment::Distributed,
                            _ => NoteVerticalAlignment::Top,
                        },
                    };
                    if self.bodies.insert(object, body).is_some() {
                        return Err("xls 注釈の図形 ID が重複しています".into());
                    }
                }
            }
            0x001c => {
                let row = u32::from(word(data, 0)?) + 1;
                let col = u32::from(word(data, 2)?) + 1;
                let visible = word(data, 4)? & 2 != 0;
                let object = word(data, 6)?;
                let count = usize::from(word(data, 8)?);
                let author = if count == 0 {
                    String::new()
                } else {
                    let flags = *data.get(10).ok_or("xls 注釈の作成者が切れています")?;
                    let end = 11 + count * if flags & 1 == 0 { 1 } else { 2 };
                    let mut units = Vec::with_capacity(count);
                    append_units(
                        data.get(10..end).ok_or("xls 注釈の作成者が切れています")?,
                        &mut units,
                    )?;
                    String::from_utf16_lossy(&units)
                };
                if col > 256 {
                    return Err("xls 注釈の列番号が不正です".into());
                }
                self.cells.push((row, col, object, visible, author));
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        sheet: &Sheet,
        fonts: &super::xls_fonts::Fonts,
    ) -> Result<BTreeMap<String, LegacyCellNote>> {
        let mut anchors = BTreeMap::new();
        if !self.drawing_objects.is_empty() {
            collect_shapes(
                &self.drawing,
                0,
                0,
                &self.drawing_objects,
                &mut anchors,
                (sheet, fonts),
            );
        }
        let mut notes = BTreeMap::new();
        for (row, col, object, visible, author) in self.cells {
            let body = self
                .bodies
                .remove(&object)
                .ok_or("xls 注釈の本文が見つかりません")?;
            let shape = anchors.remove(&object).unwrap_or_default();
            if notes
                .insert(
                    crate::model::address(row, col),
                    LegacyCellNote {
                        author,
                        text: body.text,
                        runs: body
                            .runs
                            .into_iter()
                            .map(|(start, font)| {
                                fonts
                                    .note_font(font, start)
                                    .unwrap_or_else(|| LegacyNoteRun {
                                        start,
                                        style: crate::model::Style {
                                            color: [0; 3],
                                            ..Default::default()
                                        },
                                        script: 0,
                                    })
                            })
                            .collect(),
                        visible,
                        anchor: shape.anchor,
                        appearance: shape.appearance,
                        skip_print: self.nonprinting.contains(&object),
                        alignment: body.alignment,
                    },
                )
                .is_some()
            {
                return Err("xls の同じセルに複数の注釈があります".into());
            }
        }
        Ok(notes)
    }
}

fn read_runs(units: &[u16], count: usize, workbook: &[u8], pos: &mut usize) -> Result<NoteBody> {
    let mut text = String::new();
    let mut offsets = vec![None; units.len() + 1];
    let mut index = 0;
    for ch in char::decode_utf16(units.iter().copied()) {
        let ch = ch.unwrap_or(char::REPLACEMENT_CHARACTER);
        offsets[index] = Some(text.len());
        index += ch.len_utf16();
        text.push(ch);
    }
    offsets[units.len()] = Some(text.len());
    let mut records = Vec::with_capacity(count);
    while records.len() < count {
        let (kind, bytes) = next(workbook, pos)?;
        if kind != 0x003c || bytes.is_empty() || bytes.len() > count - records.len() {
            return Err("xls 注釈の書式レコードが不正です".into());
        }
        records.extend_from_slice(bytes);
    }
    if !count.is_multiple_of(8) || (count != 0 && count < 16) {
        return Err("xls 注釈の書式レコードの長さが不正です".into());
    }
    let mut runs = Vec::new();
    let mut last = None;
    for run in records.chunks_exact(8).take((count / 8).saturating_sub(1)) {
        let index = usize::from(word(run, 0)?);
        if index > units.len() || last.is_some_and(|previous| index <= previous) {
            return Err("xls 注釈の書式位置が不正です".into());
        }
        last = Some(index);
        if index < units.len()
            && let Some(start) = offsets[index]
        {
            runs.push((start, word(run, 2)?));
        }
    }
    Ok(NoteBody {
        text,
        runs,
        alignment: NoteTextAlignment::default(),
    })
}

#[derive(Default)]
struct NoteShape {
    anchor: Option<DrawingAnchor>,
    appearance: LegacyNoteAppearance,
}

fn note_appearance(
    data: &[u8],
    count: usize,
    fonts: &super::xls_fonts::Fonts,
) -> LegacyNoteAppearance {
    let mut appearance = LegacyNoteAppearance::default();
    let Some(entries) = data.get(..count * 6) else {
        return appearance;
    };
    let color = |value: u32| {
        let [r, g, b, flags] = value.to_le_bytes();
        match flags {
            0 | 2 | 4 => Some([r, g, b]),
            1 => Some(fonts.color(usize::from(u16::from_le_bytes([r, g])))),
            _ => None,
        }
    };
    let mut fill_enabled = true;
    let mut stroke_enabled = true;
    let mut fill_type = 0;
    let (mut stroke_color, mut stroke_width) = ([0; 3], 0.75);
    for entry in entries.chunks_exact(6) {
        let property = u16::from_le_bytes([entry[0], entry[1]]);
        let value = u32::from_le_bytes(entry[2..].try_into().unwrap());
        match property {
            0x81..=0x84 if value <= 0x0132_f540 => {
                let insets = appearance.insets.get_or_insert([7.2, 3.6, 7.2, 3.6]);
                insets[usize::from(property - 0x81)] = value as f32 / 12_700.;
            }
            0x8b => {
                appearance.reading_order = match value {
                    0 => Some(CellReadingOrder::LeftToRight),
                    1 => Some(CellReadingOrder::RightToLeft),
                    2 => Some(CellReadingOrder::Context),
                    _ => None,
                }
            }
            0x180 => fill_type = value,
            0x181 => appearance.fill = color(value).or(appearance.fill),
            0x1bf if value & (1 << 20) != 0 => fill_enabled = value & (1 << 4) != 0,
            0x1c0 => stroke_color = color(value).unwrap_or(stroke_color),
            0x1cb if value <= 20_116_800 => stroke_width = value as f32 / 12_700.,
            0x1ff if value & (1 << 19) != 0 => stroke_enabled = value & (1 << 3) != 0,
            _ => {}
        }
    }
    if !fill_enabled {
        appearance.fill = None;
    } else if fill_type != 0 {
        appearance.fill = LegacyNoteAppearance::default().fill;
    }
    appearance.stroke =
        (stroke_enabled && stroke_width > 0.).then_some((stroke_color, stroke_width));
    appearance
}

// BIFF interleaves Obj/TxO with pieces of one OfficeArt stream. ClientData
// ends at the BIFF boundary immediately before its Obj.
fn collect_shapes(
    drawing: &[u8],
    offset: usize,
    depth: u8,
    objects: &BTreeMap<usize, u16>,
    anchors: &mut BTreeMap<u16, NoteShape>,
    context: (&Sheet, &super::xls_fonts::Fonts),
) {
    if depth >= 64 {
        return;
    }
    let mut pos = 0;
    let mut shape = NoteShape::default();
    while let Some(header) = drawing.get(pos..pos + 8) {
        let kind = u16::from_le_bytes([header[2], header[3]]);
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let start = pos + 8;
        let Some(end) = start.checked_add(size) else {
            return;
        };
        let Some(payload) = drawing.get(start..end) else {
            return;
        };
        if header[0] & 0xf == 0xf {
            collect_shapes(
                payload,
                offset + start,
                depth + 1,
                objects,
                anchors,
                context,
            );
        } else {
            match kind {
                0xf00b => {
                    let count = usize::from(u16::from_le_bytes([header[0], header[1]]) >> 4);
                    shape.appearance = note_appearance(payload, count, context.1);
                }
                0xf010 => shape.anchor = sheet_anchor(payload, context.0),
                0xf011 => {
                    let current = std::mem::take(&mut shape);
                    if let Some(object) = objects.get(&(offset + end)) {
                        anchors.insert(*object, current);
                    }
                }
                _ => {}
            }
        }
        pos = end;
    }
}

pub(super) fn drawing_anchors(
    drawing: &[u8],
    objects: &BTreeMap<usize, u16>,
    sheet: &Sheet,
) -> BTreeMap<u16, DrawingAnchor> {
    let mut shapes = BTreeMap::new();
    collect_shapes(
        drawing,
        0,
        0,
        objects,
        &mut shapes,
        (sheet, &super::xls_fonts::Fonts::default()),
    );
    shapes
        .into_iter()
        .filter_map(|(id, shape)| shape.anchor.map(|anchor| (id, anchor)))
        .collect()
}

pub(super) fn sheet_anchor(data: &[u8], sheet: &Sheet) -> Option<DrawingAnchor> {
    let point = |i| {
        let column = u32::from(word(data, i).ok()?) + 1;
        let row = u32::from(word(data, i + 4).ok()?) + 1;
        (column <= 256).then(|| AnchorPoint {
            column,
            row,
            x_offset: (word(data, i + 2).unwrap() as i16 as f32)
                * sheet.stored_column_width(column)
                / 1024.,
            y_offset: (word(data, i + 6).unwrap() as i16 as f32) * sheet.row_height(row) / 256.,
        })
    };
    if data.len() != 18 {
        return None;
    }
    let anchor = DrawingAnchor::TwoCell {
        from: point(2)?,
        to: point(10)?,
    };
    anchor.bounds(sheet).map(|_| anchor)
}

fn append_units(data: &[u8], units: &mut Vec<u16>) -> Result<usize> {
    match data.split_first() {
        Some((0, text)) => {
            units.extend(text.iter().copied().map(u16::from));
            Ok(text.len())
        }
        Some((1, text)) if text.len() % 2 == 0 => {
            units.extend(
                text.chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
            );
            Ok(text.len() / 2)
        }
        _ => Err("xls 注釈の Unicode 文字列が不正です".into()),
    }
}
