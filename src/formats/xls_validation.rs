//! BIFF8 DVal / Dv (MS-XLS 2.4.96, 2.4.95). Keep the original formula
//! tokens for XLS. Normalize PtgName indexes to the user-name table.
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

// DV offsets follow the first cell of the first range, even when a
// later range starts above it. Check every range before writing an offset.
fn reference(text: &str, areas: &[PrintArea], list: bool) -> Option<Vec<u8>> {
    let &(row, col, _, _) = areas.first()?;
    let cell = |value: &str| {
        let mut bytes = Vec::new();
        super::xls_conditional::write_reference_at(value, areas, (row, col), &mut bytes)
            .ok()?.then_some(bytes)
    };
    if let Some((first, last)) = text.split_once(':') {
        if !list { return None; }
        let a = cell(first)?;
        let b = cell(last)?;
        let opcode = if a[0] == 0x4c || b[0] == 0x4c { 0x2d } else { 0x25 };
        return Some(vec![opcode, a[1], a[2], b[1], b[2], a[3], a[4], b[3], b[4]]);
    }
    let mut bytes = cell(text)?;
    if list { bytes[0] -= 0x20; }
    Some(bytes)
}

fn formula_tokens<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = usize::from(word(input)?);
    word(input)?;
    let (tokens, rest) = input.split_at_checked(n)?;
    *input = rest;
    Some(tokens)
}

fn operand(tokens: &[u8], literal: bool, areas: &[PrintArea]) -> Option<String> {
    let &(row, col, _, _) = areas.first()?;
    let read = |bytes: &[u8]| super::xls_conditional::read_operand_at(bytes, areas, (row, col));
    match tokens {
        [] => Some(String::new()),
        [0x17, len, mut_bytes @ ..] if literal => {
            let mut data = mut_bytes;
            let items = string(&mut data, usize::from(*len))?;
            if !data.is_empty() || items.contains(',') { return None; }
            Some(format!("\"{}\"", items.replace('"', "\"\"").replace('\0', ",")))
        }
        [op, a, b, c, d] if !literal && matches!(op, 0x24|0x44|0x64|0x2c|0x4c|0x6c) => {
            read(&[0x24 | (op & 8), *a, *b, *c, *d])
        }
        [op, a, b, z, y, c, d, e, f]
            if !literal && matches!(op, 0x25|0x45|0x65|0x2d|0x4d|0x6d) =>
        {
            let cell = 0x24 | (op & 8);
            let first = read(&[cell, *a, *b, *c, *d])?;
            let last = read(&[cell, *z, *y, *e, *f])?;
            Some(format!("{first}:{last}"))
        }
        [0x1e | 0x1f, ..] if !literal => read(tokens),
        _ => None,
    }
}

// Only a single PtgName token in the first operand of a nonliteral
// list is supported. Never scan arbitrary token bytes for name indexes.
fn name_offset(bytes: &[u8]) -> Option<usize> {
    let flags = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    if flags & 0x8f != 3 { return None; }
    let mut rest = &bytes[4..];
    for _ in 0..4 {
        let len = word(&mut rest)?;
        string(&mut rest, usize::from(len))?;
    }
    let token = formula_tokens(&mut rest)?;
    if !matches!(token, [0x23 | 0x43 | 0x63, _, _, _, _]) { return None; }
    Some(bytes.len() - rest.len() - 4)
}

pub(super) fn normalize_names(sheet: &mut Sheet, indexes: &[u32]) {
    for data in sheet.xls_validation.iter_mut().skip(1) {
        if let Some(at) = name_offset(data) {
            let index = u32::from_le_bytes(data[at..at+4].try_into().unwrap());
            let mapped = indexes.get(index as usize).copied().unwrap_or(0);
            data[at..at+4].copy_from_slice(&mapped.to_le_bytes());
        }
    }
}

fn list_index(names: &[XlsDefinedName], text: &str) -> Option<usize> {
    let mut matches = names.iter().enumerate()
        .filter(|(_, n)| sheet_names_match(&n.name, text));
    let (index, entry) = matches.next()?;
    if matches.next().is_some() || entry.scope.is_some() { return None; }
    let (_, cells) = split_sheet_reference(entry.formula.as_deref()?)?;
    let (a,b,z,d) = range(cells)?;
    if (a != z && b != d) || z > 65536 || d > 256
        || !cells.split(':').all(|s| s.starts_with('$') && s.matches('$').count() == 2)
    { return None; }
    Some(index + 1)
}

fn decode(mut data: &[u8], parent: &Element, names: &[XlsDefinedName]) -> Option<Element> {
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
    let formulas = [formula_tokens(&mut data)?, formula_tokens(&mut data)?];
    let count = word(&mut data)?;
    if !(1..=432).contains(&count) { return None; }
    let mut areas = Vec::new();
    let mut ranges = Vec::new();
    for _ in 0..count {
        let (a,z,c,d) = (word(&mut data)?,word(&mut data)?,word(&mut data)?,word(&mut data)?);
        if a > z || c > d || d > 255 { return None; }
        let addr = |r: u16, col: u16| address(u32::from(r)+1, u32::from(col)+1);
        ranges.push((u32::from(a)+1, u32::from(c)+1, u32::from(z)+1, u32::from(d)+1));
        areas.push(format!("{}:{}", addr(a,c), addr(z,d)));
    }
    rule.set("sqref", &areas.join(" "));
    for (key, tokens) in ["formula1", "formula2"].into_iter().zip(formulas) {
        if kind == "list" && key == "formula1" && !literal
            && let [0x23 | 0x43 | 0x63, a,b,c,d] = tokens
        {
            let index = u32::from_le_bytes([*a,*b,*c,*d]) as usize;
            let name = &names.get(index.checked_sub(1)?)?.name;
            if list_index(names, name)? != index { return None; }
            let mut node = rule.new_child(key);
            node.children.push(Node::Text(name.clone()));
            rule.push(node);
            continue;
        }
        let value = operand(tokens, literal, &ranges)?;
        if value.is_empty() { continue; }
        if kind == "list" && !literal && range(&value).is_none() { return None; }
        let mut formula = rule.new_child(key);
        formula.children.push(Node::Text(value));
        rule.push(formula);
    }
    data.is_empty().then_some(rule)
}

pub(crate) fn rules(sheet: &Sheet, root: &Element) -> Result<Element> {
    rules_named(sheet, root, &[])
}

pub(crate) fn rules_named(sheet: &Sheet, root: &Element, names: &[XlsDefinedName]) -> Result<Element> {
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
        rules.push(decode(data, &rules, names).ok_or_else(bad)?);
    }
    Ok(rules)
}

pub(super) fn write(sheet: &Sheet, names: &[XlsDefinedName], out: &mut Vec<u8>) -> Result<()> {
    if sheet.xls_validation.is_empty() { return Ok(()); }
    rules_named(sheet, &Element::new("worksheet"), names)?;
    let mut header = sheet.xls_validation[0].clone();
    // The selected cell's temporary dropdown object isn't copied.
    header[10..14].fill(0xff);
    record(0x01b2, &header, out);
    for data in &sheet.xls_validation[1..] { record(0x01be, data, out); }
    Ok(())
}

/// Keep the BIFF formula tokens, including offsets, byte-for-byte. Only
/// the trailing SqRefU changes when the selection cuts through a rule.
pub(crate) fn retarget(data: &[u8], old_count: usize, areas: &[PrintArea]) -> Option<Vec<u8>> {
    let offset = data.len().checked_sub(old_count.checked_mul(8)?.checked_add(2)?)?;
    if usize::from(word(&mut &data[offset..])?) != old_count { return None; }
    let mut bytes = data[..offset].to_vec();
    append_ranges(&mut bytes, areas)?;
    (bytes.len() <= 8224).then_some(bytes)
}

fn append_ranges(data: &mut Vec<u8>, areas: &[PrintArea]) -> Option<()> {
    if !(1..=432).contains(&areas.len()) { return None; }
    data.extend((areas.len() as u16).to_le_bytes());
    for &(a,c,z,d) in areas {
        if a == 0 || c == 0 || z < a || d < c || z > 65536 || d > 256 { return None; }
        for x in [a,z,c,d] { data.extend(((x-1) as u16).to_le_bytes()); }
    }
    Some(())
}

pub(crate) fn encode(rule: &Element) -> Option<Vec<u8>> {
    encode_named(rule, &[])
}

pub(crate) fn encode_named(rule: &Element, names: &[XlsDefinedName]) -> Option<Vec<u8>> {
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
    let areas = rule.attr("sqref")?.split_whitespace().map(range).collect::<Option<Vec<_>>>()?;
    if !(1..=432).contains(&areas.len()) { return None; }
    for key in ["formula1","formula2"] {
        let value = rule.child(key).map(Element::text).unwrap_or_default();
        let value = value.trim().trim_start_matches('=').trim();
        let mut tokens = Vec::new();
        if !value.is_empty() {
            if range(value).is_some() {
                tokens = reference(value, &areas, kind == 3)?;
            } else if literal {
                let text = value.strip_prefix('"')?.strip_suffix('"')?
                    .replace("\"\"", "\"").replace(',', "\0");
                let n = u8::try_from(text.encode_utf16().count()).ok()?;
                tokens.extend([0x17,n,1]);
                tokens.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            } else if kind == 3 && key == "formula1" {
                let index = u32::try_from(list_index(names, value)?).ok()?;
                tokens.push(0x23);
                tokens.extend(index.to_le_bytes());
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
    append_ranges(&mut data, &areas)?;
    Some(data)
}

pub(super) fn import(doc: &mut Document) -> Result<()> {
    if let Content::Sheets(ss) = &doc.content && doc.package.is_some() {
        doc.xls_defined_names = super::xls_formula::Compiler::for_document(doc, ss)?.names;
    }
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
            sheet.xls_validation.push(encode_named(rule, &doc.xls_defined_names).ok_or_else(unsupported)?);
        }
    }
    Ok(())
}

#[test]
fn relative_operands_keep_the_first_anchor_and_check_every_destination() {
    let areas = [(9, 5, 13, 5), (3, 2, 4, 3)];
    for (text, bytes) in [
        ("D8", vec![0x4c, 255, 255, 255, 255]),
        ("$D8", vec![0x4c, 255, 255, 3, 128]),
        ("D$8", vec![0x4c, 7, 0, 255, 127]),
        ("$D$8", vec![0x44, 7, 0, 3, 0]),
        ("D8:$H$12", vec![0x2d, 255, 255, 11, 0, 255, 255, 7, 0]),
    ] {
        assert_eq!(reference(text, &areas, text.contains(':')).unwrap(), bytes);
        assert_eq!(operand(&bytes, false, &areas).as_deref(), Some(text));
    }
    assert!(reference("C9", &areas, false).is_none());
    assert!(operand(&[0x4c, 0, 0, 254, 255], false, &areas).is_none());
    assert_eq!(operand(&[0x1e, 5, 0, 0x13], false, &areas).as_deref(), Some("-5"));
}

#[test]
fn named_dropdown_remaps_builtin_indexes_and_rejects_missing_names() {
    let names = [XlsDefinedName {
        name: "BranchList".into(), scope: None, hidden: true,
        formula: Some("'Branches'!$B$2:$B$3".into()),
    }];
    let mut rule = Element::new("dataValidation").with("type", "list").with("sqref", "D1:D5");
    let mut input = rule.new_child("formula1");
    input.children.push(Node::Text("BranchList".into()));
    rule.push(input);
    let mut bytes = encode_named(&rule, &names).unwrap();
    let at = name_offset(&bytes).unwrap();
    assert_eq!(&bytes[at-1..at+4], &[0x23,1,0,0,0]);
    let mut sheet = Sheet::new("Entry");
    for (index, valid) in [(2u32, true), (1, false), (0, false), (3, false)] {
        bytes[at..at+4].copy_from_slice(&index.to_le_bytes());
        sheet.xls_validation = vec![vec![0;18], bytes.clone()];
        normalize_names(&mut sheet, &[0,0,1]);
        let parsed = decode(&sheet.xls_validation[1], &Element::new("dataValidations"), &names);
        assert_eq!(parsed.is_some(), valid);
        if let Some(node) = parsed {
            assert_eq!(node.child("formula1").unwrap().text(), "BranchList");
        }
    }
}
