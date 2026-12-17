use super::{legacy::record, xls_fonts, xls_formula, xls_print};
use crate::{Result, model::*};

const GROUP: u16 = 432;
const RULE: u16 = 433;
const NUMBER: u32 = 1 << 25;
const FONT: u32 = 1 << 26;
const IGNORE_FONT_NAME: u32 = 1 << 20;
const FONT_LENGTH: usize = 118;
const ITALIC: u32 = 1 << 1;
const STRIKE: u32 = 1 << 7;
const UNDERLINES: [(u8, &str); 5] = [
    (0, "none"),
    (1, "single"),
    (2, "double"),
    (0x21, "singleAccounting"),
    (0x22, "doubleAccounting"),
];
const IGNORE_NUMBER: u32 = 1 << 19;
const USER_NUMBER: u16 = 1;
const BORDER: u32 = 1 << 28;
const OUTLINE_BORDER: u16 = 1 << 2;
const IGNORE_DIAGONAL_DOWN: u32 = 1 << 14;
const IGNORE_DIAGONAL_UP: u32 = 1 << 15;
const IGNORE_DIAGONALS: u32 = IGNORE_DIAGONAL_DOWN | IGNORE_DIAGONAL_UP;
const PATTERN: u32 = 1 << 29;
const ATTRIBUTES: u32 = 0x7e00_0000;
const OPERATORS: [&str; 8] = [
    "between",
    "notBetween",
    "equal",
    "notEqual",
    "greaterThan",
    "lessThan",
    "greaterThanOrEqual",
    "lessThanOrEqual",
];

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub(super) fn read(
    data: &[u8],
    book: &[u8],
    position: &mut usize,
    sheet: &mut Sheet,
    fonts: &xls_fonts::Fonts,
) -> Result<()> {
    let Some(count @ 1..=3) = word(data, 0) else {
        sheet.unsupported_xls_conditional = true;
        return Ok(());
    };
    let range = read_ranges(data);
    let mut rules = Vec::new();
    let mut cursor = *position;
    for _ in 0..count {
        let (id, data) = xls_print::next(book, &mut cursor)?;
        if id != RULE {
            sheet.unsupported_xls_conditional = true;
            return Ok(());
        }
        if let Some(rule) = range
            .as_ref()
            .and_then(|range| read_rule(data, range, fonts))
        {
            rules.push(rule);
        }
    }
    *position = cursor;
    if rules.len() != usize::from(count) {
        sheet.unsupported_xls_conditional = true;
        return Ok(());
    }
    for mut rule in rules {
        rule.priority = sheet.conditional_rules.len() as u32 + 1;
        sheet.conditional_rules.push(rule);
    }
    Ok(())
}

fn read_ranges(data: &[u8]) -> Option<String> {
    let count = usize::from(word(data, 12)?);
    if count == 0 || data.len() != 14 + count * 8 {
        return None;
    }
    data[14..]
        .chunks_exact(8)
        .map(|bytes| {
            let (top, bottom, left, right) = (
                word(bytes, 0)?,
                word(bytes, 2)?,
                word(bytes, 4)?,
                word(bytes, 6)?,
            );
            if top > bottom || left > right || right >= 256 {
                return None;
            }
            let start = address(u32::from(top) + 1, u32::from(left) + 1);
            if top == bottom && left == right {
                Some(start)
            } else {
                Some(format!(
                    "{start}:{}",
                    address(u32::from(bottom) + 1, u32::from(right) + 1)
                ))
            }
        })
        .collect::<Option<Vec<_>>>()
        .map(|ranges| ranges.join(" "))
}

fn numeric(bytes: &[u8]) -> Option<String> {
    let (mut number, operators) = match bytes {
        [0x1e, a, b, operators @ ..] => (f64::from(u16::from_le_bytes([*a, *b])), operators),
        [0x1f, rest @ ..] => {
            let (number, operators) = rest.split_first_chunk::<8>()?;
            (f64::from_le_bytes(*number), operators)
        }
        _ => return None,
    };
    // BIFF stores unary operators after their operand.
    for operator in operators {
        match operator {
            0x12 | 0x15 => {}
            0x13 => number = -number,
            0x14 => number /= 100.,
            _ => return None,
        }
    }
    number.is_finite().then(|| number.to_string())
}

fn parse_reference(text: &str) -> Option<(u16, u8, bool, bool)> {
    let (row, col) = parse_address(text)?;
    let row = u16::try_from(row - 1).ok()?;
    let col = u8::try_from(col - 1).ok()?;
    let col_relative = !text.starts_with('$');
    let row_relative = !text.trim_start_matches('$').contains('$');
    text.eq_ignore_ascii_case(&reference_address(row, col, row_relative, col_relative))
        .then_some((row, col, row_relative, col_relative))
}

fn reference_address(row: u16, col: u8, row_relative: bool, col_relative: bool) -> String {
    let col_flag = if col_relative { "" } else { "$" };
    let row_flag = if row_relative { "" } else { "$" };
    let col = column_heading(u32::from(col) + 1, false);
    format!("{col_flag}{col}{row_flag}{}", u32::from(row) + 1)
}

fn offset_fits(areas: &[PrintArea], row_delta: i32, col_delta: i32) -> bool {
    areas.iter().all(|&(top, left, bottom, right)| {
        top as i32 + row_delta >= 1
            && bottom as i32 + row_delta <= 65_536
            && left as i32 + col_delta >= 1
            && right as i32 + col_delta <= 256
    })
}

fn read_operand(bytes: &[u8], areas: &[PrintArea]) -> Option<String> {
    read_operand_at(bytes, areas, conditional_range_anchor(areas.iter().copied())?)
}

pub(super) fn read_operand_at(
    bytes: &[u8], areas: &[PrintArea], (top, left): (u32, u32),
) -> Option<String> {
    if let [
        opcode @ (0x24 | 0x2c | 0x44 | 0x4c),
        row_low,
        row_high,
        col_low,
        col_high,
        rest @ ..,
    ] = bytes
        && rest.iter().all(|&token| token == 0x15)
    {
        let raw_row = u16::from_le_bytes([*row_low, *row_high]);
        let raw_col = u16::from_le_bytes([*col_low, *col_high]);
        let row_relative = raw_col & 0x8000 != 0;
        let col_relative = raw_col & 0x4000 != 0;
        if matches!(opcode, 0x24 | 0x44) && (row_relative || col_relative) {
            return None;
        }
        let col_bits = raw_col & 0x3fff;
        let row_delta = if row_relative {
            i32::from(raw_row as i16)
        } else {
            0
        };
        let col_delta = if col_relative {
            i32::from(((col_bits << 2) as i16) >> 2)
        } else {
            0
        };
        if !offset_fits(areas, row_delta, col_delta) {
            return None;
        }
        let row = if row_relative {
            (top as i32 - 1 + row_delta) as u16
        } else {
            raw_row
        };
        let col = if col_relative {
            (left as i32 - 1 + col_delta) as u8
        } else {
            u8::try_from(col_bits).ok()?
        };
        return Some(reference_address(row, col, row_relative, col_relative));
    }
    numeric(bytes)
}

fn write_reference(text: &str, areas: &[PrintArea], out: &mut Vec<u8>) -> Result<bool> {
    let anchor = conditional_range_anchor(areas.iter().copied())
        .ok_or("条件付き書式の適用範囲がありません")?;
    write_reference_at(text, areas, anchor, out)
}

pub(super) fn write_reference_at(
    text: &str, areas: &[PrintArea], (top, left): (u32, u32), out: &mut Vec<u8>,
) -> Result<bool> {
    let Some((row, col, row_relative, col_relative)) = parse_reference(text) else {
        return Ok(false);
    };
    let row_delta = if row_relative {
        i32::from(row) - (top as i32 - 1)
    } else {
        0
    };
    let col_delta = if col_relative {
        i32::from(col) - (left as i32 - 1)
    } else {
        0
    };
    if !offset_fits(areas, row_delta, col_delta) || i16::try_from(row_delta).is_err() {
        return Err("XLS の条件付き書式で相対参照がシートの範囲を超えます。".into());
    }
    let row = if row_relative { row_delta as u16 } else { row };
    let col = if col_relative {
        (col_delta as u16 & 0x3fff) | 0x4000
    } else {
        u16::from(col)
    };
    let col = col | (u16::from(row_relative) << 15);
    out.push(if row_relative || col_relative {
        0x4c
    } else {
        0x44
    });
    out.extend(row.to_le_bytes());
    out.extend(col.to_le_bytes());
    Ok(true)
}

fn expression_reference(
    opcode: u8,
    row: u16,
    col: u16,
    areas: &[PrintArea],
    from_compiler: bool,
) -> Option<(String, [u8; 5])> {
    if !from_compiler {
        let [row_low, row_high] = row.to_le_bytes();
        let [col_low, col_high] = col.to_le_bytes();
        let bytes = [opcode, row_low, row_high, col_low, col_high];
        return Some((read_operand(&bytes, areas)?, bytes));
    }
    let address = reference_address(
        row,
        u8::try_from(col & 0x3fff).ok()?,
        col & 0x8000 != 0,
        col & 0x4000 != 0,
    );
    let mut encoded = Vec::new();
    if !write_reference(&address, areas, &mut encoded).ok()? {
        return None;
    }
    if opcode & 0x60 == 0x20 {
        encoded[0] -= 0x20;
    }
    Some((address, encoded.try_into().ok()?))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormulaValue {
    Scalar,
    Logical,
    Range,
}

fn conditional_formula(
    mut bytes: &[u8],
    areas: &[PrintArea],
    from_compiler: bool,
    expected: FormulaValue,
) -> Option<(String, Vec<u8>)> {
    if bytes.len() > 1800 {
        return None;
    }
    let mut stack: Vec<(String, FormulaValue)> = Vec::new();
    let mut encoded = Vec::new();
    while let Some(&opcode) = bytes.first() {
        let length = match opcode {
            0x17 => {
                let count = usize::from(*bytes.get(1)?);
                let width = match bytes.get(2)? {
                    0 => 1,
                    1 => 2,
                    _ => return None,
                };
                3 + count * width
            }
            0x1c | 0x1d => 2,
            0x1e => 3,
            0x1f => 9,
            0x41 => 3,
            0x42 => 4,
            0x19 => 4,
            0x24 | 0x2c | 0x44 | 0x4c => 5,
            0x25 | 0x2d | 0x45 | 0x4d => 9,
            _ => 1,
        };
        let token = bytes.get(..length)?;
        bytes = &bytes[length..];
        match opcode {
            0x17 => {
                let text = if token[2] == 1 {
                    let units: Vec<_> = token[3..]
                        .chunks_exact(2)
                        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                        .collect();
                    String::from_utf16(&units).ok()?
                } else {
                    token[3..].iter().map(|&byte| char::from(byte)).collect()
                };
                stack.push((
                    format!("\"{}\"", text.replace('"', "\"\"")),
                    FormulaValue::Scalar,
                ));
            }
            0x1c => stack.push((
                super::legacy::error_name(token[1])?.to_owned(),
                FormulaValue::Scalar,
            )),
            0x1d => stack.push((
                match token[1] {
                    0 => "FALSE",
                    1 => "TRUE",
                    _ => return None,
                }
                .into(),
                FormulaValue::Logical,
            )),
            0x1e | 0x1f => stack.push((numeric(token)?, FormulaValue::Scalar)),
            0x24 | 0x2c | 0x44 | 0x4c => {
                let (reference, bytes) = expression_reference(
                    opcode,
                    word(token, 1)?,
                    word(token, 3)?,
                    areas,
                    from_compiler,
                )?;
                stack.push((reference, FormulaValue::Scalar));
                encoded.extend(bytes);
                continue;
            }
            0x25 | 0x2d | 0x45 | 0x4d => {
                let (first, a) = expression_reference(
                    opcode - 1,
                    word(token, 1)?,
                    word(token, 5)?,
                    areas,
                    from_compiler,
                )?;
                let (last, b) = expression_reference(
                    opcode - 1,
                    word(token, 3)?,
                    word(token, 7)?,
                    areas,
                    from_compiler,
                )?;
                // Both ends share one token, so the area uses the offset form if either end is relative.
                encoded.push(a[0].max(b[0]) + 1);
                encoded.extend([a[1], a[2], b[1], b[2], a[3], a[4], b[3], b[4]]);
                stack.push((format!("{first}:{last}"), FormulaValue::Range));
                continue;
            }
            0x41 | 0x42 => {
                let (name, count, logical) = match (opcode, word(token, length - 2)?) {
                    (0x41, 2) => ("ISNA", 1, true),
                    (0x41, 3) => ("ISERROR", 1, true),
                    (0x41, 24) => ("ABS", 1, false),
                    (0x41, 31) => ("MID", 3, false),
                    (0x41, 32) => ("LEN", 1, false),
                    (0x41, 38) => ("NOT", 1, true),
                    (0x41, 39) => ("MOD", 2, false),
                    (0x41, 117) => ("EXACT", 2, true),
                    (0x41, 126) => ("ISERR", 1, true),
                    (0x41, 127) => ("ISTEXT", 1, true),
                    (0x41, 128) => ("ISNUMBER", 1, true),
                    (0x41, 129) => ("ISBLANK", 1, true),
                    (0x41, 198) => ("ISLOGICAL", 1, true),
                    (0x42, id @ (82 | 124)) if (2..=3).contains(&token[1]) => {
                        let name = if id == 82 { "SEARCH" } else { "FIND" };
                        (name, usize::from(token[1]), false)
                    }
                    (0x42, id @ (115 | 116)) if (1..=2).contains(&token[1]) => {
                        let name = if id == 115 { "LEFT" } else { "RIGHT" };
                        (name, usize::from(token[1]), false)
                    }
                    (0x42, id @ (0 | 4..=7)) if (1..=30).contains(&token[1]) => {
                        let name = match id {
                            0 => "COUNT",
                            4 => "SUM",
                            5 => "AVERAGE",
                            6 => "MIN",
                            _ => "MAX",
                        };
                        (name, usize::from(token[1]), false)
                    }
                    (0x42, id @ (8 | 9)) if token[1] <= 1 => (
                        if id == 8 { "ROW" } else { "COLUMN" },
                        usize::from(token[1]),
                        false,
                    ),
                    (0x42, 36) if (1..=30).contains(&token[1]) => {
                        ("AND", usize::from(token[1]), true)
                    }
                    (0x42, 37) if (1..=30).contains(&token[1]) => {
                        ("OR", usize::from(token[1]), true)
                    }
                    _ => return None,
                };
                let args = stack.split_off(stack.len().checked_sub(count)?);
                let args = args
                    .into_iter()
                    .map(|(text, _)| text)
                    .collect::<Vec<_>>()
                    .join(",");
                let result = if logical {
                    FormulaValue::Logical
                } else {
                    FormulaValue::Scalar
                };
                stack.push((format!("{name}({args})"), result));
            }
            0x19 if token == [0x19, 0x10, 0, 0] => {
                let operand = stack.pop()?.0;
                stack.push((format!("SUM({operand})"), FormulaValue::Scalar));
            }
            3..=14 => {
                let right = stack.pop()?.0;
                let left = stack.pop()?.0;
                let operator = match opcode {
                    3 => "+",
                    4 => "-",
                    5 => "*",
                    6 => "/",
                    7 => "^",
                    8 => "&",
                    9 => "<",
                    10 => "<=",
                    11 => "=",
                    12 => ">=",
                    13 => ">",
                    _ => "<>",
                };
                let result = if opcode >= 9 {
                    FormulaValue::Logical
                } else {
                    FormulaValue::Scalar
                };
                stack.push((format!("({left}{operator}{right})"), result));
            }
            0x12..=0x14 => {
                let operand = stack.pop()?.0;
                let text = match opcode {
                    0x12 => format!("(+{operand})"),
                    0x13 => format!("(-{operand})"),
                    _ => format!("({operand}%)"),
                };
                stack.push((text, FormulaValue::Scalar));
            }
            0x15 if !stack.is_empty() => {}
            _ => return None,
        }
        encoded.extend_from_slice(token);
    }
    let [(formula, value)] = stack.as_slice() else {
        return None;
    };
    if *value != expected {
        return None;
    }
    let formula = formula
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(formula);
    (formula.len() <= 8192).then(|| (formula.into(), encoded))
}

pub(super) fn decode_operand(
    bytes: &[u8],
    areas: &[PrintArea],
    expression: bool,
) -> Option<String> {
    if expression {
        return conditional_formula(bytes, areas, false, FormulaValue::Logical)
            .map(|result| result.0);
    }
    read_operand(bytes, areas).or_else(|| {
        conditional_formula(bytes, areas, false, FormulaValue::Scalar).map(|result| result.0)
    })
}

pub(super) fn compile_operand(
    compiler: &mut xls_formula::Compiler,
    sheet: &str,
    formula: &str,
    areas: &[PrintArea],
    expression: bool,
) -> Result<Vec<u8>> {
    let formula = formula.trim();
    if !expression {
        let mut bytes = Vec::new();
        if write_reference(formula, areas, &mut bytes)? {
            return Ok(bytes);
        }
        if let Ok(number) = formula.parse::<f64>()
            && number.is_finite()
        {
            bytes.push(0x1f);
            bytes.extend(number.to_le_bytes());
            return Ok(bytes);
        }
    }
    let (row, col) = conditional_range_anchor(areas.iter().copied())
        .ok_or("条件付き書式の適用範囲がありません")?;
    let compiled = compiler.compile(
        &format!("={}", formula.trim_start_matches('=')),
        sheet,
        row,
        col,
    )?;
    let expected = if expression {
        FormulaValue::Logical
    } else {
        FormulaValue::Scalar
    };
    conditional_formula(&compiled, areas, true, expected)
        .map(|(_, normalized)| normalized)
        .ok_or_else(|| "この条件付き書式の数式は XLS に保存できません。".into())
}

fn read_rule(data: &[u8], range: &str, fonts: &xls_fonts::Fonts) -> Option<ConditionalRule> {
    let [kind, comparison, ..] = data else {
        return None;
    };
    let expression = *kind == 2;
    if !expression && (*kind != 1 || !(1..=8).contains(comparison)) {
        return None;
    }
    let first_len = usize::from(word(data, 2)?);
    let second_len = usize::from(word(data, 4)?);
    let flags = u32::from_le_bytes(data.get(6..10)?.try_into().ok()?);
    let mut start = 12;
    let number_format = if flags & NUMBER != 0 {
        let (length, format) = if word(data, 10)? & USER_NUMBER != 0 {
            let length = usize::from(word(data, start)?);
            let raw = data.get(start..start + length)?;
            let (_, format) = super::xls_number_formats::read(raw).ok()?;
            let unit_size = if raw[4] == 1 { 2 } else { 1 };
            if length != 5 + format.encode_utf16().count() * unit_size {
                return None;
            }
            (length, Some(format))
        } else {
            let id = u16::from(*data.get(start + 1)?);
            (2, fonts.differential_number_format(id))
        };
        start += length;
        if flags & IGNORE_NUMBER == 0 {
            Some(format?)
        } else {
            None
        }
    } else {
        None
    };
    let font = if flags & FONT != 0 {
        let font = read_font(data.get(start..start + FONT_LENGTH)?, flags, fonts)?;
        start += FONT_LENGTH;
        font
    } else {
        DifferentialStyle::default()
    };
    let borders = if flags & BORDER != 0 {
        if word(data, 10)? & OUTLINE_BORDER != 0 && flags & IGNORE_DIAGONALS != IGNORE_DIAGONALS {
            return None;
        }
        let mut bytes: [u8; 8] = data.get(start..start + 8)?.try_into().ok()?;
        start += 8;
        let mut sides = u16::from_le_bytes([bytes[0], bytes[1]]);
        for index in 0..4 {
            if flags & (1 << (10 + index)) != 0 {
                sides &= !(15 << (4 * index));
            }
        }
        bytes[..2].copy_from_slice(&sides.to_le_bytes());
        if flags & IGNORE_DIAGONALS == IGNORE_DIAGONALS {
            bytes[6] &= 0x1f;
            bytes[7] &= !1;
        }
        let cell = super::xls_borders::read(&bytes, |index| fonts.color(index)).ok()?;
        let mut differential = DifferentialBorders::default();
        for (index, (target, source)) in differential
            .sides_mut()
            .into_iter()
            .zip([cell.left, cell.right, cell.top, cell.bottom])
            .enumerate()
        {
            if flags & (1 << (10 + index)) == 0 {
                if let Some(line) = source {
                    target.style = Some(line.style);
                    target.color = Some(line.color);
                } else {
                    target.style = Some("none".into());
                }
            }
        }
        differential.diagonal_down =
            (flags & IGNORE_DIAGONAL_DOWN == 0).then_some(cell.diagonal_down);
        differential.diagonal_up = (flags & IGNORE_DIAGONAL_UP == 0).then_some(cell.diagonal_up);
        if let Some(line) = cell.diagonal {
            differential.diagonal.style = Some(line.style);
            differential.diagonal.color = Some(line.color);
        } else if differential.diagonal_down == Some(true) || differential.diagonal_up == Some(true)
        {
            differential.diagonal.style = Some("none".into());
        }
        differential
    } else {
        DifferentialBorders::default()
    };
    let mut format = match flags & ATTRIBUTES & !(NUMBER | BORDER | FONT) {
        0 => font.clone(),
        PATTERN if flags & (3 << 16) == 0 => {
            let fill = u32::from_le_bytes(data.get(start..start + 4)?.try_into().ok()?);
            let code = (fill >> 10) & 63;
            let foreground = ((fill >> 16) & 127) as usize;
            let background = ((fill >> 23) & 127) as usize;
            if foreground >= 64 {
                return None;
            }
            if code == 1 {
                DifferentialStyle {
                    fill: Some(fonts.color(foreground)),
                    ..font.clone()
                }
            } else {
                if flags & (1 << 18) != 0 || background >= 64 {
                    return None;
                }
                DifferentialStyle {
                    stripe_fill: Some(StripeFill::from_code(
                        code,
                        fonts.color(foreground),
                        fonts.color(background),
                    )?),
                    ..font
                }
            }
        }
        _ => return None,
    };
    format.number_format = number_format;
    format.borders = borders;
    if flags & PATTERN != 0 {
        start += 4;
    }
    if data.len() != start + first_len + second_len
        || (!expression && *comparison <= 2) != (second_len != 0)
    {
        return None;
    }
    let areas: Vec<_> = range
        .split_whitespace()
        .map(crate::model::range)
        .collect::<Option<_>>()?;
    let mut formulas = vec![decode_operand(
        &data[start..start + first_len],
        &areas,
        expression,
    )?];
    if second_len != 0 {
        formulas.push(decode_operand(&data[start + first_len..], &areas, false)?);
    }
    let mut rule = ConditionalRule {
        range: range.into(),
        kind: if expression { "expression" } else { "cellIs" }.into(),
        operator: if expression {
            ""
        } else {
            OPERATORS[usize::from(*comparison - 1)]
        }
        .into(),
        formulas,
        stop_if_true: true,
        outline_borders: flags & BORDER != 0 && word(data, 10)? & OUTLINE_BORDER != 0,
        format,
        ..Default::default()
    };
    if expression && let Some((row, col)) = conditional_range_anchor(areas.iter().copied()) {
        let anchor = address(row, col);
        if let Some((kind, text)) = builtin_rule_from_formula(&rule.formulas[0], &anchor) {
            rule.kind = kind.into();
            rule.text = text;
            rule.formulas.clear();
        }
    }
    Some(rule)
}

fn builtin_rule_from_formula(formula: &str, anchor: &str) -> Option<(&'static str, String)> {
    if formula == format!("ISBLANK({anchor})") {
        return Some(("containsBlanks", String::new()));
    }
    if formula == format!("NOT(ISBLANK({anchor}))") {
        return Some(("notContainsBlanks", String::new()));
    }
    if formula == format!("ISERROR({anchor})") {
        return Some(("containsErrors", String::new()));
    }
    if formula == format!("NOT(ISERROR({anchor}))") {
        return Some(("notContainsErrors", String::new()));
    }
    let tail = formula
        .strip_prefix(&format!("AND(ISTEXT({anchor}),"))?
        .strip_suffix(')')?;
    for (function, kind) in [("LEFT", "beginsWith"), ("RIGHT", "endsWith")] {
        if let Some(literal) = tail.strip_prefix(&format!("({function}({anchor},LEN(")) {
            let text = formula_string(literal)?;
            if tail == edge_text_condition(kind, anchor, &text) {
                return Some((kind, text));
            }
        }
    }
    let (kind, tail) =
        if let Some(inner) = tail.strip_prefix("NOT(").and_then(|s| s.strip_suffix(')')) {
            ("notContainsText", inner)
        } else {
            ("containsText", tail)
        };
    let literal = tail
        .strip_prefix("ISNUMBER(SEARCH(\"")?
        .strip_suffix(&format!("\",{anchor}))"))?;
    let mut chars = literal.chars();
    let mut text = String::new();
    while let Some(ch) = chars.next() {
        text.push(match ch {
            '~' => match chars.next()? {
                literal @ ('~' | '*' | '?') => literal,
                _ => return None,
            },
            '"' if chars.next()? == '"' => '"',
            '"' | '*' | '?' => return None,
            _ => ch,
        });
    }
    Some((kind, text))
}

fn formula_string(formula: &str) -> Option<String> {
    let mut chars = formula.strip_prefix('"')?.chars().peekable();
    let mut text = String::new();
    while let Some(ch) = chars.next() {
        if ch == '"' && chars.next_if_eq(&'"').is_none() {
            return Some(text);
        }
        text.push(ch);
    }
    None
}

fn edge_text_condition(kind: &str, anchor: &str, text: &str) -> String {
    let function = if kind == "beginsWith" {
        "LEFT"
    } else {
        "RIGHT"
    };
    let literal = format!("\"{}\"", text.replace('"', "\"\""));
    format!("({function}({anchor},LEN({literal}))={literal})")
}

fn formula_for_builtin_rule(rule: &ConditionalRule, anchor: &str) -> Option<String> {
    match rule.kind.as_str() {
        "containsBlanks" => Some(format!("ISBLANK({anchor})")),
        "notContainsBlanks" => Some(format!("NOT(ISBLANK({anchor}))")),
        "containsErrors" => Some(format!("ISERROR({anchor})")),
        "notContainsErrors" => Some(format!("NOT(ISERROR({anchor}))")),
        "beginsWith" | "endsWith" => {
            let condition = edge_text_condition(&rule.kind, anchor, &rule.text);
            Some(format!("AND(ISTEXT({anchor}),{condition})"))
        }
        "containsText" | "notContainsText" => {
            let literal = rule
                .text
                .replace('~', "~~")
                .replace('*', "~*")
                .replace('?', "~?")
                .replace('"', "\"\"");
            let found = format!("ISNUMBER(SEARCH(\"{literal}\",{anchor}))");
            let condition = if rule.kind == "notContainsText" {
                format!("NOT({found})")
            } else {
                found
            };
            Some(format!("AND(ISTEXT({anchor}),{condition})"))
        }
        _ => None,
    }
}

pub(super) fn write(
    sheet: &Sheet,
    fonts: &mut xls_fonts::Writer,
    compiler: &mut xls_formula::Compiler,
    out: &mut Vec<u8>,
) -> Result<()> {
    let mut rules: Vec<_> = sheet.conditional_rules.iter().collect();
    rules.sort_by_key(|rule| rule.priority);
    let mut previous_ranges: Vec<(u32, u32, u32, u32)> = Vec::new();
    let mut group_id = 0u16;
    let mut remaining = rules.as_slice();
    while let Some(first) = remaining.first() {
        let count = remaining
            .iter()
            .take_while(|rule| rule.range == first.range)
            .count();
        let error = "この条件付き書式を保持するには XLSX で保存してください。";
        if count > 3 || group_id > 0x7fff {
            return Err(error.into());
        }
        let areas: Vec<_> = first
            .range
            .split_whitespace()
            .map(range)
            .collect::<Option<_>>()
            .ok_or(error)?;
        if areas.is_empty() || areas.len() > 1026 {
            return Err(error.into());
        }
        let mut bounds = (u32::MAX, u32::MAX, 0, 0);
        for &(top, left, bottom, right) in &areas {
            if top == 0
                || left == 0
                || bottom > 65_536
                || right > 256
                || previous_ranges
                    .iter()
                    .any(|&(a, b, c, d)| top <= c && bottom >= a && left <= d && right >= b)
            {
                return Err(error.into());
            }
            bounds = (
                bounds.0.min(top),
                bounds.1.min(left),
                bounds.2.max(bottom),
                bounds.3.max(right),
            );
        }
        let mut header = Vec::new();
        header.extend((count as u16).to_le_bytes());
        header.extend((group_id << 1).to_le_bytes());
        write_area(bounds, &mut header);
        header.extend((areas.len() as u16).to_le_bytes());
        for &area in &areas {
            write_area(area, &mut header);
        }
        record(GROUP, &header, out);
        let (group, rest) = remaining.split_at(count);
        remaining = rest;
        let (row, col) = conditional_range_anchor(areas.iter().copied()).ok_or(error)?;
        let anchor = address(row, col);
        for rule in group {
            let generated = formula_for_builtin_rule(rule, &anchor);
            let expression = rule.kind == "expression" || generated.is_some();
            if (!expression && rule.kind != "cellIs")
                || (count > 1 && !rule.stop_if_true)
                || rule.format
                    != (DifferentialStyle {
                        fill: rule.format.fill,
                        stripe_fill: rule.format.stripe_fill,
                        number_format: rule.format.number_format.clone(),
                        borders: rule.format.borders.clone(),
                        bold: rule.format.bold,
                        italic: rule.format.italic,
                        strike: rule.format.strike,
                        underline: rule.format.underline.clone(),
                        color: rule.format.color,
                        ..Default::default()
                    })
                || (rule.format.fill.is_some() && rule.format.stripe_fill.is_some())
                || rule.color_scale.is_some()
                || rule.data_bar.is_some()
                || rule.extended_data_bar.is_some()
            {
                return Err(error.into());
            }
            let comparison = if expression {
                0
            } else {
                OPERATORS
                    .iter()
                    .position(|op| *op == rule.operator)
                    .ok_or(error)? as u8
                    + 1
            };
            let formulas = generated
                .as_ref()
                .map_or(rule.formulas.as_slice(), std::slice::from_ref);
            if formulas.len() != if !expression && comparison <= 2 { 2 } else { 1 } {
                return Err(error.into());
            }
            let mut operands = Vec::new();
            let mut lengths = [0u16; 2];
            for (formula, length) in formulas.iter().zip(&mut lengths) {
                let bytes = compile_operand(compiler, &sheet.name, formula, &areas, expression)?;
                *length = bytes.len() as u16;
                operands.extend(bytes);
            }
            let mut data = vec![if expression { 2 } else { 1 }, comparison];
            data.extend(lengths[0].to_le_bytes());
            data.extend(lengths[1].to_le_bytes());
            let (mut flags, pattern) = match (rule.format.fill, rule.format.stripe_fill) {
                (Some(color), _) => {
                    let foreground = u32::from(fonts.color_index(color)?);
                    (PATTERN | 0x003c_ffff, Some((1 << 10) | (foreground << 16)))
                }
                (_, Some(stripe)) => {
                    let foreground = u32::from(fonts.color_index(stripe.foreground)?);
                    let background = u32::from(fonts.color_index(stripe.background)?);
                    (
                        PATTERN | 0x0038_ffff,
                        Some((stripe.code() << 10) | (foreground << 16) | (background << 23)),
                    )
                }
                _ => (0x003f_ffff, None),
            };
            let mut number = Vec::new();
            let mut extra_flags = 0u16;
            if let Some(format) = &rule.format.number_format {
                crate::number_format::validate(format)?;
                let units: Vec<_> = format.encode_utf16().collect();
                if !(1..=255).contains(&units.len()) {
                    return Err("xls の条件付き表示形式は UTF-16 で1〜255文字です".into());
                }
                flags = (flags | NUMBER) & !IGNORE_NUMBER;
                if let Some(id) = (0..164).find(|&id| crate::number_format::builtin(id) == format) {
                    number.extend([0, id as u8]);
                } else {
                    extra_flags |= USER_NUMBER;
                    number.extend((5 + units.len() as u16 * 2).to_le_bytes());
                    number.extend((units.len() as u16).to_le_bytes());
                    number.push(1);
                    for unit in units {
                        number.extend(unit.to_le_bytes());
                    }
                }
            }
            let font = write_font(&rule.format, fonts)?;
            if font.is_some() {
                flags |= FONT | IGNORE_FONT_NAME;
            }
            let border = write_borders(&rule.format.borders, fonts, &mut flags)?;
            if rule.outline_borders && border.is_some() {
                if flags & IGNORE_DIAGONALS != IGNORE_DIAGONALS {
                    return Err("条件付き書式では外枠と斜め罫線を併用できません。".into());
                }
                extra_flags |= OUTLINE_BORDER;
            }
            data.extend(flags.to_le_bytes());
            data.extend(extra_flags.to_le_bytes());
            data.extend(number);
            if let Some(font) = font {
                data.extend(font);
            }
            if let Some(border) = border {
                data.extend(border);
            }
            if let Some(pattern) = pattern {
                data.extend(pattern.to_le_bytes());
            }
            data.extend(operands);
            record(RULE, &data, out);
        }
        previous_ranges.extend(areas);
        group_id += 1;
    }
    Ok(())
}

fn read_font(data: &[u8], flags: u32, fonts: &xls_fonts::Fonts) -> Option<DifferentialStyle> {
    let dword = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    if dword(64) != u32::MAX
        || (flags & IGNORE_FONT_NAME == 0)
        || (dword(92) == 0 && word(data, 74)? != u16::MAX)
        || !matches!(
            (dword(108), dword(112)),
            (u32::MAX, u32::MAX) | (0, 0x7fff_ffff)
        )
    {
        return None;
    }
    let color = match dword(80) {
        u32::MAX => None,
        index @ 0..=63 => Some(fonts.color(index as usize)),
        _ => return None,
    };
    let bold = match (dword(100), word(data, 72)?) {
        (0, 400) => Some(false),
        (0, 700) => Some(true),
        (0, u16::MAX) | (1, _) => None,
        _ => return None,
    };
    let underline = if dword(96) == 0 && data[76] != 0xff {
        Some(
            UNDERLINES
                .iter()
                .find(|(code, _)| *code == data[76])?
                .1
                .into(),
        )
    } else {
        None
    };
    let attribute = |bit| (dword(88) & bit == 0).then_some(dword(68) & bit != 0);
    Some(DifferentialStyle {
        bold,
        italic: attribute(ITALIC),
        strike: attribute(STRIKE),
        underline,
        color,
        ..Default::default()
    })
}

fn write_font(
    format: &DifferentialStyle,
    fonts: &mut xls_fonts::Writer,
) -> Result<Option<[u8; FONT_LENGTH]>> {
    if format.bold.is_none()
        && format.italic.is_none()
        && format.strike.is_none()
        && format.underline.is_none()
        && format.color.is_none()
    {
        return Ok(None);
    }
    let mut data = [0; FONT_LENGTH];
    let attributes = (ITALIC * u32::from(format.italic == Some(true)))
        | (STRIKE * u32::from(format.strike == Some(true)));
    let ignored = (ITALIC * u32::from(format.italic.is_none()))
        | (STRIKE * u32::from(format.strike.is_none()));
    let color = format
        .color
        .map(|color| fonts.color_index(color))
        .transpose()?
        .map_or(u32::MAX, u32::from);
    for (offset, value) in [
        (64, u32::MAX),
        (68, attributes),
        (80, color),
        (88, ignored),
        (92, 1),
        (96, u32::from(format.underline.is_none())),
        (100, u32::from(format.bold.is_none())),
        (108, u32::MAX),
        (112, u32::MAX),
    ] {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let weight: u16 = format
        .bold
        .map_or(u16::MAX, |bold| if bold { 700 } else { 400 });
    data[72..74].copy_from_slice(&weight.to_le_bytes());
    data[74..76].copy_from_slice(&u16::MAX.to_le_bytes());
    data[76] = if let Some(underline) = &format.underline {
        UNDERLINES
            .iter()
            .find(|(_, name)| name == underline)
            .ok_or("xls の条件付き下線の種類が不正です")?
            .0
    } else {
        0xff
    };
    Ok(Some(data))
}

fn write_borders(
    borders: &DifferentialBorders,
    fonts: &mut xls_fonts::Writer,
    flags: &mut u32,
) -> Result<Option<[u8; 8]>> {
    let mut cell = CellBorders::default();
    for (index, (source, target)) in borders
        .sides()
        .into_iter()
        .zip([
            &mut cell.left,
            &mut cell.right,
            &mut cell.top,
            &mut cell.bottom,
        ])
        .enumerate()
    {
        match (&source.style, source.color) {
            (None, None) => continue,
            (Some(style), None) if style == "none" => {}
            (Some(style), Some(color)) if style != "none" => {
                *target = Some(CellBorder {
                    style: style.clone(),
                    color,
                });
            }
            _ => return Err("条件付き罫線の線種と色は両方指定してください。".into()),
        }
        *flags = (*flags | BORDER) & !(1 << (10 + index));
    }
    if borders.diagonal_up.is_some() || borders.diagonal_down.is_some() {
        cell.diagonal = match (&borders.diagonal.style, borders.diagonal.color) {
            (None, None)
                if borders.diagonal_up != Some(true) && borders.diagonal_down != Some(true) =>
            {
                None
            }
            (Some(style), None) if style == "none" => None,
            (Some(style), Some(color)) if style != "none" => Some(CellBorder {
                style: style.clone(),
                color,
            }),
            _ => return Err("条件付き斜め罫線の線種と色は両方指定してください。".into()),
        };
        for (direction, target, ignore) in [
            (
                borders.diagonal_down,
                &mut cell.diagonal_down,
                IGNORE_DIAGONAL_DOWN,
            ),
            (
                borders.diagonal_up,
                &mut cell.diagonal_up,
                IGNORE_DIAGONAL_UP,
            ),
        ] {
            if let Some(draw) = direction {
                *target = draw;
                *flags = (*flags | BORDER) & !ignore;
            }
        }
    } else if borders.diagonal.style.is_some() || borders.diagonal.color.is_some() {
        return Err("条件付き斜め罫線の方向を指定してください。".into());
    }
    if *flags & BORDER == 0 {
        return Ok(None);
    }
    super::xls_borders::write(&cell, |color| fonts.color_index(color)).map(Some)
}

fn write_area((top, left, bottom, right): (u32, u32, u32, u32), out: &mut Vec<u8>) {
    for value in [top, bottom, left, right] {
        out.extend(((value - 1) as u16).to_le_bytes());
    }
}

#[test]
fn xls_conditional_type_and_text_predicates_roundtrip() {
    use crate::{
        formats,
        model::{Content, Document, Kind, new_chart_id},
    };
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    for (row, error) in [(1, "=1/0"), (2, "=NA()")] {
        sheet.ensure_cell(row, 1).input = "=TRUE()".into();
        sheet.ensure_cell(row, 2).input = error.into();
        sheet.ensure_cell(row, 3).input = "日本語".into();
        sheet.ensure_cell(row, 4).input = "対象".into();
        sheet.ensure_cell(row, 5).input = "対象".into();
    }
    let formula = r#"AND(ISLOGICAL(A1),ISERR(B1),EXACT(MID(C1,2,1),"本"))"#;
    sheet.conditional_rules.push(ConditionalRule {
        range: "D1:D2".into(),
        kind: "expression".into(),
        formulas: vec![formula.into()],
        format: DifferentialStyle {
            fill: Some([255, 0, 0]),
            ..Default::default()
        },
        ..ConditionalRule::default()
    });
    let striped = "AND(MOD(ROW(),2)=0,MOD(COLUMN(),2)=1)";
    sheet.conditional_rules.push(ConditionalRule {
        range: "E1:E2".into(),
        kind: "expression".into(),
        formulas: vec![striped.into()],
        format: DifferentialStyle {
            fill: Some([0, 0, 255]),
            ..Default::default()
        },
        ..ConditionalRule::default()
    });
    let path = std::env::temp_dir().join(format!(
        "wxele-xls-conditional-predicates-{}.xls",
        new_chart_id()
    ));
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].conditional_rules[0].formulas, [formula]);
    assert_eq!(
        sheets[0].conditional_cells["D1"].style.fill,
        Some([255, 0, 0])
    );
    assert!(!sheets[0].conditional_cells.contains_key("D2"));
    assert!(
        sheets[0]
            .conditional_rules
            .iter()
            .any(|rule| rule.formulas == ["AND((MOD(ROW(),2)=0),(MOD(COLUMN(),2)=1))"])
    );
    assert!(!sheets[0].conditional_cells.contains_key("E1"));
    assert_eq!(
        sheets[0].conditional_cells["E2"].style.fill,
        Some([0, 0, 255])
    );
}
