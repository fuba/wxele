use crate::{Result, model::LegacyWorkbookProtection};

use super::{Element, Node, legacy::record, xls_print::next, xlsx::NS};

pub(super) const SHEET_RECORDS: [u16; 4] = [0x0012, 0x0063, 0x00dd, 0x0013];
const SHEET_FLAGS: [&str; 3] = ["sheet", "objects", "scenarios"];

pub(super) fn worksheet_settings(root: &Element) -> Option<[u16; 4]> {
    let element = root.child_ns("sheetProtection", NS)?;
    // Additional permissions and strong hashes stay in their original package.
    // Do not downgrade them to legacy sheet protection.
    let mut settings = [0; 4];
    for (key, value) in &element.attrs {
        if key == "password" {
            settings[3] = u16::from_str_radix(value.trim(), 16).ok()?;
        } else if let Some(index) = SHEET_FLAGS.iter().position(|&name| name == key.as_str()) {
            settings[index] = match value.trim() {
                "1" | "true" => 1,
                "0" | "false" => 0,
                _ => return None,
            };
        } else if key != "xmlns" && !key.starts_with("xmlns:") {
            return None;
        }
    }
    Some(settings)
}

pub(super) fn add_worksheet_settings(root: &mut Element, settings: [u16; 4]) {
    if root.child_ns("sheetProtection", NS).is_some() || settings == [0; 4] {
        return;
    }
    let mut protection = root.new_child("sheetProtection");
    for (flag, value) in SHEET_FLAGS.into_iter().zip(settings) {
        if value != 0 {
            protection.set(flag, "1");
        }
    }
    if settings[3] != 0 {
        protection.set("password", &format!("{:04X}", settings[3]));
    }
    super::xlsx::replace_ordered(root, protection);
}

const RECORDS: [u16; 5] = [0x0019, 0x0012, 0x0013, 0x01af, 0x01bc];
const ATTRIBUTES: [&str; 5] = [
    "lockWindows",
    "lockStructure",
    "workbookPassword",
    "lockRevision",
    "revisionsPassword",
];

pub(super) fn read(workbook: &[u8]) -> Result<LegacyWorkbookProtection> {
    let mut position = 0;
    let (_, bof) = next(workbook, &mut position)?;
    let mut protection = LegacyWorkbookProtection::default();
    if bof.get(2..4) != Some(&[5, 0]) {
        return Ok(protection);
    }
    loop {
        let (id, payload) = next(workbook, &mut position)?;
        if id == 0x000a {
            return Ok(protection);
        }
        if let Some(index) = RECORDS.iter().position(|record| *record == id) {
            let bytes: [u8; 2] = payload
                .try_into()
                .map_err(|_| "XLS ブック保護レコードの長さが不正です")?;
            protection.0[index] = u16::from_le_bytes(bytes);
        }
    }
}

pub(super) fn write(settings: LegacyWorkbookProtection, output: &mut Vec<u8>) {
    for (id, value) in RECORDS.into_iter().zip(settings.0) {
        record(id, &value.to_le_bytes(), output);
    }
}

pub(super) fn from_xlsx(book: &Element) -> Result<LegacyWorkbookProtection> {
    let mut settings = LegacyWorkbookProtection::default();
    let Some(element) = book.child_ns("workbookProtection", NS) else {
        return Ok(settings);
    };
    let unsupported = "ブックの保護設定を保持するには XLSX で保存してください";
    if book
        .elements()
        .filter(|child| child.local() == "workbookProtection" && child.namespace_uri() == Some(NS))
        .count()
        != 1
        || element
            .children
            .iter()
            .any(|child| !matches!(child, Node::Text(text) if text.trim().is_empty()))
        || element.attrs.iter().any(|(name, _)| {
            name != "xmlns" && !name.starts_with("xmlns:") && !ATTRIBUTES.contains(&name.as_str())
        })
    {
        return Err(unsupported.into());
    }
    for (index, attribute) in ATTRIBUTES.into_iter().enumerate() {
        let Some(value) = element.attr(attribute).map(str::trim) else {
            continue;
        };
        settings.0[index] = match index {
            2 | 4 => u16::from_str_radix(value, 16).map_err(|_| unsupported)?,
            _ => match value {
                "0" | "false" => 0,
                "1" | "true" => 1,
                _ => return Err(unsupported.into()),
            },
        };
    }
    Ok(settings)
}

pub(super) fn same_workbook(left: &[u8], right: &[u8]) -> bool {
    let (Ok(left_book), Ok(right_book)) = (super::xml::parse(left), super::xml::parse(right))
    else {
        return false;
    };
    if left_book.child_ns("workbookProtection", NS).is_none()
        && right_book.child_ns("workbookProtection", NS).is_none()
    {
        return false;
    }
    let (Ok(original), Ok(rebuilt)) = (from_xlsx(&left_book), from_xlsx(&right_book)) else {
        return false;
    };
    if original != rebuilt {
        return false;
    }
    let (Some(left), Some(right)) = (without_protection(left), without_protection(right)) else {
        return false;
    };
    super::xml::same_markup_ignoring_redundant_bindings(&left, &right)
}

// Leave all bytes outside the validated element to the ordinary loss check.
fn without_protection(bytes: &[u8]) -> Option<Vec<u8>> {
    use quick_xml::{NsReader, events::Event, name::ResolveResult};

    let mut reader = NsReader::from_reader(bytes);
    let mut depth = 0usize;
    let mut start = None;
    let mut span = None;
    loop {
        let before = reader.buffer_position() as usize;
        let (binding, event) = reader.read_resolved_event().ok()?;
        let standard =
            matches!(binding, ResolveResult::Bound(namespace) if namespace.as_ref() == NS);
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(element) => {
                if depth == 1 && standard && element.local_name().as_ref() == "workbookProtection" {
                    start = Some(before);
                }
                depth += 1;
            }
            Event::Empty(element)
                if depth == 1
                    && standard
                    && element.local_name().as_ref() == "workbookProtection" =>
            {
                span = Some(before..after);
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 1
                    && let Some(before) = start.take()
                {
                    span = Some(before..after);
                }
            }
            Event::PI(_) | Event::Comment(_) | Event::CData(_) if start.is_some() => return None,
            Event::Eof => break,
            _ => {}
        }
    }
    let mut remaining = bytes.to_vec();
    if let Some(span) = span {
        remaining.drain(span);
    }
    Some(remaining)
}

pub(super) fn to_xlsx(book: &Element, settings: LegacyWorkbookProtection) -> Option<Element> {
    if settings == LegacyWorkbookProtection::default() {
        return None;
    }
    let mut protection = book.new_child("workbookProtection");
    for (index, (attribute, value)) in ATTRIBUTES.into_iter().zip(settings.0).enumerate() {
        if value == 0 {
            continue;
        }
        match index {
            2 | 4 => protection.set(attribute, &format!("{value:04X}")),
            _ => protection.set(attribute, "1"),
        }
    }
    Some(protection)
}

#[test]
fn structure_lock_and_verifiers_survive_xls_and_xlsx_roundtrips() {
    use crate::{formats, model::*};

    let mut source = Document::new(Kind::Spreadsheet);
    let settings = LegacyWorkbookProtection([1, 1, 0x81ab, 1, 0x92cd]);
    source.xls_workbook_protection = Some(settings);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    sheets[0].print.range = "A1:B2".into();
    sheets[0].print.repeat_rows = "1:1".into();
    sheets[0].ensure_cell(1, 1).set_user_input("元の値".into());
    sheets.push(Sheet::new("別シート"));
    source.recalculate();

    let root = std::env::temp_dir().join(format!("wxele-book-protection-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let xls = root.join("source.xls");
    let xlsx = root.join("converted.xlsx");
    let returned = root.join("converted.xls");
    let result = (|| -> Result<()> {
        formats::save(&mut source, &xls)?;
        let mut opened = formats::open(&xls)?;
        assert_eq!(opened.xls_workbook_protection, Some(settings));
        assert!(crate::sheet_rename::apply(&mut opened, 0, "変更").is_err());
        assert!(crate::sheet_order::apply(&mut opened, 0, 1).is_err());
        assert!(crate::sheet_delete::apply(&mut opened, 0).is_err());
        assert!(crate::sheet_visibility::apply(&mut opened, 0, SheetVisibility::Hidden).is_err());
        let Content::Sheets(sheets) = &mut opened.content else {
            unreachable!()
        };
        sheets[0]
            .ensure_cell(1, 1)
            .set_user_input("保護中の編集".into());
        opened.recalculate();
        formats::save(&mut opened, &xls)?;
        let mut edited = formats::open(&xls)?;
        assert_eq!(edited.xls_workbook_protection, Some(settings));
        formats::save(&mut edited, &xlsx)?;
        let mut converted = formats::open(&xlsx)?;
        let mut book = converted.package.as_ref().unwrap().get("xl/workbook.xml")?;
        assert_eq!(from_xlsx(&book)?, settings);
        book.child_ns_mut("workbookProtection", NS)
            .unwrap()
            .set("workbookAlgorithmName", "SHA-512");
        assert!(from_xlsx(&book).is_err());
        assert!(formats::xlsx::ensure_workbook_structure_editable(&converted).is_err());
        let mut package = converted.package.as_deref().unwrap().clone();
        let mut book = package.get("xl/workbook.xml")?;
        let prefix = book.ensure_namespace("s", NS);
        let protection = book.child_ns_mut("workbookProtection", NS).unwrap();
        protection.name = format!("{prefix}:workbookProtection");
        protection.set("lockStructure", " true ");
        protection.set("workbookPassword", "81ab");
        package.put("xl/workbook.xml", &book);
        converted.package = Some(package.into());
        formats::save(&mut converted, &returned)?;
        let reopened = formats::open(&returned)?;
        assert_eq!(reopened.xls_workbook_protection, Some(settings));
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].cell(1, 1).unwrap().input, "保護中の編集");
        assert_eq!(sheets[0].print.range, "A1:B2");
        assert_eq!(sheets[0].print.repeat_rows, "1:1");
        Ok(())
    })();
    for path in [&xls, &xlsx, &returned] {
        let _ = std::fs::remove_file(path);
    }
    std::fs::remove_dir(root).unwrap();
    result.unwrap();
}

#[test]
fn workbook_conversion_compares_protection_without_discarding_unknown_markup() {
    let candidate = format!(
        r#"<workbook xmlns="{NS}"><workbookProtection lockStructure="1"/><sheets/></workbook>"#
    );
    let source = format!(
        r#"<workbook xmlns="{NS}"><s:workbookProtection xmlns:s="{NS}" lockStructure="true"/><sheets/></workbook>"#
    );
    assert!(same_workbook(source.as_bytes(), candidate.as_bytes()));
    for changed in [
        source.replace("true", "false"),
        source.replace("lockStructure", "lockWindows"),
        source.replace("lockStructure", "unexpected"),
        source.replace("<sheets/>", r#"<sheets changed="1"/>"#),
        format!("<?vendor keep?>{source}"),
        format!("{source}<!--keep-->"),
        source.replace(
            "<sheets/>",
            r#"<workbookProtection lockStructure="1"/><sheets/>"#,
        ),
    ] {
        assert!(!same_workbook(changed.as_bytes(), candidate.as_bytes()));
    }
}

#[test]
fn worksheet_protection_does_not_lock_the_workbook_structure() {
    let mut bytes = Vec::new();
    record(0x0809, &[0, 6, 5, 0], &mut bytes);
    record(0x000a, &[], &mut bytes);
    record(0x0809, &[0, 6, 16, 0], &mut bytes);
    record(0x0012, &[1, 0], &mut bytes);
    record(0x000a, &[], &mut bytes);
    assert_eq!(read(&bytes).unwrap(), LegacyWorkbookProtection::default());
}
