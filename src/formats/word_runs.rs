//! Effective character formatting indexed by UTF-8 offsets in body paragraphs.
use super::{Element, docx, docx_styles::Styles};
use crate::{Result, model::*};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

#[derive(Clone, Debug)]
pub(crate) struct Span {
    pub range: Range<usize>,
    pub style: Style,
    pub double_strike: bool,
    pub underline_color: Option<[u8; 3]>,
    pub baseline_shift: f32,
    pub highlight: Option<[u8; 4]>,
    pub hidden: bool,
    pub ignore_character_grid: bool,
    pub horizontal_in_vertical: Option<usize>,
    pub image: Option<crate::header_footer::InlineImage>,
    pub anchor: bool,
    pub ruby: Option<Ruby>,
}

#[derive(Clone, Debug)]
pub(crate) struct Ruby {
    // Byte offsets of the original parent-text and reading boundaries, rebased for a continuation.
    pub reflow_breaks: Option<std::sync::Arc<[(usize, usize)]>>,
    pub reading_styles: Vec<RubyReadingStyle>,
    pub base_bytes: usize,
    pub reading: String,
    pub size: Option<f32>,
    pub style: Option<Style>,
    pub gap: f32,
    pub alignment: RubyAlignment,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RubyTarget {
    pub range: std::ops::Range<usize>,
    pub reading: String,
    pub alignment: RubyAlignment,
    pub size: Option<u16>,
}

#[derive(Clone, Debug)]
pub(crate) struct RubyReadingStyle {
    pub range: Range<usize>,
    pub style: Style,
    pub size: Option<f32>,
    pub double_strike: bool,
    pub underline_color: Option<[u8; 3]>,
    pub highlight: Option<[u8; 4]>,
    pub baseline_shift: f32,
    pub script: i8,
    pub hidden: bool,
}

pub(crate) fn is_zero_width_control_cluster(cluster: &str) -> bool {
    cluster.chars().all(|ch| {
        matches!(
            ch,
            '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
        )
    })
}

pub(crate) fn ruby_breaks(base: &str, reading: &str) -> Vec<(usize, usize)> {
    let base: Vec<_> = base
        .grapheme_indices(true)
        .filter(|(_, cluster)| {
            !is_zero_width_control_cluster(cluster)
                && !cluster.contains(['\r', '\n', '\u{c}', '\u{e}'])
        })
        .map(|(offset, _)| offset)
        .chain([base.len()])
        .collect();
    let reading: Vec<_> = reading
        .grapheme_indices(true)
        .map(|(offset, _)| offset)
        .chain([reading.len()])
        .collect();
    let base_count = (base.len() - 1).max(1) as u64;
    let reading_count = (reading.len() - 1) as u64;
    base.into_iter()
        .enumerate()
        .map(|(index, offset)| {
            (
                offset,
                reading[(index as u64 * reading_count / base_count) as usize],
            )
        })
        .collect()
}

pub(crate) fn ruby_reading_range(
    breaks: &[(usize, usize)],
    range: std::ops::Range<usize>,
) -> std::ops::Range<usize> {
    let split = |byte| breaks[breaks.partition_point(|&(base, _)| base < byte)].1;
    split(range.start)..split(range.end)
}

#[test]
fn ruby_splits_at_visible_graphemes_around_zero_width_controls() {
    let parent = "葛\u{e0100}";
    let reading = "か\u{3099}っこう";
    for control in ["\u{200b}", "\u{200c}", "\u{200d}", "\u{2060}", "\u{feff}"] {
        let base = format!("{parent}{control}校");
        let second = parent.len() + control.len();
        let breaks = ruby_breaks(&base, reading);
        assert_eq!(&reading[ruby_reading_range(&breaks, 0..parent.len())], "か\u{3099}っ");
        assert!(ruby_reading_range(&breaks, parent.len()..second).is_empty());
        assert_eq!(&reading[ruby_reading_range(&breaks, second..base.len())], "こう");
    }
}

impl Ruby {
    pub(crate) fn fragment(&self, base: &str, parent: Range<usize>) -> Option<Self> {
        let breaks = self
            .reflow_breaks
            .clone()
            .unwrap_or_else(|| ruby_breaks(base, &self.reading).into());
        let range = ruby_reading_range(&breaks, parent.clone());
        let reading = &self.reading[range.clone()];
        (!reading.is_empty()).then(|| Self {
            reflow_breaks: Some(
                breaks
                    .iter()
                    .filter(|&&(base, _)| parent.contains(&base))
                    .map(|&(base, reading)| (base - parent.start, reading - range.start))
                    .chain([(parent.len(), reading.len())])
                    .collect(),
            ),
            reading_styles: self
                .reading_styles
                .iter()
                .filter_map(|style| {
                    let from = style.range.start.max(range.start);
                    let to = style.range.end.min(range.end);
                    (from < to).then(|| RubyReadingStyle {
                        range: from - range.start..to - range.start,
                        ..style.clone()
                    })
                })
                .collect(),
            reading: reading.into(),
            base_bytes: parent.len(),
            ..self.clone()
        })
    }

    pub(crate) fn omit_hidden_reading(&mut self, base: Option<&str>) {
        if self.reading_styles.iter().any(|span| span.hidden) {
            if let Some(breaks) = self
                .reflow_breaks
                .take()
                .or_else(|| base.map(|base| ruby_breaks(base, &self.reading).into()))
            {
                let mut cuts = self
                    .reading_styles
                    .iter()
                    .filter(|span| span.hidden)
                    .map(|span| &span.range)
                    .peekable();
                let mut removed = 0;
                self.reflow_breaks = Some(
                    breaks
                        .iter()
                        .map(|&(parent, offset)| {
                            while cuts.peek().is_some_and(|range| range.end <= offset) {
                                removed += cuts.next().unwrap().len();
                            }
                            let partial = cuts.peek().map_or(0, |range| {
                                offset.saturating_sub(range.start)
                            });
                            (parent, offset - removed - partial)
                        })
                        .collect(),
                );
            }
            let mut reading = String::new();
            let mut cursor = 0;
            self.reading_styles.retain_mut(|span| {
                reading.push_str(&self.reading[cursor..span.range.start]);
                cursor = span.range.end;
                if span.hidden {
                    return false;
                }
                let start = reading.len();
                reading.push_str(&self.reading[span.range.clone()]);
                span.range = start..reading.len();
                true
            });
            reading.push_str(&self.reading[cursor..]);
            self.reading = reading;
        }
    }
}

#[test]
fn omitting_hidden_ruby_preserves_reading_between_formatted_runs() {
    let text = "か\u{3099}く👩‍💻ご";
    let hidden_start = "か\u{3099}".len();
    let hidden_end = "か\u{3099}く".len();
    let last = text.len() - "ご".len();
    let formatted = |range, hidden| RubyReadingStyle {
        range,
        style: Style::default(),
        size: Some(6.),
        double_strike: false,
        underline_color: None,
        highlight: None,
        baseline_shift: 0.,
        script: 0,
        hidden,
    };
    let mut ruby = Ruby {
        reflow_breaks: None,
        reading_styles: vec![
            formatted(hidden_start..hidden_end, true),
            formatted(last..text.len(), false),
        ],
        base_bytes: "学校".len(),
        reading: text.into(),
        size: None,
        style: None,
        gap: 0.,
        alignment: RubyAlignment::Center,
    };
    ruby.omit_hidden_reading(Some("学校"));
    assert_eq!(ruby.reading, "か\u{3099}👩‍💻ご");
    assert_eq!(ruby.reading_styles.len(), 1);
    assert_eq!(&ruby.reading[ruby.reading_styles[0].range.clone()], "ご");
    assert_eq!(
        ruby.reflow_breaks.as_deref(),
        Some(&[(0, 0), ("学".len(), hidden_start), ("学校".len(), ruby.reading.len())][..])
    );
}

pub(super) fn ruby_reading_styles(
    rt: &Element,
    reading: &str,
    styles: &Styles,
    resolve: impl Fn(&Element) -> Result<Element>,
) -> Result<Vec<RubyReadingStyle>> {
    let mut spans = Vec::new();
    let mut remaining = reading;
    let mut pending = vec![rt.elements()];
    while let Some(children) = pending.last_mut() {
        let Some(run) = children.next() else {
            pending.pop();
            continue;
        };
        if run.namespace_uri() == Some(W) {
            match run.local() {
                "p" | "pPr" | "rPr" => continue,
                "r" => {}
                _ => {
                    pending.push(run.elements());
                    continue;
                }
            }
        } else {
            pending.push(run.elements());
            continue;
        }
        let text = docx::paragraph_text(run);
        if !text.is_empty() {
            let at = reading.len() - remaining.len();
            let Some(rest) = remaining.strip_prefix(&text) else {
                return Ok(Vec::new());
            };
            let effective = resolve(run)?;
            let mut style = docx::style(&effective, &text);
            let size = styles
                .has_explicit_ruby_run_size(run)?
                .then_some(style.size)
                .filter(|size| (0.5..=1000.).contains(size));
            let properties = effective
                .child_ns("r", W)
                .and_then(|r| r.child_ns("rPr", W));
            let baseline_shift = run_baseline_shift(properties);
            let hidden = properties
                .and_then(|p| p.child_ns("vanish", W))
                .is_some_and(super::docx_styles::on);
            let script = run_script(properties);
            let (double_strike, underline_color) = decorations(properties);
            let highlight = properties
                .and_then(|p| p.child_ns("highlight", W))
                .and_then(|highlight| highlight.attr("w:val"))
                .and_then(highlight_color);
            style.strike |= double_strike;
            let fonts = properties.and_then(|p| p.child_ns("rFonts", W));
            font_spans(&text, &style.font, fonts, |range, font| {
                let mut style = style.clone();
                style.font = font.into();
                spans.push(RubyReadingStyle {
                    range: at + range.start..at + range.end,
                    style,
                    size,
                    double_strike,
                    underline_color,
                    highlight,
                    baseline_shift,
                    script,
                    hidden,
                });
            });
            remaining = rest;
        }
    }
    if !remaining.is_empty()
        || matches!(spans.as_slice(), [span] if span.size.is_none()
            && span.style.underline == "none" && !span.style.strike && span.highlight.is_none()
            && span.baseline_shift == 0. && span.script == 0 && !span.hidden)
    {
        spans.clear();
    }
    Ok(spans)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RubyAlignment {
    Left,
    LineLeft,
    #[default]
    Center,
    Start,
    End,
    RightVertical,
    DistributeLetter,
    DistributeSpace,
}

impl RubyAlignment {
    pub(crate) fn word_value(self) -> &'static str {
        match self {
            Self::Left | Self::LineLeft | Self::Start => "left",
            Self::End => "right",
            Self::Center => "center",
            Self::RightVertical => "rightVertical",
            Self::DistributeLetter => "distributeLetter",
            Self::DistributeSpace => "distributeSpace",
        }
    }

    pub(super) fn read(properties: Option<&Element>) -> Self {
        match properties
            .and_then(|p| p.child_ns("rubyAlign", W))
            .and_then(|alignment| alignment.attr("w:val"))
            .map(str::trim)
        {
            Some("left") => Self::Start,
            Some("right") => Self::End,
            Some("rightVertical") => Self::RightVertical,
            Some("distributeLetter") => Self::DistributeLetter,
            Some("distributeSpace") => Self::DistributeSpace,
            _ => Self::Center,
        }
    }
}

pub(super) fn ruby_base_size(properties: Option<&Element>) -> Option<&str> {
    let value = properties?
        .child_ns("hpsBaseText", W)?
        .attr("w:val")?
        .trim();
    (0.5..=1000.)
        .contains(&docx::half_point_measure(value)?)
        .then_some(value)
}

pub(super) fn apply_ruby_base_size(run: &mut Element, size: &str) {
    if run.child_ns("rPr", W).is_none() {
        run.children
            .insert(0, super::Node::Element(run.new_child("rPr")));
    }
    let properties = run.child_ns_mut("rPr", W).unwrap();
    if properties.child_ns("sz", W).is_none() {
        properties.push(properties.new_child("sz").with("w:val", size));
        docx::order_run_properties(properties);
    }
}
pub(crate) fn slice(spans: &[Span], range: Range<usize>) -> Vec<Span> {
    spans
        .iter()
        .filter_map(|span| {
            let start = span.range.start.max(range.start);
            let end = span.range.end.min(range.end);
            (start < end).then(|| Span {
                range: start - range.start..end - range.start,
                style: span.style.clone(),
                double_strike: span.double_strike,
                underline_color: span.underline_color,
                baseline_shift: span.baseline_shift,
                highlight: span.highlight,
                hidden: span.hidden,
                ignore_character_grid: span.ignore_character_grid,
                horizontal_in_vertical: span.horizontal_in_vertical,
                image: span.image.clone(),
                anchor: span.anchor,
                ruby: span
                    .ruby
                    .as_ref()
                    .filter(|ruby| {
                        start == span.range.start && start + ruby.base_bytes <= range.end
                    })
                    .cloned(),
            })
        })
        .collect()
}

fn decorations(properties: Option<&Element>) -> (bool, Option<[u8; 3]>) {
    let property = |name| properties.and_then(|p| p.child_ns(name, W));
    (
        property("dstrike").is_some_and(super::docx_styles::on),
        property("u")
            .and_then(|u| u.attr("w:color"))
            .and_then(super::colors::rgb),
    )
}

#[derive(Clone, Copy, Default)]
pub(crate) struct RunDecorations {
    pub double_strike: bool,
    pub underline_color: Option<[u8; 3]>,
    pub highlight: Option<[u8; 4]>,
}

impl RunDecorations {
    pub(super) fn read(properties: Option<&Element>) -> Option<Self> {
        let (double_strike, underline_color) = decorations(properties);
        let highlight = properties
            .and_then(|p| p.child_ns("highlight", W))
            .and_then(|value| value.attr("w:val"))
            .and_then(highlight_color);
        (double_strike || underline_color.is_some() || highlight.is_some()).then_some(Self {
            double_strike,
            underline_color,
            highlight,
        })
    }
}

pub(super) fn run_baseline_shift(properties: Option<&Element>) -> f32 {
    properties
        .and_then(|p| p.child_ns("position", W))
        .and_then(|element| element.attr("w:val"))
        .and_then(|value| {
            value
                .trim()
                .parse::<i16>()
                .ok()
                .map(|half_points| f32::from(half_points) / 2.)
                .or_else(|| crate::paper::universal_points(value, None))
        })
        .filter(|points| (-16384.0..=16383.5).contains(points))
        .unwrap_or(0.)
}

fn run_script(properties: Option<&Element>) -> i8 {
    match properties
        .and_then(|p| p.child_ns("vertAlign", W))
        .and_then(|e| e.attr("w:val"))
        .map(str::trim)
    {
        Some("superscript") => 1,
        Some("subscript") => -1,
        _ => 0,
    }
}

pub(crate) fn apply_script(size: &mut f32, shift: &mut f32, script: i8) {
    if script != 0 {
        *shift += *size * if script > 0 { 0.33 } else { -0.2 };
        *size *= 0.65;
    }
}

pub(super) fn horizontal_in_vertical(properties: Option<&Element>, text: &str) -> bool {
    let property = |name| properties.and_then(|p| p.child_ns(name, W));
    !text.is_empty()
        && !text
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
        && property("fitText").is_none()
        && property("eastAsianLayout").is_some_and(|layout| {
            let enabled =
                |name| matches!(layout.attr(name).map(str::trim), Some("1" | "true" | "on"));
            enabled("w:vert") && !enabled("w:combine")
        })
}

pub(super) type HorizontalGroup = std::cell::Cell<Option<usize>>;

fn append_spans(
    text: &str,
    offset: usize,
    style: &Style,
    properties: Option<&Element>,
    group: &HorizontalGroup,
    spans: &mut Vec<(Span, i8)>,
) {
    let property = |name| properties.and_then(|p| p.child_ns(name, W));
    let value = |name| property(name).and_then(|element| element.attr("w:val"));
    let (double_strike, underline_color) = decorations(properties);
    let baseline_shift = run_baseline_shift(properties);
    let script = run_script(properties);
    let highlight = value("highlight").and_then(highlight_color);
    let ignore_character_grid =
        property("snapToGrid").is_some_and(|setting| !super::docx_styles::on(setting));
    let horizontal_in_vertical =
        horizontal_in_vertical(properties, text).then(|| group.get().unwrap_or(offset));
    group.set(horizontal_in_vertical);
    let mut append = |range: Range<usize>, font: &str| {
        let mut style = style.clone();
        style.font.clear();
        style.font.push_str(font);
        spans.push((
            Span {
                range: offset + range.start..offset + range.end,
                style,
                double_strike,
                underline_color,
                baseline_shift,
                highlight,
                hidden: property("vanish").is_some_and(super::docx_styles::on),
                ignore_character_grid,
                horizontal_in_vertical,
                image: None,
                anchor: false,
                ruby: None,
            },
            script,
        ));
    };
    font_spans(text, &style.font, property("rFonts"), &mut append);
}

fn highlight_color(name: &str) -> Option<[u8; 4]> {
    let rgb: u32 = match name {
        "black" => 0x000000,
        "blue" => 0x0000ff,
        "cyan" => 0x00ffff,
        "green" => 0x00ff00,
        "magenta" => 0xff00ff,
        "red" => 0xff0000,
        "yellow" => 0xffff00,
        "white" => 0xffffff,
        "darkBlue" => 0x000080,
        "darkCyan" => 0x008080,
        "darkGreen" => 0x008000,
        "darkMagenta" => 0x800080,
        "darkRed" => 0x800000,
        "darkYellow" => 0x808000,
        "darkGray" => 0x808080,
        "lightGray" => 0xc0c0c0,
        _ => return None,
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    Some([r, g, b, 255])
}

pub(super) fn font_spans(
    text: &str,
    fallback: &str,
    fonts: Option<&Element>,
    mut append: impl FnMut(Range<usize>, &str),
) {
    let Some(fonts) = fonts else {
        append(0..text.len(), fallback);
        return;
    };
    let names = ["w:ascii", "w:hAnsi", "w:eastAsia", "w:cs"]
        .map(|attribute| fonts.attr(attribute).filter(|name| !name.is_empty()));
    let first = names.iter().flatten().next().copied();
    if names.iter().flatten().all(|name| Some(*name) == first) {
        append(0..text.len(), first.unwrap_or(fallback));
        return;
    }
    let mut start = 0;
    let mut previous = fallback;
    for (index, cluster) in text.grapheme_indices(true) {
        let font = docx::font_attribute_order(cluster, fonts.attr("w:hint"))
            .into_iter()
            .find_map(|attribute| fonts.attr(attribute).filter(|name| !name.is_empty()))
            .unwrap_or(fallback);
        if index > start && font != previous {
            append(start..index, previous);
            start = index;
        }
        previous = font;
    }
    append(start..text.len(), previous);
}

pub(crate) fn read(doc: &Document, paragraphs: &[Paragraph]) -> Result<Vec<Vec<Span>>> {
    let empty = || vec![vec![]; paragraphs.len()];
    let Some(root) = super::word_document(doc)? else {
        return Ok(empty());
    };
    let styles = match super::word_package(doc) {
        Some(package) => Styles::read(&package)?,
        None => Styles::default(),
    };
    let source = styles.body_styles(&root)?;
    if source.len() != paragraphs.len() {
        return Ok(empty());
    }
    source
        .iter()
        .zip(paragraphs)
        .map(|((p, table), model)| read_paragraph(p, table, &styles, model))
        .collect()
}

pub(super) fn read_paragraph(
    p: &Element,
    table: &[&Element],
    styles: &Styles,
    model: &Paragraph,
) -> Result<Vec<Span>> {
    let text = docx::paragraph_text(p);
    if text != model.text {
        return Ok(vec![]);
    }
    let base = docx::style(
        &styles.resolve_table_run(p, super::docx_styles::first_run(p), table)?,
        &text,
    );
    let mut spans = Vec::new();
    let mut offset = 0;
    fn walk(
        e: &Element,
        paragraph: &Element,
        styles: &Styles,
        table: &[&Element],
        (current, properties, group): (&Style, Option<&Element>, &HorizontalGroup),
        offset: &mut usize,
        spans: &mut Vec<(Span, i8)>,
    ) -> Result<()> {
        if e.namespace_uri() == Some(W) && matches!(e.local(), "pPr" | "rPr" | "p") {
            return Ok(());
        }
        let resolved;
        let effective;
        let run_group = HorizontalGroup::new(None);
        let (current, properties, group) = if e.namespace_uri() == Some(W) && e.local() == "r" {
            effective = styles.resolve_table_run(paragraph, Some(e), table)?;
            resolved = docx::style(&effective, &e.text());
            let properties = effective
                .child_ns("r", W)
                .and_then(|run| run.child_ns("rPr", W));
            (&resolved, properties, &run_group)
        } else {
            (current, properties, group)
        };
        if e.namespace_uri() == Some(W) && e.local() == "ruby" {
            let start = *offset;
            let first = spans.len();
            if let Some(base) = e.child_ns("rubyBase", W) {
                walk(
                    base,
                    paragraph,
                    styles,
                    table,
                    (current, properties, &run_group),
                    offset,
                    spans,
                )?;
            }
            if let Some((span, _)) = spans.get_mut(first)
                && let Some(rt) = e.child_ns("rt", W)
                && let reading = docx::paragraph_text(rt)
                && !reading.is_empty()
                && !reading.chars().any(char::is_control)
            {
                let properties = e.child_ns("rubyPr", W);
                let reading_styles = ruby_reading_styles(rt, &reading, styles, |run| {
                    styles.resolve_table_run(paragraph, Some(run), table)
                })?;
                let mut size = properties
                    .and_then(|properties| properties.child_ns("hps", W))
                    .and_then(|size| size.attr("w:val"))
                    .and_then(docx::half_point_measure)
                    .filter(|size| (0.5..=1000.).contains(size));
                let style = if let Some(run) = super::docx_styles::first_run(rt) {
                    let effective = styles.resolve_table_run(paragraph, Some(run), table)?;
                    let style = docx::style(&effective, &reading);
                    if size.is_none()
                        && reading_styles.is_empty()
                        && run
                            .child_ns("rPr", W)
                            .and_then(|p| p.child_ns("sz", W))
                            .is_some()
                        && (0.5..=1000.).contains(&style.size)
                    {
                        size = Some(style.size);
                    }
                    Some(style)
                } else {
                    None
                };
                let alignment = RubyAlignment::read(properties);
                let gap = properties
                    .and_then(|p| p.child_ns("hpsRaise", W))
                    .and_then(|raise| raise.attr("w:val"))
                    .and_then(docx::half_point_measure)
                    .filter(|&raise| raise <= 1000.)
                    .unwrap_or(0.);
                span.ruby = Some(Ruby {
                    reflow_breaks: None,
                    reading_styles,
                    base_bytes: *offset - start,
                    reading,
                    size,
                    style,
                    gap,
                    alignment,
                });
            }
            group.set(None);
            return Ok(());
        }
        let value = if e.namespace_uri() == Some(W) && e.local() == "t" {
            Some(e.text())
        } else {
            docx::text_control(e).map(|control| control.to_string())
        };
        if let Some(value) = value {
            let end = *offset + value.len();
            if end > *offset {
                append_spans(&value, *offset, current, properties, group, spans);
            }
            *offset = end;
            if e.local() == "t" {
                return Ok(());
            }
        }
        for child in e.elements() {
            let mut inherited;
            let child = if e.namespace_uri() == Some(W)
                && e.local() == "r"
                && child.namespace_uri() == Some(W)
                && child.local() == "ruby"
                && (e.child_ns("rPr", W).is_some()
                    || ruby_base_size(child.child_ns("rubyPr", W)).is_some())
            {
                let outer = e.child_ns("rPr", W);
                let size = ruby_base_size(child.child_ns("rubyPr", W));
                inherited = child.clone();
                if let Some(base) = inherited.child_ns_mut("rubyBase", W) {
                    super::word_selection::apply_ruby_base_properties(base, outer, size, styles)?;
                }
                &inherited
            } else {
                child
            };
            walk(
                child,
                paragraph,
                styles,
                table,
                (current, properties, group),
                offset,
                spans,
            )?;
        }
        Ok(())
    }
    for child in p.elements() {
        walk(
            child,
            p,
            styles,
            table,
            (&base, None, &HorizontalGroup::new(None)),
            &mut offset,
            &mut spans,
        )?;
    }
    // Apply pending paragraph-wide toolbar changes without flattening other
    // properties inherited from character styles and individual runs.
    for (span, script) in &mut spans {
        let s = &mut span.style;
        let m = &model.style;
        if m.font != base.font {
            s.font.clone_from(&m.font);
        }
        if m.size != base.size {
            s.size = m.size;
        }
        if m.bold != base.bold {
            s.bold = m.bold;
        }
        if m.italic != base.italic {
            s.italic = m.italic;
        }
        if m.underline != base.underline {
            s.underline.clone_from(&m.underline);
        }
        if m.strike != base.strike {
            s.strike = m.strike;
        }
        if m.color != base.color {
            s.color = m.color;
        }
        apply_script(&mut s.size, &mut span.baseline_shift, *script);
        s.strike |= span.double_strike;
        if !s.size.is_finite() || !(0.1..=1000.).contains(&s.size) {
            return Err("文書の文字サイズが不正です".into());
        }
    }
    if spans.iter().all(|(span, _)| {
        span.style == model.style
            && !span.hidden
            && !span.ignore_character_grid
            && span.horizontal_in_vertical.is_none()
            && !span.double_strike
            && span.underline_color.is_none()
            && span.baseline_shift == 0.
            && span.highlight.is_none()
            && span.ruby.is_none()
    }) {
        spans.clear();
    }
    Ok(spans.into_iter().map(|(span, _)| span).collect())
}

pub(crate) struct NoteStyles<'a> {
    styles: Styles,
    package: Option<std::borrow::Cow<'a, super::Package>>,
    colors: std::collections::BTreeMap<String, [u8; 3]>,
}

impl<'a> NoteStyles<'a> {
    pub fn read(doc: &'a Document) -> Result<Self> {
        let package = super::word_package(doc);
        let mut styles = match package.as_deref() {
            Some(package) => Styles::read(package)?,
            None => Styles::default(),
        };
        styles.note_default_size();
        let colors = styles.theme.drawing_colors();
        Ok(Self {
            styles,
            package,
            colors,
        })
    }

    pub fn paragraphs(
        &self,
        story: &super::word_notes::NoteStory,
        label: &str,
    ) -> Result<Vec<(Paragraph, Vec<Span>, super::docx_headers::BodyPictures)>> {
        let elements = self.styles.body_styles(&story.markup)?;
        let mut marked = false;
        fn has_mark(element: &Element) -> bool {
            (element.namespace_uri() == Some(W)
                && matches!(element.local(), "footnoteRef" | "endnoteRef"))
                || element.elements().any(has_mark)
        }
        fn replace_marks(element: &mut Element, label: &str) {
            if element.namespace_uri() == Some(W)
                && matches!(element.local(), "footnoteRef" | "endnoteRef")
            {
                *element = element.value_child("t", label);
                return;
            }
            for child in element.elements_mut() {
                replace_marks(child, label);
            }
        }
        let mark_in_story = elements.iter().any(|(paragraph, _)| has_mark(paragraph));
        elements
            .into_iter()
            .map(|(source, table_styles)| {
                let mut paragraph = source.clone();
                replace_marks(&mut paragraph, label);
                if !marked && !mark_in_story && !label.is_empty() {
                    let mut run = paragraph.new_child("r");
                    run.push(
                        run.value_child("t", &format!("{label}  "))
                            .with("xml:space", "preserve"),
                    );
                    let at = usize::from(paragraph.child_ns("pPr", W).is_some());
                    paragraph.children.insert(at, super::Node::Element(run));
                }
                marked = true;
                let effective = self.styles.resolve_table_run(
                    &paragraph,
                    super::docx_styles::first_run(&paragraph),
                    &table_styles,
                )?;
                let text = docx::paragraph_text(&paragraph);
                let model = Paragraph {
                    style: docx::style(&effective, &text),
                    text,
                    page_break_before: false,
                    format: docx::effective_paragraph_format(&effective, &self.styles.theme),
                };
                let spans = read_paragraph(&paragraph, &table_styles, &self.styles, &model)?;
                let pictures = self
                    .package
                    .as_deref()
                    .map_or_else(Default::default, |package| {
                        super::docx_headers::note_inline_pictures(
                            package,
                            &story.part,
                            &self.colors,
                            &paragraph,
                        )
                    });
                Ok((model, spans, pictures))
            })
            .collect()
    }

    pub fn tables(&self, story: &super::word_notes::NoteStory) -> Result<super::docx_tables::Tables> {
        super::docx_tables::read_styled(&story.markup, &self.styles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{self, Draw, TextEngine};
    #[test]
    fn mixed_ruby_base_inherits_latin_and_keeps_its_east_asian_font() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/styles.xml".into(), format!(r#"
            <w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="JapaneseParent">
                <w:rPr><w:rFonts w:eastAsia="Japanese" w:hint="eastAsia"/><w:u w:val="double"/></w:rPr>
            </w:style><w:style w:type="character" w:styleId="Japanese">
                <w:basedOn w:val="JapaneseParent"/>
            </w:style></w:styles>"#).into_bytes());
        package.parts.insert("word/document.xml".into(), format!(r#"
            <w:document xmlns:w="{W}"><w:body><w:p><w:r>
                <w:rPr><w:rFonts w:ascii="Latin" w:eastAsia="Outer Japanese" w:hint="default"/><w:u w:val="single"/></w:rPr>
                <w:ruby><w:rt><w:r><w:rPr><w:rFonts w:ascii="Reading Latin" w:eastAsia="Reading Japanese"/></w:rPr><w:t>Aきょう</w:t></w:r></w:rt>
                <w:rubyBase><w:r><w:rPr><w:rStyle w:val="Japanese"/></w:rPr><w:t>A京</w:t></w:r></w:rubyBase>
                </w:ruby>
            </w:r></w:p></w:body></w:document>"#).into_bytes());
        let mut doc = docx::read(package).unwrap();
        for remove_ruby in [false, true] {
            if remove_ruby {
                crate::formats::word_selection::edit_ruby_reading(&mut doc, 0.."A京".len(), None)
                    .unwrap();
                doc = docx::read(docx::write(&doc).unwrap()).unwrap();
                let root = crate::formats::word_document(&doc).unwrap().unwrap();
                let run = root
                    .child_ns("body", W)
                    .unwrap()
                    .child_ns("p", W)
                    .unwrap()
                    .child_ns("r", W)
                    .unwrap();
                let fonts = run
                    .child_ns("rPr", W)
                    .unwrap()
                    .child_ns("rFonts", W)
                    .unwrap();
                assert_eq!(fonts.attr("w:hint"), None);
            }
            let Content::Text(paragraphs) = &doc.content else {
                unreachable!()
            };
            let spans = read(&doc, paragraphs).unwrap();
            let fonts: Vec<_> = spans[0]
                .iter()
                .map(|span| span.style.font.as_str())
                .collect();
            assert_eq!(fonts, ["Latin", "Japanese"]);
            assert!(spans[0].iter().all(|span| span.style.underline == "double"));
            assert_eq!(spans[0][0].ruby.is_none(), remove_ruby);
            if let Some(ruby) = &spans[0][0].ruby {
                let runs: Vec<_> = ruby
                    .reading_styles
                    .iter()
                    .map(|span| (&ruby.reading[span.range.clone()], span.style.font.as_str()))
                    .collect();
                assert_eq!(
                    runs,
                    [("A", "Reading Latin"), ("きょう", "Reading Japanese")]
                );
            }
        }
    }

    #[test]
    fn ruby_font_spans_apply_east_asian_hint_to_punctuation() {
        let fonts = Element::new("w:rFonts")
            .with("w:ascii", "Latin")
            .with("w:hAnsi", "Unicode")
            .with("w:eastAsia", "Japanese")
            .with("w:hint", "eastAsia");
        let text = "A京…Việt✈\u{fe0f}";
        let mut runs = Vec::new();
        font_spans(text, "Fallback", Some(&fonts), |range, font| {
            runs.push((&text[range], font.to_owned()));
        });
        assert_eq!(
            runs,
            [
                ("A", "Latin".into()),
                ("京…", "Japanese".into()),
                ("Vi", "Latin".into()),
                ("ệ", "Unicode".into()),
                ("t", "Latin".into()),
                ("✈\u{fe0f}", "Unicode".into()),
            ]
        );
    }

    #[test]
    fn mixed_word_text_routes_enclosed_cjk_to_the_east_asian_font() {
        let fonts = Element::new("w:rFonts")
            .with("w:ascii", "Latin")
            .with("w:hAnsi", "Unicode")
            .with("w:eastAsia", "East Asian");
        let text = "Aﾡㄍ🈁\u{fe0e}🈁\u{fe0f}🦀";
        assert_eq!(
            docx::font_attribute_order("🈁\u{fe0f}漢字", None)[0],
            "w:eastAsia"
        );
        assert_eq!(
            docx::font_attribute_order("🈁🦀\u{fe0f}", None)[0],
            "w:eastAsia"
        );
        assert_eq!(
            docx::font_attribute_order("🈁\u{fe0f}A", None)[0],
            "w:hAnsi"
        );
        let mut runs = Vec::new();
        font_spans(text, "Fallback", Some(&fonts), |range, font| {
            runs.push((&text[range], font.to_owned()));
        });
        assert_eq!(
            runs,
            [
                ("A", "Latin".into()),
                ("ﾡㄍ🈁\u{fe0e}", "East Asian".into()),
                ("🈁\u{fe0f}🦀", "Unicode".into()),
            ]
        );
    }

    #[test]
    fn table_cell_ruby_reserves_height_before_the_following_row() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2400"/></w:tblGrid>
            <w:tr><w:tc><w:p><w:r><w:ruby><w:rubyPr><w:rubyAlign w:val=" left "/><w:hps w:val=" 8pt "/><w:hpsRaise w:val=" 1pc "/><w:hpsBaseText w:val=" 18pt "/></w:rubyPr><w:rt><w:r><w:rPr><w:sz w:val="6pt"/></w:rPr><w:t>やま</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>山</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:p><w:r><w:t>川</w:t></w:r></w:p></w:tc></w:tr>
            </w:tbl><w:sectPr/></w:body></w:document>"#
        ).into_bytes());
        let doc = docx::read(package).unwrap();
        let baseline = |doc: &Document| {
            let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
            ["や", "山", "川"].map(|text| {
                pages[0].draws.iter().find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
            })
        };
        let [reading, base, next] = baseline(&doc);
        assert!(reading.unwrap() < base.unwrap() && base.unwrap() < next.unwrap());
        let output = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let size = output[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "や" => Some(glyph.size),
                _ => None,
            })
            .unwrap();
        assert!((size - 6.).abs() < 0.01, "reading size: {size}");
        assert!(output[0].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == "山" && (glyph.size - 18.).abs() < 0.01
        )));
        let mut plain = doc.clone();
        assert!(
            crate::formats::word_selection::edit_ruby_reading(&mut plain, 0.."山".len(), None)
                .unwrap()
        );
        assert!(next.unwrap() - baseline(&plain)[2].unwrap() > 12.);
    }

    #[test]
    fn ruby_reading_position_moves_only_the_formatted_run() {
        let positions = |position: i16, script: &str| {
            let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
            package.parts.insert("word/document.xml".into(), format!(
                r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:ruby><w:rubyPr><w:hps w:val="12"/><w:hpsBaseText w:val="48"/></w:rubyPr><w:rt><w:r><w:rPr><w:position w:val=" {position} "/><w:vertAlign w:val=" {script} "/></w:rPr><w:t>とう</w:t></w:r><w:r><w:t>きょう</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>東京</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p><w:sectPr/></w:body></w:document>"#
            ).into_bytes());
            let doc = docx::read(package).unwrap();
            let doc = docx::read(docx::write(&doc).unwrap()).unwrap();
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            ["と", "き", "東"].map(|text| {
                pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == text => Some((glyph.y, glyph.size)),
                        _ => None,
                    })
                    .unwrap()
            })
        };
        let [(first, _), (second, _), _] = positions(0, "baseline");
        for position in [-4, 4] {
            let [(raised, _), (adjacent, _), (base, _)] = positions(position, "baseline");
            assert!(
                ((raised - adjacent) - (first - second) + f32::from(position) / 2.).abs() < 0.01
            );
            assert!(raised < base && adjacent < base);
        }
        for (script, shift) in [("superscript", 1.98), ("subscript", -1.2)] {
            let [(adjusted, size), (adjacent, adjacent_size), (base, _)] = positions(0, script);
            assert!((size - 3.9).abs() < 0.01);
            assert_eq!(adjacent_size, 6.);
            assert!((adjusted - adjacent + shift).abs() < 0.01);
            assert!(adjusted < base && adjacent < base);
        }
    }

    #[test]
    fn docx_ruby_stays_separate_from_body_text_and_draws_above_base() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        package.parts.insert("word/styles.xml".into(), format!(
            r#"<w:styles xmlns:w="{W}">
                <w:style w:type="character" w:styleId="PhoneticBase"><w:rPr><w:sz w:val="14"/></w:rPr></w:style>
                <w:style w:type="character" w:styleId="Phonetic"><w:basedOn w:val="PhoneticBase"/></w:style>
                <w:style w:type="character" w:styleId="BaseSize"><w:rPr><w:sz w:val="24"/><w:color w:val="102030"/><w:rFonts w:eastAsia="Inner Japanese"/></w:rPr></w:style><w:style w:type="character" w:styleId="ColorOnly"><w:rPr><w:color w:val="1260A0"/></w:rPr></w:style>
            </w:styles>"#
        ).into_bytes());
        package.parts.insert("word/document.xml".into(), format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:rPr><w:sz w:val="36"/><w:color w:val="905030"/><w:rFonts w:eastAsia="Outer Japanese"/></w:rPr><w:t>前</w:t><w:ruby><w:rubyPr><w:hps w:val="12"/><w:hpsRaise w:val="20"/><w:hpsBaseText w:val="36"/></w:rubyPr><w:rt><w:r><w:rPr><w:rStyle w:val="ColorOnly"/><w:u w:val="single" w:color="225588"/><w:highlight w:val="yellow"/></w:rPr><w:t>とう</w:t></w:r><w:hyperlink w:anchor="reading"><w:r><w:rPr><w:rStyle w:val="Phonetic"/><w:color w:val="A06012"/><w:dstrike/></w:rPr><w:t>きょう</w:t></w:r></w:hyperlink></w:rt><w:rubyBase><w:r><w:t>東</w:t></w:r><w:r><w:rPr><w:rStyle w:val="BaseSize"/></w:rPr><w:t>京</w:t></w:r></w:rubyBase></w:ruby><w:t>後</w:t></w:r></w:p><w:sectPr><w:lnNumType w:countBy="1"/></w:sectPr></w:body></w:document>"#
        ).into_bytes());
        let mut doc = docx::read(package).unwrap();
        assert_eq!(doc.text(), "前東京後");
        let Content::Text(paragraphs) = &doc.content else {
            unreachable!()
        };
        let spans = read(&doc, paragraphs).unwrap();
        assert_eq!(spans[0][1].style.font, "Outer Japanese");
        assert_eq!(spans[0][2].style.font, "Inner Japanese");
        let mut engine = TextEngine::default();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let glyph = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph("と").y + 10. < glyph("東").y);
        assert_eq!(glyph("と").size, 6.);
        assert_eq!(glyph("き").size, 7.);
        assert_eq!(glyph("東").size, 18.);
        assert_eq!(glyph("京").size, 12.);
        assert_eq!(glyph("京").color, [16, 32, 48]);
        let mut unwrapped = doc.clone();
        let start = "前".len();
        super::super::word_selection::edit_ruby_reading(
            &mut unwrapped,
            start..start + "東京".len(),
            None,
        )
        .unwrap();
        let pages_without_ruby = layout::pages(&unwrapped, &mut engine).unwrap();
        for (text, size) in [("東", 18.), ("京", 12.)] {
            assert!(pages_without_ruby[0].draws.iter().any(|draw| {
                matches!(draw, Draw::Glyph(glyph) if glyph.unicode == text && (glyph.size - size).abs() < 0.01)
            }));
        }
        assert!((glyph("1").y - glyph("前").y).abs() < 0.01);
        assert_eq!(glyph("と").color, [18, 96, 160]);
        assert_eq!(glyph("き").color, [160, 96, 18]);
        let highlights: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some([255, 255, 0, 255]),
                    ..
                } => Some(commands),
                _ => None,
            })
            .collect();
        assert_eq!(highlights.len(), 1);
        assert!(highlights[0].iter().all(|command| match command {
            PathCommand::Move([_, y]) | PathCommand::Line([_, y]) => *y < glyph("東").y,
            PathCommand::Close => true,
            _ => false,
        }));
        for (color, above, text) in [([34, 85, 136], false, "と"), ([160, 96, 18], true, "き")] {
            assert!(pages[0].draws.iter().any(|draw| matches!(
                draw, Draw::Line { color: actual, y, .. }
                    if *actual == color && (*y < glyph(text).y) == above
            )));
        }
        let start = "前".len();
        assert!(
            super::super::word_selection::edit(&mut doc, start..start + "東".len(), |style| {
                style.bold = true;
            })
            .unwrap()
        );
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let partial = read(&doc, paragraphs).unwrap();
        assert!(partial[0][1].style.bold && !partial[0][2].style.bold);
        assert_eq!(partial[0][1].ruby.as_ref().unwrap().reading, "とうきょう");
        let before = doc.word_document_xml.clone();
        assert!(
            !super::super::word_selection::edit(&mut doc, start..start + "東".len(), |style| {
                style.bold = true
            })
            .unwrap()
        );
        assert_eq!(doc.word_document_xml, before);
        let root = crate::formats::word_document(&doc).unwrap().unwrap();
        let paragraph = root.child_ns("body", W).unwrap().child_ns("p", W).unwrap();
        let outer = paragraph.child_ns("r", W).unwrap();
        assert_eq!(
            outer
                .elements()
                .filter(|child| child.local() == "t")
                .count(),
            2
        );
        assert!(
            super::super::word_selection::edit(&mut doc, start..start + "東".len(), |style| {
                style.bold = !style.bold
            })
            .unwrap()
        );
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let toggled = read(&doc, paragraphs).unwrap();
        assert!(toggled[0].iter().all(|span| !span.style.bold));
        let mut mixed = doc.clone();
        assert!(
            super::super::word_selection::edit(&mut mixed, 0..start + "東".len(), |style| style
                .italic =
                true)
            .unwrap()
        );
        let mixed = docx::read(docx::write(&mixed).unwrap()).unwrap();
        assert_eq!(mixed.text(), "前東京後");
        let Content::Text(paragraphs) = &mixed.content else {
            panic!()
        };
        let mixed_spans = read(&mixed, paragraphs).unwrap();
        assert!(mixed_spans[0][0].style.italic && mixed_spans[0][1].style.italic);
        assert!(!mixed_spans[0][2].style.italic && !mixed_spans[0][3].style.italic);
        assert_eq!(
            mixed_spans[0][1].ruby.as_ref().unwrap().reading,
            "とうきょう"
        );
        assert!(
            super::super::word_selection::edit(&mut doc, start..start + "東京".len(), |style| {
                style.bold = true;
            })
            .unwrap()
        );
        doc.path = Some("legacy.doc".into());
        assert!(
            super::super::word_selection::edit_ruby_reading(
                &mut doc,
                start..start + "東京".len(),
                Some("トウキョウ")
            )
            .unwrap()
        );
        doc.set_text("前東京駅");
        let package = docx::write(&doc).unwrap();
        let reopened = docx::read(package).unwrap();
        assert_eq!(reopened.text(), "前東京駅");
        let Content::Text(paragraphs) = &reopened.content else {
            panic!()
        };
        let spans = read(&reopened, paragraphs).unwrap();
        assert_eq!(
            spans[0]
                .iter()
                .find_map(|span| span.ruby.as_ref())
                .unwrap()
                .reading,
            "トウキョウ"
        );
        assert!(spans[0][1].style.bold && spans[0][2].style.bold);
        assert!(!spans[0][0].style.bold && !spans[0][3].style.bold);
        let mut removed = reopened.clone();
        assert!(
            super::super::word_selection::edit_ruby_reading(
                &mut removed,
                start..start + "東京".len(),
                None
            )
            .unwrap()
        );
        let removed = docx::read(docx::write(&removed).unwrap()).unwrap();
        assert_eq!(removed.text(), "前東京駅");
        let Content::Text(paragraphs) = &removed.content else {
            panic!()
        };
        let spans = read(&removed, paragraphs).unwrap();
        assert!(spans[0].iter().all(|span| span.ruby.is_none()));
        assert!(spans[0][1].style.bold && spans[0][2].style.bold);
    }

    #[test]
    fn word_run_decorations_and_script_reach_print_geometry() {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        let root = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p>
            <w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t>A</w:t></w:r>
            <w:r><w:rPr><w:rStyle w:val="Raised"/><w:dstrike/><w:u w:val="single" w:color="008000"/><w:highlight w:val="yellow"/></w:rPr><w:t>甲</w:t></w:r>
            <w:r><w:rPr><w:sz w:val="40"/><w:vertAlign w:val="subscript"/><w:position w:val="-2pt"/><w:spacing w:val="1.25pt"/></w:rPr><w:t>乙</w:t></w:r>
            </w:p><w:sectPr/></w:body></w:document>"#
        );
        let styles = format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Raised">
            <w:rPr><w:sz w:val="40"/><w:vertAlign w:val="superscript"/></w:rPr></w:style></w:styles>"#
        );
        package
            .parts
            .insert("word/document.xml".into(), root.into_bytes());
        package
            .parts
            .insert("word/styles.xml".into(), styles.into_bytes());
        let doc = docx::read(package).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        let spans = read(&doc, paragraphs).unwrap();
        let raised = &spans[0][1];
        assert_eq!(raised.style.size, 13.);
        assert!(raised.double_strike && raised.style.strike);
        assert_eq!(raised.underline_color, Some([0, 128, 0]));
        assert_eq!(raised.highlight, Some([255, 255, 0, 255]));
        assert_eq!(spans[0][2].baseline_shift, -6.);
        assert_eq!(spans[0][2].style.drawing_letter_spacing, 1.25);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let draws = &pages[0].draws;
        let glyph = |text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == text => Some(g),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph("甲").y < glyph("A").y);
        assert!(glyph("乙").y > glyph("A").y);
        assert!(draws.iter().any(|draw| matches!(
            draw,
            Draw::Line {
                color: [0, 128, 0],
                ..
            }
        )));
        assert!(draws.iter().any(|draw| matches!(
            draw,
            Draw::Path {
                fill: Some([255, 255, 0, 255]),
                ..
            }
        )));
    }
}
