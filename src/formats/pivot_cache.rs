pub(crate) mod save_filter;
use super::{Element, Package, charts::relpath, resolve_part};
use crate::Result;
use crate::model::{
    Cell, Content, DifferentialBorder, DifferentialStyle, Document, PrintArea, Sheet, address,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
mod create;
mod refresh;

fn cache_text(value: &str) -> Cow<'_, str> {
    if value.contains("_x") {
        Cow::Owned(crate::header_footer::decode_xml_text(value))
    } else {
        Cow::Borrowed(value)
    }
}

fn encode_cache_text(value: &str) -> String {
    super::xlsx::encode_xstring_attribute(value)
}
pub(crate) use create::{PageSelection, create_pivot};
pub(crate) use refresh::{
    Aggregate, DisplayMode, ValueNumberFormat, detail_sheet, prepare_aggregate_change,
    prepare_display_change, prepare_number_format_change, prepare_number_format_code_change,
    prepare_page_filter_change, prepare_page_filter_choices, prepare_refresh, prepare_refresh_all,
    prepare_refresh_resized, prepare_refresh_scheduled,
};

struct PivotStyleFormat {
    style: DifferentialStyle,
    horizontal: Option<DifferentialBorder>,
    vertical: Option<DifferentialBorder>,
    outline: bool,
}

impl PivotStyleFormat {
    fn read(node: &Element, colors: &super::colors::WorkbookColors) -> Self {
        let border = node.child("border");
        let edge = |name| {
            border
                .and_then(|border| border.child(name))
                .map(|edge| super::conditional::read_border_edge(edge, colors))
        };
        Self {
            style: super::conditional::read_format(node, colors),
            horizontal: edge("horizontal"),
            vertical: edge("vertical"),
            outline: !matches!(
                border.and_then(|border| border.attr("outline")),
                Some("0" | "false")
            ),
        }
    }

    fn merge_region(
        &self,
        target: &mut DifferentialStyle,
        area: PrintArea,
        row: u32,
        col: u32,
        priority: u32,
    ) {
        let (top, left, bottom, right) = area;
        let mut style = self.style.clone();
        for (edge, interior, inside) in [
            (&mut style.borders.top, row > top, &self.horizontal),
            (&mut style.borders.bottom, row < bottom, &self.horizontal),
            (&mut style.borders.left, col > left, &self.vertical),
            (&mut style.borders.right, col < right, &self.vertical),
        ] {
            if interior {
                if let Some(border) = inside {
                    edge.clone_from(border);
                } else if self.outline {
                    *edge = DifferentialBorder::default();
                }
            }
        }
        crate::conditional::merge_first(target, &style, priority);
    }
}

struct PivotStripe<'a> {
    widths: [u32; 2],
    formats: [Option<&'a PivotStyleFormat>; 2],
}

impl<'a> PivotStripe<'a> {
    fn read(elements: &BTreeMap<&str, (&'a PivotStyleFormat, u32)>, keys: [&str; 2]) -> Self {
        let bands = keys.map(|key| elements.get(key).copied());
        Self {
            widths: bands.map(|band| band.map_or(1, |(_, width)| width)),
            formats: bands.map(|band| band.map(|(format, _)| format)),
        }
    }

    fn band(
        &self,
        position: u32,
        start: u32,
        end: u32,
    ) -> Option<(&'a PivotStyleFormat, u32, u32)> {
        let offset = u64::from(position.checked_sub(start)?);
        if position > end {
            return None;
        }
        let period = u64::from(self.widths[0]) + u64::from(self.widths[1]);
        let within = offset % period;
        let second = within >= u64::from(self.widths[0]);
        let index = usize::from(second);
        let band_start = position - (within - u64::from(self.widths[0]) * u64::from(second)) as u32;
        let band_end = band_start.saturating_add(self.widths[index] - 1).min(end);
        Some((self.formats[index]?, band_start, band_end))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PivotGroupStyle {
    Subtotal(usize),
    Heading(usize),
}

impl PivotGroupStyle {
    fn key(self, row: bool) -> &'static str {
        match (self, row) {
            (Self::Subtotal(level), true) => {
                ["firstSubtotalRow", "secondSubtotalRow", "thirdSubtotalRow"][level]
            }
            (Self::Subtotal(level), false) => [
                "firstSubtotalColumn",
                "secondSubtotalColumn",
                "thirdSubtotalColumn",
            ][level],
            (Self::Heading(level), true) => [
                "firstRowSubheading",
                "secondRowSubheading",
                "thirdRowSubheading",
            ][level],
            (Self::Heading(level), false) => [
                "firstColumnSubheading",
                "secondColumnSubheading",
                "thirdColumnSubheading",
            ][level],
        }
    }
}

fn group_styles(
    pivot: &Element,
    fields: &str,
    items: &str,
    start: u32,
    end: u32,
) -> Option<BTreeMap<u32, PivotGroupStyle>> {
    let axes = pivot
        .child(fields)?
        .elements()
        .map(|field| {
            field
                .attr("x")?
                .trim()
                .parse::<i32>()
                .ok()
                .filter(|&index| index >= 0 || index == -2)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut categories = 0;
    let levels: Vec<_> = axes
        .iter()
        .map(|&index| {
            (index != -2).then(|| {
                categories += 1;
                categories
            })
        })
        .collect();
    if categories < 2 || axes.len() - categories > 1 {
        return None;
    }
    let items = pivot.child(items)?;
    if items.elements().count() != end.checked_sub(start)? as usize + 1 {
        return None;
    }
    let mut previous = Vec::new();
    let mut result = BTreeMap::new();
    for (position, item) in (start..=end).zip(items.elements()) {
        let kind = item.attr("t").unwrap_or("data");
        let repeated = item.attr("r").unwrap_or("0").trim().parse::<usize>().ok()?;
        if repeated > previous.len() {
            return None;
        }
        previous.truncate(repeated);
        for member in item.elements().filter(|node| node.local() == "x") {
            let value = member.attr("v").unwrap_or("0").trim().parse::<u32>().ok()?;
            // Excel uses this sentinel for a position with no pivot item.
            previous.push(value != 1_048_832);
        }
        if previous.len() > axes.len() {
            return None;
        }
        let Some(depth) = previous
            .iter()
            .zip(&levels)
            .rev()
            .find_map(|(&present, &level)| level.filter(|_| present))
        else {
            continue;
        };
        if depth >= categories {
            continue;
        }
        let level = if depth == 1 { 0 } else { 1 + depth % 2 };
        let style = match kind {
            "data" => PivotGroupStyle::Heading(level),
            kind if is_subtotal_item(kind) => PivotGroupStyle::Subtotal(level),
            _ => continue,
        };
        result.insert(position, style);
    }
    Some(result)
}

fn is_subtotal_item(kind: &str) -> bool {
    matches!(
        kind,
        "default" | "sum" | "countA" | "avg" | "max" | "min" | "product" | "count"
            | "stdDev" | "stdDevP" | "var" | "varP"
    )
}

fn pivot_blank_rows(pivot: &Element, start: u32, end: u32) -> BTreeSet<u32> {
    pivot
        .child("rowItems")
        .filter(|items| {
            end.checked_sub(start)
                .is_some_and(|size| items.elements().count() == size as usize + 1)
        })
        .into_iter()
        .flat_map(Element::elements)
        .zip(start..=end)
        .filter_map(|(item, row)| (item.attr("t") == Some("blank")).then_some(row))
        .collect()
}

fn grand_total_count(pivot: &Element, axis: &str, start: u32, end: u32) -> u32 {
    let Some(items) = pivot.child(axis) else {
        return 0;
    };
    let (count, trailing_totals) = items.elements().fold((0, 0), |(count, totals), item| {
        (
            count + 1,
            if item.attr("t") == Some("grand") {
                totals + 1
            } else {
                0
            },
        )
    });
    if end.checked_sub(start).is_some_and(|size| count == size + 1) {
        trailing_totals
    } else {
        // Some saved layouts omit axis entries. The final position is still
        // identifiable if the last item is explicitly a grand total.
        u32::from(trailing_totals != 0)
    }
}

fn builtin_pivot_styles() -> &'static Element {
    static PRESETS: std::sync::OnceLock<Element> = std::sync::OnceLock::new();
    PRESETS.get_or_init(|| {
        super::xml::parse(include_bytes!("pivot_cache/builtin_styles.xml"))
            .expect("bundled pivot styles must be valid XML")
    })
}

fn custom_pivot_styles(styles: &Element) -> impl Iterator<Item = &Element> {
    styles
        .child("tableStyles")
        .into_iter()
        .flat_map(Element::elements)
        .filter(|node| {
            node.local() == "tableStyle"
                && !matches!(node.attr("pivot").map(str::trim), Some("0" | "false"))
                && node.elements().next().is_some()
        })
}

fn pivot_style_name(xml: &Element) -> Option<&str> {
    xml.child("pivotTableStyleInfo")
        .and_then(|info| info.attr("name"))
        .or_else(|| xml.attr("pivotTableStyle"))
        .filter(|name| !name.is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PivotStyleChoice {
    None,
    Named(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PivotStyleFlag {
    RowHeaders,
    ColumnHeaders,
    RowStripes,
    ColumnStripes,
}

impl PivotStyleFlag {
    fn attribute(self) -> &'static str {
        match self {
            Self::RowHeaders => "showRowHeaders",
            Self::ColumnHeaders => "showColHeaders",
            Self::RowStripes => "showRowStripes",
            Self::ColumnStripes => "showColStripes",
        }
    }
}

#[derive(Clone, Debug)]
pub enum PivotStyleEdit {
    Name(PivotStyleChoice),
    Flag(PivotStyleFlag, bool),
}

pub(crate) fn style_flags(doc: &Document, table: &PivotTableInfo) -> Result<[bool; 4]> {
    let package = doc
        .package
        .as_deref()
        .ok_or("XLSX のピボットテーブルを選択してください")?;
    let xml = cache_xml(package, &doc.pivot_record_edits, &table.part)?;
    Ok([
        PivotStyleFlag::RowHeaders,
        PivotStyleFlag::ColumnHeaders,
        PivotStyleFlag::RowStripes,
        PivotStyleFlag::ColumnStripes,
    ]
    .map(|flag| pivot_style_flag(&xml, flag)))
}

fn pivot_style_flag(xml: &Element, flag: PivotStyleFlag) -> bool {
    matches!(
        xml.child("pivotTableStyleInfo")
            .and_then(|info| info.attr(flag.attribute()))
            .map(str::trim),
        Some("1" | "true")
    )
}

impl std::fmt::Display for PivotStyleChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("書式なし"),
            Self::Named(name) => f.write_str(name),
        }
    }
}

pub(crate) fn style_choices(
    doc: &Document,
    table: &PivotTableInfo,
) -> Result<(Vec<PivotStyleChoice>, PivotStyleChoice)> {
    let package = doc
        .package
        .as_deref()
        .ok_or("XLSX のピボットテーブルを選択してください")?;
    let table = cache_xml(package, &doc.pivot_record_edits, &table.part)?;
    let mut names = BTreeSet::new();
    for preset in builtin_pivot_styles().elements() {
        names.insert(preset.local().to_owned());
    }
    if let Ok(styles) = style_xml(package, &doc.pivot_record_edits) {
        names.extend(
            custom_pivot_styles(&styles)
                .filter_map(|node| node.attr("name"))
                .map(str::to_owned),
        );
    }
    let mut names = names.into_iter().collect::<Vec<_>>();
    names.sort_by(|a, b| {
        let order = |name: &str| {
            ["PivotStyleLight", "PivotStyleMedium", "PivotStyleDark"]
                .into_iter()
                .enumerate()
                .find_map(|(rank, prefix)| {
                    Some((rank, name.strip_prefix(prefix)?.parse::<u32>().ok()?))
                })
                .unwrap_or((3, 0))
        };
        order(a).cmp(&order(b)).then_with(|| a.cmp(b))
    });
    let selected = pivot_style_name(&table).map_or(PivotStyleChoice::None, |name| {
        PivotStyleChoice::Named(name.to_owned())
    });
    let options = std::iter::once(PivotStyleChoice::None)
        .chain(names.into_iter().map(PivotStyleChoice::Named))
        .collect();
    Ok((options, selected))
}

pub(crate) fn edit_style(
    doc: &Document,
    sheet: usize,
    cursor: (u32, u32),
    expected_part: &str,
    edit: PivotStyleEdit,
) -> Result<Option<(String, String)>> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err("XLSX のピボットテーブルを選択してください".into());
    };
    let sheet_part = sheets
        .get(sheet)
        .and_then(|sheet| sheet.source_part.as_deref())
        .ok_or("シートの参照がありません")?;
    let table = table_at(package, sheet_part, &doc.pivot_record_edits, cursor)?;
    if table.part != expected_part {
        return Ok(None);
    }
    let mut xml = cache_xml(package, &doc.pivot_record_edits, &table.part)?;
    let name = match &edit {
        PivotStyleEdit::Name(PivotStyleChoice::None) => None,
        PivotStyleEdit::Name(PivotStyleChoice::Named(name)) => Some(name.as_str()),
        PivotStyleEdit::Flag(flag, enabled) => {
            if pivot_style_flag(&xml, *flag) == *enabled || pivot_style_name(&xml).is_none() {
                return Ok(None);
            }
            pivot_style_name(&xml)
        }
    };
    if matches!(edit, PivotStyleEdit::Name(_)) && name == pivot_style_name(&xml) {
        return Ok(None);
    }
    if let PivotStyleEdit::Name(PivotStyleChoice::Named(name)) = &edit
        && builtin_pivot_styles().child(name).is_none()
        && !style_xml(package, &doc.pivot_record_edits).is_ok_and(|styles| {
            custom_pivot_styles(&styles).any(|style| style.attr("name") == Some(name.as_str()))
        })
    {
        return Err("指定されたピボット書式がありません".into());
    }
    let ns = xml
        .namespace_uri()
        .ok_or("ピボットテーブルの名前空間がありません")?
        .to_owned();
    let name = name.map(str::to_owned);
    if matches!(edit, PivotStyleEdit::Name(_)) {
        xml.remove_attribute("pivotTableStyle");
    }
    if let Some(info) = xml.child_mut("pivotTableStyleInfo") {
        match edit {
            PivotStyleEdit::Name(_) => match name {
                Some(name) => info.set("name", &name),
                None => info.remove_attribute("name"),
            },
            PivotStyleEdit::Flag(flag, enabled) => {
                info.set(flag.attribute(), if enabled { "1" } else { "0" })
            }
        }
    } else {
        let mut info = xml.new_child("pivotTableStyleInfo");
        if matches!(edit, PivotStyleEdit::Name(_)) {
            info.set("showRowHeaders", "1");
            info.set("showColHeaders", "1");
            info.set("showLastColumn", "1");
        }
        if let Some(name) = &name {
            info.set("name", name);
        }
        if let PivotStyleEdit::Flag(flag, enabled) = edit {
            info.set(flag.attribute(), if enabled { "1" } else { "0" });
        }
        let index = xml.children.iter().position(|node| matches!(node,
            super::xml::Node::Element(element) if element.namespace_uri() == Some(&ns)
                && matches!(element.local(), "filters" | "rowHierarchiesUsage" | "colHierarchiesUsage" | "extLst")))
            .unwrap_or(xml.children.len());
        xml.children.insert(index, super::xml::Node::Element(info));
    }
    Ok(Some((
        table.part,
        String::from_utf8(xml.bytes()).expect("XML is UTF-8"),
    )))
}

pub(crate) fn display_styles(
    package: &Package,
    edits: &BTreeMap<String, String>,
    sheets: &[Sheet],
) -> BTreeMap<usize, BTreeMap<String, DifferentialStyle>> {
    let Ok(styles) = style_xml(package, edits) else {
        return BTreeMap::new();
    };
    let colors = super::colors::WorkbookColors::read(package, Some(&styles));
    let read_formats = |formats: Option<&Element>| -> Vec<_> {
        formats
            .into_iter()
            .flat_map(Element::elements)
            .filter(|node| node.local() == "dxf")
            .map(|node| PivotStyleFormat::read(node, &colors))
            .collect()
    };
    let custom_formats = read_formats(styles.child("dxfs"));
    let mut output = BTreeMap::new();
    let mut remaining = 1_000_000u64;
    for (index, sheet) in sheets.iter().enumerate() {
        let Some(part) = sheet.source_part.as_deref() else {
            continue;
        };
        for target in sheet_table_parts(package, part).unwrap_or_default() {
            let Ok(pivot) = cache_xml(package, edits, &target) else {
                continue;
            };
            let info = pivot.child("pivotTableStyleInfo");
            let Some(name) = pivot_style_name(&pivot) else {
                continue;
            };
            let custom = custom_pivot_styles(&styles).find(|node| node.attr("name") == Some(name));
            let preset_formats;
            let (definition, formats) = if let Some(custom) = custom {
                (custom, &custom_formats)
            } else {
                let Some(preset) = builtin_pivot_styles().child(name) else {
                    continue;
                };
                let Some(definition) = preset
                    .child("tableStyles")
                    .and_then(|parent| parent.child("tableStyle"))
                else {
                    continue;
                };
                preset_formats = read_formats(preset.child("dxfs"));
                (definition, &preset_formats)
            };
            let elements: BTreeMap<_, _> = definition
                .elements()
                .filter_map(|node| {
                    let id: usize = node.attr("dxfId")?.trim().parse().ok()?;
                    let width = node
                        .attr("size")
                        .and_then(|size| size.trim().parse().ok())
                        .filter(|&size| size > 0)
                        .unwrap_or(1);
                    Some((node.attr("type")?, (formats.get(id)?, width)))
                })
                .collect();
            if elements.is_empty() {
                continue;
            }
            let Some(location) = pivot.child("location") else {
                continue;
            };
            let Some(reference) = location.attr("ref") else {
                continue;
            };
            let Some((top, left, bottom, right)) = crate::model::range(reference) else {
                continue;
            };
            if top == 0 || left == 0 || bottom > 1_048_576 || right > 16_384 {
                continue;
            }
            let header_rows = location
                .attr("firstDataRow")
                .and_then(|value| value.trim().parse::<u32>().ok())
                .unwrap_or(0);
            let label_columns = location
                .attr("firstDataCol")
                .and_then(|value| value.trim().parse::<u32>().ok())
                .unwrap_or(0);
            let flags = |name| {
                matches!(
                    info.and_then(|info| info.attr(name)).map(str::trim),
                    Some("1" | "true")
                )
            };
            let row_stripes = flags("showRowStripes")
                .then(|| PivotStripe::read(&elements, ["firstRowStripe", "secondRowStripe"]));
            let col_stripes = flags("showColStripes")
                .then(|| PivotStripe::read(&elements, ["firstColumnStripe", "secondColumnStripe"]));
            let area = u64::from(bottom - top + 1) * u64::from(right - left + 1);
            if area > remaining {
                continue;
            }
            remaining -= area;
            let header_end = top + header_rows.min(bottom - top + 1).saturating_sub(1);
            let label_end = left + label_columns.min(right - left + 1).saturating_sub(1);
            let header_region = (top, left, header_end, right);
            let label_region = (top, left, bottom, label_end);
            let data_top = top.saturating_add(header_rows);
            let data_left = left.saturating_add(label_columns);
            let data_bottom = bottom - grand_total_count(&pivot, "rowItems", data_top, bottom);
            let data_right = right - grand_total_count(&pivot, "colItems", data_left, right);
            let show_total_columns = flags("showLastColumn");
            let row_groups =
                group_styles(&pivot, "rowFields", "rowItems", data_top, bottom).unwrap_or_default();
            let col_groups =
                group_styles(&pivot, "colFields", "colItems", data_left, right).unwrap_or_default();
            let blank_rows = pivot_blank_rows(&pivot, data_top, bottom);
            let cells: &mut BTreeMap<String, DifferentialStyle> = output.entry(index).or_default();
            for row in top..=bottom {
                let header = row - top < header_rows;
                let row_band = row_stripes.as_ref().and_then(|stripes| {
                    stripes
                        .band(row, data_top, data_bottom)
                        .map(|(format, start, end)| (format, (start, left, end, right)))
                });
                for col in left..=right {
                    let row_label = flags("showRowHeaders") && col - left < label_columns;
                    let heading = flags("showColHeaders") && header;
                    let mut patch = DifferentialStyle::default();
                    for (rank, (active, key, region)) in [
                        (
                            row > data_bottom,
                            "totalRow",
                            (data_bottom + 1, left, bottom, right),
                        ),
                        (
                            show_total_columns && col > data_right,
                            "lastColumn",
                            (top, data_right + 1, bottom, right),
                        ),
                        (
                            heading && row_label,
                            "firstHeaderCell",
                            (top, left, header_end, label_end),
                        ),
                        (heading, "headerRow", header_region),
                        (row_label, "firstColumn", label_region),
                        (
                            blank_rows.contains(&row),
                            "blankRow",
                            (row, left, row, right),
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if let Some((format, _)) = elements.get(key).filter(|_| active) {
                            format.merge_region(
                                &mut patch,
                                region,
                                row,
                                col,
                                u32::MAX - 8 + rank as u32,
                            );
                        }
                    }
                    for (group, row_axis, region) in [
                        (row_groups.get(&row), true, (row, left, row, right)),
                        (col_groups.get(&col), false, (top, col, bottom, col)),
                    ] {
                        if let Some((format, _)) =
                            group.and_then(|group| elements.get(group.key(row_axis)))
                        {
                            format.merge_region(&mut patch, region, row, col, u32::MAX - 3);
                        }
                    }
                    if (data_top..=data_bottom).contains(&row) {
                        let col_band = col_stripes.as_ref().and_then(|stripes| {
                            stripes
                                .band(col, data_left, data_right)
                                .map(|(format, start, end)| {
                                    (format, (data_top, start, data_bottom, end))
                                })
                        });
                        for (rank, format) in [col_band, row_band].into_iter().enumerate() {
                            if let Some((format, region)) = format {
                                format.merge_region(
                                    &mut patch,
                                    region,
                                    row,
                                    col,
                                    u32::MAX - 2 + rank as u32,
                                );
                            }
                        }
                    }
                    if let Some((format, _)) = elements.get("wholeTable") {
                        format.merge_region(
                            &mut patch,
                            (top, left, bottom, right),
                            row,
                            col,
                            u32::MAX,
                        );
                    }
                    if patch != DifferentialStyle::default() {
                        cells.entry(address(row, col)).or_insert(patch);
                    }
                }
            }
            let page_count = pivot
                .child("pageFields")
                .map_or(0, |fields| fields.elements().count());
            if let Some(layout) = PageFilterLayout::from_table(&pivot, reference, page_count) {
                let styles = ["pageFieldLabels", "pageFieldValues"].map(|kind| {
                    let mut patch = DifferentialStyle::default();
                    if let Some((format, _)) = elements.get(kind) {
                        crate::conditional::merge_first(&mut patch, &format.style, u32::MAX - 1);
                    }
                    patch
                });
                let whole = elements.get("wholeTable");
                let cost = u64::from(layout.count) * 2;
                if cost <= remaining
                    && (whole.is_some()
                        || styles
                            .iter()
                            .any(|style| *style != DifferentialStyle::default()))
                {
                    remaining -= cost;
                    for slot in 0..layout.count {
                        let (row, caption) = layout.label_position(slot);
                        for (col, style) in [caption, caption + 1].into_iter().zip(&styles) {
                            let mut patch = style.clone();
                            if let Some((format, _)) = whole {
                                format.merge_region(
                                    &mut patch,
                                    (row, caption, row, caption + 1),
                                    row,
                                    col,
                                    u32::MAX,
                                );
                            }
                            if patch != DifferentialStyle::default() {
                                cells.entry(address(row, col)).or_insert(patch);
                            }
                        }
                    }
                }
            }
        }
    }
    output
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PivotPageOption {
    pub item: Option<usize>,
    label: String,
}

impl std::fmt::Display for PivotPageOption {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

impl PivotPageOption {
    pub fn marked(mut self, checked: bool) -> Self {
        self.label.insert_str(0, if checked { "✓ " } else { "□ " });
        self
    }
}

fn cache_boolean(item: &Element) -> Option<bool> {
    match item.attr("v")?.trim() {
        "0" | "false" => Some(false),
        "1" | "true" => Some(true),
        _ => None,
    }
}

fn cache_number(item: &Element) -> Option<f64> {
    item.attr("v")?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

pub(crate) struct PivotPageSettings {
    pub part: String,
    pub field: usize,
    pub name: String,
    pub options: Vec<PivotPageOption>,
    pub selected: Option<PivotPageOption>,
    pub selected_items: Vec<usize>,
}

impl PivotPageSettings {
    pub(crate) fn checked_items(&self) -> Vec<usize> {
        if self
            .selected
            .as_ref()
            .is_some_and(|option| option.item.is_none())
        {
            self.options
                .iter()
                .filter_map(|option| option.item)
                .collect()
        } else {
            self.selected_items.clone()
        }
    }
}

fn page_data_item_index(item: &Element) -> Option<usize> {
    if item.local() != "item" || !matches!(item.attr("t"), None | Some("data")) {
        return None;
    }
    item.attr("x")?.trim().parse().ok()
}

pub(crate) fn page_settings(doc: &Document, table: &PivotTableInfo) -> Vec<PivotPageSettings> {
    let read = || -> Option<Vec<PivotPageSettings>> {
        let package = doc.package.as_deref()?;
        let cache = cache_by_id(doc, package, table.cache_id?).ok()?;
        if !cache.refresh_enabled || table.filter_layout.is_none() {
            return None;
        }
        let xml = cache_xml(package, &doc.pivot_record_edits, &table.part).ok()?;
        let definition = cache_xml(package, &doc.pivot_record_edits, &cache.part).ok()?;
        let shared = shared_fields(&definition, (cache.area.3 - cache.area.1 + 1) as usize)?;
        let fields = xml.child("pivotFields")?;
        Some(
            xml.child("pageFields")?
                .elements()
                .zip(&table.filters)
                .filter_map(|(page, name)| {
                    let field = page.attr("fld")?.trim().parse::<usize>().ok()?;
                    let node = fields
                        .elements()
                        .filter(|field| field.local() == "pivotField")
                        .nth(field)?;
                    let items = node.child("items");
                    let multiple = matches!(
                        node.attr("multipleItemSelectionAllowed").map(str::trim),
                        Some("1" | "true")
                    );
                    if items.is_none() && (multiple || page.attr("item").is_some()) {
                        return None;
                    }
                    let shared_items = shared.get(field)?;
                    let indexes = items.map_or_else(
                        || (0..shared_items.len()).collect::<Vec<_>>(),
                        |items| items.elements().filter_map(page_data_item_index).collect(),
                    );
                    let mut options = vec![PivotPageOption {
                        item: None,
                        label: "(すべて)".into(),
                    }];
                    let mut kinds = vec!["選択解除"];
                    for index in indexes {
                        let choice = shared_items.get(index)?;
                        let label = match choice.local() {
                            "m" => "(空白)",
                            "b" => match cache_boolean(choice) {
                                Some(true) => "TRUE",
                                Some(false) => "FALSE",
                                None => continue,
                            },
                            "s" => choice.attr("v")?,
                            "d" => choice.attr("v")?.trim(),
                            "n" if cache_number(choice).is_some() => choice.attr("v")?.trim(),
                            "e" => {
                                let error = choice.attr("v")?;
                                if ironcalc_base::expressions::token::get_error_by_english_name(
                                    error,
                                )
                                .is_none()
                                {
                                    continue;
                                }
                                error
                            }
                            _ => continue,
                        };
                        options.push(PivotPageOption {
                            item: Some(index),
                            label: if choice.local() == "s" {
                                cache_text(label).into_owned()
                            } else {
                                label.into()
                            },
                        });
                        kinds.push(match choice.local() {
                            "m" => "空白",
                            "b" => "論理値",
                            "n" => "数値",
                            "d" => "日付",
                            "e" => "エラー",
                            _ => "文字列",
                        });
                    }
                    let mut label_counts = std::collections::BTreeMap::new();
                    for option in &options {
                        *label_counts.entry(option.label.clone()).or_insert(0_usize) += 1;
                    }
                    let mut reserved_labels = label_counts
                        .keys()
                        .cloned()
                        .collect::<std::collections::BTreeSet<_>>();
                    for (option, kind) in options.iter_mut().zip(kinds) {
                        if label_counts[&option.label] > 1 {
                            let base = format!("{}（{kind}）", option.label);
                            let mut label = base.clone();
                            let mut suffix = 2;
                            while !reserved_labels.insert(label.clone()) {
                                label = format!("{base}（{suffix}）");
                                suffix += 1;
                            }
                            option.label = label;
                        }
                    }
                    let selected_item = page
                        .attr("item")
                        .and_then(|ordinal| ordinal.trim().parse::<usize>().ok())
                        .and_then(|ordinal| items?.elements().nth(ordinal))
                        .and_then(page_data_item_index);
                    let selected = (!multiple)
                        .then(|| {
                            options
                                .iter()
                                .find(|choice| choice.item == selected_item)
                                .cloned()
                        })
                        .flatten();
                    let selected_items = if multiple {
                        items?
                            .elements()
                            .filter(|item| {
                                !matches!(item.attr("h").map(str::trim), Some("1" | "true"))
                            })
                            .filter_map(page_data_item_index)
                            .collect()
                    } else {
                        selected_item.into_iter().collect()
                    };
                    Some(PivotPageSettings {
                        part: table.part.clone(),
                        field,
                        name: name.clone(),
                        options,
                        selected,
                        selected_items,
                    })
                })
                .collect(),
        )
    };
    read().unwrap_or_default()
}

pub(crate) fn value_settings(
    doc: &Document,
    table: &PivotTableInfo,
    metric: usize,
) -> Option<(DisplayMode, Aggregate)> {
    let field = value_field_definition(doc, table, metric)?;
    Some((
        refresh::display_mode(&field)?,
        refresh::aggregate_method(&field)?,
    ))
}

pub(crate) fn value_number_format(
    doc: &Document,
    table: &PivotTableInfo,
    metric: usize,
) -> Option<ValueNumberFormat> {
    let field = value_field_definition(doc, table, metric)?;
    let id = field
        .attr("numFmtId")
        .unwrap_or("0")
        .trim()
        .parse::<u32>()
        .ok()?;
    Some(
        ValueNumberFormat::OPTIONS
            .into_iter()
            .find(|format| format.id() == id)
            .unwrap_or(ValueNumberFormat::Workbook(id)),
    )
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ValueNumberFormatChoice {
    pub format: ValueNumberFormat,
    label: String,
    pub code: String,
}

impl std::fmt::Display for ValueNumberFormatChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub(crate) fn value_number_format_choices(
    doc: &Document,
    current: Option<ValueNumberFormat>,
) -> Vec<ValueNumberFormatChoice> {
    let mut choices: Vec<_> = ValueNumberFormat::OPTIONS
        .into_iter()
        .map(|format| ValueNumberFormatChoice {
            format,
            label: format.to_string(),
            code: crate::number_format::builtin(format.id()).into(),
        })
        .collect();
    let styles = doc
        .package
        .as_deref()
        .and_then(|package| style_xml(package, &doc.pivot_record_edits).ok());
    let mut ids: std::collections::BTreeSet<u32> = ["numFmts", "cellXfs"]
        .into_iter()
        .filter_map(|name| styles.as_ref()?.child(name))
        .flat_map(Element::elements)
        .filter_map(|entry| entry.attr("numFmtId")?.trim().parse().ok())
        .collect();
    ids.extend(current.map(ValueNumberFormat::id));
    for id in ids {
        if !ValueNumberFormat::OPTIONS
            .iter()
            .any(|format| format.id() == id)
        {
            let code = super::xlsx::number_format_code(styles.as_ref(), id);
            if !code.is_empty() && code != "General" {
                choices.push(ValueNumberFormatChoice {
                    format: ValueNumberFormat::Workbook(id),
                    label: code.to_string(),
                    code: code.into_owned(),
                });
            }
        }
    }
    choices
}

fn value_field_definition(
    doc: &Document,
    table: &PivotTableInfo,
    metric: usize,
) -> Option<Element> {
    let xml = cache_xml(
        doc.package.as_deref()?,
        &doc.pivot_record_edits,
        &table.part,
    )
    .ok()?;
    xml.child("dataFields")?
        .elements()
        .filter(|field| field.local() == "dataField")
        .nth(metric)
        .cloned()
}

const WORKBOOK: &str = "xl/workbook.xml";
const WORKBOOK_RELS: &str = "xl/_rels/workbook.xml.rels";
const CACHE_TYPE: &str = "/pivotCacheDefinition";

pub(super) fn cache_id(element: &Element) -> Option<u32> {
    element.attr("cacheId")?.trim().parse().ok()
}

pub(crate) struct PivotTableInfo {
    pub(crate) part: String,
    cache_id: Option<u32>,
    pub name: String,
    pub location: String,
    filter_layout: Option<PageFilterLayout>,
    detail_area: Option<PrintArea>,
    pub source: Option<String>,
    pub rows: Vec<String>,
    pub columns: Vec<String>,
    pub values: Vec<String>,
    pub filters: Vec<String>,
}

impl PivotTableInfo {
    pub(crate) fn has_detail_cell(&self, sheet: &Sheet, (row, col): (u32, u32)) -> bool {
        self.detail_area.is_some_and(|(top, left, bottom, right)| {
            (top..=bottom).contains(&row)
                && (left..=right).contains(&col)
                && sheet.cell(row, col).is_some_and(|cell| !cell.input.is_empty())
        })
    }
}

struct PageFilterLayout {
    top: u32,
    left: u32,
    rows: u32,
    columns: u32,
    count: u32,
    over_then_down: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PageFilterArrangement {
    pub wrap: usize,
    pub over_then_down: bool,
}

impl PageFilterArrangement {
    fn dimensions(self, count: usize) -> (usize, usize) {
        if count == 0 {
            return (0, 0);
        }
        let wrap = if self.wrap == 0 {
            count
        } else {
            self.wrap.min(count)
        };
        if self.over_then_down {
            (count.div_ceil(wrap), wrap)
        } else {
            (wrap, count.div_ceil(wrap))
        }
    }

    pub(crate) fn body_row(self, count: usize) -> u32 {
        if count == 0 {
            1
        } else {
            self.dimensions(count).0 as u32 + 2
        }
    }
}

impl PageFilterLayout {
    fn from_table(table: &Element, location: &str, count: usize) -> Option<Self> {
        let count = u32::try_from(count)
            .ok()
            .filter(|n| (1..=16_384).contains(n))?;
        let over_then_down = match table.attr("pageOverThenDown").map(str::trim) {
            None | Some("0" | "false") => false,
            Some("1" | "true") => true,
            _ => return None,
        };
        let wrap = table
            .attr("pageWrap")
            .unwrap_or("0")
            .trim()
            .parse::<usize>()
            .ok()?;
        let (rows, columns) = PageFilterArrangement {
            wrap,
            over_then_down,
        }
        .dimensions(count as usize);
        let (rows, columns) = (rows as u32, columns as u32);
        let node = table.child("location")?;
        for (attribute, expected) in [("rowPageCount", rows), ("colPageCount", columns)] {
            if node
                .attr(attribute)
                .is_some_and(|value| value.trim().parse() != Ok(expected))
            {
                return None;
            }
        }
        let (body_top, left, _, _) = crate::model::range(location)?;
        let top = body_top.checked_sub(rows)?.checked_sub(1)?;
        let right = left
            .checked_add(columns.checked_sub(1)?.checked_mul(3)?)?
            .checked_add(1)?;
        (top > 0 && right <= 16_384).then_some(Self {
            top,
            left,
            rows,
            columns,
            count,
            over_then_down,
        })
    }

    fn label_position(&self, slot: u32) -> (u32, u32) {
        let (row, column) = if self.over_then_down {
            (slot / self.columns, slot % self.columns)
        } else {
            (slot % self.rows, slot / self.rows)
        };
        (self.top + row, self.left + 3 * column)
    }

    fn contains(&self, (row, col): (u32, u32)) -> bool {
        let (Some(row), Some(col)) = (row.checked_sub(self.top), col.checked_sub(self.left)) else {
            return false;
        };
        // Each filter uses a caption and a value, with a spacer before the next pair.
        let column = col / 3;
        if row >= self.rows || column >= self.columns || col % 3 == 2 {
            return false;
        }
        let index = if self.over_then_down {
            row * self.columns + column
        } else {
            column * self.rows + row
        };
        index < self.count
    }

    fn intersects(&self, (top, left, bottom, right): PrintArea) -> bool {
        let row = top.max(self.top);
        let mut col = left.max(self.left);
        if (col - self.left) % 3 == 2 {
            col += 1;
        }
        // Later slots in either direction cannot precede the first candidate.
        row <= bottom && col <= right && self.contains((row, col))
    }
}

pub(super) fn sheet_table_parts(package: &Package, sheet_part: &str) -> Result<Vec<String>> {
    let sheet_rels = relpath(sheet_part);
    if !package.parts.contains_key(&sheet_rels) {
        return Ok(Vec::new());
    }
    let rels = package.get(&sheet_rels)?;
    rels.elements()
        .filter(|relation| {
            relation
                .attr("Type")
                .is_some_and(|kind| kind.ends_with("/pivotTable"))
                && relation.attr("TargetMode") != Some("External")
        })
        .filter_map(|relation| relation.attr("Target"))
        .map(|target| resolve_part(sheet_part, target))
        .collect()
}

#[test]
fn report_filter_without_item_list_can_be_selected_and_reopened() {
    use crate::{formats::xlsx, model::Kind};
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    for (row, values) in [
        ["地区", "販売", "季節"],
        ["甲", "10", "春"],
        ["甲", "20", "夏"],
        ["甲", "30", "秋"],
    ]
    .into_iter()
    .enumerate()
    {
        for (col, value) in values.into_iter().enumerate() {
            sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
        }
    }
    let doc = create_pivot(
        &source,
        0,
        (1, 1, 4, 3),
        [1, 2],
        None,
        (&[(3, None)], Default::default()),
        Aggregate::Sum,
    )
    .unwrap();
    let mut package = xlsx::write(&doc).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let sheet_part = sheets[1].source_part.as_deref().unwrap();
    let parts = sheet_table_parts(&package, sheet_part).unwrap();
    let [part] = parts.as_slice() else {
        panic!("expected one pivot")
    };
    let mut table = package.get(part).unwrap();
    let (top, left, bottom, right) =
        crate::model::range(table.child("location").unwrap().attr("ref").unwrap()).unwrap();
    table
        .child_mut("pivotFields")
        .unwrap()
        .elements_mut()
        .nth(2)
        .unwrap()
        .remove("items");
    package.put(part, &table);
    let mut reopened = xlsx::read(package).unwrap();
    reopened.recalculate();
    let inspect = |doc: &Document| {
        let table = table_at(
            doc.package.as_deref().unwrap(),
            sheet_part,
            &doc.pivot_record_edits,
            (top, left),
        )
        .unwrap();
        page_settings(doc, &table).pop().unwrap()
    };
    let filter = inspect(&reopened);
    assert_eq!(filter.options.len(), 4);
    assert_eq!(filter.checked_items(), [0, 1, 2]);
    assert_eq!(filter.selected.unwrap().item, None);
    let index = |label| {
        filter
            .options
            .iter()
            .find(|item| item.label == label)
            .unwrap()
            .item
            .unwrap()
    };
    for (labels, expected) in [(vec!["夏"], 20.), (vec!["春", "秋"], 40.)] {
        let mut selection = labels.into_iter().map(index).collect::<Vec<_>>();
        selection.sort_unstable();
        let mut edited = reopened.clone();
        let plan =
            prepare_page_filter_choices(&edited, 1, (top, left), 2, selection.clone()).unwrap();
        assert!(plan.output[&1].contains(&(bottom, right, expected)));
        plan.apply(&mut edited);
        let mut saved = xlsx::read(xlsx::write(&edited).unwrap()).unwrap();
        saved.recalculate();
        let saved_filter = inspect(&saved);
        assert_eq!(saved_filter.selected_items, selection);
        assert_eq!(saved_filter.checked_items(), selection);
        assert!(
            prepare_refresh(&saved, 1, (top, left))
                .unwrap()
                .output
                .is_empty()
        );
    }
}

#[test]
fn pivot_field_print_titles_repeat_within_the_table_after_saving() {
    use crate::{
        formats::xlsx,
        layout,
        model::{DrawingAnchor, Kind, LegacyCellNote, LegacyNoteAppearance, PrintNotes},
    };
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    for (row, values) in [
        ["地区", "季節", "販売"],
        ["甲", "春", "1"],
        ["乙", "夏", "2"],
        ["丙", "春", "3"],
        ["丁", "夏", "4"],
    ]
    .into_iter()
    .enumerate()
    {
        for (col, value) in values.into_iter().enumerate() {
            sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
        }
    }
    source.recalculate();
    let mut doc = create_pivot(
        &source,
        0,
        (1, 1, 5, 3),
        [1, 3],
        Some(2),
        (&[], Default::default()),
        Aggregate::Sum,
    )
    .unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[1];
    let package = doc.package.as_deref().unwrap();
    let parts = sheet_table_parts(package, sheet.source_part.as_deref().unwrap()).unwrap();
    let [part] = parts.as_slice() else {
        panic!("expected one pivot table")
    };
    let mut table = package.get(part).unwrap();
    let location = table
        .child("location")
        .unwrap()
        .attr("ref")
        .unwrap()
        .to_owned();
    let area @ (top, left, _, _) = crate::model::range(&location).unwrap();
    sheet.ensure_cell(top, left).input = "反復見出し".into();
    sheet.print.range = location;
    sheet.print.fit_width = false;
    sheet.print.row_breaks = vec![top + 2];
    sheet.print.column_breaks = vec![left + 1];
    table.set("fieldPrintTitles", "1");
    doc.pivot_record_edits
        .insert(part.clone(), String::from_utf8(table.bytes()).unwrap());
    doc.recalculate();
    let texts = |doc: &Document, scope| {
        layout::pages_for(doc, &mut layout::TextEngine::default(), scope)
            .unwrap()
            .into_iter()
            .map(|page| {
                page.draws
                    .into_iter()
                    .filter_map(|draw| match draw {
                        layout::Draw::Glyph(glyph) => Some(glyph.unicode),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    let sheet_scope = layout::PrintScope::Sheet(1);
    let selection = layout::PrintScope::Selection { sheet: 1, area };
    let before = texts(&doc, sheet_scope);
    assert_eq!(before.len(), 4, "{before:?}");
    assert!(
        before.iter().all(|text| text.contains("反復見出し")),
        "{before:?}"
    );
    let mut reopened = xlsx::read(xlsx::write(&doc).unwrap()).unwrap();
    reopened.recalculate();
    assert_eq!(texts(&reopened, sheet_scope), before);
    assert_eq!(texts(&reopened, selection), before);
    let mut surrounding = reopened.clone();
    let Content::Sheets(sheets) = &mut surrounding.content else {
        unreachable!()
    };
    let (_, _, bottom, right) = area;
    let sheet = &mut sheets[1];
    sheet.ensure_cell(bottom + 1, right).input = "追記".into();
    sheet.print.range = format!("{}:{}", address(top, left), address(bottom + 1, right));
    surrounding.recalculate();
    let pages = texts(&surrounding, sheet_scope);
    assert_eq!(pages.len(), before.len(), "{pages:?}");
    assert!(pages.iter().all(|page| page.contains("反復見出し")), "{pages:?}");
    assert!(pages.iter().any(|page| page.contains("追記")), "{pages:?}");
    let Content::Sheets(sheets) = &surrounding.content else {
        unreachable!()
    };
    let guides = |show_auto_breaks| {
        layout::print_guide_layout(
            &sheets[1],
            sheets,
            surrounding.package.as_deref(),
            &surrounding.pivot_record_edits,
            &[crate::model::PrintRegion::Cells((top, left, bottom + 1, right))],
            false,
            (surrounding.sheet_object_display, show_auto_breaks),
        )
        .unwrap()
    };
    let (tiles, titles) = guides(true);
    assert_eq!(tiles.len(), pages.len());
    assert!(titles.iter().any(|title| {
        matches!(title, crate::model::PrintRegion::Cells((r, c, _, end))
            if (*r, *c, *end) == (top, left, right))
    }), "{titles:?}");
    assert_eq!(guides(false), (Vec::new(), titles));
    let mut with_note = reopened.clone();
    let Content::Sheets(sheets) = &mut with_note.content else {
        unreachable!()
    };
    let sheet = &mut sheets[1];
    let (_, _, bottom, right) = area;
    sheet.print.range = format!("{}:{}", address(top + 2, left), address(bottom, right));
    sheet.print.print_notes = PrintNotes::AsDisplayed;
    let color = [17, 136, 102];
    let note = LegacyCellNote {
        author: String::new(),
        text: "見出しメモ".into(),
        visible: true,
        anchor: Some(DrawingAnchor::Absolute {
            x: 1.,
            y: sheet.row_span_height(1, top) + 1.,
            width: 28.,
            height: 12.,
        }),
        appearance: LegacyNoteAppearance {
            fill: Some(color),
            ..Default::default()
        },
        alignment: Default::default(),
        runs: Vec::new(),
        skip_print: false,
    };
    sheet.legacy_notes.insert(address(top, left), note);
    let pages =
        layout::pages_for(&with_note, &mut layout::TextEngine::default(), sheet_scope).unwrap();
    assert!(
        pages.iter().flat_map(|page| &page.draws).any(
            |draw| matches!(draw, layout::Draw::Rect { color: actual, .. } if *actual == color)
        )
    );
    let mut unresolved = reopened.clone();
    let Content::Sheets(sheets) = &mut unresolved.content else {
        unreachable!()
    };
    sheets[1].print.unsupported_print_titles = vec!["OtherSheet!1:2".into()];
    let sheet_name = sheets[1].name.clone();
    assert_eq!(texts(&unresolved, sheet_scope), before);
    assert_eq!(texts(&unresolved, selection), before);
    let mut xml = doc.package.as_deref().unwrap().get(part).unwrap();
    xml.set("fieldPrintTitles", "0");
    unresolved
        .pivot_record_edits
        .insert(part.clone(), String::from_utf8(xml.bytes()).unwrap());
    assert_eq!(
        layout::pages_for(&unresolved, &mut layout::TextEngine::default(), sheet_scope)
            .unwrap_err(),
        format!("{}（シート「{sheet_name}」）", xlsx::UNRESOLVED_PRINT_TITLES)
    );
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    assert!(sheets[1].print.repeat_rows.is_empty() && sheets[1].print.repeat_columns.is_empty());
    sheets[1].print.repeat_rows = format!("{top}:{top}");
    sheets[1].print.repeat_columns = "D:D".into();
    assert_eq!(texts(&reopened, sheet_scope), before);
    reopened
        .pivot_record_edits
        .insert(part.clone(), String::from_utf8(xml.bytes()).unwrap());
    let with_sheet_titles = texts(&reopened, sheet_scope);
    assert!(
        with_sheet_titles
            .iter()
            .any(|text| !text.contains("反復見出し"))
    );
}

pub(crate) fn print_item_page_breaks(
    package: &Package,
    edits: &BTreeMap<String, String>,
    sheet: &Sheet,
) -> Vec<crate::model::PartialPageBreak> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let Some(parts) = sheet
        .source_part
        .as_deref()
        .and_then(|part| sheet_table_parts(package, part).ok())
    else {
        return Vec::new();
    };
    let mut breaks = Vec::new();
    for part in parts {
        let Ok(table) = cache_xml(package, edits, &part) else {
            continue;
        };
        let Some((first, left, bottom, right, break_levels, value_level)) = (|| {
            let fields = table
                .child_ns("rowFields", MAIN)?
                .elements()
                .filter(|field| field.local() == "field" && field.namespace_uri() == Some(MAIN));
            let pivot_fields = table
                .child_ns("pivotFields", MAIN)?
                .elements()
                .filter(|field| {
                    field.local() == "pivotField" && field.namespace_uri() == Some(MAIN)
                })
                .collect::<Vec<_>>();
            let mut break_levels = Vec::new();
            let mut innermost = 0;
            let mut value_level = None;
            for (level, field) in fields.enumerate() {
                let index = field.attr("x")?.trim();
                if index == "-2" {
                    value_level = Some(level);
                    continue;
                }
                let index = index.parse::<usize>().ok()?;
                innermost = level + 1;
                if matches!(
                    pivot_fields
                        .get(index)?
                        .attr("insertPageBreak")
                        .map(str::trim),
                    Some("1" | "true")
                ) {
                    break_levels.push(level + 1);
                }
            }
            // Excel exposes item page breaks on outer row fields only.
            break_levels.retain(|&level| level < innermost);
            let location = table.child_ns("location", MAIN)?;
            let (top, left, bottom, right) = crate::model::range(location.attr("ref")?)?;
            let first = top.checked_add(location.attr("firstDataRow")?.trim().parse().ok()?)?;
            (first <= bottom && !break_levels.is_empty()).then_some((
                first,
                left,
                bottom,
                right,
                break_levels,
                value_level,
            ))
        })() else {
            continue;
        };
        let Some(items) = table.child_ns("rowItems", MAIN) else {
            continue;
        };
        let items = || {
            items
                .elements()
                .filter(|item| item.local() == "i" && item.namespace_uri() == Some(MAIN))
        };
        if items().count() != (bottom - first + 1) as usize {
            continue;
        }
        let mut previous_row = Vec::new();
        let mut previous_detail = Vec::new();
        for (index, item) in items().enumerate() {
            let kind = item.attr("t").unwrap_or("data").trim();
            if matches!(kind, "blank" | "grand") {
                previous_row.clear();
                continue;
            }
            let Some(repeat) = item
                .attr("r")
                .unwrap_or("0")
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|&repeat| repeat <= previous_row.len())
            else {
                previous_row.clear();
                continue;
            };
            let suffix: Option<Vec<u32>> = item
                .elements()
                .filter(|value| value.local() == "x" && value.namespace_uri() == Some(MAIN))
                .map(|value| value.attr("v").unwrap_or("0").trim().parse().ok())
                .collect();
            let Some(suffix) = suffix else {
                previous_row.clear();
                continue;
            };
            // A subtotal can supply indices to the next row, but does not
            // establish which detail group was last printed.
            previous_row.truncate(repeat);
            previous_row.extend(suffix);
            if kind != "data" {
                continue;
            }
            if break_levels.iter().any(|&level| {
                previous_detail
                    .get(..level)
                    .zip(previous_row.get(..level))
                    .is_some_and(|(before, after)| {
                        before
                            .iter()
                            .zip(after)
                            .enumerate()
                            .any(|(index, (before, after))| {
                                Some(index) != value_level && before != after
                            })
                    })
            }) {
                breaks.push(crate::model::PartialPageBreak {
                    position: first + index as u32 - 1,
                    first: left,
                    last: right,
                });
            }
            previous_detail.clone_from(&previous_row);
        }
    }
    breaks
}

#[test]
fn item_page_breaks_decode_subtotal_rows_before_reusing_their_indices() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
    let mut doc = crate::formats::open(&fixture).unwrap();
    let part = "xl/pivotTables/pivotTable2.xml";
    let package = doc.package.as_deref().unwrap();
    let mut table = package.get(part).unwrap();
    table.child_mut("location").unwrap().set("ref", "A3:C8");
    let fields = table.child_mut("rowFields").unwrap();
    fields.push(fields.new_child("field").with("x", "2"));
    fields.set("count", "2");
    table
        .child_mut("pivotFields")
        .unwrap()
        .elements_mut()
        .next()
        .unwrap()
        .set("insertPageBreak", "1");
    let rows = table.child_mut("rowItems").unwrap();
    rows.children.clear();
    rows.set("count", "5");
    for (kind, repeat, indexes) in [
        ("data", "0", &[0, 0][..]),
        ("default", "0", &[1, 0][..]),
        ("data", "1", &[1][..]),
        ("blank", "0", &[][..]),
        ("data", "0", &[2, 0][..]),
    ] {
        let mut row = rows.new_child("i").with("t", kind).with("r", repeat);
        for index in indexes {
            row.push(row.new_child("x").with("v", &index.to_string()));
        }
        rows.push(row);
    }
    doc.pivot_record_edits
        .insert(part.into(), String::from_utf8(table.bytes()).unwrap());
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let breaks = print_item_page_breaks(package, &doc.pivot_record_edits, &sheets[2]);
    assert_eq!(
        breaks
            .iter()
            .map(|entry| (entry.position, entry.first, entry.last))
            .collect::<Vec<_>>(),
        [(5, 1, 3), (7, 1, 3)]
    );
}

#[test]
fn row_measures_do_not_prevent_printing_the_parent_label_after_a_break() {
    use crate::layout::{self, Draw, PrintScope, TextEngine};
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
    let mut doc = crate::formats::open(&fixture).unwrap();
    let part = "xl/pivotTables/pivotTable2.xml";
    let mut table = doc.package.as_ref().unwrap().get(part).unwrap();
    // New fields default to compact, but the saved row field is tabular.
    table.set("compact", "1");
    table.set("outline", "1");
    table.set("itemPrintTitles", "1");
    assert_eq!(item_print_titles_setting(&table), None);
    let row_field = table
        .child_mut("pivotFields")
        .unwrap()
        .elements_mut()
        .next()
        .unwrap();
    row_field.set("compact", "0");
    row_field.set("outline", "0");
    let location = table.child_mut("location").unwrap();
    location.set("ref", "A3:C6");
    location.set("firstDataCol", "2");
    let fields = table.child_mut("rowFields").unwrap();
    fields.push(fields.new_child("field").with("x", "-2"));
    fields.set("count", "2");
    assert_eq!(item_print_titles_setting(&table), Some(true));
    let rows = table.child_mut("rowItems").unwrap();
    let second = rows.elements_mut().nth(1).unwrap();
    second.set("r", "2");
    second.children.clear();
    doc.pivot_record_edits
        .insert(part.into(), String::from_utf8(table.bytes()).unwrap());
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[2];
    sheet.ensure_cell(4, 1).input = "東京".into();
    sheet.ensure_cell(4, 2).input = "売上".into();
    sheet.cells.remove("A5");
    sheet.cells.remove("B5");
    sheet.ensure_cell(5, 3).input = "20".into();
    sheet.print.range = "A3:C6".into();
    sheet.print.fit_width = false;
    sheet.print.row_breaks = vec![4];
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[2];
    let parent = sheet.cells.get_mut("A4").unwrap();
    std::sync::Arc::make_mut(&mut sheet.conditional_cells).insert("A4".into(), parent.clone());
    parent.display.clear();
    let pages = layout::pages_for(&doc, &mut TextEngine::default(), PrintScope::Sheet(2)).unwrap();
    assert_eq!(pages.len(), 2);
    let printed = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(printed.contains("東京"), "{printed}");
    assert!(!printed.contains("売上"), "{printed}");

    let mut title_row = doc.clone();
    let Content::Sheets(sheets) = &mut title_row.content else {
        unreachable!()
    };
    sheets[2].print.repeat_rows = "4:4".into();
    let pages = layout::pages_for(&title_row, &mut TextEngine::default(), PrintScope::Sheet(2))
        .unwrap();
    assert_eq!(pages.len(), 2);
    let printed = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert_eq!(printed.matches("東京").count(), 1, "{printed}");
    assert!(printed.contains("20"), "{printed}");

    let mut subtotal = doc.clone();
    let mut subtotal_table = table.clone();
    let subtotal_item = subtotal_table
        .child_mut("rowItems")
        .unwrap()
        .elements_mut()
        .nth(1)
        .unwrap();
    subtotal_item.set("t", "sum");
    subtotal_item.set("r", "1");
    subtotal.pivot_record_edits.insert(
        part.into(),
        String::from_utf8(subtotal_table.bytes()).unwrap(),
    );
    let Content::Sheets(sheets) = &mut subtotal.content else {
        unreachable!()
    };
    sheets[2].ensure_cell(5, 2).input = "小計".into();
    subtotal.recalculate();
    let pages = layout::pages_for(&subtotal, &mut TextEngine::default(), PrintScope::Sheet(2))
        .unwrap();
    assert_eq!(pages.len(), 2);
    let printed = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(printed.contains("東京"), "{printed}");
    assert!(printed.contains("小計"), "{printed}");

    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let printed_parent = std::sync::Arc::make_mut(&mut sheets[2].conditional_cells)
        .remove("A4")
        .unwrap();
    sheets[2].cells.insert("A4".into(), printed_parent);
    sheets[2].merges.push("A4:A5".into());
    sheets[2].ensure_cell(4, 1).style.vertical = "top".into();
    let pages = layout::pages_for(&doc, &mut TextEngine::default(), PrintScope::Sheet(2)).unwrap();
    assert_eq!(pages.len(), 2);
    let printed = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert_eq!(printed.matches("東京").count(), 1, "{printed}");

    // A blank row breaks the item chain. Its successor must not borrow labels
    // from an earlier group even when it declares repeated items.
    let mut table =
        cache_xml(doc.package.as_ref().unwrap(), &doc.pivot_record_edits, part).unwrap();
    let mut rows = table.child_mut("rowItems").unwrap().elements_mut();
    rows.next().unwrap();
    let blank = rows.next().unwrap();
    blank.set("t", "blank");
    blank.set("r", "0");
    let third = rows.next().unwrap();
    third.set("t", "data");
    third.set("r", "2");
    third.children.clear();
    drop(rows);
    doc.pivot_record_edits
        .insert(part.into(), String::from_utf8(table.bytes()).unwrap());
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[2];
    sheet.merges.clear();
    sheet.print.row_breaks = vec![5];
    sheet.ensure_cell(6, 3).input = "30".into();
    sheet.cells.remove("A6");
    sheet.cells.remove("B6");
    doc.recalculate();
    let pages = layout::pages_for(&doc, &mut TextEngine::default(), PrintScope::Sheet(2)).unwrap();
    assert_eq!(pages.len(), 2);
    let printed = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(printed.contains("30"), "{printed}");
    assert!(!printed.contains("東京"), "{printed}");
}

pub(crate) struct PivotPrintItemLabels {
    pub area: PrintArea,
    pub rows: BTreeMap<u32, Vec<(u32, u32)>>,
    pub blank_rows: BTreeSet<u32>,
}

pub(crate) fn print_item_labels(
    package: &Package,
    edits: &BTreeMap<String, String>,
    sheet: &Sheet,
) -> Vec<PivotPrintItemLabels> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let mut tables = Vec::new();
    let Some(parts) = sheet
        .source_part
        .as_deref()
        .and_then(|part| sheet_table_parts(package, part).ok())
    else {
        return tables;
    };
    for part in parts {
        let Ok(table) = cache_xml(package, edits, &part) else {
            continue;
        };
        let Some(((first, left, bottom, right), fields, items)) = (|| {
            if item_print_titles_setting(&table) != Some(true) {
                return None;
            }
            let location = table.child_ns("location", MAIN)?;
            let (top, left, bottom, right) = crate::model::range(location.attr("ref")?)?;
            let first = top.checked_add(location.attr("firstDataRow")?.trim().parse().ok()?)?;
            let columns = location.attr("firstDataCol")?.trim().parse::<u32>().ok()?;
            let fields = table
                .child_ns("rowFields", MAIN)?
                .elements()
                .filter(|field| field.local() == "field" && field.namespace_uri() == Some(MAIN))
                .map(|field| {
                    let index = field.attr("x")?.trim();
                    if index == "-2" {
                        Some(false)
                    } else {
                        index.parse::<usize>().ok().map(|_| true)
                    }
                })
                .collect::<Option<Vec<_>>>()?;
            let items = table
                .child_ns("rowItems", MAIN)?
                .elements()
                .filter(|item| item.local() == "i" && item.namespace_uri() == Some(MAIN))
                .collect::<Vec<_>>();
            (first <= bottom
                && columns > 0
                && columns <= right - left
                && columns as usize == fields.len()
                && fields.iter().any(|field| *field)
                && fields.iter().filter(|field| !**field).count() <= 1
                && items.len() == (bottom - first + 1) as usize)
                .then_some(((first, left, bottom, right), fields, items))
        })() else {
            continue;
        };
        let mut labels = BTreeMap::<_, Vec<_>>::new();
        let mut blank_rows = BTreeSet::new();
        let mut origins = vec![None; fields.len()];
        for (row, item) in (first..=bottom).zip(items) {
            let kind = item.attr("t").unwrap_or("data").trim();
            if kind == "blank" {
                blank_rows.insert(row);
                origins.fill(None);
                continue;
            }
            let Some(repeated) = item
                .attr("r")
                .unwrap_or("0")
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|&repeated| repeated <= origins.len())
            else {
                origins.fill(None);
                continue;
            };
            if kind != "data" {
                let inherited = if is_subtotal_item(kind) { repeated } else { 0 };
                for (offset, origin) in origins[..inherited].iter().enumerate() {
                    let col = left + offset as u32;
                    if let Some(source) = *origin
                        && sheet
                            .display_cell(row, col)
                            .is_none_or(|cell| cell.display.is_empty())
                    {
                        labels.entry(row).or_default().push((col, source));
                    }
                }
                // A subtotal can reuse earlier parent labels, but its own
                // caption must never become the label of a later detail row.
                origins[inherited..].fill(None);
                continue;
            }
            for (offset, origin) in origins.iter_mut().enumerate().filter(|(i, _)| fields[*i]) {
                let col = left + offset as u32;
                if sheet
                    .display_cell(row, col)
                    .is_some_and(|cell| !cell.display.is_empty())
                {
                    *origin = Some(row);
                } else if offset >= repeated {
                    *origin = None;
                } else if let Some(source) = *origin {
                    labels.entry(row).or_default().push((col, source));
                }
            }
        }
        if !labels.is_empty() {
            tables.push(PivotPrintItemLabels {
                area: (first, left, bottom, right),
                rows: labels,
                blank_rows,
            });
        }
    }
    tables
}

pub(crate) fn print_field_titles(
    package: &Package,
    edits: &BTreeMap<String, String>,
    sheet: &Sheet,
) -> Vec<(PrintArea, Option<[u32; 2]>)> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    sheet
        .source_part
        .as_deref()
        .and_then(|part| sheet_table_parts(package, part).ok())
        .into_iter()
        .flatten()
        .filter_map(|part| {
            let table = cache_xml(package, edits, &part).ok()?;
            if table.namespace_uri() != Some(MAIN) || table.local() != "pivotTableDefinition" {
                return None;
            }
            let location = table.child_ns("location", MAIN)?;
            let area @ (top, left, bottom, right) = crate::model::range(location.attr("ref")?)?;
            let titles = (|| {
                if !field_titles_enabled(&table) {
                    return None;
                }
                let rows = location.attr("firstDataRow")?.trim().parse::<u32>().ok()?;
                let columns = location.attr("firstDataCol")?.trim().parse::<u32>().ok()?;
                (rows <= bottom - top && columns <= right - left).then_some([rows, columns])
            })();
            Some((area, titles))
        })
        .collect()
}

fn field_titles_enabled(table: &Element) -> bool {
    matches!(
        table.attr("fieldPrintTitles").map(str::trim),
        Some("1" | "true")
    )
}

fn item_print_titles_setting(table: &Element) -> Option<bool> {
    let namespace = table.namespace_uri()?;
    let fields: Vec<_> = table
        .child_ns("pivotFields", namespace)?
        .elements()
        .filter(|field| field.local() == "pivotField" && field.namespace_uri() == Some(namespace))
        .collect();
    let mut has_row_field = false;
    for row in table
        .child_ns("rowFields", namespace)?
        .elements()
        .filter(|row| row.local() == "field" && row.namespace_uri() == Some(namespace))
    {
        let index = row.attr("x")?.trim();
        if index == "-2" {
            continue;
        }
        let field = fields.get(index.parse::<usize>().ok()?)?;
        let flag = |name| field.attr(name).or_else(|| table.attr(name)).map(str::trim);
        if !matches!(flag("compact"), Some("0" | "false"))
            || matches!(flag("outline"), Some("1" | "true"))
        {
            return None;
        }
        has_row_field = true;
    }
    has_row_field.then(|| {
        matches!(
            table.attr("itemPrintTitles").map(str::trim),
            Some("1" | "true")
        )
    })
}

pub(crate) fn print_titles_setting(
    doc: &Document,
    table: &PivotTableInfo,
    items: bool,
) -> Option<bool> {
    let xml = cache_xml(
        doc.package.as_deref()?,
        &doc.pivot_record_edits,
        &table.part,
    )
    .ok()?;
    if items {
        item_print_titles_setting(&xml)
    } else {
        Some(field_titles_enabled(&xml))
    }
}

fn first_outer_row_field(xml: &Element) -> Option<usize> {
    let ns = xml.namespace_uri()?;
    let mut rows = xml
        .child_ns("rowFields", ns)?
        .elements()
        .filter(|field| field.local() == "field" && field.namespace_uri() == Some(ns))
        .filter_map(|field| field.attr("x")?.trim().parse::<usize>().ok());
    let first = rows.next()?;
    rows.next().map(|_| first)
}

fn pivot_item_break_enabled(field: &Element) -> bool {
    matches!(
        field.attr("insertPageBreak").map(str::trim),
        Some("1" | "true")
    )
}

pub(crate) fn first_row_item_break_setting(doc: &Document, table: &PivotTableInfo) -> Option<bool> {
    let xml = cache_xml(
        doc.package.as_deref()?,
        &doc.pivot_record_edits,
        &table.part,
    )
    .ok()?;
    let field = first_outer_row_field(&xml)?;
    let ns = xml.namespace_uri()?;
    xml.child_ns("pivotFields", ns)?
        .elements()
        .filter(|e| e.local() == "pivotField" && e.namespace_uri() == Some(ns))
        .nth(field)
        .map(pivot_item_break_enabled)
}

pub(crate) fn toggle_first_row_item_break(
    doc: &Document,
    sheet: usize,
    cursor: (u32, u32),
) -> Result<(String, String, bool)> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err("XLSX のピボットテーブルを選択してください".into());
    };
    let sheet_part = sheets
        .get(sheet)
        .and_then(|sheet| sheet.source_part.as_deref())
        .ok_or("シートの参照がありません")?;
    let table = table_at(package, sheet_part, &doc.pivot_record_edits, cursor)?;
    let mut xml = cache_xml(package, &doc.pivot_record_edits, &table.part)?;
    let index = first_outer_row_field(&xml).ok_or("行フィールドが2つ以上必要です")?;
    let ns = xml
        .namespace_uri()
        .ok_or("ピボットテーブルの名前空間がありません")?
        .to_owned();
    let field = xml
        .child_ns_mut("pivotFields", &ns)
        .and_then(|fields| {
            fields
                .elements_mut()
                .filter(|e| e.local() == "pivotField" && e.namespace_uri() == Some(ns.as_str()))
                .nth(index)
        })
        .ok_or("行フィールドが見つかりません")?;
    let enabled = !pivot_item_break_enabled(field);
    field.set("insertPageBreak", if enabled { "1" } else { "0" });
    Ok((
        table.part,
        String::from_utf8(xml.bytes()).expect("XML is UTF-8"),
        enabled,
    ))
}

pub(crate) fn toggle_print_titles(
    doc: &Document,
    sheet: usize,
    cursor: (u32, u32),
    items: bool,
) -> Result<(String, String, bool)> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err("XLSX のピボットテーブルを選択してください".into());
    };
    let sheet_part = sheets
        .get(sheet)
        .and_then(|sheet| sheet.source_part.as_deref())
        .ok_or("シートの参照がありません")?;
    let table = table_at(package, sheet_part, &doc.pivot_record_edits, cursor)?;
    let mut xml = cache_xml(package, &doc.pivot_record_edits, &table.part)?;
    let (attribute, old) = if items {
        (
            "itemPrintTitles",
            item_print_titles_setting(&xml).ok_or("ピボットテーブルを表形式にしてください")?,
        )
    } else {
        ("fieldPrintTitles", field_titles_enabled(&xml))
    };
    let enabled = !old;
    xml.set(attribute, if enabled { "1" } else { "0" });
    Ok((
        table.part,
        String::from_utf8(xml.bytes()).expect("XML is UTF-8"),
        enabled,
    ))
}

pub(crate) fn sheet_tables(
    package: &Package,
    sheet_part: &str,
    edits: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<PivotTableInfo>> {
    let targets = sheet_table_parts(package, sheet_part)?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let workbook = package.get(WORKBOOK)?;
    let workbook_rels = package.get(WORKBOOK_RELS)?;
    let mut definitions = std::collections::BTreeMap::new();
    let mut result = Vec::new();
    for part in targets {
        let table = cache_xml(package, edits, &part)?;
        if table.local() != "pivotTableDefinition" {
            continue;
        }
        let (Some(name), Some(location)) = (
            table.attr("name"),
            table
                .child("location")
                .and_then(|location| location.attr("ref")),
        ) else {
            continue;
        };
        let cache = if let Some(id) = cache_id(&table) {
            if let std::collections::btree_map::Entry::Vacant(entry) = definitions.entry(id) {
                let relation = workbook.child("pivotCaches").and_then(|caches| {
                    let mut matches = caches.elements().filter(|e| cache_id(e) == Some(id));
                    let first = matches.next()?;
                    matches.next().is_none().then_some(first)
                });
                let cache = match relation {
                    Some(cache) => cache_definition_part(cache, &workbook_rels)?
                        .map(|part| cache_xml(package, edits, &part))
                        .transpose()?,
                    None => None,
                };
                entry.insert(cache);
            }
            definitions.get(&id).and_then(Option::as_ref)
        } else {
            None
        };
        result.push(table_info(&table, cache, part, name, location));
    }
    Ok(result)
}

pub(crate) fn apply_display_captions(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    sheets: &mut [Sheet],
) {
    for sheet in sheets {
        let Some(part) = &sheet.source_part else {
            continue;
        };
        let Ok(parts) = sheet_table_parts(package, part) else {
            continue;
        };
        let captions = parts
            .into_iter()
            .filter_map(|part| {
                let table = cache_xml(package, edits, &part).ok()?;
                if table.local() != "pivotTableDefinition" {
                    return None;
                }
                let (show_error, error) = CaptionKind::Error.read(&table);
                let (show_missing, missing) = CaptionKind::Missing.read(&table);
                let error = show_error.then_some(error);
                let missing = (show_missing && !missing.is_empty()).then_some(missing);
                if error.is_none() && missing.is_none() {
                    return None;
                }
                let location = table.child("location")?;
                let (top, left, bottom, right) = crate::model::range(location.attr("ref")?)?;
                let row = top.checked_add(location.attr("firstDataRow")?.trim().parse().ok()?)?;
                let column =
                    left.checked_add(location.attr("firstDataCol")?.trim().parse().ok()?)?;
                if row > bottom || column > right {
                    return None;
                }
                Some((
                    (row, column, bottom, right),
                    error,
                    missing,
                    pivot_blank_rows(&table, row, bottom),
                ))
            })
            .collect::<Vec<_>>();
        if captions.is_empty() {
            continue;
        }
        for (address, cell) in &mut sheet.cells {
            if cell.value_type == 16
                && let Some((row, col)) = crate::model::parse_address(address)
                && let Some(caption) =
                    captions
                        .iter()
                        .find_map(|((a, b, z, d), error, _, separators)| {
                            error.as_ref().filter(|_| {
                                (*a..=*z).contains(&row)
                                    && (*b..=*d).contains(&col)
                                    && !separators.contains(&row)
                            })
                        })
            {
                cell.display.clone_from(caption);
                if sheet.conditional_cells.contains_key(address) {
                    std::sync::Arc::make_mut(&mut sheet.conditional_cells)
                        .get_mut(address)
                        .unwrap()
                        .display
                        .clone_from(caption);
                }
            }
        }
        let mut blanks = std::collections::BTreeMap::new();
        let mut budget = 100_000;
        for (area @ (top, left, bottom, right), _, missing, separators) in captions {
            let Some(caption) = missing else { continue };
            if top > bottom || left > right {
                continue;
            }
            let count = crate::model::print_cell_count(area);
            if count > budget {
                continue;
            }
            budget -= count;
            for row in top..=bottom {
                if separators.contains(&row) {
                    continue;
                }
                for col in left..=right {
                    if sheet
                        .cell(row, col)
                        .is_none_or(|cell| cell.value_type == 0 && cell.input.is_empty())
                    {
                        let mut cell = sheet.display_cell(row, col).cloned().unwrap_or_default();
                        cell.display.clone_from(&caption);
                        blanks.insert(crate::model::address(row, col), cell);
                    }
                }
            }
        }
        sheet.pivot_missing_cells = blanks.into();
    }
}

fn table_info(
    table: &Element,
    cache: Option<&Element>,
    part: String,
    name: &str,
    location: &str,
) -> PivotTableInfo {
    let names = cache
        .and_then(|cache| cache.child("cacheFields"))
        .map(|fields| {
            fields
                .elements()
                .filter(|e| e.local() == "cacheField")
                .map(|e| e.attr("name"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let fields = |group: &str, item: &str, index: &str| {
        table
            .child(group)
            .into_iter()
            .flat_map(Element::elements)
            .filter(|field| field.local() == item)
            .filter_map(|field| {
                let index = field.attr(index)?.trim().parse::<i32>().ok()?;
                Some(
                    field
                        .attr("name")
                        .map(|name| cache_text(name).into_owned())
                        .unwrap_or_else(|| {
                            if index == -2 {
                                "値".into()
                            } else {
                                usize::try_from(index)
                                    .ok()
                                    .and_then(|i| names.get(i))
                                    .copied()
                                    .flatten()
                                    .map(|name| cache_text(name).into_owned())
                                    .unwrap_or_else(|| format!("#{index}"))
                            }
                        }),
                )
            })
            .collect()
    };
    let source = cache
        .and_then(|cache| cache.child("cacheSource"))
        .and_then(|source| {
            let worksheet = source.child("worksheetSource")?;
            match (
                worksheet.attr("sheet"),
                worksheet.attr("ref"),
                worksheet.attr("name"),
            ) {
                (Some(sheet), Some(range), _) => Some(format!("{sheet}!{range}")),
                (_, _, Some(name)) => Some(name.to_owned()),
                _ => None,
            }
        });
    let filters: Vec<_> = fields("pageFields", "pageField", "fld");
    let filter_layout = PageFilterLayout::from_table(table, location, filters.len());
    let detail_area = (|| {
        if cache.is_none()
            || matches!(
                table.attr("enableDrill").map(str::trim),
                Some("0" | "false")
            )
        {
            return None;
        }
        let (top, left, bottom, right) = crate::model::range(location)?;
        let node = table.child("location")?;
        let first_row = top.checked_add(node.attr("firstDataRow")?.trim().parse().ok()?)?;
        let first_column = left.checked_add(node.attr("firstDataCol")?.trim().parse().ok()?)?;
        (first_row <= bottom && first_column <= right).then_some((
            first_row,
            first_column,
            bottom,
            right,
        ))
    })();
    PivotTableInfo {
        part,
        cache_id: cache_id(table),
        name: name.to_owned(),
        location: location.to_owned(),
        filter_layout,
        detail_area,
        source,
        rows: fields("rowFields", "field", "x"),
        columns: fields("colFields", "field", "x"),
        values: fields("dataFields", "dataField", "fld"),
        filters,
    }
}

pub(super) fn cache_definition_part(cache: &Element, rels: &Element) -> Result<Option<String>> {
    let Some(id) = cache.attr("r:id") else {
        return Ok(None);
    };
    rels.elements()
        .find(|rel| {
            rel.attr("Id") == Some(id)
                && rel
                    .attr("Type")
                    .is_some_and(|typ| typ.ends_with(CACHE_TYPE))
                && rel.attr("TargetMode") != Some("External")
        })
        .and_then(|rel| rel.attr("Target"))
        .map(|target| resolve_part(WORKBOOK, target))
        .transpose()
}

pub(crate) struct LocalPivotCache {
    pub part: String,
    pub source: String,
    pub refresh_on_load: bool,
    sheet: String,
    area: PrintArea,
    refresh_enabled: bool,
    direct_range: bool,
}

pub(crate) struct NamedPivotSource {
    pub scope: Option<usize>,
    pub name: String,
    pub sheet: String,
    pub area: PrintArea,
}

/// Only registered, locally resolved, schema-namespaced worksheet sources are
/// eligible for name edits. Unknown sources remain subject to the caller's
/// preservation guard.
pub(crate) fn named_source_contexts(
    doc: &Document,
    package: &Package,
) -> Result<BTreeMap<String, NamedPivotSource>> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let mut contexts = BTreeMap::new();
    let workbook = package.get(WORKBOOK)?;
    let Some(caches) = workbook.child_ns("pivotCaches", MAIN) else {
        return Ok(contexts);
    };
    let Ok(rels) = package.get(WORKBOOK_RELS) else {
        return Ok(contexts);
    };
    for link in caches
        .elements()
        .filter(|node| node.namespace_uri() == Some(MAIN) && node.local() == "pivotCache")
    {
        let Some(part) = cache_definition_part(link, &rels).ok().flatten() else {
            continue;
        };
        let Some(cache) = resolve_local_cache(
            package,
            &doc.pivot_record_edits,
            &workbook,
            &rels,
            part,
            document_sheets(doc),
        )
        .ok()
        .flatten() else {
            continue;
        };
        if cache.direct_range {
            continue;
        }
        let definition = cache_xml(package, &doc.pivot_record_edits, &cache.part)?;
        if definition.namespace_uri() != Some(MAIN) {
            continue;
        }
        let Some(source) = definition
            .child_ns("cacheSource", MAIN)
            .and_then(|node| node.child_ns("worksheetSource", MAIN))
            .filter(|node| node.attr("name").is_some() && node.attr("ref").is_none())
        else {
            continue;
        };
        let scope = if source.attr("sheet").is_some() || source.attr("r:id").is_some() {
            let Some(index) = document_sheets(doc)
                .iter()
                .position(|sheet| sheet.name == cache.sheet)
            else {
                continue;
            };
            Some(index)
        } else {
            None
        };
        contexts.insert(
            cache.part,
            NamedPivotSource {
                scope,
                name: cache.source,
                sheet: cache.sheet,
                area: cache.area,
            },
        );
    }
    Ok(contexts)
}

fn selected_cache(
    doc: &Document,
    sheet_index: usize,
    (row, col): (u32, u32),
) -> Result<(u32, LocalPivotCache)> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err("XLSX のピボットテーブルを選択してください".into());
    };
    let part = sheets
        .get(sheet_index)
        .and_then(|sheet| sheet.source_part.as_deref())
        .ok_or("シートの参照がありません")?;
    let info = table_at(package, part, &doc.pivot_record_edits, (row, col))?;
    let id = info.cache_id.ok_or("ピボットキャッシュがありません")?;
    Ok((id, cache_by_id(doc, package, id)?))
}

fn table_at(
    package: &Package,
    sheet: &str,
    edits: &std::collections::BTreeMap<String, String>,
    cursor: (u32, u32),
) -> Result<PivotTableInfo> {
    let tables = sheet_tables(package, sheet, edits)?;
    let index =
        table_index_at(&tables, cursor).ok_or("ピボットテーブル内のセルを選択してください")?;
    tables
        .into_iter()
        .nth(index)
        .ok_or_else(|| "ピボットテーブルがありません".into())
}

pub(crate) fn table_index_at(tables: &[PivotTableInfo], (row, col): (u32, u32)) -> Option<usize> {
    let contains = |(a, b, z, d)| (a..=z).contains(&row) && (b..=d).contains(&col);
    if let Some(index) = tables
        .iter()
        .position(|table| crate::model::range(&table.location).is_some_and(contains))
    {
        return Some(index);
    }
    let mut matching = tables.iter().enumerate().filter(|(_, table)| {
        table
            .filter_layout
            .as_ref()
            .is_some_and(|layout| layout.contains((row, col)))
    });
    let (index, _) = matching.next()?;
    matching.next().is_none().then_some(index)
}

#[derive(Debug, Clone, Copy)]
pub enum CaptionKind {
    Error,
    Missing,
}

impl CaptionKind {
    fn attributes(self) -> (&'static str, &'static str, bool) {
        match self {
            Self::Error => ("showError", "errorCaption", false),
            Self::Missing => ("showMissing", "missingCaption", true),
        }
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }

    fn read(self, xml: &Element) -> (bool, String) {
        let (flag, caption, default) = self.attributes();
        (
            xml.attr(flag)
                .map_or(default, |value| matches!(value.trim(), "1" | "true")),
            super::xlsx::decode_note_string(xml.attr(caption).unwrap_or_default()),
        )
    }
}

pub(crate) fn caption_settings(
    doc: &Document,
    table: &PivotTableInfo,
    kind: CaptionKind,
) -> Option<(bool, String)> {
    let xml = cache_xml(
        doc.package.as_deref()?,
        &doc.pivot_record_edits,
        &table.part,
    )
    .ok()?;
    Some(kind.read(&xml))
}

pub(crate) fn rename_table(
    doc: &Document,
    sheet: usize,
    cursor: (u32, u32),
    name: &str,
) -> Result<std::collections::BTreeMap<String, String>> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err("XLSX のピボットテーブルを選択してください".into());
    };
    let sheet_part = sheets
        .get(sheet)
        .and_then(|sheet| sheet.source_part.as_deref())
        .ok_or("シートの参照がありません")?;
    let table = table_at(package, sheet_part, &doc.pivot_record_edits, cursor)?;
    let name = name.trim();
    let mut edits = std::collections::BTreeMap::new();
    if name == table.name {
        return Ok(edits);
    }
    if name.is_empty()
        || name.encode_utf16().count() > 255
        || name
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{fffe}' | '\u{ffff}'))
    {
        return Err("ピボット名には255 UTF-16単位以内の文字列を入力してください".into());
    }
    let key = refresh::ordered_caption(name);
    let old_key = refresh::ordered_caption(&table.name);
    let types = package.get("[Content_Types].xml")?;
    let workbook = package.get(WORKBOOK)?;
    let rels = package.get(WORKBOOK_RELS)?;
    let sheet_id = super::xlsx::workbook_sheets(&workbook).find_map(|entry| {
        let part = target(&rels, WORKBOOK, entry.attr("r:id")?, "/worksheet")?;
        if part != sheet_part {
            return None;
        }
        entry.attr("sheetId")?.trim().parse::<u32>().ok()
    });
    for entry in types.elements() {
        let Some(part) = entry
            .attr("PartName")
            .and_then(|name| name.strip_prefix('/'))
        else {
            continue;
        };
        match entry.attr("ContentType") {
            Some("application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml")
                if part != table.part =>
            {
                let other = cache_xml(package, &doc.pivot_record_edits, part)?;
                if other
                    .attr("name")
                    .is_some_and(|name| refresh::ordered_caption(name) == key)
                {
                    return Err("同じ名前のピボットテーブルがすでにあります".into());
                }
            }
            Some("application/vnd.openxmlformats-officedocument.drawingml.chart+xml") => {
                let mut chart = cache_xml(package, &doc.pivot_record_edits, part)?;
                let Some(source) = chart
                    .child_mut("pivotSource")
                    .and_then(|source| source.child_mut("name"))
                else {
                    continue;
                };
                if let Some(reference) = rename_chart_pivot_source(
                    &source.text(),
                    doc.path
                        .as_deref()
                        .and_then(std::path::Path::file_name)
                        .and_then(|name| name.to_str()),
                    &sheets[sheet].name,
                    &table.name,
                    name,
                )? {
                    source.children = vec![super::Node::Text(reference)];
                    edits.insert(
                        part.into(),
                        String::from_utf8(chart.bytes()).expect("XML is UTF-8"),
                    );
                }
            }
            Some(kind) => {
                let (root, namespace) = if kind
                    .eq_ignore_ascii_case("application/vnd.ms-excel.slicerCache+xml")
                {
                    (
                        "slicerCacheDefinition",
                        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main",
                    )
                } else if kind.eq_ignore_ascii_case("application/vnd.ms-excel.timelineCache+xml") {
                    (
                        "timelineCacheDefinition",
                        "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main",
                    )
                } else {
                    continue;
                };
                let mut cache = cache_xml(package, &doc.pivot_record_edits, part)?;
                if cache.local() != root || cache.namespace_uri() != Some(namespace) {
                    return Err("ピボットのフィルター参照を読み取れません".into());
                }
                let Some(tables) = cache.child_ns_mut("pivotTables", namespace) else {
                    continue;
                };
                let mut changed = false;
                for reference in tables.elements_mut().filter(|reference| {
                    reference.local() == "pivotTable"
                        && reference.namespace_uri() == Some(namespace)
                }) {
                    if !reference.attr("name").is_some_and(|reference_name| {
                        refresh::ordered_caption(reference_name) == old_key
                    }) {
                        continue;
                    }
                    let sheet_id =
                        sheet_id.ok_or("ピボットのフィルター参照先のシートを特定できません")?;
                    let reference_id = reference
                        .attr("tabId")
                        .and_then(|id| id.trim().parse::<u32>().ok())
                        .ok_or("ピボットのフィルター参照先のシートを特定できません")?;
                    if reference_id == sheet_id {
                        reference.set("name", name);
                        changed = true;
                    }
                }
                if changed {
                    edits.insert(
                        part.into(),
                        String::from_utf8(cache.bytes()).expect("XML is UTF-8"),
                    );
                }
            }
            None => {}
        }
    }
    let mut xml = cache_xml(package, &doc.pivot_record_edits, &table.part)?;
    xml.set("name", name);
    edits.insert(
        table.part,
        String::from_utf8(xml.bytes()).expect("XML is UTF-8"),
    );
    Ok(edits)
}

fn rename_chart_pivot_source(
    source: &str,
    file: Option<&str>,
    sheet: &str,
    old_name: &str,
    new_name: &str,
) -> Result<Option<String>> {
    let same = |left, right| refresh::ordered_caption(left) == refresh::ordered_caption(right);
    let Some((prefix, table)) = source.rsplit_once('!') else {
        return if same(source, old_name) {
            Err("ピボットグラフの参照先を特定できません".into())
        } else {
            Ok(None)
        };
    };
    if !same(table, old_name) {
        return Ok(None);
    }
    let qualifier = prefix
        .strip_prefix('\'')
        .and_then(|text| text.strip_suffix('\''))
        .map(|text| text.replace("''", "'"));
    let qualifier = qualifier.as_deref().unwrap_or(prefix);
    let (workbook, worksheet) = qualifier
        .strip_prefix('[')
        .and_then(|text| text.split_once(']'))
        .ok_or("ピボットグラフの参照先を特定できません")?;
    let file = file.ok_or("ピボットグラフを更新する前にブックを保存してください")?;
    if !same(workbook, file) || !same(worksheet, sheet) {
        return Ok(None);
    }
    if new_name.contains('!') {
        return Err("ピボットグラフに接続したテーブル名には ! を使えません".into());
    }
    Ok(Some(format!("{prefix}!{new_name}")))
}

pub(crate) fn edit_caption(
    doc: &Document,
    sheet: usize,
    cursor: (u32, u32),
    kind: CaptionKind,
    enabled: bool,
    draft: Option<&str>,
) -> Result<Option<(String, String)>> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err("XLSX のピボットテーブルを選択してください".into());
    };
    let sheet_part = sheets
        .get(sheet)
        .and_then(|sheet| sheet.source_part.as_deref())
        .ok_or("シートの参照がありません")?;
    let table = table_at(package, sheet_part, &doc.pivot_record_edits, cursor)?;
    let mut xml = cache_xml(package, &doc.pivot_record_edits, &table.part)?;
    let (old_enabled, old_caption) = kind.read(&xml);
    let caption = if enabled {
        draft.unwrap_or(&old_caption)
    } else {
        &old_caption
    };
    if caption != old_caption && caption.encode_utf16().count() > 255 {
        return Err("表示文字列は255 UTF-16単位以内にしてください".into());
    }
    if enabled == old_enabled && caption == old_caption {
        return Ok(None);
    }
    let (flag, name, _) = kind.attributes();
    xml.set(flag, if enabled { "1" } else { "0" });
    if caption != old_caption {
        // XML readers normalize literal whitespace in attributes.
        let encoded = encode_cache_text(caption);
        xml.set(name, &encoded);
    }
    Ok(Some((
        table.part,
        String::from_utf8(xml.bytes()).expect("XML is UTF-8"),
    )))
}

fn cache_by_id(doc: &Document, package: &Package, id: u32) -> Result<LocalPivotCache> {
    let workbook = package.get(WORKBOOK)?;
    let mut links = workbook
        .child("pivotCaches")
        .into_iter()
        .flat_map(Element::elements)
        .filter(|node| cache_id(node) == Some(id));
    let link = links.next().ok_or("ピボットキャッシュがありません")?;
    if links.next().is_some() {
        return Err("ピボットキャッシュ番号が重複しています".into());
    }
    let rels = package.get(WORKBOOK_RELS)?;
    let part = cache_definition_part(link, &rels)?.ok_or("ピボットキャッシュがありません")?;
    resolve_local_cache(
        package,
        &doc.pivot_record_edits,
        &workbook,
        &rels,
        part,
        document_sheets(doc),
    )?
    .ok_or_else(|| "このピボットの元データ範囲を解決できません".into())
}

pub(crate) fn local_cache_for_table(
    doc: &Document,
    table: &PivotTableInfo,
) -> Result<LocalPivotCache> {
    let package = doc
        .package
        .as_deref()
        .ok_or("ピボットキャッシュがありません")?;
    let id = table.cache_id.ok_or("ピボットキャッシュがありません")?;
    cache_by_id(doc, package, id)
}

impl LocalPivotCache {
    pub(crate) fn editable_source_range(&self) -> Option<String> {
        self.refresh_enabled.then(|| {
            if !self.direct_range {
                return self.source.clone();
            }
            let (a, b, z, d) = self.area;
            format!("{}:{}", address(a, b), address(z, d))
        })
    }
    pub(crate) fn refresh_schedule(&self, doc: &Document) -> Result<bool> {
        if !self.refresh_enabled {
            return Err("このピボットキャッシュの更新は無効です".into());
        }
        Ok(doc.pivot_refresh_on_load.unwrap_or(self.refresh_on_load))
    }

    pub(crate) fn source_range_label(&self) -> String {
        let (r1, c1, r2, c2) = self.area;
        format!(
            "{}!{}:{}",
            self.sheet,
            crate::model::address(r1, c1),
            crate::model::address(r2, c2)
        )
    }

    pub(crate) fn source_selection(&self, doc: &Document) -> Result<(usize, PrintArea)> {
        let Content::Sheets(sheets) = &doc.content else {
            return Err("元データのシートがありません".into());
        };
        let index = sheets
            .iter()
            .position(|sheet| sheet.name == self.sheet)
            .ok_or("元データのシートがありません")?;
        if !sheets[index].visibility.visible() {
            return Err("元データのシートは非表示です".into());
        }
        Ok((index, self.area))
    }
}

pub(crate) enum PivotSourceRange {
    Cells(PrintArea),
    LastRow(u32),
    Name(String),
}

impl PivotSourceRange {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if let Some(area) = crate::model::range(text) {
            return Ok(Self::Cells(area));
        }
        if let Some(row) = crate::output_number::parse(text, 1_048_576) {
            return Ok(Self::LastRow(row as u32));
        }
        if let Some((None, name)) = crate::chart_names::candidate(text) {
            return Ok(Self::Name(name));
        }
        Err("元データの名前、A1:D20 のような範囲、または末尾行の番号を入力してください".into())
    }
}

impl From<PrintArea> for PivotSourceRange {
    fn from(area: PrintArea) -> Self {
        Self::Cells(area)
    }
}

pub(crate) fn prepare_source_range_change(
    doc: &Document,
    sheet: usize,
    cell: (u32, u32),
    requested: impl Into<PivotSourceRange>,
) -> Result<Option<refresh::RefreshPlan>> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let (id, cache) = selected_cache(doc, sheet, cell)?;
    if !cache.refresh_enabled {
        return Err("このピボットキャッシュの更新は無効です".into());
    }
    let requested = requested.into();
    let rebinding = matches!(&requested, PivotSourceRange::Name(_)) || !cache.direct_range;
    let (header, left, old_last, right) = cache.area;
    let mut staged = doc.clone();
    let package = doc.package.as_deref().unwrap();
    let mut definition = cache_xml(package, &doc.pivot_record_edits, &cache.part)?;
    let source = definition
        .child_mut("cacheSource")
        .and_then(|source| source.child_mut("worksheetSource"))
        .ok_or("ピボット元データがありません")?;
    let original_source = source.bytes();
    let (a, b, new_last, d) = match requested {
        PivotSourceRange::Name(name) => {
            source.remove_attribute("ref");
            source.set("name", &name);
            staged.pivot_record_edits.insert(
                cache.part.clone(),
                String::from_utf8(definition.bytes()).expect("XML is UTF-8"),
            );
            let resolved = cache_by_id(&staged, package, id)
                .map_err(|_| "同じ元データシートの範囲を返す名前を指定してください")?;
            if resolved.sheet != cache.sheet {
                return Err("同じ元データシートの範囲を返す名前を指定してください".into());
            }
            resolved.area
        }
        requested => {
            let area = match requested {
                PivotSourceRange::Cells(area) => {
                    source.remove_attribute("name");
                    source.set("sheet", &cache.sheet);
                    area
                }
                PivotSourceRange::LastRow(_) if !cache.direct_range => {
                    return Err("名前から独立した範囲に戻す場合は A1:D20 のように範囲全体を指定してください".into());
                }
                PivotSourceRange::LastRow(row) => (header, left, row, right),
                PivotSourceRange::Name(_) => unreachable!(),
            };
            let (a, b, z, d) = area;
            source.set("ref", &format!("{}:{}", address(a, b), address(z, d)));
            area
        }
    };
    if (a, b, d) != (header, left, right) || new_last <= header || new_last > 1_048_576 {
        return Err("元データ範囲の末尾行を変更してください。見出し行と列は固定です".into());
    }
    if new_last == old_last
        && (!rebinding
            || definition
                .child("cacheSource")
                .unwrap()
                .child("worksheetSource")
                .unwrap()
                .bytes()
                == original_source)
    {
        return Ok(None);
    }
    let xml = String::from_utf8(definition.bytes()).expect("XML is UTF-8");
    staged
        .pivot_record_edits
        .insert(cache.part.clone(), xml.clone());
    let removed = (cache.direct_range && new_last < old_last)
        .then(|| (new_last - header) as usize..(old_last - header) as usize);
    let mut plan =
        prepare_refresh_resized(&staged, &BTreeMap::from([(cache.part.clone(), removed)]))?;
    plan.parts.entry(cache.part).or_insert(xml);
    Ok(Some(plan))
}

pub(crate) fn source_selection(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
) -> Result<(usize, PrintArea)> {
    let (_, cache) = selected_cache(doc, sheet_index, cursor)?;
    cache.source_selection(doc)
}

fn document_sheets(doc: &Document) -> &[Sheet] {
    match &doc.content {
        Content::Sheets(sheets) => sheets,
        _ => &[],
    }
}

#[cfg(test)]
pub(crate) fn local_caches(package: &Package) -> Result<Vec<LocalPivotCache>> {
    local_caches_with_edits(package, &Default::default(), &[])
}

pub(crate) fn document_caches(doc: &Document) -> Result<Vec<LocalPivotCache>> {
    match doc.package.as_deref() {
        Some(package) => {
            local_caches_with_edits(package, &doc.pivot_record_edits, document_sheets(doc))
        }
        None => Ok(Vec::new()),
    }
}

#[derive(Default)]
pub(crate) struct PivotRangeEdits {
    pub parts: Vec<(String, Element)>,
    pub resized_caches: std::collections::BTreeMap<String, Option<std::ops::Range<usize>>>,
    pub named_sources: std::collections::BTreeMap<String, PrintArea>,
}

pub(crate) fn schedule_expanded_caches(
    doc: &mut Document,
    parts: &std::collections::BTreeMap<String, Option<std::ops::Range<usize>>>,
) -> Result<()> {
    let package = doc
        .package
        .as_deref()
        .ok_or("ピボットのパッケージがありません")?;
    for part in parts.keys() {
        let mut definition = cache_xml(package, &doc.pivot_record_edits, part)?;
        definition.set("refreshOnLoad", "1");
        doc.pivot_record_edits.insert(
            part.clone(),
            String::from_utf8(definition.bytes()).map_err(|error| error.to_string())?,
        );
    }
    Ok(())
}

pub(crate) fn validate_remapped_named_sources(
    doc: &Document,
    sheet: &str,
    expected: &std::collections::BTreeMap<String, PrintArea>,
) -> Result<()> {
    if expected.is_empty() {
        return Ok(());
    }
    let package = doc
        .package
        .as_deref()
        .ok_or("ピボットのパッケージがありません")?;
    let workbook = package.get(WORKBOOK)?;
    let rels = package.get(WORKBOOK_RELS)?;
    for (part, area) in expected {
        let cache = resolve_local_cache(
            package,
            &doc.pivot_record_edits,
            &workbook,
            &rels,
            part.clone(),
            document_sheets(doc),
        )?;
        if !cache.is_some_and(|cache| cache.sheet == sheet && cache.area == *area) {
            return Err("行列編集後の名前付きピボット元データが予定した範囲と一致しません".into());
        }
    }
    Ok(())
}

pub(crate) fn remap_sheet_ranges(
    doc: &Document,
    sheet: &Sheet,
    deleted_rows: Option<std::ops::Range<u32>>,
    remap: impl Fn(PrintArea, bool) -> Result<PrintArea>,
) -> Result<PivotRangeEdits> {
    let Some(package) = doc.package.as_deref() else {
        return Ok(PivotRangeEdits::default());
    };
    if !package
        .parts
        .keys()
        .any(|part| part.starts_with("xl/pivot"))
    {
        return Ok(PivotRangeEdits::default());
    }
    let workbook = package.get(WORKBOOK)?;
    let rels = package.get(WORKBOOK_RELS)?;
    let mut updates = PivotRangeEdits::default();
    let label = |(r, c, z, d)| {
        format!(
            "{}:{}",
            crate::model::address(r, c),
            crate::model::address(z, d)
        )
    };
    let mut seen = std::collections::BTreeSet::new();
    for link in workbook
        .child("pivotCaches")
        .into_iter()
        .flat_map(Element::elements)
    {
        let part =
            cache_definition_part(link, &rels)?.ok_or("ピボットキャッシュの参照が不正です")?;
        if !seen.insert(part.clone()) {
            continue;
        }
        let mut definition = cache_xml(package, &doc.pivot_record_edits, &part)?;
        let cache_type = definition
            .child("cacheSource")
            .and_then(|source| source.attr("type"))
            .map(str::trim);
        if cache_type == Some("external") {
            continue;
        }
        let cache = resolve_local_cache(
            package,
            &doc.pivot_record_edits,
            &workbook,
            &rels,
            part.clone(),
            document_sheets(doc),
        )?
        .ok_or("ピボットの元データを解決できないため行列編集できません")?;
        if cache.sheet != sheet.name {
            continue;
        }
        let next = remap(cache.area, true)?;
        let source = definition
            .child_mut("cacheSource")
            .and_then(|source| source.child_mut("worksheetSource"))
            .ok_or("ピボット元データがありません")?;
        let uses_name = source.attr("ref").is_none();
        if uses_name {
            updates.named_sources.insert(part.clone(), next);
        }
        if next != cache.area {
            if !uses_name {
                source.set("ref", &label(next));
            }
            let expanded = next.2 - next.0 > cache.area.2 - cache.area.0;
            if expanded {
                if !cache.refresh_enabled {
                    return Err("更新が無効なピボットの元データ範囲は拡張できません".into());
                }
                updates.resized_caches.insert(part.clone(), None);
            } else if next.2 - next.0 < cache.area.2 - cache.area.0 {
                let rows = deleted_rows
                    .as_ref()
                    .ok_or("ピボットの削除範囲がありません")?;
                let first = cache.area.0 + 1;
                let removed = (rows.start.max(first) - first) as usize
                    ..(rows.end.min(cache.area.2 + 1) - first) as usize;
                updates.resized_caches.insert(part.clone(), Some(removed));
            }
            if !uses_name {
                updates.parts.push((part, definition));
            }
        }
    }
    if let Some(sheet_part) = &sheet.source_part {
        for part in sheet_table_parts(package, sheet_part)? {
            let mut table = cache_xml(package, &doc.pivot_record_edits, &part)?;
            let location = table
                .child_mut("location")
                .ok_or("ピボットの出力範囲がありません")?;
            let area = location
                .attr("ref")
                .and_then(crate::model::range)
                .ok_or("ピボットの出力範囲が不正です")?;
            let next = remap(area, false)?;
            if next != area {
                location.set("ref", &label(next));
                updates.parts.push((part, table));
            }
        }
    }
    Ok(updates)
}

pub(crate) fn toggle_selected_schedule(
    doc: &Document,
    sheet: usize,
    cursor: (u32, u32),
) -> Result<(bool, std::collections::BTreeMap<String, String>)> {
    let (_, selected) = selected_cache(doc, sheet, cursor)?;
    if !selected.refresh_enabled {
        return Err("このピボットキャッシュの更新は無効です".into());
    }
    let package = doc
        .package
        .as_deref()
        .ok_or("ピボットキャッシュがありません")?;
    let pending = doc.pivot_refresh_on_load;
    let enabled = !pending.unwrap_or(selected.refresh_on_load);
    let selected_part = selected.part.clone();
    let caches = if pending.is_some() {
        document_caches(doc)?
    } else {
        vec![selected]
    };
    let mut edits = std::collections::BTreeMap::new();
    for cache in caches {
        let desired = if cache.part == selected_part {
            enabled
        } else {
            pending.unwrap_or(cache.refresh_on_load)
        };
        if desired != cache.refresh_on_load {
            let mut definition = cache_xml(package, &doc.pivot_record_edits, &cache.part)?;
            definition.set("refreshOnLoad", if desired { "1" } else { "0" });
            edits.insert(
                cache.part,
                String::from_utf8(definition.bytes()).expect("XML is UTF-8"),
            );
        }
    }
    Ok((enabled, edits))
}

fn style_xml(package: &Package, edits: &BTreeMap<String, String>) -> Result<Element> {
    cache_xml(package, edits, &super::xlsx::styles_part(package)?)
}

fn cache_xml(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    part: &str,
) -> Result<Element> {
    match edits.get(part) {
        Some(xml) => super::xml::parse(xml.as_bytes()),
        None => package.get(part),
    }
}

fn local_caches_with_edits(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    sheets: &[Sheet],
) -> Result<Vec<LocalPivotCache>> {
    let mut caches = resolved_local_caches(package, edits, sheets)?;
    caches.retain(|cache| cache.refresh_enabled);
    Ok(caches)
}

fn resolved_local_caches(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    sheets: &[Sheet],
) -> Result<Vec<LocalPivotCache>> {
    let workbook = package.get(WORKBOOK)?;
    let Some(caches) = workbook.child("pivotCaches") else {
        return Ok(Vec::new());
    };
    let rels = package.get(WORKBOOK_RELS)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut result = Vec::new();
    for cache in caches.elements().filter(|e| e.local() == "pivotCache") {
        let Some(part) = cache_definition_part(cache, &rels)? else {
            continue;
        };
        if !seen.insert(part.clone()) {
            continue;
        }
        if let Some(cache) = resolve_local_cache(package, edits, &workbook, &rels, part, sheets)? {
            result.push(cache);
        }
    }
    Ok(result)
}

fn resolve_local_cache(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    workbook: &Element,
    rels: &Element,
    part: String,
    sheets: &[Sheet],
) -> Result<Option<LocalPivotCache>> {
    let definition = cache_xml(package, edits, &part)?;
    if definition.local() != "pivotCacheDefinition" {
        return Ok(None);
    }
    let Some(source) = definition
        .child("cacheSource")
        .filter(|source| source.attr("type").map(str::trim) == Some("worksheet"))
        .and_then(|source| source.child("worksheetSource"))
    else {
        return Ok(None);
    };
    let scope = source.attr("sheet");
    let scope = if let Some(id) = source.attr("r:id") {
        let Some(linked) = worksheet_link_name(package, workbook, rels, &part, id) else {
            return Ok(None);
        };
        if scope.is_some_and(|scope| scope.to_lowercase() != linked.to_lowercase()) {
            return Ok(None);
        }
        Some(linked)
    } else {
        scope
    };
    let direct_range = source.attr("ref").is_some() && source.attr("name").is_none();
    Ok(
        local_source(package, edits, workbook, rels, source, scope, sheets).map(
            |(sheet, area, source)| LocalPivotCache {
                part,
                source,
                refresh_on_load: matches!(
                    definition.attr("refreshOnLoad").map(str::trim),
                    Some("1" | "true")
                ),
                refresh_enabled: !matches!(
                    definition.attr("enableRefresh").map(str::trim),
                    Some("0" | "false")
                ),
                direct_range,
                sheet: sheet.to_owned(),
                area,
            },
        ),
    )
}

fn worksheet_link_name<'a>(
    package: &Package,
    workbook: &'a Element,
    workbook_rels: &Element,
    cache_part: &str,
    id: &str,
) -> Option<&'a str> {
    let source_part = linked_worksheet_part(package, cache_part, id)?;
    let mut matching = super::xlsx::workbook_sheets(workbook).filter_map(|sheet| {
        let part = target(workbook_rels, WORKBOOK, sheet.attr("r:id")?, "/worksheet")?;
        (part == source_part).then(|| sheet.attr("name")).flatten()
    });
    let name = matching.next()?;
    matching.next().is_none().then_some(name)
}

pub(crate) fn linked_worksheet_part(
    package: &Package,
    cache_part: &str,
    id: &str,
) -> Option<String> {
    let cache_rels = package.get(&relpath(cache_part)).ok()?;
    target(&cache_rels, cache_part, id, "/worksheet")
}

fn local_source<'a>(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    workbook: &'a Element,
    workbook_rels: &Element,
    source: &'a Element,
    scope: Option<&str>,
    models: &[Sheet],
) -> Option<(&'a str, PrintArea, String)> {
    let names = || {
        super::xlsx::workbook_sheets(workbook)
            .enumerate()
            .filter_map(|(index, sheet)| Some((index, sheet.attr("name")?)))
    };
    match (source.attr("ref"), source.attr("name")) {
        (Some(reference), None) => {
            let reference = reference.trim();
            let requested = scope?.to_lowercase();
            let mut matches = names().filter(|(_, name)| name.to_lowercase() == requested);
            let (_, sheet) = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            Some((
                sheet,
                crate::model::range(reference)?,
                format!("{sheet}!{reference}"),
            ))
        }
        (None, Some(name)) => {
            let local_index = scope.and_then(|scope| {
                let scope = scope.to_lowercase();
                names()
                    .find(|(_, name)| name.to_lowercase() == scope)
                    .map(|(index, _)| index)
            });
            let mut requested = name.to_owned();
            let mut visited = std::collections::BTreeSet::new();
            let formula = loop {
                let folded = requested.to_lowercase();
                if visited.len() >= 32 || !visited.insert(folded.clone()) {
                    return None;
                }
                let definitions = || {
                    workbook
                        .child("definedNames")
                        .into_iter()
                        .flat_map(Element::elements)
                        .filter(|defined| {
                            defined.local() == "definedName"
                                && defined
                                    .attr("name")
                                    .is_some_and(|key| key.to_lowercase() == folded)
                        })
                };
                let mut local = definitions().filter(|defined| {
                    local_index.is_some_and(|index| {
                        defined
                            .attr("localSheetId")
                            .and_then(|id| id.trim().parse().ok())
                            == Some(index)
                    })
                });
                let mut global =
                    definitions().filter(|defined| defined.attr("localSheetId").is_none());
                let defined = if let Some(defined) = local.next() {
                    if local.next().is_some() {
                        return None;
                    }
                    Some(defined)
                } else {
                    let defined = global.next();
                    if global.next().is_some() {
                        return None;
                    }
                    defined
                };
                let Some(defined) = defined else {
                    let (sheet, area) =
                        table_source(package, edits, workbook_rels, workbook, &requested, scope)?;
                    return Some((sheet, area, name.to_owned()));
                };
                let formula = defined.text();
                let formula = formula.trim();
                let formula = formula.strip_prefix('=').unwrap_or(formula).trim();
                if formula.contains('!')
                    || super::xlsx::is_dynamic_cell_range_formula(formula)
                    || scope.is_some_and(|sheet| crate::model::range(formula).is_some()
                        || super::xlsx::spill_anchor(formula, sheet).is_some())
                {
                    break formula.to_owned();
                }
                let mut chars = formula.chars();
                if !chars
                    .next()
                    .is_some_and(|ch| ch.is_alphabetic() || matches!(ch, '_' | '\\'))
                    || !chars.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '.' | '\\'))
                {
                    return None;
                }
                requested = formula.to_owned();
            };
            let mut candidates = names().filter_map(|(index, sheet)| {
                if scope.is_some_and(|scope| scope.to_lowercase() != sheet.to_lowercase()) {
                    return None;
                }
                if let Some(model) = models.iter().find(|model| model.name == sheet)
                    && let Some(area) = super::xlsx::resolve_dynamic_cell_range(
                        model,
                        models,
                        &formula,
                        workbook.child("definedNames").map(|names| (names, index)),
                    )
                {
                    return Some((sheet, area, name.to_owned()));
                }
                let reference = super::xlsx::local_print_reference(formula.trim(), sheet)?;
                // A relative name needs an evaluation origin and is not a fixed source.
                let absolute = |cell: &str| {
                    cell.strip_prefix('$')
                        .and_then(|cell| cell.split_once('$'))
                        .is_some_and(|(column, row)| {
                            !column.is_empty()
                                && column.bytes().all(|byte| byte.is_ascii_alphabetic())
                                && !row.is_empty()
                                && row.bytes().all(|byte| byte.is_ascii_digit())
                        })
                };
                if !reference.split(':').all(absolute) {
                    return None;
                }
                Some((sheet, crate::model::range(reference)?, name.to_owned()))
            });
            let source = candidates.next()?;
            candidates.next().is_none().then_some(source)
        }
        _ => None,
    }
}

/// Header and records, excluding totals. Keep the range after the last
/// condition is cleared, without marking any row as filtered or hidden.
pub(crate) fn aggregate_regions(doc: &Document, sheet: &Sheet) -> Vec<PrintArea> {
    let mut regions = Vec::new();
    if let Some(xml) = &sheet.pending_auto_filter
        && let Ok(filter) = super::xml::parse(xml.as_bytes())
        && let Some(area) = filter.attr("ref").and_then(crate::model::range)
    {
        regions.push(area);
    }
    if let (Some(package), Some(part)) = (&doc.package, &sheet.source_part)
        && let Ok(root) = package.get(part)
    {
        if regions.is_empty()
            && let Some(filter) = root.child("autoFilter")
            && let Some(area) = filter.attr("ref").and_then(crate::model::range)
        {
            regions.push(area);
        }
        if root.child("tableParts").is_some()
            && let Ok(tables) = worksheet_tables(package, part, &doc.pivot_record_edits)
        {
            regions.extend(tables.iter().filter_map(|(_, table)| table_source_area(table)));
        }
    }
    regions
}

fn table_source_area(table: &Element) -> Option<PrintArea> {
    if table.local() != "table"
        || table.attr("headerRowCount").is_some_and(|v| v.trim().parse::<u32>() != Ok(1))
    {
        return None;
    }
    let mut area = crate::model::range(table.attr("ref")?)?;
    let totals = table.attr("totalsRowCount").unwrap_or("0").trim().parse::<u32>().ok()?;
    area.2 = area.2.checked_sub(totals)?;
    (area.2 > area.0).then_some(area)
}

fn table_source<'a>(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    workbook_rels: &Element,
    workbook: &'a Element,
    name: &str,
    scope: Option<&str>,
) -> Option<(&'a str, PrintArea)> {
    let folded = name.to_lowercase();
    let mut found = None;
    for sheet in super::xlsx::workbook_sheets(workbook) {
        let Some(sheet_name) = sheet.attr("name") else {
            continue;
        };
        if scope.is_some_and(|scope| scope.to_lowercase() != sheet_name.to_lowercase()) {
            continue;
        }
        let Some(part) = sheet
            .attr("r:id")
            .and_then(|id| target(workbook_rels, WORKBOOK, id, "/worksheet"))
        else {
            continue;
        };
        for (_, table) in worksheet_tables(package, &part, edits).ok()? {
            if table.local() != "table"
                || !["name", "displayName"].iter().any(|attr| {
                    table
                        .attr(attr)
                        .is_some_and(|value| value.to_lowercase() == folded)
                })
            {
                continue;
            }
            if found.is_some() {
                return None;
            }
            let area = table_source_area(&table)?;
            found = Some((sheet_name, area));
        }
    }
    found
}

fn target(rels: &Element, base: &str, id: &str, kind: &str) -> Option<String> {
    let link = rels.elements().find(|link| link.attr("Id") == Some(id))?;
    if link.attr("TargetMode") == Some("External") || !link.attr("Type")?.ends_with(kind) {
        return None;
    }
    resolve_part(base, link.attr("Target")?).ok()
}

pub(crate) fn worksheet_tables(
    package: &Package,
    part: &str,
    edits: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<(String, Element)>> {
    let xml = package.get(part)?;
    let Some(tables) = xml.child("tableParts") else {
        return Ok(Vec::new());
    };
    let rels = package.get(&relpath(part))?;
    tables
        .elements()
        .filter(|entry| entry.local() == "tablePart")
        .map(|entry| {
            let path = entry
                .attr("r:id")
                .and_then(|id| target(&rels, part, id, "/table"))
                .ok_or("テーブルの参照が不正です")?;
            let table = if let Some(xml) = edits.get(&path) {
                super::xml::parse(xml.as_bytes())?
            } else {
                package.get(&path)?
            };
            Ok((path, table))
        })
        .collect()
}

#[derive(Clone, Copy)]
enum ValueComparison {
    Equal,
    NotEqual,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
}

impl ValueComparison {
    fn from_xml(operator: &str) -> Option<Self> {
        Some(match operator {
            "equal" => Self::Equal,
            "notEqual" => Self::NotEqual,
            "greaterThan" => Self::Greater,
            "greaterThanOrEqual" => Self::GreaterOrEqual,
            "lessThan" => Self::Less,
            "lessThanOrEqual" => Self::LessOrEqual,
            _ => return None,
        })
    }

    fn matches<T: PartialOrd>(self, value: T, threshold: T) -> bool {
        match self {
            Self::Equal => value == threshold,
            Self::NotEqual => value != threshold,
            Self::Greater => value > threshold,
            Self::GreaterOrEqual => value >= threshold,
            Self::Less => value < threshold,
            Self::LessOrEqual => value <= threshold,
        }
    }
}

enum TableFilter {
    Values {
        blank: bool,
        values: std::collections::HashSet<String>,
        dates: Vec<std::ops::Range<f64>>,
    },
    Custom {
        all: bool,
        comparisons: Vec<TableComparison>,
    },
}

fn date_group_range(
    group: &Element,
    system: crate::date_format::DateSystem,
) -> Option<std::ops::Range<f64>> {
    use chrono::{Months, NaiveDate};

    let fields = ["year", "month", "day", "hour", "minute", "second"];
    let depth = fields
        .iter()
        .position(|&field| group.attr("dateTimeGrouping") == Some(field))?;
    let mut parts = [0, 1, 1, 0, 0, 0];
    for (i, &field) in fields[..=depth].iter().enumerate() {
        parts[i] = group.attr(field)?.parse::<u32>().ok()?;
    }
    let [year, month, day, hour, minute, second] = parts;
    if !(1900..=9999).contains(&year) || hour >= 24 || minute >= 60 || second >= 60 {
        return None;
    }
    let leap_day = (year, month, day) == (1900, 2, 29);
    let excel_1900 = system == crate::date_format::DateSystem::Excel1900;
    if leap_day && !excel_1900 {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(year as i32, month, if leap_day { 28 } else { day })?;
    let (midnight, _) =
        crate::date_format::iso_cell_in(&date.format("%Y-%m-%d").to_string(), system)?;
    let start =
        midnight + f64::from(leap_day) + f64::from(hour * 3600 + minute * 60 + second) / 86400.;
    let end = match depth {
        0 | 1 => {
            let next = date.checked_add_months(Months::new(if depth == 0 { 12 } else { 1 }))?;
            let fake_leap_day = excel_1900 && year == 1900 && (depth == 0 || month == 2);
            start + (next - date).num_days() as f64 + f64::from(fake_leap_day)
        }
        _ => {
            let width = [86400, 3600, 60, 1][depth - 2];
            midnight
                + f64::from(leap_day)
                + f64::from(hour * 3600 + minute * 60 + second + width) / 86400.
        }
    };
    Some(start..end)
}

enum TableComparison {
    Blank { negate: bool },
    Number(ValueComparison, f64),
    Text { pattern: regex::Regex, negate: bool },
    OrderedText(ValueComparison, String),
    Months(std::ops::RangeInclusive<u32>),
    DateRange(std::ops::Range<f64>),
}

impl TableComparison {
    fn matches(&self, input: &str, format: &str, system: crate::date_format::DateSystem) -> bool {
        let date_serial = || {
            let serial = input.parse::<f64>().ok()?;
            crate::number_format::is_calendar_number(serial, format).then_some(serial)
        };
        match self {
            Self::Blank { negate } => matches!(input, "" | "'") != *negate,
            Self::Number(operator, threshold) => input
                .parse::<f64>()
                .is_ok_and(|value| value.is_finite() && operator.matches(value, *threshold)),
            Self::DateRange(range) => date_serial().is_some_and(|serial| range.contains(&serial)),
            Self::Months(months) => date_serial()
                .and_then(|serial| crate::date_format::serial_month(serial, system))
                .is_some_and(|month| months.contains(&month)),
            Self::Text { .. } | Self::OrderedText(..) => {
                let text = if let Some(text) = input.strip_prefix('\'') {
                    text
                } else if input.starts_with(['=', '#'])
                    || input.eq_ignore_ascii_case("TRUE")
                    || input.eq_ignore_ascii_case("FALSE")
                    || input.parse::<f64>().is_ok()
                {
                    return false;
                } else {
                    input
                };
                if text.is_empty() {
                    return false;
                }
                match self {
                    Self::Text { pattern, negate } => {
                        use unicode_normalization::UnicodeNormalization;
                        pattern.is_match(&text.nfc().collect::<String>()) != *negate
                    }
                    Self::OrderedText(operator, threshold) => operator
                        .matches(refresh::ordered_caption(text).as_str(), threshold.as_str()),
                    _ => unreachable!(),
                }
            }
        }
    }
}

fn dynamic_filter_comparisons(
    filter: &Element,
    system: crate::date_format::DateSystem,
) -> Option<Vec<TableComparison>> {
    let kind = filter.attr("type")?;
    if let Some(month) = kind
        .strip_prefix('M')
        .and_then(|month| month.parse::<u32>().ok())
        && (1..=12).contains(&month)
    {
        return Some(vec![TableComparison::Months(month..=month)]);
    }
    if let Some(quarter) = kind
        .strip_prefix('Q')
        .and_then(|quarter| quarter.parse::<u32>().ok())
        && (1..=4).contains(&quarter)
    {
        let last = quarter * 3;
        return Some(vec![TableComparison::Months(last - 2..=last)]);
    }
    let number = |attribute| {
        let value = filter.attr(attribute)?.parse::<f64>().ok()?;
        value.is_finite().then_some(value)
    };
    let average = match kind {
        "aboveAverage" => Some(ValueComparison::Greater),
        "belowAverage" => Some(ValueComparison::Less),
        _ => None,
    };
    if let Some(operator) = average {
        return Some(vec![TableComparison::Number(operator, number("val")?)]);
    }
    if !matches!(
        kind,
        "yesterday"
            | "today"
            | "tomorrow"
            | "lastWeek"
            | "thisWeek"
            | "nextWeek"
            | "lastMonth"
            | "thisMonth"
            | "nextMonth"
            | "lastQuarter"
            | "thisQuarter"
            | "nextQuarter"
            | "lastYear"
            | "thisYear"
            | "nextYear"
            | "yearToDate"
    ) {
        return None;
    }
    let boundary = |numeric, iso| {
        if filter.attr(numeric).is_some() {
            number(numeric)
        } else {
            crate::date_format::iso_cell_in(filter.attr(iso)?, system).map(|(serial, _)| serial)
        }
    };
    let start = boundary("val", "valIso")?;
    let end = boundary("maxVal", "maxValIso")?;
    (start < end).then(|| vec![TableComparison::DateRange(start..end)])
}

fn table_filters(
    filter: &Element,
    bounds: (u32, u32, u32, u32),
    system: crate::date_format::DateSystem,
) -> Option<Vec<(u32, TableFilter)>> {
    let (top, left, bottom, right) = bounds;
    if filter.attr("ref").and_then(crate::model::range) != Some(bounds) || top >= bottom {
        return None;
    }
    filter
        .elements()
        // A column can be present solely to control its dropdown button.
        .filter(|node| node.local() == "filterColumn" && node.elements().next().is_some())
        .map(|node| {
            let column = left.checked_add(node.attr("colId")?.parse().ok()?)?;
            let mut conditions = node.elements();
            let list = conditions.next()?;
            if column > right || conditions.next().is_some() {
                return None;
            }
            let condition = match list.local() {
                "filters" => {
                    let mut values = std::collections::HashSet::new();
                    let mut dates = Vec::new();
                    for entry in list.elements() {
                        match entry.local() {
                            "filter" => {
                                values.insert(refresh::ordered_caption(&cache_text(
                                    entry.attr("val")?,
                                )));
                            }
                            "dateGroupItem" => dates.push(date_group_range(entry, system)?),
                            _ => return None,
                        }
                    }
                    TableFilter::Values {
                        blank: matches!(list.attr("blank"), Some("1" | "true")),
                        values,
                        dates,
                    }
                }
                "dynamicFilter" => TableFilter::Custom {
                    all: true,
                    comparisons: dynamic_filter_comparisons(list, system)?,
                },
                "top10" => {
                    let operator = match list.attr("top") {
                        None | Some("1" | "true") => ValueComparison::GreaterOrEqual,
                        Some("0" | "false") => ValueComparison::LessOrEqual,
                        _ => return None,
                    };
                    let threshold = list.attr("filterVal")?.parse::<f64>().ok()?;
                    if !threshold.is_finite() {
                        return None;
                    }
                    TableFilter::Custom {
                        all: true,
                        comparisons: vec![TableComparison::Number(operator, threshold)],
                    }
                }
                "customFilters" => {
                    let comparisons = list
                        .elements()
                        .map(|entry| {
                            if entry.local() != "customFilter" {
                                return None;
                            }
                            let operator = ValueComparison::from_xml(
                                entry.attr("operator").unwrap_or("equal"),
                            )?;
                            let value = cache_text(entry.attr("val")?);
                            if let Ok(number) = value.parse::<f64>() {
                                return number
                                    .is_finite()
                                    .then_some(TableComparison::Number(operator, number));
                            }
                            if value.is_empty() {
                                return match operator {
                                    ValueComparison::Equal => {
                                        Some(TableComparison::Blank { negate: false })
                                    }
                                    ValueComparison::NotEqual => {
                                        Some(TableComparison::Blank { negate: true })
                                    }
                                    _ => None,
                                };
                            }
                            Some(match operator {
                                ValueComparison::Equal | ValueComparison::NotEqual => {
                                    TableComparison::Text {
                                        pattern: refresh::caption_pattern(&value)?,
                                        negate: matches!(operator, ValueComparison::NotEqual),
                                    }
                                }
                                _ => TableComparison::OrderedText(
                                    operator,
                                    refresh::ordered_caption(&value),
                                ),
                            })
                        })
                        .collect::<Option<Vec<_>>>()?;
                    if !(1..=2).contains(&comparisons.len()) {
                        return None;
                    }
                    TableFilter::Custom {
                        all: matches!(list.attr("and"), Some("1" | "true")),
                        comparisons,
                    }
                }
                _ => return None,
            };
            Some((column, condition))
        })
        .collect()
}

fn cached_filter_literal(
    formula: &str,
    system: crate::date_format::DateSystem,
    engine: &mut Option<ironcalc_base::Model>,
) -> Option<String> {
    let expression = formula.strip_prefix('=')?.trim();
    let mut value = expression;
    // Only scalar literals are accepted below. Any remaining operators
    // or unbalanced parentheses make that parse fail.
    while let Some(inner) = value
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
    {
        value = inner.trim();
    }
    if value.eq_ignore_ascii_case("TRUE") || value.eq_ignore_ascii_case("FALSE") {
        return Some(value.to_ascii_uppercase());
    }
    if value.starts_with('#') {
        let error = value.to_ascii_uppercase();
        if ironcalc_base::expressions::token::is_english_error_string(&error) {
            return Some(error);
        }
    }
    if let Some(text) = value
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
    {
        let mut literal = String::from("'");
        let mut chars = text.chars();
        while let Some(ch) = chars.next() {
            if ch == '"' && chars.next() != Some('"') {
                return evaluate_filter_expression(expression, system, engine);
            }
            literal.push(ch);
        }
        return Some(literal);
    }
    value
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .map(|number| number.to_string())
        .or_else(|| evaluate_filter_expression(expression, system, engine))
}

fn evaluate_filter_expression(
    value: &str,
    system: crate::date_format::DateSystem,
    engine: &mut Option<ironcalc_base::Model>,
) -> Option<String> {
    use ironcalc_base::cell::CellValue;
    use ironcalc_base::expressions::{
        parser::{Node, new_parser_english},
        types::CellReferenceRC,
    };
    use ironcalc_base::types::CellType;

    // Keep the parser's recursion and evaluation work bounded for imported cells.
    if value.len() > 256 {
        return None;
    }
    fn scalar(node: &Node) -> bool {
        match node {
            Node::NumberKind(_)
            | Node::ErrorKind(_)
            | Node::StringKind(_)
            | Node::BooleanKind(_) => true,
            Node::UnaryKind { right, .. } => scalar(right),
            Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. }
            | Node::OpPowerKind { left, right }
            | Node::OpConcatenateKind { left, right }
            | Node::CompareKind { left, right, .. } => scalar(left) && scalar(right),
            Node::FunctionKind { kind, args } => {
                matches!(
                    kind.to_xlsx_string().as_str(),
                    "ABS"
                        | "ROUND"
                        | "TRUE"
                        | "FALSE"
                        | "NA"
                        | "IF"
                        | "LEN"
                        | "SUM"
                        | "MIN"
                        | "MAX"
                        | "DATE"
                        | "YEAR"
                        | "MONTH"
                        | "DAY"
                        | "TIME"
                        | "HOUR"
                        | "MINUTE"
                        | "SECOND"
                        | "EDATE"
                        | "EOMONTH"
                        | "DATEVALUE"
                        | "TIMEVALUE"
                        | "TEXT"
                        | "CONCATENATE"
                        | "LEFT"
                        | "MID"
                        | "RIGHT"
                        | "TRIM"
                        | "_xlfn.UNICODE"
                        | "_xlfn.UNICHAR"
                ) && args.iter().all(scalar)
            }
            _ => false,
        }
    }
    let mut parser = new_parser_english(vec!["Sheet1".into()], Vec::new(), Default::default());
    let context = CellReferenceRC {
        sheet: "Sheet1".into(),
        row: 1,
        column: 1,
    };
    if !scalar(&parser.parse(value, &context)) {
        return None;
    }
    if engine.is_none() {
        *engine = ironcalc_base::Model::new_empty("Wxele", "en", "System", "en").ok();
    }
    let engine = engine.as_mut()?;
    let is_1904 = system == crate::date_format::DateSystem::Excel1904;
    engine.set_date_system_1904(is_1904);
    engine.set_text_number_formatter(if is_1904 {
        crate::number_format::date_for_text_1904
    } else {
        crate::number_format::date_for_text
    });
    engine.set_user_input(0, 1, 1, format!("={value}")).ok()?;
    engine.evaluate();
    match engine.get_cell_value_by_index(0, 1, 1).ok()? {
        CellValue::String(error)
            if matches!(engine.get_cell_type(0, 1, 1), Ok(CellType::ErrorValue)) =>
        {
            Some(error)
        }
        CellValue::String(text) => Some(format!("'{text}")),
        CellValue::Boolean(value) => Some(if value { "TRUE" } else { "FALSE" }.into()),
        CellValue::Number(number) if number.is_finite() => Some(number.to_string()),
        _ => None,
    }
}

#[derive(Default)]
struct FilterConstants<'a> {
    sheets: std::collections::HashMap<String, &'a Sheet>,
    values: std::collections::HashMap<(crate::date_format::DateSystem, &'a str), Option<String>>,
    engine: Option<ironcalc_base::Model<'static>>,
}

fn saved_filter_input<'a>(sheet: &'a Sheet, cell: &'a Cell) -> Option<&'a str> {
    match cell
        .source_address
        .as_deref()
        .and_then(|address| sheet.saved_formula_filter_values.get(address))
    {
        Some(value) => value.as_deref(),
        None => cell.original_input.as_deref(),
    }
}

fn saved_filter_reference(
    cell: &Cell,
    position: (u32, u32),
) -> Option<(Option<String>, (u32, u32))> {
    use crate::model::parse_address;

    // Interpret the original reference against cells still at their saved positions.
    if parse_address(cell.source_address.as_deref()?)? != position {
        return None;
    }
    let reference = cell.original_input.as_deref()?.strip_prefix('=')?.trim();
    let (sheet_name, reference) = match reference.rsplit_once('!') {
        Some((scope, reference)) => {
            let name = scope
                .strip_prefix('\'')
                .and_then(|name| name.strip_suffix('\''))
                .unwrap_or(scope)
                .replace("''", "'");
            if name.contains(['[', ']', ':']) {
                return None;
            }
            (Some(name.to_lowercase()), reference)
        }
        None => (None, reference),
    };
    let reference = reference.strip_prefix('$').unwrap_or(reference);
    let split = reference.find(|ch: char| !ch.is_ascii_alphabetic())?;
    let (letters, digits) = reference.split_at(split);
    let digits = digits.strip_prefix('$').unwrap_or(digits);
    if !digits.bytes().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    Some((sheet_name, parse_address(&format!("{letters}{digits}"))?))
}

impl<'a> FilterConstants<'a> {
    fn saved_value(&mut self, sheet: &'a Sheet, row: u32, column: u32) -> Option<&str> {
        let mut source_sheet = sheet;
        let mut position = (row, column);
        let mut cell = sheet.cell(row, column)?;
        // Bound work per filtered cell, including circular references.
        for depth in 0..32 {
            if let Some(value) =
                saved_filter_input(source_sheet, cell).filter(|value| !value.starts_with('='))
            {
                return Some(if value.is_empty() && depth != 0 {
                    "0"
                } else {
                    value
                });
            }
            if let Some((scope, target)) = saved_filter_reference(cell, position) {
                if let Some(scope) = scope {
                    source_sheet = *self.sheets.get(&scope)?;
                }
                let Some(referenced) = source_sheet.cell(target.0, target.1) else {
                    // A reference to an absent cell evaluates to numeric zero.
                    return (cell.original_input.as_deref() == Some(cell.input.as_str()))
                        .then_some("0");
                };
                if referenced
                    .source_address
                    .as_deref()
                    .and_then(crate::model::parse_address)
                    != Some(target)
                {
                    return None;
                }
                (position, cell) = (target, referenced);
                continue;
            }
            // Scalar constants are independent of filter visibility.
            let formula = cell
                .original_input
                .as_deref()
                .filter(|input| input.starts_with('='))?;
            return self
                .values
                .entry((source_sheet.date_system, formula))
                .or_insert_with(|| {
                    cached_filter_literal(formula, source_sheet.date_system, &mut self.engine)
                })
                .as_deref();
        }
        None
    }
}

impl TableFilter {
    fn matches_saved_value<'a>(
        &self,
        sheet: &'a Sheet,
        row: u32,
        column: u32,
        constants: &mut FilterConstants<'a>,
    ) -> bool {
        let cell = sheet.cell(row, column);
        let input = if cell.is_some() {
            let Some(input) = constants.saved_value(sheet, row, column) else {
                return false;
            };
            input
        } else {
            ""
        };
        let format = cell
            .and_then(|cell| cell.original_style.as_ref())
            .map_or("General", |style| style.number_format.as_str());
        self.matches_input(sheet, input, format)
    }

    fn matches_current_value(&self, sheet: &Sheet, row: u32, column: u32) -> bool {
        let Some(cell) = sheet.cell(row, column) else {
            return self.matches_input(sheet, "", "General");
        };
        let value = if cell.input.starts_with('=') { &cell.value } else { &cell.input };
        self.matches_input(sheet, value, &cell.style.number_format)
    }

    fn matches_input(&self, sheet: &Sheet, input: &str, format: &str) -> bool {
        match self {
            Self::Values {
                blank,
                values,
                dates,
            } => {
                if !dates.is_empty()
                    && input.parse::<f64>().is_ok_and(|serial| {
                        dates.iter().any(|date| date.contains(&serial))
                            && crate::number_format::is_calendar_number(serial, format)
                    })
                {
                    return true;
                }
                // XLSX import escapes literal text that the formula engine would parse.
                let text = input.strip_prefix('\'').unwrap_or(input);
                if text.is_empty() {
                    return *blank;
                }
                let display = if format.eq_ignore_ascii_case("General")
                    || matches!(input, "TRUE" | "FALSE")
                    || input.starts_with('#')
                {
                    std::borrow::Cow::Borrowed(text)
                } else if input.parse::<f64>().is_ok_and(f64::is_finite) {
                    crate::number_format::numeric_in(input, format, sheet.date_system).into()
                } else {
                    crate::number_format::text(text, format).into()
                };
                values.contains(&refresh::ordered_caption(&display))
            }
            Self::Custom { all, comparisons } => {
                if *all {
                    comparisons
                        .iter()
                        .all(|comparison| comparison.matches(input, format, sheet.date_system))
                } else {
                    comparisons
                        .iter()
                        .any(|comparison| comparison.matches(input, format, sheet.date_system))
                }
            }
        }
    }
}

pub(crate) fn has_filter_conditions(filter: &Element) -> bool {
    filter
        .elements()
        .filter(|column| column.local() == "filterColumn")
        .flat_map(Element::elements)
        .any(|condition| {
            matches!(
                condition.local(),
                "filters"
                    | "customFilters"
                    | "dynamicFilter"
                    | "top10"
                    | "colorFilter"
                    | "iconFilter"
            )
        })
}

/// The worksheet range survives clearing filter criteria. Calculation caches
/// only track active conditions and cannot supply this boundary for editing.
pub(crate) fn worksheet_filter_range(doc: &Document, sheet: &Sheet) -> Result<Option<PrintArea>> {
    let bounds = |filter: &Element| {
        filter.attr("ref").and_then(crate::model::range)
            .ok_or_else(|| "オートフィルターの範囲が不正です".to_owned())
    };
    if let Some(xml) = &sheet.pending_auto_filter {
        return bounds(&super::xml::parse(xml.as_bytes())?).map(Some);
    }
    let Some((package, part)) = doc.package.as_ref().zip(sheet.source_part.as_ref()) else {
        return Ok(None);
    };
    package.get(part)?.child_ns("autoFilter", super::xlsx::NS).map(bounds).transpose()
}

// Keep the dropdowns, filter range, sort order and extension metadata intact.
pub(crate) fn clear_filter_conditions(root: &mut Element) {
    let ns = super::xlsx::NS;
    if let Some(props) = root.child_ns_mut("sheetPr", ns) {
        props.remove_attribute("filterMode");
    }
    if let Some(filter) = root.child_ns_mut("autoFilter", ns) {
        for column in filter.elements_mut().filter(|e| e.local() == "filterColumn") {
            for condition in ["filters", "customFilters", "dynamicFilter", "top10", "colorFilter", "iconFilter"] {
                column.remove_ns(condition, ns);
            }
        }
    }
}

pub(crate) fn clear_saved_filters(doc: &mut Document, index: usize) -> Result<usize> {
    let Content::Sheets(sheets) = &mut doc.content else { return Err("シートがありません".into()) };
    let sheet = &mut sheets[index];
    if doc.read_only || (sheet.cells_protected() && !sheet.allow_auto_filter) {
        return Err("保護されたシートの絞り込みは解除できません".into());
    }
    let has_conditions = |root: &Element| -> Result<bool> {
        let Some(filter) = root.child_ns("autoFilter", super::xlsx::NS) else { return Ok(false) };
        if !filter.elements().any(|c| c.local() == "filterColumn" && c.elements().next().is_some()) {
            return Ok(false);
        }
        let supported = filter.attr("ref").and_then(crate::model::range)
            .and_then(|bounds| table_filters(filter, bounds, sheet.date_system));
        if supported.is_none_or(|conditions| conditions.is_empty()) {
            return Err("手動で非表示にした行と区別できない絞り込み条件があります".into());
        }
        Ok(true)
    };
    let (worksheet_filter, tables) = match (doc.package.as_deref(), sheet.source_part.as_deref()) {
        (Some(package), Some(part)) => (
            sheet.pending_auto_filter.is_some() || has_conditions(&package.get(part)?)?,
            worksheet_tables(package, part, &doc.pivot_record_edits)?,
        ),
        (_, None) if sheet.pending_auto_filter.is_some() => (true, Vec::new()),
        _ => return Err("元のブックがありません".into()),
    };
    let mut edits = Vec::new();
    for (path, mut table) in tables {
        if has_conditions(&table)? {
            clear_filter_conditions(&mut table);
            edits.push((path, String::from_utf8(table.bytes()).map_err(|e| e.to_string())?));
        }
    }
    if !worksheet_filter && edits.is_empty() {
        return Err("解除する絞り込み条件がありません".into());
    }
    // Never expand collapsed outline groups as a side effect of clearing a filter.
    let before = sheet.hidden_rows.len();
    sheet.hidden_rows.retain(|r| !sheet.filtered_print_rows.contains(r)
        || sheet.individually_hidden_outline_rows.contains(r)
        || sheet.row_outline_levels.get(r).is_some_and(|level| *level > 0));
    let restored = before - sheet.hidden_rows.len();
    sheet.clear_saved_filter = true;
    doc.pivot_record_edits.extend(edits);
    doc.recalculate();
    Ok(restored)
}

pub(crate) fn calculation_tables(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    sheets: &[Sheet],
) -> (
    std::collections::HashMap<String, ironcalc_base::types::Table>,
    std::collections::HashMap<(u32, i32), bool>,
    Vec<(usize, crate::model::PrintArea)>,
) {
    use ironcalc_base::types::{Table, TableColumn};
    let mut bodies = Vec::new();
    let mut result = std::collections::HashMap::new();
    let mut filtered_rows = std::collections::HashMap::new();
    let mut constants = FilterConstants::default();
    // Saved formulas refer to workbook names at the time the filter was saved.
    if let (Ok(book), Ok(rels)) = (package.get(WORKBOOK), package.get(WORKBOOK_RELS)) {
        let by_part: std::collections::HashMap<_, _> = sheets
            .iter()
            .filter_map(|sheet| Some((sheet.source_part.as_deref()?, sheet)))
            .collect();
        for entry in super::xlsx::workbook_sheets(&book) {
            if let (Some(name), Some(id)) = (entry.attr("name"), entry.attr("r:id"))
                && let Some(part) = target(&rels, WORKBOOK, id, "/worksheet")
                && let Some(&sheet) = by_part.get(part.as_str())
            {
                constants.sheets.insert(name.to_lowercase(), sheet);
            }
        }
    }
    for (sheet_index, sheet) in sheets.iter().enumerate() {
        let mut classify_rows = |filter: &Element, bounds, headers| {
            let active = has_filter_conditions(filter);
            if active {
                let (top, _, bottom, _) = bounds;
                let filters = (headers == 1)
                    .then(|| table_filters(filter, bounds, sheet.date_system))
                    .flatten();
                if let Some(first) = u32::checked_add(top, headers).filter(|&first| first <= bottom)
                {
                    // Exclude both the header and any table totals from the data body.
                    bodies.push((sheet_index, (first, bounds.1, bottom, bounds.3)));
                    for &row in sheet.hidden_rows.range(first..=bottom) {
                        let filtered = !filters.as_ref().is_some_and(|filters| {
                            !filters.is_empty()
                                && filters.iter().all(|(column, filter)| {
                                    filter.matches_saved_value(sheet, row, *column, &mut constants)
                                })
                        });
                        let key = (sheet_index as u32, row as i32);
                        filtered_rows
                            .entry(key)
                            .and_modify(|excluded| *excluded |= filtered)
                            .or_insert(filtered);
                    }
                }
            }
            active
        };
        if !sheet.clear_saved_filter
            && let Some(xml) = sheet.pending_auto_filter.as_ref()
            && let Ok(filter) = super::xml::parse(xml.as_bytes())
            && let Some(bounds) = filter.attr("ref").and_then(crate::model::range)
        {
            classify_rows(&filter, bounds, 1);
        }
        let Some(part) = sheet.source_part.as_deref() else { continue };
        if !sheet.clear_saved_filter && sheet.pending_auto_filter.is_none()
            && !sheet.hidden_rows.is_empty()
            && let Ok(worksheet) = package.get(part)
            && let Some(filter) = worksheet.child("autoFilter")
            && let Some(bounds) = filter.attr("ref").and_then(crate::model::range)
        {
            classify_rows(filter, bounds, 1);
        }
        if !package.get(&relpath(part)).is_ok_and(|relationships| {
            relationships.elements().any(|relation| {
                relation
                    .attr("Type")
                    .is_some_and(|kind| kind.ends_with("/table"))
            })
        }) {
            continue;
        }
        let Ok(tables) = worksheet_tables(package, part, edits) else {
            continue;
        };
        for (_, xml) in tables {
            let Some(name) = xml.attr("displayName").or_else(|| xml.attr("name")) else {
                continue;
            };
            let Some((top, left, bottom, right)) = xml.attr("ref").and_then(crate::model::range)
            else {
                continue;
            };
            let header = xml
                .attr("headerRowCount")
                .map_or(Some(1), |count| count.trim().parse::<u32>().ok());
            let totals = xml
                .attr("totalsRowCount")
                .map_or(Some(0), |count| count.trim().parse::<u32>().ok());
            let (Some(header), Some(totals)) = (header, totals) else {
                continue;
            };
            if header.saturating_add(totals) > bottom - top {
                continue;
            }
            let columns = xml
                .child("tableColumns")
                .into_iter()
                .flat_map(Element::elements)
                .filter(|column| column.local() == "tableColumn")
                .map(|column| {
                    Some(TableColumn {
                        id: column.attr("id")?.parse().ok()?,
                        name: column.attr("name")?.to_owned(),
                        ..Default::default()
                    })
                })
                .collect::<Option<Vec<_>>>();
            let Some(columns) =
                columns.filter(|columns| columns.len() == (right - left + 1) as usize)
            else {
                continue;
            };
            let has_filters = xml.child("autoFilter").is_some_and(|filter| {
                classify_rows(filter, (top, left, bottom - totals, right), header)
            });
            result.insert(
                name.to_owned(),
                Table {
                    name: name.to_owned(),
                    display_name: name.to_owned(),
                    sheet_name: sheet.name.clone(),
                    reference: format!(
                        "{}:{}",
                        crate::model::address(top, left),
                        crate::model::address(bottom, right)
                    ),
                    totals_row_count: totals,
                    header_row_count: header,
                    header_row_dxf_id: None,
                    data_dxf_id: None,
                    totals_row_dxf_id: None,
                    columns,
                    style_info: Default::default(),
                    has_filters,
                },
            );
        }
    }
    (result, filtered_rows, bodies)
}

fn totals_reference(formula: &str) -> Option<(&str, Option<u32>, &str)> {
    let (function, args) = formula.trim().strip_suffix(')')?.split_once('(')?;
    let name = function.trim().strip_prefix('=').unwrap_or(function.trim());
    if ["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA"]
        .iter().any(|candidate| name.eq_ignore_ascii_case(candidate))
    {
        return Some((function.trim(), None, args.trim()));
    }
    if !name.eq_ignore_ascii_case("SUBTOTAL")
    {
        return None;
    }
    let (code, reference) = args.split_once(',')?;
    let code = code.trim().parse::<u32>().ok()?;
    if !(1..=11).contains(&code) && !(101..=111).contains(&code) {
        return None;
    }
    Some((function.trim(), Some(code), reference.trim()))
}

fn resize_totals_formula(
    formula: &str,
    first_row: u32,
    column: u32,
    old_last: u32,
    new_last: u32,
) -> Option<String> {
    let (function, code, reference) = totals_reference(formula)?;
    if crate::model::range(reference)? != (first_row, column, old_last, column) {
        return None;
    }
    let (first, last) = reference.split_once(':').unwrap_or((reference, reference));
    if crate::model::parse_address(first)? != (first_row, column)
        || crate::model::parse_address(last)? != (old_last, column)
    {
        return None;
    }
    let end_column = last.trim_end_matches(|ch: char| ch.is_ascii_digit());
    let prefix = code.map_or_else(String::new, |n| format!("{n},"));
    Some(format!(
        "{}({prefix}{first}:{end_column}{new_last})",
        function.trim()
    ))
}

pub(crate) struct TableResize {
    record_print_range: Option<String>,
    validation_sheet: Option<(String, Element)>,
    record_bounds: Option<(PrintArea, u32)>,
    pub part: String,
    pub table: Element,
    pub totals_move: Option<(u32, u32, u32, u32)>,
    totals_formulas: std::collections::BTreeMap<u32, String>,
    calculated_cells: Vec<(u32, u32, String)>,
}

impl TableResize {
    pub(crate) fn apply(self, doc: &mut Document, sheet: usize) {
        if let Some((from, to, left, right)) = self.totals_move
            && let Content::Sheets(sheets) = &mut doc.content
        {
            let cells = &mut sheets[sheet].cells;
            for column in left..=right {
                if let Some(mut cell) = cells.remove(&crate::model::address(from, column)) {
                    if let Some(formula) = self.totals_formulas.get(&column) {
                        cell.input.clone_from(formula);
                    }
                    cells.insert(crate::model::address(to, column), cell);
                }
            }
        }
        if let Content::Sheets(sheets) = &mut doc.content {
            if let Some((old, last)) = self.record_bounds {
                super::charts::resize_record_charts(sheets, sheet, old, last);
                resize_record_rules(&mut sheets[sheet], old, last);
            }
            if let Some(range) = self.record_print_range {
                sheets[sheet].print.range = range;
            }
            for (row, column, formula) in self.calculated_cells {
                sheets[sheet].ensure_cell(row, column).input = formula;
            }
        }
        if let Some((part, xml)) = self.validation_sheet
            && let Some(package) = doc.package.as_mut()
        {
            std::sync::Arc::make_mut(package).put(&part, &xml);
        }
        doc.pivot_record_edits.insert(
            self.part,
            String::from_utf8(self.table.bytes()).expect("XML is UTF-8"),
        );
    }
}

pub(crate) fn has_table_cell_data(cell: &Cell) -> bool {
    !cell.input.is_empty()
        || !cell.value.is_empty()
        || !cell.rich_text_runs.is_empty()
        || cell.phonetic_text.is_some()
        || !cell.phonetic_runs.is_empty()
}

/// Only record edits move the printed bottom edge. Manually resizing a
/// table can leave ordinary cells below the table that still need printing.
pub(crate) fn resize_table_records(
    doc: &Document,
    index: usize,
    old: PrintArea,
    bottom: u32,
) -> Result<Option<TableResize>> {
    let mut resize = resize_table_rows(doc, index, (old.0, old.1, bottom, old.3))?;
    if let Some(plan) = &mut resize
        && let Content::Sheets(sheets) = &doc.content
    {
        plan.record_print_range = record_print_range(&sheets[index], old, bottom)?;
        let headers = plan.table.attr("headerRowCount")
            .and_then(|value| value.trim().parse::<u32>().ok()).unwrap_or(1);
        let totals = u32::from(plan.totals_move.is_some());
        let body = (old.0 + headers, old.1, old.2 - totals, old.3);
        let last = bottom - totals;
        plan.record_bounds = Some((body, last));
        if let Some(package) = doc.package.as_deref()
            && let Some(part) = sheets[index].source_part.as_deref()
            && let Some(bytes) = package.parts.get(part)
            && bytes.windows(15).any(|w| w == b"dataValidations")
        {
            let mut xml = package.get(part)?;
            if resize_record_validations(&mut xml, body, last)? {
                plan.validation_sheet = Some((part.to_owned(), xml));
            }
        }
    }
    Ok(resize)
}

fn resize_record_rules(sheet: &mut Sheet, (first, left, last, right): PrintArea, bottom: u32) {
    use crate::model::{address, range};
    for rule in &mut sheet.conditional_rules {
        let mut changed = false;
        let areas: Vec<_> = rule.range.split_whitespace().map(|token| {
            if let Some((a, b, z, d)) = range(token)
                && a == first && z == last && b >= left && d <= right
            {
                changed = true;
                format!("{}:{}", address(a, b), address(bottom, d))
            } else {
                token.to_owned()
            }
        }).collect();
        if changed {
            rule.range = areas.join(" ");
        }
    }
}

/// Extend only full detail-column rules. Keep formula anchors and other
/// sqref members intact, including rules shared with unrelated tables.
fn resize_record_validations(
    xml: &mut Element,
    (first, left, last, right): PrintArea,
    bottom: u32,
) -> Result<bool> {
    use crate::model::{address, range};
    let Some(rules) = xml.child_mut("dataValidations") else { return Ok(false) };
    let areas: Vec<_> = rules.elements()
        .filter(|node| node.local() == "dataValidation")
        .filter_map(|node| node.attr("sqref"))
        .flat_map(str::split_whitespace)
        .filter_map(range)
        .collect();
    let mut changed = false;
    for node in rules.elements_mut().filter(|node| node.local() == "dataValidation") {
        let Some(original) = node.attr("sqref") else { continue };
        let mut references = Vec::new();
        let mut edited = false;
        for token in original.split_whitespace() {
            if let Some((a, b, z, d)) = range(token)
                && a == first && z == last && b >= left && d <= right
            {
                if bottom > last && areas.iter().any(|&(r, c, end, col)| {
                    r <= bottom && end > last && c <= d && col >= b
                }) {
                    return Err("追加先に別の入力規則があります。入力規則の範囲を確認してください".into());
                }
                references.push(format!("{}:{}", address(a, b), address(bottom, d)));
                edited = true;
            } else {
                references.push(token.to_owned());
            }
        }
        if edited {
            node.set("sqref", &references.join(" "));
            changed = true;
        }
    }
    Ok(changed)
}

fn record_print_range(sheet: &Sheet, old: PrintArea, bottom: u32) -> Result<Option<String>> {
    resized_report_range(sheet, old, bottom, old.3)
}

fn resized_report_range(
    sheet: &Sheet,
    old: PrintArea,
    bottom: u32,
    end_col: u32,
) -> Result<Option<String>> {
    use crate::model::{PrintRegion, sheet_print_areas};
    let original = &sheet.print.range;
    // Leave named ranges and formulas to the normal print-area resolver.
    let Ok(regions) = sheet_print_areas(original, sheet) else { return Ok(None) };
    let mut updated: Vec<_> = original.split(',').map(str::to_owned).collect();
    let mut changed = false;
    for (i, &region) in regions.iter().enumerate() {
        let PrintRegion::Cells((top, left, last, right)) = region else { continue };
        if top > old.0 || (left, last, right) != (old.1, old.2, old.3) {
            continue;
        }
        if (bottom > last || end_col > right) && regions.iter().any(|other| {
            let (a, b, z, d) = other.bounds((1_048_576, 16_384));
            a <= bottom && z >= top && b <= end_col && d >= left
                && (z.min(bottom) > last || d.min(end_col) > right)
        }) {
            // Do not print part of another saved area twice.
            continue;
        }
        updated[i] = PrintRegion::Cells((top, left, bottom, end_col)).reference(false);
        changed = true;
    }
    if !changed {
        return Ok(None);
    }
    let value = updated.join(",");
    sheet_print_areas(&value, sheet)?;
    Ok(Some(value))
}

pub(crate) fn resize_table_rows(
    doc: &Document,
    sheet_index: usize,
    area: PrintArea,
) -> Result<Option<TableResize>> {
    use crate::model::{address, range};
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err("XLSX のテーブルを選択してください".into());
    };
    let sheet = sheets.get(sheet_index).ok_or("シートがありません")?;
    let part = sheet
        .source_part
        .as_deref()
        .ok_or("XLSX のテーブルを選択してください")?;
    let (top, left, bottom, right) = area;
    if top > bottom {
        return Err("テーブルの見出しと1行以上のデータを選択してください".into());
    }
    let tables = worksheet_tables(package, part, &doc.pivot_record_edits)?;
    let overlaps = |(a, b, z, d): PrintArea| a <= bottom && top <= z && b <= right && left <= d;
    let mut selected = None;
    for (path, table) in tables {
        let old = table
            .attr("ref")
            .and_then(range)
            .ok_or("テーブルの範囲が不正です")?;
        if (old.0, old.1, old.3) == (top, left, right) && selected.is_none() {
            selected = Some((path, table, old));
        } else if overlaps(old) {
            return Err("別のテーブルと範囲が重なっています".into());
        }
    }
    let (path, mut table, old) =
        selected.ok_or("元の見出し行と同じ列幅でテーブル範囲を選択してください")?;
    if old == area {
        return Ok(None);
    }
    let headers = match table.attr("headerRowCount").unwrap_or("1").trim().parse::<u32>() {
        Ok(n @ 0..=1) => n,
        _ => return Err("テーブルの見出し行数が不正です".into()),
    };
    if top + headers > bottom {
        return Err("テーブルには明細行が必要です".into());
    }
    if table
        .attr("tableType")
        .is_some_and(|kind| kind != "worksheet")
        || table.child("extLst").is_some()
        || table.child("sortState").is_some()
    {
        return Err("拡張設定などを含むテーブルのサイズ変更は対応中です".into());
    }
    let mut totals_formulas = std::collections::BTreeMap::new();
    let totals_move = match table
        .attr("totalsRowCount")
        .unwrap_or("0")
        .trim()
        .parse::<u32>()
    {
        Ok(0) => None,
        Ok(1) if top + headers < bottom && old.0 + headers < old.2 => {
            let unsupported = "集計行の式は、同じ明細列全体を参照する SUBTOTAL、SUM、AVERAGE、MIN、MAX、COUNT、COUNTA に対応しています";
            let table_name = table
                .attr("displayName")
                .or_else(|| table.attr("name"))
                .map(str::to_owned);
            let fields = table
                .child("tableColumns")
                .into_iter()
                .flat_map(Element::elements)
                .filter(|column| column.local() == "tableColumn")
                .map(|column| column.attr("name").map(str::to_owned))
                .collect::<Vec<_>>();
            let resized = |formula: &str, column| {
                if let (Some(name), Some(Some(field)), Some((_, _, reference))) = (
                    table_name.as_deref(),
                    fields.get((column - left) as usize),
                    totals_reference(formula),
                ) && !field.contains(['[', ']', '\'', '#', '@'])
                    && [
                        format!("{name}[{field}]"),
                        format!("{name}[[#Data],[{field}]]"),
                    ]
                    .iter()
                    .any(|expected| expected.to_lowercase() == reference.to_lowercase())
                {
                    return Some(formula.to_owned());
                }
                resize_totals_formula(formula, top + headers, column, old.2 - 1, bottom - 1)
            };
            for col in left..=right {
                if let Some(cell) = sheet
                    .cell(old.2, col)
                    .filter(|cell| cell.input.starts_with('='))
                {
                    let formula = resized(&cell.input, col).ok_or(unsupported)?;
                    totals_formulas.insert(col, formula);
                }
            }
            if let Some(columns) = table.child_mut("tableColumns") {
                for (col, column) in (left..=right).zip(
                    columns
                        .elements_mut()
                        .filter(|node| node.local() == "tableColumn"),
                ) {
                    if let Some(formula) = column.child_mut("totalsRowFormula") {
                        let value = resized(&formula.text(), col).ok_or(unsupported)?;
                        formula.children = vec![super::Node::Text(value)];
                    } else if column
                        .attr("totalsRowFunction")
                        .is_some_and(|function| function != "none")
                        && !totals_formulas.contains_key(&col)
                    {
                        return Err(unsupported.into());
                    }
                }
            }
            if (left..=right).any(|col| {
                sheet
                    .cell(bottom, col)
                    .is_some_and(has_table_cell_data)
            }) {
                return Err("移動先の集計行にデータがあります".into());
            }
            Some((old.2, bottom, left, right))
        }
        _ => return Err("集計行を含むテーブルには1行以上のデータ行が必要です".into()),
    };
    if let Some((from, to, _, _)) = totals_move {
        for row in [from, to] {
            if super::xlsx::has_cell_annotations(package, sheet, (row, left, row, right))? {
                return Err("移動する集計行または移動先にメモやリンクがあります".into());
            }
        }
    }
    let overlaps = |(a, b, z, d): PrintArea| {
        overlaps((a, b, z, d))
            || totals_move
                .is_some_and(|(from, _, _, _)| a <= from && from <= z && b <= right && left <= d)
    };
    if sheet
        .merges
        .iter()
        .filter_map(|value| range(value))
        .any(overlaps)
        || sheet_tables(package, part, &doc.pivot_record_edits)?
            .iter()
            .any(|table| {
                range(&table.location).is_some_and(overlaps)
                    || table.filter_layout.as_ref().is_some_and(|layout| {
                        layout.intersects((top, left, bottom, right))
                            || totals_move.is_some_and(|(from, _, _, _)| {
                                layout.intersects((from, left, from, right))
                            })
                    })
            })
    {
        return Err("結合セルまたはピボットの出力範囲と重なっています".into());
    }
    let totals = u32::from(totals_move.is_some());
    let old_data_end = old.2 - totals;
    let new_data_end = bottom - totals;
    let mut calculated_cells = Vec::new();
    if old_data_end < new_data_end
        && let Some(columns) = table.child("tableColumns")
    {
        let mut parser = crate::sheet_clipboard::formulas::Parser::new(
            sheets.iter().map(|sheet| sheet.name.clone()).collect(),
        );
        for (offset, column) in columns
            .elements()
            .filter(|column| column.local() == "tableColumn")
            .enumerate()
        {
            let Some(formula) = column.child("calculatedColumnFormula") else {
                continue;
            };
            let col = left + offset as u32;
            if col > right
                || formula
                    .attr("array")
                    .is_some_and(|value| !matches!(value, "0" | "false"))
            {
                return Err("配列式または範囲外の計算列は展開できません".into());
            }
            let text = formula.text();
            let text = text.trim();
            if text.is_empty() {
                return Err("計算列の式が空です".into());
            }
            let formula = format!("={}", text.trim_start_matches('='));
            let (formula, references) =
                crate::sheet_clipboard::formulas::mask_table_references(&formula)?;
            if calculated_cells.len() + (new_data_end - old_data_end) as usize > 100_000 {
                return Err("一度に展開できる計算列は10万セルまでです".into());
            }
            for row in old_data_end + 1..=new_data_end {
                let mut translated = parser.shift(
                    &formula,
                    (&sheet.name, top + headers, col),
                    (&sheet.name, row, col),
                    true,
                )?;
                for (placeholder, reference) in &references {
                    translated = translated.replace(placeholder, reference);
                }
                if !(totals_move.is_some() && row == old.2)
                    && let Some(cell) = sheet.cell(row, col).filter(|cell| has_table_cell_data(cell))
                {
                    if cell.input == translated {
                        continue;
                    }
                    return Err(format!(
                        "計算列の展開先 {} に既存データがあります",
                        address(row, col)
                    ));
                }
                calculated_cells.push((row, col, translated));
            }
        }
    }
    if !calculated_cells.is_empty() {
        let mut writes = BTreeMap::<u32, BTreeSet<u32>>::new();
        for &(row, col, _) in &calculated_cells {
            writes.entry(col).or_default().insert(row);
        }
        if super::xlsx::has_cell_annotations_matching(
            package,
            sheet,
            |(top, left, bottom, right)| {
                writes
                    .range(left..=right)
                    .any(|(_, rows)| rows.range(top..=bottom).next().is_some())
            },
        )? {
            return Err("計算列の展開先にメモまたはリンクがあります".into());
        }
    }
    let reference = format!("{}:{}", address(top, left), address(bottom, right));
    if let Some(filter) = table.child_mut("autoFilter") {
        let old_filter = (old.0, old.1, old.2 - totals, old.3);
        if filter.attr("ref").and_then(range) != Some(old_filter)
            || filter.child("sortState").is_some()
        {
            return Err("テーブルのフィルター範囲を変更できません".into());
        }
        filter.set(
            "ref",
            &format!("{}:{}", address(top, left), address(bottom - totals, right)),
        );
    }
    table.set("ref", &reference);
    Ok(Some(TableResize {
        record_print_range: None,
        validation_sheet: None,
        record_bounds: None,
        part: path,
        table,
        totals_move,
        totals_formulas,
        calculated_cells,
    }))
}

#[derive(Default)]
pub(crate) struct CacheComparison {
    pub matching: usize,
    pub changed: usize,
    pub unavailable: usize,
}

pub(crate) fn compare_local_records(doc: &Document) -> Result<CacheComparison> {
    let mut result = CacheComparison::default();
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Ok(result);
    };
    let mut budget = 500_000;
    for cache in local_caches_with_edits(package, &doc.pivot_record_edits, document_sheets(doc))? {
        let (r, c, last_row, last_col) = cache.area;
        let cells = u64::from(last_row - r) * u64::from(last_col - c + 1);
        let matched = if cells <= 100_000 && cells <= budget {
            budget -= cells;
            sheets
                .iter()
                .find(|sheet| sheet.name == cache.sheet)
                .and_then(|sheet| compare_records(package, &doc.pivot_record_edits, &cache, sheet))
        } else {
            None
        };
        match matched {
            Some(true) => result.matching += 1,
            Some(false) => result.changed += 1,
            None => result.unavailable += 1,
        }
    }
    Ok(result)
}

fn records_part(package: &Package, definition_part: &str, definition: &Element) -> Option<String> {
    let rels = package.get(&relpath(definition_part)).ok()?;
    let id = definition.attr("r:id")?;
    let target = rels
        .elements()
        .find(|rel| {
            rel.attr("Id") == Some(id)
                && rel
                    .attr("Type")
                    .is_some_and(|kind| kind.ends_with("/pivotCacheRecords"))
                && rel.attr("TargetMode") != Some("External")
        })?
        .attr("Target")?;
    let part = resolve_part(definition_part, target).ok()?;
    if package.parts.get(&part)?.len() > 16 * 1024 * 1024 {
        return None;
    }
    Some(part)
}

fn read_records(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    part: &str,
) -> Option<Element> {
    let records = if let Some(xml) = edits.get(part) {
        super::xml::parse(xml.as_bytes()).ok()?
    } else {
        package.get(part).ok()?
    };
    if records.local() != "pivotCacheRecords" {
        return None;
    }
    Some(records)
}

fn shared_fields(definition: &Element, columns: usize) -> Option<Vec<Vec<&Element>>> {
    let fields = definition
        .child("cacheFields")?
        .elements()
        .filter(|e| e.local() == "cacheField")
        .collect::<Vec<_>>();
    if fields.len() != columns
        || fields.iter().any(|field| {
            field.attr("formula").is_some()
                || field.child("fieldGroup").is_some()
                || matches!(field.attr("databaseField"), Some("0" | "false"))
        })
    {
        return None;
    }
    Some(
        fields
            .iter()
            .map(|field| {
                field
                    .child("sharedItems")
                    .into_iter()
                    .flat_map(Element::elements)
                    .collect::<Vec<_>>()
            })
            .collect(),
    )
}

fn resolve_item<'a>(item: &'a Element, shared: &[&'a Element]) -> Option<&'a Element> {
    if item.local() == "x" {
        shared.get(item.attr("v")?.parse::<usize>().ok()?).copied()
    } else {
        Some(item)
    }
}

fn compare_records(
    package: &Package,
    edits: &std::collections::BTreeMap<String, String>,
    cache: &LocalPivotCache,
    sheet: &Sheet,
) -> Option<bool> {
    let definition = if let Some(xml) = edits.get(&cache.part) {
        super::xml::parse(xml.as_bytes()).ok()?
    } else {
        package.get(&cache.part).ok()?
    };
    let part = records_part(package, &cache.part, &definition)?;
    let records = read_records(package, edits, &part)?;
    let (header, first_col, last_row, last_col) = cache.area;
    let shared = shared_fields(&definition, (last_col - first_col + 1) as usize)?;
    let mut row = header + 1;
    let mut same = true;
    for record in records.elements().filter(|e| e.local() == "r") {
        if row > last_row {
            return Some(false);
        }
        let mut items = record.elements();
        for (index, column) in (first_col..=last_col).enumerate() {
            let item = resolve_item(items.next()?, &shared[index])?;
            same &= compare_value(item, sheet.cell(row, column), sheet.date_system)?;
        }
        if items.next().is_some() {
            return None;
        }
        row += 1;
    }
    Some(same && row > last_row)
}

fn compare_value(
    item: &Element,
    cell: Option<&Cell>,
    system: crate::date_format::DateSystem,
) -> Option<bool> {
    let present = cell.filter(|cell| !cell.input.is_empty() || !cell.value.is_empty());
    let value = item.attr("v");
    Some(match item.local() {
        "m" => present.is_none(),
        "n" => {
            let number = cache_number(item)?;
            present.is_some_and(|cell| {
                cell.number() == Some(number)
                    && !(crate::number_format::is_calendar_number(
                        number,
                        &cell.style.number_format,
                    ) && crate::date_format::iso_timestamp_from_serial(number, system)
                        .is_some())
            })
        }
        "d" => {
            let timestamp = value?.trim();
            let (expected, _) = crate::date_format::iso_cell_in(timestamp, system)?;
            present.is_some_and(|cell| {
                cell.number().is_some_and(|number| {
                    if !retains_cached_date_format(cell)
                        && !crate::number_format::is_calendar_number(
                            number,
                            &cell.style.number_format,
                        )
                    {
                        return false;
                    }
                    same_date_serial(expected, number)
                        || (expected.floor() == number.floor()
                            && crate::date_format::iso_timestamp_from_serial(number, system)
                                .and_then(|encoded| crate::date_format::iso_datetime(&encoded))
                                .is_some_and(|encoded| {
                                    Some(encoded) == crate::date_format::iso_datetime(timestamp)
                                }))
                })
            })
        }
        "s" => {
            let expected = cache_text(value?);
            present.is_some_and(|cell| cell.value_type == 2 && cell.value == expected.as_ref())
        }
        "b" => {
            let expected = if cache_boolean(item)? {
                "TRUE"
            } else {
                "FALSE"
            };
            present.is_some_and(|cell| cell.value_type == 4 && cell.value == expected)
        }
        "e" => {
            present.is_some_and(|cell| cell.value_type == 16 && Some(cell.value.as_str()) == value)
        }
        _ => return None,
    })
}

fn retains_cached_date_format(cell: &Cell) -> bool {
    cell.original_style.as_ref().is_none_or(|style| {
        style
            .number_format
            .eq_ignore_ascii_case(&cell.style.number_format)
    })
}

fn same_date_serial(expected: f64, actual: f64) -> bool {
    expected.floor() == actual.floor()
        && (expected - actual).abs() <= expected.abs().max(actual.abs()) * (2. * f64::EPSILON)
}

// Cache item keys use a common epoch so ISO dates compare across item lists.
fn cache_date_serial(value: &str) -> Option<f64> {
    crate::date_format::iso_cell(value.trim()).map(|(serial, _)| serial)
}

pub(crate) fn set_refresh_on_load(
    package: &mut Package,
    sheets: &[Sheet],
    enabled: bool,
) -> Result<usize> {
    let mut updates = Vec::new();
    for cache in local_caches_with_edits(package, &Default::default(), sheets)? {
        if cache.refresh_on_load != enabled {
            let mut definition = package.get(&cache.part)?;
            definition.set("refreshOnLoad", if enabled { "1" } else { "0" });
            updates.push((cache.part, definition));
        }
    }
    let count = updates.len();
    for (part, definition) in updates {
        package.put(&part, &definition);
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivot_subtotal_style_counts_categories_across_measure_slots() {
        let table = crate::formats::xml::parse(
            br#"<pivotTableDefinition>
          <rowFields><field x="0"/><field x="-2"/><field x="1"/><field x="2"/></rowFields>
          <rowItems>
            <i><x/><x/><x/><x/></i>
            <i t="default" r="3"/>
            <i t="default" r="1" i="1"><x v="1"/><x v="1048832"/></i>
            <i r="1"/>
            <i t="grand"/>
          </rowItems>
          <colFields><field x="0"/><field x="1"/><field x="-2"/></colFields>
          <colItems>
            <i><x/><x/><x/></i>
            <i t="sum" i="1"><x/><x v="1048832"/><x v="1"/></i>
            <i t="grand"/>
          </colItems>
        </pivotTableDefinition>"#,
        )
        .unwrap();
        assert_eq!(
            group_styles(&table, "rowFields", "rowItems", 5, 9).unwrap(),
            BTreeMap::from([
                (6, PivotGroupStyle::Subtotal(1)),
                (7, PivotGroupStyle::Subtotal(0)),
                (8, PivotGroupStyle::Heading(0))
            ])
        );
        assert_eq!(
            group_styles(&table, "colFields", "colItems", 4, 6).unwrap(),
            BTreeMap::from([(5, PivotGroupStyle::Subtotal(0))])
        );
    }

    #[test]
    fn builtin_pivot_style_uses_the_workbook_theme_without_custom_styles() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
        let mut doc = crate::formats::open(&path).unwrap();
        let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
        let mut styles = package.get("xl/styles.xml").unwrap();
        styles.remove("dxfs");
        styles.remove("tableStyles");
        package.put("xl/styles.xml", &styles);
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let rendered = display_styles(package, &BTreeMap::new(), sheets);
        let fill = rendered[&1]["B4"].fill.unwrap();
        assert_eq!(rendered[&1]["B4"].bold, Some(true));
        let theme_part = super::super::colors::theme_part(package);
        let mut theme = package.get(&theme_part).unwrap();
        let accent = theme
            .child_mut("themeElements")
            .unwrap()
            .child_mut("clrScheme")
            .unwrap()
            .child_mut("accent1")
            .unwrap();
        accent.child_mut("srgbClr").unwrap().set("val", "FF0000");
        package.put(&theme_part, &theme);
        let new_fill = display_styles(package, &BTreeMap::new(), sheets)[&1]["B4"]
            .fill
            .unwrap();
        assert_ne!(new_fill, fill);
        assert_eq!(new_fill[0], 255);

        let mut reopened = crate::formats::xlsx::read(package.clone()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(
            sheets[1].display_cell(4, 2).unwrap().style.fill,
            Some(new_fill)
        );
        assert_ne!(sheets[1].cell(4, 2).unwrap().style.fill, Some(new_fill));
        let printed = crate::layout::print_pages_for(
            &reopened,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Sheet(1),
        )
        .unwrap();
        assert!(printed.iter().flat_map(|page| &page.draws).any(
            |draw| matches!(draw, crate::layout::Draw::Rect { color, .. } if *color == new_fill)
        ));
    }

    #[test]
    fn custom_pivot_style_is_used_on_screen_and_in_print_without_rewriting_cells() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
        let mut doc = crate::formats::open(&path).unwrap();
        let package = std::sync::Arc::make_mut(doc.package.as_mut().unwrap());
        let mut styles = package.get("xl/styles.xml").unwrap();
        styles.remove("dxfs");
        styles.remove("tableStyles");
        let mut dxfs = styles.new_child("dxfs").with("count", "6");
        for (index, color) in ["FF118F95", "FFDEC1EF", "FFCCDD00"].into_iter().enumerate() {
            let mut dxf = dxfs.new_child("dxf");
            let mut fill = dxf.new_child("fill");
            let mut solid = fill.new_child("patternFill").with("patternType", "solid");
            solid.push(solid.new_child("fgColor").with("rgb", color));
            fill.push(solid);
            dxf.push(fill);
            if index == 1 {
                let mut border = dxf.new_child("border");
                let mut edge = border.new_child("bottom").with("style", "thin");
                edge.push(edge.new_child("color").with("rgb", "FFDB7300"));
                border.push(edge);
                dxf.push(border);
            }
            dxfs.push(dxf);
        }
        let mut dxf = dxfs.new_child("dxf");
        let mut font = dxf.new_child("font");
        font.push(font.new_child("b"));
        dxf.push(font);
        dxfs.push(dxf);
        let mut dxf = dxfs.new_child("dxf");
        let mut border = dxf.new_child("border").with("outline", "1");
        for (edge, color) in [
            ("right", "FF113377"),
            ("top", "FF992244"),
            ("horizontal", "FF228866"),
        ] {
            let mut line = border.new_child(edge).with("style", "thin");
            line.push(line.new_child("color").with("rgb", color));
            border.push(line);
        }
        dxf.push(border);
        dxfs.push(dxf);
        let mut dxf = dxfs.new_child("dxf");
        let mut border = dxf.new_child("border");
        let mut line = border.new_child("bottom").with("style", "thin");
        line.push(line.new_child("color").with("rgb", "FF7733BB"));
        border.push(line);
        dxf.push(border);
        dxfs.push(dxf);
        styles.push(dxfs);
        let mut definitions = styles.new_child("tableStyles").with("count", "1");
        let mut definition = definitions
            .new_child("tableStyle")
            .with("name", "LocalPivot")
            .with("pivot", "1")
            .with("count", "9");
        for (id, (kind, width)) in [
            ("totalRow", "1"),
            ("firstRowStripe", "2"),
            ("secondRowStripe", "1"),
            ("firstColumnStripe", "1"),
        ]
        .into_iter()
        .enumerate()
        {
            definition.push(
                definition
                    .new_child("tableStyleElement")
                    .with("type", kind)
                    .with("size", width)
                    .with("dxfId", &id.to_string()),
            );
        }
        for (kind, id) in [
            ("pageFieldLabels", "2"),
            ("pageFieldValues", "0"),
            ("wholeTable", "4"),
            ("headerRow", "5"),
            ("blankRow", "1"),
        ] {
            definition.push(
                definition
                    .new_child("tableStyleElement")
                    .with("type", kind)
                    .with("dxfId", id),
            );
        }
        definitions.push(definition);
        styles.push(definitions);
        package.put("xl/styles.xml", &styles);
        let part = "xl/pivotTables/pivotTable1.xml";
        let mut pivot = package.get(part).unwrap();
        let info = pivot.child_mut("pivotTableStyleInfo").unwrap();
        info.set("name", "LocalPivot");
        info.set("showRowStripes", " true ");
        info.set("showColStripes", " 1 ");
        let location = pivot.child_mut("location").unwrap();
        for name in ["firstDataRow", "firstDataCol"] {
            let value = format!(" {} ", location.attr(name).unwrap());
            location.set(name, &value);
        }
        pivot.set("showMissing", "1");
        pivot.set("missingCaption", "No data");
        package.put(part, &pivot);
        let report = "xl/pivotTables/pivotTable2.xml";
        let mut pivot = package.get(report).unwrap();
        pivot.set("pivotTableStyle", "LocalPivot");
        pivot
            .child_mut("pivotTableStyleInfo")
            .unwrap()
            .remove_attribute("name");
        pivot.child_mut("location").unwrap().set("ref", "A3:B8");
        pivot.set("showMissing", "1");
        pivot.set("missingCaption", "No data");
        let items = pivot.child_mut("rowItems").unwrap();
        let grand = items.children.pop().unwrap();
        items.push(items.new_child("i").with("t", "blank"));
        items.children.push(grand);
        items.push(items.new_child("i").with("t", "grand").with("i", "1"));
        items.set("count", "5");
        package.put(report, &pivot);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        for col in 1..=2 {
            let grand = sheets[2].cells.remove(&address(6, col)).unwrap();
            sheets[2].cells.insert(address(8, col), grand.clone());
            sheets[2].cells.insert(address(7, col), grand);
        }
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&doc).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        let teal = [17, 143, 149];
        let stripe = [222, 193, 239];
        let filter_label = [204, 221, 0];
        assert_eq!(
            sheets[2].display_cell(1, 1).unwrap().style.fill,
            Some(filter_label)
        );
        assert_eq!(sheets[2].display_cell(1, 2).unwrap().style.fill, Some(teal));
        assert!(sheets[2].display_cell(1, 3).is_none());
        assert!(sheets[2].cell(6, 2).is_none());
        assert!(sheets[2].display_cell(6, 2).unwrap().display.is_empty());
        assert_eq!(
            sheets[2].display_cell(6, 2).unwrap().style.fill,
            Some(stripe)
        );
        assert_ne!(
            sheets[2].display_cell(5, 2).unwrap().style.fill,
            Some(stripe)
        );
        assert_eq!(sheets[2].display_cell(7, 2).unwrap().style.fill, Some(teal));
        assert_eq!(sheets[2].display_cell(8, 2).unwrap().style.fill, Some(teal));
        let missing = sheets[1].display_cell(5, 3).unwrap();
        assert_eq!(missing.display, "No data");
        assert_eq!(missing.style.fill, Some(stripe));
        let report_pages = crate::layout::print_pages_for(
            &reopened,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Sheet(2),
        )
        .unwrap();
        for expected in [filter_label, stripe] {
            assert!(report_pages.iter().flat_map(|page| &page.draws).any(
                |draw| matches!(draw, crate::layout::Draw::Rect { color, .. } if *color == expected)
            ));
        }
        assert_eq!(sheets[1].display_cell(7, 4).unwrap().style.fill, Some(teal));
        assert_ne!(sheets[1].cell(7, 4).unwrap().style.fill, Some(teal));
        let top = [153, 34, 68];
        let inside = [34, 136, 102];
        let right = [17, 51, 119];
        let header_bottom = [119, 51, 187];
        let stripe_bottom = [219, 115, 0];
        let borders = |r, c| &sheets[1].display_cell(r, c).unwrap().style.borders;
        assert_eq!(borders(3, 2).top.as_ref().unwrap().color, top);
        assert_eq!(borders(3, 2).bottom.as_ref().unwrap().color, inside);
        assert_eq!(borders(4, 2).bottom.as_ref().unwrap().color, header_bottom);
        assert_eq!(borders(5, 2).bottom.as_ref().unwrap().color, inside);
        assert_eq!(borders(6, 2).bottom.as_ref().unwrap().color, stripe_bottom);
        assert_eq!(borders(5, 2).top.as_ref().unwrap().color, inside);
        assert!(borders(5, 2).right.is_none());
        assert_eq!(borders(5, 4).right.as_ref().unwrap().color, right);
        assert_eq!(
            sheets[1].display_cell(5, 2).unwrap().style.fill,
            Some(stripe)
        );
        assert_eq!(
            sheets[1].display_cell(6, 3).unwrap().style.fill,
            Some(stripe)
        );
        assert!(sheets[1].display_cell(5, 2).unwrap().style.bold);
        assert!(!sheets[1].display_cell(6, 3).unwrap().style.bold);
        assert_ne!(
            sheets[1].display_cell(4, 2).unwrap().style.fill,
            Some(stripe)
        );
        let pages = crate::layout::print_pages_for(
            &reopened,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Sheet(1),
        )
        .unwrap();
        for expected in [teal, stripe] {
            assert!(pages.iter().flat_map(|page| &page.draws).any(
                |draw| matches!(draw, crate::layout::Draw::Rect { color, .. } if *color == expected)
            ));
        }
        for expected in [top, inside, right, header_bottom, stripe_bottom] {
            assert!(pages.iter().flat_map(|page| &page.draws).any(
                |draw| matches!(draw, crate::layout::Draw::Path { stroke: Some(stroke), .. } if stroke.color[..3] == expected)
            ));
        }
    }

    #[test]
    fn named_spill_source_refreshes_added_and_removed_records_after_save() {
        use crate::defined_names::{self, Entry, Key};
        let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
        let mut doc = crate::formats::open(&input).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        // Keep the original field headings, item keys, and date formats.
        for row in 1..=4 {
            for col in 1..=3 {
                let input = sheet.cell(row, col).unwrap().input.clone();
                sheet.ensure_cell(row, col + 9).set_input(input);
                sheet.ensure_cell(row, col).set_input(String::new());
            }
        }
        for col in 1..=3 {
            let input = sheet.cell(2, col + 9).unwrap().input.clone();
            sheet.ensure_cell(5, col + 9).set_input(input);
        }
        sheet.ensure_cell(5, 11).set_input("50.5".into());
        sheet.ensure_cell(5, 3).style = sheet.cell(2, 3).unwrap().style.clone();
        sheet.ensure_cell(1, 14).set_input("4".into());
        sheet.ensure_cell(1, 1).set_input("=TAKE(J1:L5,N1)".into());
        doc.recalculate();
        defined_names::apply(&mut doc, None, Entry {
            key: Key { name: "集計明細".into(), scope: None },
            formula: Some("Tabelle1!$A$1#".into()),
            hidden: false,
        }).unwrap();
        let source = PivotSourceRange::parse("集計明細").unwrap();
        prepare_source_range_change(&doc, 1, (5, 2), source).unwrap().unwrap().apply(&mut doc);
        let output = std::env::temp_dir().join(format!("wxele-pivot-spill-{}.xlsx", crate::model::new_chart_id()));
        for (rows, total) in [(5, "54.5"), (4, "4")] {
            let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
            sheets[0].ensure_cell(1, 14).set_input(rows.to_string());
            doc.recalculate();
            assert_eq!(source_selection(&doc, 1, (5, 2)).unwrap(), (0, (1, 1, rows, 3)));
            prepare_refresh(&doc, 1, (5, 2)).unwrap().apply(&mut doc);
            crate::formats::save(&mut doc, &output).unwrap();
            doc = crate::formats::open(&output).unwrap();
            doc.recalculate();
            let Content::Sheets(sheets) = &doc.content else { unreachable!() };
            assert_eq!(sheets[1].cell(7, 4).unwrap().value, total);
            let cache = doc.package.as_ref().unwrap()
                .get("xl/pivotCache/pivotCacheDefinition1.xml").unwrap();
            assert_eq!(cache.attr("recordCount").unwrap().parse::<u32>().unwrap(), rows - 1);
            assert_eq!(cache.child("cacheSource").unwrap().child("worksheetSource").unwrap()
                .attr("name"), Some("集計明細"));
            assert!(!prepare_refresh(&doc, 1, (5, 2)).unwrap().has_changes());
        }
        std::fs::remove_file(output).unwrap();
    }

    #[test]
    fn excel_pivot_fixture_refreshes_range_and_table_sources_after_reopening() {
        let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
        let output = std::env::temp_dir().join(format!(
            "wxele-pivots-{}.xlsx",
            crate::model::new_chart_id()
        ));
        let mut workbook = crate::formats::open(&input).unwrap();
        let Content::Sheets(sheets) = &mut workbook.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "103.25".into();
        sheets[0].ensure_cell(2, 6).input = "110.5".into();
        workbook.recalculate();
        for (sheet, expected) in [(1, 106.25), (2, 143.5)] {
            let plan = prepare_refresh(&workbook, sheet, (5, 2)).unwrap();
            assert!(
                plan.output[&sheet]
                    .iter()
                    .any(|&(_, _, value)| value == expected)
            );
            plan.apply(&mut workbook);
        }
        crate::formats::save(&mut workbook, &output).unwrap();
        let mut reopened = crate::formats::open(&output).unwrap();
        reopened.recalculate();
        let cache_package = reopened.package.as_ref().unwrap();
        for (cache, min, max) in [(1, "2", "103.25"), (2, "22", "110.5")] {
            let definition = cache_package
                .get(&format!("xl/pivotCache/pivotCacheDefinition{cache}.xml"))
                .unwrap();
            let value_field = definition
                .child("cacheFields")
                .unwrap()
                .elements()
                .nth(1)
                .unwrap();
            let shared = value_field.child("sharedItems").unwrap();
            assert_eq!(shared.attr("minValue"), Some(min));
            assert_eq!(shared.attr("maxValue"), Some(max));
            assert_eq!(shared.attr("containsInteger"), Some("0"));
        }
        let mut engine = crate::layout::TextEngine::default();
        for (sheet, cell, expected) in [(1, (7, 4), "106.25"), (2, (6, 2), "143.5")] {
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(sheets[sheet].cell(cell.0, cell.1).unwrap().value, expected);
            let pages = crate::layout::print_pages_for(
                &reopened,
                &mut engine,
                crate::layout::PrintScope::Sheet(sheet),
            )
            .unwrap();
            let text: String = pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert!(
                text.contains(expected),
                "printed pivot lost {expected}: {text}"
            );
            assert!(
                !prepare_refresh(&reopened, sheet, (5, 2))
                    .unwrap()
                    .has_changes()
            );
        }
        std::fs::remove_file(output).unwrap();
    }

    #[test]
    fn pivot_chart_rename_preserves_qualified_sheet_and_skips_external_books() {
        let rename =
            |source| rename_chart_pivot_source(source, Some("Book.xlsx"), "O'Brien", "旧", "新");
        assert_eq!(
            rename("'[Book.xlsx]O''Brien'!旧").unwrap().as_deref(),
            Some("'[Book.xlsx]O''Brien'!新")
        );
        assert_eq!(rename("'[Other.xlsx]O''Brien'!旧").unwrap(), None);
        assert_eq!(rename("[Book.xlsx]Other Sheet!旧").unwrap(), None);
        assert!(rename("旧").is_err());
    }

    #[test]
    fn wrapped_pivot_filter_selection_skips_unused_cells() {
        for (over, wrap, rows, columns, included, excluded) in [
            (false, 0, 3, 1, (2, 3), (2, 4)),
            (false, 2, 2, 2, (3, 6), (4, 6)),
            (true, 2, 2, 2, (4, 3), (4, 6)),
        ] {
            let mut pivot = Element::new("pivotTableDefinition")
                .with("pageWrap", &wrap.to_string())
                .with("pageOverThenDown", if over { "1" } else { "0" });
            pivot.push(
                pivot
                    .new_child("location")
                    .with("ref", "B6:D10")
                    .with("rowPageCount", &rows.to_string())
                    .with("colPageCount", &columns.to_string()),
            );
            let layout = PageFilterLayout::from_table(&pivot, "B6:D10", 3).unwrap();
            assert!(layout.contains(included));
            assert!(!layout.contains(excluded));
            assert!(!layout.contains((5, 2)));
            assert!(!layout.contains((4, 4)));
        }
    }
    use crate::{
        formats::Element,
        model::{Document, Kind},
    };

    #[test]
    fn numeric_cache_item_detects_source_conversion_to_calendar_date() {
        use crate::date_format::DateSystem::{Excel1900, Excel1904};
        for system in [Excel1900, Excel1904] {
            let timestamp = "2026-11-15T12:30:00";
            let serial = crate::date_format::iso_cell_in(timestamp, system)
                .unwrap()
                .0
                .to_string();
            let numeric = Element::new("n").with("v", &serial);
            let date = Element::new("d").with("v", timestamp);
            let mut cell = Cell {
                input: serial.clone(),
                value: serial,
                value_type: 1,
                ..Cell::default()
            };
            assert_eq!(compare_value(&numeric, Some(&cell), system), Some(true));
            cell.style.number_format = "[>=100]yyyy年m月d日 hh:mm;0".into();
            assert_eq!(compare_value(&numeric, Some(&cell), system), Some(false));
            assert_eq!(compare_value(&date, Some(&cell), system), Some(true));
            cell.original_style = Some(crate::model::Style::default());
            cell.style.number_format = "0.00".into();
            assert_eq!(compare_value(&date, Some(&cell), system), Some(false));
        }
    }

    #[test]
    fn worksheet_custom_text_filters_match_canonical_unicode() {
        let filter = TableComparison::Text {
            pattern: refresh::caption_pattern("か\u{3099}~**").unwrap(),
            negate: false,
        };
        let system = crate::date_format::DateSystem::Excel1900;
        assert!(filter.matches("が*🦀", "General", system));
        assert!(filter.matches("'か\u{3099}*🦀", "General", system));
        assert!(!filter.matches("が🦀", "General", system));
    }

    #[test]
    fn date_group_requires_the_fields_at_its_declared_granularity() {
        use crate::date_format::DateSystem::{Excel1900, Excel1904};
        let mut month = Element::new("dateGroupItem")
            .with("dateTimeGrouping", "month")
            .with("year", "1900");
        assert_eq!(date_group_range(&month, Excel1900), None);
        month.set("month", "2");
        assert_eq!(date_group_range(&month, Excel1900), Some(32. ..61.));
        assert_eq!(date_group_range(&month, Excel1904), None);
        month.set("dateTimeGrouping", "day");
        assert_eq!(date_group_range(&month, Excel1900), None);
        month.set("day", "29");
        assert_eq!(date_group_range(&month, Excel1900), Some(60. ..61.));
        assert_eq!(date_group_range(&month, Excel1904), None);
    }

    #[test]
    fn date_filters_distinguish_calendar_formats_from_time_only_formats() {
        use crate::date_format::DateSystem::{Excel1900, Excel1904};
        for system in [Excel1900, Excel1904] {
            let serial = crate::date_format::iso_cell_in("2026-11-15T12:30:00", system)
                .unwrap()
                .0;
            let input = serial.to_string();
            for comparison in [
                TableComparison::Months(11..=11),
                TableComparison::DateRange(serial.floor()..serial.ceil()),
            ] {
                for format in [
                    "yyyy-mm-dd hh:mm",
                    "mmm",
                    "mmm hh:mm",
                    "mm hh:mm:ss",
                    "yyyy年m月d日",
                ] {
                    assert!(comparison.matches(&input, format, system), "{format}");
                }
                for format in ["General", "hh:mm:ss", "mm:ss", "[h]:mm"] {
                    assert!(!comparison.matches(&input, format, system), "{format}");
                }
            }
        }
    }

    #[test]
    fn uncached_filter_constants_preserve_scalar_types() {
        let mut engine = None;
        use crate::date_format::DateSystem;
        let mut literal =
            |formula: &str| cached_filter_literal(formula, DateSystem::Excel1900, &mut engine);
        assert_eq!(literal("=true").as_deref(), Some("TRUE"));
        assert_eq!(literal("= (( true ))").as_deref(), Some("TRUE"));
        assert_eq!(literal("=(\"(🦀)\")").as_deref(), Some("'(🦀)"));
        assert_eq!(literal("=#n/a").as_deref(), Some("#N/A"));
        assert_eq!(literal("=\"a\"\"🦀\"").as_deref(), Some("'a\"🦀"));
        assert_eq!(literal("=\"\"").as_deref(), Some("'"));
        assert_eq!(literal("=(1)+(2^3)").as_deref(), Some("9"));
        assert_eq!(literal("=3*4").as_deref(), Some("12"));
        assert_eq!(literal("=TRUE+2").as_deref(), Some("3"));
        assert_eq!(literal("=ROUND(ABS(-2.55),1)").as_deref(), Some("2.6"));
        assert_eq!(literal("=IF(TRUE(),\"東\",\"西\")").as_deref(), Some("'東"));
        assert_eq!(literal("=NA()").as_deref(), Some("#N/A"));
        assert_eq!(literal("=(2>1)*4").as_deref(), Some("4"));
        assert_eq!(literal("=(\"2\")+1").as_deref(), Some("3"));
        assert_eq!(literal("=\"が\"&\"🦀\"").as_deref(), Some("'が🦀"));
        assert_eq!(literal("=\"月\"&\"曜\"").as_deref(), Some("'月曜"));
        assert_eq!(
            literal("=CONCATENATE(LEFT(\"東京都\",2),UNICHAR(129408))").as_deref(),
            Some("'東京🦀")
        );
        assert_eq!(literal("=UNICODE(\"🦀\")").as_deref(), Some("129408"));
        assert_eq!(
            literal("=MID(TRIM(\"  東京都  \"),2,1)").as_deref(),
            Some("'京")
        );
        assert_eq!(literal("=RIGHT(\"東京都\",1)").as_deref(), Some("'都"));
        assert_eq!(literal("=(2^3)>5").as_deref(), Some("TRUE"));
        assert_eq!(literal("=\"東\"=\"西\"").as_deref(), Some("FALSE"));
        assert_eq!(literal("=\"第\"&2").as_deref(), Some("'第2"));
        assert_eq!(literal("=1/0").as_deref(), Some("#DIV/0!"));
        assert_eq!(literal("=#N/A+1").as_deref(), Some("#N/A"));
        assert_eq!(literal("=(#N/A)>0").as_deref(), Some("#N/A"));
        assert_eq!(literal("=\"#DIV/\"&\"0!\"").as_deref(), Some("'#DIV/0!"));
        for formula in [
            "=A1",
            "=1+A1",
            "=ABS(A1)",
            "=RAND()",
            "=\"a\"&A1",
            "=A1>0",
            "=#N/A+A1",
            "=LEFT(A1,2)",
            "=((1)",
        ] {
            assert_eq!(literal(formula), None);
        }
        assert_eq!(literal("=DATE(1904,1,1)").as_deref(), Some("1462"));
        let formatted = "=TEXT(DATE(2026,11,15),\"yyyy年m月d日\")";
        assert_eq!(literal(formatted).as_deref(), Some("'2026年11月15日"));
        assert_eq!(literal("=HOUR(TIME(12,30,0))").as_deref(), Some("12"));
        assert_eq!(
            cached_filter_literal("=DATE(1904,1,1)", DateSystem::Excel1904, &mut engine).as_deref(),
            Some("0")
        );
        assert_eq!(
            cached_filter_literal(formatted, DateSystem::Excel1904, &mut engine).as_deref(),
            Some("'2026年11月15日")
        );
    }

    #[test]
    fn worksheet_filter_controls_subtotal_without_a_table() {
        use crate::date_format::DateSystem;
        for system in [DateSystem::Excel1900, DateSystem::Excel1904] {
            assert_worksheet_filter_subtotals(system);
        }
    }

    fn assert_worksheet_filter_subtotals(system: crate::date_format::DateSystem) {
        let mut doc = Document::new(Kind::Spreadsheet);
        doc.date_system = system;
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        for (row, filter_value, amount) in [
            (1, "部門", "10"),
            (2, "西", "100"),
            (3, "が🦀_x0041_", "20"),
            (4, "か\u{3099}🦀_x0041_", "30"),
        ] {
            sheets[0].ensure_cell(row, 1).input = filter_value.into();
            sheets[0].ensure_cell(row, 8).input = amount.into();
        }
        for (row, top, bottom) in [
            (1, "上位", "下位"),
            (2, "4", "4"),
            (3, "5", "3"),
            (4, "5", "3"),
        ] {
            sheets[0].ensure_cell(row, 2).input = top.into();
            sheets[0].ensure_cell(row, 3).input = bottom.into();
        }
        let serial = |date| {
            crate::date_format::iso_cell_in(date, system)
                .unwrap()
                .0
                .to_string()
        };
        let start = "2026-11-01T00:00:00";
        let end = "2026-12-01T00:00:00";
        sheets[0].ensure_cell(1, 4).input = "日付".into();
        for (row, date) in [(2, end), (3, "2026-11-15T12:30:00"), (4, start)] {
            let cell = sheets[0].ensure_cell(row, 4);
            cell.input = serial(date);
            cell.style.number_format = "yyyy-mm-dd hh:mm:ss".into();
        }
        sheets[0].ensure_cell(1, 5).input = "別年の日付".into();
        for (row, date) in [(2, "2026-09-30"), (3, "2024-10-01"), (4, "2025-12-31")] {
            let cell = sheets[0].ensure_cell(row, 5);
            cell.input = serial(date);
            cell.style.number_format = "yyyy-mm-dd".into();
        }
        sheets[0].hidden_rows.extend([1, 2, 4]);
        sheets[0].ensure_cell(4, 6).input = "5".into();
        sheets[0].ensure_cell(4, 2).input = "=F4".into();
        sheets[0].ensure_cell(1, 7).input = "割合".into();
        sheets[0].ensure_cell(1, 9).input = "計算結果".into();
        sheets[0].ensure_cell(2, 9).input = "=1".into();
        for row in [3, 4] {
            let cell = sheets[0].ensure_cell(row, 9);
            cell.input = if row == 3 { "=#N/A+1" } else { "#N/A" }.into();
            cell.style.number_format = "0;0;0;\"項目\"@".into();
        }
        sheets[0].ensure_cell(1, 10).input = "空文字列".into();
        sheets[0].ensure_cell(2, 10).input = "=\"対象外\"".into();
        for row in [3, 4] {
            sheets[0].ensure_cell(row, 10).input = "=\"\"".into();
        }
        sheets[0].ensure_cell(1, 11).input = "数値と文字列".into();
        for (row, formula) in [(2, "=1"), (3, "=\"'1\""), (4, "=\"'1\"")] {
            let cell = sheets[0].ensure_cell(row, 11);
            cell.input = formula.into();
            cell.style.number_format = "0.00;0.00;0.00;\"文字\"@".into();
        }
        for (row, input) in [
            (1, "数値定数"),
            (2, "=(2)"),
            (3, "=ABS(-1)"),
            (4, "=ROUND(1.04,0)"),
        ] {
            sheets[0].ensure_cell(row, 12).input = input.into();
        }
        sheets[0].ensure_cell(1, 13).input = "日付文字列".into();
        for (row, month, day) in [(2, 12, 1), (3, 11, 15), (4, 11, 15)] {
            sheets[0].ensure_cell(row, 13).input = format!(
                "=CONCATENATE(TEXT(DATE(2026,{month},{day}),\"yyyy年m月d日\"),UNICHAR(129408))"
            );
        }
        sheets[0].ensure_cell(1, 14).input = "同じシートの参照".into();
        for row in 2..=4 {
            sheets[0].ensure_cell(row, 14).input = format!("=$M${row}");
            sheets[0].ensure_cell(row, 15).input = format!("=N{row}");
        }
        sheets[0].ensure_cell(1, 16).input = "空セルの参照".into();
        sheets[0].ensure_cell(2, 17).input = "=\"\"".into();
        for row in 2..=4 {
            sheets[0].ensure_cell(row, 16).input = format!("=Q{row}");
            sheets[0].ensure_cell(row, 18).input = format!("='集計 元'!$A${row}");
        }
        sheets[0].ensure_cell(1, 18).input = "別シートの参照".into();
        for (row, number) in [(2, "0.25"), (3, "0.5"), (4, "0.5")] {
            let cell = sheets[0].ensure_cell(row, 7);
            cell.input = number.into();
            cell.style.number_format = "0.0%".into();
        }
        sheets[0].ensure_cell(5, 8).input = "=SUBTOTAL(9,H1:H4)".into();
        sheets[0].ensure_cell(6, 8).input = "=SUBTOTAL(109,H1:H4)".into();
        let mut source = Sheet::new("集計 元");
        source.ensure_cell(2, 1).input = "対象外".into();
        for row in 3..=4 {
            source.ensure_cell(row, 1).input = "東京🦀".into();
        }
        sheets.push(source);
        doc.recalculate();
        let package = crate::formats::xlsx::write(&doc).unwrap();
        let part = "xl/worksheets/wxele-sheet1.xml";
        let mut values = Element::new("filters");
        values.push(Element::new("filter").with("val", "が_xD83E__xDD80__x005F_x0041_"));
        let mut percentages = Element::new("filters");
        percentages.push(Element::new("filter").with("val", "50.0%"));
        let mut errors = Element::new("filters");
        errors.push(Element::new("filter").with("val", "#N/A"));
        let mut numeric_text = Element::new("filters");
        numeric_text.push(Element::new("filter").with("val", "文字'1"));
        let mut numeric_literal = Element::new("filters");
        numeric_literal.push(Element::new("filter").with("val", "1"));
        let mut date_text = Element::new("filters");
        date_text.push(Element::new("filter").with("val", "2026年11月15日🦀"));
        let top = Element::new("top10")
            .with("val", "2")
            .with("filterVal", "5");
        let bottom = Element::new("top10")
            .with("top", "0")
            .with("percent", "1")
            .with("val", "50")
            .with("filterVal", "3");
        let above_average = Element::new("dynamicFilter")
            .with("type", "aboveAverage")
            .with("val", "4");
        let below_average = Element::new("dynamicFilter")
            .with("type", "belowAverage")
            .with("val", "4");
        let month = Element::new("dynamicFilter")
            .with("type", "thisMonth")
            .with("val", &serial(start))
            .with("maxVal", &serial(end));
        let iso_month = Element::new("dynamicFilter")
            .with("type", "thisMonth")
            .with("valIso", start)
            .with("maxValIso", end);
        let mixed_month = Element::new("dynamicFilter")
            .with("type", "thisMonth")
            .with("valIso", start)
            .with("maxVal", &serial(end));
        let mut month_group = Element::new("filters");
        month_group.push(
            Element::new("dateGroupItem")
                .with("dateTimeGrouping", "month")
                .with("year", "2026")
                .with("month", "11"),
        );
        let mut minute_groups = Element::new("filters");
        for (day, hour, minute) in [("1", "0", "0"), ("15", "12", "30")] {
            minute_groups.push(
                Element::new("dateGroupItem")
                    .with("dateTimeGrouping", "minute")
                    .with("year", "2026")
                    .with("month", "11")
                    .with("day", day)
                    .with("hour", hour)
                    .with("minute", minute),
            );
        }
        for (column_id, condition) in [
            ("0", values),
            ("1", top),
            ("2", bottom),
            ("1", above_average),
            ("2", below_average),
            ("3", month),
            ("3", iso_month),
            ("3", mixed_month),
            ("3", month_group),
            ("3", minute_groups),
            ("3", Element::new("dynamicFilter").with("type", "M11")),
            ("4", Element::new("dynamicFilter").with("type", "Q4")),
            ("6", percentages),
            ("8", errors),
            ("9", Element::new("filters").with("blank", "1")),
            ("9", {
                let mut filter = Element::new("customFilters");
                filter.push(Element::new("customFilter").with("val", ""));
                filter
            }),
            ("10", numeric_text),
            ("11", numeric_literal),
            ("12", date_text),
            ("14", {
                let mut filter = Element::new("filters");
                filter.push(Element::new("filter").with("val", "2026年11月15日🦀"));
                filter
            }),
            ("15", {
                let mut filter = Element::new("filters");
                filter.push(Element::new("filter").with("val", "0"));
                filter
            }),
            ("15", {
                let mut filter = Element::new("customFilters");
                filter.push(
                    Element::new("customFilter")
                        .with("operator", "notEqual")
                        .with("val", ""),
                );
                filter
            }),
            ("17", {
                let mut filter = Element::new("filters");
                filter.push(Element::new("filter").with("val", "東京🦀"));
                filter
            }),
            ("0", {
                let mut filter = Element::new("customFilters").with("and", "1");
                filter.push(
                    Element::new("customFilter")
                        .with("operator", "greaterThanOrEqual")
                        .with("val", "が_xD83E__xDD80__x005F_x0041_"),
                );
                filter.push(
                    Element::new("customFilter")
                        .with("operator", "lessThan")
                        .with("val", "き"),
                );
                filter
            }),
        ] {
            let mut package = package.clone();
            let mut worksheet = package.get(part).unwrap();
            if column_id == "3" {
                let date_group = condition.local() == "dynamicFilter"
                    || condition
                        .elements()
                        .any(|entry| entry.local() == "dateGroupItem");
                for cell in worksheet
                    .child_mut("sheetData")
                    .unwrap()
                    .elements_mut()
                    .flat_map(Element::elements_mut)
                {
                    let formula = match cell.attr("r") {
                        Some("D2") if date_group => {
                            cell.remove_attribute("s");
                            "DATE(2026,11,15)+TIME(12,30,0)"
                        }
                        Some("D2") => "EOMONTH(DATE(2026,11,15),0)+1",
                        Some("D3") => "DATEVALUE(\"2026-11-15\")+TIMEVALUE(\"12:30:00\")",
                        Some("D4") => "EDATE(DATE(2026,10,1),1)",
                        _ => continue,
                    };
                    cell.remove("v");
                    cell.push(cell.value_child("f", formula));
                }
            }
            if column_id == "10" {
                let mut shared = Element::new("sst");
                let mut item = Element::new("si");
                item.push(item.value_child("t", "'1"));
                shared.push(item);
                package.put("xl/sharedStrings.xml", &shared);
                for cell in worksheet
                    .child_mut("sheetData")
                    .unwrap()
                    .elements_mut()
                    .flat_map(Element::elements_mut)
                    .filter(|cell| matches!(cell.attr("r"), Some("K3" | "K4")))
                {
                    cell.remove("v");
                    if cell.attr("r") == Some("K3") {
                        cell.set("t", "s");
                        cell.push(cell.value_child("v", "0"));
                    } else {
                        cell.set("t", "inlineStr");
                        let mut inline = cell.new_child("is");
                        inline.push(inline.value_child("t", "'1"));
                        cell.push(inline);
                    }
                }
            }
            if let Some(columns) = match column_id {
                "9" => Some("J"),
                "11" => Some("L"),
                "12" => Some("M"),
                "14" => Some("MNO"),
                "15" => Some("PQ"),
                "17" => Some("R"),
                _ => None,
            } {
                for cell in worksheet
                    .child_mut("sheetData")
                    .unwrap()
                    .elements_mut()
                    .flat_map(Element::elements_mut)
                    .filter(|cell| {
                        cell.attr("r").is_some_and(|address| {
                            address
                                .strip_prefix(|ch| columns.contains(ch))
                                .is_some_and(|row| matches!(row, "2" | "3" | "4"))
                        })
                    })
                {
                    cell.remove("v");
                }
            }
            let mut filter = Element::new("autoFilter").with("ref", "A1:R4");
            filter.push(
                Element::new("filterColumn")
                    .with("colId", "7")
                    .with("hiddenButton", "1"),
            );
            let mut column = Element::new("filterColumn").with("colId", column_id);
            column.push(condition);
            filter.push(column);
            crate::formats::xlsx::replace_ordered(&mut worksheet, filter);
            if column_id == "8" {
                let cell = worksheet
                    .child_mut("sheetData")
                    .unwrap()
                    .elements_mut()
                    .flat_map(Element::elements_mut)
                    .find(|cell| cell.attr("r") == Some("I3"))
                    .unwrap();
                cell.remove("v");
            }
            package.put(part, &worksheet);
            let mut doc = crate::formats::xlsx::read(package).unwrap();
            if column_id == "0" {
                // Older recovery data can retain the original input without
                // the original style of a standard-format cell.
                let Content::Sheets(sheets) = &mut doc.content else {
                    panic!()
                };
                sheets[0].cells.get_mut("A4").unwrap().original_style = None;
            }
            doc.recalculate();
            if column_id == "17" {
                let mut renamed = doc.clone();
                assert!(crate::sheet_rename::apply(&mut renamed, 1, "参照 元").unwrap());
                let Content::Sheets(sheets) = &renamed.content else {
                    panic!()
                };
                assert_eq!(sheets[0].cell(5, 8).unwrap().number(), Some(60.));
                assert_eq!(sheets[0].cell(6, 8).unwrap().number(), Some(20.));
                assert!(sheets[0].cell(3, 18).unwrap().input.contains("参照 元"));
            }
            if matches!(
                column_id,
                "0" | "3" | "8" | "9" | "10" | "11" | "12" | "14" | "15" | "17"
            ) {
                let Content::Sheets(sheets) = &doc.content else {
                    panic!()
                };
                assert_eq!(sheets[0].cell(5, 8).unwrap().number(), Some(60.));
            }
            let package = crate::formats::xlsx::write(&doc).unwrap();
            assert!(package.get(part).unwrap().child("autoFilter").is_some());
            let mut doc = crate::formats::xlsx::read(package).unwrap();
            doc.recalculate();
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(sheets[0].cell(5, 8).unwrap().number(), Some(60.));
            assert_eq!(sheets[0].cell(6, 8).unwrap().number(), Some(20.));
            if column_id == "1" {
                let Content::Sheets(sheets) = &mut doc.content else {
                    panic!()
                };
                sheets[0].ensure_cell(4, 6).input = "1".into();
                doc.recalculate();
                let Content::Sheets(sheets) = &doc.content else {
                    panic!()
                };
                assert_eq!(sheets[0].cell(4, 2).unwrap().number(), Some(1.));
                assert_eq!(sheets[0].cell(5, 8).unwrap().number(), Some(60.));
            }
        }
    }

    #[test]
    fn xlsx_writer_updates_only_local_cache_definitions() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].name = "売上Data".into();
        for (row, col, input) in [
            (2, 1, "日本語"),
            (2, 2, "12.5"),
            (2, 3, "=TRUE()"),
            (3, 2, "=NA()"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        doc.recalculate();
        let mut package = crate::formats::xlsx::write(&doc).unwrap();
        let mut book = package.get(WORKBOOK).unwrap();
        let sheet = book
            .child("sheets")
            .unwrap()
            .elements()
            .next()
            .unwrap()
            .attr("name")
            .unwrap()
            .to_owned();
        let mut rels = package.get(WORKBOOK_RELS).unwrap();
        let mut caches = Element::new("pivotCaches");
        for (i, kind) in [(1, "worksheet"), (2, "external")] {
            let id = format!("rIdPivot{i}");
            caches.push(
                Element::new("pivotCache")
                    .with("cacheId", &i.to_string())
                    .with("r:id", &id),
            );
            rels.push(Element::new("Relationship").with("Id", &id)
                .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition")
                .with("Target", &format!("pivotCache/cache{i}.xml")));
            let mut cache = Element::new("pivotCacheDefinition")
                .with("recordCount", "2")
                .with(
                    "xmlns:r",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                )
                .with("r:id", "rIdRecords");
            let mut source = Element::new("cacheSource").with("type", kind);
            source.push(
                Element::new("worksheetSource")
                    .with("sheet", &sheet)
                    .with("ref", "A1:C3"),
            );
            cache.push(source);
            let mut fields = Element::new("cacheFields");
            for field in ["分類", "金額", "地域"] {
                let mut entry = Element::new("cacheField").with("name", field);
                if field == "分類" {
                    let mut shared = Element::new("sharedItems");
                    shared.push(Element::new("s").with("v", "日本語"));
                    entry.push(shared);
                }
                fields.push(entry);
            }
            cache.push(fields);
            package.put(&format!("xl/pivotCache/cache{i}.xml"), &cache);
        }
        book.push(caches);
        package.put(WORKBOOK, &book);
        package.put(WORKBOOK_RELS, &rels);
        let sheet_part = "xl/worksheets/wxele-sheet1.xml";
        let mut sheet_rels = Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        );
        sheet_rels.push(Element::new("Relationship").with("Id", "rIdPivotTable")
            .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable")
            .with("Target", "../pivotTables/pivotTable1.xml"));
        package.put(&relpath(sheet_part), &sheet_rels);
        let mut table = Element::new("pivotTableDefinition")
            .with("cacheId", "1")
            .with("name", "売上集計");
        table.push(Element::new("location").with("ref", "D3:E6"));
        for (axis, field, key, index) in [
            ("rowFields", "field", "x", "0"),
            ("colFields", "field", "x", "-2"),
            ("dataFields", "dataField", "fld", "1"),
            ("pageFields", "pageField", "fld", "2"),
        ] {
            let mut list = Element::new(axis);
            list.push(Element::new(field).with(key, index));
            table.push(list);
        }
        package.put("xl/pivotTables/pivotTable1.xml", &table);
        let records = "xl/pivotCache/records.xml";
        let raw_records = "<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><b v=\"1\"/></r><r><m/><e v=\"#N/A\"/><m/></r></pivotCacheRecords>";
        package
            .parts
            .insert(records.into(), raw_records.as_bytes().to_vec());
        let mut cache_rels = Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        );
        cache_rels.push(Element::new("Relationship").with("Id", "rIdRecords")
            .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords")
            .with("Target", "records.xml"));
        package.put(&relpath("xl/pivotCache/cache1.xml"), &cache_rels);
        let external = package.parts["xl/pivotCache/cache2.xml"].clone();
        for enabled in [true, false] {
            doc.package = Some(package.into());
            doc.pivot_refresh_on_load = Some(enabled);
            package = crate::formats::xlsx::write(&doc).unwrap();
            let caches = local_caches(&package).unwrap();
            assert_eq!(caches.len(), 1);
            assert_eq!(caches[0].refresh_on_load, enabled);
            let tables = sheet_tables(&package, sheet_part, &Default::default()).unwrap();
            assert_eq!(tables.len(), 1);
            assert_eq!(tables[0].name, "売上集計");
            assert_eq!(tables[0].location, "D3:E6");
            assert_eq!(tables[0].source, Some(format!("{sheet}!A1:C3")));
            assert_eq!(tables[0].rows, ["分類"]);
            assert_eq!(tables[0].columns, ["値"]);
            assert_eq!(tables[0].values, ["金額"]);
            assert_eq!(tables[0].filters, ["地域"]);
            assert_eq!(
                package.get(&caches[0].part).unwrap().attr("recordCount"),
                Some("2")
            );
            assert_eq!(package.parts["xl/pivotCache/cache2.xml"], external);
            assert_eq!(package.parts[records], raw_records.as_bytes());
        }
        doc.package = Some(package.into());
        assert_eq!(compare_local_records(&doc).unwrap().matching, 1);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "13".into();
        doc.recalculate();
        assert_eq!(compare_local_records(&doc).unwrap().changed, 1);

        let mut package = doc.package.take().unwrap().as_ref().clone();
        let mut table = package.get("xl/pivotTables/pivotTable1.xml").unwrap();
        table.remove("colFields");
        table.remove("pageFields");
        let location = table.child_mut("location").unwrap();
        location.set("ref", "D3:E5");
        location.set("firstDataRow", "1");
        location.set("firstDataCol", "1");
        package.put("xl/pivotTables/pivotTable1.xml", &table);
        package.parts.insert(records.into(),
            "<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><s v=\"東\"/></r><r><x v=\"0\"/><n v=\"7.5\"/><m/></r></pivotCacheRecords>".as_bytes().to_vec());
        doc.package = Some(package.into());
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].source_part = Some(sheet_part.into());
        for (row, col, value) in [
            (2, 3, "東"),
            (3, 1, "日本語"),
            (3, 2, "8"),
            (4, 4, "日本語"),
            (4, 5, "20"),
            (5, 4, "総計"),
            (5, 5, "20"),
        ] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        doc.recalculate();
        let plan = prepare_refresh(&doc, 0, (4, 4)).unwrap();
        assert_eq!(plan.output[&0], [(4, 5, 21.), (5, 5, 21.)]);
        assert!(detail_sheet(&doc, 0, (4, 4)).is_err());
        for row in [4, 5] {
            let detail = detail_sheet(&doc, 0, (row, 5)).unwrap();
            assert_eq!(detail.cell(2, 1).unwrap().input, "'日本語");
            assert!(detail.cell(1, 1).unwrap().style.wrap);
            assert!(detail.cell(2, 1).unwrap().style.wrap);
            assert!(!detail.cell(2, 2).unwrap().style.wrap);
            assert_eq!(detail.cell(2, 2).unwrap().input, "12.5");
            assert_eq!(detail.cell(3, 2).unwrap().input, "7.5");
        }
        {
            let mut zero = doc.clone();
            let package = std::sync::Arc::make_mut(zero.package.as_mut().unwrap());
            let part = "xl/pivotTables/pivotTable1.xml";
            let mut table = package.get(part).unwrap();
            table.set("showError", "1");
            table.set("errorCaption", "集計なし");
            let location = table.child_mut("location").unwrap();
            location.set("firstDataRow", " 1 ");
            location.set("firstDataCol", " 1 ");
            package.put(part, &table);
            let Content::Sheets(sheets) = &mut zero.content else {
                panic!()
            };
            sheets[0].ensure_cell(3, 2).input = "-13".into();
            sheets[0].ensure_cell(8, 7).input = "=ISERROR(E4)".into();
            zero.recalculate();
            prepare_display_change(&zero, 0, (4, 4), 0, DisplayMode::GrandPercent)
                .unwrap()
                .apply(&mut zero);
            let saved = crate::formats::xlsx::write(&zero).unwrap();
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            for row in [4, 5] {
                let cell = sheets[0].cell(row, 5).unwrap();
                assert_eq!((cell.value_type, cell.value.as_str()), (16, "#DIV/0!"));
                assert_eq!(cell.display, "集計なし");
            }
            assert_eq!(sheets[0].cell(8, 7).unwrap().value, "TRUE");
            let multiline = "集計なし\n対象期間\t_x000A_";
            let (edit_part, xml) = edit_caption(
                &reopened,
                0,
                (4, 4),
                CaptionKind::Error,
                true,
                Some(multiline),
            )
            .unwrap()
            .unwrap();
            reopened.pivot_record_edits.insert(edit_part, xml);
            let saved = crate::formats::xlsx::write(&reopened).unwrap();
            let table = saved.get(part).unwrap();
            assert_eq!(
                table.attr("errorCaption"),
                Some("集計なし_x000A_対象期間_x0009__x005F_x000A_")
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].display_cell(4, 5).unwrap().display, multiline);
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            let sheet = &mut sheets[0];
            sheet.print.range = "E4".into();
            sheet.print.fit_width = false;
            sheet.widths.insert(5, 240.);
            let mut engine = crate::layout::TextEngine::default();
            crate::cells::autofit_rows(sheet, 4, 4, &mut engine).unwrap();
            let pages = crate::layout::pages(&reopened, &mut engine).unwrap();
            let baseline = |text| {
                pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        crate::layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                        _ => None,
                    })
                    .unwrap()
            };
            assert!(baseline("集") < baseline("対"));
            let (edit_part, xml) =
                edit_caption(&reopened, 0, (4, 4), CaptionKind::Error, true, Some(""))
                    .unwrap()
                    .unwrap();
            reopened.pivot_record_edits.insert(edit_part, xml);
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].display_cell(4, 5).unwrap().display, "");
            assert_eq!(sheets[0].cell(8, 7).unwrap().value, "TRUE");
            let (part, xml) = edit_caption(&reopened, 0, (4, 4), CaptionKind::Error, false, None)
                .unwrap()
                .unwrap();
            reopened.pivot_record_edits.insert(part, xml);
            reopened.recalculate();
            let saved = crate::formats::xlsx::write(&reopened).unwrap();
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].display_cell(4, 5).unwrap().display, "#DIV/0!");
            assert_eq!(sheets[0].cell(8, 7).unwrap().value, "TRUE");
            sheets[0].ensure_cell(3, 2).input = "8".into();
            reopened.recalculate();
            let recovered = prepare_refresh(&reopened, 0, (4, 4)).unwrap();
            assert_eq!(recovered.output[&0], [(4, 5, 1.), (5, 5, 1.)]);
        }
        {
            let mut edited = doc.clone();
            let average =
                prepare_aggregate_change(&edited, 0, (4, 4), 0, Aggregate::Average).unwrap();
            assert_eq!(average.output[&0], [(4, 5, 10.5), (5, 5, 10.5)]);
            average.apply(&mut edited);
            let saved = crate::formats::xlsx::write(&edited).unwrap();
            let table = saved.get("xl/pivotTables/pivotTable1.xml").unwrap();
            assert_eq!(
                table
                    .child("dataFields")
                    .unwrap()
                    .child("dataField")
                    .unwrap()
                    .attr("subtotal"),
                Some("average")
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert!(!prepare_refresh(&reopened, 0, (4, 4)).unwrap().has_changes());
        }
        for mode in [DisplayMode::RowPercent, DisplayMode::Index] {
            let mut single_axis = doc.clone();
            let changed = prepare_display_change(&single_axis, 0, (4, 4), 0, mode).unwrap();
            assert_eq!(changed.output[&0], [(4, 5, 1.), (5, 5, 1.)]);
            changed.apply(&mut single_axis);
            let saved = crate::formats::xlsx::write(&single_axis).unwrap();
            let mut reloaded = crate::formats::xlsx::read(saved).unwrap();
            reloaded.recalculate();
            assert!(!prepare_refresh(&reloaded, 0, (4, 4)).unwrap().has_changes());
        }
        let mut locked = doc.clone();
        let package = std::sync::Arc::make_mut(locked.package.as_mut().unwrap());
        let cache = "xl/pivotCache/cache1.xml";
        let mut definition = package.get(cache).unwrap();
        definition.set("enableRefresh", " false ");
        package.put(cache, &definition);
        assert!(local_caches(package).unwrap().is_empty());
        let table = table_at(
            package,
            "xl/worksheets/wxele-sheet1.xml",
            &doc.pivot_record_edits,
            (4, 4),
        )
        .unwrap();
        assert_eq!(
            local_cache_for_table(&locked, &table)
                .unwrap()
                .refresh_schedule(&locked)
                .unwrap_err(),
            "このピボットキャッシュの更新は無効です"
        );
        assert_eq!(
            source_selection(&locked, 0, (4, 4)).unwrap(),
            (0, (1, 1, 3, 3))
        );
        assert!(prepare_refresh(&locked, 0, (4, 4)).is_err());
        let package = std::sync::Arc::make_mut(locked.package.as_mut().unwrap());
        let mut table_xml = package.get(&table.part).unwrap();
        table_xml.set("enableDrill", " false ");
        package.put(&table.part, &table_xml);
        assert_eq!(
            detail_sheet(&locked, 0, (4, 5)).err().as_deref(),
            Some("このピボットでは明細表示が無効です")
        );

        let mut case_variant = doc.clone();
        let package = std::sync::Arc::make_mut(case_variant.package.as_mut().unwrap());
        let mut definition = package.get(cache).unwrap();
        let source = definition.child_mut("cacheSource").unwrap();
        source.set("type", " worksheet ");
        let worksheet = source.child_mut("worksheetSource").unwrap();
        worksheet.set("sheet", "売上DATA");
        worksheet.set("ref", " A1:C3 ");
        package.put(cache, &definition);
        let mut table_xml = package.get(&table.part).unwrap();
        let location = table_xml.child_mut("location").unwrap();
        let padded_location = format!(" {} ", location.attr("ref").unwrap());
        location.set("ref", &padded_location);
        package.put(&table.part, &table_xml);
        assert_eq!(
            source_selection(&case_variant, 0, (4, 4)).unwrap(),
            (0, (1, 1, 3, 3))
        );
        assert!(
            prepare_refresh(&case_variant, 0, (4, 4))
                .unwrap()
                .has_changes()
        );
        let saved = crate::formats::xlsx::write(&case_variant).unwrap();
        let stored = saved.get(cache).unwrap();
        let worksheet = stored
            .child("cacheSource")
            .unwrap()
            .child("worksheetSource")
            .unwrap();
        assert_eq!(worksheet.attr("sheet"), Some("売上DATA"));
        assert_eq!(worksheet.attr("ref"), Some(" A1:C3 "));
        assert_eq!(
            saved
                .get(&table.part)
                .unwrap()
                .child("location")
                .unwrap()
                .attr("ref"),
            Some(padded_location.as_str())
        );

        let mut linked = doc.clone();
        let package = std::sync::Arc::make_mut(linked.package.as_mut().unwrap());
        let workbook = package.get(WORKBOOK).unwrap();
        let sheet_id = workbook
            .child("sheets")
            .unwrap()
            .child("sheet")
            .unwrap()
            .attr("r:id")
            .unwrap();
        let mut workbook_links = package.get(WORKBOOK_RELS).unwrap();
        workbook_links
            .elements_mut()
            .find(|relation| relation.attr("Id") == Some(sheet_id))
            .unwrap()
            .set("Target", "/xl/worksheets/wxele-sheet1.xml");
        package.put(WORKBOOK_RELS, &workbook_links);
        let mut definition = package.get(cache).unwrap();
        let source = definition
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap();
        source.remove_attribute("sheet");
        source.set("r:id", "rIdSourceSheet");
        package.put(cache, &definition);
        let rel_path = relpath(cache);
        let mut links = package.get(&rel_path).unwrap();
        links.push(
            Element::new("Relationship")
                .with("Id", "rIdSourceSheet")
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet",
                )
                .with("Target", "../worksheets/wxele-sheet1.xml"),
        );
        package.put(&rel_path, &links);
        assert_eq!(
            source_selection(&linked, 0, (4, 4)).unwrap(),
            (0, (1, 1, 3, 3))
        );
        let linked_plan = prepare_refresh(&linked, 0, (4, 4)).unwrap();
        assert!(linked_plan.has_changes());
        linked_plan.apply(&mut linked);
        let saved = crate::formats::xlsx::write(&linked).unwrap();
        assert_eq!(
            saved
                .get(&rel_path)
                .unwrap()
                .elements()
                .find(|relation| relation.attr("Id") == Some("rIdSourceSheet"))
                .unwrap()
                .attr("Target"),
            Some("../worksheets/wxele-sheet1.xml")
        );
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert!(!prepare_refresh(&reopened, 0, (4, 4)).unwrap().has_changes());
        let resolved = local_cache_for_table(&reopened, &table).unwrap();
        assert_eq!(resolved.source_range_label(), "売上Data!A1:C3");
        let mut sorted = reopened.clone();
        let Content::Sheets(sheets) = &mut sorted.content else {
            panic!()
        };
        for column in 1..=3 {
            let first = crate::model::address(2, column);
            let second = crate::model::address(3, column);
            let a = sheets[0].cells.remove(&first);
            let b = sheets[0].cells.remove(&second);
            sheets[0].cells.extend(b.map(|cell| (first, cell)));
            sheets[0].cells.extend(a.map(|cell| (second, cell)));
        }
        sheets[0].ensure_cell(2, 2).input = "80".into();
        sorted.recalculate();
        let sorted_plan = prepare_refresh(&sorted, 0, (4, 4)).unwrap();
        assert!(sorted_plan.has_changes());
        sorted_plan.apply(&mut sorted);
        let Content::Sheets(sheets) = &sorted.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(93.));
        let mut sorted =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&sorted).unwrap()).unwrap();
        sorted.recalculate();
        assert_eq!(compare_local_records(&sorted).unwrap().matching, 1);
        assert!(!prepare_refresh(&sorted, 0, (4, 4)).unwrap().has_changes());
        let mut shifted = reopened.clone();
        use crate::sheet_edit::{self, Action, Axis};
        for (item_type, cached_value, input, aggregate, old_total, new_total, system) in [
            (
                "e",
                "#N/A",
                "=NA()",
                "count",
                "2",
                1.,
                crate::date_format::DateSystem::Excel1900,
            ),
            (
                "d",
                "1904-01-02T12:00:00",
                "1.5",
                "sum",
                "9.5",
                8.,
                crate::date_format::DateSystem::Excel1904,
            ),
        ] {
            let mut typed_source = reopened.clone();
            typed_source.date_system = system;
            let package = std::sync::Arc::make_mut(typed_source.package.as_mut().unwrap());
            let mut cached = package.get(records).unwrap();
            let first_record = cached.elements_mut().next().unwrap();
            *first_record.elements_mut().nth(1).unwrap() =
                Element::new(item_type).with("v", cached_value);
            package.put(records, &cached);
            let table_path = "xl/pivotTables/pivotTable1.xml";
            let mut table = package.get(table_path).unwrap();
            table
                .child_mut("dataFields")
                .unwrap()
                .child_mut("dataField")
                .unwrap()
                .set("subtotal", aggregate);
            package.put(table_path, &table);
            let Content::Sheets(sheets) = &mut typed_source.content else {
                panic!()
            };
            sheets[0].ensure_cell(2, 2).input = input.into();
            sheets[0].ensure_cell(4, 5).input = old_total.into();
            sheets[0].ensure_cell(5, 5).input = old_total.into();
            typed_source.recalculate();
            sheet_edit::apply(&mut typed_source, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
            let saved = crate::formats::xlsx::write(&typed_source).unwrap();
            assert_eq!(saved.get(records).unwrap().attr("count"), Some("1"));
            let mut typed_source = crate::formats::xlsx::read(saved).unwrap();
            typed_source.recalculate();
            assert_eq!(compare_local_records(&typed_source).unwrap().matching, 1);
            let Content::Sheets(sheets) = &typed_source.content else {
                panic!()
            };
            assert_eq!(sheets[0].cell(3, 5).unwrap().number(), Some(new_total));
            assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(new_total));
        }

        sheet_edit::apply(&mut shifted, 0, Axis::Row, Action::Insert, 1, 2).unwrap();
        sheet_edit::apply(&mut shifted, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
        assert_eq!(
            source_selection(&shifted, 0, (6, 5)).unwrap(),
            (0, (3, 2, 5, 4))
        );
        assert!(!prepare_refresh(&shifted, 0, (6, 5)).unwrap().has_changes());
        let before = serde_json::to_vec(&shifted).unwrap();
        assert!(sheet_edit::apply(&mut shifted, 0, Axis::Row, Action::Delete, 3, 1).is_err());
        assert_eq!(serde_json::to_vec(&shifted).unwrap(), before);
        let mut shifted =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&shifted).unwrap()).unwrap();
        shifted.recalculate();
        assert_eq!(
            source_selection(&shifted, 0, (6, 5)).unwrap(),
            (0, (3, 2, 5, 4))
        );
        assert!(!prepare_refresh(&shifted, 0, (6, 5)).unwrap().has_changes());
        sheet_edit::apply(&mut shifted, 0, Axis::Row, Action::Delete, 4, 1).unwrap();
        assert_eq!(
            source_selection(&shifted, 0, (5, 5)).unwrap(),
            (0, (3, 2, 4, 4))
        );
        let Content::Sheets(sheets) = &shifted.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(5, 6).unwrap().number(), Some(8.));
        let mut shrunk =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&shifted).unwrap()).unwrap();
        shrunk.recalculate();
        assert!(!prepare_refresh(&shrunk, 0, (5, 5)).unwrap().has_changes());
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].visibility = crate::model::SheetVisibility::Hidden;
        assert_eq!(
            resolved.source_selection(&reopened).unwrap_err(),
            "元データのシートは非表示です"
        );
        assert!(resolved.refresh_schedule(&reopened).is_ok());
        assert!(!prepare_refresh(&reopened, 0, (4, 4)).unwrap().has_changes());
        let package = std::sync::Arc::make_mut(reopened.package.as_mut().unwrap());
        links
            .elements_mut()
            .find(|relation| relation.attr("Id") == Some("rIdSourceSheet"))
            .unwrap()
            .set("TargetMode", "External");
        package.put(&rel_path, &links);
        assert!(source_selection(&reopened, 0, (4, 4)).is_err());

        let mut named = doc.clone();
        let package = std::sync::Arc::make_mut(named.package.as_mut().unwrap());
        let mut book = package.get(WORKBOOK).unwrap();
        let formula = format!("'{}'!$A$1:$C$3", sheet.replace('\'', "''"));
        let mut definitions = Element::new("definedNames");
        definitions.push(Element::value("definedName", &formula).with("name", "売上範囲"));
        book.push(definitions);
        package.put(WORKBOOK, &book);
        let cache_path = "xl/pivotCache/cache1.xml";
        let mut definition = package.get(cache_path).unwrap();
        let source = definition
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap();
        source.remove_attribute("ref");
        source.remove_attribute("sheet");
        source.set("name", "売上範囲");
        package.put(cache_path, &definition);
        assert_eq!(compare_local_records(&named).unwrap().changed, 1);
        let named_plan = prepare_refresh(&named, 0, (4, 4)).unwrap();
        assert_eq!(named_plan.output, plan.output);
        let mut scoped = named.clone();
        let package = std::sync::Arc::make_mut(scoped.package.as_mut().unwrap());
        let mut book = package.get(WORKBOOK).unwrap();
        let definition = book
            .child_mut("definedNames")
            .unwrap()
            .child_mut("definedName")
            .unwrap();
        definition.set("localSheetId", "0");
        definition.children = vec![super::super::Node::Text("$A$1:$C$3".into())];
        package.put(WORKBOOK, &book);
        let mut cache = package.get(cache_path).unwrap();
        cache
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap()
            .set("sheet", &sheet);
        package.put(cache_path, &cache);
        assert_eq!(
            source_selection(&scoped, 0, (4, 4)).unwrap(),
            (0, (1, 1, 3, 3))
        );
        assert_eq!(
            prepare_refresh(&scoped, 0, (4, 4)).unwrap().output,
            plan.output
        );
        let package = std::sync::Arc::make_mut(scoped.package.as_mut().unwrap());
        let mut book = package.get(WORKBOOK).unwrap();
        book.child_mut("definedNames")
            .unwrap()
            .child_mut("definedName")
            .unwrap()
            .children = vec![super::super::Node::Text("A1:C3".into())];
        package.put(WORKBOOK, &book);
        assert!(source_selection(&scoped, 0, (4, 4)).is_err());
        let mut dynamic = named.clone();
        let Content::Sheets(sheets) = &mut dynamic.content else {
            panic!()
        };
        let mut control = Sheet::new("設定 '表");
        control.ensure_cell(1, 1).input = "3".into();
        sheets.push(control);
        dynamic.recalculate();
        let dynamic_package = std::sync::Arc::make_mut(dynamic.package.as_mut().unwrap());
        let mut book = dynamic_package.get(WORKBOOK).unwrap();
        let source_sheet = sheet.replace('\'', "''");
        let dynamic_formula = "OFFSET(基準セル,0,0,集計行数,3)";
        let definitions = book.child_mut("definedNames").unwrap();
        definitions.child_mut("definedName").unwrap().children =
            vec![super::super::Node::Text("=元データ範囲".into())];
        definitions
            .push(Element::value("definedName", dynamic_formula).with("name", "元データ範囲"));
        definitions.push(
            Element::value("definedName", &format!("'{source_sheet}'!$A$1"))
                .with("name", "基準セル"),
        );
        definitions.push(Element::value("definedName", "99").with("name", "集計行数"));
        definitions.push(
            Element::value("definedName", "'設定 ''表'!$A$1")
                .with("name", "集計行数")
                .with("localSheetId", "0"),
        );
        dynamic_package.put(WORKBOOK, &book);
        assert_eq!(
            source_selection(&dynamic, 0, (4, 4)).unwrap().1,
            (1, 1, 3, 3)
        );
        assert_eq!(compare_local_records(&dynamic).unwrap().changed, 1);
        let dynamic_plan = prepare_refresh(&dynamic, 0, (4, 4)).unwrap();
        assert_eq!(dynamic_plan.output, plan.output);
        dynamic.pivot_record_edits.extend(dynamic_plan.parts);
        let Content::Sheets(sheets) = &mut dynamic.content else {
            panic!()
        };
        for (row, column, value) in dynamic_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, column).input = value.to_string();
        }
        let mut dynamic =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&dynamic).unwrap()).unwrap();
        dynamic.recalculate();
        assert_eq!(compare_local_records(&dynamic).unwrap().matching, 1);
        let Content::Sheets(sheets) = &mut dynamic.content else {
            panic!()
        };
        sheets[1].ensure_cell(1, 1).input = "2".into();
        dynamic.recalculate();
        assert_eq!(
            source_selection(&dynamic, 0, (4, 4)).unwrap().1,
            (1, 1, 2, 3)
        );
        let mut ambiguous = dynamic.clone();
        let package = std::sync::Arc::make_mut(ambiguous.package.as_mut().unwrap());
        let mut book = package.get(WORKBOOK).unwrap();
        book.child_mut("definedNames").unwrap().push(
            Element::value("definedName", "'設定 ''表'!$A$1")
                .with("name", "基準セル")
                .with("localSheetId", "1"),
        );
        package.put(WORKBOOK, &book);
        assert!(source_selection(&ambiguous, 0, (4, 4)).is_err());
        let package = std::sync::Arc::make_mut(dynamic.package.as_mut().unwrap());
        let mut book = package.get(WORKBOOK).unwrap();
        let target = book
            .child_mut("definedNames")
            .unwrap()
            .elements_mut()
            .find(|definition| definition.attr("name") == Some("元データ範囲"))
            .unwrap();
        target.children = vec![super::super::Node::Text("売上範囲".into())];
        package.put(WORKBOOK, &book);
        assert!(source_selection(&dynamic, 0, (4, 4)).is_err());
        assert!(prepare_refresh(&dynamic, 0, (4, 4)).is_err());
        named.pivot_record_edits.extend(named_plan.parts);
        let Content::Sheets(sheets) = &mut named.content else {
            panic!()
        };
        for (row, column, value) in named_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, column).input = value.to_string();
        }
        let saved = crate::formats::xlsx::write(&named).unwrap();
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert_eq!(
            local_caches(reopened.package.as_deref().unwrap()).unwrap()[0].source,
            "売上範囲"
        );

        let mut scoped = reopened;
        let package = std::sync::Arc::make_mut(scoped.package.as_mut().unwrap());
        let mut book = package.get(WORKBOOK).unwrap();
        let definitions = book.child_mut("definedNames").unwrap();
        definitions.child_mut("definedName").unwrap().children = vec![super::super::Node::Text(
            format!("'{}'!$A$1:$C$2", sheet.replace('\'', "''")),
        )];
        definitions.push(
            Element::value("definedName", &formula)
                .with("name", "売上範囲")
                .with("localSheetId", " 00 "),
        );
        package.put(WORKBOOK, &book);
        let mut definition = package.get(cache_path).unwrap();
        definition
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap()
            .set("sheet", &sheet);
        package.put(cache_path, &definition);
        assert_eq!(local_caches(package).unwrap()[0].area, (1, 1, 3, 3));
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&scoped).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        let mut moved_name = reopened.clone();
        crate::sheet_edit::apply(
            &mut moved_name,
            0,
            crate::sheet_edit::Axis::Row,
            crate::sheet_edit::Action::Insert,
            1,
            1,
        )
        .unwrap();
        let mut moved_name =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&moved_name).unwrap()).unwrap();
        moved_name.recalculate();
        let cache = local_caches(moved_name.package.as_deref().unwrap())
            .unwrap()
            .remove(0);
        assert_eq!(cache.source, "売上範囲");
        assert_eq!(cache.area, (2, 1, 4, 3));
        assert_eq!(compare_local_records(&moved_name).unwrap().matching, 1);
        crate::sheet_edit::apply(
            &mut moved_name,
            0,
            crate::sheet_edit::Axis::Row,
            crate::sheet_edit::Action::Insert,
            3,
            1,
        )
        .unwrap();
        let mut expanded =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&moved_name).unwrap()).unwrap();
        let package = expanded.package.as_deref().unwrap();
        let cache = local_caches(package).unwrap().remove(0);
        assert_eq!(cache.source, "売上範囲");
        assert_eq!(cache.area, (2, 1, 5, 3));
        assert!(cache.refresh_on_load);
        let definition = package.get(&cache.part).unwrap();
        let expanded_records = records_part(package, &cache.part, &definition).unwrap();
        assert_eq!(
            package.get(&expanded_records).unwrap().attr("count"),
            Some("2")
        );
        let Content::Sheets(sheets) = &mut expanded.content else {
            panic!()
        };
        for column in [1, 3] {
            let input = sheets[0]
                .cell(4, column)
                .map(|cell| cell.input.clone())
                .unwrap_or_default();
            sheets[0].ensure_cell(3, column).input = input;
        }
        sheets[0].ensure_cell(3, 2).input = "7".into();
        expanded.recalculate();
        let mut new_category = expanded.clone();
        let Content::Sheets(sheets) = &mut new_category.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 1).input = "追加分類".into();
        let package = std::sync::Arc::make_mut(new_category.package.as_mut().unwrap());
        let table_path = "xl/pivotTables/pivotTable1.xml";
        let mut table = package.get(table_path).unwrap();
        let mut fields = table.new_child("pivotFields").with("count", "3");
        let mut field = fields.new_child("pivotField").with("axis", "axisRow");
        let mut items = field.new_child("items").with("count", "1");
        items.push(items.new_child("item").with("x", "0"));
        field.push(items);
        fields.push(field);
        fields.push(fields.new_child("pivotField"));
        fields.push(fields.new_child("pivotField"));
        table.push(fields);
        let mut rows = table.new_child("rowItems").with("count", "2");
        let mut item = rows.new_child("i");
        item.push(item.new_child("x"));
        rows.push(item);
        rows.push(rows.new_child("i").with("t", "grand"));
        table.push(rows);
        package.put(table_path, &table);
        let second_path = "xl/pivotTables/pivotTable2.xml";
        table.set("name", "共有分類");
        table.child_mut("location").unwrap().set("ref", "G5:I6");
        table.set("colGrandTotals", "0");
        let rows = table.child_mut("rowItems").unwrap();
        rows.children.retain(|node| !matches!(node, super::super::Node::Element(item) if item.attr("t") == Some("grand")));
        rows.set("count", "1");
        let mut value_columns = table.new_child("colFields").with("count", "1");
        value_columns.push(value_columns.new_child("field").with("x", "-2"));
        table.push(value_columns);
        let values = table.child_mut("dataFields").unwrap();
        values.child_mut("dataField").unwrap().set("name", "合計");
        values.push(
            values
                .new_child("dataField")
                .with("fld", "1")
                .with("name", "件数")
                .with("subtotal", "count"),
        );
        values.set("count", "2");
        package.put(second_path, &table);
        let rel_path = relpath(sheets[0].source_part.as_deref().unwrap());
        let mut rels = package.get(&rel_path).unwrap();
        rels.push(
            rels.new_child("Relationship").with("Id", "rIdSharedCategory")
                .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable")
                .with("Target", "../pivotTables/pivotTable2.xml"),
        );
        package.put(&rel_path, &rels);
        for row in 5..=6 {
            for (from, to) in [(4, 7), (5, 8)] {
                let input = sheets[0]
                    .cell(row, from)
                    .map(|cell| cell.input.clone())
                    .unwrap_or_default();
                sheets[0].ensure_cell(row, to).input = input;
            }
        }
        for (row, col, value) in [(5, 8, "合計"), (5, 9, "件数"), (6, 9, "2")] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        sheets[0].ensure_cell(6, 5).style.number_format = "0.00".into();
        let total_style = &mut sheets[0].ensure_cell(7, 5).style;
        total_style.number_format = "#,##0.0".into();
        total_style.bold = true;
        total_style.fill = Some([210, 225, 240]);
        new_category.recalculate();
        let mut counted = new_category.clone();
        let Content::Sheets(sheets) = &mut counted.content else {
            panic!()
        };
        sheets[0].ensure_cell(6, 5).style.number_format = "General".into();
        prepare_aggregate_change(&counted, 0, (6, 5), 0, Aggregate::Count)
            .unwrap()
            .apply(&mut counted);
        let mut counted =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&counted).unwrap()).unwrap();
        counted.recalculate();
        let Content::Sheets(sheets) = &counted.content else {
            panic!()
        };
        for (row, count, format) in [(6, 2., "0"), (7, 1., "0"), (8, 3., "#,##0.0")] {
            let cell = sheets[0].cell(row, 5).unwrap();
            assert_eq!(cell.number(), Some(count));
            assert_eq!(cell.style.number_format, format);
        }
        assert_eq!(sheets[0].cell(7, 8).unwrap().number(), Some(7.));
        let mut ratios = new_category.clone();
        let Content::Sheets(sheets) = &mut ratios.content else {
            panic!()
        };
        sheets[0].ensure_cell(6, 5).style.number_format = "General".into();
        sheets[0].ensure_cell(7, 5).style.number_format = "General".into();
        prepare_display_change(&ratios, 0, (6, 5), 0, DisplayMode::GrandPercent)
            .unwrap()
            .apply(&mut ratios);
        let mut ratios =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&ratios).unwrap()).unwrap();
        ratios.recalculate();
        let Content::Sheets(sheets) = &ratios.content else {
            panic!()
        };
        for (row, ratio) in [(6, 0.75), (7, 0.25), (8, 1.)] {
            let cell = sheets[0].cell(row, 5).unwrap();
            assert_eq!(cell.number(), Some(ratio));
            assert_eq!(cell.style.number_format, "0.00%");
        }
        for mode in ["percentOfTotal", "percentOfCol", "percentOfRow", "index"] {
            let mut relative = new_category.clone();
            let package = std::sync::Arc::make_mut(relative.package.as_mut().unwrap());
            let mut table = package.get(second_path).unwrap();
            table
                .child_mut("dataFields")
                .unwrap()
                .elements_mut()
                .nth(1)
                .unwrap()
                .set("showDataAs", mode);
            package.put(second_path, &table);
            let Content::Sheets(sheets) = &mut relative.content else {
                panic!()
            };
            let existing = sheets[0].ensure_cell(6, 9);
            existing.input = "1".into();
            if mode != "index" {
                existing.style.number_format = "0.0%".into();
            }
            relative.recalculate();
            prepare_refresh_scheduled(&relative)
                .unwrap()
                .apply(&mut relative);
            let saved = crate::formats::xlsx::write(&relative).unwrap();
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let (existing, added) = if matches!(mode, "percentOfTotal" | "percentOfCol") {
                (2. / 3., 1. / 3.)
            } else {
                (1., 1.)
            };
            assert!((sheets[0].cell(6, 9).unwrap().number().unwrap() - existing).abs() < 1e-12);
            assert!((sheets[0].cell(7, 9).unwrap().number().unwrap() - added).abs() < 1e-12);
            if mode != "index" {
                assert_eq!(sheets[0].cell(7, 9).unwrap().style.number_format, "0.0%");
            }
            assert!(!prepare_refresh(&reopened, 0, (7, 9)).unwrap().has_changes());
        }
        for (input, included) in [("日本追加", true), ("追加分類", false)] {
            let mut filtered = new_category.clone();
            let Content::Sheets(sheets) = &mut filtered.content else {
                panic!()
            };
            sheets[0].ensure_cell(3, 1).input = input.into();
            let package = std::sync::Arc::make_mut(filtered.package.as_mut().unwrap());
            let mut table = package.get(table_path).unwrap();
            let filters = super::super::xml::parse(
                "<filters count=\"1\"><filter id=\"1\" fld=\"0\" type=\"captionBeginsWith\" stringValue1=\"日本\"><autoFilter ref=\"A1\"><filterColumn colId=\"0\"><customFilters><customFilter val=\"日本*\"/></customFilters></filterColumn></autoFilter></filter></filters>".as_bytes(),
            ).unwrap();
            table.push(filters);
            package.put(table_path, &table);
            filtered.recalculate();
            prepare_refresh_scheduled(&filtered)
                .unwrap()
                .apply(&mut filtered);
            let saved = crate::formats::xlsx::write(&filtered).unwrap();
            let table = saved.get(table_path).unwrap();
            assert_eq!(
                table.child("location").unwrap().attr("ref"),
                Some(if included { "D5:E8" } else { "D5:E7" })
            );
            assert!(table.child("filters").is_some());
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let sheet = &sheets[0];
            let total = if included { 8 } else { 7 };
            assert_eq!(
                sheet.cell(total, 5).unwrap().number(),
                Some(if included { 28. } else { 21. })
            );
            if included {
                assert_eq!(sheet.cell(7, 4).unwrap().value, input);
            }
            assert_eq!(sheet.cell(7, 7).unwrap().value, input);
            assert!(!prepare_refresh(&reopened, 0, (6, 5)).unwrap().has_changes());
        }
        for (region, included) in [("東", true), ("西", false)] {
            let mut filtered = new_category.clone();
            let Content::Sheets(sheets) = &mut filtered.content else {
                panic!()
            };
            let baseline = sheets[0].cell(4, 2).unwrap().number().unwrap();
            sheets[0].ensure_cell(3, 3).input = region.into();
            for row in [6, 7] {
                sheets[0].ensure_cell(row, 5).input = baseline.to_string();
            }
            let package = std::sync::Arc::make_mut(filtered.package.as_mut().unwrap());
            let mut definition = package.get(&cache.part).unwrap();
            let region_field = definition
                .child_mut("cacheFields")
                .unwrap()
                .elements_mut()
                .nth(2)
                .unwrap();
            region_field.remove("sharedItems");
            let mut shared = region_field.new_child("sharedItems").with("count", "1");
            shared.push(shared.new_child("s").with("v", "東"));
            region_field.push(shared);
            package.put(&cache.part, &definition);
            let mut table = package.get(table_path).unwrap();
            let region_field = table
                .child_mut("pivotFields")
                .unwrap()
                .elements_mut()
                .nth(2)
                .unwrap();
            region_field.set("axis", "axisPage");
            let mut items = region_field.new_child("items").with("count", "1");
            items.push(items.new_child("item").with("x", "0"));
            region_field.push(items);
            let mut pages = table.new_child("pageFields").with("count", "1");
            pages.push(
                pages
                    .new_child("pageField")
                    .with("fld", "2")
                    .with("item", "0"),
            );
            table.push(pages);
            package.put(table_path, &table);
            filtered.recalculate();
            prepare_refresh_scheduled(&filtered)
                .unwrap()
                .apply(&mut filtered);
            let saved = crate::formats::xlsx::write(&filtered).unwrap();
            let table = saved.get(table_path).unwrap();
            assert_eq!(
                table.child("location").unwrap().attr("ref"),
                Some(if included { "D5:E8" } else { "D5:E7" })
            );
            assert_eq!(
                table
                    .child("pageFields")
                    .unwrap()
                    .child("pageField")
                    .unwrap()
                    .attr("item"),
                Some("0")
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let total_row = if included { 8 } else { 7 };
            assert_eq!(
                sheets[0].cell(total_row, 5).unwrap().number(),
                Some(baseline + if included { 7. } else { 0. })
            );
            assert_eq!(sheets[0].cell(7, 7).unwrap().value, "追加分類");
            assert!(!prepare_refresh(&reopened, 0, (6, 5)).unwrap().has_changes());
        }
        let mut blank_category = new_category.clone();
        let Content::Sheets(sheets) = &mut blank_category.content else {
            panic!()
        };
        for column in 1..=3 {
            sheets[0].ensure_cell(3, column).input.clear();
        }
        blank_category.recalculate();
        prepare_refresh_scheduled(&blank_category)
            .unwrap()
            .apply(&mut blank_category);
        let saved_blank = crate::formats::xlsx::write(&blank_category).unwrap();
        let blank_definition = saved_blank.get(&cache.part).unwrap();
        let shared = blank_definition
            .child("cacheFields")
            .unwrap()
            .child("cacheField")
            .unwrap()
            .child("sharedItems")
            .unwrap();
        assert_eq!(shared.attr("containsBlank"), Some("1"));
        assert_eq!(
            shared.elements().filter(|item| item.local() == "m").count(),
            1
        );
        let mut reopened_blank = crate::formats::xlsx::read(saved_blank).unwrap();
        reopened_blank.recalculate();
        let Content::Sheets(sheets) = &reopened_blank.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(7, 4).unwrap().value, "(空白)");
        assert_eq!(sheets[0].cell(7, 5).unwrap().number(), Some(0.));
        assert_eq!(sheets[0].cell(8, 5).unwrap().number(), Some(21.));
        assert!(
            !prepare_refresh(&reopened_blank, 0, (7, 5))
                .unwrap()
                .has_changes()
        );
        for (input, tag, cached, value_type) in [("123.5", "n", "123.5", 1), ("TRUE", "b", "1", 4)]
        {
            let mut typed = new_category.clone();
            let Content::Sheets(sheets) = &mut typed.content else {
                panic!()
            };
            sheets[0].ensure_cell(3, 1).input = input.into();
            sheets[0].ensure_cell(6, 4).style.number_format = "@".into();
            typed.recalculate();
            prepare_refresh_scheduled(&typed).unwrap().apply(&mut typed);
            let saved = crate::formats::xlsx::write(&typed).unwrap();
            let definition = saved.get(&cache.part).unwrap();
            let shared = definition
                .child("cacheFields")
                .unwrap()
                .child("cacheField")
                .unwrap()
                .child("sharedItems")
                .unwrap();
            assert!(
                shared
                    .elements()
                    .any(|item| item.local() == tag && item.attr("v") == Some(cached))
            );
            assert_eq!(shared.attr("containsMixedTypes"), Some("1"));
            let mut typed = crate::formats::xlsx::read(saved).unwrap();
            typed.recalculate();
            let Content::Sheets(sheets) = &typed.content else {
                panic!()
            };
            let label = sheets[0].cell(7, 4).unwrap();
            assert_eq!(
                (label.value_type, label.value.as_str()),
                (value_type, input)
            );
            assert_eq!(sheets[0].cell(7, 5).unwrap().number(), Some(7.));
            assert!(!prepare_refresh(&typed, 0, (7, 5)).unwrap().has_changes());
        }
        for system in [
            crate::date_format::DateSystem::Excel1900,
            crate::date_format::DateSystem::Excel1904,
        ] {
            let mut dated = new_category.clone();
            dated.date_system = system;
            let Content::Sheets(sheets) = &mut dated.content else {
                panic!()
            };
            let date = "2024-02-29T00:00:00";
            let (serial, _) = crate::date_format::iso_cell_in(date, system).unwrap();
            let source = sheets[0].ensure_cell(3, 1);
            source.input = serial.to_string();
            source.style.number_format = "yyyy/mm/dd".into();
            dated.recalculate();
            prepare_refresh_scheduled(&dated).unwrap().apply(&mut dated);
            let saved = crate::formats::xlsx::write(&dated).unwrap();
            let definition = saved.get(&cache.part).unwrap();
            let shared = definition
                .child("cacheFields")
                .unwrap()
                .child("cacheField")
                .unwrap()
                .child("sharedItems")
                .unwrap();
            assert_eq!(shared.attr("containsDate"), Some("1"));
            assert!(
                shared
                    .elements()
                    .any(|item| item.local() == "d" && item.attr("v") == Some(date))
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let label = sheets[0].cell(7, 4).unwrap();
            assert_eq!(label.number(), Some(serial));
            assert_eq!(label.display, "2024-02-29");
            assert_eq!(sheets[0].cell(7, 5).unwrap().number(), Some(7.));
            assert!(!prepare_refresh(&reopened, 0, (7, 5)).unwrap().has_changes());
        }
        for (input, tag, value_type) in [("=NA()", "e", 16), ("'#N/A", "s", 2)] {
            let mut category = new_category.clone();
            let Content::Sheets(sheets) = &mut category.content else {
                panic!()
            };
            sheets[0].ensure_cell(3, 1).input = input.into();
            category.recalculate();
            prepare_refresh_scheduled(&category)
                .unwrap()
                .apply(&mut category);
            let saved = crate::formats::xlsx::write(&category).unwrap();
            let definition = saved.get(&cache.part).unwrap();
            let shared = definition
                .child("cacheFields")
                .unwrap()
                .child("cacheField")
                .unwrap()
                .child("sharedItems")
                .unwrap();
            assert!(
                shared
                    .elements()
                    .any(|item| item.local() == tag && item.attr("v") == Some("#N/A"))
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let label = sheets[0].cell(7, 4).unwrap();
            assert_eq!(
                (label.value_type, label.value.as_str()),
                (value_type, "#N/A")
            );
            assert_eq!(sheets[0].cell(7, 5).unwrap().number(), Some(7.));
            assert!(!prepare_refresh(&reopened, 0, (7, 5)).unwrap().has_changes());
        }
        let mut occupied = new_category.clone();
        let Content::Sheets(sheets) = &mut occupied.content else {
            panic!()
        };
        sheets[0].ensure_cell(7, 9).input = "保持".into();
        occupied.recalculate();
        assert!(prepare_refresh_scheduled(&occupied).is_err());
        let mut merged_total = new_category.clone();
        let Content::Sheets(sheets) = &mut merged_total.content else {
            unreachable!()
        };
        let table = merged_total
            .package
            .as_ref()
            .unwrap()
            .get(table_path)
            .unwrap();
        let (_, left, bottom, right) =
            crate::model::range(table.child("location").unwrap().attr("ref").unwrap()).unwrap();
        sheets[0].merges.push(format!(
            "{}:{}",
            crate::model::address(bottom, left),
            crate::model::address(bottom, right)
        ));
        assert_eq!(
            prepare_refresh_scheduled(&merged_total).err().as_deref(),
            Some("ピボットの拡張で移動する総計行が結合セルと重なっています")
        );
        let mut annotated = new_category.clone();
        let Content::Sheets(sheets) = &annotated.content else {
            unreachable!()
        };
        let sheet_part = sheets[0].source_part.as_deref().unwrap();
        let package = std::sync::Arc::make_mut(annotated.package.as_mut().unwrap());
        let address = crate::model::address(bottom, left);
        let mut sheet_xml = package.get(sheet_part).unwrap();
        let mut links = sheet_xml.new_child("hyperlinks");
        links.push(
            links
                .new_child("hyperlink")
                .with("ref", &address)
                .with("location", "A1"),
        );
        sheet_xml.push(links);
        package.put(sheet_part, &sheet_xml);
        let blocked = Some("ピボットの拡張範囲にメモまたはリンクがあります");
        assert_eq!(
            prepare_refresh_scheduled(&annotated).err().as_deref(),
            blocked
        );

        let package = std::sync::Arc::make_mut(annotated.package.as_mut().unwrap());
        sheet_xml.remove("hyperlinks");
        package.put(sheet_part, &sheet_xml);
        let rel_part = relpath(sheet_part);
        let mut rels = package.get(&rel_part).unwrap();
        rels.push(
            rels.new_child("Relationship")
                .with("Id", "rIdPivotNote")
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments",
                )
                .with("Target", "../comments-pivot.xml"),
        );
        package.put(&rel_part, &rels);
        let mut comments = Element::new("comments").with(
            "xmlns",
            "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
        );
        let mut list = comments.new_child("commentList");
        list.push(
            list.new_child("comment")
                .with("ref", &address)
                .with("authorId", "0"),
        );
        comments.push(list);
        package.put("xl/comments-pivot.xml", &comments);
        assert_eq!(
            prepare_refresh_scheduled(&annotated).err().as_deref(),
            blocked
        );
        let package = std::sync::Arc::make_mut(annotated.package.as_mut().unwrap());
        let relationship = rels
            .elements_mut()
            .find(|link| link.attr("Id") == Some("rIdPivotNote"))
            .unwrap();
        relationship.set(
            "Type",
            "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment",
        );
        relationship.set("Target", "../threadedComments/pivot.xml");
        package.put(&rel_part, &rels);
        let mut comments = Element::new("ThreadedComments").with(
            "xmlns",
            "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments",
        );
        comments.push(comments.new_child("threadedComment").with("ref", &address));
        package.put("xl/threadedComments/pivot.xml", &comments);
        assert_eq!(
            prepare_refresh_scheduled(&annotated).err().as_deref(),
            blocked
        );
        let mut filter_collision = new_category.clone();
        let package = std::sync::Arc::make_mut(filter_collision.package.as_mut().unwrap());
        let mut other = Element::new("pivotTableDefinition").with("name", "フィルター付きの別表");
        other.push(other.new_child("location").with("ref", "G9:H10"));
        let mut filters = other.new_child("pageFields").with("count", "1");
        filters.push(filters.new_child("pageField").with("fld", "0"));
        other.push(filters);
        package.put("xl/pivotTables/filterCollision.xml", &other);
        let rel_path = "xl/worksheets/_rels/wxele-sheet1.xml.rels";
        let mut rels = package.get(rel_path).unwrap();
        rels.push(rels.new_child("Relationship")
            .with("Id", "rIdFilterCollision")
            .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable")
            .with("Target", "../pivotTables/filterCollision.xml"));
        package.put(rel_path, &rels);
        assert!(matches!(
            prepare_refresh_scheduled(&filter_collision),
            Err(error) if error == "拡張したピボットの出力範囲がほかの表と重なります"
        ));
        let expansion_collision = "拡張したピボットの出力範囲がほかの表と重なります";
        for (area, error) in [
            ("E8:E9", Some(expansion_collision)),
            ("I7:I8", Some(expansion_collision)),
            ("E6:E7", Some("ピボットの出力範囲が既存のテーブルと重なっています")),
            ("K7:K8", None),
        ] {
            let mut workbook = new_category.clone();
            let package = std::sync::Arc::make_mut(workbook.package.as_mut().unwrap());
            let sheet_path = "xl/worksheets/wxele-sheet1.xml";
            let rel_path = relpath(sheet_path);
            let mut sheet = package.get(sheet_path).unwrap();
            let mut tables = sheet.new_child("tableParts").with("count", "1");
            tables.push(tables.new_child("tablePart").with("r:id", "rIdOrdinaryTable"));
            sheet.push(tables);
            package.put(sheet_path, &sheet);
            let mut rels = package.get(&rel_path).unwrap();
            rels.push(
                rels.new_child("Relationship")
                    .with("Id", "rIdOrdinaryTable")
                    .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/table")
                    .with("Target", "../tables/ordinary.xml"),
            );
            package.put(&rel_path, &rels);
            package.put(
                "xl/tables/ordinary.xml",
                &Element::new("table").with("ref", area).with("headerRowCount", "0"),
            );
            let result = prepare_refresh_scheduled(&workbook);
            assert_eq!(result.err().as_deref(), error, "{area}");
            assert_eq!(
                prepare_refresh(&workbook, 0, (5, 4)).err().as_deref(),
                error,
                "{area}",
            );
        }
        prepare_refresh_scheduled(&new_category)
            .unwrap()
            .apply(&mut new_category);
        assert!(
            !prepare_refresh(&new_category, 0, (8, 5))
                .unwrap()
                .has_changes()
        );
        let detail = detail_sheet(&new_category, 0, (7, 8)).unwrap();
        assert_eq!(detail.cell(2, 1).unwrap().input, "'追加分類");
        assert_eq!(detail.cell(2, 2).unwrap().input, "7");
        assert!(detail.cell(3, 1).is_none());
        let saved = crate::formats::xlsx::write(&new_category).unwrap();
        let table = saved.get(table_path).unwrap();
        assert_eq!(table.child("location").unwrap().attr("ref"), Some("D5:E8"));
        assert_eq!(table.child("rowItems").unwrap().attr("count"), Some("3"));
        let second = saved.get(second_path).unwrap();
        assert_eq!(second.child("location").unwrap().attr("ref"), Some("G5:I7"));
        assert_eq!(second.child("rowItems").unwrap().attr("count"), Some("2"));
        let definition = saved.get(&cache.part).unwrap();
        let shared = definition
            .child("cacheFields")
            .unwrap()
            .child("cacheField")
            .unwrap()
            .child("sharedItems")
            .unwrap();
        assert_eq!(
            shared
                .elements()
                .filter(|item| item.attr("v") == Some("追加分類"))
                .count(),
            1
        );
        let mut new_category = crate::formats::xlsx::read(saved).unwrap();
        new_category.recalculate();
        let Content::Sheets(sheets) = &new_category.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(7, 4).unwrap().value, "追加分類");
        assert_eq!(sheets[0].cell(7, 5).unwrap().number(), Some(7.));
        assert_eq!(sheets[0].cell(8, 5).unwrap().number(), Some(28.));
        let detail_style = &sheets[0].cell(7, 5).unwrap().style;
        assert_eq!(detail_style.number_format, "0.00");
        assert!(!detail_style.bold);
        let total_style = &sheets[0].cell(8, 5).unwrap().style;
        assert_eq!(total_style.number_format, "#,##0.0");
        assert!(total_style.bold);
        assert_eq!(total_style.fill, Some([210, 225, 240]));
        assert_eq!(sheets[0].cell(7, 7).unwrap().value, "追加分類");
        assert_eq!(sheets[0].cell(7, 8).unwrap().number(), Some(7.));
        assert_eq!(sheets[0].cell(7, 9).unwrap().number(), Some(1.));
        assert!(sheets[0].cell(8, 9).is_none());
        assert_eq!(compare_local_records(&new_category).unwrap().matching, 1);
        let mut date_book = new_category.clone();
        let Content::Sheets(sheets) = &mut date_book.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 2).style.number_format = "yyyy年m月d日".into();
        date_book.recalculate();
        prepare_refresh(&date_book, 0, (7, 5))
            .unwrap()
            .apply(&mut date_book);
        let mut date_book =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&date_book).unwrap()).unwrap();
        date_book.recalculate();
        let Content::Sheets(sheets) = &mut date_book.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 2).style.number_format = "General".into();
        date_book.recalculate();
        assert_eq!(compare_local_records(&date_book).unwrap().changed, 1);
        prepare_refresh(&date_book, 0, (7, 8))
            .unwrap()
            .apply(&mut date_book);
        let mut date_book =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&date_book).unwrap()).unwrap();
        date_book.recalculate();
        assert_eq!(compare_local_records(&date_book).unwrap().matching, 1);
        for column in [5, 8] {
            let detail = detail_sheet(&date_book, 0, (7, column)).unwrap();
            let cell = detail.cell(2, 2).unwrap();
            assert_eq!(cell.input, "7");
            assert_eq!(cell.style.number_format, "General");
        }
        assert!(
            !prepare_refresh(&new_category, 0, (7, 5))
                .unwrap()
                .has_changes()
        );
        let mut immediate = new_category.clone();
        let package = std::sync::Arc::make_mut(immediate.package.as_mut().unwrap());
        let mut definition = package.get(&cache.part).unwrap();
        definition.set("refreshOnLoad", "0");
        package.put(&cache.part, &definition);
        crate::sheet_edit::apply(
            &mut immediate,
            0,
            crate::sheet_edit::Axis::Row,
            crate::sheet_edit::Action::Insert,
            4,
            1,
        )
        .unwrap();
        let Content::Sheets(sheets) = &immediate.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(9, 4).unwrap().value, "(空白)");
        assert_eq!(sheets[0].cell(10, 5).unwrap().number(), Some(28.));
        assert_eq!(compare_local_records(&immediate).unwrap().matching, 1);
        let saved_immediate = crate::formats::xlsx::write(&immediate).unwrap();
        let definition = saved_immediate.get(&cache.part).unwrap();
        assert_eq!(definition.attr("recordCount"), Some("4"));
        assert_eq!(definition.attr("refreshOnLoad"), Some("0"));
        let mut merged = immediate.clone();
        let Content::Sheets(sheets) = &mut merged.content else {
            unreachable!()
        };
        sheets[0].merges.push("D10:E10".into());
        let result = crate::sheet_edit::apply(
            &mut merged,
            0,
            crate::sheet_edit::Axis::Row,
            crate::sheet_edit::Action::Delete,
            4,
            1,
        );
        assert!(result.is_err());
        let Content::Sheets(sheets) = &merged.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].merges, ["D10:E10"]);
        assert_eq!(sheets[0].cell(9, 4).unwrap().value, "(空白)");
        assert_eq!(sheets[0].cell(10, 5).unwrap().number(), Some(28.));
        assert_eq!(compare_local_records(&merged).unwrap().matching, 1);
        let mut linked = immediate.clone();
        let Content::Sheets(sheets) = &linked.content else {
            unreachable!()
        };
        let part = sheets[0].source_part.clone().unwrap();
        let package = std::sync::Arc::make_mut(linked.package.as_mut().unwrap());
        let mut xml = package.get(&part).unwrap();
        let mut links = xml.new_child("hyperlinks");
        links.push(
            links
                .new_child("hyperlink")
                .with("ref", "D10")
                .with("location", "A1"),
        );
        xml.push(links);
        package.put(&part, &xml);
        let result = crate::sheet_edit::apply(
            &mut linked,
            0,
            crate::sheet_edit::Axis::Row,
            crate::sheet_edit::Action::Delete,
            4,
            1,
        );
        assert!(
            result.err().is_some_and(
                |error| error.contains("ピボットの縮小範囲にメモまたはリンクがあります")
            )
        );
        assert_eq!(
            linked
                .package
                .as_ref()
                .unwrap()
                .get(&part)
                .unwrap()
                .child("hyperlinks")
                .unwrap()
                .child("hyperlink")
                .unwrap()
                .attr("ref"),
            Some("D10")
        );
        assert_eq!(compare_local_records(&linked).unwrap().matching, 1);
        crate::sheet_edit::apply(
            &mut immediate,
            0,
            crate::sheet_edit::Axis::Row,
            crate::sheet_edit::Action::Delete,
            4,
            1,
        )
        .unwrap();
        let saved_contracted = crate::formats::xlsx::write(&immediate).unwrap();
        let table = saved_contracted.get(table_path).unwrap();
        assert_eq!(table.child("location").unwrap().attr("ref"), Some("D5:E8"));
        assert_eq!(table.child("rowItems").unwrap().attr("count"), Some("3"));
        let table = saved_contracted.get(second_path).unwrap();
        assert_eq!(table.child("location").unwrap().attr("ref"), Some("G5:I7"));
        let mut contracted = crate::formats::xlsx::read(saved_contracted).unwrap();
        contracted.recalculate();
        let Content::Sheets(sheets) = &contracted.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(8, 5).unwrap().number(), Some(28.));
        assert!(sheets[0].cell(8, 5).unwrap().style.bold);
        assert!(
            sheets[0]
                .cell(9, 5)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(compare_local_records(&contracted).unwrap().matching, 1);
        assert!(
            !prepare_refresh(&contracted, 0, (8, 5))
                .unwrap()
                .has_changes()
        );
        let refreshed = prepare_refresh_scheduled(&expanded).unwrap();
        assert_eq!(refreshed.output[&0], [(6, 5, 28.), (7, 5, 28.)]);
        refreshed.apply(&mut expanded);
        let saved_expanded = crate::formats::xlsx::write(&expanded).unwrap();
        assert_eq!(
            saved_expanded.get(&expanded_records).unwrap().attr("count"),
            Some("3")
        );
        let mut reopened_expanded = crate::formats::xlsx::read(saved_expanded).unwrap();
        reopened_expanded.recalculate();
        assert_eq!(
            compare_local_records(&reopened_expanded).unwrap().matching,
            1
        );

        let mut table_book = doc.clone();
        let package = std::sync::Arc::make_mut(table_book.package.as_mut().unwrap());
        let book = package.get(WORKBOOK).unwrap();
        let sheet_id = book
            .child("sheets")
            .unwrap()
            .child("sheet")
            .unwrap()
            .attr("r:id")
            .unwrap();
        let mut workbook_links = package.get(WORKBOOK_RELS).unwrap();
        workbook_links
            .elements_mut()
            .find(|link| link.attr("Id") == Some(sheet_id))
            .unwrap()
            .set("Target", "/xl/worksheets/wxele-sheet1.xml");
        package.put(WORKBOOK_RELS, &workbook_links);
        let mut sheet_xml = package.get(sheet_part).unwrap();
        sheet_xml.set(
            "xmlns:r",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        );
        let mut parts = sheet_xml.new_child("tableParts").with("count", "1");
        parts.push(
            sheet_xml
                .new_child("tablePart")
                .with("r:id", "rIdSourceTable"),
        );
        sheet_xml.push(parts);
        package.put(sheet_part, &sheet_xml);
        let rel_path = relpath(sheet_part);
        let mut links = package.get(&rel_path).unwrap();
        links.push(
            Element::new("Relationship")
                .with("Id", "rIdSourceTable")
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/table",
                )
                .with("Target", "../tables/source.xml"),
        );
        package.put(&rel_path, &links);
        package.put(
            "xl/tables/source.xml",
            &Element::new("table")
                .with("name", "売上明細")
                .with("displayName", "売上明細")
                .with("ref", "A1:C4")
                .with("headerRowCount", " 01 ")
                .with("totalsRowCount", " +1 "),
        );
        let mut definition = package.get(cache_path).unwrap();
        let source = definition
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap();
        source.remove_attribute("ref");
        source.remove_attribute("sheet");
        source.set("name", "売上明細");
        package.put(cache_path, &definition);
        assert_eq!(
            local_caches(package)
                .unwrap()
                .first()
                .map(|cache| cache.area),
            Some((1, 1, 3, 3))
        );
        let Content::Sheets(sheets) = &mut table_book.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 2).input = "999".into();
        table_book.recalculate();
        assert_eq!(compare_local_records(&table_book).unwrap().changed, 1);
        let table_plan = prepare_refresh(&table_book, 0, (4, 4)).unwrap();
        assert_eq!(table_plan.output, plan.output);
        table_book.pivot_record_edits.extend(table_plan.parts);
        let Content::Sheets(sheets) = &mut table_book.content else {
            panic!()
        };
        for (row, column, value) in table_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, column).input = value.to_string();
        }
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&table_book).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert_eq!(
            local_caches(reopened.package.as_deref().unwrap()).unwrap()[0].source,
            "売上明細"
        );
        let mut filter_overlap = reopened.clone();
        let package = std::sync::Arc::make_mut(filter_overlap.package.as_mut().unwrap());
        let part = "xl/pivotTables/pivotTable1.xml";
        let mut pivot = package.get(part).unwrap();
        pivot.child_mut("location").unwrap().set("ref", "A7:B9");
        let mut filters = pivot.new_child("pageFields");
        filters.push(filters.new_child("pageField").with("fld", "2"));
        pivot.push(filters);
        package.put(part, &pivot);
        assert!(resize_table_rows(&filter_overlap, 0, (1, 1, 4, 3)).is_ok());
        assert_eq!(
            resize_table_rows(&filter_overlap, 0, (1, 1, 5, 3))
                .err()
                .as_deref(),
            Some("結合セルまたはピボットの出力範囲と重なっています")
        );
        let mut moved_table = reopened.clone();
        crate::sheet_edit::apply(
            &mut moved_table,
            0,
            crate::sheet_edit::Axis::Row,
            crate::sheet_edit::Action::Insert,
            1,
            1,
        )
        .unwrap();
        let mut moved_table =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&moved_table).unwrap()).unwrap();
        moved_table.recalculate();
        let cache = local_caches(moved_table.package.as_deref().unwrap())
            .unwrap()
            .remove(0);
        assert_eq!(cache.source, "売上明細");
        assert_eq!(cache.area, (2, 1, 4, 3));
        assert_eq!(compare_local_records(&moved_table).unwrap().matching, 1);
        let mut totals = reopened.clone();
        let package = std::sync::Arc::make_mut(totals.package.as_mut().unwrap());
        let mut table_xml = package.get("xl/tables/source.xml").unwrap();
        table_xml.push(Element::new("autoFilter").with("ref", "A1:C3"));
        package.put("xl/tables/source.xml", &table_xml);
        let mut subtotal = totals.clone();
        let package = std::sync::Arc::make_mut(subtotal.package.as_mut().unwrap());
        let mut table = package.get("xl/tables/source.xml").unwrap();
        table.set("displayName", "Sales");
        let mut columns = table.new_child("tableColumns").with("count", "3");
        for (id, name) in [(1, "Category"), (2, "金額"), (3, "Region")] {
            let mut column = columns
                .new_child("tableColumn")
                .with("id", &id.to_string())
                .with("name", name);
            if id == 3 {
                column.push(
                    column.value_child("calculatedColumnFormula", "SUM([@[Category]:[金額]])*2+B2"),
                );
            }
            columns.push(column);
        }
        table.push(columns);
        package.put("xl/tables/source.xml", &table);
        let Content::Sheets(sheets) = &mut subtotal.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 2).input = "=SUBTOTAL(109,$B$2:$B$3)".into();
        sheets[0].ensure_cell(4, 3).input = "=SUBTOTAL(109,sALES[rEGION])".into();
        let totals_sheet_part = sheets[0].source_part.clone().unwrap();
        let mut phonetic_destination = subtotal.clone();
        let Content::Sheets(sheets) = &mut phonetic_destination.content else {
            panic!()
        };
        sheets[0].ensure_cell(5, 2).phonetic_runs.push(crate::model::PhoneticRun {
            start: 0,
            end: 1,
            text: "よみ".into(),
        });
        assert_eq!(
            resize_table_rows(&phonetic_destination, 0, (1, 1, 5, 3))
                .err()
                .as_deref(),
            Some("移動先の集計行にデータがあります"),
        );
        for cell in ["B4", "B5"] {
            let mut annotated = subtotal.clone();
            let package = std::sync::Arc::make_mut(annotated.package.as_mut().unwrap());
            let mut sheet = package.get(&totals_sheet_part).unwrap();
            let mut links = sheet.new_child("hyperlinks");
            links.push(
                links
                    .new_child("hyperlink")
                    .with("ref", cell)
                    .with("location", "A1"),
            );
            sheet.push(links);
            package.put(&totals_sheet_part, &sheet);
            assert_eq!(
                resize_table_rows(&annotated, 0, (1, 1, 5, 3))
                    .err()
                    .as_deref(),
                Some("移動する集計行または移動先にメモやリンクがあります"),
                "{cell}",
            );
        }
        let mut annotated = subtotal.clone();
        let package = std::sync::Arc::make_mut(annotated.package.as_mut().unwrap());
        let mut sheet = package.get(&totals_sheet_part).unwrap();
        let mut links = sheet.new_child("hyperlinks");
        links.push(
            links
                .new_child("hyperlink")
                .with("ref", "C5")
                .with("location", "A1"),
        );
        sheet.push(links);
        package.put(&totals_sheet_part, &sheet);
        assert_eq!(
            resize_table_rows(&annotated, 0, (1, 1, 6, 3)).err().as_deref(),
            Some("計算列の展開先にメモまたはリンクがあります"),
        );
        let mut conflicting = subtotal.clone();
        for (input, value) in [("keep", ""), ("", "保存済みの値")] {
            let Content::Sheets(sheets) = &mut conflicting.content else {
                panic!()
            };
            let cell = sheets[0].ensure_cell(5, 3);
            cell.input = input.into();
            cell.value = value.into();
            assert_eq!(
                resize_table_rows(&conflicting, 0, (1, 1, 6, 3)).err().as_deref(),
                Some("計算列の展開先 C5 に既存データがあります"),
            );
        }
        resize_table_rows(&subtotal, 0, (1, 1, 5, 3))
            .unwrap()
            .unwrap()
            .apply(&mut subtotal, 0);
        let Content::Sheets(sheets) = &mut subtotal.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].cell(5, 2).unwrap().input,
            "=SUBTOTAL(109,$B$2:$B$4)"
        );
        sheets[0].ensure_cell(2, 2).input = "4".into();
        sheets[0].ensure_cell(3, 2).input = "5".into();
        sheets[0].ensure_cell(4, 2).input = "3".into();
        assert_eq!(
            sheets[0].cell(4, 3).unwrap().input,
            "=SUM([@[Category]:[金額]])*2+B4"
        );
        sheets[0].ensure_cell(4, 1).input = "2".into();
        for (row, value) in [(2, "1"), (3, "2")] {
            sheets[0].ensure_cell(row, 3).input = value.into();
        }
        subtotal.recalculate();
        let saved = crate::formats::xlsx::write(&subtotal).unwrap();
        let reopened_subtotal = crate::formats::xlsx::read(saved).unwrap();
        let Content::Sheets(sheets) = &reopened_subtotal.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].cell(5, 2).unwrap().input,
            "=SUBTOTAL(109,$B$2:$B$4)"
        );
        assert_eq!(sheets[0].cell(5, 2).unwrap().number(), Some(12.));
        assert_eq!(
            sheets[0].cell(5, 3).unwrap().input,
            "=SUBTOTAL(109,sALES[rEGION])"
        );
        assert_eq!(sheets[0].cell(4, 3).unwrap().number(), Some(13.));
        assert_eq!(sheets[0].cell(5, 3).unwrap().number(), Some(16.));
        let mut hidden = reopened_subtotal;
        let Content::Sheets(sheets) = &mut hidden.content else {
            panic!()
        };
        sheets[0].hidden_rows.insert(2);
        sheets[0].ensure_cell(5, 1).input = "=SUBTOTAL(9,Sales[金額])".into();
        sheets[0].ensure_cell(2, 8).input = "100".into();
        sheets[0].ensure_cell(3, 8).input = "1".into();
        sheets[0].ensure_cell(4, 8).input = "3".into();
        sheets[0].ensure_cell(5, 8).input = "=SUBTOTAL(110,H2:H4)".into();
        sheets[0].ensure_cell(6, 8).input = "=SUBTOTAL(111,H2:H4)".into();
        hidden.recalculate();
        let saved = crate::formats::xlsx::write(&hidden).unwrap();
        let mut hidden = crate::formats::xlsx::read(saved).unwrap();
        hidden.recalculate();
        let Content::Sheets(sheets) = &hidden.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(5, 1).unwrap().number(), Some(12.));
        assert_eq!(sheets[0].cell(5, 2).unwrap().number(), Some(8.));
        assert_eq!(sheets[0].cell(5, 3).unwrap().number(), Some(15.));
        assert_eq!(sheets[0].cell(5, 8).unwrap().number(), Some(2.));
        assert_eq!(sheets[0].cell(6, 8).unwrap().number(), Some(1.));
        let package = std::sync::Arc::make_mut(hidden.package.as_mut().unwrap());
        let path = "xl/tables/source.xml";
        let mut table = package.get(path).unwrap();
        let mut column = Element::new("filterColumn").with("colId", "1");
        let mut filters = Element::new("filters");
        filters.push(Element::new("filter").with("val", "5"));
        filters.push(Element::new("filter").with("val", "3"));
        column.push(filters);
        table.child_mut("autoFilter").unwrap().push(column);
        package.put(path, &table);
        let Content::Sheets(sheets) = &mut hidden.content else {
            panic!()
        };
        sheets[0].hidden_rows.insert(1);
        sheets[0].hidden_rows.insert(4);
        sheets[0].ensure_cell(1, 8).input = "10".into();
        sheets[0].ensure_cell(7, 8).input = "=SUBTOTAL(9,H1:H4)".into();
        sheets[0].ensure_cell(8, 8).input = "=SUBTOTAL(109,H1:H4)".into();
        hidden.recalculate();
        let saved = crate::formats::xlsx::write(&hidden).unwrap();
        let mut hidden = crate::formats::xlsx::read(saved).unwrap();
        hidden.recalculate();
        let Content::Sheets(sheets) = &hidden.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(5, 1).unwrap().number(), Some(8.));
        assert_eq!(sheets[0].cell(7, 8).unwrap().number(), Some(14.));
        assert_eq!(sheets[0].cell(8, 8).unwrap().number(), Some(1.));
        for (column_id, and, criteria) in [
            ("1", "1", [("greaterThan", "2"), ("notEqual", "4")]),
            ("1", "0", [("equal", "5"), ("equal", "3")]),
            ("0", "1", [("equal", "東京?~**"), ("notEqual", "*休業")]),
        ] {
            let mut compared = hidden.clone();
            let package = std::sync::Arc::make_mut(compared.package.as_mut().unwrap());
            let mut table = package.get(path).unwrap();
            let column = table
                .child_mut("autoFilter")
                .unwrap()
                .child_mut("filterColumn")
                .unwrap();
            column.remove("filters");
            column.set("colId", column_id);
            let mut filter = Element::new("customFilters").with("and", and);
            for (operator, value) in criteria {
                filter.push(
                    Element::new("customFilter")
                        .with("operator", operator)
                        .with("val", value),
                );
            }
            column.push(filter);
            package.put(path, &table);
            if column_id == "0" {
                let Content::Sheets(sheets) = &mut compared.content else {
                    panic!()
                };
                for (row, value) in [(2, "東京C*休業"), (3, "東京A*支店"), (4, "東京B*支店")]
                {
                    sheets[0].ensure_cell(row, 1).input = value.into();
                }
            }
            compared.recalculate();
            let saved = crate::formats::xlsx::write(&compared).unwrap();
            let mut compared = crate::formats::xlsx::read(saved).unwrap();
            compared.recalculate();
            let Content::Sheets(sheets) = &compared.content else {
                panic!()
            };
            assert_eq!(sheets[0].cell(7, 8).unwrap().number(), Some(14.));
            assert_eq!(sheets[0].cell(8, 8).unwrap().number(), Some(1.));
        }
        resize_table_rows(&totals, 0, (1, 1, 5, 3))
            .unwrap()
            .unwrap()
            .apply(&mut totals, 0);
        let Content::Sheets(sheets) = &mut totals.content else {
            panic!()
        };
        assert!(sheets[0].cell(4, 2).is_none());
        assert_eq!(sheets[0].cell(5, 2).unwrap().input, "999");
        sheets[0].ensure_cell(4, 1).input = "日本語".into();
        sheets[0].ensure_cell(4, 2).input = "3".into();
        totals.recalculate();
        assert_eq!(
            source_selection(&totals, 0, (4, 4)).unwrap().1,
            (1, 1, 4, 3)
        );
        let refreshed = prepare_refresh(&totals, 0, (4, 4)).unwrap();
        assert_eq!(refreshed.output[&0], [(4, 5, 24.), (5, 5, 24.)]);
        refreshed.apply(&mut totals);
        let saved = crate::formats::xlsx::write(&totals).unwrap();
        let table = saved.get("xl/tables/source.xml").unwrap();
        assert_eq!(table.attr("ref"), Some("A1:C5"));
        assert_eq!(
            table.child("autoFilter").unwrap().attr("ref"),
            Some("A1:C4")
        );
        let mut totals = crate::formats::xlsx::read(saved).unwrap();
        totals.recalculate();
        assert_eq!(compare_local_records(&totals).unwrap().matching, 1);
        let package = std::sync::Arc::make_mut(reopened.package.as_mut().unwrap());
        let mut table_xml = package.get("xl/tables/source.xml").unwrap();
        table_xml.set("ref", "A1:C3");
        table_xml.remove_attribute("totalsRowCount");
        table_xml.push(Element::new("autoFilter").with("ref", "A1:C3"));
        package.put("xl/tables/source.xml", &table_xml);
        let TableResize {
            part,
            table: resized,
            ..
        } = resize_table_rows(&reopened, 0, (1, 1, 4, 3))
            .unwrap()
            .unwrap();
        assert_eq!(
            resized.child("autoFilter").unwrap().attr("ref"),
            Some("A1:C4")
        );
        reopened
            .pivot_record_edits
            .insert(part, String::from_utf8(resized.bytes()).unwrap());
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        for (row, col, value) in [
            (4, 1, "日本語"),
            (4, 2, "3"),
            (4, 3, "追加行"),
            (5, 2, "999"),
        ] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        reopened.recalculate();
        assert_eq!(
            source_selection(&reopened, 0, (4, 4)).unwrap(),
            (0, (1, 1, 4, 3))
        );
        assert!(source_selection(&reopened, 0, (1, 1)).is_err());
        let mut appended_error = reopened.clone();
        let table_path = "xl/pivotTables/pivotTable1.xml";
        let mut table = appended_error
            .package
            .as_ref()
            .unwrap()
            .get(table_path)
            .unwrap();
        table
            .child_mut("dataFields")
            .unwrap()
            .child_mut("dataField")
            .unwrap()
            .set("subtotal", "count");
        appended_error
            .pivot_record_edits
            .insert(table_path.into(), String::from_utf8(table.bytes()).unwrap());
        let Content::Sheets(sheets) = &mut appended_error.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 2).input = "=NA()".into();
        sheets[0].ensure_cell(4, 5).input = "2".into();
        sheets[0].ensure_cell(5, 5).input = "2".into();
        appended_error.recalculate();
        let error_plan = prepare_refresh(&appended_error, 0, (4, 4)).unwrap();
        assert_eq!(error_plan.output[&0], [(4, 5, 3.), (5, 5, 3.)]);
        error_plan.apply(&mut appended_error);
        let saved = crate::formats::xlsx::write(&appended_error).unwrap();
        let saved_records = saved.get(records).unwrap();
        let last = saved_records.elements().last().unwrap();
        let error = last.elements().nth(1).unwrap();
        assert_eq!((error.local(), error.attr("v")), ("e", Some("#N/A")));
        let mut appended_error = crate::formats::xlsx::read(saved).unwrap();
        appended_error.recalculate();
        assert_eq!(compare_local_records(&appended_error).unwrap().matching, 1);

        let appended = prepare_refresh(&reopened, 0, (4, 4)).unwrap();
        assert_eq!(appended.output[&0], [(4, 5, 24.), (5, 5, 24.)]);
        reopened.pivot_record_edits.extend(appended.parts);
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        for (row, col, value) in appended.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        let saved = crate::formats::xlsx::write(&reopened).unwrap();
        assert_eq!(saved.get(records).unwrap().attr("count"), Some("3"));
        assert_eq!(
            saved.get(cache_path).unwrap().attr("recordCount"),
            Some("3")
        );
        let mut reloaded = crate::formats::xlsx::read(saved).unwrap();
        reloaded.recalculate();
        assert_eq!(compare_local_records(&reloaded).unwrap().matching, 1);
        let mut middle_removed = reloaded.clone();
        let TableResize { part, table, .. } = resize_table_rows(&middle_removed, 0, (1, 1, 3, 3))
            .unwrap()
            .unwrap();
        middle_removed
            .pivot_record_edits
            .insert(part, String::from_utf8(table.bytes()).unwrap());
        let Content::Sheets(sheets) = &mut middle_removed.content else {
            panic!()
        };
        for col in 1..=3 {
            let destination = crate::model::address(3, col);
            if let Some(cell) = sheets[0].cell(4, col).cloned() {
                sheets[0].cells.insert(destination, cell);
            } else {
                sheets[0].cells.remove(&destination);
            }
        }
        sheets[0].ensure_cell(3, 2).input = "30".into();
        middle_removed.recalculate();
        let refreshed = prepare_refresh(&middle_removed, 0, (4, 4)).unwrap();
        refreshed.apply(&mut middle_removed);
        let saved = crate::formats::xlsx::write(&middle_removed).unwrap();
        let cached = saved.get(records).unwrap();
        assert_eq!(cached.attr("count"), Some("2"));
        let mut middle_removed = crate::formats::xlsx::read(saved).unwrap();
        middle_removed.recalculate();
        assert_eq!(compare_local_records(&middle_removed).unwrap().matching, 1);
        let Content::Sheets(sheets) = &middle_removed.content else {
            panic!()
        };
        let expected = sheets[0].cell(2, 2).unwrap().number().unwrap() + 30.;
        assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(expected));
        assert_eq!(sheets[0].cell(5, 5).unwrap().number(), Some(expected));

        let TableResize {
            part,
            table: resized,
            ..
        } = resize_table_rows(&reloaded, 0, (1, 1, 3, 3))
            .unwrap()
            .unwrap();
        reloaded
            .pivot_record_edits
            .insert(part, String::from_utf8(resized.bytes()).unwrap());
        let shortened = prepare_refresh(&reloaded, 0, (4, 4)).unwrap();
        assert_eq!(shortened.output[&0], [(4, 5, 21.), (5, 5, 21.)]);
        reloaded.pivot_record_edits.extend(shortened.parts);
        let Content::Sheets(sheets) = &mut reloaded.content else {
            panic!()
        };
        for (row, col, value) in shortened.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        let saved = crate::formats::xlsx::write(&reloaded).unwrap();
        assert_eq!(saved.get(records).unwrap().attr("count"), Some("2"));
        assert_eq!(
            saved.get(cache_path).unwrap().attr("recordCount"),
            Some("2")
        );
        let mut reloaded = crate::formats::xlsx::read(saved).unwrap();
        reloaded.recalculate();
        assert_eq!(compare_local_records(&reloaded).unwrap().matching, 1);

        for (insert, indexed, alternate) in [
            (false, false, None),
            (true, false, None),
            (false, true, None),
            (true, true, None),
            (false, false, Some("文字列")),
            (false, true, Some("TRUE")),
            (true, true, Some("文字列")),
        ] {
            let mut changed_type = doc.clone();
            let package = std::sync::Arc::make_mut(changed_type.package.as_mut().unwrap());
            let part = "xl/pivotTables/pivotTable1.xml";
            let mut table = package.get(part).unwrap();
            table.child_mut("location").unwrap().set("ref", "D3:H5");
            let mut columns = Element::new("colFields").with("count", "1");
            columns.push(Element::new("field").with("x", "-2"));
            table.push(columns);
            let fields = table.child_mut("dataFields").unwrap();
            fields.set("count", "4");
            fields.child_mut("dataField").unwrap().set("name", "合計");
            for (name, kind) in [
                ("平均", "average"),
                ("個数", "count"),
                ("数値の個数", "countNums"),
            ] {
                fields.push(
                    Element::new("dataField")
                        .with("fld", "1")
                        .with("name", name)
                        .with("subtotal", kind),
                );
            }
            package.put(part, &table);
            if indexed {
                let cache_part = "xl/pivotCache/cache1.xml";
                let mut cache = package.get(cache_part).unwrap();
                let mut shared = Element::new("sharedItems")
                    .with("count", if insert { "4" } else { "3" })
                    .with("containsDate", "1")
                    .with("minDate", "2020-01-01T00:00:00")
                    .with("maxDate", "2020-01-02T00:00:00")
                    .with("containsNumber", "1")
                    .with("containsString", "0")
                    .with(
                        "containsBlank",
                        if insert && alternate.is_none() {
                            "1"
                        } else {
                            "0"
                        },
                    );
                shared.push(Element::new("n").with("v", "12.5"));
                shared.push(if insert {
                    match alternate {
                        Some(text) => Element::new("s").with("v", text),
                        None => Element::new("m"),
                    }
                } else {
                    Element::new("n").with("v", "7.5")
                });
                shared.push(Element::new("n").with("v", "13"));
                if insert {
                    shared.push(Element::new("n").with("v", "8"));
                }
                cache
                    .child_mut("cacheFields")
                    .unwrap()
                    .elements_mut()
                    .nth(1)
                    .unwrap()
                    .push(shared);
                package.put(cache_part, &cache);
                package.parts.insert(records.into(),
                    "<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><x v=\"0\"/><s v=\"東\"/></r><r><x v=\"0\"/><x v=\"1\"/><m/></r></pivotCacheRecords>".as_bytes().to_vec());
            } else if insert {
                package.parts.insert(records.into(),
                    "<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><s v=\"東\"/></r><r><x v=\"0\"/><m/><m/></r></pivotCacheRecords>".as_bytes().to_vec());
            }
            let Content::Sheets(sheets) = &mut changed_type.content else {
                panic!()
            };
            if !insert {
                sheets[0].ensure_cell(3, 2).input = alternate.unwrap_or_default().into();
            }
            for (column, label) in (5..=8).zip(["合計", "平均", "個数", "数値の個数"]) {
                sheets[0].ensure_cell(3, column).input = label.into();
            }
            let old = if insert {
                [
                    "12.5",
                    "12.5",
                    if alternate.is_some() { "2" } else { "1" },
                    "1",
                ]
            } else {
                ["20", "10", "2", "2"]
            };
            for row in [4, 5] {
                for (column, value) in (5..=8).zip(old) {
                    sheets[0].ensure_cell(row, column).input = value.into();
                }
            }
            changed_type.recalculate();
            let plan = prepare_refresh(&changed_type, 0, (4, 4)).unwrap();
            let new = if insert {
                [21., 10.5, 2., 2.]
            } else {
                [13., 13., if alternate.is_some() { 2. } else { 1. }, 1.]
            };
            let expected = [4, 5]
                .into_iter()
                .flat_map(|row| {
                    (5..=8)
                        .zip(new.into_iter().zip(old))
                        .filter(|(_, (value, old))| *value != old.parse::<f64>().unwrap())
                        .map(move |(col, (value, _))| (row, col, value))
                })
                .collect::<Vec<_>>();
            assert_eq!(plan.output[&0], expected);
            changed_type.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut changed_type.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            changed_type.recalculate();
            let saved = crate::formats::xlsx::write(&changed_type).unwrap();
            let cache = saved.get("xl/pivotCache/cache1.xml").unwrap();
            let shared = cache
                .child("cacheFields")
                .unwrap()
                .elements()
                .nth(1)
                .unwrap()
                .child("sharedItems")
                .unwrap();
            assert_eq!(
                shared.attr("containsBlank"),
                Some(if alternate.is_some() || (insert && !indexed) {
                    "0"
                } else {
                    "1"
                })
            );
            assert_eq!(
                shared.attr("containsString"),
                Some(if alternate == Some("文字列") {
                    "1"
                } else {
                    "0"
                })
            );
            assert_eq!(shared.attr("maxValue"), Some("13"));
            assert_eq!(shared.attr("containsNonDate"), Some("1"));
            assert_eq!(
                shared.attr("containsInteger"),
                Some(if indexed { "0" } else { "1" })
            );
            if indexed {
                assert_eq!(shared.attr("count"), Some("4"));
                assert_eq!(shared.attr("containsDate"), Some("0"));
                assert_eq!(shared.attr("minDate"), None);
                assert_eq!(shared.attr("maxDate"), None);
                assert_eq!(shared.elements().next().unwrap().attr("v"), Some("12.5"));
                let last = shared.elements().last().unwrap();
                assert_eq!(
                    last.local(),
                    if insert {
                        "n"
                    } else if alternate == Some("TRUE") {
                        "b"
                    } else {
                        "m"
                    }
                );
                let saved_records = saved.get(records).unwrap();
                assert_eq!(
                    saved_records
                        .elements()
                        .map(|row| row.elements().nth(1).unwrap().attr("v").unwrap())
                        .collect::<Vec<_>>(),
                    ["2", "3"]
                );
            }
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(!prepare_refresh(&reopened, 0, (4, 4)).unwrap().has_changes());
        }

        let mut formulas = doc.clone();
        let Content::Sheets(sheets) = &mut formulas.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "=B3+5".into();
        formulas.recalculate();
        let formula_plan = prepare_refresh(&formulas, 0, (4, 4)).unwrap();
        assert_eq!(formula_plan.output[&0], [(4, 5, 21.), (5, 5, 21.)]);
        let mut feedback = formulas.clone();
        let Content::Sheets(sheets) = &mut feedback.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "=E4-7".into();
        feedback.recalculate();
        let Content::Sheets(sheets) = &feedback.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(2, 2).unwrap().number(), Some(13.));
        assert!(
            prepare_refresh(&feedback, 0, (4, 4))
                .err()
                .unwrap()
                .contains("数式結果が変わる")
        );

        formulas.pivot_record_edits.extend(formula_plan.parts);
        let Content::Sheets(sheets) = &mut formulas.content else {
            panic!()
        };
        for (row, col, value) in formula_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        formulas.recalculate();
        let saved = crate::formats::xlsx::write(&formulas).unwrap();
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(2, 2).unwrap().input, "=B3+5");
        assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(21.));

        let mut hierarchy = doc.clone();
        let package = std::sync::Arc::make_mut(hierarchy.package.as_mut().unwrap());
        let cache_path = "xl/pivotCache/cache1.xml";
        let mut cache = package.get(cache_path).unwrap();
        let mut regions = Element::new("sharedItems").with("count", "2");
        regions.push(Element::new("s").with("v", "東"));
        regions.push(Element::new("s").with("v", "西"));
        cache
            .child_mut("cacheFields")
            .unwrap()
            .elements_mut()
            .nth(2)
            .unwrap()
            .push(regions);
        package.put(cache_path, &cache);
        package.parts.insert(records.into(), b"<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><x v=\"0\"/></r><r><x v=\"0\"/><n v=\"7.5\"/><x v=\"1\"/></r></pivotCacheRecords>".to_vec());
        let pivot_path = "xl/pivotTables/pivotTable1.xml";
        let mut table = package.get(pivot_path).unwrap();
        let location = table.child_mut("location").unwrap();
        location.set("ref", "D3:F6");
        location.set("firstDataCol", "2");
        let rows = table.child_mut("rowFields").unwrap();
        rows.set("count", "2");
        rows.push(Element::new("field").with("x", "2"));
        let mut fields = Element::new("pivotFields").with("count", "3");
        for count in [1, 0, 2] {
            let mut field = Element::new("pivotField");
            if count == 0 {
                field.set("dataField", "1");
            } else {
                field.set("axis", "axisRow");
                let mut items = Element::new("items").with("count", &count.to_string());
                for index in 0..count {
                    items.push(Element::new("item").with("x", &index.to_string()));
                }
                field.push(items);
            }
            fields.push(field);
        }
        table.push(fields);
        let mut row_items = Element::new("rowItems").with("count", "3");
        let mut east = Element::new("i");
        east.push(Element::new("x"));
        east.push(Element::new("x"));
        row_items.push(east);
        let mut west = Element::new("i").with("r", "1");
        west.push(Element::new("x").with("v", "1"));
        row_items.push(west);
        row_items.push(Element::new("i").with("t", "grand"));
        table.push(row_items);
        package.put(pivot_path, &table);
        let Content::Sheets(sheets) = &mut hierarchy.content else {
            panic!()
        };
        for (row, col, input) in [
            (3, 3, "西"),
            (4, 5, "東"),
            (4, 6, "12.5"),
            (5, 4, ""),
            (5, 5, "西"),
            (5, 6, "7.5"),
            (6, 4, "総計"),
            (6, 6, "20"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        hierarchy.recalculate();
        for (row, expected) in [(4, "12.5"), (5, "7.5")] {
            let detail = detail_sheet(&hierarchy, 0, (row, 6)).unwrap();
            assert_eq!(detail.cell(2, 2).unwrap().input, expected);
            assert!(detail.cell(3, 2).is_none());
        }
        assert!(detail_sheet(&hierarchy, 0, (5, 5)).is_err());
        let mut filtered_hierarchy = hierarchy.clone();
        let package = std::sync::Arc::make_mut(filtered_hierarchy.package.as_mut().unwrap());
        let mut filtered_table = table.clone();
        filtered_table
            .child_mut("location")
            .unwrap()
            .set("ref", "D3:F5");
        let rows = filtered_table.child_mut("rowItems").unwrap();
        rows.children.remove(1);
        rows.set("count", "2");
        filtered_table.push(crate::formats::xml::parse(
            "<filters count=\"1\"><filter id=\"1\" fld=\"2\" type=\"captionEqual\" stringValue1=\"東\"><autoFilter ref=\"A1\"><filterColumn colId=\"0\"><customFilters><customFilter val=\"東\"/></customFilters></filterColumn></autoFilter></filter></filters>".as_bytes()
        ).unwrap());
        package.put(pivot_path, &filtered_table);
        let Content::Sheets(sheets) = &mut filtered_hierarchy.content else {
            panic!()
        };
        sheets[0].ensure_cell(5, 4).input = "総計".into();
        sheets[0].ensure_cell(5, 5).input.clear();
        sheets[0].ensure_cell(5, 6).input = "12.5".into();
        filtered_hierarchy.recalculate();
        let detail = detail_sheet(&filtered_hierarchy, 0, (5, 6)).unwrap();
        assert_eq!(detail.cell(2, 2).unwrap().input, "12.5");
        assert!(detail.cell(3, 2).is_none());
        assert_eq!(
            prepare_refresh(&filtered_hierarchy, 0, (4, 4))
                .unwrap()
                .output[&0],
            [(4, 6, 13.), (5, 6, 13.)]
        );

        let mut matrix = hierarchy.clone();
        let package = std::sync::Arc::make_mut(matrix.package.as_mut().unwrap());
        let mut cache = package.get(cache_path).unwrap();
        let labels = cache
            .child_mut("cacheFields")
            .unwrap()
            .child_mut("cacheField")
            .unwrap()
            .child_mut("sharedItems")
            .unwrap();
        labels.set("count", "2");
        labels.push(Element::new("s").with("v", "別分類"));
        package.put(cache_path, &cache);
        package.parts.insert(records.into(), b"<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><x v=\"0\"/></r><r><x v=\"1\"/><n v=\"7.5\"/><x v=\"1\"/></r></pivotCacheRecords>".to_vec());
        let mut matrix_table = table.clone();
        let location = matrix_table.child_mut("location").unwrap();
        location.set("ref", "D3:G7");
        location.set("firstDataRow", "2");
        location.set("firstDataCol", "1");
        matrix_table.remove("rowFields");
        matrix_table.remove("rowItems");
        for (fields, items, index) in [
            ("rowFields", "rowItems", " 00 "),
            ("colFields", "colItems", " 02 "),
        ] {
            let mut axis = Element::new(fields).with("count", "1");
            axis.push(Element::new("field").with("x", index));
            matrix_table.push(axis);
            let mut axis_items = Element::new(items).with("count", "3");
            for index in [" 00 ", " 01 "] {
                let mut item = Element::new("i").with("r", " 00 ").with("i", " 00 ");
                item.push(Element::new("x").with("v", index));
                axis_items.push(item);
            }
            axis_items.push(Element::new("i").with("t", "grand"));
            matrix_table.push(axis_items);
        }
        let fields = matrix_table.child_mut("pivotFields").unwrap();
        let items = fields
            .child_mut("pivotField")
            .unwrap()
            .child_mut("items")
            .unwrap();
        items.set("count", "2");
        items.push(Element::new("item").with("x", " 01 "));
        fields.elements_mut().nth(2).unwrap().set("axis", "axisCol");
        package.put(pivot_path, &matrix_table);
        let Content::Sheets(sheets) = &mut matrix.content else {
            panic!()
        };
        for (row, col, input) in [
            (3, 1, "別分類"),
            (4, 4, "分類"),
            (4, 5, "東"),
            (4, 6, "西"),
            (4, 7, "総計"),
            (5, 4, "日本語"),
            (5, 5, "12.5"),
            (5, 6, ""),
            (5, 7, "12.5"),
            (6, 4, "別分類"),
            (6, 5, ""),
            (6, 6, "7.5"),
            (6, 7, "7.5"),
            (7, 4, "総計"),
            (7, 5, "12.5"),
            (7, 6, "7.5"),
            (7, 7, "20"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        matrix.recalculate();
        let detail_amounts = |doc: &Document, cursor| {
            let detail = detail_sheet(doc, 0, cursor).unwrap();
            (2..)
                .map_while(|row| detail.cell(row, 2).map(|cell| cell.input.clone()))
                .collect::<Vec<_>>()
        };
        for (cursor, expected) in [
            ((5, 5), &["12.5"][..]),
            ((6, 6), &["7.5"][..]),
            ((5, 7), &["12.5"][..]),
            ((7, 6), &["7.5"][..]),
            ((7, 7), &["12.5", "7.5"][..]),
        ] {
            assert_eq!(detail_amounts(&matrix, cursor), expected);
        }
        assert!(detail_sheet(&matrix, 0, (4, 5)).is_err());
        assert!(detail_sheet(&matrix, 0, (5, 6)).is_err());
        let mut cleared = matrix.clone();
        let Content::Sheets(sheets) = &mut cleared.content else {
            panic!()
        };
        sheets[0].ensure_cell(5, 5).input.clear();
        assert!(detail_sheet(&cleared, 0, (5, 5)).is_err());
        for mode in [
            "manual",
            "caption",
            "both",
            "row_value",
            "column_value",
            "both_values",
        ] {
            let mut filtered_columns = matrix.clone();
            let package = std::sync::Arc::make_mut(filtered_columns.package.as_mut().unwrap());
            let mut filtered_table = matrix_table.clone();
            filtered_table
                .child_mut("location")
                .unwrap()
                .set("ref", "D3:F6");
            for axis in ["rowItems", "colItems"] {
                let items = filtered_table.child_mut(axis).unwrap();
                items.children.remove(1);
                items.set("count", "2");
            }
            if mode == "manual" {
                let field = filtered_table
                    .child_mut("pivotFields")
                    .unwrap()
                    .elements_mut()
                    .nth(2)
                    .unwrap();
                field
                    .child_mut("items")
                    .unwrap()
                    .elements_mut()
                    .nth(1)
                    .unwrap()
                    .set("h", "1");
            } else {
                let mut filter = Element::new("filter").with("id", "1");
                let criterion = if matches!(mode, "row_value" | "column_value" | "both_values") {
                    filter.set("fld", if mode == "row_value" { " 00 " } else { " 02 " });
                    filter.set("type", "valueGreaterThan");
                    filter.set("iMeasureFld", " 00 ");
                    filter.set("evalOrder", " -01 ");
                    let (row, col) = if mode == "row_value" { (1, 0) } else { (0, 1) };
                    package.parts.insert(records.into(), format!(
                        "<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><x v=\"0\"/></r><r><x v=\"{row}\"/><n v=\"7.5\"/><x v=\"{col}\"/></r></pivotCacheRecords>"
                    ).into_bytes());
                    Element::new("customFilter")
                        .with("operator", "greaterThan")
                        .with("val", "10")
                } else {
                    filter.set("fld", "2");
                    filter.set("type", "captionEqual");
                    filter.set("stringValue1", "東");
                    Element::new("customFilter").with("val", "東")
                };
                let mut auto = Element::new("autoFilter").with("ref", "A1");
                let mut column = Element::new("filterColumn").with("colId", "0");
                let mut custom = Element::new("customFilters");
                custom.push(criterion);
                column.push(custom);
                auto.push(column);
                filter.push(auto);
                let combined = matches!(mode, "both" | "both_values");
                let mut filters =
                    Element::new("filters").with("count", if combined { "2" } else { "1" });
                if combined {
                    let mut row_filter = filter.clone();
                    row_filter.set("id", "2");
                    row_filter.set("fld", "0");
                    let row_value = if mode == "both" {
                        row_filter.set("stringValue1", "日本語");
                        "日本語"
                    } else {
                        "15"
                    };
                    row_filter
                        .child_mut("autoFilter")
                        .unwrap()
                        .child_mut("filterColumn")
                        .unwrap()
                        .child_mut("customFilters")
                        .unwrap()
                        .child_mut("customFilter")
                        .unwrap()
                        .set("val", row_value);
                    filters.push(row_filter);
                    filtered_table.set("multipleFieldFilters", "1");
                    let mut cache = package.get(cache_path).unwrap();
                    cache.set("recordCount", "4");
                    cache
                        .child_mut("cacheSource")
                        .unwrap()
                        .child_mut("worksheetSource")
                        .unwrap()
                        .set("ref", "A1:C5");
                    package.put(cache_path, &cache);
                    package.parts.insert(records.into(), b"<pivotCacheRecords count=\"4\"><r><x v=\"0\"/><n v=\"12.5\"/><x v=\"0\"/></r><r><x v=\"1\"/><n v=\"7.5\"/><x v=\"1\"/></r><r><x v=\"0\"/><n v=\"5\"/><x v=\"1\"/></r><r><x v=\"1\"/><n v=\"6\"/><x v=\"0\"/></r></pivotCacheRecords>".to_vec());
                }
                filters.push(filter);
                filtered_table.push(filters);
            }
            package.put(pivot_path, &filtered_table);
            let Content::Sheets(sheets) = &mut filtered_columns.content else {
                panic!()
            };
            if mode == "row_value" {
                sheets[0].ensure_cell(3, 3).input = "東".into();
            } else if mode == "column_value" {
                sheets[0].ensure_cell(3, 1).input = "日本語".into();
            } else if matches!(mode, "both" | "both_values") {
                for (row, col, value) in [
                    (4, 1, "日本語"),
                    (4, 2, "9"),
                    (4, 3, "西"),
                    (5, 1, "別分類"),
                    (5, 2, if mode == "both" { "11" } else { "6" }),
                    (5, 3, "東"),
                ] {
                    sheets[0].ensure_cell(row, col).input = value.into();
                }
            }
            for (row, col, value) in [
                (4, 6, "総計"),
                (5, 6, "12.5"),
                (6, 4, "総計"),
                (6, 5, "12.5"),
                (6, 6, "12.5"),
            ] {
                sheets[0].ensure_cell(row, col).input = value.into();
            }
            filtered_columns.recalculate();
            for cursor in [(5, 5), (5, 6), (6, 5), (6, 6)] {
                assert_eq!(detail_amounts(&filtered_columns, cursor), ["12.5"]);
            }
            if mode == "both_values" {
                let mut reversed = filtered_columns.clone();
                let mut reversed_table = filtered_table.clone();
                reversed_table
                    .child_mut("filters")
                    .unwrap()
                    .children
                    .swap(0, 1);
                std::sync::Arc::make_mut(reversed.package.as_mut().unwrap())
                    .put(pivot_path, &reversed_table);
                assert!(prepare_refresh(&reversed, 0, (5, 5)).is_err());
                for (filter, order) in reversed_table
                    .child_mut("filters")
                    .unwrap()
                    .elements_mut()
                    .zip([" 02 ", " 01 "])
                {
                    filter.set("evalOrder", order);
                }
                std::sync::Arc::make_mut(reversed.package.as_mut().unwrap())
                    .put(pivot_path, &reversed_table);
                assert_eq!(
                    prepare_refresh(&reversed, 0, (5, 5)).unwrap().output[&0],
                    [(5, 5, 13.), (5, 6, 13.), (6, 5, 13.), (6, 6, 13.)]
                );
            }
            if matches!(mode, "row_value" | "column_value") {
                let mut crossing = filtered_columns.clone();
                let Content::Sheets(sheets) = &mut crossing.content else {
                    panic!()
                };
                sheets[0].ensure_cell(3, 2).input = "11".into();
                crossing.recalculate();
                assert!(prepare_refresh(&crossing, 0, (5, 5)).is_err());
            }
            let plan = prepare_refresh(&filtered_columns, 0, (5, 5)).unwrap();
            assert_eq!(
                plan.output[&0],
                [(5, 5, 13.), (5, 6, 13.), (6, 5, 13.), (6, 6, 13.)]
            );
            filtered_columns.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut filtered_columns.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            filtered_columns.recalculate();
            let saved = crate::formats::xlsx::write(&filtered_columns).unwrap();
            assert_eq!(saved.parts[pivot_path], filtered_table.bytes());
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(detail_amounts(&reopened, (6, 6)), ["13"]);
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                prepare_refresh(&reopened, 0, (5, 5))
                    .unwrap()
                    .output
                    .is_empty()
            );
        }
        let mut multi_matrix = matrix.clone();
        let package = std::sync::Arc::make_mut(multi_matrix.package.as_mut().unwrap());
        let mut multi_table = matrix_table.clone();
        multi_table
            .child_mut("location")
            .unwrap()
            .set("ref", "D3:J7");
        let columns = multi_table.child_mut("colFields").unwrap();
        columns.set("count", "2");
        columns.push(Element::new("field").with("x", "-2"));
        let measures = multi_table.child_mut("dataFields").unwrap();
        measures.set("count", "2");
        measures.push(
            Element::new("dataField")
                .with("fld", "1")
                .with("name", "平均")
                .with("subtotal", "average"),
        );
        let items = multi_table.child_mut("colItems").unwrap();
        items.children.clear();
        items.set("count", "6");
        for index in ["0", "1"] {
            let mut average = Element::new("i").with("i", "1");
            average.push(Element::new("x").with("v", index));
            average.push(Element::new("x").with("v", "1"));
            items.push(average);
            let mut sum = Element::new("i").with("r", "1");
            sum.push(Element::new("x"));
            items.push(sum);
        }
        items.push(Element::new("i").with("t", "grand").with("i", "1"));
        items.push(Element::new("i").with("t", "grand"));
        package.put(pivot_path, &multi_table);
        let Content::Sheets(sheets) = &mut multi_matrix.content else {
            panic!()
        };
        for (row, entries) in [
            (5, ["12.5", "12.5", "", "", "12.5", "12.5"]),
            (6, ["", "", "7.5", "7.5", "7.5", "7.5"]),
            (7, ["12.5", "12.5", "7.5", "7.5", "10", "20"]),
        ] {
            for (column, entry) in (5..=10).zip(entries) {
                sheets[0].ensure_cell(row, column).input = entry.into();
            }
        }
        multi_matrix.recalculate();
        let mut row_matrix = multi_matrix.clone();
        let package = std::sync::Arc::make_mut(row_matrix.package.as_mut().unwrap());
        let mut row_table = multi_table.clone();
        row_table.set("dataOnRows", "1");
        let location = row_table.child_mut("location").unwrap();
        location.set("ref", "D3:H10");
        location.set("firstDataCol", "2");
        let row_fields = row_table.child_mut("rowFields").unwrap();
        row_fields.set("count", "2");
        row_fields.push(Element::new("field").with("x", "-2"));
        let mut row_items = Element::new("rowItems").with("count", "6");
        row_items.children = row_table.child("colItems").unwrap().children.clone();
        for name in ["colFields", "colItems", "rowItems"] {
            row_table.remove(name);
        }
        row_table.push(matrix_table.child("colFields").unwrap().clone());
        row_table.push(matrix_table.child("colItems").unwrap().clone());
        row_table.push(row_items);
        package.put(pivot_path, &row_table);
        let Content::Sheets(sheets) = &mut row_matrix.content else {
            panic!()
        };
        for (row, label, measure, data) in [
            (5, "日本語", "平均", ["12.5", "", "12.5"]),
            (6, "", "合計", ["12.5", "", "12.5"]),
            (7, "別分類", "平均", ["", "7.5", "7.5"]),
            (8, "", "合計", ["", "7.5", "7.5"]),
            (9, "総計", "平均", ["12.5", "7.5", "10"]),
            (10, "", "合計", ["12.5", "7.5", "20"]),
        ] {
            sheets[0].ensure_cell(row, 4).input = label.into();
            sheets[0].ensure_cell(row, 5).input = measure.into();
            for (column, value) in (6..=8).zip(data) {
                sheets[0].ensure_cell(row, column).input = value.into();
            }
        }
        row_matrix.recalculate();
        assert_eq!(detail_amounts(&row_matrix, (8, 7)), ["7.5"]);
        assert_eq!(detail_amounts(&row_matrix, (9, 8)), ["12.5", "7.5"]);
        assert!(detail_sheet(&row_matrix, 0, (8, 5)).is_err());
        for on_rows in [false, true] {
            let (mut outer, mut outer_table, fields_name, items_name) = if on_rows {
                (
                    row_matrix.clone(),
                    row_table.clone(),
                    "rowFields",
                    "rowItems",
                )
            } else {
                (
                    multi_matrix.clone(),
                    multi_table.clone(),
                    "colFields",
                    "colItems",
                )
            };
            let axis = outer_table.child_mut(fields_name).unwrap();
            axis.children.swap(0, 1);
            let items = outer_table.child_mut(items_name).unwrap();
            items.children.clear();
            for metric in ["1", "0"] {
                let mut first = Element::new("i").with("i", metric);
                first.push(Element::new("x").with("v", metric));
                first.push(Element::new("x"));
                items.push(first);
                let mut next = Element::new("i").with("i", metric).with("r", "1");
                next.push(Element::new("x").with("v", "1"));
                items.push(next);
                items.push(Element::new("i").with("t", "grand").with("i", metric));
            }
            std::sync::Arc::make_mut(outer.package.as_mut().unwrap()).put(pivot_path, &outer_table);
            let Content::Sheets(sheets) = &mut outer.content else {
                panic!()
            };
            let mut expected = Vec::new();
            for (index, samples) in [
                [Some((12.5, 13.)), None, Some((12.5, 13.))],
                [None, Some((7.5, 8.)), Some((7.5, 8.))],
                [Some((12.5, 13.)), Some((7.5, 8.)), Some((20., 21.))],
            ]
            .into_iter()
            .enumerate()
            {
                for (position, sample) in samples.into_iter().enumerate() {
                    for block in 0..2 {
                        let (row, col) = if on_rows {
                            (5 + 3 * block + index as u32, 6 + position as u32)
                        } else {
                            (5 + index as u32, 5 + 3 * block + position as u32)
                        };
                        let cell = sheets[0].ensure_cell(row, col);
                        if let Some((mut old, mut new)) = sample {
                            if block == 0 && index == 2 && position == 2 {
                                old = 10.;
                                new = 10.5;
                            }
                            cell.input = old.to_string();
                            expected.push((row, col, new));
                        } else {
                            cell.input.clear();
                        }
                    }
                }
            }
            expected.sort_by_key(|&(row, col, _)| (row, col));
            outer.recalculate();
            let plan = prepare_refresh(&outer, 0, (5, 6)).unwrap();
            assert_eq!(plan.output[&0], expected);
            outer.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut outer.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            outer.recalculate();
            let saved = crate::formats::xlsx::write(&outer).unwrap();
            assert_eq!(saved.parts[pivot_path], outer_table.bytes());
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                prepare_refresh(&reopened, 0, (5, 6))
                    .unwrap()
                    .output
                    .is_empty()
            );
            if !on_rows {
                let Content::Sheets(sheets) = &mut reopened.content else {
                    panic!()
                };
                for (row, col, value) in [
                    (3, 5, "平均"),
                    (3, 8, "合計"),
                    (4, 5, "東"),
                    (4, 6, "西"),
                    (4, 7, "総計"),
                    (4, 8, "東"),
                    (4, 9, "西"),
                    (4, 10, "総計"),
                    (4, 1, "日本語"),
                    (4, 2, "7"),
                    (4, 3, "北"),
                    (5, 1, "追加行"),
                    (5, 2, "3"),
                    (5, 3, "北"),
                ] {
                    sheets[0].ensure_cell(row, col).input = value.into();
                }
                reopened.recalculate();
                prepare_source_range_change(&reopened, 0, (5, 5), (1, 1, 5, 3))
                    .unwrap()
                    .unwrap()
                    .apply(&mut reopened);
                let saved = crate::formats::xlsx::write(&reopened).unwrap();
                let expanded = saved.get(pivot_path).unwrap();
                assert_eq!(
                    expanded.child("location").unwrap().attr("ref"),
                    Some("D3:L8")
                );
                assert_eq!(expanded.child("colItems").unwrap().attr("count"), Some("8"));
                let mut reopened = crate::formats::xlsx::read(saved).unwrap();
                reopened.recalculate();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                for (col, label) in
                    (5..=12).zip(["東", "西", "北", "総計", "東", "西", "北", "総計"])
                {
                    assert_eq!(sheets[0].cell(4, col).unwrap().value, label);
                }
                assert_eq!(sheets[0].cell(3, 9).unwrap().value, "合計");
                assert_eq!(sheets[0].cell(5, 8).unwrap().number(), Some(10.));
                assert_eq!(sheets[0].cell(5, 12).unwrap().number(), Some(20.));
                assert_eq!(sheets[0].cell(7, 4).unwrap().value, "追加行");
                assert_eq!(sheets[0].cell(7, 7).unwrap().number(), Some(3.));
                assert_eq!(sheets[0].cell(7, 11).unwrap().number(), Some(3.));
                assert_eq!(sheets[0].cell(8, 8).unwrap().number(), Some(7.75));
                assert_eq!(sheets[0].cell(8, 12).unwrap().number(), Some(31.));
                assert!(
                    sheets[0]
                        .cell(6, 11)
                        .is_none_or(|cell| cell.input.is_empty())
                );
                assert!(!prepare_refresh(&reopened, 0, (5, 5)).unwrap().has_changes());
                prepare_source_range_change(&reopened, 0, (5, 5), (1, 1, 3, 3))
                    .unwrap()
                    .unwrap()
                    .apply(&mut reopened);
                let saved = crate::formats::xlsx::write(&reopened).unwrap();
                let contracted = saved.get(pivot_path).unwrap();
                assert_eq!(
                    contracted.child("location").unwrap().attr("ref"),
                    Some("D3:J7")
                );
                let mut reopened = crate::formats::xlsx::read(saved).unwrap();
                reopened.recalculate();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                for (col, label) in (5..=10).zip(["東", "西", "総計", "東", "西", "総計"]) {
                    assert_eq!(sheets[0].cell(4, col).unwrap().value, label);
                }
                assert_eq!(sheets[0].cell(7, 7).unwrap().number(), Some(10.5));
                assert_eq!(sheets[0].cell(7, 10).unwrap().number(), Some(21.));
                assert!(!prepare_refresh(&reopened, 0, (5, 5)).unwrap().has_changes());
            } else {
                let Content::Sheets(sheets) = &mut reopened.content else {
                    panic!()
                };
                for row in 3..=10 {
                    sheets[0].ensure_cell(row, 9).input.clear();
                }
                for (row, col, value) in [
                    (5, 4, "平均"),
                    (6, 4, ""),
                    (7, 4, ""),
                    (8, 4, "合計"),
                    (9, 4, ""),
                    (10, 4, ""),
                    (5, 5, "日本語"),
                    (6, 5, "別分類"),
                    (7, 5, "総計"),
                    (8, 5, "日本語"),
                    (9, 5, "別分類"),
                    (10, 5, "総計"),
                    (4, 1, "追加行"),
                    (4, 2, "7"),
                    (4, 3, "北"),
                ] {
                    sheets[0].ensure_cell(row, col).input = value.into();
                }
                reopened.recalculate();
                prepare_source_range_change(&reopened, 0, (5, 6), (1, 1, 4, 3))
                    .unwrap()
                    .unwrap()
                    .apply(&mut reopened);
                let saved = crate::formats::xlsx::write(&reopened).unwrap();
                let expanded = saved.get(pivot_path).unwrap();
                assert_eq!(
                    expanded.child("location").unwrap().attr("ref"),
                    Some("D3:I12")
                );
                assert_eq!(expanded.child("rowItems").unwrap().attr("count"), Some("8"));
                let mut reopened = crate::formats::xlsx::read(saved).unwrap();
                reopened.recalculate();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                let sheet = &sheets[0];
                for (row, label) in (5..=12).zip([
                    "日本語",
                    "別分類",
                    "追加行",
                    "総計",
                    "日本語",
                    "別分類",
                    "追加行",
                    "総計",
                ]) {
                    assert_eq!(sheet.cell(row, 5).unwrap().value, label);
                }
                assert_eq!(sheet.cell(9, 4).unwrap().value, "合計");
                assert_eq!(sheet.cell(7, 8).unwrap().number(), Some(7.));
                assert_eq!(sheet.cell(11, 9).unwrap().number(), Some(7.));
                assert!(sheet.cell(11, 7).is_none_or(|cell| cell.input.is_empty()));
                assert!((sheet.cell(8, 9).unwrap().number().unwrap() - 28. / 3.).abs() < 1e-10);
                assert_eq!(sheet.cell(12, 9).unwrap().number(), Some(28.));
                assert!(!prepare_refresh(&reopened, 0, (5, 6)).unwrap().has_changes());
                let Content::Sheets(sheets) = &mut reopened.content else {
                    panic!()
                };
                for col in 1..=3 {
                    let first = sheets[0].cell(2, col).unwrap().input.clone();
                    let last = sheets[0].cell(4, col).unwrap().input.clone();
                    sheets[0].ensure_cell(2, col).input = last;
                    sheets[0].ensure_cell(4, col).input = first;
                }
                reopened.recalculate();
                prepare_refresh(&reopened, 0, (5, 6))
                    .unwrap()
                    .apply(&mut reopened);
                prepare_source_range_change(&reopened, 0, (5, 6), (1, 1, 3, 3))
                    .unwrap()
                    .unwrap()
                    .apply(&mut reopened);
                let saved = crate::formats::xlsx::write(&reopened).unwrap();
                let contracted = saved.get(pivot_path).unwrap();
                assert_eq!(
                    contracted.child("location").unwrap().attr("ref"),
                    Some("D3:H10")
                );
                let mut reopened = crate::formats::xlsx::read(saved).unwrap();
                reopened.recalculate();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                let sheet = &sheets[0];
                for (row, label) in
                    (5..=10).zip(["別分類", "追加行", "総計", "別分類", "追加行", "総計"])
                {
                    assert_eq!(sheet.cell(row, 5).unwrap().value, label);
                }
                assert_eq!(sheet.cell(5, 4).unwrap().value, "平均");
                assert_eq!(sheet.cell(8, 4).unwrap().value, "合計");
                assert_eq!(sheet.cell(7, 8).unwrap().number(), Some(7.5));
                assert_eq!(sheet.cell(10, 8).unwrap().number(), Some(15.));
                assert!(!prepare_refresh(&reopened, 0, (5, 6)).unwrap().has_changes());
            }
        }
        let row_plan = prepare_refresh(&row_matrix, 0, (5, 6)).unwrap();
        assert_eq!(
            row_plan.output[&0],
            [
                (5, 6, 13.),
                (5, 8, 13.),
                (6, 6, 13.),
                (6, 8, 13.),
                (7, 7, 8.),
                (7, 8, 8.),
                (8, 7, 8.),
                (8, 8, 8.),
                (9, 6, 13.),
                (9, 7, 8.),
                (9, 8, 10.5),
                (10, 6, 13.),
                (10, 7, 8.),
                (10, 8, 21.),
            ]
        );
        row_matrix.pivot_record_edits.extend(row_plan.parts);
        let Content::Sheets(sheets) = &mut row_matrix.content else {
            panic!()
        };
        for (row, col, value) in row_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        row_matrix.recalculate();
        let saved = crate::formats::xlsx::write(&row_matrix).unwrap();
        assert_eq!(saved.parts[pivot_path], row_table.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (5, 6))
                .unwrap()
                .output
                .is_empty()
        );

        let mut expanded_rows = reopened;
        let Content::Sheets(sheets) = &mut expanded_rows.content else {
            panic!()
        };
        for row in 3..=10 {
            sheets[0].ensure_cell(row, 9).input.clear();
        }
        sheets[0].ensure_cell(4, 8).input = "総計".into();
        for (column, input) in [(1, "日本語"), (2, "7"), (3, "北")] {
            sheets[0].ensure_cell(4, column).input = input.into();
        }
        expanded_rows.recalculate();
        prepare_source_range_change(&expanded_rows, 0, (5, 6), (1, 1, 4, 3))
            .unwrap()
            .unwrap()
            .apply(&mut expanded_rows);
        let saved = crate::formats::xlsx::write(&expanded_rows).unwrap();
        let expanded_table = saved.get(pivot_path).unwrap();
        assert_eq!(
            expanded_table.child("location").unwrap().attr("ref"),
            Some("D3:I10")
        );
        assert_eq!(
            expanded_table.child("rowItems").unwrap().bytes(),
            row_table.child("rowItems").unwrap().bytes(),
        );
        let mut expanded_rows = crate::formats::xlsx::read(saved).unwrap();
        expanded_rows.recalculate();
        let Content::Sheets(sheets) = &expanded_rows.content else {
            panic!()
        };
        let sheet = &sheets[0];
        assert_eq!(sheet.cell(4, 8).unwrap().value, "北");
        assert_eq!(sheet.cell(4, 9).unwrap().value, "総計");
        for (row, new_column, grand_total) in [
            (5, Some(7.), 10.),
            (6, Some(7.), 20.),
            (7, None, 8.),
            (8, None, 8.),
            (9, Some(7.), 28. / 3.),
            (10, Some(7.), 28.),
        ] {
            assert_eq!(
                sheet.cell(row, 8).and_then(|cell| cell.number()),
                new_column
            );
            assert!((sheet.cell(row, 9).unwrap().number().unwrap() - grand_total).abs() < 1e-10);
        }
        assert!(
            !prepare_refresh(&expanded_rows, 0, (5, 6))
                .unwrap()
                .has_changes()
        );
        prepare_source_range_change(&expanded_rows, 0, (5, 6), (1, 1, 3, 3))
            .unwrap()
            .unwrap()
            .apply(&mut expanded_rows);
        let saved = crate::formats::xlsx::write(&expanded_rows).unwrap();
        let contracted = saved.get(pivot_path).unwrap();
        assert_eq!(
            contracted.child("location").unwrap().attr("ref"),
            Some("D3:H10")
        );
        let mut expanded_rows = crate::formats::xlsx::read(saved).unwrap();
        expanded_rows.recalculate();
        let Content::Sheets(sheets) = &expanded_rows.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(5, 5).unwrap().value, "平均");
        assert_eq!(sheets[0].cell(6, 5).unwrap().value, "合計");
        assert_eq!(sheets[0].cell(4, 8).unwrap().value, "総計");
        assert_eq!(sheets[0].cell(9, 8).unwrap().number(), Some(10.5));
        assert_eq!(sheets[0].cell(10, 8).unwrap().number(), Some(21.));
        assert!(
            !prepare_refresh(&expanded_rows, 0, (5, 6))
                .unwrap()
                .has_changes()
        );

        let Content::Sheets(sheets) = &mut expanded_rows.content else {
            panic!()
        };
        for (column, input) in [(1, "追加行"), (2, "7"), (3, "東")] {
            sheets[0].ensure_cell(4, column).input = input.into();
        }
        for (column, input) in [(1, "日本語"), (2, "5"), (3, "西")] {
            sheets[0].ensure_cell(5, column).input = input.into();
        }
        expanded_rows.recalculate();
        prepare_source_range_change(&expanded_rows, 0, (5, 6), (1, 1, 5, 3))
            .unwrap()
            .unwrap()
            .apply(&mut expanded_rows);
        let saved = crate::formats::xlsx::write(&expanded_rows).unwrap();
        let expanded_table = saved.get(pivot_path).unwrap();
        assert_eq!(
            expanded_table.child("location").unwrap().attr("ref"),
            Some("D3:H12")
        );
        assert_eq!(
            expanded_table.child("rowItems").unwrap().attr("count"),
            Some("8")
        );
        let mut expanded_rows = crate::formats::xlsx::read(saved).unwrap();
        expanded_rows.recalculate();
        let Content::Sheets(sheets) = &expanded_rows.content else {
            panic!()
        };
        let sheet = &sheets[0];
        assert_eq!(sheet.cell(9, 4).unwrap().value, "追加行");
        assert_eq!(sheet.cell(9, 5).unwrap().value, "平均");
        assert_eq!(sheet.cell(10, 5).unwrap().value, "合計");
        assert_eq!(sheet.cell(11, 4).unwrap().value, "総計");
        assert_eq!(sheet.cell(9, 6).unwrap().number(), Some(7.));
        assert!(sheet.cell(10, 7).is_none_or(|cell| cell.input.is_empty()));
        assert_eq!(sheet.cell(5, 7).unwrap().number(), Some(5.));
        assert_eq!(sheet.cell(6, 7).unwrap().number(), Some(5.));
        assert_eq!(sheet.cell(11, 8).unwrap().number(), Some(8.25));
        assert_eq!(sheet.cell(12, 8).unwrap().number(), Some(33.));
        assert!(
            !prepare_refresh(&expanded_rows, 0, (5, 6))
                .unwrap()
                .has_changes()
        );

        let multi_plan = prepare_refresh(&multi_matrix, 0, (5, 5)).unwrap();
        assert_eq!(
            multi_plan.output[&0],
            [
                (5, 5, 13.),
                (5, 6, 13.),
                (5, 9, 13.),
                (5, 10, 13.),
                (6, 7, 8.),
                (6, 8, 8.),
                (6, 9, 8.),
                (6, 10, 8.),
                (7, 5, 13.),
                (7, 6, 13.),
                (7, 7, 8.),
                (7, 8, 8.),
                (7, 9, 10.5),
                (7, 10, 21.),
            ]
        );
        multi_matrix.pivot_record_edits.extend(multi_plan.parts);
        let Content::Sheets(sheets) = &mut multi_matrix.content else {
            panic!()
        };
        for (row, col, value) in multi_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        multi_matrix.recalculate();
        let saved = crate::formats::xlsx::write(&multi_matrix).unwrap();
        assert_eq!(saved.parts[pivot_path], multi_table.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (5, 5))
                .unwrap()
                .output
                .is_empty()
        );

        {
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            for (row, col, input) in [
                (3, 9, "総計"),
                (4, 7, "平均"),
                (4, 8, "合計"),
                (4, 9, "平均"),
                (4, 10, "合計"),
                (4, 1, "日本語"),
                (4, 2, "7"),
                (4, 3, "北"),
            ] {
                sheets[0].ensure_cell(row, col).input = input.into();
            }
            reopened.recalculate();
            prepare_source_range_change(&reopened, 0, (5, 5), (1, 1, 4, 3))
                .unwrap()
                .unwrap()
                .apply(&mut reopened);
            let saved = crate::formats::xlsx::write(&reopened).unwrap();
            let expanded = saved.get(pivot_path).unwrap();
            assert_eq!(
                expanded.child("location").unwrap().attr("ref"),
                Some("D3:L7")
            );
            assert_eq!(expanded.child("colItems").unwrap().attr("count"), Some("8"));
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let sheet = &sheets[0];
            for (row, col, value) in [
                (3, 9, "北"),
                (4, 9, "平均"),
                (4, 10, "合計"),
                (3, 11, "総計"),
                (4, 11, "平均"),
                (4, 12, "合計"),
            ] {
                assert_eq!(sheet.cell(row, col).unwrap().value, value);
            }
            for (row, expected) in [
                (5, [Some(7.), Some(7.), Some(10.), Some(20.)]),
                (6, [None, None, Some(8.), Some(8.)]),
                (7, [Some(7.), Some(7.), Some(28. / 3.), Some(28.)]),
            ] {
                for (col, expected) in (9..=12).zip(expected) {
                    let got = sheet.cell(row, col).and_then(|cell| cell.number());
                    match (got, expected) {
                        (Some(got), Some(expected)) => assert!((got - expected).abs() < 1e-10),
                        _ => assert_eq!(got, expected),
                    }
                }
            }
            assert!(!prepare_refresh(&reopened, 0, (5, 5)).unwrap().has_changes());
        }

        {
            let mut edited_display = matrix.clone();
            let mut missing = matrix.clone();
            let package = std::sync::Arc::make_mut(missing.package.as_mut().unwrap());
            let mut table = package.get(pivot_path).unwrap();
            let caption = "対象期間に該当する集計データがありません";
            table.set("missingCaption", caption);
            table.set("showMissing", " true ");
            package.put(pivot_path, &table);
            let Content::Sheets(sheets) = &mut missing.content else {
                panic!()
            };
            sheets[0].ensure_cell(8, 8).input = "=ISBLANK(F5)".into();
            missing.recalculate();
            let saved = crate::formats::xlsx::write(&missing).unwrap();
            let mut missing = crate::formats::xlsx::read(saved).unwrap();
            missing.recalculate();
            let Content::Sheets(sheets) = &missing.content else {
                panic!()
            };
            let sheet = &sheets[0];
            assert!(sheet.cell(5, 6).is_none_or(|cell| cell.input.is_empty()));
            assert_eq!(sheet.display_cell(5, 6).unwrap().display, caption);
            assert_eq!(sheet.cell(8, 8).unwrap().value, "TRUE");
            let Content::Sheets(sheets) = &mut missing.content else {
                panic!()
            };
            let sheet = &mut sheets[0];
            let mut engine = crate::layout::TextEngine::default();
            crate::cells::autofit_columns(sheet, 6, 6, &mut engine).unwrap();
            assert!(sheet.column_width(6) > sheet.default_column_width);
            let saved = crate::formats::xlsx::write(&missing).unwrap();
            let mut missing = crate::formats::xlsx::read(saved).unwrap();
            missing.recalculate();
            let pages =
                crate::layout::pages(&missing, &mut crate::layout::TextEngine::default()).unwrap();
            let text: String = pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert!(text.contains(caption));
            let mut average = matrix.clone();
            let Content::Sheets(sheets) = &mut average.content else {
                panic!()
            };
            sheets[0].ensure_cell(2, 2).input = "対象外".into();
            average.recalculate();
            prepare_aggregate_change(&average, 0, (5, 5), 0, Aggregate::Average)
                .unwrap()
                .apply(&mut average);
            let saved = crate::formats::xlsx::write(&average).unwrap();
            let mut average = crate::formats::xlsx::read(saved).unwrap();
            average.recalculate();
            let Content::Sheets(sheets) = &mut average.content else {
                panic!()
            };
            assert_eq!(sheets[0].cell(5, 5).unwrap().value, "#DIV/0!");
            assert_eq!(sheets[0].cell(7, 7).unwrap().number(), Some(8.));
            sheets[0].ensure_cell(2, 2).input = "13".into();
            average.recalculate();
            let recovered = prepare_refresh(&average, 0, (5, 5)).unwrap();
            assert!(recovered.output[&0].contains(&(5, 5, 13.)));
            assert!(recovered.output[&0].contains(&(7, 7, 10.5)));
            let mut dispersion = matrix.clone();
            prepare_aggregate_change(
                &dispersion,
                0,
                (5, 5),
                0,
                Aggregate::Dispersion {
                    sample: true,
                    deviation: false,
                },
            )
            .unwrap()
            .apply(&mut dispersion);
            let saved = crate::formats::xlsx::write(&dispersion).unwrap();
            let mut dispersion = crate::formats::xlsx::read(saved).unwrap();
            dispersion.recalculate();
            let Content::Sheets(sheets) = &dispersion.content else {
                panic!()
            };
            let sheet = &sheets[0];
            assert_eq!(sheet.cell(5, 5).unwrap().value, "#DIV/0!");
            assert_eq!(sheet.cell(7, 7).unwrap().number(), Some(12.5));
            assert!(
                !prepare_refresh(&dispersion, 0, (5, 5))
                    .unwrap()
                    .has_changes()
            );
            let restored =
                prepare_aggregate_change(&dispersion, 0, (5, 5), 0, Aggregate::Sum).unwrap();
            assert!(restored.output[&0].contains(&(5, 5, 13.)));
            let display_plan =
                prepare_display_change(&edited_display, 0, (5, 5), 0, DisplayMode::Index).unwrap();
            assert_eq!(
                display_plan.output[&0],
                [
                    (5, 5, 21. / 13.),
                    (5, 7, 1.),
                    (6, 6, 21. / 8.),
                    (6, 7, 1.),
                    (7, 5, 1.),
                    (7, 6, 1.),
                    (7, 7, 1.)
                ]
            );
            display_plan.apply(&mut edited_display);
            let saved = crate::formats::xlsx::write(&edited_display).unwrap();
            let table = saved.get(pivot_path).unwrap();
            assert_eq!(
                table
                    .child("dataFields")
                    .unwrap()
                    .child("dataField")
                    .unwrap()
                    .attr("showDataAs"),
                Some("index")
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert!(!prepare_refresh(&reopened, 0, (5, 5)).unwrap().has_changes());
            prepare_display_change(&reopened, 0, (5, 5), 0, DisplayMode::GrandPercent)
                .unwrap()
                .apply(&mut reopened);
            let saved = crate::formats::xlsx::write(&reopened).unwrap();
            let table = saved.get(pivot_path).unwrap();
            assert_eq!(
                table
                    .child("dataFields")
                    .unwrap()
                    .child("dataField")
                    .unwrap()
                    .attr("numFmtId"),
                Some("10")
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            let format = |doc: &Document| {
                let Content::Sheets(sheets) = &doc.content else {
                    panic!()
                };
                sheets[0].cell(5, 5).unwrap().style.number_format.clone()
            };
            assert_eq!(format(&reopened), "0.00%");
            prepare_display_change(&reopened, 0, (5, 5), 0, DisplayMode::Normal)
                .unwrap()
                .apply(&mut reopened);
            assert_eq!(format(&reopened), "General");

            let mut custom = matrix.clone();
            let Content::Sheets(sheets) = &mut custom.content else {
                panic!()
            };
            sheets[0].ensure_cell(5, 5).style.number_format = "0.000".into();
            prepare_display_change(&custom, 0, (5, 5), 0, DisplayMode::GrandPercent)
                .unwrap()
                .apply(&mut custom);
            assert_eq!(format(&custom), "0.000");
        }

        for mode in ["percentOfTotal", "percentOfCol", "percentOfRow", "index"] {
            let mut ratios = matrix.clone();
            let package = std::sync::Arc::make_mut(ratios.package.as_mut().unwrap());
            let mut ratio_table = matrix_table.clone();
            ratio_table
                .child_mut("dataFields")
                .unwrap()
                .child_mut("dataField")
                .unwrap()
                .set("showDataAs", mode);
            package.put(pivot_path, &ratio_table);
            let Content::Sheets(sheets) = &mut ratios.content else {
                panic!()
            };
            let mut expected = Vec::new();
            for (row, col, before, after) in [
                (5, 5, 12.5, 13.),
                (5, 7, 12.5, 13.),
                (6, 6, 7.5, 8.),
                (6, 7, 7.5, 8.),
                (7, 5, 12.5, 13.),
                (7, 6, 7.5, 8.),
                (7, 7, 20., 21.),
            ] {
                let use_grand = match mode {
                    "percentOfCol" => col == 7,
                    "percentOfRow" => row == 7,
                    _ => true,
                };
                let (old, new) = if mode == "index" {
                    if row != 7 && col != 7 {
                        (20. / before, 21. / after)
                    } else {
                        (1., 1.)
                    }
                } else if use_grand {
                    (before / 20., after / 21.)
                } else {
                    (1., 1.)
                };
                sheets[0].ensure_cell(row, col).input = old.to_string();
                if old != new {
                    expected.push((row, col, new));
                }
            }
            ratios.recalculate();
            let plan = prepare_refresh(&ratios, 0, (5, 5)).unwrap();
            assert_eq!(plan.output[&0], expected);
            ratios.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut ratios.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            ratios.recalculate();
            let saved = crate::formats::xlsx::write(&ratios).unwrap();
            assert_eq!(saved.parts[pivot_path], ratio_table.bytes());
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                prepare_refresh(&reopened, 0, (5, 5))
                    .unwrap()
                    .parts
                    .is_empty()
            );
        }
        let matrix_plan = prepare_refresh(&matrix, 0, (5, 5)).unwrap();
        assert_eq!(
            matrix_plan.output[&0],
            [
                (5, 5, 13.),
                (5, 7, 13.),
                (6, 6, 8.),
                (6, 7, 8.),
                (7, 5, 13.),
                (7, 6, 8.),
                (7, 7, 21.)
            ]
        );
        matrix.pivot_record_edits.extend(matrix_plan.parts);
        let Content::Sheets(sheets) = &mut matrix.content else {
            panic!()
        };
        for (row, col, value) in matrix_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        matrix.recalculate();
        let saved = crate::formats::xlsx::write(&matrix).unwrap();
        assert_eq!(saved.parts[pivot_path], matrix_table.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (5, 5))
                .unwrap()
                .output
                .is_empty()
        );
        {
            let mut reopened = reopened.clone();
            let package = std::sync::Arc::make_mut(reopened.package.as_mut().unwrap());
            let mut definition = package.get(cache_path).unwrap();
            definition
                .child_mut("cacheSource")
                .unwrap()
                .child_mut("worksheetSource")
                .unwrap()
                .set("ref", "A1:C4");
            package.put(cache_path, &definition);
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            for (column, input) in [(1, "追加行"), (2, "7"), (3, "東")] {
                sheets[0].ensure_cell(4, column).input = input.into();
            }
            reopened.recalculate();
            let mut ratios = reopened.clone();
            prepare_display_change(&ratios, 0, (5, 5), 0, DisplayMode::GrandPercent)
                .unwrap()
                .apply(&mut ratios);
            let saved_ratios = crate::formats::xlsx::write(&ratios).unwrap();
            let mut ratios = crate::formats::xlsx::read(saved_ratios).unwrap();
            ratios.recalculate();
            let Content::Sheets(sheets) = &ratios.content else {
                panic!()
            };
            for (row, column, ratio) in [(7, 5, 0.25), (7, 7, 0.25), (8, 5, 20. / 28.), (8, 7, 1.)]
            {
                let cell = sheets[0].cell(row, column).unwrap();
                assert!((cell.number().unwrap() - ratio).abs() < 1e-12);
                assert_eq!(cell.style.number_format, "0.00%");
            }
            prepare_refresh(&reopened, 0, (5, 5))
                .unwrap()
                .apply(&mut reopened);
            let expanded_matrix = crate::formats::xlsx::write(&reopened).unwrap();
            let table = expanded_matrix.get(pivot_path).unwrap();
            assert_eq!(table.child("location").unwrap().attr("ref"), Some("D3:G8"));
            assert_eq!(
                table.child("colItems").unwrap().bytes(),
                matrix_table.child("colItems").unwrap().bytes()
            );
            let mut reopened = crate::formats::xlsx::read(expanded_matrix).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].cell(7, 4).unwrap().value, "追加行");
            assert_eq!(sheets[0].cell(7, 5).unwrap().number(), Some(7.));
            assert!(
                sheets[0]
                    .cell(7, 6)
                    .is_none_or(|cell| cell.input.is_empty())
            );
            assert_eq!(sheets[0].cell(7, 7).unwrap().number(), Some(7.));
            assert_eq!(sheets[0].cell(8, 5).unwrap().number(), Some(20.));
            assert_eq!(sheets[0].cell(8, 7).unwrap().number(), Some(28.));
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(!prepare_refresh(&reopened, 0, (7, 5)).unwrap().has_changes());
            let package = std::sync::Arc::make_mut(reopened.package.as_mut().unwrap());
            let mut definition = package.get(cache_path).unwrap();
            definition
                .child_mut("cacheSource")
                .unwrap()
                .child_mut("worksheetSource")
                .unwrap()
                .set("ref", "A1:C3");
            package.put(cache_path, &definition);
            let mut ratios = reopened.clone();
            let Content::Sheets(sheets) = &mut ratios.content else {
                panic!()
            };
            sheets[0].ensure_cell(8, 5).style.number_format = "0.000%".into();
            prepare_display_change(&ratios, 0, (7, 5), 0, DisplayMode::GrandPercent)
                .unwrap()
                .apply(&mut ratios);
            let saved_ratios = crate::formats::xlsx::write(&ratios).unwrap();
            let table = saved_ratios.get(pivot_path).unwrap();
            assert_eq!(table.child("location").unwrap().attr("ref"), Some("D3:G7"));
            let mut ratios = crate::formats::xlsx::read(saved_ratios).unwrap();
            ratios.recalculate();
            let Content::Sheets(sheets) = &ratios.content else {
                panic!()
            };
            let total = sheets[0].cell(7, 7).unwrap();
            assert_eq!(total.number(), Some(1.));
            assert_eq!(total.style.number_format, "0.00%");
            let east = sheets[0].cell(7, 5).unwrap();
            assert!((east.number().unwrap() - 13. / 21.).abs() < 1e-12);
            assert_eq!(east.style.number_format, "0.000%");
            assert!(
                sheets[0]
                    .cell(8, 7)
                    .is_none_or(|cell| cell.input.is_empty())
            );
            prepare_refresh(&reopened, 0, (7, 5))
                .unwrap()
                .apply(&mut reopened);
            let contracted = crate::formats::xlsx::write(&reopened).unwrap();
            let table = contracted.get(pivot_path).unwrap();
            assert_eq!(table.child("location").unwrap().attr("ref"), Some("D3:G7"));
            assert_eq!(table.child("rowItems").unwrap().attr("count"), Some("3"));
            assert_eq!(
                table.child("colItems").unwrap().bytes(),
                matrix_table.child("colItems").unwrap().bytes()
            );
            let mut contracted = crate::formats::xlsx::read(contracted).unwrap();
            contracted.recalculate();
            let Content::Sheets(sheets) = &contracted.content else {
                panic!()
            };
            assert_eq!(sheets[0].cell(4, 5).unwrap().value, "東");
            assert_eq!(sheets[0].cell(7, 4).unwrap().value, "総計");
            assert_eq!(sheets[0].cell(7, 7).unwrap().number(), Some(21.));
            assert!(
                sheets[0]
                    .cell(8, 7)
                    .is_none_or(|cell| cell.input.is_empty())
            );
            assert_eq!(compare_local_records(&contracted).unwrap().matching, 1);
            assert!(
                !prepare_refresh(&contracted, 0, (7, 7))
                    .unwrap()
                    .has_changes()
            );
            let package = std::sync::Arc::make_mut(contracted.package.as_mut().unwrap());
            let mut definition = package.get(cache_path).unwrap();
            definition
                .child_mut("cacheSource")
                .unwrap()
                .child_mut("worksheetSource")
                .unwrap()
                .set("ref", "A1:C2");
            package.put(cache_path, &definition);
            let mut ratios = contracted.clone();
            let Content::Sheets(sheets) = &mut ratios.content else {
                panic!()
            };
            sheets[0].ensure_cell(7, 7).style.number_format = "0.000%".into();
            prepare_display_change(&ratios, 0, (5, 5), 0, DisplayMode::GrandPercent)
                .unwrap()
                .apply(&mut ratios);
            let saved_ratios = crate::formats::xlsx::write(&ratios).unwrap();
            let table = saved_ratios.get(pivot_path).unwrap();
            assert_eq!(table.child("location").unwrap().attr("ref"), Some("D3:F6"));
            let mut ratios = crate::formats::xlsx::read(saved_ratios).unwrap();
            ratios.recalculate();
            let Content::Sheets(sheets) = &ratios.content else {
                panic!()
            };
            for (column, format) in [(5, "0.00%"), (6, "0.000%")] {
                let cell = sheets[0].cell(6, column).unwrap();
                assert_eq!(cell.number(), Some(1.));
                assert_eq!(cell.style.number_format, format);
            }
            assert!(
                sheets[0]
                    .cell(7, 7)
                    .is_none_or(|cell| cell.input.is_empty())
            );
            prepare_refresh(&contracted, 0, (5, 5))
                .unwrap()
                .apply(&mut contracted);
            let compact = crate::formats::xlsx::write(&contracted).unwrap();
            let table = compact.get(pivot_path).unwrap();
            assert_eq!(table.child("location").unwrap().attr("ref"), Some("D3:F6"));
            assert_eq!(table.child("colItems").unwrap().attr("count"), Some("2"));
            let mut compact = crate::formats::xlsx::read(compact).unwrap();
            compact.recalculate();
            let Content::Sheets(sheets) = &compact.content else {
                panic!()
            };
            assert_eq!(sheets[0].cell(4, 5).unwrap().value, "東");
            assert_eq!(sheets[0].cell(4, 6).unwrap().value, "総計");
            assert_eq!(sheets[0].cell(5, 6).unwrap().number(), Some(13.));
            assert_eq!(sheets[0].cell(6, 6).unwrap().number(), Some(13.));
            assert!(
                sheets[0]
                    .cell(5, 7)
                    .is_none_or(|cell| cell.input.is_empty())
            );
            assert!(
                sheets[0]
                    .cell(7, 6)
                    .is_none_or(|cell| cell.input.is_empty())
            );
            assert_eq!(compare_local_records(&compact).unwrap().matching, 1);
            assert!(!prepare_refresh(&compact, 0, (5, 5)).unwrap().has_changes());
        }

        for (subtotal_first, kind, before, after) in [
            (false, "default", "20", 21.),
            (true, "default", "20", 21.),
            (false, "avg", "10", 10.5),
            (true, "max", "12.5", 13.),
            (false, "countA", "2", 2.),
            (false, "count", "2", 2.),
            (false, "product", "93.75", 104.),
            (true, "var", "12.5", 8.),
            (false, "stdDevP", "2.5", 2.5),
        ] {
            let mut subtotal = hierarchy.clone();
            let package = std::sync::Arc::make_mut(subtotal.package.as_mut().unwrap());
            let mut subtotal_table = table.clone();
            subtotal_table
                .child_mut("location")
                .unwrap()
                .set("ref", "D3:F7");
            let mut items = subtotal_table.child("rowItems").unwrap().clone();
            let mut subtotal_item = Element::new("i").with("t", kind);
            subtotal_item.push(Element::new("x"));
            let mut with_subtotal = Element::new("rowItems").with("count", "4");
            let grand = items.children.pop().unwrap();
            if subtotal_first {
                with_subtotal.push(subtotal_item.clone());
            }
            with_subtotal.children.extend(items.children);
            if !subtotal_first {
                with_subtotal.push(subtotal_item);
            }
            with_subtotal.children.push(grand);
            subtotal_table.remove("rowItems");
            subtotal_table.push(with_subtotal);
            if kind == "default" {
                let mut styles = package.get("xl/styles.xml").unwrap();
                styles.remove("dxfs");
                styles.remove("tableStyles");
                let mut dxfs = styles.new_child("dxfs").with("count", "1");
                let mut dxf = dxfs.new_child("dxf");
                let mut fill = dxf.new_child("fill");
                let mut pattern = fill.new_child("patternFill").with("patternType", "solid");
                pattern.push(pattern.new_child("fgColor").with("rgb", "FFDAE7BA"));
                fill.push(pattern);
                dxf.push(fill);
                dxfs.push(dxf);
                styles.push(dxfs);
                let mut definitions = styles.new_child("tableStyles").with("count", "1");
                let mut definition = definitions
                    .new_child("tableStyle")
                    .with("name", "GroupTotals")
                    .with("pivot", "1")
                    .with("count", "1");
                definition.push(
                    definition
                        .new_child("tableStyleElement")
                        .with("type", "firstSubtotalRow")
                        .with("dxfId", "0"),
                );
                definitions.push(definition);
                styles.push(definitions);
                package.put("xl/styles.xml", &styles);
                subtotal_table.remove("pivotTableStyleInfo");
                subtotal_table.push(
                    subtotal_table
                        .new_child("pivotTableStyleInfo")
                        .with("name", "GroupTotals"),
                );
            }
            package.put(pivot_path, &subtotal_table);
            let Content::Sheets(sheets) = &mut subtotal.content else {
                panic!()
            };
            let (second, total) = if kind == "var" {
                sheets[0].ensure_cell(3, 2).input = "9".into();
                (9., 22.)
            } else {
                (8., 21.)
            };
            let old = if subtotal_first {
                [before, "12.5", "7.5", "20"]
            } else {
                ["12.5", "7.5", before, "20"]
            };
            let labels = if subtotal_first {
                ["小計", "東", "西", ""]
            } else {
                ["東", "西", "小計", ""]
            };
            for ((row, value), label) in (4..=7).zip(old).zip(labels) {
                sheets[0].ensure_cell(row, 6).input = value.into();
                sheets[0].ensure_cell(row, 5).input = label.into();
            }
            sheets[0].ensure_cell(6, 4).input.clear();
            sheets[0].ensure_cell(7, 4).input = "総計".into();
            subtotal.recalculate();
            if matches!(kind, "countA" | "count") {
                let mut counted = subtotal.clone();
                let package = std::sync::Arc::make_mut(counted.package.as_mut().unwrap());
                let mut cached = package.get(records).unwrap();
                *cached
                    .elements_mut()
                    .next()
                    .unwrap()
                    .elements_mut()
                    .nth(1)
                    .unwrap() = Element::new("e").with("v", "#N/A");
                package.put(records, &cached);
                let mut counted_table = subtotal_table.clone();
                let method = if kind == "countA" {
                    "count"
                } else {
                    "countNums"
                };
                counted_table
                    .child_mut("dataFields")
                    .unwrap()
                    .child_mut("dataField")
                    .unwrap()
                    .set("subtotal", method);
                package.put(pivot_path, &counted_table);
                let Content::Sheets(sheets) = &mut counted.content else {
                    panic!()
                };
                sheets[0].ensure_cell(2, 2).input = "=NA()".into();
                sheets[0].ensure_cell(3, 2).input.clear();
                let retained = u32::from(kind == "countA");
                for (row, old) in (4..=7).zip([retained, 1, retained + 1, retained + 1]) {
                    sheets[0].ensure_cell(row, 6).input = old.to_string();
                }
                counted.recalculate();
                let counted_plan = prepare_refresh(&counted, 0, (4, 4)).unwrap();
                assert_eq!(
                    counted_plan.output[&0],
                    [
                        (5, 6, 0.),
                        (6, 6, f64::from(retained)),
                        (7, 6, f64::from(retained))
                    ]
                );
            }
            for row in [if subtotal_first { 4 } else { 6 }, 7] {
                let detail = detail_sheet(&subtotal, 0, (row, 6)).unwrap();
                assert_eq!(detail.cell(2, 2).unwrap().input, "12.5");
                assert_eq!(detail.cell(3, 2).unwrap().input, "7.5");
            }
            let plan = prepare_refresh(&subtotal, 0, (4, 4)).unwrap();
            let expected = if subtotal_first {
                [after, 13., second, total]
            } else {
                [13., second, after, total]
            };
            assert_eq!(
                plan.output[&0],
                (4..=7)
                    .zip(expected.into_iter().zip(old))
                    .filter(|(_, (value, old))| *value != old.parse::<f64>().unwrap())
                    .map(|(row, (value, _))| (row, 6, value))
                    .collect::<Vec<_>>()
            );
            subtotal.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut subtotal.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            subtotal.recalculate();
            let saved = crate::formats::xlsx::write(&subtotal).unwrap();
            assert_eq!(saved.parts[pivot_path], subtotal_table.bytes());
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            if kind == "default" {
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                let expected = [218, 231, 186];
                for row in 4..=7 {
                    let marked =
                        sheets[0].display_cell(row, 6).unwrap().style.fill == Some(expected);
                    assert_eq!(marked, row == if subtotal_first { 4 } else { 6 });
                }
                let pages = crate::layout::print_pages_for(
                    &reopened,
                    &mut crate::layout::TextEngine::default(),
                    crate::layout::PrintScope::Sheet(0),
                )
                .unwrap();
                assert!(pages.iter().flat_map(|page| &page.draws).any(|draw| {
                    matches!(draw, crate::layout::Draw::Rect { color, .. } if *color == expected)
                }));
            }
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                prepare_refresh(&reopened, 0, (4, 4))
                    .unwrap()
                    .output
                    .is_empty()
            );
        }
        let hierarchy_plan = prepare_refresh(&hierarchy, 0, (4, 4)).unwrap();
        assert_eq!(
            hierarchy_plan.output[&0],
            [(4, 6, 13.), (5, 6, 8.), (6, 6, 21.)]
        );
        hierarchy.pivot_record_edits.extend(hierarchy_plan.parts);
        let Content::Sheets(sheets) = &mut hierarchy.content else {
            panic!()
        };
        for (row, col, value) in hierarchy_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        hierarchy.recalculate();
        let saved = crate::formats::xlsx::write(&hierarchy).unwrap();
        assert_eq!(saved.parts[pivot_path], table.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        let mut blanks = doc.clone();
        let package = std::sync::Arc::make_mut(blanks.package.as_mut().unwrap());
        let cache_path = "xl/pivotCache/cache1.xml";
        let mut cache = package.get(cache_path).unwrap();
        let shared = cache
            .child_mut("cacheFields")
            .unwrap()
            .child_mut("cacheField")
            .unwrap()
            .child_mut("sharedItems")
            .unwrap();
        shared.remove("s");
        shared.set("count", "2");
        shared.set("containsBlank", "1");
        shared.push(Element::new("s").with("v", "(空白)"));
        shared.push(Element::new("m"));
        package.put(cache_path, &cache);
        package.parts.insert(records.into(),
            b"<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><s v=\"\xE6\x9D\xB1\"/></r><r><x v=\"1\"/><n v=\"7.5\"/><m/></r></pivotCacheRecords>".to_vec());
        let pivot_path = "xl/pivotTables/pivotTable1.xml";
        let mut table = package.get(pivot_path).unwrap();
        table.child_mut("location").unwrap().set("ref", "D3:E6");
        let mut pivot_fields = Element::new("pivotFields").with("count", "3");
        let mut field = Element::new("pivotField").with("axis", "axisRow");
        let mut items = Element::new("items").with("count", "2");
        items.push(Element::new("item").with("x", "1"));
        items.push(Element::new("item").with("x", "0"));
        field.push(items);
        pivot_fields.push(field);
        pivot_fields.push(Element::new("pivotField").with("dataField", "1"));
        pivot_fields.push(Element::new("pivotField"));
        table.push(pivot_fields);
        let mut rows = Element::new("rowItems").with("count", "3");
        let mut blank = Element::new("i");
        blank.push(Element::new("x"));
        rows.push(blank);
        let mut text = Element::new("i");
        text.push(Element::new("x").with("v", "1"));
        rows.push(text);
        rows.push(Element::new("i").with("t", "grand"));
        table.push(rows);
        package.put(pivot_path, &table);
        let Content::Sheets(sheets) = &mut blanks.content else {
            panic!()
        };
        for (row, col, input) in [
            (2, 1, "(空白)"),
            (3, 1, ""),
            (4, 4, "(空白)"),
            (4, 5, "7.5"),
            (5, 4, "(空白)"),
            (5, 5, "12.5"),
            (6, 4, "総計"),
            (6, 5, "20"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        blanks.recalculate();
        use crate::date_format::DateSystem;
        for kind in ["dateBetween", "dateEqual", "M1", "Q1", "thisMonth"] {
            let mut dated_filter = blanks.clone();
            dated_filter.date_system = DateSystem::Excel1904;
            let package = std::sync::Arc::make_mut(dated_filter.package.as_mut().unwrap());
            let mut cache = package.get(cache_path).unwrap();
            let shared = cache
                .child_mut("cacheFields")
                .unwrap()
                .child_mut("cacheField")
                .unwrap()
                .child_mut("sharedItems")
                .unwrap();
            shared.remove("s");
            shared.remove("m");
            shared.remove_attribute("containsBlank");
            shared.set("containsDate", "1");
            let hidden_date = if kind.starts_with("date") {
                "1904-01-03T12:00:00"
            } else if kind == "thisMonth" {
                "1904-02-03T12:00:00"
            } else {
                "1905-04-01T12:00:00"
            };
            let visible_date = if kind == "Q1" {
                "1906-03-31T12:00:00"
            } else {
                "1904-01-02T12:00:00"
            };
            for timestamp in [hidden_date, visible_date] {
                shared.push(shared.new_child("d").with("v", timestamp));
            }
            package.put(cache_path, &cache);
            let mut table = package.get(pivot_path).unwrap();
            table.child_mut("location").unwrap().set("ref", "D3:E5");
            let rows = table.child_mut("rowItems").unwrap();
            rows.children.clear();
            rows.set("count", "2");
            let mut item = rows.new_child("i");
            item.push(item.new_child("x"));
            rows.push(item);
            rows.push(rows.new_child("i").with("t", "grand"));
            let condition = match kind {
                "dateBetween" => r#"<customFilters and="1"><customFilter operator="greaterThanOrEqual" val="1.25"/><customFilter operator="lessThanOrEqual" val="1904-01-03"/></customFilters>"#.into(),
                "dateEqual" => r#"<customFilters><customFilter val="1904-01-02"/></customFilters>"#.into(),
                "thisMonth" => r#"<dynamicFilter type="thisMonth" val="0" maxVal="32" valIso="1904-01-01T00:00:00" maxValIso="1904-02-02T00:00:00"/>"#.into(),
                _ => format!(r#"<dynamicFilter type="{kind}"/>"#),
            };
            let extension = if kind == "dateEqual" {
                r#"<extLst><ext uri="{0605FD5F-26C8-4aeb-8148-2DB25E43C511}"><x15:pivotFilter xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main" useWholeDay=" true "/></ext></extLst>"#
            } else {
                ""
            };
            let filter_xml = format!(
                r#"<filters count="1"><filter id="0" fld=" 00 " type="{kind}"><autoFilter ref="A1"><filterColumn colId="0">{condition}</filterColumn></autoFilter>{extension}</filter></filters>"#
            );
            let filters = super::super::xml::parse(filter_xml.as_bytes()).unwrap();
            table.push(filters);
            package.put(pivot_path, &table);
            let Content::Sheets(sheets) = &mut dated_filter.content else {
                panic!()
            };
            let visible_serial =
                crate::date_format::iso_cell_in(visible_date, DateSystem::Excel1904)
                    .unwrap()
                    .0
                    .to_string();
            for (row, col, value) in [
                (3, 1, visible_serial.as_str()),
                (4, 4, visible_serial.as_str()),
                (5, 4, "総計"),
                (5, 5, "7.5"),
            ] {
                sheets[0].ensure_cell(row, col).input = value.into();
            }
            sheets[0].ensure_cell(2, 1).input =
                crate::date_format::iso_cell_in(hidden_date, DateSystem::Excel1904)
                    .unwrap()
                    .0
                    .to_string();
            dated_filter.recalculate();
            let today = chrono::NaiveDate::from_ymd_opt(1904, 1, 31).unwrap();
            if kind == "thisMonth" {
                let next_month = today.succ_opt().unwrap();
                let mut shifted = dated_filter.clone();
                refresh::prepare_refresh_at(&shifted, 0, (4, 4), next_month)
                    .unwrap()
                    .apply(&mut shifted);
                let saved = crate::formats::xlsx::write(&shifted).unwrap();
                let mut reopened = crate::formats::xlsx::read(saved).unwrap();
                reopened.recalculate();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                assert_eq!(
                    sheets[0].cell(4, 4).unwrap().number(),
                    Some(
                        crate::date_format::iso_cell_in(hidden_date, DateSystem::Excel1904)
                            .unwrap()
                            .0,
                    )
                );
                let total = sheets[0].cell(2, 2).unwrap().number();
                assert_eq!(sheets[0].cell(4, 5).unwrap().number(), total);
                assert_eq!(sheets[0].cell(5, 5).unwrap().number(), total);
                assert!(
                    !refresh::prepare_refresh_at(&reopened, 0, (4, 4), next_month)
                        .unwrap()
                        .has_changes()
                );
            }
            let plan = refresh::prepare_refresh_at(&dated_filter, 0, (4, 4), today).unwrap();
            assert_eq!(plan.output[&0], [(4, 5, 8.), (5, 5, 8.)]);
            plan.apply(&mut dated_filter);
            let saved = crate::formats::xlsx::write(&dated_filter).unwrap();
            if kind == "thisMonth" {
                let table = saved.get(pivot_path).unwrap();
                let dynamic = table
                    .child("filters")
                    .unwrap()
                    .child("filter")
                    .unwrap()
                    .child("autoFilter")
                    .unwrap()
                    .child("filterColumn")
                    .unwrap()
                    .child("dynamicFilter")
                    .unwrap();
                assert_eq!(dynamic.attr("maxVal"), Some("31"));
                assert_eq!(dynamic.attr("maxValIso"), Some("1904-02-01T00:00:00"));
            } else {
                assert_eq!(saved.parts[pivot_path], table.bytes());
            }
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                !refresh::prepare_refresh_at(&reopened, 0, (4, 4), today)
                    .unwrap()
                    .has_changes()
            );
        }
        for (system, timestamp, serial, expected_format) in [
            (DateSystem::Excel1900, "1900-03-01", 61., "yyyy-mm-dd"),
            (
                DateSystem::Excel1900,
                "1900-03-01T12:00:00",
                61.5,
                "yyyy-mm-dd hh:mm:ss",
            ),
            (
                DateSystem::Excel1904,
                "1904-01-02T12:00:00.125",
                1.5 + 0.125 / 86400.,
                "yyyy-mm-dd hh:mm:ss.000",
            ),
        ] {
            let mut dates = blanks.clone();
            dates.date_system = system;
            let package = std::sync::Arc::make_mut(dates.package.as_mut().unwrap());
            let mut cache = package.get(cache_path).unwrap();
            let shared = cache
                .child_mut("cacheFields")
                .unwrap()
                .child_mut("cacheField")
                .unwrap()
                .child_mut("sharedItems")
                .unwrap();
            shared.remove("m");
            shared.remove_attribute("containsBlank");
            shared.set("containsDate", "1");
            shared.push(Element::new("d").with("v", timestamp));
            package.put(cache_path, &cache);
            let Content::Sheets(sheets) = &mut dates.content else {
                panic!()
            };
            sheets[0].ensure_cell(3, 1).input = serial.to_string();
            sheets[0].ensure_cell(4, 4).input = serial.to_string();
            dates.recalculate();
            let date_plan = prepare_refresh(&dates, 0, (4, 4)).unwrap();
            assert_eq!(date_plan.output[&0], [(4, 5, 8.), (5, 5, 13.), (6, 5, 21.)]);
            dates.pivot_record_edits.extend(date_plan.parts);
            let Content::Sheets(sheets) = &mut dates.content else {
                panic!()
            };
            for (row, col, value) in date_plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            dates.recalculate();
            let mut reopened =
                crate::formats::xlsx::read(crate::formats::xlsx::write(&dates).unwrap()).unwrap();
            reopened.recalculate();
            assert_eq!(reopened.date_system, system);
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            let detail = detail_sheet(&reopened, 0, (4, 5)).unwrap();
            assert_eq!(detail.date_system, system);
            let value = detail.cell(2, 1).unwrap();
            assert_eq!(value.input, serial.to_string());
            assert_eq!(value.style.number_format, expected_format);
            assert!(detail.cell(3, 1).is_none());
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            sheets[0].ensure_cell(4, 4).input = (serial + 1.).to_string();
            reopened.recalculate();
            assert!(detail_sheet(&reopened, 0, (4, 5)).is_err());
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            sheets[0].ensure_cell(4, 4).input = serial.to_string();
            reopened.recalculate();
            assert!(
                prepare_refresh(&reopened, 0, (4, 4))
                    .unwrap()
                    .output
                    .is_empty()
            );
        }

        let mut date_measure = blanks.clone();
        let package = std::sync::Arc::make_mut(date_measure.package.as_mut().unwrap());
        let mut cached = package.get(records).unwrap();
        let first_record = cached.elements_mut().next().unwrap();
        *first_record.elements_mut().nth(1).unwrap() =
            Element::new("d").with("v", "1900-03-01T12:00:00");
        package.put(records, &cached);
        let Content::Sheets(sheets) = &mut date_measure.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "61.5".into();
        sheets[0].ensure_cell(5, 5).input = "61.5".into();
        sheets[0].ensure_cell(6, 5).input = "69".into();
        date_measure.recalculate();
        let date_measure_plan = prepare_refresh(&date_measure, 0, (4, 4)).unwrap();
        assert_eq!(date_measure_plan.output[&0], [(4, 5, 8.), (6, 5, 69.5)]);
        let updated =
            super::super::xml::parse(date_measure_plan.parts[records].as_bytes()).unwrap();
        let value = updated
            .elements()
            .next()
            .unwrap()
            .elements()
            .nth(1)
            .unwrap();
        assert_eq!(value.local(), "d");
        assert_eq!(value.attr("v"), Some("1900-03-01T12:00:00"));
        date_measure_plan.apply(&mut date_measure);
        let baseline = crate::formats::xlsx::write(&date_measure).unwrap();
        for (system, use_shared) in [
            (crate::date_format::DateSystem::Excel1900, false),
            (crate::date_format::DateSystem::Excel1904, true),
        ] {
            let mut dated = crate::formats::xlsx::read(baseline.clone()).unwrap();
            dated.date_system = system;
            let timestamp = "1904-01-02T12:00:00";
            let serial = crate::date_format::iso_cell_in(timestamp, system)
                .unwrap()
                .0;
            let package = std::sync::Arc::make_mut(dated.package.as_mut().unwrap());
            let mut cache_records = package.get(records).unwrap();
            let item = cache_records
                .elements_mut()
                .next()
                .unwrap()
                .elements_mut()
                .nth(1)
                .unwrap();
            if use_shared {
                let mut definition = package.get(cache_path).unwrap();
                let field = definition
                    .child_mut("cacheFields")
                    .unwrap()
                    .elements_mut()
                    .nth(1)
                    .unwrap();
                if field.child("sharedItems").is_none() {
                    field.push(field.new_child("sharedItems"));
                }
                let shared = field.child_mut("sharedItems").unwrap();
                let index = shared.elements().count();
                shared.push(shared.new_child("d").with("v", timestamp));
                shared.set("count", &(index + 1).to_string());
                shared.set("containsDate", "1");
                package.put(cache_path, &definition);
                *item = Element::new("x").with("v", &index.to_string());
            } else {
                item.set("v", timestamp);
            }
            package.put(records, &cache_records);
            let Content::Sheets(sheets) = &mut dated.content else {
                panic!()
            };
            let cell = sheets[0].ensure_cell(2, 2);
            cell.input = (serial + 1.).to_string();
            cell.style.number_format = "yyyy-mm-dd hh:mm:ss".into();
            sheets[0].ensure_cell(5, 5).input = serial.to_string();
            sheets[0].ensure_cell(6, 5).input = (serial + 8.).to_string();
            dated.recalculate();
            let plan = prepare_refresh(&dated, 0, (4, 4)).unwrap();
            assert!(plan.output[&0].contains(&(5, 5, serial + 1.)));
            assert!(plan.output[&0].contains(&(6, 5, serial + 9.)));
            plan.apply(&mut dated);
            let saved = crate::formats::xlsx::write(&dated).unwrap();
            let definition = saved.get(cache_path).unwrap();
            let field_count = definition
                .child("cacheFields")
                .unwrap()
                .elements()
                .filter(|field| field.local() == "cacheField")
                .count();
            let shared = shared_fields(&definition, field_count).unwrap();
            let updated = saved.get(records).unwrap();
            let item = updated
                .elements()
                .next()
                .unwrap()
                .elements()
                .nth(1)
                .unwrap();
            assert_eq!(item.local(), if use_shared { "x" } else { "d" });
            assert_eq!(
                resolve_item(item, &shared[1]).unwrap().attr("v"),
                Some("1904-01-03T12:00:00")
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(!prepare_refresh(&reopened, 0, (4, 4)).unwrap().has_changes());
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            let source = sheets[0].ensure_cell(2, 2);
            source.input = if use_shared {
                "42".into()
            } else {
                String::new()
            };
            source.style.number_format = "General".into();
            reopened.recalculate();
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .apply(&mut reopened);
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            let source = sheets[0].ensure_cell(2, 2);
            let next_date = if use_shared {
                "1904-01-04T12:00:00.125"
            } else {
                "1904-01-04T12:00:00"
            };
            let next_serial = crate::date_format::iso_cell_in(next_date, system)
                .unwrap()
                .0;
            source.input = next_serial.to_string();
            source.style.number_format = "yyyy-mm-dd hh:mm:ss.000".into();
            reopened.recalculate();
            let plan = prepare_refresh(&reopened, 0, (4, 4)).unwrap();
            assert!(plan.output[&0].contains(&(5, 5, next_serial)));
            assert!(plan.output[&0].contains(&(6, 5, next_serial + 8.)));
            plan.apply(&mut reopened);
            let saved = crate::formats::xlsx::write(&reopened).unwrap();
            let definition = saved.get(cache_path).unwrap();
            let shared = shared_fields(&definition, field_count).unwrap();
            let updated = saved.get(records).unwrap();
            let item = updated
                .elements()
                .next()
                .unwrap()
                .elements()
                .nth(1)
                .unwrap();
            let value = resolve_item(item, &shared[1]).unwrap();
            assert_eq!(value.local(), "d");
            assert_eq!(value.attr("v"), Some(next_date));
            let date_metadata = definition
                .child("cacheFields")
                .unwrap()
                .elements()
                .nth(1)
                .unwrap()
                .child("sharedItems")
                .unwrap();
            assert_eq!(
                date_metadata.attr("minDate"),
                Some(if use_shared { timestamp } else { next_date }),
            );
            assert_eq!(
                definition
                    .child("cacheFields")
                    .unwrap()
                    .elements()
                    .nth(1)
                    .unwrap()
                    .child("sharedItems")
                    .unwrap()
                    .attr("maxDate"),
                Some(next_date)
            );
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        }

        let mut error_measure = blanks.clone();
        let package = std::sync::Arc::make_mut(error_measure.package.as_mut().unwrap());
        let mut cached = package.get(records).unwrap();
        let first_record = cached.elements_mut().next().unwrap();
        *first_record.elements_mut().nth(1).unwrap() = Element::new("e").with("v", "#N/A");
        package.put(records, &cached);
        let mut count_table = package.get(pivot_path).unwrap();
        count_table
            .child_mut("dataFields")
            .unwrap()
            .child_mut("dataField")
            .unwrap()
            .set("subtotal", "count");
        package.put(pivot_path, &count_table);
        let Content::Sheets(sheets) = &mut error_measure.content else {
            panic!()
        };
        for (row, col, input) in [
            (2, 2, "=NA()"),
            (3, 2, ""),
            (4, 5, "1"),
            (5, 5, "1"),
            (6, 5, "2"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        error_measure.recalculate();
        let error_measure_plan = prepare_refresh(&error_measure, 0, (4, 4)).unwrap();
        assert_eq!(error_measure_plan.output[&0], [(4, 5, 0.), (6, 5, 1.)]);
        let updated =
            super::super::xml::parse(error_measure_plan.parts[records].as_bytes()).unwrap();
        let value = updated
            .elements()
            .next()
            .unwrap()
            .elements()
            .nth(1)
            .unwrap();
        assert_eq!(value.local(), "e");
        assert_eq!(value.attr("v"), Some("#N/A"));

        let mut counted_numbers = error_measure.clone();
        error_measure_plan.apply(&mut counted_numbers);
        let switch =
            prepare_aggregate_change(&counted_numbers, 0, (4, 5), 0, Aggregate::CountNumbers)
                .unwrap();
        assert_eq!(switch.output[&0], [(5, 5, 0.), (6, 5, 0.)]);
        switch.apply(&mut counted_numbers);
        let saved = crate::formats::xlsx::write(&counted_numbers).unwrap();
        let saved_records = saved.get(records).unwrap();
        let first = saved_records.elements().next().unwrap();
        assert_eq!(first.elements().nth(1).unwrap().local(), "e");
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert!(!prepare_refresh(&reopened, 0, (4, 5)).unwrap().has_changes());
        let restored = prepare_aggregate_change(&reopened, 0, (4, 5), 0, Aggregate::Count).unwrap();
        assert_eq!(restored.output[&0], [(5, 5, 1.), (6, 5, 1.)]);

        for (mut edited, input, expected, cache_type) in [
            (reopened, "6", 1., "n"),
            (error_measure.clone(), "", 0., "m"),
        ] {
            let Content::Sheets(sheets) = &mut edited.content else {
                panic!()
            };
            sheets[0].ensure_cell(2, 2).input = input.into();
            edited.recalculate();
            let plan = prepare_refresh(&edited, 0, (5, 5)).unwrap();
            assert!(plan.output[&0].contains(&(5, 5, expected)));
            plan.apply(&mut edited);
            let saved = crate::formats::xlsx::write(&edited).unwrap();
            let records = saved.get(records).unwrap();
            let first = records.elements().next().unwrap();
            assert_eq!(first.elements().nth(1).unwrap().local(), cache_type);
            let mut edited = crate::formats::xlsx::read(saved).unwrap();
            edited.recalculate();
            assert_eq!(compare_local_records(&edited).unwrap().matching, 1);
        }

        let mut shared_errors = error_measure.clone();
        let package = std::sync::Arc::make_mut(shared_errors.package.as_mut().unwrap());
        let mut cache = package.get(cache_path).unwrap();
        let field = cache
            .child_mut("cacheFields")
            .unwrap()
            .elements_mut()
            .nth(1)
            .unwrap();
        field.remove("sharedItems");
        let mut shared = Element::new("sharedItems").with("count", "1");
        shared.push(Element::new("e").with("v", "#N/A"));
        field.push(shared);
        package.put(cache_path, &cache);
        let mut cached = package.get(records).unwrap();
        for row in cached.elements_mut() {
            *row.elements_mut().nth(1).unwrap() = Element::new("x").with("v", "0");
        }
        package.put(records, &cached);
        let Content::Sheets(sheets) = &mut shared_errors.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input.clear();
        sheets[0].ensure_cell(3, 2).input = "=NA()".into();
        shared_errors.recalculate();
        let shared_plan = prepare_refresh(&shared_errors, 0, (5, 5)).unwrap();
        assert_eq!(shared_plan.output[&0], [(5, 5, 0.), (6, 5, 1.)]);
        shared_plan.apply(&mut shared_errors);
        let saved = crate::formats::xlsx::write(&shared_errors).unwrap();
        let saved_records = saved.get(records).unwrap();
        let references: Vec<_> = saved_records
            .elements()
            .map(|row| row.elements().nth(1).unwrap().attr("v").unwrap())
            .collect();
        assert_eq!(references, ["1", "0"]);
        let mut shared_errors = crate::formats::xlsx::read(saved).unwrap();
        shared_errors.recalculate();
        assert_eq!(compare_local_records(&shared_errors).unwrap().matching, 1);
        let Content::Sheets(sheets) = &mut shared_errors.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "=NA()".into();
        shared_errors.recalculate();
        let restored_error_plan = prepare_refresh(&shared_errors, 0, (5, 5)).unwrap();
        assert_eq!(restored_error_plan.output[&0], [(5, 5, 1.), (6, 5, 2.)]);
        restored_error_plan.apply(&mut shared_errors);
        let saved = crate::formats::xlsx::write(&shared_errors).unwrap();
        let saved_records = saved.get(records).unwrap();
        assert!(saved_records.elements().all(|row| {
            row.elements()
                .nth(1)
                .is_some_and(|item| item.local() == "x" && item.attr("v") == Some("0"))
        }));

        let package = std::sync::Arc::make_mut(error_measure.package.as_mut().unwrap());
        let mut cached = package.get(records).unwrap();
        {
            let mut rows = cached.elements_mut();
            *rows.next().unwrap().elements_mut().nth(2).unwrap() =
                Element::new("s").with("v", "#N/A");
            *rows.next().unwrap().elements_mut().nth(2).unwrap() =
                Element::new("e").with("v", "=1+1");
        }
        package.put(records, &cached);
        let detail = detail_sheet(&error_measure, 0, (6, 5)).unwrap();
        let mut detail_book = Document::new(Kind::Spreadsheet);
        detail_book.content = Content::Sheets(vec![detail]);
        detail_book.recalculate();
        let Content::Sheets(sheets) = &detail_book.content else {
            panic!()
        };
        for (row, col, expected_type, expected) in
            [(2, 2, 16, "#N/A"), (2, 3, 2, "#N/A"), (3, 3, 2, "=1+1")]
        {
            let cell = sheets[0].cell(row, col).unwrap();
            assert_eq!(cell.value_type, expected_type);
            assert_eq!(cell.value, expected);
        }

        let blank_plan = prepare_refresh(&blanks, 0, (4, 4)).unwrap();
        assert_eq!(
            blank_plan.output[&0],
            [(4, 5, 8.), (5, 5, 13.), (6, 5, 21.)]
        );
        blanks.pivot_record_edits.extend(blank_plan.parts);
        let Content::Sheets(sheets) = &mut blanks.content else {
            panic!()
        };
        for (row, col, value) in blank_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        blanks.recalculate();
        let saved = crate::formats::xlsx::write(&blanks).unwrap();
        assert_eq!(saved.parts[pivot_path], table.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        let mut typed = doc.clone();
        let package = std::sync::Arc::make_mut(typed.package.as_mut().unwrap());
        let cache_path = "xl/pivotCache/cache1.xml";
        let mut cache = package.get(cache_path).unwrap();
        cache.set("recordCount", "3");
        cache
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap()
            .set("ref", "A1:C4");
        package.put(cache_path, &cache);
        let pivot_path = "xl/pivotTables/pivotTable1.xml";
        let mut table = package.get(pivot_path).unwrap();
        table.child_mut("location").unwrap().set("ref", "D3:E7");
        package.put(pivot_path, &table);
        package.parts.insert(records.into(),
            "<pivotCacheRecords count=\"3\"><r><n v=\"1\"/><n v=\"12.5\"/><s v=\"東\"/></r><r><s v=\"1\"/><n v=\"7.5\"/><m/></r><r><b v=\"1\"/><n v=\"4\"/><m/></r></pivotCacheRecords>".as_bytes().to_vec());
        let Content::Sheets(sheets) = &mut typed.content else {
            panic!()
        };
        for (row, col, input) in [
            (2, 1, "1"),
            (3, 1, "'1"),
            (4, 1, "TRUE"),
            (4, 2, "5"),
            (4, 4, "'1"),
            (4, 5, "7.5"),
            (5, 4, "TRUE"),
            (5, 5, "4"),
            (6, 4, "1"),
            (6, 5, "12.5"),
            (7, 4, "総計"),
            (7, 5, "24"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        typed.recalculate();
        let mut percentages = typed.clone();
        let package = std::sync::Arc::make_mut(percentages.package.as_mut().unwrap());
        let mut percentage_table = table.clone();
        percentage_table
            .child_mut("location")
            .unwrap()
            .set("ref", "D3:G7");
        let mut columns = Element::new("colFields").with("count", "1");
        columns.push(Element::new("field").with("x", "-2"));
        percentage_table.push(columns);
        let fields = percentage_table.child_mut("dataFields").unwrap();
        fields.set("count", "3");
        fields.child_mut("dataField").unwrap().set("name", "合計");
        for (name, mode) in [("総計比", "percentOfTotal"), ("列比", "percentOfCol")] {
            fields.push(
                Element::new("dataField")
                    .with("name", name)
                    .with("fld", "1")
                    .with("showDataAs", mode),
            );
        }
        package.put(pivot_path, &percentage_table);
        let Content::Sheets(sheets) = &mut percentages.content else {
            panic!()
        };
        for (col, name) in [(5, "合計"), (6, "列比"), (7, "総計比")] {
            sheets[0].ensure_cell(3, col).input = name.into();
        }
        for (row, old) in [(4, 7.5), (5, 4.), (6, 12.5), (7, 24.)] {
            for col in [6, 7] {
                sheets[0].ensure_cell(row, col).input = (old / 24_f64).to_string();
            }
        }
        percentages.recalculate();
        let mut zero_total = percentages.clone();
        let Content::Sheets(sheets) = &mut zero_total.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 2).input = "-21".into();
        zero_total.recalculate();
        prepare_refresh(&zero_total, 0, (4, 4))
            .unwrap()
            .apply(&mut zero_total);
        let Content::Sheets(sheets) = &zero_total.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(7, 5).unwrap().number(), Some(0.));
        for column in [6, 7] {
            assert_eq!(sheets[0].cell(7, column).unwrap().value, "#DIV/0!");
        }
        let percent_plan = prepare_refresh(&percentages, 0, (4, 4)).unwrap();
        let expected = [(4, 8.), (5, 5.), (6, 13.)]
            .into_iter()
            .flat_map(|(row, value)| {
                [
                    (row, 5, value),
                    (row, 6, value / 26.),
                    (row, 7, value / 26.),
                ]
            })
            .chain([(7, 5, 26.)])
            .collect::<Vec<_>>();
        assert_eq!(percent_plan.output[&0], expected);
        percentages.pivot_record_edits.extend(percent_plan.parts);
        let Content::Sheets(sheets) = &mut percentages.content else {
            panic!()
        };
        for (row, col, value) in percent_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        percentages.recalculate();
        let saved = crate::formats::xlsx::write(&percentages).unwrap();
        assert_eq!(saved.parts[pivot_path], percentage_table.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .parts
                .is_empty()
        );

        let typed_plan = prepare_refresh(&typed, 0, (4, 4)).unwrap();
        assert_eq!(
            typed_plan.output[&0],
            [(4, 5, 8.), (5, 5, 5.), (6, 5, 13.), (7, 5, 26.)]
        );
        typed.pivot_record_edits.extend(typed_plan.parts);
        let Content::Sheets(sheets) = &mut typed.content else {
            panic!()
        };
        for (row, col, value) in typed_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        typed.recalculate();
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&typed).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        let mut hidden_rows = doc.clone();
        let package = std::sync::Arc::make_mut(hidden_rows.package.as_mut().unwrap());
        let cache_part = "xl/pivotCache/cache1.xml";
        let mut cache = package.get(cache_part).unwrap();
        let shared = cache
            .child_mut("cacheFields")
            .unwrap()
            .child_mut("cacheField")
            .unwrap()
            .child_mut("sharedItems")
            .unwrap();
        shared.set("count", "2");
        shared.push(Element::new("s").with("v", "非表示*の分類"));
        package.put(cache_part, &cache);
        package.parts.insert(records.into(),
            "<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><s v=\"東\"/></r><r><x v=\"1\"/><n v=\"7.5\"/><m/></r></pivotCacheRecords>".as_bytes().to_vec());
        let pivot_path = "xl/pivotTables/pivotTable1.xml";
        let mut pivot = package.get(pivot_path).unwrap();
        let mut pivot_fields = Element::new("pivotFields").with("count", "3");
        let mut row_field = Element::new("pivotField").with("axis", "axisRow");
        let mut items = Element::new("items").with("count", "3");
        items.push(Element::new("item").with("x", "1").with("h", " true "));
        items.push(Element::new("item").with("x", "0"));
        items.push(Element::new("item").with("t", "default"));
        row_field.push(items);
        pivot_fields.push(row_field);
        pivot_fields.push(Element::new("pivotField").with("dataField", "1"));
        pivot_fields.push(Element::new("pivotField"));
        pivot.push(pivot_fields);
        package.put(pivot_path, &pivot);
        let Content::Sheets(sheets) = &mut hidden_rows.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 1).input = "非表示*の分類".into();
        for row in [4, 5] {
            sheets[0].ensure_cell(row, 5).input = "12.5".into();
        }
        hidden_rows.recalculate();
        let mut with_hidden_totals = hidden_rows.clone();
        let package = std::sync::Arc::make_mut(with_hidden_totals.package.as_mut().unwrap());
        let mut table_with_hidden_totals = package.get(pivot_path).unwrap();
        table_with_hidden_totals.set("subtotalHiddenItems", " true ");
        package.put(pivot_path, &table_with_hidden_totals);
        assert!(prepare_refresh(&with_hidden_totals, 0, (4, 4)).is_err());
        for (kind, operator, label, pattern) in [
            ("captionEqual", "equal", "日本語", "日本語"),
            (
                "captionNotEqual",
                "notEqual",
                "非表示~*の分類",
                "非表示~*の分類",
            ),
            ("captionEqual", "equal", "日?*語", "日?*語"),
            ("captionBeginsWith", "equal", "日本", "日本*"),
            ("captionNotBeginsWith", "notEqual", "非表示~*", "非表示~**"),
            ("captionEndsWith", "equal", "本語", "*本語"),
            ("captionNotEndsWith", "notEqual", "分類", "*分類"),
            ("captionContains", "equal", "本", "*本*"),
            ("captionLessThan", "lessThan", "非表示", "非表示"),
            (
                "captionLessThanOrEqual",
                "lessThanOrEqual",
                "日本語",
                "日本語",
            ),
            ("captionBetween", "greaterThanOrEqual", "日本語", "日本語"),
            ("captionNotBetween", "lessThan", "非表示", "非表示"),
            ("captionNotContains", "notEqual", "~*", "*~**"),
            ("captionNotContains", "notEqual", "*", "*~**"),
        ] {
            let mut captions = hidden_rows.clone();
            let package = std::sync::Arc::make_mut(captions.package.as_mut().unwrap());
            let mut table = pivot.clone();
            table
                .child_mut("pivotFields")
                .unwrap()
                .child_mut("pivotField")
                .unwrap()
                .child_mut("items")
                .unwrap()
                .child_mut("item")
                .unwrap()
                .remove_attribute("h");
            let mut filters = Element::new("filters").with("count", "1");
            let mut filter = Element::new("filter")
                .with("id", "0")
                .with("fld", "0")
                .with("type", kind)
                .with("stringValue1", label);
            let mut auto = Element::new("autoFilter").with("ref", "A1");
            let mut column = Element::new("filterColumn").with("colId", "0");
            let mut custom = Element::new("customFilters");
            custom.push(
                Element::new("customFilter")
                    .with("operator", operator)
                    .with("val", pattern),
            );
            if matches!(kind, "captionBetween" | "captionNotBetween") {
                let (upper_operator, upper) = if kind == "captionBetween" {
                    custom.set("and", "1");
                    ("lessThanOrEqual", "東京")
                } else {
                    ("greaterThan", "非表示🦀")
                };
                filter.set("stringValue2", upper);
                custom.push(
                    Element::new("customFilter")
                        .with("operator", upper_operator)
                        .with("val", upper),
                );
            }
            column.push(custom);
            auto.push(column);
            filter.push(auto);
            filters.push(filter);
            table.push(filters);
            package.put(pivot_path, &table);
            let plan = prepare_refresh(&captions, 0, (4, 4)).unwrap();
            assert_eq!(plan.output[&0], [(4, 5, 13.), (5, 5, 13.)]);
            captions.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut captions.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            captions.recalculate();
            let saved = crate::formats::xlsx::write(&captions).unwrap();
            assert_eq!(saved.parts[pivot_path], table.bytes());
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                prepare_refresh(&reopened, 0, (4, 4))
                    .unwrap()
                    .output
                    .is_empty()
            );
        }
        let mut values = hidden_rows.clone();
        let package = std::sync::Arc::make_mut(values.package.as_mut().unwrap());
        let mut table = pivot.clone();
        table
            .child_mut("pivotFields")
            .unwrap()
            .child_mut("pivotField")
            .unwrap()
            .child_mut("items")
            .unwrap()
            .child_mut("item")
            .unwrap()
            .remove_attribute("h");
        let mut filters = Element::new("filters").with("count", "1");
        let mut filter = Element::new("filter")
            .with("id", "0")
            .with("fld", "0")
            .with("type", "valueGreaterThan")
            .with("iMeasureFld", "0");
        let mut auto = Element::new("autoFilter").with("ref", "A1");
        let mut column = Element::new("filterColumn").with("colId", "0");
        let mut custom = Element::new("customFilters");
        custom.push(
            Element::new("customFilter")
                .with("operator", "greaterThan")
                .with("val", "10"),
        );
        column.push(custom);
        auto.push(column);
        filter.push(auto);
        filters.push(filter);
        table.push(filters);
        package.put(pivot_path, &table);
        for (kind, rank_limit, top) in [
            ("valueBetween", None, true),
            ("valueNotBetween", None, true),
            ("count", Some("1"), true),
            ("percent", Some("50"), true),
            ("percent", Some("30"), false),
            ("sum", Some("10"), true),
            ("sum", Some("7"), false),
        ] {
            let mut alternative = values.clone();
            let package = std::sync::Arc::make_mut(alternative.package.as_mut().unwrap());
            let mut alternative_table = table.clone();
            let filter = alternative_table
                .child_mut("filters")
                .unwrap()
                .child_mut("filter")
                .unwrap();
            filter.set("type", kind);
            filter.set("fld", " 00 ");
            let column = filter
                .child_mut("autoFilter")
                .unwrap()
                .child_mut("filterColumn")
                .unwrap();
            column.remove("customFilters");
            column.set("colId", " 00 ");
            let (previous, next) = if top { ("12.5", 13.) } else { ("7.5", 8.) };
            if let Some(limit) = rank_limit {
                column.push(
                    Element::new("top10")
                        .with("val", limit)
                        .with("top", if top { " true " } else { " false " })
                        .with("percent", if kind == "percent" { " 1 " } else { " 0 " })
                        .with("filterVal", previous),
                );
            } else {
                let inside = kind == "valueBetween";
                let mut custom = Element::new("customFilters")
                    .with("and", if inside { " true " } else { " false " });
                let bounds = if inside {
                    [("greaterThanOrEqual", "12.5"), ("lessThanOrEqual", "13")]
                } else {
                    [("lessThan", "7.5"), ("greaterThan", "10")]
                };
                for (operator, bound) in bounds {
                    custom.push(
                        Element::new("customFilter")
                            .with("operator", operator)
                            .with("val", bound),
                    );
                }
                column.push(custom);
            }
            let mut items = Element::new("rowItems").with("count", "2");
            let mut visible = Element::new("i");
            visible.push(Element::new("x").with("v", if top { "1" } else { "0" }));
            items.push(visible);
            items.push(Element::new("i").with("t", "grand"));
            alternative_table.push(items);
            package.put(pivot_path, &alternative_table);
            if !top {
                let Content::Sheets(sheets) = &mut alternative.content else {
                    panic!()
                };
                sheets[0].ensure_cell(4, 4).input = "非表示*の分類".into();
                for row in [4, 5] {
                    sheets[0].ensure_cell(row, 5).input = previous.into();
                }
                alternative.recalculate();
            }
            let alternative_plan = prepare_refresh(&alternative, 0, (4, 4)).unwrap();
            assert_eq!(alternative_plan.output[&0], [(4, 5, next), (5, 5, next)]);
            for row in [4, 5] {
                let detail = detail_sheet(&alternative, 0, (row, 5)).unwrap();
                assert_eq!(detail.cell(2, 2).unwrap().input, previous);
                assert!(detail.cell(3, 2).is_none());
            }
            if rank_limit.is_some() {
                let mut tied = alternative.clone();
                let Content::Sheets(sheets) = &mut tied.content else {
                    panic!()
                };
                sheets[0].ensure_cell(if top { 3 } else { 2 }, 2).input = next.to_string();
                tied.recalculate();
                let tied_plan = prepare_refresh(&tied, 0, (4, 4)).unwrap();
                tied_plan.apply(&mut tied);
                tied.recalculate();
                let Content::Sheets(sheets) = &tied.content else {
                    panic!()
                };
                assert_eq!(sheets[0].cell(6, 5).unwrap().number(), Some(2. * next));
                alternative
                    .pivot_record_edits
                    .extend(alternative_plan.parts);
                let Content::Sheets(sheets) = &mut alternative.content else {
                    panic!()
                };
                for (row, col, value) in alternative_plan.output.into_values().flatten() {
                    sheets[0].ensure_cell(row, col).input = value.to_string();
                }
                alternative.recalculate();
                let saved = crate::formats::xlsx::write(&alternative).unwrap();
                let saved_table = saved.get(pivot_path).unwrap();
                let rank = saved_table
                    .child("filters")
                    .unwrap()
                    .child("filter")
                    .unwrap()
                    .child("autoFilter")
                    .unwrap()
                    .child("filterColumn")
                    .unwrap()
                    .child("top10")
                    .unwrap();
                assert_eq!(rank.attr("filterVal"), Some(next.to_string().as_str()));
                let mut reopened = crate::formats::xlsx::read(saved).unwrap();
                reopened.recalculate();
                assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
                assert!(
                    prepare_refresh(&reopened, 0, (4, 4))
                        .unwrap()
                        .parts
                        .is_empty()
                );
            }
        }
        let mut crosses = values.clone();
        let Content::Sheets(sheets) = &mut crosses.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 2).input = "11".into();
        crosses.recalculate();
        assert!(prepare_refresh(&crosses, 0, (4, 4)).is_err());
        let package = std::sync::Arc::make_mut(crosses.package.as_mut().unwrap());
        let mut crossing_table = table.clone();
        let mut items = Element::new("rowItems").with("count", "2");
        let mut visible = Element::new("i");
        visible.push(Element::new("x").with("v", "1"));
        items.push(visible);
        items.push(Element::new("i").with("t", "grand"));
        crossing_table.push(items);
        package.put(pivot_path, &crossing_table);
        let mut expanded = crosses.clone();
        prepare_refresh(&expanded, 0, (4, 4))
            .unwrap()
            .apply(&mut expanded);
        expanded.recalculate();
        let saved = crate::formats::xlsx::write(&expanded).unwrap();
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(13.));
        assert_eq!(sheets[0].cell(5, 4).unwrap().display, "非表示*の分類");
        assert_eq!(sheets[0].cell(5, 5).unwrap().number(), Some(11.));
        assert_eq!(sheets[0].cell(6, 5).unwrap().number(), Some(24.));
        assert!(prepare_refresh(&reopened, 0, (4, 4)).unwrap().parts.is_empty());
        let mut swapped = crosses.clone();
        let Content::Sheets(sheets) = &mut swapped.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "9".into();
        swapped.recalculate();
        prepare_refresh(&swapped, 0, (4, 4)).unwrap().apply(&mut swapped);
        swapped.recalculate();
        let saved = crate::formats::xlsx::write(&swapped).unwrap();
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 4).unwrap().display, "非表示*の分類");
        assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(11.));
        assert_eq!(sheets[0].cell(5, 5).unwrap().number(), Some(11.));
        assert!(prepare_refresh(&reopened, 0, (4, 4)).unwrap().parts.is_empty());
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 2).input = "8".into();
        reopened.recalculate();
        prepare_refresh(&reopened, 0, (4, 4))
            .unwrap()
            .apply(&mut reopened);
        reopened.recalculate();
        let mut empty =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&reopened).unwrap()).unwrap();
        empty.recalculate();
        let Content::Sheets(sheets) = &mut empty.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 4).unwrap().display, "総計");
        assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(0.));
        assert!(sheets[0].cell(5, 5).is_none_or(|cell| cell.input.is_empty()));
        assert!(prepare_refresh(&empty, 0, (4, 4)).unwrap().parts.is_empty());
        let Content::Sheets(sheets) = &mut empty.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "14".into();
        empty.recalculate();
        prepare_refresh(&empty, 0, (4, 4)).unwrap().apply(&mut empty);
        empty.recalculate();
        let mut restored =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&empty).unwrap()).unwrap();
        restored.recalculate();
        let Content::Sheets(sheets) = &restored.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 4).unwrap().display, "日本語");
        assert_eq!(sheets[0].cell(4, 5).unwrap().number(), Some(14.));
        assert_eq!(sheets[0].cell(5, 5).unwrap().number(), Some(14.));
        assert!(prepare_refresh(&restored, 0, (4, 4)).unwrap().parts.is_empty());
        for (use_rank, manual) in [(false, false), (true, false), (true, true)] {
            let mut combined = crosses.clone();
            let package = std::sync::Arc::make_mut(combined.package.as_mut().unwrap());
            let mut combined_table = table.clone();
            combined_table.set("multipleFieldFilters", "1");
            let mut value = combined_table
                .child("filters")
                .unwrap()
                .child("filter")
                .unwrap()
                .clone();
            if use_rank {
                value.set("type", "count");
                let column = value
                    .child_mut("autoFilter")
                    .unwrap()
                    .child_mut("filterColumn")
                    .unwrap();
                column.remove("customFilters");
                column.push(
                    Element::new("top10")
                        .with("top", "0")
                        .with("val", "1")
                        .with("filterVal", "12.5"),
                );
            }
            let mut caption = Element::new("filter")
                .with("id", "1")
                .with("fld", "0")
                .with("type", "captionEqual")
                .with("stringValue1", "日本語");
            let mut auto = Element::new("autoFilter").with("ref", "A1");
            let mut column = Element::new("filterColumn").with("colId", "0");
            let mut custom = Element::new("customFilters");
            custom.push(Element::new("customFilter").with("val", "日本語"));
            column.push(custom);
            auto.push(column);
            caption.push(auto);
            combined_table.remove("filters");
            let mut filters = Element::new("filters").with("count", if manual { "1" } else { "2" });
            if manual {
                combined_table
                    .child_mut("pivotFields")
                    .unwrap()
                    .child_mut("pivotField")
                    .unwrap()
                    .child_mut("items")
                    .unwrap()
                    .elements_mut()
                    .find(|item| item.attr("x") == Some("1"))
                    .unwrap()
                    .set("h", "1");
                filters.push(value);
            } else if use_rank {
                filters.push(caption);
                filters.push(value);
            } else {
                filters.push(value);
                filters.push(caption);
            }
            combined_table.push(filters);
            package.put(pivot_path, &combined_table);
            let plan = prepare_refresh(&combined, 0, (4, 4)).unwrap();
            assert_eq!(plan.output[&0], [(4, 5, 13.), (5, 5, 13.)]);
            combined.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut combined.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            combined.recalculate();
            let saved = crate::formats::xlsx::write(&combined).unwrap();
            if use_rank {
                let saved_table = saved.get(pivot_path).unwrap();
                let mut filters = saved_table.child("filters").unwrap().elements();
                if manual {
                    let hidden = saved_table
                        .child("pivotFields")
                        .unwrap()
                        .child("pivotField")
                        .unwrap()
                        .child("items")
                        .unwrap()
                        .elements()
                        .find(|item| item.attr("x") == Some("1"))
                        .unwrap();
                    assert_eq!(hidden.attr("h"), Some("1"));
                } else {
                    assert_eq!(filters.next().unwrap().attr("type"), Some("captionEqual"));
                }
                let rank = filters
                    .next()
                    .unwrap()
                    .child("autoFilter")
                    .unwrap()
                    .child("filterColumn")
                    .unwrap()
                    .child("top10")
                    .unwrap();
                assert_eq!(rank.attr("filterVal"), Some("13"));
            } else {
                assert_eq!(saved.parts[pivot_path], combined_table.bytes());
            }
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                prepare_refresh(&reopened, 0, (4, 4))
                    .unwrap()
                    .parts
                    .is_empty()
            );
        }
        let value_plan = prepare_refresh(&values, 0, (4, 4)).unwrap();
        assert_eq!(value_plan.output[&0], [(4, 5, 13.), (5, 5, 13.)]);
        values.pivot_record_edits.extend(value_plan.parts);
        let Content::Sheets(sheets) = &mut values.content else {
            panic!()
        };
        for (row, col, value) in value_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        values.recalculate();
        let saved = crate::formats::xlsx::write(&values).unwrap();
        assert_eq!(saved.parts[pivot_path], table.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        let hidden_plan = prepare_refresh(&hidden_rows, 0, (4, 4)).unwrap();
        assert_eq!(hidden_plan.output[&0], [(4, 5, 13.), (5, 5, 13.)]);
        hidden_rows.pivot_record_edits.extend(hidden_plan.parts);
        let Content::Sheets(sheets) = &mut hidden_rows.content else {
            panic!()
        };
        for (row, col, value) in hidden_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        hidden_rows.recalculate();
        let saved = crate::formats::xlsx::write(&hidden_rows).unwrap();
        assert_eq!(saved.parts[pivot_path], pivot.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        let mut filtered = doc.clone();
        let package = std::sync::Arc::make_mut(filtered.package.as_mut().unwrap());
        let cache_path = "xl/pivotCache/cache1.xml";
        let mut cache = package.get(cache_path).unwrap();
        let mut shared_items = Element::new("sharedItems").with("count", "2");
        shared_items.push(Element::new("m"));
        shared_items.push(Element::new("s").with("v", "東"));
        cache
            .child_mut("cacheFields")
            .unwrap()
            .elements_mut()
            .nth(2)
            .unwrap()
            .push(shared_items);
        package.put(cache_path, &cache);
        let pivot_path = "xl/pivotTables/pivotTable1.xml";
        let mut pivot = package.get(pivot_path).unwrap();
        let mut pivot_fields = Element::new("pivotFields").with("count", "3");
        pivot_fields.push(Element::new("pivotField").with("axis", "axisRow"));
        pivot_fields.push(Element::new("pivotField").with("dataField", "1"));
        let mut region = Element::new("pivotField").with("axis", "axisPage");
        let mut items = Element::new("items").with("count", "2");
        items.push(Element::new("item").with("x", "1"));
        items.push(Element::new("item").with("x", "0"));
        region.push(items);
        pivot_fields.push(region);
        pivot.push(pivot_fields);
        let mut pages = Element::new("pageFields").with("count", "1");
        pages.push(
            Element::new("pageField")
                .with("fld", "2")
                .with("item", "0")
                .with("hier", "-1"),
        );
        pivot.push(pages);
        package.put(pivot_path, &pivot);
        let Content::Sheets(sheets) = &mut filtered.content else {
            panic!()
        };
        for row in [4, 5] {
            sheets[0].ensure_cell(row, 5).input = "12.5".into();
        }
        filtered.recalculate();
        let mut multi_filter = filtered.clone();
        let package = std::sync::Arc::make_mut(multi_filter.package.as_mut().unwrap());
        let mut cache = package.get(cache_path).unwrap();
        cache.set("recordCount", "3");
        cache
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap()
            .set("ref", "A1:C4");
        let items = cache
            .child_mut("cacheFields")
            .unwrap()
            .elements_mut()
            .nth(2)
            .unwrap()
            .child_mut("sharedItems")
            .unwrap();
        items.set("count", "3");
        items.push(Element::new("s").with("v", "西"));
        package.put(cache_path, &cache);
        let mut pivot = package.get(pivot_path).unwrap();
        pivot
            .child_mut("pageFields")
            .unwrap()
            .child_mut("pageField")
            .unwrap()
            .remove_attribute("item");
        let region = pivot
            .child_mut("pivotFields")
            .unwrap()
            .elements_mut()
            .nth(2)
            .unwrap();
        region.set("multipleItemSelectionAllowed", "1");
        let items = region.child_mut("items").unwrap();
        items.set("count", "4");
        items.elements_mut().nth(1).unwrap().set("h", "1");
        items.push(items.new_child("item").with("t", "sum").with("h", "0"));
        items.push(Element::new("item").with("x", "2"));
        package.put(pivot_path, &pivot);
        package.parts.insert(records.into(),
            "<pivotCacheRecords count=\"3\"><r><x v=\"0\"/><n v=\"12.5\"/><x v=\"1\"/></r><r><x v=\"0\"/><n v=\"7.5\"/><x v=\"0\"/></r><r><x v=\"0\"/><n v=\"4\"/><s v=\"西\"/></r></pivotCacheRecords>".as_bytes().to_vec());
        let Content::Sheets(sheets) = &mut multi_filter.content else {
            panic!()
        };
        for (row, col, value) in [
            (4, 1, "日本語"),
            (4, 2, "5"),
            (4, 3, "西"),
            (4, 5, "16.5"),
            (5, 5, "16.5"),
        ] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        multi_filter.recalculate();
        let multi_filter_plan = prepare_refresh(&multi_filter, 0, (4, 4)).unwrap();
        assert_eq!(multi_filter_plan.output[&0], [(4, 5, 18.), (5, 5, 18.)]);
        multi_filter
            .pivot_record_edits
            .extend(multi_filter_plan.parts);
        let Content::Sheets(sheets) = &mut multi_filter.content else {
            panic!()
        };
        for (row, col, value) in multi_filter_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        multi_filter.recalculate();
        let saved = crate::formats::xlsx::write(&multi_filter).unwrap();
        assert_eq!(saved.parts[pivot_path], pivot.bytes());
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        let mut single = reopened.clone();
        prepare_page_filter_change(&single, 0, (4, 4), 2, Some(2))
            .unwrap()
            .apply(&mut single);
        let saved = crate::formats::xlsx::write(&single).unwrap();
        let table = saved.get(pivot_path).unwrap();
        assert_eq!(
            table
                .child("pageFields")
                .unwrap()
                .child("pageField")
                .unwrap()
                .attr("item"),
            Some("3")
        );
        let subtotal = table
            .child("pivotFields")
            .unwrap()
            .elements()
            .nth(2)
            .unwrap()
            .child("items")
            .unwrap()
            .elements()
            .nth(2)
            .unwrap();
        assert_eq!(
            (subtotal.attr("t"), subtotal.attr("h")),
            (Some("sum"), Some("0"))
        );
        let single = crate::formats::xlsx::read(saved).unwrap();
        let table = table_at(
            single.package.as_deref().unwrap(),
            sheet_part,
            &single.pivot_record_edits,
            (4, 4),
        )
        .unwrap();
        let settings = page_settings(&single, &table);
        let filter = settings.iter().find(|filter| filter.field == 2).unwrap();
        assert_eq!(
            filter.selected.as_ref().map(|option| option.label.as_str()),
            Some("西")
        );
        assert_eq!(filter.options.len(), 4);
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        // Move two records across the same report filter in opposite directions.
        assert_eq!(sheets[0].cell(3, 2).unwrap().number(), Some(8.));
        sheets[0].ensure_cell(2, 3).input.clear();
        sheets[0].ensure_cell(3, 3).input = "西".into();
        reopened.recalculate();
        let moved = prepare_refresh(&reopened, 0, (4, 4)).unwrap();
        assert_eq!(moved.output[&0], [(4, 5, 13.), (5, 5, 13.)]);
        reopened.pivot_record_edits.extend(moved.parts);
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        for (row, col, value) in moved.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        reopened.recalculate();
        let saved = crate::formats::xlsx::write(&reopened).unwrap();
        assert_eq!(saved.parts[pivot_path], pivot.bytes());
        let mut moved = crate::formats::xlsx::read(saved).unwrap();
        moved.recalculate();
        assert_eq!(compare_local_records(&moved).unwrap().matching, 1);
        assert!(
            prepare_refresh(&moved, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        for (include_flag, hide_flag, include_new) in [
            (" false ", " false ", false),
            (" true ", " true ", false),
            (" true ", " false ", true),
        ] {
            let mut changed = moved.clone();
            let package = std::sync::Arc::make_mut(changed.package.as_mut().unwrap());
            let mut table = package.get(pivot_path).unwrap();
            let field = table
                .child_mut("pivotFields")
                .unwrap()
                .elements_mut()
                .nth(2)
                .unwrap();
            field.set("includeNewItemsInFilter", include_flag);
            field.set("hideNewItems", hide_flag);
            package.put(pivot_path, &table);
            let Content::Sheets(sheets) = &mut changed.content else {
                panic!()
            };
            sheets[0].ensure_cell(2, 3).input = "北".into();
            changed.recalculate();
            let plan = prepare_refresh(&changed, 0, (4, 4)).unwrap();
            if include_new {
                assert_eq!(plan.output[&0], [(4, 5, 26.), (5, 5, 26.)]);
            } else {
                assert!(plan.output.is_empty());
            }
            plan.apply(&mut changed);
            let saved = crate::formats::xlsx::write(&changed).unwrap();
            let table = saved.get(pivot_path).unwrap();
            let field = table
                .child("pivotFields")
                .unwrap()
                .elements()
                .nth(2)
                .unwrap();
            let items = field.child("items").unwrap();
            assert_eq!(items.attr("count"), Some("5"));
            let item = items
                .elements()
                .find(|item| item.attr("x") == Some("3"))
                .unwrap();
            assert_eq!(item.attr("h"), if include_new { None } else { Some("1") });
            let mut reopened = crate::formats::xlsx::read(saved).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            let table = table_at(
                reopened.package.as_deref().unwrap(),
                sheets[0].source_part.as_deref().unwrap(),
                &reopened.pivot_record_edits,
                (4, 4),
            )
            .unwrap();
            let settings = page_settings(&reopened, &table);
            let filter = settings.iter().find(|filter| filter.field == 2).unwrap();
            assert!(
                filter
                    .options
                    .iter()
                    .any(|option| option.label == "北" && option.item == Some(3))
            );
            assert_eq!(filter.selected_items.contains(&3), include_new);
            assert!(
                prepare_refresh(&reopened, 0, (4, 4))
                    .unwrap()
                    .output
                    .is_empty()
            );
        }

        let mut shared_filters = moved.clone();
        let package = std::sync::Arc::make_mut(shared_filters.package.as_mut().unwrap());
        let second_path = "xl/pivotTables/pivotTable2.xml";
        let mut second = package.get(pivot_path).unwrap();
        second.set("name", "新項目を含む集計");
        second.child_mut("location").unwrap().set("ref", "G3:H5");
        second
            .child_mut("pivotFields")
            .unwrap()
            .elements_mut()
            .nth(2)
            .unwrap()
            .set("includeNewItemsInFilter", "1");
        package.put(second_path, &second);
        let relationships = relpath(sheet_part);
        let mut rels = package.get(&relationships).unwrap();
        let mut second_rel = rels
            .elements()
            .find(|rel| {
                rel.attr("Target")
                    .is_some_and(|target| target.ends_with("pivotTable1.xml"))
            })
            .unwrap()
            .clone();
        second_rel.set("Id", "rIdSecondPivotFilter");
        second_rel.set("Target", "../pivotTables/pivotTable2.xml");
        rels.push(second_rel);
        package.put(&relationships, &rels);
        let Content::Sheets(sheets) = &mut shared_filters.content else {
            panic!()
        };
        for (row, col, value) in [
            (3, 7, "分類"),
            (3, 8, "金額"),
            (4, 7, "日本語"),
            (5, 7, "総計"),
            (4, 8, "13"),
            (5, 8, "13"),
        ] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        sheets[0].ensure_cell(2, 3).input = "北".into();
        shared_filters.recalculate();
        let shared_plan = prepare_refresh(&shared_filters, 0, (4, 4)).unwrap();
        assert_eq!(shared_plan.output[&0], [(4, 8, 26.), (5, 8, 26.)]);
        shared_plan.apply(&mut shared_filters);
        let saved = crate::formats::xlsx::write(&shared_filters).unwrap();
        for (part, hidden) in [(pivot_path, Some("1")), (second_path, None)] {
            let table = saved.get(part).unwrap();
            let items = table
                .child("pivotFields")
                .unwrap()
                .elements()
                .nth(2)
                .unwrap()
                .child("items")
                .unwrap();
            assert_eq!(
                items
                    .elements()
                    .find(|item| item.attr("x") == Some("3"))
                    .unwrap()
                    .attr("h"),
                hidden
            );
        }
        let mut shared_filters = crate::formats::xlsx::read(saved).unwrap();
        shared_filters.recalculate();
        assert_eq!(compare_local_records(&shared_filters).unwrap().matching, 1);
        assert!(
            !prepare_refresh(&shared_filters, 0, (4, 7))
                .unwrap()
                .has_changes()
        );

        let filtered_plan = prepare_refresh(&filtered, 0, (4, 4)).unwrap();
        assert_eq!(filtered_plan.output[&0], [(4, 5, 13.), (5, 5, 13.)]);
        filtered.pivot_record_edits.extend(filtered_plan.parts);
        let Content::Sheets(sheets) = &mut filtered.content else {
            panic!()
        };
        for (row, col, value) in filtered_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        filtered.recalculate();
        let saved = crate::formats::xlsx::write(&filtered).unwrap();
        assert_eq!(
            saved
                .get(pivot_path)
                .unwrap()
                .child("pageFields")
                .unwrap()
                .child("pageField")
                .unwrap()
                .attr("item"),
            Some("0")
        );
        let mut reopened = crate::formats::xlsx::read(saved).unwrap();
        reopened.recalculate();
        // Both the included and excluded records must match their current source values.
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );

        let mut shared_book = doc.clone();
        let package = std::sync::Arc::make_mut(shared_book.package.as_mut().unwrap());
        let mut table = package.get("xl/pivotTables/pivotTable1.xml").unwrap();
        table.set("name", "平均集計");
        table.child_mut("location").unwrap().set("ref", "G3:H5");
        table
            .child_mut("dataFields")
            .unwrap()
            .child_mut("dataField")
            .unwrap()
            .set("subtotal", "average");
        package.put("xl/pivotTables/pivotTable2.xml", &table);
        let mut second_rels = sheet_rels.clone();
        second_rels
            .child_mut("Relationship")
            .unwrap()
            .set("Target", "../pivotTables/pivotTable2.xml");
        let second_part = "xl/worksheets/wxele-sheet2.xml";
        package.put(&relpath(second_part), &second_rels);
        let Content::Sheets(sheets) = &mut shared_book.content else {
            panic!()
        };
        let mut second = sheets[0].clone();
        second.name = "平均".into();
        second.source_part = Some(second_part.into());
        for (row, col, value) in [(4, 7, "日本語"), (5, 7, "総計"), (4, 8, "10"), (5, 8, "10")]
        {
            second.ensure_cell(row, col).input = value.into();
        }
        sheets.push(second);
        shared_book.recalculate();
        let shared_plan = prepare_refresh(&shared_book, 1, (4, 7)).unwrap();
        assert_eq!(shared_plan.output[&0], [(4, 5, 21.), (5, 5, 21.)]);
        assert_eq!(shared_plan.output[&1], [(4, 8, 10.5), (5, 8, 10.5)]);
        assert_eq!(shared_plan.parts.len(), 1);
        let all = prepare_refresh_all(&shared_book).unwrap();
        assert_eq!(all.output, shared_plan.output);
        assert_eq!(all.parts, shared_plan.parts);

        let mut merged_destination = shared_book.clone();
        let Content::Sheets(sheets) = &mut merged_destination.content else {
            unreachable!()
        };
        sheets[0].merges.push("E4:F4".into());
        assert_eq!(
            prepare_refresh(&merged_destination, 0, (4, 4))
                .err()
                .as_deref(),
            Some("ピボットの更新先が結合セルと重なっています")
        );

        let mut overlapping = shared_book.clone();
        let package = std::sync::Arc::make_mut(overlapping.package.as_mut().unwrap());
        let part = "xl/pivotTables/pivotTable2.xml";
        let mut table = package.get(part).unwrap();
        table.set("cacheId", "999");
        table.child_mut("location").unwrap().set("ref", "E4:F6");
        package.put(part, &table);
        let Content::Sheets(sheets) = &overlapping.content else {
            unreachable!()
        };
        let rel_part = relpath(sheets[0].source_part.as_deref().unwrap());
        let mut rels = package.get(&rel_part).unwrap();
        let mut extra = second_rels.child("Relationship").unwrap().clone();
        extra.set("Id", "rIdOverlappingPivot");
        rels.push(extra);
        package.put(&rel_part, &rels);
        let expected = Some("元データまたはピボットの出力範囲が重なっています");
        assert_eq!(
            prepare_refresh(&overlapping, 0, (4, 4)).err().as_deref(),
            expected
        );
        assert_eq!(prepare_refresh_all(&overlapping).err().as_deref(), expected);
        let package = std::sync::Arc::make_mut(overlapping.package.as_mut().unwrap());
        let mut table = package.get(part).unwrap();
        table.set("pageOverThenDown", " true ");
        table.set("pageWrap", " 1 ");
        let location = table.child_mut("location").unwrap();
        location.set("ref", "E6:F8");
        location.set("rowPageCount", " 1 ");
        location.set("colPageCount", " 1 ");
        let mut filters = table.new_child("pageFields");
        filters.push(filters.new_child("pageField").with("fld", "0"));
        table.push(filters);
        package.put(part, &table);
        assert_eq!(
            prepare_refresh(&overlapping, 0, (4, 4)).err().as_deref(),
            expected
        );
        assert_eq!(prepare_refresh_all(&overlapping).err().as_deref(), expected);

        let mut independent = shared_book.clone();
        let package = std::sync::Arc::make_mut(independent.package.as_mut().unwrap());
        let mut table = package.get("xl/pivotTables/pivotTable2.xml").unwrap();
        table.set("cacheId", "2");
        package.put("xl/pivotTables/pivotTable2.xml", &table);
        let definition = package.get("xl/pivotCache/cache1.xml").unwrap();
        package.put("xl/pivotCache/cache2.xml", &definition);
        let mut links = package.get(&relpath("xl/pivotCache/cache1.xml")).unwrap();
        links
            .child_mut("Relationship")
            .unwrap()
            .set("Target", "records2.xml");
        package.put(&relpath("xl/pivotCache/cache2.xml"), &links);
        package.parts.insert(
            "xl/pivotCache/records2.xml".into(),
            package.parts[records].clone(),
        );
        let all = prepare_refresh_all(&independent).unwrap();
        assert_eq!(all.output, shared_plan.output);
        assert_eq!(all.parts.len(), 2);
        let mut source_overlap = independent.clone();
        let package = std::sync::Arc::make_mut(source_overlap.package.as_mut().unwrap());
        let mut definition = package.get("xl/pivotCache/cache2.xml").unwrap();
        definition
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap()
            .set("ref", "E3:G5");
        definition.set("enableRefresh", "0");
        package.put("xl/pivotCache/cache2.xml", &definition);
        assert_eq!(
            prepare_refresh(&source_overlap, 0, (4, 4)).err().as_deref(),
            expected
        );
        assert_eq!(
            prepare_refresh_all(&source_overlap).err().as_deref(),
            expected
        );
        let package = std::sync::Arc::make_mut(independent.package.as_mut().unwrap());
        for (path, enabled) in [
            ("xl/pivotCache/cache1.xml", " false "),
            ("xl/pivotCache/cache2.xml", " true "),
        ] {
            let mut definition = package.get(path).unwrap();
            definition.set("refreshOnLoad", enabled);
            package.put(path, &definition);
        }
        let scheduled = prepare_refresh_scheduled(&independent).unwrap();
        assert_eq!(scheduled.output.keys().copied().collect::<Vec<_>>(), [1]);
        assert_eq!(scheduled.output[&1], [(4, 8, 10.5), (5, 8, 10.5)]);
        assert_eq!(scheduled.parts.len(), 1);
        assert!(scheduled.parts.contains_key("xl/pivotCache/records2.xml"));
        independent.pivot_refresh_on_load = None;
        crate::app::assert_pivot_refresh_open_workflow(
            &crate::formats::xlsx::write(&independent).unwrap(),
        );
        let mut mismatched = shared_book.clone();
        let Content::Sheets(sheets) = &mut mismatched.content else {
            panic!()
        };
        sheets[1].ensure_cell(4, 8).input = "999".into();
        mismatched.recalculate();
        assert!(prepare_refresh(&mismatched, 0, (4, 4)).is_err());
        assert!(prepare_refresh_all(&mismatched).is_err());
        shared_book.pivot_record_edits.extend(shared_plan.parts);
        let Content::Sheets(sheets) = &mut shared_book.content else {
            panic!()
        };
        for (index, cells) in shared_plan.output {
            for (row, col, value) in cells {
                sheets[index].ensure_cell(row, col).input = value.to_string();
            }
        }
        shared_book.recalculate();
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&shared_book).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(
            prepare_refresh(&reopened, 1, (4, 7))
                .unwrap()
                .output
                .is_empty()
        );

        let mut indexed = doc.clone();
        let cache_part = "xl/pivotCache/cache1.xml";
        let package = std::sync::Arc::make_mut(indexed.package.as_mut().unwrap());
        let mut cache = package.get(cache_part).unwrap();
        let value_field = cache
            .child_mut("cacheFields")
            .unwrap()
            .elements_mut()
            .nth(1)
            .unwrap();
        let mut shared = Element::new("sharedItems")
            .with("count", "1")
            .with("containsNumber", "1")
            .with("containsString", "0")
            .with("minValue", "12.5")
            .with("maxValue", "12.5");
        shared.push(Element::new("n").with("v", "12.5"));
        value_field.push(shared);
        package.put(cache_part, &cache);
        package.parts.insert(records.into(),
            b"<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><x v=\"0\"/><s v=\"\xE6\x9D\xB1\"/></r><r><x v=\"0\"/><x v=\"0\"/><m/></r></pivotCacheRecords>".to_vec());
        let Content::Sheets(sheets) = &mut indexed.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 2).input = "12.5".into();
        for row in [4, 5] {
            sheets[0].ensure_cell(row, 5).input = "25".into();
        }
        indexed.recalculate();
        let indexed_plan = prepare_refresh(&indexed, 0, (4, 4)).unwrap();
        assert_eq!(indexed_plan.output[&0], [(4, 5, 25.5), (5, 5, 25.5)]);
        indexed.pivot_record_edits.extend(indexed_plan.parts);
        let Content::Sheets(sheets) = &mut indexed.content else {
            panic!()
        };
        for (row, col, value) in indexed_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        indexed.recalculate();
        assert_eq!(compare_local_records(&indexed).unwrap().matching, 1);
        let written = crate::formats::xlsx::write(&indexed).unwrap();
        let definition = written.get(cache_part).unwrap();
        let shared = definition
            .child("cacheFields")
            .unwrap()
            .elements()
            .nth(1)
            .unwrap()
            .child("sharedItems")
            .unwrap();
        assert_eq!(shared.attr("count"), Some("2"));
        assert_eq!(shared.attr("minValue"), Some("12.5"));
        assert_eq!(shared.attr("maxValue"), Some("13"));
        assert_eq!(
            shared
                .elements()
                .map(|item| item.attr("v").unwrap())
                .collect::<Vec<_>>(),
            ["12.5", "13"]
        );
        let mut reopened = crate::formats::xlsx::read(written).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 2).input = "12.5".into();
        reopened.recalculate();
        let reuse = prepare_refresh(&reopened, 0, (4, 4)).unwrap();
        assert_eq!(reuse.output[&0], [(4, 5, 25.), (5, 5, 25.)]);
        assert!(!reuse.parts.contains_key(cache_part));

        for (kind, old, new) in [
            ("average", 10., 10.5),
            ("min", 7.5, 8.),
            ("max", 12.5, 13.),
            ("count", 2., 2.),
            ("countNums", 2., 2.),
            ("product", 93.75, 104.),
            ("var", 12.5, 12.5),
            ("varp", 6.25, 6.25),
            ("stdDev", 12.5_f64.sqrt(), 12.5_f64.sqrt()),
            ("stdDevp", 2.5, 2.5),
        ] {
            let mut alternative = doc.clone();
            let package = std::sync::Arc::make_mut(alternative.package.as_mut().unwrap());
            let part = "xl/pivotTables/pivotTable1.xml";
            let mut table = package.get(part).unwrap();
            table
                .child_mut("dataFields")
                .unwrap()
                .child_mut("dataField")
                .unwrap()
                .set("subtotal", kind);
            package.put(part, &table);
            let Content::Sheets(sheets) = &mut alternative.content else {
                panic!()
            };
            for row in [4, 5] {
                sheets[0].ensure_cell(row, 5).input = old.to_string();
            }
            alternative.recalculate();
            let plan = prepare_refresh(&alternative, 0, (4, 4)).unwrap();
            assert!(!plan.parts.is_empty());
            if old == new {
                assert!(plan.output.is_empty());
            } else {
                assert_eq!(plan.output[&0], [(4, 5, new), (5, 5, new)]);
            }
        }
        let mut multiple = doc.clone();
        let package = std::sync::Arc::make_mut(multiple.package.as_mut().unwrap());
        let part = "xl/pivotTables/pivotTable1.xml";
        let mut table = package.get(part).unwrap();
        table.child_mut("location").unwrap().set("ref", "D3:F5");
        let mut columns = Element::new("colFields").with("count", "1");
        columns.push(Element::new("field").with("x", "-2"));
        table.push(columns);
        let values = table.child_mut("dataFields").unwrap();
        values.set("count", "2");
        values.child_mut("dataField").unwrap().set("name", "合計");
        values.push(
            Element::new("dataField")
                .with("fld", "1")
                .with("subtotal", "average")
                .with("name", "平均"),
        );
        package.put(part, &table);
        let Content::Sheets(sheets) = &mut multiple.content else {
            panic!()
        };
        for (row, col, value) in [
            (3, 5, "平均"),
            (3, 6, "合計"),
            (4, 5, "10"),
            (5, 5, "10"),
            (4, 6, "20"),
            (5, 6, "20"),
        ] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        multiple.recalculate();
        for (cached, input, count) in [("<s v=\"対象外\"/>", "対象外", "2"), ("<m/>", "", "1")]
        {
            let mut mixed = multiple.clone();
            let package = std::sync::Arc::make_mut(mixed.package.as_mut().unwrap());
            let mut table = package.get(part).unwrap();
            table.child_mut("location").unwrap().set("ref", "D3:H5");
            let fields = table.child_mut("dataFields").unwrap();
            fields.set("count", "4");
            for (subtotal, name) in [("count", "個数"), ("countNums", "数値の個数")] {
                fields.push(
                    Element::new("dataField")
                        .with("fld", "1")
                        .with("subtotal", subtotal)
                        .with("name", name),
                );
            }
            package.put(part, &table);
            package.parts.insert(records.into(), format!(
                "<pivotCacheRecords count=\"2\"><r><x v=\"0\"/><n v=\"12.5\"/><s v=\"東\"/></r><r><x v=\"0\"/>{cached}<m/></r></pivotCacheRecords>"
            ).into_bytes());
            let Content::Sheets(sheets) = &mut mixed.content else {
                panic!()
            };
            sheets[0].ensure_cell(3, 2).input = input.into();
            sheets[0].ensure_cell(3, 7).input = "個数".into();
            sheets[0].ensure_cell(3, 8).input = "数値の個数".into();
            for row in [4, 5] {
                for (column, value) in [(5, "12.5"), (6, "12.5"), (7, count), (8, "1")] {
                    sheets[0].ensure_cell(row, column).input = value.into();
                }
            }
            mixed.recalculate();
            let plan = prepare_refresh(&mixed, 0, (4, 4)).unwrap();
            assert_eq!(
                plan.output[&0],
                [(4, 5, 13.), (4, 6, 13.), (5, 5, 13.), (5, 6, 13.)]
            );
            mixed.pivot_record_edits.extend(plan.parts);
            let Content::Sheets(sheets) = &mut mixed.content else {
                panic!()
            };
            for (row, col, value) in plan.output.into_values().flatten() {
                sheets[0].ensure_cell(row, col).input = value.to_string();
            }
            mixed.recalculate();
            let mut reopened =
                crate::formats::xlsx::read(crate::formats::xlsx::write(&mixed).unwrap()).unwrap();
            reopened.recalculate();
            assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
            assert!(
                prepare_refresh(&reopened, 0, (4, 4))
                    .unwrap()
                    .output
                    .is_empty()
            );
        }
        let mut ambiguous = multiple.clone();
        let Content::Sheets(sheets) = &mut ambiguous.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 6).input = "平均".into();
        ambiguous.recalculate();
        assert!(prepare_refresh(&ambiguous, 0, (4, 4)).is_err());
        let Content::Sheets(sheets) = &mut ambiguous.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 6).input = "=\"合計\"".into();
        ambiguous.recalculate();
        assert!(prepare_refresh(&ambiguous, 0, (4, 4)).is_err());
        let multi_plan = prepare_refresh(&multiple, 0, (4, 4)).unwrap();
        assert_eq!(
            multi_plan.output[&0],
            [(4, 5, 10.5), (4, 6, 21.), (5, 5, 10.5), (5, 6, 21.)]
        );
        multiple.pivot_record_edits.extend(multi_plan.parts);
        let Content::Sheets(sheets) = &mut multiple.content else {
            panic!()
        };
        for (row, col, value) in multi_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        multiple.recalculate();
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&multiple).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 5).unwrap().input, "10.5");
        assert_eq!(sheets[0].cell(5, 6).unwrap().input, "21");

        let mut vertical = multiple.clone();
        vertical.pivot_record_edits.clear();
        let package = std::sync::Arc::make_mut(vertical.package.as_mut().unwrap());
        let mut table = package.get(part).unwrap();
        table.set("dataOnRows", " true ");
        table.remove("colFields");
        let location = table.child_mut("location").unwrap();
        location.set("ref", "D3:F7");
        location.set("firstDataCol", "2");
        table
            .child_mut("rowFields")
            .unwrap()
            .push(Element::new("field").with("x", "-2"));
        let mut pivot_fields = Element::new("pivotFields");
        let mut label_field = Element::new("pivotField").with("axis", "axisRow");
        let mut labels = Element::new("items");
        labels.push(Element::new("item").with("x", "0"));
        label_field.push(labels);
        pivot_fields.push(label_field);
        pivot_fields.push(Element::new("pivotField").with("dataField", "1"));
        pivot_fields.push(Element::new("pivotField"));
        table.push(pivot_fields);
        let mut items = Element::new("rowItems");
        let mut first = Element::new("i").with("i", "1");
        first.push(Element::new("x"));
        first.push(Element::new("x").with("v", "1"));
        items.push(first);
        let mut repeated = Element::new("i").with("r", "1");
        repeated.push(Element::new("x"));
        items.push(repeated);
        items.push(Element::new("i").with("t", "grand").with("i", "1"));
        items.push(Element::new("i").with("t", "grand"));
        table.push(items);
        package.put(part, &table);
        let Content::Sheets(sheets) = &mut vertical.content else {
            panic!()
        };
        for (row, col, value) in [
            (3, 5, "値"),
            (3, 6, ""),
            (4, 4, "日本語"),
            (4, 5, "平均"),
            (4, 6, "10"),
            (5, 4, ""),
            (5, 5, "合計"),
            (5, 6, "20"),
            (6, 4, "総計"),
            (6, 5, "平均"),
            (6, 6, "10"),
            (7, 5, "合計"),
            (7, 6, "20"),
        ] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        vertical.recalculate();
        for row in 4..=7 {
            let detail = detail_sheet(&vertical, 0, (row, 6)).unwrap();
            assert_eq!(detail.cell(2, 2).unwrap().input, "12.5");
            assert_eq!(detail.cell(3, 2).unwrap().input, "7.5");
        }
        assert!(detail_sheet(&vertical, 0, (4, 5)).is_err());
        let vertical_plan = prepare_refresh(&vertical, 0, (4, 4)).unwrap();
        assert_eq!(
            vertical_plan.output[&0],
            [(4, 6, 10.5), (5, 6, 21.), (6, 6, 10.5), (7, 6, 21.)]
        );
        vertical.pivot_record_edits.extend(vertical_plan.parts);
        let Content::Sheets(sheets) = &mut vertical.content else {
            panic!()
        };
        for (row, col, value) in vertical_plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        vertical.recalculate();
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&vertical).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 6).unwrap().input, "10.5");
        assert_eq!(sheets[0].cell(7, 6).unwrap().input, "21");
        assert!(
            prepare_refresh(&reopened, 0, (4, 4))
                .unwrap()
                .output
                .is_empty()
        );
        let package = std::sync::Arc::make_mut(reopened.package.as_mut().unwrap());
        let cache = local_caches(package).unwrap().remove(0);
        let mut definition = package.get(&cache.part).unwrap();
        definition
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap()
            .set("ref", "A1:C4");
        package.put(&cache.part, &definition);
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 1).input = "追加分類".into();
        sheets[0].ensure_cell(4, 2).input = "7".into();
        reopened.recalculate();
        let mut counted = reopened.clone();
        let Content::Sheets(sheets) = &mut counted.content else {
            panic!()
        };
        sheets[0].ensure_cell(7, 6).style.number_format = "0.000".into();
        prepare_aggregate_change(&counted, 0, (5, 6), 0, Aggregate::Count)
            .unwrap()
            .apply(&mut counted);
        let mut counted =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&counted).unwrap()).unwrap();
        counted.recalculate();
        let Content::Sheets(sheets) = &counted.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(7, 6).unwrap().number(), Some(1.));
        assert_eq!(sheets[0].cell(7, 6).unwrap().style.number_format, "0");
        assert_eq!(sheets[0].cell(9, 6).unwrap().number(), Some(3.));
        assert_eq!(sheets[0].cell(9, 6).unwrap().style.number_format, "0.000");
        prepare_refresh(&reopened, 0, (4, 4))
            .unwrap()
            .apply(&mut reopened);
        let saved_vertical = crate::formats::xlsx::write(&reopened).unwrap();
        let table = saved_vertical.get(part).unwrap();
        assert_eq!(table.child("location").unwrap().attr("ref"), Some("D3:F9"));
        let mut reopened = crate::formats::xlsx::read(saved_vertical).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(6, 4).unwrap().value, "追加分類");
        assert_eq!(sheets[0].cell(6, 5).unwrap().value, "平均");
        assert_eq!(sheets[0].cell(7, 5).unwrap().value, "合計");
        assert_eq!(sheets[0].cell(6, 6).unwrap().number(), Some(7.));
        assert_eq!(sheets[0].cell(7, 6).unwrap().number(), Some(7.));
        assert_eq!(sheets[0].cell(9, 6).unwrap().number(), Some(28.));
        assert!(!prepare_refresh(&reopened, 0, (6, 6)).unwrap().has_changes());
        let package = std::sync::Arc::make_mut(reopened.package.as_mut().unwrap());
        let mut definition = package.get(&cache.part).unwrap();
        definition
            .child_mut("cacheSource")
            .unwrap()
            .child_mut("worksheetSource")
            .unwrap()
            .set("ref", "A1:C3");
        package.put(&cache.part, &definition);
        prepare_refresh(&reopened, 0, (6, 6))
            .unwrap()
            .apply(&mut reopened);
        let contracted_vertical = crate::formats::xlsx::write(&reopened).unwrap();
        let table = contracted_vertical.get(part).unwrap();
        assert_eq!(table.child("location").unwrap().attr("ref"), Some("D3:F7"));
        assert_eq!(table.child("rowItems").unwrap().attr("count"), Some("4"));
        let mut reopened = crate::formats::xlsx::read(contracted_vertical).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(6, 4).unwrap().value, "総計");
        assert_eq!(sheets[0].cell(6, 6).unwrap().number(), Some(10.5));
        assert_eq!(sheets[0].cell(7, 6).unwrap().number(), Some(21.));
        assert!(
            sheets[0]
                .cell(8, 6)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        assert!(!prepare_refresh(&reopened, 0, (6, 6)).unwrap().has_changes());

        doc.pivot_record_edits.extend(plan.parts);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        for (row, col, value) in plan.output.into_values().flatten() {
            sheets[0].ensure_cell(row, col).input = value.to_string();
        }
        doc.recalculate();
        assert_eq!(compare_local_records(&doc).unwrap().matching, 1);
        assert!(prepare_refresh(&doc, 0, (4, 4)).unwrap().parts.is_empty());
        let written = crate::formats::xlsx::write(&doc).unwrap();
        let mut reopened = crate::formats::xlsx::read(written).unwrap();
        reopened.recalculate();
        assert_eq!(compare_local_records(&reopened).unwrap().matching, 1);
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(4, 5).unwrap().input, "21");
        let mut changed = doc.clone();
        let Content::Sheets(sheets) = &mut changed.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 1).input = "別分類".into();
        changed.recalculate();
        assert!(prepare_refresh(&changed, 0, (4, 4)).is_err());
    }
}

#[test]
fn totals_resize_preserves_anchors_and_rejects_partial_or_cross_column_inputs() {
    for function in ["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA"] {
        let input = format!("={function}($B$2:B$8)");
        assert_eq!(
            resize_totals_formula(&input, 2, 2, 8, 3),
            Some(format!("={function}($B$2:B$3)"))
        );
    }
    assert_eq!(
        resize_totals_formula("SUBTOTAL(109,B1:B8)", 1, 2, 8, 1).as_deref(),
        Some("SUBTOTAL(109,B1:B1)")
    );
    for formula in ["=SUM(B3:B8)", "=SUM(A2:A8)", "=SUM(B2:B8,4)", "=SUM(B2:B8)+1"] {
        assert!(resize_totals_formula(formula, 2, 2, 8, 3).is_none());
    }
}

#[test]
fn record_print_range_tracks_only_the_report_ending_at_the_table() {
    let mut sheet = Sheet::new("売上");
    let table = (4, 2, 10, 5);
    sheet.print.range = "H2:J8,B1:E10".into();
    assert_eq!(record_print_range(&sheet, table, 12).unwrap().as_deref(), Some("H2:J8,B1:E12"));
    assert_eq!(record_print_range(&sheet, table, 8).unwrap().as_deref(), Some("H2:J8,B1:E8"));
    assert_eq!(resized_report_range(&sheet, table, 13, 7).unwrap().as_deref(), Some("H2:J8,B1:G13"));
    assert_eq!(resized_report_range(&sheet, table, 10, 8).unwrap(), None);
    assert_eq!(resized_report_range(&sheet, table, 8, 4).unwrap().as_deref(), Some("H2:J8,B1:D8"));
    for area in ["", "A1:E10", "B5:E10", "B4:E8", "B:E", "1:10", "B4:E10,B11:D20",
                 "OFFSET($B$4,0,0,7,4)", "SalesReport"] {
        sheet.print.range = area.into();
        assert_eq!(record_print_range(&sheet, table, 12).unwrap(), None, "{area}");
    }
}
