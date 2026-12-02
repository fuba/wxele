use super::{array_items, u16at};

pub(super) fn evaluate(
    bytes: &[u8],
    [left, top, right, bottom]: [f64; 4],
    adjustments: [Option<i32>; 8],
) -> Vec<Option<f64>> {
    let Some(items) = array_items(bytes, 8) else {
        return Vec::new();
    };
    let mut values = Vec::<Option<f64>>::new();
    for item in items.chunks_exact(8).take(128) {
        let flags = u16at(item, 0).unwrap();
        let parameter = |index: usize| {
            let value = u16at(item, 2 + index * 2).ok()?;
            if flags & (0x2000 << index) == 0 {
                return Some(f64::from(value));
            }
            match value {
                0x140 => Some(left.midpoint(right)),
                0x141 => Some(top.midpoint(bottom)),
                0x142 => Some(right - left),
                0x143 => Some(bottom - top),
                0x147..=0x14e => adjustments[usize::from(value - 0x147)].map(f64::from),
                0x400..=0x47f => values.get(usize::from(value - 0x400)).copied().flatten(),
                _ => None,
            }
        };
        values.push(formula(flags & 0x1fff, parameter));
    }
    values
}

fn formula(op: u16, p: impl Fn(usize) -> Option<f64>) -> Option<f64> {
    let a = p(0)?;
    let radians = |angle: f64| (angle / 65_536.).to_radians();
    let result = match op {
        0 => a + p(1)? - p(2)?,
        1 => a * p(1)? / p(2)?,
        2 => a.midpoint(p(1)?),
        3 => a.abs(),
        4 => a.min(p(1)?),
        5 => a.max(p(1)?),
        6 => p(if a > 0. { 1 } else { 2 })?,
        7 => a.hypot(p(1)?).hypot(p(2)?),
        8 => p(1)?.atan2(a).to_degrees() * 65_536.,
        9 => a * radians(p(1)?).sin(),
        10 => a * radians(p(1)?).cos(),
        11 => a * p(2)?.atan2(p(1)?).cos(),
        12 => a * p(2)?.atan2(p(1)?).sin(),
        13 => a.sqrt(),
        14 => a + (p(1)? + p(2)?) * 65_536.,
        15 => p(2)? * (1. - (a / p(1)?).powi(2)).sqrt(),
        16 => a * radians(p(1)?).tan(),
        _ => return None,
    };
    (f64::from(i32::MIN)..=f64::from(i32::MAX))
        .contains(&result)
        .then_some(result.trunc())
}
