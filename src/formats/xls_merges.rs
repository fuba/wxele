use crate::{
    Result,
    model::{Sheet, address, range},
};
type Rect = (u32, u32, u32, u32);
fn validated(text: &str) -> Result<Rect> {
    let rect = range(text).ok_or("xls 結合セルの範囲が不正です")?;
    if rect.2 > 65536 || rect.3 > 256 || rect.0 == rect.2 && rect.1 == rect.3 {
        return Err("xls 結合セルの範囲が不正です".into());
    }
    Ok(rect)
}
fn overlaps(a: Rect, b: Rect) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}
pub(super) fn read(data: &[u8], sheet: &mut Sheet) -> Result<()> {
    if data.len() < 2 {
        return Err("xls 結合セルレコードが短すぎます".into());
    }
    let count = u16::from_le_bytes([data[0], data[1]]) as usize;
    if count > 1026 || data.len() != 2 + count * 8 {
        return Err("xls 結合セルの件数/長さが不正です".into());
    }
    let mut existing = sheet
        .merges
        .iter()
        .map(|m| validated(m))
        .collect::<Result<Vec<_>>>()?;
    for bytes in data[2..].chunks_exact(8) {
        let words: Vec<_> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as u32 + 1)
            .collect();
        if words[0] > words[1] || words[2] > words[3] {
            return Err("xls 結合セルの開始/終了が不正です".into());
        }
        let text = format!(
            "{}:{}",
            address(words[0], words[2]),
            address(words[1], words[3])
        );
        let rect = validated(&text)?;
        if existing.iter().any(|old| overlaps(*old, rect)) {
            return Err("xls 結合セルが重複しています".into());
        }
        existing.push(rect);
        sheet.merges.push(text);
    }
    Ok(())
}
pub(super) fn write(sheet: &Sheet, out: &mut Vec<u8>) -> Result<()> {
    let mut ranges = sheet
        .merges
        .iter()
        .map(|m| validated(m))
        .collect::<Result<Vec<_>>>()?;
    ranges.sort_unstable();
    for (i, a) in ranges.iter().enumerate() {
        if ranges[i + 1..]
            .iter()
            .take_while(|b| b.0 <= a.2)
            .any(|b| overlaps(*a, *b))
        {
            return Err("xls 結合セルが重複しています".into());
        }
    }
    for chunk in ranges.chunks(1026) {
        let mut b = (chunk.len() as u16).to_le_bytes().to_vec();
        for (r1, c1, r2, c2) in chunk {
            for v in [r1, r2, c1, c2] {
                b.extend(((*v - 1) as u16).to_le_bytes());
            }
        }
        out.extend(0xe5u16.to_le_bytes());
        out.extend((b.len() as u16).to_le_bytes());
        out.extend(b);
    }
    Ok(())
}
