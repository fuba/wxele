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
        crate::sheet_rename::apply(&mut doc, 0, "月'報 😀").unwrap();
        let mut doc = reopen(&mut doc);
        std::fs::remove_file(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert_eq!(sheets[0].cell(5,4).unwrap().input, "東京");
        let [link] = sheets[0].xls_hyperlinks.as_slice() else { panic!("expected one link") };
        assert_eq!(link.area, (5,4,5,4));
        assert_eq!(decode(link).unwrap().location.as_deref(), Some("'月''報 😀'!$E$11"));
        assert_eq!(link.tooltip.as_ref().unwrap().as_slice(), &tip[10..]);
        sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 4, 1).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert!(sheets[0].xls_hyperlinks.is_empty());
    }
}

// MS-OSHARED 2.3.7.1 (Hyperlink Object) and 2.3.7.6 (URLMoniker).
const HLINK_ID: [u8; 16] = [
    0x79, 0xea, 0xc9, 0xd0, 0xf9, 0xba, 0xce, 0x11, 0x8c, 0x82, 0, 0xaa, 0, 0x4b, 0xa9, 0x0b,
];
const URL_ID: [u8; 16] = [
    0xe0, 0xc9, 0xea, 0x79, 0xf9, 0xba, 0xce, 0x11, 0x8c, 0x82, 0, 0xaa, 0, 0x4b, 0xa9, 0x0b,
];

const FILE_ID: [u8; 16] = [
    0x03, 0x03, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
];

// MS-OSHARED 2.3.7.8. These are Windows paths even on Linux and macOS.
// Never canonicalize on the host or access the destination.
fn file_moniker(input: &mut &[u8]) -> Option<String> {
    let parents = u16::from_le_bytes(input.split_off(..2)?.try_into().ok()?) as usize;
    let len = number(input)? as usize;
    if len > 32767 { return None; }
    let ansi = input.split_off(..len)?.strip_suffix(&[0])?;
    if ansi.contains(&0) { return None; }
    let header = input.split_off(..24)?;
    if header[2..4] != [0xad, 0xde] { return None; }
    let extra = number(input)? as usize;
    let path = if extra == 0 {
        // The host code page is not evidence of the producer's code page.
        if !ansi.is_ascii() { return None; }
        std::str::from_utf8(ansi).ok()?.to_owned()
    } else {
        let bytes = number(input)? as usize;
        if bytes.checked_add(6)? != extra || bytes % 2 != 0 || input.split_off(..2)? != [3, 0] {
            return None;
        }
        let units = input.split_off(..bytes)?.chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
        char::decode_utf16(units).collect::<std::result::Result<String, _>>().ok()?
    };
    file_target(&path, parents)
}

fn file_target(path: &str, parents: usize) -> Option<String> {
    use std::fmt::Write;
    if path.is_empty() || path.chars().any(char::is_control) { return None; }
    let path = path.replace('\\', "/");
    let (mut uri, rest) = if let Some(network) = path.strip_prefix("//") {
        let (host, share) = network.split_once('/')?;
        if parents != 0 || host.is_empty() || host == "." || host == ".."
            || !host.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
            || share.is_empty() || share.starts_with('/') { return None; }
        (format!("file://{host}/"), share)
    } else if path.as_bytes()[0].is_ascii_alphabetic() && path.get(1..3) == Some(":/") {
        if parents != 0 { return None; }
        (format!("file:///{}", &path[..3]), &path[3..])
    } else {
        if path.starts_with('/') || parents > 32767 { return None; }
        ("../".repeat(parents), path.as_str())
    };
    if rest.contains(':') { return None; }
    for byte in rest.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            uri.push(char::from(byte));
        } else {
            write!(uri, "%{byte:02X}").ok()?;
        }
    }
    Some(uri)
}

struct Fields {
    display: Option<String>,
    frame: Option<String>,
    target: Option<String>,
    location: Option<String>,
    tooltip: Option<String>,
}

fn terminated(bytes: &[u8]) -> Option<String> {
    let text = bytes.strip_suffix(&[0, 0])?;
    if text.len() % 2 != 0 { return None; }
    let units = text.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]]));
    let value = char::decode_utf16(units).collect::<std::result::Result<String, _>>().ok()?;
    (!value.contains('\0')).then_some(value)
}

fn number(input: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(input.split_off(..4)?.try_into().ok()?))
}

fn string(input: &mut &[u8]) -> Option<String> {
    let bytes = (number(input)? as usize).checked_mul(2)?;
    terminated(input.split_off(..bytes)?)
}

// Read the current package only on demand. A relationship may point to a
// different workbook whose fragment happens to match a local sheet.
pub(crate) fn internal_cell_link(
    doc: &crate::model::Document, sheet: &Sheet, cell: (u32, u32),
) -> Option<String> {
    let contains = |(r, c, z, d)| (r..=z).contains(&cell.0) && (c..=d).contains(&cell.1);
    if let Some(source) = sheet.xls_hyperlinks.iter().find(|link| contains(link.area)) {
        let fields = decode(source)?;
        return if fields.target.is_none() { fields.location } else { None };
    }
    let package = doc.package.as_ref()?;
    let part = sheet.source_part.as_deref()?;
    let root = package.get(part).ok()?;
    let ns = root.namespace_uri()?;
    let link = root.child_ns("hyperlinks", ns)?.elements().find(|link| {
        link.local() == "hyperlink" && link.namespace_uri() == Some(ns)
            && link.attr("ref").and_then(|s| doc.selection_bounds(s)).is_some_and(contains)
    })?;
    if let Some(id) = link.attr("r:id") {
        let rels = package.get(&super::relpath(part)).ok()?;
        let relation = rels.elements().find(|entry| entry.attr("Id") == Some(id))?;
        return crate::sheet_rename::internal_relationship_location(relation).ok().flatten();
    }
    Some(crate::header_footer::decode_xml_text(link.attr("location")?).to_string())
}

// The location is a counted UTF-16 string. Preserve display, frame, GUID,
// creation time and tooltip verbatim. Never rewrite an external moniker.
pub(crate) fn remap_xls_locations(
    links: &mut [XlsHyperlink], remap: impl Fn(&str) -> Result<Option<String>>,
) -> Result<()> {
    for link in links {
        let mut bytes = link.payload.as_ref().clone();
        for part in link.continuation.iter() { bytes.extend_from_slice(part); }
        let Some(mut input) = bytes.strip_prefix(&HLINK_ID) else { continue };
        if number(&mut input) != Some(2) { continue; }
        let Some(flags) = number(&mut input) else { continue };
        if flags & !0x3ff != 0 || flags & 9 != 8 { continue; }
        if flags & 0x10 != 0 && string(&mut input).is_none() { continue; }
        if flags & 0x80 != 0 && string(&mut input).is_none() { continue; }
        let start = bytes.len() - input.len();
        let Some(location) = string(&mut input) else { continue };
        let tail = 16 * usize::from(flags & 32 != 0) + 8 * usize::from(flags & 64 != 0);
        if input.len() != tail { continue; }
        let Some(updated) = remap(&location)? else { continue };
        if updated == location { continue; }
        let count = u32::try_from(updated.encode_utf16().count() + 1)
            .map_err(|_| "XLS のリンク先が長すぎます")?;
        let mut result = bytes[..start].to_vec();
        result.extend(count.to_le_bytes());
        result.extend(updated.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        result.extend_from_slice(input);
        // BIFF8 limits the first HLink record to 8224 bytes including Ref8U.
        let end = result.len().min(8224 - 8);
        link.continuation = std::sync::Arc::new(result[end..].chunks(8224).map(<[u8]>::to_vec).collect());
        result.truncate(end);
        link.payload = result.into();
    }
    Ok(())
}

fn decode(link: &XlsHyperlink) -> Option<Fields> {
    let mut full = Vec::new();
    let mut input = if link.continuation.is_empty() {
        link.payload.as_slice()
    } else {
        full.extend_from_slice(&link.payload);
        for piece in link.continuation.iter() { full.extend_from_slice(piece); }
        full.as_slice()
    };
    input = input.strip_prefix(&HLINK_ID)?;
    if number(&mut input)? != 2 { return None; }
    let flags = number(&mut input)?;
    if flags & !0x3ff != 0 { return None; }
    let display = if flags & 0x10 != 0 { Some(string(&mut input)?) } else { None };
    let frame = if flags & 0x80 != 0 { Some(string(&mut input)?) } else { None };
    let mut from_file = false;
    let target = if flags & 1 == 0 {
        None
    } else if flags & 0x100 != 0 {
        let target = string(&mut input)?;
        if target.starts_with(r"\\") || target.as_bytes().get(1) == Some(&b':') {
            from_file = true;
            Some(file_target(&target, 0)?)
        } else {
            Some(target)
        }
    } else if let Some(rest) = input.strip_prefix(&FILE_ID) {
        input = rest;
        from_file = true;
        Some(file_moniker(&mut input)?)
    } else {
        input = input.strip_prefix(&URL_ID)?;
        let len = number(&mut input)? as usize;
        let url = input.split_off(..len)?;
        let end = url.chunks_exact(2).position(|p| p == [0, 0])? * 2 + 2;
        if !matches!(len - end, 0 | 24) { return None; }
        Some(terminated(&url[..end])?)
    };
    if !from_file && let Some(url) = &target {
        let (scheme, path) = url.split_once(':')?;
        if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "mailto")
            || path.is_empty() || url.chars().any(char::is_control) { return None; }
    }
    let location = if flags & 8 != 0 { Some(string(&mut input)?) } else { None };
    if target.is_none() && location.as_deref().is_none_or(str::is_empty) { return None; }
    if flags & 32 != 0 { input.split_off(..16)?; }
    if flags & 64 != 0 { input.split_off(..8)?; }
    if !input.is_empty() { return None; }
    let tooltip = match &link.tooltip {
        Some(raw) => Some(terminated(raw)?),
        None => None,
    };
    Some(Fields { display, frame, target, location, tooltip })
}

pub(super) fn export(
    package: &mut super::Package, root: &mut super::Element, sheet: &Sheet, part: &str,
) -> Result<()> {
    use super::{Element, relpath, xlsx::{NS, encode_xstring_attribute, replace_ordered}};
    use crate::model::address;
    if sheet.xls_hyperlinks.is_empty() { return Ok(()); }
    if root.child_ns("hyperlinks", NS).is_some() {
        return Err("既存の XLSX リンクと旧 XLS のリンクを統合できません".into());
    }
    let path = relpath(part);
    let mut rels = if package.parts.contains_key(&path) {
        package.get(&path)?
    } else {
        Element::new("Relationships").with("xmlns", "http://schemas.openxmlformats.org/package/2006/relationships")
    };
    let mut links = root.new_child("hyperlinks");
    let mut ids = std::collections::HashMap::new();
    let mut next = 1usize;
    for source in &sheet.xls_hyperlinks {
        let (r, c, z, d) = source.area;
        let mut reference = address(r, c);
        if (r, c) != (z, d) {
            reference.push(':');
            reference.push_str(&address(z, d));
        }
        let fields = decode(source).ok_or_else(|| format!(
            "{}!{reference}: リンク先または説明文を XLSX へ変換できません。XLS で保存してください。", sheet.name
        ))?;
        let mut link = links.new_child("hyperlink").with("ref", &reference);
        for (key, value) in [("display", fields.display), ("targetFrame", fields.frame),
                             ("location", fields.location), ("tooltip", fields.tooltip)] {
            if let Some(value) = value { link.set(key, &encode_xstring_attribute(&value)); }
        }
        if let Some(target) = fields.target {
            let id = ids.entry(target).or_insert_with_key(|target| {
                let id = loop {
                    let candidate = format!("wxeleLink{next}");
                    next += 1;
                    if !rels.elements().any(|r| r.attr("Id") == Some(candidate.as_str())) {
                        break candidate;
                    }
                };
                rels.push(rels.new_child("Relationship")
                    .with("Id", &id)
                    .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink")
                    .with("TargetMode", "External").with("Target", target));
                id
            });
            link.set("r:id", id);
        }
        links.push(link);
    }
    replace_ordered(root, links);
    if !ids.is_empty() { package.put(&path, &rels); }
    Ok(())
}

#[cfg(test)]
mod conversion {
    use super::*;
    use crate::{formats, model::*};

    fn wide(value: &str) -> Vec<u8> {
        value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    fn append(bytes: &mut Vec<u8>, value: &str) {
        let text = wide(value);
        bytes.extend(((text.len() / 2) as u32).to_le_bytes());
        bytes.extend(text);
    }

    fn link(row: u32, flags: u32, body: &[u8]) -> XlsHyperlink {
        let mut payload = HLINK_ID.to_vec();
        payload.extend(2u32.to_le_bytes());
        payload.extend(flags.to_le_bytes());
        payload.extend(body);
        XlsHyperlink {
            area: (row, 1, row, 1), payload: payload.into(), continuation: Default::default(),
            tooltip: Some(wide("説明 & 😀").into()),
        }
    }

    #[test]
    fn cutting_a_detail_cell_retargets_other_sheets_without_moving_the_link_source() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        sheets.push(Sheet::new("目次"));
        sheets[0].ensure_cell(2, 3).input = "金額".into();
        let mut body = Vec::new();
        append(&mut body, "Sheet1!C2");
        sheets[1].xls_hyperlinks.push(link(1, 8, &body));
        crate::sheet_clipboard::move_range(&mut doc, 0, (2, 3, 2, 3), (7, 5)).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        let target = internal_cell_link(&doc, &sheets[1], (1, 1)).unwrap();
        let (name, addr) = split_sheet_reference(&target).unwrap();
        assert_eq!(name, "Sheet1");
        assert_eq!(parse_address(addr), Some((7, 5)));
    }

    #[test]
    fn rewriting_a_continued_location_preserves_optional_fields_and_external_links() {
        let mut sheet = Sheet::new("一月");
        let mut body = Vec::new();
        let label = "詳細".repeat(2100);
        append(&mut body, &label);
        append(&mut body, "_blank");
        append(&mut body, "一月!C5");
        body.extend([7; 24]);
        let mut original = link(1, 0xf8, &body);
        let rest = std::sync::Arc::make_mut(&mut original.payload).split_off(8216);
        original.continuation = vec![rest].into();
        sheet.xls_hyperlinks.push(original);
        body.clear();
        append(&mut body, "https://example.org/book.xlsx");
        append(&mut body, "一月!C5");
        let external = link(2, 0x109, &body);
        sheet.xls_hyperlinks.push(external.clone());
        remap_xls_locations(&mut sheet.xls_hyperlinks, |_| Ok(Some("'翌 月'!C7".into()))).unwrap();
        let changed = &sheet.xls_hyperlinks[0];
        let fields = decode(changed).unwrap();
        assert_eq!(fields.location.as_deref(), Some("'翌 月'!C7"));
        assert_eq!(fields.frame.as_deref(), Some("_blank"));
        assert_eq!(fields.display.unwrap(), label);
        assert!(changed.continuation.last().unwrap().ends_with(&[7; 24]));
        assert_eq!(sheet.xls_hyperlinks[1].payload, external.payload);
    }

    #[test]
    fn web_and_internal_links_survive_xls_to_xlsx_and_second_save() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        for row in 1..=3 { sheet.ensure_cell(row, 1).input = format!("資料{row}"); }
        let mut body = Vec::new();
        append(&mut body, "'Sheet1'!C7");
        sheet.xls_hyperlinks.push(link(1, 8, &body));
        let url = "https://example.org/prices?a=1&b=2";
        body.clear();
        append(&mut body, "価格表");
        append(&mut body, "_blank");
        body.extend(URL_ID);
        let encoded = wide(url);
        body.extend((encoded.len() as u32 + 24).to_le_bytes());
        body.extend(encoded);
        body.extend([0; 24]);
        let mut external = link(2, 0x97, &body);
        external.area.3 = 2;
        sheet.xls_hyperlinks.push(external);
        body.clear();
        append(&mut body, "mailto:sales@example.org");
        sheet.xls_hyperlinks.push(link(3, 0x103, &body));

        let crate::model::Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert_eq!(internal_cell_link(&doc, &sheets[0], (1, 1)).as_deref(), Some("'Sheet1'!C7"));
        assert_eq!(internal_cell_link(&doc, &sheets[0], (2, 2)), None);
        let path = std::env::temp_dir().join(format!("wxele-links-{}.xls", new_chart_id()));
        let output = path.with_extension("xlsx");
        formats::save(&mut doc, &path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        formats::save(&mut doc, &output).unwrap();
        std::fs::remove_file(path).unwrap();
        let mut doc = formats::open(&output).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        sheets[0].ensure_cell(5, 1).input = "追記".into();
        formats::save(&mut doc, &output).unwrap();
        let doc = formats::open(&output).unwrap();
        std::fs::remove_file(output).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        let package = doc.package.as_deref().unwrap();
        let part = sheets[0].source_part.as_deref().unwrap();
        let root = package.get(part).unwrap();
        let links: Vec<_> = root.child("hyperlinks").unwrap().elements().collect();
        assert_eq!(links.len(), 3);
        assert_eq!(links[0].attr("location"), Some("'Sheet1'!C7"));
        assert_eq!(links[0].attr("r:id"), None);
        assert_eq!(links[1].attr("ref"), Some("A2:B2"));
        assert_eq!(links[1].attr("display"), Some("価格表"));
        assert_eq!(links[1].attr("targetFrame"), Some("_blank"));
        assert!(links.iter().all(|link| link.attr("tooltip") == Some("説明 & 😀")));
        let rels = package.get(&formats::relpath(part)).unwrap();
        for (link, expected) in [(links[1], url), (links[2], "mailto:sales@example.org")] {
            let id = link.attr("r:id").unwrap();
            let rel = rels.elements().find(|r| r.attr("Id") == Some(id)).unwrap();
            assert_eq!(rel.attr("TargetMode"), Some("External"));
            assert_eq!(rel.attr("Target"), Some(expected));
        }
    }

    fn file_body(parents: u16, ansi: &[u8], unicode: Option<&str>) -> Vec<u8> {
        let mut body = FILE_ID.to_vec();
        body.extend(parents.to_le_bytes());
        body.extend(((ansi.len() + 1) as u32).to_le_bytes());
        body.extend(ansi);
        body.push(0);
        body.extend([0xff, 0xff, 0xad, 0xde]);
        body.extend([0; 20]);
        if let Some(path) = unicode {
            let mut bytes = wide(path);
            bytes.truncate(bytes.len() - 2);
            body.extend((bytes.len() as u32 + 6).to_le_bytes());
            body.extend((bytes.len() as u32).to_le_bytes());
            body.extend(3u16.to_le_bytes());
            body.extend(bytes);
        } else {
            body.extend(0u32.to_le_bytes());
        }
        body
    }

    #[test]
    fn file_links_preserve_parent_steps_unicode_and_separate_locations() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        let mut body = file_body(2, b"??\\# 50%.xls", Some(r"東京\# 50%.xls"));
        append(&mut body, "'原価'!D5");
        sheet.xls_hyperlinks.push(link(1, 9, &body));
        sheet.xls_hyperlinks.push(link(2, 3, &file_body(0, br"C:\reports\file 1.pdf", None)));
        let mut network = Vec::new();
        append(&mut network, r"\\server\share\A&B.xlsx");
        sheet.xls_hyperlinks.push(link(3, 0x103, &network));
        for row in 1..=3 { sheet.ensure_cell(row, 1).input = format!("資料{row}"); }
        let path = std::env::temp_dir().join(format!("wxele-files-{}.xls", new_chart_id()));
        let output = path.with_extension("xlsx");
        formats::save(&mut doc, &path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        formats::save(&mut doc, &output).unwrap();
        std::fs::remove_file(path).unwrap();
        let doc = formats::open(&output).unwrap();
        std::fs::remove_file(output).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        let package = doc.package.as_deref().unwrap();
        let part = sheets[0].source_part.as_deref().unwrap();
        let xml = package.get(part).unwrap();
        let links: Vec<_> = xml.child("hyperlinks").unwrap().elements().collect();
        assert_eq!(links.len(), 3);
        assert_eq!(links[0].attr("location"), Some("'原価'!D5"));
        let rels = package.get(&formats::relpath(part)).unwrap();
        for (item, expected) in links.iter().zip([
            "../../%E6%9D%B1%E4%BA%AC/%23%2050%25.xls",
            "file:///C:/reports/file%201.pdf",
            "file://server/share/A%26B.xlsx",
        ]) {
            let id = item.attr("r:id").unwrap();
            let rel = rels.elements().find(|r| r.attr("Id") == Some(id)).unwrap();
            assert_eq!(rel.attr("TargetMode"), Some("External"));
            assert_eq!(rel.attr("Target"), Some(expected));
        }
    }

    #[test]
    fn invalid_file_monikers_never_become_web_links() {
        for path in [br"\\?\C:\a".as_slice(), b"https://example.org", b"C:relative", b"\x82\xa0"] {
            assert!(decode(&link(1, 1, &file_body(0, path, None))).is_none());
        }
        let valid = file_body(1, b"abc", Some("東京😀"));
        for len in 0..valid.len() {
            assert!(decode(&link(1, 1, &valid[..len])).is_none(), "{len}");
        }
    }

    #[test]
    fn unsupported_or_truncated_target_fails_before_creating_output() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        sheets[0].xls_hyperlinks.push(link(3, 1, &[0; 16]));
        let output = std::env::temp_dir().join(format!("wxele-bad-link-{}.xlsx", new_chart_id()));
        let error = formats::save(&mut doc, &output).unwrap_err();
        assert!(error.contains("!A3"), "{error}");
        assert!(!output.exists());
        assert!(decode(&link(2, 8, &[255; 4])).is_none());
    }
}
