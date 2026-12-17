use crate::model::{
    PartialPageBreak, PrintRegion, PrintSettings, Sheet, address, column_heading, parse_address,
    range, repeat_columns, repeat_range,
};

type GridLine = [[f32; 2]; 2];

pub(super) fn draw_grid_line(
    frame: &mut super::canvas::Frame,
    [[x1, y1], [x2, y2]]: GridLine,
    ink: &super::image::Handle,
    dashed: bool,
) {
    use iced::{Point, Rectangle, Size};

    // Match the spreadsheet imagery layer so the guide stays above the cells.
    let horizontal = y1 == y2;
    let (fixed, mut start, end) = if horizontal {
        (y1, x1.min(x2), x1.max(x2))
    } else {
        (x1, y1.min(y2), y1.max(y2))
    };
    while start < end {
        let length = if dashed {
            (end - start).min(5.)
        } else {
            end - start
        };
        let (position, size) = if horizontal {
            (Point::new(start, fixed - 1.), Size::new(length, 2.))
        } else {
            (Point::new(fixed - 1., start), Size::new(2., length))
        };
        frame.draw_image(Rectangle::new(position, size), ink);
        start = if dashed { start + 9. } else { end };
    }
}

pub(super) fn normalize_reference_input(value: &str) -> std::borrow::Cow<'_, str> {
    let value: std::borrow::Cow<'_, str> = if value.is_ascii() {
        value.into()
    } else {
        value
            .chars()
            .map(|character| match character {
                '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' | '：' | '＄' | '，' => {
                    char::from_u32(character as u32 - 0xfee0).unwrap()
                }
                '、' => ',',
                '　' => ' ',
                _ => character,
            })
            .collect::<String>()
            .into()
    };
    if value.contains(':') && value.split(':').any(|part| part.trim() != part) {
        return value
            .split(':')
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(":")
            .into();
    }
    value
}

/// Convert a local reference to the axis used by the print title field.
/// Keep the file parser strict: these shorthands only apply to user input.
pub(super) fn title_reference(
    input: &str,
    columns: bool,
    limits: (u32, u32),
) -> Option<String> {
    let normalized = normalize_reference_input(input);
    let text = normalized.trim();
    let axis = if columns { repeat_columns } else { repeat_range };
    let explicit = if text.contains(':') {
        text.to_owned()
    } else {
        format!("{text}:{text}")
    };
    if axis(&explicit).is_some() {
        return Some(explicit);
    }
    let cell = |address: &str| {
        let name = address.strip_prefix('$').unwrap_or(address);
        let split = name.find(|c: char| !c.is_ascii_alphabetic())?;
        let row = &name[split..];
        let row = row.strip_prefix('$').unwrap_or(row);
        if split == 0 || row.is_empty() || !row.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (r, c) = parse_address(address)?;
        (r <= limits.0 && c <= limits.1).then_some(if columns { c } else { r })
    };
    let (a, b) = text.split_once(':').unwrap_or((text, text));
    let (a, b) = (cell(a)?, cell(b)?);
    Some(crate::model::print_title_text([(a.min(b), a.max(b))], columns))
}

pub(super) struct PageGuideLabel {
    pub index: usize,
    pub number: i64,
    pub center: [f32; 2],
    pub width: f32,
}

impl PageGuideLabel {
    pub fn bounds(&self) -> iced::Rectangle {
        iced::Rectangle {
            x: self.center[0] - self.width / 2.,
            y: self.center[1] - crate::ui_abi::GRID_PAGE_LABEL_HEIGHT / 2.,
            width: self.width,
            height: crate::ui_abi::GRID_PAGE_LABEL_HEIGHT,
        }
    }
}
fn extent(axis: &[(u32, f32, f32)], first: u32, last: u32) -> Option<[f32; 2]> {
    let start = axis.partition_point(|&(index, _, _)| index < first);
    let end = axis.partition_point(|&(index, _, _)| index <= last);
    let mut visible = axis.get(start..end)?.iter();
    let &(_, start, length) = visible.next()?;
    Some(visible.fold(
        [start, start + length],
        |[low, high], &(_, start, length)| [low.min(start), high.max(start + length)],
    ))
}

pub(super) fn area_lines(
    sheet: &Sheet,
    areas: &[PrintRegion],
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    right_to_left: bool,
) -> Vec<GridLine> {
    let in_view = |axis: &[(u32, f32, f32)], index: u32, column, start: bool| {
        // Frozen panes can leave off-screen cells between visible entries.
        // An edge may cross that gap only if every intervening cell is hidden.
        let cut = axis.partition_point(|&(cell, _, _)| cell < index || !start && cell == index);
        if start {
            axis.get(cut)
                .is_some_and(|&(cell, _, _)| gap_hidden(sheet, column, index..cell))
        } else {
            cut.checked_sub(1)
                .and_then(|previous| axis.get(previous))
                .is_some_and(|&(cell, _, _)| gap_hidden(sheet, column, cell + 1..index + 1))
        }
    };
    let mut lines = Vec::new();
    for &area in areas {
        let (r1, c1, r2, c2) = area.bounds((1_048_576, 16_384));
        let (Some([top, bottom]), Some([left, right])) =
            (extent(rows, r1, r2), extent(columns, c1, c2))
        else {
            continue;
        };
        if !matches!(area, PrintRegion::Columns(..)) {
            for (index, y, start) in [(r1, top, true), (r2, bottom, false)] {
                if in_view(rows, index, false, start) {
                    lines.push([[left, y], [right, y]]);
                }
            }
        }
        if !matches!(area, PrintRegion::Rows(..)) {
            let [first, last] = if right_to_left {
                [right, left]
            } else {
                [left, right]
            };
            for (index, x, start) in [(c1, first, true), (c2, last, false)] {
                if in_view(columns, index, true, start) {
                    lines.push([[x, top], [x, bottom]]);
                }
            }
        }
    }
    lines
}

#[test]
fn print_area_edges_distinguish_scrolled_and_hidden_cells_between_frozen_panes() {
    let mut sheet = Sheet::new("印刷");
    let rows = [(1, 20., 18.), (5, 38., 18.), (6, 56., 18.)];
    let columns = [(1, 90., 30.), (5, 60., 30.), (6, 30., 30.)];
    let lines = |sheet: &Sheet, area| {
        area_lines(sheet, &[PrintRegion::Cells(area)], &rows, &columns, true)
    };
    assert_eq!(
        lines(&sheet, (3, 3, 6, 6)),
        [[[30., 74.], [90., 74.]], [[30., 38.], [30., 74.]]]
    );
    assert_eq!(
        lines(&sheet, (1, 1, 3, 3)),
        [[[90., 20.], [120., 20.]], [[120., 20.], [120., 38.]]]
    );

    sheet.hidden_rows.extend(2..=4);
    sheet.hidden_columns.extend(2..=4);
    assert_eq!(lines(&sheet, (3, 3, 6, 6)).len(), 4);
    assert_eq!(lines(&sheet, (1, 1, 3, 3)).len(), 4);
}

#[test]
fn print_area_edges_include_hidden_cells_but_exclude_offscreen_visible_cells() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_rows.extend([2, 5]);
    sheet.hidden_columns.extend([2, 5]);
    let rows = [(3, 20., 18.), (4, 38., 18.)];
    let cols = [(3, 60., 30.), (4, 30., 30.)];
    let lines = |area| area_lines(&sheet, &[PrintRegion::Cells(area)], &rows, &cols, true);
    assert_eq!(
        lines((2, 2, 5, 5)),
        [
            [[30., 20.], [90., 20.]],
            [[30., 56.], [90., 56.]],
            [[90., 20.], [90., 56.]],
            [[30., 20.], [30., 56.]]
        ]
    );
    assert!(lines((1, 1, 6, 6)).is_empty());
}

pub(super) fn page_labels(
    pages: &[PrintRegion],
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    [[view_left, view_top], [view_right, view_bottom]]: [[f32; 2]; 2],
    first_page_number: Option<i32>,
) -> Vec<PageGuideLabel> {
    pages
        .iter()
        .enumerate()
        .filter_map(|(index, area)| {
            let PrintRegion::Cells((r1, c1, r2, c2)) = *area else {
                return None;
            };
            let [top, bottom] = extent(rows, r1, r2)?;
            let [left, right] = extent(columns, c1, c2)?;
            let (left, right) = (left.max(view_left), right.min(view_right));
            let (top, bottom) = (top.max(view_top), bottom.min(view_bottom));
            let number = i64::from(first_page_number.unwrap_or(1)) + index as i64;
            let width = 25. + 7. * number.to_string().len() as f32;
            let center =
                super::ui_runtime::grid_page_label_center([left, top, right, bottom], width)?;
            Some(PageGuideLabel {
                index,
                number,
                center,
                width,
            })
        })
        .collect()
}

pub(super) fn gap_hidden(sheet: &Sheet, column: bool, gap: std::ops::Range<u32>) -> bool {
    gap.is_empty()
        || if column {
            sheet.print_column_count(gap.start, gap.end - 1) == 0
        } else {
            sheet.print_row_count(gap.start, gap.end - 1) == 0
        }
}

pub(super) fn same_edge(sheet: &Sheet, column: bool, a: u32, b: u32) -> bool {
    gap_hidden(sheet, column, a.min(b) + 1..a.max(b) + 1)
}

pub(super) struct WholeSelection {
    pub missing: Vec<u32>,
    pub unselected: Vec<u32>,
}

pub(super) fn whole_selection(
    sheet: &Sheet,
    column: bool,
    targets: impl Iterator<Item = u32>,
) -> Option<WholeSelection> {
    let existing = if column { &sheet.print.column_breaks } else { &sheet.print.row_breaks };
    let mut targets: Vec<_> = targets.collect();
    if targets.is_empty() { return None; }
    targets.sort_unstable();
    targets.dedup_by(|a, b| same_edge(sheet, column, *a, *b));
    let mut found = vec![false; targets.len()];
    let mut unselected = Vec::new();
    for &position in existing {
        // Only the nearest target on either side can share this boundary.
        let i = targets.partition_point(|&target| target < position);
        let edge = (i.saturating_sub(1)..(i + 1).min(targets.len()))
            .find(|&j| same_edge(sheet, column, targets[j], position));
        if let Some(j) = edge {
            found[j] = true;
        } else {
            unselected.push(position);
        }
    }
    let missing = targets.into_iter().zip(found)
        .filter_map(|(target, present)| (!present).then_some(target))
        .collect();
    Some(WholeSelection { missing, unselected })
}

pub(super) fn move_partial_edge(
    sheet: &Sheet,
    column: bool,
    spans: &mut Vec<PartialPageBreak>,
    from: PartialPageBreak,
    to: u32,
) -> Result<Vec<PartialPageBreak>, String> {
    let edge = |a, b| same_edge(sheet, column, a, b);
    let mut neighbors: Vec<_> = spans
        .iter()
        .copied()
        .filter(|span| edge(span.position, from.position))
        .collect();
    neighbors.sort_unstable_by_key(|span| span.first);
    let mut groups: Vec<(u32, u32)> = Vec::new();
    for span in &neighbors {
        if let Some((_, last)) = groups.last_mut()
            && gap_hidden(sheet, !column, *last + 1..span.first)
        {
            *last = (*last).max(span.last);
        } else {
            groups.push((span.first, span.last));
        }
    }
    let (first, last) = groups
        .into_iter()
        .find(|&(first, last)| first <= from.first && from.last <= last)
        .ok_or("移動する部分改ページが見つかりません")?;
    let in_group = |span: &PartialPageBreak| first <= span.first && span.last <= last;
    let sources: Vec<_> = neighbors.into_iter().filter(in_group).collect();
    let mut moved: Vec<PartialPageBreak> = Vec::new();
    for &span in &sources {
        // Merge real overlaps at the new stored position. Hidden gaps should
        // stay unassigned because their rows or columns can be shown again.
        if let Some(previous) = moved.last_mut()
            && span.first <= previous.last
        {
            previous.last = previous.last.max(span.last);
        } else {
            moved.push(PartialPageBreak { position: to, ..span });
        }
    }
    let whole = if column {
        &sheet.print.column_breaks
    } else {
        &sheet.print.row_breaks
    };
    if whole.iter().any(|&position| edge(position, to))
        || spans.iter().any(|span| {
            edge(span.position, to)
                && moved.iter().any(|part| part.first <= span.last && span.first <= part.last)
        })
    {
        return Err("移動先には既に手動改ページがあります".into());
    }
    spans.retain(|span| !edge(span.position, from.position) || !in_group(span));
    spans.extend(moved);
    Ok(sources)
}

#[test]
fn page_break_gaps_use_print_visibility() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 0.;
    sheet.default_column_width = f32::NAN;
    sheet.heights.extend([(3, -5.), (5, 18.)]);
    sheet.widths.insert(5, 30.);
    for column in [false, true] {
        assert!(gap_hidden(&sheet, column, 2..5));
        assert!(!gap_hidden(&sheet, column, 2..6));
        assert!(gap_hidden(&sheet, column, 5..5));
    }
}

pub(super) fn extend_singleton_xls_break(
    sheet: &Sheet,
    column: bool,
    mut span: PartialPageBreak,
) -> PartialPageBreak {
    if span.first != span.last {
        return span;
    }
    // BIFF8 requires distinct endpoints. A hidden neighbor adds no printed width or height.
    let limit = if column { 65_536 } else { 16_384 };
    let index = span.first;
    let breaks = if column {
        &sheet.print.partial_column_breaks
    } else {
        &sheet.print.partial_row_breaks
    };
    let available = |neighbor| {
        gap_hidden(sheet, !column, neighbor..neighbor + 1)
            && !breaks.iter().any(|existing| {
                same_edge(sheet, column, existing.position, span.position)
                    && (existing.first..=existing.last).contains(&neighbor)
            })
    };
    if index > 1 && available(index - 1) {
        span.first -= 1;
    } else if index < limit && available(index + 1) {
        span.last += 1;
    }
    span
}

#[test]
fn singleton_xls_breaks_expand_only_into_hidden_neighbors() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_rows.insert(2);
    sheet.hidden_columns.insert(16_383);
    let singleton = |index| PartialPageBreak {
        position: 2,
        first: index,
        last: index,
    };
    let row_break = extend_singleton_xls_break(&sheet, false, singleton(16_384));
    assert_eq!((row_break.first, row_break.last), (16_383, 16_384));
    let column_break = extend_singleton_xls_break(&sheet, true, singleton(1));
    assert_eq!((column_break.first, column_break.last), (1, 2));
    assert_eq!(
        extend_singleton_xls_break(&sheet, false, singleton(3)),
        singleton(3)
    );
    sheet.hidden_columns.extend([4, 6]);
    sheet.hidden_rows.insert(3);
    sheet.print.partial_row_breaks.push(PartialPageBreak {
        position: 3,
        first: 3,
        last: 4,
    });
    let extended = extend_singleton_xls_break(&sheet, false, singleton(5));
    assert_eq!((extended.first, extended.last), (5, 6));
}

pub(super) fn boundary(
    axis: &[(u32, f32, f32)],
    after: u32,
    reversed: bool,
    gap_hidden: impl Fn(std::ops::Range<u32>) -> bool,
) -> Option<f32> {
    if after == 0 {
        return None;
    }
    let next = axis.partition_point(|&(index, _, _)| index <= after);
    let following = after.saturating_add(1);
    if let Some(&(index, start, length)) = axis.get(next)
        && gap_hidden(following..index)
    {
        return Some(if reversed { start + length } else { start });
    }
    let &(index, start, length) = axis.get(next.checked_sub(1)?)?;
    gap_hidden(index.saturating_add(1)..following).then_some(if reversed {
        start
    } else {
        start + length
    })
}

pub(super) fn append_trailing_break_anchor(
    sheet: &Sheet,
    axis: &mut Vec<(u32, f32, f32)>,
    column: bool,
    reversed: bool,
    viewport: &std::ops::RangeInclusive<f32>,
    limit: u32,
) {
    let Some(&(last, start, length)) = axis.last() else {
        return;
    };
    let edge = if reversed { start } else { start + length };
    if last >= limit || !viewport.contains(&edge) {
        return;
    }
    // The next visible cell may start exactly at the viewport edge, so the
    // grid projection does not emit it. Use its leading edge as a snap point.
    let first = last + 1;
    if gap_hidden(sheet, column, first..limit + 1) {
        return;
    }
    let (mut low, mut high) = (first, limit);
    while low < high {
        let mid = low + (high - low) / 2;
        if gap_hidden(sheet, column, first..mid + 1) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    axis.push((low, edge, 0.));
}

#[test]
fn snapping_includes_the_trailing_edge_of_a_full_viewport_cell() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_columns.extend([4, 5]);
    let mut columns = vec![(2, 100., 30.), (3, 70., 30.)];
    let viewport = 70.0..=130.0;
    append_trailing_break_anchor(&sheet, &mut columns, true, true, &viewport, 256);
    assert_eq!(columns.last(), Some(&(6, 70., 0.)));
    assert_eq!(
        super::ui_runtime::grid_break_boundary(&columns, true, 71., viewport, 256),
        Some((5, 70.))
    );
    let mut rows = vec![(65_535, 20., 18.)];
    sheet.hidden_rows.insert(65_536);
    append_trailing_break_anchor(&sheet, &mut rows, false, false, &(20.0..=38.0), 65_536);
    assert_eq!(rows.len(), 1);
}

#[test]
fn break_at_the_end_of_a_hidden_span_uses_the_last_visible_column_edge() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_columns.extend([4, 5]);
    let columns = [(2, 100., 30.), (3, 70., 30.)];
    let locate = |after| boundary(&columns, after, true, |gap| gap_hidden(&sheet, true, gap));
    assert_eq!(locate(3), Some(70.));
    assert_eq!(locate(5), Some(70.));
    assert_eq!(locate(6), None);
}

#[test]
fn snapped_boundary_uses_the_same_leading_edge_as_the_guide() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_columns.extend([3, 4]);
    let columns = [(2, 100., 30.), (5, 69.99999, 30.)];
    let (after, edge) =
        super::ui_runtime::grid_break_boundary(&columns, true, 100., 65.0..=130.0, 16_384).unwrap();
    assert_eq!(after, 4);
    assert_eq!(
        boundary(&columns, after, true, |gap| gap_hidden(&sheet, true, gap)),
        Some(edge)
    );
    assert_ne!(edge, columns[0].1);
}

#[derive(Clone, Copy)]
pub(super) struct BreakGuide {
    pub column: bool,
    pub position: u32,
    pub span: Option<(u32, u32)>,
    pub automatic: bool,
}

impl BreakGuide {
    pub fn can_move_within(self, sheet: &Sheet, areas: &[PrintRegion], target: u32) -> bool {
        let Some((first, last)) = self.span else {
            return true;
        };
        if !self.automatic || areas.is_empty() {
            return true;
        }
        areas.iter().any(|&area| {
            let (r1, c1, r2, c2) = area.bounds((1_048_576, 16_384));
            let (start, end, span_start, span_end) = if self.column {
                (c1, c2, r1, r2)
            } else {
                (r1, r2, c1, c2)
            };
            (start..end).contains(&self.position)
                && (start..end).contains(&target)
                && span_start <= first
                && last <= span_end
                && !gap_hidden(sheet, self.column, start..target + 1)
                && !gap_hidden(sheet, self.column, target + 1..end + 1)
        })
    }

    pub fn line(
        self,
        sheet: &Sheet,
        rows: &[(u32, f32, f32)],
        columns: &[(u32, f32, f32)],
        right_to_left: bool,
    ) -> Option<GridLine> {
        let (first, last) = self.span.unwrap_or((1, u32::MAX));
        if self.column {
            let x = boundary(columns, self.position, right_to_left, |gap| {
                gap_hidden(sheet, true, gap)
            })?;
            let [top, bottom] = extent(rows, first, last)?;
            Some([[x, top], [x, bottom]])
        } else {
            let y = boundary(rows, self.position, false, |gap| {
                gap_hidden(sheet, false, gap)
            })?;
            let [left, right] = extent(columns, first, last)?;
            Some([[left, y], [right, y]])
        }
    }
}

#[test]
fn automatic_break_cannot_move_into_a_separate_print_area() {
    let sheet = Sheet::new("印刷");
    for column in [false, true] {
        let region = |start, end| {
            PrintRegion::Cells(if column {
                (1, start, 2, end)
            } else {
                (start, 1, end, 2)
            })
        };
        let guide = BreakGuide {
            column,
            position: 2,
            span: Some((1, 2)),
            automatic: true,
        };
        let areas = [region(1, 4), region(6, 9)];
        assert!(guide.can_move_within(&sheet, &areas, 3));
        assert!(!guide.can_move_within(&sheet, &areas, 4));
        assert!(!guide.can_move_within(&sheet, &areas, 7));
        assert!(guide.can_move_within(&sheet, &areas[..1], 3));
        assert!(!guide.can_move_within(&sheet, &areas[..1], 4));
        assert!(guide.can_move_within(&sheet, &[], 7));
    }
}

#[test]
fn automatic_break_cannot_move_to_a_hidden_print_area_margin() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_rows.extend([2, 5, 6, 8]);
    sheet.hidden_columns.extend([2, 5, 6, 8]);
    let areas = [PrintRegion::Cells((2, 2, 8, 8))];
    for column in [false, true] {
        let guide = BreakGuide {
            column,
            position: 3,
            span: Some((3, 7)),
            automatic: true,
        };
        assert!(!guide.can_move_within(&sheet, &areas, 2));
        assert!(guide.can_move_within(&sheet, &areas, 6));
        assert!(!guide.can_move_within(&sheet, &areas, 7));
    }
}

fn visible_guides(
    sheet: &Sheet,
    settings: &PrintSettings,
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    right_to_left: bool,
) -> Vec<(BreakGuide, GridLine)> {
    if settings.fit_width {
        return Vec::new();
    }
    let mut guides = Vec::new();
    for (column, whole, partial) in [
        (false, &settings.row_breaks, &settings.partial_row_breaks),
        (
            true,
            &settings.column_breaks,
            &settings.partial_column_breaks,
        ),
    ] {
        let whole = whole.iter().map(|&position| BreakGuide {
            column,
            position,
            span: None,
            automatic: false,
        });
        let partial = partial.iter().map(|span| BreakGuide {
            column,
            position: span.position,
            span: Some((span.first, span.last)),
            automatic: false,
        });
        guides.extend(
            whole.chain(partial).filter_map(|guide| {
                Some((guide, guide.line(sheet, rows, columns, right_to_left)?))
            }),
        );
    }
    guides
}

pub(super) fn guide_at(
    sheet: &Sheet,
    settings: &PrintSettings,
    automatic: &[BreakGuide],
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    right_to_left: bool,
    point: [f32; 2],
) -> Option<BreakGuide> {
    let manual = visible_guides(sheet, settings, rows, columns, right_to_left);
    let automatic = automatic
        .iter()
        .copied()
        .filter_map(|guide| Some((guide, guide.line(sheet, rows, columns, right_to_left)?)));
    hit_guide(manual.into_iter().chain(automatic), point)
}

fn hit_guide(
    guides: impl IntoIterator<Item = (BreakGuide, GridLine)>,
    point: [f32; 2],
) -> Option<BreakGuide> {
    super::ui_runtime::grid_break_hit(point, guides)
}

#[test]
fn hit_guide_keeps_the_best_candidate_across_batches() {
    let candidates = (1..=70).map(|position| {
        let edge = if position < 65 { 12. } else { 10. };
        (
            BreakGuide {
                column: true,
                position,
                span: None,
                automatic: false,
            },
            [[edge, 0.], [edge, 20.]],
        )
    });
    assert_eq!(
        hit_guide(candidates.clone(), [10., 10.]).unwrap().position,
        65
    );
    assert!(hit_guide(candidates, [10., 30.]).is_none());
}

#[test]
fn intersecting_manual_and_automatic_print_guides_choose_the_nearest_line() {
    let mut sheet = Sheet::new("印刷");
    sheet.print.fit_width = false;
    sheet.print.row_breaks.push(1);
    let automatic = [BreakGuide {
        column: true,
        position: 1,
        span: Some((1, 2)),
        automatic: true,
    }];
    let rows = [(1, 20., 18.), (2, 38., 18.)];
    let columns = [(1, 0., 30.), (2, 30., 30.)];
    for (point, column) in [([31., 41.], true), ([33., 39.], false), ([32., 40.], false)] {
        let guide = guide_at(
            &sheet,
            &sheet.print,
            &automatic,
            &rows,
            &columns,
            false,
            point,
        )
        .unwrap();
        assert_eq!(guide.column, column);
    }
}

#[test]
fn hit_guide_prefers_a_partial_break_when_hidden_rows_put_lines_on_the_same_edge() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_rows.extend([3, 4]);
    sheet.print.fit_width = false;
    sheet.print.row_breaks.push(2);
    sheet.print.partial_row_breaks.push(PartialPageBreak {
        position: 4,
        first: 2,
        last: 3,
    });
    let rows = [(2, 20., 18.), (5, 38., 18.)];
    let columns = [(1, 0., 30.), (2, 30., 30.), (3, 60., 30.)];
    let hit = |x| guide_at(&sheet, &sheet.print, &[], &rows, &columns, false, [x, 38.]).unwrap();
    assert_eq!(hit(50.).span, Some((2, 3)));
    assert_eq!(hit(50.).position, 4);
    assert_eq!(hit(15.).span, None);
}

pub(super) fn automatic_guides(
    sheet: &Sheet,
    pages: &[PrintRegion],
    areas: &[PrintRegion],
) -> Vec<BreakGuide> {
    let limits = (1_048_576, 16_384);
    let mut guides = Vec::new();
    for (column, whole, partial) in [
        (
            false,
            &sheet.print.row_breaks,
            &sheet.print.partial_row_breaks,
        ),
        (
            true,
            &sheet.print.column_breaks,
            &sheet.print.partial_column_breaks,
        ),
    ] {
        let mut manual_spans = std::collections::BTreeMap::<u32, Vec<(u32, u32)>>::new();
        for span in partial {
            manual_spans
                .entry(span.position)
                .or_default()
                .push((span.first, span.last));
        }
        let whole: std::collections::BTreeSet<_> = whole.iter().copied().collect();
        let orient = |region: PrintRegion| {
            let (r, c, z, d) = region.bounds(limits);
            if column { (c, r, d, z) } else { (r, c, z, d) }
        };
        let mut starts = std::collections::BTreeMap::<u32, Vec<(u32, u32)>>::new();
        let mut seen = std::collections::BTreeSet::new();
        for &page in pages {
            let (start, first, _, last) = orient(page);
            starts.entry(start).or_default().push((first, last));
        }
        for &page in pages {
            let (page_start, first, position, last) = orient(page);
            // A tile may include hidden dimensions after its last visible one.
            // A saved break anywhere in that tail is on the same paper edge.
            let mut low = page_start;
            let mut edge = position;
            while low < edge {
                let mid = low + (edge - low) / 2;
                if gap_hidden(sheet, column, mid + 1..position + 1) {
                    edge = mid;
                } else {
                    low = mid + 1;
                }
            }
            let after = position + 1;
            let mut checked = after;
            for (&next, spans) in starts.range(after..) {
                // Entirely hidden tiles are omitted from the print plan. The
                // pages either side still touch if the omitted gap has zero size.
                if !gap_hidden(sheet, column, checked..next) {
                    break;
                }
                checked = next;
                for &(next_first, next_last) in spans {
                    let (first, last) = (first.max(next_first), last.min(next_last));
                    if first <= last
                        && whole.range(edge..next).next().is_none()
                        && (areas.is_empty()
                            || areas.iter().copied().any(|area| {
                                let (start, a, end, z) = orient(area);
                                start <= position && next <= end && a <= first && last <= z
                            }))
                    {
                        let mut manual_on_edge: Vec<_> = manual_spans
                            .range(edge..next)
                            .flat_map(|(_, spans)| spans.iter().copied())
                            .collect();
                        manual_on_edge.sort_unstable();
                        let mut start = first;
                        for (cut_start, cut_end) in
                            manual_on_edge.into_iter().chain([(last + 1, last)])
                        {
                            if start > last {
                                break;
                            }
                            let end = cut_start.saturating_sub(1).min(last);
                            if start <= end
                                && !gap_hidden(sheet, !column, start..end + 1)
                                && seen.insert((edge, start, end))
                            {
                                guides.push(BreakGuide {
                                    column,
                                    position: edge,
                                    span: Some((start, end)),
                                    automatic: true,
                                });
                            }
                            start = start.max(cut_end.saturating_add(1));
                        }
                    }
                }
            }
        }
    }
    guides
}

#[test]
fn automatic_guides_require_visible_overlap_and_deduplicate_shared_edges() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_columns.insert(2);
    let top = PrintRegion::Cells((1, 1, 1, 2));
    let bottom = PrintRegion::Cells((2, 2, 2, 3));
    assert!(automatic_guides(&sheet, &[top, bottom], &[]).is_empty());

    sheet.hidden_columns.clear();
    let guides = automatic_guides(&sheet, &[top, bottom, top, bottom], &[]);
    assert_eq!(guides.len(), 1);
    assert!(!guides[0].column);
    assert_eq!(guides[0].position, 1);
    assert_eq!(guides[0].span, Some((2, 2)));
}

#[test]
fn automatic_guides_exclude_manual_breaks_on_the_same_visible_edge() {
    let mut sheet = Sheet::new("印刷");
    sheet.hidden_rows.extend([2, 3]);
    let pages = [
        PrintRegion::Cells((1, 1, 3, 5)),
        PrintRegion::Cells((4, 1, 4, 5)),
    ];
    sheet.print.partial_row_breaks.push(PartialPageBreak {
        position: 1,
        first: 2,
        last: 4,
    });
    let guides = automatic_guides(&sheet, &pages, &[]);
    assert_eq!(
        guides
            .iter()
            .map(|g| (g.column, g.position, g.span))
            .collect::<Vec<_>>(),
        [(false, 1, Some((1, 1))), (false, 1, Some((5, 5)))]
    );
    sheet.print.row_breaks.push(2);
    assert!(automatic_guides(&sheet, &pages, &[]).is_empty());
}

pub(super) fn guide_lines(
    sheet: &Sheet,
    settings: &PrintSettings,
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    right_to_left: bool,
) -> Vec<GridLine> {
    visible_guides(sheet, settings, rows, columns, right_to_left)
        .into_iter()
        .map(|(_, line)| line)
        .collect()
}

pub(super) fn parse_whole(
    input: &str,
    settings: &PrintSettings,
    column: bool,
    legacy: bool,
) -> crate::Result<Vec<u32>> {
    let input = normalize_reference_input(input);
    let (limit, partial, count) = match (column, legacy) {
        (true, true) => (256, &settings.partial_column_breaks, 255),
        (true, false) => (
            16_384,
            &settings.partial_column_breaks,
            PrintSettings::XLSX_MANUAL_BREAK_LIMIT,
        ),
        (false, true) => (65_536, &settings.partial_row_breaks, 1026),
        (false, false) => (
            1_048_576,
            &settings.partial_row_breaks,
            PrintSettings::XLSX_MANUAL_BREAK_LIMIT,
        ),
    };
    let mut positions = Vec::new();
    if !input.trim().is_empty() {
        for value in input.split(',').map(str::trim) {
            let single = value.strip_prefix('$').unwrap_or(value);
            let position = if value.contains(':') {
                let parse = if column { repeat_columns } else { repeat_range };
                parse(value).and_then(|(first, last)| (first == last).then_some(first))
            } else if column {
                single
                    .bytes()
                    .all(|b| b.is_ascii_alphabetic())
                    .then(|| parse_address(&format!("{single}1")).map(|(_, c)| c))
                    .flatten()
            } else {
                single.parse::<u32>().ok()
            };
            positions.push(position.filter(|n| (1..limit).contains(n)).ok_or_else(|| {
                if column {
                    format!("改ページ列「{value}」が範囲外です。C,F の形式で入力してください")
                } else {
                    format!("改ページ行「{value}」が範囲外です。20,40 の形式で入力してください")
                }
            })?);
        }
    }
    positions.sort_unstable();
    positions.dedup();
    if positions.len() + partial.len() > count {
        return Err(format!("改ページはこの方向に{count}件まで指定できます"));
    }
    if partial
        .iter()
        .any(|span| positions.binary_search(&span.position).is_ok())
    {
        return Err("同じ位置の部分改ページを先に解除してください".into());
    }
    Ok(positions)
}

pub(super) fn display_whole(positions: &[u32], column: bool) -> String {
    positions
        .iter()
        .map(|&position| {
            if column {
                column_heading(position, false)
            } else {
                position.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) fn display(settings: &PrintSettings) -> String {
    display_partial(
        &settings.partial_row_breaks,
        &settings.partial_column_breaks,
    )
}

pub(super) fn display_partial(rows: &[PartialPageBreak], columns: &[PartialPageBreak]) -> String {
    rows.iter()
        .map(|b| {
            format!(
                "{}{}:{}",
                if b.first == b.last { "行 " } else { "" },
                address(b.position, b.first),
                address(b.position, b.last)
            )
        })
        .chain(columns.iter().map(|b| {
            format!(
                "{}{}:{}",
                if b.first == b.last { "列 " } else { "" },
                address(b.first, b.position),
                address(b.last, b.position)
            )
        }))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn contains_span(stored: PartialPageBreak, selected: PartialPageBreak) -> bool {
    stored.position == selected.position
        && stored.first <= selected.first
        && stored.last >= selected.last
}

pub(super) fn parse(
    input: &str,
    settings: &PrintSettings,
    legacy: bool,
) -> crate::Result<(Vec<PartialPageBreak>, Vec<PartialPageBreak>)> {
    let input = normalize_reference_input(input);
    let (row_limit, column_limit, row_count, column_count) = if legacy {
        (65_536, 256, 1026, 255)
    } else {
        let count = PrintSettings::XLSX_MANUAL_BREAK_LIMIT;
        (1_048_576, 16_384, count, count)
    };
    let mut rows = Vec::new();
    let mut cols = Vec::new();
    if !input.trim().is_empty() {
        for entry in input.split(',').map(str::trim) {
            let (entry, axis) = if let Some(value) = entry.strip_prefix("行 ") {
                (value, Some(false))
            } else if let Some(value) = entry.strip_prefix("列 ") {
                (value, Some(true))
            } else {
                (entry, None)
            };
            let (r, c, end_row, end_col) = range(entry)
                .ok_or("部分改ページは B20:F20 または C2:C8 の形式で指定してください")?;
            let horizontal = r == end_row && (c < end_col || axis == Some(false));
            let vertical = c == end_col && (r < end_row || axis == Some(true));
            match (horizontal, vertical) {
                (true, false) if axis != Some(true) && r < row_limit && end_col <= 16_384 => {
                    rows.push(PartialPageBreak {
                        position: r,
                        first: c,
                        last: end_col,
                    });
                }
                (false, true)
                    if axis != Some(false) && c < column_limit && end_row <= row_limit =>
                {
                    cols.push(PartialPageBreak {
                        position: c,
                        first: r,
                        last: end_row,
                    });
                }
                _ => {
                    return Err(
                        "シートの範囲内で、全幅・全高を除く1行または1列を指定してください".into(),
                    );
                }
            }
        }
    }
    for (breaks, whole, limit, full_endpoints) in [
        (
            &mut rows,
            &settings.row_breaks,
            row_count,
            [column_limit, 16_384],
        ),
        (
            &mut cols,
            &settings.column_breaks,
            column_count,
            [row_limit; 2],
        ),
    ] {
        breaks.sort_unstable_by_key(|b| (b.position, b.first));
        if breaks
            .windows(2)
            .any(|pair| pair[0].position == pair[1].position && pair[0].last >= pair[1].first)
        {
            return Err("同じ位置の改ページが重なっています".into());
        }
        let mut joined: Vec<PartialPageBreak> = Vec::with_capacity(breaks.len());
        for span in breaks.drain(..) {
            if let Some(previous) = joined.last_mut()
                && previous.position == span.position
                && span.first == previous.last + 1
            {
                previous.last = span.last;
            } else {
                joined.push(span);
            }
        }
        if legacy && joined.iter().any(|span| span.first == span.last) {
            return Err("XLS の部分改ページには2行または2列以上が必要です".into());
        }
        *breaks = joined;
        for (index, span) in breaks.iter().enumerate() {
            // BIFF8 recognizes both horizontal endpoints as whole breaks.
            if span.first == 1
                && full_endpoints.contains(&span.last)
                && breaks
                    .get(index + 1)
                    .is_none_or(|next| next.position != span.position)
            {
                return Err("全幅・全高の改ページは専用の入力欄で指定してください".into());
            }
        }
        let whole: std::collections::BTreeSet<_> = whole.iter().copied().collect();
        if breaks.len() + whole.len() > limit {
            return Err(format!("改ページはこの方向に{limit}件まで指定できます"));
        }
        if breaks.iter().any(|b| whole.contains(&b.position)) {
            return Err("同じ位置の改ページが重なっています".into());
        }
    }
    Ok((rows, cols))
}

#[test]
fn automatic_guides_cross_sparse_hidden_rows_only_without_visible_content() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.default_rows_hidden = true;
    let pages = [
        PrintRegion::Cells((1, 1, 1, 2)),
        PrintRegion::Cells((1_000_001, 1, 1_000_001, 2)),
    ];
    sheet.heights.extend([(1, 15.), (1_000_001, 15.)]);
    let guides = automatic_guides(&sheet, &pages, &[]);
    assert_eq!(guides.len(), 1);
    assert!(!guides[0].column);
    assert_eq!(guides[0].position, 1);
    assert_eq!(guides[0].span, Some((1, 2)));
    sheet.heights.insert(500_000, 0.25);
    assert!(automatic_guides(&sheet, &pages, &[]).is_empty());
}

#[test]
fn hidden_rows_and_columns_keep_the_guide_at_the_scrolled_edge() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.hidden_rows.extend([3, 4]);
    sheet.hidden_columns.extend([3, 4]);
    let rows = [(5, 20., 18.), (6, 38., 18.)];
    let cols = [(5, 60., 20.), (6, 40., 20.)];
    sheet.print.fit_width = false;
    sheet.print.row_breaks = vec![2];
    sheet.print.column_breaks = vec![2];
    assert_eq!(
        guide_lines(&sheet, &sheet.print, &rows, &cols, true),
        [[[40., 20.], [80., 20.]], [[80., 20.], [80., 56.]]]
    );
    assert_eq!(
        guide_at(&sheet, &sheet.print, &[], &rows, &cols, true, [60., 20.])
            .unwrap()
            .position,
        2
    );
    sheet.hidden_rows.remove(&3);
    assert!(guide_at(&sheet, &sheet.print, &[], &rows, &cols, true, [60., 20.]).is_none());
    sheet.default_row_height = 20.;
    sheet.heights.insert(1_000_000, 0.25);
    let rows = [(1_000_001, 20., 20.)];
    assert!(boundary(&rows, 999_999, false, |gap| gap_hidden(&sheet, false, gap)).is_none());
    sheet.default_rows_hidden = true;
    assert!(!gap_hidden(&sheet, false, 1..1_000_001));
    sheet.hidden_rows.insert(1_000_000);
    assert!(gap_hidden(&sheet, false, 1..1_000_001));
}

#[test]
fn legacy_break_editor_accepts_horizontal_spans_beyond_column_iv() {
    let settings = PrintSettings::default();
    let span = PartialPageBreak {
        position: 20,
        first: 1,
        last: 258,
    };
    let displayed = display_partial(&[span], &[]);
    assert_eq!(
        parse(&displayed, &settings, true).unwrap(),
        (vec![span], vec![])
    );
    assert!(parse("IW2:IW8", &settings, true).is_err());
    assert!(parse("A20:IV20", &settings, true).is_err());
    for input in ["A20:XFD20", "A20:B20, C20:XFD20"] {
        assert!(
            parse(input, &settings, true)
                .unwrap_err()
                .contains("全幅・全高の改ページは専用の入力欄")
        );
    }
    let disjoint = [
        PartialPageBreak {
            position: 20,
            first: 1,
            last: 256,
        },
        PartialPageBreak {
            position: 20,
            first: 259,
            last: 260,
        },
    ];
    assert_eq!(
        parse(&display_partial(&disjoint, &[]), &settings, true)
            .unwrap()
            .0,
        disjoint
    );
}

#[test]
fn legacy_break_editor_combines_adjacent_single_cell_segments() {
    let settings = PrintSettings::default();
    let (rows, columns) = parse(
        "行 C20:C20, 行 B20:B20, 列 D6:D6, 列 D5:D5",
        &settings,
        true,
    )
    .unwrap();
    assert_eq!(
        rows,
        [PartialPageBreak {
            position: 20,
            first: 2,
            last: 3
        }]
    );
    assert_eq!(
        columns,
        [PartialPageBreak {
            position: 4,
            first: 5,
            last: 6
        }]
    );
    assert!(parse("行 B20:B20", &settings, true).is_err());
}

#[test]
fn xlsx_break_editor_normalizes_adjacent_spans_before_saving() {
    let settings = PrintSettings::default();
    assert_eq!(
        parse("C20:F20, A20:B20, H20:I20", &settings, false)
            .map(|(rows, cols)| display_partial(&rows, &cols))
            .unwrap(),
        "A20:F20, H20:I20"
    );
    for input in ["A20:B20, C20:XFD20", "D1:D3, D4:D1048576"] {
        assert!(parse(input, &settings, false).is_err());
    }
    assert!(parse("A20:B20, B20:C20", &settings, false).is_err());
}
