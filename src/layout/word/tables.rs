mod fragments;
use super::*;
use crate::{
    formats::docx_headers::AxisAnchor,
    formats::docx_tables::{Border, CellTextDirection, Table},
    header_footer::TextLine,
};
use std::borrow::Cow;
const UNWRAPPED_CELL_WIDTH: f32 = 100_000.;

pub(super) fn omit_hidden_text(
    paragraph: &mut Paragraph,
    spans: &mut Vec<crate::formats::word_runs::Span>,
    pictures: Option<&mut crate::formats::docx_headers::BodyPictures>,
    footnotes: &mut [(usize, notes::Footnote)],
) {
    omit_nonprinting_text(paragraph, spans, pictures, footnotes, true);
}

fn omit_nonprinting_text(
    paragraph: &mut Paragraph,
    spans: &mut Vec<crate::formats::word_runs::Span>,
    pictures: Option<&mut crate::formats::docx_headers::BodyPictures>,
    footnotes: &mut [(usize, notes::Footnote)],
    hide_formatted: bool,
) {
    if hide_formatted {
        for span in spans.iter_mut() {
            if let Some(ruby) = &mut span.ruby {
                ruby.omit_hidden_reading(
                    paragraph
                        .text
                        .get(span.range.start..span.range.start + ruby.base_bytes),
                );
                if ruby.reading.is_empty() {
                    span.ruby = None;
                }
            }
        }
    }
    // Old DOC comment references are retained in the editable text for source
    // offsets. They have no glyph in the printed main story.
    let mut ranges: Vec<_> = paragraph
        .text
        .match_indices('\u{5}')
        .map(|(offset, mark)| offset..offset + mark.len())
        .collect();
    ranges.extend(
        spans
            .iter()
            .filter(|span| hide_formatted && span.hidden)
            .map(|span| span.range.clone()),
    );
    ranges.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    let mut cuts = Vec::new();
    let mut removed = 0;
    for range in merged {
        removed += range.len();
        cuts.push((range, removed));
    }
    if cuts.is_empty() {
        return;
    }
    let rebase = |offset: usize| {
        let index = cuts.partition_point(|(range, _)| range.end <= offset);
        let removed = index.checked_sub(1).map_or(0, |index| cuts[index].1);
        let boundary = cuts
            .get(index)
            .map_or(offset, |(range, _)| offset.min(range.start));
        boundary - removed
    };
    let mut remaining_rubies = Vec::new();
    for (index, span) in spans.iter().enumerate() {
        let Some(ruby) = &span.ruby else { continue };
        let base_end = span.range.start + ruby.base_bytes;
        if ruby.base_bytes == 0 {
            continue;
        }
        let first_cut = cuts.partition_point(|(range, _)| range.end <= span.range.start);
        if !cuts.get(first_cut).is_some_and(|(range, _)| range.start < base_end) {
            continue;
        }
        let end_index = spans.partition_point(|span| span.range.start < base_end);
        let mut start = span.range.start;
        for end in cuts[first_cut..]
            .iter()
            .map(|(range, _)| range)
            .take_while(|range| range.start < base_end)
            .cloned()
            .chain([base_end..base_end])
        {
            if start < end.start {
                let fragment = super::super::word_text::slice_with_ruby(
                    &spans[index..end_index],
                    &paragraph.text,
                    start..end.start,
                );
                if let Some(reading) = fragment.into_iter().next().and_then(|span| span.ruby) {
                    remaining_rubies.push((rebase(start), reading));
                }
            }
            start = end.end;
        }
    }
    spans.retain_mut(|span| {
        if hide_formatted && span.hidden {
            return false;
        }
        if let Some(ruby) = &span.ruby {
            let base_end = span.range.start + ruby.base_bytes;
            let first_cut = cuts.partition_point(|(range, _)| range.end <= span.range.start);
            if cuts.get(first_cut).is_some_and(|(range, _)| range.start < base_end)
            {
                span.ruby = None;
            }
        }
        let was_empty = span.range.is_empty();
        span.range.start = rebase(span.range.start);
        span.range.end = rebase(span.range.end);
        span.horizontal_in_vertical = span.horizontal_in_vertical.map(rebase);
        was_empty || !span.range.is_empty()
    });
    for (start, ruby) in remaining_rubies {
        let index = spans.partition_point(|span| span.range.end <= start);
        if let Some(span) = spans.get_mut(index)
            && span.range.start == start
            && span.ruby.is_none()
        {
            span.ruby = Some(ruby);
        }
    }
    // References already include any inline object placeholders before them.
    let placeholder = '\u{fffc}'.len_utf8();
    for (offset, _) in footnotes {
        let inline_bytes = pictures.as_ref().map_or(0, |pictures| {
            pictures
                .inline
                .iter()
                .enumerate()
                .take_while(|(index, (position, _))| position + index * placeholder < *offset)
                .count()
                * placeholder
        });
        *offset = rebase(*offset - inline_bytes) + inline_bytes;
    }
    if let Some(pictures) = pictures {
        // Floating anchors already count preceding inline object placeholders.
        let mut inline = pictures.inline.iter().peekable();
        let mut inline_bytes = 0;
        for (offset, _) in &mut pictures.floating {
            while inline
                .peek()
                .is_some_and(|(position, _)| position + inline_bytes < *offset)
            {
                inline.next();
                inline_bytes += placeholder;
            }
            *offset = rebase(*offset - inline_bytes) + inline_bytes;
        }
        for (offset, _) in &mut pictures.inline {
            *offset = rebase(*offset);
        }
    }
    for (range, _) in cuts.into_iter().rev() {
        paragraph.text.replace_range(range, "");
    }
    if spans.iter().any(|span| span.ruby.is_some()) {
        use unicode_segmentation::UnicodeSegmentation;
        let boundaries: Vec<_> = paragraph
            .text
            .grapheme_indices(true)
            .map(|(offset, _)| offset)
            .chain(std::iter::once(paragraph.text.len()))
            .collect();
        for span in spans {
            if let Some(ruby) = &span.ruby
                && (boundaries.binary_search(&span.range.start).is_err()
                    || boundaries
                        .binary_search(&(span.range.start + ruby.base_bytes))
                        .is_err())
            {
                span.ruby = None;
            }
        }
    }
}

#[test]
fn hiding_part_of_a_word_ruby_base_keeps_the_visible_readings() {
    use crate::formats::docx;
    let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:body><w:p><w:r><w:ruby><w:rt><w:r><w:t>はるなつあき</w:t></w:r></w:rt>
          <w:rubyBase><w:r><w:t>春</w:t></w:r>
          <w:r><w:rPr><w:vanish/></w:rPr><w:t>夏</w:t></w:r>
          <w:r><w:t>秋</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>
        <w:sectPr/></w:body></w:document>"#
            .as_bytes()
            .to_vec(),
    );
    let doc = docx::read(package).unwrap();
    let Content::Text(mut paragraphs) = doc.content.clone() else {
        panic!("expected text document");
    };
    let mut spans = crate::formats::word_runs::read(&doc, &paragraphs).unwrap();
    omit_hidden_text(&mut paragraphs[0], &mut spans[0], None, &mut []);
    assert_eq!(paragraphs[0].text, "春秋");
    let readings: Vec<_> = spans[0]
        .iter()
        .filter_map(|span| {
            let ruby = span.ruby.as_ref()?;
            let base = &paragraphs[0].text[span.range.start..span.range.start + ruby.base_bytes];
            Some((base, ruby.reading.as_str()))
        })
        .collect();
    assert_eq!(readings, [("春", "はる"), ("秋", "あき")]);
}

#[test]
fn hidden_text_cannot_leave_ruby_on_part_of_a_grapheme() {
    use crate::formats::docx;

    let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body><w:tbl><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:p>
                <w:r><w:ruby><w:rt><w:r><w:t>か</w:t></w:r></w:rt>
                    <w:rubyBase><w:r><w:t>か</w:t></w:r></w:rubyBase></w:ruby></w:r>
                <w:r><w:rPr><w:vanish/></w:rPr><w:t>×</w:t></w:r>
                <w:r><w:t>&#x3099;</w:t></w:r>
                <w:r><w:ruby><w:rt><w:r><w:t>やま</w:t></w:r></w:rt>
                    <w:rubyBase><w:r><w:t>山</w:t></w:r></w:rubyBase></w:ruby></w:r>
            </w:p></w:tc></w:tr></w:tbl><w:sectPr/></w:body></w:document>"#
            .as_bytes()
            .to_vec(),
    );
    let doc = docx::read(package).unwrap();
    let Content::Text(mut paragraphs) = doc.content.clone() else {
        panic!("expected text document");
    };
    let mut spans = crate::formats::word_runs::read(&doc, &paragraphs).unwrap();
    assert_eq!(
        spans[0].iter().filter(|span| span.ruby.is_some()).count(),
        2
    );
    omit_hidden_text(&mut paragraphs[0], &mut spans[0], None, &mut []);
    assert_eq!(paragraphs[0].text, "か\u{3099}山");
    let readings: Vec<_> = spans[0]
        .iter()
        .filter_map(|span| span.ruby.as_ref().map(|ruby| ruby.reading.as_str()))
        .collect();
    assert_eq!(readings, ["やま"]);
}

pub(super) struct DocumentBlocks<'a> {
    paragraphs: Cow<'a, [Paragraph]>,
    rich: Cow<'a, [Vec<crate::formats::word_runs::Span>]>,
    tables: Cow<'a, [Table]>,
    pub(super) pictures: Vec<crate::formats::docx_headers::BodyPictures>,
    settings: &'a Headers,
    notes: notes::PreparedNotes,
}
impl<'a> DocumentBlocks<'a> {
    pub fn read(
        doc: &Document,
        paragraphs: &'a [Paragraph],
        settings: &'a Headers,
        page_numbers: &notes::PageNumbers,
    ) -> Result<Self> {
        let mut rich = crate::formats::word_runs::read(doc, paragraphs)?;
        let mut tables = Vec::new();
        let mut pictures = Vec::new();
        if let Some(root) = crate::formats::word_document(doc)? {
            let package = crate::formats::word_package(doc);
            if let Some(package) = package.as_deref() {
                pictures = crate::formats::docx_headers::body_pictures(package, &root, paragraphs);
            }
            let plan = crate::formats::docx_tables::read_for_layout(&root, package.as_deref())?;
            if !plan.tables.is_empty() && plan.paragraphs != paragraphs.len() {
                return Err("表を含む文書の段落数が変わっています。段落数を戻してからプレビュー・保存してください。".into());
            }
            tables = plan.tables;
            for table in &mut tables {
                for row in &mut table.rows {
                    row.cant_split = paragraphs[row.cells[0].paragraphs.start]
                        .format
                        .table_cant_split
                        .unwrap_or(row.cant_split);
                }
            }
        }
        let mut paragraphs = Cow::Borrowed(paragraphs);
        if paragraphs.iter().any(|p| p.format.word_numbering.is_some())
            && let Some(package) = crate::formats::word_package(doc)
            && let Some(root) = crate::formats::docx::numbering_root(&package)?
        {
            super::lists::prepare(&root, paragraphs.to_mut());
        }
        let mut notes = notes::prepare(
            doc,
            &mut paragraphs,
            &mut rich,
            &mut pictures,
            settings,
            page_numbers,
        )?;
        if (!settings.print_hidden_text
            && rich.iter().flatten().any(|span| {
                span.hidden
                    || span
                        .ruby
                        .as_ref()
                        .is_some_and(|ruby| ruby.reading_styles.iter().any(|run| run.hidden))
            }))
            || paragraphs
                .iter()
                .any(|paragraph| paragraph.text.contains('\u{5}'))
        {
            for (index, (paragraph, spans)) in
                paragraphs.to_mut().iter_mut().zip(&mut rich).enumerate()
            {
                omit_nonprinting_text(
                    paragraph,
                    spans,
                    pictures.get_mut(index),
                    notes
                        .footnotes
                        .get_mut(index)
                        .map_or(&mut [], Vec::as_mut_slice),
                    !settings.print_hidden_text,
                );
            }
        }
        Ok(Self {
            paragraphs,
            rich: Cow::Owned(rich),
            tables: Cow::Owned(tables),
            pictures,
            settings,
            notes,
        })
    }

    pub(super) fn from_note(body: &'a notes::NoteBody, settings: &'a Headers) -> Self {
        Self {
            paragraphs: Cow::Borrowed(&body.paragraphs),
            rich: Cow::Borrowed(&body.spans),
            tables: Cow::Borrowed(&body.tables),
            pictures: vec![],
            settings,
            notes: notes::PreparedNotes::default(),
        }
    }

    fn pictures(
        &self,
        range: std::ops::Range<usize>,
    ) -> &[crate::formats::docx_headers::BodyPictures] {
        self.pictures.get(range).unwrap_or_default()
    }

    pub fn trailing_continuation(
        &self,
        engine: &mut TextEngine,
        width: f32,
        kind: NoteKind,
    ) -> Result<notes::Separator> {
        self.notes.trailing_continuation(engine, width, kind)
    }

    fn attach_notes(&self, blocks: &mut [Block], start: usize) {
        for block in blocks {
            let Some((paragraph, segment)) = &block.note_source else {
                continue;
            };
            let Some(notes) = self.notes.footnotes.get(start + paragraph) else {
                continue;
            };
            block.notes.extend(
                notes
                    .iter()
                    .filter(|(offset, _)| segment.contains(offset))
                    .map(|(offset, note)| (offset - segment.start(), note.clone())),
            );
        }
    }

    pub fn section(
        &self,
        engine: &mut TextEngine,
        left: f32,
        widths: SectionWidths,
        body: f32,
        range: std::ops::Range<usize>,
    ) -> Result<Vec<Block>> {
        let paragraphs = self.paragraphs.as_ref();
        let rich = &self.rich;
        let mut result = Vec::new();
        let mut cursor = range.start;
        let first = self
            .tables
            .partition_point(|table| table.paragraphs.end <= range.start);
        for table in self.tables[first..]
            .iter()
            .take_while(|table| table.paragraphs.start < range.end)
        {
            if table.paragraphs.start < range.start || table.paragraphs.end > range.end {
                return Err("表の途中に Word セクションの境界があります".into());
            }
            let mut text = paragraph_blocks(
                &paragraphs[cursor..table.paragraphs.start],
                &rich[cursor..table.paragraphs.start],
                engine,
                left,
                widths.initial,
                widths.variable,
                (
                    self.settings,
                    false,
                    self.pictures(cursor..table.paragraphs.start),
                    false,
                ),
            )?;
            self.attach_notes(&mut text, cursor);
            result.extend(text);
            let header_rows = table
                .rows
                .iter()
                .take_while(|row| {
                    paragraphs[row.cells[0].paragraphs.start]
                        .format
                        .table_header
                        .unwrap_or(row.header)
                })
                .count();
            let geometry = table
                .autofit
                .then(|| {
                    autofit_geometry(
                        table,
                        widths.narrowest,
                        paragraphs,
                        rich,
                        &self.pictures,
                        engine,
                        self.settings,
                    )
                })
                .transpose()?;
            let facing = self.settings.mirror_margins
                && (paragraphs[table.paragraphs.clone()]
                    .iter()
                    .any(|paragraph| {
                        paragraph
                            .format
                            .word_borders
                            .as_ref()
                            .is_some_and(|borders| borders.bar.is_some())
                    })
                    || self
                        .pictures(table.paragraphs.clone())
                        .iter()
                        .flat_map(|pictures| &pictures.floating)
                        .any(|(_, image)| {
                            image.layout_in_cell
                                && (matches!(
                                    image.horizontal.frame,
                                    AnchorFrame::InsideMargin | AnchorFrame::OutsideMargin
                                ) || matches!(
                                    image.horizontal.position,
                                    AnchorPosition::Inside | AnchorPosition::Outside
                                ))
                        }));
            let mut render = |inside_left| {
                table_blocks(
                    table,
                    left,
                    widths.narrowest,
                    Some(body),
                    header_rows,
                    table.paragraphs.end < range.end,
                    geometry.clone(),
                    engine,
                    inside_left,
                    |_, _, _, _| [Vec::new(), Vec::new()],
                    |engine, cell, x, inner, cell_width, _| {
                        body_cell(cell, self, engine, x, inner, cell_width, inside_left)
                    },
                )
            };
            let mut blocks = render(facing.then_some(true))?;
            if facing {
                let facing_blocks = render(Some(false))?;
                let header = blocks.iter().find_map(|block| block.repeat_header.as_ref());
                let facing_header = facing_blocks
                    .iter()
                    .find_map(|block| block.repeat_header.as_ref());
                let header = header.zip(facing_header).map(|(header, facing)| {
                    std::sync::Arc::new(RepeatedHeader {
                        draws: header.draws.clone(),
                        facing_draws: Some(facing.draws.clone()),
                        height: header.height,
                    })
                });
                debug_assert_eq!(blocks.len(), facing_blocks.len());
                for (block, facing) in blocks.iter_mut().zip(facing_blocks) {
                    debug_assert_eq!(block.draws.len(), facing.draws.len());
                    block.facing_draws = Some(facing.draws);
                    if block.repeat_header.is_some() {
                        block.repeat_header.clone_from(&header);
                    }
                }
            }
            if let Some(first) = blocks.first_mut() {
                first.line_count = LineCount::Table;
                first.starts_paragraph = true;
            }
            result.extend(blocks);
            cursor = table.paragraphs.end;
        }
        let mut text = paragraph_blocks(
            &paragraphs[cursor..range.end],
            &rich[cursor..range.end],
            engine,
            left,
            widths.initial,
            widths.variable,
            (
                self.settings,
                false,
                self.pictures(cursor..range.end),
                false,
            ),
        )?;
        self.attach_notes(&mut text, cursor);
        result.extend(text);
        let body_height = body;
        let bodies = self.notes.trailing.get(&range.end).into_iter().flatten();
        for (kind, body) in [NoteKind::Footnote, NoteKind::Endnote]
            .into_iter()
            .zip(bodies)
        {
            if body.paragraphs.is_empty() {
                continue;
            }
            let table_notes = (!body.tables.is_empty()).then(|| {
                DocumentBlocks::from_note(body, self.settings).section(
                    engine,
                    left,
                    SectionWidths { initial: widths.initial, narrowest: widths.narrowest, variable: widths.variable },
                    body_height,
                    0..body.paragraphs.len(),
                )
            });
            let mut notes = if let Some(Ok(blocks)) = table_notes {
                blocks
            } else {
                paragraph_blocks(
                &body.paragraphs,
                &body.spans,
                engine,
                left,
                widths.initial,
                widths.variable,
                (self.settings, false, &[], false),
                )?
            };
            if let Some(separator) =
                self.notes
                    .trailing_separator(engine, left, widths.initial, kind, self.settings.mirror_margins)?
            {
                result.push(separator);
            } else if let Some(first) = notes.first_mut() {
                first.before += 6.;
            }
            for note in &mut notes {
                note.line_count = LineCount::Skip;
                note.trailing_note = Some(kind);
            }
            result.extend(notes);
        }
        Ok(result)
    }
}
pub(in crate::layout) fn rule(
    draws: &mut Vec<Draw>,
    border: &Border,
    x: f32,
    y: f32,
    x2: f32,
    y2: f32,
) {
    if border.width <= 0. {
        return;
    }
    let mut line = |a, b, c, d| {
        draws.push(Draw::Line {
            x: a,
            y: b,
            x2: c,
            y2: d,
            width: border.width,
            color: border.color,
        })
    };
    let [dx, dy] = [x2 - x, y2 - y];
    let length = dx.hypot(dy);
    if length == 0. {
        return;
    }
    let diagonal = dx != 0. && dy != 0.;
    let style = border.style.as_str();
    // Word uses a single line for most diagonal cell border styles.
    let style = if diagonal && style != "double" && border_dash(style).is_empty() {
        "single"
    } else {
        style
    };
    if style == "dashDotStroked" {
        let unit = border.width.max(length / 2048.);
        let point = |along: f32, across: f32| {
            [
                x + (dx * along - dy * across) / length,
                y + (dy * along + dx * across) / length,
            ]
        };
        let mut at = 0.;
        while at < length {
            let [a, b] = point(at, 0.);
            let [c, d] = point((at + 4. * unit).min(length), 0.);
            line(a, b, c, d);
            if at + 6. * unit <= length {
                let [a, b] = point(at + 5. * unit, -border.width);
                let [c, d] = point(at + 6. * unit, border.width);
                line(a, b, c, d);
            }
            at += 8. * unit;
        }
        return;
    }
    if matches!(style, "wave" | "doubleWave") {
        let offsets: &[f32] = if style == "doubleWave" {
            &[-1.5, 1.5]
        } else {
            &[0.]
        };
        let wavelength = (border.width * 8.).max(4.);
        let half_waves = ((length / wavelength).ceil() as usize).clamp(1, 512) * 2;
        let normal = [-dy / length * border.width, dx / length * border.width];
        let [r, g, b] = border.color;
        for &offset in offsets {
            let point = |along: f32, across: f32| {
                [
                    x + dx * along + normal[0] * across,
                    y + dy * along + normal[1] * across,
                ]
            };
            let mut commands = Vec::with_capacity(half_waves + 1);
            commands.push(PathCommand::Move(point(0., offset)));
            for index in 0..half_waves {
                let control = point(
                    (index as f32 + 0.5) / half_waves as f32,
                    offset + if index % 2 == 0 { 2. } else { -2. },
                );
                let end = point((index + 1) as f32 / half_waves as f32, offset);
                commands.push(PathCommand::Quad([control[0], control[1], end[0], end[1]]));
            }
            draws.push(Draw::Path {
                commands,
                fill: None,
                stroke: Some(ShapeStroke {
                    color: [r, g, b, 255],
                    width: border.width,
                    dash: Vec::new(),
                    style: StrokeStyle::default(),
                }),
            });
        }
        return;
    }
    let composite = match style {
        "thinThickSmallGap" => Some((1., &[1., 2.][..])),
        "thickThinSmallGap" => Some((1., &[2., 1.][..])),
        "thinThickThinSmallGap" => Some((1., &[1., 2., 1.][..])),
        "thinThickMediumGap" => Some((2., &[1., 2.][..])),
        "thickThinMediumGap" => Some((2., &[2., 1.][..])),
        "thinThickThinMediumGap" => Some((2., &[1., 2., 1.][..])),
        "thinThickLargeGap" => Some((3., &[1., 2.][..])),
        "thickThinLargeGap" => Some((3., &[2., 1.][..])),
        "thinThickThinLargeGap" => Some((3., &[1., 2., 1.][..])),
        _ => None,
    };
    if let Some((gap, widths)) = composite {
        let unit = border.width / 2.;
        let total = widths.iter().sum::<f32>() + gap * (widths.len() - 1) as f32;
        let mut position = -total / 2.;
        for &width in widths {
            let offset = (position + width / 2.) * unit;
            let ox = -dy / length * offset;
            let oy = dx / length * offset;
            draws.push(Draw::Line {
                x: x + ox,
                y: y + oy,
                x2: x2 + ox,
                y2: y2 + oy,
                width: width * unit,
                color: border.color,
            });
            position += width + gap;
        }
        return;
    }
    let offsets: &[f32] = match style {
        "double" => &[-1., 1.],
        "triple" => &[-2., 0., 2.],
        _ => &[],
    };
    if !offsets.is_empty() {
        for offset in offsets {
            let ox = -dy / length * border.width * offset;
            let oy = dx / length * border.width * offset;
            line(x + ox, y + oy, x2 + ox, y2 + oy);
        }
        return;
    }
    let pattern = border_dash(style);
    if pattern.is_empty() {
        line(x, y, x2, y2);
        return;
    }
    let unit = border.width.max(length / 2048.);
    if diagonal {
        let [r, g, b] = border.color;
        draws.push(Draw::Path {
            commands: vec![PathCommand::Move([x, y]), PathCommand::Line([x2, y2])],
            fill: None,
            stroke: Some(ShapeStroke {
                color: [r, g, b, 255],
                width: border.width,
                dash: pattern.iter().map(|part| part * border.width).collect(),
                style: StrokeStyle::default(),
            }),
        });
        return;
    }
    let mut at = 0.;
    for (index, part) in pattern.iter().cycle().enumerate() {
        let end = (at + part * unit).min(length);
        if index % 2 == 0 {
            line(
                x + dx * at / length,
                y + dy * at / length,
                x + dx * end / length,
                y + dy * end / length,
            );
        }
        if end >= length {
            break;
        }
        at = end;
    }
}

#[test]
fn word_border_uses_supported_styles_on_cell_diagonals() {
    let mut draws = Vec::new();
    let mut border = Border {
        width: 1.,
        color: [24, 64, 128],
        style: "dashDotStroked".into(),
    };
    rule(&mut draws, &border, 0., 0., 16., 0.);
    assert_eq!(draws.len(), 4);
    assert!(matches!(
        draws[1],
        Draw::Line {
            x: 5.,
            y: -1.,
            x2: 6.,
            y2: 1.,
            ..
        }
    ));

    for style in ["triple", "wave", "dashDotStroked", "thinThickSmallGap"] {
        draws.clear();
        border.style = style.into();
        rule(&mut draws, &border, 0., 0., 16., 16.);
        assert!(
            matches!(
                draws.as_slice(),
                [Draw::Line {
                    x: 0.,
                    y: 0.,
                    x2: 16.,
                    y2: 16.,
                    ..
                }]
            ),
            "{style}"
        );
    }

    draws.clear();
    border.style = "double".into();
    rule(&mut draws, &border, 16., 0., 0., 16.);
    assert_eq!(draws.len(), 2);

    for style in ["dotted", "dashed", "dashSmallGap", "dotDash", "dotDotDash"] {
        draws.clear();
        border.style = style.into();
        rule(&mut draws, &border, 16., 0., 0., 16.);
        assert!(
            matches!(
                draws.as_slice(),
                [Draw::Path { stroke: Some(stroke), .. }] if !stroke.dash.is_empty()
            ),
            "{style}"
        );
    }
}

pub(super) fn border_dash(style: &str) -> &'static [f32] {
    match style {
        "dotted" => &[1., 1.],
        "dashed" => &[4., 4.],
        "dashLong" => &[8., 4.],
        "dashSmallGap" => &[4., 2.],
        "dotDash" => &[4., 2., 1., 2.],
        "dotDotDash" => &[4., 2., 1., 2., 1., 2.],
        _ => &[],
    }
}

fn competing_border<'a>(
    first: Option<&'a Border>,
    second: Option<&'a Border>,
) -> Option<&'a Border> {
    if [first, second]
        .into_iter()
        .flatten()
        .any(|b| b.style == "nil")
    {
        return None;
    }
    let rank = |border: &Border| {
        const STYLES: [&str; 25] = [
            "single",
            "thick",
            "double",
            "dotted",
            "dashed",
            "dotDash",
            "dotDotDash",
            "triple",
            "thinThickSmallGap",
            "thickThinSmallGap",
            "thinThickThinSmallGap",
            "thinThickMediumGap",
            "thickThinMediumGap",
            "thinThickThinMediumGap",
            "thinThickLargeGap",
            "thickThinLargeGap",
            "thinThickThinLargeGap",
            "wave",
            "doubleWave",
            "dashSmallGap",
            "dashDotStroked",
            "threeDEmboss",
            "threeDEngrave",
            "outset",
            "inset",
        ];
        let style = STYLES.iter().position(|s| *s == border.style).unwrap_or(0);
        let weight = match style {
            3 | 4 => 1.,
            0..=2 => border.width * 8. * (style + 1) as f32,
            _ => border.width * 8. * (style + 3) as f32,
        };
        let [r, g, b] = border.color.map(i32::from);
        (weight, style, -(r + b + 2 * g), -(b + 2 * g), -g)
    };
    let first = first.filter(|b| b.width > 0.);
    let second = second.filter(|b| b.width > 0.);
    match (first, second) {
        (Some(a), Some(b)) if rank(b) > rank(a) => Some(b),
        _ => first.or(second),
    }
}

pub(super) fn shade(
    draws: &mut Vec<Draw>,
    bounds: [f32; 4],
    offset: [f32; 2],
    unit: f32,
    fill: crate::formats::docx_tables::Shading,
) {
    let [x, y, w, h] = bounds;
    if let Some(color) = fill.background {
        draws.push(Draw::Rect { x, y, w, h, color });
    }
    if let Some((tile, color)) = fill.pattern {
        draws.push(crate::cells::tiled_pattern(
            bounds,
            offset,
            unit.max(h / 96.),
            tile,
            color,
        ));
    }
}

fn horizontal_border(
    draws: &mut Vec<Draw>,
    cell: &crate::formats::docx_tables::Cell,
    own: Option<&Border>,
    adjacent: Option<&crate::formats::docx_tables::Row>,
    top: bool,
    y: f32,
    (origin, edges): (f32, &[f32]),
) {
    let neighbors = adjacent.map_or(&[][..], |row| row.cells.as_slice());
    let mut neighbor = neighbors.partition_point(|c| c.column + c.span <= cell.column);
    let end = cell.column + cell.span;
    let inset = cell.side_spacing / 2.;
    let x = |column| {
        origin
            + edges[column]
            + if column == cell.column {
                inset
            } else if column == end {
                -inset
            } else {
                0.
            }
    };
    let mut segment = cell.column;
    let mut previous = None;
    for column in cell.column..end {
        while neighbors
            .get(neighbor)
            .is_some_and(|c| c.column + c.span <= column)
        {
            neighbor += 1;
        }
        let other = neighbors
            .get(neighbor)
            .filter(|c| c.column <= column && (top || !c.continuation))
            .and_then(|c| c.borders[if top { 2 } else { 0 }].as_ref());
        let chosen = if top {
            competing_border(other, own)
        } else {
            competing_border(own, other)
        };
        if chosen != previous {
            if let Some(border) = previous {
                rule(draws, border, x(segment), y, x(column), y);
            }
            segment = column;
            previous = chosen;
        }
    }
    if let Some(border) = previous {
        rule(draws, border, x(segment), y, x(end), y);
    }
}
#[derive(Default)]
struct CellContent {
    draws: Vec<Draw>,
    height: f32,
    lines: Vec<TextLine>,
    reflow_on_alignment: bool,
    floating: Vec<CellFloating>,
    measured_width: f32,
    notes: Vec<CellNote>,
    keep_lines: Vec<(f32, f32)>,
    page_break_before: bool,
    keep_next_row: bool,
}

struct CellNote {
    top: f32,
    bottom: f32,
    note: notes::Footnote,
}

impl CellContent {
    fn aligned_height(&self, [top, _, bottom, _]: [f32; 4]) -> f32 {
        self.floating
            .iter()
            .filter(|anchor| {
                matches!(
                    anchor.image.vertical.frame,
                    AnchorFrame::Line | AnchorFrame::Paragraph
                )
            })
            .map(|anchor| anchor.minimum_bottom() - top - bottom)
            .fold(self.height, f32::max)
    }
}

pub(super) struct CellFloating {
    pub image: FloatingImage,
    pub character_x: f32,
    pub paragraph: [f32; 2],
    pub line: [f32; 2],
}

impl CellFloating {
    fn can_rotate_with_cell(&self, direction: CellTextDirection) -> bool {
        !floating_follows_cell_text(&self.image)
            || (direction == CellTextDirection::Vertical && self.vertical_cell_offsets().is_some())
    }

    fn vertical_cell_offsets(&self) -> Option<[f32; 2]> {
        vertical_cell_image_offsets(&self.image)
    }

    fn vertical_reference(&self) -> [f32; 2] {
        if matches!(self.image.vertical.frame, AnchorFrame::Line) {
            self.line
        } else {
            self.paragraph
        }
    }
    fn minimum_bottom(&self) -> f32 {
        let size = self.image.image.bounds()[1];
        let position = match self.image.vertical.frame {
            AnchorFrame::Line | AnchorFrame::Paragraph => headers::place_axis(
                self.image.vertical,
                0.,
                0.,
                0.,
                self.vertical_reference(),
                size,
                true,
            ),
            _ => match self.image.vertical.position {
                AnchorPosition::Offset(offset) => offset,
                _ => 0.,
            },
        };
        (position + size).max(0.)
    }
}

pub(super) fn vertical_cell_image_offsets(image: &FloatingImage) -> Option<[f32; 2]> {
    match (image.horizontal, image.vertical) {
        (
            AxisAnchor {
                frame: AnchorFrame::Character,
                position: AnchorPosition::Offset(inline),
            },
            AxisAnchor {
                frame: AnchorFrame::Line | AnchorFrame::Paragraph,
                position: AnchorPosition::Offset(block),
            },
        ) if image.wrap_distances.is_none() => Some([inline, block]),
        _ => None,
    }
}

pub(super) fn floating_follows_cell_text(image: &FloatingImage) -> bool {
    matches!(image.horizontal.frame, AnchorFrame::Character)
        || matches!(
            image.vertical.frame,
            AnchorFrame::Line | AnchorFrame::Paragraph
        )
        || image.wrap_distances.is_some()
}

pub(super) fn fixed_cell_image_width(image: &FloatingImage) -> f32 {
    let offset = match image.horizontal.position {
        AnchorPosition::Offset(offset) => offset,
        _ => 0.,
    };
    (offset + image.image.bounds()[0]).max(0.)
}

fn body_cell(
    cell: &crate::formats::docx_tables::Cell,
    document: &DocumentBlocks<'_>,
    engine: &mut TextEngine,
    x: f32,
    inner: f32,
    cell_width: f32,
    inside_left: Option<bool>,
) -> Result<CellContent> {
    let top = cell.margins[0];
    let mut blocks = paragraph_blocks(
        &document.paragraphs[cell.paragraphs.clone()],
        &document.rich[cell.paragraphs.clone()],
        engine,
        x,
        inner,
        false,
        (
            document.settings,
            true,
            document.pictures(cell.paragraphs.clone()),
            cell.fit_text && inner < UNWRAPPED_CELL_WIDTH,
        ),
    )?;
    if cell.text_direction == CellTextDirection::Horizontal {
        document.attach_notes(&mut blocks, cell.paragraphs.start);
    }
    let mut draws = Vec::new();
    let mut text_lines = Vec::new();
    let mut floating = Vec::new();
    let mut y = top;
    let mut after: f32 = 0.;
    let mut measured_width = 0_f32;
    let mut notes = Vec::new();
    let mut keep_lines = Vec::new();
    let mut keep_group_start = None;
    let page_break_before = blocks
        .first()
        .is_some_and(|block| block.break_before == BreakBefore::Paragraph);
    let keep_next_row = blocks.last().is_some_and(|block| block.rules.keep_next);
    for (index, mut block) in blocks.into_iter().enumerate() {
        if block.break_before != BreakBefore::None && !(index == 0 && page_break_before) {
            return Err("表セル内の改ページは現在のレイアウトでは未対応です".into());
        }
        let gap = block.gap(after, true);
        if gap > 0.
            && let Some(borders) = &block.borders
            && borders.joined_before
        {
            // Keep spacing strokes outside the text-line ownership ranges so
            // a split table row can clip them at its page boundary.
            borders.draw(
                &mut draws,
                [x, y, inner, gap],
                false,
                false,
                0.,
                inside_left,
            );
        }
        y += gap;
        let paragraph_top = y;
        let (wrap_gaps, wrap_bottom) = block.wrap_gaps(&block.lines, |_, line| line.height);
        let paragraph_height = block.height();
        let mut anchors = block.floating.into_iter().peekable();
        let mut references = block.notes.into_iter().peekable();
        let mut source = block.draws.into_iter();
        let line_count = block.lines.len();
        let first_line = text_lines.len();
        let mut lines = block.lines.into_iter().enumerate().peekable();
        while let Some((index, line)) = lines.next() {
            measured_width = measured_width.max(line.width);
            y += wrap_gaps.get(index).copied().unwrap_or(0.);
            while references.peek().is_some_and(|(position, _)| {
                lines
                    .peek()
                    .is_none_or(|(_, next)| *position < next.source_start)
            }) {
                let (_, note) = references.next().unwrap();
                notes.push(CellNote {
                    top: y,
                    bottom: y + line.height,
                    note,
                });
            }
            while anchors.peek().is_some_and(|(position, _)| {
                lines
                    .peek()
                    .is_none_or(|(_, next)| *position < next.source_start)
            }) {
                let (position, image) = anchors.next().unwrap();
                let character_x = line
                    .anchors
                    .iter()
                    .find_map(|(offset, x)| (*offset == position).then_some(*x))
                    .unwrap_or(x);
                floating.push(CellFloating {
                    image,
                    character_x,
                    paragraph: [paragraph_top, paragraph_height],
                    line: [y, line.height],
                });
            }
            let begin = draws.len();
            if let Some((title, level)) = block.heading.take() {
                draws.push(Draw::OutlineHeading {
                    title,
                    level,
                    position: [x, y],
                });
            }
            if let Some((fill, indent)) = block.shading {
                let width = inner - indent.left - indent.right;
                if width > 0. {
                    shade(
                        &mut draws,
                        [x + indent.left, y, width, line.height],
                        [0., y - paragraph_top],
                        1.25_f32.max(width / 96.),
                        fill,
                    );
                }
            }
            if let Some(borders) = &block.borders {
                borders.draw(
                    &mut draws,
                    [x, y, inner, line.height],
                    index == 0,
                    index + 1 == line_count,
                    0.,
                    inside_left,
                );
            }
            let shift = if block.exact {
                (line.height - line.ink_height).min(0.) / 2.
            } else {
                0.
            };
            if block.exact {
                draws.push(Draw::Clip {
                    x: x - cell.margins[3],
                    y,
                    w: cell_width,
                    h: line.height,
                });
            }
            draws.extend(
                source
                    .by_ref()
                    .take(line.range.len())
                    .map(|d| transform_draw(d, 1., 0., y - line.top + shift)),
            );
            if block.exact {
                draws.push(Draw::EndClip);
            }
            text_lines.push(TextLine {
                range: begin..draws.len(),
                top: y,
                bottom: y + line.height,
            });
            y += line.height;
        }
        y = y.max(paragraph_top + wrap_bottom);
        if cell.text_direction == CellTextDirection::Horizontal {
            if block.rules.keep_lines {
                keep_lines.push((paragraph_top, y));
            } else if block.rules.widow_control {
                let paragraph_lines = &text_lines[first_line..];
                if let [first, second, ..] = paragraph_lines {
                    keep_lines.push((first.top, second.bottom));
                }
                if let [_, .., penultimate, last] = paragraph_lines {
                    keep_lines.push((penultimate.top, last.bottom));
                }
            }
            if block.rules.keep_next {
                keep_group_start.get_or_insert(paragraph_top);
            } else if let Some(start) = keep_group_start.take() {
                keep_lines.push((start, y));
            }
        }
        after = block.after;
    }
    if let Some(start) = keep_group_start {
        keep_lines.push((start, y));
    }
    y += after;
    Ok(CellContent {
        draws,
        height: y - top,
        lines: text_lines,
        reflow_on_alignment: false,
        floating,
        measured_width,
        notes,
        keep_lines,
        page_break_before,
        keep_next_row,
    })
}

pub(super) fn table_geometry(table: &Table, available: f32) -> Result<(f32, Vec<f32>)> {
    let (width, weights) = table.column_widths(available)?;
    let mut edges = vec![0.];
    for w in weights {
        edges.push(edges.last().unwrap() + w);
    }
    Ok((width, edges))
}

pub(super) fn autofit_geometry(
    table: &Table,
    available: f32,
    paragraphs: &[Paragraph],
    rich: &[Vec<crate::formats::word_runs::Span>],
    pictures: &[crate::formats::docx_headers::BodyPictures],
    engine: &mut TextEngine,
    settings: &Headers,
) -> Result<(f32, Vec<f32>)> {
    let fixed_width = |cell: &crate::formats::docx_tables::Cell| {
        cell.paragraphs
            .clone()
            .filter_map(|index| pictures.get(index))
            .flat_map(|paragraph| &paragraph.floating)
            .map(|(_, image)| image)
            .filter(|image| {
                image.layout_in_cell && !matches!(image.horizontal.frame, AnchorFrame::Character)
            })
            .map(fixed_cell_image_width)
            .fold(0., f32::max)
    };
    fit_geometry(
        table,
        available,
        fixed_width,
        |index, no_wrap, rotated_cell| {
            let paragraph = &paragraphs[index];
            let spans = rich[index].as_slice();
            let expanded = pictures
                .get(index)
                .map(|pictures| &pictures.inline)
                .filter(|pictures| !pictures.is_empty())
                .map(|pictures| paragraph_with_pictures(paragraph, spans, pictures));
            let (paragraph, spans) = expanded
                .as_ref()
                .map_or((paragraph, spans), |(paragraph, spans)| {
                    (paragraph, spans.as_slice())
                });
            let style = &paragraph.style;
            let character_grid = settings
                .character_grid
                .filter(|_| !paragraph.format.ignore_document_grid);
            if !style.size.is_finite() || !(0.1..=1000.).contains(&style.size) {
                return Err("文書の文字サイズが不正です".into());
            }
            let indent = paragraph.format.indent.points(style.size);
            let character_images = pictures
                .get(index)
                .into_iter()
                .flat_map(|pictures| &pictures.floating)
                .filter(|(_, image)| {
                    image.layout_in_cell && matches!(image.horizontal.frame, AnchorFrame::Character)
                })
                .map(|(position, image)| (*position, image))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut measuring_paragraph;
            let paragraph = if character_images.is_empty() {
                paragraph
            } else {
                measuring_paragraph = paragraph.clone();
                measuring_paragraph.format.alignment = ParagraphAlignment::Left;
                &measuring_paragraph
            };
            let measure = |range: std::ops::Range<usize>| -> Result<f32> {
                let text = &paragraph.text[range.clone()];
                let full_paragraph = range.start == 0 && range.end == paragraph.text.len();
                let sliced;
                let spans = if full_paragraph {
                    spans
                } else {
                    sliced = crate::layout::word_text::slice_with_ruby(
                        spans,
                        &paragraph.text,
                        range.clone(),
                    );
                    &sliced
                };
                let (_, lines) = shape_segment(
                    engine,
                    text,
                    spans,
                    paragraph,
                    0.,
                    100_000.,
                    false,
                    (
                        settings.tab_interval,
                        None,
                        character_grid,
                        !settings.keep_soft_break_ragged,
                        full_paragraph,
                    ),
                )?;
                Ok(lines
                    .iter()
                    .map(|line| {
                        line.anchors
                            .iter()
                            .filter_map(|(offset, x)| {
                                let image = character_images.get(&(range.start + offset))?;
                                let width = image.image.bounds()[0];
                                let left = headers::place_axis(
                                    image.horizontal,
                                    0.,
                                    0.,
                                    0.,
                                    [x - indent.left, 0.],
                                    width,
                                    true,
                                );
                                Some(left + width)
                            })
                            .fold(line.width, f32::max)
                    })
                    .fold(0., f32::max))
            };
            if let Some(cell) = rotated_cell
                && pictures.get(index).is_none_or(|p| {
                    p.floating.iter().all(|(_, image)| {
                        !image.layout_in_cell
                            || !floating_follows_cell_text(image)
                            || (cell.text_direction == CellTextDirection::Vertical
                                && vertical_cell_image_offsets(image).is_some())
                    })
                })
            {
                let grid_pitch = settings.grid_line_pitch.filter(|_| {
                    settings.grid_in_table_cells
                        && !paragraph.format.ignore_document_grid
                        && !matches!(paragraph.format.line, Some(ParagraphLineSpacing::Exact(_)))
                });
                let (_, lines) = engine.in_word_text_direction(
                    cell.text_direction == CellTextDirection::Vertical,
                    |engine| {
                        shape_segment(
                            engine,
                            &paragraph.text,
                            spans,
                            paragraph,
                            0.,
                            100_000.,
                            false,
                            (
                                settings.tab_interval,
                                grid_pitch,
                                character_grid,
                                !settings.keep_soft_break_ragged,
                                true,
                            ),
                        )
                    },
                )?;
                let spacing_after = |paragraph: &Paragraph| {
                    paragraph.format.after_points(
                        paragraph.style.size,
                        if paragraph.text.is_empty() {
                            0.
                        } else {
                            paragraph.style.size * 0.35
                        },
                        settings.fixed_auto_spacing,
                    )
                };
                let before = paragraph
                    .format
                    .before_points(style.size, settings.fixed_auto_spacing);
                let gap = if index > cell.paragraphs.start {
                    let previous = &paragraphs[index - 1];
                    let previous_after = spacing_after(previous);
                    let discount = if settings.allow_same_style_spacing_in_tables {
                        0.
                    } else {
                        contextual_spacing_discount(
                            &previous.format,
                            &paragraph.format,
                            previous_after,
                            before,
                        )
                    };
                    (before.max(previous_after) - discount).max(0.)
                } else {
                    before
                };
                let after = if index + 1 == cell.paragraphs.end {
                    spacing_after(paragraph)
                } else {
                    0.
                };
                let image_extent = if cell.text_direction == CellTextDirection::Vertical {
                    lines
                        .iter()
                        .flat_map(|line| {
                            line.anchors.iter().filter_map(|(offset, _)| {
                                let image = character_images.get(offset)?;
                                let [_, block] = vertical_cell_image_offsets(image)?;
                                let reference = if matches!(image.vertical.frame, AnchorFrame::Line)
                                {
                                    line.top
                                } else {
                                    0.
                                };
                                Some(reference + block + image.image.bounds()[0])
                            })
                        })
                        .fold(0., f32::max)
                } else {
                    0.
                };
                let width = lines
                    .iter()
                    .map(|line| line.height)
                    .sum::<f32>()
                    .max(grid_line_height(
                        paragraph.format.line_height(style.size),
                        grid_pitch,
                    ))
                    .max(image_extent)
                    + gap
                    + after;
                return Ok([width; 2]);
            }
            let padding = indent.left.max(0.) + indent.right.max(0.) + indent.first_line.max(0.);
            intrinsic_widths(
                &paragraph.text,
                &paragraph.format,
                no_wrap,
                padding,
                spans.iter().filter_map(|span| {
                    Some(span.range.start..span.range.start + span.ruby.as_ref()?.base_bytes)
                }),
                measure,
            )
        },
    )
}

pub(super) fn intrinsic_widths(
    text: &str,
    format: &ParagraphFormat,
    no_wrap: bool,
    padding: f32,
    unbreakable: impl IntoIterator<Item = std::ops::Range<usize>>,
    mut measure: impl FnMut(std::ops::Range<usize>) -> Result<f32>,
) -> Result<[f32; 2]> {
    let full = measure(0..text.len())?;
    let mut minimum = 0_f32;
    if no_wrap {
        minimum = full;
    } else {
        use unicode_segmentation::UnicodeSegmentation;
        let boundaries: Vec<_> = text
            .grapheme_indices(true)
            .map(|(offset, _)| offset)
            .chain(std::iter::once(text.len()))
            .collect();
        let mut start = 0;
        let mut ends: Vec<_> = unicode_linebreak::linebreaks(text)
            .filter_map(|(end, kind)| {
                boundaries
                    .binary_search(&end)
                    .ok()
                    .map(|_| (end, kind == unicode_linebreak::BreakOpportunity::Mandatory))
            })
            .collect();
        let relax_kinsoku = format.kinsoku == Some(false);
        let break_latin_words = format.word_wrap == Some(false);
        if relax_kinsoku || break_latin_words {
            let mut previous = None;
            for (offset, cluster) in text.grapheme_indices(true) {
                let current = cluster.chars().next().unwrap();
                if previous.is_some_and(|before| {
                    crate::layout::word_text::allows_extra_word_break(
                        before,
                        current,
                        relax_kinsoku,
                        break_latin_words,
                    )
                }) {
                    ends.push((offset, false));
                }
                previous = Some(current);
            }
            ends.sort_unstable_by_key(|&(end, mandatory)| (end, !mandatory));
            ends.dedup_by_key(|(end, _)| *end);
        }
        let mut unbreakable = unbreakable.into_iter().peekable();
        let mut ruby_end = 0;
        for (end, mandatory) in ends {
            while unbreakable.peek().is_some_and(|range| range.end <= end) {
                ruby_end = unbreakable.next().unwrap().end;
            }
            if !mandatory && unbreakable.peek().is_some_and(|range| range.start < end) {
                continue;
            }
            let segment = text[start..end].trim_end();
            let trimmed = (start + segment.len()).max(ruby_end);
            let measured_end = boundaries[boundaries.partition_point(|offset| *offset < trimmed)];
            if measured_end > start {
                minimum = minimum.max(measure(start..measured_end)?);
            }
            start = end;
        }
    }
    Ok([minimum + padding, full + padding])
}

#[test]
fn docx_compatibility_preserves_same_style_spacing_only_inside_tables() {
    use crate::formats::docx;

    let base = docx::write(&Document::new(crate::model::Kind::Document)).unwrap();
    let gap = |setting: &str| {
        let mut package = base.clone();
        package.parts.insert(
            "word/document.xml".into(),
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
                <w:p><w:pPr><w:spacing w:after="200"/><w:contextualSpacing/></w:pPr><w:r><w:t>A</w:t></w:r></w:p>
                <w:p><w:pPr><w:spacing w:before="240"/></w:pPr><w:r><w:t>B</w:t></w:r></w:p>
                <w:tbl><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc>
                    <w:p><w:pPr><w:spacing w:after="200"/><w:contextualSpacing/></w:pPr><w:r><w:t>C</w:t></w:r></w:p>
                    <w:p><w:pPr><w:spacing w:before="240"/></w:pPr><w:r><w:t>D</w:t></w:r></w:p>
                </w:tc></w:tr></w:tbl>
                </w:body></w:document>"#.to_vec(),
        );
        package.parts.insert(
            "word/settings.xml".into(),
            format!(
                r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:compat>{setting}</w:compat></w:settings>"#
            )
            .into_bytes(),
        );
        let document = docx::read(package).unwrap();
        let pages = crate::layout::pages(&document, &mut TextEngine::default()).unwrap();
        let y = |letter| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == letter => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        };
        [y("B") - y("A"), y("D") - y("C")]
    };
    let default = gap("");
    let off = gap(r#"<w:allowSpaceOfSameStyleInTable w:val="0"/>"#);
    let on = gap("<w:allowSpaceOfSameStyleInTable/>");
    assert_eq!(off, default);
    assert_eq!(on[0], default[0]);
    assert!((on[1] - default[1] - 10.).abs() < 0.01);
}

#[test]
fn intrinsic_minimum_measures_ruby_on_both_sides_of_a_manual_line_break() {
    let text = "東京\n大阪";
    let mut measured = Vec::new();
    let widths = intrinsic_widths(
        text,
        &ParagraphFormat::default(),
        false,
        0.,
        std::iter::once(0..text.len()),
        |range| {
            let fragment = &text[range];
            measured.push(fragment);
            Ok(fragment.chars().count() as f32)
        },
    )
    .unwrap();
    assert_eq!(measured, [text, "東京", "大阪"]);
    assert_eq!(widths, [2., 5.]);
}

#[test]
fn intrinsic_minimum_does_not_split_a_combining_mark_from_space() {
    use unicode_segmentation::UnicodeSegmentation;

    let text = "甲 \u{3099}東京";
    let base_start = "甲 \u{3099}".len();
    let widths = intrinsic_widths(
        text,
        &ParagraphFormat::default(),
        false,
        0.,
        std::iter::once(base_start..text.len()),
        |range| {
            assert!(crate::formats::word_selection::ruby_range_is_whole(
                text, &range
            ));
            Ok(text[range].graphemes(true).count() as f32)
        },
    )
    .unwrap();
    assert_eq!(widths, [2., 4.]);
}

#[test]
fn intrinsic_minimum_respects_word_wrap_and_kinsoku() {
    use unicode_segmentation::UnicodeSegmentation;
    let text = "A\u{301}BC 漢字､漢";
    let mut format = ParagraphFormat::default();
    let widths = |format: &ParagraphFormat, no_wrap| {
        intrinsic_widths(text, format, no_wrap, 0., [], |range| {
            assert!(
                text.grapheme_indices(true)
                    .any(|(offset, _)| offset == range.start)
            );
            assert!(
                range.end == text.len()
                    || text
                        .grapheme_indices(true)
                        .any(|(offset, _)| offset == range.end)
            );
            Ok(text[range].graphemes(true).count() as f32)
        })
        .unwrap()
    };
    assert_eq!(widths(&format, false), [3., 8.]);
    format.word_wrap = Some(false);
    assert_eq!(widths(&format, false), [2., 8.]);
    format.kinsoku = Some(false);
    assert_eq!(widths(&format, false), [1., 8.]);
    assert_eq!(widths(&format, true), [8., 8.]);
    let text = "東　 京";
    assert_eq!(
        intrinsic_widths(
            text,
            &format,
            false,
            0.,
            std::iter::once(0.."東　".len()),
            |range| { Ok(text[range].chars().count() as f32) }
        )
        .unwrap(),
        [2., 4.]
    );
    assert_eq!(
        intrinsic_widths(
            "東京都",
            &format,
            false,
            0.,
            std::iter::once(0.."東京".len()),
            |range| { Ok("東京都"[range].chars().count() as f32) }
        )
        .unwrap(),
        [2., 3.]
    );
}

pub(super) fn fit_geometry(
    table: &Table,
    available: f32,
    mut fixed_width: impl FnMut(&crate::formats::docx_tables::Cell) -> f32,
    mut measure: impl FnMut(usize, bool, Option<&crate::formats::docx_tables::Cell>) -> Result<[f32; 2]>,
) -> Result<(f32, Vec<f32>)> {
    let (grid_width, grid) = table.column_widths(available)?;
    let limit = if table.width.is_some() {
        grid_width
    } else {
        available
    };
    if !limit.is_finite() || limit < 1. {
        return Err("自動調整する表の幅が不正です".into());
    }
    let mut constraints = std::collections::BTreeMap::<(usize, usize), [f32; 2]>::new();
    let mut insets = std::collections::BTreeMap::<(usize, usize), f32>::new();
    // Omitted columns have no cell text to measure. Their preferred width
    // constrains the entire gap, including when the grid is already populated.
    for row in &table.rows {
        let gaps = [(row.cells[0].column, 0), (row.grid_after, grid.len() - row.grid_after)];
        for (key, hint) in gaps.into_iter().zip(row.omitted_widths) {
            if let Some((width, pct)) = hint {
                let preferred = if pct { width * limit } else { width };
                let constraint = constraints.entry(key).or_default();
                constraint[1] = constraint[1].max(preferred);
            }
        }
    }
    for cell in table.rows.iter().flat_map(|row| &row.cells) {
        let inset = cell.margins[1] + cell.margins[3] + cell.side_spacing;
        let floor = insets.entry((cell.span, cell.column)).or_default();
        *floor = floor.max(1. + inset);
        if cell.continuation {
            continue;
        }
        let mut minimum = 0_f32;
        let mut desired = 0_f32;
        let rotated = cell.text_direction.rotation().is_some();
        let no_wrap = cell.no_wrap && cell.preferred_width.is_none_or(|(_, pct)| pct);
        for index in cell.paragraphs.clone() {
            let [min, max] = measure(index, no_wrap, rotated.then_some(cell))?;
            if rotated {
                minimum += min;
                desired += max;
            } else {
                minimum = minimum.max(min);
                desired = desired.max(max);
            }
        }
        let floor = fixed_width(cell).max(1.);
        minimum = minimum.max(floor) + inset;
        desired = desired.max(floor) + inset;
        if let Some((width, pct)) = cell.preferred_width {
            let preferred = if pct { width * limit } else { width };
            desired = desired.max(preferred);
            if cell.no_wrap && !pct {
                minimum = minimum.max(preferred);
            }
        }
        let hint = constraints.entry((cell.span, cell.column)).or_default();
        hint[0] = hint[0].max(minimum);
        hint[1] = hint[1].max(desired.max(minimum));
    }
    let grow = |widths: &mut [f32], preferred: f32| {
        let extra = (preferred - widths.iter().sum::<f32>()).max(0.) / widths.len() as f32;
        for width in widths {
            *width += extra;
        }
    };
    let mut floors = vec![1.; grid.len()];
    for ((span, start), floor) in insets {
        grow(&mut floors[start..start + span], floor);
    }
    let mut minimums = floors.clone();
    let mut desired = minimums.clone();
    for ((span, start), [minimum, wanted]) in constraints {
        grow(&mut minimums[start..start + span], minimum);
        grow(&mut desired[start..start + span], wanted);
    }
    for (wanted, &minimum) in desired.iter_mut().zip(&minimums) {
        *wanted = wanted.max(minimum);
    }
    let min_sum = minimums.iter().sum::<f32>();
    let floor_sum = floors.iter().sum::<f32>();
    let desired_sum = desired.iter().sum::<f32>();
    let width = if table.width.is_some() {
        limit
    } else {
        desired_sum.min(limit)
    };
    let mut edges = vec![0.];
    for (((minimum, wanted), weight), floor) in
        minimums.into_iter().zip(desired).zip(grid).zip(floors)
    {
        let column = if width < floor_sum {
            width * floor / floor_sum
        } else if width < min_sum {
            floor + (minimum - floor) * (width - floor_sum) / (min_sum - floor_sum)
        } else if width < desired_sum {
            minimum + (wanted - minimum) * (width - min_sum) / (desired_sum - min_sum)
        } else {
            wanted + (width - desired_sum) * weight / grid_width
        };
        edges.push(edges.last().unwrap() + column);
    }
    Ok((width, edges))
}

pub(super) fn cell_widths(
    cell: &crate::formats::docx_tables::Cell,
    edges: &[f32],
) -> Result<(f32, f32)> {
    let width = edges[cell.column + cell.span] - edges[cell.column] - cell.side_spacing;
    let inner = width - cell.margins[3] - cell.margins[1];
    if inner < 1. - EPSILON {
        return Err("表セルの余白がセル幅を超えています".into());
    }
    Ok((width, inner.max(1.)))
}

#[allow(clippy::too_many_arguments)]
fn table_blocks(
    table: &Table,
    left: f32,
    available: f32,
    body: Option<f32>,
    header_rows: usize,
    following_in_section: bool,
    geometry: Option<(f32, Vec<f32>)>,
    engine: &mut TextEngine,
    inside_left: Option<bool>,
    mut cell_decoration: impl FnMut(usize, [f32; 2], [f32; 4], f32) -> [Vec<Draw>; 2],
    mut cell_content: impl FnMut(
        &mut TextEngine,
        &crate::formats::docx_tables::Cell,
        f32,
        f32,
        f32,
        f32,
    ) -> Result<CellContent>,
) -> Result<Vec<Block>> {
    let (width, edges) = match geometry {
        Some(geometry) => geometry,
        None => table_geometry(table, available)?,
    };
    let origin = left
        + table.indent
        + match table.align.as_str() {
            "center" => (available - width) / 2.,
            "right" => available - width,
            _ => 0.,
        };
    let mut heights = Vec::new();
    let mut contents = Vec::new();
    let mut required_heights = Vec::new();
    let mut keep_after_row = vec![false; table.rows.len()];
    for (ri, row) in table.rows.iter().enumerate() {
        let mut content = Vec::new();
        let mut required = Vec::new();
        let mut height = row.height;
        if row.exact {
            // Word includes the row's largest bottom cell margin in fixed heights.
            height += row
                .cells
                .iter()
                .map(|cell| cell.margins[2])
                .fold(0., f32::max);
        }
        for cell in &row.cells {
            if cell.continuation {
                content.push(CellContent::default());
                required.push(0.);
                continue;
            }
            let [top, _, bottom, left_pad] = cell.margins;
            let (cell_width, inner) = cell_widths(cell, &edges)?;
            let laid_out = cell_content(
                engine,
                cell,
                origin + edges[cell.column] + cell.side_spacing / 2. + left_pad,
                inner,
                cell_width,
                0.,
            )?;
            let natural_height = if cell.text_direction.rotation().is_some()
                && laid_out
                    .floating
                    .iter()
                    .all(|anchor| anchor.can_rotate_with_cell(cell.text_direction))
                && (!row.exact || cell.row_span > 1)
            {
                let limit = (body.unwrap_or(available) - top - bottom - row.spacing).max(0.1);
                let unwrapped = engine.in_word_text_direction(
                    cell.text_direction == CellTextDirection::Vertical,
                    |engine| cell_content(engine, cell, 0., UNWRAPPED_CELL_WIDTH, cell_width, 0.),
                )?;
                let image_extent = if cell.text_direction == CellTextDirection::Vertical
                    && unwrapped
                        .floating
                        .iter()
                        .any(|anchor| anchor.vertical_cell_offsets().is_some())
                {
                    let probe = engine.in_word_text_direction(true, |engine| {
                        cell_content(engine, cell, 0., limit.max(inner), cell_width, 0.)
                    })?;
                    probe
                        .floating
                        .iter()
                        .filter_map(|anchor| {
                            let [inline, _] = anchor.vertical_cell_offsets()?;
                            Some(
                                anchor.character_x + inline + anchor.image.image.bounds()[1]
                                    - bottom,
                            )
                        })
                        .fold(0., f32::max)
                } else {
                    0.
                };
                unwrapped
                    .measured_width
                    .max(laid_out.height.min(inner))
                    .max(image_extent)
                    .min(limit)
            } else {
                laid_out.height
            };
            let image_height = laid_out
                .floating
                .iter()
                .map(CellFloating::minimum_bottom)
                .fold(0., f32::max);
            // Image coordinates include the cell margins, unlike content height.
            let natural_height = natural_height.max(image_height - top - bottom);
            let y = top + natural_height;
            if !row.exact && cell.row_span == 1 {
                height = height.max(y + bottom + row.spacing);
            }
            if laid_out.keep_next_row {
                // A vertically merged cell ends at the bottom of its span.
                keep_after_row[ri + cell.row_span - 1] = true;
            }
            content.push(laid_out);
            required.push(natural_height);
        }
        heights.push(height.max(0.1));
        contents.push(content);
        required_heights.push(required);
    }
    // A spanning cell constrains the sum of its rows, not each individual row.
    // Grow the last non-exact row; all-exact spans intentionally clip their text.
    for (ri, row) in table.rows.iter().enumerate() {
        for (ci, cell) in row.cells.iter().enumerate().filter(|(_, c)| c.row_span > 1) {
            let end = ri + cell.row_span;
            let needed = required_heights[ri][ci]
                + cell.margins[0]
                + cell.margins[2]
                + (row.spacing + table.rows[end - 1].spacing) / 2.;
            let current: f32 = heights[ri..end].iter().sum();
            if needed > current
                && let Some(grow) = (ri..end).rev().find(|i| !table.rows[*i].exact)
            {
                heights[grow] += needed - current;
            }
        }
    }
    let repeating = header_rows > 0 && header_rows < table.rows.len();
    let header_height: f32 = if repeating {
        heights[..header_rows].iter().sum()
    } else {
        0.
    };
    if repeating && body.is_some_and(|body| header_height >= body - EPSILON) {
        return Err("見出し行と本文行が1ページに収まらない表の行分割は未対応です".into());
    }
    let pad = table
        .rows
        .iter()
        .flat_map(|r| &r.cells)
        .flat_map(|c| c.borders.iter().flatten())
        .map(|b| b.width * 2.)
        .fold(0_f32, f32::max);
    let mut group_ends: Vec<usize> = (1..=table.rows.len()).collect();
    for (ri, row) in table.rows.iter().enumerate() {
        for cell in &row.cells {
            let end = ri + cell.row_span;
            if ri < header_rows && end > header_rows {
                return Err("見出し行と本文行をまたぐ縦結合は未対応です".into());
            }
            if cell.row_span > 1 {
                for target in &mut group_ends[ri..end] {
                    *target = (*target).max(end);
                }
            }
        }
    }
    let mut result: Vec<Block> = Vec::new();
    let mut group_start = 0;
    let mut group_end = 0;
    let mut group_page_break = false;
    let mut count = 0;
    let mut group_owners = Vec::new();
    let mut group_notes = Vec::new();
    let mut group_keep_lines = Vec::new();
    let mut row_top = 0.;
    let pattern_unit = 1.25_f32.max(width / 96.);
    for (ri, (row, content)) in table.rows.iter().zip(contents).enumerate() {
        let height = heights[ri];
        let page_break = content.iter().any(|cell| cell.page_break_before);
        let keeps_next = keep_after_row[ri] && (ri + 1 < table.rows.len() || following_in_section);
        if page_break && (ri < group_end || (repeating && ri > 0 && ri < header_rows)) {
            return Err(
                "表の改ページは縦結合や繰り返し見出しを分断しない行の先頭に指定してください".into(),
            );
        }
        if ri == group_end {
            group_start = ri;
            group_end = group_ends[ri];
            group_page_break = page_break;
            group_owners.clear();
            group_notes.clear();
            group_keep_lines.clear();
        }
        group_end = group_end.max(group_ends[ri]);
        let mut draws = Vec::new();
        let mut owners = Vec::new();
        let note_offset = if ri == group_start {
            0.
        } else {
            result.last().unwrap().height()
        };
        let band = |cell: &crate::formats::docx_tables::Cell| {
            let top = if cell.continuation {
                0.
            } else {
                row.spacing / 2.
            };
            let continues = table.rows.get(ri + 1).is_some_and(|next| {
                let i = next.cells.partition_point(|c| c.column < cell.column);
                next.cells
                    .get(i)
                    .is_some_and(|c| c.continuation && c.column == cell.column)
            });
            let bottom = if continues {
                height
            } else {
                height - row.spacing / 2.
            };
            let top = top.min(height);
            (top, bottom.max(top))
        };
        if let Some(fill) = row.spacing_fill {
            for cell in &row.cells {
                let (top, bottom) = band(cell);
                let left = origin + edges[cell.column];
                let right = origin + edges[cell.column + cell.span];
                let inset = cell.side_spacing / 2.;
                for (x, y, w, h) in [
                    (left, 0., right - left, top),
                    (left, bottom, right - left, height - bottom),
                    (left, top, inset, bottom - top),
                    (right - inset, top, inset, bottom - top),
                ] {
                    if w > 0. && h > 0. {
                        shade(
                            &mut draws,
                            [x, y, w, h],
                            [x - origin, row_top + y],
                            pattern_unit,
                            fill,
                        );
                    }
                }
            }
        }
        for (cell, mut content) in row.cells.iter().zip(content) {
            if cell.continuation {
                continue;
            }
            let end_row = ri + cell.row_span;
            let height: f32 = heights[ri..end_row].iter().sum();
            let top_gap = row.spacing / 2.;
            let bottom_gap = table.rows[end_row - 1].spacing / 2.;
            if height <= top_gap + bottom_gap {
                continue;
            }
            let x = origin + edges[cell.column] + cell.side_spacing / 2.;
            let w = edges[cell.column + cell.span] - edges[cell.column] - cell.side_spacing;
            let cell_height = height - top_gap - bottom_gap;
            if let Some(fill) = cell.fill {
                shade(
                    &mut draws,
                    [x, top_gap, w, cell_height],
                    [x - origin, row_top + top_gap],
                    pattern_unit,
                    fill,
                );
            }
            let inner_height = cell_height - cell.margins[0] - cell.margins[2];
            if let Some(rotation) = cell.text_direction.rotation()
                && inner_height > 0.
            {
                let (cell_width, inner_width) = cell_widths(cell, &edges)?;
                let mut rotated = engine.in_word_text_direction(
                    cell.text_direction == CellTextDirection::Vertical,
                    |engine| cell_content(engine, cell, 0., inner_height, cell_width, 0.),
                )?;
                if rotated
                    .floating
                    .iter()
                    .all(|anchor| anchor.can_rotate_with_cell(cell.text_direction))
                {
                    let left = x + cell.margins[3];
                    let bottom = cell_height - cell.margins[2];
                    let padding = match cell.vertical.as_str() {
                        "center" => (inner_width - rotated.height).max(0.) / 2.,
                        "bottom" => (inner_width - rotated.height).max(0.),
                        _ => 0.,
                    };
                    let mut clipped = vec![Draw::Clip {
                        x: left,
                        y: cell.margins[0],
                        w: inner_width,
                        h: inner_height,
                    }];
                    let mut lines = rotated.lines.iter().peekable();
                    let mut previous_bottom = cell.margins[0];
                    let left_to_right = cell.text_direction == CellTextDirection::Clockwise
                        && !rotated.lines.is_empty();
                    for (index, draw) in rotated.draws.into_iter().enumerate() {
                        let column_origin = if left_to_right {
                            // Reorder whole columns while retaining the direction
                            // of rotation within each column, including ruby.
                            while lines.peek().is_some_and(|line| line.range.end <= index) {
                                previous_bottom = lines.next().unwrap().bottom;
                            }
                            let (start, end) = match lines.peek() {
                                Some(line) if line.range.contains(&index) => {
                                    (line.top, line.bottom)
                                }
                                Some(line) => (previous_bottom, line.top),
                                None => (previous_bottom, cell.margins[0] + rotated.height),
                            };
                            left + padding + start + end - cell.margins[0]
                        } else {
                            left + inner_width - padding + cell.margins[0]
                        };
                        let point = |[u, v]: [f32; 2]| {
                            if rotation == 270. {
                                [left + padding + v - cell.margins[0], bottom - u]
                            } else {
                                [column_origin - v, cell.margins[0] + u]
                            }
                        };
                        clipped.push(engine.rotate_word_vertical_draw(
                            draw,
                            &point,
                            rotation,
                            cell.text_direction == CellTextDirection::Vertical,
                        )?);
                    }
                    clipped.push(Draw::EndClip);
                    rotated.draws = clipped;
                    rotated.lines = vec![TextLine {
                        range: 0..rotated.draws.len(),
                        top: cell.margins[0],
                        bottom: cell_height - cell.margins[2],
                    }];
                    rotated.height = inner_height;
                    rotated.reflow_on_alignment = false;
                    // Fixed images use physical cell coordinates. Text anchors use
                    // the inline and block axes of the shaped vertical columns.
                    rotated.floating.retain_mut(|anchor| {
                        let Some([inline, block]) = anchor.vertical_cell_offsets() else {
                            return false;
                        };
                        let visual_width = anchor.image.image.bounds()[0];
                        let left_offset = left + inner_width - padding + cell.margins[0]
                            - anchor.vertical_reference()[0]
                            - block
                            - visual_width
                            - x;
                        let top_offset = cell.margins[0] + anchor.character_x + inline;
                        anchor.image.horizontal = AxisAnchor {
                            frame: AnchorFrame::Page,
                            position: AnchorPosition::Offset(left_offset),
                        };
                        anchor.image.vertical = AxisAnchor {
                            frame: AnchorFrame::Page,
                            position: AnchorPosition::Offset(top_offset),
                        };
                        true
                    });
                    rotated.floating.extend(
                        content
                            .floating
                            .drain(..)
                            .filter(|anchor| !floating_follows_cell_text(&anchor.image)),
                    );
                    content = rotated;
                }
            }
            let spare = (inner_height - content.aligned_height(cell.margins)).max(0.);
            let scale = match cell.vertical.as_str() {
                "center" => 0.5,
                "bottom" => 1.,
                _ => 0.,
            };
            let mut alignment = spare * scale;
            if content.reflow_on_alignment && scale > 0. && inner_height > 0. {
                let (cell_width, inner) = cell_widths(cell, &edges)?;
                let mut reflow = |offset| {
                    cell_content(engine, cell, x + cell.margins[3], inner, cell_width, offset)
                };
                let mut low = 0.;
                let mut high = inner_height * scale;
                while high - low > 0.01 {
                    let offset = (low + high) / 2.;
                    if reflow(offset)?.aligned_height(cell.margins) + offset / scale
                        <= inner_height + EPSILON
                    {
                        low = offset;
                    } else {
                        high = offset;
                    }
                }
                alignment = low;
                content = reflow(alignment)?;
            }
            let shift = top_gap + alignment;
            let [mut behind, mut front] = cell_decoration(
                cell.paragraphs.start,
                [x + cell.margins[3], shift + cell.margins[0]],
                [x, top_gap, w, cell_height],
                row_top,
            );
            content.floating.sort_by_key(|anchor| anchor.image.layer);
            for anchor in content.floating {
                let mut reference = anchor.vertical_reference();
                let image = anchor.image;
                let [visual_width, visual_height] = image.image.bounds();
                let horizontal = headers::place_axis(
                    image.horizontal,
                    w,
                    0.,
                    0.,
                    [anchor.character_x - x, 0.],
                    visual_width,
                    inside_left.unwrap_or(true),
                );
                reference[0] += alignment;
                let vertical = headers::place_axis(
                    image.vertical,
                    cell_height,
                    0.,
                    0.,
                    reference,
                    visual_height,
                    true,
                );
                let draw = Draw::Image {
                    x: x + horizontal + (visual_width - image.image.width) / 2.,
                    y: top_gap + vertical + (visual_height - image.image.height) / 2.,
                    w: image.image.width,
                    h: image.image.height,
                    rotation: image.image.rotation,
                    image: image.image.image,
                };
                if image.behind {
                    behind.push(draw)
                } else {
                    front.push(draw)
                }
            }
            draws.push(Draw::Clip {
                x,
                y: top_gap,
                w,
                h: cell_height,
            });
            if let Some(border) = &cell.diagonals[0] {
                rule(&mut draws, border, x, top_gap, x + w, height - bottom_gap);
            }
            if let Some(border) = &cell.diagonals[1] {
                rule(&mut draws, border, x + w, top_gap, x, height - bottom_gap);
            }
            draws.extend(behind);
            let text_begin = draws.len();
            draws.extend(
                content
                    .draws
                    .into_iter()
                    .map(|d| transform_draw(d, 1., 0., shift)),
            );
            owners.resize(draws.len(), None);
            for line in content.lines {
                let bounds = (
                    (line.top + shift).clamp(top_gap, height - bottom_gap),
                    (line.bottom + shift).clamp(top_gap, height - bottom_gap),
                );
                owners[text_begin + line.range.start..text_begin + line.range.end]
                    .fill(Some(bounds));
            }
            group_notes.extend(content.notes.into_iter().filter_map(|mut note| {
                note.top = (note.top + shift).clamp(top_gap, height - bottom_gap) + note_offset;
                note.bottom =
                    (note.bottom + shift).clamp(top_gap, height - bottom_gap) + note_offset;
                (note.bottom > note.top).then_some(note)
            }));
            group_keep_lines.extend(content.keep_lines.into_iter().map(|(start, end)| {
                (
                    (start + shift).clamp(top_gap, height - bottom_gap) + note_offset,
                    (end + shift).clamp(top_gap, height - bottom_gap) + note_offset,
                )
            }));
            draws.extend(front);
            draws.push(Draw::EndClip);
            let adjacent = |current: usize, other: Option<usize>| {
                other
                    .and_then(|index| table.rows.get(index))
                    .filter(|row| table.rows[current].spacing == 0. && row.spacing == 0.)
            };
            let bottom = if cell.row_span > 1 {
                table.rows[end_row - 1]
                    .cells
                    .iter()
                    .find(|c| c.column == cell.column && c.span == cell.span)
                    .and_then(|c| c.borders[2].as_ref())
            } else {
                cell.borders[2].as_ref()
            };
            horizontal_border(
                &mut draws,
                cell,
                cell.borders[0].as_ref(),
                adjacent(ri, ri.checked_sub(1)),
                true,
                top_gap,
                (origin, &edges),
            );
            horizontal_border(
                &mut draws,
                cell,
                bottom,
                adjacent(end_row - 1, Some(end_row)),
                false,
                height - bottom_gap,
                (origin, &edges),
            );
        }
        // Draw after the fills so the next cell cannot cover a shared stroke.
        for (ci, cell) in row.cells.iter().enumerate() {
            let inset = cell.side_spacing / 2.;
            let (top, bottom) = band(cell);
            if bottom <= top {
                continue;
            }
            if (ci == 0 || row.spacing > 0. || inset > 0. || row.cells[ci - 1].side_spacing > 0.)
                && let Some(border) = &cell.borders[3]
            {
                let x = origin + edges[cell.column] + inset;
                rule(&mut draws, border, x, top, x, bottom);
            }
            let own = cell.borders[1].as_ref();
            let border = if row.spacing == 0.
                && inset == 0.
                && row
                    .cells
                    .get(ci + 1)
                    .is_none_or(|next| next.side_spacing == 0.)
            {
                let other = row
                    .cells
                    .get(ci + 1)
                    .and_then(|next| next.borders[3].as_ref());
                competing_border(own, other)
            } else {
                own
            };
            if let Some(border) = border {
                let x = origin + edges[cell.column + cell.span] - inset;
                rule(&mut draws, border, x, top, x, bottom);
            }
        }
        if row.spacing > 0. {
            for (i, (x, y, x2, y2)) in [
                (origin, 0., origin + width, 0.),
                (origin + width, 0., origin + width, height),
                (origin, height, origin + width, height),
                (origin, 0., origin, height),
            ]
            .into_iter()
            .enumerate()
            {
                if (matches!(i, 1 | 3) || i == 0 && ri == 0 || i == 2 && ri + 1 == table.rows.len())
                    && let Some(border) = &row.outer_borders[i]
                {
                    rule(&mut draws, border, x, y, x2, y2);
                }
            }
        }
        owners.resize(draws.len(), None);
        row_top += height;
        if ri != group_start {
            let block = result.last_mut().unwrap();
            let offset = block.height();
            group_owners.extend(
                owners
                    .into_iter()
                    .map(|owner| owner.map(|(a, b)| (a + offset, b + offset))),
            );
            block
                .draws
                .extend(draws.into_iter().map(|d| transform_draw(d, 1., 0., offset)));
            block.lines[0].height += height;
            block.lines[0].ink_height += height;
            block.lines[0].range.end = block.draws.len();
        } else {
            group_owners.extend(owners);
            result.push(Block::fixed_line(draws, height));
        }
        if ri + 1 == group_end {
            let capacity = body.unwrap_or(f32::INFINITY)
                - if repeating && group_start >= header_rows {
                    header_height
                } else {
                    0.
                };
            let mut added = 1;
            let first_block = result.len() - 1;
            let single = group_end == group_start + 1;
            let row = &table.rows[group_start];
            let split_normal = body.is_some()
                && single
                && !row.exact
                && !row.cant_split
                && (!repeating || group_start >= header_rows);
            if result.last().unwrap().height() > capacity + EPSILON || split_normal {
                let block = result.pop().unwrap();
                let mut pieces = fragments::split(
                    block,
                    &heights[group_start..group_end],
                    &table.rows[group_start..group_end],
                    (&group_owners, &group_notes, &group_keep_lines),
                    capacity,
                    (origin - pad, width + pad * 2.),
                )?;
                if single && row.cant_split && heights[group_start] > capacity + EPSILON {
                    pieces[0].keep_height = capacity;
                }
                added = pieces.len();
                result.extend(pieces);
            } else {
                result
                    .last_mut()
                    .unwrap()
                    .notes
                    .extend(group_notes.drain(..).map(|note| (0, note.note)));
            }
            if group_end <= header_rows {
                count += added;
            }
            if group_page_break {
                result[first_block].break_before = BreakBefore::Paragraph;
            }
            let follows_keep = first_block > 0 && result[first_block - 1].rules.keep_next;
            if keeps_next || follows_keep {
                for block in &mut result[first_block..] {
                    block.rules.keep_next = true;
                }
                result.last_mut().unwrap().rules.keep_next = keeps_next;
            }
        }
    }
    if count > 0 && count < result.len() {
        let mut header = RepeatedHeader {
            draws: Vec::new(),
            facing_draws: None,
            height: 0.,
        };
        for block in result.iter_mut().take(count) {
            header.draws.extend(
                block
                    .draws
                    .iter()
                    .filter(|draw| !matches!(draw, Draw::OutlineHeading { .. }))
                    .cloned()
                    .map(|d| transform_draw(d, 1., 0., header.height)),
            );
            header.height += block.height();
            block.rules.keep_next = true;
        }
        let header = std::sync::Arc::new(header);
        for block in result.iter_mut().skip(count) {
            if body.is_some_and(|body| header.height + block.height() > body + EPSILON) {
                return Err("見出し行と本文行が1ページに収まらない表の行分割は未対応です".into());
            }
            block.repeat_header = Some(header.clone());
        }
        result[0].keep_height = header.height
            + if result[count].break_before == BreakBefore::Paragraph {
                0.
            } else {
                result[count].height().max(result[count].keep_height)
            };
    }
    Ok(result)
}

pub(super) fn furniture_table(
    table: &Table,
    width: f32,
    geometry: Option<(f32, Vec<f32>)>,
    engine: &mut TextEngine,
    inside_left: Option<bool>,
    cell_decoration: impl FnMut(usize, [f32; 2], [f32; 4], f32) -> [Vec<Draw>; 2],
    mut cell_content: impl FnMut(
        &mut TextEngine,
        &crate::formats::docx_tables::Cell,
        f32,
        f32,
    ) -> Result<(
        Vec<Draw>,
        f32,
        bool,
        f32,
        Vec<TextLine>,
        Vec<CellFloating>,
    )>,
) -> Result<(Vec<Draw>, f32)> {
    let blocks = table_blocks(
        table,
        0.,
        width,
        None,
        0,
        false,
        geometry,
        engine,
        inside_left,
        cell_decoration,
        |engine, cell, x, inner, _, offset| {
            let (draws, height, reflow_on_alignment, measured_width, mut lines, mut floating) =
                cell_content(engine, cell, inner, offset)?;
            for anchor in &mut floating {
                anchor.character_x += x;
                anchor.paragraph[0] += cell.margins[0];
                anchor.line[0] += cell.margins[0];
            }
            for line in &mut lines {
                line.top += cell.margins[0];
                line.bottom += cell.margins[0];
            }
            let draws = draws
                .into_iter()
                .map(|draw| transform_draw(draw, 1., x, cell.margins[0]))
                .collect();
            Ok(CellContent {
                draws,
                height,
                lines,
                reflow_on_alignment,
                floating,
                measured_width,
                notes: Vec::new(),
                keep_lines: Vec::new(),
                page_break_before: false,
                keep_next_row: false,
            })
        },
    )?;
    let mut draws = Vec::new();
    let mut y = 0.;
    for block in blocks {
        let height = block.height();
        draws.extend(
            block
                .draws
                .into_iter()
                .map(|draw| transform_draw(draw, 1., 0., y)),
        );
        y += height;
    }
    Ok((draws, y))
}
