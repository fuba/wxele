mod icons;
use crate::{
    date_format::DateSystem,
    layout::{Draw, TextEngine},
    model::*,
    ui_abi::{MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH},
};
pub(crate) use icons::paints as conditional_icon_paints;
use std::collections::{BTreeMap, BTreeSet};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderPreset {
    All,
    Outer,
    Top,
    Bottom,
    Left,
    Right,
    InsideHorizontal,
    InsideVertical,
    None,
}

/// Sets shared edges together so an adjacent cell cannot override the edited edge.
pub fn apply_borders(
    sheet: &mut Sheet,
    selection: (u32, u32, u32, u32),
    preset: BorderPreset,
    line: CellBorder,
) -> crate::Result<()> {
    for ((row, column), borders) in border_changes(sheet, selection, preset, Some(line))? {
        sheet.ensure_cell(row, column).style.borders = borders;
    }
    Ok(())
}

pub(crate) fn border_changes(
    sheet: &Sheet,
    selection: (u32, u32, u32, u32),
    preset: BorderPreset,
    line: Option<CellBorder>,
) -> crate::Result<BTreeMap<(u32, u32), CellBorders>> {
    selection_border_changes(sheet, &[selection], preset, line)
}

pub(crate) fn selection_border_changes(
    sheet: &Sheet,
    selections: &[PrintArea],
    preset: BorderPreset,
    line: Option<CellBorder>,
) -> crate::Result<BTreeMap<(u32, u32), CellBorders>> {
    let mut changes = BTreeMap::new();
    for &area in selections {
        append_border_changes(sheet, area, preset, line.clone(), &mut changes)?;
        if selections.len() > 1 && changes.len() > 100_000 {
            return Err("選択範囲が大きすぎます".into());
        }
    }
    Ok(changed_borders(sheet, changes))
}

// Two rectangles can touch opposite edges of the same neighbor. Always
// resolve against the pending edges before consulting inherited styles.
fn border_state<'a>(
    sheet: &'a Sheet,
    changes: &'a BTreeMap<(u32, u32), CellBorders>,
    row: u32,
    col: u32,
) -> Option<&'a CellBorders> {
    changes.get(&(row, col)).or_else(|| sheet.cell_style(row, col).map(|s| &s.borders))
}

fn append_border_changes(
    sheet: &Sheet,
    selection: PrintArea,
    preset: BorderPreset,
    line: Option<CellBorder>,
    changes: &mut BTreeMap<(u32, u32), CellBorders>,
) -> crate::Result<()> {
    let (mut a, mut b, mut z, mut d) = selection;
    if a == 0 || b == 0 || a > z || b > d || z > 1_048_576 || d > 16_384 {
        return Err("セル範囲が不正です".into());
    }
    loop {
        let old = (a, b, z, d);
        for (ma, mb, mz, md) in sheet.merges.iter().filter_map(|m| range(m)) {
            if ma <= z && mz >= a && mb <= d && md >= b {
                a = a.min(ma);
                b = b.min(mb);
                z = z.max(mz);
                d = d.max(md);
            }
        }
        if old == (a, b, z, d) {
            break;
        }
    }
    let rows = u64::from(z - a + 1);
    let columns = u64::from(d - b + 1);
    let affected = match preset {
        BorderPreset::Top | BorderPreset::Bottom => columns,
        BorderPreset::Left | BorderPreset::Right => rows,
        BorderPreset::Outer if rows > 1 && columns > 1 => 2 * rows + 2 * columns - 4,
        _ => rows * columns,
    };
    if affected > 100_000 {
        if preset == BorderPreset::None {
            let default = CellBorders::default();
            let row_candidates = sheet
                .row_styles
                .range(a.saturating_sub(1)..=z + 1)
                .flat_map(|(&row, style)| {
                    let borders = &style.borders;
                    let inside = (a..=z).contains(&row);
                    let body = if inside {
                        *borders != default
                    } else if row < a {
                        borders.bottom.is_some()
                    } else {
                        borders.top.is_some()
                    };
                    let extra_left = inside && b > 1 && borders.right.is_some();
                    let extra_right = inside && d < 16_384 && borders.left.is_some();
                    body.then_some(b..=d)
                        .into_iter()
                        .flatten()
                        .chain(extra_left.then_some(b - 1))
                        .chain(extra_right.then_some(d + 1))
                        .map(move |col| (row, col))
                });
            let column_candidates = sheet
                .column_styles
                .range(b.saturating_sub(1)..=d + 1)
                .flat_map(|(&col, style)| {
                    let borders = &style.borders;
                    let inside = (b..=d).contains(&col);
                    let body = if inside {
                        *borders != default
                    } else if col < b {
                        borders.right.is_some()
                    } else {
                        borders.left.is_some()
                    };
                    let extra_top = inside && a > 1 && borders.bottom.is_some();
                    let extra_bottom = inside && z < 1_048_576 && borders.top.is_some();
                    body.then_some(a..=z)
                        .into_iter()
                        .flatten()
                        .chain(extra_top.then_some(a - 1))
                        .chain(extra_bottom.then_some(z + 1))
                        .filter(|row| !sheet.row_styles.contains_key(row))
                        .map(move |row| (row, col))
                });
            let chosen = sheet
                .cells
                .keys()
                .filter_map(|address| parse_address(address))
                .chain(row_candidates)
                .chain(column_candidates);
            for (row, col) in chosen {
                if !(1..=1_048_576).contains(&row) || !(1..=16_384).contains(&col) {
                    continue;
                }
                let Some(current) = border_state(sheet, changes, row, col) else {
                    continue;
                };
                if *current == default {
                    continue;
                }
                let mut next = current.clone();
                if (a..=z).contains(&row) && (b..=d).contains(&col) {
                    next = CellBorders::default();
                } else if (a..=z).contains(&row) {
                    if col + 1 == b {
                        next.right = None;
                    } else if col == d + 1 {
                        next.left = None;
                    }
                } else if (b..=d).contains(&col) {
                    if row + 1 == a {
                        next.bottom = None;
                    } else if row == z + 1 {
                        next.top = None;
                    }
                }
                if &next != current {
                    changes.insert((row, col), next);
                    if changes.len() > 100_000 {
                        return Err("選択範囲が大きすぎます".into());
                    }
                }
            }
            return Ok(());
        }
        return Err("選択範囲が大きすぎます".into());
    }
    if matches!(
        preset,
        BorderPreset::InsideHorizontal | BorderPreset::InsideVertical
    ) {
        let horizontal = preset == BorderPreset::InsideHorizontal;
        let last_row = if horizontal { z - 1 } else { z };
        let last_column = if horizontal { d } else { d - 1 };
        let mut merges = MergeRows::new(&sheet.merges);
        for r in a..=last_row {
            let mut covered: Vec<_> = merges
                .at(r)
                .filter_map(|(_, left, bottom, right)| {
                    let end = if horizontal { right } else { right - 1 };
                    ((!horizontal || bottom > r) && left <= end && left <= last_column && end >= b)
                        .then_some((left, end))
                })
                .collect();
            covered.sort_unstable();
            let mut covered = covered.into_iter().peekable();
            for c in b..=last_column {
                while covered.peek().is_some_and(|&(_, right)| right < c) {
                    covered.next();
                }
                if covered.peek().is_some_and(|&(left, _)| left <= c) {
                    continue;
                }
                if horizontal {
                    pending_borders(sheet, changes, r, c).bottom = line.clone();
                    pending_borders(sheet, changes, r + 1, c).top = line.clone();
                } else {
                    pending_borders(sheet, changes, r, c).right = line.clone();
                    pending_borders(sheet, changes, r, c + 1).left = line.clone();
                }
            }
        }
        return Ok(());
    }
    use BorderPreset::{All, Bottom, Left, None as NoBorder, Outer, Right, Top};
    let all = matches!(preset, All | NoBorder);
    let left = matches!(preset, All | Outer | NoBorder)
        || preset == if sheet.right_to_left { Right } else { Left };
    let right = matches!(preset, All | Outer | NoBorder)
        || preset == if sheet.right_to_left { Left } else { Right };
    let top = matches!(preset, All | Outer | NoBorder | Top);
    let bottom = matches!(preset, All | Outer | NoBorder | Bottom);
    let value = if preset == NoBorder { None } else { line };
    let horizontal = |enabled, row| {
        (enabled && !all)
            .then_some(b..=d)
            .into_iter()
            .flatten()
            .map(move |column| (row, column))
    };
    let vertical = |enabled, column| {
        (enabled && !all)
            .then_some(a..=z)
            .into_iter()
            .flatten()
            .map(move |row| (row, column))
    };
    let perimeter = horizontal(top, a)
        .chain(horizontal(bottom, z))
        .chain(vertical(left, b))
        .chain(vertical(right, d));
    let interior = all
        .then_some(a..=z)
        .into_iter()
        .flatten()
        .flat_map(move |r| (b..=d).map(move |c| (r, c)));
    let mut merges = MergeRows::new(&sheet.merges);
    let mut merge_row = 0;
    let mut row_merges = Vec::new();
    for (r, c) in perimeter.chain(interior) {
        let sides = [
            left && (all || c == b),
            right && (all || c == d),
            top && (all || r == a),
            bottom && (all || r == z),
        ];
        if !sides.into_iter().any(|side| side)
            || (value.is_none()
                && sheet
                    .cell_style(r, c)
                    .is_none_or(|style| style.borders == CellBorders::default()))
        {
            continue;
        }
        // All adds edges between logical cells, including merged cells.
        if preset == All && r != merge_row {
            merge_row = r;
            row_merges.clear();
            row_merges.extend(merges.at(r));
            row_merges.sort_unstable_by_key(|&(_, left, _, _)| left);
            row_merges.reverse();
        }
        while row_merges.last().is_some_and(|&(_, _, _, right)| right < c) {
            row_merges.pop();
        }
        let visible = match row_merges.last() {
            Some(&(top, left, bottom, right)) if left <= c => {
                [c == left, c == right, r == top, r == bottom]
            }
            _ => [true; 4],
        };
        let edges = pending_borders(sheet, changes, r, c);
        for ((set, visible), edge) in sides.into_iter().zip(visible).zip([
            &mut edges.left,
            &mut edges.right,
            &mut edges.top,
            &mut edges.bottom,
        ]) {
            if set {
                *edge = if visible { value.clone() } else { None };
            }
        }
        if preset == NoBorder {
            edges.diagonal = None;
            edges.diagonal_up = false;
            edges.diagonal_down = false;
        }
    }
    // A neighboring cell can contribute the shared edge through an inherited style.
    for r in (a..=z).take(if left || right { rows as usize } else { 0 }) {
        if left
            && b > 1
            && border_state(sheet, changes, r, b - 1)
                .is_some_and(|edges| edges.right.is_some())
        {
            pending_borders(sheet, changes, r, b - 1).right = None;
        }
        if right
            && d < 16_384
            && border_state(sheet, changes, r, d + 1)
                .is_some_and(|edges| edges.left.is_some())
        {
            pending_borders(sheet, changes, r, d + 1).left = None;
        }
    }
    for c in (b..=d).take(if top || bottom { columns as usize } else { 0 }) {
        if top
            && a > 1
            && border_state(sheet, changes, a - 1, c)
                .is_some_and(|edges| edges.bottom.is_some())
        {
            pending_borders(sheet, changes, a - 1, c).bottom = None;
        }
        if bottom
            && z < 1_048_576
            && border_state(sheet, changes, z + 1, c)
                .is_some_and(|edges| edges.top.is_some())
        {
            pending_borders(sheet, changes, z + 1, c).top = None;
        }
    }
    Ok(())
}

fn pending_borders<'a>(
    sheet: &Sheet,
    changes: &'a mut BTreeMap<(u32, u32), CellBorders>,
    row: u32,
    col: u32,
) -> &'a mut CellBorders {
    changes.entry((row, col)).or_insert_with(|| {
        sheet
            .cell_style(row, col)
            .map(|style| style.borders.clone())
            .unwrap_or_default()
    })
}

fn changed_borders(
    sheet: &Sheet,
    mut changes: BTreeMap<(u32, u32), CellBorders>,
) -> BTreeMap<(u32, u32), CellBorders> {
    let default = CellBorders::default();
    changes.retain(|&(row, col), next| {
        let current = sheet
            .cell_style(row, col)
            .map_or(&default, |style| &style.borders);
        next != current
    });
    changes
}

#[test]
fn large_outline_borders_only_create_cells_on_the_affected_edges() {
    let mut sheet = Sheet::new("罫線");
    let line = CellBorder {
        style: "thin".into(),
        color: [90, 60, 30],
    };
    apply_borders(
        &mut sheet,
        (2, 2, 401, 301),
        BorderPreset::Outer,
        line.clone(),
    )
    .unwrap();
    assert_eq!(sheet.cells.len(), 1396);
    assert!(sheet.cell(3, 3).is_none());
    assert_eq!(
        sheet.cell(401, 301).unwrap().style.borders.bottom,
        Some(line.clone())
    );
    let neighbor = sheet.ensure_cell(1, 2);
    neighbor.style.borders.top = Some(line.clone());
    neighbor.style.borders.bottom = Some(line.clone());
    let fill = [242, 237, 249];
    sheet.ensure_cell(2, 2).style.fill = Some(fill);
    sheet.row_styles.entry(30).or_default().borders.top = Some(line.clone());
    sheet.column_styles.entry(302).or_default().borders.right = Some(line.clone());
    apply_borders(
        &mut sheet,
        (2, 2, 401, 301),
        BorderPreset::None,
        line.clone(),
    )
    .unwrap();
    assert_eq!(sheet.cells.len(), 1695);
    assert!(sheet.cell(3, 3).is_none());
    assert_eq!(
        sheet.cell(30, 150).unwrap().style.borders,
        CellBorders::default()
    );
    assert!(sheet.cell(30, 302).is_none());
    assert_eq!(
        sheet.cell_style(30, 1).unwrap().borders.top,
        Some(line.clone())
    );
    assert_eq!(
        sheet.cell_style(31, 302).unwrap().borders.right,
        Some(line.clone())
    );
    assert_eq!(sheet.cell(2, 2).unwrap().style.fill, Some(fill));
    assert_eq!(
        sheet.cell(2, 2).unwrap().style.borders,
        CellBorders::default()
    );
    let neighbor = &sheet.cell(1, 2).unwrap().style.borders;
    assert_eq!(neighbor.top, Some(line.clone()));
    assert!(neighbor.bottom.is_none());
    let mut column = Sheet::new("列");
    apply_borders(
        &mut column,
        (1, 3, 1_048_576, 3),
        BorderPreset::Top,
        line.clone(),
    )
    .unwrap();
    assert_eq!(column.cells.len(), 1);
    assert_eq!(
        column.cell(1, 3).unwrap().style.borders.top,
        Some(line.clone())
    );
    assert!(apply_borders(&mut column, (1, 3, 1_048_576, 3), BorderPreset::Left, line).is_err());
}

#[test]
fn all_borders_follow_merged_perimeters() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.merges.push("B2:C3".into());
    let line = CellBorder {
        style: "thin".into(),
        color: [0, 0, 0],
    };
    sheet.ensure_cell(2, 2).style.borders.bottom = Some(line.clone());

    apply_borders(&mut sheet, (2, 3, 3, 4), BorderPreset::All, line.clone()).unwrap();

    for (row, col, expected) in [
        (2, 2, [true, false, true, false]),
        (2, 3, [false, true, true, false]),
        (3, 2, [true, false, false, true]),
        (3, 3, [false, true, false, true]),
        (2, 4, [true; 4]),
        (3, 4, [true; 4]),
    ] {
        let borders = &sheet.cell_style(row, col).unwrap().borders;
        assert_eq!(
            [&borders.left, &borders.right, &borders.top, &borders.bottom]
                .map(Option::as_ref),
            expected.map(|present| present.then_some(&line))
        );
    }
}

#[test]
fn individual_perimeter_borders_preserve_unrelated_edges() {
    for rtl in [false, true] {
        let mut sheet = Sheet::new("罫線");
        sheet.right_to_left = rtl;
        sheet.merges.push("B2:C3".into());
        let line = CellBorder {
            style: "thin".into(),
            color: [90, 60, 30],
        };
        sheet.ensure_cell(1, 2).style.borders.bottom = Some(line.clone());
        sheet.ensure_cell(2, 1).style.borders.right = Some(line.clone());
        sheet.ensure_cell(2, 4).style.borders.left = Some(line.clone());
        apply_borders(&mut sheet, (2, 2, 2, 2), BorderPreset::Top, line.clone()).unwrap();
        assert!(sheet.cell(1, 2).unwrap().style.borders.bottom.is_none());
        for col in [2, 3] {
            assert_eq!(
                sheet.cell(2, col).unwrap().style.borders.top.as_ref(),
                Some(&line)
            );
        }
        assert!(sheet.cell(2, 1).unwrap().style.borders.right.is_some());
        assert!(sheet.cell(2, 4).unwrap().style.borders.left.is_some());
        let left = if rtl {
            BorderPreset::Right
        } else {
            BorderPreset::Left
        };
        let right = if rtl {
            BorderPreset::Left
        } else {
            BorderPreset::Right
        };
        apply_borders(&mut sheet, (2, 2, 2, 2), left, line.clone()).unwrap();
        assert!(sheet.cell(2, 1).unwrap().style.borders.right.is_none());
        assert!(sheet.cell(2, 4).unwrap().style.borders.left.is_some());
        apply_borders(&mut sheet, (2, 2, 2, 2), right, line.clone()).unwrap();
        assert!(sheet.cell(2, 4).unwrap().style.borders.left.is_none());
        assert_eq!(
            sheet.cell(3, 2).unwrap().style.borders.left.as_ref(),
            Some(&line)
        );
        assert_eq!(
            sheet.cell(3, 3).unwrap().style.borders.right.as_ref(),
            Some(&line)
        );
    }
}

#[test]
fn double_borders_keep_both_strokes_inside_the_print_margin() {
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "A1".into();
    sheet.print.fit_width = false;
    sheet.print.grid = true;
    sheet.gridline_color = Some([0, 0, 255]);
    let cell = sheet.ensure_cell(1, 1);
    cell.style.borders.top = Some(CellBorder {
        style: "double".into(),
        color: [145, 22, 96],
    });
    book.recalculate();
    let check = |book: &Document, format: &str| {
        let Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        let pages = crate::layout::pages(book, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1, "{format}");
        let mut strokes: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    stroke: Some(stroke),
                    ..
                } if stroke.color == [145, 22, 96, 255] => match commands.as_slice() {
                    [PathCommand::Move([_, y]), PathCommand::Line([_, y2])] if y == y2 => Some(*y),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        strokes.sort_by(f32::total_cmp);
        assert_eq!(
            strokes,
            [margins.top + 0.25, margins.top + 1.75],
            "{format}"
        );
        assert!(
            pages[0].draws.iter().any(|draw| matches!(
                draw,
                Draw::Line { x, x2, width, color: [0, 0, 255], .. }
                    if x == x2 && (*x - *width / 2. - margins.left).abs() <= 0.001
            )),
            "{format}: the colored gridline was clipped at the left margin"
        );
    };
    check(&book, "in memory");
    for extension in ["xls", "xlsx"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-print-double-border-{}.{extension}",
            new_chart_id()
        ));
        crate::formats::save(&mut book.clone(), &path).unwrap();
        let reopened = crate::formats::open(&path);
        std::fs::remove_file(&path).unwrap();
        check(&reopened.unwrap(), extension);
    }
}

#[test]
fn short_double_border_segments_keep_both_strokes_separate_at_the_margin() {
    let mut sheet = Sheet::new("印刷");
    let border = CellBorder {
        style: "double".into(),
        color: [145, 22, 96],
    };
    let borders = &mut sheet.ensure_cell(1, 1).style.borders;
    borders.top = Some(border.clone());
    borders.left = Some(border);
    let extent = 0.005;
    let draws = sheet_draws_with_print_options(
        (&sheet, &mut MergeRows::new(&sheet.merges)),
        &[(1, 0., extent)],
        &[(1, 0., extent)],
        &mut TextEngine::default(),
        1.,
        false,
        CellPrintOptions {
            print_bounds: Some([0., 0., 20., 20.]),
            ..CellPrintOptions::editing(&sheet)
        },
    );
    for axis in 0..2 {
        let mut positions: Vec<_> = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    stroke: Some(stroke),
                    ..
                } if stroke.color == [145, 22, 96, 255] => match commands.as_slice() {
                    [PathCommand::Move(start), PathCommand::Line(end)]
                        if start[axis] == end[axis] => Some(start[axis]),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        positions.sort_by(f32::total_cmp);
        assert_eq!(positions, [0.25, 1.75]);
    }
}

#[test]
fn clearing_a_shared_inherited_border_removes_it_from_the_correct_print_page() {
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    let color = [145, 22, 96];
    let line = CellBorder {
        style: "thick".into(),
        color,
    };
    let mut inherited = Cell::default().style;
    inherited.borders.right = Some(line.clone());
    sheet.column_styles.insert(1, inherited);
    sheet.print.range = "A1:B2".into();
    sheet.print.fit_width = false;
    sheet.print.row_breaks.push(1);
    apply_borders(sheet, (2, 2, 2, 2), BorderPreset::None, line).unwrap();
    assert!(sheet.cell(2, 2).is_none());
    book.recalculate();

    let has_border = |page: &crate::layout::Page| {
        page.draws.iter().any(|draw| {
            matches!(draw, Draw::Path { stroke: Some(stroke), .. }
                if stroke.color == [color[0], color[1], color[2], 255])
        })
    };
    let check = |book: &Document, format| {
        let pages = crate::layout::pages(book, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2, "{format}");
        assert!(
            has_border(&pages[0]),
            "{format}: first page lost its border"
        );
        assert!(
            !has_border(&pages[1]),
            "{format}: second page regained its border"
        );
    };
    check(&book, "in memory");
    for extension in ["xls", "xlsx"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-inherited-border-{}.{extension}",
            crate::model::new_chart_id()
        ));
        crate::formats::save(&mut book.clone(), &path).unwrap();
        let reopened = crate::formats::open(&path);
        std::fs::remove_file(&path).unwrap();
        check(&reopened.unwrap(), extension);
    }
}

/// Computes heights from the same shaping metrics used by screen, PDF and printing.
pub fn autofit_rows(
    sheet: &mut Sheet,
    first: u32,
    last: u32,
    engine: &mut TextEngine,
) -> crate::Result<()> {
    autofit_row_spans(sheet, &[(first, last)], engine)
}

pub(crate) fn autofit_row_spans(
    sheet: &mut Sheet,
    spans: &[(u32, u32)],
    engine: &mut TextEngine,
) -> crate::Result<()> {
    if spans.iter().any(|&(a,z)| a == 0 || a > z || z > 1_048_576)
        || spans.iter().map(|&(a,z)| u64::from(z - a + 1)).sum::<u64>() > 100_001
    {
        return Err("行範囲が不正です".into());
    }
    fit_row_heights(sheet, engine, spans.iter().flat_map(|&(a,z)| a..=z), false, false)
}

pub(crate) fn refresh_automatic_row_heights(
    sheet: &mut Sheet,
    engine: &mut TextEngine,
) -> crate::Result<()> {
    let mut rows = conditional_alignment_autofit_rows(sheet);
    rows.extend(
        sheet
            .automatic_row_heights
            .iter()
            .filter_map(|(&row, height)| (sheet.heights.get(&row) == Some(height)).then_some(row)),
    );
    if rows.is_empty() {
        return Ok(());
    }
    fit_row_heights(sheet, engine, rows, false, true)
}

pub(crate) fn refresh_automatic_dimensions(
    sheet: &mut Sheet,
    engine: &mut TextEngine,
) -> crate::Result<()> {
    grow_automatic_column_widths(sheet, engine)?;
    refresh_automatic_row_heights(sheet, engine)?;
    reconcile_rotated_wrap_dimensions(sheet, engine, refresh_automatic_row_heights)
}

fn reconcile_rotated_wrap_dimensions(
    sheet: &mut Sheet,
    engine: &mut TextEngine,
    mut fit_rows: impl FnMut(&mut Sheet, &mut TextEngine) -> crate::Result<()>,
) -> crate::Result<()> {
    if sheet.automatic_column_widths.is_empty() || sheet.automatic_row_heights.is_empty() {
        return Ok(());
    }
    let coupled = |cell: &Cell| {
        cell.style.wrap && !matches!(cell.style.text_rotation, 0 | 255) && can_grow_column(cell)
    };
    if !sheet
        .cells
        .values()
        .chain(sheet.pivot_missing_cells.values())
        .chain(sheet.conditional_cells.values())
        .any(coupled)
    {
        return Ok(());
    }
    // Shorter rows can introduce more lines in rotated text, requiring more
    // columns of glyphs. Refit automatic widths against the updated height.
    for _ in 0..4 {
        if !grow_columns(sheet, engine, coupled)? {
            break;
        }
        fit_rows(sheet, engine)?;
    }
    Ok(())
}

fn conditional_alignment_autofit_rows(sheet: &Sheet) -> BTreeSet<u32> {
    sheet
        .conditional_cells
        .iter()
        .filter_map(|(addr, cell)| {
            let (row, col) = parse_address(addr)?;
            let base = sheet.cell_with_defaults(row, col)?;
            let style = &cell.style;
            let original = &base.style;
            let changes_height = style.wrap != original.wrap
                || style.text_rotation != original.text_rotation
                || style.shrink_to_fit != original.shrink_to_fit
                || (style.wrap || style.text_rotation != 0)
                    && (style.horizontal != original.horizontal
                        || style.indent != original.indent
                        || style.reading_order != original.reading_order
                        || cell.relative_indent != 0);
            if !changes_height || cell.display.is_empty() {
                return None;
            }
            sheet.first_autofit_row_for_cell(row, col)
        })
        .collect()
}

pub(crate) fn fit_loaded_cell_layout(
    sheets: &mut [Sheet],
    package: Option<&crate::formats::Package>,
) -> crate::Result<()> {
    let new_engine = || {
        let mut engine = TextEngine::default();
        let language = package.and_then(crate::formats::Package::document_language);
        engine.set_document_language(language.as_deref());
        engine
    };
    let mut engine = None;
    for sheet in sheets {
        let visible_phonetics = |cell: &Cell| cell.show_phonetic && cell.has_current_phonetic();
        if !sheet.automatic_column_widths.is_empty() && sheet.cells.values().any(visible_phonetics)
        {
            grow_columns(sheet, engine.get_or_insert_with(new_engine), |cell| {
                visible_phonetics(cell) && can_grow_column(cell)
            })?;
        }
        let mut rows = conditional_alignment_autofit_rows(sheet);
        rows.extend(
            sheet
                .cells
                .iter()
                .filter(|(_, cell)| visible_phonetics(cell))
                .filter_map(|(address, _)| parse_address(address))
                .filter_map(|(row, col)| sheet.first_autofit_row_for_cell(row, col)),
        );
        rows.extend(sheet.cells.iter().filter_map(|(address, cell)| {
            let runs = cell.current_rich_text(&cell.display)?;
            if !runs.iter().any(|run| {
                run.size
                    .is_some_and(|size| size.is_finite() && size > cell.style.size)
            }) {
                return None;
            }
            let (row, col) = parse_address(address)?;
            sheet.first_autofit_row_for_cell(row, col)
        }));
        if !rows.is_empty() {
            let engine = engine.get_or_insert_with(new_engine);
            let fit = |sheet: &mut Sheet, engine: &mut TextEngine| {
                fit_row_heights(sheet, engine, rows.iter().copied(), true, true)
            };
            fit(sheet, engine)?;
            reconcile_rotated_wrap_dimensions(sheet, engine, fit)?;
        }
    }
    Ok(())
}

#[test]
fn automatic_columns_refit_after_rotated_wrapped_rows_change_height() {
    let mut sheet = Sheet::new("Sheet");
    sheet.heights.insert(1, 200.);
    sheet.automatic_row_heights.insert(1, 200.);
    sheet.widths.extend([(1, 27.), (2, 27.)]);
    sheet.automatic_column_widths.insert(1, 27.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "東京 日本橋 大阪 京都 横浜".into();
    cell.display = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.style.wrap = true;
    cell.style.text_rotation = 90;
    cell.show_phonetic = true;
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょう".into(),
    }];
    let mut engine = TextEngine::default();
    let mut single_pass = sheet.clone();
    grow_automatic_column_widths(&mut single_pass, &mut engine).unwrap();
    refresh_automatic_row_heights(&mut single_pass, &mut engine).unwrap();
    refresh_automatic_dimensions(&mut sheet, &mut engine).unwrap();
    assert!(sheet.row_height(1) < 200.);
    assert!(sheet.column_width(1) > single_pass.column_width(1));
    assert_eq!(sheet.column_width(2), 27.);
    let column = sheet.column_width(1);
    grow_automatic_column_widths(&mut sheet, &mut engine).unwrap();
    assert_eq!(sheet.column_width(1), column);
}

#[test]
fn opening_a_workbook_fits_large_inline_text_in_automatic_rows() {
    let mut sheet = Sheet::new("Sheet");
    let original_height = sheet.default_row_height;
    sheet.heights.extend([(2, 10.), (3, 10.)]);
    sheet.automatic_row_heights.insert(3, 10.);
    for row in 1..=3 {
        let cell = sheet.ensure_cell(row, 1);
        cell.input = "ab".into();
        cell.display.clone_from(&cell.input);
        cell.original_input = Some(cell.input.clone());
        cell.rich_text_runs.push(CellTextRun {
            range: 1..2,
            size: Some(30.),
            ..Default::default()
        });
    }
    let mut custom = sheet.clone();
    custom.default_row_height_custom = Some(true);
    fit_loaded_cell_layout(std::slice::from_mut(&mut sheet), None).unwrap();
    fit_loaded_cell_layout(std::slice::from_mut(&mut custom), None).unwrap();
    assert!(sheet.row_height(1) >= 30.);
    assert_eq!(sheet.automatic_row_heights[&1], sheet.row_height(1));
    assert_eq!(sheet.row_height(2), 10.);
    assert_eq!(custom.row_height(1), original_height);
    assert!(sheet.row_height(3) >= 30.);
    assert_eq!(custom.row_height(3), sheet.row_height(3));
}

fn fit_row_heights(
    sheet: &mut Sheet,
    engine: &mut TextEngine,
    rows: impl IntoIterator<Item = u32>,
    grow_only: bool,
    expand_phonetics: bool,
) -> crate::Result<()> {
    let minimum = if sheet.default_row_height == 0. {
        15.
    } else {
        sheet.default_row_height
    };
    if !minimum.is_finite() || !(0.1..=409.5).contains(&minimum) {
        return Err("既定の行高が自動調整の範囲外です".into());
    }
    let merges = sheet
        .merges
        .iter()
        .filter_map(|m| range(m))
        .collect::<Vec<_>>();
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|&row| !sheet.row_hidden(row))
        .collect();
    if rows.is_empty() {
        return Ok(());
    }
    let merged_owners: BTreeSet<_> = merges
        .iter()
        .filter_map(|&(first, column, last, _)| {
            let index = rows.partition_point(|&row| row < first);
            (first < last && rows.get(index).is_some_and(|&row| row <= last))
                .then_some((first, column))
        })
        .collect();
    let mut heights = BTreeMap::<u32, f32>::new();
    if grow_only {
        for &row in &rows {
            if let Some(&height) = sheet.heights.get(&row) {
                heights.insert(row, height.max(minimum));
            }
        }
    }
    let mut merged_heights = Vec::new();
    let normal_spaces = normal_indent_spaces(sheet, engine);
    let options = CellPrintOptions::editing(sheet);
    for (addr, cell) in cells_with_pivot_captions(sheet) {
        let Some((r, c)) = parse_address(addr) else {
            continue;
        };
        if rows.binary_search(&r).is_err() && !merged_owners.contains(&(r, c)) {
            continue;
        }
        let merged = merges
            .iter()
            .find(|&&(a, b, z, d)| a <= r && r <= z && b <= c && c <= d);
        let (last, width) = if let Some(&&(a, b, z, d)) = merged.as_ref() {
            let first_selected = rows.partition_point(|&row| row < a);
            if r != a || c != b || rows.get(first_selected).is_none_or(|&row| row > z) {
                continue;
            }
            (z, sheet.column_span_width(b, d.saturating_add(1)))
        } else {
            if rows.binary_search(&r).is_err() {
                continue;
            }
            (r, sheet.column_width(c))
        };
        if width <= 0. {
            continue;
        }
        let cell = sheet.display_cell(r, c).unwrap_or(cell);
        let icon = sheet.conditional_icons.get(addr);
        let width = if merged.is_none()
            && icon.is_none_or(|icon| icon.family == IconFamily::None && icon.show_value)
            && let Some((first, last)) = viewport_alignment_span(sheet, r, c, &merges)
            && first == c
        {
            sheet.column_span_width(first, last + 1)
        } else {
            width
        };
        let size = icon
            .filter(|icon| icon.family != IconFamily::None)
            .map(|_| icons::size(width, f32::INFINITY, 1.));
        let text_height = if options.shows_value(cell)
            && icon.is_none_or(|icon| icon.show_value)
            && sheet
                .conditional_bars
                .get(addr)
                .is_none_or(|bar| bar.show_value)
        {
            let inset = size.map_or(0., |size| icons::inset(size, 1.));
            required_height_in(
                &options.display_cell(cell),
                engine,
                (width - inset).max(0.),
                sheet.date_system,
                normal_spaces,
            )
        } else {
            0.
        };
        let height = text_height.max(size.map_or(0., icons::minimum_height));
        if last == r {
            let old = heights.entry(r).or_insert(minimum);
            *old = old.max(height.min(409.5));
        } else {
            let expand = expand_phonetics && cell.show_phonetic && cell.has_current_phonetic();
            merged_heights.push((r, last, height, expand));
        }
    }
    merged_heights.sort_by_key(|&(first, last, _, _)| (last - first, first));
    for (first, last, required, expand) in merged_heights {
        let mut selected = rows
            [rows.partition_point(|&row| row < first)..rows.partition_point(|&row| row <= last)]
            .to_vec();
        let current = |row: u32| heights.get(&row).copied().unwrap_or(minimum);
        let actual = sheet.row_span_height_precise(first, last + 1);
        let adjusted = actual
            + selected
                .iter()
                .map(|&row| f64::from(current(row)) - f64::from(sheet.row_height(row).max(0.)))
                .sum::<f64>();
        let mut deficit = (f64::from(required) - adjusted) as f32;
        if deficit <= 0. {
            continue;
        }
        // Allocate the same increment where possible, handling rows closest
        // to Excel's height limit first so their unused share is redistributed.
        selected.sort_by(|&a, &b| current(b).total_cmp(&current(a)));
        let count = selected.len();
        for (index, row) in selected.into_iter().enumerate() {
            let height = heights.entry(row).or_insert(minimum);
            let extra = (deficit / (count - index) as f32).min((409.5 - *height).max(0.));
            *height += extra;
            deficit -= extra;
        }
        if expand && deficit > 0. {
            for row in first..=last {
                if rows.binary_search(&row).is_ok()
                    || !sheet.row_height_is_automatic(row)
                {
                    continue;
                }
                let height = sheet.row_height(row);
                if height <= 0. || height >= 409.5 {
                    continue;
                }
                let new_height = (height + deficit).min(409.5);
                sheet.heights.insert(row, new_height);
                sheet.automatic_row_heights.insert(row, new_height);
                deficit -= new_height - height;
                if deficit <= 0.01 {
                    break;
                }
            }
        }
    }
    for r in rows {
        let height = heights.get(&r).copied().unwrap_or(minimum);
        if grow_only && height <= sheet.row_height(r) {
            continue;
        }
        sheet.heights.insert(r, height);
        sheet.automatic_row_heights.insert(r, height);
    }
    Ok(())
}

/// Fit visible columns to their formatted contents, including merged spans.
pub fn autofit_columns(
    sheet: &mut Sheet,
    first: u32,
    last: u32,
    engine: &mut TextEngine,
) -> crate::Result<()> {
    autofit_column_spans(sheet, &[(first, last)], engine)
}

pub(crate) fn autofit_column_spans(
    sheet: &mut Sheet,
    spans: &[(u32, u32)],
    engine: &mut TextEngine,
) -> crate::Result<()> {
    if spans.iter().any(|&(a,z)| a == 0 || a > z || z > 16_384) {
        return Err("列範囲が不正です".into());
    }
    let selected: BTreeSet<_> = spans.iter().flat_map(|&(a,z)| a..=z).collect();
    let zero_default = sheet.default_column_width == 0.;
    if !zero_default && !(MIN_COLUMN_WIDTH..=MAX_COLUMN_WIDTH).contains(&sheet.default_column_width)
    {
        return Err("既定の列幅が自動調整の範囲外です".into());
    }
    let can_fit = |col| !zero_default || sheet.column_width(col) > 0.;
    let mut widths = measure_column_widths(
        sheet,
        engine,
        |_, _, col| selected.contains(&col) && can_fit(col),
        true,
    )?;
    let columns: Vec<_> = selected.into_iter()
        .filter(|col| !sheet.hidden_columns.contains(col) && can_fit(*col))
        .collect();
    fit_merged_column_widths(sheet, engine, &columns, false, |_| true, &mut widths)?;
    for c in columns {
        let width = widths.get(&c).copied().unwrap_or_else(|| {
            if zero_default {
                sheet.stored_column_width(c)
            } else {
                sheet.default_column_width
            }
        });
        sheet.widths.insert(c, width);
        if widths.contains_key(&c) {
            sheet.automatic_column_widths.insert(c, width);
        } else {
            sheet.automatic_column_widths.remove(&c);
        }
    }
    Ok(())
}

#[test]
fn autofit_visible_columns_with_zero_default_width() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_column_width = 0.;
    sheet.widths.extend([(2, 10.), (3, 30.)]);
    for col in 1..=2 {
        let cell = sheet.ensure_cell(1, col);
        cell.input = "Long text for column fitting".into();
        cell.display.clone_from(&cell.input);
    }
    autofit_columns(&mut sheet, 1, 3, &mut TextEngine::default()).unwrap();
    assert!(!sheet.widths.contains_key(&1));
    assert!(sheet.column_width(2) > 10.);
    assert_eq!(sheet.automatic_column_widths[&2], sheet.column_width(2));
    assert_eq!(sheet.column_width(3), 30.);
}

pub(crate) fn grow_automatic_column_widths(
    sheet: &mut Sheet,
    engine: &mut TextEngine,
) -> crate::Result<()> {
    grow_columns(sheet, engine, can_grow_column).map(|_| ())
}

fn grow_columns(
    sheet: &mut Sheet,
    engine: &mut TextEngine,
    includes_cell: impl Fn(&Cell) -> bool,
) -> crate::Result<bool> {
    if sheet.automatic_column_widths.is_empty() {
        return Ok(false);
    }
    let columns: Vec<_> = sheet
        .automatic_column_widths
        .iter()
        .filter_map(|(&col, width)| {
            (*width > 0.
                && sheet.widths.get(&col) == Some(width)
                && !sheet.hidden_columns.contains(&col))
            .then_some(col)
        })
        .collect();
    let mut widths = measure_column_widths(
        sheet,
        engine,
        |cell, _, col| includes_cell(cell) && columns.binary_search(&col).is_ok(),
        false,
    )?;
    fit_merged_column_widths(sheet, engine, &columns, true, includes_cell, &mut widths)?;
    let mut grew = false;
    for (col, width) in widths {
        if width > sheet.widths[&col] {
            sheet.widths.insert(col, width);
            sheet.automatic_column_widths.insert(col, width);
            grew = true;
        }
    }
    Ok(grew)
}

fn can_grow_column(cell: &Cell) -> bool {
    cell.value_type == 1
        || ((horizontal(cell) != "fill" || (cell.style.text_rotation == 0 && !cell.style.wrap))
            && cell.show_phonetic
            && cell.has_current_phonetic())
}

fn measure_column_widths(
    sheet: &Sheet,
    engine: &mut TextEngine,
    includes_cell: impl Fn(&Cell, u32, u32) -> bool,
    use_displayed_formulas: bool,
) -> crate::Result<BTreeMap<u32, f32>> {
    measure_columns_with(sheet, engine, includes_cell, use_displayed_formulas, |_, _, _, width| width)
}

fn measure_columns_with(
    sheet: &Sheet,
    engine: &mut TextEngine,
    includes_cell: impl Fn(&Cell, u32, u32) -> bool,
    use_displayed_formulas: bool,
    mut adjust_width: impl FnMut(&Cell, u32, u32, f32) -> f32,
) -> crate::Result<BTreeMap<u32, f32>> {
    let merges = merge_areas(sheet)?;
    let mut widths = BTreeMap::<u32, f32>::new();
    let mut options = CellPrintOptions::editing(sheet);
    options.show_formulas &= use_displayed_formulas;
    let view_scale = if use_displayed_formulas {
        sheet.column_view_scale()
    } else {
        1.
    };
    for (addr, stored) in cells_with_pivot_captions(sheet) {
        let Some((r, c)) = parse_address(addr) else {
            continue;
        };
        if sheet.hidden_columns.contains(&c)
            || sheet.row_hidden(r)
            || merges
                .iter()
                .any(|&(a, b, z, d)| a <= r && r <= z && b <= c && c <= d)
        {
            continue;
        }
        let cell = sheet.display_cell(r, c).unwrap_or(stored);
        if !includes_cell(cell, r, c) {
            continue;
        }
        let Some(w) = measured_cell_width(sheet, cell, addr, sheet.row_height(r), options, engine)?
        else {
            continue;
        };
        let w = (w / view_scale).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        if !w.is_finite() {
            return Err("列幅を計算できません".into());
        }
        let width = ((w / 0.75).ceil() * 0.75).min(MAX_COLUMN_WIDTH);
        let width = adjust_width(cell, r, c, width);
        let old = widths.entry(c).or_insert(MIN_COLUMN_WIDTH);
        *old = old.max(width);
    }
    Ok(widths)
}

fn cells_with_pivot_captions(sheet: &Sheet) -> impl Iterator<Item = (&String, &Cell)> {
    sheet.cells.iter().chain(
        sheet
            .pivot_missing_cells
            .iter()
            .filter(|(addr, _)| !sheet.cells.contains_key(*addr)),
    )
}

fn fit_merged_column_widths(
    sheet: &Sheet,
    engine: &mut TextEngine,
    columns: &[u32],
    grow_only: bool,
    includes_cell: impl Fn(&Cell) -> bool,
    widths: &mut BTreeMap<u32, f32>,
) -> crate::Result<()> {
    let mut spans = BTreeMap::<(u32, u32), f32>::new();
    let selected_in = |first, last| {
        &columns[columns.partition_point(|&col| col < first)
            ..columns.partition_point(|&col| col <= last)]
    };
    let mut options = CellPrintOptions::editing(sheet);
    options.show_formulas &= !grow_only;
    let view_scale = if grow_only {
        1.
    } else {
        sheet.column_view_scale()
    };
    for (row, left, bottom, right) in merge_areas(sheet)? {
        if selected_in(left, right).is_empty() {
            continue;
        }
        let Some(cell) = sheet.display_cell(row, left) else {
            continue;
        };
        if !includes_cell(cell) {
            continue;
        }
        let height = sheet.row_span_height(row, bottom + 1);
        if height <= 0. {
            continue;
        }
        let Some(required) =
            measured_cell_width(sheet, cell, &address(row, left), height, options, engine)?
        else {
            continue;
        };
        if !required.is_finite() {
            return Err("列幅を計算できません".into());
        }
        let width = spans.entry((right - left, left)).or_default();
        *width = width.max(required / view_scale);
    }
    let baseline = |col| {
        if grow_only || sheet.default_column_width == 0. {
            sheet.stored_column_width(col)
        } else {
            sheet.default_column_width
        }
    };
    if grow_only {
        for (&col, width) in widths.iter_mut() {
            *width = width.max(baseline(col));
        }
    }
    for ((span, left), required) in spans {
        let right = left + span;
        let mut selected = selected_in(left, right).to_vec();
        if !grow_only {
            for &col in &selected {
                widths.entry(col).or_insert_with(|| baseline(col));
            }
        }
        let current = |col| widths.get(&col).copied().unwrap_or_else(|| baseline(col));
        let occupied: f64 = (left..=right)
            .map(|col| {
                let width = if selected.binary_search(&col).is_ok() {
                    current(col)
                } else {
                    sheet.stored_column_width(col)
                };
                f64::from(width.max(0.))
            })
            .sum();
        let mut deficit = (f64::from(required) - occupied) as f32;
        if deficit <= 0. {
            continue;
        }
        selected.sort_by(|&a, &b| current(b).total_cmp(&current(a)));
        let count = selected.len();
        for (index, col) in selected.into_iter().enumerate() {
            let previous = widths.get(&col).copied().unwrap_or_else(|| baseline(col));
            if previous >= MAX_COLUMN_WIDTH {
                continue;
            }
            let needed = previous + deficit / (count - index) as f32;
            let next = ((needed / 0.75).ceil() * 0.75).min(MAX_COLUMN_WIDTH);
            widths.insert(col, next);
            deficit -= next - previous;
            if deficit <= 0. {
                break;
            }
        }
    }
    Ok(())
}

fn measured_cell_width(
    sheet: &Sheet,
    cell: &Cell,
    addr: &str,
    height: f32,
    options: CellPrintOptions<'_>,
    engine: &mut TextEngine,
) -> crate::Result<Option<f32>> {
    let shows_value = options.shows_value(cell);
    let cell = options.display_cell(cell);
    let icon = sheet.conditional_icons.get(addr);
    let size = icon
        .filter(|icon| icon.family != IconFamily::None)
        .map(|_| icons::size(f32::INFINITY, height, 1.));
    let has_text = shows_value
        && !cell.display.is_empty()
        && icon.is_none_or(|icon| icon.show_value)
        && sheet
            .conditional_bars
            .get(addr)
            .is_none_or(|bar| bar.show_value);
    if !has_text && size.is_none() {
        return Ok(None);
    }
    if has_text && (!cell.style.size.is_finite() || !(0.1..=1000.).contains(&cell.style.size)) {
        return Err("セルの文字サイズが自動調整の範囲外です".into());
    }
    let w = if has_text {
        let normal_spaces = if cell.style.indent != 0 || cell.relative_indent != 0 {
            normal_indent_spaces(sheet, engine)
        } else {
            None
        };
        let width = required_width(&cell, engine, sheet.date_system, normal_spaces);
        let width = fit_wrapped_rotated_column(&cell, engine, width, height, normal_spaces);
        width + size.map_or(0., |size| icons::inset(size, 1.))
    } else {
        size.map_or(0., icons::minimum_width)
    };
    Ok(Some(w))
}

fn merge_areas(sheet: &Sheet) -> crate::Result<Vec<PrintArea>> {
    sheet
        .merges
        .iter()
        .map(|m| range(m).ok_or_else(|| "結合範囲が不正です".into()))
        .collect()
}

fn required_width(
    cell: &Cell,
    engine: &mut TextEngine,
    system: DateSystem,
    normal_spaces: Option<f32>,
) -> f32 {
    let mut style = cell.style.clone();
    style.wrap = false;
    let align = horizontal(cell);
    let (text, rich_runs) = cell_text_for_layout(cell);
    let (w, h) = if let Some((_, height, width)) = shape_stacked_phonetic(engine, cell, &style, 0.)
    {
        (width, height)
    } else if !matches!(style.text_rotation, 0 | 255)
        && let Some((_, height, width)) =
            shape_rotated_phonetic(engine, cell, &style, 1_000_000., text_alignment(align))
    {
        (width, height)
    } else if style.text_rotation == 0
        && cell.show_phonetic
        && let Some((width, height)) = natural_horizontal_phonetic_size(cell, engine, &style)
    {
        (width, height)
    } else if supported_accounting_rotation(style.text_rotation)
        && let Some(parts) = AccountingLine::shape(cell, engine, &style, system)
    {
        (parts.width, parts.height)
    } else if !rich_runs.is_empty() {
        let mut natural = style.clone();
        natural.horizontal = "left".into();
        let (_, height, width) =
            engine.shape_rich_cell_lines(&text, &natural, &rich_runs, 1., [1_000_000., 0.], None);
        (width, height)
    } else {
        let (_, h, w) = metrics(engine, &text, &style, 1_000_000., None);
        (w, h)
    };
    let indent = if matches!(align, "left" | "right" | "distributed") {
        let sides = if align == "distributed" { 2. } else { 1. };
        indent_width(cell, &style, engine, normal_spaces) * sides
    } else {
        0.
    };
    let (sin, cos) = crate::layout::rotation_trig(cell_angle(style.text_rotation));
    w * cos.abs() + h * sin.abs() + indent + 4.
}

fn fit_wrapped_rotated_column(
    cell: &Cell,
    engine: &mut TextEngine,
    mut width: f32,
    height: f32,
    normal_spaces: Option<f32>,
) -> f32 {
    let style = &cell.style;
    let angle = cell_angle(style.text_rotation);
    if !style.wrap || style.text_rotation == 255 || angle == 0. {
        return width;
    }
    let align = horizontal(cell);
    let padding = 4.
        + match align {
            "left" | "right" => indent_width(cell, style, engine, normal_spaces),
            "distributed" => 2. * indent_width(cell, style, engine, normal_spaces),
            _ => 0.,
        };
    let (sine, cosine) = crate::layout::rotation_trig(angle);
    let natural = Style {
        horizontal: "left".into(),
        ..style.clone()
    };
    let rows = cell_layout_runs(cell, &cell.display);
    for _ in 0..8 {
        // The proposed column width can change the breaks in rotated text.
        let wrap = rotated_wrap_width(
            (width - padding).max(0.),
            (height - 2.).max(0.),
            sine,
            cosine,
        )
        .max(1.);
        let (_, h, w) = if let Some(layout) =
            shape_rotated_phonetic(engine, cell, &natural, wrap, Some(cosmic_text::Align::Left))
        {
            layout
        } else if rows.is_empty() {
            metrics(engine, &cell.display, &natural, wrap, None)
        } else {
            engine.shape_rich_cell_lines(&cell.display, &natural, &rows, 1., [wrap, 0.], None)
        };
        let needed = w * cosine.abs() + h * sine.abs() + padding;
        if needed <= width + 0.01 || width >= MAX_COLUMN_WIDTH {
            break;
        }
        width = needed.min(MAX_COLUMN_WIDTH);
    }
    width
}

fn natural_horizontal_phonetic_size(
    cell: &Cell,
    engine: &mut TextEngine,
    style: &Style,
) -> Option<(f32, f32)> {
    let (draws, height, base_width) = engine.shape_cell_phonetic(
        cell,
        &Style {
            horizontal: "left".into(),
            ..style.clone()
        },
        1_000_000.,
        Some(cosmic_text::Align::Left),
        None,
    )?;
    let width = draws.iter().fold(base_width, |width, draw| match draw {
        Draw::Glyph(glyph) => width.max(glyph.x + glyph.advance),
        _ => width,
    });
    Some((width, height))
}

fn phonetic_layout_width(
    cell: &Cell,
    engine: &mut TextEngine,
    style: &Style,
    base: f32,
    available: f32,
) -> f32 {
    natural_horizontal_phonetic_size(cell, engine, style)
        .map_or(base, |(width, _)| width.min(available).max(base))
        .max(1.)
}

#[test]
fn worksheet_and_print_render_positioned_dates_using_the_1904_epoch() {
    let mut doc = Document::new(Kind::Spreadsheet);
    doc.date_system = DateSystem::Excel1904;
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!();
    };
    let sheet = &mut sheets[0];
    sheet.widths.insert(1, 140.);
    sheet.print.range = "A1:A1".into();
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "1".into();
    cell.style.number_format = "_)yyyy-mm-dd*·".into();
    doc.recalculate();

    let Content::Sheets(sheets) = &doc.content else {
        unreachable!();
    };
    let mut engine = TextEngine::default();
    let editing = sheet_draws(
        &sheets[0],
        &[(1, 0., 20.)],
        &[(1, 0., 140.)],
        &mut engine,
        1.,
        false,
    );
    let pages = crate::layout::pages(&doc, &mut engine).unwrap();
    for draws in [editing.as_slice(), pages[0].draws.as_slice()] {
        let text: String = draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.starts_with("1904-01-02"), "{text:?}");
        assert!(text.matches('·').count() > 1, "{text:?}");
    }
}

#[test]
fn autofit_width_accounts_for_rich_text_at_each_orientation() {
    let mut cell = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        display: "東京".into(),
        rich_text_runs: vec![CellTextRun {
            range: "東".len().."東京".len(),
            size: Some(44.),
            font: None,
            text_language: None,
            font_charset: None,
            color: None,
            bold: None,
            italic: None,
            strike: None,
            underline: None,
            script: Default::default(),
        }],
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    for rotation in [0, 45, 255] {
        cell.style.text_rotation = rotation;
        let mut plain = cell.clone();
        plain.rich_text_runs.clear();
        let rich_width = required_width(&cell, &mut engine, DateSystem::default(), None);
        let plain_width = required_width(&plain, &mut engine, DateSystem::default(), None);
        assert!(
            rich_width > plain_width + 10.,
            "{rotation}: {rich_width}, {plain_width}"
        );
    }
}

#[test]
fn short_fixed_rows_keep_the_parent_visible_across_vertical_alignments() {
    let mut cell = Cell {
        input: "山".into(),
        original_input: Some("山".into()),
        display: "山".into(),
        phonetic_text: Some("やま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "やま".into(),
        }],
        show_phonetic: true,
        style: Style {
            size: 18.,
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    cell.phonetic_font = Some(Style {
        size: 14.,
        ..cell.default_phonetic_font()
    });
    let mut engine = TextEngine::default();
    let mut parent_baseline = |wrap, align: &str, height| {
        cell.style.wrap = wrap;
        cell.style.vertical = align.into();
        text_draws(&cell, &mut engine, [0., 0., 100., height], 1.)
            .into_iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    let bottom = parent_baseline(false, "bottom", 22.);
    assert!(bottom > 0. && bottom < 22.);
    for wrap in [false, true] {
        for alignment in ["top", "center", "distributed", "justify", "bottom"] {
            assert!(
                (parent_baseline(wrap, alignment, 22.) - bottom).abs() < 0.001,
                "wrap={wrap}, {alignment}"
            );
        }
        let top = parent_baseline(wrap, "top", 70.);
        let center = parent_baseline(wrap, "center", 70.);
        assert!(top < center && center < parent_baseline(wrap, "bottom", 70.));
    }
}

#[test]
fn uncontrolled_stacked_phonetics_run_from_the_top_right_of_the_cell() {
    let mut cell = Cell {
        input: "始山谷川".into(),
        original_input: Some("始山谷川".into()),
        display: "始山谷川".into(),
        phonetic_text: Some("やまかわ".into()),
        phonetic_runs: vec![
            PhoneticRun {
                start: 1,
                end: 2,
                text: "やま".into(),
            },
            PhoneticRun {
                start: 3,
                end: 4,
                text: "かわ".into(),
            },
        ],
        show_phonetic: true,
        style: Style {
            text_rotation: 255,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let mut positions = |cell: &Cell| {
        let (draws, _, _) = shape_stacked_phonetic(&mut engine, cell, &cell.style, 0.).unwrap();
        ["始", "や", "か"].map(|text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some((glyph.x, glyph.y)),
                    _ => None,
                })
                .unwrap()
        })
    };
    cell.phonetic_alignment = Some(PhoneticAlignment::Center);
    let centered = positions(&cell);
    cell.phonetic_alignment = Some(PhoneticAlignment::NoControl);
    let [base, first, next] = positions(&cell);
    assert_eq!(base, centered[0]);
    assert!(first.0 > base.0 && next.0 > base.0);
    assert!(first.1 < centered[1].1 && next.1 < centered[2].1);
    assert!(first.1 < next.1);
}

#[test]
fn stacked_phonetics_stay_to_the_right_of_upright_base_text() {
    let mut cell = Cell {
        input: "山川".into(),
        original_input: Some("山川".into()),
        display: "山川".into(),
        phonetic_text: Some("やま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "やま".into(),
        }],
        show_phonetic: true,
        style: Style {
            text_rotation: 255,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let width = required_width(&cell, &mut engine, DateSystem::default(), None);
    let draws = text_draws(&cell, &mut engine, [0., 0., 80., 80.], 1.);
    let glyph = |text: &str| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph("や").x > glyph("山").x);
    assert!(glyph("や").y < glyph("ま").y);
    assert!(glyph("ま").y < glyph("川").y);
    assert_eq!(glyph("山").rotation, 0.);
    assert_eq!(glyph("や").rotation, 0.);

    let reading_x = |cell: &Cell, engine: &mut TextEngine, width| {
        text_draws(cell, engine, [0., 0., width, 80.], 1.)
            .into_iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "や" => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    for (alignment, shift) in [("right", 3.), ("center", 1.5)] {
        cell.style.horizontal = alignment.into();
        let full = reading_x(&cell, &mut engine, width);
        let clipped = reading_x(&cell, &mut engine, width - 3.);
        assert!((full - clipped - shift).abs() < 0.01);
    }
    cell.style.horizontal = Style::default().horizontal;

    cell.phonetic_runs[0].end = 2;
    let spacing = |cell: &Cell, engine: &mut TextEngine| {
        let draws = text_draws(cell, engine, [0., 0., 80., 80.], 1.);
        let positions = ["や", "ま"].map(|text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        });
        positions[1] - positions[0]
    };
    let centered = spacing(&cell, &mut engine);
    cell.phonetic_alignment = Some(PhoneticAlignment::Distributed);
    assert!(spacing(&cell, &mut engine) > centered + cell.style.size);

    cell.style.shrink_to_fit = true;
    cell.style.wrap = false;
    cell.style.vertical = "distributed".into();
    cell.phonetic_runs[0].end = 1;
    let narrow = text_draws(&cell, &mut engine, [0., 0., width - 3., 80.], 1.);
    let narrow_y = |text| {
        narrow
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    assert!(narrow_y("川") - narrow_y("山") > 40.);
    assert!(narrow_y("ま") < narrow_y("川"));

    let base_size = |draws: &[Draw]| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.size),
                _ => None,
            })
            .unwrap()
    };
    assert!(base_size(&narrow) < cell.style.size);
    let tight_width = 4.25;
    let tight_draws = text_draws(&cell, &mut engine, [0., 0., tight_width, 80.], 1.);
    let factor = base_size(&tight_draws) / cell.style.size;
    let (_, natural_height, _) =
        shape_stacked_phonetic(&mut engine, &cell, &cell.style, 0.).unwrap();
    let measured_height = required_height(&cell, &mut engine, tight_width);
    assert!((measured_height - (natural_height * factor + 2.)).abs() < 0.01);
    cell.style.wrap = true;
    let wrapped = text_draws(&cell, &mut engine, [0., 0., width - 3., 80.], 1.);
    assert_eq!(base_size(&wrapped), cell.style.size);
    cell.style.wrap = false;

    cell.style.shrink_to_fit = false;
    cell.show_phonetic = false;
    assert!(width > required_width(&cell, &mut engine, DateSystem::default(), None));
    let mut sheet = Sheet::new("縦書き");
    sheet.cells.insert("A1".into(), cell);
    autofit_columns(&mut sheet, 1, 1, &mut engine).unwrap();
    let plain_width = sheet.widths[&1];
    sheet.ensure_cell(1, 1).show_phonetic = true;
    grow_automatic_column_widths(&mut sheet, &mut engine).unwrap();
    assert!(sheet.widths[&1] > plain_width);
    assert_eq!(sheet.widths[&1], sheet.automatic_column_widths[&1]);
}

#[test]
fn vertical_phonetic_shrink_keeps_mixed_script_ink_inside_the_cell() {
    let mut cell = Cell {
        input: "東京🦀".into(),
        original_input: Some("東京🦀".into()),
        display: "東京🦀".into(),
        phonetic_text: Some("とうきょう🦀".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 4,
            text: "とうきょう🦀".into(),
        }],
        show_phonetic: true,
        style: Style {
            wrap: false,
            shrink_to_fit: true,
            horizontal: "right".into(),
            vertical: "center".into(),
            size: 24.,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let [x, y, width, height] = [10., 20., 21., 44.];
    for rotation in [90, 180, 255] {
        cell.style.text_rotation = rotation;
        let draws = text_draws(&cell, &mut engine, [x, y, width, height], 1.);
        let mut has_reading = false;
        for draw in &draws {
            if let Draw::Glyph(glyph) = draw {
                has_reading |= glyph.unicode == "と";
                if let Some(corners) = engine.transformed_glyph_ink_corners(glyph, 4.) {
                    for [u, v] in corners {
                        assert!(
                            (x - 0.5..=x + width + 0.5).contains(&u),
                            "{}: {u}",
                            glyph.unicode
                        );
                        assert!(
                            (y - 0.5..=y + height + 0.5).contains(&v),
                            "{}: {v}",
                            glyph.unicode
                        );
                    }
                }
            }
        }
        assert!(has_reading);
    }
}

#[test]
fn formula_text_obeys_source_sheet_protection_across_sheets() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].name = "原価".into();
    ss[0].extended_sheet_lock = true;
    ss[0].ensure_cell(1, 1).input = "=123+456".into();
    ss[0].ensure_cell(1, 1).style.formula_hidden = true;
    ss[0].ensure_cell(2, 1).input = "=2+3".into();
    ss.push(Sheet::new("報告"));
    let report = &mut ss[1];
    report.ensure_cell(1, 1).input = "=_xlfn.FORMULATEXT('原価'!A1)".into();
    report.ensure_cell(2, 1).input = "=FORMULATEXT('原価'!A2)".into();
    report.ensure_cell(3, 1).input = "='原価'!A1*2".into();
    report.ensure_cell(4, 1).input = "=IFNA(FORMULATEXT('原価'!A1),0)".into();
    doc.recalculate();
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    assert_eq!(ss[1].cells["A1"].display, "#N/A");
    assert_eq!(ss[1].cells["A2"].display, "=2+3");
    assert_eq!(ss[1].cells["A3"].value, "1158");
    assert_eq!(ss[1].cells["A4"].value, "0");
    ss[0].extended_sheet_lock = false;
    doc.recalculate();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[1].cells["A1"].display, "=123+456");
}

#[test]
fn formula_view_uses_editor_spelling_for_grid_print_and_autofit() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.show_formulas = true;
    sheet.widths.insert(1, 160.);
    let stored = "=_xlfn.LET(_xlpm.qty,3,_xlpm.qty*2)";
    let visible = "=LET(qty,3,qty*2)";
    sheet.ensure_cell(1, 1).input = stored.into();
    doc.recalculate();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    let mut engine = TextEngine::default();
    let grid = sheet_draws(&ss[0], &[(1, 0., 32.)], &[(1, 0., 320.)], &mut engine, 1., false);
    let pages = crate::layout::pages(&doc, &mut engine).unwrap();
    for draws in [&grid, &pages[0].draws] {
        let text: String = draws.iter().filter_map(|draw| match draw {
            Draw::Glyph(g) => Some(g.unicode.as_str()),
            _ => None,
        }).collect();
        assert_eq!(text, visible);
    }
    let mut imported = ss[0].clone();
    let mut edited = imported.clone();
    edited.ensure_cell(1, 1).input = visible.into();
    for sheet in [&mut imported, &mut edited] {
        autofit_columns(sheet, 1, 1, &mut engine).unwrap();
    }
    assert_eq!(imported.column_width(1), edited.column_width(1));
    assert_eq!(imported.cells["A1"].input, stored);
    assert_eq!(imported.cells["A1"].display, "6");
}

#[test]
fn protected_formulas_render_results_in_grid_and_print_without_hiding_neighbors() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.sheet_protection = Some([1, 0, 0, 0]);
    sheet.show_formulas = true;
    sheet.ensure_cell(1, 1).input = "=123+456".into();
    sheet.ensure_cell(1, 1).style.formula_hidden = true;
    sheet.ensure_cell(1, 2).input = "=2+3".into();
    doc.recalculate();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    let mut engine = TextEngine::default();
    let grid = sheet_draws(&ss[0], &[(1, 0., 32.)], &[(1, 0., 150.), (2, 150., 150.)], &mut engine, 1., false);
    let pages = crate::layout::pages(&doc, &mut engine).unwrap();
    for draws in [&grid, &pages[0].draws] {
        let text: String = draws.iter().filter_map(|draw| match draw {
            Draw::Glyph(g) => Some(g.unicode.as_str()),
            _ => None,
        }).collect();
        assert!(text.contains("579") && text.contains("=2+3") && !text.contains("123+456"), "{text}");
    }
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].sheet_protection = None;
    assert!(CellPrintOptions::editing(&ss[0]).displays_formula(ss[0].cell(1, 1).unwrap()));
}

#[test]
fn opening_a_workbook_fits_visible_phonetics_in_automatic_rows() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.default_row_height_custom = Some(false);
    let default = sheet.default_row_height;
    sheet.show_formulas = true;
    sheet.widths.extend([(1, 24.), (2, 32.)]);
    sheet.automatic_column_widths.extend([(1, 24.), (2, 32.)]);
    sheet.ensure_cell(1, 2).input = "=2+3".into();
    sheet
        .heights
        .extend([(1, 10.), (2, 10.), (4, 10.), (6, 50.)]);
    sheet.automatic_row_heights.extend([(1, 10.), (6, 50.)]);
    sheet.merges.push("C4:D5".into());
    sheet.hidden_columns.insert(3);
    let colors = [[187, 21, 43], [23, 149, 61], [19, 47, 181], [120, 30, 160]];
    for row in 1..=4 {
        let cell = sheet.ensure_cell(row, if row == 4 { 3 } else { 1 });
        cell.input = "東京".into();
        cell.original_input = Some(cell.input.clone());
        cell.phonetic_text = Some("とうきょう".into());
        cell.phonetic_runs = vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }];
        cell.show_phonetic = row != 3;
        if row == 1 {
            cell.style.horizontal = "fill".into();
        }
        cell.phonetic_edited = true;
        cell.phonetic_font = Some(Style {
            size: if row == 4 { 22. } else { 11. },
            color: colors[row as usize - 1],
            ..Style::default()
        });
    }
    let taller = sheet.cell(1, 1).unwrap().clone();
    *sheet.ensure_cell(6, 1) = taller;
    let mut engine = TextEngine::default();
    for extension in ["xlsx", "xls"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-import-phonetic-row-{}.{extension}",
            new_chart_id()
        ));
        crate::formats::save(&mut doc.clone(), &path).unwrap();
        let book = crate::formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(!book.dirty);
        let Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        assert!(sheet.show_formulas, "{extension}");
        assert!(sheet.stored_column_width(1) > 24., "{extension}");
        // BIFF8 quantizes column widths in units of 1/256 of a digit.
        assert!(
            (sheet.stored_column_width(2) - 32.).abs() < 0.02,
            "{extension}"
        );
        assert_eq!(
            sheet.automatic_column_widths[&1],
            sheet.stored_column_width(1)
        );
        assert_eq!(
            sheet.automatic_column_widths[&2],
            sheet.stored_column_width(2)
        );
        assert_eq!(sheet.column_width(2), 2. * sheet.stored_column_width(2));
        assert!(sheet.row_height(1) > default, "{extension}");
        assert_eq!(sheet.automatic_row_heights[&1], sheet.row_height(1));
        assert_eq!(sheet.row_height(2), 10.);
        assert_eq!(sheet.row_height(3), default);
        assert_eq!(sheet.row_height(4), 10.);
        assert!(sheet.row_height(5) > default, "{extension}: merged reading");
        assert_eq!(sheet.row_height(6), 50.);
        assert!(!sheet.automatic_row_heights.contains_key(&2));
        assert!(!sheet.automatic_row_heights.contains_key(&3));

        let pages = crate::layout::pages(&book, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "="))
        );
        let (_, _, pixels) = engine.raster(&pages[0], 2.);
        let has_ink = |rgb: [u8; 3]| {
            pixels.chunks_exact(4).any(|pixel| {
                pixel[..3]
                    .iter()
                    .zip(rgb)
                    .all(|(&actual, expected)| actual.abs_diff(expected) <= 15)
            })
        };
        assert!(has_ink(colors[0]), "{extension}: visible reading");
        assert!(!has_ink(colors[2]), "{extension}: hidden reading");
        assert!(
            has_ink(colors[3]),
            "{extension}: merged reading in visible column"
        );
    }
}

#[test]
fn imported_phonetics_can_grow_a_later_row_in_a_vertical_merge() {
    let mut sheet = Sheet::new("結合");
    sheet.merges.push("A1:A5".into());
    sheet.hidden_rows.insert(2);
    sheet.heights.insert(1, 409.5);
    sheet.heights.insert(4, 10.);
    sheet.automatic_row_heights.insert(1, 409.5);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山".repeat(72);
    cell.display = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.show_phonetic = true;
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs.push(PhoneticRun {
        start: 0,
        end: 1,
        text: "やま".into(),
    });
    cell.style.text_rotation = 255;
    let mut custom = sheet.clone();
    custom.default_row_height_custom = Some(true);
    custom.heights.insert(3, 15.);
    custom.automatic_row_heights.insert(3, 15.);
    fit_loaded_cell_layout(std::slice::from_mut(&mut sheet), None).unwrap();
    fit_loaded_cell_layout(std::slice::from_mut(&mut custom), None).unwrap();
    assert_eq!(sheet.row_height(1), 409.5);
    assert_eq!(sheet.row_height(2), 0.);
    assert_eq!(sheet.row_height(3), 409.5);
    assert_eq!(sheet.row_height(4), 10.);
    assert!(sheet.row_height(5) > sheet.default_row_height);
    assert_eq!(sheet.automatic_row_heights[&3], sheet.row_height(3));
    assert_eq!(sheet.automatic_row_heights[&5], sheet.row_height(5));
    assert_eq!(custom.row_height(3), 409.5);
    assert_eq!(custom.row_height(5), custom.default_row_height);
    assert!(!custom.heights.contains_key(&5));
}

#[test]
fn cell_phonetic_decorations_use_the_reading_font() {
    let ruby_color = [173, 21, 49];
    let mut cell = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        display: "東京".into(),
        phonetic_text: Some("とうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }],
        show_phonetic: true,
        style: Style {
            size: 20.,
            underline: "single".into(),
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    for rotation in [0, 255] {
        cell.style.text_rotation = rotation;
        cell.phonetic_font = Some(Style {
            color: ruby_color,
            size: 10.,
            underline: "double".into(),
            strike: true,
            ..Style::default()
        });
        let draws = text_draws(&cell, &mut engine, [0., 0., 100., 100.], 1.);
        let reading_lines = draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Line { color, .. } if *color == ruby_color))
            .count();
        assert_eq!(reading_lines, if rotation == 0 { 3 } else { 15 });

        cell.phonetic_font = None;
        let draws = text_draws(&cell, &mut engine, [0., 0., 100., 100.], 1.);
        let base_lines = draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Line { .. }))
            .count();
        assert_eq!(base_lines, if rotation == 0 { 1 } else { 2 });
    }

    // Writing an alignment generates a font even when the reading uses the default.
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    cell.phonetic_alignment = Some(PhoneticAlignment::Center);
    cell.phonetic_edited = true;
    *sheets[0].ensure_cell(1, 1) = cell;
    document.recalculate();
    let saved = crate::formats::xlsx::write(&document).unwrap();
    let reopened = crate::formats::xlsx::read(saved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    assert_eq!(cell.style.underline, "single");
    let reading_font = cell.phonetic_font.as_ref().unwrap();
    assert_eq!(reading_font.underline, "none");
    assert!(!reading_font.strike);
}

#[test]
fn stacked_phonetics_keep_parent_positions_with_newlines_and_controls() {
    let mut engine = TextEngine::default();
    let position = |separator: &str, vertical: &str, engine: &mut TextEngine| {
        let text = format!("山{separator}川海");
        let start = 1 + separator.encode_utf16().count();
        let cell = Cell {
            input: text.clone(),
            display: text.clone(),
            original_input: Some(text),
            phonetic_text: Some("かわ".into()),
            phonetic_runs: vec![PhoneticRun {
                start,
                end: start + 1,
                text: "かわ".into(),
            }],
            show_phonetic: true,
            style: Style {
                text_rotation: 255,
                vertical: vertical.into(),
                ..Style::default()
            },
            ..Default::default()
        };
        let draws = text_draws(&cell, engine, [0., 0., 90., 100.], 1.);
        ["山", "川", "海", "か", "わ"].map(|text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        })
    };
    let lf = position("\n", "top", &mut engine);
    assert_eq!(lf, position("\r\n", "top", &mut engine));
    for vertical in ["justify", "distributed"] {
        let spaced = position("\r\n", vertical, &mut engine);
        assert_eq!(spaced[0], lf[0]);
        assert!(spaced[1] - lf[1] > 10.);
        assert!(((spaced[3] - spaced[1]) - (lf[3] - lf[1])).abs() < 0.01);
        assert!(((spaced[4] - spaced[1]) - (lf[4] - lf[1])).abs() < 0.01);
    }
    assert!((lf[1] - lf[0] - (lf[2] - lf[1])).abs() < 0.01);
    assert!(lf[3] > lf[0] && lf[4] < lf[2]);
    let blank_line = position("\n\n", "top", &mut engine);
    assert!(blank_line[1] - blank_line[0] > lf[1] - lf[0] + 10.);
    let contiguous = position("", "top", &mut engine);
    for controls in ["\u{200b}", "\u{2060}\u{feff}", "\u{200e}"] {
        assert_eq!(contiguous, position(controls, "top", &mut engine));
    }
}

#[test]
fn uncontrolled_phonetics_are_grouped_at_the_left_of_each_wrapped_line() {
    let mut cell = Cell {
        input: "始山谷\n終川".into(),
        display: "始山谷\n終川".into(),
        original_input: Some("始山谷\n終川".into()),
        phonetic_text: Some("やまたにかわ".into()),
        phonetic_runs: [(1, 2, "やま"), (2, 3, "たに"), (5, 6, "かわ")]
            .into_iter()
            .map(|(start, end, reading)| PhoneticRun {
                start,
                end,
                text: reading.into(),
            })
            .collect(),
        show_phonetic: true,
        phonetic_alignment: Some(PhoneticAlignment::NoControl),
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let mut shape = |cell: &Cell| {
        let (draws, _, _) = engine
            .shape_cell_phonetic(cell, &cell.style, 140., Some(cosmic_text::Align::Right), None)
            .unwrap();
        let positions = |text| draws.iter().find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == text => Some((glyph.x, glyph.y)),
            _ => None,
        }).unwrap();
        [positions("や"), positions("た"), positions("か"), positions("山")]
    };
    let [first, second, next_line, base] = shape(&cell);
    assert!(first.0 < 1. && next_line.0 < 1.);
    assert!(second.0 > first.0 && second.0 < 40.);
    assert_eq!(first.1, second.1);
    assert!(next_line.1 > first.1);
    assert!(base.0 > 70.);
    cell.phonetic_alignment = Some(PhoneticAlignment::Center);
    assert!(shape(&cell)[0].0 > 70.);
}

#[test]
fn horizontal_phonetics_grow_an_automatic_column_to_the_reading_width() {
    let mut sheet = Sheet::new("Sheet1");
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山".into();
    cell.original_input = Some(cell.input.clone());
    cell.display = cell.input.clone();
    cell.phonetic_text = Some("たかくおおきなやま".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 1,
        text: "たかくおおきなやま".into(),
    }];
    cell.phonetic_font = Some(Style {
        size: 12.,
        ..Style::default()
    });
    let mut engine = TextEngine::default();
    autofit_columns(&mut sheet, 1, 1, &mut engine).unwrap();
    let base_width = sheet.column_width(1);
    sheet.ensure_cell(1, 1).show_phonetic = true;
    grow_automatic_column_widths(&mut sheet, &mut engine).unwrap();
    assert!(sheet.column_width(1) > base_width * 2.);
    let cell = sheet.cell(1, 1).unwrap();
    let draws = text_draws(cell, &mut engine, [0., 0., sheet.column_width(1), 40.], 1.);
    assert!(draws.iter().any(
        |draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "ま" && glyph.size >= 11.9)
    ));
    let mut repeated = cell.clone();
    repeated.style.horizontal = "fill".into();
    let width = sheet.column_width(1) * 2.5;
    let draws = text_draws(&repeated, &mut engine, [0., 0., width, 40.], 1.);
    assert_eq!(
        draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "山"))
            .count(),
        2
    );
    assert_eq!(draws.iter().filter(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "ま" && glyph.size >= 11.9)).count(), 2);
}

#[test]
fn merged_phonetics_grow_the_visible_column_without_expanding_zero_width() {
    let mut sheet = Sheet::new("結合");
    sheet.merges.push("A1:C1".into());
    sheet.widths.extend([(1, 0.), (2, -30.), (3, 12.)]);
    sheet.automatic_column_widths = sheet.widths.clone();
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山".into();
    cell.display = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.show_phonetic = true;
    cell.phonetic_text = Some("たかくおおきなやま".into());
    cell.phonetic_runs.push(PhoneticRun {
        start: 0,
        end: 1,
        text: cell.phonetic_text.clone().unwrap(),
    });
    cell.phonetic_font = Some(Style {
        size: 12.,
        ..Style::default()
    });
    let mut engine = TextEngine::default();
    let required = required_width(cell, &mut engine, DateSystem::default(), None);
    grow_automatic_column_widths(&mut sheet, &mut engine).unwrap();
    assert_eq!(sheet.column_width(1), 0.);
    assert_eq!(sheet.column_width(2), -30.);
    assert!((required..required + 0.75).contains(&sheet.column_width(3)));
}

#[test]
fn rotated_phonetics_contribute_to_autofit_width() {
    let mut cell = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        display: "東京".into(),
        phonetic_text: Some("とうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }],
        show_phonetic: true,
        style: Style {
            text_rotation: 90,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let annotated = required_width(&cell, &mut engine, DateSystem::default(), None);
    cell.show_phonetic = false;
    assert!(annotated > required_width(&cell, &mut engine, DateSystem::default(), None));
    let mut sheet = Sheet::new("Sheet1");
    sheet.cells.insert("A1".into(), cell);
    autofit_columns(&mut sheet, 1, 1, &mut engine).unwrap();
    let before = sheet.widths[&1];
    sheet.cells.get_mut("A1").unwrap().show_phonetic = true;
    grow_automatic_column_widths(&mut sheet, &mut engine).unwrap();
    assert!(sheet.widths[&1] > before);
    assert_eq!(sheet.widths[&1], sheet.automatic_column_widths[&1]);

    // A conditional style can change the rendered dimensions of an
    // annotated cell without changing the stored cell.
    let mut shown = sheet.cells["A1"].clone();
    shown.style.size *= 2.;
    sheet.cells.get_mut("A1").unwrap().style.text_rotation = 0;
    let before = sheet.widths[&1];
    std::sync::Arc::make_mut(&mut sheet.conditional_cells).insert("A1".into(), shown);
    grow_automatic_column_widths(&mut sheet, &mut engine).unwrap();
    assert!(sheet.widths[&1] > before);
}

#[test]
fn autofit_column_reserves_space_for_wrapped_vertical_phonetics() {
    let mut sheet = Sheet::new("Sheet");
    sheet.heights.insert(1, 50.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "東京 日本橋 大阪 京都 横浜".into();
    cell.display = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.style.wrap = true;
    cell.style.text_rotation = 90;
    cell.show_phonetic = true;
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょう".into(),
    }];
    let mut engine = TextEngine::default();
    let unwrapped = required_width(cell, &mut engine, DateSystem::default(), None);
    autofit_columns(&mut sheet, 1, 1, &mut engine).unwrap();
    let width = sheet.column_width(1);
    assert!(width > unwrapped + 10.);
    let (draws, needed, _) = shape_rotated_phonetic(
        &mut engine,
        sheet.cell(1, 1).unwrap(),
        &sheet.cell(1, 1).unwrap().style,
        48.,
        text_alignment("left"),
    )
    .unwrap();
    assert!(
        draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "と"))
    );
    assert!(width >= needed + 4. - 0.01);
    assert_eq!(sheet.row_height(1), 50.);
}

#[test]
fn wrapped_rotated_phonetics_fit_the_autofitted_row_height() {
    let mut cell = Cell::default();
    cell.input = "東京 日本橋 大阪 京都 横浜".into();
    cell.display = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.style.wrap = true;
    cell.show_phonetic = true;
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょう".into(),
    }];
    let mut engine = TextEngine::default();
    let mut grew_after_reflow = false;
    for rotation in [15, 30, 45, 73, 90, 135] {
        cell.style.text_rotation = rotation;
        let (sine, cosine) = crate::layout::rotation_trig(cell_angle(rotation));
        for content_width in [23., 36., 47., 58., 73., 96., 122.] {
            let project = |engine: &mut TextEngine, width| {
                let (_, height, width) = shape_rotated_phonetic(
                    engine,
                    &cell,
                    &cell.style,
                    width,
                    text_alignment("left"),
                )
                .unwrap();
                height * cosine.abs() + width * sine.abs()
            };
            let old = project(&mut engine, content_width);
            let height = required_height(&cell, &mut engine, content_width + 4.) - 2.;
            grew_after_reflow |= height > old + 0.01;
            let wrap = rotated_wrap_width(content_width, height, sine, cosine);
            let needed = project(&mut engine, wrap);
            assert!(
                needed <= height + 0.02,
                "rotation {rotation}, width {content_width}: {needed} > {height}"
            );
        }
    }
    assert!(grew_after_reflow);
}

#[test]
fn wrapped_rotated_phonetics_do_not_count_alignment_space_as_text() {
    let cell = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        display: "東京".into(),
        phonetic_text: Some("とうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }],
        show_phonetic: true,
        phonetic_alignment: Some(PhoneticAlignment::Center),
        style: Style {
            text_rotation: 90,
            wrap: true,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let (_, height, width) =
        shape_rotated_phonetic(&mut engine, &cell, &cell.style, 180., text_alignment("left"))
            .unwrap();
    for horizontal in ["center", "right"] {
        let aligned = Cell {
            style: Style {
                horizontal: horizontal.into(),
                ..cell.style.clone()
            },
            ..cell.clone()
        };
        let (_, aligned_height, aligned_width) =
            shape_rotated_phonetic(
                &mut engine,
                &aligned,
                &aligned.style,
                180.,
                text_alignment(horizontal),
            )
            .unwrap();
        // Ink is sampled at quarter-point increments and can shift with alignment.
        assert!(
            (aligned_width - width).abs() < 0.5,
            "{horizontal}: {aligned_width} vs {width}"
        );
        assert!((aligned_height - height).abs() < 0.5);
        let left_row = required_height(&cell, &mut engine, 90.);
        let aligned_row = required_height(&aligned, &mut engine, 90.);
        assert!((aligned_row - left_row).abs() < 0.5);
    }
}

#[test]
fn rotated_uncontrolled_phonetics_use_reading_width_when_the_column_is_autofitted() {
    let mut cell = Cell {
        input: "山".into(),
        original_input: Some("山".into()),
        display: "山".into(),
        phonetic_text: Some("たかくおおきなやま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "たかくおおきなやま".into(),
        }],
        phonetic_font: Some(Style {
            size: 12.,
            ..Style::default()
        }),
        show_phonetic: true,
        phonetic_alignment: Some(PhoneticAlignment::NoControl),
        style: Style {
            text_rotation: 45,
            horizontal: "right".into(),
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let (draws, _, width) = shape_rotated_phonetic(
        &mut engine,
        &cell,
        &cell.style,
        1_000_000.,
        Some(cosmic_text::Align::Right),
    )
    .unwrap();
    let parent_width = phonetic_base_width(&mut engine, &cell, &cell.style, 1_000_000.);
    assert!(width > parent_width * 2.);
    assert!(draws.iter().any(|draw| matches!(
        draw,
        Draw::Glyph(glyph) if glyph.unicode == "ま" && (glyph.size - 12.).abs() < 0.01
    )));
    let without_alignment_control = required_width(&cell, &mut engine, DateSystem::default(), None);
    cell.style.wrap = true;
    for alignment in [
        cosmic_text::Align::Left,
        cosmic_text::Align::Center,
        cosmic_text::Align::Right,
    ] {
        let (draws, _, wrapped_width) = shape_rotated_phonetic(
            &mut engine,
            &cell,
            &cell.style,
            width + 80.,
            Some(alignment),
        )
        .unwrap();
        assert!((wrapped_width - width).abs() < 0.1);
        assert!(draws.iter().any(|draw| matches!(
            draw,
            Draw::Glyph(glyph) if glyph.unicode == "山" && glyph.x + glyph.advance <= wrapped_width + 0.1
        )));
    }
    cell.style.wrap = false;
    cell.phonetic_alignment = Some(PhoneticAlignment::Center);
    assert!(
        without_alignment_control > required_width(&cell, &mut engine, DateSystem::default(), None)
    );
}

#[test]
fn rotated_phonetics_align_against_the_formatted_base_width() {
    let cell = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        display: "東京".into(),
        rich_text_runs: vec![CellTextRun {
            range: 0.."東京".len(),
            size: Some(12.),
            font: None,
            text_language: None,
            font_charset: None,
            color: None,
            bold: None,
            italic: None,
            strike: None,
            underline: None,
            script: Default::default(),
        }],
        phonetic_text: Some("とうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }],
        show_phonetic: true,
        style: Style {
            size: 36.,
            horizontal: "right".into(),
            text_rotation: 90,
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let (draws, _, _) = shape_rotated_phonetic(
        &mut engine,
        &cell,
        &cell.style,
        1000.,
        Some(cosmic_text::Align::Right),
    )
    .unwrap();
    let reading_size = draws.iter().find_map(|draw| match draw {
        Draw::Glyph(glyph) if glyph.unicode == "と" => Some(glyph.size),
        _ => None,
    });
    // Five kana fit across two 12 pt parent glyphs.
    assert!((reading_size.unwrap() - 24. / 5.).abs() < 0.001);
    let mut horizontal = cell.clone();
    horizontal.style.text_rotation = 0;
    horizontal.show_phonetic = false;
    let base_width = required_width(&horizontal, &mut engine, DateSystem::default(), None) - 4.;
    horizontal.show_phonetic = true;
    let (expected, _, _) = engine
        .shape_cell_phonetic(
            &horizontal,
            &horizontal.style,
            base_width,
            Some(cosmic_text::Align::Right),
            None,
        )
        .unwrap();
    let positions = |draws: Vec<Draw>| {
        draws
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some((glyph.unicode, glyph.x)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let actual = positions(draws);
    let expected = positions(expected);
    assert_eq!(actual.len(), expected.len());
    for ((text, x), (expected_text, expected_x)) in actual.iter().zip(&expected) {
        assert_eq!(text, expected_text);
        assert!((x - expected_x).abs() < 0.1, "{text}: {x} vs {expected_x}");
    }
}

#[test]
fn horizontal_phonetic_shrink_accounts_for_reading_height() {
    let cell = Cell {
        input: "山".into(),
        original_input: Some("山".into()),
        display: "山".into(),
        value: "山".into(),
        value_type: 2,
        phonetic_text: Some("やま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "やま".into(),
        }],
        // Keep the reading wide enough to exercise both horizontal scaling and shrink-to-fit.
        phonetic_font: Some(Style {
            size: 5.,
            ..Style::default()
        }),
        show_phonetic: true,
        style: Style {
            size: 20.,
            shrink_to_fit: true,
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let sizes = |cell: &Cell, engine: &mut TextEngine| {
        text_draws(cell, engine, [0., 0., 160., 23.], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some((glyph.unicode, glyph.size)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let annotated = sizes(&cell, &mut engine);
    assert!(
        annotated
            .iter()
            .any(|(text, size)| text == "山" && *size < 20.),
        "{annotated:?}"
    );
    assert!(annotated.iter().any(|(text, _)| text == "や"));

    let mut fixed = cell.clone();
    fixed.style.shrink_to_fit = false;
    fixed.style.vertical = "bottom".into();
    let parent_baseline = |engine: &mut TextEngine, height| {
        text_draws(&fixed, engine, [0., 0., 160., height], 1.)
            .into_iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    let short = parent_baseline(&mut engine, 23.);
    let tall = parent_baseline(&mut engine, 50.);
    assert!((short - (tall - 27.)).abs() < 0.01, "{short} vs {tall}");

    let mut repeated = cell.clone();
    repeated.style.horizontal = "fill".into();
    let repeated_sizes = sizes(&repeated, &mut engine);
    let parents: Vec<_> = repeated_sizes
        .iter()
        .filter(|(text, _)| text == "山")
        .collect();
    let readings: Vec<_> = repeated_sizes
        .iter()
        .filter(|(text, _)| text == "や")
        .collect();
    assert!(parents.len() > 1);
    assert_eq!(parents.len(), readings.len());
    assert!(parents.into_iter().all(|(_, size)| *size < 20.));

    let plain = Cell {
        show_phonetic: false,
        ..cell
    };
    assert_eq!(sizes(&plain, &mut engine), [("山".into(), 20.)]);

    let mut narrow = plain;
    narrow.show_phonetic = true;
    narrow.phonetic_runs[0].text = "たかいやま".into();
    narrow.phonetic_text = Some(narrow.phonetic_runs[0].text.clone());
    for alignment in ["center", "right"] {
        narrow.style.horizontal = alignment.into();
        let height = required_height(&narrow, &mut engine, 27.);
        if alignment == "center" {
            assert!(height < required_height(&narrow, &mut engine, 160.));
        }
        let glyphs = text_draws(&narrow, &mut engine, [0., 0., 27., height], 1.);
        assert!(
            glyphs.iter().any(|draw| matches!(draw,
                Draw::Glyph(glyph) if glyph.unicode == "山" && glyph.size == 20.
            )),
            "{alignment}: {glyphs:?}"
        );
    }
}

#[test]
fn row_autofit_measures_centered_phonetics_across_the_whole_span() {
    let mut sheet = Sheet::new("読み");
    sheet.widths.insert(1, 27.);
    sheet.widths.insert(2, 130.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山".into();
    cell.display = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.style.size = 20.;
    cell.style.horizontal = "centerContinuous".into();
    cell.phonetic_text = Some("たかいやま".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 1,
        text: "たかいやま".into(),
    }];
    cell.phonetic_font = Some(Style {
        size: 5.,
        ..Style::default()
    });
    cell.show_phonetic = true;
    sheet.ensure_cell(1, 2).style.horizontal = "centerContinuous".into();
    let mut engine = TextEngine::default();
    let cell = sheet.cell(1, 1).unwrap();
    let narrow = required_height(cell, &mut engine, 27.);
    let across = required_height(cell, &mut engine, 157.);
    assert!(across > narrow);
    autofit_rows(&mut sheet, 1, 1, &mut engine).unwrap();
    assert!(sheet.row_height(1) >= across);
}

#[test]
fn centered_across_cells_hides_only_gridlines_crossing_the_text() {
    let rows = [(1, 0., 24.), (2, 24., 24.)];
    for rtl in [false, true] {
        let mut sheet = Sheet::new("配置");
        sheet.right_to_left = rtl;
        sheet.default_column_width = 60.;
        let owner = sheet.ensure_cell(1, 1);
        owner.display = "東京".into();
        owner.style.horizontal = "centerContinuous".into();
        owner.style.size = 16.;
        sheet.ensure_cell(1, 2).style.horizontal = "centerContinuous".into();
        let columns = if rtl {
            [(1, 120., 60.), (2, 60., 60.), (3, 0., 60.)]
        } else {
            [(1, 0., 60.), (2, 60., 60.), (3, 120., 60.)]
        };
        let mut engine = TextEngine::default();
        let draws = sheet_draws(&sheet, &rows, &columns, &mut engine, 1., true);
        let vertical_grid = |x, y| {
            draws.iter().any(|draw| {
                matches!(draw, Draw::Line { x: a, x2: b, y: top, .. }
                    if (*a, *b, *top) == (x, x, y))
            })
        };
        let seam = if rtl { 120. } else { 60. };
        let outside = if rtl { 60. } else { 120. };
        assert!(!vertical_grid(seam, 0.), "right to left: {rtl}");
        assert!(vertical_grid(outside, 0.));
        assert!(vertical_grid(seam, 24.));
    }
}

#[test]
fn centered_rotated_text_uses_the_painted_width_for_gridlines() {
    let mut sheet = Sheet::new("回転");
    let owner = sheet.ensure_cell(1, 1);
    owner.display = "TEST".into();
    owner.style.horizontal = "centerContinuous".into();
    owner.style.text_rotation = 90;
    owner.style.size = 18.;
    let mut engine = TextEngine::default();
    let draws = text_draws(owner, &mut engine, [0., 0., 140., 100.], 1.);
    let glyphs: Vec<_> = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .collect();
    let baseline = glyphs[0].x;
    let painted_left = glyphs
        .iter()
        .filter_map(|glyph| engine.transformed_glyph_ink_corners(glyph, 2.))
        .flatten()
        .map(|[x, _]| x)
        .fold(f32::INFINITY, f32::min);
    assert!(painted_left < baseline);
    let seam = (painted_left + baseline) / 2.;
    sheet.widths.insert(1, seam);
    sheet.widths.insert(2, 140. - seam);
    sheet.ensure_cell(1, 2).style.horizontal = "centerContinuous".into();
    let rows = [(1, 0., 100.)];
    let columns = [(1, 0., seam), (2, seam, 140. - seam)];
    let draws = sheet_draws(&sheet, &rows, &columns, &mut engine, 1., true);
    let is_seam =
        |draw: &Draw| matches!(draw, Draw::Line { x, x2, .. } if *x == seam && *x2 == seam);
    assert!(!draws.iter().any(is_seam));

    let cropped = sheet_draws_with_print_options(
        (&sheet, &mut MergeRows::new(&sheet.merges)),
        &rows,
        &columns,
        &mut engine,
        1.,
        true,
        CellPrintOptions {
            print_bounds: Some([0., 0., 140., 8.]),
            ..CellPrintOptions::editing(&sheet)
        },
    );
    assert!(cropped.iter().any(is_seam));
}

#[test]
fn horizontal_phonetics_across_explicit_lines_keep_the_complete_reading() {
    let mut engine = TextEngine::default();
    for ending in ["\n", "\r\n"] {
        let base = format!("山{ending}川");
        let cell = Cell {
            input: base.clone(),
            original_input: Some(base.clone()),
            display: base.clone(),
            phonetic_text: Some("やまかわ".into()),
            phonetic_runs: vec![PhoneticRun {
                start: 0,
                end: base.encode_utf16().count(),
                text: "やまかわ".into(),
            }],
            show_phonetic: true,
            style: Style {
                wrap: true,
                reading_order: CellReadingOrder::LeftToRight,
                ..Style::default()
            },
            ..Cell::default()
        };
        let draws = text_draws(&cell, &mut engine, [0., 0., 150., 90.], 1.);
        let y = |text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {text:?} for {ending:?}"))
        };
        assert!(y("や") < y("山") && y("ま") < y("山"));
        assert!(y("山") < y("か") && y("か") < y("川"));
        assert!(y("山") < y("わ") && y("わ") < y("川"));
    }
}

#[test]
fn phonetic_cells_use_the_explicit_reading_order_on_each_line() {
    let mut cell = Cell {
        input: "山 אב\n川 גד".into(),
        original_input: Some("山 אב\n川 גד".into()),
        display: "山 אב\n川 גד".into(),
        phonetic_text: Some("やまかわ".into()),
        phonetic_runs: vec![
            PhoneticRun {
                start: 0,
                end: 1,
                text: "やま".into(),
            },
            PhoneticRun {
                start: 5,
                end: 6,
                text: "かわ".into(),
            },
        ],
        show_phonetic: true,
        style: Style {
            horizontal: "left".into(),
            reading_order: CellReadingOrder::LeftToRight,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let positions = |cell: &Cell, engine: &mut TextEngine| {
        let draws = text_draws(cell, engine, [0., 0., 150., 90.], 1.);
        assert!(draws.iter().all(|draw| {
            !matches!(draw, Draw::Glyph(glyph) if glyph.unicode.contains(['\u{200e}', '\u{200f}']))
        }));
        ["山", "א", "川", "ג", "や", "ま", "か", "わ"].map(|text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some((glyph.x, glyph.advance)),
                    _ => None,
                })
                .unwrap()
        })
    };
    let left = positions(&cell, &mut engine);
    cell.style.reading_order = CellReadingOrder::RightToLeft;
    let right = positions(&cell, &mut engine);
    for (base, neighbor, reading) in [(0, 1, 4), (2, 3, 6)] {
        assert!(left[base].0 < left[neighbor].0, "{left:?}");
        assert!(right[base].0 > right[neighbor].0, "{right:?}");
        let base_center = right[base].0 + right[base].1 * 0.5;
        let reading_center = (right[reading].0 + right[reading + 1].0 + right[reading + 1].1) * 0.5;
        assert!((base_center - reading_center).abs() < 2., "{right:?}");
    }
}

#[test]
fn shrink_to_fit_rechecks_a_compressed_phonetic_reading() {
    let cell = Cell {
        input: "山".into(),
        original_input: Some("山".into()),
        display: "山".into(),
        phonetic_text: Some("たかいおおきなやま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "たかいおおきなやま".into(),
        }],
        phonetic_font: Some(Style {
            size: 3.,
            ..Style::default()
        }),
        show_phonetic: true,
        style: Style {
            size: 20.,
            horizontal: "center".into(),
            shrink_to_fit: true,
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let alignment = Some(cosmic_text::Align::Center);
    let (_, original_height, _) = engine
        .shape_cell_phonetic(&cell, &cell.style, 24., alignment, None)
        .unwrap();
    let target = original_height * 0.8;
    let mut proportional = cell.style.clone();
    proportional.size *= 0.8;
    let (_, too_tall, _) = engine
        .shape_cell_phonetic(&cell, &proportional, 24., alignment, None)
        .unwrap();
    assert!(too_tall > target + 0.01);

    let draws = text_draws(&cell, &mut engine, [0., 0., 28., target + 2.], 1.);
    let mut fitted = cell.style.clone();
    fitted.size = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.size),
            _ => None,
        })
        .unwrap();
    let (_, fitted_height, _) = engine
        .shape_cell_phonetic(&cell, &fitted, 24., alignment, None)
        .unwrap();
    assert!(fitted.size < proportional.size);
    assert!(fitted_height <= target + 0.01);

    let mut rotated = cell.clone();
    rotated.style.text_rotation = 90;
    let width = target + 4.;
    let row_height = required_height(&rotated, &mut engine, width);
    let draws = text_draws(&rotated, &mut engine, [0., 0., width, row_height], 1.);
    let mut drawn_style = rotated.style.clone();
    drawn_style.size = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.size),
            _ => None,
        })
        .unwrap();
    let (_, final_width, final_height) =
        shape_rotated_phonetic(&mut engine, &rotated, &drawn_style, 1_000_000., alignment).unwrap();
    assert!(final_width <= target + 0.01);
    assert!((row_height - 2. - final_height).abs() < 0.02);
}

#[test]
fn horizontal_justification_keeps_each_phonetic_base_together() {
    let mut cell = Cell {
        input: "東京 山".into(),
        original_input: Some("東京 山".into()),
        display: "東京 山".into(),
        phonetic_text: Some("とうきょうやま".into()),
        phonetic_runs: vec![
            PhoneticRun {
                start: 0,
                end: 2,
                text: "とうきょう".into(),
            },
            PhoneticRun {
                start: 3,
                end: 4,
                text: "やま".into(),
            },
        ],
        show_phonetic: true,
        style: Style {
            wrap: true,
            horizontal: "left".into(),
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let positions = |cell: &Cell, engine: &mut TextEngine| {
        let draws = text_draws(cell, engine, [0., 0., 160., 50.], 1.);
        ["東", "京", "山", "や"].map(|text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        })
    };
    let left = positions(&cell, &mut engine);
    for alignment in ["justify", "distributed"] {
        cell.style.horizontal = alignment.into();
        assert_eq!(positions(&cell, &mut engine), left);
        cell.style.justify_last_line = true;
        let spread = positions(&cell, &mut engine);
        assert_eq!(spread[..2], left[..2]);
        assert!(spread[2] - left[2] > 40.);
        assert!((spread[2] - spread[3]).abs() < 15.);
        cell.style.justify_last_line = false;
    }
    cell.style.text_rotation = 30;
    cell.style.horizontal = "left".into();
    let rotated_left = positions(&cell, &mut engine);
    cell.style.horizontal = "justify".into();
    cell.style.justify_last_line = true;
    let rotated_spread = positions(&cell, &mut engine);
    assert!(
        (rotated_spread[1] - rotated_spread[0] - (rotated_left[1] - rotated_left[0])).abs() < 0.01
    );
    assert!(rotated_spread[2] - rotated_spread[0] > rotated_left[2] - rotated_left[0] + 10.);
    assert!((rotated_spread[2] - rotated_spread[3]).abs() < 12.);
}

#[test]
fn rotated_justification_leaves_room_for_a_growing_reading() {
    let cell = Cell {
        input: "東 山".into(),
        original_input: Some("東 山".into()),
        display: "東 山".into(),
        phonetic_text: Some("とうきょうとうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "とうきょうとうきょう".into(),
        }],
        phonetic_alignment: Some(PhoneticAlignment::Left),
        phonetic_font: Some(Style {
            size: 6.,
            ..Style::default()
        }),
        show_phonetic: true,
        style: Style {
            size: 20.,
            wrap: false,
            text_rotation: 30,
            horizontal: "justify".into(),
            justify_last_line: true,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let (sine, cosine) = crate::layout::rotation_trig(cell_angle(30));
    let natural_style = Style {
        horizontal: "left".into(),
        ..cell.style.clone()
    };
    let left = Some(cosmic_text::Align::Left);
    let (natural, natural_height, natural_width) =
        shape_rotated_phonetic(&mut engine, &cell, &natural_style, 1000., left).unwrap();
    let height_limit = natural_width * sine.abs() + natural_height * cosine + 20.;
    let full_width = natural_width + 20. / sine.abs();
    let (full, full_height, full_width) = engine
        .shape_cell_phonetic(&cell, &cell.style, full_width, left, None)
        .unwrap();
    assert!(full_width * sine.abs() + full_height * cosine > height_limit + 1.);

    let position = |draws: &[Draw], text: &str, rotated: bool| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(if rotated {
                    glyph.x * cosine + glyph.y * sine
                } else {
                    glyph.x
                }),
                _ => None,
            })
            .unwrap()
    };
    let spacing =
        |draws: &[Draw], rotated| position(draws, "山", rotated) - position(draws, "東", rotated);
    let fitted = text_draws(&cell, &mut engine, [0., 0., 200., height_limit + 2.], 1.);
    assert!(spacing(&fitted, true) > spacing(&natural, false) + 1.);
    assert!(spacing(&fitted, true) < spacing(&full, false) - 1.);
}

#[test]
fn vertical_justification_keeps_each_phonetic_reading_with_its_base_line() {
    let mut cell = Cell {
        input: "🙂山\n川辺".into(),
        original_input: Some("🙂山\n川辺".into()),
        display: "🙂山\n川辺".into(),
        phonetic_text: Some("やまかわ".into()),
        phonetic_runs: vec![
            PhoneticRun {
                start: 2,
                end: 3,
                text: "やま".into(),
            },
            PhoneticRun {
                start: 4,
                end: 5,
                text: "かわ".into(),
            },
        ],
        show_phonetic: true,
        style: Style {
            wrap: true,
            vertical: "top".into(),
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let positions = |cell: &Cell, engine: &mut TextEngine| {
        let draws = text_draws(cell, engine, [0., 0., 100., 100.], 1.);
        ["や", "山", "か", "川", "🙂", "辺"].map(|text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        })
    };
    let top = positions(&cell, &mut engine);
    for alignment in ["justify", "distributed"] {
        cell.style.vertical = alignment.into();
        let spaced = positions(&cell, &mut engine);
        assert_eq!(spaced[..2], top[..2]);
        assert!(spaced[3] - top[3] > 20.);
        assert!(((spaced[2] - top[2]) - (spaced[3] - top[3])).abs() < 0.01);
    }
}

#[test]
fn nonrepeating_fill_keeps_phonetic_readings() {
    let ruby_color = [173, 21, 49];
    let mut cell = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        display: "東京".into(),
        phonetic_text: Some("とうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }],
        phonetic_font: Some(Style {
            color: ruby_color,
            underline: "single".into(),
            size: 10.,
            ..Style::default()
        }),
        show_phonetic: true,
        style: Style {
            horizontal: "fill".into(),
            size: 20.,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    for (rotation, wrap) in [(0, true), (45, false), (255, false)] {
        cell.style.text_rotation = rotation;
        cell.style.wrap = wrap;
        let rect = [0., 0., 120., 120.];
        let draws = text_draws(&cell, &mut engine, rect, 1.);
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::Line { color, .. } if *color == ruby_color)),
            "fill with rotation {rotation} and wrap {wrap} dropped the reading"
        );
        let height = required_height(&cell, &mut engine, rect[2]);
        let width = required_width(&cell, &mut engine, DateSystem::default(), None);
        cell.show_phonetic = false;
        let plain_width = required_width(&cell, &mut engine, DateSystem::default(), None);
        assert!(
            width > plain_width,
            "fill with rotation {rotation} and wrap {wrap}: {width} vs {plain_width}"
        );
        if rotation == 0 {
            assert!(height > required_height(&cell, &mut engine, rect[2]));
        }
        cell.show_phonetic = true;
    }
}

#[test]
fn wrap_at_exact_line_width_keeps_phonetic_parents_at_fractional_scale() {
    let mut engine = TextEngine::default();
    let cell = Cell {
        input: "東京".into(),
        original_input: Some("東京".into()),
        display: "東京".into(),
        phonetic_text: Some("とうきょう".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        }],
        show_phonetic: true,
        style: Style {
            size: 16.,
            wrap: true,
            horizontal: "fill".into(),
            ..Style::default()
        },
        ..Cell::default()
    };
    let scale = 4. / 3.;
    let style = Style {
        size: cell.style.size * scale,
        ..cell.style.clone()
    };
    let width = phonetic_base_width(&mut engine, &cell, &style, 1000.) + 4. * scale;
    let parents = |engine: &mut TextEngine, width| {
        text_draws(&cell, engine, [0., 0., width, 110.], scale)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "東" | "京") => {
                    Some(glyph.y)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let fit = parents(&mut engine, width);
    let wrapped = parents(&mut engine, width - 1.);
    assert_eq!(fit.len(), 2);
    assert_eq!(wrapped.len(), 2);
    assert_eq!(fit[0], fit[1], "{fit:?}");
    assert_ne!(wrapped[0], wrapped[1], "{wrapped:?}");
}

#[test]
fn narrow_print_band_does_not_drop_a_repeated_phonetic_cell() {
    let cell = Cell {
        input: "山".into(),
        original_input: Some("山".into()),
        display: "山".into(),
        phonetic_text: Some("やま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "やま".into(),
        }],
        show_phonetic: true,
        style: Style {
            horizontal: "fill".into(),
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let rect = [0., 0., 150., 40.];
    let draws = text_draws_clipped(
        &cell,
        &mut engine,
        rect,
        rect,
        (1., DateSystem::default(), None),
        false,
        false,
    );
    let positions: Vec<_> = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.x),
            _ => None,
        })
        .collect();
    let pitch = positions[1] - positions[0];
    let clip = [positions[0], 0., pitch / 3., 40.];
    let draws = text_draws_clipped(
        &cell,
        &mut engine,
        rect,
        clip,
        (1., DateSystem::default(), None),
        true,
        false,
    );
    for text in ["山", "や"] {
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == text))
        );
    }
}

#[test]
fn right_to_left_fill_places_unused_space_at_the_visual_left() {
    let cell = Cell {
        input: "山".into(),
        display: "山".into(),
        style: Style {
            horizontal: "fill".into(),
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let (_, _, width) = metrics(&mut engine, &cell.display, &cell.style, 1000., None);
    let rect = [0., 0., width * 3.5 + 4., 40.];
    let positions = |engine: &mut TextEngine, rtl| {
        text_draws_clipped(
            &cell,
            engine,
            rect,
            rect,
            (1., DateSystem::default(), None),
            false,
            rtl,
        )
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.x),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    let left = positions(&mut engine, false);
    let right = positions(&mut engine, true);
    assert_eq!(left.len(), 3);
    assert_eq!(left.len(), right.len());
    for (left, right) in left.into_iter().zip(right) {
        assert!((right - left - width * 0.5).abs() < 0.01);
    }
}

#[test]
fn repeated_print_labels_follow_the_sheet_direction() {
    let cell = Cell {
        input: "山".into(),
        display: "山".into(),
        style: Style {
            horizontal: "fill".into(),
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut sheet = Sheet::new("Labels");
    let mut engine = TextEngine::default();
    let (_, _, width) = metrics(&mut engine, &cell.display, &cell.style, 1000., None);
    let rect = [0., 0., width * 3.5 + 4., 40.];
    let options = CellPrintOptions {
        whole_repeats: true,
        ..Default::default()
    };
    let first_glyph = |sheet: &Sheet, engine: &mut TextEngine| {
        options
            .repeated_label_draws(&cell, engine, rect, 1., sheet)
            .into_iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    let ltr = first_glyph(&sheet, &mut engine);
    sheet.right_to_left = true;
    let rtl = first_glyph(&sheet, &mut engine);
    assert!((rtl - ltr - width * 0.5).abs() < 0.01);
}

#[test]
fn repeated_merged_pivot_label_clips_to_the_first_body_row_after_hidden_dimensions() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 20.;
    sheet.merges.push("A1:B4".into());
    sheet.hidden_columns.insert(1);
    sheet.hidden_rows.insert(2);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "東京".into();
    cell.display.clone_from(&cell.input);
    cell.style.size = 27.;
    cell.style.vertical = "top".into();
    std::sync::Arc::make_mut(&mut sheet.conditional_bars).insert(
        "A1".into(),
        crate::model::ConditionalBar {
            length: 0.5,
            color: [30, 75, 130],
            show_value: true,
            layout: None,
        },
    );
    let draws = sheet_draws_with_print_options(
        (&sheet, &mut MergeRows::new(&sheet.merges)),
        &[(3, 0., 20.), (4, 20., 20.)],
        &[(2, 0., sheet.column_width(2))],
        &mut TextEngine::default(),
        1.,
        false,
        CellPrintOptions {
            repeated_pivot_labels: Some(&BTreeMap::from([(3, vec![(1, 1)])])),
            ..CellPrintOptions::default()
        },
    );
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Clip { y: 0., h: 20., .. })));
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Clip { y: 0., h: 40., .. })));
    assert!(draws.iter().any(|draw| matches!(
        draw,
        Draw::GradientRect { y: -18., h: 56., start: [30, 75, 130], .. }
    )));
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "東")));

    // A worksheet print-title row can contain another fragment of the same
    // merge without containing the parent label's anchor.
    sheet.hidden_rows.remove(&2);
    sheet.merges[0] = "A1:B5".into();
    for (title, repeats_label) in [(1, false), (2, true)] {
        let draws = sheet_draws_with_print_options(
            (&sheet, &mut MergeRows::new(&sheet.merges)),
            &[(title, 0., 20.), (4, 20., 20.), (5, 40., 20.)],
            &[(2, 0., sheet.column_width(2))],
            &mut TextEngine::default(),
            1.,
            false,
            CellPrintOptions {
                repeated_pivot_labels: Some(&BTreeMap::from([(4, vec![(1, 1)])])),
                ..CellPrintOptions::default()
            },
        );
        let clipped_to_first_body_row = draws
            .iter()
            .any(|draw| matches!(draw, Draw::Clip { y: 20., h: 20., .. }));
        assert_eq!(clipped_to_first_body_row, repeats_label);
    }
}

#[test]
fn invalid_phonetic_spans_do_not_change_how_plain_repetitions_are_clipped() {
    let text = "か\u{3099}山";
    let cell = Cell {
        input: text.into(),
        original_input: Some(text.into()),
        display: text.into(),
        phonetic_text: Some("が".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "が".into(),
        }],
        show_phonetic: true,
        style: Style {
            horizontal: "fill".into(),
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let (_, _, width) = metrics(&mut engine, text, &cell.style, 1000., None);
    let rect = [0., 0., width * 5. + 4., 40.];
    let clip = [2. + width * 0.5, 0., width * 1.8, 40.];
    let positions = |engine: &mut TextEngine, whole_repeats| {
        text_draws_clipped(
            &cell,
            engine,
            rect,
            clip,
            (1., DateSystem::default(), None),
            whole_repeats,
            false,
        )
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.x),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(positions(&mut engine, false).len(), 3);
    assert_eq!(positions(&mut engine, true), positions(&mut engine, false));
}

#[test]
fn invalid_numeric_display_fills_the_width_without_expanding_literal_hashes() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        value: "-1".into(),
        display: "####".into(),
        value_type: 1,
        ..Default::default()
    };
    let hash_width = metrics(&mut engine, "#", &cell.style, 1000., None)
        .2
        .max(1.);
    for (format, expands) in [
        ("yyyy-mm-dd", true),
        ("[>10]0;[<-10]0", true),
        ("\"####\"", false),
    ] {
        cell.style.number_format = format.into();
        assert_eq!(crate::number_format::numeric(&cell.value, format), "####");
        for count in [6, 12] {
            let rect = [0., 0., (count as f32 + 0.25) * hash_width + 4., 24.];
            let rendered: String = text_draws(&cell, &mut engine, rect, 1.)
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(
                rendered,
                "#".repeat(if expands { count } else { 4 }),
                "{format}"
            );
        }
    }
}

#[test]
fn narrow_numeric_cells_respect_the_selected_general_section() {
    let mut engine = TextEngine::default();
    let mut cell = Cell {
        value: "-123456789".into(),
        value_type: 1,
        ..Default::default()
    };
    let width = metrics(&mut engine, "-1.2E+08", &cell.style, 1000., None).2 + 4.;
    for (format, negative) in [("gEnErAl", true), ("0.00;[Red]gEnErAl", false)] {
        cell.style.number_format = format.into();
        cell.display = crate::number_format::numeric(&cell.value, format);
        assert_eq!(cell.display.starts_with('-'), negative);
        let rendered: String = text_draws(&cell, &mut engine, [0., 0., width, 25.], 1.)
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(rendered.ends_with("E+08"), "{format}: {rendered:?}");
        assert_eq!(
            rendered.starts_with('-'),
            negative,
            "{format}: {rendered:?}"
        );
    }
}

#[test]
fn numeric_width_fallback_does_not_draw_phonetics_for_replaced_text() {
    let cell = Cell {
        input: "12345".into(),
        original_input: Some("12345".into()),
        display: "12345".into(),
        value: "12345".into(),
        value_type: 1,
        phonetic_text: Some("いち".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "いち".into(),
        }],
        show_phonetic: true,
        style: Style {
            wrap: false,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let glyphs = |width, engine: &mut TextEngine| {
        text_draws(&cell, engine, [0., 0., width, 36.], 1.)
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode),
                _ => None,
            })
            .collect::<String>()
    };
    assert!(glyphs(100., &mut engine).contains('い'));
    assert_eq!(glyphs(6., &mut engine), "#");
}

#[test]
fn autofit_rows_measures_wrapped_pivot_captions_without_stored_cells() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.widths.insert(1, 60.);
    let caption = Cell {
        display: "集計対象なし\n対象期間を確認".into(),
        style: Style {
            wrap: true,
            ..Style::default()
        },
        ..Cell::default()
    };
    std::sync::Arc::make_mut(&mut sheet.pivot_missing_cells).insert("A2".into(), caption);
    let mut engine = TextEngine::default();
    autofit_rows(&mut sheet, 1, 2, &mut engine).unwrap();
    assert_eq!(sheet.row_height(1), sheet.default_row_height);
    assert!(sheet.row_height(2) > 2. * sheet.default_row_height);
    assert!(sheet.cell(2, 1).is_none());
}

#[test]
fn autofit_columns_measures_pivot_captions_without_stored_cells() {
    let mut sheet = Sheet::new("Sheet1");
    let caption = Cell {
        display: "対象期間に該当する集計データがありません".into(),
        ..Cell::default()
    };
    std::sync::Arc::make_mut(&mut sheet.pivot_missing_cells).insert("A2".into(), caption);
    let mut engine = TextEngine::default();
    autofit_columns(&mut sheet, 1, 2, &mut engine).unwrap();
    assert!(sheet.column_width(1) > sheet.default_column_width);
    assert_eq!(sheet.column_width(2), sheet.default_column_width);
    assert!(sheet.cell(2, 1).is_none());
}

#[test]
fn autofit_measures_phonetics_in_explicit_rows_with_zero_default_height() {
    let mut sheet = Sheet::new("Sheet1");
    sheet.default_row_height = 0.;
    sheet.heights.insert(2, 15.);
    let cell = sheet.ensure_cell(2, 1);
    cell.input = "山".into();
    cell.display = "山".into();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 1,
        text: "やま".into(),
    }];
    cell.show_phonetic = true;
    cell.style.size = 20.;
    let mut engine = TextEngine::default();
    autofit_rows(&mut sheet, 2, 2, &mut engine).unwrap();
    let annotated = sheet.row_height(2);
    sheet.ensure_cell(2, 1).show_phonetic = false;
    refresh_automatic_row_heights(&mut sheet, &mut engine).unwrap();
    assert!(annotated > sheet.row_height(2));
    assert_eq!(sheet.row_height(1), 0.);
}

#[test]
fn cell_phonetic_does_not_split_graphemes() {
    let base = "か\u{3099}👩‍💻";
    let mut cell = Cell {
        input: base.into(),
        original_input: Some(base.into()),
        display: base.into(),
        show_phonetic: true,
        phonetic_text: Some("が".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 2,
            text: "が".into(),
        }],
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    assert!(
        engine
            .shape_cell_phonetic(&cell, &cell.style, 100., None, None)
            .is_some()
    );
    for size in [0., -1., f32::NAN, f32::INFINITY] {
        cell.phonetic_font = Some(Style {
            size,
            ..Style::default()
        });
        let (draws, height, _) = engine
            .shape_cell_phonetic(&cell, &cell.style, 100., None, None)
            .unwrap();
        assert!(height.is_finite());
        assert!(draws.iter().any(|draw| matches!(draw,
            Draw::Glyph(glyph) if glyph.unicode == "が"
                && glyph.size.is_finite() && glyph.size > 0.
        )));
    }
    cell.phonetic_runs[0].end = 1;
    assert!(
        engine
            .shape_cell_phonetic(&cell, &cell.style, 100., None, None)
            .is_none()
    );
    cell.phonetic_runs[0].end = 4;
    assert!(
        engine
            .shape_cell_phonetic(&cell, &cell.style, 100., None, None)
            .is_none()
    );
    cell.phonetic_runs[0].end = 1;
    assert!(cell.phonetic_runs_for(base, "が").is_empty());
    cell.phonetic_runs[0].end = base.encode_utf16().count();
    assert_eq!(cell.phonetic_runs_for(base, "が").len(), 1);
}

#[test]
fn very_short_single_line_cell_limits_the_upward_shift_of_the_parent() {
    let cell = Cell {
        input: "山".into(),
        original_input: Some("山".into()),
        display: "山".into(),
        phonetic_text: Some("やま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "やま".into(),
        }],
        show_phonetic: true,
        style: Style {
            vertical: "top".into(),
            size: 28.,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let parent_baseline = |cell: &Cell, engine: &mut TextEngine, height| {
        text_draws(cell, engine, [0., 0., 120., height], 1.)
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    let roomy = parent_baseline(&cell, &mut engine, 100.);
    let short = parent_baseline(&cell, &mut engine, 12.);
    let shortest = parent_baseline(&cell, &mut engine, 8.);
    assert!(roomy > short);
    assert!((short - shortest).abs() < 0.01);
}

pub fn horizontal(cell: &Cell) -> &str {
    match cell.style.horizontal.as_str() {
        "general" => match cell.value_type {
            1 => "right",
            4 | 16 => "center",
            _ if match cell.style.reading_order {
                CellReadingOrder::RightToLeft => true,
                CellReadingOrder::LeftToRight => false,
                CellReadingOrder::Context => {
                    cell.display.trim_start().chars().next().is_some_and(|ch| {
                        matches!(
                            unicode_bidi::bidi_class(ch),
                            unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL
                        )
                    })
                }
            } =>
            {
                "right"
            }
            _ => "left",
        },
        "centerContinuous" => "center",
        value => value,
    }
}

fn text_alignment(alignment: &str) -> Option<cosmic_text::Align> {
    Some(match alignment {
        "right" => cosmic_text::Align::Right,
        "center" => cosmic_text::Align::Center,
        "justify" => cosmic_text::Align::Justified,
        _ => cosmic_text::Align::Left,
    })
}

fn metrics(
    engine: &mut TextEngine,
    text: &str,
    style: &Style,
    width: f32,
    align: Option<cosmic_text::Align>,
) -> (Vec<Draw>, f32, f32) {
    engine.shape_with_metrics(
        text,
        style,
        0.,
        0.,
        width,
        f32::MAX,
        align,
        style.size * 1.2,
    )
}

fn normal_indent_spaces(sheet: &Sheet, engine: &mut TextEngine) -> Option<f32> {
    let style = sheet.normal_font.as_deref()?;
    if !(0.1..=1000.).contains(&style.size) {
        return None;
    }
    let width = metrics(engine, "   ", style, 10_000., None).2;
    (width.is_finite() && width > 0.).then_some(width)
}

fn indent_width(
    cell: &Cell,
    scaled_style: &Style,
    engine: &mut TextEngine,
    normal_spaces: Option<f32>,
) -> f32 {
    let spaces = (3 * i64::from(scaled_style.indent) + i64::from(cell.relative_indent))
        .clamp(0, 3 * i64::from(u8::MAX));
    if spaces == 0 {
        0.
    } else {
        normal_spaces.unwrap_or_else(|| metrics(engine, "   ", scaled_style, 10_000., None).2)
            * (spaces as f32 / 3.)
    }
}

struct AccountingPart {
    glyphs: Vec<Draw>,
    width: f32,
    advance: f32,
    repeat: bool,
}

struct AccountingLine {
    parts: Vec<AccountingPart>,
    width: f32,
    height: f32,
}

fn width_hashes(engine: &mut TextEngine, style: &Style, width: f32, scale: f32) -> String {
    let hash_width = metrics(engine, "#", style, 10_000., None).2.max(scale);
    "#".repeat((width / hash_width).floor().clamp(1., 10_000.) as usize)
}

impl AccountingLine {
    fn shape(
        cell: &Cell,
        engine: &mut TextEngine,
        style: &Style,
        system: DateSystem,
    ) -> Option<Self> {
        use crate::number_format::Spacing;
        if cell.display.contains(['\r', '\n']) {
            return None;
        }
        let (text, spacing) = crate::number_format::positioned(
            &cell.value,
            cell.value_type,
            &style.number_format,
            system,
        )?;
        let marker = |c| {
            spacing
                .iter()
                .find_map(|&(key, op)| (key == c).then_some(op))
        };
        // Preserve other display transformations (such as an imported date display).
        let plain: String = text
            .chars()
            .map(|c| if marker(c).is_some() { ' ' } else { c })
            .collect();
        if plain != cell.display {
            return None;
        }
        let mut line = Self {
            parts: Vec::new(),
            width: 0.,
            height: 0.,
        };
        let mut rest = text.as_str();
        loop {
            let end = rest.find(|c| marker(c).is_some()).unwrap_or(rest.len());
            let run = &rest[..end];
            if style.text_rotation == 255 {
                for grapheme in run.graphemes(true) {
                    let (draws, height, width) = metrics(engine, grapheme, style, 1_000_000., None);
                    line.push(draws, height, width, false, true);
                }
            } else {
                let (draws, height, width) = metrics(engine, run, style, 1_000_000., None);
                line.push(draws, height, width, false, false);
            }
            rest = &rest[end..];
            let Some(c) = rest.chars().next() else { break };
            rest = &rest[c.len_utf8()..];
            let (operand, repeat) = match marker(c)? {
                Spacing::Reserve(c) => (c, false),
                Spacing::Repeat(c) => (c, true),
            };
            let mut utf8 = [0; 4];
            let (mut draws, height, width) = metrics(
                engine,
                operand.encode_utf8(&mut utf8),
                style,
                1_000_000.,
                None,
            );
            if !repeat {
                draws.clear();
            }
            line.push(draws, height, width, repeat, style.text_rotation == 255);
        }
        Some(line)
    }

    fn push(&mut self, glyphs: Vec<Draw>, height: f32, width: f32, repeat: bool, stacked: bool) {
        if stacked {
            self.width = self.width.max(width);
            if !repeat {
                self.height += height;
            }
        } else {
            if !repeat {
                self.width += width;
            }
            self.height = self.height.max(height);
        }
        self.parts.push(AccountingPart {
            glyphs,
            width,
            advance: if stacked { height } else { width },
            repeat,
        });
    }
}

fn supported_accounting_rotation(rotation: u16) -> bool {
    matches!(rotation, 0..=180 | 255)
}

fn positioned_text(
    cell: &Cell,
    engine: &mut TextEngine,
    style: &Style,
    [x, y, w, h]: [f32; 4],
    clip: [f32; 4],
    align: &str,
    (scale, system): (f32, DateSystem),
) -> Option<Vec<Draw>> {
    let stacked = style.text_rotation == 255;
    if !supported_accounting_rotation(style.text_rotation) || (style.wrap && !stacked) {
        return None;
    }
    let angle = cell_angle(style.text_rotation);
    let (sine, cosine) = crate::layout::rotation_trig(angle);
    let mut line = AccountingLine::shape(cell, engine, style, system)?;
    let projected = |width: f32, height: f32| {
        [
            width * cosine.abs() + height * sine.abs(),
            width * sine.abs() + height * cosine.abs(),
        ]
    };
    let [bw, bh] = projected(line.width, line.height);
    let fit_height = stacked || angle != 0.;
    if style.shrink_to_fit && !style.wrap && (bw > w || (fit_height && bh > h)) {
        let mut smaller = style.clone();
        let factor = (w / bw.max(0.01)).min(if fit_height { h / bh.max(0.01) } else { 1. });
        smaller.size = (style.size * factor).max(scale);
        line = AccountingLine::shape(cell, engine, &smaller, system)?;
    }
    if !stacked && angle == 0. && line.width > w + 0.1 * scale && cell.value_type == 1 {
        let text = width_hashes(engine, style, w, scale);
        let (glyphs, height, width) = metrics(engine, &text, style, 1_000_000., None);
        line = AccountingLine {
            parts: vec![AccountingPart {
                glyphs,
                width,
                advance: width,
                repeat: false,
            }],
            width,
            height,
        };
    }
    let AccountingLine {
        parts,
        width,
        height,
    } = line;
    let mut draws = vec![Draw::Clip {
        x: clip[0],
        y: clip[1],
        w: clip[2],
        h: clip[3],
    }];
    let [bw, bh] = projected(width, height);
    let along = |available: f32, used: f32, projection: f32| {
        if projection == 0. && available >= used {
            f32::INFINITY
        } else {
            (available - used).max(0.) / projection.max(f32::MIN_POSITIVE)
        }
    };
    let horizontal_slack = along(w, bw, cosine.abs());
    let mut slack = if stacked {
        (h - height).max(0.)
    } else if angle == 0. {
        horizontal_slack
    } else {
        horizontal_slack.min(along(h, bh, sine.abs()))
    };
    let vertical = match style.vertical.as_str() {
        "top" | "justify" => 0.,
        "center" | "distributed" => ((h - height) / 2.).max(0.),
        _ => (h - height).max(0.),
    };
    let filled = parts.iter().any(|p| p.repeat && p.advance > 0.);
    let mut offset = if angle != 0. || filled || stacked {
        0.
    } else {
        match align {
            "right" => w - width,
            "center" => (w - width) / 2.,
            _ => 0.,
        }
    };
    let origin = if stacked && filled {
        [x, y]
    } else if angle == 0. {
        [x, y + vertical]
    } else {
        rotated_origin(
            [x, y, w, h],
            [width + if filled { slack } else { 0. }, height],
            [sine, cosine],
            align,
            &style.vertical,
        )
    };
    for AccountingPart {
        glyphs,
        width,
        advance,
        repeat,
    } in parts
    {
        let place = |draw, offset| {
            if stacked {
                let x = match align {
                    "right" => (w - width).max(0.),
                    "center" => ((w - width) / 2.).max(0.),
                    _ => 0.,
                };
                crate::layout::transform_draw(draw, 1., origin[0] + x, origin[1] + offset)
            } else {
                let draw = crate::layout::transform_draw(draw, 1., offset, 0.);
                rotate_cell_draw(draw, origin, [sine, cosine], angle)
            }
        };
        if repeat {
            if advance > 0. {
                let count = (slack / advance).floor();
                if !glyphs.is_empty() {
                    let [first, end] = if angle == 0. {
                        let axis = usize::from(stacked);
                        let start = origin[axis] + offset;
                        [
                            ((clip[axis] - start) / advance).floor().max(0.) as usize,
                            ((clip[axis] + clip[axis + 2] - start) / advance)
                                .ceil()
                                .min(count) as usize,
                        ]
                    } else {
                        [0, count as usize]
                    };
                    for index in (first..end).take(10_000 / glyphs.len()) {
                        let dx = offset + index as f32 * advance;
                        draws.extend(glyphs.iter().cloned().map(|d| place(d, dx)));
                    }
                }
                // Keep the suffix anchored even when the remainder cannot
                // fit another whole copy of the fill character.
                offset += slack;
                slack = 0.;
            }
        } else {
            draws.extend(glyphs.into_iter().map(|d| place(d, offset)));
            offset += advance;
        }
    }
    draws.push(Draw::EndClip);
    Some(draws)
}

fn cell_angle(rotation: u16) -> f32 {
    match rotation {
        0..=90 => -f32::from(rotation),
        91..=180 => f32::from(rotation) - 90.,
        _ => 0.,
    }
}

fn stacked_text(text: &str, mut record_line: impl FnMut(usize, usize)) -> String {
    stacked_text_with_positions(text, &mut record_line, |_, _, _| {})
}

pub(crate) fn stacked_text_with_positions(
    text: &str,
    mut record_line: impl FnMut(usize, usize),
    mut record_cluster: impl FnMut(usize, usize, usize),
) -> String {
    let mut stacked = String::with_capacity(text.len());
    let mut units = 0;
    let mut line = 0;
    let mut previous_glyph = false;
    for (start, cluster) in text.grapheme_indices(true) {
        record_line(units, line);
        units += cluster.encode_utf16().count();
        if crate::formats::word_runs::is_zero_width_control_cluster(cluster) {
            continue;
        }
        if cluster.contains(['\r', '\n']) {
            stacked.push('\n');
            if !previous_glyph {
                line += 1;
            }
            previous_glyph = false;
        } else {
            if previous_glyph {
                stacked.push('\n');
            }
            record_cluster(start, start + cluster.len(), stacked.len());
            stacked.push_str(cluster);
            line += 1;
            previous_glyph = true;
        }
    }
    record_line(units, line);
    stacked
}

fn cell_layout_runs<'a>(cell: &'a Cell, text: &str) -> std::borrow::Cow<'a, [CellTextRun]> {
    if let Some(runs) = cell.current_rich_text(text) {
        return runs.into();
    }
    if cell.style.cell_script.direction() != 0 && !text.is_empty() {
        return vec![CellTextRun {
            range: 0..text.len(),
            script: Some(cell.style.cell_script),
            ..Default::default()
        }]
        .into();
    }
    (&[][..]).into()
}

fn cell_text_for_layout(cell: &Cell) -> (String, std::borrow::Cow<'_, [CellTextRun]>) {
    let text = &cell.display;
    let runs = cell_layout_runs(cell, text);
    if cell.style.text_rotation != 255 {
        return (text.clone(), runs);
    }
    let (stacked, runs) = stacked_cell_text(text, &runs, |_, _| {});
    (stacked, runs.into())
}

fn stacked_cell_text(
    text: &str,
    runs: &[CellTextRun],
    record_line: impl FnMut(usize, usize),
) -> (String, Vec<CellTextRun>) {
    let mut stacked_runs = Vec::new();
    let mut first = 0;
    let stacked = stacked_text_with_positions(text, record_line, |start, end, target| {
        while runs.get(first).is_some_and(|run| run.range.end <= start) {
            first += 1;
        }
        for run in &runs[first..] {
            if run.range.start >= end {
                break;
            }
            let from = run.range.start.max(start);
            let to = run.range.end.min(end);
            if from < to {
                let mut run = run.clone();
                run.range = target + from - start..target + to - start;
                stacked_runs.push(run);
            }
        }
    });
    (stacked, stacked_runs)
}

fn shape_stacked_phonetic(
    engine: &mut TextEngine,
    cell: &Cell,
    style: &Style,
    available_height: f32,
) -> Option<(Vec<Draw>, f32, f32)> {
    if style.text_rotation != 255
        || !cell.show_phonetic
        || !cell.has_current_phonetic()
        || cell.display != cell.input.strip_prefix('\'').unwrap_or(&cell.input)
    {
        return None;
    }
    let base = &cell.display;
    let readings = cell.effective_phonetic_runs(base);
    if readings.is_empty() {
        return None;
    }
    let mut lines = std::collections::BTreeMap::new();
    let (stacked, rich_runs) =
        stacked_cell_text(base, &cell_layout_runs(cell, base), |units, line| {
            lines.insert(units, line);
        });
    let mut base_style = style.clone();
    base_style.wrap = false;
    let (mut draws, height, base_width, base_lines) = if rich_runs.is_empty() {
        let left = Some(cosmic_text::Align::Left);
        let (_, _, base_width) = metrics(engine, &stacked, &base_style, 100_000., left);
        let (draws, height, _, lines) = engine.shape_cell_column(
            &stacked,
            &base_style,
            base_width.max(1.),
            available_height,
            cosmic_text::Align::Center,
        );
        (draws, height, base_width, lines)
    } else {
        base_style.horizontal = "center".into();
        let scale = base_style.size / cell.style.size;
        let (_, _, width) = engine.shape_rich_cell_lines(
            &stacked,
            &base_style,
            &rich_runs,
            scale,
            [100_000., 0.],
            Some(cosmic_text::Align::Left),
        );
        let (draws, height, _, lines) = engine.shape_rich_cell_with_lines(
            &stacked,
            &base_style,
            &rich_runs,
            scale,
            [width.max(1.), available_height],
            Some(cosmic_text::Align::Center),
        );
        (draws, height, width, lines)
    };
    let mut ruby_style = cell.scaled_phonetic_font(style.size);
    ruby_style.wrap = false;
    ruby_style.reading_order = CellReadingOrder::Context;
    ruby_style.vertical = if cell.phonetic_alignment == Some(PhoneticAlignment::Distributed) {
        "distributed".into()
    } else {
        "top".into()
    };
    let mut ruby_width: f32 = 0.;
    let alignment = cell.phonetic_alignment;
    let runs = readings.iter().filter_map(|run| {
        let (Some(&start), Some(&end)) = (lines.get(&run.start), lines.get(&run.end)) else {
            return None;
        };
        let (first, last) = base_lines
            .get(start)
            .zip(end.checked_sub(1).and_then(|i| base_lines.get(i)))?;
        Some((&run.text, first.top, last.top + last.height - first.top))
    });
    let mut draw_reading = |reading: &str, top, available| {
        let reading = cell
            .phonetic_type
            .unwrap_or(PhoneticType::NoConversion)
            .display(reading);
        let reading = stacked_text(&reading, |_, _| {});
        if reading.is_empty() {
            return;
        }
        let (reading_draws, reading_height, width, _) = engine.shape_cell_column(
            &reading,
            &ruby_style,
            100_000.,
            available,
            cosmic_text::Align::Left,
        );
        let factor = (available / reading_height.max(0.01)).min(1.);
        let gap = (available - reading_height * factor).max(0.);
        let offset = match alignment {
            Some(PhoneticAlignment::Left | PhoneticAlignment::NoControl) => 0.,
            _ => gap / 2.,
        };
        ruby_width = ruby_width.max(width * factor);
        draws.extend(
            reading_draws
                .into_iter()
                .map(|draw| crate::layout::transform_draw(draw, factor, base_width, top + offset)),
        );
    };
    if alignment == Some(PhoneticAlignment::NoControl) {
        let reading: String = runs.map(|(text, _, _)| text.as_str()).collect();
        if let Some((first, last)) = base_lines.first().zip(base_lines.last()) {
            draw_reading(&reading, first.top, last.top + last.height - first.top);
        }
    } else {
        for (reading, top, available) in runs {
            draw_reading(reading, top, available);
        }
    }
    if ruby_width <= 0. {
        return None;
    }
    Some(fit_phonetic_ink(
        engine,
        (draws, height, base_width + ruby_width),
    ))
}

fn fit_phonetic_ink(
    engine: &mut TextEngine,
    (mut draws, height, width): (Vec<Draw>, f32, f32),
) -> (Vec<Draw>, f32, f32) {
    // Fallback glyphs and combining marks can extend past their advances.
    let [mut left, mut top, mut right, mut bottom] = [0_f32, 0_f32, width, height];
    for draw in &draws {
        if let Draw::Glyph(glyph) = draw
            && let Some(corners) = engine.transformed_glyph_ink_corners(glyph, 4.)
        {
            for [x, y] in corners {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    if left < 0. || top < 0. {
        draws = draws
            .into_iter()
            .map(|draw| crate::layout::transform_draw(draw, 1., -left, -top))
            .collect();
    }
    (draws, bottom - top, right - left)
}

fn shape_rotated_phonetic(
    engine: &mut TextEngine,
    cell: &Cell,
    style: &Style,
    width: f32,
    align: Option<cosmic_text::Align>,
) -> Option<(Vec<Draw>, f32, f32)> {
    let layout = if style.wrap {
        let layout = engine.shape_cell_phonetic(cell, style, width, align, None)?;
        if matches!(
            align,
            Some(cosmic_text::Align::Center | cosmic_text::Align::Right)
        ) && layout.2 + 0.01 < width
        {
            // Rotation aligns the measured block, so align its contents to that same block.
            let block_width = (layout.2 + 0.01).max(1.);
            let (draws, height, measured) =
                engine.shape_cell_phonetic(cell, style, block_width, align, None)?;
            (draws, height, measured.max(block_width))
        } else {
            layout
        }
    } else {
        let base_width = phonetic_base_width(engine, cell, style, width);
        if cell.phonetic_alignment == Some(PhoneticAlignment::NoControl) {
            let width = phonetic_layout_width(cell, engine, style, base_width, width);
            let (draws, height, _) = engine.shape_cell_phonetic(cell, style, width, align, None)?;
            (draws, height, width)
        } else {
            engine.shape_cell_phonetic(cell, style, base_width.max(1.), align, None)?
        }
    };
    Some(fit_phonetic_ink(engine, layout))
}

fn rotated_wrap_width(width: f32, height: f32, sine: f32, cosine: f32) -> f32 {
    width * cosine.abs() + height * sine.abs()
}

fn fit_cell_font<T>(
    style: &mut Style,
    minimum: f32,
    factor: f32,
    initial: (T, f32, f32),
    mut measure: impl FnMut(&Style) -> (T, f32, f32),
    fits: impl Fn(f32, f32) -> bool,
) -> (T, f32, f32) {
    let previous = style.size;
    style.size = (previous * factor.min(1.)).max(minimum);
    if style.size == previous {
        return initial;
    }
    let estimated = measure(style);
    if style.size <= minimum || fits(estimated.2, estimated.1) {
        return estimated;
    }
    // A proportional estimate can let a reading decompress, so confirm the
    // dimensions of the shaped text at the actual size.
    let mut upper = style.size;
    let mut lower = minimum;
    style.size = lower;
    let mut fitted = measure(style);
    for _ in 0..7 {
        style.size = (lower + upper) * 0.5;
        let candidate = measure(style);
        if fits(candidate.2, candidate.1) {
            lower = style.size;
            fitted = candidate;
        } else {
            upper = style.size;
        }
    }
    style.size = lower;
    fitted
}

fn phonetic_base_width(engine: &mut TextEngine, cell: &Cell, style: &Style, width: f32) -> f32 {
    let text = &cell.display;
    let runs = cell_layout_runs(cell, text);
    if !runs.is_empty() {
        let natural = Style {
            horizontal: "left".into(),
            ..style.clone()
        };
        engine
            .shape_rich_cell_lines(
                text,
                &natural,
                &runs,
                style.size / cell.style.size,
                [width, 0.],
                None,
            )
            .2
    } else {
        metrics(engine, text, style, width, None).2
    }
}

fn rotated_origin(
    [x, y, w, h]: [f32; 4],
    [width, height]: [f32; 2],
    [sine, cosine]: [f32; 2],
    align: &str,
    vertical: &str,
) -> [f32; 2] {
    let min_x = (width * cosine).min(0.) + (-height * sine).min(0.);
    let min_y = (width * sine).min(0.) + (height * cosine).min(0.);
    let bw = width * cosine.abs() + height * sine.abs();
    let bh = width * sine.abs() + height * cosine.abs();
    [
        x - min_x
            + match align {
                "right" => (w - bw).max(0.),
                "center" => ((w - bw) / 2.).max(0.),
                _ => 0.,
            },
        y - min_y
            + match vertical {
                "top" | "justify" => 0.,
                "center" | "distributed" => ((h - bh) / 2.).max(0.),
                _ => (h - bh).max(0.),
            },
    ]
}

fn rotate_cell_draw(
    mut draw: Draw,
    [dx, dy]: [f32; 2],
    [sine, cosine]: [f32; 2],
    angle: f32,
) -> Draw {
    let point = |x, y| (dx + x * cosine - y * sine, dy + x * sine + y * cosine);
    match &mut draw {
        Draw::Glyph(g) => {
            (g.x, g.y) = point(g.x, g.y);
            g.rotation += angle;
        }
        Draw::Line { x, y, x2, y2, .. } => {
            (*x, *y) = point(*x, *y);
            (*x2, *y2) = point(*x2, *y2);
        }
        _ => {}
    }
    draw
}

pub fn text_draws(cell: &Cell, engine: &mut TextEngine, rect: [f32; 4], scale: f32) -> Vec<Draw> {
    text_draws_clipped(
        cell,
        engine,
        rect,
        rect,
        (scale, DateSystem::default(), None),
        false,
        false,
    )
}

pub(crate) fn ruby_preview_draws(
    cell: &Cell,
    engine: &mut TextEngine,
    [width, height]: [f32; 2],
    right_to_left: bool,
) -> Vec<Draw> {
    const POINTS_TO_PIXELS: f32 = 4. / 3.;
    let available_width = width / POINTS_TO_PIXELS;
    let natural_width = if cell.style.wrap && cell.style.text_rotation == 0 {
        available_width
    } else {
        required_width(cell, engine, DateSystem::default(), None).max(available_width)
    };
    let natural_height = required_height(cell, engine, natural_width).max(height / POINTS_TO_PIXELS);
    let fit = (width / natural_width).min(height / natural_height);
    let x = (width - natural_width * fit) * 0.5;
    let y = (height - natural_height * fit) * 0.5;
    let mut sample = Sheet::new("");
    sample.right_to_left = right_to_left;
    sample.cells.insert("A1".into(), cell.clone());
    sheet_draws(
        &sample,
        &[(1, 0., natural_height)],
        &[(1, 0., natural_width)],
        engine,
        1.,
        false,
    )
    .into_iter()
    .map(|draw| crate::layout::transform_draw(draw, fit, x, y))
    .collect()
}

#[test]
fn ruby_preview_fits_a_stacked_parent_in_the_ribbon() {
    let mut cell = Cell {
        input: "東京日本橋".into(),
        display: "東京日本橋".into(),
        original_input: Some("東京日本橋".into()),
        phonetic_text: Some("とうきょうにほんばし".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 5,
            text: "とうきょうにほんばし".into(),
        }],
        show_phonetic: true,
        value_type: 2,
        ..Default::default()
    };
    cell.style.text_rotation = 255;
    cell.style.size = 28.;
    let [width, height] = [132., 44.];
    cell.style.gradient_fill = Some(crate::model::CellGradient {
        angle: 0.,
        path: None,
        stops: vec![(0, [255, 240, 200]), (100_000, [200, 240, 255])],
    });
    let draws = ruby_preview_draws(&cell, &mut TextEngine::default(), [width, height], false);
    assert!(draws.iter().any(|draw| matches!(draw, Draw::GradientFill { .. })));
    let glyph = |text| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (first, last) = (glyph("東"), glyph("橋"));
    assert!(first.y >= 0. && first.y < last.y && last.y <= height);
    assert!(glyph("と").x > first.x && glyph("し").y <= height);
}

fn text_draws_clipped(
    cell: &Cell,
    engine: &mut TextEngine,
    rect: [f32; 4],
    clip: [f32; 4],
    (scale, system, normal_spaces): (f32, DateSystem, Option<f32>),
    whole_repeats: bool,
    repeat_from_right: bool,
) -> Vec<Draw> {
    text_and_accounting_underline(
        cell,
        engine,
        rect,
        clip,
        (scale, system, normal_spaces),
        (whole_repeats, repeat_from_right),
        rect,
    )
}

fn text_and_accounting_underline(
    cell: &Cell,
    engine: &mut TextEngine,
    rect: [f32; 4],
    clip: [f32; 4],
    scale_and_system: (f32, DateSystem, Option<f32>),
    repeats: (bool, bool),
    cell_bounds: [f32; 4],
) -> Vec<Draw> {
    let mut draws = cell_text_draws_clipped(cell, engine, rect, clip, scale_and_system, repeats);
    let count = accounting_underline_count(cell);
    if count == 0
        || cell.display.is_empty()
        || !cell.style.size.is_finite()
        || cell.style.size <= 0.
    {
        return draws;
    }
    let [x, y, w, h] = cell_bounds;
    let scale = scale_and_system.0;
    let stroke = (0.5 * scale).max(cell.style.size * scale / 20.);
    let left = (x + 2. * scale).max(clip[0]);
    let right = (x + w - 2. * scale).min(clip[0] + clip[2]);
    let clip_top = y.max(clip[1]);
    let clip_bottom = (y + h).min(clip[1] + clip[3]);
    if right > left {
        let color = cell.display_color.unwrap_or(cell.style.color);
        for index in 0..count {
            let line_y = y + h - scale - stroke * (0.5 + 2. * f32::from(index));
            let (top, bottom) = (line_y - stroke / 2., line_y + stroke / 2.);
            let (paint_top, paint_bottom) = (top.max(clip_top), bottom.min(clip_bottom));
            if paint_top < paint_bottom {
                let (y, width) = if paint_top == top && paint_bottom == bottom {
                    (line_y, stroke)
                } else {
                    let width = paint_bottom - paint_top;
                    (paint_top + width / 2., width)
                };
                draws.push(Draw::Line {
                    x: left,
                    y,
                    x2: right,
                    y2: y,
                    width,
                    color,
                });
            }
        }
    }
    draws
}

fn accounting_underline_count(cell: &Cell) -> u8 {
    match cell.style.underline.as_str() {
        "singleAccounting" => 1,
        "doubleAccounting" => 2,
        _ => 0,
    }
}

#[test]
fn accounting_underline_stays_with_the_cell_when_text_overflows() {
    let mut sheet = Sheet::new("Sheet");
    sheet.default_column_width = 40.;
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "Text that extends into another cell".into();
    cell.display.clone_from(&cell.input);
    cell.style.wrap = false;
    cell.style.underline = "doubleAccounting".into();
    let mut engine = TextEngine::default();
    let rows = [(1, 0., 30.)];
    let columns = [(1, 0., 40.), (2, 40., 40.), (3, 80., 40.)];
    let draws = sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false);
    assert!(
        draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(g) if g.x > 40.))
    );
    let rules: Vec<_> = draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line { x, y, x2, y2, .. } => Some((*x, *y, *x2, *y2)),
            _ => None,
        })
        .collect();
    assert_eq!(rules.len(), 2);
    for (x, y, x2, y2) in rules {
        assert_eq!((x, x2, y2), (2., 38., y));
        assert!((25. ..30.).contains(&y));
    }
}

#[test]
fn accounting_underline_prints_in_a_row_too_short_for_the_cell_value() {
    let mut cell = Cell::default();
    cell.display = "42".into();
    cell.style.horizontal = "right".into();
    cell.style.underline = "singleAccounting".into();
    let bounds = [0., 0., 120., 1.9];
    let draws = text_draws_clipped(
        &cell,
        &mut TextEngine::default(),
        bounds,
        [0., 0., 40., 1.9],
        (1., DateSystem::default(), None),
        false,
        false,
    );
    assert!(draws.iter().any(|draw| matches!(
        draw,
        Draw::Line { x, x2, y, y2, .. }
            if (*x, *x2) == (2., 40.) && y == y2 && *y > 0.
    )));
}

#[test]
fn accounting_underline_keeps_the_visible_part_at_a_print_boundary() {
    let mut cell = Cell::default();
    cell.display = "42".into();
    cell.style.size = 20.;
    cell.style.underline = "singleAccounting".into();
    let bounds = [0., 0., 40., 30.];
    let draws = text_draws_clipped(
        &cell,
        &mut TextEngine::default(),
        bounds,
        [0., 0., 40., 28.5],
        (1., DateSystem::default(), None),
        false,
        false,
    );
    assert!(draws.iter().any(|draw| matches!(
        draw,
        Draw::Line { x, y, x2, y2, width, .. }
            if (*x, *y, *x2, *y2, *width) == (2., 28.25, 38., 28.25, 0.5)
    )));
}

fn cell_text_draws_clipped(
    cell: &Cell,
    engine: &mut TextEngine,
    rect: [f32; 4],
    clip: [f32; 4],
    (scale, system, normal_spaces): (f32, DateSystem, Option<f32>),
    (whole_repeats, repeat_from_right): (bool, bool),
) -> Vec<Draw> {
    let [x, y, w, h] = rect;
    if cell.display.is_empty() || w <= 0. || h <= 0. {
        return vec![];
    }
    let mut style = cell.style.clone();
    if let Some(color) = cell.display_color {
        style.color = color;
    }
    if !style.size.is_finite() || style.size <= 0. {
        return vec![];
    }
    style.size *= scale;
    if accounting_underline_count(cell) != 0 {
        style.underline = "none".into();
    }
    let (mut text, rich_runs) = cell_text_for_layout(cell);
    let align = horizontal(cell);
    let align_value = text_alignment(align);
    let mut left = 2. * scale;
    let mut right = 2. * scale;
    if matches!(align, "left" | "right" | "distributed") {
        let indent = indent_width(cell, &style, engine, normal_spaces);
        if matches!(align, "right" | "distributed") {
            right += indent;
        }
        if matches!(align, "left" | "distributed") {
            left += indent;
        }
    }
    // At fractional zoom, subtracting each inset separately can round an
    // exact-fit line below its required width and force an extra wrap.
    let cw = (w - (left + right)).max(0.);
    let ch = (h - 2. * scale).max(0.);
    if cw <= 0. || ch <= 0. {
        return vec![];
    }
    let invalid_number = style.text_rotation == 0
        && cell.value_type == 1
        && text == "####"
        && cell.number().is_some_and(|number| {
            crate::number_format::has_invalid_numeric_display(number, &style.number_format, system)
        });
    if invalid_number {
        text = width_hashes(engine, &style, cw, scale);
        style.wrap = false;
        style.shrink_to_fit = false;
    }
    if let Some(draws) = positioned_text(
        cell,
        engine,
        &style,
        [x + left, y + scale, cw, ch],
        clip,
        align,
        (scale, system),
    ) {
        return draws;
    }
    let shrink_stacked = style.shrink_to_fit && !style.wrap;
    let stacked_height = if shrink_stacked { 0. } else { ch };
    if let Some((mut draws, mut height, mut width)) =
        shape_stacked_phonetic(engine, cell, &style, stacked_height)
    {
        let factor = if shrink_stacked {
            (cw / width.max(0.01)).min(ch / height.max(0.01)).min(1.)
        } else {
            1.
        };
        if shrink_stacked
            && matches!(style.vertical.as_str(), "justify" | "distributed")
            && ch > height * factor + 0.01
            && let Some((spaced, spaced_height, spaced_width)) =
                shape_stacked_phonetic(engine, cell, &style, ch / factor)
            && spaced_width * factor <= cw + 0.01
        {
            draws = spaced;
            height = spaced_height;
            width = spaced_width;
        }
        let slack_x = cw - width * factor;
        let slack_y = (ch - height * factor).max(0.);
        let dx = x
            + left
            + match align {
                "right" => slack_x,
                "center" => slack_x / 2.,
                "distributed" => slack_x.max(0.) / 2.,
                _ => 0.,
            };
        let dy = y
            + scale
            + match style.vertical.as_str() {
                "top" | "justify" => 0.,
                "center" | "distributed" => slack_y / 2.,
                _ => slack_y,
            };
        let mut out = vec![Draw::Clip {
            x: clip[0],
            y: clip[1],
            w: clip[2],
            h: clip[3],
        }];
        out.extend(
            draws
                .into_iter()
                .map(|draw| crate::layout::transform_draw(draw, factor, dx, dy)),
        );
        out.push(Draw::EndClip);
        return out;
    }
    let angle = cell_angle(style.text_rotation);
    let (sine, cosine) = crate::layout::rotation_trig(angle);
    let local_width = if style.wrap {
        if angle == 0. {
            cw
        } else {
            rotated_wrap_width(cw, ch, sine, cosine)
        }
    } else {
        1_000_000.
    };
    let repeats = align == "fill" && !style.wrap && style.text_rotation == 0 && !invalid_number;
    let show_phonetic = style.text_rotation != 255 && cell.show_phonetic;
    let spread_x = matches!(align, "justify" | "distributed");
    let spread_y = matches!(style.vertical.as_str(), "justify" | "distributed");
    let rich_runs = (!rich_runs.is_empty()).then_some(rich_runs.as_ref());
    let measure = |engine: &mut TextEngine, style: &Style| {
        if show_phonetic
            && (repeats || angle != 0. || (style.shrink_to_fit && !style.wrap))
            && let Some(layout) = if angle == 0. {
                let base_width = phonetic_base_width(engine, cell, style, local_width);
                let ruby_width = if repeats {
                    phonetic_layout_width(cell, engine, style, base_width, cw)
                } else {
                    cw.max(base_width)
                };
                engine
                    .shape_cell_phonetic(cell, style, ruby_width, align_value, None)
                    .map(|(draws, height, width)| {
                        (draws, height, if repeats { ruby_width } else { width })
                    })
            } else if spread_x {
                let natural_style = Style {
                    horizontal: "left".into(),
                    ..style.clone()
                };
                shape_rotated_phonetic(
                    engine,
                    cell,
                    &natural_style,
                    local_width,
                    Some(cosmic_text::Align::Left),
                )
            } else {
                shape_rotated_phonetic(engine, cell, style, local_width, align_value)
            }
        {
            return (Some(layout.0), layout.1, layout.2);
        }
        if let Some(runs) = rich_runs {
            let natural = Style {
                horizontal: "left".into(),
                ..style.clone()
            };
            let (_, height, width) = engine.shape_rich_cell_lines(
                &text,
                &natural,
                runs,
                style.size / cell.style.size,
                [local_width, 0.],
                None,
            );
            return (None, height, width);
        }
        let (_, height, width) = metrics(engine, &text, style, local_width, None);
        (None, height, width)
    };
    // Unrotated wrapped text is laid out below at the cell width. Its
    // natural dimensions are unnecessary for alignment or shrink-to-fit.
    let (mut phonetic_draws, mut th, mut tw) = if angle == 0. && style.wrap {
        (None, 0., 0.)
    } else {
        measure(engine, &style)
    };
    let original_size = style.size;
    if style.shrink_to_fit && !style.wrap {
        let projected = |width: f32, height: f32| {
            [
                width * cosine.abs() + height * sine.abs(),
                width * sine.abs() + height * cosine.abs(),
            ]
        };
        let [bw, bh] = projected(tw, th);
        let fit_height = angle != 0. || phonetic_draws.is_some();
        let factor = (cw / bw.max(0.01)).min(if fit_height { ch / bh.max(0.01) } else { 1. });
        let fits = |width, height| {
            let [width, height] = projected(width, height);
            width <= cw + 0.01 && (!fit_height || height <= ch + 0.01)
        };
        (phonetic_draws, th, tw) = fit_cell_font(
            &mut style,
            scale,
            factor,
            (phonetic_draws, th, tw),
            |style| measure(engine, style),
            fits,
        );
    }
    let width_tolerance = 0.1 * scale;
    if angle == 0.
        && cell.value_type == 1
        && !style.wrap
        && !style.shrink_to_fit
        && tw > cw + width_tolerance
        && let Some(number) = cell.number()
        && let Some(number) =
            crate::number_format::general_section_value(number, &style.number_format)
    {
        let decimal = number.abs() < 1e11 && (number == 0. || number.abs() >= 1e-9);
        let decimals = (0..=15).rev().filter(|_| decimal).filter_map(|precision| {
            let candidate = format!("{number:.precision$}");
            let candidate = if candidate.contains('.') {
                candidate
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string()
            } else {
                candidate
            };
            if number != 0. && candidate.parse::<f64>().ok() == Some(0.) {
                return None;
            }
            Some(candidate)
        });
        let scientific = (0..=14)
            .rev()
            .map(|precision| crate::model::format_scientific(number, precision));
        for candidate in decimals.chain(scientific) {
            let size = metrics(engine, &candidate, &style, 1_000_000., None);
            if size.2 <= cw + width_tolerance {
                text = candidate;
                th = size.1;
                tw = size.2;
                break;
            }
        }
    }
    if angle == 0. && cell.value_type == 1 && !style.wrap && tw > cw + width_tolerance {
        style.size = original_size;
        text = width_hashes(engine, &style, cw, scale);
        let size = metrics(engine, &text, &style, 1_000_000., None);
        th = size.1;
        tw = size.2;
    }
    let mut out = vec![Draw::Clip {
        x: clip[0],
        y: clip[1],
        w: clip[2],
        h: clip[3],
    }];
    if angle == 0. {
        // cosmic-text clamps alignment offsets to zero for an overwide run.
        // Shape without truncating its alignment box, then position the full
        // run against the cell anchor before clipping it.
        let shape_width = if style.wrap { cw } else { cw.max(tw) };
        let offset = match align {
            "right" => cw - shape_width,
            "center" => (cw - shape_width) / 2.,
            _ => 0.,
        };
        let phonetic = if style.text_rotation == 0 && show_phonetic && text == cell.display {
            let ruby_width = if repeats { tw.max(1.) } else { shape_width };
            engine.shape_cell_phonetic_with_top_clip(
                cell,
                &style,
                ruby_width,
                align_value,
                Some(ch),
            )
        } else {
            None
        };
        let rendered_phonetic = phonetic.is_some();
        let top_clip = phonetic.as_ref().map_or(0., |(_, _, _, clip)| *clip);
        let (draws, th) = phonetic
            .map(|(draws, height, _, _)| (draws, height))
            .unwrap_or_else(|| {
                if let Some(runs) = rich_runs {
                    let (draws, height, _) = engine.shape_rich_cell_lines(
                        &text,
                        &style,
                        runs,
                        style.size / cell.style.size,
                        [shape_width, ch],
                        align_value,
                    );
                    return (draws, height);
                }
                engine.shape_cell_lines(&text, &style, shape_width, ch, align_value)
            });
        let spare_height = ch - th;
        let vertical_offset = if top_clip > 0. {
            // Clip the reading above the first line so its parent stays visible.
            -top_clip
        } else {
            match style.vertical.as_str() {
                "top" => 0.,
                "center" | "distributed" => (spare_height / 2.).max(0.),
                "justify" => 0.,
                _ => spare_height.max(0.),
            }
        };
        let dy = y + scale + vertical_offset;
        let origin = x + left + offset;
        if repeats && tw.is_finite() && tw > 0. {
            let copies = (cw / tw).floor().max(1.) as usize;
            let origin = if repeat_from_right {
                origin + cw - copies as f32 * tw
            } else {
                origin
            };
            let first = (clip[0] - origin) / tw;
            let end = (clip[0] + clip[2] - origin) / tw;
            let (first, end) = if whole_repeats && rendered_phonetic && cw >= tw {
                let whole_first = (first - 0.0001).ceil().max(0.);
                let whole_end = (end + 0.0001).floor().min(copies as f32);
                if whole_first < whole_end {
                    (whole_first, whole_end)
                } else {
                    // A narrow page band can still print the clipped portion.
                    (first.floor(), end.ceil())
                }
            } else {
                (first.floor(), end.ceil())
            };
            let first = first.max(0.) as usize;
            let end = (end.max(0.) as usize).min(copies);
            let limit = (10_000 / draws.len().max(1)).max(1);
            for index in (first..end).take(limit) {
                let left = origin + index as f32 * tw;
                out.extend(
                    draws
                        .iter()
                        .cloned()
                        .map(|draw| crate::layout::transform_draw(draw, 1., left, dy)),
                );
            }
        } else {
            out.extend(
                draws
                    .into_iter()
                    .map(|draw| crate::layout::transform_draw(draw, 1., origin, dy)),
            );
        }
    } else {
        let draws = if spread_x || spread_y {
            // Expand the unrotated layout only as far as its projected bounds
            // fit the cell. If both axes grow, share the available room.
            let (sin, cos) = crate::layout::rotation_trig(angle);
            let (sin, cos) = (sin.abs(), cos.abs());
            let slack_x = (cw - tw * cos - th * sin).max(0.);
            let slack_y = (ch - tw * sin - th * cos).max(0.);
            let growth = |horizontal, vertical| {
                let by_width = if horizontal > 0. {
                    slack_x / horizontal
                } else {
                    f32::INFINITY
                };
                let by_height = if vertical > 0. {
                    slack_y / vertical
                } else {
                    f32::INFINITY
                };
                by_width.min(by_height)
            };
            let base_height = if spread_y && phonetic_draws.is_some() {
                metrics(engine, &text, &style, tw.max(1.), None).1
            } else {
                th
            };
            let spread_lines = spread_y && base_height > style.size * 1.2 + 0.01;
            let share = if spread_x && spread_lines && sin > 0. && cos > 0. {
                0.5
            } else {
                1.
            };
            let layout_width = tw
                + if spread_x {
                    growth(cos, sin) * share
                } else {
                    0.
                };
            let layout_height = th
                + if spread_lines {
                    growth(sin, cos) * share
                } else {
                    0.
                };
            if let Some(mut fitted) = phonetic_draws {
                let (natural_width, natural_height) = (tw, th);
                let max_width = cw.max(tw * cos + th * sin);
                let max_height = ch.max(tw * sin + th * cos);
                let (mut lower, mut upper, mut fraction) = (0., 1., 1.);
                // Extra width can let a previously compressed reading grow taller.
                // Recheck the projected bounds and retain the largest fitting layout tried.
                for _ in 0..6 {
                    let width = natural_width + (layout_width - natural_width) * fraction;
                    let height = natural_height + (layout_height - natural_height) * fraction;
                    let Some(layout) = engine.shape_cell_phonetic(
                        cell,
                        &style,
                        width.max(1.),
                        align_value,
                        Some(height),
                    ) else {
                        break;
                    };
                    let (draws, height, width) = fit_phonetic_ink(engine, layout);
                    if width * cos + height * sin <= max_width + 0.01
                        && width * sin + height * cos <= max_height + 0.01
                    {
                        fitted = draws;
                        tw = width;
                        th = height;
                        if fraction == 1. {
                            break;
                        }
                        lower = fraction;
                    } else {
                        upper = fraction;
                    }
                    fraction = (lower + upper) * 0.5;
                }
                fitted
            } else if let Some(runs) = rich_runs {
                let (draws, height, width) = engine.shape_rich_cell_lines(
                    &text,
                    &style,
                    runs,
                    style.size / cell.style.size,
                    [layout_width.max(1.), layout_height],
                    align_value,
                );
                tw = width;
                th = height;
                draws
            } else {
                let (draws, height) = engine.shape_cell_lines(
                    &text,
                    &style,
                    layout_width.max(1.),
                    layout_height,
                    align_value,
                );
                tw = layout_width;
                th = height;
                draws
            }
        } else {
            phonetic_draws.unwrap_or_else(|| {
                if let Some(runs) = rich_runs {
                    return engine
                        .shape_rich_cell_lines(
                            &text,
                            &style,
                            runs,
                            style.size / cell.style.size,
                            [tw.max(1.), th],
                            align_value,
                        )
                        .0;
                }
                metrics(engine, &text, &style, tw.max(1.), align_value).0
            })
        };
        let mut origin = rotated_origin(
            [x + left, y + scale, cw, ch],
            [tw, th],
            [sine, cosine],
            align,
            &style.vertical,
        );
        if !style.wrap {
            let slack = (cw - tw * cosine.abs() - th * sine.abs()).min(0.);
            origin[0] += match align {
                "right" => slack,
                "center" => slack / 2.,
                _ => 0.,
            };
        }
        out.extend(
            draws
                .into_iter()
                .map(|draw| rotate_cell_draw(draw, origin, [sine, cosine], angle)),
        );
    }
    out.push(Draw::EndClip);
    out
}
pub fn required_height(cell: &Cell, engine: &mut TextEngine, width: f32) -> f32 {
    required_height_in(cell, engine, width, DateSystem::default(), None)
}

fn required_height_in(
    cell: &Cell,
    engine: &mut TextEngine,
    width: f32,
    system: DateSystem,
    normal_spaces: Option<f32>,
) -> f32 {
    if !cell.style.size.is_finite() || !width.is_finite() || width <= 0. {
        return 0.;
    }
    if cell.display.is_empty() {
        return cell.style.size * 1.2 + 2.;
    }
    let mut style = cell.style.clone();
    style.size = style.size.clamp(0.1, 1000.);
    let align = horizontal(cell);
    let indent = if matches!(align, "left" | "right" | "distributed") {
        let sides = if align == "distributed" { 2. } else { 1. };
        indent_width(cell, &style, engine, normal_spaces) * sides
    } else {
        0.
    };
    if let Some((_, height, text_width)) = shape_stacked_phonetic(engine, cell, &style, 0.) {
        let factor = if style.shrink_to_fit && !style.wrap {
            ((width - 4. - indent).max(0.) / text_width.max(0.01)).min(1.)
        } else {
            1.
        };
        return height * factor + 2.;
    }
    let (text, rich_runs) = cell_text_for_layout(cell);
    let available = (width - 4. - indent).max(1.);
    let angle = cell_angle(style.text_rotation);
    let measure = |engine: &mut TextEngine, style: &Style, layout_width: f32| {
        let repeat_readings = align == "fill" && style.text_rotation == 0 && !style.wrap;
        if style.text_rotation != 255
            && cell.show_phonetic
            && let Some((_, height, measured_width)) = if angle != 0. {
                if matches!(align, "justify" | "distributed") {
                    let natural = Style {
                        horizontal: "left".into(),
                        ..style.clone()
                    };
                    shape_rotated_phonetic(
                        engine,
                        cell,
                        &natural,
                        layout_width,
                        Some(cosmic_text::Align::Left),
                    )
                } else {
                    shape_rotated_phonetic(engine, cell, style, layout_width, text_alignment(align))
                }
            } else {
                let ruby_width = if style.wrap {
                    available
                } else {
                    let base_width = phonetic_base_width(engine, cell, style, layout_width);
                    if repeat_readings {
                        phonetic_layout_width(cell, engine, style, base_width, available)
                    } else {
                        available.max(base_width)
                    }
                };
                engine.shape_cell_phonetic(cell, style, ruby_width, text_alignment(align), None)
            }
        {
            return (measured_width, height);
        }
        if (!style.wrap || style.text_rotation == 255)
            && supported_accounting_rotation(style.text_rotation)
            && let Some(line) = AccountingLine::shape(cell, engine, style, system)
        {
            return (line.width, line.height);
        }
        if !rich_runs.is_empty() {
            let natural = Style {
                horizontal: "left".into(),
                ..style.clone()
            };
            let (_, height, width) = engine.shape_rich_cell_lines(
                &text,
                &natural,
                &rich_runs,
                style.size / cell.style.size,
                [layout_width, 0.],
                None,
            );
            return (width, height);
        }
        let (_, h, w) = metrics(engine, &text, style, layout_width, None);
        (w, h)
    };
    let (s, c) = crate::layout::rotation_trig(angle);
    let layout_width = if style.wrap { available } else { 1_000_000. };
    let (mut w, mut h) = measure(engine, &style, layout_width);
    if style.shrink_to_fit && !style.wrap {
        let available = (width - 4. - indent).max(0.);
        let projected = |width: f32, height: f32| width * c.abs() + height * s.abs();
        ((), h, w) = fit_cell_font(
            &mut style,
            1.,
            available / projected(w, h).max(0.01),
            ((), h, w),
            |style| {
                let (w, h) = measure(engine, style, layout_width);
                ((), h, w)
            },
            |width, height| projected(width, height) <= available + 0.01,
        );
    }
    let projected_height = |width: f32, height: f32| height * c.abs() + width * s.abs();
    let mut height = projected_height(w, h);
    if angle != 0. && style.wrap {
        // Wrapping on screen and in print uses the cell's height as well as its
        // width. Recheck using the proposed row height before returning it.
        for _ in 0..8 {
            let wrap = rotated_wrap_width(available, height, s, c).max(1.);
            let (width, needed) = measure(engine, &style, wrap);
            let needed = projected_height(width, needed);
            if needed <= height + 0.01 {
                break;
            }
            height = needed;
        }
    }
    height + 2.
}
pub(crate) fn data_bar_paints(bar: &ConditionalBar, w: f32, h: f32, scale: f32) -> bool {
    w > 4. * scale
        && h > 4. * scale
        && (bar.length > 0.
            || bar
                .layout
                .as_ref()
                .is_some_and(|layout| layout.axis.is_some()))
}

fn data_bar_draws(
    bar: &ConditionalBar,
    [x, y, w, h]: [f32; 4],
    scale: f32,
    sheet_rtl: bool,
) -> Vec<Draw> {
    if !data_bar_paints(bar, w, h, scale) {
        return vec![];
    }
    if let Some(layout) = &bar.layout {
        let left = x + 2. * scale;
        let y = y + 2. * scale;
        let inner_width = w - 4. * scale;
        let h = h - 4. * scale;
        let x = left + layout.start * inner_width;
        let w = bar.length * inner_width;
        let mut draws = Vec::new();
        if w > 0. {
            if layout.gradient {
                let (start, end) = if layout.toward_left {
                    ([255; 3], bar.color)
                } else {
                    (bar.color, [255; 3])
                };
                draws.push(Draw::GradientRect {
                    x,
                    y,
                    w,
                    h,
                    start,
                    end,
                });
            } else {
                draws.push(Draw::Rect {
                    x,
                    y,
                    w,
                    h,
                    color: bar.color,
                });
            }
            if let Some(color) = layout.border {
                let points = [[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]];
                for pair in points.windows(2) {
                    draws.push(Draw::Line {
                        x: pair[0][0],
                        y: pair[0][1],
                        x2: pair[1][0],
                        y2: pair[1][1],
                        width: 0.55 * scale,
                        color,
                    });
                }
            }
        }
        if let Some((at, color)) = layout.axis {
            let x = left + at * inner_width;
            draws.push(Draw::Line {
                x,
                y,
                x2: x,
                y2: y + h,
                width: 0.55 * scale,
                color,
            });
        }
        return draws;
    }
    let width = ((w - 4. * scale) * bar.length.clamp(0., 1.)).max(scale.min(w - 4. * scale));
    let (x, start, end) = if sheet_rtl {
        (x + w - 2. * scale - width, [255; 3], bar.color)
    } else {
        (x + 2. * scale, bar.color, [255; 3])
    };
    vec![Draw::GradientRect {
        x,
        y: y + 2. * scale,
        w: width,
        h: h - 4. * scale,
        start,
        end,
    }]
}

pub(crate) const DOUBLE_BORDER_OFFSET: f32 = 0.75;
pub(crate) const DOUBLE_BORDER_STROKE_WIDTH: f32 = 0.5;

pub(crate) fn border_width(style: &str) -> f32 {
    match style {
        "hair" => 0.25,
        "medium" | "mediumDashed" | "mediumDashDot" | "mediumDashDotDot" | "slantDashDot" => 1.5,
        "thick" => 2.25,
        "double" => 2.5,
        _ => 0.5,
    }
}

#[test]
fn merged_gradient_reaches_the_end_of_a_distant_last_row() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 19.1;
    sheet.merges.push("A1:A1000000".into());
    let row = 1_000_000;
    let height = sheet.row_height(row);
    let width = sheet.column_width(1);
    let mut engine = TextEngine::default();
    for path in [None, Some([0.25, 0.25, 0.75, 0.75])] {
        sheet.ensure_cell(1, 1).style.gradient_fill = Some(CellGradient {
            angle: 90.,
            path,
            stops: vec![(0, [32, 56, 88]), (100_000, [60, 115, 152])],
        });
        let draws = sheet_draws(
            &sheet,
            &[(row, 0., height)],
            &[(1, 0., width)],
            &mut engine,
            1.,
            false,
        );
        assert!(draws.iter().any(|draw| {
            matches!(
                draw,
                Draw::GradientFill {
                    geometry: crate::layout::GradientGeometry::Linear([_, [_, end]]),
                    ..
                } if (*end - height).abs() < 0.000_01
            )
        }));
        if path.is_some() {
            let page = crate::layout::Page {
                width,
                height,
                draws,
                label: String::new(),
            };
            let (w, _, pixels) = engine.raster(&page, 2.);
            let pixel = (37 * w as usize + (w / 2) as usize) * 4;
            assert_ne!(pixels[pixel..pixel + 3], [255; 3]);
        }
    }
}

#[test]
fn merged_pattern_keeps_its_fractional_phase_on_a_distant_page() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 19.3;
    sheet.merges.push("A1:A1000000".into());
    let foreground = [24, 50, 75];
    let background = [215, 206, 197];
    let row = 1_000_000;
    let offset = f64::from(sheet.default_row_height) * f64::from(row - 1);
    let width = sheet.column_width(1);
    let height = sheet.row_height(row);
    let mut engine = TextEngine::default();
    sheet.ensure_cell(1, 1).style.stripe_fill = StripeFill::from_code(5, foreground, background);
    let draws = sheet_draws(
        &sheet,
        &[(row, 0., height)],
        &[(1, 0., width)],
        &mut engine,
        1.,
        false,
    );
    let first_stripe = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Rect { y, color, .. } if *color == foreground => Some(*y),
            _ => None,
        })
        .unwrap();
    let expected = 4. - offset.rem_euclid(4.);
    assert!((f64::from(first_stripe) - expected).abs() < 0.000_01);

    let pattern = StripeFill::from_code(9, foreground, background).unwrap();
    sheet.ensure_cell(1, 1).style.stripe_fill = Some(pattern);
    let draws = sheet_draws(
        &sheet,
        &[(row, 0., height)],
        &[(1, 0., width)],
        &mut engine,
        1.,
        false,
    );
    let tile = pattern.tile().unwrap();
    let unit = 1.25f32.max(width.max(height) / 48.);
    let phase = offset.rem_euclid(tile.len() as f64 * f64::from(unit)) as f32;
    let Draw::Path { commands, .. } =
        tiled_pattern([0., 0., width, height], [0., phase], unit, tile, foreground)
    else {
        unreachable!();
    };
    assert!(draws.iter().any(|draw| {
        matches!(draw, Draw::Path { commands: actual, .. } if *actual == commands)
    }));
}

#[test]
fn hidden_dimensions_do_not_change_merged_background_patterns() {
    let mut sheet = Sheet::new("印刷");
    sheet.merges.push("A1:D4".into());
    sheet.hidden_columns.insert(2);
    sheet.hidden_rows.insert(2);
    let width = sheet.column_width(4);
    let height = sheet.row_height(4);
    let mut engine = TextEngine::default();
    let render_tile = |sheet: &Sheet, engine: &mut TextEngine| {
        let draws = sheet_draws(
            sheet,
            &[(4, 0., height)],
            &[(4, 0., width)],
            engine,
            1.,
            false,
        );
        let page = crate::layout::Page {
            width,
            height,
            draws,
            label: String::new(),
        };
        engine.raster(&page, 2.).2
    };
    for code in [6, 9] {
        sheet.ensure_cell(1, 1).style.stripe_fill =
            StripeFill::from_code(code, [15, 60, 120], [240, 245, 250]);
        let before = render_tile(&sheet, &mut engine);
        let mut enlarged = sheet.clone();
        enlarged.widths.insert(2, 1300.);
        enlarged.heights.insert(2, 400.);
        assert!(
            before.chunks_exact(4).any(|pixel| pixel[..3] == [15, 60, 120]),
            "pattern {code} must produce foreground pixels"
        );
        assert!(
            before == render_tile(&enlarged, &mut engine),
            "pattern {code} changed when hidden dimensions grew"
        );
    }
}

#[test]
fn diagonal_background_continues_across_right_to_left_print_tiles() {
    let mut sheet = Sheet::new("印刷");
    sheet.right_to_left = true;
    sheet.merges.push("A1:C3".into());
    sheet.hidden_columns.insert(2);
    sheet.hidden_rows.insert(2);
    sheet.default_column_width = 19.;
    sheet.default_row_height = 13.;
    let mut engine = TextEngine::default();
    let step = 4. * std::f32::consts::SQRT_2;
    for (code, slope) in [(7, 1.), (8, -1.)] {
        sheet.ensure_cell(1, 1).style.stripe_fill =
            StripeFill::from_code(code, [15, 60, 120], [240, 245, 250]);
        for (col, x) in [(3, 0.), (1, 19.)] {
            for (row, y) in [(1, 0.), (3, 13.)] {
                let draws = sheet_draws(
                    &sheet,
                    &[(row, 0., 13.)],
                    &[(col, 0., 19.)],
                    &mut engine,
                    1.,
                    false,
                );
                let start = draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Path {
                            commands,
                            fill: Some([15, 60, 120, 255]),
                            ..
                        } => match commands.first() {
                            Some(PathCommand::Move([x, _])) => Some(*x),
                            _ => None,
                        },
                        _ => None,
                    })
                    .unwrap();
                let intercept = x + start - slope * y;
                assert!((intercept / step - (intercept / step).round()).abs() < 0.000_01);
            }
        }
    }
}

#[test]
fn diagonal_merge_border_clips_to_the_last_row_with_its_dash_phase() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 19.1;
    sheet.merges.push("A1:A1000000".into());
    let borders = &mut sheet.ensure_cell(1, 1).style.borders;
    borders.diagonal = Some(CellBorder {
        style: "dashed".into(),
        color: [24, 50, 75],
    });
    borders.diagonal_down = true;
    let row = 1_000_000;
    let h = sheet.row_height(row);
    let w = sheet.column_width(1);
    let draws = sheet_draws(
        &sheet,
        &[(row, 0., h)],
        &[(1, 0., w)],
        &mut TextEngine::default(),
        1.,
        false,
    );
    let (commands, stroke) = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Path {
                commands,
                stroke: Some(stroke),
                ..
            } => Some((commands, stroke)),
            _ => None,
        })
        .unwrap();
    let [
        PathCommand::Move([_, start_y]),
        PathCommand::Line([end_x, end_y]),
    ] = commands.as_slice()
    else {
        panic!("expected one clipped diagonal segment");
    };
    assert!((*start_y + 1.).abs() < 0.000_01);
    assert!((*end_y - h).abs() < 0.000_01);
    assert_eq!(*end_x, w);
    let origin_offset = f64::from(h) * f64::from(row - 1);
    let full_height = f64::from(h) * f64::from(row);
    let length = f64::from(w).hypot(full_height);
    let phase = ((origin_offset - 1.) / full_height * length).rem_euclid(3.5);
    assert!((f64::from(stroke.style.dash_offset.unwrap()) - phase).abs() < 0.000_01);
}

#[test]
fn dashed_merge_edge_preserves_its_fractional_phase_on_a_distant_page() {
    let mut sheet = Sheet::new("印刷");
    sheet.default_row_height = 19.3;
    sheet.merges.push("A1:A1000000".into());
    sheet.ensure_cell(1, 1).style.borders.left = Some(CellBorder {
        style: "dashed".into(),
        color: [24, 50, 75],
    });
    for row in [999_999, 1_000_000] {
        let draws = sheet_draws(
            &sheet,
            &[(row, 0., sheet.row_height(row))],
            &[(1, 0., sheet.column_width(1))],
            &mut TextEngine::default(),
            1.,
            false,
        );
        let stroke = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    stroke: Some(stroke),
                    ..
                } if stroke.color == [24, 50, 75, 255] => Some(stroke),
                _ => None,
            })
            .unwrap();
        let expected = (f64::from(sheet.default_row_height) * f64::from(row - 1)).rem_euclid(3.5);
        assert!((f64::from(stroke.style.dash_offset.unwrap()) - expected).abs() < 0.000_01);
    }
}

#[test]
fn merged_print_borders_skip_hidden_dimensions_at_page_edges() {
    let color = [24, 50, 75];
    let mut engine = TextEngine::default();
    for rtl in [false, true] {
        let mut sheet = Sheet::new("印刷");
        sheet.right_to_left = rtl;
        sheet.merges.push("A1:D4".into());
        sheet.hidden_rows.extend([1, 3]);
        sheet.hidden_columns.extend([1, 3]);
        sheet.heights.insert(2, 19.3);
        sheet.widths.insert(2, 41.6);
        sheet.widths.insert(4, 46.7);
        let border = CellBorder {
            style: "dashed".into(),
            color,
        };
        let borders = &mut sheet.ensure_cell(1, 1).style.borders;
        borders.left = Some(border.clone());
        borders.right = Some(border.clone());
        borders.top = Some(border.clone());
        borders.bottom = Some(border);

        // Only the final visible column is on this horizontal page tile.
        let width = sheet.column_width(4);
        let height = sheet.row_height(2);
        let draws = sheet_draws(
            &sheet,
            &[(2, 0., height), (4, height, sheet.row_height(4))],
            &[(4, 0., width)],
            &mut engine,
            1.,
            false,
        );
        let phase = |a, b| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        stroke: Some(stroke),
                        ..
                    } if commands == &[PathCommand::Move(a), PathCommand::Line(b)]
                        && stroke.color == [24, 50, 75, 255] =>
                    {
                        stroke.style.dash_offset
                    }
                    _ => None,
                })
                .unwrap()
        };
        let horizontal_offset = if rtl { 0. } else { sheet.column_width(2) };
        let perimeter = if rtl { 0. } else { width };
        let top = phase([0., 0.], [width, 0.]);
        let side = phase([perimeter, height], [perimeter, height + sheet.row_height(4)]);
        assert!((top - horizontal_offset.rem_euclid(3.5)).abs() < 0.001);
        assert!((side - height.rem_euclid(3.5)).abs() < 0.001);
    }
}

pub(crate) fn border_draws(
    line: &CellBorder,
    [x, y]: [f32; 2],
    [x2, y2]: [f32; 2],
    scale: f32,
    phase: Option<f64>,
) -> Vec<Draw> {
    let color = [line.color[0], line.color[1], line.color[2], 255];
    let width = border_width(&line.style) * scale;
    let path = |a, b, c, d, width, dash: Vec<f32>| Draw::Path {
        commands: vec![PathCommand::Move([a, b]), PathCommand::Line([c, d])],
        fill: None,
        stroke: Some(ShapeStroke {
            color,
            width,
            style: StrokeStyle {
                dash_offset: phase.and_then(|phase| {
                    let period: f64 = dash.iter().copied().map(f64::from).sum();
                    (period > 0. && phase.is_finite()).then(|| phase.rem_euclid(period) as f32)
                }),
                ..Default::default()
            },
            dash,
        }),
    };
    if line.style == "double" {
        let dx = x2 - x;
        let dy = y2 - y;
        let len = dx.hypot(dy);
        if len == 0. {
            return Vec::new();
        }
        let offset = DOUBLE_BORDER_OFFSET * scale;
        let (ox, oy) = (-dy / len * offset, dx / len * offset);
        let width = DOUBLE_BORDER_STROKE_WIDTH * scale;
        return vec![
            path(x + ox, y + oy, x2 + ox, y2 + oy, width, vec![]),
            path(x - ox, y - oy, x2 - ox, y2 - oy, width, vec![]),
        ];
    }
    vec![path(x, y, x2, y2, width, border_dash(&line.style, width))]
}

pub(crate) fn border_dash(style: &str, width: f32) -> Vec<f32> {
    match style {
        "dotted" => vec![width, width * 2.],
        "dashed" | "mediumDashed" => vec![width * 4., width * 3.],
        "dashDot" | "mediumDashDot" | "slantDashDot" => {
            vec![width * 4., width * 2., width, width * 2.]
        }
        "dashDotDot" | "mediumDashDotDot" => {
            vec![width * 4., width * 2., width, width * 2., width, width * 2.]
        }
        _ => vec![],
    }
}

fn diagonal_border_draws(
    line: &CellBorder,
    segment: [[f64; 2]; 2],
    [x, y, w, h]: [f32; 4],
    scale: f32,
) -> Vec<Draw> {
    // Leave room for the stroke outside the clip, including the second line of a double border.
    let pad = f64::from(scale * (border_width(&line.style) / 2.).max(1.));
    let swap = |[x, y]: [f64; 2]| [y, x];
    let Some(clipped) = crate::chart_scale::clip_horizontal_segment(
        segment,
        [f64::from(x) - pad, f64::from(x) + f64::from(w) + pad],
    )
    .and_then(|segment| {
        crate::chart_scale::clip_horizontal_segment(
            segment.map(swap),
            [f64::from(y) - pad, f64::from(y) + f64::from(h) + pad],
        )
    })
    .map(|segment| segment.map(swap)) else {
        return Vec::new();
    };
    let [start, end] = clipped;
    let phase = (start[0] - segment[0][0]).hypot(start[1] - segment[0][1]);
    border_draws(
        line,
        start.map(|v| v as f32),
        end.map(|v| v as f32),
        scale,
        (phase > 0.).then_some(phase),
    )
}

pub(crate) type EdgeKey = (i64, i64, i64, i64);

pub(crate) fn inset_print_edge(
    mut start: [f32; 2],
    mut end: [f32; 2],
    bounds: [f32; 4],
    half_width: f32,
) -> ([f32; 2], [f32; 2]) {
    for axis in 0..2 {
        let position = start[axis];
        if position != end[axis] {
            continue;
        }
        let lower = bounds[axis];
        let upper = bounds[axis + 2];
        let inset = half_width.min((upper - lower) / 2.);
        if (position - lower).abs() <= 0.001 {
            start[axis] = lower + inset;
        } else if (position - upper).abs() <= 0.001 {
            start[axis] = upper - inset;
        }
        end[axis] = start[axis];
    }
    (start, end)
}

struct BorderEdge {
    start: [f32; 2],
    end: [f32; 2],
    line: Option<CellBorder>,
    style_priority: Option<u32>,
    color: Option<(u32, [u8; 3])>,
    phase: Option<f64>,
}
fn conditional_edge(
    sheet: &Sheet,
    row: u32,
    column: u32,
    owner: (u32, u32),
    side: usize,
) -> DifferentialBorder {
    if sheet.conditional_borders.is_empty() {
        return DifferentialBorder::default();
    }
    if (row, column) == owner {
        return sheet
            .conditional_borders
            .get(&address(row, column))
            .map(|b| b.sides()[side].clone())
            .unwrap_or_default();
    }
    let mut result = DifferentialBorder::default();
    // Pivot and table formatting can contribute unranked border patches.
    // A matched conditional formatting rule takes precedence over them.
    let precedes = |candidate: Option<u32>, current: Option<u32>| {
        candidate.is_some_and(|priority| current.is_none_or(|current| priority < current))
    };
    for addr in [address(row, column), address(owner.0, owner.1)] {
        if let Some(borders) = sheet.conditional_borders.get(&addr) {
            let side = borders.sides()[side];
            if side.style.is_some()
                && (result.style.is_none() || precedes(side.style_priority, result.style_priority))
            {
                result.style = side.style.clone();
                result.style_priority = side.style_priority;
            }
            if side.color.is_some()
                && (result.color.is_none() || precedes(side.color_priority, result.color_priority))
            {
                result.color = side.color;
                result.color_priority = side.color_priority;
            }
        }
    }
    result
}

pub(crate) fn resolved_cell_edge(
    sheet: &Sheet,
    (row, col): (u32, u32),
    owner: (u32, u32),
    side: usize,
    edge_cell: Option<&Cell>,
    fallback: Option<&CellBorders>,
) -> (Option<CellBorder>, DifferentialBorder) {
    let side_border = |borders: &CellBorders| match side {
        0 => borders.left.clone(),
        1 => borders.right.clone(),
        2 => borders.top.clone(),
        _ => borders.bottom.clone(),
    };
    let ordinary = edge_cell
        .and_then(|cell| side_border(&cell.style.borders))
        .or_else(|| fallback.and_then(side_border))
        .filter(|border| border.style != "none");
    let change = conditional_edge(sheet, row, col, owner, side);
    let line = match change.style.as_deref() {
        Some("none") => None,
        Some(style) => Some(CellBorder {
            style: style.into(),
            color: change
                .color
                .or_else(|| ordinary.as_ref().map(|b| b.color))
                .unwrap_or([0; 3]),
        }),
        None => ordinary,
    };
    (line, change)
}
pub(crate) fn edge_key(a: [f32; 2], b: [f32; 2]) -> EdgeKey {
    let key = |p: [f32; 2]| ((p[0] * 1024.).round() as i64, (p[1] * 1024.).round() as i64);
    let (a, b) = (key(a), key(b));
    if a <= b {
        (a.0, a.1, b.0, b.1)
    } else {
        (b.0, b.1, a.0, a.1)
    }
}

fn blank(cell: &Cell) -> bool {
    cell.input.is_empty()
        && cell.value.is_empty()
        && cell.display.is_empty()
        && cell.value_type == 0
}

fn connected_columns(sheet: &Sheet, left: (u32, f32, f32), right: (u32, f32, f32)) -> bool {
    let (a, x, w) = left;
    let (b, next_x, next_w) = right;
    let gap = if sheet.right_to_left {
        x - next_x - next_w
    } else {
        x + w - next_x
    };
    a < b && gap.abs() < 0.1 && (a + 1 == b || sheet.column_span_width(a + 1, b).abs() < 0.1)
}

fn column_span_offset(sheet: &Sheet, current: u32, first: u32, last: u32) -> f32 {
    column_span_offset_precise(sheet, current, first, last) as f32
}

fn largest_visible_dimension(
    sizes: &BTreeMap<u32, f32>,
    hidden: &BTreeSet<u32>,
    (first, last): (u32, u32),
    default: f32,
) -> f32 {
    let mut covered = hidden.range(first..=last).count();
    let mut largest: f32 = 0.;
    for (index, &size) in sizes.range(first..=last) {
        if !hidden.contains(index) {
            covered += 1;
            largest = largest.max(size);
        }
    }
    if covered < (last - first + 1) as usize {
        largest = largest.max(default);
    }
    largest
}

fn column_span_offset_precise(sheet: &Sheet, current: u32, first: u32, last: u32) -> f64 {
    if sheet.right_to_left {
        sheet.column_span_width_precise(current + 1, last + 1)
    } else {
        sheet.column_span_width_precise(first, current)
    }
}

fn aligned_span<'a>(
    sheet: &'a Sheet,
    row: u32,
    column: u32,
    merges: &[PrintArea],
    alignment: &str,
) -> Option<(u32, u32, Option<&'a Cell>)> {
    let member = |c| {
        if merges
            .iter()
            .any(|&(a, b, z, d)| a <= row && row <= z && b <= c && c <= d)
        {
            return None;
        }
        sheet
            .display_cell(row, c)
            .filter(|cell| cell.style.horizontal == alignment)
    };
    let mut first = column;
    let mut owner = Some(member(first)?);
    while owner.is_some_and(blank) {
        first -= 1;
        owner = (first > 0).then(|| member(first)).flatten();
    }
    let mut last = column;
    while last < 16_384 && member(last + 1).is_some_and(blank) {
        last += 1;
    }
    Some((first, last, owner))
}

/// A cropped viewport can still draw or size a span using offscreen cells.
pub(crate) fn viewport_alignment_span(
    sheet: &Sheet,
    row: u32,
    column: u32,
    merges: &[PrintArea],
) -> Option<(u32, u32)> {
    let alignment = sheet.display_cell(row, column)?.style.horizontal.as_str();
    if !matches!(alignment, "centerContinuous" | "fill") {
        return None;
    }
    let (first, last, owner) = aligned_span(sheet, row, column, merges, alignment)?;
    owner.map(|_| (first, last))
}

#[test]
fn cropped_alignment_depends_on_both_offscreen_edges() {
    for alignment in ["centerContinuous", "fill"] {
        let mut sheet = Sheet::new("Sheet");
        for column in 1..=5 {
            sheet.ensure_cell(1, column).style.horizontal = alignment.into();
        }
        sheet.ensure_cell(1, 1).input = "元の文字".into();
        assert_eq!(viewport_alignment_span(&sheet, 1, 3, &[]), Some((1, 5)));

        sheet.ensure_cell(1, 5).style.horizontal.clear();
        assert_eq!(viewport_alignment_span(&sheet, 1, 3, &[]), Some((1, 4)));

        sheet.ensure_cell(1, 2).input = "新しい文字".into();
        assert_eq!(viewport_alignment_span(&sheet, 1, 3, &[]), Some((2, 4)));

        sheet.ensure_cell(1, 2).input.clear();
        sheet.ensure_cell(1, 1).input.clear();
        assert_eq!(viewport_alignment_span(&sheet, 1, 3, &[]), None);
    }
}

/// Rows/columns contain cell index, mapped page position, and mapped size.
/// Non-contiguous lists represent repeated print titles or a filtered editing view.
#[allow(clippy::too_many_arguments)]
struct OverflowText<'a> {
    align: &'a str,
    width: f32,
    indent: f32,
    inset: f32,
}

impl OverflowText<'_> {
    fn bounds(&self, x: f32, width: f32) -> (f32, f32) {
        let left = match self.align {
            "right" => x + width - self.inset - self.indent - self.width,
            "center" => x + (width - self.width) / 2.,
            _ => x + self.inset + self.indent,
        };
        (left, left + self.width)
    }
}

fn measure_overflow_text<'a>(
    sheet: &Sheet,
    cell: &'a Cell,
    engine: &mut TextEngine,
    (scale, normal_spaces): (f32, Option<f32>),
) -> Option<OverflowText<'a>> {
    let align = horizontal(cell);
    if cell.display.is_empty()
        || !matches!(cell.value_type, 0 | 2)
        || cell.number().is_some()
        || cell.style.wrap
        || cell.style.shrink_to_fit
        || cell.style.text_rotation == 255
        || !matches!(align, "left" | "right" | "center")
        || cell.style.horizontal == "centerContinuous"
        || crate::number_format::positioned(
            &cell.value,
            cell.value_type,
            &cell.style.number_format,
            sheet.date_system,
        )
        .is_some()
    {
        return None;
    }
    let mut style = cell.style.clone();
    style.size *= scale;
    if !style.size.is_finite() || style.size <= 0. {
        return None;
    }
    let angle = cell_angle(style.text_rotation);
    let (_, height, width) = if angle == 0.
        && cell.phonetic_alignment == Some(PhoneticAlignment::NoControl)
        && let Some((width, height)) = natural_horizontal_phonetic_size(cell, engine, &style)
    {
        (Vec::new(), height, width)
    } else if angle != 0.
        && cell.show_phonetic
        && let Some(layout) =
            shape_rotated_phonetic(engine, cell, &style, 1_000_000., text_alignment(align))
    {
        layout
    } else {
        let runs = cell_layout_runs(cell, &cell.display);
        if runs.is_empty() {
            metrics(engine, &cell.display, &style, 1_000_000., None)
        } else {
            let natural = Style {
                horizontal: "left".into(),
                ..style.clone()
            };
            engine.shape_rich_cell_lines(
                &cell.display,
                &natural,
                &runs,
                scale,
                [1_000_000., 0.],
                None,
            )
        }
    };
    let (sin, cos) = crate::layout::rotation_trig(angle);
    let width = width * cos.abs() + height * sin.abs();
    let indent = if align != "center" {
        indent_width(cell, &style, engine, normal_spaces)
    } else {
        0.
    };
    Some(OverflowText {
        align,
        width,
        indent,
        inset: 2. * scale,
    })
}

fn overflow_rects(
    sheet: &Sheet,
    cell: &Cell,
    row: u32,
    ci: usize,
    columns: &[(u32, f32, f32)],
    merges: &[(u32, u32, u32, u32)],
    engine: &mut TextEngine,
    rect: [f32; 4],
    scale_and_spaces: (f32, Option<f32>),
) -> ([f32; 4], [f32; 4], Option<(f32, f32)>) {
    let Some(text) = measure_overflow_text(sheet, cell, engine, scale_and_spaces) else {
        return (rect, rect, None);
    };
    overflow_rects_for_text(sheet, text, row, ci, columns, merges, rect)
}

fn overflow_rects_for_text(
    sheet: &Sheet,
    text: OverflowText<'_>,
    row: u32,
    ci: usize,
    columns: &[(u32, f32, f32)],
    merges: &[(u32, u32, u32, u32)],
    rect: [f32; 4],
) -> ([f32; 4], [f32; 4], Option<(f32, f32)>) {
    let align = text.align;
    let extra = (text.width + 2. * text.inset + text.indent - rect[2]).max(0.);
    if extra <= 0.1 {
        return (rect, rect, None);
    }
    let empty = |column| {
        sheet.column_width(column) <= 0.
            || (!merges
                .iter()
                .any(|&(a, b, z, d)| a <= row && row <= z && b <= column && column <= d)
                && sheet.display_cell(row, column).is_none_or(blank))
    };
    let connected =
        |left: usize, right: usize| connected_columns(sheet, columns[left], columns[right]);
    let need = if align == "center" { extra / 2. } else { extra };
    let (mut before, mut after) = (0., 0.);
    let before_allowed = if sheet.right_to_left {
        align != "right"
    } else {
        align != "left"
    };
    let after_allowed = if sheet.right_to_left {
        align != "left"
    } else {
        align != "right"
    };
    if before_allowed {
        let mut i = ci;
        while i > 0 && before < need {
            if !connected(i - 1, i) || !empty(columns[i - 1].0) {
                break;
            }
            i -= 1;
            before += columns[i].2;
        }
    }
    if after_allowed {
        let mut i = ci;
        while i + 1 < columns.len() && after < need {
            if !connected(i, i + 1) || !empty(columns[i + 1].0) {
                break;
            }
            i += 1;
            after += columns[i].2;
        }
    }
    let (left, right) = if sheet.right_to_left {
        (after, before)
    } else {
        (before, after)
    };
    let clip = [rect[0] - left, rect[1], rect[2] + left + right, rect[3]];
    // A symmetric layout rectangle keeps a centered string anchored to its own
    // cell even when only one side is free. The independent clip stops at data.
    let (layout_left, layout_right) = if align == "center" {
        let both = left.max(right);
        (both, both)
    } else {
        (left, right)
    };
    let (text_left, text_right) = text.bounds(rect[0], rect[2]);
    (
        [
            rect[0] - layout_left,
            rect[1],
            rect[2] + layout_left + layout_right,
            rect[3],
        ],
        clip,
        (left > 0. || right > 0.)
            .then_some((text_left.max(clip[0]), text_right.min(clip[0] + clip[2]))),
    )
}

/// Draws one mapped sheet region using the common screen/print renderer.
pub fn sheet_draws(
    sheet: &Sheet,
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    engine: &mut TextEngine,
    scale: f32,
    grid: bool,
) -> Vec<Draw> {
    sheet_draws_with_print_options(
        (sheet, &mut MergeRows::new(&sheet.merges)),
        rows,
        columns,
        engine,
        scale,
        grid,
        CellPrintOptions::editing(sheet),
    )
}

pub(crate) struct ViewportOverflowIndex(BTreeMap<u32, Vec<u32>>);

impl ViewportOverflowIndex {
    pub(crate) fn populated(&self, row: u32, column: u32) -> bool {
        self.0
            .get(&row)
            .is_some_and(|columns| columns.binary_search(&column).is_ok())
    }

    pub(crate) fn populated_axis(
        &self,
        fixed: u32,
        vertical: bool,
    ) -> impl Iterator<Item = u32> + '_ {
        let rows = self
            .0
            .iter()
            .take(if vertical { usize::MAX } else { 0 })
            .filter(move |(_, columns)| columns.binary_search(&fixed).is_ok())
            .map(|(&row, _)| row);
        let columns = self
            .0
            .get(&fixed)
            .filter(|_| !vertical)
            .into_iter()
            .flatten()
            .copied();
        rows.chain(columns)
    }

    pub(crate) fn new(sheet: &Sheet) -> Self {
        let mut rows = BTreeMap::<u32, Vec<u32>>::new();
        for (key, cell) in sheet
            .cells
            .iter()
            .chain(sheet.pivot_missing_cells.iter())
            .chain(sheet.conditional_cells.iter())
        {
            if !blank(cell)
                && let Some((row, column)) = parse_address(key)
            {
                rows.entry(row).or_default().push(column);
            }
        }
        for columns in rows.values_mut() {
            columns.sort_unstable();
            columns.dedup();
        }
        Self(rows)
    }

    pub(crate) fn sources(
        &self,
        sheet: &Sheet,
        rows: &[(u32, f32, f32)],
        columns: &[(u32, f32, f32)],
    ) -> BTreeMap<u32, [Option<u32>; 2]> {
        let (Some(&(first, _, _)), Some(&(last, _, _))) = (columns.first(), columns.last()) else {
            return BTreeMap::new();
        };
        rows.iter()
            .filter_map(|&(row, _, _)| {
                let occupied = self.0.get(&row)?;
                let before = occupied.partition_point(|&column| column < first);
                let after = occupied.partition_point(|&column| column <= last);
                let visible_value = |&column: &u32| {
                    sheet.column_width(column) > 0.
                        && sheet
                            .display_cell(row, column)
                            .is_some_and(|cell| !blank(cell))
                };
                let sources = [
                    occupied[..before].iter().rev().copied().find(visible_value),
                    occupied[after..].iter().copied().find(visible_value),
                ];
                sources
                    .iter()
                    .any(Option::is_some)
                    .then_some((row, sources))
            })
            .collect()
    }
}

#[test]
fn sideways_cell_overflow_reserves_room_for_phonetics() {
    let mut sheet = Sheet::new("Sheet");
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山".into();
    cell.display = "山".into();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 1,
        text: "やま".into(),
    }];
    cell.style.text_rotation = 90;
    cell.style.horizontal = "left".into();
    cell.style.size = 20.;
    let mut engine = TextEngine::default();
    let columns = [(1, 0., 30.), (2, 30., 30.)];
    let span = |sheet: &Sheet, engine: &mut TextEngine| {
        overflow_rects(
            sheet,
            sheet.cell(1, 1).unwrap(),
            1,
            0,
            &columns,
            &[],
            engine,
            [0., 0., 30., 44.],
            (1., None),
        )
        .2
    };
    assert!(span(&sheet, &mut engine).is_none());
    sheet.ensure_cell(1, 1).show_phonetic = true;
    assert!(span(&sheet, &mut engine).is_some());
    sheet.ensure_cell(1, 2).input = "隣接セル".into();
    assert!(span(&sheet, &mut engine).is_none());
}

#[test]
fn unaligned_horizontal_phonetic_can_extend_into_a_blank_neighbor() {
    let mut sheet = Sheet::new("Sheet");
    sheet.default_column_width = 32.;
    sheet.widths.insert(2, 140.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "東京".into();
    cell.display = cell.input.clone();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("とうきょうとちよだく".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょうとちよだく".into(),
    }];
    cell.show_phonetic = true;
    cell.phonetic_alignment = Some(PhoneticAlignment::NoControl);
    cell.phonetic_font = Some(Style {
        size: 10.,
        ..Style::default()
    });
    let mut engine = TextEngine::default();
    let columns = [(1, 0., 32.), (2, 32., 140.)];
    let rows = [(1, 0., 60.)];
    let clip = |sheet: &Sheet, engine: &mut TextEngine| {
        overflow_rects(
            sheet,
            sheet.cell(1, 1).unwrap(),
            1,
            0,
            &columns,
            &[],
            engine,
            [0., 0., 32., 60.],
            (1., None),
        )
        .1
    };
    assert_eq!(clip(&sheet, &mut engine), [0., 0., 172., 60.]);
    let draws = sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false);
    assert!(
        draws.iter().any(
            |draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "く" && glyph.x > 32.)
        )
    );
    let viewport = |sheet: &Sheet, columns: &[_], engine: &mut TextEngine| {
        let sources = ViewportOverflowIndex::new(sheet).sources(sheet, &rows, columns);
        viewport_sheet_draws(sheet, &rows, columns, engine, 1., &sources)
    };
    let visible =
        |draw: &Draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "く" && glyph.x > 0.);
    assert!(
        viewport(&sheet, &[(2, 0., 140.)], &mut engine)
            .iter()
            .any(visible)
    );
    assert!(
        !viewport(&sheet, &[(16_384, 0., 32.)], &mut engine)
            .iter()
            .any(visible)
    );
    sheet.ensure_cell(1, 2).input = "右隣".into();
    assert_eq!(clip(&sheet, &mut engine), [0., 0., 32., 60.]);
}

#[test]
fn rotated_cell_text_overflows_only_into_contiguous_empty_columns() {
    let mut sheet = Sheet::new("Sheet");
    sheet.default_column_width = 28.;
    let owner = sheet.ensure_cell(1, 1);
    owner.input = "Rotated heading".into();
    owner.display.clone_from(&owner.input);
    owner.style.wrap = false;
    owner.style.text_rotation = 15;
    owner.style.color = [255, 0, 0];

    let mut engine = TextEngine::default();
    let rows = [(1, 0., 44.)];
    let columns = [(1, 0., 28.), (2, 28., 28.), (3, 56., 56.)];
    let spills = |sheet: &Sheet, columns: &[(u32, f32, f32)], engine: &mut TextEngine| {
        let page = crate::layout::Page {
            width: 112.,
            height: 44.,
            draws: sheet_draws(sheet, &rows, columns, engine, 1., false),
            label: String::new(),
        };
        let (width, _, pixels) = engine.raster(&page, 1.);
        pixels.chunks_exact(4).enumerate().any(|(index, pixel)| {
            index % width as usize >= 28 && pixel[0] > 200 && pixel[1] < 128 && pixel[2] < 128
        })
    };
    assert!(spills(&sheet, &columns, &mut engine));
    assert!(!spills(&sheet, &columns[..1], &mut engine));
    sheet.ensure_cell(1, 2).input = "=IF(TRUE,\"\",1)".into();
    assert!(!spills(&sheet, &columns, &mut engine));
}

#[test]
fn rich_cell_text_overflow_uses_inline_font_size_on_screen_and_in_print() {
    let mut sheet = Sheet::new("Sheet");
    sheet.default_column_width = 30.;
    let owner = sheet.ensure_cell(1, 1);
    owner.input = "Abc".into();
    owner.display.clone_from(&owner.input);
    owner.original_input = Some(owner.input.clone());
    owner.style.size = 9.;
    owner.rich_text_runs.push(CellTextRun {
        range: 1..3,
        size: Some(30.),
        color: Some([220, 0, 0]),
        ..Default::default()
    });
    let rows = [(1, 0., 52.)];
    let cols = [(1, 0., 30.), (2, 30., 30.), (3, 60., 30.)];
    let mut engine = TextEngine::default();
    for blocked in [false, true] {
        if blocked {
            sheet.ensure_cell(1, 2).input = "隣接セル".into();
        }
        for draws in [
            sheet_draws(&sheet, &rows, &cols, &mut engine, 1., false),
            viewport_sheet_draws(&sheet, &rows, &cols, &mut engine, 1., &BTreeMap::new()),
        ] {
            let page = crate::layout::Page {
                width: 90.,
                height: 52.,
                draws,
                label: String::new(),
            };
            let (width, _, pixels) = engine.raster(&page, 1.);
            let spills = pixels.chunks_exact(4).enumerate().any(|(index, pixel)| {
                index % width as usize >= 30 && pixel[0] > 190 && pixel[1] < 128 && pixel[2] < 128
            });
            assert_eq!(spills, !blocked);
        }
    }
}

#[test]
fn cell_reading_keeps_its_cell_font_when_base_text_has_inline_formatting() {
    let mut sheet = Sheet::new("Sheet");
    let cell_color = [17, 64, 125];
    let base_color = [164, 20, 45];
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山".into();
    cell.original_input = Some(cell.input.clone());
    cell.display = cell.input.clone();
    cell.style.color = cell_color;
    cell.style.size = 16.;
    cell.rich_text_runs.push(crate::model::CellTextRun {
        range: 0.."山".len(),
        size: Some(24.),
        color: Some(base_color),
        ..Default::default()
    });
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs.push(PhoneticRun {
        start: 0,
        end: 1,
        text: "やま".into(),
    });
    cell.show_phonetic = true;
    let rows = [(1, 0., 75.)];
    let columns = [(1, 0., 100.)];
    let mut engine = TextEngine::default();
    for rotation in [0, 45, 255] {
        sheet.ensure_cell(1, 1).style.text_rotation = rotation;
        for (draws, size) in [
            (
                viewport_sheet_draws(&sheet, &rows, &columns, &mut engine, 1., &BTreeMap::new()),
                7.,
            ),
            (
                sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false),
                crate::model::default_ruby_size(24.),
            ),
        ] {
            let glyph = |text| {
                draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                        _ => None,
                    })
                    .unwrap()
            };
            assert_eq!(glyph("山").color, base_color);
            assert_eq!(glyph("や").color, cell_color);
            assert!((glyph("や").size - size).abs() < 0.001);
        }
    }
}

#[test]
fn implicit_cell_phonetics_render_like_explicit_whole_cell_phonetics() {
    let mut sheet = Sheet::new("Sheet");
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "🍵山".into();
    cell.original_input = Some(cell.input.clone());
    cell.display = cell.input.clone();
    cell.phonetic_text = Some("やま".into());
    cell.show_phonetic = true;
    let ink = [21, 84, 136];
    cell.phonetic_font = Some(Style {
        size: 6.5,
        color: ink,
        ..cell.default_phonetic_font()
    });
    let rows = [(1, 0., 80.)];
    let columns = [(1, 0., 120.)];
    let mut engine = TextEngine::default();
    let glyphs = |draws: Vec<Draw>| {
        draws
            .into_iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.color == ink => {
                    Some((glyph.unicode, glyph.size, glyph.x, glyph.y))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for rotation in [0, 45, 255] {
        let cell = sheet.cells.get_mut("A1").unwrap();
        cell.style.text_rotation = rotation;
        cell.phonetic_runs.clear();
        let mut explicit = sheet.clone();
        let cell = explicit.cells.get_mut("A1").unwrap();
        cell.phonetic_runs = cell.effective_phonetic_runs(&cell.display).into_owned();
        let mut hidden = sheet.clone();
        hidden.cells.get_mut("A1").unwrap().show_phonetic = false;
        for editing in [false, true] {
            let mut rendered = |sheet: &Sheet| {
                if editing {
                    glyphs(viewport_sheet_draws(
                        sheet, &rows, &columns, &mut engine, 1., &BTreeMap::new(),
                    ))
                } else {
                    glyphs(sheet_draws(sheet, &rows, &columns, &mut engine, 1., false))
                }
            };
            let implicit = rendered(&sheet);
            assert!(!implicit.is_empty(), "rotation {rotation}, editing {editing}");
            assert_eq!(implicit, rendered(&explicit));
            assert!(rendered(&hidden).is_empty());
        }
    }
}

#[test]
fn phonetic_size_accounts_for_script_on_parent_text_between_inline_runs() {
    let mut sheet = Sheet::new("Sheet");
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "😀山川".into();
    cell.original_input = Some(cell.input.clone());
    cell.style.size = 16.;
    cell.style.cell_script = CellTextScript::Superscript;
    cell.style.font = "Noto Sans CJK TC".into();
    cell.style.text_language = Some("zh-TW".into());
    cell.style.font_charset = Some(136);
    cell.rich_text_runs = vec![
        CellTextRun {
            range: 0.."😀".len(),
            size: Some(8.),
            font: Some("Unannotated font".into()),
            ..Default::default()
        },
        CellTextRun {
            range: "😀山".len().."😀山川".len(),
            script: Some(CellTextScript::Baseline),
            font: Some("Noto Sans CJK JP".into()),
            text_language: Some("ja-JP".into()),
            font_charset: Some(128),
            ..Default::default()
        },
    ];
    cell.phonetic_text = Some("かわ".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 3,
        end: 4,
        text: "かわ".into(),
    }];
    cell.show_phonetic = true;
    let compact = compact_phonetic_font(cell).unwrap();
    assert!((compact.size - 16. * 0.38).abs() < 0.001);
    assert_eq!(compact.font, "Noto Sans CJK JP");
    assert_eq!(compact.text_language.as_deref(), Some("ja-JP"));
    assert_eq!(compact.font_charset, Some(128));
    cell.phonetic_text = Some("やまかわ".into());
    cell.phonetic_runs[0].start = 2;
    cell.phonetic_runs[0].text = "やまかわ".into();
    assert!((compact_phonetic_font(cell).unwrap().size - 16. * 0.65 * 0.38).abs() < 0.001);
    let default_font = cell.default_phonetic_font();
    assert_eq!(default_font.size, 4.35);
    assert_eq!(default_font.font, "Noto Sans CJK TC");
    assert_eq!(default_font.text_language.as_deref(), Some("zh-TW"));
    assert_eq!(default_font.font_charset, Some(136));
}

#[test]
fn phonetic_size_uses_the_formatted_parent_even_when_the_cell_default_is_smaller() {
    let mut sheet = Sheet::new("Sheet");
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "🍵山".into();
    cell.original_input = Some(cell.input.clone());
    cell.display = cell.input.clone();
    cell.style.size = 8.;
    cell.rich_text_runs = vec![CellTextRun {
        range: "🍵".len()..cell.input.len(),
        size: Some(24.),
        ..Default::default()
    }];
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 2,
        end: 3,
        text: "やま".into(),
    }];
    cell.show_phonetic = true;
    let rows = [(1, 0., 60.)];
    let columns = [(1, 0., 100.)];
    let mut engine = TextEngine::default();
    let sizes = |draws: Vec<Draw>| {
        let size = |text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.size),
                    _ => None,
                })
                .unwrap()
        };
        (size("山"), size("や"))
    };
    assert_eq!(
        sizes(sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false)),
        (24., 7.5)
    );
    assert_eq!(
        sizes(viewport_sheet_draws(
            &sheet,
            &rows,
            &columns,
            &mut engine,
            1.,
            &BTreeMap::new(),
        )),
        (24., 7.)
    );
    let rows = [(1, 0., 120.)];
    let columns = [(1, 0., 200.)];
    assert_eq!(
        sizes(sheet_draws(&sheet, &rows, &columns, &mut engine, 2., false)),
        (48., 15.)
    );
    assert_eq!(
        sizes(viewport_sheet_draws(
            &sheet,
            &rows,
            &columns,
            &mut engine,
            2.,
            &BTreeMap::new(),
        )),
        (48., 14.)
    );
}

#[test]
fn small_phonetics_sit_above_the_tallest_ink_in_a_mixed_size_cell() {
    let mut sheet = Sheet::new("Sheet");
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "東京大阪".into();
    cell.original_input = Some(cell.input.clone());
    cell.display = cell.input.clone();
    cell.rich_text_runs = vec![
        CellTextRun {
            range: 0.."東京".len(),
            size: Some(30.),
            ..Default::default()
        },
        CellTextRun {
            range: "東京".len()..cell.input.len(),
            size: Some(6.),
            ..Default::default()
        },
    ];
    cell.phonetic_text = Some("とうきょうおおさか".into());
    cell.phonetic_runs = vec![
        PhoneticRun {
            start: 0,
            end: 2,
            text: "とうきょう".into(),
        },
        PhoneticRun {
            start: 2,
            end: 4,
            text: "おおさか".into(),
        },
    ];
    cell.phonetic_font = Some(Style {
        size: 2.5,
        ..Default::default()
    });
    cell.show_phonetic = true;
    let mut engine = TextEngine::default();
    let draws = sheet_draws(
        &sheet,
        &[(1, 0., 80.)],
        &[(1, 0., 130.)],
        &mut engine,
        1.,
        false,
    );
    let (mut parent_top, mut reading_bottom) = (f32::INFINITY, f32::NEG_INFINITY);
    for draw in &draws {
        let Draw::Glyph(glyph) = draw else { continue };
        let Some(corners) = engine.transformed_glyph_ink_corners(glyph, 8.) else {
            continue;
        };
        if glyph.size >= 6. {
            parent_top = parent_top.min(corners[0][1]);
        } else {
            reading_bottom = reading_bottom.max(corners[2][1]);
        }
    }
    let gap = parent_top - reading_bottom;
    assert!((0. ..=2.).contains(&gap), "ink gap is {gap} pt");
}

#[test]
fn viewport_limits_large_readings_without_changing_printed_size() {
    let mut sheet = Sheet::new("Sheet");
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山".into();
    cell.original_input = Some(cell.input.clone());
    cell.display = cell.input.clone();
    cell.style.size = 20.;
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 1,
        text: "やま".into(),
    }];
    cell.phonetic_font = Some(Style {
        size: 14.,
        ..cell.default_phonetic_font()
    });
    cell.show_phonetic = true;
    let rows = [(1, 0., 60.)];
    let columns = [(1, 0., 100.)];
    let mut engine = TextEngine::default();
    let reading_size = |draws: Vec<Draw>| {
        draws.into_iter().find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "や" => Some(glyph.size),
            _ => None,
        })
    };
    assert!(
        (reading_size(viewport_sheet_draws(
            &sheet,
            &rows,
            &columns,
            &mut engine,
            1.,
            &BTreeMap::new(),
        ))
        .unwrap()
            - 7.)
            .abs()
            < 0.001
    );
    assert_eq!(
        reading_size(sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false)),
        Some(14.)
    );
    assert_eq!(sheet.cells["A1"].phonetic_font.as_ref().unwrap().size, 14.);

    let cell = sheet.ensure_cell(1, 1);
    cell.phonetic_font = None;
    let default_size = cell.default_phonetic_font().size;
    let viewport_size = reading_size(viewport_sheet_draws(
        &sheet,
        &rows,
        &columns,
        &mut engine,
        1.,
        &BTreeMap::new(),
    ))
    .unwrap();
    assert!((viewport_size - 7.).abs() < 0.001);
    assert_eq!(
        reading_size(sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false)),
        Some(default_size)
    );

    let cell = sheet.ensure_cell(1, 1);
    cell.style.size = 32.;
    assert_eq!(compact_phonetic_font(cell).unwrap().size, 7.);

    for script in [CellTextScript::Superscript, CellTextScript::Subscript] {
        let cell = sheet.ensure_cell(1, 1);
        cell.style.size = 16.;
        cell.style.cell_script = script;
        let parent_size = 16. * 0.65;
        assert_eq!(cell.default_phonetic_font().size, 4.35);
        let printed = reading_size(sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false));
        assert_eq!(printed, Some(4.35));
        let shown = reading_size(viewport_sheet_draws(
            &sheet,
            &rows,
            &columns,
            &mut engine,
            1.,
            &BTreeMap::new(),
        ));
        assert!((shown.unwrap() - parent_size * 0.38).abs() < 0.001);
    }
}

#[test]
fn viewport_draws_rotated_phonetics_from_the_adjacent_offscreen_cell() {
    let mut sheet = Sheet::new("Sheet");
    sheet.default_column_width = 30.;
    let owner = sheet.ensure_cell(1, 1);
    owner.input = "山".into();
    owner.original_input = Some(owner.input.clone());
    owner.display = owner.input.clone();
    owner.phonetic_text = Some("やま".into());
    owner.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 1,
        text: "やま".into(),
    }];
    owner.show_phonetic = true;
    owner.style.text_rotation = 180;
    owner.style.horizontal = "left".into();
    owner.style.size = 20.;

    let rows = [(1, 0., 44.)];
    let columns = [(2, 0., 30.)];
    let mut engine = TextEngine::default();
    let viewport = |sheet: &Sheet, engine: &mut TextEngine| {
        let sources = ViewportOverflowIndex::new(sheet).sources(sheet, &rows, &columns);
        viewport_sheet_draws(sheet, &rows, &columns, engine, 1., &sources)
    };
    let reading = |draw: &Draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "や");
    assert!(viewport(&sheet, &mut engine).iter().any(reading));
    assert!(
        !sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false)
            .iter()
            .any(reading)
    );
    sheet.ensure_cell(1, 1).show_phonetic = false;
    assert!(
        !viewport(&sheet, &mut engine)
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(_)))
    );
}

#[test]
fn viewport_draws_overflow_from_either_edge_without_changing_print_clips() {
    let rows = [(1, 0., 20.)];
    let columns = [(3, 0., 30.), (4, 30., 30.)];
    for (rtl, source, alignment) in [
        (false, 1, "left"),
        (false, 6, "right"),
        (true, 1, "right"),
        (true, 6, "left"),
    ] {
        let mut sheet = Sheet::new("Sheet");
        sheet.default_column_width = 30.;
        sheet.right_to_left = rtl;
        let owner = sheet.ensure_cell(1, source);
        owner.input = "日本語 中文 한국어 Tiếng Việt 😀".into();
        owner.display.clone_from(&owner.input);
        owner.style.horizontal = alignment.into();
        let mut columns = columns;
        if rtl {
            columns[0].1 = 30.;
            columns[1].1 = 0.;
        }
        let mut engine = TextEngine::default();
        let glyph = |draw: &Draw| matches!(draw, Draw::Glyph(_));
        let draw = |sheet: &Sheet, engine: &mut TextEngine| {
            viewport_sheet_draws(
                sheet,
                &rows,
                &columns,
                engine,
                1.,
                &ViewportOverflowIndex::new(sheet).sources(sheet, &rows, &columns),
            )
        };
        assert!(draw(&sheet, &mut engine).iter().any(glyph));
        assert!(
            !sheet_draws(&sheet, &rows, &columns, &mut engine, 1., false)
                .iter()
                .any(glyph)
        );
        let blocker = sheet.ensure_cell(1, if source == 1 { 2 } else { 5 });
        blocker.input = "=IF(TRUE,\"\",1)".into();
        assert!(!draw(&sheet, &mut engine).iter().any(glyph));
    }
}

pub(crate) fn viewport_sheet_draws(
    sheet: &Sheet,
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    engine: &mut TextEngine,
    scale: f32,
    sources: &BTreeMap<u32, [Option<u32>; 2]>,
) -> Vec<Draw> {
    sheet_draws_with_options(
        (sheet, &mut MergeRows::new(&sheet.merges)),
        rows,
        columns,
        engine,
        scale,
        sheet.show_gridlines,
        CellPrintOptions {
            compact_phonetics: true,
            ..CellPrintOptions::editing(sheet)
        },
        Some(sources),
    )
}

fn compact_phonetic_font(cell: &Cell) -> Option<Style> {
    if !cell.shows_current_phonetic() {
        return None;
    }
    if let Some(font) = &cell.phonetic_font {
        compact_reading_size(cell.scaled_phonetic_size(cell.style.size), cell.phonetic_parent_size())
            .map(|size| Style {
                size,
                ..font.clone()
            })
    } else {
        let (mut font, parent_size) = cell.default_phonetic_font_with_parent_size();
        font.size = compact_reading_size(font.size, parent_size)?;
        Some(font)
    }
}

pub(crate) fn compact_phonetic_font_for_parent(cell: &Cell, parent_size: f32) -> Option<Style> {
    if !cell.shows_current_phonetic() {
        return None;
    }
    let size = compact_reading_size(cell.scaled_phonetic_size(cell.style.size), parent_size)?;
    Some(Style {
        size,
        ..cell
            .phonetic_font
            .clone()
            .unwrap_or_else(|| cell.default_phonetic_font())
    })
}

fn compact_reading_size(reading_size: f32, parent_size: f32) -> Option<f32> {
    let max_size = (parent_size * 0.38).min(7.);
    (max_size > 0. && reading_size > max_size).then_some(max_size)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CellPrintOptions<'a> {
    pub errors: PrintErrors,
    pub black_and_white: bool,
    pub suppress_fills: bool,
    pub hide_zeros: bool,
    pub show_formulas: bool,
    pub protected: bool,
    pub whole_repeats: bool,
    pub default_gridline_color: [u8; 3],
    pub gridline_extent: Option<(u32, u32)>,
    pub print_bounds: Option<[f32; 4]>,
    pub compact_phonetics: bool,
    pub repeated_pivot_labels: Option<&'a BTreeMap<u32, Vec<(u32, u32)>>>,
}
impl CellPrintOptions<'_> {
    fn editing(sheet: &Sheet) -> Self {
        Self {
            hide_zeros: !sheet.show_zeros,
            show_formulas: sheet.show_formulas,
            protected: sheet.cells_protected(),
            default_gridline_color: [210, 216, 224],
            ..Self::default()
        }
    }

    pub(crate) fn displays_formula(self, cell: &Cell) -> bool {
        self.show_formulas && !(self.protected && cell.style.formula_hidden) && cell.input.starts_with('=')
    }

    pub(crate) fn shows_value(self, cell: &Cell) -> bool {
        self.displays_formula(cell)
            || !(self.hide_zeros && cell.value_type == 1 && cell.number() == Some(0.))
    }

    pub(crate) fn error_replacement(self, cell: &Cell) -> Option<&'static str> {
        if cell.value_type == 16 && !self.displays_formula(cell) {
            self.errors.replacement()
        } else {
            None
        }
    }

    fn display_cell(self, cell: &Cell) -> std::borrow::Cow<'_, Cell> {
        let mut shown = std::borrow::Cow::Borrowed(cell);
        if self.displays_formula(cell) {
            let shown = shown.to_mut();
            shown.display = crate::sheet_rename::references::editor_formula(&cell.input)
                .unwrap_or_else(|| cell.input.clone());
            shown.value.clone_from(&shown.display);
            shown.value_type = 2;
            shown.display_color = None;
            shown.style.number_format = "General".into();
        } else if let Some(text) = self.error_replacement(cell) {
            shown.to_mut().display = text.into();
        }
        if self.compact_phonetics
            && let Some(font) = compact_phonetic_font(&shown)
        {
            shown.to_mut().phonetic_font = Some(font);
        }
        shown
    }

    pub(crate) fn repeated_label_draws(
        self,
        cell: &Cell,
        engine: &mut TextEngine,
        rect: [f32; 4],
        scale: f32,
        sheet: &Sheet,
    ) -> Vec<Draw> {
        if !self.shows_value(cell) {
            return Vec::new();
        }
        let cell = self.display_cell(cell);
        let normal_spaces = normal_indent_spaces(sheet, engine).map(|width| width * scale);
        let mut draws = text_draws_clipped(
            &cell,
            engine,
            rect,
            rect,
            (scale, sheet.date_system, normal_spaces),
            self.whole_repeats,
            sheet.right_to_left,
        );
        if self.black_and_white {
            draws
                .iter_mut()
                .for_each(crate::print_color::black_text_and_lines);
        }
        draws
    }
}
pub fn sheet_draws_with_print_errors(
    sheet: &Sheet,
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    engine: &mut TextEngine,
    scale: f32,
    grid: bool,
    errors: PrintErrors,
) -> Vec<Draw> {
    sheet_draws_with_print_options(
        (sheet, &mut MergeRows::new(&sheet.merges)),
        rows,
        columns,
        engine,
        scale,
        grid,
        CellPrintOptions {
            errors,
            show_formulas: sheet.show_formulas,
            protected: sheet.cells_protected(),
            ..Default::default()
        },
    )
}
pub(crate) fn tiled_pattern<const N: usize>(
    [x, y, w, h]: [f32; 4],
    [dx, dy]: [f32; 2],
    unit: f32,
    tile: [u8; N],
    [r, g, b]: [u8; 3],
) -> Draw {
    use crate::model::PathCommand::{Close, Line, Move};
    let axis = |offset: f32, length: f32| {
        let phase = offset.rem_euclid(N as f32 * unit) / unit;
        let index = phase.floor() as usize;
        let start = -(phase - index as f32) * unit;
        (index, start, ((length - start) / unit).ceil() as usize)
    };
    let (col, left, columns) = axis(dx, w);
    let (row, top, rows) = axis(dy, h);
    let mut commands = Vec::new();
    for iy in 0..rows {
        let y1 = top + iy as f32 * unit;
        for ix in 0..columns {
            if tile[(row + iy) % N] & (1 << ((col + ix) % N)) == 0 {
                continue;
            }
            let x1 = left + ix as f32 * unit;
            let [a, b, c, d] = [
                x + x1.max(0.),
                y + y1.max(0.),
                x + (x1 + unit).min(w),
                y + (y1 + unit).min(h),
            ];
            commands.extend([
                Move([a, b]),
                Line([c, b]),
                Line([c, d]),
                Line([a, d]),
                Close,
            ]);
        }
    }
    Draw::Path {
        commands,
        fill: Some([r, g, b, 255]),
        stroke: None,
    }
}

fn cell_gradient(
    bounds: [f32; 4],
    [origin_x, origin_y, width, height]: [f64; 4],
    gradient: &crate::model::CellGradient,
) -> Vec<Draw> {
    let (sin, cos) = crate::layout::rotation_trig(gradient.angle);
    let (sin, cos) = (f64::from(sin), f64::from(cos));
    let extent = (width * cos.abs() + height * sin.abs()) / 2.;
    let cx = origin_x + width / 2.;
    let cy = origin_y + height / 2.;
    let mut stops: Vec<_> = gradient
        .stops
        .iter()
        .map(|&(at, [r, g, b])| (at, [r, g, b, 255]))
        .collect();
    if stops[0].0 != 0 {
        stops.insert(0, (0, stops[0].1));
    }
    if let Some(&(at, color)) = stops.last()
        && at != 100_000
    {
        stops.push((100_000, color));
    }
    if let Some([l, t, r, b]) = gradient.path {
        use crate::model::PathCommand::{Close, Line, Move};
        let [x, y, w, h] = bounds;
        let right = origin_x + width;
        let bottom = origin_y + height;
        let (il, it) = (
            origin_x + width * f64::from(l),
            origin_y + height * f64::from(t),
        );
        let (ir, ib) = (
            origin_x + width * f64::from(r),
            origin_y + height * f64::from(b),
        );
        let outer = [
            [origin_x, origin_y],
            [right, origin_y],
            [right, bottom],
            [origin_x, bottom],
        ];
        let inner = [[il, it], [ir, it], [ir, ib], [il, ib]];
        let axes = [
            [[il, it], [il, origin_y]],
            [[ir, it], [right, it]],
            [[ir, ib], [ir, bottom]],
            [[il, ib], [origin_x, ib]],
        ];
        let mut draws = vec![Draw::Clip { x, y, w, h }];
        if ir > il && ib > it {
            draws.push(Draw::Rect {
                x: il as f32,
                y: it as f32,
                w: (ir - il) as f32,
                h: (ib - it) as f32,
                color: gradient.stops[0].1,
            });
        }
        for (side, axis) in axes.into_iter().enumerate() {
            if axis[0] == axis[1] {
                continue;
            }
            let next = (side + 1) % 4;
            draws.push(Draw::GradientFill {
                bounds,
                geometry: crate::layout::GradientGeometry::Linear(
                    axis.map(|point| point.map(|v| v as f32)),
                ),
                stops: stops.clone(),
                clip_path: Some(vec![
                    Move(outer[side].map(|v| v as f32)),
                    Line(outer[next].map(|v| v as f32)),
                    Line(inner[next].map(|v| v as f32)),
                    Line(inner[side].map(|v| v as f32)),
                    Close,
                ]),
            });
        }
        draws.push(Draw::EndClip);
        return draws;
    }
    vec![Draw::GradientFill {
        bounds,
        geometry: crate::layout::GradientGeometry::Linear([
            [(cx - cos * extent) as f32, (cy - sin * extent) as f32],
            [(cx + cos * extent) as f32, (cy + sin * extent) as f32],
        ]),
        stops,
        clip_path: None,
    }]
}

pub(crate) fn sheet_merge_cover(sheet: &Sheet) -> impl Fn(u32, u32) -> bool + use<> {
    merge_cover(sheet, (1, 1, u32::MAX, u32::MAX))
}

/// Index intersecting merges for sparse, unordered cell visits. Keep only
/// rectangles, even for selections spanning a whole column or sheet.
pub(crate) fn merge_cover(
    sheet: &Sheet,
    (top, left, bottom, right): PrintArea,
) -> impl Fn(u32, u32) -> bool + use<> {
    let mut spans: Vec<_> = sheet.merges.iter()
        .filter_map(|reference| range(reference))
        .filter(|&(a, b, z, d)| a <= bottom && b <= right && z >= top && d >= left)
        .map(|area| (area, 0))
        .collect();
    spans.sort_unstable_by_key(|(area, _)| area.0);
    let mut max_end = 0;
    for (area, through) in &mut spans {
        max_end = max_end.max(area.2);
        *through = max_end;
    }
    move |row, col| {
        let end = spans.partition_point(|(area, _)| area.0 <= row);
        spans[..end].iter().rev()
            .take_while(|(_, through)| *through >= row)
            .any(|&((a, b, z, d), _)| row <= z && (b..=d).contains(&col) && (row, col) != (a, b))
    }
}

/// Sweep only the merges intersecting each rendered row. Keep source order so
/// ambiguous, overlapping merges resolve as they did in the source list.
pub(crate) struct MergeRows {
    starts: Vec<(usize, PrintArea)>,
    next: usize,
    row: u32,
    ends: BTreeSet<(u32, usize)>,
    active: BTreeMap<usize, PrintArea>,
}

/// Covered cells display the anchor's style. Include each intersected merge
/// once, even when the anchor lies outside the selection.
pub(crate) fn format_rows(
    top: u32,
    bottom: u32,
    visible: Option<&BTreeSet<u32>>,
) -> Box<dyn Iterator<Item = u32> + '_> {
    match visible {
        Some(rows) => Box::new(rows.range(top..=bottom).copied()),
        None => Box::new(top..=bottom),
    }
}

pub(crate) fn merged_format_targets(
    sheet: &Sheet,
    (top, left, bottom, right): PrintArea,
    visible: Option<&BTreeSet<u32>>,
) -> Option<BTreeSet<(u32, u32)>> {
    if !sheet
        .merges
        .iter()
        .filter_map(|reference| range(reference))
        .any(|(r1, c1, r2, c2)| r1 <= bottom && r2 >= top && c1 <= right && c2 >= left)
    {
        return None;
    }
    let mut targets = BTreeSet::new();
    let mut merges = MergeRows::new(&sheet.merges);
    for row in format_rows(top, bottom, visible) {
        let mut active: Vec<_> = merges
            .at(row)
            .filter(|&(_, c1, _, c2)| c1 <= right && c2 >= left)
            .collect();
        active.sort_unstable_by_key(|&(_, c1, _, _)| c1);
        let mut column = left;
        for (r1, c1, _, c2) in active {
            targets.extend((column..c1).map(|col| (row, col)));
            if visible.is_none_or(|rows| rows.contains(&r1)) {
                targets.insert((r1, c1));
            }
            column = column.max(c2 + 1);
        }
        targets.extend((column..=right).map(|col| (row, col)));
    }
    Some(targets)
}

pub(crate) fn intersecting_merge_anchors(
    sheet: &Sheet,
    (top, left, bottom, right): PrintArea,
) -> BTreeSet<(u32, u32)> {
    sheet
        .merges
        .iter()
        .filter_map(|reference| range(reference))
        .filter(|&(r1, c1, r2, c2)| r1 <= bottom && r2 >= top && c1 <= right && c2 >= left)
        .map(|(r1, c1, _, _)| (r1, c1))
        .filter(|&(r, c)| !(top..=bottom).contains(&r) || !(left..=right).contains(&c))
        .collect()
}

impl MergeRows {
    pub(crate) fn new(merges: &[String]) -> Self {
        let mut starts: Vec<_> = merges
            .iter()
            .enumerate()
            .filter_map(|(index, reference)| range(reference).map(|area| (index, area)))
            .collect();
        starts.sort_unstable_by_key(|&(_, (top, _, _, _))| top);
        Self {
            starts,
            next: 0,
            row: 0,
            ends: BTreeSet::new(),
            active: BTreeMap::new(),
        }
    }

    pub(crate) fn at(&mut self, row: u32) -> impl Iterator<Item = PrintArea> + '_ {
        if row < self.row {
            self.next = 0;
            self.ends.clear();
            self.active.clear();
        }
        self.row = row;
        while let Some(&(bottom, index)) = self.ends.first() {
            if bottom >= row {
                break;
            }
            self.ends.pop_first();
            self.active.remove(&index);
        }
        while let Some(&(index, area @ (top, _, bottom, _))) = self.starts.get(self.next) {
            if top > row {
                break;
            }
            self.next += 1;
            if bottom >= row {
                self.ends.insert((bottom, index));
                self.active.insert(index, area);
            }
        }
        self.active.values().copied()
    }
}

#[test]
fn merge_row_sweep_preserves_source_order_across_skipped_and_repeated_rows() {
    let references = ["B9:C12", "A2:A3", "B1:B10", "D10:D20", "invalid"].map(String::from);
    let mut merges = MergeRows::new(&references);
    for row in [1, 3, 9, 10, 10, 13, 1, 20, 21] {
        let expected: Vec<_> = references
            .iter()
            .filter_map(|reference| range(reference))
            .filter(|&(top, _, bottom, _)| (top..=bottom).contains(&row))
            .collect();
        assert_eq!(merges.at(row).collect::<Vec<_>>(), expected);
    }
}

pub(crate) fn sheet_draws_with_print_options(
    (sheet, merges_by_row): (&Sheet, &mut MergeRows),
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    engine: &mut TextEngine,
    scale: f32,
    grid: bool,
    options: CellPrintOptions<'_>,
) -> Vec<Draw> {
    sheet_draws_with_options(
        (sheet, merges_by_row),
        rows,
        columns,
        engine,
        scale,
        grid,
        options,
        None,
    )
}

// Fractional edges antialiased separately let the page show through. Emit
// a single opaque rectangle for each contiguous, uniform background. Borders
// and grid lines are still calculated per cell and painted above this layer.
#[derive(Default)]
struct SolidBands {
    row: Vec<(usize, [f32; 4], [u8; 3])>,
    previous: Vec<Option<usize>>,
}

impl SolidBands {
    fn push(&mut self, column: usize, [x, y, w, h]: [f32; 4], color: [u8; 3]) {
        if let Some((_, [left, _, width, _], previous)) = self.row.last_mut()
            && *previous == color
        {
            let right = *left + *width;
            if (right - x).abs() < 0.0005 {
                *width = x + w - *left;
                return;
            }
            if (*left - (x + w)).abs() < 0.0005 {
                *left = x;
                *width = right - x;
                return;
            }
        }
        self.row.push((column, [x, y, w, h], color));
    }

    fn finish_row(&mut self, fills: &mut Vec<Draw>) {
        for (column, [x, y, w, h], color) in self.row.drain(..) {
            if column >= self.previous.len() {
                self.previous.resize(column + 1, None);
            }
            if let Some(index) = self.previous[column]
                && let Draw::Rect { x: left, y: top, w: width, h: height, color: above } = &mut fills[index]
                && *above == color && *left == x && *width == w
                && (*top + *height - y).abs() < 0.0005
            {
                *height = y + h - *top;
                continue;
            }
            self.previous[column] = Some(fills.len());
            fills.push(Draw::Rect { x, y, w, h, color });
        }
    }
}

#[test]
fn uniform_cell_fills_join_at_fractional_edges_in_both_directions() {
    let mut sheet = Sheet::new("印刷");
    let ink = [24, 54, 76];
    for row in 1..=2 {
        for col in [1, 2, 4] {
            sheet.ensure_cell(row, col).style.fill = Some(ink);
        }
    }
    sheet.ensure_cell(2, 4).style.fill = Some([48, 72, 90]);
    let mut engine = TextEngine::default();
    for rtl in [false, true] {
        sheet.right_to_left = rtl;
        let mut columns = [(1, 0.25, 20.5), (2, 20.75, 31.5), (3, 52.25, 10.), (4, 62.25, 5.)];
        if rtl {
            columns[0] = (1, 31.75, 20.5);
            columns[1] = (2, 0.25, 31.5);
        }
        let draws = sheet_draws(&sheet, &[(1, 1.5, 12.25), (2, 13.75, 16.5)], &columns, &mut engine, 1., false);
        let rects: Vec<_> = draws.iter().filter_map(|d| match d {
            Draw::Rect { x, y, w, h, color } if *color == ink => Some([*x, *y, *w, *h]),
            _ => None,
        }).collect();
        assert_eq!(rects, [[0.25, 1.5, 52., 28.75], [62.25, 1.5, 5., 12.25]]);
    }
}

#[allow(clippy::too_many_arguments)]
fn sheet_draws_with_options(
    (sheet, merges_by_row): (&Sheet, &mut MergeRows),
    rows: &[(u32, f32, f32)],
    columns: &[(u32, f32, f32)],
    engine: &mut TextEngine,
    scale: f32,
    grid: bool,
    options: CellPrintOptions<'_>,
    overflow_sources: Option<&BTreeMap<u32, [Option<u32>; 2]>>,
) -> Vec<Draw> {
    let normal_spaces = normal_indent_spaces(sheet, engine).map(|width| width * scale);
    let mut merges = Vec::new();
    let (mut fills, mut texts, mut diagonals) = (vec![], vec![], vec![]);
    let mut solid_bands = SolidBands::default();
    let black_text = |mut draws: Vec<Draw>| {
        if options.black_and_white {
            for draw in &mut draws {
                crate::print_color::black_text_and_lines(draw);
            }
        }
        draws
    };
    let mut grids = BTreeMap::new();
    let mut suppressed_grids = BTreeSet::new();
    let mut edges: BTreeMap<EdgeKey, BorderEdge> = BTreeMap::new();
    let mut merged_stripe_steps = BTreeMap::new();
    let mut visible_merge_edges = BTreeMap::new();
    for (ri, &(r, y, h)) in rows.iter().enumerate() {
        if h <= 0. {
            continue;
        }
        merges.clear();
        merges.extend(merges_by_row.at(r));
        if let Some(sources) = overflow_sources.and_then(|sources| sources.get(&r)) {
            for (side, source) in sources.iter().enumerate() {
                let Some(source) = *source else { continue };
                let Some(owner) = sheet
                    .display_cell(r, source)
                    .filter(|cell| options.shows_value(cell))
                else {
                    continue;
                };
                let key = address(r, source);
                if merges
                    .iter()
                    .any(|&(_, first, _, last)| (first..=last).contains(&source))
                    || sheet
                        .conditional_bars
                        .get(&key)
                        .is_some_and(|bar| !bar.show_value)
                    || sheet
                        .conditional_icons
                        .get(&key)
                        .is_some_and(|icon| icon.family != IconFamily::None || !icon.show_value)
                {
                    continue;
                }
                let &(edge, edge_x, edge_width) = if side == 0 {
                    &columns[0]
                } else {
                    columns.last().unwrap()
                };
                let owner = options.display_cell(owner);
                let Some(text) =
                    measure_overflow_text(sheet, &owner, engine, (scale, normal_spaces))
                else {
                    continue;
                };
                let owner_width = sheet.column_width(source) * scale;
                let owner_x = match (side, sheet.right_to_left) {
                    (0, false) => edge_x - sheet.column_span_width(source, edge) * scale,
                    (0, true) => {
                        edge_x + edge_width + sheet.column_span_width(source + 1, edge) * scale
                    }
                    (1, false) => {
                        edge_x + edge_width + sheet.column_span_width(edge + 1, source) * scale
                    }
                    _ => edge_x - sheet.column_span_width(edge + 1, source + 1) * scale,
                };
                let (text_left, text_right) = text.bounds(owner_x, owner_width);
                let visible_edge = if (side == 0) == sheet.right_to_left {
                    edge_x + edge_width
                } else {
                    edge_x
                };
                // Avoid visiting the gap columns when the source cannot reach the viewport.
                if ((side == 0) == sheet.right_to_left && text_left >= visible_edge)
                    || ((side == 0) != sheet.right_to_left && text_right <= visible_edge)
                {
                    continue;
                }
                let mut mapped = Vec::new();
                let gap = if side == 0 {
                    source..edge
                } else {
                    edge + 1..source + 1
                };
                let mut x = match (side, sheet.right_to_left) {
                    (0, false) => edge_x - sheet.column_span_width(source, edge) * scale,
                    (0, true) => {
                        edge_x + edge_width + sheet.column_span_width(source, edge) * scale
                    }
                    (1, false) => edge_x + edge_width,
                    _ => edge_x,
                };
                if side == 1 {
                    mapped.extend_from_slice(columns);
                }
                for column in gap {
                    let width = sheet.column_width(column) * scale;
                    if sheet.right_to_left {
                        x -= width;
                        mapped.push((column, x, width));
                    } else {
                        mapped.push((column, x, width));
                        x += width;
                    }
                }
                if side == 0 {
                    mapped.extend_from_slice(columns);
                }
                let index = if side == 0 { 0 } else { mapped.len() - 1 };
                let (_, x, width) = mapped[index];
                let (rect, clip, ink) = overflow_rects_for_text(
                    sheet,
                    text,
                    r,
                    index,
                    &mapped,
                    &merges,
                    [x, y, width, h],
                );
                if let Some((left, right)) = ink {
                    let (_, first_x, first_width) = columns[0];
                    let (_, last_x, last_width) = *columns.last().unwrap();
                    let start = first_x.min(last_x).max(clip[0]);
                    let end = (first_x + first_width)
                        .max(last_x + last_width)
                        .min(clip[0] + clip[2]);
                    if left < end && right > start {
                        texts.extend(black_text(cell_text_draws_clipped(
                            &owner,
                            engine,
                            rect,
                            [start, y, end - start, h],
                            (scale, sheet.date_system, normal_spaces),
                            (false, sheet.right_to_left),
                        )));
                        for &(_, cx, cw) in columns {
                            for edge in [cx, cx + cw] {
                                if edge > left && edge < right {
                                    suppressed_grids.insert(edge_key([edge, y], [edge, y + h]));
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut span_after = 0;
        for (ci, &(c, x, w)) in columns.iter().enumerate() {
            if w <= 0. {
                continue;
            }
            let merged = merges
                .iter()
                .find(|&&(a, b, z, d)| a <= r && r <= z && b <= c && c <= d)
                .copied();
            let (a, b, z, d) = merged.unwrap_or((r, c, r, c));
            let icon = sheet
                .conditional_icons
                .get(&address(a, b))
                .copied()
                .filter(|icon| icon.family != IconFamily::None || !icon.show_value);
            let owner = sheet.display_cell(a, b);
            let cell = sheet.display_cell(r, c);
            let owner_style = owner.map(|c| &c.style);
            let style = if merged.is_some() {
                owner_style
            } else {
                cell.map(|c| &c.style)
            };
            let across = style.map(|s| s.horizontal.as_str()).filter(|alignment| {
                icon.is_none()
                    && merged.is_none()
                    && matches!(*alignment, "centerContinuous" | "fill")
            });
            if let Some(alignment) = across
                && ci >= span_after
                && let Some((first, last, owner)) = aligned_span(sheet, r, c, &merges, alignment)
            {
                span_after = ci + 1;
                while span_after < columns.len()
                    && columns[span_after].0 <= last
                    && connected_columns(sheet, columns[span_after - 1], columns[span_after])
                {
                    span_after += 1;
                }
                if let Some(owner) = owner
                    && options.shows_value(owner)
                    && sheet.column_width(first) > 0.
                    && sheet
                        .conditional_bars
                        .get(&address(r, first))
                        .is_none_or(|bar| bar.show_value)
                    && sheet
                        .conditional_icons
                        .get(&address(r, first))
                        .is_none_or(|icon| icon.family == IconFamily::None && icon.show_value)
                {
                    let left = x - column_span_offset(sheet, c, first, last) * scale;
                    let width = sheet.column_span_width(first, last + 1) * scale;
                    let (_, right_x, right_width) = columns[span_after - 1];
                    let clip_left = x.min(right_x);
                    let clip_right = (right_x + right_width).max(x + w);
                    let draws = text_draws_clipped(
                        &options.display_cell(owner),
                        engine,
                        [left, y, width, h],
                        [clip_left, y, clip_right - clip_left, h],
                        (scale, sheet.date_system, normal_spaces),
                        options.whole_repeats && first < last,
                        sheet.right_to_left,
                    );
                    if grid && alignment == "centerContinuous" {
                        let [l, t, r, b] =
                            options
                                .print_bounds
                                .unwrap_or([clip_left, y, clip_right, y + h]);
                        let (l, t, r, b) =
                            (l.max(clip_left), t.max(y), r.min(clip_right), b.min(y + h));
                        let clip = [[l, t], [r, t], [r, b], [l, b]];
                        let (start, end) = draws.iter().fold(
                            (f32::INFINITY, f32::NEG_INFINITY),
                            |(start, end), draw| match draw {
                                Draw::Glyph(glyph) => {
                                    if glyph.rotation != 0. || t > y || b < y + h {
                                        return engine
                                            .transformed_glyph_ink_corners(glyph, 2.)
                                            .and_then(|corners| {
                                                crate::layout::clip_shape_paint_polygon(
                                                    corners,
                                                    [&clip],
                                                )
                                            })
                                            .map_or((start, end), |[l, _, r, _]| {
                                                (start.min(l), end.max(r))
                                            });
                                    }
                                    (start.min(glyph.x), end.max(glyph.x + glyph.advance))
                                }
                                _ => (start, end),
                            },
                        );
                        for &(_, cx, cw) in &columns[ci + 1..span_after] {
                            let edge = if sheet.right_to_left { cx + cw } else { cx };
                            if l < r && t < b && start.max(l) < edge && edge < end.min(r) {
                                suppressed_grids.insert(edge_key([edge, y], [edge, y + h]));
                            }
                        }
                    }
                    texts.extend(black_text(draws));
                }
            }
            let fill = if options.black_and_white || options.suppress_fills {
                None
            } else {
                style.and_then(Style::visible_cell_fill)
            };
            if let Some(fill) = &fill {
                if let CellFill::Gradient(gradient) = fill {
                    let extent = if merged.is_some() {
                        let scale = f64::from(scale);
                        [
                            f64::from(x) - column_span_offset_precise(sheet, c, b, d) * scale,
                            f64::from(y) - sheet.row_span_height_precise(a, r) * scale,
                            sheet.column_span_width_precise(b, d + 1) * scale,
                            sheet.row_span_height_precise(a, z + 1) * scale,
                        ]
                    } else {
                        [x, y, w, h].map(f64::from)
                    };
                    fills.extend(cell_gradient([x, y, w, h], extent, gradient));
                } else if let CellFill::Stripe(stripe) = fill {
                    let merged_pattern_extents = || {
                        let width = largest_visible_dimension(
                            &sheet.widths,
                            &sheet.hidden_columns,
                            (b, d),
                            sheet.default_column_width,
                        ) * sheet.column_view_scale();
                        let height = largest_visible_dimension(
                            &sheet.heights,
                            &sheet.hidden_rows,
                            (a, z),
                            if sheet.rows_hidden_by_default() {
                                0.
                            } else {
                                sheet.default_row_height
                            },
                        );
                        (width, height)
                    };
                    fills.push(Draw::Rect {
                        x,
                        y,
                        w,
                        h,
                        color: stripe.background,
                    });
                    if let Some(tile) = stripe.tile() {
                        let (unit, offset) = if merged.is_some() {
                            let unit = *merged_stripe_steps.entry((a, b)).or_insert_with(|| {
                                let (width, height) = merged_pattern_extents();
                                scale * 1.25f32.max(width.max(height) / 48.)
                            });
                            let period = tile.len() as f64 * f64::from(unit);
                            let offsets = [
                                column_span_offset_precise(sheet, c, b, d),
                                sheet.row_span_height_precise(a, r),
                            ];
                            (
                                unit,
                                offsets.map(|offset| {
                                    (offset * f64::from(scale)).rem_euclid(period) as f32
                                }),
                            )
                        } else {
                            ((1.25 * scale).max(w.max(h) / 48.), [0.; 2])
                        };
                        fills.push(tiled_pattern(
                            [x, y, w, h],
                            offset,
                            unit,
                            tile,
                            stripe.foreground,
                        ));
                    } else {
                        let length = if stripe.diagonal {
                            w + h
                        } else if stripe.vertical {
                            w
                        } else {
                            h
                        };
                        let pitch = 4.
                            * scale
                            * if stripe.diagonal {
                                std::f32::consts::SQRT_2
                            } else {
                                1.
                            };
                        let slope = if stripe.vertical { -1. } else { 1. };
                        let (step, position) = if merged.is_some() {
                            let step = *merged_stripe_steps.entry((a, b)).or_insert_with(|| {
                                let (width, height) = merged_pattern_extents();
                                let max_extent = if stripe.diagonal {
                                    width + height
                                } else if stripe.vertical {
                                    width
                                } else {
                                    height
                                };
                                pitch.max(max_extent * scale / 256.)
                            });
                            let position = if stripe.diagonal {
                                // Project the cell origin onto the stripe's x-intercept.
                                column_span_offset_precise(sheet, c, b, d)
                                    - f64::from(slope) * sheet.row_span_height_precise(a, r)
                            } else if stripe.vertical {
                                column_span_offset_precise(sheet, c, b, d)
                            } else {
                                sheet.row_span_height_precise(a, r)
                            };
                            (
                                step,
                                (position * f64::from(scale)).rem_euclid(f64::from(step)) as f32,
                            )
                        } else {
                            (pitch.max(length / 256.), 0.)
                        };
                        let thickness = step * if stripe.light { 0.25 } else { 0.5 };
                        if stripe.diagonal {
                            use crate::model::PathCommand::{Close, Line, Move};
                            let shift = slope * h;
                            let min = (-shift).min(0.);
                            let first = min - (position + min).rem_euclid(step);
                            let mut commands = Vec::new();
                            for index in 0..((min + length - first) / step).ceil() as usize {
                                let offset = first + index as f32 * step;
                                let left = x + offset;
                                let right = left + thickness;
                                commands.extend([
                                    Move([left, y]),
                                    Line([right, y]),
                                    Line([right + shift, y + h]),
                                    Line([left + shift, y + h]),
                                    Close,
                                ]);
                            }
                            fills.extend([
                                Draw::Clip { x, y, w, h },
                                Draw::Path {
                                    commands,
                                    fill: Some([
                                        stripe.foreground[0],
                                        stripe.foreground[1],
                                        stripe.foreground[2],
                                        255,
                                    ]),
                                    stroke: None,
                                },
                                Draw::EndClip,
                            ]);
                        } else {
                            let first = -position.rem_euclid(step);
                            for index in 0..((length - first) / step).ceil() as usize {
                                let offset = first + index as f32 * step;
                                let start = offset.max(0.);
                                let width = (offset + thickness).min(length) - start;
                                if width <= 0. {
                                    continue;
                                }
                                let [x, y, w, h] = if stripe.vertical {
                                    [x + start, y, width, h]
                                } else {
                                    [x, y + start, w, width]
                                };
                                fills.push(Draw::Rect {
                                    x,
                                    y,
                                    w,
                                    h,
                                    color: stripe.foreground,
                                });
                            }
                        }
                    }
                } else if let CellFill::Solid(color) = fill {
                    solid_bands.push(ci, [x, y, w, h], *color);
                }
            }
            let (logical_left, logical_right) = if sheet.right_to_left { (d, b) } else { (b, d) };
            let [top, left, bottom, right] = if let Some(merge) = merged {
                *visible_merge_edges.entry(merge).or_insert_with(|| {
                    let (top, bottom) = sheet.visible_row_bounds(a, z).unwrap_or((a, z));
                    let visible_column = |col| sheet.column_width(col) > 0.;
                    [
                        top,
                        (b..=d).find(|&col| visible_column(col)).unwrap_or(b),
                        bottom,
                        (b..=d).rfind(|&col| visible_column(col)).unwrap_or(d),
                    ]
                })
            } else {
                [a, b, z, d]
            };
            let (visible_left, visible_right) = if sheet.right_to_left {
                (right, left)
            } else {
                (left, right)
            };
            let filled = fill.is_some();
            let side_flags = [c == visible_left, c == visible_right, r == top, r == bottom];
            let edge_cells = [(r, logical_left), (r, logical_right), (a, c), (z, c)];
            let coords = [
                ([x, y], [x, y + h]),
                ([x + w, y], [x + w, y + h]),
                ([x, y], [x + w, y]),
                ([x, y + h], [x + w, y + h]),
            ];
            let fallback = owner_style.map(|s| &s.borders);
            for (side, ((start, end), visible)) in coords.into_iter().zip(side_flags).enumerate() {
                if !visible {
                    continue;
                }
                let key = edge_key(start, end);
                if grid
                    && options
                        .gridline_extent
                        .is_none_or(|(last_row, last_col)| r <= last_row && c <= last_col)
                {
                    if filled {
                        // An unfilled neighbor may also contribute this edge.
                        suppressed_grids.insert(key);
                    } else {
                        grids.insert(key, (start, end));
                    }
                }
                let logical_side = if sheet.right_to_left && side < 2 {
                    1 - side
                } else {
                    side
                };
                let (edge_row, edge_col) = edge_cells[side];
                let edge_cell = if (edge_row, edge_col) == (r, c) {
                    cell
                } else {
                    sheet.display_cell(edge_row, edge_col)
                };
                let (line, change) = resolved_cell_edge(
                    sheet,
                    (edge_row, edge_col),
                    (a, b),
                    logical_side,
                    edge_cell,
                    if merged.is_some() { fallback } else { None },
                );
                let color = change.color_priority.zip(change.color);
                if line.is_some() || change.style_priority.is_some() || color.is_some() {
                    let phase = merged.map(|_| {
                        if side < 2 {
                            // Sum relative to the merge so large worksheet coordinates
                            // cannot round away a fraction of the dash phase.
                            sheet.row_span_height_precise(a, r) * f64::from(scale)
                        } else if sheet.right_to_left {
                            sheet.column_span_width_precise(c + 1, d + 1) * f64::from(scale)
                        } else {
                            sheet.column_span_width_precise(b, c) * f64::from(scale)
                        }
                    });
                    if let Some(old) = edges.get_mut(&key) {
                        let stronger = line.as_ref().map(|b| border_width(&b.style)).unwrap_or(0.)
                            >= old
                                .line
                                .as_ref()
                                .map(|b| border_width(&b.style))
                                .unwrap_or(0.);
                        let replace = match (change.style_priority, old.style_priority) {
                            (Some(a), Some(b)) => a < b || (a == b && stronger),
                            (Some(_), None) => true,
                            (None, Some(_)) => false,
                            (None, None) => stronger,
                        };
                        let same_pattern = old
                            .line
                            .as_ref()
                            .zip(line.as_ref())
                            .is_some_and(|(old, new)| old.style == new.style);
                        if replace {
                            old.phase = phase.or_else(|| old.phase.filter(|_| same_pattern));
                            old.line = line;
                            old.style_priority = change.style_priority;
                        } else if same_pattern {
                            old.phase = old.phase.or(phase);
                        }
                        if let Some((priority, color)) = color
                            && old.color.is_none_or(|(p, _)| priority <= p)
                        {
                            old.color = Some((priority, color));
                        }
                    } else {
                        edges.insert(
                            key,
                            BorderEdge {
                                start,
                                end,
                                line,
                                style_priority: change.style_priority,
                                color,
                                phase,
                            },
                        );
                    }
                }
            }
            let has_rows = |first, last| sheet.visible_row_bounds(first, last).is_some();
            let has_columns = |first, last| (first..=last).any(|col| sheet.column_width(col) > 0.);
            let first_visible =
                |mapped: &[(u32, f32, f32)],
                 first,
                 mut current,
                 has_gap: &dyn Fn(u32, u32) -> bool| {
                    for &(index, _, size) in mapped.iter().rev() {
                        if index < first
                            || index >= current
                            || (index + 1 != current && has_gap(index + 1, current - 1))
                        {
                            break;
                        }
                        if size > 0. {
                            return false;
                        }
                        current = index;
                    }
                    true
                };
            let first_row = first_visible(&rows[..ri], a, r, &has_rows);
            let first_col = first_visible(&columns[..ci], b, c, &has_columns);
            if first_row && first_col {
                let width = sheet.column_span_width(b, d + 1);
                let height = sheet.row_span_height(a, z + 1);
                let origin_x = x - column_span_offset(sheet, c, b, d) * scale;
                let origin_y = y - sheet.row_span_height(a, r) * scale;
                let mut clip_w = 0.;
                let mut prev = c;
                for &(col, _, cw) in &columns[ci..] {
                    if col > d || col < prev || (col > prev && has_columns(prev, col - 1)) {
                        break;
                    }
                    clip_w += cw;
                    prev = col + 1;
                }
                let clip_x = if sheet.right_to_left {
                    x + w - clip_w
                } else {
                    x
                };
                let mut clip_h = 0.;
                let mut prev = r;
                for &(row, _, rh) in &rows[ri..] {
                    if row > z || row < prev || (row > prev && has_rows(prev, row - 1)) {
                        break;
                    }
                    clip_h += rh;
                    prev = row + 1;
                }
                if let Some(borders) = owner_style.map(|style| &style.borders)
                    && let Some(line) = &borders.diagonal
                    && line.style != "none"
                    && (borders.diagonal_down || borders.diagonal_up)
                {
                    diagonals.push(Draw::Clip {
                        x: clip_x,
                        y,
                        w: clip_w,
                        h: clip_h,
                    });
                    let scale64 = f64::from(scale);
                    let left = f64::from(x) - column_span_offset_precise(sheet, c, b, d) * scale64;
                    let top = f64::from(y) - sheet.row_span_height_precise(a, r) * scale64;
                    let right = left + sheet.column_span_width_precise(b, d + 1) * scale64;
                    let bottom = top + sheet.row_span_height_precise(a, z + 1) * scale64;
                    let clip = [clip_x, y, clip_w, clip_h];
                    if borders.diagonal_down {
                        diagonals.extend(diagonal_border_draws(
                            line,
                            [[left, top], [right, bottom]],
                            clip,
                            scale,
                        ));
                    }
                    if borders.diagonal_up {
                        diagonals.extend(diagonal_border_draws(
                            line,
                            [[left, bottom], [right, top]],
                            clip,
                            scale,
                        ));
                    }
                    diagonals.push(Draw::EndClip);
                }
                let bar = sheet.conditional_bars.get(&address(a, b));
                if let Some(owner) = owner.filter(|owner| {
                    icon.is_some()
                        || bar.is_some_and(|bar| bar.layout.is_some())
                        || options.shows_value(owner)
                }) {
                    let shows_value = options.shows_value(owner);
                    let draws_text = across.is_none()
                        && shows_value
                        && bar.is_none_or(|bar| bar.show_value)
                        && icon.is_none_or(|icon| icon.show_value);
                    let printed = options.display_cell(owner);
                    let owner = printed.as_ref();
                    let repeat_merged_label = merged.is_some()
                        && a < r
                        && options.repeated_pivot_labels
                            .and_then(|labels| labels.get(&r))
                            .is_some_and(|labels| labels.contains(&(b, a)))
                        && !rows[..ri].iter().any(|&(row, _, height)| row == a && height > 0.);
                    let rect = if merged.is_none() {
                        [x, y, w, h]
                    } else {
                        [origin_x, origin_y, width * scale, height * scale]
                    };
                    let label_rect = if repeat_merged_label {
                        [origin_x, y, width * scale, h]
                    } else {
                        rect
                    };
                    let (mut text_rect, text_clip, text_span) =
                        if draws_text && merged.is_none() && icon.is_none() {
                            overflow_rects(
                                sheet,
                                owner,
                                r,
                                ci,
                                columns,
                                &merges,
                                engine,
                                rect,
                                (scale, normal_spaces),
                            )
                        } else {
                            let text_height = if repeat_merged_label { h } else { clip_h };
                            (label_rect, [clip_x, y, clip_w, text_height], None)
                        };
                    if let Some((left, right)) = text_span {
                        for &(_, cx, cw) in columns {
                            for edge in [cx, cx + cw] {
                                if edge > left && edge < right {
                                    suppressed_grids.insert(edge_key([edge, y], [edge, y + h]));
                                }
                            }
                        }
                    }
                    let [x, y, w, h] = if repeat_merged_label {
                        [clip_x, y, clip_w, clip_h]
                    } else {
                        text_clip
                    };
                    texts.push(Draw::Clip { x, y, w, h });
                    if let Some(bar) = bar.filter(|bar| shows_value || bar.layout.is_some()) {
                        texts.extend(data_bar_draws(bar, rect, scale, sheet.right_to_left));
                    }
                    if let Some(icon) = icon {
                        let (draws, inset) = icons::draw(icon, rect, scale, sheet.right_to_left);
                        texts.extend(draws);
                        if !sheet.right_to_left {
                            text_rect[0] += inset;
                        }
                        text_rect[2] -= inset;
                    }
                    if draws_text {
                        texts.extend(black_text(text_and_accounting_underline(
                            owner,
                            engine,
                            text_rect,
                            text_clip,
                            (scale, sheet.date_system, normal_spaces),
                            (false, sheet.right_to_left),
                            label_rect,
                        )));
                    }
                    texts.push(Draw::EndClip);
                }
            }
        }
        solid_bands.finish_row(&mut fills);
    }
    let mut out = fills;
    out.extend(
        grids
            .into_iter()
            .filter(|(key, _)| {
                !suppressed_grids.contains(key)
                    && edges.get(key).is_none_or(|edge| edge.line.is_none())
            })
            .map(|(_, (start, end))| {
                let width = 0.35 * scale;
                let ([x, y], [x2, y2]) = options.print_bounds.map_or((start, end), |bounds| {
                    inset_print_edge(start, end, bounds, width / 2.)
                });
                Draw::Line {
                    x,
                    y,
                    x2,
                    y2,
                    width,
                    color: sheet
                        .gridline_color
                        .unwrap_or(options.default_gridline_color),
                }
            }),
    );
    let text_start = out.len();
    out.extend(texts);
    let text_end = out.len();
    for edge in edges.into_values() {
        if let Some(mut line) = edge.line {
            if let Some((_, color)) = edge.color {
                line.color = color;
            }
            let (start, end) = options
                .print_bounds
                .map_or((edge.start, edge.end), |bounds| {
                    let half_width = if line.style == "double" {
                        scale
                    } else {
                        border_width(&line.style) * scale / 2.
                    };
                    inset_print_edge(edge.start, edge.end, bounds, half_width)
                });
            out.extend(border_draws(&line, start, end, scale, edge.phase));
        }
    }
    out.extend(diagonals);
    if options.black_and_white {
        let (before, after) = out.split_at_mut(text_end);
        for draw in before[..text_start].iter_mut().chain(after) {
            crate::print_color::black_text_and_lines(draw);
        }
    }
    out
}

#[test]
fn workbook_normal_font_controls_cell_indent_on_screen_and_in_print() {
    let mut doc = Document::new(Kind::Spreadsheet);
    doc.workbook_normal_font = Some(Style {
        size: 24.,
        ..Style::default()
    });
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for (row, value, size) in [(1, "X", 10.), (2, "Y", 20.)] {
        let cell = sheets[0].ensure_cell(row, 1);
        cell.input = value.into();
        cell.style.size = size;
        cell.style.indent = 2;
        cell.style.horizontal = "left".into();
    }
    doc.recalculate();

    let mut engine = TextEngine::default();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let sheet = &sheets[0];
    let glyph_positions = |draws: &[Draw]| {
        ["X", "Y"].map(|letter| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == letter => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        })
    };
    let rows = [(1, 0., 50.), (2, 50., 50.)];
    let columns = [(1, 0., 90.)];
    let draws = sheet_draws(sheet, &rows, &columns, &mut engine, 1., false);
    let [x, y] = glyph_positions(&draws);
    let expected = 2. + 2. * normal_indent_spaces(sheet, &mut engine).unwrap();
    assert!((x - expected).abs() < 0.01 && (y - expected).abs() < 0.01);

    let page = &crate::layout::pages(&doc, &mut engine).unwrap()[0];
    let [x, y] = glyph_positions(&page.draws);
    assert!((x - y).abs() < 0.01);
}

#[test]
fn loaded_conditional_wrap_grows_only_automatic_visible_rows() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    let default = sheet.default_row_height;
    sheet.default_row_height_custom = Some(false);
    sheet.widths.insert(1, 58.);
    sheet.heights.extend([(2, 18.), (3, 19.)]);
    sheet.automatic_row_heights.insert(2, 18.);
    sheet.hidden_rows.insert(4);
    for row in 1..=5 {
        sheet.ensure_cell(row, 1).input = "Wrapped text uses several lines".into();
        sheet.ensure_cell(row, 2).input = if row == 5 { "0" } else { "1" }.into();
    }
    sheet.ensure_cell(6, 1).input = "Short".into();
    sheet.ensure_cell(6, 2).input = "1".into();
    sheet.conditional_rules.push(ConditionalRule {
        range: "A1:A6".into(),
        kind: "expression".into(),
        formulas: vec!["$B1=1".into()],
        format: DifferentialStyle {
            wrap: Some(true),
            ..Default::default()
        },
        ..Default::default()
    });
    let path = std::env::temp_dir().join(format!("wxele-cond-wrap-{}.xlsx", new_chart_id()));
    crate::formats::save(&mut doc, &path).unwrap();
    let mut opened = crate::formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = &mut opened.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    assert!(sheet.row_height(1) > default + 10.);
    assert!(sheet.row_height(2) > 28.);
    assert_eq!(sheet.row_height(3), 19.);
    assert_eq!(sheet.row_height(4), 0.);
    assert!(!sheet.heights.contains_key(&5));
    assert!(!sheet.heights.contains_key(&6));
    sheet.ensure_cell(5, 2).input = "1".into();
    opened.recalculate();
    let Content::Sheets(sheets) = &mut opened.content else {
        unreachable!()
    };
    refresh_automatic_row_heights(&mut sheets[0], &mut TextEngine::default()).unwrap();
    assert!(sheets[0].row_height(5) > default + 10.);
    assert_eq!(sheets[0].row_height(3), 19.);
}

#[test]
fn short_fixed_row_clips_wrapped_ruby_without_hiding_first_base_line() {
    let mut cell = Cell {
        input: "山\n川".into(),
        display: "山\n川".into(),
        original_input: Some("山\n川".into()),
        show_phonetic: true,
        phonetic_text: Some("やま".into()),
        phonetic_runs: vec![PhoneticRun {
            start: 0,
            end: 1,
            text: "やま".into(),
        }],
        phonetic_font: Some(Style {
            size: 18.,
            ..Style::default()
        }),
        style: Style {
            vertical: "top".into(),
            wrap: true,
            ..Style::default()
        },
        ..Cell::default()
    };
    let mut engine = TextEngine::default();
    let baseline = |cell: &Cell, engine: &mut TextEngine, height| {
        let draws = text_draws(cell, engine, [0., 0., 100., height], 1.);
        assert!(matches!(draws.first(), Some(Draw::Clip { h, .. }) if *h == height));
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "山" => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    let short = baseline(&cell, &mut engine, 20.);
    let tall = baseline(&cell, &mut engine, 80.);
    assert!((0. ..20.).contains(&short), "{short}");
    assert!(tall > short + 3., "{short} vs {tall}");

    cell.phonetic_runs[0].start = 2;
    cell.phonetic_runs[0].end = 3;
    cell.phonetic_runs[0].text = "かわ".into();
    cell.phonetic_text = Some("かわ".into());
    let short = baseline(&cell, &mut engine, 20.);
    let tall = baseline(&cell, &mut engine, 80.);
    assert!((short - tall).abs() < 0.01, "{short} vs {tall}");
}

#[test]
fn printed_merged_edge_prioritizes_a_conditional_rule_over_unranked_formatting() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "A1:A2".into();
    sheet.merges.push("A1:A2".into());
    let color = [165, 25, 40];
    for (address, style, edge_color, priority) in [
        ("A1", "thick", [30, 55, 180], None),
        ("A2", "dashed", color, Some(2)),
    ] {
        std::sync::Arc::make_mut(&mut sheet.conditional_borders).insert(
            address.into(),
            DifferentialBorders {
                left: DifferentialBorder {
                    style: Some(style.into()),
                    color: Some(edge_color),
                    style_priority: priority,
                    color_priority: priority,
                },
                ..Default::default()
            },
        );
    }

    let pages = crate::layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let strokes: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                stroke: Some(stroke),
                ..
            } => Some(stroke),
            _ => None,
        })
        .collect();
    assert!(strokes.iter().any(|stroke| {
        stroke.color == [color[0], color[1], color[2], 255] && stroke.dash == [2., 1.5]
    }));
}

/// Size newly converted values without shrinking columns, changing fixed
/// widths, or measuring unrelated labels in the same column.
/// Delimited files have no saved layout. Keep narrow fields at the default
/// and leave room for neighbouring columns even with long free-form notes.
pub(crate) fn fit_imported_fields(sheet: &mut Sheet) -> crate::Result<()> {
    let mut engine = TextEngine::default();
    const MAX_IMPORT_WIDTH: f32 = 240.;
    let mut wrap = Vec::new();
    let widths = measure_columns_with(
        sheet,
        &mut engine,
        |_, _, _| true,
        false,
        |cell, row, col, width| {
            let multiline = cell.display.contains(['\r', '\n']);
            if multiline || width > MAX_IMPORT_WIDTH {
                wrap.push((row, col));
            }
            // Screen glyph advances round differently from print metrics.
            // Leave one em so a hard line break does not become two at 96 dpi.
            let extra = if multiline { cell.style.size } else { 0. };
            (width + extra).min(MAX_IMPORT_WIDTH)
        },
    )?;
    apply_column_growth(sheet, widths, &mut engine)?;
    let mut rows = BTreeSet::new();
    for (row, col) in wrap {
        sheet.ensure_cell(row, col).style.wrap = true;
        rows.insert(row);
    }
    fit_row_heights(sheet, &mut engine, rows, true, false)
}

pub(crate) fn grow_converted_columns(
    sheet: &mut Sheet,
    converted: &BTreeSet<(u32, u32)>,
    engine: &mut TextEngine,
) -> crate::Result<()> {
    let widths = measure_column_widths(
        sheet,
        engine,
        |cell, row, col| {
            converted.contains(&(row, col))
                && cell.value_type == 1
                && sheet.widths.get(&col) == sheet.automatic_column_widths.get(&col)
        },
        false,
    )?;
    apply_column_growth(sheet, widths, engine)
}

fn apply_column_growth(
    sheet: &mut Sheet,
    widths: BTreeMap<u32, f32>,
    engine: &mut TextEngine,
) -> crate::Result<()> {
    let mut changed = false;
    for (col, width) in widths {
        if width > sheet.stored_column_width(col) {
            sheet.widths.insert(col, width);
            sheet.automatic_column_widths.insert(col, width);
            changed = true;
        }
    }
    if changed {
        refresh_automatic_row_heights(sheet, engine)?;
    }
    Ok(())
}
