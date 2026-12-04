// CHAR, CODE, UNICHAR, CLEAN, ASC

use super::common::broadcast_text;
use crate::{
    calc_result::CalcResult,
    expressions::{
        parser::{ArrayNode, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    model::Model,
};

// Windows-1252 codepoints for the range 0x80..=0x9F (positions 128-159).
// Unicode has C1 control characters there; Windows-1252 has printable symbols.
// https://en.wikipedia.org/wiki/Windows-1252
const WIN1252_128_159: [char; 32] = [
    '\u{20AC}', // 128  €
    '',        // 129  '\u{FFFD}' undefined → replacement character
    '\u{201A}', // 130  ‚
    '\u{0192}', // 131  ƒ
    '\u{201E}', // 132  „
    '\u{2026}', // 133  …
    '\u{2020}', // 134  †
    '\u{2021}', // 135  ‡
    '\u{02C6}', // 136  ˆ
    '\u{2030}', // 137  ‰
    '\u{0160}', // 138  Š
    '\u{2039}', // 139  ‹
    '\u{0152}', // 140  Œ
    '',        // 141  undefined
    '\u{017D}', // 142  Ž
    '',        // 143  undefined
    '',        // 144  undefined
    '\u{2018}', // 145  '
    '\u{2019}', // 146  '
    '\u{201C}', // 147  "
    '\u{201D}', // 148  "
    '\u{2022}', // 149  •
    '\u{2013}', // 150  –
    '\u{2014}', // 151  —
    '\u{02DC}', // 152  ˜
    '\u{2122}', // 153  ™
    '\u{0161}', // 154  š
    '\u{203A}', // 155  ›
    '\u{0153}', // 156  œ
    '',        // 157  undefined
    '\u{017E}', // 158  ž
    '\u{0178}', // 159  Ÿ
];

fn win1252_to_char(n: u32) -> Option<char> {
    match n {
        0 => None,
        1..=127 => char::from_u32(n),
        128..=159 => {
            let c = WIN1252_128_159[(n - 128) as usize];
            if c == '\u{FFFD}' {
                None
            } else {
                Some(c)
            }
        }
        160..=255 => char::from_u32(n),
        _ => None,
    }
}

fn char_to_win1252(c: char) -> Option<u32> {
    let cp = c as u32;
    match cp {
        1..=127 => Some(cp),
        160..=255 => Some(cp),
        _ => {
            // Search the 128-159 table
            for (i, &wc) in WIN1252_128_159.iter().enumerate() {
                if wc == c {
                    return Some(128 + i as u32);
                }
            }
            None
        }
    }
}

impl<'a> Model<'a> {
    /// CHAR(number) — Returns the character specified by the Windows-1252 code number.
    pub(crate) fn fn_char(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let n = match self.get_number(&args[0], cell) {
            Ok(f) => f.floor() as u32,
            Err(e) => return e,
        };
        match win1252_to_char(n) {
            Some(c) => CalcResult::String(c.to_string()),
            None => CalcResult::new_error(Error::VALUE, cell, "Invalid character code".to_string()),
        }
    }

    /// CODE(text) — Returns the Windows-1252 numeric code for the first character of text.
    pub(crate) fn fn_code(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let s = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(e) => return e,
        };
        match s.chars().next() {
            None => CalcResult::new_error(Error::VALUE, cell, "Empty string".to_string()),
            Some(c) => match char_to_win1252(c) {
                Some(n) => CalcResult::Number(n as f64),
                None => CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Character has no Windows-1252 code".to_string(),
                ),
            },
        }
    }

    /// UNICHAR(number) — Returns the Unicode character for the given code point.
    pub(crate) fn fn_unichar(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let values = match self.text_arg(&args[0], cell) {
            Ok(values) => values,
            Err(error) => return error,
        };
        broadcast_text(cell, &[&values], |i, j| {
            let value = match values.elem(i, j) {
                ArrayNode::Number(value) => *value,
                ArrayNode::String(value) => self.cast_number(value).ok_or(Error::VALUE)?,
                ArrayNode::Boolean(value) => f64::from(u8::from(*value)),
                ArrayNode::Empty => return Err(Error::VALUE),
                ArrayNode::Error(error) => return Err(error.clone()),
            };
            let code = value.floor() as u32;
            if (0xD800..=0xDFFF).contains(&code) {
                return Err(Error::NA);
            }
            let character = char::from_u32(code)
                .filter(|&c| c != '\0')
                .ok_or(Error::VALUE)?;
            Ok(ArrayNode::String(character.to_string()))
        })
    }

    /// CLEAN(text) — Removes all non-printable characters (code points 0-31) from text.
    pub(crate) fn fn_clean(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.apply_text_unary(args, cell, |s| {
            s.chars().filter(|&c| (c as u32) >= 32).collect()
        })
    }

    /// ASC(text) — Convert Japanese full-width text to half-width forms.
    pub(crate) fn fn_asc(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let s = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(e) => return e,
        };
        CalcResult::String(asc_convert(&s))
    }

    pub(crate) fn fn_dbcs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.apply_text_unary(args, cell, dbcs_convert)
    }

    pub(crate) fn fn_phonetic(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let result = match self.evaluate_node_with_reference(&args[0], cell) {
            CalcResult::Range { left, right } => {
                if left.sheet != right.sheet {
                    return CalcResult::Error {
                        error: Error::NA,
                        origin: cell,
                        message: "PHONETIC expects one contiguous range".into(),
                    };
                }
                let first = CellReferenceIndex {
                    sheet: left.sheet,
                    row: left.row.min(right.row),
                    column: left.column.min(right.column),
                };
                if let Some(reading) = self.phonetic_text.get(&first) {
                    return CalcResult::String(reading.clone());
                }
                self.evaluate_cell(first)
            }
            result => result,
        };
        match self.cast_to_string(result, cell) {
            Ok(text) => CalcResult::String(text),
            Err(error) => error,
        }
    }
}

// Full-width counterparts in half-width code point order, U+FF61–U+FF9F.
const KANA: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン゛゜";
const VOICED: &str = "ガギグゲゴザジズゼゾダヂヅデドバビブベボヴヷヺ";
const VOICED_BASE: &str = "カキクケコサシスセソタチツテトハヒフヘホウワヲ";
const SEMIVOICED: &str = "パピプペポ";
const SEMIVOICED_BASE: &str = "ハヒフヘホ";

fn asc_convert(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for character in text.chars() {
        let (base, mark) = if let Some(index) = VOICED.chars().position(|c| c == character) {
            (VOICED_BASE.chars().nth(index).unwrap(), Some('ﾞ'))
        } else if let Some(index) = SEMIVOICED.chars().position(|c| c == character) {
            (SEMIVOICED_BASE.chars().nth(index).unwrap(), Some('ﾟ'))
        } else {
            (character, None)
        };
        let narrow = match base {
            '\u{3000}' => ' ',
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(base as u32 - 0xfee0).unwrap(),
            '\u{3099}' => 'ﾞ',
            '\u{309a}' => 'ﾟ',
            _ => KANA.chars().position(|c| c == base)
                .and_then(|index| char::from_u32(0xff61 + index as u32))
                .unwrap_or(base),
        };
        result.push(narrow);
        result.extend(mark);
    }
    result
}

fn dbcs_convert(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        let wide = match character {
            ' ' => '\u{3000}',
            '!'..='~' => char::from_u32(character as u32 + 0xfee0).unwrap(),
            '\u{ff61}'..='\u{ff9f}' => {
                let base = KANA.chars().nth((character as u32 - 0xff61) as usize).unwrap();
                let pair = match chars.peek() {
                    Some('ﾞ') => Some((VOICED_BASE, VOICED)),
                    Some('ﾟ') => Some((SEMIVOICED_BASE, SEMIVOICED)),
                    _ => None,
                };
                if let Some(composed) = pair.and_then(|(bases, variants)| {
                    bases.chars().position(|c| c == base).and_then(|index| variants.chars().nth(index))
                }) {
                    chars.next();
                    composed
                } else {
                    base
                }
            }
            _ => character,
        };
        result.push(wide);
    }
    result
}
