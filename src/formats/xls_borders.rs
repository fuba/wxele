use crate::{Result, model::*};
pub(super) const STYLES: [&str; 14] = [
    "none",
    "thin",
    "medium",
    "dashed",
    "dotted",
    "thick",
    "double",
    "hair",
    "mediumDashed",
    "dashDot",
    "mediumDashDot",
    "dashDotDot",
    "mediumDashDotDot",
    "slantDashDot",
];
pub(super) fn read(data: &[u8], color: impl Fn(usize) -> [u8; 3]) -> Result<CellBorders> {
    let a = u32::from_le_bytes(data[..4].try_into().unwrap());
    let b = u32::from_le_bytes(data[4..8].try_into().unwrap());
    let line = |style: u32, index: u32| -> Result<Option<CellBorder>> {
        if style == 0 {
            return Ok(None);
        }
        let name = STYLES
            .get(style as usize)
            .ok_or("xls 罫線の線種が不正です")?;
        Ok(Some(CellBorder {
            style: name.to_string(),
            color: color(index as usize),
        }))
    };
    Ok(CellBorders {
        left: line(a & 15, (a >> 16) & 127)?,
        right: line((a >> 4) & 15, (a >> 23) & 127)?,
        top: line((a >> 8) & 15, b & 127)?,
        bottom: line((a >> 12) & 15, (b >> 7) & 127)?,
        diagonal: line((b >> 21) & 15, (b >> 14) & 127)?,
        diagonal_down: a & (1 << 30) != 0,
        diagonal_up: a & (1 << 31) != 0,
    })
}
pub(super) fn write(
    borders: &CellBorders,
    mut color: impl FnMut([u8; 3]) -> Result<u16>,
) -> Result<[u8; 8]> {
    let mut line = |border: &Option<CellBorder>| -> Result<(u32, u32)> {
        let Some(border) = border else {
            return Ok((0, 0));
        };
        let style = STYLES
            .iter()
            .position(|name| *name == border.style)
            .ok_or("xls 罫線の線種が不正です")? as u32;
        if style == 0 {
            return Ok((0, 0));
        }
        Ok((style, color(border.color)? as u32))
    };
    let (l, lc) = line(&borders.left)?;
    let (r, rc) = line(&borders.right)?;
    let (t, tc) = line(&borders.top)?;
    let (b, bc) = line(&borders.bottom)?;
    let (d, dc) = line(&borders.diagonal)?;
    let a = l
        | r << 4
        | t << 8
        | b << 12
        | lc << 16
        | rc << 23
        | u32::from(borders.diagonal_down) << 30
        | u32::from(borders.diagonal_up) << 31;
    let b = tc | bc << 7 | dc << 14 | d << 21;
    let mut out = [0; 8];
    out[..4].copy_from_slice(&a.to_le_bytes());
    out[4..].copy_from_slice(&b.to_le_bytes());
    Ok(out)
}
