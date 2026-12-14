use super::*;
use crate::date_format::{DateSystem, iso_cell_in, iso_timestamp_from_serial};
use ironcalc_base::{ScaledProduct, ScaledSum};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

const UNSUPPORTED: &str = "このピボットの元データまたは集計の構成には対応していません";
const UNSUPPORTED_DETAIL: &str = "このピボットの配置や保存済みのデータからは明細を表示できません";
const UNSUPPORTED_LAYOUT_CHANGE: &str =
    "分類・出力位置・元データの型が変わったか、対応範囲外のため再集計できません";

#[derive(Debug, Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub enum Aggregate {
    Sum,
    Average,
    Min,
    Max,
    Count,
    CountNumbers,
    Product,
    Dispersion { sample: bool, deviation: bool },
}

impl Aggregate {
    pub(super) fn uses_source_number_format(self) -> bool {
        matches!(
            self,
            Self::Sum
                | Self::Average
                | Self::Min
                | Self::Max
                | Self::Product
                | Self::Dispersion {
                    deviation: true,
                    ..
                }
        )
    }

    pub(crate) const UI_CODES: [Self; 11] = [
        Self::Sum,
        Self::Average,
        Self::Count,
        Self::CountNumbers,
        Self::Min,
        Self::Max,
        Self::Product,
        Self::Dispersion {
            sample: true,
            deviation: false,
        },
        Self::Dispersion {
            sample: false,
            deviation: false,
        },
        Self::Dispersion {
            sample: true,
            deviation: true,
        },
        Self::Dispersion {
            sample: false,
            deviation: true,
        },
    ];

    pub(super) fn xml(self) -> &'static str {
        match self {
            Self::Sum => "sum",
            Self::Average => "average",
            Self::Count => "count",
            Self::CountNumbers => "countNums",
            Self::Min => "min",
            Self::Max => "max",
            Self::Product => "product",
            Self::Dispersion {
                sample: true,
                deviation: false,
            } => "var",
            Self::Dispersion {
                sample: false,
                deviation: false,
            } => "varp",
            Self::Dispersion {
                sample: true,
                deviation: true,
            } => "stdDev",
            Self::Dispersion {
                sample: false,
                deviation: true,
            } => "stdDevp",
        }
    }
}

impl std::fmt::Display for Aggregate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Sum => "合計",
            Self::Average => "平均",
            Self::Count => "個数",
            Self::CountNumbers => "数値の個数",
            Self::Min => "最小値",
            Self::Max => "最大値",
            Self::Product => "積",
            Self::Dispersion {
                sample: true,
                deviation: false,
            } => "標本分散",
            Self::Dispersion {
                sample: false,
                deviation: false,
            } => "母分散",
            Self::Dispersion {
                sample: true,
                deviation: true,
            } => "標本標準偏差",
            Self::Dispersion {
                sample: false,
                deviation: true,
            } => "母標準偏差",
        })
    }
}

#[derive(Clone, Copy)]
enum SampleValue {
    Number(f64),
    NonNumeric,
    Blank,
}
type Sample = [SampleValue; 2];

struct Fields<'a> {
    rows: Vec<usize>,
    values: Vec<ValueField>,
    vertical: Option<VerticalValues<'a>>,
    filters: BTreeMap<usize, ItemFilter>,
    label_filters: BTreeMap<usize, LabelFilter>,
    value_filters: Vec<ValueFilter>,
    row_items: Option<(&'a Element, &'a Element)>,
    hierarchy_labels: Vec<&'a Element>,
    first_data_col: u32,
    column_axis: Option<ColumnAxis<'a>>,
}
struct ColumnAxis<'a> {
    index: usize,
    items: &'a Element,
    labels: &'a Element,
    first_data_row: u32,
    measures_on_rows: bool,
    measures_outer: bool,
}
struct ValueFilter {
    field: usize,
    order: Option<u32>,
    measure: usize,
    rule: ValueRule,
}
enum ValueRule {
    Compare(ValueComparison, f64),
    Range { low: f64, high: f64, negate: bool },
    Rank { limit: RankLimit, top: bool },
}
#[derive(Clone, Copy)]
enum RankLimit {
    Count(usize),
    Percent(f64),
    Sum(f64),
}
enum CaptionFilter {
    Pattern {
        pattern: regex::Regex,
        negate: bool,
    },
    Ordered {
        comparison: ValueComparison,
        threshold: String,
    },
    Range {
        low: String,
        high: String,
        negate: bool,
    },
}
enum LabelFilter {
    Caption(CaptionFilter),
    Date {
        rule: ValueRule,
        whole_day: bool,
    },
    DateMonths(std::ops::RangeInclusive<u32>),
    RelativeDate {
        saved: std::ops::Range<f64>,
        update: Option<RelativeDateUpdate>,
    },
}
struct RelativeDateUpdate {
    current: std::ops::Range<f64>,
    dates: [chrono::NaiveDate; 2],
}
enum ItemFilter {
    All,
    Single(usize),
    Multiple(BTreeMap<usize, bool>, bool),
}
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
enum FilterKey<'a> {
    Blank,
    Number(u64),
    Date(u64),
    Text(Cow<'a, str>),
    Boolean(bool),
    Error(&'a str),
}
#[derive(Clone, Eq, PartialEq)]
pub(super) enum RowKey {
    Blank,
    Text(String),
    Number(u64),
    Date(u64),
    Boolean(bool),
    Error(String),
}

impl Ord for RowKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Text(left), Self::Text(right)) | (Self::Error(left), Self::Error(right)) => {
                left.cmp(right)
            }
            (Self::Number(left), Self::Number(right)) | (Self::Date(left), Self::Date(right)) => {
                f64::from_bits(*left).total_cmp(&f64::from_bits(*right))
            }
            (Self::Boolean(left), Self::Boolean(right)) => left.cmp(right),
            _ => self.type_order().cmp(&other.type_order()),
        }
    }
}

impl PartialOrd for RowKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl RowKey {
    fn type_order(&self) -> u8 {
        match self {
            Self::Blank => 0,
            Self::Text(_) => 1,
            Self::Number(_) => 2,
            Self::Date(_) => 3,
            Self::Boolean(_) => 4,
            Self::Error(_) => 5,
        }
    }

    fn from_cell(cell: &Cell) -> Option<Self> {
        if cell.input.starts_with('=') {
            return None;
        }
        Self::from_calculated(cell)
    }

    fn from_calculated(cell: &Cell) -> Option<Self> {
        match cell.value_type {
            2 => Some(Self::Text(cell.value.clone())),
            4 => match cell.value.as_str() {
                "TRUE" => Some(Self::Boolean(true)),
                "FALSE" => Some(Self::Boolean(false)),
                _ => None,
            },
            16 => {
                ironcalc_base::expressions::token::get_error_by_english_name(&cell.value)?;
                Some(Self::Error(cell.value.clone()))
            }
            _ => Some(Self::Number(number_key(cell.number()?))),
        }
    }

    fn from_source(cell: &Cell, system: DateSystem) -> Option<(Self, Option<String>)> {
        Self::from_source_with_date_hint(cell, system, false)
    }

    fn from_source_with_date_hint(
        cell: &Cell,
        system: DateSystem,
        cached_date: bool,
    ) -> Option<(Self, Option<String>)> {
        let value = Self::from_calculated(cell)?;
        if let Self::Number(bits) = value {
            let number = f64::from_bits(bits);
            let format = &cell.style.number_format;
            let retain_date = cached_date && super::retains_cached_date_format(cell);
            if (retain_date || crate::number_format::is_calendar_number(number, format))
                && let Some(timestamp) = iso_timestamp_from_serial(number, system)
            {
                return Some((
                    Self::Date(number_key(cache_date_serial(&timestamp)?)),
                    Some(timestamp),
                ));
            }
        }
        Some((value, None))
    }

    fn sample(&self) -> Option<SampleValue> {
        Some(match self {
            Self::Blank => SampleValue::Blank,
            Self::Number(bits) => SampleValue::Number(f64::from_bits(*bits)),
            Self::Text(_) | Self::Boolean(_) | Self::Error(_) => SampleValue::NonNumeric,
            Self::Date(_) => return None,
        })
    }

    fn cache_item(&self, parent: &Element) -> Option<Element> {
        Some(match self {
            Self::Blank => parent.new_child("m"),
            Self::Number(bits) => parent
                .new_child("n")
                .with("v", &f64::from_bits(*bits).to_string()),
            Self::Text(value) => parent.new_child("s").with("v", &encode_cache_text(value)),
            Self::Boolean(value) => parent
                .new_child("b")
                .with("v", if *value { "1" } else { "0" }),
            Self::Error(value) => parent.new_child("e").with("v", value),
            Self::Date(bits) => parent.new_child("d").with(
                "v",
                &iso_timestamp_from_serial(f64::from_bits(*bits), DateSystem::Excel1900)?,
            ),
        })
    }

    fn cache_item_with_timestamp(
        &self,
        parent: &Element,
        timestamp: Option<&str>,
    ) -> Option<Element> {
        if let Some(timestamp) = timestamp {
            return Some(parent.new_child("d").with("v", timestamp));
        }
        self.cache_item(parent)
    }

    pub(super) fn from_item(item: &Element) -> Option<Self> {
        match filter_key(item)? {
            FilterKey::Blank => Some(Self::Blank),
            FilterKey::Text(value) => Some(Self::Text(value.into_owned())),
            FilterKey::Number(value) => Some(Self::Number(value)),
            FilterKey::Date(value) => Some(Self::Date(value)),
            FilterKey::Boolean(value) => Some(Self::Boolean(value)),
            FilterKey::Error(value) => {
                ironcalc_base::expressions::token::get_error_by_english_name(value)?;
                Some(Self::Error(value.into()))
            }
        }
    }
}

#[test]
fn source_date_uses_the_selected_number_format_section() {
    for system in [DateSystem::Excel1900, DateSystem::Excel1904] {
        let serial = iso_cell_in("2026-11-15", system).unwrap().0;
        let mut cell = Cell {
            value: serial.to_string(),
            value_type: 1,
            ..Cell::default()
        };
        cell.style.number_format = "[>=100]yyyy年m月d日;0".into();
        assert!(matches!(
            RowKey::from_source(&cell, system),
            Some((RowKey::Date(_), Some(timestamp))) if timestamp == "2026-11-15T00:00:00"
        ));
        cell.value = "10".into();
        assert!(matches!(
            RowKey::from_source(&cell, system),
            Some((RowKey::Number(_), None))
        ));
    }
}

pub(super) fn source_cache_item(
    parent: &Element,
    cell: Option<&Cell>,
    system: DateSystem,
) -> Option<Element> {
    let (value, timestamp) = match cell {
        Some(cell) if !cell.input.is_empty() || !cell.value.is_empty() => {
            RowKey::from_source(cell, system)?
        }
        _ => (RowKey::Blank, None),
    };
    value.cache_item_with_timestamp(parent, timestamp.as_deref())
}
struct VerticalValues<'a> {
    items: &'a Element,
    labels: &'a Element,
    first_data_row: u32,
    first_data_col: u32,
}
struct ValueField {
    index: usize,
    caption: Option<String>,
    aggregate: Aggregate,
    aggregate_after: Option<Aggregate>,
    display: DisplayMode,
    display_after: Option<DisplayMode>,
    number_format_edit: bool,
    number_format_id: Option<u32>,
}

impl ValueField {
    fn is_edited(&self) -> bool {
        self.display_after.is_some() || self.aggregate_after.is_some() || self.number_format_edit
    }

    fn aggregates(&self) -> [Aggregate; 2] {
        [
            self.aggregate,
            self.aggregate_after.unwrap_or(self.aggregate),
        ]
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum DisplayMode {
    Normal,
    GrandPercent,
    ColumnPercent,
    RowPercent,
    Index,
}

impl DisplayMode {
    fn is_percent(self) -> bool {
        matches!(
            self,
            Self::GrandPercent | Self::ColumnPercent | Self::RowPercent
        )
    }
    fn xml(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::GrandPercent => "percentOfTotal",
            Self::ColumnPercent => "percentOfCol",
            Self::RowPercent => "percentOfRow",
            Self::Index => "index",
        }
    }
}

struct OutputValues<'a> {
    fields: &'a [&'a ValueField],
    totals: &'a [Accumulator],
}

type DisplayValues = [Option<f64>; 2];
const DIVISION_ERROR: &str = "#DIV/0!";
const NUMERIC_ERROR: &str = "#NUM!";
type OutputError = (u32, u32, &'static str);

fn output_error(value: Option<f64>) -> Option<&'static str> {
    match value {
        Some(value) if value.is_finite() => None,
        Some(_) => Some(NUMERIC_ERROR),
        None => Some(DIVISION_ERROR),
    }
}

impl OutputValues<'_> {
    fn result(&self, metric: usize, summary: &Accumulator) -> Option<DisplayValues> {
        let field = self.fields.get(metric)?;
        let calculate = |mode| match mode {
            DisplayMode::Normal => Some(summary.display_result()),
            DisplayMode::GrandPercent | DisplayMode::ColumnPercent => {
                percent(summary, self.totals.get(metric)?)
            }
            DisplayMode::RowPercent => percent(summary, summary),
            DisplayMode::Index => {
                let grand = self.totals.get(metric)?;
                pivot_index(summary, summary, grand, grand)
            }
        };
        let before = calculate(field.display)?;
        let after = match field.display_after {
            Some(mode) => calculate(mode)?[1],
            None => before[1],
        };
        Some([before[0], after])
    }
}

fn percent(summary: &Accumulator, denominator: &Accumulator) -> Option<DisplayValues> {
    let values = summary.display_result();
    let totals = denominator.display_result();
    Some(std::array::from_fn(|index| {
        let value = values[index]?;
        let total = totals[index]?;
        let (Some(value), Some(total)) = (
            summary.scaled_display_value(index, value),
            denominator.scaled_display_value(index, total),
        ) else {
            return Some(f64::NAN);
        };
        value.ratio(total)
    }))
}

fn pivot_index(
    summary: &Accumulator,
    row: &Accumulator,
    column: &Accumulator,
    grand: &Accumulator,
) -> Option<DisplayValues> {
    let [values, rows, columns, totals] =
        [summary, row, column, grand].map(Accumulator::display_result);
    Some(std::array::from_fn(|side| {
        let operands = [values[side]?, totals[side]?, rows[side]?, columns[side]?];
        let summaries = [summary, grand, row, column];
        let [
            Some(mut numerator),
            Some(grand),
            Some(mut denominator),
            Some(column),
        ] = std::array::from_fn(|index| {
            summaries[index].scaled_display_value(side, operands[index])
        })
        else {
            return Some(f64::NAN);
        };
        numerator.multiply(grand);
        denominator.multiply(column);
        numerator.ratio(denominator)
    }))
}

pub(super) struct Accumulator {
    aggregates: [Aggregate; 2],
    values: [f64; 2],
    squared_deviations: [f64; 2],
    dispersion_scales: [f64; 2],
    dispersion_origins: [f64; 2],
    count: [u32; 2],
    products: [ScaledProduct; 2],
    sums: [ScaledSum; 2],
}

impl Accumulator {
    pub(super) fn initial(aggregate: Aggregate) -> Self {
        Self::new([aggregate; 2])
    }

    pub(super) fn push_initial(&mut self, item: &Element, system: DateSystem) -> Option<()> {
        let key = RowKey::from_item(item)?;
        let sample = match key {
            RowKey::Error(_)
                if !matches!(
                    self.aggregates[0],
                    Aggregate::Count | Aggregate::CountNumbers
                ) =>
            {
                return None;
            }
            RowKey::Date(_) => SampleValue::Number(iso_cell_in(item.attr("v")?.trim(), system)?.0),
            _ => key.sample()?,
        };
        self.push([sample; 2]);
        Some(())
    }

    pub(super) fn write_initial(&self, cell: &mut Cell) -> Option<()> {
        cell.input = match self.display_result()[0] {
            Some(value) if value.is_finite() => value.to_string(),
            Some(_) => NUMERIC_ERROR.into(),
            None => DIVISION_ERROR.into(),
        };
        Some(())
    }

    fn new(aggregates: [Aggregate; 2]) -> Self {
        Self {
            aggregates,
            values: aggregates.map(|aggregate| {
                if aggregate == Aggregate::Average {
                    f64::NAN
                } else {
                    0.
                }
            }),
            squared_deviations: [0.; 2],
            dispersion_scales: [0.; 2],
            dispersion_origins: [0.; 2],
            count: [0; 2],
            products: [ScaledProduct::ONE; 2],
            sums: [ScaledSum::ZERO; 2],
        }
    }

    fn push(&mut self, sample: Sample) {
        let values = self
            .aggregates
            .into_iter()
            .zip(sample)
            .map(|(aggregate, value)| match (aggregate, value) {
                (Aggregate::Count, SampleValue::Blank) => None,
                (Aggregate::Count, _) | (Aggregate::CountNumbers, SampleValue::Number(_)) => {
                    Some(1.)
                }
                (_, SampleValue::Number(value)) => Some(value),
                _ => None,
            });
        for (side, ((((total, deviations), count), value), aggregate)) in self
            .values
            .iter_mut()
            .zip(&mut self.squared_deviations)
            .zip(&mut self.count)
            .zip(values)
            .zip(self.aggregates)
            .enumerate()
        {
            let Some(mut value) = value else { continue };
            *count += 1;
            if aggregate == Aggregate::Product {
                self.products[side].multiply(ScaledProduct::from_value(value));
                continue;
            }
            if matches!(aggregate, Aggregate::Sum | Aggregate::Average) {
                self.sums[side].add(value);
                continue;
            }
            if matches!(aggregate, Aggregate::Dispersion { .. }) {
                let scale = &mut self.dispersion_scales[side];
                if value.abs() >= *scale * 2. && value != 0. {
                    let magnitude = ScaledProduct::from_value(value).exponent;
                    let next_scale = if magnitude < -1022 {
                        f64::from_bits(1 << (magnitude + 1074))
                    } else {
                        f64::from_bits(((magnitude + 1023) as u64) << 52)
                    };
                    let ratio = *scale / next_scale;
                    self.dispersion_origins[side] *= ratio;
                    *total *= ratio;
                    *deviations *= ratio * ratio;
                    *scale = next_scale;
                }
                if *scale != 0. {
                    value /= *scale;
                }
                if *count == 1 {
                    self.dispersion_origins[side] = value;
                }
                value -= self.dispersion_origins[side];
            }
            if *count == 1 {
                *total = value;
                continue;
            }
            let count = f64::from(*count);
            *total = match aggregate {
                Aggregate::Sum | Aggregate::Average => unreachable!(),
                Aggregate::Min => total.min(value),
                Aggregate::Max => total.max(value),
                Aggregate::Count | Aggregate::CountNumbers => count,
                Aggregate::Product => unreachable!(),
                Aggregate::Dispersion { .. } => {
                    let delta = value - *total;
                    *deviations += delta * delta * ((count - 1.) / count);
                    *total + delta / count
                }
            };
        }
    }

    fn merge(&mut self, group: &Self) {
        self.merge_selected(group, [true; 2]);
    }

    fn merge_selected(&mut self, group: &Self, included: [bool; 2]) {
        for (side, include) in included.into_iter().enumerate() {
            let group_count = group.count[side];
            if !include || group_count == 0 {
                continue;
            }
            if self.aggregates[side] == Aggregate::Product {
                self.products[side].multiply(group.products[side]);
                self.count[side] += group_count;
                continue;
            }
            let total = &mut self.values[side];
            let deviations = &mut self.squared_deviations[side];
            let count = &mut self.count[side];
            let mut value = group.values[side];
            let mut group_deviations = group.squared_deviations[side];
            if matches!(self.aggregates[side], Aggregate::Dispersion { .. }) {
                let scale = &mut self.dispersion_scales[side];
                let incoming = group.dispersion_scales[side];
                let common = scale.max(incoming);
                if common != 0. {
                    let ratio = *scale / common;
                    self.dispersion_origins[side] *= ratio;
                    *total *= ratio;
                    *deviations *= ratio * ratio;
                    let ratio = incoming / common;
                    value *= ratio;
                    let origin = group.dispersion_origins[side] * ratio;
                    if *count == 0 {
                        self.dispersion_origins[side] = origin;
                    }
                    value += origin - self.dispersion_origins[side];
                    group_deviations *= ratio * ratio;
                    *scale = common;
                }
            }
            if matches!(self.aggregates[side], Aggregate::Sum | Aggregate::Average) {
                self.sums[side].merge(group.sums[side]);
                *count += group_count;
                continue;
            }
            if *count == 0 {
                *total = value;
                *deviations = group_deviations;
                *count = group_count;
                continue;
            }
            let previous = f64::from(*count);
            *count += group_count;
            let weight = f64::from(group_count) / f64::from(*count);
            *total = match self.aggregates[side] {
                Aggregate::Sum | Aggregate::Average => unreachable!(),
                Aggregate::Count | Aggregate::CountNumbers => *total + value,
                Aggregate::Min => total.min(value),
                Aggregate::Max => total.max(value),
                Aggregate::Product => unreachable!(),
                Aggregate::Dispersion { .. } => {
                    let delta = value - *total;
                    *deviations += group_deviations + delta * delta * (previous * weight);
                    *total + delta * weight
                }
            };
        }
    }

    fn result(&self) -> [f64; 2] {
        std::array::from_fn(|side| {
            if self.aggregates[side] == Aggregate::Sum {
                return self.sums[side].divided_by(1.);
            }
            if self.aggregates[side] == Aggregate::Average && self.count[side] != 0 {
                return self.sums[side].divided_by(f64::from(self.count[side]));
            }
            if self.aggregates[side] == Aggregate::Product && self.count[side] != 0 {
                return self.products[side].value();
            }
            let Aggregate::Dispersion { sample, deviation } = self.aggregates[side] else {
                return self.values[side];
            };
            self.scaled_dispersion(side, sample, deviation)
                .map_or(f64::NAN, ScaledProduct::value)
        })
    }

    fn scaled_dispersion(
        &self,
        side: usize,
        sample: bool,
        deviation: bool,
    ) -> Option<ScaledProduct> {
        let divisor = self.count[side].saturating_sub(u32::from(sample));
        let variance = self.squared_deviations[side] / f64::from(divisor);
        if !variance.is_finite() {
            return None;
        }
        let scale = ScaledProduct::from_value(self.dispersion_scales[side]);
        let mut result =
            ScaledProduct::from_value(if deviation { variance.sqrt() } else { variance });
        result.multiply(scale);
        if !deviation {
            result.multiply(scale);
        }
        Some(result)
    }

    fn scaled_display_value(&self, side: usize, value: f64) -> Option<ScaledProduct> {
        match self.aggregates[side] {
            Aggregate::Product if self.count[side] != 0 => Some(self.products[side]),
            Aggregate::Sum if !value.is_finite() => self.sums[side].scaled(),
            Aggregate::Average if self.count[side] != 0 => self.sums[side]
                .scaled()?
                .divided_by(ScaledProduct::from_value(f64::from(self.count[side]))),
            Aggregate::Dispersion { sample, deviation } => {
                self.scaled_dispersion(side, sample, deviation)
            }
            _ => value.is_finite().then(|| ScaledProduct::from_value(value)),
        }
    }

    fn display_result(&self) -> DisplayValues {
        let values = self.result();
        std::array::from_fn(|side| match self.aggregates[side] {
            Aggregate::Average if self.count[side] == 0 => None,
            Aggregate::Dispersion { sample, .. } if self.count[side] <= u32::from(sample) => None,
            _ => Some(values[side]),
        })
    }
}

#[test]
fn pivot_average_ratios_survive_rounding_to_zero() {
    let mut group = Accumulator::initial(Aggregate::Average);
    for value in [f64::from_bits(1), 0.] {
        group.push([SampleValue::Number(value); 2]);
    }
    assert_eq!(group.display_result(), [Some(0.); 2]);
    assert_eq!(percent(&group, &group).unwrap(), [Some(1.); 2]);
    assert_eq!(
        pivot_index(&group, &group, &group, &group).unwrap(),
        [Some(1.); 2]
    );
}

#[test]
fn pivot_dispersion_ratios_survive_overflow_and_underflow() {
    for magnitude in [1e308, 1e-200] {
        let mut group = Accumulator::initial(Aggregate::Dispersion {
            sample: false,
            deviation: false,
        });
        for value in [-magnitude, magnitude] {
            group.push([SampleValue::Number(value); 2]);
        }
        assert_eq!(percent(&group, &group).unwrap(), [Some(1.); 2]);
        assert_eq!(
            pivot_index(&group, &group, &group, &group).unwrap(),
            [Some(1.); 2]
        );
    }
}

#[test]
fn pivot_product_ratios_keep_the_unrounded_exponent() {
    let product = |value| {
        let mut accumulator = Accumulator::initial(Aggregate::Product);
        for _ in 0..2 {
            accumulator.push([SampleValue::Number(value); 2]);
        }
        accumulator
    };
    for value in [1e200, 1e-200] {
        let group = product(value);
        assert_eq!(percent(&group, &group).unwrap(), [Some(1.); 2]);
        assert_eq!(
            pivot_index(&group, &group, &group, &group).unwrap(),
            [Some(1.); 2]
        );
    }
    let empty = Accumulator::initial(Aggregate::Product);
    let group = product(2.);
    assert_eq!(percent(&group, &empty).unwrap(), [None; 2]);
}

#[test]
fn pivot_display_index_avoids_intermediate_overflow_and_underflow() {
    let summary = |value| {
        let mut summary = Accumulator::initial(Aggregate::Sum);
        summary.push([SampleValue::Number(value); 2]);
        summary
    };
    let large = summary(1e308);
    let small = summary(1e-308);
    let zero = summary(0.);
    assert_eq!(
        pivot_index(&large, &small, &large, &small),
        Some([Some(1.); 2])
    );
    assert_eq!(pivot_index(&large, &zero, &large, &small), Some([None; 2]));
    let values = pivot_index(&large, &small, &small, &large).unwrap();
    assert_eq!(values.map(output_error), [Some(NUMERIC_ERROR); 2]);
    assert_eq!(
        percent(&large, &small).unwrap().map(output_error),
        [Some(NUMERIC_ERROR); 2]
    );
}

#[test]
fn pivot_sum_and_average_recover_after_merging_overflowing_groups() {
    let aggregates = [Aggregate::Sum, Aggregate::Average];
    let mut positive = Accumulator::new(aggregates);
    let mut negative = Accumulator::new(aggregates);
    for value in [1e308, 1e308, 4.] {
        positive.push([SampleValue::Number(value); 2]);
    }
    for value in [-1e308, -1e308] {
        negative.push([SampleValue::Number(value); 2]);
    }
    assert_eq!(
        output_error(positive.display_result()[0]),
        Some(NUMERIC_ERROR)
    );
    assert_eq!(percent(&positive, &positive).unwrap()[0], Some(1.));
    assert_eq!(percent(&negative, &positive).unwrap()[0], Some(-1.));
    assert_eq!(
        pivot_index(&positive, &positive, &negative, &negative).unwrap()[0],
        Some(1.)
    );
    positive.merge(&negative);
    assert_eq!(positive.display_result(), [Some(4.), Some(0.8)]);
}

#[test]
fn pivot_variance_preserves_small_differences_when_groups_merge() {
    let aggregate = Aggregate::Dispersion {
        sample: false,
        deviation: false,
    };
    let base = (1_u64 << 52) as f64;
    let mut first = Accumulator::initial(aggregate);
    let mut second = Accumulator::initial(aggregate);
    for value in [base, base + 1.] {
        first.push([SampleValue::Number(value); 2]);
    }
    second.push([SampleValue::Number(base + 2.); 2]);
    let mut total = Accumulator::initial(aggregate);
    total.merge(&first);
    total.merge(&second);
    assert!((total.result()[0] - 2. / 3.).abs() < 1e-15);
}

#[test]
fn pivot_variance_rounds_only_after_restoring_the_original_scale() {
    let aggregate = Aggregate::Dispersion {
        sample: false,
        deviation: false,
    };
    let mut group = Accumulator::initial(aggregate);
    let value = f64::MIN_POSITIVE.sqrt() / (1_u64 << 26) as f64;
    for sample in [-value, value] {
        group.push([SampleValue::Number(sample); 2]);
    }
    assert_eq!(group.display_result()[0].unwrap().to_bits(), 1);
    let mut large = Accumulator::initial(aggregate);
    for sample in [-1e154, 1e154] {
        large.push([SampleValue::Number(sample); 2]);
    }
    assert_eq!(large.display_result()[0], Some(1e308));
}

#[test]
fn pivot_population_deviation_handles_extreme_magnitudes() {
    let aggregate = Aggregate::Dispersion {
        sample: false,
        deviation: true,
    };
    for value in [1e308, 1e-300] {
        let mut left = Accumulator::initial(aggregate);
        let mut right = Accumulator::initial(aggregate);
        left.push([SampleValue::Number(-value); 2]);
        right.push([SampleValue::Number(value); 2]);
        left.merge(&right);
        assert_eq!(left.display_result()[0], Some(value));
        right.push([SampleValue::Number(-value); 2]);
        assert_eq!(right.display_result()[0], Some(value));
    }
    let base = 1e16_f64;
    for values in [[base, base.next_up()], [base.next_up(), base]] {
        let mut group = Accumulator::initial(aggregate);
        for value in values {
            group.push([SampleValue::Number(value); 2]);
        }
        assert_eq!(group.display_result()[0], Some(1.));
    }
}

#[test]
fn pivot_average_keeps_small_terms_and_falls_back_for_overflowing_sums() {
    let mut first = Accumulator::initial(Aggregate::Average);
    for value in [1e16, 1.] {
        first.push([SampleValue::Number(value); 2]);
    }
    let mut second = Accumulator::initial(Aggregate::Average);
    second.push([SampleValue::Number(-1e16); 2]);
    second.merge(&first);
    assert_eq!(second.display_result()[0], Some(1. / 3.));
    let mut large = Accumulator::initial(Aggregate::Average);
    for _ in 0..2 {
        large.push([SampleValue::Number(1e308); 2]);
    }
    assert_eq!(large.display_result()[0], Some(1e308));
    let mut maximum = Accumulator::initial(Aggregate::Average);
    for _ in 0..3 {
        maximum.push([SampleValue::Number(f64::MAX); 2]);
    }
    let mut total = Accumulator::initial(Aggregate::Average);
    total.push([SampleValue::Number(f64::MAX); 2]);
    total.merge(&maximum);
    assert_eq!(maximum.display_result()[0], Some(f64::MAX));
    assert_eq!(total.display_result()[0], Some(f64::MAX));
}

#[test]
fn pivot_sum_keeps_small_values_when_large_values_cancel() {
    let mut first = Accumulator::initial(Aggregate::Sum);
    for value in [1e16, 1.] {
        first.push([SampleValue::Number(value); 2]);
    }
    let mut second = Accumulator::initial(Aggregate::Sum);
    second.push([SampleValue::Number(-1e16); 2]);
    second.merge(&first);
    assert_eq!(second.display_result()[0], Some(1.));
    first.push([SampleValue::Number(-1e16); 2]);
    assert_eq!(first.display_result()[0], Some(1.));
}

#[test]
fn pivot_product_with_zero_survives_overflow_in_a_group() {
    let mut group = Accumulator::initial(Aggregate::Product);
    for value in [1e308, 2.] {
        group.push([SampleValue::Number(value); 2]);
    }
    let mut total = Accumulator::initial(Aggregate::Product);
    total.push([SampleValue::Number(0.); 2]);
    total.merge(&group);
    assert_eq!(total.display_result()[0], Some(0.));
    group.push([SampleValue::Number(0.); 2]);
    assert_eq!(group.display_result()[0], Some(0.));
}

#[test]
fn pivot_product_rounds_subnormal_results_at_the_binary_midpoint() {
    let smallest = f64::from_bits(1);
    for (factor, expected_bits) in [
        (0.5, 0.0_f64.to_bits()),
        (0.75, smallest.to_bits()),
        (-0.25, (-0.0_f64).to_bits()),
        (-0.75, (-smallest).to_bits()),
        (1.5, f64::from_bits(2).to_bits()),
    ] {
        let mut product = ScaledProduct::from_value(smallest);
        product.multiply(ScaledProduct::from_value(factor));
        assert_eq!(product.value().to_bits(), expected_bits, "{factor}");
    }
}

#[test]
fn pivot_product_recovers_from_intermediate_overflow_and_underflow() {
    for (values, last, expected) in [
        ([1e308, 2.], 0.25, 5e307),
        ([1e-300, 1e-100], -1e100, -1e-300),
    ] {
        let mut group = Accumulator::initial(Aggregate::Product);
        for value in values {
            group.push([SampleValue::Number(value); 2]);
        }
        let mut total = Accumulator::initial(Aggregate::Product);
        total.push([SampleValue::Number(last); 2]);
        total.merge(&group);
        assert!((total.display_result()[0].unwrap() / expected - 1.).abs() < 1e-14);
        group.push([SampleValue::Number(last); 2]);
        assert_eq!(group.display_result(), total.display_result());
    }
}

pub(crate) struct RefreshPlan {
    before: Option<Box<RefreshPlan>>,
    restored_cells: Vec<(usize, u32, u32, Cell)>,
    pub parts: BTreeMap<String, String>,
    pub output: BTreeMap<usize, Vec<(u32, u32, f64)>>,
    errors: BTreeMap<usize, Vec<OutputError>>,
    formats: Vec<(usize, u32, u32, String)>,
    labels: Vec<(usize, u32, u32, OutputLabel)>,
    report_sizes: Vec<(usize, PrintArea, PrintArea)>,
    expansions: Vec<PivotExpansion>,
    contractions: Vec<PivotContraction>,
}

struct PivotExpansion {
    sheet: usize,
    area: PrintArea,
    horizontal: bool,
    totals: u32,
    details: u32,
    detail_template: Option<Vec<Cell>>,
    outer_items: Vec<(u32, bool)>,
}

struct PivotContraction {
    sheet: usize,
    area: PrintArea,
    first_data_row: u32,
    first_data_col: u32,
    kept_rows: Vec<u32>,
    kept_columns: Option<Vec<u32>>,
    column_headings: BTreeMap<u32, u32>,
    row_headings: BTreeMap<u32, u32>,
}

pub(super) struct OutputLabel {
    input: String,
    typed: bool,
    date_format: Option<&'static str>,
}

impl OutputLabel {
    pub(super) fn category(key: &RowKey, system: DateSystem) -> Option<Self> {
        let (input, typed, date_format) = match key {
            RowKey::Text(label) => (format!("'{label}"), false, None),
            RowKey::Blank => ("'(空白)".into(), false, None),
            RowKey::Number(bits) => (f64::from_bits(*bits).to_string(), true, None),
            RowKey::Boolean(value) => (if *value { "TRUE" } else { "FALSE" }.into(), true, None),
            RowKey::Date(bits) => {
                let timestamp =
                    iso_timestamp_from_serial(f64::from_bits(*bits), DateSystem::Excel1900)?;
                let (serial, format) = iso_cell_in(&timestamp, system)?;
                let format = if serial.fract() == 0. {
                    "yyyy-mm-dd"
                } else if (serial.fract() * 86_400_000.).round() == 86_400_000. {
                    // The usual millisecond format would display the next day.
                    "yyyy-mm-dd hh:mm:ss.000000000"
                } else {
                    format
                };
                (serial.to_string(), true, Some(format))
            }
            RowKey::Error(value) => (value.clone(), true, None),
        };
        Some(Self {
            input,
            typed,
            date_format,
        })
    }

    pub(super) fn apply(&self, cell: &mut Cell) {
        let same_text = !self.typed
            && !cell.input.starts_with('=')
            && cell.value_type == 2
            && self.input.strip_prefix('\'') == Some(cell.value.as_str());
        if let Some(format) = self.date_format {
            cell.style.number_format = format.into();
        } else if self.typed && cell.style.number_format == "@" {
            cell.style.number_format = "General".into();
        }
        if !same_text {
            write_pivot_input(cell, self.input.clone());
        }
    }
}

fn write_pivot_input(cell: &mut Cell, input: String) {
    if cell.input == input {
        return;
    }
    if cell.phonetic_text.is_some() {
        cell.clear_phonetic();
    }
    cell.input = input;
}

impl RefreshPlan {
    pub(crate) fn has_changes(&self) -> bool {
        !self.parts.is_empty()
            || self.changes_cells()
            || self.before.as_ref().is_some_and(|plan| plan.has_changes())
    }

    fn changes_cells(&self) -> bool {
        !self.output.is_empty()
            || !self.errors.is_empty()
            || !self.labels.is_empty()
            || !self.formats.is_empty()
            || !self.expansions.is_empty()
            || !self.contractions.is_empty()
            || !self.restored_cells.is_empty()
    }

    pub(crate) fn apply(mut self, doc: &mut Document) {
        if let Some(before) = self.before.take() {
            before.apply(doc);
        }
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        self.apply_cells(sheets);
        doc.pivot_record_edits.extend(self.parts);
        doc.recalculate();
    }

    fn apply_cells(&self, sheets: &mut [Sheet]) {
        apply_contractions(sheets, &self.contractions);
        apply_expansion_styles(sheets, &self.expansions);
        for &(index, old, new) in &self.report_sizes {
            let sheet = &mut sheets[index];
            if let Ok(Some(range)) = resized_report_range(sheet, old, new.2, new.3) {
                sheet.print.range = range;
            }
        }
        for &(sheet, row, col, ref label) in &self.labels {
            label.apply(sheets[sheet].ensure_cell(row, col));
        }
        for (&sheet, cells) in &self.output {
            for &(row, col, value) in cells {
                write_pivot_input(sheets[sheet].ensure_cell(row, col), value.to_string());
            }
        }
        for (&sheet, cells) in &self.errors {
            for &(row, col, error) in cells {
                write_pivot_input(sheets[sheet].ensure_cell(row, col), error.into());
            }
        }
        for &(sheet, row, col, ref code) in &self.formats {
            sheets[sheet]
                .ensure_cell(row, col)
                .style
                .number_format
                .clone_from(code);
        }
        for (sheet, row, col, cell) in &self.restored_cells {
            *sheets[*sheet].ensure_cell(*row, *col) = cell.clone();
        }
    }

    fn trial(&self, doc: &Document) -> Result<Document> {
        let mut candidate = if let Some(before) = &self.before {
            before.trial(doc)?
        } else {
            doc.clone()
        };
        let Content::Sheets(sheets) = &mut candidate.content else {
            return Err(UNSUPPORTED.into());
        };
        self.apply_cells(sheets);
        candidate.pivot_record_edits.extend(self.parts.clone());
        candidate.recalculate();
        Ok(candidate)
    }
}

fn apply_contractions(sheets: &mut [Sheet], contractions: &[PivotContraction]) {
    for contraction in contractions {
        let (top, left, bottom, right) = contraction.area;
        let sheet = &mut sheets[contraction.sheet];
        let columns: Vec<_> = if let Some(kept) = &contraction.kept_columns {
            (left..contraction.first_data_col)
                .chain(kept.iter().copied())
                .collect()
        } else {
            (left..=right).collect()
        };
        let first = contraction.first_data_row;
        let rows = (top..first).chain(contraction.kept_rows.iter().copied());
        for (target_row, source_row) in (top..).zip(rows) {
            for (target_col, &source_col) in (left..).zip(&columns) {
                let source_row = if target_col == left {
                    contraction
                        .row_headings
                        .get(&target_row)
                        .copied()
                        .unwrap_or(source_row)
                } else {
                    source_row
                };
                let source_col = if target_row + 2 == first {
                    contraction
                        .column_headings
                        .get(&target_col)
                        .copied()
                        .unwrap_or(source_col)
                } else {
                    source_col
                };
                if source_row != target_row || source_col != target_col {
                    let source = sheet
                        .cell(source_row, source_col)
                        .cloned()
                        .unwrap_or_else(|| sheet.blank_cell(source_row, source_col));
                    *sheet.ensure_cell(target_row, target_col) = source;
                }
            }
        }
        let new_bottom = first - 1 + contraction.kept_rows.len() as u32;
        let new_right = left - 1 + columns.len() as u32;
        for row in top..=bottom {
            for column in left..=right {
                if row <= new_bottom && column <= new_right {
                    continue;
                }
                *sheet.ensure_cell(row, column) = sheet.blank_cell(row, column);
            }
        }
    }
}

#[test]
fn pivot_result_writes_clear_stale_phonetics() {
    let mut document = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    for column in [1, 2] {
        let cell = sheets[0].ensure_cell(2, column);
        cell.input = "東京".into();
        cell.original_input = Some(cell.input.clone());
        cell.phonetic_text = Some("とうきょう".into());
        cell.show_phonetic = true;
    }
    let plan = RefreshPlan {
        before: None,
        restored_cells: Vec::new(),
        parts: BTreeMap::new(),
        output: BTreeMap::from([(0, vec![(2, 1, 42.)])]),
        errors: BTreeMap::from([(0, vec![(2, 2, "#DIV/0!")])]),
        formats: vec![(0, 2, 1, "0\"件\"".into())],
        labels: Vec::new(),
        report_sizes: Vec::new(),
        expansions: Vec::new(),
        contractions: Vec::new(),
    };
    let trial = plan.trial(&document).unwrap();
    plan.apply(&mut document);
    let Content::Sheets(trial_sheets) = &trial.content else {
        unreachable!()
    };
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    for (column, input) in [(1, "42"), (2, "#DIV/0!")] {
        let cell = sheets[0].cell(2, column).unwrap();
        assert_eq!(cell.input, input);
        assert!(cell.phonetic_text.is_none() && !cell.show_phonetic);
        let preview = trial_sheets[0].cell(2, column).unwrap();
        assert_eq!(preview.display, cell.display);
        assert_eq!(preview.style, cell.style);
        assert_eq!(preview.phonetic_text, cell.phonetic_text);
    }
    assert_eq!(sheets[0].cell(2, 1).unwrap().display, "42件");
}

#[test]
fn pivot_contraction_moves_phonetics_and_clears_vacated_cells() {
    let mut document = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let inherited = crate::model::Style {
        italic: true,
        ..crate::model::Style::default()
    };
    sheets[0].row_styles.insert(3, inherited);
    let cell = sheets[0].ensure_cell(3, 1);
    cell.input = "東京".into();
    cell.original_input = Some("東京".into());
    cell.source_address = Some("A3".into());
    cell.phonetic_text = Some("とうきょう".into());
    cell.show_phonetic = true;
    cell.phonetic_edited = true;
    document.recalculate();
    let mut document =
        crate::formats::xlsx::read(crate::formats::xlsx::write(&document).unwrap()).unwrap();
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    apply_contractions(
        sheets,
        &[PivotContraction {
            sheet: 0,
            area: (1, 1, 3, 2),
            first_data_row: 2,
            kept_rows: vec![3],
            kept_columns: None,
            column_headings: BTreeMap::new(),
            row_headings: BTreeMap::new(),
            first_data_col: 2,
        }],
    );
    let moved = sheets[0].cell(2, 1).unwrap();
    assert_eq!(moved.phonetic_text.as_deref(), Some("とうきょう"));
    assert_eq!(moved.source_address.as_deref(), Some("A3"));
    assert!(moved.show_phonetic);
    let cleared = sheets[0].cell(3, 1).unwrap();
    assert!(
        cleared.input.is_empty()
            && cleared.phonetic_text.is_none()
            && cleared.source_address.is_none()
    );
    assert!(cleared.style.italic);
    let moved_blank = sheets[0].cell(2, 2).unwrap();
    assert!(moved_blank.input.is_empty() && moved_blank.style.italic);
    document.recalculate();
    let mut reopened =
        crate::formats::xlsx::read(crate::formats::xlsx::write(&document).unwrap()).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let moved = sheets[0].cell(2, 1).unwrap();
    assert_eq!(moved.input, "東京");
    assert_eq!(moved.phonetic_text.as_deref(), Some("とうきょう"));
    assert!(moved.show_phonetic);
    assert!(sheets[0].display_cell(3, 1).unwrap().style.italic);
    assert!(sheets[0].display_cell(2, 2).unwrap().style.italic);
    assert!(
        sheets[0]
            .cell(3, 1)
            .is_none_or(|cell| cell.input.is_empty() && cell.phonetic_text.is_none())
    );
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(2, 1);
    cell.value = "東京".into();
    cell.value_type = 2;
    OutputLabel::category(&RowKey::Text("東京".into()), DateSystem::Excel1900)
        .unwrap()
        .apply(cell);
    assert!(cell.has_current_phonetic());
    let moved = sheets[0].ensure_cell(2, 1);
    OutputLabel::category(&RowKey::Text("大阪".into()), DateSystem::Excel1900)
        .unwrap()
        .apply(moved);
    assert!(moved.phonetic_text.is_none() && !moved.show_phonetic);
    reopened.recalculate();
    let reopened =
        crate::formats::xlsx::read(crate::formats::xlsx::write(&reopened).unwrap()).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let changed = sheets[0].cell(2, 1).unwrap();
    assert_eq!(changed.input.trim_start_matches('\''), "大阪");
    assert!(changed.phonetic_text.is_none() && !changed.show_phonetic);
}

#[test]
fn pivot_expansion_keeps_phonetics_on_relocated_totals() {
    let mut sheet = Sheet::new("集計");
    let total = sheet.ensure_cell(3, 1);
    total.input = "総計".into();
    total.value = "総計".into();
    total.value_type = 2;
    total.original_input = Some(total.input.clone());
    total.phonetic_text = Some("そうけい".into());
    total.show_phonetic = true;
    let mut sheets = [sheet];
    apply_expansion_styles(
        &mut sheets,
        &[PivotExpansion {
            sheet: 0,
            area: (4, 1, 4, 2),
            horizontal: false,
            totals: 1,
            details: 1,
            detail_template: None,
            outer_items: Vec::new(),
        }],
    );
    let label = |text: &str| {
        OutputLabel::category(&RowKey::Text(text.into()), DateSystem::Excel1900).unwrap()
    };
    label("総計").apply(sheets[0].ensure_cell(3, 1));
    label("総計").apply(sheets[0].ensure_cell(4, 1));
    assert!(sheets[0].cell(3, 1).unwrap().phonetic_text.is_none());
    assert!(sheets[0].cell(4, 1).unwrap().has_current_phonetic());
}

fn apply_expansion_styles(sheets: &mut [Sheet], expansions: &[PivotExpansion]) {
    for expansion in expansions {
        let (top, left, bottom, right) = expansion.area;
        let (first, across_start, last, across_end) = if expansion.horizontal {
            (left, top, right, bottom)
        } else {
            (top, left, bottom, right)
        };
        let position = |along, across| {
            if expansion.horizontal {
                (across, along)
            } else {
                (along, across)
            }
        };
        let sheet = &mut sheets[expansion.sheet];
        if !expansion.outer_items.is_empty() {
            let first_item = last + 1 - expansion.outer_items.len() as u32;
            for across in across_start..=across_end {
                for (item, &(source, inserted)) in (first_item..=last)
                    .rev()
                    .zip(expansion.outer_items.iter().rev())
                {
                    if item == source && !inserted {
                        continue;
                    }
                    let (source_row, source_col) = position(source, across);
                    let mut cell = sheet
                        .cell_with_defaults(source_row, source_col)
                        .cloned()
                        .unwrap_or_default();
                    if inserted {
                        cell = Cell {
                            style: cell.style,
                            source_style: cell.source_style,
                            original_style: cell.original_style,
                            ..Cell::default()
                        };
                    }
                    let (row, col) = position(item, across);
                    *sheet.ensure_cell(row, col) = cell;
                }
            }
            continue;
        }
        let first_total = first - expansion.totals;
        let first_detail = first_total - expansion.details;
        for across in across_start..=across_end {
            let style = |sheet: &Sheet, along| {
                let (row, col) = position(along, across);
                sheet.cell_with_defaults(row, col).map(|cell| {
                    (
                        cell.style.clone(),
                        cell.source_style.clone(),
                        cell.original_style.clone(),
                    )
                })
            };
            let detail: Vec<_> = if let Some(template) = &expansion.detail_template {
                let cell = &template[(across - across_start) as usize];
                vec![Some((
                    cell.style.clone(),
                    cell.source_style.clone(),
                    cell.original_style.clone(),
                ))]
            } else {
                (first_detail..first_total)
                    .map(|along| style(sheet, along))
                    .collect()
            };
            let totals: Vec<_> = (first_total..first)
                .map(|along| {
                    let (row, col) = position(along, across);
                    sheet.cell_with_defaults(row, col).cloned()
                })
                .collect();
            for (along, total) in (last + 1 - expansion.totals..=last).zip(totals) {
                if let Some(total) = total {
                    let (row, col) = position(along, across);
                    *sheet.ensure_cell(row, col) = total;
                }
            }
            for (along, format) in
                (first_total..=last - expansion.totals).zip(detail.iter().cycle())
            {
                let (row, col) = position(along, across);
                let cell = sheet.ensure_cell(row, col);
                *cell = Cell::default();
                if let Some((style, source, original)) = format {
                    cell.style = style.clone();
                    cell.source_style = source.clone();
                    cell.original_style = original.clone();
                }
            }
        }
    }
}

pub(crate) fn prepare_refresh_all(doc: &Document) -> Result<RefreshPlan> {
    prepare_refresh_batch(doc, RefreshScope::All)
}

pub(crate) fn detail_sheet(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
) -> Result<Sheet> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err(UNSUPPORTED_DETAIL.into());
    };
    let destination = sheets.get(sheet_index).ok_or(UNSUPPORTED_DETAIL)?;
    let info = table_at(
        package,
        destination
            .source_part
            .as_deref()
            .ok_or(UNSUPPORTED_DETAIL)?,
        &doc.pivot_record_edits,
        cursor,
    )?;
    let table = cache_xml(package, &doc.pivot_record_edits, &info.part)?;
    if matches!(
        table.attr("enableDrill").map(str::trim),
        Some("0" | "false")
    ) {
        return Err("このピボットでは明細表示が無効です".into());
    }
    let fields = fields(&table, doc.date_system, None).ok_or(UNSUPPORTED_DETAIL)?;
    let value_filtered = !fields.value_filters.is_empty();
    if fields.rows.is_empty() || (value_filtered && fields.row_items.is_none()) {
        return Err("このピボットの配置からは明細を取り出せません".into());
    }
    let (top, left, bottom, right) =
        crate::model::range(&info.location).ok_or(UNSUPPORTED_DETAIL)?;
    let first_value = left
        .checked_add(fields.first_data_col)
        .ok_or(UNSUPPORTED_DETAIL)?;
    let first_row = top
        .checked_add(fields.column_axis.as_ref().map_or_else(
            || {
                fields
                    .vertical
                    .as_ref()
                    .map_or(1, |layout| layout.first_data_row)
            },
            |axis| axis.first_data_row,
        ))
        .ok_or(UNSUPPORTED_DETAIL)?;
    let last_value = if fields.column_axis.is_some() {
        right
    } else if fields.vertical.is_some() {
        if first_value != right {
            return Err(UNSUPPORTED_DETAIL.into());
        }
        right
    } else {
        first_value
            .checked_add(fields.values.len() as u32 - 1)
            .ok_or(UNSUPPORTED_DETAIL)?
    };
    if cursor.0 < first_row
        || cursor.0 > bottom
        || cursor.1 < first_value
        || cursor.1 > last_value
        || cursor.1 > right
        || destination
            .cell(cursor.0, cursor.1)
            .is_none_or(|cell| cell.input.is_empty())
    {
        return Err("明細を表示する値セルを選択してください".into());
    }
    let (_, cache) = selected_cache(doc, sheet_index, cursor)?;
    let definition = cache_xml(package, &doc.pivot_record_edits, &cache.part)?;
    let record_part = records_part(package, &cache.part, &definition).ok_or(UNSUPPORTED_DETAIL)?;
    let records =
        read_records(package, &doc.pivot_record_edits, &record_part).ok_or(UNSUPPORTED_DETAIL)?;
    let headers: Vec<_> = definition
        .child("cacheFields")
        .ok_or(UNSUPPORTED_DETAIL)?
        .elements()
        .filter(|field| field.local() == "cacheField")
        .collect();
    let columns = headers.len();
    let styles = cache_xml(package, &doc.pivot_record_edits, "xl/styles.xml").ok();
    let field_formats: Vec<_> = headers
        .iter()
        .map(|field| {
            let id = field.attr("numFmtId")?.trim().parse::<u32>().ok()?;
            Some(super::super::xlsx::number_format_code(styles.as_ref(), id))
        })
        .collect();
    let rows = || {
        records
            .elements()
            .filter(|record| record.local() != "extLst")
    };
    let record_count = rows().count();
    if (record_count + 1).saturating_mul(columns) > 100_000 {
        return Err("明細のセル数が上限を超えています".into());
    }
    if records
        .attr("count")
        .is_some_and(|count| count.trim().parse::<usize>().ok() != Some(record_count))
    {
        return Err(UNSUPPORTED_DETAIL.into());
    }
    let group_index = fields.rows[0];
    let shared = shared_fields(&definition, columns).ok_or(UNSUPPORTED_DETAIL)?;
    // Drill-through shows cached values. Borrow live formats only for rows
    // that still match the record at the same position.
    let format_source = sheets
        .iter()
        .find(|sheet| sheet.name == cache.sheet)
        .filter(|_| {
            record_count == (cache.area.2 - cache.area.0) as usize
                && columns == (cache.area.3 - cache.area.1 + 1) as usize
        });
    if fields.rows.iter().any(|&index| index >= shared.len()) {
        return Err(UNSUPPORTED_DETAIL.into());
    }
    let group_shared = &shared[group_index];
    // The saved axes describe the result of the value filters at the same
    // point in time as the cache records, including ranked items and ties.
    let mut visible_rows: Option<BTreeSet<RowKey>> = None;
    let mut visible_columns: Option<BTreeSet<RowKey>> = None;
    let axis_selection = if !fields.hierarchy_labels.is_empty() {
        let metrics = fields.values.iter().collect::<Vec<_>>();
        let hierarchy = Hierarchy::from_fields(&fields, &shared, &metrics, (bottom - top) as usize)
            .ok_or(UNSUPPORTED_DETAIL)?;
        let row = hierarchy
            .rows
            .into_iter()
            .nth((cursor.0 - first_row) as usize)
            .ok_or(UNSUPPORTED_DETAIL)?;
        let path = match row {
            HierarchyRow::Detail(path) | HierarchyRow::Subtotal(path, _) => Some(path),
            HierarchyRow::Grand => None,
        };
        Some((path, None))
    } else if let Some(axis) = &fields.column_axis {
        let (items, labels) = fields.row_items.ok_or(UNSUPPORTED_DETAIL)?;
        let (row_metrics, col_metrics) = if axis.measures_on_rows {
            (fields.values.len(), 1)
        } else {
            (1, fields.values.len())
        };
        let rows = matrix_measure_axis(
            items,
            labels,
            group_shared,
            (bottom - first_row + 1) as usize,
            row_metrics,
            axis.measures_on_rows && axis.measures_outer,
        )
        .ok_or(UNSUPPORTED_DETAIL)?;
        let cols = matrix_measure_axis(
            axis.items,
            axis.labels,
            shared.get(axis.index).ok_or(UNSUPPORTED_DETAIL)?,
            (right - first_value + 1) as usize,
            col_metrics,
            !axis.measures_on_rows && axis.measures_outer,
        )
        .ok_or(UNSUPPORTED_DETAIL)?;
        if value_filtered {
            visible_rows = Some(rows.iter().filter_map(|(key, _)| key.clone()).collect());
            visible_columns = Some(cols.iter().filter_map(|(key, _)| key.clone()).collect());
        }
        Some((
            rows[(cursor.0 - first_row) as usize]
                .0
                .clone()
                .map(|key| vec![key]),
            cols[(cursor.1 - first_value) as usize].0.clone(),
        ))
    } else if let Some(layout) = &fields.vertical {
        let rows = matrix_measure_axis(
            layout.items,
            layout.labels,
            group_shared,
            (bottom - first_row + 1) as usize,
            fields.values.len(),
            false,
        )
        .ok_or(UNSUPPORTED_DETAIL)?;
        if value_filtered {
            visible_rows = Some(rows.iter().filter_map(|(key, _)| key.clone()).collect());
        }
        Some((
            rows[(cursor.0 - first_row) as usize]
                .0
                .clone()
                .map(|key| vec![key]),
            None,
        ))
    } else if let Some((items, labels)) = fields.row_items {
        let order = matrix_axis(items, labels, group_shared, (bottom - top) as usize)
            .ok_or(UNSUPPORTED_DETAIL)?;
        let key = order
            .get((cursor.0 - first_row) as usize)
            .ok_or(UNSUPPORTED_DETAIL)?
            .clone();
        if matches!(key, Some(RowKey::Blank | RowKey::Date(_))) {
            row_key_for_label(
                destination.cell(cursor.0, left),
                key.clone(),
                destination.date_system,
            )
            .ok_or(UNSUPPORTED_DETAIL)?;
        }
        if value_filtered {
            visible_rows = Some(order.into_iter().flatten().collect());
        }
        Some((key.map(|key| vec![key]), None))
    } else {
        None
    };
    let filters = fields
        .filters
        .iter()
        .map(|(&index, filter)| Some((index, filter.resolve(shared.get(index)?)?)))
        .collect::<Option<BTreeMap<_, _>>>()
        .ok_or(UNSUPPORTED_DETAIL)?;
    let mut groups = BTreeSet::new();
    let mut entries = Vec::new();
    for (record_index, record) in rows().enumerate() {
        if record.local() != "r" || record.elements().count() != columns {
            return Err(UNSUPPORTED_DETAIL.into());
        }
        let items = record
            .elements()
            .zip(&shared)
            .map(|(item, shared)| resolve_item(item, shared))
            .collect::<Option<Vec<_>>>()
            .ok_or(UNSUPPORTED_DETAIL)?;
        let mut included = true;
        for (&index, filter) in &filters {
            let item = filter_key(items[index]).ok_or(UNSUPPORTED_DETAIL)?;
            included &= match filter {
                ResolvedFilter::All => true,
                ResolvedFilter::Single(selected) => {
                    filter_key(selected).ok_or(UNSUPPORTED_DETAIL)? == item
                }
                ResolvedFilter::Multiple(selection, _) => {
                    *selection.get(&item).ok_or(UNSUPPORTED_DETAIL)?
                }
            };
        }
        let key = fields
            .rows
            .iter()
            .map(|&index| RowKey::from_item(items[index]))
            .collect::<Option<Vec<_>>>()
            .ok_or(UNSUPPORTED_DETAIL)?;
        let col_key = fields
            .column_axis
            .as_ref()
            .map(|axis| RowKey::from_item(items[axis.index]).ok_or(UNSUPPORTED_DETAIL))
            .transpose()?;
        if visible_rows
            .as_ref()
            .is_some_and(|rows| !rows.contains(&key[0]))
            || visible_columns
                .as_ref()
                .is_some_and(|cols| col_key.as_ref().is_none_or(|key| !cols.contains(key)))
        {
            continue;
        }
        for (&index, filter) in &fields.label_filters {
            let label = if let Some(position) = fields.rows.iter().position(|&row| row == index) {
                &key[position]
            } else {
                col_key.as_ref().ok_or(UNSUPPORTED_DETAIL)?
            };
            included &= filter.includes(label).ok_or(UNSUPPORTED_DETAIL)?;
        }
        if included {
            groups.insert(key.clone());
            entries.push((record_index, key, col_key, items));
        }
    }
    let (selected, selected_col) = if let Some(selection) = axis_selection {
        selection
    } else if cursor.0 == bottom && (bottom - top) as usize == groups.len() + 1 {
        (None, None)
    } else {
        (
            Some(
                destination
                    .cell(cursor.0, left)
                    .and_then(RowKey::from_cell)
                    .map(|key| vec![key])
                    .ok_or(UNSUPPORTED_DETAIL)?,
            ),
            None,
        )
    };
    let mut detail = Sheet::new("ピボット明細");
    detail.date_system = doc.date_system;
    let literal = |text: &str| format!("'{text}");
    for (index, header) in headers.into_iter().enumerate() {
        let cell = detail.ensure_cell(1, index as u32 + 1);
        let text = cache_text(header.attr("name").ok_or(UNSUPPORTED_DETAIL)?);
        let source =
            format_source.and_then(|sheet| sheet.cell(cache.area.0, cache.area.1 + index as u32));
        cell.input = literal(&text);
        cell.style.bold = true;
        cell.style.wrap = true;
        copy_detail_phonetics(cell, source, &text);
        if cell.shows_current_phonetic() {
            track_detail_column_width(&mut detail, index as u32 + 1);
        }
        detail.track_cell_autofit_row(1, index as u32 + 1);
    }
    let mut row = 2;
    for (record_index, key, col_key, items) in entries {
        if selected
            .as_ref()
            .is_some_and(|selected| !key.starts_with(selected))
            || selected_col
                .as_ref()
                .is_some_and(|selected| Some(selected) != col_key.as_ref())
        {
            continue;
        }
        let source_row = cache.area.0 + 1 + record_index as u32;
        let matching_source = format_source.filter(|sheet| {
            items.iter().enumerate().all(|(index, item)| {
                compare_value(
                    item,
                    sheet.cell(source_row, cache.area.1 + index as u32),
                    sheet.date_system,
                ) == Some(true)
            })
        });
        for (index, item) in items.into_iter().enumerate() {
            let value = filter_key(item).ok_or(UNSUPPORTED_DETAIL)?;
            if matches!(value, FilterKey::Blank) {
                continue;
            }
            let cell = detail.ensure_cell(row, index as u32 + 1);
            let source_cell = matching_source
                .and_then(|sheet| sheet.cell(source_row, cache.area.1 + index as u32));
            let source_format = source_cell.map(|source| source.style.number_format.as_str());
            let field_format = field_formats[index].as_deref();
            if let FilterKey::Text(text) = &value {
                cell.input = literal(text);
                cell.style.wrap = true;
                copy_detail_phonetics(cell, source_cell, text);
                if cell.shows_current_phonetic() {
                    track_detail_column_width(&mut detail, index as u32 + 1);
                }
                detail.track_cell_autofit_row(row, index as u32 + 1);
                continue;
            }
            let numeric = matches!(value, FilterKey::Number(_) | FilterKey::Date(_));
            cell.input = match value {
                FilterKey::Blank | FilterKey::Text(_) => unreachable!(),
                FilterKey::Error(text) => {
                    if ironcalc_base::expressions::token::get_error_by_english_name(text).is_some()
                    {
                        text.into()
                    } else {
                        literal(text)
                    }
                }
                FilterKey::Boolean(value) => if value { "TRUE" } else { "FALSE" }.into(),
                FilterKey::Number(bits) => {
                    if let Some(format) = source_format.or(field_format) {
                        cell.style.number_format = format.into();
                    }
                    f64::from_bits(bits).to_string()
                }
                FilterKey::Date(_) => {
                    let (serial, format) = iso_cell_in(
                        item.attr("v").ok_or(UNSUPPORTED_DETAIL)?.trim(),
                        doc.date_system,
                    )
                    .ok_or(UNSUPPORTED_DETAIL)?;
                    cell.style.number_format = source_format
                        .filter(|format| crate::number_format::is_calendar_number(serial, format))
                        .or_else(|| {
                            field_format.filter(|format| {
                                crate::number_format::is_calendar_number(serial, format)
                            })
                        })
                        .unwrap_or(format)
                        .into();
                    serial.to_string()
                }
            };
            if numeric {
                track_detail_column_width(&mut detail, index as u32 + 1);
            }
        }
        row += 1;
    }
    if row == 2 {
        return Err("選択した集計値に元明細がありません".into());
    }
    Ok(detail)
}

fn track_detail_column_width(detail: &mut Sheet, column: u32) {
    let width = detail.default_column_width;
    detail.widths.entry(column).or_insert(width);
    detail.automatic_column_widths.entry(column).or_insert(width);
}

fn copy_detail_phonetics(cell: &mut Cell, source: Option<&Cell>, text: &str) {
    let Some(source) = source.filter(|source| {
        source.has_current_phonetic()
            && source.input.strip_prefix('\'').unwrap_or(&source.input) == text
    }) else {
        return;
    };
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text.clone_from(&source.phonetic_text);
    cell.phonetic_runs.clone_from(&source.phonetic_runs);
    cell.show_phonetic = source.show_phonetic;
    cell.phonetic_visibility = source.phonetic_visibility;
    // The detail sheet has its own cell style. Resolve inherited ruby
    // formatting against the source before attaching it to that sheet.
    cell.phonetic_font = Some(
        source
            .phonetic_font
            .clone()
            .unwrap_or_else(|| source.default_phonetic_font()),
    );
    cell.phonetic_alignment = source.phonetic_alignment;
    cell.phonetic_type = source.phonetic_type;
    cell.phonetic_edited = true;
}

#[test]
fn pivot_detail_inherits_ruby_font_from_the_source_cell() {
    let mut source = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        phonetic_text: Some("とうきょう".into()),
        show_phonetic: true,
        ..Cell::default()
    };
    source.style.size = 30.;
    source.style.font = "Noto Sans CJK JP".into();
    source.style.color = [31, 55, 79];
    let mut detail = Cell {
        input: "'東京".into(),
        ..Cell::default()
    };
    let expected = source.default_phonetic_font();
    assert_ne!(expected.size, detail.default_phonetic_font().size);
    copy_detail_phonetics(&mut detail, Some(&source), "東京");
    assert!(detail.shows_current_phonetic());
    assert_eq!(detail.phonetic_font.as_ref(), Some(&expected));
}

pub(crate) fn prepare_refresh_scheduled(doc: &Document) -> Result<RefreshPlan> {
    prepare_refresh_batch(doc, RefreshScope::Scheduled)
}

pub(crate) fn prepare_refresh_resized(
    doc: &Document,
    parts: &BTreeMap<String, Option<std::ops::Range<usize>>>,
) -> Result<RefreshPlan> {
    prepare_refresh_batch(doc, RefreshScope::Selected(parts))
}

enum RefreshScope<'a> {
    All,
    Scheduled,
    Selected(&'a BTreeMap<String, Option<std::ops::Range<usize>>>),
}

impl RefreshScope<'_> {
    fn includes(&self, cache: &LocalPivotCache) -> bool {
        match self {
            Self::All => true,
            Self::Scheduled => cache.refresh_on_load,
            Self::Selected(parts) => parts.contains_key(&cache.part),
        }
    }
}

fn prepare_refresh_batch(doc: &Document, scope: RefreshScope<'_>) -> Result<RefreshPlan> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err(UNSUPPORTED.into());
    };
    let today = chrono::Local::now().date_naive();
    let mut combined = RefreshPlan {
        before: None,
        restored_cells: Vec::new(),
        parts: BTreeMap::new(),
        output: BTreeMap::new(),
        errors: BTreeMap::new(),
        formats: Vec::new(),
        labels: Vec::new(),
        report_sizes: Vec::new(),
        expansions: Vec::new(),
        contractions: Vec::new(),
    };
    let caches = local_caches_with_edits(package, &doc.pivot_record_edits, document_sheets(doc))?;
    if !matches!(scope, RefreshScope::Selected(_))
        && !caches.iter().any(|cache| scope.includes(cache))
    {
        return Ok(combined);
    }
    let workbook = package.get(WORKBOOK)?;
    let rels = package.get(WORKBOOK_RELS)?;
    let mut local_ids = BTreeMap::new();
    let mut seen_ids = BTreeSet::new();
    for link in workbook
        .child("pivotCaches")
        .into_iter()
        .flat_map(Element::elements)
    {
        let Some(id) = super::cache_id(link) else {
            continue;
        };
        if !seen_ids.insert(id) {
            return Err("ピボットキャッシュ番号が重複しています".into());
        }
        if let Some(part) = cache_definition_part(link, &rels)?
            && let Some(cache) = caches.iter().find(|cache| cache.part == part)
        {
            local_ids.insert(id, cache);
        }
    }
    let mut targets = BTreeMap::new();
    let mut outputs = BTreeMap::<usize, Vec<(PrintArea, bool)>>::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let Some(part) = &sheet.source_part else {
            continue;
        };
        for table in sheet_tables(package, part, &doc.pivot_record_edits)? {
            let scheduled_id = table
                .cache_id
                .filter(|id| local_ids.get(id).is_some_and(|cache| scope.includes(cache)));
            let Some(area) = crate::model::range(&table.location) else {
                if scheduled_id.is_some() {
                    return Err(UNSUPPORTED.into());
                }
                continue;
            };
            let ranges = outputs.entry(index).or_default();
            let scheduled = scheduled_id.is_some();
            if ranges
                .iter()
                .any(|&(other, updates)| (scheduled || updates) && overlaps(area, other))
                || scheduled
                    && caches
                        .iter()
                        .any(|cache| cache.sheet == sheet.name && overlaps(area, cache.area))
            {
                return Err("元データまたはピボットの出力範囲が重なっています".into());
            }
            ranges.push((area, scheduled));
            if let Some(id) = scheduled_id {
                targets.entry(id).or_insert((index, (area.0, area.1)));
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut budget = 0_u64;
    for (id, (sheet, cursor)) in targets {
        let cache = local_ids[&id];
        if !seen.insert(&cache.part) {
            return Err("異なるキャッシュ ID が同じ定義を参照しています".into());
        }
        budget += crate::model::print_cell_count(cache.area);
        if budget > 1_000_000 {
            return Err("一括再集計の元データ範囲が上限を超えています".into());
        }
        let removed = match &scope {
            RefreshScope::Selected(parts) => parts.get(&cache.part).cloned().flatten(),
            _ => None,
        };
        let plan = prepare_refresh_with_edit(doc, sheet, cursor, None, removed, today)?;
        for expansion in plan.expansions {
            if combined
                .expansions
                .iter()
                .any(|other| expansion.sheet == other.sheet && overlaps(expansion.area, other.area))
            {
                return Err("拡張したピボット同士の出力範囲が重なります".into());
            }
            combined.expansions.push(expansion);
        }
        for (part, xml) in plan.parts {
            if combined.parts.insert(part, xml).is_some() {
                return Err("複数のピボットキャッシュが同じパーツを更新します".into());
            }
        }
        for (sheet, cells) in plan.output {
            combined.output.entry(sheet).or_default().extend(cells);
        }
        for (sheet, cells) in plan.errors {
            combined.errors.entry(sheet).or_default().extend(cells);
        }
        combined.labels.extend(plan.labels);
        combined.formats.extend(plan.formats);
        combined.report_sizes.extend(plan.report_sizes);
        combined.contractions.extend(plan.contractions);
    }
    if let RefreshScope::Selected(parts) = scope
        && (seen.len() != parts.len() || !parts.keys().all(|part| seen.contains(part)))
    {
        return Err("範囲を変更したピボットキャッシュを再集計できません".into());
    }
    let formula_sources = caches
        .iter()
        .filter(|cache| {
            seen.contains(&cache.part)
                && sheets
                    .iter()
                    .find(|sheet| sheet.name == cache.sheet)
                    .is_some_and(|sheet| {
                        (cache.area.0 + 1..=cache.area.2).any(|row| {
                            (cache.area.1..=cache.area.3).any(|col| {
                                sheet
                                    .cell(row, col)
                                    .is_some_and(|cell| cell.input.starts_with('='))
                            })
                        })
                    })
        })
        .collect::<Vec<_>>();
    if combined.changes_cells() && !formula_sources.is_empty() {
        let candidate = combined.trial(doc)?;
        let Content::Sheets(sheets) = &candidate.content else {
            unreachable!()
        };
        for cache in formula_sources {
            let source = sheets
                .iter()
                .find(|sheet| sheet.name == cache.sheet)
                .ok_or(UNSUPPORTED)?;
            if compare_records(package, &candidate.pivot_record_edits, cache, source) != Some(true)
            {
                return Err(
                    "一括再集計後に元データの数式結果が変わるため、更新を中止しました".into(),
                );
            }
        }
    }
    Ok(combined)
}

pub(crate) fn prepare_refresh(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
) -> Result<RefreshPlan> {
    prepare_refresh_with_edit(
        doc,
        sheet_index,
        cursor,
        None,
        None,
        chrono::Local::now().date_naive(),
    )
}

#[cfg(test)]
pub(super) fn prepare_refresh_at(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    today: chrono::NaiveDate,
) -> Result<RefreshPlan> {
    prepare_refresh_with_edit(doc, sheet_index, cursor, None, None, today)
}

pub(crate) fn prepare_display_change(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    field: usize,
    mode: DisplayMode,
) -> Result<RefreshPlan> {
    prepare_refresh_with_edit(
        doc,
        sheet_index,
        cursor,
        Some(RefreshEdit::Value(field, ValueEdit::Display(mode))),
        None,
        chrono::Local::now().date_naive(),
    )
}

pub(crate) fn prepare_aggregate_change(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    field: usize,
    aggregate: Aggregate,
) -> Result<RefreshPlan> {
    prepare_refresh_with_edit(
        doc,
        sheet_index,
        cursor,
        Some(RefreshEdit::Value(field, ValueEdit::Aggregate(aggregate))),
        None,
        chrono::Local::now().date_naive(),
    )
}

enum RefreshEdit<'a> {
    Value(usize, ValueEdit<'a>),
    Page(usize, Vec<usize>),
}

pub(crate) fn prepare_page_filter_change(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    field: usize,
    item: Option<usize>,
) -> Result<RefreshPlan> {
    prepare_page_filter_choices(doc, sheet_index, cursor, field, item.into_iter().collect())
}

pub(crate) fn prepare_page_filter_choices(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    field: usize,
    mut items: Vec<usize>,
) -> Result<RefreshPlan> {
    items.sort_unstable();
    items.dedup();
    let today = chrono::Local::now().date_naive();
    let prepare = |doc: &Document, items| {
        prepare_refresh_with_edit(
            doc,
            sheet_index,
            cursor,
            Some(RefreshEdit::Page(field, items)),
            None,
            today,
        )
    };
    match prepare(doc, items.clone()) {
        Err(error) if error == UNSUPPORTED_LAYOUT_CHANGE && !items.is_empty() => {
            let bridge = (|| -> Option<RefreshPlan> {
                let package = doc.package.as_deref()?;
                let sheet = document_sheets(doc).get(sheet_index)?;
                let table = table_at(
                    package,
                    sheet.source_part.as_deref()?,
                    &doc.pivot_record_edits,
                    cursor,
                )
                .ok()?;
                if table.columns.is_empty() {
                    return None;
                }
                let settings = page_settings(doc, &table)
                    .into_iter()
                    .find(|settings| settings.field == field)?;
                if settings.selected_items.is_empty() {
                    return None;
                }
                let union: Vec<_> = settings
                    .selected_items
                    .iter()
                    .chain(&items)
                    .copied()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                if union.len() == settings.selected_items.len() || union == items {
                    return None;
                }
                let before = prepare(doc, union).ok()?;
                let intermediate = before.trial(doc).ok()?;
                let mut final_plan = prepare(&intermediate, items).ok()?;
                for expansion in &before.expansions {
                    let (top, left, bottom, right) = expansion.area;
                    let sheet = document_sheets(doc).get(expansion.sheet)?;
                    for row in top..=bottom {
                        for col in left..=right {
                            let Some(cell) = sheet.cell(row, col) else {
                                continue;
                            };
                            if !cell.input.is_empty()
                                || !cell.value.is_empty()
                                || !cell.rich_text_runs.is_empty()
                                || cell.phonetic_text.is_some()
                            {
                                return None;
                            }
                            if cell.style == sheet.blank_cell(row, col).style
                                && cell
                                    .original_style
                                    .as_ref()
                                    .is_none_or(|style| *style == cell.style)
                            {
                                continue;
                            }
                            let cleared = final_plan.contractions.iter().any(|contraction| {
                                let (top, left, bottom, right) = contraction.area;
                                let last_row = contraction.first_data_row - 1
                                    + contraction.kept_rows.len() as u32;
                                let last_col =
                                    contraction.kept_columns.as_ref().map_or(right, |columns| {
                                        contraction.first_data_col - 1 + columns.len() as u32
                                    });
                                contraction.sheet == expansion.sheet
                                    && (top..=bottom).contains(&row)
                                    && (left..=right).contains(&col)
                                    && (row > last_row || col > last_col)
                            });
                            if !cleared {
                                return None;
                            }
                            final_plan.restored_cells.push((
                                expansion.sheet,
                                row,
                                col,
                                cell.clone(),
                            ));
                        }
                    }
                }
                final_plan.before = Some(Box::new(before));
                Some(final_plan)
            })();
            bridge.ok_or(error)
        }
        result => result,
    }
}

#[derive(Clone, Copy)]
enum ValueEdit<'a> {
    Display(DisplayMode),
    Aggregate(Aggregate),
    NumberFormat(ValueNumberFormat),
    NumberFormatCode(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueNumberFormat {
    General,
    Integer,
    Decimal,
    Percent,
    Workbook(u32),
}

impl ValueNumberFormat {
    pub(crate) const OPTIONS: [Self; 4] =
        [Self::General, Self::Integer, Self::Decimal, Self::Percent];
    pub(crate) fn id(self) -> u32 {
        match self {
            Self::General => 0,
            Self::Integer => 3,
            Self::Decimal => 4,
            Self::Percent => 10,
            Self::Workbook(id) => id,
        }
    }
}

impl std::fmt::Display for ValueNumberFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::General => "標準",
            Self::Integer => "桁区切り・整数",
            Self::Decimal => "桁区切り・小数2桁",
            Self::Percent => "パーセント・小数2桁",
            Self::Workbook(id) => return write!(f, "書式 {id}"),
        })
    }
}

pub(crate) fn prepare_number_format_change(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    field: usize,
    format: ValueNumberFormat,
) -> Result<RefreshPlan> {
    prepare_refresh_with_edit(
        doc,
        sheet_index,
        cursor,
        Some(RefreshEdit::Value(field, ValueEdit::NumberFormat(format))),
        None,
        chrono::Local::now().date_naive(),
    )
}

pub(crate) fn prepare_number_format_code_change(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    field: usize,
    code: &str,
) -> Result<RefreshPlan> {
    if code.chars().any(|ch| matches!(ch, '\u{fffe}' | '\u{ffff}')) {
        return Err("表示形式に無効な文字が含まれています".into());
    }
    let code = if code.eq_ignore_ascii_case("General") {
        "General"
    } else {
        code
    };
    crate::number_format::validate(code)?;
    prepare_refresh_with_edit(
        doc,
        sheet_index,
        cursor,
        Some(RefreshEdit::Value(field, ValueEdit::NumberFormatCode(code))),
        None,
        chrono::Local::now().date_naive(),
    )
}

fn prepare_refresh_with_edit(
    doc: &Document,
    sheet_index: usize,
    cursor: (u32, u32),
    edit: Option<RefreshEdit<'_>>,
    removed: Option<std::ops::Range<usize>>,
    today: chrono::NaiveDate,
) -> Result<RefreshPlan> {
    let (Some(package), Content::Sheets(sheets)) = (doc.package.as_deref(), &doc.content) else {
        return Err(UNSUPPORTED.into());
    };
    let (id, cache) = selected_cache(doc, sheet_index, cursor)?;
    let requested_table = if edit.is_some() {
        let part = sheets
            .get(sheet_index)
            .and_then(|sheet| sheet.source_part.as_deref())
            .ok_or(UNSUPPORTED)?;
        Some(super::table_at(package, part, &doc.pivot_record_edits, cursor)?.part)
    } else {
        None
    };
    if !cache.refresh_enabled {
        return Err("このピボットキャッシュの更新は無効です".into());
    }
    let cache_part = cache.part.clone();
    let source = sheets
        .iter()
        .find(|sheet| sheet.name == cache.sheet)
        .ok_or(UNSUPPORTED)?;
    let source_caches = super::resolved_local_caches(package, &doc.pivot_record_edits, sheets)?;
    let mut tables = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let Some(part) = sheet.source_part.as_deref() else {
            continue;
        };
        let sheet_tables = sheet_tables(package, part, &doc.pivot_record_edits)?;
        for (table_index, info) in sheet_tables.iter().enumerate() {
            if info.cache_id != Some(id) {
                continue;
            }
            if tables.len() >= 128 {
                return Err("共有キャッシュを使うピボットの数が上限を超えています".into());
            }
            let area = crate::model::range(&info.location).ok_or(UNSUPPORTED)?;
            if overlaps_worksheet_table(package, part, &doc.pivot_record_edits, area)? {
                return Err("ピボットの出力範囲が既存のテーブルと重なっています".into());
            }
            if (source.name == sheet.name && overlaps(cache.area, area))
                || source_caches
                    .iter()
                    .any(|other| other.sheet == sheet.name && overlaps(other.area, area))
                || sheet_tables.iter().enumerate().any(|(other_index, other)| {
                    other_index != table_index
                        && (crate::model::range(&other.location)
                            .is_some_and(|other_area| overlaps(other_area, area))
                            || other
                                .filter_layout
                                .as_ref()
                                .is_some_and(|layout| layout.intersects(area)))
                })
            {
                return Err("元データまたはピボットの出力範囲が重なっています".into());
            }
            let table = cache_xml(package, &doc.pivot_record_edits, &info.part)?;
            tables.push((index, area, info.part.clone(), table));
        }
    }
    let destinations = tables
        .iter()
        .map(|(index, area, part, table)| {
            Some((
                *index,
                *area,
                part,
                table,
                fields(table, doc.date_system, Some(today))?,
            ))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(UNSUPPORTED)?;
    // A field that labels any table keeps the same record representation
    // in every table sharing the cache, including tables that aggregate it.
    let mut mutable_measures =
        (0..=(cache.area.3 - cache.area.1) as usize).collect::<BTreeSet<_>>();
    let mut page_indices = BTreeSet::new();
    for (_, _, _, _, fields) in &destinations {
        page_indices.extend(fields.filters.keys().copied().filter(|index| {
            !fields.rows.contains(index)
                && fields
                    .column_axis
                    .as_ref()
                    .is_none_or(|axis| axis.index != *index)
        }));
        for index in fields
            .rows
            .iter()
            .copied()
            .chain(fields.column_axis.as_ref().map(|axis| axis.index))
        {
            mutable_measures.remove(&index);
        }
    }
    let mut definition = if let Some(xml) = doc.pivot_record_edits.get(&cache_part) {
        super::super::xml::parse(xml.as_bytes())?
    } else {
        package.get(&cache_part)?
    };
    let record_part = records_part(package, &cache_part, &definition).ok_or(UNSUPPORTED)?;
    let mut records =
        read_records(package, &doc.pivot_record_edits, &record_part).ok_or(UNSUPPORTED)?;
    let source_cells =
        u64::from(cache.area.2 - cache.area.0) * u64::from(cache.area.3 - cache.area.1 + 1);
    if source_cells * destinations.len() as u64 > 1_000_000 {
        return Err("共有キャッシュの再集計範囲が上限を超えています".into());
    }
    if let Some(removed) = removed.clone() {
        let positions: Vec<_> = records
            .children
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                matches!(node, super::super::Node::Element(element) if element.local() == "r")
                    .then_some(index)
            })
            .collect();
        if removed.is_empty()
            || removed.end > positions.len()
            || positions.len() - removed.len() != (cache.area.2 - cache.area.0) as usize
        {
            return Err("削除した行とピボットキャッシュのレコードが一致しません".into());
        }
        // Surviving rows are compared in order; the removed tail still
        // participates in the refresh engine's category validation.
        if removed.end < positions.len() {
            let reverse = |records: &mut Element, slots: &[usize]| {
                for (&left, &right) in slots.iter().zip(slots.iter().rev()).take(slots.len() / 2) {
                    records.children.swap(left, right);
                }
            };
            // Rotate the removed segment past the surviving records without moving other nodes.
            reverse(&mut records, &positions[removed.clone()]);
            reverse(&mut records, &positions[removed.end..]);
            reverse(&mut records, &positions[removed.start..]);
        }
    }
    let alignment = if removed.is_none() {
        reorder_matching_records(
            source,
            cache.area,
            &definition,
            &mut records,
            &mutable_measures,
        )
    } else {
        None
    };
    let mut output = BTreeMap::<usize, Vec<_>>::new();
    let mut errors = BTreeMap::<usize, Vec<_>>::new();
    let mut updated_cache: Option<(Element, BTreeMap<usize, FieldStats>)> = None;
    let mut cache_format = None;
    let mut parts = BTreeMap::new();
    let mut formats = Vec::new();
    let mut labels = Vec::new();
    let mut expanded_axis = BTreeMap::<usize, Vec<RowKey>>::new();
    let mut report_sizes = Vec::new();
    let mut expansions: Vec<PivotExpansion> = Vec::new();
    let mut contractions = Vec::new();
    for (index, area, part, table, mut fields) in destinations {
        let request = edit
            .as_ref()
            .filter(|_| index == sheet_index && requested_table.as_deref() == Some(part.as_str()));
        let page_edit = match request {
            Some(RefreshEdit::Page(field, items)) => {
                let existing = fields
                    .filters
                    .get(field)
                    .ok_or("レポートフィルターがありません")?;
                if fields.rows.contains(field)
                    || fields
                        .column_axis
                        .as_ref()
                        .is_some_and(|axis| axis.index == *field)
                {
                    return Err("レポートフィルターがありません".into());
                }
                match (existing, items.as_slice()) {
                    (ItemFilter::All, []) => None,
                    (ItemFilter::Single(current), [next]) if current == next => None,
                    (ItemFilter::Multiple(current, _), [_, _, ..])
                        if current
                            .iter()
                            .filter_map(|(&item, &visible)| visible.then_some(item))
                            .eq(items.iter().copied()) =>
                    {
                        None
                    }
                    _ => Some((*field, items.as_slice())),
                }
            }
            _ => None,
        };
        let edit = if let Some(&RefreshEdit::Value(metric, edit)) = request {
            if !fields.hierarchy_labels.is_empty()
                && matches!(edit, ValueEdit::Display(mode) if mode != DisplayMode::Normal)
            {
                return Err("このピボットの配置では指定された表示方法を使えません".into());
            }
            let field = fields
                .values
                .get_mut(metric)
                .ok_or("値フィールドがありません")?;
            match edit {
                ValueEdit::Display(mode) if field.display != mode => {
                    field.display_after = Some(mode);
                    Some((metric, edit))
                }
                ValueEdit::Aggregate(method) if field.aggregate != method => {
                    field.aggregate_after = Some(method);
                    Some((metric, edit))
                }
                ValueEdit::NumberFormat(_) | ValueEdit::NumberFormatCode(_) => {
                    let stored = table
                        .child("dataFields")
                        .and_then(|fields| {
                            fields
                                .elements()
                                .filter(|field| field.local() == "dataField")
                                .nth(metric)
                        })
                        .and_then(|field| field.attr("numFmtId"))
                        .and_then(|id| id.trim().parse::<u32>().ok())
                        .unwrap_or(0);
                    field.number_format_edit = match edit {
                        ValueEdit::NumberFormat(format) => stored != format.id(),
                        ValueEdit::NumberFormatCode(code) => {
                            let styles =
                                cache_xml(package, &doc.pivot_record_edits, "xl/styles.xml").ok();
                            super::super::xlsx::number_format_code(styles.as_ref(), stored) != code
                        }
                        _ => unreachable!(),
                    };
                    field.number_format_edit.then_some((metric, edit))
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some((field, _)) = page_edit {
            let (_, row, col) = page_filter_cell(&table, field)
                .ok_or("レポートフィルターの選択を変更できません")?;
            let sheet = &sheets[index];
            let filter_cell = (row, col, row, col);
            let sheet_part = sheet.source_part.as_deref().ok_or(UNSUPPORTED)?;
            if overlaps_worksheet_table(package, sheet_part, &doc.pivot_record_edits, filter_cell)? {
                return Err("レポートフィルターの表示セルが既存のテーブルと重なっています".into());
            }
            if (source.name == sheet.name && overlaps(cache.area, filter_cell))
                || source_caches
                    .iter()
                    .any(|cache| cache.sheet == sheet.name && overlaps(cache.area, filter_cell))
                || sheet_tables(package, sheet_part, &doc.pivot_record_edits)?
                    .iter()
                    .filter(|other| other.part != *part)
                    .any(|other| {
                        crate::model::range(&other.location)
                            .is_some_and(|area| overlaps(area, filter_cell))
                            || other
                                .filter_layout
                                .as_ref()
                                .is_some_and(|layout| layout.intersects(filter_cell))
                    })
            {
                return Err("レポートフィルターの表示セルが元データまたは別のピボットと重なっています".into());
            }
            if super::super::xlsx::has_cell_annotations(package, sheet, filter_cell)? {
                return Err("レポートフィルターの表示セルにメモまたはリンクがあります".into());
            }
            if sheet
                .cell(row, col)
                .is_some_and(|cell| cell.input.starts_with('='))
            {
                return Err("レポートフィルターの表示セルに数式があります".into());
            }
            if sheet.cell(row, col).is_some_and(|cell| {
                !cell.rich_text_runs.is_empty()
                    || cell.phonetic_text.is_some()
                    || !cell.phonetic_runs.is_empty()
            }) {
                return Err(
                    "レポートフィルターの表示セルに部分書式またはルビがあります".into(),
                );
            }
            if sheet
                .merges
                .iter()
                .filter_map(|merge| crate::model::range(merge))
                .any(|merge| overlaps(merge, filter_cell))
            {
                return Err("レポートフィルターが結合セルと重なっています".into());
            }
        }
        let mut updated_records = records.clone();
        let mut update = update_records(
            source,
            &sheets[index],
            cache.area,
            area,
            (
                &fields,
                page_edit.map(|(index, items)| {
                    let include_new = table
                        .child("pivotFields")
                        .and_then(|fields| {
                            fields
                                .elements()
                                .filter(|field| field.local() == "pivotField")
                                .nth(index)
                        })
                        .is_some_and(includes_new_page_items);
                    (index, items, include_new)
                }),
            ),
            (&definition, &mutable_measures, &page_indices),
            &mut updated_records,
            alignment.as_deref(),
        )
        .ok_or(UNSUPPORTED_LAYOUT_CHANGE)?;
        let caption = if let Some((0, ValueEdit::Aggregate(method))) = edit {
            generated_caption_change(&part, &definition, &fields, &sheets[index], area, method)
        } else {
            None
        };
        if let Some((row, col, name)) = &caption {
            let label = OutputLabel {
                input: format!("'{name}"),
                typed: false,
                date_format: None,
            };
            update.labels.push((*row, *col, label));
        }
        if !update.new_formats.is_empty() {
            let styles = cache_xml(package, &doc.pivot_record_edits, "xl/styles.xml").ok();
            formats.extend(update.new_formats.iter().filter_map(|&(row, col, id)| {
                let code = super::super::xlsx::number_format_code(styles.as_ref(), id);
                (id == 0 || code != "General").then(|| (index, row, col, code.into_owned()))
            }));
        }
        if !update.new_labels.is_empty() && update.total_rows > 0 {
            let old_totals = (area.2 + 1 - update.total_rows, area.1, area.2, area.3);
            if sheets[index]
                .merges
                .iter()
                .filter_map(|merge| crate::model::range(merge))
                .any(|merge| overlaps(merge, old_totals))
            {
                return Err("ピボットの拡張で移動する総計行が結合セルと重なっています".into());
            }
        }
        if sheets[index]
            .merges
            .iter()
            .filter_map(|merge| crate::model::range(merge))
            .any(|merge| {
                update
                    .output
                    .iter()
                    .map(|&(row, col, _)| (row, col))
                    .chain(update.errors.iter().map(|&(row, col, _)| (row, col)))
                    .chain(update.labels.iter().map(|(row, col, _)| (*row, *col)))
                    .any(|(row, col)| overlaps(merge, (row, col, row, col)))
            })
        {
            return Err("ピボットの更新先が結合セルと重なっています".into());
        }
        update.changed |= alignment.is_some();
        labels.extend(
            update
                .labels
                .into_iter()
                .map(|(row, col, label)| (index, row, col, label)),
        );
        if !update.output.is_empty() {
            output.entry(index).or_default().extend(update.output);
        }
        if !update.errors.is_empty() {
            errors.entry(index).or_default().extend(update.errors);
        }
        let relative_dates =
            fields
                .label_filters
                .iter()
                .filter_map(|(&index, filter)| match filter {
                    LabelFilter::RelativeDate {
                        update: Some(update),
                        ..
                    } => Some((index, update)),
                    _ => None,
                });
        if relative_dates.clone().next().is_some()
            || !update.rank_boundaries.is_empty()
            || edit.is_some()
            || !update.new_labels.is_empty()
            || !update.new_columns.is_empty()
            || update.kept_rows.is_some()
            || !update.page_items.is_empty()
            || page_edit.is_some()
        {
            let mut table = table.clone();
            let mut changed = !update.page_items.is_empty();
            let mut expansion_base = area;
            let mut detail_template = None;
            if !update.new_columns.is_empty() {
                let destination = &sheets[index];
                let (top, _, bottom, right) = area;
                let details = update.column_expansion_metrics.len().max(1) as u32;
                let last = right + update.new_columns.len() as u32 * details;
                let extension = (top, right + 1, bottom, last);
                let affected = (
                    top,
                    if update.outer_column_items.is_empty() {
                        right + 1 - update.total_columns
                    } else {
                        last + 1 - update.outer_column_items.len() as u32
                    },
                    bottom,
                    last,
                );
                if super::super::xlsx::has_cell_annotations(package, destination, affected)? {
                    return Err("ピボットの拡張範囲にメモまたはリンクがあります".into());
                }
                let sheet_part = destination.source_part.as_deref().ok_or(UNSUPPORTED)?;
                let occupied = sheet_tables(package, sheet_part, &doc.pivot_record_edits)?
                    .into_iter()
                    .filter(|other| other.part != *part)
                    .any(|other| {
                        crate::model::range(&other.location)
                            .is_none_or(|area| overlaps(extension, area))
                            || other
                                .filter_layout
                                .as_ref()
                                .is_some_and(|layout| layout.intersects(extension))
                    });
                if overlaps_worksheet_table(package, sheet_part, &doc.pivot_record_edits, extension)?
                    || occupied
                    || expansions
                        .iter()
                        .any(|other| other.sheet == index && overlaps(extension, other.area))
                    || source_caches.iter().any(|cache| {
                        cache.sheet == destination.name && overlaps(extension, cache.area)
                    })
                {
                    return Err("拡張したピボットの出力範囲がほかの表と重なります".into());
                }
                let field = fields.column_axis.as_ref().ok_or(UNSUPPORTED)?.index;
                let columns = (cache.area.3 - cache.area.1 + 1) as usize;
                let shared = shared_fields(&definition, columns).ok_or(UNSUPPORTED)?;
                extend_pivot_axis(
                    &mut table,
                    field,
                    &shared[field],
                    &update.new_columns,
                    area,
                    expanded_axis.entry(field).or_default(),
                    &update.column_expansion_metrics,
                    true,
                    !update.outer_column_items.is_empty(),
                )
                .ok_or(UNSUPPORTED)?;
                expansions.push(PivotExpansion {
                    sheet: index,
                    area: extension,
                    horizontal: true,
                    totals: update.total_columns,
                    details,
                    detail_template: None,
                    outer_items: std::mem::take(&mut update.outer_column_items),
                });
                expansion_base.3 = last;
                changed = true;
            }
            if let Some((field, item)) = page_edit {
                let (row, col, label) = write_page_filter_selection(
                    &mut table,
                    &definition,
                    cache.area,
                    field,
                    item,
                    doc.date_system,
                )
                .ok_or("レポートフィルターの選択を変更できません")?;
                labels.push((index, row, col, label));
                changed = true;
            }
            for (field, items) in &update.page_items {
                append_page_items(&mut table, *field, items).ok_or(UNSUPPORTED)?;
            }
            for (index, date) in relative_dates {
                date.write(&mut table, index, doc.date_system)
                    .ok_or(UNSUPPORTED)?;
                changed = true;
            }
            if let Some(kept_rows) = update.kept_rows.take() {
                let first_data_row = table
                    .child("location")
                    .and_then(|location| location.attr("firstDataRow"))
                    .and_then(|value| value.trim().parse::<u32>().ok())
                    .filter(|offset| *offset > 0)
                    .ok_or(UNSUPPORTED)?;
                let first_data_row = area.0.checked_add(first_data_row).ok_or(UNSUPPORTED)?;
                let first_data_col = area.1 + fields.first_data_col;
                let kept_columns = update.kept_columns.take();
                let affected = if kept_columns.is_some() {
                    (area.0, first_data_col, area.2, area.3)
                } else {
                    (first_data_row, area.1, area.2, area.3)
                };
                if sheets[index]
                    .merges
                    .iter()
                    .filter_map(|merge| crate::model::range(merge))
                    .any(|merge| {
                        overlaps(merge, affected)
                            || overlaps(merge, (first_data_row, area.1, area.2, area.3))
                    })
                {
                    return Err("ピボットの縮小範囲が結合セルと重なっています".into());
                }
                if super::super::xlsx::has_cell_annotations(package, &sheets[index], affected)?
                    || (kept_columns.is_some()
                        && super::super::xlsx::has_cell_annotations(
                            package,
                            &sheets[index],
                            (first_data_row, area.1, area.2, area.3),
                        )?)
                {
                    return Err("ピボットの縮小範囲にメモまたはリンクがあります".into());
                }
                contract_axes(
                    &mut table,
                    area,
                    first_data_row,
                    first_data_col,
                    &kept_rows,
                    kept_columns.as_deref(),
                )
                .ok_or(UNSUPPORTED)?;
                if !update.new_labels.is_empty() {
                    expansion_base.2 = first_data_row - 1 + kept_rows.len() as u32;
                    if kept_rows.len() as u32 == update.total_rows
                        && (area.2 + 1).saturating_sub(first_data_row) > update.total_rows
                    {
                        let old_detail = area.2 - update.total_rows;
                        detail_template = Some(
                            (area.1..=area.3)
                                .map(|col| {
                                    sheets[index]
                                        .cell_with_defaults(old_detail, col)
                                        .cloned()
                                        .unwrap_or_default()
                                })
                                .collect(),
                        );
                    }
                }
                contractions.push(PivotContraction {
                    sheet: index,
                    area,
                    first_data_row,
                    first_data_col,
                    kept_rows,
                    kept_columns,
                    column_headings: std::mem::take(&mut update.column_headings),
                    row_headings: std::mem::take(&mut update.row_headings),
                });
                changed = true;
            }
            if !update.new_labels.is_empty() {
                let destination = &sheets[index];
                if detail_template.is_none() && area.2 == area.0 + 1 && update.total_rows == 1 {
                    detail_template = Some(
                        (area.1..=area.3)
                            .map(|column| {
                                let mut template = Cell::default();
                                if column > area.1
                                    && let Some(total) =
                                        destination.cell_with_defaults(area.2, column)
                                {
                                    template
                                        .style
                                        .number_format
                                        .clone_from(&total.style.number_format);
                                }
                                template
                            })
                            .collect(),
                    );
                }
                let detail_rows = update.expansion_metrics.len().max(1) as u32;
                let last = expansion_base.2 + update.new_labels.len() as u32 * detail_rows;
                let expansion = (expansion_base.2 + 1, area.1, last, expansion_base.3);
                let affected = (
                    if update.outer_row_items.is_empty() {
                        expansion.0 - update.total_rows
                    } else {
                        last + 1 - update.outer_row_items.len() as u32
                    },
                    expansion.1,
                    expansion.2,
                    expansion.3,
                );
                if super::super::xlsx::has_cell_annotations(package, destination, affected)? {
                    return Err("ピボットの拡張範囲にメモまたはリンクがあります".into());
                }
                let sheet_part = destination.source_part.as_deref().ok_or(UNSUPPORTED)?;
                let mut occupied = false;
                for other in sheet_tables(package, sheet_part, &doc.pivot_record_edits)? {
                    if other.part == *part {
                        continue;
                    }
                    let other_area = crate::model::range(&other.location).ok_or(UNSUPPORTED)?;
                    occupied |= overlaps(expansion, other_area)
                        || other
                            .filter_layout
                            .as_ref()
                            .is_some_and(|layout| layout.intersects(expansion));
                }
                if overlaps_worksheet_table(package, sheet_part, &doc.pivot_record_edits, expansion)?
                    || occupied
                    || expansions
                        .iter()
                        .any(|other| other.sheet == index && overlaps(expansion, other.area))
                    || source_caches.iter().any(|cache| {
                        cache.sheet == destination.name && overlaps(expansion, cache.area)
                    })
                {
                    return Err("拡張したピボットの出力範囲がほかの表と重なります".into());
                }
                let field = fields.rows[0];
                let columns = (cache.area.3 - cache.area.1 + 1) as usize;
                let shared = shared_fields(&definition, columns).ok_or(UNSUPPORTED)?;
                extend_pivot_axis(
                    &mut table,
                    field,
                    &shared[field],
                    &update.new_labels,
                    expansion_base,
                    expanded_axis.entry(field).or_default(),
                    &update.expansion_metrics,
                    false,
                    !update.outer_row_items.is_empty(),
                )
                .ok_or(UNSUPPORTED)?;
                expansions.push(PivotExpansion {
                    sheet: index,
                    area: expansion,
                    horizontal: false,
                    totals: update.total_rows,
                    details: detail_rows,
                    detail_template,
                    outer_items: std::mem::take(&mut update.outer_row_items),
                });
                changed = true;
            }
            if let Some((metric, edit)) = edit {
                let field = table
                    .child_mut("dataFields")
                    .and_then(|fields| {
                        fields
                            .elements_mut()
                            .filter(|field| field.local() == "dataField")
                            .nth(metric)
                    })
                    .ok_or("値フィールドがありません")?;
                let styles_part = "xl/styles.xml";
                let styles = cache_xml(package, &doc.pivot_record_edits, styles_part).ok();
                let format_code = |id| super::super::xlsx::number_format_code(styles.as_ref(), id);
                let source_format = || {
                    let field_index = fields.values[metric].index;
                    let numbers = || {
                        (cache.area.0 + 1..=cache.area.2)
                            .filter_map(|row| source.cell(row, cache.area.1 + field_index as u32))
                            .filter_map(|cell| {
                                cell.number()
                                    .map(|number| (number, cell.style.number_format.as_str()))
                            })
                    };
                    let cached_id = definition
                        .child("cacheFields")
                        .and_then(|node| {
                            node.elements()
                                .filter(|entry| entry.local() == "cacheField")
                                .nth(field_index)
                        })
                        .and_then(|entry| entry.attr("numFmtId"))
                        .and_then(|id| id.trim().parse::<u32>().ok())
                        .filter(|&id| id == 0 || format_code(id) != "General");
                    let current = (|| {
                        let mut values = numbers();
                        let (_, code) = values.next()?;
                        if !values.all(|(_, other)| other == code) {
                            return None;
                        }
                        if let Some(id) = cached_id.filter(|&id| format_code(id) == code) {
                            return Some((Some(id), Cow::Borrowed(code)));
                        }
                        let id = styles
                            .as_ref()
                            .and_then(|root| root.child("numFmts"))
                            .into_iter()
                            .flat_map(Element::elements)
                            .find_map(|entry| {
                                (cache_text(entry.attr("formatCode")?) == code)
                                    .then(|| entry.attr("numFmtId")?.trim().parse::<u32>().ok())
                                    .flatten()
                            })
                            .or_else(|| {
                                (0..164).find(|&id| crate::number_format::builtin(id) == code)
                            });
                        Some((id, Cow::Borrowed(code)))
                    })();
                    let from_source = current.is_some();
                    let (id, code) = current
                        .or_else(|| cached_id.map(|id| (Some(id), format_code(id))))
                        .unwrap_or((Some(0), Cow::Borrowed("General")));
                    if crate::number_format::has_calendar_section(&code) {
                        (Some(0), Cow::Borrowed("General"), false)
                    } else {
                        (id, code, from_source)
                    }
                };
                let mut update_formats =
                    |from: Option<&str>, to: &str, id: Option<u32>| -> Result<u32> {
                        let id = if let Some(id) = id {
                            id
                        } else {
                            let mut styles =
                                styles.clone().ok_or("ブックの書式定義がありません")?;
                            let id = super::super::xlsx::register_number_format(&mut styles, to)?;
                            parts.insert(
                                styles_part.into(),
                                String::from_utf8(styles.bytes()).map_err(|err| err.to_string())?,
                            );
                            id
                        };
                        let existing = update
                            .display_cells
                            .iter()
                            .copied()
                            .map(|cell| (cell, cell));
                        formats.extend(
                            existing
                                .chain(update.relocated_format_cells.iter().copied())
                                .filter(|&(_, (row, col))| {
                                    from.is_none_or(|from| {
                                        sheets[index]
                                            .cell(row, col)
                                            .is_some_and(|cell| cell.style.number_format == from)
                                    })
                                })
                                .map(|((row, col), _)| (index, row, col, to.to_owned())),
                        );
                        Ok(id)
                    };
                match edit {
                    ValueEdit::NumberFormat(format) => {
                        let id = format.id();
                        let code = format_code(id);
                        if matches!(format, ValueNumberFormat::Workbook(_))
                            && (id == 0 || code == "General")
                        {
                            return Err("ブック内に指定された数値書式がありません".into());
                        }
                        update_formats(None, &code, Some(id))?;
                        field.set("numFmtId", &id.to_string());
                    }
                    ValueEdit::NumberFormatCode(code) => {
                        let builtin =
                            (0..164).find(|&id| crate::number_format::builtin(id) == code);
                        let id = update_formats(None, code, builtin)?;
                        field.set("numFmtId", &id.to_string());
                    }
                    ValueEdit::Aggregate(method) => {
                        field.set("subtotal", method.xml());
                        if let Some((_, _, name)) = &caption {
                            field.set("name", &encode_cache_text(name));
                        }
                        let old_id = fields.values[metric].number_format_id.unwrap_or(0);
                        let from = format_code(old_id);
                        if matches!(method, Aggregate::Count | Aggregate::CountNumbers)
                            && fields.values[metric].display == DisplayMode::Normal
                        {
                            field.set("numFmtId", "1");
                            update_formats(Some(&from), "0", Some(1))?;
                        } else if matches!(
                            method,
                            Aggregate::Dispersion {
                                deviation: false,
                                ..
                            }
                        ) && fields.values[metric].display == DisplayMode::Normal
                        {
                            field.set("numFmtId", "0");
                            update_formats(Some(&from), "General", Some(0))?;
                        } else if method.uses_source_number_format()
                            && fields.values[metric].display == DisplayMode::Normal
                            && matches!(
                                (fields.values[metric].aggregate, old_id),
                                (Aggregate::Count | Aggregate::CountNumbers, 1)
                                    | (
                                        Aggregate::Dispersion {
                                            deviation: false,
                                            ..
                                        },
                                        0
                                    )
                            )
                        {
                            let (id, code, from_source) = source_format();
                            let id = update_formats(Some(&from), &code, id)?;
                            field.set("numFmtId", &id.to_string());
                            if from_source {
                                cache_format = Some((fields.values[metric].index, id));
                            }
                        }
                    }
                    ValueEdit::Display(mode) => {
                        field.set("showDataAs", mode.xml());
                        let old_mode = fields.values[metric].display;
                        let id = fields.values[metric].number_format_id.unwrap_or(0);
                        let current_code = format_code(id);
                        let format = match (old_mode, mode, id) {
                            (old, new, _) if !old.is_percent() && new.is_percent() => {
                                Some((current_code, Cow::Borrowed("0.00%"), Some(10), false))
                            }
                            (DisplayMode::Normal, DisplayMode::Index, _) => {
                                Some((current_code, Cow::Borrowed("General"), Some(0), false))
                            }
                            (old, DisplayMode::Index, 10) if old.is_percent() => Some((
                                Cow::Borrowed("0.00%"),
                                Cow::Borrowed("General"),
                                Some(0),
                                false,
                            )),
                            (DisplayMode::Index, DisplayMode::Normal, 0)
                            | (
                                DisplayMode::GrandPercent
                                | DisplayMode::ColumnPercent
                                | DisplayMode::RowPercent,
                                DisplayMode::Normal,
                                10,
                            ) => {
                                let (id, code, from_source) = match fields.values[metric].aggregate
                                {
                                    Aggregate::Count | Aggregate::CountNumbers => {
                                        (Some(1), Cow::Borrowed("0"), false)
                                    }
                                    method if method.uses_source_number_format() => source_format(),
                                    _ => (Some(0), Cow::Borrowed("General"), false),
                                };
                                Some((current_code, code, id, from_source))
                            }
                            _ => None,
                        };
                        if let Some((from, to, id, from_source)) = format {
                            let id = update_formats(Some(&from), &to, id)?;
                            field.set("numFmtId", &id.to_string());
                            if from_source {
                                cache_format = Some((fields.values[metric].index, id));
                            }
                        }
                    }
                }
                changed = true;
            }
            for (field, boundary) in update.rank_boundaries {
                let rank = table
                    .child_mut("filters")
                    .and_then(|node| {
                        node.elements_mut().find(|filter| {
                            matches!(filter.attr("type"), Some("count" | "percent" | "sum"))
                                && filter
                                    .attr("fld")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                                    == Some(field)
                        })
                    })
                    .and_then(|node| node.child_mut("autoFilter"))
                    .and_then(|node| node.child_mut("filterColumn"))
                    .and_then(|node| node.child_mut("top10"))
                    .ok_or(UNSUPPORTED)?;
                let value = boundary.to_string();
                if rank.attr("filterVal").is_some_and(|old| old != value) {
                    rank.set("filterVal", &value);
                    changed = true;
                }
            }
            if changed
                && let Some(new) = table.child("location")
                    .and_then(|location| location.attr("ref"))
                    .and_then(crate::model::range)
                && (area.0, area.1) == (new.0, new.1)
                && area != new
            {
                report_sizes.push((index, area, new));
            }
            if changed {
                parts.insert(
                    part.clone(),
                    String::from_utf8(table.bytes()).map_err(|e| e.to_string())?,
                );
            }
        }
        if update.changed {
            match &updated_cache {
                Some((prior_records, prior_stats)) if !page_indices.is_empty() => {
                    let page_items_agree = page_indices.iter().all(|index| {
                        prior_stats.get(index).map(|field| &field.appended)
                            == update.stats.get(index).map(|field| &field.appended)
                    });
                    if !page_items_agree || prior_records.bytes() != updated_records.bytes() {
                        return Err("共有ピボットキャッシュの更新がテーブル間で一致しません".into());
                    }
                }
                Some(_) => {}
                None => updated_cache = Some((updated_records, update.stats)),
            }
        }
    }
    let mut definition_changed = false;
    if let Some((index, id)) = cache_format
        && let Some(field) = definition.child_mut("cacheFields").and_then(|fields| {
            fields
                .elements_mut()
                .filter(|field| field.local() == "cacheField")
                .nth(index)
        })
        && field
            .attr("numFmtId")
            .and_then(|id| id.trim().parse::<u32>().ok())
            != Some(id)
    {
        field.set("numFmtId", &id.to_string());
        definition_changed = true;
    }
    if let Some((records, stats)) = updated_cache {
        let record_count = records
            .elements()
            .filter(|record| record.local() == "r")
            .count()
            .to_string();
        parts.insert(
            record_part,
            String::from_utf8(records.bytes()).map_err(|e| e.to_string())?,
        );
        if definition.attr("recordCount") != Some(&record_count) {
            definition.set("recordCount", &record_count);
            definition_changed = true;
        }
        if let Some(cache_fields) = definition.child_mut("cacheFields") {
            for (index, field) in cache_fields
                .elements_mut()
                .filter(|field| field.local() == "cacheField")
                .enumerate()
            {
                let Some(stats) = stats.get(&index) else {
                    if let Some(labels) = expanded_axis.get(&index) {
                        let shared = field.child_mut("sharedItems").ok_or(UNSUPPORTED)?;
                        for label in labels {
                            let exists = shared
                                .elements()
                                .any(|item| RowKey::from_item(item).as_ref() == Some(label));
                            if !exists {
                                shared.push(label.cache_item(shared).ok_or(UNSUPPORTED)?);
                            }
                        }
                        update_shared_scalar_types(shared);
                        shared.set("count", &shared.elements().count().to_string());
                        definition_changed = true;
                    }
                    continue;
                };
                if (stats.type_changed || !stats.appended.is_empty())
                    && field.child("sharedItems").is_none()
                {
                    field.push(field.new_child("sharedItems"));
                }
                let Some(shared) = field.child_mut("sharedItems") else {
                    continue;
                };
                if stats.type_changed {
                    let numeric = stats.minimum.is_finite();
                    for (key, flag) in [
                        ("containsBlank", stats.blank),
                        ("containsNumber", numeric),
                        ("containsString", stats.text),
                        ("containsNonDate", numeric || stats.has_nonnumeric()),
                        (
                            "containsSemiMixedTypes",
                            stats.blank || stats.has_nonnumeric(),
                        ),
                        (
                            "containsMixedTypes",
                            [
                                numeric,
                                stats.date_bounds.is_some(),
                                stats.text,
                                stats.boolean,
                                stats.error,
                            ]
                            .into_iter()
                            .filter(|present| *present)
                            .count()
                                > 1,
                        ),
                    ] {
                        shared.set(key, if flag { "1" } else { "0" });
                    }
                    if !numeric {
                        for key in ["minValue", "maxValue", "containsInteger"] {
                            shared.remove_attribute(key);
                        }
                    }
                    definition_changed = true;
                }
                if !stats.appended.is_empty() {
                    for (value, timestamp) in &stats.appended {
                        shared.push(
                            value
                                .cache_item_with_timestamp(shared, timestamp.as_deref())
                                .ok_or(UNSUPPORTED)?,
                        );
                    }
                    let count = shared.elements().count();
                    shared.set("count", &count.to_string());
                    definition_changed = true;
                }
                let long_text = stats.long_text;
                let long_text_flag = if long_text { "1" } else { "0" };
                if shared
                    .attr("longText")
                    .is_some_and(|old| old != long_text_flag)
                    || long_text && shared.attr("longText").is_none()
                {
                    shared.set("longText", long_text_flag);
                    definition_changed = true;
                }
                let stale_date_metadata = stats.date_bounds.is_none()
                    && (matches!(shared.attr("containsDate"), Some("1" | "true"))
                        || shared.attr("minDate").is_some()
                        || shared.attr("maxDate").is_some());
                if stats.date_changed
                    || stats.type_changed && (stats.date_bounds.is_some() || stale_date_metadata)
                {
                    let has_dates = stats.date_bounds.is_some();
                    if let Some([(_, min), (_, max)]) = &stats.date_bounds {
                        shared.set("minDate", min);
                        shared.set("maxDate", max);
                    } else {
                        shared.remove_attribute("minDate");
                        shared.remove_attribute("maxDate");
                    }
                    shared.set("containsDate", if has_dates { "1" } else { "0" });
                    if !stats.type_changed {
                        let flag = stats.minimum.is_finite() || stats.has_nonnumeric();
                        shared.set("containsNonDate", if flag { "1" } else { "0" });
                    }
                    definition_changed = true;
                }
                if !stats.minimum.is_finite() {
                    continue;
                }
                for (key, value) in [
                    ("minValue", stats.minimum.to_string()),
                    ("maxValue", stats.maximum.to_string()),
                    (
                        "containsInteger",
                        if stats.integers {
                            "1".into()
                        } else {
                            "0".into()
                        },
                    ),
                ] {
                    if shared
                        .attr(key)
                        .map_or(stats.type_changed, |old| old != value)
                    {
                        shared.set(key, &value);
                        definition_changed = true;
                    }
                }
            }
        }
    }
    if definition_changed {
        parts.insert(
            cache_part,
            String::from_utf8(definition.bytes()).map_err(|e| e.to_string())?,
        );
    }
    let plan = RefreshPlan {
        before: None,
        restored_cells: Vec::new(),
        parts,
        output,
        errors,
        formats,
        labels,
        report_sizes,
        expansions,
        contractions,
    };
    if plan.has_changes()
        && (cache.area.0 + 1..=cache.area.2).any(|row| {
            (cache.area.1..=cache.area.3).any(|column| {
                source
                    .cell(row, column)
                    .is_some_and(|cell| cell.input.starts_with('='))
            })
        })
    {
        let candidate = plan.trial(doc)?;
        let Content::Sheets(candidate_sheets) = &candidate.content else {
            return Err(UNSUPPORTED.into());
        };
        let candidate_source = candidate_sheets
            .iter()
            .find(|sheet| sheet.name == cache.sheet)
            .ok_or(UNSUPPORTED)?;
        if compare_records(
            package,
            &candidate.pivot_record_edits,
            &cache,
            candidate_source,
        ) != Some(true)
        {
            return Err(
                "再集計後に元データの数式結果が変わるため、ピボットの更新を中止しました".into(),
            );
        }
    }
    Ok(plan)
}

fn overlaps(a: PrintArea, b: PrintArea) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}

fn overlaps_worksheet_table(
    package: &Package,
    sheet_part: &str,
    edits: &BTreeMap<String, String>,
    expansion: PrintArea,
) -> Result<bool> {
    for (_, table) in worksheet_tables(package, sheet_part, edits)? {
        let area = table
            .attr("ref")
            .and_then(crate::model::range)
            .ok_or("テーブルの範囲が不正です")?;
        if overlaps(expansion, area) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn update_shared_scalar_types(shared: &mut Element) {
    let mut kinds = BTreeSet::new();
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut integers = true;
    let mut date_bounds = None;
    let mut long_text = false;
    for item in shared.elements() {
        kinds.insert(item.local().to_owned());
        match RowKey::from_item(item) {
            Some(RowKey::Number(bits)) => {
                let value = f64::from_bits(bits);
                min = min.min(value);
                max = max.max(value);
                integers &= value.fract() == 0.;
            }
            Some(RowKey::Date(_)) => {
                if let Some(timestamp) = item.attr("v") {
                    record_date_bounds(&mut date_bounds, timestamp);
                }
            }
            Some(RowKey::Text(value)) => long_text |= value.encode_utf16().count() > 255,
            _ => {}
        }
    }
    let numeric = min.is_finite();
    let blank = kinds.remove("m");
    for (attribute, present) in [
        ("containsBlank", blank),
        ("containsNumber", numeric),
        ("containsDate", kinds.contains("d")),
        ("containsNonDate", kinds.iter().any(|kind| kind != "d")),
        ("containsInteger", numeric && integers),
        ("containsString", kinds.contains("s")),
        ("longText", long_text),
        ("containsMixedTypes", kinds.len() > 1),
        (
            "containsSemiMixedTypes",
            blank || kinds.iter().any(|kind| !matches!(kind.as_str(), "n" | "d")),
        ),
    ] {
        shared.set(attribute, if present { "1" } else { "0" });
    }
    if numeric {
        shared.set("minValue", &min.to_string());
        shared.set("maxValue", &max.to_string());
    } else {
        shared.remove_attribute("minValue");
        shared.remove_attribute("maxValue");
    }
    if let Some([(_, min), (_, max)]) = date_bounds {
        shared.set("minDate", &min);
        shared.set("maxDate", &max);
    } else {
        shared.remove_attribute("minDate");
        shared.remove_attribute("maxDate");
    }
}

type DateBounds = Option<[(chrono::NaiveDateTime, String); 2]>;

fn record_date_bounds(bounds: &mut DateBounds, timestamp: &str) -> Option<()> {
    let timestamp = timestamp.trim();
    let date = crate::date_format::iso_datetime(timestamp)?;
    let [minimum, maximum] =
        bounds.get_or_insert_with(|| [(date, timestamp.to_owned()), (date, timestamp.to_owned())]);
    if date < minimum.0 {
        *minimum = (date, timestamp.to_owned());
    }
    if date > maximum.0 {
        *maximum = (date, timestamp.to_owned());
    }
    Some(())
}

#[test]
fn shared_items_remove_stale_numeric_and_date_bounds() {
    let mut shared = Element::new("sharedItems")
        .with("minValue", "1")
        .with("maxValue", "2")
        .with("minDate", "2020-01-01T00:00:00")
        .with("maxDate", "2020-01-02T00:00:00");
    shared.push(shared.new_child("s").with("v", "東京"));
    shared.push(shared.new_child("m"));
    update_shared_scalar_types(&mut shared);
    for attr in ["minValue", "maxValue", "minDate", "maxDate"] {
        assert!(shared.attr(attr).is_none(), "{attr}");
    }
    assert_eq!(shared.attr("containsBlank"), Some("1"));
    assert_eq!(shared.attr("containsString"), Some("1"));
    assert_eq!(shared.attr("longText"), Some("0"));
    shared.push(shared.new_child("s").with("v", &"🦀".repeat(128)));
    update_shared_scalar_types(&mut shared);
    assert_eq!(shared.attr("longText"), Some("1"));
    for timestamp in [
        "2020-01-02T00:00:00.123456788",
        "2020-01-02T00:00:00.123456789",
        "2020-01-01",
    ] {
        shared.push(shared.new_child("d").with("v", timestamp));
    }
    update_shared_scalar_types(&mut shared);
    assert_eq!(shared.attr("minDate"), Some("2020-01-01"));
    assert_eq!(
        shared.attr("maxDate"),
        Some("2020-01-02T00:00:00.123456789")
    );
}

#[allow(clippy::too_many_arguments)]
fn extend_pivot_axis(
    table: &mut Element,
    field: usize,
    shared: &[&Element],
    new_labels: &[RowKey],
    area: PrintArea,
    shared_additions: &mut Vec<RowKey>,
    metrics: &[usize],
    horizontal: bool,
    outer: bool,
) -> Option<()> {
    use super::super::Node;

    let items = table
        .child_mut("pivotFields")?
        .elements_mut()
        .filter(|node| node.local() == "pivotField")
        .nth(field)?
        .child_mut("items")?;
    let mut added = Vec::new();
    for label in new_labels {
        let index = shared
            .iter()
            .position(|item| RowKey::from_item(item).as_ref() == Some(label))
            .unwrap_or_else(|| {
                let index = shared_additions
                    .iter()
                    .position(|existing| existing == label)
                    .unwrap_or_else(|| {
                        shared_additions.push(label.clone());
                        shared_additions.len() - 1
                    });
                shared.len() + index
            });
        let existing = {
            let mut matches = items.elements().enumerate().filter(|(_, item)| {
                item.attr("x").and_then(|value| value.trim().parse().ok()) == Some(index)
            });
            if let Some((position, item)) = matches.next() {
                if matches.next().is_some()
                    || !matches!(item.attr("t"), None | Some("data"))
                    || matches!(item.attr("h").map(str::trim), Some("1" | "true"))
                {
                    return None;
                }
                Some(position)
            } else {
                None
            }
        };
        let item_index = existing.unwrap_or_else(|| {
            let position = items.elements().count();
            items.push(items.new_child("item").with("x", &index.to_string()));
            position
        });
        added.push(item_index);
    }
    items.set("count", &items.elements().count().to_string());
    let rows = table.child_mut(if horizontal { "colItems" } else { "rowItems" })?;
    if outer {
        let mut members = rows.children.iter_mut().filter_map(|node| match node {
            Node::Element(item) => Some(item),
            _ => None,
        });
        let mut insertions = Vec::new();
        let mut previous = None;
        for (position, item) in members.by_ref().enumerate() {
            let metric = item.attr("i").unwrap_or("0").trim().parse::<usize>().ok()?;
            if let Some(prior) = previous
                && prior != metric
            {
                insertions.push((position, prior));
            }
            if matches!(item.attr("t"), Some("grand" | "default")) {
                insertions.push((position, metric));
                previous = None;
            } else {
                previous = Some(metric);
            }
        }
        if let Some(metric) = previous {
            insertions.push((rows.elements().count(), metric));
        }
        for (position, metric) in insertions.into_iter().rev() {
            let position = rows
                .children
                .iter()
                .enumerate()
                .filter(|(_, node)| matches!(node, Node::Element(_)))
                .nth(position)
                .map_or(rows.children.len(), |(index, _)| index);
            for &index in added.iter().rev() {
                let mut row = rows
                    .new_child("i")
                    .with("i", &metric.to_string())
                    .with("r", "1");
                row.push(row.new_child("x").with("v", &index.to_string()));
                rows.children.insert(position, Node::Element(row));
            }
        }
    } else {
        let grand = rows
            .children
            .iter()
            .position(|node| {
                matches!(node, Node::Element(item)
        if item.local() == "i" && item.attr("t") == Some("grand"))
            })
            .unwrap_or(rows.children.len());
        let mut position = grand;
        for index in added {
            if metrics.is_empty() {
                let mut row = rows.new_child("i");
                row.push(row.new_child("x").with("v", &index.to_string()));
                rows.children.insert(position, Node::Element(row));
                position += 1;
            } else {
                for (offset, &metric) in metrics.iter().enumerate() {
                    let mut row = rows.new_child("i").with("i", &metric.to_string());
                    if offset == 0 {
                        row.push(row.new_child("x").with("v", &index.to_string()));
                    } else {
                        row.set("r", "1");
                    }
                    row.push(row.new_child("x").with("v", &metric.to_string()));
                    rows.children.insert(position, Node::Element(row));
                    position += 1;
                }
            }
        }
    }
    rows.set("count", &rows.elements().count().to_string());
    let (top, left, mut bottom, mut right) = area;
    let additional = (new_labels.len() * metrics.len().max(1)) as u32;
    if horizontal {
        right += additional;
    } else {
        bottom += additional;
    }
    table.child_mut("location")?.set(
        "ref",
        &format!(
            "{}:{}",
            crate::model::address(top, left),
            crate::model::address(bottom, right),
        ),
    );
    Some(())
}

fn contract_axes(
    table: &mut Element,
    area: PrintArea,
    first_data_row: u32,
    first_data_col: u32,
    kept_rows: &[u32],
    kept_columns: Option<&[u32]>,
) -> Option<()> {
    use super::super::Node;
    let mut retain = |name, first, kept: &[u32]| -> Option<()> {
        let items = table.child_mut(name)?;
        let mut positions = first..;
        let mut previous = Vec::new();
        let mut gap = false;
        let mut children = Vec::new();
        for mut node in std::mem::take(&mut items.children) {
            if let Node::Element(item) = &mut node
                && item.local() == "i"
            {
                let repeat = item.attr("r").unwrap_or("0").trim().parse::<usize>().ok()?;
                let mut indexes = previous.get(..repeat)?.to_vec();
                indexes.extend(item.elements().cloned());
                previous = indexes;
                if kept.binary_search(&positions.next()?).is_err() {
                    gap = true;
                    continue;
                }
                if gap && repeat > 0 {
                    item.remove_attribute("r");
                    item.children = previous.iter().cloned().map(Node::Element).collect();
                }
                gap = false;
            }
            children.push(node);
        }
        items.children = children;
        items.set("count", &kept.len().to_string());
        Some(())
    };
    let (top, left, _, mut right) = area;
    retain("rowItems", first_data_row, kept_rows)?;
    if let Some(kept) = kept_columns {
        retain("colItems", first_data_col, kept)?;
        right = first_data_col - 1 + kept.len() as u32;
    }
    table.child_mut("location")?.set(
        "ref",
        &format!(
            "{}:{}",
            crate::model::address(top, left),
            crate::model::address(first_data_row - 1 + kept_rows.len() as u32, right),
        ),
    );
    Some(())
}

struct RecordUpdate {
    output: Vec<(u32, u32, f64)>,
    errors: Vec<OutputError>,
    display_cells: Vec<(u32, u32)>,
    relocated_format_cells: Vec<((u32, u32), (u32, u32))>,
    new_formats: Vec<(u32, u32, u32)>,
    changed: bool,
    rank_boundaries: Vec<(usize, f64)>,
    stats: BTreeMap<usize, FieldStats>,
    page_items: BTreeMap<usize, BTreeMap<usize, bool>>,
    new_labels: Vec<RowKey>,
    new_columns: Vec<RowKey>,
    column_expansion_metrics: Vec<usize>,
    outer_column_items: Vec<(u32, bool)>,
    outer_row_items: Vec<(u32, bool)>,
    total_columns: u32,
    labels: Vec<(u32, u32, OutputLabel)>,
    total_rows: u32,
    expansion_metrics: Vec<usize>,
    kept_rows: Option<Vec<u32>>,
    kept_columns: Option<Vec<u32>>,
    column_headings: BTreeMap<u32, u32>,
    row_headings: BTreeMap<u32, u32>,
}
struct FieldStats {
    date_system: DateSystem,
    minimum: f64,
    maximum: f64,
    integers: bool,
    shared_values: BTreeMap<(RowKey, Option<chrono::NaiveDateTime>), usize>,
    appended: Vec<(RowKey, Option<String>)>,
    transition_supported: bool,
    type_changed: bool,
    date_changed: bool,
    date_bounds: DateBounds,
    blank: bool,
    text: bool,
    boolean: bool,
    error: bool,
    long_text: bool,
}

#[test]
fn shared_date_values_keep_distinct_nanoseconds() {
    let first = "2020-01-02T00:00:00.123456788";
    let second = "2020-01-02T00:00:00.123456789";
    let existing = Element::new("d").with("v", first);
    let key = RowKey::from_item(&existing).unwrap();
    let mut stats = FieldStats::new(&[&existing], DateSystem::Excel1900);
    assert_eq!(
        stats.shared_index(key.clone(), Some(first.into()), 1, 10),
        Some(0)
    );
    assert_eq!(
        stats.shared_index(key.clone(), Some(second.into()), 1, 10),
        Some(1)
    );
    assert_eq!(stats.shared_index(key, Some(second.into()), 1, 10), Some(1));
}

impl FieldStats {
    fn new(shared: &[&Element], date_system: DateSystem) -> Self {
        let mut stats = Self {
            date_system,
            minimum: f64::INFINITY,
            maximum: f64::NEG_INFINITY,
            integers: true,
            shared_values: BTreeMap::new(),
            appended: Vec::new(),
            transition_supported: true,
            type_changed: false,
            date_changed: false,
            date_bounds: None,
            blank: false,
            text: false,
            boolean: false,
            error: false,
            long_text: false,
        };
        for (index, item) in shared.iter().enumerate() {
            let value = if item.local() == "e" {
                item.attr("v").map(|text| RowKey::Error(text.into()))
            } else {
                RowKey::from_item(item)
            };
            let timestamp = (item.local() == "d").then(|| item.attr("v")).flatten();
            if let Some(value) = value
                && stats.observe(&value, timestamp).is_some()
                && let Some(key) = stats.shared_key(&value, timestamp)
            {
                stats.shared_values.entry(key).or_insert(index);
            } else {
                stats.transition_supported = false;
            }
        }
        stats
    }

    fn has_nonnumeric(&self) -> bool {
        self.text || self.boolean || self.error
    }

    fn observe(&mut self, value: &RowKey, timestamp: Option<&str>) -> Option<()> {
        match value {
            RowKey::Number(bits) => {
                let value = f64::from_bits(*bits);
                self.minimum = self.minimum.min(value);
                self.maximum = self.maximum.max(value);
                self.integers &= value.fract() == 0.;
            }
            RowKey::Blank => self.blank = true,
            RowKey::Text(value) => {
                self.text = true;
                self.long_text |= value.encode_utf16().count() > 255;
            }
            RowKey::Boolean(_) => self.boolean = true,
            RowKey::Error(_) => self.error = true,
            RowKey::Date(_) => {
                record_date_bounds(&mut self.date_bounds, timestamp?)?;
            }
        }
        Some(())
    }

    fn shared_key(
        &self,
        value: &RowKey,
        timestamp: Option<&str>,
    ) -> Option<(RowKey, Option<chrono::NaiveDateTime>)> {
        if matches!(value, RowKey::Date(_)) {
            let timestamp = timestamp?.trim();
            let serial = iso_cell_in(timestamp, self.date_system)?.0;
            return Some((
                RowKey::Date(number_key(serial)),
                Some(crate::date_format::iso_datetime(timestamp)?),
            ));
        }
        Some((value.clone(), None))
    }

    fn shared_index(
        &mut self,
        value: RowKey,
        timestamp: Option<String>,
        original_count: usize,
        limit: usize,
    ) -> Option<usize> {
        let key = self.shared_key(&value, timestamp.as_deref())?;
        if let Some(&index) = self.shared_values.get(&key) {
            return Some(index);
        }
        let index = original_count + self.appended.len();
        if index >= limit {
            return None;
        }
        self.appended.push((value, timestamp));
        self.shared_values.insert(key, index);
        Some(index)
    }

    fn write(
        &mut self,
        item: &mut Element,
        old: &RowKey,
        (value, timestamp): (RowKey, Option<String>),
        original_count: usize,
        limit: usize,
    ) -> Option<()> {
        let numeric_change = matches!((old, &value), (RowKey::Number(_), RowKey::Number(_)));
        let date_change = matches!((old, &value), (RowKey::Date(_), RowKey::Date(_)));
        let touches_date = matches!(old, RowKey::Date(_)) || matches!(value, RowKey::Date(_));
        if !numeric_change && !date_change && !self.transition_supported {
            return None;
        }
        if item.local() == "x" {
            let index = self.shared_index(value, timestamp, original_count, limit)?;
            item.set("v", &index.to_string());
        } else if numeric_change {
            let RowKey::Number(bits) = value else {
                return None;
            };
            item.set("v", &f64::from_bits(bits).to_string());
        } else if date_change {
            item.set("v", timestamp.as_deref()?);
        } else {
            let expected_attrs = usize::from(item.local() != "m");
            if item.attrs.len() != expected_attrs || !item.children.is_empty() {
                return None;
            }
            *item = value.cache_item_with_timestamp(item, timestamp.as_deref())?;
        }
        self.type_changed |= !numeric_change && !date_change;
        self.date_changed |= touches_date;
        Some(())
    }
}

fn number_key(value: f64) -> u64 {
    if value == 0. { 0 } else { value.to_bits() }
}

fn fields(
    table: &Element,
    system: DateSystem,
    today: Option<chrono::NaiveDate>,
) -> Option<Fields<'_>> {
    let location = table.child("location")?;
    let first_data_row = location.attr("firstDataRow")?.trim().parse().ok()?;
    let first_data_col = location.attr("firstDataCol")?.trim().parse().ok()?;
    let mut rows = table
        .child("rowFields")?
        .elements()
        .filter(|e| e.local() == "field");
    let is_values_axis = |field: &Element| {
        field.local() == "field"
            && field
                .attr("x")
                .and_then(|index| index.trim().parse::<i32>().ok())
                == Some(-2)
    };
    let measures_on_rows = matches!(table.attr("dataOnRows").map(str::trim), Some("1" | "true"));
    let first_row_field = rows.next()?;
    let outer_rows = measures_on_rows && is_values_axis(first_row_field);
    let row = if outer_rows {
        rows.next()?
    } else {
        first_row_field
    }
    .attr("x")?
    .trim()
    .parse()
    .ok()?;
    let mut row_indices = vec![row];
    let mut label_filters = BTreeMap::new();
    let mut value_filters = Vec::<ValueFilter>::new();
    for filter in table
        .child("filters")
        .into_iter()
        .flat_map(Element::elements)
    {
        let kind = filter.attr("type")?;
        if kind.starts_with("value") || matches!(kind, "count" | "percent" | "sum") {
            let filter = ValueFilter::read(filter)?;
            if value_filters
                .iter()
                .any(|other| other.field == filter.field)
            {
                return None;
            }
            value_filters.push(filter);
        } else {
            let index = filter.attr("fld")?.trim().parse().ok()?;
            if label_filters
                .insert(index, LabelFilter::read(filter, system, today)?)
                .is_some()
            {
                return None;
            }
        }
    }
    if value_filters.len() > 1 && value_filters.iter().any(|filter| filter.order.is_some()) {
        value_filters.sort_by_key(|filter| filter.order);
        if value_filters.iter().any(|filter| filter.order.is_none())
            || value_filters
                .windows(2)
                .any(|pair| pair[0].order == pair[1].order)
        {
            return None;
        }
    }
    let values = table
        .child("dataFields")?
        .elements()
        .filter(|e| e.local() == "dataField")
        .map(value_field)
        .collect::<Option<Vec<_>>>()?;
    let columns = table
        .child("colFields")
        .into_iter()
        .flat_map(Element::elements)
        .collect::<Vec<_>>();
    if values.is_empty()
        || values.len() > 64
        || value_filters
            .iter()
            .any(|filter| filter.measure >= values.len())
        || (!value_filters.is_empty()
            && values
                .iter()
                .any(|field| field.display != DisplayMode::Normal))
    {
        return None;
    }
    let row_items = table.child("rowItems").zip(
        table
            .child("pivotFields")
            .and_then(|fields| {
                fields
                    .elements()
                    .filter(|field| field.local() == "pivotField")
                    .nth(row)
            })
            .and_then(|field| field.child("items")),
    );
    let real_column = match columns.as_slice() {
        [column] if (values.len() == 1 || measures_on_rows) && !is_values_axis(column) => {
            Some((*column, outer_rows))
        }
        [column, measure]
            if !measures_on_rows
                && values.len() > 1
                && !is_values_axis(column)
                && is_values_axis(measure) =>
        {
            Some((*column, false))
        }
        [measure, column]
            if !measures_on_rows
                && values.len() > 1
                && is_values_axis(measure)
                && !is_values_axis(column) =>
        {
            Some((*column, true))
        }
        _ => None,
    };
    let column_axis = if let Some((column, measures_outer)) = real_column {
        let index = column.attr("x")?.trim().parse::<usize>().ok()?;
        let field = table
            .child("pivotFields")?
            .elements()
            .filter(|field| field.local() == "pivotField")
            .nth(index)?;
        if column.local() != "field"
            || field.attr("axis") != Some("axisCol")
            || index == row
            || first_data_row == 0
            || if measures_on_rows {
                values.len() < 2 || !matches!(first_data_col, 1 | 2)
            } else {
                first_data_col != 1
            }
            || row_items.is_none()
        {
            return None;
        }
        Some(ColumnAxis {
            index,
            items: table.child("colItems")?,
            labels: field.child("items")?,
            first_data_row,
            measures_on_rows,
            measures_outer,
        })
    } else {
        None
    };
    if value_filters.iter().any(|filter| {
        filter.field != row
            && column_axis
                .as_ref()
                .is_none_or(|axis| axis.index != filter.field)
    }) {
        return None;
    }
    let vertical = if measures_on_rows {
        if (!outer_rows && !rows.next().is_some_and(is_values_axis))
            || rows.next().is_some()
            || (outer_rows && column_axis.is_none())
            || (!columns.is_empty() && column_axis.is_none())
            || first_data_row == 0
            || !matches!(first_data_col, 1 | 2)
        {
            return None;
        }
        let (items, labels) = row_items?;
        column_axis.is_none().then_some(VerticalValues {
            items,
            labels,
            first_data_row,
            first_data_col,
        })
    } else {
        let valid_columns = column_axis.is_some()
            || columns.is_empty() && values.len() == 1
            || columns.len() == 1 && is_values_axis(columns[0]);
        for field in rows {
            let index = field.attr("x")?.trim().parse().ok()?;
            if row_indices.contains(&index) || row_indices.len() >= 8 {
                return None;
            }
            row_indices.push(index);
        }
        if !valid_columns
            || (column_axis.is_none() && first_data_row != 1)
            || (column_axis.is_some() && row_indices.len() != 1)
            || (first_data_col != 1 && first_data_col != row_indices.len() as u32)
        {
            return None;
        }
        None
    };
    let hierarchy_labels = if row_indices.len() > 1 {
        if row_items.is_none() || !value_filters.is_empty() {
            return None;
        }
        let fields: Vec<_> = table
            .child("pivotFields")?
            .elements()
            .filter(|field| field.local() == "pivotField")
            .collect();
        row_indices
            .iter()
            .map(|&index| {
                let field = fields.get(index)?;
                (field.attr("axis") == Some("axisRow")).then_some(field.child("items")?)
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        Vec::new()
    };
    if label_filters.keys().any(|index| {
        !row_indices.contains(index) && column_axis.as_ref().is_none_or(|axis| axis.index != *index)
    }) {
        return None;
    }
    let mut filters = page_filters(table)?;
    if row_indices.iter().any(|index| filters.contains_key(index))
        || column_axis
            .as_ref()
            .is_some_and(|axis| filters.contains_key(&axis.index))
        || values
            .iter()
            .any(|value| filters.contains_key(&value.index))
    {
        return None;
    }
    for (index, field) in table
        .child("pivotFields")
        .into_iter()
        .flat_map(Element::elements)
        .filter(|field| field.local() == "pivotField")
        .enumerate()
    {
        let Some(items) = field.child("items") else {
            continue;
        };
        if matches!(label_filters.get(&index), Some(LabelFilter::Caption(_)))
            && items.elements().any(|item| item.attr("n").is_some())
        {
            return None;
        }
        if !items
            .elements()
            .any(|item| matches!(item.attr("h").map(str::trim), Some("1" | "true")))
        {
            continue;
        }
        let is_row = row_indices.contains(&index) && field.attr("axis") == Some("axisRow");
        let is_column = column_axis.as_ref().is_some_and(|axis| axis.index == index);
        if is_row || is_column {
            filters.insert(index, ItemFilter::Multiple(item_visibility(items)?, false));
        } else if !matches!(filters.get(&index), Some(ItemFilter::Multiple(..))) {
            return None;
        }
    }
    if (!label_filters.is_empty()
        || !value_filters.is_empty()
        || filters
            .values()
            .any(|filter| !matches!(filter, ItemFilter::All)))
        && matches!(
            table.attr("subtotalHiddenItems").map(str::trim),
            Some("1" | "true")
        )
    {
        return None;
    }
    Some(Fields {
        rows: row_indices,
        values,
        vertical,
        filters,
        label_filters,
        value_filters,
        row_items,
        hierarchy_labels,
        first_data_col,
        column_axis,
    })
}

impl ValueFilter {
    fn read(filter: &Element) -> Option<Self> {
        if filter.local() != "filter"
            || ["mpFld", "iMeasureHier", "stringValue1", "stringValue2"]
                .iter()
                .any(|name| filter.attr(name).is_some())
        {
            return None;
        }
        let kind = filter.attr("type")?;
        let rule = match kind {
            "valueBetween" | "valueNotBetween" => Self::range_rule(
                filter_column(filter)?,
                kind == "valueNotBetween",
                finite_value,
            )?,
            "count" | "percent" | "sum" => Self::rank_rule(filter, kind)?,
            _ => Self::comparison_rule(filter, kind)?,
        };
        let measure = filter
            .attr("iMeasureFld")
            .unwrap_or("0")
            .trim()
            .parse()
            .ok()?;
        let order = match filter
            .attr("evalOrder")
            .unwrap_or("-1")
            .trim()
            .parse::<i64>()
            .ok()?
        {
            -1 => None,
            value if value > 0 => Some(u32::try_from(value).ok()?),
            _ => return None,
        };
        Some(Self {
            field: filter.attr("fld")?.trim().parse().ok()?,
            order,
            measure,
            rule,
        })
    }

    fn selection<K: Clone + Ord>(
        &self,
        groups: &BTreeMap<K, Vec<Accumulator>>,
        metric: usize,
    ) -> Option<(BTreeSet<K>, Option<f64>)> {
        let ([old, new], boundary) = self.memberships(groups, metric)?;
        (old == new).then_some((new, boundary))
    }

    fn memberships<K: Clone + Ord>(
        &self,
        groups: &BTreeMap<K, Vec<Accumulator>>,
        metric: usize,
    ) -> Option<([BTreeSet<K>; 2], Option<f64>)> {
        let [old_boundary, new_boundary] = if let ValueRule::Rank { limit, top } = self.rule {
            let boundary = |side| {
                let values = groups
                    .values()
                    .map(|group| group[metric].result()[side])
                    .collect();
                limit.boundary(values, top)
            };
            [Some(boundary(0)?), Some(boundary(1)?)]
        } else {
            [None, None]
        };
        let mut selected = [BTreeSet::new(), BTreeSet::new()];
        for (key, summaries) in groups {
            let [old, new] = summaries[metric].result();
            if self.rule.includes(old, old_boundary)? {
                selected[0].insert(key.clone());
            }
            if self.rule.includes(new, new_boundary)? {
                selected[1].insert(key.clone());
            }
        }
        Some((
            selected,
            if old_boundary != new_boundary {
                new_boundary
            } else {
                None
            },
        ))
    }

    fn comparison_rule(filter: &Element, kind: &str) -> Option<ValueRule> {
        let (operator, expected) = match kind {
            "valueEqual" => (ValueComparison::Equal, "equal"),
            "valueNotEqual" => (ValueComparison::NotEqual, "notEqual"),
            "valueGreaterThan" => (ValueComparison::Greater, "greaterThan"),
            "valueGreaterThanOrEqual" => (ValueComparison::GreaterOrEqual, "greaterThanOrEqual"),
            "valueLessThan" => (ValueComparison::Less, "lessThan"),
            "valueLessThanOrEqual" => (ValueComparison::LessOrEqual, "lessThanOrEqual"),
            _ => return None,
        };
        let custom = single_custom_filter(filter)?;
        if custom.attr("operator").unwrap_or("equal") != expected {
            return None;
        }
        Some(ValueRule::Compare(operator, finite_value(custom)?))
    }

    fn range_rule(
        column: &Element,
        negate: bool,
        bound: impl Fn(&Element) -> Option<f64>,
    ) -> Option<ValueRule> {
        let (low, high) = range_filter_bounds(column, negate)?;
        let (low, high) = (bound(low)?, bound(high)?);
        (low <= high).then_some(ValueRule::Range { low, high, negate })
    }

    fn rank_rule(filter: &Element, kind: &str) -> Option<ValueRule> {
        let rank = only_child(filter_column(filter)?, "top10")?;
        let top = match rank.attr("top").map(str::trim) {
            None | Some("1" | "true") => true,
            Some("0" | "false") => false,
            _ => return None,
        };
        let value = finite_value(rank)?;
        let limit = match (kind, rank.attr("percent").map(str::trim)) {
            ("count", None | Some("0" | "false"))
                if (1. ..=500.).contains(&value) && value.fract() == 0. =>
            {
                RankLimit::Count(value as usize)
            }
            ("percent", Some("1" | "true")) if value > 0. && value <= 100. => {
                RankLimit::Percent(value)
            }
            ("sum", None | Some("0" | "false")) if value > 0. => RankLimit::Sum(value),
            _ => return None,
        };
        Some(ValueRule::Rank { limit, top })
    }
}

impl ValueRule {
    fn includes(&self, value: f64, boundary: Option<f64>) -> Option<bool> {
        if !value.is_finite() {
            return None;
        }
        Some(match *self {
            Self::Compare(operator, threshold) => operator.matches(value, threshold),
            Self::Range { low, high, negate } => (low..=high).contains(&value) != negate,
            Self::Rank { top: true, .. } => value >= boundary?,
            Self::Rank { top: false, .. } => value <= boundary?,
        })
    }
}

impl RankLimit {
    fn boundary(self, mut values: Vec<f64>, top: bool) -> Option<f64> {
        if values.is_empty() || values.iter().any(|value| !value.is_finite()) {
            return None;
        }
        if let Self::Count(count) = self {
            let count = count.min(values.len());
            let index = if top { values.len() - count } else { count - 1 };
            return Some(*values.select_nth_unstable_by(index, f64::total_cmp).1);
        }
        // A cumulative threshold needs a nondecreasing running sum. Zero
        // groups still participate in the comparison against the boundary.
        if values.iter().any(|&value| value < 0.) {
            return None;
        }
        if matches!(self, Self::Percent(_)) && values.iter().all(|&value| value == 0.) {
            return None;
        }
        values.sort_unstable_by(|a, b| if top { b.total_cmp(a) } else { a.total_cmp(b) });
        let last = *values.last()?;
        let (denominator, target) = match self {
            Self::Percent(100.) => return Some(last),
            Self::Percent(percent) => {
                let mut total = ScaledSum::ZERO;
                for &value in &values {
                    total.add(value);
                }
                (total.scaled()?, percent / 100.)
            }
            Self::Sum(sum) => (ScaledProduct::ONE, sum),
            Self::Count(_) => unreachable!(),
        };
        if !target.is_finite() {
            return None;
        }
        let mut sum = ScaledSum::ZERO;
        for value in values.into_iter().filter(|&value| value > 0.) {
            sum.add(value);
            if sum.scaled()?.ratio(denominator)? >= target {
                return Some(value);
            }
        }
        Some(last)
    }
}

#[test]
fn pivot_percent_filter_handles_finite_groups_with_an_overflowing_total() {
    let values = vec![1.2e308, 1.1e308, 1e308];
    assert_eq!(
        RankLimit::Percent(50.).boundary(values.clone(), true),
        Some(1.1e308)
    );
    assert_eq!(
        RankLimit::Percent(50.).boundary(values.clone(), false),
        Some(1.1e308)
    );
    assert_eq!(RankLimit::Percent(100.).boundary(values, true), Some(1e308));
    let tiny = f64::from_bits(1);
    assert_eq!(
        RankLimit::Percent(75.).boundary(vec![tiny, tiny * 2.], true),
        Some(tiny)
    );
}

#[test]
fn pivot_cumulative_filters_can_include_zero_value_groups() {
    let values = vec![0., 2., 0., 8.];
    assert_eq!(RankLimit::Percent(20.).boundary(values.clone(), false), Some(2.));
    assert_eq!(RankLimit::Percent(20.).boundary(values.clone(), true), Some(8.));
    assert_eq!(RankLimit::Percent(100.).boundary(values.clone(), true), Some(0.));
    assert_eq!(RankLimit::Sum(2.).boundary(values.clone(), false), Some(2.));
    assert_eq!(RankLimit::Sum(11.).boundary(values, true), Some(0.));
    assert_eq!(RankLimit::Sum(1.).boundary(vec![0., 0.], false), Some(0.));
    assert_eq!(RankLimit::Percent(20.).boundary(vec![0., 0.], false), None);
    assert_eq!(RankLimit::Sum(2.).boundary(vec![-1., 8.], true), None);
}

#[test]
fn pivot_percent_filter_keeps_the_selected_groups_when_the_boundary_changes() {
    let filter = crate::formats::xml::parse(
        br#"<filter type="percent" fld="0"><autoFilter><filterColumn colId="0">
<top10 top="1" percent="1" val="50"/></filterColumn></autoFilter></filter>"#,
    )
    .unwrap();
    let filter = ValueFilter::read(&filter).unwrap();
    let groups = [
        ("東京", [1.2e308, 1.3e308]),
        ("大阪", [1.1e308, 1.05e308]),
        ("京都", [1e308, 1e308]),
        ("福岡", [0., 0.]),
    ]
    .into_iter()
    .map(|(name, values)| {
        let mut summary = Accumulator::initial(Aggregate::Sum);
        summary.push(values.map(SampleValue::Number));
        (name, vec![summary])
    })
    .collect();
    assert_eq!(
        filter.selection(&groups, 0),
        Some((BTreeSet::from(["東京", "大阪"]), Some(1.05e308)))
    );
}

fn finite_value(element: &Element) -> Option<f64> {
    element
        .attr("val")?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
}

impl LabelFilter {
    fn read(
        filter: &Element,
        system: DateSystem,
        today: Option<chrono::NaiveDate>,
    ) -> Option<Self> {
        let kind = filter.attr("type")?;
        if kind.starts_with("caption") {
            return Some(Self::Caption(CaptionFilter::read(filter)?));
        }
        if filter.local() != "filter"
            || ["mpFld", "iMeasureFld", "iMeasureHier"]
                .iter()
                .any(|name| filter.attr(name).is_some())
        {
            return None;
        }
        let (column, whole_day) = date_filter_column(filter)?;
        if let Some(months) = Self::date_months(kind) {
            let dynamic = only_child(column, "dynamicFilter")?;
            if dynamic.attr("type") != Some(kind)
                || dynamic.attr("valIso").is_some()
                || dynamic.attr("maxValIso").is_some()
                || ["val", "maxVal"].into_iter().any(|attribute| {
                    dynamic
                        .attr(attribute)
                        .is_some_and(|value| value.parse::<f64>().ok() != Some(0.))
                })
            {
                return None;
            }
            return Some(Self::DateMonths(months));
        }
        if let Some(dynamic) = only_child(column, "dynamicFilter") {
            if dynamic.attr("type") != Some(kind) {
                return None;
            }
            let period = RelativePeriod::read(kind)?;
            let saved = saved_date_range(dynamic, system)?;
            let update = if let Some(today) = today {
                let dates @ [start, end] = period.bounds(today)?;
                let current = crate::date_format::excel1900_serial(start)?
                    ..crate::date_format::excel1900_serial(end)?;
                (current != saved).then_some(RelativeDateUpdate { current, dates })
            } else {
                None
            };
            return Some(Self::RelativeDate { saved, update });
        }
        let bound = |element: &Element| {
            let value = element.attr("val")?;
            let serial = if let Some(serial) = finite_value(element) {
                // Convert the calendar day between epochs without rounding the
                // fractional part through an ISO timestamp.
                cache_serial_from_number(serial, system)?
            } else {
                cache_date_serial(value)?
            };
            Some(if whole_day { serial.floor() } else { serial })
        };
        let rule = if matches!(kind, "dateBetween" | "dateNotBetween") {
            ValueFilter::range_rule(column, kind == "dateNotBetween", bound)?
        } else {
            let operator = match kind {
                "dateEqual" => "equal",
                "dateNotEqual" => "notEqual",
                "dateOlderThan" => "lessThan",
                "dateOlderThanOrEqual" => "lessThanOrEqual",
                "dateNewerThan" => "greaterThan",
                "dateNewerThanOrEqual" => "greaterThanOrEqual",
                _ => return None,
            };
            let custom = only_child(only_child(column, "customFilters")?, "customFilter")?;
            if custom.attr("operator").unwrap_or("equal") != operator {
                return None;
            }
            ValueRule::Compare(ValueComparison::from_xml(operator)?, bound(custom)?)
        };
        Some(Self::Date { rule, whole_day })
    }

    fn date_months(kind: &str) -> Option<std::ops::RangeInclusive<u32>> {
        let (prefix, number) = kind.split_at_checked(1)?;
        if number.starts_with('0') {
            return None;
        }
        let number = number.parse().ok()?;
        match prefix {
            "M" if (1..=12).contains(&number) => Some(number..=number),
            "Q" if (1..=4).contains(&number) => Some((3 * number - 2)..=(3 * number)),
            _ => None,
        }
    }

    fn includes(&self, key: &RowKey) -> Option<bool> {
        match (self, key) {
            (Self::Caption(filter), RowKey::Text(label)) => Some(filter.includes(label)),
            (Self::Date { rule, whole_day }, RowKey::Date(bits)) => {
                let serial = f64::from_bits(*bits);
                rule.includes(if *whole_day { serial.floor() } else { serial }, None)
            }
            (Self::DateMonths(months), RowKey::Date(bits)) => {
                use chrono::Datelike;
                let day = f64::from_bits(*bits).floor() as i64;
                let month = crate::date_format::excel1900_date(day)?.month();
                Some(months.contains(&month))
            }
            (Self::RelativeDate { saved, .. }, RowKey::Date(bits)) => {
                Some(saved.contains(&f64::from_bits(*bits)))
            }
            (
                Self::Date { .. } | Self::DateMonths(_) | Self::RelativeDate { .. },
                RowKey::Blank,
            ) => Some(false),
            _ => None,
        }
    }

    fn refresh_membership(&self, key: &RowKey) -> Option<[bool; 2]> {
        let saved = self.includes(key)?;
        let current = match (self, key) {
            (
                Self::RelativeDate {
                    update: Some(update),
                    ..
                },
                RowKey::Date(bits),
            ) => update.current.contains(&f64::from_bits(*bits)),
            _ => saved,
        };
        Some([saved, current])
    }
}

enum RelativePeriod {
    Days(i64),
    Weeks(i64),
    Months(u32, i32),
    YearToDate,
}

impl RelativePeriod {
    fn read(kind: &str) -> Option<Self> {
        Some(match kind {
            "yesterday" => Self::Days(-1),
            "today" => Self::Days(0),
            "tomorrow" => Self::Days(1),
            "lastWeek" => Self::Weeks(-1),
            "thisWeek" => Self::Weeks(0),
            "nextWeek" => Self::Weeks(1),
            "lastMonth" => Self::Months(1, -1),
            "thisMonth" => Self::Months(1, 0),
            "nextMonth" => Self::Months(1, 1),
            "lastQuarter" => Self::Months(3, -1),
            "thisQuarter" => Self::Months(3, 0),
            "nextQuarter" => Self::Months(3, 1),
            "lastYear" => Self::Months(12, -1),
            "thisYear" => Self::Months(12, 0),
            "nextYear" => Self::Months(12, 1),
            "yearToDate" => Self::YearToDate,
            _ => return None,
        })
    }

    fn bounds(&self, today: chrono::NaiveDate) -> Option<[chrono::NaiveDate; 2]> {
        use chrono::{Datelike, Duration, Months, NaiveDate};
        let days = |offset| today.checked_add_signed(Duration::days(offset));
        Some(match *self {
            Self::Days(offset) => [days(offset)?, days(offset + 1)?],
            Self::Weeks(offset) => {
                let start = offset * 7 - i64::from(today.weekday().num_days_from_sunday());
                [days(start)?, days(start + 7)?]
            }
            Self::Months(length, offset) => {
                let month = today.month0() / length * length + 1;
                let base = NaiveDate::from_ymd_opt(today.year(), month, 1)?;
                let span = Months::new(length);
                let start = match offset {
                    -1 => base.checked_sub_months(span)?,
                    1 => base.checked_add_months(span)?,
                    _ => base,
                };
                [start, start.checked_add_months(span)?]
            }
            Self::YearToDate => [NaiveDate::from_ymd_opt(today.year(), 1, 1)?, days(1)?],
        })
    }
}

fn cache_serial_from_number(serial: f64, system: DateSystem) -> Option<f64> {
    let day = serial.floor();
    let cache_day = cache_date_serial(&iso_timestamp_from_serial(day, system)?)?;
    Some((cache_day + serial.fract()).min((cache_day + 1.).next_down()))
}

fn saved_date_range(dynamic: &Element, system: DateSystem) -> Option<std::ops::Range<f64>> {
    let iso_day = |value: &str| {
        let value = value.trim();
        let timestamp = crate::date_format::iso_datetime(value)?;
        if timestamp.time() != chrono::NaiveTime::MIN {
            return None;
        }
        cache_date_serial(value)
    };
    let bound = |number, iso| {
        let value = if let Some(value) = dynamic.attr(number) {
            let serial: f64 = value.trim().parse().ok()?;
            if serial.fract() != 0. {
                return None;
            }
            let numeric = cache_serial_from_number(serial, system)?;
            if let Some(iso) = dynamic.attr(iso)
                && iso_day(iso)? != numeric
            {
                return None;
            }
            numeric
        } else {
            iso_day(dynamic.attr(iso)?)?
        };
        (value == value.floor()).then_some(value)
    };
    let start = bound("val", "valIso")?;
    let end = bound("maxVal", "maxValIso")?;
    (start < end).then_some(start..end)
}

impl RelativeDateUpdate {
    fn write(&self, table: &mut Element, index: usize, system: DateSystem) -> Option<()> {
        let dynamic = table
            .child_mut("filters")?
            .elements_mut()
            .filter(|filter| {
                filter
                    .attr("fld")
                    .and_then(|field| field.trim().parse().ok())
                    == Some(index)
            })
            .find_map(|filter| {
                filter
                    .child_mut("autoFilter")?
                    .child_mut("filterColumn")?
                    .child_mut("dynamicFilter")
            })?;
        for (date, numeric, iso) in [
            (self.dates[0], "val", "valIso"),
            (self.dates[1], "maxVal", "maxValIso"),
        ] {
            let timestamp = format!("{date}T00:00:00");
            if dynamic.attr(numeric).is_some() {
                dynamic.set(numeric, &iso_cell_in(&timestamp, system)?.0.to_string());
            }
            if dynamic.attr(iso).is_some() {
                dynamic.set(iso, &timestamp);
            }
        }
        Some(())
    }
}

#[test]
fn numeric_date_filter_keeps_fractional_boundaries() {
    let boundary = 45_000_f64.next_up();
    for (system, serial) in [
        (DateSystem::Excel1900, boundary),
        (DateSystem::Excel1904, boundary - 1462.),
    ] {
        let xml = format!(
            r#"<filter type="dateEqual"><autoFilter><filterColumn colId="0"><customFilters><customFilter val=" {serial} "/></customFilters></filterColumn></autoFilter></filter>"#
        );
        let filter = super::super::xml::parse(xml.as_bytes()).unwrap();
        let filter = LabelFilter::read(&filter, system, None).unwrap();
        assert_eq!(
            filter.includes(&RowKey::Date(number_key(boundary))),
            Some(true)
        );
        assert_eq!(
            filter.includes(&RowKey::Date(number_key(boundary.next_down()))),
            Some(false)
        );
    }
    let dynamic = Element::new("dynamicFilter")
        .with("val", &1_f64.next_up().to_string())
        .with("maxVal", "2");
    assert!(saved_date_range(&dynamic, DateSystem::Excel1904).is_none());
    let mut dynamic = Element::new("dynamicFilter")
        .with("valIso", " 1904-01-02T00:00:00.000000001 ")
        .with("maxValIso", " 1904-01-03 ");
    assert!(saved_date_range(&dynamic, DateSystem::Excel1904).is_none());
    dynamic.set("val", " 1 ");
    assert!(saved_date_range(&dynamic, DateSystem::Excel1904).is_none());
    dynamic.set("valIso", " 1904-01-02T00:00:00 ");
    assert_eq!(
        saved_date_range(&dynamic, DateSystem::Excel1904),
        Some(1463. ..1464.)
    );
}

#[test]
fn relative_date_refresh_distinguishes_saved_and_current_membership() {
    let xml = br#"<pivotTableDefinition><filters><filter fld="0" type="thisMonth"><autoFilter><filterColumn colId="0"><dynamicFilter type="thisMonth" valIso="2024-03-01T00:00:00" maxValIso="2024-04-02T00:00:00"/></filterColumn></autoFilter></filter></filters></pivotTableDefinition>"#;
    let mut table = super::super::xml::parse(xml).unwrap();
    let filter = table.child("filters").unwrap().child("filter").unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2024, 3, 31).unwrap();
    let filter = LabelFilter::read(filter, DateSystem::Excel1904, Some(today)).unwrap();
    let key = |date| RowKey::Date(number_key(cache_date_serial(date).unwrap()));
    assert_eq!(
        filter.refresh_membership(&key("2024-03-31T12:00:00")),
        Some([true, true])
    );
    assert_eq!(
        filter.refresh_membership(&key("2024-02-29T12:00:00")),
        Some([false, false])
    );
    assert_eq!(
        filter.refresh_membership(&key("2024-04-01T12:00:00")),
        Some([true, false])
    );
    assert_eq!(filter.includes(&key("2024-04-01T12:00:00")), Some(true));
    let LabelFilter::RelativeDate {
        update: Some(update),
        ..
    } = filter
    else {
        panic!()
    };
    update.write(&mut table, 0, DateSystem::Excel1904).unwrap();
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
    assert_eq!(dynamic.attr("valIso"), Some("2024-03-01T00:00:00"));
    assert_eq!(dynamic.attr("maxValIso"), Some("2024-04-01T00:00:00"));
    assert_eq!(
        RelativePeriod::read("thisWeek")
            .unwrap()
            .bounds(today)
            .unwrap(),
        [today, chrono::NaiveDate::from_ymd_opt(2024, 4, 7).unwrap()]
    );
    assert_eq!(
        RelativePeriod::read("yearToDate")
            .unwrap()
            .bounds(today)
            .unwrap()[1],
        chrono::NaiveDate::from_ymd_opt(2024, 4, 1).unwrap()
    );
}

impl CaptionFilter {
    fn read(filter: &Element) -> Option<Self> {
        if filter.local() != "filter"
            || ["mpFld", "iMeasureFld", "iMeasureHier"]
                .iter()
                .any(|name| filter.attr(name).is_some())
        {
            return None;
        }
        let kind = filter.attr("type")?;
        if matches!(kind, "captionBetween" | "captionNotBetween") {
            let negate = kind == "captionNotBetween";
            let (low, high) = range_filter_bounds(filter_column(filter)?, negate)?;
            let (low, high) = (cache_text(low.attr("val")?), cache_text(high.attr("val")?));
            for (attribute, bound) in [
                ("stringValue1", low.as_ref()),
                ("stringValue2", high.as_ref()),
            ] {
                if bound.is_empty()
                    || bound.len() > 1024
                    || !caption_attribute_matches(filter, attribute, bound)
                {
                    return None;
                }
            }
            let (low, high) = (ordered_caption(&low), ordered_caption(&high));
            return (low <= high).then_some(Self::Range { low, high, negate });
        }
        if filter.attr("stringValue2").is_some() {
            return None;
        }
        let ordered = match kind {
            "captionGreaterThan" => Some("greaterThan"),
            "captionGreaterThanOrEqual" => Some("greaterThanOrEqual"),
            "captionLessThan" => Some("lessThan"),
            "captionLessThanOrEqual" => Some("lessThanOrEqual"),
            _ => None,
        };
        if let Some(operator) = ordered {
            let custom = single_custom_filter(filter)?;
            let text = cache_text(custom.attr("val")?);
            if custom.attr("operator") != Some(operator)
                || text.is_empty()
                || text.len() > 1024
                || !caption_attribute_matches(filter, "stringValue1", &text)
            {
                return None;
            }
            return Some(Self::Ordered {
                comparison: ValueComparison::from_xml(operator)?,
                threshold: ordered_caption(&text),
            });
        }
        let (leading, trailing, negate) = match kind {
            "captionEqual" => (false, false, false),
            "captionNotEqual" => (false, false, true),
            "captionBeginsWith" => (false, true, false),
            "captionNotBeginsWith" => (false, true, true),
            "captionEndsWith" => (true, false, false),
            "captionNotEndsWith" => (true, false, true),
            "captionContains" => (true, true, false),
            "captionNotContains" => (true, true, true),
            _ => return None,
        };
        let custom = single_custom_filter(filter)?;
        let operator = custom.attr("operator").unwrap_or("equal");
        if operator != if negate { "notEqual" } else { "equal" } {
            return None;
        }
        let value = cache_text(custom.attr("val")?);
        let text = if leading {
            value.strip_prefix('*')?
        } else {
            value.as_ref()
        };
        let text = if trailing {
            let text = text.strip_suffix('*')?;
            if text.bytes().rev().take_while(|&byte| byte == b'~').count() % 2 != 0 {
                return None;
            }
            text
        } else {
            text
        };
        if text.is_empty()
            || value.len() > 1024
            || !(caption_attribute_matches(filter, "stringValue1", text)
                || literal_caption_pattern(text).is_some_and(|literal| {
                    caption_attribute_matches(filter, "stringValue1", &literal)
                }))
        {
            return None;
        }
        Some(Self::Pattern {
            pattern: caption_pattern(&value)?,
            negate,
        })
    }

    fn includes(&self, label: &str) -> bool {
        match self {
            Self::Pattern { pattern, negate } => {
                pattern.is_match(&label.nfc().collect::<String>()) != *negate
            }
            Self::Range { low, high, negate } => {
                let label = ordered_caption(label);
                (low <= &label && &label <= high) != *negate
            }
            Self::Ordered {
                comparison,
                threshold,
            } => {
                let order = ordered_caption(label).cmp(threshold);
                match comparison {
                    ValueComparison::Greater => order.is_gt(),
                    ValueComparison::GreaterOrEqual => !order.is_lt(),
                    ValueComparison::Less => order.is_lt(),
                    ValueComparison::LessOrEqual => !order.is_gt(),
                    _ => unreachable!(),
                }
            }
        }
    }
}

pub(super) fn ordered_caption(text: &str) -> String {
    text.nfc()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect()
}

fn caption_attribute_matches(filter: &Element, attribute: &str, condition: &str) -> bool {
    filter
        .attr(attribute)
        .is_none_or(|caption| ordered_caption(&cache_text(caption)) == ordered_caption(condition))
}

fn literal_caption_pattern(pattern: &str) -> Option<String> {
    let mut chars = pattern.chars().peekable();
    let mut literal = String::with_capacity(pattern.len());
    while let Some(ch) = chars.next() {
        match ch {
            '*' | '?' => return None,
            '~' if matches!(chars.peek(), Some('*' | '?' | '~')) => literal.push(chars.next()?),
            _ => literal.push(ch),
        }
    }
    Some(literal)
}

#[test]
fn pivot_caption_wildcards_match_normalized_labels_and_preserve_escapes() {
    let filter = crate::formats::xml::parse(
        r#"<filter type="captionContains" stringValue1="が~*"><autoFilter ref="A1"><filterColumn colId="0"><customFilters><customFilter val="*か&#x3099;~**"/></customFilters></filterColumn></autoFilter></filter>"#.as_bytes(),
    ).unwrap();
    let filter = CaptionFilter::read(&filter).unwrap();
    assert!(filter.includes("日本語が*🦀"));
    assert!(filter.includes("日本語か\u{3099}*🦀"));
    assert!(!filter.includes("日本語が🦀"));

    let xml = crate::formats::xml::parse(
        r#"<filter type="captionContains" stringValue1="表*?~"><autoFilter ref="A1"><filterColumn colId="0"><customFilters><customFilter val="*表~*~?~~*"/></customFilters></filterColumn></autoFilter></filter>"#.as_bytes(),
    ).unwrap();
    let escaped = CaptionFilter::read(&xml).unwrap();
    assert!(escaped.includes("集計表*?~🦀"));
    assert!(!escaped.includes("集計表あい~🦀"));

    let xml = crate::formats::xml::parse(
        r#"<filter type="captionContains" stringValue1="🦀_x005F_x0041_"><autoFilter ref="A1"><filterColumn colId="0"><customFilters><customFilter val="*_xD83E__xDD80__x005F_x0041_*"/></customFilters></filterColumn></autoFilter></filter>"#.as_bytes(),
    ).unwrap();
    let escaped = CaptionFilter::read(&xml).unwrap();
    assert!(escaped.includes("東京🦀_x0041_"));
    assert!(!escaped.includes("東京🦀A"));
}

#[test]
fn pivot_caption_filter_accepts_equivalent_metadata_and_custom_condition() {
    let xml = r#"<filter type="captionContains" stringValue1="TIẾNG VIỆT"><autoFilter ref="A1"><filterColumn colId="0"><customFilters><customFilter val="*Tie&#x302;&#x301;ng Vie&#x323;&#x302;t*"/></customFilters></filterColumn></autoFilter></filter>"#;
    let source = crate::formats::xml::parse(xml.as_bytes()).unwrap();
    let filter = CaptionFilter::read(&source).unwrap();
    assert!(filter.includes("資料: tiếng Việt 🦀"));
    assert!(!filter.includes("資料: Tieng Viet"));

    let mut inconsistent = source;
    inconsistent.set("stringValue1", "TIẾNG ANH");
    assert!(CaptionFilter::read(&inconsistent).is_none());
}

#[test]
fn ordered_pivot_captions_compare_canonically_equivalent_spellings() {
    let range = CaptionFilter::Range {
        low: ordered_caption("Tiếng Việt"),
        high: ordered_caption("Tiếng Việt"),
        negate: false,
    };
    assert!(range.includes("TIÊ\u{0301}NG VIÊ\u{0323}T"));
    assert!(!range.includes("Tieng Viet"));
    let less = CaptionFilter::Ordered {
        comparison: ValueComparison::Less,
        threshold: ordered_caption("が"),
    };
    assert!(!less.includes("か\u{3099}"));
    assert!(less.includes("か"));
}

fn range_filter_bounds(column: &Element, negate: bool) -> Option<(&Element, &Element)> {
    let custom = only_child(column, "customFilters")?;
    if !matches!(
        (negate, custom.attr("and").map(str::trim)),
        (false, Some("1" | "true")) | (true, None | Some("0" | "false"))
    ) {
        return None;
    }
    let mut children = custom.elements();
    let first = children.next()?;
    let second = children.next()?;
    if children.next().is_some()
        || first.local() != "customFilter"
        || second.local() != "customFilter"
    {
        return None;
    }
    let (lower, upper) = if negate {
        ("lessThan", "greaterThan")
    } else {
        ("greaterThanOrEqual", "lessThanOrEqual")
    };
    match (first.attr("operator")?, second.attr("operator")?) {
        (a, b) if (a, b) == (lower, upper) => Some((first, second)),
        (a, b) if (a, b) == (upper, lower) => Some((second, first)),
        _ => None,
    }
}

fn single_custom_filter(filter: &Element) -> Option<&Element> {
    only_child(
        only_child(filter_column(filter)?, "customFilters")?,
        "customFilter",
    )
}

fn filter_column(filter: &Element) -> Option<&Element> {
    filter_column_in(only_child(filter, "autoFilter")?)
}

fn filter_column_in(auto_filter: &Element) -> Option<&Element> {
    let column = only_child(auto_filter, "filterColumn")?;
    if column.attr("colId")?.trim().parse::<u32>().ok()? != 0 {
        return None;
    }
    Some(column)
}

fn date_filter_column(filter: &Element) -> Option<(&Element, bool)> {
    const EXT_URI: &str = "{0605FD5F-26C8-4aeb-8148-2DB25E43C511}";
    const NS: &str = "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main";
    let mut children = filter.elements();
    let auto_filter = children
        .next()
        .filter(|child| child.local() == "autoFilter")?;
    let column = filter_column_in(auto_filter)?;
    let Some(extensions) = children.next() else {
        return Some((column, false));
    };
    if extensions.local() != "extLst" || children.next().is_some() {
        return None;
    }
    let extension = only_child(extensions, "ext")?;
    if !extension.attr("uri")?.eq_ignore_ascii_case(EXT_URI) {
        return None;
    }
    let pivot = only_child(extension, "pivotFilter")?;
    if pivot.namespace_uri() != Some(NS) {
        return None;
    }
    match pivot.attr("useWholeDay")?.trim() {
        "1" | "true" => Some((column, true)),
        "0" | "false" => Some((column, false)),
        _ => None,
    }
}

pub(super) fn caption_pattern(value: &str) -> Option<regex::Regex> {
    let mut pattern = String::from(r"(?is)\A");
    let mut chars = value.nfc().peekable();
    let mut buffer = [0; 4];
    while let Some(ch) = chars.next() {
        let literal = match ch {
            '*' => {
                pattern.push_str(".*");
                continue;
            }
            '?' => {
                pattern.push('.');
                continue;
            }
            '~' if matches!(chars.peek(), Some('*' | '?' | '~')) => chars.next()?,
            _ => ch,
        };
        pattern.push_str(&regex::escape(literal.encode_utf8(&mut buffer)));
    }
    pattern.push_str(r"\z");
    regex::Regex::new(&pattern).ok()
}

fn only_child<'a>(element: &'a Element, name: &str) -> Option<&'a Element> {
    let mut children = element.elements();
    let child = children.next()?;
    (child.local() == name && children.next().is_none()).then_some(child)
}

fn includes_new_page_items(field: &Element) -> bool {
    matches!(
        field.attr("includeNewItemsInFilter").map(str::trim),
        Some("true" | "1")
    ) && !matches!(
        field.attr("hideNewItems").map(str::trim),
        Some("true" | "1")
    )
}

fn page_filters(table: &Element) -> Option<BTreeMap<usize, ItemFilter>> {
    let mut filters = BTreeMap::new();
    for page in table
        .child("pageFields")
        .into_iter()
        .flat_map(Element::elements)
    {
        if page.local() != "pageField"
            || !matches!(page.attr("hier").map(str::trim), None | Some("-1"))
        {
            return None;
        }
        let index = page.attr("fld")?.trim().parse::<usize>().ok()?;
        let field = table
            .child("pivotFields")?
            .elements()
            .filter(|field| field.local() == "pivotField")
            .nth(index)?;
        if field.attr("axis") != Some("axisPage") {
            return None;
        }
        let selected = if matches!(
            field.attr("multipleItemSelectionAllowed").map(str::trim),
            Some("1" | "true")
        ) {
            if page.attr("item").is_some() {
                return None;
            }
            ItemFilter::Multiple(
                item_visibility(field.child("items")?)?,
                includes_new_page_items(field),
            )
        } else if let Some(item) = page.attr("item") {
            let item = field
                .child("items")?
                .elements()
                .nth(item.trim().parse::<usize>().ok()?)?;
            ItemFilter::Single(super::page_data_item_index(item)?)
        } else {
            ItemFilter::All
        };
        if filters.insert(index, selected).is_some() {
            return None;
        }
    }
    Some(filters)
}

fn append_page_items(
    table: &mut Element,
    index: usize,
    additions: &BTreeMap<usize, bool>,
) -> Option<()> {
    let field = table
        .child_mut("pivotFields")?
        .elements_mut()
        .filter(|field| field.local() == "pivotField")
        .nth(index)?;
    if field.attr("axis") != Some("axisPage") {
        return None;
    }
    if field.child("items").is_none() {
        let mut items = field.new_child("items");
        for index in 0..*additions.keys().next()? {
            items.push(items.new_child("item").with("x", &index.to_string()));
        }
        field.children.insert(0, super::super::Node::Element(items));
    }
    let items = field.child_mut("items")?;
    for (&index, &visible) in additions {
        let item = items.new_child("item").with("x", &index.to_string());
        items.push(if visible { item } else { item.with("h", "1") });
    }
    items.set("count", &items.elements().count().to_string());
    Some(())
}

fn page_filter_cell(table: &Element, field_index: usize) -> Option<(u32, u32, u32)> {
    let pages = table.child("pageFields")?;
    let slot = pages.elements().position(|page| {
        page.attr("fld").and_then(|field| field.trim().parse().ok()) == Some(field_index)
    })?;
    let location = table.child("location")?.attr("ref")?;
    let layout = super::PageFilterLayout::from_table(table, location, pages.elements().count())?;
    let slot = u32::try_from(slot).ok()?;
    let (row, caption) = layout.label_position(slot);
    Some((slot, row, caption + 1))
}

fn write_page_filter_selection(
    table: &mut Element,
    definition: &Element,
    source_area: PrintArea,
    field_index: usize,
    selection: &[usize],
    system: DateSystem,
) -> Option<(u32, u32, OutputLabel)> {
    let (slot, row, column) = page_filter_cell(table, field_index)?;
    let label = if let [index] = selection {
        let shared = shared_fields(definition, (source_area.3 - source_area.1 + 1) as usize)?;
        OutputLabel::category(
            &RowKey::from_item(shared.get(field_index)?.get(*index)?)?,
            system,
        )?
    } else {
        OutputLabel {
            input: if selection.is_empty() {
                "'(すべて)"
            } else {
                "'(複数の項目)"
            }
            .into(),
            typed: false,
            date_format: None,
        }
    };
    let field = table
        .child_mut("pivotFields")?
        .elements_mut()
        .filter(|field| field.local() == "pivotField")
        .nth(field_index)?;
    if field.child("items").is_none() && !selection.is_empty() {
        let shared = shared_fields(definition, (source_area.3 - source_area.1 + 1) as usize)?;
        let count = shared.get(field_index)?.len();
        let mut items = field.new_child("items").with("count", &count.to_string());
        for index in 0..count {
            items.push(items.new_child("item").with("x", &index.to_string()));
        }
        field.children.insert(0, super::super::Node::Element(items));
    }
    let multiple = selection.len() > 1;
    if multiple {
        field.set("multipleItemSelectionAllowed", "1");
    } else {
        field.remove_attribute("multipleItemSelectionAllowed");
    }
    let mut positions = BTreeMap::new();
    if let Some(items) = field.child_mut("items") {
        for (ordinal, item) in items.elements_mut().enumerate() {
            if item.local() == "item" && matches!(item.attr("t"), None | Some("data")) {
                let index = super::page_data_item_index(item)?;
                item.remove_attribute("h");
                if positions.insert(index, ordinal).is_some() {
                    return None;
                }
                if multiple && selection.binary_search(&index).is_err() {
                    item.set("h", "1");
                }
            }
        }
    }
    if selection.iter().any(|index| !positions.contains_key(index)) {
        return None;
    }
    let page = table
        .child_mut("pageFields")?
        .elements_mut()
        .nth(slot as usize)?;
    if let [index] = selection {
        page.set("item", &positions.get(index)?.to_string());
    } else {
        page.remove_attribute("item");
    }
    Some((row, column, label))
}

fn pivot_item_subtotal(kind: &str) -> Option<Aggregate> {
    Some(match kind {
        "sum" => Aggregate::Sum,
        "avg" => Aggregate::Average,
        "min" => Aggregate::Min,
        "max" => Aggregate::Max,
        "countA" => Aggregate::Count,
        "count" => Aggregate::CountNumbers,
        "product" => Aggregate::Product,
        _ => dispersion(kind)?,
    })
}

fn item_visibility(items: &Element) -> Option<BTreeMap<usize, bool>> {
    let mut visibility = BTreeMap::new();
    for item in items.elements() {
        if item.local() != "item" {
            return None;
        }
        match item.attr("t") {
            None | Some("data") => {
                let index = item.attr("x")?.trim().parse().ok()?;
                let visible = match item.attr("h").map(str::trim) {
                    None | Some("0" | "false") => true,
                    Some("1" | "true") => false,
                    _ => return None,
                };
                if visibility.insert(index, visible).is_some() {
                    return None;
                }
            }
            Some("default") if item.attr("x").is_none() => {}
            Some(kind)
                if item.attr("x").is_none()
                    && matches!(item.attr("h").map(str::trim), None | Some("0" | "false"))
                    && pivot_item_subtotal(kind).is_some() => {}
            _ => return None,
        }
    }
    Some(visibility)
}

#[test]
fn pivot_item_visibility_keeps_hidden_data_with_explicit_subtotals() {
    let items = super::super::xml::parse(
        br#"<items><item x="0" h="1"/><item t="avg"/><item x="1"/><item t="sum"/></items>"#,
    )
    .unwrap();
    assert_eq!(
        item_visibility(&items),
        Some([(0, false), (1, true)].into())
    );
    for xml in [
        br#"<items><item x="0"/><item t="sum" x="1"/></items>"#.as_slice(),
        br#"<items><item x="0"/><item t="sum" h="1"/></items>"#.as_slice(),
        br#"<items><item x="0"/><item t="unknown"/></items>"#.as_slice(),
    ] {
        let items = super::super::xml::parse(xml).unwrap();
        assert!(item_visibility(&items).is_none());
    }
}

enum ResolvedFilter<'a> {
    All,
    Single(&'a Element),
    Multiple(BTreeMap<FilterKey<'a>, bool>, bool),
}

impl ResolvedFilter<'_> {
    fn includes(&self, item: &Element) -> Option<bool> {
        Some(match self {
            Self::All => true,
            Self::Single(selected) => filter_key(selected)? == filter_key(item)?,
            Self::Multiple(selection, _) => *selection.get(&filter_key(item)?)?,
        })
    }

    fn includes_new(&self) -> bool {
        matches!(self, Self::All | Self::Multiple(_, true))
    }

    fn new_item_visible(&self) -> bool {
        !matches!(self, Self::Multiple(_, false))
    }
}

impl ItemFilter {
    fn resolve<'a>(&self, items: &[&'a Element]) -> Option<ResolvedFilter<'a>> {
        Some(match self {
            Self::All => ResolvedFilter::All,
            Self::Single(index) => ResolvedFilter::Single(*items.get(*index)?),
            Self::Multiple(visibility, include_new) => {
                let mut selection = BTreeMap::new();
                for (&index, &visible) in visibility {
                    let key = filter_key(items.get(index)?)?;
                    if selection.insert(key, visible).is_some() {
                        return None;
                    }
                }
                ResolvedFilter::Multiple(selection, *include_new)
            }
        })
    }
}

fn filter_key(item: &Element) -> Option<FilterKey<'_>> {
    Some(match item.local() {
        "m" => FilterKey::Blank,
        "s" => FilterKey::Text(cache_text(item.attr("v")?)),
        "e" => FilterKey::Error(item.attr("v")?),
        "n" => FilterKey::Number(number_key(cache_number(item)?)),
        "d" => FilterKey::Date(number_key(cache_date_serial(item.attr("v")?)?)),
        "b" => FilterKey::Boolean(cache_boolean(item)?),
        _ => return None,
    })
}

pub(super) fn display_mode(value: &Element) -> Option<DisplayMode> {
    Some(match value.attr("showDataAs").map(str::trim) {
        None | Some("normal") => DisplayMode::Normal,
        Some("percentOfTotal") => DisplayMode::GrandPercent,
        Some("percentOfCol") => DisplayMode::ColumnPercent,
        Some("percentOfRow") => DisplayMode::RowPercent,
        Some("index") => DisplayMode::Index,
        _ => return None,
    })
}

pub(super) fn aggregate_method(value: &Element) -> Option<Aggregate> {
    Some(match value.attr("subtotal").map(str::trim) {
        None | Some("sum") => Aggregate::Sum,
        Some("average") => Aggregate::Average,
        Some("min") => Aggregate::Min,
        Some("max") => Aggregate::Max,
        Some("count") => Aggregate::Count,
        Some("countNums") => Aggregate::CountNumbers,
        Some("product") => Aggregate::Product,
        Some(kind) => dispersion(kind)?,
    })
}

fn value_field(value: &Element) -> Option<ValueField> {
    Some(ValueField {
        index: value.attr("fld")?.trim().parse().ok()?,
        caption: value.attr("name").map(|name| cache_text(name).into_owned()),
        aggregate: aggregate_method(value)?,
        aggregate_after: None,
        display: display_mode(value)?,
        display_after: None,
        number_format_edit: false,
        number_format_id: value.attr("numFmtId").and_then(|id| id.trim().parse().ok()),
    })
}

fn generated_caption_change(
    part: &str,
    definition: &Element,
    fields: &Fields<'_>,
    sheet: &Sheet,
    area: PrintArea,
    method: Aggregate,
) -> Option<(u32, u32, String)> {
    // A table's display name can change without changing its package part.
    let suffix = part.strip_prefix("xl/pivotTables/wxele-pivot")?.strip_suffix(".xml")?;
    suffix.parse::<u32>().ok()?;
    let [field] = fields.values.as_slice() else {
        return None;
    };
    if fields.rows.len() != 1 || fields.vertical.is_some() || fields.first_data_col != 1 {
        return None;
    }
    let headers: Vec<_> = definition
        .child("cacheFields")?
        .elements()
        .filter(|field| field.local() == "cacheField")
        .map(|field| field.attr("name").map(cache_text))
        .collect::<Option<_>>()?;
    let source = headers.get(field.index)?;
    let names = headers.iter().map(|name| ordered_caption(name)).collect();
    let current = super::create::generated_value_caption(source, field.aggregate, &names);
    if field.caption.as_deref()? != current {
        return None;
    }
    let (row, col) = if fields.column_axis.is_some() {
        (area.0, area.1)
    } else {
        (area.0, area.1.checked_add(1)?)
    };
    if col > area.3 || sheet.merged_area_at(row, col).is_some() {
        return None;
    }
    let cell = sheet.cell(row, col)?;
    if cell.input.strip_prefix('\'').unwrap_or(&cell.input) != current
        || !cell.rich_text_runs.is_empty()
        || cell.phonetic_text.is_some()
        || !cell.phonetic_runs.is_empty()
    {
        return None;
    }
    let caption = super::create::generated_value_caption(source, method, &names);
    Some((row, col, caption))
}

fn dispersion(kind: &str) -> Option<Aggregate> {
    let (sample, deviation) = match kind {
        "var" => (true, false),
        "varp" | "varP" => (false, false),
        "stdDev" => (true, true),
        "stdDevp" | "stdDevP" => (false, true),
        _ => return None,
    };
    Some(Aggregate::Dispersion { sample, deviation })
}

fn serial_alignment_key(key: FilterKey<'_>) -> FilterKey<'_> {
    match key {
        FilterKey::Date(bits) => FilterKey::Number(bits),
        _ => key,
    }
}

fn reorder_matching_records(
    source: &Sheet,
    (header, left, last, right): PrintArea,
    definition: &Element,
    records: &mut Element,
    mutable_measures: &BTreeSet<usize>,
) -> Option<Vec<u32>> {
    use std::collections::VecDeque;

    let columns = (right - left + 1) as usize;
    let rows = (last - header) as usize;
    if rows.saturating_mul(columns) > 100_000 {
        return None;
    }
    let shared = shared_fields(definition, columns)?;
    let positions: Vec<_> = records
        .children
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            matches!(node, super::super::Node::Element(element) if element.local() == "r")
                .then_some(index)
        })
        .collect();
    let shrinking = positions.len() > rows;
    if positions.len().saturating_mul(columns) > 100_000 {
        return None;
    }
    let checked_columns: Vec<_> = (0..columns)
        .filter(|index| !mutable_measures.contains(index))
        .collect();
    if checked_columns.is_empty() {
        return None;
    }
    let already_aligned = positions
        .iter()
        .zip(header + 1..=last)
        .all(|(&position, row)| {
            let super::super::Node::Element(record) = &records.children[position] else {
                unreachable!()
            };
            record
                .elements()
                .zip(&shared)
                .enumerate()
                .filter(|(index, _)| !mutable_measures.contains(index))
                .all(|(index, (item, shared))| {
                    resolve_item(item, shared).and_then(|item| {
                        compare_value(
                            item,
                            source.cell(row, left + index as u32),
                            source.date_system,
                        )
                    }) == Some(true)
                })
        });
    let mut by_row = BTreeMap::<Vec<FilterKey<'_>>, VecDeque<usize>>::new();
    let mut exact = BTreeMap::<Vec<FilterKey<'_>>, VecDeque<usize>>::new();
    for &position in &positions {
        let super::super::Node::Element(record) = &records.children[position] else {
            unreachable!()
        };
        if record.elements().count() != columns {
            return None;
        }
        let key = record
            .elements()
            .zip(&shared)
            .map(|(item, shared)| {
                let item = resolve_item(item, shared)?;
                Some(match filter_key(item)? {
                    FilterKey::Date(_) => FilterKey::Date(number_key(
                        iso_cell_in(item.attr("v")?.trim(), source.date_system)?.0,
                    )),
                    key => key,
                })
            })
            .collect::<Vec<_>>();
        let stable = checked_columns
            .iter()
            .map(|&index| key[index].clone().map(serial_alignment_key))
            .collect::<Option<Vec<_>>>()?;
        by_row.entry(stable).or_default().push_back(position);
        if let Some(key) = key.into_iter().collect::<Option<Vec<_>>>() {
            exact.entry(key).or_default().push_back(position);
        }
    }
    let worksheet_key = |row, index| {
        source
            .cell(row, left + index as u32)
            .filter(|cell| !cell.input.is_empty() || !cell.value.is_empty())
            .map_or(Some(FilterKey::Blank), |cell| {
                Some(match cell.value_type {
                    2 => FilterKey::Text(Cow::Borrowed(&cell.value)),
                    4 => FilterKey::Boolean(match cell.value.as_str() {
                        "TRUE" => true,
                        "FALSE" => false,
                        _ => return None,
                    }),
                    16 => FilterKey::Error(&cell.value),
                    _ => {
                        let number = cell.number()?;
                        let bits = number_key(number);
                        if crate::number_format::is_calendar_number(
                            number,
                            &cell.style.number_format,
                        ) && iso_timestamp_from_serial(number, source.date_system).is_some()
                        {
                            FilterKey::Date(bits)
                        } else {
                            FilterKey::Number(bits)
                        }
                    }
                })
            })
    };
    let mut matched = vec![None; rows];
    let mut used = BTreeSet::new();
    {
        // Reserve unchanged records before assigning rows whose measures changed.
        // Inserting a row in an existing group must not steal its neighbour's record.
        for (index, row) in (header + 1..=last).enumerate() {
            let Some(key) = (0..columns)
                .map(|column| worksheet_key(row, column))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            if let Some(position) = exact.get_mut(&key).and_then(VecDeque::pop_front) {
                matched[index] = Some(position);
                used.insert(position);
            }
        }
    }
    // When the grouping columns still align, require a full permutation
    // before moving records. Partial matches may be ordinary cell edits.
    if positions.len() == rows && already_aligned && used.len() != rows {
        return None;
    }
    if shrinking {
        for candidates in by_row.values_mut() {
            candidates.retain(|position| !used.contains(position));
        }
    }
    let mut order = Vec::with_capacity(rows);
    let mut inserted = Vec::new();
    for (index, row) in (header + 1..=last).enumerate() {
        let position = if let Some(position) = matched[index] {
            Some(position)
        } else {
            let key = checked_columns
                .iter()
                .map(|&column| worksheet_key(row, column).map(serial_alignment_key))
                .collect::<Option<Vec<_>>>()?;
            by_row.get_mut(&key).and_then(|positions| {
                // With a shorter source, multiple remaining candidates may
                // include a deleted record. Match edited rows only uniquely.
                if shrinking && positions.len() != 1 {
                    return None;
                }
                while let Some(position) = positions.pop_front() {
                    if !used.contains(&position) {
                        return Some(position);
                    }
                }
                None
            })
        };
        match position {
            Some(position) => {
                used.insert(position);
                order.push(position);
            }
            None => inserted.push(row),
        }
    }
    if shrinking {
        if !inserted.is_empty() {
            return None;
        }
        // Keep the removed records at the tail for old-total validation.
        order.extend(
            positions
                .iter()
                .copied()
                .filter(|position| !used.contains(position)),
        );
    }
    if order.len() != positions.len() || (order == positions && inserted.is_empty()) {
        return None;
    }
    // Move record nodes in place, leaving extension and other children in their slots.
    let mut destinations = vec![0; positions.len()];
    for (destination, position) in order.into_iter().enumerate() {
        let source = positions.binary_search(&position).ok()?;
        destinations[source] = destination;
    }
    for index in 0..positions.len() {
        while destinations[index] != index {
            let destination = destinations[index];
            records
                .children
                .swap(positions[index], positions[destination]);
            destinations.swap(index, destination);
        }
    }
    Some(inserted)
}

#[test]
fn shrinking_cache_moves_an_unmatched_middle_record_to_the_tail() {
    let mut source = Sheet::new("元データ");
    for (row, group, value) in [(2, "同じ分類", "1"), (3, "別の分類", "30")] {
        let cell = source.ensure_cell(row, 1);
        cell.value_type = 2;
        cell.value = group.into();
        let cell = source.ensure_cell(row, 2);
        cell.value_type = 1;
        cell.value = value.into();
    }
    let definition = super::super::xml::parse(
        b"<pivotCacheDefinition><cacheFields><cacheField/><cacheField/></cacheFields></pivotCacheDefinition>",
    ).unwrap();
    let mut records = super::super::xml::parse(
        r#"<pivotCacheRecords><r><s v="同じ分類"/><n v="1"/></r><r><s v="同じ分類"/><n v="2"/></r><r><s v="別の分類"/><n v="3"/></r><extLst/></pivotCacheRecords>"#.as_bytes(),
    ).unwrap();
    let original = records.bytes();
    source.ensure_cell(2, 2).value = "10".into();
    assert!(
        reorder_matching_records(
            &source,
            (1, 1, 3, 2),
            &definition,
            &mut records,
            &BTreeSet::from([1]),
        )
        .is_none()
    );
    assert_eq!(records.bytes(), original);
    source.ensure_cell(2, 2).value = "1".into();
    assert_eq!(
        reorder_matching_records(
            &source,
            (1, 1, 3, 2),
            &definition,
            &mut records,
            &BTreeSet::from([1])
        ),
        Some(vec![]),
    );
    assert_eq!(
        records
            .elements()
            .filter_map(|record| record.child("n")?.attr("v"))
            .collect::<Vec<_>>(),
        ["1", "3", "2"]
    );
    assert_eq!(records.elements().last().unwrap().local(), "extLst");
}

#[test]
fn expanding_cache_keeps_an_exact_date_record_in_a_duplicate_group() {
    let date = "2024-01-01T12:34:56";
    let mut source = Sheet::new("元データ");
    for row in [2, 3] {
        let cell = source.ensure_cell(row, 1);
        cell.value_type = 2;
        cell.value = "同じ分類".into();
    }
    let serial = iso_cell_in(date, DateSystem::Excel1900).unwrap().0;
    for (row, number) in [(2, 7.), (3, serial)] {
        let cell = source.ensure_cell(row, 2);
        cell.value_type = 1;
        cell.value = number.to_string();
    }
    source.ensure_cell(3, 2).style.number_format = "yyyy-mm-dd hh:mm:ss".into();
    let definition = super::super::xml::parse(
        b"<pivotCacheDefinition><cacheFields><cacheField/><cacheField/></cacheFields></pivotCacheDefinition>",
    ).unwrap();
    let xml = format!(
        r#"<pivotCacheRecords><r><s v="同じ分類"/><d v="{date}"/></r></pivotCacheRecords>"#
    );
    let mut records = super::super::xml::parse(xml.as_bytes()).unwrap();
    assert_eq!(
        reorder_matching_records(
            &source,
            (1, 1, 3, 2),
            &definition,
            &mut records,
            &BTreeSet::from([1])
        ),
        Some(vec![2]),
    );
    assert_eq!(
        records.child("r").unwrap().child("d").unwrap().attr("v"),
        Some(date)
    );
}

#[test]
fn reordering_prefers_exact_records_within_duplicate_groups() {
    let mut source = Sheet::new("元データ");
    for (row, group, value) in [(2, "別", "3"), (3, "同じ", "2"), (4, "同じ", "1")] {
        let cell = source.ensure_cell(row, 1);
        cell.value_type = 2;
        cell.value = group.into();
        let cell = source.ensure_cell(row, 2);
        cell.value_type = 1;
        cell.value = value.into();
    }
    let definition = super::super::xml::parse(
        b"<pivotCacheDefinition><cacheFields><cacheField/><cacheField/></cacheFields></pivotCacheDefinition>",
    ).unwrap();
    let mut records = super::super::xml::parse(
        r#"<pivotCacheRecords><r id="one"><s v="同じ"/><n v="1"/></r><r id="two"><s v="同じ"/><n v="2"/></r><r id="three"><s v="別"/><n v="3"/></r></pivotCacheRecords>"#.as_bytes(),
    ).unwrap();
    assert_eq!(
        reorder_matching_records(
            &source,
            (1, 1, 4, 2),
            &definition,
            &mut records,
            &BTreeSet::from([1]),
        ),
        Some(vec![])
    );
    let ids: Vec<_> = records
        .elements()
        .map(|row| row.attr("id").unwrap())
        .collect();
    assert_eq!(ids, ["three", "two", "one"]);
    source.ensure_cell(3, 2).value = "1".into();
    source.ensure_cell(4, 2).value = "2".into();
    assert_eq!(
        reorder_matching_records(
            &source,
            (1, 1, 4, 2),
            &definition,
            &mut records,
            &BTreeSet::from([1]),
        ),
        Some(vec![])
    );
    let ids: Vec<_> = records
        .elements()
        .map(|row| row.attr("id").unwrap())
        .collect();
    assert_eq!(ids, ["three", "one", "two"]);
    source.ensure_cell(3, 2).value = "2".into();
    source.ensure_cell(4, 2).value = "99".into();
    assert_eq!(
        reorder_matching_records(
            &source,
            (1, 1, 4, 2),
            &definition,
            &mut records,
            &BTreeSet::from([1]),
        ),
        None
    );
    let date = "2024-01-01T12:00:00";
    let serial = iso_cell_in(date, source.date_system).unwrap().0.to_string();
    source.ensure_cell(3, 2).value.clone_from(&serial);
    source.ensure_cell(4, 2).value.clone_from(&serial);
    source.ensure_cell(3, 2).style.number_format = "yyyy-mm-dd hh:mm".into();
    let xml = format!(
        r#"<pivotCacheRecords><r><s v="別"/><n v="3"/></r><r><s v="同じ"/><n v="{serial}"/></r><r><s v="同じ"/><d v="{date}"/></r></pivotCacheRecords>"#
    );
    let mut records = super::super::xml::parse(xml.as_bytes()).unwrap();
    assert_eq!(
        reorder_matching_records(
            &source,
            (1, 1, 4, 2),
            &definition,
            &mut records,
            &BTreeSet::from([1]),
        ),
        Some(vec![])
    );
    assert!(records.elements().nth(1).unwrap().child("d").is_some());
}

#[test]
fn cached_row_reordering_preserves_date_and_error_record_types() {
    let date = "2024-01-01T12:34:56";
    let mut source = Sheet::new("元データ");
    let first = source.ensure_cell(2, 1);
    first.value_type = 16;
    first.value = "#N/A".into();
    let definition = super::super::xml::parse(
        b"<pivotCacheDefinition><cacheFields><cacheField/></cacheFields></pivotCacheDefinition>",
    )
    .unwrap();
    let xml = format!(
        r##"<pivotCacheRecords><r><d v="{date}"/></r><r><e v="#N/A"/></r></pivotCacheRecords>"##
    );
    for system in [DateSystem::Excel1900, DateSystem::Excel1904] {
        source.date_system = system;
        let (serial, _) = iso_cell_in(date, system).unwrap();
        let second = source.ensure_cell(3, 1);
        second.value_type = 1;
        second.value = serial.to_string();
        let cached = cache_date_serial(date).unwrap();
        assert!(date_label_matches(cached, serial, system));
        assert!(!date_label_matches(cached, serial + 1., system));
        let mut records = super::super::xml::parse(xml.as_bytes()).unwrap();
        assert!(
            reorder_matching_records(
                &source,
                (1, 1, 3, 1),
                &definition,
                &mut records,
                &BTreeSet::new(),
            )
            .is_some()
        );
        let types: Vec<_> = records
            .elements()
            .map(|row| row.elements().next().unwrap().local())
            .collect();
        assert_eq!(types, ["e", "d"]);
    }
}

fn value_fields_in_header_order<'a>(
    fields: &'a [ValueField],
    headers: impl Iterator<Item = Option<&'a Cell>>,
) -> Option<Vec<&'a ValueField>> {
    let mut by_caption = BTreeMap::new();
    for field in fields {
        if by_caption
            .insert(field.caption.as_deref()?, field)
            .is_some()
        {
            return None;
        }
    }
    let mut seen = BTreeSet::new();
    let columns = headers
        .map(|header| {
            let header = header?;
            let caption = header.value.as_str();
            if header.value_type != 2 || header.input.starts_with('=') || !seen.insert(caption) {
                return None;
            }
            Some((caption, by_caption.remove(caption)))
        })
        .collect::<Option<Vec<_>>>()?;
    if columns.len() != fields.len() {
        return None;
    }
    let mut normalized = BTreeMap::new();
    for (caption, field) in by_caption {
        if normalized.insert(ordered_caption(caption), field).is_some() {
            return None;
        }
    }
    columns
        .into_iter()
        .map(|(caption, exact)| exact.or_else(|| normalized.remove(&ordered_caption(caption))))
        .collect()
}

#[test]
fn pivot_value_columns_use_equivalent_unicode_headers_and_reject_duplicates() {
    let field = |caption: &str, index: usize| ValueField {
        index,
        caption: Some(caption.into()),
        aggregate: Aggregate::Sum,
        aggregate_after: None,
        display: DisplayMode::Normal,
        display_after: None,
        number_format_edit: false,
        number_format_id: None,
    };
    let header = |text: &str| Cell {
        input: text.into(),
        value: text.into(),
        value_type: 2,
        ..Default::default()
    };
    let fields = [field("合計 が", 1), field("TIẾNG VIỆT", 2)];
    let vietnamese = header("Tie\u{302}\u{301}ng Vie\u{323}\u{302}t");
    let japanese = header("合計 か\u{3099}");
    let ordered =
        value_fields_in_header_order(&fields, [Some(&vietnamese), Some(&japanese)].into_iter())
            .unwrap();
    assert_eq!(
        ordered.iter().map(|field| field.index).collect::<Vec<_>>(),
        [2, 1]
    );
    let duplicate = [field("合計 か\u{3099}", 1), field("合計 が", 2)];
    let composed = header("合計 が");
    let ordered =
        value_fields_in_header_order(&duplicate, [Some(&composed), Some(&japanese)].into_iter())
            .unwrap();
    assert_eq!(
        ordered.iter().map(|field| field.index).collect::<Vec<_>>(),
        [2, 1]
    );
    assert!(
        value_fields_in_header_order(&duplicate, [Some(&japanese), Some(&japanese)].into_iter())
            .is_none()
    );
    let case_variants = [field("Tiếng Việt", 1), field("TIẾNG VIỆT", 2)];
    let uppercase = header("TIẾNG VIỆT");
    let ordered = value_fields_in_header_order(
        &case_variants,
        [Some(&vietnamese), Some(&uppercase)].into_iter(),
    )
    .unwrap();
    assert_eq!(
        ordered.iter().map(|field| field.index).collect::<Vec<_>>(),
        [1, 2]
    );
    let lowercase = header("tiếng việt");
    assert!(
        value_fields_in_header_order(
            &case_variants,
            [Some(&lowercase), Some(&vietnamese)].into_iter()
        )
        .is_none()
    );
}

type PivotPageEdit<'a> = (usize, &'a [usize], bool);

#[allow(clippy::too_many_arguments)]
fn update_records(
    source: &Sheet,
    destination: &Sheet,
    (header, first_col, last_row, last_col): PrintArea,
    (first_output, label_col, last_output, value_col): PrintArea,
    (fields, page_edit): (&Fields<'_>, Option<PivotPageEdit<'_>>),
    (definition, cache_update_indices, page_indices): (
        &Element,
        &BTreeSet<usize>,
        &BTreeSet<usize>,
    ),
    records: &mut Element,
    alignment: Option<&[u32]>,
) -> Option<RecordUpdate> {
    let columns = (last_col - first_col + 1) as usize;
    let expected_width = fields.column_axis.as_ref().map_or_else(
        || {
            fields.vertical.as_ref().map_or(
                fields.first_data_col + fields.values.len() as u32 - 1,
                |v| v.first_data_col,
            )
        },
        |_| value_col - label_col,
    );
    if expected_width == 0
        || value_col - label_col != expected_width
        || fields.rows.iter().any(|&index| index >= columns)
        || cache_update_indices.iter().any(|&index| index >= columns)
        || u64::from(last_row - header) * columns as u64 > 100_000
        || u64::from(last_output - first_output) * u64::from(expected_width) > 100_000
    {
        return None;
    }
    let shared = shared_fields(definition, columns)?;
    let mut matrix = if let Some(axis) = &fields.column_axis {
        let (items, labels) = fields.row_items?;
        let first_row = first_output.checked_add(axis.first_data_row)?;
        if first_row > last_output || expected_width < fields.first_data_col {
            return None;
        }
        let (row_metrics, column_metrics) = if axis.measures_on_rows {
            (fields.values.len(), 1)
        } else {
            (1, fields.values.len())
        };
        Some(Matrix {
            measures_on_rows: axis.measures_on_rows,
            rows: matrix_measure_axis(
                items,
                labels,
                &shared[fields.rows[0]],
                (last_output - first_row + 1) as usize,
                row_metrics,
                axis.measures_on_rows && axis.measures_outer,
            )?,
            columns: matrix_measure_axis(
                axis.items,
                axis.labels,
                shared.get(axis.index)?,
                (expected_width - fields.first_data_col + 1) as usize,
                column_metrics,
                !axis.measures_on_rows && axis.measures_outer,
            )?,
            cells: BTreeMap::new(),
            totals: BTreeMap::new(),
            intersection_changes: BTreeMap::new(),
        })
    } else {
        None
    };
    let filters = fields
        .filters
        .iter()
        .map(|(&index, filter)| {
            let items = shared.get(index)?;
            let keys = items
                .iter()
                .filter_map(|item| filter_key(item))
                .collect::<BTreeSet<_>>();
            Some((index, (filter.resolve(items)?, keys)))
        })
        .collect::<Option<BTreeMap<_, _>>>()?;
    let next_page_filter = if let Some((field, selection, include_new)) = page_edit {
        let shared = shared.get(field)?;
        let filter = match selection {
            [] => ItemFilter::All,
            [index] => ItemFilter::Single(*index),
            _ => ItemFilter::Multiple(
                (0..shared.len())
                    .map(|index| (index, selection.binary_search(&index).is_ok()))
                    .collect(),
                include_new,
            ),
        };
        if selection.iter().any(|&index| index >= shared.len()) {
            return None;
        }
        Some((field, filter.resolve(shared)?))
    } else {
        None
    };
    let shared_limit = if definition
        .attr("createdVersion")
        .and_then(|version| version.parse::<u8>().ok())
        .unwrap_or(0)
        < 3
    {
        32_500
    } else {
        1_048_576
    };
    let value_fields = if fields.values.len() == 1 || fields.vertical.is_some() || matrix.is_some()
    {
        fields.values.iter().collect()
    } else {
        value_fields_in_header_order(
            &fields.values,
            (label_col + fields.first_data_col..=value_col)
                .map(|column| destination.cell(first_output, column)),
        )?
    };
    let mut update = RecordUpdate {
        output: Vec::new(),
        errors: Vec::new(),
        display_cells: Vec::new(),
        relocated_format_cells: Vec::new(),
        new_formats: Vec::new(),
        changed: false,
        rank_boundaries: Vec::new(),
        stats: cache_update_indices
            .iter()
            .map(|&index| (index, FieldStats::new(&shared[index], source.date_system)))
            .collect(),
        page_items: BTreeMap::new(),
        new_labels: Vec::new(),
        new_columns: Vec::new(),
        column_expansion_metrics: Vec::new(),
        outer_column_items: Vec::new(),
        outer_row_items: Vec::new(),
        total_columns: 0,
        labels: Vec::new(),
        total_rows: 0,
        expansion_metrics: Vec::new(),
        kept_rows: None,
        kept_columns: None,
        column_headings: BTreeMap::new(),
        row_headings: BTreeMap::new(),
    };
    let mut groups = BTreeMap::<Vec<RowKey>, Vec<Accumulator>>::new();
    let new_summaries = || {
        value_fields
            .iter()
            .map(|field| Accumulator::new(field.aggregates()))
            .collect::<Vec<_>>()
    };
    let mut totals = new_summaries();
    let mut hierarchy = if fields.hierarchy_labels.is_empty() {
        None
    } else {
        Some(Hierarchy::from_fields(
            fields,
            &shared,
            &value_fields,
            (last_output - first_output) as usize,
        )?)
    };
    let counts_values = |method| matches!(method, Aggregate::Count | Aggregate::CountNumbers);
    let count_subtotals_only = hierarchy.as_ref().is_none_or(|hierarchy| {
        !hierarchy.rows.iter().any(
            |row| matches!(row, HierarchyRow::Subtotal(_, Some(method)) if !counts_values(*method)),
        )
    });
    let mut values = vec![None; columns];
    let original_count = records
        .elements()
        .filter(|record| record.local() == "r")
        .count();
    let row_count = (last_row - header) as usize;
    if original_count.saturating_mul(columns) > 100_000
        || records
            .attr("count")
            .is_some_and(|count| count.trim().parse().ok() != Some(original_count))
    {
        return None;
    }
    let added_rows = if original_count < row_count {
        let added_rows = alignment.map_or_else(
            || (header + 1 + original_count as u32..=last_row).collect::<Vec<_>>(),
            |rows| rows.to_vec(),
        );
        if added_rows.len() != row_count - original_count {
            return None;
        }
        let tail = records
            .children
            .iter()
            .position(|node| {
                matches!(node,
                    super::super::Node::Element(element) if element.local() == "extLst"
                )
            })
            .unwrap_or(records.children.len());
        let positions: Vec<_> = records
            .children
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                matches!(node, super::super::Node::Element(element) if element.local() == "r")
                    .then_some(index)
            })
            .collect();
        let mut insertions = Vec::with_capacity(added_rows.len());
        for (added, &row) in added_rows.iter().enumerate() {
            let old_index = usize::try_from(row.checked_sub(header + 1)?)
                .ok()?
                .checked_sub(added)?;
            if old_index > original_count {
                return None;
            }
            let insert_at = positions.get(old_index).copied().unwrap_or(tail);
            let mut record = records.new_child("r");
            for column in first_col..=last_col {
                record.push(source_cache_item(
                    &record,
                    source.cell(row, column),
                    source.date_system,
                )?);
            }
            insertions.push((insert_at, super::super::Node::Element(record)));
        }
        let original = std::mem::take(&mut records.children);
        records.children.reserve(original.len() + insertions.len());
        let mut original = original.into_iter().enumerate().peekable();
        for (position, record) in insertions {
            while original.peek().is_some_and(|(index, _)| *index < position) {
                records.children.push(original.next()?.1);
            }
            records.children.push(record);
        }
        records.children.extend(original.map(|(_, node)| node));
        records.set("count", &row_count.to_string());
        update.changed = true;
        added_rows
    } else {
        Vec::new()
    };
    let shrinking = row_count < original_count;
    let mut retained_keys = BTreeSet::new();
    let mut removed_keys = BTreeSet::new();
    let mut existing_groups = BTreeSet::new();
    let mut included_buckets = [BTreeSet::new(), BTreeSet::new()];
    let mut filter_membership_changed = false;
    let mut row = header + 1;
    for record in records.elements_mut().filter(|e| e.local() == "r") {
        if record.elements().count() != columns {
            return None;
        }
        let removed = row > last_row;
        let mut key = vec![None; fields.rows.len()];
        let mut column_key = None;
        let mut included = [true; 2];
        let appended = added_rows.binary_search(&row).is_ok();
        let mut unsupported_measure_errors = [false; 2];
        for (index, item) in record.elements_mut().enumerate() {
            let current = (!removed)
                .then(|| source.cell(row, first_col + index as u32))
                .flatten();
            if let Some((selected, items)) = filters.get(&index) {
                let next = next_page_filter
                    .as_ref()
                    .filter(|(field, _)| *field == index)
                    .map_or(selected, |(_, next)| next);
                let cached = resolve_item(item, &shared[index])?;
                let cached_is_new = appended
                    && page_indices.contains(&index)
                    && !items.contains(&filter_key(cached)?);
                if cached_is_new && !cache_update_indices.contains(&index) {
                    return None;
                }
                let before = if cached_is_new {
                    selected.includes_new()
                } else {
                    selected.includes(cached)?
                };
                let after = if !removed && !compare_value(cached, current, source.date_system)? {
                    if !cache_update_indices.contains(&index) {
                        return None;
                    }
                    let replacement = source_cache_item(item, current, source.date_system)?;
                    if items.contains(&filter_key(&replacement)?) {
                        next.includes(&replacement)?
                    } else {
                        next.includes_new()
                    }
                } else if cached_is_new {
                    next.includes_new()
                } else {
                    next.includes(cached)?
                };
                included[0] &= before;
                included[1] &= after;
            }
            let row_position = fields.rows.iter().position(|&row| row == index);
            let is_column = fields
                .column_axis
                .as_ref()
                .is_some_and(|axis| axis.index == index);
            if row_position.is_none()
                && !is_column
                && let Some(stats) = update.stats.get_mut(&index)
            {
                let cached = resolve_item(item, &shared[index])?;
                let old = if cached.local() == "e" {
                    RowKey::Error(cached.attr("v")?.into())
                } else {
                    RowKey::from_item(cached)?
                };
                let is_measure = value_fields.iter().any(|field| field.index == index);
                let matches_cache = !removed && compare_value(cached, current, source.date_system)?;
                let (new, timestamp) = if matches_cache {
                    let timestamp = if matches!(old, RowKey::Date(_)) {
                        Some(cached.attr("v")?.to_owned())
                    } else {
                        None
                    };
                    (old.clone(), timestamp)
                } else {
                    match current {
                        Some(cell) if !cell.input.is_empty() || !cell.value.is_empty() => {
                            RowKey::from_source_with_date_hint(
                                cell,
                                source.date_system,
                                matches!(old, RowKey::Date(_)),
                            )?
                        }
                        _ => (RowKey::Blank, None),
                    }
                };
                if is_measure
                    && (matches!(old, RowKey::Error(_)) || matches!(new, RowKey::Error(_)))
                    && (!count_subtotals_only
                        || !value_fields
                            .iter()
                            .filter(|field| field.index == index)
                            .all(|field| field.aggregates().into_iter().all(counts_values)))
                {
                    unsupported_measure_errors[0] |= !appended && matches!(old, RowKey::Error(_));
                    unsupported_measure_errors[1] |= !removed && matches!(new, RowKey::Error(_));
                }
                if is_measure {
                    values[index] = Some([
                        if appended {
                            SampleValue::Blank
                        } else if matches!(old, RowKey::Date(_)) {
                            SampleValue::Number(
                                iso_cell_in(cached.attr("v")?.trim(), source.date_system)?.0,
                            )
                        } else {
                            old.sample()?
                        },
                        if matches!(new, RowKey::Date(_)) {
                            SampleValue::Number(current.and_then(Cell::number)?)
                        } else {
                            new.sample()?
                        },
                    ]);
                }
                if !removed {
                    stats.observe(&new, timestamp.as_deref())?;
                }
                if !removed && (appended || !matches_cache) && page_indices.contains(&index) {
                    let shared_index = stats.shared_index(
                        new.clone(),
                        timestamp.clone(),
                        shared[index].len(),
                        shared_limit,
                    )?;
                    if shared_index >= shared[index].len()
                        && let Some((selected, _)) = filters.get(&index)
                        && !fields.rows.contains(&index)
                        && !is_column
                    {
                        let next = next_page_filter
                            .as_ref()
                            .filter(|(field, _)| *field == index)
                            .map_or(selected, |(_, next)| next);
                        update
                            .page_items
                            .entry(index)
                            .or_default()
                            .insert(shared_index, next.new_item_visible());
                    }
                }
                if appended && !matches!(new, RowKey::Number(_)) {
                    if !stats.transition_supported {
                        return None;
                    }
                    stats.type_changed = true;
                    stats.date_changed |= matches!(new, RowKey::Date(_));
                }
                if !removed && (old != new || !matches_cache && timestamp.is_some()) {
                    stats.write(
                        item,
                        &old,
                        (new, timestamp),
                        shared[index].len(),
                        shared_limit,
                    )?;
                    update.changed = true;
                }
            } else {
                let item = resolve_item(item, &shared[index])?;
                if !removed && !compare_value(item, current, source.date_system)? {
                    return None;
                }
                if value_fields.iter().any(|field| field.index == index) {
                    let value = if item.local() == "d" {
                        SampleValue::Number(
                            iso_cell_in(item.attr("v")?.trim(), source.date_system)?.0,
                        )
                    } else {
                        RowKey::from_item(item)?.sample()?
                    };
                    values[index] = Some([
                        if appended { SampleValue::Blank } else { value },
                        if removed { SampleValue::Blank } else { value },
                    ]);
                }
                if let Some(position) = row_position {
                    key[position] = RowKey::from_item(item);
                }
                if is_column {
                    column_key = RowKey::from_item(item);
                }
            }
        }
        let key = key.into_iter().collect::<Option<Vec<_>>>()?;
        row += 1;
        if !included.into_iter().any(|included| included) {
            continue;
        }
        for (&index, filter) in &fields.label_filters {
            let filter_key =
                if let Some(position) = fields.rows.iter().position(|&row| row == index) {
                    key.get(position)?
                } else {
                    column_key.as_ref()?
                };
            let [before, after] = filter.refresh_membership(filter_key)?;
            included[0] &= before;
            included[1] &= after;
            if included == [false; 2] {
                break;
            }
        }
        if !included.into_iter().any(|included| included) {
            continue;
        }
        if !filters.is_empty() || !fields.label_filters.is_empty() || matrix.is_some() {
            let bucket = (key.clone(), column_key.clone());
            if included[0] && !appended {
                included_buckets[0].insert(bucket.clone());
            }
            if included[1] && !removed {
                included_buckets[1].insert(bucket);
            }
            filter_membership_changed |= included[0] != included[1];
        }
        if included[0] != included[1] {
            for pair in values.iter_mut().flatten() {
                for side in 0..2 {
                    if !included[side] {
                        pair[side] = SampleValue::Blank;
                    }
                }
            }
        }
        if unsupported_measure_errors
            .into_iter()
            .zip(included)
            .any(|(error, included)| error && included)
        {
            return None;
        }
        if shrinking {
            let bucket = (key.clone(), column_key.clone());
            if removed {
                removed_keys.insert(bucket);
            } else {
                retained_keys.insert(bucket);
            }
        }
        if let Some(hierarchy) = &mut hierarchy {
            hierarchy.observe(&key, &value_fields, &values)?;
        }
        if let Some(matrix) = &mut matrix {
            matrix.observe(&key[0], column_key?, &value_fields, &values)?;
        }
        if !added_rows.is_empty() && !appended {
            existing_groups.insert(key.clone());
        }
        let group = groups.entry(key).or_insert_with(new_summaries);
        for ((field, group), total) in value_fields.iter().zip(group).zip(&mut totals) {
            let pair = values[field.index]?;
            group.push(pair);
            if fields.value_filters.is_empty() {
                total.push(pair);
            }
        }
    }
    let [previous_buckets, next_buckets] = included_buckets;
    let supports_empty_matrix = matrix.as_ref().is_some_and(|matrix| {
        fields.values.len() == 1
            && fields.first_data_col == 1
            && matrix.rows.last() == Some(&(None, 0))
            && matrix.columns.last() == Some(&(None, 0))
            && !matrix.measures_on_rows
            && fields
                .column_axis
                .as_ref()
                .is_some_and(|axis| axis.first_data_row == 2)
    });
    let simple_row_output = fields.rows.len() == 1
        && fields.vertical.is_none()
        && hierarchy.is_none()
        && fields.first_data_col == 1;
    let has_grand_total = fields.row_items.is_some_and(|(rows, _)| {
        rows.elements()
            .last()
            .is_some_and(|item| item.attr("t") == Some("grand"))
    });
    let simple_value_filter =
        simple_row_output && matrix.is_none() && fields.value_filters.len() == 1;
    let supports_empty_value_output = simple_value_filter && has_grand_total;
    let supports_empty_output = simple_row_output
        && has_grand_total
        && (matrix.is_none() || supports_empty_matrix)
        && fields.value_filters.is_empty();
    let mut filter_contracts = false;
    let mut expanding = !added_rows.is_empty();
    let mut replacement_keys = BTreeSet::new();
    let axes = |buckets: &BTreeSet<(Vec<RowKey>, Option<RowKey>)>| {
        let rows = buckets
            .iter()
            .map(|(row, _)| row.clone())
            .collect::<BTreeSet<_>>();
        let columns = buckets
            .iter()
            .filter_map(|(_, column)| column.clone())
            .collect::<BTreeSet<_>>();
        (rows, columns)
    };
    let stable_matrix_axes = matrix.is_some()
        && fields.value_filters.is_empty()
        && axes(&previous_buckets) == axes(&next_buckets);
    let append_without_filter_changes =
        !added_rows.is_empty() && !filter_membership_changed && fields.value_filters.is_empty();
    let mut track_intersections = stable_matrix_axes || append_without_filter_changes;
    if !stable_matrix_axes && filter_membership_changed && previous_buckets != next_buckets {
        if matrix.is_some() {
            if !fields.value_filters.is_empty() {
                return None;
            }
            let ((old_rows, old_cols), (new_rows, new_cols)) =
                (axes(&previous_buckets), axes(&next_buckets));
            if new_rows.is_subset(&old_rows) && new_cols.is_subset(&old_cols) {
                filter_contracts = true;
            } else if (!old_rows.is_empty() || supports_empty_matrix)
                && old_rows.is_subset(&new_rows)
                && old_cols.is_subset(&new_cols)
            {
                existing_groups = old_rows;
                expanding = true;
            } else {
                return None;
            }
            track_intersections = true;
        } else if next_buckets.is_subset(&previous_buckets) {
            filter_contracts = true;
        } else if previous_buckets.is_subset(&next_buckets) {
            existing_groups = previous_buckets
                .iter()
                .map(|(row, _)| row.clone())
                .collect();
            if (existing_groups.is_empty() && !supports_empty_output)
                || hierarchy.is_some()
                || !fields.value_filters.is_empty()
                || next_buckets
                    .difference(&previous_buckets)
                    .any(|(row, _)| existing_groups.contains(row))
            {
                return None;
            }
            expanding = true;
        } else {
            if fields.rows.len() != 1
                || fields.vertical.is_some()
                || hierarchy.is_some()
                || fields.first_data_col != 1
                || !fields.value_filters.is_empty()
            {
                return None;
            }
            replacement_keys.extend(
                next_buckets
                    .difference(&previous_buckets)
                    .map(|(key, _)| key.clone()),
            );
            filter_contracts = true;
        }
    }
    if track_intersections && let Some(matrix) = &mut matrix {
        for (row, column) in previous_buckets.symmetric_difference(&next_buckets) {
            let [category] = row.as_slice() else {
                return None;
            };
            let column = column.as_ref()?;
            matrix
                .intersection_changes
                .entry(category.clone())
                .or_default()
                .insert(
                    column.clone(),
                    next_buckets.contains(&(row.clone(), Some(column.clone()))),
                );
        }
    }
    if filter_contracts {
        retained_keys = next_buckets;
    }
    let mut lost_categories = filter_contracts
        || shrinking && !stable_matrix_axes && !removed_keys.is_subset(&retained_keys);
    if lost_categories
        && (hierarchy.is_some()
            || fields.rows.len() != 1
            || !fields.value_filters.is_empty()
            || (retained_keys.is_empty() && !supports_empty_output))
    {
        return None;
    }
    if shrinking {
        let mut seen = 0;
        records.children.retain(|node| {
            if matches!(node, super::super::Node::Element(element) if element.local() == "r") {
                seen += 1;
                seen <= row_count
            } else {
                true
            }
        });
        records.set("count", &row_count.to_string());
        update.changed = true;
    }
    let mut value_selection = None;
    for filter in &fields.value_filters {
        // Output headings may order the measures differently from dataFields.
        let measure = &fields.values[filter.measure];
        let index = value_fields
            .iter()
            .position(|field| std::ptr::eq(*field, measure))?;
        let boundary = if filter.field == fields.rows[0] {
            let ([old, new], boundary) = filter.memberships(&groups, index)?;
            if old == new {
                groups.retain(|key, _| new.contains(key));
                if let Some(matrix) = &mut matrix {
                    matrix.retain_rows(&groups, &value_fields);
                }
            } else {
                if !simple_value_filter
                    || shrinking
                    || expanding
                    || filter_membership_changed
                    || ((old.is_empty() || new.is_empty()) && !supports_empty_value_output)
                {
                    return None;
                }
                replacement_keys.extend(new.difference(&old).cloned());
                retained_keys = new.iter().cloned().map(|key| (key, None)).collect();
                groups.retain(|key, _| old.contains(key) || new.contains(key));
                value_selection = Some([old, new]);
                lost_categories = true;
            }
            boundary
        } else {
            let matrix = matrix.as_mut()?;
            let (selected, boundary) = filter.selection(&matrix.totals, index)?;
            groups = matrix.retain_columns(&selected, &value_fields);
            boundary
        };
        if let Some(boundary) = boundary {
            update.rank_boundaries.push((filter.field, boundary));
        }
    }
    if !fields.value_filters.is_empty() {
        for (key, summaries) in &groups {
            if let Some([old, new]) = &value_selection {
                let included = [old.contains(key), new.contains(key)];
                for (total, summary) in totals.iter_mut().zip(summaries) {
                    total.merge_selected(summary, included);
                }
            } else {
                merge_summaries(&mut totals, summaries);
            }
        }
    }
    if groups.is_empty() && !supports_empty_output && !supports_empty_value_output {
        return None;
    }
    let display = OutputValues {
        fields: &value_fields,
        totals: &totals,
    };
    if lost_categories {
        let first = fields
            .column_axis
            .as_ref()
            .map_or(first_output + 1, |axis| first_output + axis.first_data_row);
        let area = (first_output, label_col, last_output, value_col);
        if destination
            .merges
            .iter()
            .filter_map(|merge| crate::model::range(merge))
            .any(|merge| overlaps(merge, (first, label_col, last_output, value_col)))
        {
            return None;
        }
        if let Some(matrix) = &matrix {
            matrix.contract_output(
                destination,
                first_output,
                (first, label_col, last_output, value_col),
                (
                    label_col + fields.first_data_col,
                    fields.column_axis.as_ref()?.measures_outer,
                ),
                &groups,
                &retained_keys,
                &display,
                &mut update,
            )?;
            return Some(update);
        }
        if let Some(layout) = &fields.vertical {
            layout.contract_output(
                destination,
                area,
                &shared[fields.rows[0]],
                &groups,
                &retained_keys,
                &display,
                &mut update,
            )?;
            return Some(update);
        }
        let (row_items, field_items) = fields.row_items?;
        let field_items: Vec<_> = field_items.elements().collect();
        let has_total = row_items
            .elements()
            .last()
            .is_some_and(|item| item.attr("t") == Some("grand"));
        if row_items.elements().count() != (last_output - first_output) as usize
            || groups.len() - replacement_keys.len() + usize::from(has_total)
                != (last_output - first_output) as usize
        {
            return None;
        }
        let mut kept_rows = Vec::new();
        let mut seen = BTreeSet::new();
        for (row, item) in (first_output + 1..=last_output).zip(row_items.elements()) {
            let total = has_total && row == last_output;
            let (summaries, keep) = if total {
                let label = destination.cell(row, label_col)?;
                if label.input.starts_with('=') || label.value_type != 2 {
                    return None;
                }
                (&totals, true)
            } else {
                if item.local() != "i" || !matches!(item.attr("t"), None | Some("data")) {
                    return None;
                }
                let expected = row_item_key(item, &field_items, &shared[fields.rows[0]])?;
                let key = vec![row_key_for_label(
                    destination.cell(row, label_col),
                    Some(expected),
                    destination.date_system,
                )?];
                if value_selection.as_ref().is_some_and(|[old, _]| !old.contains(&key))
                    || !seen.insert(key.clone())
                {
                    return None;
                }
                (groups.get(&key)?, retained_keys.contains(&(key, None)))
            };
            let target = first_output
                + 1
                + kept_rows.len() as u32
                + if total {
                    replacement_keys.len() as u32
                } else {
                    0
                };
            for (metric, (column, summary)) in
                (label_col + 1..=value_col).zip(summaries).enumerate()
            {
                let [old, new] = display.result(metric, summary)?;
                update.check_output(
                    destination,
                    row,
                    column,
                    [old, old],
                    display.fields[metric],
                )?;
                if keep {
                    update.write_new_output(target, column, new)?;
                    if display.fields[metric].is_edited() {
                        update
                            .relocated_format_cells
                            .push(((target, column), (row, column)));
                    }
                }
            }
            if keep {
                kept_rows.push(row);
            }
        }
        if !replacement_keys.is_empty() {
            let first_new = first_output + 1 + kept_rows.len() as u32 - u32::from(has_total);
            let last = first_new
                .checked_add(replacement_keys.len() as u32 - 1 + u32::from(has_total))
                .filter(|&row| row <= 1_048_576)?;
            let extension = (last_output + 1, label_col, last, value_col);
            if last > last_output
                && (destination
                    .merges
                    .iter()
                    .filter_map(|merge| crate::model::range(merge))
                    .any(|merge| overlaps(merge, extension))
                    || (extension.0..=extension.2).any(|row| {
                        (label_col..=value_col).any(|column| {
                            destination.cell(row, column).is_some_and(|cell| {
                                !cell.input.is_empty() || !cell.value.is_empty()
                            })
                        })
                    }))
            {
                return None;
            }
            for (row, key) in (first_new..).zip(replacement_keys) {
                let [label] = key.as_slice() else { return None };
                update.new_labels.push(label.clone());
                update.labels.push((
                    row,
                    label_col,
                    OutputLabel::category(label, destination.date_system)?,
                ));
                for (metric, (column, summary)) in (label_col + 1..=value_col)
                    .zip(groups.get(&key)?)
                    .enumerate()
                {
                    update.write_new_output(row, column, display.result(metric, summary)?[1])?;
                    if display.fields[metric].is_edited() {
                        update
                            .relocated_format_cells
                            .push(((row, column), (last_output - u32::from(has_total), column)));
                    }
                }
            }
            update.total_rows = u32::from(has_total);
        }
        update.kept_rows = Some(kept_rows);
        update.display_cells.clear();
        return Some(update);
    }
    if let Some(mut matrix) = matrix {
        let axis = fields.column_axis.as_ref()?;
        if expanding
            && fields.value_filters.is_empty()
            && axis.first_data_row >= 2
            && (!existing_groups.is_empty() || supports_empty_matrix)
        {
            let original: BTreeSet<_> = matrix
                .columns
                .iter()
                .filter_map(|(key, _)| key.as_ref())
                .collect();
            let additions = matrix
                .totals
                .keys()
                .filter(|key| !original.contains(*key))
                .cloned()
                .collect::<Vec<_>>();
            if (!original.is_empty() || supports_empty_matrix) && !additions.is_empty() {
                let also_add_rows = groups.len() > existing_groups.len();
                update.new_columns = additions;
                if !matrix.measures_on_rows && axis.measures_outer {
                    matrix.expand_outer_axis(
                        destination,
                        (first_output, label_col, last_output, value_col),
                        (
                            first_output + axis.first_data_row,
                            label_col + fields.first_data_col,
                        ),
                        &groups,
                        &existing_groups,
                        &display,
                        &mut update,
                    )?;
                    if !also_add_rows {
                        return Some(update);
                    }
                } else {
                    matrix.expand_columns(
                        destination,
                        (first_output, label_col, last_output, value_col),
                        (
                            first_output + axis.first_data_row,
                            label_col + fields.first_data_col,
                        ),
                        &groups,
                        existing_groups.len(),
                        &display,
                        &mut update,
                    )?;
                    if !also_add_rows {
                        return Some(update);
                    }
                    let metrics: &[usize] = if update.column_expansion_metrics.is_empty() {
                        &[0]
                    } else {
                        &update.column_expansion_metrics
                    };
                    let last_detail = matrix
                        .columns
                        .len()
                        .checked_sub(update.total_columns as usize)?;
                    let columns = update.new_columns.iter().flat_map(|key| {
                        metrics
                            .iter()
                            .map(move |&metric| (Some(key.clone()), metric))
                    });
                    matrix.columns.splice(last_detail..last_detail, columns);
                }
            }
        }
        if expanding
            && groups.len() > existing_groups.len()
            && (!existing_groups.is_empty() || supports_empty_matrix)
            && fields.value_filters.is_empty()
        {
            if matrix.measures_on_rows && axis.measures_outer {
                matrix.expand_outer_axis(
                    destination,
                    (
                        first_output,
                        label_col,
                        last_output,
                        label_col + fields.first_data_col - 1 + matrix.columns.len() as u32,
                    ),
                    (
                        first_output + axis.first_data_row,
                        label_col + fields.first_data_col,
                    ),
                    &groups,
                    &existing_groups,
                    &display,
                    &mut update,
                )?;
                return Some(update);
            }
            matrix.expand_output(
                destination,
                (
                    first_output + axis.first_data_row,
                    label_col,
                    last_output,
                    label_col + fields.first_data_col - 1 + matrix.columns.len() as u32,
                ),
                label_col + fields.first_data_col,
                &groups,
                &existing_groups,
                &display,
                &mut update,
            )?;
            return Some(update);
        }
        matrix.update_output(
            destination,
            (
                first_output + fields.column_axis.as_ref()?.first_data_row,
                label_col + fields.first_data_col,
            ),
            &groups,
            &display,
            groups.len(),
            &mut update,
        )?;
        return Some(update);
    }
    if let Some(layout) = &fields.vertical {
        if expanding
            && groups.len() > existing_groups.len()
            && !existing_groups.is_empty()
            && fields.value_filters.is_empty()
        {
            layout.expand_output(
                destination,
                (first_output, label_col, last_output, value_col),
                &shared[fields.rows[0]],
                &groups,
                &existing_groups,
                &display,
                &mut update,
            )?;
            return Some(update);
        }
        layout.update_output(
            destination,
            (first_output, label_col, last_output, value_col),
            &shared[fields.rows[0]],
            &groups,
            &display,
            groups.len(),
            &mut update,
        )?;
        return Some(update);
    }
    if let Some(hierarchy) = hierarchy {
        hierarchy.update_output(
            destination,
            (
                first_output,
                label_col + fields.first_data_col,
                last_output,
                value_col,
            ),
            &groups,
            &display,
            &mut update,
        )?;
        return Some(update);
    }
    let group_count = u32::try_from(groups.len()).ok()?;
    if expanding
        && group_count > existing_groups.len() as u32
        && fields.rows.len() == 1
        && fields
            .filters
            .keys()
            .all(|field| !fields.rows.contains(field))
        && fields.value_filters.is_empty()
        && let Some((row_items, field_items)) = fields.row_items
        && row_items.elements().count() == (last_output - first_output) as usize
    {
        let has_total = row_items
            .elements()
            .last()
            .is_some_and(|item| item.attr("t") == Some("grand"));
        let last_detail = last_output - u32::from(has_total);
        if existing_groups.len() != (last_detail - first_output) as usize
            || row_items
                .elements()
                .take(existing_groups.len())
                .any(|item| item.local() != "i" || !matches!(item.attr("t"), None | Some("data")))
        {
            return None;
        }
        let mut seen = BTreeSet::new();
        let field_items: Vec<_> = field_items.elements().collect();
        for (row, item) in (first_output + 1..=last_detail).zip(row_items.elements()) {
            let expected = row_item_key(item, &field_items, &shared[fields.rows[0]])?;
            let key = row_key_for_label(
                destination.cell(row, label_col),
                Some(expected),
                destination.date_system,
            )?;
            if !existing_groups.contains(std::slice::from_ref(&key)) || !seen.insert(key.clone()) {
                return None;
            }
            let summaries = groups.get(std::slice::from_ref(&key))?;
            for (metric, (column, summary)) in
                (label_col + 1..=value_col).zip(summaries).enumerate()
            {
                update.check_output(
                    destination,
                    row,
                    column,
                    display.result(metric, summary)?,
                    display.fields[metric],
                )?;
            }
        }
        let mut total_label = None;
        let mut new_totals = Vec::new();
        if has_total {
            let cell = destination.cell(last_output, label_col)?;
            if cell.value_type != 2 || cell.input.starts_with('=') {
                return None;
            }
            total_label = Some(cell.input.clone());
            for (metric, (column, total)) in (label_col + 1..=value_col).zip(&totals).enumerate() {
                let [old_total, new_total] = display.result(metric, total)?;
                update.check_output(
                    destination,
                    last_output,
                    column,
                    [old_total, old_total],
                    display.fields[metric],
                )?;
                new_totals.push((metric, column, new_total));
            }
        }
        let last = last_output
            .checked_add(group_count - existing_groups.len() as u32)
            .filter(|&row| row <= 1_048_576)?;
        let mut row = last_detail + 1;
        for (key, group) in &groups {
            if existing_groups.contains(key) {
                continue;
            }
            let [key] = key.as_slice() else { return None };
            update.new_labels.push(key.clone());
            update.labels.push((
                row,
                label_col,
                OutputLabel::category(key, destination.date_system)?,
            ));
            for (metric, (column, summary)) in (label_col + 1..=value_col).zip(group).enumerate() {
                update.write_new_metric_output(
                    row,
                    column,
                    display.result(metric, summary)?[1],
                    display.fields[metric],
                )?;
                if display.fields[metric].is_edited() {
                    update
                        .relocated_format_cells
                        .push(((row, column), (last_detail, column)));
                }
            }
            row += 1;
        }
        let extension = (last_output + 1, label_col, last, value_col);
        update.display_cells.retain(|&(row, _)| row <= last_detail);
        if destination
            .merges
            .iter()
            .filter_map(|merge| crate::model::range(merge))
            .any(|area| overlaps(extension, area))
            || (extension.0..=extension.2).any(|row| {
                (label_col..=value_col).any(|col| {
                    destination
                        .cell(row, col)
                        .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                })
            })
        {
            return None;
        }
        if let Some(total_label) = total_label {
            update.labels.push((
                last,
                label_col,
                OutputLabel {
                    input: total_label,
                    typed: false,
                    date_format: None,
                },
            ));
            for (metric, column, value) in new_totals {
                update.write_new_output(last, column, value)?;
                if display.fields[metric].is_edited() {
                    update
                        .relocated_format_cells
                        .push(((last, column), (last_output, column)));
                }
            }
        }
        update.total_rows = u32::from(has_total);
        return Some(update);
    }
    let has_total = last_output - first_output == group_count + 1;
    if !has_total && last_output - first_output != group_count {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut row_items = if groups
        .keys()
        .any(|key| matches!(key.as_slice(), [RowKey::Blank | RowKey::Date(_)]))
    {
        let (items, labels) = fields.row_items?;
        Some((items.elements(), labels.elements().collect::<Vec<_>>()))
    } else {
        None
    };
    for row in first_output + 1..=last_output {
        let is_total = has_total && row == last_output;
        let item_key = if let Some((items, labels)) = &mut row_items {
            let item = items.next()?;
            if item.local() != "i"
                || item
                    .attr("r")
                    .is_some_and(|repeat| repeat.trim().parse::<usize>().ok() != Some(0))
            {
                return None;
            }
            match (is_total, item.attr("t")) {
                (true, Some("grand")) => None,
                (false, None | Some("data")) => {
                    Some(row_item_key(item, labels, &shared[fields.rows[0]])?)
                }
                _ => return None,
            }
        } else {
            None
        };
        let summaries = if is_total {
            &totals
        } else {
            let key = row_key_for_label(
                destination.cell(row, label_col),
                item_key,
                destination.date_system,
            )?;
            let group = groups.get(std::slice::from_ref(&key))?;
            if !seen.insert(key) {
                return None;
            }
            group
        };
        for (metric, (column, summary)) in (label_col + 1..=value_col).zip(summaries).enumerate() {
            update.check_output(
                destination,
                row,
                column,
                display.result(metric, summary)?,
                display.fields[metric],
            )?;
        }
    }
    if row_items.is_some_and(|(mut items, _)| items.next().is_some()) {
        return None;
    }
    Some(update)
}

fn row_key_for_label(
    label: Option<&Cell>,
    expected: Option<RowKey>,
    system: DateSystem,
) -> Option<RowKey> {
    match expected {
        Some(RowKey::Blank) => label
            .is_none_or(|cell| {
                !cell.input.starts_with('=') && (cell.input.is_empty() || cell.value_type == 2)
            })
            .then_some(RowKey::Blank),
        Some(RowKey::Date(bits)) => {
            let cell = label?;
            (!cell.input.starts_with('=')
                && date_label_matches(f64::from_bits(bits), cell.number()?, system))
            .then_some(RowKey::Date(bits))
        }
        expected => {
            let key = RowKey::from_cell(label?)?;
            expected
                .is_none_or(|expected| expected == key)
                .then_some(key)
        }
    }
}

fn date_label_matches(cached: f64, worksheet: f64, system: DateSystem) -> bool {
    match system {
        DateSystem::Excel1900 => same_date_serial(cached, worksheet),
        DateSystem::Excel1904 => cache_serial_from_number(worksheet, system)
            .is_some_and(|serial| same_date_serial(cached, serial)),
    }
}

#[test]
fn date_label_matches_keep_midnight_on_a_separate_day() {
    let previous = cache_date_serial("1904-01-01T23:59:59.999999999").unwrap();
    let midnight = cache_date_serial("1904-01-02T00:00:00").unwrap();
    assert!(date_label_matches(
        previous,
        1_f64.next_down(),
        DateSystem::Excel1904
    ));
    assert!(!date_label_matches(previous, 1., DateSystem::Excel1904));
    assert!(!date_label_matches(
        previous,
        midnight,
        DateSystem::Excel1900
    ));
}

fn row_item_key(item: &Element, labels: &[&Element], shared: &[&Element]) -> Option<RowKey> {
    axis_item_key(item.child("x")?, labels, shared)
}

fn matrix_axis(
    items: &Element,
    labels: &Element,
    shared: &[&Element],
    count: usize,
) -> Option<Vec<Option<RowKey>>> {
    let labels = labels.elements().collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for item in items.elements() {
        if item.local() != "i"
            || order.len() >= count
            || item
                .attr("r")
                .is_some_and(|value| value.trim().parse::<usize>().ok() != Some(0))
            || item
                .attr("i")
                .is_some_and(|value| value.trim().parse::<usize>().ok() != Some(0))
        {
            return None;
        }
        let key = match item.attr("t") {
            Some("grand") if order.len() + 1 == count => None,
            None | Some("data") => Some(axis_item_key(only_child(item, "x")?, &labels, shared)?),
            _ => return None,
        };
        if !seen.insert(key.clone()) {
            return None;
        }
        order.push(key);
    }
    (order.len() == count).then_some(order)
}

fn matrix_measure_axis(
    items: &Element,
    labels: &Element,
    shared: &[&Element],
    count: usize,
    metrics: usize,
    outer: bool,
) -> Option<Vec<(Option<RowKey>, usize)>> {
    if metrics == 1 {
        return Some(
            matrix_axis(items, labels, shared, count)?
                .into_iter()
                .map(|key| (key, 0))
                .collect(),
        );
    }
    let labels = labels.elements().collect::<Vec<_>>();
    let mut previous = None;
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    let mut grand = false;
    for item in items.elements() {
        let metric = item.attr("i").unwrap_or("0").trim().parse::<usize>().ok()?;
        if item.local() != "i" || order.len() >= count || metric >= metrics {
            return None;
        }
        let key = match item.attr("t") {
            Some("grand") | Some("default") if outer => {
                previous = None;
                None
            }
            Some("grand") => {
                grand = true;
                None
            }
            None | Some("data") if !grand => {
                let mut indexes = item.elements();
                let key = match (
                    outer,
                    item.attr("r").unwrap_or("0").trim().parse::<usize>().ok()?,
                ) {
                    (true, 0) => {
                        if measure_index(indexes.next()?)? != metric {
                            return None;
                        }
                        axis_item_key(indexes.next()?, &labels, shared)?
                    }
                    (true, 1) => {
                        if previous.as_ref().is_none_or(|(_, prior)| *prior != metric) {
                            return None;
                        }
                        axis_item_key(indexes.next()?, &labels, shared)?
                    }
                    (false, 0) => axis_item_key(indexes.next()?, &labels, shared)?,
                    (false, 1) => previous
                        .as_ref()
                        .map(|(key, _): &(RowKey, usize)| key.clone())?,
                    _ => return None,
                };
                if !outer
                    && let Some(index) = indexes.next()
                    && measure_index(index)? != metric
                {
                    return None;
                }
                if indexes.next().is_some() {
                    return None;
                }
                previous = Some((key.clone(), metric));
                Some(key)
            }
            _ => return None,
        };
        if !seen.insert((key.clone(), metric)) {
            return None;
        }
        order.push((key, metric));
    }
    let grand_count = order.iter().filter(|(key, _)| key.is_none()).count();
    (order.len() == count && (grand_count == 0 || grand_count == metrics)).then_some(order)
}

fn measure_index(item: &Element) -> Option<usize> {
    if item.local() != "x" {
        return None;
    }
    item.attr("v").unwrap_or("0").trim().parse().ok()
}

struct Matrix {
    measures_on_rows: bool,
    rows: Vec<(Option<RowKey>, usize)>,
    columns: Vec<(Option<RowKey>, usize)>,
    cells: BTreeMap<RowKey, BTreeMap<RowKey, Vec<Accumulator>>>,
    totals: BTreeMap<RowKey, Vec<Accumulator>>,
    intersection_changes: BTreeMap<RowKey, BTreeMap<RowKey, bool>>,
}

impl Matrix {
    #[allow(clippy::too_many_arguments)]
    fn expand_outer_axis(
        &mut self,
        sheet: &Sheet,
        (top, left, bottom, right): PrintArea,
        (first_row, first_column): (u32, u32),
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        existing: &BTreeSet<Vec<RowKey>>,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        let vertical = self.measures_on_rows;
        let (first, end, across_start, across_end, limit, items) = if vertical {
            (first_row, bottom, left, right, 1_048_576, &self.rows)
        } else {
            (first_column, right, top, bottom, 16_384, &self.columns)
        };
        if vertical {
            for key in groups.keys().filter(|key| !existing.contains(*key)) {
                let [key] = key.as_slice() else { return None };
                update.new_labels.push(key.clone());
            }
        }
        let additions = if vertical {
            &update.new_labels
        } else {
            &update.new_columns
        };
        let metrics = if vertical {
            &mut update.expansion_metrics
        } else {
            &mut update.column_expansion_metrics
        };
        let position = |along, across| {
            if vertical {
                (along, across)
            } else {
                (across, along)
            }
        };
        let mut seen = BTreeSet::new();
        let mut destinations = Vec::new();
        let mut inserts = Vec::new();
        let mut outer_items = Vec::new();
        let mut old_items = items.iter().enumerate().peekable();
        while let Some((_, (Some(_), metric))) = old_items.peek() {
            let metric = *metric;
            if !seen.insert(metric) {
                return None;
            }
            metrics.push(metric);
            let mut template = None;
            while let Some((index, (Some(_), current))) = old_items.peek() {
                if *current != metric {
                    break;
                }
                let source = first + *index as u32;
                template = Some(source);
                destinations.push(first + outer_items.len() as u32);
                outer_items.push((source, false));
                old_items.next();
            }
            for key in additions {
                let item = first + outer_items.len() as u32;
                inserts.push((item, metric, key.clone()));
                outer_items.push((template?, true));
            }
            if let Some((index, (None, current))) = old_items.peek() {
                if *current != metric {
                    return None;
                }
                destinations.push(first + outer_items.len() as u32);
                outer_items.push((first + *index as u32, false));
                old_items.next();
            }
        }
        if old_items.next().is_some() || seen.len() != display.fields.len() {
            return None;
        }
        let last = first + outer_items.len() as u32 - 1;
        let (r1, c1) = position(first, across_start);
        let (r2, c2) = position(last, across_end);
        let affected = (r1, c1, r2, c2);
        if last > limit
            || sheet
                .merges
                .iter()
                .filter_map(|merge| crate::model::range(merge))
                .any(|merge| overlaps(merge, affected))
            || (across_start..=across_end).any(|across| {
                (end + 1..=last).any(|item| {
                    let (row, col) = position(item, across);
                    sheet
                        .cell(row, col)
                        .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                }) || (first..=end).any(|item| {
                    let (row, col) = position(item, across);
                    sheet
                        .cell(row, col)
                        .is_some_and(|cell| cell.input.starts_with('='))
                })
            })
        {
            return None;
        }
        if !vertical || update.new_columns.is_empty() {
            self.update_output(
                sheet,
                (first_row, first_column),
                groups,
                display,
                existing.len(),
                update,
            )?;
        }
        let relocate = |row: &mut u32, col: &mut u32| {
            let item = if vertical { row } else { col };
            if let Some(index) = item.checked_sub(first) {
                *item = destinations[index as usize];
            }
        };
        for (row, col, _) in &mut update.output {
            relocate(row, col);
        }
        for (row, col, _) in &mut update.errors {
            relocate(row, col);
        }
        for (row, col, _) in &mut update.new_formats {
            relocate(row, col);
        }
        for (row, col, _) in &mut update.labels {
            relocate(row, col);
        }
        if vertical {
            for ((row, col), _) in &mut update.relocated_format_cells {
                relocate(row, col);
            }
        }
        for &(row, column) in &update.display_cells {
            let (mut target_row, mut target_col) = (row, column);
            relocate(&mut target_row, &mut target_col);
            update
                .relocated_format_cells
                .push(((target_row, target_col), (row, column)));
        }
        update.display_cells.clear();
        let mut expanded_columns = (!vertical && groups.len() > existing.len()).then(|| {
            outer_items
                .iter()
                .map(|&(source, _)| self.columns[(source - first) as usize].clone())
                .collect::<Vec<_>>()
        });
        for (item, metric, key) in inserts {
            let (row, col) = position(
                item,
                if vertical {
                    first_column - 1
                } else {
                    first_row - 1
                },
            );
            update
                .labels
                .push((row, col, OutputLabel::category(&key, sheet.date_system)?));
            let (source, _) = outer_items[(item - first) as usize];
            if vertical {
                self.write_added_row(
                    (item, source),
                    first_column,
                    Some(&key),
                    metric,
                    groups,
                    display,
                    update,
                )?;
                continue;
            }
            if let Some(columns) = &mut expanded_columns {
                columns[(item - first) as usize] = (Some(key.clone()), metric);
            }
            for (row, (row_key, _)) in (first_row..).zip(&self.rows) {
                if let Some(values) =
                    self.output_values(row_key.as_ref(), Some(&key), metric, groups, display)?
                {
                    update.write_new_metric_output(row, item, values[1], display.fields[metric])?;
                    if display.fields[metric].is_edited() {
                        update
                            .relocated_format_cells
                            .push(((row, item), (row, source)));
                    }
                }
            }
        }
        if vertical {
            update.outer_row_items = outer_items;
        } else {
            update.outer_column_items = outer_items;
            if let Some(columns) = expanded_columns {
                self.columns = columns;
            }
        }
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_columns(
        &self,
        sheet: &Sheet,
        (top, _, bottom, right): PrintArea,
        (first_data, first_column): (u32, u32),
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        expected_groups: usize,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        let grand_count = self
            .columns
            .iter()
            .rev()
            .take_while(|(key, _)| key.is_none())
            .count();
        let first_new = right + 1 - grand_count as u32;
        let metrics = if self.measures_on_rows {
            1
        } else {
            display.fields.len()
        };
        let detail_end = self.columns.len().checked_sub(grand_count)?;
        let empty_single_measure = detail_end == 0 && grand_count == 1 && metrics == 1;
        let detail = if empty_single_measure {
            self.columns.as_slice()
        } else {
            self.columns
                .get(detail_end.checked_sub(metrics)?..detail_end)?
        };
        if !empty_single_measure
            && detail
                .iter()
                .any(|(key, _)| key.is_none() || *key != detail[0].0)
        {
            return None;
        }
        if metrics > 1 {
            update.column_expansion_metrics = detail.iter().map(|(_, metric)| *metric).collect();
        }
        let last = right
            .checked_add(u32::try_from(update.new_columns.len().checked_mul(metrics)?).ok()?)
            .filter(|last| *last <= 16_384)?;
        let affected = (top, first_new, bottom, last);
        if sheet
            .merges
            .iter()
            .filter_map(|merge| crate::model::range(merge))
            .any(|merge| overlaps(merge, affected))
            || (top..=bottom).any(|row| {
                (right + 1..=last).any(|col| {
                    sheet
                        .cell(row, col)
                        .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                }) || (first_new..=right).any(|col| {
                    sheet
                        .cell(row, col)
                        .is_some_and(|cell| cell.input.starts_with('='))
                })
            })
        {
            return None;
        }
        self.update_output(
            sheet,
            (first_data, first_column),
            groups,
            display,
            expected_groups,
            update,
        )?;
        update.output.retain(|&(_, col, _)| col < first_new);
        update.errors.retain(|&(_, col, _)| col < first_new);
        update.display_cells.retain(|&(_, col)| col < first_new);
        update.labels.retain(|(_, col, _)| *col < first_new);
        let mut column = first_new;
        for key in update.new_columns.clone() {
            update.labels.push((
                first_data - if metrics > 1 { 2 } else { 1 },
                column,
                OutputLabel::category(&key, sheet.date_system)?,
            ));
            for (offset, &(_, column_metric)) in detail.iter().enumerate() {
                let source_column = if empty_single_measure {
                    first_new
                } else {
                    first_new - metrics as u32 + offset as u32
                };
                if metrics > 1 {
                    let caption = sheet
                        .cell(first_data - 1, source_column)
                        .filter(|cell| {
                            cell.value_type == 2
                                && !cell.value.is_empty()
                                && !cell.input.starts_with('=')
                        })
                        .map(|cell| &cell.value)
                        .or(display.fields[column_metric].caption.as_ref())?;
                    update.labels.push((
                        first_data - 1,
                        column,
                        OutputLabel::category(&RowKey::Text(caption.clone()), sheet.date_system)?,
                    ));
                }
                for (row, (row_key, row_metric)) in (first_data..).zip(&self.rows) {
                    let metric = if self.measures_on_rows {
                        *row_metric
                    } else {
                        column_metric
                    };
                    if let Some(values) =
                        self.output_values(row_key.as_ref(), Some(&key), metric, groups, display)?
                    {
                        update.write_new_metric_output(
                            row,
                            column,
                            values[1],
                            display.fields[metric],
                        )?;
                        if display.fields[metric].is_edited() {
                            update
                                .relocated_format_cells
                                .push(((row, column), (row, source_column)));
                        }
                    }
                }
                column += 1;
            }
        }
        for (column, &(_, column_metric)) in
            (column..).zip(&self.columns[self.columns.len() - grand_count..])
        {
            for (row, (key, row_metric)) in (first_data..).zip(&self.rows) {
                let metric = if self.measures_on_rows {
                    *row_metric
                } else {
                    column_metric
                };
                let values = self.output_values(key.as_ref(), None, metric, groups, display)??;
                update.write_new_output(row, column, values[1])?;
                if display.fields[metric].is_edited() {
                    update
                        .relocated_format_cells
                        .push(((row, column), (row, column - (last - right))));
                }
            }
        }
        update.total_columns = grand_count as u32;
        Some(())
    }
    #[allow(clippy::too_many_arguments)]
    fn contract_output(
        &self,
        sheet: &Sheet,
        top: u32,
        (first, left, bottom, right): PrintArea,
        (first_column, measures_outer): (u32, bool),
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        retained: &BTreeSet<(Vec<RowKey>, Option<RowKey>)>,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        let retained_rows: BTreeSet<_> = retained
            .iter()
            .filter_map(|(keys, _)| keys.first())
            .collect();
        let retained_columns: BTreeSet<_> = retained
            .iter()
            .filter_map(|(_, column)| column.as_ref())
            .collect();
        let row_metrics = if self.measures_on_rows {
            display.fields.len()
        } else {
            1
        };
        if self.rows.len() != (bottom - first + 1) as usize
            || self.columns.len() != (right + 1 - first_column) as usize
            || self.rows.iter().filter(|(key, _)| key.is_some()).count()
                != groups.len() * row_metrics
        {
            return None;
        }
        let mut kept_columns = Vec::new();
        let target_columns: Vec<_> = (first_column..=right)
            .zip(&self.columns)
            .map(|(column, (key, _))| {
                if key
                    .as_ref()
                    .is_none_or(|key| retained_columns.contains(key))
                {
                    kept_columns.push(column);
                    Some(first_column - 1 + kept_columns.len() as u32)
                } else {
                    None
                }
            })
            .collect();
        if kept_columns.len() < self.columns.len() {
            let headers = (top, first_column, first - 1, right);
            if sheet
                .merges
                .iter()
                .filter_map(|merge| crate::model::range(merge))
                .any(|merge| overlaps(merge, headers))
                || (top..first).any(|row| {
                    (first_column..=right).any(|column| {
                        sheet
                            .cell(row, column)
                            .is_some_and(|cell| cell.input.starts_with('='))
                    })
                })
            {
                return None;
            }
            if measures_outer && !self.measures_on_rows && first >= top + 2 {
                let mut headings = BTreeMap::new();
                for ((source, (_, metric)), target) in (first_column..=right)
                    .zip(&self.columns)
                    .zip(&target_columns)
                {
                    let heading = *headings.entry(metric).or_insert(Some(source));
                    if let (Some(target), Some(heading)) = (target, heading) {
                        if heading != source {
                            update.column_headings.insert(*target, heading);
                        }
                        headings.insert(metric, None);
                    }
                }
            }
            update.kept_columns = Some(kept_columns);
        }
        let mut kept = Vec::new();
        let mut pending_heading = None;
        let mut previous_metric = None;
        for (row, (key, row_metric)) in (first..=bottom).zip(&self.rows) {
            if (left..first_column).any(|col| {
                sheet
                    .cell(row, col)
                    .is_some_and(|cell| cell.input.starts_with('='))
            }) {
                return None;
            }
            let keep = key.as_ref().is_none_or(|key| retained_rows.contains(key));
            let target = first + kept.len() as u32;
            if measures_outer && self.measures_on_rows && first_column > left + 1 {
                if previous_metric != Some(*row_metric) {
                    pending_heading = Some(row);
                    previous_metric = Some(*row_metric);
                }
                if keep
                    && let Some(heading) = pending_heading.take()
                    && heading != row
                {
                    update.row_headings.insert(target, heading);
                }
            }
            for ((column, (column_key, column_metric)), &target_column) in (first_column..=right)
                .zip(&self.columns)
                .zip(&target_columns)
            {
                let metric = if self.measures_on_rows {
                    *row_metric
                } else {
                    *column_metric
                };
                if let Some([old, new]) =
                    self.output_values(key.as_ref(), column_key.as_ref(), metric, groups, display)?
                {
                    let newly_visible = key
                        .as_ref()
                        .and_then(|key| self.intersection_changes.get(key))
                        .and_then(|changes| changes.get(column_key.as_ref()?))
                        == Some(&true);
                    if newly_visible {
                        if sheet
                            .cell(row, column)
                            .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                        {
                            return None;
                        }
                    } else {
                        update.check_output(
                            sheet,
                            row,
                            column,
                            [old, old],
                            display.fields[metric],
                        )?;
                    }
                    if keep && let Some(target_column) = target_column {
                        if let (Some(row_key), Some(column_key)) = (key, column_key)
                            && !retained
                                .contains(&(vec![row_key.clone()], Some(column_key.clone())))
                        {
                            update.labels.push((
                                target,
                                target_column,
                                OutputLabel {
                                    input: String::new(),
                                    typed: false,
                                    date_format: None,
                                },
                            ));
                        } else {
                            update.write_new_output(target, target_column, new)?;
                            if display.fields[metric].is_edited() {
                                update
                                    .relocated_format_cells
                                    .push(((target, target_column), (row, column)));
                            }
                        }
                    }
                } else if sheet
                    .cell(row, column)
                    .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                {
                    return None;
                }
            }
            if keep {
                kept.push(row);
            }
        }
        update.kept_rows = Some(kept);
        update.display_cells.clear();
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_output(
        &self,
        sheet: &Sheet,
        (first, left, bottom, right): PrintArea,
        first_column: u32,
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        existing: &BTreeSet<Vec<RowKey>>,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        let totals = self
            .rows
            .iter()
            .rev()
            .take_while(|(key, _)| key.is_none())
            .count();
        let metrics = if self.measures_on_rows {
            display.fields.len()
        } else {
            1
        };
        let detail_end = self.rows.len().checked_sub(totals)?;
        let empty_single_measure = detail_end == 0 && totals == 1 && metrics == 1;
        let template = if empty_single_measure {
            self.rows.as_slice()
        } else {
            let template = self
                .rows
                .get(detail_end.checked_sub(metrics)?..detail_end)?;
            let template_key = template.first()?.0.as_ref()?;
            if template
                .iter()
                .any(|(key, _)| key.as_ref() != Some(template_key))
            {
                return None;
            }
            template
        };
        if self.measures_on_rows {
            update.expansion_metrics = template.iter().map(|(_, metric)| *metric).collect();
        }
        let first_new = bottom + 1 - totals as u32;
        let added = (groups.len() - existing.len()).checked_mul(metrics)?;
        let last = bottom
            .checked_add(u32::try_from(added).ok()?)
            .filter(|last| *last <= 1_048_576)?;
        let affected = (first_new, left, last, right);
        if sheet
            .merges
            .iter()
            .filter_map(|merge| crate::model::range(merge))
            .any(|merge| overlaps(merge, affected))
            || (bottom + 1..=last).any(|row| {
                (left..=right).any(|col| {
                    sheet
                        .cell(row, col)
                        .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                })
            })
            || (first_new..=bottom).any(|row| {
                (left..=right).any(|col| {
                    sheet
                        .cell(row, col)
                        .is_some_and(|cell| cell.input.starts_with('='))
                })
            })
        {
            return None;
        }
        if update.new_columns.is_empty() {
            self.update_output(
                sheet,
                (first, first_column),
                groups,
                display,
                existing.len(),
                update,
            )?;
        }
        update.output.retain(|&(row, _, _)| row < first_new);
        update.errors.retain(|&(row, _, _)| row < first_new);
        update.display_cells.retain(|&(row, _)| row < first_new);
        update.labels.retain(|(row, _, _)| *row < first_new);
        update
            .relocated_format_cells
            .retain(|((row, _), _)| *row < first_new);
        let mut row = first_new;
        for key in groups.keys().filter(|key| !existing.contains(*key)) {
            let [key] = key.as_slice() else { return None };
            update.new_labels.push(key.clone());
            update
                .labels
                .push((row, left, OutputLabel::category(key, sheet.date_system)?));
            for (offset, &(_, metric)) in template.iter().enumerate() {
                let source = if empty_single_measure {
                    first_new
                } else {
                    first_new - metrics as u32 + offset as u32
                };
                if self.measures_on_rows && first_column == left + 1 && offset > 0 {
                    let input = sheet
                        .cell(source, left)
                        .map_or("", |cell| cell.input.as_str());
                    if input.starts_with('=') {
                        return None;
                    }
                    update.labels.push((
                        row,
                        left,
                        OutputLabel {
                            input: input.into(),
                            typed: false,
                            date_format: None,
                        },
                    ));
                }
                if self.measures_on_rows && first_column > left + 1 {
                    let caption = sheet
                        .cell(source, left + 1)
                        .filter(|cell| {
                            cell.value_type == 2
                                && !cell.value.is_empty()
                                && !cell.input.starts_with('=')
                        })
                        .map(|cell| &cell.value)
                        .or(display.fields[metric].caption.as_ref())?;
                    update.labels.push((
                        row,
                        left + 1,
                        OutputLabel::category(&RowKey::Text(caption.clone()), sheet.date_system)?,
                    ));
                }
                self.write_added_row(
                    (row, source),
                    first_column,
                    Some(key),
                    metric,
                    groups,
                    display,
                    update,
                )?;
                row += 1;
            }
        }
        for (offset, &(_, metric)) in self.rows[detail_end..].iter().enumerate() {
            let source = first_new + offset as u32;
            self.write_added_row(
                (row, source),
                first_column,
                None,
                metric,
                groups,
                display,
                update,
            )?;
            row += 1;
        }
        update.total_rows = totals as u32;
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn write_added_row(
        &self,
        (row, template_row): (u32, u32),
        first_column: u32,
        key: Option<&RowKey>,
        row_metric: usize,
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        for (column, (column_key, column_metric)) in (first_column..).zip(&self.columns) {
            let metric = if self.measures_on_rows {
                row_metric
            } else {
                *column_metric
            };
            if let Some(values) =
                self.output_values(key, column_key.as_ref(), metric, groups, display)?
            {
                if key.is_some() {
                    update.write_new_metric_output(
                        row,
                        column,
                        values[1],
                        display.fields[metric],
                    )?;
                } else {
                    update.write_new_output(row, column, values[1])?;
                }
                if display.fields[metric].is_edited() {
                    update
                        .relocated_format_cells
                        .push(((row, column), (template_row, column)));
                }
            } else {
                update.labels.push((
                    row,
                    column,
                    OutputLabel {
                        input: String::new(),
                        typed: false,
                        date_format: None,
                    },
                ));
            }
        }
        Some(())
    }

    fn retain_rows(
        &mut self,
        rows: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        fields: &[&ValueField],
    ) {
        self.cells
            .retain(|key, _| rows.contains_key(std::slice::from_ref(key)));
        self.totals.clear();
        for columns in self.cells.values() {
            for (column, summaries) in columns {
                let totals = self.totals.entry(column.clone()).or_insert_with(|| {
                    fields
                        .iter()
                        .map(|field| Accumulator::new(field.aggregates()))
                        .collect()
                });
                merge_summaries(totals, summaries);
            }
        }
    }

    fn retain_columns(
        &mut self,
        selected: &BTreeSet<RowKey>,
        fields: &[&ValueField],
    ) -> BTreeMap<Vec<RowKey>, Vec<Accumulator>> {
        self.totals.retain(|key, _| selected.contains(key));
        self.cells.retain(|_, columns| {
            columns.retain(|key, _| selected.contains(key));
            !columns.is_empty()
        });
        self.cells
            .iter()
            .map(|(key, columns)| {
                let mut totals = fields
                    .iter()
                    .map(|field| Accumulator::new(field.aggregates()))
                    .collect::<Vec<_>>();
                for summaries in columns.values() {
                    merge_summaries(&mut totals, summaries);
                }
                (vec![key.clone()], totals)
            })
            .collect()
    }

    fn observe(
        &mut self,
        row: &RowKey,
        column: RowKey,
        fields: &[&ValueField],
        values: &[Option<Sample>],
    ) -> Option<()> {
        let new = || {
            fields
                .iter()
                .map(|field| Accumulator::new(field.aggregates()))
                .collect::<Vec<_>>()
        };
        let cells = self
            .cells
            .entry(row.clone())
            .or_default()
            .entry(column.clone())
            .or_insert_with(new);
        let totals = self.totals.entry(column).or_insert_with(new);
        for ((field, cell), total) in fields.iter().zip(cells).zip(totals) {
            let sample = values[field.index]?;
            cell.push(sample);
            total.push(sample);
        }
        Some(())
    }

    fn update_output(
        &self,
        sheet: &Sheet,
        (first_row, first_column): (u32, u32),
        row_totals: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        display: &OutputValues<'_>,
        expected_groups: usize,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        let (row_metrics, column_metrics) = if self.measures_on_rows {
            (display.fields.len(), 1)
        } else {
            (1, display.fields.len())
        };
        if self.rows.iter().filter(|(key, _)| key.is_some()).count()
            != expected_groups * row_metrics
            || self.columns.iter().filter(|(key, _)| key.is_some()).count()
                != self.totals.len().checked_sub(update.new_columns.len())? * column_metrics
            || self
                .columns
                .iter()
                .filter_map(|(key, _)| key.as_ref())
                .any(|key| !self.totals.contains_key(key))
        {
            return None;
        }
        for (row, (key, row_metric)) in (first_row..).zip(&self.rows) {
            for (column, (column_key, column_metric)) in (first_column..).zip(&self.columns) {
                let metric = if self.measures_on_rows {
                    *row_metric
                } else {
                    *column_metric
                };
                if let Some(values) = self.output_values(
                    key.as_ref(),
                    column_key.as_ref(),
                    metric,
                    row_totals,
                    display,
                )? {
                    let field = display.fields[metric];
                    let change = key
                        .as_ref()
                        .and_then(|key| self.intersection_changes.get(key))
                        .and_then(|changes| changes.get(column_key.as_ref()?));
                    match change {
                        Some(true) => {
                            if sheet.cell(row, column).is_some_and(|cell| {
                                !cell.input.is_empty() || !cell.value.is_empty()
                            }) {
                                return None;
                            }
                            update.write_new_output(row, column, values[1])?;
                            if field.is_edited() {
                                update.display_cells.push((row, column));
                            }
                        }
                        Some(false) => {
                            update.check_output(sheet, row, column, [values[0]; 2], field)?;
                            update.labels.push((
                                row,
                                column,
                                OutputLabel {
                                    input: String::new(),
                                    typed: false,
                                    date_format: None,
                                },
                            ));
                        }
                        None => update.check_output(sheet, row, column, values, field)?,
                    }
                } else if sheet
                    .cell(row, column)
                    .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                {
                    return None;
                }
            }
        }
        Some(())
    }

    fn output_values(
        &self,
        row: Option<&RowKey>,
        column: Option<&RowKey>,
        metric: usize,
        row_totals: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        display: &OutputValues<'_>,
    ) -> Option<Option<DisplayValues>> {
        let grand = display.totals.get(metric)?;
        let row_total = if let Some(row) = row {
            row_totals.get(std::slice::from_ref(row))?.get(metric)?
        } else {
            grand
        };
        let column_total = if let Some(column) = column {
            self.totals.get(column)?.get(metric)?
        } else {
            grand
        };
        let summary = match (row, column) {
            (_, None) => row_total,
            (None, Some(_)) => column_total,
            (Some(row), Some(column)) => {
                let Some(summary) = self
                    .cells
                    .get(row)?
                    .get(column)
                    .and_then(|values| values.get(metric))
                else {
                    return Some(None);
                };
                summary
            }
        };
        let calculate = |mode| match mode {
            DisplayMode::Normal => Some(summary.display_result()),
            DisplayMode::GrandPercent => percent(summary, grand),
            DisplayMode::ColumnPercent => percent(summary, column_total),
            DisplayMode::RowPercent => percent(summary, row_total),
            DisplayMode::Index => pivot_index(summary, row_total, column_total, grand),
        };
        let field = display.fields.get(metric)?;
        let before = calculate(field.display)?;
        let after = match field.display_after {
            Some(mode) => calculate(mode)?[1],
            None => before[1],
        };
        Some(Some([before[0], after]))
    }
}

fn merge_summaries(totals: &mut [Accumulator], summaries: &[Accumulator]) {
    for (total, summary) in totals.iter_mut().zip(summaries) {
        total.merge(summary);
    }
}

fn axis_item_key(item: &Element, labels: &[&Element], shared: &[&Element]) -> Option<RowKey> {
    if item.local() != "x" {
        return None;
    }
    let index = item.attr("v").unwrap_or("0").trim().parse::<usize>().ok()?;
    let shared_index = labels.get(index)?.attr("x")?.trim().parse::<usize>().ok()?;
    RowKey::from_item(shared.get(shared_index)?)
}

enum HierarchyRow {
    Detail(Vec<RowKey>),
    Subtotal(Vec<RowKey>, Option<Aggregate>),
    Grand,
}

type Subtotals = BTreeMap<Vec<RowKey>, BTreeMap<Option<Aggregate>, Vec<Accumulator>>>;

struct Hierarchy {
    rows: Vec<HierarchyRow>,
    subtotals: Subtotals,
    details: usize,
}

impl Hierarchy {
    fn from_fields(
        fields: &Fields<'_>,
        shared: &[Vec<&Element>],
        metrics: &[&ValueField],
        row_count: usize,
    ) -> Option<Self> {
        let (items, _) = fields.row_items?;
        let axes = fields
            .rows
            .iter()
            .zip(&fields.hierarchy_labels)
            .map(|(&index, labels)| {
                Some((
                    labels.elements().collect::<Vec<_>>(),
                    shared.get(index)?.as_slice(),
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        Self::read(items, &axes, metrics, row_count)
    }

    fn read(
        items: &Element,
        axes: &[(Vec<&Element>, &[&Element])],
        fields: &[&ValueField],
        row_count: usize,
    ) -> Option<Self> {
        let mut rows = Vec::new();
        let mut previous = Vec::new();
        let mut seen = BTreeSet::new();
        let mut subtotals = Subtotals::new();
        for item in items.elements() {
            if item.local() != "i" || rows.len() >= row_count {
                return None;
            }
            let kind = item.attr("t").unwrap_or("data");
            let row = match kind {
                "grand" if rows.len() + 1 == row_count => HierarchyRow::Grand,
                "data" => {
                    let key = hierarchy_path(item, &previous, axes)?;
                    if key.len() != axes.len() || !seen.insert(key.clone()) {
                        return None;
                    }
                    previous = key.clone();
                    HierarchyRow::Detail(key)
                }
                _ => {
                    let method = if kind == "default" {
                        None
                    } else {
                        Some(pivot_item_subtotal(kind)?)
                    };
                    if method.is_some()
                        && fields
                            .iter()
                            .any(|field| field.display != DisplayMode::Normal)
                    {
                        return None;
                    }
                    let key = hierarchy_path(item, &previous, axes)?;
                    if key.is_empty() || key.len() >= axes.len() {
                        return None;
                    }
                    let summaries = fields
                        .iter()
                        .map(|field| {
                            Accumulator::new(
                                method.map_or_else(|| field.aggregates(), |method| [method; 2]),
                            )
                        })
                        .collect();
                    if subtotals
                        .entry(key.clone())
                        .or_default()
                        .insert(method, summaries)
                        .is_some()
                    {
                        return None;
                    }
                    previous = key.clone();
                    HierarchyRow::Subtotal(key, method)
                }
            };
            rows.push(row);
        }
        (rows.len() == row_count).then_some(Self {
            rows,
            subtotals,
            details: seen.len(),
        })
    }

    fn observe(
        &mut self,
        key: &[RowKey],
        fields: &[&ValueField],
        values: &[Option<Sample>],
    ) -> Option<()> {
        for length in 1..key.len() {
            if let Some(subtotals) = self.subtotals.get_mut(&key[..length]) {
                for summaries in subtotals.values_mut() {
                    for (field, summary) in fields.iter().zip(summaries) {
                        summary.push(values[field.index]?);
                    }
                }
            }
        }
        Some(())
    }

    fn update_output(
        &self,
        sheet: &Sheet,
        (top, first_col, bottom, last_col): PrintArea,
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        if self.details != groups.len() {
            return None;
        }
        for (row, item) in (top + 1..=bottom).zip(&self.rows) {
            let summaries = match item {
                HierarchyRow::Grand => display.totals,
                HierarchyRow::Detail(key) => groups.get(key)?,
                HierarchyRow::Subtotal(key, method) => {
                    if !groups.range(key.clone()..).next()?.0.starts_with(key) {
                        return None;
                    }
                    self.subtotals.get(key)?.get(method)?
                }
            };
            for (metric, (column, summary)) in (first_col..=last_col).zip(summaries).enumerate() {
                update.check_output(
                    sheet,
                    row,
                    column,
                    display.result(metric, summary)?,
                    display.fields[metric],
                )?;
            }
        }
        Some(())
    }
}
fn hierarchy_path(
    item: &Element,
    previous: &[RowKey],
    axes: &[(Vec<&Element>, &[&Element])],
) -> Option<Vec<RowKey>> {
    let repeat = item.attr("r").unwrap_or("0").trim().parse::<usize>().ok()?;
    let mut key = previous.get(..repeat)?.to_vec();
    for item in item.elements() {
        let (labels, shared) = axes.get(key.len())?;
        key.push(axis_item_key(item, labels, shared)?);
    }
    Some(key)
}

impl RecordUpdate {
    fn write_new_metric_output(
        &mut self,
        row: u32,
        column: u32,
        value: Option<f64>,
        field: &ValueField,
    ) -> Option<()> {
        if value.is_some()
            && let Some(id) = field.number_format_id
        {
            self.new_formats.push((row, column, id));
        }
        self.write_new_output(row, column, value)
    }

    fn write_new_output(&mut self, row: u32, column: u32, value: Option<f64>) -> Option<()> {
        if let Some(error) = output_error(value) {
            self.errors.push((row, column, error));
        } else if let Some(value) = value {
            self.output.push((row, column, value));
        }
        Some(())
    }

    fn check_output(
        &mut self,
        sheet: &Sheet,
        row: u32,
        column: u32,
        [old, new]: DisplayValues,
        field: &ValueField,
    ) -> Option<()> {
        let cell = sheet.cell(row, column)?;
        if cell.input.starts_with('=') {
            return None;
        }
        let old_error = output_error(old);
        let new_error = output_error(new);
        let changed = if let Some(error) = old_error {
            if cell.value_type != 16 || cell.value != error {
                return None;
            }
            old_error != new_error
        } else {
            let displayed = cell.number()?;
            let old = old?;
            let magnitude = displayed.abs().max(old.abs());
            if displayed != old && (displayed - old).abs() / magnitude > 1e-12 {
                return None;
            }
            Some(displayed) != new
        };
        if changed {
            self.write_new_output(row, column, new)?;
        }
        if field.is_edited() {
            self.display_cells.push((row, column));
        }
        Some(())
    }
}

impl VerticalValues<'_> {
    #[allow(clippy::too_many_arguments)]
    fn contract_output(
        &self,
        sheet: &Sheet,
        (top, left, bottom, right): PrintArea,
        shared: &[&Element],
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        retained: &BTreeSet<(Vec<RowKey>, Option<RowKey>)>,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        if self.first_data_row != 1 {
            return None;
        }
        let metrics = display.fields.len();
        let axis = matrix_measure_axis(
            self.items,
            self.labels,
            shared,
            (bottom - top) as usize,
            metrics,
            false,
        )?;
        let details = axis.iter().filter(|(key, _)| key.is_some()).count();
        if details != groups.len().checked_mul(metrics)? {
            return None;
        }
        let mut kept = Vec::new();
        for (row, (key, metric)) in (top + 1..=bottom).zip(axis) {
            if (left..right).any(|column| {
                sheet
                    .cell(row, column)
                    .is_some_and(|cell| cell.input.starts_with('='))
            }) {
                return None;
            }
            let (summary, keep) = if let Some(key) = key {
                let key = vec![key];
                (
                    groups.get(&key)?.get(metric)?,
                    retained.contains(&(key, None)),
                )
            } else {
                (display.totals.get(metric)?, true)
            };
            let [old, new] = display.result(metric, summary)?;
            update.check_output(sheet, row, right, [old, old], display.fields[metric])?;
            if keep {
                let target = top + 1 + kept.len() as u32;
                update.write_new_output(target, right, new)?;
                if display.fields[metric].is_edited() {
                    update
                        .relocated_format_cells
                        .push(((target, right), (row, right)));
                }
                kept.push(row);
            }
        }
        update.kept_rows = Some(kept);
        update.display_cells.clear();
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_output(
        &self,
        sheet: &Sheet,
        area: PrintArea,
        shared: &[&Element],
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        existing: &BTreeSet<Vec<RowKey>>,
        display: &OutputValues<'_>,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        let (top, left, bottom, right) = area;
        if self.first_data_row != 1 {
            return None;
        }
        let metrics = display.fields.len();
        let axis = matrix_measure_axis(
            self.items,
            self.labels,
            shared,
            (bottom - top) as usize,
            metrics,
            false,
        )?;
        let grand_count = axis.iter().filter(|(key, _)| key.is_none()).count();
        let details = axis.len().checked_sub(grand_count)?;
        let template = axis.get(details.checked_sub(metrics)?..details)?;
        let key = template.first()?.0.as_ref()?;
        if template
            .iter()
            .any(|(other, _)| other.as_ref() != Some(key))
        {
            return None;
        }
        let added = (groups.len() - existing.len()).checked_mul(metrics)?;
        let last = bottom
            .checked_add(u32::try_from(added).ok()?)
            .filter(|row| *row <= 1_048_576)?;
        let extension = (bottom + 1, left, last, right);
        if sheet
            .merges
            .iter()
            .filter_map(|merge| crate::model::range(merge))
            .any(|merge| overlaps(merge, extension))
            || (extension.0..=extension.2).any(|row| {
                (left..=right).any(|column| {
                    sheet
                        .cell(row, column)
                        .is_some_and(|cell| !cell.input.is_empty() || !cell.value.is_empty())
                })
            })
        {
            return None;
        }
        self.update_output(sheet, area, shared, groups, display, existing.len(), update)?;
        let first_new = bottom + 1 - grand_count as u32;
        update.output.retain(|&(row, _, _)| row < first_new);
        update.errors.retain(|&(row, _, _)| row < first_new);
        let plain_label = |row, column| {
            let input = sheet
                .cell(row, column)
                .map_or("", |cell| cell.input.as_str());
            (!input.starts_with('=')).then(|| OutputLabel {
                input: input.into(),
                typed: false,
                date_format: None,
            })
        };
        let mut row = first_new;
        for (keys, summaries) in groups {
            if existing.contains(keys) {
                continue;
            }
            let [key] = keys.as_slice() else { return None };
            update.new_labels.push(key.clone());
            for (offset, &(_, metric)) in template.iter().enumerate() {
                let label = if offset == 0 {
                    OutputLabel::category(key, sheet.date_system)?
                } else {
                    OutputLabel {
                        input: String::new(),
                        typed: false,
                        date_format: None,
                    }
                };
                update.labels.push((row, left, label));
                let template_row = first_new - metrics as u32 + offset as u32;
                for column in left + 1..right {
                    update
                        .labels
                        .push((row, column, plain_label(template_row, column)?));
                }
                update.write_new_metric_output(
                    row,
                    right,
                    display.result(metric, summaries.get(metric)?)?[1],
                    display.fields[metric],
                )?;
                if display.fields[metric].is_edited() {
                    update
                        .relocated_format_cells
                        .push(((row, right), (template_row, right)));
                }
                row += 1;
            }
        }
        for (offset, &(_, metric)) in axis[details..].iter().enumerate() {
            for column in left..right {
                update
                    .labels
                    .push((row, column, plain_label(first_new + offset as u32, column)?));
            }
            update.write_new_output(
                row,
                right,
                display.result(metric, display.totals.get(metric)?)?[1],
            )?;
            if display.fields[metric].is_edited() {
                update
                    .relocated_format_cells
                    .push(((row, right), (first_new + offset as u32, right)));
            }
            row += 1;
        }
        update.total_rows = grand_count as u32;
        update.expansion_metrics = template.iter().map(|&(_, metric)| metric).collect();
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn update_output(
        &self,
        sheet: &Sheet,
        (top, _, bottom, column): PrintArea,
        shared: &[&Element],
        groups: &BTreeMap<Vec<RowKey>, Vec<Accumulator>>,
        display: &OutputValues<'_>,
        expected_groups: usize,
        update: &mut RecordUpdate,
    ) -> Option<()> {
        let labels: Vec<_> = self.labels.elements().collect();
        let first = top.checked_add(self.first_data_row)?;
        let mut row = first;
        let mut previous = None;
        let mut seen = BTreeSet::new();
        for item in self.items.elements() {
            if row > bottom || item.local() != "i" {
                return None;
            }
            let metric = item.attr("i").unwrap_or("0").trim().parse::<usize>().ok()?;
            let (key, summaries) = match item.attr("t") {
                Some("grand") => (None, display.totals),
                None | Some("data") => {
                    let key = match item.attr("r").unwrap_or("0").trim().parse::<usize>().ok()? {
                        0 => row_item_key(item, &labels, shared)?,
                        1 => previous.clone()?,
                        _ => return None,
                    };
                    let group = groups.get(std::slice::from_ref(&key))?;
                    previous = Some(key.clone());
                    (Some(key), group.as_slice())
                }
                _ => return None,
            };
            if !seen.insert((key, metric)) {
                return None;
            }
            update.check_output(
                sheet,
                row,
                column,
                display.result(metric, summaries.get(metric)?)?,
                display.fields[metric],
            )?;
            row += 1;
        }
        let expected = expected_groups * display.totals.len();
        (row == bottom + 1
            && (seen.len() == expected + display.totals.len()
                || (seen.len() == expected && !seen.iter().any(|(key, _)| key.is_none()))))
        .then_some(())
    }
}
