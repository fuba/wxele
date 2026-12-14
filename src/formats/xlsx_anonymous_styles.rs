use super::{Element, NS, Node, Package, read_style, stylesheet_record};
use std::collections::BTreeSet;

fn known_element(node: &Element, attributes: &[&str]) -> bool {
    node.namespace_uri() == Some(NS)
        && node
            .attrs
            .iter()
            .all(|(name, _)| attributes.contains(&name.as_str()))
        && node.children.iter().all(|child| match child {
            Node::Element(_) => true,
            Node::Text(text) => text.trim().is_empty(),
            Node::Raw(_) => false,
        })
}

fn known_leaf(node: &Element, attributes: &[&str]) -> bool {
    known_element(node, attributes) && node.elements().next().is_none()
}

fn boolean(value: &str) -> bool {
    matches!(value, "0" | "1" | "false" | "true")
}

fn known_alignment(node: &Element) -> bool {
    matches!(node.local(), "alignment")
        && known_leaf(
            node,
            &[
                "horizontal",
                "vertical",
                "wrapText",
                "shrinkToFit",
                "indent",
                "textRotation",
                "justifyLastLine",
                "readingOrder",
            ],
        )
        && node.attrs.iter().all(|(name, value)| match name.as_str() {
            "horizontal" => [
                "general",
                "left",
                "center",
                "right",
                "fill",
                "justify",
                "centerContinuous",
                "distributed",
            ]
            .contains(&value.as_str()),
            "vertical" => {
                ["top", "center", "bottom", "justify", "distributed"].contains(&value.as_str())
            }
            "wrapText" | "shrinkToFit" | "justifyLastLine" => boolean(value),
            "indent" => value.parse::<u8>().is_ok_and(|n| n <= 15),
            "textRotation" => value.parse::<u8>().is_ok_and(|n| n <= 180 || n == 255),
            "readingOrder" => value.parse::<u8>().is_ok_and(|n| n <= 2),
            _ => false,
        })
}

fn known_xf(root: &Element, record: &Element) -> bool {
    known_element(
        record,
        &[
            "fontId",
            "fillId",
            "borderId",
            "numFmtId",
            "xfId",
            "applyFont",
            "applyFill",
            "applyBorder",
            "applyNumberFormat",
            "applyAlignment",
        ],
    ) && record.elements().count() <= 1
        && record.elements().all(known_alignment)
        && record.attrs.iter().all(|(name, value)| {
            let (table, item) = match name.as_str() {
                "fontId" => ("fonts", "font"),
                "fillId" => ("fills", "fill"),
                "borderId" => ("borders", "border"),
                "xfId" => ("cellStyleXfs", "xf"),
                "numFmtId" => {
                    return value.parse::<u32>().is_ok_and(|id| {
                        id == 0 || super::number_format_code(Some(root), id) != "General"
                    });
                }
                _ => return boolean(value),
            };
            value
                .parse::<usize>()
                .is_ok_and(|index| stylesheet_record(root, table, item, index).is_some())
        })
}

fn known_font_charset(node: &Element) -> bool {
    known_leaf(node, &["val"])
        && node
            .attr("val")
            .and_then(|value| value.parse::<u8>().ok())
            .is_some_and(|value| {
                // The BIFF reader represents ANSI (0) as an unspecified charset.
                matches!(
                    value,
                    0x01 | 0x02
                        | 0x4d
                        | 0x80
                        | 0x81
                        | 0x82
                        | 0x86
                        | 0x88
                        | 0xa1
                        | 0xa2
                        | 0xa3
                        | 0xb1
                        | 0xb2
                        | 0xba
                        | 0xcc
                        | 0xdd
                        | 0xee
                        | 0xff
                )
            })
}

fn known_color(node: &Element) -> bool {
    if !node.attr("tint").is_none_or(|value| {
        value
            .parse::<f64>()
            .is_ok_and(|tint| (-1. ..=1.).contains(&tint))
    }) {
        return false;
    }
    if let Some(value) = node.attr("indexed") {
        // Slots 64 and 65 refer to system colors rather than fixed palette entries.
        return known_leaf(node, &["indexed", "tint"])
            && value.parse::<u8>().is_ok_and(|index| index < 64);
    }
    known_leaf(node, &["rgb", "tint"])
        && node.attr("rgb").is_some_and(|value| {
            value.len() == 8
                && value.starts_with("FF")
                && value.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

fn unique_elements(node: &Element) -> bool {
    let mut names = BTreeSet::new();
    node.elements().all(|child| names.insert(child.local()))
}

fn known_palette(colors: &Element, defaults_only: bool) -> bool {
    if colors.local() != "colors" || !known_element(colors, &[]) || colors.elements().count() != 1 {
        return false;
    }
    let Some(indexed) = colors.child_ns("indexedColors", NS) else {
        return false;
    };
    known_element(indexed, &[])
        && indexed.elements().count() == 64
        && indexed.elements().enumerate().all(|(index, color)| {
            color.local() == "rgbColor"
                && known_leaf(color, &["rgb"])
                && color.attr("rgb").is_some_and(|rgb| {
                    rgb.len() == 8
                        && rgb.bytes().all(|byte| byte.is_ascii_hexdigit())
                        && (rgb.starts_with("00") || rgb[..2].eq_ignore_ascii_case("ff"))
                        && (!defaults_only && index >= 8
                            || super::super::colors::rgb(rgb)
                                == Some(super::super::colors::indexed(index)))
                })
        })
}

pub(super) fn is_explicit_default_palette(colors: &Element) -> bool {
    known_palette(colors, true)
}

fn known_styles(root: &Element) -> bool {
    unique_elements(root)
        && root.local() == "styleSheet"
        && root.namespace_uri() == Some(NS)
        && root
            .attrs
            .iter()
            .all(|(name, value)| (name == "xmlns" || name.starts_with("xmlns:")) && value == NS)
        && root.children.iter().all(|child| {
            matches!(child, Node::Element(_))
                || matches!(child, Node::Text(text) if text.trim().is_empty())
        })
        && root.elements().all(|section| {
            if section.local() == "colors" {
                return known_palette(section, false);
            }
            known_element(section, &["count"])
                && section
                    .attr("count")
                    .is_none_or(|count| count.parse::<usize>() == Ok(section.elements().count()))
                && section
                    .elements()
                    .all(|record| match (section.local(), record.local()) {
                        ("fonts", "font") => {
                            known_element(record, &[])
                                && unique_elements(record)
                                && record.elements().all(|item| match item.local() {
                                    "name" => {
                                        known_leaf(item, &["val"])
                                            && item.attr("val").is_some_and(|v| !v.is_empty())
                                    }
                                    "sz" => {
                                        known_leaf(item, &["val"])
                                            && item
                                                .attr("val")
                                                .and_then(|v| v.parse::<f32>().ok())
                                                .is_some_and(|v| (1. ..=409.).contains(&v))
                                    }
                                    "b" | "i" | "strike" => {
                                        known_leaf(item, &["val"])
                                            && item.attr("val").is_none_or(boolean)
                                    }
                                    "u" => {
                                        known_leaf(item, &["val"])
                                            && item.attr("val").is_none_or(|v| {
                                                [
                                                    "none",
                                                    "single",
                                                    "double",
                                                    "singleAccounting",
                                                    "doubleAccounting",
                                                ]
                                                .contains(&v)
                                            })
                                    }
                                    "vertAlign" => {
                                        known_leaf(item, &["val"])
                                            && item.attr("val").is_some_and(|v| {
                                                ["baseline", "superscript", "subscript"]
                                                    .contains(&v)
                                            })
                                    }
                                    "charset" => known_font_charset(item),
                                    "color" => known_color(item),
                                    _ => false,
                                })
                        }
                        ("fills", "fill") => {
                            known_element(record, &[])
                                && record.elements().count() <= 1
                                && record.elements().all(|pattern| {
                                    pattern.local() == "patternFill"
                                        && known_element(pattern, &["patternType"])
                                        && unique_elements(pattern)
                                        && pattern
                                            .attr("patternType")
                                            .and_then(crate::model::StripeFill::pattern_code)
                                            .is_some()
                                        && pattern.elements().all(|color| {
                                            matches!(color.local(), "fgColor" | "bgColor")
                                                && known_color(color)
                                        })
                                })
                        }
                        ("borders", "border") => {
                            known_element(record, &["diagonalUp", "diagonalDown"])
                                && unique_elements(record)
                                && !(record.child_ns("start", NS).is_some()
                                    && record.child_ns("left", NS).is_some())
                                && !(record.child_ns("end", NS).is_some()
                                    && record.child_ns("right", NS).is_some())
                                && record.attrs.iter().all(|(_, value)| boolean(value))
                                && record.elements().all(|edge| {
                                    matches!(
                                        edge.local(),
                                        "left"
                                            | "right"
                                            | "top"
                                            | "bottom"
                                            | "diagonal"
                                            | "start"
                                            | "end"
                                    ) && known_element(edge, &["style"])
                                        && edge.attr("style").is_none_or(|style| {
                                            super::super::xls_borders::STYLES.contains(&style)
                                        })
                                        && edge.elements().count() <= 1
                                        && edge.elements().all(|color| {
                                            color.local() == "color" && known_color(color)
                                        })
                                })
                        }
                        ("numFmts", "numFmt") => {
                            known_leaf(record, &["numFmtId", "formatCode"])
                                && record
                                    .attr("numFmtId")
                                    .is_some_and(|v| v.parse::<u32>().is_ok_and(|id| id >= 164))
                                && record.attr("formatCode").is_some()
                        }
                        ("cellStyleXfs", "xf") => {
                            record.attr("xfId").is_none() && known_xf(root, record)
                        }
                        ("cellXfs", "xf") => known_xf(root, record),
                        ("cellStyles", "cellStyle") => {
                            known_leaf(record, &["name", "xfId", "builtinId"])
                                && record.attr("name") == Some("Normal")
                                && record.attr("xfId") == Some("0")
                                && record.attr("builtinId") == Some("0")
                        }
                        _ => false,
                    })
                && matches!(
                    section.local(),
                    "fonts"
                        | "fills"
                        | "borders"
                        | "numFmts"
                        | "cellStyleXfs"
                        | "cellXfs"
                        | "cellStyles"
                )
        })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum StyleReference<'a> {
    Row(&'a str),
    Cell(&'a str),
    Column(&'a str, &'a str),
}

impl<'a> StyleReference<'a> {
    fn from_element(node: &'a Element) -> Option<Self> {
        match node.local() {
            "row" => Some(Self::Row(node.attr("r")?)),
            "c" => Some(Self::Cell(node.attr("r")?)),
            "col" => Some(Self::Column(node.attr("min")?, node.attr("max")?)),
            _ => None,
        }
    }

    fn attribute(self) -> &'static str {
        match self {
            Self::Column(..) => "style",
            _ => "s",
        }
    }
}

fn restore_matching_elements<'a, 'b>(
    before: impl Iterator<Item = &'a Element>,
    mut after: impl Iterator<Item = &'b mut Element>,
    mut restore: impl FnMut(&Element, &mut Element) -> Option<()>,
) -> Option<()> {
    for original in before {
        restore(original, after.next()?)?;
    }
    after.next().is_none().then_some(())
}

fn border_only_styles(root: &Element) -> bool {
    // A plain border table can be regenerated with an explicit font and
    // alignment on each cell XF. Only accept this for the otherwise default
    // stylesheet, so other formatting still goes through the full loss check.
    let Some(formats) = root.child_ns("cellXfs", NS) else {
        return false;
    };
    if formats.elements().count() < 2
        || !formats.elements().skip(1).all(|xf| {
            xf.children.is_empty()
                && xf.attrs.len() == 6
                && ["xfId", "fontId", "fillId", "numFmtId"]
                    .iter()
                    .all(|name| xf.attr(name) == Some("0"))
                && matches!(xf.attr("applyBorder"), Some("1" | "true"))
                && xf
                    .attr("borderId")
                    .and_then(|value| value.parse::<usize>().ok())
                    .is_some_and(|index| index > 0)
        })
    {
        return false;
    }
    let mut defaults = root.clone();
    for table in ["borders", "cellXfs"] {
        let Some(table) = defaults.child_ns_mut(table, NS) else {
            return false;
        };
        let Some(first) = table.elements().next().cloned() else {
            return false;
        };
        table.children = vec![Node::Element(first)];
        table.set("count", "1");
    }
    super::same_styles_with_defaults(
        &defaults.bytes(),
        &super::default_workbook_styles(None).bytes(),
    )
}

fn without_unused_fonts(
    mut styles: Element,
    phonetic_ids: BTreeSet<usize>,
) -> Option<(Element, Vec<usize>)> {
    let tables = ["cellStyleXfs", "cellXfs"];
    // Font zero remains the implicit default when an XF omits fontId.
    let mut used = vec![0];
    let mut seen = BTreeSet::from([0]);
    for table in tables {
        for xf in styles.child_ns(table, NS)?.elements() {
            if let Some(id) = xf.attr("fontId") {
                let id = id.parse::<usize>().ok()?;
                if seen.insert(id) {
                    used.push(id);
                }
            }
        }
    }
    used.extend(phonetic_ids.difference(&seen).copied());
    let fonts = styles.child_ns_mut("fonts", NS)?;
    let entries: Vec<_> = fonts.elements().collect();
    let kept = used
        .iter()
        .map(|id| {
            let mut font = (*entries.get(*id)?).clone();
            font.children.retain(|child| matches!(child, Node::Element(_)));
            font.children.sort_by(|a, b| match (a, b) {
                (Node::Element(a), Node::Element(b)) => a.local().cmp(b.local()),
                _ => std::cmp::Ordering::Equal,
            });
            Some(Node::Element(font))
        })
        .collect::<Option<Vec<_>>>()?;
    fonts.children = kept;
    fonts.set("count", &used.len().to_string());
    let remap: std::collections::BTreeMap<_, _> = used
        .iter()
        .copied()
        .enumerate()
        .map(|(new, old)| (old, new))
        .collect();
    for table in tables {
        for xf in styles.child_ns_mut(table, NS)?.elements_mut() {
            if let Some(id) = xf.attr("fontId") {
                xf.set(
                    "fontId",
                    &remap.get(&id.parse::<usize>().ok()?)?.to_string(),
                );
            }
        }
    }
    Some((styles, used))
}

fn same_font_record(original: &Element, old: usize, generated: &Element, new: usize) -> bool {
    let font = |styles: &Element, id| {
        let mut font = stylesheet_record(styles, "fonts", "font", id)?.clone();
        font.children.sort_by(|a, b| match (a, b) {
            (Node::Element(a), Node::Element(b)) => a.local().cmp(b.local()),
            (Node::Element(_), _) => std::cmp::Ordering::Greater,
            (_, Node::Element(_)) => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Equal,
        });
        Some(font.bytes())
    };
    font(original, old)
        .zip(font(generated, new))
        .is_some_and(|(old, new)| {
            super::super::xml::same_markup_ignoring_redundant_bindings(&old, &new)
        })
}

fn same_style_tables_except_cell_formats_and_fonts(original: &Element, generated: &Element) -> bool {
    let mut original = original.clone();
    let mut generated = generated.clone();
    for root in [&mut original, &mut generated] {
        root.remove_ns("fonts", NS);
        root.remove_ns("cellXfs", NS);
    }
    super::super::xml::same_markup_ignoring_redundant_bindings(&original.bytes(), &generated.bytes())
}

fn phonetic_font_parts(package: &Package) -> Option<(Vec<(&str, Element)>, BTreeSet<usize>)> {
    let mut parts = Vec::new();
    let mut used = BTreeSet::new();
    let rels = package.get("xl/_rels/workbook.xml.rels").ok()?;
    let shared_part = super::shared_string_part(&rels).ok()?;
    for name in package.parts.keys().filter(|name| {
        name.as_str() == shared_part
            || (name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
    }) {
        let root = package.get(name).ok()?;
        let mut has_font = false;
        let mut pending = vec![&root];
        while let Some(element) = pending.pop() {
            if let Some(id) = element.attr("fontId") {
                if element.local() != "phoneticPr"
                    || element.namespace_uri() != Some(NS)
                    || super::plain_phonetic_properties(element).is_none()
                {
                    return None;
                }
                used.insert(id.trim().parse().ok()?);
                has_font = true;
            }
            pending.extend(element.elements());
        }
        if has_font {
            parts.push((name.as_str(), root));
        }
    }
    Some((parts, used))
}

fn without_unreferenced_style_suffix(package: &Package, mut styles: Element) -> Option<Element> {
    let mut last_xf = 0;
    for part in package
        .parts
        .keys()
        .filter(|part| part.starts_with("xl/worksheets/") && part.ends_with(".xml"))
    {
        let sheet = package.get(part).ok()?;
        let mut pending = vec![&sheet];
        while let Some(element) = pending.pop() {
            let style = match element.local() {
                "c" | "row" => element.attr("s"),
                "col" => element.attr("style"),
                _ => None,
            };
            if let Some(index) = style {
                last_xf = last_xf.max(index.parse::<usize>().ok()?);
            }
            pending.extend(element.elements());
        }
    }
    let trim = |table: &mut Element, last: usize| -> Option<()> {
        let count = last.checked_add(1)?;
        let kept = table
            .elements()
            .take(count)
            .cloned()
            .map(Node::Element)
            .collect::<Vec<_>>();
        if kept.len() != count {
            return None;
        }
        table.children = kept;
        table.set("count", &count.to_string());
        Some(())
    };
    trim(styles.child_ns_mut("cellXfs", NS)?, last_xf)?;
    let last_record = |attribute: &str, minimum: usize| {
        ["cellStyleXfs", "cellXfs"]
            .into_iter()
            .flat_map(|name| styles.child_ns(name, NS))
            .flat_map(Element::elements)
            .filter_map(|xf| xf.attr(attribute))
            .try_fold(minimum, |last, id| Some(last.max(id.parse::<usize>().ok()?)))
    };
    // Keep the reserved gray125 fill and all indices up to the last live
    // reference. Neither worksheet references nor named style bases move.
    let last_fill = last_record("fillId", 1)?;
    let last_border = last_record("borderId", 0)?;
    trim(styles.child_ns_mut("fills", NS)?, last_fill)?;
    trim(styles.child_ns_mut("borders", NS)?, last_border)?;
    Some(styles)
}

pub(super) fn restore_equivalent_references(
    source: &Package,
    rebuilt: &Package,
) -> Option<Package> {
    let part = "xl/styles.xml";
    let original = source.get(part).ok()?;
    let generated = rebuilt.get(part).ok()?;
    let inherited = original.child_ns("cellXfs", NS)?.elements().any(|xf| {
        xf.attr("xfId")
            .and_then(|id| id.parse::<usize>().ok())
            .is_some_and(|id| id != 0)
    });
    if !known_styles(&original) || !known_styles(&generated) {
        return None;
    }
    let exact_references = !(inherited || border_only_styles(&original));
    if exact_references {
        let compacted = |original: Element, generated: Element| {
            let (_, original_fonts) = phonetic_font_parts(source)?;
            let (parts, generated_fonts) = phonetic_font_parts(rebuilt)?;
            let (old, original_ids) = without_unused_fonts(original, original_fonts)?;
            let (new, generated_ids) = without_unused_fonts(generated, generated_fonts)?;
            if !super::same_styles_with_defaults(&old.bytes(), &new.bytes()) {
                return None;
            }
            let remap: std::collections::BTreeMap<_, _> =
                generated_ids.into_iter().zip(original_ids).collect();
            let mut candidate = rebuilt.clone();
            for (name, mut root) in parts {
                let mut pending = vec![&mut root];
                while let Some(element) = pending.pop() {
                    if let Some(id) = element.attr("fontId") {
                        let id = id.trim().parse::<usize>().ok()?;
                        element.set("fontId", &remap.get(&id)?.to_string());
                    }
                    pending.extend(element.elements_mut());
                }
                candidate.put(name, &root);
            }
            candidate
                .parts
                .insert(part.into(), source.parts.get(part)?.clone());
            Some(candidate)
        };
        if let Some(candidate) = compacted(original.clone(), generated.clone()).or_else(|| {
            compacted(
                without_unreferenced_style_suffix(source, original.clone())?,
                without_unreferenced_style_suffix(rebuilt, generated.clone())?,
            )
        }) {
            return Some(candidate);
        }
        // A new save can merge semantically identical font and XF records.
        // Use exact per-reference comparisons only when the other tables match.
        if !same_style_tables_except_cell_formats_and_fonts(&original, &generated) {
            return None;
        }
    }
    let colors = super::super::colors::WorkbookColors::read(source, Some(&original));
    let generated_colors = super::super::colors::WorkbookColors::read(rebuilt, Some(&generated));
    if (0..64).any(|index| colors.indexed_color(index) != generated_colors.indexed_color(index)) {
        return None;
    }
    let normal = stylesheet_record(&original, "cellStyleXfs", "xf", 0)?;
    let generated_normal = stylesheet_record(&generated, "cellStyleXfs", "xf", 0)?;
    if !super::super::xml::same_markup_ignoring_redundant_bindings(
        &normal.bytes(),
        &generated_normal.bytes(),
    ) {
        return None;
    }
    if read_style(Some(&original), None, &colors)
        != read_style(Some(&generated), None, &generated_colors)
    {
        return None;
    }
    let mut candidate = rebuilt.clone();
    let mut equivalent = BTreeSet::new();
    for name in source
        .parts
        .keys()
        .filter(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
    {
        let before = source.get(name).ok()?;
        let mut after = rebuilt.get(name).ok()?;
        let mut restore = |before: &Element, after: &mut Element| -> Option<()> {
            let key = StyleReference::from_element(before)?;
            if StyleReference::from_element(after)? != key {
                return None;
            }
            let attr = key.attribute();
            let previous = before.attr(attr);
            let current = after.attr(attr);
            if !matches!(key, StyleReference::Cell(_)) && previous.is_some() != current.is_some() {
                return None;
            }
            let index = |id: Option<&str>| id.unwrap_or("0").parse::<usize>().ok();
            let pair = (index(previous)?, index(current)?);
            if !equivalent.contains(&pair) {
                let old = stylesheet_record(&original, "cellXfs", "xf", pair.0)?;
                let new = stylesheet_record(&generated, "cellXfs", "xf", pair.1)?;
                if exact_references {
                    let mut new = new.clone();
                    let old_font = old.attr("fontId");
                    if !same_font_record(
                        &original,
                        index(old_font)?,
                        &generated,
                        index(new.attr("fontId"))?,
                    ) {
                        return None;
                    }
                    if let Some(font) = old_font {
                        new.set("fontId", font);
                    } else {
                        new.remove_attribute("fontId");
                    }
                    if !super::super::xml::same_markup_ignoring_redundant_bindings(
                        &old.bytes(),
                        &new.bytes(),
                    ) {
                        return None;
                    }
                }
                let style = read_style(Some(&original), previous, &colors);
                let regenerated = read_style(Some(&generated), current, &generated_colors);
                if style != regenerated {
                    return None;
                }
                equivalent.insert(pair);
            }
            if let Some(id) = previous {
                after.set(attr, id);
            } else {
                after.remove_attribute(attr);
            }
            if exact_references
                && matches!(key, StyleReference::Cell(_))
                && let Some(old_inline) = before.child_ns("is", NS)
                && let Some(new_inline) = after.child_ns_mut("is", NS)
                && let Some(old) = old_inline.child_ns("phoneticPr", NS)
                && let Some(new) = new_inline.child_ns_mut("phoneticPr", NS)
            {
                let old_id = super::plain_phonetic_properties(old)?.font?;
                let new_id = super::plain_phonetic_properties(new)?.font?;
                if !same_font_record(&original, old_id, &generated, new_id) {
                    return None;
                }
                new.set("fontId", old.attr("fontId")?);
                if super::equivalent_shared_string(old_inline, new_inline, &colors) {
                    *new_inline = old_inline.clone();
                }
            }
            Some(())
        };
        let original_rows = before
            .child_ns("sheetData", NS)
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| super::is_sheet_element(e, "row"));
        let generated_rows = after
            .child_ns_mut("sheetData", NS)
            .into_iter()
            .flat_map(Element::elements_mut)
            .filter(|e| super::is_sheet_element(e, "row"));
        restore_matching_elements(original_rows, generated_rows, |before, after| {
            restore(before, after)?;
            let original_cells = before
                .elements()
                .filter(|e| super::is_sheet_element(e, "c"));
            let generated_cells = after
                .elements_mut()
                .filter(|e| super::is_sheet_element(e, "c"));
            restore_matching_elements(original_cells, generated_cells, &mut restore)
        })?;

        let original_columns = before
            .child_ns("cols", NS)
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| super::is_sheet_element(e, "col"));
        let generated_columns = after
            .child_ns_mut("cols", NS)
            .into_iter()
            .flat_map(Element::elements_mut)
            .filter(|e| super::is_sheet_element(e, "col"));
        restore_matching_elements(original_columns, generated_columns, restore)?;
        candidate.put(name, &after);
    }
    candidate
        .parts
        .insert(part.into(), source.parts.get(part)?.clone());
    Some(candidate)
}

#[test]
fn xls_conversion_ignores_an_unreferenced_suffix_of_known_styles() {
    use crate::model::{Content, Document, Kind};
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "見出し".into();
    cell.style.font = "Noto Sans CJK JP".into();
    cell.style.fill = Some([220, 240, 230]);
    let mut source = super::write(&document).unwrap();
    let worksheet = "xl/worksheets/wxele-sheet1.xml";
    let mut sheet = source.get(worksheet).unwrap();
    let cell = sheet
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap()
        .child_mut("c")
        .unwrap();
    assert_eq!(cell.attr("s"), Some("1"));
    cell.remove_attribute("s");
    source.put(worksheet, &sheet);

    let path = std::env::temp_dir().join(format!(
        "wxele-unused-style-{}.xls",
        crate::model::new_chart_id()
    ));
    super::super::save(&mut super::read(source.clone()).unwrap(), &path).unwrap();
    let reopened = super::super::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].input, "見出し");
    assert!(sheets[0].cells["A1"].style.fill.is_none());
}

#[test]
fn xls_conversion_ignores_an_unused_font_between_referenced_fonts() {
    use crate::model::{Content, Document, Kind};
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "見出し".into();
    cell.style.font = "Noto Sans CJK JP".into();
    let mut package = super::write(&document).unwrap();
    let part = "xl/styles.xml";
    let mut styles = package.get(part).unwrap();
    let fonts = styles.child_ns_mut("fonts", NS).unwrap();
    let mut unused = fonts.elements().nth(1).unwrap().clone();
    unused
        .child_ns_mut("name", NS)
        .unwrap()
        .set("val", "Unused Font");
    fonts.children.insert(1, Node::Element(unused));
    fonts.set("count", "3");
    let xf = styles
        .child_ns_mut("cellXfs", NS)
        .unwrap()
        .elements_mut()
        .nth(1)
        .unwrap();
    xf.set("fontId", "2");
    package.put(part, &styles);
    let pristine = package.clone();
    let path = std::env::temp_dir().join(format!(
        "wxele-unused-font-{}.xls",
        crate::model::new_chart_id()
    ));
    super::super::save(&mut super::read(package.clone()).unwrap(), &path).unwrap();
    let reopened = super::super::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].style.font, "Noto Sans CJK JP");

    let fonts = styles.child_ns_mut("fonts", NS).unwrap();
    fonts
        .elements_mut()
        .nth(1)
        .unwrap()
        .set("vendorData", "retain");
    package.put(part, &styles);
    assert!(super::super::save(&mut super::read(package).unwrap(), &path).is_err());
    assert!(!path.exists());

    let mut with_phonetics = pristine;
    let sheet_part = "xl/worksheets/wxele-sheet1.xml";
    let mut sheet = with_phonetics.get(sheet_part).unwrap();
    let properties =
        super::super::xml::parse(format!(r#"<phoneticPr xmlns="{NS}" fontId="1"/>"#).as_bytes())
            .unwrap();
    sheet.children.push(Node::Element(properties));
    with_phonetics.put(sheet_part, &sheet);
    assert_eq!(
        phonetic_font_parts(&with_phonetics).unwrap().1,
        BTreeSet::from([1])
    );
}

#[test]
fn xls_conversion_accepts_an_unused_font_after_changing_a_reading_style() {
    use crate::model::{Content, Document, Kind, new_chart_id};
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "日本語".into();
    cell.style.size = 16.;
    cell.style.font = "Noto Sans CJK JP".into();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("にほんご".into());
    cell.show_phonetic = true;
    let mut font = cell.default_phonetic_font();
    font.size = 6.72;
    cell.phonetic_font = Some(font);
    let other = sheets[0].ensure_cell(1, 2);
    other.input = "集計".into();
    other.style.bold = true;
    let mut document = super::read(super::write(&document).unwrap()).unwrap();
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.phonetic_font = Some(cell.default_phonetic_font());
    cell.phonetic_edited = true;
    let updated = super::write(&document).unwrap();
    let styles = updated.get("xl/styles.xml").unwrap();
    assert!(styles.child_ns("fonts", NS).unwrap().elements().any(|font| {
        font.child_ns("sz", NS).and_then(|size| size.attr("val")) == Some("6.72")
    }));
    let path = std::env::temp_dir().join(format!("wxele-replaced-ruby-font-{}.xls", new_chart_id()));
    let mut document = super::read(updated).unwrap();
    super::super::save(&mut document, &path).unwrap();
    let reopened = super::super::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    let cell = &sheets[0].cells["A1"];
    assert_eq!(cell.phonetic_text.as_deref(), Some("にほんご"));
    let font = cell.phonetic_font.as_ref().unwrap();
    assert_eq!((font.font.as_str(), font.size), ("Noto Sans CJK JP", 6.7));
    assert!(sheets[0].cells["B1"].style.bold);
}

#[test]
fn xls_conversion_preserves_mixed_ruby_with_duplicate_style_records() {
    use crate::model::{CellTextRun, Content, Document, Kind, PhoneticRun, new_chart_id};

    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "東京大阪".into();
    cell.original_input = Some(cell.input.clone());
    cell.style.font = "Noto Sans CJK JP".into();
    cell.style.bold = true;
    cell.rich_text_runs = vec![
        CellTextRun {
            range: 0.."東京".len(),
            size: Some(30.),
            color: Some([23, 63, 95]),
            ..Default::default()
        },
        CellTextRun {
            range: "東京".len().."東京大阪".len(),
            size: Some(6.),
            ..Default::default()
        },
    ];
    cell.phonetic_text = Some("とうきょうおおさか".into());
    cell.phonetic_runs = vec![
        PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        },
        PhoneticRun {
            start: 2,
            end: 4,
            text: "おおさか".into(),
        },
    ];
    cell.show_phonetic = true;
    let mut font = cell.default_phonetic_font();
    font.size = 16.;
    cell.phonetic_font = Some(font);
    let style = cell.style.clone();
    let neighbor = sheets[0].ensure_cell(1, 2);
    neighbor.input = "集計".into();
    neighbor.style = style;

    let mut package = super::write(&document).unwrap();
    let sheet_part = "xl/worksheets/wxele-sheet1.xml";
    let styles_part = "xl/styles.xml";
    let mut sheet = package.get(sheet_part).unwrap();
    let mut styles = package.get(styles_part).unwrap();
    let row = sheet
        .child_ns_mut("sheetData", NS)
        .unwrap()
        .child_ns_mut("row", NS)
        .unwrap();
    let mut cells = row.elements_mut();
    let ruby = cells.next().unwrap();
    let inline = ruby.child_ns_mut("is", NS).unwrap();
    let phonetic = inline.child_ns_mut("phoneticPr", NS).unwrap();
    let old_ruby_font = phonetic.attr("fontId").unwrap().parse().unwrap();
    let mut duplicate_ruby = stylesheet_record(&styles, "fonts", "font", old_ruby_font)
        .unwrap()
        .clone();
    duplicate_ruby.children.reverse();
    let ruby_font = super::append_item(&mut styles, "fonts", duplicate_ruby);
    assert_ne!(old_ruby_font, ruby_font);
    phonetic.set("fontId", &ruby_font.to_string());
    let run = inline.child_ns_mut("r", NS).unwrap();
    run.child_ns_mut("rPr", NS).unwrap().children.reverse();
    run
        .child_ns_mut("t", NS)
        .unwrap()
        .remove_attribute("xml:space");

    let neighbor = cells.next().unwrap();
    let style_id = neighbor.attr("s").unwrap().parse().unwrap();
    let mut duplicate_xf = stylesheet_record(&styles, "cellXfs", "xf", style_id)
        .unwrap()
        .clone();
    let old_font = duplicate_xf.attr("fontId").unwrap().parse().unwrap();
    let mut duplicate_font = stylesheet_record(&styles, "fonts", "font", old_font)
        .unwrap()
        .clone();
    duplicate_font.children.reverse();
    let new_font = super::append_item(&mut styles, "fonts", duplicate_font);
    assert_ne!(old_font, new_font);
    duplicate_xf.set("fontId", &new_font.to_string());
    let new_xf = super::append_item(&mut styles, "cellXfs", duplicate_xf);
    neighbor.set("s", &new_xf.to_string());
    drop(cells);
    package.put(sheet_part, &sheet);
    package.put(styles_part, &styles);

    let path =
        std::env::temp_dir().join(format!("wxele-duplicate-ruby-style-{}.xls", new_chart_id()));
    let mut prefixed = package.clone();
    let xml = std::str::from_utf8(&package.parts[sheet_part]).unwrap();
    let (_, worksheet) = xml.split_once("?>").unwrap();
    let worksheet = worksheet
        .replace('<', "<s:")
        .replace("<s:/", "</s:")
        .replacen("xmlns=", "xmlns:s=", 1);
    prefixed.parts.insert(sheet_part.into(), worksheet.into_bytes());
    for source in [package.clone(), prefixed] {
        super::super::save(&mut super::read(source).unwrap(), &path).unwrap();
        let reopened = super::super::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let Content::Sheets(sheets) = reopened.content else {
            unreachable!()
        };
        let cell = &sheets[0].cells["A1"];
        assert_eq!(cell.phonetic_runs.len(), 2);
        assert_eq!(cell.phonetic_font.as_ref().unwrap().size, 16.);
        assert_eq!(cell.rich_text_runs[0].color, Some([23, 63, 95]));
        assert_eq!(
            cell.rich_text_runs
                .iter()
                .map(|run| run.size)
                .collect::<Vec<_>>(),
            [Some(30.), Some(6.)]
        );
        assert!(sheets[0].cells["B1"].style.bold);
    }

    styles
        .child_ns_mut("fonts", NS)
        .unwrap()
        .elements_mut()
        .nth(new_font)
        .unwrap()
        .set("vendorData", "retain");
    package.put(styles_part, &styles);
    assert!(super::super::save(&mut super::read(package).unwrap(), &path).is_err());
    assert!(!path.exists());
}

#[test]
fn xls_conversion_preserves_compact_border_styles() {
    use crate::model::{CellBorder, Content, Document, Kind, new_chart_id};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].merges.push("A1:D3".into());
    let borders = &mut sheets[0].ensure_cell(1, 1).style.borders;
    borders.diagonal_down = true;
    borders.diagonal = Some(CellBorder {
        style: "thin".into(),
        color: [170, 0, 0],
    });
    let mut package = super::write(&doc).unwrap();
    let mut styles = super::default_workbook_styles(None);
    let borders = styles.child_ns_mut("borders", NS).unwrap();
    let mut border = borders.new_child("border").with("diagonalDown", "1");
    let mut line = border.new_child("diagonal").with("style", "thin");
    line.push(line.new_child("color").with("rgb", "FFAA0000"));
    border.push(line);
    borders.push(border);
    borders.set("count", "2");
    let formats = styles.child_ns_mut("cellXfs", NS).unwrap();
    let mut xf = formats.child_ns("xf", NS).unwrap().clone();
    xf.set("borderId", "1");
    xf.set("applyBorder", "1");
    formats.push(xf);
    formats.set("count", "2");
    let styles_part = "xl/styles.xml";
    package.put(styles_part, &styles);
    let path = std::env::temp_dir().join(format!("wxele-compact-border-{}.xls", new_chart_id()));
    super::super::save(&mut super::read(package.clone()).unwrap(), &path).unwrap();
    let reopened = super::super::open(&path);
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.unwrap().content else {
        unreachable!()
    };
    let borders = &sheets[0].cells["A1"].style.borders;
    assert!(borders.diagonal_down);
    assert_eq!(borders.diagonal.as_ref().unwrap().color, [170, 0, 0]);
    assert_eq!(sheets[0].merges, ["A1:D3"]);

    styles
        .child_ns_mut("borders", NS)
        .unwrap()
        .elements_mut()
        .nth(1)
        .unwrap()
        .set("outline", "0");
    package.put(styles_part, &styles);
    let error = super::super::save(&mut super::read(package).unwrap(), &path).unwrap_err();
    assert!(error.contains(styles_part), "{error}");
    assert!(!path.exists());
}

#[test]
fn xls_conversion_keeps_anonymous_inherited_cell_display_and_refuses_named_styles() {
    use crate::model::{Content, Document, Kind};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.widths.insert(1, 145.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "0.25".into();
    cell.style.number_format = "0.00%".into();
    cell.style.text_language = Some("ko-KR".into());
    cell.style.font_charset = Some(0x82);
    cell.style.horizontal = "right".into();
    cell.style.fill = Some([153, 153, 255]);
    doc.recalculate();
    let mut package = super::super::xlsx::write(&doc).unwrap();
    let sheet_part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let original_sheet = package.get(&sheet_part).unwrap();
    let index: usize = original_sheet
        .child_ns("sheetData", NS)
        .unwrap()
        .child_ns("row", NS)
        .unwrap()
        .child_ns("c", NS)
        .unwrap()
        .attr("s")
        .unwrap()
        .parse()
        .unwrap();
    let mut styles = package.get("xl/styles.xml").unwrap();
    let mut parent = stylesheet_record(&styles, "cellXfs", "xf", index)
        .unwrap()
        .clone();
    parent.remove_attribute("xfId");
    let fill: usize = parent.attr("fillId").unwrap().parse().unwrap();
    let fg = styles
        .child_ns_mut("fills", NS)
        .unwrap()
        .elements_mut()
        .nth(fill)
        .unwrap()
        .child_ns_mut("patternFill", NS)
        .unwrap()
        .child_ns_mut("fgColor", NS)
        .unwrap();
    fg.remove_attribute("rgb");
    fg.set("indexed", "24");
    fg.set("tint", "-0.5");
    let parents = styles.child_ns_mut("cellStyleXfs", NS).unwrap();
    let parent_index = parents.elements().count();
    parents.push(parent);
    parents.set("count", &parents.elements().count().to_string());
    let cell_xf = styles
        .child_ns_mut("cellXfs", NS)
        .unwrap()
        .elements_mut()
        .nth(index)
        .unwrap();
    *cell_xf = cell_xf
        .new_child("xf")
        .with("xfId", &parent_index.to_string());
    let mut colors = styles.new_child("colors");
    let mut indexed = colors.new_child("indexedColors");
    for index in 0..64 {
        let [r, g, b] = super::super::colors::indexed(index);
        indexed.push(
            indexed
                .new_child("rgbColor")
                .with("rgb", &format!("00{r:02X}{g:02X}{b:02X}")),
        );
    }
    colors.push(indexed);
    assert!(is_explicit_default_palette(&colors));
    let mut modified = colors.clone();
    modified
        .child_mut("indexedColors")
        .unwrap()
        .elements_mut()
        .nth(24)
        .unwrap()
        .set("rgb", "00FF0000");
    assert!(!is_explicit_default_palette(&modified));
    styles.push(colors);
    package.put("xl/styles.xml", &styles);

    let path = std::env::temp_dir().join(format!(
        "wxele-inherited-xf-{}.xls",
        crate::model::new_chart_id()
    ));
    let mut opened = super::read(package.clone()).unwrap();
    super::super::save(&mut opened, &path).unwrap();
    let reopened = super::super::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    assert_eq!(cell.display, "25.00%");
    assert_eq!(cell.style.horizontal, "right");
    assert_eq!(cell.style.fill, Some([0, 0, 204]));
    assert_eq!(cell.style.text_language.as_deref(), Some("ko-KR"));
    assert_eq!(cell.style.font_charset, Some(0x82));

    styles.remove_ns("colors", NS);
    styles.push(modified);
    package.put("xl/styles.xml", &styles);
    let mut custom = super::read(package.clone()).unwrap();
    super::super::save(&mut custom, &path).unwrap();
    let reopened = super::super::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(reopened.indexed_colors[24], [255, 0, 0]);
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cell(1, 1).unwrap().style.fill, Some([128, 0, 0]));

    let mut names = styles.new_child("cellStyles").with("count", "1");
    names.push(
        names
            .new_child("cellStyle")
            .with("name", "Forecast")
            .with("xfId", &parent_index.to_string()),
    );
    styles.push(names);
    package.put("xl/styles.xml", &styles);
    let mut named = super::read(package).unwrap();
    assert!(super::super::save(&mut named, &path).is_err());
    assert!(!path.exists());
}
