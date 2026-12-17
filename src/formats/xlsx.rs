mod print_position;
mod dynamic_arrays;
pub(crate) mod external;
use super::*;
use crate::header_footer::decode_xml_text as decode_xstring;
use std::collections::BTreeSet;
pub(crate) const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const CHART_SHEET_PRINT_SIZE_NS: &str = "urn:wxele:chart-sheet-print-size:1";
const CHART_SHEET_PAGE_NUMBER_NS: &str = "urn:wxele:chart-sheet-page-number:1";
const CHART_PRINT_CENTERING_NS: &str = "urn:wxele:chart-print-centering:1";
const WORKSHEET_PRINT_MARGINS: PageMargins = PageMargins {
    left: 50.4,
    right: 50.4,
    top: 54.,
    bottom: 54.,
    header: 21.6,
    footer: 21.6,
};

fn chart_sheet_page_number(root: &Element) -> Option<i32> {
    let extension = root.child_ns("extLst", NS)?.elements().find(|entry| {
        entry.local() == "ext"
            && entry.namespace_uri() == Some(NS)
            && entry.attr("uri") == Some(CHART_SHEET_PAGE_NUMBER_NS)
    })?;
    let number = extension
        .child_ns("firstPage", CHART_SHEET_PAGE_NUMBER_NS)?
        .attr("number")?
        .parse()
        .ok()?;
    (-32768..=-1).contains(&number).then_some(number)
}

fn write_chart_sheet_page_number(root: &mut Element, number: Option<i32>) -> bool {
    if chart_sheet_page_number(root) == number {
        return false;
    }
    if root.child_ns("extLst", NS).is_none() {
        root.push(root.new_child("extLst"));
    }
    let list = root.child_ns_mut("extLst", NS).unwrap();
    list.children.retain(|node| {
        !matches!(node, Node::Element(entry) if entry.local() == "ext"
            && entry.namespace_uri() == Some(NS)
            && entry.attr("uri") == Some(CHART_SHEET_PAGE_NUMBER_NS))
    });
    if let Some(number) = number {
        let mut extension = list.new_child("ext").with("uri", CHART_SHEET_PAGE_NUMBER_NS);
        let mut page = Element::new("wxele:firstPage")
            .with("xmlns:wxele", CHART_SHEET_PAGE_NUMBER_NS)
            .with("number", &number.to_string());
        page.resolve_created_namespaces();
        extension.push(page);
        list.push(extension);
    } else if list.elements().next().is_none()
        && list.children.iter().all(|node| matches!(node, Node::Text(text) if text.trim().is_empty()))
        && list.attrs.iter().all(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"))
    {
        root.remove_ns("extLst", NS);
    }
    true
}

fn chart_print_size_element<'a>(root: &'a Element, namespace: &str) -> Option<&'a Element> {
    root.child_ns("extLst", namespace)
        .and_then(|extensions| {
            extensions.elements().find(|entry| {
                entry.local() == "ext"
                    && entry.namespace_uri() == Some(namespace)
                    && entry.attr("uri") == Some(CHART_SHEET_PRINT_SIZE_NS)
            })
        })
        .and_then(|entry| entry.child_ns("printSize", CHART_SHEET_PRINT_SIZE_NS))
}

pub(super) fn chart_print_size(root: &Element, namespace: &str) -> XlsChartPrintSize {
    let value = chart_print_size_element(root, namespace).and_then(|size| size.attr("mode"));
    match value {
        Some("fill") => XlsChartPrintSize::FillPage,
        Some("actual") => XlsChartPrintSize::Actual,
        _ => XlsChartPrintSize::Proportional,
    }
}

pub(super) fn chart_print_centering(root: &Element, namespace: &str) -> Option<[bool; 2]> {
    let entry = root.child_ns("extLst", namespace)?.elements().find(|entry| {
        entry.local() == "ext"
            && entry.namespace_uri() == Some(namespace)
            && entry.attr("uri") == Some(CHART_PRINT_CENTERING_NS)
    })?;
    let centering = entry.child_ns("centering", CHART_PRINT_CENTERING_NS)?;
    let read = |name| match centering.attr(name) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    Some([read("horizontal")?, read("vertical")?])
}

pub(super) fn write_chart_print_centering(
    root: &mut Element,
    namespace: &str,
    centering: Option<[bool; 2]>,
) -> bool {
    let Some([horizontal, vertical]) = centering else {
        return false;
    };
    if chart_print_centering(root, namespace) == centering {
        return false;
    }
    if root.child_ns("extLst", namespace).is_none() {
        let mut extensions = Element::new("extLst").with("xmlns", namespace);
        extensions.resolve_created_namespaces();
        root.push(extensions);
    }
    let extensions = root.child_ns_mut("extLst", namespace).unwrap();
    let update = |element: &mut Element| {
        element.set("horizontal", if horizontal { "1" } else { "0" });
        element.set("vertical", if vertical { "1" } else { "0" });
    };
    let new_centering = || {
        let mut element =
            Element::new("wxele:centering").with("xmlns:wxele", CHART_PRINT_CENTERING_NS);
        element.resolve_created_namespaces();
        update(&mut element);
        element
    };
    if let Some(entry) = extensions.elements_mut().find(|entry| {
        entry.local() == "ext"
            && entry.namespace_uri() == Some(namespace)
            && entry.attr("uri") == Some(CHART_PRINT_CENTERING_NS)
    }) {
        if let Some(element) = entry.child_ns_mut("centering", CHART_PRINT_CENTERING_NS) {
            update(element);
        } else {
            entry.push(new_centering());
        }
    } else {
        let mut entry = extensions.new_child("ext").with("uri", CHART_PRINT_CENTERING_NS);
        entry.push(new_centering());
        extensions.push(entry);
    }
    true
}

#[test]
fn editing_chart_print_centering_preserves_extension_payload() {
    for (name, namespace) in [
        ("chartsheet", NS),
        ("chartSpace", "http://schemas.openxmlformats.org/drawingml/2006/chart"),
    ] {
        let input = format!(
            r#"<{name} xmlns="{namespace}" xmlns:w="{CHART_PRINT_CENTERING_NS}" xmlns:f="urn:vendor">
                <extLst><ext uri="{CHART_PRINT_CENTERING_NS}" f:version="2">
                    <w:centering horizontal="1" vertical="1" f:reference="cell">
                        <f:calibration/>
                    </w:centering>
                    <f:other/>
                </ext></extLst>
            </{name}>"#
        );
        let mut root = xml::parse(input.as_bytes()).unwrap();
        assert!(write_chart_print_centering(
            &mut root,
            namespace,
            Some([false, true]),
        ));
        let root = xml::parse(&root.bytes()).unwrap();
        assert_eq!(chart_print_centering(&root, namespace), Some([false, true]));
        let entry = root
            .child_ns("extLst", namespace)
            .unwrap()
            .child_ns("ext", namespace)
            .unwrap();
        assert_eq!(entry.attr("f:version"), Some("2"));
        assert!(entry.child_ns("other", "urn:vendor").is_some());
        let centering = entry
            .child_ns("centering", CHART_PRINT_CENTERING_NS)
            .unwrap();
        assert_eq!(centering.attr("f:reference"), Some("cell"));
        assert!(centering.child_ns("calibration", "urn:vendor").is_some());
        assert_eq!(centering.name, "w:centering");
    }
}

pub(super) fn chart_actual_print_dimensions(root: &Element, namespace: &str) -> Option<[f32; 2]> {
    let element = chart_print_size_element(root, namespace)?;
    let dimension = |name| {
        let points = element.attr(name)?.parse::<f32>().ok()?;
        (points.is_finite() && points > 0.).then_some(points)
    };
    Some([dimension("widthPt")?, dimension("heightPt")?])
}

pub(super) fn write_chart_actual_print_dimensions(
    root: &mut Element,
    namespace: &str,
    mode: XlsChartPrintSize,
    dimensions: [f32; 2],
) {
    write_chart_print_size_attributes(root, namespace, mode, Some(dimensions));
}

fn write_imported_tab_color(root: &mut Element, sheet: &Sheet) {
    let Some([r, g, b]) = sheet.tab_color else {
        return;
    };
    if root.child_ns("sheetPr", NS).is_none() {
        root.children
            .insert(0, Node::Element(root.new_child("sheetPr")));
    }
    let properties = root.child_ns_mut("sheetPr", NS).unwrap();
    if properties.child_ns("tabColor", NS).is_none() {
        let color = properties
            .new_child("tabColor")
            .with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}"));
        properties.children.insert(0, Node::Element(color));
    }
}

pub(super) fn write_chart_print_size(
    root: &mut Element,
    namespace: &str,
    size: XlsChartPrintSize,
) -> bool {
    write_chart_print_size_attributes(root, namespace, size, None)
}

fn write_chart_print_size_attributes(
    root: &mut Element,
    namespace: &str,
    size: XlsChartPrintSize,
    dimensions: Option<[f32; 2]>,
) -> bool {
    if chart_print_size(root, namespace) == size
        && dimensions.is_none_or(|dimensions| {
            chart_actual_print_dimensions(root, namespace) == Some(dimensions)
        })
    {
        return false;
    }
    if root.child_ns("extLst", namespace).is_none() {
        let mut extensions = Element::new("extLst").with("xmlns", namespace);
        extensions.resolve_created_namespaces();
        root.push(extensions);
    }
    let extensions = root.child_ns_mut("extLst", namespace).unwrap();
    let mode = match size {
        XlsChartPrintSize::FillPage => Some("fill"),
        XlsChartPrintSize::Actual => Some("actual"),
        XlsChartPrintSize::Proportional => None,
    };
    let update_print_size = |element: &mut Element| {
        if let Some(mode) = mode {
            element.set("mode", mode);
        } else {
            element.remove_attribute("mode");
        }
        if let Some([width, height]) = dimensions {
            element.set("widthPt", &width.to_string());
            element.set("heightPt", &height.to_string());
        }
    };
    let new_print_size = || {
        let mut element =
            Element::new("wxele:printSize").with("xmlns:wxele", CHART_SHEET_PRINT_SIZE_NS);
        element.resolve_created_namespaces();
        update_print_size(&mut element);
        element
    };
    if let Some(entry) = extensions.elements_mut().find(|entry| {
        entry.local() == "ext"
            && entry.namespace_uri() == Some(namespace)
            && entry.attr("uri") == Some(CHART_SHEET_PRINT_SIZE_NS)
    }) {
        if mode.is_some() || dimensions.is_some() {
            if let Some(print_size) = entry.child_ns_mut("printSize", CHART_SHEET_PRINT_SIZE_NS) {
                update_print_size(print_size);
            } else {
                entry.push(new_print_size());
            }
            return true;
        }
        let has_payload = |element: &Element, known_attribute: &str| {
            element.attrs.iter().any(|(name, _)| {
                name != known_attribute && name != "xmlns" && !name.starts_with("xmlns:")
            })
        };
        if let Some(print_size) = entry.child_ns_mut("printSize", CHART_SHEET_PRINT_SIZE_NS) {
            print_size.remove_attribute("mode");
            if has_payload(print_size, "mode") || !print_size.children.is_empty() {
                return true;
            }
            entry.remove_ns("printSize", CHART_SHEET_PRINT_SIZE_NS);
        }
        if has_payload(entry, "uri") || !entry.children.is_empty() {
            return true;
        }
    }
    extensions.children.retain(|node| {
        !matches!(node, Node::Element(entry) if entry.local() == "ext"
            && entry.namespace_uri() == Some(namespace)
            && entry.attr("uri") == Some(CHART_SHEET_PRINT_SIZE_NS))
    });
    if mode.is_none() && dimensions.is_none() {
        if extensions
            .children
            .iter()
            .all(|node| matches!(node, Node::Text(text) if text.trim().is_empty()))
            && extensions
                .attrs
                .iter()
                .all(|(name, _)| name == "xmlns" || name.starts_with("xmlns:"))
        {
            root.remove_ns("extLst", namespace);
        }
        return true;
    }
    let mut entry = Element::new("ext")
        .with("xmlns", namespace)
        .with("uri", CHART_SHEET_PRINT_SIZE_NS);
    entry.push(new_print_size());
    entry.resolve_created_namespaces();
    extensions.push(entry);
    true
}

#[test]
fn changing_chart_sheet_print_size_preserves_extension_metadata() {
    use XlsChartPrintSize::{Actual, FillPage, Proportional};
    let input = format!(
        r#"<chartsheet xmlns="{NS}" xmlns:w="{CHART_SHEET_PRINT_SIZE_NS}" xmlns:f="urn:vendor">
          <extLst><ext uri="{CHART_SHEET_PRINT_SIZE_NS}" f:version="2">
            <w:printSize mode="actual" f:quality="high"><f:calibration/></w:printSize>
            <f:other/>
          </ext><ext uri="urn:vendor"><f:flags/></ext></extLst>
        </chartsheet>"#
    );
    let mut root = xml::parse(input.as_bytes()).unwrap();
    assert_eq!(chart_print_size(&root, NS), Actual);
    for size in [FillPage, Proportional, Actual] {
        assert!(write_chart_print_size(&mut root, NS, size));
        assert_eq!(chart_print_size(&root, NS), size);
        let extensions = root.child_ns("extLst", NS).unwrap();
        let mut entries = extensions.elements();
        let entry = entries.next().unwrap();
        assert_eq!(entry.attr("f:version"), Some("2"));
        assert!(entry.child_ns("other", "urn:vendor").is_some());
        let print_size = entry
            .child_ns("printSize", CHART_SHEET_PRINT_SIZE_NS)
            .unwrap();
        assert_eq!(print_size.attr("f:quality"), Some("high"));
        assert!(print_size.child_ns("calibration", "urn:vendor").is_some());
        assert!(
            entries
                .next()
                .unwrap()
                .child_ns("flags", "urn:vendor")
                .is_some()
        );
    }
}

#[test]
fn xlsx_number_format_literals_decode_and_survive_save() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "7".into();
    cell.style.number_format = r#"0" 件🙂 _x0041_""#.into();
    sheets[0].ensure_cell(2, 1).input = "東京".into();
    let value = sheets[0].ensure_cell(2, 2);
    value.input = "7".into();
    value.style.number_format = r#"0" 件🙂 _x0041_""#.into();
    let mut chart: Chart = serde_json::from_value(serde_json::json!({
        "title": "売上", "kind": "棒", "range": "A2:B2"
    }))
    .unwrap();
    chart.axis_display.source_linked = true;
    sheets[0].charts.push(chart);
    let mut package = write(&doc).unwrap();
    let mut styles = package.get("xl/styles.xml").unwrap();
    let entry = styles
        .child_mut("numFmts")
        .unwrap()
        .child_mut("numFmt")
        .unwrap();
    assert_eq!(entry.attr("formatCode"), Some(r#"0" 件🙂 _x005F_x0041_""#));
    let id = entry.attr("numFmtId").unwrap().parse::<u32>().unwrap();
    entry.set("formatCode", r#"0" 件_xD83D__xDE42_ _x005F_x0041_""#);
    entry.set("numFmtId", &format!(" 0{id} "));
    let xf = styles
        .child_mut("cellXfs")
        .unwrap()
        .elements_mut()
        .find(|xf| xf.attr("numFmtId") == Some(id.to_string().as_str()))
        .unwrap();
    xf.set("numFmtId", &format!(" {id} "));
    assert_eq!(
        register_number_format(&mut styles, r#"0" 件🙂 _x0041_""#).unwrap(),
        id
    );
    assert_eq!(
        register_number_format(&mut styles, "0.0000").unwrap(),
        id + 1
    );
    package.put("xl/styles.xml", &styles);
    let mut opened = read(package).unwrap();
    opened.recalculate();
    let mut saved = read(write(&opened).unwrap()).unwrap();
    saved.recalculate();
    let Content::Sheets(sheets) = &saved.content else {
        unreachable!()
    };
    let cell = &sheets[0].cells["A1"];
    assert_eq!(cell.style.number_format, r#"0" 件🙂 _x0041_""#);
    assert_eq!(cell.display, "7 件🙂 _x0041_");
    let chart = &sheets[0].charts[0];
    assert!(chart.axis_display.source_linked);
    let mut engine = crate::layout::TextEngine::default();
    let page = crate::layout::chart_surface(&sheets[0], chart, &mut engine, 640., 420.);
    let labels: String = page
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(labels.contains("件🙂 _x0041_"), "{labels}");
}

#[test]
fn xlsx_escaped_text_keeps_phonetic_and_rich_text_boundaries() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "placeholder".into();
    let mut package = write(&source).unwrap();
    let part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/worksheets/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut root = package.get(&part).unwrap();
    let cell = root
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap();
    *cell.child_mut("is").unwrap() = super::xml::parse(format!(r#"<is xmlns="{NS}"><r><t>_xD83D__xDE42__x000D_</t></r><r><rPr><b/></rPr><t>東京</t></r><r><t>_x005F_x0041_</t></r><rPh sb="3" eb="5"><t>とうきょう_x005F_x0041_</t></rPh><phoneticPr fontId="0" type=" Hiragana " alignment=" left "/></is>"#).as_bytes()).unwrap();
    package.put(&part, &root);
    let mut doc = read(package).unwrap();
    let check = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let cell = &sheets[0].cells["A1"];
        assert_eq!(cell.input, "🙂\r東京_x0041_");
        assert_eq!(cell.phonetic_runs[0].start, 3);
        assert_eq!(cell.phonetic_runs[0].end, 5);
        assert_eq!(cell.phonetic_runs[0].text, "とうきょう_x0041_");
        assert_eq!(cell.phonetic_alignment, Some(PhoneticAlignment::Left));
        assert_eq!(cell.phonetic_type, Some(PhoneticType::Hiragana));
        assert_eq!(&cell.input[cell.rich_text_runs[0].range.clone()], "東京");
        assert_eq!(cell.rich_text_runs[0].bold, Some(true));
    };
    check(&doc);
    doc.package = None;
    check(&read(write(&doc).unwrap()).unwrap());
}

#[test]
fn xlsx_to_xls_keeps_sheet_ruby_defaults_when_their_attributes_are_omitted() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    let defaults = SheetPhoneticDefaults::from_settings(
        Some(Style {
            size: 6.,
            color: [255, 0, 0],
            ..Style::default()
        }),
        PhoneticType::FullWidthKatakana,
        PhoneticAlignment::Left,
    );
    sheets[0].phonetic_defaults = Some(defaults.clone());
    let mut package = write(&source).unwrap();
    let part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/worksheets/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut sheet = package.get(&part).unwrap();
    let properties = sheet.child_ns_mut("phoneticPr", NS).unwrap();
    properties.remove_attribute("type");
    properties.remove_attribute("alignment");
    package.put(&part, &sheet);

    let mut doc = read(package).unwrap();
    let path = std::env::temp_dir().join(format!("wxele-xlsx-phonetic-defaults-{}.xls", new_chart_id()));
    super::save(&mut doc, &path).unwrap();
    let reopened = super::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].phonetic_defaults.as_ref(), Some(&defaults));
}

#[test]
fn xlsx_ruby_uses_left_alignment_for_omitted_cell_values_and_inherits_sheet_defaults() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    for row in 1..=2 {
        sheets[0].ensure_cell(row, 1).input = "東京".into();
    }
    let created = sheets[0].ensure_cell(3, 1);
    created.input = "東京".into();
    created.original_input = Some(created.input.clone());
    created.phonetic_text = Some("とうきょう".into());
    created.phonetic_runs.push(PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょう".into(),
    });
    let mut package = write(&source).unwrap();
    let mut styles = package.get("xl/styles.xml").unwrap();
    let mut normal_font = Element::new("font");
    normal_font.push(Element::new("name").with("val", "Fira Sans"));
    normal_font.push(Element::new("sz").with("val", "6"));
    let normal_font_id = append_item(&mut styles, "fonts", normal_font).to_string();
    styles
        .child_mut("cellStyleXfs")
        .unwrap()
        .child_mut("xf")
        .unwrap()
        .set("fontId", &normal_font_id);
    package.put("xl/styles.xml", &styles);
    let part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/worksheets/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut root = package.get(&part).unwrap();
    let settings = root
        .new_child("phoneticPr")
        .with("fontId", "0")
        .with("alignment", "distributed")
        .with("type", "Hiragana");
    let sheet_data = root
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if e.local() == "sheetData"))
        .unwrap();
    root.children.insert(sheet_data + 1, Node::Element(settings));
    for (row, extra) in root
        .child_mut("sheetData")
        .unwrap()
        .elements_mut()
        .zip([r#"<phoneticPr fontId="9999"/>"#, ""])
    {
        let cell = row.child_mut("c").unwrap();
        *cell.child_mut("is").unwrap() = super::xml::parse(
            format!(
                r#"<is xmlns="{NS}"><t>東京</t><rPh sb="0" eb="2"><t>とうきょう</t></rPh>{extra}</is>"#
            )
            .as_bytes(),
        )
        .unwrap();
    }
    package.put(&part, &root);
    let mut doc = read(package).unwrap();
    let reopened = read(write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].phonetic_defaults = Some(crate::model::SheetPhoneticDefaults::from_settings(
        Some(Style { size: 8., ..Style::default() }),
        PhoneticType::NoConversion,
        PhoneticAlignment::Center,
    ));
    sheets[0].phonetic_defaults_edited = true;
    let updated = read(write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &updated.content else {
        unreachable!()
    };
    assert_eq!(
        sheets[0].phonetic_defaults.as_ref().unwrap().font.as_ref().unwrap().size,
        8.
    );
    for doc in [doc, reopened, updated] {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let direct = &sheets[0].cells["A1"];
        let inherited = &sheets[0].cells["A2"];
        let created = &sheets[0].cells["A3"];
        assert_eq!(direct.phonetic_alignment, Some(PhoneticAlignment::Left));
        assert_eq!(inherited.phonetic_alignment, Some(PhoneticAlignment::Distributed));
        assert_eq!(inherited.phonetic_type, Some(PhoneticType::Hiragana));
        assert_eq!(direct.phonetic_text, inherited.phonetic_text);
        assert_eq!(direct.phonetic_type, Some(PhoneticType::FullWidthKatakana));
        let font = direct.phonetic_font.as_ref().unwrap();
        assert_eq!((font.font.as_str(), font.size), ("Fira Sans", 6.));
        assert_eq!(created.phonetic_type, Some(PhoneticType::NoConversion));
        assert_eq!(created.phonetic_text.as_deref(), Some("とうきょう"));
    }
}

fn same_print_boolean(left: &str, right: &str) -> bool {
    matches!(
        (left.trim(), right.trim()),
        ("1" | "true", "1" | "true") | ("0" | "false", "0" | "false")
    )
}

fn implicit_print_attribute(name: &str, value: &str, has_page_setup: bool, fit_to_page: bool) -> bool {
    let value = value.trim();
    match name {
        // An existing setup may resolve stock and orientation through its printer.
        "orientation" => has_page_setup || matches!(value, "default" | "portrait"),
        "paperSize" => has_page_setup || value.parse::<u32>() == Ok(0),
        "scale" => value.parse::<u32>() == Ok(100),
        "fitToWidth" => value.parse::<u32>() == Ok(1),
        // An active fit mode defaults to one page on both axes even when
        // pageSetup is absent. With fitting off the writer emits height zero.
        "fitToHeight" => value.parse::<u32>() == Ok(u32::from(has_page_setup || fit_to_page)),
        "pageOrder" => value == "downThenOver",
        "errors" => value == "displayed",
        "cellComments" => value == "none",
        "blackAndWhite" | "draft" | "useFirstPageNumber" => same_print_boolean(value, "0"),
        _ => false,
    }
}

fn phonetic_flag(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

#[test]
fn xlsx_normal_style_width_and_saved_font_agree_on_spaced_attributes() {
    let colors = super::colors::WorkbookColors::read(&Package::default(), None);
    for builtin in [r#"builtinId=" 00 ""#, ""] {
        let styles = super::xml::parse(format!(
            r#"<styleSheet xmlns="{NS}"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font>
            <font><sz val=" 30 "/><name val="Fira Sans"/><b val=" false "/><i val=" 0 "/></font></fonts>
            <cellStyleXfs count="2"><xf fontId="0"/><xf fontId=" 1 "/></cellStyleXfs>
            <cellStyles count="2"><cellStyle name="Decoy" xfId="0" builtinId="1"/>
            <cellStyle name="Normal" xfId=" 1 " {builtin}/></cellStyles></styleSheet>"#
        ).as_bytes()).unwrap();
        let mut normal = Style::default();
        read_cell_font(&mut normal, normal_style_font(&styles).unwrap(), &colors);
        assert_eq!((normal.font.as_str(), normal.size), ("Fira Sans", 30.));
        assert!(!normal.bold && !normal.italic);
        let digit_width = column_digit_width(&colors, Some(&styles));
        assert!(digit_width > 14.);
        assert_eq!(super::xls_fonts::normal_digit_width(&normal), digit_width);
    }
}

#[test]
fn moved_and_sorted_phonetics_keep_their_source_format_and_visibility() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets.push(Sheet::new("移動先"));
    for (index, sheet) in sheets.iter_mut().enumerate() {
        let (size, alignment) = if index == 0 {
            (6., PhoneticAlignment::Distributed)
        } else {
            (10., PhoneticAlignment::Left)
        };
        sheet.phonetic_defaults = Some(SheetPhoneticDefaults::from_settings(
            Some(Style {
                size,
                ..Style::default()
            }),
            PhoneticType::Hiragana,
            alignment,
        ));
        for row in 1..=2 {
            sheet.ensure_cell(row, 1).input = "置き換える文字列".into();
        }
    }
    let mut package = write(&doc).unwrap();
    for (part, flags, source) in [
        ("xl/worksheets/wxele-sheet1.xml", ["1", "0"], true),
        ("xl/worksheets/wxele-sheet2.xml", ["0", "1"], false),
    ] {
        let mut root = package.get(part).unwrap();
        for (row, visible) in root
            .child_mut("sheetData")
            .unwrap()
            .elements_mut()
            .zip(flags)
        {
            row.set("ph", visible);
            if source {
                let cell = row.child_mut("c").unwrap();
                cell.remove_attribute("ph");
                let (base, reading) = if visible == "1" {
                    ("東京", "とうきょう")
                } else {
                    ("大阪", "おおさか")
                };
                *cell.child_mut("is").unwrap() = super::xml::parse(
                    format!(r#"<is xmlns="{NS}"><t>🦀{base}</t><rPh sb="2" eb="4"><t>{reading}</t></rPh></is>"#)
                        .as_bytes(),
                )
                .unwrap();
            }
        }
        package.put(part, &root);
    }
    let mut doc = read(package).unwrap();
    let mut sorted = doc.clone();
    assert!(
        crate::sheet_clipboard::sorting::apply(
            &mut sorted,
            0,
            (1, 1, 2, 1),
            crate::sheet_clipboard::sorting::Options {
                column: 1,
                ascending: true,
                header: false,
            },
        )
        .unwrap()
    );
    let sorted = read(write(&sorted).unwrap()).unwrap();
    let Content::Sheets(sorted_sheets) = sorted.content else {
        unreachable!()
    };
    crate::sheet_clipboard::move_range_between(&mut doc, 0, 1, (1, 1, 2, 1), (1, 1)).unwrap();
    let reopened = read(write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].cell(1, 1).is_none());
    let check = |cell: &Cell, visible, base, reading: &str| {
        assert_eq!(cell.input, base);
        assert_eq!(cell.show_phonetic, visible);
        assert_eq!(cell.phonetic_alignment, Some(PhoneticAlignment::Distributed));
        assert_eq!(cell.phonetic_font.as_ref().unwrap().size, 6.);
        assert_eq!(
            cell.phonetic_runs,
            [PhoneticRun {
                start: 2,
                end: 4,
                text: reading.into(),
            }]
        );
    };
    for (row, visible, base, reading) in [
        (1, true, "🦀東京", "とうきょう"),
        (2, false, "🦀大阪", "おおさか"),
    ] {
        check(sheets[1].cell(row, 1).unwrap(), visible, base, reading);
        check(sorted_sheets[0].cell(3 - row, 1).unwrap(), visible, base, reading);
    }
}

#[test]
fn xlsx_column_autofit_and_phonetic_visibility_survive_spaced_flags() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.widths.insert(1, 90.);
    for row in 1..=4 {
        sheet.heights.insert(row, 32.);
        let cell = sheet.ensure_cell(row, 1);
        cell.input = "東京駅".into();
        cell.original_input = Some(cell.input.clone());
        cell.phonetic_text = Some("とうきょう".into());
        cell.phonetic_runs = vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }];
        cell.phonetic_edited = true;
        cell.phonetic_font = Some(Style {
            color: [23, 95, 136],
            text_language: Some("ja-JP".into()),
            ..Style::default()
        });
    }
    let mut package = write(&doc).unwrap();
    let part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/worksheets/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut root = package.get(&part).unwrap();
    let col = root.child_mut("cols").unwrap().child_mut("col").unwrap();
    col.set("bestFit", " true ");
    col.set("phonetic", " 1 ");
    for (row, (row_flag, cell_flag)) in root.child_mut("sheetData").unwrap().elements_mut().zip([
        (None, None),
        (Some(" false "), None),
        (Some(" true "), Some(" 0 ")),
        (Some(" 0 "), Some(" true ")),
    ]) {
        if let Some(flag) = row_flag {
            row.set("ph", flag);
        }
        let cell = row.child_mut("c").unwrap();
        if let Some(flag) = cell_flag {
            cell.set("ph", flag);
        } else {
            cell.remove_attribute("ph");
        }
        let inline = cell.child_mut("is").unwrap();
        let reading = inline.child_mut("rPh").unwrap();
        reading.set("sb", " 0 ");
        reading.set("eb", " 2 ");
        let mut invalid_reading = inline.new_child("rPh").with("sb", "2").with("eb", "999");
        invalid_reading.push(Element::value("t", "えき"));
        inline.push(invalid_reading);
        let properties = inline.child_mut("phoneticPr").unwrap();
        let font_id = format!(" {} ", properties.attr("fontId").unwrap());
        properties.set("fontId", &font_id);
    }
    package.put(&part, &root);
    let mut missing_font_package = package.clone();
    let mut missing_font_root = root;
    for (row, id) in missing_font_root
        .child_mut("sheetData")
        .unwrap()
        .elements_mut()
        .zip([None, Some("99999")])
    {
        let properties = row
            .child_mut("c")
            .unwrap()
            .child_mut("is")
            .unwrap()
            .child_mut("phoneticPr")
            .unwrap();
        if let Some(id) = id {
            properties.set("fontId", id);
        } else {
            properties.remove_attribute("fontId");
        }
    }
    missing_font_package.put(&part, &missing_font_root);
    let mut missing_font_book = read(missing_font_package).unwrap();
    let expected_fallback = missing_font_book.workbook_normal_font.clone().unwrap();
    let saved_without_ruby_edits = write(&missing_font_book).unwrap();
    let repaired_sheet = saved_without_ruby_edits.get(&part).unwrap();
    for row in repaired_sheet.child("sheetData").unwrap().elements().take(2) {
        let properties = row
            .child("c")
            .unwrap()
            .child("is")
            .unwrap()
            .child("phoneticPr")
            .unwrap();
        assert_eq!(properties.attr("fontId"), Some("0"));
    }
    let Content::Sheets(sheets) = &mut missing_font_book.content else {
        unreachable!()
    };
    let explicit_font = Style::default();
    let mut expected_font_sizes = Vec::new();
    for row in 1..=2 {
        let cell = sheets[0].ensure_cell(row, 1);
        assert_eq!(cell.phonetic_font.as_ref(), Some(&expected_fallback));
        if row == 1 {
            cell.phonetic_font = Some(explicit_font.clone());
        }
        expected_font_sizes.push(cell.scaled_phonetic_size(cell.style.size));
        cell.phonetic_edited = true;
    }
    let repaired = read(write(&missing_font_book).unwrap()).unwrap();
    let Content::Sheets(sheets) = &repaired.content else {
        unreachable!()
    };
    for (row, size) in (1..=2).zip(expected_font_sizes) {
        let font = sheets[0]
            .cell(row, 1)
            .unwrap()
            .phonetic_font
            .as_ref()
            .unwrap();
        assert_eq!(font.size, size);
    }
    let mut first = read(package).unwrap();
    let Content::Sheets(sheets) = &mut first.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(4, 1);
    cell.phonetic_font.as_mut().unwrap().text_language = Some("zh-Hans".into());
    cell.phonetic_edited = true;
    let saved = write(&first).unwrap();
    for mut doc in [first, read(saved).unwrap()] {
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        assert_eq!(sheet.automatic_column_widths.get(&1), sheet.widths.get(&1));
        for (row, visible) in (1..=4).zip([true, false, false, true]) {
            let cell = sheet.cell(row, 1).unwrap();
            assert_eq!(cell.show_phonetic, visible);
            assert_eq!(cell.phonetic_runs[0].end, 2);
            assert_eq!(cell.phonetic_font.as_ref().unwrap().color, [23, 95, 136]);
            assert_eq!(
                cell.phonetic_font
                    .as_ref()
                    .unwrap()
                    .text_language
                    .as_deref(),
                Some(if row == 4 { "zh-Hans" } else { "ja-JP" })
            );
        }
        let printed =
            crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let readings: String = printed[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .flat_map(str::chars)
            .filter(|ch| ('ぁ'..='ゖ').contains(ch))
            .collect();
        assert_eq!(readings, "とうきょうとうきょう");
    }
}

#[test]
fn xlsx_phonetic_font_edit_preserves_extension_size_and_color() {
    const V: &str = "urn:test:font-extension";
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "東京".into();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょう".into(),
    }];
    cell.phonetic_edited = true;
    cell.phonetic_font = Some(Style {
        size: 6.5,
        color: [23, 95, 136],
        ..Style::default()
    });
    let mut package = write(&doc).unwrap();
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let font_id = |sheet: &Element| -> usize {
        ["sheetData", "row", "c", "is", "phoneticPr"]
            .into_iter()
            .try_fold(sheet, |element, name| element.child_ns(name, NS))
            .and_then(|element| element.attr("fontId"))
            .and_then(|id| id.parse().ok())
            .unwrap()
    };
    let mut styles = package.get("xl/styles.xml").unwrap();
    let font = styles
        .child_ns_mut("fonts", NS)
        .unwrap()
        .elements_mut()
        .nth(font_id(&package.get(&part).unwrap()))
        .unwrap();
    for element in [
        Element::new("v:sz").with("xmlns:v", V).with("val", "80"),
        Element::new("v:color").with("xmlns:v", V).with("rgb", "FFFF0000"),
    ] {
        font.children.insert(0, Node::Element(element));
    }
    package.put("xl/styles.xml", &styles);

    let mut book = read(package).unwrap();
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    let font = cell.phonetic_font.as_mut().unwrap();
    assert_eq!((font.size, font.color), (6.5, [23, 95, 136]));
    font.size = 7.25;
    font.color = [18, 33, 55];
    cell.phonetic_edited = true;
    let saved = write(&book).unwrap();
    let styles = saved.get("xl/styles.xml").unwrap();
    let font = styles
        .child_ns("fonts", NS)
        .unwrap()
        .elements()
        .nth(font_id(&saved.get(&part).unwrap()))
        .unwrap();
    assert_eq!(font.child_ns("sz", V).unwrap().attr("val"), Some("80"));
    assert_eq!(
        font.child_ns("color", V).unwrap().attr("rgb"),
        Some("FFFF0000")
    );
    let reopened = read(saved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    let font = cell.phonetic_font.as_ref().unwrap();
    assert_eq!(cell.phonetic_text.as_deref(), Some("とうきょう"));
    assert_eq!((font.size, font.color), (7.25, [18, 33, 55]));
}

#[test]
fn missing_or_invalid_worksheet_margins_use_normal_print_margins() {
    let book = crate::model::Document::new(crate::model::Kind::Spreadsheet);
    let source = write(&book).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let expected = PageMargins {
        left: 50.4,
        right: 50.4,
        top: 54.,
        bottom: 54.,
        header: 21.6,
        footer: 21.6,
    };

    for partial in [false, true] {
        let mut package = source.clone();
        let mut sheet = package.get(part).unwrap();
        sheet.remove_ns("pageMargins", NS);
        if partial {
            sheet.push(
                sheet
                    .new_child("pageMargins")
                    .with("left", "0")
                    .with("header", "-1"),
            );
        }
        package.put(part, &sheet);
        let book = read(package).unwrap();
        let Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        let margins = PageMargins {
            left: if partial { 0. } else { expected.left },
            ..expected
        };
        assert_eq!(sheets[0].print.page_margins(), margins);
        assert_eq!(sheets[0].print.margin, margins.left);
        assert_eq!(
            book.warnings.iter().any(|warning| warning.contains("印刷余白（header）")),
            partial,
        );
    }
}

#[test]
fn xls_conversion_accepts_only_default_materialized_worksheet_margins() {
    let package = |markup: &str| {
        let mut package = Package::default();
        let sheet = super::xml::parse(
            format!(r#"<worksheet xmlns="{NS}">{markup}</worksheet>"#).as_bytes(),
        )
        .unwrap();
        package.put("xl/worksheets/sheet1.xml", &sheet);
        package
    };
    let absent = package("");
    let partial = package(r#"<pageMargins left="0.70"/>"#);
    let defaults = package(
        r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/>"#,
    );
    for source in [&absent, &partial] {
        assert!(equivalent_for_xls(source, defaults.clone()));
        for changed in [
            r#"<pageMargins left="0.7" right="0.2"/>"#,
            r#"<pageMargins left="0.7" header="0"/>"#,
            r#"<pageMargins left="0.7" footer="-1"/>"#,
            r#"<pageMargins left="0.7" vendor="retain"/>"#,
        ] {
            assert!(!equivalent_for_xls(source, package(changed)), "{changed}");
        }
    }
    let invalid = package(r#"<pageMargins left="0" header="-1"/>"#);
    assert!(equivalent_for_xls(
        &invalid,
        package(r#"<pageMargins left="0" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/>"#),
    ));
    assert!(!equivalent_for_xls(
        &invalid,
        package(r#"<pageMargins left="0" header="0.2"/>"#),
    ));
}

#[test]
fn missing_worksheet_page_setup_uses_implicit_letter_stock() {
    let book = crate::model::Document::new(crate::model::Kind::Spreadsheet);
    let package = write(&book).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let pages = |doc: &Document| {
        crate::layout::pages(doc, &mut crate::layout::TextEngine::default()).unwrap()
    };
    let explicit = pages(&read(package.clone()).unwrap());
    assert_eq!((explicit[0].width, explicit[0].height), (595.28, 841.89));

    for empty_setup in [false, true] {
        let mut package = package.clone();
        let mut sheet = package.get(part).unwrap();
        sheet.remove_ns("pageSetup", NS);
        if empty_setup {
            sheet.push(sheet.new_child("pageSetup"));
        }
        package.put(part, &sheet);
        let book = read(package).unwrap();
        let reopened = read(write(&book).unwrap()).unwrap();
        for book in [book, reopened] {
            let Content::Sheets(sheets) = &book.content else {
                unreachable!()
            };
            assert!(sheets[0].print.automatic_paper);
            assert_eq!(sheets[0].print.paper, "Letter");
            let printed = pages(&book);
            assert_eq!((printed[0].width, printed[0].height), (612., 792.));
        }
    }
}

#[test]
fn xls_conversion_accepts_an_implicit_explicit_start_page_of_one() {
    let package = |setup: &str| {
        let mut package = Package::default();
        let worksheet = super::xml::parse(
            format!(r#"<worksheet xmlns="{NS}"><pageSetup {setup}/></worksheet>"#).as_bytes(),
        )
        .unwrap();
        package.put("xl/worksheets/sheet1.xml", &worksheet);
        package
    };
    let source = package(r#"useFirstPageNumber="true""#);
    assert!(equivalent_for_xls(
        &source,
        package(r#"useFirstPageNumber="1" firstPageNumber="1""#),
    ));
    assert!(!equivalent_for_xls(
        &source,
        package(r#"useFirstPageNumber="1" firstPageNumber="2""#),
    ));
}

#[test]
fn xls_conversion_distinguishes_print_defaults_from_changed_settings() {
    let package = |setup: Option<&str>| {
        let mut package = Package::default();
        let setup = setup.map_or_else(String::new, |attrs| format!("<pageSetup {attrs}/>"));
        let worksheet = super::xml::parse(
            format!(r#"<worksheet xmlns="{NS}">{setup}</worksheet>"#).as_bytes(),
        )
        .unwrap();
        package.put("xl/worksheets/sheet1.xml", &worksheet);
        package
    };
    let source = package(Some(""));
    assert!(equivalent_for_xls(
        &source,
        package(Some(concat!(
            r#"scale="100" fitToWidth="1" fitToHeight="1" pageOrder="downThenOver" "#,
            r#"errors="displayed" cellComments="none" blackAndWhite="0" draft="false" "#,
            r#"useFirstPageNumber="0""#,
        ))),
    ));
    for setup in [
        r#"scale="90""#,
        r#"fitToWidth="2""#,
        r#"fitToHeight="0""#,
        r#"pageOrder="overThenDown""#,
        r#"errors="blank""#,
        r#"cellComments="atEnd""#,
        r#"blackAndWhite="1""#,
        r#"draft="true""#,
        r#"useFirstPageNumber="1""#,
    ] {
        assert!(!equivalent_for_xls(&source, package(Some(setup))), "{setup}");
    }

    let explicit_one = package(Some(r#"paperSize="9" copies="1""#));
    assert!(equivalent_for_xls(
        &explicit_one,
        package(Some(r#"paperSize="9""#)),
    ));
    assert!(!equivalent_for_xls(
        &package(Some(r#"paperSize="9" copies="2""#)),
        package(Some(r#"paperSize="9""#)),
    ));

    let source = package(None);
    assert!(equivalent_for_xls(
        &source,
        package(Some(r#"orientation="portrait" paperSize="0" fitToWidth="1" fitToHeight="0""#)),
    ));
    for setup in [
        r#"orientation="landscape""#,
        r#"paperSize="9""#,
        r#"fitToWidth="2""#,
        r#"scale="90""#,
        r#"copies="2""#,
        r#"vendorSetting="keep""#,
    ] {
        assert!(!equivalent_for_xls(&source, package(Some(setup))), "{setup}");
    }
}

#[test]
fn xls_conversion_checks_fit_height_when_page_setup_is_missing() {
    let package = |fit: &str, height: Option<u32>| {
        let mut package = Package::default();
        let setup = height.map_or_else(String::new, |h| format!(r#"<pageSetup fitToHeight="{h}"/>"#));
        let xml = format!(
            r#"<worksheet xmlns="{NS}"><sheetPr><pageSetUpPr fitToPage="{fit}"/></sheetPr>{setup}</worksheet>"#
        );
        package.put("xl/worksheets/sheet1.xml", &super::xml::parse(xml.as_bytes()).unwrap());
        package
    };
    for (fit, expected) in [("1", 1), (" true ", 1), ("false", 0), ("0", 0)] {
        let source = package(fit, None);
        for height in 0..=2 {
            assert_eq!(
                equivalent_for_xls(&source, package(fit, Some(height))),
                height == expected,
                "fitToPage={fit}, fitToHeight={height}"
            );
        }
    }
}

#[test]
fn xls_conversion_accepts_a_group_containing_only_automatic_breaks() {
    let package = |markup: &str| {
        let root = super::xml::parse(
            format!(r#"<worksheet xmlns="{NS}">{markup}</worksheet>"#).as_bytes(),
        )
        .unwrap();
        let mut package = Package::default();
        package.put("xl/worksheets/sheet1.xml", &root);
        package
    };
    let rebuilt = package("");
    assert!(equivalent_for_xls(
        &package(r#"<colBreaks count="1" manualBreakCount="0"><brk id="3"/></colBreaks>"#),
        rebuilt.clone(),
    ));
    assert!(equivalent_for_xls(
        &package(&format!(
            r#"<s:colBreaks xmlns:s="{NS}" count="1" manualBreakCount="0">
            <s:brk id="3"> </s:brk>
        </s:colBreaks>"#
        )),
        rebuilt.clone(),
    ));
    assert!(!equivalent_for_xls(
        &package(r#"<colBreaks count="1" manualBreakCount="0"><brk id="3" pt="1"/></colBreaks>"#),
        rebuilt,
    ));
}

#[test]
fn padded_custom_row_format_preserves_printed_fill() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "A1:B2".into();
    sheet.ensure_cell(1, 1).input = "本文".into();
    let fill = [240, 80, 32];
    sheet.row_styles.insert(
        2,
        Style {
            fill: Some(fill),
            ..Style::default()
        },
    );
    let mut package = write(&document).unwrap();
    let path = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(path).unwrap();
    let row = root
        .child_mut("sheetData")
        .unwrap()
        .elements_mut()
        .find(|row| row.attr("r") == Some("2"))
        .unwrap();
    assert_eq!(row.attr("customFormat"), Some("1"));
    row.set("customFormat", " true ");
    package.put(path, &root);

    let imported = read(package).unwrap();
    let reopened = read(write(&imported).unwrap()).unwrap();
    let mut engine = crate::layout::TextEngine::default();
    for mut document in [imported, reopened] {
        document.recalculate();
        let pages = crate::layout::pages(&document, &mut engine).unwrap();
        assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
            matches!(draw, crate::layout::Draw::Rect { color, .. } if color[..3] == fill)
        }));
    }
}

#[test]
fn worksheet_edge_breaks_survive_save_and_split_the_print_area() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.fit_width = false;
    sheet.print.range = "A1:D4".into();
    sheet.print.row_breaks = vec![2];
    sheet.print.column_breaks = vec![2];
    for (row, col) in [(1, 1), (1, 4), (4, 1), (4, 4)] {
        sheet.ensure_cell(row, col).input = "本文".into();
    }
    let mut package = write(&doc).unwrap();
    let path = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut root = package.get(&path).unwrap();
    for (name, limit) in [("rowBreaks", "16384"), ("colBreaks", "1048576")] {
        root.child_mut(name)
            .unwrap()
            .child_mut("brk")
            .unwrap()
            .set("max", limit);
    }
    let breaks = root.child_mut("rowBreaks").unwrap();
    breaks.child_mut("brk").unwrap().set("min", "80");
    breaks.push(
        breaks
            .new_child("brk")
            .with("id", "2")
            .with("min", "0")
            .with("max", "99")
            .with("man", "1"),
    );
    breaks.set("count", "2");
    breaks.set("manualBreakCount", "2");
    package.put(&path, &root);
    let saved = write(&read(package).unwrap()).unwrap();
    assert_eq!(
        saved
            .get(&path)
            .unwrap()
            .child("rowBreaks")
            .unwrap()
            .elements()
            .count(),
        2
    );
    let mut reopened = read(saved).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.row_breaks, [2]);
    assert_eq!(sheets[0].print.column_breaks, [2]);
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 4);

    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    sheets[0].print.row_breaks.push(3);
    let edited = write(&reopened).unwrap().get(&path).unwrap();
    let breaks = edited.child("rowBreaks").unwrap();
    assert_eq!(breaks.attr("manualBreakCount"), Some("3"));
    assert_eq!(
        breaks
            .elements()
            .filter(|element| element.attr("id") == Some("2"))
            .count(),
        2
    );

    crate::sheet_edit::apply(
        &mut reopened,
        0,
        crate::sheet_edit::Axis::Column,
        crate::sheet_edit::Action::Insert,
        3,
        1,
    )
    .unwrap();
    let saved = write(&reopened).unwrap();
    let root = saved.get(&path).unwrap();
    assert_eq!(root.child("rowBreaks").unwrap().elements().count(), 3);
    let Content::Sheets(sheets) = read(saved).unwrap().content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.row_breaks, [2, 3]);
}

#[test]
fn xls_conversion_compares_the_coverage_of_split_manual_breaks() {
    let package = |markup: &str| {
        let mut package = Package::default();
        let root = super::xml::parse(
            format!(r#"<worksheet xmlns="{NS}">{markup}</worksheet>"#).as_bytes(),
        )
        .unwrap();
        package.put("xl/worksheets/sheet1.xml", &root);
        package
    };
    let split = package(&format!(
        r#"<s:rowBreaks xmlns:s="{NS}" count="2" manualBreakCount="2">
            <s:brk id="2" min="0" max="100" man="1"> </s:brk>
            <s:brk id="2" min="100" max="16383" man="1"/>
        </s:rowBreaks>"#,
    ));
    let full = package(
        r#"<rowBreaks count="1" manualBreakCount="1"><brk id="2" min="0" max="16383" man="1"/></rowBreaks>"#,
    );
    assert!(equivalent_for_xls(&split, full));
    let gap = package(
        r#"<rowBreaks count="2" manualBreakCount="2"><brk id="2" min="0" max="100" man="1"/><brk id="2" min="102" max="16383" man="1"/></rowBreaks>"#,
    );
    assert!(!equivalent_for_xls(&split, gap));
}

#[test]
fn print_name_attributes_follow_reordered_sheets_and_survive_edits() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss.push(Sheet::new("売上"));
    for sheet in ss {
        sheet.print.range = "A1:C8".into();
        sheet.print.repeat_rows = "1:1".into();
    }
    let part = "xl/workbook.xml";
    let mut package = write(&doc).unwrap();
    let mut root = package.get(part).unwrap();
    let names = root.child_ns_mut("definedNames", NS).unwrap();
    for name in names.elements_mut() {
        let comment = format!("帳票{} {}", name.attr("localSheetId").unwrap(), name.attr("name").unwrap());
        name.set("comment", &comment);
        name.set("hidden", "1");
    }
    package.put(part, &root);
    let mut doc = read(package).unwrap();
    crate::sheet_order::apply(&mut doc, 1, 0).unwrap();
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].print.range = "A2:D12".into();
    ss[1].print.repeat_rows.clear();
    ss[1].print.print_title_formula = None;
    let saved = write(&doc).unwrap();
    let root = saved.get(part).unwrap();
    let names = root.child_ns("definedNames", NS).unwrap();
    assert_eq!(workbook_name_entries(names).count(), 3);
    for entry in workbook_name_entries(names) {
        let scope: usize = entry.attr("localSheetId").unwrap().parse().unwrap();
        let name = entry.attr("name").unwrap();
        let expected = format!("帳票{} {}", 1 - scope, name);
        assert_eq!(entry.attr("comment"), Some(expected.as_str()));
        assert_eq!(entry.attr("hidden"), Some("1"));
        if scope == 0 && name == "_xlnm.Print_Area" {
            assert_eq!(entry.text(), "'売上'!$A$2:$D$12");
        }
    }
    let reopened = read(saved).unwrap();
    let Content::Sheets(ss) = reopened.content else { unreachable!() };
    assert_eq!(ss[0].print.range, "A2:D12");
    assert_eq!(ss[0].print.repeat_rows, "1:1");
    assert!(ss[1].print.repeat_rows.is_empty());
}

#[test]
fn extended_workbook_lists_keep_print_definitions_bound_to_real_sheets() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "A1".into();
    sheets[0].ensure_cell(1, 1).set_user_input("FIRST".into());
    sheets.push(Sheet::new("Two"));
    sheets[1].print.range = "B2".into();
    sheets[1].print.repeat_rows = "1:1".into();
    sheets[1].ensure_cell(1, 2).set_user_input("TITLE".into());
    sheets[1].ensure_cell(2, 2).set_user_input("SECOND".into());
    sheets[1]
        .ensure_cell(2, 3)
        .set_user_input("EXCLUDED".into());
    sheets[0].ensure_cell(1, 2).set_user_input("=Two!B2".into());
    doc.active_sheet_name = Some("Two".into());
    doc.recalculate();
    let mut package = write(&doc).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    book.ensure_namespace("f", "urn:foreign-sheets");
    book.children
        .insert(0, Node::Element(Element::new("f:sheets")));
    book.children
        .insert(0, Node::Element(Element::new("f:bookViews")));
    book.children
        .insert(0, Node::Element(Element::new("f:definedNames")));
    let container = book.child_ns_mut("sheets", NS).unwrap();
    container.set("f:marker", "list");
    container.children.insert(
        0,
        Node::Element(
            Element::new("f:sheet")
                .with("name", "Ignored")
                .with("sheetId", "999")
                .with("r:id", "unrelated"),
        ),
    );
    book.child_ns_mut("definedNames", NS).unwrap().push(
        Element::new("f:definedName")
            .with("name", "IgnoredScope")
            .with("localSheetId", "0"),
    );
    const EXTENSION: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
    book.ensure_namespace("x14", EXTENSION);
    book.child_ns_mut("sheets", NS).unwrap().push(
        Element::new("x14:sheet")
            .with("name", "Two")
            .with("sheetId", "998"),
    );
    book.child_ns_mut("definedNames", NS)
        .unwrap()
        .push(Element::value("x14:definedName", "'Two'!$Z$9").with("name", "_xlnm.Print_Area"));
    package.put("xl/workbook.xml", &book);

    let mut opened = read(package).unwrap();
    let Content::Sheets(sheets) = &mut opened.content else {
        unreachable!()
    };
    assert_eq!(sheets.len(), 2);
    assert_eq!(sheets[0].print.range, "A1:A1");
    assert_eq!(sheets[1].name, "Two");
    assert_eq!(sheets[1].print.range, "B2:B2");
    assert_eq!(sheets[1].print.repeat_rows, "1:1");
    sheets[1].ensure_cell(2, 2).set_user_input("EDITED".into());
    opened.recalculate();
    let saved = write(&opened).unwrap();
    let book = saved.get("xl/workbook.xml").unwrap();
    assert!(book.child_ns("sheets", "urn:foreign-sheets").is_some());
    let container = book.child_ns("sheets", NS).unwrap();
    assert_eq!(container.attr("f:marker"), Some("list"));
    assert_eq!(
        container
            .child_ns("sheet", "urn:foreign-sheets")
            .unwrap()
            .attr("sheetId"),
        Some("999")
    );
    let mut reopened = read(saved).unwrap();
    reopened.recalculate();
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    let [_, second] = pages.as_slice() else {
        panic!("expected one page per worksheet")
    };
    let text = second
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(
        text.contains("TITLE") && text.contains("EDITED") && !text.contains("EXCLUDED"),
        "{text:?}"
    );
    let mut renamed = reopened.clone();
    let new_name = "東京 '26 🦀";
    assert!(crate::sheet_rename::apply(&mut renamed, 1, new_name).unwrap());
    let saved = write(&renamed).unwrap();
    let book = saved.get("xl/workbook.xml").unwrap();
    assert_eq!(
        book.child_ns("sheets", NS)
            .unwrap()
            .child_ns("sheet", EXTENSION)
            .unwrap()
            .attr("name"),
        Some("Two")
    );
    assert_eq!(
        book.child_ns("definedNames", NS)
            .unwrap()
            .child_ns("definedName", EXTENSION)
            .unwrap()
            .text(),
        "'Two'!$Z$9"
    );
    let mut renamed = read(saved).unwrap();
    assert_eq!(renamed.active_sheet_name.as_deref(), Some(new_name));
    let Content::Sheets(sheets) = &renamed.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cell(1, 2).unwrap().input, "='東京 ''26 🦀'!B2");
    assert_eq!(sheets[1].name, new_name);
    assert_eq!(sheets[1].print.range, "B2:B2");
    assert_eq!(sheets[1].print.repeat_rows, "1:1");
    renamed.recalculate();
    let pages = crate::layout::pages(&renamed, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[1].label, new_name);

    let mut deleted = reopened.clone();
    let Content::Sheets(sheets) = &deleted.content else {
        unreachable!()
    };
    let removed_part = sheets[0].source_part.clone().unwrap();
    crate::sheet_delete::apply(&mut deleted, 0).unwrap();
    let saved = write(&deleted).unwrap();
    assert!(!saved.parts.contains_key(&removed_part));
    let book = saved.get("xl/workbook.xml").unwrap();
    assert!(book.child_ns("sheets", "urn:foreign-sheets").is_some());
    assert!(book.child_ns("bookViews", "urn:foreign-sheets").is_some());
    assert!(
        book.child_ns("definedNames", "urn:foreign-sheets")
            .is_some()
    );
    let definitions = book.child_ns("definedNames", NS).unwrap();
    assert_eq!(
        definitions
            .child_ns("definedName", "urn:foreign-sheets")
            .unwrap()
            .attr("localSheetId"),
        Some("0")
    );
    let mut deleted = read(saved).unwrap();
    assert_eq!(deleted.active_sheet_name.as_deref(), Some("Two"));
    let Content::Sheets(sheets) = &deleted.content else {
        unreachable!()
    };
    assert_eq!(sheets.len(), 1);
    assert_eq!(sheets[0].print.range, "B2:B2");
    assert_eq!(sheets[0].print.repeat_rows, "1:1");
    deleted.recalculate();
    let pages = crate::layout::pages(&deleted, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].label, "Two");

    assert!(crate::sheet_order::apply(&mut reopened, 1, 0).unwrap());
    let moved = write(&reopened).unwrap();
    let book = moved.get("xl/workbook.xml").unwrap();
    for name in ["definedNames", "bookViews", "sheets"] {
        assert!(
            book.child_ns(name, "urn:foreign-sheets").is_some(),
            "{name}"
        );
    }
    let container = book.child_ns("sheets", NS).unwrap();
    assert_eq!(
        container.elements().next().unwrap().attr("sheetId"),
        Some("999")
    );
    let mut reopened = read(moved).unwrap();
    assert_eq!(reopened.active_sheet_name.as_deref(), Some("Two"));
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(
        (
            sheets[0].name.as_str(),
            sheets[0].print.range.as_str(),
            sheets[0].print.repeat_rows.as_str()
        ),
        ("Two", "B2:B2", "1:1")
    );
    assert_eq!(sheets[1].print.range, "A1:A1");
    reopened.recalculate();
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].label, "Two");
    assert!(crate::sheet_visibility::apply(&mut reopened, 0, SheetVisibility::Hidden).unwrap());
    let saved = write(&reopened).unwrap();
    let book = saved.get("xl/workbook.xml").unwrap();
    assert_eq!(
        workbook_sheets(&book).next().unwrap().attr("state"),
        Some("hidden")
    );
}

#[test]
fn implicit_start_page_survives_xlsx_save_and_xls_conversion() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.first_page_number = Some(1);
    sheets[0].name = "会計, '集計'".into();
    sheets[0].print.range = "A1:B2,F:F,7:7,D4:E5".into();
    sheets[0].print.repeat_rows = "1:2".into();
    sheets[0].print.repeat_columns = "A:A".into();
    sheets[0].print.row_breaks = vec![2];
    sheets[0].print.partial_column_breaks = vec![PartialPageBreak {
        position: 3,
        first: 2,
        last: 5,
    }];
    let mut package = write(&doc).unwrap();
    let mut workbook = package.get("xl/workbook.xml").unwrap();
    workbook
        .child_ns_mut("sheets", NS)
        .unwrap()
        .child_ns_mut("sheet", NS)
        .unwrap()
        .remove_attribute("state");
    let titles = workbook
        .child_ns_mut("definedNames", NS)
        .unwrap()
        .elements_mut()
        .find(|name| name.attr("name") == Some("_xlnm.Print_Titles"))
        .unwrap();
    let text = titles.text();
    let regions = defined_areas(&text);
    let [rows, columns] = regions.as_slice() else {
        unreachable!()
    };
    let (sheet, _) = rows.rsplit_once('!').unwrap();
    titles.children = vec![Node::Text(format!("{columns},{sheet}!$2:$2,{sheet}!$1:$1"))];
    package.put("xl/workbook.xml", &workbook);
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut worksheet = package.get(&part).unwrap();
    for name in ["rowBreaks", "colBreaks"] {
        let group = worksheet.child_ns_mut(name, NS).unwrap();
        group.remove_attribute("count");
        group.remove_attribute("manualBreakCount");
    }
    let row_breaks = worksheet.child_ns_mut("rowBreaks", NS).unwrap();
    row_breaks.set("count", "3");
    row_breaks.set("manualBreakCount", "2");
    row_breaks.child_mut("brk").unwrap().set("max", "100");
    row_breaks.push(
        row_breaks
            .new_child("brk")
            .with("id", "2")
            .with("min", "101")
            .with("max", "16383")
            .with("man", "1"),
    );
    row_breaks.push(
        row_breaks
            .new_child("brk")
            .with("id", "5")
            .with("man", "false"),
    );
    let setup = worksheet.child_ns_mut("pageSetup", NS).unwrap();
    setup.remove_attribute("firstPageNumber");
    setup.set("paperSize", "1");
    setup.remove_attribute("horizontalDpi");
    setup.remove_attribute("verticalDpi");
    setup.remove_attribute("scale");
    setup.remove_attribute("fitToWidth");
    setup.remove_attribute("fitToHeight");
    let properties = worksheet
        .child_ns_mut("sheetPr", NS)
        .unwrap()
        .child_ns_mut("pageSetUpPr", NS)
        .unwrap();
    properties.set("autoPageBreaks", "false");
    let options = worksheet.child_ns_mut("printOptions", NS).unwrap();
    options.set("gridLines", "true");
    options.set("gridLinesSet", "false");
    options.set("headings", "true");
    options.set("horizontalCentered", "true");
    let header = worksheet.child_ns_mut("headerFooter", NS).unwrap();
    header.set("differentFirst", "true");
    header.set("differentOddEven", "true");
    header.child_ns_mut("oddHeader", NS).unwrap().children =
        vec![Node::Text("&C_x5370_刷見出し_xD83D__xDE00_".into())];
    worksheet
        .child_ns_mut("pageMargins", NS)
        .unwrap()
        .set("left", "0.7");
    for (defaults, dpi) in [("false", [Some(600); 2]), ("true", [None; 2])] {
        worksheet
            .child_ns_mut("pageSetup", NS)
            .unwrap()
            .set("usePrinterDefaults", defaults);
        package.put(&part, &worksheet);
        let bytes = package.parts.get_mut(&part).unwrap();
        let declaration_end = bytes.windows(2).position(|pair| pair == b"?>").unwrap();
        bytes.drain(..declaration_end + 2);
        bytes.splice(..0, b"\r\n".iter().copied());
        bytes.extend_from_slice(b"\r\n");
        let mut doc = read(package.clone()).unwrap();
        let saved = write(&doc).unwrap().get(&part).unwrap();
        let setup = saved.child_ns("pageSetup", NS).unwrap();
        assert!(setup.attr("firstPageNumber").is_none());
        assert_eq!(setup.attr("useFirstPageNumber"), Some("1"));
        for name in ["scale", "fitToWidth", "fitToHeight"] {
            assert!(setup.attr(name).is_none(), "{name}");
        }

        let path =
            std::env::temp_dir().join(format!("wxele-first-page-{}.xls", std::process::id()));
        let result =
            super::legacy::write_xls(&mut doc, &path).and_then(|()| super::legacy::read_xls(&path));
        let _ = std::fs::remove_file(path);
        let reopened = result.unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.first_page_number, Some(1));
        assert_eq!(sheets[0].print.row_breaks, [2]);
        assert_eq!(
            sheets[0].print.partial_column_breaks,
            [PartialPageBreak {
                position: 3,
                first: 2,
                last: 5
            }]
        );
        assert_eq!(sheets[0].print.print_dpi, dpi);
        assert_eq!(sheets[0].print.scale, 1.);
        assert_eq!(sheets[0].print.fit_pages, Some([1, 1]));
        assert!(!sheets[0].show_auto_page_breaks);
        assert!(!sheets[0].print.grid);
        assert!(sheets[0].print.headings);
        assert!(sheets[0].print.center_horizontal);
        let print = &sheets[0].print;
        assert_eq!(print.range, "A1:B2,F:F,7:7,D4:E5");
        assert_eq!(print.repeat_rows, "1:2");
        assert_eq!(print.repeat_columns, "A:A");
        assert_eq!(print.header, "&C印刷見出し😀");
        let variants = print.header_footer_variants.as_ref().unwrap();
        assert!(variants.different_first && variants.different_odd_even);
        assert!(variants.first_header.is_empty() && variants.even_header.is_empty());
        let xlsx_again = read(write(&reopened).unwrap()).unwrap();
        let Content::Sheets(sheets) = xlsx_again.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].name, "会計, '集計'");
        assert_eq!(sheets[0].print.range, "A1:B2,F:F,7:7,D4:E5");
        assert_eq!(sheets[0].print.page_margins().left, 50.4);
    }
}

#[cfg(test)]
fn equivalent_for_xls(source: &Package, rebuilt: Package) -> bool {
    xls_conversion_difference(source, rebuilt).is_none()
}

// A legacy note without a VML drawing has no explicit shape to compare.
// Permit only the comment syntax which the BIFF note writer can reproduce.
fn simple_note_markup(element: &Element, parent: &str) -> bool {
    let name = element.local();
    let attributes: &[&str] = match (parent, name) {
        ("", "comments")
        | ("comments", "authors" | "commentList")
        | ("comment", "text")
        | ("text", "r")
        | ("r", "rPr") => &[],
        ("authors", "author") | ("text" | "r", "t") => &["xml:space"],
        ("commentList", "comment") => &["ref", "authorId"],
        ("rPr", "color") => &["rgb"],
        ("rPr", "b" | "i" | "strike" | "rFont" | "charset" | "sz" | "u" | "vertAlign") => &["val"],
        _ => return false,
    };
    if element.namespace_uri() != Some(NS)
        || element.attrs.iter().any(|(key, _)| {
            !(attributes.contains(&key.as_str()) || parent.is_empty() && key == "xmlns")
        })
    {
        return false;
    }
    let value = element.attr("val");
    let valid = match name {
        "author" | "t" => matches!(
            element.attr("xml:space"),
            None | Some("default" | "preserve")
        ),
        "rFont" => value.is_some_and(|s| !s.is_empty() && s == s.trim()),
        "charset" => value.is_some_and(|s| s.parse::<u8>().is_ok()),
        "sz" => value
            .and_then(|s| s.parse::<f32>().ok())
            .is_some_and(|s| (1. ..=409.).contains(&s)),
        "color" => element.attr("rgb").is_some_and(|s| {
            s.len() == 8
                && s.bytes().all(|b| b.is_ascii_hexdigit())
                && s[..2].eq_ignore_ascii_case("ff")
        }),
        "b" | "i" | "strike" => matches!(value, None | Some("0" | "1" | "true" | "false")),
        "u" => matches!(value, None | Some("none" | "single" | "double")),
        "vertAlign" => matches!(value, Some("baseline" | "superscript" | "subscript")),
        _ => true,
    };
    if !valid
        || !element.children.iter().all(|child| match child {
            Node::Element(child) => simple_note_markup(child, name),
            Node::Text(text) => matches!(name, "author" | "t") || text.trim().is_empty(),
            Node::Raw(_) => false,
        })
    {
        return false;
    }
    let children: Vec<_> = element.elements().map(Element::local).collect();
    match name {
        "comments" => children == ["authors", "commentList"],
        "comment" => children == ["text"],
        "text" => {
            children == ["t"] || !children.is_empty() && children.iter().all(|&name| name == "r")
        }
        "r" => children == ["t"] || children == ["rPr", "t"],
        "rPr" => {
            children
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == children.len()
        }
        _ => true,
    }
}

fn canonical_note_run_markup(
    mut comments: Element,
    colors: &super::colors::WorkbookColors,
    mode: PrintNotes,
) -> Option<Element> {
    if !simple_note_markup(&comments, "") {
        return None;
    }
    let base = Style {
        size: note_print_text_size(mode),
        color: [0; 3],
        ..Style::default()
    };
    for comment in comments.child_ns_mut("commentList", NS)?.elements_mut() {
        for run in comment.child_ns_mut("text", NS)?.elements_mut() {
            if run.local() != "r" {
                continue;
            }
            let (style, script) = run.child_ns("rPr", NS).map_or_else(
                || (base.clone(), 0),
                |properties| note_font_style(properties, colors, &base),
            );
            run.remove_ns("rPr", NS);
            run.children.insert(
                0,
                Node::Element(legacy_note_properties(&LegacyNoteRun {
                    start: 0,
                    style,
                    script,
                })),
            );
            run.child_ns_mut("t", NS)?.set("xml:space", "preserve");
        }
    }
    Some(comments)
}

fn compare_notes_without_shapes(source: &Package, rebuilt: &Package) -> Option<(Package, Package)> {
    const TYPES: &str = "[Content_Types].xml";
    const CONTENT_TYPE_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
    const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const REL_TYPE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
    let mut normalized = None;
    let worksheets = source
        .parts
        .keys()
        .filter(|part| part.starts_with("xl/worksheets/") && part.ends_with(".xml"));
    for sheet in worksheets {
        let (Some(old), Some(new)) = (
            note_part(source, sheet).ok()?,
            note_part(rebuilt, sheet).ok()?,
        ) else {
            continue;
        };
        if note_drawing_part(source, sheet).ok()?.is_some() {
            continue;
        }
        let drawing = note_drawing_part(rebuilt, sheet).ok()??;
        let comments = source.get(&old).ok()?;
        if !simple_note_markup(&comments, "") {
            continue;
        }
        let authors = legacy_note_authors(Some(&comments));
        let mut cells = std::collections::BTreeSet::new();
        if !legacy_note_elements(Some(&comments)).all(|comment| {
            let author = comment
                .attr("authorId")
                .and_then(|id| id.parse::<usize>().ok());
            let cell = comment.attr("ref").and_then(parse_address);
            author
                .and_then(|id| authors.get(id))
                .is_some_and(|author| thread_placeholder_id(author).is_none())
                && cell.is_some_and(|(row, col)| {
                    (1..=65_536).contains(&row)
                        && (1..=256).contains(&col)
                        && cells.insert((row, col))
                })
        }) || cells.is_empty()
        {
            continue;
        }
        let rels = super::charts::relpath(sheet);
        let mut original_rels = source.get(&rels).ok()?;
        let mut candidate_rels = rebuilt.get(&rels).ok()?;
        let original_count = original_rels.elements().count();
        let is_note_rel = |rel: &Element, part: &str, typ: &str| {
            rel.namespace_uri() == Some(REL_NS)
                && rel.local() == "Relationship"
                && rel.attrs.len() == 3
                && rel.attr("Id").is_some()
                && rel.attr("Type") == Some(typ)
                && rel
                    .attr("Target")
                    .and_then(|target| resolve_part(sheet, target).ok())
                    .as_deref()
                    == Some(part)
        };
        original_rels
            .children
            .retain(|node| !matches!(node, Node::Element(rel) if is_note_rel(rel, &old, REL_TYPE)));
        if original_rels.elements().count() + 1 != original_count {
            continue;
        }
        candidate_rels.children.retain(|node| !matches!(node, Node::Element(rel) if
            is_note_rel(rel, &new, REL_TYPE)
                || is_note_rel(rel, &drawing, "http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing")
        ));
        let (original, candidate) =
            normalized.get_or_insert_with(|| (source.clone(), rebuilt.clone()));
        for (package, rels_root, parts) in [
            (
                original,
                original_rels,
                &[(
                    &old,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
                )][..],
            ),
            (
                &mut *candidate,
                candidate_rels,
                &[
                    (
                        &new,
                        "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
                    ),
                    (
                        &drawing,
                        "application/vnd.openxmlformats-officedocument.vmlDrawing",
                    ),
                ][..],
            ),
        ] {
            let mut types = package.get(TYPES).ok()?;
            for &(part, content_type) in parts {
                let before = types.elements().count();
                types.children.retain(|node| !matches!(node, Node::Element(entry) if
                    entry.namespace_uri() == Some(CONTENT_TYPE_NS)
                        && entry.local() == "Override"
                        && entry.attrs.len() == 2
                        && entry.attr("ContentType") == Some(content_type)
                        && entry.attr("PartName").is_some_and(|name| name.trim_start_matches('/') == *part)
                ));
                if types.elements().count() + 1 != before {
                    return None;
                }
                package.parts.remove(part)?;
            }
            package.put(TYPES, &types);
            if rels_root
                .children
                .iter()
                .all(|node| matches!(node, Node::Text(text) if text.trim().is_empty()))
                && rels_root.attrs.len() == 1
                && rels_root.attr("xmlns") == Some(REL_NS)
            {
                package.parts.remove(&rels);
            } else {
                package.put(&rels, &rels_root);
            }
        }
        let mut worksheet = candidate.get(sheet).ok()?;
        worksheet.remove_ns("legacyDrawing", NS);
        let base = source.get(sheet).ok()?;
        if base.attr("xmlns:r").is_none() {
            worksheet.remove_attribute("xmlns:r");
            worksheet.resolve_created_namespaces();
        }
        candidate.put(sheet, &worksheet);
    }
    normalized
}

#[test]
fn xls_conversion_reports_the_cell_of_an_absolute_note() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].name = "印刷".into();
    sheets[0].legacy_notes.insert(
        "B2".into(),
        serde_json::from_value(serde_json::json!({
            "author": "作成者",
            "text": "確認事項",
            "visible": true
        }))
        .unwrap(),
    );
    let mut package = write(&doc).unwrap();
    let part = "xl/drawings/wxele-notes1.vml";
    let mut drawing = package.get(part).unwrap();
    drawing
        .child_ns_mut("shape", NOTE_VML)
        .unwrap()
        .child_ns_mut("ClientData", "urn:schemas-microsoft-com:office:excel")
        .unwrap()
        .remove_ns("Anchor", "urn:schemas-microsoft-com:office:excel");
    package.put(part, &drawing);
    let mut doc = read(package).unwrap();
    let error = import_xls_notes(&mut doc).unwrap_err();
    assert!(
        error.contains("印刷!B2") && error.contains("絶対位置"),
        "{error}"
    );
}

#[test]
fn xls_export_accepts_supported_note_markup_without_a_vml_shape() {
    let doc = Document::new(Kind::Spreadsheet);
    let mut source = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let rels = super::charts::relpath(part);
    let note = "xl/comments1.xml";
    source.put(&rels, &super::xml::parse(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rNote" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/></Relationships>"#).unwrap());
    add_type(
        &mut source,
        "/xl/comments1.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
    )
    .unwrap();
    let note_xml = format!(
        r#"<comments xmlns="{NS}"><authors><author>Author</author></authors><commentList><comment ref="A2" authorId="0"><text><r><rPr><rFont val="sans-serif"/><charset val="128"/><sz val="32"/></rPr><t>骨</t></r><r><rPr><sz val="24"/></rPr><t>🦀</t></r></text></comment></commentList></comments>"#
    );
    source.put(note, &super::xml::parse(note_xml.as_bytes()).unwrap());
    let path = std::env::temp_dir().join(format!("wxele-simple-note-{}.xls", std::process::id()));
    let mut imported = read(source.clone()).unwrap();
    super::save(&mut imported, &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    let saved = &sheets[0].legacy_notes["A2"];
    assert_eq!(saved.text, "骨🦀");
    assert_eq!(saved.author, "Author");
    assert!(!saved.visible);
    assert_eq!(saved.runs[0].style.text_language.as_deref(), Some("ja-JP"));
    assert_eq!(saved.runs[1].style.size, 24.);
    let mut unsupported = source.get(note).unwrap();
    unsupported
        .child_mut("commentList")
        .unwrap()
        .child_mut("comment")
        .unwrap()
        .set("shapeId", "7");
    source.put(note, &unsupported);
    assert!(super::save(&mut read(source).unwrap(), &path).is_err());
    assert!(!path.exists());
}

fn same_styles_with_defaults(original: &[u8], candidate: &[u8]) -> bool {
    let normalize = |bytes: &[u8]| -> Option<Element> {
        let mut root = super::xml::parse(bytes).ok()?;
        if root.namespace_uri() != Some(NS) || root.local() != "styleSheet" {
            return None;
        }
        if !super::xml::same_markup(bytes, &root.bytes()) {
            return None;
        }
        for section in root
            .elements_mut()
            .filter(|node| node.namespace_uri() == Some(NS))
        {
            let record = match section.local() {
                "numFmts" => "numFmt",
                "fonts" => "font",
                "fills" => "fill",
                "borders" => "border",
                "cellStyleXfs" | "cellXfs" => "xf",
                "cellStyles" => "cellStyle",
                "dxfs" => "dxf",
                _ => continue,
            };
            if let Some(count) = section.attr("count")
                && count.trim().parse::<usize>() == Ok(section.elements().count())
                && section
                    .elements()
                    .all(|item| item.local() == record && item.namespace_uri() == Some(NS))
            {
                section.remove_attribute("count");
            }
        }
        let palettes = root
            .elements()
            .filter(|node| node.local() == "colors" && node.namespace_uri() == Some(NS));
        if palettes.count() == 1
            && root
                .child_ns("colors", NS)
                .is_some_and(anonymous_styles::is_explicit_default_palette)
        {
            root.remove_ns("colors", NS);
        }
        Some(root)
    };
    normalize(original)
        .zip(normalize(candidate))
        .is_some_and(|(original, candidate)| {
            super::xml::same_markup_ignoring_redundant_bindings(
                &original.bytes(),
                &candidate.bytes(),
            )
        })
}

#[test]
fn xls_conversion_preserves_default_cells_beside_phonetic_styles() {
    let mut original = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut original.content else {
        unreachable!()
    };
    let ruby = sheets[0].ensure_cell(1, 1);
    ruby.input = "東京".into();
    ruby.original_input = Some(ruby.input.clone());
    ruby.style.font = "Noto Sans CJK JP".into();
    ruby.style.size = 16.;
    ruby.phonetic_text = Some("とうきょう".into());
    ruby.phonetic_runs.push(PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょう".into(),
    });
    ruby.show_phonetic = true;
    sheets[0].ensure_cell(2, 2).input = "=B1*2".into();
    let mut package = write(&original).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut sheet = package.get(part).unwrap();
    {
        let data = sheet.child_mut("sheetData").unwrap();
        let mut rows = data.elements_mut();
        let mut implicit = Element::new("c").with("r", "B1").with("t", "n");
        implicit.push(Element::value("v", "5"));
        rows.next().unwrap().push(implicit);
        let second = rows.next().unwrap();
        let mut explicit = Element::new("c").with("r", "A2").with("s", "0");
        explicit.push(Element::value("v", "3"));
        second.children.insert(0, Node::Element(explicit));
    }
    package.put(part, &sheet);

    let path = std::env::temp_dir().join(format!("wxele-default-with-ruby-{}.xls", new_chart_id()));
    super::save(&mut read(package).unwrap(), &path).unwrap();
    let mut reopened = super::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    let cells = &sheets[0].cells;
    assert_eq!(cells["A1"].phonetic_text.as_deref(), Some("とうきょう"));
    assert_eq!(cells["A2"].style.font, "Calibri");
    assert_eq!(cells["B1"].style.font, "Calibri");
    assert_eq!(cells["B2"].display, "10");
}

#[test]
fn xls_conversion_accepts_an_explicit_numeric_cell_type() {
    let mut original = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut original.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "5".into();
    sheets[0].ensure_cell(1, 2).input = "=A1*2".into();
    original.recalculate();
    let canonical = write(&original).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut modified = canonical.clone();
    let mut sheet = modified.get(part).unwrap();
    let row = sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap();
    for cell in row.elements_mut() {
        cell.set("t", "n");
    }
    modified.put(part, &sheet);
    assert_eq!(xls_conversion_difference(&modified, canonical.clone()), None);
    let path = std::env::temp_dir().join(format!("wxele-explicit-numeric-{}.xls", new_chart_id()));
    super::save(&mut read(modified.clone()).unwrap(), &path).unwrap();
    let mut reopened = super::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["B1"].input, "=(A1*2)");
    assert_eq!(sheets[0].cells["B1"].display, "10");

    sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap()
        .set("t", "b");
    modified.put(part, &sheet);
    assert_eq!(
        xls_conversion_difference(&modified, canonical).as_deref(),
        Some(part)
    );
}

#[test]
fn xls_conversion_keeps_conditional_borders_with_repeated_style_namespaces() {
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/条件付き罫線.xlsx");
    let mut doc = super::open(&sample).unwrap();
    let path = std::env::temp_dir().join(format!(
        "wxele-conditional-borders-{}.xls",
        std::process::id()
    ));
    super::save(&mut doc, &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    assert_eq!(sheets[0].conditional_rules.len(), 4);
    assert!(
        sheets[0]
            .conditional_rules
            .iter()
            .all(|rule| { rule.format.borders != DifferentialBorders::default() })
    );
}

#[test]
fn xls_conversion_accepts_omitted_style_counts_but_checks_the_records() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "日本語".into();
    cell.style.bold = true;
    let mut package = write(&doc).unwrap();
    let part = "xl/styles.xml";
    let mut styles = package.get(part).unwrap();
    for section in styles.elements_mut() {
        section.remove_attribute("count");
    }
    let mut unknown = styles.bytes();
    unknown.extend_from_slice(b"<?vendor retain?>");
    assert!(!same_styles_with_defaults(&unknown, &styles.bytes()));
    package.put(part, &styles);
    let path = std::env::temp_dir().join(format!("wxele-style-counts-{}.xls", std::process::id()));
    super::save(&mut read(package.clone()).unwrap(), &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    assert!(sheets[0].cells["A1"].style.bold);
    assert_eq!(sheets[0].cells["A1"].input, "日本語");

    let invalid_count = styles.child_mut("cellXfs").unwrap();
    invalid_count.set("count", "99");
    package.put(part, &styles);
    assert!(super::save(&mut read(package).unwrap(), &path).is_err());
    assert!(!path.exists());
}

#[test]
fn new_xlsx_does_not_freeze_default_rows_before_ruby_is_added() {
    for manual in [false, true] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        if manual {
            sheets[0].default_row_height_custom = Some(true);
        }
        sheets[0].ensure_cell(2, 1).set_input("山田".into());
        let reopened = read(write(&doc).unwrap()).unwrap();
        let Content::Sheets(sheets) = &reopened.content else { unreachable!() };
        assert_eq!(sheets[0].default_row_height, crate::model::default_row_height());
        assert_eq!(sheets[0].first_autofit_row_for_cell(2, 1), (!manual).then_some(2));
    }
}

#[test]
fn xls_conversion_preserves_default_row_height_and_designation() {
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/セル書式.xlsx");
    let original = super::open(&sample).unwrap();
    let path =
        std::env::temp_dir().join(format!("wxele-default-height-{}.xls", std::process::id()));
    let xlsx = path.with_extension("xlsx");
    for custom in [false, true] {
        let mut doc = original.clone();
        if custom {
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].default_row_height_custom = Some(true);
        }
        for output in [&path, &xlsx, &path] {
            super::save(&mut doc, output).unwrap();
            doc = super::open(output).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].default_row_height, 20.);
            assert_eq!(sheets[0].default_row_height_custom, Some(custom));
            assert!(sheets[0].cells["A1"].input.contains("Tiếng Việt"));
        }
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(xlsx).unwrap();
}

#[test]
fn xls_conversion_accepts_equivalent_column_width_encodings() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "書式".into();
    sheets[0].default_column_width = 64.;
    sheets[0].widths.insert(1, 100.5);
    let mut package = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let format = root.child_ns_mut("sheetFormatPr", NS).unwrap();
    format.set(
        "defaultColWidth",
        &format!("{}0", format.attr("defaultColWidth").unwrap()),
    );
    let col = root
        .child_ns_mut("cols", NS)
        .unwrap()
        .child_ns_mut("col", NS)
        .unwrap();
    col.set("width", &format!("{}0", col.attr("width").unwrap()));
    package.put(part, &root);
    let path = std::env::temp_dir().join(format!("wxele-column-widths-{}.xls", std::process::id()));
    super::save(&mut read(package.clone()).unwrap(), &path).unwrap();
    let saved = super::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = saved.content else {
        unreachable!()
    };
    assert!((sheets[0].default_column_width - 64.).abs() < 0.03);
    assert!((sheets[0].widths[&1] - 100.5).abs() < 0.03);

    let col = root
        .child_ns_mut("cols", NS)
        .unwrap()
        .child_ns_mut("col", NS)
        .unwrap();
    col.set("vendorWidth", "12345");
    package.put(part, &root);
    assert!(super::save(&mut read(package).unwrap(), &path).is_err());
    assert!(!path.exists());
}

#[path = "xlsx_anonymous_styles.rs"]
mod anonymous_styles;

#[test]
fn xls_conversion_preserves_grouped_hidden_columns() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "列見出し".into();
    sheet.ensure_cell(1, 4).input = "表示列".into();
    sheet.widths.insert(1, 100.5);
    sheet.hidden_columns.extend([2, 3]);
    sheet.print.repeat_columns = "A:A".into();
    let mut package = write(&document).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let columns = root.child_ns_mut("cols", NS).unwrap();
    let mut range = columns
        .elements()
        .find(|column| column.attr("min") == Some("2"))
        .unwrap()
        .clone();
    assert_eq!(
        (range.attr("min"), range.attr("max")),
        (Some("2"), Some("2"))
    );
    range.set("max", "3");
    let mut first = columns.child_ns("col", NS).unwrap().clone();
    let width = first.attr("width").unwrap();
    first.set(
        "width",
        &format!("{width}{}", if width.contains('.') { "0" } else { ".0" }),
    );
    first.remove_attribute("customWidth");
    first.remove_attribute("hidden");
    columns.remove_ns("col", NS);
    columns.push(first);
    columns.push(range);
    package.put(part, &root);

    let path = std::env::temp_dir().join(format!(
        "wxele-hidden-column-band-{}.xls",
        std::process::id()
    ));
    super::save(&mut read(package.clone()).unwrap(), &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    assert!(sheets[0].hidden_columns.iter().copied().eq([2, 3]));
    assert!((sheets[0].widths[&1] - 100.5).abs() < 0.03);
    assert_eq!(sheets[0].print.repeat_columns, "A:A");

    root.child_ns_mut("cols", NS)
        .unwrap()
        .child_ns_mut("col", NS)
        .unwrap()
        .set("customWidth", "0");
    package.put(part, &root);
    assert!(super::save(&mut read(package.clone()).unwrap(), &path).is_err());
    assert!(!path.exists());

    let col = root
        .child_ns_mut("cols", NS)
        .unwrap()
        .child_ns_mut("col", NS)
        .unwrap();
    col.remove_attribute("customWidth");
    col.set("vendor", "retain");
    package.put(part, &root);
    assert!(super::save(&mut read(package).unwrap(), &path).is_err());
    assert!(!path.exists());
}

// The writer can expand an imported column range into individual columns.
// Compare the effective bands before restoring the original grouping.
fn same_column_bands(original: &Element, candidate: &Element, digit_width: f64) -> bool {
    if !original.attrs.is_empty() || !candidate.attrs.is_empty() {
        return false;
    }
    let spans = |columns: &Element| {
        let mut previous = 0;
        columns
            .children
            .iter()
            .map(|node| {
                let Node::Element(col) = node else {
                    return None;
                };
                if col.namespace_uri() != Some(NS)
                    || col.local() != "col"
                    || !col.children.is_empty()
                {
                    return None;
                }
                let first = col.attr("min")?.parse::<u32>().ok()?;
                let last = col.attr("max")?.parse::<u32>().ok()?;
                if first <= previous || first > last || last > 16_384 {
                    return None;
                }
                previous = last;
                let mut properties = col.clone();
                properties.remove_attribute("min");
                properties.remove_attribute("max");
                let width = stored_column_points(col.attr("width"), digit_width);
                if width.is_some() {
                    properties.remove_attribute("width");
                }
                let custom = properties.attr("customWidth").map(str::to_owned);
                properties.remove_attribute("customWidth");
                if matches!(properties.attr("hidden"), Some("0" | "false")) {
                    properties.remove_attribute("hidden");
                }
                properties.attrs.sort_unstable();
                Some((
                    first..=last,
                    (properties.bytes(), width.map(f32::to_bits), custom),
                ))
            })
            .collect::<Option<Vec<_>>>()
    };
    let (Some(original), Some(candidate)) = (spans(original), spans(candidate)) else {
        return false;
    };
    type ColumnProperties = (Vec<u8>, Option<u32>, Option<String>);
    fn columns(
        spans: &[(std::ops::RangeInclusive<u32>, ColumnProperties)],
    ) -> impl Iterator<Item = (u32, &ColumnProperties)> {
        spans
            .iter()
            .flat_map(|(range, properties)| range.clone().map(move |column| (column, properties)))
    }
    let mut original = columns(&original);
    let mut candidate = columns(&candidate);
    loop {
        match (original.next(), candidate.next()) {
            (None, None) => return true,
            (Some((a, (old, old_width, old_custom))), Some((b, (new, new_width, new_custom))))
                if a == b
                    && old == new
                    && old_width == new_width
                    && (old_custom == new_custom
                        // Regeneration annotates an explicit numeric width.
                        // A source can supply that width with no annotation.
                        || old_width.is_some() && old_custom.is_none()
                            && new_custom.as_deref() == Some("1")) => {}
            _ => return false,
        }
    }
}

fn restore_equivalent_sheet_dimensions(
    original: &Element,
    candidate: &mut Element,
    digit_width: f64,
) -> bool {
    let restore = |source: &Element,
                   destination: &mut Element,
                   attribute,
                   decode: fn(Option<&str>, f64) -> Option<f32>| {
        if let Some(width) = source.attr(attribute)
            && destination.attr(attribute) != Some(width)
            && let Some(points) = decode(Some(width), digit_width)
            && decode(destination.attr(attribute), digit_width) == Some(points)
        {
            destination.set(attribute, width);
            return true;
        }
        false
    };
    let mut changed = false;
    if let (Some(source), Some(destination)) = (
        original.child_ns("sheetFormatPr", NS),
        candidate.child_ns_mut("sheetFormatPr", NS),
    ) {
        changed |= restore(
            source,
            destination,
            "defaultColWidth",
            default_column_points_with_padding,
        );
        if let Some(value) = source.attr("customHeight")
            && destination.attr("customHeight") != Some(value)
            && same_print_boolean(value, destination.attr("customHeight").unwrap_or("0"))
        {
            destination.set("customHeight", value);
            changed = true;
        }
    }
    if let (Some(source), Some(destination)) = (
        original.child_ns("cols", NS),
        candidate.child_ns_mut("cols", NS),
    ) {
        if !super::xml::same_markup(&source.bytes(), &destination.bytes())
            && same_column_bands(source, destination, digit_width)
        {
            *destination = source.clone();
            return true;
        }
        for (old, new) in source.elements().zip(destination.elements_mut()) {
            if old.namespace_uri() == Some(NS)
                && new.namespace_uri() == Some(NS)
                && old.local() == "col"
                && new.local() == "col"
                && old.attr("min") == new.attr("min")
                && old.attr("max") == new.attr("max")
            {
                changed |= restore(old, new, "width", stored_column_points);
            }
        }
    }
    changed
}

fn restore_implicit_worksheet_metadata(original: &Element, candidate: &mut Element) -> bool {
    let mut changed = false;
    for (name, attribute, value) in [
        ("dimension", "ref", None),
        ("sheetFormatPr", "defaultRowHeight", Some("15")),
    ] {
        if original.child_ns(name, NS).is_none()
            && candidate.child_ns(name, NS).is_some_and(|element| {
                element.attrs.len() == 1
                    && element.children.is_empty()
                    && element
                        .attr(attribute)
                        .is_some_and(|actual| value.is_none_or(|expected| actual == expected))
            })
        {
            candidate.remove_ns(name, NS);
            changed = true;
        }
    }
    if original.child_ns("sheetViews", NS).is_none()
        && candidate
            .child_ns("sheetViews", NS)
            .is_some_and(|views| default_sheet_view(views, true))
    {
        // The active tab remains recorded in the independently compared workbook view.
        candidate.remove_ns("sheetViews", NS);
        changed = true;
    }
    if let (Some(source), Some(destination)) = (
        original.child_ns("sheetData", NS),
        candidate.child_ns_mut("sheetData", NS),
    ) {
        for (old, new) in source.elements().zip(destination.elements_mut()) {
            if is_sheet_element(old, "row")
                && is_sheet_element(new, "row")
                && old.attr("r").is_some()
                && old.attr("r") == new.attr("r")
                && old.attr("hidden").is_none()
                && new.attr("hidden") == Some("0")
            {
                new.remove_attribute("hidden");
                changed = true;
            }
        }
    }
    changed
}

#[test]
fn xls_conversion_uses_the_workbook_active_tab_when_view_flags_are_omitted() {
    let mut original = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut original.content else {
        unreachable!()
    };
    sheets[0].show_gridlines = false;
    let mut active = Sheet::new("後半");
    active.right_to_left = true;
    active.frozen_panes = Some((1, 1));
    active.ensure_cell(2, 2).input = "日本語".into();
    sheets.push(active);
    original.active_sheet_name = Some("後半".into());
    let canonical = write(&original).unwrap();
    let mut source = canonical.clone();
    let first = "xl/worksheets/wxele-sheet1.xml";
    let second = "xl/worksheets/wxele-sheet2.xml";
    let only_view = |worksheet: &mut Element, tab_selected: Option<&str>| {
        let view = worksheet
            .child_mut("sheetViews")
            .unwrap()
            .child_mut("sheetView")
            .unwrap();
        if let Some(value) = tab_selected {
            view.set("tabSelected", value);
        } else {
            view.remove_attribute("tabSelected");
        }
    };
    for part in [first, second] {
        let mut sheet = source.get(part).unwrap();
        only_view(&mut sheet, None);
        source.put(part, &sheet);
    }
    assert_eq!(xls_conversion_difference(&source, canonical.clone()), None);

    let path = std::env::temp_dir().join(format!("wxele-implicit-active-tab-{}.xls", new_chart_id()));
    super::save(&mut read(source.clone()).unwrap(), &path).unwrap();
    let reopened = super::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(reopened.active_sheet_name.as_deref(), Some("後半"));
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(sheets[1].right_to_left);
    assert_eq!(sheets[1].frozen_panes, Some((1, 1)));

    let mut sheet = source.get(first).unwrap();
    only_view(&mut sheet, Some("1"));
    source.put(first, &sheet);
    assert_eq!(
        xls_conversion_difference(&source, canonical).as_deref(),
        Some(first)
    );
}

#[test]
fn xls_conversion_ignores_only_implicit_worksheet_metadata() {
    let sheet = |metadata: &str, row: &str| {
        super::xml::parse(
            format!(
                r#"<worksheet xmlns="{NS}">{metadata}<sheetData>{row}</sheetData></worksheet>"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let original = sheet("", r#"<row r="1"/>"#);
    let mut candidate = sheet(
        concat!(
            r#"<dimension ref="A1"/><sheetViews><sheetView workbookViewId="0" tabSelected="1" "#,
            r#"showGridLines="1" showRowColHeaders="1" showZeros="1"/></sheetViews>"#,
            r#"<sheetFormatPr defaultRowHeight="15"/>"#,
        ),
        r#"<row r="1" hidden="0"/>"#,
    );
    assert!(restore_implicit_worksheet_metadata(
        &original,
        &mut candidate
    ));
    assert!(super::xml::same_markup(
        &original.bytes(),
        &candidate.bytes()
    ));

    let mut nondefault = sheet(
        r#"<dimension ref="A1" vendor="retain"/><sheetViews><sheetView workbookViewId="0"
            showGridLines="0"/></sheetViews><sheetFormatPr defaultRowHeight="20"/>"#,
        r#"<row r="1" hidden="1"/>"#,
    );
    assert!(!restore_implicit_worksheet_metadata(
        &original,
        &mut nondefault
    ));
}

#[test]
fn xlsx_with_implicit_styles_and_calculation_defaults_converts_to_xls() {
    let mut workbook = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut workbook.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "標準書式".into();
    let mut package = write(&workbook).unwrap();
    package.parts.remove("xl/styles.xml").unwrap();
    let book_part = "xl/workbook.xml";
    let mut book = package.get(book_part).unwrap();
    book.remove_ns("calcPr", NS);
    package.put(book_part, &book);
    let sheet = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = package.get(sheet).unwrap();
    worksheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap()
        .remove_attribute("s");
    package.put(sheet, &worksheet);
    for (part, key, value) in [
        ("[Content_Types].xml", "PartName", "/xl/styles.xml"),
        ("[Content_Types].xml", "Extension", "xml"),
        ("xl/_rels/workbook.xml.rels", "Target", "styles.xml"),
    ] {
        let mut root = package.get(part).unwrap();
        root.children
            .retain(|node| !matches!(node, Node::Element(entry) if entry.attr(key) == Some(value)));
        package.put(part, &root);
    }
    let original = read(package.clone()).unwrap();
    let saved = read(write(&original).unwrap()).unwrap();
    let (Content::Sheets(before), Content::Sheets(after)) = (&original.content, &saved.content)
    else { unreachable!() };
    assert_eq!(before[0].cells["A1"].style.font, "Calibri");
    assert_eq!(before[0].cells["A1"].style, after[0].cells["A1"].style);
    assert_eq!(original.workbook_normal_font, saved.workbook_normal_font);
    assert_eq!(before[0].default_column_width, after[0].default_column_width);
    let path =
        std::env::temp_dir().join(format!("wxele-xls-implicit-styles-{}.xls", new_chart_id()));
    super::save(&mut read(package.clone()).unwrap(), &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].input, "標準書式");
    book.push(book.new_child("calcPr").with("calcMode", "manual"));
    package.put(book_part, &book);
    let path = std::env::temp_dir().join(format!("wxele-xls-manual-calc-{}.xls", new_chart_id()));
    let error = super::save(&mut read(package).unwrap(), &path).unwrap_err();
    assert!(error.contains(book_part), "{error}");
    assert!(!path.exists());
}

#[test]
fn xlsx_to_xls_accepts_literal_quotes_in_print_area_formula() {
    let mut workbook = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut workbook.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "印刷".into();
    sheets[0].print.range = r#"OFFSET($A$1,0,0,SUM("2"),1)"#.into();
    let mut package = write(&workbook).unwrap();
    let book = package.parts.get_mut("xl/workbook.xml").unwrap();
    let original = std::str::from_utf8(book).unwrap();
    assert!(original.contains("SUM(&quot;2&quot;)"));
    *book = original.replace("SUM(&quot;2&quot;)", r#"SUM("2")"#).into_bytes();
    let path = std::env::temp_dir().join(format!("wxele-xls-print-quotes-{}.xls", new_chart_id()));
    super::save(&mut read(package).unwrap(), &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    assert_eq!(
        print_regions(None, 0, &sheets[0], &sheets).unwrap().areas,
        [PrintRegion::Cells((1, 1, 2, 1))]
    );
}

#[test]
fn xlsx_to_xls_accepts_indented_content_type_declarations() {
    let mut workbook = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut workbook.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "印刷".into();
    let mut package = write(&workbook).unwrap();
    let manifest = package.parts.get_mut("[Content_Types].xml").unwrap();
    let indented = std::str::from_utf8(manifest)
        .unwrap()
        .replace("><Default", ">\n  <Default")
        .replace("><Override", ">\n  <Override")
        .replace("></Types>", ">\n</Types>")
        .into_bytes();
    assert_ne!(*manifest, indented);
    *manifest = indented;

    let mut converted = read(package).unwrap();
    let path = std::env::temp_dir().join(format!("wxele-xls-manifest-{}.xls", new_chart_id()));
    super::save(&mut converted, &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].input, "印刷");
}

#[test]
fn xls_conversion_accepts_empty_inactive_first_page_fields() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    sheets[0].print.header = "&C見出し".into();
    let mut source = write(&document).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = source.get(part).unwrap();
    let header = worksheet.child_ns_mut("headerFooter", NS).unwrap();
    for field in ["firstHeader", "firstFooter"] {
        assert!(header.child_ns(field, NS).is_none());
        header.push(header.new_child(field));
    }
    source.put(part, &worksheet);
    let mut imported = read(source.clone()).unwrap();
    imported.package = None;
    let rebuilt = rebuild_for_xls_comparison(&imported, &source).unwrap();
    assert_eq!(xls_conversion_difference(&source, rebuilt.clone()), None);

    let header = worksheet.child_ns_mut("headerFooter", NS).unwrap();
    header
        .child_ns_mut("firstHeader", NS)
        .unwrap()
        .set("unknown", "1");
    source.put(part, &worksheet);
    assert_eq!(xls_conversion_difference(&source, rebuilt).as_deref(), Some(part));
}

fn normalize_single_prefix_worksheet(sheet: &mut Element) -> bool {
    if sheet.namespace_uri() != Some(NS) || sheet.local() != "worksheet" {
        return false;
    }
    let Some((prefix, _)) = sheet.name.split_once(':') else {
        return false;
    };
    let qualifier = format!("{prefix}:");
    let declaration = format!("xmlns:{prefix}");
    let mut pending = vec![&*sheet];
    while let Some(element) = pending.pop() {
        if element.namespace_uri() != Some(NS)
            || !element.name.starts_with(&qualifier)
            || element.attrs.iter().any(|(key, value)| {
                if key == &declaration {
                    return value != NS;
                }
                key == "xmlns"
                    || (key.contains(':') && key != "xml:space")
                    || value.contains(&qualifier)
            })
            || element.children.iter().any(|node| matches!(node, Node::Raw(_)))
        {
            return false;
        }
        pending.extend(element.elements());
    }
    sheet.normalize_vocabulary_prefixes(NS);
    sheet.set("xmlns", NS);
    sheet.resolve_created_namespaces();
    true
}

pub(super) fn xls_conversion_difference(source: &Package, mut rebuilt: Package) -> Option<String> {
    fn same_part(name: &str, original: &[u8], candidate: &[u8]) -> bool {
        original == candidate
            || name == "[Content_Types].xml"
                && super::xml::same_content_types_markup(original, candidate)
            || name == "xl/styles.xml" && same_styles_with_defaults(original, candidate)
            || name == "xl/workbook.xml"
                && super::xls_protection::same_workbook(original, candidate)
            || (name.ends_with(".xml") || name.ends_with(".rels"))
                && (super::xml::same_markup(original, candidate)
                    || (name == "xl/workbook.xml"
                        || name.starts_with("xl/worksheets/")
                        || name.starts_with("xl/chartsheets/")
                        || name.starts_with("xl/charts/")
                        || name.starts_with("xl/drawings/"))
                        && super::xml::same_markup_ignoring_redundant_bindings(original, candidate))
    }
    fn same_parts(source: &Package, rebuilt: &Package) -> bool {
        rebuilt.parts.len() == source.parts.len()
            && source.parts.iter().all(|(name, bytes)| {
                rebuilt
                    .parts
                    .get(name)
                    .is_some_and(|candidate| same_part(name, bytes, candidate))
            })
    }
    if same_parts(source, &rebuilt) {
        return None;
    }
    let mut normalized_prefixes = None;
    for part in source
        .parts
        .keys()
        .filter(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
    {
        if let Ok(mut sheet) = source.get(part)
            && normalize_single_prefix_worksheet(&mut sheet)
        {
            normalized_prefixes
                .get_or_insert_with(|| source.clone())
                .put(part, &sheet);
        }
    }
    let source = normalized_prefixes.as_ref().unwrap_or(source);
    if normalized_prefixes.is_some() && same_parts(source, &rebuilt) {
        return None;
    }
    let mut normalized_source = None;
    if let Some((original, candidate)) = compare_notes_without_shapes(source, &rebuilt) {
        normalized_source = Some(original);
        rebuilt = candidate;
    }
    let source = normalized_source.as_ref().unwrap_or(source);
    let styles = styles_part(source).and_then(|part| source.get(&part)).ok();
    let colors = super::colors::WorkbookColors::read(source, styles.as_ref());
    let digit_width = column_digit_width(&colors, styles.as_ref());
    let active_worksheet = (|| {
        let book = source.get("xl/workbook.xml").ok()?;
        let view_id = primary_workbook_view(&book);
        let active = workbook_view(&book, view_id)?
            .attr("activeTab")?
            .parse::<usize>()
            .ok()?;
        let sheet = workbook_sheets(&book).nth(active)?;
        let part = super::pivot_cache::linked_worksheet_part(
            source,
            "xl/workbook.xml",
            sheet.attr("r:id")?,
        )?;
        Some((part, view_id))
    })();
    if source.parts.contains_key("xl/sharedStrings.xml") {
        let mut with_shared_strings = rebuilt.clone();
        if restore_shared_string_storage(source, &mut with_shared_strings, &colors).is_some() {
            if same_parts(source, &with_shared_strings) {
                return None;
            }
            rebuilt = with_shared_strings;
        }
    }
    // The writer materializes page settings even when the source used implicit defaults.
    for part in source
        .parts
        .keys()
        .filter(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
    {
        if let (Ok(original), Ok(mut candidate)) = (source.get(part), rebuilt.get(part))
            && original.namespace_uri() == Some(NS)
            && original.local() == "worksheet"
        {
            let mut changed = false;
            if !source.parts.contains_key("xl/sharedStrings.xml") {
                changed =
                    restore_cell_storage(&original, &mut candidate, &[], &mut [], &colors)
                        .unwrap_or(false);
            }
            changed |= restore_equivalent_sheet_dimensions(&original, &mut candidate, digit_width);
            changed |= restore_implicit_worksheet_metadata(&original, &mut candidate);
            if let Some(source) = original.child_ns("phoneticPr", NS)
                && let Some(target) = candidate.child_ns("phoneticPr", NS)
                && plain_phonetic_properties(source).is_some_and(|properties| {
                    plain_phonetic_properties(target) == Some(properties)
                })
            {
                replace_ordered(&mut candidate, source.clone());
                changed = true;
            }
            if let Some(original_views) = original.child_ns("sheetViews", NS)
                && candidate.child_ns("sheetViews", NS).is_none()
                && default_sheet_view(original_views, false)
            {
                replace_ordered(&mut candidate, original_views.clone());
                changed = true;
            } else if let Some(original_views) = original.child_ns("sheetViews", NS)
                && let Some(views) = candidate.child_ns_mut("sheetViews", NS)
            {
                for view in views
                    .elements_mut()
                    .filter(|view| view.local() == "sheetView")
                {
                    let Some(source) = original_views.elements().find(|source| {
                        source.local() == "sheetView"
                            && source.attr("workbookViewId") == view.attr("workbookViewId")
                    }) else {
                        continue;
                    };
                    // Frozen sheets store the scrolling origin on the pane.
                    // The view may still explicitly carry its default A1.
                    if source.attr("topLeftCell") == Some("A1")
                        && view.attr("topLeftCell").is_none()
                        && frozen_pane_splits(source).is_some()
                        && frozen_pane_splits(source) == frozen_pane_splits(view)
                        && let Some(origin) = source
                            .child_ns("pane", NS)
                            .and_then(|pane| pane.attr("topLeftCell"))
                        && parse_address(origin).is_some()
                        && view
                            .child_ns("pane", NS)
                            .and_then(|pane| pane.attr("topLeftCell"))
                            == Some(origin)
                    {
                        view.set("topLeftCell", "A1");
                        changed = true;
                    }
                    for (attribute, default) in [
                        ("rightToLeft", "0"),
                        ("showGridLines", "1"),
                        ("showRowColHeaders", "1"),
                        ("showZeros", "1"),
                        ("showFormulas", "0"),
                        ("tabSelected", "0"),
                    ] {
                        if source.attr(attribute).is_none()
                            && view
                                .attr(attribute)
                                .is_some_and(|value| same_print_boolean(value, default))
                        {
                            view.remove_attribute(attribute);
                            changed = true;
                        }
                    }
                    // The independently compared workbook already records the
                    // active sheet. Regeneration can also select its tab.
                    if source.attr("tabSelected").is_none()
                        && view.attr("tabSelected") == Some("1")
                        && active_worksheet.as_ref().is_some_and(|(active, id)| {
                            active == part && matches_sheet_view(view, *id)
                        })
                    {
                        view.remove_attribute("tabSelected");
                        changed = true;
                    }
                    if source.child_ns("pane", NS).and_then(|pane| pane.attr("activePane"))
                        == Some("topLeft")
                        && let Some(pane) = view.child_ns_mut("pane", NS)
                        && pane.attr("activePane").is_none()
                    {
                        pane.set("activePane", "topLeft");
                        changed = true;
                    }
                }
            }
            if let Some(properties) = candidate.child_ns_mut("sheetPr", NS)
                && let Some(setup) = properties.child_ns("pageSetUpPr", NS)
                && setup.attrs.len() == 1
                && setup.attr("fitToPage") == Some("0")
                && setup.children.is_empty()
                && original
                    .child_ns("sheetPr", NS)
                    .and_then(|properties| properties.child_ns("pageSetUpPr", NS))
                    .is_none()
            {
                properties.remove_ns("pageSetUpPr", NS);
                if properties.attrs.is_empty()
                    && properties.children.is_empty()
                    && original.child_ns("sheetPr", NS).is_none()
                {
                    candidate.remove_ns("sheetPr", NS);
                }
                changed = true;
            }
            if let Some(original_setup) = original
                .child_ns("sheetPr", NS)
                .and_then(|properties| properties.child_ns("pageSetUpPr", NS))
                && let Some(setup) = candidate
                    .child_ns_mut("sheetPr", NS)
                    .and_then(|properties| properties.child_ns_mut("pageSetUpPr", NS))
            {
                for (name, default) in [("fitToPage", "0"), ("autoPageBreaks", "1")] {
                    match (original_setup.attr(name), setup.attr(name)) {
                        (Some(value), rebuilt)
                            if same_print_boolean(value, rebuilt.unwrap_or(default)) =>
                        {
                            setup.set(name, value);
                        }
                        (None, Some(rebuilt)) if same_print_boolean(rebuilt, default) => {
                            setup.remove_attribute(name);
                        }
                        _ => continue,
                    }
                    changed = true;
                }
            }
            if original.child_ns("pageSetup", NS).is_none()
                && candidate.child_ns("pageSetup", NS).is_some_and(|setup| {
                    let fit = original.child_ns("sheetPr", NS)
                        .and_then(|pr| pr.child_ns("pageSetUpPr", NS))
                        .and_then(|pr| pr.attr("fitToPage"))
                        .is_some_and(|value| same_print_boolean(value, "1"));
                    setup.children.is_empty()
                        && setup.attrs.iter().all(|(name, value)| {
                            implicit_print_attribute(name, value, false, fit)
                        })
                })
            {
                candidate.remove_ns("pageSetup", NS);
                changed = true;
            }
            if let Some(original_setup) = original.child_ns("pageSetup", NS)
                && let Some(setup) = candidate.child_ns_mut("pageSetup", NS)
            {
                let uses_printer_settings = original_setup
                    .attrs
                    .iter()
                    .any(|(name, _)| name.ends_with(":id"));
                for attribute in [
                    "orientation",
                    "paperSize",
                    "scale",
                    "fitToWidth",
                    "fitToHeight",
                    "pageOrder",
                    "errors",
                    "cellComments",
                    "blackAndWhite",
                    "draft",
                    "useFirstPageNumber",
                    "copies",
                    "horizontalDpi",
                    "verticalDpi",
                    "firstPageNumber",
                ] {
                    match (original_setup.attr(attribute), setup.attr(attribute)) {
                        (None, Some(rebuilt))
                            if implicit_print_attribute(attribute, rebuilt, true, false) =>
                        {
                            setup.remove_attribute(attribute)
                        }
                        (Some(value), Some("portrait"))
                            if attribute == "orientation"
                                && value.trim() == "default"
                                && !uses_printer_settings =>
                        {
                            setup.set(attribute, value);
                        }
                        (Some(value), Some(rebuilt @ ("portrait" | "landscape")))
                            if attribute == "orientation" && value.trim() == rebuilt =>
                        {
                            setup.set(attribute, value);
                        }
                        (Some(value), Some("1"))
                            if attribute == "paperSize"
                                && value.trim().parse::<u32>() == Ok(0)
                                && !uses_printer_settings
                                && original_setup.attr("paperWidth").is_none()
                                && original_setup.attr("paperHeight").is_none() =>
                        {
                            setup.set(attribute, value);
                        }
                        (Some(value), Some(rebuilt))
                            if matches!(attribute, "pageOrder" | "errors" | "cellComments")
                                && value.trim() == rebuilt.trim() =>
                        {
                            setup.set(attribute, value);
                        }
                        (Some(value), Some(rebuilt))
                            if matches!(
                                attribute,
                                "blackAndWhite" | "draft" | "useFirstPageNumber"
                            ) && same_print_boolean(value, rebuilt) =>
                        {
                            setup.set(attribute, value);
                        }
                        (Some(value), Some(rebuilt))
                            if matches!(
                                attribute,
                                "paperSize"
                                    | "scale"
                                    | "fitToWidth"
                                    | "fitToHeight"
                                    | "copies"
                                    | "horizontalDpi"
                                    | "verticalDpi"
                                    | "firstPageNumber"
                            ) && value.trim().parse::<u32>().ok().is_some_and(|number| {
                                rebuilt.trim().parse::<u32>() == Ok(number)
                            }) =>
                        {
                            setup.set(attribute, value);
                        }
                        (Some(value), None)
                            if matches!(attribute, "horizontalDpi" | "verticalDpi")
                                && value.trim().parse::<u32>() == Ok(0)
                                && !uses_printer_settings =>
                        {
                            setup.set(attribute, value);
                        }
                        (Some(value), None)
                            if attribute == "copies"
                                && value.trim().parse::<u16>() == Ok(1)
                                && !uses_printer_settings =>
                        {
                            // The writer can omit one copy when no printer settings supply it.
                            setup.set(attribute, value);
                        }
                        _ => continue,
                    }
                    changed = true;
                }
                // A fixed sheet without a linked device can store its effective
                // resolution in XLS regardless of the worksheet default flag.
                if !uses_printer_settings
                    && original_setup
                        .attr("paperSize")
                        .map_or(!uses_printer_defaults(original_setup), |value| {
                            value.trim().parse::<u32>().is_ok_and(|code| code > 0)
                        })
                    && setup.attr("usePrinterDefaults").is_none()
                    && let Some(value) = original_setup.attr("usePrinterDefaults")
                    && matches!(value.trim(), "1" | "true" | "0" | "false")
                {
                    setup.set("usePrinterDefaults", value);
                    if !uses_printer_defaults(original_setup) {
                        for name in ["horizontalDpi", "verticalDpi"] {
                            if original_setup.attr(name).is_none()
                                && setup.attr(name) == Some("600")
                            {
                                setup.remove_attribute(name);
                            }
                        }
                    }
                    changed = true;
                }
                if let Some(value) = original_setup.attr("cellComments")
                    && value.trim() == "none"
                    && setup.attr("cellComments").is_none()
                {
                    setup.set("cellComments", value);
                    changed = true;
                }
                // Excel may retain the previous start number when numbering is automatic.
                if setup.attr("firstPageNumber").is_none()
                    && !matches!(
                        original_setup.attr("useFirstPageNumber").map(str::trim),
                        Some("1" | "true")
                    )
                    && let Some(value) = original_setup.attr("firstPageNumber")
                    && value.trim().parse::<u32>().is_ok()
                {
                    setup.set("firstPageNumber", value);
                    changed = true;
                }
                // The worksheet reader defaults an omitted explicit start number to 1.
                if original_setup.attr("firstPageNumber").is_none()
                    && matches!(
                        original_setup.attr("useFirstPageNumber").map(str::trim),
                        Some("1" | "true")
                    )
                    && setup.attr("firstPageNumber") == Some("1")
                {
                    setup.remove_attribute("firstPageNumber");
                    changed = true;
                }
                if let Some(dimensions) = custom_paper(original_setup)
                    && crate::paper::valid(dimensions)
                    && custom_paper(setup) == Some(dimensions)
                    && original_setup
                        .attr("paperUnits")
                        .is_none_or(|unit| crate::paper::measure("1", Some(unit)).is_some())
                {
                    for attribute in ["paperWidth", "paperHeight", "paperUnits"] {
                        if let Some(value) = original_setup.attr(attribute) {
                            setup.set(attribute, value);
                        } else {
                            setup.remove_attribute(attribute);
                        }
                    }
                    changed = true;
                }
            }
            if let Some(margins) = candidate.child_ns_mut("pageMargins", NS) {
                let defaults = WORKSHEET_PRINT_MARGINS;
                let points = [
                    ("left", defaults.left),
                    ("right", defaults.right),
                    ("top", defaults.top),
                    ("bottom", defaults.bottom),
                    ("header", defaults.header),
                    ("footer", defaults.footer),
                ];
                if let Some(original_margins) = original.child_ns("pageMargins", NS) {
                    for (attribute, default) in points {
                        // The worksheet reader substitutes the standard margin for invalid values.
                        let effective_points =
                            margin_points(original_margins, attribute).unwrap_or(default);
                        let same_points =
                            margin_points(margins, attribute) == Some(effective_points);
                        match (original_margins.attr(attribute), margins.attr(attribute)) {
                            (None, Some(_)) if margin_points(margins, attribute) == Some(default) => {
                                margins.remove_attribute(attribute);
                            }
                            (Some(value), Some(rebuilt)) if value != rebuilt && same_points => {
                                margins.set(attribute, value);
                            }
                            _ => continue,
                        }
                        changed = true;
                    }
                } else if margins.children.is_empty()
                    && margins.attrs.iter().all(|(name, _)| {
                        points.iter().any(|(attribute, default)| {
                            name.as_str() == *attribute
                                && margin_points(margins, attribute) == Some(*default)
                        })
                    })
                {
                    candidate.remove_ns("pageMargins", NS);
                    changed = true;
                }
            }
            if original.child_ns("headerFooter", NS).is_none()
                && candidate
                    .child_ns("headerFooter", NS)
                    .is_some_and(|element| {
                        element.attr("scaleWithDoc") == Some("1")
                            && element.attr("alignWithMargins") == Some("1")
                            && element.attr("differentFirst") == Some("0")
                            && element.attr("differentOddEven") == Some("0")
                            && element.attrs.len() == 4
                            && element.children.iter().all(|node| {
                                matches!(node, Node::Element(child)
                                if child.namespace_uri() == Some(NS)
                                    && matches!(child.local(), "oddHeader" | "oddFooter")
                                    && child.attrs.is_empty() && child.text().is_empty())
                            })
                    })
            {
                candidate.remove_ns("headerFooter", NS);
                changed = true;
            }
            if let Some(original_header) = original.child_ns("headerFooter", NS)
                && let Some(header) = candidate.child_ns_mut("headerFooter", NS)
            {
                for (attribute, default) in [
                    ("scaleWithDoc", "1"),
                    ("alignWithMargins", "1"),
                    ("differentFirst", "0"),
                    ("differentOddEven", "0"),
                ] {
                    match (original_header.attr(attribute), header.attr(attribute)) {
                        (None, Some(value)) if value == default => {
                            header.remove_attribute(attribute)
                        }
                        (Some(value), Some(rebuilt)) if same_print_boolean(value, rebuilt) => {
                            header.set(attribute, value)
                        }
                        _ => continue,
                    }
                    changed = true;
                }
                for field in [
                    "oddHeader",
                    "oddFooter",
                    "evenHeader",
                    "evenFooter",
                    "firstHeader",
                    "firstFooter",
                ] {
                    let original_field = original_header.child_ns(field, NS);
                    if original_field.is_none()
                        && header.child_ns(field, NS).is_some_and(|child| {
                            child.attrs.is_empty() && child.children.is_empty()
                        })
                    {
                        header.remove_ns(field, NS);
                        changed = true;
                    } else if matches!(field, "firstHeader" | "firstFooter")
                        && !header_footer_flag(header, "differentFirst", false)
                        && header.child_ns(field, NS).is_none()
                        && let Some(source) = original_field
                        && source.attrs.is_empty()
                        && source.children.is_empty()
                    {
                        // The fresh writer omits empty first-page fields when
                        // the same header and footer are used on every page.
                        header.push(source.clone());
                        changed = true;
                    } else if let (Some(source), Some(rebuilt)) =
                        (original_field, header.child_ns_mut(field, NS))
                        && source.attrs.is_empty()
                        && (rebuilt.attrs.is_empty()
                            || (rebuilt.attrs.len() == 1
                                && rebuilt.attr("xml:space") == Some("preserve")))
                        && source
                            .children
                            .iter()
                            .chain(&rebuilt.children)
                            .all(|node| matches!(node, Node::Text(_)))
                        && crate::header_footer::decode_xml_text(&source.text())
                            == crate::header_footer::decode_xml_text(&rebuilt.text())
                    {
                        rebuilt.attrs.clear();
                        rebuilt.children.clone_from(&source.children);
                        changed = true;
                    }
                }
            }
            if let Some(options) = candidate.child_ns_mut("printOptions", NS) {
                if let Some(original) = original.child_ns("printOptions", NS) {
                    let mut normalized = options.clone();
                    for attribute in ["headings", "horizontalCentered", "verticalCentered"] {
                        match (original.attr(attribute), options.attr(attribute)) {
                            (None, Some("0" | "false")) => normalized.remove_attribute(attribute),
                            (Some(value), Some(rebuilt)) if same_print_boolean(value, rebuilt) => {
                                normalized.set(attribute, value);
                            }
                            _ => {}
                        }
                    }
                    let grid_attributes = ["gridLines", "gridLinesSet"];
                    if print_grid(original) == print_grid(options)
                        && grid_attributes.iter().all(|name| {
                            original.attr(name).is_none_or(|value| {
                                matches!(value.trim(), "0" | "1" | "false" | "true")
                            })
                        })
                    {
                        for name in grid_attributes {
                            if let Some(value) = original.attr(name) {
                                normalized.set(name, value);
                            } else {
                                normalized.remove_attribute(name);
                            }
                        }
                    }
                    *options = normalized;
                    changed = true;
                } else {
                    candidate.remove_ns("printOptions", NS);
                    changed = true;
                }
            }
            for (name, limit) in [("rowBreaks", 16_384), ("colBreaks", 1_048_576)] {
                let Some(before) = original.child_ns(name, NS) else {
                    continue;
                };
                // Automatic breaks are a pagination cache. Match known cache
                // entries here while still comparing the manual breaks.
                let automatic: Vec<_> = before
                    .children
                    .iter()
                    .enumerate()
                    .filter_map(|(index, node)| {
                        let Node::Element(element) = node else {
                            return None;
                        };
                        (page_break_span(element, Some(NS), limit).is_some()
                            && element.children.is_empty()
                            && element.attrs.iter().all(|(name, _)| {
                                matches!(name.as_str(), "id" | "min" | "max" | "man")
                            })
                            && element
                                .attr("man")
                                .is_none_or(|value| matches!(value.trim(), "0" | "false")))
                        .then_some((index, node))
                    })
                    .collect();
                let Some(after) = candidate.child_ns_mut(name, NS) else {
                    if plain_manual_break_coverage(before, limit)
                        .is_some_and(|spans| spans.is_empty())
                    {
                        replace_ordered(&mut candidate, before.clone());
                        changed = true;
                    }
                    continue;
                };
                if let Some(coverage) = plain_manual_break_coverage(before, limit)
                    && plain_manual_break_coverage(after, limit).as_ref() == Some(&coverage)
                {
                    *after = before.clone();
                    changed = true;
                    continue;
                }
                if !automatic.is_empty()
                    && before.children.len() == after.children.len() + automatic.len()
                    && after
                        .elements()
                        .all(|element| manual_break_span(element, Some(NS), limit).is_some())
                {
                    for (index, node) in automatic {
                        after.children.insert(index, node.clone());
                    }
                    after.set("count", &after.elements().count().to_string());
                    changed = true;
                }
                for attribute in ["count", "manualBreakCount"] {
                    match (before.attr(attribute), after.attr(attribute)) {
                        (None, Some(_)) => after.remove_attribute(attribute),
                        (Some(source), Some(rebuilt))
                            if source
                                .trim()
                                .parse::<u32>()
                                .ok()
                                .is_some_and(|count| rebuilt.parse::<u32>() == Ok(count)) =>
                        {
                            after.set(attribute, source);
                        }
                        _ => continue,
                    }
                    changed = true;
                }
                for (source, rebuilt) in before.elements().zip(after.elements_mut()) {
                    let span = manual_break_span(source, Some(NS), limit);
                    if span.is_some() && span == manual_break_span(rebuilt, Some(NS), limit) {
                        for attribute in ["id", "min", "max", "man"] {
                            if let Some(value) = source.attr(attribute) {
                                rebuilt.set(attribute, value);
                            } else {
                                rebuilt.remove_attribute(attribute);
                            }
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                rebuilt.put(part, &candidate);
            }
        }
    }
    let workbook = "xl/workbook.xml";
    if let (Ok(original), Ok(mut candidate)) = (source.get(workbook), rebuilt.get(workbook))
        && let Some(original_names) = original.child_ns("definedNames", NS)
        && let Some(names) = candidate.child_ns_mut("definedNames", NS)
    {
        let sheets: Vec<_> = workbook_sheets(&original).collect();
        fn print_key(element: &Element) -> Option<(String, usize)> {
            let name = element.attr("name")?;
            let sheet = element.attr("localSheetId")?.trim().parse().ok()?;
            (element.local() == "definedName"
                && element.namespace_uri() == Some(NS)
                && is_print_defined_name(name))
            .then(|| (name.to_ascii_lowercase(), sheet))
        }
        // Defined names are keyed by name and worksheet scope; their XML
        // order can change when print definitions are regenerated.
        let key = |entry: &Element| -> Option<(String, Option<usize>)> {
            if entry.local() != "definedName" || entry.namespace_uri() != Some(NS) {
                return None;
            }
            let scope = entry
                .attr("localSheetId")
                .map(|scope| scope.trim().parse::<usize>())
                .transpose()
                .ok()?;
            Some((entry.attr("name")?.to_lowercase(), scope))
        };
        let order = original_names
            .elements()
            .map(&key)
            .collect::<Option<Vec<_>>>();
        let entries = names
            .elements()
            .map(|entry| Some((key(entry)?, entry.clone())))
            .collect::<Option<BTreeMap<_, _>>>();
        if let (Some(order), Some(entries)) = (order, entries)
            && order.len() == names.elements().count()
            && entries.len() == order.len()
            && let Some(ordered) = order
                .iter()
                .map(|key| entries.get(key).cloned())
                .collect::<Option<Vec<_>>>()
        {
            for (slot, entry) in names.elements_mut().zip(ordered) {
                *slot = entry;
            }
        }
        let mut by_key = BTreeMap::new();
        let unique = names
            .elements()
            .filter_map(|element| print_key(element).map(|key| (key, element.clone())))
            .all(|(key, element)| by_key.insert(key, element).is_none());
        if unique {
            let ordered = original_names
                .elements()
                .filter_map(print_key)
                .map(|key| by_key.remove(&key))
                .collect::<Option<Vec<_>>>();
            if let Some(ordered) = ordered
                && by_key.is_empty()
            {
                for (slot, element) in names
                    .elements_mut()
                    .filter(|element| print_key(element).is_some())
                    .zip(ordered)
                {
                    *slot = element;
                }
            }
        }
        for (original, name) in original_names.elements().zip(names.elements_mut()) {
            if let Some(key) = print_key(original)
                && print_key(name).as_ref() == Some(&key)
            {
                let original_id = original.attr("name").unwrap();
                name.set("name", original_id);
                let titles = original_id.eq_ignore_ascii_case("_xlnm.Print_Titles");
                if let Some(sheet) = sheets.get(key.1).and_then(|sheet| sheet.attr("name"))
                    && original
                        .children
                        .iter()
                        .all(|node| matches!(node, Node::Text(_)))
                    && equivalent_print_name_members(&original.text(), &name.text(), sheet, titles)
                {
                    name.set("localSheetId", original.attr("localSheetId").unwrap());
                    name.children.clone_from(&original.children);
                }
            }
        }
        rebuilt.put(workbook, &candidate);
    }
    if let Some(candidate) = anonymous_styles::restore_equivalent_references(source, &rebuilt)
        && same_parts(source, &candidate)
    {
        return None;
    }
    let equivalent = same_parts(source, &rebuilt);
    #[cfg(test)]
    if !equivalent && std::env::var_os("WXELE_DEBUG_XLS_LOSS_CHECK").is_some() {
        for (part, original) in &source.parts {
            let Some(candidate) = rebuilt.parts.get(part) else {
                eprintln!("XLS loss check: missing {part}");
                continue;
            };
            if original != candidate && !super::xml::same_markup(original, candidate) {
                eprintln!(
                    "XLS loss check: {part}\nSOURCE: {}\nREBUILT: {}",
                    String::from_utf8_lossy(original),
                    String::from_utf8_lossy(candidate)
                );
            }
        }
    }
    if equivalent {
        return None;
    }
    source
        .parts
        .iter()
        .find(|(name, original)| {
            rebuilt
                .parts
                .get(*name)
                .is_none_or(|candidate| !same_part(name, original, candidate))
        })
        .map(|(name, _)| name.clone())
        .or_else(|| {
            rebuilt
                .parts
                .keys()
                .find(|name| !source.parts.contains_key(*name))
                .cloned()
        })
}

fn default_sheet_view(views: &Element, allow_selected_tab: bool) -> bool {
    let [Node::Element(view)] = views.children.as_slice() else {
        return false;
    };
    views.attrs.is_empty()
        && view.local() == "sheetView"
        && view.namespace_uri() == Some(NS)
        && view.children.is_empty()
        && view.attr("workbookViewId") == Some("0")
        && view.attrs.iter().all(|(name, value)| match name.as_str() {
            "workbookViewId" => true,
            "tabSelected" => {
                same_print_boolean(value, "0")
                    || allow_selected_tab && same_print_boolean(value, "1")
            }
            "rightToLeft" | "showFormulas" => same_print_boolean(value, "0"),
            "showGridLines" | "showRowColHeaders" | "showZeros" => same_print_boolean(value, "1"),
            _ => false,
        })
}

fn equivalent_print_name_members(left: &str, right: &str, sheet: &str, titles: bool) -> bool {
    if titles {
        return static_print_name_regions(left, sheet, true)
            .is_some_and(|regions| static_print_name_regions(right, sheet, true) == Some(regions));
    }
    let left = defined_areas(left);
    let right = defined_areas(right);
    left.len() == right.len()
        && left.into_iter().zip(right).all(|(original, rebuilt)| {
            original == rebuilt
                || static_print_name_regions(original, sheet, false).is_some_and(|regions| {
                    static_print_name_regions(rebuilt, sheet, false) == Some(regions)
                })
        })
}

fn static_print_name_regions(formula: &str, sheet: &str, titles: bool) -> Option<Vec<PrintRegion>> {
    let regions = defined_areas(formula)
        .into_iter()
        .map(|atom| {
            let reference = local_print_reference(atom, sheet)?;
            if titles
                && let Some(cells) = range(reference)
                && absolute_print_reference(reference, PrintRegion::Cells(cells))
            {
                return rectangular_print_title(cells);
            }
            let regions = print_areas(reference).ok()?;
            let [region] = regions.as_slice() else {
                return None;
            };
            if titles && matches!(region, PrintRegion::Cells(_)) {
                return None;
            }
            absolute_print_reference(reference, *region).then_some(*region)
        })
        .collect::<Option<Vec<_>>>()?;
    if !titles {
        return Some(regions);
    }
    // Print titles are applied by sheet position on each axis. Printing
    // areas individually preserves their original order and boundaries.
    let mut rows = Vec::new();
    let mut columns = Vec::new();
    for region in regions {
        match region {
            PrintRegion::Rows(first, last) => rows.push((first, last)),
            PrintRegion::Columns(first, last) => columns.push((first, last)),
            PrintRegion::Cells(_) => return None,
        }
    }
    Some(
        merge_title_ranges(rows)
            .into_iter()
            .map(|(first, last)| PrintRegion::Rows(first, last))
            .chain(
                merge_title_ranges(columns)
                    .into_iter()
                    .map(|(first, last)| PrintRegion::Columns(first, last)),
            )
            .collect(),
    )
}

// Match the source storage only after proving that every referenced string
// can be represented by the regenerated inline text and phonetic ranges.
fn restore_shared_string_storage(
    source: &Package,
    rebuilt: &mut Package,
    colors: &super::colors::WorkbookColors,
) -> Option<()> {
    const SST: &str = "xl/sharedStrings.xml";
    const RELS: &str = "xl/_rels/workbook.xml.rels";
    const TYPES: &str = "[Content_Types].xml";
    let sst = source.get(SST).ok()?;
    if sst.name != "sst"
        || sst.namespace_uri() != Some(NS)
        || sst
            .attrs
            .iter()
            .any(|(name, _)| !matches!(name.as_str(), "xmlns" | "count" | "uniqueCount"))
    {
        return None;
    }
    let shared = sst
        .children
        .iter()
        .map(|node| match node {
            Node::Element(item) if item.name == "si" && item.namespace_uri() == Some(NS) => {
                Some(item)
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;

    let mut rels = rebuilt.get(RELS).ok()?;
    let source_rels = source.get(RELS).ok()?;
    let (position, relation) = source_rels.children.iter().enumerate().find_map(|(position, node)| {
        let Node::Element(element) = node else { return None };
        (element.name == "Relationship"
            && element.attr("Type") == Some("http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings")
            && resolve_part("xl/workbook.xml", element.attr("Target")?).ok().as_deref() == Some(SST))
            .then_some((position, element))
    })?;
    if relation.attrs.len() != 3
        || relation.attr("Id").is_none()
        || !relation.children.is_empty()
        || rels.elements().any(|e| e.attr("Id") == relation.attr("Id"))
        || position > rels.children.len()
    {
        return None;
    }
    rels.children
        .insert(position, Node::Element(relation.clone()));
    rebuilt.put(RELS, &rels);

    let mut types = rebuilt.get(TYPES).ok()?;
    let source_types = source.get(TYPES).ok()?;
    let (position, entry) =
        source_types
            .children
            .iter()
            .enumerate()
            .find_map(|(position, node)| {
                let Node::Element(element) = node else {
                    return None;
                };
                (element.name == "Override"
            && element.attr("PartName") == Some("/xl/sharedStrings.xml")
            && element.attr("ContentType")
                == Some(
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
                ))
            .then_some((position, element))
            })?;
    if entry.attrs.len() != 2 || !entry.children.is_empty() || position > types.children.len() {
        return None;
    }
    types
        .children
        .insert(position, Node::Element(entry.clone()));
    rebuilt.put(TYPES, &types);

    let mut used = vec![false; shared.len()];
    let parts: Vec<_> = rebuilt
        .parts
        .keys()
        .filter(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .cloned()
        .collect();
    for part in parts {
        let original = source.get(&part).ok()?;
        let mut candidate = rebuilt.get(&part).ok()?;
        if restore_cell_storage(&original, &mut candidate, &shared, &mut used, colors)? {
            rebuilt.put(&part, &candidate);
        }
    }
    if used.iter().any(|used| !used) {
        return None;
    }
    rebuilt
        .parts
        .insert(SST.into(), source.parts.get(SST)?.clone());
    Some(())
}

fn restore_cell_storage(
    original: &Element,
    candidate: &mut Element,
    shared: &[&Element],
    used: &mut [bool],
    colors: &super::colors::WorkbookColors,
) -> Option<bool> {
    let mut cells = std::collections::BTreeMap::new();
    if let Some(data) = original.child("sheetData") {
        for row in data.elements().filter(|e| e.name == "row") {
            for cell in row.elements().filter(|e| e.name == "c") {
                if cells.insert(cell.attr("r")?, cell).is_some() {
                    return None;
                }
            }
        }
    }
    let Some(data) = candidate.child_mut("sheetData") else {
        return Some(false);
    };
    let mut changed = false;
    for row in data.elements_mut().filter(|e| e.name == "row") {
        for cell in row.elements_mut().filter(|e| e.name == "c") {
            let Some(original) = cell.attr("r").and_then(|addr| cells.get(addr)) else {
                continue;
            };
            if original.namespace_uri() == Some(NS) && cell.namespace_uri() == Some(NS) {
                for (attribute, default) in [("t", "n"), ("s", "0")] {
                    match (original.attr(attribute), cell.attr(attribute)) {
                        (Some(value), None) if value == default => {
                            cell.set(attribute, default);
                            changed = true;
                        }
                        (None, Some(value)) if value == default => {
                            cell.remove_attribute(attribute);
                            changed = true;
                        }
                        _ => {}
                    }
                }
            }
            if cell.attr("t") != Some("inlineStr") {
                continue;
            }
            let expected = match (original.attr("t"), original.children.as_slice()) {
                (Some("s"), [Node::Element(value)])
                    if value.name == "v"
                        && value.namespace_uri() == Some(NS)
                        && value.attrs.is_empty()
                        && matches!(value.children.as_slice(), [Node::Text(_)]) =>
                {
                    let index: usize = value.text().parse().ok()?;
                    *used.get_mut(index)? = true;
                    *shared.get(index)?
                }
                (Some("inlineStr"), [Node::Element(value)])
                    if value.name == "is" && value.namespace_uri() == Some(NS) =>
                {
                    value
                }
                _ => continue,
            };
            if let [Node::Element(inline)] = cell.children.as_slice()
                && inline.name == "is"
                && inline.namespace_uri() == Some(NS)
                && equivalent_shared_string(expected, inline, colors)
            {
                cell.set("t", original.attr("t")?);
                cell.children.clone_from(&original.children);
                changed = true;
            }
        }
    }
    Some(changed)
}

fn equivalent_shared_string(
    expected: &Element,
    inline: &Element,
    colors: &super::colors::WorkbookColors,
) -> bool {
    let mut expected_inline = expected.clone();
    expected_inline.normalize_vocabulary_prefixes(NS);
    expected_inline.name = "is".into();
    for run in expected_inline
        .elements_mut()
        .filter(|run| matches!(run.local(), "r" | "rPh") && run.namespace_uri() == Some(NS))
    {
        if let Some(text) = run.child_ns_mut("t", NS) {
            let value = text.text();
            let decoded = decode_xstring(&value);
            if value != decoded && matches!(text.children.as_slice(), [Node::Text(_)]) {
                text.children = vec![Node::Text(encode_xstring(&decoded))];
            }
            if matches!(text.attr("xml:space"), None | Some("default"))
                && !decoded.starts_with(char::is_whitespace)
                && !decoded.ends_with(char::is_whitespace)
            {
                text.set("xml:space", "preserve");
            }
        }
        if let Some(properties) = run.child_ns_mut("rPr", NS) {
            if let Some(size) = properties.child_ns_mut("sz", NS)
                && size.children.is_empty()
                && let Some(points) = size
                    .attr("val")
                    .and_then(|value| value.trim().parse::<f32>().ok())
                && (1. ..=409.).contains(&points)
            {
                size.set("val", &points.to_string());
            }
            if let Some(underline) = properties.child_ns_mut("u", NS)
                && underline.children.is_empty()
            {
                let value = underline.attr("val").unwrap_or("single").trim();
                if let Some(value) = [
                    "single",
                    "double",
                    "singleAccounting",
                    "doubleAccounting",
                    "none",
                ]
                .into_iter()
                .find(|&known| known == value)
                {
                    underline.set("val", value);
                }
            }
            if let Some(color) = properties.child_ns_mut("color", NS)
                && color.children.is_empty()
                && color
                    .attrs
                    .iter()
                    .all(|(name, _)| matches!(name.as_str(), "theme" | "indexed" | "tint"))
                && match (color.attr("theme"), color.attr("indexed")) {
                    (Some(theme), None) => theme.parse::<usize>().is_ok_and(|n| n < 12),
                    (None, Some(index)) => index.parse::<usize>().is_ok_and(|n| n < 64),
                    _ => false,
                }
                && color
                    .attr("tint")
                    .is_none_or(|tint| tint.parse::<f64>().is_ok_and(|t| (-1. ..=1.).contains(&t)))
            {
                let [r, g, b] = colors.resolve(color, [0; 3]);
                color.attrs.clear();
                color.set("rgb", &format!("FF{r:02X}{g:02X}{b:02X}"));
            } else if let Some(color) = properties.child_ns_mut("color", NS)
                && color.children.is_empty()
                && color.attrs.len() == 1
                && let Some(rgb) = color.attr("rgb")
                && rgb.len() == 8
                && rgb.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                color.set("rgb", &rgb.to_ascii_uppercase());
            }
            for flag in properties.elements_mut().filter(|flag| {
                flag.namespace_uri() == Some(NS)
                    && matches!(flag.local(), "b" | "i" | "strike")
                    && flag.children.is_empty()
            }) {
                match flag.attr("val") {
                    None | Some("true") => flag.set("val", "1"),
                    Some("false") => flag.set("val", "0"),
                    _ => {}
                }
            }
        }
    }
    if super::xml::same_markup(&expected_inline.bytes(), &inline.bytes()) {
        return true;
    }
    let sort_run_properties = |item: &mut Element| {
        for run in item
            .elements_mut()
            .filter(|run| run.local() == "r" && run.namespace_uri() == Some(NS))
        {
            let Some(properties) = run.child_ns_mut("rPr", NS) else {
                continue;
            };
            let mut seen = BTreeSet::new();
            // CT_RPrElt permits these properties in any order. Preserve the
            // original comparison for duplicates, extensions and unknown markup.
            if properties.attrs.is_empty()
                && properties.children.iter().all(|child| {
                    let Node::Element(element) = child else {
                        return false;
                    };
                    let attr = match element.local() {
                        "color" => "rgb",
                        "rFont" | "charset" | "b" | "i" | "strike" | "sz" | "u" | "vertAlign" => "val",
                        _ => return false,
                    };
                    element.namespace_uri() == Some(NS)
                        && element.children.is_empty()
                        && element.attrs.iter().all(|(key, _)| key == attr)
                        && seen.insert(element.local())
                })
            {
                properties.children.sort_by(|left, right| match (left, right) {
                    (Node::Element(left), Node::Element(right)) => left.local().cmp(right.local()),
                    _ => unreachable!(),
                });
            }
        }
    };
    sort_run_properties(&mut expected_inline);
    let mut candidate = inline.clone();
    sort_run_properties(&mut candidate);
    if super::xml::same_markup(&expected_inline.bytes(), &candidate.bytes()) {
        return true;
    }
    plain_cell_string(expected)
        .zip(plain_cell_string(inline))
        .is_some_and(|(expected, actual)| expected == actual)
}

#[test]
fn xls_conversion_compares_rich_text_escape_and_rgb_spellings() {
    let inline = |rgb, text| {
        super::xml::parse(
            format!(
                r#"<is xmlns="{NS}"><r><rPr><color rgb="{rgb}"/><sz val="24"/></rPr><t xml:space="preserve">{text}</t></r></is>"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let colors = super::colors::WorkbookColors::read(&Package::default(), None);
    let original = inline("ff173f5f", "_xd83c__xdf75_東京");
    let regenerated = inline("FF173F5F", "🍵東京");
    assert!(equivalent_shared_string(&original, &regenerated, &colors));
    assert!(!equivalent_shared_string(
        &original,
        &inline("00173F5F", "🍵東京"),
        &colors
    ));
    assert!(!equivalent_shared_string(
        &original,
        &inline("FF173F5F", "🍵大阪"),
        &colors
    ));
}

fn plain_cell_string(item: &Element) -> Option<(String, Vec<PhoneticRun>)> {
    fn text(element: &Element) -> Option<String> {
        (element.name == "t"
            && element.namespace_uri() == Some(NS)
            && element.attrs.iter().all(|(name, value)| {
                name == "xml:space" && matches!(value.as_str(), "preserve" | "default")
            })
            && element
                .children
                .iter()
                .all(|node| matches!(node, Node::Text(_))))
        .then(|| decode_xstring(&element.text()))
    }
    if !item.attrs.is_empty() {
        return None;
    }
    let mut base = String::new();
    let mut readings = Vec::new();
    for node in &item.children {
        let Node::Element(child) = node else {
            return None;
        };
        if child.namespace_uri() != Some(NS) {
            return None;
        }
        match (child.name.as_str(), child.children.as_slice()) {
            ("t", _) if readings.is_empty() => base.push_str(&text(child)?),
            ("r", [Node::Element(value)]) if child.attrs.is_empty() && readings.is_empty() => {
                base.push_str(&text(value)?)
            }
            ("rPh", [Node::Element(value)]) if child.attrs.len() == 2 => {
                readings.push(PhoneticRun {
                    start: child.attr("sb")?.trim().parse().ok()?,
                    end: child.attr("eb")?.trim().parse().ok()?,
                    text: text(value)?,
                });
            }
            _ => return None,
        }
    }
    Some((base, readings))
}

#[derive(Clone, Default, PartialEq, Eq)]
struct PhoneticProperties {
    font: Option<usize>,
    alignment: Option<PhoneticAlignment>,
    kind: Option<PhoneticType>,
}

fn plain_phonetic_properties(element: &Element) -> Option<PhoneticProperties> {
    if !element.attrs.iter().all(|(name, _)| {
        matches!(name.as_str(), "fontId" | "alignment" | "type" | "xmlns")
            || name.starts_with("xmlns:")
    }) || !element.children.iter().all(|node| {
        matches!(node, Node::Text(text) if text.trim().is_empty())
    }) {
        return None;
    }
    let properties = PhoneticProperties::read(element);
    properties.font?;
    properties.alignment?;
    properties.kind?;
    Some(properties)
}

impl PhoneticProperties {
    fn read(element: &Element) -> Self {
        Self {
            font: element.attr("fontId").and_then(|value| value.trim().parse().ok()),
            kind: element.attr("type").map_or(
                Some(PhoneticType::FullWidthKatakana),
                PhoneticType::from_xml,
            ),
            alignment: match element.attr("alignment").map(str::trim) {
                Some("noControl") => Some(PhoneticAlignment::NoControl),
                None | Some("left") => Some(PhoneticAlignment::Left),
                Some("center") => Some(PhoneticAlignment::Center),
                Some("distributed") => Some(PhoneticAlignment::Distributed),
                _ => None,
            },
        }
    }
}

fn cell_string(
    element: &Element,
) -> (String, Option<String>, Vec<PhoneticRun>, Option<PhoneticProperties>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    for child in element.elements().filter(|e| e.namespace_uri() == Some(NS)) {
        match child.local() {
            "t" => text.push_str(&decode_xstring(&child.text())),
            "r" => {
                if let Some(run) = child.child_ns("t", NS) {
                    text.push_str(&decode_xstring(&run.text()));
                }
            }
            "rPh" => {
                if let Some(run) = child.child_ns("t", NS) {
                    let text = decode_xstring(&run.text());
                    if let (Some(start), Some(end)) = (
                        child.attr("sb").and_then(|value| value.trim().parse().ok()),
                        child.attr("eb").and_then(|value| value.trim().parse().ok()),
                    ) {
                        runs.push(PhoneticRun { start, end, text });
                    }
                }
            }
            _ => {}
        }
    }
    retain_valid_phonetic_runs(&text, &mut runs);
    let reading: String = runs.iter().map(|run| run.text.as_str()).collect();
    let properties = element
        .child_ns("phoneticPr", NS)
        .map(PhoneticProperties::read);
    (
        text,
        (!reading.is_empty()).then_some(reading),
        runs,
        properties,
    )
}

fn cell_text_runs(element: &Element, colors: &super::colors::WorkbookColors) -> Vec<CellTextRun> {
    let mut end = 0;
    let mut runs = Vec::new();
    for child in element.elements().filter(|e| e.namespace_uri() == Some(NS)) {
        let text = match child.local() {
            "t" => Some(child),
            "r" => child.child_ns("t", NS),
            _ => None,
        };
        let Some(text) = text else { continue };
        let start = end;
        end += decode_xstring(&text.text()).len();
        if start == end || child.local() != "r" {
            continue;
        }
        let Some(props) = child.child_ns("rPr", NS) else {
            continue;
        };
        let value = |name| {
            props.child_ns(name, NS).and_then(|p| p.attr("val")).map(str::trim)
        };
        let flag = |name| {
            props
                .child_ns(name, NS)
                .map(|p| !matches!(p.attr("val").map(str::trim), Some("0" | "false")))
        };
        let charset = cell_font_charset(props);
        runs.push(CellTextRun {
            range: start..end,
            font: colors
                .theme_font_family(value("scheme"))
                .or_else(|| value("rFont"))
                .filter(|font| !font.is_empty())
                .map(str::to_owned),
            text_language: charset
                .and_then(super::xls_fonts::charset_language)
                .map(str::to_owned),
            font_charset: charset.and_then(super::xls_fonts::charset_override),
            size: value("sz")
                .and_then(|size| size.parse().ok())
                .filter(|size| (1. ..=409.).contains(size)),
            color: props
                .child_ns("color", NS)
                .map(|color| colors.resolve(color, [0; 3])),
            bold: flag("b"),
            italic: flag("i"),
            strike: flag("strike"),
            underline: props
                .child_ns("u", NS)
                .map(|_| value("u").unwrap_or("single").to_owned()),
            script: match props
                .child_ns("vertAlign", NS)
                .and_then(|e| e.attr("val"))
                .map(str::trim)
            {
                Some("superscript") => Some(CellTextScript::Superscript),
                Some("subscript") => Some(CellTextScript::Subscript),
                Some("baseline") => Some(CellTextScript::Baseline),
                _ => None,
            },
        });
    }
    runs
}

fn write_cell_text_runs(item: &mut Element, text: &str, runs: &[CellTextRun]) -> Result<()> {
    let text_node =
        |value| Element::value("t", &encode_xstring(value)).with("xml:space", "preserve");
    let mut end = 0;
    for run in runs {
        let gap = text
            .get(end..run.range.start)
            .ok_or("文字書式の範囲が不正です")?;
        let value = text
            .get(run.range.clone())
            .ok_or("文字書式の範囲が不正です")?;
        if !gap.is_empty() {
            let mut plain = Element::new("r");
            plain.push(text_node(gap));
            item.push(plain);
        }
        let mut properties = Element::new("rPr");
        if let Some(font) = &run.font {
            properties.push(Element::new("rFont").with("val", font));
        }
        if let Some(charset) =
            super::xls_fonts::font_charset(run.text_language.as_deref(), run.font_charset)
        {
            properties.push(Element::new("charset").with("val", &charset.to_string()));
        }
        for (tag, flag) in [("b", run.bold), ("i", run.italic), ("strike", run.strike)] {
            if let Some(enabled) = flag {
                properties.push(Element::new(tag).with("val", if enabled { "1" } else { "0" }));
            }
        }
        if let Some(color) = run.color {
            properties.push(rgb_element("color", color));
        }
        if let Some(size) = run.size {
            properties.push(Element::new("sz").with("val", &size.to_string()));
        }
        if let Some(underline) = &run.underline {
            properties.push(Element::new("u").with("val", underline));
        }
        let script = match run.script {
            Some(CellTextScript::Baseline) => Some("baseline"),
            Some(CellTextScript::Superscript) => Some("superscript"),
            Some(CellTextScript::Subscript) => Some("subscript"),
            None => None,
        };
        if let Some(script) = script {
            properties.push(Element::new("vertAlign").with("val", script));
        }
        let mut formatted = Element::new("r");
        formatted.push(properties);
        formatted.push(text_node(value));
        item.push(formatted);
        end = run.range.end;
    }
    if end < text.len() {
        let mut plain = Element::new("r");
        plain.push(text_node(&text[end..]));
        item.push(plain);
    }
    Ok(())
}

fn linked_workbook_part(rels: &Element, kind: &str, label: &str) -> Result<Option<String>> {
    let mut links = rels.elements().filter(|link| {
        link.local() == "Relationship" && link.attr("Type").is_some_and(|uri| {
            uri.strip_prefix("http://schemas.openxmlformats.org/officeDocument/2006/relationships/")
                .or_else(|| uri.strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships/"))
                == Some(kind)
        })
    });
    let Some(link) = links.next() else { return Ok(None) };
    if links.next().is_some() {
        return Err(format!("{label}の参照先が複数あります"));
    }
    if !matches!(link.attr("TargetMode"), None | Some("Internal")) {
        return Err(format!("外部の{label}は開けません"));
    }
    let target = link.attr("Target").filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{label}の参照先がありません"))?;
    resolve_part("xl/workbook.xml", target).map(Some)
}

fn shared_string_part(rels: &Element) -> Result<String> {
    Ok(linked_workbook_part(rels, "sharedStrings", "共有文字列")?
        .unwrap_or_else(|| "xl/sharedStrings.xml".into()))
}

const DEFAULT_STYLES_PART: &str = "xl/styles.xml";

pub(super) fn styles_part(package: &Package) -> Result<String> {
    let name = "xl/_rels/workbook.xml.rels";
    if !package.parts.contains_key(name) {
        return Ok(DEFAULT_STYLES_PART.into());
    }
    Ok(linked_workbook_part(&package.get(name)?, "styles", "ブック書式")?
        .unwrap_or_else(|| DEFAULT_STYLES_PART.into()))
}

fn workbook_styles(package: &Package, rels: &Element) -> Result<(String, Option<Element>)> {
    let linked = linked_workbook_part(rels, "styles", "ブック書式")?;
    if linked.is_none() && !package.parts.contains_key(DEFAULT_STYLES_PART) {
        return Ok((DEFAULT_STYLES_PART.into(), None));
    }
    let part = linked.unwrap_or_else(|| DEFAULT_STYLES_PART.into());
    let styles = package.get(&part).map_err(|e| format!("ブック書式 {part}: {e}"))?;
    if styles.local() != "styleSheet" || styles.namespace_uri().is_some_and(|ns| ns != NS) {
        return Err(format!("ブック書式の形式が不正です: {part}"));
    }
    Ok((part, Some(styles)))
}

fn shared_string_table(package: &Package, part: &str) -> Result<Option<Element>> {
    if !package.parts.contains_key(part) {
        return Ok(None);
    }
    let mut table = package.get(part).map_err(|e| format!("共有文字列 {part}: {e}"))?;
    // Accept legacy unqualified sst trees without counting extension elements.
    if table.name == "sst" && table.namespace_uri().is_none() {
        table.set("xmlns", NS);
        table.resolve_created_namespaces();
    }
    if !is_sheet_element(&table, "sst") {
        return Err(format!("共有文字列の形式が不正です: {part}"));
    }
    Ok(Some(table))
}

#[test]
fn relocated_workbook_styles_survive_edits_and_clipboard_comparison() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let amount = sheets[0].ensure_cell(1, 1);
    amount.input = "1234567".into();
    amount.style.number_format = "#,##0".into();
    doc.recalculate();
    let original = write(&doc).unwrap();
    let mut moved = original.clone();
    let path = "xl/layout/number.xml";
    let bytes = moved.parts.remove(DEFAULT_STYLES_PART).unwrap();
    moved.parts.insert(path.into(), bytes);
    let rels_path = "xl/_rels/workbook.xml.rels";
    let mut rels = moved.get(rels_path).unwrap();
    let link = rels.elements_mut()
        .find(|e| e.attr("Type").is_some_and(|ty| ty.ends_with("/styles"))).unwrap();
    link.set("Target", "layout/number.xml");
    moved.put(rels_path, &rels);
    let mut types = moved.get("[Content_Types].xml").unwrap();
    types.elements_mut().find(|e| e.attr("PartName") == Some("/xl/styles.xml"))
        .unwrap().set("PartName", &format!("/{path}"));
    moved.put("[Content_Types].xml", &types);
    assert!(super::clipboard_styles_match(&original, &moved));
    assert!(super::clipboard_styles_match(&moved, &original));
    let mut with_dependencies = moved.clone();
    with_dependencies.parts.insert(super::charts::relpath(path), Vec::new());
    assert!(!super::clipboard_styles_match(&with_dependencies, &original));
    let mut edited = read(moved).unwrap();
    let Content::Sheets(sheets) = &mut edited.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).style.bold = true;
    let saved = write(&edited).unwrap();
    assert!(saved.parts.contains_key(path));
    assert!(!saved.parts.contains_key(DEFAULT_STYLES_PART));
    let mut reopened = read(saved).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else { unreachable!() };
    let cell = &sheets[0].cells["A1"];
    assert!(cell.style.bold);
    assert_eq!(cell.display, "1,234,567");
}

#[test]
fn shared_strings_follow_the_internal_workbook_link_only() {
    let resolve = |targets: &[&str]| {
        let mut rels = Element::new("Relationships");
        for target in targets {
            rels.push(Element::new("Relationship")
                .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings")
                .with("Target", target));
        }
        shared_string_part(&rels)
    };
    assert_eq!(resolve(&[]).unwrap(), "xl/sharedStrings.xml");
    assert_eq!(resolve(&["../strings/ja.xml"]).unwrap(), "strings/ja.xml");
    assert_eq!(resolve(&["/xl/data/items.xml"]).unwrap(), "xl/data/items.xml");
    assert!(resolve(&["../../strings.xml"]).is_err());
    assert!(resolve(&["one.xml", "two.xml"]).is_err());
    assert!(resolve(&[""]).is_err());
}

#[test]
fn relocated_shared_strings_preserve_indices_and_ruby_on_edit() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).input = "元".into();
    let mut package = write(&doc).unwrap();
    let rels_part = "xl/_rels/workbook.xml.rels";
    let mut rels = package.get(rels_part).unwrap();
    rels.push(rels.new_child("Relationship")
        .with("Id", "strings")
        .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings")
        .with("Target", "data/text.xml"));
    package.put(rels_part, &rels);
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let row = root.child_ns_mut("sheetData", NS).unwrap().child_ns_mut("row", NS).unwrap();
    *row.child_ns_mut("c", NS).unwrap() = xml::parse(
        format!(r#"<c xmlns="{NS}" r="A1" t="s"><v> 1 </v></c>"#).as_bytes()
    ).unwrap();
    package.put(part, &root);
    let error = read(package.clone()).err().unwrap();
    assert!(error.contains("!A1") && error.contains("共有文字列"), "{error}");
    let table = |xml: &str| super::xml::parse(
        format!(r#"<sst xmlns="{NS}" xmlns:x="urn:test">{xml}</sst>"#).as_bytes()
    ).unwrap();
    package.put("xl/sharedStrings.xml", &table("<si><t>元</t></si><si><t>別</t></si>"));
    package.put("xl/data/text.xml", &table("<si><t>東京</t></si><x:si/>"));
    assert!(read(package.clone()).is_err());
    package.put("xl/data/text.xml", &table(
        r#"<si><t>東京</t></si><x:si/><si><t>大阪</t><rPh sb="0" eb="2"><t>オオサカ</t></rPh><phoneticPr fontId="0"/></si>"#
    ));
    let mut opened = read(package).unwrap();
    let Content::Sheets(sheets) = &mut opened.content else { unreachable!() };
    sheets[0].ensure_cell(1, 2).input = "42".into();
    let saved = read(write(&opened).unwrap()).unwrap();
    let Content::Sheets(sheets) = &saved.content else { unreachable!() };
    let cell = &sheets[0].cells["A1"];
    assert_eq!(cell.input, "大阪");
    assert_eq!(cell.phonetic_text.as_deref(), Some("オオサカ"));
    assert_eq!(sheets[0].cells["B1"].input, "42");
}

pub fn read(mut p: Package) -> Result<Document> {
    let book = p.get("xl/workbook.xml")?;
    let view_id = primary_workbook_view(&book);
    let date_system = if ["workbookPr", "bookPr"].iter().any(|name| {
        book.child(name)
            .is_some_and(|e| matches!(e.attr("date1904").map(str::trim), Some("1" | "true")))
    }) {
        crate::date_format::DateSystem::Excel1904
    } else {
        crate::date_format::DateSystem::Excel1900
    };
    let rels = p.get("xl/_rels/workbook.xml.rels")?;
    let dynamic_ids = dynamic_arrays::indices(&p, &rels)?;
    let (_, styles) = workbook_styles(&p, &rels)?;
    // An optional styles part is materialized on first save. Use that same
    // Normal font for initial layout, including digit widths and ruby fallback.
    let styles = styles.or_else(|| Some(default_workbook_styles(None)));
    let colors = super::colors::WorkbookColors::read(&p, styles.as_ref());
    let shared_part = shared_string_part(&rels)?;
    let shared = shared_string_table(&p, &shared_part)?
        .map(|e| {
            e.elements()
                .filter(|element| is_sheet_element(element, "si"))
                .map(|element| (cell_string(element), cell_text_runs(element, &colors)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let digit_width = column_digit_width(&colors, styles.as_ref());
    let phonetic_fonts: Vec<_> = styles
        .as_ref()
        .and_then(|root| root.child("fonts"))
        .into_iter()
        .flat_map(Element::elements)
        .map(|font| {
            let mut style = Style::default();
            read_cell_font(&mut style, font, &colors);
            style
        })
        .collect();
    let normal_font = styles.as_ref().and_then(normal_style_font).map(|font| {
        let mut style = Style::default();
        read_cell_font(&mut style, font, &colors);
        style
    });
    let resolve_phonetic_font = |properties: &PhoneticProperties| {
        properties
            .font
            .and_then(|id| phonetic_fonts.get(id))
            .or(normal_font.as_ref())
            .or_else(|| phonetic_fonts.first())
            .cloned()
    };
    let mut formula_model = ironcalc_base::Model::new_empty("Import", "en", "UTC", "en")?;
    let entries = workbook_sheets(&book).collect::<Vec<_>>();
    if !entries.is_empty() {
        for _ in 1..entries.len() {
            formula_model.new_sheet();
        }
        for i in 0..entries.len() {
            formula_model.rename_sheet_by_index(i as u32, &format!("wxele_import_{i}"))?;
        }
        for (i, s) in entries.iter().enumerate() {
            formula_model.rename_sheet_by_index(i as u32, s.attr("name").unwrap_or("Sheet"))?;
        }
    }
    let mut sheets = vec![];
    let mut drawing_warnings = vec![];
    if !entries.is_empty() {
        for e in entries {
            let id = e.attr("r:id").unwrap_or("");
            let rel = rels
                .elements()
                .find(|r| r.attr("Id") == Some(id))
                .ok_or("シートの参照がありません")?;
            if rel.attr("TargetMode") == Some("External") {
                return Err("外部シートは開けません".into());
            }
            let part = resolve_part(
                "xl/workbook.xml",
                rel.attr("Target").ok_or("シート参照先がありません")?,
            )?;
            let mut root = p.get(&part)?;
            let chart_sheet = root.local() == "chartsheet";
            let resolved_addresses = resolve_implicit_addresses(&mut root)?;
            if expand_shared_formulas(&mut root, &mut formula_model, sheets.len() as u32)?
                || resolved_addresses
            {
                p.put(&part, &root);
            }
            let mut dynamic_anchors = Vec::new();
            let mut sheet = Sheet::new(e.attr("name").unwrap_or("Sheet"));
            sheet.date_system = date_system;
            sheet.tab_color = root
                .child_ns("sheetPr", NS)
                .and_then(|properties| properties.child_ns("tabColor", NS))
                .filter(|color| {
                    ["rgb", "theme", "indexed"]
                        .into_iter()
                        .any(|name| color.attr(name).is_some())
                })
                .map(|color| colors.resolve(color, [24, 104, 69]));
            if let Some(m) = root.child_ns("mergeCells", NS) {
                sheet.merges = m
                    .elements()
                    .filter(|e| is_sheet_element(e, "mergeCell"))
                    .filter_map(|e| e.attr("ref").map(str::trim).map(str::to_owned))
                    .collect();
            }
            sheet.sheet_protection = super::xls_protection::worksheet_settings(&root);
            sheet.extended_sheet_lock = sheet.sheet_protection.is_none()
                && matches!(root.child_ns("sheetProtection", NS)
                    .and_then(|node| node.attr("sheet")).map(str::trim), Some("1" | "true"));
            // A true flag prohibits formatting. All three restrictions default to true.
            let protection = root.child_ns("sheetProtection", NS);
            let permitted = |name: &str| matches!(
                protection.and_then(|node| node.attr(name)).map(str::trim),
                Some("0" | "false")
            );
            sheet.custom_protection = protection.is_some_and(|node| {
                sheet.sheet_protection.is_none() || node.attr("password").is_some()
                    || node.elements().next().is_some()
            });
            sheet.allow_cell_formatting = permitted("formatCells");
            sheet.allow_row_formatting = permitted("formatRows");
            sheet.allow_column_formatting = permitted("formatColumns");
            sheet.allow_auto_filter = permitted("autoFilter");
            // A saved criterion may currently match every row. Remember it even
            // when recalculation can skip scanning the worksheet for hidden rows.
            sheet.worksheet_filter_active = root.child_ns("autoFilter", NS)
                .is_some_and(super::pivot_cache::has_filter_conditions);
            sheet.show_outline_symbols = outline_symbols_default(&root);
            if let Some(view) = root.child_ns("sheetViews", NS).and_then(|views| {
                views
                    .elements()
                    .filter(|view| matches_sheet_view(view, view_id))
                    .last()
            }) {
                let flag = |name| view.attr(name).map(str::trim);
                sheet.right_to_left = matches!(flag("rightToLeft"), Some("1" | "true"));
                sheet.show_gridlines = !matches!(flag("showGridLines"), Some("0" | "false"));
                sheet.gridline_color =
                    gridline_index(view).map(|index| colors.indexed_color(index));
                sheet.show_headings = !matches!(flag("showRowColHeaders"), Some("0" | "false"));
                sheet.show_zeros = !matches!(flag("showZeros"), Some("0" | "false"));
                if let Some(value) = view.attr("showOutlineSymbols") {
                    sheet.show_outline_symbols = !matches!(value.trim(), "0" | "false");
                }
                sheet.show_formulas = matches!(flag("showFormulas"), Some("1" | "true"));
                sheet.frozen_panes = frozen_pane_splits(view);
                if let Some(splits) = sheet.frozen_panes {
                    for selection in view.elements().filter(|e| is_sheet_element(e, "selection")) {
                        let pane = selection.attr("pane").unwrap_or("topLeft");
                        if pane != active_pane(view)
                            && let Some(index) = FROZEN_PANE_NAMES.iter().position(|name| *name == pane)
                            && let Some(cell) = selection.attr("activeCell").and_then(parse_address)
                            && let Some(area) = rectangular_selection_area(selection)
                            && (PaneSelection { active: cell, area }).fits(XLSX_VIEW_LIMITS)
                            && usize::from(frozen_pane_index(splits, cell)) == index
                        {
                            sheet.inactive_pane_selections.insert(index as u8, PaneSelection {
                                active: cell,
                                area,
                            });
                        }
                    }
                }
                if let Some(selection) = active_selection(view) {
                    sheet.active_cell = selection.attr("activeCell").and_then(parse_address);
                    sheet.selection_end = rectangular_selection_end(
                        selection,
                        &sheet,
                        sheet.active_cell.unwrap_or((1, 1)),
                    );
                    if sheet.selection_end.is_some() {
                        sheet.active_cell.get_or_insert((1, 1));
                    }
                }
                sheet.view_origin = view_origin_element(view)
                    .attr("topLeftCell")
                    .and_then(parse_address);
            }
            sheet.visibility = match e.attr("state").unwrap_or("visible") {
                "visible" => SheetVisibility::Visible,
                "hidden" => SheetVisibility::Hidden,
                "veryHidden" => SheetVisibility::VeryHidden,
                _ => return Err("シートの表示状態が不正です".into()),
            };
            sheet.default_rows_hidden = matches!(
                root.child_ns("sheetFormatPr", NS)
                    .and_then(|e| e.attr("zeroHeight"))
                    .map(str::trim),
                Some("1" | "true")
            );
            sheet.default_row_height = root
                .child_ns("sheetFormatPr", NS)
                .and_then(|format| default_row_points(format, sheet.default_rows_hidden))
                .unwrap_or(15.);
            sheet.default_row_height_custom =
                root.child_ns("sheetFormatPr", NS).and_then(|format| {
                    match format.attr("customHeight").map(str::trim) {
                        None | Some("0" | "false") => Some(false),
                        Some("1" | "true") => Some(true),
                        _ => None,
                    }
                });
            sheet.default_column_width =
                default_column_points(root.child_ns("sheetFormatPr", NS), digit_width);
            // Excel defaults to percent scaling; fitToWidth alone does not enable fitting.
            sheet.print.fit_width = false;
            sheet.source_part = Some(part);
            let sheet_phonetics = root
                .child_ns("phoneticPr", NS)
                .map(PhoneticProperties::read);
            sheet.phonetic_defaults = sheet_phonetics.as_ref().and_then(|properties| {
                Some(SheetPhoneticDefaults::from_settings(
                    resolve_phonetic_font(properties),
                    properties.kind?,
                    properties.alignment?,
                ))
            });
            let mut phonetic_columns = std::collections::BTreeSet::new();
            if let Some(outline) = root
                .child_ns("sheetPr", NS)
                .and_then(|properties| properties.child_ns("outlinePr", NS))
            {
                let flag = |name| outline.attr(name).map(str::trim);
                sheet.outline_summary_below = !matches!(flag("summaryBelow"), Some("0" | "false"));
                sheet.outline_summary_right = !matches!(flag("summaryRight"), Some("0" | "false"));
                sheet.outline_apply_styles = matches!(flag("applyStyles"), Some("1" | "true"));
            }
            for cols in root.elements().filter(|e| is_sheet_element(e, "cols")) {
                for col in cols.elements().filter(|e| is_sheet_element(e, "col")) {
                    let a = col
                        .attr("min")
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .unwrap_or(1)
                        .max(1);
                    let b = col
                        .attr("max")
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .unwrap_or(a)
                        .min(16384);
                    let width = stored_column_points(col.attr("width"), digit_width);
                    for c in a..=b {
                        match phonetic_flag(col.attr("phonetic")) {
                            Some(true) => {
                                phonetic_columns.insert(c);
                            }
                            Some(false) => {
                                phonetic_columns.remove(&c);
                            }
                            _ => {}
                        }
                        if let Some(id) = col.attr("style") {
                            sheet
                                .column_styles
                                .insert(c, read_style(styles.as_ref(), Some(id), &colors));
                        }
                        if let Some(width) = width {
                            sheet.widths.insert(c, width);
                            if matches!(col.attr("bestFit").map(str::trim), Some("1" | "true")) {
                                sheet.automatic_column_widths.insert(c, width);
                            } else {
                                sheet.automatic_column_widths.remove(&c);
                            }
                        }
                        match col.attr("hidden").map(str::trim) {
                            Some("1" | "true") => {
                                sheet.hidden_columns.insert(c);
                            }
                            Some("0" | "false") => {
                                sheet.hidden_columns.remove(&c);
                            }
                            _ => {}
                        }
                        if let Some(level) = col
                            .attr("outlineLevel")
                            .and_then(|value| value.trim().parse::<u8>().ok())
                            .filter(|level| *level <= 7)
                        {
                            if level == 0 {
                                sheet.column_outline_levels.remove(&c);
                            } else {
                                sheet.column_outline_levels.insert(c, level);
                            }
                        }
                        match col.attr("collapsed").map(str::trim) {
                            Some("1" | "true") => {
                                sheet.collapsed_columns.insert(c);
                            }
                            Some("0" | "false") => {
                                sheet.collapsed_columns.remove(&c);
                            }
                            _ => {}
                        }
                    }
                }
            }
            if let Some(data) = root.child_ns("sheetData", NS) {
                sheet.source_rows_tracked = true;
                for row in data.elements().filter(|e| is_sheet_element(e, "row")) {
                    if let Some(r) = row.attr("r").and_then(|r| r.parse::<u32>().ok()) {
                        if sheet.source_rows.insert(r, r).is_some() {
                            return Err(format!("{}: 行番号 {r} が重複しています", sheet.name));
                        }
                        if let Some(level) = row
                            .attr("outlineLevel")
                            .and_then(|value| value.trim().parse::<u8>().ok())
                            .filter(|level| (1..=7).contains(level))
                        {
                            sheet.row_outline_levels.insert(r, level);
                        }
                        if matches!(row.attr("collapsed").map(str::trim), Some("1" | "true")) {
                            sheet.collapsed_rows.insert(r);
                        }
                    }
                    if matches!(row.attr("customFormat").map(str::trim), Some("1" | "true"))
                        && let (Some(r), Some(id)) = (
                            row.attr("r").and_then(|s| s.parse::<u32>().ok()),
                            row.attr("s"),
                        )
                    {
                        sheet
                            .row_styles
                            .insert(r, read_style(styles.as_ref(), Some(id), &colors));
                    }
                    if matches!(row.attr("hidden").map(str::trim), Some("1" | "true"))
                        && let Some(r) = row.attr("r").and_then(|s| s.parse().ok())
                    {
                        sheet.hidden_rows.insert(r);
                    }
                    if let Some(r) = row.attr("r").and_then(|s| s.parse().ok()) {
                        if let Some(h) = row_height_points(row) {
                            sheet.heights.insert(r, h);
                            if !matches!(
                                row.attr("customHeight").map(str::trim),
                                Some("1" | "true")
                            ) {
                                sheet.automatic_row_heights.insert(r, h);
                            }
                        } else if sheet.default_rows_hidden && !sheet.hidden_rows.contains(&r) {
                            sheet.heights.insert(r, sheet.default_row_height);
                        }
                    }
                    for c in row.elements().filter(|e| is_sheet_element(e, "c")) {
                        let Some(addr) = c.attr("r") else { continue };
                        let Some((_, column)) = parse_address(addr) else {
                            continue;
                        };
                        let phonetic_visibility = phonetic_flag(c.attr("ph"));
                        let show_phonetic = phonetic_visibility
                            .or_else(|| phonetic_flag(row.attr("ph")))
                            .unwrap_or_else(|| phonetic_columns.contains(&column));
                        let stored_value = c.child_ns("v", NS);
                        let formula = c.child_ns("f", NS);
                        if let Some(f) = formula
                            && matches!(f.attr("t"), Some("array" | "dataTable"))
                        {
                            let area = range(f.attr("ref").unwrap_or(addr))
                                .ok_or_else(|| format!("{addr}: 配列数式の範囲が不正です"))?;
                            if f.attr("t") == Some("array") && c.attr("cm").is_none() {
                                sheet.fixed_arrays.insert(addr.to_owned());
                            } else if f.attr("t") == Some("array")
                                && c.attr("cm").and_then(|n| n.parse::<usize>().ok())
                                    .is_some_and(|n| dynamic_ids.contains(&n))
                            {
                                dynamic_anchors.push(addr.to_owned());
                            }
                            sheet.result_ranges.insert(addr.to_owned(), area);
                        }
                        let inline_text = c.child_ns("is", NS);
                        let mut value = stored_value.map(Element::text).unwrap_or_default();
                        match c.attr("t") {
                            Some("str") => value = decode_xstring(&value),
                            None | Some("b" | "d" | "e" | "n" | "s") => {
                                let trimmed = value.trim();
                                if trimmed.len() != value.len() {
                                    value = trimmed.to_owned();
                                }
                            }
                            _ => {}
                        }
                        let shared_item = if c.attr("t") == Some("s") && !value.is_empty() {
                            Some(value.parse::<usize>().ok()
                                .and_then(|index| shared.get(index))
                                .ok_or_else(|| format!(
                                    "{}!{addr}: 共有文字列の番号が不正です（{} 件、参照先 {shared_part}）",
                                    sheet.name, shared.len()
                                ))?)
                        } else {
                            None
                        };
                        let date_format = if c.attr("t") == Some("d") && !value.is_empty() {
                            let (serial, format) =
                                crate::date_format::iso_cell_in(&value, date_system).ok_or_else(
                                    || format!("セル {addr} の ISO 日付に対応していません"),
                                )?;
                            value = serial.to_string();
                            Some(format)
                        } else {
                            None
                        };
                        let mut phonetic_text = None;
                        let mut phonetic_runs = Vec::new();
                        let mut phonetic_properties = None;
                        let mut input = if let Some(f) = formula {
                            if f.text().is_empty() {
                                value.clone()
                            } else {
                                format!("={}", f.text())
                            }
                        } else {
                            match c.attr("t").unwrap_or("") {
                                "s" => {
                                    let (text, reading, runs, properties) = shared_item
                                    .map(|(value, _)| value)
                                        .cloned()
                                        .unwrap_or_default();
                                    phonetic_text = reading;
                                    phonetic_runs = runs;
                                    phonetic_properties = properties;
                                    text
                                }
                                "inlineStr" => {
                                    let (text, reading, runs, properties) =
                                        inline_text.map(cell_string).unwrap_or_default();
                                    phonetic_text = reading;
                                    phonetic_runs = runs;
                                    phonetic_properties = properties;
                                    text
                                }
                                "b" => {
                                    if matches!(value.as_str(), "1" | "true") {
                                        "TRUE".into()
                                    } else {
                                        "FALSE".into()
                                    }
                                }
                                _ => value.clone(),
                            }
                        };
                        if formula.is_none()
                            && matches!(c.attr("t"), Some("s" | "inlineStr" | "str"))
                            && Cell::needs_text_prefix(&input)
                        {
                            input.insert(0, '\'');
                        }
                        let source_style = Some(c.attr("s").unwrap_or("0").to_string());
                        let rich_text_runs = if formula.is_some() {
                            Vec::new()
                        } else {
                            match c.attr("t") {
                                Some("s") => shared_item
                                .map(|(_, runs)| runs.clone())
                                    .unwrap_or_default(),
                                Some("inlineStr") => inline_text
                                    .map(|element| cell_text_runs(element, &colors))
                                    .unwrap_or_default(),
                                _ => Vec::new(),
                            }
                        };
                        let mut style =
                            read_style(styles.as_ref(), source_style.as_deref(), &colors);
                        if let Some(format) = date_format
                            && style.number_format.eq_ignore_ascii_case("General")
                        {
                            style.number_format = format.into();
                        }
                        if formula.is_some() {
                            let cached = if c.attr("t") == Some("inlineStr") {
                                inline_text.map(|inline| format!("'{}", cell_string(inline).0))
                            } else {
                                stored_value.and_then(|_| match c.attr("t") {
                                    None | Some("n" | "d" | "e") if !value.is_empty() => {
                                        Some(value.clone())
                                    }
                                    Some("str") => Some(format!("'{value}")),
                                    Some("s") => shared_item
                                        .map(|((text, ..), _)| format!("'{text}")),
                                    Some("b") if matches!(value.as_str(), "0" | "false") => {
                                        Some("FALSE".into())
                                    }
                                    Some("b") if matches!(value.as_str(), "1" | "true") => {
                                        Some("TRUE".into())
                                    }
                                    _ => None,
                                })
                            };
                            sheet
                                .saved_formula_filter_values
                                .insert(addr.into(), cached);
                        }
                        let phonetic_properties = phonetic_properties
                            .or_else(|| phonetic_text.as_ref().and_then(|_| sheet_phonetics.clone()));
                        let phonetic_font = phonetic_properties.as_ref().and_then(resolve_phonetic_font);
                        let phonetic_properties = phonetic_properties.unwrap_or_default();
                        if sheet.cells.insert(
                            addr.into(),
                            Cell {
                                display_color: None,
                                relative_indent: 0,
                                value_type: match c.attr("t") {
                                    Some("s" | "inlineStr" | "str") => 2,
                                    Some("b") => 4,
                                    Some("e") => 16,
                                    _ => 1,
                                },
                                original_input: Some(input.clone()),
                                source_address: Some(addr.into()),
                                source_sheet_part: None,
                                original_style: Some(style.clone()),
                                rich_text_runs,
                                rich_text_edited: false,
                                phonetic_text,
                                phonetic_runs,
                                show_phonetic,
                                phonetic_edited: false,
                                phonetic_visibility,
                                phonetic_font,
                                phonetic_alignment: phonetic_properties.alignment,
                                phonetic_type: phonetic_properties.kind,
                                xls_phonetic_extension: None,
                                input,
                                display: value.clone(),
                                value,
                                style,
                                source_style,
                            },
                        ).is_some() {
                            return Err(format!("{}: セル番地 {addr} が重複しています", sheet.name));
                        }
                    }
                }
            }
            let (rules, warnings) = super::conditional::read(&root, styles.as_ref(), &colors);
            sheet.conditional_rules = rules;
            sheet.extended_conditional_xml = super::conditional::extended_source(&root);
            if let Some(source) = &sheet.extended_conditional_xml {
                match super::conditional::extended_bars(
                    source,
                    &mut sheet.conditional_rules,
                    &colors,
                ) {
                    Ok(rules) => sheet.extended_bar_rules = rules,
                    Err(error) => drawing_warnings.push(format!("拡張データバー: {error}")),
                }
            }
            drawing_warnings.extend(warnings);
            super::outline_hidden::read_xlsx(&root, NS, &mut sheet);
            sheet.print.grid = root.child_ns("printOptions", NS).is_some_and(print_grid);
            let page_setup_properties = root
                .child_ns("sheetPr", NS)
                .and_then(|pr| pr.child_ns("pageSetUpPr", NS));
            sheet.show_auto_page_breaks = !matches!(
                page_setup_properties
                    .and_then(|pr| pr.attr("autoPageBreaks"))
                    .map(str::trim),
                Some("0" | "false")
            );
            sheet.print.fit_width = matches!(
                page_setup_properties
                    .and_then(|pr| pr.attr("fitToPage"))
                    .map(str::trim),
                Some("1" | "true")
            );
            if sheet.print.fit_width {
                sheet.print.fit_pages = Some([1, 1]);
            }
            if let Some(e) = root.child_ns("pageSetup", NS) {
                sheet.print.print_notes = match e.attr("cellComments").map(str::trim) {
                    Some("asDisplayed") => PrintNotes::AsDisplayed,
                    Some("atEnd") => PrintNotes::AtEnd,
                    _ => PrintNotes::None,
                };
                sheet.print.black_and_white =
                    matches!(e.attr("blackAndWhite").map(str::trim), Some("1" | "true"));
                sheet.print.draft = matches!(e.attr("draft").map(str::trim), Some("1" | "true"));
                sheet.print.errors = match e.attr("errors").map(str::trim) {
                    Some("blank") => PrintErrors::Blank,
                    Some("dash") => PrintErrors::Dash,
                    Some("NA") => PrintErrors::NotAvailable,
                    _ => PrintErrors::Displayed,
                };
                let device = sheet
                    .source_part
                    .as_deref()
                    .and_then(|part| printer_mode(&p, part, e));
                sheet.has_linked_printer = device.is_some();
                sheet.print.paper_source = if uses_printer_defaults(e) {
                    device.as_ref().and_then(|mode| mode.paper_source())
                } else {
                    None
                };
                sheet.print.duplex = if uses_printer_defaults(e) {
                    device.as_ref().and_then(|mode| mode.duplex())
                } else {
                    None
                };
                let (printer_copies, [horizontal, vertical]) =
                    page_setup_defaults(e, device.as_ref());
                sheet.print.copies = e.attr("copies").map_or(printer_copies, |value| {
                    match value.trim().parse::<u16>() {
                        Ok(copies) if (1..=32767).contains(&copies) => copies,
                        _ => {
                            drawing_warnings.push(format!(
                                "{}: 不正な印刷部数を{printer_copies}部として読み込みました",
                                sheet.name
                            ));
                            printer_copies
                        }
                    }
                });
                sheet.print.print_dpi = [("horizontalDpi", horizontal), ("verticalDpi", vertical)]
                    .map(|(attribute, fallback)| match e.attr(attribute) {
                        Some(value) => match value.trim().parse::<u32>() {
                            Ok(0) => None,
                            Ok(dpi) => Some(dpi),
                            Err(_) => {
                                drawing_warnings.push(format!(
                                    "{}: 不正な印刷解像度（{attribute}）を既定値として読み込みました",
                                    sheet.name
                                ));
                                fallback
                            }
                        },
                        None => fallback,
                    });
                sheet.print.landscape = match e.attr("orientation").map(str::trim) {
                    Some("landscape") => true,
                    Some("portrait") => false,
                    _ => default_print_landscape(e, device.as_ref()),
                };
                let paper_size = e.attr("paperSize").map(str::trim);
                let automatic_paper = paper_size.map_or_else(
                    || uses_printer_defaults(e),
                    |size| size.parse::<u32>() == Ok(0),
                );
                sheet.print.paper = crate::paper::name(paper_size.unwrap_or("1"));
                sheet.print.custom_paper = custom_paper(e);
                let explicit_dimensions = sheet.print.custom_paper.is_some();
                let private_stock = paper_size
                    .and_then(|size| size.parse::<u32>().ok())
                    .filter(|&code| code >= 256);
                let device_stock = device.as_ref().and_then(|mode| mode.paper_code());
                let different_private_stock = private_stock
                    .zip(device_stock)
                    .is_some_and(|(sheet, device)| sheet != u32::from(device));
                if sheet.print.custom_paper.is_none()
                    && !different_private_stock
                    && (automatic_paper || crate::paper::dimensions(&sheet.print.paper).is_none())
                {
                    sheet.print.custom_paper = device.as_ref().and_then(|mode| mode.dimensions());
                    if automatic_paper
                        && let Some(code) = device_stock
                        && (crate::paper::dimensions_for_code(u32::from(code)).is_some()
                            || (256..=i16::MAX as u16).contains(&code)
                                && sheet.print.custom_paper.is_some())
                    {
                        sheet.print.paper = crate::paper::name(&code.to_string());
                    }
                }
                if sheet.print.custom_paper.is_none()
                    && private_stock.is_none()
                    && crate::paper::dimensions(&sheet.print.paper).is_none()
                {
                    let resolved = device_stock
                        .filter(|&code| {
                            crate::paper::dimensions_for_code(u32::from(code)).is_some()
                        })
                        .map(|code| crate::paper::name(&code.to_string()));
                    if automatic_paper {
                        sheet.print.paper = resolved.unwrap_or_else(|| "Letter".into());
                    } else if let Some(fallback) = resolved {
                        drawing_warnings.push(format!(
                            "{}: XLSX の用紙サイズ（{}）を特定できないため {fallback} として読み込みました",
                            sheet.name, sheet.print.paper,
                        ));
                        sheet.print.paper = fallback;
                    }
                }
                sheet.print.automatic_paper = automatic_paper && !explicit_dimensions;
                sheet.legacy_printer_paper = sheet
                    .source_part
                    .as_deref()
                    .and_then(|part| printer_settings_bytes(&p, part, e))
                    .and_then(|bytes| {
                        super::xls_print::portable_printer_source(&sheet.print, bytes)
                    });
                if let Some(raw) = e.attr("scale") {
                    match raw.trim().parse::<u16>() {
                        Ok(scale) if scale == 0 || (10..=400).contains(&scale) => {
                            sheet.print.scale = f32::from(scale) / 100.;
                        }
                        _ => {
                            sheet.print.scale = 1.;
                            drawing_warnings.push(format!(
                                "{}: 不正な印刷倍率を100%として読み込みました",
                                sheet.name
                            ));
                        }
                    }
                } else {
                    sheet.print.scale = 1.;
                }
                sheet.print.fit_pages = Some(["fitToWidth", "fitToHeight"].map(|attribute| {
                    let Some(raw) = e.attr(attribute) else {
                        return 1;
                    };
                    raw.trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|pages| *pages <= 32767)
                        .unwrap_or_else(|| {
                            drawing_warnings.push(format!(
                                "{}: 不正な印刷ページ数（{attribute}）を1として読み込みました",
                                sheet.name
                            ));
                            1
                        })
                }));
                sheet.print.over_then_down =
                    e.attr("pageOrder").map(str::trim) == Some("overThenDown");
                // Excel encodes a negative page number as its unsigned 32-bit representation.
                sheet.print.first_page_number = matches!(
                    e.attr("useFirstPageNumber").map(str::trim),
                    Some("1" | "true")
                )
                .then(|| {
                    let Some(raw) = e.attr("firstPageNumber") else {
                        return 1;
                    };
                    let number = raw.trim().parse::<u32>().ok().filter(|&n| {
                        if chart_sheet {
                            n <= 65534
                        } else {
                            (-32767..=32767).contains(&(n as i32))
                        }
                    });
                    number.map(|n| n as i32).unwrap_or_else(|| {
                        drawing_warnings.push(format!(
                            "{}: 不正な開始ページ番号を1として読み込みました",
                            sheet.name
                        ));
                        1
                    })
                });
            } else if !chart_sheet {
                // Match an empty worksheet pageSetup when there is no saved
                // printer relationship from which to resolve the stock.
                sheet.print.paper = "Letter".into();
                sheet.print.automatic_paper = true;
            }
            if chart_sheet && sheet.print.first_page_number.is_none() {
                sheet.print.first_page_number = chart_sheet_page_number(&root);
            }
            if sheet.print.fit_width && sheet.print.fit_pages.is_none() {
                sheet.print.fit_pages = Some([1, 1]);
            }
            if let Some(options) = root.child_ns("printOptions", NS) {
                sheet.print.headings =
                    matches!(options.attr("headings").map(str::trim), Some("1" | "true"));
                sheet.print.center_horizontal = matches!(
                    options.attr("horizontalCentered").map(str::trim),
                    Some("1" | "true")
                );
                sheet.print.center_vertical = matches!(
                    options.attr("verticalCentered").map(str::trim),
                    Some("1" | "true")
                );
            }
            let margin_element = root.child_ns("pageMargins", NS);
            if margin_element.is_some() || !chart_sheet {
                let defaults = if chart_sheet {
                    sheet.print.page_margins()
                } else {
                    WORKSHEET_PRINT_MARGINS
                };
                let mut get = |key, default| {
                    margin_element.and_then(|e| margin_points(e, key)).unwrap_or_else(|| {
                        if margin_element.is_some_and(|e| e.attr(key).is_some()) {
                            drawing_warnings.push(format!(
                                "{}: 不正な印刷余白（{key}）を既定値として読み込みました",
                                sheet.name
                            ));
                        }
                        default
                    })
                };
                let margins = PageMargins {
                    left: get("left", defaults.left),
                    right: get("right", defaults.right),
                    top: get("top", defaults.top),
                    bottom: get("bottom", defaults.bottom),
                    header: get("header", defaults.header),
                    footer: get("footer", defaults.footer),
                };
                sheet.print.margin = margins.left;
                sheet.print.margins = Some(margins);
            }
            if let Some(header) = root.child_ns("headerFooter", NS) {
                read_header_footer(header, &mut sheet.print);
            }
            if let Some(breaks) = root.child_ns("rowBreaks", NS) {
                (sheet.print.row_breaks, sheet.print.partial_row_breaks) =
                    read_manual_breaks(breaks, 16_384);
            }
            if let Some(breaks) = root.child_ns("colBreaks", NS) {
                (sheet.print.column_breaks, sheet.print.partial_column_breaks) =
                    read_manual_breaks(breaks, 1_048_576);
            }
            sheet.charts = super::charts::read(
                &p,
                sheet.source_part.as_deref().unwrap_or(""),
                &root,
                &sheet,
            );
            for chart in &sheet.charts {
                let sources = super::charts::workbook_chart_series_sources(chart, &sheet);
                let supported = |index| sources.get(index).is_some_and(Option::is_some);
                if chart
                    .series
                    .iter()
                    .enumerate()
                    .any(|(index, s)| s.range.is_none() && !supported(index))
                    || chart
                        .pie
                        .doughnut_rings
                        .iter()
                        .enumerate()
                        .any(|(index, ring)| ring.range.is_none() && !supported(index + 1))
                {
                    drawing_warnings.push(format!(
                        "{}: 未対応の系列参照・配置は描画せず元XMLを保持します",
                        chart.title
                    ));
                }
                if chart.series.len() > 64 {
                    drawing_warnings.push(format!("{}: 系列の描画は先頭64個までです", chart.title));
                }
            }
            let (pictures, warnings, count) = super::pictures::read(
                &p,
                sheet.source_part.as_deref().unwrap_or(""),
                &root,
                &sheet,
            );
            sheet.pictures = pictures;
            let (shapes, grouped, shape_warnings) = super::shapes::read(
                &p,
                sheet.source_part.as_deref().unwrap_or(""),
                &root,
                &sheet,
            );
            sheet.shapes = shapes;
            sheet.grouped_shapes = grouped.shapes;
            sheet.grouped_pictures = grouped.pictures;
            sheet.grouped_charts = grouped.charts;
            sheet.source_drawings_supported = sheet.grouped_shapes.is_empty()
                && sheet.grouped_pictures.is_empty()
                && sheet.grouped_charts.is_empty()
                && warnings.is_empty()
                && shape_warnings.is_empty()
                && count as usize
                    == sheet
                        .pictures
                        .iter()
                        .filter(|p| p.source_id.is_some())
                        .count()
                        + sheet.shapes.len()
                        + sheet.charts.iter().filter(|c| c.anchor.is_some()).count();
            drawing_warnings.extend(shape_warnings);
            sheet.source_drawing_count = count;
            drawing_warnings.extend(warnings);
            if chart_sheet {
                sheet.chart_sheet_print = Some(sheet.print.clone());
                sheet.xls_chart_print_size = chart_print_size(&root, NS);
                sheet.chart_print_centering = chart_print_centering(&root, NS);
            }
            dynamic_arrays::restore(&mut sheet, dynamic_anchors);
            sheets.push(sheet);
        }
    }
    if let Some(names) = book.child_ns("definedNames", NS) {
        let mut print_titles = vec![Vec::new(); sheets.len()];
        for name in workbook_name_entries(names) {
            if let Some(i) = name
                .attr("localSheetId")
                .and_then(|s| s.trim().parse::<usize>().ok())
                && let Some(sheet) = sheets.get_mut(i)
            {
                let text = name.text();
                let identifier = name.attr("name").unwrap_or_default();
                if identifier.eq_ignore_ascii_case("_xlnm.Print_Titles") {
                    print_titles[i].push(text);
                    continue;
                }
                if !identifier.eq_ignore_ascii_case("_xlnm.Print_Area") {
                    continue;
                }
                for area in defined_areas(&text) {
                    // Keep unsupported references too, so printing/saving cannot silently
                    // turn a partial selection into the entire sheet or drop one region.
                    let r = area
                        .rsplit_once('!')
                        .map_or(area, |(_, r)| r)
                        .replace('$', "");
                    if !sheet.print.range.is_empty() {
                        sheet.print.range.push(',');
                    }
                    let direct = local_print_reference(area, &sheet.name)
                        .is_some_and(|reference| sheet_print_areas(reference, sheet).is_ok());
                    sheet.print.range.push_str(if direct { &r } else { area });
                }
            }
        }
        for (index, titles) in print_titles.into_iter().enumerate() {
            let sheet = &sheets[index];
            match titles.as_slice() {
                [] => continue,
                [title] => {
                    if let Some((rows, columns, uses_names)) = parse_print_titles_with_values(
                        title,
                        (&sheet.name, Some((sheet, &sheets))),
                        names,
                        index,
                    ) {
                        let sheet = &mut sheets[index];
                        sheet.print.repeat_rows = rows;
                        sheet.print.repeat_columns = columns;
                        sheet.print.print_title_formula = uses_names.then(|| title.clone());
                        continue;
                    }
                }
                _ => {}
            }
            drawing_warnings.push(format!(
                "{}: 未対応の繰り返し見出しを元の定義で保持しました",
                sheet.name
            ));
            sheets[index].print.unsupported_print_titles = titles;
        }
    }
    if sheets.is_empty() {
        return Err("シートがありません".into());
    }
    for sheet in &mut sheets {
        if let Some(original) = &mut sheet.chart_sheet_print {
            *original = sheet.print.clone();
        }
    }
    if !sheets.iter().any(|s| s.visibility.visible()) {
        return Err("表示シートがありません".into());
    }
    let mut d = Document::new(Kind::Spreadsheet);
    d.active_sheet_name = workbook_view(&book, view_id)
        .and_then(|view| view.attr("activeTab"))
        .and_then(|value| value.parse::<usize>().ok())
        .and_then(|index| sheets.get(index))
        .filter(|sheet| sheet.visibility.visible())
        .map(|sheet| sheet.name.clone());
    d.first_sheet_name = workbook_view(&book, view_id)
        .and_then(|view| view.attr("firstSheet"))
        .and_then(|value| value.parse::<usize>().ok())
        .and_then(|index| sheets.get(index))
        .filter(|sheet| sheet.visibility.visible())
        .map(|sheet| sheet.name.clone());
    d.date_system = date_system;
    d.sheet_object_display = match book.child("workbookPr").and_then(|p| p.attr("showObjects")) {
        Some("none") => SheetObjectDisplay::Hidden,
        Some("placeholders") => SheetObjectDisplay::Placeholders,
        _ => SheetObjectDisplay::All,
    };
    d.r1c1_headings = book
        .child("calcPr")
        .is_some_and(|settings| settings.attr("refMode") == Some("R1C1"));
    d.content = Content::Sheets(sheets);
    d.indexed_colors = colors.indexed_palette();
    d.workbook_normal_font = normal_font;
    d.warnings.extend(drawing_warnings);
    d.warnings.push("図形・画像・高度な書式は元パーツを保持しますが、編集画面・印刷への再現は未対応部分があります。".into());
    d.package = Some(p.into());
    Ok(d)
}

#[test]
fn themed_sheet_tab_color_is_displayed_and_preserved_on_save() {
    let doc = Document::new(Kind::Spreadsheet);
    let mut package = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let color = root
        .new_child("tabColor")
        .with("theme", "4")
        .with("tint", "0.4");
    if root.child_ns("sheetPr", NS).is_none() {
        root.children
            .insert(0, Node::Element(root.new_child("sheetPr")));
    }
    root.child_ns_mut("sheetPr", NS)
        .unwrap()
        .children
        .insert(0, Node::Element(color));
    package.put(part, &root);
    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(
        sheets[0].tab_color,
        Some(super::colors::tint([79, 129, 189], 0.4)),
    );
    sheets[0].ensure_cell(1, 1).input = "東京".into();
    let saved = write(&doc).unwrap().get(part).unwrap();
    let color = saved
        .child_ns("sheetPr", NS)
        .unwrap()
        .child_ns("tabColor", NS)
        .unwrap();
    assert_eq!(color.attr("theme"), Some("4"));
    assert_eq!(color.attr("tint"), Some("0.4"));
}
pub(crate) fn defined_areas(value: &str) -> Vec<&str> {
    split_print_areas(value, false)
}

pub(crate) fn print_area_draft_members(value: &str) -> Vec<&str> {
    split_print_areas(value, true)
}

fn split_print_areas(value: &str, allow_japanese_separators: bool) -> Vec<&str> {
    let mut quote = None;
    let mut depth = 0usize;
    let mut start = 0;
    let mut areas = vec![];
    let mut chars = value.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if allow_japanese_separators && c == '＇' {
            if quote == Some(c) {
                if chars.peek().is_some_and(|&(_, next)| next == c) {
                    chars.next();
                } else {
                    quote = None;
                }
                continue;
            }
            if quote.is_none() && matches!(value[start..i].trim(), "" | "=") {
                quote = Some(c);
                continue;
            }
        }
        if !print_quoted(&mut quote, c) {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ',' | '、' | '，' if depth == 0 && (c == ',' || allow_japanese_separators) => {
                    areas.push(value[start..i].trim());
                    start = i + c.len_utf8();
                }
                _ => {}
            }
        }
    }
    areas.push(value[start..].trim());
    areas
}

pub(crate) fn normalize_print_area_draft_qualifier(member: &str, sheet: &str) -> Option<String> {
    let offset = member.rfind(['!', '！'])?;
    let separator = member[offset..].chars().next()?;
    let (prefix, scope) = member[..offset].strip_prefix('=').map_or(
        ("", &member[..offset]),
        |scope| ("=", scope),
    );
    let scope = scope.trim();
    let reference = member[offset + separator.len_utf8()..].trim_start();
    let fullwidth_quoted = scope.strip_prefix('＇').and_then(|s| s.strip_suffix('＇'));
    let candidate = format!("{scope}!{reference}");
    let is_literal = local_print_reference(&candidate, sheet).is_some();
    if is_literal && fullwidth_quoted.is_none() {
        return Some(format!("{prefix}{candidate}"));
    }
    let name = if is_literal {
        sheet.to_owned()
    } else {
        fullwidth_quoted?.replace("＇＇", "＇")
    };
    let name = name.replace('\'', "''");
    Some(format!("{prefix}'{name}'!{reference}"))
}

#[test]
fn print_draft_qualifiers_keep_literal_fullwidth_apostrophes_in_sheet_names() {
    let input = "＇売上,東京＇ ！ Ａ１";
    assert_eq!(print_area_draft_members(input), [input]);
    assert_eq!(
        normalize_print_area_draft_qualifier(input, "＇売上,東京＇").as_deref(),
        Some("'＇売上,東京＇'!Ａ１")
    );
    assert_eq!(
        normalize_print_area_draft_qualifier(input, "売上,東京").as_deref(),
        Some("'売上,東京'!Ａ１")
    );
    let escaped = "＇売＇＇上、東京＇！Ａ１";
    assert_eq!(
        print_area_draft_members(&format!("{escaped}、Ｃ３")),
        [escaped, "Ｃ３"]
    );
    assert_eq!(
        normalize_print_area_draft_qualifier(escaped, "売＇上、東京").as_deref(),
        Some("'売＇上、東京'!Ａ１")
    );
}

fn print_quoted(quote: &mut Option<char>, ch: char) -> bool {
    match *quote {
        Some(open) => {
            if ch == open {
                *quote = None;
            }
            true
        }
        None if matches!(ch, '\'' | '"') => {
            *quote = Some(ch);
            true
        }
        None => false,
    }
}

// Keep worksheet-local print names in place: hidden flags, descriptions,
// comments and extension attributes belong to the definition, not its formula.
type PrintNames = BTreeMap<(bool, usize), std::collections::VecDeque<String>>;

fn update_print_names(names: &mut Element, mut pending: PrintNames, sheet_count: usize) {
    let namespace = names.namespace_uri().map(str::to_owned);
    names.children.retain_mut(|node| {
        let Node::Element(entry) = node else { return true };
        if entry.namespace_uri() != namespace.as_deref() || entry.local() != "definedName" {
            return true;
        }
        let Some(name) = entry.attr("name").filter(|name| is_print_defined_name(name)) else {
            return true;
        };
        let Some(scope) = entry.attr("localSheetId").and_then(|s| s.trim().parse::<usize>().ok())
            .filter(|&i| i < sheet_count) else { return true };
        let key = (name.eq_ignore_ascii_case("_xlnm.Print_Titles"), scope);
        let Some(value) = pending.get_mut(&key).and_then(|queue| queue.pop_front()) else {
            return false;
        };
        if entry.text() != value {
            entry.children = vec![Node::Text(value)];
        }
        true
    });
    for ((titles, scope), formulas) in pending {
        let name = if titles { "_xlnm.Print_Titles" } else { "_xlnm.Print_Area" };
        for formula in formulas {
            names.push(names.value_child("definedName", &formula)
                .with("name", name).with("localSheetId", &scope.to_string()));
        }
    }
}

fn is_print_defined_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("_xlnm.Print_Area") || name.eq_ignore_ascii_case("_xlnm.Print_Titles")
}

pub(crate) fn local_print_reference<'a>(value: &'a str, sheet: &str) -> Option<&'a str> {
    let Some((scope, reference)) = value.rsplit_once('!') else {
        return Some(value);
    };
    let scope = scope
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(scope)
        .replace("''", "'");
    sheet_names_match(&scope, sheet).then_some(reference)
}

pub(super) fn parse_print_titles(
    value: &str,
    sheet: &str,
    names: &Element,
    index: usize,
) -> Option<(String, String, bool)> {
    parse_print_titles_with_values(value, (sheet, None), names, index)
}

type PrintTitleContext<'a> = (&'a str, Option<(&'a Sheet, &'a [Sheet])>);
const FULL_SHEET_PRINT_GRID: PrintArea = (1, 1, 1_048_576, 16_384);

pub(super) fn parse_print_titles_with_values(
    value: &str,
    context: PrintTitleContext<'_>,
    names: &Element,
    index: usize,
) -> Option<(String, String, bool)> {
    let (sheet, _) = context;
    let (mut rows, mut columns) = (Vec::new(), Vec::new());
    let mut definitions = None;
    for area in defined_areas(value) {
        let reference =
            local_print_reference(area, sheet).map(|reference| reference.replace('$', ""));
        if let Some(range) = reference.as_deref().and_then(repeat_range) {
            rows.push(range);
        } else if let Some(range) = reference.as_deref().and_then(repeat_columns) {
            columns.push(range);
        } else {
            let definitions =
                definitions.get_or_insert_with(|| print_name_definitions(names, index));
            let mut regions = ResolvedPrintRegions::default();
            expand_print_regions(area, context, None, definitions, 0, &mut regions).ok()?;
            for region in regions.areas {
                let region = match region {
                    PrintRegion::Cells(cells) => rectangular_print_title(cells)?,
                    region => region,
                };
                match region {
                    PrintRegion::Rows(first, last) => rows.push((first, last)),
                    PrintRegion::Columns(first, last) => columns.push((first, last)),
                    PrintRegion::Cells(_) => return None,
                }
            }
        }
    }
    let rows = merge_title_ranges(rows);
    let columns = merge_title_ranges(columns);
    (rows.len() <= 128 && columns.len() <= 128).then(|| {
        (
            print_title_text(rows, false),
            print_title_text(columns, true),
            definitions.is_some(),
        )
    })
}

pub(crate) fn worksheet_print_settings<'a>(
    sheet: &'a Sheet,
    sheets: &[Sheet],
    package: Option<&Package>,
    pivot_edits: &BTreeMap<String, String>,
) -> Result<std::borrow::Cow<'a, PrintSettings>> {
    let settings = match print_title_settings(sheet, sheets, package) {
        Ok(settings) => settings,
        Err(error) if error == UNRESOLVED_PRINT_TITLES => {
            // A pivot-specific print area can replace the worksheet titles.
            let mut settings = sheet.print.clone();
            if settings.unsupported_print_titles.is_empty() {
                settings
                    .unsupported_print_titles
                    .extend(settings.print_title_formula.iter().cloned());
            }
            std::borrow::Cow::Owned(settings)
        }
        Err(error) => return Err(error),
    };
    worksheet_page_break_settings(settings, sheet, package, pivot_edits)
}

pub(crate) fn worksheet_page_break_settings<'a>(
    mut settings: std::borrow::Cow<'a, PrintSettings>,
    sheet: &Sheet,
    package: Option<&Package>,
    pivot_edits: &BTreeMap<String, String>,
) -> Result<std::borrow::Cow<'a, PrintSettings>> {
    if settings.fit_width {
        return Ok(settings);
    }
    let source = package
        .zip(sheet.source_part.as_deref())
        .and_then(|(package, part)| package.parts.get(part));
    // Avoid constructing a second worksheet DOM for a sheet without break
    // groups. The literal tag names are present even when XML prefixes differ.
    let root = source
        .filter(|bytes| bytes.windows(b"Breaks".len()).any(|name| name == b"Breaks"))
        .map(|bytes| super::xml::parse(bytes))
        .transpose()?;
    for (name, limit) in [("rowBreaks", 16_384), ("colBreaks", 1_048_576)] {
        let overlay = sheet.page_break_xml.get(name);
        let restored = overlay
            .and_then(Option::as_deref)
            .map(|bytes| parse_page_break_group(bytes, name))
            .transpose()?;
        let group = match overlay {
            Some(_) => restored.as_ref(),
            None => root.as_ref().and_then(|root| root.child_ns(name, NS)),
        };
        let mut spans = group
            .into_iter()
            .flat_map(Element::elements)
            .filter_map(|element| {
                if !pivot_created_break(element) || manual_break_id(element, Some(NS)).is_some() {
                    return None;
                }
                page_break_span(element, Some(NS), limit)
            })
            .collect::<Vec<_>>();
        if name == "rowBreaks"
            && let Some(package) = package
        {
            spans.extend(
                super::pivot_cache::print_item_page_breaks(package, pivot_edits, sheet)
                    .into_iter()
                    .map(|b| (b.position, b.first - 1, b.last - 1)),
            );
        }
        if spans.is_empty() {
            continue;
        }
        let settings = settings.to_mut();
        let (whole, partial) = if name == "rowBreaks" {
            (&mut settings.row_breaks, &mut settings.partial_row_breaks)
        } else {
            (
                &mut settings.column_breaks,
                &mut settings.partial_column_breaks,
            )
        };
        let spans = merged_break_spans(break_spans(whole, partial, limit).into_iter().chain(spans));
        whole.clear();
        partial.clear();
        for (position, first, last) in spans {
            if first == 0 && last == limit - 1 {
                whole.push(position);
            } else {
                partial.push(PartialPageBreak {
                    position,
                    first: first + 1,
                    last: last + 1,
                });
            }
        }
    }
    Ok(settings)
}

pub(crate) const UNRESOLVED_PRINT_TITLES: &str = "繰り返し見出しの行または列を解決できません";

pub(crate) fn print_title_settings<'a>(
    sheet: &'a Sheet,
    sheets: &[Sheet],
    package: Option<&Package>,
) -> Result<std::borrow::Cow<'a, PrintSettings>> {
    use std::borrow::Cow;
    let settings = &sheet.print;
    let formula = match settings.unsupported_print_titles.as_slice() {
        [] => {
            let Some(formula) = settings.print_title_formula.as_deref() else {
                return Ok(Cow::Borrowed(settings));
            };
            formula
        }
        [formula] => formula,
        _ => return Err(UNRESOLVED_PRINT_TITLES.into()),
    };
    let index = sheets
        .iter()
        .position(|candidate| candidate.name == sheet.name)
        .unwrap_or(0);
    let workbook = package
        .map(|package| package.get("xl/workbook.xml"))
        .transpose()?;
    let empty = Element::new("definedNames");
    let names = workbook
        .as_ref()
        .and_then(|book| book.child_ns("definedNames", NS))
        .unwrap_or(&empty);
    let (rows, columns, _) =
        parse_print_titles_with_values(formula, (&sheet.name, Some((sheet, sheets))), names, index)
            .ok_or(UNRESOLVED_PRINT_TITLES)?;
    if settings.unsupported_print_titles.is_empty()
        && settings.repeat_rows == rows
        && settings.repeat_columns == columns
    {
        return Ok(Cow::Borrowed(settings));
    }
    let mut settings = settings.clone();
    settings.repeat_rows = rows;
    settings.repeat_columns = columns;
    settings.print_title_formula = Some(formula.to_owned());
    settings.unsupported_print_titles.clear();
    Ok(Cow::Owned(settings))
}

pub(crate) fn replace_print_title_axis(
    sheet: &Sheet,
    sheets: &[Sheet],
    index: usize,
    package: Option<&Package>,
    column: bool,
    replacement: &str,
) -> Result<Option<String>> {
    let print = &sheet.print;
    let formula = print.print_title_formula.as_deref().or({
        if let [formula] = print.unsupported_print_titles.as_slice() {
            Some(formula.as_str())
        } else {
            None
        }
    });
    let Some(formula) = formula else {
        return Ok(None);
    };
    let workbook = package
        .map(|package| package.get("xl/workbook.xml"))
        .transpose()?;
    let empty = Element::new("definedNames");
    let names = workbook
        .as_ref()
        .and_then(|book| book.child_ns("definedNames", NS))
        .unwrap_or(&empty);
    let definitions = print_name_definitions(names, index);
    let mut other_axis = Vec::new();
    retain_print_title_axis(
        formula,
        (&sheet.name, Some((sheet, sheets))),
        names,
        &definitions,
        (index, !column, 0),
        &mut other_axis,
    )?;
    if other_axis.is_empty() {
        return Ok(None);
    }
    let ranges = print_title_ranges(replacement, column).ok_or("繰り返し見出しの範囲が不正です")?;
    let quoted = sheet.name.replace('\'', "''");
    other_axis.extend(ranges.into_iter().map(|(first, last)| {
        let region = if column {
            PrintRegion::Columns(first, last)
        } else {
            PrintRegion::Rows(first, last)
        };
        format!("'{quoted}'!{}", region.reference(true))
    }));
    Ok(Some(other_axis.join(",")))
}

pub(crate) fn valid_static_print_title_bands<'a>(
    formulas: impl Iterator<Item = &'a str>,
    sheet: &str,
    (row_limit, column_limit): (u32, u32),
) -> (String, String) {
    let mut rows = Vec::new();
    let mut columns = Vec::new();
    for region in formulas
        .flat_map(|formula| defined_areas(formula.strip_prefix('=').unwrap_or(formula)))
        .filter_map(|member| local_print_reference(member, sheet))
        .filter_map(PrintRegion::whole_dimension_range)
    {
        match region {
            PrintRegion::Rows(first, last) if last <= row_limit => rows.push((first, last)),
            PrintRegion::Columns(first, last) if last <= column_limit => {
                columns.push((first, last))
            }
            _ => {}
        }
    }
    (
        print_title_text(merge_title_ranges(rows), false),
        print_title_text(merge_title_ranges(columns), true),
    )
}

fn retain_print_title_axis(
    formula: &str,
    context: PrintTitleContext<'_>,
    names: &Element,
    definitions: &BTreeMap<(String, bool), Option<&Element>>,
    (index, column, depth): (usize, bool, usize),
    retained: &mut Vec<String>,
) -> Result<()> {
    if depth >= 32 {
        return Err("繰り返し見出しの参照が深すぎます".into());
    }
    let formula = formula.trim();
    for member in defined_areas(formula.strip_prefix('=').unwrap_or(formula)) {
        let (rows, columns, _) = parse_print_titles_with_values(member, context, names, index)
            .ok_or("繰り返し見出しの式を分けられません")?;
        let (keep, remove) = if column {
            (columns, rows)
        } else {
            (rows, columns)
        };
        if keep.is_empty() {
            continue;
        }
        if remove.is_empty() {
            retained.push(member.to_owned());
            continue;
        }
        let name = print_name_reference(member, context.0)
            .and_then(|reference| print_name_definition(definitions, reference))
            .ok_or("繰り返し見出しの名前定義を分けられません")?;
        retain_print_title_axis(
            &name.text(),
            context,
            names,
            definitions,
            (index, column, depth + 1),
            retained,
        )?;
    }
    Ok(())
}

pub(crate) fn move_print_titles(
    value: &str,
    sheet: &str,
    deleting: bool,
    move_region: impl Fn(PrintRegion) -> Option<PrintRegion>,
) -> Option<String> {
    let sheet_prefix = sheet.replace('\'', "''");
    let mut titles = Vec::new();
    let value = value.trim();
    let move_operand = |region| {
        let normalized = match region {
            PrintRegion::Cells(FULL_SHEET_PRINT_GRID) => return Some(region),
            PrintRegion::Cells(cells) => rectangular_print_title(cells).unwrap_or(region),
            _ => region,
        };
        move_region(normalized).map(|moved| if moved == normalized { region } else { moved })
    };
    let fixed_formula_region = |area: &str| {
        if let Some(arguments) = print_function_arguments(area, "OFFSET") {
            offset_print_title(sheet, &arguments)
        } else {
            let (start, arguments) = index_title_arguments(area)?;
            index_print_title((sheet, None), start, &arguments, &BTreeMap::new(), 0)
        }
    };
    for area in defined_areas(value.strip_prefix('=').unwrap_or(value)) {
        if let Some(region) = fixed_formula_region(area) {
            if let Some(expected) = move_region(region) {
                // Preserve a relocated formula only if it still selects the edited title.
                let formula = move_print_range_member(sheet, area, false, move_operand)
                    .ok()
                    .flatten()
                    .filter(|moved| fixed_formula_region(moved) == Some(expected));
                titles.push(
                    formula.unwrap_or_else(|| {
                        format!("'{sheet_prefix}'!{}", expected.reference(true))
                    }),
                );
            }
            continue;
        }
        if print_function_arguments(area, "OFFSET").is_some()
            || index_title_arguments(area).is_some()
        {
            match move_print_range_member(sheet, area, deleting, move_operand) {
                Ok(Some(moved)) => {
                    titles.push(moved);
                    continue;
                }
                Ok(None) if deleting => continue,
                _ => {}
            }
        }
        let region = local_print_reference(area, sheet).and_then(|reference| {
            let plain = reference.replace('$', "");
            if let Some((first, last)) = repeat_range(&plain) {
                return Some(PrintRegion::Rows(first, last));
            }
            if let Some((first, last)) = repeat_columns(&plain) {
                return Some(PrintRegion::Columns(first, last));
            }
            rectangular_print_title(range(reference)?)
        });
        match region {
            None => titles.push(area.to_owned()),
            Some(region) => match move_region(region) {
                Some(moved) if moved == region => titles.push(area.to_owned()),
                Some(moved) => titles.push(format!("'{sheet_prefix}'!{}", moved.reference(true))),
                None => {}
            },
        }
    }
    (!titles.is_empty()).then(|| titles.join(","))
}

pub(crate) fn has_cell_annotations(
    package: &Package,
    sheet: &Sheet,
    area: PrintArea,
) -> Result<bool> {
    has_cell_annotations_matching(package, sheet, |other| annotation_ranges_overlap(area, other))
}

pub(crate) fn has_cell_notes(package: &Package, sheet: &Sheet, area: PrintArea) -> Result<bool> {
    has_cell_notes_matching(package, sheet, |other| annotation_ranges_overlap(area, other))
}

pub(crate) fn has_cell_annotations_matching(
    package: &Package,
    sheet: &Sheet,
    intersects: impl Fn(PrintArea) -> bool,
) -> Result<bool> {
    Ok(has_cell_hyperlinks_matching(package, sheet, &intersects)?
        || has_cell_notes_matching(package, sheet, intersects)?)
}

fn annotation_ranges_overlap(area: PrintArea, (top, left, bottom, right): PrintArea) -> bool {
    top <= area.2 && area.0 <= bottom && left <= area.3 && area.1 <= right
}

fn has_cell_notes_matching(
    package: &Package,
    sheet: &Sheet,
    intersects: impl Fn(PrintArea) -> bool,
) -> Result<bool> {
    let Some(part) = sheet.source_part.as_deref() else {
        return Ok(false);
    };
    let intersects = |reference: &str| crate::model::range(reference).is_some_and(&intersects);
    let relationships = super::charts::relpath(part);
    if package.parts.contains_key(&relationships) {
        let links = package.get(&relationships)?;
        for link in links.elements().filter(|link| {
            link.local() == "Relationship"
                && link
                    .attr("Type")
                    .is_some_and(|kind| kind.ends_with("/threadedComment"))
                && matches!(link.attr("TargetMode"), None | Some("Internal"))
        }) {
            let target = resolve_part(
                part,
                link.attr("Target").ok_or("コメントの参照先がありません")?,
            )?;
            let comments = note_xml(package, sheet, &target)?;
            if comments.elements().any(|comment| {
                comment.local() == "threadedComment" && comment.attr("ref").is_some_and(intersects)
            }) {
                return Ok(true);
            }
        }
    }
    let Some(path) = note_part(package, part)? else {
        return Ok(false);
    };
    let comments = note_xml(package, sheet, &path)?;
    Ok(comments.child_ns("commentList", NS).is_some_and(|list| {
        list.elements()
            .any(|note| note.attr("ref").is_some_and(intersects))
    }))
}

fn has_cell_hyperlinks_matching(
    package: &Package,
    sheet: &Sheet,
    intersects: impl Fn(PrintArea) -> bool,
) -> Result<bool> {
    let Some(part) = sheet.source_part.as_deref() else {
        return Ok(false);
    };
    let root = package.get(part)?;
    Ok(root.child_ns("hyperlinks", NS).is_some_and(|links| {
        links.elements().any(|link| {
            link.attr("ref")
                .and_then(crate::model::range)
                .is_some_and(&intersects)
        })
    }))
}

fn note_part(package: &Package, sheet_part: &str) -> Result<Option<String>> {
    annotation_part(package, sheet_part, |kind| kind.ends_with("/comments"))
}

fn annotation_part(
    package: &Package,
    source: &str,
    is_kind: impl Fn(&str) -> bool,
) -> Result<Option<String>> {
    let rels = super::charts::relpath(source);
    if !package.parts.contains_key(&rels) {
        return Ok(None);
    }
    let relationships = package.get(&rels)?;
    let mut matches = relationships
        .elements()
        .filter(|e| e.local() == "Relationship" && e.attr("Type").is_some_and(&is_kind));
    let Some(relation) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() || relation.attr("TargetMode") == Some("External") {
        return Err("セルの注釈パーツ参照が不正です".into());
    }
    resolve_part(
        source,
        relation
            .attr("Target")
            .ok_or("注釈パーツの参照先がありません")?,
    )
    .map(Some)
}

const THREADED_NS: &str = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";
const THREAD_REL: &str =
    "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment";
const PERSON_REL: &str = "http://schemas.microsoft.com/office/2017/10/relationships/person";

fn printable_threads(
    package: &Package,
    threads: &Element,
    placeholders: &mut BTreeMap<String, Vec<(u32, u32)>>,
    relocated: Option<&std::collections::BTreeSet<String>>,
    size: f32,
    include: &impl Fn(u32, u32) -> bool,
) -> Result<BTreeMap<(u32, u32), PrintNoteText>> {
    if threads.namespace_uri() != Some(THREADED_NS) || threads.local() != "ThreadedComments" {
        return Err("スレッド型コメントのパーツが不正です".into());
    }
    let mut authors = BTreeMap::new();
    if let Some(path) = annotation_part(package, "xl/workbook.xml", |kind| kind == PERSON_REL)? {
        let people = package.get(&path)?;
        for person in people
            .elements()
            .filter(|node| node.namespace_uri() == Some(THREADED_NS) && node.local() == "person")
        {
            if let (Some(id), Some(name)) = (person.attr("id"), person.attr("displayName")) {
                authors.insert(id.to_ascii_lowercase(), decode_note_string(name));
            }
        }
    }
    let style = Style {
        size,
        color: [0; 3],
        ..Style::default()
    };
    let elements = || {
        threads.elements().filter(|node| {
            node.namespace_uri() == Some(THREADED_NS) && node.local() == "threadedComment"
        })
    };
    let mut roots = Vec::new();
    let mut notes = BTreeMap::<_, PrintNoteText>::new();
    let mut append = |cell: (u32, u32), node: &Element| -> Result<()> {
        let text = node
            .child_ns("text", THREADED_NS)
            .map(|text| decode_note_string(&text.text()))
            .unwrap_or_default();
        let author = node
            .attr("personId")
            .and_then(|id| authors.get(&id.to_ascii_lowercase()))
            .filter(|name| !name.is_empty());
        let body = notes.entry(cell).or_default();
        if body.text.len() + text.len() + author.map_or(0, String::len) + 2 > 131_072 {
            return Err("印刷するセルのコメントが長すぎます".into());
        }
        if !body.text.is_empty() {
            body.push("\n", style.clone(), 0.);
        }
        if let Some(author) = author {
            body.push_author(author, &style);
        }
        body.push(&text, style.clone(), 0.);
        Ok(())
    };
    for node in elements().filter(|node| node.attr("parentId").is_none()) {
        let id = node
            .attr("id")
            .ok_or("コメントのIDがありません")?
            .to_ascii_lowercase();
        let mut cells = if let Some(cells) = placeholders.remove(&id) {
            cells
        } else if relocated.is_some_and(|ids| !ids.contains(&id)) {
            vec![
                node.attr("ref")
                    .and_then(parse_address)
                    .ok_or("コメントのセル番地が不正です")?,
            ]
        } else {
            continue;
        };
        cells.retain(|&(row, col)| include(row, col));
        for &cell in &cells {
            append(cell, node)?;
        }
        if !cells.is_empty() {
            roots.push((id, cells));
        }
    }
    let mut replies = BTreeMap::<String, Vec<&Element>>::new();
    for node in elements() {
        if let Some(parent) = node.attr("parentId") {
            replies
                .entry(parent.to_ascii_lowercase())
                .or_default()
                .push(node);
        }
    }
    for (id, cells) in roots {
        let mut pending = replies.remove(&id).unwrap_or_default();
        pending.reverse();
        while let Some(node) = pending.pop() {
            for &cell in &cells {
                append(cell, node)?;
            }
            if let Some(children) = node
                .attr("id")
                .and_then(|id| replies.remove(&id.to_ascii_lowercase()))
            {
                // Removing each group bounds traversal even for cyclic input.
                pending.extend(children.into_iter().rev());
            }
        }
    }
    Ok(notes)
}

fn legacy_note_authors(root: Option<&Element>) -> Vec<String> {
    root.and_then(|root| root.child_ns("authors", NS))
        .into_iter()
        .flat_map(Element::elements)
        .filter(|node| node.namespace_uri() == Some(NS) && node.local() == "author")
        .map(|node| decode_note_string(&node.text()))
        .collect()
}

fn legacy_note_elements(root: Option<&Element>) -> impl Iterator<Item = &Element> {
    root.and_then(|root| root.child_ns("commentList", NS))
        .into_iter()
        .flat_map(Element::elements)
        .filter(|node| node.namespace_uri() == Some(NS) && node.local() == "comment")
}

fn thread_placeholder_id(author: &str) -> Option<String> {
    let id = author.strip_prefix("tc=")?;
    let guid = id.strip_prefix('{')?.strip_suffix('}')?;
    (guid.len() == 36).then(|| id.to_ascii_lowercase())
}

fn note_author<'a>(comment: &Element, authors: &'a [String]) -> Option<&'a str> {
    let index = comment.attr("authorId")?.trim().parse::<u32>().ok()? as usize;
    authors
        .get(index)
        .map(String::as_str)
        .filter(|name| !name.is_empty())
}

#[test]
fn xlsx_printed_notes_keep_authors_with_padded_indices() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.print_notes = PrintNotes::AtEnd;
    sheet.legacy_notes.insert(
        "B2".into(),
        LegacyCellNote {
            author: "作成者".into(),
            text: "確認事項".into(),
            visible: false,
            anchor: None,
            runs: Vec::new(),
            appearance: Default::default(),
            skip_print: false,
            alignment: Default::default(),
        },
    );
    let mut package = write(&doc).unwrap();
    let part = "xl/wxele-comments1.xml";
    let mut comments = package.get(part).unwrap();
    comments
        .child_mut("commentList")
        .unwrap()
        .child_mut("comment")
        .unwrap()
        .set("authorId", " 0 ");
    package.put(part, &comments);
    let doc = read(package).unwrap();
    let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
    let printed_text: String = pages
        .last()
        .unwrap()
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(printed_text, "B2作成者確認事項");
}

fn relocated_threads(
    package: &Package,
    sheets: &[Sheet],
    source: &str,
    threads: &Element,
    placeholders: &BTreeMap<String, Vec<(u32, u32)>>,
) -> Result<std::collections::BTreeSet<String>> {
    let mut possible: std::collections::BTreeSet<_> = threads
        .elements()
        .filter(|node| {
            node.namespace_uri() == Some(THREADED_NS)
                && node.local() == "threadedComment"
                && node.attr("parentId").is_none()
        })
        .filter_map(|node| node.attr("id"))
        .map(str::to_ascii_lowercase)
        .filter(|id| !placeholders.contains_key(id))
        .collect();
    let mut relocated = std::collections::BTreeSet::new();
    for sheet in sheets {
        if possible.is_empty() {
            break;
        }
        if let Some(part) = sheet.source_part.as_deref().filter(|&part| part != source)
            && let Some(path) = note_part(package, part)?
        {
            let root = note_xml(package, sheet, &path)?;
            let authors = legacy_note_authors(Some(&root));
            for comment in legacy_note_elements(Some(&root)) {
                if comment.attr("ref").and_then(parse_address).is_some()
                    && let Some(id) = note_author(comment, &authors).and_then(thread_placeholder_id)
                    && possible.remove(&id)
                {
                    relocated.insert(id);
                }
            }
        }
    }
    Ok(relocated)
}

fn note_xml(package: &Package, sheet: &Sheet, path: &str) -> Result<Element> {
    if let Some(xml) = sheet.note_part_edits.get(path) {
        super::xml::parse(xml.as_bytes())
    } else {
        package.get(path)
    }
}

fn note_drawing_part(package: &Package, part: &str) -> Result<Option<String>> {
    let worksheet = package.get(part)?;
    if let Some(id) = worksheet
        .child_ns("legacyDrawing", NS)
        .and_then(|e| e.attr("r:id"))
    {
        let rels = package.get(&super::charts::relpath(part))?;
        let target = rels
            .elements()
            .find(|rel| {
                rel.attr("Id") == Some(id)
                    && rel.attr("TargetMode") != Some("External")
                    && rel
                        .attr("Type")
                        .is_some_and(|kind| kind.ends_with("/vmlDrawing"))
            })
            .and_then(|rel| rel.attr("Target"))
            .ok_or("注釈の図形パーツ参照が不正です")?;
        return resolve_part(part, target).map(Some);
    }
    Ok(None)
}

pub(crate) fn remap_sheet_notes(
    package: &Package,
    sheet: &mut Sheet,
    sheets: &[Sheet],
    map: impl Fn(u32, u32) -> Result<Option<(u32, u32)>>,
) -> Result<()> {
    let Some(part) = sheet.source_part.as_deref() else {
        return Ok(());
    };
    let threaded_edit = remap_threaded_notes(package, sheet, sheets, part, &map)?;
    if let Some((path, xml)) = threaded_edit {
        sheet.note_part_edits.insert(path, xml);
    }
    let Some(path) = note_part(package, part)? else {
        return Ok(());
    };
    let mut comments = note_xml(package, sheet, &path)?;
    if comments.namespace_uri() != Some(NS) || comments.local() != "comments" {
        return Err("セルの注釈パーツが不正です".into());
    }
    let mut locations = BTreeMap::new();
    if let Some(list) = comments.child_ns_mut("commentList", NS) {
        let mut children = Vec::new();
        for mut node in std::mem::take(&mut list.children) {
            if let Node::Element(note) = &mut node
                && note.namespace_uri() == Some(NS)
                && note.local() == "comment"
            {
                let (row, col) = note
                    .attr("ref")
                    .and_then(parse_address)
                    .ok_or("注釈のセル番地が不正です")?;
                let location = map(row, col)?;
                locations.insert((row, col), location);
                let Some((r, c)) = location else { continue };
                if (r, c) != (row, col) {
                    note.set("ref", &address(r, c));
                }
            }
            children.push(node);
        }
        list.children = children;
    }
    if locations.iter().all(|(&old, &new)| new == Some(old)) {
        return Ok(());
    }
    if let Some(drawing_path) = note_drawing_part(package, part)? {
        let mut drawing = note_xml(package, sheet, &drawing_path)?;
        remap_note_shapes(&mut drawing, &locations)?;
        sheet.note_part_edits.insert(
            drawing_path,
            String::from_utf8(drawing.bytes()).expect("XML is UTF-8"),
        );
    }
    sheet.note_part_edits.insert(
        path,
        String::from_utf8(comments.bytes()).expect("XML is UTF-8"),
    );
    Ok(())
}

type NoteLocations = BTreeMap<(u32, u32), Option<(u32, u32)>>;

fn thread_placeholder_ids(package: &Package, sheet: &Sheet) -> Result<BTreeSet<String>> {
    Ok(thread_placeholder_cells(package, sheet)?
        .into_keys()
        .collect())
}

fn thread_placeholder_cells(
    package: &Package,
    sheet: &Sheet,
) -> Result<BTreeMap<String, (u32, u32)>> {
    let Some(part) = sheet.source_part.as_deref() else {
        return Ok(BTreeMap::new());
    };
    let Some(path) = note_part(package, part)? else {
        return Ok(BTreeMap::new());
    };
    let root = note_xml(package, sheet, &path)?;
    let authors = legacy_note_authors(Some(&root));
    Ok(legacy_note_elements(Some(&root))
        .filter_map(|comment| {
            let cell = comment.attr("ref").and_then(parse_address)?;
            let id = note_author(comment, &authors).and_then(thread_placeholder_id)?;
            Some((id, cell))
        })
        .collect())
}

pub(crate) fn transfer_surviving_threads(
    package: &mut Package,
    sheets: &[Sheet],
    removed: &Sheet,
) -> Result<()> {
    let Some(part) = removed.source_part.as_deref() else {
        return Ok(());
    };
    let Some(path) = annotation_part(package, part, |kind| kind == THREAD_REL)? else {
        return Ok(());
    };
    let source = note_xml(package, removed, &path)?;
    if source.namespace_uri() != Some(THREADED_NS) || source.local() != "ThreadedComments" {
        return Err("スレッド型コメントのパーツが不正です".into());
    }
    let mut destinations = BTreeMap::new();
    for sheet in sheets {
        if let Some(part) = sheet.source_part.as_deref() {
            for (id, cell) in thread_placeholder_cells(package, sheet)? {
                destinations.entry(id).or_insert((part, cell));
            }
        }
    }
    let mut replies = thread_reply_indices(&source);
    let mut transfers = BTreeMap::<&str, Vec<Element>>::new();
    for (index, root) in source.children.iter().enumerate() {
        let Node::Element(root) = root else { continue };
        if !is_thread_comment(root) || root.attr("parentId").is_some() {
            continue;
        }
        let Some(&(target, (row, col))) = root
            .attr("id")
            .and_then(|id| destinations.get(&id.to_ascii_lowercase()))
        else {
            continue;
        };
        let reference = address(row, col);
        let mut pending = vec![index];
        let destination = transfers.entry(target).or_default();
        while let Some(index) = pending.pop() {
            let Node::Element(comment) = &source.children[index] else {
                unreachable!()
            };
            if let Some(children) = comment
                .attr("id")
                .and_then(|id| replies.remove(&id.to_ascii_lowercase()))
            {
                pending.extend(children.into_iter().rev());
            }
            let mut comment = comment.clone();
            if comment.attr("ref").is_some() || comment.attr("parentId").is_none() {
                comment.set("ref", &reference);
            }
            destination.push(comment);
        }
    }
    for (target, comments) in transfers {
        let (path, mut threads) = match annotation_part(package, target, |kind| kind == THREAD_REL)?
        {
            Some(path) => {
                let threads = package.get(&path)?;
                if threads.namespace_uri() != Some(THREADED_NS)
                    || threads.local() != "ThreadedComments"
                {
                    return Err("スレッド型コメントのパーツが不正です".into());
                }
                (path, threads)
            }
            None => {
                let path = (1..)
                    .map(|index| format!("xl/threadedComments/wxeleThread{index}.xml"))
                    .find(|path| !package.parts.contains_key(path))
                    .unwrap();
                super::xlsx_header_images::add_relationship_with_type(
                    package, target, &path, THREAD_REL,
                )?;
                add_type(
                    package,
                    &path,
                    "application/vnd.ms-excel.threadedcomments+xml",
                )?;
                let mut root = Element::new("ThreadedComments").with("xmlns", THREADED_NS);
                root.resolve_created_namespaces();
                (path, root)
            }
        };
        let mut ids: BTreeSet<_> = threads
            .elements()
            .filter(|node| is_thread_comment(node))
            .filter_map(|node| node.attr("id").map(str::to_ascii_lowercase))
            .collect();
        let before_extensions = threads
            .children
            .iter()
            .position(|node| {
                matches!(node, Node::Element(element) if element.local() == "extLst"
                && element.namespace_uri() == Some(THREADED_NS))
            })
            .unwrap_or(threads.children.len());
        for comment in &comments {
            if comment
                .attr("id")
                .is_some_and(|id| !ids.insert(id.to_ascii_lowercase()))
            {
                return Err("移動するスレッド型コメントのIDが重複しています".into());
            }
        }
        threads.children.splice(
            before_extensions..before_extensions,
            comments.into_iter().map(Node::Element),
        );
        package.put(&path, &threads);
    }
    Ok(())
}

pub(crate) fn remove_unreferenced_moved_threads(
    package: &Package,
    sheets: &mut [Sheet],
    original: &Sheet,
) -> Result<()> {
    let mut removed = thread_placeholder_ids(package, original)?;
    for sheet in sheets.iter() {
        if removed.is_empty() {
            return Ok(());
        }
        for id in thread_placeholder_ids(package, sheet)? {
            removed.remove(&id);
        }
    }
    if removed.is_empty() {
        return Ok(());
    }
    for sheet in sheets.iter_mut() {
        // The original sheet's own threads are handled by the caller.
        if sheet.source_part == original.source_part {
            continue;
        }
        let Some(part) = sheet.source_part.as_deref() else {
            continue;
        };
        let Some(path) = annotation_part(package, part, |kind| kind == THREAD_REL)? else {
            continue;
        };
        let mut threads = note_xml(package, sheet, &path)?;
        if threads.namespace_uri() != Some(THREADED_NS) || threads.local() != "ThreadedComments" {
            return Err("スレッド型コメントのパーツが不正です".into());
        }
        let edits: Vec<_> = threads
            .children
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let Node::Element(comment) = node else {
                    return None;
                };
                (comment.local() == "threadedComment"
                    && comment.namespace_uri() == Some(THREADED_NS)
                    && comment.attr("parentId").is_none()
                    && comment
                        .attr("id")
                        .is_some_and(|id| removed.contains(&id.to_ascii_lowercase())))
                .then_some((index, None))
            })
            .collect();
        if !edits.is_empty() {
            apply_thread_edits(&mut threads, edits);
            sheet.note_part_edits.insert(
                path,
                String::from_utf8(threads.bytes()).expect("XML is UTF-8"),
            );
        }
    }
    Ok(())
}

pub(crate) fn write_note_part_edits(package: &mut Package, sheets: &[Sheet]) -> Result<()> {
    let mut note_parts = BTreeSet::new();
    for (part, xml) in sheets.iter().flat_map(|sheet| &sheet.note_part_edits) {
        if !package.parts.contains_key(part) || !note_parts.insert(part) {
            return Err("更新する注釈の元パーツがないか、参照が重複しています".into());
        }
        package.parts.insert(part.clone(), xml.as_bytes().to_vec());
    }
    Ok(())
}

fn remap_threaded_notes(
    package: &Package,
    sheet: &Sheet,
    sheets: &[Sheet],
    part: &str,
    map: &impl Fn(u32, u32) -> Result<Option<(u32, u32)>>,
) -> Result<Option<(String, String)>> {
    let Some(path) = annotation_part(package, part, |kind| kind == THREAD_REL)? else {
        return Ok(None);
    };
    let mut threads = note_xml(package, sheet, &path)?;
    if threads.namespace_uri() != Some(THREADED_NS) || threads.local() != "ThreadedComments" {
        return Err("スレッド型コメントのパーツが不正です".into());
    }
    let comments = note_part(package, part)?
        .map(|path| note_xml(package, sheet, &path))
        .transpose()?;
    let authors = legacy_note_authors(comments.as_ref());
    let mut local = BTreeMap::<String, Vec<(u32, u32)>>::new();
    for comment in legacy_note_elements(comments.as_ref()) {
        if let Some(id) = note_author(comment, &authors).and_then(thread_placeholder_id)
            && let Some(cell) = comment.attr("ref").and_then(parse_address)
        {
            local.entry(id).or_default().push(cell);
        }
    }
    let remote = relocated_threads(package, sheets, part, &threads, &BTreeMap::new())?;
    let mut edits = Vec::new();
    for (index, node) in threads.children.iter().enumerate() {
        let Node::Element(comment) = node else {
            continue;
        };
        if comment.local() != "threadedComment" || comment.namespace_uri() != Some(THREADED_NS) {
            continue;
        }
        if comment.attr("parentId").is_some() {
            continue;
        }
        let id = comment
            .attr("id")
            .ok_or("コメントのIDがありません")?
            .to_ascii_lowercase();
        let is_remote = remote.contains(&id);
        let destination = if let Some(cells) = local.get(&id) {
            let mapped = cells
                .iter()
                .map(|&(r, c)| map(r, c))
                .collect::<Result<Vec<_>>>()?;
            if mapped
                .iter()
                .zip(cells)
                .all(|(new, old)| *new == Some(*old))
            {
                continue;
            }
            mapped.into_iter().flatten().next()
        } else if is_remote {
            continue;
        } else {
            let Some(old) = comment.attr("ref").and_then(parse_address) else {
                continue;
            };
            let destination = map(old.0, old.1)?;
            if destination == Some(old) {
                continue;
            }
            destination
        };
        if destination.is_some() || !is_remote {
            edits.push((index, destination));
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    apply_thread_edits(&mut threads, edits);
    Ok(Some((
        path,
        String::from_utf8(threads.bytes()).expect("XML is UTF-8"),
    )))
}

fn is_thread_comment(node: &Element) -> bool {
    node.local() == "threadedComment" && node.namespace_uri() == Some(THREADED_NS)
}

fn thread_reply_indices(threads: &Element) -> BTreeMap<String, Vec<usize>> {
    let mut replies = BTreeMap::<String, Vec<usize>>::new();
    for (index, node) in threads.children.iter().enumerate() {
        if let Node::Element(comment) = node
            && is_thread_comment(comment)
            && let Some(parent) = comment.attr("parentId")
        {
            replies
                .entry(parent.to_ascii_lowercase())
                .or_default()
                .push(index);
        }
    }
    replies
}

fn apply_thread_edits(threads: &mut Element, mut edits: Vec<(usize, Option<(u32, u32)>)>) {
    let mut replies = thread_reply_indices(threads);
    let mut removed = BTreeSet::new();
    while let Some((index, destination)) = edits.pop() {
        let Node::Element(comment) = &mut threads.children[index] else {
            unreachable!()
        };
        if let Some(children) = comment
            .attr("id")
            .and_then(|id| replies.remove(&id.to_ascii_lowercase()))
        {
            edits.extend(children.into_iter().map(|child| (child, destination)));
        }
        match destination {
            Some((r, c)) if comment.attr("ref").is_some() || comment.attr("parentId").is_none() => {
                comment.set("ref", &address(r, c));
            }
            Some(_) => {}
            None => {
                removed.insert(index);
            }
        }
    }
    let mut index = 0;
    threads.children.retain(|_| {
        let keep = !removed.contains(&index);
        index += 1;
        keep
    });
}
fn remap_note_shapes(root: &mut Element, locations: &NoteLocations) -> Result<()> {
    const VML: &str = "urn:schemas-microsoft-com:vml";
    const EXCEL: &str = "urn:schemas-microsoft-com:office:excel";
    let mut children = Vec::new();
    for mut node in std::mem::take(&mut root.children) {
        if let Node::Element(shape) = &mut node {
            if shape.namespace_uri() == Some(VML)
                && shape.local() == "shape"
                && let Some(data) = shape
                    .child_ns_mut("ClientData", EXCEL)
                    .filter(|data| data.attr("ObjectType") == Some("Note"))
            {
                let coordinate = |name, max| {
                    data.child_ns(name, EXCEL)
                        .and_then(|node| node.text().trim().parse::<u32>().ok())
                        .filter(|&value| value < max)
                        .map(|value| value + 1)
                };
                let old = (
                    coordinate("Row", 1_048_576).ok_or("注釈図形の行番号が不正です")?,
                    coordinate("Column", 16_384).ok_or("注釈図形の列番号が不正です")?,
                );
                if let Some(location) = locations.get(&old) {
                    let Some((row, column)) = *location else {
                        continue;
                    };
                    if (row, column) == old {
                        children.push(node);
                        continue;
                    }
                    for (name, value) in [("Row", row - 1), ("Column", column - 1)] {
                        data.child_ns_mut(name, EXCEL).unwrap().children =
                            vec![Node::Text(value.to_string())];
                    }
                    if let Some(anchor) = data.child_ns_mut("Anchor", EXCEL) {
                        let values: Vec<_> = anchor
                            .text()
                            .split(',')
                            .map(|v| v.trim().parse::<i64>())
                            .collect::<std::result::Result<_, _>>()
                            .map_err(|_| "注釈図形のアンカーが不正です")?;
                        let mut values: [i64; 8] = values
                            .try_into()
                            .map_err(|_| "注釈図形のアンカーが不正です")?;
                        for index in [0, 4] {
                            values[index] = values[index]
                                .saturating_add(i64::from(column) - i64::from(old.1))
                                .clamp(0, 16_383);
                        }
                        for index in [2, 6] {
                            values[index] = values[index]
                                .saturating_add(i64::from(row) - i64::from(old.0))
                                .clamp(0, 1_048_575);
                        }
                        anchor.children =
                            vec![Node::Text(values.map(|v| v.to_string()).join(", "))];
                    }
                }
            } else {
                remap_note_shapes(shape, locations)?;
            }
        }
        children.push(node);
    }
    root.children = children;
    Ok(())
}

const NOTE_VML: &str = "urn:schemas-microsoft-com:vml";

fn vml_note_property<'a>(
    shape: &'a Element,
    template: Option<&'a Element>,
    child: &str,
    property: &str,
    attribute: &str,
) -> Option<&'a str> {
    let get = |element: &'a Element| {
        element
            .child_ns(child, NOTE_VML)
            .and_then(|e| e.attr(property))
            .or_else(|| element.attr(attribute))
    };
    get(shape).or_else(|| template.and_then(get))
}

fn vml_enabled(value: &str) -> bool {
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "false" | "f" | "0"
    )
}

fn vml_stroke_width(value: &str) -> Option<f32> {
    let width = vml_note_length(value, 1. / 12_700.)? as f32;
    (0. ..=1584.).contains(&width).then_some(width)
}

fn vml_note_length(value: &str, unitless: f64) -> Option<f64> {
    let value = value.trim().to_ascii_lowercase();
    // Unitless VML stroke weights are EMU. The print coordinate system uses points.
    let (number, factor) = [
        ("pt", 1.),
        ("px", 0.75),
        ("in", 72.),
        ("cm", 72. / 2.54),
        ("mm", 72. / 25.4),
        ("pc", 12.),
        ("emu", 1. / 12_700.),
    ]
    .into_iter()
    .find_map(|(unit, factor)| value.strip_suffix(unit).map(|number| (number, factor)))
    .unwrap_or((&value, unitless));
    let points = number.trim().parse::<f64>().ok()? * factor;
    points.is_finite().then_some(points)
}

#[test]
fn vml_note_dimensions_round_after_point_conversion() {
    assert_eq!(
        vml_note_length("10.0002mm", 0.75),
        Some(10.0002_f64 * (72. / 25.4))
    );
    assert_eq!(vml_stroke_width("12700"), Some(1.));
    assert_eq!(vml_stroke_width("1e100px"), None);
    assert_eq!(vml_note_insets(Some("1e100px"))[0], 7.2);
    let top = vml_note_length("20971500.75pt", 0.75).unwrap();
    assert_eq!((top - 20_971_500.) as f32, 0.75);
}

fn vml_note_insets(value: Option<&str>) -> [f32; 4] {
    let Some(value) = value else {
        return [3.; 4];
    };
    let mut insets = [7.2, 3.6, 7.2, 3.6];
    let parts = value.split(',').flat_map(|part| {
        let mut words = part.split_ascii_whitespace().peekable();
        // A comma-delimited empty field leaves this side at the VML default.
        words
            .peek()
            .is_none()
            .then_some("")
            .into_iter()
            .chain(words)
    });
    for (inset, part) in insets.iter_mut().zip(parts) {
        if let Some(points) = vml_note_length(part, 0.75)
            .map(|points| points as f32)
            .filter(|points| points.is_finite() && *points >= 0.)
        {
            *inset = points;
        }
    }
    insets
}

fn vml_style_value<'a>(style: &'a str, name: &str) -> Option<&'a str> {
    style
        .split(';')
        .filter_map(|part| part.split_once(':'))
        .filter(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
        .next_back()
}

pub(crate) struct VisibleNote {
    pub cell: (u32, u32),
    pub bounds: [f64; 4],
    pub body: PrintNoteText,
    pub fill: Option<[u8; 3]>,
    pub stroke: Option<([u8; 3], f32)>,
    pub horizontal: Option<ParagraphAlignment>,
    pub vertical_alignment: NoteVerticalAlignment,
    pub insets: [f32; 4],
    pub reading_order: CellReadingOrder,
    pub orientation: NoteTextOrientation,
}

fn vml_note_anchor(value: &str) -> Option<DrawingAnchor> {
    let values = value
        .split(',')
        .map(|v| v.trim().parse::<i32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    let &[c1, dx1, r1, dy1, c2, dx2, r2, dy2] = values.as_slice() else {
        return None;
    };
    let position = |c: i32, dx: i32, r: i32, dy: i32| {
        ((0..16_384).contains(&c) && (0..1_048_576).contains(&r)).then(|| AnchorPoint {
            row: r as u32 + 1,
            column: c as u32 + 1,
            x_offset: dx as f32 * 0.75,
            y_offset: dy as f32 * 0.75,
        })
    };
    Some(DrawingAnchor::TwoCell {
        from: position(c1, dx1, r1, dy1)?,
        to: position(c2, dx2, r2, dy2)?,
    })
}

fn vml_note_anchor_bounds(sheet: &Sheet, value: &str) -> Option<[f64; 4]> {
    let DrawingAnchor::TwoCell { from, to } = vml_note_anchor(value)? else {
        return None;
    };
    let position = |point: AnchorPoint| {
        [
            sheet.column_span_width_precise(1, point.column) + f64::from(point.x_offset),
            sheet.row_span_height_precise(1, point.row) + f64::from(point.y_offset),
        ]
    };
    let [x, y] = position(from);
    let [right, bottom] = position(to);
    Some([x, y, right - x, bottom - y])
}

#[test]
fn vml_note_keeps_subpoint_dimensions_near_the_last_row() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 20.;
    let bounds = vml_note_anchor_bounds(&sheet, "0, 0, 1048575, 0, 0, 2, 1048575, 1").unwrap();
    assert_eq!(bounds, [0., 20_971_500., 1.5, 0.75]);
}

struct NotePlacement {
    cell: (u32, u32),
    bounds: [f64; 4],
    anchor: Option<DrawingAnchor>,
    visible: bool,
    skip_print: bool,
    appearance: LegacyNoteAppearance,
    alignment: NoteTextAlignment,
    explicit_horizontal: Option<ParagraphAlignment>,
}

fn note_placements(package: &Package, sheet: &Sheet, part: &str) -> Result<Vec<NotePlacement>> {
    const EXCEL: &str = "urn:schemas-microsoft-com:office:excel";
    let Some(path) = note_drawing_part(package, part)? else {
        return Ok(Vec::new());
    };
    let root = note_xml(package, sheet, &path)?;
    let mut templates = Vec::new();
    root.all("shapetype", &mut templates);
    let templates = templates
        .into_iter()
        .filter(|element| element.namespace_uri() == Some(NOTE_VML))
        .filter_map(|element| Some((element.attr("id")?, element)))
        .collect::<BTreeMap<_, _>>();
    let mut shapes = Vec::new();
    root.all("shape", &mut shapes);
    Ok(shapes
        .into_iter()
        .filter(|shape| shape.namespace_uri() == Some(NOTE_VML))
        .filter_map(|shape| {
            let data = shape.child_ns("ClientData", EXCEL)?;
            if data.attr("ObjectType") != Some("Note") {
                return None;
            }
            let enabled = |node: &Element| vml_enabled(&node.text());
            let style = |name: &str| {
                shape
                    .attr("style")?
                    .split(';')
                    .filter_map(|part| part.split_once(':'))
                    .filter(|(key, _)| key.trim().eq_ignore_ascii_case(name))
                    .map(|(_, value)| value.trim())
                    .next_back()
            };
            let visibility = style("visibility");
            let visible = data.child_ns("Visible", EXCEL).map_or_else(
                || visibility.is_some_and(|v| v.eq_ignore_ascii_case("visible")),
                enabled,
            );
            let skip_print = data
                .child_ns("PrintObject", EXCEL)
                .is_some_and(|node| !enabled(node));
            let coord = |name: &str, limit| {
                let value = data
                    .child_ns(name, EXCEL)?
                    .text()
                    .trim()
                    .parse::<u32>()
                    .ok()?;
                (value < limit).then(|| value + 1)
            };
            let cell = (coord("Row", 1_048_576)?, coord("Column", 16_384)?);
            let anchor = data.child_ns("Anchor", EXCEL);
            let parsed_anchor = anchor.and_then(|value| vml_note_anchor(&value.text()));
            let bounds = if let Some(anchor) = data.child_ns("Anchor", EXCEL) {
                vml_note_anchor_bounds(sheet, &anchor.text())?
            } else {
                if !style("position").is_some_and(|value| value.eq_ignore_ascii_case("absolute")) {
                    return None;
                }
                let length = |name| vml_note_length(style(name)?, 0.75);
                [
                    length("left").or_else(|| length("margin-left"))?,
                    length("top").or_else(|| length("margin-top"))?,
                    length("width")?,
                    length("height")?,
                ]
            };
            (bounds.iter().all(|&v| (v as f32).is_finite()) && bounds[2] > 0. && bounds[3] > 0.)
                .then_some(())?;
            let template = shape
                .attr("type")
                .and_then(|value| value.strip_prefix('#'))
                .and_then(|id| templates.get(id).copied());
            let property =
                |child, name, attr| vml_note_property(shape, template, child, name, attr);
            let fill = property("fill", "on", "filled")
                .is_none_or(vml_enabled)
                .then(|| {
                    property("fill", "color", "fillcolor")
                        .and_then(super::colors::vml_rgb)
                        .unwrap_or([255, 255, 225])
                });
            let stroke = property("stroke", "on", "stroked")
                .is_none_or(vml_enabled)
                .then(|| {
                    let color = property("stroke", "color", "strokecolor")
                        .and_then(super::colors::vml_rgb)
                        .unwrap_or([0; 3]);
                    let width = property("stroke", "weight", "strokeweight")
                        .and_then(vml_stroke_width)
                        .unwrap_or(0.75);
                    (color, width)
                })
                .filter(|(_, width)| *width > 0.);
            let explicit_horizontal = match data
                .child_ns("TextHAlign", EXCEL)
                .map(Element::text)
                .as_deref()
                .map(str::trim)
            {
                Some("Left") => Some(ParagraphAlignment::Left),
                Some("Center") => Some(ParagraphAlignment::Center),
                Some("Right") => Some(ParagraphAlignment::Right),
                Some("Justify") => Some(ParagraphAlignment::Justify),
                Some("Distributed") => Some(ParagraphAlignment::Distributed),
                _ => None,
            };
            let horizontal = explicit_horizontal.or_else(|| {
                shape.child_ns("textbox", NOTE_VML).and_then(|textbox| {
                    let mut alignments = textbox
                        .elements()
                        .filter(|element| {
                            element.namespace_uri().is_none()
                                && matches!(element.local(), "div" | "p")
                        })
                        .map(|element| {
                            let value = vml_style_value(element.attr("style")?, "text-align")?;
                            match value.to_ascii_lowercase().as_str() {
                                "left" => Some(ParagraphAlignment::Left),
                                "center" => Some(ParagraphAlignment::Center),
                                "right" => Some(ParagraphAlignment::Right),
                                "justify" => Some(ParagraphAlignment::Justify),
                                _ => None,
                            }
                        });
                    let first = alignments.next()??;
                    alignments
                        .all(|alignment| alignment == Some(first))
                        .then_some(first)
                })
            });
            let text_style = |name: &str| {
                std::iter::once(shape).chain(template).find_map(|element| {
                    [
                        element
                            .child_ns("textbox", NOTE_VML)
                            .and_then(|textbox| textbox.attr("style")),
                        element.attr("style"),
                    ]
                    .into_iter()
                    .flatten()
                    .find_map(|style| vml_style_value(style, name))
                })
            };
            let vertical_alignment = match data
                .child_ns("TextVAlign", EXCEL)
                .map(Element::text)
                .as_deref()
                .map(str::trim)
            {
                Some("Top") => NoteVerticalAlignment::Top,
                Some("Center") => NoteVerticalAlignment::Center,
                Some("Bottom") => NoteVerticalAlignment::Bottom,
                Some("Justify") => NoteVerticalAlignment::Justify,
                Some("Distributed") => NoteVerticalAlignment::Distributed,
                _ => match text_style("v-text-anchor")
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    Some("middle" | "middle-center") => NoteVerticalAlignment::Center,
                    Some("bottom" | "bottom-center") => NoteVerticalAlignment::Bottom,
                    _ => NoteVerticalAlignment::Top,
                },
            };
            let automatic_insets = shape
                .attr("o:insetmode")
                .or_else(|| template.and_then(|item| item.attr("o:insetmode")))
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("auto"));
            let insets = (!automatic_insets)
                .then(|| property("textbox", "inset", "inset"))
                .flatten()
                .map(|inset| vml_note_insets(Some(inset)));
            let reading_order = match text_style("direction") {
                Some(value) if value.eq_ignore_ascii_case("rtl") => CellReadingOrder::RightToLeft,
                Some(value) if value.eq_ignore_ascii_case("ltr") => CellReadingOrder::LeftToRight,
                _ => CellReadingOrder::Context,
            };
            let orientation = match text_style("layout-flow")
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("vertical" | "vertical-ideographic") => {
                    match text_style("mso-layout-flow-alt")
                        .map(str::to_ascii_lowercase)
                        .as_deref()
                    {
                        Some("bottom-to-top") => NoteTextOrientation::Counterclockwise,
                        Some("top-to-bottom") => NoteTextOrientation::Stacked,
                        None => NoteTextOrientation::Vertical,
                        _ => NoteTextOrientation::Horizontal,
                    }
                }
                _ => NoteTextOrientation::Horizontal,
            };
            Some(NotePlacement {
                cell,
                bounds,
                anchor: parsed_anchor,
                visible,
                skip_print,
                appearance: LegacyNoteAppearance {
                    reading_order: (reading_order != CellReadingOrder::Context)
                        .then_some(reading_order),
                    insets,
                    fill,
                    stroke,
                },
                alignment: NoteTextAlignment {
                    horizontal,
                    vertical: vertical_alignment,
                    orientation,
                },
                explicit_horizontal,
            })
        })
        .collect())
}

pub(crate) fn visible_notes(
    package: Option<&Package>,
    sheet: &Sheet,
    include: impl Fn(u32, u32) -> bool,
) -> Result<Vec<VisibleNote>> {
    let (Some(package), Some(part)) = (package, sheet.source_part.as_deref()) else {
        return Ok(Vec::new());
    };
    if note_part(package, part)?.is_none() {
        return Ok(Vec::new());
    }
    let placements: Vec<_> = note_placements(package, sheet, part)?
        .into_iter()
        .filter(|note| note.visible && !note.skip_print && include(note.cell.0, note.cell.1))
        .collect();
    if placements.is_empty() {
        return Ok(Vec::new());
    }
    let cells: std::collections::BTreeSet<_> =
        placements.iter().map(|placement| placement.cell).collect();
    let mut notes = printable_notes(
        Some(package),
        sheet,
        &[],
        PrintNotes::AsDisplayed,
        |row, col| cells.contains(&(row, col)),
    )?;
    Ok(placements
        .into_iter()
        .filter_map(|note| {
            Some(VisibleNote {
                cell: note.cell,
                bounds: note.bounds,
                body: notes.remove(&note.cell)?,
                fill: note.appearance.fill,
                stroke: note.appearance.stroke,
                horizontal: note.alignment.horizontal,
                vertical_alignment: note.alignment.vertical,
                insets: note.appearance.insets.unwrap_or([3.; 4]),
                reading_order: note.appearance.reading_order.unwrap_or_default(),
                orientation: note.alignment.orientation,
            })
        })
        .collect())
}

#[derive(Default)]
pub(crate) struct PrintNoteText {
    pub text: String,
    pub spans: Vec<super::word_runs::Span>,
    pub author_end: Option<usize>,
}

impl PrintNoteText {
    pub(crate) fn from_legacy(note: &LegacyCellNote, size: f32, monochrome: bool) -> Self {
        let style = Style {
            size,
            color: [0; 3],
            ..Style::default()
        };
        let mut body = Self::default();
        if !note.author.is_empty() {
            body.push_author(&note.author, &style);
        }
        for (text, run) in note.text_runs() {
            let mut run_style = run.map_or_else(|| style.clone(), |run| run.style.clone());
            if monochrome {
                run_style.color = [0; 3];
            }
            let shift = match run.map(|run| run.script) {
                Some(1) => run_style.size * 0.33,
                Some(2) => -run_style.size * 0.2,
                _ => 0.,
            };
            if shift != 0. {
                run_style.size *= 0.67;
            }
            body.push(text, run_style, shift);
        }
        body
    }

    pub(crate) fn push_author(&mut self, author: &str, style: &Style) {
        let opening = self.text.is_empty();
        self.push(author, style.clone(), 0.);
        self.push("\n", style.clone(), 0.);
        if opening {
            self.author_end = Some(self.text.len());
        }
    }

    pub(crate) fn push(&mut self, text: &str, style: Style, baseline_shift: f32) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        if let Some(last) = self.spans.last_mut()
            && last.style == style
            && last.baseline_shift == baseline_shift
        {
            last.range.end = end;
            return;
        }
        self.spans.push(super::word_runs::Span {
            range: start..end,
            style,
            double_strike: false,
            underline_color: None,
            baseline_shift,
            highlight: None,
            hidden: false,
            ignore_character_grid: false,
            horizontal_in_vertical: None,
            image: None,
            anchor: false,
            ruby: None,
        });
    }
}

fn note_font_style(
    properties: &Element,
    colors: &super::colors::WorkbookColors,
    style: &Style,
) -> (Style, u16) {
    let value = |name| properties.child_ns(name, NS).and_then(|e| e.attr("val"));
    let flag = |name| {
        properties
            .child_ns(name, NS)
            .is_some_and(|e| e.attr("val").is_none_or(vml_enabled))
    };
    let mut style = style.clone();
    if let Some(charset) = cell_font_charset(properties) {
        set_cell_font_charset(&mut style, Some(charset));
    }
    if let Some(font) = colors.theme_font_family(value("scheme")).or_else(|| {
        value("rFont")
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }) {
        style.font = font.to_owned();
    }
    if let Some(size) = value("sz")
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|&v| (1. ..=409.).contains(&v))
    {
        style.size = size;
    }
    style.bold = flag("b");
    style.italic = flag("i");
    style.strike = flag("strike");
    if properties.child_ns("u", NS).is_some() {
        style.underline = match value("u") {
            Some("double" | "doubleAccounting") => "double",
            Some("none") => "none",
            _ => "single",
        }
        .into();
    }
    if let Some(color) = properties.child_ns("color", NS) {
        style.color = colors.resolve(color, style.color);
    }
    let script = match value("vertAlign") {
        Some("superscript") => 1,
        Some("subscript") => 2,
        _ => 0,
    };
    (style, script)
}

fn note_run_style(
    properties: &Element,
    colors: &super::colors::WorkbookColors,
    style: &Style,
) -> (Style, f32) {
    let (mut style, script) = note_font_style(properties, colors, style);
    let shift = match script {
        1 => style.size * 0.33,
        2 => -style.size * 0.2,
        _ => 0.,
    };
    if shift != 0. {
        style.size *= 0.67;
    }
    (style, shift)
}

pub(super) fn import_xls_notes(document: &mut Document) -> Result<()> {
    let Some(package) = document.package.as_deref() else {
        return Ok(());
    };
    let Content::Sheets(sheets) = &mut document.content else {
        return Ok(());
    };
    let styles = package.get(&styles_part(package)?).ok();
    let colors = super::colors::WorkbookColors::read(package, styles.as_ref());
    for sheet in sheets {
        let Some(part) = sheet.source_part.as_deref() else {
            continue;
        };
        let Some(path) = note_part(package, part)? else {
            continue;
        };
        let root = note_xml(package, sheet, &path)?;
        let authors = legacy_note_authors(Some(&root));
        let base = Style {
            size: note_print_text_size(sheet.print.print_notes),
            color: [0; 3],
            ..Style::default()
        };
        let mut placements: BTreeMap<_, _> = note_placements(package, sheet, part)?
            .into_iter()
            .map(|placement| (placement.cell, placement))
            .collect();
        for comment in legacy_note_elements(Some(&root)) {
            let address = comment.attr("ref").ok_or("注釈のセル番地がありません")?;
            let cell = parse_address(address).ok_or("注釈のセル番地が不正です")?;
            let author = note_author(comment, &authors).unwrap_or_default();
            if thread_placeholder_id(author).is_some() {
                continue;
            }
            let mut note = LegacyCellNote {
                author: author.to_owned(),
                text: String::new(),
                visible: false,
                anchor: None,
                runs: Vec::new(),
                appearance: Default::default(),
                skip_print: false,
                alignment: Default::default(),
            };
            if let Some(placement) = placements.remove(&cell) {
                let anchor = placement.anchor.ok_or_else(|| {
                    format!(
                        "{}!{address}: 絶対位置で配置されたセルメモの位置を XLS に保持できません。XLSX で保存してください。",
                        sheet.name
                    )
                })?;
                note.visible = placement.visible;
                note.skip_print = placement.skip_print;
                note.anchor = Some(anchor);
                note.appearance = placement.appearance;
                note.alignment = placement.alignment;
                note.alignment.horizontal = placement.explicit_horizontal;
            }
            for node in comment
                .child_ns("text", NS)
                .into_iter()
                .flat_map(Element::elements)
            {
                let text = match (node.namespace_uri(), node.local()) {
                    (Some(NS), "t") => Some(node),
                    (Some(NS), "r") => node.child_ns("t", NS),
                    _ => None,
                };
                let Some(text) = text else {
                    continue;
                };
                let value = decode_note_string(&text.text());
                if value.is_empty() {
                    continue;
                }
                let properties = node.child_ns("rPr", NS);
                if properties.is_some() || !note.runs.is_empty() {
                    let (style, script) = properties.map_or_else(
                        || (base.clone(), 0),
                        |properties| note_font_style(properties, &colors, &base),
                    );
                    note.runs.push(LegacyNoteRun {
                        start: note.text.len(),
                        style,
                        script,
                    });
                }
                note.text.push_str(&value);
            }
            sheet.legacy_notes.entry(address.to_owned()).or_insert(note);
        }
    }
    Ok(())
}

pub(super) fn note_print_text_size(mode: PrintNotes) -> f32 {
    if mode == PrintNotes::AsDisplayed {
        9.
    } else {
        11.
    }
}

pub(crate) fn printable_notes(
    package: Option<&Package>,
    sheet: &Sheet,
    sheets: &[Sheet],
    mode: PrintNotes,
    include: impl Fn(u32, u32) -> bool,
) -> Result<BTreeMap<(u32, u32), PrintNoteText>> {
    let mut notes = BTreeMap::new();
    let (Some(package), Some(part)) = (package, sheet.source_part.as_deref()) else {
        return Ok(notes);
    };
    let thread_part = annotation_part(package, part, |kind| kind == THREAD_REL)?;
    let root = note_part(package, part)?
        .map(|path| note_xml(package, sheet, &path))
        .transpose()?;
    if root.is_none() && (thread_part.is_none() || mode != PrintNotes::AtEnd) {
        return Ok(notes);
    }
    if root
        .as_ref()
        .is_some_and(|root| root.namespace_uri() != Some(NS) || root.local() != "comments")
    {
        return Err("セルの注釈パーツが不正です".into());
    }
    let styles = package.get(&styles_part(package)?).ok();
    let colors = super::colors::WorkbookColors::read(package, styles.as_ref());
    let size = note_print_text_size(mode);
    let base_style = Style {
        size,
        color: [0; 3],
        ..Style::default()
    };
    let authors = legacy_note_authors(root.as_ref());
    let mut placeholders = BTreeMap::<String, Vec<(u32, u32)>>::new();
    for comment in legacy_note_elements(root.as_ref()) {
        let (row, col) = comment
            .attr("ref")
            .and_then(parse_address)
            .ok_or("注釈のセル番地が不正です")?;
        let author = note_author(comment, &authors);
        if let Some(id) = author.and_then(thread_placeholder_id) {
            placeholders.entry(id).or_default().push((row, col));
            continue;
        }
        if !include(row, col) {
            continue;
        }
        let mut body = PrintNoteText::default();
        if let Some(author) = author {
            body.push_author(author, &base_style);
        }
        for node in comment
            .child_ns("text", NS)
            .into_iter()
            .flat_map(Element::elements)
        {
            let run = match (node.namespace_uri(), node.local()) {
                (Some(NS), "t") => Some(node),
                (Some(NS), "r") => node.child_ns("t", NS),
                _ => None,
            };
            if let Some(run) = run {
                let (mut style, shift) = node.child_ns("rPr", NS).map_or_else(
                    || (base_style.clone(), 0.),
                    |p| note_run_style(p, &colors, &base_style),
                );
                if sheet.print.black_and_white {
                    style.color = [0; 3];
                }
                body.push(&decode_note_string(&run.text()), style, shift);
            }
        }
        if body.text.len() > 131_072 {
            return Err("印刷するセルの注釈が長すぎます".into());
        }
        notes.insert((row, col), body);
    }
    if mode == PrintNotes::AtEnd {
        if let Some(path) = &thread_part {
            let threads = note_xml(package, sheet, path)?;
            let relocated = relocated_threads(package, sheets, part, &threads, &placeholders)?;
            notes.extend(printable_threads(
                package,
                &threads,
                &mut placeholders,
                Some(&relocated),
                size,
                &include,
            )?);
        }
        // A workbook last saved by an older Excel can have only the legacy
        // placeholder on the destination sheet of a copied thread.
        placeholders.retain(|_, cells| cells.iter().any(|&(row, col)| include(row, col)));
        for other_sheet in sheets {
            if placeholders.is_empty() {
                break;
            }
            if let Some(other) = other_sheet
                .source_part
                .as_deref()
                .filter(|&other| other != part)
                && let Some(path) = annotation_part(package, other, |kind| kind == THREAD_REL)?
                && Some(&path) != thread_part.as_ref()
            {
                let threads = note_xml(package, other_sheet, &path)?;
                notes.extend(printable_threads(
                    package,
                    &threads,
                    &mut placeholders,
                    None,
                    size,
                    &include,
                )?);
            }
        }
    }
    Ok(notes)
}

pub(crate) fn print_regions(
    package: Option<&Package>,
    index: usize,
    sheet: &Sheet,
    sheets: &[Sheet],
) -> Result<ResolvedPrintRegions> {
    if let Some(reason) = &sheet.print.unsupported_legacy_print_range {
        return Err(format!(
            "「{}」のXLS印刷範囲を解釈できません。{reason}。印刷範囲を無視するか、指定し直してください",
            sheet.name
        ));
    }
    resolve_sheet_print_regions(
        package,
        index,
        sheet,
        sheets,
        &sheet.print.range,
        PrintRangeUse::Render,
    )
}

#[derive(Default)]
pub(crate) struct ResolvedPrintRegions {
    pub areas: Vec<PrintRegion>,
    pub has_dynamic_range: bool,
    expanded_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrintRangeUse {
    Render,
    Validate,
    FixedCoverage,
}

pub(crate) fn print_regions_for_range(
    package: Option<&Package>,
    index: usize,
    sheet: &Sheet,
    sheets: &[Sheet],
    value: &str,
    purpose: PrintRangeUse,
) -> Result<Vec<PrintRegion>> {
    Ok(resolve_sheet_print_regions(package, index, sheet, sheets, value, purpose)?.areas)
}

pub(crate) fn rewrite_dynamic_print_range(
    value: &str,
    sheet: &Sheet,
    rewrite: impl Fn(&str) -> Result<String>,
) -> Result<Option<String>> {
    let value = value.trim();
    let (prefix, body) = value
        .strip_prefix('=')
        .map_or(("", value), |body| ("=", body));
    let mut changed = false;
    let mut members = Vec::new();
    for member in defined_areas(body) {
        let updated = if sheet_print_areas(member, sheet).is_ok() {
            member.to_owned()
        } else if let Some((start, _)) = index_print_arguments(member) {
            let end = member[start.len()..]
                .trim_start()
                .strip_prefix(':')
                .unwrap();
            format!("{}:{}", rewrite(start)?, rewrite(end.trim_start())?)
        } else {
            rewrite(member)?
        };
        changed |= updated != member;
        members.push(updated);
    }
    Ok(changed.then(|| format!("{prefix}{}", members.join(","))))
}

pub(crate) fn print_input_is_defined_name(
    package: Option<&Package>,
    index: usize,
    value: &str,
) -> Result<bool> {
    let Some(package) = package else {
        return Ok(false);
    };
    let book = package.get("xl/workbook.xml")?;
    let Some(names) = book.child_ns("definedNames", NS) else {
        return Ok(false);
    };
    let definitions = print_name_definitions(names, index);
    let value = value.trim();
    if let Some(name) = value.strip_prefix("[0]!") {
        return Ok(definitions.contains_key(&(name.to_lowercase(), false)));
    }
    let key = value.to_lowercase();
    Ok(definitions.contains_key(&(key.clone(), true)) || definitions.contains_key(&(key, false)))
}

fn resolve_sheet_print_regions(
    package: Option<&Package>,
    index: usize,
    sheet: &Sheet,
    sheets: &[Sheet],
    value: &str,
    purpose: PrintRangeUse,
) -> Result<ResolvedPrintRegions> {
    if let Ok(areas) = sheet_print_areas(value, sheet) {
        return Ok(ResolvedPrintRegions {
            areas,
            ..Default::default()
        });
    }
    let book = package
        .map(|package| package.get("xl/workbook.xml"))
        .transpose()?;
    resolve_print_regions_in_book(
        book.as_ref()
            .and_then(|book| book.child_ns("definedNames", NS)),
        index,
        sheet,
        sheets,
        value,
        purpose,
    )
}

#[cfg(test)]
fn resolve_print_regions(
    names: Option<&Element>,
    index: usize,
    sheet: &Sheet,
    value: &str,
    purpose: PrintRangeUse,
) -> Result<ResolvedPrintRegions> {
    resolve_print_regions_in_book(names, index, sheet, &[], value, purpose)
}

fn resolve_print_regions_in_book(
    names: Option<&Element>,
    index: usize,
    sheet: &Sheet,
    sheets: &[Sheet],
    value: &str,
    purpose: PrintRangeUse,
) -> Result<ResolvedPrintRegions> {
    if let Ok(areas) = sheet_print_areas(value, sheet) {
        return Ok(ResolvedPrintRegions {
            areas,
            ..Default::default()
        });
    }
    let definitions = names
        .map(|names| print_name_definitions(names, index))
        .unwrap_or_default();

    let mut resolved = ResolvedPrintRegions::default();
    expand_print_regions(
        value,
        (&sheet.name, None),
        Some((sheet, sheets, purpose)),
        &definitions,
        0,
        &mut resolved,
    )?;
    if resolved.areas.is_empty() && purpose == PrintRangeUse::Render {
        return Err("動的な印刷範囲に出力するセルがありません".into());
    }
    // Whole axes depend on the printable content and are checked by layout.
    if !resolved.has_dynamic_range || purpose == PrintRangeUse::Validate {
        let mut cells = 0;
        let mut previous = Vec::new();
        for &region in &resolved.areas {
            let PrintRegion::Cells(area) = region else {
                continue;
            };
            if resolved.has_dynamic_range {
                cells += uncovered_print_areas(area, &previous)
                    .into_iter()
                    .map(|area| sheet.print_cell_count(area))
                    .sum::<u64>();
                previous.push(area);
            } else {
                cells += sheet.print_cell_count(area);
            }
            if cells > 1_000_000 {
                return Err("印刷範囲が大きすぎます（合計100万セルまで）".into());
            }
        }
    }
    Ok(resolved)
}
pub(crate) fn calculation_defined_names(
    package: &Package,
    worksheets: &[ironcalc_base::types::Worksheet],
) -> Vec<ironcalc_base::types::DefinedName> {
    let Ok(book) = package.get("xl/workbook.xml") else {
        return Vec::new();
    };
    let Some(names) = book.child_ns("definedNames", NS) else {
        return Vec::new();
    };
    let mut definitions = BTreeMap::new();
    for node in names
        .elements()
        .filter(|node| node.namespace_uri() == Some(NS) && node.local() == "definedName")
    {
        let Some(name) = node.attr("name").filter(|name| !name.is_empty()) else {
            continue;
        };
        if name.to_ascii_lowercase().starts_with("_xlnm.") {
            continue;
        }
        let sheet_id = if let Some(scope) = node.attr("localSheetId") {
            let Some(sheet) = scope
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|index| worksheets.get(index))
            else {
                continue;
            };
            Some(sheet.sheet_id)
        } else {
            None
        };
        let formula = node.text();
        let formula = formula.trim();
        let formula = formula.strip_prefix('=').unwrap_or(formula).trim();
        if formula.is_empty() {
            continue;
        }
        let key = (sheet_id, name.to_lowercase());
        definitions
            .entry(key)
            .and_modify(|entry| *entry = None)
            .or_insert_with(|| {
                Some(ironcalc_base::types::DefinedName {
                    name: name.into(),
                    formula: formula.into(),
                    sheet_id,
                })
            });
    }
    definitions
        .values()
        .flatten()
        .map(|definition| {
            let mut resolved = definition;
            for _ in 0..32 {
                let alias = resolved.formula.to_lowercase();
                let next = definitions
                    .get(&(resolved.sheet_id, alias.clone()))
                    .or_else(|| definitions.get(&(None, alias)));
                let Some(next) = next else {
                    let mut definition = definition.clone();
                    definition.formula.clone_from(&resolved.formula);
                    return definition;
                };
                let Some(next) = next else {
                    break;
                };
                resolved = next;
            }
            // Keep ambiguous or cyclic definitions unresolved.
            definition.clone()
        })
        .collect()
}

pub(crate) fn remap_defined_ranges(
    book: &mut Element,
    (row_limit, column_limit): (u32, u32),
    sheets: &[Sheet],
    aliases: &[String],
    target: &str,
    deleting: bool,
    move_region: impl Fn(PrintRegion) -> Option<PrintRegion>,
) -> Result<()> {
    let Some(names) = book.child_ns_mut("definedNames", NS) else {
        return Ok(());
    };
    let original_names = names.clone();
    let known_names: std::collections::BTreeSet<_> = names
        .elements()
        .filter_map(|entry| entry.attr("name"))
        .map(str::to_lowercase)
        .collect();
    let global_names: std::collections::BTreeSet<_> = names
        .elements()
        .filter(|entry| {
            entry.namespace_uri() == Some(NS)
                && entry.local() == "definedName"
                && entry.attr("localSheetId").is_none()
        })
        .filter_map(|entry| entry.attr("name"))
        .map(str::to_lowercase)
        .collect();
    let target = target.to_lowercase();
    for entry in names
        .elements_mut()
        .filter(|entry| entry.namespace_uri() == Some(NS) && entry.local() == "definedName")
    {
        let name = entry.attr("name").unwrap_or("");
        if is_print_defined_name(name) {
            continue;
        }
        let unsupported = || format!("名前定義「{name}」の式は行列編集に対応していません");
        let original = entry.text();
        let formula = original.trim();
        let (prefix, formula) = formula
            .strip_prefix('=')
            .map_or(("", formula), |f| ("=", f));
        let named_operand = |operand: &str| {
            known_names.contains(&operand.to_lowercase())
                || crate::chart_names::candidate(operand).is_some_and(|(qualifier, name)| {
                    qualifier.is_some_and(|qualifier| {
                        qualifier == "[0]"
                            || (crate::chart_names::workbook_qualifier(&qualifier, aliases)
                                && !sheets
                                    .iter()
                                    .any(|sheet| sheet_names_match(&sheet.name, &qualifier)))
                    }) && global_names.contains(&name.to_lowercase())
                })
                || operand.rsplit_once('!').is_some_and(|(_, reference)| {
                    sheets
                        .iter()
                        .enumerate()
                        .find(|(_, sheet)| local_print_reference(operand, &sheet.name).is_some())
                        .is_some_and(|(index, _)| {
                            print_name_definition(
                                &print_name_definitions(&original_names, index),
                                reference,
                            )
                            .is_some()
                        })
                })
        };
        let moved_operand = |operand: &str| -> Result<Option<String>> {
            if named_operand(operand) {
                // Definitions are moved independently; retain this name and its scope.
                return Ok(Some(operand.to_owned()));
            }
            let (scope, reference) = operand
                .rsplit_once('!')
                .map_or((None, operand), |(scope, reference)| {
                    (Some(scope), reference)
                });
            let source = if scope.is_some() {
                sheets
                    .iter()
                    .find(|sheet| local_print_reference(operand, &sheet.name).is_some())
            } else {
                entry
                    .attr("localSheetId")
                    .and_then(|index| index.trim().parse::<usize>().ok())
                    .and_then(|index| sheets.get(index))
            }
            .ok_or_else(unsupported)?;
            let region = match range(reference) {
                Some(cells) => PrintRegion::Cells(cells),
                None => match print_areas(reference)
                    .map_err(|_| unsupported())?
                    .as_slice()
                {
                    [region] => *region,
                    _ => return Err(unsupported()),
                },
            };
            if !absolute_print_reference(reference, region) {
                return Err(unsupported());
            }
            if source.name.to_lowercase() != target {
                return Ok(Some(operand.to_owned()));
            }
            let limits = (row_limit, column_limit);
            if region == PrintRegion::Cells((1, 1, row_limit, column_limit)) {
                return Ok(Some(operand.to_owned()));
            }
            // XLS names are materialized as rectangles on the BIFF grid.
            // Keep a full axis and restore its original rectangular spelling.
            let rectangular_axis = match region {
                PrintRegion::Cells(cells) => rectangular_axis_region(cells, limits),
                _ => None,
            };
            let moved = move_region(rectangular_axis.unwrap_or(region)).map(|moved| {
                if rectangular_axis.is_some() {
                    PrintRegion::Cells(moved.bounds(limits))
                } else {
                    moved
                }
            });
            let Some(moved) = moved else {
                return if deleting {
                    Ok(None)
                } else {
                    Err(format!("名前定義「{name}」の参照がシートの末尾を超えます"))
                };
            };
            if moved == region {
                return Ok(Some(operand.to_owned()));
            }
            let moved = moved.reference(true);
            let moved = if reference.contains(':') {
                &moved
            } else {
                moved.split(':').next().unwrap_or(&moved)
            };
            Ok(Some(match scope {
                Some(scope) => format!("{scope}!{moved}"),
                None => moved.to_owned(),
            }))
        };
        let mut changed = false;
        let mut areas = Vec::new();
        for area in defined_areas(formula) {
            if area.eq_ignore_ascii_case("#REF!") {
                areas.push(area.to_owned());
                continue;
            }
            let dynamic_anchor = print_function_arguments(area, "OFFSET")
                .and_then(|arguments| arguments.first().copied())
                .or_else(|| {
                    let (start, args) = index_title_arguments(area)?;
                    start.or_else(|| args.first().copied())
                });
            let named_index = index_title_arguments(area).is_some_and(|(start, arguments)| {
                start.is_none()
                    && arguments
                        .first()
                        .is_some_and(|anchor| named_operand(anchor))
            });
            let named_offset = print_function_arguments(area, "OFFSET").is_some_and(|arguments| {
                arguments
                    .first()
                    .is_some_and(|anchor| named_operand(anchor))
            });
            // A function over a name has no independently movable cell anchor.
            // Remap its numeric arguments below, while the named source is
            // moved by its own definition (including dynamic source formulas).
            if let Some(anchor) = dynamic_anchor.filter(|_| !named_index && !named_offset) {
                let index = entry
                    .attr("localSheetId")
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .or_else(|| {
                        anchor.rsplit_once('!')?;
                        sheets
                            .iter()
                            .position(|sheet| local_print_reference(anchor, &sheet.name).is_some())
                    })
                    .ok_or_else(unsupported)?;
                let source = sheets.get(index).ok_or_else(unsupported)?;
                if print_function_arguments(area, "OFFSET")
                    .is_none_or(|arguments| offset_print_title(&source.name, &arguments).is_none())
                {
                    resolve_print_regions_in_book(
                        Some(&original_names),
                        index,
                        source,
                        sheets,
                        area,
                        PrintRangeUse::Validate,
                    )
                    .map_err(|_| unsupported())?;
                }
                let moved = if source.name.to_lowercase() == target {
                    match move_print_range_member(&source.name, area, deleting, &move_region)? {
                        Some(moved) => moved,
                        None if deleting => "#REF!".into(),
                        None => return Err("行列編集で印刷範囲の参照が失われます".into()),
                    }
                } else {
                    match remapped_print_control_cells(area, &target, deleting, &move_region)? {
                        Some(moved) => moved,
                        None if deleting => "#REF!".into(),
                        None => return Err("行列編集で印刷範囲の参照が失われます".into()),
                    }
                };
                changed |= moved != area;
                areas.push(moved);
                continue;
            }
            let reference_moved = std::cell::Cell::new(false);
            let moved = move_print_expression(
                area,
                false,
                &|operand| {
                    let result = moved_operand(operand)?;
                    reference_moved
                        .set(reference_moved.get() || result.as_deref() != Some(operand));
                    Ok(result)
                },
                0,
            )?;
            changed |= reference_moved.get();
            areas.push(if reference_moved.get() {
                moved.unwrap_or_else(|| "#REF!".into())
            } else {
                area.to_owned()
            });
        }
        if changed {
            entry.children = vec![Node::Text(format!("{prefix}{}", areas.join(",")))];
        }
    }
    Ok(())
}

fn insert_workbook_protection(book: &mut Element, protection: Element) {
    let at = book
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(entry)
            if entry.namespace_uri() == Some(NS)
                && !matches!(entry.local(), "fileVersion" | "fileSharing" | "workbookPr"))
        })
        .unwrap_or(book.children.len());
    book.children.insert(at, Node::Element(protection));
}

pub(crate) fn workbook_structure_locked(book: &Element) -> bool {
    book.child_ns("workbookProtection", NS)
        .and_then(|element| element.attr("lockStructure"))
        .is_some_and(|value| matches!(value.trim(), "1" | "true"))
}

pub(crate) fn ensure_workbook_structure_editable(doc: &Document) -> Result<()> {
    let locked = match doc.package.as_deref() {
        Some(package) => workbook_structure_locked(&package.get("xl/workbook.xml")?),
        None => doc
            .xls_workbook_protection
            .is_some_and(LegacyWorkbookProtection::structure_locked),
    };
    if locked {
        return Err("ブックの構成が保護されています".into());
    }
    Ok(())
}

pub(crate) fn workbook_sheets(book: &Element) -> impl Iterator<Item = &Element> {
    book.child_ns("sheets", NS)
        .into_iter()
        .flat_map(Element::elements)
        .filter(|entry| is_sheet_element(entry, "sheet"))
}

fn workbook_name_entries(names: &Element) -> impl Iterator<Item = &Element> {
    names.elements().filter(|entry| {
        entry.local() == "definedName" && entry.namespace_uri() == names.namespace_uri()
    })
}

fn print_name_definitions(
    names: &Element,
    index: usize,
) -> BTreeMap<(String, bool), Option<&Element>> {
    let mut definitions = BTreeMap::new();
    for node in workbook_name_entries(names) {
        let Some(name) = node.attr("name") else {
            continue;
        };
        let key = name.to_lowercase();
        if key.starts_with("_xlnm.") {
            continue;
        }
        let local = match node.attr("localSheetId") {
            None => false,
            Some(scope) if scope.trim().parse::<usize>().ok() == Some(index) => true,
            Some(_) => continue,
        };
        definitions
            .entry((key, local))
            .and_modify(|value| *value = None)
            .or_insert(Some(node));
    }
    definitions
}

fn print_name_reference<'a>(value: &'a str, sheet: &str) -> Option<&'a str> {
    if value.starts_with("[0]!") {
        Some(value)
    } else {
        local_print_reference(value, sheet)
    }
}

fn print_name_definition<'a>(
    definitions: &BTreeMap<(String, bool), Option<&'a Element>>,
    reference: &str,
) -> Option<&'a Element> {
    if let Some(name) = reference.strip_prefix("[0]!") {
        return definitions
            .get(&(name.to_lowercase(), false))
            .and_then(|node| *node);
    }
    let key = reference.to_lowercase();
    definitions
        .get(&(key.clone(), true))
        .or_else(|| definitions.get(&(key, false)))
        .and_then(|node| *node)
}

pub(crate) fn remove_deleted_named_print_regions(
    book: &Element,
    index: usize,
    sheet: &str,
    value: &str,
) -> Option<String> {
    retain_named_print_regions(book, index, sheet, value, None)
}

pub(crate) fn remove_print_regions_with_deleted_control_sheet(
    book: &Element,
    index: usize,
    sheet: &str,
    value: &str,
    deleted_sheet: &str,
) -> Option<String> {
    retain_named_print_regions(book, index, sheet, value, Some(deleted_sheet))
}

fn retain_named_print_regions(
    book: &Element,
    index: usize,
    sheet: &str,
    value: &str,
    deleted_sheet: Option<&str>,
) -> Option<String> {
    fn retain_regions(
        area: &str,
        sheet: &str,
        definitions: &BTreeMap<(String, bool), Option<&Element>>,
        depth: usize,
        retained: &mut Vec<String>,
        deleted_sheet: Option<&str>,
    ) -> bool {
        if deleted_sheet.is_none() && area.eq_ignore_ascii_case("#REF!") {
            return true;
        }
        if depth >= 32 {
            retained.push(area.to_owned());
            return false;
        }
        let retain_reference = |reference: &str| -> (bool, Option<String>) {
            let mut members = Vec::new();
            let changed = retain_regions(
                reference,
                sheet,
                definitions,
                depth + 1,
                &mut members,
                deleted_sheet,
            );
            (changed, (members.len() == 1).then(|| members.remove(0)))
        };
        let loses_control = |function, arguments: &[&str]| {
            let invalidated_name = std::cell::Cell::new(false);
            let Ok(expanded) =
                expand_print_number_arguments(arguments, sheet, definitions, depth, &|entry| {
                    if deleted_sheet.is_none() {
                        let value = entry.text();
                        let value = value.trim();
                        if value
                            .strip_prefix('=')
                            .unwrap_or(value)
                            .trim()
                            .eq_ignore_ascii_case("#REF!")
                        {
                            invalidated_name.set(true);
                        }
                    }
                })
            else {
                return false;
            };
            let Some(deleted_sheet) = deleted_sheet else {
                return invalidated_name.get();
            };
            matches!(
                remapped_print_control_cells(
                    &format!("{function}({})", expanded.join(",")),
                    deleted_sheet,
                    true,
                    |_| None,
                ),
                Ok(None)
            )
        };
        if let Some(arguments) = print_function_arguments(area, "OFFSET")
            && let Some(anchor) = arguments.first()
        {
            if loses_control("OFFSET", &arguments) {
                return true;
            }
            let (changed, anchor) = retain_reference(anchor);
            if changed {
                if let Some(anchor) = anchor {
                    let args =
                        std::iter::once(anchor.as_str()).chain(arguments.into_iter().skip(1));
                    retained.push(format!("OFFSET({})", args.collect::<Vec<_>>().join(",")));
                }
                return true;
            }
        }
        if let Some((start, arguments)) = index_title_arguments(area)
            && let Some(anchor) = arguments.first()
        {
            if loses_control("INDEX", &arguments) {
                return true;
            }
            let (start_changed, new_start) = start.map_or((false, None), retain_reference);
            if start_changed && new_start.is_none() {
                return true;
            }
            let regions = index_reference_members(anchor);
            let mut changed = false;
            let mut members = Vec::new();
            let mut deleted = Vec::new();
            for (index, region) in regions.into_iter().enumerate() {
                let (updated, region) = retain_reference(region);
                changed |= updated;
                if let Some(region) = region {
                    members.push(region);
                } else {
                    deleted.push(index + 1);
                }
            }
            if changed || start_changed {
                let mut arguments = arguments.into_iter().map(str::to_owned).collect::<Vec<_>>();
                if !deleted.is_empty() {
                    let selection = arguments.get(3).map_or("", String::as_str);
                    let Some(selection) = remap_index_area_argument(selection, &deleted) else {
                        return true;
                    };
                    if let Some(area_arg) = arguments.get_mut(3) {
                        *area_arg = selection;
                    }
                }
                arguments[0] = match members.as_slice() {
                    [] => return true,
                    [member] => member.clone(),
                    _ => format!("({})", members.join(",")),
                };
                let index = format!("INDEX({})", arguments.join(","));
                retained.push(match new_start {
                    Some(start) => format!("{start}:{index}"),
                    None => index,
                });
                return true;
            }
        }
        if let Some(reference) = print_name_reference(area, sheet)
            && let Some(definition) = print_name_definition(definitions, reference)
        {
            let start = retained.len();
            let formula = definition.text();
            let formula = formula.trim();
            let mut changed = false;
            for member in defined_areas(formula.strip_prefix('=').unwrap_or(formula)) {
                changed |= retain_regions(
                    member,
                    sheet,
                    definitions,
                    depth + 1,
                    retained,
                    deleted_sheet,
                );
            }
            if changed {
                return true;
            }
            // Keep references to unaffected names, including dynamic definitions.
            retained.truncate(start);
        }
        retained.push(area.to_owned());
        false
    }

    let Some(names) = book.child_ns("definedNames", NS) else {
        return Some(value.to_owned());
    };
    let definitions = print_name_definitions(names, index);
    let mut areas = Vec::new();
    let trimmed = value.trim();
    let mut changed = false;
    for area in defined_areas(trimmed.strip_prefix('=').unwrap_or(trimmed)) {
        changed |= retain_regions(area, sheet, &definitions, 0, &mut areas, deleted_sheet);
    }
    if deleted_sheet.is_some() && !changed {
        return Some(value.to_owned());
    }
    (!areas.is_empty()).then(|| areas.join(","))
}

const OMITTED_INDEX_AREA: i64 = i32::MIN as i64;

fn remap_index_area_argument(selection: &str, deleted: &[usize]) -> Option<String> {
    let fixed = if selection.is_empty() {
        Some(1)
    } else {
        let literal = |term: &str| {
            Some((
                print_number_literal(term).or_else(|| print_boolean(term))?,
                false,
            ))
        };
        evaluate_print_expression(
            selection,
            0,
            None,
            &PrintExpressionSource {
                number: &literal,
                sheets: &[],
            },
        )
        .and_then(|(value, _)| integer_print_dimension(value))
        .and_then(|index| usize::try_from(index).ok())
    };
    if let Some(index) = fixed {
        return (index > 0 && !deleted.contains(&index)).then(|| {
            (index - deleted.iter().filter(|&&deleted| deleted < index).count()).to_string()
        });
    }
    let deleted_choices = deleted
        .iter()
        .map(|index| format!("({selection})={index}"))
        .collect::<Vec<_>>();
    let removed_before = deleted
        .iter()
        .map(|index| format!("IF(({selection})>{index},1,0)"))
        .collect::<Vec<_>>();
    let condition = if deleted_choices.len() == 1 {
        deleted_choices.into_iter().next()?
    } else {
        format!("OR({})", deleted_choices.join(","))
    };
    Some(format!(
        "IF({condition},{OMITTED_INDEX_AREA},({selection})-SUM({}))",
        removed_before.join(",")
    ))
}

pub(super) fn print_function_arguments<'a>(value: &'a str, function: &str) -> Option<Vec<&'a str>> {
    let (name, arguments) = value.trim().split_once('(')?;
    if !name.trim().eq_ignore_ascii_case(function) {
        return None;
    }
    Some(defined_areas(arguments.strip_suffix(')')?))
}

fn absolute_print_reference(reference: &str, region: PrintRegion) -> bool {
    reference.split(':').all(|part| {
        let Some(part) = part.strip_prefix('$') else {
            return false;
        };
        match region {
            PrintRegion::Cells(_) => part.split_once('$').is_some_and(|(column, row)| {
                column.bytes().all(|c| c.is_ascii_alphabetic())
                    && row.bytes().all(|c| c.is_ascii_digit())
            }),
            _ => !part.contains('$'),
        }
    })
}

fn absolute_sheet_print_region(sheet: &str, value: &str) -> Option<PrintRegion> {
    let reference = local_print_reference(value, sheet)?;
    if let Some(cells) = range(reference) {
        let region = PrintRegion::Cells(cells);
        return absolute_print_reference(reference, region).then_some(region);
    }
    let regions = print_areas(reference).ok()?;
    let [region] = regions.as_slice() else {
        return None;
    };
    absolute_print_reference(reference, *region).then_some(*region)
}

fn print_dimension_terms(value: &str) -> Option<Vec<(char, &str)>> {
    let mut terms = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut start = 0;
    let mut sign = '+';
    let mut has_operand = false;
    for (index, character) in value.char_indices() {
        if print_quoted(&mut quote, character) {
            has_operand = true;
            continue;
        }
        match character {
            '(' => {
                depth += 1;
                has_operand = true;
            }
            ')' => depth = depth.checked_sub(1)?,
            '+' | '-'
                if depth == 0
                    && has_operand
                    && value[start..index]
                        .strip_suffix(['e', 'E'])
                        .is_some_and(|mantissa| {
                            let mantissa = mantissa.trim_start_matches(|ch: char| {
                                ch.is_whitespace() || matches!(ch, '+' | '-')
                            });
                            mantissa
                                .bytes()
                                .all(|byte| byte.is_ascii_digit() || byte == b'.')
                                && print_number_literal(mantissa).is_some()
                        }) => {}
            '+' | '-' | '*' | '/' | '^' if depth == 0 => {
                if !has_operand {
                    if matches!(character, '*' | '/' | '^') {
                        return None;
                    }
                    continue;
                }
                terms.push((sign, value[start..index].trim()));
                sign = character;
                start = index + 1;
                has_operand = false;
            }
            _ if !character.is_whitespace() => has_operand = true,
            _ => {}
        }
    }
    let term = value[start..].trim();
    if quote.is_some() || depth != 0 || !has_operand {
        return None;
    }
    terms.push((sign, term));
    Some(terms)
}

fn print_number_literal(term: &str) -> Option<f64> {
    if !term.starts_with(|ch: char| ch.is_ascii_digit() || ch == '.') {
        return None;
    }
    let number = term.parse::<f64>().ok()?;
    number.is_finite().then_some(number)
}

fn static_print_term(sheet: &str, term: &str) -> Option<f64> {
    print_number_literal(term)
        .or_else(|| print_boolean(term))
        .or_else(|| {
            let (name, reference) = term.split_once('(')?;
            Some(static_print_reference_number(sheet, name.trim(), reference)? as f64)
        })
}

fn print_boolean(term: &str) -> Option<f64> {
    match term.to_ascii_uppercase().as_str() {
        "TRUE" | "TRUE()" => Some(1.),
        "FALSE" | "FALSE()" => Some(0.),
        _ => None,
    }
}

fn static_print_expression(sheet: &str, input: &str) -> Option<i64> {
    let (value, _) = evaluate_print_expression(
        input,
        0,
        None,
        &PrintExpressionSource {
            number: &|term| Some((static_print_term(sheet, term)?, false)),
            sheets: &[],
        },
    )?;
    integer_print_dimension(value)
}

fn integer_print_dimension(value: f64) -> Option<i64> {
    (value.fract() == 0. && (i64::MIN as f64..i64::MAX as f64).contains(&value))
        .then_some(value as i64)
}

const PRINT_EXPRESSION_GROUP_LIMIT: usize = 32;

fn print_expression_group(term: &str) -> Option<&str> {
    term.strip_prefix('(')?.strip_suffix(')')
}

fn without_outer_print_groups(mut formula: &str) -> &str {
    formula = formula.trim();
    while let Some(inner) = print_expression_group(formula) {
        if print_dimension_terms(formula).is_none_or(|terms| terms.as_slice() != [('+', formula)]) {
            break;
        }
        formula = inner.trim();
    }
    formula
}

fn print_operand(term: &str) -> (&str, &str, usize) {
    let operand = term.trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, '+' | '-'));
    let prefix = &term[..term.len() - operand.len()];
    let mut operand = operand;
    let mut percentages = 0;
    while let Some(value) = operand.strip_suffix('%') {
        operand = value.trim_end();
        percentages += 1;
    }
    (prefix, operand, percentages)
}

#[derive(Clone, Copy)]
enum PrintAggregate {
    Sum,
    Average,
    Product,
    Median,
    Extreme(fn(f64, f64) -> f64),
}

fn print_aggregate(term: &str) -> Option<(&str, &str, PrintAggregate)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    let aggregate = match name.trim().to_ascii_uppercase().as_str() {
        "SUM" => PrintAggregate::Sum,
        "AVERAGE" => PrintAggregate::Average,
        "PRODUCT" => PrintAggregate::Product,
        "MEDIAN" => PrintAggregate::Median,
        "MIN" => PrintAggregate::Extreme(f64::min),
        "MAX" => PrintAggregate::Extreme(f64::max),
        _ => return None,
    };
    Some((name, arguments, aggregate))
}

enum PrintScalar {
    Multiple { ceiling: bool, allow_mode: bool },
    Unary(fn(f64) -> f64),
    Binary(fn(f64, f64) -> Option<f64>),
    Round(ironcalc_base::Rounding, Option<f64>),
}

fn print_scalar(term: &str) -> Option<(&str, &str, PrintScalar)> {
    use ironcalc_base::Rounding;
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    let name = name.trim();
    let function = match name.to_ascii_uppercase().as_str() {
        "CEILING.MATH" | "_XLFN.CEILING.MATH" | "FLOOR.MATH" | "_XLFN.FLOOR.MATH"
        | "CEILING.PRECISE" | "_XLFN.CEILING.PRECISE" | "FLOOR.PRECISE" | "_XLFN.FLOOR.PRECISE"
        | "ISO.CEILING" | "_XLFN.ISO.CEILING" => {
            let upper = name.to_ascii_uppercase();
            PrintScalar::Multiple {
                ceiling: upper.contains("CEILING"),
                allow_mode: upper.ends_with(".MATH"),
            }
        }
        "ABS" => PrintScalar::Unary(f64::abs),
        "INT" => PrintScalar::Unary(f64::floor),
        "SIGN" => PrintScalar::Unary(|value| if value == 0. { 0. } else { value.signum() }),
        "SQRT" => PrintScalar::Unary(f64::sqrt),
        "POWER" => PrintScalar::Binary(|base, exponent| ironcalc_base::power(base, exponent).ok()),
        "MOD" => PrintScalar::Binary(|value, divisor| {
            (divisor != 0.).then(|| value - divisor * (value / divisor).floor())
        }),
        "ROUND" => PrintScalar::Round(Rounding::Nearest, None),
        "ROUNDUP" => PrintScalar::Round(Rounding::AwayFromZero, None),
        "ROUNDDOWN" => PrintScalar::Round(Rounding::TowardZero, None),
        "TRUNC" => PrintScalar::Round(Rounding::TowardZero, Some(0.)),
        "FLOOR" => PrintScalar::Binary(|value, step| {
            print_round_to_multiple(value, step, f64::floor, false)
        }),
        "CEILING" | "_XLFN.CEILING" => {
            PrintScalar::Binary(|value, step| print_round_to_multiple(value, step, f64::ceil, true))
        }
        _ => return None,
    };
    Some((name, arguments, function))
}

fn print_round_to_multiple(
    value: f64,
    step: f64,
    round: fn(f64) -> f64,
    allow_zero_step: bool,
) -> Option<f64> {
    if step == 0. {
        return (allow_zero_step || value == 0.).then_some(0.);
    }
    if step < 0. && value > 0. {
        return None;
    }
    let ratio = ironcalc_base::number_format::to_excel_precision(value / step, 15);
    Some(round(ratio) * step)
}

fn print_comparison(value: &str) -> Option<(&str, &str, &str)> {
    let mut depth = 0usize;
    let mut quote = None;
    for (index, ch) in value.char_indices() {
        if print_quoted(&mut quote, ch) {
            continue;
        }
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            '=' | '<' | '>' if depth == 0 => {
                let suffix = &value[index..];
                let length = if ["<=", ">=", "<>"].iter().any(|op| suffix.starts_with(op)) {
                    2
                } else {
                    1
                };
                return Some((&value[..index], &suffix[..length], &suffix[length..]));
            }
            _ => {}
        }
    }
    None
}

fn print_text_literal(term: &str) -> Option<String> {
    let mut characters = term.trim().strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut text = String::new();
    while let Some(ch) = characters.next() {
        if ch == '"' && characters.next() != Some('"') {
            return None;
        }
        text.push(ch);
    }
    Some(text)
}

fn print_concatenation_parts(value: &str) -> Option<Vec<&str>> {
    let mut quote = None;
    let mut depth = 0usize;
    let mut start = 0;
    let mut parts = Vec::new();
    for (index, ch) in value.char_indices() {
        if print_quoted(&mut quote, ch) {
            continue;
        }
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            '&' if depth == 0 => {
                parts.push(value[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    if parts.is_empty() || quote.is_some() || depth != 0 {
        return None;
    }
    parts.push(value[start..].trim());
    Some(parts)
}

struct PrintExpressionSource<'a> {
    number: &'a dyn Fn(&str) -> Option<(f64, bool)>,
    sheets: &'a [Sheet],
}

impl<'a> PrintExpressionSource<'a> {
    fn region(&self, current: &'a Sheet, reference: &str) -> Option<(&'a Sheet, PrintRegion)> {
        absolute_sheet_print_region(&current.name, reference)
            .map(|region| (current, region))
            .or_else(|| {
                reference.rsplit_once('!')?;
                self.sheets.iter().find_map(|sheet| {
                    absolute_sheet_print_region(&sheet.name, reference)
                        .map(|region| (sheet, region))
                })
            })
    }
}

fn print_comparison_cell<'a>(
    sheet: &'a Sheet,
    term: &str,
    source: &PrintExpressionSource<'a>,
) -> Option<Option<&'a Cell>> {
    let (sheet, PrintRegion::Cells((row, col, last_row, last_col))) =
        source.region(sheet, term.trim())?
    else {
        return None;
    };
    ((row, col) == (last_row, last_col)).then(|| sheet.cell(row, col))
}

#[derive(Clone, Copy)]
enum PrintLogic {
    If,
    Ifs,
    IfNa,
    IfError,
    And,
    Or,
    Not,
    IsBlank,
    IsNumber,
    IsText,
    IsLogical,
    IsError,
    IsNa,
    IsErr,
}

fn print_logic(term: &str) -> Option<(&str, &str, PrintLogic)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    let function = match name.trim().to_ascii_uppercase().as_str() {
        "IF" => PrintLogic::If,
        "IFS" | "_XLFN.IFS" => PrintLogic::Ifs,
        "IFNA" | "_XLFN.IFNA" => PrintLogic::IfNa,
        "IFERROR" | "_XLFN.IFERROR" => PrintLogic::IfError,
        "AND" => PrintLogic::And,
        "OR" => PrintLogic::Or,
        "NOT" => PrintLogic::Not,
        "ISBLANK" => PrintLogic::IsBlank,
        "ISNUMBER" => PrintLogic::IsNumber,
        "ISTEXT" => PrintLogic::IsText,
        "ISLOGICAL" => PrintLogic::IsLogical,
        "ISERROR" => PrintLogic::IsError,
        "ISNA" => PrintLogic::IsNa,
        "ISERR" => PrintLogic::IsErr,
        _ => return None,
    };
    Some((name, arguments, function))
}

fn print_region_cells(sheet: &Sheet, region: PrintRegion) -> impl Iterator<Item = &Cell> {
    print_cells_with_position(sheet, region.bounds((1_048_576, 16_384))).map(|(_, _, cell)| cell)
}

fn print_cells_with_position(
    sheet: &Sheet,
    (top, left, bottom, right): PrintArea,
) -> impl Iterator<Item = (u32, u32, &Cell)> {
    sheet.cells.iter().filter_map(move |(address, cell)| {
        let (row, col) = parse_address(address)?;
        ((top..=bottom).contains(&row) && (left..=right).contains(&col)).then_some((row, col, cell))
    })
}

fn print_conditional_aggregate(term: &str) -> Option<(&str, &str)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    let name = name.trim();
    [
        "COUNTIF", "SUMIF", "AVERAGEIF", "COUNTIFS", "SUMIFS", "AVERAGEIFS",
        "MINIFS", "MAXIFS", "_xlfn.MINIFS", "_xlfn.MAXIFS",
    ]
        .iter()
        .any(|function| name.eq_ignore_ascii_case(function))
        .then_some((name, arguments))
}

// Keep only offsets whose result differs from an entirely empty row/column.
// This includes empty intersections of whole-column ranges without allocating
// a bitmap for every possible worksheet cell.
fn print_multiple_criteria(
    name: &str,
    arguments: &[&str],
    depth: usize,
    sheet: &Sheet,
    leaf: &PrintExpressionSource<'_>,
    error: &std::cell::Cell<Option<ironcalc_base::expressions::token::Error>>,
) -> Option<f64> {
    use ironcalc_base::{cell::CellValue, expressions::token::Error};
    use std::collections::HashSet;
    let locale = ironcalc_base::locale::get_locale("en").ok()?;
    let (values, pairs) = if name.eq_ignore_ascii_case("COUNTIFS") {
        (None, arguments)
    } else {
        let (reference, pairs) = arguments.split_first()?;
        (Some(leaf.region(sheet, reference)?), pairs)
    };
    if pairs.is_empty() || pairs.len() % 2 != 0 || pairs.len() > 254 {
        return None;
    }
    let dimensions = |region: PrintRegion| {
        let (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
        (bottom - top + 1, right - left + 1)
    };
    let mut shape = values.map(|(_, region)| dimensions(region));
    let mut default = true;
    let mut exceptions = HashSet::new();
    for pair in pairs.chunks_exact(2) {
        let (source, region) = leaf.region(sheet, pair[0])?;
        if *shape.get_or_insert(dimensions(region)) != dimensions(region) {
            error.set(Some(Error::VALUE));
            return None;
        }
        let criterion = match checked_print_value(pair[1], depth + 1, Some(sheet), leaf)?.0 {
            Ok(CellValue::None) => CellValue::Number(0.),
            Ok(value) => value,
            Err(cause) => {
                error.set(Some(cause));
                return None;
            }
        };
        let bounds = region.bounds((1_048_576, 16_384));
        ironcalc_base::with_cell_criterion(criterion, locale, |matches| {
            let empty = matches(Ok(CellValue::None));
            if empty {
                // Implicit blanks pass this condition. Exclude explicit failures.
                for (row, col, cell) in print_cells_with_position(source, bounds) {
                    if !matches(print_cell_value(cell)) {
                        let offset = (row - bounds.0, col - bounds.1);
                        if default {
                            exceptions.insert(offset);
                        } else {
                            exceptions.remove(&offset);
                        }
                    }
                }
            } else {
                // Only stored cells can survive this intersection.
                exceptions = print_cells_with_position(source, bounds)
                    .filter_map(|(row, col, cell)| {
                        let offset = (row - bounds.0, col - bounds.1);
                        (default != exceptions.contains(&offset) && matches(print_cell_value(cell)))
                            .then_some(offset)
                    }).collect();
                default = false;
            }
        });
    }
    let Some((source, region)) = values else {
        let (rows, columns) = shape?;
        let n = exceptions.len() as f64;
        return Some(if default { f64::from(rows) * f64::from(columns) - n } else { n });
    };
    let bounds = region.bounds((1_048_576, 16_384));
    let extremum = match name.to_ascii_uppercase().as_str() {
        "MINIFS" | "_XLFN.MINIFS" => Some(f64::min as fn(f64, f64) -> f64),
        "MAXIFS" | "_XLFN.MAXIFS" => Some(f64::max as fn(f64, f64) -> f64),
        _ => None,
    };
    let mut best = None;
    let mut total = ironcalc_base::ScaledSum::ZERO;
    let mut count = 0_u64;
    for (row, col, cell) in print_cells_with_position(source, bounds) {
        if default == exceptions.contains(&(row - bounds.0, col - bounds.1)) {
            continue;
        }
        match print_cell_value(cell) {
            Ok(CellValue::Number(value)) => {
                if let Some(select) = extremum {
                    best = Some(best.map_or(value, |old| select(old, value)));
                } else {
                    total.add(value);
                }
                count += 1;
            }
            Ok(_) => {}
            Err(cause) => {
                error.set(Some(cause));
                return None;
            }
        }
    }
    if extremum.is_some() {
        return Some(best.unwrap_or(0.));
    }
    let average = name.eq_ignore_ascii_case("AVERAGEIFS");
    if average && count == 0 {
        error.set(Some(Error::DIV));
        return None;
    }
    Some(total.divided_by(if average { count as f64 } else { 1. }))
}

// Dynamic print ranges evaluate stored cell values without IronCalc's AST.
// Match the same nested subtotal rule while ignoring quoted text and sheet names.
pub(crate) fn cell_contains_subtotal(formula: &str) -> bool {
    use ironcalc_base::expressions::{
        lexer::{Lexer, LexerMode},
        token::TokenType,
    };
    if !formula.as_bytes().windows(8).any(|w| w.eq_ignore_ascii_case(b"SUBTOTAL"))
        && !formula.as_bytes().windows(9).any(|w| w.eq_ignore_ascii_case(b"AGGREGATE"))
    {
        return false;
    }
    let mut lexer = Lexer::new(
        formula,
        LexerMode::A1,
        ironcalc_base::locale::get_locale("en").unwrap(),
        ironcalc_base::language::get_language("en").unwrap(),
    );
    loop {
        match lexer.next_token() {
            TokenType::Ident(name) if (name.eq_ignore_ascii_case("SUBTOTAL")
                || name.eq_ignore_ascii_case("AGGREGATE")
                || name.eq_ignore_ascii_case("_xlfn.AGGREGATE"))
                && matches!(lexer.peek_token(), TokenType::LeftParenthesis) => return true,
            TokenType::EOF | TokenType::Illegal(_) => return false,
            _ => {}
        }
    }
}

fn print_subtotal(term: &str) -> Option<(&str, &str)> {
    let (name, arguments) = term.trim().strip_suffix(')')?.split_once('(')?;
    ["SUBTOTAL", "AGGREGATE", "_xlfn.AGGREGATE"]
        .iter()
        .any(|function| name.trim().eq_ignore_ascii_case(function))
        .then_some((name, arguments))
}

fn print_order_statistic(
    mode: i32,
    mut values: Vec<f64>,
    k: f64,
) -> std::result::Result<f64, ironcalc_base::expressions::token::Error> {
    use ironcalc_base::expressions::token::Error;
    if mode == 113 {
        // Equal frequencies are resolved in reference order.
        let mut counts = std::collections::HashMap::new();
        for &v in &values {
            *counts.entry(v.to_bits()).or_insert(0usize) += 1;
        }
        let max = counts.values().copied().max().unwrap_or(0);
        if max < 2 {
            return Err(Error::NA);
        }
        return values.into_iter().find(|v| counts[&v.to_bits()] == max).ok_or(Error::NA);
    }
    if values.is_empty() || !k.is_finite() {
        return Err(Error::NUM);
    }
    let n = values.len() as f64;
    let rank = match mode {
        112 => (n - 1.) / 2.,
        114 => n - k.trunc(),
        115 => k.trunc() - 1.,
        116 => k * (n - 1.),
        117 => k.trunc() / 4. * (n - 1.),
        118 => k * (n + 1.) - 1.,
        119 => k.trunc() / 4. * (n + 1.) - 1.,
        _ => return Err(Error::VALUE),
    };
    if !(0.0..=n - 1.).contains(&rank)
        || mode == 116 && !(0.0..=1.0).contains(&k)
        || mode == 117 && !(0.0..=4.0).contains(&k.trunc())
    {
        return Err(Error::NUM);
    }
    values.sort_unstable_by(f64::total_cmp);
    let low = values[rank.floor() as usize];
    let high = values[rank.ceil() as usize];
    Ok(low * (1. - rank.fract()) + high * rank.fract())
}

fn print_match(term: &str) -> Option<(&str, &str)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    ["MATCH", "LOOKUP", "XMATCH", "_xlfn.XMATCH"]
        .iter().any(|candidate| name.trim().eq_ignore_ascii_case(candidate))
        .then_some((name.trim(), arguments))
}

fn print_value_lookup(term: &str) -> Option<(&str, &str)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    ["INDEX", "HLOOKUP", "VLOOKUP"]
        .into_iter()
        .any(|candidate| name.trim().eq_ignore_ascii_case(candidate))
        .then_some((name, arguments))
}

fn print_cell_value(
    cell: &Cell,
) -> std::result::Result<ironcalc_base::cell::CellValue, ironcalc_base::expressions::token::Error> {
    use ironcalc_base::{
        cell::CellValue,
        expressions::token::{Error, get_error_by_english_name},
    };
    match cell.value_type {
        2 => Ok(CellValue::String(cell.value.clone())),
        4 => Ok(CellValue::Boolean(cell.value.eq_ignore_ascii_case("TRUE"))),
        16 => Err(get_error_by_english_name(&cell.value).unwrap_or(Error::VALUE)),
        _ => Ok(cell.number().map_or(CellValue::None, CellValue::Number)),
    }
}

fn print_error_value(term: &str) -> Option<ironcalc_base::expressions::token::Error> {
    use ironcalc_base::expressions::token::{Error, get_error_by_english_name};
    let term = term.trim();
    if term.eq_ignore_ascii_case("NA()") {
        Some(Error::NA)
    } else {
        get_error_by_english_name(term)
    }
}

fn print_text_function(term: &str) -> Option<(&str, &str)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    let name = name.trim();
    (name.eq_ignore_ascii_case("LEN") || name.eq_ignore_ascii_case("EXACT"))
        .then_some((name, arguments))
}

fn print_slice_function(term: &str) -> Option<(&str, &str)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    let name = name.trim();
    ["LEFT", "RIGHT", "MID"]
        .iter()
        .any(|function| name.eq_ignore_ascii_case(function))
        .then_some((name, arguments))
}

fn print_replace_function(term: &str) -> Option<(&str, &str)> {
    let (name, arguments) = term.strip_suffix(')')?.split_once('(')?;
    let name = name.trim();
    name.eq_ignore_ascii_case("REPLACE")
        .then_some((name, arguments))
}

fn print_value_text(value: ironcalc_base::cell::CellValue) -> String {
    use ironcalc_base::cell::CellValue;
    match value {
        CellValue::String(value) => value,
        CellValue::Number(value) => value.to_string(),
        CellValue::Boolean(value) => (if value { "TRUE" } else { "FALSE" }).into(),
        CellValue::None => String::new(),
    }
}

fn print_scalar_value(
    term: &str,
    depth: usize,
    sheet: Option<&Sheet>,
    leaf: &PrintExpressionSource<'_>,
) -> Option<(ironcalc_base::cell::CellValue, bool)> {
    use ironcalc_base::cell::CellValue;
    if depth > PRINT_EXPRESSION_GROUP_LIMIT {
        return None;
    }
    let term = term.trim();
    if let Some(parts) = print_concatenation_parts(term) {
        let mut text = String::new();
        let mut dynamic = false;
        for part in parts {
            let (value, dependent) = print_scalar_value(part, depth + 1, sheet, leaf)?;
            dynamic |= dependent;
            text.push_str(&print_value_text(value));
        }
        return Some((CellValue::String(text), dynamic));
    }
    if let Some(group) = print_expression_group(term)
        && let Some(value) = print_scalar_value(group, depth + 1, sheet, leaf)
    {
        return Some(value);
    }
    if let Some((_, arguments)) = print_replace_function(term) {
        let arguments = defined_areas(arguments);
        let [source, start, length, replacement] = arguments.as_slice() else {
            return None;
        };
        let evaluate = |argument| print_scalar_value(argument, depth + 1, sheet, leaf);
        let (source, source_dynamic) = evaluate(source)?;
        let (start, start_dynamic) = evaluate(start)?;
        let (length, length_dynamic) = evaluate(length)?;
        let (replacement, replacement_dynamic) = evaluate(replacement)?;
        let number = |value| match value {
            CellValue::Number(value) => Some(value),
            CellValue::Boolean(value) => Some(if value { 1. } else { 0. }),
            CellValue::None => Some(0.),
            CellValue::String(text) => print_number_literal(&text),
        };
        let (start, length) = (number(start)?, number(length)?);
        if !(start >= 1. && length >= 0.) {
            return None;
        }
        let source = print_value_text(source);
        let mut boundaries = source.char_indices().map(|(byte, _)| byte);
        let first = boundaries.nth(start as usize - 1).unwrap_or(source.len());
        let last = if length < 1. {
            first
        } else {
            boundaries.nth(length as usize - 1).unwrap_or(source.len())
        };
        let text = format!(
            "{}{}{}",
            &source[..first],
            print_value_text(replacement),
            &source[last..]
        );
        return Some((
            CellValue::String(text),
            source_dynamic || start_dynamic || length_dynamic || replacement_dynamic,
        ));
    }
    if let Some((name, arguments)) = print_slice_function(term) {
        let arguments = defined_areas(arguments);
        let middle = name.eq_ignore_ascii_case("MID");
        let (source, start, length) = match arguments.as_slice() {
            [source, start, length] if middle => (*source, Some(*start), Some(*length)),
            [source, length] if !middle => (*source, None, Some(*length)),
            [source] if !middle => (*source, None, None),
            _ => return None,
        };
        let (source, source_dynamic) = print_scalar_value(source, depth + 1, sheet, leaf)?;
        let text = print_value_text(source);
        let evaluate_number = |argument: Option<&str>| {
            let Some(argument) = argument else {
                return Some((1., false));
            };
            let (value, dynamic) = print_scalar_value(argument, depth + 1, sheet, leaf)?;
            match value {
                CellValue::Number(number) => Some((number, dynamic)),
                CellValue::None => Some((0., dynamic)),
                _ => None,
            }
        };
        let (start, start_dynamic) = evaluate_number(start)?;
        let (length, length_dynamic) = evaluate_number(length)?;
        if start < 1. || length < 0. {
            return None;
        }
        let length = length as usize;
        let skip = if name.eq_ignore_ascii_case("RIGHT") {
            text.chars().count().saturating_sub(length)
        } else {
            start as usize - 1
        };
        let value = text.chars().skip(skip).take(length).collect();
        return Some((
            CellValue::String(value),
            source_dynamic || start_dynamic || length_dynamic,
        ));
    }
    if let Some(text) = print_text_literal(term) {
        return Some((CellValue::String(text), false));
    }
    if let Some((name, arguments)) = print_value_lookup(term)
        && let Some(sheet) = sheet
        && let Some(Ok(value)) = lookup_print_value(name, arguments, depth, sheet, leaf)
    {
        return Some((value, true));
    }
    if let Some(value) = print_boolean(term) {
        return Some((CellValue::Boolean(value != 0.), false));
    }
    if let Some(cell) = sheet.and_then(|sheet| print_comparison_cell(sheet, term, leaf)) {
        let value = cell
            .map(print_cell_value)
            .transpose()
            .ok()?
            .unwrap_or(CellValue::None);
        return Some((value, true));
    }
    let (number, dynamic) = evaluate_print_expression(term, depth, sheet, leaf)?;
    Some((CellValue::Number(number), dynamic))
}

fn lookup_print_index(
    arguments: &str,
    depth: usize,
    sheet: &Sheet,
    leaf: &PrintExpressionSource<'_>,
) -> Option<
    std::result::Result<ironcalc_base::cell::CellValue, ironcalc_base::expressions::token::Error>,
> {
    use ironcalc_base::{cell::CellValue, expressions::token::Error};
    let args = defined_areas(arguments);
    if depth > PRINT_EXPRESSION_GROUP_LIMIT || !(2..=4).contains(&args.len()) {
        return None;
    }
    let (data_sheet, region) = leaf.region(sheet, args[0])?;
    let (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
    let mut dimensions = [0., 0., 1.];
    for (slot, argument) in dimensions.iter_mut().zip(&args[1..]) {
        if argument.is_empty() {
            *slot = 0.;
            continue;
        }
        let (value, _) = checked_print_value(argument, depth + 1, Some(sheet), leaf)?;
        *slot = match value {
            Ok(CellValue::Number(value)) => value.floor(),
            Ok(CellValue::Boolean(value)) => {
                if value {
                    1.
                } else {
                    0.
                }
            }
            Ok(CellValue::None) => 0.,
            Ok(CellValue::String(_)) => return Some(Err(Error::VALUE)),
            Err(error) => return Some(Err(error)),
        };
    }
    let [row, col, area] = dimensions;
    if area != 1. {
        return Some(Err(Error::REF));
    }
    let (row, col) = if args.len() == 2 && top == bottom {
        (0., row)
    } else {
        (row, col)
    };
    if row < 0. || col < 0. {
        return Some(Err(Error::VALUE));
    }
    if (row == 0. && top != bottom) || (col == 0. && left != right) {
        return None;
    }
    if row > f64::from(bottom - top + 1) || col > f64::from(right - left + 1) {
        return Some(Err(Error::REF));
    }
    let row = top + row.max(1.) as u32 - 1;
    let col = left + col.max(1.) as u32 - 1;
    Some(
        data_sheet
            .cell(row, col)
            .map_or(Ok(CellValue::None), print_cell_value),
    )
}

fn lookup_print_match(
    arguments: &str,
    depth: usize,
    sheet: &Sheet,
    leaf: &PrintExpressionSource<'_>,
) -> Option<Option<u32>> {
    let arguments = defined_areas(arguments);
    let (target, reference, mode) = match arguments.as_slice() {
        [target, reference] => (*target, *reference, 1.),
        [target, reference, mode] => {
            let (mode, _) = evaluate_print_expression(mode, depth + 1, Some(sheet), leaf)?;
            (*target, *reference, mode)
        }
        _ => return None,
    };
    if ![-1., 0., 1.].contains(&mode) {
        return None;
    }
    let (target, _) = print_scalar_value(target, depth + 1, Some(sheet), leaf)?;
    let (data_sheet, region) = leaf.region(sheet, reference)?;
    let bounds @ (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
    if top != bottom && left != right {
        return None;
    }
    if matches!(target, ironcalc_base::cell::CellValue::None) {
        return Some(None);
    }
    Some(print_match_position(
        data_sheet,
        bounds,
        top == bottom,
        mode,
        target,
    ))
}

fn print_match_position(
    data_sheet: &Sheet,
    bounds: PrintArea,
    horizontal: bool,
    mode: f64,
    target: ironcalc_base::cell::CellValue,
) -> Option<u32> {
    let (top, left, bottom, right) = bounds;
    if mode == 0. {
        let values =
            print_cells_with_position(data_sheet, bounds).filter_map(|(row, col, cell)| {
                let position = if horizontal {
                    col - left + 1
                } else {
                    row - top + 1
                };
                Some((position, print_cell_value(cell).ok()?))
            });
        ironcalc_base::exact_match_position(target, values)
    } else {
        let length = if horizontal {
            right - left + 1
        } else {
            bottom - top + 1
        };
        ironcalc_base::approximate_match_position(target, length, mode < 0., |offset| {
            let (row, col) = if horizontal {
                (top, left + offset)
            } else {
                (top + offset, left)
            };
            data_sheet
                .cell(row, col)
                .map_or(Ok(ironcalc_base::cell::CellValue::None), print_cell_value)
        })
    }
}

fn lookup_print_value(
    name: &str,
    arguments: &str,
    depth: usize,
    sheet: &Sheet,
    leaf: &PrintExpressionSource<'_>,
) -> Option<
    std::result::Result<ironcalc_base::cell::CellValue, ironcalc_base::expressions::token::Error>,
> {
    use ironcalc_base::{cell::CellValue, expressions::token::Error};
    if name.trim().eq_ignore_ascii_case("INDEX") {
        return lookup_print_index(arguments, depth, sheet, leaf);
    }
    let args = defined_areas(arguments);
    let [target, table, index, mode @ ..] = args.as_slice() else {
        return None;
    };
    if mode.len() > 1 || depth >= PRINT_EXPRESSION_GROUP_LIMIT {
        return None;
    }
    let (target, _) = checked_print_value(target, depth + 1, Some(sheet), leaf)?;
    let target = match target {
        Ok(value) => value,
        Err(error) => return Some(Err(error)),
    };
    let (index, _) = evaluate_print_expression(index, depth + 1, Some(sheet), leaf)?;
    let mode = if let [mode] = mode {
        let (mode, _) = evaluate_print_expression(mode, depth + 1, Some(sheet), leaf)?;
        if mode == 0. { 0. } else { 1. }
    } else {
        1.
    };
    let (data_sheet, region) = leaf.region(sheet, table)?;
    let (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
    let horizontal = name.trim().eq_ignore_ascii_case("HLOOKUP");
    let limit = if horizontal {
        bottom - top + 1
    } else {
        right - left + 1
    };
    let index = index.floor();
    if index < 1. || index > f64::from(limit) {
        return Some(Err(Error::REF));
    }
    let search = if horizontal {
        (top, left, top, right)
    } else {
        (top, left, bottom, left)
    };
    let position = if mode == 0. {
        let length = if horizontal {
            right - left + 1
        } else {
            bottom - top + 1
        };
        let values = print_cells_with_position(data_sheet, search).map(|(row, col, cell)| {
            let position = if horizontal {
                col - left + 1
            } else {
                row - top + 1
            };
            (position, print_cell_value(cell))
        });
        ironcalc_base::exact_table_lookup_position(target, length, values)
    } else {
        print_match_position(data_sheet, search, horizontal, mode, target)
    };
    let Some(position) = position else {
        return Some(Err(Error::NA));
    };
    let index = index as u32;
    let (row, column) = if horizontal {
        (top + index - 1, left + position - 1)
    } else {
        (top + position - 1, left + index - 1)
    };
    Some(
        data_sheet
            .cell(row, column)
            .map_or(Ok(CellValue::None), print_cell_value),
    )
}

fn checked_print_value(
    argument: &str,
    depth: usize,
    sheet: Option<&Sheet>,
    leaf: &PrintExpressionSource<'_>,
) -> Option<(
    std::result::Result<ironcalc_base::cell::CellValue, ironcalc_base::expressions::token::Error>,
    bool,
)> {
    use ironcalc_base::cell::CellValue;
    if depth > PRINT_EXPRESSION_GROUP_LIMIT {
        return None;
    }
    if let Some(inner) = print_expression_group(argument.trim())
        && let Some(value) = checked_print_value(inner, depth + 1, sheet, leaf)
    {
        return Some(value);
    }
    if let Some(error) = print_error_value(argument) {
        return Some((Err(error), false));
    }
    let argument = argument.trim();
    if let Some((name, arguments)) = print_match(argument).or_else(|| print_value_lookup(argument))
        && print_dimension_terms(argument)
            .is_some_and(|terms| terms.as_slice() == [('+', argument)])
        && print_comparison(argument).is_none()
        && print_concatenation_parts(argument).is_none()
    {
        let sheet = sheet?;
        let value = if print_match(argument).is_some() {
            print_position::evaluate(name, arguments, depth, sheet, leaf)?
                .map(|value| CellValue::Number(f64::from(value)))
        } else {
            lookup_print_value(name, arguments, depth, sheet, leaf)?
        };
        return Some((value, true));
    }
    if let Some(cell) = sheet.and_then(|sheet| print_comparison_cell(sheet, argument, leaf)) {
        return Some((cell.map_or(Ok(CellValue::None), print_cell_value), true));
    }
    if let Some((value, dynamic)) = print_scalar_value(argument, depth, sheet, leaf) {
        return Some((Ok(value), dynamic));
    }
    let error = std::cell::Cell::new(None);
    let _ = evaluate_print_arithmetic(argument, depth, sheet, leaf, &error);
    Some((Err(error.into_inner()?), sheet.is_some()))
}

fn evaluate_print_expression(
    value: &str,
    depth: usize,
    sheet: Option<&Sheet>,
    leaf: &PrintExpressionSource<'_>,
) -> Option<(f64, bool)> {
    evaluate_print_arithmetic(value, depth, sheet, leaf, &std::cell::Cell::new(None))
}

fn evaluate_print_arithmetic(
    value: &str,
    depth: usize,
    sheet: Option<&Sheet>,
    leaf: &PrintExpressionSource<'_>,
    error: &std::cell::Cell<Option<ironcalc_base::expressions::token::Error>>,
) -> Option<(f64, bool)> {
    use ironcalc_base::expressions::token::Error;
    if depth > PRINT_EXPRESSION_GROUP_LIMIT {
        return None;
    }
    if let Some(cause) = print_error_value(value) {
        error.set(Some(cause));
        return None;
    }
    if let Some((left, operator, right)) = print_comparison(value) {
        use ironcalc_base::cell::CellValue;
        if print_comparison(right).is_some() {
            return None;
        }
        let (left, dynamic_left) = print_scalar_value(left, depth + 1, sheet, leaf)?;
        let (right, dynamic_right) = print_scalar_value(right, depth + 1, sheet, leaf)?;
        if matches!(left, CellValue::String(_)) || matches!(right, CellValue::String(_)) {
            if !matches!(operator, "=" | "<>") {
                return None;
            }
            let equal = match (left, right) {
                (CellValue::String(left), CellValue::String(right)) => {
                    left.to_lowercase() == right.to_lowercase()
                }
                (CellValue::String(text), CellValue::None)
                | (CellValue::None, CellValue::String(text)) => text.is_empty(),
                _ => false,
            };
            let result = equal == (operator == "=");
            return Some((if result { 1. } else { 0. }, dynamic_left || dynamic_right));
        }
        let numeric = |value| match value {
            CellValue::Number(value) => value,
            CellValue::Boolean(true) => 1.,
            CellValue::Boolean(false) | CellValue::None => 0.,
            CellValue::String(_) => unreachable!("text comparison already handled"),
        };
        let (left, right) = (numeric(left), numeric(right));
        let result = match operator {
            "=" => left == right,
            "<>" => left != right,
            "<" => left < right,
            ">" => left > right,
            "<=" => left <= right,
            _ => left >= right,
        };
        return Some((if result { 1. } else { 0. }, dynamic_left || dynamic_right));
    }
    let mut total = 0.;
    let mut product = 0.;
    let mut factor = 0.;
    let mut product_operator = '+';
    let apply_factor = |product: f64, factor: f64, operator| {
        let result = match operator {
            '*' => product * factor,
            '/' if factor == 0. => {
                error.set(Some(Error::DIV));
                return None;
            }
            '/' => product / factor,
            _ => factor,
        };
        if result.is_finite() {
            Some(result)
        } else {
            error.set(Some(Error::NUM));
            None
        }
    };
    let mut sign = 1.;
    let mut dynamic = false;
    for (operator, term) in print_dimension_terms(value)? {
        let (prefix, term, percentages) = print_operand(term);
        let (number, depends_on_values) = if let Some(inner) = print_expression_group(term) {
            evaluate_print_arithmetic(inner, depth + 1, sheet, leaf, error)?
        } else if let Some((name, arguments)) = print_value_lookup(term) {
            use ironcalc_base::cell::CellValue;
            let value = lookup_print_value(name, arguments, depth, sheet?, leaf)?
                .inspect_err(|cause| error.set(Some(cause.clone())))
                .ok()?;
            let number = match value {
                CellValue::Number(number) => number,
                CellValue::Boolean(true) => 1.,
                CellValue::Boolean(false) | CellValue::None => 0.,
                CellValue::String(_) => return None,
            };
            (number, true)
        } else if let Some((name, arguments)) = print_match(term) {
            let position = print_position::evaluate(name, arguments, depth, sheet?, leaf)?
                .map_err(|cause| error.set(Some(cause))).ok()?;
            (f64::from(position), true)
        } else if let Some((name, arguments)) = print_subtotal(term) {
            let sheet = sheet?;
            let arguments = defined_areas(arguments);
            let [mode, references @ ..] = arguments.as_slice() else {
                return None;
            };
            if references.is_empty() || references.len() > 254 {
                return None;
            }
            let (mode, _) = evaluate_print_arithmetic(mode, depth + 1, Some(sheet), leaf, error)?;
            let mode = mode.trunc() as i32;
            let aggregate = !name.trim().eq_ignore_ascii_case("SUBTOTAL");
            let mut k = 0.;
            let (mode, options, references) = if aggregate {
                let [options, inputs @ ..] = references else {
                    error.set(Some(Error::VALUE));
                    return None;
                };
                let options = evaluate_print_arithmetic(options, depth + 1, Some(sheet), leaf, error)?.0.trunc() as i32;
                if !(0..=7).contains(&options) || !(1..=19).contains(&mode) || inputs.is_empty() {
                    error.set(Some(Error::VALUE));
                    return None;
                }
                let inputs = if mode >= 14 {
                    if inputs.len() != 2 {
                        error.set(Some(Error::VALUE));
                        return None;
                    }
                    k = evaluate_print_arithmetic(inputs[1], depth + 1, Some(sheet), leaf, error)?.0;
                    &inputs[..1]
                } else {
                    inputs
                };
                (mode + 100, options, inputs)
            } else {
                match mode {
                    1..=11 => (mode + 100, 0, references),
                    101..=111 => (mode, 1, references),
                    _ => {
                        error.set(Some(Error::VALUE));
                        return None;
                    }
                }
            };
            let skip_hidden = options & 1 != 0;
            let skip_errors = options & 2 != 0;
            let skip_nested = options & 4 == 0;
            let mut numbers = Vec::new();
            let mut total = ironcalc_base::ScaledSum::ZERO;
            let mut product = ironcalc_base::ScaledProduct::ONE;
            let mut dispersion = ironcalc_base::ScaledDispersion::default();
            let mut extreme: Option<f64> = None;
            let mut count = 0u64;
            let mut include = |value: f64| match mode {
                101 | 109 => total.add(value),
                104 => extreme = Some(extreme.map_or(value, |old| value.max(old))),
                105 => extreme = Some(extreme.map_or(value, |old| value.min(old))),
                106 => product.multiply(ironcalc_base::ScaledProduct::from_value(value)),
                107 | 108 | 110 | 111 => dispersion.add(value),
                112..=119 => numbers.push(value),
                _ => {}
            };
            let nested_subtotal = |formula: &str| {
                let formula = without_outer_print_groups(formula);
                print_subtotal(formula).is_some()
                    && print_dimension_terms(formula).is_some_and(|terms| terms.len() == 1)
                    && print_comparison(formula).is_none()
                    && print_concatenation_parts(formula).is_none()
            };
            for reference in references {
                let Some((data_sheet, region)) =
                    leaf.region(sheet, without_outer_print_groups(reference))
                else {
                    use ironcalc_base::cell::CellValue;
                    if reference.is_empty() || skip_nested && nested_subtotal(reference) {
                        continue;
                    }
                    let (value, _) = checked_print_value(reference, depth + 1, Some(sheet), leaf)?;
                    match value {
                        Ok(CellValue::None) => {}
                        Err(_) if skip_errors => {}
                        _ if mode == 103 => count += 1,
                        Ok(CellValue::Number(value)) => {
                            count += 1;
                            include(value);
                        }
                        Err(cause) if mode != 102 => {
                            error.set(Some(cause));
                            return None;
                        }
                        _ => {}
                    }
                    continue;
                };
                let bounds = region.bounds((1_048_576, 16_384));
                let cells = print_cells_with_position(data_sheet, bounds);
                // Sheet addresses are stored as text. MODE needs row-major order
                // for ties, while the other totals can stream sparse cells.
                let cells: Box<dyn Iterator<Item = _> + '_> = if mode == 113 {
                    let mut ordered: Vec<_> = cells.collect();
                    ordered.sort_unstable_by_key(|&(r, c, _)| (r, c));
                    Box::new(ordered.into_iter())
                } else {
                    Box::new(cells)
                };
                for (row, _, cell) in cells {
                    if data_sheet.row_hidden(row)
                        && (skip_hidden || data_sheet.filtered_print_rows.contains(&row))
                        || skip_nested && cell.input.strip_prefix('=').is_some_and(cell_contains_subtotal)
                    {
                        continue;
                    }
                    if skip_errors && cell.value_type == 16 {
                        continue;
                    }
                    if mode == 103 {
                        count += u64::from(!cell.input.is_empty() || !cell.value.is_empty());
                        continue;
                    }
                    if mode != 102
                        && cell.value_type == 16
                        && let Err(cause) = print_cell_value(cell)
                    {
                        error.set(Some(cause));
                        return None;
                    }
                    let Some(value) = cell.number() else {
                        continue;
                    };
                    count += 1;
                    include(value);
                }
            }
            let value = match mode {
                101 if count > 0 => total.divided_by(count as f64),
                101 => {
                    error.set(Some(Error::DIV));
                    return None;
                }
                102 | 103 => count as f64,
                104 | 105 => extreme.unwrap_or(0.),
                106 if count == 0 => 0.,
                106 => product.value(),
                109 => total.divided_by(1.),
                107 | 110 if count < 2 => {
                    error.set(Some(Error::DIV));
                    return None;
                }
                108 | 111 if count == 0 => {
                    error.set(Some(Error::DIV));
                    return None;
                }
                112..=119 => print_order_statistic(mode, numbers, k)
                    .map_err(|cause| error.set(Some(cause))).ok()?,
                _ => dispersion.result(matches!(mode, 107 | 110), matches!(mode, 107 | 108)),
            };
            (value, true)
        } else if let Some((name, arguments)) = print_conditional_aggregate(term) {
            use ironcalc_base::cell::CellValue;
            let sheet = sheet?;
            let arguments = defined_areas(arguments);
            if name.ends_with(['S', 's']) {
                (print_multiple_criteria(name, &arguments, depth, sheet, leaf, error)?, true)
            } else {
                let count_only = name.eq_ignore_ascii_case("COUNTIF");
                let average = name.eq_ignore_ascii_case("AVERAGEIF");
                let (reference, criterion, value_range) = match arguments.as_slice() {
                    [reference, criterion] => (*reference, *criterion, None),
                    [reference, criterion, value_range] if !count_only => {
                        (*reference, *criterion, Some(*value_range))
                    }
                    _ => return None,
                };
                let (criteria_sheet, region) = leaf.region(sheet, reference)?;
                let (criterion, _) = checked_print_value(criterion, depth + 1, Some(sheet), leaf)?;
                let criterion = match criterion {
                    Ok(CellValue::None) => CellValue::Number(0.),
                    Ok(value) => value,
                    Err(cause) => {
                        error.set(Some(cause));
                        return None;
                    }
                };
                let (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
                let locale = ironcalc_base::locale::get_locale("en").ok()?;
                let value = if !count_only {
                    let (value_sheet, value_top, value_left) = if let Some(reference) = value_range {
                        let (value_sheet, region) = leaf.region(sheet, reference)?;
                        let (row, col, _, _) = region.bounds((1_048_576, 16_384));
                        (value_sheet, row, col)
                    } else {
                        (criteria_sheet, top, left)
                    };
                    let bounds = (
                        value_top,
                        value_left,
                        (value_top + bottom - top).min(1_048_576),
                        (value_left + right - left).min(16_384),
                    );
                    ironcalc_base::with_cell_criterion(criterion, locale, |matches| {
                        let mut total = ironcalc_base::ScaledSum::ZERO;
                        let mut count = 0_u64;
                        for (row, col, cell) in print_cells_with_position(value_sheet, bounds) {
                            let tested = criteria_sheet
                                .cell(top + row - value_top, left + col - value_left)
                                .map_or(Ok(CellValue::None), print_cell_value);
                            if (average && matches!(tested, Ok(CellValue::Boolean(_))))
                                || !matches(tested)
                            {
                                continue;
                            }
                            match print_cell_value(cell) {
                                Ok(CellValue::Number(value)) => {
                                    total.add(value);
                                    count += 1;
                                }
                                Ok(_) => {}
                                Err(value_error) => {
                                    error.set(Some(value_error));
                                    return None;
                                }
                            }
                        }
                        if average && count == 0 {
                            error.set(Some(Error::DIV));
                            return None;
                        }
                        Some(total.divided_by(if average { count as f64 } else { 1. }))
                    })?
                } else {
                    let capacity = u64::from(bottom - top + 1) * u64::from(right - left + 1);
                    ironcalc_base::count_matching_cells(
                        criterion,
                        print_region_cells(criteria_sheet, region).map(print_cell_value),
                        capacity,
                        locale,
                    ) as f64
                };
                (value, true)
            }
        } else if let Some((name, arguments)) = print_text_function(term) {
            use ironcalc_base::{cell::CellValue, number_format::to_precision};
            let arguments = defined_areas(arguments);
            let evaluate = |argument| print_scalar_value(argument, depth + 1, sheet, leaf);
            match arguments.as_slice() {
                [argument] if name.eq_ignore_ascii_case("LEN") => {
                    let (value, dynamic) = evaluate(argument)?;
                    (print_value_text(value).chars().count() as f64, dynamic)
                }
                [left, right] if name.eq_ignore_ascii_case("EXACT") => {
                    let (left, dynamic_left) = evaluate(left)?;
                    let (right, dynamic_right) = evaluate(right)?;
                    let equal = match (left, right) {
                        (CellValue::Number(left), CellValue::Number(right)) => {
                            to_precision(left, 15) == to_precision(right, 15)
                        }
                        (left, right) => print_value_text(left) == print_value_text(right),
                    };
                    (if equal { 1. } else { 0. }, dynamic_left || dynamic_right)
                }
                _ => return None,
            }
        } else if let Some((_, arguments, function)) = print_logic(term) {
            let arguments = defined_areas(arguments);
            let evaluate =
                |argument| evaluate_print_arithmetic(argument, depth + 1, sheet, leaf, error);
            match (function, arguments.as_slice()) {
                (PrintLogic::If, [condition, when_true, otherwise @ ..])
                    if otherwise.len() <= 1 =>
                {
                    let (condition, dynamic_condition) = evaluate(condition)?;
                    let selected = if condition != 0. {
                        *when_true
                    } else {
                        otherwise.first().copied().unwrap_or("FALSE")
                    };
                    let (result, dynamic_branch) = if selected.is_empty() {
                        (0., false)
                    } else {
                        evaluate(selected)?
                    };
                    (result, dynamic_condition || dynamic_branch)
                }
                (PrintLogic::Ifs, pairs)
                    if (2..=254).contains(&pairs.len()) && pairs.len() % 2 == 0 =>
                {
                    // Only preceding conditions and the chosen result affect
                    // the height. An error in a later branch must not hide it.
                    let mut dynamic = false;
                    let mut selected = None;
                    for pair in pairs.chunks_exact(2) {
                        let (test, depends_on_cell) = evaluate(pair[0])?;
                        dynamic |= depends_on_cell;
                        if test != 0. {
                            selected = Some(pair[1]);
                            break;
                        }
                    }
                    let Some(branch) = selected else {
                        error.set(Some(Error::NA));
                        return None;
                    };
                    let (value, depends_on_cell) = if branch.is_empty() {
                        (0., false)
                    } else {
                        evaluate(branch)?
                    };
                    (value, dynamic || depends_on_cell)
                }
                (PrintLogic::IfNa | PrintLogic::IfError, [argument, fallback]) => {
                    use ironcalc_base::{cell::CellValue, expressions::token::Error};
                    let (value, dynamic) = checked_print_value(argument, depth + 1, sheet, leaf)?;
                    match value {
                        Err(error)
                            if error == Error::NA || matches!(function, PrintLogic::IfError) =>
                        {
                            let (value, fallback_dynamic) = evaluate(fallback)?;
                            (value, dynamic || fallback_dynamic)
                        }
                        Ok(CellValue::Number(value)) => (value, dynamic),
                        Ok(CellValue::Boolean(value)) => (if value { 1. } else { 0. }, dynamic),
                        Ok(CellValue::None) => (0., dynamic),
                        _ => return None,
                    }
                }
                (PrintLogic::Not, [argument]) => {
                    let (value, dynamic) = evaluate(argument)?;
                    (if value == 0. { 1. } else { 0. }, dynamic)
                }
                (
                    PrintLogic::IsBlank
                    | PrintLogic::IsNumber
                    | PrintLogic::IsText
                    | PrintLogic::IsLogical
                    | PrintLogic::IsError
                    | PrintLogic::IsNa
                    | PrintLogic::IsErr,
                    [argument],
                ) => {
                    use ironcalc_base::{cell::CellValue, expressions::token::Error};
                    let (value, dynamic) = checked_print_value(argument, depth + 1, sheet, leaf)?;
                    let result = match function {
                        PrintLogic::IsBlank => matches!(value, Ok(CellValue::None)),
                        PrintLogic::IsNumber => matches!(value, Ok(CellValue::Number(_))),
                        PrintLogic::IsText => matches!(value, Ok(CellValue::String(_))),
                        PrintLogic::IsLogical => matches!(value, Ok(CellValue::Boolean(_))),
                        PrintLogic::IsNa => matches!(value, Err(Error::NA)),
                        PrintLogic::IsErr => value.is_err_and(|error| error != Error::NA),
                        _ => value.is_err(),
                    };
                    (if result { 1. } else { 0. }, dynamic)
                }
                (PrintLogic::And | PrintLogic::Or, arguments) if arguments.len() <= 255 => {
                    let and = matches!(function, PrintLogic::And);
                    let mut result = None;
                    let mut include = |value| {
                        let previous = result.unwrap_or(and);
                        result = Some(if and {
                            previous && value
                        } else {
                            previous || value
                        });
                    };
                    let mut dynamic = false;
                    for argument in arguments {
                        if let Some((sheet, region)) =
                            sheet.and_then(|sheet| leaf.region(sheet, argument))
                        {
                            dynamic = true;
                            for cell in print_region_cells(sheet, region) {
                                match cell.value_type {
                                    16 => return None,
                                    4 => include(print_boolean(&cell.value)? != 0.),
                                    _ => {
                                        if let Some(value) = cell.number() {
                                            include(value != 0.);
                                        }
                                    }
                                }
                            }
                        } else {
                            let (value, dependent) = evaluate(argument)?;
                            include(value != 0.);
                            dynamic |= dependent;
                        }
                    }
                    (if result? { 1. } else { 0. }, dynamic)
                }
                _ => return None,
            }
        } else if let Some((_, arguments, function)) = print_scalar(term) {
            let arguments = defined_areas(arguments);
            let evaluate =
                |argument| evaluate_print_arithmetic(argument, depth + 1, sheet, leaf, error);
            match (arguments.as_slice(), function) {
                (args, PrintScalar::Multiple { ceiling, allow_mode }) => {
                    if args.is_empty() || args.len() > if allow_mode { 3 } else { 2 } {
                        return None;
                    }
                    let (value, dynamic) = evaluate(args[0])?;
                    let optional = |index: usize, default| match args.get(index) {
                        Some(arg) if !arg.trim().is_empty() => evaluate(arg),
                        _ => Some((default, false)),
                    };
                    let (step, step_dynamic) = optional(1usize, 1.)?;
                    let (mode, mode_dynamic) = optional(2usize, 0.)?;
                    // MATH reverses direction only for negative numbers in nonzero mode.
                    let up = ceiling ^ (value < 0. && mode != 0.);
                    let round = if up { f64::ceil } else { f64::floor };
                    let result = print_round_to_multiple(value, step.abs(), round, true)?;
                    // Remove binary residue before an outer expression scales the
                    // rounded multiple back to an integral page dimension.
                    let result = ironcalc_base::number_format::to_excel_precision(result, 15);
                    (result, dynamic || step_dynamic || mode_dynamic)
                }
                ([argument], PrintScalar::Unary(apply)) => {
                    let (number, dynamic) = evaluate(argument)?;
                    (apply(number), dynamic)
                }
                ([argument], PrintScalar::Round(mode, Some(digits))) => {
                    let (number, dynamic) = evaluate(argument)?;
                    (ironcalc_base::round_number(number, digits, mode)?, dynamic)
                }
                ([left, right], function) => {
                    let (left, dynamic_left) = evaluate(left)?;
                    let (right, dynamic_right) = evaluate(right)?;
                    let number = match function {
                        PrintScalar::Binary(apply) => apply(left, right),
                        PrintScalar::Round(mode, _) => {
                            ironcalc_base::round_number(left, right, mode)
                        }
                        PrintScalar::Unary(_) | PrintScalar::Multiple { .. } => None,
                    }?;
                    (number, dynamic_left || dynamic_right)
                }
                _ => return None,
            }
        } else if let Some((name, arguments)) = term.split_once('(')
            && ["COUNT", "COUNTA", "COUNTBLANK"]
                .iter()
                .any(|function| name.trim().eq_ignore_ascii_case(function))
        {
            print_count_arguments(sheet, leaf, name.trim(), arguments)?
        } else if let Some((_, arguments, aggregate)) = print_aggregate(term) {
            let arguments = defined_areas(arguments);
            if arguments.len() > 255 {
                return None;
            }
            let mut extreme = None;
            let mut count = 0u64;
            let mut sum = ironcalc_base::ScaledSum::ZERO;
            let mut product = ironcalc_base::ScaledProduct::ONE;
            let mut values = Vec::new();
            let mut include = |number| {
                match aggregate {
                    PrintAggregate::Sum | PrintAggregate::Average => sum.add(number),
                    PrintAggregate::Product => {
                        product.multiply(ironcalc_base::ScaledProduct::from_value(number));
                    }
                    PrintAggregate::Median => values.push(number),
                    PrintAggregate::Extreme(combine) => {
                        extreme = Some(extreme.map_or(number, |value| combine(value, number)));
                    }
                }
                count += 1;
            };
            let mut dynamic = false;
            for argument in arguments {
                let argument = without_outer_print_groups(argument);
                if let Some((sheet, region)) = sheet.and_then(|sheet| leaf.region(sheet, argument))
                {
                    dynamic = true;
                    for cell in print_region_cells(sheet, region) {
                        if cell.value_type == 16
                            && let Err(cause) = print_cell_value(cell)
                        {
                            error.set(Some(cause));
                            return None;
                        }
                        if let Some(number) = cell.number() {
                            include(number);
                        }
                    }
                } else if let Some(text) = print_text_literal(argument) {
                    let number = text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
                    let Some(number) = number else {
                        error.set(Some(Error::VALUE));
                        return None;
                    };
                    include(number);
                } else {
                    let (number, dependent) =
                        evaluate_print_arithmetic(argument, depth + 1, sheet, leaf, error)?;
                    dynamic |= dependent;
                    include(number);
                }
            }
            let value = match aggregate {
                PrintAggregate::Sum => sum.divided_by(1.),
                PrintAggregate::Average if count == 0 => {
                    error.set(Some(Error::DIV));
                    return None;
                }
                PrintAggregate::Average => sum.divided_by(count as f64),
                PrintAggregate::Product if count == 0 => 0.,
                PrintAggregate::Product => product.value(),
                PrintAggregate::Median if values.is_empty() => {
                    error.set(Some(Error::NUM));
                    return None;
                }
                PrintAggregate::Median => {
                    let middle = values.len() / 2;
                    let even = values.len() % 2 == 0;
                    let (lower, upper_middle, _) =
                        values.select_nth_unstable_by(middle, f64::total_cmp);
                    if even {
                        let lower_middle = lower.iter().copied().max_by(f64::total_cmp)?;
                        f64::midpoint(lower_middle, *upper_middle)
                    } else {
                        *upper_middle
                    }
                }
                PrintAggregate::Extreme(_) => extreme.unwrap_or(0.),
            };
            (value, dynamic)
        } else {
            if let Some(cause) = sheet
                .and_then(|sheet| print_comparison_cell(sheet, term, leaf))
                .flatten()
                .filter(|cell| cell.value_type == 16)
                .and_then(|cell| print_cell_value(cell).err())
            {
                error.set(Some(cause));
                return None;
            }
            (leaf.number)(term)?
        };
        if !number.is_finite() {
            error.set(Some(Error::NUM));
            return None;
        }
        let mut number = if prefix.bytes().filter(|&byte| byte == b'-').count() % 2 == 1 {
            -number
        } else {
            number
        };
        for _ in 0..percentages {
            number /= 100.;
        }
        dynamic |= depends_on_values;
        if operator == '^' {
            factor = ironcalc_base::power(factor, number)
                .map_err(|cause| {
                    error.set(Some(cause));
                })
                .ok()?;
            continue;
        }
        product = apply_factor(product, factor, product_operator)?;
        factor = number;
        match operator {
            '*' | '/' => product_operator = operator,
            _ => {
                total += sign * product;
                product_operator = operator;
                sign = if operator == '-' { -1. } else { 1. };
            }
        }
    }
    let value = total + sign * apply_factor(product, factor, product_operator)?;
    if value.is_finite() {
        Some((value, dynamic))
    } else {
        error.set(Some(Error::NUM));
        None
    }
}

fn static_print_reference_number(sheet: &str, name: &str, argument: &str) -> Option<i64> {
    let rows = name.eq_ignore_ascii_case("ROWS");
    let columns = name.eq_ignore_ascii_case("COLUMNS");
    let row_number = name.eq_ignore_ascii_case("ROW");
    let column_number = name.eq_ignore_ascii_case("COLUMN");
    if !(rows || columns || row_number || column_number) {
        return None;
    }
    let reference = argument.strip_suffix(')')?;
    let references = defined_areas(reference);
    let [reference] = references.as_slice() else {
        return None;
    };
    let (top, left, bottom, right) =
        absolute_sheet_print_region(sheet, reference)?.bounds((1_048_576, 16_384));
    let value = if rows {
        bottom - top + 1
    } else if columns {
        right - left + 1
    } else if (top, left) == (bottom, right) {
        if row_number { top } else { left }
    } else {
        return None;
    };
    Some(i64::from(value))
}

fn dynamic_print_dimension_in_book(
    sheet: &Sheet,
    sheets: &[Sheet],
    value: Option<&&str>,
    default: i64,
) -> Option<(i64, bool)> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Some((default, false));
    };
    let number = |term: &str| {
        if let Some(number) = static_print_term(&sheet.name, term) {
            Some((number, false))
        } else if let Some(number) = print_value_term(sheet, term) {
            Some((number, true))
        } else {
            let referenced = referenced_print_cell_sheet(sheets, term)?;
            Some((print_value_term(referenced, term)?, true))
        }
    };
    let source = PrintExpressionSource {
        number: &number,
        sheets,
    };
    let (value, dynamic) = evaluate_print_expression(value, 0, Some(sheet), &source)?;
    Some((integer_print_dimension(value)?, dynamic))
}

fn referenced_print_cell_sheet<'a>(sheets: &'a [Sheet], reference: &str) -> Option<&'a Sheet> {
    reference.rsplit_once('!')?;
    sheets.iter().find(|sheet| {
        matches!(absolute_sheet_print_region(&sheet.name, reference),
            Some(PrintRegion::Cells((row, col, bottom, right))) if (row, col) == (bottom, right))
    })
}

fn print_value_term(sheet: &Sheet, term: &str) -> Option<f64> {
    if let Some(PrintRegion::Cells((row, col, last_row, last_col))) =
        absolute_sheet_print_region(&sheet.name, term)
        && (row, col) == (last_row, last_col)
    {
        let number = match sheet.cell(row, col) {
            None => 0.,
            Some(cell) if cell.input.is_empty() && cell.value.is_empty() => 0.,
            Some(cell) => cell.number()?,
        };
        return number.is_finite().then_some(number);
    }
    None
}

fn print_count_arguments(
    sheet: Option<&Sheet>,
    source: &PrintExpressionSource<'_>,
    name: &str,
    argument: &str,
) -> Option<(f64, bool)> {
    let numbers_only = name.eq_ignore_ascii_case("COUNT");
    let blanks_only = name.eq_ignore_ascii_case("COUNTBLANK");
    let ranges = argument.strip_suffix(')')?;
    let ranges = defined_areas(ranges);
    if ranges.len() > 255 || (blanks_only && ranges.len() != 1) {
        return None;
    }
    let mut total = 0;
    let mut dynamic = false;
    for range in ranges {
        if range.is_empty() && !blanks_only {
            continue;
        }
        let Some((source_sheet, region)) = sheet.and_then(|sheet| source.region(sheet, range))
        else {
            if blanks_only {
                return None;
            }
            let count = if print_number_literal(range).is_some() || print_boolean(range).is_some() {
                true
            } else if let Some(value) = print_text_literal(range) {
                !numbers_only || print_number_literal(value.trim()).is_some()
            } else if print_error_value(range).is_some() {
                !numbers_only
            } else {
                return None;
            };
            total += i64::from(count);
            continue;
        };
        dynamic = true;
        let size = print_region_cells(source_sheet, region)
            .filter(|cell| {
                if numbers_only {
                    cell.number().is_some()
                } else if blanks_only && cell.value_type == 2 && cell.value.is_empty() {
                    false
                } else {
                    !cell.input.is_empty() || !cell.value.is_empty()
                }
            })
            .count() as i64;
        total += if blanks_only {
            let (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
            i64::from(bottom - top + 1) * i64::from(right - left + 1) - size
        } else {
            size
        };
    }
    Some((total as f64, dynamic))
}

fn offset_print_region(
    sheet: &Sheet,
    sheets: &[Sheet],
    arguments: &[&str],
    anchor: PrintRegion,
    purpose: PrintRangeUse,
) -> Result<Option<PrintRegion>> {
    let evaluate = || -> Option<Option<PrintRegion>> {
        if !(3..=5).contains(&arguments.len()) {
            return None;
        }
        let (top, left, bottom, right) = anchor.bounds((1_048_576, 16_384));
        let dimension = |index, default| {
            dynamic_print_dimension_in_book(sheet, sheets, arguments.get(index), default)
        };
        let (height, dynamic_height) = dimension(3, i64::from(bottom - top + 1))?;
        let (width, dynamic_width) = dimension(4, i64::from(right - left + 1))?;
        let (row_offset, dynamic_row) = dimension(1, 0)?;
        let (column_offset, dynamic_column) = dimension(2, 0)?;
        let top = i64::from(top).checked_add(row_offset)?;
        let left = i64::from(left).checked_add(column_offset)?;
        let bottom = top.checked_add(height.max(1) - 1)?;
        let right = left.checked_add(width.max(1) - 1)?;
        if (!dynamic_height && height <= 0)
            || (!dynamic_width && width <= 0)
            || top < 1
            || left < 1
            || bottom > 1_048_576
            || right > 16_384
        {
            return None;
        }
        let empty = height <= 0 || width <= 0;
        let region = match anchor {
            PrintRegion::Columns(..) if top == 1 && bottom == 1_048_576 => {
                PrintRegion::Columns(left as u32, right as u32)
            }
            PrintRegion::Rows(..) if left == 1 && right == 16_384 => {
                PrintRegion::Rows(top as u32, bottom as u32)
            }
            _ => PrintRegion::Cells((top as u32, left as u32, bottom as u32, right as u32)),
        };
        Some(
            (purpose == PrintRangeUse::Validate
                || (purpose == PrintRangeUse::Render && !empty)
                || (purpose == PrintRangeUse::FixedCoverage
                    && !dynamic_height
                    && !dynamic_width
                    && !dynamic_row
                    && !dynamic_column))
                .then_some(region),
        )
    };
    evaluate().ok_or_else(|| "OFFSET の印刷範囲が不正か、未対応の参照を含んでいます".into())
}

pub(super) fn index_print_arguments(value: &str) -> Option<(&str, Vec<&str>)> {
    let mut quoted = false;
    for (index, ch) in value.char_indices() {
        if ch == '\'' {
            quoted = !quoted;
        } else if ch == ':'
            && !quoted
            && let Some(arguments) = print_function_arguments(&value[index + 1..], "INDEX")
        {
            return Some((value[..index].trim(), arguments));
        }
    }
    None
}

fn index_print_region(
    sheet: &Sheet,
    sheets: &[Sheet],
    start: Option<PrintRegion>,
    regions: &[PrintRegion],
    args: &[&str],
    purpose: PrintRangeUse,
) -> Result<Option<PrintRegion>> {
    let evaluate = || -> Option<Option<PrintRegion>> {
        if !(2..=4).contains(&args.len()) {
            return None;
        }
        let dimension = |index| dynamic_print_dimension_in_book(sheet, sheets, args.get(index), 1);
        let (area, dynamic_area) = dimension(3)?;
        if area == OMITTED_INDEX_AREA && dynamic_area {
            let (row, col, _, _) = regions.first()?.bounds((1_048_576, 16_384));
            return Some(
                (purpose == PrintRangeUse::Validate)
                    .then_some(PrintRegion::Cells((row, col, row, col))),
            );
        }
        if regions.len() > 255 || !(1..=regions.len() as i64).contains(&area) {
            return None;
        }
        let (top, left, bottom, right) = regions[area as usize - 1].bounds((1_048_576, 16_384));
        if args[1].is_empty() && (top != bottom || args.get(2).is_none_or(|arg| arg.is_empty())) {
            return None;
        }
        let (index_row, dynamic_row) = dimension(1)?;
        let (index_col, dynamic_col) = dimension(2)?;
        let whole_axis = |argument: Option<&&str>, index: i64, dynamic: bool| {
            index == 0
                && (!dynamic
                    || argument.is_some_and(|reference| {
                        referenced_print_cell_sheet(sheets, reference).is_some()
                        || matches!(absolute_sheet_print_region(&sheet.name, reference),
                            Some(PrintRegion::Cells((r, c, end_r, end_c))) if (r, c) == (end_r, end_c))
                    }))
        };
        let whole_column = whole_axis(args.get(1), index_row, dynamic_row);
        let whole_row = whole_axis(args.get(2), index_col, dynamic_col);
        if (args.get(2).is_none_or(|arg| arg.is_empty()) && left != right)
            || index_row < 0
            || index_col < 0
            || index_row > i64::from(bottom - top + 1)
            || index_col > i64::from(right - left + 1)
        {
            return None;
        }
        let endpoint = |first, last, index: i64, whole: bool| {
            let selected = first + index.max(1) as u32 - 1;
            if whole {
                (first, last)
            } else {
                (selected, selected)
            }
        };
        let (first_row, last_row) = endpoint(top, bottom, index_row, whole_column);
        let (first_col, last_col) = endpoint(left, right, index_col, whole_row);
        let (first_row, first_col, last_row, last_col) = match start {
            Some(PrintRegion::Cells((row, col, bottom, right)))
                if (row, col) == (bottom, right) =>
            {
                (
                    row.min(first_row),
                    col.min(first_col),
                    row.max(last_row),
                    col.max(last_col),
                )
            }
            Some(_) => return None,
            None => (first_row, first_col, last_row, last_col),
        };
        let coordinates = (first_row, first_col, last_row, last_col);
        let region = if start.is_none() {
            rectangular_print_title(coordinates).unwrap_or(PrintRegion::Cells(coordinates))
        } else {
            PrintRegion::Cells(coordinates)
        };
        Some(
            (purpose == PrintRangeUse::Validate
                || (purpose == PrintRangeUse::Render
                    && (whole_column || index_row > 0)
                    && (whole_row || index_col > 0))
                || (purpose == PrintRangeUse::FixedCoverage
                    && !dynamic_row
                    && !dynamic_col
                    && !dynamic_area))
                .then_some(region),
        )
    };
    evaluate().ok_or_else(|| "INDEX の印刷範囲が不正か、未対応の参照を含んでいます".into())
}

pub(super) fn index_reference_members(reference: &str) -> Vec<&str> {
    match reference
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
    {
        Some(members) => defined_areas(members),
        None => vec![reference],
    }
}

pub(crate) fn move_dynamic_print_ranges(
    package: Option<&Package>,
    sheet_index: usize,
    sheet: &Sheet,
    sheets: &[Sheet],
    deleting: bool,
    move_region: impl Fn(PrintRegion) -> Option<PrintRegion>,
) -> Result<String> {
    let value = sheet.print.range.trim();
    resolve_sheet_print_regions(
        package,
        sheet_index,
        sheet,
        sheets,
        value,
        PrintRangeUse::Validate,
    )?;
    let mut areas = Vec::new();
    for area in defined_areas(value.strip_prefix('=').unwrap_or(value)) {
        match move_print_range_member(&sheet.name, area, deleting, &move_region)? {
            Some(moved) => areas.push(moved),
            None if deleting => {}
            None => return Err("行列編集で印刷範囲の参照が失われます".into()),
        }
    }
    if areas.is_empty() {
        return Err("指定した印刷範囲がすべて削除されます。印刷範囲を変更してください".into());
    }
    Ok(areas.join(","))
}

pub(crate) fn move_print_control_cells(
    value: &str,
    edited_sheet: &str,
    deleting: bool,
    move_region: impl Fn(PrintRegion) -> Option<PrintRegion>,
) -> Result<String> {
    remapped_print_control_cells(value, edited_sheet, deleting, move_region)?
        .ok_or_else(|| "参照セルを削除すると別シートの印刷範囲がすべて失われます".into())
}

pub(crate) fn remapped_print_control_cells(
    value: &str,
    edited_sheet: &str,
    deleting: bool,
    move_region: impl Fn(PrintRegion) -> Option<PrintRegion>,
) -> Result<Option<String>> {
    let mut any_changed = false;
    let mut areas = Vec::new();
    let trimmed = value.trim();
    for area in defined_areas(trimmed.strip_prefix('=').unwrap_or(trimmed)) {
        let (prefix, arguments) = if let Some(arguments) = print_function_arguments(area, "OFFSET")
        {
            ("OFFSET".to_owned(), arguments)
        } else if let Some((start, arguments)) = index_title_arguments(area) {
            (
                start.map_or_else(|| "INDEX".to_owned(), |start| format!("{start}:INDEX")),
                arguments,
            )
        } else {
            areas.push(area.to_owned());
            continue;
        };
        let changed = std::cell::Cell::new(false);
        let move_reference = |reference: &str| {
            let Some((scope, _)) = reference.rsplit_once('!') else {
                return Ok(Some(reference.to_owned()));
            };
            let Some(region) = absolute_sheet_print_region(edited_sheet, reference) else {
                return Ok(Some(reference.to_owned()));
            };
            let moved = move_region(region);
            if moved == Some(region) {
                return Ok(Some(reference.to_owned()));
            }
            changed.set(true);
            Ok(moved.map(|region| format!("{scope}!{}", region.reference(true))))
        };
        let mut moved = Vec::new();
        let mut removed = false;
        for (index, argument) in arguments.into_iter().enumerate() {
            if index == 0 || argument.is_empty() {
                moved.push(argument.to_owned());
                continue;
            }
            match move_print_expression(argument, deleting, &move_reference, 0) {
                Ok(Some(argument)) => moved.push(argument),
                Ok(None) if changed.get() => {
                    removed = true;
                    break;
                }
                Ok(None) => moved.push(argument.to_owned()),
                Err(error) if changed.get() => return Err(error),
                Err(_) => moved.push(argument.to_owned()),
            }
        }
        any_changed |= changed.get();
        if changed.get() {
            if !removed {
                areas.push(format!("{prefix}({})", moved.join(",")));
            }
        } else {
            areas.push(area.to_owned());
        }
    }
    if !any_changed {
        return Ok(Some(value.to_owned()));
    }
    if areas.is_empty() {
        return Ok(None);
    }
    Ok(Some(areas.join(",")))
}

pub(crate) fn sync_print_title_ranges(
    sheets: &mut [Sheet],
    package: Option<&Package>,
    indices: impl IntoIterator<Item = usize>,
) -> Result<()> {
    let workbook = package
        .map(|package| package.get("xl/workbook.xml"))
        .transpose()?;
    let empty = Element::new("definedNames");
    let names = workbook
        .as_ref()
        .and_then(|book| book.child_ns("definedNames", NS))
        .unwrap_or(&empty);
    for index in indices {
        let sheet = &sheets[index];
        let (rows, columns) = sheet
            .print
            .print_title_formula
            .as_deref()
            .and_then(|formula| {
                parse_print_titles_with_values(
                    formula,
                    (&sheet.name, Some((sheet, sheets))),
                    names,
                    index,
                )
                .map(|(rows, columns, _)| (rows, columns))
            })
            .unwrap_or_default();
        sheets[index].print.repeat_rows = rows;
        sheets[index].print.repeat_columns = columns;
    }
    Ok(())
}

pub(crate) fn refresh_dynamic_print_titles(
    sheets: &mut [Sheet],
    package: Option<&Package>,
) -> Result<()> {
    let indices: Vec<_> = sheets
        .iter()
        .enumerate()
        .filter_map(|(index, sheet)| sheet.print.print_title_formula.is_some().then_some(index))
        .collect();
    if indices.is_empty() {
        return Ok(());
    }
    sync_print_title_ranges(sheets, package, indices)
}

fn move_print_range_member(
    sheet: &str,
    area: &str,
    deleting: bool,
    move_region: impl Fn(PrintRegion) -> Option<PrintRegion>,
) -> Result<Option<String>> {
    if let Some(((row, col), _)) = spill_anchor(area, sheet) {
        return match move_region(PrintRegion::Cells((row, col, row, col))) {
            Some(PrintRegion::Cells((a, b, z, d))) if a == z && b == d =>
                Ok(Some(spill_formula(sheet, a, b))),
            None if deleting => Ok(None),
            _ => Err("印刷範囲の展開元を移動できません".into()),
        };
    }
    let moved_reference = |value: &str| -> Result<Option<String>> {
        let Some(reference) = local_print_reference(value, sheet) else {
            return Ok(Some(value.to_owned()));
        };
        let regions = match range(reference) {
            Some(cells) => vec![PrintRegion::Cells(cells)],
            None => print_areas(reference)?,
        };
        let [region] = regions.as_slice() else {
            return Err("印刷範囲の参照が不正です".into());
        };
        let Some(moved) = move_region(*region) else {
            return Ok(None);
        };
        if moved == *region {
            return Ok(Some(value.to_owned()));
        }
        let prefix = value
            .rsplit_once('!')
            .map_or(String::new(), |(name, _)| format!("{name}!"));
        Ok(Some(format!("{prefix}{}", moved.reference(true))))
    };
    let moved_reference_or_name = |value: &str| {
        if local_print_reference(value, sheet)
            .is_some_and(|reference| range(reference).is_none() && print_areas(reference).is_err())
        {
            Ok(Some(value.to_owned()))
        } else {
            moved_reference(value)
        }
    };
    let (prefix, arguments) = if let Some(arguments) = print_function_arguments(area, "OFFSET") {
        ("OFFSET".to_owned(), arguments)
    } else if let Some(arguments) = print_function_arguments(area, "INDEX") {
        ("INDEX".to_owned(), arguments)
    } else if let Some((start, arguments)) = index_print_arguments(area) {
        let start = if let Some(region) = index_title_start(sheet, start) {
            let Some(moved) = move_region(region) else {
                return Ok(None);
            };
            let prefix = start
                .rsplit_once('!')
                .map_or(String::new(), |(name, _)| format!("{name}!"));
            let reference = moved.reference(true);
            let endpoint = reference
                .split_once(':')
                .map_or(reference.as_str(), |(first, _)| first);
            format!("{prefix}{endpoint}")
        } else {
            let Some(start) = moved_reference_or_name(start)? else {
                return Ok(None);
            };
            start
        };
        (format!("{start}:INDEX"), arguments)
    } else {
        // Names are resolved against the updated workbook after the edit.
        if let Some(reference) = local_print_reference(area, sheet)
            && print_areas(reference).is_err()
        {
            return Ok(Some(area.to_owned()));
        }
        return moved_reference(area);
    };
    let Some(anchor) = arguments.first().filter(|argument| !argument.is_empty()) else {
        return Err("印刷範囲の基準セルがありません".into());
    };
    let mut deleted_areas = Vec::new();
    let anchor = if prefix.ends_with("INDEX") && anchor.starts_with('(') {
        let mut members = Vec::new();
        for (index, member) in index_reference_members(anchor).into_iter().enumerate() {
            match moved_reference_or_name(member)? {
                Some(reference) => members.push(reference),
                None => deleted_areas.push(index + 1),
            }
        }
        if members.is_empty()
            || (!deleted_areas.is_empty() && arguments.len() < 4 && deleted_areas.contains(&1))
        {
            return Ok(None);
        }
        if members.len() == 1 {
            members.pop().unwrap()
        } else {
            format!("({})", members.join(","))
        }
    } else {
        let Some(anchor) = moved_reference_or_name(anchor)? else {
            return Ok(None);
        };
        anchor
    };
    let mut moved = vec![anchor];
    for (index, argument) in arguments.into_iter().enumerate().skip(1) {
        let expression = if argument.is_empty() {
            Some(String::new())
        } else {
            move_print_expression(argument, deleting, &moved_reference_or_name, 0)?
        };
        let Some(mut expression) = expression else {
            return Ok(None);
        };
        if index == 3 && !deleted_areas.is_empty() {
            let Some(remapped) = remap_index_area_argument(&expression, &deleted_areas) else {
                return Ok(None);
            };
            expression = remapped;
        }
        moved.push(expression);
    }
    Ok(Some(format!("{prefix}({})", moved.join(","))))
}

fn move_print_expression(
    argument: &str,
    deleting: bool,
    moved_reference: &impl Fn(&str) -> Result<Option<String>>,
    depth: usize,
) -> Result<Option<String>> {
    if depth > PRINT_EXPRESSION_GROUP_LIMIT {
        return Err("印刷範囲の式の括弧が深すぎます".into());
    }
    if print_error_value(argument).is_some() {
        return Ok(Some(argument.trim().to_owned()));
    }
    if let Some((left, operator, right)) = print_comparison(argument) {
        let Some(left) = move_print_expression(left, deleting, moved_reference, depth + 1)? else {
            return Ok(None);
        };
        let Some(right) = move_print_expression(right, deleting, moved_reference, depth + 1)?
        else {
            return Ok(None);
        };
        return Ok(Some(format!("{left}{operator}{right}")));
    }
    if let Some(parts) = print_concatenation_parts(argument) {
        let mut moved = Vec::with_capacity(parts.len());
        for part in parts {
            let Some(part) = move_print_expression(part, deleting, moved_reference, depth + 1)?
            else {
                return Ok(None);
            };
            moved.push(part);
        }
        return Ok(Some(moved.join("&")));
    }
    let terms = print_dimension_terms(argument).ok_or("印刷範囲の式が不正です")?;
    let mut expression = String::new();
    for (operator, term) in terms {
        if !expression.is_empty() {
            expression.push(operator);
        }
        let (prefix, term, percentages) = print_operand(term);
        expression.push_str(prefix.trim_end());
        if let Some(inner) = print_expression_group(term) {
            let Some(inner) = move_print_expression(inner, deleting, moved_reference, depth + 1)?
            else {
                return Ok(None);
            };
            expression.push('(');
            expression.push_str(&inner);
            expression.push(')');
        } else if let Some((name, arguments)) = print_aggregate(term)
            .map(|(name, arguments, _)| (name, arguments))
            .or_else(|| print_scalar(term).map(|(name, arguments, _)| (name, arguments)))
            .or_else(|| print_logic(term).map(|(name, arguments, _)| (name, arguments)))
            .or_else(|| print_conditional_aggregate(term))
            .or_else(|| print_text_function(term))
            .or_else(|| print_slice_function(term))
            .or_else(|| print_replace_function(term))
            .or_else(|| print_subtotal(term))
            .or_else(|| print_match(term))
            .or_else(|| print_value_lookup(term))
            .or_else(|| {
                term.strip_suffix(')')
                    .and_then(|term| term.split_once('('))
                    .filter(|(name, _)| name.trim().eq_ignore_ascii_case("OFFSET"))
            })
        {
            let mut remapped = Vec::new();
            for argument in defined_areas(arguments) {
                if argument.is_empty() {
                    remapped.push(String::new());
                    continue;
                }
                let Some(argument) =
                    move_print_expression(argument, deleting, moved_reference, depth + 1)?
                else {
                    return Ok(None);
                };
                remapped.push(argument);
            }
            expression.push_str(&format!("{name}({})", remapped.join(",")));
        } else if print_number_literal(term).is_some()
            || print_boolean(term).is_some()
            || print_text_literal(term).is_some()
        {
            expression.push_str(term);
        } else if let Some((name, references)) =
            term.strip_suffix(')').and_then(|term| term.split_once('('))
        {
            let mut remapped = Vec::new();
            for reference in defined_areas(references) {
                match moved_reference(reference)? {
                    Some(reference) => remapped.push(reference),
                    None if deleting => {}
                    None => return Ok(None),
                }
            }
            if remapped.is_empty() {
                return Ok(None);
            }
            expression.push_str(&format!("{name}({})", remapped.join(",")));
        } else {
            let Some(reference) = moved_reference(term)? else {
                return Ok(None);
            };
            expression.push_str(&reference);
        }
        expression.extend(std::iter::repeat_n('%', percentages));
    }
    Ok(Some(expression))
}

pub(super) fn resolve_dynamic_cell_range(
    sheet: &Sheet,
    sheets: &[Sheet],
    formula: &str,
    names: Option<(&Element, usize)>,
) -> Option<PrintArea> {
    let formula = formula.trim();
    let formula = formula.strip_prefix('=').unwrap_or(formula).trim();
    if let Some(((row, col), absolute)) = spill_anchor(formula, &sheet.name) {
        // Cache sources have no evaluation origin. Do not resolve a relative
        // anchor, or fall back to a stale cached rectangle after a collision.
        if !absolute {
            return None;
        }
        let key = address(row, col);
        let cell = sheet.cells.get(&key)?;
        return sheet.spill_ranges.get(&key).copied()
            .filter(|_| cell.input.starts_with('=') && cell.display != "#SPILL!");
    }
    if !is_dynamic_cell_range_formula(formula) {
        return None;
    }
    let mut resolved = ResolvedPrintRegions::default();
    let definitions = names.map_or_else(BTreeMap::new, |(names, index)| {
        print_name_definitions(names, index)
    });
    expand_print_regions(
        formula,
        (&sheet.name, None),
        Some((sheet, sheets, PrintRangeUse::Render)),
        &definitions,
        0,
        &mut resolved,
    )
    .ok()?;
    match resolved.areas.as_slice() {
        [PrintRegion::Cells(area)] => Some(*area),
        _ => None,
    }
}

pub(super) fn is_dynamic_cell_range_formula(formula: &str) -> bool {
    print_function_arguments(formula, "OFFSET").is_some()
        || index_title_arguments(formula).is_some()
}

#[test]
fn print_aggregates_distinguish_numeric_text_literals_from_cell_references() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 3).input = "=TRUE()".into();
    sheets[0].ensure_cell(2, 3).input = "=\"4\"".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for (formula, height) in [
        (r#"SUM(($C$1),($C$2),(" +2 "),TRUE)"#, 3),
        (r#"MEDIAN(($C$1:$C$2),"3",5)"#, 4),
        (r#"IFERROR(AVERAGE($C$1:$C$2,"対象外"),2)"#, 2),
    ] {
        sheets[0].print.range = format!("OFFSET($A$1,0,0,{formula},1)");
        assert_eq!(
            print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells((1, 1, height, 1))]
        );
    }
}

#[test]
fn average_print_area_does_not_overflow_when_the_average_is_finite() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for row in 1..=2 {
        sheets[0].ensure_cell(row, 3).input = "1E308".into();
    }
    sheets[0].print.range = "OFFSET($A$1,0,0,AVERAGE($C$1:$C$2)/1E308*2,1)".into();
    doc.recalculate();
    let doc = read(write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(
        print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
        [PrintRegion::Cells((1, 1, 2, 1))]
    );
}

#[test]
fn median_print_area_follows_other_sheet_values_after_save() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let mut values = Sheet::new("設定");
    for (row, value) in [(1, "8"), (2, "2"), (3, "対象外")] {
        values.ensure_cell(row, 1).input = value.into();
    }
    sheets[0].print.range = "OFFSET($A$1,0,0,MEDIAN(設定!$A$1:$A$3),1)".into();
    sheets.push(values);
    doc.recalculate();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let regions = |sheets: &[Sheet]| print_regions(None, 0, &sheets[0], sheets).unwrap().areas;
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 5, 1))]);
    sheets[1].ensure_cell(3, 1).input = "3".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 3, 1))]);
}

#[test]
fn empty_dynamic_print_regions_still_count_toward_the_limit() {
    let sheet = Sheet::new("Data");
    let value = vec!["OFFSET($A$1,0,0,COUNTA($A:$A),1)"; 129].join(",");
    let error = resolve_print_regions(None, 0, &sheet, &value, PrintRangeUse::Render)
        .err()
        .unwrap();
    assert!(error.contains("128領域"), "{error}");
}

#[test]
fn offset_keeps_explicit_cell_bounds_for_dynamic_data_sources() {
    let sheet = Sheet::new("Data");
    assert_eq!(
        resolve_dynamic_cell_range(&sheet, &[], "OFFSET($A$1:$A$1048576,0,1)", None),
        Some((1, 2, 1_048_576, 2))
    );
    assert_eq!(
        resolve_dynamic_cell_range(&sheet, &[], "OFFSET($A:$A,0,1,2)", None),
        Some((1, 2, 2, 2))
    );
    assert_eq!(
        resolve_dynamic_cell_range(
            &sheet,
            &[],
            "OFFSET($A$1,0,0,ROWS($A:$A)/524288,COLUMNS($1:$1)/4096)",
            None,
        ),
        Some((1, 1, 2, 4))
    );
}

#[test]
fn named_print_area_controls_follow_other_sheet_edits() {
    use crate::sheet_edit::{Action, Axis};
    for definition in [
        "OFFSET($A$2,0,0,'設定表'!$C$1,1)",
        "$A$2:INDEX($A$2:$B$5,'設定表'!$C$1,1)",
    ] {
        let mut doc = Document::new(crate::model::Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = "A2:A3".into();
        let mut control = Sheet::new("設定表");
        control.ensure_cell(1, 3).input = "2".into();
        sheets.push(control);
        doc.recalculate();
        let mut package = write(&doc).unwrap();
        let part = "xl/workbook.xml";
        let mut workbook = package.get(part).unwrap();
        let names = workbook.child_mut("definedNames").unwrap();
        let area = names
            .elements_mut()
            .find(|entry| entry.attr("name") == Some("_xlnm.Print_Area"))
            .unwrap();
        area.children = vec![Node::Text("PrintAlias".into())];
        names.push(
            names
                .value_child("definedName", "PrintBand")
                .with("name", "PrintAlias"),
        );
        names.push(
            names
                .value_child("definedName", definition)
                .with("name", "PrintBand")
                .with("localSheetId", "0"),
        );
        package.put(part, &workbook);
        let mut doc = read(package).unwrap();
        doc.recalculate();
        crate::sheet_edit::apply(&mut doc, 1, Axis::Column, Action::Insert, 1, 1).unwrap();
        crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Insert, 1, 1).unwrap();
        let saved = write(&doc).unwrap();
        let workbook = saved.get(part).unwrap();
        let band = workbook
            .child("definedNames")
            .unwrap()
            .elements()
            .find(|entry| entry.attr("name") == Some("PrintBand"))
            .unwrap();
        assert!(band.text().contains("'設定表'!$D$2"));
        let mut doc = read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.range, "PrintAlias");
        assert_eq!(
            print_regions(doc.package.as_deref(), 0, &sheets[0], sheets)
                .unwrap()
                .areas,
            [PrintRegion::Cells((2, 1, 3, 1))]
        );
        assert!(crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Delete, 2, 1).is_err());
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range.push_str(",A1");
        crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Delete, 2, 1).unwrap();
        let doc = read(write(&doc).unwrap()).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            print_regions(doc.package.as_deref(), 0, &sheets[0], sheets)
                .unwrap()
                .areas,
            [PrintRegion::Cells((1, 1, 1, 1))]
        );
    }
}

#[test]
fn multiple_criteria_drive_print_height_after_reopening_and_editing() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let formula = r#"OFFSET($A$1,0,0,1+COUNTIFS(明細!$A:$A,"東京*",明細!$B:$B,">0"),1)"#;
    sheets[0].print.range = formula.into();
    for (row, value) in [(1, "Header"), (2, "One"), (3, "Two"), (4, "Three")] {
        sheets[0].ensure_cell(row, 1).input = value.into();
    }
    let mut controls = Sheet::new("明細");
    for (row, city, amount) in [(1,"東京西","2"), (2,"大阪","99"), (3,"東京東","4"), (4,"東京南","0")] {
        controls.ensure_cell(row, 1).input = city.into();
        controls.ensure_cell(row, 2).input = amount.into();
    }
    controls.visibility = crate::model::SheetVisibility::Hidden;
    sheets.push(controls);
    doc.recalculate();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let printed = |doc: &Document| {
        crate::layout::pages(doc, &mut crate::layout::TextEngine::default()).unwrap()
            .iter().flat_map(|p| &p.draws).filter_map(|d| match d {
                crate::layout::Draw::Glyph(g) => Some(g.unicode.as_str()),
                _ => None,
            }).collect::<String>()
    };
    assert_eq!(printed(&doc), "HeaderOneTwo");
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    assert_eq!(sheets[0].print.range, formula);
    sheets[1].ensure_cell(4, 2).input = "1".into();
    doc.recalculate();
    assert_eq!(printed(&doc), "HeaderOneTwoThree");
}

#[test]
fn print_ifs_selects_first_match_and_preserves_error_kinds() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).input = "対象".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let eval = |s: &str| {
        dynamic_print_dimension_in_book(&sheets[0], sheets, Some(&s), 0).map(|v| v.0)
    };
    assert_eq!(eval("IFS(ISTEXT($A$1),3,TRUE,1/0)"), Some(3));
    assert_eq!(eval("_xlfn.IFS(ISTEXT($A$1),3,1/0,9)"), Some(3));
    assert_eq!(eval("IFNA(IFS(ISNUMBER($A$1),3),2)"), Some(2));
    assert_eq!(eval("IFNA(IFS(ISTEXT($A$1),1/0),2)"), None);
    assert_eq!(eval("IFERROR(IFS(ISTEXT($A$1),1/0),4)"), Some(4));
    assert_eq!(eval("IFS(ISTEXT($A$1),3,TRUE)"), None);
}

#[test]
fn multiple_print_criteria_align_sparse_offsets_and_propagate_errors() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[0];
    for (row, col, value) in [
        (1,1,"東京"), (2,1,"大阪"), (3,1,"東京"), (4,1,"東京"),
        (3,2,"2"), (4,2,"=NA()"), (5,2,"4"), (6,2,"8"),
        (7,3,"対象"), (8,3,"対象"), (9,3,"対象"), (10,3,"除外"),
        (1,4,"東京"),
    ] {
        sheet.ensure_cell(row, col).input = value.into();
    }
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let eval = |s: &str| dynamic_print_dimension_in_book(&sheets[0], sheets, Some(&s), 0).map(|v| v.0);
    for (function, expected) in [
        ("SUMIFS", 6), ("averageifs", 3), ("MAXIFS", 4), ("minifs", 2),
        ("_xlfn.MAXIFS", 4), ("_xlfn.MINIFS", 2),
    ] {
        assert_eq!(eval(&format!(r#"{function}($B$3:$B$6,$A$1:$A$4,$D$1,$C$7:$C$10,"対象")"#)), Some(expected));
    }
    assert_eq!(eval(r#"COUNTIFS($A:$A,"",$D:$D,"")"#), Some(1_048_572));
    assert_eq!(eval(r#"COUNTIFS($D:$D,"",$A:$A,"東京")"#), Some(2));
    assert_eq!(eval(r#"COUNTIFS($A:$A,"東京",$D:$D,"")"#), Some(2));
    assert_eq!(eval(r#"IFERROR(COUNTIFS($A$1:$A$3,"東京",$D:$D,""),7)"#), Some(7));
    assert_eq!(eval(r#"IFERROR(AVERAGEIFS($B$3:$B$6,$A$1:$A$4,"京都"),9)"#), Some(9));
    assert_eq!(eval(r#"IFNA(SUMIFS($B$3:$B$6,$A$1:$A$4,"大阪"),8)"#), Some(8));
}

#[test]
fn print_area_rounds_detail_rows_to_page_blocks_after_reopening() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let formula = "OFFSET($A$1,0,0,1+_xlfn.CEILING.MATH(COUNTA($A$2:$A$50),$B$1),2)";
    sheets[0].print.range = formula.into();
    sheets[0].ensure_cell(1, 2).input = "5".into();
    for row in 2..=6 {
        sheets[0].ensure_cell(row, 1).input = "商品".into();
    }
    doc.recalculate();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    for (item, block, last) in [("", "5", 6), ("追加", "5", 11), ("追加", "3", 7)] {
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        sheets[0].ensure_cell(7, 1).input = item.into();
        sheets[0].ensure_cell(1, 2).input = block.into();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert_eq!(sheets[0].print.range, formula);
        let regions = print_regions(None, 0, &sheets[0], sheets).unwrap();
        assert_eq!(regions.areas, [PrintRegion::Cells((1, 1, last, 2))]);
    }
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let eval = |s: &str| dynamic_print_dimension_in_book(&sheets[0], sheets, Some(&s), 0).map(|v| v.0);
    for (expr, expected) in [
        ("CEILING.MATH($B$1/2)", 2), ("FLOOR.MATH($B$1/2)", 1),
        ("_xlfn.FLOOR.PRECISE(8,-$B$1)", 6), ("ISO.CEILING(8,$B$1)", 9),
        ("CEILING.PRECISE(8,-$B$1)", 9), ("10+CEILING.MATH(-5,$B$1,1)", 4),
        ("10+_xlfn.FLOOR.MATH(-5,$B$1,1)", 7), ("10+FLOOR.MATH(-5,$B$1)", 4),
        ("$B$1+CEILING.MATH(7,0)", 3), ("CEILING.MATH($B$1*0.1,0.1)*10", 3),
    ] {
        assert_eq!(eval(expr), Some(expected), "{expr}");
    }
    assert_eq!(eval("FLOOR.PRECISE($B$1,2,1)"), None);
    assert_eq!(eval("CEILING.MATH($B$1,2,1,1)"), None);
}

#[test]
fn maxifs_print_area_follows_last_eligible_line_after_reopening() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[0];
    let formula = r#"OFFSET($A$1,0,0,1+_xlfn.MAXIFS($A:$A,$B:$B,"東京",$C:$C,"対象"),3)"#;
    sheet.print.range = formula.into();
    for (row, city, status) in [
        (2, "東京", "対象"), (3, "大阪", "対象"),
        (4, "東京", "対象"), (5, "東京", "除外"),
    ] {
        sheet.ensure_cell(row, 1).input = (row - 1).to_string();
        sheet.ensure_cell(row, 2).input = city.into();
        sheet.ensure_cell(row, 3).input = status.into();
    }
    doc.recalculate();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    for (exclude, last) in [(None, 4), (Some(4), 2), (Some(2), 1)] {
        if let Some(row) = exclude {
            let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
            sheets[0].ensure_cell(row, 3).input = "除外".into();
        }
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert_eq!(sheets[0].print.range, formula);
        let regions = print_regions(None, 0, &sheets[0], sheets).unwrap();
        assert_eq!(regions.areas, [PrintRegion::Cells((1, 1, last, 3))]);
    }
}

#[test]
fn averageif_controls_print_area_after_save_and_recalculation() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    let formula = r#"OFFSET($A$2,0,0,IFERROR(AVERAGEIF($C$1:$C$4,$E$1,$D$1),1),1)"#;
    sheet.print.range = formula.into();
    sheet.ensure_cell(1, 5).input = "印刷*".into();
    for (row, criterion, value) in [
        (1, "印刷対象", "2"),
        (2, "対象外", "99"),
        (3, "印刷対象", "4"),
        (4, "印刷対象", ""),
    ] {
        sheet.ensure_cell(row, 3).input = criterion.into();
        sheet.ensure_cell(row, 4).input = value.into();
    }
    doc.recalculate();

    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.range, formula);
    let region = |sheets: &[Sheet]| print_regions(None, 0, &sheets[0], sheets).unwrap().areas;
    assert_eq!(region(sheets), [PrintRegion::Cells((2, 1, 4, 1))]);
    sheets[0].ensure_cell(3, 4).input = "6".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(region(sheets), [PrintRegion::Cells((2, 1, 5, 1))]);
    sheets[0].ensure_cell(1, 5).input = "=NA()".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(region(sheets), [PrintRegion::Cells((2, 1, 2, 1))]);
    sheets[0].ensure_cell(1, 5).input = "印刷*".into();
    for row in [1, 3, 4] {
        sheets[0].ensure_cell(row, 3).input = "対象外".into();
    }
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(region(sheets), [PrintRegion::Cells((2, 1, 2, 1))]);
}

#[test]
fn print_aggregates_use_ranges_and_text_criteria_on_other_sheets() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let mut criteria = Sheet::new("印刷、条件");
    criteria.ensure_cell(1, 1).input = "印刷".into();
    criteria.ensure_cell(2, 1).input = "除外".into();
    criteria.ensure_cell(3, 1).input = "印刷".into();
    criteria.ensure_cell(1, 2).input = "印刷".into();
    let mut values = Sheet::new("集計");
    for (row, value) in [(1, "2"), (2, "30"), (3, "4")] {
        values.ensure_cell(row, 1).input = value.into();
    }
    let formula = "OFFSET($A$1,0,0,AVERAGEIF('印刷、条件'!$A$1:$A$3,'印刷、条件'!$B$1,集計!$A$1)+SUM(集計!$A$1:$A$1),1)";
    sheets[0].print.range = formula.into();
    sheets.extend([criteria, values]);
    doc.recalculate();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.range, formula);
    let regions = |sheets: &[Sheet]| print_regions(None, 0, &sheets[0], sheets).unwrap().areas;
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 5, 1))]);
    sheets[1].ensure_cell(1, 2).input = "除外".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 32, 1))]);
}

#[test]
fn aggregate_print_height_matches_cells_after_reopen() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[0];
    for (index, value) in ["2", "4", "4", "8", "9", "=SUBTOTAL(9,A1:A4)", "=1/0"].iter().enumerate() {
        sheet.ensure_cell(index as u32 + 1, 1).input = (*value).into();
    }
    sheet.hidden_rows.insert(5);
    sheet.ensure_cell(1, 4).input = "2".into();
    let cases = [
        ("AGGREGATE(9,3,$A$1:$A$7)", 18),
        ("AGGREGATE(9,2,$A$1:$A$7)", 27),
        ("AGGREGATE(9,7,$A$1:$A$7)", 36),
        ("AGGREGATE(9,6,$A$1:$A$7)", 45),
        ("AGGREGATE(3,1,$A$1:$A$7)", 5),
        ("AGGREGATE(3,3,$A$1:$A$7)", 4),
        ("AGGREGATE(12,3,$A$1:$A$7)", 4),
        ("AGGREGATE(13,3,$A$1:$A$7)", 4),
        ("AGGREGATE(14,3,$A$1:$A$7,$D$1)", 4),
        ("AGGREGATE(15,3,$A$1:$A$7,1)", 2),
        ("AGGREGATE(16,3,$A$1:$A$7,0.75)", 5),
        ("AGGREGATE(17,3,$A$1:$A$7,3)", 5),
        ("AGGREGATE(18,3,$A$1:$A$7,0.5)", 4),
        ("AGGREGATE(19,3,$A$1:$A$7,3)", 7),
        ("IFERROR(AGGREGATE(9,1,$A$1:$A$7),11)", 11),
        ("IFERROR(AGGREGATE(14,3,$A$1:$A$7,20),12)", 12),
    ];
    for (index, (expression, _)) in cases.iter().enumerate() {
        sheet.ensure_cell(index as u32 + 1, 3).input = format!("={expression}");
    }
    sheet.print.range = "OFFSET($B$1,0,0,_xlfn.AGGREGATE(9,3,$A$1:$A$7),1)".into();
    doc.recalculate();
    let mut saved = read(write(&doc).unwrap()).unwrap();
    saved.recalculate();
    for book in [&mut doc, &mut saved] {
        let Content::Sheets(sheets) = &mut book.content else { unreachable!() };
        assert_eq!(print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells((1, 2, 18, 2))]);
        for (index, (expression, height)) in cases.iter().enumerate() {
            let cell = sheets[0].cell(index as u32 + 1, 3).unwrap();
            assert_eq!(cell.number(), Some(f64::from(*height)), "{expression}: {}", cell.display);
            sheets[0].print.range = format!("OFFSET($B$1,0,0,{expression},1)");
            assert_eq!(print_regions(None, 0, &sheets[0], sheets).unwrap_or_else(|e| panic!("{expression}: {e}")).areas,
                [PrintRegion::Cells((1, 2, *height, 2))], "{expression}");
        }
    }
}

#[test]
fn wrapped_subtotals_do_not_inflate_grand_totals_or_print_height() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[0];
    sheet.print.range = "OFFSET($B$1,0,0,SUBTOTAL(109,$A$1:$A$6),1)".into();
    for (row, input) in [
        (1, "2"), (2, "3"), (3, "=ROUND(SUBTOTAL(9,A1:A2),0)"),
        (4, "=IFERROR(SUBTOTAL(109,A1:A2),0)"), (5, "=1*SUBTOTAL(9,A1:A2)"),
        (6, r#"=IF("SUBTOTAL("="",0,1)"#),
        (7, "=SUBTOTAL(109,A1:A6)"), (8, "=SUBTOTAL(2,A1:A6)"),
        (9, "=SUBTOTAL(103,A1:A6)"), (10, "=SUM(A1:A6)"),
    ] {
        sheet.ensure_cell(row, 1).input = input.into();
    }
    doc.recalculate();
    let mut saved = read(write(&doc).unwrap()).unwrap();
    saved.recalculate();
    for book in [&doc, &saved] {
        let Content::Sheets(sheets) = &book.content else { unreachable!() };
        let sheet = &sheets[0];
        for (row, expected) in [(3, 5.), (4, 5.), (5, 5.), (6, 1.), (7, 6.), (8, 3.), (9, 3.), (10, 21.)] {
            let cell = sheet.cell(row, 1).unwrap();
            assert_eq!(cell.number(), Some(expected), "{}: {}", cell.input, cell.display);
        }
        assert_eq!(print_regions(None, 0, sheet, sheets).unwrap().areas, [PrintRegion::Cells((1, 2, 6, 2))]);
    }
    assert!(!cell_contains_subtotal("'SUBTOTAL('!A1"));
    assert!(!cell_contains_subtotal("OtherSUBTOTAL(A1)"));
    assert!(cell_contains_subtotal("ROUND(_xlfn.AGGREGATE(9,3,A2:A7),0)"));
    assert!(!cell_contains_subtotal(r#"IF(A1,"AGGREGATE(9,3,A2:A7)",0)"#));
    assert!(cell_contains_subtotal("ROUND(subtotal(9,A1:A2),0)"));
}

#[test]
fn print_area_uses_cross_sheet_lookup_and_visible_subtotal() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let formula = "OFFSET($A$1,0,0,IFNA(INDEX('印刷設定'!$B$1:$B$2,MATCH($D$1,'印刷設定'!$A$1:$A$2,0)),1)+SUBTOTAL(109,'印刷設定'!$C$1:$C$2),1)";
    sheets[0].print.range = formula.into();
    sheets[0].ensure_cell(1, 4).input = "東京".into();
    let mut settings = Sheet::new("印刷設定");
    for (row, city, height, extra) in [(1, "東京", "4", "2"), (2, "大阪", "7", "9")] {
        settings.ensure_cell(row, 1).input = city.into();
        settings.ensure_cell(row, 2).input = height.into();
        settings.ensure_cell(row, 3).input = extra.into();
    }
    settings.hidden_rows.insert(2);
    sheets.push(settings);
    doc.recalculate();

    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let regions = |sheets: &[Sheet]| print_regions(None, 0, &sheets[0], sheets).unwrap().areas;
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.range, formula);
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 6, 1))]);
    sheets[0].ensure_cell(1, 4).input = "大阪".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 9, 1))]);
    sheets[0].ensure_cell(1, 4).input = "京都".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 3, 1))]);
    sheets[0].print.range =
        "OFFSET($A$1,0,0,SUBTOTAL(109,('印刷設定'!$C$1),('印刷設定'!$C$2)),1)".into();
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 2, 1))]);
    sheets[0].print.range =
        "OFFSET($A$1,0,0,SUBTOTAL(109,('印刷設定'!$C$2)+0,'印刷設定'!$C$1),1)".into();
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 11, 1))]);
    sheets[0].print.range = "OFFSET($A$1,0,0,SUBTOTAL(9,'印刷設定'!$C$1:$C$2),1)".into();
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 11, 1))]);

    let part = sheets[1].source_part.clone().unwrap();
    let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
    let mut worksheet = package.get(&part).unwrap();
    let mut filter = Element::new("autoFilter").with("ref", "A1:C2");
    let mut column = Element::new("filterColumn").with("colId", "0");
    let mut conditions = Element::new("filters");
    conditions.push(Element::new("filter").with("val", "東京"));
    column.push(conditions);
    filter.push(column);
    worksheet.push(filter);
    package.put(&part, &worksheet);
    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert!(sheets[1].filtered_print_rows.contains(&2));
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 2, 1))]);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "OFFSET($A$1,0,0,SUBTOTAL(9,('印刷設定'!$C$1:$C$2)),1)".into();
    crate::sheet_edit::apply(
        &mut doc,
        1,
        crate::sheet_edit::Axis::Column,
        crate::sheet_edit::Action::Insert,
        3,
        1,
    )
    .unwrap();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert!(sheets[0].print.range.contains("('印刷設定'!$D$1:$D$2)"));
    assert_eq!(regions(sheets), [PrintRegion::Cells((1, 1, 2, 1))]);
}

#[test]
fn print_area_count_ranges_follow_other_sheets_after_save() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = r#"OFFSET($A$1,0,0,COUNT('設定'!$A$1:$A$3,TRUE,,"2","文字",#N/A)+COUNTA($B$1,'設定'!$A$1:$A$3,"",#N/A,)+COUNTBLANK('設定'!$B$1:$B$3)+COUNT()+COUNTA(),1)"#.into();
    sheets[0].ensure_cell(1, 2).input = "見出し".into();
    let mut control = Sheet::new("設定");
    control.ensure_cell(1, 1).input = "12".into();
    control.ensure_cell(2, 1).input = "文字".into();
    control.ensure_cell(1, 2).input = "0".into();
    control.ensure_cell(2, 2).input = "=\"\"".into();
    sheets.push(control);
    doc.recalculate();

    let mut doc = read(write(&doc).unwrap()).unwrap();
    doc.recalculate();
    let regions = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        print_regions(None, 0, &sheets[0], sheets).unwrap().areas
    };
    assert_eq!(regions(&doc), [PrintRegion::Cells((1, 1, 10, 1))]);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[1].ensure_cell(3, 1).input = "24".into();
    doc.recalculate();
    assert_eq!(regions(&doc), [PrintRegion::Cells((1, 1, 12, 1))]);
}

#[test]
fn print_area_arguments_use_cells_on_other_sheets() {
    use crate::sheet_edit::{Action, Axis};
    for formula in [
        "OFFSET($A$2,0,0,'印刷 設定 VIỆT'!$C$1,1)",
        "$A$2:INDEX($A$2:$B$5,'印刷 設定 VIỆT'!$C$1,1)",
    ] {
        let mut doc = Document::new(crate::model::Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = formula.into();
        let mut control = Sheet::new("印刷 設定 Việt");
        control.ensure_cell(1, 3).input = "2".into();
        sheets.push(control);
        doc.recalculate();
        let mut doc = read(write(&doc).unwrap()).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert_eq!(
            print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells((2, 1, 3, 1))]
        );
        sheets[1].ensure_cell(1, 3).input = "3".into();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells((2, 1, 4, 1))]
        );
        assert!(
            resolve_print_regions_in_book(
                None,
                0,
                &sheets[0],
                sheets,
                "OFFSET('印刷 設定 VIỆT'!$A$2,0,0,2,1)",
                PrintRangeUse::Render
            )
            .is_err()
        );
        crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Insert, 1, 1).unwrap();
        crate::sheet_edit::apply(&mut doc, 1, Axis::Column, Action::Insert, 1, 1).unwrap();
        let mut doc = read(write(&doc).unwrap()).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert!(sheets[0].print.range.to_lowercase().contains("'印刷 設定 việt'!$d$2"));
        assert_eq!(
            print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells((2, 1, 4, 1))]
        );
        assert!(crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Delete, 2, 1).is_err());
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 4).unwrap().number(), Some(3.));
        sheets[0].print.range.push_str(",A1");
        crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Delete, 2, 1).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells((1, 1, 1, 1))]
        );
    }
}

#[test]
fn named_print_areas_track_values_and_row_insertion() {
    use crate::sheet_edit::{Action, Axis};
    for formula in [
        "OFFSET(PrintAnchor,0,0,$C$1,1)",
        "StartCell:INDEX(PrintAnchor,$C$1,1)",
    ] {
        let mut doc = Document::new(crate::model::Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = "A1:A4".into();
        sheets[0].ensure_cell(1, 3).input = "2".into();
        for (row, value) in [(1, "範囲外"), (2, "東京"), (3, "大阪"), (4, "福岡")] {
            sheets[0].ensure_cell(row, 1).input = value.into();
        }
        doc.recalculate();
        let mut package = write(&doc).unwrap();
        let part = "xl/workbook.xml";
        let mut book = package.get(part).unwrap();
        let names = book.child_mut("definedNames").unwrap();
        let area = names
            .elements_mut()
            .find(|entry| entry.attr("name") == Some("_xlnm.Print_Area"))
            .unwrap();
        area.children = vec![Node::Text(formula.into())];
        for (name, value, local) in [
            ("PrintAnchor", "'Sheet1'!$A$1", false),
            ("PrintAnchor", "AnchorAlias", true),
            ("AnchorAlias", "'Sheet1'!$A$2:$B$5", false),
            ("StartCell", "'Sheet1'!$A$2", false),
        ] {
            let mut entry = names.value_child("definedName", value).with("name", name);
            if local {
                entry.set("localSheetId", "0");
            }
            names.push(entry);
        }
        package.put(part, &book);
        let mut doc = read(package).unwrap();
        doc.recalculate();
        let resolved = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            print_regions(doc.package.as_deref(), 0, &sheets[0], sheets)
                .unwrap()
                .areas
        };
        assert_eq!(resolved(&doc), [PrintRegion::Cells((2, 1, 3, 1))]);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, 3).input = "3".into();
        doc.recalculate();
        assert_eq!(resolved(&doc), [PrintRegion::Cells((2, 1, 4, 1))]);
        let pages = crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
        let text: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("福岡") && !text.contains("範囲外"));
        crate::sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
        let mut doc = read(write(&doc).unwrap()).unwrap();
        doc.recalculate();
        assert_eq!(resolved(&doc), [PrintRegion::Cells((3, 1, 5, 1))]);
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.range, formula);
        assert!(crate::sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 3, 4).is_err());
        assert_eq!(resolved(&doc), [PrintRegion::Cells((3, 1, 5, 1))]);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = format!("{formula},A1:A1");
        crate::sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 3, 4).unwrap();
        let mut doc = read(write(&doc).unwrap()).unwrap();
        doc.recalculate();
        assert_eq!(resolved(&doc), [PrintRegion::Cells((1, 1, 1, 1))]);
    }
}

#[test]
fn deleting_an_index_area_keeps_its_selected_named_area() {
    let scope = NS;
    let mut book = Element::new("workbook").with("xmlns", scope);
    let mut names = book.new_child("definedNames");
    names.push(
        names
            .value_child("definedName", "#REF!")
            .with("name", "Deleted"),
    );
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$A$2:$B$5")
            .with("name", "Kept"),
    );
    book.push(names);
    assert_eq!(
        remove_deleted_named_print_regions(&book, 0, "Sheet1", "INDEX((Deleted,Kept),2,0,2),A1"),
        Some("INDEX(Kept,2,0,1),A1".into())
    );
    assert_eq!(
        remove_deleted_named_print_regions(&book, 0, "Sheet1", "INDEX((Kept,Deleted),2,0,2),A1"),
        Some("A1".into())
    );
    let named =
        remove_deleted_named_print_regions(&book, 0, "Sheet1", "INDEX((Deleted,Kept),2,0,$F$1),A1")
            .unwrap();
    let direct = move_print_range_member(
        "Sheet1",
        "INDEX(($A$1:$B$1,$A$2:$B$5),2,0,$F$1)",
        true,
        |region| (region != PrintRegion::Cells((1, 1, 1, 2))).then_some(region),
    )
    .unwrap()
    .unwrap();
    assert!(named.contains("IF(") && direct.contains("IF("));
    let names = book.child("definedNames").unwrap();
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    for (selection, expected) in [
        (
            "2",
            vec![
                PrintRegion::Cells((3, 1, 3, 2)),
                PrintRegion::Cells((1, 1, 1, 1)),
            ],
        ),
        ("1", vec![PrintRegion::Cells((1, 1, 1, 1))]),
    ] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, 6).input = selection.into();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        for formula in [&named, &format!("{direct},A1")] {
            assert_eq!(
                resolve_print_regions(Some(names), 0, &sheets[0], formula, PrintRangeUse::Render)
                    .unwrap()
                    .areas,
                expected
            );
            assert!(
                resolve_print_regions(Some(names), 0, &sheets[0], formula, PrintRangeUse::Validate)
                    .is_ok()
            );
        }
    }
}

#[test]
fn standalone_index_print_area_can_select_a_named_area() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 3).input = "2".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let mut names = Element::new("definedNames");
    names.push(Element::value("definedName", "'Sheet1'!$A$2:$B$5").with("name", "FirstArea"));
    names.push(Element::value("definedName", "'Sheet1'!$A$7:$B$9").with("name", "SecondArea"));
    let resolved = resolve_print_regions(
        Some(&names),
        0,
        &sheets[0],
        "INDEX((FirstArea,SecondArea),$C$1,0,2)",
        PrintRangeUse::Render,
    )
    .unwrap();
    assert_eq!(resolved.areas, [PrintRegion::Cells((8, 1, 8, 2))]);
    assert!(resolved.has_dynamic_range);
}

#[test]
fn overlapping_dynamic_print_areas_are_counted_by_layout_after_deduplication() {
    let sheet = Sheet::new("Data");
    let formula = "OFFSET($A$1,0,0,600000,1),OFFSET($A$1,100000,0,600000,1)";
    for purpose in [PrintRangeUse::Render, PrintRangeUse::Validate] {
        let resolved = resolve_print_regions(None, 0, &sheet, formula, purpose).unwrap();
        assert!(resolved.has_dynamic_range);
        assert_eq!(
            resolved.areas,
            [
                PrintRegion::Cells((1, 1, 600_000, 1)),
                PrintRegion::Cells((100_001, 1, 700_000, 1)),
            ]
        );
    }
    let too_large = "OFFSET($A$1,0,0,600000,1),OFFSET($A$1,400001,0,600000,1)";
    let error = resolve_print_regions(None, 0, &sheet, too_large, PrintRangeUse::Validate)
        .err()
        .unwrap();
    assert!(error.contains("100万セル"));
}

#[test]
fn dynamic_print_area_accepts_whitespace_before_the_formula_marker() {
    let sheet = Sheet::new("Data");
    let resolved = resolve_print_regions(
        None,
        0,
        &sheet,
        "  = OFFSET($A$1,0,1)  ",
        PrintRangeUse::Render,
    )
    .unwrap();
    assert_eq!(resolved.areas, [PrintRegion::Cells((1, 2, 1, 2))]);
}

#[test]
fn replacing_one_axis_of_a_named_title_keeps_the_other_axis_formula() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 3).input = "2".into();
    sheets[0].print.print_title_formula = Some("BothAxes".into());
    doc.recalculate();
    let mut package = write(&doc).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut names = book.child("definedNames").unwrap().clone();
    names.push(
        names
            .value_child("definedName", "RowTitle,ColumnTitle")
            .with("name", "BothAxes"),
    );
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$1:$1")
            .with("name", "RowTitle"),
    );
    names.push(
        names
            .value_child("definedName", "OFFSET($A:$A,0,$C$1-1)")
            .with("name", "ColumnTitle"),
    );
    book.remove("definedNames");
    book.push(names);
    package.put("xl/workbook.xml", &book);
    let doc = read(package).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let package = doc.package.as_deref();
    assert_eq!(
        replace_print_title_axis(&sheets[0], sheets, 0, package, false, "")
            .unwrap()
            .as_deref(),
        Some("ColumnTitle"),
    );
    assert_eq!(
        replace_print_title_axis(&sheets[0], sheets, 0, package, true, "D:D")
            .unwrap()
            .as_deref(),
        Some("RowTitle,'Sheet1'!$D:$D"),
    );
}

#[test]
fn explicitly_global_print_names_survive_roundtrip_with_local_shadows() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "A1:A3".into();
    sheets[0].print.repeat_rows = "1:1".into();
    let mut package = write(&doc).unwrap();
    let part = "xl/workbook.xml";
    let mut book = package.get(part).unwrap();
    let names = book.child_mut("definedNames").unwrap();
    let area = "[0]!Body";
    let body = "OFFSET([0]!Anchor,0,0,[0]!CountRows,1)";
    let titles = "[0]!TitleRows";
    for entry in names.elements_mut() {
        let formula = match entry.attr("name") {
            Some("_xlnm.Print_Area") => area,
            Some("_xlnm.Print_Titles") => titles,
            _ => continue,
        };
        entry.children = vec![Node::Text(formula.into())];
    }
    for (name, global, local) in [
        ("Body", body, "'Sheet1'!$A$10"),
        ("Anchor", "'Sheet1'!$B$2", "'Sheet1'!$D$8"),
        ("CountRows", "3", "7"),
        ("TitleRows", "'Sheet1'!$1:$1", "'Sheet1'!$5:$5"),
    ] {
        names.push(names.value_child("definedName", global).with("name", name));
        names.push(
            names
                .value_child("definedName", local)
                .with("name", name)
                .with("localSheetId", "0"),
        );
    }
    assert!(parse_print_titles("[1]!TitleRows", "Sheet1", names, 0).is_none());
    package.put(part, &book);
    let mut doc = read(package).unwrap();
    let check = |doc: &Document, expected, rows| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let package = doc.package.as_deref();
        assert!(print_input_is_defined_name(package, 0, "[0]!Anchor").unwrap());
        assert!(!print_input_is_defined_name(package, 0, "[1]!Anchor").unwrap());
        assert_eq!(sheets[0].print.range, area);
        assert_eq!(
            print_regions(package, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells(expected)]
        );
        let print = print_title_settings(&sheets[0], sheets, package).unwrap();
        assert_eq!(print.repeat_rows, rows);
        assert_eq!(print.print_title_formula.as_deref(), Some(titles));
    };
    check(&doc, (2, 2, 4, 2), "1:1");

    use crate::sheet_edit::{Action, Axis, apply};
    apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    check(&doc, (3, 3, 5, 3), "2:2");

    apply(&mut doc, 0, Axis::Row, Action::Delete, 1, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 1, 1).unwrap();
    check(&read(write(&doc).unwrap()).unwrap(), (2, 2, 4, 2), "1:1");
}

#[test]
fn print_area_and_titles_use_named_numeric_arguments() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "A1:A3".into();
    sheets[0].print.repeat_rows = "2:2".into();
    let mut controls = Sheet::new("設定表");
    controls.ensure_cell(1, 3).input = "2".into();
    sheets.push(controls);
    doc.recalculate();
    let mut package = write(&doc).unwrap();
    let part = "xl/workbook.xml";
    let mut book = package.get(part).unwrap();
    let names = book.child_mut("definedNames").unwrap();
    let area_formula = "OFFSET($A$1,0,0,PrintCount+1,1)";
    let title_formula = "INDEX($1:$4,PrintCount,0)";
    for entry in names.elements_mut() {
        let formula = match entry.attr("name") {
            Some("_xlnm.Print_Area") => area_formula,
            Some("_xlnm.Print_Titles") => title_formula,
            _ => continue,
        };
        entry.children = vec![Node::Text(formula.into())];
    }
    for (name, formula, local) in [
        ("PrintCount", "1", false),
        ("PrintCount", "=CountAlias", true),
        ("CountAlias", "='設定表'!$C$1", false),
        ("CycleA", "CycleB", false),
        ("CycleB", "CycleA", false),
    ] {
        let mut entry = names.value_child("definedName", formula).with("name", name);
        if local {
            entry.set("localSheetId", "0");
        }
        names.push(entry);
    }
    assert!(parse_print_titles("INDEX($1:$4,CycleA,0)", "Sheet1", names, 0).is_none());
    package.put(part, &book);
    let mut doc = read(package).unwrap();
    for (value, rows, title) in [("2", 3, "2:2"), ("3", 4, "3:3")] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(1, 3).input = value.into();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            print_regions(doc.package.as_deref(), 0, &sheets[0], sheets)
                .unwrap()
                .areas,
            [PrintRegion::Cells((1, 1, rows, 1))]
        );
        let print = print_title_settings(&sheets[0], sheets, doc.package.as_deref()).unwrap();
        assert_eq!(print.repeat_rows, title);
    }
    let doc = read(write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.range, area_formula);
    assert_eq!(
        sheets[0].print.print_title_formula.as_deref(),
        Some(title_formula)
    );
    assert_eq!(sheets[0].print.repeat_rows, "3:3");
}

#[test]
fn print_title_controls_follow_other_sheet_edits() {
    use crate::sheet_edit::{Action, Axis};
    for named in [false, true] {
        let mut doc = Document::new(crate::model::Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.print.repeat_rows = "2:2".into();
        sheet.print.repeat_columns = "A:A".into();
        let formula = if named {
            "TitleAlias,'Sheet1'!$A:$A"
        } else {
            "OFFSET($1:$1,'設定表'!$C$1-1,0),'Sheet1'!$A:$A"
        };
        sheet.print.print_title_formula = Some(formula.into());
        let mut control = Sheet::new("設定表");
        control.ensure_cell(1, 3).input = "2".into();
        sheets.push(control);
        doc.recalculate();
        let mut package = write(&doc).unwrap();
        if named {
            let part = "xl/workbook.xml";
            let mut book = package.get(part).unwrap();
            let names = book.child_mut("definedNames").unwrap();
            names.push(
                names
                    .value_child("definedName", "TitleRows")
                    .with("name", "TitleAlias"),
            );
            names.push(
                names
                    .value_child("definedName", "INDEX($1:$4,'設定表'!$C$1,0)")
                    .with("name", "TitleRows")
                    .with("localSheetId", "0"),
            );
            package.put(part, &book);
        }
        let mut doc = read(package).unwrap();
        doc.recalculate();
        crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Insert, 1, 1).unwrap();
        crate::sheet_edit::apply(&mut doc, 1, Axis::Column, Action::Insert, 1, 1).unwrap();
        let saved = write(&doc).unwrap();
        let book = saved.get("xl/workbook.xml").unwrap();
        let name = if named {
            "TitleRows"
        } else {
            "_xlnm.Print_Titles"
        };
        let entry = book
            .child("definedNames")
            .unwrap()
            .elements()
            .find(|entry| entry.attr("name") == Some(name))
            .unwrap();
        assert!(entry.text().contains("'設定表'!$D$2"));
        let mut doc = read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let print = print_title_settings(&sheets[0], sheets, doc.package.as_deref()).unwrap();
        assert_eq!(print.repeat_rows, "2:2");
        assert_eq!(print.repeat_columns, "A:A");
        crate::sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Delete, 2, 1).unwrap();
        let doc = read(write(&doc).unwrap()).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert!(sheets[0].print.unsupported_print_titles.is_empty());
        assert!(sheets[0].print.repeat_rows.is_empty());
        assert_eq!(sheets[0].print.repeat_columns, "A:A");
    }
}

#[test]
fn static_named_print_titles_follow_changed_definitions_without_reopening() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.print_title_formula = Some("HeadingRows".into());
    let mut package = write(&doc).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let names = book.child_mut("definedNames").unwrap();
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$1:$1")
            .with("name", "HeadingRows"),
    );
    package.put("xl/workbook.xml", &book);
    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "1:1");

    let key = crate::defined_names::Key {
        name: "HeadingRows".into(),
        scope: None,
    };
    assert!(
        crate::defined_names::apply(
            &mut doc,
            Some(&key),
            crate::defined_names::Entry {
                key: key.clone(),
                formula: Some("'Sheet1'!$2:$3".into()),
                hidden: false,
            },
        )
        .unwrap()
    );
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    // A cached range can outlive a package update, for instance during history replay.
    sheets[0].print.repeat_rows = "1:1".into();
    let updated = print_title_settings(&sheets[0], sheets, doc.package.as_deref()).unwrap();
    assert_eq!(updated.repeat_rows, "2:3");
    assert_eq!(updated.print_title_formula.as_deref(), Some("HeadingRows"));
    let reopened = read(write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "2:3");
    assert_eq!(
        sheets[0].print.print_title_formula.as_deref(),
        Some("HeadingRows")
    );
}

#[test]
fn cell_driven_print_titles_update_after_value_edits() {
    for (formula, control_sheet) in [
        ("OFFSET($1:$1,$C$1-1,0)", 0),
        ("INDEX($1:$4,$C$1,0)", 0),
        ("OFFSET($1:$1,'見出し 設定'!$C$1-1,0)", 1),
        ("INDEX($1:$4,'見出し 設定'!$C$1,0)", 1),
    ] {
        let mut doc = Document::new(crate::model::Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.print.range = "A1:A4".into();
        sheet.print.row_breaks = vec![2];
        sheet.print.repeat_rows = "1:1".into();
        sheet.print.print_title_formula = Some(formula.into());
        for (row, text) in [(1, "見出し甲"), (2, "見出し乙"), (3, "東京"), (4, "大阪")]
        {
            sheet.ensure_cell(row, 1).input = text.into();
        }
        if control_sheet == 1 {
            let mut settings = Sheet::new("見出し 設定");
            settings.visibility = SheetVisibility::Hidden;
            sheets.push(settings);
        }
        sheets[control_sheet].ensure_cell(1, 3).input = "1".into();
        doc.recalculate();
        let mut doc = read(write(&doc).unwrap()).unwrap();
        for (value, expected, excluded) in
            [("1", "見出し甲", "見出し乙"), ("2", "見出し乙", "見出し甲")]
        {
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[control_sheet].ensure_cell(1, 3).input = value.into();
            doc.recalculate();
            let pages =
                crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 2);
            let text: String = pages[1]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert!(
                text.contains(expected) && !text.contains(excluded),
                "{formula}: {text}"
            );
        }
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[control_sheet].ensure_cell(1, 3).input = "-1".into();
        doc.recalculate();
        assert!(crate::layout::pages(&doc, &mut crate::layout::TextEngine::default()).is_err());
        let mut doc = read(write(&doc).unwrap()).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.unsupported_print_titles, [formula]);
        sheets[control_sheet].ensure_cell(1, 3).input = "2".into();
        doc.recalculate();
        assert_eq!(
            crate::layout::pages(&doc, &mut crate::layout::TextEngine::default())
                .unwrap()
                .len(),
            2
        );
    }
}

#[test]
fn editing_rows_relocates_index_print_titles_before_and_after_the_anchor() {
    use crate::sheet_edit::{Action, Axis};
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.repeat_rows = "2:2".into();
    let original = "INDEX($A$1:$XFD$4,2,0)";
    sheets[0].print.print_title_formula = Some(original.into());
    sheets[0].ensure_cell(2, 1).input = "売上集計".into();
    let mut doc = read(write(&doc).unwrap()).unwrap();
    crate::sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(
        sheets[0].print.print_title_formula.as_deref(),
        Some(original)
    );
    assert_eq!(sheets[0].print.repeat_rows, "2:2");
    for (action, at, expected, formula) in [
        (Action::Insert, 1, "3:3", "INDEX($2:$5,2,0)"),
        (Action::Delete, 2, "2:2", "'Sheet1'!$2:$2"),
    ] {
        crate::sheet_edit::apply(&mut doc, 0, Axis::Row, action, at, 1).unwrap();
        let package = write(&doc).unwrap();
        let book = package.get("xl/workbook.xml").unwrap();
        let names = book.child("definedNames").unwrap();
        let title = names
            .elements()
            .find(|entry| entry.attr("name") == Some("_xlnm.Print_Titles"))
            .unwrap();
        assert_eq!(title.text(), formula);
        doc = read(package).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.repeat_rows, expected);
    }
}

#[test]
fn index_print_titles_resolve_whole_rows_and_columns() {
    let mut names = Element::new("definedNames");
    names.push(Element::value("definedName", "'Data'!$1:$5").with("name", "TitleRows"));
    for (formula, rows, columns) in [
        ("INDEX(TitleRows,2,0)", "2:2", ""),
        ("'Data'!$2:INDEX(TitleRows,4,0)", "2:4", ""),
        ("$A$2:$XFD$2:INDEX(TitleRows,4,0)", "2:4", ""),
        ("INDEX(('Data'!$A:$B,'Data'!$D:$F),0,2,2)", "", "E:E"),
        ("$B:$B:INDEX($A:$D,0,4)", "", "B:D"),
        ("INDEX($4:$4,,0),INDEX($C:$C,0)", "4:4", "C:C"),
    ] {
        assert_eq!(
            parse_print_titles(formula, "Data", &names, 0),
            Some((rows.into(), columns.into(), true)),
            "{formula}"
        );
    }
    for formula in [
        "INDEX($A$1:$D$6,2,0)",
        "INDEX($1:$6,7,0)",
        "INDEX('Other'!$1:$6,2,0)",
        "INDEX(TitleRows,$A$1,0)",
        "INDEX($1:$1048576,0,0)",
    ] {
        assert!(
            parse_print_titles(formula, "Data", &names, 0).is_none(),
            "{formula}"
        );
    }
}

#[test]
fn offset_print_titles_resolve_named_anchors_and_keep_the_formula_on_save() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "A1:A4".into();
    sheet.print.row_breaks = vec![2];
    for (row, value) in [(1, "表題"), (2, "売上集計"), (3, "東京"), (4, "大阪")] {
        sheet.ensure_cell(row, 1).input = value.into();
    }
    doc.recalculate();
    let mut package = write(&doc).unwrap();
    let workbook_part = "xl/workbook.xml";
    let mut workbook = package.get(workbook_part).unwrap();
    let formula = "OFFSET(TitleAlias,1,0),OFFSET(Sheet1!$A$1,0,0,1048576,1)";
    let mut names = workbook
        .child("definedNames")
        .cloned()
        .unwrap_or_else(|| workbook.new_child("definedNames"));
    for (name, definition, local) in [
        ("_xlnm.Print_Titles", formula, true),
        ("TitleAlias", "TitleAnchor", false),
        ("TitleAnchor", "'Sheet1'!$1:$2", false),
        ("TitleAnchor", "$A$1:$XFD$1", true),
        ("TitleGrid", "$A$1:$XFD$1048576", true),
        ("TitleGridAlias", "TitleGrid", true),
        ("Circular", "OFFSET(Circular,1,0)", false),
        ("Disjoint", "$1:$1,$3:$3", false),
        ("Relative", "1:1", false),
    ] {
        let mut entry = names
            .value_child("definedName", definition)
            .with("name", name);
        if local {
            entry.set("localSheetId", "0");
        }
        names.push(entry);
    }
    assert_eq!(
        parse_print_titles("Sheet1!$A$1:$XFD$2", "Sheet1", &names, 0),
        Some(("1:2".into(), String::new(), true))
    );
    assert!(parse_print_titles("Sheet1!$A$1:$XFC$2", "Sheet1", &names, 0).is_none());
    assert_eq!(
        parse_print_titles(
            "INDEX(TitleGridAlias,2,0),INDEX(TitleGrid,0,3)",
            "Sheet1",
            &names,
            0
        ),
        Some(("2:2".into(), "C:C".into(), true))
    );
    assert!(parse_print_titles("TitleGridAlias", "Sheet1", &names, 0).is_none());
    for invalid in ["Circular", "Disjoint", "Relative"] {
        assert!(
            parse_print_titles(&format!("OFFSET({invalid},1,0)"), "Sheet1", &names, 0).is_none()
        );
    }
    names.children.retain(|child| {
        !matches!(child, Node::Element(entry)
        if matches!(entry.attr("name"), Some("Circular" | "Disjoint" | "Relative")))
    });
    workbook.remove("definedNames");
    workbook.push(names);
    package.put(workbook_part, &workbook);

    let mut reopened = read(package).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "2:2");
    assert_eq!(sheets[0].print.repeat_columns, "A:A");
    let pages = crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    let second: String = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(second.contains("売上集計") && second.contains("大阪") && !second.contains("表題"));
    let saved = write(&reopened).unwrap();
    let book = saved.get(workbook_part).unwrap();
    let names = book.child("definedNames").unwrap();
    let titles = names
        .elements()
        .find(|entry| entry.attr("name") == Some("_xlnm.Print_Titles"))
        .unwrap();
    assert_eq!(titles.text(), formula);
    let mut edited = read(saved.clone()).unwrap();
    crate::sheet_edit::apply(
        &mut edited,
        0,
        crate::sheet_edit::Axis::Column,
        crate::sheet_edit::Action::Insert,
        2,
        1,
    )
    .unwrap();
    let edited = write(&edited).unwrap();
    let book = edited.get(workbook_part).unwrap();
    let names = book.child("definedNames").unwrap();
    assert!(names.elements().any(|entry| entry.attr("name") == Some("TitleAnchor") && entry.text() == "$A$1:$XFD$1"));
    assert!(names.elements().any(
        |entry| entry.attr("name") == Some("TitleGrid") && entry.text() == "$A$1:$XFD$1048576"
    ));
    let edited = read(edited).unwrap();
    let Content::Sheets(sheets) = &edited.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "2:2");
    let reopened = read(saved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "2:2");
    let mut index = reopened.clone();
    let Content::Sheets(sheets) = &mut index.content else {
        unreachable!()
    };
    let formula = "INDEX($1:$4,2,0)";
    sheets[0].print.repeat_columns.clear();
    sheets[0].print.print_title_formula = Some(formula.into());
    let written = write(&index).unwrap();
    let book = written.get(workbook_part).unwrap();
    let titles = book
        .child("definedNames")
        .unwrap()
        .elements()
        .find(|entry| entry.attr("name") == Some("_xlnm.Print_Titles"))
        .unwrap();
    assert_eq!(titles.text(), formula);
    let written = read(written).unwrap();
    let Content::Sheets(sheets) = &written.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "2:2");
}

fn offset_print_title(sheet: &str, arguments: &[&str]) -> Option<PrintRegion> {
    let region = absolute_sheet_print_region(sheet, arguments.first()?)?;
    offset_print_title_from_region((sheet, None), arguments, region)
}

fn print_title_number(
    (sheet, values): PrintTitleContext<'_>,
    argument: Option<&&str>,
    default: i64,
) -> Option<i64> {
    if let Some((values, sheets)) = values {
        dynamic_print_dimension_in_book(values, sheets, argument, default).map(|(number, _)| number)
    } else {
        argument
            .filter(|argument| !argument.is_empty())
            .map_or(Some(default), |argument| {
                static_print_expression(sheet, argument)
            })
    }
}

fn offset_print_title_from_region(
    context: PrintTitleContext<'_>,
    arguments: &[&str],
    region: PrintRegion,
) -> Option<PrintRegion> {
    if !(3..=5).contains(&arguments.len()) {
        return None;
    }
    let (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
    let number = |index, default| print_title_number(context, arguments.get(index), default);
    let height = number(3, i64::from(bottom - top + 1)).filter(|&value| value > 0)?;
    let width = number(4, i64::from(right - left + 1)).filter(|&value| value > 0)?;
    let top = i64::from(top).checked_add(number(1, 0)?)?;
    let left = i64::from(left).checked_add(number(2, 0)?)?;
    let bottom = top.checked_add(height - 1)?;
    let right = left.checked_add(width - 1)?;
    if top < 1 || left < 1 || bottom > 1_048_576 || right > 16_384 {
        return None;
    }
    match (
        left == 1 && right == 16_384,
        top == 1 && bottom == 1_048_576,
    ) {
        (true, false) => Some(PrintRegion::Rows(top as u32, bottom as u32)),
        (false, true) => Some(PrintRegion::Columns(left as u32, right as u32)),
        _ => None,
    }
}

fn title_formula_reference(
    context: PrintTitleContext<'_>,
    value: &str,
    definitions: &BTreeMap<(String, bool), Option<&Element>>,
    depth: usize,
) -> Result<PrintRegion> {
    let (sheet, _) = context;
    if let Some(region) = absolute_sheet_print_region(sheet, value) {
        return Ok(region);
    }
    let reference = print_name_reference(value, sheet)
        .ok_or("繰り返し見出しには同じシートを指定してください")?;
    let definition = print_name_definition(definitions, reference)
        .ok_or("繰り返し見出しの基準範囲の名前定義を解決できません")?;
    let mut result = ResolvedPrintRegions::default();
    expand_print_regions(
        &definition.text(),
        context,
        None,
        definitions,
        depth + 1,
        &mut result,
    )?;
    let [region] = result.areas.as_slice() else {
        return Err("繰り返し見出しの基準範囲は1領域にしてください".into());
    };
    Ok(*region)
}

fn index_print_title(
    context: PrintTitleContext<'_>,
    start: Option<&str>,
    arguments: &[&str],
    definitions: &BTreeMap<(String, bool), Option<&Element>>,
    depth: usize,
) -> Option<PrintRegion> {
    let (sheet, _) = context;
    if !(2..=4).contains(&arguments.len()) {
        return None;
    }
    let number = |index, default| print_title_number(context, arguments.get(index), default);
    let references = index_reference_members(arguments[0]);
    let selected = usize::try_from(number(3, 1)?).ok()?.checked_sub(1)?;
    let regions = references
        .into_iter()
        .map(|reference| title_formula_reference(context, reference, definitions, depth))
        .collect::<Result<Vec<_>>>()
        .ok()?;
    let bounds = regions.get(selected)?.bounds((1_048_576, 16_384));
    let both_omitted =
        arguments[1].is_empty() && arguments.get(2).is_none_or(|value| value.is_empty());
    let axis = |first: u32, last: u32, number: i64| match u32::try_from(number).ok()? {
        0 => Some((first, last)),
        index if index <= last - first + 1 => {
            let position = first + index - 1;
            Some((position, position))
        }
        _ => None,
    };
    let (top, bottom) = axis(
        bounds.0,
        bounds.2,
        number(
            1,
            if both_omitted {
                0
            } else if bounds.0 == bounds.2 {
                1
            } else {
                -1
            },
        )?,
    )?;
    let (left, right) = axis(
        bounds.1,
        bounds.3,
        number(
            2,
            if both_omitted {
                0
            } else if bounds.1 == bounds.3 {
                1
            } else {
                -1
            },
        )?,
    )?;
    let title = rectangular_print_title((top, left, bottom, right))?;
    let Some(start) = start else {
        return Some(title);
    };
    let start = title_formula_reference(context, start, definitions, depth)
        .ok()
        .or_else(|| index_title_start(sheet, start))?;
    let start = match start {
        PrintRegion::Cells(cells) => rectangular_print_title(cells)?,
        region => region,
    };
    match (start, title) {
        (PrintRegion::Rows(a, b), PrintRegion::Rows(c, d)) => {
            Some(PrintRegion::Rows(a.min(c), b.max(d)))
        }
        (PrintRegion::Columns(a, b), PrintRegion::Columns(c, d)) => {
            Some(PrintRegion::Columns(a.min(c), b.max(d)))
        }
        _ => None,
    }
}

fn index_title_start(sheet: &str, start: &str) -> Option<PrintRegion> {
    let local = local_print_reference(start, sheet)?;
    absolute_sheet_print_region(sheet, &format!("{local}:{local}"))
}

pub(super) fn index_title_arguments(area: &str) -> Option<(Option<&str>, Vec<&str>)> {
    print_function_arguments(area, "INDEX")
        .map(|args| (None, args))
        .or_else(|| index_print_arguments(area).map(|(start, args)| (Some(start), args)))
}

pub(super) fn expand_print_aliases(
    formula: &str,
    sheet: &str,
    names: &Element,
    index: usize,
) -> Option<Vec<String>> {
    let definitions = print_name_definitions(names, index);
    let mut expanded = Vec::new();
    expand_title_aliases(
        formula,
        sheet,
        &definitions,
        0,
        &mut expanded,
        &mut Default::default(),
    )?;
    Some(expanded)
}

fn expand_title_aliases(
    formula: &str,
    sheet: &str,
    definitions: &BTreeMap<(String, bool), Option<&Element>>,
    depth: usize,
    expanded: &mut Vec<String>,
    used: &mut std::collections::BTreeSet<usize>,
) -> Option<()> {
    if depth >= 32 {
        return None;
    }
    let formula = formula.trim();
    for area in defined_areas(formula.strip_prefix('=').unwrap_or(formula)) {
        if expanded.len() >= 128 {
            return None;
        }
        let mut reference = |value: &str| {
            let mut result = Vec::new();
            expand_title_aliases(value, sheet, definitions, depth + 1, &mut result, used)?;
            (result.len() == 1).then(|| result.pop().unwrap())
        };
        let numeric_names = std::cell::RefCell::new(std::collections::BTreeSet::new());
        let arguments_with_anchor = |arguments: &[&str], anchor: String| {
            let mut arguments =
                expand_print_number_arguments(arguments, sheet, definitions, depth, &|entry| {
                    numeric_names.borrow_mut().insert(title_alias_key(entry));
                })
                .ok()?;
            arguments[0] = anchor;
            Some(arguments.join(","))
        };
        let member = if let Some(arguments) = print_function_arguments(area, "OFFSET") {
            let anchor = reference(arguments.first().copied()?)?;
            format!("OFFSET({})", arguments_with_anchor(&arguments, anchor)?)
        } else if let Some((start, arguments)) = index_title_arguments(area) {
            let anchors = index_reference_members(arguments.first().copied()?)
                .into_iter()
                .map(&mut reference)
                .collect::<Option<Vec<_>>>()?;
            let anchor = if anchors.len() == 1 {
                anchors.into_iter().next()?
            } else {
                format!("({})", anchors.join(","))
            };
            let index = format!("INDEX({})", arguments_with_anchor(&arguments, anchor)?);
            if let Some(start) = start {
                let start = if index_title_start(sheet, start).is_some() {
                    start.to_owned()
                } else {
                    reference(start)?
                };
                format!("{start}:{index}")
            } else {
                index
            }
        } else if absolute_sheet_print_region(sheet, area).is_some()
            || (depth == 0
                && local_print_reference(area, sheet)
                    .is_some_and(|reference| print_areas(reference).is_ok()))
        {
            area.to_owned()
        } else {
            let name = print_name_reference(area, sheet)?;
            let definition = print_name_definition(definitions, name)?;
            used.insert(title_alias_key(definition));
            expand_title_aliases(
                &definition.text(),
                sheet,
                definitions,
                depth + 1,
                expanded,
                used,
            )?;
            continue;
        };
        used.extend(numeric_names.into_inner());
        expanded.push(member);
    }
    Some(())
}

fn title_alias_key(entry: &Element) -> usize {
    entry as *const Element as usize
}

// Excel stores the spill operator in a defined name as _xlfn.ANCHORARRAY.
// Only resolve a single local anchor, never a cached rectangular result.
pub(crate) fn spill_anchor(member: &str, sheet: &str) -> Option<((u32, u32), bool)> {
    let anchor = if let Some(reference) = member.trim().strip_suffix('#') {
        reference
    } else {
        let args = print_function_arguments(member, "_xlfn.ANCHORARRAY")?;
        let [reference] = args.as_slice() else { return None };
        *reference
    };
    let reference = local_print_reference(anchor.trim(), sheet)?;
    let (row, col) = parse_address(reference)?;
    let addr = address(row, col);
    let (letters, digits) = addr.split_at(addr.find(|c: char| c.is_ascii_digit())?);
    let reference = reference.to_ascii_uppercase();
    let absolute = reference == format!("${letters}${digits}");
    (absolute || reference == addr || reference == format!("${addr}")
        || reference == format!("{letters}${digits}")).then_some(((row, col), absolute))
}

pub(crate) fn spill_formula(sheet: &str, row: u32, col: u32) -> String {
    let quoted = sheet.replace('\'', "''");
    let col = crate::model::column_heading(col, false);
    format!("_xlfn.ANCHORARRAY('{quoted}'!${col}${row})")
}

#[test]
fn spill_print_area_requires_a_single_local_anchor_and_moves_with_it() {
    for bad in ["A1:B2#", "B$2$#", "他!A1#", "A0#", "XFE1#", "_xlfn.ANCHORARRAY(A1,B1)"] {
        assert!(spill_anchor(bad, "売上").is_none(), "{bad}");
    }
    let moved = move_print_range_member("売上", "$G$2#", false, |region| {
        assert_eq!(region, PrintRegion::Cells((2, 7, 2, 7)));
        Some(PrintRegion::Cells((3, 7, 3, 7)))
    }).unwrap();
    assert_eq!(moved.as_deref(), Some("_xlfn.ANCHORARRAY('売上'!$G$3)"));
}

fn expand_print_regions(
    value: &str,
    context: PrintTitleContext<'_>,
    dynamic_sheet: Option<(&Sheet, &[Sheet], PrintRangeUse)>,
    definitions: &BTreeMap<(String, bool), Option<&Element>>,
    depth: usize,
    result: &mut ResolvedPrintRegions,
) -> Result<()> {
    let (sheet, _) = context;
    if depth >= 32 {
        return Err("印刷範囲の名前定義が循環しているか、参照が深すぎます".into());
    }
    let value = value.trim();
    for area in defined_areas(value.strip_prefix('=').unwrap_or(value)) {
        if result.expanded_count >= 128 {
            return Err("印刷範囲は128領域までです".into());
        }
        if let Some((worksheet, _, purpose)) = dynamic_sheet
            && let Some(((row, col), absolute)) = spill_anchor(area, sheet)
        {
            if depth > 0 && !absolute {
                return Err("名前付き印刷範囲の展開元には絶対参照が必要です".into());
            }
            result.expanded_count += 1;
            result.has_dynamic_range = true;
            if purpose == PrintRangeUse::FixedCoverage {
                continue;
            }
            let key = address(row, col);
            let extent = worksheet.spill_ranges.get(&key).copied();
            // Keep the reference savable when a temporary obstruction stops the spill.
            let cells = if purpose == PrintRangeUse::Validate {
                extent.unwrap_or((row, col, row, col))
            } else {
                extent.filter(|_| worksheet.cells.get(&key).is_some_and(|cell|
                    cell.input.starts_with('=') && cell.display != "#SPILL!"))
                    .ok_or_else(|| format!("{key} の展開結果を印刷できません。数式と展開先の空きセルを確認してください"))?
            };
            result.areas.push(PrintRegion::Cells(cells));
            continue;
        }
        if let Some((dynamic_sheet, sheets, purpose)) = dynamic_sheet
            && let Some(arguments) = print_function_arguments(area, "OFFSET")
        {
            result.expanded_count += 1;
            result.has_dynamic_range = true;
            let anchor = arguments.first().ok_or("OFFSET の基準範囲がありません")?;
            if let Some(anchor) =
                resolve_print_anchor(dynamic_sheet, sheets, anchor, purpose, definitions, depth)?
            {
                let expanded =
                    expand_print_number_arguments(&arguments, sheet, definitions, depth, &|_| {})?;
                let arguments = expanded.iter().map(String::as_str).collect::<Vec<_>>();
                result.areas.extend(offset_print_region(
                    dynamic_sheet,
                    sheets,
                    &arguments,
                    anchor,
                    purpose,
                )?);
            }
            continue;
        }
        if let Some((dynamic_sheet, sheets, purpose)) = dynamic_sheet
            && let Some((start, arguments)) = index_title_arguments(area)
        {
            result.expanded_count += 1;
            result.has_dynamic_range = true;
            let resolve = |value| {
                resolve_print_anchor(dynamic_sheet, sheets, value, purpose, definitions, depth)
            };
            let start = if let Some(start) = start {
                let Some(start) = resolve(start)? else {
                    continue;
                };
                Some(start)
            } else {
                None
            };
            let anchor = arguments.first().ok_or("INDEX の基準範囲がありません")?;
            let regions = index_reference_members(anchor)
                .into_iter()
                .map(resolve)
                .collect::<Result<Option<Vec<_>>>>()?;
            let Some(regions) = regions else { continue };
            let expanded =
                expand_print_number_arguments(&arguments, sheet, definitions, depth, &|_| {})?;
            let arguments = expanded.iter().map(String::as_str).collect::<Vec<_>>();
            result.areas.extend(index_print_region(
                dynamic_sheet,
                sheets,
                start,
                &regions,
                &arguments,
                purpose,
            )?);
            continue;
        }
        if dynamic_sheet.is_none()
            && let Some(arguments) = print_function_arguments(area, "OFFSET")
        {
            let anchor = arguments.first().ok_or("OFFSET の基準範囲がありません")?;
            let region = title_formula_reference(context, anchor, definitions, depth)?;
            let expanded =
                expand_print_number_arguments(&arguments, sheet, definitions, depth, &|_| {})?;
            let arguments = expanded.iter().map(String::as_str).collect::<Vec<_>>();
            let title = offset_print_title_from_region(context, &arguments, region)
                .ok_or("OFFSET の繰り返し見出しが不正です")?;
            result.expanded_count += 1;
            result.areas.push(title);
            continue;
        }
        if dynamic_sheet.is_none()
            && let Some((start, args)) = index_title_arguments(area)
        {
            let expanded =
                expand_print_number_arguments(&args, sheet, definitions, depth, &|_| {})?;
            let args = expanded.iter().map(String::as_str).collect::<Vec<_>>();
            let title = index_print_title(context, start, &args, definitions, depth)
                .ok_or("INDEX の繰り返し見出しが不正です")?;
            result.expanded_count += 1;
            result.areas.push(title);
            continue;
        }
        if dynamic_sheet.is_some() && area.eq_ignore_ascii_case("#REF!") {
            return Err(format!(
                "「{sheet}」の印刷範囲は参照切れです（#REF!）。印刷範囲を指定し直すか、出力するセルを選択してください"
            ));
        }
        let reference = print_name_reference(area, sheet)
            .ok_or("別シートまたは外部ブックの名前付き印刷範囲には対応していません")?;
        // Convert full-width and full-height title references before applying the
        // cell-count limit for explicit print areas.
        if dynamic_sheet.is_none()
            && let Some(cells) = range(reference)
            && (depth == 0 || absolute_print_reference(reference, PrintRegion::Cells(cells)))
            && let Some(title) = rectangular_print_title(cells).or_else(|| {
                // An INDEX/OFFSET base can span the whole sheet. The final
                // print title still has to resolve to a row or column range.
                (cells == FULL_SHEET_PRINT_GRID).then_some(PrintRegion::Cells(cells))
            })
        {
            result.expanded_count += 1;
            result.areas.push(title);
            continue;
        }
        let parsed = dynamic_sheet.map_or_else(
            || print_areas(reference),
            |(sheet, _, _)| sheet_print_areas(reference, sheet),
        );
        if let Ok(parsed) = parsed {
            let [region] = parsed.as_slice() else {
                return Err("印刷範囲に空の領域があります".into());
            };
            if depth > 0 && !absolute_print_reference(reference, *region) {
                return Err("相対参照を含む名前付き印刷範囲には対応していません".into());
            }
            result.expanded_count += 1;
            result.areas.push(*region);
            continue;
        }
        let definition = print_name_definition(definitions, reference)
            .ok_or_else(|| format!("印刷範囲の名前定義を解決できません: {reference}"))?;
        let formula = definition.text();
        let formula = formula.trim();
        expand_print_regions(
            formula.strip_prefix('=').unwrap_or(formula),
            context,
            dynamic_sheet,
            definitions,
            depth + 1,
            result,
        )?;
    }
    Ok(())
}

fn expand_print_number_arguments(
    arguments: &[&str],
    sheet: &str,
    definitions: &BTreeMap<(String, bool), Option<&Element>>,
    depth: usize,
    used: &impl Fn(&Element),
) -> Result<Vec<String>> {
    fn expand_number(
        expression: &str,
        sheet: &str,
        definitions: &BTreeMap<(String, bool), Option<&Element>>,
        depth: usize,
        used: &impl Fn(&Element),
    ) -> Result<String> {
        if depth >= 32 {
            return Err("印刷範囲の数値の名前定義が循環しているか、参照が深すぎます".into());
        }
        let used_name = std::cell::Cell::new(false);
        let expanded = move_print_expression(
            expression,
            false,
            &|term| {
                let Some(definition) = print_name_reference(term, sheet)
                    .and_then(|reference| print_name_definition(definitions, reference))
                else {
                    return Ok(Some(term.to_owned()));
                };
                used_name.set(true);
                used(definition);
                let value = definition.text();
                let value = value.trim();
                let value = value.strip_prefix('=').unwrap_or(value).trim();
                let expanded = expand_number(value, sheet, definitions, depth + 1, used)?;
                let reference = expanded
                    .rsplit_once('!')
                    .map_or(expanded.as_str(), |(_, local)| local);
                let is_reference = range(reference).is_some_and(|area| {
                absolute_print_reference(reference, PrintRegion::Cells(area))
            }) || print_areas(reference).ok().is_some_and(|regions| {
                matches!(regions.as_slice(), [region] if absolute_print_reference(reference, *region))
            });
                Ok(Some(
                    if is_reference || print_number_literal(&expanded).is_some() {
                        expanded
                    } else {
                        format!("({expanded})")
                    },
                ))
            },
            0,
        );
        if !used_name.get() {
            return Ok(expression.to_owned());
        }
        let expanded = expanded?.ok_or("印刷範囲の数値の名前定義が不正です")?;
        if expanded.len() > 8192 {
            return Err("印刷範囲の数値の式が長すぎます".into());
        }
        Ok(expanded)
    }
    if definitions.is_empty() {
        return Ok(arguments.iter().map(|value| (*value).to_owned()).collect());
    }
    arguments
        .iter()
        .enumerate()
        .map(|(index, value)| {
            if index == 0 || value.is_empty() {
                Ok((*value).to_owned())
            } else {
                expand_number(value, sheet, definitions, depth, used)
            }
        })
        .collect()
}

fn resolve_print_anchor(
    sheet: &Sheet,
    sheets: &[Sheet],
    value: &str,
    purpose: PrintRangeUse,
    definitions: &BTreeMap<(String, bool), Option<&Element>>,
    depth: usize,
) -> Result<Option<PrintRegion>> {
    if let Some(region) = absolute_sheet_print_region(&sheet.name, value) {
        return Ok(Some(region));
    }
    let name = print_name_reference(value, &sheet.name)
        .ok_or("印刷の基準範囲には同じシートを指定してください")?;
    let definition = print_name_definition(definitions, name)
        .ok_or("印刷の基準範囲の名前定義を解決できません")?;
    let mut resolved = ResolvedPrintRegions::default();
    expand_print_regions(
        &definition.text(),
        (&sheet.name, None),
        Some((sheet, sheets, purpose)),
        definitions,
        depth + 1,
        &mut resolved,
    )?;
    if resolved.expanded_count != 1 {
        return Err("印刷の基準範囲は1領域にしてください".into());
    }
    Ok(resolved.areas.into_iter().next())
}

fn rectangular_print_title(cells: PrintArea) -> Option<PrintRegion> {
    rectangular_axis_region(cells, (1_048_576, 16_384))
}

fn rectangular_axis_region(
    (top, left, bottom, right): PrintArea,
    (row_limit, column_limit): (u32, u32),
) -> Option<PrintRegion> {
    match (
        left == 1 && right == column_limit,
        top == 1 && bottom == row_limit,
    ) {
        (true, false) => Some(PrintRegion::Rows(top, bottom)),
        (false, true) => Some(PrintRegion::Columns(left, right)),
        _ => None,
    }
}

pub(crate) fn is_sheet_element(element: &Element, local: &str) -> bool {
    element.local() == local && element.namespace_uri() == Some(NS)
}

fn canonical_cell_address_spelling(reference: &str) -> bool {
    let digits = reference.trim_start_matches(|letter: char| letter.is_ascii_uppercase());
    digits.len() != reference.len()
        && matches!(digits.as_bytes().first(), Some(b'1'..=b'9'))
        && digits.bytes().all(|digit| digit.is_ascii_digit())
}

fn resolve_implicit_addresses(root: &mut Element) -> Result<bool> {
    let Some(data) = root.child_ns_mut("sheetData", NS) else {
        return Ok(false);
    };
    let mut changed = false;
    let mut previous_row = 0u32;
    for row in data.elements_mut().filter(|e| is_sheet_element(e, "row")) {
        let row_number = if let Some(number) = row.attr("r") {
            let spelling = number.trim();
            let parsed = spelling.parse::<u32>().ok();
            // Keep a single spelling for XML unsigned row indices so every
            // import and update path uses the same key.
            if (spelling != number || spelling.starts_with(['+', '0']))
                && let Some(value) = parsed.filter(|value| (1..=1_048_576).contains(value))
            {
                row.set("r", &value.to_string());
                changed = true;
            }
            parsed
        } else {
            let inferred = row
                .elements()
                .filter(|e| is_sheet_element(e, "c"))
                .find_map(|cell| {
                    cell.attr("r")
                        .and_then(|reference| parse_address(reference.trim()))
                        .map(|(row, _)| row)
                })
                .unwrap_or_else(|| previous_row.saturating_add(1));
            if !(1..=1_048_576).contains(&inferred) {
                return Err("省略された行番号がシートの範囲を超えています".into());
            }
            row.set("r", &inferred.to_string());
            changed = true;
            Some(inferred)
        };
        if let Some(number) = row_number {
            previous_row = number;
        }
        if !row.elements().any(|e| {
            is_sheet_element(e, "c") && !e.attr("r").is_some_and(canonical_cell_address_spelling)
        }) {
            continue;
        }
        let mut previous_column = Some(0u32);
        let mut seen = std::collections::HashSet::new();
        for cell in row.elements_mut().filter(|e| is_sheet_element(e, "c")) {
            let (r, column) = if let Some(reference) = cell.attr("r") {
                let Some((r, column)) = parse_address(reference.trim()) else {
                    previous_column = None;
                    continue;
                };
                (r, column)
            } else {
                let column = previous_column.and_then(|col| col.checked_add(1));
                row_number
                    .filter(|row| (1..=1_048_576).contains(row))
                    .zip(column.filter(|col| *col <= 16_384))
                    .ok_or("省略されたセル番地をシート内で特定できません")?
            };
            if !seen.insert((r, column)) {
                return Err(format!("セル番地 {} が重複しています", address(r, column)));
            }
            if !cell.attr("r").is_some_and(canonical_cell_address_spelling) {
                cell.set("r", &address(r, column));
                changed = true;
            }
            previous_column = Some(column);
        }
    }
    Ok(changed)
}

#[test]
fn repeated_explicit_addresses_cannot_overwrite_original_cell_or_row() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).input = "原本".into();
    let package = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    for (duplicate_row, expected) in [(false, "セル番地 A1"), (true, "行番号 1")] {
        let mut copy = package.clone();
        let mut root = copy.get(part).unwrap();
        let data = root.child_ns_mut("sheetData", NS).unwrap();
        if duplicate_row {
            data.push(data.new_child("row").with("r", "001").with("hidden", "1"));
        } else {
            let row = data.child_ns_mut("row", NS).unwrap();
            row.push(row.new_child("c").with("r", "A1"));
        }
        copy.put(part, &root);
        let err = read(copy).err().expect("ambiguous source must be rejected");
        assert!(err.contains(expected), "{err}");
    }
}

#[test]
fn noncanonical_cell_addresses_use_the_same_keys_for_reading_and_saving() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "日本語".into();
    sheet.ensure_cell(1, 2).input = "40".into();
    sheet.ensure_cell(1, 3).input = "=B1+2".into();
    let mut package = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    root.set("xmlns:extra", "urn:wxele-test");
    let row = root
        .child_ns_mut("sheetData", NS)
        .unwrap()
        .child_ns_mut("row", NS)
        .unwrap();
    for cell in row.elements_mut().filter(|e| is_sheet_element(e, "c")) {
        match cell.attr("r") {
            Some("A1") => {
                cell.set("r", "  $a$0001  ");
                cell.set("extra:stamp", "retain");
            }
            Some("B1") => cell.remove_attribute("r"),
            _ => {}
        }
    }

    let mut duplicate = root.clone();
    let row = duplicate
        .child_ns_mut("sheetData", NS)
        .unwrap()
        .child_ns_mut("row", NS)
        .unwrap();
    row.push(row.new_child("c").with("r", "A1"));
    assert!(resolve_implicit_addresses(&mut duplicate).is_err());

    package.put(part, &root);
    let mut reopened = read(package).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cell(1, 1).unwrap().display, "日本語");
    assert_eq!(sheets[0].cell(1, 3).unwrap().display, "42");
    sheets[0]
        .ensure_cell(1, 1)
        .set_user_input("編集済み".into());
    reopened.recalculate();
    let saved = write(&reopened).unwrap();
    let root = saved.get(part).unwrap();
    let first = root
        .child_ns("sheetData", NS)
        .unwrap()
        .child_ns("row", NS)
        .unwrap()
        .child_ns("c", NS)
        .unwrap();
    assert_eq!(first.attr("r"), Some("A1"));
    assert_eq!(first.attr("extra:stamp"), Some("retain"));
    let reopened = read(saved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cell(1, 1).unwrap().input, "編集済み");
    assert_eq!(sheets[0].cells.len(), 3);
}

#[test]
fn noncanonical_xlsx_row_numbers_preserve_hidden_print_titles() {
    use crate::layout::{Draw, TextEngine, pages};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "Hidden title".into();
    sheet.ensure_cell(2, 1).input = "Visible title".into();
    sheet.ensure_cell(3, 1).input = "Body".into();
    sheet.hidden_rows.insert(1);
    sheet.heights.insert(2, 38.);
    sheet.print.repeat_rows = "1:2".into();
    sheet.print.range = "A3:A3".into();
    let mut package = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let data = root.child_ns_mut("sheetData", NS).unwrap();
    for row in data.elements_mut().filter(|e| is_sheet_element(e, "row")) {
        match row.attr("r") {
            Some("1") => row.set("r", "  +0001  "),
            Some("2") => {
                row.set("r", "0002");
                row.child_ns_mut("c", NS).unwrap().remove_attribute("r");
            }
            _ => {}
        }
    }
    package.put(part, &root);
    let mut reopened = read(package).unwrap();
    reopened.recalculate();

    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].row_hidden(1));
    assert_eq!(sheets[0].row_height(2), 38.);
    assert_eq!(sheets[0].cell(2, 1).unwrap().input, "Visible title");
    let printed = pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(printed.len(), 1);
    let text: String = printed[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.contains("Visible title") && text.contains("Body"),
        "{text:?}"
    );
    assert!(!text.contains("Hidden"), "{text:?}");

    let saved = write(&reopened).unwrap().get(part).unwrap();
    let numbers: Vec<_> = saved
        .child_ns("sheetData", NS)
        .unwrap()
        .elements()
        .filter(|e| is_sheet_element(e, "row"))
        .map(|row| row.attr("r").unwrap())
        .collect();
    assert_eq!(numbers, ["1", "2", "3"]);
}

/// Materialize the entire shared group before any member can be edited or deleted.
/// A two-pass scan also handles producers that put the master after its dependents.
#[test]
fn shared_formulas_translate_only_references_in_excel_expressions() {
    let mut calc = ironcalc_base::Model::new_empty("Import", "en", "UTC", "en").unwrap();
    let mut root = xml::parse(format!(r#"<worksheet xmlns="{NS}"><sheetData>
        <row r="3"><c r="E3"><f t="shared" si="4"/></c></row>
        <row r="2"><c r="D2"><f t="shared" si="4" ref="D2:E3">_xlfn.IFNA('売上 ! 4月'!B2 * $C2 + SUM(Sales[金額],B$2:$C$7) + LOG10(100),"B2")</f></c></row>
        </sheetData></worksheet>"#).as_bytes()).unwrap();
    assert!(expand_shared_formulas(&mut root, &mut calc, 0).unwrap());
    let mut formulas = Vec::new();
    root.all("f", &mut formulas);
    assert_eq!(formulas[0].text(), r#"_xlfn.IFNA('売上 ! 4月'!C3 * $C3 + SUM(Sales[金額],C$2:$C$7) + LOG10(100),"B2")"#);
    assert!(formulas.iter().all(|f| f.attr("si").is_none() && f.attr("t").is_none()));
}

// Only a single external cell can be treated as a saved constant. Compound
// formulas may also depend on local edits and must not reuse an old total.
pub(crate) fn external_cell_operand(formula: &str) -> Option<&str> {
    let formula = formula.trim();
    if !formula.starts_with(['[', '\'']) {
        return None;
    }
    let (scope, operand) = formula.rsplit_once('!')?;
    let quoted = scope.starts_with('\'');
    let scope = if quoted {
        scope.strip_prefix('\'')?.strip_suffix('\'')?
    } else {
        scope
    };
    let (book, sheet) = scope.strip_prefix('[')?.split_once(']')?;
    if book.is_empty() || !book.bytes().all(|b| b.is_ascii_digit()) || book.parse::<u32>().ok()? == 0
        || sheet.is_empty() || sheet.contains(['[', ']', ':', '/', '*', '?', '\\'])
        || (quoted && sheet.replace("''", "").contains('\''))
        || (!quoted && !sheet.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')))
    {
        return None;
    }
    parse_address(operand)?;
    Some(operand)
}

// Only translate A1 operands. Re-serializing the whole expression can strip
// Excel function prefixes, or leave every reference unchanged if a structured
// reference cannot be resolved before the workbook tables have been loaded.
fn shared_reference_spans(formula: &str) -> Result<Vec<std::ops::Range<usize>>> {
    if let Some(operand) = external_cell_operand(formula) {
        let end = formula.trim_end().len();
        return Ok(std::iter::once(end - operand.len()..end).collect());
    }
    use ironcalc_base::expressions::{
        lexer::{Lexer, LexerMode},
        token::TokenType,
    };
    let mut lexer = Lexer::new(
        formula,
        LexerMode::A1,
        ironcalc_base::locale::get_locale("en")?,
        ironcalc_base::language::get_language("en")?,
    );
    let offsets: Vec<_> = formula.char_indices().map(|(i, _)| i)
        .chain(std::iter::once(formula.len())).collect();
    let mut spans = Vec::new();
    loop {
        let start = offsets[lexer.get_position() as usize];
        match external::next_token(&mut lexer).ok_or("共有数式の外部参照を展開できません")? {
            TokenType::EOF => return Ok(spans),
            TokenType::Reference { .. } | TokenType::Range { .. } => {
                let end = offsets[lexer.get_position() as usize];
                let token = &formula[start..end];
                // Preserve the original qualification, including quoting.
                let operand = token.rsplit('!').next().unwrap().trim_start();
                spans.push(end - operand.len()..end - operand.len() + operand.trim_end().len());
            }
            TokenType::Illegal(_) | TokenType::LeftBracket | TokenType::RightBracket => {
                return Err("共有数式の参照を安全に展開できません".into());
            }
            _ => {}
        }
    }
}

fn expand_shared_formulas(
    root: &mut Element,
    calc: &mut ironcalc_base::Model,
    sheet: u32,
) -> Result<bool> {
    use ironcalc_base::expressions::types::CellReferenceIndex;
    let Some(data) = root.child_ns("sheetData", NS) else {
        return Ok(false);
    };
    let mut masters = BTreeMap::new();
    for row in data.elements().filter(|e| is_sheet_element(e, "row")) {
        for cell in row.elements().filter(|e| is_sheet_element(e, "c")) {
            if let Some(f) = cell
                .child_ns("f", NS)
                .filter(|f| f.attr("t") == Some("shared"))
            {
                let si = f.attr("si").ok_or("共有数式の識別子がありません")?;
                if !f.text().is_empty() {
                    let addr = cell
                        .attr("r")
                        .and_then(parse_address)
                        .ok_or("共有数式の位置が不正です")?;
                    let formula = f.text();
                    let spans = shared_reference_spans(&formula)?;
                    if masters
                        .insert(si.to_owned(), (addr, formula, spans))
                        .is_some()
                    {
                        return Err("共有数式の親が重複しています".into());
                    }
                }
            }
        }
    }
    let mut changed = false;
    let data = root.child_ns_mut("sheetData", NS).unwrap();
    for row in data.elements_mut().filter(|e| is_sheet_element(e, "row")) {
        for cell in row.elements_mut().filter(|e| is_sheet_element(e, "c")) {
            let Some(f) = cell
                .child_ns("f", NS)
                .filter(|f| f.attr("t") == Some("shared"))
            else {
                continue;
            };
            let si = f.attr("si").ok_or("共有数式の識別子がありません")?;
            let ((r, c), formula, spans) = masters.get(si).ok_or("共有数式の親がありません")?;
            let (tr, tc) = cell
                .attr("r")
                .and_then(parse_address)
                .ok_or("共有数式の位置が不正です")?;
            let source = CellReferenceIndex {
                sheet,
                row: *r as i32,
                column: *c as i32,
            };
            let target = CellReferenceIndex {
                sheet,
                row: tr as i32,
                column: tc as i32,
            };
            let mut expanded = String::with_capacity(formula.len());
            let mut copied = 0;
            if (*r, *c) != (tr, tc) {
                for span in spans {
                    expanded.push_str(&formula[copied..span.start]);
                    let operand = &formula[span.clone()];
                    let shifted = calc.extend_copied_value(&format!("={operand}"), &source, &target)?;
                    expanded.push_str(shifted.strip_prefix('=').ok_or("共有数式の参照が不正です")?);
                    copied = span.end;
                }
            }
            expanded.push_str(&formula[copied..]);
            let f = cell.child_ns_mut("f", NS).unwrap();
            f.attrs
                .retain(|(k, _)| !matches!(k.as_str(), "t" | "si" | "ref"));
            f.children = vec![Node::Text(expanded)];
            changed = true;
        }
    }
    Ok(changed)
}
fn cell_font_charset(font: &Element) -> Option<u8> {
    font.child_ns("charset", NS)
        .and_then(|element| element.attr("val"))
        .and_then(|value| value.trim().parse().ok())
}

fn set_cell_font_charset(style: &mut Style, charset: Option<u8>) {
    style.text_language = charset
        .and_then(super::xls_fonts::charset_language)
        .map(str::to_owned);
    style.font_charset = charset.and_then(super::xls_fonts::charset_override);
}

fn read_cell_font(s: &mut Style, font: &Element, colors: &super::colors::WorkbookColors) {
    s.font = colors.font_family(font).unwrap_or("sans-serif").into();
    set_cell_font_charset(s, cell_font_charset(font));
    s.size = cell_font_size(font).unwrap_or(11.) as f32;
    s.cell_script = match font
        .child_ns("vertAlign", NS)
        .and_then(|e| e.attr("val"))
        .map(str::trim)
    {
        Some("superscript") => crate::model::CellTextScript::Superscript,
        Some("subscript") => crate::model::CellTextScript::Subscript,
        _ => crate::model::CellTextScript::Baseline,
    };
    s.bold = cell_font_flag(font, "b");
    s.italic = cell_font_flag(font, "i");
    s.strike = cell_font_flag(font, "strike");
    s.underline = font
        .child_ns("u", NS)
        .map(|e| e.attr("val").unwrap_or("single"))
        .unwrap_or("none")
        .into();
    if let Some(c) = font.child_ns("color", NS) {
        s.color = colors.resolve(c, [0; 3]);
    }
}

fn set_cell_font_script(font: &mut Element, script: crate::model::CellTextScript) {
    use crate::model::CellTextScript::*;
    font.remove_ns("vertAlign", NS);
    let value = match script {
        Baseline => return,
        Superscript => "superscript",
        Subscript => "subscript",
    };
    font.push(font.new_child("vertAlign").with("val", value));
}

fn cell_font_size(font: &Element) -> Option<f64> {
    let size = font.child_ns("sz", NS)?.attr("val")?.trim().parse().ok()?;
    (size > 0. && size <= 1000.).then_some(size)
}

fn cell_font_flag(font: &Element, name: &str) -> bool {
    font.child_ns(name, NS)
        .is_some_and(|e| !matches!(e.attr("val").map(str::trim), Some("0" | "false")))
}
fn stylesheet_record<'a>(
    root: &'a Element,
    table: &str,
    record: &str,
    index: usize,
) -> Option<&'a Element> {
    let namespace = root.namespace_uri();
    root.elements()
        .find(|node| node.local() == table && node.namespace_uri() == namespace)?
        .elements()
        .nth(index)
        .filter(|node| node.local() == record && node.namespace_uri() == namespace)
}

fn effective_xf_value<'a, T>(
    root: &'a Element,
    xf: &'a Element,
    flag: &str,
    value: impl Fn(&'a Element) -> Option<T>,
) -> Option<T> {
    let applies =
        |record: &Element| !matches!(record.attr(flag).map(str::trim), Some("0" | "false"));
    if applies(xf)
        && let Some(local) = value(xf)
    {
        return Some(local);
    }
    xf.attr("xfId")
        .and_then(|id| id.trim().parse().ok())
        .and_then(|id| stylesheet_record(root, "cellStyleXfs", "xf", id))
        .filter(|parent| applies(parent))
        .and_then(value)
}

fn effective_xf_id(root: &Element, xf: &Element, flag: &str, attr: &str) -> usize {
    effective_xf_value(root, xf, flag, |record| {
        record.attr(attr)?.trim().parse().ok()
    })
    .unwrap_or(0)
}

fn effective_cell_font<'a>(root: &'a Element, xf: &Element) -> Option<&'a Element> {
    let id = effective_xf_id(root, xf, "applyFont", "fontId");
    stylesheet_record(root, "fonts", "font", id)
}

fn effective_cell_alignment<'a>(root: &'a Element, xf: &'a Element) -> Option<&'a Element> {
    effective_xf_value(root, xf, "applyAlignment", |record| {
        record.child_ns("alignment", NS)
    })
}

#[test]
fn inherited_xlsx_font_survives_local_font_edits() {
    use crate::model::CellTextScript::{Baseline, Superscript};

    let xml = format!(
        r#"<s:styleSheet xmlns:s="{NS}" xmlns:e="urn:test">
            <s:fonts count="3">
                <s:font><s:name val="Calibri"/><s:sz val="11"/></s:font>
                <s:font><s:name val="Fira Sans"/><s:sz val="20"/><s:i/>
                    <s:vertAlign val="superscript"/><e:vertAlign val="keep"/>
                </s:font>
                <s:font><s:name val="Arial"/><s:sz val="14"/></s:font>
            </s:fonts>
            <s:cellStyleXfs count="2"><s:xf fontId="0"/><s:xf fontId=" 1 "/></s:cellStyleXfs>
            <s:cellXfs count="4">
                <s:xf xfId=" 1 "/>
                <s:xf xfId="1" fontId="0" applyFont=" false "/>
                <s:xf xfId="1" fontId="2" applyFont="1"/>
                <s:xf xfId="1" fontId="2"/>
            </s:cellXfs>
        </s:styleSheet>"#
    );
    let mut root = super::xml::parse(xml.as_bytes()).unwrap();
    let colors = super::colors::WorkbookColors::read(&Package::default(), Some(&root));
    for (id, name, size, italic, script) in [
        ("0", "Fira Sans", 20., true, Superscript),
        ("1", "Fira Sans", 20., true, Superscript),
        ("2", "Arial", 14., false, Baseline),
        ("3", "Arial", 14., false, Baseline),
    ] {
        let style = read_style(Some(&root), Some(id), &colors);
        assert_eq!(
            (
                style.font.as_str(),
                style.size,
                style.italic,
                style.cell_script
            ),
            (name, size, italic, script)
        );
    }
    let original = read_style(Some(&root), Some("1"), &colors);
    let cell = Cell {
        style: Style {
            bold: true,
            cell_script: Baseline,
            ..original.clone()
        },
        original_style: Some(original),
        source_style: Some("1".into()),
        ..Default::default()
    };
    let id = append_style(&mut root, &cell, true).unwrap();
    let root = super::xml::parse(&root.bytes()).unwrap();
    let xf = stylesheet_record(&root, "cellXfs", "xf", id).unwrap();
    assert_eq!(xf.attr("applyFont"), Some("1"));
    assert_eq!(
        read_style(Some(&root), Some(&id.to_string()), &colors),
        cell.style
    );
    let font = effective_cell_font(&root, xf).unwrap();
    assert_eq!(
        font.child_ns("vertAlign", "urn:test").unwrap().attr("val"),
        Some("keep")
    );
    assert!(font.child_ns("vertAlign", NS).is_none());
    assert_eq!(
        read_style(Some(&root), Some("0"), &colors).cell_script,
        Superscript
    );
}

#[test]
fn inherited_number_alignment_fill_and_border_survive_local_edits() {
    let xml = format!(
        r#"<s:styleSheet xmlns:s="{NS}" xmlns:e="urn:test">
            <s:fonts count="1"><s:font><s:sz val="11"/></s:font></s:fonts>
            <s:fills count="2"><s:fill/><s:fill><s:patternFill patternType="solid">
                <s:fgColor rgb="FF123456"/>
            </s:patternFill></s:fill></s:fills>
            <s:borders count="2"><s:border/><s:border><s:left style="thin"/>
                <s:bottom style="double"/><e:metadata val="keep"/>
            </s:border></s:borders>
            <s:cellStyleXfs count="1"><s:xf numFmtId="10" fillId="1" borderId="1">
                <s:alignment horizontal="right" vertical="center" wrapText="true" indent="1" e:tag="keep"/>
            </s:xf></s:cellStyleXfs>
            <s:cellXfs count="3">
                <s:xf xfId="0"/>
                <s:xf xfId="0" numFmtId="0" fillId="0" borderId="0"
                      applyNumberFormat="0" applyFill="false" applyBorder="0" applyAlignment="false">
                    <s:alignment horizontal="left"/>
                </s:xf>
                <s:xf xfId="0" numFmtId="0" fillId="0" borderId="0"
                      applyNumberFormat="1" applyFill="true" applyBorder="1" applyAlignment="true">
                    <s:alignment horizontal="left"/>
                </s:xf>
            </s:cellXfs>
        </s:styleSheet>"#
    );
    let mut root = super::xml::parse(xml.as_bytes()).unwrap();
    let colors = super::colors::WorkbookColors::read(&Package::default(), Some(&root));
    let read = |root: &Element, id: &str| read_style(Some(root), Some(id), &colors);
    let inherited = read(&root, "0");
    assert_eq!(read(&root, "1"), inherited);
    assert_eq!(inherited.number_format, "0.00%");
    assert_eq!(inherited.horizontal, "right");
    assert_eq!(inherited.vertical, "center");
    assert!(inherited.wrap);
    assert_eq!(inherited.indent, 1);
    assert_eq!(inherited.fill, Some([0x12, 0x34, 0x56]));
    assert_eq!(inherited.borders.bottom.as_ref().unwrap().style, "double");
    let local = read(&root, "2");
    assert_eq!(local.number_format, "General");
    assert_eq!(local.horizontal, "left");
    assert!(local.fill.is_none() && local.borders.bottom.is_none());

    let mut cell = Cell {
        style: inherited.clone(),
        original_style: Some(inherited.clone()),
        source_style: Some("1".into()),
        ..Default::default()
    };
    cell.style.horizontal = "center".into();
    cell.style.borders.left = None;
    let local_id = append_style(&mut root, &cell, true).unwrap();
    let root = super::xml::parse(&root.bytes()).unwrap();
    assert_eq!(read(&root, &local_id.to_string()), cell.style);
    assert_eq!(read(&root, "1"), inherited);
    let xf = stylesheet_record(&root, "cellXfs", "xf", local_id).unwrap();
    let alignment = effective_cell_alignment(&root, xf).unwrap();
    assert_eq!(alignment.attr("e:tag"), Some("keep"));
    let border = effective_xf_id(&root, xf, "applyBorder", "borderId");
    assert!(
        stylesheet_record(&root, "borders", "border", border)
            .unwrap()
            .child_ns("metadata", "urn:test")
            .is_some()
    );
}

fn cell_protection(root: &Element, xf: &Element) -> (bool, bool) {
    let settings = effective_xf_value(root, xf, "applyProtection", |record| {
        record.child_ns("protection", NS)
    });
    let flag = |name| settings.and_then(|e| e.attr(name)).map(str::trim);
    (
        matches!(flag("locked"), Some("0" | "false")),
        matches!(flag("hidden"), Some("1" | "true")),
    )
}

#[test]
fn cell_protection_inherits_only_when_local_settings_do_not_apply() {
    let source = format!(r#"<styleSheet xmlns="{NS}">
        <cellStyleXfs><xf><protection locked="false" hidden="1"/></xf></cellStyleXfs>
        <cellXfs>
            <xf xfId="0" applyProtection="0"><protection locked="1"/></xf>
            <xf xfId="0" applyProtection="1"><protection locked="1"/></xf>
            <xf xfId="0"/>
        </cellXfs>
    </styleSheet>"#);
    let root = super::xml::parse(source.as_bytes()).unwrap();
    for (i, expected) in [(0, true), (1, false), (2, true)] {
        let xf = stylesheet_record(&root, "cellXfs", "xf", i).unwrap();
        assert_eq!(cell_protection(&root, xf), (expected, expected));
    }
}

fn read_style(
    root: Option<&Element>,
    index: Option<&str>,
    colors: &super::colors::WorkbookColors,
) -> Style {
    let mut s = Style {
        wrap: false,
        ..Default::default()
    };
    let Some(root) = root else { return s };
    let index = index
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    let Some(xf) = stylesheet_record(root, "cellXfs", "xf", index) else {
        return s;
    };
    if let Some(font) = effective_cell_font(root, xf) {
        read_cell_font(&mut s, font, colors);
    }
    (s.unlocked, s.formula_hidden) = cell_protection(root, xf);
    let fill_id = effective_xf_id(root, xf, "applyFill", "fillId");
    if let Some(fill) = stylesheet_record(root, "fills", "fill", fill_id) {
        if let Some(pattern) = fill.child("patternFill") {
            let foreground = pattern.child("fgColor").map(|e| colors.resolve(e, [0; 3]));
            let code = pattern
                .attr("patternType")
                .and_then(StripeFill::pattern_code)
                .unwrap_or(0);
            s.fill = foreground.filter(|_| code == 1);
            let background = pattern
                .child("bgColor")
                .map_or([255; 3], |e| colors.resolve(e, [255; 3]));
            s.stripe_fill = StripeFill::from_code(code, foreground.unwrap_or([0; 3]), background);
        } else if let Some(gradient) = fill.child("gradientFill") {
            s.gradient_fill = read_cell_gradient(gradient, |color| colors.resolve(color, [0; 3]));
        }
    }
    let num_id = effective_xf_value(root, xf, "applyNumberFormat", |record| {
        record.attr("numFmtId")?.trim().parse::<u32>().ok()
    })
    .unwrap_or(0);
    s.number_format = number_format_code(Some(root), num_id).into();
    if let Some(a) = effective_cell_alignment(root, xf) {
        s.wrap = matches!(a.attr("wrapText"), Some("1" | "true"));
        s.shrink_to_fit = matches!(a.attr("shrinkToFit"), Some("1" | "true"));
        s.horizontal = a.attr("horizontal").unwrap_or("general").into();
        s.justify_last_line = matches!(a.attr("justifyLastLine"), Some("1" | "true"));
        s.reading_order = CellReadingOrder::from_code(
            a.attr("readingOrder")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        );
        s.vertical = a.attr("vertical").unwrap_or("bottom").into();
        s.indent = a
            .attr("indent")
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(0)
            .min(250) as u8;
        s.text_rotation = a
            .attr("textRotation")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
    }
    let border_id = effective_xf_id(root, xf, "applyBorder", "borderId");
    if let Some(border) = stylesheet_record(root, "borders", "border", border_id) {
        let edge = |name: &str| {
            border
                .child(name)
                .filter(|e| e.attr("style").is_some_and(|s| s != "none"))
                .map(|e| CellBorder {
                    style: e.attr("style").unwrap().into(),
                    color: e
                        .child("color")
                        .map(|e| colors.resolve(e, [0; 3]))
                        .unwrap_or([0; 3]),
                })
        };
        s.borders = CellBorders {
            left: edge("left").or_else(|| edge("start")),
            right: edge("right").or_else(|| edge("end")),
            top: edge("top"),
            bottom: edge("bottom"),
            diagonal: edge("diagonal"),
            diagonal_up: matches!(border.attr("diagonalUp"), Some("1" | "true")),
            diagonal_down: matches!(border.attr("diagonalDown"), Some("1" | "true")),
        };
    }
    s
}
fn note_escape_at(bytes: &[u8]) -> Option<u16> {
    if bytes.get(..2)? != b"_x" || *bytes.get(6)? != b'_' {
        return None;
    }
    let hex = bytes.get(2..6)?;
    if !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()
}

pub(super) fn encode_xstring(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for (i, ch) in text.char_indices() {
        if ch == '_' && note_escape_at(&text.as_bytes()[i..]).is_some()
            || matches!(ch, '\0'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')
        {
            encoded.push_str(&format!("_x{:04X}_", ch as u32));
        } else {
            encoded.push(ch);
        }
    }
    encoded
}

pub(super) fn encode_xstring_attribute(text: &str) -> String {
    encode_xstring(text)
        .replace('\t', "_x0009_")
        .replace('\n', "_x000A_")
}

pub(super) fn decode_note_string(text: &str) -> String {
    if !text.contains("_x") {
        return text.to_owned();
    }
    let mut units = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find("_x") {
        units.extend(rest[..index].encode_utf16());
        rest = &rest[index..];
        if let Some(unit) = note_escape_at(rest.as_bytes()) {
            units.push(unit);
            rest = &rest[7..];
        } else {
            units.push(u16::from(b'_'));
            rest = &rest[1..];
        }
    }
    units.extend(rest.encode_utf16());
    String::from_utf16_lossy(&units)
}

fn legacy_note_properties(run: &LegacyNoteRun) -> Element {
    let style = &run.style;
    let mut props = Element::new("rPr");
    props.push(Element::new("rFont").with("val", &style.font));
    if let Some(charset) =
        super::xls_fonts::font_charset(style.text_language.as_deref(), style.font_charset)
    {
        props.push(Element::new("charset").with("val", &charset.to_string()));
    }
    for (tag, enabled) in [
        ("b", style.bold),
        ("i", style.italic),
        ("strike", style.strike),
    ] {
        if enabled {
            props.push(Element::new(tag));
        }
    }
    props.push(rgb_element("color", style.color));
    props.push(Element::new("sz").with("val", &style.size.to_string()));
    if style.underline != "none" {
        props.push(Element::new("u").with("val", &style.underline));
    }
    if let Some(script) = match run.script {
        1 => Some("superscript"),
        2 => Some("subscript"),
        _ => None,
    } {
        props.push(Element::new("vertAlign").with("val", script));
    }
    props
}

fn write_legacy_notes(
    package: &mut Package,
    root: &mut Element,
    sheet: &Sheet,
    part: &str,
) -> Result<()> {
    use super::xlsx_header_images::{add_relationship, unique_part};
    if sheet.legacy_notes.is_empty() {
        return Ok(());
    }
    if note_part(package, part)?.is_some() || root.child_ns("legacyDrawing", NS).is_some() {
        return Err("元の XLSX 注釈または旧式図形と XLS 注釈を統合できません".into());
    }
    let mut comments = Element::new("comments").with("xmlns", NS);
    let mut authors = Element::new("authors");
    let mut author_ids = BTreeMap::new();
    let mut list = Element::new("commentList");
    let mut drawing = super::xml::parse(br#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype></xml>"#)?;
    let ids = (1..=sheet.legacy_notes.len() / 1024 + 1)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    drawing
        .child_mut("shapelayout")
        .unwrap()
        .child_mut("idmap")
        .unwrap()
        .set("data", &ids);
    for (index, (cell, note)) in sheet.legacy_notes.iter().enumerate() {
        let (row, column) = parse_address(cell)
            .filter(|(r, c)| (1..=65_536).contains(r) && (1..=256).contains(c))
            .ok_or("XLS 注釈のセル番地が不正です")?;
        let next_author = author_ids.len();
        let author_id = *author_ids.entry(&note.author).or_insert_with(|| {
            authors.push(
                Element::value("author", &encode_xstring(&note.author))
                    .with("xml:space", "preserve"),
            );
            next_author
        });
        let mut comment = Element::new("comment")
            .with("ref", cell)
            .with("authorId", &author_id.to_string());
        let mut text = Element::new("text");
        if note.runs.is_empty() {
            text.push(
                Element::value("t", &encode_xstring(&note.text)).with("xml:space", "preserve"),
            );
        } else {
            for (segment, run) in note.text_runs() {
                let mut element = Element::new("r");
                if let Some(run) = run {
                    element.push(legacy_note_properties(run));
                }
                element.push(
                    Element::value("t", &encode_xstring(segment)).with("xml:space", "preserve"),
                );
                text.push(element);
            }
        }
        comment.push(text);
        list.push(comment);

        let visibility = if note.visible { "visible" } else { "hidden" };
        let DrawingAnchor::TwoCell { from, to } = note.drawing_anchor(row, column) else {
            return Err("XLS 注釈のアンカー形式が不正です".into());
        };
        // VML stores anchor offsets in whole pixels. Keep its CSS fallback
        // synchronized with the explicit anchor which the reader uses.
        let pixel_aligned = |mut point: AnchorPoint| {
            point.x_offset = (point.x_offset / 0.75).round() * 0.75;
            point.y_offset = (point.y_offset / 0.75).round() * 0.75;
            point
        };
        let from = pixel_aligned(from);
        let to = pixel_aligned(to);
        let [left, top, width, height] = DrawingAnchor::TwoCell { from, to }
            .bounds(sheet)
            .ok_or("XLS 注釈の吹き出しの寸法が不正です")?;
        let mut shape = Element::new("v:shape")
            .with("id", &format!("_x0000_s{}", 1025 + index))
            .with("type", "#_x0000_t202")
            .with("style", &format!("position:absolute;margin-left:{left}pt;margin-top:{top}pt;width:{width}pt;height:{height}pt;z-index:{};visibility:{visibility}", index + 1));
        let vml_rgb = |[r, g, b]: [u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
        if let Some(color) = note.appearance.fill {
            shape.set("fillcolor", &vml_rgb(color));
        } else {
            shape.set("filled", "f");
        }
        if let Some((color, width)) = note.appearance.stroke {
            shape.set("strokecolor", &vml_rgb(color));
            shape.set("strokeweight", &format!("{width}pt"));
        } else {
            shape.set("stroked", "f");
        }
        let direction = match note.appearance.reading_order {
            Some(CellReadingOrder::LeftToRight) => "direction:ltr",
            Some(CellReadingOrder::RightToLeft) => "direction:rtl",
            _ => "mso-direction-alt:auto",
        };
        let flow = match note.alignment.orientation {
            NoteTextOrientation::Horizontal => "",
            NoteTextOrientation::Vertical | NoteTextOrientation::Clockwise => {
                ";layout-flow:vertical"
            }
            NoteTextOrientation::Counterclockwise => {
                ";layout-flow:vertical;mso-layout-flow-alt:bottom-to-top"
            }
            NoteTextOrientation::Stacked => {
                ";layout-flow:vertical;mso-layout-flow-alt:top-to-bottom"
            }
        };
        let mut textbox = Element::new("v:textbox").with("style", &format!("{direction}{flow}"));
        if let Some([left, top, right, bottom]) = note.appearance.insets {
            shape.set("o:insetmode", "custom");
            textbox.set(
                "inset",
                &format!("{left}pt, {top}pt, {right}pt, {bottom}pt"),
            );
        }
        let mut html = Element::new("div").with("style", "text-align:left");
        html.resolve_created_namespaces();
        textbox.push(html);
        shape.push(textbox);
        let mut data = Element::new("x:ClientData").with("ObjectType", "Note");
        data.push(Element::new("x:MoveWithCells"));
        data.push(Element::new("x:SizeWithCells"));
        data.push(Element::value(
            "x:Anchor",
            &format!(
                "{}, {}, {}, {}, {}, {}, {}, {}",
                from.column - 1,
                (from.x_offset / 0.75).round() as i32,
                from.row - 1,
                (from.y_offset / 0.75).round() as i32,
                to.column - 1,
                (to.x_offset / 0.75).round() as i32,
                to.row - 1,
                (to.y_offset / 0.75).round() as i32,
            ),
        ));
        if note.skip_print {
            data.push(Element::value("x:PrintObject", "False"));
        }
        if let Some(alignment) = note.alignment.horizontal {
            let value = match alignment {
                ParagraphAlignment::Left => "Left",
                ParagraphAlignment::Center => "Center",
                ParagraphAlignment::Right => "Right",
                ParagraphAlignment::Justify => "Justify",
                ParagraphAlignment::Distributed => "Distributed",
            };
            data.push(Element::value("x:TextHAlign", value));
        }
        let vertical = match note.alignment.vertical {
            NoteVerticalAlignment::Top => "Top",
            NoteVerticalAlignment::Center => "Center",
            NoteVerticalAlignment::Bottom => "Bottom",
            NoteVerticalAlignment::Justify => "Justify",
            NoteVerticalAlignment::Distributed => "Distributed",
        };
        data.push(Element::value("x:TextVAlign", vertical));
        data.push(Element::value("x:AutoFill", "False"));
        data.push(Element::value("x:Row", &(row - 1).to_string()));
        data.push(Element::value("x:Column", &(column - 1).to_string()));
        if note.visible {
            data.push(Element::new("x:Visible"));
        }
        shape.push(data);
        drawing.push(shape);
    }
    comments.push(authors);
    comments.push(list);
    let comments_part = unique_part(package, "xl/wxele-comments", "xml");
    let drawing_part = unique_part(package, "xl/drawings/wxele-notes", "vml");
    package.put(&comments_part, &comments);
    package.put(&drawing_part, &drawing);
    add_type(
        package,
        &comments_part,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
    )?;
    add_type(
        package,
        &drawing_part,
        "application/vnd.openxmlformats-officedocument.vmlDrawing",
    )?;
    add_relationship(package, part, &comments_part, "comments")?;
    let id = add_relationship(package, part, &drawing_part, "vmlDrawing")?;
    let prefix = root.ensure_namespace(
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    let reference = root
        .new_child("legacyDrawing")
        .with(&format!("{prefix}:id"), &id);
    replace_ordered(root, reference);
    Ok(())
}

fn index_source_cells(data: Option<&Element>) -> std::collections::HashMap<&str, &Element> {
    data.into_iter()
        .flat_map(|data| data.elements())
        .filter(|row| is_sheet_element(row, "row"))
        .flat_map(|row| row.elements())
        .filter(|cell| is_sheet_element(cell, "c"))
        .filter_map(|cell| Some((cell.attr("r")?, cell)))
        .collect()
}

fn row_without_cells(row: &Element) -> Element {
    row.clone_with_children(
        row.children.iter()
            .filter(|node| !matches!(node, Node::Element(e) if is_sheet_element(e, "c")))
            .cloned()
            .collect(),
    )
}

pub fn write(d: &Document) -> Result<Package> {
    if matches!(&d.content, Content::Sheets(sheets) if sheets.iter().any(|sheet| !sheet.xls_header_pictures.is_empty()))
    {
        let mut converted = d.clone();
        if let Content::Sheets(sheets) = &mut converted.content {
            for sheet in sheets
                .iter_mut()
                .filter(|sheet| !sheet.xls_header_pictures.is_empty())
            {
                let images = super::xls_print::header_pictures::convert(
                    &converted.xls_header_picture_groups,
                    &sheet.xls_header_pictures,
                )
                .ok_or(
                    "XLS のヘッダー／フッター画像の書式を保持するには XLS 形式で保存してください",
                )?;
                for (slot, image) in images {
                    if !sheet.removed_header_images.contains(&slot) {
                        sheet.header_images.entry(slot).or_insert(image);
                    }
                }
            }
        }
        return write_with_print_definitions(&converted, None, None);
    }
    write_with_print_definitions(d, None, None)
}

pub(super) fn rebuild_for_xls_comparison(d: &Document, source: &Package) -> Result<Package> {
    let workbook = source.get("xl/workbook.xml")?;
    let mut rebuilt =
        write_with_print_definitions(d, workbook.child_ns("definedNames", NS), Some(source))?;
    // Relationship and sheet IDs are identities, not worksheet content. Reuse
    // them only after matching the independently regenerated relationship
    // type, target part and sheet name. Unknown attributes/parts still fail the
    // full comparison; none are copied from the source here.
    let rel_part = "xl/_rels/workbook.xml.rels";
    let old_rels = source.get(rel_part)?;
    let mut new_rels = rebuilt.get(rel_part)?;
    let mut ids = BTreeMap::new();
    let mut used = std::collections::BTreeSet::new();
    for rel in new_rels.elements_mut() {
        let Some(target) = rel.attr("Target") else {
            continue;
        };
        let target = resolve_part("xl/workbook.xml", target)?;
        let matches: Vec<_> = old_rels
            .elements()
            .filter(|old| {
                old.attr("Type") == rel.attr("Type")
                    && old.attr("TargetMode") == rel.attr("TargetMode")
                    && old
                        .attr("Target")
                        .and_then(|value| resolve_part("xl/workbook.xml", value).ok())
                        .as_ref()
                        == Some(&target)
            })
            .collect();
        if let [old] = matches.as_slice()
            && let (Some(new_id), Some(old_id), Some(old_target)) =
                (rel.attr("Id"), old.attr("Id"), old.attr("Target"))
            && used.insert(old_id.to_owned())
        {
            ids.insert(new_id.to_owned(), old_id.to_owned());
            rel.set("Id", old_id);
            rel.set("Target", old_target);
        }
    }
    let order: Vec<_> = old_rels
        .elements()
        .filter_map(|rel| rel.attr("Id"))
        .collect();
    if order.len() == new_rels.elements().count() {
        let by_id: BTreeMap<_, _> = new_rels
            .elements()
            .filter_map(|rel| Some((rel.attr("Id")?.to_owned(), rel.clone())))
            .collect();
        if let Some(ordered) = order
            .iter()
            .map(|id| by_id.get(*id).cloned())
            .collect::<Option<Vec<_>>>()
        {
            for (slot, rel) in new_rels.elements_mut().zip(ordered) {
                *slot = rel;
            }
        }
    }
    let mut regenerated = rebuilt.get("xl/workbook.xml")?;
    if let (Some(old_sheets), Some(new_sheets)) = (
        workbook.child_ns("sheets", NS),
        regenerated.child_ns_mut("sheets", NS),
    ) {
        for sheet in new_sheets.elements_mut() {
            let Some(id) = sheet.attr("r:id").and_then(|id| ids.get(id)) else {
                continue;
            };
            let matches: Vec<_> = old_sheets
                .elements()
                .filter(|old| {
                    is_sheet_element(old, "sheet")
                        && old.attr("name") == sheet.attr("name")
                        && old.attr("r:id") == Some(id.as_str())
                })
                .collect();
            if let [old] = matches.as_slice()
                && let Some(sheet_id) = old.attr("sheetId")
                && sheet_id.parse::<u32>().is_ok_and(|id| id > 0)
            {
                sheet.set("r:id", id);
                sheet.set("sheetId", sheet_id);
                // An omitted sheet state defaults to visible.
                if old.local() == "sheet"
                    && sheet.local() == "sheet"
                    && old.namespace_uri() == Some(NS)
                    && sheet.namespace_uri() == Some(NS)
                    && old.attr("state").is_none()
                    && sheet.attr("state") == Some("visible")
                {
                    sheet.remove_attribute("state");
                }
            }
        }
    }
    rebuilt.put(rel_part, &new_rels);
    // The XLSX writer adds a request to recalculate on open. Retain the
    // original omission when the request is the only regenerated setting.
    if workbook.child_ns("calcPr", NS).is_none()
        && regenerated.child_ns("calcPr", NS).is_some_and(|calc| {
            calc.attrs.len() == 1
                && calc.attr("fullCalcOnLoad") == Some("1")
                && calc.children.is_empty()
        })
    {
        regenerated.remove_ns("calcPr", NS);
    }
    if let Some(protection) = workbook.child_ns("workbookProtection", NS) {
        let settings = super::xls_protection::from_xlsx(&workbook)?;
        if let Some((prefix, _)) = protection.name.split_once(':') {
            let declaration = format!("xmlns:{prefix}");
            if workbook.attr(&declaration) == Some(NS) {
                regenerated.ensure_namespace(prefix, NS);
            }
        }
        if let Some(protection) = super::xls_protection::to_xlsx(&regenerated, settings) {
            insert_workbook_protection(&mut regenerated, protection);
        }
    }
    rebuilt.put("xl/workbook.xml", &regenerated);
    // Content-type entries form a keyed set. Worksheet reordering changes
    // their emission order, but not the declared part types.
    let part = "[Content_Types].xml";
    let old_types = source.get(part)?;
    let mut new_types = rebuilt.get(part)?;
    // An XML default is unnecessary when every XML part has an override.
    // Drop only the plain default generated by our writer for comparison.
    let types_ns = "http://schemas.openxmlformats.org/package/2006/content-types";
    if old_types.namespace_uri() == Some(types_ns)
        && new_types.namespace_uri() == Some(types_ns)
        && !old_types.elements().any(|entry| {
            entry.local() == "Default"
                && entry
                    .attr("Extension")
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
        })
        && source
            .parts
            .keys()
            .filter(|name| {
                name.as_str() != part
                    && name
                        .rsplit_once('.')
                        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("xml"))
            })
            .all(|name| {
                let part_name = format!("/{name}");
                old_types.elements().any(|entry| {
                    entry.namespace_uri() == Some(types_ns)
                        && entry.local() == "Override"
                        && entry.attr("PartName") == Some(part_name.as_str())
                })
            })
    {
        new_types.children.retain(|node| {
            !matches!(node, Node::Element(entry)
                if entry.namespace_uri() == Some(types_ns)
                    && entry.local() == "Default"
                    && entry.attrs.len() == 2
                    && entry.children.is_empty()
                    && entry.attr("Extension") == Some("xml")
                    && entry.attr("ContentType") == Some("application/xml"))
        });
    }
    let key = |entry: &Element| -> Option<(String, String)> {
        let attribute = match entry.local() {
            "Default" => "Extension",
            "Override" => "PartName",
            _ => return None,
        };
        Some((entry.local().to_owned(), entry.attr(attribute)?.to_owned()))
    };
    let old_order = old_types.elements().map(&key).collect::<Option<Vec<_>>>();
    let entries = new_types
        .elements()
        .map(|entry| Some((key(entry)?, entry.clone())))
        .collect::<Option<BTreeMap<_, _>>>();
    if let (Some(order), Some(entries)) = (old_order, entries)
        && order.len() == new_types.elements().count()
        && entries.len() == order.len()
        && let Some(ordered) = order
            .iter()
            .map(|key| entries.get(key).cloned())
            .collect::<Option<Vec<_>>>()
    {
        for (slot, entry) in new_types.elements_mut().zip(ordered) {
            *slot = entry;
        }
    }
    rebuilt.put(part, &new_types);
    if let Content::Sheets(sheets) = &d.content {
        let styles = styles_part(source).and_then(|part| source.get(&part)).ok();
        let colors = super::colors::WorkbookColors::read(source, styles.as_ref());
        for sheet in sheets {
            let Some(part) = sheet.source_part.as_deref() else {
                continue;
            };
            if sheet.chart_sheet_print.is_some() {
                align_chart_sheet_printer_link(source, &mut rebuilt, part);
            }
            if let Some(note) = note_part(source, part)?
                && note_part(&rebuilt, part)?.as_ref() == Some(&note)
                && let (Ok(original), Ok(candidate)) = (source.get(&note), rebuilt.get(&note))
                && let (Some(original), Some(candidate)) = (
                    canonical_note_run_markup(original, &colors, sheet.print.print_notes),
                    canonical_note_run_markup(candidate, &colors, sheet.print.print_notes),
                )
                && super::xml::same_markup(&original.bytes(), &candidate.bytes())
            {
                rebuilt
                    .parts
                    .insert(note.clone(), source.parts[&note].clone());
            }
        }
    }
    Ok(rebuilt)
}

fn align_chart_sheet_printer_link(source: &Package, rebuilt: &mut Package, part: &str) {
    let rel_part = super::charts::relpath(part);
    let (Ok(original), Ok(mut candidate), Ok(old_links), Ok(mut links)) = (
        source.get(part),
        rebuilt.get(part),
        source.get(&rel_part),
        rebuilt.get(&rel_part),
    ) else {
        return;
    };
    let (Some(old_setup), Some(new_setup)) = (
        original.child_ns("pageSetup", NS),
        candidate.child_ns_mut("pageSetup", NS),
    ) else {
        return;
    };
    let (Some(old_id), Some(new_id)) = (old_setup.attr("r:id"), new_setup.attr("r:id")) else {
        return;
    };
    let (Some(old_target), Some(new_target)) = (
        printer_settings_part(source, part, old_setup),
        printer_settings_part(rebuilt, part, new_setup),
    ) else {
        return;
    };
    if old_target != new_target
        || (old_id != new_id && links.elements().any(|link| link.attr("Id") == Some(old_id)))
    {
        return;
    }
    let Some(old_link) = old_links
        .elements()
        .find(|link| link.attr("Id") == Some(old_id))
    else {
        return;
    };
    let Some(new_link) = links
        .elements_mut()
        .find(|link| link.attr("Id") == Some(new_id))
    else {
        return;
    };
    if let Some(target) = old_link.attr("Target") {
        new_link.set("Target", target);
    }
    // Moving a chart can write defaults explicitly. Match that spelling only
    // when the regenerated setup already resolves to the same value.
    let device = printer_mode(rebuilt, part, new_setup);
    let (copies, [horizontal, vertical]) = page_setup_defaults(new_setup, device.as_ref());
    let orientation = if default_print_landscape(new_setup, device.as_ref()) {
        "landscape"
    } else {
        "portrait"
    };
    for (attribute, value) in [
        ("orientation", orientation.to_string()),
        ("blackAndWhite", "0".into()),
        ("draft", "0".into()),
        ("horizontalDpi", horizontal.unwrap_or(0).to_string()),
        ("verticalDpi", vertical.unwrap_or(0).to_string()),
        ("copies", copies.to_string()),
        ("useFirstPageNumber", "0".into()),
    ] {
        if new_setup.attr(attribute).is_none() && old_setup.attr(attribute) == Some(value.as_str())
        {
            new_setup.set(attribute, &value);
        }
    }
    // Compare the generated printer bytes and the remaining markup unchanged.
    new_link.set("Id", old_id);
    new_setup.set("r:id", old_id);
    rebuilt.put(&rel_part, &links);
    rebuilt.put(part, &candidate);
}

fn write_with_print_definitions(
    d: &Document,
    print_definitions: Option<&Element>,
    rebuild_source: Option<&Package>,
) -> Result<Package> {
    let Content::Sheets(sheets) = &d.content else {
        return Err("表計算ではありません".into());
    };
    for sheet in sheets {
        if !(1..=32767).contains(&sheet.print.copies) {
            return Err("XLSX の印刷部数は1〜32767で指定してください".into());
        }
        if sheet.chart_sheet_print.is_none()
            && sheet
                .print
                .first_page_number
                .is_some_and(|number| !(-32767..=32767).contains(&number))
        {
            return Err("XLSX の先頭ページ番号は-32767〜32767で指定してください".into());
        }
        if sheet.chart_sheet_print.is_none()
            && sheet
                .print
                .fit_pages
                .is_some_and(|pages| pages.into_iter().any(|count| count > 32767))
        {
            return Err("XLSX の印刷ページ数は0〜32767で指定してください".into());
        }
        for (positions, partial, axis, max, span_limit) in [
            (
                &sheet.print.row_breaks,
                &sheet.print.partial_row_breaks,
                "行",
                1_048_576,
                16_384,
            ),
            (
                &sheet.print.column_breaks,
                &sheet.print.partial_column_breaks,
                "列",
                16_384,
                1_048_576,
            ),
        ] {
            if positions.iter().any(|id| !(1..=max).contains(id))
                || partial.iter().any(|b| {
                    !(1..=max).contains(&b.position)
                        || b.first == 0
                        || b.last < b.first
                        || b.last > span_limit
                })
            {
                return Err(format!(
                    "{}: XLSX の{axis}改ページの位置が範囲外です",
                    sheet.name
                ));
            }
            if break_spans(positions, partial, span_limit).len()
                > PrintSettings::XLSX_MANUAL_BREAK_LIMIT
            {
                return Err(format!(
                    "{}: XLSX の{axis}改ページは{}件まで指定できます",
                    sheet.name,
                    PrintSettings::XLSX_MANUAL_BREAK_LIMIT
                ));
            }
        }
    }
    if !sheets.iter().any(|s| s.visibility.visible()) {
        return Err("表示シートがありません".into());
    }
    let mut source_parts = std::collections::BTreeSet::new();
    for source in sheets
        .iter()
        .filter_map(|sheet| sheet.source_part.as_deref())
    {
        if !source_parts.insert(source) {
            return Err("複数のシートが同じ元パーツを参照しています。保存を中止しました。".into());
        }
    }
    let mut p = d.package.as_deref().cloned().unwrap_or_else(|| {
        base_package(
            "xl/workbook.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
        )
    });
    write_note_part_edits(&mut p, sheets)?;
    for (part, xml) in &d.pivot_record_edits {
        if !p.parts.contains_key(part) {
            return Err("更新するピボットキャッシュの元パーツがありません".into());
        }
        p.parts.insert(part.clone(), xml.as_bytes().to_vec());
    }
    if let Some(enabled) = d.pivot_refresh_on_load {
        super::pivot_cache::set_refresh_on_load(&mut p, sheets, enabled)?;
    }
    let mut book = p.get("xl/workbook.xml").unwrap_or_else(|_| {
        Element::new("workbook").with("xmlns", NS).with(
            "xmlns:r",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        )
    });
    if d.package.is_none()
        && let Some(settings) = d.xls_workbook_protection
        && let Some(protection) = super::xls_protection::to_xlsx(&book, settings)
    {
        insert_workbook_protection(&mut book, protection);
    }
    let view_id = primary_workbook_view(&book);
    let active_sheet = d
        .active_sheet_name
        .as_ref()
        .and_then(|_| d.active_sheet_index());
    let first_sheet = d.first_sheet_name.as_deref().and_then(|name| {
        sheets
            .iter()
            .position(|sheet| sheet.name == name && sheet.visibility.visible())
    });
    let active_sheet_changed = active_sheet.is_some_and(|index| {
        workbook_view(&book, view_id)
            .and_then(|view| view.attr("activeTab"))
            .and_then(|value| value.parse::<usize>().ok())
            != Some(index)
    });
    let object_display = match d.sheet_object_display {
        SheetObjectDisplay::All => "all",
        SheetObjectDisplay::Placeholders => "placeholders",
        SheetObjectDisplay::Hidden => "none",
    };
    let date1904 = d.date_system == crate::date_format::DateSystem::Excel1904;
    if let Some(properties) = book.child_mut("workbookPr") {
        if properties.attr("showObjects").is_some() || object_display != "all" {
            properties.set("showObjects", object_display);
        }
        if date1904 || properties.attr("date1904").is_some() {
            properties.set("date1904", if date1904 { "1" } else { "0" });
        }
    } else if object_display != "all" || date1904 {
        let index = book.children.iter().position(|node| {
            matches!(node, Node::Element(element) if !matches!(element.local(), "fileVersion" | "fileSharing"))
        }).unwrap_or(book.children.len());
        let mut properties = book.new_child("workbookPr");
        if object_display != "all" {
            properties.set("showObjects", object_display);
        }
        if date1904 {
            properties.set("date1904", "1");
        }
        book.children.insert(index, Node::Element(properties));
    }
    if let Some(legacy) = book.child_mut("bookPr")
        && legacy.attr("date1904").is_some()
    {
        legacy.set("date1904", if date1904 { "1" } else { "0" });
    }
    let mut relationships = p.get("xl/_rels/workbook.xml.rels").unwrap_or_else(|_| {
        Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        )
    });
    let dynamic_ids = dynamic_arrays::indices(&p, &relationships)?;
    let install_dynamic = sheets.iter().any(|sheet| !sheet.spill_ranges.is_empty())
        && !p.parts.contains_key("xl/metadata.xml")
        && linked_workbook_part(&relationships, "sheetMetadata", "セルメタデータ")?.is_none();
    let dynamic_id = if install_dynamic { Some(1) } else { dynamic_ids.first().copied() };
    let mut sheet_nodes = Vec::with_capacity(sheets.len());
    let (style_path, stylesheet) = workbook_styles(&p, &relationships)?;
    let mut styles = stylesheet
        .unwrap_or_else(|| default_workbook_styles(d.workbook_normal_font.as_ref()));
    book.ensure_namespace("", NS);
    book.ensure_namespace(
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    styles.ensure_namespace("", NS);
    relationships.ensure_namespace(
        "",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    for (name, child) in [
        ("fonts", Element::new("font")),
        ("fills", Element::new("fill")),
        ("cellXfs", Element::new("xf")),
    ] {
        if styles.child(name).is_none() {
            let mut e = Element::new(name).with("count", "1");
            e.push(child);
            styles.push(e);
        }
    }
    let mut style_cache = BTreeMap::new();
    let original_font_count = styles.child("fonts").map_or(0, |fonts| fonts.elements().count());
    let normal_font_id = normal_style_font_index(&styles);
    let normal_font_id = if normal_font_id < original_font_count { normal_font_id } else { 0 };
    let normal_font_id = normal_font_id.to_string();
    let shared_part = shared_string_part(&relationships)?;
    let mut shared_strings = shared_string_table(&p, &shared_part)?;
    if let Some(strings) = &mut shared_strings {
        let mut repaired = false;
        for item in strings.elements_mut().filter(|item| is_sheet_element(item, "si")) {
            repaired |= repair_phonetic_font_id(item, original_font_count, &normal_font_id);
        }
        if repaired {
            p.put(&shared_part, strings);
        }
    }
    let shared_items: Vec<_> = shared_strings
        .iter()
        .flat_map(Element::elements)
        .filter(|element| is_sheet_element(element, "si"))
        .collect();
    let mut default_style_cache = BTreeMap::new();
    let default_colors = super::colors::WorkbookColors::read(&p, Some(&styles));
    let digit_width = column_digit_width(&default_colors, Some(&styles));
    let styleless_source =
        rebuild_source.is_some_and(|source| !source.parts.contains_key("xl/styles.xml"));
    // Compare against the same effective Normal style used at import. The
    // source may omit the style part, but the cell still inherits its defaults.
    let implicit_cell_style = rebuild_source.map(|_| read_style(Some(&styles), None, &default_colors));
    let mut binding_parser = ironcalc_base::expressions::parser::new_parser_english(
        sheets.iter().map(|sheet| sheet.name.clone()).collect(),
        crate::defined_names::list(d)
            .map(|names| crate::defined_names::definitions(&names))
            .unwrap_or_default(),
        Default::default(),
    );
    for (index, sheet) in sheets.iter().enumerate() {
        if sheet.row_styles.keys().any(|r| *r == 0 || *r > 1_048_576)
            || sheet.column_styles.keys().any(|c| *c == 0 || *c > 16384)
        {
            return Err("行・列の既定書式の位置が範囲外です".into());
        }
        let part = sheet.source_part.clone().unwrap_or_else(|| {
            (1..)
                .map(|n| {
                    format!(
                        "xl/{}/wxele-sheet{n}.xml",
                        if sheet.chart_sheet_print.is_some() {
                            "chartsheets"
                        } else {
                            "worksheets"
                        }
                    )
                })
                .find(|name| !p.parts.contains_key(name))
                .unwrap()
        });
        let existing = relationships
            .elements()
            .find(|e| {
                e.attr("Type").is_some_and(|s| {
                    s.ends_with(if sheet.chart_sheet_print.is_some() {
                        "/chartsheet"
                    } else {
                        "/worksheet"
                    })
                }) && e
                    .attr("Target")
                    .and_then(|t| resolve_part("xl/workbook.xml", t).ok())
                    .as_deref()
                    == Some(&part)
            })
            .and_then(|e| e.attr("Id"))
            .map(String::from);
        let create_chart_sheet = sheet.chart_sheet_print.is_some() && existing.is_none();
        if create_chart_sheet
            && (sheet.source_part.is_some() && rebuild_source.is_none()
                || sheet.charts.len() != 1
                || !sheet.cells.is_empty()
                || !sheet.pictures.is_empty()
                || !sheet.shapes.is_empty()
                || !sheet.grouped_charts.is_empty()
                || !sheet.grouped_pictures.is_empty()
                || !sheet.grouped_shapes.is_empty())
        {
            return Err("グラフシートの元の参照がありません".into());
        }
        let id=existing.unwrap_or_else(||{let id=(1..).map(|n|format!("wxeleSheet{n}")).find(|id|!relationships.elements().any(|e|e.attr("Id")==Some(id))).unwrap();relationships.push(Element::new("Relationship").with("Id",&id).with("Type",if sheet.chart_sheet_print.is_some() {"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet"} else {"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet"}).with("Target",part.trim_start_matches("xl/")));id});
        let mut sheet_node = workbook_sheets(&book)
            .find(|sheet| sheet.attr("r:id") == Some(&id))
            .cloned()
            .unwrap_or_else(|| {
                book.new_child("sheet").with(
                    "sheetId",
                    &(workbook_sheets(&book)
                        .filter_map(|sheet| sheet.attr("sheetId")?.parse::<usize>().ok())
                        .max()
                        .unwrap_or(0)
                        + index
                        + 1)
                    .to_string(),
                )
            });
        sheet_node.set("name", &sheet.name);
        sheet_node.set("state", sheet.visibility.xml());
        sheet_node.set("r:id", &id);
        sheet_nodes.push(sheet_node);
        if let Some(original_print) = &sheet.chart_sheet_print {
            if create_chart_sheet {
                let mut root = Element::new("chartsheet").with("xmlns", NS);
                write_imported_tab_color(&mut root, sheet);
                let names = rebuild_source.and_then(|source| {
                    super::charts::ChartPartNames::read(source, &part, &sheet.charts)
                });
                super::charts::write_with_part_names(
                    &mut p,
                    &mut root,
                    (sheet, sheets),
                    &part,
                    index,
                    names.as_ref(),
                    &d.xls_header_picture_groups,
                )?;
                super::charts::copy_chart_print_to_sheet(
                    &mut p,
                    &part,
                    &mut root,
                    sheet,
                    &sheet.charts[0],
                    &Element::new("worksheet").with("xmlns", NS),
                )?;
                write_chart_print_size(&mut root, NS, sheet.xls_chart_print_size);
                write_chart_print_centering(&mut root, NS, sheet.chart_print_centering);
                p.put(&part, &root);
                add_type(
                    &mut p,
                    &format!("/{part}"),
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml",
                )?;
                continue;
            }
            let mut root = p.get(&part)?;
            if root.local() != "chartsheet" || !sheet.cells.is_empty() {
                return Err("グラフシートの内容の変更は保存できません".into());
            }
            super::charts::write_chart_sheet_chart(&mut p, &part, &root, sheet, sheets)?;
            let print_changed =
                patch_chart_sheet_print(&mut p, &part, &mut root, original_print, &sheet.print)?;
            let size_changed = write_chart_print_size(&mut root, NS, sheet.xls_chart_print_size);
            let centering_changed =
                write_chart_print_centering(&mut root, NS, sheet.chart_print_centering);
            let images_changed = !sheet.header_images.is_empty()
                || !sheet.removed_header_images.is_empty()
                || sheet.inherited_even_images.contains(&true);
            if images_changed {
                super::xlsx_header_images::write(&mut p, &part, &mut root, sheet)?;
            }
            if print_changed || size_changed || centering_changed || images_changed {
                p.put(&part, &root);
            }
            continue;
        }
        let mut root = p
            .get(&part)
            .unwrap_or_else(|_| Element::new("worksheet").with("xmlns", NS));
        if root.local() == "chartsheet" {
            return Err(
                "グラフシートの情報が不足しています。元のブックを開き直してください".into(),
            );
        }
        root.ensure_namespace("", NS);
        repair_phonetic_font_id(&mut root, original_font_count, &normal_font_id);
        const OFFICE_REL: &str =
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        if rebuild_source
            .and_then(|source| source.get(&part).ok())
            .is_some_and(|source| source.attr("xmlns:r") == Some(OFFICE_REL))
        {
            root.ensure_namespace("r", OFFICE_REL);
        }
        if let Some(xml) = &sheet.pending_auto_filter {
            let filter = super::xml::parse(xml.as_bytes())?;
            if let Some(existing) = root.child_ns_mut("autoFilter", NS) {
                if existing.attr("ref").and_then(crate::model::range)
                    != filter.attr("ref").and_then(crate::model::range)
                {
                    return Err("絞り込み範囲が変更されています".into());
                }
                super::pivot_cache::save_filter::install_columns(existing, &filter)?;
            } else {
                replace_ordered(&mut root, filter);
            }
        }
        if !sheet.clear_saved_filter && (sheet.pending_auto_filter.is_some() || sheet.pending_table_filter) {
            if let Some(props) = root.child_ns_mut("sheetPr", NS) {
                props.set("filterMode", "1");
            } else {
                let props = root.new_child("sheetPr").with("filterMode", "1");
                replace_ordered(&mut root, props);
            }
        }
        if sheet.clear_saved_filter {
            super::pivot_cache::clear_filter_conditions(&mut root);
        }
        write_imported_tab_color(&mut root, sheet);
        let outline_view_override = sheet.show_outline_symbols != outline_symbols_default(&root);
        if has_custom_view(sheet)
            || outline_view_override
            || active_sheet_changed && active_sheet == Some(index)
            || root.child_ns("sheetViews", NS).is_some_and(|views| {
                views
                    .elements()
                    .any(|view| matches_sheet_view(view, view_id))
            })
        {
            let mut views = root
                .child_ns("sheetViews", NS)
                .cloned()
                .unwrap_or_else(|| Element::new("sheetViews"));
            if !views
                .elements()
                .any(|view| matches_sheet_view(view, view_id))
            {
                let view = views
                    .new_child("sheetView")
                    .with("workbookViewId", &view_id.to_string());
                let index = views
                    .children
                    .iter()
                    .position(|node| matches!(node, Node::Element(e) if e.local() == "extLst"))
                    .unwrap_or(views.children.len());
                views.children.insert(index, Node::Element(view));
            }
            let view = views
                .elements_mut()
                .filter(|view| matches_sheet_view(view, view_id))
                .last()
                .unwrap();
            if active_sheet_changed {
                view.set(
                    "tabSelected",
                    if active_sheet == Some(index) {
                        "1"
                    } else {
                        "0"
                    },
                );
            }
            if let Some(splits) = sheet.frozen_panes {
                patch_frozen_panes(view, splits);
                let active = sheet.active_cell.unwrap_or((1, 1));
                let active_index = frozen_pane_index(splits, active);
                for (&index, &saved) in &sheet.inactive_pane_selections {
                    let cell = saved.active;
                    if index == active_index || index != frozen_pane_index(splits, cell)
                        || !saved.fits(XLSX_VIEW_LIMITS)
                    {
                        continue;
                    }
                    let pane = FROZEN_PANE_NAMES[usize::from(index)];
                    let address = address(cell.0, cell.1);
                    let reference = if saved.area == grid_rect(cell, cell) {
                        address.clone()
                    } else {
                        PrintRegion::Cells(saved.area).reference(false)
                    };
                    let existing = view.elements_mut().find(|element| {
                        is_sheet_element(element, "selection")
                            && element.attr("pane").unwrap_or("topLeft") == pane
                    });
                    if let Some(selection) = existing {
                        if selection.attr("activeCell").and_then(parse_address) != Some(cell)
                            || rectangular_selection_area(selection) != Some(saved.area)
                        {
                            selection.set("activeCell", &address);
                            selection.set("sqref", &reference);
                            selection.remove_attribute("activeCellId");
                        }
                    } else {
                        let mut selection = view.new_child("selection");
                        if pane != "topLeft" {
                            selection.set("pane", pane);
                        }
                        selection.set("activeCell", &address);
                        selection.set("sqref", &reference);
                        insert_pane_selection(view, selection);
                    }
                }
            }
            if let Some(cell) = sheet.active_cell.or(sheet.selection_end.map(|_| (1, 1))) {
                patch_active_selection(view, sheet, cell, sheet.selection_end);
            }
            if let Some(origin) = sheet.view_origin {
                patch_view_origin(view, origin);
            }
            let palette_color = |index| super::colors::palette_color(&d.indexed_colors, index);
            if gridline_index(view).map(palette_color) != sheet.gridline_color {
                if let Some(color) = sheet.gridline_color {
                    let index = (0..64)
                        .find(|&index| palette_color(index) == color)
                        .ok_or("格子線の色が XLSX のインデックス色にありません")?;
                    view.set("defaultGridColor", "0");
                    view.set("colorId", &index.to_string());
                } else {
                    view.set("defaultGridColor", "1");
                    view.remove_attribute("colorId");
                }
            }
            for (key, value) in [
                ("rightToLeft", sheet.right_to_left),
                ("showGridLines", sheet.show_gridlines),
                ("showRowColHeaders", sheet.show_headings),
                ("showZeros", sheet.show_zeros),
                ("showFormulas", sheet.show_formulas),
            ] {
                view.set(key, if value { "1" } else { "0" });
            }
            if outline_view_override || view.attr("showOutlineSymbols").is_some() {
                view.set(
                    "showOutlineSymbols",
                    if sheet.show_outline_symbols { "1" } else { "0" },
                );
            }
            replace_ordered(&mut root, views);
        }
        if let Some(settings) = sheet.sheet_protection {
            // A passwordless sheet can be unprotected after reopening it.
            // Keep existing hashes, permissions and extension payloads intact.
            if sheet.basic_protection_editable()
                && let Some(original) = super::xls_protection::worksheet_settings(&root)
                && original[3] == 0 && original != settings
            {
                root.remove_ns("sheetProtection", NS);
            }
            super::xls_protection::add_worksheet_settings(&mut root, settings);
        }
        let old_data = root.child_ns("sheetData", NS).cloned();
        let mut foreign_sheet_data = BTreeMap::new();
        if let Some(source) = d.package.as_deref() {
            for part in sheet
                .cells
                .values()
                .filter_map(|cell| cell.source_sheet_part.as_deref())
                .collect::<BTreeSet<_>>()
            {
                foreign_sheet_data
                    .insert(part, source.get(part)?.child_ns("sheetData", NS).cloned());
            }
        }
        // Source addresses refer to the original worksheet, including after
        // a cross-sheet move. Borrow the XML nodes until sheetData is rebuilt.
        let source_cells = index_source_cells(old_data.as_ref());
        // Check sparse edits and removals, including edits from non-interactive
        // paths. Never materialize all coordinates of a whole-column array.
        if !sheet.result_ranges.is_empty() {
            for (addr, cell) in &sheet.cells {
                if cell.source_sheet_part.is_none()
                    && (cell.source_address.as_deref() == Some(addr.as_str())
                        || sheet.calculated_array_cells.contains(addr))
                    && cell.original_input.as_deref() == Some(cell.input.as_str())
                {
                    continue;
                }
                if (!cell.input.is_empty() || source_cells.contains_key(addr.as_str()))
                    && let Some((r, c)) = parse_address(addr)
                {
                    sheet.check_result_range((r, c, r, c))?;
                }
            }
            for &addr in source_cells.keys() {
                if !sheet.cells.contains_key(addr) && let Some((r, c)) = parse_address(addr) {
                    sheet.check_result_range((r, c, r, c))?;
                }
            }
        }
        let foreign_cells: BTreeMap<_, _> = foreign_sheet_data.iter()
            .map(|(&part, data)| (part, index_source_cells(data.as_ref())))
            .collect();
        let mut original_rows = std::collections::HashMap::new();
        let mut rows: BTreeMap<u32, Element> = BTreeMap::new();
        let row_targets: BTreeMap<u32, u32> = sheet
            .source_rows
            .iter()
            .map(|(now, old)| (*old, *now))
            .collect();
        if let Some(old) = &old_data {
            for row in old.elements().filter(|e| is_sheet_element(e, "row")) {
                if let Some(r) = row.attr("r").and_then(|s| s.parse::<u32>().ok()) {
                    original_rows.insert(r, row);
                    let target = if !sheet.source_rows_tracked {
                        Some(r)
                    } else {
                        row_targets.get(&r).copied()
                    };
                    let Some(r) = target else {
                        continue;
                    };
                    let mut row = row_without_cells(row);
                    row.set("r", &r.to_string());
                    rows.insert(r, row);
                }
            }
        }

        let mut formula_context = ironcalc_base::expressions::types::CellReferenceRC {
            sheet: sheet.name.clone(),
            row: 1,
            column: 1,
        };
        for (addr, cell) in &sheet.cells {
            let Some((r, col)) = parse_address(addr) else {
                continue;
            };
            let row = rows.entry(r).or_insert_with(|| {
                let source = if sheet.source_rows_tracked {
                    sheet.source_rows.get(&r).copied()
                } else {
                    Some(r)
                };
                let mut row = source
                    .and_then(|number| original_rows.get(&number))
                    .map(|row| row_without_cells(row))
                    .unwrap_or_else(|| root.new_child("row"));
                row.set("r", &r.to_string());
                row
            });
            let source_address = cell.source_address.as_deref().unwrap_or(addr);
            let source_cell = if cell.source_address.is_some() || cell.original_input.is_some() {
                let index = match cell.source_sheet_part.as_deref() {
                    Some(part) => foreign_cells.get(part),
                    None => Some(&source_cells),
                };
                index.and_then(|cells| cells.get(source_address)).copied().cloned()
            } else {
                None
            };
            let has_source = source_cell.is_some();
            let mut c = source_cell.unwrap_or_else(|| row.new_child("c").with("r", addr));
            if let Some(inline) = c.child_ns_mut("is", NS) {
                repair_phonetic_font_id(inline, original_font_count, &normal_font_id);
            }
            let original_text = || match c.attr("t") {
                Some("inlineStr") => c.child_ns("is", NS),
                Some("s") => c
                    .child_ns("v", NS)
                    .and_then(|v| v.text().parse::<usize>().ok())
                    .and_then(|index| shared_items.get(index).copied()),
                _ => None,
            };
            // Store inherited reading settings when the sheet default or owner changes.
            let moved_to_another_sheet = cell
                .source_sheet_part
                .as_deref()
                .is_some_and(|source| source != part.as_str());
            let rebuild_phonetics = cell.phonetic_edited
                || (cell.phonetic_text.is_some() && cell.original_style.is_none())
                || ((sheet.phonetic_defaults_edited || moved_to_another_sheet)
                    && cell.has_current_phonetic()
                    && original_text()
                        .is_some_and(|text| text.child_ns("phoneticPr", NS).is_none()));
            let source_text = if rebuild_phonetics && !cell.rich_text_edited {
                original_text()
                    .filter(|source| {
                        cell_string(source).0 == cell.input.strip_prefix('\'').unwrap_or(&cell.input)
                    })
                    .cloned()
            } else {
                None
            };
            if let Some(visible) = cell.phonetic_visibility {
                c.set("ph", if visible { "1" } else { "0" });
            } else if rebuild_phonetics
                || (cell.show_phonetic && !has_source)
                || ((moved_to_another_sheet || source_address != addr.as_str())
                    && cell.has_current_phonetic())
            {
                c.set("ph", if cell.show_phonetic { "1" } else { "0" });
            } else if !cell.show_phonetic && phonetic_flag(c.attr("ph")) == Some(true) {
                c.set("ph", "0");
            }
            c.set("r", addr);
            if sheet.spill_ranges.contains_key(addr) {
                if let Some(id) = dynamic_id {
                    c.set("cm", &id.to_string());
                }
            } else if !sheet.result_ranges.contains_key(addr)
                && c.attr("cm").and_then(|n| n.parse::<usize>().ok())
                    .is_some_and(|n| dynamic_ids.contains(&n))
            {
                c.remove_attribute("cm");
                if c.child_ns("f", NS).is_some_and(|f| f.attr("t") == Some("array")) {
                    c.remove_ns("f", NS);
                }
            }
            // Persist a live spill as an array with an explicit extent and cached
            // values so readers without dynamic arrays can display every result.
            let calculated = sheet.calculated_array_cells.contains(addr)
                && (sheet.spill_ranges.contains_key(addr) || cell.input.is_empty()
                    || cell.original_input.as_deref() == Some(cell.input.as_str()));
            if calculated {
                c.remove_ns("is", NS);
                let anchor = sheet.fixed_arrays.contains(addr) || sheet.spill_ranges.contains_key(addr);
                if !anchor {
                    c.remove_ns("f", NS);
                }
                if anchor
                    && let Some(&(a, b, z, d)) = sheet.spill_ranges.get(addr).or_else(|| sheet.result_ranges.get(addr))
                    && let Some(formula) = cell.input.strip_prefix('=')
                    && !c.child_ns("f", NS).is_some_and(|f|
                        f.attr("t") == Some("array") && f.text() == formula
                            && f.attr("ref").and_then(range) == Some((a, b, z, d)))
                {
                    formula_context.row = r as i32;
                    formula_context.column = col as i32;
                    let text = xlsx_formula_text(formula, &mut binding_parser, &formula_context);
                    let reference = format!("{}:{}", address(a, b), address(z, d));
                    if let Some(f) = c.child_ns_mut("f", NS).filter(|f| f.attr("t") == Some("array")) {
                        f.set("ref", &reference);
                        f.children = vec![Node::Text(text.into_owned())];
                    } else {
                        c.remove_ns("f", NS);
                        c.remove_ns("v", NS);
                        cell_child(&mut c, Element::value("f", &text)
                            .with("t", "array").with("ref", &reference));
                    }
                }
                formula_cache(&mut c, cell);
            }
            let keep_result = calculated || has_source
                && cell.original_input.as_deref() == Some(cell.input.as_str())
                && c.child_ns("f", NS).is_some()
                && (sheet.result_ranges.contains_key(addr)
                    || needs_saved_result(&cell.input)
                    || cell.input.strip_prefix('=').and_then(external_cell_operand).is_some());
            if has_source
                && !rebuild_phonetics
                && !cell.rich_text_edited
                && c.attr("s").unwrap_or("0") == cell.source_style.as_deref().unwrap_or("0")
                && cell.original_input.as_deref() == Some(&cell.input)
                && cell.original_style.as_ref() == Some(&cell.style)
            {
                if cell.input.starts_with('=')
                    && c.child_ns("f", NS)
                        .is_some_and(|f| matches!(f.attr("t"), None | Some("normal")))
                    && !keep_result
                {
                    formula_cache(&mut c, cell);
                }
                row.push(c);
                continue;
            }
            if !keep_result && c.child_ns("f", NS)
                .is_some_and(|f| matches!(f.attr("t"), Some("shared" | "array" | "dataTable")))
            {
                return Err(
                    "共有数式・配列数式の変更は未対応です。変更を戻して保存してください。".into(),
                );
            }
            let preserved_text_storage = if !rebuild_phonetics
                && !cell.rich_text_edited
                && (cell.phonetic_text.is_some() || !cell.rich_text_runs.is_empty())
                && cell.original_input.as_deref() == Some(cell.input.as_str())
            {
                match c.attr("t") {
                    Some("s") => c.child_ns("v", NS).cloned().map(|value| ("s", value)),
                    Some("inlineStr") => c
                        .child_ns("is", NS)
                        .cloned()
                        .map(|value| ("inlineStr", value)),
                    _ => None,
                }
            } else {
                None
            };
            if !keep_result {
                c.remove_ns("f", NS);
                c.remove_ns("v", NS);
                c.remove_ns("is", NS);
                c.attrs.retain(|(k, _)| k != "t");
            }
            if implicit_cell_style.as_ref() == Some(&cell.style)
                && matches!(cell.source_style.as_deref(), None | Some("0"))
            {
                if !styleless_source {
                    c.set("s", "0");
                }
            } else {
                // Inherited blanks can reuse an XF without reusing any source cell XML.
                let has_style_source = d.package.is_some() && cell.source_style.is_some();
                let key =
                    serde_json::to_string(&(&cell.style, &cell.source_style, has_style_source))
                        .map_err(|e| e.to_string())?;
                let si = if let Some(n) = style_cache.get(&key) {
                    *n
                } else {
                    let n = append_style(&mut styles, cell, has_style_source)?;
                    style_cache.insert(key, n);
                    n
                };
                c.set("s", &si.to_string());
            }
            if keep_result {
                row.push(c);
                continue;
            }
            if let Some((kind, value)) = preserved_text_storage {
                c.set("t", kind);
                cell_child(&mut c, value);
            } else if cell.input.starts_with('=') {
                formula_context.row = r as i32;
                formula_context.column = col as i32;
                cell_child(
                    &mut c,
                    Element::value(
                        "f",
                        &xlsx_formula_text(&cell.input[1..], &mut binding_parser, &formula_context),
                    ),
                );
                formula_cache(&mut c, cell);
            } else if cell.input.is_empty() {
                // A formatted blank needs only its style, not an empty inline string.
            } else if let Some(value) = cell.literal_number() {
                cell_child(&mut c, Element::value("v", value));
            } else if cell.input.eq_ignore_ascii_case("TRUE")
                || cell.input.eq_ignore_ascii_case("FALSE")
            {
                c.set("t", "b");
                cell_child(
                    &mut c,
                    Element::value(
                        "v",
                        if cell.input.eq_ignore_ascii_case("TRUE") {
                            "1"
                        } else {
                            "0"
                        },
                    ),
                );
            } else if cell.value_type == 16 && !cell.input.starts_with('\'') {
                c.set("t", "e");
                cell_child(&mut c, Element::value("v", &cell.value));
            } else {
                c.set("t", "inlineStr");
                let mut is = Element::new("is");
                let text = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
                let source_properties = source_text
                    .as_ref()
                    .and_then(|source| source.child_ns("phoneticPr", NS).cloned());
                if let Some(source) = source_text {
                    is.children = source.children.into_iter().filter(|node| {
                        !matches!(node, Node::Element(element) if matches!(element.local(), "rPh" | "phoneticPr"))
                    }).collect();
                } else if let Some(runs) = cell.current_rich_text(text) {
                    write_cell_text_runs(&mut is, text, runs)?;
                } else {
                    is.push(
                        Element::value("t", &encode_xstring(text)).with("xml:space", "preserve"),
                    );
                }
                if cell.original_input.as_deref() == Some(cell.input.as_str())
                    && let Some(reading) = &cell.phonetic_text
                {
                    let runs = cell.phonetic_runs_for(text, reading);
                    let mut push_run = |start: usize, end: usize, text: &str| {
                        let mut run = Element::new("rPh")
                            .with("sb", &start.to_string())
                            .with("eb", &end.to_string());
                        run.push(
                            Element::value("t", &encode_xstring(text))
                                .with("xml:space", "preserve"),
                        );
                        is.push(run);
                    };
                    if runs.is_empty() {
                        push_run(0, text.encode_utf16().count(), reading);
                    }
                    for run in runs {
                        push_run(run.start, run.end, &run.text);
                    }
                    if let Some(mut properties) = source_properties {
                        if let Some(kind) = cell.phonetic_type
                            && (kind != PhoneticType::FullWidthKatakana
                                || properties.attr("type").is_some())
                        {
                            properties.set("type", kind.xml());
                        }
                        let source_font = properties
                            .attr("fontId")
                            .and_then(|value| value.trim().parse().ok())
                            .and_then(|id| style_item(&styles, "fonts", id));
                        if source_font.is_none() {
                            let id = append_phonetic_font(&mut styles, cell);
                            properties.set("fontId", &id.to_string());
                        } else if let (Some(style), Some(mut font)) =
                            (&cell.phonetic_font, source_font)
                        {
                            let original_size = cell_font_size(&font).unwrap_or(11.) as f32;
                            let name_changed =
                                default_colors.font_family(&font).unwrap_or("sans-serif")
                                    != style.font;
                            let original_color = font.child_ns("color", NS).map_or_else(
                                || Style::default().color,
                                |color| default_colors.resolve(color, [0; 3]),
                            );
                            let charset = super::xls_fonts::font_charset(
                                style.text_language.as_deref(),
                                style.font_charset,
                            );
                            let charset_changed = cell_font_charset(&font) != charset;
                            let mut decorations_changed = false;
                            for (tag, enabled) in [
                                ("b", style.bold),
                                ("i", style.italic),
                                ("strike", style.strike),
                            ] {
                                let original = cell_font_flag(&font, tag);
                                if original != enabled {
                                    font.remove_ns(tag, NS);
                                    if enabled {
                                        font.push(font.new_child(tag));
                                    }
                                    decorations_changed = true;
                                }
                            }
                            let original_underline = font
                                .child_ns("u", NS)
                                .map_or("none", |element| element.attr("val").unwrap_or("single"));
                            if original_underline != style.underline {
                                font.remove_ns("u", NS);
                                if style.underline != "none" {
                                    font.push(font.new_child("u").with("val", &style.underline));
                                }
                                decorations_changed = true;
                            }
                            if decorations_changed
                                || original_size != style.size
                                || name_changed
                                || charset_changed
                                || original_color != style.color
                            {
                                if name_changed {
                                    font.remove_ns("name", NS);
                                    font.remove_ns("scheme", NS);
                                    font.push(font.new_child("name").with("val", &style.font));
                                }
                                if original_size != style.size {
                                    font.remove_ns("sz", NS);
                                    font.push(
                                        font.new_child("sz").with("val", &style.size.to_string()),
                                    );
                                }
                                if original_color != style.color {
                                    font.remove_ns("color", NS);
                                    font.push(
                                        rgb_element("color", style.color).clone_in_vocabulary(&font),
                                    );
                                }
                                if charset_changed {
                                    font.remove_ns("charset", NS);
                                    if let Some(charset) = charset {
                                        font.push(
                                            font.new_child("charset")
                                                .with("val", &charset.to_string()),
                                        );
                                    }
                                }
                                let id = append_item(&mut styles, "fonts", font);
                                properties.set("fontId", &id.to_string());
                            }
                        }
                        if let Some(alignment) = cell.phonetic_alignment
                            && (alignment != PhoneticAlignment::Left
                                || properties.attr("alignment").is_some())
                        {
                            properties.set("alignment", alignment.xml());
                        }
                        is.push(properties);
                    } else if rebuild_source.is_none()
                        || cell.phonetic_font.is_some()
                        || cell.phonetic_alignment.is_some()
                        || cell.phonetic_type.is_some()
                    {
                        let font_id = append_phonetic_font(&mut styles, cell);
                        let alignment = cell.phonetic_alignment.unwrap_or(PhoneticAlignment::Center);
                        let kind = cell.phonetic_type.unwrap_or(PhoneticType::NoConversion);
                        let properties = Element::new("phoneticPr")
                            .with("fontId", &font_id.to_string())
                            .with("alignment", alignment.xml())
                            .with("type", kind.xml());
                        is.push(properties);
                    }
                }
                cell_child(&mut c, is);
            }
            row.push(c);
        }
        for r in sheet
            .hidden_rows
            .iter()
            .chain(sheet.row_styles.keys())
            .chain(sheet.heights.keys())
            .chain(sheet.row_outline_levels.keys())
            .chain(&sheet.collapsed_rows)
        {
            rows.entry(*r)
                .or_insert_with(|| Element::new("row").with("r", &r.to_string()));
        }
        let mut data = old_data.unwrap_or_else(|| root.new_child("sheetData"));
        data.remove_ns("row", NS);
        let had_default_hidden_rows = matches!(
            root.child_ns("sheetFormatPr", NS)
                .and_then(|format| format.attr("zeroHeight"))
                .map(str::trim),
            Some("1" | "true")
        );
        for (r, mut row) in rows {
            if let Some(level) = sheet.row_outline_levels.get(&r) {
                row.set("outlineLevel", &level.to_string());
            }
            if sheet.collapsed_rows.contains(&r) {
                row.set("collapsed", "1");
            } else if matches!(row.attr("collapsed").map(str::trim), Some("1" | "true")) {
                row.remove_attribute("collapsed");
            }
            if let Some(style) = sheet.row_styles.get(&r) {
                let id = default_style_id(
                    &mut styles,
                    style,
                    row.attr("s"),
                    &default_colors,
                    &mut default_style_cache,
                )?;
                row.set("s", &id.to_string());
                row.set("customFormat", "1");
            } else {
                row.attrs.retain(|(k, _)| k != "s" && k != "customFormat");
            }
            row.children.sort_by_key(|e| {
                if let Node::Element(c) = e {
                    c.attr("r")
                        .and_then(parse_address)
                        .map(|(_, c)| c)
                        .unwrap_or(0)
                } else {
                    0
                }
            });
            if let Some(h) = sheet.heights.get(&r) {
                // The reader records an effective height for visible exceptions so
                // they participate in geometry even when the source omits ht.
                let inherited_height = had_default_hidden_rows
                    && sheet.default_rows_hidden
                    && sheet.source_rows.contains_key(&r)
                    && row.attr("ht").is_none()
                    && !matches!(row.attr("hidden").map(str::trim), Some("1" | "true"))
                    && !sheet.row_hidden(r)
                    && *h == sheet.default_row_height;
                if !inherited_height {
                    let changed_height = row_height_points(&row) != Some(*h);
                    let manual = sheet.automatic_row_heights.get(&r) != Some(h);
                    if changed_height {
                        row.set("ht", &h.to_string());
                    }
                    if changed_height
                        || manual
                            != matches!(row.attr("customHeight").map(str::trim), Some("1" | "true"))
                    {
                        row.set("customHeight", if manual { "1" } else { "0" });
                    }
                }
            } else {
                row.attrs.retain(|(k, _)| k != "ht" && k != "customHeight");
            }
            row.set("hidden", if sheet.row_hidden(r) { "1" } else { "0" });
            data.push(row)
        }
        replace_ordered(&mut root, data);
        let (er, ec) = sheet.extent();
        let mut defaults = root
            .child_ns("sheetFormatPr", NS)
            .cloned()
            .unwrap_or_else(|| Element::new("sheetFormatPr"));
        let source_height = default_row_points(&defaults, had_default_hidden_rows);
        if source_height != Some(sheet.default_row_height) {
            defaults.set("defaultRowHeight", &sheet.default_row_height.to_string());
            if sheet.default_row_height_custom.is_none()
                && (source_height.is_some()
                    || (sheet.default_row_height != 15.
                        && sheet.default_row_height != crate::model::default_row_height()))
            {
                defaults.set("customHeight", "1");
            }
        }
        if let Some(custom) = sheet.default_row_height_custom {
            let current = defaults.attr("customHeight");
            let value = if custom { "1" } else { "0" };
            if !same_print_boolean(current.unwrap_or("0"), value) {
                defaults.set("customHeight", value);
            }
        }
        if sheet.rows_hidden_by_default() {
            defaults.set("zeroHeight", "1");
        } else {
            defaults.attrs.retain(|(key, _)| key != "zeroHeight");
        }
        if default_column_points(Some(&defaults), digit_width) != sheet.default_column_width {
            let width = if sheet.default_column_width == 0. {
                0.
            } else {
                (f64::from(sheet.default_column_width) / 0.75 - 5.) / digit_width
            };
            defaults.set("defaultColWidth", &width.to_string());
        }
        for (name, levels) in [
            ("outlineLevelRow", &sheet.row_outline_levels),
            ("outlineLevelCol", &sheet.column_outline_levels),
        ] {
            let max = levels.values().copied().max().unwrap_or(0).min(7);
            if max > 0 || defaults.attr(name).is_some() {
                defaults.set(name, &max.to_string());
            }
        }
        replace_ordered(&mut root, defaults);
        replace_ordered(
            &mut root,
            Element::new("dimension").with("ref", &format!("A1:{}", address(er, ec))),
        );
        if root.child_ns("sheetPr", NS).is_none() {
            let properties = root.new_child("sheetPr");
            replace_ordered(&mut root, properties);
        }
        if let Some(pr) = root.child_ns_mut("sheetPr", NS) {
            let outline_flags = [
                ("summaryBelow", sheet.outline_summary_below, true),
                ("summaryRight", sheet.outline_summary_right, true),
                ("applyStyles", sheet.outline_apply_styles, false),
            ];
            if pr.child_ns("outlinePr", NS).is_none()
                && outline_flags
                    .iter()
                    .any(|&(_, value, default)| value != default)
            {
                let outline = pr.new_child("outlinePr");
                let position = pr
                    .children
                    .iter()
                    .position(|node| matches!(node, Node::Element(e) if is_sheet_element(e, "pageSetUpPr")))
                    .unwrap_or(pr.children.len());
                pr.children.insert(position, Node::Element(outline));
            }
            if let Some(outline) = pr.child_ns_mut("outlinePr", NS) {
                for (name, value, default) in outline_flags {
                    let encoded = if value { "1" } else { "0" };
                    let original = outline
                        .attr(name)
                        .unwrap_or(if default { "1" } else { "0" });
                    if !same_print_boolean(original.trim(), encoded) {
                        outline.set(name, encoded);
                    }
                }
            }
            let fit = if sheet.print.fit_width { "1" } else { "0" };
            if pr.child_ns("pageSetUpPr", NS).is_none() {
                pr.push(pr.new_child("pageSetUpPr").with("fitToPage", fit));
            }
            let setup = pr.child_ns_mut("pageSetUpPr", NS).unwrap();
            let auto = if sheet.show_auto_page_breaks {
                "1"
            } else {
                "0"
            };
            for (name, default, value) in [("fitToPage", "0", fit), ("autoPageBreaks", "1", auto)] {
                if !same_print_boolean(setup.attr(name).unwrap_or(default), value) {
                    setup.set(name, value);
                }
            }
        }

        let mut column_ids = sheet
            .widths
            .keys()
            .chain(sheet.hidden_columns.iter())
            .chain(sheet.column_styles.keys())
            .chain(sheet.column_outline_levels.keys())
            .chain(sheet.collapsed_columns.iter())
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let source_columns: Vec<_> = root
            .elements()
            .filter(|e| is_sheet_element(e, "cols"))
            .flat_map(Element::elements)
            .filter(|e| is_sheet_element(e, "col"))
            .filter_map(|col| {
                let first = col.attr("min")?.trim().parse::<u32>().ok()?;
                let last = col.attr("max")?.trim().parse::<u32>().ok()?;
                Some((first.max(1)..=last.min(16_384), col))
            })
            .collect();
        for (range, col) in &source_columns {
            if col.attr("width").is_none()
                && col.attrs.iter().any(|(name, _)| {
                    !matches!(
                        name.as_str(),
                        "min" | "max" | "style" | "hidden" | "customWidth"
                    )
                })
            {
                column_ids.extend(range.clone());
            }
        }
        if !column_ids.is_empty() {
            let mut cols = Element::new("cols");
            for c in &column_ids {
                let width = sheet.widths.get(c).copied();
                let mut sources = source_columns
                    .iter()
                    .filter_map(|(range, col)| range.contains(c).then_some(*col));
                let mut col = sources
                    .next()
                    .cloned()
                    .unwrap_or_else(|| Element::new("col"));
                // The reader applies later explicit attributes without
                // discarding attributes supplied by an earlier range.
                for source in sources {
                    for (name, value) in &source.attrs {
                        col.set(name, value);
                    }
                }
                col.set("min", &c.to_string());
                col.set("max", &c.to_string());
                if let Some(level) = sheet.column_outline_levels.get(c) {
                    col.set("outlineLevel", &level.to_string());
                }
                if sheet.collapsed_columns.contains(c) {
                    col.set("collapsed", "1");
                } else if matches!(col.attr("collapsed").map(str::trim), Some("1" | "true")) {
                    col.remove_attribute("collapsed");
                }
                if let Some(w) = width {
                    let best_fit = sheet.automatic_column_widths.get(c) == Some(&w);
                    let changed_width =
                        stored_column_points(col.attr("width"), digit_width) != Some(w);
                    let changed_fit = best_fit
                        != matches!(col.attr("bestFit").map(str::trim), Some("1" | "true"));
                    if changed_width {
                        col.set(
                            "width",
                            &(f64::from(w) / (digit_width * 0.75)).max(0.).to_string(),
                        );
                    }
                    if changed_width || changed_fit {
                        col.set("customWidth", "1");
                        if best_fit {
                            col.set("bestFit", "1");
                        } else {
                            col.remove_attribute("bestFit");
                        }
                    }
                } else {
                    col.remove_attribute("width");
                    col.remove_attribute("customWidth");
                }
                if let Some(style) = sheet.column_styles.get(c) {
                    let id = default_style_id(
                        &mut styles,
                        style,
                        col.attr("style"),
                        &default_colors,
                        &mut default_style_cache,
                    )?;
                    col.set("style", &id.to_string());
                } else {
                    col.attrs.retain(|(k, _)| k != "style");
                }
                col.set(
                    "hidden",
                    if sheet.hidden_columns.contains(c) {
                        "1"
                    } else {
                        "0"
                    },
                );
                cols.push(col)
            }
            replace_ordered(&mut root, cols)
        } else {
            root.remove_ns("cols", NS);
        }
        if !sheet.merges.is_empty() {
            let mut m = root
                .child_ns("mergeCells", NS)
                .cloned()
                .unwrap_or_else(|| root.new_child("mergeCells"));
            m.remove_ns("mergeCell", NS);
            m.set("count", &sheet.merges.len().to_string());
            for r in &sheet.merges {
                m.push(m.new_child("mergeCell").with("ref", r));
            }
            replace_ordered(&mut root, m)
        } else {
            root.remove_ns("mergeCells", NS)
        }
        let margins = sheet.print.page_margins();
        let mut page_margins = root
            .child_ns("pageMargins", NS)
            .cloned()
            .unwrap_or_else(|| root.new_child("pageMargins"));
        for (name, points) in [
            ("left", margins.left),
            ("right", margins.right),
            ("top", margins.top),
            ("bottom", margins.bottom),
            ("header", margins.header),
            ("footer", margins.footer),
        ] {
            set_margin_points(&mut page_margins, name, points)?;
        }
        replace_ordered(&mut root, page_margins);
        let existing_setup = root.child_ns("pageSetup", NS);
        let mut setup = existing_setup
            .cloned()
            .unwrap_or_else(|| root.new_child("pageSetup"));
        let mut replaced_printer_ids = BTreeSet::new();
        save_printer_feed(
            &mut p,
            &part,
            &mut setup,
            &sheet.print,
            existing_setup.is_none()
                && sheet.print.automatic_paper
                && sheet.legacy_printer_paper.is_some(),
            &mut replaced_printer_ids,
        )?;
        let orientation = if sheet.print.landscape {
            "landscape"
        } else {
            "portrait"
        };
        let original_orientation = setup.attr("orientation").map(str::trim);
        let keep_default_orientation = existing_setup.is_some()
            && matches!(original_orientation, None | Some("default"))
            && default_print_landscape(&setup, printer_mode(&p, &part, &setup).as_ref())
                == sheet.print.landscape;
        if original_orientation != Some(orientation) && !keep_default_orientation {
            setup.set("orientation", orientation);
        }
        let mut paper_code =
            crate::paper::code(&sheet.print.paper).ok_or("用紙サイズを認識できません")?;
        if paper_code == 0
            && sheet.print.custom_paper.is_none()
            && printer_mode(&p, &part, &setup)
                .and_then(|mode| mode.dimensions())
                .is_some()
        {
            paper_code = standard_printer_stock(&p, &part, &setup);
        }
        let source_paper = setup
            .attr("paperSize")
            .and_then(|value| value.trim().parse().ok());
        let source_dimensions = custom_paper(&setup);
        let dimensions = sheet.print.custom_paper;
        let linked_dimensions = printer_mode(&p, &part, &setup).and_then(|mode| mode.dimensions());
        let automatic_dimensions =
            sheet.print.automatic_paper && dimensions.is_some() && linked_dimensions == dimensions;
        let keep_linked_dimensions = source_dimensions.is_none()
            && dimensions.is_some()
            && source_paper.is_some_and(|code| code != 0)
            && crate::paper::dimensions(&sheet.print.paper).is_none()
            && linked_dimensions == dimensions
            && source_paper == Some(paper_code);
        let default_stock = standard_printer_stock(&p, &part, &setup);
        let write_automatic_paper = sheet.print.automatic_paper
            && (automatic_dimensions
                || (dimensions.is_none()
                    && linked_dimensions.is_none()
                    && paper_code == default_stock));
        let saved_paper = if write_automatic_paper { 0 } else { paper_code };
        let keep_schema_stock =
            setup.attr("paperSize").is_none() && saved_paper == 1 && !uses_printer_defaults(&setup);
        let keep_implicit_printer_stock = existing_setup.is_some()
            && setup.attr("paperSize").is_none()
            && write_automatic_paper
            && uses_printer_defaults(&setup)
            && (automatic_dimensions
                || (linked_dimensions.is_none() && paper_code == default_stock));
        let keep_paper = source_paper == Some(saved_paper)
            || (keep_linked_dimensions && !write_automatic_paper)
            || keep_schema_stock
            || keep_implicit_printer_stock;
        if !keep_paper {
            setup.set("paperSize", &saved_paper.to_string());
        }
        for (name, enabled) in [
            ("blackAndWhite", sheet.print.black_and_white),
            ("draft", sheet.print.draft),
            (
                "useFirstPageNumber",
                sheet.print.first_page_number.is_some(),
            ),
        ] {
            let current = match setup.attr(name).map(str::trim) {
                Some("true" | "1") => Some(true),
                Some("false" | "0") => Some(false),
                _ => None,
            };
            if current != Some(enabled) {
                setup.set(name, if enabled { "1" } else { "0" });
            }
        }
        if dimensions.is_some_and(|size| !crate::paper::valid(size)) {
            return Err("独自用紙の寸法が不正です".into());
        }
        let saved_dimensions = if automatic_dimensions {
            None
        } else {
            dimensions
        };
        if source_dimensions != saved_dimensions && !keep_linked_dimensions {
            write_custom_paper(&mut setup, saved_dimensions)?;
        }
        let scale = sheet.print.scale_percent()?;
        let source_scale = match setup.attr("scale") {
            Some(value) => value.trim().parse().ok(),
            None if existing_setup.is_some() => Some(100),
            None => None,
        };
        if source_scale != Some(scale) {
            setup.set("scale", &scale.to_string());
        }
        let device = printer_mode(&p, &part, &setup);
        let (printer_copies, printer_dpi) = page_setup_defaults(&setup, device.as_ref());
        let uses_printer_defaults = uses_printer_defaults(&setup);
        let copies_changed = match setup.attr("copies") {
            Some(value) => value.trim().parse() != Ok(sheet.print.copies),
            None => printer_copies != sheet.print.copies,
        };
        if copies_changed {
            setup.set("copies", &sheet.print.copies.to_string());
        }
        let dpi_attributes = ["horizontalDpi", "verticalDpi"];
        // An explicit zero already overrides any linked printer resolution.
        let explicit_default = dpi_attributes.map(|name| {
            setup
                .attr(name)
                .is_some_and(|raw| raw.trim().parse::<u32>() == Ok(0))
        });
        clear_linked_printer_dpi(
            &mut p,
            &part,
            &mut setup,
            std::array::from_fn(|axis| {
                uses_printer_defaults
                    && sheet.print.print_dpi[axis].is_none()
                    && printer_dpi[axis].is_some()
                    && !explicit_default[axis]
            }),
            &mut replaced_printer_ids,
        )?;
        for (axis, (name, resolution)) in dpi_attributes
            .into_iter()
            .zip(sheet.print.print_dpi)
            .enumerate()
        {
            match resolution {
                Some(dpi) if dpi > 0 => {
                    let current = match setup.attr(name) {
                        Some(value) => value.trim().parse().ok(),
                        None => printer_dpi[axis],
                    };
                    if current != Some(dpi) {
                        setup.set(name, &dpi.to_string());
                    }
                }
                None if !uses_printer_defaults => setup.set(name, "0"),
                None if !explicit_default[axis] => setup.remove_attribute(name),
                None => {}
                _ => return Err("印刷解像度には正の値を指定してください".into()),
            }
        }
        let fit = sheet.print.fit_pages.unwrap_or([1, 0]);
        let notes = match sheet.print.print_notes {
            PrintNotes::None => "none",
            PrintNotes::AsDisplayed => "asDisplayed",
            PrintNotes::AtEnd => "atEnd",
        };
        if setup.attr("cellComments").map(str::trim) != Some(notes) {
            if sheet.print.print_notes == PrintNotes::None {
                setup.remove_attribute("cellComments");
            } else {
                setup.set("cellComments", notes);
            }
        }
        for (name, pages) in ["fitToWidth", "fitToHeight"].into_iter().zip(fit) {
            let source_pages = match setup.attr(name) {
                Some(value) => value.trim().parse().ok(),
                None if existing_setup.is_some() => Some(1),
                None => None,
            };
            if source_pages != Some(pages) {
                setup.set(name, &pages.to_string());
            }
        }
        let errors = sheet.print.errors.xml();
        if setup.attr("errors").map(str::trim) != Some(errors) {
            setup.set("errors", errors);
        }
        let keep_implicit_first_page = existing_setup.is_some_and(|source| {
            source.attr("firstPageNumber").is_none()
                && matches!(
                    source.attr("useFirstPageNumber").map(str::trim),
                    Some("1" | "true")
                )
        }) && sheet.print.first_page_number == Some(1);
        if let Some(number) = sheet.print.first_page_number
            && !keep_implicit_first_page
            && setup
                .attr("firstPageNumber")
                .and_then(|value| value.trim().parse().ok())
                != Some(number as u32)
        {
            setup.set("firstPageNumber", &(number as u32).to_string());
        }
        let order = if sheet.print.over_then_down {
            "overThenDown"
        } else {
            "downThenOver"
        };
        if setup.attr("pageOrder").map(str::trim) != Some(order) {
            setup.set("pageOrder", order);
        }
        replace_ordered(&mut root, setup);
        prune_replaced_printers(&mut p, &part, &root, &replaced_printer_ids)?;
        let existing_options = root.child_ns("printOptions", NS);
        let mut options = existing_options
            .cloned()
            .unwrap_or_else(|| root.new_child("printOptions"));
        if existing_options.is_none() || print_grid(&options) != sheet.print.grid {
            options.set("gridLines", if sheet.print.grid { "1" } else { "0" });
            options.set("gridLinesSet", "1");
        }
        for (name, enabled) in [
            ("headings", sheet.print.headings),
            ("horizontalCentered", sheet.print.center_horizontal),
            ("verticalCentered", sheet.print.center_vertical),
        ] {
            if existing_options.is_none()
                || matches!(options.attr(name).map(str::trim), Some("1" | "true")) != enabled
            {
                options.set(name, if enabled { "1" } else { "0" });
            }
        }
        replace_ordered(&mut root, options);
        restore_page_break_xml(&mut root, sheet)?;
        patch_page_breaks(
            &mut root,
            "rowBreaks",
            &sheet.print.row_breaks,
            &sheet.print.partial_row_breaks,
            16_384,
        );

        patch_header_footer(&mut root, &sheet.print);
        patch_page_breaks(
            &mut root,
            "colBreaks",
            &sheet.print.column_breaks,
            &sheet.print.partial_column_breaks,
            1_048_576,
        );
        let names = rebuild_source
            .and_then(|source| super::charts::ChartPartNames::read(source, &part, &sheet.charts));
        super::charts::write_with_part_names(
            &mut p,
            &mut root,
            (sheet, sheets),
            &part,
            index,
            names.as_ref(),
            &d.xls_header_picture_groups,
        )?;
        super::xlsx_header_images::write(&mut p, &part, &mut root, sheet)?;
        write_legacy_notes(&mut p, &mut root, sheet, &part)?;
        super::xls_links::export(&mut p, &mut root, sheet, &part)?;
        if !sheet.xls_validation.is_empty() && d.package.is_none() {
            let rules = super::xls_validation::rules_named(sheet, &root, &d.xls_defined_names)?;
            replace_ordered(&mut root, rules);
        }
        super::conditional::write(&mut root, &mut styles, sheet, d.package.is_some())?;
        super::conditional::restore_extended(&mut root, sheet)?;
        if (sheet.phonetic_defaults_edited || root.child_ns("phoneticPr", NS).is_none())
            && let Some(defaults) = &sheet.phonetic_defaults
        {
            let font = defaults.font.as_ref().map_or_else(
                || normal_font_id.clone(),
                |style| append_phonetic_font_style(&mut styles, style).to_string(),
            );
            let kind = super::xls_strings::phonetic_type_from_flags(defaults.flags);
            let alignment = super::xls_strings::phonetic_alignment_from_flags(defaults.flags);
            let properties = root
                .child_ns("phoneticPr", NS)
                .cloned()
                .unwrap_or_else(|| root.new_child("phoneticPr"))
                .with("fontId", &font)
                .with("type", kind.xml())
                .with("alignment", alignment.xml());
            replace_ordered(&mut root, properties);
        }
        super::outline_hidden::write_xlsx(&mut root, NS, sheet)?;
        p.put(&part, &root);
        add_type(
            &mut p,
            &format!("/{part}"),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
        )?;
    }
    let position = book
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(e) if e.namespace_uri() == Some(NS)
            && matches!(e.local(), "sheets" | "functionGroups" | "externalReferences"
                | "definedNames" | "calcPr" | "oleSize" | "customWorkbookViews"
                | "pivotCaches" | "extLst"))
        })
        .unwrap_or(book.children.len());
    if let Some(container) = book.child_ns_mut("sheets", NS) {
        let mut updated = sheet_nodes.into_iter();
        container.children.retain_mut(|node| {
            if matches!(node, Node::Element(e) if is_sheet_element(e, "sheet")) {
                let Some(sheet) = updated.next() else {
                    return false;
                };
                *node = Node::Element(sheet);
            }
            true
        });
        container.children.extend(updated.map(Node::Element));
    } else {
        let mut container = book.new_child("sheets");
        container
            .children
            .extend(sheet_nodes.into_iter().map(Node::Element));
        book.children.insert(position, Node::Element(container));
    }
    if (sheets.iter().any(has_custom_view) || active_sheet.is_some() || first_sheet.is_some())
        && book.child_ns("bookViews", NS).is_none()
    {
        let mut views = book.new_child("bookViews");
        views.push(book.new_child("workbookView"));
        book.children.insert(position, Node::Element(views));
    }
    if let Some(index) = active_sheet
        && let Some(views) = book.child_ns_mut("bookViews", NS)
    {
        if !views
            .elements()
            .any(|view| is_sheet_element(view, "workbookView"))
        {
            let view = views.new_child("workbookView");
            views.children.insert(0, Node::Element(view));
        }
        if let Some(view) = views
            .elements_mut()
            .filter(|view| is_sheet_element(view, "workbookView"))
            .nth(view_id)
        {
            view.set("activeTab", &index.to_string());
        }
    }
    if let Some(index) = first_sheet
        && let Some(view) = book.child_ns_mut("bookViews", NS).and_then(|views| {
            views
                .elements_mut()
                .filter(|view| is_sheet_element(view, "workbookView"))
                .nth(view_id)
        })
    {
        view.set("firstSheet", &index.to_string());
    }
    let mut names = book
        .child_ns("definedNames", NS)
        .cloned()
        .or_else(|| print_definitions.cloned())
        .unwrap_or_else(|| book.new_child("definedNames"));
    if d.package.is_none() && print_definitions.is_none() {
        for definition in &d.xls_defined_names {
            let formula = definition
                .formula
                .as_deref()
                .ok_or("未対応の XLS 名前定義を保持するため、XLSX への保存を中止しました")?;
            let mut name = names
                .value_child("definedName", formula)
                .with("name", &definition.name);
            if let Some(scope) = definition.scope {
                name.set("localSheetId", &scope.to_string());
            }
            if definition.hidden {
                name.set("hidden", "1");
            }
            names.push(name);
        }
    }
    let mut print_names = PrintNames::new();
    for (i, sheet) in sheets.iter().enumerate() {
        if sheet.print.unsupported_legacy_print_range.is_some() {
            return Err(
                "未対応のXLS印刷範囲があります。印刷範囲を指定し直してから保存してください".into(),
            );
        }
        // A deleted standalone reference must survive ordinary saves.
        if sheet.print.range == "#REF!"
            || !resolve_print_regions_in_book(
                print_definitions.or(Some(&names)),
                i,
                sheet,
                sheets,
                &sheet.print.range,
                PrintRangeUse::Validate,
            )?
            .areas
            .is_empty()
        {
            let quoted = sheet.name.replace('\'', "''");
            let formula = sheet.print.range.trim();
            let value = defined_areas(formula.strip_prefix('=').unwrap_or(formula))
                .into_iter()
                .map(|atom| {
                    if let Some(((row, col), _)) = spill_anchor(atom, &sheet.name) {
                        return spill_formula(&sheet.name, row, col);
                    }
                    let reference = local_print_reference(atom, &sheet.name).unwrap_or(atom);
                    if let Ok(parsed) = sheet_print_areas(reference, sheet)
                        && let [area] = parsed.as_slice()
                    {
                        format!("'{quoted}'!{}", area.reference(true))
                    } else {
                        atom.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join(",");
            print_names.entry((false, i)).or_default().push_back(value);
        }
    }
    for (i, sheet) in sheets.iter().enumerate() {
        if !sheet.print.unsupported_print_titles.is_empty() {
            for value in &sheet.print.unsupported_print_titles {
                print_names.entry((true, i)).or_default().push_back(value.clone());
            }
            continue;
        }
        // A value-dependent expression may be temporarily invalid. Keep it so
        // that fixing the referenced cells restores the print titles.
        if let Some(formula) = &sheet.print.print_title_formula {
            print_names.entry((true, i)).or_default().push_back(formula.clone());
            continue;
        }
        let mut titles = vec![];
        let quoted = sheet.name.replace('\'', "''");
        for (a, b) in print_title_ranges(&sheet.print.repeat_rows, false)
            .ok_or("繰り返し行の設定が不正です")?
        {
            titles.push(format!("'{quoted}'!${a}:${b}"));
        }
        for (a, b) in print_title_ranges(&sheet.print.repeat_columns, true)
            .ok_or("繰り返し列の設定が不正です")?
        {
            let a = address(1, a).trim_end_matches('1').to_string();
            let b = address(1, b).trim_end_matches('1').to_string();
            titles.push(format!("'{quoted}'!${a}:${b}"));
        }
        if !titles.is_empty() {
            let value = titles.join(",");
            print_names.entry((true, i)).or_default().push_back(value);
        }
    }
    update_print_names(&mut names, print_names, sheets.len());
    if book.child("calcPr").is_none() {
        let pos = book.children.iter().position(|node| {
            matches!(node, Node::Element(e) if matches!(e.local(),
                "oleSize" | "customWorkbookViews" | "pivotCaches" | "smartTagPr" |
                "smartTagTypes" | "webPublishing" | "fileRecoveryPr" | "webPublishObjects" | "extLst"))
        }).unwrap_or(book.children.len());
        let calc = book.new_child("calcPr");
        book.children.insert(pos, Node::Element(calc));
    }
    let calc = book.child_mut("calcPr").unwrap();
    calc.set("fullCalcOnLoad", "1");
    if d.r1c1_headings {
        calc.set("refMode", "R1C1");
    } else if calc.attr("refMode") == Some("R1C1") {
        calc.set("refMode", "A1");
    }
    book.remove_ns("definedNames", NS);
    if names.elements().next().is_some() {
        let pos = book
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e)if e.local()=="calcPr"))
            .unwrap_or(book.children.len());
        book.children.insert(pos, Node::Element(names));
    }

    // A workbook can use implicit default formatting without a styles part.
    // Keep that representation for comparison only if regeneration produced
    // exactly the implicit default stylesheet.
    let implicit_styles = styleless_source
        && d.indexed_colors.is_empty()
        && super::xml::same_markup(&styles.bytes(), &default_workbook_styles(None).bytes());
    if !implicit_styles
        && relationships
            .elements()
            .all(|e| !e.attr("Type").is_some_and(|s| s.ends_with("/styles")))
    {
        relationships.push(
            Element::new("Relationship")
                .with("Id", "wxeleStyles")
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
                )
                .with("Target", "styles.xml"),
        );
    }
    p.parts.remove("xl/calcChain.xml");
    relationships.children.retain(|n|!matches!(n,Node::Element(e)if e.attr("Type").is_some_and(|s|s.ends_with("/calcChain"))));
    if let Ok(mut types) = p.get("[Content_Types].xml") {
        types.children.retain(
            |n| !matches!(n,Node::Element(e)if e.attr("PartName")==Some("/xl/calcChain.xml")),
        );
        p.put("[Content_Types].xml", &types);
    }
    p.put("xl/_rels/workbook.xml.rels", &relationships);
    if sheets.iter().any(|s| !s.visibility.visible()) {
        let visible = sheets
            .iter()
            .map(|s| s.visibility.visible())
            .collect::<Vec<_>>();
        let ids = workbook_sheets(&book)
            .map(|e| e.attr("r:id").unwrap().to_owned())
            .collect::<Vec<_>>();
        crate::sheet_visibility::reconcile_views(&mut p, &mut book, &visible, &ids)?;
    }
    p.put("xl/workbook.xml", &book);
    if !d.indexed_colors.is_empty() {
        if styles.child("colors").is_none() {
            let index = styles
                .children
                .iter()
                .position(|n| matches!(n,Node::Element(e) if e.local()=="extLst"))
                .unwrap_or(styles.children.len());
            styles
                .children
                .insert(index, Node::Element(Element::new("colors")));
        }
        let colors = styles.child_mut("colors").unwrap();
        let existing = colors.child("indexedColors").map(|e| {
            e.elements()
                .map(|e| e.attr("rgb").and_then(super::colors::rgb).unwrap_or([0; 3]))
                .collect::<Vec<_>>()
        });
        if existing.as_ref() != Some(&d.indexed_colors) {
            colors.remove("indexedColors");
            let mut indexed = Element::new("indexedColors");
            for [r, g, b] in &d.indexed_colors {
                indexed.push(
                    Element::new("rgbColor").with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}")),
                );
            }
            colors.children.insert(0, Node::Element(indexed));
        }
    }
    if !implicit_styles {
        p.put(&style_path, &styles);
        add_type(
            &mut p,
            &format!("/{style_path}"),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
        )?;
    }
    if install_dynamic {
        dynamic_arrays::install(&mut p)?;
    }
    super::charts::refresh_named_chart_parts(&mut p, sheets)?;
    Ok(p)
}

fn outline_symbols_default(root: &Element) -> bool {
    !matches!(
        root.child_ns("sheetPr", NS)
            .and_then(|properties| properties.child_ns("outlinePr", NS))
            .and_then(|outline| outline.attr("showOutlineSymbols"))
            .map(str::trim),
        Some("0" | "false")
    )
}

fn has_custom_view(sheet: &Sheet) -> bool {
    sheet.right_to_left
        || !sheet.show_gridlines
        || sheet.gridline_color.is_some()
        || !sheet.show_headings
        || !sheet.show_outline_symbols
        || !sheet.show_zeros
        || sheet.show_formulas
        || sheet.active_cell.is_some()
        || sheet.selection_end.is_some()
        || sheet.view_origin.is_some()
        || sheet.frozen_panes.is_some()
}

fn view_origin_element(view: &Element) -> &Element {
    view.child("pane")
        .filter(|pane| {
            pane.attr("topLeftCell").is_some()
                && (active_pane(view) != "topLeft" || frozen_pane_splits(view).is_some())
        })
        .unwrap_or(view)
}

fn active_pane(view: &Element) -> &str {
    view.child("pane")
        .and_then(|pane| pane.attr("activePane"))
        .unwrap_or("topLeft")
}

const FROZEN_PANE_NAMES: [&str; 4] = ["bottomRight", "topRight", "bottomLeft", "topLeft"];

fn frozen_pane_splits(view: &Element) -> Option<(u32, u32)> {
    let pane = view.child("pane")?;
    if !matches!(pane.attr("state"), Some("frozen" | "frozenSplit")) {
        return None;
    }
    let split = |key, max| {
        let value: f64 = pane.attr(key).unwrap_or("0").parse().ok()?;
        (value.fract() == 0. && (0. ..max).contains(&value)).then_some(value as u32)
    };
    let splits = (split("ySplit", 1_048_576.)?, split("xSplit", 16_384.)?);
    (splits != (0, 0)).then_some(splits)
}

fn patch_frozen_panes(view: &mut Element, (rows, columns): (u32, u32)) {
    if (rows, columns) == (0, 0) {
        if frozen_pane_splits(view).is_some() {
            view.children.retain(|node| {
                !matches!(node, Node::Element(e) if e.local() == "pane"
                    || e.local() == "selection" && e.attr("pane").is_some_and(|pane| pane != "topLeft"))
            });
        }
        return;
    }
    if rows >= 1_048_576 || columns >= 16_384 || frozen_pane_splits(view) == Some((rows, columns)) {
        return;
    }
    if view.child("pane").is_none() {
        view.children
            .insert(0, Node::Element(view.new_child("pane")));
    }
    let pane = view.child_mut("pane").unwrap();
    pane.set("state", "frozen");
    for (key, count) in [("xSplit", columns), ("ySplit", rows)] {
        if count == 0 {
            pane.remove_attribute(key);
        } else {
            pane.set(key, &count.to_string());
        }
    }
    let (row, column) = pane
        .attr("topLeftCell")
        .and_then(parse_address)
        .unwrap_or((1, 1));
    pane.set(
        "topLeftCell",
        &address(row.max(rows + 1), column.max(columns + 1)),
    );
}

fn patch_view_origin(view: &mut Element, (row, column): (u32, u32)) {
    if !(1..=1_048_576).contains(&row) || !(1..=16_384).contains(&column) {
        return;
    }
    let splits = frozen_pane_splits(view);
    let (row, column) = splits.map_or((row, column), |(top, left)| {
        (row.max(top + 1), column.max(left + 1))
    });
    let target = if splits.is_some() || view_origin_element(view).local() == "pane" {
        view.child_mut("pane").unwrap()
    } else {
        view
    };
    if target.attr("topLeftCell").and_then(parse_address) != Some((row, column)) {
        target.set("topLeftCell", &address(row, column));
    }
}

fn active_selection(view: &Element) -> Option<&Element> {
    let pane = active_pane(view);
    view.elements().find(|selection| {
        selection.local() == "selection" && selection.attr("pane").unwrap_or("topLeft") == pane
    })
}

#[test]
fn protected_formatting_permission_survives_cell_edits() {
    let part = "xl/worksheets/wxele-sheet1.xml";
    let source = write(&Document::new(Kind::Spreadsheet)).unwrap();
    for (flag, allowed) in [
        (None, false),
        (Some("1"), false),
        (Some("true"), false),
        (Some("0"), true),
        (Some("false"), true),
    ] {
        let mut package = source.clone();
        let mut root = package.get(part).unwrap();
        let mut protection = root.new_child("sheetProtection").with("sheet", "1");
        if let Some(flag) = flag {
            protection.set("formatCells", flag);
            protection.set("formatRows", flag);
            protection.set("formatColumns", if allowed { "1" } else { "0" });
        }
        root.push(protection);
        package.put(part, &root);
        let mut book = read(package).unwrap();
        let Content::Sheets(sheets) = &mut book.content else { unreachable!() };
        assert!(sheets[0].cells_protected());
        assert_eq!(sheets[0].allow_cell_formatting, allowed, "{flag:?}");
        sheets[0].ensure_cell(1, 1).style.bold = allowed;
        let saved = write(&book).unwrap();
        let root = saved.get(part).unwrap();
        assert_eq!(root.child_ns("sheetProtection", NS).unwrap().attr("formatCells"), flag);
        let reopened = read(saved).unwrap();
        let Content::Sheets(sheets) = &reopened.content else { unreachable!() };
        assert!(sheets[0].cells_protected());
        assert_eq!(sheets[0].allow_cell_formatting, allowed);
        assert_eq!(sheets[0].allow_row_formatting, allowed);
        assert_eq!(sheets[0].allow_column_formatting, flag.is_some() && !allowed);
        assert_eq!(sheets[0].cell_style(1, 1).is_some_and(|style| style.bold), allowed);
    }
}

#[test]
fn frozen_panes_round_trip_from_the_sheet_model() {
    let mut workbook = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut workbook.content else {
        unreachable!()
    };
    sheets[0].frozen_panes = Some((2, 1));
    sheets[0].active_cell = Some((4, 2));
    sheets[0].view_origin = Some((4, 2));
    let workbook: Document =
        serde_json::from_slice(&serde_json::to_vec(&workbook).unwrap()).unwrap();
    let package = write(&workbook).unwrap();
    let mut reopened = read(package).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].frozen_panes, Some((2, 1)));
    assert_eq!(sheets[0].active_cell, Some((4, 2)));
    assert_eq!(sheets[0].view_origin, Some((4, 2)));
    sheets[0].frozen_panes = Some((0, 0));
    let reopened = read(write(&reopened).unwrap()).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].frozen_panes, None);
    assert_eq!(sheets[0].active_cell, Some((4, 2)));
    assert_eq!(sheets[0].view_origin, Some((4, 2)));
}

#[test]
fn frozen_view_keeps_scroll_origin_outside_fixed_rows_and_columns() {
    let mut view = Element::new("sheetView");
    view.push(
        Element::new("pane")
            .with("state", "frozen")
            .with("xSplit", "1.0")
            .with("ySplit", "2")
            .with("activePane", "bottomRight")
            .with("topLeftCell", "B3"),
    );
    for (cell, pane, address, origin) in [
        ((1, 1), "topLeft", "A1", "B3"),
        ((1, 3), "topRight", "C1", "C3"),
        ((4, 1), "bottomLeft", "A4", "B4"),
        ((5, 4), "bottomRight", "D5", "D5"),
    ] {
        patch_active_selection(&mut view, &Sheet::new("Sheet1"), cell, None);
        patch_view_origin(&mut view, cell);
        assert_eq!(active_pane(&view), pane);
        assert_eq!(
            active_selection(&view).unwrap().attr("activeCell"),
            Some(address)
        );
        let pane = view.child("pane").unwrap();
        assert_eq!(pane.attr("topLeftCell"), Some(origin));
        assert_eq!(view_origin_element(&view).attr("topLeftCell"), Some(origin));
        assert_eq!(
            (pane.attr("xSplit"), pane.attr("ySplit")),
            (Some("1.0"), Some("2"))
        );
    }
}

const XLSX_VIEW_LIMITS: (u32, u32) = (1_048_576, 16_384);

#[test]
fn merged_view_selection_retains_an_interior_active_cell() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.merges.push("C2:D3".into());
    let mut view = Element::new("sheetView");
    patch_active_selection(&mut view, &sheet, (2, 3), Some((1, 1)));
    let selection = view.child("selection").unwrap();
    assert_eq!(selection.attr("activeCell"), Some("C2"));
    assert_eq!(selection.attr("sqref"), Some("A1:D3"));
    assert_eq!(
        rectangular_selection_end(selection, &sheet, (2, 3)),
        Some((1, 1))
    );
}

fn rectangular_selection_area(selection: &Element) -> Option<PrintArea> {
    let reference = selection.attr("sqref")?.trim();
    if reference.split_whitespace().count() != 1 {
        return None;
    }
    range(reference)
}

fn rectangular_selection_end(
    selection: &Element,
    sheet: &Sheet,
    active: (u32, u32),
) -> Option<(u32, u32)> {
    grid_selection_endpoint(
        sheet,
        active,
        rectangular_selection_area(selection)?,
        XLSX_VIEW_LIMITS,
    )
}

fn patch_active_selection(
    view: &mut Element,
    sheet: &Sheet,
    (row, column): (u32, u32),
    end: Option<(u32, u32)>,
) {
    let active = (row, column);
    let inside_sheet =
        |(r, c)| (1..=XLSX_VIEW_LIMITS.0).contains(&r) && (1..=XLSX_VIEW_LIMITS.1).contains(&c);
    if !inside_sheet(active) {
        return;
    }
    let end = end.filter(|&cell| inside_sheet(cell) && cell != active);
    let address = address(row, column);
    let area =
        end.map(|end| expand_grid_selection(sheet, grid_rect(active, end), XLSX_VIEW_LIMITS));
    let reference = area.map_or_else(
        || address.clone(),
        |area| PrintRegion::Cells(area).reference(false),
    );
    let pane = if let Some((top, left)) = frozen_pane_splits(view) {
        let pane = FROZEN_PANE_NAMES[usize::from(frozen_pane_index((top, left), active))];
        let element = view.child_mut("pane").unwrap();
        if element.attr("activePane").unwrap_or("topLeft") != pane {
            element.set("activePane", pane);
        }
        pane.to_owned()
    } else {
        active_pane(view).to_owned()
    };
    let update = |selection: &mut Element| {
        if selection.attr("activeCell") != Some(address.as_str())
            || match area {
                Some(area) => rectangular_selection_area(selection) != Some(area),
                None => rectangular_selection_end(selection, sheet, active).is_some(),
            }
        {
            selection.set("activeCell", &address);
            selection.set("sqref", &reference);
            selection.remove_attribute("activeCellId");
        }
    };
    if let Some(selection) = view.elements_mut().find(|selection| {
        selection.local() == "selection" && selection.attr("pane").unwrap_or("topLeft") == pane
    }) {
        update(selection);
        return;
    }
    let mut selection = view.new_child("selection");
    if pane != "topLeft" {
        selection.set("pane", &pane);
    }
    update(&mut selection);
    insert_pane_selection(view, selection);
}

fn insert_pane_selection(view: &mut Element, selection: Element) {
    let at = view.children.iter().position(|node| {
        matches!(node, Node::Element(e) if matches!(e.local(), "pivotSelection" | "extLst"))
    }).unwrap_or(view.children.len());
    view.children.insert(at, Node::Element(selection));
}

fn primary_workbook_view(book: &Element) -> usize {
    book.child_ns("bookViews", NS)
        .and_then(|views| {
            views
                .elements()
                .filter(|view| is_sheet_element(view, "workbookView"))
                .position(|view| !matches!(view.attr("visibility"), Some("hidden" | "veryHidden")))
        })
        .unwrap_or(0)
}

fn workbook_view(book: &Element, id: usize) -> Option<&Element> {
    book.child_ns("bookViews", NS)?
        .elements()
        .filter(|view| is_sheet_element(view, "workbookView"))
        .nth(id)
}

fn matches_sheet_view(view: &Element, id: usize) -> bool {
    view.local() == "sheetView"
        && (view.namespace_uri() == Some(NS) || view.inherits_parent_vocabulary())
        && view
            .attr("workbookViewId")
            .unwrap_or("0")
            .trim()
            .parse::<usize>()
            == Ok(id)
}

fn stored_column_points(width: Option<&str>, digit_width: f64) -> Option<f32> {
    // A serialized col width already includes cell padding. Retain subpixel
    // dimensions in the document model so point-based resizes round-trip.
    let width = width?.trim().parse::<f64>().ok()?;
    let points = (width * (digit_width * 0.75)) as f32;
    (points.is_finite() && points >= 0.).then_some(points)
}

fn default_workbook_styles(normal_font: Option<&Style>) -> Element {
    let mut styles = super::xml::parse(format!(r#"<styleSheet xmlns="{NS}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs></styleSheet>"#).as_bytes()).unwrap();
    if let Some(normal) = normal_font.filter(|font| {
        font.font != "Calibri"
            || font.size != 11.
            || font.cell_script.direction() != 0
            || font.bold
            || font.italic
            || font.strike
            || font.underline != "none"
            || font.color != Style::default().color
            || font.text_language.is_some()
            || font.font_charset.is_some()
    }) {
        let font = styles
            .child_mut("fonts")
            .unwrap()
            .child_mut("font")
            .unwrap();
        font.child_mut("sz")
            .unwrap()
            .set("val", &normal.size.to_string());
        font.child_mut("name").unwrap().set("val", &normal.font);
        if let Some(charset) =
            super::xls_fonts::font_charset(normal.text_language.as_deref(), normal.font_charset)
        {
            font.push(font.new_child("charset").with("val", &charset.to_string()));
        }
        for (enabled, name) in [
            (normal.bold, "b"),
            (normal.italic, "i"),
            (normal.strike, "strike"),
        ] {
            if enabled {
                font.push(font.new_child(name));
            }
        }
        if normal.underline != "none" {
            font.push(font.new_child("u").with("val", &normal.underline));
        }
        set_cell_font_script(font, normal.cell_script);
        font.push(rgb_element("color", normal.color));
        let mut styles_table = styles.new_child("cellStyles").with("count", "1");
        styles_table.push(
            styles_table
                .new_child("cellStyle")
                .with("name", "Normal")
                .with("xfId", "0")
                .with("builtinId", "0"),
        );
        styles.push(styles_table);
    }
    styles
}

fn column_digit_width(colors: &super::colors::WorkbookColors, styles: Option<&Element>) -> f64 {
    let Some(font) = styles.and_then(normal_style_font) else {
        return 7.;
    };
    let family = colors.font_family(font);
    let size = cell_font_size(font)
        .filter(|&size| size >= 1.)
        .unwrap_or(11.);
    let Some(family) = family else {
        return 7.;
    };
    normal_font_digit_width(
        family,
        size,
        cell_font_flag(font, "b"),
        cell_font_flag(font, "i"),
    )
}

pub(super) fn normal_font_digit_width(family: &str, size: f64, bold: bool, italic: bool) -> f64 {
    use cosmic_text::fontdb;
    // A generic family does not identify a workbook font. Measure it against
    // the embedded fallback so portable fonts and OS defaults cannot change
    // the interpretation of saved column widths.
    if matches!(
        crate::font_assets::generic_family(family),
        Some(fontdb::Family::SansSerif)
    ) {
        let data = include_bytes!("../../vendor/iced_graphics/fonts/FiraSans-Regular.ttf");
        return ttf_parser::Face::parse(data, 0)
            .ok()
            .and_then(|face| digit_width_for_face(&face, size))
            .unwrap_or(7.);
    }
    if family.eq_ignore_ascii_case("Calibri") && size == 11. && !bold && !italic {
        return 7.;
    }
    static FONTS: std::sync::OnceLock<fontdb::Database> = std::sync::OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let mut fonts = crate::font_assets::document_database();
        fonts.load_font_data(
            include_bytes!("../../vendor/iced_graphics/fonts/FiraSans-Regular.ttf").to_vec(),
        );
        fonts
    });
    measure_digit_width(fonts, family, size, bold, italic).unwrap_or(7.)
}

fn repair_phonetic_font_id(element: &mut Element, font_count: usize, fallback: &str) -> bool {
    if font_count == 0 {
        return false;
    }
    let Some(properties) = element.child_ns_mut("phoneticPr", NS) else {
        return false;
    };
    if properties
        .attr("fontId")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .is_some_and(|id| id < font_count)
    {
        return false;
    }
    properties.set("fontId", fallback);
    true
}

fn normal_style_font(styles: &Element) -> Option<&Element> {
    styles
        .child("fonts")?
        .elements()
        .nth(normal_style_font_index(styles))
}

fn normal_style_font_index(styles: &Element) -> usize {
    let normal = styles.child("cellStyles").and_then(|styles| {
        styles
            .elements()
            .find(|style| {
                style
                    .attr("builtinId")
                    .and_then(|id| id.trim().parse::<u32>().ok())
                    == Some(0)
            })
            .or_else(|| {
                styles.elements().find(|style| {
                    style.attr("builtinId").is_none() && style.attr("name") == Some("Normal")
                })
            })
    });
    let xf = normal
        .and_then(|style| style.attr("xfId"))
        .and_then(|id| id.trim().parse::<usize>().ok())
        .unwrap_or(0);
    styles
        .child("cellStyleXfs")
        .and_then(|xfs| xfs.elements().nth(xf))
        .and_then(|xf| xf.attr("fontId"))
        .and_then(|id| id.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

fn measure_digit_width(
    fonts: &cosmic_text::fontdb::Database,
    family: &str,
    size: f64,
    bold: bool,
    italic: bool,
) -> Option<f64> {
    use cosmic_text::fontdb;
    let query = fontdb::Query {
        weight: if bold {
            fontdb::Weight::BOLD
        } else {
            fontdb::Weight::NORMAL
        },
        style: if italic {
            fontdb::Style::Italic
        } else {
            fontdb::Style::Normal
        },
        ..Default::default()
    };
    let id = crate::font_assets::generic_family(family).map_or_else(
        || crate::font_assets::query_named_face(fonts, family, query),
        |generic| {
            fonts.query(&fontdb::Query {
                families: &[generic],
                ..query
            })
        },
    )?;
    fonts.with_face_data(id, |bytes, index| {
        digit_width_for_face(&ttf_parser::Face::parse(bytes, index).ok()?, size)
    })?
}

fn digit_width_for_face(face: &ttf_parser::Face<'_>, size: f64) -> Option<f64> {
    let mut maximum = 0;
    for digit in '0'..='9' {
        maximum = maximum.max(face.glyph_hor_advance(face.glyph_index(digit)?)?);
    }
    let pixels = (f64::from(maximum) / f64::from(face.units_per_em()) * size / 0.75).round();
    (pixels >= 1.).then_some(pixels)
}

#[test]
fn column_font_scheme_uses_the_workbook_theme_relationship() {
    let mut package = Package {
        parts: Default::default(),
    };
    package.parts.insert("xl/_rels/workbook.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="theme" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="custom/print-theme.xml"/></Relationships>"#.to_vec());
    package.parts.insert("xl/custom/print-theme.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:f="urn:foreign"><a:themeElements><a:fontScheme><a:majorFont><f:latin typeface="Ignored"/><a:latin typeface="Fira Sans"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#.to_vec());
    for (role, expected) in [
        ("major", "Fira Sans"),
        ("minor", "Calibri"),
        ("none", "Direct"),
    ] {
        let xml = format!(r#"<font xmlns="{NS}" xmlns:v="urn:foreign"><v:name val="Ignored"/><v:scheme val="major"/><name val="Direct"/><scheme val="{role}"/></font>"#);
        let font = super::xml::parse(xml.as_bytes()).unwrap();
        assert_eq!(
            super::colors::WorkbookColors::read(&package, None).font_family(&font),
            Some(expected)
        );
    }
    let rich = format!(
        r#"<si xmlns="{NS}" xmlns:v="urn:foreign"><r><rPr>
            <v:scheme val="minor"/><v:rFont val="Ignored"/><v:sz val="80"/><v:b/>
            <rFont val="Direct"/><sz val="14"/><b val=" false "/>
        </rPr><t>印刷</t></r></si>"#
    );
    let rich = super::xml::parse(rich.as_bytes()).unwrap();
    let runs = cell_text_runs(&rich, &super::colors::WorkbookColors::read(&package, None));
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].font.as_deref(), Some("Direct"));
    assert_eq!(runs[0].size, Some(14.));
    assert_eq!(runs[0].bold, Some(false));
    let xml = format!(r#"<font xmlns="{NS}"><name val="Direct"/><scheme val="minor"/></font>"#);
    let font = super::xml::parse(xml.as_bytes()).unwrap();
    package.parts.remove("xl/custom/print-theme.xml");
    assert_eq!(
        super::colors::WorkbookColors::read(&package, None).font_family(&font),
        Some("Direct")
    );
}

#[test]
fn rich_note_font_scheme_prefers_theme_and_falls_back_to_run_font() {
    let mut package = Package {
        parts: Default::default(),
    };
    package.parts.insert("xl/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme><a:majorFont><a:latin typeface="Fira Sans"/></a:majorFont></a:fontScheme></a:themeElements></a:theme>"#.to_vec());
    let colors = super::colors::WorkbookColors::read(&package, None);
    for (scheme, expected) in [
        ("major", "Fira Sans"),
        ("minor", "Impact"),
        ("none", "Impact"),
    ] {
        let properties = super::xml::parse(format!(r#"<rPr xmlns="{NS}"><rFont val="Impact"/><b/><sz val="14"/><scheme val="{scheme}"/></rPr>"#).as_bytes()).unwrap();
        let (style, offset) = note_run_style(&properties, &colors, &Style::default());
        assert_eq!(style.font, expected);
        assert_eq!(style.size, 14.);
        assert!(style.bold);
        assert_eq!(offset, 0.);
    }
}

#[test]
fn editing_linked_printer_settings_keeps_the_other_sheets_printer_data() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets.push(Sheet::new("変更しないシート"));
    for sheet in sheets.iter_mut() {
        sheet.print.range = "A1".into();
    }
    sheets[0].print.paper_source = Some(2);
    sheets[0].print.duplex = Some(PrintDuplex::LongEdge);
    let mut package = write(&doc).unwrap();
    let first = "xl/worksheets/wxele-sheet1.xml";
    let second = "xl/worksheets/wxele-sheet2.xml";
    let first_root = package.get(first).unwrap();
    let first_setup = first_root.child_ns("pageSetup", NS).unwrap();
    let target = printer_settings_part(&package, first, first_setup).unwrap();
    let mut second_root = package.get(second).unwrap();
    let id = super::xlsx_header_images::add_relationship(
        &mut package,
        second,
        &target,
        "printerSettings",
    )
    .unwrap();
    second_root
        .child_ns_mut("pageSetup", NS)
        .unwrap()
        .set("r:id", &id);
    package.put(second, &second_root);

    for short in [false, true] {
        let mut source = package.clone();
        let data = source.parts.get_mut(&target).unwrap();
        if short {
            data.truncate(92);
            data[68..70].copy_from_slice(&92u16.to_le_bytes());
            data[70..72].copy_from_slice(&4u16.to_le_bytes());
            let mut fields = u32::from_le_bytes(data[72..76].try_into().unwrap());
            fields = (fields | 0x0500) & !0x3000;
            data[72..76].copy_from_slice(&fields.to_le_bytes());
            data[86..88].copy_from_slice(&3u16.to_le_bytes());
            data[90..92].copy_from_slice(&300u16.to_le_bytes());
            data.extend_from_slice(b"test");
        }
        let original = data.clone();
        let mut doc = read(source).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.paper_source = None;
        sheets[0].print.duplex = Some(PrintDuplex::ShortEdge);
        let saved = write(&doc).unwrap();
        assert_eq!(saved.parts[&target], original);
        if short {
            let worksheet = saved.get(first).unwrap();
            let setup = worksheet.child_ns("pageSetup", NS).unwrap();
            let data = printer_settings_bytes(&saved, first, setup).unwrap();
            assert_eq!(&data[96..], b"test");
        }
        let reopened = read(saved).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.paper_source, None);
        assert_eq!(sheets[0].print.duplex, Some(PrintDuplex::ShortEdge));
        assert_eq!(sheets[1].print.paper_source, Some(2));
        assert_eq!(
            sheets[1].print.duplex,
            (!short).then_some(PrintDuplex::LongEdge)
        );
        if short {
            use crate::layout::{Draw, PrintScope, TextEngine, print_pages_for};
            let pages =
                print_pages_for(&reopened, &mut TextEngine::default(), PrintScope::Workbook)
                    .unwrap();
            assert_eq!(pages.len(), 2);
            for page in &pages {
                assert!(
                    page.draws
                        .iter()
                        .any(|draw| matches!(draw, Draw::SheetPrintCopies(3)))
                );
                assert!(
                    page.draws
                        .iter()
                        .any(|draw| matches!(draw, Draw::PrintResolution([Some(300), None])))
                );
            }
            assert!(
                pages[0]
                    .draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::PrintDuplex(PrintDuplex::ShortEdge)))
            );
            assert!(
                !pages[1]
                    .draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::PrintDuplex(_)))
            );
        }
    }
}

#[test]
fn xlsx_can_add_feed_preferences_to_short_or_unreadable_linked_printer_settings() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.paper_source = Some(2);
    let package = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let worksheet = package.get(part).unwrap();
    let setup = worksheet.child_ns("pageSetup", NS).unwrap();
    let target = printer_settings_part(&package, part, setup).unwrap();
    let private: Vec<u8> = (0..9000).map(|index| (index % 251) as u8).collect();
    for length in [84u16, 64] {
        let mut source = package.clone();
        let data = source.parts.get_mut(&target).unwrap();
        data.truncate(usize::from(length));
        if length >= 70 {
            data[..2].copy_from_slice(&u16::from(b'P').to_le_bytes());
            data[68..70].copy_from_slice(&length.to_le_bytes());
            data[70..72].copy_from_slice(&(private.len() as u16).to_le_bytes());
            data[72..76].copy_from_slice(&3u32.to_le_bytes());
            data.extend_from_slice(&private);
        }
        let original = data.clone();
        let mut doc = read(source).unwrap();
        assert_eq!(write(&doc).unwrap().parts[&target], original);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.paper_source, None);
        let original_paper = sheets[0].print.size();
        sheets[0].print.paper_source = Some(4);
        sheets[0].print.duplex = Some(PrintDuplex::LongEdge);
        let saved = write(&doc).unwrap();
        assert!(!saved.parts.contains_key(&target));
        assert_eq!(
            saved
                .parts
                .keys()
                .filter(|name| name.starts_with("xl/printerSettings/"))
                .count(),
            1
        );
        if length == 84 {
            let worksheet = saved.get(part).unwrap();
            let setup = worksheet.child_ns("pageSetup", NS).unwrap();
            let data = printer_settings_bytes(&saved, part, setup).unwrap();
            assert_eq!(&data[..2], &u16::from(b'P').to_le_bytes());
            assert_eq!(&data[68..70], &96u16.to_le_bytes());
            assert_eq!(&data[96..], private.as_slice());
        }
        let reopened = read(saved).unwrap();
        let Content::Sheets(sheets) = reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.size(), original_paper);
        assert_eq!(sheets[0].print.paper_source, Some(4));
        assert_eq!(sheets[0].print.duplex, Some(PrintDuplex::LongEdge));
    }
}

#[test]
fn xlsx_keeps_printer_preferences_with_custom_paper_outside_devmode_precision() {
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut source = package.get(part).unwrap();
    source
        .child_ns_mut("pageSetup", NS)
        .unwrap()
        .set("usePrinterDefaults", "0");
    package.put(part, &source);
    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let print = &mut sheets[0].print;
    print.custom_paper = Some([432.125, 612.375]);
    print.paper_source = Some(2);
    print.duplex = Some(PrintDuplex::ShortEdge);
    assert!(super::xls_print::portable_printer_mode(print).is_none());

    let mut engine = crate::layout::TextEngine::default();
    for _ in 0..2 {
        doc = read(write(&doc).unwrap()).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let print = &sheets[0].print;
        let (width, height) = print.size();
        assert!((width - 432.125).abs() < 0.001 && (height - 612.375).abs() < 0.001);
        assert_eq!(print.paper_source, Some(2));
        assert_eq!(print.duplex, Some(PrintDuplex::ShortEdge));
        let pages =
            crate::layout::print_pages_for(&doc, &mut engine, crate::layout::PrintScope::Workbook)
                .unwrap();
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, crate::layout::Draw::PrintPaperSource(2)))
        );
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            crate::layout::Draw::PrintDuplex(PrintDuplex::ShortEdge)
        )));
    }
}

#[test]
fn unknown_xlsx_paper_stock_uses_the_linked_printer_stock() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "東京".into();
    sheets[0].print.paper_source = Some(2);
    let mut package = write(&doc).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut sheet = package.get(part).unwrap();
    sheet
        .child_mut("pageSetup")
        .unwrap()
        .set("paperSize", "119");
    package.put(part, &sheet);
    let mut opened = read(package).unwrap();
    assert!(
        opened
            .warnings
            .iter()
            .any(|warning| warning.contains("OOXML:119"))
    );
    opened.recalculate();
    let pages = crate::layout::pages(&opened, &mut crate::layout::TextEngine::default()).unwrap();
    let [width, height] = crate::paper::dimensions("A4").unwrap();
    assert_eq!([pages[0].width, pages[0].height], [width, height]);
    let saved = write(&opened).unwrap();
    assert_eq!(
        saved
            .get(part)
            .unwrap()
            .child("pageSetup")
            .unwrap()
            .attr("paperSize"),
        Some("9")
    );
}

#[test]
fn explicit_xlsx_private_stock_uses_only_compatible_printer_dimensions() {
    let part = "xl/worksheets/wxele-sheet1.xml";
    let size = [200.0 * 72.0 / 25.4, 300.0 * 72.0 / 25.4];
    for (device_stock, device_dimensions, expected) in [
        ("A4", None, None),
        ("OOXML:301", Some(size), None),
        ("OOXML:300", Some(size), Some(size)),
        ("OOXML:0", Some(size), Some(size)),
    ] {
        let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
        let mut sheet = package.get(part).unwrap();
        let setup = sheet.child_ns_mut("pageSetup", NS).unwrap();
        setup.set("paperSize", "300");
        let mode = super::xls_print::portable_printer_mode(&PrintSettings {
            paper: device_stock.into(),
            custom_paper: device_dimensions,
            ..PrintSettings::default()
        })
        .unwrap();
        link_printer_settings(&mut package, part, setup, mode, &mut BTreeSet::new()).unwrap();
        package.put(part, &sheet);

        let opened = read(package).unwrap();
        let reopened = read(write(&opened).unwrap()).unwrap();
        for doc in [&opened, &reopened] {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!();
            };
            let print = &sheets[0].print;
            assert_eq!(print.paper, "OOXML:300", "{device_stock}");
            match (print.custom_paper, expected) {
                (Some(actual), Some(expected)) => {
                    for axis in 0..2 {
                        assert!((actual[axis] - expected[axis]).abs() < 0.001);
                    }
                }
                (actual, expected) => assert_eq!(actual, expected, "{device_stock}"),
            }
        }
    }
}

#[test]
fn unresolved_private_paper_stock_survives_xls_xlsx_conversion() {
    let stem = std::env::temp_dir().join(format!("wxele-private-paper-{}", new_chart_id()));
    let initial_xls = stem.with_extension("xls");
    let xlsx = stem.with_extension("xlsx");
    let final_xls = stem.with_extension("roundtrip.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!();
    };
    sheets[0].print.paper = "OOXML:300".into();

    for path in [&initial_xls, &xlsx, &final_xls] {
        crate::formats::save(&mut doc, path).unwrap();
        doc = crate::formats::open(path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!();
        };
        assert_eq!(sheets[0].print.paper, "OOXML:300", "{path:?}");
        assert!(sheets[0].print.custom_paper.is_none(), "{path:?}");
    }
}

#[test]
fn automatic_paper_without_its_source_printer_keeps_the_resolved_stock() {
    for (stock, automatic) in [("A4", false), ("Letter", true)] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.paper = stock.into();
        sheets[0].print.automatic_paper = true;
        let original_size = sheets[0].print.size();
        let reopened = read(write(&doc).unwrap()).unwrap();
        let Content::Sheets(sheets) = reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.paper, stock);
        assert_eq!(sheets[0].print.size(), original_size);
        assert_eq!(sheets[0].print.automatic_paper, automatic);
    }
}

#[test]
fn chart_sheet_keeps_automatic_stock_only_when_it_resolves_to_the_same_paper() {
    for (source_code, original, target, expected) in [
        ("9", PrintSettings::default(), "Letter", "0"),
        (
            "0",
            PrintSettings {
                automatic_paper: true,
                ..PrintSettings::default()
            },
            "A4",
            "9",
        ),
    ] {
        let mut root = super::xml::parse(
            format!(
                r#"<chartsheet xmlns="{NS}"><pageSetup paperSize="{source_code}"/></chartsheet>"#,
            )
            .as_bytes(),
        )
        .unwrap();
        let requested = PrintSettings {
            paper: target.into(),
            automatic_paper: true,
            ..original.clone()
        };
        assert!(
            patch_chart_sheet_print(
                &mut Package::default(),
                "xl/chartsheets/sheet1.xml",
                &mut root,
                &original,
                &requested,
            )
            .unwrap()
        );
        assert_eq!(
            root.child_ns("pageSetup", NS).unwrap().attr("paperSize"),
            Some(expected)
        );
    }
}

#[test]
fn chart_sheet_can_fix_automatic_private_stock_without_changing_the_paper() {
    let part = "xl/chartsheets/sheet1.xml";
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let mut root = super::xml::parse(
        format!(r#"<chartsheet xmlns="{NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><pageSetup paperSize="0"/></chartsheet>"#).as_bytes(),
    )
    .unwrap();
    let original = PrintSettings {
        paper: "OOXML:300".into(),
        custom_paper: Some([200.0 * 72.0 / 25.4, 300.0 * 72.0 / 25.4]),
        automatic_paper: true,
        ..PrintSettings::default()
    };
    let data = super::xls_print::portable_printer_mode(&original).unwrap();
    let setup = root.child_ns_mut("pageSetup", NS).unwrap();
    link_printer_settings(&mut package, part, setup, data, &mut BTreeSet::new()).unwrap();
    let requested = PrintSettings {
        automatic_paper: false,
        ..original.clone()
    };
    assert!(patch_chart_sheet_print(&mut package, part, &mut root, &original, &requested).unwrap());
    let setup = root.child_ns("pageSetup", NS).unwrap();
    assert_eq!(setup.attr("paperSize"), Some("300"));
    for (actual, expected) in custom_paper(setup)
        .unwrap()
        .into_iter()
        .zip(original.custom_paper.unwrap())
    {
        assert!((actual - expected).abs() < 0.001);
    }
}

#[test]
fn chart_sheet_writes_the_resolved_stock_from_its_linked_printer() {
    let part = "xl/chartsheets/sheet1.xml";
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let print = PrintSettings::default();
    let mut root = super::xml::parse(
        format!(r#"<chartsheet xmlns="{NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><pageSetup paperSize="119"/></chartsheet>"#).as_bytes(),
    ).unwrap();
    let mut expected = root.clone();
    let data = super::xls_print::portable_printer_mode(&print).unwrap();
    let setup = root.child_ns_mut("pageSetup", NS).unwrap();
    link_printer_settings(
        &mut package,
        part,
        setup,
        data.clone(),
        &mut BTreeSet::new(),
    )
    .unwrap();
    let target = printer_settings_part(&package, part, setup).unwrap();
    assert!(patch_chart_sheet_print(&mut package, part, &mut root, &print, &print).unwrap());
    assert_eq!(
        root.child_ns("pageSetup", NS).unwrap().attr("paperSize"),
        Some("9")
    );
    assert_eq!(package.parts[&target], data);

    assert!(!patch_chart_sheet_print(&mut package, part, &mut expected, &print, &print).unwrap());
    assert_eq!(
        expected
            .child_ns("pageSetup", NS)
            .unwrap()
            .attr("paperSize"),
        Some("119")
    );
}

#[test]
fn edited_rich_cell_retains_unchanged_graphemes_after_save() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    let original = "🦀中か\u{3099}";
    cell.input = original.into();
    cell.original_input = Some(original.into());
    cell.phonetic_text = Some("かにちゅうが".into());
    cell.phonetic_runs = [(0, 2, "かに"), (2, 3, "ちゅう"), (3, 5, "が")]
        .into_iter()
        .map(|(start, end, text)| PhoneticRun {
            start,
            end,
            text: text.into(),
        })
        .collect();
    cell.show_phonetic = true;
    cell.rich_text_runs.push(CellTextRun {
        range: 0..original.len(),
        font: None,
        text_language: None,
        font_charset: None,
        size: Some(18.),
        color: Some([20, 40, 60]),
        bold: None,
        italic: None,
        strike: None,
        underline: None,
        script: Default::default(),
    });
    cell.set_user_input("🦀日本か\u{3099}".into());
    doc.recalculate();
    let mut reopened = read(write(&doc).unwrap()).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    let cell = &sheets[0].cells["A1"];
    let runs = cell.current_rich_text(&cell.display).unwrap();
    assert_eq!(
        runs.iter()
            .map(|run| &cell.display[run.range.clone()])
            .collect::<Vec<_>>(),
        ["🦀", "か\u{3099}"]
    );
    assert!(
        runs.iter()
            .all(|run| run.color == Some([20, 40, 60]) && run.size == Some(18.))
    );
    assert_eq!(cell.phonetic_text.as_deref(), Some("かにが"));
    assert_eq!(
        cell.phonetic_runs
            .iter()
            .map(|run| (run.start, run.end))
            .collect::<Vec<_>>(),
        [(0, 2), (4, 6)]
    );
    assert!(cell.show_phonetic);
}

#[test]
fn normal_style_digit_width_uses_its_xf_and_selected_font() {
    let xml = br#"<styleSheet><fonts><font><name val="Calibri"/></font><font><name val="Fira Sans"/><sz val="30"/></font></fonts><cellStyleXfs><xf fontId="0"/><xf fontId="1"/></cellStyleXfs><cellStyles><cellStyle name="Localized" xfId="1" builtinId="0"/></cellStyles></styleSheet>"#;
    let styles = super::xml::parse(xml).unwrap();
    let font = normal_style_font(&styles).unwrap();
    assert_eq!(font.child("name").unwrap().attr("val"), Some("Fira Sans"));
    let mut fonts = cosmic_text::fontdb::Database::new();
    fonts.load_font_data(
        include_bytes!("../../vendor/iced_graphics/fonts/FiraSans-Regular.ttf").to_vec(),
    );
    let narrow = measure_digit_width(&fonts, "Fira Sans", 11., false, false).unwrap();
    let wide = measure_digit_width(&fonts, "Fira Sans", 30., false, false).unwrap();
    assert_eq!(
        measure_digit_width(&fonts, "fira sans", 30., false, false),
        Some(wide)
    );
    assert!(wide > narrow * 2.);
    fonts.set_monospace_family("Fira Sans");
    assert_eq!(
        measure_digit_width(&fonts, "  Monospace ", 30., false, false),
        Some(wide)
    );
    assert_eq!(
        stored_column_points(Some("10"), wide),
        Some((wide * 7.5) as f32)
    );
}

fn default_column_points_with_padding(width: Option<&str>, digit_width: f64) -> Option<f32> {
    let width = width?.trim().parse::<f64>().ok()?;
    if !width.is_finite() || width < 0. {
        return None;
    }
    let points = if width == 0. {
        0.
    } else {
        ((width * digit_width + 5.) * 0.75) as f32
    };
    points.is_finite().then_some(points)
}

fn row_height_points(row: &Element) -> Option<f32> {
    let height = row.attr("ht")?.trim().parse::<f32>().ok()?;
    (height.is_finite() && height >= 0.).then_some(height)
}

fn default_row_points(format: &Element, hidden: bool) -> Option<f32> {
    let height = format
        .attr("defaultRowHeight")?
        .trim()
        .parse::<f32>()
        .ok()?;
    (height.is_finite() && (height > 0. || (height == 0. && hidden))).then_some(height)
}

fn default_column_points(format: Option<&Element>, digit_width: f64) -> f32 {
    let Some(format) = format else {
        return 48.;
    };
    default_column_points_with_padding(format.attr("defaultColWidth"), digit_width)
        .or_else(|| {
            let digits = format.attr("baseColWidth")?.trim().parse::<u32>().ok()?;
            (digits > 0).then_some(((f64::from(digits) * digit_width + 5.) * 0.75) as f32)
        })
        .unwrap_or(48.)
}

#[test]
fn base_column_width_accepts_xml_whitespace() {
    let format = super::xml::parse(b"<sheetFormatPr baseColWidth=\" 8 \"/>").unwrap();
    assert_eq!(default_column_points(Some(&format), 7.), 45.75);
}

fn gridline_index(view: &Element) -> Option<usize> {
    if !matches!(
        view.attr("defaultGridColor").map(str::trim),
        Some("0" | "false")
    ) {
        return None;
    }
    view.attr("colorId")?
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&index| index < 64)
}

#[test]
fn gridline_color_index_accepts_xml_whitespace() {
    let view =
        super::xml::parse(br#"<sheetView defaultGridColor=" false " colorId=" 12 "/>"#).unwrap();
    assert_eq!(gridline_index(&view), Some(12));
}
fn cell_child(c: &mut Element, mut child: Element) {
    // These are newly constructed f/v/is/t nodes, not source extension nodes.
    fn qualify(parent: &Element, child: &mut Element) {
        child.name = parent.new_child(child.local()).name;
        let vocabulary = Element::new(&child.name);
        for descendant in child.elements_mut() {
            qualify(&vocabulary, descendant);
        }
    }
    if child.inherits_parent_vocabulary() {
        qualify(c, &mut child);
    }
    let order = ["f", "v", "is", "extLst"];
    let rank = order.iter().position(|n| *n == child.local()).unwrap();
    let pos=c.children.iter().position(|n|matches!(n,Node::Element(e)if order.iter().position(|v|*v==e.local()).is_some_and(|i|i>rank))).unwrap_or(c.children.len());
    c.children.insert(pos, Node::Element(child));
}
pub(crate) fn xlsx_formula_text<'a>(
    formula: &'a str,
    binding_parser: &mut ironcalc_base::expressions::parser::Parser<'_>,
    context: &ironcalc_base::expressions::types::CellReferenceRC,
) -> std::borrow::Cow<'a, str> {
    use ironcalc_base::expressions::{
        lexer::{Lexer, LexerMode},
        parser::{
            Node,
            stringify::{to_english_string, to_excel_string},
        },
        token::TokenType,
    };
    if !formula.contains(['(', '#']) {
        return formula.into();
    }
    let (Ok(locale), Ok(language)) = (
        ironcalc_base::locale::get_locale("en"),
        ironcalc_base::language::get_language("en"),
    ) else {
        return formula.into();
    };
    let mut lexer = Lexer::new(formula, LexerMode::A1, locale, language);
    let offsets: Vec<_> = formula
        .char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(formula.len()))
        .collect();
    let mut result = String::new();
    let mut copied = 0;
    let mut needs_excel_syntax = false;
    loop {
        match lexer.next_token() {
            TokenType::EOF => break,
            TokenType::Illegal(_) => return formula.into(),
            // Convert the spill operator even outside a function. Hash marks in
            // string literals, error tokens and sheet names are not operators.
            TokenType::Spill => needs_excel_syntax = true,
            TokenType::Ident(name) => {
                if (name.eq_ignore_ascii_case("LET") || name.eq_ignore_ascii_case("LAMBDA"))
                    && lexer.peek_token() == TokenType::LeftParenthesis
                {
                    needs_excel_syntax = true;
                }
                let Some(replacement) = ironcalc_base::xlsx_function_name(&name) else {
                    continue;
                };
                if lexer.peek_token() != TokenType::LeftParenthesis {
                    continue;
                }
                let end = offsets[lexer.get_position() as usize];
                if let Some(start) = end.checked_sub(name.len())
                    && formula.as_bytes()[start..end].eq_ignore_ascii_case(name.as_bytes())
                {
                    result.push_str(&formula[copied..start]);
                    result.push_str(replacement);
                    copied = end;
                }
            }
            _ => {}
        }
    }
    let text: std::borrow::Cow<'_, str> = if copied == 0 {
        formula.into()
    } else {
        result.push_str(&formula[copied..]);
        result.into()
    };
    if needs_excel_syntax {
        let expression = binding_parser.parse(&text, context);
        if !matches!(expression, Node::ParseErrorKind { .. }) {
            let serialized = to_excel_string(&expression, context);
            let reread = binding_parser.parse(&serialized, context);
            if !matches!(reread, Node::ParseErrorKind { .. })
                && to_english_string(&expression, context) == to_english_string(&reread, context)
            {
                return serialized.into();
            }
        }
    }
    text
}

#[test]
fn xlsx_spill_operands_are_serialized_without_changing_literal_hashes() {
    use ironcalc_base::expressions::{parser::new_parser_english, types::CellReferenceRC};
    let context = CellReferenceRC { sheet: "売上".into(), row: 1, column: 1 };
    let mut parser = new_parser_english(vec!["売上".into()], Default::default(), Default::default());
    for (input, expected) in [
        ("G2#", "_xlfn.ANCHORARRAY(G2)"),
        ("SUM($G$2#)", "SUM(_xlfn.ANCHORARRAY($G$2))"),
        (r##""G2#""##, r##""G2#""##),
        ("IFERROR(G2,#N/A)", "IFERROR(G2,#N/A)"),
    ] {
        assert_eq!(xlsx_formula_text(input, &mut parser, &context), expected, "{input}");
    }
    for (input, valid) in [("$G$2#", true), ("G$2#", false), ("$G2#", false), ("G2#", false)] {
        let node = parser.parse(input, &context);
        assert_eq!(ironcalc_base::expressions::utils::is_absolute_name_expression(&node), valid);
    }
}

#[test]
fn explicit_normal_formulas_refresh_cached_values_and_types_without_rewriting_formulas() {
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let formulas = ["=A1*2", "=A1=0", r#"=IF(A1=0,"完了","処理中")"#, "=1/A1"];
    sheets[0].ensure_cell(1, 1).input = "5".into();
    for (i, formula) in formulas.iter().enumerate() {
        sheets[0].ensure_cell(1, i as u32 + 2).input = formula.to_string();
    }
    doc.recalculate();
    let mut package = write(&doc).unwrap();
    let mut sheet = package.get(part).unwrap();
    let row = sheet.child_ns_mut("sheetData", NS).unwrap().child_ns_mut("row", NS).unwrap();
    for c in row.elements_mut() {
        if let Some(f) = c.child_ns_mut("f", NS) {
            f.set("t", "normal");
            f.set("ca", "1");
        }
    }
    package.put(part, &sheet);
    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).input = "0".into();
    doc.recalculate();
    let sheet = write(&doc).unwrap().get(part).unwrap();
    let row = sheet.child_ns("sheetData", NS).unwrap().child_ns("row", NS).unwrap();
    let cells: Vec<_> = row.elements().filter(|c| c.child_ns("f", NS).is_some()).collect();
    assert_eq!(cells.len(), formulas.len());
    let expected = [(None, "0"), (Some("b"), "1"), (Some("str"), "完了"), (Some("e"), "#DIV/0!")];
    for ((cell, formula), (kind, value)) in cells.iter().zip(formulas).zip(expected) {
        let f = cell.child_ns("f", NS).unwrap();
        assert_eq!(f.attr("t"), Some("normal"));
        assert_eq!(f.attr("ca"), Some("1"));
        assert_eq!(f.text(), &formula[1..]);
        assert_eq!(cell.attr("t"), kind);
        assert_eq!(cell.child_ns("v", NS).unwrap().text(), value);
    }
}

/// Only future Excel functions and add-in calls qualify for saved results.
/// Ordinary defined names, quoted strings and supported functions remain live.
pub(crate) fn needs_saved_result(input: &str) -> bool {
    use ironcalc_base::expressions::{lexer::{Lexer, LexerMode}, token::TokenType};
    let Some(formula) = input.strip_prefix('=') else { return false };
    if !formula.contains("_xl") || !formula.contains('(') {
        return false;
    }
    let (Ok(locale), Ok(language)) = (
        ironcalc_base::locale::get_locale("en"),
        ironcalc_base::language::get_language("en"),
    ) else { return false };
    let mut lexer = Lexer::new(formula, LexerMode::A1, locale, language);
    loop {
        match lexer.next_token() {
            TokenType::EOF | TokenType::Illegal(_) => return false,
            TokenType::Ident(name) if lexer.peek_token() == TokenType::LeftParenthesis => {
                if name.starts_with("_xludf.") {
                    return true;
                }
                if let Some(name) = name.strip_prefix("_xlfn.") {
                    let name = name.strip_prefix("_xlws.").unwrap_or(name);
                    if !matches!(name, "SINGLE" | "ANCHORARRAY")
                        && language.functions.lookup(name).is_none()
                    {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
}

fn formula_cache(c: &mut Element, cell: &Cell) {
    c.remove_ns("v", NS);
    c.attrs.retain(|(k, _)| k != "t");
    let value = match cell.value_type {
        1 => cell.value.clone(),
        4 => {
            c.set("t", "b");
            if cell.value == "TRUE" { "1" } else { "0" }.into()
        }
        16 => {
            c.set("t", "e");
            cell.value.clone()
        }
        _ => {
            c.set("t", "str");
            encode_xstring(&cell.value)
        }
    };
    cell_child(c, Element::value("v", &value));
}
fn append_phonetic_font(styles: &mut Element, cell: &Cell) -> usize {
    let default_font;
    let style = if let Some(style) = &cell.phonetic_font {
        style
    } else {
        default_font = cell.default_phonetic_font();
        &default_font
    };
    append_phonetic_font_style(styles, style)
}

fn append_phonetic_font_style(styles: &mut Element, style: &Style) -> usize {
    let mut font = Element::new("font");
    font.push(Element::new("name").with("val", &style.font));
    if let Some(charset) =
        super::xls_fonts::font_charset(style.text_language.as_deref(), style.font_charset)
    {
        font.push(font.new_child("charset").with("val", &charset.to_string()));
    }
    font.push(Element::new("sz").with("val", &style.size.to_string()));
    font.push(rgb_element("color", style.color));
    for (name, enabled) in [
        ("b", style.bold),
        ("i", style.italic),
        ("strike", style.strike),
    ] {
        if enabled {
            font.push(Element::new(name));
        }
    }
    if style.underline != "none" {
        font.push(Element::new("u").with("val", &style.underline));
    }
    append_item(styles, "fonts", font)
}

fn style_item(root: &Element, group: &str, index: usize) -> Option<Element> {
    root.child(group)
        .and_then(|g| g.elements().nth(index))
        .cloned()
}
pub(super) fn append_item(root: &mut Element, group: &str, item: Element) -> usize {
    if root.child(group).is_none() {
        let order = [
            "numFmts",
            "fonts",
            "fills",
            "borders",
            "cellStyleXfs",
            "cellXfs",
            "cellStyles",
            "dxfs",
            "tableStyles",
            "colors",
            "extLst",
        ];
        let rank = order.iter().position(|n| *n == group).unwrap();
        let pos=root.children.iter().position(|n|matches!(n,Node::Element(e)if order.iter().position(|v|*v==e.local()).is_some_and(|i|i>rank))).unwrap_or(root.children.len());
        root.children
            .insert(pos, Node::Element(Element::new(group)));
    }
    // Parsed items carry inherited namespace bindings, whereas freshly
    // constructed items inherit them only during serialization. Compare both
    // in the same stylesheet context instead of their standalone encodings.
    let mut context = root.new_child("styleItemComparison");
    context.attrs.clone_from(&root.attrs);
    context.children = vec![Node::Element(item.clone())];
    let bytes = context.bytes();
    let group = root.child_mut(group).unwrap();
    if let Some(i) = group.elements().position(|e| {
        context.children = vec![Node::Element(e.clone())];
        super::xml::same_markup(&context.bytes(), &bytes)
    }) {
        return i;
    }
    let i = group.elements().count();
    group.push(item);
    group.set("count", &(i + 1).to_string());
    i
}

#[test]
fn style_items_deduplicate_after_reopen_without_losing_foreign_metadata() {
    let mut styles = default_workbook_styles(None);
    let font = Element::new("font").with("customFlag", "keep");
    let index = append_item(&mut styles, "fonts", font.clone());
    let mut styles = super::xml::parse(&styles.bytes()).unwrap();
    assert_eq!(append_item(&mut styles, "fonts", font), index);
    let count = styles.child("fonts").unwrap().elements().count();
    let different = Element::new("font").with("customFlag", "different");
    assert_eq!(append_item(&mut styles, "fonts", different), count);
    let foreign = super::xml::parse(br#"<font xmlns="urn:foreign" customFlag="keep"/>"#).unwrap();
    assert_eq!(append_item(&mut styles, "fonts", foreign), count + 1);
    let font = Element::new("font").with("customFlag", "keep");
    assert_eq!(append_item(&mut styles, "fonts", font), index);
}
fn rgb_element(name: &str, color: [u8; 3]) -> Element {
    Element::new(name).with(
        "rgb",
        &format!("FF{:02X}{:02X}{:02X}", color[0], color[1], color[2]),
    )
}
pub(super) fn read_cell_gradient(
    node: &Element,
    color: impl Fn(&Element) -> [u8; 3],
) -> Option<CellGradient> {
    let path = match node.attr("type").unwrap_or("linear") {
        "linear" => None,
        "path" => {
            let edge = |name| node.attr(name).unwrap_or("0").parse::<f32>().ok();
            Some([edge("left")?, edge("top")?, edge("right")?, edge("bottom")?])
        }
        _ => return None,
    };
    let angle = node.attr("degree").unwrap_or("0").parse::<f32>().ok()?;
    let mut stops = node
        .elements()
        .filter(|stop| stop.local() == "stop")
        .take(257)
        .map(|stop| {
            let position = stop.attr("position")?.parse::<f64>().ok()?;
            (0. ..=1.).contains(&position).then_some(())?;
            Some((
                (position * 100_000.).round() as u32,
                color(stop.child("color")?),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    stops.sort_by_key(|stop| stop.0);
    let gradient = CellGradient { angle, path, stops };
    gradient.valid().then_some(gradient)
}

pub(super) fn write_cell_gradient(fill: &mut Element, gradient: &CellGradient) -> Result<()> {
    if !gradient.valid() {
        return Err("セルのグラデーションが不正です".into());
    }
    let mut node = fill
        .new_child("gradientFill")
        .with("degree", &gradient.angle.to_string());
    if let Some(path) = gradient.path {
        node.set("type", "path");
        for (name, value) in ["left", "top", "right", "bottom"].into_iter().zip(path) {
            node.set(name, &value.to_string());
        }
    }
    for &(position, [r, g, b]) in &gradient.stops {
        let mut stop = node
            .new_child("stop")
            .with("position", &(f64::from(position) / 100_000.).to_string());
        stop.push(
            stop.new_child("color")
                .with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}")),
        );
        node.push(stop);
    }
    fill.push(node);
    Ok(())
}

pub(super) fn number_format_code(styles: Option<&Element>, id: u32) -> std::borrow::Cow<'_, str> {
    styles
        .and_then(|root| root.child("numFmts"))
        .into_iter()
        .flat_map(Element::elements)
        .filter(|entry| entry.local() == "numFmt")
        .find_map(|entry| {
            if entry.attr("numFmtId")?.trim().parse::<u32>().ok()? == id {
                entry.attr("formatCode")
            } else {
                None
            }
        })
        .map(|code| {
            if code.contains("_x") {
                std::borrow::Cow::Owned(decode_xstring(code))
            } else {
                std::borrow::Cow::Borrowed(code)
            }
        })
        .unwrap_or_else(|| std::borrow::Cow::Borrowed(crate::number_format::builtin(id)))
}

pub(super) fn register_number_format(root: &mut Element, code: &str) -> Result<u32> {
    if code == "General" {
        return Ok(0);
    }
    if root.child("numFmts").is_none() {
        root.children
            .insert(0, Node::Element(root.new_child("numFmts")));
    }
    let formats = root.child_mut("numFmts").unwrap();
    if let Some(id) = formats.elements().find_map(|entry| {
        if decode_xstring(entry.attr("formatCode")?) != code {
            return None;
        }
        entry
            .attr("numFmtId")?
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&id| id != 0)
    }) {
        return Ok(id);
    }
    let id = formats
        .elements()
        .filter_map(|entry| entry.attr("numFmtId")?.trim().parse::<u32>().ok())
        .max()
        .unwrap_or(163)
        .max(163)
        .checked_add(1)
        .ok_or("数値書式番号が上限に達しました")?;
    formats.push(
        formats
            .new_child("numFmt")
            .with("numFmtId", &id.to_string())
            .with("formatCode", &encode_xstring_attribute(code)),
    );
    formats.set("count", &formats.elements().count().to_string());
    Ok(id)
}

fn append_style(root: &mut Element, c: &Cell, has_style_source: bool) -> Result<usize> {
    let style = &c.style;
    if !style.size.is_finite()
        || !(0.1..=1000.).contains(&style.size)
        || !(style.text_rotation <= 180 || style.text_rotation == 255)
    {
        return Err("セルの文字書式が不正です".into());
    }
    let source = c
        .source_style
        .as_ref()
        .filter(|_| has_style_source)
        .and_then(|s| s.trim().parse::<usize>().ok())
        .and_then(|i| stylesheet_record(root, "cellXfs", "xf", i).cloned());
    let original = c.original_style.as_ref().filter(|_| source.is_some());
    let mut xf = source
        .clone()
        .unwrap_or_else(|| root.new_child("xf").with("xfId", "0"));
    if original.is_none_or(|o| {
        o.font != style.font
            || o.text_language != style.text_language
            || o.font_charset != style.font_charset
            || o.size != style.size
            || o.cell_script != style.cell_script
            || o.bold != style.bold
            || o.italic != style.italic
            || o.underline != style.underline
            || o.strike != style.strike
            || o.color != style.color
    }) {
        let mut font = source
            .as_ref()
            .and_then(|xf| effective_cell_font(root, xf))
            .cloned()
            .unwrap_or_else(|| root.new_child("font"));
        if original.is_none_or(|o| o.font != style.font) {
            font.remove_ns("name", NS);
            font.remove_ns("scheme", NS);
            font.push(font.new_child("name").with("val", &style.font));
        }
        if original.is_none_or(|o| {
            o.text_language != style.text_language || o.font_charset != style.font_charset
        }) {
            font.remove_ns("charset", NS);
            if let Some(charset) =
                super::xls_fonts::font_charset(style.text_language.as_deref(), style.font_charset)
            {
                font.push(font.new_child("charset").with("val", &charset.to_string()));
            }
        }
        if original.is_none_or(|o| o.size != style.size) {
            font.remove_ns("sz", NS);
            font.push(font.new_child("sz").with("val", &style.size.to_string()));
        }
        if original.is_none_or(|o| o.cell_script != style.cell_script) {
            set_cell_font_script(&mut font, style.cell_script);
        }
        if original.is_none_or(|o| o.bold != style.bold) {
            font.remove_ns("b", NS);
            if style.bold {
                font.push(font.new_child("b"));
            }
        }
        if original.is_none_or(|o| o.italic != style.italic) {
            font.remove_ns("i", NS);
            if style.italic {
                font.push(font.new_child("i"));
            }
        }
        if original.is_none_or(|o| o.strike != style.strike) {
            font.remove_ns("strike", NS);
            if style.strike {
                font.push(font.new_child("strike"));
            }
        }
        if original.is_none_or(|o| o.underline != style.underline) {
            if ![
                "none",
                "single",
                "double",
                "singleAccounting",
                "doubleAccounting",
            ]
            .contains(&style.underline.as_str())
            {
                return Err("セルの下線の種類が未対応です".into());
            }
            font.remove_ns("u", NS);
            if style.underline != "none" {
                font.push(font.new_child("u").with("val", &style.underline));
            }
        }
        if original.is_none_or(|o| o.color != style.color) {
            font.remove_ns("color", NS);
            let [r, g, b] = style.color;
            font.push(
                font.new_child("color")
                    .with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}")),
            );
        }
        let i = append_item(root, "fonts", font);
        xf.set("fontId", &i.to_string());
        xf.set("applyFont", "1");
    }
    if original.is_none_or(|o| {
        o.fill != style.fill
            || o.stripe_fill != style.stripe_fill
            || o.gradient_fill != style.gradient_fill
    }) {
        let i = if let Some(gradient) = &style.gradient_fill {
            let mut fill = root.new_child("fill");
            write_cell_gradient(&mut fill, gradient)?;
            append_item(root, "fills", fill)
        } else if let Some(stripe) = style.stripe_fill {
            let mut fill = root.new_child("fill");
            let mut pattern = fill
                .new_child("patternFill")
                .with("patternType", stripe.pattern());
            let [r, g, b] = stripe.foreground;
            pattern.push(
                pattern
                    .new_child("fgColor")
                    .with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}")),
            );
            let [r, g, b] = stripe.background;
            pattern.push(
                pattern
                    .new_child("bgColor")
                    .with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}")),
            );
            fill.push(pattern);
            append_item(root, "fills", fill)
        } else if let Some(color) = style.fill {
            let mut fill = root.new_child("fill");
            let mut pattern = fill.new_child("patternFill").with("patternType", "solid");
            let [r, g, b] = color;
            pattern.push(
                pattern
                    .new_child("fgColor")
                    .with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}")),
            );
            fill.push(pattern);
            append_item(root, "fills", fill)
        } else {
            0
        };
        xf.set("fillId", &i.to_string());
        xf.set("applyFill", "1");
    }
    // ISO date cells (t="d") may have a General XF. Once rewritten as a
    // serial, a copied cell needs the inferred calendar format explicitly.
    if original.is_none_or(|o| o.number_format != style.number_format)
        || (matches!(xf.attr("numFmtId"), None | Some("0"))
            && crate::date_format::is_calendar_format(&style.number_format))
    {
        let format_id = register_number_format(root, &style.number_format)?;
        xf.set("numFmtId", &format_id.to_string());
        xf.set("applyNumberFormat", "1");
    }
    if original.is_none_or(|o| o.borders != style.borders) {
        let mut border = source
            .as_ref()
            .and_then(|record| {
                let id = effective_xf_id(root, record, "applyBorder", "borderId");
                stylesheet_record(root, "borders", "border", id)
            })
            .cloned()
            .unwrap_or_else(|| root.new_child("border"));
        let old = original.map(|o| &o.borders);
        let b = &style.borders;
        for (name, new, old) in [
            ("left", &b.left, old.map(|b| &b.left)),
            ("right", &b.right, old.map(|b| &b.right)),
            ("top", &b.top, old.map(|b| &b.top)),
            ("bottom", &b.bottom, old.map(|b| &b.bottom)),
            ("diagonal", &b.diagonal, old.map(|b| &b.diagonal)),
        ] {
            if old == Some(new) {
                continue;
            }
            if name == "left" {
                border.remove_ns("start", NS)
            }
            if name == "right" {
                border.remove_ns("end", NS)
            }
            let mut edge = border
                .child_ns(name, NS)
                .cloned()
                .unwrap_or_else(|| border.new_child(name));
            edge.attrs.retain(|(k, _)| k != "style");
            edge.remove_ns("color", NS);
            if let Some(line) = new {
                if ![
                    "hair",
                    "thin",
                    "medium",
                    "thick",
                    "double",
                    "dotted",
                    "dashed",
                    "dashDot",
                    "dashDotDot",
                    "mediumDashed",
                    "mediumDashDot",
                    "mediumDashDotDot",
                    "slantDashDot",
                ]
                .contains(&line.style.as_str())
                {
                    return Err("セル罫線の種類が未対応です".into());
                }
                edge.set("style", &line.style);
                let [r, g, b] = line.color;
                edge.push(
                    edge.new_child("color")
                        .with("rgb", &format!("FF{r:02X}{g:02X}{b:02X}")),
                );
            }
            border.remove_ns(name, NS);
            let order = [
                "start",
                "end",
                "left",
                "right",
                "top",
                "bottom",
                "diagonal",
                "vertical",
                "horizontal",
            ];
            let rank = order.iter().position(|s| *s == name).unwrap();
            let pos=border.children.iter().position(|n|matches!(n,Node::Element(e)if order.iter().position(|v|*v==e.local()).is_none_or(|i|i>rank))).unwrap_or(border.children.len());
            border.children.insert(pos, Node::Element(edge));
        }
        border.set("diagonalUp", if b.diagonal_up { "1" } else { "0" });
        border.set("diagonalDown", if b.diagonal_down { "1" } else { "0" });
        let i = append_item(root, "borders", border);
        xf.set("borderId", &i.to_string());
        xf.set("applyBorder", "1");
    }
    if original.is_none_or(|o| {
        o.wrap != style.wrap
            || o.horizontal != style.horizontal
            || o.justify_last_line != style.justify_last_line
            || o.reading_order != style.reading_order
            || o.vertical != style.vertical
            || o.indent != style.indent
            || o.shrink_to_fit != style.shrink_to_fit
            || o.text_rotation != style.text_rotation
    }) {
        let mut a = source
            .as_ref()
            .and_then(|record| effective_cell_alignment(root, record))
            .cloned()
            .unwrap_or_else(|| xf.new_child("alignment"));
        a.set("horizontal", &style.horizontal);
        if style.reading_order != CellReadingOrder::Context || a.attr("readingOrder").is_some() {
            a.set("readingOrder", &(style.reading_order as u8).to_string());
        }
        if style.justify_last_line || a.attr("justifyLastLine").is_some() {
            a.set(
                "justifyLastLine",
                if style.justify_last_line { "1" } else { "0" },
            );
        }
        a.set("vertical", &style.vertical);
        a.set("wrapText", if style.wrap { "1" } else { "0" });
        a.set("shrinkToFit", if style.shrink_to_fit { "1" } else { "0" });
        a.set("indent", &style.indent.to_string());
        a.set("textRotation", &style.text_rotation.to_string());
        xf.remove_ns("alignment", NS);
        let pos = xf
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e)if matches!(e.local(),"protection"|"extLst")))
            .unwrap_or(xf.children.len());
        xf.children.insert(pos, Node::Element(a));
        xf.set("applyAlignment", "1");
    }
    if cell_protection(root, &xf) != (style.unlocked, style.formula_hidden) {
        let mut protection = xf.child_ns("protection", NS).cloned()
            .unwrap_or_else(|| xf.new_child("protection"));
        protection.set("locked", if style.unlocked { "0" } else { "1" });
        protection.set("hidden", if style.formula_hidden { "1" } else { "0" });
        xf.remove_ns("protection", NS);
        let pos = xf.children.iter().position(|n| matches!(n, Node::Element(e) if e.local() == "extLst"))
            .unwrap_or(xf.children.len());
        xf.children.insert(pos, Node::Element(protection));
        xf.set("applyProtection", "1");
    }
    Ok(append_item(root, "cellXfs", xf))
}
pub(super) fn patch_chart_sheet_print(
    package: &mut Package,
    part: &str,
    root: &mut Element,
    original: &PrintSettings,
    print: &PrintSettings,
) -> Result<bool> {
    if print.copies == 0 || (print.copies != original.copies && print.copies > 32_767) {
        return Err("グラフシートの印刷部数は1〜32767で指定してください".into());
    }
    let mut supported = original.clone();
    supported.landscape = print.landscape;
    supported.paper.clone_from(&print.paper);
    supported.automatic_paper = print.automatic_paper;
    supported.custom_paper = print.custom_paper;
    supported.margin = print.margin;
    supported.margins = print.margins;
    supported.black_and_white = print.black_and_white;
    supported.draft = print.draft;
    supported.copies = print.copies;
    supported.print_dpi = print.print_dpi;
    supported.paper_source = print.paper_source;
    supported.duplex = print.duplex;
    supported.first_page_number = print.first_page_number;
    supported.header.clone_from(&print.header);
    supported.footer.clone_from(&print.footer);
    supported
        .header_footer_variants
        .clone_from(&print.header_footer_variants);
    supported.header_scale_with_doc = print.header_scale_with_doc;
    supported.header_align_with_margins = print.header_align_with_margins;
    let serialized =
        |settings: &PrintSettings| serde_json::to_vec(settings).map_err(|e| e.to_string());
    if serialized(print)? != serialized(&supported)? {
        return Err("グラフシートで使用できない印刷設定があります".into());
    }

    let mut setup = root
        .child_ns("pageSetup", NS)
        .cloned()
        .unwrap_or_else(|| root.new_child("pageSetup"));
    let before = setup.clone();
    let mut replaced_printer_ids = BTreeSet::new();
    let feed_changed =
        print.paper_source != original.paper_source || print.duplex != original.duplex;
    if feed_changed {
        save_printer_feed(
            package,
            part,
            &mut setup,
            print,
            false,
            &mut replaced_printer_ids,
        )?;
    }
    let defaults_enabled = !uses_printer_defaults(&before) && uses_printer_defaults(&setup);
    if print.landscape != original.landscape || defaults_enabled {
        setup.set(
            "orientation",
            if print.landscape {
                "landscape"
            } else {
                "portrait"
            },
        );
    }
    let cleared_custom_paper = original.custom_paper.is_some() && print.custom_paper.is_none();
    let linked_dimensions = printer_mode(package, part, &setup).and_then(|mode| mode.dimensions());
    let automatic_dimensions = print.automatic_paper
        && print.custom_paper.is_some()
        && linked_dimensions == print.custom_paper;
    let paper_code = crate::paper::code(&print.paper);
    let default_stock = standard_printer_stock(package, part, &setup);
    let write_automatic_paper = print.automatic_paper
        && (automatic_dimensions
            || (print.custom_paper.is_none()
                && linked_dimensions.is_none()
                && paper_code == Some(default_stock)));
    let automatic_stock = setup
        .attr("paperSize")
        .is_none_or(|raw| raw.trim().parse::<u32>() == Ok(0));
    let materialize_paper = automatic_stock && print.automatic_paper && !write_automatic_paper;
    let recovered_paper = !automatic_stock
        && print.custom_paper.is_none()
        && setup
            .attr("paperSize")
            .is_some_and(|raw| crate::paper::dimensions(&crate::paper::name(raw)).is_none())
        && printer_mode(package, part, &setup)
            .and_then(|mode| mode.paper_code())
            .is_some_and(|code| {
                paper_code == Some(u32::from(code))
                    && crate::paper::dimensions_for_code(u32::from(code)).is_some()
            });
    if print.paper != original.paper
        || print.automatic_paper != original.automatic_paper
        || (cleared_custom_paper && automatic_stock)
        || (defaults_enabled && automatic_stock)
        || materialize_paper
        || recovered_paper
    {
        let code = if write_automatic_paper {
            0
        } else if print.paper == original.paper
            && paper_code.is_none_or(|code| code < 256)
            && crate::paper::dimensions(&print.paper).is_none()
        {
            default_stock
        } else {
            paper_code.ok_or("用紙サイズを認識できません")?
        };
        setup.set("paperSize", &code.to_string());
    }
    if print.custom_paper != original.custom_paper
        || print.paper != original.paper
        || print.automatic_paper != original.automatic_paper
        || materialize_paper
    {
        write_custom_paper(
            &mut setup,
            if automatic_dimensions {
                None
            } else {
                print.custom_paper
            },
        )?;
    }
    for (name, current, previous) in [
        (
            "blackAndWhite",
            print.black_and_white,
            original.black_and_white,
        ),
        ("draft", print.draft, original.draft),
    ] {
        if current != previous {
            setup.set(name, if current { "1" } else { "0" });
        }
    }
    let invalid_copies = setup.attr("copies").is_some_and(|raw| {
        !raw.trim()
            .parse::<u16>()
            .is_ok_and(|n| (1..=32767).contains(&n))
    });
    if print.copies != original.copies || invalid_copies || defaults_enabled {
        if !(1..=32767).contains(&print.copies) {
            return Err("グラフシートの部数は1～32767にしてください".into());
        }
        setup.set("copies", &print.copies.to_string());
    }
    let invalid_start = matches!(
        setup.attr("useFirstPageNumber").map(str::trim),
        Some("1" | "true")
    ) && setup
        .attr("firstPageNumber")
        .is_some_and(|raw| !raw.trim().parse::<u16>().is_ok_and(|n| n <= 65534));
    let extended_page_number = print.first_page_number.filter(|number| (-32768..=-1).contains(number));
    let page_number_changed = write_chart_sheet_page_number(root, extended_page_number);
    if print.first_page_number != original.first_page_number || invalid_start || page_number_changed {
        if let Some(number) = print.first_page_number.filter(|_| extended_page_number.is_none()) {
            if !(0..=65534).contains(&number) {
                return Err("グラフシートの先頭ページ番号は0～65534にしてください".into());
            }
            setup.set("useFirstPageNumber", "1");
            setup.set("firstPageNumber", &number.to_string());
        } else {
            setup.set("useFirstPageNumber", "0");
            setup.remove_attribute("firstPageNumber");
        }
    }
    let clear = std::array::from_fn(|index| {
        print.print_dpi[index].is_none() && original.print_dpi[index].is_some()
    });
    let uses_printer_defaults = uses_printer_defaults(&setup);
    if uses_printer_defaults {
        clear_linked_printer_dpi(package, part, &mut setup, clear, &mut replaced_printer_ids)?;
    }
    for (index, name) in ["horizontalDpi", "verticalDpi"].into_iter().enumerate() {
        let dpi = print.print_dpi[index];
        let invalid_dpi = setup
            .attr(name)
            .is_some_and(|raw| raw.trim().parse::<u32>().is_err());
        if dpi == original.print_dpi[index] && !invalid_dpi && !defaults_enabled {
            continue;
        }
        match dpi {
            Some(dpi) if dpi > 0 => setup.set(name, &dpi.to_string()),
            None if !uses_printer_defaults || defaults_enabled => setup.set(name, "0"),
            None => setup.remove_attribute(name),
            _ => return Err("グラフシートの印刷解像度には正の値を指定してください".into()),
        }
    }
    let setup_changed = setup.attrs != before.attrs;
    if setup_changed {
        // Without pageSetup the sheet uses the model default. A newly
        // materialized pageSetup instead reads an omitted paperSize as Letter.
        if root.child_ns("pageSetup", NS).is_none() && setup.attr("paperSize").is_none() {
            let code = crate::paper::code(&print.paper).ok_or("用紙サイズを認識できません")?;
            setup.set("paperSize", &code.to_string());
        }
        replace_ordered(root, setup);
        prune_replaced_printers(package, part, root, &replaced_printer_ids)?;
    }
    let margins = print.page_margins();
    let existing_margins = root.child_ns("pageMargins", NS);
    let mut margins_changed = margins != original.page_margins();
    if margins_changed || existing_margins.is_some() {
        let mut element = existing_margins
            .cloned()
            .unwrap_or_else(|| root.new_child("pageMargins"));
        for (name, points) in [
            ("left", margins.left),
            ("right", margins.right),
            ("top", margins.top),
            ("bottom", margins.bottom),
            ("header", margins.header),
            ("footer", margins.footer),
        ] {
            margins_changed |= set_margin_points(&mut element, name, points)?;
        }
        if margins_changed {
            replace_ordered(root, element);
        }
    }
    let header_changed = print.header != original.header
        || print.footer != original.footer
        || print.header_footer_variants != original.header_footer_variants
        || print.header_scale_with_doc != original.header_scale_with_doc
        || print.header_align_with_margins != original.header_align_with_margins;
    if header_changed {
        patch_header_footer(root, print);
    }
    Ok(setup_changed || margins_changed || header_changed || page_number_changed)
}

fn header_footer_flag(element: &Element, name: &str, default: bool) -> bool {
    match element.attr(name).map(str::trim) {
        Some("1" | "true") => true,
        Some("0" | "false") => false,
        _ => default,
    }
}

pub(super) fn read_header_footer(element: &Element, print: &mut PrintSettings) {
    let field = |name| {
        element
            .elements()
            .find(|child| child.local() == name && child.namespace_uri() == element.namespace_uri())
    };
    let text = |name| {
        field(name)
            .map(|field| crate::header_footer::decode_xml_text(&field.text()))
            .unwrap_or_default()
    };
    print.header_scale_with_doc = header_footer_flag(element, "scaleWithDoc", true);
    print.header_align_with_margins = header_footer_flag(element, "alignWithMargins", true);
    print.header = text("oddHeader");
    print.footer = text("oddFooter");
    let different_odd_even = header_footer_flag(element, "differentOddEven", false);
    print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: header_footer_flag(element, "differentFirst", false),
        different_odd_even,
        first_header: text("firstHeader"),
        first_footer: text("firstFooter"),
        even_header: text("evenHeader"),
        even_footer: text("evenFooter"),
        inherit_even_header: !different_odd_even && field("evenHeader").is_none(),
        inherit_even_footer: !different_odd_even && field("evenFooter").is_none(),
    });
}

pub(super) fn header_footer_element(root: &Element, print: &PrintSettings) -> Element {
    let existing = root.elements().find(|child| {
        child.local() == "headerFooter" && child.namespace_uri() == root.namespace_uri()
    });
    let mut element = existing
        .cloned()
        .unwrap_or_else(|| root.new_child("headerFooter"));
    let variants = print.header_footer_variants.as_ref();
    for (name, enabled, default) in [
        ("scaleWithDoc", print.header_scale_with_doc, true),
        ("alignWithMargins", print.header_align_with_margins, true),
        (
            "differentFirst",
            variants.is_some_and(|v| v.different_first),
            false,
        ),
        (
            "differentOddEven",
            variants.is_some_and(|v| v.different_odd_even),
            false,
        ),
    ] {
        let previous = header_footer_flag(&element, name, default);
        if existing.is_none() || previous != enabled {
            element.set(name, if enabled { "1" } else { "0" });
        }
    }
    let fields = [
        ("oddHeader", Some(print.header.as_str())),
        ("oddFooter", Some(print.footer.as_str())),
        (
            "evenHeader",
            variants
                .filter(|v| !v.inherit_even_header)
                .map(|v| v.even_header.as_str()),
        ),
        (
            "evenFooter",
            variants
                .filter(|v| !v.inherit_even_footer)
                .map(|v| v.even_footer.as_str()),
        ),
        ("firstHeader", variants.map(|v| v.first_header.as_str())),
        ("firstFooter", variants.map(|v| v.first_footer.as_str())),
    ];
    let namespace = element.namespace_uri().map(str::to_owned);
    for (index, (name, value)) in fields.iter().enumerate() {
        let Some(value) = value else {
            if let Some(namespace) = namespace.as_deref() {
                element.remove_ns(name, namespace);
            }
            continue;
        };
        let codes = crate::header_footer::field_codes(value);
        let value = codes.as_ref();
        let child = element
            .elements_mut()
            .find(|child| child.local() == *name && child.namespace_uri() == namespace.as_deref());
        let preserve_space = value.starts_with(char::is_whitespace)
            || value.ends_with(char::is_whitespace);
        if let Some(child) = child {
            if crate::header_footer::decode_xml_text(&child.text()) != value {
                child.children = vec![Node::Text(crate::header_footer::encode_xml_text(value))];
                if preserve_space {
                    child.set("xml:space", "preserve");
                }
            }
        } else if existing.is_none()
            && (!matches!(*name, "firstHeader" | "firstFooter")
                || variants.is_some_and(|v| v.different_first))
            || !value.is_empty()
        {
            let before = element
                .children
                .iter()
                .position(|node| {
                    matches!(node, Node::Element(child)
                    if child.namespace_uri() == element.namespace_uri()
                        && fields[index + 1..].iter().any(|(later, _)| child.local() == *later))
                })
                .unwrap_or(element.children.len());
            let mut child = element.value_child(name, &crate::header_footer::encode_xml_text(value));
            if preserve_space {
                child.set("xml:space", "preserve");
            }
            element.children.insert(before, Node::Element(child));
        }
    }
    element
}

fn patch_header_footer(root: &mut Element, print: &PrintSettings) {
    replace_ordered(root, header_footer_element(root, print));
}

#[test]
fn edited_print_header_and_footer_preserve_boundary_whitespace() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.header = "  資料".into();
    sheets[0].print.footer = "&R控え".into();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let check = |package: &Package, field: &str, text: &str, space: Option<&str>| {
        let root = package.get(part).unwrap();
        let child = root.child_ns("headerFooter", NS).unwrap().child_ns(field, NS).unwrap();
        assert_eq!(child.text(), text);
        assert_eq!(child.attr("xml:space"), space);
    };
    let package = write(&doc).unwrap();
    check(&package, "oddHeader", "  資料", Some("preserve"));
    check(&package, "oddFooter", "&R控え", None);
    let mut old_package = package.clone();
    let mut old_sheet = old_package.get(part).unwrap();
    old_sheet
        .child_ns_mut("headerFooter", NS)
        .unwrap()
        .child_ns_mut("oddHeader", NS)
        .unwrap()
        .remove_attribute("xml:space");
    old_package.put(part, &old_sheet);
    assert_eq!(xls_conversion_difference(&old_package, package.clone()), None);
    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.footer = "&R控え  ".into();
    let package = write(&doc).unwrap();
    check(&package, "oddHeader", "  資料", Some("preserve"));
    check(&package, "oddFooter", "&R控え  ", Some("preserve"));

    let stem = std::env::temp_dir().join(format!("wxele-print-spaces-{}", new_chart_id()));
    let xlsx = stem.with_extension("xlsx");
    let xls = stem.with_extension("xls");
    package.write(&xlsx).unwrap();
    let mut original = crate::formats::open(&xlsx).unwrap();
    crate::formats::save(&mut original, &xls).unwrap();
    let converted = crate::formats::open(&xls).unwrap();
    let original = crate::formats::open(&xlsx).unwrap();
    let pdfs = [stem.with_extension("xlsx.pdf"), stem.with_extension("xls.pdf")];
    for (doc, pdf) in [original, converted].iter().zip(&pdfs) {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.header, "  資料");
        assert_eq!(sheets[0].print.footer, "&R控え  ");
        let mut engine = crate::layout::TextEngine::default();
        let pages = crate::layout::pages(doc, &mut engine).unwrap();
        crate::pdf::export(&pages, &mut engine, pdf).unwrap();
    }
    assert_eq!(std::fs::read(&pdfs[0]).unwrap(), std::fs::read(&pdfs[1]).unwrap());
    for path in [xlsx, xls].into_iter().chain(pdfs) {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn xlsx_print_headers_keep_escaped_noncharacters_when_edited() {
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let mut worksheet = package.get(part).unwrap();
    let mut header = worksheet.new_child("headerFooter");
    header.push(header.value_child("oddHeader", "&C東京_xFFFE_大阪_xFFFF_ _x005F_x0041_"));
    replace_ordered(&mut worksheet, header);
    package.put(part, &worksheet);

    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let header = &mut sheets[0].print.header;
    assert_eq!(header, "&C東京\u{fffe}大阪\u{ffff} _x0041_");
    header.push_str(" 🦀");
    let expected = header.clone();

    let saved = write(&doc).unwrap();
    let worksheet = saved.get(part).unwrap();
    let saved_header = worksheet.child("headerFooter").unwrap().child("oddHeader").unwrap();
    assert_eq!(saved_header.text(), "&C東京_xFFFE_大阪_xFFFF_ _x005F_x0041_ 🦀");
    let reopened = read(saved).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.header, expected);
}

#[test]
fn header_footer_flags_with_xml_whitespace_can_be_disabled() {
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut worksheet = package.get(part).unwrap();
    let mut header = worksheet
        .new_child("headerFooter")
        .with("scaleWithDoc", " true ")
        .with("alignWithMargins", " 1 ")
        .with("differentFirst", " true ")
        .with("differentOddEven", " 1 ");
    header.push(header.value_child("oddHeader", "&C通常"));
    header.push(header.value_child("evenHeader", "&C偶数"));
    header.push(header.value_child("firstHeader", "&C先頭"));
    replace_ordered(&mut worksheet, header);
    package.put(part, &worksheet);

    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let print = &mut sheets[0].print;
    let variants = print.header_footer_variants.as_mut().unwrap();
    assert!(print.header_scale_with_doc && print.header_align_with_margins);
    assert!(variants.different_first && variants.different_odd_even);
    print.header_scale_with_doc = false;
    print.header_align_with_margins = false;
    variants.different_first = false;
    variants.different_odd_even = false;

    let doc = read(write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let print = &sheets[0].print;
    let variants = print.header_footer_variants.as_ref().unwrap();
    assert!(!print.header_scale_with_doc && !print.header_align_with_margins);
    assert!(!variants.different_first && !variants.different_odd_even);
    assert_eq!(print.header, "&C通常");
    assert_eq!(variants.first_header, "&C先頭");
    assert_eq!(variants.even_header, "&C偶数");
    let pages = crate::layout::print_pages_for(
        &doc,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Workbook,
    )
    .unwrap();
    let header_chars = |text| {
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode == text))
    };
    assert!(header_chars("通"));
    assert!(!header_chars("先"));
}

fn print_grid(options: &Element) -> bool {
    matches!(options.attr("gridLines").map(str::trim), Some("1" | "true"))
        && !matches!(
            options.attr("gridLinesSet").map(str::trim),
            Some("0" | "false")
        )
}

pub(super) fn uses_printer_defaults(setup: &Element) -> bool {
    !matches!(
        setup.attr("usePrinterDefaults").map(str::trim),
        Some("0" | "false")
    )
}

fn default_print_landscape(
    setup: &Element,
    device: Option<&super::printer_settings::DeviceMode<'_>>,
) -> bool {
    uses_printer_defaults(setup) && device.and_then(|mode| mode.landscape()) == Some(true)
}

fn page_setup_defaults(
    setup: &Element,
    device: Option<&super::printer_settings::DeviceMode<'_>>,
) -> (u16, [Option<u32>; 2]) {
    if uses_printer_defaults(setup) {
        (
            device.and_then(|mode| mode.copies()).unwrap_or(1),
            device.map_or([None; 2], |mode| mode.resolution()),
        )
    } else {
        (1, [Some(600); 2])
    }
}

pub(super) fn margin_points(element: &Element, name: &str) -> Option<f32> {
    let inches = element.attr(name)?.trim().parse::<f64>().ok()?;
    let points = (inches * 72.) as f32;
    (inches >= 0. && points.is_finite()).then_some(points)
}

pub(super) fn set_margin_points(element: &mut Element, name: &str, points: f32) -> Result<bool> {
    if !points.is_finite() || points < 0. {
        return Err("印刷余白が不正です".into());
    }
    if margin_points(element, name) == Some(points) {
        return Ok(false);
    }
    element.set(name, &(f64::from(points) / 72.).to_string());
    Ok(true)
}

pub(super) fn write_custom_paper(setup: &mut Element, dimensions: Option<[f32; 2]>) -> Result<()> {
    if dimensions.is_some_and(|size| !crate::paper::valid(size)) {
        return Err("独自用紙の寸法が不正です".into());
    }
    for name in ["paperWidth", "paperHeight", "paperUnits"] {
        setup.remove_attribute(name);
    }
    if let Some([width, height]) = dimensions {
        setup.set("paperWidth", &format!("{width}pt"));
        setup.set("paperHeight", &format!("{height}pt"));
    }
    Ok(())
}

pub(super) fn custom_paper(setup: &Element) -> Option<[f32; 2]> {
    let width = setup.attr("paperWidth");
    let height = setup.attr("paperHeight");
    if width.is_none() && height.is_none() {
        return None;
    }
    let measure = |value: &str| crate::paper::measure(value, setup.attr("paperUnits"));
    Some(match (width.and_then(measure), height.and_then(measure)) {
        (Some(w), Some(h)) => [w, h],
        _ => [-1.; 2],
    })
}

fn save_printer_feed(
    package: &mut Package,
    part: &str,
    setup: &mut Element,
    print: &PrintSettings,
    restore_automatic_paper: bool,
    replaced_ids: &mut BTreeSet<String>,
) -> Result<()> {
    if print.paper_source.is_some_and(|source| source <= 0) {
        return Err("給紙トレイには正の値を指定してください".into());
    }
    let requested = print.paper_source.is_some() || print.duplex.is_some();
    let mut build_mode = requested || restore_automatic_paper;
    if setup.attr("r:id").is_some() {
        if !uses_printer_defaults(setup) && !requested {
            return Ok(());
        }
        let mode = printer_settings_bytes(package, part, setup).and_then(|data| {
            super::printer_settings::DeviceMode::read(data, data.len()).map(|mode| (data, mode))
        });
        if let Some((data, mode)) = mode {
            build_mode = match mode.with_feed_settings(data, print.paper_source, print.duplex) {
                Some(std::borrow::Cow::Owned(updated)) => {
                    link_printer_settings(package, part, setup, updated, replaced_ids)?;
                    false
                }
                Some(std::borrow::Cow::Borrowed(_)) => false,
                None => requested,
            };
        } else {
            build_mode = requested;
        }
    }
    if build_mode {
        let portable = super::xls_print::portable_printer_mode(print).filter(|data| {
            super::printer_settings::DeviceMode::read(data, data.len())
                .is_some_and(|mode| mode.dimensions() == print.custom_paper)
        });
        // OOXML can store exact dimensions independently of DEVMODE.
        if let Some(data) = portable
            .or_else(|| requested.then(|| super::xls_print::portable_printer_preferences(print)))
        {
            link_printer_settings(package, part, setup, data, replaced_ids)?;
        }
    }
    if requested && !uses_printer_defaults(setup) {
        setup.set("usePrinterDefaults", "1");
    }
    Ok(())
}

fn clear_linked_printer_dpi(
    package: &mut Package,
    part: &str,
    setup: &mut Element,
    requested: [bool; 2],
    replaced_ids: &mut BTreeSet<String>,
) -> Result<()> {
    if !requested.contains(&true) {
        return Ok(());
    }
    let Some(data) = printer_settings_bytes(package, part, setup) else {
        return Ok(());
    };
    let Some(mode) = super::printer_settings::DeviceMode::read(data, data.len()) else {
        return Ok(());
    };
    let resolution = mode.resolution();
    let clear = std::array::from_fn(|axis| requested[axis] && resolution[axis].is_some());
    if clear.contains(&true) {
        let updated = mode.default_resolution(data, clear);
        link_printer_settings(package, part, setup, updated, replaced_ids)?;
    }
    Ok(())
}

fn link_printer_settings(
    package: &mut Package,
    part: &str,
    setup: &mut Element,
    data: Vec<u8>,
    replaced_ids: &mut BTreeSet<String>,
) -> Result<()> {
    let target = (1..)
        .map(|index| format!("xl/printerSettings/wxele-printer-{index}.bin"))
        .find(|target| !package.parts.contains_key(target))
        .unwrap();
    let id =
        super::xlsx_header_images::add_relationship(package, part, &target, "printerSettings")?;
    add_type(
        package,
        &format!("/{target}"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.printerSettings",
    )?;
    package.parts.insert(target, data);
    replaced_ids.extend(setup.attr("r:id").map(str::to_owned));
    setup.set("r:id", &id);
    Ok(())
}

fn prune_replaced_printers(
    package: &mut Package,
    part: &str,
    root: &Element,
    replaced_ids: &BTreeSet<String>,
) -> Result<()> {
    super::charts::remove_unused_drawing_assets(
        package,
        part,
        &replaced_ids.iter().map(String::as_str).collect(),
        root,
        &["printerSettings"],
    )
}

fn standard_printer_stock(package: &Package, part: &str, setup: &Element) -> u32 {
    printer_mode(package, part, setup)
        .and_then(|mode| mode.paper_code())
        .map(u32::from)
        .filter(|&code| crate::paper::dimensions_for_code(code).is_some())
        .unwrap_or(1)
}

pub(super) fn printer_mode<'a>(
    package: &'a Package,
    sheet: &str,
    setup: &Element,
) -> Option<super::printer_settings::DeviceMode<'a>> {
    let data = printer_settings_bytes(package, sheet, setup)?;
    super::printer_settings::DeviceMode::read(data, data.len())
}

pub(crate) fn linked_paper(package: &Package, part: &str) -> Option<(String, Option<[f32; 2]>)> {
    let root = package.get(part).ok()?;
    let setup = root.child_ns("pageSetup", NS)?;
    let mode = printer_mode(package, part, setup)?;
    let paper = crate::paper::name(&standard_printer_stock(package, part, setup).to_string());
    Some((paper, mode.dimensions()))
}

fn is_printer_settings_relationship(link: &Element) -> bool {
    const REL: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings";
    const STRICT_REL: &str =
        "http://purl.oclc.org/ooxml/officeDocument/relationships/printerSettings";
    link.local() == "Relationship"
        && matches!(link.attr("Type"), Some(REL | STRICT_REL))
        && matches!(link.attr("TargetMode"), None | Some("Internal"))
}

fn printer_settings_bytes<'a>(
    package: &'a Package,
    sheet: &str,
    setup: &Element,
) -> Option<&'a [u8]> {
    package
        .parts
        .get(&printer_settings_part(package, sheet, setup)?)
        .map(Vec::as_slice)
}

pub(super) fn printer_settings_part(
    package: &Package,
    sheet: &str,
    setup: &Element,
) -> Option<String> {
    const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    let id = setup.attr("r:id")?;
    let rels = package.get(&super::charts::relpath(sheet)).ok()?;
    if rels.local() != "Relationships" || rels.namespace_uri() != Some(PACKAGE_REL) {
        return None;
    }
    let mut links = rels.elements().filter(|link| {
        link.local() == "Relationship"
            && link.namespace_uri() == Some(PACKAGE_REL)
            && link.attr("Id") == Some(id)
    });
    let link = links.next()?;
    if links.next().is_some() || !is_printer_settings_relationship(link) {
        return None;
    }
    resolve_part(sheet, link.attr("Target")?).ok()
}

fn page_break_id(element: &Element, namespace: Option<&str>) -> Option<u32> {
    if element.local() != "brk" || element.namespace_uri() != namespace {
        return None;
    }
    element.attr("id")?.trim().parse().ok()
}

fn manual_break_id(element: &Element, namespace: Option<&str>) -> Option<u32> {
    if matches!(element.attr("man").map(str::trim), Some("1" | "true")) {
        page_break_id(element, namespace)
    } else {
        None
    }
}

fn pivot_created_break(element: &Element) -> bool {
    matches!(element.attr("pt").map(str::trim), Some("1" | "true"))
}

// OOXML uses zero-based, inclusive offsets on the axis perpendicular to the break.
fn manual_break_span(
    element: &Element,
    namespace: Option<&str>,
    limit: u32,
) -> Option<(u32, u32, u32)> {
    manual_break_id(element, namespace)?;
    page_break_span(element, namespace, limit)
}

fn page_break_span(
    element: &Element,
    namespace: Option<&str>,
    limit: u32,
) -> Option<(u32, u32, u32)> {
    let id = page_break_id(element, namespace)?;
    // The position is on the axis perpendicular to the span.
    let position_limit = if limit == 16_384 { 1_048_576 } else { 16_384 };
    if !(1..=position_limit).contains(&id) {
        return None;
    }
    let first = element
        .attr("min")
        .unwrap_or("0")
        .trim()
        .parse::<u32>()
        .ok()?;
    // CT_Break defaults both span endpoints to the first row or column.
    let last = element
        .attr("max")
        .map(|value| value.trim().parse::<u32>())
        .transpose()
        .ok()?
        .unwrap_or(0);
    // Accept a worksheet-edge endpoint as well as the zero-based last index.
    let clipped = last.min(limit - 1);
    (last <= limit && first <= clipped).then_some((id, first, clipped))
}

#[test]
fn xlsx_page_break_without_max_uses_the_first_cell() {
    for (name, limit) in [("rowBreaks", 16_384), ("colBreaks", 1_048_576)] {
        let xml = format!(r#"<{name} xmlns="{NS}"><brk id="2" man="1"/></{name}>"#);
        let group = super::xml::parse(xml.as_bytes()).unwrap();
        let (whole, partial) = read_manual_breaks(&group, limit);
        assert!(whole.is_empty());
        assert_eq!(
            partial,
            [PartialPageBreak {
                position: 2,
                first: 1,
                last: 1,
            }]
        );
    }
}

fn trim_automatic_page_breaks(
    children: &mut Vec<Node>,
    namespace: Option<&str>,
    limit: u32,
    spans: &std::collections::BTreeSet<(u32, u32, u32)>,
) {
    if spans.is_empty() {
        return;
    }
    for child in std::mem::take(children) {
        let Node::Element(element) = &child else {
            children.push(child);
            continue;
        };
        let Some((id, first, last)) = page_break_span(element, namespace, limit) else {
            children.push(child);
            continue;
        };
        if manual_break_id(element, namespace).is_some() || pivot_created_break(element) {
            children.push(child);
            continue;
        }
        let mut start = first;
        let mut push = |start: u32, end: u32| {
            let mut fragment = element.clone();
            fragment.set("min", &start.to_string());
            fragment.set("max", &end.to_string());
            children.push(Node::Element(fragment));
        };
        for &(_, from, to) in spans.range((id, 0, 0)..=(id, last, u32::MAX)) {
            if to < start {
                continue;
            }
            if from > start {
                push(start, from - 1);
            }
            start = to + 1;
            if start > last {
                break;
            }
        }
        if start == first {
            children.push(child);
        } else if start <= last {
            push(start, last);
        }
    }
}

fn read_manual_breaks(group: &Element, limit: u32) -> (Vec<u32>, Vec<PartialPageBreak>) {
    let mut whole = Vec::new();
    let mut partial = Vec::new();
    for (position, first, last) in merged_break_spans(
        group
            .elements()
            .filter_map(|e| manual_break_span(e, group.namespace_uri(), limit)),
    ) {
        if first == 0 && last == limit - 1 {
            whole.push(position);
        } else {
            partial.push(PartialPageBreak {
                position,
                first: first + 1,
                last: last + 1,
            });
        }
    }
    (whole, partial)
}

fn merged_break_spans(spans: impl IntoIterator<Item = (u32, u32, u32)>) -> Vec<(u32, u32, u32)> {
    let mut sorted: Vec<_> = spans.into_iter().collect();
    sorted.sort_unstable();
    let mut merged: Vec<(u32, u32, u32)> = Vec::with_capacity(sorted.len());
    for (position, first, last) in sorted {
        if let Some(previous) = merged.last_mut()
            && previous.0 == position
            && first <= previous.2.saturating_add(1)
        {
            previous.2 = previous.2.max(last);
        } else {
            merged.push((position, first, last));
        }
    }
    merged
}

fn plain_manual_break_coverage(group: &Element, limit: u32) -> Option<Vec<(u32, u32, u32)>> {
    if !group.children.iter().all(|node| {
        matches!(node, Node::Element(_))
            || matches!(node, Node::Text(text) if text.trim().is_empty())
    }) {
        return None;
    }
    let mut count = 0;
    let mut spans = Vec::new();
    for element in group.elements() {
        if !element
            .children
            .iter()
            .all(|node| matches!(node, Node::Text(text) if text.trim().is_empty()))
            || !element.attrs.iter().all(|(name, _)| {
                matches!(name.as_str(), "id" | "min" | "max" | "man" | "xmlns")
                    || name.starts_with("xmlns:")
            })
        {
            return None;
        }
        let span = page_break_span(element, group.namespace_uri(), limit)?;
        match element.attr("man").map(str::trim) {
            Some("1" | "true") => spans.push(span),
            None | Some("0" | "false") => (),
            _ => return None,
        }
        count += 1;
    }
    if !group.attrs.iter().all(|(name, value)| {
        if name == "xmlns" || name.starts_with("xmlns:") {
            return true;
        }
        let expected = match name.as_str() {
            "count" => count,
            "manualBreakCount" => spans.len(),
            _ => return false,
        };
        value.trim().parse::<usize>() == Ok(expected)
    }) {
        return None;
    }
    Some(merged_break_spans(spans))
}

fn break_spans(
    positions: &[u32],
    partial: &[PartialPageBreak],
    limit: u32,
) -> std::collections::BTreeSet<(u32, u32, u32)> {
    positions
        .iter()
        .map(|&id| (id, 0, limit - 1))
        .chain(
            partial
                .iter()
                .map(|b| (b.position, b.first - 1, b.last - 1)),
        )
        .collect()
}

pub(crate) fn restore_page_break_xml(root: &mut Element, sheet: &Sheet) -> Result<()> {
    for name in ["rowBreaks", "colBreaks"] {
        match sheet.page_break_xml.get(name) {
            Some(Some(bytes)) => {
                let group = parse_page_break_group(bytes, name)?;
                replace_ordered(root, group);
            }
            Some(None) => root.remove_ns(name, NS),
            None => {}
        }
    }
    Ok(())
}

fn parse_page_break_group(bytes: &[u8], name: &str) -> Result<Element> {
    let group = super::xml::parse(bytes)?;
    if !is_sheet_element(&group, name) {
        return Err("自動復旧した改ページデータが不正です".into());
    }
    Ok(group)
}

pub(crate) fn page_break_group_xml(root: &Element, name: &str) -> Option<Vec<u8>> {
    root.child_ns(name, NS).map(Element::bytes)
}

pub(crate) fn remap_page_breaks(
    root: &mut Element,
    name: &str,
    positions: &[u32],
    partial: &[PartialPageBreak],
    span_limit: u32,
    remap_automatic: bool,
    mut remap: impl FnMut((u32, u32, u32), bool) -> Result<Option<(u32, u32, u32)>>,
) -> Result<bool> {
    let reconciled = patch_page_breaks(root, name, positions, partial, span_limit);
    let Some(mut group) = root.child_ns(name, NS).cloned() else {
        return Ok(reconciled);
    };
    let namespace = group.namespace_uri().map(str::to_owned);
    let mut changed = false;
    let mut moved_spans = std::collections::BTreeSet::new();
    let mut children = Vec::with_capacity(group.children.len());
    for mut child in std::mem::take(&mut group.children) {
        if let Node::Element(element) = &mut child
            && let Some(old @ (id, first, last)) =
                page_break_span(element, namespace.as_deref(), span_limit)
        {
            let manual = manual_break_id(element, namespace.as_deref()).is_some();
            let next = if manual {
                remap(old, positions.contains(&id))?
            } else if remap_automatic {
                // A cached automatic break may disappear at the sheet boundary.
                remap(old, false).ok().flatten()
            } else {
                Some(old)
            };
            let Some(new @ (next_id, next_first, next_last)) = next else {
                changed = true;
                continue;
            };
            changed |= old != new;
            if manual && (old != new || remap_automatic) {
                moved_spans.insert(new);
            }
            if next_id != id {
                element.set("id", &next_id.to_string());
            }
            if next_first != first {
                element.set("min", &next_first.to_string());
            }
            if next_last != last {
                element.set("max", &next_last.to_string());
            }
        }
        children.push(child);
    }
    if changed {
        let mut plain_manual_spans = BTreeSet::new();
        children.retain(|child| {
            let Node::Element(element) = child else {
                return true;
            };
            if !element.children.is_empty()
                || element
                    .attrs
                    .iter()
                    .any(|(name, _)| !matches!(name.as_str(), "id" | "min" | "max" | "man"))
            {
                return true;
            }
            manual_break_span(element, namespace.as_deref(), span_limit)
                .is_none_or(|span| plain_manual_spans.insert(span))
        });
        trim_automatic_page_breaks(
            &mut children,
            namespace.as_deref(),
            span_limit,
            &moved_spans,
        );
        let mut breaks: Vec<_> = children
            .iter()
            .filter_map(|child| match child {
                Node::Element(element) => {
                    page_break_id(element, namespace.as_deref()).map(|id| (id, child.clone()))
                }
                _ => None,
            })
            .collect();
        breaks.sort_by_key(|&(id, _)| id);
        let mut breaks = breaks.into_iter();
        for child in &mut children {
            if matches!(child, Node::Element(element) if page_break_id(element, namespace.as_deref()).is_some())
            {
                *child = breaks.next().unwrap().1;
            }
        }
        group.children = children;
        write_break_group(root, name, group);
    }
    Ok(reconciled || changed)
}

fn patch_page_breaks(
    root: &mut Element,
    name: &str,
    positions: &[u32],
    partial: &[PartialPageBreak],
    limit: u32,
) -> bool {
    let old = root.child_ns(name, NS);
    let desired = break_spans(positions, partial, limit);
    let existing: std::collections::BTreeSet<_> = old
        .into_iter()
        .flat_map(|group| {
            group
                .elements()
                .filter_map(|element| manual_break_span(element, group.namespace_uri(), limit))
        })
        .collect();
    let existing_coverage = merged_break_spans(existing.iter().copied());
    let desired_coverage = merged_break_spans(desired.iter().copied());
    if existing_coverage == desired_coverage {
        return false;
    }
    let unchanged: std::collections::BTreeSet<_> = existing_coverage
        .into_iter()
        .filter(|span| desired_coverage.binary_search(span).is_ok())
        .collect();
    let unchanged_contains = |(id, first, last)| {
        unchanged
            .range(..=(id, first, u32::MAX))
            .next_back()
            .is_some_and(|&(position, _, end)| position == id && last <= end)
    };

    let mut group = old.cloned().unwrap_or_else(|| root.new_child(name));
    let namespace = group.namespace_uri().map(str::to_owned);
    group.children.retain(|node| {
        let Node::Element(element) = node else {
            return true;
        };
        manual_break_span(element, namespace.as_deref(), limit)
            .is_none_or(|span| desired.contains(&span) || unchanged_contains(span))
    });
    let added: std::collections::BTreeSet<_> = desired
        .difference(&existing)
        .copied()
        .filter(|&span| !unchanged_contains(span))
        .collect();
    trim_automatic_page_breaks(&mut group.children, namespace.as_deref(), limit, &added);
    for (id, first, last) in added {
        let index = group
            .children
            .iter()
            .position(|node| {
                matches!(node, Node::Element(element)
                if page_break_id(element, namespace.as_deref()).is_some_and(|other| other > id))
            })
            .unwrap_or(group.children.len());
        let mut overlaps: Vec<_> = old
            .into_iter()
            .flat_map(Element::elements)
            .filter_map(|element| {
                let (position, from, to) = manual_break_span(element, namespace.as_deref(), limit)?;
                (position == id && from <= last && first <= to).then_some((
                    from.max(first),
                    to.min(last),
                    element,
                ))
            })
            .collect();
        let mut fragments = Vec::new();
        let common_source = overlaps
            .first()
            .map(|&(_, _, element)| element)
            .filter(|source| {
                if overlaps.len() == 1 {
                    return true;
                }
                let metadata = |element: &Element| {
                    let mut element = element.clone();
                    for name in ["id", "min", "max", "man"] {
                        element.remove_attribute(name);
                    }
                    element.bytes()
                };
                let source_metadata = metadata(source);
                overlaps.iter().skip(1).all(|&(_, _, other)| {
                    super::xml::same_markup_ignoring_redundant_bindings(
                        &source_metadata,
                        &metadata(other),
                    )
                })
            });
        if common_source.is_some() || overlaps.is_empty() {
            fragments.push((first, last, common_source));
        } else {
            overlaps.sort_by_key(|&(from, to, _)| (from, to));
            let mut cursor = first;
            for (from, to, source) in overlaps {
                if cursor < from {
                    fragments.push((cursor, from - 1, None));
                }
                fragments.push((from, to, Some(source)));
                cursor = cursor.max(to + 1);
            }
            if cursor <= last {
                fragments.push((cursor, last, None));
            }
        }
        let nodes: Vec<_> = fragments
            .into_iter()
            .map(|(first, last, source)| {
                let mut element = source.cloned().unwrap_or_else(|| {
                    group
                        .new_child("brk")
                        .with("id", &id.to_string())
                        .with("man", "1")
                });
                element.set("min", &first.to_string());
                element.set("max", &last.to_string());
                Node::Element(element)
            })
            .collect();
        group.children.splice(index..index, nodes);
    }
    write_break_group(root, name, group);
    true
}

#[test]
fn joining_manual_break_spans_preserves_distinct_metadata_by_span() {
    for right in ["shared", "different"] {
        let mut root = super::xml::parse(
            format!(r#"<worksheet xmlns="{NS}" xmlns:e="urn:example"><rowBreaks><brk id="5" min="0" max="2" man="1" e:tag="shared"/><brk id="5" min="4" max="8" man="true" e:tag="{right}"/></rowBreaks></worksheet>"#).as_bytes(),
        )
        .unwrap();
        assert!(patch_page_breaks(
            &mut root,
            "rowBreaks",
            &[],
            &[PartialPageBreak {
                position: 5,
                first: 1,
                last: 9
            }],
            16_384,
        ));
        let group = root.child("rowBreaks").unwrap();
        let spans: Vec<_> = group
            .elements()
            .map(|element| {
                (
                    element.attr("min").unwrap(),
                    element.attr("max").unwrap(),
                    element.attr("e:tag"),
                )
            })
            .collect();
        if right == "shared" {
            assert_eq!(group.attr("manualBreakCount"), Some("1"));
            assert_eq!(spans, [("0", "8", Some("shared"))]);
        } else {
            assert_eq!(group.attr("manualBreakCount"), Some("3"));
            assert_eq!(
                spans,
                [
                    ("0", "2", Some("shared")),
                    ("3", "3", None),
                    ("4", "8", Some("different"))
                ]
            );
        }
        assert_eq!(
            merged_break_spans(group.elements().filter_map(|element| manual_break_span(
                element,
                Some(NS),
                16_384
            ))),
            [(5, 0, 8)]
        );
    }
}

#[test]
fn widening_a_manual_break_preserves_metadata_and_trims_covered_automatic_spans() {
    let mut root = super::xml::parse(
        format!(r#"<worksheet xmlns="{NS}" xmlns:e="urn:example"><rowBreaks><brk id="5" min="3" max="4" man="1" e:tag="manual"/><brk id="5" min="0" max="2" e:tag="left"/><brk id="5" min="5" max="8" e:tag="right"/></rowBreaks></worksheet>"#).as_bytes(),
    )
    .unwrap();
    assert!(patch_page_breaks(
        &mut root,
        "rowBreaks",
        &[],
        &[PartialPageBreak {
            position: 5,
            first: 3,
            last: 7
        }],
        16_384,
    ));
    let group = root.child("rowBreaks").unwrap();
    let spans: BTreeMap<_, _> = group
        .elements()
        .map(|element| {
            (
                element.attr("e:tag").unwrap(),
                (element.attr("min"), element.attr("max")),
            )
        })
        .collect();
    assert_eq!(spans["manual"], (Some("2"), Some("6")));
    assert_eq!(spans["left"], (Some("0"), Some("1")));
    assert_eq!(spans["right"], (Some("7"), Some("8")));
    assert_eq!(group.attr("manualBreakCount"), Some("1"));
}

#[test]
fn shortening_a_manual_break_preserves_its_metadata() {
    let mut root = super::xml::parse(
        format!(r#"<worksheet xmlns="{NS}" xmlns:e="urn:example"><rowBreaks><brk id="5" min="0" max="8" man="true" e:tag="retained"/></rowBreaks></worksheet>"#).as_bytes(),
    )
    .unwrap();
    assert!(patch_page_breaks(
        &mut root,
        "rowBreaks",
        &[],
        &[PartialPageBreak {
            position: 5,
            first: 3,
            last: 6
        }],
        16_384,
    ));
    let group = root.child("rowBreaks").unwrap();
    let shortened = group.child("brk").unwrap();
    assert_eq!(group.attr("manualBreakCount"), Some("1"));
    assert_eq!(shortened.attr("min"), Some("2"));
    assert_eq!(shortened.attr("max"), Some("5"));
    assert_eq!(shortened.attr("e:tag"), Some("retained"));
}

#[test]
fn removing_a_manual_break_preserves_automatic_breaks_elsewhere() {
    let mut root = super::xml::parse(
        format!(
            r#"<worksheet xmlns="{NS}"><rowBreaks count="3" manualBreakCount="2"><brk id="2" min="0" max="2" man="1"/><brk id="2" min="0" max="5"/><brk id="6" min="0" max="2" man="1"/></rowBreaks></worksheet>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let original = root
        .child("rowBreaks")
        .unwrap()
        .elements()
        .nth(1)
        .unwrap()
        .clone();
    assert!(patch_page_breaks(
        &mut root,
        "rowBreaks",
        &[],
        &[PartialPageBreak {
            position: 2,
            first: 1,
            last: 3
        }],
        16_384,
    ));
    let group = root.child("rowBreaks").unwrap();
    assert_eq!(group.attr("count"), Some("2"));
    assert_eq!(group.attr("manualBreakCount"), Some("1"));
    let preserved = group.elements().nth(1).unwrap();
    assert_eq!(preserved.attr("id"), original.attr("id"));
    assert_eq!(preserved.attr("min"), original.attr("min"));
    assert_eq!(preserved.attr("max"), original.attr("max"));
    assert_eq!(preserved.attr("man"), original.attr("man"));
}

fn write_break_group(root: &mut Element, name: &str, mut group: Element) {
    let namespace = group.namespace_uri().map(str::to_owned);
    let count = group
        .elements()
        .filter(|element| {
            element.local() == "brk" && element.namespace_uri() == namespace.as_deref()
        })
        .count();
    let manual = group
        .elements()
        .filter(|element| manual_break_id(element, namespace.as_deref()).is_some())
        .count();
    if group.children.is_empty()
        && group
            .attrs
            .iter()
            .all(|(name, _)| matches!(name.as_str(), "count" | "manualBreakCount"))
    {
        root.remove_ns(name, NS);
    } else {
        group.set("count", &count.to_string());
        group.set("manualBreakCount", &manual.to_string());
        replace_ordered(root, group);
    }
}

pub(crate) fn replace_ordered(root: &mut Element, e: Element) {
    let order = [
        "sheetPr",
        "dimension",
        "sheetViews",
        "sheetFormatPr",
        "cols",
        "sheetData",
        "sheetCalcPr",
        "sheetProtection",
        "protectedRanges",
        "scenarios",
        "autoFilter",
        "sortState",
        "dataConsolidate",
        "customSheetViews",
        "mergeCells",
        "phoneticPr",
        "conditionalFormatting",
        "dataValidations",
        "hyperlinks",
        "printOptions",
        "pageMargins",
        "pageSetup",
        "headerFooter",
        "rowBreaks",
        "colBreaks",
        "customProperties",
        "cellWatches",
        "ignoredErrors",
        "smartTags",
        "drawing",
        "legacyDrawing",
        "legacyDrawingHF",
        "drawingHF",
        "picture",
        "oleObjects",
        "controls",
        "webPublishItems",
        "tableParts",
        "extLst",
    ];
    let rank = |name: &str| order.iter().position(|n| *n == name).unwrap_or(99);
    fn vocabulary(child: &Element) -> Option<&str> {
        child
            .namespace_uri()
            .or_else(|| child.inherits_parent_vocabulary().then_some(NS))
    }
    let same_vocabulary = |child: &Element| vocabulary(child) == vocabulary(&e);
    root.children.retain(|node| {
        !matches!(node, Node::Element(child) if same_vocabulary(child) && child.local() == e.local())
    });
    let pos = root
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(child)
                if same_vocabulary(child) && rank(child.local()) > rank(e.local()))
        })
        .unwrap_or(root.children.len());
    root.children.insert(pos, Node::Element(e));
}

#[test]
fn replacing_print_settings_respects_only_spreadsheet_element_order() {
    let mut worksheet = super::xml::parse(
        format!(
            r#"<s:worksheet xmlns:s="{NS}" xmlns:e="urn:test"><e:headerFooter keep="yes"/><dimension keep="yes"/><s:dimension ref="A1"/><s:sheetData/><s:pageSetup/><s:headerFooter/><s:rowBreaks/></s:worksheet>"#
        )
        .as_bytes(),
    )
    .unwrap();
    replace_ordered(
        &mut worksheet,
        Element::new("dimension").with("ref", "A1:B2"),
    );
    patch_header_footer(
        &mut worksheet,
        &PrintSettings {
            header: "&C印刷".into(),
            ..PrintSettings::default()
        },
    );

    let worksheet = super::xml::parse(&worksheet.bytes()).unwrap();
    let native: Vec<_> = worksheet
        .elements()
        .filter(|e| e.namespace_uri() == Some(NS))
        .map(Element::local)
        .collect();
    assert_eq!(
        native,
        [
            "dimension",
            "sheetData",
            "pageSetup",
            "headerFooter",
            "rowBreaks"
        ]
    );
    assert_eq!(
        worksheet.child_ns("dimension", NS).unwrap().attr("ref"),
        Some("A1:B2")
    );
    assert_eq!(
        worksheet
            .child_ns("headerFooter", "urn:test")
            .unwrap()
            .attr("keep"),
        Some("yes")
    );
    assert!(worksheet.elements().any(|e| e.namespace_uri().is_none()
        && e.local() == "dimension"
        && e.attr("keep") == Some("yes")));
}

fn default_style_id(
    styles: &mut Element,
    style: &Style,
    old: Option<&str>,
    colors: &super::colors::WorkbookColors,
    cache: &mut BTreeMap<String, usize>,
) -> Result<usize> {
    let original = old.map(|id| read_style(Some(styles), Some(id), colors));
    if original.as_ref() == Some(style)
        && let Some(id) = old.and_then(|id| id.parse::<usize>().ok())
    {
        return Ok(id);
    }
    let key = serde_json::to_string(&(style, old)).map_err(|e| e.to_string())?;
    if let Some(id) = cache.get(&key) {
        return Ok(*id);
    }
    let id = append_style(
        styles,
        &Cell {
            style: style.clone(),
            source_style: old.map(str::to_string),
            original_style: original,
            ..Default::default()
        },
        old.is_some(),
    )?;
    cache.insert(key, id);
    Ok(id)
}

#[test]
fn fixed_arrays_recalculate_sparse_rectangles_and_typed_dependents() {
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let xml = format!(r#"<worksheet xmlns="{NS}"><sheetData>
      <row r="1"><c r="A1"><v>3</v></c><c r="B1"><v>4</v></c>
        <c r="C1"><f t="array" ref="C1:D2" ca="1">A1:B2*10</f><v>999</v></c>
        <c r="E1"><f>SUM(C1:D2)</f><v>0</v></c>
        <c r="F1"><f t="array" ref="F1:F2">A1:A2&gt;4</f><v>0</v></c>
        <c r="G1"><f t="array" ref="G1:G2">_xlfn.WXELEFUTURE(A1:A2)</f><v>77</v></c>
        <c r="H1"><f t="array" ref="H1:H1048576">A1:A1048576*2</f><v>9</v></c></row>
      <row r="2"><c r="A2"><v>5</v></c><c r="B2"><v>6</v></c>
        <c r="D2"><v>999</v></c><c r="G2"><v>88</v></c></row>
      </sheetData></worksheet>"#);
    package.parts.insert(part.into(), xml.into_bytes());
    let mut doc = read(package).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    assert_eq!(sheets[0].cells["E1"].value, "180");
    sheets[0].ensure_cell(2, 2).input = "10".into();
    doc.recalculate();
    let saved = write(&doc).unwrap();
    let xml = saved.get(part).unwrap();
    let cells = index_source_cells(xml.child_ns("sheetData", NS));
    assert_eq!(cells["C1"].child_ns("f", NS).unwrap().attr("ca"), Some("1"));
    assert_eq!(cells["C1"].child_ns("v", NS).unwrap().text(), "30");
    assert_eq!(cells["D2"].child_ns("v", NS).unwrap().text(), "100");
    assert_eq!(cells["E1"].child_ns("v", NS).unwrap().text(), "220");
    assert_eq!(cells["F2"].attr("t"), Some("b"));
    assert_eq!(cells["F2"].child_ns("v", NS).unwrap().text(), "1");
    assert_eq!(cells["G1"].child_ns("v", NS).unwrap().text(), "77");
    assert_eq!(cells["H1"].child_ns("v", NS).unwrap().text(), "9");
    assert!(!cells.contains_key("H2"));
    let mut reopened = read(saved).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else { unreachable!() };
    assert_eq!(sheets[0].cells["D2"].input, "100");
    assert_eq!(sheets[0].cells["E1"].value, "220");
    assert_eq!(sheets[0].cells["F1"].value, "FALSE");
    assert_eq!(sheets[0].cells["G2"].value, "88");
}

#[test]
fn multi_cell_formula_results_allow_style_changes_but_reject_partial_overwrites() {
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let xml = format!(r#"<worksheet xmlns="{NS}"><sheetData>
        <row r="1"><c r="A1"><f t="array" ref="A1:A3">B1:B3*2</f><v>20</v></c>
        <c r="B1"><v>10</v></c>
        <c r="C1"><f t="dataTable" ref="C1:C2" r1="B1"/><v>50</v></c>
        <c r="D1"><f>SUM(A1:A3,C1:C2)</f><v>0</v></c></row>
        <row r="2"><c r="A2"><v>30</v></c><c r="C2"><v>70</v></c></row>
        </sheetData></worksheet>"#);
    package.parts.insert(part.into(), xml.into_bytes());
    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    for col in [1, 3] {
        sheets[0].ensure_cell(1, col).style.bold = true;
    }
    sheets[0].ensure_cell(2, 1).style.italic = true;
    doc.recalculate();
    let saved = write(&doc).unwrap();
    let mut reopened = read(saved).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else { unreachable!() };
    let sheet = &sheets[0];
    assert_eq!(sheet.cells["D1"].value, "140");
    assert_eq!(sheet.cells["A2"].value, "0");
    assert_eq!(sheet.cells["A3"].value, "0");
    assert_eq!(sheet.result_ranges["A1"], (1, 1, 3, 1));
    assert_eq!(sheet.result_ranges["C1"], (1, 3, 2, 3));
    assert!(sheet.cells["A1"].style.bold && sheet.cells["C1"].style.bold);
    assert!(sheet.cells["A2"].style.italic);
    for (row, col) in [(1, 1), (2, 1), (3, 1), (1, 3), (2, 3)] {
        let mut edited = reopened.clone();
        let Content::Sheets(sheets) = &mut edited.content else { unreachable!() };
        sheets[0].ensure_cell(row, col).input = "123".into();
        assert!(write(&edited).err().unwrap().contains("配列数式"));
    }
    let Content::Sheets(sheets) = &mut reopened.content else { unreachable!() };
    sheets[0].cells.remove("C2");
    assert!(write(&reopened).err().unwrap().contains("データテーブル"));
}

#[test]
fn future_functions_keep_typed_results_and_dependent_totals_across_edits() {
    assert!(needs_saved_result("=IFERROR(_xlfn._xlws.WXELEFUTURE(A1),0)"));
    assert!(!needs_saved_result("=_xlfn.IFNA(A1,0)"));
    assert!(!needs_saved_result(r#"="_xlfn.WXELEFUTURE(A1)""#));
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let xml = format!(r#"<worksheet xmlns="{NS}"><sheetData><row r="1">
      <c r="A1"><f ca="1">_xlfn.WXELEFUTURE(B1)</f><v>120.00</v></c>
      <c r="B1"><v>2</v></c>
      <c r="C1"><f>A1*B1</f><v>240</v></c>
      <c r="D1" t="str"><f>_xludf.TEST(B1)</f><v>=東京😀</v></c>
      <c r="E1" t="b"><f>_xlfn.WXELEFUTURE(B1)</f><v>1</v></c>
      <c r="F1"><f>_xlfn.WXELEFUTURE(B1)</f></c>
      <c r="G1"><f>_xlfn.IFNA(B1,0)</f><v>2</v></c>
      </row></sheetData></worksheet>"#);
    package.parts.insert(part.into(), xml.into_bytes());
    let mut doc = read(package).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).style.bold = true;
    sheets[0].ensure_cell(1, 2).input = "3".into();
    doc.recalculate();
    doc.recalculate();
    assert_eq!(doc.warnings.iter().filter(|w| w.contains("保存値を使用 3 件、値なし 1 件")).count(), 1);
    let package = write(&doc).unwrap();
    let sheet = package.get(part).unwrap();
    let row = sheet.child_ns("sheetData", NS).unwrap().child_ns("row", NS).unwrap();
    let cells: Vec<_> = row.elements().collect();
    assert_eq!(cells[0].child_ns("f", NS).unwrap().attr("ca"), Some("1"));
    assert_eq!(cells[0].child_ns("v", NS).unwrap().text(), "120.00");
    assert!(cells[5].child_ns("v", NS).is_none());
    let mut reopened = read(package).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &mut reopened.content else { unreachable!() };
    let cells = &sheets[0].cells;
    assert!(cells["A1"].style.bold);
    assert_eq!(cells["A1"].input, "=_xlfn.WXELEFUTURE(B1)");
    assert_eq!(cells["C1"].value, "360");
    assert_eq!(cells["D1"].value, "=東京😀");
    assert_eq!(cells["E1"].value, "TRUE");
    assert_eq!(cells["G1"].value, "3");
    sheets[0].ensure_cell(1, 1).input = "=B1+1".into();
    reopened.recalculate();
    let mut changed = read(write(&reopened).unwrap()).unwrap();
    changed.recalculate();
    let Content::Sheets(sheets) = &changed.content else { unreachable!() };
    assert_eq!(sheets[0].cells["C1"].value, "12");
}

#[test]
fn external_cell_links_keep_offline_values_and_recalculate_local_dependents() {
    let mut package = write(&Document::new(Kind::Spreadsheet)).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let xml = format!(r#"<worksheet xmlns="{NS}"><sheetData>
        <row r="1">
          <c r="A1"><f t="shared" si="1" ref="A1:A2">[1]Sales!$D4</f><v>180</v></c>
          <c r="B1"><v>2</v></c>
          <c r="C1"><f>SUM(A1:A2)*B1</f><v>0</v></c>
          <c r="D1" t="str"><f>'[2]支店 1'!A1</f><v>=東京</v></c>
          <c r="E1"><f>[1]Sales!F1</f></c>
          <c r="F1" t="b"><f>[1]Sales!G1</f><v>1</v></c>
        </row>
        <row r="2"><c r="A2"><f t="shared" si="1"/><v>220</v></c></row>
        </sheetData></worksheet>"#);
    package.parts.insert(part.into(), xml.into_bytes());
    let mut doc = read(package).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let cells = &sheets[0].cells;
    assert_eq!(cells["A2"].input, "=[1]Sales!$D5");
    assert_eq!(cells["C1"].value, "800");
    assert_eq!(cells["D1"].value, "=東京");
    assert_eq!(cells["E1"].value, "#REF!");
    assert_eq!(cells["E1"].value_type, 16);
    assert_eq!(cells["F1"].value, "TRUE");
    sheets[0].ensure_cell(1, 2).input = "3".into();
    doc.recalculate();
    assert_eq!(doc.warnings.iter().filter(|w| w.starts_with("外部ブック参照: ")).count(), 1);
    let saved = write(&doc).unwrap();
    let root = saved.get(part).unwrap();
    let first = root.child_ns("sheetData", NS).unwrap().child_ns("row", NS).unwrap();
    let cell = |addr: &str| first.elements().find(|c| c.attr("r") == Some(addr)).unwrap();
    assert_eq!(cell("A1").child_ns("v", NS).unwrap().text(), "180");
    assert_eq!(cell("C1").child_ns("v", NS).unwrap().text(), "1200");
    assert!(cell("E1").child_ns("v", NS).is_none());
    let mut reopened = read(saved).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).input = "20".into();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else { unreachable!() };
    assert_eq!(sheets[0].cells["C1"].value, "720");
    for local in ["[0]Sales!D4", "[1]Sales!D4+B2", "'明細'!D4", "Table[A1]", "[1]Sales!D4:D8"] {
        assert!(external_cell_operand(local).is_none());
    }
}
