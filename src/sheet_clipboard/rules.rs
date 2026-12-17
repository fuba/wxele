use super::formulas::Parser;
use super::*;
pub(super) fn intersect(a: PrintArea, b: PrintArea) -> Option<PrintArea> {
    overlaps(a, b).then_some((a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3)))
}
fn areas(r: &ConditionalRule) -> Result<Vec<PrintArea>> {
    let a = r
        .range
        .split_whitespace()
        .map(|s| range(s).ok_or_else(|| "条件付き書式の適用範囲が不正です".into()))
        .collect::<Result<Vec<_>>>()?;
    if a.is_empty() {
        return Err("条件付き書式の適用範囲がありません".into());
    }
    Ok(a)
}
fn anchor(r: &ConditionalRule) -> Result<(u32, u32)> {
    r.range
        .split_whitespace()
        .next()
        .and_then(|s| s.split(':').next())
        .and_then(parse_address)
        .ok_or_else(|| "条件付き書式の基準セルが不正です".into())
}
fn check(r: &ConditionalRule) -> Result<()> {
    for raw in [&r.source_rule, &r.source_group].into_iter().flatten() {
        if formats::xml_for_structural_edit(raw)?
            .child("extLst")
            .is_some()
        {
            return Err("拡張付き条件書式のコピーは対応中です".into());
        }
    }
    Ok(())
}
fn rebase(
    mut rule: ConditionalRule,
    new: Vec<PrintArea>,
    source: &str,
    target: &str,
    parser: &mut Parser,
    same: bool,
    compatible: bool,
) -> Result<ConditionalRule> {
    check(&rule)?;
    let old = anchor(&rule)?;
    let first = new[0];
    for f in &mut rule.formulas {
        *f = parser.expression(f, (source, old.0, old.1), (target, first.0, first.1), same)?;
    }
    let mut threshold = |t: &mut ConditionalThreshold| -> Result<()> {
        if t.kind == "formula" {
            t.value = parser.expression(&t.value, (source, 1, 1), (target, 1, 1), same)?;
        }
        Ok(())
    };
    if let Some(c) = &mut rule.color_scale {
        for t in &mut c.thresholds {
            threshold(t)?;
        }
    }
    if let Some(b) = &mut rule.data_bar {
        threshold(&mut b.minimum)?;
        threshold(&mut b.maximum)?;
    }
    if !compatible {
        if !matches!(
            rule.kind.as_str(),
            "expression"
                | "cellIs"
                | "colorScale"
                | "dataBar"
                | "duplicateValues"
                | "uniqueValues"
                | "containsText"
                | "notContainsText"
                | "beginsWith"
                | "endsWith"
                | "containsBlanks"
                | "notContainsBlanks"
                | "containsErrors"
                | "notContainsErrors"
                | "top10"
                | "aboveAverage"
        ) {
            return Err("別ブックへのこの条件付き書式のコピーは対応中です".into());
        }
        rule.source_rule = None;
        rule.source_group = None;
        rule.source_dxf = None;
        rule.original_format = None;
        rule.original_color_scale = None;
        rule.original_data_bar = None;
    }
    rule.range = new.into_iter().map(rect_text).collect::<Vec<_>>().join(" ");
    Ok(rule)
}
pub(super) fn copy(
    sheet: &Sheet,
    area: PrintArea,
    names: &[String],
    limits: (u32, u32),
) -> Result<Vec<ConditionalRule>> {
    let mut parser = Parser::with_limits(names.to_vec(), limits);
    let mut out = vec![];
    for r in &sheet.conditional_rules {
        let clipped = areas(r)?
            .into_iter()
            .filter_map(|a| intersect(a, area))
            .collect::<Vec<_>>();
        if !clipped.is_empty() {
            out.push(rebase(
                r.clone(),
                clipped,
                &sheet.name,
                &sheet.name,
                &mut parser,
                true,
                true,
            )?);
        }
    }
    out.sort_by_key(|r| r.priority);
    Ok(out)
}
pub(super) fn shift(
    r: &ConditionalRule,
    source: &str,
    target: &str,
    positions: ((u32, u32), (u32, u32)),
    parser: &mut Parser,
    same: bool,
    compatible: bool,
) -> Result<ConditionalRule> {
    let (from, to) = positions;
    let new = areas(r)?
        .into_iter()
        .map(|a| {
            (
                to.0 + a.0 - from.0,
                to.1 + a.1 - from.1,
                to.0 + a.2 - from.0,
                to.1 + a.3 - from.1,
            )
        })
        .collect();
    rebase(r.clone(), new, source, target, parser, same, compatible)
}

pub(super) fn project_tile(
    areas: &[PrintArea],
    source_area: PrintArea,
    transpose: Option<&(Vec<u32>, Vec<u32>)>,
    (row, column): (u32, u32),
) -> Vec<PrintArea> {
    areas.iter().copied()
        .filter_map(|area| {
            // Project only the geometry. Keep the original rule anchor until
            // rebase translates formulas directly to the destination tile.
            let projected = if let Some((rows, columns)) = transpose {
                let first = rows.partition_point(|&r| r < area.0);
                let end = rows.partition_point(|&r| r <= area.2);
                let x = columns.partition_point(|&c| c < area.1);
                let y = columns.partition_point(|&c| c <= area.3);
                if first == end || x == y {
                    return None;
                }
                (x as u32 + 1, first as u32 + 1, y as u32, end as u32)
            } else {
                area
            };
            intersect(projected, source_area)
        })
        .map(|(top, left, bottom, right)| {
            (
                row + top - source_area.0,
                column + left - source_area.1,
                row + bottom - source_area.0,
                column + right - source_area.1,
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn shift_tile(
    rule: &ConditionalRule,
    (source, target): (&str, &str),
    source_area: PrintArea,
    transpose: Option<&(Vec<u32>, Vec<u32>)>,
    (row, column): (u32, u32),
    parser: &mut Parser,
    same: bool,
    compatible: bool,
) -> Result<Option<ConditionalRule>> {
    let translated = project_tile(&areas(rule)?, source_area, transpose, (row, column));
    if translated.is_empty() {
        return Ok(None);
    }
    rebase(
        rule.clone(),
        translated,
        source,
        target,
        parser,
        same,
        compatible,
    )
    .map(Some)
}
pub(super) fn subtract(a: PrintArea, cut: PrintArea) -> Vec<PrintArea> {
    let Some(i) = intersect(a, cut) else {
        return vec![a];
    };
    let mut out = vec![];
    if a.0 < i.0 {
        out.push((a.0, a.1, i.0 - 1, a.3));
    }
    if i.2 < a.2 {
        out.push((i.2 + 1, a.1, a.2, a.3));
    }
    if a.1 < i.1 {
        out.push((i.0, a.1, i.2, i.1 - 1));
    }
    if i.3 < a.3 {
        out.push((i.0, i.3 + 1, i.2, a.3));
    }
    out
}
pub(super) fn replace(
    sheet: &Sheet,
    areas_to_replace: &[PrintArea],
    parser: &mut Parser,
) -> Result<Vec<ConditionalRule>> {
    let mut out = vec![];
    for r in &sheet.conditional_rules {
        let old = areas(r)?;
        let mut changed = false;
        let mut new = Vec::new();
        for area in old {
            let start = areas_to_replace.partition_point(|cut| cut.2 < area.0);
            let end = areas_to_replace.partition_point(|cut| cut.0 <= area.2);
            let cuts = &areas_to_replace[start..end];
            let Some(first) = cuts.first() else {
                new.push(area);
                continue;
            };
            // Row-major bands repeat the same column spans in each row run.
            let width = cuts.partition_point(|c| c.0 == first.0);
            if !cuts[..width].iter().any(|c| c.1 <= area.3 && c.3 >= area.1) {
                new.push(area);
                continue;
            }
            changed = true;
            let last = cuts.last().unwrap();
            new.extend(subtract(area, (first.0, first.1, last.2, last.3)));
            let mut top = first.0;
            for row in cuts.chunks(width) {
                if top < row[0].0 && let Some(gap) = intersect(area, (top, first.1, row[0].0 - 1, last.3)) {
                    new.push(gap);
                }
                for pair in row.windows(2) {
                    if let Some(gap) = intersect(area, (row[0].0, pair[0].3 + 1, row[0].2, pair[1].1 - 1)) {
                        new.push(gap);
                    }
                }
                top = row[0].2 + 1;
            }
        }
        if changed {
            if !new.is_empty() {
                out.push(rebase(
                    r.clone(),
                    new,
                    &sheet.name,
                    &sheet.name,
                    parser,
                    true,
                    true,
                )?);
            }
        } else {
            out.push(r.clone());
        }
    }
    Ok(out)
}
