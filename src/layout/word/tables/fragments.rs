use super::*;

/// Split at row edges or permitted within-row line edges, without crossing a
/// visible text line. Ownership keeps searchable PDF text on one fragment.
pub(super) fn split(
    block: Block,
    heights: &[f32],
    rows: &[crate::formats::docx_tables::Row],
    (owners, notes, keep_lines): (&[Option<(f32, f32)>], &[CellNote], &[(f32, f32)]),
    capacity: f32,
    (x, width): (f32, f32),
) -> Result<Vec<Block>> {
    if owners.len() != block.draws.len() {
        return Err("表の文字行と描画データが一致しません".into());
    }
    let mut protected: Vec<_> = owners
        .iter()
        .flatten()
        .copied()
        .chain(notes.iter().map(|note| (note.top, note.bottom)))
        .filter(|(a, b)| b > a)
        .collect();
    protected.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    protected.dedup();
    let mut line_ends: Vec<_> = protected.iter().map(|&(_, end)| end).collect();
    line_ends.sort_by(f32::total_cmp);
    let mut candidates = vec![0.];
    let mut y = 0.;
    for (row, height) in rows.iter().zip(heights) {
        let end = y + height;
        if !row.exact && (!row.cant_split || *height > capacity + EPSILON) {
            // Attach leading/trailing cell space to actual text. An internal
            // cut must leave visible text on both sides, not a blank page tail.
            let first = line_ends.partition_point(|&bottom| bottom <= y + EPSILON);
            let after_last = protected.partition_point(|&(top, _)| top < end);
            if let Some(&(last_start, _)) = protected[..after_last].last() {
                candidates.extend(
                    line_ends[first..].iter().copied().take_while(|&bottom| {
                        bottom < end - EPSILON && bottom - EPSILON <= last_start
                    }),
                );
            }
        }
        y = end;
        candidates.push(y);
    }
    candidates.sort_by(f32::total_cmp);
    candidates.dedup_by(|a, b| (*a - *b).abs() < EPSILON);
    let edges = unobstructed_edges(&candidates, &protected);
    let edges = keep_paragraph_edges(edges, keep_lines, capacity);
    if edges.last().is_none_or(|last| (*last - y).abs() > EPSILON) {
        return Err("縦結合の終端に収まらない文字行があります".into());
    }
    let mut notes_by_band = vec![Vec::new(); edges.len().saturating_sub(1)];
    for note in notes {
        let index = edges[1..].partition_point(|&end| end + EPSILON < note.bottom);
        if let Some(band) = notes_by_band.get_mut(index)
            && note.top >= edges[index] - EPSILON
        {
            band.push((0, note.note.clone()));
        }
    }
    let mut result = Vec::new();
    for (band, notes) in edges.windows(2).zip(notes_by_band) {
        let (start, end) = (band[0], band[1]);
        let height = end - start;
        if height > capacity + EPSILON {
            return Err(
                "文字行を切らずに1ページへ収められない表の行・縦結合の分割は未対応です".into(),
            );
        }
        let mut stack: Vec<(Option<Draw>, Vec<Draw>)> = vec![(None, Vec::new())];
        for (draw, owner) in block.draws.iter().zip(owners) {
            match draw {
                Draw::Clip { .. } | Draw::ClipPolygon(_) => {
                    stack.push((Some(draw.clone()), Vec::new()))
                }
                Draw::EndClip => {
                    if stack.len() <= 1 {
                        return Err("表のクリップ構造が不正です".into());
                    }
                    let (clip, children) = stack.pop().unwrap();
                    if !children.is_empty() {
                        let target = &mut stack.last_mut().unwrap().1;
                        target.push(clip.unwrap());
                        target.extend(children);
                        target.push(Draw::EndClip);
                    }
                }
                _ => {
                    let keep = if let Some((a, b)) = owner {
                        b > a && *a >= start - EPSILON && *b <= end + EPSILON
                    } else {
                        match draw {
                            Draw::Rect { y, h, .. } | Draw::GradientRect { y, h, .. } => {
                                *y < end && y + h > start
                            }
                            Draw::Image { .. } | Draw::AffineImage { .. } => {
                                let [[_, y], [_, right], [_, bottom]] = draw.image_corners();
                                let opposite = right + bottom - y;
                                y.min(right).min(bottom).min(opposite) < end
                                    && y.max(right).max(bottom).max(opposite) > start
                            }
                            Draw::Line { y, y2, width, .. } => {
                                y.min(*y2) - width * 1.5 <= end && y.max(*y2) + width * 1.5 >= start
                            }
                            _ => true,
                        }
                    };
                    if keep {
                        stack.last_mut().unwrap().1.push(draw.clone());
                    }
                }
            }
        }
        if stack.len() != 1 {
            return Err("表のクリップ構造が不正です".into());
        }
        let mut draws = vec![Draw::Clip {
            x,
            y: start,
            w: width,
            h: height,
        }];
        draws.extend(stack.pop().unwrap().1);
        draws.push(Draw::EndClip);
        let draws: Vec<_> = draws
            .into_iter()
            .map(|d| transform_draw(d, 1., 0., -start))
            .collect();
        let count = draws.len();
        result.push(Block {
            trailing_note: None,
            note_source: None,
            notes,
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
                range: 0..count,
                top: 0.,
                height,
                ink_height: height,
                reading_height: 0.,
            }],
            before: 0.,
            after: 0.,
            spacing_discount: 0.,
            break_before: BreakBefore::None,
            rules: ParagraphPagination::default(),
            exact: false,
            natural_first_line: false,
        });
    }
    Ok(result)
}

fn unobstructed_edges(candidates: &[f32], sorted_ranges: &[(f32, f32)]) -> Vec<f32> {
    let mut edges = Vec::new();
    let mut ranges = sorted_ranges.iter().peekable();
    let mut farthest_end = f32::NEG_INFINITY;
    for &y in candidates {
        while let Some(&&(start, end)) = ranges.peek() {
            if start + EPSILON >= y {
                break;
            }
            farthest_end = farthest_end.max(end);
            ranges.next();
        }
        if y >= farthest_end - EPSILON {
            edges.push(y);
        }
    }
    edges
}

fn keep_paragraph_edges(edges: Vec<f32>, keep_lines: &[(f32, f32)], capacity: f32) -> Vec<f32> {
    let mut ranges: Vec<_> = keep_lines
        .iter()
        .copied()
        .filter(|&(start, end)| end > start && end - start <= capacity + EPSILON)
        .collect();
    if ranges.is_empty() || edges.len() < 3 {
        return edges;
    }
    ranges.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let last = edges.len() - 1;
    let kept = std::iter::once(edges[0])
        .chain(unobstructed_edges(&edges[1..last], &ranges))
        .chain([edges[last]])
        .collect::<Vec<_>>();
    let mut result = vec![edges[0]];
    for band in kept.windows(2) {
        let (start, end) = (band[0], band[1]);
        // Relax paragraph keeps only within a band that cannot fit a page.
        if end - start > capacity + EPSILON {
            let first = edges.partition_point(|&edge| edge <= start);
            let last = edges.partition_point(|&edge| edge < end);
            result.extend_from_slice(&edges[first..last]);
        }
        result.push(end);
    }
    result
}

#[test]
fn paragraph_keeps_protect_breaks_only_when_the_table_can_still_fit() {
    let edges = vec![0., 10., 20., 30., 40.];
    assert_eq!(
        keep_paragraph_edges(edges.clone(), &[(10., 30.)], 20.),
        [0., 10., 30., 40.]
    );
    assert_eq!(
        keep_paragraph_edges(edges.clone(), &[(0., 20.), (10., 30.)], 20.),
        edges
    );
    assert_eq!(
        keep_paragraph_edges(
            vec![0., 10., 20., 30., 40., 50., 60.],
            &[(0., 20.), (10., 30.), (40., 60.)],
            20.,
        ),
        [0., 10., 20., 30., 40., 60.]
    );
}
