mod calendar;
use crate::{Result, formats, model::*};
use std::fmt::Write as _;
use std::sync::Arc;
pub(crate) mod formulas;
pub use formulas::FormulaMove;
mod moving;
pub use moving::{move_range, move_range_between};
mod rules;
mod validation;
mod split;
pub(crate) use split::split_column;
pub mod sorting;
pub const MAX_CELLS: u64 = 100_000;
const MAX_TEXT: usize = 16 * 1024 * 1024;

// A small clipboard can expand to gigabytes when tiled over a selection.
// Charge UTF-8 input bytes before committing any part of the operation.
const MAX_PASTE_INPUT: usize = 64 * 1024 * 1024;

fn charge_paste_input(remaining: &mut usize, bytes: usize) -> Result<()> {
    *remaining = remaining.checked_sub(bytes)
        .ok_or("貼り付け後の入力が64 MiBを超えます。範囲を分けてください")?;
    Ok(())
}

fn clipboard_css_stroke(style: &str) -> Option<&'static str> {
    Some(match style {
        "hair" | "thin" | "medium" | "thick" => "solid",
        "dotted" => "dotted",
        "double" => "double",
        "dashed" | "mediumDashed" | "dashDot" | "mediumDashDot" | "dashDotDot"
        | "mediumDashDotDot" | "slantDashDot" => "dashed",
        _ => return None,
    })
}

fn clipboard_font_css(style: &Style) -> String {
    let mut css = String::new();
    if style.size.is_finite() && style.size > 0. {
        let _ = write!(css, "font-size:{}pt;", style.size);
    }
    let weight = if style.bold { "bold" } else { "normal" };
    let slant = if style.italic { "italic" } else { "normal" };
    let [r, g, b] = style.color;
    let _ = write!(
        css,
        "font-weight:{weight};font-style:{slant};color:#{r:02X}{g:02X}{b:02X};"
    );
    let underline = matches!(
        style.underline.as_str(),
        "single" | "double" | "singleAccounting" | "doubleAccounting"
    );
    match (underline, style.strike) {
        (true, true) => css.push_str("text-decoration-line:underline line-through;"),
        (true, false) => css.push_str("text-decoration-line:underline;"),
        (false, true) => css.push_str("text-decoration-line:line-through;"),
        (false, false) => {}
    }
    if matches!(style.underline.as_str(), "double" | "doubleAccounting") {
        css.push_str("text-decoration-style:double;");
    }
    css
}

fn valid_clipboard_language(language: &str) -> bool {
    !language.is_empty()
        && language.len() <= 63
        && language
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn append_clipboard_font_language(html: &mut String, style: &Style) {
    if let Some(language) = style
        .text_language
        .as_deref()
        .filter(|lang| valid_clipboard_language(lang))
    {
        let _ = write!(html, " lang=\"{language}\"");
    }
    if let Some(charset) = style.font_charset {
        let _ = write!(html, " data-wxele-charset=\"{charset}\"");
    }
}

fn append_clipboard_font_family(css: &mut String, font: &str) {
    // Keep the quoted family last, after the independently readable properties.
    if font != "sans-serif" && !font.is_empty() {
        css.push_str("font-family:'");
        for ch in font.chars() {
            if ch == '\'' || ch == '\\' || ch.is_control() {
                let _ = write!(css, "\\{:x} ", ch as u32);
            } else {
                css.push(ch);
            }
        }
        css.push_str("';");
    }
}

#[derive(Clone)]
pub struct CopyBuffer {
    pub area: PrintArea,
    source_rows: Vec<u32>,
    source_columns: Vec<u32>,
    pub(crate) disjoint: bool,
    // Original coordinates for formula translation in a transposed paste.
    transpose_source: Option<(Vec<u32>, Vec<u32>)>,
    compact_merges: Vec<PrintArea>,
    arrays: Vec<PrintArea>,
    incomplete_array: bool,
    spill_anchors: Vec<usize>,
    pub(crate) column_widths: Vec<f32>,
    pub(crate) row_heights: Vec<f32>,
    row_min_twips: Vec<u16>,
    header_rows: usize,
    pub(crate) sheet_name: String,
    pub(crate) names: Vec<String>,
    pub(crate) cells: Vec<Cell>,
    pub(crate) merges: Vec<PrintArea>,
    pub(crate) rules: Vec<ConditionalRule>,
    validations: Vec<validation::Rule>,
    package: Option<Arc<formats::Package>>,
    palette: Vec<[u8; 3]>,
    date_system: crate::date_format::DateSystem,
    text: String,
    pub(crate) cut: bool,
    pub(crate) cut_finished: bool,
}

// A pasted array owns the whole rectangle. Its children are cached results,
// never independent input formulas or references to source worksheet XML.
fn attach_array(sheet: &mut Sheet, area @ (a, b, z, d): PrintArea) -> Result<()> {
    let anchor = address(a, b);
    for r in a..=z {
        for c in b..=d {
            let key = address(r, c);
            let cell = sheet.cells.get_mut(&key).ok_or("配列数式のセルがありません")?;
            if key == anchor && !cell.input.starts_with('=') {
                return Err("配列数式の先頭セルが不正です".into());
            }
            cell.source_sheet_part = None;
            cell.source_address = Some(key);
            cell.original_input = Some(cell.input.clone());
        }
    }
    sheet.fixed_arrays.insert(anchor.clone());
    sheet.result_ranges.insert(anchor, area);
    Ok(())
}

fn verify_arrays(doc: &Document, index: usize, groups: &[PrintArea]) -> Result<()> {
    let sheet = &sheets(doc)?[index];
    if groups.iter().any(|&(a, b, _, _)| !sheet.calculated_array_cells.contains(&address(a, b))) {
        return Err("貼り付け先の配列数式を再計算できません。範囲や参照を確認してください".into());
    }
    Ok(())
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
    Months(calendar::MonthSeries),
    Labels(calendar::LabelSeries),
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
            FillLane::Months(series) => series.input(offset)
                .ok_or_else(|| "日付がブックの日付範囲を超えています".into()),
            FillLane::Labels(series) => series.input(offset)
                .ok_or_else(|| "年が1～9999の範囲を超えています".into()),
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
    Formula { same_document: bool },
    FormulaFormat { same_document: bool },
    ValueFormat,
    Style,
    Layout,
    Value,
    NonBlankValue,
    TransposedValue,
}

impl CopyBuffer {
    // Resolve dates before mutating any cells, including when a selection repeats
    // the source. A full paste keeps formulas live, a values paste freezes results.
    fn converted_dates(
        &self,
        target: crate::date_format::DateSystem,
        values_only: bool,
    ) -> Result<std::collections::HashMap<usize, String>> {
        let mut converted = std::collections::HashMap::new();
        if self.date_system == target {
            return Ok(converted);
        }
        for (index, cell) in self.cells.iter().enumerate() {
            let raw = if values_only {
                if cell.value_type != 1 {
                    continue;
                }
                &cell.value
            } else {
                &cell.input
            };
            if let Ok(number) = raw.parse::<f64>()
                && crate::number_format::is_calendar_number(number, &cell.style.number_format)
            {
                let serial = self.date_system.convert_serial(number, target)
                    .ok_or("貼り付け先のブックの日付範囲を超えています")?;
                converted.insert(index, serial.to_string());
            }
        }
        Ok(converted)
    }

    fn formula_inputs(
        &self,
        document: &Document,
        sheet: usize,
        rows: &[u32],
        columns: &[u32],
        same_document: bool,
    ) -> Result<Vec<String>> {
        if self.incomplete_array || !self.arrays.is_empty() {
            return Err("配列数式は通常の貼り付けか値貼付を使用してください".into());
        }
        let ss = sheets(document)?;
        let dest = ss.get(sheet).ok_or("シートがありません")?;
        let merges = merge_ranges(dest)?;
        // Skip hidden gaps on both axes, including in the merge/array checks.
        let col_runs = row_bands(columns, 0, 0);
        for (a, _, z, _) in row_bands(rows, 0, 0) {
            for &(b, _, d, _) in &col_runs {
                let band = (a, b, z, d);
                dest.check_result_range(band)?;
                if merges.iter().any(|&merge| overlaps(merge, band)) {
                    return Err("数式貼付の前に貼り付け先のセル結合を解除してください".into());
                }
            }
        }
        let mut names = self.names.clone();
        for s in ss {
            if !names.contains(&s.name) {
                names.push(s.name.clone());
            }
        }
        let mut parser = formulas::Parser::with_limits(names, document.sheet_cell_limits());
        let mut legacy = document.is_legacy_xls()
            .then(|| formats::XlsFormulaCompiler::for_document(document, ss))
            .transpose()?;
        let dates = self.converted_dates(document.date_system, false)?;
        let width = self.area.3 - self.area.1 + 1;
        let mut inputs = Vec::new();
        let mut remaining = MAX_PASTE_INPUT;
        // Resolve all references before writing. Filtered rows can be non-contiguous
        // on both sides, so use the original and destination worksheet coordinates.
        for (offset, &row) in rows.iter().enumerate() {
            let source_row = offset % self.source_rows.len();
            for (x, &column) in columns.iter().enumerate() {
                let dx = x as u32 % width;
                let index = source_row * width as usize + dx as usize;
                let input = if let Some(date) = dates.get(&index) {
                    date.clone()
                } else {
                    parser.shift_cell(
                        &self.cells[index].input,
                        (&self.sheet_name, self.source_rows[source_row], self.source_columns[dx as usize]),
                        (&dest.name, row, column),
                        same_document,
                        legacy.is_some(),
                    )?
                };
                if let Some(compiler) = &mut legacy {
                    compiler.check_cell(&input, &dest.name, row, column)?;
                }
                charge_paste_input(&mut remaining, input.len())?;
                inputs.push(input);
            }
        }
        Ok(inputs)
    }

    pub(crate) fn dimension_updates(
        &self,
        sheet: &Sheet,
        axis: crate::sheet_edit::Axis,
        targets: impl IntoIterator<Item = u32>,
    ) -> Result<Vec<(u32, f32)>> {
        let sizes = match axis {
            crate::sheet_edit::Axis::Row => &self.row_heights,
            crate::sheet_edit::Axis::Column => &self.column_widths,
        };
        dimension_updates(sheet, axis, targets, sizes)
    }

    pub(crate) fn paste_visible_part(
        &self, document: &mut Document, sheet: usize, selection: PrintArea,
        part: PastePart, visible_rows: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<Option<PrintArea>> {
        PartialSource::Cells(self, part)
            .apply(document, sheet, selection, visible_rows, true)
    }

    pub(crate) fn paste_part(
        &self,
        document: &mut Document,
        sheet: usize,
        selection: PrintArea,
        part: PastePart,
        visible_rows: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<Option<PrintArea>> {
        PartialSource::Cells(self, part).apply(document, sheet, selection, visible_rows, false)
    }
}

pub(crate) fn clipboard_dimensions(
    text: &str,
    html: &str,
    axis: crate::sheet_edit::Axis,
) -> Option<Vec<f32>> {
    let rows = rectangular_text(text).ok()?;
    let table = clipboard_table(html, &rows)?;
    let sizes = match axis {
        crate::sheet_edit::Axis::Column => table.widths?,
        crate::sheet_edit::Axis::Row => table.row_layouts.iter()
            .map(|row| f32::from(row.height) / 20.).collect(),
    };
    sizes.iter().any(|&size| size > 0.).then_some(sizes)
}

pub(crate) fn dimension_updates(
    sheet: &Sheet,
    axis: crate::sheet_edit::Axis,
    targets: impl IntoIterator<Item = u32>,
    sizes: &[f32],
) -> Result<Vec<(u32, f32)>> {
    use crate::sheet_edit::{Axis::{Column, Row}, sheet_dimension_size_range};
    let label = match axis { Row => "行高", Column => "列幅" };
    let mut updates = Vec::new();
    for (target, &size) in targets.into_iter().zip(sizes.iter().cycle()) {
        let (current, automatic) = match axis {
            Row => (sheet.row_height(target), sheet.row_height_is_automatic(target)),
            Column => (sheet.stored_column_width(target), sheet.automatic_column_widths.contains_key(&target)),
        };
        if size == 0. || current == 0. { continue; }
        if !sheet_dimension_size_range(axis).contains(&size) {
            return Err(format!("コピー元に設定可能な範囲外の{label}があります"));
        }
        if current != size || automatic { updates.push((target, size)); }
    }
    Ok(updates)
}

pub(crate) fn paste_plain_transposed(
    document: &mut Document,
    sheet: usize,
    selection: PrintArea,
    text: &str,
    visible_rows: Option<&std::collections::BTreeSet<u32>>,
) -> Result<Option<PrintArea>> {
    paste_plain_transposed_mapped(document, sheet, selection, text, visible_rows, false)
}

pub(crate) fn paste_plain_transposed_mapped(
    document: &mut Document, sheet: usize, selection: PrintArea, text: &str,
    visible_rows: Option<&std::collections::BTreeSet<u32>>, only_visible: bool,
) -> Result<Option<PrintArea>> {
    let rows = parse_record(text, '\t', false)?;
    let width = rows.first().map_or(0, Vec::len);
    if text.is_empty() || rows.iter().any(|row| row.len() != width) {
        return Err("列数がそろった表をコピーしてください".into());
    }
    if rows.len() > document.sheet_cell_limits().1 as usize {
        return Err("行列を入れ替えると列数の上限を超えます".into());
    }
    let mut columns = vec![vec![]; width];
    for row in rows {
        for (column, value) in columns.iter_mut().zip(row) {
            column.push(value);
        }
    }
    PartialSource::Plain(&columns, false).apply(document, sheet, selection, visible_rows, only_visible)
}

pub(crate) fn paste_nonblank_values(
    document: &mut Document,
    sheet: usize,
    selection: PrintArea,
    text: &str,
    visible_rows: Option<&std::collections::BTreeSet<u32>>,
) -> Result<Option<PrintArea>> {
    paste_nonblank_values_mapped(document, sheet, selection, text, visible_rows, false)
}

pub(crate) fn paste_nonblank_values_mapped(
    document: &mut Document, sheet: usize, selection: PrintArea, text: &str,
    visible_rows: Option<&std::collections::BTreeSet<u32>>, only_visible: bool,
) -> Result<Option<PrintArea>> {
    if text.is_empty() {
        return Ok(None);
    }
    let rows = parse_text(text)?;
    PartialSource::Plain(&rows, true).apply(document, sheet, selection, visible_rows, only_visible)
}

pub(crate) fn paste_visible_text(
    document: &mut Document, sheet: usize, selection: PrintArea, text: &str,
    visible_rows: Option<&std::collections::BTreeSet<u32>>,
) -> Result<Option<PrintArea>> {
    if text.is_empty() {
        return Err("貼り付けるテキストがありません".into());
    }
    let rows = parse_text(text)?;
    PartialSource::Plain(&rows, false).apply(document, sheet, selection, visible_rows, true)
}

// Resolve the destination once, before changing any filter inputs. A single
// cell expands to the source size. A selected range never expands past its edges.
fn visible_destinations(
    sheet: &Sheet, (top, left, bottom, right): PrintArea, limits: (u32, u32),
    visible: Option<&std::collections::BTreeSet<u32>>, height: u32, width: u32,
) -> Result<(Vec<u32>, Vec<u32>)> {
    let single = top == bottom && left == right;
    let last_col = if single { limits.1 } else { right };
    let columns: Vec<_> = (left..=last_col)
        .filter(|&c| !sheet.column_hidden(c))
        .take(if single { width as usize } else { usize::MAX }).collect();
    if columns.is_empty() || (single && (columns[0] != left || columns.len() != width as usize)) {
        return Err("貼り付け先に表示中の列が足りません".into());
    }
    let last_row = if single { limits.0 } else { bottom };
    let limit = if single { height as usize } else { MAX_CELLS as usize / columns.len() + 1 };
    let shown = |r: &u32| !sheet.row_hidden(*r) && !sheet.filtered_print_rows.contains(r);
    let rows: Vec<_> = match visible {
        Some(mask) => mask.range(top..=last_row).copied().filter(shown).take(limit).collect(),
        None => (top..=last_row).filter(shown).take(limit).collect(),
    };
    if rows.is_empty() || (single && (rows[0] != top || rows.len() != height as usize)) {
        return Err("貼り付け先に表示中の行が足りません".into());
    }
    if rows.len() as u64 * columns.len() as u64 > MAX_CELLS {
        return Err("貼り付けは10万セル以内で指定してください".into());
    }
    if rows.len() % height as usize != 0 || columns.len() % width as usize != 0 {
        return Err("貼り付け先の表示行数・表示列数をコピー元の行数・列数の倍数にしてください".into());
    }
    Ok((rows, columns))
}

pub(crate) fn paste_plain_values(
    document: &mut Document,
    sheet: usize,
    selection: PrintArea,
    text: &str,
    visible_rows: Option<&std::collections::BTreeSet<u32>>,
) -> Result<Option<PrintArea>> {
    if text.is_empty() {
        return Err("貼り付けるテキストがありません".into());
    }
    let rows = parse_text(text)?;
    PartialSource::Plain(&rows, false).apply(document, sheet, selection, visible_rows, false)
}

// Keep identifiers, formulas and numbers beyond spreadsheet precision literal.
fn plain_unquoted(text: &str) -> bool {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    text.is_empty()
        || (!whole.is_empty()
            && (whole == "0" || !whole.starts_with('0'))
            && !unsigned.ends_with('.')
            && whole.len() + fraction.len() <= 15
            && whole
                .bytes()
                .chain(fraction.bytes())
                .all(|c| c.is_ascii_digit()))
}

fn plain_value_input(text: &str) -> String {
    if plain_unquoted(text) {
        text.to_owned()
    } else {
        format!("'{text}")
    }
}

enum PartialSource<'a> {
    Cells(&'a CopyBuffer, PastePart),
    Plain(&'a [Vec<String>], bool),
}

impl PartialSource<'_> {
    // Both merge validation and the write must address the same source cell.
    fn source_index(&self, row: u32, col: u32, rows: u32, columns: u32) -> u32 {
        if matches!(self, Self::Cells(_, PastePart::TransposedValue)) {
            (col % columns) * rows + row % rows
        } else {
            (row % rows) * columns + col % columns
        }
    }

    // Compute the complete write set before changing any cell. A merged
    // rectangle has one writable position, even when a scalar tiles the grid.
    fn value_targets(
        &self,
        sheet: &Sheet,
        rows: &[u32],
        columns: &[u32],
        source_rows: u32,
        source_columns: u32,
    ) -> Result<Vec<bool>> {
        let width = columns.len();
        let scalar = source_rows == 1 && source_columns == 1;
        let mut targets = vec![true; rows.len() * width];
        let blank = |offset: usize, col: u32| {
            let r = offset % source_rows as usize;
            let c = (col % source_columns) as usize;
            match self {
                Self::Cells(copy, _) => copy.cells[
                    self.source_index(r as u32, c as u32, source_rows, source_columns) as usize
                ].value.is_empty(),
                Self::Plain(text, _) => text[r][c].is_empty(),
            }
        };
        if matches!(self, Self::Plain(_, true) | Self::Cells(_, PastePart::NonBlankValue)) {
            for (i, target) in targets.iter_mut().enumerate() {
                *target = !blank(i / width, (i % width) as u32);
            }
        }
        let positions = |(a, b, z, d): PrintArea| {
            let first = rows.partition_point(|&r| r < a);
            let end = rows.partition_point(|&r| r <= z);
            let left = columns.partition_point(|&c| c < b);
            let right = columns.partition_point(|&c| c <= d);
            (first..end).flat_map(move |offset| (left..right).map(move |col| (offset, col)))
        };
        for area @ (top, start, _, _) in merge_ranges(sheet)? {
            let includes_anchor = columns.binary_search(&start).is_ok() && rows.binary_search(&top).is_ok();
            for (offset, col) in positions(area) {
                if (rows[offset], columns[col]) == (top, start) {
                    continue;
                }
                let target = &mut targets[offset * width + col];
                if *target && !(scalar && includes_anchor) && !blank(offset, col as u32) {
                    return Err(format!(
                        "結合セル {}:{} に複数の値や途中からの貼り付けはできません",
                        address(top, start), address(area.2, area.3)
                    ));
                }
                *target = false;
            }
        }
        for &area in sheet.result_ranges.values() {
            if positions(area)
                .any(|(offset, col)| targets[offset * width + col])
            {
                sheet.check_result_range(area)?;
            }
        }
        Ok(targets)
    }

    fn apply(
        &self,
        document: &mut Document,
        sheet: usize,
        selection: PrintArea,
        visible_rows: Option<&std::collections::BTreeSet<u32>>,
        only_visible: bool,
    ) -> Result<Option<PrintArea>> {
        let limits = document.sheet_cell_limits();
        if only_visible || visible_rows.is_some() {
            validate_bounds(selection, limits)?;
        } else {
            validate(selection, limits)?;
        }
        let (top, left, bottom, right) = selection;
        let (source_rows, source_columns) = match self {
            Self::Cells(copy, PastePart::TransposedValue) => (copy.area.3 - copy.area.1 + 1, copy.area.2 - copy.area.0 + 1),
            Self::Cells(copy, _) => (copy.area.2 - copy.area.0 + 1, copy.area.3 - copy.area.1 + 1),
            Self::Plain(rows, _) => (rows.len() as u32, rows[0].len() as u32),
        };
        let values = !matches!(self, Self::Cells(_, PastePart::Style | PastePart::Layout | PastePart::Formula { .. } | PastePart::FormulaFormat { .. }));
        let (top, left, bottom, right) = if values && source_rows == 1 && source_columns == 1
            && top == bottom && left == right
            && let Some((row, col, _, _)) = sheets(document)?.get(sheet)
                .and_then(|s| s.merged_area_at(top, left))
        {
            if visible_rows.is_some_and(|visible| !visible.contains(&row)) {
                return Err("結合セルの先頭行が絞り込みで非表示です".into());
            }
            (row, col, row, col)
        } else {
            selection
        };
        let single = top == bottom && left == right;
        let (rows, columns) = if only_visible {
            let target = sheets(document)?.get(sheet).ok_or("シートがありません")?;
            visible_destinations(target, (top, left, bottom, right), limits,
                visible_rows, source_rows, source_columns)?
        } else {
            let (rows, right) = if single {
                let rows = if let Some(visible) = visible_rows {
                    visible_paste_rows(visible, top, limits.0, source_rows as usize)?
                } else {
                    (top..top + source_rows).collect()
                };
                (rows, left + source_columns - 1)
            } else {
                let rows: Vec<_> = match visible_rows {
                    Some(visible) => visible.range(top..=bottom).copied().collect(),
                    None => (top..=bottom).collect(),
                };
                if rows.is_empty()
                    || rows.len() as u32 % source_rows != 0
                    || (right - left + 1) % source_columns != 0
                {
                    return Err("貼り付け範囲をコピー元の行数・列数の倍数にしてください".into());
                }
                (rows, right)
            };
            let last = if visible_rows.is_some() {
                top + rows.len() as u32 - 1
            } else {
                *rows.last().unwrap()
            };
            validate((top, left, last, right), limits)?;
            (rows, (left..=right).collect())
        };
        let left = columns[0];
        let right = *columns.last().unwrap();
        let area = (rows[0], left, *rows.last().unwrap(), right);
        let mut formulas = match self {
            Self::Cells(copy, PastePart::Formula { same_document } | PastePart::FormulaFormat { same_document }) => {
                copy.formula_inputs(document, sheet, &rows, &columns, *same_document)?
            }
            _ => Vec::new(),
        }.into_iter();
        let Content::Sheets(sheets) = &mut document.content else {
            return Ok(None);
        };
        let Some(sheet) = sheets.get_mut(sheet) else {
            return Ok(None);
        };
        let dates = match self {
            Self::Cells(copy, PastePart::Value | PastePart::ValueFormat | PastePart::NonBlankValue | PastePart::TransposedValue) => copy.converted_dates(document.date_system, true)?,
            _ => Default::default(),
        };
        let targets = if values {
            let targets = self.value_targets(sheet, &rows, &columns, source_rows, source_columns)?;
            let width = columns.len();
            let mut remaining = MAX_PASTE_INPUT;
            for (i, &write) in targets.iter().enumerate() {
                if !write {
                    continue;
                }
                let index = self.source_index(
                    (i / width) as u32, (i % width) as u32, source_rows, source_columns,
                ) as usize;
                let bytes = match self {
                    Self::Plain(data, _) => {
                        let cols = source_columns as usize;
                        let text = &data[index / cols][index % cols];
                        text.len() + usize::from(!plain_unquoted(text))
                    }
                    Self::Cells(copy, _) => {
                        let cell = &copy.cells[index];
                        match cell.value_type {
                            2 => cell.value.len() + 1,
                            1 => dates.get(&index).unwrap_or(&cell.value).len(),
                            4 | 16 => cell.value.len(),
                            _ => 0,
                        }
                    }
                };
                charge_paste_input(&mut remaining, bytes)?;
            }
            Some(targets)
        } else {
            None
        };
        if sheet.cells_protected() {
            if matches!(self, Self::Cells(_, PastePart::Style | PastePart::Layout | PastePart::ValueFormat | PastePart::FormulaFormat { .. })) {
                return Err("保護されたシートには書式を貼り付けられません".into());
            }
            for (offset, &row) in rows.iter().enumerate() {
                for (x, &col) in columns.iter().enumerate() {
                    let i = offset * columns.len() + x;
                    if targets.as_ref().is_none_or(|mask| mask[i]) {
                        sheet.check_cell_write(row, col)?;
                    }
                }
            }
        }
        let default_style = Cell::default().style;
        let mut changed = false;
        if let Self::Cells(copy, PastePart::Layout) = self {
            use crate::sheet_edit::Axis::{Column, Row};
            // Use exactly the same visible row mapping as the style pass.
            // Validate both axes before changing any dimension.
            let heights = copy.dimension_updates(sheet, Row, rows.iter().copied())?;
            let widths = copy.dimension_updates(sheet, Column, columns.iter().copied())?;
            changed = !heights.is_empty() || !widths.is_empty();
            for (row, height) in heights {
                sheet.heights.insert(row, height);
                sheet.automatic_row_heights.remove(&row);
            }
            for (column, width) in widths {
                sheet.widths.insert(column, width);
                sheet.automatic_column_widths.remove(&column);
            }
        }
        for (offset, row) in rows.into_iter().enumerate() {
            for (x, &column) in columns.iter().enumerate() {
                if let Some(mask) = &targets
                    && !mask[offset * columns.len() + x]
                {
                    continue;
                }
                let index = self.source_index(offset as u32, x as u32, source_rows, source_columns);
                match self {
                    Self::Cells(copy, PastePart::Style | PastePart::Layout) => {
                        let source = &copy.cells[index as usize];
                        if sheet.cell_style(row, column).unwrap_or(&default_style) != &source.style
                        {
                            sheet
                                .ensure_cell(row, column)
                                .style
                                .clone_from(&source.style);
                            if source.style.wrap {
                                sheet.track_cell_autofit_row(row, column);
                            }
                            changed = true;
                        }
                    }
                    _ => {
                        let input = match self {
                            Self::Plain(rows, _) => {
                                let text = &rows[(index / source_columns) as usize]
                                    [(index % source_columns) as usize];
                                plain_value_input(text)
                            }
                            Self::Cells(_, PastePart::Formula { .. } | PastePart::FormulaFormat { .. }) => {
                                formulas.next().expect("one input per target cell")
                            }
                            Self::Cells(copy, _) => {
                                let source = &copy.cells[index as usize];
                                match source.value_type {
                                    2 => format!("'{}", source.value),
                                    1 => dates.get(&(index as usize)).unwrap_or(&source.value).clone(),
                                    4 | 16 => source.value.clone(),
                                    _ => String::new(),
                                }
                            }
                        };
                        let format = match self {
                            Self::Cells(copy, PastePart::ValueFormat | PastePart::FormulaFormat { .. }) => {
                                Some(&copy.cells[index as usize].style.number_format)
                            }
                            _ => None,
                        };
                        let format_changed = format.is_some_and(|code| {
                            sheet.cell_style(row, column).unwrap_or(&default_style).number_format != *code
                        });
                        if format_changed || sheet.cell(row, column)
                            .map_or(!input.is_empty(), |cell| cell.input != input)
                        {
                            let cell = sheet.ensure_cell(row, column);
                            cell.set_input(input);
                            if let Some(code) = format {
                                cell.style.number_format.clone_from(code);
                            }
                            if cell.style.wrap {
                                sheet.track_cell_autofit_row(row, column);
                            }
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            document.dirty = true;
        }
        Ok(changed.then_some(area))
    }
}

#[test]
fn wrapped_cells_fit_after_copy_partial_paste_move_and_sort() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    let text = "東京\n丸の内";
    let cell = sheet.ensure_cell(1, 2);
    cell.input = text.into();
    cell.style.wrap = true;
    sheet.ensure_cell(3, 2).style.wrap = true;
    sheet.ensure_cell(4, 2).input = text.into();
    sheet.ensure_cell(5, 1).input = "2".into();
    sheet.ensure_cell(6, 1).input = "1".into();
    sheet.ensure_cell(6, 2).input = "大阪".into();
    doc.recalculate();
    let copy = CopyBuffer::copy(&doc, 0, (1, 2, 1, 2)).unwrap();
    copy.paste(&mut doc, 0, (2, 2), true).unwrap();
    copy.paste_part(&mut doc, 0, (3, 2, 3, 2), PastePart::Value, None).unwrap();
    copy.paste_part(&mut doc, 0, (4, 2, 4, 2), PastePart::Style, None).unwrap();
    move_range(&mut doc, 0, (1, 2, 1, 2), (5, 2)).unwrap();
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    crate::cells::refresh_automatic_dimensions(&mut ss[0], &mut crate::layout::TextEngine::default()).unwrap();
    for row in 2..=5 {
        assert!(ss[0].row_height(row) > ss[0].default_row_height, "row {row}");
    }
    sorting::apply(&mut doc, 0, (5, 1, 6, 2), sorting::Options {
        column: 1, ascending: true, header: false,
    }).unwrap();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].cells["B6"].display, text);
    assert!(ss[0].row_height(6) > ss[0].row_height(5));
}

#[test]
fn transpose_values_tiles_visible_rows_and_checks_the_rotated_merge_follower() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    for (r, c, input) in [(1, 1, "=2+3"), (1, 3, "7"), (2, 1, "8"), (2, 2, "9"), (2, 3, "10")] {
        ss[0].ensure_cell(r, c).input = input.into();
    }
    ss[0].ensure_cell(4, 1).input = "保持".into();
    ss[0].merges.push("A4:B4".into());
    doc.recalculate();
    let copy = CopyBuffer::copy(&doc, 0, (1, 1, 2, 3)).unwrap();
    let part = PastePart::TransposedValue;
    assert!(copy.paste_part(&mut doc, 0, (4, 1, 4, 1), part, None).is_err());
    let visible = [5, 7, 8].into_iter().collect();
    copy.paste_part(&mut doc, 0, (5, 1, 8, 4), part, Some(&visible)).unwrap();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    let input = |r, c| ss[0].cell(r, c).map_or("", |cell| cell.input.as_str());
    assert_eq!(input(4, 1), "保持");
    for col in [1, 3] {
        assert_eq!([input(5, col), input(6, col), input(7, col), input(8, col)], ["5", "", "", "7"]);
        assert_eq!([input(5, col + 1), input(7, col + 1), input(8, col + 1)], ["8", "9", "10"]);
    }
}

#[test]
fn internal_paste_converts_dates_and_frozen_results_but_keeps_formulas_and_times() {
    use crate::date_format::DateSystem;
    let mut source = Document::new(Kind::Spreadsheet);
    source.date_system = DateSystem::Excel1904;
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    for (col, input, format) in [
        (1, "0.5", "yyyy-mm-dd hh:mm"),
        (2, "=A1+1", "yyyy-mm-dd hh:mm"),
        (3, "0.5", "hh:mm"),
        (4, "2.5", "[h]:mm"),
        (5, "100", "#,##0"),
        (6, "'12345", "yyyy-mm-dd"),
    ] {
        let cell = ss[0].ensure_cell(1, col);
        cell.input = input.into();
        cell.style.number_format = format.into();
    }
    source.recalculate();
    let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 6)).unwrap();
    let mut dest = Document::new(Kind::Spreadsheet);
    copy.paste(&mut dest, 0, (2, 1), false).unwrap();
    dest.dirty = false;
    copy.paste_part(&mut dest, 0, (20, 1, 20, 1), PastePart::ValueFormat, None).unwrap();
    assert!(dest.dirty);
    dest.dirty = false;
    copy.paste_part(&mut dest, 0, (21, 1, 21, 1), PastePart::FormulaFormat { same_document: false }, None).unwrap();
    assert!(dest.dirty);
    copy.paste_part(&mut dest, 0, (3, 1, 4, 6), PastePart::Value, None).unwrap();
    copy.paste_part(&mut dest, 0, (12, 1, 12, 1), PastePart::TransposedValue, None).unwrap();
    copy.paste_transposed(&mut dest, 0, (6, 1, 6, 1), (6, 1), false, None).unwrap();
    dest.recalculate();
    let Content::Sheets(ss) = &dest.content else { unreachable!() };
    let cell = |r, c| ss[0].cell(r, c).unwrap();
    assert_eq!(cell(2, 2).input, "=A2+1");
    assert_eq!(cell(6, 1).input, "1462.5");
    assert_eq!(cell(13, 1).input, "1463.5");
    assert_eq!(cell(20, 2).input, "1463.5");
    assert_eq!(cell(21, 2).input, "=A21+1");
    for row in [20, 21] {
        for col in 1..=6 {
            assert_eq!(cell(row, col).display, cell(2, col).display);
        }
    }
    for col in 1..=6 {
        assert_eq!(cell(2, col).display, copy.cells[col as usize - 1].display);
    }
    for row in [3, 4] {
        for (i, expected) in ["1462.5", "1463.5", "0.5", "2.5", "100", "'12345"].iter().enumerate() {
            assert_eq!(cell(row, i as u32 + 1).input, *expected);
        }
    }
    let back = CopyBuffer::copy(&dest, 0, (2, 1, 2, 1)).unwrap();
    back.paste(&mut source, 0, (5, 1), false).unwrap();
    let Content::Sheets(ss) = &source.content else { unreachable!() };
    assert_eq!(ss[0].cell(5, 1).unwrap().input, "0.5");
}

#[test]
fn out_of_epoch_dates_abort_the_entire_paste() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    ss[0].ensure_cell(1, 1).input = "42".into();
    let date = ss[0].ensure_cell(1, 2);
    date.input = "1461".into();
    date.style.number_format = "yyyy-mm-dd".into();
    source.recalculate();
    let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 2)).unwrap();
    let mut dest = Document::new(Kind::Spreadsheet);
    dest.date_system = crate::date_format::DateSystem::Excel1904;
    assert!(copy.paste(&mut dest, 0, (1, 1), false).is_err());
    assert!(copy.paste_part(&mut dest, 0, (1, 1, 1, 1), PastePart::Value, None).is_err());
    let Content::Sheets(ss) = &dest.content else { unreachable!() };
    assert!(ss[0].cell(1, 1).is_none());
}

#[test]
fn paste_formulas_rebases_visible_rows_and_preserves_target_styles() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.ensure_cell(1, 1).input = "10".into();
    sheet.ensure_cell(2, 1).input = "3".into();
    let formula = sheet.ensure_cell(2, 2);
    formula.input = "=A2*$A$1".into();
    formula.style.bold = true;
    for row in 4..=6 {
        let cell = sheet.ensure_cell(row, 4);
        cell.style.italic = true;
        cell.style.number_format = "0.00".into();
        cell.input = "99".into();
    }
    doc.recalculate();
    let copy = CopyBuffer::copy(&doc, 0, (2, 1, 2, 2)).unwrap();
    let visible = [4, 6].into_iter().collect();
    let part = PastePart::Formula { same_document: true };
    copy.paste_part(&mut doc, 0, (4, 3, 6, 4), part, Some(&visible)).unwrap();
    doc.recalculate();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].cell(5, 4).unwrap().input, "99");
    for row in [4, 6] {
        let cell = ss[0].cell(row, 4).unwrap();
        assert_eq!(cell.input, format!("=C{row}*$A$1"));
        assert_eq!(cell.display, "30.00");
        assert!(cell.style.italic && !cell.style.bold);
    }
}

#[test]
fn formula_paste_rejects_cross_book_sheet_links_before_writing_constants() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let name = ss[0].name.clone();
    ss[0].ensure_cell(1, 1).input = "10".into();
    ss[0].ensure_cell(1, 2).input = format!("='{name}'!A1");
    doc.recalculate();
    let copy = CopyBuffer::copy(&doc, 0, (1, 1, 1, 2)).unwrap();
    let mut dest = Document::new(Kind::Spreadsheet);
    let part = PastePart::Formula { same_document: false };
    assert!(copy.paste_part(&mut dest, 0, (2, 1, 2, 1), part, None).is_err());
    let Content::Sheets(ss) = &dest.content else { unreachable!() };
    assert!(ss[0].cell(2, 1).is_none());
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
        copy.paste_part(&mut document, 0, (1, 2, 1, 2), PastePart::Value, None)
            .unwrap().is_some()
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
fn transpose_visible_cells_between_books() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else { unreachable!() };
    let sheet = &mut sheets[0];
    sheet.merges.push("B3:C3".into());
    let title = sheet.ensure_cell(3, 2);
    title.input = "東京".into();
    title.original_input = Some(title.input.clone());
    title.phonetic_text = Some("とうきょう".into());
    title.style.fill = Some([11, 22, 33]);
    sheet.ensure_cell(6, 4).input = "=C6+$A$1".into();
    for range in ["C4:D6", "B4:B5"] {
        sheet.conditional_rules.push(ConditionalRule {
            range: range.into(),
            kind: "expression".into(),
            formulas: vec!["C4>$A$1".into()],
            format: DifferentialStyle {
                fill: Some([77, 88, 99]),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    source.recalculate();
    let visible = [3, 6].into_iter().collect();
    let copy = CopyBuffer::copy_visible(&source, 0, (3, 2, 6, 4), Some(&visible)).unwrap();
    let mut dest = Document::new(Kind::Spreadsheet);
    let area = copy.paste_transposed(&mut dest, 0, (2, 5, 2, 5), (2, 5), false, None).unwrap();
    assert_eq!(area, (2, 5, 4, 6));
    let Content::Sheets(sheets) = &dest.content else { unreachable!() };
    assert_eq!(sheets[0].merges, ["E2:E3"]);
    let rules = &sheets[0].conditional_rules;
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].range, "F3:F4");
    assert_eq!(rules[0].formulas, ["F3>$A$1"]);
    assert_eq!(rules[0].format.fill, Some([77, 88, 99]));
    let title = sheets[0].cell(2, 5).unwrap();
    assert_eq!(title.phonetic_text.as_deref(), Some("とうきょう"));
    assert_eq!(title.style.fill, Some([11, 22, 33]));
    assert_eq!(sheets[0].cell(4, 6).unwrap().input, "=E4+$A$1");
}

#[test]
fn transpose_external_table_preserves_literal_values() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let at = (1, 1, 1, 1);
    assert!(paste_plain_transposed(&mut doc, 0, at, "a\tb\nc", None).is_err());
    let area = paste_plain_transposed(&mut doc, 0, at, "1\t=1+1\t3\n004\t5\t東京", None).unwrap();
    assert_eq!(area, Some((1, 1, 3, 2)));
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    assert_eq!(sheets[0].cell(2, 1).unwrap().display, "=1+1");
    assert_eq!(sheets[0].cell(1, 2).unwrap().display, "004");
    assert_eq!(sheets[0].cell(3, 2).unwrap().display, "東京");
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
            .paste_part(&mut document, 0, (1, 2, 1, 2), PastePart::Value, None)
            .unwrap();
        styles
            .paste_part(&mut document, 0, (1, 3, 1, 3), PastePart::Style, None)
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
fn layout_paste_checks_both_axes_before_applying_filtered_repeats() {
    let mut document = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut document.content else { unreachable!() };
    sheets[0].heights.insert(1, 33.);
    sheets[0].widths.insert(1, 81.);
    sheets[0].ensure_cell(1, 1).style.bold = true;
    let mut copy = CopyBuffer::copy(&document, 0, (1, 1, 1, 1)).unwrap();
    let visible = [3, 5].into_iter().collect();
    let paste = |doc: &mut Document, src: &CopyBuffer| {
        src.paste_part(doc, 0, (3, 3, 5, 4), PastePart::Layout, Some(&visible))
    };
    copy.column_widths[0] = f32::NAN;
    assert!(paste(&mut document, &copy).is_err());
    let Content::Sheets(sheets) = &mut document.content else { unreachable!() };
    assert!(!sheets[0].heights.contains_key(&3));
    assert!(sheets[0].cell(3, 3).is_none());
    copy.column_widths[0] = 81.;
    sheets[0].extended_sheet_lock = true;
    assert!(paste(&mut document, &copy).is_err());
    let Content::Sheets(sheets) = &mut document.content else { unreachable!() };
    assert!(!sheets[0].widths.contains_key(&3));
    sheets[0].extended_sheet_lock = false;
    assert_eq!(paste(&mut document, &copy).unwrap(), Some((3, 3, 5, 4)));
    let Content::Sheets(sheets) = &document.content else { unreachable!() };
    assert_eq!(sheets[0].heights[&5], 33.);
    assert_eq!(sheets[0].widths[&4], 81.);
    assert!(sheets[0].cells["D5"].style.bold);
    assert!(!sheets[0].heights.contains_key(&4));
    assert!(sheets[0].cell(4, 4).is_none());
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
        copy.paste_part(&mut document, 0, (2, 2, 3, 2), PastePart::Style, None)
            .unwrap().is_some()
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
            .paste_part(&mut document, 0, (1, 2, 1, 2), PastePart::Style, None)
            .unwrap().is_some()
    );
    assert!(
        copy.paste_part(&mut document, 0, (1, 3, 1, 3), PastePart::Style, None)
            .unwrap().is_some()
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
fn protected_copy_freezes_only_hidden_formulas_and_preserves_text_types() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.extended_sheet_lock = true;
    for (col, input) in [(1, "=123+456"), (2, r#"="=A1""#), (3, "=A1+1")] {
        let cell = sheet.ensure_cell(1, col);
        cell.input = input.into();
        cell.original_input = Some(input.into());
        cell.style.formula_hidden = col != 3;
    }
    doc.recalculate();
    let area = (1, 1, 1, 3);
    assert!(CopyBuffer::copy_selection(&doc, 0, area, None, true).is_err());
    let copy = CopyBuffer::copy_selection(&doc, 0, area, None, false).unwrap();
    assert!(!copy.html("test").contains("123+456"));
    assert!(!copy.text().contains("123+456"));
    assert_eq!(copy.cells[0].original_input, None);
    let mut out = Document::new(Kind::Spreadsheet);
    copy.paste(&mut out, 0, (2, 1), false).unwrap();
    copy.paste_part(&mut out, 0, (3, 1, 3, 1), PastePart::Formula { same_document: false }, None).unwrap();
    out.recalculate();
    for row in [2, 3] {
        let sheet = &sheets(&out).unwrap()[0];
        assert_eq!(sheet.cell(row, 1).unwrap().input, "579");
        assert_eq!(sheet.cell(row, 2).unwrap().input, "'=A1");
        assert_eq!(sheet.cell(row, 3).unwrap().input, format!("=A{row}+1"));
    }
    assert_eq!(sheets(&doc).unwrap()[0].cells["A1"].input, "=123+456");
}

#[test]
fn protected_array_copy_keeps_all_results_without_recreating_an_anchor() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.sheet_protection = Some([1, 0, 0, 0]);
    sheet.ensure_cell(1, 1).input = r#"={"001";"=A1"}"#.into();
    sheet.ensure_cell(1, 2).input = "=C1:C2*10".into();
    sheet.ensure_cell(2, 2).input = "30".into();
    sheet.ensure_cell(1, 3).input = "2".into();
    sheet.ensure_cell(2, 3).input = "3".into();
    for col in [1, 2] {
        sheet.ensure_cell(1, col).style.formula_hidden = true;
    }
    attach_array(sheet, (1, 2, 2, 2)).unwrap();
    doc.recalculate();
    let copy = CopyBuffer::copy(&doc, 0, (1, 1, 2, 2)).unwrap();
    assert!(copy.spill_anchors.is_empty() && copy.arrays.is_empty());
    let mut out = Document::new(Kind::Spreadsheet);
    copy.paste_transposed(&mut out, 0, (1, 1, 1, 1), (1, 1), false, None).unwrap();
    let cells = &sheets(&out).unwrap()[0].cells;
    for (key, value) in [("A1", "'001"), ("B1", "'=A1"), ("A2", "20"), ("B2", "30")] {
        assert_eq!(cells[key].input, value, "{key}");
    }
}

#[test]
fn partial_spill_copies_keep_typed_values_and_complete_copies_recalculate() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].ensure_cell(1, 1).input = "=LARGE({10,20,30},{1;2;3})".into();
    ss[0].ensure_cell(2, 1).style.bold = true;
    ss[0].ensure_cell(1, 2).input = r#"={"地域";"001";"=A1"}"#.into();
    doc.recalculate();
    let partial = (2, 1, 3, 2);
    let copied = CopyBuffer::copy(&doc, 0, partial).unwrap();
    assert!(CopyBuffer::copy_selection(&doc, 0, partial, None, true).is_err());
    assert!(move_range(&mut doc, 0, partial, (6, 1)).is_err());
    copied.paste(&mut doc, 0, (6, 1), true).unwrap();
    let all = CopyBuffer::copy(&doc, 0, (1, 1, 3, 1)).unwrap();
    all.paste(&mut doc, 0, (1, 4), true).unwrap();
    all.paste_transposed(&mut doc, 0, (9, 1, 9, 1), (9, 1), true, None).unwrap();
    move_range(&mut doc, 0, (1, 1, 3, 1), (2, 1)).unwrap();
    assert_eq!(sheets(&doc).unwrap()[0].cells["A4"].number(), Some(10.));
    move_range(&mut doc, 0, (2, 1, 4, 1), (1, 1)).unwrap();
    let filtered = CopyBuffer::copy_selection(&doc, 0, (1, 1, 3, 1),
        Some(&[1, 3].into_iter().collect()), false).unwrap();
    filtered.paste(&mut doc, 0, (6, 4), true).unwrap();
    doc.recalculate();
    let mut saved = formats::xlsx::read(formats::xlsx::write(&doc).unwrap()).unwrap();
    saved.recalculate();
    for book in [&doc, &saved] {
        let sheet = &sheets(book).unwrap()[0];
        assert!(sheet.cells["A6"].style.bold);
        assert_eq!(sheet.cells["A6"].number(), Some(20.));
        assert_eq!(sheet.cells["A7"].number(), Some(10.));
        assert_eq!(sheet.cells["B6"].display, "001");
        assert_eq!(sheet.cells["B7"].display, "=A1");
        assert_eq!(sheet.cells["B7"].value_type, 2);
        assert!(sheet.cells["D1"].input.starts_with("=LARGE("));
        assert_eq!(sheet.cells["D3"].number(), Some(10.));
        assert_eq!(sheet.cells["D6"].input, "30");
        assert_eq!(sheet.cells["D7"].input, "10");
        assert!(!sheet.spill_ranges.contains_key("D6"));
        assert!(sheet.cells["A9"].input.starts_with("=TRANSPOSE("));
        assert_eq!(sheet.cells["B9"].number(), Some(20.));
        assert_eq!(sheet.cells["C9"].number(), Some(10.));
        assert!(sheet.cell(10, 1).is_none_or(|c| c.display.is_empty()));
    }
}

#[test]
fn fixed_arrays_survive_repeated_copies_moves_and_reopening() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(book) = &mut doc.content else { unreachable!() };
    let sheet = &mut book[0];
    for r in 1..=6 {
        sheet.ensure_cell(r, 1).input = r.to_string();
    }
    sheet.ensure_cell(1, 2).input = "=A1:A2*10".into();
    sheet.ensure_cell(2, 2).input = "20".into();
    sheet.ensure_cell(1, 4).input = "=B2".into();
    attach_array(sheet, (1, 2, 2, 2)).unwrap();
    doc.recalculate();
    let partial = CopyBuffer::copy(&doc, 0, (1, 2, 1, 2)).unwrap();
    assert!(partial.paste(&mut doc, 0, (5, 2), true).is_err());
    assert!(move_range(&mut doc, 0, (2, 2, 2, 2), (5, 2)).is_err());
    let copy = CopyBuffer::copy(&doc, 0, (1, 2, 2, 2)).unwrap();
    copy.paste_in_selection(&mut doc, 0, (3, 2, 6, 2), (3, 2), true, None).unwrap();
    assert_eq!(sheets(&doc).unwrap()[0].cells["B6"].value, "60");
    assert_eq!(sheets(&doc).unwrap()[0].cells["B3"].input, "=A3:A4*10");
    assert!(move_range(&mut doc, 0, (1, 2, 2, 2), (2, 2)).is_err());
    let path = std::env::temp_dir().join(format!("wxele-array-move-{}.xlsx", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    move_range(&mut doc, 0, (1, 2, 2, 2), (1, 3)).unwrap();
    move_range(&mut doc, 0, (1, 1, 2, 1), (1, 5)).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let sheet = &sheets(&reopened).unwrap()[0];
    assert_eq!(sheet.result_ranges["C1"], (1, 3, 2, 3));
    assert_eq!(sheet.result_ranges.len(), 3);
    assert_eq!(sheet.cells["C1"].input, "=E1:E2*10");
    assert_eq!(sheet.cells["D1"].input, "=C2");
    assert_eq!(sheet.cells["D1"].value, "20");
    assert_eq!(sheet.cells["B6"].value, "60");
}

#[test]
fn repeated_values_check_expanded_size_before_any_write() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].ensure_cell(1, 1).input = "元の値".into();
    let text = "日本語".repeat(114);
    let error = paste_plain_values(&mut doc, 0, (1, 1, 65536, 1), &text, None).unwrap_err();
    assert!(error.to_string().contains("64 MiB"));
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].cell(1, 1).unwrap().input, "元の値");
    assert!(ss[0].cell(2, 1).is_none());
    let mut remaining = MAX_PASTE_INPUT;
    charge_paste_input(&mut remaining, MAX_PASTE_INPUT).unwrap();
    assert!(charge_paste_input(&mut remaining, 1).is_err());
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
        copy.paste_in_selection(&mut document, 0, (2, 1, 4, 2), (4, 2), true, None)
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
fn single_label_fill_respects_padding_direction_and_copy_mode() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let labels = ["商品009", "第０９号", "ID-2026-099", "'001", "12", "2026年3月31日", "5個"];
    for (row, label) in labels.iter().enumerate() {
        sheets[0].ensure_cell(row as u32 + 1, 2).input = label.to_string();
    }
    doc.recalculate();
    let buffer = CopyBuffer::copy(&doc, 0, (1,2,7,2)).unwrap();
    buffer.fill_into(&mut doc, 0, (1,1,7,1), false).unwrap();
    buffer.fill_into(&mut doc, 0, (1,3,7,4), false).unwrap();
    buffer.fill_into(&mut doc, 0, (1,5,7,5), true).unwrap();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let cells = &sheets[0].cells;
    for (key, text) in [
        ("A1","商品008"), ("C1","商品010"), ("D1","商品011"),
        ("A2","第０８号"), ("C2","第１０号"), ("D3","ID-2026-101"),
    ] {
        assert_eq!(cells[key].input, text);
    }
    for row in 1..=7 {
        let seed = &cells[&format!("B{row}")].input;
        assert_eq!(&cells[&format!("E{row}")].input, seed);
        if row >= 4 {
            assert_eq!(&cells[&format!("C{row}")].input, seed);
        }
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

fn validate_bounds((a, b, z, d): PrintArea, (last_row, last_col): (u32, u32)) -> Result<()> {
    if a == 0 || b == 0 || z < a || d < b || z > last_row || d > last_col {
        return Err(format!(
            "選択範囲がシートの上限（{}）を超えています",
            address(last_row, last_col)
        ));
    }
    Ok(())
}

// Split tiles wherever either axis skips cells or the source wraps.
// Each tuple is (destination start, source start, source end).
fn paste_runs(source: &[u32], targets: &[u32], phase: u32) -> Vec<(u32, u32, u32)> {
    let mut runs: Vec<(u32, u32, u32)> = Vec::new();
    for (offset, &target) in targets.iter().enumerate() {
        let src = source[(offset + phase as usize) % source.len()];
        if let Some((first, start, end)) = runs.last_mut()
            && *end + 1 == src && *first + (src - *start) == target
        {
            *end = src;
        } else {
            runs.push((target, src, src));
        }
    }
    runs
}

fn row_bands(rows: &[u32], left: u32, right: u32) -> Vec<PrintArea> {
    let mut bands: Vec<PrintArea> = Vec::new();
    for &row in rows {
        if let Some(last) = bands.last_mut()
            && last.2 + 1 == row
        {
            last.2 = row;
        } else {
            bands.push((row, left, row, right));
        }
    }
    bands
}

fn validate(area: PrintArea, limits: (u32, u32)) -> Result<()> {
    validate_bounds(area, limits)?;
    let (a, b, z, d) = area;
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
fn check_spill_move(sheet: &Sheet, area: PrintArea, vacated: Option<PrintArea>) -> Result<()> {
    if let Some(&group) = sheet.spill_ranges.values()
        .find(|&&group| overlaps(area, group) && !contains(area, group)
            && !vacated.is_some_and(|source| contains(source, group)))
    {
        return Err(format!("{} は動的配列です。範囲全体を移動するか、必要な値をコピーしてください",
            rect_text(group)));
    }
    Ok(())
}

// A spill follower has no input of its own. When a selection omits part of
// the result, snapshot only the visible values, including numeric text.
fn freeze_result(cell: &mut Cell) {
    cell.input = match cell.value_type {
        2 => format!("'{}", cell.value),
        1 | 4 | 16 => cell.value.clone(),
        _ => String::new(),
    };
    // A pasted constant must not reuse the original formula XML on save.
    cell.original_input = None;
    cell.source_address = None;
    cell.source_sheet_part = None;
}

fn hidden_anchor(sheet: &Sheet, row: u32, col: u32) -> bool {
    sheet.cells_protected() && sheet.cell(row, col).is_some_and(|cell| cell.style.formula_hidden)
}

fn snapshot_partial_spills(
    sheet: &Sheet, area: PrintArea, rows: &[u32], columns: &[u32], cells: &mut [Cell],
) -> Vec<usize> {
    let mut anchors = Vec::new();
    let width = columns.len();
    for &group @ (top, left, bottom, right) in sheet.spill_ranges.values() {
        if !overlaps(area, group) {
            continue;
        }
        let first = rows.partition_point(|&row| row < top);
        let end = rows.partition_point(|&row| row <= bottom);
        let x = columns.partition_point(|&c| c < left);
        let y = columns.partition_point(|&c| c <= right);
        if first == end || x == y {
            continue;
        }
        let hidden = hidden_anchor(sheet, top, left);
        if !hidden && contains(area, group) && end - first == (bottom - top + 1) as usize
            && y - x == (right - left + 1) as usize
        {
            anchors.push(first * width + x);
            continue;
        }
        // Copying just the anchor is the usual way to reuse a formula.
        if !hidden && rows[first] == top && columns[x] == left && end == first + 1 && y == x + 1 {
            anchors.push(first * width + x);
            continue;
        }
        for index in first..end {
            for col in x..y {
                let cell = &mut cells[index * width + col];
                freeze_result(cell);
            }
        }
    }
    anchors
}

fn rect_text((a, b, z, d): PrintArea) -> String {
    format!("{}:{}", address(a, b), address(z, d))
}
pub(crate) fn merge_ranges(s: &Sheet) -> Result<Vec<PrintArea>> {
    s.merges
        .iter()
        .map(|m| range(m).ok_or_else(|| "結合範囲が不正です".into()))
        .collect()
}
fn clipboard_spans(area: PrintArea, merges: &[PrintArea]) -> Vec<Option<(usize, usize)>> {
    let height = (area.2 - area.0 + 1) as usize;
    let width = (area.3 - area.1 + 1) as usize;
    let mut spans = vec![Some((1, 1)); height * width];
    for &(top, left, bottom, right) in merges {
        let first_row = (top - area.0) as usize;
        let first_col = (left - area.1) as usize;
        let rows = (bottom - top + 1) as usize;
        let cols = (right - left + 1) as usize;
        let row_starts = (first_row..first_row + rows).map(|row| row * width + first_col);
        if row_starts.clone().any(|start| {
            spans[start..start + cols]
                .iter()
                .any(|span| *span != Some((1, 1)))
        }) {
            continue;
        }
        for start in row_starts {
            spans[start..start + cols].fill(None);
        }
        spans[first_row * width + first_col] = Some((rows, cols));
    }
    spans
}

pub(crate) fn field_text(value: &str) -> String {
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
        area: PrintArea,
        limits: (u32, u32),
    ) -> Result<PrintArea> {
        Self::expand_visible(sheet, area, limits, None, None)
    }

    fn expand_visible(
        sheet: &Sheet, mut area: PrintArea, limits: (u32, u32),
        visible: Option<&std::collections::BTreeSet<u32>>,
        excluded: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<PrintArea> {
        let check = if visible.is_some() || excluded.is_some() { validate_bounds } else { validate };
        check(area, limits)?;
        let merges = merge_ranges(sheet)?;
        loop {
            let old = area;
            for &m in &merges {
                if overlaps(area, m)
                    && visible.is_none_or(|rows| rows.range(area.0.max(m.0)..=area.2.min(m.2)).next().is_some())
                    && excluded.is_none_or(|rows| {
                        (area.0.max(m.0)..=area.2.min(m.2)).any(|r| !rows.contains(&r))
                    })
                {
                    area = (
                        area.0.min(m.0),
                        area.1.min(m.1),
                        area.2.max(m.2),
                        area.3.max(m.3),
                    );
                }
            }
            check(area, limits)?;
            if area == old {
                break;
            }
        }
        Ok(area)
    }

    pub fn copy(doc: &Document, index: usize, area: PrintArea) -> Result<Self> {
        Self::copy_visible(doc, index, area, None)
    }

    pub(crate) fn copy_visible(
        doc: &Document, index: usize, area: PrintArea,
        visible: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<Self> {
        let sheet = sheets(doc)?.get(index).ok_or("シートがありません")?;
        let original = Self::expand_visible(sheet, area, doc.sheet_cell_limits(), visible, None)?;
        Self::collect_rows(doc, index, &[original], visible, None, false)
    }

    // Explicit clipboard operations respect saved AutoFilters. Internal
    // rectangular copies (fill, cut validation) must keep physical row indices.
    pub(crate) fn copy_selection(
        doc: &Document, index: usize, area: PrintArea,
        visible: Option<&std::collections::BTreeSet<u32>>, cut: bool,
    ) -> Result<Self> {
        let sheet = sheets(doc)?.get(index).ok_or("シートがありません")?;
        // View filters already exclude rows hidden in the workbook.
        let excluded = (visible.is_none() && !sheet.filtered_print_rows.is_empty())
            .then_some(&sheet.filtered_print_rows);
        let original = Self::expand_visible(sheet, area, doc.sheet_cell_limits(), visible, excluded)?;
        if cut {
            if sheet.cells_protected() {
                return Err("保護されたシートからは切り取りできません".into());
            }
            check_spill_move(sheet, original, None)?;
        }
        if cut && (visible.is_some_and(|rows| !paste_range_is_visible(rows, original))
            || excluded.is_some_and(|rows| rows.range(original.0..=original.2).next().is_some()))
        {
            return Err("切り取る範囲は連続した表示行を選んでください".into());
        }
        Self::collect_rows(doc, index, &[original], visible, excluded, false)
    }

    pub(crate) fn copy_visible_values(
        doc: &Document, index: usize, area: PrintArea,
        visible: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<Self> {
        validate_bounds(area, doc.sheet_cell_limits())?;
        let sheet = sheets(doc)?.get(index).ok_or("シートがありません")?;
        Self::collect_rows(doc, index, &[area], visible, Some(&sheet.filtered_print_rows), true)
    }

    // A rectangular clipboard must include every intersection of the chosen
    // rows and columns. Check the union before reading even a single cell.
    fn clipboard_bands(areas: Vec<PrintArea>) -> Result<Vec<PrintArea>> {
        use std::collections::BTreeSet;
        let mut events = Vec::with_capacity(2 * areas.len());
        for (id, (a,b,z,d)) in areas.into_iter().enumerate() {
            events.push((a, true, (b,d,id)));
            events.push((z + 1, false, (b,d,id)));
        }
        events.sort_unstable();
        let mut active = BTreeSet::new();
        let mut columns = Vec::new();
        let mut rows: Vec<(u32,u32)> = Vec::new();
        let mut events = events.into_iter().peekable();
        while let Some((row, add, span)) = events.next() {
            if add { active.insert(span); } else { active.remove(&span); }
            let Some(&(next, _, _)) = events.peek() else { break };
            if next == row || active.is_empty() { continue; }
            let mut spans: Vec<(u32,u32)> = Vec::new();
            for &(left, right, _) in &active {
                if let Some(last) = spans.last_mut() && left <= last.1 + 1 {
                    last.1 = last.1.max(right);
                } else {
                    spans.push((left, right));
                }
            }
            if columns.is_empty() {
                columns = spans;
            } else if columns != spans {
                return Err("複数範囲のコピーは各行で同じ列を選んでください".into());
            }
            if let Some(last) = rows.last_mut() && last.1 + 1 == row {
                last.1 = next - 1;
            } else {
                rows.push((row, next - 1));
            }
        }
        if rows.is_empty() { return Err("コピー範囲がありません".into()); }
        Ok(rows.iter().flat_map(|&(a,z)| {
            columns.iter().map(move |&(b,d)| (a,b,z,d))
        }).collect())
    }

    pub(crate) fn copy_areas(
        doc: &Document, index: usize, areas: &[PrintArea],
        visible: Option<&std::collections::BTreeSet<u32>>, visible_values: bool,
    ) -> Result<Self> {
        let sheet = sheets(doc)?.get(index).ok_or("シートがありません")?;
        let excluded = (visible.is_none() || visible_values).then_some(&sheet.filtered_print_rows);
        let mut bands = Vec::new();
        for &area in areas {
            validate_bounds(area, doc.sheet_cell_limits())?;
            bands.push(if visible_values {
                area
            } else {
                Self::expand_visible(sheet, area, doc.sheet_cell_limits(), visible, excluded)?
            });
        }
        let merged = Self::clipboard_bands(bands)?;
        Self::collect_rows(doc, index, &merged, visible, excluded, visible_values)
    }

    fn collect_rows(
        doc: &Document, index: usize, bands: &[PrintArea],
        visible: Option<&std::collections::BTreeSet<u32>>,
        excluded: Option<&std::collections::BTreeSet<u32>>,
        visible_values: bool,
    ) -> Result<Self> {
        let ss = sheets(doc)?;
        let s = ss.get(index).ok_or("シートがありません")?;
        let limits = doc.sheet_cell_limits();
        let last = bands.last().unwrap();
        let original = (bands[0].0, bands[0].1, last.2, last.3);
        // Bands are row-major. Every row block has the same column spans.
        let columns: Vec<_> = bands.iter().take_while(|area| area.0 == original.0)
            .flat_map(|area| area.1..=area.3)
            .filter(|&col| !visible_values || !s.column_hidden(col))
            .collect();
        let &left = columns.first().ok_or("選択範囲に表示列がありません")?;
        let limit = MAX_CELLS as usize / columns.len() + 1;
        let include = |r: &u32| bands[bands.partition_point(|area| area.2 < *r)].0 <= *r
            && excluded.is_none_or(|rows| !rows.contains(r))
            && (!visible_values || !s.row_hidden(*r));
        let source_rows: Vec<u32> = match visible {
            Some(rows) => rows.range(original.0..=original.2).copied()
                .filter(include).take(limit).collect(),
            None => (original.0..=original.2).filter(include).take(limit).collect(),
        };
        let &first = source_rows.first().ok_or("選択範囲に表示行がありません")?;
        let area = (first, left, first + source_rows.len() as u32 - 1, left + columns.len() as u32 - 1);
        validate(area, limits)?;
        let mut merges = Vec::new();
        let mut compact_merges = Vec::new();
        for m in merge_ranges(s)?.into_iter().filter(|&m| {
            if visible_values { overlaps(original, m) } else { contains(original, m) }
        }) {
            let start = source_rows.partition_point(|r| *r < m.0);
            let end = source_rows.partition_point(|r| *r <= m.2);
            let x = columns.partition_point(|c| *c < m.1);
            let y = columns.partition_point(|c| *c <= m.3);
            if start == end || x == y { continue; }
            if visible_values && (end - start != (m.2 - m.0 + 1) as usize
                || y - x != (m.3 - m.1 + 1) as usize)
            {
                return Err("結合セルの一部だけをコピーできません".into());
            }
            if end - start != (m.2 - m.0 + 1) as usize || y - x != (m.3 - m.1 + 1) as usize {
                return Err("絞り込みで結合セルの一部が隠れています".into());
            }
            merges.push(m);
            compact_merges.push((first + start as u32, left + x as u32,
                first + end as u32 - 1, left + y as u32 - 1));
        }
        let spans = clipboard_spans(area, &compact_merges);
        let mut cells = vec![];
        let mut lines = vec![];
        let mut length = 0;
        for &r in &source_rows {
            let mut row = vec![];
            for &c in &columns {
                let mut cell = effective(s, r, c);
                if visible_values && spans[cells.len()].is_none() {
                    // A covered merge follower can contain data in imported workbooks.
                    cell = Cell { style: cell.style, ..Cell::default() };
                } else if visible_values
                    || (s.cells_protected() && cell.style.formula_hidden && cell.input.starts_with('='))
                {
                    freeze_result(&mut cell);
                }
                let display = if spans[cells.len()].is_some() {
                    cell.display.as_str()
                } else {
                    ""
                };
                let value = if area.1 == area.3 && Some(&r) == source_rows.last() && source_rows.len() > 1 && display.is_empty() {
                    // A final empty TSV record is otherwise indistinguishable
                    // from a line terminator.
                    "\"\"".into()
                } else {
                    field_text(display)
                };
                length += value.len() + 1;
                if length > MAX_TEXT {
                    return Err("クリップボードのテキストが16 MiBを超えています".into());
                }
                row.push(value);
                cells.push(cell);
            }
            lines.push(row.join("\t"));
        }
        let spill_anchors = if visible_values {
            Vec::new()
        } else {
            snapshot_partial_spills(s, original, &source_rows, &columns, &mut cells)
        };
        // Word can repeat only a leading block of rows. Count the rows actually
        // copied, since a filter can omit rows from either end of the titles.
        let titles = crate::model::print_title_ranges(&s.print.repeat_rows, false)
            .unwrap_or_default();
        let mut titles = titles.into_iter().peekable();
        let header_rows = source_rows.iter().take_while(|&&row| {
            while titles.peek().is_some_and(|&(_, end)| end < row) {
                titles.next();
            }
            titles.peek().is_some_and(|&(start, _)| start <= row)
        }).count();
        // Word expands the row for wrapped text and ruby. Only carry manual
        // heights, not the spreadsheet's cached automatic measurements.
        let row_min_twips = if source_rows.len() <= 1000 && area.3 - area.1 < 63 {
            source_rows.iter().map(|&row| {
                let height = s.row_height(row);
                if !s.row_height_is_automatic(row) && (0.1..=409.5).contains(&height) {
                    (height * 20.).round() as u16
                } else {
                    0
                }
            }).collect()
        } else {
            Vec::new()
        };
        let mut arrays = Vec::new();
        let mut incomplete_array = false;
        for (anchor, &group) in s.result_ranges.iter().filter(|_| !visible_values) {
            if !overlaps(original, group) {
                continue;
            }
            let start = source_rows.partition_point(|r| *r < group.0);
            let end = source_rows.partition_point(|r| *r <= group.2);
            let x = columns.partition_point(|c| *c < group.1);
            let y = columns.partition_point(|c| *c <= group.3);
            if start == end || x == y {
                continue;
            }
            if hidden_anchor(s, group.0, group.1) {
                let width = columns.len();
                for row in start..end {
                    for col in x..y {
                        freeze_result(&mut cells[row * width + col]);
                    }
                }
                continue;
            }
            if !contains(original, group) || end - start != (group.2 - group.0 + 1) as usize
                || y - x != (group.3 - group.1 + 1) as usize
                || !s.fixed_arrays.contains(anchor) || !s.calculated_array_cells.contains(anchor)
            {
                incomplete_array = true;
            } else {
                arrays.push(group);
            }
        }
        let mut buffer = Self {
            arrays,
            incomplete_array,
            spill_anchors,
            row_min_twips,
            header_rows,
            area,
            row_heights: source_rows.iter().map(|&row| s.row_height(row)).collect(),
            source_rows,
            source_columns: columns.clone(),
            disjoint: bands.len() > 1,
            transpose_source: None,
            compact_merges,
            column_widths: columns.into_iter().map(|c| s.stored_column_width(c)).collect(),
            sheet_name: s.name.clone(),
            names: ss.iter().map(|s| s.name.clone()).collect(),
            cells,
            merges,
            rules: vec![],
            validations: if visible_values { vec![] } else { validation::snapshot(doc, s, bands) },
            package: doc.package.clone(),
            palette: doc.indexed_colors.clone(),
            date_system: doc.date_system,
            text: lines.join("\n"),
            cut: false,
            cut_finished: false,
        };
        if visible_values {
            // The snapshot is a new contiguous rectangle. No references to
            // skipped source cells may be translated during paste or transpose.
            buffer.source_rows = (area.0..=area.2).collect();
            buffer.source_columns = (area.1..=area.3).collect();
            buffer.merges.clone_from(&buffer.compact_merges);
        } else {
            for &band in bands {
                buffer.rules.extend(rules::copy(s, band, &buffer.names, doc.sheet_cell_limits())?);
            }
        }
        Ok(buffer)
    }
    pub(crate) fn validate_cut_source(&self, doc: &Document, index: usize) -> Result<()> {
        if sheets(doc)?.get(index).is_some_and(Sheet::cells_protected) {
            return Err("保護されたシートからは切り取りできません".into());
        }
        if sheets(doc)?.get(index).is_some_and(|sheet| {
            sheet.filtered_print_rows.range(self.area.0..=self.area.2).next().is_some()
        }) {
            return Err("切り取り元が絞り込みで非表示になりました".into());
        }
        let current = Self::copy(doc, index, self.area)?;
        if current.area != self.area
            || current.arrays != self.arrays
            || current.incomplete_array != self.incomplete_array
            || current.spill_anchors != self.spill_anchors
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
        fn write_cell_text(html: &mut String, cell: &Cell) {
            use unicode_segmentation::UnicodeSegmentation;

            fn write_text(html: &mut String, text: &str) {
                html.push_str(&escape(text).replace('\n', "<br>"));
            }

            let base = &cell.display;
            if !cell.shows_current_phonetic()
                || base != cell.input.strip_prefix('\'').unwrap_or(&cell.input)
            {
                write_text(html, base);
                return;
            }
            let runs = cell.effective_phonetic_runs(base);
            if runs.is_empty() {
                write_text(html, base);
                return;
            }

            let mut offsets = std::collections::BTreeMap::new();
            let mut units = 0;
            for (byte, grapheme) in base.grapheme_indices(true) {
                offsets.insert(units, byte);
                units += grapheme.encode_utf16().count();
            }
            offsets.insert(units, base.len());
            let size = cell.scaled_phonetic_size(cell.style.size);
            let reading_type = cell.phonetic_type.unwrap_or(PhoneticType::NoConversion);
            let mut cursor = 0;
            for run in runs.iter() {
                let (Some(&start), Some(&end)) = (offsets.get(&run.start), offsets.get(&run.end))
                else {
                    continue;
                };
                write_text(html, &base[cursor..start]);
                html.push_str("<ruby>");
                write_text(html, &base[start..end]);
                html.push_str("<rt");
                if let Some(font) = &cell.phonetic_font {
                    let mut css = clipboard_font_css(font);
                    append_clipboard_font_family(&mut css, &font.font);
                    let _ = write!(
                        html,
                        " style=\"{}\" data-wxele-font=\"{}\"",
                        escape(&css),
                        escape(&font.font)
                    );
                    append_clipboard_font_language(html, font);
                } else {
                    let _ = write!(html, " style=\"font-size:{size}pt\"");
                }
                if let Some(alignment) = cell.phonetic_alignment {
                    let _ = write!(html, " data-wxele-ruby-align=\"{}\"", alignment.xml());
                }
                if let Some(kind) = cell.phonetic_type {
                    let original = serde_json::to_string(&run.text).expect("serialize reading");
                    let _ = write!(
                        html,
                        " data-wxele-ruby-type=\"{}\" data-wxele-ruby-raw=\"{}\"",
                        kind.xml(),
                        escape(&original)
                    );
                }
                html.push('>');
                write_text(html, &reading_type.display(&run.text));
                html.push_str("</rt></ruby>");
                cursor = end;
            }
            write_text(html, &base[cursor..]);
        }
        let epoch = match self.date_system {
            crate::date_format::DateSystem::Excel1900 => "1900",
            crate::date_format::DateSystem::Excel1904 => "1904",
        };
        // DOCX tables support up to 63 columns. Keep these hints separate
        // from the row data so a merged first row still has all column widths.
        let widths = if self.column_widths.len() <= 63 {
            self.column_widths.iter().map(f32::to_string).collect::<Vec<_>>().join(" ")
        } else {
            String::new()
        };
        let headers = if self.header_rows > 0 && self.header_rows < self.source_rows.len() {
            format!(r#" data-wxele-header-rows="{}""#, self.header_rows)
        } else {
            String::new()
        };
        let mut html = format!(
            "<html><body><table data-wxele-copy=\"{}\" data-wxele-date-system=\"{epoch}\" data-wxele-widths=\"{widths}\"{headers} style=\"border-collapse:collapse\">",
            escape(token)
        );
        let width = (self.area.3 - self.area.1 + 1) as usize;
        let spans = clipboard_spans(self.area, &self.compact_merges);
        for (r, (row, spans)) in self.cells.chunks(width).zip(spans.chunks(width)).enumerate() {
            if let Some(height) = self.row_min_twips.get(r).filter(|&&v| v > 0) {
                html.push_str(&format!(r#"<tr data-wxele-min-twips="{height}">"#));
            } else {
                html.push_str("<tr>");
            }
            for (c, (cell, span)) in row.iter().zip(spans).enumerate() {
                let Some((rows, cols)) = *span else {
                    continue;
                };
                let style = &cell.style;
                html.push_str("<td");
                if rows > 1 {
                    let _ = write!(html, " rowspan=\"{rows}\"");
                }
                if cols > 1 {
                    let _ = write!(html, " colspan=\"{cols}\"");
                }
                // A merged range can store its outer edges on covered cells.
                let mut outline = style.borders.clone();
                if cols > 1 && outline.right.is_none() {
                    outline.right.clone_from(&row[c + cols - 1].style.borders.right);
                }
                if rows > 1 && outline.bottom.is_none() {
                    let last = (r + rows - 1) * width + c;
                    outline.bottom.clone_from(&self.cells[last].style.borders.bottom);
                }
                append_cell_style(&mut html, style, &outline);
                if let Some(fill) = ClipboardComplexFill::from_style(style) {
                    let encoded = serde_json::to_string(&fill).expect("serialize cell fill");
                    let _ = write!(html, " data-wxele-fill=\"{}\"", escape(&encoded));
                }
                if let Some(runs) = cell.current_rich_text(&cell.display)
                    && valid_clipboard_text_runs(&cell.display, runs)
                {
                    let encoded = serde_json::to_string(runs).expect("serialize cell text runs");
                    let _ = write!(html, " data-wxele-rich-text=\"{}\"", escape(&encoded));
                }
                if cell.has_current_phonetic()
                    && !cell.shows_current_phonetic()
                    && cell.display == cell.input.strip_prefix('\'').unwrap_or(&cell.input)
                {
                    let runs = cell.effective_phonetic_runs(&cell.display);
                    if !runs.is_empty() {
                        let hidden = ClipboardHiddenRuby {
                            runs: runs.into_owned(),
                            font: cell
                                .phonetic_font
                                .as_ref()
                                .and_then(ClipboardRubyFont::from_style),
                            alignment: cell.phonetic_alignment,
                            kind: cell.phonetic_type,
                        };
                        let hidden = serde_json::to_string(&hidden).expect("serialize hidden ruby");
                        let _ = write!(html, " data-wxele-hidden-ruby=\"{}\"", escape(&hidden));
                    }
                }
                if cell.value_type == 1 && cell.value.parse::<f64>().is_ok_and(f64::is_finite) {
                    let _ = write!(
                        html,
                        " data-wxele-number=\"{}\" data-wxele-number-format=\"{}\"",
                        escape(&cell.value),
                        escape(&style.number_format),
                    );
                } else if cell.value_type == 2 {
                    let _ = write!(
                        html,
                        " data-wxele-text-format=\"{}\"",
                        escape(&style.number_format),
                    );
                    if cell.value != cell.display {
                        let raw = serde_json::to_string(&cell.value).expect("serialize cell text");
                        let _ = write!(html, " data-wxele-text-value=\"{}\"", escape(&raw));
                    }
                }
                html.push('>');
                write_cell_text(&mut html, cell);
                html.push_str("</td>");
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
        let area = self.area_at(at)?;
        self.paste_area(doc, index, area, same_document, None, None)
    }

    pub(crate) fn area_at(&self, at: (u32, u32)) -> Result<PrintArea> {
        Ok((
            at.0,
            at.1,
            at.0.checked_add(self.area.2 - self.area.0)
                .ok_or("貼り付け範囲が範囲外です")?,
            at.1.checked_add(self.area.3 - self.area.1)
                .ok_or("貼り付け範囲が範囲外です")?,
        ))
    }

    pub(crate) fn paste_transposed(
        &self,
        doc: &mut Document,
        index: usize,
        selection: PrintArea,
        active: (u32, u32),
        same_document: bool,
        visible: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<PrintArea> {
        if !self.arrays.is_empty() || self.incomplete_array {
            return Err("配列数式の行列を入れ替えるには値のみをコピーしてください".into());
        }
        if self.cut {
            return Err("切り取った範囲は行列を入れ替えられません".into());
        }
        let (top, left, bottom, right) = self.area;
        let height = bottom - top + 1;
        let width = right - left + 1;
        if height > doc.sheet_cell_limits().1 {
            return Err("行列を入れ替えると列数の上限を超えます".into());
        }
        let mut rotated = self.clone();
        rotated.area = (1, 1, width, height);
        rotated.header_rows = 0;
        rotated.row_min_twips.clear();
        let rows = std::mem::replace(&mut rotated.source_rows, (1..=width).collect());
        let columns = std::mem::replace(&mut rotated.source_columns, (1..=height).collect());
        rotated.transpose_source = Some((rows, columns));
        // Rotating only the blank follower entries would let the source formula
        // spill along its old axis and overwrite the intended shape.
        for &index in &self.spill_anchors {
            let anchor = &mut rotated.cells[index];
            if let Some(formula) = anchor.input.strip_prefix('=') {
                anchor.input = format!("=TRANSPOSE({formula})");
            }
        }
        let mut cells = std::mem::take(&mut rotated.cells);
        rotated.cells.reserve(cells.len());
        for c in 0..width {
            for r in 0..height {
                rotated.cells.push(std::mem::take(&mut cells[(r * width + c) as usize]));
            }
        }
        rotated.merges = self.compact_merges.iter().map(|&(a, b, z, d)| {
            (b - left + 1, a - top + 1, d - left + 1, z - top + 1)
        }).collect();
        rotated.compact_merges.clone_from(&rotated.merges);
        rotated.paste_in_selection(doc, index, selection, active, same_document, visible)
    }

    pub(crate) fn paste_in_selection(
        &self,
        doc: &mut Document,
        index: usize,
        selection: PrintArea,
        active: (u32, u32),
        same_document: bool,
        visible: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<PrintArea> {
        let height = self.area.2 - self.area.0 + 1;
        let width = self.area.3 - self.area.1 + 1;
        let (a, b, z, d) = selection;
        if let Some(visible) = visible {
            let limits = doc.sheet_cell_limits();
            validate_bounds(selection, limits)?;
            let selected: Vec<_> = visible.range(a..=z).copied().collect();
            let (rows, left, right) = if !selected.is_empty()
                && selected.len().is_multiple_of(height as usize)
                && (d - b + 1).is_multiple_of(width)
            {
                (selected, b, d)
            } else {
                let area = self.area_at(active)?;
                validate_bounds((active.0, active.1, active.0, area.3), limits)?;
                (
                    visible_paste_rows(visible, active.0, limits.0, height as usize)?,
                    active.1,
                    area.3,
                )
            };
            let area = (rows[0], left, *rows.last().unwrap(), right);
            let sparse = rows.len() != (area.2 - area.0 + 1) as usize;
            self.paste_area(
                doc,
                index,
                area,
                same_document,
                None,
                sparse.then_some(&rows),
            )
        } else if (z - a + 1).is_multiple_of(height) && (d - b + 1).is_multiple_of(width) {
            self.paste_area(doc, index, selection, same_document, None, None)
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
        self.fill_visible(doc, index, target, copy_only, None)
    }

    pub(crate) fn fill_visible(
        &self,
        doc: &mut Document,
        index: usize,
        target: PrintArea,
        copy_only: bool,
        visible: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<PrintArea> {
        validate_bounds(target, doc.sheet_cell_limits())?;
        let rows = visible.map(|visible| visible.range(target.0..=target.2)
            .copied().take(MAX_CELLS as usize + 1).collect::<Vec<_>>());
        let target = if let Some(rows) = rows.as_deref() {
            let first = *rows.first().ok_or("コピー先に表示行がありません")?;
            (first, target.1, *rows.last().unwrap(), target.3)
        } else {
            target
        };
        let source_bottom = *self.source_rows.last().unwrap();
        if overlaps((self.area.0, self.area.1, source_bottom, self.area.3), target) {
            return Err("コピー元とコピー先が重なっています".into());
        }
        let (top, left, bottom, right) = target;
        let height = self.area.2 - self.area.0 + 1;
        let width = self.area.3 - self.area.1 + 1;
        let series = if copy_only || !self.merges.is_empty() {
            None
        } else if left == self.area.1 && right == self.area.3 {
            Some(self.fill_series(true, height, width))
        } else if top == self.area.0 && bottom == source_bottom {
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
                    phase(rows.as_ref().map_or(bottom - top + 1, |r| r.len() as u32), height, bottom < self.area.0),
                    phase(right - left + 1, width, right < self.area.1),
                ),
                series: series.as_ref(),
            }),
            rows.as_deref(),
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
                if let Some(calendar) = calendar::detect(self.date_system, length, cell_at) {
                    return Some(calendar);
                }
                if length == 1 {
                    let first = TextNumber::parse(cell_at(0))?;
                    // Require a label before the counter. Pure text digits,
                    // phone numbers, dates and quantities are not item IDs.
                    if !first.prefix.chars().any(char::is_alphabetic)
                        || first.prefix.contains(['/', '／', ':', '：', '.', '．'])
                        || first.prefix.ends_with(['年', '月', '時', '分'])
                            && first.prefix.chars().any(char::is_numeric)
                    {
                        return None;
                    }
                    let width = first.padded_width;
                    return Some(FillLane::Text(first, 1, width));
                }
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

    pub(crate) fn paste_visible_selection(
        &self, doc: &mut Document, index: usize, selection: PrintArea,
        same_document: bool, mask: Option<&std::collections::BTreeSet<u32>>,
    ) -> Result<PrintArea> {
        let dest = sheets(doc)?.get(index).ok_or("シートがありません")?;
        let (rows, columns) = visible_destinations(
            dest, selection, doc.sheet_cell_limits(), mask,
            self.area.2 - self.area.0 + 1, self.area.3 - self.area.1 + 1,
        )?;
        self.paste_grid(doc, index, selection, same_document, None, Some(&rows), Some(&columns))
    }

    fn paste_area(
        &self,
        doc: &mut Document,
        index: usize,
        area: PrintArea,
        same_document: bool,
        fill: Option<FillPlacement<'_>>,
        visible_rows: Option<&[u32]>,
    ) -> Result<PrintArea> {
        self.paste_grid(doc, index, area, same_document, fill, visible_rows, None)
    }

    fn paste_grid(
        &self, doc: &mut Document, index: usize, area: PrintArea, same_document: bool,
        fill: Option<FillPlacement<'_>>, visible_rows: Option<&[u32]>, visible_columns: Option<&[u32]>,
    ) -> Result<PrintArea> {
        let phase = fill.as_ref().map_or((0, 0), |fill| fill.phase);
        let series = fill.as_ref().and_then(|fill| fill.series);
        let limits = doc.sheet_cell_limits();
        validate_bounds(area, limits)?;
        let pasted_rows = visible_rows.map_or(area.2 - area.0 + 1, |rows| rows.len() as u32);
        let pasted_cols = visible_columns.map_or(area.3 - area.1 + 1, |cols| cols.len() as u32);
        validate((area.0, area.1, area.0 + pasted_rows - 1, area.1 + pasted_cols - 1), limits)?;
        let ss = sheets(doc)?;
        let dest = ss.get(index).ok_or("シートがありません")?;
        let (top, left, bottom, right) = area;
        let height = self.area.2 - self.area.0 + 1;
        let width = self.area.3 - self.area.1 + 1;
        let all_rows;
        let rows = match visible_rows {
            Some(rows) => rows,
            None => { all_rows = (top..=bottom).collect::<Vec<_>>(); &all_rows }
        };
        let all_cols;
        let columns = match visible_columns {
            Some(cols) => cols,
            None => { all_cols = (left..=right).collect::<Vec<_>>(); &all_cols }
        };
        let col_spans = row_bands(columns, 0, 0);
        let bands: Vec<_> = row_bands(rows, left, right).into_iter().flat_map(|(a,_,z,_)| {
            col_spans.iter().map(move |&(b,_,d,_)| (a,b,z,d))
        }).collect();
        for &band in &bands {
            dest.check_result_range(band)?;
        }
        if self.incomplete_array {
            return Err("配列数式は範囲全体をコピーするか、値のみ貼り付けてください".into());
        }
        if (!self.arrays.is_empty() || !self.spill_anchors.is_empty()) && doc.is_legacy_xls() {
            return Err("配列数式を XLS に貼り付けるには値のみ貼り付けてください".into());
        }
        let mut array_targets = Vec::new();
        let mut merges = merge_ranges(dest)?;
        let intersecting_band = |merge: PrintArea| {
            bands
                .get(bands.partition_point(|band| band.2 < merge.0)..)
                .and_then(|tail| tail.iter().take_while(|b| b.0 <= merge.2)
                    .find(|&&band| overlaps(band, merge)))
        };
        for &merge in &merges {
            if intersecting_band(merge).is_some_and(|&band| !contains(band, merge)) {
                return Err("貼り付け先の結合セルを一部だけ変更できません".into());
            }
        }
        merges.retain(|&merge| intersecting_band(merge).is_none());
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
        let dates = self.converted_dates(doc.date_system, false)?;
        // AutoFill turns references outside the sheet into #REF!.
        let reject_overflow = fill.is_none() && doc.is_legacy_xls();
        let mut parser = formulas::Parser::with_limits(names, doc.sheet_cell_limits());
        let mut legacy_compiler = doc
            .is_legacy_xls()
            .then(|| formats::XlsFormulaCompiler::for_document(doc, ss))
            .transpose()?;
        let default_style = Cell::default().style;
        let mut cells = vec![];
        let mut remaining = MAX_PASTE_INPUT;
        for (row_offset, r, column_offset, c) in rows.iter().enumerate().flat_map(|(y, &row)| {
            columns.iter().enumerate().map(move |(x, &col)| (y as u32, row, x as u32, col))
        }) {
            dest.check_cell_write(r, c)?;
            let delta_row = (row_offset + phase.0) % height;
            let delta_column = (column_offset + phase.1) % width;
            let source_index = (delta_row * width + delta_column) as usize;
            let source = &self.cells[source_index];
            let (sr, sc) = if let Some((rows, columns)) = &self.transpose_source {
                (rows[delta_column as usize], columns[delta_row as usize])
            } else {
                (self.source_rows[delta_row as usize], self.source_columns[delta_column as usize])
            };
            // Series advance by displayed rows. Formulas below still use real addresses.
            let input = if let Some(input) = series.and_then(|series| {
                let logical_row = if visible_rows.is_none() {
                    r
                } else if !series.along_rows {
                    self.area.0 + row_offset
                } else if top < self.area.0 {
                    self.area.0 - pasted_rows + row_offset
                } else {
                    self.area.2 + 1 + row_offset
                };
                series.input(self.area, logical_row, c)
            }) {
                input?
            } else if let Some(date) = dates.get(&source_index) {
                date.clone()
            } else {
                parser.shift_cell(
                    &source.input,
                    (&self.sheet_name, sr, sc),
                    (&dest.name, r, c),
                    same_document,
                    reject_overflow,
                )?
            };
            charge_paste_input(&mut remaining, input.len())?;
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
                    style: if dest.cells_protected() {
                        dest.cell_style(r, c).cloned().unwrap_or_default()
                    } else {
                        source.style.clone()
                    },
                    source_style: if dest.cells_protected() {
                        old.and_then(|c| c.source_style.clone())
                    } else {
                        compatible.then(|| source.source_style.clone()).flatten()
                    },
                    original_style: if dest.cells_protected() {
                        old.and_then(|c| c.original_style.clone())
                    } else {
                        (compatible && phonetic.is_none()).then(|| source.original_style.clone()).flatten()
                    },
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
        let mut validation_targets = vec![Vec::new(); self.validations.len()];
        let mut new_rules = rules::replace(dest, &bands, &mut parser)?;
        let mut priority = new_rules.iter().map(|r| r.priority).max().unwrap_or(0);
        let column_tiles = paste_runs(&self.source_columns, columns, phase.1);
        for (row, source_first, source_last) in paste_runs(&self.source_rows, rows, phase.0) {
            for &(column, start, end) in &column_tiles {
                let slice = (source_first, start, source_last, end);
                for (rule, targets) in self.validations.iter().zip(&mut validation_targets) {
                    targets.extend(rules::project_tile(
                        &rule.areas, slice, self.transpose_source.as_ref(), (row, column),
                    ));
                }
                for rule in &self.rules {
                    let Some(mut rule) = rules::shift_tile(
                        rule,
                        (&self.sheet_name, &dest.name),
                        slice,
                        self.transpose_source.as_ref(),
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
                for &group in self.arrays.iter().filter(|&&g| overlaps(g, slice)) {
                    if !contains(slice, group) {
                        return Err("貼り付け先で配列数式が分割されます".into());
                    }
                    array_targets.push((
                        row + group.0 - slice.0, column + group.1 - slice.1,
                        row + group.2 - slice.0, column + group.3 - slice.1,
                    ));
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
            if c.show_phonetic || c.style.wrap {
                s.track_cell_autofit_row(row, col);
            }
            s.cells.insert(a, c);
        }
        s.conditional_rules = new_rules;
        for &group in &array_targets {
            attach_array(s, group)?;
        }
        next.dirty = true;
        next.recalculate();
        validation::apply(&mut next, index, self, validation_targets, &mut parser, same_document)?;
        verify_arrays(&next, index, &array_targets)?;
        *doc = next;
        Ok(area)
    }
}
#[test]
fn full_paste_across_hidden_axes_preserves_gap_rules_and_merges() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.ensure_cell(1,1).input = "東京".into();
    sheet.ensure_cell(1,1).original_input = Some("東京".into());
    sheet.ensure_cell(1,1).phonetic_text = Some("とうきょう".into());
    sheet.ensure_cell(2,2).input = "=A1".into();
    sheet.ensure_cell(2,2).style.bold = true;
    sheet.hidden_columns.insert(4);
    sheet.hidden_rows.insert(5);
    sheet.merges.push("C5:E5".into());
    sheet.ensure_cell(5,3).input = "維持".into();
    sheet.ensure_cell(4,4).input = "秘密".into();
    for (range, formula, priority) in [("B2", "B2>0", 1), ("C4:E6", "C4>1", 2)] {
        sheet.conditional_rules.push(ConditionalRule {
            range: range.into(), kind: "expression".into(), formulas: vec![formula.into()],
            priority, ..Default::default()
        });
    }
    doc.recalculate();
    let buffer = CopyBuffer::copy(&doc, 0, (1,1,2,2)).unwrap();
    buffer.paste_visible_selection(&mut doc, 0, (4,3,6,5), true, None).unwrap();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    let sheet = &ss[0];
    assert_eq!(sheet.merges, ["C5:E5"]);
    assert_eq!(sheet.cells["C5"].input, "維持");
    assert_eq!(sheet.cells["D4"].input, "秘密");
    assert_eq!(sheet.cells["C4"].phonetic_text.as_deref(), Some("とうきょう"));
    assert_eq!(sheet.cells["E6"].input, "=D5");
    assert!(sheet.cells["E6"].style.bold);
    let gap = &sheet.conditional_rules[1];
    let mut spans: Vec<_> = gap.range.split_whitespace().map(|s| range(s).unwrap()).collect();
    spans.sort_unstable();
    assert_eq!(spans, [(4,4,4,4),(5,3,5,5),(6,4,6,4)]);
    assert_eq!(sheet.conditional_rules[2].formulas, ["E6>0"]);
}

#[test]
fn full_paste_copies_rules_and_merge_without_replacing_the_hidden_row() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.merges = vec!["A1:B1".into(), "C5:D5".into()];
    sheet.ensure_cell(5, 3).input = "保持する行".into();
    for (range, formula, priority) in [("A1:A2", "A1>10", 1), ("C4:C6", "C4>0", 2)] {
        sheet.conditional_rules.push(ConditionalRule {
            range: range.into(),
            kind: "expression".into(),
            formulas: vec![formula.into()],
            priority,
            ..Default::default()
        });
    }
    let buffer = CopyBuffer::copy(&doc, 0, (1, 1, 2, 2)).unwrap();
    let rows = [4, 6].into_iter().collect();
    assert_eq!(
        buffer
            .paste_in_selection(&mut doc, 0, (4, 3, 4, 3), (4, 3), true, Some(&rows))
            .unwrap(),
        (4, 3, 6, 4)
    );
    let verify = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        assert!(sheet.merges.iter().any(|merge| merge == "C4:D4"));
        assert!(sheet.merges.iter().any(|merge| merge == "C5:D5"));
        assert_eq!(sheet.cell(5, 3).unwrap().input, "保持する行");
        for (cell, formula) in [("C4", "C4>10"), ("C5", "C5>0"), ("C6", "C6>10")] {
            let (row, col) = parse_address(cell).unwrap();
            assert!(sheet.conditional_rules.iter().any(|rule| {
                range(&rule.range) == Some((row, col, row, col)) && rule.formulas == [formula]
            }));
        }
    };
    verify(&doc);
    let path = std::env::temp_dir().join(format!("wxele-filtered-paste-{}.xlsx", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    verify(&reopened.unwrap());
}

#[test]
fn full_paste_rejects_splitting_a_vertical_merge_without_writing_cells() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.merges.push("A1:A2".into());
    sheet.ensure_cell(1, 1).input = "コピー元".into();
    sheet.ensure_cell(5, 3).input = "変更前".into();
    let buffer = CopyBuffer::copy(&doc, 0, (1, 1, 2, 1)).unwrap();
    let rows = [4, 6].into_iter().collect();
    assert!(
        buffer
            .paste_in_selection(&mut doc, 0, (4, 3, 4, 3), (4, 3), true, Some(&rows))
            .is_err()
    );
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].merges, ["A1:A2"]);
    assert!(sheets[0].cell(4, 3).is_none() && sheets[0].cell(6, 3).is_none());
    assert_eq!(sheets[0].cell(5, 3).unwrap().input, "変更前");
}

/// Parse quoted TSV, preserving embedded newlines, quotes and trailing empty rows.
// An omitted field must not erase a cell in an existing report.
pub(crate) fn rectangular_text(text: &str) -> Result<Vec<Vec<String>>> {
    if text.is_empty() {
        return Err("貼り付けるテキストがありません".into());
    }
    let rows = parse_record(text, '\t', false)?;
    if rows.is_empty() || rows[0].is_empty() || rows.iter().any(|row| row.len() != rows[0].len()) {
        return Err("各行の列数が同じ範囲をコピーしてください".into());
    }
    Ok(rows)
}

pub fn parse_text(text: &str) -> Result<Vec<Vec<String>>> {
    parse_delimited(text, '\t')
}

pub(crate) fn parse_delimited(text: &str, delimiter: char) -> Result<Vec<Vec<String>>> {
    let mut rows = parse_record(text, delimiter, false)?;
    let width = rows.iter().map(Vec::len).max().unwrap_or(1);
    for row in &mut rows {
        row.resize(width, String::new());
    }
    Ok(rows)
}

fn parse_record(text: &str, delimiter: char, single: bool) -> Result<Vec<Vec<String>>> {
    if text.len() > MAX_TEXT {
        return Err("テキストが16 MiBを超えています".into());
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
        if ch == delimiter || ch == '\r' || ch == '\n' {
            row.push(std::mem::take(&mut field));
            count += 1;
            closed = false;
            if count > MAX_CELLS {
                return Err("貼り付けは10万セル以内で指定してください".into());
            }
            if ch != delimiter {
                if single { return Err("引用符の外に改行があります".into()); }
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
    Ok(rows)
}
pub fn paste_text(
    doc: &mut Document,
    index: usize,
    at: (u32, u32),
    text: &str,
) -> Result<PrintArea> {
    paste_text_with_html(doc, index, at, text, None, None)
}

fn visible_paste_rows(
    visible: &std::collections::BTreeSet<u32>,
    first: u32,
    last: u32,
    required: usize,
) -> Result<Vec<u32>> {
    if !visible.contains(&first) {
        return Err("表示中のセルを選んで貼り付けてください".into());
    }
    let rows: Vec<_> = visible
        .range(first..=last)
        .take(required)
        .copied()
        .collect();
    if rows.len() != required {
        return Err("貼り付け先に表示中の行が足りません".into());
    }
    Ok(rows)
}

pub(crate) fn paste_range_is_visible(
    visible: &std::collections::BTreeSet<u32>,
    area: PrintArea,
) -> bool {
    visible.range(area.0..=area.2).count() == (area.2 - area.0 + 1) as usize
}

#[derive(Clone, Default)]
struct ClipboardCell {
    rich_text: Vec<CellTextRun>,
    runs: Vec<PhoneticRun>,
    phonetic_font: Option<Style>,
    phonetic_alignment: Option<PhoneticAlignment>,
    phonetic_type: Option<PhoneticType>,
    phonetic_hidden: bool,
    appearance: Option<Style>,
    alignment: Option<ClipboardAlignment>,
    borders: Option<CellBorders>,
    complex_fill: Option<ClipboardComplexFill>,
    number: Option<ClipboardNumber>,
    text: Option<ClipboardText>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum ClipboardComplexFill {
    Pattern {
        code: u32,
        foreground: [u8; 3],
        background: [u8; 3],
    },
    Gradient(CellGradient),
}

impl ClipboardComplexFill {
    fn from_style(style: &Style) -> Option<Self> {
        if let Some(gradient) = &style.gradient_fill {
            return gradient.valid().then(|| Self::Gradient(gradient.clone()));
        }
        let stripe = style.stripe_fill?;
        Some(Self::Pattern {
            code: stripe.code(),
            foreground: stripe.foreground,
            background: stripe.background,
        })
    }

    fn parse(data: &str) -> Option<Self> {
        let fill: Self = serde_json::from_str(data).ok()?;
        let valid = match &fill {
            Self::Pattern { code, .. } => (2..=18).contains(code),
            Self::Gradient(gradient) => gradient.valid(),
        };
        valid.then_some(fill)
    }

    fn apply(self, style: &mut Style) {
        style.fill = None;
        match self {
            Self::Pattern {
                code,
                foreground,
                background,
            } => {
                style.stripe_fill = StripeFill::from_code(code, foreground, background);
                style.gradient_fill = None;
            }
            Self::Gradient(gradient) => {
                style.stripe_fill = None;
                style.gradient_fill = Some(gradient);
            }
        }
    }
}

#[derive(Clone)]
struct ClipboardAlignment {
    horizontal: String,
    vertical: String,
    reading_order: CellReadingOrder,
    wrap: bool,
    justify_last_line: bool,
    shrink_to_fit: bool,
    indent: u8,
    text_rotation: u16,
}

impl ClipboardAlignment {
    fn parse(data: &str) -> Option<Self> {
        let mut fields = data.split_ascii_whitespace();
        let horizontal = fields.next().filter(|value| {
            matches!(
                *value,
                "general"
                    | "left"
                    | "center"
                    | "right"
                    | "fill"
                    | "justify"
                    | "centerContinuous"
                    | "distributed"
            )
        })?;
        let vertical = fields.next().filter(|value| {
            matches!(
                *value,
                "top" | "center" | "bottom" | "justify" | "distributed"
            )
        })?;
        let reading_order = fields
            .next()?
            .parse::<u8>()
            .ok()
            .filter(|&value| value <= 2)?;
        let flag = |value| match value {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let wrap = flag(fields.next()?)?;
        let justify_last_line = flag(fields.next()?)?;
        let shrink_to_fit = flag(fields.next()?)?;
        let indent = fields.next()?.parse().ok()?;
        let text_rotation = fields
            .next()?
            .parse()
            .ok()
            .filter(|&rotation| rotation <= 180 || rotation == 255)?;
        fields.next().is_none().then(|| Self {
            horizontal: horizontal.into(),
            vertical: vertical.into(),
            reading_order: CellReadingOrder::from_code(reading_order),
            wrap,
            justify_last_line,
            shrink_to_fit,
            indent,
            text_rotation,
        })
    }

    fn apply(self, style: &mut Style) {
        style.horizontal = self.horizontal;
        style.vertical = self.vertical;
        style.reading_order = self.reading_order;
        style.wrap = self.wrap;
        style.justify_last_line = self.justify_last_line;
        style.shrink_to_fit = self.shrink_to_fit;
        style.indent = self.indent;
        style.text_rotation = self.text_rotation;
    }
}

fn valid_clipboard_text_runs(text: &str, runs: &[CellTextRun]) -> bool {
    use unicode_segmentation::UnicodeSegmentation;

    let mut boundaries = text
        .grapheme_indices(true)
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
        .peekable();
    let mut boundary = |offset| {
        while boundaries.peek().is_some_and(|&next| next < offset) {
            boundaries.next();
        }
        boundaries.peek() == Some(&offset)
    };
    !runs.is_empty()
        && runs.iter().all(|run| {
            run.range.start < run.range.end
                && boundary(run.range.start)
                && boundary(run.range.end)
                && run.font.as_ref().is_none_or(|font| {
                    !font.is_empty()
                        && !font.chars().any(char::is_control)
                        && font.encode_utf16().count() <= 255
                })
                && run
                    .text_language
                    .as_deref()
                    .is_none_or(valid_clipboard_language)
                && run.size.is_none_or(|size| (0.05..=409.).contains(&size))
                && run.underline.as_deref().is_none_or(|underline| {
                    matches!(
                        underline,
                        "none" | "single" | "double" | "singleAccounting" | "doubleAccounting"
                    )
                })
        })
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ClipboardHiddenRuby {
    runs: Vec<PhoneticRun>,
    font: Option<ClipboardRubyFont>,
    alignment: Option<PhoneticAlignment>,
    kind: Option<PhoneticType>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ClipboardRubyFont {
    family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    charset: Option<u8>,
    size: f32,
    bold: bool,
    italic: bool,
    underline: String,
    strike: bool,
    color: [u8; 3],
}

impl ClipboardRubyFont {
    fn from_style(style: &Style) -> Option<Self> {
        let font = Self {
            family: style.font.clone(),
            language: style.text_language.clone(),
            charset: style.font_charset,
            size: style.size,
            bold: style.bold,
            italic: style.italic,
            underline: style.underline.clone(),
            strike: style.strike,
            color: style.color,
        };
        font.valid().then_some(font)
    }

    fn valid(&self) -> bool {
        !self.family.is_empty()
            && !self.family.chars().any(char::is_control)
            && self.family.encode_utf16().count() <= 255
            && self
                .language
                .as_deref()
                .is_none_or(valid_clipboard_language)
            && (0.05..=409.).contains(&self.size)
            && matches!(
                self.underline.as_str(),
                "none" | "single" | "double" | "singleAccounting" | "doubleAccounting"
            )
    }

    fn into_style(self) -> Option<Style> {
        self.valid().then(|| Style {
            font: self.family,
            text_language: self.language,
            font_charset: self.charset,
            size: self.size,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
            color: self.color,
            ..Style::default()
        })
    }
}

#[derive(Clone)]
struct ClipboardNumber {
    raw: String,
    format: String,
    system: crate::date_format::DateSystem,
}

#[derive(Clone)]
struct ClipboardText {
    raw: String,
    format: Option<String>,
}

impl ClipboardText {
    fn parse(cell: &formats::Element, display: &str) -> Option<Self> {
        let format = cell.attr("data-wxele-text-format")?;
        let raw = cell.attr("data-wxele-text-value").map_or_else(
            || Some(display.to_owned()),
            |data| serde_json::from_str::<String>(data).ok(),
        );
        if let Some(raw) = raw
            && crate::number_format::validate(format).is_ok()
            && crate::number_format::text(&raw, format) == display
        {
            return Some(Self {
                raw,
                format: Some(format.into()),
            });
        }
        Some(Self {
            raw: display.into(),
            format: None,
        })
    }
}

impl ClipboardNumber {
    fn parse(
        cell: &formats::Element,
        display: &str,
        system: crate::date_format::DateSystem,
    ) -> Option<Self> {
        let raw = cell.attr("data-wxele-number")?;
        let format = cell.attr("data-wxele-number-format")?;
        if raw.len() > 128
            || !raw.parse::<f64>().is_ok_and(f64::is_finite)
            || crate::number_format::validate(format).is_err()
            || crate::number_format::numeric_in(raw, format, system) != display
        {
            return None;
        }
        Some(Self {
            raw: raw.into(),
            format: format.into(),
            system,
        })
    }

    fn into_input(self, target: crate::date_format::DateSystem) -> Option<(String, String)> {
        let number = self.raw.parse::<f64>().ok()?;
        let input = if self.system != target
            && crate::number_format::is_calendar_number(number, &self.format)
        {
            self.system.convert_serial(number, target)?.to_string()
        } else {
            self.raw
        };
        Some((input, self.format))
    }
}

fn clipboard_borders(cell: &formats::Element) -> Option<CellBorders> {
    let data = cell.attr("data-wxele-borders")?;
    if data.is_empty() {
        return Some(CellBorders::default());
    }
    if data.len() > 1024 {
        return None;
    }
    let borders: CellBorders = serde_json::from_str(data).ok()?;
    let supported = [
        &borders.left,
        &borders.right,
        &borders.top,
        &borders.bottom,
        &borders.diagonal,
    ]
    .into_iter()
    .flatten()
    .all(|border| border.style == "none" || clipboard_css_stroke(&border.style).is_some());
    supported.then_some(borders)
}

fn clipboard_appearance(cell: &formats::Element) -> Option<Style> {
    let font = cell.attr("data-wxele-font")?;
    let css = cell.attr("style")?;
    let styles = css
        .split_once("font-family:")
        .map_or(css, |(plain, _)| plain);
    let mut style = Style::default();
    style.text_language = cell
        .attr("lang")
        .filter(|lang| valid_clipboard_language(lang))
        .map(str::to_owned);
    style.font_charset = cell
        .attr("data-wxele-charset")
        .and_then(|value| value.parse().ok());
    if !font.is_empty() && !font.chars().any(char::is_control) && font.encode_utf16().count() <= 255
    {
        style.font = font.into();
    }
    let color = |text: &str| {
        let hex = text.strip_prefix('#').filter(|hex| hex.len() == 6)?;
        let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        Some([r, g, b])
    };
    let reading = cell.name == "rt";
    let minimum_size = if reading { 0.05 } else { 1. };
    let mut valid_size = false;
    let mut double_underline = false;
    for (property, value) in styles.split(';').filter_map(|entry| entry.split_once(':')) {
        match (property, value) {
            ("font-size", value) => {
                if let Some(points) = value.strip_suffix("pt").and_then(|v| v.parse().ok())
                    && (minimum_size..=409.).contains(&points)
                {
                    style.size = points;
                    valid_size = true;
                }
            }
            ("font-weight", "bold") => style.bold = true,
            ("font-style", "italic") => style.italic = true,
            ("color", value) => {
                if let Some(color) = color(value) {
                    style.color = color;
                }
            }
            ("background-color", value) => style.fill = color(value),
            ("text-decoration-line", value) => {
                for effect in value.split_whitespace() {
                    match effect {
                        "underline" => style.underline = "single".into(),
                        "line-through" => style.strike = true,
                        _ => {}
                    }
                }
            }
            ("text-decoration-style", "double") => double_underline = true,
            ("text-align", "left" | "center" | "right" | "justify") => {
                style.horizontal = value.into()
            }
            ("vertical-align", "top") => style.vertical = "top".into(),
            ("vertical-align", "middle") => style.vertical = "center".into(),
            _ => {}
        }
    }
    if double_underline && style.underline == "single" {
        style.underline = "double".into();
    }
    if let Some((script, underline)) = cell
        .attr("data-wxele-font-effects")
        .and_then(|effects| effects.split_once(' '))
    {
        style.cell_script = match script {
            "1" => crate::model::CellTextScript::Superscript,
            "2" => crate::model::CellTextScript::Subscript,
            _ => crate::model::CellTextScript::Baseline,
        };
        if matches!(
            underline,
            "none" | "single" | "double" | "singleAccounting" | "doubleAccounting"
        ) {
            style.underline = underline.into();
        }
    }
    (!reading || valid_size).then_some(style)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct WordRowLayout {
    pub height: u16,
    pub exact: bool,
    pub cant_split: bool,
}

struct ClipboardTable {
    row_layouts: Vec<WordRowLayout>,
    header_rows: usize,
    widths: Option<Vec<f32>>,
    cells: Vec<Vec<ClipboardCell>>,
    merges: Vec<(usize, usize, usize, usize)>,
}

fn clipboard_cell(
    cell: &formats::Element,
    value: &str,
    system: Option<crate::date_format::DateSystem>,
) -> Option<ClipboardCell> {
    use formats::Node::{Element, Text};
    fn text_segment(node: &formats::Node) -> Option<&str> {
        match node {
            Text(text) => Some(text),
            Element(node) if node.name == "br" && node.children.is_empty() => Some("\n"),
            _ => None,
        }
    }
    let mut base = String::new();
    let mut length = 0;
    let mut runs = Vec::new();
    let mut formatting = Vec::new();
    let mut originals = Vec::new();
    for node in &cell.children {
        if let Element(node) = node
            && node.name == "ruby"
        {
            let (Element(reading), parent) = node.children.split_last()? else {
                return None;
            };
            if reading.name != "rt" {
                return None;
            }
            let start = length;
            for segment in parent {
                let segment = text_segment(segment)?;
                length += segment.encode_utf16().count();
                base.push_str(segment);
            }
            let reading_text = reading
                .children
                .iter()
                .map(text_segment)
                .collect::<Option<String>>()?;
            let alignment = match reading.attr("data-wxele-ruby-align") {
                Some("noControl") => Some(PhoneticAlignment::NoControl),
                Some("left") => Some(PhoneticAlignment::Left),
                Some("center") => Some(PhoneticAlignment::Center),
                Some("distributed") => Some(PhoneticAlignment::Distributed),
                _ => None,
            };
            formatting.push((clipboard_appearance(reading), alignment));
            let original = reading
                .attr("data-wxele-ruby-raw")
                .and_then(|text| serde_json::from_str::<String>(text).ok());
            originals.push(
                reading
                    .attr("data-wxele-ruby-type")
                    .and_then(PhoneticType::from_xml)
                    .zip(original)
                    .filter(|(kind, raw)| kind.display(raw) == reading_text),
            );
            runs.push(PhoneticRun {
                start,
                end: length,
                text: reading_text,
            });
        } else {
            let segment = text_segment(node)?;
            length += segment.encode_utf16().count();
            base.push_str(segment);
        }
    }
    if base.replace("\r\n", "\n") != value.replace("\r\n", "\n") {
        return None;
    }
    // Both flavors must use the same offsets before attaching readings.
    if base != value {
        runs.clear();
    }
    let phonetic_type = originals
        .first()
        .and_then(Option::as_ref)
        .map(|(kind, _)| *kind)
        .filter(|kind| {
            !runs.is_empty()
                && originals
                    .iter()
                    .all(|original| original.as_ref().is_some_and(|(other, _)| kind == other))
        });
    if phonetic_type.is_some() {
        for (run, original) in runs.iter_mut().zip(originals) {
            if let Some((_, text)) = original {
                run.text = text;
            }
        }
    }
    retain_valid_phonetic_runs(&base, &mut runs);
    // The workbook model stores one reading style per cell.
    let (phonetic_font, phonetic_alignment) = formatting
        .first()
        .filter(|first| !runs.is_empty() && formatting.iter().all(|item| item == *first))
        .cloned()
        .unwrap_or_default();
    let mut imported = ClipboardCell {
        rich_text: (base == value)
            .then(|| cell.attr("data-wxele-rich-text"))
            .flatten()
            .and_then(|data| serde_json::from_str::<Vec<CellTextRun>>(data).ok())
            .filter(|runs| valid_clipboard_text_runs(&base, runs))
            .unwrap_or_default(),
        phonetic_type: if runs.is_empty() { None } else { phonetic_type },
        runs,
        phonetic_font,
        phonetic_alignment,
        phonetic_hidden: false,
        appearance: clipboard_appearance(cell),
        alignment: cell
            .attr("data-wxele-alignment")
            .and_then(ClipboardAlignment::parse),
        borders: clipboard_borders(cell),
        complex_fill: cell
            .attr("data-wxele-fill")
            .and_then(ClipboardComplexFill::parse),
        number: system.and_then(|system| ClipboardNumber::parse(cell, value, system)),
        text: ClipboardText::parse(cell, value),
    };
    if imported.runs.is_empty()
        && base == value
        && let Some(mut hidden) = cell
            .attr("data-wxele-hidden-ruby")
            .and_then(|value| serde_json::from_str::<ClipboardHiddenRuby>(value).ok())
    {
        let count = hidden.runs.len();
        retain_valid_phonetic_runs(&base, &mut hidden.runs);
        if count > 0 && count == hidden.runs.len() {
            imported.runs = hidden.runs;
            imported.phonetic_font = hidden.font.and_then(ClipboardRubyFont::into_style);
            imported.phonetic_alignment = hidden.alignment;
            imported.phonetic_type = hidden.kind;
            imported.phonetic_hidden = true;
        }
    }
    Some(imported)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn append_cell_style(html: &mut String, style: &Style, outline: &CellBorders) {
    let mut css = clipboard_font_css(style);
    if let Some(CellFill::Solid([r, g, b])) = style.visible_cell_fill() {
        let _ = write!(css, "background-color:#{r:02X}{g:02X}{b:02X};");
    }
    for (side, border) in [
        ("left", &style.borders.left),
        ("right", &style.borders.right),
        ("top", &style.borders.top),
        ("bottom", &style.borders.bottom),
    ] {
        let Some(border) = border else {
            continue;
        };
        let Some(stroke) = clipboard_css_stroke(&border.style) else {
            continue;
        };
        let width = crate::cells::border_width(&border.style);
        let [r, g, b] = border.color;
        let _ = write!(
            css,
            "border-{side}:{width}pt {stroke} #{r:02X}{g:02X}{b:02X};"
        );
    }
    match style.horizontal.as_str() {
        "left" | "center" | "right" | "justify" => {
            let _ = write!(css, "text-align:{};", style.horizontal);
        }
        _ => {}
    }
    match style.vertical.as_str() {
        "top" => css.push_str("vertical-align:top;"),
        "center" => css.push_str("vertical-align:middle;"),
        _ => css.push_str("vertical-align:bottom;"),
    }
    if style.wrap {
        css.push_str("white-space:pre-wrap;");
    }
    match style.reading_order {
        CellReadingOrder::Context => {}
        CellReadingOrder::LeftToRight => css.push_str("direction:ltr;"),
        CellReadingOrder::RightToLeft => css.push_str("direction:rtl;"),
    }
    append_clipboard_font_family(&mut css, &style.font);
    let _ = write!(
        html,
        " style=\"{}\" data-wxele-font=\"{}\"",
        escape(&css),
        escape(&style.font)
    );
    append_clipboard_font_language(html, style);
    let _ = write!(
        html,
        " data-wxele-font-effects=\"{} {}\"",
        style.cell_script as u16,
        escape(&style.underline)
    );
    let _ = write!(
        html,
        " data-wxele-alignment=\"{} {} {} {} {} {} {} {}\"",
        escape(&style.horizontal),
        escape(&style.vertical),
        style.reading_order as u8,
        u8::from(style.wrap),
        u8::from(style.justify_last_line),
        u8::from(style.shrink_to_fit),
        style.indent,
        style.text_rotation,
    );
    let borders = if *outline == CellBorders::default() {
        String::new()
    } else {
        serde_json::to_string(outline).expect("serialize cell borders")
    };
    let _ = write!(html, " data-wxele-borders=\"{}\"", escape(&borders));
}

fn word_edge(edge: &Option<WordBorder>) -> Option<CellBorder> {
    let edge = edge.as_ref().filter(|e| e.width > 0.)?;
    let medium = edge.width >= 1.;
    let kind = match edge.style.as_str() {
        "nil" | "none" => return None,
        "double" => "double",
        "dotted" => "dotted",
        "dashSmallGap" | "dashed" => if medium { "mediumDashed" } else { "dashed" },
        "dotDash" => if medium { "mediumDashDot" } else { "dashDot" },
        "dotDotDash" => if medium { "mediumDashDotDot" } else { "dashDotDot" },
        "dashDotStroked" => "slantDashDot",
        _ if edge.width >= 1.875 => "thick",
        _ if medium => "medium",
        _ if edge.width <= 0.25 => "hair",
        _ => "thin",
    };
    Some(CellBorder { style: kind.into(), color: edge.color })
}

fn word_cell_layout(style: &mut Style, cell: &formats::docx_tables::Cell, last: &formats::docx_tables::Cell) {
    let down = word_edge(&cell.diagonals[0]);
    let up = word_edge(&cell.diagonals[1]);
    style.borders = CellBorders {
        top: word_edge(&cell.borders[0]),
        right: word_edge(&cell.borders[1]),
        bottom: word_edge(&last.borders[2]).or_else(|| word_edge(&cell.borders[2])),
        left: word_edge(&cell.borders[3]),
        diagonal_down: down.is_some(),
        diagonal_up: up.is_some(),
        diagonal: down.or(up),
    };
    style.fill = cell.fill.and_then(|fill| fill.background);
    style.vertical = cell.vertical.clone();
    style.shrink_to_fit = cell.fit_text;
    style.wrap = !cell.no_wrap && !cell.fit_text;
}

fn append_word_font(html: &mut String, style: &Style) {
    let mut css = clipboard_font_css(style);
    append_clipboard_font_family(&mut css, &style.font);
    let _ = write!(html, " style=\"{}\" data-wxele-font=\"{}\"", escape(&css), escape(&style.font));
    append_clipboard_font_language(html, style);
}

// Word indexes paragraph runs in UTF-8 bytes. Build the HTML around the original
// slices and let clipboard_cell count UTF-16 units only once, at import.
pub(crate) fn append_word_cell(
    html: &mut String,
    value: &str,
    paragraphs: &[Paragraph],
    spans: &[Vec<formats::word_runs::Span>],
    layout: Option<(&formats::docx_tables::Cell, &formats::docx_tables::Cell)>,
) -> Result<()> {
    use formats::word_runs::RubyAlignment;
    let mut runs = Vec::new();
    let mut offset = 0;
    let mut cursor = 0;
    let mut body = String::new();
    let plain = |s: &str| escape(s).replace('\n', "<br>");
    for (paragraph, line) in paragraphs.iter().zip(spans) {
        for span in line {
            let range = offset + span.range.start..offset + span.range.end;
            let style = &span.style;
            if !range.is_empty() {
                runs.push(CellTextRun {
                    range: range.clone(),
                    font: Some(style.font.clone()),
                    text_language: style.text_language.clone(),
                    font_charset: style.font_charset,
                    size: Some(style.size),
                    color: Some(style.color),
                    bold: Some(style.bold),
                    italic: Some(style.italic),
                    strike: Some(style.strike || span.double_strike),
                    underline: Some(style.underline.clone()),
                    script: None,
                });
            }
            let Some(ruby) = &span.ruby else { continue };
            let end = range.start + ruby.base_bytes;
            let prefix = value.get(cursor..range.start).ok_or("ルビの位置が不正です")?;
            let base = value.get(range.start..end).ok_or("ルビの範囲が不正です")?;
            let alignment = match ruby.alignment {
                RubyAlignment::Left | RubyAlignment::LineLeft | RubyAlignment::Start => "left",
                RubyAlignment::DistributeLetter | RubyAlignment::DistributeSpace => "distributed",
                _ => "center",
            };
            let _ = write!(body, "{}<ruby>{}<rt data-wxele-ruby-align=\"{alignment}\"", plain(prefix), plain(base));
            let mut font = ruby.style.clone().unwrap_or_else(|| style.clone());
            font.size = ruby.size.unwrap_or_else(|| default_ruby_size(style.size));
            append_word_font(&mut body, &font);
            let _ = write!(body, ">{}</rt></ruby>", plain(&ruby.reading));
            cursor = end;
        }
        offset += paragraph.text.len() + 1;
    }
    if let Some((cell, last)) = layout {
        let mut style = spans.iter().flatten().next().map(|s| &s.style)
            .or_else(|| paragraphs.first().map(|p| &p.style)).cloned().unwrap_or_default();
        word_cell_layout(&mut style, cell, last);
        if let Some(first) = paragraphs.first() {
            style.horizontal = match first.format.alignment {
                ParagraphAlignment::Left => "left",
                ParagraphAlignment::Center => "center",
                ParagraphAlignment::Right => "right",
                ParagraphAlignment::Justify => "justify",
                ParagraphAlignment::Distributed => "distributed",
            }.into();
            if first.format.word_right_to_left {
                style.reading_order = CellReadingOrder::RightToLeft;
            }
        }
        append_cell_style(html, &style, &style.borders);
    }
    if valid_clipboard_text_runs(value, &runs) && runs.len() > 1 {
        let encoded = serde_json::to_string(&runs).map_err(|e| e.to_string())?;
        let _ = write!(html, " data-wxele-rich-text=\"{}\"", escape(&encoded));
    }
    html.push('>');
    html.push_str(&body);
    html.push_str(&plain(&value[cursor..]));
    html.push_str("</td>");
    Ok(())
}

// Reject a lossy transfer before replacing the user's clipboard.
pub(crate) fn validate_word_table_copy(text: &str, html: &str) -> Result<()> {
    let rows = rectangular_text(text)?;
    if clipboard_table(html, &rows).is_none() {
        return Err("表の結合または文字列を保持できません".into());
    }
    Ok(())
}

fn clipboard_table(html: &str, values: &[Vec<String>]) -> Option<ClipboardTable> {
    if html.len() > MAX_TEXT
        || !(html.contains("<ruby>")
            || html.contains(" data-wxele-header-rows=")
            || html.contains(" data-wxele-min-twips=")
            || html.contains(" data-wxele-font=")
            || html.contains(" data-wxele-rich-text=")
            || html.contains(" data-wxele-alignment=")
            || html.contains(" data-wxele-fill=")
            || html.contains(" data-wxele-text-format=")
            || html.contains(" data-wxele-hidden-ruby="))
    {
        return None;
    }
    let start = html.find("<table data-wxele-copy=")?;
    let fragment = &html[start..];
    let end = fragment.find("</table>")? + "</table>".len();
    let table = formats::xml_for_structural_edit(&fragment[..end].replace("<br>", "<br/>")).ok()?;
    let system = match table.attr("data-wxele-date-system") {
        Some("1900") => Some(crate::date_format::DateSystem::Excel1900),
        Some("1904") => Some(crate::date_format::DateSystem::Excel1904),
        _ => None,
    };
    let height = values.len();
    let width = values.first()?.len();
    if table.elements().count() != height {
        return None;
    }
    let mut occupied = vec![vec![false; width]; height];
    let widths = table.attr("data-wxele-widths")
        .filter(|raw| width <= 63 && raw.len() <= 4096)
        .and_then(|raw| raw.split_ascii_whitespace()
            .map(str::parse::<f32>).collect::<std::result::Result<Vec<_>, _>>().ok())
        .filter(|v| v.len() == width && v.iter().all(|x| x.is_finite() && *x >= 0.));
    let mut imported = ClipboardTable {
        row_layouts: Vec::new(),
        header_rows: table.attr("data-wxele-header-rows")
            .and_then(|raw| raw.parse::<usize>().ok())
            .filter(|&count| count < height)
            .unwrap_or(0),
        widths,
        cells: values
            .iter()
            .map(|row| row.iter().map(|_| ClipboardCell::default()).collect())
            .collect(),
        merges: Vec::new(),
    };
    let span = |cell: &formats::Element, key| {
        cell.attr(key)
            .unwrap_or("1")
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
    };
    for (top, row) in table.elements().enumerate() {
        if row.name != "tr" {
            return None;
        }
        if height <= 1000 && width <= 63 {
            let word = table.attr("data-wxele-copy") == Some("word");
            let height = row.attr("data-wxele-min-twips")
                .and_then(|raw| raw.parse::<u16>().ok())
                .filter(|v| if word { (1..=31680).contains(v) } else { (2..=8190).contains(v) })
                .unwrap_or(0);
            imported.row_layouts.push(WordRowLayout {
                height,
                exact: word && row.attr("data-wxele-height-rule") == Some("exact"),
                cant_split: word && row.attr("data-wxele-cant-split") == Some("1"),
            });
        }
        let mut left = 0;
        for cell in row.elements() {
            left += occupied[top].get(left..)?.iter().position(|&used| !used)?;
            let bottom = top.checked_add(span(cell, "rowspan")?)?;
            let right = left.checked_add(span(cell, "colspan")?)?;
            if cell.name != "td" || bottom > height || right > width {
                return None;
            }
            for row in top..bottom {
                for col in left..right {
                    if occupied[row][col]
                        || (row, col) != (top, left) && !values[row][col].is_empty()
                    {
                        return None;
                    }
                    occupied[row][col] = true;
                }
            }
            imported.cells[top][left] = clipboard_cell(cell, &values[top][left], system)?;
            if bottom > top + 1 || right > left + 1 {
                imported.merges.push((top, left, bottom - 1, right - 1));
            }
            left = right;
        }
        if occupied[top].iter().any(|&used| !used) {
            return None;
        }
    }
    Some(imported)
}

#[derive(Default)]
pub(crate) struct WordCellFormat {
    pub style: Option<Style>,
    pub readings: Vec<PhoneticRun>,
    pub rich_text: Vec<CellTextRun>,
    pub borders: CellBorders,
    pub reading_font: Option<Style>,
    pub alignment: Option<PhoneticAlignment>,
    pub span: usize,
    pub vertical: Option<&'static str>,
    pub covered: bool,
}

#[derive(Default)]
pub(crate) struct WordTableFormat {
    pub row_layouts: Vec<WordRowLayout>,
    pub header_rows: usize,
    pub cells: Vec<WordCellFormat>,
    pub widths: Option<Vec<f32>>,
}

pub(crate) fn word_cell_formats(
    html: &str,
    values: &[Vec<String>],
) -> Option<WordTableFormat> {
    let table = clipboard_table(html, values)?;
    // Repeating half of a vertical merge would detach its continuation cells.
    let header_rows = if table.merges.iter().any(|&(top, _, bottom, _)| {
        top < table.header_rows && bottom >= table.header_rows
    }) {
        0
    } else {
        table.header_rows
    };
    let width = values.first()?.len();
    let mut cells = table.cells.into_iter().flatten().map(|mut cell| {
        if cell.phonetic_hidden {
            cell.runs.clear();
        }
        if let Some(kind) = cell.phonetic_type {
            for run in &mut cell.runs {
                run.text = kind.display(&run.text);
            }
        }
        if let Some(alignment) = cell.alignment {
            alignment.apply(cell.appearance.get_or_insert_with(Style::default));
        }
        if let Some(style) = &mut cell.appearance
            && style.horizontal == "general" && cell.number.is_some()
        {
            style.horizontal = "right".into();
        }
        WordCellFormat {
            style: cell.appearance,
            readings: cell.runs,
            rich_text: cell.rich_text,
            borders: cell.borders.unwrap_or_default(),
            reading_font: cell.phonetic_font,
            alignment: cell.phonetic_alignment,
            ..Default::default()
        }
    }).collect::<Vec<_>>();
    for (top, left, bottom, right) in table.merges {
        let outline = cells[top * width + left].borders.clone();
        for row in top..=bottom {
            let index = row * width + left;
            cells[index].borders = outline.clone();
            if row > top {
                cells[index].borders.top = None;
                cells[index].borders.diagonal = None;
            }
            if row < bottom {
                cells[index].borders.bottom = None;
            }
            cells[index].span = right - left + 1;
            if top != bottom {
                cells[index].vertical = Some(if row == top { "restart" } else { "continue" });
                if row != top {
                    cells[index].style = cells[top * width + left].style.clone();
                }
            }
            for col in left + 1..=right {
                cells[row * width + col].covered = true;
            }
        }
    }
    Some(WordTableFormat {
        header_rows,
        row_layouts: table.row_layouts,
        cells,
        widths: table.widths,
    })
}

pub(crate) fn paste_text_with_html(
    doc: &mut Document,
    index: usize,
    at: (u32, u32),
    text: &str,
    html: Option<&str>,
    visible_rows: Option<&std::collections::BTreeSet<u32>>,
) -> Result<PrintArea> {
    paste_external_cells(doc, index, at, text, html, visible_rows, None, |_, _, _| None)
}

// Only infer types for unannotated text supplied by the user. Internal
// operations such as formula insertion and fill use the literal wrapper.
pub(crate) fn paste_external_cells(
    doc: &mut Document,
    index: usize,
    mut at: (u32, u32),
    text: &str,
    html: Option<&str>,
    visible_rows: Option<&std::collections::BTreeSet<u32>>,
    visible_block: Option<PrintArea>,
    mut infer: impl FnMut(u32, u32, &str) -> Option<(String, String)>,
) -> Result<PrintArea> {
    let rows = parse_text(text)?;
    let mut imported = html.and_then(|html| clipboard_table(html, &rows));
    let legacy = doc.is_legacy_xls();
    let date_system = doc.date_system;
    let ss = sheets(doc)?;
    let dest = ss.get(index).ok_or("シートがありません")?;
    let merges = merge_ranges(dest)?;
    if visible_block.is_none() && rows.len() == 1
        && rows[0].len() == 1
        && let Some(m) = merges
            .iter()
            .find(|m| contains(**m, (at.0, at.1, at.0, at.1)))
    {
        at = (m.0, m.1);
    }
    let limits = doc.sheet_cell_limits();
    let height = rows.len();
    let width = rows[0].len();
    let (destination_rows, columns) = if let Some(block) = visible_block {
        visible_destinations(dest, block, limits, visible_rows, height as u32, width as u32)?
    } else {
        let right = at.1.checked_add(width as u32 - 1).ok_or("貼り付け範囲が範囲外です")?;
        validate((at.0, at.1, at.0, right), limits)?;
        let targets = if let Some(visible) = visible_rows {
            visible_paste_rows(visible, at.0, limits.0, height)?
        } else {
            let bottom = at.0.checked_add(height as u32 - 1).ok_or("貼り付け範囲が範囲外です")?;
            validate((at.0, at.1, bottom, right), limits)?;
            (at.0..=bottom).collect()
        };
        (targets, (at.1..=right).collect())
    };
    let copies = (destination_rows.len() / height) * (columns.len() / width);
    if copies > 1 {
        let bytes = text.len().saturating_add(if imported.is_some() { html.map_or(0, str::len) } else { 0 });
        let mut budget = MAX_PASTE_INPUT;
        charge_paste_input(&mut budget, bytes.saturating_mul(copies))?;
    }
    let area = (destination_rows[0], columns[0], *destination_rows.last().unwrap(), *columns.last().unwrap());
    if dest.cells_protected() {
        for &row in &destination_rows {
            for &col in &columns {
                dest.check_cell_write(row, col)?;
            }
        }
    }
    let mut replaced_merges = Vec::new();
    if destination_rows.len() > 1 || columns.len() > 1 {
        for (index, &(top, left, bottom, merge_right)) in merges.iter().enumerate() {
            let x = columns.partition_point(|&col| col < left);
            let y = columns.partition_point(|&col| col <= merge_right);
            if x == y {
                continue;
            }
            let start = destination_rows.partition_point(|&row| row < top);
            let end = destination_rows.partition_point(|&row| row <= bottom);
            if start == end {
                continue;
            }
            if imported.is_none() {
                return Err("複数セルのテキストは結合セルのない範囲に貼り付けてください".into());
            }
            if y - x != (merge_right - left + 1) as usize || end - start != (bottom - top + 1) as usize {
                return Err("貼り付け先の結合セル全体を選択してください".into());
            }
            replaced_merges.push(index);
        }
    }
    let mut new_merges = Vec::new();
    if let Some(table) = &imported {
        if legacy
            && table
                .cells
                .iter()
                .flatten()
                .any(|cell| matches!(cell.complex_fill, Some(ClipboardComplexFill::Gradient(_))))
        {
            return Err(
                "セルのグラデーションは XLS に保存できません。XLSX で保存してください。".into(),
            );
        }
        for &(top, left, bottom, right) in &table.merges {
            for ys in destination_rows.chunks_exact(height) {
                for xs in columns.chunks_exact(width) {
                    if ys[bottom] - ys[top] != (bottom - top) as u32 {
                        return Err("結合セルは連続した表示行に貼り付けてください".into());
                    }
                    if xs[right] - xs[left] != (right - left) as u32 {
                        return Err("結合セルは連続した表示列に貼り付けてください".into());
                    }
                    new_merges.push(rect_text((ys[top], xs[left], ys[bottom], xs[right])));
                }
            }
        }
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
    let mut merge_index = 0;
    sheet.merges.retain(|_| {
        let keep = replaced_merges.binary_search(&merge_index).is_err();
        merge_index += 1;
        keep
    });
    sheet.merges.extend(new_merges);
    for (dy, row) in destination_rows.into_iter().enumerate() {
        let offset = dy % height;
        for (dx, &col) in columns.iter().enumerate() {
            let dc = dx % width;
            let value = rows[offset][dc].clone();
            let cell = sheet.ensure_cell(row, col);
            if cell.phonetic_text.is_some() {
                cell.clear_phonetic();
            }
            let ClipboardCell {
                rich_text,
                mut runs,
                phonetic_font,
                phonetic_alignment,
                phonetic_type,
                phonetic_hidden,
                appearance,
                alignment,
                borders,
                complex_fill,
                number,
                text,
            } = imported
                .as_mut()
                .map_or_else(ClipboardCell::default, |table| {
                    if copies == 1 {
                        std::mem::take(&mut table.cells[offset][dc])
                    } else {
                        table.cells[offset][dc].clone()
                    }
                });
            if let Some(appearance) = appearance {
                cell.style.font = appearance.font;
                cell.style.text_language = appearance.text_language;
                cell.style.font_charset = appearance.font_charset;
                cell.style.size = appearance.size;
                cell.style.bold = appearance.bold;
                cell.style.italic = appearance.italic;
                cell.style.cell_script = appearance.cell_script;
                cell.style.underline = appearance.underline;
                cell.style.strike = appearance.strike;
                cell.style.color = appearance.color;
                cell.style.fill = appearance.fill;
                cell.style.stripe_fill = None;
                cell.style.gradient_fill = None;
                cell.style.horizontal = appearance.horizontal;
                cell.style.vertical = appearance.vertical;
            }
            if let Some(borders) = borders {
                cell.style.borders = borders;
            }
            if let Some(alignment) = alignment {
                alignment.apply(&mut cell.style);
            }
            if let Some(fill) = complex_fill {
                fill.apply(&mut cell.style);
            }
            if legacy
                && runs
                    .iter()
                    .map(|run| run.text.encode_utf16().count())
                    .sum::<usize>()
                    > usize::from(u16::MAX)
            {
                runs.clear();
            }
            let annotated = !runs.is_empty() || !rich_text.is_empty();
            let text = text.filter(|text| !annotated || text.raw == value);
            if annotated || text.is_some() {
                let (value, format) = text
                    .map(|text| (text.raw, text.format))
                    .unwrap_or((value, None));
                if let Some(format) = format {
                    cell.style.number_format = format;
                }
                let input = if Cell::needs_text_prefix(&value) {
                    format!("'{value}")
                } else {
                    value
                };
                cell.set_input(input);
                if annotated {
                    cell.original_input = Some(cell.input.clone());
                }
                if !rich_text.is_empty() {
                    cell.rich_text_runs = rich_text;
                    cell.rich_text_edited = true;
                }
            } else {
                if let Some((input, format)) =
                    match number {
                        Some(number) => number.into_input(date_system),
                        None => infer(row, col, &value),
                    }
                {
                    cell.style.number_format = format;
                    cell.set_input(input);
                } else {
                    cell.set_user_input(value);
                }
            }
            if !runs.is_empty() {
                cell.phonetic_text = Some(runs.iter().map(|run| run.text.as_str()).collect());
                cell.phonetic_runs = runs;
                cell.phonetic_font = phonetic_font;
                cell.phonetic_alignment = phonetic_alignment;
                cell.phonetic_type = phonetic_type;
                cell.show_phonetic = !phonetic_hidden;
                cell.phonetic_visibility = Some(!phonetic_hidden);
                cell.phonetic_edited = true;
            }
            if let Some(compiler) = &mut legacy_compiler {
                compiler.check_cell(&cell.input, &dest.name, row, col)?;
            }
            // Preserve explicit clipboard alignment and leave formula source
            // line breaks alone. Plain table fields need a visible second line.
            if imported.is_none() {
                cell.wrap_multiline_text();
            }
            if cell.show_phonetic || cell.style.wrap {
                sheet.track_cell_autofit_row(row, col);
            }
        }
    }
    next.dirty = true;
    next.recalculate();
    *doc = next;
    Ok(area)
}
#[test]
fn external_visible_table_repeats_ruby_and_rejects_a_split_merge_atomically() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    let c = ss[0].ensure_cell(1,1);
    c.input = "東京".into();
    c.original_input = Some(c.input.clone());
    c.style.bold = true;
    c.phonetic_text = Some("とうきょう".into());
    c.show_phonetic = true;
    ss[0].ensure_cell(1,2).input = "42".into();
    source.recalculate();
    let mut dest = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut dest.content else { unreachable!() };
    ss[0].hidden_columns.insert(2);
    ss[0].hidden_rows.insert(2);
    ss[0].ensure_cell(1,2).input = "hidden".into();
    ss[0].merges.push("A2:C2".into());
    let paste = |doc: &mut Document, source: &Document| {
        let copy = CopyBuffer::copy(source, 0, (1,1,1,2)).unwrap();
        paste_external_cells(doc, 0, (1,1), copy.text(), Some(&copy.html("other")),
            None, Some((1,1,3,3)), |_,_,_| None)
    };
    paste(&mut dest, &source).unwrap();
    let Content::Sheets(ss) = &dest.content else { unreachable!() };
    assert_eq!(ss[0].merges, ["A2:C2"]);
    assert_eq!(ss[0].cells["B1"].input, "hidden");
    for key in ["A1", "A3"] {
        assert!(ss[0].cells[key].style.bold);
        assert_eq!(ss[0].cells[key].phonetic_text.as_deref(), Some("とうきょう"));
    }
    assert_eq!(ss[0].cells["C3"].value, "42");
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    ss[0].merges.push("A1:B1".into());
    let before = serde_json::to_vec(&dest).unwrap();
    assert!(paste(&mut dest, &source).unwrap_err().contains("連続した表示列"));
    assert_eq!(serde_json::to_vec(&dest).unwrap(), before);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_html_preserves_formatted_numeric_results_across_date_systems() {
        use crate::date_format::DateSystem;
        let mut source = Document::new(Kind::Spreadsheet);
        source.date_system = DateSystem::Excel1904;
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (column, input, format) in [
            (1, "=1/8", "0.0%"),
            (2, "1234.567", "\"¥\"#,##0.00"),
            (3, "0", "yyyy-mm-dd"),
        ] {
            let cell = sheets[0].ensure_cell(1, column);
            cell.input = input.into();
            cell.style.number_format = format.into();
        }
        source.recalculate();
        let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 3)).unwrap();
        let html = copy.html("nonce");
        let mut destination = Document::new(Kind::Spreadsheet);
        paste_text_with_html(&mut destination, 0, (1, 1), copy.text(), Some(&html), None).unwrap();
        let Content::Sheets(sheets) = &destination.content else {
            unreachable!()
        };
        for (column, (expected, format)) in [
            ("0.125", "0.0%"),
            ("1234.567", "\"¥\"#,##0.00"),
            ("1462", "yyyy-mm-dd"),
        ]
        .into_iter()
        .enumerate()
        {
            let cell = sheets[0].cell(1, column as u32 + 1).unwrap();
            assert_eq!(cell.input, expected);
            assert_eq!(cell.style.number_format, format);
            assert_eq!(cell.display, copy.cells[column].display);
        }
    }

    #[test]
    fn clipboard_html_preserves_text_that_looks_like_numbers_or_formulas() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let cases = [
            ("'000123", "General", "000123"),
            ("'=1+2", "General", "=1+2"),
            ("'TRUE", "General", "TRUE"),
            ("'0012", "\"品番 \"@", "品番 0012"),
            ("=\"=7+8\"", "General", "=7+8"),
            ("'2026-12-03", "General", "2026-12-03"),
        ];
        for (i, (input, format, _)) in cases.into_iter().enumerate() {
            let cell = sheets[0].ensure_cell(1, i as u32 + 1);
            cell.input = input.into();
            cell.style.number_format = format.into();
        }
        source.recalculate();
        let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, cases.len() as u32)).unwrap();
        let html = copy.html("nonce");
        assert!(html.contains("data-wxele-text-value="));
        let mut target = Document::new(Kind::Spreadsheet);
        paste_text_with_html(&mut target, 0, (1, 1), copy.text(), Some(&html), None).unwrap();
        for extension in ["xls", "xlsx"] {
            let path = std::env::temp_dir().join(format!(
                "wxele-literal-clipboard-{}.{extension}",
                new_chart_id(),
            ));
            formats::save(&mut target.clone(), &path).unwrap();
            let reopened = formats::open(&path);
            std::fs::remove_file(path).unwrap();
            let mut reopened = reopened.unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = reopened.content else {
                unreachable!()
            };
            for (i, (_, format, display)) in cases.into_iter().enumerate() {
                let cell = sheets[0].cell(1, i as u32 + 1).unwrap();
                assert_eq!(cell.value_type, 2, "{extension}, {display}");
                assert!(cell.input.starts_with('\''), "{extension}, {display}");
                assert_eq!(cell.display, display, "{extension}, {display}");
                assert_eq!(cell.style.number_format, format, "{extension}, {display}");
            }
        }
    }

    #[test]
    fn clipboard_html_preserves_pattern_and_gradient_cell_fills() {
        let pattern = StripeFill::from_code(16, [35, 65, 95], [235, 225, 215]).unwrap();
        let gradient = CellGradient {
            angle: 0.,
            path: Some([0.2, 0.3, 0.7, 0.8]),
            stops: vec![
                (0, [40, 60, 80]),
                (35_000, [90, 40, 70]),
                (100_000, [220, 230, 240]),
            ],
        };
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let patterned = sheets[0].ensure_cell(1, 1);
        patterned.input = "模様".into();
        patterned.display = patterned.input.clone();
        patterned.style.stripe_fill = Some(pattern);
        let shaded = sheets[0].ensure_cell(1, 2);
        shaded.input = "階調".into();
        shaded.display = shaded.input.clone();
        shaded.style.gradient_fill = Some(gradient.clone());
        let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 2)).unwrap();
        let html = copy.html("nonce");
        let mut destination = Document::new(Kind::Spreadsheet);
        paste_text_with_html(&mut destination, 0, (2, 1), copy.text(), Some(&html), None).unwrap();
        let Content::Sheets(sheets) = &destination.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].cells["A2"].style.stripe_fill, Some(pattern));
        assert_eq!(sheets[0].cells["B2"].style.gradient_fill, Some(gradient));
        assert!(
            ClipboardComplexFill::parse(
                r#"{"Pattern":{"code":19,"foreground":[0,0,0],"background":[0,0,0]}}"#
            )
            .is_none()
        );
        assert!(
            ClipboardComplexFill::parse(
                r#"{"Gradient":{"angle":0,"stops":[[100001,[255,255,255]]]}}"#
            )
            .is_none()
        );

        let mut legacy = Document::new(Kind::Spreadsheet);
        legacy.path = Some("clipboard-fill.xls".into());
        let error = paste_text_with_html(&mut legacy, 0, (2, 1), copy.text(), Some(&html), None)
            .unwrap_err();
        assert!(error.to_string().contains("グラデーション"));
        let Content::Sheets(sheets) = &legacy.content else {
            unreachable!()
        };
        assert!(sheets[0].cells.is_empty());
        let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 1)).unwrap();
        paste_text_with_html(
            &mut legacy,
            0,
            (2, 1),
            copy.text(),
            Some(&copy.html("nonce")),
            None,
        )
        .unwrap();
        let Content::Sheets(sheets) = &legacy.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].cells["A2"].style.stripe_fill, Some(pattern));
    }

    #[test]
    fn clipboard_html_preserves_cell_text_runs_in_xls_and_xlsx() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let emoji = "👩‍💻";
        let word = "東京";
        let text = format!("{emoji}{word} Tie\u{302}ẽng");
        let run = CellTextRun {
            range: emoji.len()..emoji.len() + word.len(),
            font: Some("Noto Sans CJK JP".into()),
            size: Some(16.),
            bold: Some(true),
            script: Some(CellTextScript::Superscript),
            ..Default::default()
        };
        let cell = sheets[0].ensure_cell(1, 1);
        cell.input = text.clone();
        cell.display = text.clone();
        cell.original_input = Some(text.clone());
        cell.rich_text_runs = vec![run.clone()];

        let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 1)).unwrap();
        let html = copy.html("nonce");
        assert!(html.contains(" data-wxele-rich-text="));
        assert_eq!(copy.text(), text);
        let invalid = html.replace(
            &format!("&quot;start&quot;:{}", emoji.len()),
            "&quot;start&quot;:4",
        );
        assert_ne!(invalid, html);
        assert!(
            clipboard_table(&invalid, &[vec![text.clone()]])
                .unwrap()
                .cells[0][0]
                .rich_text
                .is_empty()
        );
        assert!(clipboard_table(&html, &[vec![format!("{text}X")]]).is_none());

        for extension in ["xls", "xlsx"] {
            let mut document = Document::new(Kind::Spreadsheet);
            paste_text_with_html(&mut document, 0, (1, 1), &text, Some(&html), None).unwrap();
            let path = std::env::temp_dir().join(format!(
                "wxele-rich-clipboard-{}.{extension}",
                new_chart_id()
            ));
            formats::save(&mut document, &path).unwrap();
            let reopened = formats::open(&path);
            std::fs::remove_file(path).unwrap();
            let Content::Sheets(sheets) = reopened.unwrap().content else {
                unreachable!()
            };
            let cell = sheets[0].cell(1, 1).unwrap();
            assert_eq!(cell.input, text);
            let styled = cell
                .rich_text_runs
                .iter()
                .find(|styled| styled.range == run.range)
                .unwrap();
            assert_eq!(styled.font, run.font);
            assert_eq!(styled.size, run.size);
            assert_eq!(styled.bold, run.bold);
            assert_eq!(styled.script, run.script);
        }
    }

    #[test]
    fn clipboard_html_round_trips_implicit_whole_cell_readings() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let base = "👩‍💻か\u{3099}山";
        let cell = Cell {
            input: base.into(),
            original_input: Some(base.into()),
            display: base.into(),
            phonetic_text: Some("がやま".into()),
            show_phonetic: true,
            ..Cell::default()
        };
        *sheets[0].ensure_cell(1, 1) = cell.clone();
        *sheets[0].ensure_cell(1, 2) = Cell {
            show_phonetic: false,
            ..cell
        };
        let copy = CopyBuffer::copy(&doc, 0, (1, 1, 1, 2)).unwrap();
        let html = copy.html("whole-cell-reading");
        assert_eq!(html.matches("<ruby>").count(), 1);
        assert_eq!(html.matches("data-wxele-hidden-ruby=").count(), 1);

        let mut pasted = Document::new(Kind::Spreadsheet);
        paste_text_with_html(&mut pasted, 0, (1, 1), copy.text(), Some(&html), None).unwrap();
        let Content::Sheets(sheets) = &pasted.content else {
            unreachable!()
        };
        for (column, visible) in [(1, true), (2, false)] {
            let cell = sheets[0].cell(1, column).unwrap();
            assert_eq!(cell.input, base);
            assert_eq!(cell.shows_current_phonetic(), visible);
            assert_eq!(
                cell.phonetic_runs,
                [PhoneticRun {
                    start: 0,
                    end: base.encode_utf16().count(),
                    text: "がやま".into(),
                }]
            );
        }
    }

    #[test]
    fn clipboard_html_exports_visible_phonetic_ranges_without_splitting_graphemes() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let prefix = "👩‍💻";
        let start = prefix.encode_utf16().count();
        let base = format!("{prefix}漢字&");
        let cell = Cell {
            input: format!("'{base}"),
            original_input: Some(format!("'{base}")),
            display: base.clone(),
            phonetic_text: Some("かんじ<&".into()),
            phonetic_runs: vec![PhoneticRun {
                start,
                end: start + 2,
                text: "かんじ<&".into(),
            }],
            phonetic_font: Some(Style {
                size: 3.,
                font: "Noto Sans CJK JP".into(),
                color: [43, 90, 163],
                bold: true,
                italic: true,
                underline: "double".into(),
                strike: true,
                ..Style::default()
            }),
            phonetic_alignment: Some(PhoneticAlignment::Distributed),
            phonetic_type: Some(PhoneticType::HalfWidthKatakana),
            show_phonetic: true,
            ..Cell::default()
        };
        sheets[0].cells.insert("A1".into(), cell.clone());
        sheets[0].cells.insert(
            "B1".into(),
            Cell {
                show_phonetic: false,
                phonetic_visibility: Some(false),
                ..cell.clone()
            },
        );
        let mut invalid = cell;
        invalid.phonetic_runs[0].start = 2;
        sheets[0].cells.insert("C1".into(), invalid);

        let copy = CopyBuffer::copy(&doc, 0, (1, 1, 1, 3)).unwrap();
        let html = copy.html("nonce");
        assert!(html.contains("👩‍💻<ruby>漢字<rt style=\"font-size:3pt;"));
        assert!(html.contains("data-wxele-ruby-align=\"distributed\""));
        assert!(html.contains("data-wxele-ruby-type=\"halfwidthKatakana\""));
        assert!(html.contains(">ｶﾝｼﾞ&lt;&amp;</rt>"));
        assert_eq!(html.matches("<ruby>").count(), 1);
        assert_eq!(html.matches("data-wxele-hidden-ruby=").count(), 1);
        assert_eq!(html.matches("👩‍💻漢字&amp;").count(), 2);
        assert_eq!(copy.text(), format!("{base}\t{base}\t{base}"));
        assert!(copy.matches("nonce", copy.text(), Some(&html)));

        let hidden_only = CopyBuffer::copy(&doc, 0, (1, 2, 1, 2)).unwrap();
        let html_without_cell_font = hidden_only
            .html("nonce")
            .replace(" data-wxele-font=", " data-unused-font=");
        assert!(!html_without_cell_font.contains("<ruby>"));

        let mut destination = Document::new(Kind::Spreadsheet);
        paste_text_with_html(
            &mut destination,
            0,
            (1, 2),
            hidden_only.text(),
            Some(&html_without_cell_font),
            None,
        )
        .unwrap();
        paste_text_with_html(&mut destination, 0, (2, 1), copy.text(), Some(&html), None).unwrap();
        paste_text_with_html(
            &mut destination,
            0,
            (3, 1),
            &copy.text().replace("漢字", "別の文字"),
            Some(&html),
            None,
        )
        .unwrap();
        paste_text_with_html(
            &mut destination,
            0,
            (4, 1),
            copy.text(),
            Some(&html.replace("かんじ", "不一致")),
            None,
        )
        .unwrap();
        if let Content::Sheets(sheets) = &mut destination.content {
            sheets[0]
                .ensure_cell(2, 5)
                .set_user_input("=PHONETIC(A2)".into());
            sheets[0]
                .ensure_cell(2, 6)
                .set_user_input("=PHONETIC(B2)".into());
        }
        destination.recalculate();
        let Content::Sheets(sheets) = &destination.content else {
            unreachable!()
        };
        let pasted = &sheets[0].cells["A2"];
        assert_eq!(pasted.display, base);
        assert_eq!(pasted.phonetic_runs, copy.cells[0].phonetic_runs);
        assert_eq!(pasted.phonetic_font, copy.cells[0].phonetic_font);
        assert_eq!(pasted.phonetic_alignment, copy.cells[0].phonetic_alignment);
        assert_eq!(pasted.phonetic_type, Some(PhoneticType::HalfWidthKatakana));
        assert_eq!(sheets[0].cells["E2"].display, "👩‍💻ｶﾝｼﾞ<&&");
        assert!(pasted.shows_current_phonetic());
        let hidden = &sheets[0].cells["B2"];
        let hidden_only = &sheets[0].cells["B1"];
        assert_eq!(hidden_only.phonetic_visibility, Some(false));
        assert_eq!(hidden_only.phonetic_runs, hidden.phonetic_runs);
        assert_eq!(hidden_only.phonetic_font, hidden.phonetic_font);
        assert!(hidden.has_current_phonetic());
        assert!(!hidden.shows_current_phonetic());
        assert_eq!(hidden.phonetic_visibility, Some(false));
        assert_eq!(hidden.phonetic_runs, pasted.phonetic_runs);
        assert_eq!(hidden.phonetic_font, pasted.phonetic_font);
        assert_eq!(hidden.phonetic_type, pasted.phonetic_type);
        assert_eq!(hidden.phonetic_alignment, pasted.phonetic_alignment);
        assert_eq!(sheets[0].cells["F2"].display, "👩‍💻ｶﾝｼﾞ<&&");
        assert!(!sheets[0].cells["A3"].has_current_phonetic());
        assert!(!sheets[0].cells["B3"].has_current_phonetic());
        assert_eq!(sheets[0].cells["A4"].phonetic_type, None);
        assert_eq!(
            sheets[0].cells["A4"].phonetic_text.as_deref(),
            Some("ｶﾝｼﾞ<&")
        );
    }

    #[test]
    fn clipboard_html_encodes_merge_spans_and_keeps_plain_text_ownership() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].merges = vec!["B2:C3".into(), "D3:D4".into()];
        for (address, display) in [
            ("B2", "結合"),
            ("C3", "covered"),
            ("D2", "adjacent"),
            ("D3", "vertical"),
            ("C4", "last"),
        ] {
            sheets[0].cells.insert(
                address.into(),
                Cell {
                    display: display.into(),
                    ..Cell::default()
                },
            );
        }
        let copy = CopyBuffer::copy(&doc, 0, (2, 2, 4, 4)).unwrap();
        let html = copy.html("nonce");
        assert!(html.contains("<td rowspan=\"2\" colspan=\"2\" style="));
        assert!(html.contains("</td></tr><tr><td rowspan=\"2\" style="));
        assert!(html.contains(">結合</td>"));
        assert!(html.contains(">adjacent</td>"));
        assert!(html.contains(">vertical</td>"));
        assert!(html.contains(">last</td>"));
        assert!(!html.contains("covered"));
        assert_eq!(html.matches("<td").count(), 5);
        assert!(copy.matches("nonce", copy.text(), Some(&html)));
        assert!(!copy.text().contains("covered"));
        assert_eq!(copy.cells[4].display, "covered");
        assert!(clipboard_table(&html, &parse_text(copy.text()).unwrap()).is_some());
        let mut destination = Document::new(Kind::Spreadsheet);
        assert_eq!(
            paste_text_with_html(&mut destination, 0, (10, 2), copy.text(), Some(&html), None)
                .unwrap(),
            (10, 2, 12, 4)
        );
        let Content::Sheets(sheets) = &destination.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].merges, ["B10:C11", "D11:D12"]);
        assert_eq!(sheets[0].cells["B10"].display, "結合");
        paste_text_with_html(&mut destination, 0, (10, 2), copy.text(), Some(&html), None).unwrap();
        assert!(
            paste_text_with_html(&mut destination, 0, (11, 2), copy.text(), Some(&html), None)
                .is_err()
        );
        let Content::Sheets(sheets) = &destination.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].merges, ["B10:C11", "D11:D12"]);
        let visible = [20, 22, 23].into_iter().collect();
        assert!(
            paste_text_with_html(
                &mut destination,
                0,
                (20, 2),
                copy.text(),
                Some(&html),
                Some(&visible)
            )
            .is_err()
        );
    }

    #[test]
    fn clipboard_preserves_a_vertical_merge_with_a_blank_last_row() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        sheets[0].merges.push("A2:A3".into());
        sheets[0].ensure_cell(2, 1).display = "東京".into();
        let copy = CopyBuffer::copy(&source, 0, (2, 1, 2, 1)).unwrap();
        assert_eq!(parse_text(copy.text()).unwrap(), [["東京"], [""]]);
        let mut destination = Document::new(Kind::Spreadsheet);
        paste_text_with_html(
            &mut destination,
            0,
            (10, 1),
            copy.text(),
            Some(&copy.html("nonce")),
            None,
        )
        .unwrap();
        let Content::Sheets(sheets) = &destination.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].merges, ["A10:A11"]);
        assert_eq!(sheets[0].cells["A10"].display, "東京");
    }

    #[test]
    fn clipboard_html_keeps_basic_cell_formatting_and_escapes_font_names() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].cells.insert(
            "A1".into(),
            Cell {
                input: "日本語 <&>".into(),
                display: "日本語 <&>".into(),
                style: Style {
                    font: "字'\\\"&".into(),
                    size: 14.5,
                    fill: Some([1, 35, 69]),
                    underline: "doubleAccounting".into(),
                    cell_script: crate::model::CellTextScript::Superscript,
                    strike: true,
                    horizontal: "right".into(),
                    vertical: "center".into(),
                    wrap: true,
                    reading_order: CellReadingOrder::RightToLeft,
                    indent: 2,
                    text_rotation: 135,
                    justify_last_line: true,
                    shrink_to_fit: true,
                    borders: CellBorders {
                        left: Some(CellBorder {
                            style: "thin".into(),
                            color: [1, 2, 3],
                        }),
                        right: Some(CellBorder {
                            style: "mediumDashDot".into(),
                            color: [4, 5, 6],
                        }),
                        top: Some(CellBorder {
                            style: "double".into(),
                            color: [7, 8, 9],
                        }),
                        bottom: Some(CellBorder {
                            style: "dotted".into(),
                            color: [10, 11, 12],
                        }),
                        diagonal: Some(CellBorder {
                            style: "dashDotDot".into(),
                            color: [13, 14, 15],
                        }),
                        diagonal_up: true,
                        ..CellBorders::default()
                    },
                    ..Style::default()
                },
                ..Cell::default()
            },
        );
        let copy = CopyBuffer::copy(&doc, 0, (1, 1, 1, 1)).unwrap();
        let html = copy.html("nonce");
        assert!(html.contains("font-family:'字\\27 \\5c &quot;&amp;';"));
        assert!(html.contains("font-size:14.5pt;"));
        assert!(html.contains("background-color:#012345;"));
        assert!(html.contains("border-collapse:collapse"));
        assert!(html.contains("border-left:0.5pt solid #010203;"));
        assert!(html.contains("border-right:1.5pt dashed #040506;"));
        assert!(html.contains("border-top:2.5pt double #070809;"));
        assert!(html.contains("border-bottom:0.5pt dotted #0A0B0C;"));
        assert!(html.contains("text-decoration-line:underline line-through;"));
        assert!(html.contains("text-decoration-style:double;"));
        assert!(html.contains("text-align:right;vertical-align:middle;"));
        assert!(html.contains("white-space:pre-wrap;direction:rtl;"));
        assert!(html.contains("日本語 &lt;&amp;&gt;"));
        assert!(copy.matches("nonce", copy.text(), Some(&html)));
        paste_text_with_html(&mut doc, 0, (2, 1), copy.text(), Some(&html), None).unwrap();
        let invalid = html.replace("right center 2 1 1 1 2 135", "right center 2 1 1 1 2 181");
        assert_ne!(invalid, html);
        paste_text_with_html(&mut doc, 0, (3, 1), copy.text(), Some(&invalid), None).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let pasted = &sheets[0].cells["A2"].style;
        assert_eq!(pasted.font, "字'\\\"&");
        assert_eq!(pasted.size, 14.5);
        assert_eq!(pasted.fill, Some([1, 35, 69]));
        assert_eq!(pasted.underline, "doubleAccounting");
        assert_eq!(
            pasted.cell_script,
            crate::model::CellTextScript::Superscript
        );
        assert!(pasted.strike);
        assert_eq!(pasted.horizontal, "right");
        assert_eq!(pasted.vertical, "center");
        assert!(pasted.wrap && pasted.justify_last_line && pasted.shrink_to_fit);
        assert_eq!(pasted.reading_order, CellReadingOrder::RightToLeft);
        assert_eq!(pasted.indent, 2);
        assert_eq!(pasted.text_rotation, 135);
        assert_eq!(sheets[0].cells["A3"].style.text_rotation, 0);
        assert!(!sheets[0].cells["A3"].style.wrap);
        assert_eq!(pasted.borders, copy.cells[0].style.borders);
    }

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

#[test]
fn filtered_copy_to_another_book_keeps_formula_origins_and_formats() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.ensure_cell(2, 1).input = "10".into();
    sheet.ensure_cell(2, 2).input = "=A2*2".into();
    sheet.ensure_cell(3, 1).input = "非公開".into();
    sheet.ensure_cell(5, 1).input = "30".into();
    sheet.ensure_cell(5, 1).style.bold = true;
    sheet.ensure_cell(5, 2).input = "=A5*2".into();
    sheet.ensure_cell(5, 3).input = "東京".into();
    sheet.merges = vec!["C5:D5".into()];
    sheet.conditional_rules.push(ConditionalRule {
        range: "A2:A5".into(), kind: "expression".into(),
        formulas: vec!["A2>10".into()], priority: 1, ..Default::default()
    });
    source.recalculate();
    let visible = [2, 5].into_iter().collect();
    let buffer = CopyBuffer::copy_visible(&source, 0, (1, 1, 100000, 4), Some(&visible)).unwrap();
    assert_eq!(buffer.text(), "10\t20\t\t\n30\t60\t東京\t");
    let html = buffer.html("test");
    assert!(!html.contains("非公開"));
    assert!(html.contains("東京"));
    let mut target = Document::new(Kind::Spreadsheet);
    assert_eq!(buffer.paste(&mut target, 0, (7, 2), false).unwrap(), (7, 2, 8, 5));
    let Content::Sheets(ss) = &target.content else { unreachable!() };
    let sheet = &ss[0];
    assert_eq!(sheet.cell(8, 3).unwrap().input, "=B8*2");
    assert_eq!(sheet.cell(8, 3).unwrap().display, "60");
    assert!(sheet.cell(8, 2).unwrap().style.bold);
    assert!(sheet.merges.iter().any(|m| m == "D8:E8"));
    assert!(sheet.conditional_rules.iter().any(|r| r.formulas == ["B8>10"]));
}

#[test]
fn saved_filters_preserve_manual_hiding_and_reject_split_merges() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    for (row, name) in [(1, "商品"), (2, "手動"), (3, "除外")] {
        sheet.ensure_cell(row, 1).input = name.into();
    }
    doc.recalculate();
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].hidden_rows.extend([2, 3]);
    ss[0].filtered_print_rows.insert(3);
    let copy = |doc: &Document, area| CopyBuffer::copy_selection(doc, 0, area, None, false);
    assert_eq!(copy(&doc, (1, 1, 3, 1)).unwrap().text(), "商品\n手動");
    assert!(copy(&doc, (3, 1, 3, 1)).is_err());
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].merges.push("A2:A3".into());
    assert!(copy(&doc, (1, 1, 2, 1)).is_err());
    assert!(CopyBuffer::copy_selection(&doc, 0, (1, 1, 2, 1), None, true).is_err());
}

#[test]
fn filtered_copy_rejects_empty_ranges_and_partial_vertical_merges() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].merges = vec!["B3:B5".into()];
    let visible = [2, 4].into_iter().collect();
    for area in [(1, 1, 1, 1), (4, 2, 4, 2)] {
        assert!(CopyBuffer::copy_visible(&doc, 0, area, Some(&visible)).is_err());
    }
}

#[test]
fn protected_paste_validates_actual_targets_before_any_changes() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.sheet_protection = Some([1, 0, 0, 0]);
    sheet.ensure_cell(1, 1).style.unlocked = true;
    sheet.ensure_cell(1, 1).input = "old".into();
    sheet.ensure_cell(1, 2).input = "=1+1".into();
    sheet.ensure_cell(2, 1).input = "new".into();
    sheet.ensure_cell(2, 2).input = "bad".into();
    sheet.column_styles.insert(3, Style { unlocked: true, ..Default::default() });
    doc.recalculate();
    let both = CopyBuffer::copy(&doc, 0, (2, 1, 2, 2)).unwrap();
    assert!(both.paste(&mut doc, 0, (1, 1), true).unwrap_err().contains("B1"));
    assert!(paste_text(&mut doc, 0, (1, 1), "new\tbad").unwrap_err().contains("B1"));
    for part in [PastePart::Value, PastePart::Formula { same_document: true }] {
        assert!(both.paste_part(&mut doc, 0, (1, 1, 1, 1), part, None).unwrap_err().contains("B1"));
    }
    assert_eq!(sheets(&doc).unwrap()[0].cell(1, 1).unwrap().input, "old");
    let one = CopyBuffer::copy(&doc, 0, (2, 1, 2, 1)).unwrap();
    one.paste(&mut doc, 0, (1, 1), true).unwrap();
    let first = sheets(&doc).unwrap()[0].cell(1, 1).unwrap();
    assert_eq!(first.input, "new");
    assert!(first.style.unlocked);
    paste_nonblank_values(&mut doc, 0, (1, 1, 1, 1), "7\t\t8", None).unwrap();
    let sheet = &sheets(&doc).unwrap()[0];
    assert_eq!(sheet.cell(1, 1).unwrap().input, "7");
    assert_eq!(sheet.cell(1, 2).unwrap().input, "=1+1");
    assert_eq!(sheet.cell(1, 3).unwrap().input, "8");
}

#[test]
fn value_paste_checks_merged_and_array_targets_before_writing() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    ss[0].merges.push("B2:C3".into());
    ss[0].ensure_cell(2, 1).input = "99".into();
    ss[0].ensure_cell(2, 2).input = "7".into();
    ss[0].result_ranges.insert("D2".into(), (2, 4, 3, 4));
    let start = (2, 1, 2, 1);
    assert!(paste_plain_values(&mut doc, 0, start, "1\t2\t3", None).is_err());
    assert!(paste_plain_values(&mut doc, 0, start, "1\t2\t\t4", None).is_err());
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].cell(2, 1).unwrap().input, "99");
    assert_eq!(ss[0].cell(2, 2).unwrap().input, "7");
    paste_nonblank_values(&mut doc, 0, start, "1\t2\t\t\t5", None).unwrap();
    paste_plain_values(&mut doc, 0, (2, 2, 3, 3), "8", None).unwrap();
    assert_eq!(paste_plain_values(&mut doc, 0, (3, 3, 3, 3), "9", None).unwrap(),
        Some((2, 2, 2, 2)));
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].cell(2, 2).unwrap().input, "9");
    assert_eq!(ss[0].cell(2, 5).unwrap().input, "5");
    for (r, c) in [(2, 3), (3, 2), (3, 3), (2, 4)] {
        assert!(ss[0].cell(r, c).is_none());
    }
}

#[test]
fn nonblank_values_keep_positions_and_preserve_skipped_formulas() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    for (col, input) in [(1, "0"), (3, "=FALSE()"), (4, "=\"\""), (5, "=2+3")] {
        ss[0].ensure_cell(1, col).input = input.into();
    }
    source.recalculate();
    let copy = CopyBuffer::copy(&source, 0, (1, 1, 1, 5)).unwrap();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    for row in 2..=4 {
        for col in 1..=5 {
            let cell = ss[0].ensure_cell(row, col);
            cell.input = "=6*7".into();
            cell.style.bold = true;
        }
    }
    doc.recalculate();
    let visible = [2, 4].into_iter().collect();
    let area = (2, 1, 4, 5);
    assert_eq!(copy.paste_part(&mut doc, 0, area, PastePart::NonBlankValue,
        Some(&visible)).unwrap(), Some(area));
    doc.recalculate();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    for row in [2, 4] {
        for (col, expected) in [(1, "0"), (2, "=6*7"), (3, "FALSE"), (4, "=6*7"), (5, "5")] {
            let cell = ss[0].cell(row, col).unwrap();
            assert_eq!(cell.input, expected);
            assert!(cell.style.bold);
            assert_eq!(ss[0].cell(3, col).unwrap().input, "=6*7");
        }
    }
    let target = (3, 1, 3, 1);
    paste_nonblank_values(&mut doc, 0, target, "001\t\t=1+1\t \t0", None).unwrap();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    for (col, expected) in [(1, "'001"), (2, "=6*7"), (3, "'=1+1"), (4, "' "), (5, "0")] {
        assert_eq!(ss[0].cell(3, col).unwrap().input, expected);
    }
    assert_eq!(paste_nonblank_values(&mut doc, 0, target, "\t", None).unwrap(), None);
}

#[test]
fn external_values_preserve_ids_and_do_not_evaluate_formulas() {
    for text in [
        "00123",
        "=1+2",
        "1234567890123456",
        "-008",
        "1E4",
        "+81",
        "漢字",
    ] {
        assert_eq!(plain_value_input(text), format!("'{text}"));
    }
    for text in ["", "-120", "0.5", "100", "-0.75"] {
        assert_eq!(plain_value_input(text), text);
    }
}

#[test]
fn visible_value_copy_compacts_both_axes_and_freezes_references() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    let s = &mut ss[0];
    s.ensure_cell(1, 1).input = "'0012".into();
    s.ensure_cell(1, 2).input = "非公開列".into();
    s.ensure_cell(1, 3).input = "=A1*2".into();
    s.ensure_cell(1, 3).style.bold = true;
    s.ensure_cell(2, 1).input = "非公開行".into();
    s.ensure_cell(3, 1).input = "保存フィルター".into();
    s.ensure_cell(4, 1).input = "画面フィルター".into();
    s.ensure_cell(5, 3).input = "東京".into();
    s.hidden_columns.insert(2);
    s.hidden_rows.insert(2);
    s.ensure_cell(5, 4).input = "結合の裏".into();
    s.merges.push("C5:D5".into());
    source.recalculate();
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    ss[0].filtered_print_rows.insert(3);
    let view = [1, 2, 3, 5].into_iter().collect();
    let copy = CopyBuffer::copy_visible_values(&source, 0, (1, 1, 5, 4), Some(&view)).unwrap();
    assert_eq!(copy.text(), "0012\t24\t\n\t東京\t");
    let html = copy.html("sample");
    assert!(!html.contains("非公開") && !html.contains("フィルター"));
    assert!(html.contains("東京"));
    assert!(copy.cells.last().unwrap().input.is_empty());
    let mut destination = Document::new(Kind::Spreadsheet);
    assert_eq!(copy.paste(&mut destination, 0, (7, 2), false).unwrap(), (7, 2, 8, 4));
    let Content::Sheets(ss) = &destination.content else { unreachable!() };
    let s = &ss[0];
    assert_eq!(s.cell(7, 2).unwrap().value, "0012");
    assert_eq!(s.cell(7, 3).unwrap().input, "24");
    assert!(s.cell(7, 3).unwrap().style.bold);
    assert_eq!(s.cell(8, 3).unwrap().value, "東京");
    assert!(s.merges.iter().any(|m| m == "C8:D8"));
    for area in [(2, 1, 2, 4), (1, 2, 5, 2), (5, 1, 5, 3)] {
        assert!(CopyBuffer::copy_visible_values(&source, 0, area, None).is_err());
    }
    let ordinary = CopyBuffer::copy_selection(&source, 0, (1, 1, 2, 3), None, false).unwrap();
    assert!(ordinary.text().contains("非公開列") && ordinary.text().contains("非公開行"));
}

#[test]
fn visible_text_paste_maps_both_axes_before_merge_checks_and_preserves_hidden_data() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let s = &mut ss[0];
    s.hidden_columns.insert(2);
    s.hidden_rows.insert(2);
    s.ensure_cell(1, 2).input = "hidden column".into();
    s.ensure_cell(2, 1).input = "hidden row".into();
    s.ensure_cell(3, 1).input = "filtered".into();
    s.merges.push("B4:C4".into());
    let view = [1, 2, 4, 5].into_iter().collect();
    let data = "10\t20\n30\t40";
    assert!(paste_visible_text(&mut doc, 0, (1, 1, 1, 1), data, Some(&view)).is_err());
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    assert!(ss[0].cell(1, 1).is_none());
    ss[0].merges.clear();
    assert!(paste_visible_text(&mut doc, 0, (1, 1, 5, 3), data, Some(&view)).is_err());
    assert!(paste_visible_text(&mut doc, 0, (4, 1, 4, 1), "a\nb\nc", Some(&view)).is_err());
    assert_eq!(paste_visible_text(&mut doc, 0, (1, 1, 1, 1), data, Some(&view)).unwrap(),
        Some((1, 1, 4, 3)));
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    let s = &ss[0];
    for (cell, expected) in [("A1","10"), ("C1","20"), ("A4","30"), ("C4","40"),
        ("B1","hidden column"), ("A2","hidden row"), ("A3","filtered")] {
        assert_eq!(s.cells[cell].input, expected, "{cell}");
    }
}

#[test]
fn disjoint_columns_keep_source_addresses_ruby_and_conditional_rules() {
    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut source.content else { unreachable!() };
    let sheet = &mut ss[0];
    sheet.merges.push("A1:B1".into());
    let name = sheet.ensure_cell(1, 1);
    name.input = "東京".into();
    name.original_input = Some(name.input.clone());
    name.phonetic_text = Some("とうきょう".into());
    name.style.bold = true;
    sheet.ensure_cell(1, 3).input = "除外".into();
    sheet.ensure_cell(2, 3).input = "12".into();
    sheet.ensure_cell(2, 4).input = "=C2+3".into();
    sheet.conditional_rules.push(ConditionalRule {
        range: "D1:D2".into(),
        kind: "expression".into(),
        formulas: vec!["D1>10".into()],
        ..Default::default()
    });
    source.recalculate();
    let areas = [(1,4,2,4), (1,1,2,2), (1,2,2,2)];
    let copy = CopyBuffer::copy_areas(&source, 0, &areas, None, false).unwrap();
    assert_eq!(copy.text(), "東京\t\t\n\t\t15");
    assert!(!copy.html("test").contains("除外"));
    let mut dest = Document::new(Kind::Spreadsheet);
    assert_eq!(copy.paste(&mut dest, 0, (4,5), false).unwrap(), (4,5,5,7));
    let Content::Sheets(ss) = &dest.content else { unreachable!() };
    assert_eq!(ss[0].merges, ["E4:F4"]);
    assert!(ss[0].cell(4,5).unwrap().style.bold);
    assert_eq!(ss[0].cell(4,5).unwrap().phonetic_text.as_deref(), Some("とうきょう"));
    assert_eq!(ss[0].cell(5,7).unwrap().input, "=F5+3");
    assert_eq!(ss[0].conditional_rules[0].range, "G4:G5");
    assert_eq!(ss[0].conditional_rules[0].formulas, ["G4>10"]);
    let mut rotated = Document::new(Kind::Spreadsheet);
    copy.paste_transposed(&mut rotated, 0, (4,5,4,5), (4,5), false, None).unwrap();
    let Content::Sheets(ss) = &rotated.content else { unreachable!() };
    assert_eq!(ss[0].merges, ["E4:E5"]);
    assert_eq!(ss[0].cell(6,6).unwrap().input, "=E6+3");
    assert_eq!(ss[0].conditional_rules[0].range, "E6:F6");
    let values = CopyBuffer::copy_areas(&source, 0, &areas, None, true).unwrap();
    assert_eq!(values.cells.last().unwrap().input, "15");
}

#[test]
fn disjoint_grid_compacts_both_axes_without_reading_gaps() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    for r in 1..=3 {
        for c in 1..=3 {
            ss[0].ensure_cell(r,c).input = "秘密".into();
        }
    }
    for (r,c,value) in [(1,1,"東京"),(1,3,"3"),(3,1,"京都"),(3,3,"=C1*2")] {
        ss[0].ensure_cell(r,c).input = value.into();
    }
    ss[0].ensure_cell(3,1).style.bold = true;
    doc.recalculate();
    let corners = [(3,3,3,3),(1,3,1,3),(3,1,3,1),(1,1,1,1),(3,3,3,3)];
    for values in [false, true] {
        let copy = CopyBuffer::copy_areas(&doc, 0, &corners, None, values).unwrap();
        assert_eq!(copy.text(), "東京\t3\n京都\t6");
        let mut dest = Document::new(Kind::Spreadsheet);
        copy.paste(&mut dest, 0, (5,5), true).unwrap();
        let Content::Sheets(ss) = &dest.content else { unreachable!() };
        assert_eq!(ss[0].cell(6,6).unwrap().input, if values { "6" } else { "=F4*2" });
        assert!(ss[0].cell(6,5).unwrap().style.bold);
        assert!(CopyBuffer::copy_areas(&doc, 0, &corners[..3], None, values).is_err());
    }
    assert_eq!(CopyBuffer::clipboard_bands(vec![(1,1,2,2),(2,1,3,1),(3,2,3,2)]).unwrap(),
        [(1,1,3,2)]);
}

#[test]
fn disjoint_rows_skip_gaps_filter_and_reject_diagonal_shapes() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    for row in 1..=6 {
        ss[0].ensure_cell(row,1).input = row.to_string();
        ss[0].ensure_cell(row,2).input = format!("=A{row}+1");
    }
    doc.recalculate();
    let visible = [1,3,4,5,6].into_iter().collect();
    let copy = CopyBuffer::copy_areas(&doc, 0, &[(5,1,6,2), (1,1,2,2)], Some(&visible), false).unwrap();
    assert_eq!(copy.text(), "1\t2\n5\t6\n6\t7");
    copy.paste(&mut doc, 0, (2,5), true).unwrap();
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].cell(3,6).unwrap().input, "=E3+1");
    assert!(CopyBuffer::copy_areas(&doc, 0, &[(1,1,1,1), (2,2,2,2)], None, false).is_err());
}
