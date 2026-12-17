//! BIFF8 DVal / Dv (MS-XLS 2.4.96, 2.4.95). Keep the original formula
//! tokens for XLS. Only carry tokens independent of workbook indexes.
use super::{Element, Node, legacy::record};
use crate::{Result, model::*};

const KINDS: [&str; 7] = ["none", "whole", "decimal", "list", "date", "time", "textLength"];
const IME: [&str; 11] = [
    "noControl", "on", "off", "disabled", "hiragana", "fullKatakana", "halfKatakana",
    "fullAlpha", "halfAlpha", "fullHangul", "halfHangul",
];
const ERRORS: [&str; 3] = ["stop", "warning", "information"];
const OPERATORS: [&str; 8] = [
    "between", "notBetween", "equal", "notEqual", "greaterThan", "lessThan",
    "greaterThanOrEqual", "lessThanOrEqual",
];
const FLAGS: [(u32, &str); 4] = [
    (8, "allowBlank"), (9, "showDropDown"), (18, "showInputMessage"), (19, "showErrorMessage"),
];

fn word(input: &mut &[u8]) -> Option<u16> {
    let (bytes, rest) = input.split_at_checked(2)?;
    *input = rest;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn string(input: &mut &[u8], n: usize) -> Option<String> {
    let (&width, bytes) = input.split_first()?;
    let (data, rest) = bytes.split_at_checked(n * (1 + usize::from(width)))?;
    *input = rest;
    match width {
        0 => Some(data.iter().copied().map(char::from).collect()),
        1 => String::from_utf16(&data.chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()).ok(),
        _ => None,
    }
}

fn absolute(row: u16, col: u16) -> Option<String> {
    if col > 255 { return None; }
    Some(format!("${}${}", column_heading(u32::from(col) + 1, false), u32::from(row) + 1))
}

fn reference(text: &str) -> Option<Vec<u8>> {
    let (a,c,z,d) = range(text)?;
    if z > 65536 || d > 256 { return None; }
    let (a,c,z,d) = ((a-1) as u16,(c-1) as u16,(z-1) as u16,(d-1) as u16);
    let mut result = Vec::new();
    if text.eq_ignore_ascii_case(&absolute(a,c)?) {
        result.push(0x24);
        result.extend(a.to_le_bytes());
        result.extend(c.to_le_bytes());
    } else if text.eq_ignore_ascii_case(&format!("{}:{}", absolute(a,c)?, absolute(z,d)?)) {
        result.push(0x25);
        for n in [a,z,c,d] { result.extend(n.to_le_bytes()); }
    } else {
        return None;
    }
    Some(result)
}

fn operand(input: &mut &[u8], list: bool) -> Option<String> {
    let n = usize::from(word(input)?);
    word(input)?;
    let (tokens, rest) = input.split_at_checked(n)?;
    *input = rest;
    match tokens {
        [] => Some(String::new()),
        [0x17, len, mut_bytes @ ..] if list => {
            let mut data = mut_bytes;
            let items = string(&mut data, usize::from(*len))?;
            if !data.is_empty() || items.contains(',') { return None; }
            Some(format!("\"{}\"", items.replace('"', "\"\"").replace('\0', ",")))
        }
        [0x24 | 0x44 | 0x64, bytes @ ..] if !list && bytes.len() == 4 => {
            let mut data = bytes;
            absolute(word(&mut data)?, word(&mut data)?)
        }
        [0x25 | 0x45 | 0x65, bytes @ ..] if !list && bytes.len() == 8 => {
            let mut data = bytes;
            let (a,z) = (word(&mut data)?, word(&mut data)?);
            Some(format!("{}:{}", absolute(a, word(&mut data)?)?, absolute(z, word(&mut data)?)?))
        }
        [0x1e, lo, hi] if !list => Some(u16::from_le_bytes([*lo, *hi]).to_string()),
        [0x1f, bytes @ ..] if !list => {
            let x = f64::from_le_bytes(bytes.try_into().ok()?);
            x.is_finite().then(|| x.to_string())
        }
        _ => None,
    }
}

fn decode(mut data: &[u8], parent: &Element) -> Option<Element> {
    let flags = u32::from(word(&mut data)?) | (u32::from(word(&mut data)?) << 16);
    let kind = *KINDS.get((flags & 15) as usize)?;
    let mut rule = parent.new_child("dataValidation");
    rule.set("type", kind);
    let mode = (flags >> 10) & 255;
    if mode != 0 {
        rule.set("imeMode", *IME.get(mode as usize)?);
    }
    rule.set("errorStyle", *ERRORS.get(((flags >> 4) & 7) as usize)?);
    let literal = kind == "list" && flags & 128 != 0;
    if !matches!(kind, "list" | "none") {
        rule.set("operator", *OPERATORS.get(((flags >> 20) & 15) as usize)?);
    }
    for (bit, key) in FLAGS {
        rule.set(key, if flags & (1 << bit) != 0 { "1" } else { "0" });
    }
    for key in ["promptTitle","errorTitle","prompt","error"] {
        let n = word(&mut data)?;
        let text = string(&mut data, usize::from(n))?;
        if !text.is_empty() && text != "\0" {
            if text.contains('\0') { return None; }
            rule.set(key, &text);
        }
    }
    for key in ["formula1","formula2"] {
        let value = operand(&mut data, literal)?;
        if kind == "list" && !literal && !value.is_empty() && !value.starts_with('$') { return None; }
        if !value.is_empty() {
            let mut formula = rule.new_child(key);
            formula.children.push(Node::Text(value));
            rule.push(formula);
        }
    }
    let count = word(&mut data)?;
    if !(1..=432).contains(&count) { return None; }
    let mut areas = Vec::new();
    for _ in 0..count {
        let (a,z,c,d) = (word(&mut data)?,word(&mut data)?,word(&mut data)?,word(&mut data)?);
        if a > z || c > d || d > 255 { return None; }
        let addr = |r: u16, col: u16| address(u32::from(r)+1, u32::from(col)+1);
        areas.push(format!("{}:{}", addr(a,c), addr(z,d)));
    }
    rule.set("sqref", &areas.join(" "));
    data.is_empty().then_some(rule)
}

pub(crate) fn rules(sheet: &Sheet, root: &Element) -> Result<Element> {
    let mut rules = root.new_child("dataValidations");
    let bad = || format!("{}: この旧 XLS の入力規則を保持できないため保存できません", sheet.name);
    let (header, records) = sheet.xls_validation.split_first().ok_or_else(bad)?;
    if header.len() != 18 || u32::from_le_bytes(header[14..].try_into().unwrap()) as usize != records.len() {
        return Err(bad());
    }
    rules.set("disablePrompts", if header[0] & 1 != 0 { "1" } else { "0" });
    for (key, offset) in [("xWindow", 2), ("yWindow", 6)] {
        let value = u32::from_le_bytes(header[offset..offset+4].try_into().unwrap());
        if value != 0 { rules.set(key, &value.to_string()); }
    }
    rules.set("count", &records.len().to_string());
    for data in records {
        if data.len() > 8224 { return Err(bad()); }
        rules.push(decode(data, &rules).ok_or_else(bad)?);
    }
    Ok(rules)
}

pub(super) fn write(sheet: &Sheet, out: &mut Vec<u8>) -> Result<()> {
    if sheet.xls_validation.is_empty() { return Ok(()); }
    rules(sheet, &Element::new("worksheet"))?;
    let mut header = sheet.xls_validation[0].clone();
    // The selected cell's temporary dropdown object isn't copied.
    header[10..14].fill(0xff);
    record(0x01b2, &header, out);
    for data in &sheet.xls_validation[1..] { record(0x01be, data, out); }
    Ok(())
}

fn encode(rule: &Element) -> Option<Vec<u8>> {
    let code = |key: &str, default: &str, values: &[&str]| {
        let value = rule.attr(key).unwrap_or(default);
        values.iter().position(|&s| s == value).map(|n| n as u32)
    };
    let kind = code("type", "none", &KINDS)?;
    let mut flags = kind | (code("errorStyle", "stop", &ERRORS)? << 4);
    let mode = code("imeMode", "noControl", &IME)?;
    if mode == 3 { return None; }
    flags |= mode << 10;
    flags |= code("operator", "between", &OPERATORS)? << 20;
    let literal = kind == 3 && rule.child("formula1")?.text().trim().trim_start_matches('=').trim().starts_with('"');
    if literal { flags |= 128; }
    for (bit, key) in FLAGS {
        if matches!(rule.attr(key), Some("1" | "true")) { flags |= 1 << bit; }
    }
    let mut data = flags.to_le_bytes().to_vec();
    for (key, max) in [("promptTitle",32),("errorTitle",32),("prompt",255),("error",225)] {
        let text = rule.attr(key).filter(|s| !s.is_empty()).unwrap_or("\0");
        let len = text.encode_utf16().count();
        if len > max { return None; }
        data.extend((len as u16).to_le_bytes());
        data.push(1);
        data.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    }
    for key in ["formula1","formula2"] {
        let value = rule.child(key).map(Element::text).unwrap_or_default();
        let value = value.trim().trim_start_matches('=').trim();
        let mut tokens = Vec::new();
        if !value.is_empty() {
            if value.starts_with('$') {
                tokens = reference(value)?;
            } else if literal {
                let text = value.strip_prefix('"')?.strip_suffix('"')?
                    .replace("\"\"", "\"").replace(',', "\0");
                let n = u8::try_from(text.encode_utf16().count()).ok()?;
                tokens.extend([0x17,n,1]);
                tokens.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            } else {
                let x = value.parse::<f64>().ok()?;
                if !x.is_finite() { return None; }
                tokens.push(0x1f);
                tokens.extend(x.to_le_bytes());
            }
        }
        data.extend((tokens.len() as u32).to_le_bytes());
        data.extend(tokens);
    }
    let areas = rule.attr("sqref")?.split_whitespace();
    let count = areas.clone().count();
    if !(1..=432).contains(&count) { return None; }
    data.extend((count as u16).to_le_bytes());
    for area in areas {
        let (a,c,z,d) = range(area)?;
        if z > 65536 || d > 256 { return None; }
        for x in [a,z,c,d] { data.extend(((x-1) as u16).to_le_bytes()); }
    }
    Some(data)
}

pub(super) fn import(doc: &mut Document) -> Result<()> {
    let (Some(package), Content::Sheets(sheets)) = (&doc.package, &mut doc.content) else {
        return Ok(());
    };
    for sheet in sheets {
        let Some(part) = &sheet.source_part else { continue };
        sheet.xls_validation.clear();
        let Some(bytes) = package.parts.get(part) else { continue };
        if !bytes.windows(15).any(|w| w == b"dataValidations") { continue; }
        let root = package.get(part)?;
        let unsupported = || format!("{}: 入力規則を保持するには XLSX で保存してください", sheet.name);
        if root.child("extLst").is_some_and(|ext| ext.elements().any(|e|
            e.elements().any(|v| v.local() == "dataValidations"))) {
            return Err(unsupported());
        }
        let Some(rules) = root.child("dataValidations") else { continue };
        let mut header = vec![0; 18];
        header[0] = u8::from(matches!(rules.attr("disablePrompts"), Some("true" | "1")));
        for (key, offset) in [("xWindow", 2), ("yWindow", 6)] {
            let value = rules.attr(key).unwrap_or("0").parse::<u32>().map_err(|_| unsupported())?;
            header[offset..offset+4].copy_from_slice(&value.to_le_bytes());
        }
        header[10..14].fill(255);
        let count = rules.elements().count();
        if count == 0 { continue; }
        header[14..].copy_from_slice(&(count as u32).to_le_bytes());
        sheet.xls_validation.push(header);
        for rule in rules.elements() {
            if rule.local() != "dataValidation" { return Err(unsupported()); }
            sheet.xls_validation.push(encode(rule).ok_or_else(unsupported)?);
        }
    }
    Ok(())
}
