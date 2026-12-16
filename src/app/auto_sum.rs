use super::*;
use crate::ui_abi::QuickAggregate;

impl std::fmt::Display for QuickAggregate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let id = crate::ui_abi::FORMULA_AGGREGATE + *self as u8;
        f.write_str(&ui_runtime::formula_bar_label(id, false))
    }
}

impl QuickAggregate {
    fn accepts(self, cell: &Cell) -> bool {
        if self == Self::CountA {
            !vacant(cell)
        } else {
            cell.number().is_some()
        }
    }

    fn expression(self, refs: &str, filtered: bool, mixed: bool) -> String {
        if filtered || mixed {
            let code = self as u8 + if filtered { 100 } else { 0 };
            return format!("SUBTOTAL({code},{refs})");
        }
        let name = match self {
            Self::Average => "AVERAGE",
            Self::Count => "COUNT",
            Self::CountA => "COUNTA",
            Self::Max => "MAX",
            Self::Min => "MIN",
            Self::Sum => "SUM",
        };
        format!("{name}({refs})")
    }
}

type PointRC = (u32, u32);

pub(super) fn aggregate_format(op: QuickAggregate, code: &str) -> Option<&str> {
    use QuickAggregate::*;
    if code.is_empty() || code == "@" || code.eq_ignore_ascii_case("General")
        || (op == Sum && crate::number_format::has_calendar_section(code))
    {
        return None;
    }
    // Whole-unit input does not imply a whole-unit mean.
    Some(match (op, code) {
        (Average, "0") => "0.00",
        (Average, "#,##0") => "#,##0.00",
        (Average, "0%") => "0.00%",
        (Average, "[$¥-411]#,##0") => "[$¥-411]#,##0.00",
        _ => code,
    })
}

// A selection made solely of subtotal values is itself a summary table.
// Only skip nested totals when the selection also contains numeric detail.
#[derive(Default, Clone, Copy)]
struct Inputs<'a> {
    common: Option<&'a str>,
    times_only: bool,
    detail: bool,
    subtotal: bool,
}

impl<'a> Inputs<'a> {
    fn include(&mut self, cell: &'a Cell, op: QuickAggregate) {
        if cell.number().is_some() {
            let code = cell.style.number_format.as_str();
            if let Some(previous) = self.common {
                if previous != code {
                    self.common = Some("");
                    self.times_only &= crate::date_format::is_time_format(code);
                }
            } else {
                self.common = Some(code);
                self.times_only = crate::date_format::is_time_format(code);
            }
        }
        if cell.input.strip_prefix('=').is_some_and(formats::xlsx::cell_contains_subtotal) {
            self.subtotal = true;
        } else if op.accepts(cell) {
            self.detail = true;
        }
    }

    fn output_format(self, op: QuickAggregate) -> Option<&'a str> {
        use QuickAggregate::*;
        let code = self.common?;
        if matches!(op, Count | CountA) {
            return None;
        }
        if self.times_only && (op == Sum || code.is_empty()) {
            return Some("[h]:mm:ss");
        }
        aggregate_format(op, code)
    }

    fn queue_format(self, op: QuickAggregate, target: PointRC, formats: &mut OutputFormats) {
        if let Some(code) = self.output_format(op) {
            formats.push((target, code.to_owned()));
        }
    }

    fn mixed(self) -> bool {
        self.detail && self.subtotal
    }

    fn formula(self, op: QuickAggregate, start: PointRC, end: PointRC, filtered: bool) -> String {
        let range = format!("{}:{}", address(start.0, start.1), address(end.0, end.1));
        format!("={}", op.expression(&range, filtered, self.mixed()))
    }
}

// An empty inline string in XLSX is stored with just the text prefix.
// Never overwrite a formula whose result happens to be an empty string.
fn vacant(cell: &Cell) -> bool {
    matches!(cell.input.as_str(), "" | "'") && cell.display.is_empty()
}

type OutputFormats = Vec<(PointRC, String)>;

// Style the working copy before paste recalculates it, so row totals can
// also contribute their units to a grand total. Respect explicit formats.
fn apply_formats(doc: &mut Document, index: usize, targets: &mut OutputFormats) {
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[index];
    for ((r, c), code) in targets.drain(..) {
        if sheet.cell_style(r, c).is_none_or(|style| {
            style.number_format.is_empty() || style.number_format.eq_ignore_ascii_case("General")
        }) {
            sheet.ensure_cell(r, c).style.number_format = code;
        }
    }
}

// A selected empty right edge requests row sums. Only infer this for a
// dense rectangle of records, never for whole columns or a filtered view.
fn row_totals(
    op: QuickAggregate,
    sheet: &Sheet,
    (top, left, bottom, right): crate::model::PrintArea,
    limits: PointRC,
    formats: &mut OutputFormats,
) -> crate::Result<Option<(PointRC, String, bool)>> {
    if top == bottom || right - left < 2 || bottom == limits.0 || right == limits.1 {
        return Ok(None);
    }
    let mut rows = std::collections::BTreeSet::new();
    let mut row_inputs = std::collections::BTreeMap::<u32, Inputs>::new();
    let mut first = right;
    let mut last = left;
    let mut occupied = top;
    for key in sheet.cells.keys().chain(sheet.pivot_missing_cells.keys()) {
        let Some((r, c)) = parse_address(key) else { continue };
        if !(top..=bottom).contains(&r) || !(left..=right).contains(&c) {
            continue;
        }
        let Some(cell) = sheet.display_cell(r, c) else { continue };
        if vacant(cell) {
            continue;
        }
        occupied = occupied.max(r);
        row_inputs.entry(r).or_default().include(cell, op);
        if op.accepts(cell) {
            rows.insert(r);
            first = first.min(c);
            last = last.max(c);
        }
    }
    let Some(&start) = rows.first() else { return Ok(None) };
    if last != right - 1 || first == last || start > top + 1
        || bottom - occupied > 1 || rows.len() != (occupied - start + 1) as usize
    {
        return Ok(None);
    }
    let mut formulas = Vec::new();
    for r in start..=occupied {
        if sheet.display_cell(r, right).is_some_and(|v| !vacant(v))
            || sheet.merged_area_at(r, right).is_some()
            || sheet.row_height(r) <= 0. || sheet.column_width(right) <= 0.
        {
            return Err(format!("{} に行集計式を入れられません", address(r, right)));
        }
        row_inputs[&r].queue_format(op, (r, right), formats);
        formulas.push(row_inputs[&r].formula(op, (r, first), (r, last), false));
    }
    Ok(Some(((start, right), formulas.join("\n"), occupied < bottom)))
}

fn plan(
    op: QuickAggregate,
    sheet: &Sheet,
    (top, left, bottom, right): (u32, u32, u32, u32),
    limits: PointRC,
    formats: &mut OutputFormats,
    body: Option<(u32, u32)>,
    visible: Option<&std::collections::BTreeSet<u32>>,
) -> crate::Result<(PointRC, String)> {
    let blank = |r, c| {
        sheet
            .display_cell(r, c)
            .is_none_or(vacant)
    };
    let accepts = |r, c| sheet.display_cell(r, c).is_some_and(|cell| op.accepts(cell));
    let item = if op == QuickAggregate::CountA { "データ" } else { "数値" };
    let check = |r, c| -> crate::Result<()> {
        if r > limits.0 || c > limits.1 {
            return Err("集計式を入れる空きセルがありません".into());
        }
        if !blank(r, c)
            || sheet.merged_area_at(r, c).is_some()
            || sheet.row_height(r) <= 0.
            || sheet.column_width(c) <= 0.
        {
            return Err(format!(
                "{} に集計式を入れられません。表示中の未結合の空きセルを使ってください",
                address(r, c)
            ));
        }
        Ok(())
    };
    let mut formula = |r, c, y, x, target| {
        // Saved Excel filters have a persistent hidden-row mask. A transient
        // Wxele filter instead uses explicit references in filtered_formula.
        let mut inputs = Inputs::default();
        for row in r..=y {
            for col in c..=x {
                if let Some(cell) = sheet.display_cell(row, col) {
                    inputs.include(cell, op);
                }
            }
        }
        inputs.queue_format(op, target, formats);
        inputs.formula(op, (r, c), (y, x), c == x && sheet.filtered_print_rows.range(r..=y).next().is_some())
    };
    if visible.is_none() && top == bottom && left == right && blank(top, left)
        && body.is_none_or(|(_, end)| end < top)
    {
        check(top, left)?;
        if let Some((first, last)) = body.or_else(|| row_filter::filtered_body(sheet, left, left, top - 1))
            && last == top - 1
        {
            // Do not stop at a missing value or include a numeric heading.
            if body.is_some() || (first..=last).any(|r| accepts(r, left)) {
                return Ok(((top, left), formula(first, left, last, left, (top, left))));
            }
        }
        let mut start = top;
        while start > 1 && accepts(start - 1, left) {
            start -= 1;
        }
        if start < top {
            return Ok(((top, left), formula(start, left, top - 1, left, (top, left))));
        }
        let mut start = left;
        while start > 1 && accepts(top, start - 1) {
            start -= 1;
        }
        if start < left {
            return Ok(((top, left), formula(top, start, top, left - 1, (top, left))));
        }
        return Err(format!("上または左に連続した{item}がありません"));
    }
    if visible.is_none() && body.is_none() && top == bottom && right > left {
        let dest = if blank(top, right) { right } else { right + 1 };
        let first = (left..dest)
            .find(|&c| accepts(top, c))
            .ok_or_else(|| format!("{item}がありません"))?;
        check(top, dest)?;
        return Ok(((top, dest), formula(top, first, top, dest - 1, (top, dest))));
    }
    // Only scan populated cells, including for a selection of entire columns.
    let mut starts = std::collections::BTreeMap::new();
    let mut inputs = std::collections::BTreeMap::<u32, Inputs>::new();
    let mut last = top;
    for key in sheet.cells.keys().chain(sheet.pivot_missing_cells.keys()) {
        let Some((r, c)) = parse_address(key) else {
            continue;
        };
        if !(top..=bottom).contains(&r) || !(left..=right).contains(&c) || blank(r, c) {
            continue;
        }
        last = last.max(r);
        if visible.is_some_and(|rows| !rows.contains(&r) || sheet.column_width(c) <= 0.) {
            continue;
        }
        if let Some(cell) = sheet.display_cell(r, c) {
            inputs.entry(c).or_default().include(cell, op);
        }
        if accepts(r, c) {
            let first = starts.entry(c).or_insert(r);
            *first = (*first).min(r);
        }
    }
    // Preserve blank records at either end of an explicitly selected table.
    // Otherwise a missing last value would become the destination of the count.
    if let Some((begin, end)) = body {
        last = end;
        for column in left..=right {
            starts.insert(column, begin);
            inputs.entry(column).or_default();
        }
    }
    let first = *starts.keys().next().ok_or_else(|| format!("選択範囲に{item}がありません"))?;
    // A filtered selection can end before the last underlying record.
    // Never put a total into a blank amount cell belonging to a hidden record.
    if visible.is_none()
        && let Some((begin, end)) = row_filter::filtered_body(sheet, first, *starts.keys().next_back().unwrap(), last)
        && starts.values().all(|&r| r >= begin)
    {
        // Only extend through hidden records. Never absorb visible data
        // outside the selection, even when a second table is adjacent.
        if (last + 1..=end).all(|r| sheet.row_hidden(r)) {
            last = end;
        }
        for start in starts.values_mut() {
            if (begin..*start).all(|r| r >= top || sheet.row_hidden(r)) {
                *start = begin;
            }
        }
    }
    let mut dest = last + 1;
    if let Some(rows) = visible {
        let anchor = (starts[&first], first);
        let region = crate::sheet_clipboard::sorting::current_region(sheet, anchor, limits)
            .map_err(|_| "集計欄を置く表の末尾を確認できません。範囲を確認してください")?;
        if region.2 > last {
            if rows.range(last + 1..=region.2).next().is_some() {
                return Err("下に表示中の明細があります。表の末尾まで選択してください".into());
            }
            for r in last + 1..=region.2 {
                for &c in starts.keys() {
                    if let Some(cell) = sheet.cell(r, c) {
                        let formula = cell.input.trim_start().to_ascii_uppercase();
                        if formula.starts_with("=SUM(")
                            || formula.strip_prefix('=').is_some_and(formats::xlsx::cell_contains_subtotal)
                            || formula.starts_with("=AGGREGATE(")
                        {
                            return Err(format!("{} に集計式があります", address(r, c)));
                        }
                    }
                }
            }
            dest = region.2 + 1;
        }
    }
    let mut formulas = Vec::new();
    for (column, start) in starts {
        // Empty slots identify skipped columns, never empty values to paste.
        formulas.resize((column - first) as usize, String::new());
        check(dest, column)?;
        inputs[&column].queue_format(op, (dest, column), formats);
        formulas.push(if let Some(rows) = visible {
            filtered_formula(op, rows, start, last, column, limits.0 == 65536, inputs[&column].mixed())?
        } else {
            let filtered = sheet.filtered_print_rows.range(start..=last).next().is_some();
            inputs[&column].formula(op, (start, column), (last, column), filtered)
        });
    }
    Ok(((dest, first), formulas.join("\t")))
}

// Write separated totals to the working copy in a single recalculation.
// Never paste a rectangle across unrelated notes, formulas or locked cells.
fn write_separated_totals(
    doc: &mut Document,
    index: usize,
    (row, first): PointRC,
    formulas: &str,
    targets: &mut Vec<crate::model::PrintArea>,
) -> crate::Result<()> {
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let sheet = &sheets[index];
    let mut compiler = doc.is_legacy_xls()
        .then(|| formats::XlsFormulaCompiler::for_document(doc, sheets))
        .transpose()?;
    let entries = formulas.split('\t').enumerate()
        .filter(|(_, formula)| !formula.is_empty())
        .map(|(offset, formula)| (first + offset as u32, formula));
    for (column, formula) in entries.clone() {
        sheet.check_cell_write(row, column)?;
        if let Some(compiler) = &mut compiler {
            compiler.check_cell(formula, &sheet.name, row, column)?;
        }
    }
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[index];
    for (column, formula) in entries {
        let cell = sheet.ensure_cell(row, column);
        if cell.phonetic_text.is_some() {
            cell.clear_phonetic();
        }
        cell.set_user_input(formula.to_owned());
        if cell.show_phonetic || cell.style.wrap {
            sheet.track_cell_autofit_row(row, column);
        }
        if let Some(last) = targets.last_mut()
            && last.0 == row && last.3 + 1 == column
        {
            last.3 = column;
        } else {
            targets.push((row, column, row, column));
        }
    }
    doc.dirty = true;
    doc.recalculate();
    Ok(())
}

impl App {
    pub(super) fn insert_auto_sum(&mut self) -> crate::Result<()> {
        self.insert_aggregate(QuickAggregate::Sum)
    }

    pub(super) fn insert_aggregate(&mut self, op: QuickAggregate) -> crate::Result<()> {
        if self.doc().read_only || !self.cell_clipboard_available() {
            return Err("編集可能なセルを選択してください".into());
        }

        self.check_cell_input()?;
        self.commit();
        let Content::Sheets(ss) = &self.doc().content else {
            unreachable!()
        };
        let visible = self.filtered_sheet_rows(&ss[self.sheet]);
        let mut area = self.selected_range();
        let sheet = &ss[self.sheet];
        let mut body = None;
        if op == QuickAggregate::CountA && visible.is_none() {
            for (heading, left, bottom, right) in formats::pivot_cache::aggregate_regions(self.doc(), sheet) {
                if area.1 < left || area.3 > right || heading >= bottom {
                    continue;
                }
                let first = heading + 1;
                let below = area.0 == bottom + 1 && area.2 == area.0 && area.1 == area.3
                    && sheet.display_cell(area.0, area.1).is_none_or(vacant);
                if below {
                    body = Some((first, bottom));
                    break;
                }
                if area.0 == heading && area.2 > heading && area.2 <= bottom + 1 {
                    area.0 = first;
                }
                if area.0 == first && (area.2 == bottom
                    || (area.2 == bottom + 1 && (area.1..=area.3)
                        .all(|col| sheet.display_cell(area.2, col).is_none_or(vacant))))
                {
                    body = Some((first, bottom));
                    break;
                }
            }
        }
        let limits = self.doc().sheet_cell_limits();
        let mut next = self.doc().clone();
        let mut targets = Vec::new();
        let mut both = false;
        let mut subtotal = false;
        let mut mixed = false;
        let mut formats = Vec::new();
        if visible.is_none() && body.is_none()
            && let Some((at, formulas, include_bottom)) = row_totals(op, &ss[self.sheet], area, limits, &mut formats)?
        {
            apply_formats(&mut next, self.sheet, &mut formats);
            targets.push(crate::sheet_clipboard::paste_text(&mut next, self.sheet, at, &formulas)?);
            mixed = formulas.contains(&format!("SUBTOTAL({},", op as u8));
            both = include_bottom;
        }
        if targets.is_empty() || both {
            let Content::Sheets(sheets) = &next.content else { unreachable!() };
            let (at, mut formulas) = plan(op, &sheets[self.sheet], area, limits, &mut formats, body, visible.as_deref())?;
            subtotal = formulas.contains(&format!("SUBTOTAL({},", 100 + op as u8));
            mixed |= formulas.contains(&format!("SUBTOTAL({},", op as u8));
            if both && (mixed || op != QuickAggregate::Sum) {
                // The new right column can contain SUM formulas over subtotal
                // rows. Compute the corner from the original detail instead.
                let (prefix, _) = formulas.rsplit_once('\t').ok_or("総計の対象列がありません")?;
                // COUNT and AVERAGE must operate on the source cells, too.
                let range = format!("{}:{}", address(area.0, at.1), address(at.0 - 1, area.3 - 1));
                formulas = format!("{prefix}\t={}", op.expression(&range, subtotal, mixed));
            }
            apply_formats(&mut next, self.sheet, &mut formats);
            if formulas.contains("\t\t") {
                write_separated_totals(&mut next, self.sheet, at, &formulas, &mut targets)?;
            } else {
                targets.push(crate::sheet_clipboard::paste_text(&mut next, self.sheet, at, &formulas)?);
            }
        }
        for &target in &targets {
            self.validate_transfer(&next, target, None)?;
        }
        let (row, col, last, right) = if both { area } else { targets[0] };
        self.checkpoint_sheet_selection();
        self.tabs[self.active].doc = next;
        if visible.is_none() {
            self.selected = (row, col);
            self.end = (last, right);
        }
        self.refresh_automatic_sheet_dimensions();
        self.sync_cell();
        self.reveal_grid_cell(self.selected);
        self.persist();
        self.status = if visible.is_some() {
            let Content::Sheets(ss) = &self.doc().content else {
                unreachable!()
            };
            let totals = targets.iter().flat_map(|area| area.1..=area.3)
                .take(4)
                .map(|c| {
                    format!(
                        "{} = {}",
                        address(row, c),
                        ss[self.sheet]
                            .cell(row, c)
                            .map_or("", |v| v.display.as_str())
                    )
                })
                .collect::<Vec<_>>()
                .join("、");
            format!(
                "表示行の{op}（参照行固定） {totals}{}",
                if targets.iter().map(|a| a.3 - a.1 + 1).sum::<u32>() > 4 { " ほか" } else { "" }
            )
        } else if subtotal {
            "絞り込み済みの列に SUBTOTAL を挿入しました（非表示の行を除く）".into()
        } else if mixed {
            "明細と小計が混在する範囲に SUBTOTAL を挿入しました（小計を除く）".into()
        } else {
            format!("{op}の式を挿入しました（非表示の行・列を含む）")
        };
        Ok(())
    }
}

// Return the count and extreme of each subtree. MIN/MAX of a numeric-empty
// range is zero, so addition combines the two results exactly when at least
// one side is empty. It also propagates errors that COUNT itself ignores.
fn grouped_extreme(
    op: QuickAggregate,
    refs: &[String],
    limit: usize,
    mixed: bool,
) -> (String, String) {
    if refs.len() <= limit {
        let range = refs.join(",");
        return (
            QuickAggregate::Count.expression(&range, false, mixed),
            op.expression(&range, false, mixed),
        );
    }
    let (left, right) = refs.split_at(refs.len() / 2);
    let (lc, lv) = grouped_extreme(op, left, limit, mixed);
    let (rc, rv) = grouped_extreme(op, right, limit, mixed);
    // SUBTOTAL applies only at leaves. Its arguments must be references.
    let both = op.expression(&format!("{lv},{rv}"), false, false);
    (format!("({lc}+{rc})"), format!("IF({lc}*{rc},{both},{lv}+{rv})"))
}

fn filtered_formula(
    op: QuickAggregate,
    rows: &std::collections::BTreeSet<u32>,
    start: u32,
    last: u32,
    col: u32,
    legacy: bool,
    mixed: bool,
) -> crate::Result<String> {
    // The view filter is not stored in the workbook. Keep real references so
    // edits recalculate in other spreadsheet applications as well.
    let max_len = if legacy { 1024 } else { 8192 };
    let mut refs = Vec::new();
    let mut it = rows.range(start..=last).copied().peekable();
    let mut bytes = 0;
    while let Some(a) = it.next() {
        let mut z = a;
        while it.peek() == Some(&(z + 1)) {
            z = it.next().unwrap();
        }
        let mut part = address(a, col);
        if z > a {
            part.push(':');
            part.push_str(&address(z, col));
        }
        bytes += part.len() + 1;
        if bytes > max_len {
            return Err("集計式が長すぎます。範囲を小さくしてください".into());
        }
        refs.push(part);
    }
    // SUBTOTAL reserves one argument for its operation number.
    let limit = (if legacy { 30 } else { 255 }) - usize::from(mixed);
    let grouped = |operation: QuickAggregate| {
        refs.chunks(limit)
            .map(|chunk| operation.expression(&chunk.join(","), false, mixed))
            .collect::<Vec<_>>()
            .join("+")
    };
    let result = if op == QuickAggregate::Average && refs.len() > limit {
        // Weight by live numeric counts, including after edits to blank/text cells.
        // Both parts must ignore embedded subtotals when detail rows are mixed in.
        format!("=({})/({})", grouped(QuickAggregate::Sum), grouped(QuickAggregate::Count))
    } else if refs.len() > limit && matches!(op, QuickAggregate::Min | QuickAggregate::Max) {
        let (_, extreme) = grouped_extreme(op, &refs, limit, mixed);
        format!("={extreme}")
    } else {
        format!("={}", grouped(op))
    };
    if result.len() > max_len {
        return Err("集計式が長すぎます。範囲を小さくしてください".into());
    }
    Ok(result)
}

#[test]
fn fragmented_legacy_aggregates_respect_argument_and_formula_limits() {
    use QuickAggregate::*;
    let rows = (1..=61).step_by(2).collect();
    for op in [Min, Max] {
        assert!(filtered_formula(op, &rows, 1, 61, 2, true, false).unwrap().starts_with("=IF(COUNT("));
        assert!(filtered_formula(op, &rows, 1, 59, 2, true, false).is_ok());
        assert!(filtered_formula(op, &rows, 1, 59, 2, true, true).unwrap().starts_with("=IF(SUBTOTAL(2,"));
    }
    let direct = filtered_formula(Average, &rows, 1, 59, 2, true, false).unwrap();
    assert!(direct.starts_with("=AVERAGE("));
    let mixed = filtered_formula(Average, &rows, 1, 59, 2, true, true).unwrap();
    assert!(mixed.starts_with("=(SUBTOTAL(9,"));
    assert!(mixed.contains("+SUBTOTAL(9,B59))/(SUBTOTAL(2,"));
    assert!(mixed.ends_with("+SUBTOTAL(2,B59))"));
    let many = (1..=401).step_by(2).collect();
    assert!(filtered_formula(Average, &many, 1, 401, 2, true, false).is_err());
    let count = filtered_formula(Count, &rows, 1, 61, 2, true, false).unwrap();
    assert!(count.ends_with("B59)+COUNT(B61)"));
    let nonempty = filtered_formula(CountA, &rows, 1, 61, 2, true, false).unwrap();
    assert!(nonempty.ends_with("B59)+COUNTA(B61)"));
}
