//! MS-XLS HLink and HLinkTooltip. Keep the moniker opaque and never resolve it.
use super::{legacy::record, xls_print::{next, word}};
use crate::{Result, model::{Sheet, XlsHyperlink}};

const LINK: u16 = 0x01b8;
const TIP: u16 = 0x0800;
const CONTINUE: u16 = 0x003c;

pub(super) fn read(id: u16, data: &[u8], stream: &[u8], pos: &mut usize, sheet: &mut Sheet) -> Result<()> {
    let offset: usize = if id == TIP {
        if word(data, 0)? != TIP { return Err("XLS のリンク説明が不正です".into()); }
        2
    } else {
        0
    };
    let coord = |i: usize| word(data, offset + i).map(|v| u32::from(v) + 1);
    let area = (coord(0)?, coord(4)?, coord(2)?, coord(6)?);
    if area.0 > area.2 || area.1 > area.3 || area.3 > 256 {
        return Err("XLS のリンク範囲が不正です".into());
    }
    if id == TIP {
        let link = sheet.xls_hyperlinks.iter_mut().rev()
            .find(|link| link.area == area && link.tooltip.is_none())
            .ok_or("XLS のリンク説明に対応するリンクがありません")?;
        link.tooltip = Some(data[10..].to_vec().into());
    } else {
        let mut continuation = Vec::new();
        while word(stream, *pos).ok() == Some(CONTINUE) {
            continuation.push(next(stream, pos)?.1.to_vec());
        }
        sheet.xls_hyperlinks.push(XlsHyperlink {
            area, payload: data[8..].to_vec().into(), continuation: continuation.into(), tooltip: None,
        });
    }
    Ok(())
}

pub(super) fn write(sheet: &Sheet, out: &mut Vec<u8>) -> Result<()> {
    let mut remaining = 128 * 1024 * 1024usize;
    let mut emit = |id, prefix: &[u8], body: &[u8]| -> Result<()> {
        let len = prefix.len() + body.len();
        if len > 8224 { return Err("XLS のリンクレコードが長すぎます".into()); }
        remaining = remaining.checked_sub(len + 4).ok_or("XLS のリンク容量を超えました")?;
        record(id, &[prefix, body].concat(), out);
        Ok(())
    };
    for link in &sheet.xls_hyperlinks {
        let (r, c, z, d) = link.area;
        if r == 0 || c == 0 || r > z || c > d || z > 65536 || d > 256 {
            return Err("XLS のリンク範囲が不正です".into());
        }
        let mut header = TIP.to_le_bytes().to_vec();
        for n in [r, z, c, d] { header.extend(((n - 1) as u16).to_le_bytes()); }
        emit(LINK, &header[2..], &link.payload)?;
        for part in link.continuation.iter() { emit(CONTINUE, &[], part)?; }
        if let Some(tip) = &link.tooltip { emit(TIP, &header, tip)?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{formats, model::*, sheet_clipboard::{move_range, sorting}, sheet_edit::{self, Action, Axis}};

    #[test]
    fn partial_link_moves_keep_untouched_cells_and_replace_covered_links() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "甲".into();
        sheet.ensure_cell(2, 1).input = "乙".into();
        for (area, marker) in [((1, 1, 3, 2), 1), ((6, 4, 7, 4), 2)] {
            sheet.xls_hyperlinks.push(XlsHyperlink {
                area, payload: vec![marker].into(), continuation: Default::default(), tooltip: None,
            });
        }
        move_range(&mut doc, 0, (1, 1, 2, 1), (5, 4)).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        let mut cells = std::collections::BTreeMap::new();
        for link in &sheets[0].xls_hyperlinks {
            let (r, c, z, d) = link.area;
            for row in r..=z {
                for column in c..=d {
                    assert!(cells.insert(address(row, column), link.payload[0]).is_none());
                }
            }
        }
        assert_eq!(cells.len(), 7);
        for key in ["B1", "B2", "A3", "B3", "D5", "D6"] {
            assert_eq!(cells[key], 1);
        }
        assert_eq!(cells["D7"], 2);
    }

    #[test]
    fn native_link_and_tooltip_follow_sorted_inserted_and_moved_cells() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "2".into();
        sheet.ensure_cell(2, 1).input = "1".into();
        sheet.ensure_cell(1, 2).input = "東京".into();
        let wide = |text: &str| text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        // Independent BIFF bytes: B1, standard hyperlink CLSID, location only.
        let mut data = vec![0,0,0,0,1,0,1,0, 0x79,0xea,0xc9,0xd0,0xf9,0xba,0xce,0x11,
                            0x8c,0x82,0,0xaa,0,0x4b,0xa9,0x0b, 2,0,0,0,8,0,0,0];
        let location = wide("Sheet1!E10");
        data.extend(((location.len()/2) as u32).to_le_bytes());
        data.extend(location);
        let mut tip = vec![0,8,0,0,0,0,1,0,1,0];
        tip.extend(wide("資料 😀"));
        read(LINK, &data, &[], &mut 0, sheet).unwrap();
        read(TIP, &tip, &[], &mut 0, sheet).unwrap();
        let path = std::env::temp_dir().join(format!("wxele-link-{}.xls", new_chart_id()));
        let reopen = |doc: &mut Document| {
            formats::save(doc, &path).unwrap();
            formats::open(&path).unwrap()
        };
        let mut doc = reopen(&mut doc);
        sorting::apply(&mut doc, 0, (1,1,2,2), sorting::Options {
            column: 1, ascending: true, header: false,
        }).unwrap();
        sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
        move_range(&mut doc, 0, (3,2,3,2), (5,4)).unwrap();
        let mut doc = reopen(&mut doc);
        std::fs::remove_file(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert_eq!(sheets[0].cell(5,4).unwrap().input, "東京");
        let [link] = sheets[0].xls_hyperlinks.as_slice() else { panic!("expected one link") };
        assert_eq!(link.area, (5,4,5,4));
        assert_eq!(link.payload.as_slice(), &data[8..]);
        assert_eq!(link.tooltip.as_ref().unwrap().as_slice(), &tip[10..]);
        sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 4, 1).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert!(sheets[0].xls_hyperlinks.is_empty());
    }
}
