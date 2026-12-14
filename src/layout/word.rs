pub(crate) use lists::editor_labels;
mod headers;
mod lists;
pub(super) mod tables;
use super::*;
mod notes;
use crate::formats::{
    docx::{self, SectionColumns, SectionStart},
    docx_headers::{
        AnchorFrame, AnchorPosition, CharacterGrid, DEFAULT_TAB_INTERVAL, FloatingImage, Headers,
        LineRestart, PageAlignment,
    },
    word_notes::NoteKind,
};
const EPSILON: f32 = 0.001;

#[derive(Clone, Copy, PartialEq)]
enum BreakBefore {
    None,
    Paragraph,
    Explicit,
    Column,
}
struct Block {
    trailing_note: Option<NoteKind>,
    note_source: Option<(usize, std::ops::RangeInclusive<usize>)>,
    notes: Vec<(usize, notes::Footnote)>,
    starts_paragraph: bool,
    heading: Option<(String, u8)>,
    floating: Vec<(usize, FloatingImage)>,
    line_count: LineCount,
    reflow: Option<Box<Reflow>>,
    repeat_header: Option<std::sync::Arc<RepeatedHeader>>,
    keep_height: f32,
    draws: Vec<Draw>,
    facing_draws: Option<Vec<Draw>>,
    shading: Option<(crate::formats::docx_tables::Shading, ParagraphIndent)>,
    borders: Option<ParagraphBorderFragment>,
    lines: Vec<ShapedLine>,
    before: f32,
    after: f32,
    spacing_discount: f32,
    break_before: BreakBefore,
    rules: ParagraphPagination,
    exact: bool,
    natural_first_line: bool,
}

#[derive(Clone)]
struct ParagraphBorderFragment {
    borders: WordParagraphBorders,
    indent: ParagraphIndent,
    top: bool,
    bottom: bool,
    between: bool,
    joined_before: bool,
}

impl ParagraphBorderFragment {
    fn draw(
        &self,
        draws: &mut Vec<Draw>,
        [x, y, width, height]: [f32; 4],
        first: bool,
        last: bool,
        leading_gap: f32,
        inside_left: Option<bool>,
    ) {
        let [top, right, bottom, left, between] = &self.borders.edges;
        let space =
            |edge: &Option<(WordBorder, f32)>| edge.as_ref().map_or(0., |(_, space)| *space);
        let x1 = x + self.indent.left - space(left);
        let x2 = x + width - self.indent.right + space(right);
        if x1 >= x2 {
            return;
        }
        let y1 = if first && self.top {
            y - space(top)
        } else if first && self.joined_before {
            y - leading_gap
        } else {
            y
        };
        let y2 = if last && self.bottom {
            y + height + space(bottom)
        } else {
            y + height
        };
        let bar_x = inside_left.map(|left| {
            let spacing = space(&self.borders.bar);
            if left {
                x + self.indent.left - spacing
            } else {
                x + width - self.indent.right + spacing
            }
        });
        for (edge, enabled, coords) in [
            (top, first && self.top, [x1, y1, x2, y1]),
            (right, true, [x2, y1, x2, y2]),
            (bottom, last && self.bottom, [x1, y2, x2, y2]),
            (left, true, [x1, y1, x1, y2]),
            (between, last && self.between, [x1, y2, x2, y2]),
            (
                &self.borders.bar,
                bar_x.is_some(),
                [bar_x.unwrap_or(0.), y1, bar_x.unwrap_or(0.), y2],
            ),
        ] {
            if enabled && let Some((border, _)) = edge {
                let [a, b, c, d] = coords;
                let pattern = tables::border_dash(&border.style);
                if (a != c || b < d) && border.width > 0. && !pattern.is_empty() {
                    let dash: Vec<_> = pattern.iter().map(|part| part * border.width).collect();
                    let period = dash.iter().sum::<f32>();
                    let [r, g, b_color] = border.color;
                    draws.push(Draw::Path {
                        commands: vec![PathCommand::Move([a, b]), PathCommand::Line([c, d])],
                        fill: None,
                        stroke: Some(ShapeStroke {
                            color: [r, g, b_color, 255],
                            width: border.width,
                            dash,
                            style: StrokeStyle {
                                dash_offset: (a == c).then(|| b.rem_euclid(period)),
                                ..Default::default()
                            },
                        }),
                    });
                } else {
                    tables::rule(draws, border, a, b, c, d);
                }
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum LineCount {
    Skip,
    Text,
    Table,
}
struct RepeatedHeader {
    draws: Vec<Draw>,
    facing_draws: Option<Vec<Draw>>,
    height: f32,
}
impl RepeatedHeader {
    fn draws_for_page(&self, page: usize) -> &[Draw] {
        if page.is_multiple_of(2) {
            &self.draws
        } else {
            self.facing_draws.as_deref().unwrap_or(&self.draws)
        }
    }
}
impl Block {
    fn fixed_line(draws: Vec<Draw>, height: f32) -> Self {
        let end = draws.len();
        Self {
            trailing_note: None,
            note_source: None,
            notes: Vec::new(),
            spacing_discount: 0.,
            starts_paragraph: false,
            heading: None,
            floating: Vec::new(),
            line_count: LineCount::Skip,
            reflow: None,
            repeat_header: None,
            keep_height: 0.,
            draws,
            facing_draws: None,
            shading: None,
            borders: None,
            lines: vec![ShapedLine {
                width: 0.,
                rtl: false,
                source_start: 0,
                anchors: Vec::new(),
                range: 0..end,
                top: 0.,
                height,
                ink_height: height,
                reading_height: 0.,
            }],
            before: 0.,
            after: 0.,
            break_before: BreakBefore::None,
            rules: ParagraphPagination::default(),
            exact: false,
            natural_first_line: false,
        }
    }

    fn height(&self) -> f32 {
        let (gaps, bottom) = self.wrap_gaps(&self.lines, |_, line| line.height);
        (self.lines.iter().map(|line| line.height).sum::<f32>() + gaps.iter().sum::<f32>())
            .max(bottom)
    }

    fn wrap_gaps(
        &self,
        lines: &[ShapedLine],
        line_height: impl Fn(usize, &ShapedLine) -> f32,
    ) -> (Vec<f32>, f32) {
        let mut rows: Vec<_> = self
            .floating
            .iter()
            .filter_map(|(_, image)| {
                let [above, below] = image.wrap_distances?;
                let AnchorPosition::Offset(offset) = image.vertical.position else {
                    return None;
                };
                let height = image.image.bounds()[1];
                let top = offset + (image.image.height - height) / 2.;
                Some([top - above, top + height + below])
            })
            .collect();
        if rows.is_empty() {
            return (Vec::new(), 0.);
        }
        let bottom = rows.iter().map(|row| row[1]).fold(0., f32::max);
        rows.sort_by(|left, right| left[0].total_cmp(&right[0]));
        let mut top = 0.;
        let gaps = lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let height = line_height(index, line);
                let before = top;
                for &[start, end] in &rows {
                    if start + EPSILON >= top + height {
                        break;
                    }
                    top = top.max(end);
                }
                let gap = top - before;
                top += height;
                gap
            })
            .collect();
        (gaps, bottom)
    }

    fn gap(&self, previous_after: f32, continuing: bool) -> f32 {
        let gap = previous_after.max(self.before);
        if continuing {
            (gap - self.spacing_discount).max(0.)
        } else {
            gap
        }
    }
}

fn contextual_spacing_discount(
    previous: &ParagraphFormat,
    current: &ParagraphFormat,
    after: f32,
    before: f32,
) -> f32 {
    if previous.paragraph_style_id != current.paragraph_style_id {
        return 0.;
    }
    (if previous.contextual_spacing {
        after
    } else {
        0.
    }) + if current.contextual_spacing {
        before
    } else {
        0.
    }
}
#[derive(Clone)]
struct OpenPage {
    page: Page,
    vertical: bool,
    inside_left: Option<bool>,
    physical_body: [f32; 2],
    y: f32,
    top: f32,
    bottom: f32,
    decoration_count: usize,
    body_start: usize,
    alignment: PageAlignment,
    paragraph_breaks: Vec<JustifyBreak>,
    justify_columns: Vec<JustifyColumn>,
    has_body: bool,
    foreground: Vec<Draw>,
    footnotes: Vec<notes::NoteLine>,
    footnotes_left: f32,
    footnotes_height: f32,
    footnote_breaks: Vec<usize>,
    footnote_columns: usize,
    footnote_stride: f32,
    footnote_width: f32,
    floating: [Vec<(u32, FloatingDraw)>; 2],
    pending_after: f32,
    columns: Option<ColumnTail>,
    manual_column_break: bool,
    next_line_number: u64,
}

#[derive(Clone)]
enum FloatingDraw {
    Page(Draw),
    Body(usize),
}

impl OpenPage {
    fn finish(mut self, engine: &mut TextEngine) -> Result<Page> {
        self.finish_columns(false);
        let slack = (self.bottom - self.y).max(0.);
        let shift = match self.alignment {
            PageAlignment::Top | PageAlignment::Justify => 0.,
            PageAlignment::Center => slack / 2.,
            PageAlignment::Bottom => slack,
        };
        if shift > EPSILON {
            for draw in &mut self.page.draws[self.body_start..] {
                *draw = transform_draw(draw.clone(), 1., 0., shift);
            }
        }
        self.end_justify_column();
        let mut body_bottom = self.y + shift;
        for column in self.justify_columns {
            let slack = column.limit.unwrap_or(self.bottom) - column.used_bottom;
            if slack <= EPSILON {
                continue;
            }
            body_bottom = body_bottom.max(column.used_bottom + slack);
            let gap = slack / column.breaks.len() as f32;
            for (index, split) in column.breaks.iter().enumerate() {
                let end = column
                    .breaks
                    .get(index + 1)
                    .map_or(column.end, |next| next.draw);
                for draw in &mut self.page.draws[split.draw..end] {
                    *draw = transform_draw(draw.clone(), 1., 0., gap * (index + 1) as f32);
                }
                for &path in &split.side_paths {
                    if let Draw::Path {
                        commands,
                        stroke: Some(stroke),
                        ..
                    } = &mut self.page.draws[path]
                        && stroke.style.dash_offset.is_some()
                        && let Some(PathCommand::Move([_, y])) = commands.first()
                    {
                        stroke.style.dash_offset = Some(y.rem_euclid(stroke.dash.iter().sum()));
                    }
                }
                if let Some((borders, [x, y, width], inside_left)) = &split.bridge {
                    borders.draw(
                        &mut self.page.draws,
                        [*x, *y + gap * index as f32, *width, gap],
                        false,
                        false,
                        0.,
                        *inside_left,
                    );
                }
            }
        }
        let [mut behind, mut front] = self.floating;
        behind.sort_by_key(|(layer, _)| *layer);
        front.sort_by_key(|(layer, _)| *layer);
        let mut paragraph_images = std::collections::BTreeSet::new();
        let mut resolve = |images: Vec<(u32, FloatingDraw)>| {
            images
                .into_iter()
                .map(|(_, image)| match image {
                    FloatingDraw::Page(draw) => draw,
                    FloatingDraw::Body(index) => {
                        paragraph_images.insert(index);
                        self.page.draws[index].clone()
                    }
                })
                .collect::<Vec<_>>()
        };
        let behind = resolve(behind);
        let front = resolve(front);
        if !paragraph_images.is_empty() {
            let mut index = 0;
            self.page.draws.retain(|_| {
                let keep = !paragraph_images.contains(&index);
                index += 1;
                keep
            });
        }
        self.page
            .draws
            .splice(self.body_start..self.body_start, behind);
        self.page.draws.extend(front);
        if self.vertical {
            let width = self.page.width;
            let point = |[x, y]: [f32; 2]| [width - y, x];
            for draw in &mut self.page.draws[self.body_start..] {
                *draw = engine.rotate_word_vertical_draw(draw.clone(), &point, 90., true)?;
            }
        }
        self.page.draws.append(&mut self.foreground);
        if !self.footnotes.is_empty() {
            let note_draw_start = self.page.draws.len();
            let note_top = if self.footnotes.iter().all(|line| line.beneath_text) {
                body_bottom.min(self.bottom)
            } else {
                self.bottom
            };
            let x = self.footnotes_left;
            let separator = &self.footnotes[0].separator;
            self.page.draws.extend(
                separator
                    .draws_for_page(self.inside_left)
                    .cloned()
                    .map(|draw| transform_draw(draw, 1., x, note_top)),
            );
            let column_top = note_top + separator.height;
            let mut y = column_top;
            let mut column_x = x;
            let mut breaks = self.footnote_breaks.into_iter().peekable();
            let notice = self
                .footnotes
                .last()
                .and_then(|line| line.notice_after.clone());
            for (index, line) in self.footnotes.into_iter().enumerate() {
                let new_column = breaks.peek() == Some(&index);
                if new_column {
                    breaks.next();
                    column_x += self.footnote_stride;
                    y = column_top;
                }
                if (index == 0 || new_column)
                    && let Some(header) = &line.repeat_header
                {
                    let page = usize::from(self.inside_left == Some(false));
                    self.page.draws.extend(header.draws_for_page(page).iter().cloned().map(|draw| {
                        transform_draw(draw, 1., column_x, y)
                    }));
                    y += header.height;
                }
                self.page.draws.extend(
                    line.draws
                        .into_iter()
                        .map(|draw| transform_draw(draw, 1., column_x, y)),
                );
                if let Some(borders) = line.borders {
                    borders.fragment.draw(
                        &mut self.page.draws,
                        [column_x, y + borders.before, self.footnote_width, borders.height],
                        borders.first,
                        borders.last,
                        borders.before,
                        self.inside_left,
                    );
                }
                y += line.height;
            }
            if let Some(notice) = notice {
                self.page.draws.extend(
                    notice
                        .draws_for_page(self.inside_left)
                        .cloned()
                        .map(|draw| transform_draw(draw, 1., column_x, y)),
                );
            }
            if self.vertical {
                let width = self.page.width;
                let point = |[x, y]: [f32; 2]| [width - y, x];
                for draw in &mut self.page.draws[note_draw_start..] {
                    *draw = engine.rotate_word_vertical_draw(draw.clone(), &point, 90., true)?;
                }
            }
        }
        Ok(self.page)
    }
    fn end_justify_column(&mut self) {
        if !self.paragraph_breaks.is_empty() {
            self.justify_columns.push(JustifyColumn {
                breaks: std::mem::take(&mut self.paragraph_breaks),
                end: self.page.draws.len(),
                used_bottom: self.y,
                limit: None,
            });
        }
        self.has_body = false;
    }
    fn finish_columns(&mut self, shared: bool) {
        let Some(tail) = self.columns.take() else {
            return;
        };
        self.end_justify_column();
        self.y = self.y.max(tail.flow_end);
        let mut rule_bottom = self.y.min(self.bottom);
        for column in self
            .justify_columns
            .iter_mut()
            .rev()
            .take_while(|column| column.limit.is_none())
        {
            if shared {
                column.limit = Some(rule_bottom);
            } else {
                rule_bottom = self.bottom;
            }
        }
        if tail.separator && self.y > tail.top {
            for pair in tail.geometry[..=tail.column].windows(2) {
                let (left, right) = if pair[0].offset <= pair[1].offset {
                    (&pair[0], &pair[1])
                } else {
                    (&pair[1], &pair[0])
                };
                let x = tail.left + (left.offset + left.width + right.offset) / 2.;
                self.page.draws.push(Draw::Line {
                    x,
                    y: tail.top,
                    x2: x,
                    y2: rule_bottom,
                    width: 0.5,
                    color: [0; 3],
                });
            }
        }
    }
}
#[derive(Clone)]
struct JustifyColumn {
    breaks: Vec<JustifyBreak>,
    end: usize,
    used_bottom: f32,
    limit: Option<f32>,
}
#[derive(Clone)]
struct JustifyBreak {
    draw: usize,
    bridge: Option<(ParagraphBorderFragment, [f32; 3], Option<bool>)>,
    side_paths: Vec<usize>,
}
#[derive(Clone)]
struct ColumnTail {
    geometry: Vec<Column>,
    left: f32,
    separator: bool,
    column: usize,
    top: f32,
    flow_end: f32,
}
struct Output<'a> {
    current: OpenPage,
    pages: Vec<Page>,
    furniture: &'a headers::Furniture<'a>,
    columns: &'a [Column],
    right_to_left: bool,
    separator: bool,
    column: usize,
    column_top: f32,
    flow_end: f32,
    limit: Option<(usize, f32)>,
    pending_footnotes: std::collections::VecDeque<notes::NoteLine>,
    restarted_notes: Vec<(usize, notes::PageRestart)>,
    footnote_geometry: (usize, f32, f32),
}
#[derive(Clone, PartialEq)]
struct Column {
    offset: f32,
    width: f32,
}
struct SectionWidths {
    initial: f32,
    narrowest: f32,
    variable: bool,
}
impl SectionWidths {
    fn from_columns(columns: &[Column]) -> Self {
        let initial = columns[0].width;
        Self {
            initial,
            narrowest: columns
                .iter()
                .map(|column| column.width)
                .fold(initial, f32::min),
            variable: columns.iter().any(|column| column.width != initial),
        }
    }
}
impl Output<'_> {
    fn notes_fit(
        &self,
        body_end: f32,
        single_height: f32,
        column_lines: Option<&[&notes::NoteLine]>,
    ) -> bool {
        if let Some(lines) = column_lines {
            let separator = lines.first().map_or(0., |line| line.separator.height);
            let available =
                self.current.bottom + self.current.footnotes_height - body_end - separator;
            notes::column_height(lines, self.current.footnote_columns, available, |_| {}).is_some()
        } else {
            single_height == 0. || body_end + single_height <= self.current.bottom + EPSILON
        }
    }
    fn place_footnotes(&mut self, body_end: f32) {
        let Some(first) = self.pending_footnotes.front() else {
            return;
        };
        if self.current.footnote_columns > 1 {
            let left = self.page_left();
            let current = &mut self.current;
            let separator = current.footnotes.first().unwrap_or(first).separator.height;
            let available = current.bottom + current.footnotes_height - body_end - separator;
            let previous_count = current.footnotes.len();
            let lines: Vec<_> = current
                .footnotes
                .iter()
                .chain(&self.pending_footnotes)
                .collect();
            if let Some((count, height, breaks)) =
                notes::fit_columns(&lines, current.footnote_columns, available)
                && count > previous_count
            {
                current.bottom += current.footnotes_height - height - separator;
                current.footnotes_height = height + separator;
                if previous_count == 0 {
                    current.footnotes_left = left;
                }
                current.footnote_breaks = breaks;
                current
                    .footnotes
                    .extend(self.pending_footnotes.drain(..count - previous_count));
            }
            return;
        }
        let mut bottom = self.current.bottom;
        if self.current.footnotes.is_empty() {
            self.current.footnotes_left = self.page_left();
            bottom -= first.separator.height + first.repeated_header_height();
        } else if let Some(notice) = self
            .current
            .footnotes
            .last()
            .and_then(|line| line.notice_after.as_ref())
        {
            bottom += notice.height;
        }
        let mut fit = None;
        let mut preferred_fit = None;
        for (index, line) in self.pending_footnotes.iter().enumerate() {
            bottom -= line.height;
            if bottom + EPSILON < body_end {
                break;
            }
            let with_notice = bottom
                - line
                    .notice_after
                    .as_ref()
                    .map_or(0., |notice| notice.height);
            if with_notice + EPSILON >= body_end {
                fit = Some((index + 1, with_notice));
                if line.preferred_break_after {
                    preferred_fit = fit;
                }
            }
        }
        if let Some((count, bottom)) = preferred_fit.or(fit) {
            self.current.footnotes_height += self.current.bottom - bottom;
            self.current.bottom = bottom;
            self.current
                .footnotes
                .extend(self.pending_footnotes.drain(..count));
        }
    }
    fn number_line(&mut self, engine: &mut TextEngine, baseline: f32, visible: bool) {
        let Some(settings) = self.furniture.definitions.line_numbers else {
            return;
        };
        let number = self.current.next_line_number;
        self.current.next_line_number += 1;
        if !visible || !number.is_multiple_of(settings.interval) {
            return;
        }
        let style = Style {
            size: 8.,
            ..Style::default()
        };
        let width = 100.;
        let (draws, _, _) = engine.shape_metrics_aligned(
            &number.to_string(),
            &style,
            0.,
            0.,
            width,
            100.,
            Some(if self.right_to_left {
                cosmic_text::Align::Left
            } else {
                cosmic_text::Align::Right
            }),
        );
        let Some(origin) = draws.iter().find_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.y),
            _ => None,
        }) else {
            return;
        };
        let left = self.page_left() + self.column_offset();
        let x = if self.right_to_left {
            left + self.column_width() + settings.distance
        } else {
            left - settings.distance - width
        };
        self.current.page.draws.extend(
            draws
                .into_iter()
                .map(|draw| transform_draw(draw, 1., x, baseline - origin)),
        );
    }
    fn bottom(&self) -> f32 {
        self.limit
            .filter(|(page, _)| *page == self.pages.len())
            .map_or(self.current.bottom, |(_, bottom)| {
                self.current.bottom.min(bottom)
            })
    }
    fn used(&self) -> bool {
        let current = &self.current;
        current.y > self.column_top + EPSILON || current.page.draws.len() > current.decoration_count
    }
    fn column_offset(&self) -> f32 {
        self.columns[self.column].offset
    }
    fn page_left(&self) -> f32 {
        self.furniture.margins_at(self.pages.len()).left
    }
    fn body_offset(&self) -> f32 {
        self.column_offset() + self.page_left() - self.furniture.inline_start()
    }
    fn column_width(&self) -> f32 {
        self.columns[self.column].width
    }
    fn save_columns(&mut self) {
        self.current.columns = (self.columns.len() > 1).then(|| ColumnTail {
            geometry: self.columns.to_vec(),
            left: self.page_left(),
            separator: self.separator,
            column: self.column,
            top: self.column_top,
            flow_end: self.flow_end,
        });
    }
    fn advance(
        &mut self,
        header: Option<&RepeatedHeader>,
        engine: &mut TextEngine,
        force_page: bool,
    ) -> Result<()> {
        if !force_page && self.column + 1 < self.columns.len() {
            self.current.end_justify_column();
            self.flow_end = self.flow_end.max(self.current.y);
            self.column += 1;
            self.current.y = self.column_top;
            self.current.pending_after = 0.;
        } else {
            self.save_columns();
            self.advance_page(engine)?;
            self.column = 0;
            self.column_top = self.current.top;
            self.flow_end = self.column_top;
        }
        let offset = self.body_offset();
        let current = &mut self.current;
        current.decoration_count = current.page.draws.len();
        if let Some(header) = header {
            current.page.draws.extend(
                header
                    .draws_for_page(self.furniture.page_offset + self.pages.len())
                    .iter()
                    .cloned()
                    .map(|d| transform_draw(d, 1., offset, current.y)),
            );
            current.y += header.height;
        }
        Ok(())
    }
    fn advance_page(&mut self, engine: &mut TextEngine) -> Result<()> {
        if self.furniture.page_offset + self.pages.len() + 1 >= MAX_LAYOUT_PAGES {
            return Err(PAGE_LIMIT_ERROR.into());
        }
        let decoration = self.furniture.page(self.pages.len() + 1, engine)?;
        let next = OpenPage {
            vertical: self.furniture.vertical,
            inside_left: self.furniture.definitions.mirror_margins.then_some(
                (self.furniture.page_offset + self.pages.len() + 1).is_multiple_of(2),
            ),
            physical_body: decoration.physical_body,
            body_start: decoration.draws.len(),
            alignment: self.furniture.definitions.page_alignment,
            paragraph_breaks: vec![],
            justify_columns: vec![],
            has_body: false,
            page: Page {
                width: self.furniture.width,
                height: self.furniture.height,
                draws: decoration.draws,
                label: self.current.page.label.clone(),
            },
            y: decoration.top,
            top: decoration.top,
            bottom: decoration.bottom,
            decoration_count: 0,
            foreground: decoration.foreground,
            footnotes: Vec::new(),
            footnotes_left: 0.,
            footnotes_height: 0.,
            footnote_breaks: Vec::new(),
            footnote_columns: self.footnote_geometry.0,
            footnote_width: self.footnote_geometry.1,
            footnote_stride: self.footnote_geometry.2,
            floating: Default::default(),
            pending_after: 0.,
            columns: None,
            manual_column_break: false,
            next_line_number: self
                .furniture
                .definitions
                .line_numbers
                .filter(|settings| settings.restart == LineRestart::Page)
                .map_or(self.current.next_line_number, |settings| settings.first),
        };
        self.pages
            .push(std::mem::replace(&mut self.current, next).finish(engine)?);
        if !self.pending_footnotes.is_empty() {
            self.place_footnotes(self.current.top + 14.);
            if self.current.footnotes.is_empty() {
                // A continuation can occupy the full text area if leaving
                // room for body text would prevent any note from fitting.
                self.place_footnotes(self.current.top);
                if self.current.footnotes.is_empty() {
                    return Err("脚注を配置できる高さがありません".into());
                }
            }
        }
        Ok(())
    }
}
struct Reflow {
    paragraph: Paragraph,
    spans: Vec<crate::formats::word_runs::Span>,
    first: bool,
    tab_interval: f32,
    grid_pitch: Option<f32>,
    character_grid: Option<CharacterGrid>,
    expand_soft_break: bool,
    implicit_decimal: bool,
    vertical: bool,
}
impl Reflow {
    fn shape(
        &self,
        engine: &mut TextEngine,
        left: f32,
        width: f32,
        offset: usize,
    ) -> Result<(Vec<Draw>, Vec<ShapedLine>)> {
        let text = &self.paragraph.text;
        engine.in_word_text_direction(self.vertical, |engine| {
            shape_segment(
                engine,
                &text[offset..],
                &super::word_text::reflow_spans(&self.spans, text, offset),
                &self.paragraph,
                left,
                width,
                self.first && offset == 0,
                (
                    self.tab_interval,
                    self.grid_pitch,
                    self.character_grid,
                    self.expand_soft_break,
                    self.implicit_decimal && offset == 0,
                ),
            )
        })
    }
}

fn grid_line_height(height: f32, pitch: Option<f32>) -> f32 {
    pitch.map_or(height, |pitch| {
        // A line with larger text occupies multiple grid rows.
        height.max(((height - EPSILON) / pitch).ceil().max(1.) * pitch)
    })
}

fn grid_single_spacing(format: &ParagraphFormat) -> bool {
    matches!(format.line, None | Some(ParagraphLineSpacing::Multiple(1.)))
}

fn snap_lines(draws: &mut [Draw], lines: &mut [ShapedLine], pitch: Option<f32>, single: bool) {
    if pitch.is_none() {
        return;
    }
    for line in lines {
        let required = if single { line.ink_height } else { line.height };
        let height = grid_line_height(required, pitch);
        let inset = (height - line.height) / 2.;
        for draw in &mut draws[line.range.clone()] {
            let source = std::mem::replace(draw, Draw::EndClip);
            *draw = transform_draw(source, 1., 0., inset);
        }
        line.height = height;
    }
}

#[test]
fn explicit_word_breaks_allow_exactly_the_layout_page_limit() {
    let mut doc = Document::new(Kind::Document);
    let paragraph = Paragraph {
        text: "頁".into(),
        style: Style::default(),
        format: ParagraphFormat::default(),
        page_break_before: true,
    };
    let mut paragraphs = vec![paragraph.clone(); MAX_LAYOUT_PAGES];
    paragraphs[0].page_break_before = false;
    doc.content = Content::Text(paragraphs.clone());
    let mut engine = TextEngine::default();
    assert_eq!(
        super::pages(&doc, &mut engine).unwrap().len(),
        MAX_LAYOUT_PAGES
    );
    paragraphs.push(paragraph);
    doc.content = Content::Text(paragraphs);
    assert_eq!(
        super::pages(&doc, &mut engine).unwrap_err(),
        PAGE_LIMIT_ERROR
    );
}

#[test]
fn first_line_indent_preserves_ruby_across_reflow() {
    use crate::formats::word_runs::{Ruby, RubyAlignment, Span};

    let mut paragraph = Paragraph {
        text: "東京".into(),
        style: Style::default(),
        format: ParagraphFormat::default(),
        page_break_before: false,
    };
    paragraph.format.indent.first_line = 87.;
    let spans = [Span {
        range: 0..paragraph.text.len(),
        style: paragraph.style.clone(),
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
            base_bytes: paragraph.text.len(),
            reading: "とうきょう".into(),
            size: Some(5.),
            style: None,
            gap: 0.,
            alignment: RubyAlignment::Center,
        }),
    }];
    let (draws, lines) = shape_segment(
        &mut TextEngine::default(),
        &paragraph.text,
        &spans,
        &paragraph,
        0.,
        100.,
        true,
        (36., None, None, false, false),
    )
    .unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].source_start, "東".len());
    let reading = |index: usize| {
        draws[lines[index].range.clone()]
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.size <= 5. => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(reading(0), "とう");
    assert_eq!(reading(1), "きょう");
}

#[test]
fn table_cell_uses_an_implicit_decimal_tab_without_changing_source_text() {
    let mut paragraph = Paragraph {
        text: "１２．３円".into(),
        style: Style {
            wrap: true,
            ..Default::default()
        },
        page_break_before: false,
        format: ParagraphFormat {
            tabs: vec![TabStop {
                position: 80.,
                alignment: TabAlignment::Decimal,
                leader: None,
            }],
            ..Default::default()
        },
    };
    let mut engine = TextEngine::default();
    let mut measure = |paragraph: &Paragraph, in_cell| {
        let (draws, lines) = shape_segment(
            &mut engine,
            &paragraph.text,
            &[],
            paragraph,
            0.,
            180.,
            true,
            (36., None, None, false, in_cell),
        )
        .unwrap();
        let glyphs = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph),
                _ => None,
            })
            .collect::<Vec<_>>();
        let x = glyphs.iter().find(|glyph| glyph.unicode == "．").unwrap().x;
        let text: String = glyphs.iter().map(|glyph| glyph.unicode.as_str()).collect();
        assert_eq!(lines[0].source_start, 0);
        (x, text)
    };
    let (x, text) = measure(&paragraph, true);
    assert!((x - 80.).abs() < 0.1);
    assert_eq!(text, paragraph.text);
    assert!(measure(&paragraph, false).0 < x - 20.);
    paragraph.text.insert(0, '\t');
    assert_eq!(measure(&paragraph, true), measure(&paragraph, false));
}

#[test]
fn word_decimal_tabs_align_integer_units_after_first_number() {
    let mut engine = TextEngine::default();
    for (text, aligned) in [
        ("A\t12kg 99", "k"),
        ("A\t１，２３４円 99", "円"),
        ("A\t１２．５kg", "．"),
    ] {
        let paragraph = Paragraph {
            text: text.into(),
            style: Style {
                wrap: true,
                ..Default::default()
            },
            page_break_before: false,
            format: ParagraphFormat {
                tabs: vec![TabStop {
                    position: 80.,
                    alignment: TabAlignment::Decimal,
                    leader: None,
                }],
                ..Default::default()
            },
        };
        let (draws, _) = shape_segment(
            &mut engine,
            text,
            &[],
            &paragraph,
            0.,
            200.,
            true,
            (36., None, None, false, false),
        )
        .unwrap();
        let x = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == aligned => Some(glyph.x),
                _ => None,
            })
            .unwrap();
        assert!((x - 80.).abs() < 0.1, "{text}: {x}");
    }
}

#[test]
fn body_justification_fills_automatically_wrapped_japanese_lines() {
    let mut paragraph = Paragraph {
        text: "日本語組版確認".into(),
        style: Style {
            size: 12.,
            wrap: true,
            ..Default::default()
        },
        page_break_before: false,
        format: ParagraphFormat::default(),
    };
    let mut engine = TextEngine::default();
    let mut line_edges = |paragraph: &Paragraph| {
        let (draws, lines) = shape_segment(
            &mut engine,
            &paragraph.text,
            &[],
            paragraph,
            0.,
            29.,
            true,
            (36., None, None, false, false),
        )
        .unwrap();
        assert!(lines.len() > 1);
        lines
            .iter()
            .map(|line| {
                draws[line.range.clone()]
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.x + glyph.advance),
                        _ => None,
                    })
                    .reduce(f32::max)
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let plain = line_edges(&paragraph);
    paragraph.format.alignment = ParagraphAlignment::Justify;
    let justified = line_edges(&paragraph);
    assert_eq!(plain.len(), justified.len());
    assert!(justified[0] > plain[0] + 1.);
    assert!((justified[0] - 29.).abs() < 0.2);
    assert_eq!(plain.last(), justified.last());
}

#[test]
fn body_justification_keeps_floating_anchor_with_its_character() {
    use crate::formats::word_runs::Span;
    let paragraph = Paragraph {
        text: "甲乙\u{fffc}丙丁\n天".into(),
        style: Style {
            wrap: true,
            ..Default::default()
        },
        page_break_before: false,
        format: ParagraphFormat {
            alignment: ParagraphAlignment::Justify,
            ..Default::default()
        },
    };
    let start = "甲乙".len();
    let end = "甲乙\u{fffc}".len();
    let span = |range, anchor| Span {
        range,
        style: paragraph.style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: false,
        horizontal_in_vertical: None,
        image: None,
        anchor,
        ruby: None,
    };
    let spans = [
        span(0..start, false),
        span(start..end, true),
        span(end..paragraph.text.len(), false),
    ];
    let mut engine = TextEngine::default();
    let mut positions = |expand| {
        let (draws, lines) = shape_segment(
            &mut engine,
            &paragraph.text,
            &spans,
            &paragraph,
            0.,
            180.,
            true,
            (36., None, None, expand, false),
        )
        .unwrap();
        let [(offset, x)] = lines[0].anchors.as_slice() else {
            panic!("anchor missing")
        };
        assert_eq!(*offset, start);
        let character = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "丙" => Some(glyph.x),
                _ => None,
            })
            .unwrap();
        [*x, character]
    };
    let plain = positions(false);
    let justified = positions(true);
    assert!(justified[0] > plain[0] + 30.);
    assert!(((justified[0] - plain[0]) - (justified[1] - plain[1])).abs() < 0.01);
}

#[test]
fn body_justification_keeps_ruby_together_and_moves_inline_images() {
    use crate::formats::word_runs::{Ruby, RubyAlignment, Span};
    let paragraph = Paragraph {
        text: "甲東京\u{fffc}乙\n丙".into(),
        style: Style {
            wrap: true,
            ..Default::default()
        },
        page_break_before: false,
        format: ParagraphFormat {
            alignment: ParagraphAlignment::Justify,
            ..Default::default()
        },
    };
    let base_start = "甲".len();
    let image_start = "甲東京".len();
    let image_end = "甲東京\u{fffc}".len();
    let span = |range| Span {
        range,
        style: paragraph.style.clone(),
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
    let mut ruby = span(base_start..image_start);
    ruby.ruby = Some(Ruby {
        reflow_breaks: None,
        reading_styles: vec![],
        base_bytes: image_start - base_start,
        reading: "とうきょう".into(),
        size: Some(5.),
        style: None,
        gap: 0.,
        alignment: RubyAlignment::Center,
    });
    let mut image = span(image_start..image_end);
    image.image = Some(crate::header_footer::InlineImage {
        width: 12.,
        height: 10.,
        rotation: 0.,
        effect_padding: [0.; 4],
        image: std::sync::Arc::new(crate::pictures::RasterImage {
            width: 1,
            height: 1,
            pixels: vec![0, 0, 0, 255],
        }),
    });
    let spans = [
        span(0..base_start),
        ruby,
        image,
        span(image_end..paragraph.text.len()),
    ];
    let mut engine = TextEngine::default();
    let mut measure = |expand| {
        let (draws, _) = shape_segment(
            &mut engine,
            &paragraph.text,
            &spans,
            &paragraph,
            0.,
            180.,
            true,
            (36., None, None, expand, false),
        )
        .unwrap();
        let [left, right] = ["東", "京"].map(|character| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        });
        let [image_x, width] = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image { x, w, .. } => Some([*x, *w]),
                _ => None,
            })
            .unwrap();
        [left, right - left, image_x, width]
    };
    let plain = measure(false);
    let justified = measure(true);
    assert!((plain[1] - justified[1]).abs() < 0.01);
    assert_eq!(plain[3], justified[3]);
    assert!(justified[0] > plain[0] && justified[2] > plain[2]);
}

#[test]
fn body_justification_respects_manual_break_and_tab_settings() {
    let mut engine = TextEngine::default();
    for (text, first, last) in [("A\tB C\nD", "B", "C"), ("A\t日本語\nD", "日", "語")] {
        let paragraph = Paragraph {
            text: text.into(),
            style: Style {
                wrap: true,
                ..Default::default()
            },
            page_break_before: false,
            format: ParagraphFormat {
                alignment: ParagraphAlignment::Justify,
                tabs: vec![TabStop {
                    position: 55.,
                    alignment: TabAlignment::Start,
                    leader: None,
                }],
                ..Default::default()
            },
        };
        let mut position = |expand| {
            let (draws, _) = shape_segment(
                &mut engine,
                text,
                &[],
                &paragraph,
                0.,
                180.,
                true,
                (36., None, None, expand, false),
            )
            .unwrap();
            ["A", first, last, "D"].map(|character| {
                draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph.x),
                        _ => None,
                    })
                    .unwrap()
            })
        };
        let plain = position(false);
        let justified = position(true);
        assert_eq!(
            [plain[0], plain[1], plain[3]],
            [justified[0], justified[1], justified[3]]
        );
        assert!(justified[2] > plain[2] + 30.);
    }
}

#[allow(clippy::too_many_arguments)]
fn shape_segment(
    engine: &mut TextEngine,
    segment: &str,
    segment_spans: &[crate::formats::word_runs::Span],
    paragraph: &Paragraph,
    left_margin: f32,
    available_width: f32,
    first: bool,
    (tab_interval, grid_pitch, character_grid, expand_soft_break, implicit_decimal): (
        f32,
        Option<f32>,
        Option<CharacterGrid>,
        bool,
        bool,
    ),
) -> Result<(Vec<Draw>, Vec<ShapedLine>)> {
    let (mut draws, mut lines) = shape_body_segment(
        engine, segment, segment_spans, paragraph, left_margin, available_width, first,
        (tab_interval, grid_pitch, character_grid, expand_soft_break, implicit_decimal),
    )?;
    if first {
        lists::draw_marker(engine, paragraph, left_margin, &mut draws, &mut lines);
    }
    Ok((draws, lines))
}

fn shape_body_segment(
    engine: &mut TextEngine,
    segment: &str,
    segment_spans: &[crate::formats::word_runs::Span],
    paragraph: &Paragraph,
    left_margin: f32,
    available_width: f32,
    first: bool,
    (tab_interval, grid_pitch, character_grid, expand_soft_break, implicit_decimal): (
        f32,
        Option<f32>,
        Option<CharacterGrid>,
        bool,
        bool,
    ),
) -> Result<(Vec<Draw>, Vec<ShapedLine>)> {
    let style = &paragraph.style;
    let format = &paragraph.format;
    let indent = format.indent.points(style.size);
    let left = left_margin + indent.left;
    let width = available_width - indent.left - indent.right;
    if width < 1. || !width.is_finite() {
        return Err("段落のインデントが本文の幅を超えています".into());
    }
    let first_indent = if first { indent.first_line } else { 0. };
    if width - first_indent < 1. {
        return Err("先頭行のインデントが本文の幅を超えています".into());
    }
    let align = Some(match format.alignment {
        ParagraphAlignment::Left | ParagraphAlignment::Distributed => cosmic_text::Align::Left,
        ParagraphAlignment::Center => cosmic_text::Align::Center,
        ParagraphAlignment::Right => cosmic_text::Align::Right,
        ParagraphAlignment::Justify => cosmic_text::Align::Justified,
    });
    let distributed = format.alignment == ParagraphAlignment::Distributed;
    let justify = format.alignment == ParagraphAlignment::Justify
        && (segment.chars().any(super::word_text::is_cjk)
            || (expand_soft_break && segment.contains(['\n', '\r'])));
    if distributed
        || justify
        || character_grid.is_some()
        || segment.contains('\t')
        || !format.tabs.is_empty()
    {
        let (mut draws, _, _, mut lines) = engine.shape_rich_lines(
            segment,
            style,
            segment_spans,
            left,
            0.,
            width,
            align,
            format,
            if distributed {
                super::word_text::LineDistribution::Distributed
            } else if justify {
                super::word_text::LineDistribution::WordJustify { expand_soft_break }
            } else {
                super::word_text::LineDistribution::Natural
            },
            Some(super::word_text::WordTabs {
                first_indent,
                interval: tab_interval,
                character_grid,
                word_decimal: true,
                implicit_decimal,
            }),
        );
        snap_lines(
            &mut draws,
            &mut lines,
            grid_pitch,
            grid_single_spacing(format),
        );
        return Ok((draws, lines));
    }
    let (mut draws, _, _, mut lines) = engine.shape_word_lines(
        segment,
        style,
        segment_spans,
        left + if format.word_right_to_left {
            0.
        } else {
            first_indent
        },
        0.,
        width - first_indent,
        align,
        format,
    );
    if first_indent != 0. && lines.len() > 1 {
        let boundary = lines[1].source_start;
        let first = &lines[0];
        let height = first.height;
        draws.truncate(first.range.end);
        lines.truncate(1);
        let rest_spans = super::word_text::reflow_spans(segment_spans, segment, boundary);
        let (rest, _, _, mut remaining) = engine.shape_word_lines(
            &segment[boundary..],
            style,
            &rest_spans,
            left,
            height,
            width,
            align,
            format,
        );
        let offset = draws.len();
        for line in &mut remaining {
            line.range.start += offset;
            line.range.end += offset;
            line.top += height;
            line.source_start += boundary;
            for (position, _) in &mut line.anchors {
                *position += boundary;
            }
        }
        draws.extend(rest);
        lines.extend(remaining);
    }
    snap_lines(
        &mut draws,
        &mut lines,
        grid_pitch,
        grid_single_spacing(format),
    );
    Ok((draws, lines))
}
fn paragraph_with_pictures(
    paragraph: &Paragraph,
    spans: &[crate::formats::word_runs::Span],
    pictures: &crate::formats::docx_headers::BodyInlinePictures,
) -> (Paragraph, Vec<crate::formats::word_runs::Span>) {
    use crate::formats::word_runs::Span;
    let mut expanded = paragraph.clone();
    expanded.text.clear();
    let mut expanded_spans = Vec::new();
    let plain = |range, image: Option<crate::header_footer::InlineImage>, anchor| Span {
        range,
        style: paragraph.style.clone(),
        double_strike: false,
        underline_color: None,
        baseline_shift: 0.,
        highlight: None,
        hidden: false,
        ignore_character_grid: image.is_some() || anchor,
        horizontal_in_vertical: None,
        image,
        anchor,
        ruby: None,
    };
    let append_text = |expanded: &mut Paragraph, expanded_spans: &mut Vec<Span>, from, to| {
        if from == to {
            return;
        }
        let offset = expanded.text.len();
        expanded.text.push_str(&paragraph.text[from..to]);
        if spans.is_empty() {
            expanded_spans.push(plain(offset..expanded.text.len(), None, false));
        } else {
            expanded_spans.extend(
                super::word_text::slice_with_ruby(spans, &paragraph.text, from..to)
                    .into_iter()
                    .map(|mut span| {
                        span.range.start += offset;
                        span.range.end += offset;
                        span
                    }),
            );
        }
    };
    let mut cursor = 0;
    for (position, image) in pictures {
        append_text(&mut expanded, &mut expanded_spans, cursor, *position);
        let start = expanded.text.len();
        expanded.text.push('\u{fffc}');
        expanded_spans.push(plain(
            start..expanded.text.len(),
            image.clone(),
            image.is_none(),
        ));
        cursor = *position;
    }
    append_text(
        &mut expanded,
        &mut expanded_spans,
        cursor,
        paragraph.text.len(),
    );
    (expanded, expanded_spans)
}

fn fit_table_text_lines(
    draws: Vec<Draw>,
    lines: &mut [ShapedLine],
    left: f32,
    width: f32,
    (first_indent, right_to_left): (f32, bool),
) -> Vec<Draw> {
    let mut output = Vec::with_capacity(draws.len());
    let mut source = draws.into_iter();
    let mut previous = 0;
    for (i, line) in lines.iter_mut().enumerate() {
        let indent = if i == 0 { first_indent } else { 0. };
        output.extend(source.by_ref().take(line.range.start - previous));
        let start = output.len();
        let original = source.by_ref().take(line.range.len()).collect::<Vec<_>>();
        previous = line.range.end;
        if let Some(scaled) = super::fit_table_text_line(
            &original,
            left + if right_to_left { 0. } else { indent },
            width - indent,
            line.width,
        ) {
            output.extend(scaled);
            line.width = width - indent;
        } else {
            output.extend(original);
        }
        line.range = start..output.len();
    }
    output.extend(source);
    output
}

fn paragraph_shading(
    paragraph: &Paragraph,
) -> Option<(crate::formats::docx_tables::Shading, ParagraphIndent)> {
    let format = &paragraph.format;
    (format.word_shading.is_some() || format.word_shading_pattern.is_some()).then(|| {
        (
            crate::formats::docx_tables::Shading {
                background: format.word_shading,
                pattern: format.word_shading_pattern,
            },
            format.indent.points(paragraph.style.size),
        )
    })
}

fn paragraph_borders_join(previous: &Paragraph, next: &Paragraph) -> bool {
    !next.page_break_before
        && !previous.text.ends_with(['\u{c}', '\u{e}'])
        && !next.text.starts_with(['\u{c}', '\u{e}'])
        && previous.format.word_borders == next.format.word_borders
        && previous.format.indent.points(previous.style.size)
            == next.format.indent.points(next.style.size)
}

fn paragraph_blocks(
    paragraphs: &[Paragraph],
    rich: &[Vec<crate::formats::word_runs::Span>],
    engine: &mut TextEngine,
    left_margin: f32,
    available_width: f32,
    variable_width: bool,
    (settings, in_table, pictures, fit_first): (
        &Headers,
        bool,
        &[crate::formats::docx_headers::BodyPictures],
        bool,
    ),
) -> Result<Vec<Block>> {
    let tab_interval = settings.tab_interval;
    let mut blocks: Vec<Block> = Vec::new();
    for (paragraph_index, paragraph) in paragraphs.iter().enumerate() {
        let spans = rich.get(paragraph_index).map(Vec::as_slice).unwrap_or(&[]);
        let pictures = pictures.get(paragraph_index);
        let fitted = (fit_first
            && paragraph_index == 0
            && pictures.is_none_or(|p| p.inline.is_empty() && p.floating.is_empty()))
        .then(|| {
            let mut paragraph = paragraph.clone();
            paragraph.style.wrap = false;
            paragraph.format.alignment = ParagraphAlignment::Distributed;
            paragraph
        });
        let paragraph = fitted.as_ref().unwrap_or(paragraph);
        let combined = pictures
            .map(|pictures| &pictures.inline)
            .filter(|pictures| !pictures.is_empty())
            .map(|pictures| paragraph_with_pictures(paragraph, spans, pictures));
        let (paragraph, spans) = combined
            .as_ref()
            .map_or((paragraph, spans), |(paragraph, spans)| {
                (paragraph, spans.as_slice())
            });
        let indent = paragraph.format.indent.points(paragraph.style.size);
        let joined_before = paragraph_index
            .checked_sub(1)
            .is_some_and(|index| paragraph_borders_join(&paragraphs[index], paragraph));
        let joined_after = paragraphs
            .get(paragraph_index + 1)
            .is_some_and(|next| paragraph_borders_join(paragraph, next));
        paragraph.format.validate()?;
        if !paragraph.style.size.is_finite() || !(0.1..=1000.).contains(&paragraph.style.size) {
            return Err("文書の文字サイズが不正です".into());
        }
        let grid_pitch = settings.grid_line_pitch.filter(|_| {
            !paragraph.format.ignore_document_grid
                && !matches!(paragraph.format.line, Some(ParagraphLineSpacing::Exact(_)))
                && (!in_table || settings.grid_in_table_cells)
        });
        let character_grid = settings
            .character_grid
            .filter(|_| !paragraph.format.ignore_document_grid);
        let lh = if let Some(pitch) = grid_pitch.filter(|_| grid_single_spacing(&paragraph.format))
        {
            pitch
        } else {
            grid_line_height(
                paragraph.format.line_height(paragraph.style.size),
                grid_pitch,
            )
        };
        let before = paragraph
            .format
            .before_points(paragraph.style.size, settings.fixed_auto_spacing);
        let after = paragraph.format.after_points(
            paragraph.style.size,
            if paragraph.text.is_empty() {
                0.
            } else {
                paragraph.style.size * 0.35
            },
            settings.fixed_auto_spacing,
        );
        let breaks = ['\u{c}', '\u{e}'];
        let split_trailing_mark =
            settings.split_page_break_and_mark && paragraph.text.ends_with('\u{c}');
        let first_content_offset =
            paragraph.text.len() - paragraph.text.trim_start_matches(breaks).len();
        let postpone_before = paragraph.text[..first_content_offset].contains('\u{c}')
            && pictures.is_none_or(|pictures| {
                !pictures
                    .floating
                    .iter()
                    .any(|(position, _)| *position < first_content_offset)
            });
        let spacing_offset = if postpone_before {
            (!settings.suppress_spacing_after_page_break
                && first_content_offset < paragraph.text.len())
            .then_some(first_content_offset)
        } else {
            Some(0)
        };
        let last_border_offset = if split_trailing_mark {
            paragraph.text.len()
        } else {
            paragraph.text.trim_end_matches(breaks).len()
        };
        let mut segments = paragraph.text.split(breaks).peekable();
        let mut index = 0;
        let mut source_offset = 0;
        while let Some(segment) = segments.next() {
            let first_content = source_offset == first_content_offset;
            let floating: Vec<_> = pictures
                .into_iter()
                .flat_map(|pictures| &pictures.floating)
                .filter(|&(position, image)| {
                    (source_offset..=source_offset + segment.len()).contains(position)
                        && if in_table {
                            image.layout_in_cell
                                && (image.wrap_distances.is_none() || *position == source_offset)
                        } else {
                            image.wrap_distances.is_none() || *position == source_offset
                        }
                })
                .map(|(position, image)| (position - source_offset, image.clone()))
                .collect();
            let segment_spans = super::word_text::slice_with_ruby(
                spans,
                &paragraph.text,
                source_offset..source_offset + segment.len(),
            );
            let last = segments.peek().is_none();
            let paragraph_mark = last && split_trailing_mark;
            let (mut draws, mut lines) = if segment.is_empty() {
                (
                    vec![],
                    if paragraph.text.is_empty() || paragraph_mark || !floating.is_empty() {
                        vec![ShapedLine {
                            width: 0.,
                            rtl: false,
                            source_start: 0,
                            anchors: Vec::new(),
                            range: 0..0,
                            top: 0.,
                            height: lh,
                            ink_height: 0.,
                            reading_height: 0.,
                        }]
                    } else {
                        vec![]
                    },
                )
            } else {
                shape_segment(
                    engine,
                    segment,
                    &segment_spans,
                    paragraph,
                    left_margin,
                    available_width,
                    first_content,
                    (
                        tab_interval,
                        grid_pitch,
                        character_grid,
                        !settings.keep_soft_break_ragged,
                        in_table && first_content,
                    ),
                )?
            };
            if segment.is_empty() && first_content {
                lists::draw_marker(engine, paragraph, left_margin, &mut draws, &mut lines);
            }
            if fitted.is_some() {
                draws = fit_table_text_lines(
                    draws,
                    &mut lines,
                    left_margin + indent.left,
                    available_width - indent.left - indent.right,
                    (
                        if first_content { indent.first_line } else { 0. },
                        paragraph.format.word_right_to_left,
                    ),
                );
            }
            let mut rules = paragraph.format.pagination;
            rules.keep_next &= last;
            let block_before = if spacing_offset == Some(source_offset) {
                before
            } else {
                0.
            };
            let spacing_discount = if index == 0
                && paragraph_index > 0
                && !(in_table && settings.allow_same_style_spacing_in_tables)
            {
                contextual_spacing_discount(
                    &paragraphs[paragraph_index - 1].format,
                    &paragraph.format,
                    blocks.last().map_or(0., |block| block.after),
                    block_before,
                )
            } else {
                0.
            };
            blocks.push(Block {
                trailing_note: None,
                note_source: Some((
                    paragraph_index,
                    source_offset..=source_offset + segment.len(),
                )),
                notes: Vec::new(),
                starts_paragraph: index == 0,
                heading: paragraph
                    .format
                    .outline_level
                    .filter(|_| index == 0)
                    .and_then(|level| {
                        let title = paragraphs[paragraph_index]
                            .text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        (!title.is_empty()).then_some((title, level))
                    }),
                floating,
                line_count: if paragraph.format.suppress_line_numbers {
                    LineCount::Skip
                } else {
                    LineCount::Text
                },
                reflow: (variable_width && !segment.is_empty()).then(|| {
                    Box::new(Reflow {
                        paragraph: Paragraph {
                            text: segment.into(),
                            style: paragraph.style.clone(),
                            format: paragraph.format.clone(),
                            page_break_before: false,
                        },
                        spans: segment_spans,
                        first: first_content,
                        tab_interval,
                        expand_soft_break: !settings.keep_soft_break_ragged,
                        implicit_decimal: in_table && first_content,
                        grid_pitch,
                        character_grid,
                        vertical: engine.word_vertical_layout,
                    })
                }),
                repeat_header: None,
                keep_height: 0.,
                spacing_discount,
                draws,
                facing_draws: None,
                shading: paragraph_shading(paragraph),
                borders: paragraph.format.word_borders.clone().map(|borders| {
                    let at_end = source_offset + segment.len() == last_border_offset;
                    ParagraphBorderFragment {
                        borders,
                        indent,
                        top: first_content && !joined_before,
                        bottom: at_end && !joined_after,
                        between: at_end && joined_after,
                        joined_before: first_content && joined_before,
                    }
                }),
                lines,
                before: block_before,
                after: if !last || (!paragraph_mark && paragraph.text.ends_with(breaks)) {
                    0.
                } else {
                    after
                },
                break_before: if index > 0 {
                    if paragraph.text.as_bytes()[source_offset - 1] == b'\x0e' {
                        BreakBefore::Column
                    } else {
                        BreakBefore::Explicit
                    }
                } else if paragraph.page_break_before {
                    BreakBefore::Paragraph
                } else {
                    BreakBefore::None
                },
                rules,
                exact: matches!(paragraph.format.line, Some(ParagraphLineSpacing::Exact(_))),
                natural_first_line: match paragraph.format.line {
                    Some(ParagraphLineSpacing::Exact(_)) => settings.suppress_top_line_spacing,
                    Some(ParagraphLineSpacing::AtLeast(_)) => {
                        settings.suppress_top_line_spacing || settings.suppress_top_minimum_spacing
                    }
                    _ => false,
                },
            });
            index += 1;
            source_offset += segment.len() + 1;
        }
    }
    Ok(blocks)
}
struct PageSection {
    end: usize,
    start: SectionStart,
    print: PrintSettings,
    paper_code: Option<u32>,
    paper_sources: [Option<i16>; 2],
    headers: Headers,
    columns: SectionColumns,
    vertical: bool,
    footnote_columns: Option<usize>,
}

fn footnote_columns(section: &crate::formats::Element) -> Option<usize> {
    let element = section.child_ns(
        "footnoteColumns",
        "http://schemas.microsoft.com/office/word/2012/wordml",
    )?;
    element
        .attr("w:val")
        .or_else(|| element.attr("w15:val"))?
        .parse()
        .ok()
        .filter(|count| (1..=45).contains(count))
}
impl PageSection {
    fn inline_extent(&self, w: f32, h: f32, margins: PageMargins) -> f32 {
        if self.vertical {
            h - margins.top - margins.bottom
        } else {
            w - margins.left - margins.right
        }
    }

    fn margins(&self, w: f32, h: f32) -> Result<PageMargins> {
        let mut margins = page_margins(&self.print, w, h)?;
        if self.headers.gutter_at_top {
            margins.top += self.headers.gutter;
        } else if self.headers.rtl_gutter {
            margins.right += self.headers.gutter;
        } else {
            margins.left += self.headers.gutter;
        }
        if w - margins.left - margins.right < 12. || h - margins.top - margins.bottom < 12. {
            return Err("綴じ代を含めると印刷領域を確保できません".into());
        }
        Ok(margins)
    }
}

fn page_sections(doc: &Document, paragraph_count: usize) -> Result<Vec<PageSection>> {
    let mut sections: Vec<PageSection> = Vec::new();
    if let (Some(root), Some(package)) = (
        crate::formats::word_document(doc)?,
        crate::formats::word_package(doc),
    ) {
        let properties = docx::page_sections(&root);
        if properties.len() > 1 && docx::page_sections_supported(&properties) {
            if properties.last().unwrap().0 != paragraph_count {
                return Err("Word セクションと本文の段落数が一致しません".into());
            }
            let prints = docx::section_prints(&properties, &doc.print);
            for ((end, section), print) in properties.iter().zip(prints) {
                let definitions = Headers::read_section(
                    &package,
                    Some(section),
                    sections.last().map(|previous| &previous.headers),
                )?;
                sections.push(PageSection {
                    end: *end,
                    start: docx::section_start(section).unwrap_or(SectionStart::Next),
                    print,
                    paper_code: docx::section_paper_code(section),
                    paper_sources: docx::section_paper_sources(section),
                    headers: definitions,
                    columns: docx::section_columns(Some(section))?,
                    vertical: docx::vertical_section(section),
                    footnote_columns: footnote_columns(section),
                });
            }
        } else {
            sections.push(PageSection {
                end: paragraph_count,
                start: SectionStart::Next,
                print: doc.print.clone(),
                paper_code: properties
                    .last()
                    .and_then(|(_, section)| docx::section_paper_code(section)),
                paper_sources: properties.last().map_or([None; 2], |(_, section)| {
                    docx::section_paper_sources(section)
                }),
                headers: Headers::read(&package, &root)?,
                columns: docx::section_columns(properties.last().map(|(_, section)| *section))?,
                vertical: properties
                    .last()
                    .is_some_and(|(_, section)| docx::vertical_section(section)),
                footnote_columns: properties
                    .last()
                    .and_then(|(_, section)| footnote_columns(section)),
            });
        }
    }
    if sections.is_empty() {
        sections.push(PageSection {
            end: paragraph_count,
            start: SectionStart::Next,
            print: doc.print.clone(),
            paper_code: doc.print.print_paper_code(),
            paper_sources: [None; 2],
            headers: Headers {
                tab_interval: DEFAULT_TAB_INTERVAL,
                ..Headers::default()
            },
            columns: SectionColumns::default(),
            vertical: false,
            footnote_columns: None,
        });
    }
    Ok(sections)
}

pub(crate) fn word_table_columns(
    doc: &Document,
    table: &crate::formats::docx_tables::Table,
) -> Result<(f32, Vec<f32>)> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    let sections = page_sections(doc, paragraphs.len())?;
    let mut start = 0;
    for section in &sections {
        if table.paragraphs.start < section.end {
            if table.paragraphs.start < start || table.paragraphs.end > section.end {
                return Err("表の途中に Word セクションの境界があります".into());
            }
            let (w, h) = section.print.size();
            let margins = section.margins(w, h)?;
            let columns = column_layout(&section.columns, section.inline_extent(w, h, margins))?;
            let available = SectionWidths::from_columns(&columns.geometry).narrowest;
            if !table.autofit {
                return table.column_widths(available);
            }
            let rich = crate::formats::word_runs::read(doc, paragraphs)?;
            let pictures = table_measurement_pictures(doc, paragraphs)?;
            let (width, edges) = tables::autofit_geometry(
                table,
                available,
                paragraphs,
                &rich,
                &pictures,
                &mut TextEngine::default(),
                &section.headers,
            )?;
            return Ok((
                width,
                edges.windows(2).map(|edge| edge[1] - edge[0]).collect(),
            ));
        }
        start = section.end;
    }
    Err("表が属する Word セクションが見つかりません".into())
}

fn table_measurement_pictures(
    doc: &Document,
    paragraphs: &[Paragraph],
) -> Result<Vec<crate::formats::docx_headers::BodyPictures>> {
    let Some(root) = crate::formats::word_document(doc)? else {
        return Ok(Vec::new());
    };
    let Some(package) = crate::formats::word_package(doc) else {
        return Ok(Vec::new());
    };
    Ok(crate::formats::docx_headers::body_pictures(
        &package, &root, paragraphs,
    ))
}

pub(crate) fn paragraph_widths(doc: &Document, range: std::ops::Range<usize>) -> Result<Vec<f32>> {
    let Content::Text(paragraphs) = &doc.content else {
        return Err("文書ではありません".into());
    };
    if paragraphs.get(range.clone()).is_none() {
        return Err("段落が見つかりません".into());
    }
    let mut widths = vec![0.; range.len()];
    let tables = if let Some(root) = crate::formats::word_document(doc)? {
        let package = crate::formats::word_package(doc);
        let plan = crate::formats::docx_tables::read_for_layout(&root, package.as_deref())?;
        if !plan.tables.is_empty() && plan.paragraphs != paragraphs.len() {
            return Err("表と本文の段落数が一致しません".into());
        }
        plan.tables
    } else {
        Vec::new()
    };
    let mut start = 0;
    let mut text_engine = None;
    let mut rich = None;
    let mut pictures = None;
    for section in page_sections(doc, paragraphs.len())? {
        let selected = start.max(range.start)..section.end.min(range.end);
        if !selected.is_empty() {
            let (w, h) = section.print.size();
            let margins = section.margins(w, h)?;
            let columns = column_layout(&section.columns, section.inline_extent(w, h, margins))?;
            // Text can reflow into any column, including a narrower one.
            let width = SectionWidths::from_columns(&columns.geometry).narrowest;
            widths[selected.start - range.start..selected.end - range.start].fill(width);
            for table in tables.iter().filter(|table| {
                table.paragraphs.start < selected.end && table.paragraphs.end > selected.start
            }) {
                if table.paragraphs.start < start || table.paragraphs.end > section.end {
                    return Err("表の途中に Word セクションの境界があります".into());
                }
                let (_, edges) = if table.autofit {
                    let rich = match &mut rich {
                        Some(rich) => rich,
                        slot @ None => {
                            slot.insert(crate::formats::word_runs::read(doc, paragraphs)?)
                        }
                    };
                    let pictures = match &mut pictures {
                        Some(pictures) => pictures,
                        slot @ None => slot.insert(table_measurement_pictures(doc, paragraphs)?),
                    };
                    tables::autofit_geometry(
                        table,
                        width,
                        paragraphs,
                        rich,
                        pictures,
                        text_engine.get_or_insert_with(TextEngine::default),
                        &section.headers,
                    )?
                } else {
                    tables::table_geometry(table, width)?
                };
                for cell in table.rows.iter().flat_map(|row| &row.cells) {
                    let cell_selection = cell.paragraphs.start.max(selected.start)
                        ..cell.paragraphs.end.min(selected.end);
                    if !cell_selection.is_empty() {
                        let (_, inner) = tables::cell_widths(cell, &edges)?;
                        widths
                            [cell_selection.start - range.start..cell_selection.end - range.start]
                            .fill(inner);
                    }
                }
            }
        }
        start = section.end;
    }
    Ok(widths)
}

pub(super) fn pages(
    doc: &Document,
    paragraphs: &[Paragraph],
    engine: &mut TextEngine,
) -> Result<Vec<Page>> {
    paginate_document(doc, paragraphs, engine, |_, _| {})
}

pub(crate) fn word_picture_page(
    doc: &Document,
    engine: &mut TextEngine,
    selection: &crate::formats::docx::inline_picture::Selection,
) -> Option<(usize, Page, [f32; 4])> {
    let Content::Text(ps) = &doc.content else { return None };
    let mut target = None;
    let pages = paginate_document(doc, ps, engine, |blocks, pages| {
        let Some(image) = blocks.pictures.get(selection.paragraph)
            .and_then(|pictures| pictures.inline.iter().filter_map(|(_, image)| image.as_ref()).nth(selection.layout_index))
        else { return };
        if image.rotation != 0. || image.image.pixels != selection.image.image.pixels { return; }
        for (index, page) in pages.iter().enumerate() {
            for item in &page.draws {
                if let Draw::Image { image: raster, x, y, w, h, rotation: 0. } = item
                    && std::sync::Arc::ptr_eq(raster, &image.image)
                {
                    target = Some((index, [*x, *y, *w, *h]));
                    return;
                }
            }
        }
    }).ok()?;
    let (index, bounds) = target?;
    Some((index, pages.into_iter().nth(index)?, bounds))
}

fn paginate_document(
    doc: &Document,
    paragraphs: &[Paragraph],
    engine: &mut TextEngine,
    mut located: impl FnMut(&tables::DocumentBlocks<'_>, &[Page]),
) -> Result<Vec<Page>> {
    let sections = page_sections(doc, paragraphs.len())?;
    let has_headers = sections.iter().any(|section| section.headers.active());
    let mut page_numbers = notes::PageNumbers::new();
    let mut content =
        tables::DocumentBlocks::read(doc, paragraphs, &sections[0].headers, &page_numbers)?;
    let mut section_counts = vec![1; sections.len()];
    let mut total = sections.len();
    for _ in 0..8 {
        let mut stable = true;
        let mut pages: Vec<Page> = Vec::new();
        let mut open: Option<OpenPage> = None;
        let mut start = 0;
        let mut number = 1;
        let mut line_number = None;
        let mut restarted = Vec::new();
        for (index, (section, count)) in sections.iter().zip(&mut section_counts).enumerate() {
            let (w, h) = section.print.size();
            let margins = section.margins(w, h)?;
            let inline_extent = section.inline_extent(w, h, margins);
            let mut columns = column_layout(&section.columns, inline_extent)?;
            columns.footnote_columns = section.footnote_columns.unwrap_or(columns.geometry.len());
            columns.balance = !section.headers.no_column_balance
                && !sections
                    .get(index + 1)
                    .is_some_and(|next| matches!(next.start, SectionStart::Column));
            let vertical_column = if section.vertical
                && matches!(section.start, SectionStart::Column)
                && let Some(page) = open.as_ref().filter(|page| page.vertical)
            {
                let top = margins.top.max(page.physical_body[0]);
                let bottom = (h - margins.bottom).min(page.physical_body[1]);
                column_layout(&section.columns, bottom - top)
                    .ok()
                    .map(|layout| (top, layout.geometry))
            } else {
                None
            };
            let shared = open.as_ref().is_some_and(|page| {
                section.vertical == page.vertical
                    && (page.page.width - w).abs() <= EPSILON
                    && (page.page.height - h).abs() <= EPSILON
                    && match section.start {
                        SectionStart::Continuous => true,
                        SectionStart::Column => page.columns.as_ref().is_some_and(|tail| {
                            let (left, geometry) = if let Some((top, geometry)) = &vertical_column {
                                (*top, geometry)
                            } else {
                                let left = if section.vertical {
                                    margins.top
                                } else if section.headers.mirror_margins
                                    && !pages.len().is_multiple_of(2)
                                {
                                    margins.right
                                } else {
                                    margins.left
                                };
                                (left, &columns.geometry)
                            };
                            tail.column + 1 < tail.geometry.len()
                                && &tail.geometry == geometry
                                && (tail.left - left).abs() <= EPSILON
                                && tail.separator == columns.separator
                        }),
                        _ => false,
                    }
            });
            if !shared && let Some(previous) = open.take() {
                pages.push(previous.finish(engine)?);
            }
            if matches!(section.start, SectionStart::Continuous)
                && let Some(previous) = &mut open
            {
                if previous.columns.is_none() && columns.geometry.len() > 1 {
                    previous.end_justify_column();
                    for column in previous
                        .justify_columns
                        .iter_mut()
                        .rev()
                        .take_while(|column| column.limit.is_none())
                    {
                        column.limit = Some(previous.y);
                    }
                }
                previous.finish_columns(true);
            }
            let next_is_odd = pages.len().is_multiple_of(2);
            let insert_blank = match section.start {
                SectionStart::Next | SectionStart::Continuous | SectionStart::Column => false,
                SectionStart::Odd => !next_is_odd,
                SectionStart::Even => next_is_odd,
            };
            if pages.len() + usize::from(insert_blank && !pages.is_empty()) >= MAX_LAYOUT_PAGES {
                return Err(PAGE_LIMIT_ERROR.into());
            }
            if insert_blank && let Some(previous) = pages.last() {
                pages.push(Page {
                    width: previous.width,
                    height: previous.height,
                    draws: previous
                        .draws
                        .iter()
                        .filter(|draw| matches!(draw, Draw::PrintPaper(_)))
                        .cloned()
                        .collect(),
                    label: doc.title.clone(),
                });
                number += 1;
            }
            let number_start = if shared {
                number - 1
            } else {
                section.headers.start.map_or(number, u64::from)
            };
            columns.line_start = section.headers.line_numbers.map_or(1, |settings| {
                if settings.restart == LineRestart::Continuous
                    || (shared && settings.restart == LineRestart::Page)
                {
                    line_number.unwrap_or(settings.first)
                } else {
                    settings.first
                }
            });
            let mut furniture = headers::Furniture {
                definitions: &section.headers,
                total,
                section_pages: *count,
                page_offset: pages.len(),
                number_start,
                margins,
                width: w,
                height: h,
                paper_code: section.paper_code,
                paper_sources: section.paper_sources,
                vertical: section.vertical,
                vertical_inline: None,
            };
            if section.vertical {
                let shared_body = open.as_ref().map(|page| page.physical_body);
                let bounds = furniture.vertical_inline_bounds(engine, shared_body)?;
                furniture.vertical_inline = Some(bounds);
                columns.geometry = column_layout(&section.columns, bounds[1] - bounds[0])?.geometry;
            }
            let (section_pages, tail, references) = paginate_balanced(
                doc,
                &content,
                engine,
                &furniture,
                start..section.end,
                open.take(),
                columns,
            )?;
            restarted.extend(references);
            let section_count = section_pages.len() + 1;
            stable &= *count == section_count;
            *count = section_count;
            number = number_start + section_count as u64;
            if section.headers.line_numbers.is_some() {
                line_number = Some(tail.next_line_number);
            }
            pages.extend(section_pages);
            open = Some(tail);
            start = section.end;
        }
        if let Some(page) = open {
            pages.push(page.finish(engine)?);
        }
        let mut resolved = notes::PageNumbers::new();
        let mut counters = [(None, 1_u64); 2];
        for (page, reference) in restarted {
            let kind = reference.kind.index();
            let (current, next) = &mut counters[kind];
            if *current != Some(page) {
                *current = Some(page);
                *next = reference.start;
            }
            resolved.insert(reference.reference, *next);
            *next = next.saturating_add(1);
        }
        let numbers_stable = resolved == page_numbers;
        if numbers_stable && (!has_headers || (stable && total == pages.len())) {
            located(&content, &pages);
            return Ok(pages);
        }
        if !numbers_stable {
            page_numbers = resolved;
            content =
                tables::DocumentBlocks::read(doc, paragraphs, &sections[0].headers, &page_numbers)?;
        }
        total = pages.len();
    }
    Err("Word の脚注番号またはヘッダー/フッターを含むページ分割が安定しません".into())
}
struct ColumnLayout {
    geometry: Vec<Column>,
    right_to_left: bool,
    separator: bool,
    balance: bool,
    limit: Option<(usize, f32)>,
    line_start: u64,
    footnote_columns: usize,
}

fn column_layout(columns: &SectionColumns, available: f32) -> Result<ColumnLayout> {
    let equal_width = (available - columns.gap * (columns.count - 1) as f32) / columns.count as f32;
    let mut offset = 0.;
    let mut geometry = (0..columns.count)
        .map(|index| {
            let (width, gap) = columns
                .custom
                .get(index)
                .copied()
                .unwrap_or((equal_width, columns.gap));
            let column = Column { width, offset };
            offset += width + gap;
            column
        })
        .collect::<Vec<_>>();
    if geometry.iter().any(|column| {
        column.width < 1.
            || !column.width.is_finite()
            || column.offset + column.width > available + EPSILON
    }) {
        return Err("Word の段間隔が本文の幅を超えています".into());
    }
    if columns.right_to_left {
        for column in &mut geometry {
            column.offset = available - column.offset - column.width;
        }
    }
    Ok(ColumnLayout {
        geometry,
        right_to_left: columns.right_to_left,
        separator: columns.separator,
        balance: false,
        limit: None,
        line_start: 1,
        footnote_columns: 1,
    })
}
type PaginatedSection = (Vec<Page>, OpenPage, Vec<(usize, notes::PageRestart)>);

fn paginate_balanced(
    doc: &Document,
    content: &tables::DocumentBlocks<'_>,
    engine: &mut TextEngine,
    furniture: &headers::Furniture<'_>,
    range: std::ops::Range<usize>,
    shared: Option<OpenPage>,
    mut columns: ColumnLayout,
) -> Result<PaginatedSection> {
    if !columns.balance || columns.geometry.len() < 2 {
        return paginate(doc, content, engine, furniture, range, shared, &columns);
    }
    let mut best = paginate(
        doc,
        content,
        engine,
        furniture,
        range.clone(),
        shared.clone(),
        &columns,
    )?;
    let Some(tail) = &best.1.columns else {
        return Ok(best);
    };
    if best.1.manual_column_break {
        return Ok(best);
    }
    let page = best.0.len();
    let mut low = tail.top;
    let mut high = best.1.bottom;
    // Cap only the final page's body region and keep the original page count.
    // Reusing pagination preserves widow, keep and table splitting decisions.
    for _ in 0..12 {
        if high - low < 0.25 {
            break;
        }
        let bottom = (low + high) / 2.;
        columns.limit = Some((page, bottom));
        let candidate = match paginate(
            doc,
            content,
            engine,
            furniture,
            range.clone(),
            shared.clone(),
            &columns,
        ) {
            Ok(candidate) => candidate,
            Err(error) if error == PAGE_LIMIT_ERROR => {
                low = bottom;
                continue;
            }
            Err(error) => return Err(error),
        };
        if candidate.0.len() == page
            && candidate
                .1
                .columns
                .as_ref()
                .is_some_and(|tail| candidate.1.y.max(tail.flow_end) <= bottom + EPSILON)
        {
            high = bottom;
            best = candidate;
        } else {
            low = bottom;
        }
    }
    Ok(best)
}

fn paginate(
    doc: &Document,
    content: &tables::DocumentBlocks<'_>,
    engine: &mut TextEngine,
    furniture: &headers::Furniture<'_>,
    range: std::ops::Range<usize>,
    shared: Option<OpenPage>,
    columns: &ColumnLayout,
) -> Result<PaginatedSection> {
    let (w, h) = (furniture.width, furniture.height);
    let (inline_page, block_page) = if furniture.vertical { (h, w) } else { (w, h) };
    let inline_start = furniture.inline_start();
    let geometry = &columns.geometry;
    let margin = furniture.margins_at(0);
    let note_width = (inline_page - margin.left - margin.right).max(1.);
    let note_count = columns.footnote_columns;
    let note_gap = (note_width / (4. * note_count as f32)).min(18.);
    let column_width = (note_width - note_gap * (note_count - 1) as f32) / note_count as f32;
    let footnote_geometry = (note_count, column_width, column_width + note_gap);
    let initial = geometry[0].width;
    let widths = SectionWidths::from_columns(geometry);
    let body = furniture.minimum_body(engine, shared.is_some())?.min(
        shared
            .as_ref()
            .map_or(f32::INFINITY, |page| page.bottom - page.top),
    );
    let blocks = engine.in_word_text_direction(furniture.vertical, |engine| {
        content.section(engine, inline_start, widths, body, range)
    })?;
    // Determine complete keep-with-next groups in linear time. A group that
    // exceeds a full page starts fresh and flows normally thereafter.
    let mut full = vec![0.; blocks.len()];
    let mut need = vec![0.; blocks.len()];
    let linked = blocks
        .iter()
        .enumerate()
        .map(|(i, block)| {
            block.rules.keep_next
                && blocks
                    .get(i + 1)
                    .is_some_and(|next| next.break_before == BreakBefore::None)
        })
        .collect::<Vec<_>>();
    for i in (0..blocks.len()).rev() {
        let height = blocks[i].height();
        full[i] = if linked[i] {
            (height + blocks[i + 1].gap(blocks[i].after, true) + full[i + 1]).min(block_page + 1.)
        } else {
            height.min(block_page + 1.)
        };
        if linked[i] && (i == 0 || !linked[i - 1]) {
            need[i] = full[i];
        }
    }
    let mut current = if let Some(page) = shared {
        page
    } else {
        let decoration = furniture.page(0, engine)?;
        OpenPage {
            vertical: furniture.vertical,
            inside_left: furniture.definitions.mirror_margins
                .then_some(furniture.page_offset.is_multiple_of(2)),
            physical_body: decoration.physical_body,
            body_start: decoration.draws.len(),
            alignment: furniture.definitions.page_alignment,
            paragraph_breaks: vec![],
            justify_columns: vec![],
            has_body: false,
            decoration_count: decoration.draws.len(),
            page: Page {
                width: w,
                height: h,
                draws: decoration.draws,
                label: doc.title.clone(),
            },
            y: decoration.top,
            top: decoration.top,
            bottom: decoration.bottom,
            foreground: decoration.foreground,
            footnotes: Vec::new(),
            footnotes_left: 0.,
            footnotes_height: 0.,
            footnote_breaks: Vec::new(),
            footnote_columns: footnote_geometry.0,
            footnote_width: footnote_geometry.1,
            footnote_stride: footnote_geometry.2,
            floating: Default::default(),
            pending_after: 0.,
            columns: None,
            manual_column_break: false,
            next_line_number: columns.line_start,
        }
    };
    current.next_line_number = columns.line_start;
    let (column, column_top, flow_end) = if let Some(tail) = current.columns.take() {
        current.end_justify_column();
        let flow_end = current.y.max(tail.flow_end);
        current.y = tail.top;
        current.pending_after = 0.;
        current.decoration_count = current.page.draws.len();
        (tail.column + 1, tail.top, flow_end)
    } else {
        (0, current.y, current.y)
    };
    let mut output = Output {
        current,
        pages: vec![],
        furniture,
        columns: geometry,
        right_to_left: columns.right_to_left,
        separator: columns.separator,
        column,
        column_top,
        flow_end,
        limit: columns.limit,
        pending_footnotes: Default::default(),
        restarted_notes: Vec::new(),
        footnote_geometry,
    };
    let mut last_trailing_pages = [None; 2];
    let mut page_filled_by_trimmed_line = false;
    for (i, mut block) in blocks.into_iter().enumerate() {
        let mut shaped_notes: std::collections::VecDeque<_> =
            engine.in_word_text_direction(furniture.vertical, |engine| {
                std::mem::take(&mut block.notes)
                    .into_iter()
                    .map(|(offset, note)| {
                        let physical = output.current.physical_body;
                        let lines = note.shape(
                            engine,
                            output.current.footnote_width,
                            physical[1] - physical[0],
                            output.furniture.definitions,
                        )?;
                        let height = lines.iter().map(|line| line.height).sum::<f32>();
                        Ok::<_, String>((offset, lines, height, note.restart))
                    })
                    .collect::<Result<_>>()
            })?;
        let continue_on_next_page = page_filled_by_trimmed_line
            && (!block.lines.is_empty() || block.break_before != BreakBefore::None);
        if continue_on_next_page
            || matches!(
                block.break_before,
                BreakBefore::Explicit | BreakBefore::Column
            )
            || (block.break_before == BreakBefore::Paragraph
                && (output.column > 0 || output.used()))
        {
            if block.break_before == BreakBefore::Column {
                output.current.manual_column_break = true;
            }
            output.advance(
                block.repeat_header.as_deref(),
                engine,
                continue_on_next_page || block.break_before != BreakBefore::Column,
            )?;
            page_filled_by_trimmed_line = false;
            if block.break_before == BreakBefore::Column {
                output.current.manual_column_break = true;
            }
        }
        let mut shaped_width = initial;
        if let Some(source) = &block.reflow
            && output.column_width() != shaped_width
        {
            shaped_width = output.column_width();
            (block.draws, block.lines) = source.shape(engine, inline_start, shaped_width, 0)?;
        }
        let gap_column = (output.pages.len(), output.column);
        let used_before_gap = output.used();
        let gap = block.gap(output.current.pending_after, used_before_gap);
        output.current.y += gap;
        let height = block.height();
        let keep = need[i]
            .min(output.current.bottom - output.current.top)
            .max(block.keep_height)
            .max(if block.rules.keep_lines {
                height.min(output.current.bottom - output.current.top)
            } else {
                0.
            });
        if keep > output.bottom() - output.current.y + EPSILON && output.used() {
            output.advance(block.repeat_header.as_deref(), engine, false)?;
        }
        let mut offset = 0;
        let mut source_offset = 0;
        let mut continued = false;
        let mut shade_offset = 0.;
        let mut draws = std::mem::take(&mut block.draws).into_iter();
        while offset < block.lines.len() {
            if let Some(source) = &block.reflow
                && output.column_width() != shaped_width
            {
                if offset > 0 {
                    source_offset += block.lines[offset].source_start;
                }
                shaped_width = output.column_width();
                let (next_draws, lines) =
                    source.shape(engine, inline_start, shaped_width, source_offset)?;
                if lines.is_empty() {
                    break;
                }
                draws = next_draws.into_iter();
                block.lines = lines;
                offset = 0;
            }
            let remaining = &block.lines[offset..];
            let page = output.pages.len();
            let continuation = block
                .trailing_note
                .filter(|kind| {
                    last_trailing_pages[kind.index()].is_some_and(|previous| previous != page)
                })
                .map(|kind| content.trailing_continuation(engine, output.column_width(), kind))
                .transpose()?;
            let continuation_height = continuation.as_ref().map_or(0., |rule| rule.height);
            let natural_first = block.natural_first_line
                && continuation_height <= EPSILON
                && output.column == 0
                && !output.current.has_body
                && output.column_top <= output.current.top + EPSILON
                && remaining[0].ink_height > 0.;
            let height_at = |index: usize, line: &ShapedLine| {
                if natural_first && index == 0 {
                    line.ink_height
                } else {
                    line.height
                }
            };
            let (wrap_gaps, wrap_bottom) = block.wrap_gaps(remaining, height_at);
            let wrap_bottom = output.current.y + continuation_height + wrap_bottom;
            let trimmed_line = std::cell::Cell::new(None::<(usize, f32, f32)>);
            let height_at = |index, line: &ShapedLine| match trimmed_line.get() {
                Some((last, height, _)) if index == last => height,
                _ => height_at(index, line),
            };
            let gap_at = |index| match trimmed_line.get() {
                Some((last, _, gap)) if index == last => gap,
                _ => wrap_gaps.get(index).copied().unwrap_or(0.),
            };
            let fragment_height = |count| {
                remaining[..count]
                    .iter()
                    .enumerate()
                    .map(|(index, line)| height_at(index, line) + gap_at(index))
                    .sum::<f32>()
            };
            let mut used = continuation_height;
            let mut count = 0;
            let mut notes_height = 0.;
            let mut column_lines: Option<Vec<&notes::NoteLine>> = None;
            let mut notes = shaped_notes.iter().peekable();
            for (index, line) in remaining.iter().enumerate() {
                let height = height_at(index, line) + gap_at(index);
                let boundary = remaining
                    .get(index + 1)
                    .map(|next| source_offset + next.source_start);
                while notes
                    .peek()
                    .is_some_and(|(offset, _, _, _)| boundary.is_none_or(|end| *offset < end))
                {
                    let (_, lines, note_height, _) = notes.next().unwrap();
                    if lines.is_empty() {
                        continue;
                    }
                    let whole_page = if furniture.vertical {
                        output.current.bottom + output.current.footnotes_height - output.current.top
                    } else {
                        output.current.physical_body[1] - output.current.physical_body[0]
                    };
                    let separator = lines.first().map_or(0., |line| line.separator.height);
                    let initial_group = notes::initial_keep_group(lines).min(lines.len());
                    if output.current.footnote_columns > 1 || !output.pending_footnotes.is_empty() {
                        let note_lines = lines.iter().collect::<Vec<_>>();
                        let available = whole_page - height - separator;
                        let whole_note_fits = notes::column_height(
                            &note_lines,
                            output.current.footnote_columns,
                            available,
                            |_| {},
                        )
                        .is_some();
                        let initial_group_fits = initial_group > 1
                            && notes::column_height(
                                &note_lines[..initial_group],
                                output.current.footnote_columns,
                                available,
                                |_| {},
                            ).is_some();
                        let trial = column_lines.get_or_insert_with(|| {
                            output
                                .current
                                .footnotes
                                .iter()
                                .chain(&output.pending_footnotes)
                                .collect()
                        });
                        trial.extend(note_lines.into_iter().take(if whole_note_fits {
                            lines.len()
                        } else if initial_group_fits {
                            initial_group
                        } else {
                            1
                        }));
                        continue;
                    }
                    let demand = if *note_height + height + separator > whole_page {
                        let group_height = notes::page_fragment_height(&lines[..initial_group]);
                        if group_height + height + separator <= whole_page {
                            group_height
                        } else {
                            notes::page_fragment_height(&lines[..1])
                        }
                    } else {
                        *note_height
                    };
                    if notes_height == 0. && output.current.footnotes.is_empty() {
                        notes_height += separator;
                    }
                    notes_height += demand;
                }
                let fits = |height: f32| {
                    let body_end = output.current.y + used + height;
                    body_end <= output.bottom() + EPSILON
                        && output.notes_fit(
                            body_end.max(output.flow_end),
                            notes_height,
                            column_lines.as_deref(),
                        )
                };
                if !fits(height) {
                    let preferred = height_at(index, line);
                    if furniture.definitions.suppress_bottom_line_spacing
                        && block.exact
                        && output.column + 1 == geometry.len()
                        && line.ink_height > 0.
                        && preferred > line.ink_height
                    {
                        // Keep the baseline and top leading. Only the space below the ink can go.
                        let shorter = (preferred + line.ink_height) / 2.;
                        let (gaps, _) = block.wrap_gaps(&remaining[..=index], |i, line| {
                            if i == index {
                                shorter
                            } else {
                                height_at(i, line)
                            }
                        });
                        let gap = gaps.get(index).copied().unwrap_or(0.);
                        if fits(shorter + gap) {
                            trimmed_line.set(Some((index, shorter, gap)));
                            count += 1;
                        }
                    }
                    break;
                }
                used += height;
                count += 1;
            }
            if count == 0 {
                if (column_lines.is_some() || notes_height > 0.)
                    && !output.current.footnotes.is_empty()
                {
                    // A continuation can fill this page even without body
                    // lines. Keep the new reference for a page with room.
                    output.advance(block.repeat_header.as_deref(), engine, true)?;
                    continue;
                }
                if output.flow_end > output.column_top + EPSILON
                    && !output.notes_fit(output.flow_end, notes_height, column_lines.as_deref())
                {
                    output.advance(block.repeat_header.as_deref(), engine, true)?;
                    continue;
                }
                if output.column_top > output.current.top + EPSILON
                    && continuation_height + fragment_height(1)
                        > output.bottom() - output.column_top + EPSILON
                {
                    output.advance(block.repeat_header.as_deref(), engine, true)?;
                    continue;
                }
                if output.used() {
                    output.advance(block.repeat_header.as_deref(), engine, false)?;
                    continue;
                }
                // An oversized line cannot fit any page. Place it once rather
                // than create blank pages forever; physical page bounds apply.
                count = 1;
            }
            if count < remaining.len() && block.rules.widow_control {
                if remaining.len() - count == 1
                    && count >= 2
                    && remaining[remaining.len() - 2..]
                        .iter()
                        .map(|line| line.height)
                        .sum::<f32>()
                        <= output.current.bottom - output.current.top + EPSILON
                {
                    count -= 1;
                }
                if count == 1
                    && !continued
                    && remaining.len() >= 2
                    && output.used()
                    && height_at(0, &remaining[0]) + height_at(1, &remaining[1])
                        <= output.current.bottom - output.current.top + EPSILON
                {
                    output.advance(block.repeat_header.as_deref(), engine, false)?;
                    continue;
                }
            }
            if trimmed_line.get().is_some_and(|(last, _, _)| last >= count) {
                trimmed_line.set(None);
            }
            let boundary = remaining
                .get(count)
                .map(|next| source_offset + next.source_start);
            if let Some(rule) = continuation {
                let x = inline_start + output.body_offset();
                let y = output.current.y;
                output.current.page.draws.extend(
                    rule.draws_for_page(output.current.inside_left)
                        .cloned()
                        .map(|draw| transform_draw(draw, 1., x, y)),
                );
                output.current.y += rule.height;
            }
            if let Some(kind) = block.trailing_note {
                last_trailing_pages[kind.index()] = Some(page);
            }
            if shaped_notes
                .front()
                .is_some_and(|(offset, _, _, _)| boundary.is_none_or(|end| *offset < end))
            {
                while shaped_notes
                    .front()
                    .is_some_and(|(offset, _, _, _)| boundary.is_none_or(|end| *offset < end))
                {
                    let (_, lines, _, restart) = shaped_notes.pop_front().unwrap();
                    if let Some(restart) = restart {
                        output
                            .restarted_notes
                            .push((furniture.page_offset + output.pages.len(), restart));
                    }
                    output.pending_footnotes.extend(lines);
                }
                let end = output.current.y + fragment_height(count);
                output.place_footnotes(end.max(output.flow_end));
            }
            let x = output.body_offset();
            let physical_page = output.furniture.page_offset + output.pages.len();
            if !continued
                && !physical_page.is_multiple_of(2)
                && let Some(facing_draws) = block.facing_draws.take()
            {
                draws = facing_draws.into_iter();
            }
            let inside_left = output
                .furniture
                .definitions
                .mirror_margins
                .then_some(physical_page.is_multiple_of(2));
            let leading_gap =
                if used_before_gap && gap_column == (output.pages.len(), output.column) {
                    gap
                } else {
                    0.
                };
            if !continued
                && block.starts_paragraph
                && output.current.has_body
                && matches!(output.current.alignment, PageAlignment::Justify)
            {
                let bridge = block
                    .borders
                    .as_ref()
                    .filter(|borders| borders.joined_before)
                    .map(|borders| {
                        (
                            borders.clone(),
                            [
                                inline_start + x,
                                output.current.y - leading_gap,
                                output.column_width(),
                            ],
                            inside_left,
                        )
                    });
                output.current.paragraph_breaks.push(JustifyBreak {
                    draw: output.current.page.draws.len(),
                    bridge,
                    side_paths: Vec::new(),
                });
            }
            if !block.floating.is_empty() {
                let inside_is_left =
                    (output.furniture.page_offset + output.pages.len()).is_multiple_of(2);
                let page_margins = output.furniture.margins_at(output.pages.len());
                let column = [
                    output.page_left() + output.column_offset(),
                    output.column_width(),
                ];
                let body_offset = output.body_offset();
                let page = &mut output.current;
                let anchor_count = remaining.get(count).map_or(block.floating.len(), |next| {
                    block.floating.partition_point(|(position, _)| {
                        *position < source_offset + next.source_start
                    })
                });
                for (position, image) in block.floating.drain(..anchor_count) {
                    let mut horizontal = image.horizontal;
                    if image.horizontal_column {
                        horizontal.frame = AnchorFrame::Paragraph;
                    }
                    let horizontal_reference = if matches!(horizontal.frame, AnchorFrame::Character)
                    {
                        let Some(anchor_x) = remaining[..count]
                            .iter()
                            .flat_map(|line| &line.anchors)
                            .find_map(|(offset, x)| {
                                (source_offset + offset == position).then_some(*x)
                            })
                        else {
                            continue;
                        };
                        [anchor_x + body_offset, 0.]
                    } else {
                        column
                    };
                    let x = headers::place_axis(
                        horizontal,
                        inline_page,
                        page_margins.left,
                        page_margins.right,
                        horizontal_reference,
                        image.image.width,
                        inside_is_left,
                    );
                    let vertical_reference = if matches!(image.vertical.frame, AnchorFrame::Line) {
                        let line_index = remaining[..count]
                            .partition_point(|line| source_offset + line.source_start <= position)
                            .saturating_sub(1);
                        [
                            page.y
                                + remaining[..line_index]
                                    .iter()
                                    .enumerate()
                                    .map(|(index, line)| height_at(index, line))
                                    .sum::<f32>(),
                            height_at(line_index, &remaining[line_index]),
                        ]
                    } else {
                        [
                            page.y,
                            remaining[..count]
                                .iter()
                                .enumerate()
                                .map(|(index, line)| height_at(index, line))
                                .sum(),
                        ]
                    };
                    let y = headers::place_axis(
                        image.vertical,
                        block_page,
                        page_margins.top,
                        page_margins.bottom,
                        vertical_reference,
                        image.image.height,
                        true,
                    );
                    let draw = Draw::Image {
                        x,
                        y,
                        w: image.image.width,
                        h: image.image.height,
                        rotation: image.image.rotation,
                        image: image.image.image,
                    };
                    let draw = if matches!(
                        image.vertical.frame,
                        AnchorFrame::Paragraph | AnchorFrame::Line
                    ) {
                        let index = page.page.draws.len();
                        page.page.draws.push(draw);
                        FloatingDraw::Body(index)
                    } else {
                        FloatingDraw::Page(draw)
                    };
                    page.floating[usize::from(!image.behind)].push((image.layer, draw));
                }
            }
            if let Some((fill, indent)) = block.shading {
                let height = fragment_height(count);
                let width = output.column_width() - indent.left - indent.right;
                if width > 0. {
                    tables::shade(
                        &mut output.current.page.draws,
                        [
                            inline_start + x + indent.left,
                            output.current.y,
                            width,
                            height,
                        ],
                        [0., shade_offset],
                        1.25_f32.max(width / 96.),
                        fill,
                    );
                }
                shade_offset += height;
            }
            if let Some(borders) = &block.borders {
                let height = fragment_height(count);
                let width = output.column_width();
                let y = output.current.y;
                let start = output.current.page.draws.len();
                borders.draw(
                    &mut output.current.page.draws,
                    [inline_start + x, y, width, height],
                    !continued,
                    count == remaining.len(),
                    leading_gap,
                    inside_left,
                );
                if let Some(split) = output.current.paragraph_breaks.last_mut() {
                    split.side_paths.extend(
                        output.current.page.draws[start..]
                            .iter()
                            .enumerate()
                            .filter_map(|(index, draw)| {
                                matches!(draw, Draw::Path { .. }).then_some(start + index)
                            }),
                    );
                }
            }
            for (index, line) in remaining[..count].iter().enumerate() {
                output.current.y += gap_at(index);
                if let Some((title, level)) = block.heading.take() {
                    output.current.page.draws.push(Draw::OutlineHeading {
                        title,
                        level,
                        position: [inline_start + x, output.current.y],
                    });
                }

                let height = height_at(index, line);
                let natural = natural_first && index == 0;
                let clip = block.exact && !natural;
                let shift = if natural {
                    (height - line.height) / 2.
                } else if clip {
                    (line.height - line.ink_height).min(0.) / 2.
                } else {
                    0.
                };
                if output.furniture.definitions.line_numbers.is_some() {
                    if block.line_count == LineCount::Text {
                        let baseline = draws
                            .as_slice()
                            .iter()
                            .take(line.range.len())
                            .find_map(|draw| match draw {
                                Draw::Glyph(glyph) => Some(glyph.y - line.top + shift),
                                _ => None,
                            })
                            .unwrap_or(height * 0.8);
                        output.number_line(engine, output.current.y + baseline, true);
                    } else if block.line_count == LineCount::Table && !continued && index == 0 {
                        output.number_line(engine, 0., false);
                    }
                }
                if clip {
                    output.current.page.draws.push(Draw::Clip {
                        x: if geometry.len() > 1 {
                            inline_start + x
                        } else {
                            0.
                        },
                        y: output.current.y,
                        w: if geometry.len() > 1 {
                            output.column_width()
                        } else {
                            inline_page
                        },
                        h: height,
                    });
                }
                output.current.page.draws.extend(
                    draws.by_ref().take(line.range.len()).map(|draw| {
                        transform_draw(draw, 1., x, output.current.y - line.top + shift)
                    }),
                );
                if clip {
                    output.current.page.draws.push(Draw::EndClip);
                }
                output.current.y += height;
            }
            output.current.has_body = true;
            output.current.y = output.current.y.max(wrap_bottom);
            offset += count;
            continued = true;
            page_filled_by_trimmed_line = trimmed_line.get().is_some();
            if offset < block.lines.len() {
                output.advance(block.repeat_header.as_deref(), engine, false)?;
                page_filled_by_trimmed_line = false;
            }
        }
        output.current.pending_after = block.after;
    }
    output.save_columns();
    while !output.pending_footnotes.is_empty() {
        output.advance_page(engine)?;
    }
    Ok((output.pages, output.current, output.restarted_notes))
}
