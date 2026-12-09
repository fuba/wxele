use super::*;
use crate::formats::docx_headers::CharacterGrid;
use crate::formats::word_runs::{RubyAlignment, Span, ruby_breaks, ruby_reading_range};
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

fn word_family<'a>(fonts: &'a FontSystem, name: &'a str) -> Family<'a> {
    match crate::font_assets::text_family(name) {
        Family::SansSerif => crate::font_assets::document_sans_serif(fonts.db())
            .map_or(Family::SansSerif, Family::Name),
        family => family,
    }
}

fn glyph_vertical_ink(
    fonts: &FontSystem,
    font: fontdb::ID,
    glyph: u16,
    size: f32,
) -> Option<(f32, f32)> {
    fonts.db().with_face_data(font, |data, index| {
        let face = ttf_parser::Face::parse(data, index).ok()?;
        let bounds = face.glyph_bounding_box(ttf_parser::GlyphId(glyph))?;
        let unit = size / f32::from(face.units_per_em());
        Some((
            -f32::from(bounds.y_max) * unit,
            -f32::from(bounds.y_min) * unit,
        ))
    })?
}

fn discretionary_hyphen<'a>(
    fonts: &FontSystem,
    text: &str,
    glyphs: &'a [cosmic_text::LayoutGlyph],
    end: usize,
) -> Option<(usize, &'a cosmic_text::LayoutGlyph, u16, f32)> {
    let start = text.get(..end)?.strip_suffix('\u{ad}')?.len();
    let source = glyphs
        .iter()
        .filter(|glyph| glyph.start <= start)
        .max_by_key(|glyph| glyph.start)?;
    fonts.db().with_face_data(source.font_id, |data, index| {
        let face = ttf_parser::Face::parse(data, index).ok()?;
        let id = face.glyph_index('-')?;
        let advance = f32::from(face.glyph_hor_advance(id)?) * source.font_size
            / f32::from(face.units_per_em());
        Some((start, source, id.0, advance))
    })?
}

pub(super) fn iteration_mark(c: char) -> bool {
    matches!(c, '々' | '〱'..='〵' | '〻')
}

pub(super) fn is_kana(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9f
        | 0x1aff0..=0x1afff | 0x1b000..=0x1b16f
    )
}

pub(super) fn is_cjk(c: char) -> bool {
    is_kana(c)
        || matches!(c as u32,
            0x3100..=0x312f | 0x31a0..=0x31bf
            | 0x3400..=0x9fff | 0xac00..=0xd7ff | 0xf900..=0xfaff | 0x20000..=0x323af
            | 0x1100..=0x11ff | 0x3130..=0x318f | 0xa960..=0xa97f | 0xffa0..=0xffdc
            | 0x1f200..=0x1f251
        )
}

pub(super) fn upright_in_vertical_cell(cluster: &str) -> bool {
    cluster.chars().next().is_some_and(|c| {
        (is_cjk(c) && !matches!(c, 'ー' | 'ｰ' | '｢' | '｣'))
            || iteration_mark(c)
            || matches!(c, '〆' | '〇' | '\u{1f1e6}'..='\u{1f1ff}' | '\u{1f300}'..='\u{1faff}')
            || matches!(c, '\u{fe10}'..='\u{fe19}' | '\u{fe30}'..='\u{fe48}')
            || matches!(c, '、' | '。' | '，' | '．' | '！' | '？')
            || matches!(c, '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' | '￠' | '￡' | '￥' | '￦')
            || matches!(c, '\u{2460}'..='\u{24ff}' | '\u{2776}'..='\u{2793}' | '\u{3200}'..='\u{33ff}')
            || cluster.contains(['\u{fe0f}', '\u{20e3}'])
    })
}

pub(super) fn is_centered_ideographic_punctuation(cluster: &str) -> bool {
    matches!(cluster, "、\u{fe01}" | "。\u{fe01}")
}

#[test]
fn vertical_cells_keep_supplementary_kana_and_hangul_jamo_upright() {
    for cluster in [
        "𛄟", "𛀁", "𛅐", "ꥠ", "ힰ", "ﾡ", "ㄍ", "🈁", "🦀", "🇯🇵", "1️⃣", "❤️",
    ] {
        assert!(upright_in_vertical_cell(cluster), "{cluster}");
    }
    assert!(!upright_in_vertical_cell("ー"));
    assert!(!upright_in_vertical_cell("｢"));
    assert!(!upright_in_vertical_cell("｣"));
    assert!(!upright_in_vertical_cell("A"));
    for cluster in ["︑", "︒", "︙", "﹁", "﹂", "︻", "︼"] {
        assert!(upright_in_vertical_cell(cluster), "{cluster}");
    }
    assert!(allows_extra_word_break('山', '🈁', true, false));
    assert!(!allows_extra_word_break('山', '🈁', false, false));
}

fn east_asian_break_character(c: char) -> bool {
    is_cjk(c) || matches!(c as u32, 0x3000..=0x303f | 0xff01..=0xff65)
}

pub(super) fn allows_extra_word_break(
    before: char,
    after: char,
    relax_kinsoku: bool,
    break_latin_words: bool,
) -> bool {
    let latin = |c: char| c.script() == Script::Latin || c.is_ascii_digit();
    (relax_kinsoku && east_asian_break_character(before) && east_asian_break_character(after))
        || (break_latin_words && latin(before) && latin(after))
}

pub(super) fn word_wrap_mode(format: &ParagraphFormat) -> Wrap {
    if format.word_wrap.is_some() {
        Wrap::Word
    } else {
        Wrap::WordOrGlyph
    }
}

pub(crate) fn add_word_break_opportunities(
    shape: &mut cosmic_text::ShapeLine,
    text: &str,
    relax_kinsoku: bool,
    break_latin_words: bool,
) {
    let grapheme_starts: Vec<_> = text
        .grapheme_indices(true)
        .map(|(start, cluster)| (start, cluster.chars().next().unwrap()))
        .collect();
    let grapheme = |offset| grapheme_starts.partition_point(|&(start, _)| start <= offset);
    let joins = |a: &cosmic_text::ShapeGlyph, b: &cosmic_text::ShapeGlyph| {
        let (a_cluster, b_cluster) = (grapheme(a.start), grapheme(b.start));
        a_cluster == b_cluster
            || !allows_extra_word_break(
                grapheme_starts[a_cluster - 1].1,
                grapheme_starts[b_cluster - 1].1,
                relax_kinsoku,
                break_latin_words,
            )
    };
    for span in &mut shape.spans {
        for word in std::mem::take(&mut span.words) {
            if word.blank || word.glyphs.windows(2).all(|pair| joins(&pair[0], &pair[1])) {
                span.words.push(word);
            } else {
                span.words.extend(word.glyphs.chunk_by(joins).map(|glyphs| {
                    cosmic_text::ShapeWord {
                        blank: false,
                        glyphs: glyphs.to_vec(),
                    }
                }));
            }
        }
    }
}

pub(crate) fn keep_inline_groups_together(
    shape: &mut cosmic_text::ShapeLine,
    offset: usize,
    ranges: &[std::ops::Range<usize>],
) {
    let group_at = |glyph: &cosmic_text::ShapeGlyph| {
        let start = offset + glyph.start;
        let index = ranges.partition_point(|range| range.end <= start);
        ranges.get(index).filter(|range| range.contains(&start))
    };
    for span in &mut shape.spans {
        for word in std::mem::take(&mut span.words) {
            if word.glyphs.is_empty() || word.glyphs.iter().all(|glyph| group_at(glyph).is_none()) {
                span.words.push(word);
                continue;
            }
            for glyphs in word
                .glyphs
                .chunk_by(|left, right| group_at(left) == group_at(right))
            {
                let range = group_at(&glyphs[0]);
                if range.is_some()
                    && let Some(previous) = span.words.last_mut()
                    && previous.glyphs.last().and_then(group_at) == range
                {
                    previous.glyphs.extend_from_slice(glyphs);
                } else {
                    span.words.push(cosmic_text::ShapeWord {
                        blank: word.blank && range.is_none(),
                        glyphs: glyphs.to_vec(),
                    });
                }
            }
        }
    }
}

pub(crate) fn graphemes_crossing_line_breaks(
    text: &str,
) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut breaks = unicode_linebreak::linebreaks(text).peekable();
    text.grapheme_indices(true)
        .filter_map(move |(start, grapheme)| {
            while breaks.peek().is_some_and(|&(offset, _)| offset <= start) {
                breaks.next();
            }
            let end = start + grapheme.len();
            breaks
                .peek()
                .is_some_and(|&(offset, _)| offset < end)
                .then_some(start..end)
        })
}

fn fit_oversized_horizontal_groups(
    shaped: &mut cosmic_text::ShapeLine,
    spans: &[Span],
    width: f32,
    line_height: f32,
) {
    let group = |glyph: &cosmic_text::ShapeGlyph| spans[glyph.metadata].horizontal_in_vertical;
    let mut widths = std::collections::BTreeMap::<usize, f32>::new();
    for glyph in shaped
        .spans
        .iter()
        .flat_map(|span| &span.words)
        .flat_map(|word| &word.glyphs)
    {
        if let Some(group) = group(glyph) {
            *widths.entry(group).or_default() += glyph.width(9.);
        }
    }
    for glyph in shaped
        .spans
        .iter_mut()
        .flat_map(|span| &mut span.words)
        .flat_map(|word| &mut word.glyphs)
    {
        if let Some(total) = group(glyph).and_then(|key| widths.get(&key))
            && *total > width
        {
            // Small rounding differences in the shaper must not move a
            // compressed group back over the column boundary.
            let scale = (width - 0.001) / total;
            let mut metrics = glyph.metrics_opt.unwrap_or(Metrics::new(9., line_height));
            metrics.font_size *= scale;
            glyph.metrics_opt = Some(metrics);
        }
    }
}

fn reserve_side_ruby(
    shaped: &mut cosmic_text::ShapeLine,
    offset: usize,
    rubies: &[(std::ops::Range<usize>, f32)],
    wrap_width: Option<f32>,
) -> std::collections::BTreeMap<usize, f32> {
    let mut fragments = Vec::new();
    if let Some(width) = wrap_width {
        for span in &mut shaped.spans {
            for word in std::mem::take(&mut span.words) {
                let Some(start) = word.glyphs.iter().map(|glyph| glyph.start + offset).min() else {
                    span.words.push(word);
                    continue;
                };
                let index = rubies.partition_point(|(range, _)| range.end <= start);
                let Some((range, padding)) = rubies.get(index).filter(|(range, padding)| {
                    range.contains(&start)
                        && word
                            .glyphs
                            .iter()
                            .all(|glyph| glyph.end + offset <= range.end)
                        && word.glyphs.iter().map(|glyph| glyph.width(9.)).sum::<f32>() + padding
                            > width
                }) else {
                    span.words.push(word);
                    continue;
                };
                let mut parts = Vec::new();
                let mut part_start = 0;
                let mut used = *padding;
                let mut end = 0;
                for cluster in word
                    .glyphs
                    .chunk_by(|left, right| left.start == right.start)
                {
                    let advance = cluster.iter().map(|glyph| glyph.width(9.)).sum::<f32>();
                    if end > part_start && used + advance > width {
                        parts.push(part_start..end);
                        part_start = end;
                        used = *padding;
                    }
                    used += advance;
                    end += cluster.len();
                }
                parts.push(part_start..end);
                if parts.len() == 1 {
                    span.words.push(word);
                    continue;
                }
                for part in parts {
                    let glyphs = word.glyphs[part].to_vec();
                    let start = glyphs
                        .iter()
                        .map(|glyph| glyph.start + offset)
                        .min()
                        .unwrap();
                    let end = glyphs.iter().map(|glyph| glyph.end + offset).max().unwrap();
                    fragments.push((index, start.max(range.start)..end, *padding));
                    span.words.push(cosmic_text::ShapeWord {
                        blank: false,
                        glyphs,
                    });
                }
            }
        }
    }
    fragments.sort_unstable_by_key(|(index, range, _)| (*index, range.start));
    let mut partitioned = Vec::new();
    let mut fragments = fragments.into_iter().peekable();
    for (index, (range, padding)) in rubies.iter().enumerate() {
        let mut start = range.start;
        while fragments.peek().is_some_and(|(part, ..)| *part == index) {
            let (_, fragment, padding) = fragments.next().unwrap();
            if start < fragment.start {
                partitioned.push((start..fragment.start, padding));
            }
            start = fragment.end;
            partitioned.push((fragment, padding));
        }
        if start < range.end {
            partitioned.push((start..range.end, *padding));
        }
    }
    let rubies = &partitioned;
    let layout = shaped.layout(
        9.,
        None,
        Wrap::None,
        None,
        None,
        cosmic_text::Hinting::Disabled,
    );
    let mut edges = std::collections::BTreeMap::<usize, (f32, usize)>::new();
    for glyph in layout.iter().flat_map(|line| &line.glyphs) {
        let start = offset + glyph.start;
        let ruby = rubies.partition_point(|(range, _)| range.end <= start);
        if let Some((range, _)) = rubies.get(ruby)
            && range.contains(&start)
            && glyph.w > 0.
        {
            let edge = glyph.x + glyph.w;
            if edges.get(&ruby).is_none_or(|&(right, _)| edge > right) {
                edges.insert(ruby, (edge, glyph.start));
            }
        }
    }
    let mut pending: std::collections::BTreeMap<_, _> = edges
        .into_iter()
        .map(|(ruby, (_, start))| (start, rubies[ruby].1))
        .collect();
    let mut reserved = std::collections::BTreeMap::new();
    for glyph in shaped
        .spans
        .iter_mut()
        .flat_map(|span| &mut span.words)
        .flat_map(|word| &mut word.glyphs)
    {
        if glyph.x_advance > 0.
            && let Some(padding) = pending.remove(&glyph.start)
        {
            glyph.x_advance += padding / glyph.metrics_opt.map_or(9., |metrics| metrics.font_size);
            reserved.insert(glyph.start, padding);
        }
    }
    reserved
}

#[test]
fn ruby_base_wraps_as_a_unit() {
    use crate::formats::word_runs::Ruby;
    let mut engine = TextEngine::default();
    let style = Style::default();
    let text = "前 東京";
    let start = "前 ".len();
    let span = |range, ruby| Span {
        range,
        style: style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor: false,
        ruby,
    };
    let width = engine
        .shape_metrics("前 東", &style, 0., 0., 1000., 1000.)
        .2
        + 0.1;
    let (draws, _, _, lines) = engine.shape_rich_lines(
        text,
        &style,
        &[
            span(0..start, None),
            span(
                start..text.len(),
                Some(Ruby {
                    reflow_breaks: None,
                    reading_styles: Vec::new(),
                    base_bytes: "東京".len(),
                    reading: "とうきょう".into(),
                    size: Some(5.),
                    style: None,
                    gap: 0.,
                    alignment: RubyAlignment::Center,
                }),
            ),
        ],
        0.,
        0.,
        width,
        Some(cosmic_text::Align::Left),
        &ParagraphFormat::default(),
        LineDistribution::Natural,
        None,
    );
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].source_start, start);
    for expected in ["東", "京", "と"] {
        assert!(
            draws[lines[1].range.clone()]
                .iter()
                .any(|draw| { matches!(draw, Draw::Glyph(glyph) if glyph.unicode == expected) })
        );
    }
    let width = engine.shape_metrics("東", &style, 0., 0., 1000., 1000.).2 + 0.1;
    let (draws, _, _, lines) = engine.shape_rich_lines(
        "東京",
        &style,
        &[span(
            0.."東京".len(),
            Some(Ruby {
                reflow_breaks: None,
                reading_styles: Vec::new(),
                base_bytes: "東京".len(),
                reading: "とうきょう".into(),
                size: Some(5.),
                style: None,
                gap: 0.,
                alignment: RubyAlignment::Center,
            }),
        )],
        0.,
        0.,
        width,
        Some(cosmic_text::Align::Left),
        &ParagraphFormat::default(),
        LineDistribution::Natural,
        None,
    );
    assert_eq!(lines.len(), 2);
    let reading = |line: &ShapedLine| {
        draws[line.range.clone()]
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.size < style.size => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(reading(&lines[0]), "とう");
    assert_eq!(reading(&lines[1]), "きょう");
    for (line, base) in lines.iter().zip(["東", "京"]) {
        let glyphs = &draws[line.range.clone()];
        let baseline = glyphs
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == base => Some(glyph.y),
                _ => None,
            })
            .unwrap();
        assert!(glyphs.iter().all(|draw| match draw {
            Draw::Glyph(glyph) if glyph.size < style.size => glyph.y < baseline,
            _ => true,
        }));
    }
    assert!(lines[1].top >= lines[0].top + lines[0].height);
}

#[test]
fn centered_ruby_keeps_its_size_at_both_line_edges() {
    let mut engine = TextEngine::default();
    let style = Style::default();
    let span = Span {
        range: 0.."山".len(),
        style: style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor: false,
        ruby: Some(crate::formats::word_runs::Ruby {
            reflow_breaks: None,
            reading_styles: Vec::new(),
            base_bytes: "山".len(),
            reading: "やまやま".into(),
            size: Some(6.),
            style: None,
            gap: 0.,
            alignment: RubyAlignment::Center,
        }),
    };
    for align in [cosmic_text::Align::Left, cosmic_text::Align::Right] {
        let (draws, _, _, _) = engine.shape_rich_lines(
            "山",
            &style,
            std::slice::from_ref(&span),
            0.,
            0.,
            60.,
            Some(align),
            &ParagraphFormat::default(),
            LineDistribution::Natural,
            None,
        );
        let glyphs: Vec<_> = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode != "山" => Some(glyph),
                _ => None,
            })
            .collect();
        assert_eq!(glyphs.len(), 4);
        assert!(
            glyphs.iter().all(|glyph| glyph.size == 6.
                && glyph.x >= -0.1
                && glyph.x + glyph.advance <= 60.1),
            "{align:?}"
        );
    }
}

#[test]
fn word_ruby_edges_follow_the_base_run_direction() {
    let mut engine = TextEngine::default();
    let style = Style::default();
    for (base, rtl) in [("東京", false), ("שלום", true)] {
        let text = format!("前{base}後");
        let start = "前".len();
        for (alignment, right_edge) in [
            (RubyAlignment::Start, rtl),
            (RubyAlignment::End, !rtl),
            (RubyAlignment::Left, false),
        ] {
            let span = Span {
                range: start..start + base.len(),
                style: style.clone(),
                double_strike: false,
                underline_color: None,
                baseline_shift: 0.,
                highlight: None,
                hidden: false,
                ignore_character_grid: false,
                horizontal_in_vertical: None,
                image: None,
                anchor: false,
                ruby: Some(crate::formats::word_runs::Ruby {
                    reflow_breaks: None,
                    reading_styles: Vec::new(),
                    base_bytes: base.len(),
                    reading: "よ".into(),
                    size: Some(6.),
                    style: None,
                    gap: 0.,
                    alignment,
                }),
            };
            let spans = [
                Span {
                    range: 0..start,
                    ruby: None,
                    ..span.clone()
                },
                span.clone(),
                Span {
                    range: start + base.len()..text.len(),
                    ruby: None,
                    ..span
                },
            ];
            let (draws, _, _, _) = engine.shape_rich_lines(
                &text,
                &style,
                &spans,
                0.,
                0.,
                100.,
                Some(cosmic_text::Align::Left),
                &ParagraphFormat::default(),
                LineDistribution::Natural,
                None,
            );
            let mut left = f32::INFINITY;
            let mut right = f32::NEG_INFINITY;
            let mut reading = None;
            for draw in draws {
                if let Draw::Glyph(glyph) = draw {
                    match glyph.unicode.as_str() {
                        "よ" => reading = Some((glyph.x, glyph.x + glyph.advance)),
                        "前" | "後" => {}
                        _ => {
                            left = left.min(glyph.x);
                            right = right.max(glyph.x + glyph.advance);
                        }
                    }
                }
            }
            let (reading_left, reading_right) =
                reading.unwrap_or_else(|| panic!("{base} {alignment:?}: missing ruby glyph"));
            assert!(
                if right_edge {
                    (reading_right - right).abs() < 0.2
                } else {
                    (reading_left - left).abs() < 0.2
                },
                "{base} {alignment:?}: base {left}..{right}, reading {reading_left}..{reading_right}"
            );
        }
    }
}

#[test]
fn horizontal_group_wraps_together_across_font_spans() {
    let mut engine = TextEngine::default();
    let style = Style {
        size: 12.,
        wrap: true,
        ..Default::default()
    };
    let text = "山１２月";
    let start = "山".len();
    let end = "山１２".len();
    let span = |range, group| Span {
        range,
        style: style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: group,
        image: None,
        anchor: false,
        ruby: None,
    };
    let measure =
        |engine: &mut TextEngine, text| engine.shape_metrics(text, &style, 0., 0., 1000., 1000.).2;
    let width = (measure(&mut engine, text) + measure(&mut engine, "１２月")) / 2.;
    let shape = |engine: &mut TextEngine, group, width| {
        engine.shape_rich_lines(
            text,
            &style,
            &[
                span(0..start, None),
                span(start..end, group),
                span(end..text.len(), group),
            ],
            0.,
            0.,
            width,
            Some(cosmic_text::Align::Left),
            &ParagraphFormat::default(),
            LineDistribution::Natural,
            None,
        )
    };
    let (draws, _, _, lines) =
        engine.in_word_text_direction(true, |engine| shape(engine, Some(start), width));
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].source_start, start);
    let glyphs = draws[lines[1].range.clone()]
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert_eq!(glyphs, "１２月");
    let (draws, _, _, marked) = shape(&mut engine, Some(start), width);
    let (_, _, _, plain) = shape(&mut engine, None, width);
    let starts = |lines: &[ShapedLine]| {
        lines
            .iter()
            .map(|line| line.source_start)
            .collect::<Vec<_>>()
    };
    assert_eq!(starts(&marked), starts(&plain));
    assert_ne!(marked[1].source_start, start);
    assert!(
        draws
            .iter()
            .all(|draw| !matches!(draw, Draw::Glyph(glyph) if glyph.horizontal_in_vertical))
    );
    let narrow = measure(&mut engine, "１２月") * 0.8;
    let (compressed, _, _, lines) =
        engine.in_word_text_direction(true, |engine| shape(engine, Some(start), narrow));
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].source_start, start);
    let glyphs: Vec<_> = compressed[lines[1].range.clone()]
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.horizontal_in_vertical => Some(glyph),
            _ => None,
        })
        .collect();
    assert_eq!(
        glyphs
            .iter()
            .map(|glyph| glyph.unicode.as_str())
            .collect::<String>(),
        "１２月"
    );
    assert!(glyphs.iter().all(|glyph| glyph.size < style.size));
    assert!(lines[1].width <= narrow);
}

#[test]
fn adjacent_edge_aligned_ruby_leaves_a_gap() {
    use crate::formats::word_runs::Ruby;

    let mut engine = TextEngine::default();
    let style = Style::default();
    let text = "山川";
    let spans = [
        (0.."山".len(), "やまやま", RubyAlignment::End),
        ("山".len()..text.len(), "かわかわ", RubyAlignment::Left),
    ]
    .map(|(range, reading, alignment)| Span {
        ruby: Some(Ruby {
            reflow_breaks: None,
            reading_styles: Vec::new(),
            base_bytes: range.len(),
            reading: reading.into(),
            size: Some(12.),
            style: None,
            gap: 0.,
            alignment,
        }),
        range,
        style: style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor: false,
    });
    let (draws, _, _, _) = engine.shape_rich_lines(
        text,
        &style,
        &spans,
        0.,
        0.,
        150.,
        None,
        &ParagraphFormat::default(),
        LineDistribution::Natural,
        None,
    );
    let left_end = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "ま" => Some(glyph.x + glyph.advance),
            _ => None,
        })
        .max_by(f32::total_cmp)
        .unwrap();
    let right_start = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "か" => Some(glyph.x),
            _ => None,
        })
        .min_by(f32::total_cmp)
        .unwrap();
    assert!(right_start - left_end > 0.1, "{left_end}..{right_start}");
}

#[test]
fn distributed_line_preserves_snapped_character_grid() {
    let mut engine = TextEngine::default();
    let (draws, _, _, _) = engine.shape_rich_lines(
        "山川海",
        &Style::default(),
        &[],
        0.,
        0.,
        150.,
        Some(cosmic_text::Align::Left),
        &ParagraphFormat::default(),
        LineDistribution::Distributed,
        Some(WordTabs {
            first_indent: 0.,
            interval: 36.,
            character_grid: Some(CharacterGrid::Snap(20.)),
            word_decimal: true,
            implicit_decimal: false,
        }),
    );
    let positions: Vec<_> = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.x + glyph.advance),
            _ => None,
        })
        .collect();
    assert_eq!(positions.len(), 3);
    assert!((positions[2] - positions[0] - 40.).abs() < 1.);
}

#[test]
fn distributed_line_preserves_tab_positions() {
    let mut engine = TextEngine::default();
    let format = ParagraphFormat {
        tabs: vec![
            crate::model::TabStop {
                position: 60.,
                alignment: TabAlignment::Start,
                leader: None,
            },
            crate::model::TabStop {
                position: 120.,
                alignment: TabAlignment::End,
                leader: None,
            },
        ],
        ..Default::default()
    };
    let mut positions = |distribution| {
        let (draws, _, _, _) = engine.shape_rich_lines(
            "山\t川海",
            &Style::default(),
            &[],
            0.,
            0.,
            150.,
            Some(cosmic_text::Align::Left),
            &format,
            distribution,
            Some(WordTabs {
                first_indent: 0.,
                interval: 60.,
                character_grid: None,
                word_decimal: false,
                implicit_decimal: false,
            }),
        );
        draws
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "山" | "川" | "海") => {
                    Some(glyph.x)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let natural = positions(LineDistribution::Natural);
    assert_eq!(natural.len(), 3);
    assert!(natural[1] > 50.);
    let distributed = positions(LineDistribution::Distributed);
    assert_eq!(distributed[..2], natural[..2]);
    assert!(distributed[2] > natural[2] + 30.);
}

#[test]
fn distributed_first_line_respects_indents_and_keeps_the_right_edge() {
    let mut engine = TextEngine::default();
    for indent in [-18., 0., 24.] {
        let (draws, _, _, lines) = engine.shape_rich_lines(
            "山川海",
            &Style::default(),
            &[],
            30.,
            0.,
            150.,
            Some(cosmic_text::Align::Left),
            &ParagraphFormat::default(),
            LineDistribution::Distributed,
            Some(WordTabs {
                first_indent: indent,
                interval: 36.,
                character_grid: None,
                word_decimal: true,
                implicit_decimal: false,
            }),
        );
        let right = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "海" => Some(glyph.x + glyph.advance),
                _ => None,
            })
            .unwrap();
        assert!((right - 180.).abs() < 1., "{indent}: {right}");
        assert!((lines[0].width - (150. - indent)).abs() < 0.01);
    }
}

#[test]
fn distributed_mixed_line_keeps_arabic_word_spacing() {
    let mut engine = TextEngine::default();
    let mut measure = |distribution| {
        let (draws, _, _, _) = engine.shape_rich_lines(
            "山بنت川",
            &Style::default(),
            &[],
            0.,
            0.,
            150.,
            Some(cosmic_text::Align::Left),
            &ParagraphFormat::default(),
            distribution,
            None,
        );
        let mut arabic = Vec::new();
        let mut cjk = Vec::new();
        for draw in draws {
            if let Draw::Glyph(glyph) = draw {
                if matches!(glyph.unicode.as_str(), "山" | "川") {
                    cjk.push(glyph.x);
                } else if !glyph.unicode.is_empty() {
                    arabic.push(glyph.x);
                }
            }
        }
        arabic.sort_by(f32::total_cmp);
        assert_eq!(arabic.len(), 3);
        (arabic[2] - arabic[0], cjk[1] - cjk[0])
    };
    let (natural_word, natural_line) = measure(LineDistribution::Natural);
    let (distributed_word, distributed_line) = measure(LineDistribution::Distributed);
    assert!((natural_word - distributed_word).abs() < 0.01);
    assert!(distributed_line > natural_line + 50.);
}

#[test]
fn distributed_mixed_direction_line_preserves_visual_order() {
    let mut engine = TextEngine::default();
    let mut measure = |distribution| {
        let (draws, _, _, _) = engine.shape_rich_lines(
            "山אב川",
            &Style::default(),
            &[],
            0.,
            0.,
            150.,
            Some(cosmic_text::Align::Left),
            &ParagraphFormat::default(),
            distribution,
            None,
        );
        let mut glyphs: Vec<_> = draws
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph),
                _ => None,
            })
            .collect();
        glyphs.sort_by(|a, b| a.x.total_cmp(&b.x));
        let order: String = glyphs.iter().map(|glyph| glyph.unicode.as_str()).collect();
        let width = glyphs.last().unwrap().x - glyphs.first().unwrap().x;
        (order, width)
    };
    let (natural_order, natural_width) = measure(LineDistribution::Natural);
    let (distributed_order, distributed_width) = measure(LineDistribution::Distributed);
    assert_eq!(natural_order, "山בא川");
    assert_eq!(distributed_order, natural_order);
    assert!(distributed_width > natural_width + 50.);
}

#[test]
fn distributed_line_keeps_the_ruby_base_together() {
    use crate::formats::word_runs::Ruby;
    let mut engine = TextEngine::default();
    let style = Style::default();
    let text = "東東京";
    let start = "東".len();
    let base = Span {
        range: start..text.len(),
        style: style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor: false,
        ruby: Some(Ruby {
            reflow_breaks: None,
            reading_styles: Vec::new(),
            base_bytes: text.len() - start,
            reading: "とうきょう".into(),
            size: Some(5.),
            style: None,
            gap: 0.,
            alignment: RubyAlignment::Center,
        }),
    };
    let spans = [
        Span {
            range: 0..start,
            ruby: None,
            ..base.clone()
        },
        base,
    ];
    let (draws, _, _, _) = engine.shape_rich_lines(
        text,
        &style,
        &spans,
        0.,
        0.,
        150.,
        None,
        &ParagraphFormat::default(),
        LineDistribution::Distributed,
        None,
    );
    let bases: Vec<_> = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "東" | "京") => Some(glyph.x),
            _ => None,
        })
        .collect();
    assert_eq!(bases.len(), 3);
    assert!(bases[1] - bases[0] > 80.);
    assert!(bases[2] - bases[1] < 25.);
}

#[test]
fn ruby_reading_spacing_survives_single_style_fallback() {
    use crate::formats::word_runs::Ruby;
    let mut engine = TextEngine::default();
    let text = "東京";
    let base = Style {
        size: 20.,
        ..Style::default()
    };
    let mut measure = |spacing| {
        let (draws, _, _, _) = engine.shape_rich_lines(
            text,
            &base,
            &[Span {
                range: 0..text.len(),
                style: base.clone(),
                double_strike: false,
                underline_color: None,
                baseline_shift: 0.,
                highlight: None,
                hidden: false,
                ignore_character_grid: false,
                horizontal_in_vertical: None,
                image: None,
                anchor: false,
                ruby: Some(Ruby {
                    reflow_breaks: None,
                    reading_styles: Vec::new(),
                    base_bytes: text.len(),
                    reading: "とう".into(),
                    size: Some(6.),
                    style: Some(Style {
                        drawing_letter_spacing: spacing,
                        ..base.clone()
                    }),
                    gap: 0.,
                    alignment: RubyAlignment::Center,
                }),
            }],
            0.,
            0.,
            150.,
            None,
            &ParagraphFormat::default(),
            LineDistribution::Natural,
            None,
        );
        let origin = |text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        (origin("う") - origin("と"), origin("京") - origin("東"))
    };
    let (normal, base_gap) = measure(0.);
    let (expanded, expanded_base_gap) = measure(2.);
    let (condensed, condensed_base_gap) = measure(-1.);
    assert!((expanded - normal - 2.).abs() < 0.01);
    assert!((condensed - normal + 1.).abs() < 0.01);
    assert_eq!(expanded_base_gap, base_gap);
    assert_eq!(condensed_base_gap, base_gap);
}

#[test]
fn ruby_tracks_raised_and_lowered_base_text() {
    use crate::formats::word_runs::Ruby;
    let mut engine = TextEngine::default();
    let style = Style::default();
    let text = "山";
    let mut measure = |baseline_shift, size| {
        let (draws, _, _, lines) = engine.shape_rich_lines(
            text,
            &style,
            &[Span {
                range: 0..text.len(),
                style: style.clone(),
                double_strike: false,
                underline_color: None,
                baseline_shift,
                highlight: None,
                hidden: false,
                ignore_character_grid: false,
                horizontal_in_vertical: None,
                image: None,
                anchor: false,
                ruby: Some(Ruby {
                    reflow_breaks: None,
                    reading_styles: Vec::new(),
                    base_bytes: text.len(),
                    reading: "やま".into(),
                    size: Some(size),
                    style: None,
                    gap: 2.,
                    alignment: RubyAlignment::Center,
                }),
            }],
            0.,
            0.,
            150.,
            None,
            &ParagraphFormat::default(),
            LineDistribution::Natural,
            None,
        );
        let glyph = |value| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        (
            glyph("山").y - glyph("や").y,
            glyph("や").size,
            lines[0].height,
        )
    };
    let (normal, _, normal_height) = measure(0., 5.);
    assert!(normal > 0.);
    for shift in [-4., 4.] {
        assert!((measure(shift, 5.).0 - normal).abs() < 0.01);
    }
    let (_, scaled_size, scaled_height) = measure(0., 120.);
    assert!((5. ..120.).contains(&scaled_size));
    assert!((scaled_height - normal_height - (scaled_size - 5.) * 1.45).abs() < 0.01);
}

#[test]
fn ruby_keeps_only_the_annotated_part_of_a_word_together() {
    let mut engine = TextEngine::default();
    let mut buffer = Buffer::new(&mut engine.fonts, Metrics::new(12., 16.));
    buffer.set_text("ABCD", &Attrs::new(), Shaping::Advanced, None);
    let mut shaped = buffer.lines[0].shape(&mut engine.fonts, 8).clone();
    keep_inline_groups_together(&mut shaped, 0, std::slice::from_ref(&(1..3)));
    let starts: Vec<Vec<_>> = shaped
        .spans
        .iter()
        .flat_map(|span| &span.words)
        .map(|word| word.glyphs.iter().map(|glyph| glyph.start).collect())
        .collect();
    assert_eq!(starts, [vec![0], vec![1, 2], vec![3]]);
}

#[test]
fn word_wrap_keeps_a_space_and_its_combining_mark_together() {
    let text = "甲 \u{3099}東京";
    let cluster = "甲".len().."甲 \u{3099}".len();
    assert_eq!(
        graphemes_crossing_line_breaks(text).collect::<Vec<_>>(),
        std::slice::from_ref(&cluster)
    );
    let mut engine = TextEngine::default();
    let style = Style::default();
    let (_, _, _, lines) = engine.shape_rich_lines(
        text,
        &style,
        &[],
        0.,
        0.,
        style.size,
        None,
        &ParagraphFormat::default(),
        LineDistribution::Natural,
        None,
    );
    assert!(lines.len() > 1);
    assert!(
        lines
            .iter()
            .all(|line| { line.source_start <= cluster.start || line.source_start >= cluster.end })
    );
}

#[test]
fn disabling_kinsoku_allows_cjk_punctuation_at_the_start_of_a_line() {
    let mut engine = TextEngine::default();
    let line_breaks = |engine: &mut TextEngine, text: &str, kinsoku| {
        let format = ParagraphFormat {
            kinsoku: Some(kinsoku),
            ..Default::default()
        };
        let (_, _, _, lines) = engine.shape_rich_lines(
            text,
            &Style::default(),
            &[],
            0.,
            0.,
            23.,
            Some(cosmic_text::Align::Left),
            &format,
            LineDistribution::Natural,
            None,
        );
        lines
            .into_iter()
            .map(|line| line.source_start)
            .collect::<Vec<_>>()
    };
    for text in [
        "漢字、漢",
        "漢字、漢 AB CD",
        "漢字､漢",
        "漢字｡漢 AB CD",
        "漢字〱漢",
        "漢字〻漢",
    ] {
        assert_eq!(line_breaks(&mut engine, text, true)[1], "漢".len());
        let relaxed = line_breaks(&mut engine, text, false);
        assert_eq!(relaxed[1], "漢字".len());
        assert!(
            relaxed
                .iter()
                .all(|&start| !text[start..].starts_with(['B', 'D']))
        );
    }
}

#[test]
fn explicit_word_wrap_changes_the_line_boundary() {
    let mut engine = TextEngine::default();
    let style = Style {
        font: "monospace".into(),
        ..Default::default()
    };
    let one = engine
        .shape_metrics("AAAA B", &style, 0., 0., 1000., 1000.)
        .2;
    let two = engine
        .shape_metrics("AAAA BB", &style, 0., 0., 1000., 1000.)
        .2;
    assert!(two > one);
    let width = (one + two) / 2.;
    let first_line = |engine: &mut TextEngine, word_wrap| {
        let format = ParagraphFormat {
            word_wrap: Some(word_wrap),
            ..Default::default()
        };
        let (draws, _, _, lines) = engine.shape_rich_lines(
            "AAAA BBBB 漢字、",
            &style,
            &[],
            0.,
            0.,
            width,
            Some(cosmic_text::Align::Left),
            &format,
            LineDistribution::Natural,
            None,
        );
        assert!(lines.len() > 1);
        draws[lines[0].range.clone()]
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(first_line(&mut engine, true).trim(), "AAAA");
    assert!(first_line(&mut engine, false).contains('B'));
}

#[derive(Clone, Copy)]
pub(super) enum LineDistribution {
    Natural,
    CjkJustify,
    WordJustify { expand_soft_break: bool },
    Distributed,
    CellWords,
    CellJustify,
}

pub(super) struct WordTabs {
    pub first_indent: f32,
    pub interval: f32,
    pub character_grid: Option<CharacterGrid>,
    pub word_decimal: bool,
    pub implicit_decimal: bool,
}

pub(super) fn uses_implicit_decimal_tab(format: &ParagraphFormat, text: &str) -> bool {
    matches!(
        format.tabs.as_slice(),
        [TabStop {
            alignment: TabAlignment::Decimal,
            ..
        }]
    ) && !text.is_empty()
        && !text.contains('\t')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GridText {
    EastAsian,
    Latin,
    Natural,
}

fn grid_text(text: &str, glyph: &cosmic_text::ShapeGlyph) -> GridText {
    let Some(cluster) = text.get(glyph.start..glyph.end) else {
        return GridText::Natural;
    };
    let Some(c) = cluster.chars().next() else {
        return GridText::Natural;
    };
    if matches!(c as u32, 0x3000..=0x303f | 0xff01..=0xff60 | 0xffe0..=0xffe6)
        || (!matches!(c as u32, 0xff66..=0xff9f)
            && crate::formats::pptx::east_asian_script(cluster, None).is_some())
    {
        GridText::EastAsian
    } else if c.is_ascii_graphic() || {
        static LATIN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"^\p{Latin}").expect("Latin script property")
        });
        !c.is_ascii() && LATIN.is_match(cluster)
    } {
        GridText::Latin
    } else {
        GridText::Natural
    }
}

fn apply_character_grid(
    line: &mut cosmic_text::ShapeLine,
    text: &str,
    grid: CharacterGrid,
    runs: &[Span],
) {
    let ignores_grid = |glyph: &cosmic_text::ShapeGlyph| runs[glyph.metadata].ignore_character_grid;
    for span in &mut line.spans {
        for word in &mut span.words {
            for glyphs in word.glyphs.chunk_by_mut(|a, b| {
                (a.start, a.end) == (b.start, b.end)
                    || (matches!(grid, CharacterGrid::Snap(_))
                        && !ignores_grid(a)
                        && !ignores_grid(b)
                        && grid_text(text, a) == GridText::Latin
                        && grid_text(text, b) == GridText::Latin)
            }) {
                if glyphs.iter().any(ignores_grid) {
                    continue;
                }
                let size = |glyph: &cosmic_text::ShapeGlyph| {
                    glyph.metrics_opt.map_or(9., |metrics| metrics.font_size)
                };
                let width = glyphs
                    .iter()
                    .map(|glyph| glyph.x_advance * size(glyph))
                    .sum::<f32>();
                let extra = match grid {
                    CharacterGrid::Snap(pitch) => {
                        let allocated = match grid_text(text, &glyphs[0]) {
                            GridText::EastAsian => pitch,
                            GridText::Latin => (width / pitch).ceil().max(1.) * pitch,
                            GridText::Natural => continue,
                        };
                        let extra = allocated - width;
                        // Preserve the original glyph spacing inside a cluster or Latin word.
                        for glyph in glyphs.iter_mut() {
                            glyph.x_offset += extra / (2. * size(glyph));
                        }
                        extra
                    }
                    CharacterGrid::AddSpacing(spacing) => {
                        let first = &glyphs[0];
                        let Some(cluster) = text.get(first.start..first.end) else {
                            continue;
                        };
                        if width <= 0. || cluster.chars().any(char::is_control) {
                            continue;
                        }
                        (spacing * cluster.graphemes(true).count() as f32).max(-width + 0.1)
                    }
                };
                let last = glyphs.last_mut().unwrap();
                last.x_advance += extra / size(last);
            }
        }
    }
}

impl TextEngine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn shape_word_lines(
        &mut self,
        text: &str,
        style: &Style,
        spans: &[Span],
        x: f32,
        y: f32,
        width: f32,
        align: Option<cosmic_text::Align>,
        format: &ParagraphFormat,
    ) -> (Vec<Draw>, f32, f32, Vec<ShapedLine>) {
        self.shape_rich_lines(
            text,
            style,
            spans,
            x,
            y,
            width,
            align,
            format,
            LineDistribution::Natural,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn shape_rich_lines(
        &mut self,
        text: &str,
        style: &Style,
        spans: &[Span],
        x: f32,
        y: f32,
        width: f32,
        align: Option<cosmic_text::Align>,
        format: &ParagraphFormat,
        distribution: LineDistribution,
        tabs: Option<WordTabs>,
    ) -> (Vec<Draw>, f32, f32, Vec<ShapedLine>) {
        self.shape_rich_lines_with_ruby_placement(
            text,
            style,
            spans,
            x,
            y,
            width,
            align,
            format,
            distribution,
            tabs,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn shape_rich_lines_with_ruby_placement(
        &mut self,
        text: &str,
        style: &Style,
        spans: &[Span],
        x: f32,
        y: f32,
        width: f32,
        align: Option<cosmic_text::Align>,
        format: &ParagraphFormat,
        distribution: LineDistribution,
        tabs: Option<WordTabs>,
        fit_ruby_to_cell_ink: bool,
    ) -> (Vec<Draw>, f32, f32, Vec<ShapedLine>) {
        let implicit = tabs.as_ref().is_some_and(|tabs| tabs.implicit_decimal)
            && uses_implicit_decimal_tab(format, text);
        let virtual_text = implicit.then(|| format!("\t{text}"));
        let virtual_spans = (implicit && !spans.is_empty()).then(|| {
            let mut result = vec![Span {
                range: 0..1,
                style: style.clone(),
                double_strike: false,
                underline_color: None,
                baseline_shift: 0.,
                highlight: None,
                hidden: false,
                ignore_character_grid: true,
                horizontal_in_vertical: None,
                image: None,
                anchor: false,
                ruby: None,
            }];
            result.extend(spans.iter().cloned().map(|mut span| {
                span.range.start += 1;
                span.range.end += 1;
                span
            }));
            result
        });
        let text = virtual_text.as_deref().unwrap_or(text);
        let spans = virtual_spans.as_deref().unwrap_or(spans);
        let source_prefix = usize::from(implicit);
        let has_discretionary_hyphens = text.contains('\u{ad}');
        let line_height = format.line_height(style.size);
        let relax_kinsoku = style.wrap
            && format.kinsoku == Some(false)
            && text.chars().any(east_asian_break_character);
        let break_latin_words = style.wrap && format.word_wrap == Some(false);
        let inline_objects = spans.iter().any(|span| span.image.is_some() || span.anchor);
        let ruby_ranges: Vec<_> = spans
            .iter()
            .filter_map(|span| {
                Some(span.range.start..span.range.start + span.ruby.as_ref()?.base_bytes)
            })
            .collect();
        let side_ruby_ranges: Vec<_> = spans
            .iter()
            .filter_map(|span| {
                let ruby = span.ruby.as_ref()?;
                if self.word_vertical_layout
                    || !matches!(ruby.alignment, RubyAlignment::RightVertical)
                {
                    return None;
                }
                let size = ruby
                    .size
                    .unwrap_or_else(|| crate::model::default_ruby_size(span.style.size));
                let reading_width = ruby.reading_styles.iter().fold(size * 1.45, |width, run| {
                    width.max(run.size.unwrap_or(size) * 1.45 + run.baseline_shift.abs())
                });
                Some((
                    span.range.start..span.range.start + ruby.base_bytes,
                    reading_width + ruby.gap,
                ))
            })
            .collect();
        let mut horizontal_ranges =
            std::collections::BTreeMap::<usize, std::ops::Range<usize>>::new();
        for span in spans {
            if self.word_vertical_layout
                && let Some(group) = span.horizontal_in_vertical
            {
                horizontal_ranges
                    .entry(group)
                    .and_modify(|range| {
                        range.start = range.start.min(span.range.start);
                        range.end = range.end.max(span.range.end);
                    })
                    .or_insert_with(|| span.range.clone());
            }
        }
        let has_horizontal_groups = !horizontal_ranges.is_empty();
        let mut joined_ranges = ruby_ranges.clone();
        joined_ranges.extend(horizontal_ranges.into_values());
        if style.wrap {
            joined_ranges.extend(graphemes_crossing_line_breaks(text));
        }
        joined_ranges.sort_unstable_by_key(|range| range.start);
        let joined_ranges = joined_ranges.into_iter().fold(
            Vec::<std::ops::Range<usize>>::new(),
            |mut ranges, range| {
                if let Some(previous) = ranges.last_mut()
                    && range.start < previous.end
                {
                    previous.end = previous.end.max(range.end);
                } else {
                    ranges.push(range);
                }
                ranges
            },
        );
        let has_groups = !joined_ranges.is_empty();
        let join_iteration_marks =
            style.wrap && format.kinsoku != Some(false) && text.chars().any(iteration_mark);
        let custom_tabs = tabs.is_some()
            || format.word_right_to_left
            || style.reading_order != CellReadingOrder::Context
            || relax_kinsoku
            || break_latin_words
            || inline_objects
            || has_groups
            || (style.wrap && has_discretionary_hyphens)
            || join_iteration_marks;
        let first_indent = tabs.as_ref().map_or(0., |tabs| tabs.first_indent);
        let wrap_mode = word_wrap_mode(format);
        if spans.is_empty()
            && !custom_tabs
            && !has_discretionary_hyphens
            && wrap_mode == Wrap::WordOrGlyph
            && matches!(distribution, LineDistribution::Natural)
        {
            let mut resolved;
            let style = if style.font == "sans-serif"
                && let Family::Name(family) = word_family(&self.fonts, &style.font)
            {
                resolved = style.clone();
                resolved.font = family.to_owned();
                &resolved
            } else {
                style
            };
            return self.shape_lines(
                text,
                style,
                x,
                y,
                width,
                f32::MAX,
                align,
                line_height,
                false,
            );
        }
        let fallback;
        let spans = if spans.is_empty() {
            fallback = Span {
                range: 0..text.len(),
                style: style.clone(),
                double_strike: false,
                underline_color: None,
                baseline_shift: 0.,
                highlight: None,
                hidden: false,
                ignore_character_grid: false,
                horizontal_in_vertical: None,
                image: None,
                anchor: false,
                ruby: None,
            };
            std::slice::from_ref(&fallback)
        } else {
            spans
        };
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(style.size, line_height));
        buffer.set_size(Some(width.max(1.)), None);
        let wrap = if style.wrap { wrap_mode } else { Wrap::None };
        buffer.set_wrap(wrap);
        // Resolve fallback for complete grapheme clusters, including clusters
        // crossing XML run boundaries. Formatting still belongs to each run.
        let mut span_index = 0;
        let overrides = self
            .fallback
            .ranges_with_styles(&self.fonts, text, |start| {
                while span_index + 1 < spans.len() && start >= spans[span_index].range.end {
                    span_index += 1;
                }
                &spans[span_index].style
            });
        let mut pieces = Vec::new();
        for (index, span) in spans.iter().enumerate() {
            let mut cursor = span.range.start;
            let first = overrides.partition_point(|(range, _)| range.end <= span.range.start);
            for (range, name) in &overrides[first..] {
                if range.start >= span.range.end {
                    break;
                }
                let start = range.start.max(span.range.start);
                let end = range.end.min(span.range.end);
                if start >= end {
                    continue;
                }
                if cursor < start {
                    pieces.push((cursor..start, index, None));
                }
                pieces.push((start..end, index, Some(name.as_str())));
                cursor = end;
            }
            if cursor < span.range.end {
                pieces.push((cursor..span.range.end, index, None));
            }
        }
        buffer.set_rich_text(
            pieces.iter().map(|(range, index, family)| {
                let s = &spans[*index].style;
                (
                    &text[range.clone()],
                    Attrs::new()
                        .family(
                            family.map_or_else(|| word_family(&self.fonts, &s.font), Family::Name),
                        )
                        .weight(if s.bold { Weight::BOLD } else { Weight::NORMAL })
                        .style(if s.italic {
                            cosmic_text::Style::Italic
                        } else {
                            cosmic_text::Style::Normal
                        })
                        .metrics(Metrics::new(s.size, format.line_height(s.size)))
                        .letter_spacing(s.drawing_letter_spacing / s.size)
                        .metadata(*index),
                )
            }),
            &Attrs::new(),
            Shaping::Advanced,
            align,
        );
        if !custom_tabs {
            buffer.shape_until_scroll(&mut self.fonts, false);
        }
        let mut offsets = Vec::new();
        let mut offset = 0;
        for line in &buffer.lines {
            offsets.push(offset);
            offset += line.text().len() + line.ending().as_str().len();
        }
        let mut draws = Vec::new();
        let mut lines = Vec::new();
        let mut height = line_height;
        let mut measured_width: f32 = 0.;
        let mut custom_layouts = Vec::new();
        let mut leaders = Vec::new();
        let mut side_ruby_padding = Vec::new();
        if custom_tabs {
            use crate::header_footer::{TabStops, layout_wrapped_line, shape_paragraph_line};
            for (index, line) in buffer.lines.iter_mut().enumerate() {
                let order = if format.word_right_to_left {
                    CellReadingOrder::RightToLeft
                } else {
                    style.reading_order
                };
                let mut shaped = shape_paragraph_line(line, &mut self.fonts, order);
                if has_groups {
                    if relax_kinsoku || break_latin_words {
                        add_word_break_opportunities(
                            &mut shaped,
                            line.text(),
                            relax_kinsoku,
                            break_latin_words,
                        );
                    }
                    keep_inline_groups_together(&mut shaped, offsets[index], &joined_ranges);
                }
                if join_iteration_marks {
                    for span in &mut shaped.spans {
                        for word in std::mem::take(&mut span.words) {
                            if word
                                .glyphs
                                .first()
                                .and_then(|glyph| line.text().get(glyph.start..))
                                .and_then(|text| text.chars().next())
                                .is_some_and(iteration_mark)
                                && let Some(previous) =
                                    span.words.last_mut().filter(|word| !word.blank)
                            {
                                previous.glyphs.extend(word.glyphs);
                            } else {
                                span.words.push(word);
                            }
                        }
                    }
                }
                if let Some(grid) = tabs.as_ref().and_then(|tabs| tabs.character_grid) {
                    apply_character_grid(&mut shaped, line.text(), grid, spans);
                }
                if style.wrap && width > 0.001 && has_horizontal_groups {
                    fit_oversized_horizontal_groups(&mut shaped, spans, width, line_height);
                }
                if inline_objects {
                    for glyph in shaped
                        .spans
                        .iter_mut()
                        .flat_map(|span| &mut span.words)
                        .flat_map(|word| &mut word.glyphs)
                    {
                        if let Some(image) = &spans[glyph.metadata].image {
                            let [width, height] = image.bounds();
                            let [left, top, right, bottom] = image.effect_padding;
                            let height = height + top + bottom;
                            glyph.x_advance = width + left + right;
                            glyph.x_offset = 0.;
                            glyph.y_offset = 0.;
                            glyph.ascent = height;
                            glyph.descent = 0.;
                            glyph.font_monospace_em_width = None;
                            glyph.metrics_opt = Some(Metrics::new(1., height));
                        } else if spans[glyph.metadata].anchor {
                            glyph.x_advance = 0.;
                            glyph.y_advance = 0.;
                            glyph.ascent = 0.;
                            glyph.descent = 0.;
                            glyph.font_monospace_em_width = None;
                            glyph.metrics_opt = None;
                        }
                    }
                }
                if !side_ruby_ranges.is_empty() {
                    side_ruby_padding.push(reserve_side_ruby(
                        &mut shaped,
                        offsets[index],
                        &side_ruby_ranges,
                        style
                            .wrap
                            .then_some(width - if index == 0 { first_indent.max(0.) } else { 0. }),
                    ));
                }
                let rtl = shaped.rtl;
                let mut line_leaders = std::collections::BTreeMap::new();
                let break_advance = |glyphs: &[cosmic_text::LayoutGlyph], end| {
                    discretionary_hyphen(&self.fonts, line.text(), glyphs, end)
                        .map(|(_, _, _, advance)| advance)
                };
                custom_layouts.extend(
                    layout_wrapped_line(
                        shaped,
                        width,
                        if index == 0 { first_indent } else { 0. },
                        align.unwrap_or(cosmic_text::Align::Left),
                        line.text(),
                        Some(TabStops {
                            wrap,
                            custom: &format.tabs,
                            interval: tabs.as_ref().map_or(36., |tabs| tabs.interval),
                            hanging: first_indent < 0.,
                            relax_kinsoku: relax_kinsoku && !has_groups,
                            break_latin_words: break_latin_words && !has_groups,
                            word_decimal: tabs.as_ref().is_some_and(|tabs| tabs.word_decimal),
                        }),
                        &mut line_leaders,
                        (style.wrap && has_discretionary_hyphens)
                            .then_some(&break_advance as &crate::header_footer::BreakAdvance<'_>),
                    )
                    .into_iter()
                    .map(|layout| (index, rtl, layout)),
                );
                leaders.push(line_leaders);
            }
        }
        let layouts = if custom_tabs {
            let mut top = 0.;
            custom_layouts
                .iter()
                .map(|(index, rtl, layout)| {
                    let ink = layout.max_ascent + layout.max_descent;
                    let has_image = inline_objects
                        && layout
                            .glyphs
                            .iter()
                            .any(|glyph| spans[glyph.metadata].image.is_some());
                    let height = if has_image
                        && matches!(format.line, Some(ParagraphLineSpacing::Exact(_)))
                    {
                        line_height
                    } else {
                        let height = layout.line_height_opt.unwrap_or(line_height);
                        if has_image {
                            height.max(ink).max(line_height)
                        } else {
                            height
                        }
                    };
                    let run = cosmic_text::LayoutRun {
                        line_i: *index,
                        text: buffer.lines[*index].text(),
                        rtl: *rtl,
                        glyphs: &layout.glyphs,
                        decorations: &layout.decorations,
                        line_y: top + (height - ink) / 2. + layout.max_ascent,
                        line_top: top,
                        line_height: height,
                        line_w: layout.w,
                    };
                    top += height;
                    (run, layout)
                })
                .collect::<Vec<_>>()
        } else {
            buffer
                .layout_runs()
                .zip(
                    buffer
                        .lines
                        .iter()
                        .filter_map(|line| line.layout_opt())
                        .flatten(),
                )
                .collect()
        };
        let mut runs = layouts.into_iter().enumerate().peekable();
        let rubies: Vec<_> = spans
            .iter()
            .filter_map(|span| Some((span, span.ruby.as_ref()?)))
            .collect();
        let mut ruby_space = 0.;
        let mut ruby_boundaries = std::collections::HashMap::new();
        while let Some((index, (mut run, layout))) = runs.next() {
            if style.cell_script.direction() != 0
                && matches!(format.line, Some(ParagraphLineSpacing::Exact(_)))
                && let Some(size) = run
                    .glyphs
                    .iter()
                    .map(|glyph| glyph.font_size)
                    .reduce(f32::max)
                && size > 0.
                && size < style.size
            {
                // Keep the baseline of the full-size font before applying each script shift.
                run.line_y +=
                    (layout.max_ascent - layout.max_descent) * (style.size / size - 1.) / 2.;
            }
            let visible_glyphs = cell_direction_mark(style.reading_order)
                .filter(|&mark| run.text.starts_with(mark))
                .map(|mark| {
                    run.glyphs
                        .iter()
                        .filter(|glyph| glyph.end > mark.len_utf8())
                        .cloned()
                        .collect::<Vec<_>>()
                });
            if let Some(glyphs) = &visible_glyphs {
                run.glyphs = glyphs;
            }
            let discretionary = runs
                .peek()
                .filter(|(_, (next, _))| has_discretionary_hyphens && next.line_i == run.line_i)
                .and_then(|(_, (next, _))| next.glyphs.iter().map(|glyph| glyph.start).min())
                .and_then(|end| {
                    let (start, source, id, advance) =
                        discretionary_hyphen(&self.fonts, run.text, run.glyphs, end)?;
                    let mut glyphs = run.glyphs.to_vec();
                    let mut hyphen = source.clone();
                    glyphs.retain(|glyph| glyph.start != start || glyph.end != end);
                    let rtl = source.level.is_rtl();
                    hyphen.x = if rtl {
                        source.x - advance
                    } else {
                        source.x + source.w
                    };
                    hyphen.start = start;
                    hyphen.end = end;
                    hyphen.glyph_id = id;
                    hyphen.w = advance;
                    hyphen.x_offset = 0.;
                    hyphen.y_offset = 0.;
                    let shift = match align {
                        Some(cosmic_text::Align::Center) => {
                            if rtl {
                                advance / 2.
                            } else {
                                -advance / 2.
                            }
                        }
                        Some(cosmic_text::Align::Right) if !rtl => -advance,
                        Some(cosmic_text::Align::Left) if rtl => advance,
                        _ => 0.,
                    };
                    if rtl {
                        glyphs.insert(0, hyphen);
                    } else {
                        glyphs.push(hyphen);
                    }
                    for glyph in &mut glyphs {
                        glyph.x += shift;
                    }
                    Some((glyphs, advance))
                });
            if let Some((glyphs, advance)) = &discretionary {
                run.glyphs = glyphs;
                run.line_w += advance;
            }
            let indent = if index == 0 { first_indent } else { 0. };
            let indent_shift = if format.word_right_to_left {
                0.
            } else {
                indent
            };
            let x = x + indent_shift;
            let available_width = width - indent;
            let last_tab = leaders.get(run.line_i).and_then(|tabs| {
                run.glyphs
                    .iter()
                    .filter_map(|glyph| {
                        let &(alignment, _) = tabs.get(&glyph.start)?;
                        Some((glyph.end, alignment))
                    })
                    .max_by_key(|&(end, _)| end)
            });
            let fixed_tab_fields =
                last_tab.is_some_and(|(_, alignment)| run.rtl || alignment != TabAlignment::Start);
            let snapped_to_grid = tabs
                .as_ref()
                .is_some_and(|tabs| matches!(tabs.character_grid, Some(CharacterGrid::Snap(_))));
            let wrapped = runs
                .peek()
                .is_some_and(|(_, (next, _))| next.line_i == run.line_i);
            let expanded = match distribution {
                _ if fixed_tab_fields || snapped_to_grid => None,
                LineDistribution::WordJustify { expand_soft_break }
                    if wrapped
                        || (expand_soft_break
                            && text
                                .get(offsets[run.line_i] + run.text.len()..)
                                .is_some_and(|suffix| suffix.starts_with(['\r', '\n']))) =>
                {
                    let after = last_tab.map(|(end, _)| end);
                    let source = offsets[run.line_i];
                    let outside_ruby = |start, end| {
                        let index =
                            ruby_ranges.partition_point(|range| range.end <= source + start);
                        ruby_ranges
                            .get(index)
                            .is_none_or(|range| source + end <= range.start)
                    };
                    let with_spaces = if !wrapped {
                        crate::header_footer::expand_soft_line(
                            &run,
                            available_width,
                            after,
                            |glyph| outside_ruby(glyph.start, glyph.end),
                        )
                    } else {
                        None
                    };
                    with_spaces.or_else(|| {
                        // A zero-width anchor stays with the character following it.
                        let anchor_ends: std::collections::BTreeSet<_> = run
                            .glyphs
                            .iter()
                            .filter(|glyph| spans[glyph.metadata].anchor)
                            .map(|glyph| glyph.end)
                            .collect();
                        super::expand_cjk_line(
                            run.text,
                            run.glyphs,
                            available_width - run.line_w,
                            after,
                            |boundary| {
                                outside_ruby(boundary, boundary) && !anchor_ends.contains(&boundary)
                            },
                        )
                    })
                }
                LineDistribution::Distributed
                | LineDistribution::CellWords
                | LineDistribution::CellJustify
                    if matches!(distribution, LineDistribution::Distributed)
                        || style.justify_last_line
                        || runs.peek().is_some() =>
                {
                    expand_line_at(
                        run.text,
                        run.glyphs,
                        available_width - run.line_w,
                        distribution,
                        |at| {
                            if last_tab.is_some_and(|(end, _)| at <= end) {
                                return false;
                            }
                            let at = at + offsets[run.line_i];
                            let index = ruby_ranges.partition_point(|range| range.end <= at);
                            ruby_ranges.get(index).is_none_or(|range| at <= range.start)
                        },
                    )
                }
                LineDistribution::CjkJustify
                    if last_tab.is_none()
                        && runs
                            .peek()
                            .is_some_and(|(_, (next, _))| next.line_i == run.line_i) =>
                {
                    expand_line(
                        run.text,
                        run.glyphs,
                        available_width - run.line_w,
                        distribution,
                    )
                }
                _ => None,
            };
            let glyphs = expanded.as_deref().unwrap_or(run.glyphs);
            let padding = side_ruby_padding.get(run.line_i);
            let side_ruby_glyphs = padding
                .filter(|padding| !padding.is_empty())
                .map(|padding| {
                    let mut glyphs = glyphs.to_vec();
                    // The advance was widened for wrapping. The base glyph and
                    // its decorations still use the original advance.
                    for glyph in &mut glyphs {
                        if let Some(padding) = padding.get(&glyph.start) {
                            glyph.w = (glyph.w - padding).max(0.);
                        }
                    }
                    glyphs
                });
            let glyphs = side_ruby_glyphs.as_deref().unwrap_or(glyphs);
            let mut readings = Vec::new();
            if !rubies.is_empty()
                && let (Some(first), Some(last)) = (
                    glyphs.iter().map(|glyph| glyph.start).min(),
                    glyphs.iter().map(|glyph| glyph.end).max(),
                )
            {
                let offset = offsets[run.line_i];
                let first = first + offset;
                let last = last + offset;
                let start = rubies
                    .partition_point(|(span, ruby)| span.range.start + ruby.base_bytes <= first);
                for &(span, ruby) in &rubies[start..] {
                    if span.range.start >= last {
                        break;
                    }
                    let end = span.range.start + ruby.base_bytes;
                    let reading = if span.range.start >= first && end <= last {
                        0..ruby.reading.len()
                    } else {
                        let Some(base) = text.get(span.range.start..end) else {
                            continue;
                        };
                        let breaks = ruby.reflow_breaks.as_deref().unwrap_or_else(|| {
                            ruby_boundaries
                                .entry(span.range.start)
                                .or_insert_with(|| ruby_breaks(base, &ruby.reading))
                        });
                        ruby_reading_range(
                            breaks,
                            first.saturating_sub(span.range.start)
                                ..last.min(end) - span.range.start,
                        )
                    };
                    if reading.is_empty() {
                        continue;
                    }
                    let mut left = f32::INFINITY;
                    let mut right = f32::NEG_INFINITY;
                    let mut shift = f32::NEG_INFINITY;
                    let mut first_glyph = None;
                    let mut side = false;
                    for glyph in glyphs.iter().filter(|glyph| {
                        offset + glyph.start < end && offset + glyph.end > span.range.start
                    }) {
                        left = left.min(glyph.x);
                        right = right.max(glyph.x + glyph.w);
                        shift = shift.max(spans[glyph.metadata].baseline_shift);
                        side |= padding.is_some_and(|padding| padding.contains_key(&glyph.start));
                        if first_glyph.is_none_or(|(start, _)| glyph.start < start) {
                            first_glyph = Some((glyph.start, glyph.level.is_rtl()));
                        }
                    }
                    if left < right {
                        let style = ruby_reading_style(ruby, &span.style);
                        let alignment = match (ruby.alignment, first_glyph) {
                            (RubyAlignment::RightVertical, _) if self.word_vertical_layout => {
                                RubyAlignment::End
                            }
                            (RubyAlignment::RightVertical, _) if !side => RubyAlignment::Center,
                            (RubyAlignment::Start, Some((_, true))) => RubyAlignment::End,
                            (RubyAlignment::End, Some((_, true))) => RubyAlignment::Start,
                            (alignment, _) => alignment,
                        };
                        readings.push((left, right, style, ruby, reading, shift, alignment));
                    }
                }
            }
            let mut reading_height: f32 = 0.;
            let mut side_ruby_height: f32 = 0.;
            measured_width = measured_width.max(if expanded.is_some() {
                available_width
            } else {
                run.line_w
            });
            let start = draws.len();
            let mut ruby_draws = Vec::new();
            let mut side_draws = Vec::new();
            // Keep the existing line spacing for uniform text. With mixed sizes,
            // the largest run can introduce extra leading above every reading.
            let cell_parent_top = if fit_ruby_to_cell_ink
                && !readings.is_empty()
                && glyphs.first().is_some_and(|first| {
                    glyphs.iter().any(|glyph| glyph.font_size != first.font_size)
                })
            {
                glyphs
                    .iter()
                    .filter_map(|glyph| {
                        glyph_vertical_ink(
                            &self.fonts,
                            glyph.font_id,
                            glyph.glyph_id,
                            glyph.font_size,
                        )
                        .map(|(top, _)| {
                            run.line_y - run.line_top + glyph.y
                                - glyph.y_offset * glyph.font_size
                                - spans[glyph.metadata].baseline_shift
                                + top
                        })
                    })
                    .reduce(f32::min)
            } else {
                None
            };
            readings.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (index, (left, right, style, ruby, range, shift, alignment)) in
                readings.iter().enumerate()
            {
                let offset = range.start;
                let reading = &ruby.reading[range.clone()];
                let fallback = [Span {
                    range: 0..reading.len(),
                    style: style.clone(),
                    double_strike: false,
                    underline_color: None,
                    baseline_shift: 0.,
                    highlight: None,
                    hidden: false,
                    ignore_character_grid: false,
                    horizontal_in_vertical: None,
                    image: None,
                    anchor: false,
                    ruby: None,
                }];
                let formatted = ruby.reading_styles.iter().filter_map(|source| {
                    let start = source.range.start.max(offset);
                    let end = source.range.end.min(offset + reading.len());
                    (start < end).then(|| {
                        let mut size = source.size.unwrap_or(style.size);
                        let mut baseline_shift = source.baseline_shift;
                        crate::formats::word_runs::apply_script(
                            &mut size,
                            &mut baseline_shift,
                            source.script,
                        );
                        Span {
                            range: start - offset..end - offset,
                            style: Style {
                                size,
                                wrap: false,
                                ..source.style.clone()
                            },
                            double_strike: source.double_strike,
                            underline_color: source.underline_color,
                            baseline_shift,
                            highlight: source.highlight,
                            hidden: false,
                            ignore_character_grid: false,
                            horizontal_in_vertical: None,
                            image: None,
                            anchor: false,
                            ruby: None,
                        }
                    })
                });
                let mut spans = Vec::new();
                let mut cursor = 0;
                for span in formatted {
                    if cursor < span.range.start {
                        spans.push(Span {
                            range: cursor..span.range.start,
                            ..fallback[0].clone()
                        });
                    }
                    cursor = span.range.end;
                    spans.push(span);
                }
                if !spans.is_empty() && cursor < reading.len() {
                    spans.push(Span {
                        range: cursor..reading.len(),
                        ..fallback[0].clone()
                    });
                }
                let (reading_draws, shaped_height, reading_width) = if spans.is_empty() {
                    self.shape_metrics_aligned(
                        reading,
                        style,
                        0.,
                        0.,
                        f32::MAX,
                        f32::MAX,
                        Some(cosmic_text::Align::Left),
                    )
                } else {
                    let (draws, height, width, _) = self.shape_rich_lines(
                        reading,
                        style,
                        &spans,
                        0.,
                        0.,
                        f32::MAX,
                        Some(cosmic_text::Align::Left),
                        &ParagraphFormat::default(),
                        LineDistribution::Natural,
                        None,
                    );
                    (draws, height, width)
                };
                if matches!(alignment, RubyAlignment::RightVertical) {
                    let bottom = style.size * 0.2 - shift;
                    let top = bottom - reading_width;
                    let baseline = run.line_y - run.line_top;
                    let x = x + right + ruby.gap + shaped_height;
                    side_draws.extend(reading_draws.into_iter().filter_map(|draw| {
                        self.rotate_word_vertical_draw(draw, &|[u, v]| [x - v, top + u], 90., true)
                            .ok()
                    }));
                    side_ruby_height = side_ruby_height.max((-top - baseline).max(0.));
                    continue;
                }
                let center = (left + right) / 2.;
                // Leave room at shared boundaries for glyphs that overhang
                // their advances. Cap the inset for narrow base characters.
                let inset = (style.size * 0.05).min((right - left) * 0.125).min(0.5);
                let lower = index.checked_sub(1).map_or(0., |previous| {
                    ((readings[previous].1 + left) / 2. + inset).min(center)
                });
                let upper = readings
                    .get(index + 1)
                    .map_or(available_width.max(*right), |next| {
                        ((right + next.0) / 2. - inset).max(center)
                    });
                let left_anchor = left.max(lower);
                let right_anchor = right.min(upper);
                // At a line edge, shift a centered reading into the line
                // before reducing its size. The neighboring ruby still
                // limits how far it can shift.
                let shift_at_edge = matches!(alignment, RubyAlignment::Center)
                    && ((index == 0 && center - reading_width / 2. < lower)
                        || (index + 1 == readings.len() && center + reading_width / 2. > upper));
                let available = match alignment {
                    RubyAlignment::LineLeft => available_width,
                    RubyAlignment::Left | RubyAlignment::Start => upper - left_anchor,
                    RubyAlignment::Center if shift_at_edge => upper - lower,
                    RubyAlignment::Center => 2. * (center - lower).min(upper - center),
                    RubyAlignment::End => right_anchor - lower,
                    RubyAlignment::DistributeLetter | RubyAlignment::DistributeSpace => {
                        right_anchor - left_anchor
                    }
                    RubyAlignment::RightVertical => unreachable!(),
                };
                let scale = if reading_width > 0. && available > 0. {
                    (available / reading_width).min(1.)
                } else {
                    1.
                };
                let reading_width = reading_width * scale;
                if matches!(alignment, RubyAlignment::LineLeft) {
                    measured_width = measured_width.max(reading_width);
                }
                let size = spans
                    .iter()
                    .map(|span| span.style.size)
                    .reduce(f32::max)
                    .unwrap_or(style.size);
                let above = spans
                    .iter()
                    .map(|span| span.baseline_shift)
                    .fold(0., f32::max);
                let below = spans
                    .iter()
                    .map(|span| -span.baseline_shift)
                    .fold(0., f32::max);
                let vertical_placement = |fonts: &FontSystem, draws: &[Draw]| {
                    let bounds = cell_parent_top.and_then(|parent_top| {
                        let (top, bottom) = draws
                            .iter()
                            .filter_map(|draw| match draw {
                                Draw::Glyph(glyph) => {
                                    glyph_vertical_ink(fonts, glyph.font, glyph.id, glyph.size)
                                        .map(|(top, bottom)| (glyph.y + top, glyph.y + bottom))
                                }
                                _ => None,
                            })
                            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
                        let dy = parent_top - bottom * scale - ruby.gap - 0.5;
                        Some((dy, (-dy - top * scale).max(0.)))
                    });
                    bounds.unwrap_or((
                        -(size * 1.45 + below) * scale - ruby.gap - shift,
                        (size * 1.45 + above + below) * scale + ruby.gap + shift.max(0.),
                    ))
                };
                let distribution_width = right_anchor - left_anchor;
                if matches!(
                    alignment,
                    RubyAlignment::DistributeLetter | RubyAlignment::DistributeSpace
                ) && let slack = distribution_width - reading_width
                    && scale == 1.
                    && slack > 0.
                {
                    let count = reading.graphemes(true).count();
                    if count > 1 {
                        let padding = if matches!(alignment, RubyAlignment::DistributeSpace) {
                            slack / (2. * count as f32)
                        } else {
                            0.
                        };
                        let (distributed, _, _, _) = self.shape_rich_lines(
                            reading,
                            style,
                            if spans.is_empty() { &fallback } else { &spans },
                            x + left_anchor + padding,
                            0.,
                            distribution_width - 2. * padding,
                            Some(cosmic_text::Align::Left),
                            &ParagraphFormat::default(),
                            LineDistribution::Distributed,
                            None,
                        );
                        let (dy, reserve) = vertical_placement(&self.fonts, &distributed);
                        reading_height = reading_height.max(reserve);
                        ruby_draws.extend(
                            distributed
                                .into_iter()
                                .map(|draw| transform_draw(draw, 1., 0., dy)),
                        );
                        continue;
                    }
                }
                let dx = x + match alignment {
                    RubyAlignment::LineLeft => 0.,
                    RubyAlignment::Left | RubyAlignment::Start => left_anchor,
                    RubyAlignment::Center if shift_at_edge => (center - reading_width / 2.)
                        .min(upper - reading_width)
                        .max(lower),
                    RubyAlignment::Center => center - reading_width / 2.,
                    RubyAlignment::DistributeLetter | RubyAlignment::DistributeSpace => {
                        left_anchor + (distribution_width - reading_width) / 2.
                    }
                    RubyAlignment::End => right_anchor - reading_width,
                    RubyAlignment::RightVertical => unreachable!(),
                };
                let (dy, reserve) = vertical_placement(&self.fonts, &reading_draws);
                reading_height = reading_height.max(reserve);
                ruby_draws.extend(
                    reading_draws
                        .into_iter()
                        .map(|draw| transform_draw(draw, scale, dx, dy)),
                );
            }
            let reading_height = reading_height.max(side_ruby_height);
            run.line_top += ruby_space;
            run.line_y += ruby_space + reading_height;
            run.line_height += reading_height;
            ruby_space += reading_height;
            height = height.max(run.line_top + run.line_height);
            for tab in &format.tabs {
                if tab.alignment == TabAlignment::Bar {
                    let origin = x - indent_shift;
                    let bar = origin
                        + if run.rtl {
                            width - tab.position
                        } else {
                            tab.position
                        };
                    draws.push(Draw::Line {
                        x: bar,
                        y: y + run.line_top,
                        x2: bar,
                        y2: y + run.line_top + run.line_height,
                        width: 0.5,
                        color: style.color,
                    });
                }
            }
            if let Some(leaders) = leaders.get(run.line_i) {
                for glyph in glyphs {
                    if let Some(draw) = leaders.get(&glyph.start).and_then(|(_, leader)| {
                        (*leader)?.draw(glyph, x, y + run.line_y, spans[glyph.metadata].style.color)
                    }) {
                        draws.push(draw);
                    }
                }
            }
            let mut horizontal_groups = std::collections::BTreeMap::<usize, (f32, f32)>::new();
            for glyph in glyphs {
                if self.word_vertical_layout
                    && let Some(group) = spans[glyph.metadata].horizontal_in_vertical
                {
                    horizontal_groups
                        .entry(group)
                        .and_modify(|(left, right)| {
                            *left = left.min(glyph.x);
                            *right = right.max(glyph.x + glyph.w);
                        })
                        .or_insert((glyph.x, glyph.x + glyph.w));
                }
            }
            for chunk in glyphs.chunk_by(|a, b| a.metadata == b.metadata) {
                let Some(first) = chunk.first() else { continue };
                let span = &spans[first.metadata];
                if span.image.is_some() || span.anchor {
                    continue;
                }
                let s = &span.style;
                if span.highlight.is_none() && s.underline == "none" && !s.strike {
                    continue;
                }
                let metrics = self
                    .fonts
                    .db()
                    .with_face_data(first.font_id, |data, index| {
                        let face = ttf_parser::Face::parse(data, index).ok()?;
                        let unit = first.font_size / face.units_per_em() as f32;
                        Some((
                            face.underline_metrics()
                                .map(|m| (m.position as f32 * unit, m.thickness as f32 * unit)),
                            face.strikeout_metrics()
                                .map(|m| (m.position as f32 * unit, m.thickness as f32 * unit)),
                            (
                                face.ascender() as f32 * unit,
                                face.descender() as f32 * unit,
                            ),
                        ))
                    })
                    .flatten();
                let left = chunk.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                let right = chunk
                    .iter()
                    .map(|g| g.x + g.w)
                    .fold(f32::NEG_INFINITY, f32::max);
                let baseline = y + run.line_y - span.baseline_shift;
                let pivot = if self.word_vertical_layout {
                    span.horizontal_in_vertical
                        .and_then(|group| horizontal_groups.get(&group))
                        .map(|&(left, right)| {
                            [x + (left + right) / 2., baseline - first.font_size * 0.35]
                        })
                } else {
                    None
                };
                let point = |[px, py]: [f32; 2]| {
                    if let Some([cx, cy]) = pivot {
                        // Counterrotate the decoration before the page rotates the column.
                        [cx + (py - cy), cy - (px - cx)]
                    } else {
                        [px, py]
                    }
                };
                if let Some(color) = span.highlight
                    && color[3] != 0
                    && right > left
                {
                    let (ascent, descent) = metrics
                        .map_or((first.font_size * 0.8, -first.font_size * 0.2), |metrics| {
                            metrics.2
                        });
                    let left = x + left;
                    let right = x + right;
                    let top = baseline - ascent;
                    let bottom = baseline - descent;
                    draws.push(Draw::Path {
                        commands: vec![
                            PathCommand::Move(point([left, top])),
                            PathCommand::Line(point([right, top])),
                            PathCommand::Line(point([right, bottom])),
                            PathCommand::Line(point([left, bottom])),
                            PathCommand::Close,
                        ],
                        fill: Some(color),
                        stroke: None,
                    });
                }
                let mut line = |left: f32,
                                right: f32,
                                position: f32,
                                thickness: f32,
                                color,
                                underline: &str| {
                    let [x1, y1] = point([x + left, baseline - position]);
                    let [x2, y2] = point([x + right, baseline - position]);
                    if styled_underline(&mut draws, underline, thickness, color, [x1, y1, x2, y2]) {
                        return;
                    }
                    draws.push(Draw::Line {
                        x: x1,
                        y: y1,
                        x2,
                        y2,
                        width: thickness.max(0.3),
                        color,
                    })
                };
                if s.underline != "none" {
                    let (position, thickness) = metrics
                        .and_then(|m| m.0)
                        .unwrap_or((-s.size * 0.1, s.size * 0.05));
                    let color = span.underline_color.unwrap_or(s.color);
                    if s.underline == "words" {
                        let whitespace = |glyph: &cosmic_text::LayoutGlyph| {
                            run.text
                                .get(glyph.start..glyph.end)
                                .is_none_or(|text| text.chars().all(char::is_whitespace))
                        };
                        for word in chunk.chunk_by(|a, b| whitespace(a) == whitespace(b)) {
                            if !whitespace(&word[0]) {
                                let start = word.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                                let end = word
                                    .iter()
                                    .map(|g| g.x + g.w)
                                    .fold(f32::NEG_INFINITY, f32::max);
                                line(start, end, position, thickness, color, "");
                            }
                        }
                    } else {
                        line(left, right, position, thickness, color, &s.underline);
                    }
                    if matches!(s.underline.as_str(), "double" | "doubleAccounting") {
                        line(
                            left,
                            right,
                            position - thickness.max(0.3) * 2.5,
                            thickness,
                            color,
                            "",
                        );
                    }
                }
                if s.strike {
                    let (position, thickness) = metrics
                        .and_then(|m| m.1)
                        .unwrap_or((s.size * 0.3, s.size * 0.05));
                    line(left, right, position, thickness, s.color, "");
                    if span.double_strike {
                        line(
                            left,
                            right,
                            position - thickness.max(0.3) * 2.5,
                            thickness,
                            s.color,
                            "",
                        );
                    }
                }
            }
            let carriers = cluster_carriers(glyphs);
            let mut anchors = Vec::new();
            for (index, g) in glyphs.iter().enumerate() {
                if implicit && run.line_i == 0 && g.start == 0 {
                    continue;
                }
                if spans[g.metadata].anchor {
                    anchors.push((
                        (offsets[run.line_i] + g.start).saturating_sub(source_prefix),
                        x + g.x,
                    ));
                    continue;
                }
                if let Some(image) = &spans[g.metadata].image {
                    let [width, height] = image.bounds();
                    let [left, _, _, bottom] = image.effect_padding;
                    draws.push(Draw::Image {
                        x: x + g.x + left + (width - image.width) / 2.,
                        y: y + run.line_y - bottom - (height + image.height) / 2.,
                        w: image.width,
                        h: image.height,
                        rotation: image.rotation,
                        image: image.image.clone(),
                    });
                    continue;
                }
                let (carrier, advance) = carriers[&(g.start, g.end)];
                let horizontal_group = spans[g.metadata]
                    .horizontal_in_vertical
                    .and_then(|group| horizontal_groups.get(&group));
                draws.push(Draw::Glyph(Glyph {
                    font: g.font_id,
                    id: g.glyph_id,
                    x: x + g.x + g.x_offset * g.font_size,
                    y: y + run.line_y + g.y
                        - g.y_offset * g.font_size
                        - spans[g.metadata].baseline_shift,
                    size: g.font_size,
                    color: spans[g.metadata].style.color,
                    unicode: if carrier == index {
                        run.text.get(g.start..g.end).unwrap_or("").into()
                    } else {
                        String::new()
                    },
                    advance: if carrier == index { advance } else { 0. },
                    horizontal_in_vertical: horizontal_group.is_some(),
                    upright_center: horizontal_group
                        .map(|&(left, right)| {
                            [
                                (left + right) / 2. - g.x - g.x_offset * g.font_size,
                                g.y_offset * g.font_size - g.font_size * 0.35,
                            ]
                        })
                        .or_else(|| {
                            upright_cluster_center(
                                run.text.get(g.start..g.end).unwrap_or(""),
                                g,
                                &glyphs[carrier],
                                advance,
                            )
                            .map(|[dx, dy]| {
                                [
                                    dx,
                                    dy + spans[g.metadata].baseline_shift
                                        - spans[glyphs[carrier].metadata].baseline_shift,
                                ]
                            })
                        }),
                    weight: g.font_weight,
                    rotation: 0.,
                    mirrored: false,
                    affine: None,
                    cache_flags: g.cache_key_flags,
                    outline: false,
                }));
            }
            // Consumers that locate the body baseline use the first text glyph.
            draws.extend(
                ruby_draws
                    .into_iter()
                    .map(|draw| transform_draw(draw, 1., 0., y + run.line_top + reading_height)),
            );
            draws.extend(
                side_draws
                    .into_iter()
                    .map(|draw| transform_draw(draw, 1., 0., y + run.line_y)),
            );
            lines.push(ShapedLine {
                anchors,
                width: if expanded.is_some() {
                    available_width
                } else {
                    run.line_w
                },
                rtl: run.rtl,
                source_start: (offsets[run.line_i]
                    + run.glyphs.iter().map(|g| g.start).min().unwrap_or(0))
                .saturating_sub(source_prefix),
                range: start..draws.len(),
                top: run.line_top,
                height: run.line_height,
                ink_height: layout.max_ascent + layout.max_descent + reading_height,
                reading_height,
            });
        }
        (draws, height, measured_width, lines)
    }
}

fn ruby_reading_style(ruby: &crate::formats::word_runs::Ruby, base: &Style) -> Style {
    let mut style = ruby.style.as_ref().unwrap_or(base).clone();
    style.size = ruby
        .size
        .unwrap_or_else(|| crate::model::default_ruby_size(base.size));
    style.wrap = false;
    style.reading_order = CellReadingOrder::Context;
    if ruby.style.is_none() {
        style.underline = "none".into();
        style.strike = false;
    }
    style
}

pub(super) fn reflow_spans(spans: &[Span], text: &str, boundary: usize) -> Vec<Span> {
    slice_with_ruby(spans, text, boundary..text.len())
}

pub(super) fn slice_with_ruby(
    spans: &[Span],
    text: &str,
    range: std::ops::Range<usize>,
) -> Vec<Span> {
    let mut sliced = crate::formats::word_runs::slice(spans, range.clone());
    for original in spans {
        let Some(ruby) = &original.ruby else { continue };
        let start = original.range.start;
        let end = start + ruby.base_bytes;
        let from = start.max(range.start);
        let to = end.min(range.end);
        if from >= to || (from == start && to == end) {
            continue;
        }
        let anchor = from - range.start;
        let index = sliced.partition_point(|span| span.range.start < anchor);
        let (Some(base), Some(span)) = (text.get(start..end), sliced.get_mut(index)) else {
            continue;
        };
        if span.range.start != anchor {
            continue;
        }
        if let Some(mut fragment) = ruby.fragment(base, from - start..to - start) {
            // Resolve defaults against the original anchor, not the continuation.
            let style = ruby_reading_style(ruby, &original.style);
            fragment.size = Some(style.size);
            fragment.style = Some(style);
            span.ruby = Some(fragment);
        }
    }
    sliced
}

#[test]
fn wrapped_ruby_does_not_assign_reading_to_bidirectional_controls() {
    let reading = "がっこう";
    for controls in ["\u{2068}\u{2069}", "\u{202b}\u{202c}", "\u{061c}"] {
        let base = format!("学{controls}校");
        let second = "学".len() + controls.len();
        let breaks = ruby_breaks(&base, reading);
        assert_eq!(&reading[ruby_reading_range(&breaks, 0.."学".len())], "がっ");
        assert_eq!(
            &reading[ruby_reading_range(&breaks, second..base.len())],
            "こう"
        );
    }
}

#[test]
fn wrapped_ruby_fragments_keep_complete_reading_graphemes() {
    let reading = "か\u{3099}っこう";
    let boundaries = ruby_breaks("学校", reading);
    assert_eq!(
        &reading[ruby_reading_range(&boundaries, 0.."学".len())],
        "か\u{3099}っ"
    );
    assert_eq!(
        &reading[ruby_reading_range(&boundaries, "学".len().."学校".len())],
        "こう"
    );
    let spans = [Span {
        range: 0.."学校".len(),
        style: Style::default(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor: false,
        ruby: Some(crate::formats::word_runs::Ruby {
            reflow_breaks: None,
            reading_styles: vec![crate::formats::word_runs::RubyReadingStyle {
                range: "か\u{3099}".len()..reading.len(),
                style: Style {
                    color: [12, 34, 56],
                    ..Style::default()
                },
                size: Some(7.),
                double_strike: false,
                underline_color: None,
                highlight: None,
                baseline_shift: 0.,
                script: 0,
                hidden: false,
            }],
            base_bytes: "学校".len(),
            reading: reading.into(),
            size: Some(5.),
            style: None,
            gap: 0.,
            alignment: RubyAlignment::Center,
        }),
    }];
    let remaining = reflow_spans(&spans, "学校", "学".len());
    let ruby = remaining[0].ruby.as_ref().unwrap();
    assert_eq!(ruby.reading, "こう");
    assert_eq!(ruby.base_bytes, "校".len());
    let style = &ruby.reading_styles[0];
    assert_eq!(style.range, 0.."こう".len());
    assert_eq!(style.style.color, [12, 34, 56]);
    assert_eq!(style.size, Some(7.));

    let mut engine = TextEngine::default();
    for separator in ['\u{c}', '\u{e}'] {
        let text = format!("学{separator}校");
        let mut span = spans[0].clone();
        span.range.end = text.len();
        span.ruby.as_mut().unwrap().base_bytes = text.len();
        let second = "学".len() + separator.len_utf8();
        for (bounds, expected) in [
            (0.."学".len(), "か\u{3099}っ"),
            (second..text.len(), "こう"),
        ] {
            let fragments = slice_with_ruby(std::slice::from_ref(&span), &text, bounds.clone());
            let ruby = fragments[0].ruby.as_ref().unwrap();
            assert_eq!(ruby.reading, expected);
            assert_eq!(ruby.base_bytes, bounds.len());
            assert_eq!(
                ruby.reflow_breaks.as_deref().unwrap().last(),
                Some(&(bounds.len(), expected.len()))
            );
            let reading_style = &ruby.reading_styles[0];
            assert_eq!(reading_style.range.end, expected.len());
            let format = ParagraphFormat::default();
            let (draws, _, _, _) = engine.in_word_text_direction(true, |engine| {
                engine.shape_word_lines(
                    &text[bounds],
                    &span.style,
                    &fragments,
                    0.,
                    0.,
                    90.,
                    None,
                    &format,
                )
            });
            let drawn: String = draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert!(drawn.contains(expected), "{drawn}");
        }
    }
}

#[test]
fn reflow_keeps_the_original_ruby_breaks() {
    let base = "春夏秋冬";
    let reading = "はるなつあき";
    let first_line = "春".len();
    let second_line = "夏".len();
    let style = Style::default();
    let spans = [Span {
        range: 0..base.len(),
        style,
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor: false,
        ruby: Some(crate::formats::word_runs::Ruby {
            reflow_breaks: None,
            reading_styles: Vec::new(),
            base_bytes: base.len(),
            reading: reading.into(),
            size: None,
            style: None,
            gap: 0.,
            alignment: RubyAlignment::Center,
        }),
    }];
    let remainder = reflow_spans(&spans, base, first_line);
    let ruby = remainder[0].ruby.as_ref().unwrap();
    let breaks = ruby.reflow_breaks.as_deref().unwrap();
    assert_eq!(
        &ruby.reading[ruby_reading_range(breaks, 0..second_line)],
        "るな"
    );

    let direct = reflow_spans(&spans, base, first_line + second_line);
    let twice = reflow_spans(&remainder, &base[first_line..], second_line);
    let direct = direct[0].ruby.as_ref().unwrap();
    let twice = twice[0].ruby.as_ref().unwrap();
    assert_eq!(direct.reading, "つあき");
    assert_eq!(twice.reading, direct.reading);
    assert_eq!(twice.reflow_breaks, direct.reflow_breaks);
}

#[test]
fn reflowed_ruby_keeps_defaults_from_its_original_base_run() {
    let text = "学校";
    let first = "学".len();
    let base_style = Style {
        size: 36.,
        color: [12, 34, 56],
        underline: "single".into(),
        strike: true,
        ..Style::default()
    };
    let anchor = Span {
        range: 0..first,
        style: base_style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor: false,
        ruby: Some(crate::formats::word_runs::Ruby {
            reflow_breaks: None,
            reading_styles: Vec::new(),
            base_bytes: text.len(),
            reading: "がっこう".into(),
            size: None,
            style: None,
            gap: 0.,
            alignment: RubyAlignment::Center,
        }),
    };
    let rest = Span {
        range: first..text.len(),
        style: Style {
            size: 16.,
            color: [67, 89, 12],
            ..base_style
        },
        ruby: None,
        ..anchor.clone()
    };
    let spans = reflow_spans(&[anchor, rest], text, first);
    assert_eq!(spans[0].style.size, 16.);
    let ruby = spans[0].ruby.as_ref().unwrap();
    assert_eq!(ruby.reading, "こう");
    assert_eq!(ruby.size, Some(7.5));
    let reading_style = ruby.style.as_ref().unwrap();
    assert_eq!(reading_style.color, [12, 34, 56]);
    assert_eq!(reading_style.underline, "none");
    assert!(!reading_style.strike);
    assert_eq!(spans[0].style.underline, "single");
    assert!(spans[0].style.strike);
}

pub(super) fn expand_line(
    text: &str,
    glyphs: &[cosmic_text::LayoutGlyph],
    slack: f32,
    distribution: LineDistribution,
) -> Option<Vec<cosmic_text::LayoutGlyph>> {
    expand_line_at(text, glyphs, slack, distribution, |_| true)
}

pub(super) fn expand_line_at(
    text: &str,
    glyphs: &[cosmic_text::LayoutGlyph],
    slack: f32,
    distribution: LineDistribution,
    allow_boundary: impl Fn(usize) -> bool,
) -> Option<Vec<cosmic_text::LayoutGlyph>> {
    use unicode_segmentation::UnicodeSegmentation;
    let words = matches!(
        distribution,
        LineDistribution::CellWords | LineDistribution::CellJustify
    );
    let reordered = glyphs
        .windows(2)
        .any(|pair| pair[0].start > pair[1].start || (words && pair[0].x > pair[1].x));
    if slack <= 0. || (reordered && matches!(distribution, LineDistribution::CjkJustify)) {
        return None;
    }
    let start = glyphs.iter().map(|glyph| glyph.start).min()?;
    let end = glyphs.iter().map(|glyph| glyph.end).max()?;
    let text = text.get(start..end)?;
    let has_space = text.chars().any(char::is_whitespace);
    if matches!(distribution, LineDistribution::CjkJustify)
        && (!text.chars().any(is_cjk) || has_space)
    {
        return None;
    }
    let candidates: Vec<_> = if words && has_space {
        let mut after_space = false;
        let mut seen_word = false;
        text.char_indices()
            .filter_map(|(at, ch)| {
                let space = ch.is_whitespace();
                let boundary = seen_word && after_space && !space;
                after_space = space;
                seen_word |= !space;
                boundary.then_some(start + at)
            })
            .collect()
    } else if !words || text.chars().any(is_cjk) {
        let mut previous_joining = false;
        text.grapheme_indices(true)
            .filter_map(|(at, cluster)| {
                let joining = cluster.chars().next().is_some_and(|ch| {
                    ch.is_alphabetic()
                        && matches!(
                            ch.script(),
                            Script::Arabic
                                | Script::Syriac
                                | Script::Mandaic
                                | Script::Nko
                                | Script::Mongolian
                                | Script::Adlam
                        )
                });
                let inside_joining_word = previous_joining && joining;
                previous_joining = joining;
                (at != 0 && !inside_joining_word).then_some(start + at)
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut logical = glyphs.iter().collect::<Vec<_>>();
    if reordered {
        logical.sort_unstable_by_key(|glyph| glyph.start);
    }
    let mut cluster = logical.into_iter().peekable();
    let mut cluster_end = start;
    let boundaries: Vec<_> = candidates
        .into_iter()
        .filter(|at| {
            while cluster.peek().is_some_and(|glyph| glyph.start < *at) {
                cluster_end = cluster_end.max(cluster.next().unwrap().end);
            }
            cluster_end <= *at && allow_boundary(*at)
        })
        .collect();
    if boundaries.is_empty() && !matches!(distribution, LineDistribution::CellWords) {
        return None;
    }
    if reordered && !boundaries.is_empty() {
        return expand_visual_groups(glyphs, &boundaries, slack);
    }
    let mut expanded = glyphs.to_vec();
    let spacing = slack / boundaries.len().max(1) as f32;
    for glyph in &mut expanded {
        glyph.x += if boundaries.is_empty() {
            slack / 2.
        } else {
            spacing * boundaries.partition_point(|at| *at <= glyph.start) as f32
        };
    }
    Some(expanded)
}

fn expand_visual_groups(
    glyphs: &[cosmic_text::LayoutGlyph],
    boundaries: &[usize],
    slack: f32,
) -> Option<Vec<cosmic_text::LayoutGlyph>> {
    let mut visual = glyphs
        .iter()
        .enumerate()
        .map(|(index, glyph)| (index, boundaries.partition_point(|at| *at <= glyph.start)))
        .collect::<Vec<_>>();
    visual.sort_by(|(a, _), (b, _)| glyphs[*a].x.total_cmp(&glyphs[*b].x));
    let mut group_end = vec![0; boundaries.len() + 1];
    for (position, &(_, group)) in visual.iter().enumerate() {
        group_end[group] = position;
    }
    // A logical word can straddle direction changes. Only add space at
    // visual gaps that do not separate any glyphs belonging to that word.
    let mut furthest = 0;
    let mut gaps = Vec::new();
    for (position, &(_, group)) in visual.iter().enumerate().take(visual.len() - 1) {
        furthest = furthest.max(group_end[group]);
        if furthest == position {
            gaps.push(position);
        }
    }
    if gaps.is_empty() {
        return None;
    }
    let spacing = slack / gaps.len() as f32;
    let mut expanded = glyphs.to_vec();
    for (position, (index, _)) in visual.into_iter().enumerate() {
        expanded[index].x += spacing * gaps.partition_point(|&gap| gap < position) as f32;
    }
    Some(expanded)
}
