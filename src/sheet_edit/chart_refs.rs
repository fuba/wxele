use super::*;
use crate::chart_names::{C, Value, body};
use crate::formats::{self, Element, Node};
type Bindings = BTreeMap<String, Value>;
struct References<'a> {
    old: &'a Bindings,
    new: &'a Bindings,
}

fn reference(value: &str) -> Result<Option<(&str, String, &str)>> {
    if value == "#REF!" {
        return Ok(None);
    }
    let (prefix, area) = if let Some(prefix) = value.strip_suffix("!#REF!") {
        (prefix, "#REF!")
    } else {
        value
            .rsplit_once('!')
            .ok_or("グラフの名前定義・複合参照の行列編集は対応中です")?
    };
    let name = if prefix.starts_with('\'') {
        let inner = prefix
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .ok_or("グラフのシート参照が不正です")?;
        let name = inner.replace("''", "'");
        if name.replace('\'', "''") != inner {
            return Err("グラフのシート参照が不正です".into());
        }
        name
    } else {
        if prefix.chars().any(|c| "'()+-*/,;:$".contains(c)) {
            return Err("グラフの複合参照の行列編集は対応中です".into());
        }
        prefix.to_string()
    };
    if name.is_empty() || name.contains(':') || (area != "#REF!" && range(area).is_none()) {
        return Err("グラフの名前定義・複合参照の行列編集は対応中です".into());
    }
    Ok(Some((prefix, name, area)))
}
fn move_formula(
    value: &str,
    target: &str,
    edit: Edit,
    bindings: &References<'_>,
) -> Result<String> {
    if bindings.old.contains_key(body(value))
        || formats::charts::chart_reference_error(value).is_some()
    {
        return Ok(value.into());
    }
    move_reference(value, target, edit)
}
fn point_mapping(
    value: &str,
    target: &str,
    edit: Edit,
    bindings: &References<'_>,
) -> Result<Option<PointMapping>> {
    match bindings.old.get(body(value)) {
        Some(Value::Range { sheet, area }) => {
            let vertical = area.1 == area.3;
            if !vertical && area.0 != area.2 {
                return Err("2次元のグラフ値参照の行列編集は対応中です".into());
            }
            let next = match bindings.new.get(body(value)) {
                Some(Value::Range {
                    sheet: next_sheet,
                    area: next,
                }) if sheet_names_match(sheet, next_sheet) => {
                    if (vertical && next.1 != next.3) || (!vertical && next.0 != next.2) {
                        return Err("グラフの名前の範囲方向が変わる行列編集は対応中です".into());
                    }
                    Some(*next)
                }
                Some(_) => None,
                None => return Err("移動後のグラフの名前参照を解決できません".into()),
            };
            let coordinate = |area: PrintArea| {
                if vertical {
                    (area.0, area.2)
                } else {
                    (area.1, area.3)
                }
            };
            Ok(Some(PointMapping {
                edit,
                start: coordinate(*area).0,
                new_start: next.map(|area| coordinate(area).0),
                new_end: next.map(|area| coordinate(area).1),
                positions_edited: sheet_names_match(sheet, target)
                    && (vertical == matches!(edit.axis, Axis::Row)),
                point_limit: if vertical { 1_048_576 } else { 16_384 },
            }))
        }
        Some(_) => Ok(None),
        None if formats::charts::chart_reference_error(value).is_some() => Ok(None),
        None => PointMapping::new(value, target, edit),
    }
}

fn address_like(template: &str, row: u32, column: u32) -> String {
    let addr = address(row, column);
    let split = addr.find(|c: char| c.is_ascii_digit()).unwrap();
    let row_start = template.find(|c: char| c.is_ascii_digit()).unwrap();
    format!(
        "{}{}{}{}",
        if template.starts_with('$') { "$" } else { "" },
        &addr[..split],
        if template[..row_start].ends_with('$') {
            "$"
        } else {
            ""
        },
        &addr[split..]
    )
}
fn move_reference(value: &str, target: &str, edit: Edit) -> Result<String> {
    let Some((prefix, name, area)) = reference(value)? else {
        return Ok(value.into());
    };
    if !sheet_names_match(&name, target) || area == "#REF!" {
        return Ok(value.into());
    }
    let old = range(area).unwrap();
    let Some((a, b, z, d)) = edit.rect(old) else {
        if !edit.delete {
            return Err("グラフの参照が末尾を超えるため挿入できません".into());
        }
        return Ok(format!("{prefix}!#REF!"));
    };
    let (first, last) = area.split_once(':').unwrap_or((area, area));
    let (fr, fc) = parse_address(first).unwrap();
    let (lr, lc) = parse_address(last).unwrap();
    let first_new = address_like(
        first,
        if fr <= lr { a } else { z },
        if fc <= lc { b } else { d },
    );
    let last_new = address_like(
        last,
        if fr <= lr { z } else { a },
        if fc <= lc { d } else { b },
    );
    Ok(format!(
        "{prefix}!{}",
        if area.contains(':') {
            format!("{first_new}:{last_new}")
        } else {
            first_new
        }
    ))
}

#[test]
fn moves_chart_references_with_unicode_case_and_quoted_sheet_names() {
    let edit = Edit {
        axis: Axis::Row,
        at: 2,
        count: 1,
        delete: false,
        limit: 1_048_576,
    };
    let formula = "'集計 DONNÉES D''ÉTÉ!'!$A$1:$A$3";
    let target = "集計 Données d'été!";
    assert_eq!(
        move_reference(formula, target, edit).unwrap(),
        "'集計 DONNÉES D''ÉTÉ!'!$A$1:$A$4"
    );
    assert!(PointMapping::new(formula, target, edit).unwrap().is_some());
}

fn remap_nodes(
    parent: &mut Element,
    tag: &str,
    attribute_index: bool,
    mut index: impl FnMut(u32) -> Result<Option<u32>>,
) -> Result<()> {
    let namespace = parent.namespace_uri().map(str::to_owned);
    let mut children = vec![];
    for mut node in std::mem::take(&mut parent.children) {
        if let Node::Element(e) = &mut node
            && e.local() == tag
            && e.namespace_uri() == namespace.as_deref()
        {
            let raw = if attribute_index {
                e.attr("idx")
            } else {
                e.child_ns("idx", C).and_then(|e| e.attr("val"))
            };
            let old = raw
                .and_then(|v| v.parse::<u32>().ok())
                .ok_or("グラフの点インデックスが不正です")?;
            let Some(new) = index(old)? else {
                continue;
            };
            if attribute_index {
                e.set("idx", &new.to_string());
            } else {
                e.child_ns_mut("idx", C)
                    .unwrap()
                    .set("val", &new.to_string());
            }
        }
        children.push(node);
    }
    parent.children = children;
    Ok(())
}
struct PointMapping {
    edit: Edit,
    start: u32,
    new_start: Option<u32>,
    new_end: Option<u32>,
    positions_edited: bool,
    point_limit: u32,
}
impl PointMapping {
    fn new(value: &str, target: &str, edit: Edit) -> Result<Option<Self>> {
        let Some((_, name, area)) = reference(value)? else {
            return Ok(None);
        };
        if !sheet_names_match(&name, target) || area == "#REF!" {
            return Ok(None);
        }
        let old = range(area).unwrap();
        let new = edit.rect(old);
        let vertical = old.1 == old.3;
        let horizontal = old.0 == old.2;
        if !vertical && !horizontal {
            return Err("2次元のグラフ値参照の行列編集は対応中です".into());
        }
        let along = (vertical && matches!(edit.axis, Axis::Row))
            || (horizontal && matches!(edit.axis, Axis::Column));
        if new.is_some() && !along {
            return Ok(None);
        }
        let start = if matches!(edit.axis, Axis::Row) {
            old.0
        } else {
            old.1
        };
        let new_start = new.map(|r| {
            if matches!(edit.axis, Axis::Row) {
                r.0
            } else {
                r.1
            }
        });
        Ok(Some(Self {
            edit,
            start,
            new_start,
            new_end: new.map(|area| {
                if matches!(edit.axis, Axis::Row) {
                    area.2
                } else {
                    area.3
                }
            }),
            positions_edited: true,
            point_limit: edit.limit,
        }))
    }
    fn index(&self, idx: u32) -> Result<Option<u32>> {
        let Some(new_start) = self.new_start else {
            return Ok(None);
        };
        let old_position = self
            .start
            .checked_add(idx)
            .filter(|p| *p <= self.point_limit)
            .ok_or("グラフの点インデックスが範囲外です")?;
        let position = if self.positions_edited {
            self.edit.position(old_position)
        } else {
            Some(old_position)
        };
        Ok(position
            .filter(|position| self.new_end.is_some_and(|end| *position <= end))
            .and_then(|position| position.checked_sub(new_start)))
    }
}
fn series_point_mapping(
    series: &Element,
    target: &str,
    edit: Edit,
    bindings: &References<'_>,
) -> Result<Option<PointMapping>> {
    for formula in ["val", "yVal", "xVal", "bubbleSize"]
        .into_iter()
        .filter_map(|name| {
            series
                .child_ns(name, C)?
                .child_ns("numRef", C)?
                .child_ns("f", C)
        })
    {
        if let Some(mapping) = point_mapping(&formula.text(), target, edit, bindings)? {
            return Ok(Some(mapping));
        }
    }
    Ok(None)
}

fn move_series_points(
    series: &mut Element,
    target: &str,
    edit: Edit,
    bindings: &References<'_>,
) -> Result<()> {
    let Some(mapping) = series_point_mapping(series, target, edit, bindings)? else {
        return Ok(());
    };
    remap_nodes(series, "dPt", false, |idx| mapping.index(idx))?;
    if let Some(labels) = series.child_ns_mut("dLbls", C) {
        remap_nodes(labels, "dLbl", false, |idx| mapping.index(idx))?;
    }
    for bars in series
        .elements_mut()
        .filter(|node| node.namespace_uri() == Some(C) && node.local() == "errBars")
    {
        for side in bars.elements_mut().filter(|node| {
            node.namespace_uri() == Some(C) && matches!(node.local(), "plus" | "minus")
        }) {
            let Some(values) = side.child_ns_mut("numLit", C) else {
                continue;
            };
            remap_nodes(values, "pt", true, |idx| mapping.index(idx))?;
            if let Some(count) = values.child_ns_mut("ptCount", C)
                && let Some(size) = count
                    .attr("val")
                    .and_then(|value| value.parse::<u32>().ok())
                && let Some(last) = size
                    .checked_sub(1)
                    .and_then(|offset| mapping.start.checked_add(offset))
            {
                let moved = if mapping.positions_edited {
                    edit.interval(mapping.start, last)
                } else {
                    Some((mapping.start, last))
                };
                let new_size = mapping.new_start.zip(mapping.new_end).zip(moved).map_or(
                    0,
                    |((start, end), (_, moved_end))| {
                        moved_end
                            .min(end)
                            .checked_sub(start)
                            .map_or(0, |length| length + 1)
                    },
                );
                count.set("val", &new_size.to_string());
            }
        }
    }
    Ok(())
}
fn move_cache_points(
    reference: &mut Element,
    target: &str,
    edit: Edit,
    bindings: &References<'_>,
) -> Result<()> {
    let Some(value) = reference.child_ns("f", C).map(|e| e.text()) else {
        return Ok(());
    };
    let Some(mapping) = point_mapping(&value, target, edit, bindings)? else {
        return Ok(());
    };
    for cache in reference
        .elements_mut()
        .filter(|e| e.namespace_uri() == Some(C) && matches!(e.local(), "numCache" | "strCache"))
    {
        remap_nodes(cache, "pt", true, |idx| mapping.index(idx))?;
    }
    Ok(())
}
fn move_xml(xml: &mut Element, target: &str, edit: Edit, bindings: &References<'_>) -> Result<()> {
    if xml.local() == "datalabelsRange" && xml.namespace_uri() == Some(formats::CHART_2012_NS) {
        move_label_range(xml, target, edit, bindings)?;
        return Ok(());
    }
    if xml.local() == "chart"
        && xml.namespace_uri() == Some(C)
        && let Some(ns) = xml.namespace_uri()
        && xml
            .child_ns("legend", ns)
            .is_some_and(|legend| legend.child_ns("legendEntry", ns).is_some())
        && let Some(group) = xml
            .child_ns("plotArea", ns)
            .and_then(formats::primary_chart_group)
        && matches!(group.local(), "pieChart" | "doughnutChart")
        && let Some(series) = group.child_ns("ser", ns)
        && let Some(mapping) = series_point_mapping(series, target, edit, bindings)?
    {
        // Pie and doughnut legend entries identify points in the first series.
        // Other chart types identify series, which a row or column edit does not reorder.
        let ns = ns.to_owned();
        let legend = xml.child_ns_mut("legend", &ns).unwrap();
        remap_nodes(legend, "legendEntry", false, |idx| mapping.index(idx))?;
    }
    if xml.namespace_uri() == Some(C)
        && matches!(xml.local(), "pieChart" | "doughnutChart")
        && xml.child_ns("dLbls", C).is_some()
        && let Some(series) = xml.child_ns("ser", C)
        && let Some(mapping) = series_point_mapping(series, target, edit, bindings)?
    {
        let labels = xml.child_ns_mut("dLbls", C).unwrap();
        remap_nodes(labels, "dLbl", false, |idx| mapping.index(idx))?;
    }
    if xml.local() == "ser" && xml.namespace_uri() == Some(C) {
        move_series_points(xml, target, edit, bindings)?;
    }
    if xml.namespace_uri() == Some(C) && matches!(xml.local(), "numRef" | "strRef") {
        move_cache_points(xml, target, edit, bindings)?;
    }
    if xml.local() == "f" && xml.namespace_uri() == Some(C) {
        let old = xml.text();
        let new = move_formula(&old, target, edit, bindings)?;
        if old != new {
            if xml.elements().next().is_some() {
                return Err(
                    "グラフの参照式内の未知要素を保持するため行列編集を中止しました".into(),
                );
            }
            xml.children.retain(|node| !matches!(node, Node::Text(_)));
            xml.children.push(Node::Text(new));
        }
        return Ok(());
    }
    for child in xml.elements_mut() {
        move_xml(child, target, edit, bindings)?;
    }
    formats::edit_hidden_chart_display_unit_label(xml, |label| {
        move_xml(label, target, edit, bindings)
    })?;
    if xml.namespace_uri() == Some(C)
        && matches!(xml.local(), "numRef" | "strRef" | "multiLvlStrRef")
        && xml
            .child_ns("f", C)
            .is_some_and(|e| formats::broken_chart_reference(&e.text()))
    {
        for cache in xml.elements_mut().filter(|e| {
            e.namespace_uri() == Some(C)
                && matches!(e.local(), "numCache" | "strCache" | "multiLvlStrCache")
        }) {
            cache.remove_ns("pt", C);
            cache.remove_ns("lvl", C);
            if let Some(count) = cache.child_ns_mut("ptCount", C) {
                count.set("val", "0");
            }
        }
    }
    Ok(())
}

fn move_label_range(
    range: &mut Element,
    target: &str,
    edit: Edit,
    bindings: &References<'_>,
) -> Result<()> {
    let ns = formats::CHART_2012_NS;
    let Some(formula) = range.child_ns_mut("f", ns) else {
        return Ok(());
    };
    let old = formula.text();
    let new = move_formula(&old, target, edit, bindings)?;
    if old == new {
        return Ok(());
    }
    let broken = new.ends_with("!#REF!");
    if formula.elements().next().is_some() {
        return Err("グラフの参照式内の未知要素を保持するため行列編集を中止しました".into());
    }
    formula
        .children
        .retain(|node| !matches!(node, Node::Text(_)));
    formula
        .children
        .push(Node::Text(if broken { "#REF!".into() } else { new }));
    if broken {
        range.remove_ns("dlblRangeCache", ns);
    }
    Ok(())
}
pub(super) fn apply(doc: &mut Document, before: &Document, target: &str, edit: Edit) -> Result<()> {
    let Content::Sheets(previous_sheets) = &before.content else {
        unreachable!()
    };
    let mut previous = BTreeMap::<String, Bindings>::new();
    for chart in previous_sheets.iter().flat_map(|sheet| {
        sheet
            .charts
            .iter()
            .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
    }) {
        let Some(part) = &chart.source_part else {
            continue;
        };
        if let Some(existing) = previous.insert(part.clone(), chart.named_references.clone())
            && existing != chart.named_references
        {
            return Err("異なる名前の適用範囲で共有されたグラフは行列編集できません".into());
        }
    }
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let parts: BTreeSet<_> = sheets
        .iter()
        .flat_map(|sheet| {
            sheet
                .charts
                .iter()
                .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
        })
        .filter_map(|c| c.source_part.clone())
        .collect();
    if parts.is_empty() {
        return Ok(());
    }
    let mut package = doc
        .package
        .as_deref()
        .ok_or("グラフの参照元パッケージがありません")?
        .clone();
    for part in parts {
        let mut xml = package.get(&part)?;
        let old = previous
            .get(&part)
            .ok_or("移動前のグラフ参照がありません")?;
        let mut updated = None;
        for chart in sheets
            .iter()
            .flat_map(|sheet| {
                sheet
                    .charts
                    .iter()
                    .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
            })
            .filter(|chart| chart.source_part.as_ref() == Some(&part))
        {
            for name in old.keys() {
                if !chart.named_references.contains_key(name) {
                    return Err(format!("グラフの名前「{name}」を移動後に解決できません"));
                }
            }
            if let Some(existing) = updated.replace(&chart.named_references)
                && existing != &chart.named_references
            {
                return Err("異なる名前の適用範囲で共有されたグラフは行列編集できません".into());
            }
        }
        let updated = updated.ok_or("移動後の名前参照がありません")?;
        let bindings = References { old, new: updated };
        move_xml(&mut xml, target, edit, &bindings)?;
        formats::refresh_structural_chart_caches(&mut xml, sheets);
        formats::charts::refresh_named_references(&mut xml, updated, sheets, false);
        package.put(&part, &xml);
    }
    if sheets.iter().any(|sheet| !sheet.grouped_charts.is_empty()) {
        *doc = formats::reload_sheet_edit(doc, package)?;
        return Ok(());
    }
    for sheet in sheets {
        let refreshed = formats::structural_charts(&package, sheet)?;
        for chart in &mut sheet.charts {
            let mut updated = refreshed
                .iter()
                .find(|c| c.id == chart.id && c.source_part == chart.source_part)
                .ok_or("移動後のグラフ参照を読み込めません")?
                .clone();
            updated.anchor = chart.anchor.clone();
            updated.z_order = chart.z_order;
            *chart = updated;
        }
    }
    doc.package = Some(package.into());
    doc.recalculate();
    Ok(())
}

#[test]
fn named_points_follow_the_evaluated_window_and_drop_points_outside_it() {
    let edit = Edit {
        axis: Axis::Row,
        at: 3,
        count: 1,
        delete: false,
        limit: 1_048_576,
    };
    let old = BTreeMap::from([(
        "可変値".into(),
        Value::Range {
            sheet: "データ".into(),
            area: (2, 2, 3, 2),
        },
    )]);
    let new = old.clone();
    let bindings = References {
        old: &old,
        new: &new,
    };
    let mapping = point_mapping("可変値", "データ", edit, &bindings)
        .unwrap()
        .unwrap();
    assert_eq!(mapping.index(0).unwrap(), Some(0));
    assert_eq!(mapping.index(1).unwrap(), None);
    assert_eq!(
        move_formula("可変値", "データ", edit, &bindings).unwrap(),
        "可変値"
    );
    let moved = BTreeMap::from([(
        "可変値".into(),
        Value::Range {
            sheet: "データ".into(),
            area: (3, 2, 4, 2),
        },
    )]);
    let bindings = References {
        old: &old,
        new: &moved,
    };
    let mapping = point_mapping("可変値", "別のシート", edit, &bindings)
        .unwrap()
        .unwrap();
    assert_eq!(mapping.index(0).unwrap(), None);
    assert_eq!(mapping.index(1).unwrap(), Some(0));
}
