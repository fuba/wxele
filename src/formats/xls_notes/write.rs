use crate::formats::{legacy::record, xls_fonts};
use crate::{Result, model::*};

const LIMIT: usize = 8224;

#[derive(Default)]
pub(in crate::formats) struct Writer {
    clusters: Vec<(u32, u32)>,
    drawings: u16,
    shapes: u32,
    last_id: u32,
    images: Vec<(std::sync::Arc<Vec<u8>>, u32)>,
    image_ids: std::collections::HashMap<std::sync::Arc<Vec<u8>>, u32>,
}

fn words(values: impl IntoIterator<Item = u16>) -> Vec<u8> {
    values.into_iter().flat_map(u16::to_le_bytes).collect()
}

fn dwords(values: impl IntoIterator<Item = u32>) -> Vec<u8> {
    values.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn header(version: u16, kind: u16, length: usize) -> Vec<u8> {
    let mut data = words([version, kind]);
    data.extend((length as u32).to_le_bytes());
    data
}

fn art(version: u16, kind: u16, payload: &[u8]) -> Vec<u8> {
    let mut data = header(version, kind, payload.len());
    data.extend(payload);
    data
}

impl Writer {
    pub(in crate::formats) fn global(&self, out: &mut Vec<u8>) -> Result<()> {
        if self.drawings == 0 {
            return Ok(());
        }
        let mut drawing_group = dwords([
            self.last_id + 1,
            self.clusters.len() as u32 + 1,
            self.shapes,
            u32::from(self.drawings),
        ]);
        for &(drawing, count) in &self.clusters {
            drawing_group.extend(dwords([drawing, count]));
        }
        let mut group = art(0, 0xf006, &drawing_group);
        if !self.images.is_empty() {
            let mut store = Vec::new();
            for (image, refs) in &self.images {
                store.extend(crate::formats::xls_print::header_pictures::write::blip(image, *refs)?);
            }
            group.extend(art((self.images.len() as u16) << 4 | 0xf, 0xf001, &store));
        }
        let data = art(0xf, 0xf000, &group);
        for (index, chunk) in data.chunks(LIMIT).enumerate() {
            record(if index == 0 { 0x00eb } else { 0x003c }, chunk, out);
        }
        Ok(())
    }

    fn picture_shape(&mut self, sheet: &Sheet, picture: &Picture, id: u32) -> Result<Vec<u8>> {
        if picture.grayscale == Some(true) || picture.color_pipeline.is_some()
            || !picture.alpha_effects.is_empty() || !picture.alpha_multipliers.is_empty()
            || !picture.bilevel_thresholds.is_empty()
        {
            return Err("画像の色・透明度の効果を保持するには XLSX で保存してください".into());
        }
        let index = if let Some(&index) = self.image_ids.get(&picture.data) {
            self.images[index as usize - 1].1 += 1;
            index
        } else {
            if self.images.len() >= 4095 {
                return Err("XLS の画像数が上限を超えています".into());
            }
            crate::pictures::dimensions(&picture.data)?;
            self.images.push((picture.data.clone(), 1));
            let index = self.images.len() as u32;
            self.image_ids.insert(picture.data.clone(), index);
            index
        };
        let flags = 0xa00 | u32::from(picture.flip_horizontal) << 6
            | u32::from(picture.flip_vertical) << 7;
        let mut shape = art(0x4b2, 0xf00a, &dwords([id, flags]));
        let name: Vec<_> = picture.name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let mut props = Vec::new();
        let mut property = |key: u16, value: u32| {
            props.extend(key.to_le_bytes());
            props.extend(value.to_le_bytes());
        };
        if !picture.rotation.is_finite() || picture.crop.iter().any(|v| !v.is_finite() || v.abs() >= 32768.) {
            return Err("XLS の画像の回転・トリミングが不正です".into());
        }
        if picture.rotation != 0. {
            property(4, (picture.rotation.rem_euclid(360.) * 65536.).round() as u32);
        }
        for (key, side) in (256..=259).zip([1, 3, 0, 2]) {
            if picture.crop[side] != 0. {
                property(key, (picture.crop[side] * 65536.).round() as i32 as u32);
            }
        }
        property(0x4104, index);
        property(0x8380, name.len() as u32);
        property(0x03bf, 0x0002_0000 | (u32::from(picture.hidden) << 1));
        let count = props.len() as u16 / 6;
        props.extend(name);
        shape.extend(art((count << 4) | 3, 0xf00b, &props));
        let points = crate::formats::xls_charts::embedded_anchor(sheet, picture.anchor.clone())?;
        let mut anchor = client_anchor(sheet, points)?;
        anchor[0] = match picture.anchor {
            DrawingAnchor::TwoCell { .. } => 0,
            DrawingAnchor::OneCell { .. } => 2,
            DrawingAnchor::Absolute { .. } => 3,
        };
        if super::sheet_anchor(&anchor, sheet).is_none() {
            return Err("画像の配置を XLS の精度で表現できません".into());
        }
        shape.extend(art(0, 0xf010, &anchor));
        shape.extend(art(0, 0xf011, &[]));
        let result = art(0xf, 0xf004, &shape);
        if result.len() > LIMIT - 128 {
            return Err("XLS の画像名が長すぎます".into());
        }
        Ok(result)
    }

    pub(in crate::formats) fn sheet(
        &mut self,
        sheet: &Sheet,
        fonts: &mut xls_fonts::Writer,
        charts: &[crate::formats::xls_charts::EmbeddedChart],
        out: &mut Vec<u8>,
    ) -> Result<()> {
        if sheet.legacy_notes.is_empty() && charts.is_empty() && sheet.pictures.is_empty() {
            return super::super::xls_print::write_header_pictures(&sheet.xls_header_pictures, out);
        }
        let count = u16::try_from(sheet.legacy_notes.len() + charts.len() + sheet.pictures.len())
            .map_err(|_| "XLS の描画オブジェクト数が上限を超えています")?;
        if self.drawings >= 0xffe {
            return Err("XLS の注釈付きシート数が上限を超えています".into());
        }
        self.drawings += 1;
        let shape_count = u32::from(count) + 1;
        let first = (self.clusters.len() as u32 + 1) * 1024;
        self.last_id = first + shape_count - 1;
        self.shapes += shape_count;
        let mut remaining = shape_count;
        while remaining > 0 {
            self.clusters
                .push((u32::from(self.drawings), remaining.min(1024)));
            remaining = remaining.saturating_sub(1024);
        }

        let mut root = art(1, 0xf009, &[0; 16]);
        root.extend(art(2, 0xf00a, &dwords([first, 5])));
        let root = art(0xf, 0xf004, &root);
        let drawing = art(
            self.drawings << 4,
            0xf008,
            &dwords([shape_count, self.last_id]),
        );
        let textbox = art(0, 0xf00d, &[]);
        let mut shapes = Vec::with_capacity(usize::from(count));
        let mut metadata = Vec::new();
        for (index, (cell, note)) in sheet.legacy_notes.iter().enumerate() {
            let (row, column) = parse_address(cell)
                .filter(|(r, c)| (1..=65_536).contains(r) && (1..=256).contains(c))
                .ok_or("XLS 注釈のセル番地が不正です")?;
            let object = index as u16 + 1;
            let shape = shape(
                sheet,
                note,
                row,
                column,
                first + u32::from(object),
                textbox.len(),
            )?;
            shapes.push((shape, note));
            let author: Vec<_> = note.author.encode_utf16().collect();
            if author.len() > 54 {
                return Err("XLS の注釈作成者は UTF-16 で54文字以内です".into());
            }
            let mut data = words([
                (row - 1) as u16,
                (column - 1) as u16,
                u16::from(note.visible) << 1,
                object,
                author.len() as u16,
            ]);
            data.push(1);
            data.extend(words(author));
            data.push(0);
            record(0x001c, &data, &mut metadata);
        }
        let mut chart_shapes = Vec::with_capacity(charts.len());
        for (index, (points, _, _)) in charts.iter().enumerate() {
            let object = (sheet.legacy_notes.len() + index + 1) as u32;
            let mut payload = art(2, 0xf00a, &dwords([first + object, 0x0a00]));
            payload.extend(art(0, 0xf010, &client_anchor(sheet, *points)?));
            payload.extend(art(0, 0xf011, &[]));
            chart_shapes.push(art(0xf, 0xf004, &payload));
        }
        let mut pictures: Vec<_> = sheet.pictures.iter().collect();
        pictures.sort_by_key(|p| p.z_order);
        let mut picture_shapes = Vec::new();
        for (index, picture) in pictures.into_iter().enumerate() {
            let object = (sheet.legacy_notes.len() + charts.len() + index + 1) as u16;
            let shape = self.picture_shape(sheet, picture, first + u32::from(object))?;
            picture_shapes.push((object, picture.skip_print, shape));
        }
        let group_len = root.len()
            + picture_shapes.iter().map(|(_, _, shape)| shape.len()).sum::<usize>()
            + chart_shapes.iter().map(Vec::len).sum::<usize>()
            + shapes
                .iter()
                .map(|(shape, _)| shape.len() + textbox.len())
                .sum::<usize>();
        let mut prefix = header(0xf, 0xf002, drawing.len() + 8 + group_len);
        prefix.extend(drawing);
        prefix.extend(header(0xf, 0xf003, group_len));
        prefix.extend(root);
        let default_note_style = Style {
            size: crate::formats::xlsx::note_print_text_size(sheet.print.print_notes),
            color: [0; 3],
            ..Style::default()
        };
        for (index, (shape, note)) in shapes.into_iter().enumerate() {
            prefix.extend(shape);
            record(0x00ec, &prefix, out);
            prefix.clear();
            let flags = 0x4001 | (u16::from(!note.skip_print) << 4);
            let mut obj = words([0x15, 0x12, 0x19, index as u16 + 1, flags]);
            obj.resize(26, 0); // FtCmo and FtEnd
            record(0x005d, &obj, out);
            record(0x00ec, &textbox, out);
            text(note, &default_note_style, fonts, out)?;
        }
        for (index, (shape, (_, skip_print, records))) in
            chart_shapes.into_iter().zip(charts).enumerate()
        {
            prefix.extend(shape);
            record(0x00ec, &prefix, out);
            prefix.clear();
            let object = (sheet.legacy_notes.len() + index + 1) as u16;
            let flags = 0x4001 | (u16::from(!skip_print) << 4);
            let mut obj = words([0x15, 0x12, 5, object, flags]);
            obj.resize(26, 0);
            record(0x005d, &obj, out);
            out.extend(records);
        }
        for (object, skip_print, shape) in picture_shapes {
            prefix.extend(shape);
            record(0x00ec, &prefix, out);
            prefix.clear();
            let flags = 0x4001 | (u16::from(!skip_print) << 4);
            let mut obj = words([0x15, 0x12, 8, object, flags]);
            obj.resize(22, 0);
            // FtCf, FtPioGrbit (embedded picture, no link), FtEnd.
            obj.extend(words([7, 2, 0xffff, 8, 2, 1, 0, 0]));
            record(0x005d, &obj, out);
        }
        super::super::xls_print::write_header_pictures(&sheet.xls_header_pictures, out)?;
        out.extend(metadata);
        Ok(())
    }
}

fn shape(
    sheet: &Sheet,
    note: &LegacyCellNote,
    row: u32,
    column: u32,
    id: u32,
    textbox_len: usize,
) -> Result<Vec<u8>> {
    let mut payload = art(0x0ca2, 0xf00a, &dwords([id, 0x0a00]));
    let mut props = Vec::new();
    let rgb = |[r, g, b]: [u8; 3]| u32::from_le_bytes([r, g, b, 0]);
    let mut property = |kind, value: u32| {
        props.extend(words([kind]));
        props.extend(value.to_le_bytes());
    };
    if let Some(insets) = note.appearance.insets {
        for (kind, points) in (0x81..=0x84).zip(insets) {
            let emu = (points * 12_700.).round();
            if !(0. ..=0x0132_f540 as f32).contains(&emu) {
                return Err("XLS 注釈の内側余白が範囲外です".into());
            }
            property(kind, emu as u32);
        }
    }
    if let Some(order) = note.appearance.reading_order {
        let value = match order {
            CellReadingOrder::LeftToRight => 0,
            CellReadingOrder::RightToLeft => 1,
            CellReadingOrder::Context => 2,
        };
        property(0x8b, value);
    }
    if let Some(fill) = note.appearance.fill {
        property(0x181, rgb(fill));
    }
    property(
        0x1bf,
        0x0010_0000 | (u32::from(note.appearance.fill.is_some()) << 4),
    );
    if let Some((stroke, width)) = note.appearance.stroke {
        property(0x1c0, rgb(stroke));
        property(0x1cb, (width * 12_700.).round() as u32);
    }
    property(
        0x1ff,
        0x0008_0000 | (u32::from(note.appearance.stroke.is_some()) << 3),
    );
    // Keep OfficeArt visibility in sync with the NoteSh fShow flag.
    property(0x03bf, 0x0002_0000 | (u32::from(!note.visible) << 1));
    payload.extend(art(((props.len() / 6) as u16) << 4 | 3, 0xf00b, &props));

    let DrawingAnchor::TwoCell { from, to } = note.drawing_anchor(row.min(65_532), column.min(253))
    else {
        return Err("XLS 注釈のアンカー形式が不正です".into());
    };
    let anchor = client_anchor(sheet, [from, to])?;
    payload.extend(art(0, 0xf010, &anchor));
    payload.extend(art(0, 0xf011, &[]));
    let mut shape = header(0xf, 0xf004, payload.len() + textbox_len);
    shape.extend(payload);
    Ok(shape)
}

// BIFF drawing anchors use fractions of the containing column and row.
fn client_anchor(sheet: &Sheet, points: [AnchorPoint; 2]) -> Result<Vec<u8>> {
    let mut anchor = words([0]);
    for point in points {
        if !(1..=65_536).contains(&point.row) || !(1..=256).contains(&point.column) {
            return Err("XLS 注釈のアンカーがシートの範囲外です".into());
        }
        let fraction = |offset: f32, size: f32, scale: f32| -> Result<u16> {
            if size == 0. && offset == 0. {
                return Ok(0);
            }
            let value = (offset / size * scale).round();
            if !(f32::from(i16::MIN)..=f32::from(i16::MAX)).contains(&value) {
                return Err("XLS 注釈のアンカーのオフセットが不正です".into());
            }
            Ok(value as i16 as u16)
        };
        anchor.extend(words([
            (point.column - 1) as u16,
            fraction(
                point.x_offset,
                sheet.stored_column_width(point.column),
                1024.,
            )?,
            (point.row - 1) as u16,
            fraction(point.y_offset, sheet.row_height(point.row), 256.)?,
        ]));
    }
    Ok(anchor)
}

fn text(
    note: &LegacyCellNote,
    default_style: &Style,
    fonts: &mut xls_fonts::Writer,
    out: &mut Vec<u8>,
) -> Result<()> {
    let units: Vec<_> = note.text.encode_utf16().collect();
    let count = u16::try_from(units.len()).map_err(|_| "XLS 注釈本文が長すぎます")?;
    let mut runs = Vec::new();
    if count != 0 {
        let mut start = 0;
        for (segment, run) in note.text_runs() {
            let font = if let Some(run) = run {
                fonts.note_font(&run.style, run.script)?
            } else {
                fonts.note_font(default_style, 0)?
            };
            runs.extend(words([start, font, 0, 0]));
            start += segment.encode_utf16().count() as u16;
        }
        runs.extend(words([count, 0, 0, 0]));
    }
    let run_size = u16::try_from(runs.len()).map_err(|_| "XLS 注釈の書式範囲が多すぎます")?;
    let mut txo = vec![0; 18];
    let horizontal = match note
        .alignment
        .horizontal
        .unwrap_or(ParagraphAlignment::Left)
    {
        ParagraphAlignment::Left => 1,
        ParagraphAlignment::Center => 2,
        ParagraphAlignment::Right => 3,
        ParagraphAlignment::Justify => 4,
        ParagraphAlignment::Distributed => 7,
    };
    let vertical = match note.alignment.vertical {
        NoteVerticalAlignment::Top => 1,
        NoteVerticalAlignment::Center => 2,
        NoteVerticalAlignment::Bottom => 3,
        NoteVerticalAlignment::Justify => 4,
        NoteVerticalAlignment::Distributed => 7,
    };
    let flags = 0x0200_u16 | horizontal << 1 | vertical << 4;
    txo[..2].copy_from_slice(&flags.to_le_bytes());
    let orientation = match note.alignment.orientation {
        NoteTextOrientation::Stacked => NoteTextOrientation::Vertical,
        other => other,
    };
    txo[2..4].copy_from_slice(&(orientation as u16).to_le_bytes());
    txo[10..12].copy_from_slice(&count.to_le_bytes());
    txo[12..14].copy_from_slice(&run_size.to_le_bytes());
    record(0x01b6, &txo, out);
    let mut remaining = units.as_slice();
    while !remaining.is_empty() {
        let mut end = remaining.len().min((LIMIT - 1) / 2);
        if end < remaining.len() && (0xd800..=0xdbff).contains(&remaining[end - 1]) {
            end -= 1;
        }
        let (chunk, rest) = remaining.split_at(end);
        let mut data = vec![1];
        data.extend(words(chunk.iter().copied()));
        record(0x003c, &data, out);
        remaining = rest;
    }
    for chunk in runs.chunks(LIMIT) {
        record(0x003c, chunk, out);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::xls_print::next;

    #[test]
    fn hidden_note_and_utf16_boundary_are_written_to_biff() {
        let mut sheet = Sheet::new("Notes");
        let text = format!("{}🦀末尾", "a".repeat((LIMIT - 1) / 2 - 1));
        sheet.legacy_notes.insert(
            "A1".into(),
            LegacyCellNote {
                alignment: Default::default(),
                author: "作者".into(),
                text: text.clone(),
                visible: false,
                anchor: None,
                runs: Vec::new(),
                appearance: LegacyNoteAppearance::default(),
                skip_print: true,
            },
        );
        let mut fonts = xls_fonts::Writer::new(&Document::new(Kind::Spreadsheet)).unwrap();
        let mut bytes = Vec::new();
        Writer::default()
            .sheet(&sheet, &mut fonts, &[], &mut bytes)
            .unwrap();
        let mut pos = 0;
        let (id, drawing) = next(&bytes, &mut pos).unwrap();
        assert_eq!(id, 0x00ec);
        assert!(drawing.windows(6).any(|w| w == [0xbf, 3, 2, 0, 2, 0]));
        let (id, object) = next(&bytes, &mut pos).unwrap();
        assert_eq!(id, 0x005d);
        assert_eq!(object[8] & 0x10, 0);
        for id in [0x00ec, 0x01b6] {
            assert_eq!(next(&bytes, &mut pos).unwrap().0, id);
        }
        let read_text = |pos: &mut usize| {
            let (id, data) = next(&bytes, pos).unwrap();
            assert_eq!(id, 0x003c);
            assert_eq!(data[0], 1);
            String::from_utf16(
                &data[1..]
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        };
        let first = read_text(&mut pos);
        let second = read_text(&mut pos);
        assert!(second.starts_with('🦀'));
        assert_eq!(first + &second, text);
        assert_eq!(next(&bytes, &mut pos).unwrap().0, 0x003c);
        let (id, data) = next(&bytes, &mut pos).unwrap();
        assert_eq!(id, 0x001c);
        assert_eq!(&data[4..6], &[0, 0]);
    }

    #[test]
    fn nonprinting_visible_note_survives_biff_and_xlsx() {
        use crate::{
            formats::xlsx,
            layout::{self, TextEngine},
        };
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        let alignment = NoteTextAlignment {
            horizontal: Some(ParagraphAlignment::Right),
            vertical: NoteVerticalAlignment::Bottom,
            orientation: NoteTextOrientation::Horizontal,
        };
        let insets = Some([4., 6., 12., 8.]);
        let reading_order = Some(CellReadingOrder::RightToLeft);
        sheet.print.print_notes = PrintNotes::AsDisplayed;
        sheet.legacy_notes.insert(
            "A1".into(),
            LegacyCellNote {
                alignment,
                author: "作者".into(),
                text: "非印刷 אבג".into(),
                visible: true,
                anchor: None,
                runs: Vec::new(),
                appearance: LegacyNoteAppearance {
                    insets,
                    reading_order,
                    ..Default::default()
                },
                skip_print: true,
            },
        );

        let mut bytes = Vec::new();
        let mut fonts = xls_fonts::Writer::new(&Document::new(Kind::Spreadsheet)).unwrap();
        Writer::default()
            .sheet(sheet, &mut fonts, &[], &mut bytes)
            .unwrap();
        let mut parser = super::super::Notes::default();
        let mut pos = 0;
        while pos < bytes.len() {
            let (id, data) = next(&bytes, &mut pos).unwrap();
            parser.record(id, data, &bytes, &mut pos).unwrap();
        }
        sheet.legacy_notes = parser.finish(sheet, &xls_fonts::Fonts::default()).unwrap();
        assert!(sheet.legacy_notes["A1"].visible);
        assert!(sheet.legacy_notes["A1"].skip_print);
        assert_eq!(sheet.legacy_notes["A1"].alignment, alignment);
        assert_eq!(sheet.legacy_notes["A1"].appearance.insets, insets);
        assert_eq!(
            sheet.legacy_notes["A1"].appearance.reading_order,
            reading_order
        );
        let package = xlsx::write(&doc).unwrap();
        let vml = package.get("xl/drawings/wxele-notes1.vml").unwrap();
        assert_eq!(
            vml.child("shape")
                .unwrap()
                .child("textbox")
                .unwrap()
                .attr("style"),
            Some("direction:rtl")
        );
        assert_eq!(
            vml.child("shape")
                .unwrap()
                .child("textbox")
                .unwrap()
                .attr("inset"),
            Some("4pt, 6pt, 12pt, 8pt")
        );
        let data = vml.child("shape").unwrap().child("ClientData").unwrap();
        assert!(data.child("Visible").is_some());
        assert_eq!(data.child("PrintObject").unwrap().text(), "False");
        assert_eq!(data.child("TextHAlign").unwrap().text(), "Right");
        assert_eq!(data.child("TextVAlign").unwrap().text(), "Bottom");

        let mut printable = doc.clone();
        let mut position = |alignment, insets| {
            let Content::Sheets(sheets) = &mut printable.content else {
                unreachable!()
            };
            let note = sheets[0].legacy_notes.get_mut("A1").unwrap();
            note.skip_print = false;
            note.alignment = alignment;
            note.appearance.insets = insets;
            let pages = layout::pages(&printable, &mut TextEngine::default()).unwrap();
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) if glyph.unicode == "作" => {
                        Some([glyph.x, glyph.y])
                    }
                    _ => None,
                })
                .unwrap()
        };
        let [left, top] = position(NoteTextAlignment::default(), None);
        let [right, bottom] = position(alignment, None);
        assert!(right > left && bottom > top);
        let [inset_right, inset_bottom] = position(alignment, insets);
        assert!((right - inset_right - 9.).abs() < 0.02);
        assert!((bottom - inset_bottom - 5.).abs() < 0.02);
        let pages = layout::pages(&printable, &mut TextEngine::default()).unwrap();
        let glyph_x = |text: &str| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph_x("非") > glyph_x("א"));

        for (orientation, angle) in [
            (NoteTextOrientation::Vertical, 0.),
            (NoteTextOrientation::Counterclockwise, 270.),
            (NoteTextOrientation::Clockwise, 90.),
        ] {
            let Content::Sheets(sheets) = &mut printable.content else {
                unreachable!()
            };
            let sheet = &mut sheets[0];
            sheet
                .legacy_notes
                .get_mut("A1")
                .unwrap()
                .alignment
                .orientation = orientation;
            let mut bytes = Vec::new();
            Writer::default()
                .sheet(sheet, &mut fonts, &[], &mut bytes)
                .unwrap();
            let mut parser = super::super::Notes::default();
            let mut pos = 0;
            while pos < bytes.len() {
                let (id, data) = next(&bytes, &mut pos).unwrap();
                parser.record(id, data, &bytes, &mut pos).unwrap();
            }
            sheet.legacy_notes = parser.finish(sheet, &xls_fonts::Fonts::default()).unwrap();
            assert_eq!(sheet.legacy_notes["A1"].alignment.orientation, orientation);
            let pages = layout::pages(&printable, &mut TextEngine::default()).unwrap();
            assert!(pages[0].draws.iter().any(|draw| matches!(
                draw, layout::Draw::Glyph(glyph)
                    if glyph.unicode == "非" && glyph.rotation == angle
            )));
            if orientation != NoteTextOrientation::Clockwise {
                let reopened = xlsx::read(xlsx::write(&printable).unwrap()).unwrap();
                let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
                assert!(pages[0].draws.iter().any(|draw| matches!(
                    draw, layout::Draw::Glyph(glyph)
                        if glyph.unicode == "非" && glyph.rotation == angle
                )));
            }
        }

        let reopened = xlsx::read(package).unwrap();
        for mut doc in [doc, reopened] {
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 1);
            assert!(
                !pages[0]
                    .draws
                    .iter()
                    .any(|draw| matches!(draw, layout::Draw::Glyph(_)))
            );
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].print.print_notes = PrintNotes::AtEnd;
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 1);
            assert!(
                pages[0]
                    .draws
                    .iter()
                    .any(|draw| matches!(draw, layout::Draw::Glyph(_)))
            );
        }
    }
}
