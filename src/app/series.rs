use super::*;

pub(super) use crate::ui_abi::TRENDLINE_TYPES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChartLabelSeriesChoice {
    pub target: Option<ChartLabelTarget>,
    pub name: String,
}

impl std::fmt::Display for ChartLabelSeriesChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.name)
    }
}

fn trendline_type(line: &ChartTrendline) -> &'static str {
    if line.period.is_some() {
        return TRENDLINE_TYPES[5];
    }
    TRENDLINE_TYPES[match line.regression {
        ChartRegression::Linear => 0,
        ChartRegression::Exponential => 1,
        ChartRegression::Logarithmic => 2,
        ChartRegression::Power => 3,
        ChartRegression::Polynomial(_) => 4,
    }]
}

#[derive(Debug, Clone, Copy)]
pub enum TrendlineField {
    Name,
    Count,
    Forward,
    Backward,
    Intercept,
    Color,
    Width,
    CustomDash,
    LabelLayout,
    LabelNumberFormat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendlineChoice {
    pub index: Option<usize>,
    label: String,
}

impl std::fmt::Display for TrendlineChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

pub(super) fn trendline_choices(lines: &[ChartTrendline]) -> Vec<TrendlineChoice> {
    std::iter::once(TrendlineChoice {
        index: None,
        label: "新しい近似曲線".into(),
    })
    .chain(
        lines
            .iter()
            .enumerate()
            .map(|(index, line)| TrendlineChoice {
                index: Some(index),
                label: format!(
                    "{}  {}",
                    index + 1,
                    line.name.as_deref().unwrap_or_else(|| trendline_type(line))
                ),
            }),
    )
    .collect()
}

pub(super) struct TrendlineDraft {
    pub index: Option<usize>,
    pub kind: &'static str,
    pub name: String,
    pub count: String,
    pub forward: String,
    pub backward: String,
    pub intercept: String,
    pub color: String,
    pub width: String,
    pub dash: &'static str,
    pub custom_dash: String,
    pub show_equation: bool,
    pub show_r_squared: bool,
    pub label_layout: String,
    pub label_number_format: String,
}

impl Default for TrendlineDraft {
    fn default() -> Self {
        Self::new(None, &ChartTrendline::default())
    }
}

impl TrendlineDraft {
    fn new(index: Option<usize>, value: &ChartTrendline) -> Self {
        let count = value.period.or(match value.regression {
            ChartRegression::Polynomial(order) => Some(order),
            _ => None,
        });
        let (width, dash, custom_dash) = value.line.as_ref().map_or_else(
            || (String::new(), KEEP_MARKER_DASH, String::new()),
            |style| outline_drafts(&style.outline),
        );
        Self {
            index,
            kind: trendline_type(value),
            name: value.name.clone().unwrap_or_default(),
            count: count.unwrap_or(2).to_string(),
            forward: value.forward.clone().unwrap_or_default(),
            backward: value.backward.clone().unwrap_or_default(),
            intercept: value.intercept.clone().unwrap_or_default(),
            color: value
                .line
                .as_ref()
                .and_then(|style| style.color)
                .map(color_text)
                .unwrap_or_default(),
            width,
            dash,
            custom_dash,
            show_equation: value.show_equation,
            show_r_squared: value.show_r_squared,
            label_layout: trendline_label_layout_draft(value.label_layout),
            label_number_format: value.label_number_format.clone().unwrap_or_default(),
        }
    }

    pub(super) fn edit(&mut self, field: TrendlineField, value: String) {
        *match field {
            TrendlineField::Name => &mut self.name,
            TrendlineField::Count => &mut self.count,
            TrendlineField::Forward => &mut self.forward,
            TrendlineField::Backward => &mut self.backward,
            TrendlineField::Intercept => &mut self.intercept,
            TrendlineField::Color => &mut self.color,
            TrendlineField::Width => &mut self.width,
            TrendlineField::CustomDash => &mut self.custom_dash,
            TrendlineField::LabelLayout => &mut self.label_layout,
            TrendlineField::LabelNumberFormat => &mut self.label_number_format,
        } = value;
    }

    fn parse(&self, previous: Option<&ChartTrendline>) -> crate::Result<ChartTrendline> {
        let count = |max| {
            crate::output_number::parse(&self.count, max)
                .filter(|value| *value >= 2)
                .map(|value| value as u8)
        };
        let regression = match self.kind {
            "指数" => ChartRegression::Exponential,
            "対数" => ChartRegression::Logarithmic,
            "累乗" => ChartRegression::Power,
            "多項式" => {
                ChartRegression::Polynomial(count(6).ok_or("多項式の次数は2〜6にしてください")?)
            }
            _ => ChartRegression::Linear,
        };
        let period = if self.kind == "移動平均" {
            Some(count(255).ok_or("移動平均の期間は2〜255にしてください")?)
        } else {
            None
        };
        let name = self.name.trim();
        if name.chars().any(char::is_control) {
            return Err("近似曲線の名前に制御文字は使えません".into());
        }
        let number = |text: &str, signed: bool| -> crate::Result<Option<String>> {
            let text = text.trim();
            if text.is_empty() {
                return Ok(None);
            }
            let value = text
                .parse::<f64>()
                .ok()
                .or_else(|| crate::output_number::decimal(text).map(f64::from))
                .filter(|value| value.is_finite() && (signed || *value >= 0.))
                .ok_or("近似曲線の予測期間または切片が不正です")?;
            Ok(Some(value.to_string()))
        };
        let prior_line = previous.and_then(|value| value.line.as_ref());
        let color = marker_color(&self.color, prior_line.and_then(|style| style.color))?;
        let outline = parse_outline(
            prior_line
                .map(|style| style.outline.clone())
                .unwrap_or_default(),
            &self.width,
            self.dash,
            &self.custom_dash,
        )?;
        let line =
            (prior_line.is_some() || color.is_some() || outline != ChartMarkerOutline::default())
                .then_some(ChartGridline { color, outline });
        let number_format = &self.label_number_format;
        if number_format.chars().any(char::is_control) {
            return Err("ラベルの数値書式に制御文字は使えません".into());
        }
        Ok(ChartTrendline {
            show_equation: self.show_equation && period.is_none(),
            show_r_squared: self.show_r_squared && period.is_none(),
            label_number_format: (!number_format.trim().is_empty()).then(|| number_format.clone()),
            label_layout: if let Some(old) = previous.filter(|line| {
                trendline_label_layout_draft(line.label_layout).trim() == self.label_layout.trim()
            }) {
                old.label_layout
            } else {
                parse_trendline_label_layout(&self.label_layout)?
            },
            name: (!name.is_empty()).then(|| name.to_owned()),
            regression,
            period,
            forward: if period.is_none() {
                number(&self.forward, false)?
            } else {
                None
            },
            backward: if period.is_none() {
                number(&self.backward, false)?
            } else {
                None
            },
            intercept: if period.is_none()
                && matches!(
                    regression,
                    ChartRegression::Linear
                        | ChartRegression::Polynomial(_)
                        | ChartRegression::Exponential
                ) {
                number(&self.intercept, true)?
            } else {
                None
            },
            line,
        })
    }
}

fn trendline_label_layout_draft(coordinates: [Option<ChartTitleCoordinate>; 4]) -> String {
    if coordinates.iter().all(Option::is_none) {
        return String::new();
    }
    coordinates
        .into_iter()
        .enumerate()
        .map(|(index, coordinate)| {
            coordinate.map_or_else(String::new, |coordinate| {
                if index < 2 {
                    chart_title_position_draft(Some(coordinate))
                } else {
                    let prefix = if coordinate.edge { "@" } else { "" };
                    format!("{prefix}{}", f64::from(coordinate.millionths) / 10_000.)
                }
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_trendline_label_layout(input: &str) -> crate::Result<[Option<ChartTitleCoordinate>; 4]> {
    let mut coordinates = [None; 4];
    if input.trim().is_empty() {
        return Ok(coordinates);
    }
    let invalid = "ラベル配置は左、上、幅、高さを％で指定してください（例 20, 10, 40, 20）";
    let mut values = input.split([',', '、', '，']).map(str::trim);
    for (index, coordinate) in coordinates.iter_mut().enumerate() {
        let text = values.next().ok_or(invalid)?;
        if index < 2 {
            *coordinate = parse_chart_title_position(text).map_err(|_| invalid)?;
        } else if !text.is_empty() {
            let edge = text.strip_prefix('@');
            let value = edge
                .unwrap_or(text)
                .parse::<f64>()
                .ok()
                .filter(|value| *value > 0. && *value <= 100.)
                .ok_or(invalid)?;
            let millionths = (value * 10_000.).round() as i32;
            if millionths == 0 {
                return Err(invalid.into());
            }
            *coordinate = Some(ChartTitleCoordinate {
                edge: edge.is_some(),
                millionths,
            });
        }
    }
    if values.next().is_some() {
        return Err(invalid.into());
    }
    for axis in 0..2 {
        if let (Some(start), Some(size)) = (
            coordinates[axis].filter(|start| start.edge),
            coordinates[axis + 2],
        ) {
            let end = if size.edge {
                size.millionths
            } else {
                start.millionths + size.millionths
            };
            if end <= start.millionths || end > 1_000_000 {
                return Err("ラベルの位置とサイズをグラフの範囲内に収めてください".into());
            }
        }
    }
    Ok(coordinates)
}

pub(super) fn chart_supports_trendlines(chart: &Chart) -> bool {
    chart.grouping == BarGrouping::Clustered
        && matches!(
            chart.kind.as_str(),
            "散布図" | "折れ線" | "棒" | "横棒" | "面"
        )
}

pub(super) const ERROR_MODES: [&str; 6] = [
    "なし",
    "固定値",
    "割合",
    "ユーザー設定",
    "標準偏差",
    "標準誤差",
];
pub(super) const ERROR_DIRECTIONS: [&str; 3] = ["両側", "正側", "負側"];

pub(super) struct ErrorBarsDraft {
    pub mode: &'static str,
    pub direction: &'static str,
    pub amounts: [String; 2],
    pub caps: bool,
    pub changed: bool,
}

impl Default for ErrorBarsDraft {
    fn default() -> Self {
        Self {
            mode: ERROR_MODES[0],
            direction: ERROR_DIRECTIONS[0],
            amounts: Default::default(),
            caps: true,
            changed: false,
        }
    }
}

impl ErrorBarsDraft {
    fn from_settings(settings: Option<&ChartErrorBars>) -> Self {
        let Some(settings) = settings else {
            return Self::default();
        };
        let (mode, amounts) = if let Some(values) = &settings.custom {
            (
                ERROR_MODES[3],
                [&values[1], &values[0]].map(|value| {
                    if let Some(reference) = &value.reference {
                        let name = reference.sheet.replace('\'', "''");
                        let (a, b, z, d) = reference.area;
                        format!("'{name}'!{}:{}", address(a, b), address(z, d))
                    } else if let Some(count) = value.literal_count {
                        let text = (0..count)
                            .map(|index| value.cached.get(&index).map_or("", String::as_str))
                            .collect::<Vec<_>>()
                            .join(",");
                        format!("{{{text}}}")
                    } else {
                        String::new()
                    }
                }),
            )
        } else {
            let index = match settings.statistic {
                Some(ChartErrorStatistic::Deviation) => 4,
                Some(ChartErrorStatistic::Error) => 5,
                None if settings.percentage => 2,
                None => 1,
            };
            (ERROR_MODES[index], [settings.amount.clone(), String::new()])
        };
        Self {
            mode,
            direction: ERROR_DIRECTIONS[if !settings.minus {
                1
            } else if !settings.plus {
                2
            } else {
                0
            }],
            amounts,
            caps: settings.end_caps,
            changed: false,
        }
    }

    fn parse(
        &self,
        old: Option<&ChartErrorBars>,
        sheet: &Sheet,
        sheets: &[Sheet],
    ) -> crate::Result<Option<ChartErrorBars>> {
        if self.mode == ERROR_MODES[0] {
            return Ok(None);
        }
        let plus = self.direction != ERROR_DIRECTIONS[2];
        let minus = self.direction != ERROR_DIRECTIONS[1];
        let statistic = match self.mode {
            "標準偏差" => Some(ChartErrorStatistic::Deviation),
            "標準誤差" => Some(ChartErrorStatistic::Error),
            _ => None,
        };
        let (amount, custom) = if self.mode == ERROR_MODES[3] {
            let original = Self::from_settings(old);
            let value = |side: usize, enabled: bool| -> crate::Result<ChartErrorValues> {
                let input = self.amounts[side].trim().trim_start_matches('=').trim();
                if let Some(bars) = old
                    && let Some(previous) = bars.custom.as_ref().map(|values| &values[1 - side])
                    && input == original.amounts[side].trim()
                    && (!enabled
                        || (if side == 0 { bars.plus } else { bars.minus })
                        || *previous != ChartErrorValues::default())
                {
                    return Ok(previous.clone());
                }
                if input.is_empty() {
                    return if enabled {
                        Err("表示する誤差範囲のセルまたは数値の並びを指定してください".into())
                    } else {
                        Ok(ChartErrorValues::default())
                    };
                }
                if let Some(list) = input
                    .strip_prefix('{')
                    .and_then(|value| value.strip_suffix('}'))
                {
                    let mut values = ChartErrorValues {
                        literal_count: Some(0),
                        ..Default::default()
                    };
                    if !list.is_empty() {
                        for (index, field) in list.split(',').enumerate() {
                            if index >= 10_000 {
                                return Err("誤差範囲の数値は10000個以内で指定してください".into());
                            }
                            values.literal_count = Some(index as u32 + 1);
                            let field = field.trim();
                            if field.is_empty() {
                                continue;
                            }
                            if !field
                                .parse::<f64>()
                                .is_ok_and(|value| value.is_finite() && value >= 0.)
                            {
                                return Err("誤差範囲には0以上の数値を指定してください".into());
                            }
                            values.cached.insert(index as u32, field.into());
                        }
                    }
                    return Ok(values);
                }
                let (name, area) = if input.contains('!') {
                    formats::qualified_chart_area(input)
                } else {
                    range(input).map(|area| (sheet.name.clone(), area))
                }
                .ok_or("誤差範囲は A1:A5 または 'シート名'!A1:A5 の形式で指定してください")?;
                let (a, b, z, d) = area;
                if (a != z && b != d) || (z - a).max(d - b) >= 10_000 {
                    return Err("誤差範囲は1行または1列、10000セル以内で指定してください".into());
                }
                let target = sheets
                    .iter()
                    .find(|sheet| sheet.name.eq_ignore_ascii_case(&name))
                    .ok_or("誤差範囲は同じブックのシートを指定してください")?;
                Ok(ChartErrorValues {
                    reference: Some(GroupedChartRange {
                        sheet: target.name.clone(),
                        area,
                    }),
                    cached: Default::default(),
                    literal_count: None,
                })
            };
            (String::new(), Some([value(1, minus)?, value(0, plus)?]))
        } else if statistic == Some(ChartErrorStatistic::Error) {
            (String::new(), None)
        } else {
            let mut input = self.amounts[0].trim();
            if statistic.is_some() && input.is_empty() {
                input = "1";
            }
            if !input
                .parse::<f64>()
                .is_ok_and(|value| value.is_finite() && value >= 0.)
            {
                return Err("誤差範囲の値は0以上の数値を指定してください".into());
            }
            (input.into(), None)
        };
        Ok(Some(ChartErrorBars {
            amount,
            percentage: self.mode == ERROR_MODES[2],
            plus,
            minus,
            end_caps: self.caps,
            line: old.and_then(|bars| bars.line.clone()),
            custom,
            statistic,
        }))
    }
}

pub(super) const KEEP_MARKER: &str = "変更なし";
pub(super) const KEEP_MARKER_DASH: &str = "元の線種";
pub(super) const INHERIT_POINT_DASH: &str = "系列の線種";
pub(super) fn parse_chart_crossing(text: &str) -> crate::Result<ChartCrossing> {
    match text.trim() {
        "" | "自動" => Ok(ChartCrossing::AutoZero),
        "最小" => Ok(ChartCrossing::Minimum),
        "最大" => Ok(ChartCrossing::Maximum),
        value => normalize_numeric_input(value)
            .parse()
            .map(ChartCrossing::Value)
            .map_err(|_| "交差位置は自動・最小・最大・数値で指定してください".into()),
    }
}

fn secondary_category_crossing_label(axis: &SecondaryChartAxis) -> String {
    match axis.category_crossing.as_deref() {
        None => "自動",
        Some("min") => "最小",
        Some("max") => "最大",
        Some(value) => value,
    }
    .into()
}

pub(super) fn parse_chart_scale(
    [minimum, maximum, log_base]: [&str; 3],
) -> crate::Result<ChartScale> {
    let parse = |value: &str| -> crate::Result<Option<f64>> {
        match value.trim() {
            "" | "自動" => Ok(None),
            value => normalize_numeric_input(value)
                .parse::<f64>()
                .map(Some)
                .map_err(|_| "軸の範囲は数値か空欄で指定してください".into()),
        }
    };
    let scale = ChartScale {
        minimum: parse(minimum)?,
        maximum: parse(maximum)?,
        log_base: parse(log_base)?,
    };
    scale.validate()?;
    Ok(scale)
}
pub(super) const CUSTOM_MARKER_DASH: &str = "カスタム破線";
pub(super) const MARKER_DASHES: &[(&str, &str)] = &[
    (KEEP_MARKER_DASH, ""),
    (CUSTOM_MARKER_DASH, ""),
    ("実線", "solid"),
    ("破線", "dash"),
    ("点線", "dot"),
    ("長い破線", "lgDash"),
    ("一点鎖線", "dashDot"),
    ("長い一点鎖線", "lgDashDot"),
    ("長い二点鎖線", "lgDashDotDot"),
    ("細かい破線", "sysDash"),
    ("細かい点線", "sysDot"),
    ("細かい一点鎖線", "sysDashDot"),
    ("細かい二点鎖線", "sysDashDotDot"),
];
pub(super) fn parse_custom_marker_dash(input: &str) -> crate::Result<Vec<[u32; 2]>> {
    let mut pairs = Vec::new();
    let percentage = |value: &str| {
        let value = value.trim();
        ChartMarkerOutline::dash_units(value.strip_suffix('%').unwrap_or(value))
    };
    if !input.trim().is_empty() {
        for pair in input.split(',') {
            if pairs.len() == 128 {
                return Err("カスタム破線は128組まで指定できます".into());
            }
            let parsed = pair
                .split_once(':')
                .and_then(|(dash, gap)| Some([percentage(dash)?, percentage(gap)?]));
            pairs
                .push(parsed.ok_or(
                    "カスタム破線は正の百分率を 400:300,100:200 の形式で指定してください",
                )?);
        }
    }
    Ok(pairs)
}

pub(super) fn custom_marker_dash_text(pairs: &[[u32; 2]]) -> String {
    let percentage = |units: u32| {
        let decimal = format!("{:.3}", f64::from(units) / 1000.);
        decimal
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    };
    pairs
        .iter()
        .map(|&[dash, gap]| format!("{}:{}", percentage(dash), percentage(gap)))
        .collect::<Vec<_>>()
        .join(",")
}
pub(super) const MARKER_SHAPES: &[(&str, &str)] = &[
    (KEEP_MARKER, ""),
    ("なし", "none"),
    ("自動", "auto"),
    ("円", "circle"),
    ("四角", "square"),
    ("ひし形", "diamond"),
    ("三角", "triangle"),
    ("点", "dot"),
    ("横線", "dash"),
    ("十字", "plus"),
    ("斜め十字", "x"),
    ("星", "star"),
];
fn series_color(input: &str) -> crate::Result<[u8; 4]> {
    let hex = input.trim().trim_start_matches('#');
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("色は #RRGGBB または #RRGGBBAA で入力してください".into());
    }
    let mut color = [0, 0, 0, 255];
    for (item, pair) in color.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
        let pair = std::str::from_utf8(pair).map_err(|e| e.to_string())?;
        *item = u8::from_str_radix(pair, 16).map_err(|e| e.to_string())?;
    }
    Ok(color)
}

fn marker_color(input: &str, current: Option<[u8; 4]>) -> crate::Result<Option<[u8; 4]>> {
    if input.trim().is_empty() {
        Ok(None)
    } else {
        let color = series_color(input)?;
        if current == Some(color) {
            return Ok(current);
        }
        Ok(Some(if color[3] == 0 { [0; 4] } else { color }))
    }
}

fn color_text([r, g, b, a]: [u8; 4]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}
fn parse_series_gradient(
    stops: &str,
    angle: &str,
    center: &str,
    prior: Option<&ChartFillGradient>,
) -> crate::Result<Option<ChartFillGradient>> {
    if let Some(prior) = prior
        && stops == series_gradient_stops_text(prior)
        && center == series_gradient_center_text(prior)
        && angle
            == prior
                .linear_angle()
                .map(|angle| angle.to_string())
                .unwrap_or_default()
    {
        return Ok(Some(prior.clone()));
    }
    if stops.trim().is_empty() {
        return Ok(None);
    }
    let mut parsed = Vec::new();
    for stop in stops.split(',') {
        if parsed.len() == crate::formats::pptx::MAX_GRADIENT_STOPS {
            return Err(format!(
                "グラデーションは{}色まで指定できます",
                crate::formats::pptx::MAX_GRADIENT_STOPS
            ));
        }
        let (position, color) = stop
            .split_once(':')
            .ok_or("グラデーションは 0%:#RRGGBB,100%:#RRGGBBAA の形式で指定してください")?;
        let position = position
            .trim()
            .trim_end_matches('%')
            .parse::<f64>()
            .ok()
            .filter(|position| (0. ..=100.).contains(position))
            .ok_or("色の位置は0〜100%で指定してください")?;
        let position = (position * 1000.).round() as u32;
        if parsed
            .last()
            .is_some_and(|&(previous, _)| position < previous)
        {
            return Err("色の位置は小さい順に指定してください".into());
        }
        parsed.push((position, series_color(color)?));
    }
    if parsed.len() < 2 {
        return Err("グラデーションには2色以上が必要です".into());
    }
    if parsed[0].0 != 0 || parsed.last().unwrap().0 != 100_000 {
        return Err("0%と100%にはそれぞれ色を指定してください".into());
    }
    let first_after_zero = parsed.partition_point(|(position, _)| *position == 0);
    parsed.drain(..first_after_zero - 1);
    let center = center.trim();
    let mut rectangular = None;
    let percent = |value: &str| {
        let value = value.trim().trim_end_matches('%').parse::<f64>().ok()?;
        (0. ..=100.)
            .contains(&value)
            .then(|| (value * 1000.).round() as i32)
    };
    let center = if center.is_empty() {
        None
    } else {
        let values = center.split(',').map(percent).collect::<Option<Vec<_>>>();
        match values.as_deref() {
            Some([x, y]) => Some([*x, *y].map(|value| value as f32 / 100_000.)),
            Some(&[left, top, right, bottom]) if left + right <= 100_000 && top + bottom <= 100_000 => {
                rectangular = Some([left, top, right, bottom]);
                None
            }
            _ => return Err("焦点は円形の中心（横,縦）または矩形の余白（左,上,右,下）を0〜100%で指定してください。矩形の向かい合う余白の合計は100%以下です".into()),
        }
    };
    let angle = angle.trim();
    let angle = if angle.is_empty() || center.is_some() || rectangular.is_some() {
        None
    } else {
        Some(
            angle
                .parse::<f32>()
                .ok()
                .filter(|angle| (0. ..360.).contains(angle))
                .ok_or("角度は0度以上360度未満で指定してください")?,
        )
    };
    let gradient = ChartFillGradient::with_chart_stops(prior, parsed, angle, center);
    Ok(Some(if let Some(insets) = rectangular {
        gradient.with_rectangular_insets(insets)
    } else {
        gradient
    }))
}
#[test]
fn chart_gradient_editor_accepts_rectangular_focus_and_keeps_it_when_recoloring() {
    let stops = "0%:#FF0000,100%:#0000FF";
    let focus = "20%,30%,40%,10%";
    let gradient = parse_series_gradient(stops, "", focus, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        gradient.rectangular_insets(),
        Some([20_000, 30_000, 40_000, 10_000])
    );
    assert_eq!(series_gradient_center_text(&gradient), focus);
    let recolored = parse_series_gradient("0%:#FFFFFF,100%:#0000FF", "", focus, Some(&gradient))
        .unwrap()
        .unwrap();
    assert_eq!(
        recolored.rectangular_insets(),
        gradient.rectangular_insets()
    );
    assert_eq!(recolored.stops()[0].1, [255; 4]);
    assert!(parse_series_gradient(stops, "", "60%,30%,50%,10%", None).is_err());
}

#[test]
fn chart_gradient_editor_accepts_coincident_color_stops() {
    let gradient = parse_series_gradient(
        "0%:#000000,0%:#FFFFFF,50%:#FFFFFF,50%:#FF0000,100%:#FF0000,100%:#000000",
        "0",
        "",
        None,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        gradient.stops(),
        &[
            (0, [255; 4]),
            (50_000, [255; 4]),
            (50_000, [255, 0, 0, 255]),
            (100_000, [255, 0, 0, 255]),
            (100_000, [0, 0, 0, 255]),
        ]
    );
}

fn series_gradient_center_text(gradient: &ChartFillGradient) -> String {
    if let Some(insets) = gradient.rectangular_insets() {
        let [left, top, right, bottom] = insets.map(|value| f64::from(value) / 1000.);
        return format!("{left}%,{top}%,{right}%,{bottom}%");
    }
    gradient
        .radial_center()
        .map(|center| {
            let [x, y] = center.map(|value| f64::from((value * 100_000.).round()) / 1000.);
            format!("{x}%,{y}%")
        })
        .unwrap_or_default()
}
fn series_gradient_stops_text(gradient: &ChartFillGradient) -> String {
    gradient
        .stops()
        .iter()
        .map(|&(position, color)| format!("{}%:{}", f64::from(position) / 1000., color_text(color)))
        .collect::<Vec<_>>()
        .join(",")
}
fn outline_width_text(width_emu: Option<u32>) -> String {
    width_emu
        .map(|width| {
            let points = format!("{:.5}", f64::from(width) / 12700.);
            points
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        })
        .unwrap_or_default()
}

fn outline_drafts(outline: &ChartMarkerOutline) -> (String, &'static str, String) {
    let width = outline_width_text(outline.width_emu);
    if let Some(pairs) = &outline.custom_dash {
        (width, CUSTOM_MARKER_DASH, custom_marker_dash_text(pairs))
    } else {
        let dash = MARKER_DASHES
            .iter()
            .find_map(|&(label, code)| {
                (Some(code) == outline.preset_dash.as_deref()).then_some(label)
            })
            .unwrap_or(KEEP_MARKER_DASH);
        (width, dash, String::new())
    }
}

fn parse_outline(
    mut outline: ChartMarkerOutline,
    width: &str,
    dash: &str,
    custom: &str,
) -> crate::Result<ChartMarkerOutline> {
    outline.width_emu = parse_line_width(width)?;
    if dash == CUSTOM_MARKER_DASH {
        outline.custom_dash = Some(parse_custom_marker_dash(custom)?);
        outline.preset_dash = None;
    } else if let Some(&(_, code)) = MARKER_DASHES
        .iter()
        .find(|&&(label, code)| label == dash && !code.is_empty())
    {
        outline.preset_dash = Some(code.into());
        outline.custom_dash = None;
    }
    Ok(outline)
}

fn parse_line_width(width: &str) -> crate::Result<Option<u32>> {
    let width = width.trim();
    if width.is_empty() {
        return Ok(None);
    }
    let points: f64 = width
        .parse()
        .ok()
        .filter(|n| (0. ..=1584.).contains(n))
        .ok_or("線幅は0〜1584ptの数値を指定してください")?;
    Ok(Some((points * 12700.).round() as u32))
}

fn chart_paint(
    chart: &Chart,
    target: ChartPaintTarget,
) -> (Option<[u8; 4]>, Option<&ChartGridline>) {
    match target {
        ChartPaintTarget::Legend => (chart.legend_fill, chart.legend_line.as_ref()),
        ChartPaintTarget::Plot => (chart.plot_paint.fill, chart.plot_paint.line.as_ref()),
        ChartPaintTarget::Area => (chart.chart_paint.fill, chart.chart_paint.line.as_ref()),
    }
}

fn parse_layout_percentages(input: &str) -> Option<[u32; 4]> {
    let mut values = input.split([',', '、', '，']).map(|value| {
        value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| (0. ..=100.).contains(value))
            .map(|value| (value * 10_000.).round() as u32)
    });
    let [x, y, w, h] = std::array::from_fn(|_| values.next().flatten());
    let [Some(x), Some(y), Some(w), Some(h)] = [x, y, w, h] else {
        return None;
    };
    (values.next().is_none() && w > 0 && h > 0 && x + w <= 1_000_000 && y + h <= 1_000_000)
        .then_some([x, y, w, h])
}

fn parse_legend_percentages(input: &str) -> Option<[Option<(bool, i32)>; 4]> {
    let fields = input
        .split([',', '、', '，'])
        .enumerate()
        .map(|(axis, field)| match field.trim() {
            "自動" => Some(None),
            value => {
                let offset = value.strip_prefix("相対").filter(|_| axis < 2);
                let edge = axis < 2 && offset.is_none();
                let minimum = if offset.is_some() { -100. } else { 0. };
                let value = offset.unwrap_or(value).trim();
                let value = value.parse::<f64>().ok()?;
                (minimum..=100.)
                    .contains(&value)
                    .then_some(Some((edge, (value * 10_000.).round() as i32)))
            }
        });
    let values: [Option<(bool, i32)>; 4] = fields.collect::<Option<Vec<_>>>()?.try_into().ok()?;
    let [x, y, w, h] = values;
    let valid_extent = |position: Option<(bool, i32)>, size: Option<(bool, i32)>| {
        size != Some((false, 0))
            && position.is_none_or(|(edge, offset)| {
                !edge || offset + size.map_or(0, |(_, size)| size) <= 1_000_000
            })
    };
    (valid_extent(x, w) && valid_extent(y, h)).then_some(values)
}

impl App {
    pub(super) fn set_chart_axis_label_rotation_drafts(&mut self, rotations: [String; 2]) {
        self.chart_axis_label_rotations = rotations;
        for (angle, stacked) in self
            .chart_axis_label_rotations
            .iter_mut()
            .zip(&mut self.chart_axis_labels_stacked)
        {
            *stacked = parse_chart_label_rotation(angle) == Some(STACKED_AXIS_LABEL_ROTATION);
            if *stacked {
                angle.clear();
            }
        }
    }

    pub(super) fn sync_plot_layout(&mut self) {
        let layout = self.selected_chart_print_target().and_then(|selection| {
            let Content::Sheets(sheets) = &self.doc().content else {
                return None;
            };
            formats::plot_manual_layout(sheets.get(self.sheet)?.chart_for_print(selection)?)
        });
        self.plot_layout_inner = layout.is_none_or(|(inner, _)| inner);
        self.plot_layout_draft = layout
            .and_then(|(_, coordinates)| {
                let [
                    Some((true, x)),
                    Some((true, y)),
                    Some((false, w)),
                    Some((false, h)),
                ] = coordinates
                else {
                    return None;
                };
                Some(
                    [x, y, w, h]
                        .map(|value| {
                            ((f64::from(value) * 1_000_000.).round() / 10_000.).to_string()
                        })
                        .join(", "),
                )
            })
            .unwrap_or_default();
    }

    pub(super) fn apply_plot_layout(&mut self, automatic: bool) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        let old = formats::plot_manual_layout(chart);
        let edit = if automatic {
            if old.is_none() {
                return;
            }
            ChartPlotLayoutEdit::Automatic
        } else {
            let Some(coordinates) = parse_layout_percentages(&self.plot_layout_draft) else {
                self.status =
                    "プロット領域の左・上・幅・高さを、グラフ内に収まる百分率で指定してください"
                        .into();
                return;
            };
            let inner = self.plot_layout_inner;
            if old
                == Some((
                    inner,
                    std::array::from_fn(|index| {
                        Some((index < 2, coordinates[index] as f32 / 1_000_000.))
                    }),
                ))
            {
                return;
            }
            ChartPlotLayoutEdit::Manual { inner, coordinates }
        };
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            chart.edits.plot_layout = Some(edit);
        }
        self.sync_plot_layout();
        self.preview = false;
        self.persist();
        self.status = "プロット領域の配置を更新しました".into();
    }

    pub(super) fn sync_legend_paint(&mut self) {
        self.sync_chart_paint(ChartPaintTarget::Legend);
    }

    pub(super) fn sync_plot_paint(&mut self) {
        self.sync_chart_paint(ChartPaintTarget::Plot);
    }

    pub(super) fn sync_chart_paint(&mut self, target: ChartPaintTarget) {
        let background = target.index();
        self.chart_shadow_drafts[background] = ChartShadowDraft::default();
        let chart = self.selected_chart_print_target().and_then(|selection| {
            let Content::Sheets(sheets) = &self.doc().content else {
                return None;
            };
            sheets.get(self.sheet)?.chart_for_print(selection)
        });
        let gradient = chart
            .and_then(|chart| {
                let gradient = match target {
                    ChartPaintTarget::Plot => &chart.plot_paint.gradient,
                    ChartPaintTarget::Area => &chart.chart_paint.gradient,
                    ChartPaintTarget::Legend => &chart.legend_gradient,
                };
                let gradient = gradient.as_ref()?;
                Some([
                    series_gradient_stops_text(gradient),
                    gradient
                        .linear_angle()
                        .map(|angle| angle.to_string())
                        .unwrap_or_default(),
                    series_gradient_center_text(gradient),
                ])
            })
            .unwrap_or_default();
        let (paint, dash, custom_dash) = chart
            .map(|chart| {
                let (fill, line) = chart_paint(chart, target);
                let paint_text = |color: Option<[u8; 4]>| match color {
                    Some([0, 0, 0, 0]) => "なし".to_string(),
                    Some(color) => color_text(color),
                    None => String::new(),
                };
                let (width, dash, custom_dash) = line
                    .map(|line| outline_drafts(&line.outline))
                    .unwrap_or_else(|| (String::new(), KEEP_MARKER_DASH, String::new()));
                (
                    [
                        paint_text(fill),
                        paint_text(line.and_then(|line| line.color)),
                        width,
                    ],
                    dash,
                    custom_dash,
                )
            })
            .unwrap_or_else(|| (Default::default(), KEEP_MARKER_DASH, String::new()));
        self.chart_background_gradient_drafts[background] = gradient;
        match target {
            ChartPaintTarget::Plot => {
                (
                    self.plot_paint_drafts,
                    self.plot_line_dash,
                    self.plot_custom_dash,
                ) = (paint, dash, custom_dash)
            }
            ChartPaintTarget::Legend => {
                (
                    self.legend_paint_drafts,
                    self.legend_line_dash,
                    self.legend_custom_dash,
                ) = (paint, dash, custom_dash)
            }
            ChartPaintTarget::Area => {
                (
                    self.area_paint_drafts,
                    self.area_line_dash,
                    self.area_custom_dash,
                ) = (paint, dash, custom_dash)
            }
        }
    }

    pub(super) fn sync_group_chart_paint(&mut self) {
        for target in [
            ChartPaintTarget::Area,
            ChartPaintTarget::Plot,
            ChartPaintTarget::Legend,
        ] {
            self.sync_chart_paint(target);
        }
    }

    pub(super) fn sync_group_chart_drafts(&mut self) {
        let Some(index) = self.selected_group_chart() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let chart = &sheets[self.sheet].grouped_charts[index].chart;
        let pie_angle = chart.pie.first_angle.to_string();
        let pie_hole = chart.pie.hole_size.to_string();
        let [rotations, sizes, fonts, colors] = chart_axis_label_drafts(chart);
        let emphasis = chart_axis_label_emphasis(chart);
        let major = chart
            .major_unit
            .map(|unit| unit.to_string())
            .unwrap_or_default();
        let minor = chart.axis_display.minor_unit.clone().unwrap_or_default();
        let crossing = chart.category_crossing.to_string();
        let axis_format = chart.axis_display.number_format.clone();
        let axis_format_linked = chart.axis_display.source_linked;
        let value_crossing = chart.category_labels.value_axis_crossing_label().to_owned();
        let date_bounds = chart
            .category_labels
            .date_bounds
            .clone()
            .map(Option::unwrap_or_default);
        let date_intervals = chart_date_interval_drafts(&chart.category_labels);
        let label_interval = chart
            .category_labels
            .interval
            .map(|interval| interval.to_string())
            .unwrap_or_default();
        let tick_interval = chart
            .category_labels
            .tick_interval
            .map(|interval| interval.to_string())
            .unwrap_or_default();
        let date_format = (
            chart
                .category_labels
                .date_number_format
                .clone()
                .unwrap_or_else(|| "yyyy-mm-dd".into()),
            chart.category_labels.date_format_linked,
        );
        let [minimum, maximum, log_base] = [
            chart.scale.minimum,
            chart.scale.maximum,
            chart.scale.log_base,
        ]
        .map(|value| value.map(|value| value.to_string()).unwrap_or_default());
        let title = chart_title_draft(&chart.title, chart.title_reference.as_deref());
        let data_range = named_chart_data_range(self.doc(), self.sheet, chart)
            .unwrap_or_else(|| chart.range.clone());
        let positions =
            ChartTitleTarget::ALL.map(|target| target.layout(chart).1.map(chart_title_position_draft));
        let axis_titles = [
            chart_title_draft(
                &chart.category_labels.title,
                chart.category_labels.title_reference.as_deref(),
            ),
            chart_title_draft(
                &chart.axis_display.title,
                chart.axis_display.title_reference.as_deref(),
            ),
        ];
        self.chart_title_position_drafts = positions;
        self.set_chart_axis_title_drafts(axis_titles);
        self.set_chart_axis_label_rotation_drafts(rotations);
        self.chart_axis_label_sizes = sizes;
        self.chart_axis_label_fonts = fonts;
        self.chart_axis_label_colors = colors;
        self.chart_axis_label_emphasis = emphasis;
        self.chart_title_editor = text_editor::Content::with_text(&title);
        self.chart_title = title;
        self.chart_data_range = data_range;
        self.chart_pie_angle = pie_angle;
        self.chart_hole = pie_hole;
        self.pie_edit_ring = 0;
        self.pie_explosion_input = [None, None];
        self.pie_label_custom_input = None;
        self.pie_label_position_input = None;
        self.pie_label_text_input = Default::default();
        self.pie_leader_input = [None, None, None];
        self.pie_ring_name_input = None;
        self.pie_ring_range_input = None;
        self.chart_major_unit = major;
        self.chart_minor_unit = minor;
        self.chart_crossing = crossing;
        self.chart_axis_format = axis_format;
        self.chart_axis_format_linked = axis_format_linked;
        self.chart_value_axis_crossing = value_crossing;
        self.chart_date_format_draft = date_format;
        self.chart_date_bounds_draft = date_bounds;
        self.chart_date_interval_drafts = date_intervals;
        self.chart_category_label_interval = label_interval;
        self.chart_category_tick_interval = tick_interval;
        self.chart_minimum = minimum;
        self.chart_maximum = maximum;
        self.chart_log_base = log_base;
        self.sync_bar_layout();
        self.sync_line_overlay_style(false);
        self.sync_line_overlay_style(true);
        self.sync_scatter_x_axis();
        self.sync_scatter_display_style();
    }

    pub(super) fn editable_chart_frame_selection(&mut self) -> Option<(usize, bool)> {
        if self.doc().read_only {
            return None;
        }
        let selection = self.selected_chart_print_target()?;
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let chart = sheets.get(self.sheet)?.chart_for_print(selection)?;
        if selection.1 && chart.source_part.is_none() {
            self.status = "元のグラフが見つからないため書式を編集できません".into();
            return None;
        }
        Some(selection)
    }

    pub(super) fn apply_grouped_pie_ring_range(
        &mut self,
        index: usize,
        range: String,
        data_sheet: &str,
        (first, left, last, right): crate::model::PrintArea,
    ) {
        let ring = self.pie_edit_ring;
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let sheet = &sheets[self.sheet];
        let member = &sheet.grouped_charts[index];
        if ring > member.chart.pie.doughnut_rings.len() {
            return;
        }
        let categories = (first, left, last, left);
        let values = (first, right, last, right);
        let matches = |source: &crate::model::GroupedChartRange, area| {
            source.sheet.eq_ignore_ascii_case(data_sheet) && source.area == area
        };
        let unchanged = member
            .series_sources
            .get(ring)
            .and_then(Option::as_ref)
            .is_some_and(|source| {
                source.category_levels.is_none()
                    && source
                        .categories
                        .as_ref()
                        .is_some_and(|source| matches(source, categories))
                    && source
                        .values
                        .as_ref()
                        .is_some_and(|source| matches(source, values))
            });
        self.pie_ring_range_input = None;
        if unchanged {
            return;
        }
        self.checkpoint(false);
        let sheet = self.sheet;
        let Content::Sheets(sheets) = &mut self.doc_mut().content else {
            return;
        };
        let member = &mut sheets[sheet].grouped_charts[index];
        member.set_pie_ring_source(ring, data_sheet, (first, left, last, right));
        if ring == 0 {
            member.chart.range = range;
        } else {
            member.chart.pie.doughnut_rings[ring - 1].range = Some(range);
        }
        member.chart.edits.pie_ring_ranges.insert(ring);
        self.sync_scatter_series_ranges();
        self.preview = false;
        self.persist();
    }

    pub(super) fn grouped_pie_point_count(&self, (index, grouped): (usize, bool)) -> Option<u32> {
        if !grouped {
            return None;
        }
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let member = sheets.get(self.sheet)?.grouped_charts.get(index)?;
        let source = member.series_sources.get(self.pie_edit_ring)?.as_ref()?;
        source
            .values
            .as_ref()
            .map(|reference| {
                let (row, col, last_row, last_col) = reference.area;
                (last_row - row).max(last_col - col) + 1
            })
            .or_else(|| source.literal_values.as_ref().map(|values| values.count))
    }

    pub(super) fn pie_legend_point(&self, chart: &Chart) -> Option<u32> {
        if !chart.series_legend || !matches!(chart.kind.as_str(), "円" | "ドーナツ") {
            return None;
        }
        let index = crate::output_number::parse(&self.pie_label_point, 10_000)? as u32 - 1;
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let sheet = sheets.get(self.sheet)?;
        let workbook_sources;
        let sources = if let Some((member, true)) = self.selected_chart_print_target() {
            &sheet.grouped_charts.get(member)?.series_sources
        } else {
            workbook_sources = formats::workbook_chart_series_sources(chart, sheet);
            &workbook_sources
        };
        let count = sources
            .first()
            .and_then(Option::as_ref)
            .and_then(|source| {
                source
                    .values
                    .as_ref()
                    .map(|reference| {
                        let (row, col, last_row, last_col) = reference.area;
                        (last_row - row).max(last_col - col) + 1
                    })
                    .or_else(|| source.literal_values.as_ref().map(|values| values.count))
            })
            .or_else(|| range(&chart.range).map(|(first, _, last, _)| last - first + 1))?;
        (index < count.min(10_000)).then_some(index)
    }

    pub(super) fn chart_frame_mut(
        &mut self,
        (index, grouped): (usize, bool),
    ) -> Option<&mut Chart> {
        let sheet = self.sheet;
        let Content::Sheets(sheets) = &mut self.doc_mut().content else {
            return None;
        };
        let sheet = sheets.get_mut(sheet)?;
        if grouped {
            sheet
                .grouped_charts
                .get_mut(index)
                .map(|member| &mut member.chart)
        } else {
            sheet.charts.get_mut(index)
        }
    }

    pub(super) fn apply_chart_shadow(&mut self, target: ChartPaintTarget, clear: bool) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        let area = match target {
            ChartPaintTarget::Plot => "plotArea",
            ChartPaintTarget::Area => "chartSpace",
            ChartPaintTarget::Legend => "legend",
        };
        if formats::chart_box_shadow_locked(chart, area) {
            self.status = "複合効果を持つ影は編集できません".into();
            return;
        }
        let old = target.shadow(chart);
        let draft = &self.chart_shadow_drafts[target.index()];
        let mut next = None;
        if !clear {
            let mut shadow = old.cloned().unwrap_or(ShapeShadow {
                offset: [3., 3.],
                blur: 2.,
                color: [0, 0, 0, 96],
                rotate_with_shape: true,
                scale: [1.; 2],
                skew: [0.; 2],
                alignment: [0.5; 2],
            });
            if let Some(value) = &draft.geometry {
                match parse_shadow_geometry(value) {
                    Ok((offset, blur)) => {
                        shadow.offset = offset;
                        shadow.blur = blur;
                    }
                    Err(error) => {
                        self.status = error;
                        return;
                    }
                }
            }
            if let Some(value) = &draft.color {
                match series_color(value) {
                    Ok(color) => shadow.color = color,
                    Err(error) => {
                        self.status = error;
                        return;
                    }
                }
            }
            if let Some(rotate) = draft.rotate {
                shadow.rotate_with_shape = rotate;
            }
            next = Some(shadow);
        }
        let changed = next.as_ref() != old;
        self.chart_shadow_drafts[target.index()] = ChartShadowDraft::default();
        if !changed {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let (shadow, edited) = match target {
                ChartPaintTarget::Plot => {
                    (&mut chart.plot_paint.shadow, &mut chart.edits.plot_shadow)
                }
                ChartPaintTarget::Area => {
                    (&mut chart.chart_paint.shadow, &mut chart.edits.chart_shadow)
                }
                ChartPaintTarget::Legend => {
                    (&mut chart.legend_shadow, &mut chart.edits.legend_shadow)
                }
            };
            *shadow = next;
            *edited = true;
        }
        self.preview = false;
        self.persist();
        self.status = "グラフの影を更新しました".into();
    }

    pub(super) fn apply_chart_background_gradient(&mut self, target: usize) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Some([stops, angle, center]) = self.chart_background_gradient_drafts.get(target) else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets
            .get(self.sheet)
            .and_then(|sheet| sheet.chart_for_print(selection))
        else {
            return;
        };
        let (target, old) = match target {
            0 => (ChartPaintTarget::Plot, &chart.plot_paint.gradient),
            1 => (ChartPaintTarget::Area, &chart.chart_paint.gradient),
            _ => (ChartPaintTarget::Legend, &chart.legend_gradient),
        };
        let gradient = match parse_series_gradient(stops, angle, center, old.as_ref()) {
            Ok(gradient) => gradient,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        if gradient == *old {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let (fill, old_gradient, edited) = match target {
                ChartPaintTarget::Plot => (
                    &mut chart.plot_paint.fill,
                    &mut chart.plot_paint.gradient,
                    &mut chart.edits.plot_paint[0],
                ),
                ChartPaintTarget::Area => (
                    &mut chart.chart_paint.fill,
                    &mut chart.chart_paint.gradient,
                    &mut chart.edits.chart_paint[0],
                ),
                ChartPaintTarget::Legend => (
                    &mut chart.legend_fill,
                    &mut chart.legend_gradient,
                    &mut chart.edits.legend_paint[0],
                ),
            };
            *fill = None;
            *old_gradient = gradient;
            *edited = true;
        }
        self.sync_chart_paint(target);
        self.preview = false;
        self.persist();
        self.status = "背景のグラデーションを更新しました".into();
    }

    pub(super) fn chart_paint_drafts_for(
        &self,
        target: ChartPaintTarget,
    ) -> (&[String; 3], &'static str, &str) {
        match target {
            ChartPaintTarget::Plot => (
                &self.plot_paint_drafts,
                self.plot_line_dash,
                &self.plot_custom_dash,
            ),
            ChartPaintTarget::Legend => (
                &self.legend_paint_drafts,
                self.legend_line_dash,
                &self.legend_custom_dash,
            ),
            ChartPaintTarget::Area => (
                &self.area_paint_drafts,
                self.area_line_dash,
                &self.area_custom_dash,
            ),
        }
    }

    pub(super) fn apply_chart_paint(&mut self, target: ChartPaintTarget) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        let (old_fill, old_line) = chart_paint(chart, target);
        let (drafts, dash, custom_dash) = self.chart_paint_drafts_for(target);
        let old_color = old_line.and_then(|line| line.color);
        let old_outline = old_line
            .map(|line| line.outline.clone())
            .unwrap_or_default();
        let parse_color = |draft: &str, old| match draft.trim() {
            "" => Ok(old),
            "なし" => Ok(Some([0; 4])),
            value => marker_color(value, old),
        };
        let parse = || -> crate::Result<_> {
            Ok((
                parse_color(&drafts[0], old_fill)?,
                parse_color(&drafts[1], old_color)?,
                parse_outline(old_outline.clone(), &drafts[2], dash, custom_dash)?,
            ))
        };
        let (fill, color, outline) = match parse() {
            Ok(values) => values,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let changed = [
            fill != old_fill,
            color != old_color,
            outline.width_emu != old_outline.width_emu,
        ];
        let dash_changed = outline.preset_dash != old_outline.preset_dash
            || outline.custom_dash != old_outline.custom_dash;
        if !changed.contains(&true) && !dash_changed {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let (background, line) = if matches!(target, ChartPaintTarget::Legend) {
                if changed[0] {
                    chart.legend_gradient = None;
                }
                (&mut chart.legend_fill, &mut chart.legend_line)
            } else {
                let paint = if matches!(target, ChartPaintTarget::Plot) {
                    &mut chart.plot_paint
                } else {
                    &mut chart.chart_paint
                };
                if changed[0] {
                    paint.gradient = None;
                }
                (&mut paint.fill, &mut paint.line)
            };
            *background = fill;
            if changed[1] || changed[2] || dash_changed {
                let line = line.get_or_insert_with(|| ChartGridline {
                    color: None,
                    outline: ChartMarkerOutline::default(),
                });
                line.color = color;
                line.outline = outline;
            }
            let (fields, dash) = if matches!(target, ChartPaintTarget::Legend) {
                (
                    &mut chart.edits.legend_paint[..],
                    &mut chart.edits.legend_line_dash,
                )
            } else {
                let flags = if matches!(target, ChartPaintTarget::Plot) {
                    &mut chart.edits.plot_paint
                } else {
                    &mut chart.edits.chart_paint
                };
                let (fields, dash) = flags.split_at_mut(3);
                (fields, &mut dash[0])
            };
            for (edited, changed) in fields.iter_mut().zip(changed) {
                *edited |= changed;
            }
            *dash |= dash_changed;
        }
        self.sync_chart_paint(target);
        self.preview = false;
        self.persist();
        self.status = match target {
            ChartPaintTarget::Plot => "プロット領域の背景と枠線を更新しました",
            ChartPaintTarget::Legend => "凡例の背景と枠線を更新しました",
            ChartPaintTarget::Area => "グラフ全体の背景と枠線を更新しました",
        }
        .into();
    }

    pub(super) fn sync_legend_layout(&mut self) {
        self.legend_layout_draft = self.current_legend_layout_text();
    }

    pub(super) fn current_legend_width_text(&self) -> String {
        let width = self.selected_chart_print_target().and_then(|selection| {
            let Content::Sheets(sheets) = &self.doc().content else {
                return None;
            };
            sheets
                .get(self.sheet)?
                .chart_for_print(selection)?
                .legend_line
                .as_ref()?
                .outline
                .width_emu
        });
        outline_width_text(width)
    }

    pub(super) fn current_legend_layout_text(&self) -> String {
        self.selected_chart_print_target()
            .and_then(|selection| {
                let Content::Sheets(sheets) = &self.doc().content else {
                    return None;
                };
                let chart = sheets.get(self.sheet)?.chart_for_print(selection)?;
                let values = formats::legend_manual_layout(chart)?;
                if values
                    .iter()
                    .skip(2)
                    .any(|value| value.is_some_and(|(edge, _)| edge))
                {
                    return None;
                }
                Some(
                    values
                        .into_iter()
                        .enumerate()
                        .map(|(axis, value)| {
                            value.map_or_else(
                                || "自動".into(),
                                |(edge, value)| {
                                    let value = (f64::from(value) * 1_000_000.).round() / 10_000.;
                                    if axis < 2 && !edge {
                                        format!("相対 {value}")
                                    } else {
                                        value.to_string()
                                    }
                                },
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            })
            .unwrap_or_default()
    }

    pub(super) fn apply_legend_layout(&mut self, automatic: bool) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        let old = formats::legend_manual_layout(chart);
        let mut automatic = automatic;
        let layout = if automatic {
            if old.is_none() {
                return;
            }
            None
        } else {
            let Some(values) = parse_legend_percentages(&self.legend_layout_draft) else {
                self.status =
                    "凡例の左・上・幅・高さを百分率か「自動」で指定してください。左・上には「相対 -8」のようなずれも指定できます"
                        .into();
                return;
            };
            automatic = values.iter().all(Option::is_none);
            let next = (!automatic).then(|| {
                std::array::from_fn(|axis| {
                    values[axis].map(|(edge, value)| (edge, value as f32 / 1_000_000.))
                })
            });
            if old == next {
                return;
            }
            (!automatic).then_some(values)
        };
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let edits = &mut chart.edits;
            edits.legend_layout = layout.map(|values| {
                std::array::from_fn(|axis| {
                    values[axis]
                        .and_then(|(edge, value)| (edge || axis >= 2).then_some(value as u32))
                })
            });
            let offsets = layout.map_or([None; 2], |values| {
                [0, 1].map(|axis| values[axis].and_then(|(edge, value)| (!edge).then_some(value)))
            });
            edits.legend_relative_offsets = offsets.iter().any(Option::is_some).then_some(offsets);
            edits.legend_position |= automatic;
        }
        self.sync_legend_layout();
        self.preview = false;
        self.persist();
        self.status = "凡例の配置を更新しました".into();
    }

    pub(super) fn sync_legend_text(&mut self) {
        if let Content::Sheets(ss) = &self.doc().content
            && let Some(chart) = self
                .selected_chart_print_target()
                .and_then(|selection| ss[self.sheet].chart_for_print(selection))
        {
            let style = chart.legend_style();
            self.legend_font = style.font;
            self.legend_size = style.size.to_string();
            let [r, g, b] = style.color;
            self.legend_color = format!("#{r:02X}{g:02X}{b:02X}");
            self.legend_bold = style.bold;
            self.legend_italic = style.italic;
        }
    }
    pub(super) fn apply_legend_text(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(ss) = &self.doc().content else {
            return;
        };
        let Some(chart) = ss[self.sheet].chart_for_print(selection) else {
            return;
        };
        let old = chart.legend_style();
        let parsed = (|| -> crate::Result<Style> {
            let font = self.legend_font.trim();
            if font.is_empty() || font.chars().any(char::is_control) {
                return Err("凡例のフォント名を入力してください".into());
            }
            let size = self
                .legend_size
                .trim()
                .parse::<f32>()
                .map_err(|_| "文字サイズを1〜4000ptで入力してください")?;
            if !size.is_finite() || !(1. ..=4000.).contains(&size) {
                return Err("文字サイズを1〜4000ptで入力してください".into());
            }
            let hex = self
                .legend_color
                .trim()
                .strip_prefix('#')
                .unwrap_or(self.legend_color.trim());
            if hex.len() != 6 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err("文字色を #RRGGBB で入力してください".into());
            }
            let mut color = [0; 3];
            for (i, v) in color.iter_mut().enumerate() {
                *v = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
            }
            Ok(Style {
                font: font.into(),
                size: (size * 100.).round() / 100.,
                bold: self.legend_bold,
                italic: self.legend_italic,
                color,
                wrap: false,
                ..old.clone()
            })
        })();
        let style = match parsed {
            Ok(style) => style,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let edits = LegendTextEdits {
            font: old.font != style.font,
            size: old.size != style.size,
            bold: old.bold != style.bold,
            italic: old.italic != style.italic,
            color: old.color != style.color,
        };
        if !edits.any() {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let mask = &mut chart.edits.legend_text;
            mask.font |= edits.font;
            mask.size |= edits.size;
            mask.bold |= edits.bold;
            mask.italic |= edits.italic;
            mask.color |= edits.color;
            chart.legend_text = Some(style);
        }
        self.sync_legend_text();
        self.preview = false;
        self.status = "凡例の文字書式を更新しました".into();
        self.persist();
    }
    pub(super) fn sync_bar_layout(&mut self) {
        if let Content::Sheets(ss) = &self.doc().content
            && let Some(chart) = self
                .selected_chart_print_target()
                .and_then(|selection| ss[self.sheet].chart_for_print(selection))
        {
            let gap = chart
                .up_down_bars
                .as_ref()
                .map_or(chart.bar_layout.gap_width, |bars| bars.gap_width)
                .to_string();
            let overlap = chart.bar_overlap().to_string();
            let fills = chart
                .up_down_bars
                .as_ref()
                .map(|bars| {
                    [bars.up.fill, bars.down.fill]
                        .map(|fill| fill.map(color_text).unwrap_or_default())
                })
                .unwrap_or_default();
            let widths = chart
                .up_down_bars
                .as_ref()
                .map(|bars| {
                    [&bars.up.line, &bars.down.line].map(|line| {
                        line.as_ref()
                            .map(|line| outline_drafts(&line.outline).0)
                            .unwrap_or_default()
                    })
                })
                .unwrap_or_default();
            let line_colors = chart
                .up_down_bars
                .as_ref()
                .map(|bars| {
                    [&bars.up.line, &bars.down.line].map(|line| {
                        line.as_ref()
                            .and_then(|line| line.color)
                            .map(color_text)
                            .unwrap_or_default()
                    })
                })
                .unwrap_or_default();
            let [(up_dash, up_custom), (down_dash, down_custom)] =
                chart.up_down_bars.as_ref().map_or_else(
                    || std::array::from_fn(|_| (KEEP_MARKER_DASH, String::new())),
                    |bars| {
                        [&bars.up.line, &bars.down.line].map(|line| {
                            line.as_ref()
                                .map(|line| {
                                    let (_, dash, custom) = outline_drafts(&line.outline);
                                    (dash, custom)
                                })
                                .unwrap_or_else(|| (KEEP_MARKER_DASH, String::new()))
                        })
                    },
                );
            self.chart_gap_width = gap;
            self.chart_overlap = overlap;
            self.chart_up_down_fills = fills;
            self.chart_up_down_widths = widths;
            self.chart_up_down_line_colors = line_colors;
            self.chart_up_down_dashes = [up_dash, down_dash];
            self.chart_up_down_custom_dashes = [up_custom, down_custom];
        }
    }
    pub(super) fn apply_up_down_style(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        let Some(bars) = chart
            .up_down_bars
            .as_ref()
            .filter(|_| chart.kind == "折れ線")
        else {
            return;
        };
        let input = self.chart_gap_width.trim();
        let Some(gap) = input
            .strip_suffix('%')
            .unwrap_or(input)
            .parse::<u16>()
            .ok()
            .filter(|gap| *gap <= 500)
        else {
            self.status = "上下バーの間隔は0〜500%の整数で入力してください".into();
            return;
        };
        let old_fills = [bars.up.fill, bars.down.fill];
        let mut fills = old_fills;
        for (index, draft) in self.chart_up_down_fills.iter().enumerate() {
            match marker_color(draft, old_fills[index]) {
                Ok(fill) => fills[index] = fill,
                Err(error) => {
                    self.status = error;
                    return;
                }
            }
        }
        let gap_changed = bars.gap_width != gap;
        let old_outlines = [&bars.up.line, &bars.down.line].map(|line| {
            line.as_ref()
                .map(|line| line.outline.clone())
                .unwrap_or_default()
        });
        let mut outlines = old_outlines.clone();
        for (index, outline) in outlines.iter_mut().enumerate() {
            match parse_outline(
                old_outlines[index].clone(),
                &self.chart_up_down_widths[index],
                self.chart_up_down_dashes[index],
                &self.chart_up_down_custom_dashes[index],
            ) {
                Ok(parsed) => *outline = parsed,
                Err(error) => {
                    self.status = error;
                    return;
                }
            }
        }
        let old_line_colors =
            [&bars.up.line, &bars.down.line].map(|line| line.as_ref().and_then(|line| line.color));
        let mut line_colors = old_line_colors;
        for (index, draft) in self.chart_up_down_line_colors.iter().enumerate() {
            match marker_color(draft, old_line_colors[index]) {
                Ok(color) => line_colors[index] = color,
                Err(error) => {
                    self.status = error;
                    return;
                }
            }
        }
        if !gap_changed
            && old_fills == fills
            && old_outlines == outlines
            && old_line_colors == line_colors
        {
            self.sync_bar_layout();
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let bars = chart.up_down_bars.as_mut().unwrap();
            bars.gap_width = gap;
            [bars.up.fill, bars.down.fill] = fills;
            chart.edits.up_down_gap |= gap_changed;
            for (index, edited) in chart.edits.up_down_fill.iter_mut().enumerate() {
                *edited |= old_fills[index] != fills[index];
            }
            for (index, (bar, outline)) in [&mut bars.up, &mut bars.down]
                .into_iter()
                .zip(outlines)
                .enumerate()
            {
                let old = &old_outlines[index];
                let width_changed = old.width_emu != outline.width_emu;
                let color_changed = old_line_colors[index] != line_colors[index];
                let dash_changed = old.preset_dash != outline.preset_dash
                    || old.custom_dash != outline.custom_dash;
                if width_changed || color_changed || dash_changed {
                    let line = bar.line.get_or_insert_with(|| ChartGridline {
                        color: None,
                        outline: Default::default(),
                    });
                    line.outline = outline;
                    line.color = line_colors[index];
                    chart.edits.up_down_width[index] |= width_changed;
                    chart.edits.up_down_line_color[index] |= color_changed;
                    chart.edits.up_down_dash[index] |= dash_changed;
                }
            }
        }
        self.sync_bar_layout();
        self.preview = false;
        self.persist();
    }
    pub(super) fn apply_bar_layout(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let parsed = (|| -> crate::Result<BarLayout> {
            let gap = self.chart_gap_width.trim();
            let overlap = self.chart_overlap.trim();
            let settings = BarLayout {
                gap_width: gap
                    .strip_suffix('%')
                    .unwrap_or(gap)
                    .parse::<u16>()
                    .map_err(|_| "棒の間隔を0〜500%の整数で入力してください")?,
                overlap: Some(
                    overlap
                        .strip_suffix('%')
                        .unwrap_or(overlap)
                        .parse::<i16>()
                        .map_err(|_| "重なりを-100〜100%の整数で入力してください")?,
                ),
            };
            settings.validate()?;
            Ok(settings)
        })();
        let settings = match parsed {
            Ok(settings) => settings,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let Content::Sheets(ss) = &self.doc().content else {
            return;
        };
        let Some(chart) = ss[self.sheet].chart_for_print(selection) else {
            return;
        };
        if !matches!(chart.kind.as_str(), "棒" | "横棒")
            || (chart.bar_layout.gap_width == settings.gap_width
                && Some(chart.bar_overlap()) == settings.overlap)
        {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            chart.bar_layout = settings;
            chart.edits.bar_layout = true;
        }
        self.preview = false;
        self.sync_bar_layout();
        self.status = "棒の間隔と系列の重なりを更新しました".into();
        self.persist();
    }
    pub(super) fn set_chart_grouping(&mut self, grouping: BarGrouping) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(ss) = &self.doc().content else {
            return;
        };
        let Some(chart) = ss[self.sheet].chart_for_print(selection) else {
            return;
        };
        if !matches!(chart.kind.as_str(), "棒" | "横棒" | "折れ線" | "面")
            || chart.grouping == grouping
        {
            return;
        }
        if chart.series.iter().any(|s| s.range.is_none()) {
            self.status = "未対応の系列参照・配置を含むグラフの配置変更は未対応です".into();
            return;
        }
        if let Some(part) = &chart.source_part
            && let Some(package) = &self.doc().package
            && let Ok(xml) = package.get(part)
            && let Some(plot) = xml.child("chart").and_then(|c| c.child("plotArea"))
            && plot
                .elements()
                .filter(|e| e.local().ends_with("Chart"))
                .count()
                != 1
        {
            self.status = "組み合わせグラフの配置変更は未対応です".into();
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            if !chart.axis_display.source_linked
                && matches!(chart.axis_display.number_format.as_str(), "General" | "0%")
                && (grouping == BarGrouping::PercentStacked
                    || chart.grouping == BarGrouping::PercentStacked)
            {
                chart.axis_display.number_format = if grouping == BarGrouping::PercentStacked {
                    "0%"
                } else {
                    "General"
                }
                .into();
                chart.edits.axis_display = true;
            }
            chart.grouping = grouping;
            chart.edits.grouping = true;
            if chart.kind != "折れ線" {
                chart.bar_layout.overlap = Some(if grouping == BarGrouping::Clustered {
                    0
                } else {
                    100
                });
                chart.edits.bar_layout = true;
            }
        }
        self.preview = false;
        self.sync_bar_layout();
        self.status = "グラフの積み上げ設定を変更しました".into();
        self.persist();
    }
    fn change_embedded_chart_series(&mut self, message: Message) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let previous_source = self.chart_source_text(selection);
        let sheet = self.sheet;
        let index = self.chart_series_index;
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(mut chart) = sheets[sheet]
            .chart_for_print(selection)
            .filter(|chart| {
                matches!(
                    chart.kind.as_str(),
                    "散布図" | "棒" | "横棒" | "折れ線" | "面" | "バブル"
                )
            })
            .cloned()
        else {
            return;
        };
        let scatter = chart.kind == "散布図";
        let bubble = chart.kind == "バブル";
        let count = chart.series.len();
        if index >= count || count > 64 {
            return;
        }
        let mut order: Vec<_> = (0..count).map(Some).collect();
        let next_index = match message {
            Message::AddChartSeries if count < 64 => {
                let [r, g, b] = CHART_COLORS[count % CHART_COLORS.len()];
                chart.series.push(ChartSeries {
                    data_labels: None,
                    error_bars: None,
                    x_error_bars: None,
                    trendlines: Vec::new(),
                    smooth: None,
                    line_style: Default::default(),
                    fill_outline: None,
                    fill_gradient: None,
                    marker: None,
                    point_markers: Default::default(),
                    point_fills: Default::default(),
                    point_gradients: Default::default(),
                    point_outlines: Default::default(),
                    negative_fill: None,
                    name_cell: None,
                    name: format!("系列{}", count + 1),
                    range: if scatter {
                        chart.series[index].range.clone()
                    } else {
                        None
                    },
                    color: [r, g, b, 255],
                });
                order.push(None);
                count
            }
            Message::DeleteChartSeries if count > 1 => {
                chart.series.remove(index);
                order.remove(index);
                index.min(count - 2)
            }
            Message::MoveChartSeries(earlier) => {
                let next = if earlier {
                    index.checked_sub(1)
                } else {
                    (index + 1 < count).then_some(index + 1)
                };
                let Some(next) = next else { return };
                chart.series.swap(index, next);
                order.swap(index, next);
                next
            }
            _ => return,
        };
        let mut prior = std::mem::take(&mut chart.edits.series);
        for (next, origin) in order.iter().enumerate() {
            if let Some(edit) = origin.and_then(|origin| prior.remove(&origin)) {
                chart.edits.series.insert(next, edit);
            }
        }
        if !scatter && !bubble {
            chart.edits.series_order = Some(order.clone());
            if next_index == count {
                let source_ranges = chart
                    .edits
                    .series
                    .get(&index)
                    .and_then(|edit| edit.source_ranges.clone());
                chart.edits.series.insert(
                    count,
                    ChartSeriesEdits {
                        source_template: Some(index),
                        source_ranges,
                        ..Default::default()
                    },
                );
            }
        }
        let mut source = match formats::edit_chart_series_order(
            &chart,
            &sheets[sheet],
            &order,
            scatter.then_some(index),
        ) {
            Ok(source) => source,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        if bubble && next_index == count {
            chart.source_xml = Some(std::sync::Arc::new(source));
            let [x, y] = &self.scatter_series_ranges;
            source = match formats::edit_bubble_series_ranges(
                &chart,
                &sheets[sheet],
                sheets,
                count,
                [x, y, &self.bubble_size_range],
            ) {
                Ok(Some(source)) => source,
                Ok(None) => return,
                Err(error) => {
                    self.status = error;
                    return;
                }
            };
        }
        if !scatter && !bubble {
            chart.edits.series_order = None;
            if next_index == count {
                let edit = chart.edits.series.get_mut(&count).unwrap();
                edit.source_template = None;
                if edit.source_ranges.is_none() {
                    chart.edits.series.remove(&count);
                }
            }
        }
        if let Some(range) = &chart.series[0].range {
            chart.range = range.clone();
        } else if !scatter {
            chart.range.clear();
        }
        chart.source_xml = Some(std::sync::Arc::new(source));
        chart.edits.restore_source = true;
        let added_source = if !scatter && next_index == count {
            formats::workbook_chart_series_sources(&chart, &sheets[sheet])
                .into_iter()
                .nth(count)
                .flatten()
        } else {
            None
        };
        self.checkpoint(false);
        if let (true, Content::Sheets(sheets)) = (selection.1, &mut self.doc_mut().content) {
            let member = &mut sheets[sheet].grouped_charts[selection.0];
            let prior = std::mem::take(&mut member.series_sources);
            member.series_sources = order
                .iter()
                .map(|origin| match origin {
                    Some(index) => prior.get(*index).cloned().flatten(),
                    None => added_source.clone(),
                })
                .collect();
        }
        if let Some(selected) = self.chart_frame_mut(selection) {
            *selected = chart;
        }
        self.chart_series_index = next_index;
        self.sync_chart_series();
        self.sync_chart_source_after_series_change(selection, previous_source.as_deref());
        self.preview = false;
        self.persist();
    }

    pub(super) fn change_chart_series(&mut self, message: Message) {
        if self.doc().read_only {
            return;
        }
        if self.selected_group_chart().is_some()
            || self.selected_chart.is_some_and(|index| {
                matches!(&self.doc().content, Content::Sheets(sheets)
                if sheets[self.sheet].charts.get(index).is_some_and(|chart| chart.kind == "バブル"))
            })
        {
            self.change_embedded_chart_series(message);
            return;
        }
        let Some(old) = self.current_chart_series() else {
            return;
        };
        let si = self.sheet;
        let ci = self.selected_chart.unwrap();
        let index = self.chart_series_index;
        let Content::Sheets(ss) = &self.doc().content else {
            return;
        };
        let chart = &ss[si].charts[ci];
        if chart.kind == "散布図" {
            self.change_embedded_chart_series(message);
            return;
        }
        let selection = (ci, false);
        let previous_source = self.chart_source_text(selection);
        let count = chart.series.len().max(1);
        let sources = formats::workbook_chart_series_sources(chart, &ss[si]);
        if count > 64
            || chart.series.iter().enumerate().any(|(i, series)| {
                series.range.is_none()
                    && !(i == 0 && chart.edits.range)
                    && sources.get(i).is_none_or(Option::is_none)
            })
        {
            self.status = "未対応の参照・配置を含むグラフの系列構成は変更できません".into();
            return;
        }
        let source_template = if matches!(message, Message::AddChartSeries) && old.range.is_none() {
            match &chart.edits.series_order {
                Some(order) => order
                    .get(index)
                    .copied()
                    .flatten()
                    .or_else(|| chart.edits.series.get(&index)?.source_template),
                None => Some(index),
            }
        } else {
            None
        };
        let source_ranges =
            source_template.and_then(|_| chart.edits.series.get(&index)?.source_ranges.clone());
        if matches!(message, Message::AddChartSeries)
            && old.range.is_none()
            && source_template.is_none()
        {
            self.status = "追加する系列の参照元がありません".into();
            return;
        }
        if let Some(part) = &chart.source_part
            && let Some(package) = &self.doc().package
            && let Ok(xml) = package.get(part)
            && let Some(plot) = xml.child("chart").and_then(|c| c.child("plotArea"))
            && plot
                .elements()
                .filter(|e| e.local().ends_with("Chart"))
                .count()
                != 1
        {
            self.status = "組み合わせグラフの系列構成は未対応です".into();
            return;
        }
        let next_index = match message {
            Message::AddChartSeries if count < 64 => count,
            Message::AddChartSeries => {
                self.status = "系列は64個以内です".into();
                return;
            }
            Message::DeleteChartSeries if count > 1 => index.min(count - 2),
            Message::DeleteChartSeries => {
                self.status = "最後の系列は削除できません".into();
                return;
            }
            Message::MoveChartSeries(true) if index > 0 => index - 1,
            Message::MoveChartSeries(false) if index + 1 < count => index + 1,
            _ => return,
        };
        self.checkpoint(false);
        if let Content::Sheets(ss) = &mut self.doc_mut().content {
            let chart = &mut ss[si].charts[ci];
            if chart.series.is_empty() {
                chart.series.push(old.clone());
            }
            if chart.series[0].range.is_some() || chart.edits.range {
                chart.series[0].range = Some(chart.range.clone());
            }
            if chart.edits.range {
                chart.edits.series.entry(0).or_default().range = true;
                chart.edits.range = false;
            }
            let order = chart
                .edits
                .series_order
                .get_or_insert_with(|| (0..count).map(Some).collect());
            match message {
                Message::AddChartSeries => {
                    let [r, g, b] = CHART_COLORS[count % CHART_COLORS.len()];
                    chart.series.push(ChartSeries {
                        data_labels: None,
                        error_bars: None,
                        x_error_bars: None,
                        trendlines: Vec::new(),
                        smooth: None,
                        line_style: Default::default(),
                        fill_gradient: None,
                        fill_outline: None,
                        marker: None,
                        point_markers: Default::default(),
                        point_gradients: Default::default(),
                        negative_fill: None,
                        point_outlines: Default::default(),
                        point_fills: Default::default(),
                        name: format!("系列{}", count + 1),
                        name_cell: None,
                        range: old.range,
                        color: [r, g, b, 255],
                    });
                    order.push(None);
                    chart.edits.series.insert(
                        count,
                        ChartSeriesEdits {
                            source_template,
                            source_ranges,
                            name: true,
                            range: source_template.is_none(),
                            color: true,
                            ..Default::default()
                        },
                    );
                }
                Message::DeleteChartSeries => {
                    chart.series.remove(index);
                    order.remove(index);
                    chart.edits.series = std::mem::take(&mut chart.edits.series)
                        .into_iter()
                        .filter_map(|(i, e)| {
                            if i == index {
                                None
                            } else {
                                Some((if i > index { i - 1 } else { i }, e))
                            }
                        })
                        .collect();
                }
                Message::MoveChartSeries(_) => {
                    chart.series.swap(index, next_index);
                    order.swap(index, next_index);
                    chart.edits.series = std::mem::take(&mut chart.edits.series)
                        .into_iter()
                        .map(|(i, e)| {
                            (
                                if i == index {
                                    next_index
                                } else if i == next_index {
                                    index
                                } else {
                                    i
                                },
                                e,
                            )
                        })
                        .collect();
                }
                _ => unreachable!(),
            }
            chart.range = chart.series[0].range.clone().unwrap_or_default();
        }
        self.chart_series_index = next_index;
        self.sync_chart_series();
        self.sync_chart_source_after_series_change(selection, previous_source.as_deref());
        self.status = match message {
            Message::AddChartSeries => "系列を追加しました。参照範囲と名前を編集できます",
            Message::DeleteChartSeries => "選択した系列を削除しました",
            _ => "系列の順序を変更しました",
        }
        .into();
        self.persist();
    }
    pub(super) fn current_chart_series(&self) -> Option<ChartSeries> {
        let Content::Sheets(ss) = &self.doc().content else {
            return None;
        };
        let selection = self.selected_chart_print_target()?;
        let chart = ss.get(self.sheet)?.chart_for_print(selection)?;
        if !matches!(
            chart.kind.as_str(),
            "棒" | "横棒" | "折れ線" | "面" | "散布図" | "バブル" | "レーダー"
        ) {
            return None;
        }
        if chart.series.is_empty() && self.chart_series_index == 0 {
            if selection.1 {
                return None;
            }
            return Some(ChartSeries {
                data_labels: None,
                error_bars: None,
                x_error_bars: None,
                trendlines: Vec::new(),
                smooth: None,
                line_style: Default::default(),
                fill_gradient: None,
                fill_outline: None,
                marker: None,
                point_markers: Default::default(),
                point_gradients: Default::default(),
                negative_fill: None,
                point_outlines: Default::default(),
                point_fills: Default::default(),
                name: "系列1".into(),
                name_cell: None,
                range: Some(chart.range.clone()),
                color: [20, 130, 120, 255],
            });
        }
        let mut meta = chart.series.get(self.chart_series_index)?.clone();
        if self.chart_series_index == 0 && (meta.range.is_some() || chart.edits.range) {
            meta.range = Some(chart.range.clone());
        }
        Some(meta)
    }
    pub(super) fn sync_chart_series(&mut self) {
        self.sync_additional_chart_sources();
        self.sync_secondary_chart_scale();
        self.chart_label_target = None;
        self.sync_chart_label_range();
        self.chart_trendline = TrendlineDraft::default();
        self.sync_scatter_point_marker();
        self.sync_scatter_series_ranges();
        self.sync_scatter_x_axis();
        self.sync_scatter_display_style();
        self.sync_bar_point_fill();
        self.sync_line_overlay_style(false);
        self.sync_line_overlay_style(true);
        self.chart_marker_choice = KEEP_MARKER;
        self.chart_marker_size = "5".into();
        self.chart_marker_fill.clear();
        self.chart_marker_stroke.clear();
        self.chart_marker_width.clear();
        self.chart_marker_dash = KEEP_MARKER_DASH;
        self.chart_marker_custom_dash.clear();
        self.chart_series_smooth = false;
        self.chart_error_bars = Default::default();
        if !matches!(&self.doc().content, Content::Sheets(sheets)
            if self.selected_chart_print_target()
                .and_then(|selection| sheets[self.sheet].chart_for_print(selection))
                .is_some_and(|chart| matches!(chart.kind.as_str(), "散布図" | "バブル")))
        {
            self.chart_error_x = false;
        }
        self.chart_series_outline_color.clear();
        self.chart_series_negative_fill.clear();
        self.chart_series_gradient_stops.clear();
        self.chart_series_gradient_angle.clear();
        self.chart_series_gradient_center.clear();
        (
            self.chart_line_width,
            self.chart_line_dash,
            self.chart_line_custom_dash,
        ) = outline_drafts(&ChartMarkerOutline::default());
        if let Some(meta) = self.current_chart_series() {
            self.chart_series_negative_fill =
                meta.negative_fill.map(color_text).unwrap_or_default();
            if let Some(gradient) = &meta.fill_gradient {
                self.chart_series_gradient_center = series_gradient_center_text(gradient);
                self.chart_series_gradient_stops = series_gradient_stops_text(gradient);
                self.chart_series_gradient_angle = gradient
                    .linear_angle()
                    .map(|angle| angle.to_string())
                    .unwrap_or_default();
            }
            self.chart_series_smooth = meta.smooth.unwrap_or(false);
            self.chart_error_bars = [
                ErrorBarsDraft::from_settings(meta.error_bars.as_ref()),
                ErrorBarsDraft::from_settings(meta.x_error_bars.as_ref()),
            ];
            (
                self.chart_line_width,
                self.chart_line_dash,
                self.chart_line_custom_dash,
            ) = outline_drafts(
                meta.fill_outline
                    .as_ref()
                    .map_or(&meta.line_style, |style| &style.outline),
            );
            self.chart_series_outline_color = meta
                .fill_outline
                .as_ref()
                .and_then(|style| style.color)
                .map(color_text)
                .unwrap_or_default();
            if let Some(marker) = &meta.marker {
                self.chart_marker_choice = MARKER_SHAPES
                    .iter()
                    .find_map(|&(label, symbol)| (symbol == marker.symbol).then_some(label))
                    .unwrap_or(KEEP_MARKER);
                self.chart_marker_size = marker.size.to_string();
                self.chart_marker_fill = marker.fill.map(color_text).unwrap_or_default();
                self.chart_marker_stroke = marker.stroke.map(color_text).unwrap_or_default();
                (
                    self.chart_marker_width,
                    self.chart_marker_dash,
                    self.chart_marker_custom_dash,
                ) = outline_drafts(&marker.outline);
            }
            self.chart_series_name = meta.name;
            self.chart_series_name_cell = meta.name_cell.unwrap_or_default();
            self.chart_series_range = meta.range.unwrap_or_default();
            self.chart_series_color = color_text(meta.color);
        } else {
            self.chart_series_name.clear();
            self.chart_series_name_cell.clear();
            self.chart_series_range.clear();
            self.chart_series_color.clear();
        }
    }

    pub(super) fn set_chart_axis_title_drafts(&mut self, titles: [String; 2]) {
        self.chart_axis_title_editors = titles
            .each_ref()
            .map(|title| text_editor::Content::with_text(title));
        self.chart_axis_title_drafts = titles;
    }

    fn sync_secondary_chart_scale(&mut self) {
        let mut category_title = String::new();
        (
            self.secondary_chart_scale,
            self.secondary_chart_format,
            self.secondary_chart_gridlines,
            self.secondary_chart_labels,
            self.secondary_chart_ticks,
            self.secondary_chart_reversed,
            self.secondary_chart_side,
            self.secondary_chart_title,
            self.secondary_chart_display_unit,
            self.secondary_chart_crossing,
            self.secondary_chart_category_crossing,
            (
                self.secondary_chart_label_rotation,
                self.secondary_chart_label_stacked,
                self.secondary_chart_label_size,
                self.secondary_chart_label_color,
                self.secondary_chart_label_font,
                self.secondary_chart_label_emphasis,
            ),
        ) = (|| {
            let Content::Sheets(sheets) = &self.doc().content else {
                return None;
            };
            let chart = sheets
                .get(self.sheet)?
                .chart_for_print(self.selected_chart_print_target()?)?;
            let axis = chart
                .shared_axis_series
                .iter()
                .find_map(|member| member.secondary_axis.as_ref())?;
            if let Some(labels) = chart
                .secondary_category_axis()
                .and_then(|axis| axis.category_title.as_ref())
            {
                category_title =
                    chart_title_draft(&labels.title, labels.title_reference.as_deref());
            }
            let [minimum, maximum, log_base, major] = [
                axis.scale.minimum,
                axis.scale.maximum,
                axis.scale.log_base,
                axis.major_unit,
            ]
            .map(|value| value.map_or_else(String::new, |value| value.to_string()));
            Some((
                [
                    minimum,
                    maximum,
                    log_base,
                    major,
                    axis.display.minor_unit.clone().unwrap_or_default(),
                ],
                (
                    axis.display.number_format.clone(),
                    axis.display.source_linked,
                ),
                [axis.display.gridlines, axis.display.minor_gridlines],
                (axis.display.labels, axis.display.position),
                axis.display.tick_marks.map(Option::unwrap_or_default),
                axis.reversed,
                (axis.right, !axis.display.axis_hidden),
                chart_title_draft(&axis.display.title, axis.display.title_reference.as_deref()),
                (
                    axis.display.display_unit.clone().unwrap_or_default(),
                    axis.display.display_unit.is_none()
                        || axis.display.display_unit_label.is_some()
                            && !axis.display.display_unit_label_hidden,
                ),
                axis.value_crossing.to_string(),
                chart
                    .secondary_category_axis()
                    .map(secondary_category_crossing_label),
                (
                    if axis.display.label_rotation == STACKED_AXIS_LABEL_ROTATION {
                        String::new()
                    } else {
                        chart_label_rotation_text(axis.display.label_rotation)
                    },
                    axis.display.label_rotation == STACKED_AXIS_LABEL_ROTATION,
                    axis.display
                        .label_style
                        .as_ref()
                        .map_or_else(String::new, |style| {
                            (f64::from(style.size_hundredths) / 100.).to_string()
                        }),
                    axis.display
                        .label_style
                        .as_ref()
                        .map_or_else(String::new, |style| {
                            let [r, g, b] = style.color;
                            format!("#{r:02X}{g:02X}{b:02X}")
                        }),
                    axis.display
                        .label_style
                        .as_ref()
                        .map_or_else(String::new, |style| style.font.clone()),
                    axis.display
                        .label_style
                        .as_ref()
                        .map_or([false; 2], |style| [style.bold, style.italic]),
                ),
            ))
        })()
        .unwrap_or_default();
        self.secondary_chart_title_editor =
            text_editor::Content::with_text(&self.secondary_chart_title);
        self.secondary_category_title_editor = text_editor::Content::with_text(&category_title);
    }

    pub(super) fn apply_secondary_category_title(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let input = self
            .secondary_category_title_editor
            .text()
            .replace("\r\n", "\n");
        if input.chars().any(|ch| ch.is_control() && ch != '\n') {
            self.status = "軸タイトルに改行以外の制御文字は使えません。".into();
            return;
        }
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let result = parse_chart_title_draft(&input, &sheets[self.sheet], sheets).and_then(
            |(title, reference)| {
                formats::charts::edit_secondary_category_title(
                    self.doc(),
                    self.sheet,
                    selection,
                    &title,
                    reference.as_deref(),
                )
            },
        );
        match result {
            Ok(Some(doc)) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = doc;
                self.preview = false;
                self.status = "第2項目軸のタイトルを変更しました".into();
                self.persist();
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn apply_secondary_chart_scale(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let [minimum, maximum, log_base, major, minor] =
            self.secondary_chart_scale.each_ref().map(String::as_str);
        let parse_unit = |text: &str| -> crate::Result<Option<f64>> {
            match text.trim() {
                "" | "自動" => Ok(None),
                value => normalize_numeric_input(value)
                    .parse::<f64>()
                    .map(Some)
                    .map_err(|_| "目盛り間隔は正数か空欄で指定してください".into()),
            }
        };
        let result = parse_chart_scale([minimum, maximum, log_base]).and_then(|scale| {
            let Content::Sheets(sheets) = &self.doc().content else {
                return Err("表計算ではありません".into());
            };
            if self
                .secondary_chart_title
                .chars()
                .any(|ch| ch.is_control() && ch != '\n')
            {
                return Err("軸タイトルに改行以外の制御文字は使えません。".into());
            }
            let chart = sheets[self.sheet]
                .chart_for_print(selection)
                .ok_or("グラフがありません")?;
            let axis = {
                chart
                    .shared_axis_series
                    .iter()
                    .find_map(|series| series.secondary_axis.as_ref())
            };
            let saved = axis.map(|axis| &axis.display);
            let category_crossing = chart
                .secondary_category_axis()
                .zip(self.secondary_chart_category_crossing.as_deref())
                .filter(|(axis, draft)| secondary_category_crossing_label(axis) != *draft)
                .map(|(_, draft)| {
                    let dates = chart.category_labels.date_axis;
                    let system = self.doc().date_system;
                    let crossing = parse_chart_crossing(draft).or_else(|error| {
                        dates
                            .then(|| {
                                crate::date_format::iso_cell_in(
                                    &normalize_numeric_input(draft.trim()),
                                    system,
                                )
                            })
                            .flatten()
                            .map(|(serial, _)| ChartCrossing::Value(serial))
                            .ok_or(error)
                    })?;
                    let valid = |value: f64| {
                        let range = if dates {
                            let limit = if system == crate::date_format::DateSystem::Excel1904 {
                                2_957_004.
                            } else {
                                2_958_466.
                            };
                            0. ..limit
                        } else {
                            1. ..(f64::from(u32::MAX) + 1.)
                        };
                        range.contains(&value) && value.fract() == 0.
                    };
                    if let ChartCrossing::Value(value) = crossing
                        && !valid(value)
                    {
                        return Err(
                            "第2項目軸の位置は項目番号または有効な日付で指定してください".into(),
                        );
                    }
                    Ok::<_, String>(crossing)
                })
                .transpose()?;
            let (title, reference) = if let Some(display) = saved.filter(|display| {
                display.title_reference.as_deref().is_some_and(|formula| {
                    self.secondary_chart_title.strip_prefix('=') == Some(formula)
                })
            }) {
                (display.title.clone(), display.title_reference.clone())
            } else {
                parse_chart_title_draft(&self.secondary_chart_title, &sheets[self.sheet], sheets)?
            };
            let (input, linked) = &self.secondary_chart_format;
            let format = if input.trim().is_empty() {
                "General"
            } else {
                input
            };
            let unit_draft = self.secondary_chart_display_unit.0.as_str();
            let unit = match saved.and_then(|display| display.display_unit.as_ref()) {
                Some(unit) if unit == unit_draft => Some(unit.clone()),
                _ => parse_chart_display_unit(unit_draft)?,
            };
            let size = self.secondary_chart_label_size.trim();
            let label_size = if size.is_empty() {
                None
            } else {
                Some(
                    normalize_numeric_input(size)
                        .parse::<f64>()
                        .ok()
                        .filter(|size| (1. ..=4000.).contains(size))
                        .map(|size| (size * 100.).round() as u32)
                        .ok_or("軸ラベルの文字サイズは1〜4000 ptで指定してください")?,
                )
            };
            let color = self.secondary_chart_label_color.trim();
            let font = self.secondary_chart_label_font.trim();
            if font
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '\u{fffe}' | '\u{ffff}'))
            {
                return Err("軸ラベルのフォント名に無効な文字は使えません".into());
            }
            let label_color = if color.is_empty() {
                None
            } else {
                Some(
                    parse_shape_color(color)
                        .flatten()
                        .ok_or("軸ラベルの文字色は #RRGGBB で指定してください")?,
                )
            };
            formats::edit_secondary_chart_scale(
                self.doc(),
                self.sheet,
                selection,
                formats::SecondaryChartAxisEdit {
                    scale: &scale,
                    crossing: parse_chart_crossing(&self.secondary_chart_crossing)?,
                    category_crossing,
                    units: [parse_unit(major)?, parse_unit(minor)?],
                    number_format: format,
                    linked: *linked,
                    title: &title,
                    title_reference: reference.as_deref(),
                    gridlines: self.secondary_chart_gridlines,
                    labels: self.secondary_chart_labels,
                    label_rotation: if self.secondary_chart_label_stacked {
                        STACKED_AXIS_LABEL_ROTATION
                    } else {
                        parse_chart_label_rotation(&self.secondary_chart_label_rotation)
                            .ok_or("軸ラベルは−180〜180度、「縦積み」、「縦書き」のいずれかで指定してください")?
                    },
                    label_size,
                    label_color,
                    label_font: (!font.is_empty()).then_some(font),
                    label_emphasis: self.secondary_chart_label_emphasis,
                    ticks: self.secondary_chart_ticks,
                    reversed: self.secondary_chart_reversed,
                    right: self.secondary_chart_side.0,
                    visible: self.secondary_chart_side.1,
                    display_unit: unit.as_deref(),
                    display_unit_label: self.secondary_chart_display_unit.1,
                },
            )
        });
        match result {
            Ok(Some(doc)) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = doc;
                self.sync_secondary_chart_scale();
                self.preview = false;
                self.status = "第2数値軸の範囲を変更しました".into();
                self.persist();
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn chart_label_series_index(&self, chart: &Chart) -> usize {
        if let Some(ChartLabelTarget::Primary(index)) = self.chart_label_target {
            return index;
        }
        if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
            self.pie_edit_ring
        } else {
            self.chart_series_index
        }
    }

    pub(super) fn cartesian_label_series<'a>(
        &self,
        chart: &'a Chart,
    ) -> Option<(&'a ChartSeries, &'a str)> {
        if let Some(ChartLabelTarget::Additional(id)) = self.chart_label_target {
            let member = chart
                .shared_axis_series
                .iter()
                .find(|member| member.source_id == Some(id))?;
            Some((&member.series, &member.kind))
        } else {
            chart
                .series
                .get(self.chart_label_series_index(chart))
                .map(|series| (series, chart.kind.as_str()))
        }
    }

    pub(super) fn sync_chart_label_range(&mut self) {
        self.chart_label_range = self.saved_chart_label_range();
    }

    pub(super) fn chart_label_range_from_selection(&self) -> Option<String> {
        if self.doc().read_only || self.on_chart_sheet() {
            return None;
        }
        self.selected_chart_print_target()?;
        let area @ (top, left, bottom, right) = self.selected_range();
        ((top == bottom || left == right) && (bottom - top).max(right - left) < 10_000)
            .then(|| PrintRegion::Cells(area).reference(true))
    }

    pub(super) fn saved_chart_label_range(&self) -> String {
        (|| {
            let Content::Sheets(sheets) = &self.doc().content else {
                return None;
            };
            let chart = sheets
                .get(self.sheet)?
                .chart_for_print(self.selected_chart_print_target()?)?;
            let index = self.chart_label_series_index(chart);
            let labels = if let Some(ChartLabelTarget::Additional(id)) = self.chart_label_target {
                chart
                    .shared_axis_series
                    .iter()
                    .find(|series| series.source_id == Some(id))?
                    .series
                    .data_labels
                    .as_ref()?
            } else if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
                if index == 0 {
                    &chart.pie.labels
                } else {
                    &chart.pie.doughnut_rings.get(index - 1)?.labels
                }
            } else {
                chart.series.get(index)?.data_labels.as_ref()?
            };
            let range = labels.cell_range.as_ref()?;
            Some(format!(
                "'{}'!{}",
                range.sheet.replace('\'', "''"),
                PrintRegion::Cells(range.area).reference(true)
            ))
        })()
        .unwrap_or_default()
    }

    pub(super) fn apply_chart_label_range(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        let index = self.chart_label_series_index(chart);
        let additional_id = match self.chart_label_target {
            Some(ChartLabelTarget::Additional(id)) => Some(id),
            _ => None,
        };
        match formats::edit_chart_label_range(
            self.doc(),
            self.sheet,
            selection,
            (index, additional_id),
            &self.chart_label_range,
        ) {
            Ok(Some(doc)) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = doc;
                self.sync_chart_label_range();
                self.preview = false;
                self.status = "データラベルの参照範囲を更新しました".into();
                self.persist();
            }
            Ok(None) => self.sync_chart_label_range(),
            Err(error) => self.status = error,
        }
    }

    pub(super) fn apply_series_label(&mut self, change: SeriesLabelChange) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        let index = self.chart_label_series_index(chart);
        let additional_id = match self.chart_label_target {
            Some(ChartLabelTarget::Additional(id)) => Some(id),
            _ => None,
        };
        match formats::edit_series_label(
            self.doc(),
            self.sheet,
            selection,
            (index, additional_id),
            change,
        ) {
            Ok(Some(doc)) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = doc;
                self.preview = false;
                self.status = "データラベルを更新しました".into();
                self.persist();
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    fn sync_scatter_display_style(&mut self) {
        self.scatter_display_style = match &self.doc().content {
            Content::Sheets(sheets) => self
                .selected_chart_print_target()
                .and_then(|selection| sheets[self.sheet].chart_for_print(selection))
                .filter(|chart| chart.kind == "散布図")
                .and_then(formats::scatter_style)
                .and_then(|style| {
                    super::ui_runtime::chart_scatter_styles()
                        .iter()
                        .find_map(|(label, code)| (code == &style).then_some(label.as_str()))
                }),
            _ => None,
        };
    }

    pub(super) fn apply_scatter_display_style(&mut self, label: &str) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        if chart.kind != "散布図" {
            return;
        }
        let Some((_, code)) = super::ui_runtime::chart_scatter_styles()
            .iter()
            .find(|(name, _)| name == label)
        else {
            return;
        };
        match formats::edit_scatter_style(chart, code) {
            Ok(Some(source)) => self.commit_scatter_source(selection, source),
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    fn selected_scatter_axis_line(&self, axis: usize) -> Option<&ChartGridline> {
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let chart = sheets[self.sheet].chart_for_print(self.selected_chart_print_target()?)?;
        if !chart.supports_axis_lines() {
            return None;
        }
        if axis == 0 {
            chart.category_labels.axis_line.as_ref()
        } else {
            chart.axis_display.axis_line.as_ref()
        }
    }

    fn sync_scatter_axis_line(&mut self, axis: usize) {
        let (color, (width, dash, custom)) = self.selected_scatter_axis_line(axis).map_or_else(
            || {
                (
                    String::new(),
                    (String::new(), KEEP_MARKER_DASH, String::new()),
                )
            },
            |style| {
                (
                    style.color.map(color_text).unwrap_or_default(),
                    outline_drafts(&style.outline),
                )
            },
        );
        self.scatter_axis_line[axis] = [color, width, custom];
        self.scatter_axis_line_dash[axis] = dash;
    }

    pub(super) fn apply_scatter_axis_line(&mut self, axis: usize) {
        if axis >= 2 {
            return;
        }
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        if !sheets[self.sheet]
            .chart_for_print(selection)
            .is_some_and(Chart::supports_axis_lines)
        {
            return;
        }
        let old = self
            .selected_scatter_axis_line(axis)
            .cloned()
            .unwrap_or(ChartGridline {
                color: None,
                outline: Default::default(),
            });
        let [color, width, custom] = &self.scatter_axis_line[axis];
        let style = match marker_color(color, old.color).and_then(|color| {
            parse_outline(
                old.outline.clone(),
                width,
                self.scatter_axis_line_dash[axis],
                custom,
            )
            .map(|outline| ChartGridline { color, outline })
        }) {
            Ok(style) => style,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        if style == old {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let (line, edits) = if axis == 0 {
                (
                    &mut chart.category_labels.axis_line,
                    &mut chart.edits.scatter_x_line,
                )
            } else {
                (
                    &mut chart.axis_display.axis_line,
                    &mut chart.edits.scatter_y_line,
                )
            };
            edits[0] |= style.color != old.color;
            edits[1] |= style.outline.width_emu != old.outline.width_emu;
            edits[2] |= style.outline.preset_dash != old.outline.preset_dash
                || style.outline.custom_dash != old.outline.custom_dash;
            *line = Some(style);
        }
        self.sync_scatter_axis_line(axis);
        self.preview = false;
        self.persist();
    }

    fn sync_scatter_x_axis(&mut self) {
        self.sync_scatter_axis_line(0);
        self.sync_scatter_axis_line(1);
        let axis = match &self.doc().content {
            Content::Sheets(sheets) => self
                .selected_chart_print_target()
                .and_then(|selection| sheets[self.sheet].chart_for_print(selection))
                .filter(|chart| matches!(chart.kind.as_str(), "散布図" | "バブル"))
                .and_then(formats::scatter_x_axis),
            _ => None,
        };
        self.scatter_x_gridlines = axis.as_ref().map_or([false; 2], |axis| axis.gridlines);
        self.scatter_x_tick_marks = axis.as_ref().map_or([None; 2], |axis| axis.tick_marks);
        self.scatter_x_labels = axis
            .as_ref()
            .map_or((true, AxisLabelPosition::NextTo), |axis| axis.labels);
        self.scatter_x_crossing = axis
            .as_ref()
            .map_or_else(String::new, |axis| axis.crossing.to_string());
        self.scatter_x_format_linked = axis.as_ref().is_some_and(|axis| axis.source_linked);
        self.scatter_x_axis = axis
            .map(|axis| {
                let [min, max, log, major, minor] = [
                    axis.scale.minimum,
                    axis.scale.maximum,
                    axis.scale.log_base,
                    axis.major_unit,
                    axis.minor_unit,
                ]
                .map(|value| value.map(|value| value.to_string()).unwrap_or_default());
                [min, max, log, major, axis.number_format, minor]
            })
            .unwrap_or_default();
    }

    pub(super) fn apply_scatter_x_axis(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        if !matches!(chart.kind.as_str(), "散布図" | "バブル") {
            return;
        }
        let [
            minimum,
            maximum,
            log_base,
            major_unit,
            number_format,
            minor_unit,
        ] = &self.scatter_x_axis;
        let result = parse_chart_scale([minimum, maximum, log_base]).and_then(|scale| {
            let parse_unit = |text: &str, error: &'static str| match text.trim() {
                "" | "自動" => Ok(None),
                value => normalize_numeric_input(value)
                    .parse::<f64>()
                    .map(Some)
                    .map_err(|_| error),
            };
            let major_unit = parse_unit(major_unit, "X軸の主単位は正数か空欄で指定してください")?;
            let minor_unit = parse_unit(minor_unit, "X軸の補助単位は正数か空欄で指定してください")?;
            let number_format = if number_format.trim().is_empty() {
                "General".into()
            } else {
                number_format.clone()
            };
            formats::edit_scatter_x_axis(
                chart,
                &formats::ScatterXAxis {
                    scale,
                    crossing: parse_chart_crossing(&self.scatter_x_crossing)?,
                    major_unit,
                    minor_unit,
                    gridlines: self.scatter_x_gridlines,
                    tick_marks: self.scatter_x_tick_marks,
                    labels: self.scatter_x_labels,
                    source_linked: self.scatter_x_format_linked,
                    number_format,
                },
            )
        });
        match result {
            Ok(Some(source)) => self.commit_scatter_source(selection, source),
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn sync_scatter_series_ranges(&mut self) {
        self.bubble_size_range.clear();
        self.bubble_scale_draft.clear();
        if let Content::Sheets(sheets) = &self.doc().content
            && let Some(chart) = self
                .selected_chart_print_target()
                .and_then(|selection| sheets[self.sheet].chart_for_print(selection))
            && chart.kind == "バブル"
        {
            let [x, y, size] =
                formats::bubble_series_ranges(chart, self.chart_series_index).unwrap_or_default();
            let scale = formats::bubble_options(chart)
                .map_or_else(String::new, |(scale, _, _)| scale.to_string());
            self.scatter_series_ranges = [x, y];
            self.bubble_size_range = size;
            self.bubble_scale_draft = scale;
            return;
        }
        if let Some(index) = self.selected_group_chart()
            && let Content::Sheets(sheets) = &self.doc().content
        {
            let count = sheets[self.sheet].grouped_charts[index].chart.series.len();
            self.chart_series_index = self.chart_series_index.min(count.saturating_sub(1));
        }
        self.scatter_series_ranges = match &self.doc().content {
            Content::Sheets(sheets) => self
                .selected_chart_print_target()
                .and_then(|selection @ (index, grouped)| {
                    let sheet = &sheets[self.sheet];
                    let chart = sheet.chart_for_print(selection)?;
                    if matches!(chart.kind.as_str(), "円" | "ドーナツ") && !grouped {
                        return formats::referenced_series_ranges(chart, sheet, self.pie_edit_ring)
                            .map(|(ranges, _)| ranges);
                    }
                    if grouped && matches!(chart.kind.as_str(), "円" | "ドーナツ") {
                        if let Some((ranges, _)) =
                            formats::referenced_series_ranges(chart, sheet, self.pie_edit_ring)
                            && ranges
                                .iter()
                                .any(|formula| crate::chart_names::candidate(formula).is_some())
                        {
                            return Some(ranges);
                        }
                        let format = |source: Option<&crate::model::GroupedChartRange>| {
                            source.map_or_else(String::new, |source| {
                                let (a, b, z, d) = source.area;
                                format!(
                                    "'{}'!{}:{}",
                                    source.sheet.replace('\'', "''"),
                                    address(a, b),
                                    address(z, d)
                                )
                            })
                        };
                        let source = sheet.grouped_charts[index]
                            .series_sources
                            .get(self.pie_edit_ring)?
                            .as_ref()?;
                        return Some([
                            format(source.categories.as_ref()),
                            format(source.values.as_ref()),
                        ]);
                    }
                    if chart.kind == "散布図" {
                        formats::scatter_series_ranges(chart, self.chart_series_index)
                    } else {
                        formats::referenced_series_ranges(
                            chart,
                            &sheets[self.sheet],
                            self.chart_series_index,
                        )
                        .map(|(ranges, _)| ranges)
                    }
                })
                .unwrap_or_default(),
            _ => Default::default(),
        };
    }

    pub(super) fn apply_bubble_options(
        &mut self,
        by_area: Option<bool>,
        show_negative: Option<bool>,
    ) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        if chart.kind != "バブル" {
            return;
        }
        let Some((scale, area, negative)) = formats::bubble_options(chart) else {
            return;
        };
        let scale_only = by_area.is_none() && show_negative.is_none();
        let draft = self.bubble_scale_draft.clone();
        let scale = if scale_only {
            draft
                .trim()
                .parse::<u16>()
                .map_err(|_| "バブルの倍率は 0〜300% の整数です".to_owned())
        } else {
            Ok(scale)
        };
        let result = scale.and_then(|scale| {
            formats::edit_bubble_options(
                chart,
                scale,
                by_area.unwrap_or(area),
                show_negative.unwrap_or(negative),
            )
        });
        match result {
            Ok(Some(source)) => {
                let ranges = self.scatter_series_ranges.clone();
                let size = self.bubble_size_range.clone();
                self.commit_scatter_source(selection, source);
                self.scatter_series_ranges = ranges;
                self.bubble_size_range = size;
                if !scale_only {
                    self.bubble_scale_draft = draft;
                }
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn apply_named_chart_data_range(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let input = crate::chart_names::body(&self.chart_data_range).to_string();
        match prepare_named_chart_data_range(self.doc(), self.sheet, selection, &input) {
            Ok(Some(next)) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = next;
                self.chart_series_index = 0;
                self.pie_edit_ring = 0;
                self.pie_ring_range_input = None;
                self.pie_ring_name_input = None;
                self.sync_chart_series();
                self.chart_data_range = input;
                self.preview = false;
                self.status = if self.chart_data_range.ends_with('#') {
                    "展開範囲からグラフの全系列を更新しました"
                } else {
                    "名前付き範囲からグラフの全系列を更新しました"
                }.into();
                self.persist();
            }
            Ok(None) => {}
            Err(error) => self.status = error,
        }
    }

    pub(super) fn apply_scatter_series_ranges(&mut self) {
        let Some(selection @ (index, grouped)) = self.editable_chart_frame_selection() else {
            return;
        };
        let previous_source = self.chart_source_text(selection);
        let inputs = vec![
            self.scatter_series_ranges[0].clone(),
            self.scatter_series_ranges[1].clone(),
            self.bubble_size_range.clone(),
        ];
        let sheet_index = self.sheet;
        let bindings = self.doc_mut().chart_input_bindings(sheet_index, &inputs);
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
            self.apply_pie_references(selection, &bindings);
            self.sync_chart_source_after_series_change(selection, previous_source.as_deref());
            return;
        }
        if !matches!(chart.kind.as_str(), "散布図" | "バブル") {
            self.apply_referenced_series_ranges((index, grouped), &bindings);
            self.sync_chart_source_after_series_change(selection, previous_source.as_deref());
            return;
        }
        let mut chart = chart.clone();
        chart.named_references.extend(bindings);
        let [x, y] = &self.scatter_series_ranges;
        let result = if chart.kind == "バブル" {
            formats::edit_bubble_series_ranges(
                &chart,
                &sheets[self.sheet],
                sheets,
                self.chart_series_index,
                [x, y, &self.bubble_size_range],
            )
        } else {
            formats::edit_scatter_series_ranges(
                &chart,
                &sheets[self.sheet],
                sheets,
                self.chart_series_index,
                [x, y],
            )
        };
        let source = match result {
            Ok(Some(source)) => source,
            Ok(None) => return,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let scale_draft = (chart.kind == "バブル").then(|| self.bubble_scale_draft.clone());
        self.commit_scatter_source(selection, source);
        self.sync_chart_source_after_series_change(selection, previous_source.as_deref());
        if let Some(draft) = scale_draft {
            self.bubble_scale_draft = draft;
        }
    }

    fn chart_source_text(&self, selection: (usize, bool)) -> Option<String> {
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let chart = sheets.get(self.sheet)?.chart_for_print(selection)?;
        Some(
            named_chart_data_range(self.doc(), self.sheet, chart)
                .unwrap_or_else(|| chart.range.clone()),
        )
    }

    fn sync_chart_source_after_series_change(
        &mut self,
        selection: (usize, bool),
        previous: Option<&str>,
    ) {
        if previous == Some(self.chart_data_range.as_str())
            && let Some(source) = self.chart_source_text(selection)
        {
            self.chart_data_range = source;
        }
    }

    fn apply_pie_references(
        &mut self,
        selection @ (index, grouped): (usize, bool),
        bindings: &std::collections::BTreeMap<String, crate::chart_names::Value>,
    ) {
        let ring = self.pie_edit_ring;
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let sheet = &sheets[self.sheet];
        let Some(chart) = sheet.chart_for_print(selection) else {
            return;
        };
        if ring > chart.pie.doughnut_rings.len() {
            return;
        }
        let [categories, values] = &self.scatter_series_ranges;
        let formulas = match formats::charts::chart_series_references_with_names(
            sheet,
            sheets,
            [categories, values],
            false,
            bindings,
        ) {
            Ok(formulas) => formulas,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let old_formulas =
            formats::referenced_series_ranges(chart, sheet, ring).map(|(ranges, _)| ranges);
        let old_normalized = old_formulas.as_ref().and_then(|ranges| {
            formats::charts::chart_series_references_with_names(
                sheet,
                sheets,
                [&ranges[0], &ranges[1]],
                false,
                bindings,
            )
            .ok()
        });
        if old_normalized.as_ref() == Some(&formulas) {
            return;
        }
        // Bake pending styles, additions and ring ordering into the staged XML
        // before replacing references. No document change escapes on failure.
        let mut next = match formats::materialize_sheet_edit(self.doc()) {
            Ok(next) => next,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let Content::Sheets(prepared) = &next.content else {
            return;
        };
        let Some(chart) = prepared
            .get(self.sheet)
            .and_then(|sheet| sheet.chart_for_print(selection))
        else {
            return;
        };
        let source_xml = match formats::charts::edit_chart_series_references(chart, ring, &formulas)
        {
            Ok(source) => source,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let grouped_source = if grouped {
            let mut edited = chart.clone();
            edited.source_xml = Some(std::sync::Arc::new(source_xml.clone()));
            edited.named_references.extend(bindings.clone());
            edited.resolved_source_xml = None;
            edited.resolved_source_origin = None;
            match formats::charts::grouped_named_chart_series_sources(
                &edited,
                &prepared[self.sheet],
            )
            .into_iter()
            .nth(ring)
            .flatten()
            {
                Some(source) => Some(source),
                None => {
                    self.status = "編集する系列の参照を作成できません".into();
                    return;
                }
            }
        } else {
            None
        };
        self.checkpoint(false);
        next.dirty = true;
        self.tabs[self.active].doc = next;
        let sheet = self.sheet;
        if let Content::Sheets(sheets) = &mut self.doc_mut().content {
            let chart = if grouped {
                let member = &mut sheets[sheet].grouped_charts[index];
                if member.series_sources.len() <= ring {
                    member.series_sources.resize_with(ring + 1, || None);
                }
                member.series_sources[ring] = grouped_source;
                &mut member.chart
            } else {
                &mut sheets[sheet].charts[index]
            };
            chart.source_xml = Some(std::sync::Arc::new(source_xml));
            chart.edits.restore_source = true;
            chart.edits.pie_ring_ranges.remove(&ring);
            if ring == 0 {
                chart.range.clear();
                chart.edits.range = false;
            } else {
                chart.pie.doughnut_rings[ring - 1].range = None;
            }
        }
        self.doc_mut().recalculate();
        self.pie_ring_range_input = None;
        self.sync_scatter_series_ranges();
        self.preview = false;
        self.persist();
    }

    fn apply_referenced_series_ranges(
        &mut self,
        selection @ (chart_index, grouped): (usize, bool),
        bindings: &std::collections::BTreeMap<String, crate::chart_names::Value>,
    ) {
        let sheet_index = self.sheet;
        let index = self.chart_series_index;
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let sheet = &sheets[sheet_index];
        let Some(chart) = sheet.chart_for_print(selection) else {
            return;
        };
        if index >= chart.series.len() && self.current_chart_series().is_none() {
            self.status = "編集する系列がありません".into();
            return;
        }
        let Some((current, hierarchical)) = formats::referenced_series_ranges(chart, sheet, index)
        else {
            self.status = "この系列の項目・値の参照を取得できません".into();
            return;
        };
        let validate = |[categories, values]: &[String; 2]| {
            let automatic = categories.trim().is_empty()
                && (current[0].is_empty()
                    || (!hierarchical
                        && formats::charts::can_use_automatic_categories(chart, index)));
            let mut ranges = formats::charts::chart_series_references_with_names(
                sheet,
                sheets,
                [if automatic { values } else { categories }, values],
                hierarchical,
                bindings,
            )?;
            if automatic {
                ranges[0].clear();
            }
            Ok::<_, String>(ranges)
        };
        let ranges = match validate(&self.scatter_series_ranges) {
            Ok(ranges) => ranges,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        if validate(&current).ok().as_ref() == Some(&ranges) {
            return;
        }
        let grouped_edit = if grouped {
            let mut next = chart.clone();
            next.named_references.extend(bindings.clone());
            set_independent_series_ranges(&mut next, index, ranges.clone());
            let Some(source) = formats::workbook_chart_series_sources(&next, sheet)
                .into_iter()
                .nth(index)
                .flatten()
            else {
                self.status = "編集する系列の参照を作成できません".into();
                return;
            };
            Some((next, source))
        } else {
            None
        };
        let prepared = if !grouped
            && self
                .current_chart_series()
                .is_some_and(|series| series.range.is_some())
        {
            match formats::materialize_sheet_edit(self.doc()) {
                Ok(mut doc) => {
                    if !matches!(&doc.content, Content::Sheets(sheets)
                        if sheets.get(sheet_index).and_then(|sheet| sheet.charts.get(chart_index))
                            .is_some_and(|chart| index < chart.series.len()))
                    {
                        self.status = "編集する系列の参照を作成できません".into();
                        return;
                    }
                    doc.dirty = true;
                    Some(doc)
                }
                Err(error) => {
                    self.status = error;
                    return;
                }
            }
        } else {
            None
        };
        self.checkpoint(false);
        if let Some(doc) = prepared {
            self.tabs[self.active].doc = doc;
        }
        if let Some((chart, source)) = grouped_edit {
            if let Content::Sheets(sheets) = &mut self.doc_mut().content {
                let member = &mut sheets[sheet_index].grouped_charts[chart_index];
                member.chart = chart;
                if member.series_sources.len() <= index {
                    member.series_sources.resize_with(index + 1, || None);
                }
                member.series_sources[index] = Some(source);
            }
        } else if let Some(chart) = self.chart_frame_mut(selection) {
            set_independent_series_ranges(chart, index, ranges);
        }
        self.doc_mut().recalculate();
        self.sync_chart_series();
        self.preview = false;
        self.status = "系列の項目と値の参照範囲を更新しました".into();
        self.persist();
    }

    fn commit_scatter_source(&mut self, selection: (usize, bool), source: Vec<u8>) {
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            chart.source_xml = Some(std::sync::Arc::new(source));
            chart.edits.restore_source = true;
        }
        self.doc_mut().recalculate();
        self.sync_scatter_series_ranges();
        self.sync_scatter_display_style();
        self.sync_scatter_x_axis();
        self.preview = false;
        self.persist();
    }
    fn scatter_point_index(&self) -> Option<u32> {
        self.scatter_point
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|point| (1..=10_000).contains(point))
            .map(|point| point - 1)
    }

    pub(super) fn sync_scatter_point_marker(&mut self) {
        let point = self
            .scatter_point_index()
            .and_then(|point| self.current_chart_series()?.point_markers.remove(&point))
            .unwrap_or_default();
        self.scatter_point_paint =
            [point.fill, point.stroke].map(|color| color.map(color_text).unwrap_or_default());
        let (width, dash, custom) = outline_drafts(&point.outline);
        self.scatter_point_width = width;
        self.scatter_point_dash =
            if point.outline.preset_dash.is_none() && point.outline.custom_dash.is_none() {
                "系列に従う"
            } else {
                dash
            };
        self.scatter_point_custom_dash = custom;
        self.scatter_point_size = point.size.map(|size| size.to_string()).unwrap_or_default();
        self.scatter_point_shape = match point.symbol.as_deref() {
            None => "系列に従う",
            Some(symbol) => MARKER_SHAPES
                .iter()
                .find(|entry| entry.1 == symbol)
                .map_or(KEEP_MARKER, |entry| entry.0),
        };
    }

    pub(super) fn apply_scatter_point_marker(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet]
            .chart_for_print(selection)
            .filter(|chart| chart.kind == "散布図")
        else {
            return;
        };
        let series_index = self.chart_series_index;
        let Some(series) = chart.series.get(series_index) else {
            return;
        };
        let Some(point) = self.scatter_point_index().filter(|&point| {
            formats::scatter_chart_data(chart, sheets)
                .and_then(|data| data.points.get(series_index).map(Vec::len))
                .is_some_and(|len| (point as usize) < len)
        }) else {
            self.status = "系列内のデータ点番号を入力してください".into();
            return;
        };
        let old = series
            .point_markers
            .get(&point)
            .cloned()
            .unwrap_or_default();
        let mut style = old.clone();
        if self.scatter_point_shape == "系列に従う" {
            style.symbol = None;
        } else if let Some(&(_, symbol)) = MARKER_SHAPES
            .iter()
            .find(|&&(label, symbol)| label == self.scatter_point_shape && !symbol.is_empty())
        {
            style.symbol = Some(symbol.into());
        }
        let size = self.scatter_point_size.trim();
        style.size = if size.is_empty() {
            None
        } else if let Ok(size @ 2..=72) = size.parse() {
            Some(size)
        } else {
            self.status = "マーカーのサイズは2〜72または空欄で指定してください".into();
            return;
        };
        let [fill, stroke] = &self.scatter_point_paint;
        let paint = marker_color(fill, old.fill)
            .and_then(|fill| marker_color(stroke, old.stroke).map(|stroke| (fill, stroke)));
        match paint {
            Ok((fill, stroke)) => {
                style.fill = fill;
                style.stroke = stroke;
            }
            Err(error) => {
                self.status = error;
                return;
            }
        }
        if self.scatter_point_dash == "系列に従う" {
            style.outline.preset_dash = None;
            style.outline.custom_dash = None;
        }
        style.outline = match parse_outline(
            style.outline,
            &self.scatter_point_width,
            self.scatter_point_dash,
            &self.scatter_point_custom_dash,
        ) {
            Ok(outline) => outline,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        if style == old {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let edits = chart.edits.series.entry(series_index).or_default();
            if style.symbol != old.symbol || style.size != old.size {
                let geometry = edits.scatter_point_markers.entry(point).or_default();
                geometry[0] |= style.symbol != old.symbol;
                geometry[1] |= style.size != old.size;
            }
            if style.fill != old.fill || style.stroke != old.stroke {
                let paint = edits.scatter_point_paint.entry(point).or_default();
                paint[0] |= style.fill != old.fill;
                paint[1] |= style.stroke != old.stroke;
            }
            let width_changed = style.outline.width_emu != old.outline.width_emu;
            let dash_changed = style.outline.preset_dash != old.outline.preset_dash
                || style.outline.custom_dash != old.outline.custom_dash;
            if width_changed || dash_changed {
                let outline = edits.scatter_point_outline.entry(point).or_default();
                outline[0] |= width_changed;
                outline[1] |= dash_changed;
            }
            let markers = &mut chart.series[series_index].point_markers;
            if style == ChartPointMarker::default() {
                markers.remove(&point);
            } else {
                markers.insert(point, style);
            }
        }
        self.preview = false;
        self.persist();
    }

    fn bar_point_index(&self) -> Option<u32> {
        self.chart_bar_point_index
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|point| (1..=10_000).contains(point))
            .map(|point| point - 1)
    }

    pub(super) fn sync_bar_point_fill(&mut self) {
        self.chart_bar_point_color.clear();
        self.chart_bar_point_gradient = Default::default();
        self.chart_bar_point_outline = Default::default();
        self.chart_bar_point_dash = INHERIT_POINT_DASH;
        if let Some(index) = self.bar_point_index()
            && let Some(series) = self.current_chart_series()
        {
            self.chart_bar_point_color = series
                .point_fills
                .get(&index)
                .copied()
                .map(color_text)
                .unwrap_or_default();
            if let Some(gradient) = series.point_gradients.get(&index) {
                self.chart_bar_point_gradient = [
                    series_gradient_stops_text(gradient),
                    gradient
                        .linear_angle()
                        .map(|angle| angle.to_string())
                        .unwrap_or_default(),
                    series_gradient_center_text(gradient),
                ];
            }
            if let Some(style) = series.point_outlines.get(&index) {
                let (width, dash, custom) = outline_drafts(&style.outline);
                self.chart_bar_point_outline = [
                    style.color.map(color_text).unwrap_or_default(),
                    width,
                    custom,
                ];
                self.chart_bar_point_dash =
                    if dash == KEEP_MARKER_DASH && style.outline.preset_dash.is_none() {
                        INHERIT_POINT_DASH
                    } else {
                        dash
                    };
            }
        }
    }

    pub(super) fn apply_bar_point_fill(&mut self) {
        let Some(selection @ (chart_index, grouped)) = self.editable_chart_frame_selection() else {
            return;
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[self.sheet].chart_for_print(selection) else {
            return;
        };
        if !matches!(chart.kind.as_str(), "棒" | "横棒" | "バブル") {
            return;
        }
        let Some(mut series) = self.current_chart_series() else {
            return;
        };
        let series_index = self.chart_series_index;
        let source = grouped
            .then(|| &sheets[self.sheet].grouped_charts[chart_index])
            .and_then(|member| member.series_sources.get(series_index)?.as_ref());
        let count = (chart.kind == "バブル")
            .then(|| formats::scatter_chart_data(chart, sheets))
            .flatten()
            .and_then(|data| u32::try_from(data.points.get(series_index)?.len()).ok())
            .or_else(|| {
                source.and_then(|source| {
                    source
                        .values
                        .as_ref()
                        .map(|reference| {
                            let (row, col, last_row, last_col) = reference.area;
                            (last_row - row).max(last_col - col) + 1
                        })
                        .or_else(|| source.literal_values.as_ref().map(|values| values.count))
                })
            })
            .or_else(|| {
                series
                    .range
                    .as_deref()
                    .and_then(range)
                    .map(|(first, _, last, _)| last - first + 1)
            });
        let Some(index) = self
            .bar_point_index()
            .filter(|index| count.is_some_and(|count| *index < count))
        else {
            self.status = "データ点の番号は系列範囲内の1から始まる整数で指定してください".into();
            return;
        };
        let previous = series.point_fills.get(&index).copied();
        let prior_gradient = series.point_gradients.get(&index);
        let [stops, angle, center] = &self.chart_bar_point_gradient;
        let parsed =
            parse_series_gradient(stops, angle, center, prior_gradient).and_then(|gradient| {
                if gradient.is_some() {
                    Ok((None, gradient))
                } else {
                    marker_color(&self.chart_bar_point_color, previous).map(|color| (color, None))
                }
            });
        let (color, gradient) = match parsed {
            Ok(paint) => paint,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let fill_changed = previous != color || prior_gradient != gradient.as_ref();
        let prior = series.point_outlines.get(&index);
        let original = prior.map(|style| style.outline.clone()).unwrap_or_default();
        let prior_color = prior.and_then(|style| style.color);
        let [stroke, width, custom] = &self.chart_bar_point_outline;
        let mut outline =
            match parse_outline(original.clone(), width, self.chart_bar_point_dash, custom) {
                Ok(outline) => outline,
                Err(error) => {
                    self.status = error;
                    return;
                }
            };
        if self.chart_bar_point_dash == INHERIT_POINT_DASH {
            outline.preset_dash = None;
            outline.custom_dash = None;
        }
        let stroke = match marker_color(stroke, prior_color) {
            Ok(stroke) => stroke,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let outline_edits = [
            stroke != prior_color,
            outline.width_emu != original.width_emu,
            outline.preset_dash != original.preset_dash
                || outline.custom_dash != original.custom_dash,
        ];
        if !fill_changed && !outline_edits.contains(&true) {
            return;
        }
        if outline_edits.contains(&true) {
            if stroke.is_some() || outline != ChartMarkerOutline::default() {
                series.point_outlines.insert(
                    index,
                    ChartGridline {
                        color: stroke,
                        outline,
                    },
                );
            } else {
                series.point_outlines.remove(&index);
            }
        }
        if let Some(color) = color {
            series.point_fills.insert(index, color);
        } else {
            series.point_fills.remove(&index);
        }
        if let Some(gradient) = gradient {
            series.point_gradients.insert(index, gradient);
        } else {
            series.point_gradients.remove(&index);
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            if chart.series.is_empty() {
                chart.series.push(series);
            } else {
                chart.series[series_index] = series;
            }
            let edits = chart.edits.series.entry(series_index).or_default();
            if fill_changed {
                edits.point_fills.insert(index);
            }
            if outline_edits.contains(&true) {
                for (flag, changed) in edits
                    .point_outline_edits
                    .entry(index)
                    .or_default()
                    .iter_mut()
                    .zip(outline_edits)
                {
                    *flag |= changed;
                }
            }
        }
        self.sync_bar_point_fill();
        self.preview = false;
        self.persist();
    }
    fn line_overlay_style(&self, drop: bool) -> Option<&ChartGridline> {
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let chart = sheets
            .get(self.sheet)?
            .chart_for_print(self.selected_chart_print_target()?)?;
        if chart.kind != "折れ線" && !(drop && chart.kind == "面") {
            return None;
        }
        if drop {
            chart.drop_lines.as_ref()
        } else {
            chart.high_low_lines.as_ref()
        }
    }

    pub(super) fn sync_line_overlay_style(&mut self, drop: bool) {
        let (color, (width, dash, custom)) = self.line_overlay_style(drop).map_or_else(
            || {
                (
                    String::new(),
                    (String::new(), KEEP_MARKER_DASH, String::new()),
                )
            },
            |style| {
                (
                    style.color.map(color_text).unwrap_or_default(),
                    outline_drafts(&style.outline),
                )
            },
        );
        self.chart_overlay_dashes[usize::from(drop)] = dash;
        self.chart_overlay_custom_dashes[usize::from(drop)] = custom;
        if drop {
            self.chart_drop_line_color = color;
            self.chart_drop_line_width = width;
        } else {
            self.chart_high_low_color = color;
            self.chart_high_low_width = width;
        }
    }

    pub(super) fn apply_line_overlay_style(&mut self, drop: bool) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Some(style) = self.line_overlay_style(drop) else {
            return;
        };
        let (color_draft, width_draft) = if drop {
            (&self.chart_drop_line_color, &self.chart_drop_line_width)
        } else {
            (&self.chart_high_low_color, &self.chart_high_low_width)
        };
        let slot = usize::from(drop);
        let parsed = marker_color(color_draft, style.color).and_then(|color| {
            parse_outline(
                style.outline.clone(),
                width_draft,
                self.chart_overlay_dashes[slot],
                &self.chart_overlay_custom_dashes[slot],
            )
            .map(|outline| (color, outline))
        });
        let (color, outline) = match parsed {
            Ok(value) => value,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let color_changed = style.color != color;
        let width_changed = style.outline.width_emu != outline.width_emu;
        let dash_changed = style.outline.preset_dash != outline.preset_dash
            || style.outline.custom_dash != outline.custom_dash;
        if !color_changed && !width_changed && !dash_changed {
            return;
        }
        self.checkpoint(false);
        if let Some(chart) = self.chart_frame_mut(selection) {
            let style = if drop {
                &mut chart.drop_lines
            } else {
                &mut chart.high_low_lines
            };
            let style = style.as_mut().unwrap();
            style.color = color;
            style.outline = outline;
            if drop {
                chart.edits.drop_line_color |= color_changed;
                chart.edits.drop_line_width |= width_changed;
                chart.edits.drop_line_dash |= dash_changed;
            } else {
                chart.edits.high_low_color |= color_changed;
                chart.edits.high_low_width |= width_changed;
                chart.edits.high_low_dash |= dash_changed;
            }
        }
        self.sync_line_overlay_style(drop);
        self.preview = false;
        self.persist();
    }

    pub(super) fn select_chart_trendline(&mut self, index: Option<usize>) {
        self.chart_trendline = index
            .and_then(|index| {
                let series = self.current_chart_series()?;
                Some(TrendlineDraft::new(
                    Some(index),
                    series.trendlines.get(index)?,
                ))
            })
            .unwrap_or_default();
    }

    pub(super) fn apply_chart_trendline(&mut self, remove: bool) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        if !matches!(&self.doc().content, Content::Sheets(sheets) if
            sheets[self.sheet].chart_for_print(selection).is_some_and(chart_supports_trendlines))
        {
            return;
        }
        let Some(mut series) = self.current_chart_series() else {
            return;
        };
        let selected = self.chart_trendline.index;
        let previous = selected.and_then(|index| series.trendlines.get(index));
        if selected.is_some() && previous.is_none() {
            self.select_chart_trendline(None);
            return;
        }
        let (next, edit) = if remove {
            let Some(index) = selected else { return };
            series.trendlines.remove(index);
            (None, ChartTrendlineEdit::Remove(index))
        } else {
            let value = match self.chart_trendline.parse(previous) {
                Ok(value) => value,
                Err(error) => {
                    self.status = error;
                    return;
                }
            };
            if previous == Some(&value) {
                return;
            }
            if let Some(index) = selected {
                let old_line = previous.and_then(|line| line.line.as_ref());
                let label_layout_changed =
                    previous.is_some_and(|line| line.label_layout != value.label_layout);
                let label_number_format_changed = previous
                    .is_some_and(|line| line.label_number_format != value.label_number_format);
                let new_line = value.line.as_ref();
                let old_outline = old_line.map(|line| &line.outline);
                let new_outline = new_line.map(|line| &line.outline);
                let line_changed = [
                    old_line.and_then(|line| line.color) != new_line.and_then(|line| line.color),
                    old_outline.and_then(|line| line.width_emu)
                        != new_outline.and_then(|line| line.width_emu),
                    old_outline.and_then(|line| line.preset_dash.as_ref())
                        != new_outline.and_then(|line| line.preset_dash.as_ref())
                        || old_outline.and_then(|line| line.custom_dash.as_ref())
                            != new_outline.and_then(|line| line.custom_dash.as_ref()),
                ];
                series.trendlines[index] = value.clone();
                (
                    Some(index),
                    ChartTrendlineEdit::Replace {
                        index,
                        value,
                        line_changed,
                        label_layout_changed,
                        label_number_format_changed,
                    },
                )
            } else {
                let index = series.trendlines.len();
                series.trendlines.push(value.clone());
                (Some(index), ChartTrendlineEdit::Add(value))
            }
        };
        self.checkpoint(false);
        let index = self.chart_series_index;
        let Some(chart) = self.chart_frame_mut(selection) else {
            return;
        };
        if chart.series.is_empty() {
            chart.series.push(series);
        } else {
            chart.series[index].trendlines = series.trendlines;
        }
        if chart.source_part.is_some() {
            chart
                .edits
                .series
                .entry(index)
                .or_default()
                .trendlines
                .push(edit);
        }
        self.select_chart_trendline(next);
        self.preview = false;
        self.status = if remove {
            "近似曲線を削除しました"
        } else {
            "近似曲線を更新しました"
        }
        .into();
        self.persist();
    }

    pub(super) fn apply_chart_series(&mut self) {
        let Some(selection) = self.editable_chart_frame_selection() else {
            return;
        };
        let Some(old) = self.current_chart_series() else {
            return;
        };
        let parsed = (|| -> crate::Result<ChartSeries> {
            let mut marker = old.marker.clone();
            let Content::Sheets(sheets) = &self.doc().content else {
                unreachable!()
            };
            let chart = sheets[self.sheet].chart_for_print(selection).unwrap();
            let kind = chart.kind.as_str();
            let line_chart = matches!(kind, "折れ線" | "散布図");
            let radar_line = kind == "レーダー" && chart.radar_style != RadarStyle::Filled;
            let filled_series = matches!(kind, "面" | "棒" | "横棒" | "バブル")
                || kind == "レーダー" && chart.radar_style == RadarStyle::Filled;
            if (line_chart || radar_line)
                && let Some(&(_, symbol)) = MARKER_SHAPES.iter().find(|&&(label, symbol)| {
                    label == self.chart_marker_choice && !symbol.is_empty()
                })
            {
                let size = if symbol == "none" {
                    marker.as_ref().map_or(5, |m| m.size)
                } else {
                    self.chart_marker_size
                        .trim()
                        .parse()
                        .ok()
                        .filter(|n| (2..=72).contains(n))
                        .ok_or("マーカーのサイズは2〜72ptの整数を指定してください")?
                };
                let mut outline = marker
                    .as_ref()
                    .map(|m| m.outline.clone())
                    .unwrap_or_default();
                if symbol != "none" {
                    outline = parse_outline(
                        outline,
                        &self.chart_marker_width,
                        self.chart_marker_dash,
                        &self.chart_marker_custom_dash,
                    )?;
                }
                marker = Some(ChartMarker {
                    outline,
                    symbol: symbol.into(),
                    size,
                    fill: if symbol == "none" {
                        marker.as_ref().and_then(|m| m.fill)
                    } else {
                        marker_color(
                            &self.chart_marker_fill,
                            marker.as_ref().and_then(|m| m.fill),
                        )?
                    },
                    stroke: if symbol == "none" {
                        marker.as_ref().and_then(|m| m.stroke)
                    } else {
                        marker_color(
                            &self.chart_marker_stroke,
                            marker.as_ref().and_then(|m| m.stroke),
                        )?
                    },
                });
            }
            let name = self.chart_series_name.clone();
            if name
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                return Err("系列名に制御文字は使えません".into());
            }
            let name_cell = if self.chart_series_name_cell.trim().is_empty() {
                None
            } else if selection.1 || self.chart_series_name_cell.contains('!') {
                if old.name_cell.as_deref() == Some(self.chart_series_name_cell.trim()) {
                    old.name_cell.clone()
                } else {
                    Some(
                        formats::chart_cell_link(
                            &self.chart_series_name_cell,
                            &sheets[self.sheet],
                            sheets,
                        )?
                        .0,
                    )
                }
            } else {
                let (a, b, z, d) = range(self.chart_series_name_cell.trim())
                    .ok_or("系列名の参照を B1 の形式で入力してください")?;
                if (a, b) != (z, d) {
                    return Err("系列名の参照は1セルです".into());
                }
                Some(address(a, b))
            };
            let data = if selection.1 || kind == "散布図" {
                old.range.clone()
            } else if old.range.is_none() {
                if !self.chart_series_range.trim().is_empty() {
                    return Err("未対応の系列配置・参照は範囲編集できません".into());
                }
                None
            } else {
                let (a, b, z, d) = range(self.chart_series_range.trim())
                    .ok_or("系列範囲を A2:C5 の形式で入力してください")?;
                if z - a >= 10000 {
                    return Err("系列範囲は10000行以内です".into());
                }
                Some(format!("{}:{}", address(a, b), address(z, d)))
            };
            let color = series_color(&self.chart_series_color)?;
            let fill_outline = if filled_series {
                let prior = old.fill_outline.as_ref();
                let color = marker_color(
                    &self.chart_series_outline_color,
                    prior.and_then(|style| style.color),
                )?;
                let outline = parse_outline(
                    prior.map(|style| style.outline.clone()).unwrap_or_default(),
                    &self.chart_line_width,
                    self.chart_line_dash,
                    &self.chart_line_custom_dash,
                )?;
                (prior.is_some() || color.is_some() || outline != ChartMarkerOutline::default())
                    .then_some(ChartGridline { color, outline })
            } else {
                old.fill_outline.clone()
            };
            let parse_error = |axis: usize, enabled, prior: &Option<ChartErrorBars>| {
                let draft = &self.chart_error_bars[axis];
                if enabled && draft.changed {
                    draft.parse(prior.as_ref(), &sheets[self.sheet], sheets)
                } else {
                    Ok(prior.clone())
                }
            };
            let paired = matches!(kind, "散布図" | "バブル");
            Ok(ChartSeries {
                data_labels: old.data_labels.clone(),
                x_error_bars: parse_error(1, paired, &old.x_error_bars)?,
                error_bars: parse_error(
                    0,
                    paired
                        || (matches!(kind, "折れ線" | "棒" | "横棒" | "面")
                            && chart.grouping == BarGrouping::Clustered),
                    &old.error_bars,
                )?,
                fill_outline,
                fill_gradient: if filled_series {
                    parse_series_gradient(
                        &self.chart_series_gradient_stops,
                        &self.chart_series_gradient_angle,
                        &self.chart_series_gradient_center,
                        old.fill_gradient.as_ref(),
                    )?
                } else {
                    old.fill_gradient.clone()
                },
                trendlines: old.trendlines.clone(),
                smooth: if line_chart && self.chart_series_smooth != old.smooth.unwrap_or(false) {
                    Some(self.chart_series_smooth)
                } else {
                    old.smooth
                },
                line_style: if line_chart || radar_line {
                    parse_outline(
                        old.line_style.clone(),
                        &self.chart_line_width,
                        self.chart_line_dash,
                        &self.chart_line_custom_dash,
                    )?
                } else {
                    old.line_style.clone()
                },
                marker,
                point_markers: old.point_markers.clone(),
                point_fills: old.point_fills.clone(),
                point_gradients: old.point_gradients.clone(),
                point_outlines: old.point_outlines.clone(),
                negative_fill: if matches!(kind, "棒" | "横棒") {
                    marker_color(&self.chart_series_negative_fill, old.negative_fill)?
                } else {
                    old.negative_fill
                },
                name,
                name_cell,
                range: data,
                color,
            })
        })();
        let next = match parsed {
            Ok(meta) => meta,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        if next == old {
            return;
        }
        let range_changed = old.range != next.range;
        self.checkpoint(false);
        let si = self.sheet;
        let index = self.chart_series_index;
        if let Some(chart) = self.chart_frame_mut(selection) {
            if chart.series.is_empty() {
                chart.series.push(old.clone());
            }
            let edits = chart.edits.series.entry(index).or_default();
            edits.name |= old.name != next.name || old.name_cell != next.name_cell;
            edits.range |= range_changed;
            edits.color |= old.color != next.color || old.fill_gradient != next.fill_gradient;
            edits.negative_fill |= old.negative_fill != next.negative_fill;
            edits.smooth |= old.smooth != next.smooth;
            edits.error_bars |= old.error_bars != next.error_bars;
            edits.x_error_bars |= old.x_error_bars != next.x_error_bars;
            edits.line_width |= old.line_style.width_emu != next.line_style.width_emu;
            edits.line_dash |= old.line_style.preset_dash != next.line_style.preset_dash
                || old.line_style.custom_dash != next.line_style.custom_dash;
            if let Some(style) = &next.fill_outline {
                let prior = old.fill_outline.as_ref();
                edits.fill_outline_color |= prior.and_then(|style| style.color) != style.color;
                let prior = prior.map(|style| &style.outline);
                edits.line_width |=
                    prior.and_then(|outline| outline.width_emu) != style.outline.width_emu;
                edits.line_dash |= prior.and_then(|outline| outline.preset_dash.as_ref())
                    != style.outline.preset_dash.as_ref()
                    || prior.and_then(|outline| outline.custom_dash.as_ref())
                        != style.outline.custom_dash.as_ref();
            }
            if let Some(marker) = &next.marker {
                let prior = old.marker.as_ref();
                edits.marker |= prior
                    .is_none_or(|p| (p.symbol.as_str(), p.size) != (&marker.symbol, marker.size));
                edits.marker_fill |= prior.and_then(|p| p.fill) != marker.fill;
                edits.marker_stroke |= prior.and_then(|p| p.stroke) != marker.stroke;
                edits.marker_width |=
                    prior.and_then(|p| p.outline.width_emu) != marker.outline.width_emu;
                edits.marker_dash |= prior.and_then(|p| p.outline.preset_dash.as_ref())
                    != marker.outline.preset_dash.as_ref()
                    || prior.and_then(|p| p.outline.custom_dash.as_ref())
                        != marker.outline.custom_dash.as_ref();
            }
            if range_changed
                && index == 0
                && let Some(data) = &next.range
            {
                chart.range = data.clone();
            }
            chart.series[index] = next;
        }
        self.sync_chart_series();
        if range_changed
            && !selection.1
            && let Content::Sheets(ss) = &self.doc().content
        {
            self.chart_data_range = ss[si].charts[selection.0].range.clone();
        }
        self.preview = false;
        self.status = "選択した系列を更新しました".into();
        self.persist();
    }
}

/// Recover the user's rectangle from our hidden column names. Requiring every
/// category/value pair to agree prevents showing a stale rectangle after an
/// individual series is edited, moved, added or removed.
pub(super) fn named_chart_data_range(
    doc: &Document,
    owner: usize,
    chart: &Chart,
) -> Option<String> {
    let Content::Sheets(sheets) = &doc.content else {
        return None;
    };
    let sheet = sheets.get(owner)?;
    let count = chart_data_series_count(chart);
    if count == 0 {
        return None;
    }
    let entries = crate::defined_names::list(doc).ok()?;
    let operand = |reference: &str, column: usize| -> Option<String> {
        let (qualifier, name) = crate::chart_names::candidate(reference)?;
        if !name.starts_with("_wxele_chart_")
            || !qualifier
                .as_deref()
                .is_some_and(|name| sheet_names_match(name, &sheet.name))
        {
            return None;
        }
        let entry = entries.iter().find(|entry| {
            entry.hidden
                && entry.key.scope == Some(owner)
                && entry.key.name.eq_ignore_ascii_case(&name)
        })?;
        let expression = entry
            .formula
            .as_deref()?
            .strip_prefix("INDEX(")?
            .strip_suffix(')')?;
        let (left, index) = expression.rsplit_once(',')?;
        let (input, row) = left.rsplit_once(',')?;
        if row.trim() != "0" || index.trim().parse::<usize>().ok()? != column {
            return None;
        }
        if let Some(((row, col), _)) = formats::xlsx::spill_anchor(input, &sheet.name) {
            return Some(format!("{}#", address(row, col)));
        }
        Some(input.to_owned())
    };
    let mut result = None;
    let combination = formats::charts::combination_data_references(chart).ok()?;
    for index in 0..count {
        let references = if let Some(series) = &combination {
            let [categories, values] = series.get(index)?.clone();
            vec![(categories, 1), (values, index + 2)]
        } else if chart.kind == "バブル" {
            let [x, y, size] = formats::bubble_series_ranges(chart, index)?;
            vec![(x, 1), (y, index * 2 + 2), (size, index * 2 + 3)]
        } else {
            let (references, hierarchical) = if chart.kind == "散布図" {
                (formats::scatter_series_ranges(chart, index)?, false)
            } else {
                formats::referenced_series_ranges(chart, sheet, index)?
            };
            if hierarchical {
                return None;
            }
            let [categories, values] = references;
            vec![(categories, 1), (values, index + 2)]
        };
        for (reference, column) in references {
            let input = operand(&reference, column)?;
            if result.as_ref().is_some_and(|prior| prior != &input) {
                return None;
            }
            result = Some(input);
        }
    }
    result
}

pub(super) fn chart_data_series_count(chart: &Chart) -> usize {
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        1 + chart.pie.doughnut_rings.len()
    } else {
        chart.series.len() + chart.shared_axis_series.len()
    }
}

fn prepare_named_chart_data_range(
    doc: &Document,
    owner: usize,
    selection: (usize, bool),
    input: &str,
) -> crate::Result<Option<Document>> {
    let Content::Sheets(sheets) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    let chart = sheets
        .get(owner)
        .and_then(|sheet| sheet.chart_for_print(selection))
        .ok_or("編集するグラフがありません")?;
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if !matches!(
        chart.kind.as_str(),
        "棒" | "横棒" | "折れ線" | "面" | "レーダー" | "散布図" | "バブル" | "円" | "ドーナツ"
    ) {
        return Err("この種類のグラフの全体範囲指定は未対応です".into());
    }
    let mut next = doc.clone();
    let (_, area) = crate::defined_names::chart_rectangle(&mut next, owner, input)?;
    let columns = area.3 - area.1 + 1;
    let bubble = chart.kind == "バブル";
    if chart.kind == "円" && columns != 2 {
        return Err("円グラフには項目列と値列一つの2列を指定してください".into());
    }
    let count = if bubble {
        if !(3..=129).contains(&columns) || columns % 2 == 0 {
            return Err("X列一つと、Y・サイズの組を1〜64組含む範囲を指定してください".into());
        }
        (columns - 1) / 2
    } else {
        if !(2..=65).contains(&columns) {
            return Err(if chart.kind == "散布図" {
                "X列一つとY列1〜64個を含む範囲を指定してください"
            } else {
                "項目列一つと値列1〜64個を含む範囲を指定してください"
            }
            .into());
        }
        columns - 1
    } as usize;
    if chart_data_series_count(chart) == count
        && named_chart_data_range(doc, owner, chart).as_deref() == Some(input)
    {
        return Ok(None);
    }
    // Reused names do not materialize the document. Bake pending series order,
    // additions and formatting before building an order against source XML.
    next = formats::materialize_sheet_edit(&next)?;
    let references = crate::defined_names::project_chart_columns(&mut next, owner, input)?;
    let bindings = next.chart_input_bindings(owner, &references);
    let Content::Sheets(sheets) = &next.content else {
        unreachable!()
    };
    let sheet = &sheets[owner];
    let mut chart = sheet
        .chart_for_print(selection)
        .ok_or("編集するグラフがありません")?
        .clone();
    chart.named_references.extend(bindings);
    if let Some(source) =
        formats::charts::edit_combination_data_columns(&chart, sheet, &references)?
    {
        return reload_chart_data_source(next, &chart, source).map(Some);
    }
    if matches!(chart.kind.as_str(), "円" | "ドーナツ") {
        let source = formats::charts::edit_pie_data_columns(
            &chart,
            sheet,
            sheets,
            &references,
            next.package.as_deref(),
        )?;
        return reload_chart_data_source(next, &chart, source).map(Some);
    }
    let scatter = chart.kind == "散布図";
    let old_count = chart.series.len();
    if old_count == 0 {
        return Err("元の系列がありません".into());
    }
    chart.series.truncate(count);
    while chart.series.len() < count {
        let index = chart.series.len();
        let [r, g, b] = CHART_COLORS[index % CHART_COLORS.len()];
        chart.series.push(ChartSeries {
            data_labels: None,
            error_bars: None,
            x_error_bars: None,
            trendlines: Vec::new(),
            smooth: None,
            line_style: Default::default(),
            fill_outline: None,
            fill_gradient: None,
            marker: None,
            point_markers: Default::default(),
            point_fills: Default::default(),
            point_gradients: Default::default(),
            point_outlines: Default::default(),
            negative_fill: None,
            name_cell: None,
            name: format!("系列{}", index + 1),
            // Temporary valid references for the existing series constructor.
            // All are replaced with the projected names before committing.
            range: Some("A1:B1".into()),
            color: [r, g, b, 255],
        });
    }
    {
        // Validate the primary group even when the series count stays the same;
        // combined charts must not silently retain unrelated extra series.
        let order: Vec<_> = (0..count)
            .map(|index| (index < old_count).then_some(index))
            .collect();
        chart.source_xml = Some(std::sync::Arc::new(
            formats::charts::edit_chart_series_order(&chart, sheet, &order, scatter.then_some(0))?,
        ));
    }
    for index in 0..count {
        if bubble {
            if let Some(source) = formats::edit_bubble_series_ranges(
                &chart,
                sheet,
                sheets,
                index,
                [
                    &references[0],
                    &references[index * 2 + 1],
                    &references[index * 2 + 2],
                ],
            )? {
                chart.source_xml = Some(std::sync::Arc::new(source));
            }
        } else if scatter {
            if let Some(source) = formats::edit_scatter_series_ranges(
                &chart,
                sheet,
                sheets,
                index,
                [&references[0], &references[index + 1]],
            )? {
                chart.source_xml = Some(std::sync::Arc::new(source));
            }
        } else {
            chart.source_xml = Some(std::sync::Arc::new(
                formats::charts::edit_chart_series_references(
                    &chart,
                    index,
                    &[references[0].clone(), references[index + 1].clone()],
                )?,
            ));
        }
        chart.series[index].range = None;
    }
    let source = chart
        .source_xml
        .as_deref()
        .ok_or("グラフの元データがありません")?
        .clone();
    reload_chart_data_source(next, &chart, source).map(Some)
}

fn reload_chart_data_source(
    doc: Document,
    chart: &Chart,
    source: Vec<u8>,
) -> crate::Result<Document> {
    let part = chart
        .source_part
        .clone()
        .ok_or("グラフの参照元がありません")?;
    let mut package = doc.package.as_deref().ok_or("保存元がありません")?.clone();
    package.parts.insert(part, source);
    // Import from the finished XML so grouped series_sources and ordinary
    // chart metadata both reflect the new membership before cache writing.
    let mut next = formats::reload_sheet_edit(&doc, package)?;
    next.dirty = true;
    formats::materialize_sheet_edit(&next)
}

fn set_independent_series_ranges(chart: &mut Chart, index: usize, ranges: [String; 2]) {
    let edits = chart.edits.series.entry(index).or_default();
    edits.source_ranges = Some(ranges);
    edits.range = false;
    chart.series[index].range = None;
    if index == 0 {
        chart.range.clear();
        chart.edits.range = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn define_chart_name(app: &mut App, name: &str, scope: Option<usize>, formula: &str) {
        crate::defined_names::apply(
            app.doc_mut(),
            None,
            crate::defined_names::Entry {
                key: crate::defined_names::Key {
                    name: name.into(),
                    scope,
                },
                formula: Some(formula.into()),
                hidden: false,
            },
        )
        .unwrap();
    }

    fn named_input_fixture(kind: &str) -> App {
        let mut app = fixture();
        if kind != "棒" {
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].charts.clear();
            app.range = if matches!(kind, "散布図" | "バブル") {
                "B2:D5"
            } else {
                "A2:D5"
            }
            .into();
            let _ = app.update(Message::ChartKind(kind.into()));
            let _ = app.update(Message::Chart);
        }
        define_chart_name(&mut app, "項目名", None, "Sheet1!$A$2:$A$5");
        define_chart_name(&mut app, "横軸名", None, "Sheet1!$B$2:$B$5");
        define_chart_name(&mut app, "値名", None, "Sheet1!$C$2:$C$5");
        define_chart_name(&mut app, "値名", Some(0), "Sheet1!$D$2:$D$5");
        define_chart_name(&mut app, "サイズ名", None, "Sheet1!$B$2:$B$5");
        let _ = app.update(Message::ChartSelect(0));
        app
    }

    fn input_chart_names(app: &mut App, categories: &str, values: &str) {
        let _ = app.update(Message::ScatterSeriesRange(0, categories.into()));
        let _ = app.update(Message::ScatterSeriesRange(1, values.into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
    }

    fn assert_named_series(app: &App, kind: &str, expected: [&str; 2]) {
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        let ranges = if kind == "散布図" {
            formats::scatter_series_ranges(chart, 0).unwrap()
        } else if kind == "バブル" {
            let [x, y, size] = formats::bubble_series_ranges(chart, 0).unwrap();
            assert_eq!(size, "サイズ名");
            [x, y]
        } else {
            formats::referenced_series_ranges(chart, &sheets[0], 0)
                .unwrap()
                .0
        };
        assert_eq!(ranges, expected);
        assert_eq!(app.scatter_series_ranges, expected);
    }

    #[test]
    fn chart_series_structure_changes_keep_the_source_field_in_sync() {
        for kind in ["棒", "散布図"] {
            let mut app = named_input_fixture(kind);
            let reference = if kind == "散布図" {
                "Sheet1!$B$2:$D$5"
            } else {
                "Sheet1!$A$2:$C$5"
            };
            define_chart_name(&mut app, "全体表", None, reference);
            let _ = app.update(Message::ChartRangeDraft("全体表".into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(app.chart_data_range, "全体表");
            for (message, expected) in [
                (Message::MoveChartSeries(false), ""),
                (Message::MoveChartSeries(true), "全体表"),
            ] {
                let undo_count = app.tabs[0].undo.len();
                let _ = app.update(message);
                assert_eq!(
                    app.tabs[0].undo.len(),
                    undo_count + 1,
                    "{kind}: {}",
                    app.status
                );
                assert_eq!(app.chart_data_range, expected, "{kind}");
            }
            let _ = app.update(Message::ChartRangeDraft("未適用の入力".into()));
            let undo_count = app.tabs[0].undo.len();
            let _ = app.update(Message::DeleteChartSeries);
            assert_eq!(
                app.tabs[0].undo.len(),
                undo_count + 1,
                "{kind}: {}",
                app.status
            );
            assert_eq!(app.chart_data_range, "未適用の入力", "{kind}");
        }
    }

    #[test]
    fn series_reference_edit_updates_the_displayed_source_but_keeps_a_pending_draft() {
        for (draft, expected) in [("全体表", ""), ("別の入力", "別の入力")] {
            let mut app = named_input_fixture("散布図");
            define_chart_name(&mut app, "全体表", None, "Sheet1!$B$2:$D$5");
            let _ = app.update(Message::ChartRangeDraft("全体表".into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(app.chart_source_text((0, false)).as_deref(), Some("全体表"));

            let _ = app.update(Message::ChartRangeDraft(draft.into()));
            let before = app.tabs[0].undo.len();
            input_chart_names(&mut app, "横軸名", "値名");
            assert_eq!(app.tabs[0].undo.len(), before + 1, "{}", app.status);
            assert_named_series(&app, "散布図", ["横軸名", "値名"]);
            assert_eq!(app.chart_source_text((0, false)).as_deref(), Some(""));
            assert_eq!(app.chart_data_range, expected);
        }
    }

    #[test]
    fn series_style_edit_keeps_the_whole_chart_source_and_pending_input() {
        let mut app = named_input_fixture("散布図");
        define_chart_name(&mut app, "全体表", None, "Sheet1!$B$2:$D$5");
        let _ = app.update(Message::ChartRangeDraft("全体表".into()));
        let _ = app.update(Message::ApplyChartRange);
        assert_eq!(app.chart_data_range, "全体表");

        for (draft, color, expected) in [
            ("全体表", "#24568A", [36, 86, 138, 255]),
            ("未適用の名前", "#472886", [71, 40, 134, 255]),
        ] {
            let _ = app.update(Message::ChartRangeDraft(draft.into()));
            let _ = app.update(Message::ChartSeriesColor(color.into()));
            let before = app.tabs[0].undo.len();
            let _ = app.update(Message::ApplyChartSeries);
            assert_eq!(app.tabs[0].undo.len(), before + 1, "{}", app.status);
            assert_eq!(app.chart_data_range, draft);
            let Content::Sheets(sheets) = &app.doc().content else {
                unreachable!()
            };
            assert_eq!(sheets[0].charts[0].series[0].color, expected);
            assert_eq!(
                named_chart_data_range(app.doc(), 0, &sheets[0].charts[0]).as_deref(),
                Some("全体表")
            );
        }
    }

    #[test]
    fn spill_chart_tracks_sales_after_edit_undo_and_xlsx_reopen() {
        let mut app = named_input_fixture("棒");
        let Content::Sheets(ss) = &mut app.doc_mut().content else { unreachable!() };
        ss[0].ensure_cell(1, 6).set_input("2".into());
        ss[0].ensure_cell(2, 7).set_input("=TAKE(A2:C5,F1)".into());
        ss[0].ensure_cell(1, 11).set_input("=SUM(G2#)".into());
        app.doc_mut().recalculate();
        let _ = app.update(Message::ChartSelect(0));
        let history = app.tabs[0].undo.len();
        for invalid in ["G3#", "別!G2#", "A1#"] {
            let _ = app.update(Message::ChartRangeDraft(invalid.into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(app.tabs[0].undo.len(), history);
        }
        let _ = app.update(Message::ChartRangeDraft("G2#".into()));
        let _ = app.update(Message::ApplyChartRange);
        assert_eq!(app.tabs[0].undo.len(), history + 1, "{}", app.status);
        let _ = app.update(Message::Undo);
        let _ = app.update(Message::Redo);
        let path = std::env::temp_dir().join(format!("wxele-spill-chart-{}.xlsx", new_chart_id()));
        for rows in [2, 4, 1, 3] {
            let Content::Sheets(ss) = &mut app.doc_mut().content else { unreachable!() };
            ss[0].ensure_cell(1, 6).set_input(rows.to_string());
            app.doc_mut().recalculate();
            formats::save(app.doc_mut(), &path).unwrap();
            app.tabs[0].doc = formats::open(&path).unwrap();
            let _ = app.update(Message::ChartSelect(0));
            assert_eq!(app.chart_data_range, "G2#");
            let Content::Sheets(ss) = &app.doc().content else { unreachable!() };
            let total = (0..rows).map(|r| 5 + 2 * r).sum::<u32>();
            assert_eq!(ss[0].cells["K1"].number(), Some(total as f64));
            let chart = &ss[0].charts[0];
            let xml = formats::xml_for_structural_edit(&String::from_utf8_lossy(
                chart.source_xml.as_deref().unwrap(),
            )).unwrap();
            let mut caches = Vec::new();
            xml.all("numCache", &mut caches);
            assert_eq!(caches.len(), 2);
            for (index, cache) in caches.iter().enumerate() {
                let values: Vec<_> = cache.elements().filter(|node| node.local() == "pt")
                    .map(|pt| pt.child("v").unwrap().text()).collect();
                let expected: Vec<_> = (0..rows).map(|r| (r + 2 + index as u32).to_string()).collect();
                assert_eq!(values, expected);
            }
            let surface = layout::chart_surface_in_workbook(
                &ss[0], ss, chart, &mut TextEngine::default(), 600., 400.,
            );
            let text: String = surface.draws.iter().filter_map(|draw| match draw {
                layout::Draw::Glyph(g) => Some(g.unicode.as_str()),
                _ => None,
            }).collect();
            for (i, label) in ["日本語", "中文", "한국어", "Việt"].iter().enumerate() {
                assert_eq!(text.contains(*label), i < rows as usize, "{text}");
            }
            let series = formats::workbook_chart_series_sources(&ss[0].charts[0], &ss[0]);
            assert_eq!(series.len(), 2);
            for (i, source) in series.into_iter().enumerate() {
                let source = source.unwrap();
                let col = 8 + i as u32;
                assert_eq!(source.categories.unwrap().area, (2, 7, rows + 1, 7));
                assert_eq!(source.values.unwrap().area, (2, col, rows + 1, col));
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn named_rectangle_gui_resizes_all_series_and_preserves_styles_and_history() {
        for kind in ["棒", "横棒", "折れ線", "面", "レーダー", "散布図"] {
            let mut app = named_input_fixture(kind);
            let scatter = kind == "散布図";
            define_chart_name(
                &mut app,
                "全体表",
                None,
                if scatter {
                    "Sheet1!$B$2:$D$5"
                } else {
                    "Sheet1!$A$2:$C$5"
                },
            );
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].charts[0].series[0].color = [12, 34, 56, 255];
            sheets[0].charts[0].edits.series.entry(0).or_default().color = true;
            let _ = app.update(Message::ChartSelect(0));
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::ChartRangeDraft("全体表".into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                app.status
            );
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(sheets[0].charts[0].series.len(), 2, "{kind}");
            assert_eq!(sheets[0].charts[0].series[0].color, [12, 34, 56, 255]);
            assert_eq!(
                named_chart_data_range(app.doc(), 0, &sheets[0].charts[0]).as_deref(),
                Some("全体表")
            );
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Redo);
            let _ = app.update(Message::ChartSelect(0));
            assert_eq!(app.chart_data_range, "全体表");
            let before = app.tabs[0].undo.len();
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(app.tabs[0].undo.len(), before);
            crate::defined_names::apply(
                app.doc_mut(),
                Some(&crate::defined_names::Key {
                    name: "全体表".into(),
                    scope: None,
                }),
                crate::defined_names::Entry {
                    key: crate::defined_names::Key {
                        name: "全体表".into(),
                        scope: None,
                    },
                    formula: Some(
                        if scatter {
                            "Sheet1!$B$2:$F$5"
                        } else {
                            "Sheet1!$A$2:$E$5"
                        }
                        .into(),
                    ),
                    hidden: false,
                },
            )
            .unwrap();
            let _ = app.update(Message::ChartRangeDraft("全体表".into()));
            let _ = app.update(Message::ApplyChartRange);
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].series.len(),
                4,
                "{kind}: {}",
                app.status
            );
            assert_eq!(
                crate::defined_names::list(app.doc())
                    .unwrap()
                    .iter()
                    .filter(|entry| entry.hidden && entry.key.name.starts_with("_wxele_chart_"))
                    .count(),
                5
            );

            assert_eq!(sheets[0].charts[0].series[0].color, [12, 34, 56, 255]);
            let path = std::env::temp_dir().join(format!(
                "wxele-whole-chart-{}-{kind}.xlsx",
                std::process::id()
            ));
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let chart = &sheets[0].charts[0];
            assert_eq!(chart.series.len(), 4);
            assert_eq!(
                named_chart_data_range(&reopened, 0, chart).as_deref(),
                Some("全体表")
            );
            for index in 0..4 {
                let refs = if scatter {
                    formats::scatter_series_ranges(chart, index).unwrap()
                } else {
                    formats::referenced_series_ranges(chart, &sheets[0], index)
                        .unwrap()
                        .0
                };
                assert_eq!(
                    chart.resolved_reference(&refs[1]),
                    Some(&crate::chart_names::Value::Range {
                        sheet: "Sheet1".into(),
                        area: (
                            2,
                            index as u32 + 2 + u32::from(scatter),
                            5,
                            index as u32 + 2 + u32::from(scatter)
                        ),
                    })
                );
            }
            if let Some(directory) = std::env::var_os("WXELE_WHOLE_RANGE_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                formats::save(
                    app.doc_mut(),
                    &directory.join(format!("全体範囲-{kind}.xlsx")),
                )
                .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn radar_named_rectangle_and_series_addition_preserve_each_display_style() {
        for style in [RadarStyle::Standard, RadarStyle::Marker, RadarStyle::Filled] {
            let mut app = named_input_fixture("レーダー");
            let _ = app.update(Message::ChartSelect(0));
            let _ = app.update(Message::RadarDisplayStyle(style));
            let _ = app.update(Message::ChartSeriesColor("#123456".into()));
            let _ = app.update(Message::ChartLineWidth("2".into()));
            if style == RadarStyle::Filled {
                let _ = app.update(Message::ChartSeriesOutlineColor("#223344".into()));
            } else {
                let _ = app.update(Message::ChartLineDash("点線"));
                let _ = app.update(Message::ChartMarkerChoice("四角"));
                let _ = app.update(Message::ChartMarkerSize("8".into()));
                let _ = app.update(Message::ChartMarkerFill("#AABBCC".into()));
            }
            let _ = app.update(Message::ApplyChartSeries);
            define_chart_name(&mut app, "全体表", None, "Sheet1!$A$2:$C$5");
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            let expected = sheets[0].charts[0].series[0].clone();
            let _ = app.update(Message::ChartRangeDraft("全体表".into()));
            let _ = app.update(Message::ApplyChartRange);
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].series.len(),
                2,
                "{style}: {}",
                app.status
            );
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::AddChartSeries);
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{style}: {}",
                app.status
            );
            let path = std::env::temp_dir().join(format!(
                "wxele-radar-whole-{}-{}.xlsx",
                std::process::id(),
                style.xml()
            ));
            formats::save(app.doc_mut(), &path).unwrap();
            let _ = app.update(Message::Undo);
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(sheets[0].charts[0].series.len(), 2);
            let _ = app.update(Message::Redo);
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let chart = &sheets[0].charts[0];
            assert_eq!(chart.radar_style, style);
            assert_eq!(chart.series.len(), 3);
            assert_eq!(chart.series[0].color, expected.color);
            assert_eq!(chart.series[0].marker, expected.marker);
            assert_eq!(chart.series[0].line_style, expected.line_style);
            assert_eq!(chart.series[0].fill_outline, expected.fill_outline);
            let [r, g, b] = CHART_COLORS[2];
            assert_eq!(chart.series[2].color, [r, g, b, 255]);
            let mut engine = layout::TextEngine::default();
            let pages =
                layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Sheet(0))
                    .unwrap();
            assert_eq!(pages.len(), 1);
            if let Some(directory) = std::env::var_os("WXELE_RADAR_RANGE_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                std::fs::copy(&path, directory.join(format!("radar-{}.xlsx", style.xml())))
                    .unwrap();
                assert_eq!(
                    crate::pdf::export(
                        &pages,
                        &mut engine,
                        &directory.join(format!("radar-{}.pdf", style.xml()))
                    )
                    .unwrap(),
                    0
                );
                let (width, height, rgba) = engine.raster(&pages[0], 1.5);
                ::image::save_buffer(
                    directory.join(format!("radar-{}.png", style.xml())),
                    &rgba,
                    width,
                    height,
                    ::image::ColorType::Rgba8,
                )
                .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn scatter_whole_names_keep_styles_and_single_row_references() {
        for (label, style) in super::super::ui_runtime::chart_scatter_styles() {
            let (label, style) = (label.as_str(), style.as_str());
            let mut app = named_input_fixture("散布図");
            let _ = app.update(Message::ChartSelect(0));
            let _ = app.update(Message::ScatterDisplayStyle(label));
            let _ = app.update(Message::ChartSeriesColor("#123456".into()));
            let _ = app.update(Message::ChartLineWidth("2".into()));
            let _ = app.update(Message::ChartMarkerChoice("四角"));
            let _ = app.update(Message::ChartMarkerSize("8".into()));
            let _ = app.update(Message::ChartMarkerFill("#AABBCC".into()));
            let _ = app.update(Message::ApplyChartSeries);
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 6).input = "4".into();
            define_chart_name(
                &mut app,
                "全体表",
                None,
                "OFFSET(Sheet1!$B$2,0,0,Sheet1!$F$1,3)",
            );
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            let expected = sheets[0].charts[0].series[0].clone();
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::ChartRangeDraft("全体表".into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{style}: {}",
                app.status
            );
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Redo);
            let _ = app.update(Message::ChartSelect(0));
            assert_eq!(app.chart_data_range, "全体表");
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 6).input = "1".into();
            app.doc_mut().recalculate();
            let path = std::env::temp_dir().join(format!(
                "wxele-scatter-whole-{}-{style}.xlsx",
                std::process::id()
            ));
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let chart = &sheets[0].charts[0];
            assert_eq!(chart.series.len(), 2);
            assert_eq!(formats::scatter_style(chart).as_deref(), Some(style));
            assert_eq!(chart.series[0].color, expected.color);
            assert_eq!(chart.series[0].marker, expected.marker);
            assert_eq!(chart.series[0].line_style, expected.line_style);
            for index in 0..2 {
                let refs = formats::scatter_series_ranges(chart, index).unwrap();
                for (field, column) in [(0, 2), (1, index as u32 + 3)] {
                    assert_eq!(
                        chart.resolved_reference(&refs[field]),
                        Some(&crate::chart_names::Value::Range {
                            sheet: "Sheet1".into(),
                            area: (2, column, 2, column),
                        })
                    );
                }
            }
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 6).input = "4".into();
            app.doc_mut().recalculate();
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let mut engine = layout::TextEngine::default();
            let pages =
                layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Sheet(0))
                    .unwrap();
            assert_eq!(pages.len(), 1);
            if let Some(directory) = std::env::var_os("WXELE_SCATTER_RANGE_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                std::fs::copy(&path, directory.join(format!("scatter-{style}.xlsx"))).unwrap();
                assert_eq!(
                    crate::pdf::export(
                        &pages,
                        &mut engine,
                        &directory.join(format!("scatter-{style}.pdf"))
                    )
                    .unwrap(),
                    0
                );
                let (width, height, rgba) = engine.raster(&pages[0], 1.5);
                ::image::save_buffer(
                    directory.join(format!("scatter-{style}.png")),
                    &rgba,
                    width,
                    height,
                    ::image::ColorType::Rgba8,
                )
                .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn scatter_whole_range_rejects_an_a1_rectangle_without_history() {
        let mut app = named_input_fixture("散布図");
        let _ = app.update(Message::ChartSelect(0));
        let before = serde_json::to_vec(app.doc()).unwrap();
        let history = app.tabs[0].undo.len();
        let _ = app.update(Message::ChartRangeDraft("B2:D5".into()));
        let _ = app.update(Message::ApplyChartRange);
        assert_eq!(serde_json::to_vec(app.doc()).unwrap(), before);
        assert_eq!(app.tabs[0].undo.len(), history);
    }

    #[test]
    fn bubble_whole_names_resize_pairs_and_keep_options_and_single_cells() {
        for by_area in [true, false] {
            for negative in [false, true] {
                let mut app = named_input_fixture("バブル");
                let _ = app.update(Message::ChartSelect(0));
                let _ = app.update(Message::BubbleScaleDraft("140".into()));
                let _ = app.update(Message::ApplyBubbleScale);
                let _ = app.update(Message::BubbleArea(by_area));
                let _ = app.update(Message::BubbleShowNegative(negative));
                let _ = app.update(Message::ChartSeriesColor("#123456".into()));
                let _ = app.update(Message::ApplyChartSeries);
                let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                    panic!()
                };
                sheets[0].ensure_cell(1, 7).input = "4".into();
                sheets[0].ensure_cell(1, 8).input = "5".into();
                for (row, y, size) in [(2, 1, 2), (3, 4, 3), (4, 2, 4), (5, 6, 5)] {
                    sheets[0].ensure_cell(row, 5).input = y.to_string();
                    sheets[0].ensure_cell(row, 6).input = size.to_string();
                }
                sheets[0].ensure_cell(4, 4).input = "-6".into();
                define_chart_name(
                    &mut app,
                    "全体表",
                    None,
                    "OFFSET(Sheet1!$B$2,0,0,Sheet1!$G$1,Sheet1!$H$1)",
                );
                let _ = app.update(Message::ChartRangeDraft("全体表".into()));
                let history = app.tabs[0].undo.len();
                let _ = app.update(Message::ApplyChartRange);
                assert_eq!(app.tabs[0].undo.len(), history + 1, "{}", app.status);
                let _ = app.update(Message::Undo);
                let _ = app.update(Message::Redo);
                for (width, count) in [(3, 1), (5, 2)] {
                    let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                        panic!()
                    };
                    sheets[0].ensure_cell(1, 8).input = width.to_string();
                    app.doc_mut().recalculate();
                    let _ = app.update(Message::ChartRangeDraft("全体表".into()));
                    let _ = app.update(Message::ApplyChartRange);
                    let Content::Sheets(sheets) = &app.doc().content else {
                        panic!()
                    };
                    assert_eq!(sheets[0].charts[0].series.len(), count, "{}", app.status);
                }
                let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                    panic!()
                };
                sheets[0].ensure_cell(1, 7).input = "1".into();
                app.doc_mut().recalculate();
                let path = std::env::temp_dir().join(format!(
                    "wxele-bubble-whole-{}-{by_area}-{negative}.xlsx",
                    std::process::id()
                ));
                formats::save(app.doc_mut(), &path).unwrap();
                let reopened = formats::open(&path).unwrap();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                let chart = &sheets[0].charts[0];
                assert_eq!(chart.series.len(), 2);
                assert_eq!(
                    formats::bubble_options(chart),
                    Some((140, by_area, negative))
                );
                assert_eq!(chart.series[0].color, [18, 52, 86, 255]);
                assert_eq!(
                    named_chart_data_range(&reopened, 0, chart).as_deref(),
                    Some("全体表")
                );
                for index in 0..2 {
                    let refs = formats::bubble_series_ranges(chart, index).unwrap();
                    for (field, column) in
                        [(0, 2), (1, index as u32 * 2 + 3), (2, index as u32 * 2 + 4)]
                    {
                        assert_eq!(
                            chart.resolved_reference(&refs[field]),
                            Some(&crate::chart_names::Value::Range {
                                sheet: "Sheet1".into(),
                                area: (2, column, 2, column),
                            })
                        );
                    }
                }
                assert_eq!(
                    crate::defined_names::list(&reopened)
                        .unwrap()
                        .iter()
                        .filter(|entry| entry.hidden && entry.key.name.starts_with("_wxele_chart_"))
                        .count(),
                    5
                );
                let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                    panic!()
                };
                sheets[0].ensure_cell(1, 7).input = "4".into();
                app.doc_mut().recalculate();
                formats::save(app.doc_mut(), &path).unwrap();
                let reopened = formats::open(&path).unwrap();
                let mut engine = layout::TextEngine::default();
                let pages =
                    layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Sheet(0))
                        .unwrap();
                assert_eq!(pages.len(), 1);
                if let Some(directory) = std::env::var_os("WXELE_BUBBLE_RANGE_ARTIFACTS") {
                    let directory = PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let name = format!("bubble-{by_area}-{negative}");
                    std::fs::copy(&path, directory.join(format!("{name}.xlsx"))).unwrap();
                    assert_eq!(
                        crate::pdf::export(
                            &pages,
                            &mut engine,
                            &directory.join(format!("{name}.pdf"))
                        )
                        .unwrap(),
                        0
                    );
                    let (width, height, rgba) = engine.raster(&pages[0], 1.5);
                    ::image::save_buffer(
                        directory.join(format!("{name}.png")),
                        &rgba,
                        width,
                        height,
                        ::image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
                std::fs::remove_file(path).unwrap();
            }
        }
    }

    #[test]
    fn bubble_whole_range_rejects_incomplete_pairs_and_too_many_series() {
        let mut app = named_input_fixture("バブル");
        for (name, formula) in [
            ("二列", "Sheet1!$B$2:$C$5"),
            ("四列", "Sheet1!$B$2:$E$5"),
            ("多過ぎ", "Sheet1!$B$2:$EB$5"),
        ] {
            define_chart_name(&mut app, name, None, formula);
        }
        let _ = app.update(Message::ChartSelect(0));
        for input in ["二列", "四列", "多過ぎ", "B2:D5"] {
            let before = serde_json::to_vec(app.doc()).unwrap();
            let package = app.doc().package.clone().unwrap();
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::ChartRangeDraft(input.into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(serde_json::to_vec(app.doc()).unwrap(), before, "{input}");
            assert!(std::sync::Arc::ptr_eq(
                &package,
                app.doc().package.as_ref().unwrap()
            ));
            assert_eq!(app.tabs[0].undo.len(), history);
        }
    }

    #[test]
    fn bubble_whole_range_accepts_sixty_four_y_size_pairs() {
        let mut app = named_input_fixture("バブル");
        define_chart_name(&mut app, "最大範囲", None, "Sheet1!$B$2:$DZ$2");
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ChartRangeDraft("最大範囲".into()));
        let _ = app.update(Message::ApplyChartRange);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(chart.series.len(), 64, "{}", app.status);
        assert_eq!(
            named_chart_data_range(app.doc(), 0, chart).as_deref(),
            Some("最大範囲")
        );
        let refs = formats::bubble_series_ranges(chart, 63).unwrap();
        assert_eq!(
            chart.resolved_reference(&refs[2]),
            Some(&crate::chart_names::Value::Range {
                sheet: "Sheet1".into(),
                area: (2, 130, 2, 130),
            })
        );
    }

    #[test]
    fn whole_range_reuse_materializes_pending_series_order_before_resizing() {
        let mut app = named_input_fixture("棒");
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 6).input = "3".into();
        define_chart_name(
            &mut app,
            "全体表",
            None,
            "OFFSET(Sheet1!$A$2,0,0,4,Sheet1!$F$1)",
        );
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ChartRangeDraft("全体表".into()));
        let _ = app.update(Message::ApplyChartRange);
        let _ = app.update(Message::MoveChartSeries(false));
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        assert!(sheets[0].charts[0].edits.series_order.is_some());
        let colors: Vec<_> = sheets[0].charts[0]
            .series
            .iter()
            .map(|series| series.color)
            .collect();
        sheets[0].ensure_cell(1, 6).input = "5".into();
        app.doc_mut().recalculate();
        let _ = app.update(Message::ChartRangeDraft("全体表".into()));
        let _ = app.update(Message::ApplyChartRange);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(chart.series.len(), 4, "{}", app.status);
        assert_eq!(
            chart
                .series
                .iter()
                .take(2)
                .map(|series| series.color)
                .collect::<Vec<_>>(),
            colors
        );
    }

    #[test]
    fn pie_and_doughnut_whole_names_keep_slice_style_and_resize_rings() {
        for kind in ["円", "ドーナツ"] {
            let mut app = named_input_fixture(kind);
            let _ = app.update(Message::ChartSelect(0));
            let _ = app.update(Message::ChartPieAngle("75".into()));
            if kind == "ドーナツ" {
                let _ = app.update(Message::ChartHole("62".into()));
            }
            let _ = app.update(Message::ChartPieLabel(PieLabelChange::Percent(true)));
            let staged = formats::materialize_sheet_edit(app.doc()).unwrap();
            let Content::Sheets(sheets) = &staged.content else {
                panic!()
            };
            let part = sheets[0].charts[0].source_part.clone().unwrap();
            let mut package = staged.package.as_deref().unwrap().clone();
            let mut xml = package.get(&part).unwrap();
            let group = xml
                .child_ns_mut("chart", crate::chart_names::C)
                .unwrap()
                .child_ns_mut("plotArea", crate::chart_names::C)
                .unwrap()
                .child_ns_mut(
                    if kind == "円" {
                        "pieChart"
                    } else {
                        "doughnutChart"
                    },
                    crate::chart_names::C,
                )
                .unwrap();
            let member = group.child_ns_mut("ser", crate::chart_names::C).unwrap();
            member.children.retain(|node| {
                !matches!(node, formats::Node::Element(node)
                if node.namespace_uri() == Some(crate::chart_names::C)
                    && node.local() == "dPt"
                    && node.child_ns("idx", crate::chart_names::C)
                        .is_some_and(|index| index.attr("val") == Some("0")))
            });
            let point = formats::xml_for_structural_edit(r#"<c:dPt xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:idx val="0"/><c:spPr><a:solidFill><a:srgbClr val="0C2238"/></a:solidFill></c:spPr></c:dPt>"#).unwrap();
            let at = member
                .children
                .iter()
                .position(
                    |node| matches!(node, formats::Node::Element(node) if node.local() == "cat"),
                )
                .unwrap();
            member.children.insert(at, formats::Node::Element(point));
            package.put(&part, &xml);
            app.tabs[app.active].doc = formats::reload_sheet_edit(&staged, package).unwrap();
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 7).input = "4".into();
            sheets[0].ensure_cell(1, 8).input = if kind == "円" { "2" } else { "3" }.into();
            define_chart_name(
                &mut app,
                "全体表",
                None,
                "OFFSET(Sheet1!$A$2,0,0,Sheet1!$G$1,Sheet1!$H$1)",
            );
            let _ = app.update(Message::ChartSelect(0));
            if kind == "ドーナツ" {
                let _ = app.update(Message::PieEditRing(1));
                let _ = app.update(Message::PieRingNameDraft("外側 日本語🍩".into()));
                let _ = app.update(Message::ApplyPieRingName(false));
            }
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::ChartRangeDraft("全体表".into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                app.status
            );
            assert_eq!(app.pie_edit_ring, 0);
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            if kind == "ドーナツ" {
                assert_eq!(sheets[0].charts[0].pie.doughnut_rings.len(), 1);
                assert_eq!(
                    sheets[0].charts[0].pie.doughnut_rings[0].name,
                    "外側 日本語🍩"
                );
            }
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Redo);
            let _ = app.update(Message::ChartSelect(0));
            assert_eq!(app.chart_data_range, "全体表");
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(app.tabs[0].undo.len(), history);
            if kind == "ドーナツ" {
                for (width, rings) in [(2, 1), (4, 3)] {
                    let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                        panic!()
                    };
                    sheets[0].ensure_cell(1, 8).input = width.to_string();
                    app.doc_mut().recalculate();
                    let _ = app.update(Message::ChartRangeDraft("全体表".into()));
                    let _ = app.update(Message::ApplyChartRange);
                    let Content::Sheets(sheets) = &app.doc().content else {
                        panic!()
                    };
                    assert_eq!(
                        chart_data_series_count(&sheets[0].charts[0]),
                        rings,
                        "{}",
                        app.status
                    );
                }
            }
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 7).input = "1".into();
            app.doc_mut().recalculate();
            let path = std::env::temp_dir().join(format!(
                "wxele-pie-whole-{}-{kind}.xlsx",
                std::process::id()
            ));
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let chart = &sheets[0].charts[0];
            assert_eq!(chart.pie.point_colors.get(&0), Some(&[12, 34, 56, 255]));
            assert_eq!(chart.pie.first_angle, 75);
            assert!(chart.pie.labels.default.percent);
            if kind == "ドーナツ" {
                assert_eq!(chart.pie.hole_size, 62);
            }
            assert_eq!(
                named_chart_data_range(&reopened, 0, chart).as_deref(),
                Some("全体表")
            );
            for index in 0..chart_data_series_count(chart) {
                let (refs, _) =
                    formats::referenced_series_ranges(chart, &sheets[0], index).unwrap();
                for (field, column) in [(0, 1), (1, index as u32 + 2)] {
                    assert_eq!(
                        chart.resolved_reference(&refs[field]),
                        Some(&crate::chart_names::Value::Range {
                            sheet: "Sheet1".into(),
                            area: (2, column, 2, column),
                        })
                    );
                }
            }
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 7).input = "4".into();
            app.doc_mut().recalculate();
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let mut engine = layout::TextEngine::default();
            let pages =
                layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Sheet(0))
                    .unwrap();
            assert_eq!(pages.len(), 1);
            if let Some(directory) = std::env::var_os("WXELE_PIE_RANGE_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                std::fs::copy(&path, directory.join(format!("全体範囲-{kind}.xlsx"))).unwrap();
                assert_eq!(
                    crate::pdf::export(&pages, &mut engine, &directory.join(format!("{kind}.pdf")))
                        .unwrap(),
                    0
                );
                let (width, height, rgba) = engine.raster(&pages[0], 1.5);
                ::image::save_buffer(
                    directory.join(format!("{kind}.png")),
                    &rgba,
                    width,
                    height,
                    ::image::ColorType::Rgba8,
                )
                .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn pie_whole_range_rejects_extra_value_columns_and_doughnut_limit() {
        for (kind, formula) in [
            ("円", "Sheet1!$A$2:$C$5"),
            ("円", "Sheet1!$A$2:$A$5"),
            ("ドーナツ", "Sheet1!$A$2:$BN$2"),
        ] {
            let mut app = named_input_fixture(kind);
            define_chart_name(&mut app, "不正な範囲", None, formula);
            let _ = app.update(Message::ChartSelect(0));
            let before = serde_json::to_vec(app.doc()).unwrap();
            let package = app.doc().package.clone().unwrap();
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::ChartRangeDraft("不正な範囲".into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(serde_json::to_vec(app.doc()).unwrap(), before);
            assert!(std::sync::Arc::ptr_eq(
                &package,
                app.doc().package.as_ref().unwrap()
            ));
            assert_eq!(app.tabs[0].undo.len(), history);
        }
    }

    #[test]
    fn doughnut_whole_range_accepts_sixty_four_rings() {
        let mut app = named_input_fixture("ドーナツ");
        define_chart_name(&mut app, "最大範囲", None, "Sheet1!$A$2:$BM$2");
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ChartRangeDraft("最大範囲".into()));
        let _ = app.update(Message::ApplyChartRange);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(chart_data_series_count(chart), 64, "{}", app.status);
        assert_eq!(
            named_chart_data_range(app.doc(), 0, chart).as_deref(),
            Some("最大範囲")
        );
        let (refs, _) = formats::referenced_series_ranges(chart, &sheets[0], 63).unwrap();
        assert_eq!(
            chart.resolved_reference(&refs[1]),
            Some(&crate::chart_names::Value::Range {
                sheet: "Sheet1".into(),
                area: (2, 65, 2, 65),
            })
        );
    }

    #[test]
    fn invalid_whole_chart_names_do_not_change_document_or_history() {
        let mut app = named_input_fixture("棒");
        define_chart_name(&mut app, "一列", None, "Sheet1!$A$2:$A$5");
        define_chart_name(&mut app, "広すぎる", None, "Sheet1!$A$2:$BN$5");
        define_chart_name(&mut app, "定数", None, "42");
        let _ = app.update(Message::ChartSelect(0));
        for input in ["一列", "広すぎる", "定数", "未定義"] {
            let before = serde_json::to_vec(app.doc()).unwrap();
            let package = app.doc().package.clone().unwrap();
            let history = app.tabs[0].undo.len();
            let _ = app.update(Message::ChartRangeDraft(input.into()));
            let _ = app.update(Message::ApplyChartRange);
            assert_eq!(serde_json::to_vec(app.doc()).unwrap(), before, "{input}");
            assert!(std::sync::Arc::ptr_eq(
                &package,
                app.doc().package.as_ref().unwrap()
            ));
            assert_eq!(app.tabs[0].undo.len(), history);
        }
    }

    #[test]
    fn rectangle_index_names_follow_a_single_row_and_survive_rename_and_save_as() {
        for kind in [
            "棒",
            "横棒",
            "折れ線",
            "面",
            "レーダー",
            "散布図",
            "バブル",
            "円",
            "ドーナツ",
        ] {
            let mut app = named_input_fixture(kind);
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 5).input = "4".into();
            define_chart_name(
                &mut app,
                "表名",
                None,
                "OFFSET(Sheet1!$A$2,0,0,Sheet1!$E$1,4)",
            );
            define_chart_name(
                &mut app,
                "表項目",
                None,
                if matches!(kind, "散布図" | "バブル") {
                    "INDEX(表名,0,2)"
                } else {
                    "INDEX(表名,0,1)"
                },
            );
            define_chart_name(&mut app, "表値", None, "INDEX(表名,0,3)");
            if kind == "バブル" {
                let _ = app.update(Message::BubbleSizeRange("サイズ名".into()));
            }
            input_chart_names(&mut app, "表項目", "表値");
            assert_named_series(&app, kind, ["表項目", "表値"]);
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].ensure_cell(1, 5).input = "1".into();
            app.doc_mut().recalculate();
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].resolved_reference("表値"),
                Some(&crate::chart_names::Value::Range {
                    sheet: "Sheet1".into(),
                    area: (2, 3, 2, 3)
                }),
                "{kind}"
            );
            if kind == "バブル" {
                let _ = app.update(Message::BubbleSizeRange("表値".into()));
            }
            let global = format!("'{}'!表値", app.doc().title.replace('\'', "''"));
            input_chart_names(&mut app, "表項目", &global);
            let path = std::env::temp_dir().join(format!(
                "wxele-one-row-index-{kind}-{}.xlsx",
                new_chart_id()
            ));
            formats::save(app.doc_mut(), &path).unwrap();
            app.tabs[0].doc = formats::open(&path).unwrap();
            let _ = app.update(Message::ChartSelect(0));
            let expected = format!("'{}'!表値", path.file_name().unwrap().to_string_lossy());
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].resolved_reference(&expected),
                Some(&crate::chart_names::Value::Range {
                    sheet: "Sheet1".into(),
                    area: (2, 3, 2, 3)
                })
            );
            crate::defined_names::apply(
                app.doc_mut(),
                Some(&crate::defined_names::Key {
                    name: "表名".into(),
                    scope: None,
                }),
                crate::defined_names::Entry {
                    key: crate::defined_names::Key {
                        name: "新表".into(),
                        scope: None,
                    },
                    formula: Some("OFFSET(Sheet1!$A$2,0,0,Sheet1!$E$1,4)".into()),
                    hidden: false,
                },
            )
            .unwrap();
            formats::save(app.doc_mut(), &path).unwrap();
            let doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].resolved_reference(&expected),
                Some(&crate::chart_names::Value::Range {
                    sheet: "Sheet1".into(),
                    area: (2, 3, 2, 3)
                })
            );
            assert!(
                crate::defined_names::list(&doc)
                    .unwrap()
                    .iter()
                    .find(|entry| entry.key.name == "表値")
                    .unwrap()
                    .formula
                    .as_ref()
                    .unwrap()
                    .contains("新表")
            );
            crate::sheet_edit::apply(
                app.doc_mut(),
                0,
                crate::sheet_edit::Axis::Row,
                crate::sheet_edit::Action::Insert,
                2,
                1,
            )
            .unwrap();
            formats::save(app.doc_mut(), &path).unwrap();
            let doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].resolved_reference(&expected),
                Some(&crate::chart_names::Value::Range {
                    sheet: "Sheet1".into(),
                    area: (3, 3, 3, 3)
                })
            );
            if let Some(directory) = std::env::var_os("WXELE_INDEX_REFERENCE_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                formats::save(
                    &mut doc.clone(),
                    &directory.join(format!("1行の名前を使う{kind}グラフ.xlsx")),
                )
                .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn index_of_workbook_qualified_name_ignores_local_shadow_and_survives_rename() {
        let mut app = named_input_fixture("棒");
        let path = std::env::temp_dir().join(format!("wxele-名前'帳-{}.xlsx", new_chart_id()));
        formats::save(app.doc_mut(), &path).unwrap();
        let prefix = app.doc().title.replace('\'', "''");
        define_chart_name(&mut app, "基表", None, "Sheet1!$A$2:$C$5");
        define_chart_name(&mut app, "基表", Some(0), "Sheet1!$D$2:$D$5");
        define_chart_name(
            &mut app,
            "表項目",
            None,
            &format!("INDEX('{prefix}'!基表,0,1)"),
        );
        define_chart_name(
            &mut app,
            "表値",
            None,
            &format!("INDEX('{prefix}'!基表,0,3)"),
        );
        define_chart_name(&mut app, "明示値", None, "INDEX([0]!基表,0,3)");
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 7).input = format!("=SUM('{prefix}'!基表)");
        sheets[0].ensure_cell(1, 8).input = "=SUM([0]!基表)".into();
        sheets[0].conditional_rules.push(ConditionalRule {
            range: "G1".into(),
            kind: "expression".into(),
            formulas: vec![format!("SUM('{prefix}'!基表)>0")],
            format: DifferentialStyle {
                fill: Some([220, 240, 255]),
                ..Default::default()
            },
            ..Default::default()
        });
        app.doc_mut().recalculate();
        input_chart_names(&mut app, "表項目", "表値");
        assert_named_series(&app, "棒", ["表項目", "表値"]);
        let verify = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].resolved_reference("表値"),
                Some(&crate::chart_names::Value::Range {
                    sheet: "Sheet1".into(),
                    area: (2, 3, 5, 3)
                })
            );
            assert_eq!(sheets[0].cell(1, 7).unwrap().value, "32");
            assert_eq!(sheets[0].cell(1, 8).unwrap().value, "32");
        };
        verify(app.doc());
        crate::defined_names::apply(
            app.doc_mut(),
            Some(&crate::defined_names::Key {
                name: "基表".into(),
                scope: None,
            }),
            crate::defined_names::Entry {
                key: crate::defined_names::Key {
                    name: "新基表".into(),
                    scope: None,
                },
                formula: Some("Sheet1!$A$2:$C$5".into()),
                hidden: false,
            },
        )
        .unwrap();
        verify(app.doc());
        let entries = crate::defined_names::list(app.doc()).unwrap();
        assert_eq!(
            entries
                .iter()
                .find(|entry| entry.key.name == "明示値")
                .unwrap()
                .formula
                .as_deref(),
            Some("INDEX([0]!新基表,0,3)")
        );
        assert!(
            entries
                .iter()
                .find(|entry| entry.key.name == "表値")
                .unwrap()
                .formula
                .as_ref()
                .unwrap()
                .contains("!新基表")
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.key.name == "基表" && entry.key.scope == Some(0))
        );
        formats::save(app.doc_mut(), &path).unwrap();
        let artifact = std::env::var_os("WXELE_NESTED_SAVE_AS_ARTIFACTS").map(PathBuf::from);
        let destination = if let Some(directory) = &artifact {
            std::fs::create_dir_all(directory).unwrap();
            directory.join("別名のグラフ.xlsx")
        } else {
            std::env::temp_dir().join(format!("wxele-別名'帳-{}.xlsx", new_chart_id()))
        };
        app.path = destination.to_string_lossy().into_owned();
        let _ = app.update(Message::Save);
        assert!(app.status.starts_with("保存しました"), "{}", app.status);
        verify(app.doc());
        let escaped = destination
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\'', "''");
        let verify_formulas = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert!(sheets[0].cell(1, 7).unwrap().input.contains(&escaped));
            assert_eq!(sheets[0].cell(1, 7).unwrap().value, "32");
            assert!(sheets[0].conditional_rules[0].formulas[0].contains(&escaped));
            assert_eq!(
                sheets[0].conditional_cells.get("G1").unwrap().style.fill,
                Some([220, 240, 255])
            );
            assert!(
                crate::defined_names::list(doc)
                    .unwrap()
                    .iter()
                    .find(|entry| entry.key.name == "表値")
                    .unwrap()
                    .formula
                    .as_ref()
                    .unwrap()
                    .contains(&escaped)
            );
        };
        verify_formulas(app.doc());
        let _ = app.update(Message::Undo);
        verify_formulas(app.doc());
        let _ = app.update(Message::Redo);
        verify_formulas(app.doc());
        verify(app.doc());
        formats::save(app.doc_mut(), &destination).unwrap();
        let mut doc = formats::open(&destination).unwrap();
        verify(&doc);
        verify_formulas(&doc);
        crate::defined_names::remove(
            &mut doc,
            &crate::defined_names::Key {
                name: "新基表".into(),
                scope: None,
            },
        )
        .unwrap();
        let input = ["表値".into()];
        assert_eq!(
            doc.chart_input_bindings(0, &input).get("表値"),
            Some(&crate::chart_names::Value::Error("#NAME?".into()))
        );
        if artifact.is_none() {
            std::fs::remove_file(destination).unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }

    fn qualified_rectangle_row_fixture() -> (App, PathBuf) {
        let mut app = named_input_fixture("棒");
        let path = std::env::temp_dir().join(format!("wxele-行'名-{}.xlsx", new_chart_id()));
        formats::save(app.doc_mut(), &path).unwrap();
        let prefix = app.doc().title.replace('\'', "''");
        define_chart_name(&mut app, "基表", None, "Sheet1!$A$2:$C$5");
        define_chart_name(&mut app, "基表", Some(0), "Sheet1!$D$2:$D$5");
        define_chart_name(
            &mut app,
            "偏移表",
            None,
            &format!("OFFSET('{prefix}'!基表,0,0)"),
        );
        define_chart_name(
            &mut app,
            "表項目",
            None,
            &format!("INDEX('{prefix}'!偏移表,0,1)"),
        );
        define_chart_name(
            &mut app,
            "表値",
            None,
            &format!("INDEX('{prefix}'!偏移表,0,3)"),
        );
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 7).input = format!("=SUM('{prefix}'!基表)");
        input_chart_names(&mut app, "表項目", "表値");
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert_eq!(
            sheets[0].charts[0].resolved_reference("表値"),
            Some(&crate::chart_names::Value::Range {
                sheet: "Sheet1".into(),
                area: (2, 3, 5, 3)
            }),
            "{}",
            app.status
        );
        (app, path)
    }
    #[test]
    fn row_and_column_edits_keep_workbook_qualified_index_and_offset_names_live() {
        use crate::sheet_edit::{self, Action, Axis};
        for (axis, action, at, expected, sum, column) in [
            (Axis::Row, Action::Insert, 3, (2, 3, 6, 3), "32", 7),
            (Axis::Column, Action::Insert, 1, (2, 4, 5, 4), "32", 8),
            (Axis::Row, Action::Delete, 3, (2, 3, 4, 3), "25", 7),
        ] {
            let (mut app, path) = qualified_rectangle_row_fixture();
            sheet_edit::apply(app.doc_mut(), 0, axis, action, at, 1).unwrap();
            let verify = |doc: &Document| {
                let Content::Sheets(sheets) = &doc.content else {
                    panic!()
                };
                assert_eq!(
                    sheets[0].charts[0].resolved_reference("表値"),
                    Some(&crate::chart_names::Value::Range {
                        sheet: "Sheet1".into(),
                        area: expected
                    })
                );
                assert_eq!(sheets[0].cell(1, column).unwrap().value, sum);
                let definition = crate::defined_names::list(doc)
                    .unwrap()
                    .into_iter()
                    .find(|entry| entry.key.name == "表値")
                    .unwrap();
                assert!(definition.formula.unwrap().contains("!偏移表"));
            };
            verify(app.doc());
            formats::save(app.doc_mut(), &path).unwrap();
            verify(&formats::open(&path).unwrap());
            std::fs::remove_file(path).unwrap();
        }
    }
    #[test]
    fn a_workbook_qualified_rectangle_edit_is_one_undoable_gui_action() {
        let (mut app, path) = qualified_rectangle_row_fixture();
        let _ = app.update(Message::GridSelect(3, 1));
        let history = app.tabs[0].undo.len();
        let _ = app.update(Message::EditRows(false));
        assert_eq!(app.tabs[0].undo.len(), history + 1, "{}", app.status);
        let area = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            sheets[0].charts[0].resolved_reference("表値").cloned()
        };
        let expanded = crate::chart_names::Value::Range {
            sheet: "Sheet1".into(),
            area: (2, 3, 6, 3),
        };
        assert_eq!(area(app.doc()), Some(expanded.clone()));
        let _ = app.update(Message::Undo);
        assert_eq!(
            area(app.doc()),
            Some(crate::chart_names::Value::Range {
                sheet: "Sheet1".into(),
                area: (2, 3, 5, 3)
            })
        );
        let _ = app.update(Message::Redo);
        assert_eq!(area(app.doc()), Some(expanded));
        formats::save(app.doc_mut(), &path).unwrap();
        if let Some(directory) = std::env::var_os("WXELE_QUALIFIED_ROW_ARTIFACTS") {
            let directory = PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            formats::save(
                app.doc_mut(),
                &directory.join("共通名を行挿入したグラフ.xlsx"),
            )
            .unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn deleting_a_projected_column_keeps_the_workbook_name_and_reports_a_reference_error() {
        let (mut app, path) = qualified_rectangle_row_fixture();
        crate::sheet_edit::apply(
            app.doc_mut(),
            0,
            crate::sheet_edit::Axis::Column,
            crate::sheet_edit::Action::Delete,
            2,
            1,
        )
        .unwrap();
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert_eq!(
            sheets[0].charts[0].resolved_reference("表値"),
            Some(&crate::chart_names::Value::Error("#REF!".into()))
        );
        formats::save(app.doc_mut(), &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].charts[0].resolved_reference("表値"),
            Some(&crate::chart_names::Value::Error("#REF!".into()))
        );
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn array_named_series_inputs_preserve_scope_caches_history_and_unicode() {
        for kind in [
            "棒",
            "横棒",
            "折れ線",
            "面",
            "レーダー",
            "円",
            "ドーナツ",
            "散布図",
            "バブル",
        ] {
            for vertical in [false, true] {
                let mut app = named_input_fixture(kind);
                let separator = if vertical { ";" } else { "," };
                let array = |items: &[&str]| format!("{{{}}}", items.join(separator));
                define_chart_name(
                    &mut app,
                    "配列項目",
                    None,
                    &array(&[
                        "\"日本語 \"\"引用\"\"\"",
                        "\"中文\"",
                        "\"한국어\"",
                        "\"Tiếng Việt\"",
                    ]),
                );
                define_chart_name(&mut app, "配列横軸", None, &array(&["1", "2", "3", "4"]));
                define_chart_name(&mut app, "配列値", None, &array(&["9", "9", "9", "9"]));
                define_chart_name(
                    &mut app,
                    "配列値",
                    Some(0),
                    &array(&["10", "20", "30", "40"]),
                );
                define_chart_name(&mut app, "配列サイズ", None, &array(&["4", "3", "2", "1"]));
                let _ = app.update(Message::ChartSelect(0));
                let numeric = matches!(kind, "散布図" | "バブル");
                let category = if numeric {
                    "配列横軸"
                } else {
                    "配列項目"
                };
                if kind == "バブル" {
                    let _ = app.update(Message::BubbleSizeRange("配列サイズ".into()));
                }
                let history = app.tabs[0].undo.len();
                input_chart_names(&mut app, category, "配列値");
                assert_eq!(
                    app.tabs[0].undo.len(),
                    history + 1,
                    "{kind}/{vertical}: {}",
                    app.status
                );
                input_chart_names(&mut app, category, "配列値");
                assert_eq!(app.tabs[0].undo.len(), history + 1);
                let _ = app.update(Message::Undo);
                let _ = app.update(Message::Redo);
                let path = std::env::temp_dir().join(format!(
                    "wxele-array-series-{kind}-{vertical}-{}.xlsx",
                    new_chart_id()
                ));
                for step in 0..2 {
                    if step == 1 {
                        let key = crate::defined_names::Key {
                            name: "配列値".into(),
                            scope: Some(0),
                        };
                        crate::defined_names::apply(
                            app.doc_mut(),
                            Some(&key),
                            crate::defined_names::Entry {
                                key: key.clone(),
                                formula: Some(array(&["40", "30", "20", "10"])),
                                hidden: false,
                            },
                        )
                        .unwrap();
                    }
                    formats::save(app.doc_mut(), &path).unwrap();
                    app.tabs[0].doc = formats::open(&path).unwrap();
                    let _ = app.update(Message::ChartSelect(0));
                    assert_eq!(app.scatter_series_ranges, [category, "配列値"]);
                    if kind == "バブル" {
                        assert_eq!(app.bubble_size_range, "配列サイズ");
                    }
                    let Content::Sheets(sheets) = &app.doc().content else {
                        panic!()
                    };
                    let chart = &sheets[0].charts[0];
                    let xml = formats::xml_for_structural_edit(&String::from_utf8_lossy(
                        chart.source_xml.as_deref().unwrap(),
                    ))
                    .unwrap();
                    let mut refs = Vec::new();
                    xml.all("numRef", &mut refs);
                    let cache = refs
                        .iter()
                        .find(|node| node.child("f").is_some_and(|f| f.text() == "配列値"))
                        .unwrap()
                        .child("numCache")
                        .unwrap();
                    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("4"));
                    assert_eq!(
                        cache
                            .elements()
                            .filter(|node| node.local() == "pt")
                            .map(|node| node.child("v").unwrap().text())
                            .collect::<Vec<_>>(),
                        if step == 0 {
                            ["10", "20", "30", "40"]
                        } else {
                            ["40", "30", "20", "10"]
                        }
                    );
                    let mut engine = TextEngine::default();
                    let page = layout::chart_surface_in_workbook(
                        &sheets[0],
                        sheets,
                        chart,
                        &mut engine,
                        500.,
                        350.,
                    );
                    let text: String = page
                        .draws
                        .iter()
                        .filter_map(|draw| match draw {
                            layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                            _ => None,
                        })
                        .collect();
                    if !numeric {
                        assert!(
                            text.contains("日本語") && text.contains("Tiếng Việt"),
                            "{kind}: {text}"
                        );
                    }
                    if let Some(directory) = std::env::var_os("WXELE_ARRAY_SERIES_ARTIFACTS") {
                        let directory = PathBuf::from(directory);
                        std::fs::create_dir_all(&directory).unwrap();
                        let name = format!("配列名-{kind}-{vertical}-{step}");
                        std::fs::copy(&path, directory.join(format!("{name}.xlsx"))).unwrap();
                        assert_eq!(
                            crate::pdf::export(
                                std::slice::from_ref(&page),
                                &mut engine,
                                &directory.join(format!("{name}.pdf"))
                            )
                            .unwrap(),
                            0
                        );
                        let (w, h, rgba) = engine.raster(&page, 1.5);
                        ::image::save_buffer(
                            directory.join(format!("{name}.png")),
                            &rgba,
                            w,
                            h,
                            ::image::ColorType::Rgba8,
                        )
                        .unwrap();
                    }
                }
                std::fs::remove_file(path).unwrap();
            }
        }
    }

    #[test]
    fn calculated_array_names_keep_sparse_numeric_positions_and_reject_rectangles() {
        let mut app = named_input_fixture("棒");
        define_chart_name(
            &mut app,
            "配列項目",
            None,
            "{\"東京😀\",\"中文\",\"한국어\",\"Tiếng Việt\"}",
        );
        define_chart_name(&mut app, "元配列", None, "{10,#N/A,\"文字\",40}");
        define_chart_name(&mut app, "配列値", None, "TRANSPOSE(元配列)");
        define_chart_name(&mut app, "矩形配列", None, "{1,2;3,4}");
        let _ = app.update(Message::ChartSelect(0));
        input_chart_names(&mut app, "配列項目", "配列値");
        assert_eq!(app.scatter_series_ranges, ["配列項目", "配列値"]);
        let path = std::env::temp_dir().join(format!("wxele-sparse-array-{}.xlsx", new_chart_id()));
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let xml = app
            .doc()
            .package
            .as_ref()
            .unwrap()
            .get(sheets[0].charts[0].source_part.as_deref().unwrap())
            .unwrap();
        let mut refs = Vec::new();
        xml.all("numRef", &mut refs);
        let cache = refs
            .iter()
            .find(|node| node.child("f").is_some_and(|f| f.text() == "配列値"))
            .unwrap()
            .child("numCache")
            .unwrap();
        assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("4"));
        assert_eq!(
            cache
                .elements()
                .filter(|node| node.local() == "pt")
                .map(|node| (node.attr("idx").unwrap(), node.child("v").unwrap().text()))
                .collect::<Vec<_>>(),
            [("0", "10".into()), ("1", "#N/A".into()), ("3", "40".into())]
        );
        let before = serde_json::to_value(app.doc()).unwrap();
        let history = app.tabs[0].undo.len();
        for values in ["矩形配列", "定義なし", "42"] {
            input_chart_names(&mut app, "配列項目", values);
            assert_eq!(serde_json::to_value(app.doc()).unwrap(), before);
            assert_eq!(app.tabs[0].undo.len(), history);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn scalar_numeric_names_edit_scatter_and_bubble_points() {
        for kind in ["散布図", "バブル"] {
            let mut app = named_input_fixture(kind);
            for (name, value) in [
                ("一点横軸", "2"),
                ("一点縦軸", "42"),
                ("一点サイズ", "10"),
                ("文字定数", "\"日本語\""),
            ] {
                define_chart_name(&mut app, name, None, value);
            }
            if kind == "バブル" {
                let _ = app.update(Message::BubbleSizeRange("一点サイズ".into()));
            }
            let history = app.tabs[0].undo.len();
            input_chart_names(&mut app, "一点横軸", "一点縦軸");
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                app.status
            );
            input_chart_names(&mut app, "一点横軸", "一点縦軸");
            assert_eq!(app.tabs[0].undo.len(), history + 1);
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Redo);
            let path = std::env::temp_dir().join(format!(
                "wxele-numeric-scalar-{kind}-{}.xlsx",
                new_chart_id()
            ));
            formats::save(app.doc_mut(), &path).unwrap();
            app.tabs[0].doc = formats::open(&path).unwrap();
            let _ = app.update(Message::ChartSelect(0));
            assert_eq!(app.scatter_series_ranges, ["一点横軸", "一点縦軸"]);
            if kind == "バブル" {
                assert_eq!(app.bubble_size_range, "一点サイズ");
            }
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            let xml = formats::xml_for_structural_edit(&String::from_utf8_lossy(
                sheets[0].charts[0].source_xml.as_deref().unwrap(),
            ))
            .unwrap();
            let mut refs = Vec::new();
            xml.all("numRef", &mut refs);
            for (name, expected) in [("一点横軸", "2"), ("一点縦軸", "42"), ("一点サイズ", "10")]
            {
                if kind != "バブル" && name == "一点サイズ" {
                    continue;
                }
                let cache = refs
                    .iter()
                    .find(|node| node.child("f").is_some_and(|f| f.text() == name))
                    .unwrap()
                    .child("numCache")
                    .unwrap();
                assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("1"));
                assert_eq!(
                    cache.child("pt").unwrap().child("v").unwrap().text(),
                    expected
                );
            }
            let before = serde_json::to_value(app.doc()).unwrap();
            let history = app.tabs[0].undo.len();
            for input in [
                ["文字定数", "一点縦軸"],
                ["一点横軸", "文字定数"],
                ["横軸名", "一点縦軸"],
            ] {
                input_chart_names(&mut app, input[0], input[1]);
                assert_eq!(serde_json::to_value(app.doc()).unwrap(), before);
                assert_eq!(app.tabs[0].undo.len(), history);
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn scalar_named_series_inputs_roundtrip_recalculate_and_preserve_history() {
        for kind in ["棒", "横棒", "折れ線", "面", "レーダー", "円", "ドーナツ"] {
            let mut app = named_input_fixture(kind);
            define_chart_name(&mut app, "単一項目", None, "\"東京の売上\"");
            define_chart_name(&mut app, "単一値", None, "9");
            define_chart_name(&mut app, "単一値", Some(0), "42");
            let _ = app.update(Message::ChartSelect(0));
            let history = app.tabs[0].undo.len();
            input_chart_names(&mut app, " = 単一項目 ", "単一値");
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                app.status
            );
            assert_named_series(&app, kind, ["単一項目", "単一値"]);
            input_chart_names(&mut app, "単一項目", "単一値");
            assert_eq!(app.tabs[0].undo.len(), history + 1);
            let _ = app.update(Message::Undo);
            assert_ne!(app.scatter_series_ranges[1], "単一値");
            let _ = app.update(Message::Redo);
            assert_named_series(&app, kind, ["単一項目", "単一値"]);
            let path =
                std::env::temp_dir().join(format!("wxele-scalar-{kind}-{}.xlsx", new_chart_id()));
            for expected in ["42", "84"] {
                if expected == "84" {
                    let key = crate::defined_names::Key {
                        name: "単一値".into(),
                        scope: Some(0),
                    };
                    crate::defined_names::apply(
                        app.doc_mut(),
                        Some(&key),
                        crate::defined_names::Entry {
                            key: key.clone(),
                            formula: Some("84".into()),
                            hidden: false,
                        },
                    )
                    .unwrap();
                }
                formats::save(app.doc_mut(), &path).unwrap();
                app.tabs[0].doc = formats::open(&path).unwrap();
                let _ = app.update(Message::ChartSelect(0));
                assert_named_series(&app, kind, ["単一項目", "単一値"]);
                let Content::Sheets(sheets) = &app.doc().content else {
                    panic!()
                };
                let chart = &sheets[0].charts[0];
                let xml = formats::xml_for_structural_edit(&String::from_utf8_lossy(
                    chart.source_xml.as_deref().unwrap(),
                ))
                .unwrap();
                for (tag, name, cache, value) in [
                    ("strRef", "単一項目", "strCache", "東京の売上"),
                    ("numRef", "単一値", "numCache", expected),
                ] {
                    let mut refs = Vec::new();
                    xml.all(tag, &mut refs);
                    let reference = refs
                        .into_iter()
                        .find(|node| node.child("f").is_some_and(|f| f.text() == name))
                        .unwrap();
                    let cache = reference.child(cache).unwrap();
                    assert_eq!(cache.child("ptCount").unwrap().attr("val"), Some("1"));
                    assert_eq!(
                        cache.child("pt").unwrap().child("v").unwrap().text(),
                        value,
                        "{kind}"
                    );
                }
                let mut engine = TextEngine::default();
                let page = layout::chart_surface_in_workbook(
                    &sheets[0],
                    sheets,
                    chart,
                    &mut engine,
                    500.,
                    350.,
                );
                let text: String = page
                    .draws
                    .iter()
                    .filter_map(|draw| match draw {
                        layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect();
                assert!(text.contains("東京の売上"), "{kind}: {text}");
                if let Some(directory) = std::env::var_os("WXELE_SCALAR_SERIES_ARTIFACTS") {
                    let directory = PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let name = format!("定数名-{kind}-{expected}");
                    std::fs::copy(&path, directory.join(format!("{name}.xlsx"))).unwrap();
                    assert_eq!(
                        crate::pdf::export(
                            std::slice::from_ref(&page),
                            &mut engine,
                            &directory.join(format!("{name}.pdf"))
                        )
                        .unwrap(),
                        0
                    );
                    let (w, h, rgba) = engine.raster(&page, 1.5);
                    ::image::save_buffer(
                        directory.join(format!("{name}.png")),
                        &rgba,
                        w,
                        h,
                        ::image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
            // Either side can remain a real one-cell range. Text-valued names
            // are valid categories, but must not become numeric value points.
            input_chart_names(&mut app, "Sheet1!A2:A2", "単一値");
            assert_eq!(app.scatter_series_ranges[1], "単一値");
            input_chart_names(&mut app, "単一項目", "Sheet1!B2:B2");
            assert_eq!(app.scatter_series_ranges[0], "単一項目");
            let before = serde_json::to_value(app.doc()).unwrap();
            let history = app.tabs[0].undo.len();
            for input in [
                ["単一項目", "項目名"],
                ["単一項目", "単一項目"],
                ["項目名", "単一値"],
            ] {
                input_chart_names(&mut app, input[0], input[1]);
                assert_eq!(
                    serde_json::to_value(app.doc()).unwrap(),
                    before,
                    "{kind}: {input:?}"
                );
                assert_eq!(app.tabs[0].undo.len(), history);
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn named_series_inputs_preserve_scope_names_undo_and_saved_caches() {
        for kind in ["棒", "横棒", "折れ線", "面", "レーダー", "散布図", "バブル"]
        {
            let mut app = named_input_fixture(kind);
            let categories = if matches!(kind, "散布図" | "バブル") {
                "横軸名"
            } else {
                "項目名"
            };
            let history = app.tabs[0].undo.len();
            if kind == "バブル" {
                let _ = app.update(Message::BubbleSizeRange("サイズ名".into()));
            }
            input_chart_names(&mut app, categories, " = 値名 ");
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                app.status
            );
            assert_named_series(&app, kind, [categories, "値名"]);
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].resolved_reference("値名"),
                Some(&crate::chart_names::Value::Range {
                    sheet: "Sheet1".into(),
                    area: (2, 4, 5, 4)
                })
            );
            let _ = app.update(Message::ApplyScatterSeriesRanges);
            assert_eq!(app.tabs[0].undo.len(), history + 1, "{kind} repeated input");
            let _ = app.update(Message::Undo);
            assert_ne!(app.scatter_series_ranges[1], "値名");
            let _ = app.update(Message::Redo);
            assert_named_series(&app, kind, [categories, "値名"]);
            let qualifier = format!("'{}'!値名", app.doc().title.replace('\'', "''"));
            input_chart_names(&mut app, categories, &qualifier);
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            assert_eq!(
                sheets[0].charts[0].resolved_reference(&qualifier),
                Some(&crate::chart_names::Value::Range {
                    sheet: "Sheet1".into(),
                    area: (2, 3, 5, 3)
                }),
                "{kind}: {}",
                app.status
            );
            let path = std::env::temp_dir()
                .join(format!("wxele-named-series-{kind}-{}.xlsx", new_chart_id()));
            formats::save(app.doc_mut(), &path).unwrap();
            let saved_formula = format!("'{}'!値名", path.file_name().unwrap().to_string_lossy());
            app.tabs[0].doc = formats::open(&path).unwrap();
            let _ = app.update(Message::ChartSelect(0));
            assert_named_series(&app, kind, [categories, &saved_formula]);
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            let chart = &sheets[0].charts[0];
            let xml = formats::xml_for_structural_edit(&String::from_utf8_lossy(
                chart.source_xml.as_deref().unwrap(),
            ))
            .unwrap();
            let mut formulas = Vec::new();
            xml.all("f", &mut formulas);
            assert!(formulas.iter().any(|node| node.text() == saved_formula));
            let mut references = Vec::new();
            xml.all("numRef", &mut references);
            let cache = references
                .iter()
                .find(|reference| {
                    reference
                        .child("f")
                        .is_some_and(|f| f.text() == saved_formula)
                })
                .and_then(|reference| reference.child("numCache"))
                .expect("the edited value reference must have its own cache");
            assert_eq!(
                cache
                    .elements()
                    .filter(|node| node.local() == "pt")
                    .map(|node| node.child("v").unwrap().text())
                    .collect::<Vec<_>>(),
                ["3", "4", "5", "6"],
                "{kind}"
            );
            if let Some(directory) = std::env::var_os("WXELE_NAMED_SERIES_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                formats::save(
                    app.doc_mut(),
                    &directory.join(format!("名前を入力した{kind}グラフ.xlsx")),
                )
                .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn dynamic_named_series_inputs_follow_range_size_and_print_categories() {
        let mut app = named_input_fixture("棒");
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 5).input = "4".into();
        define_chart_name(
            &mut app,
            "可変項目",
            None,
            "OFFSET(Sheet1!$A$2,0,0,Sheet1!$E$1,1)",
        );
        define_chart_name(
            &mut app,
            "可変値",
            None,
            "OFFSET(Sheet1!$C$2,0,0,Sheet1!$E$1,1)",
        );
        let _ = app.update(Message::ChartSelect(0));
        input_chart_names(&mut app, "可変項目", "可変値");
        assert_named_series(&app, "棒", ["可変項目", "可変値"]);
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 5).input = "3".into();
        app.doc_mut().recalculate();
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let source = formats::workbook_chart_series_sources(&sheets[0].charts[0], &sheets[0])
            .remove(0)
            .unwrap();
        assert_eq!(source.categories.unwrap().area, (2, 1, 4, 1));
        assert_eq!(source.values.unwrap().area, (2, 3, 4, 3));
        let text: String = layout::chart_surface_in_workbook(
            &sheets[0],
            sheets,
            &sheets[0].charts[0],
            &mut TextEngine::default(),
            500.,
            350.,
        )
        .draws
        .iter()
        .filter_map(|draw| match draw {
            layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
        assert!(
            text.contains("日本語") && text.contains("中文") && text.contains("한국어"),
            "{text}"
        );
        let path =
            std::env::temp_dir().join(format!("wxele-dynamic-series-{}.xlsx", new_chart_id()));
        formats::save(app.doc_mut(), &path).unwrap();
        app.tabs[0].doc = formats::open(&path).unwrap();
        let _ = app.update(Message::ChartSelect(0));
        assert_named_series(&app, "棒", ["可変項目", "可変値"]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pie_and_doughnut_named_sources_follow_the_selected_ring_and_saved_cache() {
        for kind in ["円", "ドーナツ"] {
            let mut app = named_input_fixture(kind);
            let qualifier = format!("'{}'!値名", app.doc().title.replace('\'', "''"));
            let values = if kind == "円" {
                vec!["値名".to_string()]
            } else {
                vec!["値名".into(), qualifier, "横軸名".into()]
            };
            for (ring, value) in values.iter().enumerate() {
                let _ = app.update(Message::ChartSeriesChoice(format!("{}:", ring + 1)));
                assert_eq!(app.pie_edit_ring, ring);
                let before = app.tabs[0].undo.len();
                input_chart_names(&mut app, "項目名", value);
                assert!(app.doc().dirty);
                assert_eq!(
                    app.tabs[0].undo.len(),
                    before + 1,
                    "{kind} ring {ring}: {}",
                    app.status
                );
                assert_eq!(app.scatter_series_ranges, ["項目名", value.as_str()]);
                let _ = app.update(Message::ApplyScatterSeriesRanges);
                assert_eq!(app.tabs[0].undo.len(), before + 1, "{kind} repeated input");
            }
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Redo);
            for (ring, value) in values.iter().enumerate() {
                let _ = app.update(Message::ChartSeriesChoice(format!("{}:", ring + 1)));
                assert_eq!(
                    app.scatter_series_ranges,
                    ["項目名", value.as_str()],
                    "{kind} ring {ring}"
                );
            }
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            let text: String = layout::chart_surface_in_workbook(
                &sheets[0],
                sheets,
                &sheets[0].charts[0],
                &mut TextEngine::default(),
                500.,
                350.,
            )
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
            assert!(
                text.contains("日本語")
                    && text.contains("中文")
                    && text.contains("한국어")
                    && text.contains("Tiếng Việt"),
                "{kind}: {text}"
            );
            let path = std::env::temp_dir()
                .join(format!("wxele-named-pie-{kind}-{}.xlsx", new_chart_id()));
            formats::save(app.doc_mut(), &path).unwrap();
            app.tabs[0].doc = formats::open(&path).unwrap();
            let _ = app.update(Message::ChartSelect(0));
            for (ring, value) in values.iter().enumerate() {
                let _ = app.update(Message::ChartSeriesChoice(format!("{}:", ring + 1)));
                let value = if ring == 1 {
                    format!("'{}'!値名", path.file_name().unwrap().to_string_lossy())
                } else {
                    value.clone()
                };
                assert_eq!(
                    app.scatter_series_ranges,
                    ["項目名", &value],
                    "{kind} ring {ring} after reopen"
                );
                let Content::Sheets(sheets) = &app.doc().content else {
                    panic!()
                };
                let chart = &sheets[0].charts[0];
                let xml = formats::xml_for_structural_edit(&String::from_utf8_lossy(
                    chart.source_xml.as_deref().unwrap(),
                ))
                .unwrap();
                let group = xml
                    .child("chart")
                    .unwrap()
                    .child("plotArea")
                    .unwrap()
                    .child(if kind == "円" {
                        "pieChart"
                    } else {
                        "doughnutChart"
                    })
                    .unwrap();
                let member = group
                    .elements()
                    .filter(|node| node.local() == "ser")
                    .nth(ring)
                    .unwrap();
                assert_eq!(
                    member
                        .child("cat")
                        .unwrap()
                        .child("strRef")
                        .unwrap()
                        .child("f")
                        .unwrap()
                        .text(),
                    "項目名"
                );
                let reference = member.child("val").unwrap().child("numRef").unwrap();
                assert_eq!(reference.child("f").unwrap().text(), value);
                let points: Vec<_> = reference
                    .child("numCache")
                    .unwrap()
                    .elements()
                    .filter(|node| node.local() == "pt")
                    .map(|node| node.child("v").unwrap().text())
                    .collect();
                let expected = match ring {
                    0 => ["4", "5", "6", "7"],
                    1 => ["3", "4", "5", "6"],
                    _ => ["2", "3", "4", "5"],
                };
                assert_eq!(points, expected, "{kind} ring {ring}");
            }
            if let Some(directory) = std::env::var_os("WXELE_PIE_NAMES_ARTIFACTS") {
                let directory = PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                formats::save(
                    app.doc_mut(),
                    &directory.join(format!("名前を指定した{kind}.xlsx")),
                )
                .unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn unsaved_pie_sources_accept_independent_ranges_and_first_save() {
        for kind in ["円", "ドーナツ"] {
            let mut app = fixture();
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].charts.clear();
            app.range = "A2:B5".into();
            let _ = app.update(Message::ChartKind(kind.into()));
            let _ = app.update(Message::Chart);
            let _ = app.update(Message::ChartSelect(0));
            let history = app.tabs[0].undo.len();
            input_chart_names(&mut app, "A2:A5", "C2:C5");
            assert_eq!(
                app.tabs[0].undo.len(),
                history + 1,
                "{kind}: {}",
                app.status
            );
            let Content::Sheets(sheets) = &app.doc().content else {
                panic!()
            };
            let source = formats::workbook_chart_series_sources(&sheets[0].charts[0], &sheets[0])
                .remove(0)
                .unwrap();
            assert_eq!(source.values.unwrap().area, (2, 3, 5, 3));
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Redo);
            let path = std::env::temp_dir()
                .join(format!("wxele-unsaved-pie-{kind}-{}.xlsx", new_chart_id()));
            formats::save(app.doc_mut(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let ranges = formats::referenced_series_ranges(&sheets[0].charts[0], &sheets[0], 0)
                .unwrap()
                .0;
            assert_eq!(ranges, ["'Sheet1'!A2:A5", "'Sheet1'!C2:C5"]);
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn pie_source_input_preserves_pending_styles_and_ring_reordering() {
        let mut app = named_input_fixture("ドーナツ");
        let _ = app.update(Message::ChartHole("62".into()));
        let _ = app.update(Message::ChartPieAngle("75".into()));
        let _ = app.update(Message::PieExplosionDraft(false, "12".into()));
        let _ = app.update(Message::ApplyPieExplosion(false));
        input_chart_names(&mut app, "項目名", "値名");
        let _ = app.update(Message::ChartSeriesChoice("2:".into()));
        let _ = app.update(Message::PieRingNameDraft("外側🍵".into()));
        let _ = app.update(Message::ApplyPieRingName(false));
        let qualifier = format!("'{}'!値名", app.doc().title.replace('\'', "''"));
        input_chart_names(&mut app, "項目名", &qualifier);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(
            (
                chart.pie.hole_size,
                chart.pie.first_angle,
                chart.pie.explosion
            ),
            (62, 75, 12)
        );
        assert_eq!(chart.pie.doughnut_rings[0].name, "外側🍵");
        let _ = app.update(Message::MovePieRing(false));
        assert_eq!(app.pie_edit_ring, 0);
        assert_eq!(app.scatter_series_ranges, ["項目名", &qualifier]);
        input_chart_names(&mut app, "項目名", "横軸名");
        let _ = app.update(Message::ChartSeriesChoice("2:".into()));
        assert_eq!(app.scatter_series_ranges, ["項目名", "値名"]);
        let _ = app.update(Message::ChartSeriesChoice("3:".into()));
        let _ = app.update(Message::RemovePieRing);
        let _ = app.update(Message::PieRingRangeDraft("A2:B5".into()));
        let _ = app.update(Message::AddPieRing);
        assert_eq!(app.pie_edit_ring, 2);
        input_chart_names(&mut app, "項目名", "横軸名");
        let path =
            std::env::temp_dir().join(format!("wxele-pie-pending-sources-{}.xlsx", new_chart_id()));
        formats::save(app.doc_mut(), &path).unwrap();
        app.tabs[0].doc = formats::open(&path).unwrap();
        let _ = app.update(Message::ChartSelect(0));
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!((chart.pie.hole_size, chart.pie.first_angle), (62, 75));
        assert_eq!(chart.pie.series_name.as_deref(), Some("外側🍵"));
        assert_eq!(chart.pie.doughnut_rings[0].explosion, 12);
        assert_eq!(chart.pie.doughnut_rings.len(), 2);
        for (ring, expected) in ["横軸名", "値名", "横軸名"].into_iter().enumerate() {
            let _ = app.update(Message::ChartSeriesChoice(format!("{}:", ring + 1)));
            assert_eq!(app.scatter_series_ranges, ["項目名", expected]);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_and_read_only_pie_source_inputs_preserve_document_and_history() {
        for kind in ["円", "ドーナツ"] {
            let mut app = named_input_fixture(kind);
            define_chart_name(&mut app, "定数名", None, "42");
            define_chart_name(&mut app, "短い名", None, "Sheet1!$C$2:$C$3");
            let _ = app.update(Message::ChartSelect(0));
            let history = app.tabs[0].undo.len();
            let before = serde_json::to_value(app.doc()).unwrap();
            for invalid in ["未定義名", "定数名", "短い名", "'外部.xlsx'!値名"] {
                input_chart_names(&mut app, "項目名", invalid);
                assert_eq!(
                    serde_json::to_value(app.doc()).unwrap(),
                    before,
                    "{kind}: {invalid}"
                );
                assert_eq!(app.tabs[0].undo.len(), history);
            }
            app.doc_mut().read_only = true;
            let before = serde_json::to_value(app.doc()).unwrap();
            input_chart_names(&mut app, "項目名", "値名");
            assert_eq!(serde_json::to_value(app.doc()).unwrap(), before);
            assert_eq!(app.tabs[0].undo.len(), history);
        }
    }

    #[test]
    fn unsaved_two_column_chart_accepts_independent_sources_before_its_first_save() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].charts.clear();
        app.range = "A2:B5".into();
        let _ = app.update(Message::Chart);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert!(sheets[0].charts[0].series.is_empty());
        assert!(sheets[0].charts[0].source_xml.is_none());
        let _ = app.update(Message::ChartSelect(0));
        let history = app.tabs[0].undo.len();
        input_chart_names(&mut app, "A2:A5", "C2:C5");
        assert_eq!(app.tabs[0].undo.len(), history + 1, "{}", app.status);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(chart.series.len(), 1);
        assert!(chart.series[0].range.is_none());
        let source = formats::workbook_chart_series_sources(chart, &sheets[0])
            .remove(0)
            .unwrap();
        assert_eq!(source.categories.unwrap().area, (2, 1, 5, 1));
        assert_eq!(source.values.unwrap().area, (2, 3, 5, 3));
        let _ = app.update(Message::Undo);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert!(sheets[0].charts[0].series.is_empty());
        let _ = app.update(Message::Redo);
        let path = std::env::temp_dir().join(format!(
            "wxele-unsaved-single-series-{}.xlsx",
            new_chart_id()
        ));
        formats::save(app.doc_mut(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].charts[0].series.len(), 1);
        assert_eq!(
            sheets[0].charts[0].series[0].range.as_deref(),
            Some("A2:C5")
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_or_read_only_named_series_inputs_do_not_change_document_or_history() {
        let mut app = named_input_fixture("棒");
        define_chart_name(&mut app, "定数名", None, "42");
        define_chart_name(&mut app, "短い名", None, "Sheet1!$C$2:$C$3");
        define_chart_name(&mut app, "大範囲名", None, "Sheet1!$C$1:$C$20000");
        define_chart_name(&mut app, "矩形名", None, "Sheet1!$C$2:$D$5");
        define_chart_name(&mut app, "壊れた名", None, "#REF!");
        let _ = app.update(Message::ChartSelect(0));
        let before = serde_json::to_value(app.doc()).unwrap();
        let history = app.tabs[0].undo.len();
        for invalid in [
            "未定義名",
            "定数名",
            "短い名",
            "大範囲名",
            "矩形名",
            "壊れた名",
            "'外部.xlsm'!値名",
        ] {
            input_chart_names(&mut app, "項目名", invalid);
            assert_eq!(
                serde_json::to_value(app.doc()).unwrap(),
                before,
                "{invalid}"
            );
            assert_eq!(app.tabs[0].undo.len(), history, "{invalid}");
        }
        app.doc_mut().read_only = true;
        let before = serde_json::to_value(app.doc()).unwrap();
        input_chart_names(&mut app, "項目名", "値名");
        assert_eq!(serde_json::to_value(app.doc()).unwrap(), before);
        assert_eq!(app.tabs[0].undo.len(), history);
    }

    #[test]
    fn chart_trendline_ribbon_creates_edits_and_removes_saved_curve() {
        let mut app = fixture();
        let path =
            std::env::temp_dir().join(format!("wxele-trendline-ui-{}.xlsx", std::process::id()));
        let _ = app.update(Message::ChartTrendlineType("多項式"));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::Count,
            "７".into(),
        ));
        let _ = app.update(Message::ApplyChartTrendline);
        assert!(app.current_chart_series().unwrap().trendlines.is_empty());
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::Count,
            "３".into(),
        ));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::Name,
            "販売予測".into(),
        ));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::Forward,
            "１．５".into(),
        ));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::Color,
            "#854826".into(),
        ));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::Width,
            "2.5".into(),
        ));
        let _ = app.update(Message::ChartTrendlineDash(CUSTOM_MARKER_DASH));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::CustomDash,
            "400:300".into(),
        ));
        let _ = app.update(Message::ChartTrendlineShowEquation(true));
        let _ = app.update(Message::ChartTrendlineShowRSquared(true));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::LabelLayout,
            "20, 10, 40, 20".into(),
        ));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::LabelNumberFormat,
            "0.0000".into(),
        ));
        let _ = app.update(Message::ApplyChartTrendline);
        formats::save(app.doc_mut(), &path).unwrap();
        let line = app.current_chart_series().unwrap().trendlines.remove(0);
        assert_eq!(line.regression, ChartRegression::Polynomial(3));
        assert_eq!(line.forward.as_deref(), Some("1.5"));
        assert!(line.show_equation && line.show_r_squared);
        assert_eq!(line.label_number_format.as_deref(), Some("0.0000"));
        assert_eq!(
            trendline_label_layout_draft(line.label_layout),
            "20, 10, 40, 20"
        );
        let style = line.line.clone().unwrap();
        assert_eq!(style.color, Some([133, 72, 38, 255]));
        assert_eq!(style.outline.width_emu, Some(31_750));
        assert_eq!(style.outline.custom_dash, Some(vec![[400_000, 300_000]]));

        let choice = trendline_choices(std::slice::from_ref(&line)).remove(1);
        let _ = app.update(Message::ChartTrendlineSelect(choice));
        assert!(app.chart_trendline.show_equation && app.chart_trendline.show_r_squared);
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::LabelNumberFormat,
            String::new(),
        ));
        let _ = app.update(Message::ApplyChartTrendline);
        formats::save(app.doc_mut(), &path).unwrap();
        let line = app.current_chart_series().unwrap().trendlines.remove(0);
        assert_eq!(line.label_number_format, None);
        assert_eq!(
            trendline_label_layout_draft(line.label_layout),
            "20, 10, 40, 20"
        );
        let choice = trendline_choices(std::slice::from_ref(&line)).remove(1);
        let _ = app.update(Message::ChartTrendlineSelect(choice));
        let _ = app.update(Message::ChartTrendlineShowEquation(false));
        let _ = app.update(Message::ChartTrendlineDraft(
            TrendlineField::LabelLayout,
            String::new(),
        ));
        let _ = app.update(Message::ApplyChartTrendline);
        formats::save(app.doc_mut(), &path).unwrap();
        let line = app.current_chart_series().unwrap().trendlines.remove(0);
        assert!(!line.show_equation && line.show_r_squared);
        assert_eq!(line.label_layout, [None; 4]);
        let choice = trendline_choices(std::slice::from_ref(&line)).remove(1);
        let _ = app.update(Message::ChartTrendlineSelect(choice));
        let _ = app.update(Message::ChartTrendlineType("移動平均"));
        let _ = app.update(Message::ApplyChartTrendline);
        formats::save(app.doc_mut(), &path).unwrap();
        let line = app.current_chart_series().unwrap().trendlines.remove(0);
        assert_eq!(line.period, Some(2));
        assert_eq!(line.name.as_deref(), Some("販売予測"));
        assert_eq!(line.forward, None);
        assert!(!line.show_equation && !line.show_r_squared);
        assert_eq!(line.line, Some(style));

        let choice = trendline_choices(std::slice::from_ref(&line)).remove(1);
        let _ = app.update(Message::ChartTrendlineSelect(choice));
        let _ = app.update(Message::RemoveChartTrendline);
        formats::save(app.doc_mut(), &path).unwrap();
        assert!(app.current_chart_series().unwrap().trendlines.is_empty());
        let _ = app.update(Message::Undo);
        assert_eq!(app.current_chart_series().unwrap().trendlines[0], line);
        formats::save(app.doc_mut(), &path).unwrap();
        assert_eq!(app.current_chart_series().unwrap().trendlines[0], line);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn bubble_point_formatting_can_be_edited_and_saved() {
        let mut app = named_input_fixture("バブル");
        let path = std::env::temp_dir().join(format!(
            "wxele-bubble-point-ui-{}.xlsx",
            std::process::id()
        ));
        formats::save(app.doc_mut(), &path).unwrap();
        let _ = app.update(Message::ChartBarPointIndex("2".into()));
        let _ = app.update(Message::ChartBarPointColor("#34567880".into()));
        let _ = app.update(Message::ChartBarPointOutline(0, "#801020".into()));
        let _ = app.update(Message::ChartBarPointOutline(1, "2".into()));
        let _ = app.update(Message::ApplyChartBarPointFill);
        let edited = app.current_chart_series().unwrap();
        assert_eq!(edited.point_fills[&1], [52, 86, 120, 128]);
        assert_eq!(edited.point_outlines[&1].outline.width_emu, Some(25_400));
        let _ = app.update(Message::Undo);
        assert!(app.current_chart_series().unwrap().point_fills.is_empty());
        let _ = app.update(Message::Redo);
        formats::save(app.doc_mut(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(sheets) = reopened.content else {
            panic!()
        };
        let series = &sheets[0].charts[0].series[0];
        assert_eq!(series.point_fills, edited.point_fills);
        assert_eq!(series.point_outlines, edited.point_outlines);
    }

    #[test]
    fn bar_point_fill_can_be_applied_cleared_and_undone() {
        let mut app = fixture();
        let path =
            std::env::temp_dir().join(format!("wxele-bar-point-ui-{}.xlsx", std::process::id()));
        formats::save(app.doc_mut(), &path).unwrap();
        let _ = app.update(Message::ChartBarPointIndex("2".into()));
        let _ = app.update(Message::ChartBarPointColor("#34567880".into()));
        let _ = app.update(Message::ApplyChartBarPointFill);
        let color = [52, 86, 120, 128];
        assert_eq!(app.current_chart_series().unwrap().point_fills[&1], color);
        formats::save(app.doc_mut(), &path).unwrap();
        let loaded = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &loaded.content else {
            panic!()
        };
        assert_eq!(sheets[0].charts[0].series[0].point_fills[&1], color);
        let _ = app.update(Message::ChartBarPointGradient(
            0,
            "0%:#FF0000,100%:#00339980".into(),
        ));
        let _ = app.update(Message::ChartBarPointGradient(2, "25%,75%".into()));
        let _ = app.update(Message::ChartBarPointOutline(0, "#24568A80".into()));
        let _ = app.update(Message::ChartBarPointOutline(1, "2".into()));
        let _ = app.update(Message::ChartBarPointDash(CUSTOM_MARKER_DASH));
        let _ = app.update(Message::ChartBarPointOutline(2, "400:300".into()));
        let _ = app.update(Message::ApplyChartBarPointFill);
        let series = app.current_chart_series().unwrap();
        let expected = series.point_gradients[&1].clone();
        let outline = series.point_outlines[&1].clone();
        assert_eq!(outline.color, Some([36, 86, 138, 128]));
        assert_eq!(outline.outline.width_emu, Some(25_400));
        assert_eq!(outline.outline.custom_dash, Some(vec![[400_000, 300_000]]));
        formats::save(app.doc_mut(), &path).unwrap();
        let loaded = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &loaded.content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(chart.series[0].point_gradients[&1], expected);
        assert_eq!(chart.series[0].point_outlines[&1], outline);
        assert!(!chart.series[0].point_fills.contains_key(&1));
        assert!(chart.series[0].fill_gradient.is_none());
        let mut engine = layout::TextEngine::default();
        let is_gradient = |draw: &layout::Draw| {
            matches!(draw,
            layout::Draw::GradientFill { geometry: layout::GradientGeometry::Radial { .. }, stops, .. }
                if stops == expected.stops())
        };
        let surface = layout::chart_surface(&sheets[0], chart, &mut engine, 400., 280.);
        assert_eq!(
            surface
                .draws
                .iter()
                .filter(|draw| is_gradient(draw))
                .count(),
            1
        );
        assert!(
            layout::pages(&loaded, &mut engine)
                .unwrap()
                .iter()
                .flat_map(|page| &page.draws)
                .any(is_gradient)
        );
        let _ = app.update(Message::ChartBarPointGradient(0, String::new()));
        let _ = app.update(Message::ChartBarPointOutline(0, String::new()));
        let _ = app.update(Message::ChartBarPointOutline(1, String::new()));
        let _ = app.update(Message::ChartBarPointDash(INHERIT_POINT_DASH));
        let _ = app.update(Message::ApplyChartBarPointFill);
        formats::save(app.doc_mut(), &path).unwrap();
        let loaded = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &loaded.content else {
            panic!()
        };
        assert!(!sheets[0].charts[0].series[0].point_fills.contains_key(&1));
        assert!(
            !sheets[0].charts[0].series[0]
                .point_outlines
                .contains_key(&1)
        );
        assert!(
            !sheets[0].charts[0].series[0]
                .point_gradients
                .contains_key(&1)
        );
        let _ = app.update(Message::Undo);
        assert_eq!(
            app.current_chart_series().unwrap().point_gradients[&1],
            expected
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn bar_series_paint_roundtrips_and_draws_bars_and_legend() {
        for kind in ["棒", "横棒"] {
            let mut app = fixture();
            let Content::Sheets(sheets) = &mut app.doc_mut().content else {
                panic!()
            };
            sheets[0].charts[0].kind = kind.into();
            sheets[0].charts[0].series_legend = true;
            app.sync_chart_series();
            let _ = app.update(Message::ChartSeriesGradientStops(
                "0%:#FF000080,100%:#003399".into(),
            ));
            let _ = app.update(Message::ApplyChartSeries);
            let expected = app.current_chart_series().unwrap().fill_gradient.unwrap();
            let path = std::env::temp_dir().join(format!(
                "wxele-bar-gradient-{kind}-{}.xlsx",
                std::process::id()
            ));
            formats::save(app.doc_mut(), &path).unwrap();
            let _ = app.update(Message::ChartSeriesOutlineColor("#12345680".into()));
            let _ = app.update(Message::ChartSeriesNegativeFill("#A1235680".into()));
            let _ = app.update(Message::ChartLineWidth("2.5".into()));
            let _ = app.update(Message::ChartLineDash(CUSTOM_MARKER_DASH));
            let _ = app.update(Message::ChartLineCustomDash("400:300".into()));
            let _ = app.update(Message::ApplyChartSeries);
            let outline = app.current_chart_series().unwrap().fill_outline.unwrap();
            assert_eq!(outline.color, Some([18, 52, 86, 128]));
            formats::save(app.doc_mut(), &path).unwrap();
            let loaded = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &loaded.content else {
                panic!()
            };
            let chart = &sheets[0].charts[0];
            assert_eq!(chart.kind, kind);
            assert_eq!(chart.series[0].fill_gradient.as_ref(), Some(&expected));
            assert_eq!(chart.series[0].fill_outline.as_ref(), Some(&outline));
            assert_eq!(chart.series[0].negative_fill, Some([161, 35, 86, 128]));
            let is_gradient = |draw: &layout::Draw, legend| {
                matches!(draw,
                    layout::Draw::GradientFill { bounds: [_, _, w, h], stops, clip_path: Some(_), .. }
                        if stops == expected.stops() && (*w == 8. && *h == 8.) == legend
                )
            };
            let mut engine = layout::TextEngine::default();
            let surface = layout::chart_surface(&sheets[0], chart, &mut engine, 400., 280.);
            assert!(surface.draws.iter().any(|draw| is_gradient(draw, true)));
            assert!(surface.draws.iter().any(|draw| is_gradient(draw, false)));
            let has_outline = |draw: &layout::Draw| {
                matches!(draw,
                    layout::Draw::Path { stroke: Some(stroke), .. }
                        if Some(stroke.color) == outline.color && stroke.width == 2.5 && !stroke.dash.is_empty()
                )
            };
            assert!(
                surface
                    .draws
                    .iter()
                    .filter(|draw| has_outline(draw))
                    .count()
                    > 1
            );
            let pages = layout::pages(&loaded, &mut engine).unwrap();
            assert!(
                pages
                    .iter()
                    .flat_map(|page| &page.draws)
                    .any(|draw| is_gradient(draw, false))
            );
            assert!(pages.iter().flat_map(|page| &page.draws).any(has_outline));
            let _ = app.update(Message::ChartSeriesGradientStops(String::new()));
            let _ = app.update(Message::ChartSeriesNegativeFill(String::new()));
            let _ = app.update(Message::ApplyChartSeries);
            formats::save(app.doc_mut(), &path).unwrap();
            let loaded = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &loaded.content else {
                panic!()
            };
            assert!(sheets[0].charts[0].series[0].fill_gradient.is_none());
            assert!(sheets[0].charts[0].series[0].negative_fill.is_none());
            assert_eq!(
                sheets[0].charts[0].series[0].fill_outline.as_ref(),
                Some(&outline)
            );
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn chart_preset_color_survives_xlsx_round_trip_and_print_layout() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].charts[0].kind = "面".into();
        let mut package = formats::xlsx::write(app.doc_mut()).unwrap();
        let part = package
            .parts
            .keys()
            .find(|part| part.starts_with("xl/charts/") && part.ends_with(".xml"))
            .unwrap()
            .clone();
        let mut chart = package.get(&part).unwrap();
        let series = chart
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("areaChart")
            .unwrap()
            .child_mut("ser")
            .unwrap();
        let fill = series
            .child_mut("spPr")
            .unwrap()
            .child_mut("solidFill")
            .unwrap();
        fill.children.clear();
        fill.push(fill.new_child("prstClr").with("val", "dkBlue"));
        package.put(&part, &chart);
        let mut book = formats::xlsx::read(package).unwrap();
        let Content::Sheets(sheets) = &mut book.content else {
            panic!()
        };
        let chart = &mut sheets[0].charts[0];
        chart.title = "集計結果".into();
        chart.edits.title = true;

        let saved = formats::xlsx::write(&book).unwrap();
        let chart_xml = saved.get(&part).unwrap();
        let saved_fill = chart_xml
            .child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child("areaChart")
            .unwrap()
            .child("ser")
            .unwrap()
            .child("spPr")
            .unwrap()
            .child("solidFill")
            .unwrap();
        assert_eq!(
            saved_fill.child("prstClr").unwrap().attr("val"),
            Some("dkBlue")
        );
        let reopened = formats::xlsx::read(saved).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].charts[0].title, "集計結果");
        assert_eq!(sheets[0].charts[0].series[0].color, [0, 0, 139, 255]);
        let pages = layout::pages(&reopened, &mut layout::TextEngine::default()).unwrap();
        assert!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| matches!(
                    draw,
                    layout::Draw::Path {
                        fill: Some([0, 0, 139, 255]),
                        ..
                    }
                ))
        );
    }

    #[test]
    fn area_gradient_edits_roundtrip_and_can_return_to_solid() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].charts[0].kind = "面".into();
        app.sync_chart_series();
        let path = std::env::temp_dir().join(format!(
            "wxele-area-gradient-ui-{}.xlsx",
            std::process::id()
        ));
        formats::save(app.doc_mut(), &path).unwrap();
        let _ = app.update(Message::ChartSeriesGradientStops(
            "25%:#FF0000,100%:#003399".into(),
        ));
        let _ = app.update(Message::ApplyChartSeries);
        assert!(app.current_chart_series().unwrap().fill_gradient.is_none());
        let _ = app.update(Message::ChartSeriesGradientStops(
            "0%:#FF0000,25%:#80FF0080,25%:#00FFFF,100%:#003399,100%:#000000".into(),
        ));
        let _ = app.update(Message::ChartSeriesGradientAngle("90".into()));
        let _ = app.update(Message::ApplyChartSeries);
        let expected = app.current_chart_series().unwrap().fill_gradient.unwrap();
        assert_eq!(expected.stops()[1], (25_000, [128, 255, 0, 128]));
        assert_eq!(expected.stops()[2], (25_000, [0, 255, 255, 255]));
        assert_eq!(
            expected.stops()[3..],
            [(100_000, [0, 51, 153, 255]), (100_000, [0, 0, 0, 255]),]
        );
        assert_eq!(expected.linear_angle(), Some(90.));
        formats::save(app.doc_mut(), &path).unwrap();
        let loaded = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &loaded.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].charts[0].series[0].fill_gradient.as_ref(),
            Some(&expected)
        );
        let _ = app.update(Message::ChartSeriesGradientCenter("101%,50%".into()));
        let _ = app.update(Message::ApplyChartSeries);
        assert_eq!(
            app.current_chart_series().unwrap().fill_gradient.as_ref(),
            Some(&expected)
        );
        let _ = app.update(Message::ChartSeriesGradientCenter("25%,75%".into()));
        let _ = app.update(Message::ApplyChartSeries);
        let expected = app.current_chart_series().unwrap().fill_gradient.unwrap();
        assert_eq!(expected.radial_center(), Some([0.25, 0.75]));
        assert_eq!(expected.linear_angle(), None);
        formats::save(app.doc_mut(), &path).unwrap();
        let loaded = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &loaded.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].charts[0].series[0].fill_gradient.as_ref(),
            Some(&expected)
        );
        let mut engine = layout::TextEngine::default();
        let pages = layout::pages(&loaded, &mut engine).unwrap();
        assert!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| matches!(
                    draw,
                    layout::Draw::GradientFill {
                        geometry: layout::GradientGeometry::Radial { .. },
                        stops,
                        clip_path: Some(_),
                        ..
                    } if stops == expected.stops()
                ))
        );
        let _ = app.update(Message::ChartSeriesGradientStops(String::new()));
        let _ = app.update(Message::ApplyChartSeries);
        assert!(app.current_chart_series().unwrap().fill_gradient.is_none());
        let _ = app.update(Message::Undo);
        assert_eq!(
            app.current_chart_series().unwrap().fill_gradient.as_ref(),
            Some(&expected)
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn area_outline_edits_are_independent_of_the_series_fill() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].charts[0].kind = "面".into();
        app.sync_chart_series();
        let fill = app.current_chart_series().unwrap().color;
        let _ = app.update(Message::ChartSeriesOutlineColor("#12345680".into()));
        let _ = app.update(Message::ChartLineWidth("2.5".into()));
        let _ = app.update(Message::ChartLineDash(CUSTOM_MARKER_DASH));
        let _ = app.update(Message::ChartLineCustomDash("400:300".into()));
        let _ = app.update(Message::ApplyChartSeries);
        let series = app.current_chart_series().unwrap();
        assert_eq!(series.color, fill);
        let outline = series.fill_outline.unwrap();
        assert_eq!(outline.color, Some([0x12, 0x34, 0x56, 128]));
        assert_eq!(outline.outline.width_emu, Some(31_750));
        assert_eq!(outline.outline.custom_dash, Some(vec![[400_000, 300_000]]));
        let _ = app.update(Message::Undo);
        assert!(app.current_chart_series().unwrap().fill_outline.is_none());
    }

    #[test]
    fn marker_drafts_validate_apply_and_restore_on_undo() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].charts[0].kind = "折れ線".into();
        app.sync_chart_series();
        let _ = app.update(Message::ChartMarkerChoice("ひし形"));
        let _ = app.update(Message::ChartMarkerSize("73".into()));
        let _ = app.update(Message::ApplyChartSeries);
        assert!(app.current_chart_series().unwrap().marker.is_none());
        assert!(app.status.contains("2〜72pt"));
        let _ = app.update(Message::ChartMarkerSize("11".into()));
        let _ = app.update(Message::ChartMarkerFill("broken".into()));
        let _ = app.update(Message::ApplyChartSeries);
        assert!(app.current_chart_series().unwrap().marker.is_none());
        let _ = app.update(Message::ChartMarkerFill("#31415980".into()));
        let _ = app.update(Message::ChartMarkerStroke("#00000000".into()));
        let _ = app.update(Message::ChartMarkerWidth("NaN".into()));
        let _ = app.update(Message::ApplyChartSeries);
        assert!(app.current_chart_series().unwrap().marker.is_none());
        let _ = app.update(Message::ChartMarkerWidth("2.5".into()));
        let _ = app.update(Message::ChartMarkerDash("一点鎖線"));
        let _ = app.update(Message::ApplyChartSeries);
        let marker = app.current_chart_series().unwrap().marker.unwrap();
        assert_eq!((marker.symbol.as_str(), marker.size), ("diamond", 11));
        assert_eq!(marker.fill, Some([0x31, 0x41, 0x59, 0x80]));
        assert_eq!(marker.stroke, Some([0; 4]));
        assert_eq!(marker.outline.width_emu, Some(31_750));
        assert_eq!(marker.outline.preset_dash.as_deref(), Some("dashDot"));
        let _ = app.update(Message::Undo);
        assert!(app.current_chart_series().unwrap().marker.is_none());
        let _ = app.update(Message::Redo);
        assert_eq!(app.chart_marker_choice, "ひし形");
        assert_eq!(app.chart_marker_size, "11");
        assert_eq!(app.chart_marker_width, "2.5");
        assert_eq!(app.chart_marker_dash, "一点鎖線");
        let _ = app.update(Message::ChartMarkerDash(CUSTOM_MARKER_DASH));
        let _ = app.update(Message::ChartMarkerCustomDash("400:0".into()));
        let _ = app.update(Message::ApplyChartSeries);
        assert!(
            app.current_chart_series()
                .unwrap()
                .marker
                .unwrap()
                .outline
                .custom_dash
                .is_none()
        );
        let _ = app.update(Message::ChartMarkerCustomDash(
            "400%:300, 100.125:200".into(),
        ));
        let _ = app.update(Message::ApplyChartSeries);
        let outline = app.current_chart_series().unwrap().marker.unwrap().outline;
        assert_eq!(
            outline.custom_dash,
            Some(vec![[400_000, 300_000], [100_125, 200_000]])
        );
        assert!(outline.preset_dash.is_none());
        assert_eq!(app.chart_marker_custom_dash, "400:300,100.125:200");
        let _ = app.update(Message::ChartLineWidth("3.25".into()));
        let _ = app.update(Message::ChartLineDash(CUSTOM_MARKER_DASH));
        let _ = app.update(Message::ChartLineCustomDash("250:125".into()));
        let _ = app.update(Message::ApplyChartSeries);
        let updated = app.current_chart_series().unwrap();
        assert_eq!(updated.line_style.width_emu, Some(41_275));
        assert_eq!(
            updated.line_style.custom_dash,
            Some(vec![[250_000, 125_000]])
        );
        assert_eq!(
            updated.marker.unwrap().outline.custom_dash,
            outline.custom_dash
        );
        let _ = app.update(Message::Undo);
        assert!(
            app.current_chart_series()
                .unwrap()
                .line_style
                .custom_dash
                .is_none()
        );
    }
    fn fixture() -> App {
        let mut doc = Document::new(Kind::Spreadsheet);
        if let Content::Sheets(ss) = &mut doc.content {
            for (i, label) in ["日本語", "中文", "한국어", "Tiếng Việt"]
                .iter()
                .enumerate()
            {
                ss[0].cells.insert(
                    address(i as u32 + 2, 1),
                    Cell {
                        input: (*label).into(),
                        ..Default::default()
                    },
                );
                for col in 2..=4 {
                    ss[0].cells.insert(
                        address(i as u32 + 2, col),
                        Cell {
                            input: (i + col as usize).to_string(),
                            ..Default::default()
                        },
                    );
                }
            }
        }
        doc.recalculate();
        let mut app = App::from_tabs(
            vec![Tab::new(doc)],
            0,
            String::new(),
            PathBuf::new(),
            Some(PathBuf::from("series-test.png")),
        );
        app.range = "A2:D5".into();
        let _ = app.update(Message::Chart);
        app
    }
    #[test]
    fn returning_from_chart_data_restores_the_series_editor() {
        let mut app = fixture();
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ChartSeriesChoice("2: 系列2".into()));
        let before = app.chart_series_name.clone();
        let location = ChartSourceLocation {
            sheet: "Sheet1".into(),
            area: (2, 3, 5, 3),
            description: "系列2・値".into(),
        };
        let _ = app.update(Message::GoToChartSource(location));
        assert!(app.selected_chart.is_none());
        app.doc_mut().path = Some(PathBuf::from("source.xls"));
        let _ = app.update(Message::CellInput("=IW1".into()));
        let _ = app.update(Message::ReturnToSourceChart);
        assert!(app.selected_chart.is_none());
        assert!(app.tabs[app.active].source_chart.is_some());
        assert_eq!(app.cell_input, "=IW1");
        let _ = app.update(Message::CellInput("=2+3".into()));
        if let Content::Sheets(sheets) = &mut app.doc_mut().content {
            sheets[0].charts[0].hidden = true;
        }
        let _ = app.update(Message::ReturnToSourceChart);
        assert!(app.selected_chart.is_none());
        assert!(app.tabs[app.active].source_chart.is_some());
        if let Content::Sheets(sheets) = &mut app.doc_mut().content {
            sheets[0].charts[0].hidden = false;
        }
        let _ = app.update(Message::ReturnToSourceChart);
        assert_eq!(app.selected_chart, Some(0));
        assert_eq!(app.chart_series_index, 1);
        assert_eq!(app.chart_series_name, before);
        assert!(matches!(&app.doc().content, Content::Sheets(sheets)
            if sheets[0].cell(2, 3).is_some_and(|cell| cell.input == "=2+3")));
    }

    #[test]
    fn pie_legend_accepts_horizontal_source_point_numbers() {
        let mut app = fixture();
        let mut chart: Chart = serde_json::from_value(serde_json::json!({
            "kind": "円", "range": "A1:C1", "title": "比較", "series_legend": true
        }))
        .unwrap();
        chart.source_xml = Some(std::sync::Arc::new(br#"<chartSpace><chart><plotArea><pieChart><ser><val><numRef><f>'Sheet1'!$A$1:$C$1</f></numRef></val></ser></pieChart></plotArea></chart></chartSpace>"#.to_vec()));
        app.pie_label_point = "3".into();
        assert_eq!(app.pie_legend_point(&chart), Some(2));
        app.pie_label_point = "３".into();
        assert_eq!(app.pie_legend_point(&chart), Some(2));
        app.pie_label_point = "4".into();
        assert_eq!(app.pie_legend_point(&chart), None);
    }
    #[test]
    fn series_legend_edit_follows_the_selected_series_after_reorder() {
        let mut app = fixture();
        let path = std::env::temp_dir().join(format!(
            "wxele-series-legend-order-{}.xlsx",
            std::process::id()
        ));
        formats::save(app.doc_mut(), &path).unwrap();
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ChartSeriesChoice("2: 系列2".into()));
        let _ = app.update(Message::ChartSeriesLegendVisible(false));
        let _ = app.update(Message::MoveChartSeries(true));
        assert_eq!(app.chart_series_index, 0);
        formats::save(app.doc_mut(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        assert_eq!(chart.series[0].name, "系列2");
        assert_eq!(
            formats::hidden_legend_entries(chart, false)
                .into_iter()
                .collect::<Vec<_>>(),
            [0]
        );
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn individual_series_drafts_validate_and_undo_across_saves() {
        for saved_before_edit in [false, true] {
            let path = std::env::temp_dir().join(format!(
                "wxele-series-ui-{}-{saved_before_edit}.xlsx",
                std::process::id()
            ));
            let mut app = fixture();
            if saved_before_edit {
                formats::save(app.doc_mut(), &path).unwrap();
            }
            let _ = app.update(Message::ChartSelect(0));
            let _ = app.update(Message::ChartSeriesChoice("2: 系列2".into()));
            let old = app.current_chart_series().unwrap();
            let before = serde_json::to_string(app.doc()).unwrap();
            let history = app.tabs[0].undo.len();
            for invalid in ["#00FF", "#FFFFFFFFFF", "#赤色FF", "#GG0000"] {
                let _ = app.update(Message::ChartSeriesColor(invalid.into()));
                let _ = app.update(Message::ApplyChartSeries);
                assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
                assert_eq!(app.tabs[0].undo.len(), history);
            }
            let _ = app.update(Message::ResetChartSeries);
            let _ = app.update(Message::ChartSeriesNameCell("A1:B1".into()));
            let _ = app.update(Message::ApplyChartSeries);
            assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
            let _ = app.update(Message::ResetChartSeries);
            let _ = app.update(Message::ChartSeriesRange("A1:C10001".into()));
            let _ = app.update(Message::ApplyChartSeries);
            assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
            let _ = app.update(Message::ResetChartSeries);
            let _ = app.update(Message::ChartSeriesName("改訂した系列 🦀".into()));
            let _ = app.update(Message::ChartSeriesColor("#1264AF80".into()));
            let _ = app.update(Message::ChartSeriesRange("a3:c5".into()));
            let _ = app.update(Message::ApplyChartSeries);
            let changed = app.current_chart_series().unwrap();
            assert_eq!(changed.name, "改訂した系列 🦀");
            assert_eq!(changed.color, [18, 100, 175, 128]);
            assert_eq!(changed.range.as_deref(), Some("A3:C5"));
            assert_eq!(app.tabs[0].undo.len(), history + 1);
            let _ = app.update(Message::ApplyChartSeries);
            assert_eq!(app.tabs[0].undo.len(), history + 1);
            formats::save(app.doc_mut(), &path).unwrap();
            let _ = app.update(Message::Undo);
            formats::save(app.doc_mut(), &path).unwrap();
            let _ = app.update(Message::ChartSeriesChoice("2:".into()));
            assert_eq!(app.current_chart_series().unwrap(), old);
            let _ = app.update(Message::Redo);
            formats::save(app.doc_mut(), &path).unwrap();
            let _ = app.update(Message::ChartSeriesChoice("2:".into()));
            assert_eq!(app.current_chart_series().unwrap(), changed);
            let _ = app.update(Message::ChartSeriesNameCell("a1".into()));
            let _ = app.update(Message::ApplyChartSeries);
            formats::save(app.doc_mut(), &path).unwrap();
            assert_eq!(
                app.current_chart_series().unwrap().name_cell.as_deref(),
                Some("A1")
            );
            std::fs::remove_file(path).unwrap();
        }
    }
    #[test]
    fn series_name_from_another_sheet_stays_live_in_print_after_reopen() {
        let path = std::env::temp_dir().join(format!(
            "wxele-series-name-link-{}.xlsx",
            std::process::id()
        ));
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].charts[0].series_legend = true;
        sheets.push(Sheet::new("集計 元"));
        sheets[1].ensure_cell(1, 1).input = "Alpha".into();
        app.doc_mut().recalculate();
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ChartSeriesNameCell("'集計 元'!A1".into()));
        let _ = app.update(Message::ApplyChartSeries);

        let assert_printed = |doc: &Document, expected: &str| {
            let pages = layout::print_pages_for(
                doc,
                &mut TextEngine::default(),
                layout::PrintScope::Workbook,
            )
            .unwrap();
            let text: String = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert!(text.contains(expected), "{text}");
        };
        assert_printed(app.doc(), "Alpha");
        formats::save(app.doc_mut(), &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].charts[0].series[0].name_cell.as_deref(),
            Some("'集計 元'!$A$1")
        );
        sheets[1].ensure_cell(1, 1).input = "Bravo".into();
        reopened.recalculate();
        assert_printed(&reopened, "Bravo");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn line_series_skips_hidden_rows_kept_as_categories_by_other_series() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].charts[0].kind = "折れ線".into();
        let mut source = Sheet::new("数値");
        source.hidden_rows.insert(2);
        for row in 1..=4 {
            source.ensure_cell(row, 1).input = row.to_string();
        }
        sheets.push(source);
        app.doc_mut().recalculate();
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ScatterSeriesRange(0, "A2:A5".into()));
        let _ = app.update(Message::ScatterSeriesRange(1, "'数値'!A1:A4".into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        let chart = &mut sheets[0].charts[0];
        assert!(chart.series[0].range.is_none());
        chart.series[0].smooth = Some(true);
        let color = chart.series[0].color;
        let surface = crate::layout::chart_surface_in_workbook(
            &sheets[0],
            sheets,
            &sheets[0].charts[0],
            &mut crate::layout::TextEngine::default(),
            400.,
            280.,
        );
        assert!(surface.draws.iter().any(|draw| matches!(
            draw,
            crate::layout::Draw::Path { commands, stroke: Some(stroke), .. }
                if stroke.color == color
                    && matches!(commands.as_slice(), [PathCommand::Move(_), PathCommand::Cubic(_), PathCommand::Cubic(_)])
        )));
        assert!(surface.draws.iter().any(|draw| matches!(
            draw,
            crate::layout::Draw::Glyph(glyph) if glyph.unicode == "中" && glyph.color == [55, 65, 80]
        )));
    }

    #[test]
    fn implicit_category_series_can_change_its_value_range() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        let chart = &mut sheets[0].charts[0];
        chart.kind = "折れ線".into();
        chart.range.clear();
        chart.series[0].range = None;
        chart.source_xml = Some(std::sync::Arc::new(br#"<chartSpace xmlns="http://schemas.openxmlformats.org/drawingml/2006/chart"><chart><plotArea><lineChart><ser><idx val="0"/><order val="0"/><val><numRef><f>'Sheet1'!$B$2:$B$5</f></numRef></val></ser></lineChart></plotArea></chart></chartSpace>"#.to_vec()));
        let _ = app.update(Message::ChartSelect(0));
        assert_eq!(app.scatter_series_ranges, ["", "'Sheet1'!$B$2:$B$5"]);
        let _ = app.update(Message::ScatterSeriesRange(1, "B2:B6".into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let chart = &sheets[0].charts[0];
        let sources = formats::workbook_chart_series_sources(chart, &sheets[0]);
        let source = sources[0].as_ref().unwrap();
        assert!(source.categories.is_none() && source.literal_categories.is_none());
        assert_eq!(source.values.as_ref().unwrap().area, (2, 2, 6, 2));
        for extension in ["xlsx", "xls"] {
            let path = std::env::temp_dir().join(format!(
                "wxele-implicit-chart-range-{}.{extension}",
                std::process::id()
            ));
            formats::save(&mut app.doc().clone(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let sources = formats::workbook_chart_series_sources(&sheets[0].charts[0], &sheets[0]);
            let source = sources[0].as_ref().unwrap();
            assert!(source.categories.is_none() && source.literal_categories.is_none());
            assert_eq!(source.values.as_ref().unwrap().area, (2, 2, 6, 2));
        }
        let _ = app.update(Message::ScatterSeriesRange(0, "A2:A5".into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        assert_eq!(app.status, "項目と値のセル数をそろえてください");
        let _ = app.update(Message::ScatterSeriesRange(0, "A2:A6".into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        for extension in ["xlsx", "xls"] {
            let path = std::env::temp_dir().join(format!(
                "wxele-added-chart-labels-{}.{extension}",
                std::process::id()
            ));
            formats::save(&mut app.doc().clone(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            let (ranges, hierarchical) =
                formats::referenced_series_ranges(&sheets[0].charts[0], &sheets[0], 0).unwrap();
            assert_eq!(ranges, ["'Sheet1'!A2:A6", "'Sheet1'!B2:B6"]);
            assert!(!hierarchical);
            let mut reopened_app = App::from_tabs(
                vec![Tab::new(reopened)],
                0,
                String::new(),
                PathBuf::new(),
                Some(PathBuf::from("series-test.png")),
            );
            let _ = reopened_app.update(Message::ChartSelect(0));
            let _ = reopened_app.update(Message::ScatterSeriesRange(0, String::new()));
            let _ = reopened_app.update(Message::ApplyScatterSeriesRanges);
            formats::save(reopened_app.doc_mut(), &path).unwrap();
            let reverted = formats::open(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            let Content::Sheets(sheets) = &reverted.content else {
                panic!()
            };
            let sources = formats::workbook_chart_series_sources(&sheets[0].charts[0], &sheets[0]);
            let source = sources[0].as_ref().unwrap();
            assert!(source.categories.is_none() && source.literal_categories.is_none());
            assert_eq!(source.values.as_ref().unwrap().area, (2, 2, 6, 2));
        }
    }

    #[test]
    fn xls_series_range_edit_can_save_references_to_another_sheet() {
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        let mut source = Sheet::new("元 データ");
        source.ensure_cell(2, 1).input = "先頭".into();
        source.ensure_cell(2, 2).input = "42".into();
        sheets.push(source);
        let chart = &mut sheets[0].charts[0];
        chart.kind = "折れ線".into();
        chart.range.clear();
        chart.series[0].range = None;
        chart.source_xml = Some(std::sync::Arc::new(br#"<chartSpace xmlns="http://schemas.openxmlformats.org/drawingml/2006/chart"><chart><plotArea><lineChart><ser><idx val="0"/><order val="0"/><cat><strRef><f>'Sheet1'!$A$2:$A$5</f></strRef></cat><val><numRef><f>'Sheet1'!$B$2:$B$5</f></numRef></val></ser></lineChart></plotArea></chart></chartSpace>"#.to_vec()));
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ScatterSeriesRange(0, "'元 データ'!A2:A6".into()));
        let _ = app.update(Message::ScatterSeriesRange(1, "'元 データ'!B2:B6".into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        let path = std::env::temp_dir().join(format!(
            "wxele-explicit-chart-range-{}.xls",
            std::process::id()
        ));
        formats::save(&mut app.doc().clone(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        let sources = formats::workbook_chart_series_sources(&sheets[0].charts[0], &sheets[0]);
        let source = sources[0].as_ref().unwrap();
        let categories = source.categories.as_ref().unwrap();
        assert_eq!(
            (categories.sheet.as_str(), categories.area),
            ("元 データ", (2, 1, 6, 1))
        );
        let values = source.values.as_ref().unwrap();
        assert_eq!(
            (values.sheet.as_str(), values.area),
            ("元 データ", (2, 2, 6, 2))
        );
    }

    #[test]
    fn new_chart_can_switch_to_independent_ranges_before_its_first_save() {
        let path = std::env::temp_dir().join(format!(
            "wxele-first-save-series-{}.xlsx",
            std::process::id()
        ));
        let mut app = fixture();
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets.push(Sheet::new("数値 データ"));
        sheets[1].ensure_cell(1, 1).input = "100".into();
        let _ = app.update(Message::ChartSelect(0));
        assert!(!app.scatter_series_ranges[0].is_empty());
        let _ = app.update(Message::ScatterSeriesRange(0, "A2:A5".into()));
        let _ = app.update(Message::ScatterSeriesRange(1, "'数値 データ'!A1:A4".into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        assert!(app.doc().dirty);
        assert!(app.current_chart_series().unwrap().range.is_none());
        formats::save(app.doc_mut(), &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(
            formats::referenced_series_ranges(&sheets[0].charts[0], &sheets[0], 0),
            Some((
                ["'Sheet1'!A2:A5".into(), "'数値 データ'!A1:A4".into()],
                false
            ))
        );
        let chart = &sheets[0].charts[0];
        let locations = app.chart_source_locations(chart, None);
        let values = locations
            .into_iter()
            .find(|choice| choice.sheet == "数値 データ")
            .expect("別シートの数値範囲");
        assert_eq!(values.area, (1, 1, 4, 1));
        app.select_cells((6, 4), (3, 2));
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::GoToChartSource(values));
        assert_eq!(app.sheet, 1);
        assert_eq!(app.selected, (1, 1));
        assert_eq!(app.end, (4, 1));
        assert!(!app.doc().dirty);
        let _ = app.update(Message::ReturnToSourceChart);
        assert_eq!(app.sheet, 0);
        assert_eq!(app.selected_chart, Some(0));
        assert_eq!(app.selected, (6, 4));
        assert_eq!(app.end, (3, 2));
        assert_eq!(app.cell_address, "B3:D6");
        assert_eq!(app.ribbon_tab, "グラフの書式");
        assert!(app.tabs[app.active].source_chart.is_none());
        assert!(!app.doc().dirty);
        let _ = app.update(Message::Undo);
        assert!(app.current_chart_series().unwrap().range.is_some());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn moving_an_independent_chart_series_preserves_both_references() {
        let path = std::env::temp_dir().join(format!(
            "wxele-independent-series-ui-{}.xlsx",
            std::process::id()
        ));
        let mut app = fixture();
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        let part = sheets[0].charts[0].source_part.clone().unwrap();
        let mut package = formats::Package::read(&path).unwrap();
        let mut xml = package.get(&part).unwrap();
        let group = xml
            .child_mut("chart")
            .unwrap()
            .child_mut("plotArea")
            .unwrap()
            .child_mut("barChart")
            .unwrap();
        let series = group
            .elements_mut()
            .filter(|e| e.local() == "ser")
            .nth(1)
            .unwrap();
        let reference = series
            .child_mut("cat")
            .unwrap()
            .child_mut("strRef")
            .unwrap();
        reference.child_mut("f").unwrap().children =
            vec![formats::Node::Text("'Sheet1'!$A$1:$A$4".into())];
        let mut formulas = Vec::new();
        series.all("f", &mut formulas);
        let original: Vec<_> = formulas.iter().map(|f| f.text()).collect();
        package.put(&part, &xml);
        package.write(&path).unwrap();

        app.tabs[0].doc = formats::open(&path).unwrap();
        app.sync();
        let _ = app.update(Message::ChartSelect(0));
        let _ = app.update(Message::ChartSeriesChoice("2:".into()));
        assert!(app.current_chart_series().unwrap().range.is_none());
        let _ = app.update(Message::MoveChartSeries(true));
        assert_eq!(app.chart_series_index, 0);
        let _ = app.update(Message::AddChartSeries);
        assert_eq!(app.chart_series_index, 3);
        assert!(app.current_chart_series().unwrap().range.is_none());
        formats::save(app.doc_mut(), &path).unwrap();
        let xml = formats::Package::read(&path).unwrap().get(&part).unwrap();
        let mut series = Vec::new();
        xml.all("ser", &mut series);
        let mut formulas = Vec::new();
        series[0].all("f", &mut formulas);
        assert_eq!(
            formulas.iter().map(|f| f.text()).collect::<Vec<_>>(),
            original
        );
        let mut formulas = Vec::new();
        series[3].all("f", &mut formulas);
        assert_eq!(
            formulas.iter().map(|f| f.text()).collect::<Vec<_>>(),
            original
        );
        assert_ne!(
            series[0].child("idx").unwrap().attr("val"),
            series[3].child("idx").unwrap().attr("val")
        );
        let _ = app.update(Message::Undo);
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert_eq!(sheets[0].charts[0].series.len(), 3);
        let _ = app.update(Message::ChartSeriesChoice("1:".into()));
        let _ = app.update(Message::ScatterSeriesRange(0, "A2:A5".into()));
        let _ = app.update(Message::ScatterSeriesRange(1, "D3:D5".into()));
        let history = app.tabs[0].undo.len();
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        assert_eq!(app.tabs[0].undo.len(), history);
        let _ = app.update(Message::ScatterSeriesRange(1, "D3:D6".into()));
        let _ = app.update(Message::ApplyScatterSeriesRanges);
        assert_eq!(app.tabs[0].undo.len(), history + 1);
        formats::save(app.doc_mut(), &path).unwrap();
        let xml = formats::Package::read(&path).unwrap().get(&part).unwrap();
        let mut series = Vec::new();
        xml.all("ser", &mut series);
        let mut formulas = Vec::new();
        series[0].all("f", &mut formulas);
        assert_eq!(
            formulas.iter().map(|f| f.text()).collect::<Vec<_>>(),
            ["'Sheet1'!$A$2:$A$5", "'Sheet1'!$D$3:$D$6"]
        );
        let _ = app.update(Message::DeleteChartSeries);
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert_eq!(sheets[0].charts[0].series.len(), 2);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn structure_operations_and_pending_edits_survive_saves_and_undo() {
        for saved in [false, true] {
            let path = std::env::temp_dir().join(format!(
                "wxele-series-structure-ui-{}-{saved}.xlsx",
                std::process::id()
            ));
            let mut app = fixture();
            if saved {
                formats::save(app.doc_mut(), &path).unwrap();
            }
            let _ = app.update(Message::ChartSelect(0));
            let _ = app.update(Message::ChartRangeDraft("A3:B5".into()));
            let _ = app.update(Message::ApplyChartRange);
            let _ = app.update(Message::MoveChartSeries(false));
            assert_eq!(app.chart_series_index, 1);
            assert_eq!(app.chart_series_range, "A3:B5");
            let _ = app.update(Message::AddChartSeries);
            let _ = app.update(Message::ChartSeriesName("追加した系列".into()));
            let _ = app.update(Message::ApplyChartSeries);
            let _ = app.update(Message::MoveChartSeries(true));
            let _ = app.update(Message::DeleteChartSeries);
            formats::save(app.doc_mut(), &path).unwrap();
            let Content::Sheets(ss) = &app.doc().content else {
                panic!()
            };
            assert_eq!(ss[0].charts[0].series.len(), 3);
            assert_eq!(ss[0].charts[0].series[0].range.as_deref(), Some("A2:C5"));
            assert_eq!(ss[0].charts[0].series[1].range.as_deref(), Some("A3:B5"));
            let _ = app.update(Message::Undo);
            formats::save(app.doc_mut(), &path).unwrap();
            let Content::Sheets(ss) = &app.doc().content else {
                panic!()
            };
            assert_eq!(ss[0].charts[0].series.len(), 4);
            assert_eq!(ss[0].charts[0].series[2].name, "追加した系列");
            let _ = app.update(Message::Redo);
            formats::save(app.doc_mut(), &path).unwrap();
            let Content::Sheets(ss) = &app.doc().content else {
                panic!()
            };
            assert_eq!(ss[0].charts[0].series.len(), 3);
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Undo);
            let _ = app.update(Message::Undo);
            formats::save(app.doc_mut(), &path).unwrap();
            let Content::Sheets(ss) = &app.doc().content else {
                panic!()
            };
            assert_eq!(ss[0].charts[0].series.len(), 3);
            assert_eq!(ss[0].charts[0].series[0].range.as_deref(), Some("A2:C5"));
            std::fs::remove_file(path).unwrap();
        }
    }
    #[test]
    fn structural_boundaries_do_not_create_history_or_destroy_the_last_series() {
        let mut app = fixture();
        let before = app.tabs[0].undo.len();
        let _ = app.update(Message::MoveChartSeries(true));
        assert_eq!(app.tabs[0].undo.len(), before);
        let _ = app.update(Message::DeleteChartSeries);
        let _ = app.update(Message::DeleteChartSeries);
        let before = serde_json::to_string(app.doc()).unwrap();
        let history = app.tabs[0].undo.len();
        let _ = app.update(Message::DeleteChartSeries);
        let _ = app.update(Message::MoveChartSeries(false));
        assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
        assert_eq!(app.tabs[0].undo.len(), history);
        let Content::Sheets(ss) = &mut app.doc_mut().content else {
            panic!()
        };
        ss[0].charts[0].series[0].range = None;
        let history = app.tabs[0].undo.len();
        let _ = app.update(Message::AddChartSeries);
        assert_eq!(app.tabs[0].undo.len(), history);
        let mut app = fixture();
        let Content::Sheets(ss) = &mut app.doc_mut().content else {
            panic!()
        };
        let c = &mut ss[0].charts[0];
        c.series.resize(64, c.series[0].clone());
        let history = app.tabs[0].undo.len();
        let _ = app.update(Message::AddChartSeries);
        assert_eq!(app.tabs[0].undo.len(), history);
        let Content::Sheets(ss) = &app.doc().content else {
            panic!()
        };
        assert_eq!(ss[0].charts[0].series.len(), 64);
    }
    #[test]
    fn grouping_changes_are_undoable_across_saves_for_single_and_multiple_series() {
        for saved in [false, true] {
            for single in [false, true] {
                let path = std::env::temp_dir().join(format!(
                    "wxele-stacked-ui-{}-{saved}-{single}.xlsx",
                    std::process::id()
                ));
                let mut app = fixture();
                if single && let Content::Sheets(ss) = &mut app.doc_mut().content {
                    ss[0].charts[0].series.clear();
                    ss[0].charts[0].range = "A2:B5".into();
                }
                if saved {
                    formats::save(app.doc_mut(), &path).unwrap();
                }
                let _ = app.update(Message::ChartSelect(0));
                let history = app.tabs[0].undo.len();
                let _ = app.update(Message::ChartGrouping(BarGrouping::Clustered));
                assert_eq!(app.tabs[0].undo.len(), history);
                for grouping in [
                    BarGrouping::Stacked,
                    BarGrouping::PercentStacked,
                    BarGrouping::Clustered,
                ] {
                    let _ = app.update(Message::ChartGrouping(grouping));
                    formats::save(app.doc_mut(), &path).unwrap();
                    let Content::Sheets(ss) = &app.doc().content else {
                        panic!()
                    };
                    assert_eq!(ss[0].charts[0].grouping, grouping);
                    assert_eq!(
                        ss[0].charts[0].axis_display.number_format,
                        if grouping == BarGrouping::PercentStacked {
                            "0%"
                        } else {
                            "General"
                        }
                    );
                }
                let _ = app.update(Message::Undo);
                formats::save(app.doc_mut(), &path).unwrap();
                let Content::Sheets(ss) = &app.doc().content else {
                    panic!()
                };
                assert_eq!(ss[0].charts[0].grouping, BarGrouping::PercentStacked);
                let _ = app.update(Message::Undo);
                formats::save(app.doc_mut(), &path).unwrap();
                let Content::Sheets(ss) = &app.doc().content else {
                    panic!()
                };
                assert_eq!(ss[0].charts[0].grouping, BarGrouping::Stacked);
                let _ = app.update(Message::Redo);
                formats::save(app.doc_mut(), &path).unwrap();
                let Content::Sheets(ss) = &app.doc().content else {
                    panic!()
                };
                assert_eq!(ss[0].charts[0].grouping, BarGrouping::PercentStacked);
                std::fs::remove_file(path).unwrap();
            }
        }
    }
    #[test]
    fn spacing_drafts_validate_ignore_unchanged_values_and_undo_across_saves() {
        for saved in [false, true] {
            let path = std::env::temp_dir().join(format!(
                "wxele-bar-spacing-ui-{}-{saved}.xlsx",
                std::process::id()
            ));
            let mut app = fixture();
            if saved {
                formats::save(app.doc_mut(), &path).unwrap();
            }
            let _ = app.update(Message::ChartSelect(0));
            let history = app.tabs[0].undo.len();
            let before = serde_json::to_string(app.doc()).unwrap();
            let _ = app.update(Message::ApplyBarLayout);
            assert_eq!(app.tabs[0].undo.len(), history);
            for value in ["-1", "501", "0.5", "NaN", "100%%", ""] {
                let _ = app.update(Message::ChartGapDraft(value.into()));
                let _ = app.update(Message::ApplyBarLayout);
                assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
                assert_eq!(app.tabs[0].undo.len(), history);
                let _ = app.update(Message::ResetBarLayout);
            }
            for value in ["-101", "101", "1.5", "∞"] {
                let _ = app.update(Message::ChartOverlapDraft(value.into()));
                let _ = app.update(Message::ApplyBarLayout);
                assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
                let _ = app.update(Message::ResetBarLayout);
            }
            let _ = app.update(Message::ChartGapDraft("50%".into()));
            let _ = app.update(Message::ChartOverlapDraft("-25%".into()));
            let _ = app.update(Message::ApplyBarLayout);
            assert_eq!(app.tabs[0].undo.len(), history + 1);
            let _ = app.update(Message::ApplyBarLayout);
            assert_eq!(app.tabs[0].undo.len(), history + 1);
            formats::save(app.doc_mut(), &path).unwrap();
            let _ = app.update(Message::Undo);
            formats::save(app.doc_mut(), &path).unwrap();
            assert_eq!(app.chart_gap_width, "150");
            assert_eq!(app.chart_overlap, "0");
            let _ = app.update(Message::Redo);
            formats::save(app.doc_mut(), &path).unwrap();
            assert_eq!(app.chart_gap_width, "50");
            assert_eq!(app.chart_overlap, "-25");
            let _ = app.update(Message::ChartGrouping(BarGrouping::Stacked));
            assert_eq!(app.chart_gap_width, "50");
            assert_eq!(app.chart_overlap, "100");
            formats::save(app.doc_mut(), &path).unwrap();
            let _ = app.update(Message::Undo);
            formats::save(app.doc_mut(), &path).unwrap();
            assert_eq!(app.chart_overlap, "-25");
            std::fs::remove_file(path).unwrap();
        }
    }
    #[test]
    fn legend_changes_ignore_unchanged_values_and_undo_across_saves() {
        for kind in ["棒", "横棒", "折れ線", "円", "ドーナツ"] {
            for saved in [false, true] {
                let path = std::env::temp_dir().join(format!(
                    "wxele-legend-ui-{}-{kind}-{saved}.xlsx",
                    std::process::id()
                ));
                let mut app = fixture();
                if let Content::Sheets(ss) = &mut app.doc_mut().content {
                    ss[0].charts[0].kind = kind.into();
                }
                if saved {
                    formats::save(app.doc_mut(), &path).unwrap();
                }
                let _ = app.update(Message::ChartSelect(0));
                let history = app.tabs[0].undo.len();
                let _ = app.update(Message::ChartLegend(true));
                assert_eq!(app.tabs[0].undo.len(), history);
                let _ = app.update(Message::ChartLegend(false));
                let _ = app.update(Message::ChartLegend(false));
                assert_eq!(app.tabs[0].undo.len(), history + 1);
                formats::save(app.doc_mut(), &path).unwrap();
                let _ = app.update(Message::Undo);
                formats::save(app.doc_mut(), &path).unwrap();
                let Content::Sheets(ss) = &app.doc().content else {
                    panic!()
                };
                assert!(ss[0].charts[0].series_legend);
                let _ = app.update(Message::Redo);
                formats::save(app.doc_mut(), &path).unwrap();
                let Content::Sheets(ss) = &app.doc().content else {
                    panic!()
                };
                assert!(!ss[0].charts[0].series_legend);
                std::fs::remove_file(path).unwrap();
            }
        }
    }
    #[test]
    fn legend_placement_changes_while_hidden_undo_after_saving() {
        let mut app = fixture();
        let _ = app.update(Message::ChartSelect(0));
        let history = app.tabs[0].undo.len();
        let _ = app.update(Message::ChartLegendPosition(LegendPosition::Bottom));
        let _ = app.update(Message::ChartLegendOverlay(false));
        assert_eq!(app.tabs[0].undo.len(), history);
        let _ = app.update(Message::ChartLegend(false));
        let _ = app.update(Message::ChartLegendPosition(LegendPosition::Left));
        let _ = app.update(Message::ChartLegendOverlay(true));
        let path = std::env::temp_dir().join(format!(
            "wxele-legend-placement-ui-{}.xlsx",
            std::process::id()
        ));
        formats::save(app.doc_mut(), &path).unwrap();
        let _ = app.update(Message::Undo);
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(ss) = &app.doc().content else {
            panic!()
        };
        assert_eq!(ss[0].charts[0].legend_side(), LegendPosition::Left);
        assert!(!ss[0].charts[0].series_legend);
        assert!(!ss[0].charts[0].legend_overlay);
        let _ = app.update(Message::Undo);
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(ss) = &app.doc().content else {
            panic!()
        };
        assert_eq!(ss[0].charts[0].legend_side(), LegendPosition::Bottom);
        let _ = app.update(Message::Redo);
        let _ = app.update(Message::Redo);
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(ss) = &app.doc().content else {
            panic!()
        };
        assert_eq!(ss[0].charts[0].legend_side(), LegendPosition::Left);
        assert!(ss[0].charts[0].legend_overlay);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn legend_text_drafts_validate_and_undo_after_hidden_saves() {
        let mut app = fixture();
        let _ = app.update(Message::ChartSelect(0));
        let before = serde_json::to_string(app.doc()).unwrap();
        let history = app.tabs[0].undo.len();
        for input in ["NaN", "0", "4001", "bad"] {
            let _ = app.update(Message::LegendSizeDraft(input.into()));
            let _ = app.update(Message::ApplyLegendText);
            assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
            let _ = app.update(Message::ResetLegendText);
        }
        let _ = app.update(Message::LegendColorDraft("#赤FFFF".into()));
        let _ = app.update(Message::ApplyLegendText);
        assert_eq!(serde_json::to_string(app.doc()).unwrap(), before);
        let _ = app.update(Message::ResetLegendText);
        let _ = app.update(Message::LegendFontDraft("Consolas".into()));
        let _ = app.update(Message::LegendSizeDraft("14.125".into()));
        let _ = app.update(Message::LegendColorDraft("#92306A".into()));
        let _ = app.update(Message::LegendBoldDraft(true));
        let _ = app.update(Message::LegendItalicDraft(true));
        let _ = app.update(Message::ApplyLegendText);
        assert_eq!(app.tabs[0].undo.len(), history + 1);
        let _ = app.update(Message::ApplyLegendText);
        assert_eq!(app.tabs[0].undo.len(), history + 1);
        let _ = app.update(Message::ChartLegend(false));
        let path =
            std::env::temp_dir().join(format!("wxele-legend-text-ui-{}.xlsx", std::process::id()));
        formats::save(app.doc_mut(), &path).unwrap();
        let _ = app.update(Message::Undo);
        let _ = app.update(Message::Undo);
        formats::save(app.doc_mut(), &path).unwrap();
        assert_eq!(app.legend_size, "8");
        assert!(!app.legend_bold);
        let _ = app.update(Message::Redo);
        let _ = app.update(Message::Redo);
        formats::save(app.doc_mut(), &path).unwrap();
        let Content::Sheets(ss) = &app.doc().content else {
            panic!()
        };
        let c = &ss[0].charts[0];
        assert!(!c.series_legend);
        let s = c.legend_style();
        assert_eq!(s.size, 14.13);
        assert!(s.bold && s.italic);
        assert_eq!(s.font, "Consolas");
        assert_eq!(s.color, [146, 48, 106]);
        std::fs::remove_file(path).unwrap();
    }
}
