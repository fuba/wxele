use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub(crate) fn default_ruby_size(base_points: f32) -> f32 {
    (base_points * 0.42).min(7.5)
}

pub(crate) fn frozen_pane_index((rows, columns): (u32, u32), (row, column): (u32, u32)) -> u8 {
    match (rows != 0 && row > rows, columns != 0 && column > columns) {
        (true, true) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedPaneSelection")]
pub(crate) struct PaneSelection {
    pub active: (u32, u32),
    pub area: PrintArea,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedPaneSelection {
    Range { active: (u32, u32), area: PrintArea },
    Cell((u32, u32)),
}

impl From<SavedPaneSelection> for PaneSelection {
    fn from(saved: SavedPaneSelection) -> Self {
        match saved {
            SavedPaneSelection::Range { active, area } => Self { active, area },
            SavedPaneSelection::Cell(active) => Self { active, area: grid_rect(active, active) },
        }
    }
}

impl PaneSelection {
    pub(crate) fn fits(self, limits: (u32, u32)) -> bool {
        let (row, col) = self.active;
        let (top, left, bottom, right) = self.area;
        top > 0 && left > 0 && bottom <= limits.0 && right <= limits.1
            && (top..=bottom).contains(&row) && (left..=right).contains(&col)
    }
}

fn default_cell_phonetic_size(base_points: f32) -> f32 {
    // BIFF stores the font height in twentieths of a point. Use that same
    // precision for generated spreadsheet readings before either format saves.
    (default_ruby_size(base_points).max(1.) * 20.).round() / 20.
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum CellReadingOrder {
    #[default]
    Context = 0,
    LeftToRight = 1,
    RightToLeft = 2,
}

impl CellReadingOrder {
    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            1 => Self::LeftToRight,
            2 => Self::RightToLeft,
            _ => Self::Context,
        }
    }
}

impl std::fmt::Display for CellReadingOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Context => "自動",
            Self::LeftToRight => "左から右",
            Self::RightToLeft => "右から左",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Spreadsheet,
    Document,
    Presentation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Style {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlocked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub formula_hidden: bool,
    pub font: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_charset: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub east_asian_font: Option<String>,
    pub size: f32,
    #[serde(default)]
    pub drawing_letter_spacing: f32,
    #[serde(default, skip_serializing_if = "CellTextScript::is_baseline")]
    pub cell_script: CellTextScript,
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default = "no_underline")]
    pub underline: String,
    #[serde(default)]
    pub strike: bool,
    pub color: [u8; 3],
    pub fill: Option<[u8; 3]>,
    #[serde(default)]
    pub stripe_fill: Option<StripeFill>,
    #[serde(default)]
    pub gradient_fill: Option<CellGradient>,
    pub wrap: bool,
    #[serde(default = "general_format")]
    pub number_format: String,
    #[serde(default = "general_alignment")]
    pub horizontal: String,
    #[serde(default)]
    pub justify_last_line: bool,
    #[serde(default)]
    pub reading_order: CellReadingOrder,
    #[serde(default = "bottom_alignment")]
    pub vertical: String,
    #[serde(default)]
    pub indent: u8,
    #[serde(default)]
    pub shrink_to_fit: bool,
    #[serde(default)]
    pub text_rotation: u16,
    #[serde(default)]
    pub borders: CellBorders,
}

#[derive(PartialEq)]
pub(crate) enum CellFill<'a> {
    Solid([u8; 3]),
    Stripe(StripeFill),
    Gradient(&'a CellGradient),
}

impl Style {
    pub(crate) fn visible_cell_fill(&self) -> Option<CellFill<'_>> {
        if let Some(gradient) = &self.gradient_fill {
            if !gradient.valid() {
                return None;
            }
            return Some(match gradient.stops.as_slice() {
                [(_, color)] => CellFill::Solid(*color),
                _ => CellFill::Gradient(gradient),
            });
        }
        self.stripe_fill
            .map(CellFill::Stripe)
            .or_else(|| self.fill.map(CellFill::Solid))
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            unlocked: false,
            formula_hidden: false,
            font: "sans-serif".into(),
            text_language: None,
            font_charset: None,
            east_asian_font: None,
            size: 11.,
            drawing_letter_spacing: 0.,
            cell_script: CellTextScript::Baseline,
            bold: false,
            italic: false,
            underline: no_underline(),
            strike: false,
            color: [25, 35, 50],
            fill: None,
            stripe_fill: None,
            gradient_fill: None,
            wrap: true,
            number_format: "General".into(),
            horizontal: general_alignment(),
            justify_last_line: false,
            reading_order: CellReadingOrder::Context,
            vertical: bottom_alignment(),
            indent: 0,
            shrink_to_fit: false,
            text_rotation: 0,
            borders: CellBorders::default(),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StripeFill {
    pub vertical: bool,
    /// For diagonal stripes, vertical distinguishes rising from descending.
    #[serde(default)]
    pub diagonal: bool,
    #[serde(default)]
    tile_code: Option<u32>,
    pub light: bool,
    pub foreground: [u8; 3],
    pub background: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellGradient {
    pub angle: f32,
    /// Relative edges of the inner rectangle in left, top, right, bottom order.
    #[serde(default)]
    pub path: Option<[f32; 4]>,
    pub stops: Vec<(u32, [u8; 3])>,
}

impl CellGradient {
    pub fn valid(&self) -> bool {
        self.angle.is_finite()
            && self.path.is_none_or(|[l, t, r, b]| {
                [l, t, r, b].iter().all(|v| (0. ..=1.).contains(v)) && l <= r && t <= b
            })
            && (1..=256).contains(&self.stops.len())
            && self.stops.last().is_some_and(|stop| stop.0 <= 100_000)
            && self.stops.windows(2).all(|pair| pair[0].0 < pair[1].0)
    }
}

impl StripeFill {
    pub fn from_code(code: u32, foreground: [u8; 3], background: [u8; 3]) -> Option<Self> {
        (2..=18).contains(&code).then_some(Self {
            vertical: matches!(code, 6 | 8 | 12 | 14),
            diagonal: matches!(code, 7 | 8 | 13 | 14),
            tile_code: (!matches!(code, 5..=8 | 11..=14)).then_some(code),
            light: code >= 11,
            foreground,
            background,
        })
    }

    pub fn code(self) -> u32 {
        self.tile_code.unwrap_or({
            (if self.light { 11 } else { 5 })
                + 2 * u32::from(self.diagonal)
                + u32::from(self.vertical)
        })
    }

    const PATTERNS: [&str; 19] = [
        "none",
        "solid",
        "mediumGray",
        "darkGray",
        "lightGray",
        "darkHorizontal",
        "darkVertical",
        "darkDown",
        "darkUp",
        "darkGrid",
        "darkTrellis",
        "lightHorizontal",
        "lightVertical",
        "lightDown",
        "lightUp",
        "lightGrid",
        "lightTrellis",
        "gray125",
        "gray0625",
    ];

    pub fn pattern(self) -> &'static str {
        Self::PATTERNS
            .get(self.code() as usize)
            .copied()
            .unwrap_or("none")
    }

    pub fn pattern_code(name: &str) -> Option<u32> {
        Self::PATTERNS
            .iter()
            .position(|pattern| *pattern == name)
            .map(|index| index as u32)
    }

    pub(crate) fn tile(self) -> Option<[u8; 4]> {
        Some(match self.tile_code? {
            2 => [0b1010, 0b0101, 0b1010, 0b0101],
            3 => [0b1111, 0b1010, 0b1111, 0b1010],
            4 => [0b0101, 0, 0b0101, 0],
            9 => [0b1100, 0b1100, 0b0011, 0b0011],
            10 => [0b1110, 0b1101, 0b1011, 0b0111],
            15 => [0b1111, 1, 1, 1],
            16 => [0b0001, 0b1010, 0b0100, 0b1010],
            17 => [1, 0, 4, 0],
            18 => [1, 0, 0, 0],
            _ => return None,
        })
    }
}
fn no_underline() -> String {
    "none".into()
}
fn general_alignment() -> String {
    "general".into()
}
fn bottom_alignment() -> String {
    "bottom".into()
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellBorder {
    pub style: String,
    pub color: [u8; 3],
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CellBorders {
    pub left: Option<CellBorder>,
    pub right: Option<CellBorder>,
    pub top: Option<CellBorder>,
    pub bottom: Option<CellBorder>,
    pub diagonal: Option<CellBorder>,
    pub diagonal_up: bool,
    pub diagonal_down: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DifferentialBorder {
    pub style: Option<String>,
    pub color: Option<[u8; 3]>,
    #[serde(skip)]
    pub style_priority: Option<u32>,
    #[serde(skip)]
    pub color_priority: Option<u32>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DifferentialBorders {
    pub left: DifferentialBorder,
    pub right: DifferentialBorder,
    pub top: DifferentialBorder,
    pub bottom: DifferentialBorder,
    pub diagonal: DifferentialBorder,
    pub diagonal_up: Option<bool>,
    pub diagonal_down: Option<bool>,
}
impl DifferentialBorders {
    pub fn sides(&self) -> [&DifferentialBorder; 5] {
        [
            &self.left,
            &self.right,
            &self.top,
            &self.bottom,
            &self.diagonal,
        ]
    }
    pub fn sides_mut(&mut self) -> [&mut DifferentialBorder; 5] {
        [
            &mut self.left,
            &mut self.right,
            &mut self.top,
            &mut self.bottom,
            &mut self.diagonal,
        ]
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DifferentialStyle {
    #[serde(default)]
    pub borders: DifferentialBorders,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub strike: Option<bool>,
    pub underline: Option<String>,
    pub color: Option<[u8; 3]>,
    pub fill: Option<[u8; 3]>,
    #[serde(default)]
    pub stripe_fill: Option<StripeFill>,
    #[serde(default)]
    pub gradient_fill: Option<CellGradient>,
    pub number_format: Option<String>,
    #[serde(default)]
    pub horizontal: Option<String>,
    #[serde(default)]
    pub vertical: Option<String>,
    #[serde(default)]
    pub wrap: Option<bool>,
    #[serde(default)]
    pub shrink_to_fit: Option<bool>,
    #[serde(default)]
    pub justify_last_line: Option<bool>,
    #[serde(default)]
    pub indent: Option<u8>,
    #[serde(default)]
    pub relative_indent: Option<i32>,
    #[serde(default)]
    pub text_rotation: Option<u16>,
    #[serde(default)]
    pub reading_order: Option<CellReadingOrder>,
}
impl DifferentialStyle {
    pub(crate) fn has_fill(&self) -> bool {
        self.fill.is_some() || self.stripe_fill.is_some() || self.gradient_fill.is_some()
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalThreshold {
    pub kind: String,
    pub value: String,
}
impl ConditionalThreshold {
    pub fn validate(&self) -> crate::Result<()> {
        match self.kind.as_str() {
            "min" | "max" => Ok(()),
            "formula" if !self.value.trim().trim_start_matches('=').is_empty() => Ok(()),
            "num" | "percent" | "percentile" => {
                let n = self
                    .value
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or("しきい値は有限の数値で指定してください")?;
                if self.kind != "num" && !(0. ..=100.).contains(&n) {
                    return Err("割合とパーセンタイルは0〜100で指定してください".into());
                }
                Ok(())
            }
            _ => Err("しきい値の種類または数式が不正です".into()),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalColorScale {
    pub thresholds: Vec<ConditionalThreshold>,
    pub colors: Vec<[u8; 3]>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalDataBar {
    pub minimum: ConditionalThreshold,
    pub maximum: ConditionalThreshold,
    pub color: [u8; 3],
    pub min_length: u32,
    pub max_length: u32,
    pub show_value: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalBar {
    pub length: f32,
    pub color: [u8; 3],
    pub show_value: bool,
    #[serde(default)]
    pub layout: Option<ConditionalBarLayout>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalBarLayout {
    pub start: f32,
    pub axis: Option<(f32, [u8; 3])>,
    pub border: Option<[u8; 3]>,
    pub gradient: bool,
    pub toward_left: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtendedDataBar {
    pub bar: ConditionalDataBar,
    pub negative_color: [u8; 3],
    pub border: Option<[u8; 3]>,
    pub negative_border: Option<[u8; 3]>,
    pub axis_color: [u8; 3],
    pub axis: DataBarAxis,
    pub right_to_left: Option<bool>,
    pub gradient: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataBarAxis {
    Automatic,
    Midpoint,
    None,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ConditionalIcon {
    pub level: u8,
    pub levels: u8,
    pub family: IconFamily,
    pub show_value: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum IconFamily {
    Arrows { gray: bool },
    Flags,
    Lights { rim: bool },
    Signs,
    Symbols { circled: bool },
    RedToBlack,
    Rating,
    Quarters,
    Stars,
    Triangles,
    Boxes,
    None,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalRule {
    pub range: String,
    pub kind: String,
    pub operator: String,
    pub formulas: Vec<String>,
    pub text: String,
    pub priority: u32,
    pub stop_if_true: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outline_borders: bool,
    pub rank: u32,
    pub percent: bool,
    pub bottom: bool,
    pub above_average: bool,
    #[serde(default)]
    pub equal_average: bool,
    #[serde(default)]
    pub std_dev: i32,
    pub format: DifferentialStyle,
    #[serde(default)]
    pub color_scale: Option<ConditionalColorScale>,
    #[serde(default)]
    pub data_bar: Option<ConditionalDataBar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extended_data_bar: Option<ExtendedDataBar>,
    #[serde(default)]
    pub original_color_scale: Option<ConditionalColorScale>,
    #[serde(default)]
    pub original_data_bar: Option<ConditionalDataBar>,
    #[serde(default)]
    pub source_rule: Option<String>,
    #[serde(default)]
    pub source_group: Option<String>,
    #[serde(default)]
    pub source_dxf: Option<String>,
    #[serde(default)]
    pub original_format: Option<DifferentialStyle>,
}
impl Default for ConditionalRule {
    fn default() -> Self {
        Self {
            range: "A1".into(),
            kind: "cellIs".into(),
            operator: "greaterThan".into(),
            formulas: vec!["0".into()],
            text: String::new(),
            priority: 1,
            stop_if_true: false,
            outline_borders: false,
            rank: 10,
            percent: false,
            bottom: false,
            above_average: true,
            equal_average: false,
            std_dev: 0,
            format: DifferentialStyle::default(),
            color_scale: None,
            data_bar: None,
            extended_data_bar: None,
            original_color_scale: None,
            original_data_bar: None,
            source_rule: None,
            source_group: None,
            source_dxf: None,
            original_format: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cell {
    #[serde(skip)]
    pub display_color: Option<[u8; 3]>,
    /// Resolved conditional formatting adjustment, in spaces.
    #[serde(skip)]
    pub relative_indent: i32,
    pub input: String,
    pub display: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub value_type: u8,
    pub style: Style,
    pub source_style: Option<String>,
    #[serde(default)]
    pub original_input: Option<String>,
    #[serde(default)]
    pub source_address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sheet_part: Option<String>,
    #[serde(default)]
    pub original_style: Option<Style>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rich_text_runs: Vec<CellTextRun>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rich_text_edited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonetic_text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phonetic_runs: Vec<PhoneticRun>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_phonetic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonetic_visibility: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phonetic_edited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonetic_font: Option<Style>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonetic_alignment: Option<PhoneticAlignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonetic_type: Option<PhoneticType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xls_phonetic_extension: Option<std::sync::Arc<[u8]>>,
}
impl Default for Cell {
    fn default() -> Self {
        Self {
            display_color: None,
            relative_indent: 0,
            input: String::new(),
            display: String::new(),
            value: String::new(),
            value_type: 0,
            style: Style {
                wrap: false,
                ..Default::default()
            },
            source_style: None,
            original_input: None,
            source_address: None,
            source_sheet_part: None,
            original_style: None,
            rich_text_runs: Vec::new(),
            rich_text_edited: false,
            phonetic_text: None,
            phonetic_runs: Vec::new(),
            show_phonetic: false,
            phonetic_visibility: None,
            phonetic_edited: false,
            phonetic_font: None,
            phonetic_alignment: None,
            phonetic_type: None,
            xls_phonetic_extension: None,
        }
    }
}
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellTextRun {
    pub range: std::ops::Range<usize>,
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_charset: Option<u8>,
    pub size: Option<f32>,
    pub color: Option<[u8; 3]>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub strike: Option<bool>,
    pub underline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<CellTextScript>,
}

#[derive(Clone, Copy)]
pub(crate) enum InlineCellFormat<'a> {
    Emphasis(crate::ui_abi::HomeFormat),
    Font(&'a str),
    Size(f32),
    Color([u8; 3]),
    Script(CellTextScript),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u16)]
pub enum CellTextScript {
    #[default]
    Baseline = 0,
    Superscript = 1,
    Subscript = 2,
}

impl CellTextScript {
    fn is_baseline(&self) -> bool {
        *self == Self::Baseline
    }

    pub(crate) fn direction(self) -> i8 {
        match self {
            Self::Baseline => 0,
            Self::Superscript => 1,
            Self::Subscript => -1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SheetPhoneticDefaults {
    pub font: Option<Style>,
    /// Character type and alignment in the BIFF8 phonetic record encoding.
    pub flags: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneticRun {
    /// Half-open UTF-16 range in the base text, excluding any input quote.
    pub start: usize,
    pub end: usize,
    pub text: String,
}

pub(crate) fn retain_valid_phonetic_runs(base: &str, runs: &mut Vec<PhoneticRun>) {
    use unicode_segmentation::UnicodeSegmentation;

    if runs.is_empty() {
        return;
    }
    let mut boundaries = vec![0];
    let mut units = 0;
    for grapheme in base.graphemes(true) {
        units += grapheme.encode_utf16().count();
        boundaries.push(units);
    }
    runs.sort_by_key(|run| run.start);
    let mut previous_end = 0;
    runs.retain(|run| {
        if run.start < previous_end
            || run.start >= run.end
            || run.text.is_empty()
            || boundaries.binary_search(&run.start).is_err()
            || boundaries.binary_search(&run.end).is_err()
        {
            return false;
        }
        previous_end = run.end;
        true
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhoneticAlignment {
    NoControl,
    Left,
    Center,
    Distributed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhoneticType {
    HalfWidthKatakana,
    FullWidthKatakana,
    Hiragana,
    NoConversion,
}

#[test]
fn phonetic_display_converts_kana_and_preserves_other_text() {
    let reading = "ｶﾞぱヴ・。Ａ🙂";
    assert_eq!(
        PhoneticType::HalfWidthKatakana.display(reading),
        "ｶﾞﾊﾟｳﾞ･｡Ａ🙂"
    );
    assert_eq!(
        PhoneticType::FullWidthKatakana.display(reading),
        "ガパヴ・。Ａ🙂"
    );
    assert_eq!(PhoneticType::Hiragana.display(reading), "がぱゔ・。Ａ🙂");
    assert_eq!(PhoneticType::NoConversion.display(reading), reading);
    assert_eq!(PhoneticType::Hiragana.display("ヷヸヹヺ"), "わ゙ゐ゙ゑ゙を゙");
    assert_eq!(
        PhoneticType::FullWidthKatakana.display("わ゙ゐ゙ゑ゙を゙"),
        "ヷヸヹヺ"
    );
    assert_eq!(
        PhoneticType::HalfWidthKatakana.display("わ゙ゐ゙ゑ゙を゙"),
        "ﾜﾞヸヹｦﾞ"
    );
}

impl PhoneticType {
    pub(crate) fn display(self, reading: &str) -> String {
        use unicode_normalization::UnicodeNormalization;
        use unicode_segmentation::UnicodeSegmentation;

        if self == Self::NoConversion {
            return reading.to_owned();
        }
        const FULL: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン゙゚";
        let mut output = String::new();
        for cluster in reading.graphemes(true) {
            if !cluster.chars().all(|ch| matches!(ch, '。' | '「' | '」' | '、' | '\u{3041}'..='\u{30ff}' | '\u{ff61}'..='\u{ff9f}')) {
                output.push_str(cluster);
                continue;
            }
            let kana = cluster
                .nfkc()
                .nfd()
                .map(|ch| match (self, ch) {
                    (Self::Hiragana, 'ァ'..='ヶ' | 'ヽ'..='ヾ') => {
                        char::from_u32(ch as u32 - 0x60).unwrap()
                    }
                    (
                        Self::FullWidthKatakana | Self::HalfWidthKatakana,
                        'ぁ'..='ゖ' | 'ゝ'..='ゞ',
                    ) => char::from_u32(ch as u32 + 0x60).unwrap(),
                    _ => ch,
                })
                .nfc();
            if self == Self::HalfWidthKatakana {
                output.extend(kana.flat_map(|ch| {
                    let mut decomposed = [None; 2];
                    let mut index = 0;
                    unicode_normalization::char::decompose_canonical(ch, |part| {
                        if index < decomposed.len() {
                            decomposed[index] = FULL
                                .chars()
                                .position(|full| full == part)
                                .and_then(|offset| char::from_u32(0xff61 + offset as u32));
                        }
                        index += 1;
                    });
                    if index > decomposed.len() || decomposed[..index].iter().any(Option::is_none) {
                        [Some(ch), None]
                    } else {
                        decomposed
                    }
                    .into_iter()
                    .flatten()
                }));
            } else {
                output.extend(kana);
            }
        }
        output
    }

    pub(crate) fn xml(self) -> &'static str {
        match self {
            Self::HalfWidthKatakana => "halfwidthKatakana",
            Self::FullWidthKatakana => "fullwidthKatakana",
            Self::Hiragana => "Hiragana",
            Self::NoConversion => "noConversion",
        }
    }

    pub(crate) fn from_xml(value: &str) -> Option<Self> {
        [
            Self::HalfWidthKatakana,
            Self::FullWidthKatakana,
            Self::Hiragana,
            Self::NoConversion,
        ]
        .into_iter()
        .find(|kind| kind.xml() == value.trim())
    }
}

impl PhoneticAlignment {
    pub(crate) fn xml(self) -> &'static str {
        match self {
            Self::NoControl => "noControl",
            Self::Left => "left",
            Self::Center => "center",
            Self::Distributed => "distributed",
        }
    }
}

fn equivalent_cell_graphemes(a: &str, b: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    a == b || a.nfc().eq(b.nfc())
}

pub(crate) fn cell_rich_text_slice(
    runs: &[CellTextRun],
    span: std::ops::Range<usize>,
) -> impl Iterator<Item = CellTextRun> {
    let first = runs.partition_point(|run| run.range.end <= span.start);
    runs[first..]
        .iter()
        .take_while(move |run| run.range.start < span.end)
        .filter_map(move |run| {
            let start = run.range.start.max(span.start);
            let end = run.range.end.min(span.end);
            (start < end).then(|| {
                let mut styled = run.clone();
                styled.range = (start - span.start)..(end - span.start);
                styled
            })
        })
}

// Consecutive matching graphemes, indexed before and after a cell edit.
// Keep the edges first. Inside the edit, only use unique, ordered anchors:
// never guess which occurrence inherited a reading when text is reordered.
fn cell_text_blocks(old_clusters: &[(usize, &str)], new_clusters: &[(usize, &str)]) -> Vec<(usize, usize, usize)> {
    use unicode_normalization::UnicodeNormalization;

    let prefix = old_clusters
        .iter()
        .zip(new_clusters)
        .take_while(|((_, a), (_, b))| equivalent_cell_graphemes(a, b))
        .count();
    let suffix = old_clusters[prefix..]
        .iter()
        .rev()
        .zip(new_clusters[prefix..].iter().rev())
        .take_while(|((_, a), (_, b))| equivalent_cell_graphemes(a, b))
        .count();
    let mut blocks = Vec::new();
    if prefix > 0 {
        blocks.push((0, 0, prefix));
    }
    let old_end = old_clusters.len() - suffix;
    let new_end = new_clusters.len() - suffix;
    if prefix < old_end && prefix < new_end {
        let mut positions = BTreeMap::<String, [Option<usize>; 2]>::new();
        for (side, clusters) in [old_clusters, new_clusters].into_iter().enumerate() {
            for (index, &(_, cluster)) in clusters.iter().enumerate() {
                let pair = positions.entry(cluster.nfc().collect()).or_default();
                pair[side] = Some(if pair[side].is_some() { usize::MAX } else { index });
            }
        }
        let mut anchors: Vec<_> = positions.into_values().filter_map(|pair| {
            let (i, j) = (pair[0]?, pair[1]?);
            ((prefix..old_end).contains(&i) && (prefix..new_end).contains(&j)).then_some((i, j))
        }).collect();
        anchors.sort_unstable();
        if anchors.windows(2).all(|w| w[0].1 < w[1].1) {
            for (i, j) in anchors {
                if let Some((x, y, len)) = blocks.last_mut() {
                    let (a, b) = (*x + *len, *y + *len);
                    // Repeated characters between two anchors are unambiguous
                    // when the entire intervening sequence is unchanged.
                    if i - a == j - b && old_clusters[a..i].iter().zip(&new_clusters[b..j])
                        .all(|((_, l), (_, r))| equivalent_cell_graphemes(l, r))
                    {
                        *len += i - a + 1;
                        continue;
                    }
                }
                blocks.push((i, j, 1));
            }
        }
    }
    if suffix > 0 {
        blocks.push((old_end, new_end, suffix));
    }
    blocks
}

fn remap_cell_rich_text(old: &str, new: &str, runs: &[CellTextRun]) -> Vec<CellTextRun> {
    use unicode_segmentation::UnicodeSegmentation;

    if runs.is_empty() {
        return Vec::new();
    }
    let old_clusters: Vec<_> = old.grapheme_indices(true).collect();
    let new_clusters: Vec<_> = new.grapheme_indices(true).collect();
    let blocks = cell_text_blocks(&old_clusters, &new_clusters);
    // Extend a run across an insertion only when its formatting survives on both sides.
    let insertion = match blocks.as_slice() {
        &[(0, 0, prefix), (a, b, suffix)]
            if a == prefix && a < b && a + suffix == old_clusters.len() =>
        {
            Some(new_clusters[a].0..new_clusters[b].0)
        }
        _ => None,
    };
    let mut result: Vec<CellTextRun> = Vec::new();
    for run in runs {
        let first_result = result.len();
        let first_block = blocks.partition_point(|&(i, _, n)| {
            let (start, text) = old_clusters[i + n - 1];
            start + text.len() <= run.range.start
        });
        for &(i, j, n) in &blocks[first_block..] {
            if old_clusters[i].0 >= run.range.end {
                break;
            }
            let from = &old_clusters[i..i + n];
            let to = &new_clusters[j..j + n];
            let first =
                from.partition_point(|&(start, cluster)| start + cluster.len() <= run.range.start);
            for (&(old_start, old_cluster), &(new_start, new_cluster)) in
                from[first..].iter().zip(&to[first..])
            {
                if old_start >= run.range.end {
                    break;
                }
                let old_end = old_start + old_cluster.len();
                let range = if old_cluster == new_cluster {
                    new_start + (run.range.start.max(old_start) - old_start)
                        ..new_start + (run.range.end.min(old_end) - old_start)
                } else if run.range.start <= old_start && old_end <= run.range.end {
                    new_start..new_start + new_cluster.len()
                } else {
                    // A partial cluster has no equivalent byte range after normalization.
                    continue;
                };
                if range.is_empty() {
                    continue;
                }
                if result.len() > first_result
                    && let Some(previous) = result.last_mut()
                    && (previous.range.end == range.start
                        || insertion.as_ref().is_some_and(|inserted| {
                            previous.range.end == inserted.start && range.start == inserted.end
                        }))
                {
                    previous.range.end = range.end;
                } else {
                    let mut retained = run.clone();
                    retained.range = range;
                    result.push(retained);
                }
            }
        }
    }
    result
}

#[test]
fn text_inserted_inside_one_cell_run_inherits_its_format() {
    let original = "前東京大阪後";
    let cell = Cell {
        input: original.into(),
        original_input: Some(original.into()),
        rich_text_runs: vec![
            CellTextRun {
                range: "前".len().."前東京".len(),
                bold: Some(true),
                color: Some([24, 84, 120]),
                ..Default::default()
            },
            CellTextRun {
                range: "前東京".len().."前東京大阪".len(),
                italic: Some(true),
                ..Default::default()
            },
        ],
        phonetic_text: Some("おおさか".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 3,
            end: 5,
            text: "おおさか".into(),
        }],
        show_phonetic: true,
        ..Default::default()
    };

    let mut inside = cell.clone();
    inside.set_user_input("前東👩‍💻京大阪後".into());
    assert_eq!(inside.rich_text_runs.len(), 2);
    let first = &inside.rich_text_runs[0];
    assert_eq!(&inside.input[first.range.clone()], "東👩‍💻京");
    assert_eq!(first.bold, Some(true));
    assert_eq!(first.color, Some([24, 84, 120]));
    assert_eq!(inside.phonetic_runs[0].start, 8);
    assert_eq!(inside.phonetic_runs[0].text, "おおさか");
    assert!(inside.show_phonetic);

    let mut between = cell;
    between.set_user_input("前東京と大阪後".into());
    assert_eq!(between.rich_text_runs.len(), 2);
    assert_eq!(&between.input[between.rich_text_runs[0].range.clone()], "東京");
    assert_eq!(&between.input[between.rich_text_runs[1].range.clone()], "大阪");
}

fn remap_phonetic_runs(old: &str, new: &str, runs: &[PhoneticRun]) -> Vec<PhoneticRun> {
    use unicode_segmentation::UnicodeSegmentation;

    if runs.is_empty() {
        return Vec::new();
    }
    let old_clusters: Vec<_> = old.grapheme_indices(true).collect();
    let new_clusters: Vec<_> = new.grapheme_indices(true).collect();
    let blocks = cell_text_blocks(&old_clusters, &new_clusters);
    let offsets = |clusters: &[(usize, &str)]| {
        let mut units = 0;
        std::iter::once(0).chain(clusters.iter().map(|(_, cluster)| {
            units += cluster.encode_utf16().count();
            units
        })).collect::<Vec<_>>()
    };
    let old_units = offsets(&old_clusters);
    let new_units = offsets(&new_clusters);
    runs.iter()
        .filter_map(|run| {
            let first = old_units.binary_search(&run.start).ok()?;
            let last = old_units.binary_search(&run.end).ok()?;
            let block = blocks.partition_point(|&(i, _, n)| i + n <= first);
            let &(i, j, n) = blocks.get(block)?;
            if first < i || first >= last || last > i + n {
                return None;
            }
            let start = new_units[j + first - i];
            let end = new_units[j + last - i];
            Some(PhoneticRun {
                start,
                end,
                text: run.text.clone(),
            })
        })
        .collect()
}

#[test]
fn editing_both_sides_keeps_only_unambiguous_readings() {
    let reading = |start, end| PhoneticRun { start, end, text: "よみ".into() };
    let old = "旧か\u{3099}中中山様";
    let new = "👩‍💻が中中山さん";
    let shifted = remap_phonetic_runs(old, new, &[reading(1, 6)]);
    assert_eq!(shifted, [reading(5, 9)]);
    for (old, new) in [
        ("旧生生様", "新生さん"),
        ("旧生様", "新生生さん"),
        ("旧東京様", "新京東さん"),
        ("旧東京様", "新東🦀京さん"),
    ] {
        assert!(remap_phonetic_runs(old, new, &[reading(1, 3)]).is_empty());
        if !old.contains("東京") {
            assert!(remap_phonetic_runs(old, new, &[reading(1, 2)]).is_empty());
        }
    }
}

#[test]
fn name_surrounded_by_two_edits_keeps_ruby_and_bold_in_xls_and_xlsx() {
    let old = "旧𠮷野様";
    let new = "営業🦀𠮷野さん";
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else { unreachable!() };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.set_input(old.into());
    cell.original_input = Some(old.into());
    cell.phonetic_text = Some("よしの".into());
    cell.phonetic_runs = vec![PhoneticRun { start: 1, end: 4, text: "よしの".into() }];
    cell.show_phonetic = true;
    cell.rich_text_runs = vec![CellTextRun {
        range: "旧".len().."旧𠮷野".len(),
        bold: Some(true),
        ..Default::default()
    }];
    cell.set_user_input(new.into());
    book.recalculate();
    for ext in ["xls", "xlsx"] {
        let path = std::env::temp_dir().join(format!("{}.{ext}", new_chart_id()));
        crate::formats::save(&mut book.clone(), &path).unwrap();
        let result = crate::formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(ss) = result.unwrap().content else { panic!() };
        let cell = &ss[0].cells["A1"];
        assert_eq!(cell.display, new);
        assert_eq!(cell.phonetic_runs, [PhoneticRun { start: 4, end: 7, text: "よしの".into() }]);
        assert!(cell.rich_text_runs.iter().any(|run|
            run.bold == Some(true) && &new[run.range.clone()] == "𠮷野"
        ), "{ext}: {:?}", cell.rich_text_runs);
    }
}

#[test]
fn cell_normalization_preserves_phonetic_and_rich_text_ranges() {
    let original = "👩‍💻か\u{3099}中川";
    let mut cell = Cell {
        input: original.into(),
        original_input: Some(original.into()),
        phonetic_text: Some("がちゅうかわ".into()),
        phonetic_runs: vec![
            PhoneticRun {
                start: 5,
                end: 7,
                text: "が".into(),
            },
            PhoneticRun {
                start: 7,
                end: 8,
                text: "ちゅう".into(),
            },
            PhoneticRun {
                start: 8,
                end: 9,
                text: "かわ".into(),
            },
        ],
        rich_text_runs: vec![
            CellTextRun {
                range: original.find('か').unwrap()..original.find('川').unwrap(),
                bold: Some(true),
                ..Default::default()
            },
            CellTextRun {
                range: original.find('川').unwrap()..original.len(),
                italic: Some(true),
                ..Default::default()
            },
        ],
        show_phonetic: true,
        ..Cell::default()
    };
    let edited = "👩‍💻が日本川";
    cell.set_user_input(edited.into());
    assert_eq!(cell.rich_text_runs.len(), 2);
    assert_eq!(&edited[cell.rich_text_runs[0].range.clone()], "が");
    assert_eq!(cell.rich_text_runs[0].bold, Some(true));
    assert_eq!(&edited[cell.rich_text_runs[1].range.clone()], "川");
    assert_eq!(cell.rich_text_runs[1].italic, Some(true));
    assert!(cell.has_current_phonetic());
    assert!(cell.show_phonetic);
    assert_eq!(cell.phonetic_text.as_deref(), Some("がかわ"));
    assert_eq!(
        (cell.phonetic_runs[0].start, cell.phonetic_runs[0].end),
        (5, 6)
    );
    assert_eq!(
        (cell.phonetic_runs[1].start, cell.phonetic_runs[1].end),
        (8, 9)
    );
}

#[test]
fn editing_a_cell_with_an_implicit_reading_preserves_its_unchanged_parent() {
    let old = "'か\u{3099}山";
    let mut cell = Cell {
        input: old.into(),
        original_input: Some(old.into()),
        phonetic_text: Some("がやま".into()),
        show_phonetic: true,
        ..Cell::default()
    };
    let mut replaced = cell.clone();
    let edited = "'👩‍💻が山";
    cell.set_user_input(edited.into());
    replaced.set_replaced_input(edited.into(), &[1..old.len()], &edited[1..]);
    assert!(cell.shows_current_phonetic());
    assert_eq!(
        cell.phonetic_runs,
        [PhoneticRun {
            start: 5,
            end: 7,
            text: "がやま".into(),
        }]
    );
    assert_eq!(replaced.phonetic_runs, cell.phonetic_runs);
    cell.set_user_input("'👩‍💻が川".into());
    assert!(cell.phonetic_text.is_none());
}

#[test]
fn replacing_one_of_two_identical_parents_keeps_the_surviving_reading() {
    let original = "生生";
    let mut cell = Cell {
        input: original.into(),
        original_input: Some(original.into()),
        phonetic_text: Some("なませい".into()),
        phonetic_runs: vec![
            PhoneticRun {
                start: 0,
                end: 1,
                text: "なま".into(),
            },
            PhoneticRun {
                start: 1,
                end: 2,
                text: "せい".into(),
            },
        ],
        rich_text_runs: vec![CellTextRun {
            range: "生".len()..original.len(),
            bold: Some(true),
            ..Default::default()
        }],
        show_phonetic: true,
        ..Cell::default()
    };
    let edits = [0.."生".len()];
    cell.set_replaced_input("生".into(), &edits, "");
    assert_eq!(cell.phonetic_text.as_deref(), Some("せい"));
    assert_eq!(cell.phonetic_runs[0].start, 0);
    assert_eq!(cell.phonetic_runs[0].end, 1);
    assert_eq!(cell.rich_text_runs[0].range, 0.."生".len());
    assert_eq!(cell.rich_text_runs[0].bold, Some(true));
    assert!(cell.shows_current_phonetic());
}

#[test]
fn replacing_multiple_matches_preserves_unchanged_readings_and_styles_inside_each_match() {
    let original = "東京駅👩‍💻東京駅";
    let mut cell = Cell {
        input: original.into(),
        original_input: Some(original.into()),
        phonetic_text: Some("とうきょうえきとうきょうえき".into()),
        show_phonetic: true,
        ..Cell::default()
    };
    for (offset, _) in original.match_indices("東京駅") {
        let unit = original[..offset].encode_utf16().count();
        cell.phonetic_runs.extend([
            PhoneticRun {
                start: unit,
                end: unit + 2,
                text: "とうきょう".into(),
            },
            PhoneticRun {
                start: unit + 2,
                end: unit + 3,
                text: "えき".into(),
            },
        ]);
        cell.rich_text_runs.push(CellTextRun {
            range: offset..offset + "東京駅".len(),
            bold: Some(true),
            ..Default::default()
        });
    }

    let replacement = "東京空港";
    let search = crate::text_search::Search::new("東京駅", true);
    let (input, ranges) = search.replace_with_ranges(original, replacement).unwrap();
    cell.set_replaced_input(input, &ranges, replacement);
    assert_eq!(cell.input, "東京空港👩‍💻東京空港");
    assert!(cell.has_current_phonetic());
    assert_eq!(cell.phonetic_text.as_deref(), Some("とうきょうとうきょう"));
    assert_eq!(
        cell.phonetic_runs
            .iter()
            .map(|run| (run.start, run.end))
            .collect::<Vec<_>>(),
        [(0, 2), (9, 11)]
    );
    assert_eq!(cell.rich_text_runs.len(), 2);
    assert!(
        cell.rich_text_runs
            .iter()
            .all(|run| { &cell.input[run.range.clone()] == "東京" && run.bold == Some(true) })
    );
}

impl Cell {
    pub(crate) fn clear_phonetic(&mut self) {
        self.phonetic_text = None;
        self.phonetic_runs.clear();
        self.phonetic_font = None;
        self.phonetic_alignment = None;
        self.phonetic_type = None;
        self.xls_phonetic_extension = None;
        self.show_phonetic = false;
        self.phonetic_visibility = Some(false);
        self.phonetic_edited = true;
    }

    pub(crate) fn shows_current_phonetic(&self) -> bool {
        self.show_phonetic && self.has_current_phonetic()
    }

    pub(crate) fn has_current_phonetic(&self) -> bool {
        self.phonetic_text.is_some() && self.original_input.as_deref() == Some(self.input.as_str())
    }

    // PHONETIC and reading-order sort use the entire cell, even for hidden
    // guides. Only convert annotated spans. Offsets count UTF-16 code units.
    pub(crate) fn phonetic_value(&self) -> Option<String> {
        if !self.has_current_phonetic() {
            return None;
        }
        let base = self.input.strip_prefix('\'').unwrap_or(&self.input);
        let runs = self.effective_phonetic_runs(base);
        let first = runs.first()?;
        let kind = self.phonetic_type.unwrap_or(PhoneticType::NoConversion);
        if runs.len() == 1 && first.start == 0 && first.end == base.encode_utf16().count() {
            return Some(kind.display(&first.text));
        }
        let units: Vec<_> = base.encode_utf16().collect();
        let mut value = String::with_capacity(base.len());
        let mut offset = 0;
        for run in runs.iter() {
            value.push_str(&String::from_utf16_lossy(&units[offset..run.start]));
            value.push_str(&kind.display(&run.text));
            offset = run.end;
        }
        value.push_str(&String::from_utf16_lossy(&units[offset..]));
        Some(value)
    }

    pub(crate) fn default_phonetic_font(&self) -> Style {
        self.default_phonetic_font_with_parent_size().0
    }

    pub(crate) fn default_phonetic_font_with_parent_size(&self) -> (Style, f32) {
        let (size, first_parent_run) = self.phonetic_parent_format();
        let mut style = Style {
            size: default_cell_phonetic_size(size),
            cell_script: CellTextScript::Baseline,
            underline: "none".into(),
            strike: false,
            ..self.style.clone()
        };
        if let Some(run) = first_parent_run {
            if let Some(font) = &run.font {
                style.font.clone_from(font);
            }
            if run.text_language.is_some() || run.font_charset.is_some() {
                style.text_language.clone_from(&run.text_language);
                style.font_charset = run.font_charset;
            }
        }
        (style, size)
    }

    pub(crate) fn phonetic_parent_size(&self) -> f32 {
        self.phonetic_parent_format().0
    }

    fn phonetic_parent_format(&self) -> (f32, Option<&CellTextRun>) {
        let parent = self.style.size;
        let script_size = |mut size, script: CellTextScript| {
            let mut baseline_shift = 0.;
            crate::formats::word_runs::apply_script(
                &mut size,
                &mut baseline_shift,
                script.direction(),
            );
            size
        };
        let unformatted = script_size(parent, self.style.cell_script);
        let base = self.input.strip_prefix('\'').unwrap_or(&self.input);
        let Some(rich) = self.current_rich_text(base) else {
            return (unformatted, None);
        };
        let Some(reading) = self.phonetic_text.as_deref() else {
            return (unformatted, None);
        };
        let annotated = self.phonetic_runs_for(base, reading);
        let first_parent = annotated.first().map_or(0, |run| run.start);
        let mut offset = 0;
        let mut boundaries: Vec<_> = base
            .char_indices()
            .map(|(byte, character)| {
                let boundary = (byte, offset);
                offset += character.len_utf16();
                boundary
            })
            .collect();
        boundaries.push((base.len(), offset));
        let utf16 = |byte| {
            boundaries
                .binary_search_by_key(&byte, |&(byte, _)| byte)
                .ok()
                .map(|index| boundaries[index].1)
        };
        let includes_reading = |start, end| {
            let first = annotated.partition_point(|run| run.end <= start);
            start < end
                && (annotated.is_empty() || annotated.get(first).is_some_and(|run| run.start < end))
        };
        // Only text with a reading contributes. A small cell-wide size
        // should not shrink ruby if every annotated grapheme overrides it.
        let mut smallest = f32::INFINITY;
        let mut previous_end = 0;
        let mut first_parent_run = None;
        for run in rich {
            let Some((start, end)) = utf16(run.range.start).zip(utf16(run.range.end)) else {
                continue;
            };
            if start < previous_end || start >= end {
                continue;
            }
            if (start..end).contains(&first_parent) {
                first_parent_run = Some(run);
            }
            if includes_reading(previous_end, start) {
                smallest = smallest.min(unformatted);
            }
            if includes_reading(start, end) {
                let size = script_size(
                    run.size.unwrap_or(parent),
                    run.script.unwrap_or(self.style.cell_script),
                );
                if size.is_finite() && size > 0. {
                    smallest = smallest.min(size);
                }
            }
            previous_end = end;
        }
        if includes_reading(previous_end, offset) {
            smallest = smallest.min(unformatted);
        }
        let size = if smallest.is_finite() {
            smallest
        } else {
            unformatted
        };
        (size, first_parent_run)
    }

    pub(crate) fn scaled_phonetic_size(&self, base_size: f32) -> f32 {
        let size = self.phonetic_font.as_ref().map_or_else(
            || default_cell_phonetic_size(self.phonetic_parent_size()),
            |font| font.size,
        );
        self.scale_phonetic_size(size, base_size)
    }

    pub(crate) fn scaled_phonetic_font(&self, base_size: f32) -> Style {
        let mut font = self
            .phonetic_font
            .clone()
            .unwrap_or_else(|| self.default_phonetic_font());
        font.size = self.scale_phonetic_size(font.size, base_size);
        font
    }

    fn scale_phonetic_size(&self, size: f32, base_size: f32) -> f32 {
        let size = size * (base_size / self.style.size);
        if size.is_finite() && size > 0. {
            size
        } else {
            default_ruby_size(base_size)
        }
    }

    pub(crate) fn current_rich_text(&self, text: &str) -> Option<&[CellTextRun]> {
        (!self.rich_text_runs.is_empty()
            && self.original_input.as_deref() == Some(self.input.as_str())
            && self.input.strip_prefix('\'').unwrap_or(&self.input) == text)
            .then_some(&self.rich_text_runs)
    }

    pub(crate) fn format_inline_text(
        &mut self,
        range: std::ops::Range<usize>,
        format: InlineCellFormat<'_>,
    ) -> Option<bool> {
        use crate::ui_abi::HomeFormat;
        let text = self.input.strip_prefix('\'').unwrap_or(&self.input);
        if text.get(range.clone()).is_none_or(str::is_empty) {
            return None;
        }
        let original = self.current_rich_text(text).unwrap_or(&[]);
        let run_at = |byte| {
            let index = original.partition_point(|run| run.range.end <= byte);
            original.get(index).filter(|run| run.range.contains(&byte))
        };
        let first = run_at(range.start).map_or_else(
            || self.style.clone(),
            |run| crate::layout::cell_run_style(&self.style, run, 1.),
        );
        let mut bounds = vec![range.start, range.end];
        bounds.extend(
            original
                .iter()
                .flat_map(|run| [run.range.start, run.range.end]),
        );
        bounds.sort_unstable();
        bounds.dedup();
        let mut runs = Vec::<CellTextRun>::new();
        for segment in bounds.windows(2) {
            let span = segment[0]..segment[1];
            let current = run_at(span.start);
            let mut run = current.cloned().unwrap_or_default();
            if range.contains(&span.start) {
                match format {
                    InlineCellFormat::Font(name) => run.font = Some(name.into()),
                    InlineCellFormat::Size(size) => run.size = Some(size),
                    InlineCellFormat::Color(color) => run.color = Some(color),
                    InlineCellFormat::Script(script) => run.script = Some(script),
                    InlineCellFormat::Emphasis(HomeFormat::Bold) => run.bold = Some(!first.bold),
                    InlineCellFormat::Emphasis(HomeFormat::Italic) => {
                        run.italic = Some(!first.italic);
                    }
                    InlineCellFormat::Emphasis(HomeFormat::Underline) => {
                        let underline = if first.underline == "none" { "single" } else { "none" };
                        run.underline = Some(underline.into());
                    }
                    InlineCellFormat::Emphasis(HomeFormat::Strike) => {
                        run.strike = Some(!first.strike);
                    }
                    _ => return None,
                }
            } else if current.is_none() {
                continue;
            }
            if let Some(previous) = runs.last_mut()
                && previous.range.end == span.start
            {
                run.range = previous.range.clone();
                if *previous == run {
                    previous.range.end = span.end;
                    continue;
                }
            }
            run.range = span;
            runs.push(run);
        }
        if runs == original {
            return Some(false);
        }
        self.original_input = Some(self.input.clone());
        self.rich_text_runs = runs;
        self.rich_text_edited = true;
        Some(true)
    }

    pub(crate) fn phonetic_runs_for(&self, base: &str, reading: &str) -> &[PhoneticRun] {
        use unicode_segmentation::UnicodeSegmentation;

        if self.phonetic_runs.is_empty() {
            return &[];
        }
        let mut graphemes = base.graphemes(true);
        let mut boundary = 0;
        let mut is_boundary = |index| {
            while boundary < index {
                let Some(grapheme) = graphemes.next() else {
                    return false;
                };
                boundary += grapheme.encode_utf16().count();
            }
            boundary == index
        };
        let mut remaining = reading;
        let mut previous_end = 0;
        for run in &self.phonetic_runs {
            if run.start < previous_end
                || run.start >= run.end
                || !is_boundary(run.start)
                || !is_boundary(run.end)
                || run.text.is_empty()
            {
                return &[];
            }
            let Some(suffix) = remaining.strip_prefix(&run.text) else {
                return &[];
            };
            remaining = suffix;
            previous_end = run.end;
        }
        if remaining.is_empty() {
            &self.phonetic_runs
        } else {
            &[]
        }
    }

    pub(crate) fn effective_phonetic_runs<'a>(
        &'a self,
        base: &str,
    ) -> std::borrow::Cow<'a, [PhoneticRun]> {
        use std::borrow::Cow;
        let Some(reading) = self.phonetic_text.as_deref() else {
            return Cow::Borrowed(&[]);
        };
        if self.phonetic_runs.is_empty() && !base.is_empty() && !reading.is_empty() {
            // A reading with no stored ranges applies to the whole cell.
            return Cow::Owned(vec![PhoneticRun {
                start: 0,
                end: base.encode_utf16().count(),
                text: reading.into(),
            }]);
        }
        Cow::Borrowed(self.phonetic_runs_for(base, reading))
    }

    fn quote_text_input(&self, input: &str) -> bool {
        self.style.number_format == "@"
            && !input.is_empty()
            && !input.starts_with('\'')
            && Self::needs_text_prefix(input)
    }

    pub(crate) fn has_user_input(&self, input: &str) -> bool {
        if self.quote_text_input(input) {
            self.input.strip_prefix('\'') == Some(input)
        } else {
            self.input == input
        }
    }

    pub(crate) fn wrap_multiline_text(&mut self) {
        if !self.input.starts_with('=') && self.input.contains(['\r', '\n']) {
            self.style.wrap = true;
        }
    }

    pub(crate) fn set_user_input(&mut self, mut input: String) {
        if self.quote_text_input(&input) {
            input.insert(0, '\'');
        }
        if self.style.number_format.eq_ignore_ascii_case("General")
            && !input.starts_with(['=', '\''])
            && let Some((_, Some(format))) = ironcalc_base::numeric_input(&input, "en")
        {
            self.style.number_format = format;
        }
        self.set_input(input);
    }

    pub(crate) fn set_input(&mut self, input: String) {
        if self.input == input {
            return;
        }
        if self.phonetic_text.is_some() || !self.rich_text_runs.is_empty() {
            let old = self.input.strip_prefix('\'').unwrap_or(&self.input);
            let new = input.strip_prefix('\'').unwrap_or(&input);
            let mut remapped = Vec::new();
            let mut readings = Vec::new();
            if self.original_input.as_deref() == Some(self.input.as_str())
                && (input.starts_with('\'') || !Self::needs_text_prefix(&input))
            {
                remapped = remap_cell_rich_text(old, new, &self.rich_text_runs);
                readings = remap_phonetic_runs(old, new, &self.effective_phonetic_runs(old));
            }
            self.set_remapped_text(&input, remapped, readings);
        }
        self.input = input;
    }

    pub(crate) fn set_replaced_input(
        &mut self,
        input: String,
        edits: &[std::ops::Range<usize>],
        replacement: &str,
    ) {
        use unicode_normalization::UnicodeNormalization;

        let quote = usize::from(self.input.starts_with('\''));
        if edits.is_empty()
            || (self.phonetic_text.is_none() && self.rich_text_runs.is_empty())
            || self.original_input.as_deref() != Some(self.input.as_str())
            || quote != usize::from(input.starts_with('\''))
            || edits[0].start < quote
            || (quote == 0 && Self::needs_text_prefix(&input))
            || self.input.nfc().eq(input.nfc())
        {
            self.set_input(input);
            return;
        }
        let base = &self.input[quote..];
        let readings = self.effective_phonetic_runs(base);
        let mut phonetics = Vec::new();
        let mut rich = Vec::new();
        let (mut old_byte, mut new_byte, mut old_unit, mut new_unit) = (0, 0, 0, 0);
        let replacement_units = replacement.encode_utf16().count();
        for edit in edits
            .iter()
            .cloned()
            .chain(std::iter::once(self.input.len()..self.input.len()))
        {
            let end = edit.start - quote;
            let unchanged_units = base[old_byte..end].encode_utf16().count();
            rich.extend(
                cell_rich_text_slice(&self.rich_text_runs, old_byte..end).map(|mut run| {
                    run.range = new_byte + run.range.start..new_byte + run.range.end;
                    run
                }),
            );
            for run in &readings[readings.partition_point(|run| run.start < old_unit)..] {
                if run.end > old_unit + unchanged_units {
                    break;
                }
                phonetics.push(PhoneticRun {
                    start: new_unit + (run.start - old_unit),
                    end: new_unit + (run.end - old_unit),
                    text: run.text.clone(),
                });
            }
            new_byte += end - old_byte;
            old_unit += unchanged_units;
            new_unit += unchanged_units;
            let replaced = &self.input[edit.clone()];
            let replaced_units = replaced.encode_utf16().count();
            if !replaced.is_empty() && !replacement.is_empty() {
                let replaced_styles: Vec<_> =
                    cell_rich_text_slice(&self.rich_text_runs, end..edit.end - quote).collect();
                rich.extend(
                    remap_cell_rich_text(replaced, replacement, &replaced_styles)
                        .into_iter()
                        .map(|mut run| {
                            run.range = new_byte + run.range.start..new_byte + run.range.end;
                            run
                        }),
                );

                let start = readings.partition_point(|run| run.start < old_unit);
                let end = start
                    + readings[start..].partition_point(|run| run.end <= old_unit + replaced_units);
                let replaced_readings: Vec<_> = readings[start..end]
                    .iter()
                    .map(|run| PhoneticRun {
                        start: run.start - old_unit,
                        end: run.end - old_unit,
                        text: run.text.clone(),
                    })
                    .collect();
                phonetics.extend(
                    remap_phonetic_runs(replaced, replacement, &replaced_readings)
                        .into_iter()
                        .map(|mut run| {
                            run.start += new_unit;
                            run.end += new_unit;
                            run
                        }),
                );
            }
            new_byte += replacement.len();
            old_byte = edit.end - quote;
            new_unit += replacement_units;
            old_unit += replaced_units;
        }
        retain_valid_phonetic_runs(&input[quote..], &mut phonetics);
        self.set_remapped_text(&input, rich, phonetics);
        self.input = input;
    }

    fn set_remapped_text(
        &mut self,
        input: &str,
        rich: Vec<CellTextRun>,
        readings: Vec<PhoneticRun>,
    ) {
        if self.phonetic_text.is_some() {
            if readings.is_empty() {
                self.clear_phonetic();
            } else {
                self.phonetic_text = Some(readings.iter().map(|run| run.text.as_str()).collect());
                self.phonetic_runs = readings;
                self.xls_phonetic_extension = None;
                self.phonetic_edited = true;
            }
        }
        if !self.rich_text_runs.is_empty() {
            self.rich_text_runs = rich;
            self.rich_text_edited = true;
        }
        if self.phonetic_text.is_some() || !self.rich_text_runs.is_empty() {
            self.original_input = Some(input.into());
        }
    }

    pub(crate) fn needs_text_prefix(input: &str) -> bool {
        input.is_empty()
            || input.starts_with(['=', '\'', '#', '+', '-'])
            || input.parse::<f64>().is_ok()
            || input.eq_ignore_ascii_case("TRUE")
            || input.eq_ignore_ascii_case("FALSE")
            || ironcalc_base::numeric_input(input, "en").is_some()
    }

    pub(crate) fn literal_number(&self) -> Option<&str> {
        if self.input.parse::<f64>().is_ok_and(f64::is_finite) {
            return Some(&self.input);
        }
        (self.value_type == 1
            && ironcalc_base::numeric_input(&self.input, "en").is_some()
            && self.value.parse::<f64>().is_ok_and(f64::is_finite))
        .then_some(&self.value)
    }

    pub fn number(&self) -> Option<f64> {
        if self.value_type == 2 || self.value_type == 4 || self.value_type == 16 {
            return None;
        }
        self.value
            .parse::<f64>()
            .ok()
            .or_else(|| self.input.parse::<f64>().ok())
            .filter(|n| n.is_finite())
    }
}
/// BIFF8 hyperlinks are inert. Only the placement changes during grid edits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct XlsHyperlink {
    pub area: PrintArea,
    pub payload: std::sync::Arc<Vec<u8>>,
    pub continuation: std::sync::Arc<Vec<Vec<u8>>>,
    pub tooltip: Option<std::sync::Arc<Vec<u8>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sheet {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) xls_validation: Vec<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) xls_hyperlinks: Vec<XlsHyperlink>,
    /// Dynamic destinations are results, never persisted worksheet relationships.
    #[serde(skip)]
    pub(crate) formula_links: BTreeMap<(u32, u32), String>,
    /// Session-only search filter, independent of the workbook autoFilter.
    #[serde(skip)]
    pub(crate) view_filter: (String, bool),
    /// Include row one with matching data, without changing workbook metadata.
    #[serde(skip)]
    pub(crate) view_filter_header: bool,
    /// Sorted matches before adding repeat titles, only on filtered print copies.
    #[serde(skip)]
    pub(crate) print_view_matches: Vec<u32>,
    #[serde(default, alias = "legacy_phonetic_defaults", skip_serializing_if = "Option::is_none")]
    pub(crate) phonetic_defaults: Option<SheetPhoneticDefaults>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) phonetic_defaults_edited: bool,
    #[serde(default)]
    pub date_system: crate::date_format::DateSystem,
    #[serde(skip)]
    pub(crate) normal_font: Option<std::sync::Arc<Style>>,
    #[serde(default)]
    pub right_to_left: bool,
    #[serde(default = "default_true")]
    pub show_gridlines: bool,
    #[serde(default = "default_true")]
    pub show_auto_page_breaks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gridline_color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_color: Option<[u8; 3]>,
    #[serde(default = "default_true")]
    pub show_headings: bool,
    #[serde(default = "default_true")]
    pub(crate) show_outline_symbols: bool,
    #[serde(default = "default_true")]
    pub(crate) outline_summary_below: bool,
    #[serde(default = "default_true")]
    pub(crate) outline_summary_right: bool,
    #[serde(default)]
    pub(crate) outline_apply_styles: bool,
    #[serde(default = "default_true")]
    pub show_zeros: bool,
    #[serde(default)]
    pub show_formulas: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_cell: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_origin: Option<(u32, u32)>,
    /// Counts of frozen rows and columns. Zero in both axes clears a saved split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) frozen_panes: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) selection_end: Option<(u32, u32)>,
    /// Last rectangular selection in each inactive frozen pane, in BIFF pane order.
    #[serde(default, alias = "inactive_pane_cells", skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) inactive_pane_selections: BTreeMap<u8, PaneSelection>,
    pub name: String,
    #[serde(default)]
    pub visibility: SheetVisibility,
    pub cells: BTreeMap<String, Cell>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) result_ranges: BTreeMap<String, PrintArea>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) fixed_arrays: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) calculated_array_cells: BTreeSet<String>,
    /// Dynamic results are recomputed from their anchor, never fed back as input.
    #[serde(skip)]
    pub(crate) spill_ranges: BTreeMap<String, PrintArea>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) saved_formula_filter_values: BTreeMap<String, Option<String>>,
    pub widths: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub automatic_column_widths: BTreeMap<u32, f32>,
    pub heights: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub automatic_row_heights: BTreeMap<u32, f32>,
    #[serde(default)]
    pub row_styles: BTreeMap<u32, Style>,
    #[serde(default)]
    pub column_styles: BTreeMap<u32, Style>,
    #[serde(skip)]
    pub row_style_cells: BTreeMap<u32, Cell>,
    #[serde(skip)]
    pub column_style_cells: BTreeMap<u32, Cell>,
    #[serde(default)]
    pub source_rows: BTreeMap<u32, u32>,
    #[serde(default)]
    pub source_rows_tracked: bool,
    #[serde(
        default,
        alias = "inserted_row_outlines",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub row_outline_levels: BTreeMap<u32, u8>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) collapsed_rows: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) individually_hidden_outline_rows: BTreeSet<u32>,
    #[serde(default = "default_row_height")]
    pub default_row_height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_row_height_custom: Option<bool>,
    #[serde(default)]
    pub default_rows_hidden: bool,
    #[serde(default = "default_column_width")]
    pub default_column_width: f32,
    #[serde(default)]
    pub hidden_rows: BTreeSet<u32>,
    #[serde(skip)]
    pub(crate) filtered_print_rows: BTreeSet<u32>,
    #[serde(skip)]
    pub(crate) saved_filter_bodies: Vec<PrintArea>,
    #[serde(default)]
    pub(crate) clear_saved_filter: bool,
    #[serde(default)]
    pub hidden_columns: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) column_outline_levels: BTreeMap<u32, u8>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) collapsed_columns: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) individually_hidden_outline_columns: BTreeSet<u32>,
    pub merges: Vec<String>,
    #[serde(default)]
    pub conditional_rules: Vec<ConditionalRule>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) unsupported_xls_conditional: bool,
    // BIFF worksheet PROTECT, OBJECTPROTECT, SCENPROTECT and PASSWORD, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sheet_protection: Option<[u16; 4]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) custom_protection: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) extended_sheet_lock: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) allow_cell_formatting: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) allow_row_formatting: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) allow_column_formatting: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) allow_auto_filter: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) worksheet_filter_active: bool,
    // Keep pending conditions in recovery snapshots, without cloning the source package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pending_auto_filter: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) pending_table_filter: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) pending_filter_rows: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) unsupported_xls_charts: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) unsupported_xls_pictures: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    // An empty string records deletion of the source extension until save.
    pub(crate) extended_conditional_xml: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) extended_bar_rules: Vec<ConditionalRule>,
    #[serde(skip)]
    pub conditional_cells: std::sync::Arc<BTreeMap<String, Cell>>,
    #[serde(skip)]
    pub(crate) pivot_missing_cells: std::sync::Arc<BTreeMap<String, Cell>>,
    #[serde(skip)]
    pub conditional_bars: std::sync::Arc<BTreeMap<String, ConditionalBar>>,
    #[serde(skip)]
    pub conditional_icons: std::sync::Arc<BTreeMap<String, ConditionalIcon>>,
    #[serde(skip)]
    pub conditional_borders: std::sync::Arc<BTreeMap<String, DifferentialBorders>>,
    pub charts: Vec<Chart>,
    #[serde(default)]
    pub pictures: Vec<Picture>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) header_images: BTreeMap<String, HeaderImageEdit>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(crate) removed_header_images: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub(crate) inherited_even_images: [bool; 6],
    #[serde(default)]
    pub shapes: Vec<Shape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) grouped_shapes: Vec<GroupedSheetShape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) grouped_pictures: Vec<GroupedSheetPicture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) grouped_charts: Vec<GroupedSheetChart>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_orientation_edits: BTreeMap<u32, GroupOrientation>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_picture_alpha_edits: BTreeMap<u32, BTreeMap<String, Vec<u32>>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_picture_grayscale_edits: BTreeMap<u32, BTreeMap<String, bool>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_picture_luminance_edits: BTreeMap<u32, BTreeMap<String, [i32; 2]>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_fill_edits: BTreeMap<u32, GroupFillEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_line_color_edits: BTreeMap<u32, GroupLineColorEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_line_width_edits: BTreeMap<u32, GroupLineWidthEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_line_dash_edits: BTreeMap<u32, GroupLineDashEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_line_end_edits: BTreeMap<u32, GroupLineEndEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_stroke_style_edits: BTreeMap<u32, GroupStrokeStyleEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_shape_text_edits: BTreeMap<u32, GroupShapeTextEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_text_run_style_edits: BTreeMap<u32, GroupTextRunStyleEdits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) group_text_alignment_edits: BTreeMap<u32, GroupTextAlignmentEdits>,
    #[serde(default)]
    pub source_drawing_count: u32,
    /// True only when every source drawing can be updated by the structural editor.
    #[serde(default)]
    pub source_drawings_supported: bool,
    pub print: PrintSettings,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) page_break_xml: BTreeMap<String, Option<Vec<u8>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) legacy_printer_paper: Option<LegacyPrinterPaper>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) xls_header_pictures: Vec<Vec<u8>>,
    #[serde(skip)]
    pub(crate) has_linked_printer: bool,
    #[serde(default)]
    pub source_part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) chart_sheet_print: Option<PrintSettings>,
    #[serde(default)]
    pub(crate) xls_chart_print_size: XlsChartPrintSize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) chart_print_centering: Option<[bool; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub note_part_edits: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) legacy_notes: BTreeMap<String, LegacyCellNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct LegacyPrinterPaper {
    pub stock: u16,
    pub records: std::sync::Arc<Vec<u8>>,
    #[serde(default)]
    pub options: Option<LegacyPrinterOptions>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct LegacyPrinterOptions {
    pub landscape: bool,
    pub copies: u16,
    pub dpi: [Option<u32>; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LegacyCellNote {
    pub author: String,
    pub text: String,
    #[serde(default)]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<DrawingAnchor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<LegacyNoteRun>,
    #[serde(default)]
    pub appearance: LegacyNoteAppearance,
    #[serde(default)]
    pub skip_print: bool,
    #[serde(default)]
    pub alignment: NoteTextAlignment,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NoteTextAlignment {
    pub horizontal: Option<ParagraphAlignment>,
    pub vertical: NoteVerticalAlignment,
    #[serde(default)]
    pub orientation: NoteTextOrientation,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u16)]
pub(crate) enum NoteTextOrientation {
    #[default]
    Horizontal,
    Vertical,
    Counterclockwise,
    Clockwise,
    Stacked,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum NoteVerticalAlignment {
    #[default]
    Top,
    Center,
    Bottom,
    Justify,
    Distributed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LegacyNoteRun {
    pub start: usize,
    pub style: Style,
    pub script: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LegacyNoteAppearance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_order: Option<CellReadingOrder>,
    /// Left, top, right, and bottom textbox margins in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insets: Option<[f32; 4]>,
    pub fill: Option<[u8; 3]>,
    pub stroke: Option<([u8; 3], f32)>,
}

impl Default for LegacyNoteAppearance {
    fn default() -> Self {
        Self {
            reading_order: None,
            insets: None,
            fill: Some([255, 255, 225]),
            stroke: Some(([0; 3], 0.75)),
        }
    }
}

impl LegacyCellNote {
    pub(crate) fn text_runs(&self) -> impl Iterator<Item = (&str, Option<&LegacyNoteRun>)> {
        let first = self.runs.first().map_or(self.text.len(), |run| run.start);
        self.text
            .get(..first)
            .into_iter()
            .map(|text| (text, None))
            .chain(self.runs.iter().enumerate().filter_map(|(i, run)| {
                let end = self
                    .runs
                    .get(i + 1)
                    .map_or(self.text.len(), |next| next.start);
                self.text.get(run.start..end).map(|text| (text, Some(run)))
            }))
            .filter(|(text, _)| !text.is_empty())
    }

    pub(crate) fn drawing_anchor(&self, row: u32, column: u32) -> DrawingAnchor {
        self.anchor
            .clone()
            .unwrap_or_else(|| DrawingAnchor::TwoCell {
                from: AnchorPoint {
                    row,
                    column: column + 1,
                    x_offset: 1.5,
                    y_offset: 1.5,
                },
                to: AnchorPoint {
                    row: row + 4,
                    column: column + 3,
                    x_offset: 1.5,
                    y_offset: 1.5,
                },
            })
    }
}
impl Sheet {
    pub(crate) fn check_result_range(&self, (top, left, bottom, right): PrintArea) -> crate::Result<()> {
        if let Some((_, &(a, b, z, d))) = self.result_ranges.iter().find(|(_, area)| {
            area.0 <= bottom && area.2 >= top && area.1 <= right && area.3 >= left
        }) {
            return Err(format!(
                "{}:{} は配列数式またはデータテーブルの結果です。値を変更できません",
                address(a, b), address(z, d)
            ));
        }
        Ok(())
    }

    pub(crate) fn chart_for_print(&self, (index, grouped): (usize, bool)) -> Option<&Chart> {
        if grouped {
            self.grouped_charts.get(index).map(|member| &member.chart)
        } else {
            self.charts.get(index)
        }
    }

    pub(crate) fn group_print(&self, order: u32) -> Option<bool> {
        self.group_placements()
            .find_map(|(z, (_, print))| (z == order).then_some(print))
    }

    pub(crate) fn group_anchor(&self, order: u32) -> Option<&DrawingAnchor> {
        self.group_placements()
            .find_map(|(z, (anchor, _))| (z == order).then_some(anchor))
    }

    pub(crate) fn group_placements(&self) -> impl Iterator<Item = (u32, (&DrawingAnchor, bool))> {
        self.grouped_shapes
            .iter()
            .map(|m| (m.shape.z_order, (&m.group_anchor, !m.shape.skip_print)))
            .chain(
                self.grouped_pictures
                    .iter()
                    .map(|m| (m.picture.z_order, (&m.group_anchor, !m.picture.skip_print))),
            )
            .chain(
                self.grouped_charts
                    .iter()
                    .map(|m| (m.chart.z_order, (&m.group_anchor, !m.chart.skip_print))),
            )
    }

    pub(crate) fn set_group_print(&mut self, order: u32, print: bool) {
        for (z, skip) in self
            .grouped_shapes
            .iter_mut()
            .map(|member| (member.shape.z_order, &mut member.shape.skip_print))
            .chain(
                self.grouped_pictures
                    .iter_mut()
                    .map(|member| (member.picture.z_order, &mut member.picture.skip_print)),
            )
            .chain(
                self.grouped_charts
                    .iter_mut()
                    .map(|member| (member.chart.z_order, &mut member.chart.skip_print)),
            )
        {
            if z == order {
                *skip = !print;
            }
        }
    }

    pub(crate) fn has_extended_conditional(&self) -> bool {
        self.extended_conditional_xml
            .as_deref()
            .is_some_and(|xml| !xml.is_empty())
    }

    pub fn new(name: &str) -> Self {
        Self {
            phonetic_defaults: None,
            phonetic_defaults_edited: false,
            date_system: Default::default(),
            normal_font: None,
            right_to_left: false,
            show_gridlines: true,
            show_auto_page_breaks: true,
            gridline_color: None,
            tab_color: None,
            show_headings: true,
            show_outline_symbols: true,
            outline_summary_below: true,
            outline_summary_right: true,
            outline_apply_styles: false,
            show_zeros: true,
            show_formulas: false,
            active_cell: None,
            view_origin: None,
            frozen_panes: None,
            selection_end: None,
            view_filter: Default::default(),
            view_filter_header: false,
            print_view_matches: Vec::new(),
            inactive_pane_selections: BTreeMap::new(),
            name: name.into(),
            visibility: SheetVisibility::Visible,
            cells: BTreeMap::new(),
            result_ranges: BTreeMap::new(),
            fixed_arrays: BTreeSet::new(),
            calculated_array_cells: BTreeSet::new(),
            spill_ranges: BTreeMap::new(),
            saved_formula_filter_values: BTreeMap::new(),
            widths: BTreeMap::new(),
            automatic_column_widths: BTreeMap::new(),
            heights: BTreeMap::new(),
            automatic_row_heights: BTreeMap::new(),
            row_styles: BTreeMap::new(),
            column_styles: BTreeMap::new(),
            row_style_cells: BTreeMap::new(),
            column_style_cells: BTreeMap::new(),
            source_rows: BTreeMap::new(),
            source_rows_tracked: false,
            row_outline_levels: BTreeMap::new(),
            collapsed_rows: BTreeSet::new(),
            individually_hidden_outline_rows: BTreeSet::new(),
            default_row_height: default_row_height(),
            default_row_height_custom: None,
            default_rows_hidden: false,
            default_column_width: default_column_width(),
            hidden_rows: BTreeSet::new(),
            filtered_print_rows: BTreeSet::new(),
            saved_filter_bodies: Vec::new(),
            clear_saved_filter: false,
            hidden_columns: BTreeSet::new(),
            column_outline_levels: BTreeMap::new(),
            collapsed_columns: BTreeSet::new(),
            individually_hidden_outline_columns: BTreeSet::new(),
            merges: vec![],
            conditional_rules: vec![],
            unsupported_xls_conditional: false,
            xls_validation: Vec::new(),
            xls_hyperlinks: Vec::new(),
            formula_links: BTreeMap::new(),
            sheet_protection: None,
            custom_protection: false,
            extended_sheet_lock: false,
            allow_cell_formatting: false,
            allow_row_formatting: false,
            allow_column_formatting: false,
            allow_auto_filter: false,
            worksheet_filter_active: false,
            pending_auto_filter: None,
            pending_table_filter: false,
            pending_filter_rows: BTreeSet::new(),
            unsupported_xls_charts: false,
            unsupported_xls_pictures: false,
            extended_conditional_xml: None,
            extended_bar_rules: vec![],
            conditional_cells: std::sync::Arc::new(BTreeMap::new()),
            pivot_missing_cells: std::sync::Arc::new(BTreeMap::new()),
            conditional_bars: std::sync::Arc::new(BTreeMap::new()),
            conditional_icons: std::sync::Arc::new(BTreeMap::new()),
            conditional_borders: std::sync::Arc::new(BTreeMap::new()),
            charts: vec![],
            pictures: vec![],
            header_images: BTreeMap::new(),
            removed_header_images: Default::default(),
            inherited_even_images: [false; 6],
            shapes: vec![],
            grouped_shapes: vec![],
            grouped_pictures: vec![],
            grouped_charts: vec![],
            group_orientation_edits: BTreeMap::new(),
            group_picture_alpha_edits: BTreeMap::new(),
            group_picture_grayscale_edits: BTreeMap::new(),
            group_picture_luminance_edits: BTreeMap::new(),
            group_fill_edits: BTreeMap::new(),
            group_line_color_edits: BTreeMap::new(),
            group_line_width_edits: BTreeMap::new(),
            group_line_dash_edits: BTreeMap::new(),
            group_line_end_edits: BTreeMap::new(),
            group_stroke_style_edits: BTreeMap::new(),
            group_shape_text_edits: BTreeMap::new(),
            group_text_run_style_edits: BTreeMap::new(),
            group_text_alignment_edits: BTreeMap::new(),
            source_drawing_count: 0,
            source_drawings_supported: true,
            print: PrintSettings::default(),
            page_break_xml: BTreeMap::new(),
            legacy_printer_paper: None,
            xls_header_pictures: Vec::new(),
            has_linked_printer: false,
            source_part: None,
            chart_sheet_print: None,
            xls_chart_print_size: XlsChartPrintSize::Proportional,
            chart_print_centering: None,
            note_part_edits: BTreeMap::new(),
            legacy_notes: BTreeMap::new(),
        }
    }
    pub fn cell(&self, r: u32, c: u32) -> Option<&Cell> {
        self.cells.get(&address(r, c))
    }
    pub fn display_cell(&self, r: u32, c: u32) -> Option<&Cell> {
        self.display_cell_at_address(r, c, &address(r, c))
    }
    pub(crate) fn display_cell_at_address(&self, r: u32, c: u32, address: &str) -> Option<&Cell> {
        self.pivot_missing_cells
            .get(address)
            .or_else(|| self.conditional_cells.get(address))
            .or_else(|| self.cells.get(address))
            .or_else(|| self.row_style_cells.get(&r))
            .or_else(|| self.column_style_cells.get(&c))
    }
    pub fn cell_with_defaults(&self, r: u32, c: u32) -> Option<&Cell> {
        self.cell(r, c)
            .or_else(|| self.row_style_cells.get(&r))
            .or_else(|| self.column_style_cells.get(&c))
    }
    pub(crate) fn basic_protection_editable(&self) -> bool {
        !self.extended_sheet_lock && !self.custom_protection
            && matches!(self.sheet_protection, None | Some([0, 0, 0, 0]) | Some([1, _, _, 0]))
    }

    pub(crate) fn cells_protected(&self) -> bool {
        self.extended_sheet_lock || self.sheet_protection.is_some_and(|flags| flags[0] != 0)
    }

    pub(crate) fn can_clear_saved_filters(&self) -> bool {
        (!self.cells_protected() || self.allow_auto_filter)
            && ((!self.clear_saved_filter && self.worksheet_filter_active)
                || !self.saved_filter_bodies.is_empty())
    }

    pub(crate) fn can_format_dimension(&self, axis: crate::sheet_edit::Axis) -> bool {
        !self.cells_protected() || match axis {
            crate::sheet_edit::Axis::Row => self.allow_row_formatting,
            crate::sheet_edit::Axis::Column => self.allow_column_formatting,
        }
    }

    // Caller resolves merged anchors and visibility in the current view.
    pub(crate) fn input_field(&self, row: u32, col: u32) -> bool {
        self.cell_style(row, col).is_some_and(|s| s.unlocked)
            && !self.result_ranges.values().any(|&(a, b, z, d)| {
                (a..=z).contains(&row) && (b..=d).contains(&col)
            })
    }

    pub(crate) fn check_cell_write(&self, row: u32, col: u32) -> crate::Result<()> {
        if self.cells_protected() && !self.cell_style(row, col).is_some_and(|s| s.unlocked) {
            return Err(format!("シート保護のため {}!{} は編集できません", self.name, address(row, col)));
        }
        Ok(())
    }

    pub(crate) fn cell_style(&self, row: u32, col: u32) -> Option<&Style> {
        self.cell(row, col)
            .map(|cell| &cell.style)
            .or_else(|| self.row_styles.get(&row))
            .or_else(|| self.column_styles.get(&col))
    }
    pub(crate) fn blank_cell(&self, row: u32, col: u32) -> Cell {
        Cell {
            style: self
                .row_styles
                .get(&row)
                .or_else(|| self.column_styles.get(&col))
                .cloned()
                .unwrap_or_else(|| Cell::default().style),
            ..Default::default()
        }
    }

    pub fn ensure_cell(&mut self, r: u32, c: u32) -> &mut Cell {
        let style = self
            .row_styles
            .get(&r)
            .or_else(|| self.column_styles.get(&c));
        self.cells.entry(address(r, c)).or_insert_with(|| Cell {
            style: style.cloned().unwrap_or_else(|| Cell::default().style),
            ..Default::default()
        })
    }
    pub fn extent(&self) -> (u32, u32) {
        self.cells
            .keys()
            .filter_map(|s| parse_address(s))
            .chain(self.merges.iter().filter_map(|s| {
                let (_, _, row, column) = range(s)?;
                (row <= 1_048_576 && column <= 16_384).then_some((row, column))
            }))
            .fold((1, 1), |a, b| (a.0.max(b.0), a.1.max(b.1)))
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SheetVisibility {
    #[default]
    Visible,
    Hidden,
    VeryHidden,
}
impl SheetVisibility {
    pub fn visible(self) -> bool {
        self == Self::Visible
    }
    pub fn xml(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden => "hidden",
            Self::VeryHidden => "veryHidden",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PrintDuplex {
    SingleSided,
    LongEdge,
    ShortEdge,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintSettings {
    #[serde(default)]
    pub slide_handout: crate::slides::Handout,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slide_handout_vertical: bool,
    #[serde(default)]
    pub slide_print_frame: bool,
    #[serde(default)]
    pub slide_print_hidden: bool,
    #[serde(default = "default_true")]
    pub slide_print_fit: bool,
    #[serde(
        default,
        alias = "slide_print_grayscale",
        deserialize_with = "slide_print_color"
    )]
    pub slide_print_color: SlidePrintColor,
    #[serde(default)]
    pub errors: PrintErrors,
    #[serde(default, deserialize_with = "deserialize_first_page_number")]
    pub first_page_number: Option<i32>,
    #[serde(default = "one_print_copy")]
    pub copies: u16,
    /// Requested spreadsheet printer resolution, horizontal then vertical.
    #[serde(default)]
    pub print_dpi: [Option<u32>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_source: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplex: Option<PrintDuplex>,
    #[serde(default)]
    pub print_notes: PrintNotes,
    pub landscape: bool,
    pub paper: String,
    #[serde(default)]
    pub automatic_paper: bool,
    pub margin: f32,
    #[serde(default)]
    pub margins: Option<PageMargins>,
    #[serde(default)]
    pub custom_paper: Option<[f32; 2]>,
    pub scale: f32,
    /// Compatibility name for enabling fit-to-page mode (both axes use fit_pages).
    pub fit_width: bool,
    #[serde(default)]
    pub fit_pages: Option<[u32; 2]>,
    pub grid: bool,
    #[serde(default)]
    pub headings: bool,
    #[serde(default)]
    pub black_and_white: bool,
    #[serde(default)]
    pub draft: bool,
    pub range: String,
    #[serde(default)]
    pub unsupported_legacy_print_range: Option<String>,
    pub header: String,
    pub footer: String,
    #[serde(default)]
    pub header_footer_variants: Option<HeaderFooterVariants>,
    #[serde(default = "default_true")]
    pub header_scale_with_doc: bool,
    #[serde(default = "default_true")]
    pub header_align_with_margins: bool,
    #[serde(default)]
    pub repeat_rows: String,
    #[serde(default)]
    pub repeat_columns: String,
    #[serde(default)]
    pub print_title_formula: Option<String>,
    #[serde(default)]
    pub unsupported_print_titles: Vec<String>,
    #[serde(default)]
    pub row_breaks: Vec<u32>,
    #[serde(default)]
    pub column_breaks: Vec<u32>,
    #[serde(default)]
    pub partial_row_breaks: Vec<PartialPageBreak>,
    #[serde(default)]
    pub partial_column_breaks: Vec<PartialPageBreak>,
    #[serde(default)]
    pub over_then_down: bool,
    #[serde(default)]
    pub center_horizontal: bool,
    #[serde(default)]
    pub center_vertical: bool,
}

/// A break after `position`, spanning the inclusive, one-based perpendicular interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialPageBreak {
    pub position: u32,
    pub first: u32,
    pub last: u32,
}

fn deserialize_first_page_number<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i32>, D::Error> {
    Option::<i64>::deserialize(deserializer)?
        .map(|value| {
            // Recovery files written before signed page numbering used u32.
            i32::try_from(value)
                .or_else(|_| u32::try_from(value).map(|n| n as i32))
                .map_err(serde::de::Error::custom)
        })
        .transpose()
}

const fn one_print_copy() -> u16 {
    1
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlidePrintColor {
    #[default]
    Color,
    Grayscale,
    BlackWhite,
}

impl std::fmt::Display for SlidePrintColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Color => "カラー",
            Self::Grayscale => "グレー印刷",
            Self::BlackWhite => "白黒印刷",
        })
    }
}

fn slide_print_color<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<SlidePrintColor, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Mode(SlidePrintColor),
        Grayscale(bool),
    }
    Ok(match Stored::deserialize(d)? {
        Stored::Mode(mode) => mode,
        Stored::Grayscale(true) => SlidePrintColor::Grayscale,
        Stored::Grayscale(false) => SlidePrintColor::Color,
    })
}

fn default_true() -> bool {
    true
}
impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            slide_handout: Default::default(),
            slide_handout_vertical: false,
            slide_print_frame: false,
            slide_print_hidden: false,
            slide_print_fit: true,
            slide_print_color: SlidePrintColor::Color,
            errors: PrintErrors::Displayed,
            first_page_number: None,
            copies: one_print_copy(),
            print_dpi: [None; 2],
            paper_source: None,
            duplex: None,
            print_notes: PrintNotes::None,
            landscape: false,
            paper: "A4".into(),
            automatic_paper: false,
            margin: 36.,
            margins: None,
            custom_paper: None,
            scale: 1.,
            fit_width: false,
            fit_pages: None,
            grid: false,
            headings: false,
            black_and_white: false,
            draft: false,
            range: String::new(),
            unsupported_legacy_print_range: None,
            header: String::new(),
            footer: String::new(),
            header_footer_variants: None,
            header_scale_with_doc: true,
            header_align_with_margins: true,
            repeat_rows: String::new(),
            repeat_columns: String::new(),
            print_title_formula: None,
            unsupported_print_titles: Vec::new(),
            row_breaks: vec![],
            column_breaks: vec![],
            partial_row_breaks: vec![],
            partial_column_breaks: vec![],
            over_then_down: false,
            center_horizontal: false,
            center_vertical: false,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintNotes {
    #[default]
    None,
    AsDisplayed,
    AtEnd,
}
impl std::fmt::Display for PrintNotes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "印刷しない",
            Self::AsDisplayed => "画面どおり",
            Self::AtEnd => "シートの末尾",
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintErrors {
    #[default]
    Displayed,
    Blank,
    Dash,
    NotAvailable,
}
impl PrintErrors {
    pub fn xml(self) -> &'static str {
        match self {
            Self::Displayed => "displayed",
            Self::Blank => "blank",
            Self::Dash => "dash",
            Self::NotAvailable => "NA",
        }
    }
    pub fn replacement(self) -> Option<&'static str> {
        match self {
            Self::Displayed => None,
            Self::Blank => Some(""),
            Self::Dash => Some("--"),
            Self::NotAvailable => Some("#N/A"),
        }
    }
}
impl std::fmt::Display for PrintErrors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Displayed => "そのまま",
            Self::Blank => "空欄",
            Self::Dash => "--",
            Self::NotAvailable => "#N/A",
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageMargins {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub header: f32,
    pub footer: f32,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeaderFooterVariants {
    pub different_first: bool,
    pub different_odd_even: bool,
    pub first_header: String,
    pub first_footer: String,
    pub even_header: String,
    pub even_footer: String,
    #[serde(default)]
    pub inherit_even_header: bool,
    #[serde(default)]
    pub inherit_even_footer: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChartPrintHeaderVariant {
    #[default]
    Ordinary,
    First,
    Even,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartPlotLayoutEdit {
    Automatic,
    Manual { inner: bool, coordinates: [u32; 4] },
}

#[derive(Debug, Clone)]
pub enum ChartPrintOption {
    Size(XlsChartPrintSize),
    CenterHorizontal(bool),
    CenterVertical(bool),
    Paper(String),
    Landscape(bool),
    Monochrome(bool),
    Draft(bool),
    PaperSource(Option<i16>),
    Duplex(Option<PrintDuplex>),
    InheritSheetFeed,
    InheritSheetPaperSource,
    InheritSheetDuplex,
    HeaderAlignWithMargins(bool),
    HeaderDifferentFirst(bool),
    HeaderDifferentOddEven(bool),
    InheritSheetHeader,
    InheritSheetPageSetup,
    Details {
        custom_paper: Option<[f32; 2]>,
        margins: PageMargins,
        dpi: [Option<u32>; 2],
        copies: u16,
        first_page: Option<i32>,
    },
}

impl std::fmt::Display for ChartPrintHeaderVariant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ordinary => "通常",
            Self::First => "先頭",
            Self::Even => "偶数",
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct HeaderImageEdit {
    pub data: std::sync::Arc<Vec<u8>>,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub crop: [i32; 4],
    #[serde(default)]
    pub flip: [bool; 2],
}
impl HeaderFooterVariants {
    pub(crate) fn even_text<'a>(&'a self, print: &'a PrintSettings) -> (&'a str, &'a str) {
        (
            if self.inherit_even_header {
                &print.header
            } else {
                &self.even_header
            },
            if self.inherit_even_footer {
                &print.footer
            } else {
                &self.even_footer
            },
        )
    }
}
pub fn repeat_range(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(':')?;
    let a = a.strip_prefix('$').unwrap_or(a);
    let b = b.strip_prefix('$').unwrap_or(b);
    let a = a.parse::<u32>().ok()?;
    let b = b.parse::<u32>().ok()?;
    if a == 0 || b < a || b > 1_048_576 {
        return None;
    }
    Some((a, b))
}
pub fn repeat_columns(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(':')?;
    let a = a.strip_prefix('$').unwrap_or(a);
    let b = b.strip_prefix('$').unwrap_or(b);
    if !a.bytes().all(|c| c.is_ascii_alphabetic()) || !b.bytes().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let a = parse_address(&format!("{a}1"))?.1;
    let b = parse_address(&format!("{b}1"))?.1;
    (b >= a).then_some((a, b))
}

pub(crate) fn print_title_ranges(value: &str, columns: bool) -> Option<Vec<(u32, u32)>> {
    if value.trim().is_empty() {
        return Some(Vec::new());
    }
    let parse = if columns {
        repeat_columns
    } else {
        repeat_range
    };
    let ranges = value
        .split(',')
        .take(129)
        .map(|part| parse(part.trim()))
        .collect::<Option<Vec<_>>>()?;
    (ranges.len() <= 128).then(|| merge_title_ranges(ranges))
}

pub(crate) fn merge_title_ranges(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (first, last) in ranges {
        if let Some(previous) = merged.last_mut()
            && first <= previous.1 + 1
        {
            previous.1 = previous.1.max(last);
        } else {
            merged.push((first, last));
        }
    }
    merged
}

pub(crate) fn print_title_text(
    ranges: impl IntoIterator<Item = (u32, u32)>,
    columns: bool,
) -> String {
    ranges
        .into_iter()
        .map(|(first, last)| {
            if columns {
                format!(
                    "{}:{}",
                    column_heading(first, false),
                    column_heading(last, false)
                )
            } else {
                format!("{first}:{last}")
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum XlsChartPrintSize {
    FillPage,
    #[default]
    Proportional,
    Actual,
}

impl PrintSettings {
    pub(crate) const XLSX_MANUAL_BREAK_LIMIT: usize = 1026;

    pub(crate) fn has_manual_breaks(&self) -> bool {
        !self.row_breaks.is_empty()
            || !self.column_breaks.is_empty()
            || !self.partial_row_breaks.is_empty()
            || !self.partial_column_breaks.is_empty()
    }

    pub(crate) fn scale_percent(&self) -> crate::Result<u16> {
        let percent = (self.scale * 100.).round();
        if self.scale == 0. {
            return Ok(0);
        }
        if !(10. ..=400.).contains(&percent) {
            return Err("印刷倍率は10〜400%、または自動（0）です".into());
        }
        Ok(percent as u16)
    }

    pub(crate) fn set_body_margins(&mut self, points: f32) {
        self.margin = points;
        if let Some(margins) = &mut self.margins {
            margins.left = points;
            margins.right = points;
            margins.top = points;
            margins.bottom = points;
        }
    }
    pub fn page_margins(&self) -> PageMargins {
        self.margins.unwrap_or(PageMargins {
            left: self.margin,
            right: self.margin,
            top: self.margin,
            bottom: self.margin,
            header: 14.4,
            footer: 14.4,
        })
    }
    pub(crate) fn print_paper_code(&self) -> Option<u32> {
        if self.custom_paper.is_some() {
            Some(0)
        } else {
            crate::paper::code(&self.paper)
        }
    }
    pub fn size(&self) -> (f32, f32) {
        let [w, h] = self
            .custom_paper
            .or_else(|| crate::paper::dimensions(&self.paper))
            .unwrap_or([f32::NAN; 2]);
        if self.landscape { (h, w) } else { (w, h) }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chart {
    #[serde(skip)]
    pub(crate) named_references: BTreeMap<String, crate::chart_names::Value>,
    #[serde(skip)]
    pub(crate) resolved_source_xml: Option<std::sync::Arc<Vec<u8>>>,
    #[serde(skip)]
    pub(crate) resolved_source_origin: Option<std::sync::Arc<Vec<u8>>>,
    #[serde(skip)]
    pub prefer_cached_points: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) shared_axis_series: Vec<SharedAxisChartSeries>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub blank_mode: ChartBlankMode,
    #[serde(default)]
    pub na_as_blank: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_low_lines: Option<ChartGridline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_lines: Option<ChartGridline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up_down_bars: Option<ChartUpDownBars>,
    #[serde(default)]
    pub legend_text: Option<Style>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_fill: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_gradient: Option<ChartFillGradient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_shadow: Option<ShapeShadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_line: Option<ChartGridline>,
    #[serde(default)]
    pub plot_paint: ChartPlotPaint,
    #[serde(default)]
    pub chart_paint: ChartPlotPaint,
    #[serde(default)]
    pub legend_position: LegendPosition,
    #[serde(default)]
    pub legend_overlay: bool,
    #[serde(default)]
    pub bar_layout: BarLayout,
    #[serde(default)]
    pub bar_vary_colors: bool,
    #[serde(default = "default_bar_palette")]
    pub bar_palette: [[u8; 3]; 6],
    #[serde(default)]
    pub grouping: BarGrouping,
    #[serde(default)]
    pub radar_style: RadarStyle,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source_xml: Option<std::sync::Arc<Vec<u8>>>,
    #[serde(default)]
    pub edits: ChartEdits,
    #[serde(default)]
    pub axes: ChartAxes,
    #[serde(default)]
    pub scale: ChartScale,
    #[serde(default)]
    pub axis_display: ChartAxisDisplay,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter_x_display: Option<ChartAxisDisplay>,
    #[serde(default)]
    pub major_unit: Option<f64>,
    #[serde(default)]
    pub category_crossing: ChartCrossing,
    #[serde(default)]
    pub category_labels: CategoryLabels,
    #[serde(default)]
    pub series: Vec<ChartSeries>,
    #[serde(default = "default_series_legend")]
    pub series_legend: bool,
    #[serde(default)]
    pub pie: PieOptions,
    #[serde(default = "last_drawing")]
    pub z_order: u32,
    #[serde(default)]
    pub skip_print: bool,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_style: Option<PieLabelTextStyle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub title_runs: Vec<PieLabelRun>,
    #[serde(default)]
    pub title_position: [Option<ChartTitleCoordinate>; 2],
    #[serde(default)]
    pub title_overlay: bool,
    pub range: String,
    pub kind: String,
    #[serde(default)]
    pub source_part: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) xls_header_pictures: Vec<Vec<u8>>,
    #[serde(default)]
    pub anchor: Option<DrawingAnchor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SharedAxisChartSeries {
    pub kind: String,
    #[serde(default)]
    pub plot_group: usize,
    #[serde(default)]
    pub grouping: BarGrouping,
    pub series: ChartSeries,
    pub source: Option<GroupedChartSeriesSource>,
    #[serde(default)]
    pub source_id: Option<u32>,
    #[serde(default)]
    pub legend_hidden: bool,
    #[serde(default)]
    pub bar_layout: Option<BarLayout>,
    #[serde(default)]
    pub bar_vary_colors: bool,
    #[serde(default)]
    pub secondary_axis: Option<SecondaryChartAxis>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SecondaryChartAxis {
    #[serde(default)]
    pub source_id: Option<u32>,
    #[serde(default)]
    pub category_source_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_title: Option<CategoryLabels>,
    #[serde(default = "default_secondary_axis_right")]
    pub right: bool,
    pub scale: ChartScale,
    pub display: ChartAxisDisplay,
    pub major_unit: Option<f64>,
    pub reversed: bool,
    #[serde(default)]
    pub category_crossing: Option<String>,
    #[serde(default)]
    pub value_crossing: ChartCrossing,
}

fn default_secondary_axis_right() -> bool {
    true
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChartBlankMode {
    #[default]
    Gap,
    Zero,
    Span,
}
impl std::fmt::Display for ChartBlankMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Gap => "線を切る",
            Self::Zero => "ゼロとして描く",
            Self::Span => "前後をつなぐ",
        })
    }
}
#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub struct ChartSeries {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_labels: Option<PieLabels>,
    #[serde(
        default,
        alias = "linear_trendlines",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub trendlines: Vec<ChartTrendline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_bars: Option<ChartErrorBars>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_error_bars: Option<ChartErrorBars>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smooth: Option<bool>,
    #[serde(default)]
    pub line_style: ChartMarkerOutline,
    #[serde(
        default,
        alias = "area_outline",
        skip_serializing_if = "Option::is_none"
    )]
    pub fill_outline: Option<ChartGridline>,
    #[serde(
        default,
        alias = "area_gradient",
        skip_serializing_if = "Option::is_none"
    )]
    pub fill_gradient: Option<ChartFillGradient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<ChartMarker>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub point_markers: BTreeMap<u32, ChartPointMarker>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub point_fills: BTreeMap<u32, [u8; 4]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub point_gradients: BTreeMap<u32, ChartFillGradient>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub point_outlines: BTreeMap<u32, ChartGridline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative_fill: Option<[u8; 4]>,
    #[serde(default)]
    pub name_cell: Option<String>,
    pub name: String,
    pub range: Option<String>,
    pub color: [u8; 4],
}

impl ChartSeries {
    pub(crate) fn scatter_error_bars(&self, axis: usize) -> Option<&ChartErrorBars> {
        [&self.x_error_bars, &self.error_bars][axis].as_ref()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartTrendline {
    #[serde(default)]
    pub show_equation: bool,
    #[serde(default)]
    pub show_r_squared: bool,
    #[serde(default)]
    pub label_layout: [Option<ChartTitleCoordinate>; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_number_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        alias = "exponential",
        deserialize_with = "deserialize_chart_regression"
    )]
    pub regression: ChartRegression,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<u8>,
    pub intercept: Option<String>,
    pub backward: Option<String>,
    pub forward: Option<String>,
    pub line: Option<ChartGridline>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChartRegression {
    #[default]
    Linear,
    Exponential,
    Logarithmic,
    Power,
    Polynomial(u8),
}

fn deserialize_chart_regression<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<ChartRegression, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Kind(ChartRegression),
        Exponential(bool),
    }
    Ok(match Stored::deserialize(deserializer)? {
        Stored::Kind(kind) => kind,
        Stored::Exponential(true) => ChartRegression::Exponential,
        Stored::Exponential(false) => ChartRegression::Linear,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartErrorBars {
    pub amount: String,
    pub percentage: bool,
    pub plus: bool,
    pub minus: bool,
    pub end_caps: bool,
    pub line: Option<ChartGridline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) custom: Option<[ChartErrorValues; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) statistic: Option<ChartErrorStatistic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum ChartErrorStatistic {
    Deviation,
    Error,
}

impl ChartErrorStatistic {
    pub(crate) fn amounts(values: impl Iterator<Item = f64> + Clone) -> Option<[f64; 2]> {
        let scale = values
            .clone()
            .filter(|value| value.is_finite())
            .map(f64::abs)
            .fold(0., f64::max);
        if scale == 0. {
            return None;
        }
        let mut count = 0.;
        let mut mean = 0.;
        let mut squared_deviations = 0.;
        let mut squared_values = 0.;
        for value in values
            .filter(|value| value.is_finite())
            .map(|value| value / scale)
        {
            count += 1.;
            let difference = value - mean;
            mean += difference / count;
            squared_deviations += difference * (value - mean);
            squared_values += value * value;
        }
        (count > 1.).then(|| {
            [
                (squared_deviations.max(0.) / (count - 1.)).sqrt() * scale,
                (squared_values / ((count - 1.) * count)).sqrt() * scale,
            ]
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct ChartErrorValues {
    pub reference: Option<GroupedChartRange>,
    pub cached: BTreeMap<u32, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal_count: Option<u32>,
}

impl ChartErrorValues {
    fn at(&self, index: u32, sheets: &[Sheet]) -> Option<f64> {
        let amount = if let Some(reference) = &self.reference
            && let Some(sheet) = reference.source(sheets)
        {
            let (row, col, last_row, last_col) = reference.area;
            let (row, col) = if row == last_row {
                (row, col.checked_add(index)?)
            } else {
                (row.checked_add(index)?, col)
            };
            if row > last_row || col > last_col {
                return None;
            }
            sheet.cell(row, col)?.number()?
        } else {
            self.cached.get(&index)?.parse().ok()?
        };
        amount.is_finite().then_some(amount.abs())
    }
}

impl ChartErrorBars {
    pub(crate) fn endpoints(
        &self,
        value: f64,
        index: u32,
        sheets: &[Sheet],
        statistics: Option<[f64; 2]>,
    ) -> Option<[f64; 2]> {
        let [minus, plus] = if let Some(custom) = &self.custom {
            custom
                .each_ref()
                .map(|values| values.at(index, sheets).unwrap_or(0.))
        } else if let Some(statistic) = self.statistic {
            let [deviation, error] = statistics?;
            let delta = match statistic {
                ChartErrorStatistic::Deviation => deviation * self.amount.parse::<f64>().ok()?,
                ChartErrorStatistic::Error => error,
            };
            [delta; 2]
        } else {
            let amount = self.amount.parse::<f64>().ok()?;
            let delta = if self.percentage {
                (amount / 100.) * value.abs()
            } else {
                amount
            };
            [delta; 2]
        };
        let low = if self.minus { value - minus } else { value };
        let high = if self.plus { value + plus } else { value };
        (low.is_finite() && high.is_finite() && low < high).then_some([low, high])
    }
}
pub use crate::formats::pptx::SlideGradient as ChartFillGradient;
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartMarker {
    pub symbol: String,
    pub size: u8,
    pub fill: Option<[u8; 4]>,
    pub stroke: Option<[u8; 4]>,
    #[serde(default)]
    pub outline: ChartMarkerOutline,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartPointMarker {
    pub symbol: Option<String>,
    pub size: Option<u8>,
    pub fill: Option<[u8; 4]>,
    pub stroke: Option<[u8; 4]>,
    #[serde(default)]
    pub outline: ChartMarkerOutline,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartMarkerOutline {
    pub width_emu: Option<u32>,
    pub preset_dash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_dash: Option<Vec<[u32; 2]>>,
}
impl ChartMarkerOutline {
    pub(crate) fn dash_units(percent: &str) -> Option<u32> {
        let units = (percent.parse::<f64>().ok()? * 1000.).round();
        (1. ..=f64::from(i32::MAX))
            .contains(&units)
            .then_some(units as u32)
    }
}

impl ChartPointMarker {
    pub(crate) fn resolve(&self, series: Option<&ChartMarker>) -> ChartMarker {
        let dash = if self.outline.preset_dash.is_some() || self.outline.custom_dash.is_some() {
            Some(&self.outline)
        } else {
            series.map(|marker| &marker.outline)
        };
        ChartMarker {
            symbol: self
                .symbol
                .clone()
                .or_else(|| series.map(|m| m.symbol.clone()))
                .unwrap_or_else(|| "auto".into()),
            size: self.size.or_else(|| series.map(|m| m.size)).unwrap_or(5),
            fill: self.fill.or_else(|| series.and_then(|m| m.fill)),
            stroke: self.stroke.or_else(|| series.and_then(|m| m.stroke)),
            outline: ChartMarkerOutline {
                width_emu: self
                    .outline
                    .width_emu
                    .or_else(|| series.and_then(|m| m.outline.width_emu)),
                preset_dash: dash.and_then(|outline| outline.preset_dash.clone()),
                custom_dash: dash.and_then(|outline| outline.custom_dash.clone()),
            },
        }
    }
}
fn default_series_legend() -> bool {
    true
}
pub fn new_chart_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "wxele-{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChartEdits {
    #[serde(default)]
    pub radar_style: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub legend_points_hidden: BTreeMap<u32, bool>,
    #[serde(default)]
    pub pie_geometry: bool,
    #[serde(default)]
    pub high_low_lines: bool,
    #[serde(default)]
    pub drop_lines: bool,
    #[serde(default)]
    pub drop_line_color: bool,
    #[serde(default)]
    pub drop_line_width: bool,
    #[serde(default)]
    pub drop_line_dash: bool,
    #[serde(default)]
    pub up_down_bars: bool,
    #[serde(default)]
    pub up_down_gap: bool,
    #[serde(default)]
    pub up_down_fill: [bool; 2],
    #[serde(default)]
    pub up_down_width: [bool; 2],
    #[serde(default)]
    pub up_down_line_color: [bool; 2],
    #[serde(default)]
    pub up_down_dash: [bool; 2],
    #[serde(default)]
    pub high_low_color: bool,
    #[serde(default)]
    pub high_low_width: bool,
    #[serde(default)]
    pub high_low_dash: bool,
    #[serde(default)]
    pub visible_only: bool,
    #[serde(default)]
    pub blank_mode: bool,
    #[serde(default)]
    pub na_as_blank: bool,
    #[serde(default)]
    pub legend_text: LegendTextEdits,
    #[serde(default)]
    pub legend_position: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_layout: Option<[Option<u32>; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_relative_offsets: Option<[Option<i32>; 2]>,
    #[serde(default)]
    pub plot_layout: Option<ChartPlotLayoutEdit>,
    #[serde(default)]
    pub legend_paint: [bool; 3],
    #[serde(default)]
    pub legend_line_dash: bool,
    #[serde(default)]
    pub plot_paint: [bool; 4],
    #[serde(default)]
    pub chart_paint: [bool; 4],
    #[serde(default)]
    pub chart_shadow: bool,
    #[serde(default)]
    pub plot_shadow: bool,
    #[serde(default)]
    pub legend_shadow: bool,
    #[serde(default)]
    pub legend_overlay: bool,
    #[serde(default)]
    pub legend: bool,
    #[serde(default)]
    pub pie_label_fields: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pie_ring_label_fields: BTreeMap<usize, u32>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pie_custom_labels: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pie_ring_custom_labels: BTreeMap<usize, BTreeSet<u32>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pie_label_positions: BTreeSet<(usize, u32)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pie_label_visibility: BTreeSet<(usize, u32)>,
    #[serde(default)]
    pub pie_explosion: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pie_point_explosions: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pie_ring_explosions: BTreeMap<usize, PieExplosionEdits>,
    #[serde(default)]
    pub pie_leader_fields: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pie_ring_leader_fields: BTreeMap<usize, u8>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pie_ring_ranges: BTreeSet<usize>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pie_ring_names: BTreeSet<usize>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pie_added_rings: BTreeSet<usize>,
    #[serde(default)]
    pub bar_layout: bool,
    #[serde(default)]
    pub bar_vary_colors: bool,
    #[serde(default)]
    pub grouping: bool,
    #[serde(default)]
    pub series_order: Option<Vec<Option<usize>>>,
    #[serde(default)]
    pub series: BTreeMap<usize, ChartSeriesEdits>,
    #[serde(default)]
    pub category_labels: bool,
    #[serde(default)]
    pub value_axis_crossing: bool,
    #[serde(default)]
    pub date_bounds: bool,
    #[serde(default)]
    pub date_intervals: [bool; 2],
    #[serde(default)]
    pub date_base_unit: bool,
    #[serde(default)]
    pub date_number_format: bool,
    #[serde(default)]
    pub axis_titles: [bool; 2],
    #[serde(default)]
    pub axis_label_rotation: [bool; 2],
    #[serde(default)]
    pub axis_label_size: [bool; 2],
    #[serde(default)]
    pub axis_label_text: [LegendTextEdits; 2],
    #[serde(default)]
    pub axis_title_positions: [bool; 2],
    #[serde(default)]
    pub axis_title_overlays: [bool; 2],
    #[serde(default)]
    pub scatter_x_line: [bool; 3],
    #[serde(default)]
    pub scatter_y_line: [bool; 3],
    #[serde(default)]
    pub crossing: bool,
    #[serde(default)]
    pub major_unit: bool,
    #[serde(default)]
    pub axis_display: bool,
    #[serde(default)]
    pub axis_number_format: bool,
    #[serde(default)]
    pub axis_display_units: [bool; 2],
    #[serde(default)]
    pub axis_display_unit_text: [bool; 2],
    #[serde(default)]
    pub scale: bool,
    #[serde(default)]
    pub axes: bool,
    #[serde(default)]
    pub restore_source: bool,
    pub title: bool,
    #[serde(default)]
    pub title_position: bool,
    #[serde(default)]
    pub title_overlay: bool,
    pub range: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PieExplosionEdits {
    pub series: bool,
    pub points: BTreeSet<u32>,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LegendTextEdits {
    pub font: bool,
    pub size: bool,
    pub bold: bool,
    pub italic: bool,
    pub color: bool,
}
impl LegendTextEdits {
    pub fn any(self) -> bool {
        self.font || self.size || self.bold || self.italic || self.color
    }
    pub fn all() -> Self {
        Self {
            font: true,
            size: true,
            bold: true,
            italic: true,
            color: true,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LegendPosition {
    #[default]
    Auto,
    Bottom,
    Top,
    Left,
    Right,
    TopRight,
}
impl LegendPosition {
    pub fn xml(self) -> &'static str {
        match self {
            Self::Auto | Self::Bottom => "b",
            Self::Top => "t",
            Self::Left => "l",
            Self::Right => "r",
            Self::TopRight => "tr",
        }
    }
}
impl std::fmt::Display for LegendPosition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Auto => "自動",
            Self::Bottom => "下",
            Self::Top => "上",
            Self::Left => "左",
            Self::Right => "右",
            Self::TopRight => "右上",
        })
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct BarLayout {
    pub gap_width: u16,
    pub overlap: Option<i16>,
}
impl Default for BarLayout {
    fn default() -> Self {
        Self {
            gap_width: 150,
            overlap: None,
        }
    }
}
impl BarLayout {
    pub fn validate(&self) -> crate::Result<()> {
        if self.gap_width > 500 || self.overlap.is_some_and(|v| !(-100..=100).contains(&v)) {
            return Err("棒の間隔は0〜500%、重なりは-100〜100%で指定してください".into());
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BarGrouping {
    #[default]
    Clustered,
    Stacked,
    PercentStacked,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RadarStyle {
    #[default]
    Standard,
    Marker,
    Filled,
}
impl RadarStyle {
    pub(crate) fn xml(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Marker => "marker",
            Self::Filled => "filled",
        }
    }
}

impl std::fmt::Display for RadarStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Standard => "通常",
            Self::Marker => "マーカー付き",
            Self::Filled => "塗りつぶし",
        })
    }
}
impl BarGrouping {
    pub fn xml(self) -> &'static str {
        match self {
            Self::Clustered => "clustered",
            Self::Stacked => "stacked",
            Self::PercentStacked => "percentStacked",
        }
    }
}
impl std::fmt::Display for BarGrouping {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Clustered => "集合",
            Self::Stacked => "積み上げ",
            Self::PercentStacked => "100%積み上げ",
        })
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChartSeriesEdits {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trendlines: Vec<ChartTrendlineEdit>,
    #[serde(default)]
    pub error_bars: bool,
    #[serde(default)]
    pub x_error_bars: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_template: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_ranges: Option<[String; 2]>,
    pub name: bool,
    pub range: bool,
    pub color: bool,
    #[serde(default)]
    pub marker: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scatter_point_markers: BTreeMap<u32, [bool; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scatter_point_paint: BTreeMap<u32, [bool; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scatter_point_outline: BTreeMap<u32, [bool; 2]>,
    #[serde(default)]
    pub marker_fill: bool,
    #[serde(default)]
    pub marker_stroke: bool,
    #[serde(default)]
    pub marker_width: bool,
    #[serde(default)]
    pub marker_dash: bool,
    #[serde(default)]
    pub line_width: bool,
    #[serde(default)]
    pub line_dash: bool,
    #[serde(default, alias = "area_outline_color")]
    pub fill_outline_color: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub point_fills: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub point_outline_edits: BTreeMap<u32, [bool; 3]>,
    #[serde(default)]
    pub negative_fill: bool,
    #[serde(default)]
    pub smooth: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ChartTrendlineEdit {
    Add(ChartTrendline),
    Replace {
        index: usize,
        value: ChartTrendline,
        line_changed: [bool; 3],
        #[serde(default)]
        label_layout_changed: bool,
        #[serde(default)]
        label_number_format_changed: bool,
    },
    Remove(usize),
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateAxisBaseUnit {
    #[default]
    Automatic,
    Days,
    Months,
    Years,
}

impl DateAxisBaseUnit {
    pub(crate) fn xml(self) -> Option<&'static str> {
        match self {
            Self::Automatic => None,
            Self::Days => Some("days"),
            Self::Months => Some("months"),
            Self::Years => Some("years"),
        }
    }
}

impl std::fmt::Display for DateAxisBaseUnit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Automatic => "自動",
            Self::Days => "日",
            Self::Months => "月",
            Self::Years => "年",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct CategoryLabels {
    pub visible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_style: Option<PieLabelTextStyle>,
    pub label_rotation: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_offset: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<ChartCategoryAlignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_all_levels: Option<bool>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_style: Option<PieLabelTextStyle>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub title_runs: Vec<PieLabelRun>,
    pub title_position: [Option<ChartTitleCoordinate>; 2],
    pub title_overlay: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_reference: Option<String>,
    pub axis_hidden: bool,
    pub position: AxisLabelPosition,
    pub interval: Option<std::num::NonZeroU32>,
    pub date_axis: bool,
    pub date_bounds: [Option<String>; 2],
    pub date_intervals: [Option<(String, String)>; 2],
    pub date_base_unit: DateAxisBaseUnit,
    pub date_number_format: Option<String>,
    pub date_format_linked: bool,
    pub major_tick: Option<AxisTickMark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor_tick: Option<AxisTickMark>,
    pub gridlines: [bool; 2],
    pub gridline_styles: [Option<ChartGridline>; 2],
    pub tick_interval: Option<std::num::NonZeroU32>,
    pub ticks_between: Option<bool>,
    #[serde(
        alias = "value_axis_crosses_at",
        skip_serializing_if = "Option::is_none"
    )]
    pub value_axis_crossing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis_line: Option<ChartGridline>,
}
impl CategoryLabels {
    pub(crate) fn value_axis_crossing_label(&self) -> &str {
        match self.value_axis_crossing.as_deref() {
            Some("min") => "最小",
            Some("max") => "最大",
            Some(value) => value,
            None => "",
        }
    }

    pub(crate) fn labels_visible(&self) -> bool {
        self.visible && !self.axis_hidden
    }
}
impl Default for CategoryLabels {
    fn default() -> Self {
        Self {
            visible: true,
            label_style: None,
            label_rotation: 0,
            label_offset: None,
            alignment: None,
            show_all_levels: None,
            title: String::new(),
            title_style: None,
            title_runs: Vec::new(),
            title_position: [None; 2],
            title_overlay: false,
            title_reference: None,
            axis_hidden: false,
            position: AxisLabelPosition::NextTo,
            interval: None,
            date_axis: false,
            date_bounds: [None, None],
            date_intervals: [None, None],
            date_base_unit: DateAxisBaseUnit::Automatic,
            date_number_format: None,
            date_format_linked: false,
            major_tick: None,
            minor_tick: None,
            gridlines: [false; 2],
            gridline_styles: [None, None],
            tick_interval: None,
            ticks_between: None,
            value_axis_crossing: None,
            axis_line: None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChartCategoryAlignment {
    Left,
    Center,
    Right,
}

impl ChartCategoryAlignment {
    pub(crate) fn from_xml(value: &str) -> Option<Self> {
        match value {
            "l" => Some(Self::Left),
            "ctr" => Some(Self::Center),
            "r" => Some(Self::Right),
            _ => None,
        }
    }

    pub(crate) fn xml(self) -> &'static str {
        match self {
            Self::Left => "l",
            Self::Center => "ctr",
            Self::Right => "r",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum ChartCrossing {
    #[default]
    AutoZero,
    Minimum,
    Maximum,
    Value(f64),
}
impl ChartCrossing {
    pub fn validate(self, logarithmic: bool) -> crate::Result<()> {
        if let Self::Value(value) = self
            && (!value.is_finite() || logarithmic && value <= 0.)
        {
            return Err("交差位置は有限数で指定してください。対数軸では正数が必要です".into());
        }
        Ok(())
    }
    pub fn key(self) -> (u8, u64) {
        match self {
            Self::AutoZero => (0, 0),
            Self::Minimum => (1, 0),
            Self::Maximum => (2, 0),
            Self::Value(v) => (3, if v == 0. { 0 } else { v.to_bits() }),
        }
    }
}
impl std::fmt::Display for ChartCrossing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AutoZero => f.write_str("自動"),
            Self::Minimum => f.write_str("最小"),
            Self::Maximum => f.write_str("最大"),
            Self::Value(v) => write!(f, "{v}"),
        }
    }
}
pub fn validate_chart_major_unit(unit: Option<f64>) -> crate::Result<()> {
    if unit.is_some_and(|n| !n.is_finite() || n <= 0.) {
        return Err("主単位は正の有限数か空欄で指定してください".into());
    }
    Ok(())
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartAxes {
    #[serde(default)]
    pub category_reversed: bool,
    #[serde(default)]
    pub value_reversed: bool,
}
// A BIFF8 upright stack has no angle and lies outside DrawingML's angle range.
pub(crate) const STACKED_AXIS_LABEL_ROTATION: i32 = 255 * 60_000;
pub(crate) const EAST_ASIAN_AXIS_LABEL_ROTATION: i32 = 256 * 60_000;

// Keep the existing serialized i32 values for plain angles and vertical modes.
// The separate range stores a vertical mode together with a DrawingML angle.
const ANGLED_EAST_ASIAN_AXIS_LABEL_BASE: i32 = 40_000_000;
pub(crate) const MAX_AXIS_BODY_ROTATION: i32 = 90 * 60_000;

pub(crate) fn encode_east_asian_axis_rotation(angle: i32) -> i32 {
    if angle == 0 {
        EAST_ASIAN_AXIS_LABEL_ROTATION
    } else {
        ANGLED_EAST_ASIAN_AXIS_LABEL_BASE + angle
    }
}

pub(crate) fn east_asian_axis_rotation_angle(rotation: i32) -> Option<i32> {
    if rotation == EAST_ASIAN_AXIS_LABEL_ROTATION {
        return Some(0);
    }
    let angle = rotation.checked_sub(ANGLED_EAST_ASIAN_AXIS_LABEL_BASE)?;
    (-MAX_AXIS_BODY_ROTATION..=MAX_AXIS_BODY_ROTATION)
        .contains(&angle)
        .then_some(angle)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartAxisDisplay {
    pub position: AxisLabelPosition,
    pub labels: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_style: Option<PieLabelTextStyle>,
    pub label_rotation: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_style: Option<PieLabelTextStyle>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub title_runs: Vec<PieLabelRun>,
    pub title_position: [Option<ChartTitleCoordinate>; 2],
    pub title_overlay: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_reference: Option<String>,
    pub axis_hidden: bool,
    pub gridlines: bool,
    pub minor_gridlines: bool,
    pub gridline_styles: [Option<ChartGridline>; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis_line: Option<ChartGridline>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_unit_label: Option<ChartDisplayUnitLabel>,
    pub display_unit_label_hidden: bool,
    pub tick_marks: [Option<AxisTickMark>; 2],
    pub number_format: String,
    pub source_linked: bool,
}
impl ChartAxisDisplay {
    pub(crate) const DISPLAY_UNITS: [(&str, &str, f64); 9] = [
        ("hundreds", "百", 1e2),
        ("thousands", "千", 1e3),
        ("tenThousands", "万", 1e4),
        ("hundredThousands", "十万", 1e5),
        ("millions", "百万", 1e6),
        ("tenMillions", "千万", 1e7),
        ("hundredMillions", "億", 1e8),
        ("billions", "十億", 1e9),
        ("trillions", "兆", 1e12),
    ];

    pub(crate) fn display_unit_name(&self) -> &str {
        let unit = self.display_unit.as_deref().unwrap_or_default();
        Self::DISPLAY_UNITS
            .iter()
            .find(|(token, _, _)| *token == unit)
            .map_or(unit, |(_, label, _)| label)
    }

    pub(crate) fn display_divisor(&self) -> f64 {
        match self.display_unit.as_deref() {
            Some(unit) => Self::DISPLAY_UNITS
                .iter()
                .find(|(token, _, _)| *token == unit)
                .map(|(_, _, value)| *value)
                .or_else(|| {
                    unit.parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite() && *value > 0.)
                })
                .unwrap_or(1.),
            None => 1.,
        }
    }

    pub(crate) fn labels_visible(&self) -> bool {
        self.labels && !self.axis_hidden
    }
}
impl Default for ChartAxisDisplay {
    fn default() -> Self {
        Self {
            position: AxisLabelPosition::NextTo,
            labels: true,
            label_style: None,
            label_rotation: 0,
            title: String::new(),
            title_style: None,
            title_runs: Vec::new(),
            title_position: [None; 2],
            title_overlay: false,
            title_reference: None,
            axis_hidden: false,
            gridlines: true,
            minor_gridlines: false,
            gridline_styles: [None, None],
            axis_line: None,
            minor_unit: None,
            display_unit: None,
            display_unit_label: None,
            display_unit_label_hidden: false,
            tick_marks: [None; 2],
            number_format: "General".into(),
            source_linked: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartDisplayUnitLabel {
    pub text: String,
    pub style: Option<PieLabelTextStyle>,
    pub runs: Vec<PieLabelRun>,
    pub position: [Option<ChartTitleCoordinate>; 2],
    pub reference: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartGridline {
    pub color: Option<[u8; 4]>,
    pub outline: ChartMarkerOutline,
}

#[derive(Debug, Clone, Default, PartialEq, Hash, Serialize, Deserialize)]
pub struct ChartPlotPaint {
    pub fill: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<ChartFillGradient>,
    pub line: Option<ChartGridline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<ShapeShadow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartUpDownBars {
    pub gap_width: u16,
    pub up: ChartUpDownBar,
    pub down: ChartUpDownBar,
}

impl Default for ChartUpDownBars {
    fn default() -> Self {
        Self {
            gap_width: 150,
            up: ChartUpDownBar::default(),
            down: ChartUpDownBar::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartUpDownBar {
    pub fill: Option<[u8; 4]>,
    pub line: Option<ChartGridline>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChartTitleCoordinate {
    pub edge: bool,
    pub millionths: i32,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AxisTickMark {
    #[default]
    None,
    Inside,
    Outside,
    Cross,
}

impl AxisTickMark {
    pub(crate) fn from_xml(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "in" => Some(Self::Inside),
            "out" => Some(Self::Outside),
            "cross" => Some(Self::Cross),
            _ => None,
        }
    }
    pub(crate) fn xml(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Inside => "in",
            Self::Outside => "out",
            Self::Cross => "cross",
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AxisLabelPosition {
    #[default]
    NextTo,
    Low,
    High,
}
impl AxisLabelPosition {
    pub fn high_side(self, category_reversed: bool) -> bool {
        match self {
            Self::NextTo => category_reversed,
            Self::Low => false,
            Self::High => true,
        }
    }
    pub fn xml(self) -> &'static str {
        match self {
            Self::NextTo => "nextTo",
            Self::Low => "low",
            Self::High => "high",
        }
    }
}
impl std::fmt::Display for AxisLabelPosition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NextTo => "軸の隣",
            Self::Low => "下側 / 左側",
            Self::High => "上側 / 右側",
        })
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChartScale {
    #[serde(default)]
    pub log_base: Option<f64>,
    #[serde(default)]
    pub minimum: Option<f64>,
    #[serde(default)]
    pub maximum: Option<f64>,
}
impl ChartScale {
    pub(crate) fn within_explicit_bounds(&self, value: f64) -> bool {
        self.minimum.is_none_or(|minimum| value >= minimum)
            && self.maximum.is_none_or(|maximum| value <= maximum)
    }

    pub fn validate(&self) -> crate::Result<()> {
        if self
            .log_base
            .is_some_and(|base| !base.is_finite() || !(2. ..=1000.).contains(&base))
        {
            return Err("対数の底は2〜1000の有限数にしてください".into());
        }
        if self.log_base.is_some() && self.minimum.iter().chain(&self.maximum).any(|v| *v <= 0.) {
            return Err("対数軸の最小値・最大値は正数にしてください".into());
        }
        if self
            .minimum
            .iter()
            .chain(&self.maximum)
            .any(|v| !v.is_finite())
            || matches!((self.minimum,self.maximum),(Some(a),Some(b)) if a>=b)
            || self.minimum == Some(f64::MAX)
            || self.maximum == Some(-f64::MAX)
        {
            return Err("軸の最小値・最大値は有限数で、最小値 < 最大値にしてください".into());
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PieOptions {
    #[serde(default = "pie_visible_only")]
    pub visible_only: bool,
    #[serde(default)]
    pub point_colors: BTreeMap<u32, [u8; 4]>,
    #[serde(default)]
    pub series_color: Option<[u8; 4]>,
    #[serde(default)]
    pub outlines: PieSliceOutlines,
    #[serde(default)]
    pub gradients: PieSliceGradients,
    #[serde(default)]
    pub explosion: u32,
    #[serde(default)]
    pub point_explosions: BTreeMap<u32, u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doughnut_rings: Vec<DoughnutRing>,
    #[serde(default)]
    pub labels: PieLabels,
    #[serde(default)]
    pub series_name: Option<String>,
    #[serde(default)]
    pub series_name_cell: Option<String>,
    pub first_angle: u16,
    pub hole_size: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Hash, Serialize, Deserialize)]
pub struct DoughnutRing {
    pub range: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_cell: Option<String>,
    #[serde(default)]
    pub labels: PieLabels,
    pub color: Option<[u8; 4]>,
    pub point_colors: BTreeMap<u32, [u8; 4]>,
    #[serde(default)]
    pub outlines: PieSliceOutlines,
    #[serde(default)]
    pub gradients: PieSliceGradients,
    pub explosion: u32,
    pub point_explosions: BTreeMap<u32, u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieSliceOutlines {
    pub series: Option<ChartGridline>,
    pub points: BTreeMap<u32, ChartGridline>,
}

#[derive(Debug, Clone, Default, PartialEq, Hash, Serialize, Deserialize)]
pub struct PieSliceGradients {
    pub series: Option<ChartFillGradient>,
    pub points: BTreeMap<u32, ChartFillGradient>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieLabels {
    pub default: PieLabel,
    pub points: BTreeMap<u32, PieLabel>,
    #[serde(default)]
    pub leader_style: PieLeaderStyle,
    #[serde(default)]
    pub(crate) cell_range: Option<GroupedChartRange>,
    #[serde(default)]
    pub(crate) cell_cache: BTreeMap<u32, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieLeaderStyle {
    pub color: Option<[u8; 4]>,
    pub outline: ChartMarkerOutline,
}

#[derive(Debug, Clone)]
pub enum PieLeaderChange {
    Color([u8; 4]),
    Width(u32),
    Dash(&'static str),
    CustomDash(Vec<[u32; 2]>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieLabel {
    pub hidden: bool,
    pub category: bool,
    #[serde(default)]
    pub show_cell_range: bool,
    pub value: bool,
    pub percent: bool,
    #[serde(default)]
    pub bubble_size: bool,
    #[serde(default)]
    pub legend_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<ChartGridline>,
    #[serde(default)]
    pub series_name: bool,
    #[serde(default)]
    pub custom_text: Option<String>,
    #[serde(default)]
    pub custom_text_reference: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_text_runs: Vec<PieLabelRun>,
    #[serde(default)]
    pub leader_lines: bool,
    pub position: PieLabelPosition,
    #[serde(default)]
    pub manual_position: [Option<ChartTitleCoordinate>; 2],
    #[serde(default)]
    pub manual_size: [Option<u32>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_position: Option<[i8; 2]>,
    #[serde(default)]
    pub bar_inside_base: bool,
    pub number_format: Option<String>,
    #[serde(default)]
    pub number_format_source_linked: bool,
    pub separator: Option<String>,
    #[serde(default)]
    pub text_style: Option<PieLabelTextStyle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieLabelRun {
    pub range: std::ops::Range<usize>,
    pub style: PieLabelRunStyle,
}

pub(crate) fn remap_chart_title_runs(runs: &mut Vec<PieLabelRun>, old: &str, new: &str) {
    if new.is_empty() || runs.is_empty() {
        runs.clear();
        return;
    }
    let old_lines = old
        .split('\n')
        .scan(0, |start, line| {
            let entry = (*start, line);
            *start += line.len() + 1;
            Some(entry)
        })
        .collect::<Vec<_>>();
    let new_lines = new.split('\n').collect::<Vec<_>>();
    let line_count = new_lines.len();
    if (old_lines.len() > 1 || line_count > 1) && !new.contains('\r') {
        let mut updated = Vec::new();
        let mut new_start = 0;
        for (index, new_line) in new_lines.into_iter().enumerate() {
            let (old_start, old_line) = old_lines[index.min(old_lines.len() - 1)];
            let old_end = old_start + old_line.len();
            let new_end = new_start + new_line.len();
            let mut line_runs = runs
                .iter()
                .filter_map(|run| {
                    let start = run.range.start.max(old_start);
                    let end = run.range.end.min(old_end);
                    (start < end).then(|| PieLabelRun {
                        range: start - old_start..end - old_start,
                        style: run.style.clone(),
                    })
                })
                .collect::<Vec<_>>();
            if line_runs.is_empty() && !new_line.is_empty() {
                line_runs.push(PieLabelRun {
                    range: 0..new_line.len(),
                    style: PieLabelRunStyle::default(),
                });
            }
            remap_title_line_runs(&mut line_runs, old_line, new_line);
            for mut run in line_runs {
                run.range = run.range.start + new_start..run.range.end + new_start;
                updated.push(run);
            }
            if index + 1 < line_count {
                updated.push(PieLabelRun {
                    range: new_end..new_end + 1,
                    style: PieLabelRunStyle::default(),
                });
            }
            new_start = new_end + 1;
        }
        *runs = updated;
    } else {
        remap_title_line_runs(runs, old, new);
    }
}

fn remap_title_line_runs(runs: &mut Vec<PieLabelRun>, old: &str, new: &str) {
    use unicode_segmentation::UnicodeSegmentation;
    if new.is_empty() || runs.is_empty() {
        runs.clear();
        return;
    }
    let boundaries = |text: &str| {
        text.grapheme_indices(true)
            .map(|(offset, _)| offset)
            .chain(std::iter::once(text.len()))
            .collect::<Vec<_>>()
    };
    let old_boundaries = boundaries(old);
    let new_boundaries = boundaries(new);
    let mut start = 0;
    for index in 0..runs.len() {
        let end = match old_boundaries.binary_search(&runs[index].range.end) {
            Ok(boundary) => new_boundaries.get(boundary).copied().unwrap_or(new.len()),
            Err(_) => {
                runs.truncate(1);
                runs[0].range = 0..new.len();
                return;
            }
        };
        runs[index].range = start..end;
        if end == new.len() {
            runs.truncate(index + 1);
            return;
        }
        start = end;
    }
    runs.last_mut().unwrap().range.end = new.len();
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieLabelRunStyle {
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub east_asian_font: Option<String>,
    pub size_hundredths: Option<u32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<[u8; 3]>,
}

impl PieLabelRunStyle {
    pub(crate) fn apply(&self, style: &mut Style) {
        if let Some(language) = &self.text_language {
            style.text_language = Some(language.clone());
        }
        if let Some(font) = &self.east_asian_font {
            style.east_asian_font = Some(font.clone());
        }
        if let Some(font) = &self.font {
            style.font.clone_from(font);
        }
        if let Some(size) = self.size_hundredths {
            style.size = size as f32 / 100.;
        }
        style.bold = self.bold.unwrap_or(style.bold);
        style.italic = self.italic.unwrap_or(style.italic);
        style.color = self.color.unwrap_or(style.color);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieLabelTextStyle {
    pub font: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub east_asian_font: Option<String>,
    pub size_hundredths: u32,
    pub bold: bool,
    pub italic: bool,
    pub color: [u8; 3],
}

impl Default for PieLabelTextStyle {
    fn default() -> Self {
        Self::from_style(Style {
            size: 9.,
            ..Style::default()
        })
    }
}

impl PieLabelTextStyle {
    pub(crate) fn from_style(style: Style) -> Self {
        Self {
            font: style.font,
            text_language: style.text_language,
            east_asian_font: style.east_asian_font,
            size_hundredths: (style.size * 100.).round() as u32,
            bold: style.bold,
            italic: style.italic,
            color: style.color,
        }
    }

    pub(crate) fn style(&self) -> Style {
        Style {
            font: self.font.clone(),
            text_language: self.text_language.clone(),
            east_asian_font: self.east_asian_font.clone(),
            size: self.size_hundredths as f32 / 100.,
            bold: self.bold,
            italic: self.italic,
            color: self.color,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PieLabelPosition {
    #[default]
    Auto,
    Center,
    Inside,
    Outside,
}

impl std::fmt::Display for PieLabelPosition {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Auto => "自動",
            Self::Center => "中央",
            Self::Inside => "内側",
            Self::Outside => "外側",
        })
    }
}

#[derive(Debug, Clone)]
pub enum PieLabelChange {
    LegendKey(bool),
    Fill([u8; 4]),
    OutlineColor([u8; 4]),
    OutlineWidth(u32),
    OutlineDash(&'static str),
    Category(bool),
    SeriesName(bool),
    Value(bool),
    Percent(bool),
    LeaderLines(bool),
    Position(PieLabelPosition),
    Separator(Option<&'static str>),
    NumberFormat(Option<&'static str>, bool),
    Bold(bool),
    Italic(bool),
    Font(String),
    Size(u32),
    Color([u8; 3]),
}

#[derive(Debug, Clone, Copy)]
pub enum SeriesLabelChange {
    Value(bool),
    Category(bool),
    SeriesName(bool),
    BubbleSize(bool),
}
pub const CHART_COLORS: [[u8; 3]; 6] = [
    [68, 114, 196],
    [237, 125, 49],
    [165, 165, 165],
    [255, 192, 0],
    [91, 155, 213],
    [112, 173, 71],
];
fn default_bar_palette() -> [[u8; 3]; 6] {
    CHART_COLORS
}
impl Default for PieOptions {
    fn default() -> Self {
        Self {
            first_angle: 0,
            visible_only: true,
            hole_size: 50,
            point_colors: BTreeMap::new(),
            series_color: None,
            outlines: PieSliceOutlines::default(),
            gradients: PieSliceGradients::default(),
            explosion: 0,
            point_explosions: BTreeMap::new(),
            doughnut_rings: Vec::new(),
            labels: PieLabels::default(),
            series_name: None,
            series_name_cell: None,
        }
    }
}
fn pie_visible_only() -> bool {
    true
}
fn last_drawing() -> u32 {
    u32::MAX
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Picture {
    #[serde(default)]
    pub hidden: bool,
    pub name: String,
    pub data: std::sync::Arc<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grayscale: Option<bool>,
    /// DrawingML black-and-white thresholds, in thousandths of a percent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bilevel_thresholds: Vec<u32>,
    /// DrawingML alpha multipliers, in thousandths of a percent, in source order.
    #[serde(default)]
    pub alpha_multipliers: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alpha_effects: Vec<PictureAlphaEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_pipeline: Option<PictureColorPipeline>,
    pub anchor: DrawingAnchor,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub crop: [f32; 4],
    #[serde(default)]
    pub flip_horizontal: bool,
    #[serde(default)]
    pub flip_vertical: bool,
    #[serde(default)]
    pub source_part: Option<String>,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default = "last_drawing")]
    pub z_order: u32,
    #[serde(default)]
    pub skip_print: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PictureAlphaEffect {
    Multiply(u32),
    Threshold(u32),
    Invert,
    Ceiling,
    Floor,
    Replace(u32),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PictureEffectStage {
    pub(crate) grayscale: bool,
    pub(crate) bilevel: Vec<u32>,
    pub(crate) alpha: Vec<PictureAlphaEffect>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PictureColorChange {
    pub(crate) from: [u8; 4],
    pub(crate) to: [u8; 4],
    pub(crate) use_alpha: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PictureColorEffect {
    Replace(PictureColorChange),
    Duotone { dark: [u8; 4], light: [u8; 4] },
    Solid { rgb: [u8; 3] },
    Luminance { brightness: i32, contrast: i32 },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PictureColorPipeline {
    pub(crate) changes: Vec<(PictureEffectStage, PictureColorEffect)>,
    pub(crate) final_stage: PictureEffectStage,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PathCommand {
    Move([f32; 2]),
    Line([f32; 2]),
    Quad([f32; 4]),
    Cubic([f32; 6]),
    Close,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShapeGeometry {
    Preset(String),
    AdjustedPreset {
        name: String,
        adjustments: BTreeMap<String, i32>,
    },
    Custom(Vec<PathCommand>),
    Layered(Vec<SlideShapePath>),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeStroke {
    pub color: [u8; 4],
    pub width: f32,
    #[serde(default)]
    pub dash: Vec<f32>,
    #[serde(default)]
    pub style: StrokeStyle,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokeStyle {
    pub cap: Option<StrokeCap>,
    pub join: Option<StrokeJoin>,
    pub miter_limit: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash_offset: Option<f32>,
}

impl StrokeStyle {
    pub(crate) fn with_drawingml_defaults(mut self) -> Self {
        match self.join {
            None => self.join = Some(StrokeJoin::Round),
            Some(StrokeJoin::Miter) if self.miter_limit.is_none() => self.miter_limit = Some(8.),
            _ => {}
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum StrokeCap {
    Flat,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum StrokeJoin {
    Miter,
    Round,
    Bevel,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeGlow {
    pub radius: f32,
    pub color: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeShadow {
    pub offset: [f32; 2],
    pub blur: f32,
    pub color: [u8; 4],
    pub rotate_with_shape: bool,
    #[serde(default = "unit_shadow_scale")]
    pub scale: [f32; 2],
    #[serde(default)]
    pub skew: [f32; 2],
    #[serde(default)]
    pub alignment: [f32; 2],
}

impl std::hash::Hash for ShapeShadow {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let bits = |value: f32| if value == 0. { 0 } else { value.to_bits() };
        (
            self.offset.map(bits),
            bits(self.blur),
            self.color,
            self.rotate_with_shape,
            self.scale.map(bits),
            self.skew.map(bits),
            self.alignment.map(bits),
        )
            .hash(state);
    }
}

fn unit_shadow_scale() -> [f32; 2] {
    [1.; 2]
}

pub(crate) struct ShadowPlacement {
    pivot: [f32; 2],
    rotation: [f32; 2],
    offset: [f32; 2],
    scale: [f32; 2],
    skew: [f32; 2],
    pub bounds: [f32; 4],
    pub blur_padding: f32,
}

impl ShadowPlacement {
    pub(crate) fn rectangle(shadow: &ShapeShadow, [w, h]: [f32; 2]) -> Option<Self> {
        if !(shadow.is_visible() && w > 0. && h > 0.) {
            return None;
        }
        let mut placement = Self {
            pivot: [w * shadow.alignment[0], h * shadow.alignment[1]],
            rotation: [0., 1.],
            offset: shadow.offset,
            scale: shadow.scale,
            skew: shadow.skew,
            bounds: [0.; 4],
            blur_padding: shadow.blur * 1.5,
        };
        placement.set_bounds([0., 0., w, h], 0.);
        Some(placement)
    }

    fn set_bounds(&mut self, [x, y, w, h]: [f32; 4], stroke_pad: f32) {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for point in [[x, y], [x + w, y], [x + w, y + h], [x, y + h]] {
            let [x, y] = self.point(point);
            min = [min[0].min(x), min[1].min(y)];
            max = [max[0].max(x), max[1].max(y)];
        }
        self.bounds = [
            min[0] - stroke_pad,
            min[1] - stroke_pad,
            (max[0] - min[0] + 2. * stroke_pad).max(0.01),
            (max[1] - min[1] + 2. * stroke_pad).max(0.01),
        ];
    }

    pub(crate) fn point(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [px, py] = self.pivot;
        let [sin, cos] = self.rotation;
        let (x, y) = (x - px, y - py);
        let (u, v) = (cos * x + sin * y, -sin * x + cos * y);
        let [sx, sy] = self.scale;
        let [kx, ky] = self.skew;
        let (u, v) = (
            sx * u + kx * v + self.offset[0],
            ky * u + sy * v + self.offset[1],
        );
        [px + cos * u - sin * v, py + sin * u + cos * v]
    }
}

impl ShapeShadow {
    fn is_visible(&self) -> bool {
        self.color[3] != 0
            && (0. ..=144.).contains(&self.blur)
            && self.offset.iter().all(|v| (-1000. ..=1000.).contains(v))
            && self
                .scale
                .iter()
                .chain(&self.skew)
                .all(|v| (-10. ..=10.).contains(v))
            && self.alignment.iter().all(|v| (0. ..=1.).contains(v))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum ShapeTextRectangle {
    Proportional([f32; 4]),
    Guided(Box<GuidedShapeTextRectangle>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct GuidedShapeTextRectangle {
    pub edges: [String; 4],
    pub guides: [Vec<(String, String)>; 2],
    pub source_extent: [f64; 2],
    pub source_size: [f32; 2],
    pub grouped: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct CustomShapeSource {
    pub xml: String,
    pub size: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub name: String,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub flip_horizontal: bool,
    #[serde(default)]
    pub flip_vertical: bool,
    pub geometry: ShapeGeometry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) group_shear: Option<[f32; 4]>,
    pub anchor: DrawingAnchor,
    pub fill: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) gradient_fill: Option<crate::formats::pptx::SlideGradient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) picture_fill: Option<ShapePictureFill>,
    pub stroke: Option<ShapeStroke>,
    #[serde(default)]
    pub shadow: Option<ShapeShadow>,
    #[serde(default)]
    pub glow: Option<ShapeGlow>,
    #[serde(default)]
    pub soft_edge: f32,
    #[serde(default)]
    pub(crate) shadow_locked: bool,
    #[serde(default)]
    pub(crate) glow_locked: bool,
    #[serde(default)]
    pub(crate) soft_edge_locked: bool,
    #[serde(default)]
    pub line_ends: [Option<SlideLineEnd>; 2],
    pub text: Vec<Paragraph>,
    #[serde(default, alias = "text_direction_unsupported")]
    pub(crate) text_layout_unsupported: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) paragraph_alignments: Vec<ParagraphAlignment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) paragraph_templates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) text_runs: Vec<Vec<ShapeTextRun>>,
    pub alignment: String,
    pub vertical_alignment: String,
    pub text_margins: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text_font_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text_line_reduction: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text_rotation: Option<i32>,
    #[serde(default)]
    pub(crate) text_upright: bool,
    #[serde(default)]
    pub(crate) hidden: bool,
    #[serde(default)]
    pub(crate) text_east_asian_vertical: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text_word_art_rtl: Option<bool>,
    #[serde(default)]
    pub(crate) text_sideways: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text_rectangle: Option<ShapeTextRectangle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) custom_source: Option<CustomShapeSource>,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default = "last_drawing")]
    pub z_order: u32,
    #[serde(default)]
    pub skip_print: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ShapePictureFill {
    pub data: std::sync::Arc<Vec<u8>>,
    pub crop: [i32; 4],
    #[serde(default)]
    pub inset: [i32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile: Option<PictureTile>,
    pub grayscale: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bilevel_thresholds: Vec<u32>,
    pub alpha_multipliers: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alpha_effects: Vec<PictureAlphaEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_pipeline: Option<PictureColorPipeline>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct PictureTile {
    pub points_per_pixel: [f32; 2],
    pub offset: [f32; 2],
    pub alignment: [f32; 2],
    pub flip: [bool; 2],
}

impl PictureTile {
    pub(crate) fn origin(self, axis: usize, extent: f32, size: f32) -> f64 {
        let size = f64::from(size);
        ((f64::from(extent) - size) * f64::from(self.alignment[axis])
            + f64::from(self.offset[axis]))
        .rem_euclid(2. * size)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GroupOrientation {
    pub rotation: i64,
    pub flips: [bool; 2],
}

pub(crate) type GroupFillEdits = BTreeMap<String, Option<[u8; 4]>>;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ShapeTextRun {
    pub text: String,
    pub style: Style,
    #[serde(default)]
    pub spacing: f32,
    #[serde(default)]
    pub baseline_ratio: f32,
    #[serde(default)]
    pub double_strike: bool,
    #[serde(default)]
    pub underline_color: Option<[u8; 3]>,
    #[serde(default)]
    pub highlight: Option<[u8; 4]>,
    #[serde(default)]
    pub protected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_xml: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_xml: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub east_asian: Option<ShapeEastAsianFonts>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ShapeEastAsianFonts {
    pub faces: [Option<String>; 4],
    pub language_index: Option<usize>,
}
pub(crate) type GroupTextAlignmentEdits = BTreeMap<String, GroupTextAlignment>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct GroupTextAlignment {
    pub paragraphs: BTreeMap<usize, ParagraphAlignment>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub kinsoku: BTreeMap<usize, bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub line_spacing: BTreeMap<usize, ParagraphLineSpacing>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub paragraph_spacing: BTreeMap<usize, [Option<DrawingTextMeasure>; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub indents: BTreeMap<usize, [Option<i32>; 3]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bullets: BTreeMap<usize, DrawingBullet>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub picture_bullet_sizes: BTreeMap<usize, DrawingTextMeasure>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub list_levels: BTreeMap<usize, u8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tabs: BTreeMap<usize, Vec<TabStop>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tab_intervals: BTreeMap<usize, u32>,
    pub vertical: Option<String>,
    #[serde(default)]
    pub margins: [Option<u32>; 4],
    #[serde(default)]
    pub wrap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upright: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autofit: Option<u32>,
}

impl GroupTextAlignment {
    pub(crate) fn apply(&self, shape: &mut Shape) {
        for (&index, &value) in &self.picture_bullet_sizes {
            if let Some(DrawingBullet::Image { size, .. }) = shape
                .text
                .get_mut(index)
                .and_then(|paragraph| paragraph.format.drawing_bullet.as_mut())
            {
                *size = Some(value);
            }
        }
        for (&index, &level) in &self.list_levels {
            if let Some(paragraph) = shape.text.get_mut(index) {
                paragraph.format.drawing_list_level = level;
            }
        }
        for (&index, &enabled) in &self.kinsoku {
            if let Some(paragraph) = shape.text.get_mut(index) {
                paragraph.format.kinsoku = Some(enabled);
            }
        }
        for (&index, &interval) in &self.tab_intervals {
            if let Some(paragraph) = shape.text.get_mut(index) {
                paragraph.format.drawing_tab_interval = Some(interval as f32 / 12_700.);
            }
        }
        for (&index, tabs) in &self.tabs {
            if let Some(paragraph) = shape.text.get_mut(index) {
                paragraph.format.tabs.clone_from(tabs);
            }
        }
        for (&index, bullet) in &self.bullets {
            if let Some(paragraph) = shape.text.get_mut(index) {
                paragraph.format.drawing_bullet = Some(bullet.clone());
            }
        }
        for (&index, values) in &self.indents {
            if let Some(paragraph) = shape.text.get_mut(index) {
                let indent = &mut paragraph.format.indent;
                for (target, value) in [&mut indent.left, &mut indent.right, &mut indent.first_line]
                    .into_iter()
                    .zip(values)
                {
                    if let Some(value) = value {
                        *target = *value as f32 / 12_700.;
                    }
                }
            }
        }
        for (&index, spacing) in &self.paragraph_spacing {
            if let Some(paragraph) = shape.text.get_mut(index) {
                for (target, value) in paragraph.format.drawing_spacing.iter_mut().zip(spacing) {
                    if value.is_some() {
                        *target = *value;
                    }
                }
            }
        }
        for (&index, &spacing) in &self.line_spacing {
            if let Some(paragraph) = shape.text.get_mut(index) {
                paragraph.format.line = Some(spacing);
            }
        }
        if let Some(direction) = &self.direction {
            shape.set_text_direction_xml(direction);
        }
        if let Some(scale) = self.autofit {
            shape.text_font_scale = (scale != 0).then_some(scale as f32 / 100_000.);
            if scale == 0 {
                shape.text_line_reduction = None;
            }
        }
        if let Some(rotation) = self.rotation {
            shape.text_rotation = (rotation != 0).then_some(rotation);
        }
        if let Some(upright) = self.upright {
            shape.text_upright = upright;
        }
        if let Some(vertical) = &self.vertical {
            shape.vertical_alignment.clone_from(vertical);
        }
        for (target, margin) in shape.text_margins.iter_mut().zip(self.margins) {
            if let Some(margin) = margin {
                *target = margin as f32 / 12_700.;
            }
        }
        if let Some(wrap) = self.wrap {
            for paragraph in &mut shape.text {
                paragraph.style.wrap = wrap;
            }
            for run in shape.text_runs.iter_mut().flatten() {
                run.style.wrap = wrap;
            }
        }
        if !self.paragraphs.is_empty() {
            shape
                .paragraph_alignments
                .resize(shape.text.len(), ParagraphAlignment::Left);
            for (&index, &alignment) in &self.paragraphs {
                if let Some(target) = shape.paragraph_alignments.get_mut(index) {
                    *target = alignment;
                }
            }
        }
    }
}

pub(crate) type GroupTextRunStyleEdits =
    BTreeMap<String, BTreeMap<usize, BTreeMap<usize, GroupTextRunStyle>>>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) enum GroupUnderlineColor {
    Text,
    Color([u8; 3]),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct GroupTextRunStyle {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub size: Option<u32>,
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline_color: Option<GroupUnderlineColor>,
    pub strike: Option<bool>,
    pub color: Option<[u8; 3]>,
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<[u8; 4]>,
}

impl GroupTextRunStyle {
    pub(crate) fn apply_run(&self, run: &mut ShapeTextRun) {
        self.apply(&mut run.style);
        if let Some(spacing) = self.spacing {
            run.spacing = spacing as f32 / 100.;
        }
        if let Some(baseline) = self.baseline {
            run.baseline_ratio = baseline as f32 / 100_000.;
        }
        if let Some(color) = self.highlight {
            run.highlight = (color[3] != 0).then_some(color);
        }
        if let Some(color) = self.underline_color {
            run.underline_color = match color {
                GroupUnderlineColor::Text => None,
                GroupUnderlineColor::Color(rgb) => Some(rgb),
            };
        }
        if self.strike.is_some() {
            run.double_strike = false;
        }
        if self.font.is_some() {
            run.east_asian = None;
        }
    }
    pub(crate) fn underline_style(&self) -> Option<&str> {
        self.underline_style
            .as_deref()
            .or_else(|| self.underline.map(|on| if on { "single" } else { "none" }))
    }

    pub(crate) fn apply(&self, style: &mut Style) {
        if let Some(bold) = self.bold {
            style.bold = bold;
        }
        if let Some(italic) = self.italic {
            style.italic = italic;
        }
        if let Some(size) = self.size {
            style.size = size as f32 / 100.;
        }
        if let Some(underline) = self.underline_style() {
            style.underline = underline.into();
        }
        if let Some(strike) = self.strike {
            style.strike = strike;
        }
        if let Some(color) = self.color {
            style.color = color;
        }
        if let Some(font) = &self.font {
            style.font.clone_from(font);
        }
    }

    pub(crate) fn merge(&mut self, edit: Self) {
        self.bold = edit.bold.or(self.bold);
        self.italic = edit.italic.or(self.italic);
        self.size = edit.size.or(self.size);
        self.spacing = edit.spacing.or(self.spacing);
        self.baseline = edit.baseline.or(self.baseline);
        self.highlight = edit.highlight.or(self.highlight);
        self.underline_color = edit.underline_color.or(self.underline_color);
        if edit.underline_style.is_some() || edit.underline.is_some() {
            self.underline_style = edit.underline_style;
            self.underline = edit.underline;
        }
        self.strike = edit.strike.or(self.strike);
        self.color = edit.color.or(self.color);
        if edit.font.is_some() {
            self.font = edit.font;
        }
    }
}

pub(crate) type GroupShapeTextEdits = BTreeMap<String, GroupShapeText>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum GroupShapeText {
    First(String),
    Paragraphs(BTreeMap<usize, String>),
    Runs(BTreeMap<usize, BTreeMap<usize, String>>),
}
impl GroupShapeText {
    pub(crate) fn into_runs(self) -> BTreeMap<usize, BTreeMap<usize, String>> {
        match self {
            Self::First(text) => BTreeMap::from([(0, BTreeMap::from([(0, text)]))]),
            Self::Paragraphs(paragraphs) => paragraphs
                .into_iter()
                .map(|(index, text)| (index, BTreeMap::from([(0, text)])))
                .collect(),
            Self::Runs(runs) => runs,
        }
    }
}
pub(crate) type GroupStrokeStyleEdits = BTreeMap<String, StrokeStyle>;
pub(crate) type GroupLineEndEdits = BTreeMap<String, [GroupLineEnd; 2]>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) enum GroupLineEnd {
    #[default]
    Keep,
    Clear,
    Set(SlideLineEnd),
}

pub(crate) type GroupLineDashEdits = BTreeMap<String, GroupLineDash>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum GroupLineDash {
    Preset(String),
    Custom(Vec<[u32; 2]>),
}
impl GroupLineDash {
    pub(crate) fn segments(&self, width: f32) -> Vec<f32> {
        match self {
            Self::Preset(preset) => crate::shapes::preset_line_dash(preset, width),
            Self::Custom(pairs) => pairs
                .iter()
                .flatten()
                .map(|&units| units as f32 / 100_000. * width)
                .collect(),
        }
    }
}

pub(crate) type GroupLineWidthEdits = BTreeMap<String, u32>;
pub(crate) type GroupLineColorEdits = BTreeMap<String, Option<[u8; 4]>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct GroupedSheetShape {
    pub group_anchor: DrawingAnchor,
    pub relative: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_template: Option<ShapeStroke>,
    #[serde(default)]
    pub text_editable: bool,
    pub shape: Shape,
    #[serde(default)]
    pub order: usize,
}

impl GroupedSheetShape {
    pub(crate) fn apply_text_run_style(
        &mut self,
        paragraph: usize,
        run: usize,
        edit: &GroupTextRunStyle,
    ) {
        if let Some(part) = self
            .shape
            .text_runs
            .get_mut(paragraph)
            .and_then(|runs| runs.iter_mut().filter(|part| !part.protected).nth(run))
        {
            edit.apply_run(part);
        }
        if run == 0
            && let Some(paragraph) = self.shape.text.get_mut(paragraph)
        {
            edit.apply(&mut paragraph.style);
        }
    }

    pub(crate) fn replace_text(&mut self, index: usize, run: usize, text: String) {
        if let Some(runs) = self
            .shape
            .text_runs
            .get_mut(index)
            .filter(|runs| !runs.is_empty())
        {
            if let Some(target) = runs.iter_mut().filter(|part| !part.protected).nth(run) {
                target.text = text;
                self.shape.text[index].text = runs.iter().map(|run| run.text.as_str()).collect();
            }
            return;
        }
        if run != 0 {
            return;
        }
        if let Some(paragraph) = self.shape.text.get_mut(index) {
            paragraph.text = text;
        } else if index == 0 && self.shape.text.is_empty() {
            self.shape.text.push(Paragraph {
                text,
                format: Default::default(),
                page_break_before: false,
                style: Style {
                    wrap: true,
                    ..Default::default()
                },
            });
        }
    }

    pub(crate) fn placed(&self, sheet: &Sheet) -> Option<Shape> {
        let mut shape = self.shape.clone();
        shape.anchor = placed_group_anchor(&self.group_anchor, self.relative, sheet)?;
        Some(shape)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GroupedSheetPicture {
    pub group_anchor: DrawingAnchor,
    pub relative: [f32; 4],
    pub picture: Picture,
    pub shear: Option<[f32; 4]>,
    pub order: usize,
}

impl GroupedSheetPicture {
    pub(crate) fn placed(&self, sheet: &Sheet) -> Option<Picture> {
        let mut picture = self.picture.clone();
        picture.anchor = placed_group_anchor(&self.group_anchor, self.relative, sheet)?;
        Some(picture)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GroupedSheetChart {
    pub group_anchor: DrawingAnchor,
    pub relative: [f32; 4],
    pub chart: Chart,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sheet: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series_sources: Vec<Option<GroupedChartSeriesSource>>,
    pub rotation: f32,
    pub flips: [bool; 2],
    pub shear: Option<[f32; 4]>,
    pub order: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct GroupedChartRange {
    pub sheet: String,
    pub area: PrintArea,
}

pub(crate) fn sheet_names_match(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
        || !(left.is_ascii() && right.is_ascii()) && left.to_lowercase() == right.to_lowercase()
}

impl GroupedChartRange {
    pub(crate) fn source<'a>(&self, sheets: &'a [Sheet]) -> Option<&'a Sheet> {
        sheets
            .iter()
            .find(|sheet| sheet_names_match(&self.sheet, &sheet.name))
    }
}

#[derive(Debug, Clone, Default, Hash, Serialize, Deserialize)]
pub(crate) struct GroupedChartSeriesSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<GroupedChartRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal_categories: Option<BTreeMap<u32, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal_category_numbers: Option<ChartLiteralValues>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_levels: Option<ChartCategoryLevels>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<GroupedChartRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal_values: Option<ChartLiteralValues>,
    pub name: Option<GroupedChartRange>,
}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub(crate) struct ChartCategoryLevels {
    pub range: GroupedChartRange,
    pub points_by_row: bool,
    #[serde(default = "default_true")]
    pub show_all_levels: bool,
    #[serde(default)]
    pub cached_levels: Vec<BTreeMap<u32, String>>,
}

impl ChartCategoryLevels {
    pub(crate) fn workbook_source<'a>(
        &self,
        sheets: &'a [Sheet],
        prefer_cached_points: bool,
    ) -> Option<&'a Sheet> {
        if prefer_cached_points
            && self
                .cached_levels
                .iter()
                .any(|level| level.values().any(|label| !label.is_empty()))
        {
            return None;
        }
        self.range.source(sheets)
    }

    pub(crate) fn labels_for_workbook<'a>(
        &'a self,
        sheets: &'a [Sheet],
        prefer_cached_points: bool,
    ) -> Vec<Vec<&'a str>> {
        if let Some(sheet) = self.workbook_source(sheets, prefer_cached_points) {
            return self.labels(sheet);
        }
        let (r, c, z, d) = self.range.area;
        let points = if self.points_by_row {
            z - r + 1
        } else {
            d - c + 1
        };
        if points > 10_000 || self.cached_levels.is_empty() {
            return Vec::new();
        }
        (0..points)
            .map(|index| {
                self.cached_levels
                    .iter()
                    .map(|level| level.get(&index).map_or("", String::as_str))
                    .collect()
            })
            .collect()
    }

    pub(crate) fn labels<'a>(&self, sheet: &'a Sheet) -> Vec<Vec<&'a str>> {
        let (first_row, first_col, last_row, last_col) = self.range.area;
        if first_row == 0 || first_col == 0 || first_row > last_row || first_col > last_col {
            return Vec::new();
        }
        let (points, levels) = if self.points_by_row {
            (last_row - first_row + 1, last_col - first_col + 1)
        } else {
            (last_col - first_col + 1, last_row - first_row + 1)
        };
        if points > 10_000 || levels > 32 {
            return Vec::new();
        }
        let mut labels = vec![vec![""; levels as usize]; points as usize];
        let mut merges = crate::cells::MergeRows::new(&sheet.merges);
        for row in first_row..=last_row {
            let row_merges = merges.at(row).collect::<Vec<_>>();
            for col in first_col..=last_col {
                let (source_row, source_col) = row_merges
                    .iter()
                    .find(|&&(_, left, _, right)| left <= col && col <= right)
                    .map_or((row, col), |&(top, left, _, _)| (top, left));
                let text = sheet
                    .cell(source_row, source_col)
                    .map_or("", |cell| cell.display.as_str());
                let (point, level) = if self.points_by_row {
                    (row - first_row, col - first_col)
                } else {
                    (col - first_col, row - first_row)
                };
                labels[point as usize][level as usize] = text;
            }
        }
        labels
    }

    pub(crate) fn positions(&self, index: u32) -> impl DoubleEndedIterator<Item = (u32, u32)> {
        let (row, col, last_row, last_col) = self.range.area;
        let (first, last) = if self.points_by_row {
            (col, last_col)
        } else {
            (row, last_row)
        };
        (first..=last).map(move |level| {
            if self.points_by_row {
                (row + index, level)
            } else {
                (level, col + index)
            }
        })
    }
}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub(crate) struct ChartLiteralValues {
    pub count: u32,
    pub points: BTreeMap<u32, String>,
    pub format: String,
}

impl GroupedSheetChart {
    pub(crate) fn set_pie_ring_source(
        &mut self,
        ring: usize,
        sheet: &str,
        (first, left, last, right): PrintArea,
    ) {
        if self.series_sources.len() <= ring {
            self.series_sources.resize_with(ring + 1, || None);
        }
        let source = self.series_sources[ring].get_or_insert_with(Default::default);
        source.categories = Some(GroupedChartRange {
            sheet: sheet.to_owned(),
            area: (first, left, last, left),
        });
        source.values = Some(GroupedChartRange {
            sheet: sheet.to_owned(),
            area: (first, right, last, right),
        });
        source.category_levels = None;
        source.literal_categories = None;
        source.literal_category_numbers = None;
        source.literal_values = None;
    }

    pub(crate) fn matches_selection(&self, group: u32, id: &str) -> bool {
        self.chart.z_order == group
            && id.strip_prefix("chart-").and_then(|n| n.parse().ok()) == Some(self.order)
    }

    pub(crate) fn data_sheet<'a>(&self, fallback: &'a Sheet, sheets: &'a [Sheet]) -> &'a Sheet {
        self.source_sheet
            .as_deref()
            .and_then(|name| {
                sheets
                    .iter()
                    .find(|sheet| name.eq_ignore_ascii_case(&sheet.name))
            })
            .unwrap_or(fallback)
    }

    pub(crate) fn bounds(&self, sheet: &Sheet) -> Option<[f32; 4]> {
        placed_group_anchor(&self.group_anchor, self.relative, sheet)?.bounds(sheet)
    }
}

fn placed_group_anchor(
    anchor: &DrawingAnchor,
    [left, top, width, height]: [f32; 4],
    sheet: &Sheet,
) -> Option<DrawingAnchor> {
    let [x, y, w, h] = anchor.bounds(sheet)?;
    Some(DrawingAnchor::Absolute {
        x: x + left * w,
        y: y + top * h,
        width: width * w,
        height: height * h,
    })
}

pub(crate) fn sheared_bounds(
    [x, y, w, h]: [f32; 4],
    [cx, cy]: [f32; 2],
    [a, b, c, d]: [f32; 4],
) -> [f32; 4] {
    let dx = x + w / 2. - cx;
    let dy = y + h / 2. - cy;
    let width = a.abs() * w + b.abs() * h;
    let height = c.abs() * w + d.abs() * h;
    [
        cx + a * dx + b * dy - width / 2.,
        cy + c * dx + d * dy - height / 2.,
        width,
        height,
    ]
}

impl Shape {
    pub(crate) fn split_shape_paragraph_at_break(&mut self, index: usize, offset: usize) -> bool {
        let Some(template) = self.paragraph_templates.get(index).cloned() else {
            return false;
        };
        let Some(runs) = self.text_runs.get_mut(index) else {
            return false;
        };
        let mut start = 0;
        let Some(at) = runs.iter().position(|run| {
            let is_break = start == offset && run.break_xml.is_some() && run.text == "\n";
            start += run.text.len();
            is_break
        }) else {
            return false;
        };
        let following = runs.split_off(at + 1);
        runs.pop();
        let mut paragraph = self.text[index].clone();
        paragraph.text = paragraph.text.split_off(offset + 1);
        self.text[index].text.truncate(offset);
        self.text.insert(index + 1, paragraph);
        self.text_runs.insert(index + 1, following);
        self.paragraph_templates.insert(index + 1, template);
        if let Some(alignment) = self.paragraph_alignments.get(index).copied() {
            self.paragraph_alignments.insert(index + 1, alignment);
        }
        true
    }

    pub(crate) fn replace_across_shape_paragraphs(
        &mut self,
        (first, start): (usize, usize),
        (last, end): (usize, usize),
        replacement: &str,
    ) -> bool {
        if self.paragraph_templates.len() != self.text.len()
            || self.text_runs.len() != self.text.len()
            || last >= self.text.len()
            || first >= last
        {
            return false;
        }
        if (first..=last).any(|index| {
            let runs = &self.text_runs[index];
            !runs
                .iter()
                .flat_map(|run| run.text.chars())
                .eq(self.text[index].text.chars())
                || runs
                    .iter()
                    .any(|run| run.break_xml.is_none() && run.source_xml.is_none())
                || (index > first
                    && index < last
                    && runs
                        .iter()
                        .any(|run| run.protected && run.break_xml.is_none()))
        }) || self.text_runs[first].is_empty()
        {
            return false;
        }
        let first_end = self.text[first].text.len();
        if !self.replace_rich_text(first, start..first_end, replacement)
            || !self.replace_rich_text(last, 0..end, "")
        {
            return false;
        }
        let mut runs = self.text_runs[last].clone();
        if crate::formats::preserve_shape_run_defaults(&self.paragraph_templates[last], &mut runs)
            .is_err()
        {
            return false;
        }
        let suffix = self.text[last].text.clone();
        self.text[first].text.push_str(&suffix);
        self.text.drain(first + 1..=last);
        self.text_runs.drain(first + 1..=last);
        self.text_runs[first].extend(runs);
        self.paragraph_templates.drain(first + 1..=last);
        let alignment_end = (last + 1).min(self.paragraph_alignments.len());
        if first + 1 < alignment_end {
            self.paragraph_alignments.drain(first + 1..alignment_end);
        }
        true
    }

    pub(crate) fn replace_rich_text(
        &mut self,
        index: usize,
        range: std::ops::Range<usize>,
        replacement: &str,
    ) -> bool {
        let Some(paragraph) = self.text.get_mut(index) else {
            return false;
        };
        let Some(runs) = self
            .text_runs
            .get_mut(index)
            .filter(|runs| !runs.is_empty())
        else {
            paragraph.text.replace_range(range, replacement);
            return true;
        };
        let mut at = 0;
        let mut spans: Vec<_> = runs
            .iter()
            .map(|run| {
                let start = at;
                at += run.text.len();
                start..at
            })
            .collect();
        if at != paragraph.text.len()
            || runs.iter().zip(&spans).any(|(run, span)| {
                run.protected
                    && run.break_xml.is_none()
                    && range.start < span.end
                    && range.end > span.start
            })
        {
            return false;
        }
        let mut insertion = runs.iter().zip(&spans).position(|(run, span)| {
            !run.protected && span.start <= range.start && range.start <= span.end
        });
        if insertion.is_none() && !replacement.is_empty() {
            let index = spans.partition_point(|span| span.end <= range.start);
            let mut run = runs[index.saturating_sub(1)].clone();
            let Ok(xml) = crate::formats::drawing_run_template_from_boundary(&run) else {
                return false;
            };
            run.text.clear();
            run.protected = false;
            run.break_xml = None;
            run.source_xml = Some(xml);
            runs.insert(index, run);
            spans.insert(index, range.start..range.start);
            insertion = Some(index);
        }
        for (index, (run, span)) in runs.iter_mut().zip(spans).enumerate() {
            let start = range.start.clamp(span.start, span.end) - span.start;
            let end = range.end.clamp(span.start, span.end) - span.start;
            if Some(index) == insertion || start != end {
                run.text.replace_range(
                    start..end,
                    if Some(index) == insertion {
                        replacement
                    } else {
                        ""
                    },
                );
            }
        }
        if let Some(index) = insertion
            && replacement.contains('\n')
        {
            let run = &runs[index];
            let mut pieces = Vec::new();
            for (index, text) in run.text.split('\n').enumerate() {
                if index != 0 {
                    pieces.push(ShapeTextRun {
                        text: "\n".into(),
                        style: run.style.clone(),
                        spacing: run.spacing,
                        baseline_ratio: run.baseline_ratio,
                        double_strike: run.double_strike,
                        underline_color: run.underline_color,
                        highlight: run.highlight,
                        protected: true,
                        break_xml: Some(String::new()),
                        source_xml: run.source_xml.clone(),
                        east_asian: run.east_asian.clone(),
                    });
                }
                pieces.push(ShapeTextRun {
                    text: text.into(),
                    ..run.clone()
                });
            }
            runs.splice(index..=index, pieces);
        }
        runs.retain(|run| run.break_xml.is_none() || !run.text.is_empty());
        paragraph.text.replace_range(range, replacement);
        true
    }
    pub fn rotation_trig(&self) -> (f32, f32) {
        match self.rotation.rem_euclid(360.) {
            0. => (0., 1.),
            90. => (1., 0.),
            180. => (0., -1.),
            270. => (-1., 0.),
            angle => angle.to_radians().sin_cos(),
        }
    }
    pub fn visual_bounds(&self, sheet: &Sheet) -> Option<[f32; 4]> {
        let bounds = self.effect_visual_bounds(sheet)?;
        self.grouped_visual_bounds(sheet, bounds)
    }

    pub(crate) fn grouped_visual_bounds(
        &self,
        sheet: &Sheet,
        bounds: [f32; 4],
    ) -> Option<[f32; 4]> {
        let Some(shear @ [a, b, c, d]) = self.group_shear else {
            return Some(bounds);
        };
        let [x, y, w, h] = self.anchor.bounds(sheet)?;
        let center = [x + w / 2., y + h / 2.];
        if bounds != self.base_visual_bounds(sheet)? {
            return Some(sheared_bounds(bounds, center, shear));
        }
        let [l, t, r, bottom] = self.local_visual_edges(w, h)?;
        let (sin, cos) = self.rotation_trig();
        let transform = [
            a * cos + b * sin,
            b * cos - a * sin,
            c * cos + d * sin,
            d * cos - c * sin,
        ];
        Some(sheared_bounds(
            [x + l, y + t, r - l, bottom - t],
            center,
            transform,
        ))
    }

    pub(crate) fn group_shear_center(&self, sheet: &Sheet) -> Option<[f32; 2]> {
        let [x, y, w, h] = self.anchor.bounds(sheet)?;
        Some([x + w / 2., y + h / 2.])
    }

    pub(crate) fn effect_visual_bounds(&self, sheet: &Sheet) -> Option<[f32; 4]> {
        let [x, y, w, h] = self.base_visual_bounds(sheet)?;
        let glow = self.glow_padding();
        let (mut left, mut top, mut right, mut bottom) = (0_f32, 0_f32, w, h);
        if glow > 0. {
            let [px, py, pw, ph] = self.paint_visual_bounds(sheet, [x, y, w, h])?;
            left = left.min(px - x - glow);
            top = top.min(py - y - glow);
            right = right.max(px - x + pw + glow);
            bottom = bottom.max(py - y + ph + glow);
        }
        if let Some(placement) = self.shadow_placement(sheet, [x, y, w, h]) {
            let [sx, sy, sw, sh] = placement.bounds;
            let pad = placement.blur_padding;
            left = left.min(sx - pad);
            top = top.min(sy - pad);
            right = right.max(sx + sw + pad);
            bottom = bottom.max(sy + sh + pad);
        }
        Some([x + left, y + top, right - left, bottom - top])
    }

    fn has_visible_paint(&self) -> bool {
        self.fill.is_some_and(|color| color[3] != 0)
            || self.picture_fill.is_some()
            || self
                .gradient_fill
                .as_ref()
                .is_some_and(crate::formats::pptx::SlideGradient::has_visible_stops)
            || self
                .stroke
                .as_ref()
                .is_some_and(|stroke| stroke.color[3] != 0 && (0. ..=1000.).contains(&stroke.width))
    }

    pub(crate) fn glow_padding(&self) -> f32 {
        self.glow
            .as_ref()
            .filter(|glow| {
                glow.color[3] != 0
                    && (0. ..=144.).contains(&glow.radius)
                    && self.has_visible_paint()
            })
            .map_or(0., |glow| glow.radius)
    }

    pub(crate) fn shadow_placement(
        &self,
        sheet: &Sheet,
        [x, y, w, h]: [f32; 4],
    ) -> Option<ShadowPlacement> {
        let shadow = self.shadow.as_ref()?;
        if !shadow.is_visible() || !self.has_visible_paint() {
            return None;
        }
        let [shape_x, shape_y, shape_w, shape_h] = self.anchor.bounds(sheet)?;
        let (sin, cos) = self.rotation_trig();
        let (rw, rh, rotation) = if shadow.rotate_with_shape {
            (shape_w, shape_h, [sin, cos])
        } else {
            (
                shape_w * cos.abs() + shape_h * sin.abs(),
                shape_w * sin.abs() + shape_h * cos.abs(),
                [0., 1.],
            )
        };
        let [sin, cos] = rotation;
        let [ax, ay] = shadow.alignment;
        let (px, py) = ((ax - 0.5) * rw, (ay - 0.5) * rh);
        let mut placement = ShadowPlacement {
            pivot: [
                shape_x + shape_w / 2. - x + cos * px - sin * py,
                shape_y + shape_h / 2. - y + sin * px + cos * py,
            ],
            rotation,
            offset: shadow.offset,
            scale: shadow.scale,
            skew: shadow.skew,
            bounds: [0.; 4],
            blur_padding: shadow.blur * 1.5,
        };
        let stroke_pad = if shadow.scale != [1.; 2] || shadow.skew != [0.; 2] {
            self.stroke.as_ref().map_or(0., |s| s.width / 2.)
        } else {
            0.
        };
        let [px, py, pw, ph] = self.paint_visual_bounds(sheet, [x, y, w, h])?;
        placement.set_bounds([px - x, py - y, pw, ph], stroke_pad);
        Some(placement)
    }

    pub(crate) fn base_visual_bounds(&self, sheet: &Sheet) -> Option<[f32; 4]> {
        self.rotated_visual_bounds(sheet, true)
    }

    fn paint_visual_bounds(&self, sheet: &Sheet, base: [f32; 4]) -> Option<[f32; 4]> {
        if self.has_text() {
            self.rotated_visual_bounds(sheet, false)
        } else {
            Some(base)
        }
    }

    fn rotated_visual_bounds(&self, sheet: &Sheet, include_text: bool) -> Option<[f32; 4]> {
        let [x, y, w, h] = self.anchor.bounds(sheet)?;
        let [l, t, r, b] = self.local_edges(w, h, include_text)?;
        if !self.rotation.is_finite() {
            return None;
        }
        if self.rotation.rem_euclid(360.) == 0. {
            return Some([x + l, y + t, r - l, b - t]);
        }
        let (sin, cos) = self.rotation_trig();
        let rw = (r - l) * cos.abs() + (b - t) * sin.abs();
        let rh = (r - l) * sin.abs() + (b - t) * cos.abs();
        let dx = (l + r - w) / 2.;
        let dy = (t + b - h) / 2.;
        Some([
            x + w / 2. + cos * dx - sin * dy - rw / 2.,
            y + h / 2. + sin * dx + cos * dy - rh / 2.,
            rw,
            rh,
        ])
    }
    pub(crate) fn has_text(&self) -> bool {
        self.text.iter().any(|paragraph| !paragraph.text.is_empty())
    }

    pub(crate) fn local_visual_edges(&self, w: f32, h: f32) -> Option<[f32; 4]> {
        self.local_edges(w, h, true)
    }

    fn local_edges(&self, w: f32, h: f32, include_text: bool) -> Option<[f32; 4]> {
        let pad = self.stroke_padding()?;
        let (mut left, mut top, mut right, mut bottom) = (-pad, -pad, w + pad, h + pad);
        let text_rotation = self.text_rotation_degrees();
        if include_text
            && self.has_text()
            && let [x, y, width, height] = crate::layout::shape_text_box(self, w, h).ok()?
            && width > 0.
            && height > 0.
        {
            let (sin, cos) = text_rotation.to_radians().sin_cos();
            let half_w = (width * cos.abs() + height * sin.abs()) / 2.;
            let half_h = (width * sin.abs() + height * cos.abs()) / 2.;
            left = left.min(x + width / 2. - half_w);
            right = right.max(x + width / 2. + half_w);
            top = top.min(y + height / 2. - half_h);
            bottom = bottom.max(y + height / 2. + half_h);
        }
        let measure_fill_edges = matches!(
            self.geometry,
            ShapeGeometry::Custom(_) | ShapeGeometry::Layered(_)
        ) || matches!(&self.geometry,
            ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. }
                if matches!(name.as_str(), "mathNotEqual" | "wedgeRectCallout"
                    | "wedgeRoundRectCallout" | "wedgeEllipseCallout" | "cloudCallout"));
        let stroke = self
            .stroke
            .as_ref()
            .filter(|stroke| stroke.width > 0. && stroke.color[3] != 0);
        if measure_fill_edges || stroke.is_some() {
            for path in crate::formats::sheet_shape_paths(self, w, h).ok()? {
                let stroke = stroke.filter(|_| path.stroke);
                let filled = path.fill
                    && (self.fill.is_some()
                        || self.gradient_fill.is_some()
                        || self.picture_fill.is_some());
                if measure_fill_edges
                    && (stroke.is_some() || filled)
                    && let Some([mut l, mut t, mut r, mut b]) =
                        crate::layout::path_edges(&path.commands)
                {
                    if self.flip_horizontal {
                        (l, r) = (1. - r, 1. - l);
                    }
                    if self.flip_vertical {
                        (t, b) = (1. - b, 1. - t);
                    }
                    let padding = if stroke.is_some() { pad } else { 0. };
                    left = left.min(l * w - padding);
                    top = top.min(t * h - padding);
                    right = right.max(r * w + padding);
                    bottom = bottom.max(b * h + padding);
                }
                if let Some(stroke) = stroke {
                    let commands = crate::shapes::transform_path(&path.commands, |[x, y]| {
                        [
                            w * if self.flip_horizontal { 1. - x } else { x },
                            h * if self.flip_vertical { 1. - y } else { y },
                        ]
                    });
                    let mut stroke = stroke.clone();
                    stroke.style = stroke.style.with_drawingml_defaults();
                    if let Some([l, t, r, b]) = crate::layout::stroke_edges(&commands, &stroke) {
                        left = left.min(l - 1.);
                        top = top.min(t - 1.);
                        right = right.max(r + 1.);
                        bottom = bottom.max(b + 1.);
                    }
                }
            }
        }
        let edges = [left, top, right, bottom];
        edges.into_iter().all(f32::is_finite).then_some(edges)
    }
    pub(crate) fn text_rectangle_at(&self, w: f32, h: f32) -> Option<[f32; 4]> {
        match self.text_rectangle.as_ref() {
            Some(ShapeTextRectangle::Proportional(edges)) => Some(*edges),
            Some(ShapeTextRectangle::Guided(rect)) => rect.evaluate([w, h]),
            None => crate::formats::sheet_preset_text_rectangle(self, w, h),
        }
    }
    pub(crate) fn text_rotation_degrees(&self) -> f32 {
        let rotation = self.text_rotation.unwrap_or(0) % 21_600_000;
        rotation as f32 / 60_000. + f32::from(self.text_sideways)
            - if self.text_upright {
                self.rotation.rem_euclid(360.)
            } else {
                0.
            }
    }
    pub(crate) fn text_direction_xml(&self) -> &'static str {
        if let Some(rtl) = self.text_word_art_rtl {
            return if rtl { "wordArtVertRtl" } else { "wordArtVert" };
        }
        if self.text_east_asian_vertical {
            "eaVert"
        } else {
            match self.text_sideways {
                90 => "vert",
                270 => "vert270",
                _ => "horz",
            }
        }
    }
    pub(crate) fn set_text_direction_xml(&mut self, direction: &str) {
        self.text_east_asian_vertical = direction == "eaVert";
        self.text_word_art_rtl = match direction {
            "wordArtVert" => Some(false),
            "wordArtVertRtl" => Some(true),
            _ => None,
        };
        self.text_sideways = match direction {
            "vert" => 90,
            "vert270" => 270,
            _ => 0,
        };
    }
    fn stroke_padding(&self) -> Option<f32> {
        let Some(stroke) = &self.stroke else {
            return Some(0.);
        };
        if !(0. ..=1000.).contains(&stroke.width) {
            return None;
        }
        if stroke.color[3] == 0 {
            return Some(0.);
        }
        let mut pad = stroke.width / 2. + 1.;
        for end in self.line_ends.iter().flatten() {
            if matches!(
                end.kind.as_str(),
                "triangle" | "stealth" | "diamond" | "oval" | "arrow"
            ) {
                let [width, length] =
                    SlideLineEnd::dimensions(&end.kind, [&end.width, &end.length], stroke.width);
                pad = pad.max(length.hypot(width / 2.) + stroke.width / 2. + 1.);
            }
        }
        Some(pad)
    }
    pub fn new(name: &str, preset: &str, anchor: DrawingAnchor, z_order: u32) -> Self {
        let straight_line = matches!(preset, "line" | "lineInv");
        Self {
            name: name.into(),
            rotation: 0.,
            flip_horizontal: false,
            flip_vertical: false,
            geometry: ShapeGeometry::Preset(preset.into()),
            group_shear: None,
            anchor,
            gradient_fill: None,
            picture_fill: None,
            fill: if straight_line {
                None
            } else {
                Some([220, 235, 250, 255])
            },
            stroke: Some(ShapeStroke {
                color: [35, 100, 165, 255],
                width: 1.,
                dash: vec![],
                style: Default::default(),
            }),
            shadow: None,
            glow: None,
            soft_edge: 0.,
            shadow_locked: false,
            glow_locked: false,
            soft_edge_locked: false,
            line_ends: Default::default(),
            text: if straight_line {
                vec![]
            } else {
                vec![Paragraph {
                    format: Default::default(),
                    page_break_before: false,
                    text: "図形".into(),
                    style: Style {
                        size: 14.,
                        ..Default::default()
                    },
                }]
            },
            paragraph_alignments: vec![],
            text_layout_unsupported: false,
            paragraph_templates: vec![],
            text_runs: vec![],
            alignment: "center".into(),
            vertical_alignment: "center".into(),
            text_margins: [7.2, 3.6, 7.2, 3.6],
            text_font_scale: None,
            text_line_reduction: None,
            text_rotation: None,
            text_upright: false,
            hidden: false,
            text_east_asian_vertical: false,
            text_word_art_rtl: None,
            text_sideways: 0,
            text_rectangle: None,
            custom_source: None,
            source_id: None,
            z_order,
            skip_print: false,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnchorPoint {
    /// One-based cell coordinates; offsets and all drawing dimensions are points.
    pub row: u32,
    pub column: u32,
    pub x_offset: f32,
    pub y_offset: f32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DrawingAnchor {
    TwoCell {
        from: AnchorPoint,
        to: AnchorPoint,
    },
    OneCell {
        from: AnchorPoint,
        width: f32,
        height: f32,
    },
    Absolute {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
}
impl Sheet {
    pub(crate) fn set_default_rows_hidden(&mut self, hidden: bool) {
        if self.default_rows_hidden == hidden {
            return;
        }
        if hidden {
            // Existing sheet rows become exceptions to the new default.
            let height = self.default_row_height;
            let rows = self
                .cells
                .keys()
                .filter_map(|address| parse_address(address).map(|(row, _)| row))
                .chain(self.row_styles.keys().copied())
                .chain(self.source_rows.keys().copied());
            for row in rows {
                if !self.hidden_rows.contains(&row) {
                    self.heights.entry(row).or_insert(height);
                }
            }
        } else if self.default_row_height == 0. {
            // Some imported sheets use zero as their height while hidden.
            self.default_row_height = default_row_height();
        }
        self.default_rows_hidden = hidden;
    }

    pub(crate) fn rows_hidden_by_default(&self) -> bool {
        self.default_rows_hidden || self.default_row_height == 0.
    }

    pub fn row_hidden(&self, row: u32) -> bool {
        self.hidden_rows.contains(&row)
            || self
                .heights
                .get(&row)
                .map_or_else(|| self.rows_hidden_by_default(), |&height| height == 0.)
    }
    pub fn row_height(&self, row: u32) -> f32 {
        if self.row_hidden(row) {
            return 0.;
        }
        self.heights
            .get(&row)
            .copied()
            .unwrap_or(self.default_row_height)
    }

    pub(crate) fn merged_area_at(&self, row: u32, col: u32) -> Option<PrintArea> {
        self.merges
            .iter()
            .filter_map(|area| range(area))
            .find(|&(top, left, bottom, right)| {
                (top..=bottom).contains(&row) && (left..=right).contains(&col)
            })
    }

    pub(crate) fn first_autofit_row_for_cell(&self, row: u32, col: u32) -> Option<u32> {
        let (bottom, width) = match self.merged_area_at(row, col) {
            Some((top, left, bottom, right)) if (row, col) == (top, left) => (
                bottom,
                self.column_span_width(left, right.saturating_add(1)),
            ),
            Some(_) => return None,
            None => (row, self.column_width(col)),
        };
        if width <= 0. {
            return None;
        }
        let (first, last) = self.visible_row_bounds(row, bottom)?;
        (first..=last).find(|row| {
            let height = self.row_height(*row);
            height > 0. && height < 409.5 && self.row_height_is_automatic(*row)
        })
    }

    pub(crate) fn row_height_is_automatic(&self, row: u32) -> bool {
        match self.heights.get(&row) {
            Some(height) => self.automatic_row_heights.get(&row) == Some(height),
            None => self.default_row_height_custom != Some(true),
        }
    }

    pub(crate) fn track_cell_autofit_row(&mut self, row: u32, col: u32) {
        if let Some(row) = self.first_autofit_row_for_cell(row, col)
            && !self.heights.contains_key(&row)
        {
            self.heights.insert(row, self.default_row_height);
            self.automatic_row_heights
                .insert(row, self.default_row_height);
        }
    }
    pub(crate) fn has_sparse_visible_rows(&self) -> bool {
        self.default_rows_hidden || self.default_row_height <= 0.
    }

    pub(crate) fn visible_row_bounds(&self, top: u32, bottom: u32) -> Option<(u32, u32)> {
        if top > bottom {
            return None;
        }
        let visible = |&row: &u32| self.row_height(row) > 0.;
        if self.has_sparse_visible_rows() {
            let mut rows = self
                .heights
                .range(top..=bottom)
                .map(|(&row, _)| row)
                .filter(visible);
            let first = rows.next()?;
            return Some((first, rows.next_back().unwrap_or(first)));
        }
        let first = (top..=bottom).find(visible)?;
        Some((first, (first..=bottom).rfind(visible)?))
    }

    pub(crate) fn column_hidden(&self, column: u32) -> bool {
        self.stored_column_width(column) == 0.
    }

    pub fn column_width(&self, column: u32) -> f32 {
        self.stored_column_width(column) * self.column_view_scale()
    }
    pub(crate) fn stored_column_width(&self, column: u32) -> f32 {
        if self.hidden_columns.contains(&column) {
            return 0.;
        }
        self.widths
            .get(&column)
            .copied()
            .unwrap_or(self.default_column_width)
    }
    pub fn next_drawing_order(&self) -> u32 {
        self.charts
            .iter()
            .map(|c| c.z_order)
            .chain(self.pictures.iter().map(|p| p.z_order))
            .chain(self.shapes.iter().map(|s| s.z_order))
            .filter(|z| *z != u32::MAX)
            .max()
            .unwrap_or(0)
            .max(self.source_drawing_count)
            .saturating_add(1)
    }
    pub fn column_x(&self, column: u32) -> f32 {
        self.column_span_width(1, column.max(1))
    }
    pub(crate) fn column_view_scale(&self) -> f32 {
        // Expand the worksheet view without changing saved column dimensions.
        if self.show_formulas { 2. } else { 1. }
    }
    pub(crate) fn column_span_width(&self, start: u32, end: u32) -> f32 {
        self.column_span_width_precise(start, end) as f32
    }
    pub(crate) fn column_span_width_precise(&self, start: u32, end: u32) -> f64 {
        if start >= end {
            return 0.;
        }
        let default = f64::from(self.default_column_width.max(0.));
        let visible = (end - start) as usize - self.hidden_columns.range(start..end).count();
        let overrides = self
            .widths
            .range(start..end)
            .filter(|(column, _)| !self.hidden_columns.contains(column))
            .map(|(_, &width)| f64::from(width.max(0.)) - default)
            .sum::<f64>();
        (visible as f64 * default + overrides) * f64::from(self.column_view_scale())
    }
    pub fn row_y(&self, row: u32) -> f32 {
        self.row_span_height(1, row.max(1))
    }
    pub(crate) fn row_span_height(&self, start: u32, end: u32) -> f32 {
        self.row_span_height_precise(start, end) as f32
    }
    pub(crate) fn row_span_height_precise(&self, start: u32, end: u32) -> f64 {
        if start >= end {
            return 0.;
        }
        if self.default_rows_hidden
            || self.default_row_height <= 0.
            || self.default_row_height.is_nan()
        {
            return self
                .heights
                .range(start..end)
                .filter(|(row, _)| !self.hidden_rows.contains(row))
                .map(|(_, &height)| f64::from(height.max(0.)))
                .sum::<f64>();
        }
        let default = f64::from(self.default_row_height);
        let visible = (end - start) as usize - self.hidden_rows.range(start..end).count();
        let overrides = self
            .heights
            .range(start..end)
            .filter(|(row, _)| !self.hidden_rows.contains(row))
            .map(|(_, &height)| f64::from(height.max(0.)) - default)
            .sum::<f64>();
        visible as f64 * default + overrides
    }
    pub fn drawing_extent(&self, bounds: [f32; 4]) -> (u32, u32) {
        self.drawing_extent_with_origin(bounds, None)
    }
    pub(crate) fn drawing_extent_with_origin(
        &self,
        bounds: [f32; 4],
        origin: Option<[f64; 2]>,
    ) -> (u32, u32) {
        fn last_cell(edge: f64, max: u32, position: impl Fn(u32) -> f64) -> u32 {
            let search = |edge| {
                let (mut low, mut high) = (1, max);
                while low < high {
                    let mid = low + (high - low) / 2;
                    if position(mid + 1) < edge {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                low
            };
            let last = search(edge);
            if last < max {
                return last;
            }
            // A drawing may extend beyond the last visible cell. Use the
            // physical sheet edge to avoid counting trailing hidden cells.
            let sheet_edge = position(max + 1);
            if edge > sheet_edge && position(max) == sheet_edge {
                search(sheet_edge)
            } else {
                last
            }
        }
        let [x, y] = origin.unwrap_or([f64::from(bounds[0]), f64::from(bounds[1])]);
        (
            last_cell(y + f64::from(bounds[3]), 1_048_576, |r| {
                if origin.is_some() {
                    self.row_span_height_precise(1, r)
                } else {
                    f64::from(self.row_y(r))
                }
            }),
            last_cell(x + f64::from(bounds[2]), 16_384, |c| {
                if origin.is_some() {
                    self.column_span_width_precise(1, c)
                } else {
                    f64::from(self.column_x(c))
                }
            }),
        )
    }
}
impl DrawingAnchor {
    pub fn bounds(&self, sheet: &Sheet) -> Option<[f32; 4]> {
        let point = |p: &AnchorPoint| {
            if p.row == 0 || p.row > 1_048_576 || p.column == 0 || p.column > 16_384 {
                return None;
            }
            Some((
                sheet.column_x(p.column) + p.x_offset,
                sheet.row_y(p.row) + p.y_offset,
            ))
        };
        let bounds = match self {
            Self::TwoCell { from, to } => {
                let (x, y) = point(from)?;
                point(to)?;
                let distance = |start, end, span: fn(&Sheet, u32, u32) -> f32| {
                    if start <= end {
                        span(sheet, start, end)
                    } else {
                        -span(sheet, end, start)
                    }
                };
                let width = distance(from.column, to.column, Sheet::column_span_width)
                    + (to.x_offset - from.x_offset);
                let height = distance(from.row, to.row, Sheet::row_span_height)
                    + (to.y_offset - from.y_offset);
                [x, y, width, height]
            }
            Self::OneCell {
                from,
                width,
                height,
            } => {
                let (x, y) = point(from)?;
                [x, y, *width, *height]
            }
            Self::Absolute {
                x,
                y,
                width,
                height,
            } => [*x, *y, *width, *height],
        };
        (bounds.iter().all(|v| v.is_finite())
            && bounds[0] >= 0.
            && bounds[1] >= 0.
            && bounds[2] > 0.
            && bounds[3] > 0.)
            .then_some(bounds)
    }
}
impl Chart {
    pub(crate) fn secondary_category_axis(&self) -> Option<&SecondaryChartAxis> {
        self.shared_axis_series
            .iter()
            .filter_map(|member| member.secondary_axis.as_ref())
            .find(|axis| axis.category_source_id.is_some())
    }

    pub fn new(
        title: impl Into<String>,
        kind: impl Into<String>,
        range: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            kind: kind.into(),
            range: range.into(),
            prefer_cached_points: false,
            shared_axis_series: Vec::new(),
            hidden: false,
            blank_mode: Default::default(),
            na_as_blank: false,
            high_low_lines: None,
            drop_lines: None,
            up_down_bars: None,
            legend_text: None,
            legend_fill: None,
            legend_gradient: None,
            legend_shadow: None,
            legend_line: None,
            plot_paint: Default::default(),
            chart_paint: Default::default(),
            legend_position: Default::default(),
            legend_overlay: false,
            bar_layout: Default::default(),
            bar_vary_colors: false,
            bar_palette: CHART_COLORS,
            grouping: Default::default(),
            radar_style: RadarStyle::Standard,
            id: String::new(),
            source_xml: None,
            named_references: Default::default(),
            resolved_source_xml: None,
            resolved_source_origin: None,
            edits: Default::default(),
            axes: Default::default(),
            scale: Default::default(),
            axis_display: Default::default(),
            scatter_x_display: None,
            major_unit: None,
            category_crossing: Default::default(),
            category_labels: Default::default(),
            series: Vec::new(),
            series_legend: default_series_legend(),
            pie: Default::default(),
            z_order: last_drawing(),
            skip_print: false,
            title_reference: None,
            title_style: None,
            title_runs: Vec::new(),
            title_position: [None; 2],
            title_overlay: false,
            source_part: None,
            xls_header_pictures: Vec::new(),
            anchor: None,
        }
    }

    pub(crate) fn supports_axis_lines(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "棒" | "横棒" | "折れ線" | "面" | "散布図" | "バブル"
        )
    }

    pub fn category_ticks_between(&self) -> bool {
        self.category_labels
            .ticks_between
            .unwrap_or(!matches!(self.kind.as_str(), "折れ線" | "面"))
    }

    pub fn legend_style(&self) -> Style {
        self.legend_text.clone().unwrap_or_else(|| Style {
            size: if matches!(self.kind.as_str(), "円" | "ドーナツ") {
                9.
            } else {
                8.
            },
            wrap: false,
            ..Default::default()
        })
    }
    pub fn legend_side(&self) -> LegendPosition {
        if self.legend_position == LegendPosition::Auto {
            if matches!(self.kind.as_str(), "円" | "ドーナツ") {
                LegendPosition::Right
            } else {
                LegendPosition::Bottom
            }
        } else {
            self.legend_position
        }
    }
    pub fn bar_overlap(&self) -> i16 {
        let default = if self.grouping == BarGrouping::Clustered {
            0
        } else {
            100
        };
        if self.edits.grouping && !self.edits.bar_layout {
            default
        } else {
            self.bar_layout.overlap.unwrap_or(default)
        }
    }
    pub fn placement(&self, sheet: &Sheet, index: usize) -> DrawingAnchor {
        self.anchor
            .clone()
            .unwrap_or_else(|| DrawingAnchor::OneCell {
                from: AnchorPoint {
                    row: (sheet.extent().0 + 4 + index as u32 * 16).min(1_048_576),
                    column: 1,
                    x_offset: 0.,
                    y_offset: 0.,
                },
                width: 512.,
                height: 300.,
            })
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParagraphAlignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
    Distributed,
}
impl ParagraphAlignment {
    pub(crate) fn mirrored(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            alignment => alignment,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ParagraphLineSpacing {
    Multiple(f32),
    Exact(f32),
    AtLeast(f32),
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum DrawingTextMeasure {
    Points(f32),
    Ratio(f32),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DrawingBullet {
    None,
    Image {
        xml: String,
        data: std::sync::Arc<Vec<u8>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<DrawingTextMeasure>,
        #[serde(default)]
        grayscale: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        alpha_multipliers: Vec<u32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        bilevel_thresholds: Vec<u32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        alpha_effects: Vec<PictureAlphaEffect>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color_pipeline: Option<PictureColorPipeline>,
    },
    #[serde(rename = "Character")]
    Marker {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        numbering: Option<DrawingNumbering>,
        font: Option<String>,
        color: Option<[u8; 3]>,
        size: Option<DrawingTextMeasure>,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawingNumbering {
    pub scheme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
}

impl DrawingTextMeasure {
    pub(crate) fn points(self, font_size: f32) -> f32 {
        match self {
            Self::Points(points) => points,
            Self::Ratio(ratio) => font_size * ratio,
        }
    }
}

fn empty_drawing_spacing(spacing: &[Option<DrawingTextMeasure>; 2]) -> bool {
    spacing == &[None; 2]
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParagraphFormat {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub word_right_to_left: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_numbering: Option<(u32, u8)>,
    /// Computed for this layout pass only. Never inserted into editable text.
    #[serde(skip)]
    pub word_list_marker: Option<(String, f32)>,
    pub suppress_line_numbers: bool,
    /// Row property override, stored on the first paragraph of a table row.
    pub table_header: Option<bool>,
    /// Direct row split override, stored on the row's first paragraph.
    pub table_cant_split: Option<bool>,
    pub indent: ParagraphIndent,
    pub pagination: ParagraphPagination,
    pub alignment: ParagraphAlignment,
    pub before: f32,
    pub after: Option<f32>,
    pub before_lines: Option<u32>,
    pub after_lines: Option<u32>,
    pub before_auto: bool,
    pub after_auto: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraph_style_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_level: Option<u8>,
    pub contextual_spacing: bool,
    pub ignore_document_grid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_wrap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kinsoku: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_shading: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_shading_pattern: Option<([u8; 8], [u8; 3])>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_shading_pattern_kind: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub word_shading_edited: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_borders: Option<WordParagraphBorders>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub word_borders_edited: bool,
    #[serde(alias = "word_bar_added", skip_serializing_if = "std::ops::Not::not")]
    pub word_bar_edited: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_border_line_override: Option<String>,
    pub word_border_measure_overrides: [Option<u32>; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_border_color_override: Option<[u8; 3]>,
    pub line: Option<ParagraphLineSpacing>,
    #[serde(skip_serializing_if = "empty_drawing_spacing")]
    pub drawing_spacing: [Option<DrawingTextMeasure>; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing_tab_interval: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing_bullet: Option<DrawingBullet>,
    #[serde(skip_serializing_if = "is_zero_level")]
    pub drawing_list_level: u8,
    /// Effective DOCX tab positions used by the print layout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<TabStop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordBorder {
    pub width: f32,
    pub color: [u8; 3],
    pub style: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordParagraphBorders {
    /// Top, right, bottom, left, between.
    pub edges: [Option<(WordBorder, f32)>; 5],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar: Option<(WordBorder, f32)>,
}

impl WordParagraphBorders {
    pub(crate) const BETWEEN: usize = 4;

    pub(crate) fn iter_edges(&self) -> impl Iterator<Item = &Option<(WordBorder, f32)>> {
        self.edges.iter().chain(std::iter::once(&self.bar))
    }

    pub(crate) fn iter_edges_mut(
        &mut self,
    ) -> impl Iterator<Item = &mut Option<(WordBorder, f32)>> {
        self.edges.iter_mut().chain(std::iter::once(&mut self.bar))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphBorderPreset {
    None,
    Bottom,
    Box,
    Between,
}

impl ParagraphBorderPreset {
    pub(crate) fn borders(self) -> Option<WordParagraphBorders> {
        let enabled = match self {
            Self::None => return None,
            Self::Bottom => [false, false, true, false, false],
            Self::Box => [true, true, true, true, false],
            Self::Between => [false, false, false, false, true],
        };
        Some(WordParagraphBorders {
            bar: None,
            edges: enabled.map(|enabled| {
                enabled.then(|| {
                    (
                        WordBorder {
                            width: 0.5,
                            color: [0; 3],
                            style: "single".into(),
                        },
                        if self == Self::Between { 0. } else { 1. },
                    )
                })
            }),
        })
    }
}
fn is_zero_level(level: &u8) -> bool {
    *level == 0
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TabAlignment {
    Start,
    Center,
    End,
    Decimal,
    Bar,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TabLeader {
    Dot,
    Hyphen,
    Underscore,
    Heavy,
    MiddleDot,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabStop {
    pub position: f32,
    pub alignment: TabAlignment,
    pub leader: Option<TabLeader>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParagraphIndent {
    pub left: f32,
    pub right: f32,
    /// Relative to the other lines: positive first-line, negative hanging.
    pub first_line: f32,
    pub left_chars: Option<f32>,
    pub right_chars: Option<f32>,
    pub first_line_chars: Option<f32>,
}
impl ParagraphIndent {
    pub(crate) fn swap_sides(&mut self) {
        std::mem::swap(&mut self.left, &mut self.right);
        std::mem::swap(&mut self.left_chars, &mut self.right_chars);
    }
    pub fn points(self, font_size: f32) -> Self {
        let resolve = |chars: Option<f32>, points| {
            chars.filter(|n| *n != 0.).map_or(points, |n| n * font_size)
        };
        Self {
            left: resolve(self.left_chars, self.left),
            right: resolve(self.right_chars, self.right),
            first_line: resolve(self.first_line_chars, self.first_line),
            ..Default::default()
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParagraphPagination {
    pub keep_next: bool,
    pub keep_lines: bool,
    pub widow_control: bool,
}
impl Default for ParagraphPagination {
    fn default() -> Self {
        Self {
            keep_next: false,
            keep_lines: false,
            widow_control: true,
        }
    }
}
impl ParagraphFormat {
    pub(crate) fn set_word_paragraph_direction(&mut self, right_to_left: bool) {
        if self.word_right_to_left != right_to_left {
            self.word_right_to_left = right_to_left;
            self.indent.swap_sides();
            self.alignment = self.alignment.mirrored();
        }
    }
    pub(crate) fn before_points(&self, font_size: f32, fixed_auto: bool) -> f32 {
        if self.before_auto {
            return if fixed_auto { 5. } else { font_size };
        }
        self.before_lines.map_or(self.before, |units| {
            self.line_spacing_points(font_size, units)
        })
    }

    pub(crate) fn after_points(&self, font_size: f32, fallback: f32, fixed_auto: bool) -> f32 {
        if self.after_auto {
            return if fixed_auto { 10. } else { font_size };
        }
        self.after_lines
            .map_or(self.after.unwrap_or(fallback), |units| {
                self.line_spacing_points(font_size, units)
            })
    }

    fn line_spacing_points(&self, font_size: f32, units: u32) -> f32 {
        (self.line_height(font_size) * units as f32 / 100.).min(10000.)
    }

    pub fn validate(&self) -> crate::Result<()> {
        if [
            self.indent.left_chars,
            self.indent.right_chars,
            self.indent.first_line_chars,
        ]
        .into_iter()
        .flatten()
        .any(|n| !n.is_finite() || !(-1000.0..=1000.).contains(&n))
        {
            return Err("文字数単位のインデントは -1000〜1000 で指定してください".into());
        }
        if [self.indent.left, self.indent.right, self.indent.first_line]
            .iter()
            .any(|n| !n.is_finite() || !(-10000.0..=10000.).contains(n))
        {
            return Err("段落のインデントは -10000〜10000 pt で指定してください".into());
        }
        if !self.before.is_finite()
            || !(0.0..=10000.).contains(&self.before)
            || self
                .after
                .is_some_and(|n| !n.is_finite() || !(0.0..=10000.).contains(&n))
        {
            return Err("段落前後の間隔は 0〜10000 pt で指定してください".into());
        }
        if self.line.is_some_and(|line| {
            let (value, max) = match line {
                ParagraphLineSpacing::Multiple(n) => (n, 20.),
                ParagraphLineSpacing::Exact(n) | ParagraphLineSpacing::AtLeast(n) => (n, 1000.),
            };
            !value.is_finite() || !(0.1..=max).contains(&value)
        }) {
            return Err("行間の値が不正です（倍数 0.1〜20、固定/最小 0.1〜1000 pt）".into());
        }
        Ok(())
    }
    pub fn line_height(&self, font_size: f32) -> f32 {
        let normal = font_size * 1.45;
        match self.line {
            None => normal,
            Some(ParagraphLineSpacing::Multiple(n)) => normal * n,
            Some(ParagraphLineSpacing::Exact(n)) => n,
            Some(ParagraphLineSpacing::AtLeast(n)) => normal.max(n),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paragraph {
    #[serde(default)]
    pub format: ParagraphFormat,
    #[serde(default)]
    pub page_break_before: bool,
    pub text: String,
    pub style: Style,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordTableRowEdit {
    Above,
    Below,
    Delete,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordTableColumnEdit {
    Left,
    Right,
    Delete,
}
pub(crate) fn restore_word_pagination(
    recovered: &mut [Paragraph],
    saved: &[Paragraph],
    raw: Option<&serde_json::Value>,
) {
    let same_count = recovered.len() == saved.len();
    for (index, paragraph) in recovered.iter_mut().enumerate() {
        let Some(raw) = raw.and_then(|r| r.get(index)) else {
            continue;
        };
        let source = if same_count {
            saved.get(index)
        } else {
            let mut matches = saved.iter().filter(|p| p.text == paragraph.text);
            let first = matches.next();
            if matches.next().is_none() {
                first
            } else {
                None
            }
        };
        let Some(source) = source else {
            continue;
        };
        let format = raw.get("format");
        let missing = |key| format.and_then(|format| format.get(key)).is_none();
        if missing("before_auto")
            && paragraph.format.before == source.format.before
            && paragraph.format.before_lines.is_none()
        {
            paragraph.format.before_auto = source.format.before_auto;
        }
        if missing("after_auto")
            && paragraph.format.after == source.format.after
            && paragraph.format.after_lines.is_none()
        {
            paragraph.format.after_auto = source.format.after_auto;
        }
        if missing("before_lines") || (missing("before_auto") && paragraph.format.before_auto) {
            paragraph.format.before_lines = source.format.before_lines;
        }
        if missing("after_lines") || (missing("after_auto") && paragraph.format.after_auto) {
            paragraph.format.after_lines = source.format.after_lines;
        }
        if missing("ignore_document_grid") {
            paragraph.format.ignore_document_grid = source.format.ignore_document_grid;
        }
        if format
            .and_then(|format| format.get("contextual_spacing"))
            .is_none()
        {
            paragraph.format.contextual_spacing = source.format.contextual_spacing;
        }
        if format
            .and_then(|format| format.get("paragraph_style_id"))
            .is_none()
        {
            paragraph
                .format
                .paragraph_style_id
                .clone_from(&source.format.paragraph_style_id);
        }
        if raw
            .get("format")
            .and_then(|format| format.get("suppress_line_numbers"))
            .is_none()
        {
            paragraph.format.suppress_line_numbers = source.format.suppress_line_numbers;
        }
        let indent = raw.get("format").and_then(|f| f.get("indent"));
        if indent.and_then(|i| i.get("left_chars")).is_none() {
            paragraph.format.indent.left_chars = source.format.indent.left_chars;
        }
        if indent.and_then(|i| i.get("right_chars")).is_none() {
            paragraph.format.indent.right_chars = source.format.indent.right_chars;
        }
        if indent.and_then(|i| i.get("first_line_chars")).is_none() {
            paragraph.format.indent.first_line_chars = source.format.indent.first_line_chars;
        }
        if indent.and_then(|i| i.get("left")).is_none() {
            paragraph.format.indent.left = source.format.indent.left;
        }
        if indent.and_then(|i| i.get("right")).is_none() {
            paragraph.format.indent.right = source.format.indent.right;
        }
        if indent.and_then(|i| i.get("first_line")).is_none() {
            paragraph.format.indent.first_line = source.format.indent.first_line;
        }
        let rules = raw.get("format").and_then(|f| f.get("pagination"));
        if rules.and_then(|r| r.get("keep_next")).is_none() {
            paragraph.format.pagination.keep_next = source.format.pagination.keep_next;
        }
        if rules.and_then(|r| r.get("keep_lines")).is_none() {
            paragraph.format.pagination.keep_lines = source.format.pagination.keep_lines;
        }
        if rules.and_then(|r| r.get("widow_control")).is_none() {
            paragraph.format.pagination.widow_control = source.format.pagination.widow_control;
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "SlideBackgroundGradientData")]
pub struct SlideBackgroundGradient {
    pub angle: f32,
    pub scaled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center: Option<[f32; 2]>,
    pub stops: Vec<(u32, [u8; 4])>,
}

#[derive(Deserialize)]
struct SlideBackgroundGradientData {
    angle: f32,
    scaled: bool,
    center: Option<[f32; 2]>,
    stops: Option<Vec<(u32, [u8; 4])>>,
    colors: Option<[[u8; 4]; 2]>,
}

impl From<SlideBackgroundGradientData> for SlideBackgroundGradient {
    fn from(data: SlideBackgroundGradientData) -> Self {
        Self {
            angle: data.angle,
            scaled: data.scaled,
            center: data.center,
            stops: data.stops.unwrap_or_else(|| {
                data.colors
                    .map_or_else(Vec::new, |[start, end]| vec![(0, start), (100_000, end)])
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlideLineEnd {
    pub kind: String,
    pub width: String,
    pub length: String,
}
impl SlideLineEnd {
    pub(crate) fn dimensions(kind: &str, classes: [&str; 2], stroke_width: f32) -> [f32; 2] {
        classes.map(|class| {
            let factor = match class {
                "sm" => 2.,
                "lg" => 5.,
                _ => 3.,
            };
            stroke_width.max(70. * 72. / 2540.) * (factor + if kind == "arrow" { 0.5 } else { 0. })
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyShapeConnection {
    pub shape_id: u32,
    pub site: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyConnectionSite {
    pub position: [f32; 2],
    pub angle: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlideShapePath {
    pub commands: Vec<PathCommand>,
    pub fill: bool,
    pub stroke: bool,
    #[serde(default, skip_serializing_if = "PathShading::is_normal")]
    pub shading: PathShading,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathShading {
    #[default]
    Normal,
    Lighten,
    LightenLess,
    Darken,
    DarkenLess,
}

impl PathShading {
    pub(crate) fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    pub(crate) fn apply(self, [r, g, b, alpha]: [u8; 4]) -> [u8; 4] {
        let (target, weight) = match self {
            Self::Normal => return [r, g, b, alpha],
            Self::Lighten => (255, 40),
            Self::LightenLess => (255, 20),
            Self::Darken => (0, 40),
            Self::DarkenLess => (0, 20),
        };
        let [r, g, b] = [r, g, b]
            .map(|value| ((u16::from(value) * (100 - weight) + target * weight) / 100) as u8);
        [r, g, b, alpha]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacySlideShape {
    /// Left, top, width and height, in PowerPoint master units.
    pub bounds: [f64; 4],
    #[serde(default)]
    pub hidden: bool,
    pub ellipse: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_name: Option<String>,
    #[serde(default)]
    pub flip: [bool; 2],
    #[serde(default)]
    pub rotation: f32,
    pub color: Option<[u8; 3]>,
    #[serde(default = "opaque_slide_fill")]
    pub opacity: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<SlideBackgroundGradient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<ShapeStroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Vec<PathCommand>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<SlideShapePath>,
    #[serde(default)]
    pub line_ends: [Option<SlideLineEnd>; 2],
    #[serde(default)]
    pub legacy_id: u32,
    #[serde(default)]
    pub connections: [Option<LegacyShapeConnection>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_sites: Option<Vec<LegacyConnectionSite>>,
}

fn opaque_slide_fill() -> u8 {
    255
}

// OfficeArt swaps the anchor axes in these rotation quadrants.
pub(crate) fn legacy_rotated_anchor(bounds: [f64; 4], rotation: f32) -> [f64; 4] {
    let [x, y, width, height] = bounds;
    if (45. ..135.).contains(&rotation.rem_euclid(180.)) {
        let offset = (width - height) / 2.;
        [x + offset, y - offset, height, width]
    } else {
        bounds
    }
}

impl LegacySlideShape {
    pub(crate) fn is_connector(&self) -> bool {
        crate::shapes::is_connector_preset(self.preset())
    }

    pub(crate) fn geometry(&self) -> ShapeGeometry {
        match &self.outline {
            Some(path) => ShapeGeometry::Custom(path.clone()),
            None => ShapeGeometry::Preset(self.preset().into()),
        }
    }

    pub(crate) fn unrotated_bounds(&self) -> [f64; 4] {
        legacy_rotated_anchor(self.bounds, self.rotation)
    }

    pub(crate) fn preset(&self) -> &str {
        self.preset_name
            .as_deref()
            .unwrap_or(if self.ellipse { "ellipse" } else { "rect" })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slide {
    #[serde(default)]
    pub background: Option<[u8; 3]>,
    #[serde(default)]
    pub inherited_background: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_gradient: Option<SlideBackgroundGradient>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_shapes: Vec<LegacySlideShape>,
    #[serde(default)]
    pub legacy_text_flow: [u8; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_body_line_flows: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_outline_levels: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_outline_bullets: Vec<Option<char>>,
    /// Original text box anchors in PowerPoint master units, title first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_text_bounds: Vec<Option<[i32; 4]>>,
    /// Signed OfficeArt 16.16 rotation angles, title first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_text_rotations: Vec<i32>,
    /// Explicit left, top, right and bottom text insets in EMU, title first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_text_insets: Vec<[Option<i32>; 4]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_text_alignment: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_text_no_wrap: Vec<bool>,
    /// Font scale expressed in millionths, title first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_text_font_scales: Vec<u32>,
    /// Byte ranges with an explicit underline, for title and body respectively.
    #[serde(default)]
    pub legacy_text_underlines: [Vec<std::ops::Range<usize>>; 2],
    #[serde(default)]
    pub legacy_text_emphasis: [LegacySlideEmphasis; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_body_box_starts: Vec<usize>,
    #[serde(default)]
    pub hidden: bool,
    pub title: String,
    pub body: String,
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_ppt_id: Option<u32>,
    pub source_part: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacySlideEmphasis {
    pub bold: Vec<std::ops::Range<usize>>,
    pub regular: Vec<std::ops::Range<usize>>,
    pub italic: Vec<std::ops::Range<usize>>,
    /// Explicit run sizes in hundredths of a point.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub font_sizes: Vec<(std::ops::Range<usize>, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_colors: Vec<(std::ops::Range<usize>, [u8; 3])>,
    /// Baseline shifts in thousandths of a percent, as in DrawingML.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baseline_shifts: Vec<(std::ops::Range<usize>, i32)>,
    /// Explicit Latin and East Asian typefaces, in that order.
    #[serde(default, skip_serializing_if = "legacy_typefaces_empty")]
    pub typefaces: [Vec<(std::ops::Range<usize>, String)>; 2],
}

fn legacy_typefaces_empty(faces: &[Vec<(std::ops::Range<usize>, String)>; 2]) -> bool {
    faces.iter().all(Vec::is_empty)
}

impl LegacySlideEmphasis {
    pub(crate) fn is_empty(&self) -> bool {
        self.bold.is_empty()
            && self.regular.is_empty()
            && self.italic.is_empty()
            && self.font_sizes.is_empty()
            && self.text_colors.is_empty()
            && self.baseline_shifts.is_empty()
            && legacy_typefaces_empty(&self.typefaces)
    }

    fn rebase(&mut self, old: &str, new: &str) {
        for ranges in [&mut self.bold, &mut self.regular, &mut self.italic] {
            rebase_slide_text_ranges(old, new, ranges);
        }
        if !self.font_sizes.is_empty() && old != new {
            self.font_sizes = rebase_slide_text_runs(old, new, &self.font_sizes);
        }
        if !self.text_colors.is_empty() && old != new {
            self.text_colors = rebase_slide_text_runs(old, new, &self.text_colors);
        }
        if !self.baseline_shifts.is_empty() && old != new {
            self.baseline_shifts = rebase_slide_text_runs(old, new, &self.baseline_shifts);
        }
        for faces in &mut self.typefaces {
            if !faces.is_empty() && old != new {
                *faces = rebase_slide_text_runs(old, new, faces);
            }
        }
    }
}

impl Slide {
    pub(crate) fn set_title(&mut self, value: String) {
        rebase_slide_text_ranges(&self.title, &value, &mut self.legacy_text_underlines[0]);
        self.legacy_text_emphasis[0].rebase(&self.title, &value);
        self.title = value;
    }

    pub(crate) fn set_body(&mut self, value: String) {
        rebase_slide_text_ranges(&self.body, &value, &mut self.legacy_text_underlines[1]);
        self.legacy_text_emphasis[1].rebase(&self.body, &value);
        let old_lines = self.body.split('\n').count();
        // A line-for-line edit keeps the existing box assignment even when
        // longer or shorter text shifts the byte offset of a separator.
        if value.split('\n').count() != old_lines
            && (self.legacy_body_line_flows.len() == old_lines
                || self.legacy_outline_levels.len() == old_lines
                || self.legacy_outline_bullets.len() == old_lines)
        {
            let prefix = self
                .body
                .bytes()
                .zip(value.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let suffix = self.body.as_bytes()[prefix..]
                .iter()
                .rev()
                .zip(value.as_bytes()[prefix..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let first = self.body.as_bytes()[..prefix]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            let last = self.body.as_bytes()[..self.body.len() - suffix]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            let new_edit = &value.as_bytes()[prefix..value.len() - suffix];
            let added = new_edit.iter().filter(|&&byte| byte == b'\n').count();
            if self.legacy_outline_levels.len() == old_lines {
                let level = self.legacy_outline_levels[first];
                self.legacy_outline_levels
                    .splice(first..=last, std::iter::repeat_n(level, added + 1));
            }
            if self.legacy_outline_bullets.len() == old_lines {
                let bullet = self.legacy_outline_bullets[first];
                self.legacy_outline_bullets
                    .splice(first..=last, std::iter::repeat_n(bullet, added + 1));
            }
            if self.legacy_body_line_flows.len() == old_lines {
                self.legacy_body_box_starts
                    .retain(|&start| start <= first || start > last);
                let flow = self.legacy_body_line_flows[first];
                self.legacy_body_line_flows
                    .splice(first..=last, std::iter::repeat_n(flow, added + 1));
                if self.legacy_text_bounds.len() == old_lines + 1 {
                    let bounds = self.legacy_text_bounds[first + 1];
                    self.legacy_text_bounds
                        .splice(first + 1..=last + 1, std::iter::repeat_n(bounds, added + 1));
                }
                if self.legacy_text_rotations.len() == old_lines + 1 {
                    let angle = self.legacy_text_rotations[first + 1];
                    self.legacy_text_rotations
                        .splice(first + 1..=last + 1, std::iter::repeat_n(angle, added + 1));
                }
                if self.legacy_text_insets.len() == old_lines + 1 {
                    let insets = self.legacy_text_insets[first + 1];
                    self.legacy_text_insets
                        .splice(first + 1..=last + 1, std::iter::repeat_n(insets, added + 1));
                }
                if self.legacy_text_alignment.len() == old_lines + 1 {
                    let alignment = self.legacy_text_alignment[first + 1];
                    self.legacy_text_alignment.splice(
                        first + 1..=last + 1,
                        std::iter::repeat_n(alignment, added + 1),
                    );
                }
                if self.legacy_text_no_wrap.len() == old_lines + 1 {
                    let no_wrap = self.legacy_text_no_wrap[first + 1];
                    self.legacy_text_no_wrap.splice(
                        first + 1..=last + 1,
                        std::iter::repeat_n(no_wrap, added + 1),
                    );
                }
                for start in &mut self.legacy_body_box_starts {
                    if *start > last {
                        *start = *start - (last - first) + added;
                    }
                }
                if self.legacy_text_font_scales.len() == old_lines + 1 {
                    let scale = self.legacy_text_font_scales[first + 1];
                    self.legacy_text_font_scales
                        .splice(first + 1..=last + 1, std::iter::repeat_n(scale, added + 1));
                }
            }
        }
        self.body = value;
    }
}

fn rebase_slide_text_ranges(old: &str, new: &str, ranges: &mut Vec<std::ops::Range<usize>>) {
    if ranges.is_empty() || old == new {
        return;
    }
    let runs: Vec<_> = ranges.drain(..).map(|range| (range, ())).collect();
    ranges.extend(
        rebase_slide_text_runs(old, new, &runs)
            .into_iter()
            .map(|(range, _)| range),
    );
}

fn rebase_slide_text_runs<T: Clone + PartialEq>(
    old: &str,
    new: &str,
    runs: &[(std::ops::Range<usize>, T)],
) -> Vec<(std::ops::Range<usize>, T)> {
    let prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let suffix: usize = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    let inherit = runs
        .iter()
        .find(|(range, _)| range.contains(&prefix.saturating_sub(1)));
    let mut updated: Vec<_> = runs
        .iter()
        .filter(|(range, _)| range.start < prefix)
        .map(|(range, value)| (range.start..range.end.min(prefix), value.clone()))
        .collect();
    if let Some((_, value)) = inherit
        && prefix < new_end
    {
        updated.push((prefix..new_end, value.clone()));
    }
    updated.extend(
        runs.iter()
            .filter(|(range, _)| range.end > old_end)
            .map(|(range, value)| {
                (
                    new_end + (range.start.max(old_end) - old_end)..new_end + (range.end - old_end),
                    value.clone(),
                )
            }),
    );
    let mut combined: Vec<(std::ops::Range<usize>, T)> = Vec::new();
    for (range, value) in updated {
        if let Some((previous, _)) = combined
            .last_mut()
            .filter(|(prev, prior)| prev.end == range.start && *prior == value)
        {
            previous.end = range.end;
        } else {
            combined.push((range, value));
        }
    }
    combined
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Content {
    Sheets(Vec<Sheet>),
    Text(Vec<Paragraph>),
    Slides(Vec<Slide>),
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SheetObjectDisplay {
    #[default]
    All,
    Placeholders,
    Hidden,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XlsDefinedName {
    pub name: String,
    pub scope: Option<usize>,
    pub formula: Option<String>,
    pub hidden: bool,
}

/// BIFF workbook protection record values in workbook-global order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LegacyWorkbookProtection(pub(crate) [u16; 5]);

impl LegacyWorkbookProtection {
    pub(crate) fn structure_locked(self) -> bool {
        let [_, structure, ..] = self.0;
        structure != 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) xls_workbook_protection: Option<LegacyWorkbookProtection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xls_defined_names: Vec<XlsDefinedName>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) xls_header_picture_groups: Vec<Vec<u8>>,
    #[serde(default)]
    pub date_system: crate::date_format::DateSystem,
    #[serde(default)]
    pub sheet_object_display: SheetObjectDisplay,
    #[serde(default)]
    pub r1c1_headings: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_sheet_name: Option<String>,
    /// First worksheet tab shown by the primary workbook window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_sheet_name: Option<String>,
    #[serde(default)]
    pub slide_size: crate::slides::SlideSize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slide_right_to_left: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_first_number: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_ppt_shows: Option<crate::slides::LegacyPptShows>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) legacy_ppt_generated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_document_xml: Option<std::sync::Arc<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub word_parts: BTreeMap<String, Vec<u8>>,
    #[serde(default)]
    pub indexed_colors: Vec<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) workbook_normal_font: Option<Style>,
    pub title: String,
    #[serde(default, with = "document_path")]
    pub path: Option<PathBuf>,
    pub content: Content,
    pub print: PrintSettings,
    pub warnings: Vec<String>,
    pub dirty: bool,
    #[serde(skip)]
    pub package: Option<std::sync::Arc<crate::formats::Package>>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub source_stamp: Option<(u64, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<[u8; 32]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recovery_conflict: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot_refresh_on_load: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pivot_record_edits: BTreeMap<String, String>,
}

mod document_path {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::path::PathBuf;

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum SavedPath {
        Text(String),
        #[cfg(unix)]
        Unix {
            unix_bytes: Vec<u8>,
        },
        #[cfg(windows)]
        Windows {
            windows_units: Vec<u16>,
        },
    }

    pub(super) fn serialize<S: Serializer>(
        path: &Option<PathBuf>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let Some(path) = path else {
            return serializer.serialize_none();
        };
        if let Some(text) = path.to_str() {
            return serializer.serialize_some(text);
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            SavedPath::Unix {
                unix_bytes: path.as_os_str().as_bytes().to_vec(),
            }
            .serialize(serializer)
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            SavedPath::Windows {
                windows_units: path.as_os_str().encode_wide().collect(),
            }
            .serialize(serializer)
        }
        #[cfg(not(any(unix, windows)))]
        path.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PathBuf>, D::Error> {
        Ok(
            Option::<SavedPath>::deserialize(deserializer)?.map(|path| match path {
                SavedPath::Text(text) => PathBuf::from(text),
                #[cfg(unix)]
                SavedPath::Unix { unix_bytes } => {
                    use std::os::unix::ffi::OsStringExt;
                    PathBuf::from(std::ffi::OsString::from_vec(unix_bytes))
                }
                #[cfg(windows)]
                SavedPath::Windows { windows_units } => {
                    use std::os::windows::ffi::OsStringExt;
                    PathBuf::from(std::ffi::OsString::from_wide(&windows_units))
                }
            }),
        )
    }
}

impl Document {
    pub fn active_sheet_index(&self) -> Option<usize> {
        let Content::Sheets(sheets) = &self.content else {
            return None;
        };
        self.active_sheet_name
            .as_deref()
            .and_then(|name| {
                sheets
                    .iter()
                    .position(|sheet| sheet.visibility.visible() && sheet.name == name)
            })
            .or_else(|| sheets.iter().position(|sheet| sheet.visibility.visible()))
    }

    pub fn new(kind: Kind) -> Self {
        let (title, content) = match kind {
            Kind::Spreadsheet => ("新しいブック", Content::Sheets(vec![Sheet::new("Sheet1")])),
            Kind::Document => (
                "新しい文書",
                Content::Text(vec![Paragraph {
                    format: Default::default(),
                    page_break_before: false,
                    text: String::new(),
                    style: Style::default(),
                }]),
            ),
            Kind::Presentation => (
                "新しいプレゼンテーション",
                Content::Slides(vec![Slide {
                    background: None,
                    inherited_background: None,
                    hidden: false,
                    title: "タイトル".into(),
                    body: "ここに本文を入力".into(),
                    notes: String::new(),
                    legacy_body_box_starts: Vec::new(),
                    legacy_text_font_scales: Vec::new(),
                    legacy_text_underlines: Default::default(),
                    legacy_text_emphasis: Default::default(),
                    legacy_text_no_wrap: Vec::new(),
                    legacy_text_alignment: Vec::new(),
                    legacy_text_insets: Vec::new(),
                    legacy_text_rotations: Vec::new(),
                    legacy_text_bounds: Default::default(),
                    legacy_body_line_flows: Vec::new(),
                    legacy_outline_levels: Vec::new(),
                    legacy_outline_bullets: Vec::new(),
                    legacy_text_flow: [0; 2],
                    legacy_gradient: None,
                    legacy_shapes: Vec::new(),
                    legacy_ppt_id: None,
                    source_part: None,
                }]),
            ),
        };
        Self {
            xls_workbook_protection: None,
            xls_defined_names: Vec::new(),
            xls_header_picture_groups: Vec::new(),
            title: title.into(),
            r1c1_headings: false,
            active_sheet_name: None,
            first_sheet_name: None,
            sheet_object_display: SheetObjectDisplay::All,
            date_system: Default::default(),
            slide_size: Default::default(),
            slide_right_to_left: false,
            slide_first_number: None,
            legacy_ppt_shows: None,
            legacy_ppt_generated: false,
            word_document_xml: None,
            word_parts: BTreeMap::new(),
            indexed_colors: vec![],
            workbook_normal_font: None,
            path: None,
            content,
            print: PrintSettings {
                landscape: kind == Kind::Presentation,
                ..Default::default()
            },
            warnings: vec![],
            dirty: false,
            package: None,
            read_only: false,
            source_stamp: None,
            source_sha256: None,
            recovery_conflict: false,
            pivot_refresh_on_load: None,
            pivot_record_edits: BTreeMap::new(),
        }
    }
    pub(crate) fn is_legacy_xls(&self) -> bool {
        self.kind() == Kind::Spreadsheet
            && self
                .path
                .as_deref()
                .and_then(std::path::Path::extension)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("xls"))
    }

    /// Resolves an A1 cell, rectangle, or whole-row or whole-column reference.
    pub fn selection_bounds(&self, reference: &str) -> Option<PrintArea> {
        let (rows, columns) = self.sheet_cell_limits();
        let area = PrintRegion::selection_bounds(reference.trim(), (rows, columns))?;
        (area.2 <= rows && area.3 <= columns).then_some(area)
    }

    pub(crate) fn sheet_cell_limits(&self) -> (u32, u32) {
        if self.is_legacy_xls() {
            (65_536, 256)
        } else {
            (1_048_576, 16_384)
        }
    }

    pub fn kind(&self) -> Kind {
        match self.content {
            Content::Sheets(_) => Kind::Spreadsheet,
            Content::Text(_) => Kind::Document,
            Content::Slides(_) => Kind::Presentation,
        }
    }
    pub fn extension(&self) -> &'static str {
        match self.kind() {
            Kind::Spreadsheet => "xlsx",
            Kind::Document => "docx",
            Kind::Presentation => "pptx",
        }
    }
    pub fn text(&self) -> String {
        match &self.content {
            Content::Text(p) => p
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            Content::Slides(s) => s
                .iter()
                .map(|s| format!("{}\n{}", s.title, s.body))
                .collect::<Vec<_>>()
                .join("\n\n"),
            Content::Sheets(s) => s
                .iter()
                .flat_map(|s| s.cells.values().map(|c| c.input.as_str()))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
    pub fn set_text(&mut self, text: &str) {
        self.set_text_edit(text, None);
    }
    /// Updates the text model and reports whether its source XML stayed in sync.
    pub(crate) fn set_text_edit(
        &mut self,
        text: &str,
        edit: Option<std::ops::Range<usize>>,
    ) -> bool {
        self.set_text_edit_breaks(text, edit, false)
    }

    pub(crate) fn set_text_edit_breaks(
        &mut self,
        text: &str,
        edit: Option<std::ops::Range<usize>>,
        soft_break: bool,
    ) -> bool {
        if let Content::Text(p) = &mut self.content {
            let previous = p
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if previous == text && !soft_break {
                return true;
            }
            let old = p.clone();
            let edit = edit.filter(|range| {
                range.start <= range.end
                    && range.end <= previous.len()
                    && previous.is_char_boundary(range.start)
                    && previous.is_char_boundary(range.end)
                    && text.len() >= previous.len() - range.len()
                    && text.starts_with(&previous[..range.start])
                    && text.ends_with(&previous[range.end..])
            });
            let prefix: usize = edit.as_ref().map(|range| range.start).unwrap_or_else(|| {
                previous
                    .chars()
                    .zip(text.chars())
                    .take_while(|(a, b)| a == b)
                    .map(|(c, _)| c.len_utf8())
                    .sum()
            });
            let suffix: usize = edit
                .as_ref()
                .map(|range| previous.len() - range.end)
                .unwrap_or_else(|| {
                    previous[prefix..]
                        .chars()
                        .rev()
                        .zip(text[prefix..].chars().rev())
                        .take_while(|(a, b)| a == b)
                        .map(|(c, _)| c.len_utf8())
                        .sum()
                });
            let mut boundaries = Vec::new();
            let mut offset = 0;
            for paragraph in old.iter().take(old.len().saturating_sub(1)) {
                offset += paragraph.text.len();
                boundaries.push(offset);
                offset += 1;
            }
            // Unchanged newline characters keep their original distinction:
            // paragraph separators split the model; soft breaks stay inside it.
            let old_position = |position: usize| {
                if position < prefix {
                    Some(position)
                } else if position >= text.len() - suffix {
                    Some(previous.len() - (text.len() - position))
                } else {
                    None
                }
            };
            let mut paragraphs = Vec::new();
            let mut start = 0;
            let mut style_index = 0;
            let mut used_page_breaks = BTreeSet::new();
            for (position, ch) in text
                .char_indices()
                .chain(std::iter::once((text.len(), '\n')))
            {
                if ch != '\n'
                    || (position < text.len()
                        && old_position(position).map_or(soft_break, |old| {
                            boundaries.binary_search(&old).is_err()
                        }))
                {
                    continue;
                }
                paragraphs.push(Paragraph {
                    format: old
                        .get(style_index)
                        .map(|p| p.format.clone())
                        .unwrap_or_default(),
                    page_break_before: old.get(style_index).is_some_and(|p| p.page_break_before)
                        && used_page_breaks.insert(style_index),
                    text: text[start..position].into(),
                    style: old
                        .get(style_index)
                        .or_else(|| old.last())
                        .map(|p| p.style.clone())
                        .unwrap_or_default(),
                });
                start = position + 1;
                if let Some(old) = old_position(start.min(text.len())) {
                    style_index = boundaries.partition_point(|boundary| *boundary < old);
                } else if let Some(old) = old_position(position) {
                    style_index = boundaries.partition_point(|boundary| *boundary <= old);
                }
            }
            *p = paragraphs;
            self.dirty = true;
            return crate::formats::docx_text_edit::synchronize_edit(self, &old, edit);
        }
        false
    }
    pub fn recalculate(&mut self) {
        self.recalculate_with_chart_inputs(None);
    }

    pub(crate) fn chart_input_bindings(
        &mut self,
        owner: usize,
        input: &[String],
    ) -> BTreeMap<String, crate::chart_names::Value> {
        if !input
            .iter()
            .any(|formula| crate::chart_names::candidate(formula).is_some())
        {
            return BTreeMap::new();
        }
        self.recalculate_with_chart_inputs(Some((owner, input)))
    }

    fn recalculate_with_chart_inputs(
        &mut self,
        input: Option<(usize, &[String])>,
    ) -> BTreeMap<String, crate::chart_names::Value> {
        let aliases = [
            self.title.clone(),
            self.path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ];
        let Content::Sheets(sheets) = &mut self.content else {
            return BTreeMap::new();
        };
        // Input validation shares the calculator but must not change document
        // caches, warnings, or volatile cell results before an edit is accepted.
        let normal_font = input
            .is_none()
            .then(|| std::sync::Arc::new(self.workbook_normal_font.clone().unwrap_or_default()));
        for sheet in sheets.iter_mut().filter(|_| input.is_none()) {
            sheet.date_system = self.date_system;
            sheet.formula_links.clear();
            sheet.normal_font.clone_from(&normal_font);
            sheet.filtered_print_rows.clear();
            sheet.saved_filter_bodies.clear();
            if !sheet.pivot_missing_cells.is_empty() {
                sheet.pivot_missing_cells = Default::default();
            }
            sheet.row_style_cells = sheet
                .row_styles
                .iter()
                .map(|(r, s)| {
                    (
                        *r,
                        Cell {
                            style: s.clone(),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            sheet.column_style_cells = sheet
                .column_styles
                .iter()
                .map(|(c, s)| {
                    (
                        *c,
                        Cell {
                            style: s.clone(),
                            ..Default::default()
                        },
                    )
                })
                .collect();
        }
        let Ok(mut calc) = ironcalc_base::Model::new_empty("Wxele", "en", "System", "en")
        else {
            return BTreeMap::new();
        };
        for _ in 1..sheets.len() {
            calc.new_sheet();
        }
        for i in 0..sheets.len() {
            let _ = calc.rename_sheet_by_index(i as u32, &format!("wxele_temp_{}", i));
        }
        for (i, sheet) in sheets.iter().enumerate() {
            let _ = calc.rename_sheet_by_index(i as u32, &sheet.name);
        }
        if self.package.is_none() && !self.xls_defined_names.is_empty() {
            calc.workbook.defined_names = self
                .xls_defined_names
                .iter()
                .filter_map(|name| {
                    Some(ironcalc_base::types::DefinedName {
                        name: name.name.clone(),
                        formula: name.formula.as_ref()?.clone(),
                        sheet_id: match name.scope {
                            Some(index) => Some(calc.workbook.worksheets.get(index)?.sheet_id),
                            None => None,
                        },
                    })
                })
                .collect();
            let Ok(model) = ironcalc_base::Model::from_workbook(calc.workbook, "en") else {
                return BTreeMap::new();
            };
            calc = model;
        }
        let empty = crate::formats::Package::default();
        if let Some(package) = self.package.as_deref().or_else(|| {
            sheets.iter().any(|sheet| sheet.pending_auto_filter.is_some()).then_some(&empty)
        }) {
            let (tables, mut filtered_rows, bodies) = crate::formats::pivot_cache::calculation_tables(
                package,
                &self.pivot_record_edits,
                sheets,
            );
            let names =
                crate::formats::xlsx::calculation_defined_names(package, &calc.workbook.worksheets);
            if !tables.is_empty() || !names.is_empty() {
                calc.workbook.tables = tables;
                calc.workbook.defined_names = names;
                let Ok(model) = ironcalc_base::Model::from_workbook(calc.workbook, "en") else {
                    return BTreeMap::new();
                };
                calc = model;
            }
            // The imported cache describes the previous save, not this new filter.
            for (index, sheet) in sheets.iter().enumerate() {
                if !sheet.clear_saved_filter {
                    for row in sheet.pending_filter_rows.intersection(&sheet.hidden_rows) {
                        filtered_rows.insert((index as u32, *row as i32), true);
                    }
                }
            }
            for (&(sheet, row), &excluded) in &filtered_rows {
                if input.is_none()
                    && excluded
                    && let Some(sheet) = sheets.get_mut(sheet as usize)
                {
                    sheet.filtered_print_rows.insert(row as u32);
                }
            }
            if input.is_none() {
                for (index, body) in bodies {
                    sheets[index].saved_filter_bodies.push(body);
                }
            }
            calc.set_subtotal_filtered_rows(filtered_rows);
        }
        calc.set_workbook_aliases(&aliases);
        let is_1904 = self.date_system == crate::date_format::DateSystem::Excel1904;
        calc.set_date_system_1904(is_1904);
        let mut phonetics = std::collections::HashMap::new();
        let mut hidden_formulas = std::collections::HashSet::new();
        let mut links = crate::formats::xlsx::external::OfflineLinks::default();
        let mut remaining_array_cells = crate::sheet_clipboard::MAX_CELLS;
        let mut live_groups = 0usize;
        let mut array_cells = vec![BTreeSet::new(); sheets.len()];
        let mut future_cached = 0usize;
        let mut future_missing = 0usize;
        let mut external_cached = 0usize;
        let mut external_missing = 0usize;
        calc.set_text_number_formatter(if is_1904 {
            crate::number_format::date_for_text_1904
        } else {
            crate::number_format::date_for_text
        });
        for (i, sheet) in sheets.iter().enumerate() {
            calc.workbook.worksheets[i].merged_cells = sheet.merges.iter()
                .filter_map(|reference| range(reference))
                .map(|(a, b, z, d)| ironcalc_base::types::MergedCell {
                    row: a as i32, column: b as i32,
                    height: (z - a + 1) as i32, width: (d - b + 1) as i32,
                }).collect();
            if !sheet.hidden_rows.is_empty()
                || sheet.default_rows_hidden
                || sheet.heights.values().any(|&height| height == 0.)
            {
                let rows = sheet
                    .cells
                    .keys()
                    .filter_map(|address| parse_address(address))
                    .map(|(row, _)| row)
                    .filter(|&row| sheet.row_hidden(row))
                    .collect::<std::collections::BTreeSet<_>>();
                calc.workbook.worksheets[i]
                    .rows
                    .extend(rows.into_iter().map(|row| ironcalc_base::types::Row {
                        r: row as i32,
                        height: f64::from(sheet.default_row_height)
                            / ironcalc_base::ROW_HEIGHT_FACTOR,
                        custom_format: false,
                        custom_height: false,
                        s: 0,
                        hidden: true,
                    }));
            }
            for (addr, cell) in &sheet.cells {
                if let Some((r, c)) = parse_address(addr) {
                    if cell.style.formula_hidden && sheet.cells_protected() {
                        hidden_formulas.insert(ironcalc_base::expressions::types::CellReferenceIndex {
                            sheet: i as u32, row: r as i32, column: c as i32,
                        });
                    }
                    let resolved;
                    let mut value = cell.input.as_str();
                    let result_anchor = sheet.result_ranges.get(addr)
                        .is_some_and(|&(a, b, z, d)| a != z || b != d || !value.starts_with('='));
                    if cell.original_input.as_deref() == Some(value)
                        && cell.source_sheet_part.is_none()
                        && (result_anchor || crate::formats::xlsx::needs_saved_result(value))
                        && let Some(saved) = cell.source_address.as_ref()
                            .and_then(|source| sheet.saved_formula_filter_values.get(source))
                    {
                        // Only typed literals may enter the evaluator as cached results.
                        match saved.as_deref() {
                            Some(v) if v.starts_with('\'') || matches!(v, "TRUE" | "FALSE")
                                || v.starts_with('#') || v.parse::<f64>().is_ok_and(f64::is_finite) => {
                                if !result_anchor {
                                    future_cached += 1;
                                }
                                value = v;
                            }
                            _ if !result_anchor => future_missing += 1,
                            _ => {}
                        }
                    } else if cell.original_input.as_deref() == Some(value)
                        && cell.source_sheet_part.is_none()
                        && value.strip_prefix('=').and_then(crate::formats::xlsx::external_cell_operand).is_some()
                        && let Some(saved) = cell.source_address.as_ref()
                            .and_then(|source| sheet.saved_formula_filter_values.get(source))
                    {
                        // Never interpret a cached string as a formula or open the linked file.
                        value = match saved.as_deref() {
                            Some(v) if v.starts_with('\'') || matches!(v, "TRUE" | "FALSE")
                                || v.starts_with('#') || v.parse::<f64>().is_ok_and(f64::is_finite) => {
                                external_cached += 1;
                                v
                            }
                            _ => {
                                external_missing += 1;
                                "#REF!"
                            }
                        };
                    } else if let Some(package) = self.package.as_deref()
                        && let Some((formula, missing)) = links.substitute(package, value)
                    {
                        if missing {
                            external_missing += 1;
                        } else {
                            external_cached += 1;
                        }
                        resolved = formula;
                        value = &resolved;
                    }
                    let _ = calc.set_user_input(i as u32, r as i32, c as i32, value.to_owned());
                    if let Some(reading) = cell.phonetic_value() {
                        phonetics.insert(
                            ironcalc_base::expressions::types::CellReferenceIndex {
                                sheet: i as u32,
                                row: r as i32,
                                column: c as i32,
                            },
                            reading,
                        );
                    }
                }
            }
            // Install CSE formulas after their cached children, so saved results
            // never block the array. Leave data tables and dynamic ranges intact.
            for anchor in &sheet.fixed_arrays {
                let Some(&(a, b, z, d)) = sheet.result_ranges.get(anchor) else { continue };
                let Some(master) = sheet.cells.get(anchor) else { continue };
                let formula = &master.input;
                if a == 0 || b == 0 || z < a || d < b || z > 1_048_576 || d > 16_384
                    || parse_address(anchor) != Some((a, b))
                    || !formula.starts_with('=') || formula.contains('[')
                    || crate::formats::xlsx::needs_saved_result(formula)
                    || master.original_input.as_ref() != Some(formula)
                {
                    continue;
                }
                let count = u64::from(z - a + 1) * u64::from(d - b + 1);
                if count > remaining_array_cells {
                    continue;
                }
                remaining_array_cells -= count;
                let untouched = (a..=z).all(|r| (b..=d).all(|c| {
                    let key = address(r, c);
                    !array_cells[i].contains(&key)
                        && (key == *anchor || !sheet.result_ranges.contains_key(&key))
                        && sheet.cells.get(&key).is_none_or(|cell| {
                            cell.source_sheet_part.is_none()
                                && cell.original_input.as_deref().unwrap_or("") == cell.input
                                && (key == *anchor || !cell.input.starts_with('='))
                        })
                }));
                if untouched && calc.set_user_array_formula(
                    i as u32, a as i32, b as i32, (d-b+1) as i32, (z-a+1) as i32, formula,
                ).is_ok() {
                    live_groups += 1;
                    for r in a..=z {
                        for c in b..=d {
                            array_cells[i].insert(address(r, c));
                        }
                    }
                }
            }
        }
        if input.is_none() {
            self.warnings.retain(|w| !w.starts_with("配列数式・データテーブル: "));
            let groups: usize = sheets.iter().map(|s| s.result_ranges.len()).sum();
            if groups > live_groups {
                let saved = groups - live_groups;
                self.warnings.push(format!(
                    "配列数式・データテーブル: {live_groups} 範囲を再計算、残り {saved} 範囲は保存値に依存します。Excel で再計算してください。"
                ));
            }
            self.warnings.retain(|w| !w.starts_with("未対応の関数: "));
            if future_cached + future_missing > 0 {
                self.warnings.push(format!(
                    "未対応の関数: 保存値を使用 {future_cached} 件、値なし {future_missing} 件。参照先の変更は保存値に反映されません。Excel で再計算してください。"
                ));
            }
            self.warnings.retain(|w| !w.starts_with("外部ブック参照: "));
            if external_cached + external_missing > 0 {
                self.warnings.push(format!(
                    "外部ブック参照: リンク先は更新していません。保存済みの値を使用 {external_cached} 件、値なし {external_missing} 件（#REF!）"
                ));
            }
        }
        calc.set_hidden_formulas(hidden_formulas);
        calc.set_phonetic_text(phonetics);
        calc.evaluate();
        if let Some((owner, formulas)) = input {
            return crate::chart_names::resolve_inputs(
                sheets,
                &mut calc,
                &aliases,
                self.package.as_deref(),
                owner,
                formulas,
            );
        }
        for (i, sheet) in sheets.iter_mut().enumerate() {
            if let Ok(links) = calc.get_links_list(i as u32) {
                for entry in links {
                    if entry.dynamic
                        && let ironcalc_base::types::Link::Internal { location, .. } = entry.link
                    {
                        sheet.formula_links.insert((entry.row as u32, entry.column as u32), location);
                    }
                }
            }
            // The calculation engine owns spill placement and collision checks.
            // Keep follower inputs empty so editing the source can resize the result.
            let previous_spills = std::mem::take(&mut sheet.spill_ranges);
            let worksheet = &calc.workbook.worksheets[i];
            for (addr, master) in &sheet.cells {
                if !master.input.starts_with('=') || sheet.result_ranges.contains_key(addr) {
                    continue;
                }
                let Some((a, b)) = parse_address(addr) else { continue };
                let Some(raw) = worksheet.cell(a as i32, b as i32) else { continue };
                let ironcalc_base::types::Cell::ArrayFormula {
                    kind: ironcalc_base::types::ArrayKind::Dynamic, r: (w, h), ..
                } = &*raw else {
                    // Excel can mark even a scalar formula as a dynamic array.
                    // Retain its metadata until the user replaces the formula.
                    if previous_spills.contains_key(addr)
                        && master.original_input.as_deref() == Some(master.input.as_str())
                    {
                        sheet.spill_ranges.insert(addr.clone(), (a, b, a, b));
                    }
                    continue;
                };
                if *w <= 0 || *h <= 0 || (*w == 1 && *h == 1 && !previous_spills.contains_key(addr)) {
                    continue;
                }
                let area = (a, b, a + *h as u32 - 1, b + *w as u32 - 1);
                sheet.spill_ranges.insert(addr.clone(), area);
            }
            let mut spill_cells = BTreeSet::new();
            for &(a, b, z, d) in sheet.spill_ranges.values() {
                for row in a..=z {
                    for col in b..=d {
                        let key = address(row, col);
                        spill_cells.insert(key.clone());
                        array_cells[i].insert(key);
                    }
                }
            }
            for addr in &array_cells[i] {
                if !sheet.cells.contains_key(addr) && let Some((r, c)) = parse_address(addr) {
                    sheet.ensure_cell(r, c);
                }
            }
            sheet.calculated_array_cells = std::mem::take(&mut array_cells[i]);
            for (addr, cell) in &mut sheet.cells {
                if let Some((r, c)) = parse_address(addr) {
                    cell.value = match calc.get_cell_value_by_index(i as u32, r as i32, c as i32) {
                        Ok(ironcalc_base::cell::CellValue::Number(n)) => {
                            if n.abs() >= 1e15 || (n != 0. && n.abs() < 1e-9) {
                                format!("{n:e}")
                            } else {
                                n.to_string()
                            }
                        }
                        Ok(ironcalc_base::cell::CellValue::String(s)) => s,
                        Ok(ironcalc_base::cell::CellValue::Boolean(v)) => {
                            if v { "TRUE" } else { "FALSE" }.into()
                        }
                        Ok(ironcalc_base::cell::CellValue::None) => String::new(),
                        Err(_) => cell.input.clone(),
                    };
                    // IronCalc's TYPE-compatible API reports absent cells as
                    // numbers. Keep our explicit blank marker for display and
                    // overflow, distinct from a stored empty text value.
                    let calculated = sheet.calculated_array_cells.contains(addr);
                    cell.value_type = if cell.input.is_empty() && !calculated {
                        0
                    } else {
                        calc.get_cell_type(i as u32, r as i32, c as i32)
                            .map(|t| t as u8)
                            .unwrap_or(0)
                    };
                    if calculated && !sheet.fixed_arrays.contains(addr) && !spill_cells.contains(addr) {
                        // Followers expose their latest typed result to the formula
                        // bar and clipboard. The protected anchor owns the formula.
                        cell.input = if cell.value_type == 2 && Cell::needs_text_prefix(&cell.value) {
                            format!("'{}", cell.value)
                        } else {
                            cell.value.clone()
                        };
                        cell.original_input = Some(cell.input.clone());
                        cell.source_address.get_or_insert_with(|| addr.clone());
                    }
                    cell.display = if cell.value_type == 1 {
                        crate::number_format::numeric_in(
                            &cell.value,
                            &cell.style.number_format,
                            self.date_system,
                        )
                    } else if cell.value_type == 2 {
                        crate::number_format::text(&cell.value, &cell.style.number_format)
                    } else {
                        cell.value.clone()
                    };
                    cell.display_color = crate::number_format::color(
                        &cell.value,
                        cell.value_type,
                        &cell.style.number_format,
                        &self.indexed_colors,
                    );
                }
            }
        }
        self.warnings
            .retain(|w| !w.starts_with("条件付き書式の評価: "));
        let pivot_styles = self
            .package
            .as_deref()
            .map_or_else(BTreeMap::new, |package| {
                crate::formats::pivot_cache::display_styles(
                    package,
                    &self.pivot_record_edits,
                    sheets,
                )
            });
        self.warnings.extend(
            crate::conditional::evaluate_with_pivot_styles(
                sheets,
                &mut calc,
                &self.indexed_colors,
                pivot_styles,
            )
            .into_iter()
            .map(|w| format!("条件付き書式の評価: {w}")),
        );
        if let Some(package) = self.package.as_deref() {
            crate::formats::pivot_cache::apply_display_captions(
                package,
                &self.pivot_record_edits,
                sheets,
            );
        }
        self.warnings
            .retain(|warning| !warning.starts_with("グラフの名前参照: "));
        self.warnings.extend(crate::chart_names::resolve(
            sheets,
            &mut calc,
            &aliases,
            self.package.as_deref(),
        ));
        BTreeMap::new()
    }
}
pub(crate) fn default_row_height() -> f32 {
    20.
}
pub(crate) fn default_column_width() -> f32 {
    64.
}
fn general_format() -> String {
    "General".into()
}
pub(crate) fn format_scientific(number: f64, precision: usize) -> String {
    let scientific = format!("{number:.precision$E}");
    let (mantissa, exponent) = scientific.split_once('E').unwrap();
    let mantissa = if mantissa.contains('.') {
        mantissa.trim_end_matches('0').trim_end_matches('.')
    } else {
        mantissa
    };
    let exponent = exponent.parse::<i32>().unwrap_or(0);
    format!("{mantissa}E{exponent:+03}")
}
pub fn format_number(raw: &str, format: &str) -> String {
    crate::number_format::numeric(raw, format)
}
pub(crate) fn format_number_single(raw: &str, format: &str, digit_padding: char) -> String {
    let Ok(mut number) = raw.parse::<f64>() else {
        return raw.into();
    };
    if !number.is_finite() {
        return raw.into();
    }
    if format.eq_ignore_ascii_case("General") {
        if number.abs() >= 1e11 || (number != 0. && number.abs() < 1e-9) {
            return format_scientific(number, 9);
        }
        return raw.into();
    }
    if format == "@" {
        return raw.into();
    }
    let mut parser = ironcalc_base::formatter::parser::Parser::new(format);
    parser.parse();
    if matches!(
        parser.parts.as_slice(),
        [ironcalc_base::formatter::parser::ParsePart::Number(_)]
    ) && let Ok(locale) = ironcalc_base::locale::get_locale("en")
    {
        let part = match &parser.parts[0] {
            ironcalc_base::formatter::parser::ParsePart::Number(p) => p,
            _ => unreachable!(),
        };
        let scale_exponent = 2 * part.percent - 3 * part.comma;
        let rate = 10.0_f64.powi(scale_exponent);
        let scaled = number * rate;
        if !scaled.is_finite() {
            return "####".into();
        }
        let places = if part.is_scientific && scaled != 0. {
            part.precision - scaled.abs().log10().floor() as i32
        } else {
            part.precision
        };
        let adjusted = crate::number_format::round_display(number, places + scale_exponent);
        if !adjusted.is_finite() {
            return "####".into();
        }
        let result = ironcalc_base::formatter::format::format_number_with_digit_padding(
            adjusted,
            format,
            locale,
            digit_padding,
        );
        if result.error.is_none() {
            return result.text;
        }
    }
    let percent = format.contains('%');
    if percent {
        number *= 100.
    }
    let decimals = format
        .split('.')
        .nth(1)
        .map(|s| {
            s.chars()
                .take_while(|c| *c == '0' || *c == '#')
                .count()
                .min(12)
        })
        .unwrap_or(0);
    if !format.contains('0') && !format.contains('#') {
        return raw.into();
    }
    let result = format!("{number:.decimals$}");
    let result = if format.contains(',') {
        let (mut integer, fraction) = result
            .split_once('.')
            .map(|(a, b)| (a.to_string(), format!(".{b}")))
            .unwrap_or_else(|| (result.clone(), String::new()));
        let negative = integer.starts_with('-');
        if negative {
            integer.remove(0);
        }
        let mut grouped = String::new();
        for (i, c) in integer.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                grouped.push(',')
            }
            grouped.push(c)
        }
        format!(
            "{}{}{}",
            if negative { "-" } else { "" },
            grouped.chars().rev().collect::<String>(),
            fraction
        )
    } else {
        result
    };
    format!("{result}{}", if percent { "%" } else { "" })
}
pub fn address(row: u32, mut col: u32) -> String {
    let mut s = String::new();
    while col > 0 {
        col -= 1;
        s.insert(0, (b'A' + (col % 26) as u8) as char);
        col /= 26;
    }
    format!("{s}{row}")
}
pub(crate) fn column_heading(column: u32, r1c1: bool) -> String {
    if r1c1 {
        return column.to_string();
    }
    let mut label = address(1, column);
    label.pop();
    label
}
pub fn parse_address(s: &str) -> Option<(u32, u32)> {
    let s = s.replace('$', "");
    let pos = s.find(|c: char| c.is_ascii_digit())?;
    let (mut col, letters) = (0u32, &s[..pos]);
    if letters.is_empty() {
        return None;
    }
    for b in letters.bytes() {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        col = col
            .checked_mul(26)?
            .checked_add((b.to_ascii_uppercase() - b'A' + 1) as u32)?;
    }
    let row = s[pos..].parse::<u32>().ok()?;
    if row == 0 || row > 1_048_576 || col > 16_384 {
        return None;
    }
    Some((row, col))
}
pub fn range(s: &str) -> Option<(u32, u32, u32, u32)> {
    let s = s.trim();
    let mut p = s.split(':');
    let a = parse_address(p.next()?)?;
    let b = parse_address(p.next().unwrap_or(s))?;
    if p.next().is_some() {
        return None;
    }
    Some((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)))
}

pub(crate) fn split_sheet_reference(value: &str) -> Option<(String, &str)> {
    let (sheet, reference) = value.rsplit_once('!')?;
    let sheet = sheet
        .strip_prefix('\'')
        .and_then(|name| name.strip_suffix('\''))
        .unwrap_or(sheet)
        .replace("''", "'");
    Some((sheet, reference))
}

pub type PrintArea = (u32, u32, u32, u32);

pub(crate) fn grid_rect(start: (u32, u32), end: (u32, u32)) -> PrintArea {
    (
        start.0.min(end.0),
        start.1.min(end.1),
        start.0.max(end.0),
        start.1.max(end.1),
    )
}

pub(crate) fn expand_grid_selection(
    sheet: &Sheet,
    mut area: PrintArea,
    limits: (u32, u32),
) -> PrintArea {
    // Whole-row and whole-column heading selections retain their axis.
    if (area.0 == 1 && area.2 == limits.0) || (area.1 == 1 && area.3 == limits.1) {
        return area;
    }
    let mut merges: Vec<_> = sheet
        .merges
        .iter()
        .filter_map(|value| range(value))
        .filter(|&(top, left, bottom, right)| {
            bottom <= limits.0
                && right <= limits.1
                && !(top >= area.0 && left >= area.1 && bottom <= area.2 && right <= area.3)
        })
        .collect();
    loop {
        let previous = area;
        merges.retain(|&(top, left, bottom, right)| {
            if top > area.2 || bottom < area.0 || left > area.3 || right < area.1 {
                return true;
            }
            area = (
                top.min(area.0),
                left.min(area.1),
                bottom.max(area.2),
                right.max(area.3),
            );
            // Expansion is monotonic, so a captured merge cannot grow it again.
            false
        });
        if area == previous {
            return area;
        }
    }
}

pub(crate) fn opposite_selection_corner(
    active: (u32, u32),
    (top, left, bottom, right): PrintArea,
) -> Option<(u32, u32)> {
    let opposite = |value, first, last| {
        if value == first {
            Some(last)
        } else if value == last {
            Some(first)
        } else {
            None
        }
    };
    let end = (
        opposite(active.0, top, bottom)?,
        opposite(active.1, left, right)?,
    );
    (end != active).then_some(end)
}

pub(crate) fn grid_selection_endpoint(
    sheet: &Sheet,
    active: (u32, u32),
    area @ (top, left, bottom, right): PrintArea,
    limits: (u32, u32),
) -> Option<(u32, u32)> {
    if !(top..=bottom).contains(&active.0) || !(left..=right).contains(&active.1) {
        return None;
    }
    if top < bottom && left < right && !sheet.merges.is_empty() {
        // File formats store the expanded rectangle. Recover a single-axis
        // endpoint when that is the only direction that reproduces it.
        let mut aligned = [
            (active.0, left),
            (active.0, right),
            (top, active.1),
            (bottom, active.1),
        ]
        .into_iter()
        .filter(|&end| end != active)
        .filter(|&end| expand_grid_selection(sheet, grid_rect(active, end), limits) == area);
        if let Some(end) = aligned.next()
            && aligned.next().is_none()
        {
            return Some(end);
        }
    }
    opposite_selection_corner(active, area).or_else(|| {
        [(top, left), (top, right), (bottom, left), (bottom, right)]
            .into_iter()
            .filter(|&end| end != active)
            .find(|&end| expand_grid_selection(sheet, grid_rect(active, end), limits) == area)
    })
}

#[test]
fn grid_selection_recovers_an_unambiguous_axis_through_a_merge() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.merges.push("C6:D7".into());
    for (active, area, end) in [
        ((7, 2), (6, 2, 7, 4), (7, 4)),
        ((5, 4), (5, 3, 7, 4), (7, 4)),
        ((5, 2), (5, 2, 7, 4), (7, 4)),
        // Both directions can cover the merge starting from its anchor.
        ((6, 3), (6, 3, 7, 4), (7, 4)),
    ] {
        assert_eq!(
            grid_selection_endpoint(&sheet, active, area, (65_536, 256)),
            Some(end),
        );
    }
}

pub(crate) fn conditional_range_anchor(
    areas: impl IntoIterator<Item = PrintArea>,
) -> Option<(u32, u32)> {
    areas
        .into_iter()
        .map(|(row, col, _, _)| (row, col))
        .reduce(|(row, col), (next_row, next_col)| (row.min(next_row), col.min(next_col)))
}

pub(crate) fn subtract_print_area(
    (a, b, z, d): PrintArea,
    (e, f, y, h): PrintArea,
    remaining: &mut Vec<PrintArea>,
) {
    let (top, left, bottom, right) = (a.max(e), b.max(f), z.min(y), d.min(h));
    if top > bottom || left > right {
        remaining.push((a, b, z, d));
        return;
    }
    if a < top {
        remaining.push((a, b, top - 1, d));
    }
    if b < left {
        remaining.push((top, b, bottom, left - 1));
    }
    if right < d {
        remaining.push((top, right + 1, bottom, d));
    }
    if bottom < z {
        remaining.push((bottom + 1, b, z, d));
    }
}

pub(crate) fn uncovered_print_areas(area: PrintArea, previous: &[PrintArea]) -> Vec<PrintArea> {
    let mut remaining = vec![area];
    let mut uncovered = Vec::new();
    for &previous in previous {
        for area in remaining.drain(..) {
            subtract_print_area(area, previous, &mut uncovered);
        }
        std::mem::swap(&mut remaining, &mut uncovered);
        if remaining.is_empty() {
            break;
        }
    }
    remaining
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintRegion {
    Cells(PrintArea),
    Rows(u32, u32),
    Columns(u32, u32),
}

impl PrintRegion {
    pub(crate) fn selection_bounds(reference: &str, limits: (u32, u32)) -> Option<PrintArea> {
        range(reference)
            .or_else(|| Self::whole_dimension_range(reference).map(|region| region.bounds(limits)))
    }

    pub(crate) fn from_selection(area: PrintArea, (rows, columns): (u32, u32)) -> Self {
        let (top, left, bottom, right) = area;
        if top == 1 && bottom == rows && (1..=right).contains(&left) && right <= columns {
            Self::Columns(left, right)
        } else if left == 1 && right == columns && (1..=bottom).contains(&top) && bottom <= rows {
            Self::Rows(top, bottom)
        } else {
            Self::Cells(area)
        }
    }

    pub(crate) fn whole_dimension_range(reference: &str) -> Option<Self> {
        let (a, b) = reference.split_once(':')?;
        let a = a.trim_start_matches('$');
        let b = b.trim_start_matches('$');
        if [a, b].iter().all(|s| s.bytes().all(|c| c.is_ascii_digit())) {
            let a = a.parse::<u32>().ok()?;
            let b = b.parse::<u32>().ok()?;
            return (a.min(b) > 0 && a.max(b) <= 1_048_576)
                .then_some(Self::Rows(a.min(b), a.max(b)));
        }
        let col = |s: &str| {
            if !s.bytes().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            parse_address(&format!("{s}1")).map(|(_, c)| c)
        };
        let (a, b) = (col(a)?, col(b)?);
        Some(Self::Columns(a.min(b), a.max(b)))
    }

    pub fn bounds(self, (last_row, last_column): (u32, u32)) -> PrintArea {
        match self {
            Self::Cells(area) => area,
            Self::Rows(first, last) => (first, 1, last, last_column),
            Self::Columns(first, last) => (1, first, last_row, last),
        }
    }

    pub fn reference(self, absolute: bool) -> String {
        let mark = if absolute { "$" } else { "" };
        let column = |c| column_heading(c, false);
        match self {
            Self::Cells((a, b, z, d)) => {
                format!("{mark}{}{mark}{a}:{mark}{}{mark}{z}", column(b), column(d))
            }
            Self::Rows(a, z) => format!("{mark}{a}:{mark}{z}"),
            Self::Columns(b, d) => format!("{mark}{}:{mark}{}", column(b), column(d)),
        }
    }
}

/// An empty list means the used sheet extent. Whole axes are bounded at layout time.
pub fn print_areas(value: &str) -> crate::Result<Vec<PrintRegion>> {
    parse_print_areas(value, print_cell_count)
}

pub(crate) fn sheet_print_areas(value: &str, sheet: &Sheet) -> crate::Result<Vec<PrintRegion>> {
    parse_print_areas(value, |area| sheet.print_cell_count(area))
}

fn parse_print_areas(
    value: &str,
    count_cells: impl Fn(PrintArea) -> u64,
) -> crate::Result<Vec<PrintRegion>> {
    if value.trim().is_empty() {
        return Ok(vec![]);
    }
    let mut areas = Vec::new();
    let mut cells = 0_u64;
    for part in value.split(',') {
        if areas.len() >= 128 {
            return Err("印刷範囲は128領域までです".into());
        }
        let part = part.trim();
        let area = if let Some(area) = range(part) {
            cells += count_cells(area);
            Some(PrintRegion::Cells(area))
        } else {
            PrintRegion::whole_dimension_range(part)
        };
        if cells > 1_000_000 {
            return Err("印刷範囲が大きすぎます（合計100万セルまで）".into());
        }
        areas.push(area.ok_or("印刷範囲は A1:F20、A:C、または 1:3 の形式で指定してください")?);
    }
    Ok(areas)
}

pub(crate) fn print_cell_count((a, b, z, d): PrintArea) -> u64 {
    u64::from(z - a + 1) * u64::from(d - b + 1)
}

impl Sheet {
    pub(crate) fn print_cell_count(&self, (top, left, bottom, right): PrintArea) -> u64 {
        self.print_row_count(top, bottom) as u64 * self.print_column_count(left, right) as u64
    }

    pub(crate) fn print_column_count(&self, left: u32, right: u32) -> usize {
        if left > right {
            return 0;
        }
        let widths = self.widths.range(left..=right);
        if self.default_column_width <= 0. || self.default_column_width.is_nan() {
            return widths
                .filter(|&(column, &width)| width > 0. && !self.hidden_columns.contains(column))
                .count();
        }
        let hidden = self.hidden_columns.range(left..=right).count();
        let zero_width = widths
            .filter(|&(column, &width)| {
                (width <= 0. || width.is_nan()) && !self.hidden_columns.contains(column)
            })
            .count();
        (right - left + 1) as usize - hidden - zero_width
    }

    pub(crate) fn print_row_count(&self, top: u32, bottom: u32) -> usize {
        let heights = self.heights.range(top..=bottom);
        if self.default_rows_hidden
            || self.default_row_height <= 0.
            || self.default_row_height.is_nan()
        {
            heights
                .filter(|&(row, &height)| height > 0. && !self.hidden_rows.contains(row))
                .count()
        } else {
            let hidden = self.hidden_rows.range(top..=bottom).count();
            let zero_height = heights
                .filter(|&(row, &height)| {
                    (height <= 0. || height.is_nan()) && !self.hidden_rows.contains(row)
                })
                .count();
            (bottom - top + 1) as usize - hidden - zero_height
        }
    }
}

#[test]
fn print_cell_count_matches_visible_dimensions_with_sparse_overrides() {
    let mut sheet = Sheet::new("印刷");
    sheet
        .widths
        .extend([(2, 0.), (3, f32::NAN), (4, 20.), (5, 0.)]);
    sheet
        .heights
        .extend([(2, 0.), (3, f32::NAN), (4, 20.), (5, 0.)]);
    sheet.hidden_columns.insert(5);
    sheet.hidden_rows.insert(5);
    assert_eq!(sheet.print_cell_count((1, 1, 6, 6)), 9);
    sheet.default_column_width = 0.;
    sheet.default_row_height = 0.;
    assert_eq!(sheet.print_cell_count((1, 1, 6, 6)), 1);
    sheet.default_column_width = f32::NAN;
    sheet.default_row_height = f32::NAN;
    assert_eq!(sheet.print_cell_count((1, 1, 6, 6)), 1);
    assert_eq!(sheet.row_span_height_precise(1, 7), 20.);
    assert_eq!(sheet.column_span_width_precise(1, 7), 20.);
}

#[test]
fn named_expression_aliases_have_reference_semantics() {
    use ironcalc_base::{
        Model,
        expressions::{
            parser::new_parser_english, types::CellReferenceRC, utils::is_absolute_name_expression,
        },
        types::DefinedName,
    };
    let definitions = vec![
        ("基準".into(), None, "'Sheet1'!$A$1:$A$2".into()),
        ("別名".into(), None, "基準".into()),
        ("集計".into(), None, "SUM(別名)+1".into()),
    ];
    let mut parser = new_parser_english(
        vec!["Sheet1".into()],
        definitions.clone(),
        Default::default(),
    );
    let node = parser.parse(
        "SUM(別名)+1",
        &CellReferenceRC {
            sheet: "Sheet1".into(),
            row: 1,
            column: 1,
        },
    );
    assert!(is_absolute_name_expression(&node), "{node:?}");
    let mut model = Model::new_empty("Names", "en", "System", "en").unwrap();
    model.workbook.defined_names = definitions
        .into_iter()
        .map(|(name, _, formula)| DefinedName {
            name,
            formula,
            sheet_id: None,
        })
        .collect();
    let mut model = Model::from_workbook(model.workbook, "en").unwrap();
    model.set_user_input(0, 1, 1, "10".into()).unwrap();
    model.set_user_input(0, 2, 1, "20".into()).unwrap();
    model.set_user_input(0, 1, 2, "=集計".into()).unwrap();
    model.set_user_input(0, 2, 2, "=SUM(別名)".into()).unwrap();
    model.evaluate();
    assert_eq!(
        model.get_formatted_cell_value(0, 2, 2).unwrap(),
        "30",
        "{node:?}"
    );
    assert_eq!(
        model.get_formatted_cell_value(0, 1, 2).unwrap(),
        "31",
        "{node:?}"
    );
}
