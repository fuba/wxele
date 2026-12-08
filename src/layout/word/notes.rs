use super::*;
use crate::formats::{
    word_notes::{self, NoteKind},
    word_runs::{self, Span},
};
use std::sync::Arc;

const SEPARATOR_HEIGHT: f32 = 6.;
const NOTE_SIZE: f32 = 9.;

struct SeparatorStory {
    paragraphs: Vec<(Paragraph, Vec<Span>, Option<bool>)>,
    tab_interval: f32,
    fixed_auto_spacing: bool,
    expand_soft_break: bool,
}

#[derive(Clone)]
pub(super) struct Footnote {
    body: Arc<NoteBody>,
    beneath_text: bool,
    separators: Arc<[Option<SeparatorStory>; 3]>,
    pub restart: Option<PageRestart>,
}

#[derive(Clone, Copy)]
pub(super) struct PageRestart {
    pub reference: usize,
    pub kind: NoteKind,
    pub start: u64,
}

pub(super) type PageNumbers = std::collections::BTreeMap<usize, u64>;

#[derive(Clone)]
pub(super) struct NoteLine {
    pub height: f32,
    pub draws: Vec<Draw>,
    pub beneath_text: bool,
    pub separator: Arc<Separator>,
    pub notice_after: Option<Arc<Separator>>,
    pub borders: Option<NoteLineBorders>,
    pub repeat_header: Option<Arc<RepeatedHeader>>,
    pub preferred_break_after: bool,
    pub keep_with_next_line: bool,
}

impl NoteLine {
    pub(super) fn repeated_header_height(&self) -> f32 {
        self.repeat_header.as_ref().map_or(0., |header| header.height)
    }
}

#[derive(Clone)]
pub(super) struct NoteLineBorders {
    pub fragment: Arc<ParagraphBorderFragment>,
    pub first: bool,
    pub last: bool,
    pub before: f32,
    pub height: f32,
}

pub(super) struct Separator {
    pub height: f32,
    pub draws: Vec<Draw>,
    bar_draws: [Vec<Draw>; 2],
}

impl Separator {
    pub fn draws_for_page(&self, inside_left: Option<bool>) -> impl Iterator<Item = &Draw> {
        let bars = inside_left.map(|left| &self.bar_draws[usize::from(!left)]);
        self.draws.iter().chain(bars.into_iter().flatten())
    }
}

fn notice_height(line: &NoteLine) -> f32 {
    line.notice_after.as_ref().map_or(0., |note| note.height)
}

pub(super) fn initial_keep_group(lines: &[NoteLine]) -> usize {
    lines.iter().take_while(|line| line.keep_with_next_line).count() + 1
}

pub(super) fn page_fragment_height(lines: &[NoteLine]) -> f32 {
    lines.iter().map(|line| line.height).sum::<f32>()
        + lines.first().map_or(0., NoteLine::repeated_header_height)
        + lines.last().map_or(0., notice_height)
}

pub(super) fn column_height(
    lines: &[&NoteLine],
    columns: usize,
    available: f32,
    split: impl FnMut(usize),
) -> Option<f32> {
    measure_columns(lines, columns, available, false, split)
}

fn measure_columns(
    lines: &[&NoteLine],
    columns: usize,
    available: f32,
    respect_paragraphs: bool,
    mut split: impl FnMut(usize),
) -> Option<f32> {
    let mut start = 0;
    let mut peak = 0_f32;
    for _ in 0..columns {
        if start == lines.len() {
            return Some(peak);
        }
        let mut used = lines[start].repeated_header_height();
        let mut end = start;
        let mut preferred = None;
        for (index, line) in lines.iter().enumerate().skip(start) {
            let last = index + 1 == lines.len();
            let height = line.height + if last { notice_height(line) } else { 0. };
            if used + height > available + EPSILON {
                break;
            }
            used += height;
            end = index + 1;
            if last || line.preferred_break_after {
                preferred = Some((end, used));
            }
        }
        let (end, height) = if respect_paragraphs {
            preferred?
        } else {
            (end, used)
        };
        if end == start {
            return None;
        }
        if start != 0 {
            split(start);
        }
        peak = peak.max(height);
        start = end;
    }
    (start == lines.len()).then_some(peak)
}

pub(super) fn fit_columns(
    lines: &[&NoteLine],
    columns: usize,
    available: f32,
) -> Option<(usize, f32, Vec<usize>)> {
    let mut count = 0;
    let mut preferred_count = 0;
    let mut column = 1;
    let mut used = lines.first().map_or(0., |line| line.repeated_header_height());
    for (index, line) in lines.iter().enumerate() {
        if used + line.height > available + EPSILON {
            column += 1;
            used = line.repeated_header_height();
        }
        if column > columns || used + line.height > available + EPSILON {
            break;
        }
        used += line.height;
        if used + notice_height(line) <= available + EPSILON
            || (column < columns
                && line.repeated_header_height() + line.height + notice_height(line)
                    <= available + EPSILON)
        {
            count = index + 1;
            if line.preferred_break_after {
                preferred_count = count;
            }
        }
    }
    if count == 0 {
        return None;
    }
    if preferred_count > 0 {
        count = preferred_count;
    }
    let partition = |height, respect_paragraphs| {
        let mut breaks = Vec::new();
        let peak = measure_columns(&lines[..count], columns, height, respect_paragraphs, |index| {
            breaks.push(index)
        })?;
        Some((peak, breaks))
    };
    // Balance only among column layouts that keep paragraphs intact, when one fits.
    let strict = partition(available, true);
    let respect_paragraphs = strict.is_some();
    let mut best = strict.or_else(|| partition(available, false))?;
    let mut low = 0.;
    let mut high = available;
    for _ in 0..12 {
        let mid = (low + high) / 2.;
        if let Some(candidate) = partition(mid, respect_paragraphs) {
            best = candidate;
            high = mid;
        } else {
            low = mid;
        }
    }
    Some((count, best.0, best.1))
}

fn separator(
    engine: &mut TextEngine,
    story: Option<&SeparatorStory>,
    width: f32,
    continuation: bool,
) -> Result<Separator> {
    if !width.is_finite() || width <= 0. {
        return Err("脚注の区切りを配置する幅がありません".into());
    }
    let mut height = 0.;
    let mut draws = Vec::new();
    let mut bar_draws = [Vec::new(), Vec::new()];
    let draw_rule =
        |draws: &mut Vec<Draw>, height: &mut f32, left: f32, right: f32, long, alignment| {
            let length = if long {
                right - left
            } else {
                (right - left).min(72.)
            };
            let spare = right - left - length;
            let x = left
                + match alignment {
                    ParagraphAlignment::Center => spare / 2.,
                    ParagraphAlignment::Right => spare,
                    _ => 0.,
                };
            let y = *height + 3.;
            draws.push(Draw::Line {
                x,
                y,
                x2: x + length,
                y2: y,
                width: 0.5,
                color: [0, 0, 0],
            });
            *height += SEPARATOR_HEIGHT;
        };
    if let Some(story) = story {
        let mut after: f32 = 0.;
        let mut previous_format = None;
        for (index, (paragraph, spans, mark)) in story.paragraphs.iter().enumerate() {
            let before = paragraph
                .format
                .before_points(paragraph.style.size, story.fixed_auto_spacing);
            let discount = previous_format.map_or(0., |previous| {
                contextual_spacing_discount(previous, &paragraph.format, after, before)
            });
            let gap = (after.max(before) - discount).max(0.);
            height += gap;
            previous_format = Some(&paragraph.format);
            let top = height;
            let first_draw = draws.len();
            if let Some(long) = mark {
                let indent = paragraph.format.indent.points(paragraph.style.size);
                let rtl = paragraph.format.word_right_to_left;
                let left = (indent.left + if rtl { 0. } else { indent.first_line })
                    .max(0.)
                    .min(width);
                let right = (width - indent.right - if rtl { indent.first_line } else { 0. })
                    .clamp(left, width);
                if right > left {
                    draw_rule(
                        &mut draws,
                        &mut height,
                        left,
                        right,
                        *long,
                        paragraph.format.alignment,
                    );
                }
            }
            if paragraph.text.is_empty() && mark.is_none() {
                height += paragraph.format.line_height(paragraph.style.size);
            } else if !paragraph.text.is_empty() {
                let (content, lines) = shape_segment(
                    engine,
                    &paragraph.text,
                    spans,
                    paragraph,
                    0.,
                    width,
                    true,
                    (story.tab_interval, None, None, story.expand_soft_break, false),
                )?;
                draws.extend(
                    content
                        .into_iter()
                        .map(|draw| transform_draw(draw, 1., 0., height)),
                );
                height += lines.last().map_or(0., |line| line.top + line.height);
            }
            if let Some((fill, indent)) = paragraph_shading(paragraph) {
                let active_width = width - indent.left - indent.right;
                if active_width > 0. && height > top {
                    let mut background = Vec::new();
                    tables::shade(
                        &mut background,
                        [indent.left, top, active_width, height - top],
                        [0., top],
                        1.25_f32.max(active_width / 96.),
                        fill,
                    );
                    draws.splice(first_draw..first_draw, background);
                }
            }
            if let Some(borders) = &paragraph.format.word_borders {
                let joined_before = index.checked_sub(1).is_some_and(|previous| {
                    paragraph_borders_join(&story.paragraphs[previous].0, paragraph)
                });
                let joined_after = story.paragraphs.get(index + 1).is_some_and(|next| {
                    paragraph_borders_join(paragraph, &next.0)
                });
                let mut fragment = ParagraphBorderFragment {
                    borders: borders.clone(),
                    indent: paragraph.format.indent.points(paragraph.style.size),
                    top: !joined_before,
                    bottom: !joined_after,
                    between: joined_after,
                    joined_before,
                };
                let bounds = [0., top, width, height - top];
                fragment.draw(&mut draws, bounds, true, true, gap, None);
                if fragment.borders.bar.is_some() {
                    let [top, _, bottom, _, _] = &fragment.borders.edges;
                    // The bar follows the top and bottom border offsets even when
                    // the other edges are emitted through the page-independent path.
                    let top_space = top.as_ref().filter(|_| fragment.top).map_or(0., |(_, space)| *space);
                    let bottom_space = bottom.as_ref().filter(|_| fragment.bottom).map_or(0., |(_, space)| *space);
                    fragment.borders.edges = Default::default();
                    let bounds = [0., bounds[1] - top_space, width, bounds[3] + top_space + bottom_space];
                    for (left, bars) in [true, false].into_iter().zip(&mut bar_draws) {
                        fragment.draw(bars, bounds, true, true, gap, Some(left));
                    }
                }
            }
            after = paragraph
                .format
                .after_points(paragraph.style.size, 0., story.fixed_auto_spacing);
        }
        height += after;
    } else {
        draw_rule(
            &mut draws,
            &mut height,
            0.,
            width,
            continuation,
            ParagraphAlignment::Left,
        );
    }
    Ok(Separator { height, draws, bar_draws })
}

impl Footnote {
    pub fn shape(
        &self,
        engine: &mut TextEngine,
        width: f32,
        body_height: f32,
        settings: &Headers,
    ) -> Result<Vec<NoteLine>> {
        let paragraphs = &self.body.paragraphs;
        if paragraphs.is_empty() {
            return Ok(Vec::new());
        }
        let mut output = Vec::new();
        let first = Arc::new(separator(
            engine,
            self.separators[0].as_ref(),
            width,
            false,
        )?);
        let continuation = Arc::new(separator(engine, self.separators[1].as_ref(), width, true)?);
        let notice = self.separators[2]
            .as_ref()
            .map(|story| separator(engine, Some(story), width, false).map(Arc::new))
            .transpose()?;
        let mut previous_after: f32 = 0.;
        let mut previous_format = None;
        let tables = tables::DocumentBlocks::from_note(&self.body, settings);
        let mut table_index = 0;
        let mut skip_until = 0;
        for (index, (paragraph, spans)) in paragraphs.iter().zip(&self.body.spans).enumerate() {
            if index < skip_until {
                continue;
            }
            if let Some(table) = self.body.tables.get(table_index)
                && table.paragraphs.start == index
            {
                table_index += 1;
                let capacity = body_height - first.height.max(continuation.height);
                if capacity > 1.
                    && let Ok(blocks) = tables.section(
                        engine,
                        0.,
                        SectionWidths { initial: width, narrowest: width, variable: false },
                        capacity,
                        table.paragraphs.clone(),
                    )
                    && !blocks.is_empty()
                {
                    for block in blocks {
                        let gap = std::mem::take(&mut previous_after).max(block.before);
                        output.push(NoteLine {
                            height: gap + block.height(),
                            draws: block.draws.into_iter().map(|draw| {
                                transform_draw(draw, 1., 0., gap)
                            }).collect(),
                            beneath_text: self.beneath_text,
                            separator: Arc::clone(if output.is_empty() { &first } else { &continuation }),
                            notice_after: notice.clone(),
                            borders: None,
                            repeat_header: block.repeat_header,
                            preferred_break_after: !block.rules.keep_next,
                            keep_with_next_line: block.rules.keep_next,
                        });
                        previous_after = block.after;
                    }
                    skip_until = table.paragraphs.end;
                    previous_format = None;
                    continue;
                }
            }
            let before = paragraph
                .format
                .before_points(paragraph.style.size, settings.fixed_auto_spacing);
            let discount = previous_format.map_or(0., |previous| {
                contextual_spacing_discount(previous, &paragraph.format, previous_after, before)
            });
            let before = (previous_after.max(before) - discount).max(0.);
            previous_format = Some(&paragraph.format);
            previous_after = paragraph
                .format
                .after_points(paragraph.style.size, 0., settings.fixed_auto_spacing);
            let (draws, lines) = shape_segment(
                engine,
                &paragraph.text,
                spans,
                paragraph,
                0.,
                width,
                true,
                (settings.tab_interval, None, None, !settings.keep_soft_break_ragged, false),
            )?;
            let borders = paragraph.format.word_borders.as_ref().map(|borders| {
                let joined_before = index.checked_sub(1).is_some_and(|previous| {
                    paragraph_borders_join(&paragraphs[previous], paragraph)
                });
                let joined_after = paragraphs.get(index + 1).is_some_and(|next| {
                    paragraph_borders_join(paragraph, next)
                });
                Arc::new(ParagraphBorderFragment {
                    borders: borders.clone(),
                    indent: paragraph.format.indent.points(paragraph.style.size),
                    top: !joined_before,
                    bottom: !joined_after,
                    between: joined_after,
                    joined_before,
                })
            });
            let line_count = lines.len().max(1);
            let rules = paragraph.format.pagination;
            let has_next_paragraph = index + 1 < paragraphs.len();
            let mut push_line = |index: usize, top: f32, height: f32, content: &[Draw]| {
                let gap = if index == 0 { before } else { 0. };
                let last = index + 1 == line_count;
                let keep_with_next_line = if last {
                    rules.keep_next && has_next_paragraph
                } else {
                    rules.keep_lines
                };
                let mut line_draws = Vec::new();
                if let Some((fill, indent)) = paragraph_shading(paragraph) {
                    let active_width = width - indent.left - indent.right;
                    if active_width > 0. {
                        tables::shade(
                            &mut line_draws,
                            [indent.left, gap, active_width, height],
                            [0., top],
                            1.25_f32.max(active_width / 96.),
                            fill,
                        );
                    }
                }
                line_draws.extend(content.iter().map(|draw| {
                    transform_draw(draw.clone(), 1., 0., gap - top)
                }));
                output.push(NoteLine {
                    height: gap + height,
                    draws: line_draws,
                    beneath_text: self.beneath_text,
                    notice_after: notice.clone(),
                    preferred_break_after: !keep_with_next_line
                        && (last || !rules.widow_control || (index >= 1 && index + 3 <= line_count)),
                    keep_with_next_line,
                    borders: borders.as_ref().map(|fragment| NoteLineBorders {
                        fragment: Arc::clone(fragment),
                        first: index == 0,
                        last: index + 1 == line_count,
                        before: gap,
                        height,
                    }),
                    repeat_header: None,
                    separator: Arc::clone(if output.is_empty() {
                        &first
                    } else {
                        &continuation
                    }),
                });
            };
            if lines.is_empty() {
                push_line(0, 0., paragraph.format.line_height(paragraph.style.size), &[]);
            }
            for (index, line) in lines.into_iter().enumerate() {
                push_line(index, line.top, line.height, &draws[line.range]);
            }
        }
        if let Some(last) = output.last_mut() {
            last.height += previous_after;
            last.notice_after = None;
        }
        Ok(output)
    }
}

fn marker_span(range: std::ops::Range<usize>, style: Style) -> Span {
    Span {
        range,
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
        ruby: None,
    }
}

/// Insert print-only reference marks, returning offsets in the expanded text.
#[derive(Default)]
pub(super) struct PreparedNotes {
    pub footnotes: Vec<Vec<(usize, Footnote)>>,
    pub trailing: std::collections::BTreeMap<usize, [NoteBody; 2]>,
    separators: [Arc<[Option<SeparatorStory>; 3]>; 2],
}

impl PreparedNotes {
    pub fn trailing_continuation(
        &self,
        engine: &mut TextEngine,
        width: f32,
        kind: NoteKind,
    ) -> Result<Separator> {
        separator(
            engine,
            self.separators[kind.index()][1].as_ref(),
            width,
            true,
        )
    }

    pub fn trailing_separator(
        &self,
        engine: &mut TextEngine,
        left: f32,
        width: f32,
        kind: NoteKind,
        mirror_margins: bool,
    ) -> Result<Option<Block>> {
        let separator = separator(
            engine,
            self.separators[kind.index()][0].as_ref(),
            width,
            false,
        )?;
        if separator.height == 0. {
            return Ok(None);
        }
        let draws = |inside_left| separator.draws_for_page(inside_left).cloned()
            .map(|draw| transform_draw(draw, 1., left, 0.)).collect();
        let mut block = Block::fixed_line(draws(mirror_margins.then_some(true)), separator.height);
        if mirror_margins && !separator.bar_draws[1].is_empty() {
            block.facing_draws = Some(draws(Some(false)));
        }
        block.rules.keep_next = true;
        Ok(Some(block))
    }
}

#[derive(Default)]
pub(super) struct NoteBody {
    pub paragraphs: Vec<Paragraph>,
    pub spans: Vec<Vec<Span>>,
    pub tables: Vec<crate::formats::docx_tables::Table>,
}

pub(super) fn prepare(
    doc: &Document,
    paragraphs: &mut std::borrow::Cow<'_, [Paragraph]>,
    spans: &mut [Vec<Span>],
    pictures: &mut [crate::formats::docx_headers::BodyPictures],
    layout_settings: &Headers,
    page_numbers: &PageNumbers,
) -> Result<PreparedNotes> {
    let source = word_notes::read(doc)?;
    if source.references.is_empty() {
        return Ok(PreparedNotes::default());
    }
    let paragraphs_len = paragraphs.len();
    let print_hidden_text = layout_settings.print_hidden_text;
    let mut by_paragraph = vec![Vec::new(); paragraphs_len];
    let mut trailing = std::collections::BTreeMap::<usize, [NoteBody; 2]>::new();
    let styles = word_runs::NoteStyles::read(doc)?;
    let prepare_separator = |story: Option<word_notes::NoteStory>| -> Result<_> {
        story
            .map(|story| {
                let marks = word_notes::separator_paragraph_marks(&story.markup);
                let paragraphs = styles
                    .paragraphs(&story, "")?
                    .into_iter()
                    .zip(marks)
                    .map(|((mut paragraph, mut spans, mut pictures), mark)| {
                        if !print_hidden_text {
                            tables::omit_hidden_text(
                                &mut paragraph,
                                &mut spans,
                                Some(&mut pictures),
                                &mut [],
                            );
                        }
                        let (paragraph, spans) = if pictures.inline.is_empty() {
                            (paragraph, spans)
                        } else {
                            paragraph_with_pictures(&paragraph, &spans, &pictures.inline)
                        };
                        (paragraph, spans, mark)
                    })
                    .collect();
                Ok(SeparatorStory {
                    paragraphs,
                    tab_interval: layout_settings.tab_interval,
                    fixed_auto_spacing: layout_settings.fixed_auto_spacing,
                    expand_soft_break: !layout_settings.keep_soft_break_ragged,
                })
            })
            .transpose()
    };
    let prepare_separators =
        |[first, continuation, notice]: [Option<word_notes::NoteStory>; 3]| -> Result<_> {
            Ok(Arc::new([
                prepare_separator(first)?,
                prepare_separator(continuation)?,
                prepare_separator(notice)?,
            ]))
        };
    let [footnote_stories, endnote_stories] = source.separators;
    let separators = [
        prepare_separators(footnote_stories)?,
        prepare_separators(endnote_stories)?,
    ];
    let settings = [
        word_notes::settings(doc, NoteKind::Footnote)?,
        word_notes::settings(doc, NoteKind::Endnote)?,
    ];
    let mut section = [None; 2];
    let mut number = [None; 2];
    let mut marks_seen = vec![0; paragraphs_len];
    for (id, reference) in source.references.into_iter().enumerate() {
        let index = reference.paragraph;
        let Some(seen) = marks_seen.get_mut(index) else {
            continue;
        };
        let previous_pictures = pictures
            .get(index)
            .and_then(|p| p.note_positions.get(*seen))
            .copied();
        *seen += 1;
        let footnote = reference.kind == NoteKind::Footnote;
        let kind = reference.kind.index();
        let Some(story) = reference
            .id
            .and_then(|id| source.stories.get(&(reference.kind, id)))
        else {
            continue;
        };
        let settings = &settings[kind];
        let ordinal = settings
            .partition_point(|(end, _)| *end <= index)
            .min(settings.len() - 1);
        let options = &settings[ordinal].1;
        if section[kind] != Some(ordinal) {
            if options.each_section {
                number[kind] = Some(options.start);
            }
            section[kind] = Some(ordinal);
        }
        let restart = (options.each_page && !reference.custom_mark).then_some(PageRestart {
            reference: id,
            kind: reference.kind,
            start: options.start,
        });
        let label = if reference.custom_mark {
            String::new()
        } else {
            let value = if restart.is_some() {
                page_numbers.get(&id).copied().unwrap_or(options.start)
            } else {
                number[kind].unwrap_or(options.start)
            };
            let shown = value.saturating_add_signed(options.continuous_offset);
            let label =
                headers::number(shown, &options.format).unwrap_or_else(|| shown.to_string());
            if restart.is_none() {
                number[kind] = Some(value.saturating_add(1));
            }
            label
        };
        let Some(paragraph) = paragraphs.get(index) else {
            continue;
        };
        if !paragraph.text.is_char_boundary(reference.offset)
            || (previous_pictures.is_none()
                && pictures
                    .get(index)
                    .is_some_and(|p| !p.inline.is_empty() || !p.floating.is_empty()))
        {
            continue;
        }
        let mut paragraphs = styles.paragraphs(story, &label)?;
        if paragraphs.is_empty() {
            paragraphs.push((
                Paragraph {
                    text: label.clone(),
                    style: Style {
                        size: NOTE_SIZE,
                        ..Style::default()
                    },
                    format: ParagraphFormat::default(),
                    page_break_before: false,
                },
                Vec::new(),
                Default::default(),
            ));
        }
        if !print_hidden_text {
            for (paragraph, spans, pictures) in &mut paragraphs {
                tables::omit_hidden_text(paragraph, spans, Some(pictures), &mut []);
            }
        }
        let tables = styles.tables(story).ok()
            .filter(|plan| plan.paragraphs == paragraphs.len())
            .map_or_else(Vec::new, |plan| plan.tables);
        let (paragraphs, spans) = paragraphs
            .into_iter()
            .map(|(paragraph, spans, pictures)| {
                if pictures.inline.is_empty() {
                    (paragraph, spans)
                } else {
                    paragraph_with_pictures(&paragraph, &spans, &pictures.inline)
                }
            })
            .unzip();
        let body = NoteBody { paragraphs, spans, tables };
        let inline_note = if footnote && !options.section_end {
            Some(Footnote {
                body: Arc::new(body),
                beneath_text: options.beneath_text,
                separators: Arc::clone(&separators[kind]),
                restart,
            })
        } else {
            let end = if footnote {
                settings[ordinal].0.min(paragraphs_len)
            } else if options.section_end {
                settings[ordinal..]
                    .iter()
                    .find(|(_, section)| !section.suppress)
                    .map_or(paragraphs_len, |(end, _)| (*end).min(paragraphs_len))
            } else {
                paragraphs_len
            };
            let target = &mut trailing.entry(end).or_default()[kind];
            let first = target.paragraphs.len();
            target.paragraphs.extend(body.paragraphs);
            target.spans.extend(body.spans);
            target.tables.extend(body.tables.into_iter().map(|mut table| {
                table.paragraphs.start += first;
                table.paragraphs.end += first;
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    cell.paragraphs.start += first;
                    cell.paragraphs.end += first;
                }
                table
            }));
            // Page-based numbering follows the page bearing the reference.
            restart.map(|restart| Footnote {
                body: Arc::new(NoteBody::default()),
                beneath_text: false,
                separators: Arc::clone(&separators[kind]),
                restart: Some(restart),
            })
        };
        by_paragraph[index].push((
            reference.offset,
            label,
            inline_note,
            previous_pictures.unwrap_or_default(),
        ));
    }
    let mut footnotes = vec![Vec::new(); by_paragraph.len()];
    for (index, notes) in by_paragraph
        .iter_mut()
        .enumerate()
        .filter(|(_, notes)| !notes.is_empty())
    {
        let paragraph = &mut paragraphs.to_mut()[index];
        let text = std::mem::take(&mut paragraph.text);
        let previous = std::mem::take(&mut spans[index]);
        let mut cursor = 0;
        let mut added = 0;
        let mut insertions = Vec::new();
        let append = |paragraph: &mut Paragraph, spans: &mut Vec<Span>, from, to| {
            let start = paragraph.text.len();
            paragraph.text.push_str(&text[from..to]);
            if from == to {
                return;
            }
            if previous.is_empty() {
                spans.push(marker_span(
                    start..paragraph.text.len(),
                    paragraph.style.clone(),
                ));
            } else {
                spans.extend(
                    super::super::word_text::slice_with_ruby(&previous, &text, from..to)
                        .into_iter()
                        .map(|mut span| {
                            span.range.start += start;
                            span.range.end += start;
                            span
                        }),
                );
            }
        };
        for (offset, label, note, preceding) in notes {
            append(paragraph, &mut spans[index], cursor, *offset);
            cursor = *offset;
            *offset = paragraph.text.len();
            if !label.is_empty() {
                paragraph.text.push_str(label);
                let mut style = paragraph.style.clone();
                style.size *= 0.7;
                let mut span = marker_span(*offset..paragraph.text.len(), style);
                span.baseline_shift = paragraph.style.size * 0.28;
                spans[index].push(span);
                added += label.len();
                insertions.push((*preceding, added));
            }
            if let Some(note) = note.take() {
                footnotes[index].push((*offset + preceding[0] * '\u{fffc}'.len_utf8(), note));
            }
        }
        append(paragraph, &mut spans[index], cursor, text.len());
        if let Some(pictures) = pictures.get_mut(index) {
            let shift = |kind, picture| {
                let count = insertions.partition_point(|(preceding, _)| preceding[kind] <= picture);
                count.checked_sub(1).map_or(0, |last| insertions[last].1)
            };
            for (picture, (offset, _)) in pictures.inline.iter_mut().enumerate() {
                *offset += shift(0, picture);
            }
            for (picture, (offset, _)) in pictures.floating.iter_mut().enumerate() {
                *offset += shift(1, picture);
            }
        }
    }
    Ok(PreparedNotes {
        footnotes,
        trailing,
        separators,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::docx;

    #[test]
    fn separator_retains_explicit_blank_lines() {
        let blank = Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: String::new(),
            style: Default::default(),
        };
        let line_height = blank.format.line_height(blank.style.size);
        let story = SeparatorStory {
            paragraphs: vec![
                (blank.clone(), Vec::new(), None),
                (blank, Vec::new(), Some(false)),
            ],
            tab_interval: crate::formats::docx_headers::DEFAULT_TAB_INTERVAL,
            fixed_auto_spacing: false,
            expand_soft_break: true,
        };
        let result = separator(&mut TextEngine::default(), Some(&story), 200., false).unwrap();
        assert!((result.height - line_height - SEPARATOR_HEIGHT).abs() < 0.01);
        assert!(matches!(result.draws.as_slice(), [Draw::Line { y, .. }]
            if (*y - line_height - 3.).abs() < 0.01));
    }

    #[test]
    fn separator_bar_follows_the_inside_edge_of_facing_pages() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>First</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
               <w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r>
               <w:t>Second</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>Note</w:t></w:r></w:p>"#,
        );
        let parts = &mut Arc::make_mut(doc.package.as_mut().unwrap()).parts;
        let xml = std::str::from_utf8(&parts["word/footnotes.xml"]).unwrap();
        let xml = xml.replace("</w:footnotes>", r#"<w:footnote w:type="separator" w:id="-1">
            <w:p><w:pPr><w:pBdr><w:bar w:val="single" w:sz="8" w:color="008000" w:space="2"/>
            </w:pBdr><w:ind w:left="240" w:right="360"/></w:pPr>
            <w:r><w:separator/></w:r></w:p></w:footnote></w:footnotes>"#);
        parts.insert("word/footnotes.xml".into(), xml.into_bytes());
        let bars = |doc: &Document| {
            let pages = crate::layout::pages(doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 2);
            pages.iter().map(|page| page.draws.iter().find_map(|draw| match draw {
                Draw::Line { x, x2, color: [0, 128, 0], .. } if x == x2 => Some(*x),
                _ => None,
            })).collect::<Vec<_>>()
        };
        assert_eq!(bars(&doc), [None, None]);
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert("word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                <w:mirrorMargins/></w:settings>"#.to_vec());
        assert_eq!(bars(&doc), [Some(28.), Some(216.)]);
    }

    #[test]
    fn separator_draws_shared_borders_between_same_format_paragraphs() {
        let body = r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#;
        let note = r#"<w:p><w:r><w:footnoteRef/><w:t>Note</w:t></w:r></w:p>"#;
        let mut doc = fixture(body, note);
        let parts = &mut Arc::make_mut(doc.package.as_mut().unwrap()).parts;
        let xml = std::str::from_utf8(&parts["word/footnotes.xml"]).unwrap();
        let format = r#"<w:pPr><w:pBdr>
            <w:top w:val="single" w:sz="8" w:color="008000"/>
            <w:bottom w:val="single" w:sz="8" w:color="FF0000"/>
            <w:between w:val="single" w:sz="8" w:color="0000FF"/>
            </w:pBdr><w:ind w:left="240" w:right="360"/></w:pPr>"#;
        let separator = format!(r#"<w:footnote w:type="separator" w:id="-1">
            <w:p>{format}<w:r><w:separator/></w:r></w:p>
            <w:p>{format}<w:r><w:t>Divider</w:t></w:r></w:p>
            </w:footnote></w:footnotes>"#);
        let xml = xml.replace("</w:footnotes>", &separator);
        parts.insert("word/footnotes.xml".into(), xml.into_bytes());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let rules: Vec<_> = pages[0].draws.iter().filter_map(|draw| match draw {
            Draw::Line { x, y, x2, y2, width: 1., color } if y == y2 => Some((*x, *y, *x2, *color)),
            _ => None,
        }).collect();
        assert_eq!(rules.iter().map(|rule| rule.3).collect::<Vec<_>>(),
            [[0, 128, 0], [0, 0, 255], [255, 0, 0]]);
        assert!(rules.windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert!(rules.iter().all(|rule| (rule.0, rule.2) == (30., 214.)));
    }

    #[test]
    fn separator_shading_uses_paragraph_indents_and_precedes_the_rule() {
        let mut paragraph = Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: String::new(),
            style: Default::default(),
        };
        paragraph.format.word_shading = Some([255, 242, 204]);
        paragraph.format.indent.left = 12.;
        paragraph.format.indent.right = 18.;
        let story = SeparatorStory {
            paragraphs: vec![(paragraph, Vec::new(), Some(false))],
            tab_interval: crate::formats::docx_headers::DEFAULT_TAB_INTERVAL,
            fixed_auto_spacing: false,
            expand_soft_break: true,
        };
        let result = separator(&mut TextEngine::default(), Some(&story), 200., false).unwrap();
        assert!(matches!(result.draws.as_slice(),
            [Draw::Rect { x: 12., y: 0., w: 170., h, color: [255, 242, 204] }, Draw::Line { .. }]
            if *h == SEPARATOR_HEIGHT));
    }

    #[test]
    fn footnote_separator_collapses_spacing_between_same_style_paragraphs() {
        let body = r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#;
        let note = r#"<w:p><w:r><w:footnoteRef/><w:t>Note</w:t></w:r></w:p>"#;
        let gap = |setting: &str| {
            let mut doc = fixture(body, note);
            let parts = &mut Arc::make_mut(doc.package.as_mut().unwrap()).parts;
            let xml = std::str::from_utf8(&parts["word/footnotes.xml"]).unwrap();
            let separator = format!(
                r#"<w:footnote w:type="separator" w:id="-1">
                <w:p><w:r><w:t>Q</w:t></w:r></w:p>
                <w:p><w:pPr><w:spacing w:before="240"/>{setting}</w:pPr>
                <w:r><w:t>V</w:t></w:r></w:p></w:footnote></w:footnotes>"#,
            );
            let xml = xml.replace("</w:footnotes>", &separator);
            parts.insert("word/footnotes.xml".into(), xml.into_bytes());
            let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 1);
            let [q, v] = ["Q", "V"].map(|text| {
                pages[0].draws.iter().find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                }).unwrap()
            });
            v - q
        };
        assert!((gap("") - gap("<w:contextualSpacing/>") - 12.).abs() < 0.1);
    }

    fn fixture(body: &str, note: &str) -> Document {
        let mut package = docx::write(&Document::new(crate::model::Kind::Document)).unwrap();
        let document = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
            {body}
            <w:sectPr><w:pgSz w:w="5000" w:h="2720"/><w:pgMar w:left="360" w:right="360" w:top="360" w:bottom="360"/></w:sectPr>
            </w:body></w:document>"#
        );
        let notes = format!(
            r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:footnote w:id="7">{note}</w:footnote></w:footnotes>"#
        );
        let relations = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>
            </Relationships>"#;
        for (path, xml) in [
            ("word/document.xml", document.as_str()),
            ("word/footnotes.xml", notes.as_str()),
            ("word/_rels/document.xml.rels", relations),
        ] {
            package.parts.insert(path.into(), xml.as_bytes().to_vec());
        }
        docx::read(package).unwrap()
    }

    fn glyphs(page: &Page) -> String {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn footnote_table_repeats_its_header_on_each_continuation_page() {
        let cell = |text: &str| format!("<w:tc><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>");
        let rows = (1..=16).map(|row| {
            format!("<w:tr>{}{}</w:tr>", cell(&format!("Left-{row:02}")), cell(&format!("Right-{row:02}")))
        }).collect::<String>();
        let note = format!(r#"<w:p><w:r><w:footnoteRef/><w:t>Rows</w:t></w:r></w:p>
            <w:tbl><w:tblPr><w:tblW w:w="2880" w:type="dxa"/><w:tblLayout w:type="fixed"/></w:tblPr>
            <w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid>
            <w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}</w:tr>{rows}</w:tbl>"#,
            cell("HeaderA"), cell("HeaderB"));
        let doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            &note,
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages.len() > 1);
        let printed = pages.iter().map(glyphs).collect::<Vec<_>>();
        for page in &printed {
            assert_eq!(page.matches("HeaderA").count(), 1, "{printed:?}");
            assert_eq!(page.matches("HeaderB").count(), 1, "{printed:?}");
            assert!(page.contains("Left-") && page.contains("Right-"), "{printed:?}");
        }
        let content = printed.join("");
        for row in 1..=16 {
            assert_eq!(content.matches(&format!("Left-{row:02}")).count(), 1);
            assert_eq!(content.matches(&format!("Right-{row:02}")).count(), 1);
        }
    }

    #[test]
    fn table_cells_print_side_by_side_in_footnotes_and_endnotes() {
        let table = r#"<w:tbl><w:tblPr><w:tblW w:w="2880" w:type="dxa"/><w:tblLayout w:type="fixed"/>
            <w:tblBorders><w:insideV w:val="single" w:sz="8" w:color="008000"/></w:tblBorders></w:tblPr>
            <w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid>
            <w:tr><w:tc><w:p><w:r><w:t>Left</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>Right</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        for kind in ["footnote", "endnote"] {
            let mut doc = fixture(
                r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
                &format!(r#"<w:p><w:r><w:footnoteRef/><w:t>Table note</w:t></w:r></w:p>{table}"#),
            );
            if kind == "endnote" {
                let package = Arc::make_mut(doc.package.as_mut().unwrap());
                for part in ["word/document.xml", "word/_rels/document.xml.rels", "word/footnotes.xml"] {
                    let xml = String::from_utf8(package.parts.remove(part).unwrap()).unwrap();
                    package.parts.insert(part.replace("footnote", "endnote"), xml.replace("footnote", "endnote").into_bytes());
                }
            }
            let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
            let draws = &pages.last().unwrap().draws;
            let position = |text| draws.iter().find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some((glyph.x, glyph.y)),
                _ => None,
            }).unwrap();
            let left = position("L");
            let right = position("R");
            assert!((left.1 - right.1).abs() < 0.1 && right.0 - left.0 > 60., "{kind}");
            assert!(draws.iter().any(|draw| matches!(draw, Draw::Line { x, y, x2, y2,
                color: [0, 128, 0], .. } if x == x2 && y < y2)), "{kind}");
        }
    }

    #[test]
    fn footnote_column_balancing_prefers_an_intact_paragraph() {
        let separator = Arc::new(Separator { height: 6., draws: vec![], bar_draws: Default::default() });
        let lines = [true, true, false, false, true, true].map(|preferred_break_after| NoteLine {
            height: 10.,
            draws: vec![],
            beneath_text: false,
            separator: Arc::clone(&separator),
            notice_after: None,
            borders: None,
            repeat_header: None,
            preferred_break_after,
            keep_with_next_line: !preferred_break_after,
        });
        let lines = lines.iter().collect::<Vec<_>>();
        assert_eq!(fit_columns(&lines, 2, 40.), Some((6, 40., vec![2])));
        // An extra column split is still allowed when no legal partition fits.
        assert_eq!(fit_columns(&lines, 2, 30.), Some((6, 30., vec![3])));
    }

    #[test]
    fn footnote_keep_lines_and_keep_next_control_page_breaks() {
        let body = r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#;
        let properties = r#"<w:widowControl w:val="0"/><w:spacing w:line="480" w:lineRule="exact"/>"#;
        let paragraph = |rule: &str, runs: &str| {
            format!("<w:p><w:pPr>{properties}{rule}</w:pPr><w:r>{runs}</w:r></w:p>")
        };
        let pages = |note: String| {
            crate::layout::pages(&fixture(body, &note), &mut TextEngine::default())
                .unwrap().iter().map(glyphs).collect::<Vec<_>>()
        };
        let one = paragraph("", "<w:footnoteRef/><w:t>One</w:t>");
        let rest = "<w:t>Two</w:t><w:br/><w:t>Three</w:t><w:br/><w:t>Four</w:t>";
        let control = pages(one.clone() + &paragraph("", rest));
        assert!(control[0].contains("Three") && control[1].contains("Four"), "{control:?}");
        let together = pages(one.clone() + &paragraph("<w:keepLines/>", rest));
        assert_eq!(together.len(), 2, "{together:?}");
        assert!(!together[0].contains("Two") && together[1].contains("TwoThreeFour"));
        let linked = pages(one
            + &paragraph("", "<w:t>Two</w:t>")
            + &paragraph("<w:keepNext/>", "<w:t>Three</w:t>")
            + &paragraph("", "<w:t>Four</w:t>"));
        assert_eq!(linked.len(), 2, "{linked:?}");
        assert!(!linked[0].contains("Three") && linked[1].contains("ThreeFour"));
    }

    #[test]
    fn footnote_widow_control_keeps_the_last_two_lines_together() {
        let paginate = |enabled| {
            let doc = fixture(
                r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
                &format!(r#"<w:p><w:pPr><w:widowControl w:val="{enabled}"/>
                    <w:spacing w:line="480" w:lineRule="exact"/></w:pPr>
                    <w:r><w:footnoteRef/><w:t>NoteOne</w:t><w:br/><w:t>NoteTwo</w:t>
                    <w:br/><w:t>NoteThree</w:t><w:br/><w:t>NoteFour</w:t></w:r></w:p>"#),
            );
            crate::layout::pages(&doc, &mut TextEngine::default()).unwrap()
                .iter().map(glyphs).collect::<Vec<_>>()
        };
        let unprotected = paginate(0);
        assert_eq!(unprotected.len(), 2, "{unprotected:?}");
        assert!(unprotected[0].contains("NoteThree"), "{unprotected:?}");
        assert!(unprotected[1].contains("NoteFour"), "{unprotected:?}");
        let protected = paginate(1);
        assert_eq!(protected.len(), 2, "{protected:?}");
        assert!(protected[0].contains("Anchor1") && protected[0].contains("NoteTwo"));
        assert!(!protected[0].contains("NoteThree"));
        assert!(protected[1].contains("NoteThree") && protected[1].contains("NoteFour"));
    }

    #[test]
    fn footnote_borders_join_paragraphs_without_extra_rules_between_lines() {
        let format = r#"<w:pPr><w:ind w:left="240" w:right="360"/><w:pBdr>
            <w:top w:val="single" w:sz="8" w:space="1" w:color="008000"/>
            <w:bottom w:val="single" w:sz="8" w:space="1" w:color="FF0000"/>
            <w:left w:val="single" w:sz="8" w:space="2" w:color="7030A0"/>
            <w:right w:val="single" w:sz="8" w:space="2" w:color="7030A0"/>
            <w:between w:val="single" w:sz="8" w:color="0000FF"/>
            </w:pBdr></w:pPr>"#;
        let doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            &format!(r#"<w:p>{format}<w:r><w:footnoteRef/><w:t>Alpha</w:t><w:br/><w:t>Beta</w:t></w:r></w:p>
                 <w:p>{format}<w:r><w:t>Gamma</w:t></w:r></w:p>"#),
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let rules: Vec<_> = pages[0].draws.iter().filter_map(|draw| match draw {
            Draw::Line { x, y, x2, y2, width, color } if *width == 1. => {
                Some((*x, *y, *x2, *y2, *color))
            }
            _ => None,
        }).collect();
        let horizontal: Vec<_> = rules.iter().filter(|(_, y, _, y2, _)| y == y2).collect();
        assert_eq!(horizontal.iter().map(|rule| rule.4).collect::<Vec<_>>(),
            [[0, 128, 0], [0, 0, 255], [255, 0, 0]]);
        assert!(horizontal.windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert!(horizontal.iter().all(|rule| (rule.0, rule.2) == (28., 216.)));
        assert_eq!(rules.iter().filter(|rule| rule.4 == [112, 48, 160]).count(), 6);
    }

    #[test]
    fn footnote_shading_follows_the_paragraph_indents_and_lines() {
        let doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:shd w:val="pct25" w:fill="FFF2CC" w:color="4472C4"/>
                <w:ind w:left="240" w:right="360"/></w:pPr>
                <w:r><w:footnoteRef/><w:t>Note</w:t><w:br/><w:t>Continuation</w:t></w:r></w:p>"#,
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let draws = &pages[0].draws;
        let shading: Vec<_> = draws.iter().enumerate().filter_map(|(index, draw)| match draw {
            Draw::Rect { x, y, w, h, color: [255, 242, 204] } => Some((index, *x, *y, *w, *h)),
            _ => None,
        }).collect();
        assert_eq!(shading.len(), 2);
        for &(index, x, _, width, _) in &shading {
            assert_eq!((x, width), (30., 184.));
            assert!(matches!(draws.get(index + 1), Some(Draw::Path { fill: Some([68, 114, 196, 255]), .. })));
            assert!(matches!(draws.get(index + 2), Some(Draw::Glyph(_))));
        }
        assert!((shading[0].2 + shading[0].4 - shading[1].2).abs() < 0.01);
    }

    #[test]
    fn footnote_contextual_spacing_collapses_gaps_between_same_style_paragraphs() {
        let body = r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#;
        let note = r#"<w:p><w:r><w:footnoteRef/><w:t>Q</w:t></w:r></w:p>
            <w:p><w:pPr><w:spacing w:before="240"/><w:contextualSpacing w:val="0"/></w:pPr>
            <w:r><w:t>V</w:t></w:r></w:p>"#;
        let gap = |note| {
            let pages = crate::layout::pages(&fixture(body, note), &mut TextEngine::default())
                .unwrap();
            assert_eq!(pages.len(), 1);
            let [q, v] = ["Q", "V"].map(|text| {
                pages[0].draws.iter().find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                }).unwrap()
            });
            v - q
        };
        let contextual = note.replace(r#"<w:contextualSpacing w:val="0"/>"#, "<w:contextualSpacing/>");
        assert!((gap(note) - gap(&contextual) - 12.).abs() < 0.1);
    }

    #[test]
    fn footnotes_apply_word_compatibility_settings_to_justification_and_spacing() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr>
               <w:r><w:footnoteRef/><w:t>Alpha middle Z</w:t><w:br/><w:t>Last line</w:t></w:r></w:p>
               <w:p><w:r><w:t>Q</w:t></w:r></w:p>
               <w:p><w:pPr><w:spacing w:beforeAutospacing="1"/></w:pPr><w:r><w:t>V</w:t></w:r></w:p>"#,
        );
        let positions = |doc: &Document| {
            let pages = crate::layout::pages(doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 1);
            ["Z", "Q", "V"].map(|text| {
                pages[0].draws.iter().find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some((glyph.x, glyph.y)),
                    _ => None,
                }).unwrap()
            })
        };
        let normal = positions(&doc);
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert(
            "word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:compat>
                <w:doNotExpandShiftReturn/><w:doNotUseHTMLParagraphAutoSpacing/>
                </w:compat></w:settings>"#.to_vec(),
        );
        let compatibility = positions(&doc);
        assert!(normal[0].0 > compatibility[0].0 + 50.);
        let gap = |points: [(f32, f32); 3]| points[2].1 - points[1].1;
        assert!((gap(normal) - gap(compatibility) - 4.).abs() < 0.1);
    }

    #[test]
    fn footnote_and_separator_follow_the_document_tab_interval() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Text</w:t><w:footnoteReference w:id="7"/><w:tab/><w:t>Q</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:footnoteRef/><w:tab/><w:t>R</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let original = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap();
        package.parts.insert("word/footnotes.xml".into(), original.replace("</w:footnotes>",
            r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:t>Line</w:t><w:tab/><w:t>V</w:t></w:r></w:p></w:footnote></w:footnotes>"#).into_bytes());
        let positions = |doc: &Document| {
            let pages = crate::layout::pages(doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 1);
            ["Q", "R", "V"].map(|text| {
                pages[0].draws.iter().find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                    _ => None,
                }).unwrap()
            })
        };
        let before = positions(&doc);
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert(
            "word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:defaultTabStop w:val="1800"/></w:settings>"#.to_vec(),
        );
        let after = positions(&doc);
        for (before, after) in before.into_iter().zip(after) {
            assert!((after - before - 54.).abs() < 0.1, "{before} → {after}");
        }
    }

    #[test]
    fn reserves_bottom_space_and_moves_the_reference_with_the_note() {
        let filler = r#"<w:p><w:r><w:t>Body</w:t></w:r></w:p>"#.repeat(5);
        let body = format!(
            r#"{filler}<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#
        );
        let doc = fixture(
            &body,
            r#"<w:p><w:r><w:footnoteRef/><w:t>日本語の注記</w:t></w:r></w:p>
            <w:p><w:r><w:t>Tiếng Việt</w:t></w:r></w:p><w:p><w:r><w:t>끝</w:t></w:r></w:p>"#,
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let on = pages
            .iter()
            .position(|page| glyphs(page).contains("Anchor1"))
            .unwrap();
        assert!(on > 0, "expected the note to cause a page break");
        let page = &pages[on];
        assert!(glyphs(page).contains("日本語の注記"));
        let separator = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Line { y, width, .. } if *width == 0.5 => Some(*y),
                _ => None,
            })
            .unwrap();
        let marker = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "1" && glyph.y < separator => Some(glyph),
                _ => None,
            })
            .unwrap();
        assert!(marker.size < 10.);
        assert!(separator > 66. && separator < page.height - 18.);
        assert!(
            pages[..on]
                .iter()
                .all(|page| !glyphs(page).contains("日本語の注記"))
        );
    }

    #[test]
    fn uses_inherited_numbering_and_restarts_at_the_section_override() {
        let mut doc = fixture(
            r#"<w:p><w:pPr><w:sectPr/></w:pPr><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
                <w:p><w:r><w:t>Other</w:t><w:footnoteReference w:id="8"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>First note</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        package.parts.insert("word/settings.xml".into(), br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr>
            <w:numFmt w:val="upperLetter"/><w:numStart w:val="4"/><w:numRestart w:val="eachSect"/>
            </w:footnotePr></w:settings>"#.to_vec());
        let body = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap()
            .replace(r#"<w:sectPr><w:pgSz"#, r#"<w:sectPr><w:footnotePr><w:numFmt w:val="lowerRoman"/><w:numStart w:val="8"/></w:footnotePr><w:type w:val="nextPage"/><w:pgSz"#);
        package
            .parts
            .insert("word/document.xml".into(), body.into_bytes());
        let note = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap()
            .replace("</w:footnotes>", r#"<w:footnote w:id="8"><w:p><w:r><w:t>Second note</w:t></w:r></w:p></w:footnote></w:footnotes>"#);
        package
            .parts
            .insert("word/footnotes.xml".into(), note.into_bytes());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let first = glyphs(&pages[0]);
        let second = glyphs(&pages[1]);
        let first = first.replace(' ', "");
        let second = second.replace(' ', "");
        assert!(
            first.contains("AnchorD") && first.contains("DFirstnote"),
            "{first}"
        );
        assert!(
            second.contains("Otherviii") && second.contains("viiiSecondnote"),
            "{second}"
        );
    }

    #[test]
    fn continuous_note_offset_affects_only_labels_in_its_section() {
        let doc = fixture(
            r#"<w:p><w:pPr><w:sectPr><w:footnotePr xmlns:x="urn:wxele:legacy-word-notes:1"><x:continuousNumberOffset value="5"/></w:footnotePr></w:sectPr></w:pPr>
                <w:r><w:t>A</w:t><w:footnoteReference w:id="7"/><w:t>B</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
                <w:p><w:r><w:t>C</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:footnoteRef/><w:t>Note</w:t></w:r></w:p>"#,
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let text: String = pages.iter().map(glyphs).collect();
        assert!(text.contains("A6B7") && text.contains("C3"), "{text}");
    }

    #[test]
    fn places_notes_beneath_the_last_body_line_and_honors_a_section_override() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
                <w:p><w:r><w:t>Last</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>Note</w:t></w:r></w:p>"#,
        );
        let positions = |doc: &Document| {
            let pages = crate::layout::pages(doc, &mut TextEngine::default()).unwrap();
            let page = &pages[0];
            let body = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.size > 10. => Some(glyph.y),
                    _ => None,
                })
                .fold(0., f32::max);
            let line = page
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Line { y, width, .. } if *width == 0.5 => Some(*y),
                    _ => None,
                })
                .unwrap();
            (body, line)
        };
        let (body, default) = positions(&doc);
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert(
            "word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr><w:pos w:val="beneathText"/></w:footnotePr></w:settings>"#.to_vec(),
        );
        let (same_body, beneath) = positions(&doc);
        assert_eq!(body, same_body);
        assert!(beneath > body && beneath - body < 20.);
        assert!(default - beneath > 30.);

        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let body = String::from_utf8(package.parts["word/document.xml"].clone())
            .unwrap()
            .replace(
                "<w:sectPr>",
                r#"<w:sectPr><w:footnotePr><w:pos w:val="pageBottom"/></w:footnotePr>"#,
            );
        package
            .parts
            .insert("word/document.xml".into(), body.into_bytes());
        assert_eq!(positions(&doc).1, default);
    }

    #[test]
    fn defers_footnote_body_to_section_end_and_numbers_it_on_the_reference_page() {
        for direction in ["lrTb", "tbRl"] {
            let mut doc = fixture(
                r#"<w:p><w:r><w:t>A</w:t><w:footnoteReference w:id="7"/>
                <w:t>B</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
                <w:p><w:pPr><w:pageBreakBefore/><w:sectPr/></w:pPr>
                <w:r><w:t>C</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
                <w:p><w:r><w:t>Next section</w:t></w:r></w:p>"#,
                r#"<w:p><w:r><w:footnoteRef/><w:t>Deferred note</w:t></w:r></w:p>"#,
            );
            let package = Arc::make_mut(doc.package.as_mut().unwrap());
            package.parts.insert("word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr>
            <w:pos w:val="sectEnd"/><w:numRestart w:val="eachPage"/>
            </w:footnotePr></w:settings>"#.to_vec());
            let document = String::from_utf8(package.parts["word/document.xml"].clone())
                .unwrap()
                .replace(
                    "<w:sectPr/>",
                    &format!(r#"<w:sectPr><w:textDirection w:val="{direction}"/></w:sectPr>"#),
                );
            package
                .parts
                .insert("word/document.xml".into(), document.into_bytes());
            let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
            let text = pages
                .iter()
                .map(|page| glyphs(page).replace(' ', ""))
                .collect::<Vec<_>>();
            assert_eq!(
                text,
                [
                    "A1B2",
                    "C11Deferrednote2Deferrednote1Deferrednote",
                    "Nextsection"
                ],
                "{direction}"
            );
        }
    }

    #[test]
    fn section_end_footnotes_use_the_default_or_document_separator() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
               <w:p><w:r><w:t>Last</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:footnoteRef/><w:t>Note</w:t></w:r></w:p>"#,
        );
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert("word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr>
                <w:pos w:val="sectEnd"/></w:footnotePr></w:settings>"#.to_vec());
        let render = |doc: &Document| {
            let pages = crate::layout::pages(doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 1);
            let page = &pages[0];
            let line = page.draws.iter().find_map(|draw| match draw {
                Draw::Line {
                    x, y, x2, width, ..
                } if *width == 0.5 => Some((*y, *x2 - *x)),
                _ => None,
            });
            if let Some((y, _)) = line {
                let glyph_y = |value| {
                    page.draws
                        .iter()
                        .find_map(|draw| match draw {
                            Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph.y),
                            _ => None,
                        })
                        .unwrap()
                };
                assert!(glyph_y("L") < y && y < glyph_y("N"));
            }
            (glyphs(page).replace(' ', ""), line)
        };
        let (text, line) = render(&doc);
        assert_eq!(text, "Anchor1Last1Note");
        assert_eq!(line.unwrap().1, 72.);
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let original = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap();
        package.parts.insert("word/footnotes.xml".into(), original.replace("</w:footnotes>",
            r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:jc w:val="center"/></w:pPr>
                <w:r><w:t>Boundary</w:t></w:r></w:p></w:footnote>
               </w:footnotes>"#).into_bytes());
        assert_eq!(render(&doc), ("Anchor1LastBoundary1Note".into(), None));
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == "B" && glyph.x > pages[0].width * 0.3
        )));
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let original = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap();
        package.parts.insert(
            "word/footnotes.xml".into(),
            original
                .replace(
                    "<w:t>Boundary</w:t>",
                    r#"<w:ruby><w:rt><w:r><w:rPr><w:color w:val="224466"/></w:rPr><w:t>やま</w:t></w:r></w:rt>
                    <w:rubyBase><w:r><w:t>山</w:t></w:r></w:rubyBase></w:ruby>"#,
                )
                .into_bytes(),
        );
        assert_eq!(render(&doc), ("Anchor1Last山やま1Note".into(), None));
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == "や" && glyph.color == [0x22, 0x44, 0x66]
        )));
    }

    #[test]
    fn repeats_section_end_footnote_continuation_separator_on_later_pages() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            &(0..24)
                .map(|index| format!("<w:p><w:r><w:t>Entry-{index:02}</w:t></w:r></w:p>"))
                .collect::<String>(),
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        package.parts.insert("word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr>
            <w:pos w:val="sectEnd"/></w:footnotePr></w:settings>"#.to_vec());
        let original = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap();
        package.parts.insert("word/footnotes.xml".into(), original.replace("</w:footnotes>",
            r#"<w:footnote w:type="continuationSeparator" w:id="0"><w:p>
            <w:pPr><w:ind w:left="400" w:right="200"/></w:pPr><w:r><w:continuationSeparator/></w:r></w:p>
            <w:p><w:r><w:t>Continued</w:t></w:r></w:p></w:footnote></w:footnotes>"#).into_bytes());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages.len() > 2);
        assert!(
            glyphs(&pages[0])
                .replace(' ', "")
                .starts_with("Anchor11Entry-00")
        );
        assert!(!glyphs(&pages[0]).contains("Continued"));
        for page in &pages[1..] {
            let text = glyphs(page).replace(' ', "");
            assert!(text.starts_with("ContinuedEntry-"), "{text}");
            assert_eq!(text.matches("Continued").count(), 1);
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Line {x, x2, width, ..}
                    if *width == 0.5 && (*x - 38.).abs() < 0.1 && (*x2 - *x - 184.).abs() < 0.1))
            );
        }
        assert!(
            glyphs(pages.last().unwrap())
                .replace(' ', "")
                .ends_with("Entry-23")
        );
    }

    #[test]
    fn continuation_separators_keep_note_lines_out_of_top_spacing_suppression() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            &(0..9)
                .map(|index| format!(r#"<w:p><w:pPr><w:spacing w:line="600" w:lineRule="exact"/></w:pPr><w:r><w:t>Entry-{index}</w:t></w:r></w:p>"#))
                .collect::<String>(),
        );
        let settings = |compat| format!(r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnotePr><w:pos w:val="sectEnd"/></w:footnotePr>{compat}</w:settings>"#).into_bytes();
        let print = |doc: &Document| {
            crate::layout::pages(doc, &mut TextEngine::default()).unwrap()
        };
        let set_settings = |doc: &mut Document, compat| {
            Arc::make_mut(doc.package.as_mut().unwrap())
                .parts
                .insert("word/settings.xml".into(), settings(compat));
        };
        set_settings(&mut doc, "");
        let ordinary = print(&doc);
        assert!(ordinary.len() > 1);
        set_settings(&mut doc, "<w:compat><w:suppressTopSpacing/></w:compat>");
        let suppress_top = print(&doc);
        let positions = |pages: &[Page]| {
            pages.iter().map(|page| {
                page.draws.iter().filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "E" => Some(glyph.y),
                    _ => None,
                }).collect::<Vec<_>>()
            }).collect::<Vec<_>>()
        };
        assert_eq!(positions(&ordinary), positions(&suppress_top));
    }

    #[test]
    fn endnotes_use_their_own_first_and_continuation_separators() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:endnoteReference w:id="7"/></w:r></w:p>"#,
            &(0..24)
                .map(|index| format!("<w:p><w:r><w:t>Entry-{index:02}</w:t></w:r></w:p>"))
                .collect::<String>(),
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let endnotes = String::from_utf8(package.parts.remove("word/footnotes.xml").unwrap())
            .unwrap()
            .replace("w:footnote", "w:endnote")
            .replace("</w:endnotes>", r#"
                <w:endnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/><w:t>Endnotes begin</w:t></w:r></w:p></w:endnote>
                <w:endnote w:type="continuationSeparator" w:id="0">
                    <w:p><w:r><w:continuationSeparator/><w:t>Endnotes continued</w:t></w:r></w:p></w:endnote>
                </w:endnotes>"#);
        package
            .parts
            .insert("word/endnotes.xml".into(), endnotes.into_bytes());
        let path = "word/_rels/document.xml.rels";
        let relations = String::from_utf8(package.parts[path].clone())
            .unwrap()
            .replace("footnotes", "endnotes");
        package.parts.insert(path.into(), relations.into_bytes());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages.len() > 2);
        for page in &pages {
            let x = page.draws.iter().find_map(|draw| match draw {
                Draw::Line { x, .. } => Some(*x),
                _ => None,
            });
            assert_eq!(x, Some(18.));
        }
        assert!(
            glyphs(&pages[0])
                .replace(' ', "")
                .starts_with("AnchoriEndnotesbeginiEntry-00")
        );
        for page in &pages[1..] {
            let text = glyphs(page).replace(' ', "");
            assert!(text.starts_with("EndnotescontinuedEntry-"), "{text}");
            assert_eq!(text.matches("Endnotescontinued").count(), 1);
        }
        assert!(
            glyphs(pages.last().unwrap())
                .replace(' ', "")
                .ends_with("Entry-23")
        );
    }

    #[test]
    fn tall_footnote_line_can_use_the_full_continuation_page() {
        let doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>First line</w:t></w:r></w:p>
               <w:p><w:pPr><w:spacing w:line="1800" w:lineRule="exact"/></w:pPr>
               <w:r><w:t>Continuation</w:t></w:r></w:p>"#,
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        assert!(glyphs(&pages[0]).contains("First line"));
        assert!(glyphs(&pages[1]).contains("Continuation"));
        assert!(pages[1].draws.iter().all(|draw| {
            !matches!(draw, Draw::Glyph(glyph) if glyph.y > pages[1].height - 18.)
        }));
    }

    #[test]
    fn renders_document_separators_on_their_respective_pages() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            &(0..24)
                .map(|index| format!("<w:p><w:r><w:t>Note-{index:02}</w:t></w:r></w:p>"))
                .collect::<String>(),
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let original = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap();
        let notes = original.replace("</w:footnotes>", r#"
            <w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:t>Notes begin</w:t></w:r></w:p></w:footnote>
            <w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p>
            <w:p><w:r><w:t>Notes continued</w:t></w:r></w:p></w:footnote>
            <w:footnote w:type="continuationNotice" w:id="1"><w:p><w:r><w:t>Continues next page</w:t></w:r></w:p></w:footnote>
            </w:footnotes>"#);
        package
            .parts
            .insert("word/footnotes.xml".into(), notes.into_bytes());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages.len() > 2);
        assert!(glyphs(&pages[0]).replace(' ', "").contains("Notesbegin"));
        for page in &pages[..pages.len() - 1] {
            assert!(glyphs(page).replace(' ', "").ends_with("Continuesnextpage"));
            assert!(
                page.draws
                    .iter()
                    .all(|draw| !matches!(draw, Draw::Glyph(glyph)
                if glyph.y > page.height - 18.))
            );
        }
        let last = glyphs(pages.last().unwrap()).replace(' ', "");
        assert!(last.ends_with("Note-23"), "{last}");
        assert!(
            pages[0]
                .draws
                .iter()
                .all(|draw| !matches!(draw, Draw::Line { .. }))
        );
        for page in &pages[1..] {
            assert!(!glyphs(page).replace(' ', "").contains("Notesbegin"));
            assert!(glyphs(page).replace(' ', "").contains("Notescontinued"));
            assert!(page.draws.iter().any(
                |draw| matches!(draw, Draw::Line { x, x2, .. } if (*x2 - *x - 214.).abs() < 0.1)
            ));
        }
    }

    #[test]
    fn places_endnotes_at_document_or_section_end_and_defers_suppressed_sections() {
        let mut doc = fixture(
            r#"<w:p><w:pPr><w:sectPr/></w:pPr><w:r><w:t>One</w:t><w:endnoteReference w:id="7"/></w:r></w:p>
                <w:p><w:r><w:t>Two</w:t><w:endnoteReference w:id="8"/></w:r></w:p>"#,
            "",
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let document = String::from_utf8(package.parts["word/document.xml"].clone())
            .unwrap()
            .replace(
                "<w:sectPr><w:pgSz",
                r#"<w:sectPr><w:type w:val="nextPage"/><w:pgSz"#,
            );
        package
            .parts
            .insert("word/document.xml".into(), document.as_bytes().to_vec());
        package.parts.insert("word/endnotes.xml".into(), br#"<w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:endnote w:id="7"><w:p><w:r><w:endnoteRef/><w:t>First endnote</w:t></w:r></w:p></w:endnote>
            <w:endnote w:id="8"><w:p><w:r><w:endnoteRef/><w:t>Second endnote</w:t></w:r></w:p></w:endnote>
            </w:endnotes>"#.to_vec());
        let relations = String::from_utf8(package.parts["word/_rels/document.xml.rels"].clone()).unwrap()
            .replace("</Relationships>", r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes" Target="endnotes.xml"/></Relationships>"#);
        package.parts.insert(
            "word/_rels/document.xml.rels".into(),
            relations.into_bytes(),
        );
        let render = |doc: &Document| {
            crate::layout::pages(doc, &mut TextEngine::default())
                .unwrap()
                .iter()
                .map(|page| glyphs(page).replace(' ', ""))
                .collect::<Vec<_>>()
        };
        let pages = render(&doc);
        assert_eq!(pages, ["Onei", "TwoiiiFirstendnoteiiSecondendnote"]);
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert("word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:endnotePr><w:pos w:val="sectEnd"/></w:endnotePr></w:settings>"#.to_vec());
        assert_eq!(render(&doc), ["OneiiFirstendnote", "TwoiiiiSecondendnote"]);
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert(
            "word/document.xml".into(),
            document
                .replace("<w:sectPr/>", "<w:sectPr><w:noEndnote/></w:sectPr>")
                .into_bytes(),
        );
        assert_eq!(render(&doc), pages);
    }

    #[test]
    fn renders_run_styles_and_ruby_inside_note_text() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r>
            <w:r><w:rPr><w:rStyle w:val="NoteAccent"/></w:rPr><w:t>Accent</w:t></w:r>
            <w:r><w:ruby><w:rt><w:r><w:t>や</w:t></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>かくし</w:t></w:r>
            <w:r><w:t>ま</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>山</w:t></w:r></w:rubyBase></w:ruby></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>Invisible</w:t></w:r></w:p>"#,
        );
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert("word/styles.xml".into(),
            br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                <w:style w:type="character" w:styleId="NoteAccent"><w:rPr><w:color w:val="A00030"/><w:sz w:val="34"/></w:rPr></w:style>
                </w:styles>"#.to_vec());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let text = glyphs(&pages[0]);
        assert!(
            text.contains("Accent") && text.contains("やま") && !text.contains("Invisible"),
            "{text}"
        );
        assert!(pages[0].draws.iter().any(|draw| matches!(draw, Draw::Glyph(glyph)
            if glyph.unicode == "A" && glyph.color == [0xA0, 0, 0x30] && (glyph.size - 17.).abs() < 0.1)));
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert(
            "word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:printHiddenText/></w:settings>"#.to_vec(),
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(glyphs(&pages[0]).contains("やかくしま"));
    }

    #[test]
    fn preserves_ruby_when_printing_a_note_reference_between_parent_characters() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:ruby><w:rt><w:r><w:t>はるなつあき</w:t></w:r></w:rt>
            <w:rubyBase><w:r><w:t>春</w:t><w:footnoteReference w:id="7"/><w:t>夏</w:t>
            <w:endnoteReference w:id="7"/><w:t>秋</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#,
            r#"<w:p><w:r><w:footnoteRef/><w:t>Footnote</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        package.parts.insert("word/endnotes.xml".into(), br#"<w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:endnote w:id="7"><w:p><w:r><w:endnoteRef/><w:t>Endnote</w:t></w:r></w:p></w:endnote></w:endnotes>"#.to_vec());
        let mut rels = package.get("word/_rels/document.xml.rels").unwrap();
        rels.push(
            rels.new_child("Relationship")
                .with("Id", "rId2")
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes",
                )
                .with("Target", "endnotes.xml"),
        );
        package.put("word/_rels/document.xml.rels", &rels);
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let printed: String = pages.iter().map(glyphs).collect();
        for expected in ["春1夏i秋", "はるなつあき", "1Footnote", "iEndnote"] {
            assert!(printed.contains(expected), "missing {expected}: {printed}");
        }
    }

    #[test]
    fn renumbers_footnote_references_and_text_on_each_printed_page() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>First</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
               <w:p><w:r><w:t>Second</w:t><w:footnoteReference w:id="8"/></w:r></w:p>
               <w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Third</w:t><w:footnoteReference w:id="9"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:footnoteRef/><w:t>First note</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        package.parts.insert("word/settings.xml".into(), br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:footnotePr><w:numStart w:val="9"/><w:numRestart w:val="eachPage"/></w:footnotePr></w:settings>"#.to_vec());
        let xml = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap()
            .replace("</w:footnotes>", r#"<w:footnote w:id="8"><w:p><w:r><w:footnoteRef/><w:t>Second note</w:t></w:r></w:p></w:footnote>
            <w:footnote w:id="9"><w:p><w:r><w:footnoteRef/><w:t>Third note</w:t></w:r></w:p></w:footnote></w:footnotes>"#);
        package
            .parts
            .insert("word/footnotes.xml".into(), xml.into_bytes());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let first = glyphs(&pages[0]).replace(' ', "");
        let second = glyphs(&pages[1]).replace(' ', "");
        assert_eq!(first, "First9Second109Firstnote10Secondnote");
        assert_eq!(second, "Third99Thirdnote");
    }

    #[test]
    fn page_numbering_counts_footnotes_and_endnotes_independently() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>A</w:t><w:endnoteReference w:id="7"/><w:t>B</w:t><w:footnoteReference w:id="7"/>
                <w:t>C</w:t><w:endnoteReference w:id="7"/><w:t>D</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
               <w:p><w:pPr><w:pageBreakBefore/></w:pPr>
                <w:r><w:t>E</w:t><w:endnoteReference w:id="7"/><w:t>F</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:footnoteRef/><w:t>Foot</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        package.parts.insert(
            "word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:footnotePr><w:numStart w:val="9"/><w:numRestart w:val="eachPage"/></w:footnotePr>
            <w:endnotePr><w:numFmt w:val="japaneseCounting"/><w:numStart w:val="12"/><w:numRestart w:val="eachPage"/></w:endnotePr>
            </w:settings>"#
                .to_vec(),
        );
        package.parts.insert("word/endnotes.xml".into(), br#"<w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:endnote w:id="7"><w:p><w:r><w:endnoteRef/><w:t>End</w:t></w:r></w:p></w:endnote></w:endnotes>"#.to_vec());
        let mut rels = package.get("word/_rels/document.xml.rels").unwrap();
        rels.push(
            rels.new_child("Relationship")
                .with("Id", "rId2")
                .with(
                    "Type",
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes",
                )
                .with("Target", "endnotes.xml"),
        );
        package.put("word/_rels/document.xml.rels", &rels);
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let first = glyphs(&pages[0]).replace(' ', "");
        let second = glyphs(&pages[1]).replace(' ', "");
        assert_eq!(first, "A十二B9C十三D109Foot10Foot");
        assert_eq!(second, "E十二F9十二End十三End十二End9Foot");
    }

    #[test]
    fn places_vertical_footnotes_on_the_reference_page_at_the_block_end() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>本文</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
            <w:p><w:pPr><w:pageBreakBefore/></w:pPr>
                <w:r><w:t>本文</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:footnoteRef/><w:t>脚注</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let path = "word/document.xml";
        let body = String::from_utf8(package.parts[path].clone())
            .unwrap()
            .replace("<w:sectPr>", r#"<w:sectPr><w:textDirection w:val="tbRl"/>"#);
        package.parts.insert(path.into(), body.into_bytes());
        package.parts.insert(
            "word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:footnotePr><w:numStart w:val="9"/><w:numRestart w:val="eachPage"/></w:footnotePr>
            </w:settings>"#
                .to_vec(),
        );
        let positions = |doc: &Document| {
            let pages = crate::layout::pages(doc, &mut TextEngine::default()).unwrap();
            assert_eq!(pages.len(), 2);
            pages
                .iter()
                .map(|page| {
                    assert!(glyphs(page).replace(' ', "").contains("本文99脚注"));
                    let x_for = |value| {
                        page.draws
                            .iter()
                            .find_map(|draw| match draw {
                                Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph.x),
                                _ => None,
                            })
                            .unwrap()
                    };
                    let x = page
                        .draws
                        .iter()
                        .find_map(|draw| match draw {
                            Draw::Line {
                                x,
                                x2,
                                y,
                                y2,
                                width,
                                ..
                            } if *width == 0.5 && (x - x2).abs() < 0.1 && (y - y2).abs() > 10. => {
                                Some(*x)
                            }
                            _ => None,
                        })
                        .unwrap();
                    assert!(x_for("脚") < x && x < x_for("本"));
                    x
                })
                .collect::<Vec<_>>()
        };
        let left = positions(&doc);
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let path = "word/settings.xml";
        let settings = String::from_utf8(package.parts[path].clone())
            .unwrap()
            .replace(
                "<w:footnotePr>",
                r#"<w:footnotePr><w:pos w:val="beneathText"/>"#,
            );
        package.parts.insert(path.into(), settings.into_bytes());
        let beneath = positions(&doc);
        assert!(
            beneath
                .iter()
                .zip(left)
                .all(|(near, far)| *near > far + 30.)
        );
    }

    #[test]
    fn table_cell_widow_control_keeps_a_three_line_paragraph_together() {
        let render = |lines, widow| {
            let filler = r#"<w:p><w:r><w:t>Row line</w:t></w:r></w:p>"#.repeat(lines);
            let body = format!(
                r#"<w:tbl><w:tblPr><w:tblW w:type="dxa" w:w="4000"/><w:tblLayout w:type="fixed"/></w:tblPr>
                <w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc>
                <w:tcPr><w:tcW w:type="dxa" w:w="4000"/></w:tcPr>
                {filler}<w:p><w:pPr><w:widowControl w:val="{widow}"/></w:pPr>
                <w:r><w:t>First</w:t><w:br/><w:t>Middle</w:t><w:br/><w:t>Last</w:t></w:r></w:p>
                </w:tc></w:tr></w:tbl>"#
            );
            crate::layout::pages(&fixture(&body, ""), &mut TextEngine::default())
                .unwrap()
                .iter()
                .map(glyphs)
                .collect::<Vec<_>>()
        };
        let lines = (1..=10)
            .find(|&lines| {
                let pages = render(lines, 0);
                matches!(
                    (pages.iter().position(|text| text.contains("First")),
                     pages.iter().position(|text| text.contains("Last"))),
                    (Some(first), Some(last)) if first < last
                )
            })
            .expect("the control table splits the paragraph");
        let pages = render(lines, 1);
        assert!(pages.iter().any(|text| text.contains("FirstMiddleLast")));
    }

    #[test]
    fn table_cell_keep_next_moves_linked_paragraphs_to_the_same_page() {
        let render = |lines, keep| {
            let filler = r#"<w:p><w:r><w:t>Row line</w:t></w:r></w:p>"#.repeat(lines);
            let body = format!(
                r#"<w:tbl><w:tblPr><w:tblW w:type="dxa" w:w="4000"/><w:tblLayout w:type="fixed"/></w:tblPr>
                <w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc>
                <w:tcPr><w:tcW w:type="dxa" w:w="4000"/></w:tcPr>
                {filler}<w:p><w:pPr><w:keepNext w:val="{keep}"/></w:pPr><w:r><w:t>First</w:t></w:r></w:p>
                <w:p><w:r><w:t>Second</w:t></w:r></w:p>
                </w:tc></w:tr></w:tbl>"#
            );
            crate::layout::pages(&fixture(&body, ""), &mut TextEngine::default())
                .unwrap()
                .iter()
                .map(glyphs)
                .collect::<Vec<_>>()
        };
        let lines = (1..=10)
            .find(|&lines| {
                let pages = render(lines, 0);
                pages.iter().position(|text| text.contains("First"))
                    < pages.iter().position(|text| text.contains("Second"))
            })
            .expect("the control table separates the two paragraphs");
        let pages = render(lines, 1);
        assert!(
            pages
                .iter()
                .skip(1)
                .any(|text| text.contains("First") && text.contains("Second"))
        );
    }

    #[test]
    fn keeps_a_table_footnote_with_its_line_when_a_row_spans_pages() {
        let filler = r#"<w:p><w:r><w:t>Row line</w:t></w:r></w:p>"#.repeat(12);
        let body = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:type="dxa" w:w="4000"/><w:tblLayout w:type="fixed"/></w:tblPr>
            <w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc>
            <w:tcPr><w:tcW w:type="dxa" w:w="4000"/></w:tcPr>
            {filler}<w:p><w:r><w:t>Cell anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
            </w:tc></w:tr></w:tbl>"#
        );
        let doc = fixture(&body, r#"<w:p><w:r><w:t>Cell note</w:t></w:r></w:p>"#);
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let text: Vec<_> = pages
            .iter()
            .map(|page| glyphs(page).replace(' ', ""))
            .collect();
        let anchor = text
            .iter()
            .position(|page| page.contains("Cellanchor1"))
            .unwrap();
        assert!(anchor > 0, "{text:?}");
        assert!(text[anchor].contains("1Cellnote"), "{text:?}");
        assert_eq!(
            text.iter().filter(|page| page.contains("Cellnote")).count(),
            1
        );
    }

    fn picture(width: i32) -> String {
        format!(
            r#"<w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">
            <wp:extent cx="{width}" cy="101600"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
            <a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
            <pic:blipFill><a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="rId2"/></pic:blipFill>
            </pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
        )
    }

    #[test]
    fn preserves_order_of_a_reference_between_inline_images_at_the_same_text_offset() {
        let body = format!(
            r#"<w:p><w:r><w:t>Before</w:t></w:r>{}
            <w:r><w:footnoteReference w:id="7"/></w:r>{}<w:r><w:t>After</w:t></w:r></w:p>"#,
            picture(101600),
            picture(152400)
        );
        let mut doc = fixture(&body, r#"<w:p><w:r><w:t>Image note</w:t></w:r></w:p>"#);
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let relations = String::from_utf8(package.parts["word/_rels/document.xml.rels"].clone()).unwrap()
            .replace("</Relationships>", r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pixel.png"/></Relationships>"#);
        package.parts.insert(
            "word/_rels/document.xml.rels".into(),
            relations.into_bytes(),
        );
        let mut image = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([23, 45, 67, 255]))
            .write_to(&mut image, image::ImageFormat::Png)
            .unwrap();
        package
            .parts
            .insert("word/media/pixel.png".into(), image.into_inner());

        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let page = &pages[0];
        let pictures = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Image { x, w, .. } => Some((*x, *w)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let marker = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "1" && glyph.y < 50. => Some(glyph.x),
                _ => None,
            })
            .unwrap();
        assert_eq!(pictures.len(), 2);
        assert!(
            pictures[0].0 < marker && marker < pictures[1].0,
            "{pictures:?} {marker}"
        );
        assert!(glyphs(page).contains("Image note"));
    }

    #[test]
    fn draws_inline_images_from_footnote_and_endnote_relationships() {
        let note = format!(
            r#"<w:p><w:r><w:footnoteRef/><w:t>Foot illustration</w:t></w:r>{}</w:p>"#,
            picture(101600)
        );
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/><w:endnoteReference w:id="8"/></w:r></w:p>"#,
            &note,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let footnote =
            String::from_utf8(package.parts.remove("word/footnotes.xml").unwrap()).unwrap();
        let separator = format!(
            r#"<w:footnote w:id="-1" w:type="separator"><w:p><w:r><w:ruby>
            <w:rt><w:r><w:t>とうきょう</w:t></w:r></w:rt>
            <w:rubyBase><w:r><w:t>東</w:t></w:r>{}<w:r><w:t>京</w:t></w:r></w:rubyBase>
            </w:ruby></w:r></w:p></w:footnote></w:footnotes>"#,
            picture(76200),
        );
        package.parts.insert(
            "word/notes/foot.xml".into(),
            footnote.replace("</w:footnotes>", &separator).into_bytes(),
        );
        package.parts.insert("word/endnotes.xml".into(), format!(r#"<w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:endnote w:id="8"><w:p><w:r><w:endnoteRef/><w:t>End illustration</w:t></w:r>{}</w:p></w:endnote>
            </w:endnotes>"#, picture(152400)).into_bytes());
        let relations = String::from_utf8(package.parts["word/_rels/document.xml.rels"].clone()).unwrap()
            .replace("Target=\"footnotes.xml\"", "Target=\"notes/foot.xml\"")
            .replace("</Relationships>", r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes" Target="endnotes.xml"/></Relationships>"#);
        package.parts.insert(
            "word/_rels/document.xml.rels".into(),
            relations.into_bytes(),
        );
        for (part, target, name) in [
            (
                "word/notes/_rels/foot.xml.rels",
                "../media/foot.png",
                "word/media/foot.png",
            ),
            (
                "word/_rels/endnotes.xml.rels",
                "media/end.png",
                "word/media/end.png",
            ),
        ] {
            package.parts.insert(part.into(), format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{target}"/>
                </Relationships>"#).into_bytes());
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(1, 1, image::Rgba([23, 45, 67, 255]))
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            package.parts.insert(name.into(), bytes.into_inner());
        }

        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let page = &pages[0];
        let images: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Image { y, w, .. } => Some((*y, *w)),
                _ => None,
            })
            .collect();
        assert_eq!(images.len(), 3);
        assert!(
            (images[0].1 - 12.).abs() < 0.01
                && (images[1].1 - 6.).abs() < 0.01
                && (images[2].1 - 8.).abs() < 0.01,
            "{images:?}"
        );
        assert!(images[0].0 < images[1].0);
        assert!(images[1].0 < images[2].0);
        let text = glyphs(page);
        assert!(
            text.contains("End illustration")
                && text.contains("Foot illustration")
                && text.contains("とうきょう"),
            "{text}"
        );
    }

    #[test]
    fn reserves_the_full_page_width_for_footnotes_in_two_columns() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Left alpha</w:t><w:br/><w:t>Left beta</w:t><w:br w:type="column"/><w:t>Right anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>A note uses the full body width of the page.</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let xml = String::from_utf8(package.parts["word/document.xml"].clone())
            .unwrap()
            .replace(
                "</w:sectPr>",
                r#"<w:cols w:num="2" w:space="320"/><w15:footnoteColumns xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" w:val="1"/></w:sectPr>"#,
            );
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let page = &pages[0];
        let (separator_x, separator_y) = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Line { x, y, width, .. } if *width == 0.5 => Some((*x, *y)),
                _ => None,
            })
            .unwrap();
        assert!((separator_x - 18.).abs() < 0.1);
        assert!(page.draws.iter().all(
            |draw| !matches!(draw, Draw::Glyph(glyph) if glyph.size > 10. && glyph.y >= separator_y)
        ));
        assert!(page.draws.iter().any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "1" && glyph.x > 130. && glyph.y < separator_y)));
        assert!(glyphs(page).contains("A note uses the full body width of the page."));
    }

    #[test]
    fn lays_out_notes_in_two_columns_when_requested() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>Body 1</w:t></w:r></w:p>
            <w:p><w:r><w:t>Body 2</w:t></w:r></w:p>
            <w:p><w:r><w:t>Body 3</w:t></w:r></w:p>
            <w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>Alpha</w:t></w:r></w:p>
            <w:p><w:r><w:t>Bravo</w:t></w:r></w:p>
            <w:p><w:r><w:t>Charlie</w:t></w:r></w:p>
            <w:p><w:r><w:t>Delta</w:t></w:r></w:p>
            <w:p><w:r><w:t>Echo</w:t></w:r></w:p>
            <w:p><w:r><w:t>Foxtrot</w:t></w:r></w:p>"#,
        );
        let package = Arc::make_mut(doc.package.as_mut().unwrap());
        let xml = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap()
            .replace(r#"w:h="2720""#, r#"w:h="3400""#)
            .replace("</w:sectPr>", r#"<w15:footnoteColumns xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" w:val="2"/></w:sectPr>"#);
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        let doc = docx::read(package.clone()).unwrap();
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let position = |label| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == label => Some((glyph.x, glyph.y)),
                    _ => None,
                })
                .unwrap()
        };
        let first = position("C");
        let second = position("F");
        assert!(
            second.0 - first.0 > 100. && (second.1 - first.1).abs() < 0.1,
            "{first:?} {second:?}"
        );
    }

    #[test]
    fn keeps_new_reference_with_its_note_after_a_long_continuation() {
        for columns in [1, 2] {
            let mut doc = fixture(
                r#"<w:p><w:r><w:t>First anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>
                 <w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Next anchor</w:t><w:footnoteReference w:id="8"/></w:r></w:p>"#,
                &(0..32)
                    .map(|index| format!("<w:p><w:r><w:t>Line-{index:02}</w:t></w:r></w:p>"))
                    .collect::<String>(),
            );
            let package = Arc::make_mut(doc.package.as_mut().unwrap());
            let document = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap()
                .replace("</w:sectPr>", &format!(r#"<w15:footnoteColumns xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" w:val="{columns}"/></w:sectPr>"#));
            package
                .parts
                .insert("word/document.xml".into(), document.into_bytes());
            let notes = String::from_utf8(package.parts["word/footnotes.xml"].clone()).unwrap()
                .replace("</w:footnotes>", r#"<w:footnote w:id="8"><w:p><w:r><w:t>Second note</w:t></w:r></w:p></w:footnote></w:footnotes>"#);
            package
                .parts
                .insert("word/footnotes.xml".into(), notes.into_bytes());
            let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
            let text: Vec<_> = pages
                .iter()
                .map(|page| glyphs(page).replace(' ', ""))
                .collect();
            let anchor = text
                .iter()
                .position(|page| page.contains("Nextanchor2"))
                .unwrap();
            assert!(anchor > 1, "{columns}: {text:?}");
            assert!(text[anchor].contains("2Secondnote"), "{columns}: {text:?}");
            assert!(text[..=anchor].iter().any(|page| page.contains("Line-31")));
        }
    }

    #[test]
    fn preserves_footnotes_when_omitting_hidden_text_before_the_reference() {
        let mut doc = fixture(
            r#"<w:p><w:r><w:t>First page</w:t><w:br w:type="page"/></w:r>
            <w:r><w:rPr><w:vanish/></w:rPr><w:t>Hidden before the referenced passage</w:t></w:r>
            <w:r><w:t>日本語</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>Visible note</w:t></w:r></w:p>"#,
        );
        let render = |doc: &Document| {
            crate::layout::pages(doc, &mut TextEngine::default())
                .unwrap()
                .iter()
                .map(glyphs)
                .collect::<Vec<_>>()
        };
        let text = render(&doc);
        assert_eq!(text.len(), 2);
        assert!(!text.concat().contains("Hidden"));
        assert!(!text[0].contains("Visible note"));
        assert!(
            text[1].contains("日本語1") && text[1].contains("Visible note"),
            "{text:?}"
        );
        Arc::make_mut(doc.package.as_mut().unwrap()).parts.insert(
            "word/settings.xml".into(),
            br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:printHiddenText/></w:settings>"#.to_vec(),
        );
        let text = render(&doc);
        assert!(
            text[1].contains("Hidden") && text[1].contains("Visible note"),
            "{text:?}"
        );
    }

    #[test]
    fn carries_long_note_lines_to_later_pages() {
        let doc = fixture(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:footnoteReference w:id="7"/></w:r></w:p>"#,
            &(0..24)
                .map(|index| format!("<w:p><w:r><w:t>Note-{index:02}</w:t></w:r></w:p>"))
                .collect::<String>(),
        );
        let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert!(pages.len() > 1);
        assert!(glyphs(&pages[0]).contains("Note-00"));
        assert!(glyphs(pages.last().unwrap()).contains("Note-23"));
        let all = pages.iter().map(glyphs).collect::<String>();
        for index in 0..24 {
            assert_eq!(all.matches(&format!("Note-{index:02}")).count(), 1);
        }
    }
}
