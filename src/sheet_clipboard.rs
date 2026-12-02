use crate::{Result, formats, model::*};
use std::sync::Arc;
pub(crate) mod formulas;
pub use formulas::FormulaMove;
mod moving;
pub use moving::{move_range, move_range_between};
mod rules;
pub mod sorting;
pub const MAX_CELLS: u64 = 100_000;
const MAX_TEXT: usize = 16 * 1024 * 1024;
#[derive(Clone)]
pub struct CopyBuffer {
    pub area: PrintArea,
    pub(crate) sheet_name: String,
    pub(crate) names: Vec<String>,
    pub(crate) cells: Vec<Cell>,
    pub(crate) merges: Vec<PrintArea>,
    pub(crate) rules: Vec<ConditionalRule>,
    package: Option<Arc<formats::Package>>,
    palette: Vec<[u8; 3]>,
    text: String,
    pub(crate) cut: bool,
    pub(crate) cut_finished: bool,
}

struct FillPlacement<'a> {
    phase: (u32, u32),
    series: Option<&'a FillSeries<'a>>,
}

struct FillSeries<'a> {
    along_rows: bool,
    lanes: Vec<Option<FillLane<'a>>>,
}

enum FillLane<'a> {
    Numeric(f64, f64),
    Text(TextNumber<'a>, i128, usize),
}

struct TextNumber<'a> {
    prefix: &'a str,
    suffix: &'a str,
    value: u64,
    digit_width: usize,
    padded_width: usize,
    full_width: bool,
    quoted: bool,
}

impl<'a> TextNumber<'a> {
    fn parse(cell: &'a Cell) -> Option<Self> {
        if cell.value_type != 2
            || cell.input.starts_with('=')
            || cell.has_current_phonetic()
            || !cell.rich_text_runs.is_empty()
        {
            return None;
        }
        let left_quote = cell.input.strip_prefix('\'');
        let input = left_quote.unwrap_or(&cell.input);
        let digit = |ch: char| ch.is_ascii_digit() || ('０'..='９').contains(&ch);
        let (last, last_char) = input.char_indices().rev().find(|&(_, ch)| digit(ch))?;
        let end = last + last_char.len_utf8();
        let start = input[..last]
            .char_indices()
            .rev()
            .take_while(|&(_, ch)| digit(ch))
            .last()
            .map_or(last, |(byte, _)| byte);
        let digits = &input[start..end];
        let full_width = !last_char.is_ascii();
        let mut value = 0u64;
        let mut width = 0;
        for ch in digits.chars() {
            if ch.is_ascii() == full_width {
                return None;
            }
            let zero = if full_width { '０' } else { '0' };
            value = value
                .checked_mul(10)?
                .checked_add(u64::from(ch as u32 - zero as u32))?;
            width += 1;
        }
        let padded_width = if width > 1 && digits.starts_with(if full_width { '０' } else { '0' })
        {
            width
        } else {
            0
        };
        Some(Self {
            prefix: &input[..start],
            suffix: &input[end..],
            value,
            digit_width: width,
            padded_width,
            full_width,
            quoted: left_quote.is_some() || (start == 0 && end == input.len()),
        })
    }
}

impl FillSeries<'_> {
    fn input(&self, area: PrintArea, row: u32, column: u32) -> Option<Result<String>> {
        let (top, left, _, _) = area;
        let (lane, offset) = if self.along_rows {
            (column.checked_sub(left)?, i64::from(row) - i64::from(top))
        } else {
            (row.checked_sub(top)?, i64::from(column) - i64::from(left))
        };
        let lane = self.lanes.get(lane as usize)?.as_ref()?;
        Some(match lane {
            FillLane::Numeric(first, step) => {
                let value = step.mul_add(offset as f64, *first);
                if !value.is_finite() {
                    return Some(Err("数列が数値の上限を超えています".into()));
                }
                Ok(format!("{value:.14e}")
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .unwrap_or(value)
                    .to_string())
            }
            FillLane::Text(first, step, width) => {
                let value = i128::from(first.value) + step * i128::from(offset);
                let Ok(value) = u64::try_from(value) else {
                    return Some(Err("文字付き番号が扱える範囲を超えています".into()));
                };
                let digits = format!("{value:0width$}", width = *width);
                let mut input = String::new();
                if first.quoted {
                    input.push('\'');
                }
                input.push_str(first.prefix);
                if first.full_width {
                    input.extend(digits.bytes().map(|digit| {
                        char::from_u32('０' as u32 + u32::from(digit - b'0')).unwrap()
                    }));
                } else {
                    input.push_str(&digits);
                }
                input.push_str(first.suffix);
                Ok(input)
            }
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PastePart {
    Style,
    Value,
}

impl CopyBuffer {
    pub(crate) fn paste_part(
        &self,
        document: &mut Document,
        sheet: usize,
        selection: PrintArea,
        part: PastePart,
    ) -> Result<bool> {
        validate(selection, document.sheet_cell_limits())?;
        let (top, left, bottom, right) = selection;
        let source_rows = self.area.2 - self.area.0 + 1;
        let source_columns = self.area.3 - self.area.1 + 1;
        let area = if top == bottom && left == right {
            (top, left, top + source_rows - 1, left + source_columns - 1)
        } else {
            if (bottom - top + 1) % source_rows != 0 || (right - left + 1) % source_columns != 0 {
                return Err("貼り付け範囲をコピー元の行数・列数の倍数にしてください".into());
            }
            selection
        };
        validate(area, document.sheet_cell_limits())?;
        let Content::Sheets(sheets) = &mut document.content else {
            return Ok(false);
        };
        let Some(sheet) = sheets.get_mut(sheet) else {
            return Ok(false);
        };
        let default_style = Cell::default().style;
        let mut changed = false;
        for row in area.0..=area.2 {
            for column in area.1..=area.3 {
                let index =
                    (row - top) % source_rows * source_columns + (column - left) % source_columns;
                let source = &self.cells[index as usize];
                match part {
                    PastePart::Style => {
                        if sheet.cell_style(row, column).unwrap_or(&default_style) != &source.style
                        {
                            sheet
                                .ensure_cell(row, column)
                                .style
                                .clone_from(&source.style);
                            changed = true;
                        }
                    }
                    PastePart::Value => {
                        let input = match source.value_type {
                            2 => format!("'{}", source.value),
                            1 | 4 | 16 => source.value.clone(),
                            _ => String::new(),
                        };
                        if sheet
                            .cell(row, column)
                            .map_or(!input.is_empty(), |cell| cell.input != input)
                        {
                            sheet.ensure_cell(row, column).set_input(input);
                            changed = true;
                        }
                    }
                }
            }
        }
        Ok(changed)
    }
}

#[test]
fn values_only_paste_keeps_destination_format_and_value_types() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    for (row, input) in [(1, "=1+2"), (2, "=\"=A1\""), (3, "=1/0"), (4, "=1=1")] {
        sheets[0].ensure_cell(row, 1).input = input.into();
        sheets[0].ensure_cell(row, 2).style.bold = true;
    }
    document.recalculate();
    let copy = CopyBuffer::copy(&document, 0, (1, 1, 4, 1)).unwrap();
    assert!(
        copy.paste_part(&mut document, 0, (1, 2, 1, 2), PastePart::Value)
            .unwrap()
    );
    document.recalculate();
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    for (row, input, kind) in [
        (1, "3", 1),
        (2, "'=A1", 2),
        (3, "#DIV/0!", 16),
        (4, "TRUE", 4),
    ] {
        let cell = sheets[0].cell(row, 2).unwrap();
        assert_eq!(cell.input, input);
        assert_eq!(cell.value_type, kind);
        assert!(cell.style.bold);
    }
}

#[test]
fn partial_paste_round_trips_xls_and_xlsx() {
    for extension in ["xls", "xlsx"] {
        let mut document = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut document.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "=2+3".into();
        sheet.ensure_cell(1, 1).style.fill = Some([200, 210, 220]);
        sheet.ensure_cell(2, 1).input = "=\"=Ａ１😀\"".into();
        sheet.ensure_cell(1, 2).style.number_format = "0.00".into();
        sheet.ensure_cell(1, 3).input = "=10+20".into();
        document.recalculate();
        let values = CopyBuffer::copy(&document, 0, (1, 1, 2, 1)).unwrap();
        let styles = CopyBuffer::copy(&document, 0, (1, 1, 1, 1)).unwrap();
        values
            .paste_part(&mut document, 0, (1, 2, 1, 2), PastePart::Value)
            .unwrap();
        styles
            .paste_part(&mut document, 0, (1, 3, 1, 3), PastePart::Style)
            .unwrap();
        document.recalculate();
        let path = std::env::temp_dir().join(format!(
            "wxele-partial-paste-{}.{extension}",
            new_chart_id()
        ));
        formats::save(&mut document, &path).unwrap();
        let reopened = formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let mut reopened = reopened.unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        let number = sheets[0].cell(1, 2).unwrap();
        assert_eq!(number.input, "5", "{extension}");
        assert_eq!(number.display, "5.00", "{extension}");
        let text = sheets[0].cell(2, 2).unwrap();
        assert_eq!(text.value_type, 2, "{extension}");
        assert_eq!(text.display, "=Ａ１😀", "{extension}");
        let styled = sheets[0].cell(1, 3).unwrap();
        assert!(styled.input.starts_with('='), "{extension}");
        assert_eq!(styled.number(), Some(30.), "{extension}");
        assert_eq!(styled.style.fill, Some([200, 210, 220]), "{extension}");
    }
}

#[test]
fn styles_only_paste_repeats_format_without_replacing_formulas() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).style.bold = true;
    sheet.ensure_cell(1, 1).style.number_format = "0.00".into();
    sheet.ensure_cell(2, 2).input = "=1+2".into();
    let copy = CopyBuffer::copy(&document, 0, (1, 1, 1, 1)).unwrap();
    assert!(
        copy.paste_part(&mut document, 0, (2, 2, 3, 2), PastePart::Style)
            .unwrap()
    );
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cell(2, 2).unwrap().input, "=1+2");
    assert!(sheets[0].cell(3, 2).unwrap().style.bold);
    assert_eq!(sheets[0].cell(2, 2).unwrap().style.number_format, "0.00");
}

#[test]
fn styles_only_paste_compares_the_effective_spreadsheet_style() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1);
    sheet.column_styles.insert(
        3,
        Style {
            wrap: true,
            ..Cell::default().style
        },
    );
    let copy = CopyBuffer::copy(&document, 0, (1, 1, 1, 1)).unwrap();
    assert!(
        !copy
            .paste_part(&mut document, 0, (1, 2, 1, 2), PastePart::Style)
            .unwrap()
    );
    assert!(
        copy.paste_part(&mut document, 0, (1, 3, 1, 3), PastePart::Style)
            .unwrap()
    );
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    assert!(sheets[0].cell(1, 2).is_none());
    assert!(!sheets[0].cell(1, 3).unwrap().style.wrap);
    assert!(sheets[0].column_styles[&3].wrap);
}

#[test]
fn full_paste_keeps_empty_destinations_sparse_and_clears_existing_values() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "東京".into();
    sheet.ensure_cell(5, 2).input = "大阪".into();
    let copy = CopyBuffer::copy(&document, 0, (1, 1, 1, 2)).unwrap();
    copy.paste(&mut document, 0, (4, 1), true).unwrap();
    copy.paste(&mut document, 0, (5, 1), true).unwrap();
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    let sheet = &sheets[0];
    assert_eq!(sheet.cell(4, 1).unwrap().input, "東京");
    assert!(sheet.cell(4, 2).is_none());
    assert!(sheet.cell(5, 2).unwrap().input.is_empty());
}

#[test]
fn full_paste_repeats_formulas_and_styles_across_a_selection() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let source = sheets[0].ensure_cell(1, 1);
    source.input = "=B1+$D$1".into();
    source.style.number_format = "0.00".into();
    document.recalculate();
    let copy = CopyBuffer::copy(&document, 0, (1, 1, 1, 1)).unwrap();
    assert_eq!(
        copy.paste_in_selection(&mut document, 0, (2, 1, 4, 2), (4, 2), true)
            .unwrap(),
        (2, 1, 4, 2)
    );
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    for row in 2..=4 {
        for (column, reference) in [(1, "B"), (2, "C")] {
            let cell = sheets[0].cell(row, column).unwrap();
            assert_eq!(cell.input, format!("={reference}{row}+$D$1"));
            assert_eq!(cell.style.number_format, "0.00");
        }
    }
    assert!(sheets[0].cell(5, 1).is_none());
}

#[test]
fn backwards_fill_keeps_the_source_pattern_at_the_boundary() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    for (row, column, input) in [(5, 5, "東京"), (6, 5, "大阪"), (5, 6, "京都")] {
        sheet.ensure_cell(row, column).input = input.into();
    }
    document.recalculate();
    let vertical = CopyBuffer::copy(&document, 0, (5, 5, 6, 5)).unwrap();
    vertical
        .fill_into(&mut document, 0, (2, 5, 4, 5), false)
        .unwrap();
    let horizontal = CopyBuffer::copy(&document, 0, (5, 5, 5, 6)).unwrap();
    horizontal
        .fill_into(&mut document, 0, (5, 2, 5, 4), false)
        .unwrap();
    let Content::Sheets(sheets) = &document.content else {
        unreachable!()
    };
    for (index, vertical, horizontal) in [
        (2, "大阪", "京都"),
        (3, "東京", "東京"),
        (4, "大阪", "京都"),
    ] {
        assert_eq!(sheets[0].cell(index, 5).unwrap().input, vertical);
        assert_eq!(sheets[0].cell(5, index).unwrap().input, horizontal);
    }
}

#[test]
fn legacy_fill_marks_references_beyond_column_iv_as_ref_errors() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let path = std::env::temp_dir().join(format!("wxele-fill-legacy-limit-{}.xls", new_chart_id()));
    doc.path = Some(path.clone());
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "=IV1".into();
    sheets[0].ensure_cell(2, 1).input = "=SUM(C:C)".into();
    sheets[0].ensure_cell(1, 4).input = "7".into();
    sheets[0].ensure_cell(1, 256).input = "1".into();
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "A1".into(),
        kind: "expression".into(),
        formulas: vec!["IV1>0".into()],
        format: DifferentialStyle {
            fill: Some([255, 0, 0]),
            ..Default::default()
        },
        ..ConditionalRule::default()
    });
    let copy = CopyBuffer::copy(&doc, 0, (1, 1, 2, 1)).unwrap();
    copy.fill_into(&mut doc, 0, (1, 2, 2, 2), false).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let mut reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cell(1, 2).unwrap().input, "=#REF!");
    assert_eq!(sheets[0].cell(1, 2).unwrap().value, "#REF!");
    assert!(
        sheets[0]
            .conditional_rules
            .iter()
            .any(|rule| { rule.range == "B1" && rule.formulas == ["#REF!>0"] }),
        "{:?}",
        sheets[0].conditional_rules
    );
    assert_eq!(
        sheets[0].conditional_cells["A1"].style.fill,
        Some([255, 0, 0])
    );
    assert!(
        sheets[0]
            .conditional_cells
            .get("B1")
            .is_none_or(|cell| cell.style.fill.is_none())
    );
    use crate::layout::{Draw, PrintScope, TextEngine, pages_for};
    let pages = pages_for(
        &reopened,
        &mut TextEngine::default(),
        PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 2, 2),
        },
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0]
            .draws
            .iter()
            .filter(|draw| matches!(
                draw,
                Draw::Rect {
                    color: [255, 0, 0],
                    ..
                }
            ))
            .count(),
        1
    );
    let whole_column = sheets[0].cell(2, 2).unwrap();
    assert_eq!(whole_column.input, "=SUM(D:D)");
    assert_eq!(whole_column.value, "7");
    use crate::sheet_edit::{Action, Axis, apply};
    apply(&mut reopened, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 4).input = "5".into();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let moved_sum = sheets[0].cell(3, 2).unwrap();
    assert_eq!(moved_sum.input, "=SUM(D:D)");
    assert_eq!(moved_sum.value, "12");
}

#[test]
fn legacy_fill_preserves_cross_sheet_axes_and_marks_row_overflow() {
    use crate::sheet_edit::{Action, Axis, apply};

    let mut doc = Document::new(Kind::Spreadsheet);
    let path = std::env::temp_dir().join(format!(
        "wxele-fill-legacy-cross-sheet-{}.xls",
        new_chart_id()
    ));
    doc.path = Some(path.clone());
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "='設定'!A65536".into();
    sheets[0].ensure_cell(1, 2).input = "=SUM('設定'!3:3)".into();
    sheets[0].ensure_cell(1, 3).input = "=SUM('設定'!D:D)".into();
    let mut settings = Sheet::new("設定");
    settings.ensure_cell(4, 1).input = "5".into();
    settings.ensure_cell(4, 4).input = "7".into();
    sheets.push(settings);

    let copy = CopyBuffer::copy(&doc, 0, (1, 1, 1, 3)).unwrap();
    copy.fill_into(&mut doc, 0, (2, 1, 2, 3), false).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 1, Axis::Column, Action::Insert, 1, 1).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[1].ensure_cell(4, 1).input = "3".into();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    for (column, input, value) in [
        (1, "=#REF!", "#REF!"),
        (2, "=SUM('設定'!4:4)", "15"),
        (3, "=SUM('設定'!E:E)", "7"),
    ] {
        let cell = sheets[0].cell(2, column).unwrap();
        assert_eq!(cell.input, input);
        assert_eq!(cell.value, value);
    }
}

#[test]
fn drag_fill_extends_numeric_steps_but_can_repeat_the_original_cells() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for (row, number) in [(4, "0.1"), (5, "0.2"), (6, "0.3")] {
        sheets[0].ensure_cell(row, 2).input = number.into();
        sheets[0].ensure_cell(row, 3).input = format!("=B{row}");
    }
    doc.recalculate();
    let buffer = CopyBuffer::copy(&doc, 0, (4, 2, 6, 3)).unwrap();
    buffer.fill_into(&mut doc, 0, (2, 2, 3, 3), false).unwrap();
    buffer.fill_into(&mut doc, 0, (7, 2, 8, 3), false).unwrap();
    buffer.fill_into(&mut doc, 0, (9, 2, 10, 3), true).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    for (row, number) in [
        (2, "-0.1"),
        (3, "0"),
        (7, "0.4"),
        (8, "0.5"),
        (9, "0.1"),
        (10, "0.2"),
    ] {
        assert_eq!(sheets[0].cell(row, 2).unwrap().input, number);
        assert_eq!(sheets[0].cell(row, 3).unwrap().input, format!("=B{row}"));
    }
}

#[test]
fn drag_fill_preserves_digit_width_and_suffixes_for_label_series() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for (row, column, text) in [
        (5, 1, "商品008"),
        (6, 1, "商品009"),
        (5, 2, "第０９号"),
        (6, 2, "第１０号"),
        (5, 3, "型001"),
        (6, 3, "版002"),
    ] {
        sheets[0].ensure_cell(row, column).input = text.into();
    }
    doc.recalculate();
    let buffer = CopyBuffer::copy(&doc, 0, (5, 1, 6, 3)).unwrap();
    buffer.fill_into(&mut doc, 0, (4, 1, 4, 3), false).unwrap();
    buffer.fill_into(&mut doc, 0, (7, 1, 7, 3), false).unwrap();
    buffer.fill_into(&mut doc, 0, (8, 1, 9, 3), true).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    for (row, expected) in [
        (4, ["商品007", "第０８号", "版002"]),
        (7, ["商品010", "第１１号", "型001"]),
        (8, ["商品008", "第０９号", "型001"]),
        (9, ["商品009", "第１０号", "版002"]),
    ] {
        for (column, expected) in (1..=3).zip(expected) {
            assert_eq!(sheets[0].cell(row, column).unwrap().input, expected);
        }
    }
}

#[test]
fn partial_fill_clips_conditional_rules_but_keeps_merges_whole() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].merges.push("A5:A6".into());
    sheets[0].ensure_cell(5, 1).input = "東京".into();
    sheets[0].ensure_cell(7, 1).input = "大阪".into();
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "A5:A7".into(),
        kind: "expression".into(),
        formulas: vec!["A5>0".into()],
        priority: 1,
        ..Default::default()
    });
    doc.recalculate();
    let source = CopyBuffer::copy(&doc, 0, (5, 1, 7, 1)).unwrap();
    assert!(source.fill_into(&mut doc, 0, (2, 1, 3, 1), false).is_err());
    source.fill_into(&mut doc, 0, (4, 1, 4, 1), false).unwrap();
    source.fill_into(&mut doc, 0, (8, 1, 9, 1), false).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let sheet = &sheets[0];
    assert!(sheet.cell(2, 1).is_none() && sheet.cell(3, 1).is_none());
    assert_eq!(sheet.cell(4, 1).unwrap().input, "大阪");
    assert_eq!(sheet.cell(8, 1).unwrap().input, "東京");
    assert_eq!(sheet.merges, ["A5:A6", "A8:A9"]);
    let rules = &sheet.conditional_rules;
    assert_eq!(
        (rules[1].range.as_str(), rules[1].formulas[0].as_str()),
        ("A4:A4", "A4>0")
    );
    assert_eq!(
        (rules[2].range.as_str(), rules[2].formulas[0].as_str()),
        ("A8:A9", "A8>0")
    );
}

fn validate((a, b, z, d): PrintArea, (last_row, last_col): (u32, u32)) -> Result<()> {
    if a == 0 || b == 0 || z < a || d < b || z > last_row || d > last_col {
        return Err(format!(
            "選択範囲がシートの上限（{}）を超えています",
            address(last_row, last_col)
        ));
    }
    if u64::from(z - a + 1) * u64::from(d - b + 1) > MAX_CELLS {
        return Err("コピー・貼り付けは10万セル以内で指定してください".into());
    }
    Ok(())
}
fn overlaps(a: PrintArea, b: PrintArea) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}
fn contains(a: PrintArea, b: PrintArea) -> bool {
    a.0 <= b.0 && a.1 <= b.1 && a.2 >= b.2 && a.3 >= b.3
}
fn rect_text((a, b, z, d): PrintArea) -> String {
    format!("{}:{}", address(a, b), address(z, d))
}
fn merge_ranges(s: &Sheet) -> Result<Vec<PrintArea>> {
    s.merges
        .iter()
        .map(|m| range(m).ok_or_else(|| "結合範囲が不正です".into()))
        .collect()
}
fn field_text(value: &str) -> String {
    if value.contains(['\t', '\r', '\n', '"']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}
fn effective(s: &Sheet, r: u32, c: u32) -> Cell {
    s.cell(r, c).cloned().unwrap_or_else(|| s.blank_cell(r, c))
}
fn translate_legacy_note(
    note: &mut LegacyCellNote,
    (original, destination): (&Sheet, &Sheet),
    source: (u32, u32),
    target: (u32, u32),
    limits: (u32, u32),
) {
    if source == target && std::ptr::eq(original, destination) {
        return;
    }
    let shift = |value, before, after, limit| {
        (i64::from(value) + i64::from(after) - i64::from(before)).clamp(1, i64::from(limit)) as u32
    };
    let translate = |point: &mut AnchorPoint| {
        point.row = shift(point.row, source.0, target.0, limits.0);
        point.column = shift(point.column, source.1, target.1, limits.1);
    };
    match &mut note.anchor {
        Some(DrawingAnchor::TwoCell { from, to }) => {
            translate(from);
            translate(to);
        }
        Some(DrawingAnchor::OneCell { from, .. }) => translate(from),
        Some(DrawingAnchor::Absolute { x, y, .. }) => {
            *x += (destination.column_span_width_precise(1, target.1)
                - original.column_span_width_precise(1, source.1)) as f32;
            *y += (destination.row_span_height_precise(1, target.0)
                - original.row_span_height_precise(1, source.0)) as f32;
        }
        None => {}
    }
}
fn sheets(doc: &Document) -> Result<&Vec<Sheet>> {
    let Content::Sheets(s) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    Ok(s)
}
impl CopyBuffer {
    pub(crate) fn expanded_area(
        sheet: &Sheet,
        mut area: PrintArea,
        limits: (u32, u32),
    ) -> Result<PrintArea> {
        validate(area, limits)?;
        let merges = merge_ranges(sheet)?;
        loop {
            let old = area;
            for &m in &merges {
                if overlaps(area, m) {
                    area = (
                        area.0.min(m.0),
                        area.1.min(m.1),
                        area.2.max(m.2),
                        area.3.max(m.3),
                    );
                }
            }
            validate(area, limits)?;
            if area == old {
                break;
            }
        }
        Ok(area)
    }

    pub fn copy(doc: &Document, index: usize, area: PrintArea) -> Result<Self> {
        let ss = sheets(doc)?;
        let s = ss.get(index).ok_or("シートがありません")?;
        let area = Self::expanded_area(s, area, doc.sheet_cell_limits())?;
        let merges = merge_ranges(s)?;
        let mut cells = vec![];
        let mut lines = vec![];
        let mut length = 0;
        for r in area.0..=area.2 {
            let mut row = vec![];
            for c in area.1..=area.3 {
                let cell = effective(s, r, c);
                let value = field_text(&cell.display);
                length += value.len() + 1;
                if length > MAX_TEXT {
                    return Err("クリップボードのテキストが16 MiBを超えています".into());
                }
                row.push(value);
                cells.push(cell);
            }
            lines.push(row.join("\t"));
        }
        let mut buffer = Self {
            area,
            sheet_name: s.name.clone(),
            names: ss.iter().map(|s| s.name.clone()).collect(),
            cells,
            merges: merges.into_iter().filter(|m| contains(area, *m)).collect(),
            rules: vec![],
            package: doc.package.clone(),
            palette: doc.indexed_colors.clone(),
            text: lines.join("\n"),
            cut: false,
            cut_finished: false,
        };
        buffer.rules = rules::copy(s, area, &buffer.names, doc.sheet_cell_limits())?;
        Ok(buffer)
    }
    pub(crate) fn validate_cut_source(&self, doc: &Document, index: usize) -> Result<()> {
        let current = Self::copy(doc, index, self.area)?;
        if current.area != self.area
            || current.merges != self.merges
            || serde_json::to_vec(&current.cells).map_err(|e| e.to_string())?
                != serde_json::to_vec(&self.cells).map_err(|e| e.to_string())?
        {
            return Err("切り取り元が変更されました。切り取り直してください".into());
        }
        Ok(())
    }
    /// Retain copy-time values/ownership text while following sheet identities.
    pub(crate) fn renamed_sheet(&self, old: &str, new: &str) -> Result<Self> {
        let refs = crate::sheet_rename::references::References::new(
            self.names.clone().into_iter(),
            old,
            new,
        );
        let mut next = self.clone();
        for cell in &mut next.cells {
            if cell.input.starts_with('=') {
                cell.input = refs.formula(&cell.input)?;
            }
        }
        for rule in &mut next.rules {
            crate::sheet_rename::rewrite_rule(rule, &refs)?;
        }
        if refs.is_old(&next.sheet_name) {
            next.sheet_name = new.into();
        }
        for name in &mut next.names {
            if refs.is_old(name) {
                *name = new.into();
            }
        }
        Ok(next)
    }
    pub(crate) fn removed_sheet(&self, removed: &crate::sheet_delete::Deleted) -> Result<Self> {
        let refs = crate::sheet_rename::references::References::deleting(
            &removed.previous_names,
            removed.index,
            &removed.tables,
        );
        let mut next = self.clone();
        for cell in &mut next.cells {
            if cell.input.starts_with('=') {
                cell.input = refs.formula(&cell.input)?;
            }
        }
        for rule in &mut next.rules {
            crate::sheet_rename::rewrite_rule(rule, &refs)?;
        }
        for name in &removed.previous_names {
            if !next.names.contains(name) {
                next.names.push(name.clone());
            }
        }
        Ok(next)
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn html(&self, token: &str) -> String {
        fn escape(s: &str) -> String {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        }
        let mut html = format!("<html><body><table data-wxele-copy=\"{}\">", escape(token));
        let width = (self.area.3 - self.area.1 + 1) as usize;
        for row in self.cells.chunks(width) {
            html.push_str("<tr>");
            for cell in row {
                html.push_str(&format!(
                    "<td style=\"font-weight:{};font-style:{};color:#{:02X}{:02X}{:02X}\">{}</td>",
                    if cell.style.bold { "bold" } else { "normal" },
                    if cell.style.italic {
                        "italic"
                    } else {
                        "normal"
                    },
                    cell.style.color[0],
                    cell.style.color[1],
                    cell.style.color[2],
                    escape(&cell.display).replace('\n', "<br>")
                ));
            }
            html.push_str("</tr>");
        }
        html.push_str("</table></body></html>");
        html
    }
    pub fn matches(&self, token: &str, text: &str, html: Option<&str>) -> bool {
        html.is_some_and(|html| html.contains(&format!("data-wxele-copy=\"{token}\"")))
            && text.replace("\r\n", "\n") == self.text.replace("\r\n", "\n")
    }
    pub fn paste(
        &self,
        doc: &mut Document,
        index: usize,
        at: (u32, u32),
        same_document: bool,
    ) -> Result<PrintArea> {
        let h = self.area.2 - self.area.0;
        let w = self.area.3 - self.area.1;
        let area = (
            at.0,
            at.1,
            at.0.checked_add(h).ok_or("貼り付け範囲が範囲外です")?,
            at.1.checked_add(w).ok_or("貼り付け範囲が範囲外です")?,
        );
        self.paste_area(doc, index, area, same_document, None)
    }

    pub(crate) fn paste_in_selection(
        &self,
        doc: &mut Document,
        index: usize,
        selection: PrintArea,
        active: (u32, u32),
        same_document: bool,
    ) -> Result<PrintArea> {
        let height = self.area.2 - self.area.0 + 1;
        let width = self.area.3 - self.area.1 + 1;
        let (a, b, z, d) = selection;
        if (z - a + 1).is_multiple_of(height) && (d - b + 1).is_multiple_of(width) {
            self.paste_area(doc, index, selection, same_document, None)
        } else {
            self.paste(doc, index, active, same_document)
        }
    }

    pub(crate) fn fill_into(
        &self,
        doc: &mut Document,
        index: usize,
        target: PrintArea,
        copy_only: bool,
    ) -> Result<PrintArea> {
        validate(target, doc.sheet_cell_limits())?;
        if overlaps(self.area, target) {
            return Err("コピー元とコピー先が重なっています".into());
        }
        let (top, left, bottom, right) = target;
        let height = self.area.2 - self.area.0 + 1;
        let width = self.area.3 - self.area.1 + 1;
        let series = if copy_only || !self.merges.is_empty() {
            None
        } else if left == self.area.1 && right == self.area.3 && height > 1 {
            Some(self.fill_series(true, height, width))
        } else if top == self.area.0 && bottom == self.area.2 && width > 1 {
            Some(self.fill_series(false, height, width))
        } else {
            None
        };
        let phase = |length: u32, period: u32, backwards: bool| {
            if backwards {
                (period - length % period) % period
            } else {
                0
            }
        };
        self.paste_area(
            doc,
            index,
            target,
            true,
            Some(FillPlacement {
                phase: (
                    phase(bottom - top + 1, height, bottom < self.area.0),
                    phase(right - left + 1, width, right < self.area.1),
                ),
                series: series.as_ref(),
            }),
        )
    }

    fn fill_series(&self, along_rows: bool, height: u32, width: u32) -> FillSeries<'_> {
        let (length, count) = if along_rows {
            (height, width)
        } else {
            (width, height)
        };
        let lanes = (0..count)
            .map(|lane| {
                let cell_at = |position| {
                    let index = if along_rows {
                        position * width + lane
                    } else {
                        lane * width + position
                    };
                    &self.cells[index as usize]
                };
                if cell_at(0).value_type == 2 {
                    let values = (0..length)
                        .map(|position| TextNumber::parse(cell_at(position)))
                        .collect::<Option<Vec<_>>>()?;
                    let width = values.iter().map(|value| value.padded_width).max()?;
                    let mut values = values.into_iter();
                    let first = values.next()?;
                    let mut previous = first.value;
                    let mut step = None;
                    for value in values {
                        if value.prefix != first.prefix
                            || value.suffix != first.suffix
                            || value.full_width != first.full_width
                            || value.quoted != first.quoted
                            || value.digit_width
                                != width.max(value.value.checked_ilog10().unwrap_or(0) as usize + 1)
                        {
                            return None;
                        }
                        let delta = i128::from(value.value) - i128::from(previous);
                        if let Some(step) = step
                            && delta != step
                        {
                            return None;
                        }
                        step = Some(delta);
                        previous = value.value;
                    }
                    if first.digit_width
                        != width.max(first.value.checked_ilog10().unwrap_or(0) as usize + 1)
                    {
                        return None;
                    }
                    return Some(FillLane::Text(first, step?, width));
                }
                let mut values = (0..length).map(|position| {
                    let cell = cell_at(position);
                    (cell.value_type == 1 && !cell.input.starts_with('='))
                        .then(|| cell.number())
                        .flatten()
                });
                let first = values.next()??;
                let second = values.next()??;
                let step = second - first;
                if !step.is_finite() {
                    return None;
                }
                let mut previous = second;
                for value in values {
                    let value = value?;
                    let delta = value - previous;
                    let tolerance = step.abs().max(delta.abs()) * 1e-10;
                    if !delta.is_finite() || (delta - step).abs() > tolerance {
                        return None;
                    }
                    previous = value;
                }
                Some(FillLane::Numeric(first, step))
            })
            .collect();
        FillSeries { along_rows, lanes }
    }

    fn paste_area(
        &self,
        doc: &mut Document,
        index: usize,
        area: PrintArea,
        same_document: bool,
        fill: Option<FillPlacement<'_>>,
    ) -> Result<PrintArea> {
        let phase = fill.as_ref().map_or((0, 0), |fill| fill.phase);
        let series = fill.as_ref().and_then(|fill| fill.series);
        validate(area, doc.sheet_cell_limits())?;
        let ss = sheets(doc)?;
        let dest = ss.get(index).ok_or("シートがありません")?;
        let (top, left, bottom, right) = area;
        let height = self.area.2 - self.area.0 + 1;
        let width = self.area.3 - self.area.1 + 1;
        let mut merges = merge_ranges(dest)?;
        for &m in &merges {
            if overlaps(m, area) && !contains(area, m) {
                return Err("貼り付け先の結合セルを一部だけ変更できません".into());
            }
        }
        let compatible = self.palette == doc.indexed_colors
            && self
                .package
                .as_ref()
                .zip(doc.package.as_ref())
                .is_some_and(|(a, b)| Arc::ptr_eq(a, b) || formats::clipboard_styles_match(a, b));
        let mut names = self.names.clone();
        for s in ss {
            if !names.contains(&s.name) {
                names.push(s.name.clone());
            }
        }
        // AutoFill turns references outside the sheet into #REF!.
        let reject_overflow = fill.is_none() && doc.is_legacy_xls();
        let mut parser = formulas::Parser::with_limits(names, doc.sheet_cell_limits());
        let mut legacy_compiler = doc
            .is_legacy_xls()
            .then(|| formats::XlsFormulaCompiler::for_document(doc, ss))
            .transpose()?;
        let default_style = Cell::default().style;
        let mut cells = vec![];
        for (r, c) in (top..=bottom).flat_map(|r| (left..=right).map(move |c| (r, c))) {
            let delta_row = (r - top + phase.0) % height;
            let delta_column = (c - left + phase.1) % width;
            let source = &self.cells[(delta_row * width + delta_column) as usize];
            let sr = self.area.0 + delta_row;
            let sc = self.area.1 + delta_column;
            let input = if let Some(input) = series.and_then(|series| series.input(self.area, r, c))
            {
                input?
            } else {
                parser.shift_cell(
                    &source.input,
                    (&self.sheet_name, sr, sc),
                    (&dest.name, r, c),
                    same_document,
                    reject_overflow,
                )?
            };
            if let Some(compiler) = &mut legacy_compiler {
                compiler.check_cell(&input, &dest.name, r, c)?;
            }
            let old = dest.cell(r, c);
            let phonetic = (source.original_input.as_deref() == Some(input.as_str())
                && source.input == input
                && source.phonetic_text.is_some())
            .then_some(source);
            let replaces_phonetic = old.is_some_and(|cell| cell.phonetic_text.is_some());
            let rich = (source.input == input)
                .then(|| source.current_rich_text(input.strip_prefix('\'').unwrap_or(&input)))
                .flatten();
            let replaces_rich = old.is_some_and(|cell| !cell.rich_text_runs.is_empty());
            if old.is_none()
                && input.is_empty()
                && phonetic.is_none()
                && rich.is_none()
                && source.source_style.is_none()
                && source.original_style.is_none()
                && dest.cell_style(r, c).unwrap_or(&default_style) == &source.style
            {
                continue;
            }
            cells.push((
                r,
                c,
                address(r, c),
                Cell {
                    original_input: (phonetic.is_some() || rich.is_some())
                        .then(|| input.clone())
                        .or_else(|| {
                            old.filter(|_| !replaces_phonetic)
                                .and_then(|c| c.original_input.clone())
                        }),
                    input,
                    style: source.style.clone(),
                    source_style: compatible.then(|| source.source_style.clone()).flatten(),
                    original_style: (compatible && phonetic.is_none())
                        .then(|| source.original_style.clone())
                        .flatten(),
                    source_address: old.and_then(|c| c.source_address.clone()),
                    source_sheet_part: old.and_then(|c| c.source_sheet_part.clone()),
                    rich_text_runs: rich.unwrap_or_default().to_vec(),
                    rich_text_edited: rich.is_some() || replaces_rich,
                    phonetic_text: phonetic.and_then(|c| c.phonetic_text.clone()),
                    phonetic_runs: phonetic
                        .map(|c| c.phonetic_runs.clone())
                        .unwrap_or_default(),
                    show_phonetic: phonetic.is_some_and(|c| c.show_phonetic),
                    phonetic_font: phonetic.and_then(|c| c.phonetic_font.clone()),
                    phonetic_alignment: phonetic.and_then(|c| c.phonetic_alignment),
                    phonetic_type: phonetic.and_then(|c| c.phonetic_type),
                    xls_phonetic_extension: phonetic.and_then(|c| c.xls_phonetic_extension.clone()),
                    ..Default::default()
                },
            ));
        }
        let mut new_rules = rules::replace(dest, area, &mut parser)?;
        let mut priority = new_rules.iter().map(|r| r.priority).max().unwrap_or(0);
        merges.retain(|m| !overlaps(*m, area));
        for tile_row in (0..=bottom - top + phase.0).step_by(height as usize) {
            let row = top + tile_row.saturating_sub(phase.0);
            let row_skip = phase.0.saturating_sub(tile_row);
            for tile_column in (0..=right - left + phase.1).step_by(width as usize) {
                let column = left + tile_column.saturating_sub(phase.1);
                let column_skip = phase.1.saturating_sub(tile_column);
                let slice = (
                    self.area.0 + row_skip,
                    self.area.1 + column_skip,
                    self.area.0 + (row_skip + bottom - row).min(height - 1),
                    self.area.1 + (column_skip + right - column).min(width - 1),
                );
                for rule in &self.rules {
                    let Some(mut rule) = rules::shift_tile(
                        rule,
                        (&self.sheet_name, &dest.name),
                        slice,
                        (row, column),
                        &mut parser,
                        same_document,
                        compatible,
                    )?
                    else {
                        continue;
                    };
                    priority = priority
                        .checked_add(1)
                        .ok_or("条件付き書式の優先順位が上限を超えています")?;
                    rule.priority = priority;
                    new_rules.push(rule);
                }
                for &merge in self.merges.iter().filter(|&&merge| overlaps(merge, slice)) {
                    if !contains(slice, merge) {
                        return Err("コピー先の端が結合セルの途中にあります".into());
                    }
                    merges.push((
                        row + merge.0 - slice.0,
                        column + merge.1 - slice.1,
                        row + merge.2 - slice.0,
                        column + merge.3 - slice.1,
                    ));
                }
            }
        }
        let mut next = doc.clone();
        let Content::Sheets(ss) = &mut next.content else {
            unreachable!()
        };
        let s = &mut ss[index];
        s.merges = merges.into_iter().map(rect_text).collect();
        for (row, col, a, c) in cells {
            if c.show_phonetic {
                s.track_phonetic_row_height(row, col);
            }
            s.cells.insert(a, c);
        }
        s.conditional_rules = new_rules;
        next.dirty = true;
        next.recalculate();
        *doc = next;
        Ok(area)
    }
}
/// Parse quoted TSV, preserving embedded newlines, quotes and trailing empty rows.
pub fn parse_text(text: &str) -> Result<Vec<Vec<String>>> {
    if text.len() > MAX_TEXT {
        return Err("貼り付けテキストが16 MiBを超えています".into());
    }
    let mut chars = text.chars().peekable();
    let mut rows = vec![];
    let mut row = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut closed = false;
    let mut ended = false;
    let mut count = 0u64;
    while let Some(ch) = chars.next() {
        ended = false;
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                    closed = true;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        if ch == '"' && field.is_empty() && !closed {
            quoted = true;
            continue;
        }
        if ch == '\t' || ch == '\r' || ch == '\n' {
            row.push(std::mem::take(&mut field));
            count += 1;
            closed = false;
            if count > MAX_CELLS {
                return Err("貼り付けは10万セル以内で指定してください".into());
            }
            if ch != '\t' {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                rows.push(std::mem::take(&mut row));
                ended = true;
            }
        } else {
            if closed {
                return Err("引用したセルの後に区切り以外の文字があります".into());
            }
            field.push(ch);
        }
    }
    if quoted {
        return Err("引用したセルの閉じ引用符がありません".into());
    }
    if !ended || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    let width = rows.iter().map(Vec::len).max().unwrap_or(1);
    if rows.len() as u64 * width as u64 > MAX_CELLS {
        return Err("貼り付けは10万セル以内で指定してください".into());
    }
    for row in &mut rows {
        row.resize(width, String::new());
    }
    Ok(rows)
}
pub fn paste_text(
    doc: &mut Document,
    index: usize,
    mut at: (u32, u32),
    text: &str,
) -> Result<PrintArea> {
    let rows = parse_text(text)?;
    let ss = sheets(doc)?;
    let dest = ss.get(index).ok_or("シートがありません")?;
    let merges = merge_ranges(dest)?;
    if rows.len() == 1
        && rows[0].len() == 1
        && let Some(m) = merges
            .iter()
            .find(|m| contains(**m, (at.0, at.1, at.0, at.1)))
    {
        at = (m.0, m.1);
    }
    let area = (
        at.0,
        at.1,
        at.0.checked_add(rows.len() as u32 - 1)
            .ok_or("貼り付け範囲が範囲外です")?,
        at.1.checked_add(rows[0].len() as u32 - 1)
            .ok_or("貼り付け範囲が範囲外です")?,
    );
    validate(area, doc.sheet_cell_limits())?;
    if (rows.len() > 1 || rows[0].len() > 1) && merges.iter().any(|m| overlaps(*m, area)) {
        return Err("複数セルのテキストは結合セルのない範囲に貼り付けてください".into());
    }
    let mut legacy_compiler = doc
        .is_legacy_xls()
        .then(|| formats::XlsFormulaCompiler::for_document(doc, ss))
        .transpose()?;
    let mut next = doc.clone();
    let Content::Sheets(ss) = &mut next.content else {
        unreachable!()
    };
    let sheet = &mut ss[index];
    for (dr, row) in rows.into_iter().enumerate() {
        for (dc, value) in row.into_iter().enumerate() {
            let (row, col) = (at.0 + dr as u32, at.1 + dc as u32);
            let cell = sheet.ensure_cell(row, col);
            if cell.phonetic_text.is_some() {
                cell.clear_phonetic();
            }
            cell.set_user_input(value);
            if let Some(compiler) = &mut legacy_compiler {
                compiler.check_cell(&cell.input, &dest.name, row, col)?;
            }
        }
    }
    next.dirty = true;
    next.recalculate();
    *doc = next;
    Ok(area)
}
#[cfg(test)]
mod rename_tests {
    use super::*;
    #[test]
    fn copied_conditional_rule_references_follow_rename_without_changing_ownership_text() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(ss) = &mut doc.content else {
            panic!()
        };
        ss[0].name = "Old".into();
        ss[0].cells.insert(
            "A1".into(),
            Cell {
                input: "7".into(),
                ..Default::default()
            },
        );
        ss[0].cells.insert(
            "A2".into(),
            Cell {
                input: "=Old!A1".into(),
                ..Default::default()
            },
        );
        ss[0].conditional_rules.push(ConditionalRule {
            range:"A2".into(),kind:"expression".into(),formulas:vec!["Old!A1>0".into()],
            source_rule:Some("<cfRule type=\"expression\" marker=\"keep\"><formula>Old!A1&gt;0</formula></cfRule>".into()),
            ..Default::default()
        });
        let doc = formats::materialize_sheet_edit(&doc).unwrap();
        let copy = CopyBuffer::copy(&doc, 0, (2, 1, 2, 1)).unwrap();
        let html = copy.html("nonce");
        let updated = copy.renamed_sheet("Old", "New name").unwrap();
        assert!(updated.matches("nonce", copy.text(), Some(&html)));
        assert_eq!(updated.cells[0].input, "='New name'!A1");
        assert_eq!(updated.rules[0].formulas, vec!["'New name'!A1>0"]);
        let raw = formats::xml_for_structural_edit(updated.rules[0].source_rule.as_ref().unwrap())
            .unwrap();
        assert_eq!(raw.attr("marker"), Some("keep"));
        assert_eq!(raw.child("formula").unwrap().text(), "'New name'!A1>0");
    }
}
