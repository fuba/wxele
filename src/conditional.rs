use crate::model::*;
use ironcalc_base::{
    cf_types::{CfRuleInput, TextOperator},
    types::{Color, Dxf, Fill},
};
use std::collections::{BTreeMap, BTreeSet};

const MARKER: &str = "#012345";
fn condition(rule: &ConditionalRule, format: Dxf) -> crate::Result<CfRuleInput> {
    let stop_if_true = false;
    let formula = || {
        rule.formulas
            .first()
            .cloned()
            .ok_or("条件式がありません".to_string())
    };
    Ok(match rule.kind.as_str() {
        "expression" => CfRuleInput::Formula {
            formula: formula()?,
            format,
            stop_if_true,
        },
        "cellIs" => {
            let (r, c) = conditional_range_anchor(rule.range.split_whitespace().filter_map(range))
                .ok_or("適用範囲がありません")?;
            let cell = address(r, c);
            let a = formula()?;
            let a = a.trim_start_matches('=');
            let op = match rule.operator.as_str() {
                "equal" => "=",
                "notEqual" => "<>",
                "greaterThan" => ">",
                "greaterThanOrEqual" => ">=",
                "lessThan" => "<",
                "lessThanOrEqual" => "<=",
                "between" | "notBetween" => "",
                _ => return Err("比較演算子が未対応です".into()),
            };
            let formula = if op.is_empty() {
                let b = rule
                    .formulas
                    .get(1)
                    .ok_or("比較の上限式がありません")?
                    .trim_start_matches('=');
                let f = format!(
                    "OR(AND({cell}>=({a}),{cell}<=({b})),AND({cell}>=({b}),{cell}<=({a})))"
                );
                if rule.operator == "notBetween" {
                    format!("NOT({f})")
                } else {
                    f
                }
            } else {
                format!("{cell}{op}({a})")
            };
            CfRuleInput::Formula {
                formula,
                format,
                stop_if_true,
            }
        }
        "containsText" | "notContainsText" | "beginsWith" | "endsWith" => CfRuleInput::Text {
            operator: match rule.kind.as_str() {
                "notContainsText" => TextOperator::DoesNotContain,
                "beginsWith" => TextOperator::BeginsWith,
                "endsWith" => TextOperator::EndsWith,
                _ => TextOperator::Contains,
            },
            value: rule.text.clone(),
            format,
            stop_if_true,
        },
        "duplicateValues" => CfRuleInput::DuplicateValues {
            format,
            stop_if_true,
        },
        "uniqueValues" => CfRuleInput::UniqueValues {
            format,
            stop_if_true,
        },
        "containsBlanks" => CfRuleInput::Blanks {
            format,
            stop_if_true,
        },
        "notContainsBlanks" => CfRuleInput::NotBlanks {
            format,
            stop_if_true,
        },
        "containsErrors" => CfRuleInput::Errors {
            format,
            stop_if_true,
        },
        "notContainsErrors" => CfRuleInput::NoErrors {
            format,
            stop_if_true,
        },
        "top10" if rule.bottom => CfRuleInput::Bottom10 {
            rank: rule.rank,
            percent: rule.percent,
            format,
            stop_if_true,
        },
        "top10" => CfRuleInput::Top10 {
            rank: rule.rank,
            percent: rule.percent,
            format,
            stop_if_true,
        },
        _ => return Err(format!("種類 {} の表示は未対応です", rule.kind)),
    })
}

fn outline_format(
    format: &DifferentialStyle,
    areas: &[PrintArea],
    (row, col): (u32, u32),
    (top, left, bottom, right): PrintArea,
) -> DifferentialStyle {
    let includes = |r, c| {
        areas
            .iter()
            .any(|&(a, b, z, d)| (a..=z).contains(&r) && (b..=d).contains(&c))
    };
    let mut format = format.clone();
    let interior = [
        col > left || includes(row, col - 1),
        col < right || includes(row, col + 1),
        row > top || includes(row - 1, col),
        row < bottom || includes(row + 1, col),
    ];
    for (side, interior) in format.borders.sides_mut().into_iter().zip(interior) {
        if interior {
            *side = DifferentialBorder::default();
        }
    }
    format
}

pub(crate) fn merge_first(
    target: &mut DifferentialStyle,
    source: &DifferentialStyle,
    priority: u32,
) {
    merge_with_priority(target, source, Some(priority));
}

fn merge_with_priority(
    target: &mut DifferentialStyle,
    source: &DifferentialStyle,
    priority: Option<u32>,
) {
    for (target, source) in target
        .borders
        .sides_mut()
        .into_iter()
        .zip(source.borders.sides())
    {
        if target.style.is_none() && source.style.is_some() {
            target.style = source.style.clone();
            target.style_priority = priority.or(source.style_priority);
        }
        if target.color.is_none() && source.color.is_some() {
            target.color = source.color;
            target.color_priority = priority.or(source.color_priority);
        }
    }
    if target.borders.diagonal_up.is_none() {
        target.borders.diagonal_up = source.borders.diagonal_up;
    }
    if target.borders.diagonal_down.is_none() {
        target.borders.diagonal_down = source.borders.diagonal_down;
    }

    macro_rules! field {
        ($f:ident) => {
            if target.$f.is_none() {
                target.$f = source.$f.clone();
            }
        };
    }
    field!(bold);
    field!(italic);
    field!(strike);
    field!(underline);
    field!(color);
    if !target.has_fill() {
        target.fill = source.fill;
        target.stripe_fill = source.stripe_fill;
        target.gradient_fill.clone_from(&source.gradient_fill);
    }
    field!(number_format);
    field!(horizontal);
    field!(vertical);
    field!(wrap);
    field!(shrink_to_fit);
    field!(justify_last_line);
    field!(indent);
    field!(relative_indent);
    field!(text_rotation);
    field!(reading_order);
}
fn apply(style: &mut Style, patch: &DifferentialStyle) {
    macro_rules! alignment {
        ($field:ident) => {
            if let Some(value) = &patch.$field {
                style.$field.clone_from(value);
            }
        };
    }
    alignment!(horizontal);
    alignment!(vertical);
    alignment!(wrap);
    alignment!(shrink_to_fit);
    alignment!(justify_last_line);
    alignment!(indent);
    alignment!(text_rotation);
    alignment!(reading_order);
    for (base, change) in [
        &mut style.borders.left,
        &mut style.borders.right,
        &mut style.borders.top,
        &mut style.borders.bottom,
        &mut style.borders.diagonal,
    ]
    .into_iter()
    .zip(patch.borders.sides())
    {
        if let Some(name) = &change.style {
            if name == "none" {
                *base = None;
            } else {
                let color = change
                    .color
                    .or_else(|| base.as_ref().map(|b| b.color))
                    .unwrap_or([0; 3]);
                *base = Some(CellBorder {
                    style: name.clone(),
                    color,
                });
            }
        } else if let Some(color) = change.color
            && let Some(line) = base
        {
            line.color = color;
        }
    }
    if let Some(v) = patch.borders.diagonal_up {
        style.borders.diagonal_up = v;
    }
    if let Some(v) = patch.borders.diagonal_down {
        style.borders.diagonal_down = v;
    }
    if let Some(v) = patch.bold {
        style.bold = v;
    }
    if let Some(v) = patch.italic {
        style.italic = v;
    }
    if let Some(v) = patch.strike {
        style.strike = v;
    }
    if let Some(v) = &patch.underline {
        style.underline = v.clone();
    }
    if let Some(v) = patch.color {
        style.color = v;
    }
    if patch.has_fill() {
        style.fill = patch.fill;
        style.stripe_fill = patch.stripe_fill;
        style.gradient_fill.clone_from(&patch.gradient_fill);
    }
    if let Some(v) = &patch.number_format {
        style.number_format = v.clone();
    }
}
fn normalized(value: f64, min: f64, max: f64) -> f64 {
    if min == max {
        return if value >= max { 1. } else { 0. };
    }
    let span = max - min;
    let t = if span.is_finite() {
        (value - min) / span
    } else {
        (value / 2. - min / 2.) / (max / 2. - min / 2.)
    };
    t.clamp(0., 1.)
}
fn threshold_value(
    threshold: &ConditionalThreshold,
    values: &[f64],
    calc: &mut ironcalc_base::Model<'_>,
    sheet: u32,
) -> crate::Result<f64> {
    let min = values[0];
    let max = values[values.len() - 1];
    let numeric = || {
        threshold
            .value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or("しきい値が数値ではありません".to_string())
    };
    let value = match threshold.kind.as_str() {
        "min" => min,
        "max" => max,
        "autoMin" => min.min(0.),
        "autoMax" => max.max(0.),
        "num" => numeric()?,
        "percent" | "percentile" => {
            let p = numeric()?;
            if !(0. ..=100.).contains(&p) {
                return Err("割合とパーセンタイルは0〜100で指定してください".into());
            }
            if threshold.kind == "percent" {
                min * (1. - p / 100.) + max * (p / 100.)
            } else {
                let index = (values.len() - 1) as f64 * p / 100.;
                let a = index.floor() as usize;
                let b = index.ceil() as usize;
                let fraction = index - a as f64;
                values[a] * (1. - fraction) + values[b] * fraction
            }
        }
        "formula" => calc
            .evaluate_formula(&threshold.value, sheet)
            .ok_or("しきい値の数式を評価できません")?,
        _ => return Err(format!("しきい値 {} は未対応です", threshold.kind)),
    };
    if !value.is_finite() {
        return Err("しきい値の計算結果が有限数ではありません".into());
    }
    Ok(value)
}
fn interpolate(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    std::array::from_fn(|i| {
        (a[i] as f64 * (1. - t) + b[i] as f64 * t)
            .round()
            .clamp(0., 255.) as u8
    })
}

fn extended_bar(
    config: &ExtendedDataBar,
    value: f64,
    min: f64,
    max: f64,
    sheet_rtl: bool,
) -> ConditionalBar {
    let negative = value < 0.;
    let axis = match config.axis {
        DataBarAxis::Midpoint => Some(0.5),
        DataBarAxis::Automatic if min < 0. && max > 0. => {
            let scale = min.abs().max(max);
            Some((-min / scale) / (max / scale - min / scale))
        }
        _ => None,
    };
    let all_negative = config.axis == DataBarAxis::Automatic && max <= 0. && min < 0.;
    let toward_left =
        (negative && (axis.is_some() || all_negative)) ^ config.right_to_left.unwrap_or(sheet_rtl);
    let rtl = config.right_to_left.unwrap_or(sheet_rtl);
    let origin = axis.unwrap_or(if all_negative { 1. } else { 0. });
    let (ratio, capacity) = if let Some(axis) = axis {
        let extreme = if config.axis == DataBarAxis::Midpoint {
            min.abs().max(max.abs())
        } else if negative {
            -min
        } else {
            max
        };
        (
            if extreme > 0. {
                (value.abs() / extreme).min(1.)
            } else {
                0.
            },
            if negative { axis } else { 1. - axis },
        )
    } else if all_negative {
        (normalized(-value, -max, -min), 1.)
    } else {
        (normalized(value, min, max), 1.)
    };
    let min_length = f64::from(config.bar.min_length);
    let max_length = f64::from(config.bar.max_length);
    let length = if axis.is_some() && value == 0. {
        0.
    } else {
        (min_length + ratio * (max_length - min_length)) * capacity / 100.
    };
    let anchor = if rtl { 1. - origin } else { origin };
    ConditionalBar {
        length: length as f32,
        color: if negative {
            config.negative_color
        } else {
            config.bar.color
        },
        show_value: config.bar.show_value,
        layout: Some(ConditionalBarLayout {
            start: (if toward_left { anchor - length } else { anchor }).clamp(0., 1.) as f32,
            axis: axis.map(|_| (anchor as f32, config.axis_color)),
            border: if negative {
                config.negative_border
            } else {
                config.border
            },
            gradient: config.gradient,
            toward_left,
        }),
    }
}
#[allow(clippy::too_many_arguments)]
fn evaluate_visual(
    rule: &ConditionalRule,
    sheet_rtl: bool,
    si: u32,
    numeric: BTreeMap<String, f64>,
    calc: &mut ironcalc_base::Model<'_>,
    stopped: &mut BTreeSet<String>,
    patches: &mut BTreeMap<String, DifferentialStyle>,
    bars: &mut BTreeMap<String, ConditionalBar>,
    icons: &mut BTreeMap<String, ConditionalIcon>,
) -> crate::Result<()> {
    if numeric.is_empty() {
        return Ok(());
    }
    let mut values = numeric.values().copied().collect::<Vec<_>>();
    values.sort_by(f64::total_cmp);
    if rule.kind == "colorScale" {
        let scale = rule
            .color_scale
            .as_ref()
            .ok_or("カラースケールの定義がありません")?;
        if !(2..=3).contains(&scale.colors.len()) || scale.colors.len() != scale.thresholds.len() {
            return Err("カラースケールの色としきい値が不正です".into());
        }
        let stops = scale
            .thresholds
            .iter()
            .map(|t| threshold_value(t, &values, calc, si))
            .collect::<crate::Result<Vec<_>>>()?;
        if stops.windows(2).any(|w| w[0] > w[1]) {
            return Err("カラースケールのしきい値は昇順で指定してください".into());
        }
        for (addr, value) in numeric {
            if stopped.contains(&addr) {
                continue;
            }
            let color = if value <= stops[0] {
                scale.colors[0]
            } else if value >= stops[stops.len() - 1] {
                *scale.colors.last().unwrap()
            } else {
                let i = stops.windows(2).position(|w| value <= w[1]).unwrap();
                interpolate(
                    scale.colors[i],
                    scale.colors[i + 1],
                    normalized(value, stops[i], stops[i + 1]),
                )
            };
            let patch = patches.entry(addr.clone()).or_default();
            if !patch.has_fill() {
                patch.fill = Some(color);
            }
            if rule.stop_if_true {
                stopped.insert(addr);
            }
        }
    } else if rule.kind == "iconSet" {
        let set = crate::formats::conditional::read_icons(rule)?;
        let cuts = set
            .cuts
            .iter()
            .map(|(threshold, inclusive)| {
                Ok((threshold_value(threshold, &values, calc, si)?, *inclusive))
            })
            .collect::<crate::Result<Vec<_>>>()?;
        if cuts.windows(2).any(|pair| pair[0].0 > pair[1].0) {
            return Err("アイコンセットのしきい値は昇順で指定してください".into());
        }
        for (addr, value) in numeric {
            if stopped.contains(&addr) {
                continue;
            }
            let level = cuts
                .iter()
                .rposition(|&(cut, inclusive)| value > cut || (inclusive && value == cut))
                .map_or(0, |index| index as u8 + 1);
            let highest = cuts.len() as u8;
            let icon = set.custom.as_ref().map_or(
                ConditionalIcon {
                    level: if set.reverse { highest - level } else { level },
                    levels: highest + 1,
                    family: set.family,
                    show_value: set.show_value,
                },
                |icons| icons[usize::from(level)],
            );
            icons.entry(addr.clone()).or_insert(icon);
            if rule.stop_if_true {
                stopped.insert(addr);
            }
        }
    } else {
        let bar = rule
            .extended_data_bar
            .as_ref()
            .map(|config| &config.bar)
            .or(rule.data_bar.as_ref())
            .ok_or("データバーの定義がありません")?;
        if bar.min_length > bar.max_length || bar.max_length > 100 {
            return Err("データバーの長さは0〜100%で指定してください".into());
        }
        let min = threshold_value(&bar.minimum, &values, calc, si)?;
        let max = threshold_value(&bar.maximum, &values, calc, si)?;
        if min > max {
            return Err("データバーの最大値が最小値未満です".into());
        }
        for (addr, value) in numeric {
            if stopped.contains(&addr) {
                continue;
            }
            bars.entry(addr.clone()).or_insert_with(|| {
                rule.extended_data_bar.as_ref().map_or_else(
                    || ConditionalBar {
                        length: (bar.min_length as f64
                            + normalized(value, min, max)
                                * (bar.max_length - bar.min_length) as f64)
                            as f32
                            / 100.,
                        color: bar.color,
                        show_value: bar.show_value,
                        layout: None,
                    },
                    |config| extended_bar(config, value, min, max, sheet_rtl),
                )
            });
            if rule.stop_if_true {
                stopped.insert(addr);
            }
        }
    }
    Ok(())
}

fn evaluate_average(
    rule: &ConditionalRule,
    numeric: BTreeMap<String, f64>,
    stopped: &mut BTreeSet<String>,
    patches: &mut BTreeMap<String, DifferentialStyle>,
) {
    if numeric.is_empty() {
        return;
    }
    let scale = numeric
        .values()
        .fold(0f64, |v, n| v.max(n.abs()))
        .max(f64::MIN_POSITIVE);
    let sum = |values: Vec<f64>| {
        let (mut total, mut correction) = (0., 0.);
        for n in values {
            let y = n - correction;
            let t = total + y;
            correction = (t - total) - y;
            total = t;
        }
        total
    };
    let mean = sum(numeric.values().map(|n| n / scale).collect()) / numeric.len() as f64;
    let variance = sum(numeric
        .values()
        .map(|n| (n / scale - mean).powi(2))
        .collect())
        / numeric.len() as f64;
    let direction = if rule.above_average { 1. } else { -1. };
    let boundary = mean + direction * rule.std_dev as f64 * variance.max(0.).sqrt();
    for (addr, value) in numeric {
        if stopped.contains(&addr) {
            continue;
        }
        let value = value / scale;
        let tolerance = f64::EPSILON * value.abs().max(boundary.abs()) * 4.;
        let equal = (value - boundary).abs() <= tolerance;
        let matched = if equal {
            rule.equal_average
        } else if rule.above_average {
            value > boundary
        } else {
            value < boundary
        };
        if matched {
            merge_first(
                patches.entry(addr.clone()).or_default(),
                &rule.format,
                rule.priority,
            );
            if rule.stop_if_true {
                stopped.insert(addr);
            }
        }
    }
}

fn numeric_index(sheet: &Sheet) -> Vec<(u32, u32, f64)> {
    let mut cells = sheet
        .cells
        .iter()
        .filter_map(|(addr, cell)| {
            if cell.value_type != 1 {
                return None;
            }
            let (row, column) = parse_address(addr)?;
            Some((column, row, cell.number()?))
        })
        .collect::<Vec<_>>();
    cells.sort_unstable_by_key(|&(col, row, _)| (col, row));
    cells
}

fn numeric_in_areas(
    index: &[(u32, u32, f64)],
    areas: &[PrintArea],
    remaining: &mut usize,
) -> Option<BTreeMap<String, f64>> {
    let mut cells = BTreeMap::new();
    for &(first_row, first_col, last_row, last_col) in areas {
        let start = index.partition_point(|&(col, row, _)| (col, row) < (first_col, first_row));
        let end = index.partition_point(|&(col, row, _)| (col, row) <= (last_col, last_row));
        let candidates = &index[start..end];
        *remaining = remaining.checked_sub(candidates.len())?;
        for &(col, row, value) in candidates {
            if (first_row..=last_row).contains(&row) {
                cells.insert(address(row, col), value);
            }
        }
    }
    Some(cells)
}

pub fn evaluate(
    sheets: &mut [Sheet],
    calc: &mut ironcalc_base::Model<'_>,
    palette: &[[u8; 3]],
) -> Vec<String> {
    evaluate_with_pivot_styles(sheets, calc, palette, BTreeMap::new())
}

pub(crate) fn evaluate_with_pivot_styles(
    sheets: &mut [Sheet],
    calc: &mut ironcalc_base::Model<'_>,
    palette: &[[u8; 3]],
    mut pivot_styles: BTreeMap<usize, BTreeMap<String, DifferentialStyle>>,
) -> Vec<String> {
    let mut warnings = BTreeSet::new();
    for (si, sheet) in sheets.iter_mut().enumerate() {
        sheet.conditional_cells = std::sync::Arc::new(BTreeMap::new());
        let mut conditional_cells = BTreeMap::new();
        let mut conditional_borders = BTreeMap::new();
        let mut bars = BTreeMap::new();
        let mut icons = BTreeMap::new();
        let extended = sheet
            .extended_conditional_xml
            .as_deref()
            .filter(|source| !source.is_empty())
            .map(crate::formats::conditional::extended_icons)
            .transpose()
            .unwrap_or_else(|error| {
                warnings.insert(format!("{}: {error}", sheet.name));
                None
            })
            .unwrap_or_default();
        let mut rules = sheet
            .conditional_rules
            .iter()
            .chain(&extended)
            .chain(&sheet.extended_bar_rules)
            .collect::<Vec<_>>();
        rules.sort_by_key(|r| r.priority);
        let mut patches = BTreeMap::<String, DifferentialStyle>::new();
        let mut stopped = BTreeSet::new();
        let mut evaluated = 0u64;
        let mut numeric = None;
        let mut remaining_numeric = 1_000_000;
        for rule in rules {
            let areas = rule
                .range
                .split_whitespace()
                .map(range)
                .collect::<Option<Vec<_>>>();
            let Some(areas) = areas.filter(|a| !a.is_empty()) else {
                warnings.insert(format!("{}: 適用範囲が不正です", sheet.name));
                continue;
            };
            if matches!(
                rule.kind.as_str(),
                "colorScale" | "dataBar" | "iconSet" | "aboveAverage"
            ) {
                let index = numeric.get_or_insert_with(|| numeric_index(sheet));
                let Some(values) = numeric_in_areas(index, &areas, &mut remaining_numeric) else {
                    warnings.insert(format!(
                        "{}: 条件付き書式の数値セル評価が上限を超えました ({})",
                        sheet.name, rule.range
                    ));
                    continue;
                };
                if rule.kind == "aboveAverage" {
                    evaluate_average(rule, values, &mut stopped, &mut patches);
                } else if let Err(e) = evaluate_visual(
                    rule,
                    sheet.right_to_left,
                    si as u32,
                    values,
                    calc,
                    &mut stopped,
                    &mut patches,
                    &mut bars,
                    &mut icons,
                ) {
                    warnings.insert(format!("{}: {e}", sheet.name));
                }
                continue;
            }
            let count = areas
                .iter()
                .map(|&(a, b, z, d)| (z - a + 1) as u64 * (d - b + 1) as u64)
                .sum::<u64>();
            evaluated = evaluated.saturating_add(count);
            if count > 100_000 || evaluated > 1_000_000 {
                warnings.insert(format!(
                    "{}: 大きな条件付き書式範囲の評価は未対応です ({})",
                    sheet.name, rule.range
                ));
                continue;
            }
            let marker = Dxf {
                fill: Some(Fill {
                    color: Color::Rgb(MARKER.into()),
                }),
                ..Default::default()
            };
            let input = match condition(rule, marker) {
                Ok(v) => v,
                Err(e) => {
                    warnings.insert(format!("{}: {e}", sheet.name));
                    continue;
                }
            };
            if let Err(e) = calc.add_conditional_formatting(si as u32, &rule.range, input) {
                warnings.insert(format!("{}: {e}", sheet.name));
                continue;
            }
            calc.evaluate_conditional_formatting();
            let mut visited = BTreeSet::new();
            for &(a, b, z, d) in &areas {
                for r in a..=z {
                    for c in b..=d {
                        let addr = address(r, c);
                        if stopped.contains(&addr) || !visited.insert(addr.clone()) {
                            continue;
                        }
                        let matched = calc
                            .get_extended_style_for_cell(si as u32, r as i32, c as i32)
                            .is_ok_and(|s| s.style.fill.color == Color::Rgb(MARKER.into()));
                        if matched {
                            let outline;
                            let format = if rule.outline_borders {
                                outline =
                                    outline_format(&rule.format, &areas, (r, c), (a, b, z, d));
                                &outline
                            } else {
                                &rule.format
                            };
                            merge_first(
                                patches.entry(addr.clone()).or_default(),
                                format,
                                rule.priority,
                            );
                            if rule.stop_if_true {
                                stopped.insert(addr);
                            }
                        }
                    }
                }
            }
            let _ = calc.delete_conditional_formatting(si as u32, 0);
        }
        for (addr, pivot) in pivot_styles.remove(&si).into_iter().flatten() {
            merge_with_priority(patches.entry(addr).or_default(), &pivot, None);
        }
        for (addr, patch) in patches {
            let mut cell = parse_address(&addr)
                .and_then(|(row, col)| sheet.cell_with_defaults(row, col))
                .cloned()
                .unwrap_or_default();
            if patch.borders != DifferentialBorders::default() {
                conditional_borders.insert(addr.clone(), patch.borders.clone());
            }
            apply(&mut cell.style, &patch);
            cell.relative_indent = patch.relative_indent.unwrap_or(0);
            // The conditional cell is a display copy. A differential font
            // property applies to the whole cell, including rich text runs.
            for run in &mut cell.rich_text_runs {
                if patch.color.is_some() {
                    run.color = None;
                }
                if patch.bold.is_some() {
                    run.bold = None;
                }
                if patch.italic.is_some() {
                    run.italic = None;
                }
                if patch.strike.is_some() {
                    run.strike = None;
                }
                if patch.underline.is_some() {
                    run.underline = None;
                }
            }
            if cell.value_type == 1 {
                cell.display = crate::number_format::numeric_in(
                    &cell.value,
                    &cell.style.number_format,
                    sheet.date_system,
                );
            } else if cell.value_type == 2 {
                cell.display = crate::number_format::text(&cell.value, &cell.style.number_format);
            }
            cell.display_color = patch.color.or_else(|| {
                crate::number_format::color(
                    &cell.value,
                    cell.value_type,
                    &cell.style.number_format,
                    palette,
                )
            });
            conditional_cells.insert(addr, cell);
        }
        sheet.conditional_cells = std::sync::Arc::new(conditional_cells);
        sheet.conditional_bars = std::sync::Arc::new(bars);
        sheet.conditional_icons = std::sync::Arc::new(icons);
        sheet.conditional_borders = std::sync::Arc::new(conditional_borders);
    }
    warnings.into_iter().collect()
}
