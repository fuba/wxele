/// Split an inclusive range copied from a document or entered with an IME.
pub(crate) fn range_bounds(text: &str) -> (&str, &str) {
    text.split_once(['-', '－', '‐', '‑', '‒', '–', '—', '―', '−', '〜', '～'])
        .unwrap_or((text, text))
}

/// Parse a one-based index from ASCII or full-width decimal digits.
pub fn parse(text: &str, limit: u64) -> Option<u64> {
    parse_unsigned(text, limit).filter(|&number| number > 0)
}

pub(crate) fn parse_unsigned(text: &str, limit: u64) -> Option<u64> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '＋']).unwrap_or(text);
    if digits.is_empty() {
        return None;
    }
    let mut number = 0u64;
    for character in digits.chars() {
        let digit = match character {
            '0'..='9' => character as u32 - '0' as u32,
            '０'..='９' => character as u32 - '０' as u32,
            _ => return None,
        };
        number = number.checked_mul(10)?.checked_add(u64::from(digit))?;
        if number > limit {
            return None;
        }
    }
    Some(number)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn signed(text: &str, limits: core::ops::RangeInclusive<i32>) -> Option<i32> {
    let text = text.trim();
    let number = if let Some(digits) = text.strip_prefix(['-', '－', '−']) {
        if digits.starts_with(['+', '＋']) || digits != digits.trim_start() {
            return None;
        }
        -(parse_unsigned(digits, i64::from(i32::MIN).unsigned_abs())? as i64)
    } else {
        parse_unsigned(text, i32::MAX as u64)? as i64
    };
    let number = i32::try_from(number).ok()?;
    limits.contains(&number).then_some(number)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn decimal(text: &str) -> Option<f32> {
    decimal_as(text)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn decimal_as<T: core::str::FromStr>(text: &str) -> Option<T> {
    let text = text.trim();
    if let Ok(value) = text.parse() {
        return Some(value);
    }
    text.chars()
        .map(|character| match character {
            '０'..='９' => char::from(b'0' + (character as u32 - '０' as u32) as u8),
            '．' => '.',
            '＋' => '+',
            '－' | '−' => '-',
            _ => character,
        })
        .collect::<String>()
        .parse()
        .ok()
}
