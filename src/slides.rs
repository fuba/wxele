//! Presentation canvas dimensions are exact EMU values, independent of paper.
use crate::Result;
use serde::{Deserialize, Serialize};

pub(crate) const SPEAKER_NOTES_FALLBACK_POINTS: u16 = 12;

pub(crate) fn default_text_bounds(width: f64, height: f64, title: bool) -> [f64; 4] {
    let y = height * if title { 28.8 / 405. } else { 115.2 / 405. };
    let box_height = if title {
        height * 0.18
    } else {
        height * 0.95 - y
    };
    [width * 0.05, y, width * 0.9, box_height]
}

pub(crate) fn legacy_default_text_anchor(width: u32, height: u32, title: bool) -> [i32; 4] {
    let [x, y, w, h] = default_text_bounds(f64::from(width), f64::from(height), title);
    let [left, top, right, bottom] = [x, y, x + w, y + h].map(|value| value.round() as i32);
    [left, top, right - left, bottom - top]
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Handout {
    #[default]
    Single,
    Two,
    ThreeWithNotes,
    Four,
    Six,
    Nine,
    SpeakerNotes,
    OnePerPage,
    Outline,
}

impl Handout {
    pub(crate) fn supports_order(self) -> bool {
        matches!(self, Self::Four | Self::Six | Self::Nine)
    }

    pub const ALL: [Self; 9] = [
        Self::Single,
        Self::Two,
        Self::ThreeWithNotes,
        Self::Four,
        Self::Six,
        Self::Nine,
        Self::SpeakerNotes,
        Self::OnePerPage,
        Self::Outline,
    ];

    pub(crate) fn grid(self, landscape: bool) -> [usize; 2] {
        let [columns, rows] = match self {
            Self::Single | Self::SpeakerNotes | Self::OnePerPage | Self::Outline => [1, 1],
            Self::Two => [1, 2],
            Self::ThreeWithNotes => return [1, 3],
            Self::Four => [2, 2],
            Self::Six => [2, 3],
            Self::Nine => [3, 3],
        };
        if landscape {
            [rows, columns]
        } else {
            [columns, rows]
        }
    }
}

impl std::fmt::Display for Handout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if *self == Self::Single {
            return f.write_str("フルページのスライド");
        }
        if *self == Self::ThreeWithNotes {
            return f.write_str("3スライド＋メモ欄");
        }
        if *self == Self::SpeakerNotes {
            return f.write_str("ノートページ");
        }
        if *self == Self::OnePerPage {
            return f.write_str("配布資料（1スライド）");
        }
        if *self == Self::Outline {
            return f.write_str("アウトライン");
        }
        let [columns, rows] = self.grid(false);
        write!(f, "用紙1枚に{}スライド", columns * rows)
    }
}

pub(crate) fn parse_output_range(value: &str, count: usize) -> Result<Vec<bool>> {
    let mut selected = vec![false; count];
    let index = |text: &str| {
        crate::output_number::parse(text, count as u64)
            .map(|index| index as usize)
            .ok_or_else(|| format!("スライド番号は 1〜{count} の範囲で指定してください"))
    };
    for item in value.split([',', '、', '，']) {
        let (start, end) = crate::output_number::range_bounds(item);
        let (start, end) = (index(start)?, index(end)?);
        if start > end {
            return Err("スライド範囲の開始番号は終了番号以下にしてください".into());
        }
        selected[start - 1..end].fill(true);
    }
    Ok(selected)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlideSize {
    pub width: u32,
    pub height: u32,
}
impl Default for SlideSize {
    fn default() -> Self {
        Self {
            width: 9_144_000,
            height: 5_143_500,
        }
    }
}
impl SlideSize {
    pub fn validate(self) -> Result<Self> {
        if [self.width, self.height]
            .iter()
            .all(|n| (914_400..=51_206_400).contains(n))
        {
            Ok(self)
        } else {
            Err("スライドの幅・高さは25.4〜1422.4mmの範囲で指定してください".into())
        }
    }
    pub fn points(self) -> Result<[f32; 2]> {
        self.validate()?;
        Ok([self.width as f32 / 12_700., self.height as f32 / 12_700.])
    }
    pub fn from_mm(width: &str, height: &str) -> Result<Self> {
        let convert = |s: &str| -> Result<u32> {
            let mm = s
                .trim()
                .parse::<f64>()
                .map_err(|_| "幅・高さはmm単位の数値で指定してください")?;
            if !mm.is_finite() || !(25.4..=1422.4).contains(&mm) {
                return Err("スライドの幅・高さは25.4〜1422.4mmの範囲で指定してください".into());
            }
            Ok((mm * 36_000.).round() as u32)
        };
        Self {
            width: convert(width)?,
            height: convert(height)?,
        }
        .validate()
    }
    pub fn millimeters(self) -> [String; 2] {
        [self.width, self.height].map(|n| {
            // Enough digits to recover the same EMU after rounding.
            let value = format!("{:.6}", n as f64 / 36_000.);
            value.trim_end_matches('0').trim_end_matches('.').into()
        })
    }
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct LegacyPptShows {
    pub named: Vec<(String, Vec<u32>)>,
    pub selection: Option<LegacyPptShowSelection>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum LegacyPptShowSelection {
    Range(Vec<u32>),
    Named(String),
}
