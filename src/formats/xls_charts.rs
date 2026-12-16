//! BIFF8 embedded charts. Decode MS-XLS records into the shared chart model;
//! OOXML here is an internal representation, not a foreign conversion engine.
use super::{
    Element, Node, Package,
    xls_print::{next, word},
    xls_print_names::ChartReferences,
};
use crate::{Result, date_format::DateSystem, model::*};
use chrono::Datelike;
use std::collections::BTreeMap;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const TICK_MARKS: [&str; 4] = ["none", "in", "out", "cross"];
const STACKED_TICK_ROTATION: i16 = 255;
const TICK_LABELS: [&str; 4] = ["none", "low", "high", "nextTo"];
type Records<'a> = Vec<(u16, &'a [u8])>;

fn axis_tick_settings(axis: &Element) -> Option<[u8; 3]> {
    let mut configured = false;
    let settings = [
        ("majorTickMark", &TICK_MARKS, 0),
        ("minorTickMark", &TICK_MARKS, 0),
        ("tickLblPos", &TICK_LABELS, 3),
    ]
    .map(|(name, choices, default)| {
        let Some(value) = axis.child_ns(name, C).and_then(|node| node.attr("val")) else {
            return default;
        };
        configured = true;
        choices
            .iter()
            .position(|&choice| choice == value.trim())
            .map_or(default, |index| index as u8)
    });
    configured.then_some(settings)
}

fn chart_cell_reference(
    references: &ChartReferences,
    tokens: &[u8],
    sheet: &str,
) -> Result<String> {
    let formula = references.formula(tokens, sheet)?;
    let (_, (top, left, bottom, right)) = super::charts::qualified_chart_area(&formula)
        .ok_or("XLS グラフの文字列の参照先を読み込めません")?;
    if (top, left) != (bottom, right) {
        return Err("XLS グラフの文字列が複数セルを参照しています".into());
    }
    Ok(formula)
}

fn words(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

const CHART_LABEL_LAYOUT: u16 = 0x089d;
const AXIS_TITLE_OFFSET: &str = "urn:wxele:xls-axis-title-offset:1";

fn axis_title_offset(extension: &Element) -> Option<[i16; 2]> {
    if extension.namespace_uri() != Some(C)
        || extension.local() != "ext"
        || extension.attr("uri") != Some(AXIS_TITLE_OFFSET)
    {
        return None;
    }
    let offset = extension.child_ns("offset", AXIS_TITLE_OFFSET)?;
    Some([
        offset.attr("x")?.parse().ok()?,
        offset.attr("y")?.parse().ok()?,
    ])
}

pub(crate) fn chart_axis_title_offsets(chart: &Chart) -> [[i16; 2]; 2] {
    let Some(bytes) = chart.source_xml.as_ref() else {
        return [[0; 2]; 2];
    };
    if !bytes
        .windows(AXIS_TITLE_OFFSET.len())
        .any(|window| window == AXIS_TITLE_OFFSET.as_bytes())
    {
        return [[0; 2]; 2];
    }
    let Ok(xml) = super::xml::parse(bytes) else {
        return [[0; 2]; 2];
    };
    let Some(plot) = xml
        .child_ns("chart", C)
        .and_then(|chart| chart.child_ns("plotArea", C))
    else {
        return [[0; 2]; 2];
    };
    let Some(group) = plot
        .elements()
        .find(|child| child.namespace_uri() == Some(C) && child.local().ends_with("Chart"))
    else {
        return [[0; 2]; 2];
    };
    [false, true].map(|value| read_axis_title_offset(plot, group, value))
}

fn read_axis_title_offset(plot: &Element, group: &Element, value: bool) -> [i16; 2] {
    super::charts::chart_axis(Some(plot), group, value)
        .and_then(|axis| axis.child_ns("title", C))
        .and_then(|title| title.child_ns("extLst", C))
        .and_then(|extensions| extensions.elements().find_map(axis_title_offset))
        .unwrap_or_default()
}

pub(super) fn remove_axis_title_offset(title: &mut Element) {
    if let Some(extensions) = title.child_ns_mut("extLst", C) {
        extensions.children.retain(
            |node| !matches!(node, Node::Element(element) if axis_title_offset(element).is_some()),
        );
        if extensions.children.is_empty() {
            title.remove_ns("extLst", C);
        }
    }
}

fn append_axis_title_offset(title: &mut Element, [x, y]: [i16; 2]) {
    if [x, y] == [0; 2] {
        return;
    }
    let mut extensions = title.new_child("extLst");
    let mut extension = extensions.new_child("ext").with("uri", AXIS_TITLE_OFFSET);
    extension.push(
        Element::new("wxele:offset")
            .with("xmlns:wxele", AXIS_TITLE_OFFSET)
            .with("x", &x.to_string())
            .with("y", &y.to_string()),
    );
    extensions.push(extension);
    title.push(extensions);
}

fn title_layout_checksum([x, y]: [i16; 2], default_position: bool) -> u32 {
    (i32::from(x) ^ i32::from(y)) as u32 ^ u32::from(default_position)
}

fn write_chart_future_header(out: &mut Vec<u8>) {
    use super::legacy::record;
    record(
        0x0850,
        &words(&[
            0x0850, 0, 0x0c0c, 4, 0x0850, 0x085a, 0x0861, 0x0861, 0x086a, 0x086b, 0x089d, 0x08a6,
        ]),
        out,
    );
    record(0x0852, &words(&[0x0852, 0, 0x000d, 0, 0, 0]), out);
}

fn write_title_layout(
    out: &mut Vec<u8>,
    position: [Option<ChartTitleCoordinate>; 2],
    offset: [i16; 2],
    axis: Option<u16>,
) {
    use super::legacy::record;
    let (context, instance) = axis.map_or((0, 0), |axis| (4, axis));
    record(0x0852, &words(&[0x0852, 0, 2, context, instance, 0]), out);
    write_attached_label_layout(out, position, title_layout_checksum(offset, false));
    record(0x0853, &words(&[0x0853, 0, 2, 0, 0, 0]), out);
}

fn write_attached_label_layout(
    out: &mut Vec<u8>,
    position: [Option<ChartTitleCoordinate>; 2],
    checksum: u32,
) {
    use super::legacy::record;
    let mut layout = [0; 60];
    layout[..2].copy_from_slice(&CHART_LABEL_LAYOUT.to_le_bytes());
    layout[12..16].copy_from_slice(&checksum.to_le_bytes());
    for (index, coordinate) in position.into_iter().enumerate() {
        if let Some(coordinate) = coordinate {
            layout[18 + 2 * index] = if coordinate.edge { 2 } else { 1 };
            let offset = 26 + 8 * index;
            let value = f64::from(coordinate.millionths) / 1_000_000.;
            layout[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
    }
    record(CHART_LABEL_LAYOUT, &layout, out);
}

fn title_layout_supported(layout: &Element) -> bool {
    layout.elements().all(|child| {
        child.namespace_uri() == Some(C)
            && child.local() == "manualLayout"
            && child.elements().all(|field| {
                field.namespace_uri() == Some(C)
                    && matches!(field.local(), "xMode" | "yMode" | "x" | "y")
            })
    })
}

fn read_title_layout(data: &[u8], checksum: u32) -> Option<[Option<ChartTitleCoordinate>; 2]> {
    if data.len() != 60
        || word(data, 0).ok()? != CHART_LABEL_LAYOUT
        || u32::from_le_bytes(data[12..16].try_into().ok()?) != checksum
    {
        return None;
    }
    let mut position = [None; 2];
    for (index, coordinate) in position.iter_mut().enumerate() {
        let mode = word(data, 18 + 2 * index).ok()?;
        if mode == 0 {
            continue;
        }
        let offset = 26 + 8 * index;
        let value = f64::from_le_bytes(data[offset..offset + 8].try_into().ok()?);
        let range = match mode {
            1 => -1.0..=1.0,
            2 => 0.0..=1.0,
            _ => return None,
        };
        if !range.contains(&value) {
            return None;
        }
        *coordinate = Some(ChartTitleCoordinate {
            edge: mode == 2,
            millionths: (value * 1_000_000.).round() as i32,
        });
    }
    Some(position)
}

fn append_title_layout(title: &mut Element, position: [Option<ChartTitleCoordinate>; 2]) {
    if position.iter().all(Option::is_none) {
        return;
    }
    let mut layout = title.new_child("layout");
    let mut manual = layout.new_child("manualLayout");
    for (name, coordinate) in ["xMode", "yMode"].into_iter().zip(position) {
        if let Some(coordinate) = coordinate {
            let mode = if coordinate.edge { "edge" } else { "factor" };
            manual.push(manual.new_child(name).with("val", mode));
        }
    }
    for (name, coordinate) in ["x", "y"].into_iter().zip(position) {
        if let Some(coordinate) = coordinate {
            let value = f64::from(coordinate.millionths) / 1_000_000.;
            manual.push(manual.new_child(name).with("val", &value.to_string()));
        }
    }
    layout.push(manual);
    title.push(layout);
}

fn simple_title_properties(node: &Element, style: &PieLabelTextStyle) -> bool {
    simple_text_properties(node, style, false)
}

fn simple_text_properties(node: &Element, style: &PieLabelTextStyle, axis: bool) -> bool {
    let (attributes, children): (&[&str], &[&str]) = match node.local() {
        "txPr" => (&[], &["bodyPr", "lstStyle", "p"]),
        "p" => (&[], &["pPr", "endParaRPr"]),
        "pPr" => (&[], &["defRPr"]),
        "defRPr" | "endParaRPr" => (&["sz", "b", "i"], &["solidFill", "latin", "ea", "cs"]),
        "solidFill" => (&[], &["srgbClr"]),
        "srgbClr" => (&["val"], &[]),
        "latin" | "ea" | "cs" if node.attr("typeface") == Some(&style.font) => (&["typeface"], &[]),
        "bodyPr" if axis => (&["rot", "vert"], &[]),
        "bodyPr" | "lstStyle" => (&[], &[]),
        _ => return false,
    };
    node.attrs.iter().all(|(name, _)| {
        name == "xmlns" || name.starts_with("xmlns:") || attributes.contains(&name.as_str())
    }) && node.elements().all(|child| {
        child.namespace_uri() == Some(A)
            && children.contains(&child.local())
            && simple_text_properties(child, style, axis)
    })
}

fn tick_rotation(data: &[u8]) -> Option<i16> {
    let flags = word(data, 24).ok()?;
    if flags & 0x20 != 0 {
        return None;
    }
    // BIFF angles count counterclockwise first, while DrawingML uses clockwise.
    match (flags >> 2) & 7 {
        0 => match word(data, 28).ok()? {
            angle @ 0..=90 => Some(-(angle as i16)),
            angle @ 91..=180 => Some(angle as i16 - 90),
            255 => Some(STACKED_TICK_ROTATION),
            _ => None,
        },
        1 => Some(STACKED_TICK_ROTATION),
        2 => Some(-90),
        3 => Some(90),
        _ => None,
    }
}

fn axis_rotation_for_write(properties: Option<&Element>) -> Result<Option<i16>> {
    let Some(body) = properties.and_then(|tx| tx.child_ns("bodyPr", A)) else {
        return Ok(None);
    };
    let unsupported = "グラフ軸のこの文字方向・角度を保持するには XLSX で保存してください";
    let direction = match body.attr("vert").map(str::trim) {
        None | Some("horz") => 0,
        Some("vert") => 90,
        Some("vert270") => -90,
        Some("wordArtVert") => return Ok(Some(STACKED_TICK_ROTATION)),
        _ => return Err(unsupported.into()),
    };
    let rotation = match body.attr("rot") {
        Some(value) => value.trim().parse::<i32>().map_err(|_| unsupported)?,
        None if direction == 0 => return Ok(None),
        None => 0,
    };
    if !(-5_400_000..=5_400_000).contains(&rotation) || rotation % 60_000 != 0 {
        return Err(unsupported.into());
    }
    let degrees = direction + rotation / 60_000;
    if !(-90..=90).contains(&degrees) {
        return Err(unsupported.into());
    }
    Ok(Some(degrees as i16))
}

fn literal_chart_title(text: &str) -> Result<Element> {
    let mut title = super::xml::parse(format!("<c:title xmlns:c=\"{C}\" xmlns:a=\"{A}\"><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t/></a:r></a:p></c:rich></c:tx></c:title>").as_bytes())?;
    title
        .child_mut("tx")
        .unwrap()
        .child_mut("rich")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("r")
        .unwrap()
        .child_mut("t")
        .unwrap()
        .children
        .push(Node::Text(text.to_owned()));
    Ok(title)
}

fn write_source(
    out: &mut Vec<u8>,
    kind: u8,
    formula: Option<&str>,
    sheets: &[Sheet],
    compiler: &mut super::xls_formula::Compiler,
) -> Result<()> {
    write_chart_reference(out, kind, formula, sheets, compiler, (true, 0))
}

fn write_chart_reference(
    out: &mut Vec<u8>,
    kind: u8,
    formula: Option<&str>,
    sheets: &[Sheet],
    compiler: &mut super::xls_formula::Compiler,
    (source_linked, format): (bool, u16),
) -> Result<()> {
    let mut data = vec![kind, 1];
    data.extend(words(&[u16::from(!source_linked), format]));
    let tokens = if let Some(formula) = formula {
        let (name, area) = super::charts::qualified_chart_area(formula)
            .ok_or("XLS グラフにはシート名付きのセル範囲が必要です")?;
        let (top, left, bottom, right) = area;
        if (top != bottom && left != right) || (kind == 0 && (top, left) != (bottom, right)) {
            return Err(
                "XLS グラフの系列参照は1行または1列、系列名は1セルで指定してください".into(),
            );
        }
        let sheet = sheets
            .iter()
            .position(|sheet| sheet_names_match(&sheet.name, &name))
            .ok_or("XLS グラフの参照先シートがありません")?;
        data[1] = 2;
        let area_tokens = compiler.absolute_area_tokens(sheet, area)?;
        if kind == 0 {
            // Name and title links are PtgRef3d, even though a one-cell
            // PtgArea3d resolves to the same cell.
            let mut cell = vec![0x3a];
            cell.extend_from_slice(&area_tokens[1..5]);
            cell.extend_from_slice(&area_tokens[7..9]);
            cell
        } else {
            area_tokens
        }
    } else {
        Vec::new()
    };
    data.extend((tokens.len() as u16).to_le_bytes());
    data.extend(tokens);
    super::legacy::record(0x1051, &data, out);
    Ok(())
}

fn write_series_text(out: &mut Vec<u8>, text: &str) -> Result<()> {
    let count = u8::try_from(text.encode_utf16().count())
        .map_err(|_| "XLS グラフの文字列はUTF-16で255単位までです")?;
    let mut data = vec![0, 0, count, 1];
    data.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    super::legacy::record(0x100d, &data, out);
    Ok(())
}

fn write_cache_point(
    out: &mut Vec<u8>,
    row: u16,
    series: u16,
    value: &str,
    numeric: bool,
) -> Result<()> {
    use super::legacy::{error_code, record};
    if value.is_empty() {
        return Ok(());
    }
    let mut data: Vec<u8> = [row, series, 0]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    let kind = if numeric {
        if let Some(code) = error_code(value) {
            data.extend([code, 1]);
            0x0205
        } else {
            let number = value
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or("XLS グラフの数値が不正です")?;
            data.extend(number.to_le_bytes());
            0x0203
        }
    } else {
        let count = value.encode_utf16().count();
        if count > (8224 - 9) / 2 {
            return Err("XLS グラフの項目が長すぎます".into());
        }
        data.extend((count as u16).to_le_bytes());
        data.push(1);
        data.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        0x0204
    };
    record(kind, &data, out);
    Ok(())
}

const PIE_LABEL_OPTIONS: [(&str, u16); 5] = [
    ("showVal", 0x01),
    ("showCatName", 0x10),
    ("showSerName", 0x40),
    ("showPercent", 0x02),
    ("showBubbleSize", 0x20),
];

fn pie_label_flags(labels: &Element, mut flags: u16, kind: &str) -> Result<u16> {
    for option in labels.elements() {
        let enabled = super::charts::chart_boolean_enabled(option);
        if let Some((_, mask)) = PIE_LABEL_OPTIONS
            .iter()
            .find(|(name, _)| option.local() == *name)
        {
            if enabled && *mask == 0x20 && kind != "bubbleChart" {
                return Err("バブルサイズを指定したデータラベルは XLSX で保存してください".into());
            }
            if enabled && *mask == 2 && !matches!(kind, "pieChart" | "doughnutChart") {
                return Err("割合を指定したデータラベルは XLSX で保存してください".into());
            }
            flags = (flags & !mask) | if enabled { *mask } else { 0 };
        } else if !(option.local() == "showLegendKey"
            || option.namespace_uri() == Some(C) && option.local() == "delete" && !enabled
            || option.local() == "showLeaderLines" && !enabled
            || labels.local() == "dLbls"
                && matches!(kind, "pieChart" | "doughnutChart")
                && matches!(option.local(), "showLeaderLines" | "leaderLines")
            || option.local() == "dLblPos" && pie_label_position(labels, kind)?.is_some()
            || matches!(option.local(), "separator" | "txPr" | "spPr" | "numFmt")
                && option.namespace_uri() == Some(C)
            || matches!(
                (labels.local(), option.local()),
                ("dLbls", "dLbl") | ("dLbl", "idx" | "delete" | "tx")
            )
            || labels.local() == "dLbl"
                && option.local() == "layout"
                && title_layout_supported(option))
        {
            return Err("このデータラベルの設定を保持するには XLSX で保存してください".into());
        }
    }
    Ok(flags)
}

#[derive(Clone)]
struct ChartLabelNumberFormat {
    code: String,
    source_linked: bool,
}

impl ChartLabelNumberFormat {
    fn read_xml(labels: &Element) -> Result<Option<Self>> {
        let Some(format) = labels.child_ns("numFmt", C) else {
            return Ok(None);
        };
        let code = format
            .attr("formatCode")
            .ok_or("データラベルの数値書式がありません")?;
        Ok(Some(Self {
            code: crate::header_footer::decode_xml_text(code),
            source_linked: matches!(
                format.attr("sourceLinked").map(str::trim),
                Some("1" | "true")
            ),
        }))
    }

    fn append_xml(&self, label: &mut Element) {
        label.push(
            label
                .new_child("numFmt")
                .with(
                    "formatCode",
                    &super::xlsx::encode_xstring_attribute(&self.code),
                )
                .with("sourceLinked", if self.source_linked { "1" } else { "0" }),
        );
    }
}

fn plain_pie_label_text(tx: &Element) -> Result<String> {
    let unsupported =
        "このデータラベルの個別テキスト書式や参照を保持するには XLSX で保存してください";
    let rich = tx
        .child_ns("rich", C)
        .filter(|_| tx.elements().count() == 1)
        .ok_or(unsupported)?;
    let mut paragraphs = Vec::new();
    for node in rich.elements() {
        if node.namespace_uri() != Some(A) {
            return Err(unsupported.into());
        }
        match node.local() {
            "bodyPr" | "lstStyle" if node.elements().next().is_none() => {}
            "p" => {
                let mut text = String::new();
                for run in node.elements() {
                    let Some(value) = run
                        .child_ns("t", A)
                        .filter(|value| value.elements().next().is_none())
                    else {
                        return Err(unsupported.into());
                    };
                    if run.local() != "r"
                        || run.namespace_uri() != Some(A)
                        || run.elements().count() != 1
                    {
                        return Err(unsupported.into());
                    }
                    text.push_str(&value.text());
                }
                paragraphs.push(text);
            }
            _ => return Err(unsupported.into()),
        }
    }
    Ok(paragraphs.join("\n"))
}

const PIE_LABEL_POSITIONS: [(u8, &str); 4] =
    [(0, "bestFit"), (1, "outEnd"), (2, "inEnd"), (3, "ctr")];

fn supports_data_labels(kind: &str) -> bool {
    matches!(
        kind,
        "pieChart"
            | "doughnutChart"
            | "barChart"
            | "lineChart"
            | "scatterChart"
            | "bubbleChart"
            | "areaChart"
            | "radarChart"
    )
}

fn label_positions(kind: &str) -> &'static [(u8, &'static str)] {
    match kind {
        "barChart" => &[
            (0, "bestFit"),
            (1, "outEnd"),
            (2, "inEnd"),
            (3, "ctr"),
            (4, "inBase"),
        ],
        "lineChart" | "scatterChart" | "bubbleChart" => &[
            (0, "bestFit"),
            (3, "ctr"),
            (5, "t"),
            (6, "b"),
            (7, "l"),
            (8, "r"),
        ],
        "areaChart" | "radarChart" => &[(0, "bestFit")],
        _ => &PIE_LABEL_POSITIONS,
    }
}

fn pie_label_position(labels: &Element, kind: &str) -> Result<Option<u8>> {
    labels
        .child_ns("dLblPos", C)
        .map(|node| {
            label_positions(kind)
                .iter()
                .find(|(_, name)| node.attr("val") == Some(name))
                .map(|(code, _)| *code)
                .ok_or_else(|| {
                    "このデータラベルの位置を保持するには XLSX で保存してください".into()
                })
        })
        .transpose()
}

fn append_pie_label_position(labels: &mut Element, position: Option<u8>, kind: &str) {
    let position = match (kind, position) {
        ("lineChart" | "scatterChart" | "bubbleChart", Some(0)) => Some(8),
        (_, position) => position,
    };
    if let Some((_, name)) = position.and_then(|code| {
        label_positions(kind)
            .iter()
            .find(|(value, _)| *value == code)
    }) {
        labels.push(labels.new_child("dLblPos").with("val", name));
    }
}

fn default_pie_label_separator(flags: u16) -> &'static str {
    if flags & 0x14 != 0 && flags & 6 != 0 && flags & 1 == 0 {
        "\n"
    } else {
        ", "
    }
}

fn pie_label_text_style(
    root: &Element,
    labels: &Element,
    inherited: Option<&Style>,
) -> Result<Option<Style>> {
    let Some(properties) = labels.child_ns("txPr", C) else {
        return Ok(None);
    };
    let mut style = inherited.cloned().unwrap_or_else(|| Style {
        size: 9.,
        ..Default::default()
    });
    let colors = BTreeMap::new();
    if inherited.is_none()
        && let Some(defaults) = root.child_ns("txPr", C)
    {
        super::charts::apply_chart_text_style(defaults, &mut style, None, &colors);
    }
    super::charts::apply_chart_text_style(properties, &mut style, None, &colors);
    if !simple_title_properties(properties, &PieLabelTextStyle::from_style(style.clone()))
        || style
            .east_asian_font
            .as_deref()
            .is_some_and(|font| font != style.font)
    {
        return Err("このデータラベルの文字書式を保持するには XLSX で保存してください".into());
    }
    Ok(Some(style))
}

fn append_pie_label_text_style(label: &mut Element, style: Option<&Style>) {
    if let Some(style) = style {
        let mut properties = label.new_child("txPr");
        super::charts::write_chart_text_properties(&mut properties, style, LegendTextEdits::all());
        label.push(properties);
    }
}

#[derive(Clone, Copy, Default)]
struct PieLabelFrame {
    fill: Option<[u8; 3]>,
    line: Option<AxisLine>,
}

impl PieLabelFrame {
    fn from_xml(labels: &Element, inherited: Option<Self>) -> Result<Option<Self>> {
        let Some(properties) = labels.child_ns("spPr", C) else {
            return Ok(None);
        };
        let mut frame = inherited.unwrap_or_default();
        let unsupported = "このデータラベルの背景・枠線は XLSX で保存してください";
        for property in properties.elements() {
            match (property.namespace_uri(), property.local()) {
                (Some(A), "solidFill") => {
                    frame.fill = Some(opaque_rgb(property).ok_or(unsupported)?)
                }
                (Some(A), "noFill") if property.elements().next().is_none() => frame.fill = None,
                (Some(A), "ln") => {
                    frame.line = Some(axis_line_for_write(property).ok_or(unsupported)?)
                }
                _ => return Err(unsupported.into()),
            }
        }
        Ok(Some(frame))
    }

    fn write(
        self,
        out: &mut Vec<u8>,
        fonts: &mut super::xls_fonts::Writer,
        moved: bool,
    ) -> Result<()> {
        use super::legacy::record;
        record(0x1032, &words(&[0, if moved { 1 } else { 3 }]), out);
        record(0x1033, &[], out);
        match self.line {
            Some(AxisLine::Custom(line)) => line.write(out, fonts)?,
            Some(AxisLine::Automatic) => record(0x1007, &words(&[0, 0, 0, 0, 9, 0x4d]), out),
            _ => record(0x1007, &words(&[0, 0, 5, 0xffff, 8, 0x4d]), out),
        }
        if let Some(fill) = self.fill {
            write_area_fill(out, fonts, fill, None, false)?;
        } else {
            write_no_area_fill(out);
        }
        record(0x1034, &[], out);
        Ok(())
    }

    fn append_xml(self, label: &mut Element) {
        let mut paint = label.new_child("spPr").with("xmlns:a", A);
        if let Some([r, g, b]) = self.fill {
            let mut fill = Element::new("a:solidFill");
            fill.push(Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}")));
            paint.push(fill);
        } else {
            paint.push(Element::new("a:noFill"));
        }
        if let Some(line) = self
            .line
            .unwrap_or(AxisLine::Hidden)
            .properties(label)
            .and_then(|properties| properties.child("ln").cloned())
        {
            paint.push(line);
        }
        label.push(paint);
    }
}

const LEGACY_LABEL_FLAG: u16 = 0x80;

fn append_pie_label_options(labels: &mut Element, mut flags: u16, kind: &str) {
    if kind == "areaChart" && flags & (LEGACY_LABEL_FLAG | 0x10) == LEGACY_LABEL_FLAG | 0x10 {
        flags = (flags & !0x10) | 0x40;
    }
    for (name, mask) in PIE_LABEL_OPTIONS {
        // The combined category-and-percentage bit enables both fields.
        let enabled = flags & mask != 0 || mask & 0x12 != 0 && flags & 0x04 != 0;
        labels.push(
            labels
                .new_child(name)
                .with("val", if enabled { "1" } else { "0" }),
        );
    }
}

#[derive(Default)]
struct Series {
    group: Option<u16>,
    counts: [u16; 3],
    formulas: [Option<String>; 4],
    name: String,
    fill: Option<[u8; 3]>,
    no_fill: bool,
    negative_fill: Option<[u8; 3]>,
    automatic_fill: bool,
    line: Option<LineFormat>,
    no_line: bool,
    smooth: Option<bool>,
    marker: Option<ChartMarker>,
    explosion: Option<u16>,
    point_formats: BTreeMap<u16, PointFormat>,
    pie_label_flags: Option<u16>,
    pie_label_position: Option<u8>,
    pie_label_separator: Option<String>,
    pie_label_style: Option<Style>,
    pie_label_frame: Option<PieLabelFrame>,
    pie_label_show_key: Option<bool>,
    pie_label_number_format: Option<ChartLabelNumberFormat>,
    automatic_categories: bool,
    points: [BTreeMap<u32, String>; 3],
}

impl Series {
    fn from_xml(series: &Element, numeric_x: bool, bubble: bool) -> Result<Self> {
        let mut result = Self::default();
        if let Some(title) = series.child("tx") {
            if let Some(reference) = title.child("strRef") {
                result.formulas[0] = reference.child("f").map(Element::text);
            } else {
                result.name = title.child("v").map_or_else(String::new, |value| {
                    crate::header_footer::decode_xml_text(&value.text())
                });
            }
        }
        let fields = if numeric_x {
            ["yVal", "xVal", "bubbleSize"]
        } else {
            ["val", "cat", "bubbleSize"]
        };
        for (index, field) in fields
            .into_iter()
            .enumerate()
            .take(if bubble { 3 } else { 2 })
        {
            let Some(container) = series.child(field) else {
                if index == 1 {
                    result.automatic_categories = true;
                    continue;
                }
                return Err(format!("XLS グラフの系列に {field} がありません"));
            };
            let source = container
                .elements()
                .next()
                .ok_or("XLS グラフの系列に値がありません")?;
            let cache = match source.local() {
                "numRef" | "strRef" => {
                    result.formulas[index + 1] = Some(
                        source
                            .child("f")
                            .ok_or("XLS グラフの参照式がありません")?
                            .text(),
                    );
                    source
                        .child(if source.local() == "numRef" {
                            "numCache"
                        } else {
                            "strCache"
                        })
                        .ok_or("XLS グラフの参照キャッシュがありません")?
                }
                "numLit" | "strLit" => source,
                _ => return Err("この系列データの種類は XLS への変換に対応していません".into()),
            };
            let count = cache
                .child("ptCount")
                .and_then(|node| node.attr("val"))
                .and_then(|value| value.parse::<u16>().ok())
                .filter(|&count| count <= 32767)
                .ok_or("XLS グラフの系列の点数が不正です")?;
            result.counts[index] = count;
            for point in cache.elements().filter(|element| element.local() == "pt") {
                let number = point
                    .attr("idx")
                    .and_then(|value| value.parse::<u32>().ok())
                    .filter(|&number| number < u32::from(count))
                    .ok_or("XLS グラフの点番号が範囲外です")?;
                let value = point
                    .child("v")
                    .ok_or("XLS グラフの点に値がありません")?
                    .text();
                let value = if index == 1 && !numeric_x {
                    crate::header_footer::decode_xml_text(&value)
                } else {
                    value
                };
                if result.points[index].insert(number, value).is_some() {
                    return Err("XLS グラフの点番号が重複しています".into());
                }
            }
        }
        if result.automatic_categories {
            result.counts[1] = result.counts[0];
        }
        Ok(result)
    }

    fn write(
        &self,
        out: &mut Vec<u8>,
        sheets: &[Sheet],
        compiler: &mut super::xls_formula::Compiler,
        numeric_x: bool,
        format: (u16, &mut super::xls_fonts::Writer, bool),
    ) -> Result<()> {
        use super::legacy::record;
        let [y, x, size] = self.counts;
        let fields = [if numeric_x { 1u16 } else { 3 }, 1, x, y, 1, size];
        let bytes: Vec<_> = fields.into_iter().flat_map(u16::to_le_bytes).collect();
        record(0x1003, &bytes, out);
        record(0x1033, &[], out);
        for (kind, formula) in self.formulas.iter().enumerate() {
            if kind == 2 && self.automatic_categories {
                record(0x1051, &[2, 0, 0, 0, 0, 0, 0, 0], out);
            } else {
                write_source(out, kind as u8, formula.as_deref(), sheets, compiler)?;
            }
            if kind == 0 && formula.is_none() && !self.name.is_empty() {
                write_series_text(out, &self.name)?;
            }
        }
        let (index, fonts, scatter_markers_only) = format;
        if self.fill.is_some()
            || self.no_fill
            || self.line.is_some()
            || self.no_line
            || self.smooth.is_some()
            || self.marker.is_some()
            || self.explosion.is_some()
            || self.pie_label_flags.is_some()
        {
            record(0x1006, &words(&[0xffff, index, index, 0]), out);
            record(0x1033, &[], out);
            if scatter_markers_only || self.no_line || (self.fill.is_some() && self.line.is_none())
            {
                record(0x1007, &words(&[0, 0, 5, 0xffff, 8, 0x4d]), out);
            } else if let Some(line) = self.line {
                line.write(out, fonts)?;
            }
            if let Some(color) = self.fill {
                write_area_fill(out, fonts, color, self.negative_fill, self.automatic_fill)?;
            } else if self.no_fill {
                write_no_area_fill(out);
            }
            if let Some(explosion) = self.explosion {
                record(0x100b, &explosion.to_le_bytes(), out);
            }
            if let Some(smooth) = self.smooth {
                record(0x105d, &u16::from(smooth).to_le_bytes(), out);
            }
            if let Some(marker) = &self.marker {
                write_marker_format(out, fonts, marker)?;
            }
            if let Some(flags) = self.pie_label_flags {
                record(0x100c, &flags.to_le_bytes(), out);
            }
            record(0x1034, &[], out);
        }
        for (&point, style) in &self.point_formats {
            record(0x1006, &words(&[point, index, index, 0]), out);
            record(0x1033, &[], out);
            if style.no_line {
                record(0x1007, &words(&[0, 0, 5, 0xffff, 8, 0x4d]), out);
            } else if let Some(line) = style.line {
                line.write(out, fonts)?;
            }
            if let Some(color) = style.fill {
                write_area_fill(out, fonts, color, None, false)?;
            } else if style.no_fill {
                write_no_area_fill(out);
            }
            if let Some(explosion) = style.explosion {
                record(0x100b, &explosion.to_le_bytes(), out);
            }
            if let Some(marker) = &style.marker {
                write_marker_format(out, fonts, marker)?;
            }
            if let Some(flags) = style.pie_label_flags {
                record(0x100c, &flags.to_le_bytes(), out);
            }
            record(0x1034, &[], out);
        }
        record(0x1045, &self.group.unwrap_or_default().to_le_bytes(), out);
        record(0x1034, &[], out);
        Ok(())
    }
}

#[derive(Default)]
struct PointFormat {
    fill: Option<[u8; 3]>,
    no_fill: bool,
    line: Option<LineFormat>,
    no_line: bool,
    explosion: Option<u16>,
    marker: Option<ChartMarker>,
    pie_label_flags: Option<u16>,
    pie_label_hidden: bool,
    pie_label_position: Option<u8>,
    pie_label_separator: Option<String>,
    pie_label_text: Option<String>,
    pie_label_reference: Option<String>,
    pie_label_manual_position: [Option<ChartTitleCoordinate>; 2],
    pie_label_style: Option<Style>,
    pie_label_frame: Option<PieLabelFrame>,
    pie_label_show_key: Option<bool>,
    pie_label_number_format: Option<ChartLabelNumberFormat>,
}

fn write_area_fill(
    out: &mut Vec<u8>,
    fonts: &mut super::xls_fonts::Writer,
    color: [u8; 3],
    negative: Option<[u8; 3]>,
    automatic: bool,
) -> Result<()> {
    let [r, g, b] = color;
    let back = negative.unwrap_or([255; 3]);
    let mut data = vec![r, g, b, 0, back[0], back[1], back[2], 0];
    let back_index = if negative.is_some() {
        fonts.color_index(back)?
    } else {
        9
    };
    data.extend(words(&[
        1,
        u16::from(automatic) | (u16::from(negative.is_some()) << 1),
        fonts.color_index(color)?,
        back_index,
    ]));
    super::legacy::record(0x100a, &data, out);
    Ok(())
}

fn write_no_area_fill(out: &mut Vec<u8>) {
    super::legacy::record(0x100a, &words(&[0, 0, 0xffff, 0x00ff, 0, 0, 8, 9]), out);
}

fn negative_bar_fill(series: &Element) -> Result<Option<[u8; 3]>> {
    use super::charts::{CHART_2010, INVERT_SOLID_FILL_EXT};
    let invalid = "この負の値の塗りを保持するには XLSX で保存してください";
    let enabled = match series
        .child("invertIfNegative")
        .map(|node| node.attr("val"))
    {
        None | Some(Some("0" | "false")) => false,
        Some(None | Some("1" | "true")) => true,
        _ => return Err(invalid.into()),
    };
    let Some(list) = series.child("extLst") else {
        return Ok(enabled.then_some([255; 3]));
    };
    let only_child = |element: &Element| element.elements().count() == 1;
    let extension = list
        .child("ext")
        .filter(|ext| ext.attr("uri") == Some(INVERT_SOLID_FILL_EXT));
    let format = extension
        .filter(|ext| only_child(list) && only_child(ext))
        .and_then(|ext| ext.child_ns("invertSolidFillFmt", CHART_2010))
        .filter(|node| only_child(node));
    let paint = format
        .and_then(|node| node.child_ns("spPr", CHART_2010))
        .filter(|node| only_child(node))
        .and_then(|node| node.child("solidFill"))
        .and_then(opaque_rgb)
        .ok_or(invalid)?;
    Ok(enabled.then_some(paint))
}

fn pie_explosion(node: &Element) -> Result<Option<u16>> {
    node.child("explosion")
        .map(|value| {
            value
                .attr("val")
                .and_then(|n| n.parse::<u16>().ok())
                .filter(|&n| n <= i16::MAX as u16)
                .ok_or_else(|| "XLS 円グラフの切り離し設定が不正です".into())
        })
        .transpose()
}

const MARKER_SYMBOLS: [(u16, &str); 10] = [
    (0, "none"),
    (1, "square"),
    (2, "diamond"),
    (3, "triangle"),
    (4, "x"),
    (5, "star"),
    (6, "dot"),
    (7, "dash"),
    (8, "circle"),
    (9, "plus"),
];

fn write_marker_format(
    out: &mut Vec<u8>,
    fonts: &mut super::xls_fonts::Writer,
    marker: &ChartMarker,
) -> Result<()> {
    let code = MARKER_SYMBOLS
        .iter()
        .find_map(|&(code, symbol)| (symbol == marker.symbol).then_some(code))
        .ok_or("このマーカー形状を保持するには XLSX で保存してください")?;
    let [r, g, b, border_alpha] = marker.stroke.unwrap_or([0, 0, 0, 255]);
    let [red, green, blue, fill_alpha] = marker.fill.unwrap_or([255; 4]);
    let mut data = vec![r, g, b, 0, red, green, blue, 0];
    let flags = (u16::from(fill_alpha == 0) << 4) | (u16::from(border_alpha == 0) << 5);
    data.extend(words(&[
        code,
        flags,
        fonts.color_index([r, g, b])?,
        fonts.color_index([red, green, blue])?,
    ]));
    data.extend((u32::from(marker.size) * 20).to_le_bytes());
    super::legacy::record(0x1009, &data, out);
    Ok(())
}

fn read_marker_format(data: &[u8]) -> Option<ChartMarker> {
    let code = word(data, 8).ok()?;
    let symbol = MARKER_SYMBOLS
        .iter()
        .find_map(|&(id, symbol)| (id == code).then_some(symbol))?;
    let flags = word(data, 10).ok()?;
    let size = u32::from_le_bytes(data.get(16..20)?.try_into().ok()?);
    if !(40..=1440).contains(&size) {
        return None;
    }
    let paint = |at: usize, hidden: u16| {
        let [r, g, b, _] = *data.get(at..at + 4)?.first_chunk::<4>()?;
        Some(if flags & hidden == 0 {
            [r, g, b, 255]
        } else {
            [0; 4]
        })
    };
    Some(ChartMarker {
        symbol: symbol.into(),
        size: ((size + 10) / 20) as u8,
        fill: paint(4, 0x10),
        stroke: paint(0, 0x20),
        outline: Default::default(),
    })
}

fn marker_format_for_write(
    marker: &Element,
    series_color: [u8; 4],
    inherited: Option<&ChartMarker>,
) -> Option<ChartMarker> {
    if marker
        .elements()
        .any(|node| !matches!(node.local(), "symbol" | "size" | "spPr"))
    {
        return None;
    }
    let symbol = match marker.child("symbol") {
        Some(symbol) => symbol.attr("val")?,
        None => inherited.map_or("auto", |marker| marker.symbol.as_str()),
    };
    // The shared renderer draws automatic markers as circles. Store that
    // resolved shape so BIFF can keep separately selected sizes and colors.
    let symbol = if symbol == "auto" { "circle" } else { symbol };
    if !MARKER_SYMBOLS.iter().any(|&(_, name)| name == symbol) {
        return None;
    }
    let size = marker
        .child("size")
        .map_or(Some(inherited.map_or(5, |marker| marker.size)), |node| {
            node.attr("val")?.parse().ok()
        })?;
    if !(2..=72).contains(&size) {
        return None;
    }
    let paint = |node: Option<&Element>, fallback: Option<[u8; 4]>| {
        if let Some(node) = node {
            if let Some(fill) = node.child("solidFill") {
                let [r, g, b] = opaque_rgb(fill)?;
                return Some([r, g, b, 255]);
            }
            if node.child("noFill").is_some() {
                return Some([0; 4]);
            }
        }
        let fallback = fallback.unwrap_or(series_color);
        matches!(fallback[3], 0 | 255).then_some(fallback)
    };
    let properties = marker.child("spPr");
    let outline = properties.and_then(|node| node.child("ln"));
    if properties.is_some_and(|node| {
        node.elements()
            .any(|child| !matches!(child.local(), "solidFill" | "noFill" | "ln"))
    }) || outline.is_some_and(|node| {
        !line_has_no_paint(node)
            && (["w", "cap", "cmpd", "algn"]
                .iter()
                .any(|name| node.attr(name).is_some())
                || node.elements().any(|child| child.local() != "solidFill"))
    }) {
        return None;
    }
    Some(ChartMarker {
        symbol: symbol.into(),
        size,
        fill: Some(paint(properties, inherited.and_then(|marker| marker.fill))?),
        stroke: Some(paint(outline, inherited.and_then(|marker| marker.stroke))?),
        outline: Default::default(),
    })
}

#[derive(Default)]
struct BinaryChart {
    kind: &'static str,
    groups: Vec<BinaryChartGroup>,
    secondary_axes: Option<Box<BinaryChart>>,
    scatter_connected: bool,
    bubble_options: Option<(u16, bool, bool)>,
    series: Vec<Series>,
    transpose: bool,
    bar_layout: BarLayout,
    grouping: &'static str,
    hole: u16,
    angle: u16,
    pie_leader_lines: bool,
    pie_leader_line_style: Option<AxisLine>,
    legend: bool,
    legend_text: Option<Style>,
    legend_side: Option<LegendPosition>,
    legend_layout: LegendLayout12,
    legend_origin: [Option<u16>; 2],
    legend_position_fractions: [Option<(bool, f64)>; 2],
    legend_size_points: Option<[u16; 2]>,
    legend_size_factors: [Option<f64>; 2],
    legend_fill: Option<[u8; 3]>,
    legend_no_fill: bool,
    legend_line: Option<LineFormat>,
    legend_no_line: bool,
    vary_colors: bool,
    visible_only: Option<bool>,
    blank_mode: ChartBlankMode,
    radar_filled: bool,
    radar_hide_labels: bool,
    title: String,
    title_reference: Option<String>,
    title_position: [Option<ChartTitleCoordinate>; 2],
    title_style: Option<PieLabelTextStyle>,
    axis_titles: [String; 2],
    axis_title_references: [Option<String>; 2],
    axis_title_positions: [[Option<ChartTitleCoordinate>; 2]; 2],
    axis_title_offsets: [[i16; 2]; 2],
    axis_title_styles: [Option<PieLabelTextStyle>; 2],
    category_reversed: bool,
    category_between: Option<bool>,
    category_crossing: Option<CategoryCrossing>,
    category_intervals: [u16; 2],
    category_auto_date: bool,
    date_axis: Option<BinaryDateAxis>,
    axis_ticks: [Option<[u8; 3]>; 2],
    axis_label_fonts: [Option<Style>; 2],
    axis_label_colors: [Option<[u8; 3]>; 2],
    axis_label_rotations: [Option<i16>; 2],
    axis_formats: [Option<String>; 2],
    axis_lines: [[Option<AxisLine>; 3]; 2],
    value_axes: [Option<ValueAxis>; 2],
}

#[derive(Default)]
struct LegendLayout12 {
    legacy_size: [u32; 2],
    legacy_position: Option<[u16; 2]>,
    position_flags: u16,
    auto_size: Option<bool>,
    extended: Option<LegendLayoutExtension>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LegendLayoutExtension {
    checksum: u32,
    side: LegendPosition,
    position_fractions: [Option<(bool, f64)>; 2],
    size_factors: [Option<f64>; 2],
}

impl LegendLayout12 {
    fn read_position(&mut self, data: &[u8]) {
        if data.len() != 60 || word(data, 0) != Ok(CHART_LABEL_LAYOUT) {
            return;
        }
        let checksum = u32::from_le_bytes(data[12..16].try_into().unwrap());
        let flags = u16::from_le_bytes(data[16..18].try_into().unwrap());
        let side = match (flags >> 1) & 15 {
            0 => LegendPosition::Bottom,
            1 => LegendPosition::TopRight,
            2 => LegendPosition::Top,
            3 => LegendPosition::Right,
            4 => LegendPosition::Left,
            _ => return,
        };
        let mut position_fractions = [None; 2];
        let mut size_factors = [None; 2];
        for axis in 0..4 {
            let mode = word(data, 18 + axis * 2).unwrap();
            if mode == 0 {
                continue;
            }
            let offset = 26 + axis * 8;
            let fraction = f64::from_le_bytes(data[offset..offset + 8].try_into().unwrap());
            match (axis, mode) {
                (0 | 1, 1) if (-1. ..=1.).contains(&fraction) => {
                    position_fractions[axis] = Some((false, fraction));
                }
                (0 | 1, 2) if (0. ..=1.).contains(&fraction) => {
                    position_fractions[axis] = Some((true, fraction));
                }
                (2 | 3, 1) if fraction > 0. && fraction <= 1. => {
                    size_factors[axis - 2] = Some(fraction);
                }
                _ => return,
            }
        }
        self.extended = Some(LegendLayoutExtension {
            checksum,
            side,
            position_fractions,
            size_factors,
        });
    }

    fn validated(
        &self,
        chart_size: Option<[f32; 2]>,
        chart_sheet: bool,
    ) -> Option<LegendLayoutExtension> {
        // MS-XLS CrtLayout12 uses the legacy legend size in display pixels.
        let layout = self.extended?;
        let [x, y] = self.legacy_position?;
        let chart_size = chart_size?;
        let auto_size = self.auto_size?;
        let [width, height] = [0, 1].map(|axis| {
            let points = f64::from(chart_size[axis]) - if chart_sheet { 8. } else { 0. };
            (f64::from(self.legacy_size[axis]) * (points.max(0.) / 3000.)).round() as u32
        });
        let checksum = (x as i16 as i32 as u32)
            ^ (y as i16 as i32 as u32)
            ^ width
            ^ height
            ^ u32::from(self.position_flags & 4 != 0)
            ^ u32::from(self.position_flags & 8 != 0)
            ^ u32::from(auto_size);
        (checksum == layout.checksum).then_some(layout)
    }
}

#[test]
fn validated_legacy_legend_placement_reaches_the_chart_xml() {
    let size = Some([300., 150.]);
    for (code, side) in [
        (0, LegendPosition::Bottom),
        (1, LegendPosition::TopRight),
        (2, LegendPosition::Top),
        (3, LegendPosition::Right),
        (4, LegendPosition::Left),
    ] {
        let mut chart = BinaryChart {
            kind: "barChart",
            legend: true,
            legend_layout: LegendLayout12 {
                legacy_size: [800, 600],
                legacy_position: Some([500, 600]),
                position_flags: 0x1c,
                auto_size: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut extension = [0; 60];
        extension[..2].copy_from_slice(&CHART_LABEL_LAYOUT.to_le_bytes());
        extension[12..16].copy_from_slice(&(500_u32 ^ 600 ^ 80 ^ 30 ^ 1).to_le_bytes());
        extension[16] = code << 1;
        chart.legend_layout.read_position(&extension);
        let actual = chart.legend_layout.validated(size, false).unwrap();
        assert_eq!(actual.side, side);
        assert_eq!(actual.position_fractions, [None; 2]);
        assert_eq!(actual.size_factors, [None; 2]);
        chart.legend_side = Some(actual.side);
        let xml = chart.xml(size, DateSystem::Excel1900).unwrap();
        assert_eq!(
            xml.child("chart")
                .unwrap()
                .child("legend")
                .unwrap()
                .child("legendPos")
                .unwrap()
                .attr("val"),
            Some(side.xml())
        );
        assert_eq!(
            chart.legend_layout.validated(Some([600., 150.]), false),
            None
        );
    }
}

struct BinaryGroupStyle {
    kind: &'static str,
    grouping: &'static str,
    transpose: bool,
    bar_layout: BarLayout,
    vary_colors: bool,
}

struct BinaryChartGroup {
    order: u16,
    axis_parent: u16,
    style: BinaryGroupStyle,
}

#[derive(Clone, Copy)]
enum CategoryCrossing {
    Index(u16),
    Last,
}

struct BinaryDateAxis {
    auto_type: bool,
    stored_auto_base: Option<&'static str>,
    base: Option<&'static str>,
    bounds: [Option<u16>; 2],
    intervals: [Option<(u16, &'static str)>; 2],
    crossing: Option<u16>,
}

pub(crate) fn validate_xls_date_intervals([major, minor]: [Option<(u16, &str)>; 2]) -> Result<()> {
    if let (Some((major, major_unit)), Some((minor, minor_unit))) = (major, minor)
        && major_unit == minor_unit
        && minor > major
    {
        return Err("XLS の日付軸では同じ単位の補助目盛間隔を主目盛間隔以下にしてください".into());
    }
    Ok(())
}

const XLS_DATE_RANGE_ERROR: &str =
    "XLS 日付軸の範囲または交点を基準単位で表せません。XLSX で保存してください";
const XLS_DATE_CROSSING_ERROR: &str =
    "XLS 日付軸の開始日から交点までの距離が範囲外です。XLSX で保存してください";

fn relative_date_crossing(minimum: Option<u16>, crossing: Option<u16>) -> Option<u16> {
    match (minimum, crossing) {
        (Some(minimum), Some(crossing)) => {
            i16::try_from(i32::from(crossing) - i32::from(minimum) + 1)
                .ok()
                .map(|offset| offset as u16)
        }
        _ => Some(1),
    }
}

pub(crate) fn validate_xls_date_range(
    base: DateAxisBaseUnit,
    [minimum, maximum]: [Option<f64>; 2],
    crossing: Option<f64>,
    system: DateSystem,
) -> Result<()> {
    let base = match base {
        DateAxisBaseUnit::Automatic => None,
        DateAxisBaseUnit::Days => Some(0),
        DateAxisBaseUnit::Months => Some(1),
        DateAxisBaseUnit::Years => Some(2),
    };
    BinaryDateAxis::encode_dates(base, base, [minimum, maximum, crossing], system)?;
    Ok(())
}

impl BinaryDateAxis {
    const AUTO_BASE_EXTENSION: &str = "urn:wxele:xls-date-auto-base";

    fn bound_unit(&self) -> Option<&'static str> {
        self.base.or(self.stored_auto_base)
    }

    fn category_crossing(&self) -> Result<u16> {
        relative_date_crossing(self.bounds[0], self.crossing)
            .ok_or_else(|| XLS_DATE_CROSSING_ERROR.into())
    }

    fn serial(base: Option<&str>, offset: u16, system: DateSystem) -> Option<f64> {
        let first_day = if system == DateSystem::Excel1904 {
            0.
        } else {
            1.
        };
        match base {
            Some("months") => system.add_calendar_months(first_day, u32::from(offset)),
            Some("years") => system.add_calendar_months(first_day, u32::from(offset) * 12),
            _ => Some(f64::from(offset)),
        }
    }

    fn offset(base: Option<u16>, serial: f64, system: DateSystem) -> Option<u16> {
        if serial.fract() != 0. || !(0. ..3_000_000.).contains(&serial) {
            return None;
        }
        let offset = match base {
            Some(unit @ (1 | 2)) => {
                let date = system.civil_date(serial as i64)?;
                let base_year = if system == DateSystem::Excel1904 {
                    1904
                } else {
                    1900
                };
                let year = date.year() - base_year;
                let count = if unit == 1 {
                    year * 12 + date.month0() as i32
                } else {
                    year
                };
                let count = u16::try_from(count).ok()?;
                let base = if unit == 1 { "months" } else { "years" };
                return (Self::serial(Some(base), count, system)? == serial).then_some(count);
            }
            _ => serial as i64,
        };
        u16::try_from(offset).ok()
    }

    fn encode_dates(
        base: Option<u16>,
        preferred: Option<u16>,
        dates: [Option<f64>; 3],
        system: DateSystem,
    ) -> Result<(Option<u16>, [Option<u16>; 3])> {
        let encode = |storage| {
            let offset = |serial| match serial {
                Some(serial) => Self::offset(storage, serial, system).map(Some),
                None => Some(None),
            };
            let [min, max, cross] = dates.map(offset);
            Some((storage, [min?, max?, cross?]))
        };
        let try_storage = std::iter::once(preferred).chain(
            base.is_none()
                .then_some([None, Some(1), Some(2)])
                .into_iter()
                .flatten()
                .filter(|unit| *unit != preferred),
        );
        let mut error = XLS_DATE_RANGE_ERROR;
        for candidate in try_storage.filter_map(encode) {
            if relative_date_crossing(candidate.1[0], candidate.1[2]).is_some() {
                return Ok(candidate);
            }
            error = XLS_DATE_CROSSING_ERROR;
        }
        Err(error.into())
    }

    fn read(data: &[u8]) -> Result<Option<Self>> {
        let flags = word(data, 16)?;
        if flags & 0x10 == 0 {
            return Ok(None);
        }
        let unit = |offset| -> Result<&'static str> {
            ["days", "months", "years"]
                .get(usize::from(word(data, offset)?))
                .copied()
                .ok_or_else(|| "XLS グラフの日付軸の単位が不正です".into())
        };
        let value = |flag, offset| {
            if flags & flag == 0 {
                word(data, offset).map(Some)
            } else {
                Ok(None)
            }
        };
        let interval = |flag, offset| -> Result<Option<_>> {
            Ok(match value(flag, offset)? {
                Some(amount) if amount > 0 => Some((amount, unit(offset + 2)?)),
                Some(_) => return Err("XLS グラフの日付軸の間隔が不正です".into()),
                None => None,
            })
        };
        let base = if flags & 0x20 == 0 {
            Some(unit(12)?)
        } else {
            None
        };
        let bounds = [value(1, 0)?, value(2, 2)?];
        let crossing = value(0x40, 14)?;
        // Some producers store fixed dates using duBase even with automatic
        // scaling. Preserve the storage unit independently of the scale.
        let stored_auto_base =
            if base.is_none() && (bounds.iter().any(Option::is_some) || crossing.is_some()) {
                Some(unit(12)?).filter(|unit| *unit != "days")
            } else {
                None
            };
        Ok(Some(Self {
            auto_type: flags & 0x80 != 0,
            stored_auto_base,
            base,
            bounds,
            intervals: [interval(4, 4)?, interval(8, 8)?],
            crossing,
        }))
    }

    fn from_xml(axis: &Element, system: DateSystem) -> Result<Self> {
        let field = |name| axis.child_ns(name, C).and_then(|node| node.attr("val"));
        let integer = |value: Option<&str>| -> Result<Option<u16>> {
            value
                .map(|value| {
                    value
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|value| (0. ..=65535.).contains(value) && value.fract() == 0.)
                        .map(|value| value as u16)
                        .ok_or_else(|| "XLS の日付軸では0〜65535の整数を指定してください".into())
                })
                .transpose()
        };
        let unit = |value: &str| -> Result<u16> {
            ["days", "months", "years"]
                .iter()
                .position(|unit| *unit == value.trim())
                .map(|index| index as u16)
                .ok_or_else(|| "XLS グラフの日付軸の単位が不正です".into())
        };
        let base = field("baseTimeUnit").map(unit).transpose()?;
        let preferred_storage_base = if base.is_none() {
            axis.child_ns("extLst", C)
                .and_then(|extensions| {
                    extensions.elements().find(|ext| {
                        ext.namespace_uri() == Some(C)
                            && ext.local() == "ext"
                            && ext.attr("uri") == Some(Self::AUTO_BASE_EXTENSION)
                    })
                })
                .and_then(|ext| ext.child_ns("unit", Self::AUTO_BASE_EXTENSION))
                .and_then(|node| node.attr("val"))
                .map(unit)
                .transpose()?
        } else {
            base
        };
        let scaling = axis.child_ns("scaling", C);
        let bound = |name| {
            scaling
                .and_then(|node| node.child_ns(name, C))
                .and_then(|node| node.attr("val"))
        };
        let parse_date = |value: Option<&str>| {
            value
                .map(|value| value.trim().parse::<f64>())
                .transpose()
                .map_err(|_| XLS_DATE_RANGE_ERROR)
        };
        let dates = [
            parse_date(bound("min"))?,
            parse_date(bound("max"))?,
            parse_date(field("crossesAt"))?,
        ];
        let (storage_base, date_offsets) =
            Self::encode_dates(base, preferred_storage_base, dates, system)?;
        let mut flags = 0x10;
        if axis
            .child_ns("auto", C)
            .is_some_and(super::charts::chart_boolean_enabled)
        {
            flags |= 0x80;
        }
        let mut fields = [0; 9];
        fields[6] = storage_base.unwrap_or(0);
        if base.is_none() {
            flags |= 0x20;
        }
        for ((index, auto_flag), offset) in
            [(0, 1), (1, 2), (7, 0x40)].into_iter().zip(date_offsets)
        {
            if let Some(offset) = offset {
                fields[index] = offset;
            } else {
                flags |= auto_flag;
            }
        }
        for (index, amount, time) in [
            (2, "majorUnit", "majorTimeUnit"),
            (4, "minorUnit", "minorTimeUnit"),
        ] {
            if let Some(count) = integer(field(amount))? {
                fields[index] = count;
                fields[index + 1] = field(time).map(unit).transpose()?.or(base).unwrap_or(0);
            } else {
                flags |= 1 << (index / 2 + 1);
            }
        }
        fields[8] = flags;
        let date = Self::read(&words(&fields))?.ok_or("XLS の日付軸を設定できません")?;
        validate_xls_date_intervals(date.intervals)?;
        Ok(date)
    }

    fn bytes(&self) -> Vec<u8> {
        let unit = |name| match name {
            "months" => 1,
            "years" => 2,
            _ => 0,
        };
        let mut flags = 0x10 | (u16::from(self.auto_type) << 7);
        let mut fields = [0; 9];
        for (index, bound) in self.bounds.into_iter().enumerate() {
            fields[index] = bound.unwrap_or(0);
            flags |= u16::from(bound.is_none()) << index;
        }
        for (index, setting) in self.intervals.into_iter().enumerate() {
            if let Some((count, name)) = setting {
                fields[2 + index * 2] = count;
                fields[3 + index * 2] = unit(name);
            } else {
                flags |= 1 << (index + 2);
            }
        }
        fields[6] = self.bound_unit().map_or(0, unit);
        // When just one value is automatic, use the explicit value in the
        // ignored field so CatSerRange and AxcExt agree on the relative index.
        fields[0] = self.bounds[0].or(self.crossing).unwrap_or(0);
        fields[7] = self.crossing.or(self.bounds[0]).unwrap_or(0);
        fields[8] = flags
            | (u16::from(self.base.is_none()) << 5)
            | (u16::from(self.crossing.is_none()) << 6);
        words(&fields)
    }
}

#[test]
fn xls_automatic_date_axis_uses_months_when_the_day_crossing_overflows() {
    let system = DateSystem::Excel1900;
    let serial = |date| crate::date_format::iso_cell_in(date, system).unwrap().0;
    let dates = [
        Some(serial("1910-01-01")),
        Some(serial("2020-01-01")),
        Some(serial("2010-01-01")),
    ];
    assert!(BinaryDateAxis::encode_dates(Some(0), Some(0), dates, system).is_err());
    assert_eq!(
        BinaryDateAxis::encode_dates(None, None, dates, system).unwrap(),
        (Some(1), [Some(120), Some(1440), Some(1320)])
    );
}

#[test]
fn xls_date_axis_rejects_minor_intervals_above_major_in_the_same_unit() {
    let mut axis = Element::new("c:dateAx").with("xmlns:c", C);
    for (name, value) in [
        ("majorUnit", "2"),
        ("majorTimeUnit", "months"),
        ("minorUnit", "3"),
        ("minorTimeUnit", "months"),
    ] {
        axis.push(Element::new(&format!("c:{name}")).with("val", value));
    }
    axis.resolve_created_namespaces();
    assert!(BinaryDateAxis::from_xml(&axis, DateSystem::Excel1900).is_err());
    axis.child_mut("minorUnit").unwrap().set("val", "2");
    assert!(BinaryDateAxis::from_xml(&axis, DateSystem::Excel1900).is_ok());
    axis.child_mut("minorUnit").unwrap().set("val", "3");
    axis.child_mut("minorTimeUnit").unwrap().set("val", "days");
    assert!(BinaryDateAxis::from_xml(&axis, DateSystem::Excel1900).is_ok());
}

#[test]
fn biff_automatic_date_axis_uses_sheet_categories_and_generated_numbers() {
    let mut source = Sheet::new("Source data");
    for (row, input, format) in [(1, "45000", "yyyy-mm-dd"), (2, "45007", "General")] {
        source.cells.insert(
            address(row, 1),
            Cell {
                input: input.into(),
                style: Style {
                    number_format: format.into(),
                    ..Style::default()
                },
                ..Cell::default()
            },
        );
    }
    let sheets = [Sheet::new("Chart"), source];
    let mut chart = BinaryChart {
        kind: "lineChart",
        category_auto_date: true,
        series: vec![Series::default()],
        ..BinaryChart::default()
    };
    let resolve = |chart: &mut BinaryChart| {
        chart.resolve_automatic_date_axis(&sheets[0], &sheets, DateSystem::Excel1900);
        chart.date_axis.is_some()
    };
    chart.series[0].formulas[2] = Some("'Source data'!$A$1".into());
    assert!(resolve(&mut chart));
    chart.series[0].formulas[2] = Some("'Missing sheet'!$A$1".into());
    assert!(resolve(&mut chart));
    chart.series[0].formulas[2] = Some("'Source data'!$A$1:$A$2".into());
    assert!(resolve(&mut chart));
    chart.series[0].formulas[2] = Some("'Source data'!$A$2".into());
    assert!(!resolve(&mut chart));
    chart.series[0].formulas[2] = Some("'Source data'!$A$1".into());
    assert!(resolve(&mut chart));
    chart.series[0].formulas[2] = None;
    chart.series[0].automatic_categories = true;
    assert!(!resolve(&mut chart));
    assert!(chart.category_auto_date);
}

#[test]
fn biff_implicit_category_labels_survive_chart_xml_conversion() {
    let series = Series {
        automatic_categories: true,
        counts: [3, 3, 0],
        ..Series::default()
    };
    let chart = BinaryChart {
        kind: "lineChart",
        series: vec![series],
        ..BinaryChart::default()
    };
    let xml = chart.xml(None, DateSystem::Excel1900).unwrap();
    let series = xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("lineChart")
        .unwrap()
        .child("ser")
        .unwrap();
    assert!(series.child("cat").is_none());
    let converted = Series::from_xml(series, false, false).unwrap();
    assert!(converted.automatic_categories);
    assert_eq!(converted.counts, [3, 3, 0]);
}

#[test]
fn biff_date_axis_maps_day_bounds_and_calendar_tick_units() {
    let fields = words(&[45000, 45100, 1, 1, 7, 0, 0, 45003, 0x10]);
    let records: Records<'_> = vec![
        (0x1003, &[0; 12]),
        (0x1018, &[0; 2]),
        (0x101d, &[0; 18]),
        (0x1033, &[]),
        (0x1062, &fields),
        (0x104e, &[14, 0]),
        (0x1034, &[]),
    ];
    let chart = BinaryChart::parse(
        &records,
        &ChartReferences::read(&[0x0a, 0, 0, 0]).unwrap(),
        "Sheet1",
        &super::xls_fonts::Fonts::default(),
    )
    .unwrap();
    let xml = chart.xml(None, DateSystem::Excel1900).unwrap();
    let plot = xml.child("chart").unwrap().child("plotArea").unwrap();
    let axis = plot.child_ns("dateAx", C).unwrap();
    let scaling = axis.child_ns("scaling", C).unwrap();
    let setting = |parent: &Element, node| {
        parent
            .child_ns(node, C)
            .unwrap()
            .attr("val")
            .unwrap()
            .to_owned()
    };
    assert_eq!(setting(scaling, "min"), "45000");
    assert_eq!(setting(scaling, "max"), "45100");
    assert_eq!(setting(axis, "crossesAt"), "45003");
    assert_eq!(setting(axis, "baseTimeUnit"), "days");
    assert_eq!(setting(axis, "majorUnit"), "1");
    assert_eq!(setting(axis, "majorTimeUnit"), "months");
    assert_eq!(setting(axis, "minorUnit"), "7");
    assert_eq!(setting(axis, "minorTimeUnit"), "days");
    assert_eq!(
        BinaryDateAxis::from_xml(axis, DateSystem::Excel1900)
            .unwrap()
            .bytes(),
        fields
    );
    assert_eq!(
        axis.child_ns("numFmt", C).unwrap().attr("sourceLinked"),
        Some("0")
    );
    assert!(BinaryDateAxis::read(&words(&[0; 9])).unwrap().is_none());
}

#[test]
fn biff_calendar_date_bounds_roundtrip_with_both_workbook_epochs() {
    for (system, base_year) in [(DateSystem::Excel1900, 1900), (DateSystem::Excel1904, 1904)] {
        for (unit, minimum, maximum, crossing) in [
            (1, "2024-02-01", "2025-03-01", "2024-07-01"),
            (2, "2024-01-01", "2026-01-01", "2025-01-01"),
        ] {
            let offset = |date: &str| {
                let year = date[..4].parse::<u16>().unwrap() - base_year;
                if unit == 1 {
                    year * 12 + date[5..7].parse::<u16>().unwrap() - 1
                } else {
                    year
                }
            };
            let fields = words(&[
                offset(minimum),
                offset(maximum),
                0,
                0,
                0,
                0,
                unit,
                offset(crossing),
                0x1c,
            ]);
            let chart = BinaryChart {
                kind: "lineChart",
                date_axis: BinaryDateAxis::read(&fields).unwrap(),
                ..Default::default()
            };
            let xml = chart.xml(None, system).unwrap();
            let axis = xml
                .child("chart")
                .unwrap()
                .child("plotArea")
                .unwrap()
                .child_ns("dateAx", C)
                .unwrap();
            let scaling = axis.child_ns("scaling", C).unwrap();
            for (parent, name, date) in [
                (scaling, "min", minimum),
                (scaling, "max", maximum),
                (axis, "crossesAt", crossing),
            ] {
                let serial = crate::date_format::iso_cell_in(date, system).unwrap().0;
                assert_eq!(
                    parent.child_ns(name, C).unwrap().attr("val"),
                    Some(serial.to_string().as_str())
                );
            }
            assert_eq!(
                BinaryDateAxis::from_xml(axis, system).unwrap().bytes(),
                fields
            );
            let mut axis = axis.clone();
            let scaling = axis.child_ns_mut("scaling", C).unwrap();
            let mid_period = crate::date_format::iso_cell_in("2024-02-15", system)
                .unwrap()
                .0;
            scaling
                .child_ns_mut("min", C)
                .unwrap()
                .set("val", &mid_period.to_string());
            assert!(BinaryDateAxis::from_xml(&axis, system).is_err());
        }
    }
}

#[test]
fn xls_automatic_date_axis_preserves_the_fixed_date_storage_unit() {
    let system = DateSystem::Excel1904;
    for (unit, minimum, maximum, crossing, minimum_serial) in [
        (0, 43212, 43426, 43304, 43212),
        (1, 1430, 1437, 1433, 43524),
    ] {
        let fields = words(&[minimum, maximum, 0, 0, 0, 0, unit, crossing, 0x3c]);
        let chart = BinaryChart {
            kind: "lineChart",
            date_axis: BinaryDateAxis::read(&fields).unwrap(),
            ..Default::default()
        };
        let xml = super::xml::parse(&chart.xml(None, system).unwrap().bytes()).unwrap();
        let axis = xml
            .child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child_ns("dateAx", C)
            .unwrap();
        assert!(axis.child_ns("baseTimeUnit", C).is_none());
        assert_eq!(
            axis.child_ns("scaling", C)
                .unwrap()
                .child_ns("min", C)
                .unwrap()
                .attr("val"),
            Some(minimum_serial.to_string().as_str())
        );
        assert_eq!(
            BinaryDateAxis::from_xml(axis, system).unwrap().bytes(),
            fields
        );
        if unit == 0 {
            let serial = |date| {
                crate::date_format::iso_cell_in(date, system)
                    .unwrap()
                    .0
                    .to_string()
            };
            let mut future = axis.clone();
            let scaling = future.child_ns_mut("scaling", C).unwrap();
            scaling
                .child_ns_mut("min", C)
                .unwrap()
                .set("val", &serial("2200-02-01"));
            scaling
                .child_ns_mut("max", C)
                .unwrap()
                .set("val", &serial("2201-03-01"));
            future
                .child_ns_mut("crossesAt", C)
                .unwrap()
                .set("val", &serial("2200-06-01"));
            let encoded = BinaryDateAxis::from_xml(&future, system).unwrap().bytes();
            assert_eq!(word(&encoded, 12).unwrap(), 1);
            assert_eq!(word(&encoded, 16).unwrap() & 0x20, 0x20);
            assert_eq!(word(&encoded, 0).unwrap(), (2200 - 1904) * 12 + 1);
            future
                .child_ns_mut("crossesAt", C)
                .unwrap()
                .set("val", &serial("2200-06-15"));
            assert!(BinaryDateAxis::from_xml(&future, system).is_err());
        }
        if unit == 1 {
            let mut edited = axis.clone();
            let mid_month = minimum_serial + 14;
            edited
                .child_ns_mut("scaling", C)
                .unwrap()
                .child_ns_mut("min", C)
                .unwrap()
                .set("val", &mid_month.to_string());
            let encoded = BinaryDateAxis::from_xml(&edited, system).unwrap().bytes();
            assert_eq!(word(&encoded, 0).unwrap(), mid_month);
            assert_eq!(word(&encoded, 12).unwrap(), 0);
            assert_eq!(word(&encoded, 16).unwrap() & 0x20, 0x20);
            let serial = |date| crate::date_format::iso_cell_in(date, system).unwrap().0 as u16;
            assert_eq!(word(&encoded, 2).unwrap(), serial("2023-10-01"));
            assert_eq!(word(&encoded, 14).unwrap(), serial("2023-06-01"));
        }
    }
}

#[test]
fn xls_date_axis_writes_the_relative_crossing_in_catserrange() {
    let doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let mut compiler = super::xls_formula::Compiler::new(sheets);
    let mut fonts = super::xls_fonts::Writer::new(&doc).unwrap();
    for (minimum, crossing, expected) in [
        (Some(45000), Some(45007), 8_i16),
        (Some(45000), Some(44998), -1),
        (None, Some(45000), 1),
        (Some(45000), None, 1),
    ] {
        let chart = BinaryChart {
            kind: "lineChart",
            date_axis: Some(BinaryDateAxis {
                auto_type: false,
                stored_auto_base: None,
                base: Some("days"),
                bounds: [minimum, None],
                intervals: [None; 2],
                crossing,
            }),
            ..Default::default()
        };
        let mut bytes = Vec::new();
        chart
            .write_formats(&mut bytes, sheets, &mut compiler, None, &mut fonts)
            .unwrap();
        let mut position = 0;
        let mut relative = None;
        let mut axis = None;
        while position < bytes.len() {
            match next(&bytes, &mut position).unwrap() {
                (0x1020, data) => relative = Some(word(data, 0).unwrap() as i16),
                (0x1062, data) => axis = Some(data),
                _ => {}
            }
        }
        let axis = axis.unwrap();
        assert_eq!(relative, Some(expected));
        assert_eq!(
            i32::from(word(axis, 14).unwrap()) - i32::from(word(axis, 0).unwrap()) + 1,
            i32::from(expected)
        );
    }
}

#[derive(Clone, Copy)]
enum AxisLine {
    Automatic,
    Custom(LineFormat),
    Hidden,
}

impl AxisLine {
    fn properties(self, axis: &Element) -> Option<Element> {
        let line = match self {
            Self::Automatic => return None,
            Self::Custom(line) => line.xml(),
            Self::Hidden => {
                let mut line = Element::new("a:ln");
                line.push(Element::new("a:noFill"));
                line
            }
        };
        let mut properties = axis.new_child("spPr");
        properties.push(line);
        Some(properties)
    }
}

#[derive(Clone, Copy)]
struct LineFormat {
    color: [u8; 3],
    style: u16,
    weight: u16,
}

const LINE_DASHES: [&str; 5] = ["solid", "dash", "dot", "dashDot", "lgDashDotDot"];
// BIFF dark, medium and light gray line patterns as DrawingML opacity.
const LINE_PATTERN_OPACITIES: [(u16, u32); 3] = [(6, 75000), (7, 50000), (8, 25000)];
// Approximate BIFF's hairline, single, double and triple weights in EMUs.
const LINE_WEIGHTS: [(u16, u32); 4] = [(0xffff, 3175), (0, 9525), (1, 19050), (2, 28575)];

impl LineFormat {
    fn write(self, out: &mut Vec<u8>, fonts: &mut super::xls_fonts::Writer) -> Result<()> {
        let [r, g, b] = self.color;
        let mut data = vec![r, g, b, 0];
        data.extend(words(&[
            self.style,
            self.weight,
            0,
            fonts.color_index(self.color)?,
        ]));
        super::legacy::record(0x1007, &data, out);
        Ok(())
    }

    fn read(data: &[u8]) -> Option<Self> {
        let color = *data.first_chunk()?;
        let style = word(data, 4).ok()?;
        let weight = word(data, 6).ok()?;
        let flags = word(data, 8).ok()?;
        (flags & 1 == 0
            && (usize::from(style) < LINE_DASHES.len()
                || LINE_PATTERN_OPACITIES
                    .iter()
                    .any(|(code, _)| *code == style))
            && LINE_WEIGHTS.iter().any(|(code, _)| *code == weight))
        .then_some(Self {
            color,
            style,
            weight,
        })
    }

    fn xml(self) -> Element {
        let width = LINE_WEIGHTS
            .iter()
            .find(|(code, _)| *code == self.weight)
            .unwrap()
            .1;
        let [r, g, b] = self.color;
        let mut line = Element::new("a:ln").with("w", &width.to_string());
        let mut fill = Element::new("a:solidFill");
        let mut color = Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}"));
        if let Some((_, opacity)) = LINE_PATTERN_OPACITIES
            .iter()
            .find(|(code, _)| *code == self.style)
        {
            color.push(Element::new("a:alpha").with("val", &opacity.to_string()));
        }
        fill.push(color);
        line.push(fill);
        let dash = LINE_DASHES
            .get(usize::from(self.style))
            .copied()
            .unwrap_or("solid");
        line.push(Element::new("a:prstDash").with("val", dash));
        line
    }
}

#[derive(Clone, Copy, Default)]
struct ValueAxis {
    values: [Option<f64>; 5],
    log_base: Option<f64>,
    reversed: bool,
    max_cross: bool,
}

impl ValueAxis {
    fn read(data: &[u8]) -> Result<Self> {
        let flags = word(data, 40)?;
        let logarithmic = flags & 32 != 0;
        let mut values = [None; 5];
        for (index, value) in values.iter_mut().enumerate() {
            if flags & (1 << index) != 0 || (index == 4 && flags & 128 != 0) {
                continue;
            }
            let start = index * 8;
            let stored = f64::from_le_bytes(data[start..start + 8].try_into().unwrap());
            // BIFF stores the bounds and crossing coordinate as base-10 exponents.
            let number = if logarithmic && matches!(index, 0 | 1 | 4) {
                10_f64.powf(stored)
            } else {
                stored
            };
            if !stored.is_finite()
                || !number.is_finite()
                || (logarithmic && matches!(index, 0 | 1 | 4) && number <= 0.)
            {
                return Err("XLS グラフの数値軸に不正な値があります".into());
            }
            *value = Some(number);
        }
        Ok(Self {
            values,
            log_base: logarithmic.then_some(10.),
            reversed: flags & 64 != 0,
            max_cross: flags & 128 != 0,
        })
    }

    fn bytes(self) -> [u8; 42] {
        let mut data = [0; 42];
        for (index, value) in self.values.into_iter().enumerate() {
            if let Some(value) = value {
                let value = if self.log_base.is_some() && matches!(index, 0 | 1 | 4) {
                    value.log10()
                } else {
                    value
                };
                data[index * 8..(index + 1) * 8].copy_from_slice(&value.to_le_bytes());
            } else {
                data[40] |= 1 << index;
            }
        }
        data[40] |= (u8::from(self.log_base.is_some()) << 5)
            | (u8::from(self.reversed) << 6)
            | (u8::from(self.max_cross) << 7);
        data
    }

    fn apply_log_extension(&mut self, data: &[u8]) -> Result<()> {
        let invalid = "XLS グラフの拡張対数軸が不正です";
        let length = u32::from_le_bytes(data.get(12..16).ok_or(invalid)?.try_into().unwrap());
        if !matches!(length, 20 | 36 | 52)
            || data.len() != 20 + length as usize
            || word(data, 0)? != 0x089e
            || data[16] != 0
            || word(data, 18)? != 1
            || self.log_base.is_none()
        {
            return Err(invalid.into());
        }
        let mut tokens = data[20..16 + length as usize].chunks_exact(16).peekable();
        for (tag, index) in [(0x55, 1), (0x56, 0)] {
            if tokens
                .peek()
                .is_some_and(|token| word(token, 2).ok() == Some(tag))
            {
                let value = Self::log_token(tokens.next().unwrap(), tag).ok_or(invalid)?;
                if value <= 0. || self.values[index].is_none() {
                    return Err(invalid.into());
                }
                self.values[index] = Some(value);
            }
        }
        let base = Self::log_token(tokens.next().ok_or(invalid)?, 0).ok_or(invalid)?;
        if !(2. ..=1000.).contains(&base) || tokens.next().is_some() {
            return Err(invalid.into());
        }
        self.log_base = Some(base);
        Ok(())
    }

    fn log_token(data: &[u8], tag: u16) -> Option<f64> {
        let value = f64::from_le_bytes(data.get(8..16)?.try_into().ok()?);
        (data[0] == 3 && word(data, 2).ok() == Some(tag) && value.is_finite()).then_some(value)
    }

    fn write_log_extension(self, out: &mut Vec<u8>) {
        let Some(base) = self.log_base.filter(|base| *base != 10.) else {
            return;
        };
        let mut data = words(&[0x089e, 0, 0, 0, 0, 0]);
        let length = 20 + 16 * self.values[..2].iter().flatten().count() as u32;
        data.extend(length.to_le_bytes());
        data.extend(words(&[0, 1]));
        for (tag, value) in [
            (0x55, self.values[1]),
            (0x56, self.values[0]),
            (0, Some(base)),
        ] {
            if let Some(value) = value {
                data.extend(words(&[3, tag, 0, 0]));
                data.extend(value.to_le_bytes());
            }
        }
        data.extend([0; 4]);
        super::legacy::record(0x089e, &data, out);
    }
}

fn calendar_categories(
    reference: &str,
    sheet: &Sheet,
    sheets: &[Sheet],
    system: DateSystem,
) -> Option<bool> {
    let Ok((source, (top, left, bottom, right), _)) =
        super::charts::chart_input_reference(sheet, sheets, reference, &BTreeMap::new())
    else {
        return None;
    };
    if (top != bottom && left != right) || (bottom - top).max(right - left) >= 65_536 {
        return None;
    }
    let mut category_is_date = None;
    for step in 0..=(bottom - top).max(right - left) {
        let row = if top == bottom { top } else { top + step };
        let col = if left == right { left } else { left + step };
        let Some(cell) = source.cell(row, col).filter(|cell| !cell.input.is_empty()) else {
            continue;
        };
        let is_date = !cell.input.starts_with('\'')
            && crate::date_format::is_calendar_format(&cell.style.number_format)
            && cell
                .number()
                .and_then(|value| crate::date_format::serial_month(value, system))
                .is_some();
        if category_is_date.is_some_and(|previous| previous != is_date) {
            return None;
        }
        category_is_date = Some(is_date);
    }
    category_is_date
}

impl BinaryChart {
    fn varies_by_point(&self) -> bool {
        // BIFF8 ignores ChartFormat.fVaried for multiple series and area charts.
        self.vary_colors && self.series.len() == 1 && self.kind != "areaChart"
    }

    fn write_group(
        &self,
        out: &mut Vec<u8>,
        style: &BinaryGroupStyle,
        order: u16,
        index: u16,
    ) -> Result<()> {
        use super::legacy::record;
        let stacked = match style.grouping {
            "stacked" => 1,
            "percentStacked" => 3,
            _ => 0,
        };
        let (id, settings) = match style.kind {
            "barChart" => (
                0x1017,
                words(&[
                    style
                        .bar_layout
                        .overlap
                        .unwrap_or(if stacked == 0 { 0 } else { 100 }) as u16,
                    style.bar_layout.gap_width,
                    (stacked << 1) | u16::from(style.transpose),
                ]),
            ),
            "lineChart" => (0x1018, words(&[stacked])),
            "areaChart" => (0x101a, words(&[stacked])),
            "pieChart" | "doughnutChart" => (
                0x1019,
                words(&[self.angle, self.hole, u16::from(self.pie_leader_lines) << 1]),
            ),
            "scatterChart" => (0x101b, words(&[100, 1, 0])),
            "bubbleChart" => {
                let (scale, by_area, show_negative) =
                    self.bubble_options.unwrap_or((100, true, false));
                (
                    0x101b,
                    words(&[
                        scale,
                        if by_area { 1 } else { 2 },
                        1 | (u16::from(show_negative) << 1),
                    ]),
                )
            }
            "radarChart" => (
                if self.radar_filled { 0x1040 } else { 0x103e },
                words(&[u16::from(!self.radar_hide_labels), 0]),
            ),
            _ => return Err("この種類のグラフは XLS に保存できません".into()),
        };
        let varied = if self.groups.is_empty() {
            self.varies_by_point()
        } else {
            style.vary_colors
                && style.kind != "areaChart"
                && self
                    .series
                    .iter()
                    .filter(|series| series.group == Some(index))
                    .count()
                    == 1
        };
        let mut format = [0; 20];
        format[16] = u8::from(varied);
        format[18..20].copy_from_slice(&order.to_le_bytes());
        record(0x1014, &format, out);
        record(0x1033, &[], out);
        record(id, &settings, out);
        record(0x1022, &[], out);
        Ok(())
    }

    fn write_axes(&self, out: &mut Vec<u8>, fonts: &mut super::xls_fonts::Writer) -> Result<()> {
        use super::legacy::record;
        for axis in [0, 1] {
            let mut header = [0; 18];
            header[0] = axis;
            record(0x101d, &header, out);
            record(0x1033, &[], out);
            if axis == 0 && !matches!(self.kind, "scatterChart" | "bubbleChart") {
                record(
                    0x1020,
                    &words(&[
                        match (self.category_crossing, &self.date_axis) {
                            (Some(CategoryCrossing::Last), _) => 1,
                            (_, Some(date)) => date.category_crossing()?,
                            (Some(CategoryCrossing::Index(index)), _) => index,
                            _ => 1,
                        },
                        self.category_intervals[0].max(1),
                        self.category_intervals[1].max(1),
                        (u16::from(self.category_reversed) << 2)
                            | u16::from(self.category_between.unwrap_or(false))
                            | (u16::from(matches!(
                                self.category_crossing,
                                Some(CategoryCrossing::Last)
                            )) << 1),
                    ]),
                    out,
                );
                let dates = self.date_axis.as_ref().map(BinaryDateAxis::bytes);
                let category = words(&[
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    u16::from(self.category_auto_date) << 7,
                ]);
                record(0x1062, dates.as_deref().unwrap_or(&category), out);
            } else {
                let range = self.value_axes[usize::from(axis)]
                    .unwrap_or_default()
                    .bytes();
                record(0x101f, &range, out);
            }
            if let Some(code) = &self.axis_formats[usize::from(axis)] {
                record(0x104e, &words(&[fonts.number_format(code)?]), out);
            }
            let index = usize::from(axis);
            let color = self.axis_label_colors[index];
            let rotation = self.axis_label_rotations[index];
            if let Some(settings) = self.axis_ticks[index]
                .or_else(|| (color.is_some() || rotation.is_some()).then_some([0, 0, 3]))
            {
                let mut tick = [0; 30];
                tick[..3].copy_from_slice(&settings);
                tick[3] = 1;
                tick[24] = 0x23;
                tick[26] = 0x4d;
                if let Some(color) = color {
                    tick[4..7].copy_from_slice(&color);
                    tick[24] &= !1;
                    tick[26..28].copy_from_slice(&fonts.color_index(color)?.to_le_bytes());
                }
                if let Some(degrees) = rotation {
                    let angle = match degrees {
                        STACKED_TICK_ROTATION => STACKED_TICK_ROTATION,
                        1.. => degrees + 90,
                        _ => -degrees,
                    };
                    tick[24] &= !0x20;
                    tick[28..30].copy_from_slice(&(angle as u16).to_le_bytes());
                }
                record(0x101e, &tick, out);
            }
            if let Some(style) = &self.axis_label_fonts[index] {
                record(0x1026, &words(&[fonts.chart_font(style)?]), out);
            }
            for (slot, line) in self.axis_lines[usize::from(axis)].into_iter().enumerate() {
                let Some(line) = line else { continue };
                record(0x1021, &words(&[slot as u16]), out);
                match line {
                    AxisLine::Automatic => record(0x1007, &words(&[0, 0, 0, 0, 9, 0x4d]), out),
                    AxisLine::Custom(line) => line.write(out, fonts)?,
                    AxisLine::Hidden => record(0x1007, &words(&[0, 0, 5, 0xffff, 8, 0x4d]), out),
                }
            }
            if let Some(value_axis) = self.value_axes[usize::from(axis)] {
                value_axis.write_log_extension(out);
            }
            record(0x1034, &[], out);
        }
        Ok(())
    }

    fn write_axis_titles(
        &self,
        out: &mut Vec<u8>,
        sheets: &[Sheet],
        compiler: &mut super::xls_formula::Compiler,
        fonts: &mut super::xls_fonts::Writer,
        (axis_parent, future_started): (u16, bool),
    ) -> Result<bool> {
        use super::legacy::record;
        let mut axis_future_records = false;
        for (index, title) in self.axis_titles.iter().enumerate() {
            let reference = self.axis_title_references[index].as_deref();
            if title.is_empty() && reference.is_none() {
                continue;
            }
            let mut text = [0; 32];
            text[..4].copy_from_slice(&[2, 2, 1, 0]);
            text[24] = 0x81;
            if let Some(style) = &self.axis_title_styles[index] {
                text[4..7].copy_from_slice(&style.color);
                text[24] &= !1;
                text[26..28].copy_from_slice(&fonts.color_index(style.color)?.to_le_bytes());
            }
            record(0x1025, &text, out);
            record(0x1033, &[], out);
            let [x, y] = self.axis_title_offsets[index];
            record(
                0x104f,
                &words(&[2, 2, x as u16, 0, y as u16, 0, 0, 0, 0, 0]),
                out,
            );
            if let Some(style) = &self.axis_title_styles[index] {
                record(0x1026, &words(&[fonts.chart_font(&style.style())?]), out);
            }
            write_source(out, 0, reference, sheets, compiler)?;
            if reference.is_none() {
                write_series_text(out, title)?;
            }
            record(0x1027, &words(&[3 - index as u16, 0, 0]), out);
            let position = self.axis_title_positions[index];
            if position.iter().any(Option::is_some) {
                if !axis_future_records {
                    if !future_started {
                        write_chart_future_header(out);
                    }
                    record(0x0852, &words(&[0x0852, 0, 0, 0, axis_parent, 0]), out);
                    axis_future_records = true;
                }
                write_title_layout(out, position, [x, y], Some(index as u16));
            }
            record(0x1034, &[], out);
        }
        Ok(axis_future_records)
    }

    fn write_formats(
        &self,
        out: &mut Vec<u8>,
        sheets: &[Sheet],
        compiler: &mut super::xls_formula::Compiler,
        size: Option<[f32; 2]>,
        fonts: &mut super::xls_fonts::Writer,
    ) -> Result<()> {
        use super::legacy::record;
        let mut bounds = [0; 16];
        if let Some(size) = size {
            for (position, points) in [8, 12].into_iter().zip(size) {
                let fixed = (f64::from(points) * 65536.).round();
                if !(1. ..=f64::from(i32::MAX)).contains(&fixed) {
                    return Err("XLS グラフシートの印刷可能領域が不正です".into());
                }
                bounds[position..position + 4].copy_from_slice(&(fixed as i32).to_le_bytes());
            }
        }
        record(0x1002, &bounds, out);
        record(0x1033, &[], out);
        record(0x00a0, &words(&[1, 1]), out);
        record(0x1064, &[0, 0, 1, 0, 0, 0, 1, 0], out);
        for (index, series) in self.series.iter().enumerate() {
            series.write(
                out,
                sheets,
                compiler,
                matches!(self.kind, "scatterChart" | "bubbleChart"),
                (
                    index as u16,
                    fonts,
                    self.kind == "scatterChart" && !self.scatter_connected,
                ),
            )?;
        }
        let flags = 1 | (u8::from(self.visible_only.unwrap_or(true)) << 1);
        let blank = match self.blank_mode {
            ChartBlankMode::Gap => 0,
            ChartBlankMode::Zero => 1,
            ChartBlankMode::Span => 2,
        };
        record(0x1044, &[flags, 0, blank, 0], out);
        record(
            0x1046,
            &words(&[1 + u16::from(self.secondary_axes.is_some())]),
            out,
        );
        record(0x1041, &[0; 18], out);
        record(0x1033, &[], out);
        record(
            0x104f,
            &words(&[2, 2, 400, 0, 300, 0, 3000, 0, 3200, 0]),
            out,
        );
        let mut axis_future_records = false;
        if !matches!(self.kind, "pieChart" | "doughnutChart") {
            self.write_axes(out, fonts)?;
            axis_future_records =
                self.write_axis_titles(out, sheets, compiler, fonts, (0, false))?;
        }
        if let Some(first) = self.groups.first() {
            self.write_group(out, &first.style, first.order, 0)?;
        } else {
            self.write_group(out, &self.group_style(), 0, 0)?;
        }
        let legend_future_records = self.legend
            && (self
                .legend_side
                .is_some_and(|side| side != LegendPosition::Right)
                || self.legend_position_fractions.iter().any(Option::is_some)
                || self.legend_size_factors.iter().any(Option::is_some));
        if self.legend {
            let [manual_x, manual_y] = self.legend_origin;
            let (x, y) = (manual_x.unwrap_or(3400), manual_y.unwrap_or(1400));
            // The legacy rectangle dimensions are ignored by readers. Keep
            // their checksum contribution independent of the display DPI.
            let [dx, dy] = if legend_future_records {
                [0, 0]
            } else {
                [450, 1000]
            };
            let mut legend: Vec<u8> = [u32::from(x), u32::from(y), dx, dy]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            let flags = 0x02
                | u8::from(manual_x.is_none() && manual_y.is_none())
                | (u8::from(manual_x.is_none()) << 2)
                | (u8::from(manual_y.is_none()) << 3)
                | (u8::from(
                    self.legend_size_points.is_none()
                        && !matches!(
                            self.legend_side,
                            Some(LegendPosition::Top | LegendPosition::Bottom)
                        ),
                ) << 4);
            legend.extend([3, 1, flags, 0]);
            record(0x1015, &legend, out);
            record(0x1033, &[], out);
            let [width, height] = self.legend_size_points.unwrap_or_default();
            let mode = if self.legend_size_points.is_some() {
                1
            } else {
                2
            };
            record(
                0x104f,
                &words(&[5, mode, x, 0, y, 0, width, 0, height, 0]),
                out,
            );
            if let Some(style) = &self.legend_text {
                let mut text = [0; 32];
                text[..4].copy_from_slice(&[2, 2, 1, 0]);
                text[4..7].copy_from_slice(&style.color);
                text[24] = 0x80;
                text[26..28].copy_from_slice(&fonts.color_index(style.color)?.to_le_bytes());
                record(0x1025, &text, out);
                record(0x1033, &[], out);
                record(0x104f, &words(&[2, 2, 0, 0, 0, 0, 0, 0, 0, 0]), out);
                record(0x1026, &words(&[fonts.chart_font(style)?]), out);
                write_source(out, 0, None, sheets, compiler)?;
                record(0x1034, &[], out);
            }
            if legend_future_records
                || self.legend_fill.is_some()
                || self.legend_no_fill
                || self.legend_line.is_some()
                || self.legend_no_line
            {
                let frame_flags = u16::from(mode == 2) | (u16::from(flags & 1 != 0) << 1);
                record(0x1032, &words(&[0, frame_flags]), out);
                record(0x1033, &[], out);
                if let Some(line) = self.legend_line {
                    line.write(out, fonts)?;
                } else {
                    record(0x1007, &words(&[0, 0, 5, 0xffff, 8, 0x4d]), out);
                }
                let [r, g, b] = self.legend_fill.unwrap_or([255; 3]);
                let mut fill = vec![r, g, b, 0, 255, 255, 255, 0];
                fill.extend(words(&[
                    u16::from(self.legend_fill.is_some()),
                    0,
                    fonts.color_index([r, g, b])?,
                    fonts.color_index([255; 3])?,
                ]));
                record(0x100a, &fill, out);
                record(0x1034, &[], out);
            }
            if legend_future_records {
                if !axis_future_records {
                    write_chart_future_header(out);
                }
                let side = match self.legend_side {
                    Some(LegendPosition::Bottom) => 0,
                    Some(LegendPosition::TopRight) => 1,
                    Some(LegendPosition::Top) => 2,
                    Some(LegendPosition::Left) => 4,
                    _ => 3,
                };
                let checksum = u32::from(x)
                    ^ u32::from(y)
                    ^ u32::from(flags & 4 != 0)
                    ^ u32::from(flags & 8 != 0)
                    ^ u32::from(mode == 2);
                let mut layout = [0; 60];
                layout[..2].copy_from_slice(&CHART_LABEL_LAYOUT.to_le_bytes());
                layout[12..16].copy_from_slice(&checksum.to_le_bytes());
                layout[16] = side << 1;
                for (axis, (value, mode)) in self
                    .legend_position_fractions
                    .into_iter()
                    .map(|value| match value {
                        Some((edge, fraction)) => (Some(fraction), if edge { 2 } else { 1 }),
                        None => (None, 0),
                    })
                    .chain(self.legend_size_factors.into_iter().map(|value| (value, 1)))
                    .enumerate()
                {
                    if let Some(value) = value {
                        layout[18 + axis * 2] = mode;
                        let offset = 26 + axis * 8;
                        layout[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
                    }
                }
                record(0x0852, &words(&[0x0852, 0, 5, 0, 0, 0]), out);
                record(0x0852, &words(&[0x0852, 0, 9, 1, 0, 0]), out);
                record(CHART_LABEL_LAYOUT, &layout, out);
                record(0x0853, &words(&[0x0853, 0, 9, 0, 0, 0]), out);
                record(0x0853, &words(&[0x0853, 0, 5, 0, 0, 0]), out);
            }
            record(0x1034, &[], out);
        }
        if let Some(style) = self.pie_leader_line_style {
            record(0x101c, &words(&[3]), out);
            match style {
                AxisLine::Custom(line) => line.write(out, fonts)?,
                AxisLine::Hidden => record(0x1007, &words(&[0, 0, 5, 0xffff, 8, 0x4d]), out),
                AxisLine::Automatic => record(0x1007, &words(&[0, 0, 0, 0, 9, 0x4d]), out),
            }
        }
        record(0x1034, &[], out);
        for (index, group) in self
            .groups
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(_, group)| group.axis_parent == 0)
        {
            self.write_group(out, &group.style, group.order, index as u16)?;
            record(0x1034, &[], out);
        }
        if axis_future_records {
            record(0x0853, &words(&[0x0853, 0, 0, 0, 0, 0]), out);
        }
        record(0x1034, &[], out);
        if let Some(secondary) = &self.secondary_axes {
            let mut parent = [0; 18];
            parent[0] = 1;
            record(0x1041, &parent, out);
            record(0x1033, &[], out);
            record(
                0x104f,
                &words(&[2, 2, 400, 0, 300, 0, 3000, 0, 3200, 0]),
                out,
            );
            secondary.write_axes(out, fonts)?;
            let secondary_future_records = secondary.write_axis_titles(
                out,
                sheets,
                compiler,
                fonts,
                (1, axis_future_records || legend_future_records),
            )?;
            for (index, group) in self
                .groups
                .iter()
                .enumerate()
                .filter(|(_, group)| group.axis_parent == 1)
            {
                self.write_group(out, &group.style, group.order, index as u16)?;
                record(0x1034, &[], out);
            }
            if secondary_future_records {
                record(0x0853, &words(&[0x0853, 0, 0, 0, 0, 0]), out);
                axis_future_records = true;
            }
            record(0x1034, &[], out);
        }
        let mut point_future_records = false;
        for (series_index, series) in self.series.iter().enumerate() {
            let labels = std::iter::once((
                0xffff,
                false,
                series.pie_label_position,
                series.pie_label_flags,
                series.pie_label_separator.as_deref(),
                None,
                None,
                [None; 2],
                series.pie_label_style.as_ref(),
                series.pie_label_frame,
                series.pie_label_show_key,
                series.pie_label_number_format.as_ref(),
            ))
            .chain(series.point_formats.iter().map(|(&index, point)| {
                (
                    index,
                    point.pie_label_hidden,
                    point.pie_label_position,
                    point.pie_label_flags.or(series.pie_label_flags),
                    point.pie_label_separator.as_deref(),
                    point.pie_label_text.as_deref(),
                    point.pie_label_reference.as_deref(),
                    point.pie_label_manual_position,
                    point.pie_label_style.as_ref(),
                    point.pie_label_frame,
                    point.pie_label_show_key,
                    point.pie_label_number_format.as_ref(),
                )
            }));
            for (
                point,
                hidden,
                position,
                flags,
                separator,
                custom_text,
                reference,
                manual,
                style,
                frame,
                show_key,
                number_format,
            ) in labels
            {
                let moved = manual.iter().any(Option::is_some);
                if !hidden
                    && position.is_none()
                    && separator.is_none()
                    && custom_text.is_none()
                    && reference.is_none()
                    && !moved
                    && style.is_none()
                    && frame.is_none()
                    && show_key.is_none()
                    && number_format.is_none()
                {
                    continue;
                }
                let flags = flags.unwrap_or_default();
                let value = flags & 1 != 0;
                let category = flags & 0x14 != 0;
                let percent = flags & 6 != 0;
                let name = flags & 0x40 != 0;
                let bubble_size = flags & 0x20 != 0;
                let mut text = [0; 32];
                text[..4].copy_from_slice(&[2, 2, 1, 0]);
                let show_key = show_key.or(series.pie_label_show_key).unwrap_or_default();
                text[24] = 0x91
                    | (u8::from(hidden) << 6)
                    | (u8::from(value && !percent) << 2)
                    | (u8::from(show_key) << 1);
                text[25] = (u8::from(percent && category && !value && !name && !bubble_size) << 1)
                    | (u8::from(percent) << 2)
                    | (u8::from(bubble_size && !percent && !value && !category) << 3)
                    | (u8::from(category && !value && (!percent || (!name && !bubble_size))) << 4);
                if custom_text.is_some() || reference.is_some() {
                    text[24] &= !0x10; // The label text was edited by the user.
                }
                text[26] = 0x4d;
                let style = style.or(series.pie_label_style.as_ref());
                if let Some(style) = style {
                    text[4..7].copy_from_slice(&style.color);
                    text[24] &= !1;
                    text[26..28].copy_from_slice(&fonts.color_index(style.color)?.to_le_bytes());
                }
                text[28] = if moved {
                    0xa
                } else {
                    position.or(series.pie_label_position).unwrap_or_default()
                };
                record(0x1025, &text, out);
                record(0x1033, &[], out);
                record(0x104f, &words(&[2, 2, 0, 0, 0, 0, 0, 0, 0, 0]), out);
                if let Some(style) = style {
                    record(0x1026, &words(&[fonts.chart_font(style)?]), out);
                }
                let format = number_format.or(series.pie_label_number_format.as_ref());
                let (source_linked, format_id) = if let Some(format) = format {
                    (format.source_linked, fonts.number_format(&format.code)?)
                } else {
                    (true, 0)
                };
                write_chart_reference(
                    out,
                    0,
                    reference,
                    sheets,
                    compiler,
                    (source_linked, format_id),
                )?;
                if let Some(custom_text) = custom_text.filter(|_| reference.is_none()) {
                    write_series_text(out, custom_text)?;
                }
                if let Some(frame) = frame.or(series.pie_label_frame) {
                    frame.write(out, fonts, moved)?;
                }
                record(0x1027, &words(&[4, series_index as u16, point]), out);
                let options = u16::from(name)
                    | (u16::from(category) << 1)
                    | (u16::from(value) << 2)
                    | (u16::from(percent) << 3)
                    | (u16::from(bubble_size) << 4);
                let separator = separator
                    .or(series.pie_label_separator.as_deref())
                    .unwrap_or_else(|| default_pie_label_separator(flags));
                let separator: Vec<_> = separator.encode_utf16().collect();
                // A BIFF8 record can hold 8,224 payload bytes.
                if separator.len() > 4103 {
                    return Err("XLS データラベルの区切り文字が長すぎます".into());
                }
                let mut contents = words(&[0x086b, 0, 0, 0, 0, 0, options, separator.len() as u16]);
                if !separator.is_empty() {
                    contents.push(1);
                    contents.extend(separator.into_iter().flat_map(u16::to_le_bytes));
                }
                record(0x086b, &contents, out);
                if moved {
                    if !point_future_records && !axis_future_records && !legend_future_records {
                        write_chart_future_header(out);
                    }
                    point_future_records = true;
                    record(
                        0x0852,
                        &words(&[0x0852, 0, 2, 5, point, series_index as u16]),
                        out,
                    );
                    write_attached_label_layout(out, manual, title_layout_checksum([0, 0], true));
                    record(0x0853, &words(&[0x0853, 0, 2, 0, 0, 0]), out);
                }
                record(0x1034, &[], out);
            }
        }
        let mut title_future_records = false;
        if !self.title.is_empty() || self.title_reference.is_some() {
            let mut text = [0; 32];
            text[..4].copy_from_slice(&[2, 2, 1, 0]);
            text[24..26].copy_from_slice(&0x0081u16.to_le_bytes());
            if let Some(style) = &self.title_style {
                text[4..7].copy_from_slice(&style.color);
                text[24] &= !1;
                text[26..28].copy_from_slice(&fonts.color_index(style.color)?.to_le_bytes());
            }
            record(0x1025, &text, out);
            record(0x1033, &[], out);
            // Pos stores offsets from the default position. CrtLayout12 stores
            // the exact coordinates, including those measured from the chart edge.
            let [x, y] = self.title_position.map(|coordinate| {
                coordinate
                    .filter(|coordinate| !coordinate.edge)
                    .map_or(0, |coordinate| {
                        (f64::from(coordinate.millionths) / 250.).round() as i16
                    })
            });
            record(
                0x104f,
                &words(&[2, 2, x as u16, 0, y as u16, 0, 0, 0, 0, 0]),
                out,
            );
            if let Some(style) = &self.title_style {
                record(0x1026, &words(&[fonts.chart_font(&style.style())?]), out);
            }
            write_source(out, 0, self.title_reference.as_deref(), sheets, compiler)?;
            if self.title_reference.is_none() {
                write_series_text(out, &self.title)?;
            }
            record(0x1027, &words(&[1, 0, 0]), out);
            title_future_records = self.title_position.iter().any(Option::is_some);
            if title_future_records {
                if !axis_future_records && !legend_future_records && !point_future_records {
                    write_chart_future_header(out);
                }
                write_title_layout(out, self.title_position, [x, y], None);
            }
            record(0x1034, &[], out);
        }
        if axis_future_records
            || title_future_records
            || legend_future_records
            || point_future_records
        {
            record(0x0853, &words(&[0x0853, 0, 0x000d, 0, 0, 0]), out);
        }
        record(0x1034, &[], out);
        Ok(())
    }

    fn write_cache(&self, out: &mut Vec<u8>, sheet: &Sheet) -> Result<()> {
        use super::legacy::record;
        let numeric_x = matches!(self.kind, "scatterChart" | "bubbleChart");
        let rows = self
            .series
            .iter()
            .flat_map(|series| series.counts)
            .max()
            .unwrap_or(0);
        let mut cache = Vec::new();
        let mut dimensions = Vec::new();
        dimensions.extend(0u32.to_le_bytes());
        dimensions.extend(u32::from(rows).to_le_bytes());
        dimensions.extend(0u16.to_le_bytes());
        dimensions.extend((self.series.len() as u16).to_le_bytes());
        dimensions.extend(0u16.to_le_bytes());
        record(0x0200, &dimensions, &mut cache);
        for index in 0..3 {
            record(0x1065, &((index + 1) as u16).to_le_bytes(), &mut cache);
            for (series_index, series) in self.series.iter().enumerate() {
                let local = series.formulas[index + 1]
                    .as_deref()
                    .and_then(super::charts::qualified_chart_area)
                    .is_some_and(|(name, _)| sheet_names_match(&name, &sheet.name));
                if local || (index == 1 && series.automatic_categories) {
                    continue;
                }
                for (&point, value) in &series.points[index] {
                    write_cache_point(
                        &mut cache,
                        point as u16,
                        series_index as u16,
                        value,
                        index != 1 || numeric_x,
                    )?;
                }
            }
        }
        out.extend(cache);
        Ok(())
    }
}

pub(super) type EmbeddedChart = ([AnchorPoint; 2], bool, Vec<u8>);

pub(super) fn embedded_anchor(sheet: &Sheet, anchor: DrawingAnchor) -> Result<[AnchorPoint; 2]> {
    let [x, y, width, height] = anchor.bounds(sheet).ok_or("XLS グラフの配置が不正です")?;
    if let DrawingAnchor::TwoCell { from, to } = anchor {
        return Ok([from, to]);
    }
    let locate = |coordinate: f32, limit: u32, origin: fn(&Sheet, u32) -> f32| {
        if !coordinate.is_finite() || coordinate >= origin(sheet, limit + 1) {
            return Err("XLS グラフの配置がシートの範囲外です");
        }
        let (mut first, mut last) = (1, limit);
        while first < last {
            let middle = first + (last - first).div_ceil(2);
            if origin(sheet, middle) <= coordinate {
                first = middle;
            } else {
                last = middle - 1;
            }
        }
        Ok((first, coordinate - origin(sheet, first)))
    };
    let point = |x, y| -> Result<AnchorPoint> {
        let (column, x_offset) = locate(x, 256, Sheet::column_x)?;
        let (row, y_offset) = locate(y, 65_536, Sheet::row_y)?;
        Ok(AnchorPoint {
            row,
            column,
            x_offset,
            y_offset,
        })
    };
    Ok([point(x, y)?, point(x + width, y + height)?])
}

pub(super) fn write_embedded(
    sheet: &Sheet,
    sheets: &[Sheet],
    compiler: &mut super::xls_formula::Compiler,
    saved_legend_layouts: &mut Vec<SavedLegend>,
    fonts: &mut super::xls_fonts::Writer,
) -> Result<Vec<EmbeddedChart>> {
    let mut output = Vec::with_capacity(sheet.charts.len());
    if sheet.charts.is_empty() {
        return Ok(output);
    }
    let mut page_setup = Vec::new();
    let mut inherited_sheet = Sheet::new(&sheet.name);
    inherited_sheet.print = sheet.print.clone();
    inherited_sheet.print.paper_source = None;
    inherited_sheet.print.duplex = None;
    inherited_sheet.legacy_printer_paper = sheet.legacy_printer_paper.clone();
    write_chart_page_setup(&inherited_sheet, &mut page_setup)?;
    for (index, chart) in sheet.charts.iter().enumerate() {
        let placement = chart.placement(sheet, index);
        let size = placement.bounds(sheet).map(|[_, _, w, h]| [w, h]);
        let anchor = embedded_anchor(sheet, placement)?;
        let binary = chart_for_write(chart, sheet, sheets, size)?;
        saved_legend_layouts.push(SavedLegend::new(chart, &binary, size));
        let mut records = Vec::new();
        super::legacy::bof(0x0020, &mut records);
        super::xls_print::write_header_pictures(&chart.xls_header_pictures, &mut records)?;
        let print = super::charts::chart_print_settings(sheet, chart);
        if let Some(settings) = &print
            && ((!settings.feed_inheritance[0]
                && settings.print.paper_source.is_none()
                && sheet.print.paper_source.is_some())
                || (!settings.feed_inheritance[1]
                    && settings.print.duplex.is_none()
                    && sheet.print.duplex.is_some()))
        {
            return Err(
                "グラフだけでプリンター既定値を使う設定を保持するには、XLSX で保存してください"
                    .into(),
            );
        }
        let chart_sheet = print.as_ref().map(|settings| {
            let mut chart_sheet = Sheet::new(&sheet.name);
            chart_sheet.print = settings.print.clone();
            chart_sheet.chart_print_centering = settings.centering;
            // A missing field in the embedded printer record inherits from
            // the worksheet. An effective value would turn it into an override.
            if settings.feed_inheritance[0] {
                chart_sheet.print.paper_source = None;
            }
            if settings.feed_inheritance[1] {
                chart_sheet.print.duplex = None;
            }
            if chart_sheet.print.automatic_paper {
                chart_sheet.print.automatic_paper = sheet.print.automatic_paper;
                chart_sheet.legacy_printer_paper = sheet.legacy_printer_paper.clone();
            }
            chart_sheet
        });
        if let Some(chart_sheet) = &chart_sheet {
            write_chart_page_setup(chart_sheet, &mut records)?;
        } else {
            records.extend_from_slice(&page_setup);
        }
        let print_size = print
            .as_ref()
            .map_or(XlsChartPrintSize::Proportional, |settings| {
                settings.print_size
            });
        write_print_size(print_size, &mut records);
        super::xls_print::write_header_footer(chart_sheet.as_ref().unwrap_or(sheet), &mut records)?;
        super::legacy::record(0x1001, &[0, 0], &mut records);
        let print_dimensions = print
            .and_then(|settings| settings.actual_print_dimensions)
            .or(if print_size == XlsChartPrintSize::Actual {
                size
            } else {
                None
            });
        binary.write_formats(&mut records, sheets, compiler, print_dimensions, fonts)?;
        binary.write_cache(&mut records, sheet)?;
        super::legacy::record(0x000a, &[], &mut records);
        output.push((anchor, chart.skip_print, records));
    }
    Ok(output)
}

fn write_print_size(size: XlsChartPrintSize, records: &mut Vec<u8>) {
    let mode: u16 = match size {
        XlsChartPrintSize::FillPage => 1,
        XlsChartPrintSize::Proportional => 2,
        XlsChartPrintSize::Actual => 3,
    };
    super::legacy::record(0x0033, &mode.to_le_bytes(), records);
}

fn write_chart_page_setup(
    sheet: &Sheet,
    records: &mut Vec<u8>,
) -> Result<super::xls_print::SavedPrintRecords> {
    let mut print_records = Vec::new();
    let saved = super::xls_print::write(sheet, false, &mut print_records)?;
    let centering = sheet.chart_print_centering.unwrap_or([true; 2]);
    let mut offset = 0;
    let mut printer_continuation = false;
    while offset < print_records.len() {
        let (kind, data) = next(&print_records, &mut offset)?;
        let keep = matches!(kind, 0x14 | 0x15 | 0x26..=0x29 | 0x4d | 0x83 | 0x84 | 0xa1)
            || (printer_continuation && kind == 0x3c);
        printer_continuation = keep && matches!(kind, 0x4d | 0x3c);
        if matches!(kind, 0x83 | 0x84) {
            let centered = u16::from(centering[usize::from(kind == 0x84)]);
            super::legacy::record(kind, &centered.to_le_bytes(), records);
        } else if keep {
            super::legacy::record(kind, data, records);
        }
    }
    Ok(saved)
}

pub(super) fn write_chart_sheet(
    sheet: &Sheet,
    sheets: &[Sheet],
    compiler: &mut super::xls_formula::Compiler,
    selected: bool,
    saved_legend_layouts: &mut Vec<SavedLegend>,
    fonts: &mut super::xls_fonts::Writer,
) -> Result<(Vec<u8>, super::xls_print::SavedPrintRecords, Option<usize>)> {
    use super::legacy::{bof, record};
    let [chart] = sheet.charts.as_slice() else {
        return Err("XLS グラフシートにはグラフが1個必要です".into());
    };
    if !sheet.cells.is_empty() || !sheet.legacy_notes.is_empty() || chart.skip_print {
        return Err("このグラフシートの内容を保持するには XLSX で保存してください".into());
    }
    let (width, height) = sheet.print.size();
    let margins = sheet.print.page_margins();
    let paper_size = [
        width - margins.left - margins.right,
        height - margins.top - margins.bottom,
    ];
    let size = chart
        .anchor
        .as_ref()
        .and_then(|anchor| anchor.bounds(sheet))
        .map_or(paper_size, |[_, _, w, h]| [w, h]);
    let binary = chart_for_write(chart, sheet, sheets, Some(size))?;
    saved_legend_layouts.push(SavedLegend::new(chart, &binary, Some(size)));
    let mut records = Vec::new();
    bof(0x0020, &mut records);
    let tab_color_offset = super::xls_print::write_sheet_tab_color(sheet, &mut records);
    super::xls_print::write_header_pictures(&sheet.xls_header_pictures, &mut records)?;
    let saved = write_chart_page_setup(sheet, &mut records)?;
    write_print_size(sheet.xls_chart_print_size, &mut records);
    super::xls_print::write_header_footer(sheet, &mut records)?;
    record(0x1001, &[0, 0], &mut records);
    let print_dimensions = super::charts::chart_actual_print_dimensions(chart).unwrap_or(size);
    binary.write_formats(
        &mut records,
        sheets,
        compiler,
        Some(print_dimensions),
        fonts,
    )?;
    binary.write_cache(&mut records, sheet)?;
    let mut window = [0; 18];
    // Keep the WINDOW2 display flag carried by Excel's standalone chart sheets.
    let flags = (u16::from(selected) * 0x0600) | u16::from(sheet.show_formulas);
    window[..2].copy_from_slice(&flags.to_le_bytes());
    record(0x023e, &window, &mut records);
    record(0x000a, &[], &mut records);
    Ok((records, saved, tab_color_offset))
}

#[derive(Clone, Copy, Default)]
struct LegendGeometry {
    origin: [Option<u16>; 2],
    position_fractions: [Option<(bool, f64)>; 2],
    size_points: Option<[u16; 2]>,
    size_factors: [Option<f64>; 2],
}

pub(super) struct SavedLegend {
    layout: Option<[Option<u32>; 4]>,
    line_width: Option<u32>,
}

impl SavedLegend {
    fn new(chart: &Chart, binary: &BinaryChart, chart_size: Option<[f32; 2]>) -> Self {
        let line_width = binary
            .legend_line
            .filter(|_| chart.edits.legend_paint[2])
            .and_then(|line| {
                LINE_WEIGHTS
                    .iter()
                    .find_map(|&(code, emu)| (code == line.weight).then_some(emu))
            });
        Self {
            layout: saved_legend_edit(chart, binary, chart_size),
            line_width,
        }
    }

    pub(super) fn apply(self, chart: &mut Chart) {
        if let Some(layout) = self.layout {
            chart.edits.legend_layout = Some(layout);
        }
        if let Some(width) = self.line_width
            && let Some(line) = &mut chart.legend_line
        {
            line.outline.width_emu = Some(width);
        }
    }
}

fn saved_legend_edit(
    chart: &Chart,
    binary: &BinaryChart,
    chart_size: Option<[f32; 2]>,
) -> Option<[Option<u32>; 4]> {
    chart.edits.legend_layout?;
    let [x, y] = [0, 1].map(|axis| {
        binary.legend_position_fractions[axis]
            .and_then(|(edge, value)| edge.then_some((value * 1_000_000.).round() as u32))
            .or_else(|| binary.legend_origin[axis].map(|value| u32::from(value) * 250))
    });
    let sizes = binary
        .legend_size_points
        .zip(chart_size)
        .map_or([None; 2], |(points, size)| {
            [0, 1].map(|axis| {
                Some((f64::from(points[axis]) * 1_000_000. / f64::from(size[axis])).round() as u32)
            })
        });
    let [w, h] = [0, 1].map(|axis| {
        binary.legend_size_factors[axis]
            .map(|fraction| (fraction * 1_000_000.).round() as u32)
            .or(sizes[axis])
    });
    Some([x, y, w, h])
}

fn manual_legend_geometry(
    layout: &Element,
    chart_size: Option<[f32; 2]>,
) -> Option<LegendGeometry> {
    let manual = layout.child("manualLayout")?;
    if layout.elements().count() != 1 {
        return None;
    }
    let position = |axis, mode| {
        if manual.child(axis).is_none() && manual.child(mode).is_none() {
            return Some(None);
        }
        let edge = match manual
            .child(mode)
            .and_then(|node| node.attr("val"))
            .map(str::trim)
        {
            Some("edge") => true,
            None | Some("factor") => false,
            _ => return None,
        };
        let value = manual.child(axis)?.attr("val")?.parse::<f64>().ok()?;
        let minimum = if edge { 0. } else { -1. };
        (minimum..=1.)
            .contains(&value)
            .then_some(Some((edge, value)))
    };
    let edges = [position("x", "xMode")?, position("y", "yMode")?];
    let origin = edges.map(|value| {
        value.and_then(|(edge, value)| edge.then_some((value * 4000.).round().min(3999.) as u16))
    });
    let position_fractions = [0, 1].map(|axis| {
        edges[axis].filter(|&(_, value)| {
            origin[axis]
                .is_none_or(|legacy| (value - f64::from(legacy) / 4000.).abs() >= 0.000_000_1)
        })
    });
    let position_elements = ["x", "xMode", "y", "yMode"]
        .into_iter()
        .filter(|name| manual.child(name).is_some())
        .count();
    let factor = |axis, mode| {
        if manual.child(mode)?.attr("val")? != "factor" {
            return None;
        }
        let value = manual.child(axis)?.attr("val")?.parse::<f64>().ok()?;
        (value > 0. && value <= 1.).then_some(value)
    };
    let mut size_factors = [None; 2];
    let size = match manual.elements().count().checked_sub(position_elements)? {
        0 if position_elements > 0 => None,
        2 => {
            let axis = usize::from(manual.child("w").is_none());
            let (name, mode) = [("w", "wMode"), ("h", "hMode")][axis];
            size_factors[axis] = Some(factor(name, mode)?);
            None
        }
        4 => {
            let fractions = [factor("w", "wMode")?, factor("h", "hMode")?];
            let mut fallback = None;
            let mut exact = false;
            if let Some(size) = chart_size {
                let points = [0, 1].map(|axis| fractions[axis] * f64::from(size[axis]));
                let rounded = [0, 1].map(|axis| {
                    let space =
                        f64::from(size[axis]) * (1. - f64::from(origin[axis].unwrap_or(0)) / 4000.);
                    points[axis].round().min((space + 1e-9).floor())
                });
                if rounded
                    .iter()
                    .all(|value| (1. ..=f64::from(i16::MAX)).contains(value))
                {
                    fallback = Some(rounded.map(|value| value as u16));
                    exact = (0..2).all(|axis| {
                        (fractions[axis] - rounded[axis] / f64::from(size[axis])).abs()
                            < 0.000_000_1
                    });
                }
            }
            // Keep integer point dimensions as a fallback, while recording
            // the exact proportions for readers supporting CrtLayout12.
            if !exact {
                size_factors = fractions.map(Some);
            }
            fallback
        }
        _ => return None,
    };
    Some(LegendGeometry {
        origin,
        position_fractions,
        size_points: size,
        size_factors,
    })
}

fn opaque_rgb(fill: &Element) -> Option<[u8; 3]> {
    let (rgb, opacity) = rgb_with_opacity(fill)?;
    opacity.is_none().then_some(rgb)
}

fn rgb_with_opacity(fill: &Element) -> Option<([u8; 3], Option<u32>)> {
    let rgb = fill.child("srgbClr")?;
    let value = rgb.attr("val")?;
    if fill.elements().count() != 1 || value.len() != 6 {
        return None;
    }
    let mut transforms = rgb.elements();
    let opacity = match transforms.next() {
        None => None,
        Some(alpha)
            if alpha.local() == "alpha"
                && alpha.elements().next().is_none()
                && transforms.next().is_none() =>
        {
            Some(alpha.attr("val")?.parse().ok()?)
        }
        Some(_) => return None,
    };
    let [_, r, g, b] = u32::from_str_radix(value, 16).ok()?.to_be_bytes();
    Some(([r, g, b], opacity))
}

fn filled_series(kind: &str) -> bool {
    matches!(
        kind,
        "barChart" | "areaChart" | "bubbleChart" | "pieChart" | "doughnutChart"
    )
}

fn line_has_no_paint(line: &Element) -> bool {
    line.child("noFill")
        .is_some_and(|node| node.elements().next().is_none())
        && line.elements().count() == 1 + usize::from(line.child("prstDash").is_some())
        && line.attr("cap").is_none()
        && line.attr("cmpd").is_none()
        && line.attr("algn").is_none()
}

fn line_format_for_write(
    line: &Element,
    quantize_width: bool,
    inherited_color: Option<[u8; 3]>,
) -> Option<LineFormat> {
    if line
        .elements()
        .any(|node| !matches!(node.local(), "solidFill" | "prstDash"))
        || line.attr("cap").is_some()
        || line.attr("cmpd").is_some()
        || line.attr("algn").is_some()
    {
        return None;
    }
    let (color, opacity) = match line.child("solidFill") {
        Some(fill) => rgb_with_opacity(fill)?,
        None => (inherited_color?, None),
    };
    let width = line.attr("w").unwrap_or("9525").parse::<u32>().ok()?;
    let weight = LINE_WEIGHTS
        .iter()
        .filter(|(_, emu)| quantize_width || *emu == width)
        .min_by_key(|(_, emu)| emu.abs_diff(width))?
        .0;
    let dash = line
        .child("prstDash")
        .and_then(|node| node.attr("val"))
        .unwrap_or("solid");
    let style = match opacity {
        None | Some(100000) => LINE_DASHES.iter().position(|value| *value == dash)? as u16,
        Some(opacity) if dash == "solid" => {
            LINE_PATTERN_OPACITIES
                .iter()
                .find(|(_, value)| *value == opacity)?
                .0
        }
        Some(_) => return None,
    };
    Some(LineFormat {
        color,
        style,
        weight,
    })
}

fn editable_chart_xml(chart: &Chart, sheet: &Sheet, sheets: &[Sheet]) -> Result<Element> {
    if let Some(source) = &chart.source_xml {
        let mut xml = super::xml::parse(source)?;
        super::charts::patch_chart_xml(&mut xml, sheet, sheets, chart, false)?;
        Ok(xml)
    } else {
        super::charts::chart_xml(sheet, sheets, chart)
    }
}

fn axis_lines_for_write(axis: &Element) -> Result<[Option<AxisLine>; 3]> {
    let unsupported = "この軸線・グリッド線の書式を保持するには XLSX で保存してください";
    let mut lines = [None; 3];
    if let Some(properties) = axis.child_ns("spPr", C) {
        if let Some(line) = properties
            .child_ns("ln", A)
            .filter(|_| properties.elements().count() == 1)
        {
            lines[0] = Some(axis_line_for_write(line).ok_or(unsupported)?);
        } else if properties.elements().next().is_some() {
            return Err(unsupported.into());
        }
    }
    for (slot, name) in lines[1..]
        .iter_mut()
        .zip(["majorGridlines", "minorGridlines"])
    {
        let Some(gridline) = axis.child_ns(name, C) else {
            continue;
        };
        *slot = Some(if gridline.elements().next().is_none() {
            AxisLine::Automatic
        } else if let Some(properties) = gridline.child_ns("spPr", C)
            && gridline.elements().count() == 1
            && let Some(line) = properties.child_ns("ln", A)
            && properties.elements().count() == 1
        {
            axis_line_for_write(line).ok_or(unsupported)?
        } else {
            return Err(unsupported.into());
        });
    }
    Ok(lines)
}

fn axis_line_for_write(line: &Element) -> Option<AxisLine> {
    if line_has_no_paint(line) {
        Some(AxisLine::Hidden)
    } else {
        line_format_for_write(line, false, None).map(AxisLine::Custom)
    }
}

fn pie_leader_settings(group: &Element) -> Result<(bool, Option<AxisLine>)> {
    if !matches!(group.local(), "pieChart" | "doughnutChart") {
        return Ok((false, None));
    }
    let unsupported = "この引き出し線の設定を保持するには XLSX で保存してください";
    let group_labels = group.child_ns("dLbls", C);
    let mut enabled = None;
    let mut style = None;
    for series in group.elements().filter(|node| node.local() == "ser") {
        let labels = series.child_ns("dLbls", C);
        let visibility = labels
            .and_then(|node| node.child_ns("showLeaderLines", C))
            .or_else(|| group_labels.and_then(|node| node.child_ns("showLeaderLines", C)))
            .is_some_and(super::charts::chart_boolean_enabled);
        if enabled
            .replace(visibility)
            .is_some_and(|other| other != visibility)
        {
            return Err(unsupported.into());
        }
        if let Some(leader) = labels
            .and_then(|node| node.child_ns("leaderLines", C))
            .or_else(|| group_labels.and_then(|node| node.child_ns("leaderLines", C)))
            && leader.elements().next().is_some()
        {
            if group.local() != "pieChart" {
                return Err(unsupported.into());
            }
            let line = leader
                .child_ns("spPr", C)
                .filter(|paint| leader.elements().count() == 1 && paint.elements().count() == 1)
                .and_then(|paint| paint.child_ns("ln", A))
                .and_then(axis_line_for_write)
                .ok_or(unsupported)?;
            style = Some(line);
        }
    }
    Ok((enabled.unwrap_or_default(), style))
}

pub(crate) fn edit_chart_references(
    sheets: &mut [Sheet],
    mut rewrite: impl FnMut(&mut Element, &str) -> Result<()>,
) -> Result<()> {
    let mut replacements = Vec::new();
    for (sheet_index, sheet) in sheets.iter().enumerate() {
        for (chart_index, chart) in sheet.charts.iter().enumerate() {
            let mut xml = editable_chart_xml(chart, sheet, sheets)?;
            let original = xml.bytes();
            rewrite(&mut xml, &sheet.name)?;
            if xml.bytes() == original {
                continue;
            }
            refresh_internal_chart_caches(&mut xml, sheet, sheets);
            let mut updated = read_internal_chart(
                &xml,
                sheet,
                (chart.anchor.clone(), chart.z_order, chart.skip_print),
            )?
            .ok_or("移動後の XLS グラフを読み取れません")?;
            updated.id.clone_from(&chart.id);
            updated.edits.clone_from(&chart.edits);
            updated.edits.range = false;
            updated.edits.series_order = None;
            for edits in updated.edits.series.values_mut() {
                edits.range = false;
                edits.name = false;
                edits.source_template = None;
            }
            replacements.push((sheet_index, chart_index, updated));
        }
    }
    for (sheet, chart, updated) in replacements {
        sheets[sheet].charts[chart] = updated;
    }
    Ok(())
}

fn read_internal_chart(
    xml: &Element,
    sheet: &Sheet,
    position: (Option<DrawingAnchor>, u32, bool),
) -> Result<Option<Chart>> {
    let mut package = Package {
        parts: BTreeMap::new(),
    };
    package.put("xl/charts/import.xml", xml);
    let mut relation = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    relation.push(
        relation
            .new_child("Relationship")
            .with("Id", "chart")
            .with("Target", "/xl/charts/import.xml")
            .with("Type", &format!("{R}/chart")),
    );
    let link = Element::new("c:chart")
        .with("xmlns:c", C)
        .with("xmlns:r", R)
        .with("r:id", "chart");
    let mut chart = super::charts::read_chart(
        &link,
        ("xl/drawings/import.xml", &relation, &package),
        (&BTreeMap::new(), None),
        sheet,
        position,
        false,
    )?;
    if let Some(chart) = &mut chart {
        chart.source_part = None;
        if chart.legend_position == LegendPosition::Auto {
            chart.legend_position = LegendPosition::Right;
        }
    }
    Ok(chart)
}

fn refresh_internal_chart_caches(xml: &mut Element, sheet: &Sheet, sheets: &[Sheet]) {
    let Some(body) = xml.child_mut("chart") else {
        return;
    };
    if let Some(plot) = body.child_mut("plotArea") {
        super::charts::refresh_plot_caches(plot, sheet, sheets, false);
    }
    super::charts::refresh_chart_text_caches(body, sheets);
}

fn chart_for_write(
    chart: &Chart,
    sheet: &Sheet,
    sheets: &[Sheet],
    chart_size: Option<[f32; 2]>,
) -> Result<BinaryChart> {
    if chart.hidden
        || chart.title_overlay
        || chart
            .title_position
            .iter()
            .chain(&chart.category_labels.title_position)
            .chain(&chart.axis_display.title_position)
            .flatten()
            .any(|coordinate| {
                let minimum = if coordinate.edge { 0 } else { -1_000_000 };
                !(minimum..=1_000_000).contains(&coordinate.millionths)
            })
    {
        return Err(
            "タイトル・非表示指定のあるグラフを保持するには XLSX で保存してください".into(),
        );
    }
    let mut xml = editable_chart_xml(chart, sheet, sheets)?;
    if super::charts::axis_label_format_changed(&chart.edits)
        || chart.title_style.is_some()
        || chart.category_labels.title_style.is_some()
        || chart.axis_display.title_style.is_some()
        || chart.edits.legend_text.any()
        || chart.edits.pie_label_fields != 0
        || chart.edits.pie_leader_fields != 0
        || !chart.edits.pie_ring_label_fields.is_empty()
        || !chart.edits.pie_custom_labels.is_empty()
        || !chart.edits.pie_ring_custom_labels.is_empty()
    {
        // New DrawingML runs and fills need resolved namespaces for BIFF validation.
        xml = super::xml::parse(&xml.bytes())?;
    }
    if xml.child_ns("printSettings", C).is_some_and(|settings| {
        settings.child_ns("legacyDrawingHF", C).is_some()
            || settings.child_ns("drawingHF", C).is_some()
    }) {
        return Err(
            "グラフのヘッダー／フッター画像を保持するには XLSX 形式で保存してください".into(),
        );
    }
    if let Some(plot) = xml
        .child_mut("chart")
        .and_then(|body| body.child_mut("plotArea"))
    {
        super::charts::refresh_plot_caches(plot, sheet, sheets, false);
    }
    let body = xml.child("chart").ok_or("グラフがありません")?;
    let plot = body
        .child("plotArea")
        .ok_or("グラフの描画領域がありません")?;
    let groups: Vec<_> = plot
        .elements()
        .enumerate()
        .filter(|(_, node)| node.local().ends_with("Chart"))
        .collect();
    match groups.as_slice() {
        [(_, group)] => chart_group_for_write(chart, sheet, &xml, plot, group, chart_size),
        [] => Err("グラフの種類がありません".into()),
        _ => combination_for_write(chart, sheet, &xml, plot, &groups, chart_size),
    }
}

fn combination_for_write(
    chart: &Chart,
    sheet: &Sheet,
    root: &Element,
    plot: &Element,
    groups: &[(usize, &Element)],
    chart_size: Option<[f32; 2]>,
) -> Result<BinaryChart> {
    let unsupported = "この複合グラフを保持するには XLSX で保存してください";
    let axes = |group: &Element| {
        group
            .elements()
            .filter(|node| node.local() == "axId")
            .map(|node| node.attr("val")?.parse::<u32>().ok())
            .collect::<Option<std::collections::BTreeSet<_>>>()
    };
    let primary_axes = axes(groups[0].1)
        .filter(|ids| ids.len() == 2)
        .ok_or(unsupported)?;
    if groups.len() > 10
        || groups.iter().any(|(_, group)| {
            group.namespace_uri() != Some(C)
                || !matches!(group.local(), "barChart" | "lineChart" | "areaChart")
                || group.elements().any(|node| {
                    !matches!(
                        (group.local(), node.local()),
                        (_, "ser" | "grouping" | "varyColors" | "axId")
                            | ("barChart", "barDir" | "gapWidth" | "overlap")
                            | ("lineChart", "smooth")
                    )
                })
        })
        || chart
            .shared_axis_series
            .iter()
            .any(|member| member.legend_hidden)
    {
        return Err(unsupported.into());
    }
    let mut primary = None;
    let mut secondary = None;
    let mut secondary_ids = None;
    let mut binary_groups = Vec::with_capacity(groups.len());
    let mut series = Vec::new();
    for (order, &(plot_index, group)) in groups.iter().enumerate() {
        let ids = axes(group)
            .filter(|ids| ids.len() == 2)
            .ok_or(unsupported)?;
        let axis_parent = if ids == primary_axes {
            0
        } else {
            if !ids.is_disjoint(&primary_axes)
                || secondary_ids.as_ref().is_some_and(|other| *other != ids)
            {
                return Err(unsupported.into());
            }
            secondary_ids = Some(ids.clone());
            1
        };
        let axis_plot = plot.clone_with_children(
            plot.children
                .iter()
                .filter(|node| {
                    let Node::Element(element) = node else {
                        return true;
                    };
                    !matches!(element.local(), "catAx" | "dateAx" | "valAx" | "serAx")
                        || element
                            .child("axId")
                            .and_then(|id| id.attr("val"))
                            .and_then(|id| id.parse::<u32>().ok())
                            .is_some_and(|id| ids.contains(&id))
                })
                .cloned()
                .collect(),
        );
        let mut model;
        let model = if order == 0 {
            chart
        } else {
            model = chart.clone();
            model.series = chart
                .shared_axis_series
                .iter()
                .filter(|member| member.plot_group == plot_index)
                .map(|member| member.series.clone())
                .collect();
            model.edits.series.clear();
            model.edits.series_order = None;
            if axis_parent == 1 {
                let position = |axis: &Element| {
                    axis.child("axPos")
                        .and_then(|pos| pos.attr("val"))
                        .map(str::to_owned)
                };
                let category = axis_plot
                    .child_ns("catAx", C)
                    .or_else(|| axis_plot.child_ns("dateAx", C))
                    .ok_or(unsupported)?;
                let value = axis_plot.child_ns("valAx", C).ok_or(unsupported)?;
                if position(category).as_deref() != Some("t")
                    || position(value).as_deref() != Some("r")
                {
                    return Err(unsupported.into());
                }
                let (title, title_style, title_runs) = super::charts::read_chart_title(
                    Some(category),
                    None,
                    &BTreeMap::new(),
                    10.,
                    false,
                );
                model.category_labels = CategoryLabels {
                    title,
                    title_style,
                    title_runs,
                    title_reference: super::charts::title_reference(category, false),
                    title_position: super::charts::title_position(category),
                    title_overlay: super::charts::title_overlay(category),
                    ..Default::default()
                };
                model.axis_display = chart
                    .shared_axis_series
                    .iter()
                    .find(|member| member.plot_group == plot_index)
                    .and_then(|member| member.secondary_axis.as_ref())
                    .map_or_else(ChartAxisDisplay::default, |axis| axis.display.clone());
                if model
                    .axis_display
                    .title_position
                    .iter()
                    .chain(&model.category_labels.title_position)
                    .flatten()
                    .any(|coordinate| {
                        let minimum = if coordinate.edge { 0 } else { -1_000_000 };
                        !(minimum..=1_000_000).contains(&coordinate.millionths)
                    })
                    || (value.child("title").is_some()
                        && model.axis_display.title.is_empty()
                        && model.axis_display.title_reference.is_none())
                {
                    return Err(unsupported.into());
                }
                model.edits.category_labels = false;
                model.edits.axis_display = false;
                model.edits.axis_number_format = false;
            }
            &model
        };
        let mut binary = chart_group_for_write(model, sheet, root, &axis_plot, group, chart_size)?;
        if binary.transpose {
            return Err(unsupported.into());
        }
        let group_order = order as u16;
        binary_groups.push(BinaryChartGroup {
            order: group_order,
            axis_parent,
            style: binary.group_style(),
        });
        for (node, mut member) in group
            .elements()
            .filter(|node| node.local() == "ser")
            .zip(std::mem::take(&mut binary.series))
        {
            let order = node
                .child("order")
                .and_then(|order| order.attr("val"))
                .and_then(|order| order.parse::<usize>().ok())
                .ok_or(unsupported)?;
            member.group = Some(group_order);
            series.push((order, member));
        }
        if order == 0 {
            primary = Some(binary);
        } else if axis_parent == 1 && secondary.is_none() {
            secondary = Some(Box::new(binary));
        }
    }
    series.sort_by_key(|(order, _)| *order);
    if series.len() > 64
        || series
            .iter()
            .enumerate()
            .any(|(index, (order, _))| index != *order)
    {
        return Err(unsupported.into());
    }
    let mut primary = primary.ok_or(unsupported)?;
    let axis_count = plot
        .elements()
        .filter(|axis| matches!(axis.local(), "catAx" | "dateAx" | "valAx" | "serAx"))
        .count();
    if axis_count != if secondary.is_some() { 4 } else { 2 } {
        return Err(unsupported.into());
    }
    if let Some(secondary) = secondary {
        if secondary.date_axis.is_some() != primary.date_axis.is_some() {
            return Err(unsupported.into());
        }
        primary.secondary_axes = Some(secondary);
        binary_groups.sort_by_key(|group| group.axis_parent);
        let mut physical_indices = [0; 10];
        for (index, group) in binary_groups.iter().enumerate() {
            physical_indices[usize::from(group.order)] = index as u16;
        }
        for (_, member) in &mut series {
            member.group = member
                .group
                .map(|order| physical_indices[usize::from(order)]);
        }
    }
    primary.groups = binary_groups;
    primary.series = series.into_iter().map(|(_, member)| member).collect();
    Ok(primary)
}

fn chart_group_for_write(
    chart: &Chart,
    sheet: &Sheet,
    root: &Element,
    plot: &Element,
    group: &Element,
    chart_size: Option<[f32; 2]>,
) -> Result<BinaryChart> {
    let body = root.child("chart").ok_or("グラフがありません")?;
    let default_axis_title_style = PieLabelTextStyle::from_style(Style {
        size: 10.,
        ..Default::default()
    });
    let axis_titles = [&chart.category_labels.title, &chart.axis_display.title];
    let axis_title_references = [
        chart.category_labels.title_reference.as_ref(),
        chart.axis_display.title_reference.as_ref(),
    ];
    let axis_title_styles = [
        chart.category_labels.title_style.as_ref(),
        chart.axis_display.title_style.as_ref(),
    ];
    let overlay_is_disabled =
        |node: &Element| matches!(node.attr("val").map(str::trim), Some("0" | "false"));
    if plot
        .child("layout")
        .is_some_and(|layout| layout.elements().next().is_some())
        || plot
            .elements()
            .filter(|node| matches!(node.local(), "catAx" | "valAx" | "dateAx" | "serAx"))
            .any(|axis| {
                axis.local() == "serAx"
                    || axis
                        .child_ns("delete", C)
                        .is_some_and(super::charts::chart_boolean_enabled)
                    || axis.child("scaling").is_some_and(|scaling| {
                        scaling.elements().any(|option| {
                            if axis.local() == "valAx" {
                                !matches!(option.local(), "orientation" | "min" | "max" | "logBase")
                            } else if axis.local() == "dateAx"
                                && matches!(option.local(), "min" | "max")
                            {
                                false
                            } else {
                                option.local() != "orientation"
                                    || !matches!(option.attr("val"), Some("minMax" | "maxMin"))
                            }
                        })
                    })
                    || axis.child("title").is_some_and(|title| {
                        let tx = title.child("tx");
                        tx.is_none_or(|tx| {
                            tx.child("rich").is_none()
                                && tx
                                    .child("strRef")
                                    .and_then(|link| link.child("f"))
                                    .is_none_or(|formula| {
                                        !axis_title_references.contains(&Some(&formula.text()))
                                    })
                        }) || title.elements().any(|child| match child.local() {
                            "tx" => false,
                            "layout" => !title_layout_supported(child),
                            "extLst" => {
                                child.elements().any(|ext| axis_title_offset(ext).is_none())
                            }
                            "overlay" => !overlay_is_disabled(child),
                            "txPr" => !axis_title_styles
                                .into_iter()
                                .flatten()
                                .chain(std::iter::once(&default_axis_title_style))
                                .any(|style| simple_title_properties(child, style)),
                            _ => true,
                        })
                    })
            })
        || chart.category_labels.title_overlay
        || chart.axis_display.title_overlay
        || chart
            .category_labels
            .title_runs
            .iter()
            .chain(&chart.axis_display.title_runs)
            .any(|run| run.style != PieLabelRunStyle::default())
    {
        return Err("グラフの軸・描画領域の設定を保持するには XLSX で保存してください".into());
    }
    let legend = body.child("legend");
    let legend_text = legend
        .and_then(|node| node.child_ns("txPr", C))
        .map(|properties| {
            let kind = if group.local() == "pieChart" || group.local() == "doughnutChart" {
                "円"
            } else {
                chart.kind.as_str()
            };
            super::charts::read_legend_text(None, root, kind, &BTreeMap::new())
                .filter(|style| {
                    simple_title_properties(
                        properties,
                        &PieLabelTextStyle::from_style(style.clone()),
                    )
                })
                .ok_or("この凡例の文字書式を保持するには XLSX で保存してください")
        })
        .transpose()?;
    let legend_paint = legend.and_then(|legend| legend.child("spPr"));
    let fill = legend_paint.and_then(|paint| paint.child("solidFill"));
    let empty_fill = legend_paint
        .and_then(|paint| paint.child("noFill"))
        .is_some_and(|node| node.elements().next().is_none());
    let line = legend_paint.and_then(|paint| paint.child("ln"));
    let legend_fill = fill.and_then(opaque_rgb);
    let legend_line =
        line.and_then(|line| line_format_for_write(line, chart.edits.legend_paint[2], None));
    let empty_line = line.is_some_and(line_has_no_paint);
    let legend_side = legend.and_then(|legend| {
        match legend
            .child("legendPos")
            .and_then(|position| position.attr("val"))
            .map(str::trim)
        {
            None | Some("r") => Some(LegendPosition::Right),
            Some("b") => Some(LegendPosition::Bottom),
            Some("tr") => Some(LegendPosition::TopRight),
            Some("t") => Some(LegendPosition::Top),
            Some("l") => Some(LegendPosition::Left),
            _ => None,
        }
    });
    let legend_layout = legend
        .and_then(|legend| legend.child("layout"))
        .filter(|layout| layout.elements().next().is_some());
    let legend_geometry =
        legend_layout.and_then(|layout| manual_legend_geometry(layout, chart_size));
    let mut unsupported_edits = chart.edits.clone();
    // The BIFF writer already starts from the chart XML in the restored snapshot.
    unsupported_edits.restore_source = false;
    unsupported_edits.title_position = false;
    if legend_text.is_some() {
        unsupported_edits.legend_text = LegendTextEdits::default();
    }
    unsupported_edits.axis_titles = [false; 2];
    unsupported_edits.axis_title_positions = [false; 2];
    let default_title_style = PieLabelTextStyle::from_style(Style {
        size: 12.,
        bold: true,
        ..Default::default()
    });
    if chart
        .title_runs
        .iter()
        .any(|run| run.style != PieLabelRunStyle::default())
    {
        return Err("グラフタイトルの文字ごとの書式を保持するには XLSX で保存してください".into());
    }
    let title_style = chart
        .title_style
        .as_ref()
        .filter(|style| **style != default_title_style);
    unsupported_edits.title = false;
    unsupported_edits.axes = false;
    unsupported_edits.scale = false;
    unsupported_edits.major_unit = false;
    unsupported_edits.visible_only = false;
    unsupported_edits.blank_mode = false;
    unsupported_edits.bar_vary_colors = false;
    if group.local() == "barChart" {
        unsupported_edits.bar_layout = false;
    }
    unsupported_edits.grouping = false;
    unsupported_edits.legend_layout = None;
    unsupported_edits.legend_relative_offsets = None;
    unsupported_edits.legend_position = false;
    unsupported_edits.legend = false;
    if matches!(group.local(), "pieChart" | "doughnutChart") {
        unsupported_edits.pie_label_fields = 0;
        unsupported_edits.pie_ring_label_fields.clear();
        unsupported_edits.pie_label_visibility.clear();
        if group.local() == "pieChart" {
            unsupported_edits.pie_leader_fields = 0;
        }
        unsupported_edits.pie_label_positions.clear();
        unsupported_edits.pie_custom_labels.clear();
        unsupported_edits.pie_ring_custom_labels.clear();
        unsupported_edits.pie_geometry = false;
        unsupported_edits.pie_explosion = false;
        unsupported_edits.pie_point_explosions.clear();
    }
    if group.local() == "doughnutChart" {
        unsupported_edits.pie_added_rings.clear();
        unsupported_edits.pie_ring_names.clear();
        unsupported_edits.pie_ring_ranges.clear();
        unsupported_edits.pie_ring_explosions.clear();
    }
    let supports_series_order = matches!(group.local(), "barChart" | "areaChart" | "lineChart");
    if supports_series_order {
        unsupported_edits.range = false;
        unsupported_edits.series_order = None;
    }
    let no_series_edits =
        serde_json::to_vec(&ChartSeriesEdits::default()).map_err(|error| error.to_string())?;
    let radar_style = group
        .child("radarStyle")
        .and_then(|style| style.attr("val"));
    let radar = group.local() == "radarChart";
    let radar_filled = radar && radar_style == Some("filled");
    let date = plot.child_ns("dateAx", C);
    let date_axis = date
        .map(|axis| BinaryDateAxis::from_xml(axis, sheet.date_system))
        .transpose()?;
    if date_axis.is_some() {
        unsupported_edits.date_bounds = false;
        unsupported_edits.date_intervals = [false; 2];
        unsupported_edits.date_base_unit = false;
        unsupported_edits.date_number_format = false;
    }
    let category_axis = plot.child_ns("catAx", C).or(date);
    let category_crossing = if let Some(axis) = category_axis {
        unsupported_edits.value_axis_crossing = false;
        if let Some(value) = date
            .is_none()
            .then(|| {
                axis.child_ns("crossesAt", C)
                    .and_then(|node| node.attr("val"))
            })
            .flatten()
        {
            let index = value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| (1. ..=31_999.).contains(value) && value.fract() == 0.)
                .ok_or("XLS の数値軸が交差する項目は1〜31999の整数で指定してください")?;
            Some(CategoryCrossing::Index(index as u16))
        } else if axis
            .child_ns("crosses", C)
            .and_then(|node| node.attr("val"))
            .map(str::trim)
            == Some("max")
        {
            Some(CategoryCrossing::Last)
        } else {
            None
        }
    } else {
        None
    };
    if category_axis.is_some() || matches!(group.local(), "scatterChart" | "bubbleChart") {
        unsupported_edits.scatter_x_line = [false; 3];
        unsupported_edits.axis_label_rotation[0] = false;
        unsupported_edits.axis_label_size[0] = false;
        unsupported_edits.axis_label_text[0] = LegendTextEdits::default();
    }
    if plot.child_ns("valAx", C).is_some() {
        unsupported_edits.scatter_y_line = [false; 3];
        unsupported_edits.axis_label_rotation[1] = false;
        unsupported_edits.axis_label_size[1] = false;
        unsupported_edits.axis_label_text[1] = LegendTextEdits::default();
        unsupported_edits.crossing = false;
    }
    if plot.child_ns("valAx", C).is_some() {
        unsupported_edits.axis_number_format = false;
    }
    let label_style = |axis: &Element| {
        let Some(properties) = axis.child_ns("txPr", C) else {
            return Ok(None);
        };
        let style = super::charts::read_axis_label_style(root, axis, None, &BTreeMap::new())
            .filter(|style| simple_text_properties(properties, style, true))
            .ok_or("このグラフ軸の文字書式を保持するには XLSX で保存してください")?;
        Ok::<_, String>(Some(style.style()))
    };
    let mut axis_label_fonts = [category_axis.map(label_style).transpose()?.flatten(), None];
    let rotation = |axis: &Element| axis_rotation_for_write(axis.child_ns("txPr", C));
    let mut axis_label_rotations = [category_axis.map(rotation).transpose()?.flatten(), None];
    let mut axis_ticks = [category_axis.and_then(axis_tick_settings), None];
    let explicit_format = |axis: &Element| {
        if super::charts::axis_format_linked(Some(axis)) {
            None
        } else {
            super::charts::axis_number_format(axis)
        }
    };
    let mut axis_formats = [category_axis.and_then(explicit_format), None];
    let mut axis_lines = [
        category_axis
            .map(axis_lines_for_write)
            .transpose()?
            .unwrap_or_default(),
        [None; 3],
    ];
    let mut category_intervals = [0; 2];
    for (name, interval) in ["tickLblSkip", "tickMarkSkip"]
        .into_iter()
        .zip(&mut category_intervals)
    {
        if let Some(setting) = category_axis.and_then(|axis| axis.child_ns(name, C)) {
            *interval = setting
                .attr("val")
                .and_then(|value| value.trim().parse::<u16>().ok())
                .filter(|value| (1..=31_999).contains(value))
                .ok_or("XLS の項目軸の表示間隔は1〜31999で指定してください")?;
        }
    }
    if category_axis.is_some() && chart.edits.category_labels {
        let mut baseline = if let Some(source) = &chart.source_xml {
            let source = super::xml::parse(source)?;
            read_internal_chart(&source, sheet, (None, 0, false))?
                .ok_or("元のグラフの項目軸がありません")?
                .category_labels
        } else {
            CategoryLabels::default()
        };
        baseline.visible = chart.category_labels.visible;
        baseline.position = chart.category_labels.position;
        baseline.major_tick = chart.category_labels.major_tick;
        baseline.minor_tick = chart.category_labels.minor_tick;
        baseline.interval = chart.category_labels.interval;
        baseline.tick_interval = chart.category_labels.tick_interval;
        baseline.ticks_between = chart.category_labels.ticks_between;
        baseline.value_axis_crossing = chart.category_labels.value_axis_crossing.clone();
        baseline.gridlines = chart.category_labels.gridlines;
        baseline.gridline_styles = chart.category_labels.gridline_styles.clone();
        baseline.axis_line = chart.category_labels.axis_line.clone();
        baseline.label_style = chart.category_labels.label_style.clone();
        if chart.edits.axis_label_rotation[0] {
            baseline.label_rotation = chart.category_labels.label_rotation;
        }
        baseline.date_axis = chart.category_labels.date_axis;
        baseline.date_bounds = chart.category_labels.date_bounds.clone();
        baseline.date_intervals = chart.category_labels.date_intervals.clone();
        baseline.date_base_unit = chart.category_labels.date_base_unit;
        baseline.date_number_format = chart.category_labels.date_number_format.clone();
        baseline.date_format_linked = chart.category_labels.date_format_linked;
        if baseline == chart.category_labels {
            unsupported_edits.category_labels = false;
        }
    }
    if chart.edits.axis_display && plot.child_ns("valAx", C).is_some() {
        let mut baseline = if let Some(source) = &chart.source_xml {
            let source = super::xml::parse(source)?;
            read_internal_chart(&source, sheet, (None, 0, false))?
                .ok_or("元のグラフの数値軸がありません")?
                .axis_display
        } else {
            ChartAxisDisplay::default()
        };
        baseline.labels = chart.axis_display.labels;
        baseline.position = chart.axis_display.position;
        baseline.tick_marks = chart.axis_display.tick_marks;
        baseline.minor_unit = chart.axis_display.minor_unit.clone();
        baseline.gridlines = chart.axis_display.gridlines;
        baseline.minor_gridlines = chart.axis_display.minor_gridlines;
        baseline.gridline_styles = chart.axis_display.gridline_styles.clone();
        baseline.axis_line = chart.axis_display.axis_line.clone();
        baseline.label_style = chart.axis_display.label_style.clone();
        if chart.edits.axis_label_rotation[1] {
            baseline.label_rotation = chart.axis_display.label_rotation;
        }
        if baseline == chart.axis_display {
            unsupported_edits.axis_display = false;
        }
    }
    unsupported_edits.series.retain(|_, edits| {
        edits.name = false;
        if supports_series_order {
            edits.range = false;
            edits.source_template = None;
        }
        if (supports_series_order || radar)
            && edits
                .source_ranges
                .as_ref()
                .is_some_and(|[categories, values]| {
                    (categories.is_empty()
                        || super::charts::qualified_chart_area(categories).is_some())
                        && super::charts::qualified_chart_area(values).is_some()
                })
        {
            edits.source_ranges = None;
        }
        if filled_series(group.local()) || radar_filled {
            edits.color = false;
            edits.fill_outline_color = false;
            edits.line_width = false;
            edits.line_dash = false;
        }
        if matches!(group.local(), "lineChart" | "scatterChart") || (radar && !radar_filled) {
            edits.color = false;
            edits.line_width = false;
            edits.line_dash = false;
            edits.marker = false;
            edits.marker_fill = false;
            edits.marker_stroke = false;
            edits.marker_width = false;
            edits.marker_dash = false;
        }
        if matches!(group.local(), "lineChart" | "scatterChart") {
            edits.smooth = false;
        }
        if group.local() == "scatterChart" {
            edits.scatter_point_markers.clear();
            edits.scatter_point_paint.clear();
            edits.scatter_point_outline.clear();
        }
        if group.local() == "barChart" {
            edits.point_fills.clear();
            edits.point_outline_edits.clear();
            edits.negative_fill = false;
        }
        serde_json::to_vec(edits).map_or(true, |flags| flags != no_series_edits)
    });
    if fill.is_none() || legend_fill.is_some() {
        unsupported_edits.legend_paint[0] = false;
    }
    if legend_line.is_some() || empty_line {
        unsupported_edits.legend_paint[1..].fill(false);
        unsupported_edits.legend_line_dash = false;
    }
    let has_unsupported_overlay = |node: &Element| {
        node.child("overlay")
            .is_some_and(|overlay| !overlay_is_disabled(overlay))
    };
    if legend.is_some_and(|legend| {
        legend_side.is_none()
            || legend.elements().any(|node| {
                !matches!(
                    node.local(),
                    "legendPos" | "layout" | "overlay" | "spPr" | "txPr"
                )
            })
            || legend_paint.is_some_and(|paint| {
                paint.elements().count()
                    != usize::from(legend_fill.is_some())
                        + usize::from(legend_line.is_some() || empty_line)
                        + usize::from(empty_fill && fill.is_none())
            })
            || (legend_layout.is_some() && legend_geometry.is_none())
            || has_unsupported_overlay(legend)
    }) || body.child("title").is_some_and(|title| {
        title
            .elements()
            .any(|node| !matches!(node.local(), "tx" | "layout" | "overlay" | "txPr"))
            || title.child("txPr").is_some_and(|properties| {
                !simple_title_properties(properties, title_style.unwrap_or(&default_title_style))
            })
            || title.child("layout").is_some_and(|layout| {
                layout.elements().next().is_some()
                    && (!chart.title_position.iter().any(Option::is_some)
                        || !title_layout_supported(layout))
            })
            || has_unsupported_overlay(title)
    }) || serde_json::to_vec(&unsupported_edits).map_err(|error| error.to_string())?
        != serde_json::to_vec(&ChartEdits::default()).map_err(|error| error.to_string())?
    {
        return Err("このグラフの書式を保持するには XLSX で保存してください".into());
    }
    let kind = match group.local() {
        "barChart" => "barChart",
        "lineChart" => "lineChart",
        "areaChart" => "areaChart",
        "pieChart" => "pieChart",
        "doughnutChart" => "doughnutChart",
        "scatterChart" => "scatterChart",
        "bubbleChart" => "bubbleChart",
        "radarChart" => "radarChart",
        _ => return Err("この種類のグラフを保持するには XLSX で保存してください".into()),
    };
    let option = |name| group.child(name).and_then(|node| node.attr("val"));
    let numeric_x = matches!(kind, "scatterChart" | "bubbleChart");
    let scatter = kind == "scatterChart";
    let scatter_style = option("scatterStyle").unwrap_or("marker");
    if scatter
        && !matches!(
            scatter_style,
            "none" | "marker" | "line" | "lineMarker" | "smooth" | "smoothMarker"
        )
    {
        return Err("この散布図の表示形式を保持するには XLSX で保存してください".into());
    }
    let scatter_connected = scatter && super::charts::scatter_style_has_lines(scatter_style);
    let mut value_axes = [None; 2];
    let mut category_between = None;
    for axis in plot.elements().filter(|axis| axis.local() == "valAx") {
        let option = |name| axis.child(name).and_then(|node| node.attr("val"));
        let scaling = axis.child("scaling");
        let scale = |name| {
            scaling
                .and_then(|node| node.child(name))
                .and_then(|node| node.attr("val"))
        };
        let mut config = ValueAxis::default();
        if let Some(base) = scale("logBase") {
            config.log_base = Some(
                base.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|base| (2. ..=1000.).contains(base))
                    .ok_or("対数軸の底は2〜1000で指定してください")?,
            );
        }
        for (slot, value) in config.values.iter_mut().zip([
            scale("min"),
            scale("max"),
            option("majorUnit"),
            option("minorUnit"),
            option("crossesAt"),
        ]) {
            if let Some(value) = value {
                *slot = Some(
                    value
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .ok_or("XLS グラフの数値軸に不正な値があります")?,
                );
            }
        }
        config.reversed = scale("orientation") == Some("maxMin");
        let crossing = option("crosses").map(str::trim);
        config.max_cross = crossing == Some("max");
        if crossing == Some("min") {
            // BIFF can store an explicit crossing coordinate or the maximum flag.
            // A fixed lower bound is also a fixed crossing coordinate.
            config.values[4] = Some(config.values[0].ok_or(
                "自動の最小値で交差する軸を保持するには XLSX で保存してください",
            )?);
        }
        if config.log_base.is_some()
            && [0, 1, 4].into_iter().any(|index| {
                config.values[index]
                    .is_some_and(|value| value <= 0. || !10_f64.powf(value.log10()).is_finite())
            })
        {
            return Err("XLS グラフの対数軸の範囲と交差位置に不正な値があります".into());
        }
        let index = usize::from(!numeric_x || !matches!(option("axPos"), Some("b" | "t")));
        if category_axis.is_some() {
            category_between = Some(match option("crossBetween").map(str::trim) {
                Some("between") => true,
                Some("midCat") => false,
                _ => chart.category_ticks_between(),
            });
        }
        if value_axes[index].replace(config).is_some() {
            return Err("複数の数値軸を保持するには XLSX で保存してください".into());
        }
        axis_ticks[index] = axis_tick_settings(axis);
        axis_label_fonts[index] = label_style(axis)?;
        axis_label_rotations[index] = rotation(axis)?;
        axis_formats[index] = explicit_format(axis);
        axis_lines[index] = axis_lines_for_write(axis)?;
    }
    if chart.edits.axis_number_format && value_axes[1].is_some() {
        axis_formats[1] =
            (!chart.axis_display.source_linked).then(|| chart.axis_display.number_format.clone());
    }
    let (pie_leader_lines, pie_leader_line_style) = pie_leader_settings(group)?;
    let series_count = group
        .elements()
        .filter(|node| node.local() == "ser")
        .count();
    let series = group
        .elements()
        .filter(|node| node.local() == "ser")
        .enumerate()
        .map(|(index, node)| {
            let filled = filled_series(kind) || radar_filled;
            let paint = node.child("spPr");
            let fill = paint
                .filter(|_| filled)
                .and_then(|paint| paint.child("solidFill"))
                .and_then(opaque_rgb);
            let no_fill = paint
                .filter(|_| filled)
                .and_then(|paint| paint.child("noFill"))
                .is_some_and(|fill| fill.elements().next().is_none());
            let outline = paint
                .filter(|_| filled || kind == "lineChart" || scatter || radar)
                .and_then(|paint| paint.child("ln"));
            let no_line = outline.is_some_and(line_has_no_paint);
            let line = outline.and_then(|line| {
                let inherited_color = chart.series.get(index).and_then(|series| {
                    if filled {
                        return Some([0; 3]);
                    }
                    let [r, g, b, a] = series.color;
                    (a == 255).then_some([r, g, b])
                });
                line_format_for_write(
                    line,
                    chart.source_xml.is_none()
                        || chart
                            .edits
                            .series_order
                            .as_ref()
                            .and_then(|order| order.get(index))
                            == Some(&None)
                        || chart
                            .edits
                            .series
                            .get(&index)
                            .is_some_and(|edits| edits.line_width),
                    inherited_color,
                )
            });
            let smooth = if kind == "lineChart" || scatter {
                node.child("smooth")
                    .or_else(|| group.child("smooth"))
                    .map(|option| match option.attr("val").map(str::trim) {
                        None | Some("1" | "true") => Ok(true),
                        Some("0" | "false") => Ok(false),
                        _ => Err("XLS グラフの平滑化設定が不正です"),
                    })
                    .transpose()?
                    .or_else(|| matches!(scatter_style, "smooth" | "smoothMarker").then_some(true))
            } else {
                None
            };
            let model_color = chart.series.get(index).map(|series| series.color);
            let series_color = model_color.unwrap_or([20, 130, 120, 255]);
            let marker_color = if let Some(line) = line {
                let [r, g, b] = line.color;
                [r, g, b, 255]
            } else if scatter {
                let color = model_color.filter(|_| !no_line).unwrap_or([0; 4]);
                crate::layout::scatter_marker_color(color, index)
            } else {
                series_color
            };
            let marker = node
                .child("marker")
                .filter(|_| kind == "lineChart" || scatter || (radar && !radar_filled))
                .and_then(|marker| marker_format_for_write(marker, marker_color, None));
            let pie = matches!(kind, "pieChart" | "doughnutChart");
            let negative_fill = if kind == "barChart" {
                negative_bar_fill(node)?
            } else {
                None
            };
            if no_fill && negative_fill.is_some() {
                return Err("塗りなしと負の値の塗りを併用するには XLSX で保存してください".into());
            }
            let point_fills = pie || matches!(kind, "barChart" | "bubbleChart");
            let point_markers = scatter || kind == "lineChart" || (radar && !radar_filled);
            let point_formats = point_fills || point_markers;
            let implicit_marker = ChartMarker {
                symbol: if !scatter
                    || matches!(scatter_style, "marker" | "lineMarker" | "smoothMarker")
                {
                    "circle".into()
                } else {
                    "none".into()
                },
                size: 5,
                fill: None,
                stroke: None,
                outline: Default::default(),
            };
            let can_explode = kind == "pieChart" || index + 1 == series_count;
            let paint_supported = paint.is_some_and(|paint| {
                paint.elements().count()
                    == usize::from(fill.is_some() != no_fill)
                        + usize::from(line.is_some() || no_line)
                    && paint.elements().next().is_some()
            });
            if let Some(feature) = node.elements().find(|child| {
                !(matches!(
                    child.local(),
                    "idx" | "order" | "tx" | "cat" | "val" | "xVal" | "yVal" | "bubbleSize"
                ) || child.local() == "spPr" && paint_supported
                    || child.local() == "smooth" && smooth.is_some()
                    || child.local() == "marker" && marker.is_some()
                    || kind == "barChart" && matches!(child.local(), "invertIfNegative" | "extLst")
                    || pie && child.local() == "explosion"
                    || supports_data_labels(kind) && child.local() == "dLbls"
                    || point_formats && child.local() == "dPt")
            }) {
                return Err(format!(
                    "系列の書式・設定 ({}) を保持するには XLSX で保存してください",
                    feature.local()
                ));
            }
            let mut series = Series::from_xml(node, numeric_x, kind == "bubbleChart")?;
            let label_layers = [group.child_ns("dLbls", C), node.child_ns("dLbls", C)];
            if supports_data_labels(kind) {
                for labels in label_layers.into_iter().flatten() {
                    series.pie_label_flags = Some(pie_label_flags(
                        labels,
                        series.pie_label_flags.unwrap_or_default(),
                        kind,
                    )?);
                    series.pie_label_position =
                        pie_label_position(labels, kind)?.or(series.pie_label_position);
                    if let Some(separator) = labels.child_ns("separator", C) {
                        series.pie_label_separator = Some(separator.text());
                    }
                    if let Some(style) = pie_label_text_style(root, labels, series.pie_label_style.as_ref())? {
                        series.pie_label_style = Some(style);
                    }
                    if let Some(frame) = PieLabelFrame::from_xml(labels, series.pie_label_frame)? {
                        series.pie_label_frame = Some(frame);
                    }
                    if let Some(key) = labels.child_ns("showLegendKey", C) {
                        series.pie_label_show_key = Some(super::charts::chart_boolean_enabled(key));
                    }
                    if let Some(format) = ChartLabelNumberFormat::read_xml(labels)? {
                        series.pie_label_number_format = Some(format);
                    }
                }
            }
            if pie {
                series.explosion = pie_explosion(node)?;
                if !can_explode && series.explosion.is_some() {
                    return Err("XLS のドーナツグラフで切り離せるのは最外周のリングだけです".into());
                }
            }
            if point_formats {
                let series_index = index;
                let series_line = line;
                let series_no_line = no_line;
                let [r, g, b, _] = series_color;
                let inherited_fill = if no_fill {
                    [0; 3]
                } else {
                    fill.unwrap_or([r, g, b])
                };
                for point in node.elements().filter(|child| child.local() == "dPt") {
                    let index = point
                        .child("idx")
                        .and_then(|idx| idx.attr("val"))
                        .and_then(|value| value.parse::<u16>().ok())
                        .filter(|&index| index < series.counts[0] && index <= 31_999)
                        .ok_or("XLS グラフの項目番号が不正です")?;
                    let fill = point
                        .child("spPr")
                        .and_then(|paint| paint.child("solidFill"))
                        .and_then(opaque_rgb);
                    let no_fill = point
                        .child("spPr")
                        .and_then(|paint| paint.child("noFill"))
                        .is_some_and(|fill| fill.elements().next().is_none());
                    let outline = point.child("spPr").and_then(|paint| paint.child("ln"));
                    let no_line = outline.is_some_and(line_has_no_paint);
                    let mut line = outline.and_then(|line| {
                        let width_edited = chart
                            .edits
                            .series
                            .get(&series_index)
                            .and_then(|edits| edits.point_outline_edits.get(&u32::from(index)))
                            .is_some_and(|flags| flags[1]);
                        let fallback_color =
                            if matches!(kind, "barChart" | "bubbleChart") && !no_fill {
                                fill.unwrap_or(inherited_fill)
                            } else {
                                [0; 3]
                            };
                        let mut format = line_format_for_write(
                            line,
                            chart.source_xml.is_none() || width_edited,
                            Some(series_line.map_or(fallback_color, |format| format.color)),
                        )?;
                        if let Some(inherited) = series_line {
                            if line.attr("w").is_none() {
                                format.weight = inherited.weight;
                            }
                            if line.child("prstDash").is_none()
                                && usize::from(inherited.style) < LINE_DASHES.len()
                                && usize::from(format.style) < LINE_DASHES.len()
                            {
                                format.style = inherited.style;
                            }
                            if line.elements().all(|child| {
                                !matches!(child.local(), "solidFill" | "prstDash")
                            }) {
                                format.style = inherited.style;
                            }
                        }
                        Some(format)
                    });
                    let inherits_no_line = series_no_line
                        && line.is_some()
                        && outline.is_some_and(|line| line.child("solidFill").is_none());
                    let no_line = no_line || inherits_no_line;
                    if inherits_no_line {
                        line = None;
                    }
                    let point_marker =
                        point
                            .child("marker")
                            .filter(|_| point_markers)
                            .and_then(|value| {
                                marker_format_for_write(
                                    value,
                                    marker_color,
                                    Some(marker.as_ref().unwrap_or(&implicit_marker)),
                                )
                            });
                    if point.elements().any(|child| {
                        !(child.local() == "idx"
                            || pie && child.local() == "explosion"
                            || child.local() == "marker" && point_marker.is_some()
                            || point_fills
                                && child.local() == "spPr"
                                && child.elements().count() > 0
                                && child.elements().count()
                                    == usize::from(fill.is_some() != no_fill)
                                        + usize::from(line.is_some() || no_line))
                    }) {
                        return Err(
                            "このデータ点の書式を保持するには XLSX で保存してください".into()
                        );
                    }
                    let explosion = pie_explosion(point)?;
                    if !can_explode && explosion.is_some() {
                        return Err(
                            "XLS のドーナツグラフで切り離せるのは最外周のリングだけです".into()
                        );
                    }
                    if series
                        .point_formats
                        .insert(
                            index,
                            PointFormat {
                                fill,
                                no_fill,
                                line,
                                no_line,
                                explosion,
                                marker: point_marker,
                                pie_label_flags: None,
                                pie_label_hidden: false,
                                pie_label_position: None,
                                pie_label_separator: None,
                                pie_label_text: None,
                                pie_label_reference: None,
                                pie_label_manual_position: [None; 2],
                                pie_label_style: None,
                                pie_label_frame: None,
                                pie_label_show_key: None,
                                pie_label_number_format: None,
                            },
                        )
                        .is_some()
                    {
                        return Err("XLS グラフの項目番号が重複しています".into());
                    }
                }
            }
            if supports_data_labels(kind) {
                for layer in label_layers.into_iter().flatten() {
                    let mut seen = std::collections::BTreeSet::new();
                    for label in layer.elements().filter(|node| node.local() == "dLbl") {
                        let index = label
                            .child_ns("idx", C)
                            .and_then(|node| node.attr("val"))
                            .and_then(|value| value.parse::<u16>().ok())
                            .filter(|index| *index < series.counts[0] && *index <= 31_999)
                            .filter(|index| seen.insert(*index))
                            .ok_or("XLS データラベルの項目番号が不正または重複しています")?;
                        let point = series.point_formats.entry(index).or_default();
                        let inherited = point
                            .pie_label_flags
                            .or(series.pie_label_flags)
                            .unwrap_or_default();
                        point.pie_label_flags = Some(pie_label_flags(label, inherited, kind)?);
                        point.pie_label_position =
                            pie_label_position(label, kind)?.or(point.pie_label_position);
                        if let Some(separator) = label.child_ns("separator", C) {
                            point.pie_label_separator = Some(separator.text());
                        }
                        if let Some(layout) = label.child_ns("layout", C) {
                            let position = super::charts::manual_chart_text_position(layout);
                            let axes = layout.child_ns("manualLayout", C).map_or(0, |manual| {
                                ["x", "y"].iter().filter(|axis| manual.child_ns(axis, C).is_some()).count()
                            });
                            if axes != position.iter().flatten().count() {
                                return Err("XLS のデータラベル位置が範囲外です".into());
                            }
                            point.pie_label_manual_position = position;
                        }
                        if let Some(style) = pie_label_text_style(root, label, point.pie_label_style.as_ref().or(series.pie_label_style.as_ref()))? {
                            point.pie_label_style = Some(style);
                        }
                        if let Some(frame) = PieLabelFrame::from_xml(label, point.pie_label_frame.or(series.pie_label_frame))? {
                            point.pie_label_frame = Some(frame);
                        }
                        if let Some(key) = label.child_ns("showLegendKey", C) {
                            point.pie_label_show_key = Some(super::charts::chart_boolean_enabled(key));
                        }
                        if let Some(format) = ChartLabelNumberFormat::read_xml(label)? {
                            point.pie_label_number_format = Some(format);
                        }
                        if let Some(tx) = label.child_ns("tx", C) {
                            if let Some(link) = tx.child_ns("strRef", C).filter(|_| tx.elements().count() == 1) {
                                let formula = link.child_ns("f", C).map(Element::text)
                                    .filter(|formula| super::charts::qualified_chart_area(formula)
                                        .is_some_and(|(_, (top, left, bottom, right))| (top, left) == (bottom, right)))
                                    .ok_or("XLS グラフのデータラベルはシート名付きの1セルを参照してください")?;
                                point.pie_label_reference = Some(formula);
                                point.pie_label_text = None;
                            } else {
                                point.pie_label_text = Some(plain_pie_label_text(tx)?);
                                point.pie_label_reference = None;
                            }
                        }
                        if let Some(visibility) = label.child_ns("delete", C) {
                            point.pie_label_hidden =
                                super::charts::chart_boolean_enabled(visibility);
                        }
                    }
                }
            }
            series.fill = fill.or_else(|| {
                negative_fill.map(|_| {
                    let [r, g, b, _] = series_color;
                    [r, g, b]
                })
            });
            series.negative_fill = negative_fill;
            series.no_fill = no_fill;
            series.automatic_fill = fill.is_none() && negative_fill == Some([255; 3]);
            series.no_line = no_line;
            let [r, g, b, _] = series_color;
            series.line = line.or_else(|| {
                (scatter_connected && !no_line).then_some(LineFormat {
                    color: [r, g, b],
                    style: 0,
                    weight: 0,
                })
            });
            series.smooth = smooth;
            series.marker = marker.or_else(|| {
                let [r, g, b, _] = marker_color;
                (scatter || radar).then(|| ChartMarker {
                    symbol: if (scatter
                        && matches!(scatter_style, "marker" | "lineMarker" | "smoothMarker"))
                        || (radar && radar_style == Some("marker"))
                    {
                        "circle"
                    } else {
                        "none"
                    }
                    .into(),
                    size: 5,
                    fill: Some([r, g, b, 255]),
                    stroke: Some([r, g, b, 255]),
                    outline: Default::default(),
                })
            });
            Ok(series)
        })
        .collect::<Result<Vec<_>>>()?;
    if series.is_empty() || series.len() > 64 {
        return Err("XLS グラフの系列数は1〜64です".into());
    }
    Ok(BinaryChart {
        kind,
        groups: Vec::new(),
        secondary_axes: None,
        scatter_connected,
        bubble_options: (kind == "bubbleChart").then(|| super::charts::read_bubble_options(group)),
        series,
        bar_layout: if kind == "barChart" {
            let mut layout = super::charts::read_bar_layout(group);
            if group.child("overlap").is_none() {
                layout.overlap = None;
            }
            layout
        } else {
            BarLayout::default()
        },
        legend: legend.is_some(),
        legend_text,
        legend_side,
        legend_layout: LegendLayout12::default(),
        legend_origin: legend_geometry.unwrap_or_default().origin,
        legend_position_fractions: legend_geometry.unwrap_or_default().position_fractions,
        legend_size_points: legend_geometry.unwrap_or_default().size_points,
        legend_size_factors: legend_geometry.unwrap_or_default().size_factors,
        legend_fill,
        legend_no_fill: empty_fill || (fill.is_none() && chart.edits.legend_paint[0]),
        legend_line,
        legend_no_line: empty_line,
        vary_colors: group
            .child_ns("varyColors", C)
            .is_some_and(super::charts::chart_boolean_enabled),
        visible_only: Some(chart.pie.visible_only),
        blank_mode: chart.blank_mode,
        title: chart.title.clone(),
        title_reference: chart.title_reference.clone(),
        title_position: chart.title_position,
        title_style: title_style.cloned(),
        axis_titles: axis_titles.map(|title| title.clone()),
        axis_title_references: axis_title_references.map(|reference| reference.cloned()),
        axis_title_positions: [
            chart.category_labels.title_position,
            chart.axis_display.title_position,
        ],
        axis_title_offsets: [false, true].map(|value| read_axis_title_offset(plot, group, value)),
        axis_title_styles: axis_title_styles.map(|style| {
            style
                .filter(|style| **style != default_axis_title_style)
                .cloned()
        }),
        value_axes,
        category_intervals,
        category_auto_date: category_axis
            .filter(|axis| axis.local() == "catAx")
            .and_then(|axis| axis.child_ns("auto", C))
            .is_some_and(super::charts::chart_boolean_enabled),
        date_axis,
        category_between,
        category_crossing,
        axis_ticks,
        axis_label_colors: axis_label_fonts
            .each_ref()
            .map(|style| style.as_ref().map(|s| s.color)),
        axis_label_fonts,
        axis_label_rotations,
        axis_formats,
        axis_lines,
        category_reversed: category_axis
            .and_then(|axis| axis.child_ns("scaling", C))
            .and_then(|scaling| scaling.child_ns("orientation", C))
            .and_then(|orientation| orientation.attr("val"))
            == Some("maxMin"),
        grouping: match option("grouping") {
            Some("stacked") => "stacked",
            Some("percentStacked") => "percentStacked",
            _ => "standard",
        },
        transpose: option("barDir") == Some("bar"),
        pie_leader_lines,
        pie_leader_line_style,
        angle: option("firstSliceAng")
            .and_then(|text| text.parse().ok())
            .unwrap_or(0),
        hole: if kind == "doughnutChart" {
            let size = super::charts::read_doughnut_hole_size(group);
            if size < 10 {
                return Err("ドーナツグラフの穴が10%未満の場合は XLSX で保存してください".into());
            }
            u16::from(size)
        } else {
            0
        },
        radar_filled,
        radar_hide_labels: radar
            && plot
                .child_ns("catAx", C)
                .and_then(|axis| axis.child_ns("tickLblPos", C))
                .and_then(|label| label.attr("val"))
                .map(str::trim)
                == Some("none"),
    })
}

#[test]
fn xls_doughnut_conversion_preserves_effective_hole_size() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    for (row, label, value) in [(1, "東京", "10"), (2, "大阪", "24")] {
        sheet.ensure_cell(row, 1).input = label.into();
        sheet.ensure_cell(row, 2).input = value.into();
    }
    let mut chart = Chart::new("", "ドーナツ", "A1:B2");
    chart.series_legend = false;
    let mut xml = super::charts::chart_xml(sheet, std::slice::from_ref(sheet), &chart).unwrap();
    let body = xml.child_mut("chart").unwrap();
    body.remove("title");
    body.remove("legend");
    for (case, value, expected) in [
        ("omitted", None, 10),
        ("empty", Some(""), 10),
        ("explicit", Some("65"), 65),
        ("percent", Some("65%"), 65),
        ("office-only", Some("5"), 5),
    ] {
        let mut source = xml.clone();
        let plot = source
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap();
        let group = plot.child_mut("doughnutChart").unwrap();
        group.remove("holeSize");
        if let Some(value) = value {
            let mut hole = group.new_child("holeSize");
            if !value.is_empty() {
                hole.set("val", value);
            }
            group.push(hole);
        }
        chart.pie.hole_size = super::charts::read_doughnut_hole_size(group);
        assert_eq!(u16::from(chart.pie.hole_size), expected, "{case}");
        chart.source_xml = Some(source.bytes().into());
        let patched = editable_chart_xml(&chart, sheet, std::slice::from_ref(sheet)).unwrap();
        let patched_hole = patched
            .child("chart")
            .and_then(|body| body.child("plotArea"))
            .and_then(|plot| plot.child("doughnutChart"))
            .and_then(|group| group.child("holeSize"));
        assert_eq!(patched_hole.is_some(), value.is_some(), "{case}");
        assert_eq!(
            patched_hole.and_then(|hole| hole.attr("val")),
            value.filter(|value| !value.is_empty()),
            "{case}"
        );
        let binary = chart_for_write(&chart, sheet, std::slice::from_ref(sheet), None);
        if expected < 10 {
            assert!(binary.err().unwrap().contains("10%未満"), "{case}");
        } else {
            assert_eq!(
                binary.unwrap_or_else(|error| panic!("{case}: {error}")).hole,
                expected,
                "{case}"
            );
        }
    }
}

#[test]
fn xls_chart_axis_number_format_survives_native_save_and_reopen() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    for (row, col, text) in [(1, 1, "月"), (1, 2, "比率"), (2, 1, "四月"), (2, 2, "0.5")] {
        sheet.ensure_cell(row, col).input = text.into();
    }
    let mut chart = Chart::new("", "棒", "A1:B2");
    chart.series_legend = false;
    let mut xml = super::charts::chart_xml(sheet, std::slice::from_ref(sheet), &chart).unwrap();
    let body = xml.child_mut("chart").unwrap();
    body.remove("title");
    body.remove("legend");
    chart.source_xml = Some(xml.bytes().into());
    chart.axis_display.number_format = "0.0%\" 比率\"".into();
    chart.edits.axis_number_format = true;
    sheet.charts.push(chart);
    let path = std::env::temp_dir().join(format!("wxele-axis-numfmt-{}.xls", std::process::id()));
    super::save(&mut doc, &path).unwrap();
    let reopened = super::open(&path);
    std::fs::remove_file(path).unwrap();
    let mut reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].charts.len(), 1, "{:?}", reopened.warnings);
    assert_eq!(
        sheets[0].charts[0].axis_display.number_format,
        "0.0%\" 比率\""
    );
    assert!(!sheets[0].charts[0].axis_display.source_linked);
    sheets[0].ensure_cell(2, 2).style.number_format = "0%\" 元セル\"".into();
    let chart = &mut sheets[0].charts[0];
    chart.axis_display.source_linked = true;
    chart.edits.axis_number_format = true;
    let linked_path =
        std::env::temp_dir().join(format!("wxele-axis-linked-{}.xls", std::process::id()));
    super::save(&mut reopened, &linked_path).unwrap();
    let linked = super::open(&linked_path);
    std::fs::remove_file(linked_path).unwrap();
    let linked = linked.unwrap();
    let Content::Sheets(sheets) = &linked.content else {
        unreachable!()
    };
    assert!(sheets[0].charts[0].axis_display.source_linked);
    let pages = crate::layout::print_pages_for(
        &linked,
        &mut crate::layout::TextEngine::with_locale("ja-JP".into()),
        crate::layout::PrintScope::Chart { sheet: 0, chart: 0 },
    )
    .unwrap();
    let labels: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(labels.contains("% 元セル"), "{labels:?}");
    assert!(!labels.contains("% 比率"), "{labels:?}");
}

fn unicode(data: &[u8], count: usize) -> Result<String> {
    let flag = *data.first().ok_or("XLS グラフ文字列がありません")?;
    if flag > 1 {
        return Err("XLS グラフの分割・装飾文字列は対応中です".into());
    }
    let size = count
        .checked_mul(if flag == 1 { 2 } else { 1 })
        .ok_or("XLS 文字数が不正です")?;
    let bytes = data
        .get(1..1 + size)
        .ok_or("XLS グラフ文字列が切れています")?;
    if flag == 0 {
        Ok(bytes.iter().copied().map(char::from).collect())
    } else {
        String::from_utf16(
            &bytes
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| "XLS グラフの UTF-16 が不正です".into())
    }
}

fn chart_records<'a>(workbook: &'a [u8], pos: &mut usize) -> Result<Records<'a>> {
    let start = *pos;
    let mut records = Vec::new();
    let mut depth = 0;
    loop {
        let (id, data) = next(workbook, pos)?;
        if *pos - start > 16 * 1024 * 1024 {
            return Err("XLS グラフが大きすぎます".into());
        }
        if id == 0x0809 {
            depth += 1;
            if depth > 64 {
                return Err("XLS グラフの入れ子が深すぎます".into());
            }
        }
        if id == 0x000a {
            if depth == 0 {
                return Ok(records);
            }
            depth -= 1;
        }
        records.push((id, data));
    }
}

fn chart_local_fonts(
    records: &Records<'_>,
    global: &super::xls_fonts::Fonts,
) -> Result<super::xls_fonts::Fonts> {
    let mut fonts = global.chart_local_fonts();
    let mut font_list = false;
    for &(kind, data) in records {
        match kind {
            0x0854 => font_list = word(data, 4)? == 0x0011,
            0x0855 => font_list = false,
            0x0851 if font_list => {
                if word(data, 0)? == 0x0851 && word(data, 4)? == 0x0031 {
                    let size = usize::from(word(data, 6)?);
                    let font = data
                        .get(8..8 + size)
                        .ok_or("XLS グラフのフォントが切れています")?;
                    if fonts.chart_font_count() >= 1023 {
                        return Err("XLS グラフのフォントが多すぎます".into());
                    }
                    fonts.global(0x0031, font)?;
                }
            }
            _ => {}
        }
    }
    Ok(fonts)
}

impl BinaryChart {
    fn axes_for_parent(&mut self, parent: u16) -> &mut Self {
        if parent == 1 {
            self.secondary_axes
                .as_deref_mut()
                .expect("secondary axis parent")
        } else {
            self
        }
    }

    fn group_style(&self) -> BinaryGroupStyle {
        BinaryGroupStyle {
            kind: self.kind,
            grouping: self.grouping,
            transpose: self.transpose,
            bar_layout: self.bar_layout.clone(),
            vary_colors: self.vary_colors,
        }
    }

    fn parse(
        records: &Records<'_>,
        references: &ChartReferences,
        sheet: &str,
        fonts: &super::xls_fonts::Fonts,
    ) -> Result<Self> {
        let mut chart = Self::default();
        let local_fonts = chart_local_fonts(records, fonts)?;
        let resolve_font = |index| {
            if usize::from(index) <= fonts.chart_font_count() {
                fonts.chart_font(index)
            } else {
                local_fonts.chart_font(index - fonts.chart_font_count() as u16)
            }
        };
        let mut depth = 0_usize;
        let mut axis: Option<usize> = None;
        let mut axis_depth = 0;
        let mut axis_line_record = None;
        let mut pie_leader_record = false;
        let mut active = None;
        let mut series_depth = 0;
        let mut series_format_depth = None;
        let mut cache = None;
        let mut last_text = String::new();
        let mut label_reference = None;
        let mut label_position = None;
        let mut title_checksum = None;
        let mut label_font = None;
        let mut label_color = None;
        let mut label_deleted = false;
        let mut label_text_flags = None;
        let mut label_show_key = false;
        let mut label_number_format = None;
        let mut label_frame = None;
        let mut label_frame_depth = None;
        let mut label_has_text = false;
        let mut data_label_dlp = None;
        let mut data_label_target = None;
        let mut group = None;
        let mut axis_parent = 0;
        let mut axis_parent_depth = None;
        let mut legend_position = None;
        let mut legend_frame = None;
        for &(id, data) in records {
            let previous_axis_line = axis_line_record.take();
            let previous_pie_leader = std::mem::take(&mut pie_leader_record);
            match id {
                0x1021 if depth == axis_depth + 1 && axis.is_some() => {
                    axis_line_record = word(data, 0).ok().filter(|id| *id <= 2);
                }
                0x101c if chart.kind == "pieChart" && word(data, 0).ok() == Some(3) => {
                    pie_leader_record = true;
                }
                0x1007 if previous_pie_leader => {
                    chart.pie_leader_line_style = if word(data, 4).ok() == Some(5)
                        && word(data, 8).is_ok_and(|flags| flags & 1 == 0)
                    {
                        Some(AxisLine::Hidden)
                    } else {
                        LineFormat::read(data).map(AxisLine::Custom)
                    };
                }
                0x1007 if previous_axis_line.is_some() => {
                    let axes = chart.axes_for_parent(axis_parent);
                    if let Some(lines) = axis.and_then(|index| axes.axis_lines.get_mut(index)) {
                        let slot = usize::from(previous_axis_line.unwrap());
                        lines[slot] = Some(
                            if word(data, 8)
                                .is_ok_and(|flags| flags & 1 == 0 && (slot != 0 || flags & 4 == 0))
                                && word(data, 4).ok() == Some(5)
                            {
                                AxisLine::Hidden
                            } else if let Some(style) = LineFormat::read(data) {
                                AxisLine::Custom(style)
                            } else {
                                AxisLine::Automatic
                            },
                        );
                    }
                }
                0x1033 => {
                    depth += 1;
                    if depth > 64 {
                        return Err("XLS グラフの書式階層が深すぎます".into());
                    }
                }
                0x1034 => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or("XLS グラフの書式階層が不正です")?;
                    if active.is_some() && depth == series_depth {
                        active = None;
                    }
                    if depth == axis_depth {
                        axis = None;
                    }
                    if axis_parent_depth == Some(depth) {
                        axis_parent_depth = None;
                        axis_parent = 0;
                    }
                    if series_format_depth.is_some_and(|(owner, _)| owner == depth) {
                        series_format_depth = None;
                    }
                    if legend_position.is_some_and(|(owner, _)| owner == depth) {
                        legend_position = None;
                    }
                    if label_frame_depth == Some(depth) {
                        label_frame_depth = None;
                    }
                    if legend_frame == Some(depth) {
                        legend_frame = None;
                    }
                    if label_position.is_some_and(|(owner, _, _)| owner == depth) {
                        if legend_position.is_some_and(|(owner, _)| owner + 1 == depth)
                            && (label_font.is_some() || label_color.is_some())
                        {
                            let mut style = label_font.take().unwrap_or_else(|| Style {
                                size: if matches!(chart.kind, "pieChart" | "doughnutChart") {
                                    9.
                                } else {
                                    8.
                                },
                                ..Default::default()
                            });
                            if let Some(color) = label_color {
                                style.color = color;
                            }
                            chart.legend_text = Some(style);
                        }
                        label_position = None;
                        data_label_target = None;
                        label_frame = None;
                        title_checksum = None;
                    }
                }
                0x1003 => {
                    if chart.series.len() == 64 {
                        return Err("XLS グラフは64系列まで読み込めます".into());
                    }
                    let counts = [word(data, 6)?, word(data, 4)?, word(data, 10)?];
                    if counts.iter().any(|&n| n > 32767) {
                        return Err("XLS グラフの点数が不正です".into());
                    }
                    chart.series.push(Series {
                        counts,
                        ..Default::default()
                    });
                    active = Some(chart.series.len() - 1);
                    series_depth = depth;
                }
                0x1045 if active.is_some() && depth == series_depth + 1 => {
                    chart.series[active.unwrap()].group = Some(word(data, 0)?);
                }
                0x1041 => {
                    axis_parent = word(data, 0)?;
                    axis_parent_depth = Some(depth);
                    match axis_parent {
                        0 => {}
                        1 if chart.secondary_axes.is_none() => {
                            chart.secondary_axes = Some(Box::new(Self::default()));
                        }
                        _ => return Err("XLS グラフの軸グループが不正です".into()),
                    }
                }
                0x1051 if active.is_some() => {
                    let index = usize::from(*data.first().ok_or("XLS グラフ参照がありません")?);
                    if index > 3 {
                        return Err("XLS グラフ参照の種類が不正です".into());
                    }
                    let len = usize::from(word(data, 6)?);
                    let tokens = data.get(8..8 + len).ok_or("XLS グラフ参照が切れています")?;
                    let rt = *data.get(1).ok_or("XLS グラフ参照が短すぎます")?;
                    if rt == 2 {
                        let formula = references.formula(tokens, sheet)?;
                        // Names and external books need their own binding lifecycle.
                        if super::charts::qualified_chart_area(&formula).is_none() {
                            return Err("名前・外部ブックを参照する XLS グラフは対応中です".into());
                        }
                        chart.series[active.unwrap()].formulas[index] = Some(formula);
                    } else if !tokens.is_empty() {
                        return Err("XLS グラフの定数式による参照は対応中です".into());
                    } else if index == 2 && rt == 0 {
                        chart.series[active.unwrap()].automatic_categories = true;
                    } else if rt > 1 {
                        return Err("XLS グラフのデータ参照形式が不正です".into());
                    }
                }
                0x1006 if depth == series_depth + 1 => {
                    series_format_depth = active
                        .filter(|&index| word(data, 2).ok().map(usize::from) == Some(index))
                        .and_then(|index| {
                            let point = word(data, 0).ok()?;
                            (point == 0xffff
                                || (point <= 31_999 && point < chart.series[index].counts[0]))
                                .then_some((depth, point))
                        });
                }
                0x100a if series_format_depth.is_some_and(|(owner, _)| owner + 1 == depth) => {
                    let pattern = word(data, 8)?;
                    if let Some(index) = active
                        && pattern == 0
                    {
                        let (_, point) = series_format_depth.unwrap();
                        if point == 0xffff {
                            let series = &mut chart.series[index];
                            series.fill = None;
                            series.no_fill = true;
                            series.negative_fill = None;
                            series.automatic_fill = false;
                        } else {
                            let format =
                                chart.series[index].point_formats.entry(point).or_default();
                            format.fill = None;
                            format.no_fill = true;
                        }
                    } else if let Some(index) = active
                        && pattern == 1
                        && let Some(&color) = data.first_chunk::<3>()
                    {
                        let flags = word(data, 10)?;
                        let automatic = flags & 1 != 0;
                        let series = &mut chart.series[index];
                        let (_, point) = series_format_depth.unwrap();
                        if point == 0xffff {
                            series.fill = (!automatic).then_some(color);
                            series.no_fill = false;
                            series.automatic_fill = automatic;
                            if flags & 2 != 0 {
                                series.negative_fill = if automatic {
                                    Some([255; 3])
                                } else {
                                    data.get(4..7).and_then(|bytes| bytes.try_into().ok())
                                };
                            }
                        } else if !automatic {
                            let format = series.point_formats.entry(point).or_default();
                            format.fill = Some(color);
                            format.no_fill = false;
                        }
                    }
                }
                0x100c if series_format_depth.is_some_and(|(owner, _)| owner + 1 == depth) => {
                    if let Some(index) = active {
                        let flags = Some((word(data, 0)? & 0x77) | LEGACY_LABEL_FLAG);
                        let (_, point) = series_format_depth.unwrap();
                        let series = &mut chart.series[index];
                        if point == 0xffff {
                            series.pie_label_flags = flags;
                        } else {
                            series
                                .point_formats
                                .entry(point)
                                .or_default()
                                .pie_label_flags = flags;
                        }
                    }
                }
                0x100b if series_format_depth.is_some_and(|(owner, _)| owner + 1 == depth) => {
                    if let Some(index) = active {
                        let explosion = word(data, 0)?;
                        if explosion > i16::MAX as u16 {
                            return Err("XLS 円グラフの切り離し設定が不正です".into());
                        }
                        let series = &mut chart.series[index];
                        let (_, point) = series_format_depth.unwrap();
                        if point == 0xffff {
                            series.explosion = Some(explosion);
                        } else {
                            series.point_formats.entry(point).or_default().explosion =
                                Some(explosion);
                        }
                    }
                }
                0x1007 if series_format_depth.is_some_and(|(owner, _)| owner + 1 == depth) => {
                    if let Some(index) = active {
                        let line = LineFormat::read(data);
                        let no_line = word(data, 4).ok() == Some(5)
                            && word(data, 8).is_ok_and(|flags| flags & 1 == 0);
                        let series = &mut chart.series[index];
                        let (_, point) = series_format_depth.unwrap();
                        if point == 0xffff {
                            series.line = line;
                            series.no_line = no_line;
                        } else if line.is_some() || no_line {
                            let style = series.point_formats.entry(point).or_default();
                            style.line = line;
                            style.no_line = no_line;
                        }
                    }
                }
                0x105d
                    if series_format_depth
                        .is_some_and(|(owner, point)| owner + 1 == depth && point == 0xffff) =>
                {
                    if let Some(index) = active {
                        chart.series[index].smooth = Some(word(data, 0)? & 1 != 0);
                    }
                }
                0x1009 if series_format_depth.is_some_and(|(owner, _)| owner + 1 == depth) => {
                    if let Some(index) = active
                        && let Some(marker) = read_marker_format(data)
                    {
                        let (_, point) = series_format_depth.unwrap();
                        if point == 0xffff {
                            chart.series[index].marker = Some(marker);
                        } else {
                            chart.series[index]
                                .point_formats
                                .entry(point)
                                .or_default()
                                .marker = Some(marker);
                        }
                    }
                }
                0x1025 if active.is_none() => {
                    last_text.clear();
                    label_has_text = false;
                    label_reference = None;
                    label_number_format = None;
                    let default_position = word(data, 28).is_ok_and(|flags| flags & 0xf == 0xa);
                    label_position = Some((depth, None, default_position));
                    title_checksum = None;
                    label_font = None;
                    let text_flags = word(data, 24).unwrap_or_default();
                    label_deleted = text_flags & 0x40 != 0;
                    label_show_key = text_flags & 2 != 0;
                    label_text_flags = (text_flags & 0x10 != 0)
                        .then(|| {
                            ((text_flags & 0x0004) >> 2)
                                | ((text_flags & 0x0200) >> 7)
                                | ((text_flags & 0x0400) >> 9)
                                | ((text_flags & 0x0800) >> 6)
                                | ((text_flags & 0x1000) >> 8)
                        })
                        .filter(|flags| *flags != 0);
                    data_label_dlp = word(data, 28).ok().and_then(|flags| match flags & 0xf {
                        code @ 0..=8 => Some(code as u8),
                        9 => Some(0),
                        _ => None,
                    });
                    label_color = data.get(4..7).and_then(|rgb| {
                        (word(data, 24).ok()? & 1 == 0).then(|| rgb.try_into().unwrap())
                    });
                }
                0x1026 if label_position.is_some_and(|(owner, _, _)| owner + 1 == depth) => {
                    label_font = resolve_font(word(data, 0)?);
                }
                0x1051
                    if active.is_none()
                        && data.first() == Some(&0)
                        && label_position.is_some_and(|(owner, _, _)| owner + 1 == depth) =>
                {
                    let source_linked = word(data, 2)? & 1 == 0;
                    let format = word(data, 4)?;
                    let code = fonts
                        .differential_number_format(format)
                        .unwrap_or_else(|| "General".into());
                    label_number_format = Some(ChartLabelNumberFormat {
                        code,
                        source_linked,
                    });
                    if data.get(1) == Some(&2) {
                        let len = usize::from(word(data, 6)?);
                        label_reference = Some(
                            data.get(8..8 + len)
                                .ok_or("XLS グラフの文字列の参照先が切れています")?,
                        );
                    }
                }
                0x100d => {
                    let count = usize::from(*data.get(2).ok_or("XLS グラフの文字数がありません")?);
                    let text = unicode(&data[3..], count)?;
                    if let Some(index) = active {
                        chart.series[index].name = text;
                    } else {
                        last_text = text;
                        label_has_text = true;
                    }
                }
                0x1027
                    if word(data, 0)? == 4
                        && label_position.is_some_and(|(owner, _, _)| owner + 1 == depth)
                        && supports_data_labels(chart.kind) =>
                {
                    let index = usize::from(word(data, 2)?);
                    let point = word(data, 4)?;
                    if let Some(series) = chart.series.get_mut(index) {
                        let style = if label_font.is_some() || label_color.is_some() {
                            let mut style = label_font
                                .take()
                                .or_else(|| series.pie_label_style.clone())
                                .unwrap_or_else(|| Style {
                                    size: 9.,
                                    ..Default::default()
                                });
                            if let Some(color) = label_color {
                                style.color = color;
                            }
                            Some(style)
                        } else {
                            None
                        };
                        let text_flags = label_text_flags.map(|flags| {
                            if chart.kind == "areaChart" || chart.radar_filled {
                                if flags & 0x10 != 0 {
                                    (flags & !0x10) | 0x40
                                } else {
                                    flags
                                }
                            } else {
                                flags
                            }
                        });
                        if point == 0xffff {
                            series.pie_label_flags = text_flags.or(series.pie_label_flags);
                            series.pie_label_style = style;
                            series.pie_label_frame = label_frame;
                            series.pie_label_show_key = Some(label_show_key);
                            series.pie_label_number_format = label_number_format.take();
                            series.pie_label_position = data_label_dlp;
                            data_label_target = Some((index, point));
                        } else if point < series.counts[0] && point <= 31_999 {
                            let label = series.point_formats.entry(point).or_default();
                            label.pie_label_flags = text_flags.or(label.pie_label_flags);
                            label.pie_label_hidden = label_deleted;
                            label.pie_label_style = style;
                            label.pie_label_frame = label_frame;
                            label.pie_label_number_format = label_number_format.take();
                            label.pie_label_show_key = (Some(label_show_key)
                                != series.pie_label_show_key
                                || label_show_key)
                                .then_some(label_show_key);
                            label.pie_label_position = data_label_dlp;
                            label.pie_label_reference = label_reference
                                .take()
                                .map(|tokens| chart_cell_reference(references, tokens, sheet))
                                .transpose()?;
                            label.pie_label_text = label_has_text.then(|| last_text.clone());
                            data_label_target = Some((index, point));
                        }
                    }
                }
                0x086b
                    if data_label_target.is_some()
                        && label_position.is_some_and(|(owner, _, _)| owner + 1 == depth) =>
                {
                    let (index, point) = data_label_target.unwrap();
                    let options = word(data, 12)?;
                    let flags = ((options & 1) << 6)
                        | ((options & 2) << 3)
                        | ((options & 4) >> 2)
                        | ((options & 8) >> 2)
                        | ((options & 0x10) << 1);
                    let count = usize::from(word(data, 14)?);
                    let separator = if count == 0 {
                        String::new()
                    } else {
                        unicode(
                            data.get(16..).ok_or("XLS データラベルが切れています")?,
                            count,
                        )?
                    };
                    let series = &mut chart.series[index];
                    let inherited = if point == 0xffff {
                        default_pie_label_separator(flags)
                    } else {
                        series
                            .pie_label_separator
                            .as_deref()
                            .unwrap_or_else(|| default_pie_label_separator(flags))
                    };
                    let separator = (separator != inherited).then_some(separator);
                    if point == 0xffff {
                        series.pie_label_separator = separator;
                        series.pie_label_flags = Some(flags);
                    } else {
                        let label = series.point_formats.entry(point).or_default();
                        label.pie_label_flags = Some(flags);
                        label.pie_label_separator = separator;
                    }
                }
                0x1027 if word(data, 0)? == 1 => {
                    chart.title.clone_from(&last_text);
                    if label_position.is_some_and(|(owner, _, _)| owner + 1 == depth)
                        && (label_font.is_some() || label_color.is_some())
                    {
                        let mut font = label_font.take().unwrap_or_else(|| Style {
                            size: 12.,
                            bold: true,
                            ..Default::default()
                        });
                        if let Some(color) = label_color {
                            font.color = color;
                        }
                        chart.title_style = Some(PieLabelTextStyle::from_style(font));
                    }
                    chart.title_position = [None; 2];
                    if let Some((owner, Some(position), default_position)) = label_position
                        && owner + 1 == depth
                    {
                        title_checksum =
                            Some((None, title_layout_checksum(position, default_position)));
                        chart.title_position = position.map(|value| {
                            (value != 0 && (-4000..=4000).contains(&value)).then_some(
                                ChartTitleCoordinate {
                                    edge: false,
                                    millionths: i32::from(value) * 250,
                                },
                            )
                        });
                    }
                    if let Some(tokens) = label_reference.take() {
                        chart.title_reference =
                            Some(chart_cell_reference(references, tokens, sheet)?);
                    }
                }
                0x1027 if matches!(word(data, 0)?, 2 | 3) => {
                    if label_position.is_some_and(|(owner, _, _)| owner + 1 == depth) {
                        let index = usize::from(word(data, 0)? == 2);
                        let axes = chart.axes_for_parent(axis_parent);
                        axes.axis_titles[index].clone_from(&last_text);
                        if let Some((_, Some(position), default_position)) = label_position {
                            axes.axis_title_offsets[index] = position;
                            title_checksum = Some((
                                Some(index),
                                title_layout_checksum(position, default_position),
                            ));
                        }
                        if let Some(tokens) = label_reference.take() {
                            axes.axis_title_references[index] =
                                Some(chart_cell_reference(references, tokens, sheet)?);
                        }
                        if label_font.is_some() || label_color.is_some() {
                            let mut font = label_font.take().unwrap_or_else(|| Style {
                                size: 10.,
                                ..Default::default()
                            });
                            if let Some(color) = label_color {
                                font.color = color;
                            }
                            axes.axis_title_styles[index] =
                                Some(PieLabelTextStyle::from_style(font));
                        }
                    }
                }
                CHART_LABEL_LAYOUT => {
                    if legend_position.is_some_and(|(owner, _)| owner + 1 == depth) {
                        chart.legend_layout.read_position(data);
                    }
                    if let Some((series, point)) = data_label_target
                        && point != 0xffff
                        && let Some((owner, Some(offset), moved)) = label_position
                        && owner + 1 == depth
                        && let Some(position) =
                            read_title_layout(data, title_layout_checksum(offset, moved))
                    {
                        chart.series[series]
                            .point_formats
                            .entry(point)
                            .or_default()
                            .pie_label_manual_position = position;
                    }
                    if let Some((owner, ..)) = label_position
                        && owner + 1 == depth
                        && let Some((axis, checksum)) = title_checksum
                        && let Some(position) = read_title_layout(data, checksum)
                    {
                        if let Some(index) = axis {
                            chart.axes_for_parent(axis_parent).axis_title_positions[index] =
                                position;
                        } else {
                            chart.title_position = position;
                        }
                    }
                }
                0x1014 => {
                    if let Some((order, axis_parent)) = group {
                        chart.groups.push(BinaryChartGroup {
                            order,
                            axis_parent,
                            style: chart.group_style(),
                        });
                    }
                    group = Some((word(data, 18)?, axis_parent));
                    chart.kind = "";
                    chart.grouping = "";
                    chart.transpose = false;
                    chart.bar_layout = BarLayout::default();
                    chart.vary_colors = word(data, 16)? & 1 != 0;
                }
                0x1017 => {
                    chart.kind = "barChart";
                    chart.bar_layout = BarLayout {
                        gap_width: word(data, 2)?,
                        overlap: Some(word(data, 0)? as i16),
                    };
                    chart.bar_layout.validate()?;
                    let flags = word(data, 4)?;
                    chart.transpose = flags & 1 != 0;
                    chart.grouping = grouping(flags >> 1);
                }
                0x1018 | 0x101a => {
                    chart.kind = if id == 0x1018 {
                        "lineChart"
                    } else {
                        "areaChart"
                    };
                    chart.grouping = grouping(word(data, 0)?);
                }
                0x1019 => {
                    chart.angle = word(data, 0)?;
                    chart.hole = word(data, 2)?;
                    chart.pie_leader_lines = word(data, 4).is_ok_and(|flags| flags & 2 != 0);
                    if chart.angle > 360 || chart.hole > 90 || (chart.hole > 0 && chart.hole < 10) {
                        return Err("XLS 円グラフの角度・穴の大きさが不正です".into());
                    }
                    chart.kind = if chart.hole == 0 {
                        "pieChart"
                    } else {
                        "doughnutChart"
                    };
                }
                0x101b => {
                    let flags = word(data, 4)?;
                    if flags & 1 != 0 {
                        let scale = word(data, 0)?;
                        let size = word(data, 2)?;
                        if scale > 300 || !matches!(size, 1 | 2) {
                            return Err("XLS バブルチャートのサイズ設定が不正です".into());
                        }
                        chart.kind = "bubbleChart";
                        chart.bubble_options = Some((scale, size == 1, flags & 2 != 0));
                    } else {
                        chart.kind = "scatterChart";
                    }
                }
                0x103e | 0x1040 => {
                    chart.kind = "radarChart";
                    chart.radar_filled = id == 0x1040;
                    chart.radar_hide_labels = data.len() >= 4 && word(data, 0)? & 1 == 0;
                }
                0x1015 => {
                    chart.legend = true;
                    // The position is stored by the legend's Pos record, not
                    // by the legacy rectangle in Legend.
                    legend_position = word(data, 18)
                        .ok()
                        .filter(|flags| flags & 0x20 == 0)
                        .map(|flags| (depth, flags));
                    if let Some((_, flags)) = legend_position {
                        chart.legend_layout.legacy_size = [
                            u32::from_le_bytes(data[8..12].try_into().unwrap()),
                            u32::from_le_bytes(data[12..16].try_into().unwrap()),
                        ];
                        chart.legend_layout.position_flags = flags;
                    }
                }
                0x104f => {
                    if let Some((owner, position, _)) = &mut label_position
                        && *owner + 1 == depth
                        && let (Ok(2), Ok(2), Ok(x), Ok(y)) =
                            (word(data, 0), word(data, 2), word(data, 4), word(data, 8))
                    {
                        *position = Some([x as i16, y as i16]);
                    }
                    if let Some((owner, flags)) = legend_position
                        && owner + 1 == depth
                        && let (Ok(5), Ok(mode @ (1 | 2)), Ok(x), Ok(y)) =
                            (word(data, 0), word(data, 2), word(data, 4), word(data, 8))
                    {
                        chart.legend_layout.legacy_position = Some([x, y]);
                        chart.legend_origin = [
                            (flags & 0x05 == 0 && x < 4000).then_some(x),
                            (flags & 0x09 == 0 && y < 4000).then_some(y),
                        ];
                        chart.legend_size_points = (mode == 1)
                            .then(|| {
                                let width = word(data, 12).ok()?;
                                let height = word(data, 16).ok()?;
                                (width > 0
                                    && height > 0
                                    && i16::try_from(width).is_ok()
                                    && i16::try_from(height).is_ok())
                                .then_some([width, height])
                            })
                            .flatten();
                    }
                }
                0x1032
                    if supports_data_labels(chart.kind)
                        && label_position.is_some_and(|(owner, _, _)| owner + 1 == depth)
                        && !legend_position.is_some_and(|(owner, _)| owner + 1 == depth) =>
                {
                    if word(data, 0).ok() == Some(0) {
                        label_frame = Some(PieLabelFrame::default());
                        label_frame_depth = Some(depth);
                    }
                }
                0x1007 if label_frame_depth.is_some_and(|owner| owner + 1 == depth) => {
                    if let Some(frame) = &mut label_frame {
                        frame.line = if word(data, 8).is_ok_and(|flags| flags & 1 != 0) {
                            Some(AxisLine::Automatic)
                        } else if word(data, 4).ok() == Some(5) {
                            Some(AxisLine::Hidden)
                        } else {
                            LineFormat::read(data).map(AxisLine::Custom)
                        };
                    }
                }
                0x100a if label_frame_depth.is_some_and(|owner| owner + 1 == depth) => {
                    if let Some(frame) = &mut label_frame
                        && word(data, 8).ok() == Some(1)
                        && word(data, 10).is_ok_and(|flags| flags & 1 == 0)
                    {
                        frame.fill = data.first_chunk().copied();
                    }
                }
                0x1032 if legend_position.is_some_and(|(owner, _)| owner + 1 == depth) => {
                    legend_frame = (word(data, 0).ok() == Some(0)).then_some(depth);
                    chart.legend_layout.auto_size = word(data, 2).ok().map(|flags| flags & 1 != 0);
                }
                0x1007 if legend_frame.is_some_and(|owner| owner + 1 == depth) => {
                    chart.legend_no_line = word(data, 4).ok() == Some(5)
                        && word(data, 8).is_ok_and(|flags| flags & 1 == 0);
                    chart.legend_line = LineFormat::read(data);
                }
                0x100a if legend_frame.is_some_and(|owner| owner + 1 == depth) => {
                    chart.legend_no_fill = word(data, 8).ok() == Some(0)
                        && word(data, 10).is_ok_and(|flags| flags & 1 == 0);
                    if word(data, 8).ok() == Some(1)
                        && word(data, 10).is_ok_and(|flags| flags & 1 == 0)
                        && let Some(&[r, g, b]) = data.first_chunk::<3>()
                    {
                        chart.legend_fill = Some([r, g, b]);
                    }
                }
                0x101d => {
                    axis = Some(usize::from(word(data, 0)?));
                    axis_depth = depth;
                }
                0x101e if depth == axis_depth + 1 => {
                    let axes = chart.axes_for_parent(axis_parent);
                    if let Some(index) = axis.filter(|&index| index < axes.axis_ticks.len()) {
                        axes.axis_ticks[index] = data.first_chunk::<3>().copied();
                        axes.axis_label_rotations[index] = tick_rotation(data);
                        axes.axis_label_colors[index] = data.get(4..7).and_then(|rgb| {
                            (word(data, 24).ok()? & 1 == 0).then(|| rgb.try_into().unwrap())
                        });
                    }
                }
                0x1026 if depth == axis_depth + 1 => {
                    let axes = chart.axes_for_parent(axis_parent);
                    if let Some(slot) = axis.and_then(|index| axes.axis_label_fonts.get_mut(index))
                    {
                        *slot = resolve_font(word(data, 0)?);
                    }
                }
                0x104e if depth == axis_depth + 1 => {
                    let axes = chart.axes_for_parent(axis_parent);
                    if let Some(slot) = axis.and_then(|index| axes.axis_formats.get_mut(index)) {
                        let id = word(data, 0)?;
                        *slot = Some(
                            fonts
                                .differential_number_format(id)
                                .ok_or("XLS グラフ軸の数値書式がありません")?,
                        );
                    }
                }
                0x1062 if axis == Some(0) && depth == axis_depth + 1 => {
                    let axes = chart.axes_for_parent(axis_parent);
                    axes.date_axis = BinaryDateAxis::read(data)?;
                    axes.category_auto_date = word(data, 16)? & 0x80 != 0;
                }
                0x1020 if axis == Some(0) => {
                    let axes = chart.axes_for_parent(axis_parent);
                    let flags = word(data, 6)?;
                    axes.category_reversed = flags & 4 != 0;
                    axes.category_between = Some(flags & 1 != 0);
                    let crossing = word(data, 0)?;
                    axes.category_crossing = if flags & 2 != 0 {
                        Some(CategoryCrossing::Last)
                    } else if (2..=31_999).contains(&crossing) {
                        Some(CategoryCrossing::Index(crossing))
                    } else {
                        None
                    };
                    axes.category_intervals = [word(data, 2)?, word(data, 4)?].map(|value| {
                        if (1..=31_999).contains(&value) {
                            value
                        } else {
                            1
                        }
                    });
                }
                0x101f => {
                    let axes = chart.axes_for_parent(axis_parent);
                    if let Some(slot) = axis.and_then(|index| axes.value_axes.get_mut(index)) {
                        *slot = Some(ValueAxis::read(data)?);
                    }
                }
                0x089e if depth == axis_depth + 1 && word(data, 18).ok() == Some(1) => {
                    let axes = chart.axes_for_parent(axis_parent);
                    if let Some(value_axis) = axis
                        .and_then(|index| axes.value_axes.get_mut(index))
                        .and_then(Option::as_mut)
                    {
                        value_axis.apply_log_extension(data)?;
                    }
                }
                0x1044 => {
                    chart.visible_only = Some(word(data, 0)? & 2 != 0);
                    chart.blank_mode = match data.get(2) {
                        Some(0) => ChartBlankMode::Gap,
                        Some(1) => ChartBlankMode::Zero,
                        Some(2) => ChartBlankMode::Span,
                        _ => return Err("XLS グラフの空欄設定が不正です".into()),
                    };
                }
                0x103a | 0x103f | 0x104a | 0x104b | 0x105b => {
                    return Err("XLS の3D・曲面・補助系列のグラフは対応中です".into());
                }
                0x1065 => {
                    let index = word(data, 0)?;
                    if !(1..=3).contains(&index) {
                        return Err("XLS グラフのキャッシュ番号が不正です".into());
                    }
                    cache = Some(usize::from(index - 1));
                }
                0x0203 | 0x0204 | 0x0205 | 0x0201 if cache.is_some() => {
                    let point = u32::from(word(data, 0)?);
                    let series = chart
                        .series
                        .get_mut(usize::from(word(data, 2)?))
                        .ok_or("XLS グラフのキャッシュ系列が範囲外です")?;
                    let cache = cache.unwrap();
                    if point >= u32::from(series.counts[cache]) {
                        return Err("XLS グラフのキャッシュ点が範囲外です".into());
                    }
                    let value = match id {
                        0x0203 => {
                            let value = f64::from_le_bytes(
                                data.get(6..14)
                                    .ok_or("XLS グラフの数値が短すぎます")?
                                    .try_into()
                                    .unwrap(),
                            );
                            if !value.is_finite() {
                                return Err("XLS グラフの数値が不正です".into());
                            }
                            value.to_string()
                        }
                        0x0204 => unicode(
                            data.get(8..).ok_or("XLS グラフの項目がありません")?,
                            usize::from(word(data, 6)?),
                        )?,
                        0x0205 => {
                            let value = *data
                                .get(6)
                                .ok_or("XLS グラフの論理・エラー値がありません")?;
                            match data.get(7) {
                                Some(0) if value <= 1 => value.to_string(),
                                Some(1) => super::legacy::error_name(value)
                                    .ok_or("XLS グラフのエラー値が不正です")?
                                    .into(),
                                _ => return Err("XLS グラフの論理・エラー種別が不正です".into()),
                            }
                        }
                        _ => continue,
                    };
                    if series.points[cache].insert(point, value).is_some() {
                        return Err("XLS グラフのキャッシュ点が重複しています".into());
                    }
                }
                _ => {}
            }
        }
        if depth != 0 || chart.kind.is_empty() || chart.series.is_empty() {
            return Err("未対応または不正な XLS グラフです".into());
        }
        if let Some((order, axis_parent)) = group.filter(|_| !chart.groups.is_empty()) {
            chart.groups.push(BinaryChartGroup {
                order,
                axis_parent,
                style: chart.group_style(),
            });
            let mut orders = std::collections::BTreeSet::new();
            if chart.groups.iter().any(|group| {
                group.order > 9
                    || !orders.insert(group.order)
                    || group.style.transpose
                    || !matches!(group.style.kind, "barChart" | "lineChart" | "areaChart")
            }) || chart.series.iter().any(|series| {
                series
                    .group
                    .is_none_or(|index| index as usize >= chart.groups.len())
            }) || chart.groups.iter().enumerate().any(|(index, _)| {
                !chart
                    .series
                    .iter()
                    .any(|series| series.group == Some(index as u16))
            }) {
                return Err("旧 XLS の複合グラフの構成に未対応の設定があります".into());
            }
            if chart.secondary_axes.is_some()
                && !chart
                    .groups
                    .iter()
                    .min_by_key(|group| group.order)
                    .is_some_and(|group| group.axis_parent == 0)
            {
                return Err("XLS 複合グラフの第1軸がありません".into());
            }
            if chart
                .secondary_axes
                .as_ref()
                .is_some_and(|secondary| secondary.date_axis.is_some() != chart.date_axis.is_some())
            {
                return Err("旧 XLS の異なる種類の項目軸は対応中です".into());
            }
            chart.kind = chart
                .groups
                .iter()
                .min_by_key(|group| group.order)
                .unwrap()
                .style
                .kind;
        }
        Ok(chart)
    }

    fn resolve_automatic_date_axis(&mut self, sheet: &Sheet, sheets: &[Sheet], system: DateSystem) {
        if !matches!(self.kind, "barChart" | "lineChart" | "areaChart") {
            return;
        }
        let detect = |parent, axes: &BinaryChart| -> Option<bool> {
            if !axes.category_auto_date {
                return Some(axes.date_axis.is_some());
            }
            let series = self.series.iter().filter(|series| {
                let group = series
                    .group
                    .and_then(|index| self.groups.get(usize::from(index)));
                group.map_or(parent == 0, |group| group.axis_parent == parent)
            });
            let mut detected = None;
            for series in series {
                let is_date = if series.automatic_categories {
                    false
                } else {
                    calendar_categories(series.formulas[2].as_deref()?, sheet, sheets, system)?
                };
                if detected.is_some_and(|previous| previous != is_date) {
                    return None;
                }
                detected = Some(is_date);
            }
            detected
        };
        let Some(primary) = detect(0, self) else {
            return;
        };
        // The shared model needs both category axes to have the same type.
        if self
            .secondary_axes
            .as_deref()
            .is_some_and(|axes| detect(1, axes) != Some(primary))
        {
            return;
        }
        let apply = |axes: &mut BinaryChart| {
            if primary {
                axes.date_axis.get_or_insert_with(|| BinaryDateAxis {
                    auto_type: true,
                    stored_auto_base: None,
                    base: None,
                    bounds: [None, None],
                    intervals: [None, None],
                    crossing: None,
                });
            } else if axes.date_axis.take().is_some() {
                if matches!(axes.category_crossing, Some(CategoryCrossing::Index(_))) {
                    axes.category_crossing = Some(CategoryCrossing::Index(1));
                }
            }
        };
        apply(self);
        if let Some(axes) = &mut self.secondary_axes {
            apply(axes);
        }
    }

    fn group_xml(
        &self,
        root: &Element,
        style: &BinaryGroupStyle,
        series: &[(usize, &Series)],
        axis_parent: u16,
    ) -> Result<Element> {
        let axes = if axis_parent == 1 {
            self.secondary_axes
                .as_deref()
                .ok_or("XLS グラフの第2軸がありません")?
        } else {
            self
        };
        let mut group = root.new_child(style.kind);
        if style.kind == "barChart" {
            group.push(
                root.new_child("barDir")
                    .with("val", if style.transpose { "bar" } else { "col" }),
            );
        }
        if matches!(style.kind, "barChart" | "lineChart" | "areaChart") {
            group.push(root.new_child("grouping").with(
                "val",
                if style.kind == "barChart" && matches!(style.grouping, "" | "standard") {
                    "clustered"
                } else if style.grouping.is_empty() {
                    "standard"
                } else {
                    style.grouping
                },
            ));
        }
        if style.kind == "scatterChart" {
            let connected =
                self.scatter_connected || self.series.iter().any(|series| series.line.is_some());
            let smooth = connected
                && self
                    .series
                    .iter()
                    .filter(|series| !series.no_line)
                    .all(|series| series.smooth == Some(true));
            let markers = self.series.iter().any(|series| {
                series
                    .marker
                    .as_ref()
                    .is_none_or(|marker| marker.symbol != "none")
                    || series.point_formats.values().any(|point| {
                        point
                            .marker
                            .as_ref()
                            .is_some_and(|marker| marker.symbol != "none")
                    })
            });
            let style = match (connected, smooth, markers) {
                (true, true, true) => "smoothMarker",
                (true, true, false) => "smooth",
                (true, false, true) => "lineMarker",
                (true, false, false) => "line",
                (false, _, true) => "marker",
                (false, _, false) => "none",
            };
            group.push(root.new_child("scatterStyle").with("val", style));
        }
        if style.kind == "radarChart" {
            group.push(root.new_child("radarStyle").with(
                "val",
                if self.radar_filled {
                    "filled"
                } else if self.series.iter().any(|series| {
                    series
                        .marker
                        .as_ref()
                        .is_some_and(|marker| marker.symbol != "none")
                }) {
                    "marker"
                } else {
                    "standard"
                },
            ));
        }
        if style.vary_colors && series.len() == 1 && style.kind != "areaChart" {
            group.push(root.new_child("varyColors").with("val", "1"));
        }
        let numeric_x = matches!(style.kind, "scatterChart" | "bubbleChart");
        for (index, series) in series {
            let mut ser = root.new_child("ser");
            ser.push(root.new_child("idx").with("val", &index.to_string()));
            ser.push(root.new_child("order").with("val", &index.to_string()));
            let mut tx = root.new_child("tx");
            if let Some(formula) = &series.formulas[0] {
                let mut reference = root.new_child("strRef");
                reference.push(root.value_child("f", formula));
                let mut cache = root.new_child("strCache");
                cache.push(root.new_child("ptCount").with("val", "1"));
                if !series.name.is_empty() {
                    let mut point = root.new_child("pt").with("idx", "0");
                    point.push(root.value_child("v", &super::xlsx::encode_xstring(&series.name)));
                    cache.push(point);
                }
                reference.push(cache);
                tx.push(reference);
            } else {
                tx.push(root.value_child("v", &super::xlsx::encode_xstring(&series.name)));
            }
            ser.push(tx);
            let paint_position = ser.children.len();
            let pie = matches!(style.kind, "pieChart" | "doughnutChart");
            let point_markers = matches!(style.kind, "lineChart" | "scatterChart")
                || style.kind == "radarChart" && !self.radar_filled;
            if pie || point_markers || matches!(style.kind, "barChart" | "bubbleChart") {
                if let Some(explosion) = series.explosion.filter(|_| pie) {
                    ser.push(
                        root.new_child("explosion")
                            .with("val", &explosion.to_string()),
                    );
                }
                for (&index, point) in &series.point_formats {
                    if point_markers && point.marker.is_none() {
                        continue;
                    }
                    let mut shape = root.new_child("dPt");
                    shape.push(root.new_child("idx").with("val", &index.to_string()));
                    if let Some(explosion) = point.explosion.filter(|_| pie) {
                        shape.push(
                            root.new_child("explosion")
                                .with("val", &explosion.to_string()),
                        );
                    }
                    if !point_markers
                        && (point.fill.is_some()
                            || point.no_fill
                            || point.line.is_some()
                            || point.no_line)
                    {
                        let mut paint = root.new_child("spPr").with(
                            "xmlns:a",
                            "http://schemas.openxmlformats.org/drawingml/2006/main",
                        );
                        if let Some([r, g, b]) = point.fill {
                            let mut fill = Element::new("a:solidFill");
                            fill.push(
                                fill.new_child("srgbClr")
                                    .with("val", &format!("{r:02X}{g:02X}{b:02X}")),
                            );
                            paint.push(fill);
                        } else if point.no_fill {
                            paint.push(Element::new("a:noFill"));
                        }
                        if point.no_line {
                            let mut line = Element::new("a:ln");
                            line.push(Element::new("a:noFill"));
                            paint.push(line);
                        } else if let Some(line) = point.line {
                            paint.push(line.xml());
                        }
                        shape.push(paint);
                    }
                    if let Some(marker) = point.marker.as_ref().filter(|_| point_markers) {
                        super::charts::write_marker(&mut shape, marker);
                    }
                    if shape.elements().count() > 1
                        || (point.pie_label_flags.is_none()
                            && !point.pie_label_hidden
                            && point.pie_label_position.is_none()
                            && point.pie_label_separator.is_none()
                            && point.pie_label_text.is_none()
                            && point.pie_label_reference.is_none()
                            && point.pie_label_manual_position.iter().all(Option::is_none)
                            && point.pie_label_style.is_none()
                            && point.pie_label_frame.is_none()
                            && point.pie_label_show_key.is_none()
                            && point.pie_label_number_format.is_none())
                    {
                        ser.push(shape);
                    }
                }
            }
            if let Some(line) = series.line
                && (matches!(style.kind, "lineChart" | "scatterChart")
                    || style.kind == "radarChart" && !self.radar_filled)
            {
                let mut paint = root.new_child("spPr").with(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                );
                paint.push(line.xml());
                ser.children.insert(paint_position, Node::Element(paint));
            } else if series.no_line
                && (style.kind == "lineChart"
                    || style.kind == "radarChart" && !self.radar_filled
                    || style.kind == "scatterChart"
                        && group
                            .child("scatterStyle")
                            .and_then(|style| style.attr("val"))
                            .is_some_and(super::charts::scatter_style_has_lines))
            {
                let mut paint = root.new_child("spPr").with(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                );
                let mut line = Element::new("a:ln");
                line.push(Element::new("a:noFill"));
                paint.push(line);
                ser.children.insert(paint_position, Node::Element(paint));
            }
            if (filled_series(style.kind) || self.radar_filled)
                && (series.fill.is_some()
                    || series.no_fill
                    || series.line.is_some()
                    || series.no_line)
            {
                let mut paint = root.new_child("spPr").with(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                );
                if let Some([r, g, b]) = series.fill.filter(|_| !series.automatic_fill) {
                    let mut fill = Element::new("a:solidFill");
                    fill.push(
                        fill.new_child("srgbClr")
                            .with("val", &format!("{r:02X}{g:02X}{b:02X}")),
                    );
                    paint.push(fill);
                } else if series.no_fill {
                    paint.push(Element::new("a:noFill"));
                }
                if series.no_line {
                    let mut line = Element::new("a:ln");
                    line.push(Element::new("a:noFill"));
                    paint.push(line);
                } else if let Some(line) = series.line {
                    paint.push(line.xml());
                }
                ser.children.insert(paint_position, Node::Element(paint));
            }
            if supports_data_labels(style.kind) {
                let mut labels = root.new_child("dLbls");
                for (&index, point) in &series.point_formats {
                    if point.pie_label_flags.is_some()
                        || point.pie_label_hidden
                        || point.pie_label_position.is_some()
                        || point.pie_label_separator.is_some()
                        || point.pie_label_text.is_some()
                        || point.pie_label_reference.is_some()
                        || point.pie_label_manual_position.iter().any(Option::is_some)
                        || point.pie_label_style.is_some()
                        || point.pie_label_frame.is_some()
                        || point.pie_label_show_key.is_some()
                        || point.pie_label_number_format.is_some()
                    {
                        let mut label = root.new_child("dLbl");
                        label.push(root.new_child("idx").with("val", &index.to_string()));
                        if point.pie_label_hidden {
                            label.push(root.new_child("delete").with("val", "1"));
                        }
                        append_title_layout(&mut label, point.pie_label_manual_position);
                        super::charts::write_pie_point_text(
                            &mut label,
                            point.pie_label_text.as_deref(),
                            point.pie_label_reference.as_deref(),
                        );
                        if let Some(format) = &point.pie_label_number_format {
                            format.append_xml(&mut label);
                        }
                        if let Some(frame) = point.pie_label_frame {
                            frame.append_xml(&mut label);
                        }
                        append_pie_label_text_style(&mut label, point.pie_label_style.as_ref());
                        append_pie_label_position(&mut label, point.pie_label_position, style.kind);
                        if let Some(show) = point.pie_label_show_key {
                            label.push(
                                root.new_child("showLegendKey")
                                    .with("val", if show { "1" } else { "0" }),
                            );
                        }
                        if let Some(flags) = point.pie_label_flags {
                            append_pie_label_options(&mut label, flags, style.kind);
                        }
                        if let Some(separator) = &point.pie_label_separator {
                            label.push(root.value_child("separator", separator));
                        }
                        labels.push(label);
                    }
                }
                if let Some(format) = &series.pie_label_number_format {
                    format.append_xml(&mut labels);
                }
                if let Some(frame) = series.pie_label_frame {
                    frame.append_xml(&mut labels);
                }
                append_pie_label_text_style(&mut labels, series.pie_label_style.as_ref());
                append_pie_label_position(&mut labels, series.pie_label_position, style.kind);
                if let Some(show) = series.pie_label_show_key {
                    labels.push(
                        root.new_child("showLegendKey")
                            .with("val", if show { "1" } else { "0" }),
                    );
                }
                if let Some(flags) = series.pie_label_flags {
                    append_pie_label_options(&mut labels, flags, style.kind);
                }
                if let Some(separator) = &series.pie_label_separator {
                    labels.push(root.value_child("separator", separator));
                }
                if self.pie_leader_lines {
                    labels.push(root.new_child("showLeaderLines").with("val", "1"));
                }
                if let Some(style) = self.pie_leader_line_style {
                    let mut leaders = root.new_child("leaderLines");
                    if let Some(paint) = style.properties(&leaders) {
                        leaders.push(paint);
                    }
                    labels.push(leaders);
                }
                if labels.elements().next().is_some() {
                    ser.push(labels);
                }
            }
            for (part, cache_index, formula_index, numeric) in [
                (
                    if numeric_x { "xVal" } else { "cat" },
                    1,
                    2,
                    numeric_x || axes.date_axis.is_some(),
                ),
                (if numeric_x { "yVal" } else { "val" }, 0, 1, true),
                ("bubbleSize", 2, 3, true),
            ] {
                if part == "bubbleSize" && style.kind != "bubbleChart" {
                    continue;
                }
                if part == "cat"
                    && !numeric
                    && series.automatic_categories
                    && series.points[cache_index].is_empty()
                {
                    continue;
                }
                let mut container = root.new_child(part);
                let formula = series.formulas[formula_index].as_deref();
                let mut reference = root.new_child(match (numeric, formula.is_some()) {
                    (true, true) => "numRef",
                    (false, true) => "strRef",
                    (true, false) => "numLit",
                    _ => "strLit",
                });
                if let Some(formula) = formula {
                    reference.push(root.value_child("f", formula));
                }
                let mut cache = root.new_child(if numeric { "numCache" } else { "strCache" });
                if numeric {
                    let code = if part == "cat" {
                        axes.axis_formats[0].as_deref().unwrap_or("yyyy-mm-dd")
                    } else {
                        "General"
                    };
                    cache.push(root.value_child("formatCode", code));
                }
                cache.push(
                    root.new_child("ptCount")
                        .with("val", &series.counts[cache_index].to_string()),
                );
                for (&index, value) in &series.points[cache_index] {
                    let mut point = root.new_child("pt").with("idx", &index.to_string());
                    let value = if numeric {
                        value.clone()
                    } else {
                        super::xlsx::encode_xstring(value)
                    };
                    point.push(root.value_child("v", &value));
                    cache.push(point);
                }
                if cache_index == 1
                    && series.automatic_categories
                    && series.points[cache_index].is_empty()
                {
                    for index in 0..u32::from(series.counts[cache_index]) {
                        let mut point = root.new_child("pt").with("idx", &index.to_string());
                        point.push(root.value_child("v", &(index + 1).to_string()));
                        cache.push(point);
                    }
                }
                if formula.is_none() {
                    reference.children = cache.children;
                } else {
                    reference.push(cache);
                }
                container.push(reference);
                ser.push(container);
            }
            if let Some(smooth) = series.smooth
                && matches!(style.kind, "lineChart" | "scatterChart")
            {
                ser.push(
                    root.new_child("smooth")
                        .with("val", if smooth { "1" } else { "0" }),
                );
            }
            if let Some(marker) = &series.marker
                && (matches!(style.kind, "lineChart" | "scatterChart")
                    || style.kind == "radarChart" && !self.radar_filled)
            {
                super::charts::write_marker(&mut ser, marker);
            }
            if style.kind == "barChart"
                && let Some([r, g, b]) = series.negative_fill
            {
                super::charts::update_negative_bar_fill(&mut ser, Some([r, g, b, 255]));
            }
            group.push(ser);
        }
        if style.kind == "barChart" {
            group.push(
                root.new_child("gapWidth")
                    .with("val", &style.bar_layout.gap_width.to_string()),
            );
            if let Some(overlap) = style.bar_layout.overlap {
                group.push(root.new_child("overlap").with("val", &overlap.to_string()));
            }
        }
        if let Some((scale, by_area, show_negative)) = self.bubble_options {
            group.push(
                root.new_child("bubbleScale")
                    .with("val", &scale.to_string()),
            );
            group.push(
                root.new_child("showNegBubbles")
                    .with("val", if show_negative { "1" } else { "0" }),
            );
            group.push(
                root.new_child("sizeRepresents")
                    .with("val", if by_area { "area" } else { "w" }),
            );
        }
        let axes = !matches!(style.kind, "pieChart" | "doughnutChart");
        if style.kind == "pieChart" || style.kind == "doughnutChart" {
            group.push(
                root.new_child("firstSliceAng")
                    .with("val", &self.angle.to_string()),
            );
            if style.kind == "doughnutChart" {
                group.push(
                    root.new_child("holeSize")
                        .with("val", &self.hole.to_string()),
                );
            }
        }
        if axes {
            for id in [1 + axis_parent * 2, 2 + axis_parent * 2] {
                group.push(root.new_child("axId").with("val", &id.to_string()));
            }
        }
        Ok(group)
    }

    fn append_axes(
        &self,
        root: &Element,
        plot: &mut Element,
        system: DateSystem,
        numeric_x: bool,
        secondary: bool,
    ) -> Result<()> {
        let positions = if secondary {
            ["t", "r"]
        } else if self.transpose {
            ["l", "b"]
        } else {
            ["b", "l"]
        };
        for (id, numeric, position, other) in
            [(1, numeric_x, positions[0], 2), (2, true, positions[1], 1)]
        {
            let date = self.date_axis.as_ref().filter(|_| !numeric);
            let mut axis = root.new_child(if numeric {
                "valAx"
            } else if date.is_some() {
                "dateAx"
            } else {
                "catAx"
            });
            let offset = 2 * usize::from(secondary);
            axis.push(
                root.new_child("axId")
                    .with("val", &(id + offset).to_string()),
            );
            let mut scaling = root.new_child("scaling");
            let settings = self.value_axes[id - 1].unwrap_or_default();
            if let Some(base) = settings.log_base.filter(|_| numeric) {
                scaling.push(root.new_child("logBase").with("val", &base.to_string()));
            }
            scaling.push(root.new_child("orientation").with(
                "val",
                if (numeric && settings.reversed) || (!numeric && self.category_reversed) {
                    "maxMin"
                } else {
                    "minMax"
                },
            ));
            let date_serial = |date: &BinaryDateAxis, offset: u16| {
                BinaryDateAxis::serial(date.bound_unit(), offset, system)
                    .ok_or("XLS グラフの日付軸が有効な日付の範囲外です")
            };
            let [min, max] = if let Some(date) = date {
                let [min, max] = date.bounds;
                [
                    min.map(|offset| date_serial(date, offset)).transpose()?,
                    max.map(|offset| date_serial(date, offset)).transpose()?,
                ]
            } else {
                [settings.values[0], settings.values[1]]
            };
            for (name, value) in [("max", max), ("min", min)] {
                if let Some(value) = value {
                    scaling.push(root.new_child(name).with("val", &value.to_string()));
                }
            }
            axis.push(scaling);
            axis.push(root.new_child("axPos").with("val", position));
            let [axis_line, major_gridline, minor_gridline] = self.axis_lines[id - 1];
            for (name, gridline) in ["majorGridlines", "minorGridlines"]
                .into_iter()
                .zip([major_gridline, minor_gridline])
            {
                let Some(gridline) = gridline else { continue };
                let mut element = root.new_child(name);
                if let Some(properties) = gridline.properties(&element) {
                    element.push(properties);
                }
                axis.push(element);
            }
            let text = &self.axis_titles[id - 1];
            let reference = self.axis_title_references[id - 1].as_deref();
            if !text.is_empty() || reference.is_some() {
                let mut title = if let Some(formula) = reference {
                    let mut title = root.new_child("title");
                    super::charts::replace_linked_title(&mut title, formula, text);
                    title
                } else {
                    literal_chart_title(text)?
                };
                append_title_layout(&mut title, self.axis_title_positions[id - 1]);
                if let Some(style) = &self.axis_title_styles[id - 1] {
                    let mut properties = root.new_child("txPr");
                    super::charts::write_chart_text_properties(
                        &mut properties,
                        &style.style(),
                        LegendTextEdits::all(),
                    );
                    title.push(properties);
                }
                append_axis_title_offset(&mut title, self.axis_title_offsets[id - 1]);
                axis.push(title);
            }
            let radar = !numeric && self.kind == "radarChart";
            if let Some(code) = &self.axis_formats[id - 1] {
                axis.push(
                    root.new_child("numFmt")
                        .with("formatCode", &super::xlsx::encode_xstring_attribute(code))
                        .with("sourceLinked", "0"),
                );
            } else if numeric || date.is_some() {
                // BIFF omits IFmtRecord when the axis uses the source format.
                axis.push(
                    root.new_child("numFmt")
                        .with("formatCode", "General")
                        .with("sourceLinked", "1"),
                );
            }
            if let Some([major, minor, label]) = self.axis_ticks[id - 1] {
                for (name, code) in [("majorTickMark", major), ("minorTickMark", minor)] {
                    if let Some(value) = TICK_MARKS.get(usize::from(code)) {
                        axis.push(root.new_child(name).with("val", value));
                    }
                }
                let label = if radar && self.radar_hide_labels {
                    0
                } else if radar && matches!(label, 1 | 2) {
                    3
                } else {
                    label
                };
                if let Some(value) = TICK_LABELS.get(usize::from(label)) {
                    axis.push(root.new_child("tickLblPos").with("val", value));
                }
            } else if radar && self.radar_hide_labels {
                axis.push(root.new_child("tickLblPos").with("val", "none"));
            }
            if let Some(properties) = axis_line.and_then(|line| line.properties(&axis)) {
                axis.push(properties);
            }
            let font = self.axis_label_fonts[id - 1].as_ref();
            let color = self.axis_label_colors[id - 1];
            let rotation = self.axis_label_rotations[id - 1];
            if font.is_some() || color.is_some() || rotation.is_some() {
                let mut style = font.cloned().unwrap_or_default();
                if let Some(color) = color {
                    style.color = color;
                }
                let mut properties = root.new_child("txPr");
                super::charts::write_chart_text_properties(
                    &mut properties,
                    &style,
                    LegendTextEdits {
                        color: color.is_some(),
                        ..if font.is_some() {
                            LegendTextEdits::all()
                        } else {
                            LegendTextEdits::default()
                        }
                    },
                );
                if let Some(degrees) = rotation {
                    super::charts::write_axis_label_rotation(
                        &mut properties,
                        i32::from(degrees) * 60_000,
                    );
                }
                axis.push(properties);
            }
            axis.push(
                root.new_child("crossAx")
                    .with("val", &(other + offset).to_string()),
            );
            if let Some(date) = date {
                if matches!(self.category_crossing, Some(CategoryCrossing::Last)) {
                    axis.push(root.new_child("crosses").with("val", "max"));
                } else if let Some(crossing) = date.crossing {
                    let crossing = date_serial(date, crossing)?;
                    axis.push(
                        root.new_child("crossesAt")
                            .with("val", &crossing.to_string()),
                    );
                }
            } else if !numeric && let Some(crossing) = self.category_crossing {
                match crossing {
                    CategoryCrossing::Index(index) => {
                        axis.push(root.new_child("crossesAt").with("val", &index.to_string()));
                    }
                    CategoryCrossing::Last => {
                        axis.push(root.new_child("crosses").with("val", "max"));
                    }
                }
            } else if let Some(value) = settings.values[4].filter(|_| !settings.max_cross) {
                axis.push(root.new_child("crossesAt").with("val", &value.to_string()));
            } else {
                axis.push(root.new_child("crosses").with(
                    "val",
                    if settings.max_cross {
                        "max"
                    } else {
                        "autoZero"
                    },
                ));
            }
            if !numeric_x
                && numeric
                && let Some(between) = self.category_between
            {
                axis.push(
                    root.new_child("crossBetween")
                        .with("val", if between { "between" } else { "midCat" }),
                );
            }
            for (name, value) in [
                ("majorUnit", settings.values[2]),
                ("minorUnit", settings.values[3]),
            ] {
                if let Some(value) = value {
                    axis.push(root.new_child(name).with("val", &value.to_string()));
                }
            }
            if let Some(date) = date {
                axis.push(
                    root.new_child("auto")
                        .with("val", if date.auto_type { "1" } else { "0" }),
                );
                if let Some(base) = date.base {
                    axis.push(root.new_child("baseTimeUnit").with("val", base));
                }
                for ((amount, unit), setting) in [
                    ("majorUnit", "majorTimeUnit"),
                    ("minorUnit", "minorTimeUnit"),
                ]
                .into_iter()
                .zip(date.intervals)
                {
                    if let Some((count, time)) = setting {
                        axis.push(root.new_child(amount).with("val", &count.to_string()));
                        axis.push(root.new_child(unit).with("val", time));
                    }
                }
                if let Some(unit) = date.stored_auto_base {
                    let namespace = BinaryDateAxis::AUTO_BASE_EXTENSION;
                    let mut extensions = axis.new_child("extLst");
                    let mut extension = extensions.new_child("ext").with("uri", namespace);
                    extension.push(
                        Element::new("wxele:unit")
                            .with("xmlns:wxele", namespace)
                            .with("val", unit),
                    );
                    extensions.push(extension);
                    axis.push(extensions);
                }
            } else if !numeric && self.category_auto_date {
                axis.push(root.new_child("auto").with("val", "1"));
            } else if !numeric {
                for (name, interval) in ["tickLblSkip", "tickMarkSkip"]
                    .into_iter()
                    .zip(self.category_intervals)
                {
                    if interval > 1 {
                        axis.push(root.new_child(name).with("val", &interval.to_string()));
                    }
                }
            }
            plot.push(axis);
        }
        Ok(())
    }

    fn xml(&self, chart_size: Option<[f32; 2]>, system: DateSystem) -> Result<Element> {
        let root = super::xml::parse(format!("<c:chartSpace xmlns:c=\"{C}\"/>").as_bytes())?;
        let mut chart = root.new_child("chart");
        if let Some(formula) = &self.title_reference {
            let mut title = root.new_child("title");
            super::charts::replace_linked_title(&mut title, formula, &self.title);
            chart.push(title);
        } else if !self.title.is_empty() {
            chart.push(literal_chart_title(&self.title)?);
        }
        if let Some(title) = chart.child_mut("title") {
            append_title_layout(title, self.title_position);
        }
        if let Some(title) = chart.child_mut("title")
            && let Some(style) = &self.title_style
        {
            let mut properties = root.new_child("txPr");
            super::charts::write_chart_text_properties(
                &mut properties,
                &style.style(),
                LegendTextEdits::all(),
            );
            title.push(properties);
        }
        let mut plot = root.new_child("plotArea");
        plot.push(root.new_child("layout"));
        if self.groups.is_empty() {
            let series: Vec<_> = self.series.iter().enumerate().collect();
            plot.push(self.group_xml(&root, &self.group_style(), &series, 0)?);
        } else {
            let mut order: Vec<_> = self.groups.iter().enumerate().collect();
            order.sort_by_key(|(_, group)| group.order);
            for (index, group) in order {
                let series: Vec<_> = self
                    .series
                    .iter()
                    .enumerate()
                    .filter(|(_, series)| series.group == Some(index as u16))
                    .collect();
                plot.push(self.group_xml(&root, &group.style, &series, group.axis_parent)?);
            }
        }
        let axes = !matches!(self.kind, "pieChart" | "doughnutChart");
        let numeric_x = matches!(self.kind, "scatterChart" | "bubbleChart");
        if axes {
            self.append_axes(&root, &mut plot, system, numeric_x, false)?;
            if let Some(secondary) = &self.secondary_axes {
                secondary.append_axes(&root, &mut plot, system, false, true)?;
            }
        }
        chart.push(plot);
        if self.legend {
            let mut legend = root.new_child("legend");
            legend.push(root.new_child("legendPos").with(
                "val",
                self.legend_side.unwrap_or(LegendPosition::Right).xml(),
            ));
            let [x, y] = [0, 1].map(|axis| {
                self.legend_position_fractions[axis].or_else(|| {
                    self.legend_origin[axis].map(|value| (true, f64::from(value) / 4000.))
                })
            });
            {
                let mut layout = root.new_child("layout");
                let mut manual = root.new_child("manualLayout");
                for (axis, mode, position) in [("x", "xMode", x), ("y", "yMode", y)] {
                    let Some((edge, position)) = position else {
                        continue;
                    };
                    manual.push(
                        root.new_child(mode)
                            .with("val", if edge { "edge" } else { "factor" }),
                    );
                    manual.push(root.new_child(axis).with("val", &position.to_string()));
                }
                let fractions = if self.legend_size_factors != [None; 2] {
                    self.legend_size_factors
                } else if let Some((points, dimensions)) = self.legend_size_points.zip(chart_size)
                    && dimensions
                        .into_iter()
                        .all(|extent| extent.is_finite() && extent > 0.)
                {
                    [0, 1].map(|axis| {
                        Some((f64::from(points[axis]) / f64::from(dimensions[axis])).min(1.))
                    })
                } else {
                    [None; 2]
                };
                for ((axis, mode), fraction) in
                    [("w", "wMode"), ("h", "hMode")].into_iter().zip(fractions)
                {
                    if let Some(fraction) = fraction {
                        manual.push(root.new_child(mode).with("val", "factor"));
                        manual.push(root.new_child(axis).with("val", &fraction.to_string()));
                    }
                }
                if manual.elements().next().is_some() {
                    layout.push(manual);
                    legend.push(layout);
                }
            }
            if self.legend_fill.is_some()
                || self.legend_no_fill
                || self.legend_line.is_some()
                || self.legend_no_line
            {
                let mut paint = root.new_child("spPr");
                paint.set(
                    "xmlns:a",
                    "http://schemas.openxmlformats.org/drawingml/2006/main",
                );
                let fill = |[r, g, b]: [u8; 3]| {
                    let mut fill = Element::new("a:solidFill");
                    fill.push(
                        Element::new("a:srgbClr").with("val", &format!("{r:02X}{g:02X}{b:02X}")),
                    );
                    fill
                };
                if let Some(color) = self.legend_fill {
                    paint.push(fill(color));
                } else if self.legend_no_fill {
                    paint.push(Element::new("a:noFill"));
                }
                if let Some(line) = self.legend_line {
                    paint.push(line.xml());
                } else if self.legend_no_line {
                    let mut outline = Element::new("a:ln");
                    outline.push(Element::new("a:noFill"));
                    paint.push(outline);
                }
                legend.push(paint);
            }
            if let Some(style) = &self.legend_text {
                let mut properties = root.new_child("txPr");
                super::charts::write_chart_text_properties(
                    &mut properties,
                    style,
                    LegendTextEdits::all(),
                );
                legend.push(properties);
            }
            chart.push(legend);
        }
        chart.push(root.new_child("plotVisOnly").with(
            "val",
            if self.visible_only.unwrap_or(true) {
                "1"
            } else {
                "0"
            },
        ));
        chart.push(root.new_child("dispBlanksAs").with(
            "val",
            match self.blank_mode {
                ChartBlankMode::Gap => "gap",
                ChartBlankMode::Zero => "zero",
                ChartBlankMode::Span => "span",
            },
        ));
        let mut root = root;
        root.push(chart);
        Ok(root)
    }
}

fn grouping(flags: u16) -> &'static str {
    if flags & 2 != 0 {
        "percentStacked"
    } else if flags & 1 != 0 {
        "stacked"
    } else {
        "standard"
    }
}

fn chart_record_dimensions(records: &Records<'_>) -> Option<[f32; 2]> {
    let (_, data) = records.iter().find(|(id, _)| *id == 0x1002)?;
    let width = i32::from_le_bytes(data.get(8..12)?.try_into().ok()?);
    let height = i32::from_le_bytes(data.get(12..16)?.try_into().ok()?);
    (width > 0 && height > 0).then_some([width as f32 / 65536., height as f32 / 65536.])
}

pub(super) fn read(
    workbook: &[u8],
    sheets: &mut [Sheet],
    system: DateSystem,
) -> Result<Vec<String>> {
    let mut initial = 0;
    let (id, bof) = next(workbook, &mut initial)?;
    if id != 0x0809 || word(bof, 0)? != 0x0600 {
        return Ok(Vec::new());
    }
    let mut pos = 0;
    let mut offsets = Vec::new();
    let mut fonts = super::xls_fonts::Fonts::default();
    loop {
        let (id, data) = next(workbook, &mut pos)?;
        if id == 0x000a {
            break;
        }
        if matches!(id, 0x0031 | 0x0092 | 0x041e) {
            fonts.global(id, data)?;
        }
        if id == 0x0085 {
            let offset = u32::from_le_bytes(
                data.get(..4)
                    .ok_or("XLS シート位置がありません")?
                    .try_into()
                    .unwrap(),
            ) as usize;
            let kind = *data.get(5).ok_or("XLS シート種別がありません")?;
            let count = usize::from(*data.get(6).ok_or("XLS シート名がありません")?);
            offsets.push((offset, kind, unicode(&data[7..], count)?));
        }
    }
    let references = ChartReferences::read(workbook)?;
    let mut warnings = Vec::new();
    for (offset, kind, name) in offsets {
        if !matches!(kind, 0 | 2) {
            continue;
        }
        let Some(index) = sheets.iter().position(|s| s.name == name) else {
            continue;
        };
        let mut pos = offset;
        let (id, data) = next(workbook, &mut pos)?;
        if id != 0x0809 || word(data, 2)? != if kind == 2 { 0x0020 } else { 0x0010 } {
            continue;
        }
        let mut drawing = Vec::new();
        let mut follows_drawing = false;
        let mut objects = BTreeMap::new();
        let mut pending = None;
        let mut charts = Vec::new();
        let mut chart_sheet_size = None;
        if kind == 2 {
            sheets[index].cells.clear();
            sheets[index].chart_sheet_print = Some(sheets[index].print.clone());
            let records = chart_records(workbook, &mut pos)?;
            chart_sheet_size = chart_record_dimensions(&records);
            match BinaryChart::parse(&records, &references, &name, &fonts) {
                Ok(chart) => charts.push((
                    0,
                    false,
                    chart,
                    XlsChartPrintSize::Proportional,
                    None,
                    super::xls_print::EmbeddedChartPageSetup::default(),
                )),
                Err(error) => {
                    sheets[index].unsupported_xls_charts = true;
                    warnings.push(format!("{name}: {error}。XLS への再保存は停止します。"));
                }
            }
        }
        if kind == 0 {
            loop {
                let (id, data) = next(workbook, &mut pos)?;
                let follows = std::mem::replace(&mut follows_drawing, false);
                match id {
                    0x000a => break,
                    0x00ec | 0x003c if id == 0x00ec || follows => {
                        drawing.extend(data);
                        follows_drawing = true;
                    }
                    0x005d => {
                        pending = None;
                        if data.starts_with(&[0x15, 0, 0x12, 0]) && word(data, 4)? == 5 {
                            let object = word(data, 6)?;
                            pending = Some((object, word(data, 8)? & 0x10 == 0));
                            if follows {
                                objects.insert(drawing.len(), object);
                            }
                        }
                    }
                    0x0809 => {
                        let chart = word(data, 2)? == 0x0020;
                        let records = chart_records(workbook, &mut pos)?;
                        if !chart {
                            continue;
                        }
                        let result = BinaryChart::parse(&records, &references, &name, &fonts);
                        match (pending.take(), result) {
                            (Some((object, skip_print)), Ok(chart)) => {
                                // The workbook setting precedes Units. Later records can
                                // describe print preferences for individual custom views.
                                let print_size = records
                                    .iter()
                                    .take_while(|(id, _)| *id != 0x1001)
                                    .find(|(id, _)| *id == 0x0033)
                                    .map(|(_, data)| word(data, 0))
                                    .transpose()?
                                    .map_or(XlsChartPrintSize::Proportional, |mode| match mode {
                                        1 => XlsChartPrintSize::FillPage,
                                        3 => XlsChartPrintSize::Actual,
                                        _ => XlsChartPrintSize::Proportional,
                                    });
                                let dimensions = chart_record_dimensions(&records);
                                let page = super::xls_print::embedded_chart_page_setup(
                                    &records,
                                    &sheets[index],
                                    &mut warnings,
                                )?;
                                charts.push((
                                    object, skip_print, chart, print_size, dimensions, page,
                                ));
                            }
                            (_, error) => {
                                sheets[index].unsupported_xls_charts = true;
                                warnings.push(format!(
                                    "{name}: {}。XLS への再保存は停止します。",
                                    error.err().unwrap_or_else(|| {
                                        "XLS グラフの図形情報がありません".into()
                                    })
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut anchors = super::xls_notes::drawing_anchors(&drawing, &objects, &sheets[index]);
        if kind == 2 {
            let (width, height) = sheets[index].print.size();
            let margins = sheets[index].print.page_margins();
            let [width, height] = chart_sheet_size.unwrap_or([
                (width - margins.left - margins.right).max(1.),
                (height - margins.top - margins.bottom).max(1.),
            ]);
            anchors.insert(
                0,
                DrawingAnchor::Absolute {
                    x: 0.,
                    y: 0.,
                    width,
                    height,
                },
            );
        }
        for (object, skip_print, mut chart, print_size, dimensions, page) in charts {
            let super::xls_print::EmbeddedChartPageSetup {
                centering,
                setup,
                margins,
                headers,
                own_feed,
                pictures,
            } = page;
            let Some(anchor) = anchors.get(&object) else {
                sheets[index].unsupported_xls_charts = true;
                warnings.push(format!(
                    "{name}: XLS グラフの配置を解釈できません。XLS への再保存は停止します。"
                ));
                continue;
            };
            let chart_size = anchor.bounds(&sheets[index]).map(|[_, _, w, h]| [w, h]);
            if let Some(layout) = chart.legend_layout.validated(chart_size, kind == 2) {
                chart.legend_side = Some(layout.side);
                chart.legend_position_fractions = layout.position_fractions;
                chart.legend_size_factors = layout.size_factors;
            }
            chart.resolve_automatic_date_axis(&sheets[index], sheets, system);
            let mut xml = match chart.xml(chart_size, system) {
                Ok(xml) => xml,
                Err(error) => {
                    sheets[index].unsupported_xls_charts = true;
                    warnings.push(format!("{name}: {error}。XLS への再保存は停止します。"));
                    continue;
                }
            };
            if print_size != XlsChartPrintSize::Proportional
                || dimensions.is_some()
                || setup.is_some()
                || centering.is_some()
                || margins.is_some()
                || headers.is_some()
                || !pictures.is_empty()
            {
                super::charts::ensure_chart_print_settings(&mut xml);
                let print_settings = xml.child_ns_mut("printSettings", C).unwrap();
                if let Some(headers) =
                    headers.or_else(|| (!pictures.is_empty()).then(PrintSettings::default))
                {
                    let mut element = super::xlsx::header_footer_element(print_settings, &headers);
                    element.remove_attribute("scaleWithDoc");
                    print_settings.push(element);
                }
                if let Some(margins) = margins {
                    let mut element = print_settings.new_child("pageMargins");
                    for (name, points) in [
                        ("l", margins.left),
                        ("r", margins.right),
                        ("t", margins.top),
                        ("b", margins.bottom),
                        ("header", margins.header),
                        ("footer", margins.footer),
                    ] {
                        super::xlsx::set_margin_points(&mut element, name, points)?;
                    }
                    print_settings.push(element);
                }
                if let Some(settings) = setup {
                    let mut element = print_settings.new_child("pageSetup");
                    super::charts::write_chart_page_setup(
                        &mut element,
                        &settings,
                        settings.automatic_paper,
                    )?;
                    print_settings.push(element);
                    if own_feed {
                        super::charts::write_imported_chart_print_feed(&mut xml, &settings);
                    }
                }
                if let Some(dimensions) = dimensions {
                    super::xlsx::write_chart_actual_print_dimensions(
                        &mut xml, C, print_size, dimensions,
                    );
                } else {
                    super::xlsx::write_chart_print_size(&mut xml, C, print_size);
                }
                super::xlsx::write_chart_print_centering(&mut xml, C, centering);
            }
            refresh_internal_chart_caches(&mut xml, &sheets[index], sheets);
            if let Some(mut imported) = read_internal_chart(
                &xml,
                &sheets[index],
                (
                    Some(anchor.clone()),
                    sheets[index].charts.len() as u32,
                    skip_print,
                ),
            )? {
                imported.xls_header_pictures = pictures;
                sheets[index].charts.push(imported);
            } else {
                sheets[index].unsupported_xls_charts = true;
            }
        }
        if !sheets[index].charts.is_empty() {
            warnings.push(format!("{name}: 旧 XLS の2Dグラフの系列・セル参照・配置を読み込みました。高度な書式・効果は未対応です。旧 XLS への書き戻しは対応する基本設定に限られます。"));
        }
    }
    Ok(warnings)
}

#[cfg(test)]
mod tests;
