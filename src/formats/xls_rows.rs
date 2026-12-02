use crate::{Result, model::Sheet};
fn word(data: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        data.get(at..at + 2)
            .ok_or("xls 行寸法レコードが切れています")?
            .try_into()
            .unwrap(),
    ))
}
pub(super) fn read(id: u16, data: &[u8], sheet: &mut Sheet) -> Result<()> {
    if id == 0x225 {
        if data.len() != 4 {
            return Err("xls 既定行高の長さが不正です".into());
        }
        let flags = word(data, 0)?;
        let height = word(data, 2)?;
        sheet.default_rows_hidden = flags & 2 != 0;
        if height > 8179 || (height == 0 && !sheet.default_rows_hidden) {
            return Err("xls 既定行高が範囲外です".into());
        }
        sheet.default_row_height = height as f32 / 20.;
        sheet.default_row_height_custom = Some(flags & 1 != 0);
    } else {
        if data.len() != 16 {
            return Err("xls 行レコードの長さが不正です".into());
        }
        let row = word(data, 0)? as u32 + 1;
        let outline = data[12] & 7;
        if outline == 0 {
            sheet.row_outline_levels.remove(&row);
        } else {
            sheet.row_outline_levels.insert(row, outline);
        }
        if data[12] & 0x10 != 0 {
            sheet.collapsed_rows.insert(row);
        } else {
            sheet.collapsed_rows.remove(&row);
        }
        let height = word(data, 6)?;
        if !(2..=8192).contains(&height) {
            return Err("xls 行高が範囲外です".into());
        }
        sheet.heights.insert(row, height as f32 / 20.);
        if data[12] & 0x40 == 0 {
            sheet.automatic_row_heights.insert(row, height as f32 / 20.);
        } else {
            sheet.automatic_row_heights.remove(&row);
        }
        if data[12] & 0x20 != 0 {
            sheet.hidden_rows.insert(row);
        } else {
            sheet.hidden_rows.remove(&row);
        }
    }
    Ok(())
}
fn record(out: &mut Vec<u8>, id: u16, data: &[u8]) {
    out.extend(id.to_le_bytes());
    out.extend((data.len() as u16).to_le_bytes());
    out.extend(data);
}
fn twips(height: f32, min: u16, max: u16) -> Result<u16> {
    let n = (height * 20.).round();
    if !n.is_finite() || n < min as f32 || n > max as f32 {
        return Err("xls 行高が範囲外です".into());
    }
    Ok(n as u16)
}
pub(super) fn write_default(sheet: &Sheet, out: &mut Vec<u8>) -> Result<()> {
    let hidden_by_default = sheet.rows_hidden_by_default();
    let height = twips(
        sheet.default_row_height,
        u16::from(!hidden_by_default),
        8179,
    )?;
    let flags = u16::from(sheet.default_row_height_custom.unwrap_or(true))
        | (u16::from(hidden_by_default) << 1);
    let mut b = flags.to_le_bytes().to_vec();
    b.extend(height.to_le_bytes());
    record(out, 0x225, &b);
    Ok(())
}
pub(super) fn write_row(
    sheet: &Sheet,
    row: u32,
    first: Option<u32>,
    last: Option<u32>,
    out: &mut Vec<u8>,
    style: Option<u16>,
    show_phonetic: bool,
) -> Result<()> {
    if row == 0 || row > 65536 {
        return Err("xls 行位置が範囲外です".into());
    }
    let hidden = sheet.row_hidden(row);
    let explicit_height = sheet.heights.get(&row).copied();
    let mut height = explicit_height.unwrap_or(sheet.default_row_height);
    if hidden && (0. ..0.1).contains(&height) {
        height = sheet.default_row_height.max(0.1);
    }
    let height = twips(height, 2, 8192)?;
    let mut b = vec![0; 16];
    b[..2].copy_from_slice(&((row - 1) as u16).to_le_bytes());
    b[2..4].copy_from_slice(&(first.unwrap_or(1).saturating_sub(1) as u16).to_le_bytes());
    b[4..6].copy_from_slice(&(last.unwrap_or(0) as u16).to_le_bytes());
    b[6..8].copy_from_slice(&height.to_le_bytes());
    let manual_height = explicit_height.is_some()
        && explicit_height != sheet.automatic_row_heights.get(&row).copied();
    b[12] = (u8::from(manual_height) << 6)
        | (u8::from(hidden) << 5)
        | (u8::from(sheet.collapsed_rows.contains(&row)) << 4)
        | sheet
            .row_outline_levels
            .get(&row)
            .copied()
            .unwrap_or(0)
            .min(7);
    b[13] = 1;
    if let Some(index) = style {
        b[12] |= 0x80;
        b[14..16].copy_from_slice(&index.to_le_bytes());
    }
    b[15] |= u8::from(show_phonetic) << 6;
    record(out, 0x208, &b);
    Ok(())
}

#[test]
fn row_outlines_round_trip_between_xlsx_and_xls() {
    use crate::model::{Content, Document, Kind};
    use std::io::Read;
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    sheets[0].row_outline_levels.extend([(2, 1), (3, 2)]);
    sheets[0].hidden_rows.extend([2, 3]);
    sheets[0].collapsed_rows.insert(4);
    sheets[0].column_outline_levels.extend([(2, 7), (3, 5)]);
    sheets[0].hidden_columns.extend([2, 3]);
    sheets[0].collapsed_columns.insert(4);
    sheets[0].show_outline_symbols = false;
    sheets[0].outline_summary_below = false;
    sheets[0].outline_summary_right = false;
    sheets[0].outline_apply_styles = true;
    sheets[0].print.fit_width = true;
    let check = |book: &Document| {
        let Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].row_outline_levels, [(2, 1), (3, 2)].into());
        assert_eq!(sheets[0].hidden_rows, [2, 3].into());
        assert_eq!(sheets[0].collapsed_rows, [4].into());
        assert_eq!(sheets[0].column_outline_levels, [(2, 7), (3, 5)].into());
        assert!(!sheets[0].show_outline_symbols);
        assert!(!sheets[0].outline_summary_below);
        assert!(!sheets[0].outline_summary_right);
        assert!(sheets[0].outline_apply_styles);
        assert!(sheets[0].print.fit_width);
    };
    book = super::xlsx::read(super::xlsx::write(&book).unwrap()).unwrap();
    check(&book);
    let path = std::env::temp_dir().join(format!("wxele-row-outlines-{}.xls", std::process::id()));
    super::legacy::write_xls(&mut book, &path).unwrap();
    let mut bytes = Vec::new();
    cfb::open(&path)
        .unwrap()
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let mut offset = 0;
    loop {
        let id = word(&bytes, offset).unwrap();
        let len = usize::from(word(&bytes, offset + 2).unwrap());
        if id == 0x0080 {
            assert_eq!(
                &bytes[offset + 2..offset + 12],
                &[8, 0, 0, 0, 0, 0, 3, 0, 8, 0]
            );
            assert_eq!(word(&bytes, offset + 12).unwrap(), 0x0225);
            assert_eq!(word(&bytes, offset + 20).unwrap(), 0x0081);
            assert_eq!(word(&bytes, offset + 24).unwrap(), 0x01a1);
            break;
        }
        offset += 4 + len;
    }
    let mut reopened = super::legacy::read_xls(&path).unwrap();
    check(&reopened);
    check(&super::xlsx::read(super::xlsx::write(&reopened).unwrap()).unwrap());
    use crate::sheet_edit::{Action, Axis, apply};
    for axis in [Axis::Row, Axis::Column] {
        apply(&mut reopened, 0, axis, Action::Insert, 3, 1).unwrap();
    }
    super::legacy::write_xls(&mut reopened, &path).unwrap();
    let reopened = super::legacy::read_xls(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let sheet = &sheets[0];
    assert_eq!(sheet.row_outline_levels, [(2, 1), (3, 1), (4, 2)].into());
    assert_eq!(sheet.column_outline_levels, [(2, 7), (3, 5), (4, 5)].into());
    assert_eq!(sheet.hidden_rows, [2, 3, 4].into());
    assert_eq!(sheet.hidden_columns, [2, 3, 4].into());
    assert_eq!(sheet.collapsed_rows, [5].into());
    assert_eq!(sheet.collapsed_columns, [5].into());
}
