use crate::model::*;

pub(crate) const PAGE_FIT_TOLERANCE: f32 = 0.01;

pub(crate) fn heading_size(settings: &PrintSettings) -> [f32; 2] {
    if settings.headings {
        [38., 18.]
    } else {
        [0.; 2]
    }
}

pub(crate) struct TitleSizes {
    first: u32,
    last: u32,
    default_size: f64,
    cumulative_adjustments: Vec<(u32, f64)>,
}

impl TitleSizes {
    fn new(
        first: u32,
        last: u32,
        default_size: f64,
        sizes: impl Iterator<Item = (u32, f32)>,
    ) -> Self {
        let mut cumulative_adjustments: Vec<_> = sizes
            .map(|(index, size)| (index, f64::from(size.max(0.)) - default_size))
            .filter(|&(_, adjustment)| adjustment != 0.)
            .collect();
        cumulative_adjustments.sort_unstable_by_key(|&(index, _)| index);
        let mut total = 0.;
        for (_, adjustment) in &mut cumulative_adjustments {
            total += *adjustment;
            *adjustment = total;
        }
        Self {
            first,
            last,
            default_size,
            cumulative_adjustments,
        }
    }

    fn repeated_size(&self, body_start: u32, area_end: u32) -> f64 {
        let count = title_count(
            self.first,
            (self.last - self.first + 1) as usize,
            body_start,
            area_end,
        );
        let end = self.first + count as u32;
        let adjustments = self
            .cumulative_adjustments
            .partition_point(|&(index, _)| index < end);
        count as f64 * self.default_size
            + self.cumulative_adjustments[..adjustments]
                .last()
                .map_or(0., |&(_, total)| total)
    }
}

pub(crate) fn title_count(first: u32, count: usize, body_start: u32, area_end: u32) -> usize {
    if first > area_end {
        count
    } else {
        (body_start.saturating_sub(first) as usize).min(count)
    }
}

fn repeated_title_ranges(
    ranges: &[(u32, u32)],
    area_end: u32,
) -> impl Iterator<Item = (u32, u32)> + '_ {
    ranges.iter().copied().filter_map(move |(first, last)| {
        // The last body page starts at or before area_end. Anything
        // after that start is still in the body, unless the entire
        // title range is outside the print area on the trailing side.
        let count = title_count(first, (last - first + 1) as usize, area_end, area_end);
        (count > 0).then(|| (first, first + count as u32 - 1))
    })
}

pub(crate) fn title_sizes(
    sheet: &Sheet,
    ranges: &[(u32, u32)],
    columns: bool,
    area_end: u32,
) -> Vec<TitleSizes> {
    repeated_title_ranges(ranges, area_end)
        .map(|(first, last)| {
            let (sizes, hidden, default_size) = if columns {
                (
                    &sheet.widths,
                    &sheet.hidden_columns,
                    sheet.default_column_width * sheet.column_view_scale(),
                )
            } else {
                (
                    &sheet.heights,
                    &sheet.hidden_rows,
                    if sheet.default_rows_hidden {
                        0.
                    } else {
                        sheet.default_row_height
                    },
                )
            };
            let dimension = |index| {
                if columns {
                    sheet.column_width(index)
                } else {
                    sheet.row_height(index)
                }
            };
            // Only stored dimensions and hidden rows or columns differ from the default.
            // An unbounded default uses explicit per-index sizes to avoid infinity minus infinity.
            let default_size = default_size.max(0.);
            if !default_size.is_finite() {
                return TitleSizes::new(
                    first,
                    last,
                    0.,
                    (first..=last).map(|index| (index, dimension(index))),
                );
            }
            let overrides = sizes
                .range(first..=last)
                .filter(|(index, _)| !hidden.contains(index))
                .map(|(&index, _)| (index, dimension(index)));
            let hidden = hidden.range(first..=last).map(|&index| (index, 0.));
            TitleSizes::new(
                first,
                last,
                f64::from(default_size),
                overrides.chain(hidden),
            )
        })
        .collect()
}

pub(crate) fn repeated_size(titles: &[TitleSizes], start: u32, end: u32, scale: f64) -> f64 {
    titles
        .iter()
        .map(|title| title.repeated_size(start, end))
        .sum::<f64>()
        * scale
}

#[test]
fn repeated_titles_use_default_dimensions_until_an_override_occurs() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 13.25;
    let titles = title_sizes(&sheet, &[(1, 1_048_575)], false, 1_048_576);
    assert!(titles[0].cumulative_adjustments.is_empty());
    assert_eq!(
        repeated_size(&titles, 999_999, 1_048_576, 0.5),
        999_998. * 13.25 * 0.5
    );

    sheet.hidden_rows.insert(2);
    sheet.heights.insert(3, 20.);
    let titles = title_sizes(&sheet, &[(1, 1_048_575)], false, 1_048_576);
    assert_eq!(titles[0].cumulative_adjustments.len(), 2);
    assert_eq!(
        repeated_size(&titles, 999_999, 1_048_576, 0.5),
        (999_996. * 13.25 + 20.) * 0.5
    );
    let titles = title_sizes(&sheet, &[(1, 4)], false, 10);
    assert_eq!(repeated_size(&titles, 4, 10, 1.), 33.25);

    sheet.show_formulas = true;
    sheet.default_column_width = 30.;
    let titles = title_sizes(&sheet, &[(1, 3)], true, 10);
    assert_eq!(repeated_size(&titles, 3, 10, 1.), 120.);
}

fn count_axis(
    sizes: &[(u32, f32)],
    (first, area_end): (u32, u32),
    titles: &[TitleSizes],
    page: f32,
    heading: f32,
    scale: f32,
    limit: u32,
) -> Option<u32> {
    let content = page - heading * scale;
    if content <= 0. {
        return None;
    }
    let budget = f64::from(content + PAGE_FIT_TOLERANCE);
    let precise_scale = f64::from(scale);
    let mut sizes = sizes.iter().peekable();
    let (mut body_start, mut pages) = (first, 0_u32);
    loop {
        if pages >= limit {
            return None;
        }
        let mut used = repeated_size(titles, body_start, area_end, precise_scale);
        if !used.is_finite()
            || used < 0.
            || used > budget
            || (sizes.peek().is_some() && used >= f64::from(content))
        {
            return None;
        }
        let start = sizes.len();
        while let Some(&(_, size)) = sizes.peek().copied() {
            if !size.is_finite() || size < 0. {
                return None;
            }
            let scaled = f64::from(size) * precise_scale;
            if used + scaled > budget {
                break;
            }
            used += scaled;
            sizes.next();
        }
        let Some(&(next, _)) = sizes.peek().copied() else {
            return Some(pages + 1);
        };
        if sizes.len() == start {
            return None;
        }
        body_start = next;
        pages += 1;
    }
}

type DimensionSizes<'a> = &'a [(u32, f32)];

pub(crate) fn scale(
    settings: &PrintSettings,
    (r1, c1, r2, c2): PrintArea,
    page: [f32; 2],
    (rows, columns): (DimensionSizes<'_>, DimensionSizes<'_>),
    (row_titles, col_titles): (&[TitleSizes], &[TitleSizes]),
) -> crate::Result<f32> {
    let limits = settings.fit_pages.unwrap_or([1, 0]);
    let [heading_width, heading_height] = heading_size(settings);
    // An automatic dimension may use more pages, but a single row or column
    // still has to fit in the available space alongside its repeated titles.
    let page_limit = |limit| if limit == 0 { u32::MAX } else { limit };
    let fits = |scale| {
        count_axis(
            columns,
            (c1, c2),
            col_titles,
            page[0],
            heading_width,
            scale,
            page_limit(limits[0]),
        )
        .is_some()
            && count_axis(
                rows,
                (r1, r2),
                row_titles,
                page[1],
                heading_height,
                scale,
                page_limit(limits[1]),
            )
            .is_some()
    };
    let best = if fits(1.) {
        100
    } else {
        if !fits(0.1) {
            return Err(
                "指定ページ数に収まりません（最小倍率10%）。ページ数か印刷範囲を調整してください。"
                    .into(),
            );
        }
        let (mut low, mut high) = (10_u32, 100_u32);
        while high - low > 1 {
            let mid = (low + high) / 2;
            if fits(mid as f32 / 100.) {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    };
    // A small reduction may remove an almost empty trailing page when height is automatic.
    if limits[0] > 0 && limits[1] == 0 {
        let candidate = (best * 98 / 100).max(10);
        if candidate < best {
            let count = |percent| {
                count_axis(
                    rows,
                    (r1, r2),
                    row_titles,
                    page[1],
                    heading_height,
                    percent as f32 / 100.,
                    2001,
                )
            };
            if let Some(before) = count(best)
                && before > 1
                && let Some(after) = count(candidate)
                && after < before
                && fits(candidate as f32 / 100.)
            {
                let percent = (candidate + 1..best)
                    .rev()
                    .find(|&percent| {
                        count(percent).is_some_and(|pages| pages <= after)
                            && fits(percent as f32 / 100.)
                    })
                    .unwrap_or(candidate);
                return Ok(percent as f32 / 100.);
            }
        }
    }
    Ok(best as f32 / 100.)
}

#[test]
fn fit_only_measures_title_sizes_that_can_repeat() {
    let titles: Vec<_> = repeated_title_ranges(&[(1, 1000000), (1000002, 1048576)], 20).collect();
    assert_eq!(titles, [(1, 19), (1000002, 1048576)]);
    let titles: Vec<_> = repeated_title_ranges(&[(1, 3), (5, 16384)], 3).collect();
    assert_eq!(titles, [(1, 2), (5, 16384)]);
    assert_eq!(repeated_title_ranges(&[(20, 30)], 20).count(), 0);
}
