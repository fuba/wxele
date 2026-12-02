//! Evaluated chart-name bindings are transient. The original formulas remain
//! in the source part; rendering and cache generation use evaluated references.
use crate::{
    formats::{self, Element},
    model::*,
};
use ironcalc_base::{
    ChartReferenceValue,
    expressions::{
        lexer::{Lexer, LexerMode},
        token::TokenType,
    },
};
use std::collections::BTreeMap;

pub(crate) const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
pub(crate) const C15: &str = "http://schemas.microsoft.com/office/drawing/2012/chart";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Point {
    pub(crate) value: String,
    pub(crate) numeric: bool,
    pub(crate) error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Range { sheet: String, area: PrintArea },
    Scalar { value: String, numeric: bool },
    Array { points: Vec<Point>, vertical: bool },
    Error(String),
}
impl Value {
    pub(crate) fn formula(&self) -> Option<String> {
        match self {
            Self::Range { sheet, area } => Some(format!(
                "'{}'!{}",
                sheet.replace('\'', "''"),
                PrintRegion::Cells(*area).reference(true)
            )),
            Self::Error(error) => Some(error.clone()),
            Self::Scalar { .. } | Self::Array { .. } => None,
        }
    }

    pub(crate) fn literal_points(&self) -> Option<std::borrow::Cow<'_, [Point]>> {
        match self {
            Self::Scalar { value, numeric } => Some(std::borrow::Cow::Owned(vec![Point {
                value: value.clone(),
                numeric: *numeric,
                error: false,
            }])),
            Self::Array { points, .. } => Some(std::borrow::Cow::Borrowed(points)),
            _ => None,
        }
    }

    pub(crate) fn points_by_row(&self) -> Option<bool> {
        match self {
            Self::Range { area, .. } => Some(area.1 == area.3),
            Self::Array { vertical, .. } => Some(*vertical),
            Self::Scalar { .. } => Some(true),
            Self::Error(_) => None,
        }
    }
}
pub(crate) fn body(formula: &str) -> &str {
    let formula = formula.trim();
    formula.strip_prefix('=').unwrap_or(formula).trim()
}
pub(crate) fn candidate(formula: &str) -> Option<(Option<String>, String)> {
    let mut lexer = Lexer::new(
        body(formula),
        LexerMode::A1,
        ironcalc_base::locale::get_locale("en").ok()?,
        ironcalc_base::language::get_language("en").ok()?,
    );
    let value = match lexer.next_token() {
        TokenType::Ident(name) => (None, name),
        TokenType::QualifiedName { sheet, name } => (Some(sheet), name),
        _ => return None,
    };
    (lexer.next_token() == TokenType::EOF).then_some(value)
}
pub(crate) fn workbook_qualifier(qualifier: &str, aliases: &[String]) -> bool {
    aliases
        .iter()
        .filter(|alias| !alias.is_empty())
        .any(|alias| alias.to_lowercase() == qualifier.to_lowercase())
}
fn external_workbook_qualifier(qualifier: &str) -> bool {
    let qualifier = qualifier.to_ascii_lowercase();
    qualifier.contains(['[', ']'])
        || [
            "xls", "xlsx", "xlsm", "xlsb", "xlt", "xltx", "xltm", "xla", "xlam",
        ]
        .iter()
        .any(|extension| qualifier.ends_with(&format!(".{extension}")))
}
fn collect(root: &Element, output: &mut Vec<String>) {
    if root.local() == "f"
        && matches!(root.namespace_uri(), Some(C | C15))
        && root.elements().next().is_none()
        && candidate(&root.text()).is_some()
    {
        output.push(root.text());
    }
    for child in root.elements() {
        collect(child, output);
    }
}
pub(crate) fn has_named_formula(root: &Element) -> bool {
    (root.local() == "f"
        && matches!(root.namespace_uri(), Some(C | C15))
        && root.elements().next().is_none()
        && candidate(&root.text()).is_some())
        || root.elements().any(has_named_formula)
}
fn declarations(package: Option<&formats::Package>) -> Vec<(Option<usize>, String)> {
    package
        .and_then(|package| package.get("xl/workbook.xml").ok())
        .into_iter()
        .flat_map(|book| {
            book.child_ns(
                "definedNames",
                "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
            )
            .into_iter()
            .flat_map(Element::elements)
            .filter(|node| {
                node.namespace_uri()
                    == Some("http://schemas.openxmlformats.org/spreadsheetml/2006/main")
                    && node.local() == "definedName"
            })
            .filter_map(|node| {
                let name = node.attr("name")?.to_lowercase();
                let scope = match node.attr("localSheetId") {
                    Some(scope) => Some(scope.trim().parse::<usize>().ok()?),
                    None => None,
                };
                Some((scope, name))
            })
            .collect::<Vec<_>>()
        })
        .collect()
}

fn evaluate_name(
    calc: &mut ironcalc_base::Model<'_>,
    names: &[String],
    declarations: &[(Option<usize>, String)],
    aliases: &[String],
    index: usize,
    formula: &str,
) -> Option<Value> {
    let (qualifier, name) = candidate(formula)?;
    let global = qualifier.as_ref().is_some_and(|q| {
        q == "[0]"
            || (workbook_qualifier(q, aliases)
                && !names.iter().any(|name| sheet_names_match(name, q)))
    });
    if qualifier.as_ref().is_some_and(|q| {
        !global
            && !names.iter().any(|name| sheet_names_match(name, q))
            && external_workbook_qualifier(q)
    }) {
        return None;
    }
    let scope = if global {
        None
    } else {
        Some(
            qualifier
                .as_ref()
                .and_then(|q| names.iter().position(|sheet| sheet_names_match(sheet, q)))
                .unwrap_or(index),
        )
    };
    let lookup = |scope| {
        declarations
            .iter()
            .find(|(s, n)| *s == scope && *n == name.to_lowercase())
            .or_else(|| {
                declarations
                    .iter()
                    .find(|(s, n)| *s == scope && *n == format!("_xlnm.{}", name.to_lowercase()))
            })
    };
    if let Some((scope, declared)) = lookup(scope).or_else(|| lookup(None)) {
        let sheet_id = scope
            .and_then(|index| calc.workbook.worksheets.get(index))
            .map(|sheet| sheet.sheet_id);
        if !calc.workbook.defined_names.iter().any(|definition| {
            definition.name.to_lowercase() == *declared && definition.sheet_id == sheet_id
        }) {
            return None;
        }
    }
    let formula = if global { name.as_str() } else { body(formula) };
    Some(
        match calc.evaluate_chart_reference(formula, index as u32, global) {
            Some(ChartReferenceValue::Unsupported) => return None,
            Some(ChartReferenceValue::Range { left, right })
                if left.sheet == right.sheet
                    && left.row > 0
                    && left.column > 0
                    && right.row >= left.row
                    && right.column >= left.column
                    && right.row <= 1_048_576
                    && right.column <= 16_384 =>
            {
                if (right.row - left.row).max(right.column - left.column) >= 10_000 {
                    return None;
                }
                names
                    .get(left.sheet as usize)
                    .map(|sheet| Value::Range {
                        sheet: sheet.clone(),
                        area: (
                            left.row as u32,
                            left.column as u32,
                            right.row as u32,
                            right.column as u32,
                        ),
                    })
                    .unwrap_or_else(|| Value::Error("#REF!".into()))
            }
            Some(ChartReferenceValue::Number(value)) if value.is_finite() => Value::Scalar {
                value: value.to_string(),
                numeric: true,
            },
            Some(ChartReferenceValue::Text(value)) => Value::Scalar {
                value,
                numeric: false,
            },
            Some(ChartReferenceValue::Array(rows)) => {
                use ironcalc_base::expressions::parser::ArrayNode;
                let width = rows.first()?.len();
                if width == 0
                    || rows.iter().any(|row| row.len() != width)
                    || rows.len().checked_mul(width)? > 10_000
                    || (rows.len() != 1 && width != 1)
                {
                    return None;
                }
                Value::Array {
                    vertical: rows.len() > 1 || width == 1,
                    points: rows
                        .into_iter()
                        .flatten()
                        .map(|point| match point {
                            ArrayNode::Number(value) if value.is_finite() => Point {
                                value: value.to_string(),
                                numeric: true,
                                error: false,
                            },
                            ArrayNode::Number(_) => Point {
                                value: "#NUM!".into(),
                                numeric: false,
                                error: true,
                            },
                            ArrayNode::Boolean(value) => Point {
                                value: if value { "TRUE" } else { "FALSE" }.into(),
                                numeric: false,
                                error: false,
                            },
                            ArrayNode::String(value) => Point {
                                value,
                                numeric: false,
                                error: false,
                            },
                            ArrayNode::Error(error) => Point {
                                value: error.to_string(),
                                numeric: false,
                                error: true,
                            },
                            ArrayNode::Empty => Point {
                                value: String::new(),
                                numeric: false,
                                error: false,
                            },
                        })
                        .collect(),
                }
            }
            Some(ChartReferenceValue::Error(error)) => Value::Error(error),
            _ => Value::Error("#VALUE!".into()),
        },
    )
}

pub(crate) fn resolve_inputs(
    sheets: &[Sheet],
    calc: &mut ironcalc_base::Model<'_>,
    aliases: &[String],
    package: Option<&formats::Package>,
    owner: usize,
    input: &[String],
) -> BTreeMap<String, Value> {
    if owner >= sheets.len() {
        return BTreeMap::new();
    }
    let names: Vec<_> = sheets.iter().map(|sheet| sheet.name.clone()).collect();
    let declarations = declarations(package);
    input
        .iter()
        .filter_map(|formula| {
            evaluate_name(calc, &names, &declarations, aliases, owner, formula)
                .map(|value| (body(formula).to_string(), value))
        })
        .collect()
}

pub(crate) fn resolve(
    sheets: &mut [Sheet],
    calc: &mut ironcalc_base::Model<'_>,
    aliases: &[String],
    package: Option<&formats::Package>,
) -> Vec<String> {
    let mut warnings = std::collections::BTreeSet::new();
    let names: Vec<_> = sheets.iter().map(|s| s.name.clone()).collect();
    let declarations = declarations(package);
    let mut cache = BTreeMap::new();
    for (index, sheet) in sheets.iter_mut().enumerate() {
        for chart in sheet.charts.iter_mut().chain(
            sheet
                .grouped_charts
                .iter_mut()
                .map(|member| &mut member.chart),
        ) {
            chart.named_references.clear();
            chart.resolved_source_xml = None;
            chart.resolved_source_origin = None;
            let Some(source) = chart.source_xml.as_deref() else {
                continue;
            };
            let Ok(xml) = formats::xml_for_structural_edit(&String::from_utf8_lossy(source)) else {
                continue;
            };
            let mut formulas = Vec::new();
            collect(&xml, &mut formulas);
            formulas.extend(
                chart
                    .edits
                    .series
                    .values()
                    .filter_map(|edit| edit.source_ranges.as_ref())
                    .flatten()
                    .filter(|formula| candidate(formula).is_some())
                    .cloned(),
            );
            for formula in formulas {
                let key = (index, body(&formula).to_string());
                let value = cache
                    .entry(key)
                    .or_insert_with(|| {
                        evaluate_name(calc, &names, &declarations, aliases, index, &formula)
                    })
                    .clone();
                let Some(value) = value else {
                    warnings.insert(format!("グラフの名前参照: {} の {} は未対応の式または範囲のため、保存済みキャッシュを保持しています",sheet.name,formula));
                    continue;
                };
                chart.named_references.insert(body(&formula).into(), value);
            }
        }
    }
    // Resolve caches against immutable, fully calculated source worksheets.
    let mut updates = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        for (grouped, charts) in [
            (false, sheet.charts.iter().collect::<Vec<_>>()),
            (
                true,
                sheet
                    .grouped_charts
                    .iter()
                    .map(|member| &member.chart)
                    .collect(),
            ),
        ] {
            for (position, chart) in charts.into_iter().enumerate() {
                if chart.named_references.is_empty() {
                    continue;
                }
                let Some(source) = chart.source_xml.as_deref() else {
                    continue;
                };
                if let Ok(mut xml) =
                    formats::xml_for_structural_edit(&String::from_utf8_lossy(source))
                {
                    formats::charts::refresh_named_references(
                        &mut xml,
                        &chart.named_references,
                        sheets,
                        true,
                    );
                    let xml = std::sync::Arc::new(xml.bytes());
                    let sources = if grouped {
                        let mut resolved = chart.clone();
                        resolved.resolved_source_xml = Some(xml.clone());
                        resolved.resolved_source_origin = resolved.source_xml.clone();
                        Some(formats::charts::grouped_named_chart_series_sources(
                            &resolved, sheet,
                        ))
                    } else {
                        None
                    };
                    updates.push((index, grouped, position, xml, sources));
                }
            }
        }
    }
    for (index, grouped, position, xml, sources) in updates {
        let date_system = sheets[index].date_system;
        let chart = if grouped {
            &mut sheets[index].grouped_charts[position].chart
        } else {
            &mut sheets[index].charts[position]
        };
        chart.resolved_source_xml = Some(xml);
        chart.resolved_source_origin = chart.source_xml.clone();
        if let Some(xml) = chart.resolved_source_xml.as_deref().and_then(|bytes| {
            formats::xml_for_structural_edit(&String::from_utf8_lossy(bytes)).ok()
        }) {
            formats::charts::sync_named_metadata(chart, &xml, date_system);
        }
        if let Some(sources) = sources {
            let member = &mut sheets[index].grouped_charts[position];
            member.series_sources.resize_with(sources.len(), || None);
            for (index, source) in sources.into_iter().enumerate() {
                if source.is_none()
                    && formats::charts::chart_series_range_pending(&member.chart, index)
                {
                    continue;
                }
                member.series_sources[index] = source;
            }
        }
    }
    warnings.into_iter().collect()
}
impl Chart {
    pub(crate) fn render_source_xml(&self) -> Option<&[u8]> {
        if !self.named_source_current() {
            return self.source_xml.as_deref().map(Vec::as_slice);
        }
        self.resolved_source_xml
            .as_deref()
            .or(self.source_xml.as_deref())
            .map(Vec::as_slice)
    }
    pub(crate) fn named_source_current(&self) -> bool {
        self.source_xml
            .as_ref()
            .zip(self.resolved_source_origin.as_ref())
            .is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b))
    }
    pub(crate) fn resolved_reference(&self, formula: &str) -> Option<&Value> {
        self.named_references.get(body(formula))
    }
}

pub(crate) fn relocate_workbook_names(
    package: &mut formats::Package,
    sheets: &[Sheet],
    aliases: &[String],
    filename: &str,
) -> crate::Result<()> {
    if aliases
        .iter()
        .all(|alias| alias.is_empty() || alias == filename)
    {
        return Ok(());
    }
    let mut parts: std::collections::BTreeSet<_> = sheets
        .iter()
        .flat_map(|s| {
            s.charts
                .iter()
                .chain(s.grouped_charts.iter().map(|m| &m.chart))
        })
        .filter_map(|c| c.source_part.clone())
        .collect();
    parts.extend(spreadsheet_parts(sheets, package)?);
    let names: Vec<_> = sheets.iter().map(|s| s.name.as_str()).collect();
    for part in parts {
        let mut xml = package.get(&part)?;
        if relocate_xml(&mut xml, aliases, &names, filename)? {
            package.put(&part, &xml);
        }
    }
    Ok(())
}

fn spreadsheet_parts(
    sheets: &[Sheet],
    package: &formats::Package,
) -> crate::Result<std::collections::BTreeSet<String>> {
    let mut parts: std::collections::BTreeSet<_> = std::iter::once("xl/workbook.xml".to_owned())
        .chain(sheets.iter().filter_map(|sheet| sheet.source_part.clone()))
        .filter(|part| package.parts.contains_key(part))
        .collect();
    for sheet in sheets {
        let Some(owner) = sheet.source_part.as_deref() else {
            continue;
        };
        let rels = formats::relpath(owner);
        if !package.parts.contains_key(&rels) {
            continue;
        }
        let rels = package.get(&rels)?;
        for rel in rels.elements().filter(|rel| {
            rel.namespace_uri()
                == Some("http://schemas.openxmlformats.org/package/2006/relationships")
                && rel.local() == "Relationship"
                && rel
                    .attr("Type")
                    .is_some_and(|kind| kind.ends_with("/table"))
                && rel.attr("TargetMode") != Some("External")
        }) {
            let part =
                formats::resolve_part(owner, rel.attr("Target").ok_or("表の参照先がありません")?)?;
            if !package.parts.contains_key(&part) {
                return Err("表の参照先がありません".into());
            }
            parts.insert(part);
        }
    }
    Ok(parts)
}

fn relocated_reference(
    formula: &str,
    aliases: &[String],
    sheets: &[&str],
    filename: &str,
) -> crate::Result<Option<String>> {
    if !formula.contains('!')
        || aliases
            .iter()
            .all(|alias| alias.is_empty() || alias == filename)
    {
        return Ok(None);
    }
    let mut lexer = Lexer::new(
        formula,
        LexerMode::A1,
        ironcalc_base::locale::get_locale("en").map_err(|_| "数式の言語設定がありません")?,
        ironcalc_base::language::get_language("en").map_err(|_| "数式の言語設定がありません")?,
    );
    let chars: Vec<_> = formula.chars().collect();
    let mut replacements = Vec::new();
    let mut unsupported = false;
    let new_qualifier = if sheets
        .iter()
        .any(|sheet| sheet_names_match(sheet, filename))
    {
        "[0]".to_owned()
    } else {
        format!("'{}'", filename.replace('\'', "''"))
    };
    loop {
        let before = lexer.get_position() as usize;
        let token = lexer.next_token();
        let end = lexer.get_position() as usize;
        if token == TokenType::EOF {
            break;
        }
        if matches!(&token, TokenType::Illegal(_)) {
            unsupported = true;
        }
        if let TokenType::QualifiedName {
            sheet: qualifier,
            name,
        } = token
            && workbook_qualifier(&qualifier, aliases)
            && !sheets
                .iter()
                .any(|sheet| sheet_names_match(sheet, &qualifier))
            && qualifier != filename
        {
            let start = before
                + chars[before..end]
                    .iter()
                    .take_while(|ch| ch.is_whitespace())
                    .count();
            replacements.push((start, end, format!("{new_qualifier}!{name}")));
        }
        if end <= before {
            unsupported = true;
            break;
        }
    }
    if replacements.is_empty() {
        return Ok(None);
    }
    if unsupported {
        return Err("未対応の数式内のブック参照を保持するため保存を中止しました".into());
    }
    let mut result = String::new();
    let mut previous = 0;
    for (start, end, replacement) in replacements {
        result.extend(chars[previous..start].iter());
        result.push_str(&replacement);
        previous = end;
    }
    result.extend(chars[previous..].iter());
    Ok(Some(result))
}

fn relocate_xml(
    root: &mut Element,
    aliases: &[String],
    sheets: &[&str],
    filename: &str,
) -> crate::Result<bool> {
    let mut changed = false;
    let chart_formula = root.local() == "f" && matches!(root.namespace_uri(), Some(C | C15));
    let sheet_formula = root.namespace_uri()
        == Some("http://schemas.openxmlformats.org/spreadsheetml/2006/main")
        && matches!(
            root.local(),
            "definedName"
                | "f"
                | "formula"
                | "formula1"
                | "formula2"
                | "calculatedColumnFormula"
                | "totalsRowFormula"
        );
    let sheet_formula = sheet_formula
        || (root.local() == "f"
            && root.namespace_uri() == Some("http://schemas.microsoft.com/office/excel/2006/main"));
    if (chart_formula || sheet_formula)
        && let Some(formula) = relocated_reference(&root.text(), aliases, sheets, filename)?
    {
        if root.elements().next().is_some() {
            return Err("グラフ数式内の未知要素を保持するため保存を中止しました".into());
        }
        root.children
            .retain(|child| !matches!(child, formats::Node::Text(_)));
        root.children.push(formats::Node::Text(formula));
        changed = true;
    }
    if root.local() == "cfvo"
        && root.namespace_uri() == Some("http://schemas.openxmlformats.org/spreadsheetml/2006/main")
        && root.attr("type") == Some("formula")
        && let Some(value) = root.attr("val").map(str::to_owned)
        && let Some(value) = relocated_reference(&value, aliases, sheets, filename)?
    {
        root.set("val", &value);
        changed = true;
    }
    for child in root.elements_mut() {
        changed |= relocate_xml(child, aliases, sheets, filename)?;
    }
    Ok(changed)
}

fn relocate_metadata(
    rules: &mut [ConditionalRule],
    extended: &mut Option<String>,
    print: &mut PrintSettings,
    aliases: &[String],
    names: &[&str],
    filename: &str,
) -> crate::Result<()> {
    let replace = |value: &mut String| -> crate::Result<()> {
        if let Some(next) = relocated_reference(value, aliases, names, filename)? {
            *value = next;
        }
        Ok(())
    };
    let xml = |value: &mut Option<String>| -> crate::Result<()> {
        if let Some(value) = value {
            let mut root = formats::xml_for_structural_edit(value)?;
            if relocate_xml(&mut root, aliases, names, filename)? {
                *value = String::from_utf8(root.bytes()).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    };
    let threshold = |value: &mut ConditionalThreshold| -> crate::Result<()> {
        if value.kind == "formula" {
            replace(&mut value.value)?;
        }
        Ok(())
    };
    for rule in rules {
        for value in &mut rule.formulas {
            replace(value)?;
        }
        for scale in rule
            .color_scale
            .iter_mut()
            .chain(rule.original_color_scale.iter_mut())
        {
            for value in &mut scale.thresholds {
                threshold(value)?;
            }
        }
        for bar in rule
            .data_bar
            .iter_mut()
            .chain(rule.original_data_bar.iter_mut())
            .chain(
                rule.extended_data_bar
                    .iter_mut()
                    .map(|value| &mut value.bar),
            )
        {
            threshold(&mut bar.minimum)?;
            threshold(&mut bar.maximum)?;
        }
        xml(&mut rule.source_rule)?;
        xml(&mut rule.source_group)?;
    }
    xml(extended)?;
    replace(&mut print.range)?;
    replace(&mut print.repeat_rows)?;
    replace(&mut print.repeat_columns)?;
    for value in print
        .print_title_formula
        .iter_mut()
        .chain(print.unsupported_legacy_print_range.iter_mut())
        .chain(print.unsupported_print_titles.iter_mut())
    {
        replace(value)?;
    }
    Ok(())
}

/// Rebase only reference fields in a history snapshot, leaving pending edits and
/// literal titles intact. Stage all XML changes before modifying the snapshot.
pub(crate) fn relocate_history(
    content: &mut Content,
    package: &mut Option<std::sync::Arc<formats::Package>>,
    aliases: &[String],
    filename: &str,
) -> crate::Result<()> {
    if aliases
        .iter()
        .all(|alias| alias.is_empty() || alias == filename)
    {
        return Ok(());
    }
    let Content::Sheets(sheets) = content else {
        return Ok(());
    };
    let names: Vec<_> = sheets.iter().map(|s| s.name.as_str()).collect();
    let mut updates = Vec::new();
    let mut parts = std::collections::BTreeSet::new();
    let mut package_updates = Vec::new();
    let mut metadata_updates = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let mut rules = sheet.conditional_rules.clone();
        let mut extended = sheet.extended_conditional_xml.clone();
        let mut print = sheet.print.clone();
        relocate_metadata(
            &mut rules,
            &mut extended,
            &mut print,
            aliases,
            &names,
            filename,
        )?;
        metadata_updates.push((index, rules, extended, print));
    }
    let mut cell_updates = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        for (address, cell) in &sheet.cells {
            let input = if cell.input.starts_with('=') {
                relocated_reference(&cell.input, aliases, &names, filename)?
            } else {
                None
            };
            let original = cell
                .original_input
                .as_deref()
                .filter(|input| input.starts_with('='))
                .map(|input| relocated_reference(input, aliases, &names, filename))
                .transpose()?
                .flatten();
            if input.is_some() || original.is_some() {
                let mut next = cell.clone();
                if let Some(input) = input {
                    next.input = input;
                }
                if let Some(original) = original {
                    next.original_input = Some(original);
                }
                cell_updates.push((index, address.clone(), next));
            }
        }
    }
    if let Some(package) = package.as_deref() {
        for part in spreadsheet_parts(sheets, package)? {
            let mut xml = package.get(&part)?;
            if relocate_xml(&mut xml, aliases, &names, filename)? {
                package_updates.push((part, xml));
            }
        }
    }

    for (sheet_index, sheet) in sheets.iter().enumerate() {
        for (grouped, charts) in [
            (false, sheet.charts.iter().collect::<Vec<_>>()),
            (
                true,
                sheet.grouped_charts.iter().map(|g| &g.chart).collect(),
            ),
        ] {
            for (chart_index, chart) in charts.into_iter().enumerate() {
                let mut next = chart.clone();
                let replace = |value: &mut String| -> crate::Result<()> {
                    if let Some(replacement) =
                        relocated_reference(value, aliases, &names, filename)?
                    {
                        *value = replacement;
                    }
                    Ok(())
                };
                let optional = |value: &mut Option<String>| -> crate::Result<()> {
                    if let Some(value) = value {
                        replace(value)?;
                    }
                    Ok(())
                };
                let labels = |labels: &mut PieLabels| -> crate::Result<()> {
                    optional(&mut labels.default.custom_text_reference)?;
                    for point in labels.points.values_mut() {
                        optional(&mut point.custom_text_reference)?;
                    }
                    Ok(())
                };
                let axis = |axis: &mut ChartAxisDisplay| -> crate::Result<()> {
                    optional(&mut axis.title_reference)?;
                    if let Some(label) = &mut axis.display_unit_label {
                        optional(&mut label.reference)?;
                    }
                    Ok(())
                };
                let series = |series: &mut ChartSeries| -> crate::Result<()> {
                    optional(&mut series.name_cell)?;
                    optional(&mut series.range)?;
                    if let Some(value) = &mut series.data_labels {
                        labels(value)?;
                    }
                    Ok(())
                };
                replace(&mut next.range)?;
                optional(&mut next.title_reference)?;
                optional(&mut next.category_labels.title_reference)?;
                axis(&mut next.axis_display)?;
                if let Some(value) = &mut next.scatter_x_display {
                    axis(value)?;
                }
                for value in &mut next.series {
                    series(value)?;
                }
                for value in &mut next.shared_axis_series {
                    series(&mut value.series)?;
                    if let Some(value) = &mut value.secondary_axis {
                        axis(&mut value.display)?;
                    }
                }
                optional(&mut next.pie.series_name_cell)?;
                labels(&mut next.pie.labels)?;
                for ring in &mut next.pie.doughnut_rings {
                    optional(&mut ring.name_cell)?;
                    optional(&mut ring.range)?;
                    labels(&mut ring.labels)?;
                }
                for edit in next.edits.series.values_mut() {
                    if let Some(ranges) = &mut edit.source_ranges {
                        for range in ranges {
                            replace(range)?;
                        }
                    }
                }
                if let Some(source) = &chart.source_xml {
                    let mut xml =
                        formats::xml_for_structural_edit(&String::from_utf8_lossy(source))?;
                    if relocate_xml(&mut xml, aliases, &names, filename)? {
                        next.source_xml = Some(std::sync::Arc::new(xml.bytes()));
                    }
                }
                next.named_references.clear();
                next.resolved_source_xml = None;
                next.resolved_source_origin = None;
                if let Some(part) = chart.source_part.as_deref()
                    && parts.insert(part.to_string())
                    && let Some(package) = package.as_deref()
                    && package.parts.contains_key(part)
                {
                    let mut xml = package.get(part)?;
                    if relocate_xml(&mut xml, aliases, &names, filename)? {
                        package_updates.push((part.to_string(), xml));
                    }
                }
                updates.push((sheet_index, grouped, chart_index, next));
            }
        }
    }
    for (index, rules, extended, print) in metadata_updates {
        sheets[index].conditional_rules = rules;
        sheets[index].extended_conditional_xml = extended;
        sheets[index].print = print;
    }
    for (index, address, cell) in cell_updates {
        sheets[index].cells.insert(address, cell);
    }
    for (index, grouped, chart_index, chart) in updates {
        if grouped {
            sheets[index].grouped_charts[chart_index].chart = chart;
        } else {
            sheets[index].charts[chart_index] = chart;
        }
    }
    if !package_updates.is_empty()
        && let Some(package) = package
    {
        let package = std::sync::Arc::make_mut(package);
        for (part, xml) in package_updates {
            package.put(&part, &xml);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn linear_array_names_obey_point_limits_and_leave_the_document_unchanged() {
        use crate::defined_names::{self, Entry, Key};
        let mut doc = Document::new(Kind::Spreadsheet);
        for (name, count) in [("上限配列", 10_000), ("超過配列", 10_001)] {
            defined_names::apply(
                &mut doc,
                None,
                Entry {
                    key: Key {
                        name: name.into(),
                        scope: None,
                    },
                    formula: Some(format!("{{{}}}", vec!["1"; count].join(","))),
                    hidden: false,
                },
            )
            .unwrap();
        }
        let before = serde_json::to_value(&doc).unwrap();
        let bindings = doc.chart_input_bindings(0, &["上限配列".into(), "超過配列".into()]);
        let Value::Array { points, .. } = bindings.get("上限配列").unwrap() else {
            panic!()
        };
        assert_eq!(points.len(), 10_000);
        assert_eq!(bindings["上限配列"].points_by_row(), Some(false));
        assert!(
            points
                .iter()
                .all(|point| point.numeric && point.value == "1")
        );
        assert!(!bindings.contains_key("超過配列"));
        assert_eq!(serde_json::to_value(&doc).unwrap(), before);
    }

    #[test]
    fn rectangle_column_names_keep_global_scope_dynamic_rows_and_save_as() {
        use crate::defined_names::{self, Entry, Key};
        let mut doc = Document::new(Kind::Spreadsheet);
        doc.title = "元'帳.xlsx".into();
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].name = "日本'語".into();
        for (row, col, value) in [
            (1, 1, "東京"),
            (2, 1, "大阪"),
            (1, 2, "3"),
            (2, 2, "4"),
            (1, 4, "2"),
        ] {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        for (scope, formula) in [
            (None, "OFFSET('日本''語'!$A$1,0,0,'日本''語'!$D$1,2)"),
            (Some(0), "'日本''語'!$D$1:$E$2"),
        ] {
            defined_names::apply(
                &mut doc,
                None,
                Entry {
                    key: Key {
                        name: "表".into(),
                        scope,
                    },
                    formula: Some(formula.into()),
                    hidden: false,
                },
            )
            .unwrap();
        }
        let refs = defined_names::project_chart_columns(&mut doc, 0, "'元''帳.xlsx'!表").unwrap();
        assert_eq!(refs.len(), 2);
        let bindings = doc.chart_input_bindings(0, &refs);
        assert_eq!(
            bindings.get(&refs[1]),
            Some(&Value::Range {
                sheet: "日本'語".into(),
                area: (1, 2, 2, 2)
            })
        );
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 4).input = "1".into();
        let bindings = doc.chart_input_bindings(0, &refs);
        assert_eq!(
            bindings.get(&refs[1]),
            Some(&Value::Range {
                sheet: "日本'語".into(),
                area: (1, 2, 1, 2)
            })
        );
        defined_names::apply(
            &mut doc,
            Some(&Key {
                name: "表".into(),
                scope: None,
            }),
            Entry {
                key: Key {
                    name: "改名した表".into(),
                    scope: None,
                },
                formula: Some("OFFSET('日本''語'!$A$1,0,0,'日本''語'!$D$1,2)".into()),
                hidden: false,
            },
        )
        .unwrap();
        let path = std::env::temp_dir().join(format!(
            "wxele-projection-{}.xlsx",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        let bindings = reopened.chart_input_bindings(0, &refs);
        assert_eq!(
            bindings.get(&refs[1]),
            Some(&Value::Range {
                sheet: "日本'語".into(),
                area: (1, 2, 1, 2)
            })
        );
        let entries = defined_names::list(&reopened).unwrap();
        let helpers: Vec<_> = entries.iter().filter(|entry| entry.hidden).collect();
        assert_eq!(helpers.len(), 2);
        assert!(helpers.iter().all(|entry| entry.key.scope == Some(0)
            && entry.formula.as_ref().unwrap().contains("改名した表")
            && !entry.formula.as_ref().unwrap().contains("元''帳.xlsx")));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn rectangle_projection_reuses_names_across_width_changes_and_reopening() {
        use crate::defined_names::{self, Entry, Key};
        let mut doc = Document::new(Kind::Spreadsheet);
        let key = Key {
            name: "表".into(),
            scope: None,
        };
        defined_names::apply(
            &mut doc,
            None,
            Entry {
                key: key.clone(),
                formula: Some("Sheet1!$A$1:$C$2".into()),
                hidden: false,
            },
        )
        .unwrap();
        let first = defined_names::project_chart_columns(&mut doc, 0, "表").unwrap();
        for width in ["E", "B", "C", "E"] {
            defined_names::apply(
                &mut doc,
                Some(&key),
                Entry {
                    key: key.clone(),
                    formula: Some(format!("Sheet1!$A$1:${width}$2")),
                    hidden: false,
                },
            )
            .unwrap();
            let refs = defined_names::project_chart_columns(&mut doc, 0, "表").unwrap();
            assert_eq!(refs[0], first[0]);
            assert_eq!(refs[1], first[1]);
            assert_eq!(
                defined_names::list(&doc)
                    .unwrap()
                    .iter()
                    .filter(|entry| entry.hidden)
                    .count(),
                5
            );
        }
        let path = std::env::temp_dir().join(format!(
            "wxele-reused-projection-{}.xlsx",
            std::process::id()
        ));
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        let before = serde_json::to_vec(&reopened).unwrap();
        let package = reopened.package.clone().unwrap();
        let refs = defined_names::project_chart_columns(&mut reopened, 0, "表").unwrap();
        assert_eq!(&refs[..3], &first);
        assert_eq!(serde_json::to_vec(&reopened).unwrap(), before);
        assert!(std::sync::Arc::ptr_eq(
            &package,
            reopened.package.as_ref().unwrap()
        ));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn projection_reuse_preserves_conflicting_names_and_other_scopes() {
        use crate::defined_names::{self, Entry, Key};
        let mut doc = Document::new(Kind::Spreadsheet);
        for (name, scope, formula, hidden) in [
            ("表", None, "Sheet1!$A$1:$B$2", false),
            ("_wxele_chart_0_1", Some(0), "INDEX(表,0,2)", true),
            ("_wxele_chart_1_1", None, "INDEX(表,0,1)", true),
            ("_wxele_chart_2_1", Some(0), "INDEX(表,0,1)", false),
        ] {
            defined_names::apply(
                &mut doc,
                None,
                Entry {
                    key: Key {
                        name: name.into(),
                        scope,
                    },
                    formula: Some(formula.into()),
                    hidden,
                },
            )
            .unwrap();
        }
        let original = defined_names::list(&doc).unwrap();
        let refs = defined_names::project_chart_columns(&mut doc, 0, "表").unwrap();
        assert!(refs[0].ends_with("!_wxele_chart_3_1"));
        let after = defined_names::list(&doc).unwrap();
        for entry in original {
            let current = after
                .iter()
                .find(|candidate| candidate.key == entry.key)
                .unwrap();
            assert_eq!(current.formula, entry.formula);
            assert_eq!(current.hidden, entry.hidden);
        }
        let second = defined_names::project_chart_columns(&mut doc, 0, "表").unwrap();
        assert_eq!(refs, second);
        assert_eq!(defined_names::list(&doc).unwrap().len(), after.len());
    }

    #[test]
    fn invalid_rectangle_projection_leaves_document_and_package_unchanged() {
        use crate::defined_names::{self, Entry, Key};
        let mut doc = Document::new(Kind::Spreadsheet);
        defined_names::apply(
            &mut doc,
            None,
            Entry {
                key: Key {
                    name: "定数".into(),
                    scope: None,
                },
                formula: Some("42".into()),
                hidden: false,
            },
        )
        .unwrap();
        for (owner, input) in [(0, "定数"), (0, "未定義"), (0, "A1:B2"), (20, "定数")] {
            let before = serde_json::to_vec(&doc).unwrap();
            let package = doc.package.clone().unwrap();
            assert!(defined_names::project_chart_columns(&mut doc, owner, input).is_err());
            assert_eq!(serde_json::to_vec(&doc).unwrap(), before);
            assert!(std::sync::Arc::ptr_eq(
                &package,
                doc.package.as_ref().unwrap()
            ));
        }
    }

    #[test]
    fn save_as_relocates_only_package_table_relationships() {
        let mut sheet = Sheet::new("Sheet1");
        sheet.source_part = Some("xl/worksheets/sheet1.xml".into());
        let mut content = Content::Sheets(vec![sheet]);
        let mut raw = formats::Package::default();
        raw.put("xl/worksheets/_rels/sheet1.xml.rels", &formats::xml_for_structural_edit(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships" xmlns:e="urn:extension"><Relationship Id="real" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/><e:Relationship Type="urn:extension/table" Target="../tables/extension.xml"/><e:Relationship Type="urn:extension/table" Target="../missing.xml"/><Other Type="urn:extension/table" Target="../tables/extension.xml"/><Relationship Id="external" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="https://example.invalid/table.xml" TargetMode="External"/></Relationships>"#).unwrap());
        let table = formats::xml_for_structural_edit(r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><tableColumns><tableColumn><calculatedColumnFormula>SUM('元.xlsx'!値)</calculatedColumnFormula></tableColumn></tableColumns></table>"#).unwrap();
        raw.put("xl/tables/table1.xml", &table);
        raw.put("xl/tables/extension.xml", &table);
        let original_extension = raw.parts["xl/tables/extension.xml"].clone();
        let mut package = Some(std::sync::Arc::new(raw));
        relocate_history(&mut content, &mut package, &["元.xlsx".into()], "新.xlsx").unwrap();
        let package = package.unwrap();
        assert_eq!(package.parts["xl/tables/extension.xml"], original_extension);
        assert!(
            String::from_utf8(package.get("xl/tables/table1.xml").unwrap().bytes())
                .unwrap()
                .contains("新.xlsx")
        );
    }

    #[test]
    fn relocation_changes_only_workbook_name_tokens_inside_nested_formulas() {
        let source = "=SUM( '旧''帳.xlsx'!値, 'Sheet1'!値, \"旧'帳.xlsx!値\", '外部.xlsx'!値 )";
        let expected = "=SUM( '新しい.xlsx'!値, 'Sheet1'!値, \"旧'帳.xlsx!値\", '外部.xlsx'!値 )";
        assert_eq!(
            relocated_reference(source, &["旧'帳.xlsx".into()], &["Sheet1"], "新しい.xlsx")
                .unwrap(),
            Some(expected.into())
        );
        assert_eq!(
            relocated_reference(
                "INDEX('元.xlsx'!表,0,2)",
                &["元.xlsx".into()],
                &["Sheet1"],
                "次.xlsx"
            )
            .unwrap(),
            Some("INDEX('次.xlsx'!表,0,2)".into())
        );
        assert_eq!(
            relocated_reference(
                "SUM('元.xlsx'!表)",
                &["元.xlsx".into()],
                &["衝突.xlsx"],
                "衝突.xlsx"
            )
            .unwrap(),
            Some("SUM([0]!表)".into())
        );
    }
    #[test]
    fn history_relocation_updates_cell_formulas_original_inputs_and_definitions() {
        let mut sheet = Sheet::new("Sheet1");
        let original = "=SUM('元.xlsx'!値)";
        let cell = sheet.ensure_cell(1, 1);
        cell.input = original.into();
        cell.original_input = Some(original.into());
        sheet.ensure_cell(2, 1).input = "説明 '元.xlsx'!値".into();
        sheet.conditional_rules.push(ConditionalRule {
            formulas:vec!["SUM('元.xlsx'!値)>0".into()],
            source_rule:Some(r#"<cfRule xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><colorScale><cfvo type="formula" val="SUM('元.xlsx'!値)"/></colorScale></cfRule>"#.into()),
            ..Default::default()
        });
        sheet.print.range = "'元.xlsx'!表".into();
        let mut content = Content::Sheets(vec![sheet]);
        let mut raw = formats::Package::default();
        let book=formats::xml_for_structural_edit(r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><definedNames><definedName name="表">INDEX('元.xlsx'!値,0,1)</definedName></definedNames></workbook>"#).unwrap();
        raw.put("xl/workbook.xml", &book);
        let mut package = Some(std::sync::Arc::new(raw));
        relocate_history(&mut content, &mut package, &["元.xlsx".into()], "新.xlsx").unwrap();
        let Content::Sheets(sheets) = &content else {
            panic!()
        };
        assert_eq!(sheets[0].cell(1, 1).unwrap().input, "=SUM('新.xlsx'!値)");
        assert_eq!(
            sheets[0].cell(1, 1).unwrap().original_input.as_deref(),
            Some("=SUM('新.xlsx'!値)")
        );
        assert_eq!(sheets[0].cell(2, 1).unwrap().input, "説明 '元.xlsx'!値");
        assert_eq!(
            sheets[0].conditional_rules[0].formulas[0],
            "SUM('新.xlsx'!値)>0"
        );
        assert!(
            sheets[0].conditional_rules[0]
                .source_rule
                .as_ref()
                .unwrap()
                .contains("新.xlsx")
        );
        assert_eq!(sheets[0].print.range, "'新.xlsx'!表");
        assert!(
            String::from_utf8(package.unwrap().get("xl/workbook.xml").unwrap().bytes())
                .unwrap()
                .contains("新.xlsx")
        );
    }
    #[test]
    fn unknown_definition_children_leave_history_cells_and_package_unchanged() {
        let mut sheet = Sheet::new("Sheet1");
        sheet.ensure_cell(1, 1).input = "=SUM('元.xlsx'!値)".into();
        let mut content = Content::Sheets(vec![sheet]);
        let before = serde_json::to_vec(&content).unwrap();
        let mut raw = formats::Package::default();
        raw.put("xl/workbook.xml",&formats::xml_for_structural_edit(r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:e="urn:keep"><definedNames><definedName name="表">INDEX('元.xlsx'!値,0,1)<e:keep/></definedName></definedNames></workbook>"#).unwrap());
        let original = std::sync::Arc::new(raw);
        let mut package = Some(original.clone());
        assert!(
            relocate_history(&mut content, &mut package, &["元.xlsx".into()], "新.xlsx").is_err()
        );
        assert_eq!(before, serde_json::to_vec(&content).unwrap());
        assert!(std::sync::Arc::ptr_eq(&original, package.as_ref().unwrap()));
    }

    #[test]
    fn nested_workbook_name_references_keep_global_scope_and_worksheet_precedence() {
        let mut doc = Document::new(Kind::Spreadsheet);
        doc.title = "本体'別名.xlsx".into();
        doc.path = Some(std::path::PathBuf::from("本体.xlsx"));
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets.push(Sheet::new("本体.xlsx"));
        for (row, col, input) in [
            (1, 1, "7"),
            (1, 2, "9"),
            (1, 4, "=SUM('本体''別名.xlsx'!値)"),
            (2, 4, "=SUM('本体.xlsx'!値)"),
            (3, 4, "=SUM('外部.xlsx'!値)"),
            (4, 4, "=SUM('本体''別名.xlsx'!未定義)"),
            (5, 4, "=SHEET('本体''別名.xlsx'!値)"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        for (scope, formula) in [
            (None, "Sheet1!$A$1"),
            (Some(0), "Sheet1!$B$1"),
            (Some(1), "Sheet1!$B$1"),
        ] {
            crate::defined_names::apply(
                &mut doc,
                None,
                crate::defined_names::Entry {
                    key: crate::defined_names::Key {
                        name: "値".into(),
                        scope,
                    },
                    formula: Some(formula.into()),
                    hidden: false,
                },
            )
            .unwrap();
        }
        for (name, formula) in [
            ("動的値", "OFFSET(Sheet1!$A$1,0,0,1,2)"),
            ("切出", "INDEX('本体''別名.xlsx'!動的値,1,2)"),
        ] {
            crate::defined_names::apply(
                &mut doc,
                None,
                crate::defined_names::Entry {
                    key: crate::defined_names::Key {
                        name: name.into(),
                        scope: None,
                    },
                    formula: Some(formula.into()),
                    hidden: false,
                },
            )
            .unwrap();
        }
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].ensure_cell(6, 4).input = "=SHEET('本体''別名.xlsx'!動的値)".into();
        sheets[0].ensure_cell(7, 4).input = "=SHEET('本体''別名.xlsx'!切出)".into();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        for (row, value) in [
            (1, "7"),
            (2, "9"),
            (3, "#REF!"),
            (4, "#NAME?"),
            (5, "1"),
            (6, "1"),
            (7, "1"),
        ] {
            assert_eq!(sheets[0].cell(row, 4).unwrap().value, value, "row {row}");
        }
    }

    #[test]
    fn index_names_keep_single_cell_references_and_value_formulas_still_calculate() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        for (row, col, input) in [
            (1, 1, "日本語"),
            (1, 2, "7"),
            (2, 1, "中文"),
            (2, 2, "9"),
            (1, 4, "=INDEX(B1,1,1)"),
            (2, 4, "=COLUMN(INDEX(A1:B2,1,2))"),
            (3, 4, "=ROWS(INDEX(B1,0,0))"),
        ] {
            sheets[0].ensure_cell(row, col).input = input.into();
        }
        for (name, formula) in [
            ("表", "Sheet1!$A$1:$B$2"),
            ("一点", "INDEX(表,1,2)"),
            ("直接一点", "INDEX(Sheet1!$B$1,0,0)"),
            ("一行", "INDEX(表,1,0)"),
            ("一列", "INDEX(表,0,2)"),
            ("範囲外", "INDEX(表,3,1)"),
            ("定数", "7"),
        ] {
            crate::defined_names::apply(
                &mut doc,
                None,
                crate::defined_names::Entry {
                    key: crate::defined_names::Key {
                        name: name.into(),
                        scope: None,
                    },
                    formula: Some(formula.into()),
                    hidden: false,
                },
            )
            .unwrap();
        }
        let input = ["一点", "直接一点", "一行", "一列", "範囲外", "定数"].map(str::to_owned);
        let bindings = doc.chart_input_bindings(0, &input);
        for name in ["一点", "直接一点"] {
            assert_eq!(
                bindings.get(name),
                Some(&Value::Range {
                    sheet: "Sheet1".into(),
                    area: (1, 2, 1, 2)
                })
            );
        }
        assert_eq!(
            bindings.get("一行"),
            Some(&Value::Range {
                sheet: "Sheet1".into(),
                area: (1, 1, 1, 2)
            })
        );
        assert_eq!(
            bindings.get("一列"),
            Some(&Value::Range {
                sheet: "Sheet1".into(),
                area: (1, 2, 2, 2)
            })
        );
        assert_eq!(bindings.get("範囲外"), Some(&Value::Error("#REF!".into())));
        assert_eq!(
            bindings.get("定数"),
            Some(&Value::Scalar {
                value: "7".into(),
                numeric: true
            })
        );
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        for (row, value) in [(1, "7"), (2, "2"), (3, "1")] {
            assert_eq!(sheets[0].cell(row, 4).unwrap().value, value);
        }
    }

    use super::*;
    #[test]
    fn history_relocation_preserves_scope_through_a_workbook_sheet_name_collision() {
        for has_source in [false, true] {
            let mut sheet = Sheet::new("Data");
            let mut chart = Chart::new("保持", "棒", "A1:B2");
            chart.title_reference = Some("'元.xlsx'!値".into());
            if has_source {
                chart.source_xml = Some(std::sync::Arc::new(
                    format!(
                        r#"<c:chartSpace xmlns:c="{C}"><c:f>'元.xlsx'!値</c:f></c:chartSpace>"#
                    )
                    .into_bytes(),
                ));
            }
            sheet.charts.push(chart);
            let mut content = Content::Sheets(vec![sheet, Sheet::new("衝突.XLSX")]);
            let mut package = Some(std::sync::Arc::new(formats::Package::default()));
            relocate_history(&mut content, &mut package, &["元.xlsx".into()], "衝突.xlsx").unwrap();
            let Content::Sheets(sheets) = content else {
                unreachable!()
            };
            let chart = &sheets[0].charts[0];
            assert_eq!(chart.title_reference.as_deref(), Some("[0]!値"));
            if let Some(source) = &chart.source_xml {
                assert!(std::str::from_utf8(source).unwrap().contains("[0]!値"));
            }
        }
        let mut sheet = Sheet::new("衝突.XLSX");
        let mut chart = Chart::new("保持", "棒", "A1:B2");
        chart.title_reference = Some("'衝突.XLSX'!値".into());
        sheet.charts.push(chart);
        let mut content = Content::Sheets(vec![sheet]);
        let before = serde_json::to_value(&content).unwrap();
        relocate_history(&mut content, &mut None, &["衝突.XLSX".into()], "衝突.xlsx").unwrap();
        assert_eq!(serde_json::to_value(content).unwrap(), before);
    }

    #[test]
    fn history_relocation_preserves_literals_pending_edits_external_and_sheet_names() {
        let old = "'元.xlsx'!値";
        let new = "'別名''😀.xlsx'!値";
        let source = format!(
            r#"<c:chartSpace xmlns:c="{C}" xmlns:e="urn:extension"><c:f>{old}<!--保持--></c:f><c:f>'外部.xlsx'!値</c:f><c:f>'同名.xlsx'!値</c:f><e:f>{old}</e:f></c:chartSpace>"#
        );
        let mut sheet = Sheet::new("Data");
        let mut chart = Chart::new(old, "棒", old);
        chart.title_reference = Some(old.into());
        chart.axis_display.title_reference = Some(old.into());
        chart.axis_display.display_unit_label = Some(ChartDisplayUnitLabel {
            reference: Some(old.into()),
            ..Default::default()
        });
        chart.category_labels.title_reference = Some(old.into());
        chart.pie.series_name_cell = Some(old.into());
        chart.pie.labels.default.custom_text_reference = Some(old.into());
        chart.pie.labels.default.custom_text = Some(old.into());
        chart.pie.doughnut_rings.push(DoughnutRing {
            range: Some(old.into()),
            name: old.into(),
            name_cell: Some(old.into()),
            ..Default::default()
        });
        chart.edits.series.entry(0).or_default().source_ranges =
            Some([old.into(), "'外部.xlsx'!値".into()]);
        chart.edits.title = true;
        chart.source_xml = Some(std::sync::Arc::new(source.as_bytes().to_vec()));
        chart.source_part = Some("xl/charts/chart1.xml".into());
        sheet.charts.push(chart);
        let mut content = Content::Sheets(vec![sheet, Sheet::new("同名.xlsx")]);
        let mut package = formats::Package::default();
        package
            .parts
            .insert("xl/charts/chart1.xml".into(), source.as_bytes().to_vec());
        let mut package = Some(std::sync::Arc::new(package));
        let original_package = package.clone().unwrap();
        relocate_history(
            &mut content,
            &mut package,
            &["元.xlsx".into(), "同名.xlsx".into()],
            "別名'😀.xlsx",
        )
        .unwrap();
        let Content::Sheets(sheets) = content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(chart.title, old);
        assert!(chart.edits.title);
        assert_eq!(chart.range, new);
        assert_eq!(chart.title_reference.as_deref(), Some(new));
        assert_eq!(chart.axis_display.title_reference.as_deref(), Some(new));
        assert_eq!(
            chart
                .axis_display
                .display_unit_label
                .as_ref()
                .unwrap()
                .reference
                .as_deref(),
            Some(new)
        );
        assert_eq!(chart.category_labels.title_reference.as_deref(), Some(new));
        assert_eq!(chart.pie.series_name_cell.as_deref(), Some(new));
        assert_eq!(
            chart.pie.labels.default.custom_text_reference.as_deref(),
            Some(new)
        );
        assert_eq!(chart.pie.labels.default.custom_text.as_deref(), Some(old));
        assert_eq!(chart.pie.doughnut_rings[0].name, old);
        assert_eq!(chart.pie.doughnut_rings[0].range.as_deref(), Some(new));
        assert_eq!(
            chart.edits.series[&0].source_ranges.as_ref().unwrap(),
            &[new, "'外部.xlsx'!値"]
        );
        for bytes in [
            chart.source_xml.as_deref().unwrap(),
            &package.unwrap().parts["xl/charts/chart1.xml"],
        ] {
            let xml = formats::xml_for_structural_edit(&String::from_utf8_lossy(bytes)).unwrap();
            let formulas: Vec<_> = xml.elements().map(Element::text).collect();
            assert_eq!(formulas, [new, "'外部.xlsx'!値", "'同名.xlsx'!値", old]);
            assert!(String::from_utf8_lossy(bytes).contains("<!--保持-->"));
        }
        assert_eq!(
            original_package.parts["xl/charts/chart1.xml"],
            source.as_bytes()
        );
    }

    #[test]
    fn history_relocation_is_atomic_when_a_later_chart_has_unknown_formula_children() {
        let old = "'元.xlsx'!値";
        let mut sheet = Sheet::new("Data");
        for nested in ["", "<e:unknown/>"] {
            let mut chart = Chart::new(old, "棒", "A1:B2");
            chart.title_reference = Some(old.into());
            chart.source_xml = Some(std::sync::Arc::new(format!(r#"<c:chartSpace xmlns:c="{C}" xmlns:e="urn:extension"><c:f>{old}{nested}</c:f></c:chartSpace>"#).into_bytes()));
            sheet.charts.push(chart);
        }
        let mut content = Content::Sheets(vec![sheet]);
        let before = serde_json::to_value(&content).unwrap();
        let mut package = Some(std::sync::Arc::new(formats::Package::default()));
        let before_package = package.clone().unwrap();
        assert!(
            relocate_history(&mut content, &mut package, &["元.xlsx".into()], "別名.xlsx").is_err()
        );
        assert_eq!(serde_json::to_value(&content).unwrap(), before);
        assert!(std::sync::Arc::ptr_eq(
            package.as_ref().unwrap(),
            &before_package
        ));
    }

    #[test]
    fn named_source_view_does_not_hide_a_subsequent_chart_option_edit() {
        let original = format!(
            r#"<c:chartSpace xmlns:c="{C}"><c:chart><c:plotArea><c:bubbleChart><c:ser><c:yVal><c:numRef><c:f>範囲</c:f></c:numRef></c:yVal></c:ser><c:bubbleScale val="100"/></c:bubbleChart></c:plotArea></c:chart></c:chartSpace>"#
        );
        let mut chart = Chart::new("", "バブル", "A1:C2");
        chart.source_xml = Some(std::sync::Arc::new(original.as_bytes().to_vec()));
        chart.resolved_source_origin = chart.source_xml.clone();
        chart.resolved_source_xml = chart.source_xml.clone();
        chart.named_references.insert(
            "範囲".into(),
            Value::Range {
                sheet: "Data".into(),
                area: (1, 1, 2, 1),
            },
        );
        chart.source_xml = Some(std::sync::Arc::new(
            original.replace("val=\"100\"", "val=\"250\"").into_bytes(),
        ));
        assert_eq!(formats::charts::bubble_options(&chart).unwrap().0, 250);
    }
}
