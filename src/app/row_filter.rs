use super::{Cell, Sheet, parse_address};
use crate::text_search::Search;
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

struct Condition<'a> {
    column: u32,
    op: &'a str,
    target: String,
    choices: BTreeSet<String>,
    number: Option<f64>,
    search: Search<'a>,
}

impl<'a> Condition<'a> {
    fn parse(part: &'a str) -> Option<Self> {
        let part = part.trim();
        let end = part.find(|c: char| !c.is_ascii_alphabetic())?;
        let (_, column) = parse_address(&format!("{}1", &part[..end]))?;
        let rest = part[end..].trim_start();
        let op = ["<>", ">=", "<=", "=", ">", "<", ":", "~", "{", "#"]
            .into_iter()
            .find(|op| rest.starts_with(op))?;
        let value = rest[op.len()..].trim();
        Some(Self {
            column,
            choices: if op == "#" {
                value
                    .split('|')
                    .map(|part| {
                        let (year, month) = part.split_once('-')?;
                        (year.len() == 4
                            && year.bytes().all(|b| b.is_ascii_digit())
                            && month.len() == 2
                            && month.bytes().all(|b| b.is_ascii_digit())
                            && (1..=12).contains(&month.parse::<u8>().ok()?))
                        .then(|| part.to_owned())
                    })
                    .collect::<Option<_>>()?
            } else if op == "{" {
                value
                    .strip_suffix('}')?
                    .split('|')
                    .map(|v| {
                        v.replace("%7C", "|")
                            .replace("%3B", ";")
                            .replace("%7D", "}")
                            .replace("%09", "\t")
                            .replace("%0D", "\r")
                            .replace("%0A", "\n")
                            .replace("%25", "%")
                            .nfc()
                            .collect::<String>()
                    })
                    .collect()
            } else {
                BTreeSet::new()
            },
            op: if op == "~" { "=" } else { op },
            target: if op == "~" {
                value
                    .replace("%3B", ";")
                    .replace("%20", " ")
                    .replace("%09", "\t")
                    .replace("%0A", "\n")
                    .replace("%0D", "\r")
                    .replace("%25", "%")
                    .nfc()
                    .collect()
            } else {
                value.nfc().collect()
            },
            number: value.parse::<f64>().ok().filter(|v| v.is_finite()),
            search: Search::new(value, true),
        })
    }

    fn matches(&self, cell: Option<&Cell>, system: crate::date_format::DateSystem) -> bool {
        if self.op == "#" {
            return cell
                .and_then(|c| month_key(c, system))
                .is_some_and(|m| self.choices.contains(&m));
        }
        let display = cell.map_or("", |c| c.display.as_str());
        if self.op == "{" {
            return self.choices.contains(&display.nfc().collect::<String>());
        }
        if self.op == ":" {
            return !self.target.is_empty() && self.search.contains(display);
        }
        let pair = cell.and_then(Cell::number).zip(self.number);
        if matches!(self.op, "=" | "<>") {
            let equal = display.nfc().eq(self.target.chars());
            return equal == (self.op == "=");
        }
        pair.is_some_and(|(a, b)| match self.op {
            ">" => a > b,
            "<" => a < b,
            ">=" => a >= b,
            "<=" => a <= b,
            _ => false,
        })
    }
}

// Keep inferred references inside one saved Excel filter. A hidden row
// elsewhere on the sheet is not enough to extend a selection.
pub(super) fn filtered_body(sheet: &Sheet, left: u32, right: u32, row: u32) -> Option<(u32, u32)> {
    sheet.saved_filter_bodies.iter().find_map(|&(first, a, last, b)| {
        (a <= left && right <= b && (first..=last).contains(&row)
            && sheet.filtered_print_rows.range(first..=last).next().is_some())
            .then_some((first, last))
    })
}

// Reuse the view mask when present: it already omits hidden records.
// For saved Excel filters, materialize only the two bands used by this fill.
pub(super) fn fill_rows(
    sheet: &Sheet,
    source: crate::model::PrintArea,
    target: crate::model::PrintArea,
    view: Option<std::rc::Rc<BTreeSet<u32>>>,
) -> crate::Result<Option<std::rc::Rc<BTreeSet<u32>>>> {
    if view.is_some() || sheet.filtered_print_rows.is_empty() {
        return Ok(view);
    }
    let mut rows = BTreeSet::new();
    for (top, left, bottom, right) in [source, target] {
        if top == 0 || left == 0 || bottom < top || right < left || bottom > 1_048_576 {
            return Err("フィルの範囲が正しくありません".into());
        }
        let limit = crate::sheet_clipboard::MAX_CELLS / u64::from(right - left + 1);
        let mut count = 0;
        for row in top..=bottom {
            if sheet.row_hidden(row) {
                continue;
            }
            count += 1;
            if count > limit {
                return Err("フィルは10万セル以内で指定してください".into());
            }
            rows.insert(row);
        }
    }
    Ok(Some(std::rc::Rc::new(rows)))
}

pub(super) fn rows(sheet: &Sheet, query: &str) -> BTreeSet<u32> {
    let mut rows = matching_rows(sheet, query);
    if sheet.view_filter_header {
        rows.remove(&1);
        if !rows.is_empty() && sheet.row_height(1) > 0. {
            rows.insert(1);
        }
    }
    rows
}

fn populated_rows(sheet: &Sheet, covered: &impl Fn(u32, u32) -> bool) -> BTreeSet<u32> {
    sheet.cells.iter()
        .filter(|(_, c)| !c.display.is_empty() || !c.input.is_empty())
        .filter_map(|(address, _)| {
            let (r, c) = parse_address(address)?;
            (!covered(r, c)).then_some(r)
        })
        .collect()
}

fn matching_rows(sheet: &Sheet, query: &str) -> BTreeSet<u32> {
    let covered = crate::cells::sheet_merge_cover(sheet);
    if let Some(spec) = query.strip_prefix('@')
        && let Some(conditions) = spec
            .split(';')
            .map(Condition::parse)
            .collect::<Option<Vec<_>>>()
    {
        let mut rows = populated_rows(sheet, &covered);
        rows.retain(|&row| {
            sheet.row_height(row) > 0.
                && conditions
                    .iter()
                    .all(|c| {
                        let cell = if covered(row, c.column) { None } else { sheet.display_cell(row, c.column) };
                        c.matches(cell, sheet.date_system)
                    })
        });
        return rows;
    }
    let search = Search::new(
        query.strip_prefix("@@").map_or(query, |_| &query[1..]),
        true,
    );
    sheet
        .cells
        .iter()
        .filter_map(|(address, cell)| {
            if !search.contains(&cell.display) {
                return None;
            }
            let (row, col) = parse_address(address)?;
            (!covered(row, col) && sheet.row_height(row) > 0.).then_some(row)
        })
        .collect()
}

pub(super) const PAGE: usize = 12;

pub(super) fn active_columns(query: &str) -> BTreeSet<u32> {
    query.strip_prefix('@').and_then(|spec| {
        spec.split(';')
            .map(|part| Condition::parse(part).map(|condition| condition.column))
            .collect::<Option<BTreeSet<_>>>()
    }).unwrap_or_default()
}

pub(super) fn values(sheet: &Sheet, column: u32) -> Vec<String> {
    let covered = crate::cells::sheet_merge_cover(sheet);
    populated_rows(sheet, &covered).into_iter()
        .filter(|&r| !(r == 1 && sheet.view_filter_header) && sheet.row_height(r) > 0.)
        .map(|r| {
            if covered(r, column) { return String::new(); }
            sheet
                .display_cell(r, column)
                .map_or("", |c| c.display.as_str())
                .nfc()
                .collect::<String>()
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn change(query: &str, column: u32, value: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(spec) = query.strip_prefix('@') {
        for part in spec.split(';') {
            let Some(c) = Condition::parse(part) else {
                parts.clear();
                break;
            };
            if c.column != column {
                parts.push(part.to_owned());
            }
        }
    }
    if let Some(value) = value {
        let name = crate::model::column_heading(column, false);
        let clause = if value.trim() != value || value.contains([';', '\n', '\r', '\t']) {
            let escaped = value
                .replace('%', "%25")
                .replace(';', "%3B")
                .replace(' ', "%20")
                .replace('\t', "%09")
                .replace('\n', "%0A")
                .replace('\r', "%0D");
            format!("{name}~{escaped}")
        } else {
            format!("{name}={value}")
        };
        parts.push(clause);
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("@{}", parts.join(";"))
    }
}

pub(super) fn label(
    values: &[String],
    start: usize,
    index: usize,
    draft: Option<&BTreeSet<String>>,
) -> String {
    match index {
        0 => "すべて解除".into(),
        1 => "この列を解除".into(),
        2 => "‹ 前の候補".into(),
        3 => format!(
            "次の候補 ›  {}/{}",
            start / PAGE + 1,
            values.len().div_ceil(PAGE).max(1)
        ),
        4 => draft.map_or_else(|| "複数選択…".into(), |s| format!("適用（{}件）", s.len())),
        _ => {
            let value = &values[start + index - 5];
            let mark = match draft {
                Some(set) if set.contains(value) => "☑ ",
                Some(_) => "☐ ",
                None => "  ",
            };
            let text = if value.is_empty() {
                "（空白）".into()
            } else {
                value.replace(['\r', '\n', '\t'], " ")
            };
            format!("{mark}{text}")
        }
    }
}

pub(super) fn selected(query: &str, col: u32) -> BTreeSet<String> {
    if let Some(spec) = query.strip_prefix('@')
        && let Some(conditions) = spec
            .split(';')
            .map(Condition::parse)
            .collect::<Option<Vec<_>>>()
    {
        for c in conditions {
            if c.column == col {
                match c.op {
                    "=" => return BTreeSet::from([c.target]),
                    "{" => return c.choices,
                    _ => (),
                }
            }
        }
    }
    BTreeSet::new()
}

pub(super) fn apply(query: &str, col: u32, choices: &BTreeSet<String>) -> String {
    let mut result = change(query, col, None);
    if choices.is_empty() {
        return result;
    }
    result.push(if result.is_empty() { '@' } else { ';' });
    result.push_str(&crate::model::column_heading(col, false));
    result.push('{');
    for (i, value) in choices.iter().enumerate() {
        if i > 0 {
            result.push('|');
        }
        result.push_str(
            &value
                .replace('%', "%25")
                .replace('|', "%7C")
                .replace(';', "%3B")
                .replace('}', "%7D")
                .replace('\t', "%09")
                .replace('\r', "%0D")
                .replace('\n', "%0A"),
        );
    }
    result.push('}');
    result
}

#[test]
fn multi_filter_preserves_literals_blanks_and_other_columns() {
    let values = BTreeSet::from([
        "".to_owned(),
        " 東京|大阪; %7C}\n".to_owned(),
        "Việt".to_owned(),
    ]);
    let query = apply("@AB=京都;D>=10000", 28, &values);
    assert_eq!(selected(&query, 28), values);
    assert_eq!(change(&query, 28, None), "@D>=10000");
    assert_eq!(
        selected("@AB=京都", 28),
        BTreeSet::from(["京都".to_owned()])
    );
}

// A repeated title can itself match a search or a blank-column filter.
// It belongs on the printed page but cannot qualify a sheet or an area.
pub(super) fn print_detail_rows<'a>(
    doc: &super::Document,
    sheets: &[Sheet],
    index: usize,
    visible: &'a BTreeSet<u32>,
) -> crate::Result<std::borrow::Cow<'a, BTreeSet<u32>>> {
    use std::borrow::Cow;
    let settings = crate::formats::xlsx::worksheet_print_settings(
        &sheets[index], sheets, doc.package.as_deref(), &doc.pivot_record_edits,
    )?;
    let titles = crate::model::print_title_ranges(&settings.repeat_rows, false).unwrap_or_default();
    if !titles.iter().any(|&(a, b)| visible.range(a..=b).next().is_some()) {
        return Ok(Cow::Borrowed(visible));
    }
    Ok(Cow::Owned(visible.iter().copied()
        .filter(|row| !titles.iter().any(|&(a, b)| (a..=b).contains(row)))
        .collect()))
}

// Use the sparse layout path so gaps between distant matches take no paper.
// Preserve coordinates, calculated values, styles and drawing anchors.
pub(super) fn restrict_print_rows(
    doc: &super::Document,
    sheets: &[Sheet],
    sheet: &mut Sheet,
    visible: &BTreeSet<u32>,
    selection: Option<(u32, u32)>,
) -> crate::Result<()> {
    let (top, bottom) = selection.unwrap_or((1, 1_048_576));
    if !visible.range(top..=bottom).any(|&r| r != 1 || !sheet.view_filter_header) {
        return Err("印刷対象に絞り込みと一致する行がありません".into());
    }
    let mut heights = visible
        .iter()
        .map(|&r| (r, sheet.row_height(r)))
        .collect::<std::collections::BTreeMap<_, _>>();
    if selection.is_none() {
        let settings = crate::formats::xlsx::worksheet_print_settings(
            sheet, sheets, doc.package.as_deref(), &doc.pivot_record_edits,
        )?;
        for (first, last) in
            crate::model::print_title_ranges(&settings.repeat_rows, false).unwrap_or_default()
        {
            for row in first..=last {
                let height = sheet.row_height(row);
                if height > 0. {
                    heights.insert(row, height);
                }
            }
        }
    }
    sheet.print_view_matches = visible
        .iter()
        .copied()
        .filter(|&r| r != 1 || !sheet.view_filter_header)
        .collect();
    sheet.default_rows_hidden = true;
    sheet.heights = heights;
    Ok(())
}

pub(super) fn filtered_workbook(
    doc: &super::Document,
    query: &str,
    chosen: Option<&[usize]>,
    ignore_print_area: bool,
) -> crate::Result<(super::Document, Vec<usize>, usize)> {
    let super::Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    if let Some(indices) = chosen {
        if indices.is_empty() {
            return Err("出力するシートを選択してください".into());
        }
        if indices
            .iter()
            .any(|&i| !sheets.get(i).is_some_and(|s| s.visibility.visible()))
        {
            return Err("非表示シートは再表示してから印刷してください".into());
        }
    }
    let mut filtered = doc.clone();
    let super::Content::Sheets(output) = &mut filtered.content else {
        unreachable!()
    };
    let mut included = Vec::new();
    let mut omitted = 0;
    for (i, sheet) in sheets.iter().enumerate() {
        if !sheet.visibility.visible() || chosen.is_some_and(|ids| !ids.contains(&i)) {
            continue;
        }
        if sheet.chart_sheet_print.is_none() {
            let visible = rows(sheet, query);
            if visible.is_empty() {
                omitted += 1;
                continue;
            }
            let matches = print_detail_rows(doc, sheets, i, &visible)?;
            if !matches.iter().any(|&r| r != 1 || !sheet.view_filter_header)
                || (!ignore_print_area && !matches_print_area(doc, i, sheets, &matches)?)
            {
                omitted += 1;
                continue;
            }
            restrict_print_rows(doc, sheets, &mut output[i], &matches, None)?;
        }
        included.push(i);
    }
    if included.is_empty() {
        return Err("印刷範囲内に絞り込みと一致する行がありません。印刷範囲または絞り込み条件を変更してください".into());
    }
    Ok((filtered, included, omitted))
}

pub(super) fn matches_print_area(
    doc: &super::Document,
    index: usize,
    sheets: &[Sheet],
    rows: &BTreeSet<u32>,
) -> crate::Result<bool> {
    let regions =
        crate::formats::xlsx::print_regions(doc.package.as_deref(), index, &sheets[index], sheets)?;
    Ok(regions.areas.is_empty()
        || regions.areas.iter().any(|region| {
            let (first, _, last, _) = region.bounds((1_048_576, 16_384));
            rows.range(first..=last).any(|&r| r != 1 || !sheets[index].view_filter_header)
        }))
}

fn month_key(cell: &Cell, system: crate::date_format::DateSystem) -> Option<String> {
    use chrono::Datelike;
    let serial = cell.number()?;
    if !crate::date_format::is_calendar_format(&cell.style.number_format) {
        return None;
    }
    let month = crate::date_format::serial_month(serial, system)?;
    let days = serial.floor() as i64;
    let year = if system == crate::date_format::DateSystem::Excel1900 && days == 60 {
        1900
    } else {
        system.civil_date(days)?.year()
    };
    Some(format!("{year:04}-{month:02}"))
}

pub(super) fn months(sheet: &Sheet, col: u32) -> Vec<String> {
    sheet
        .cells
        .iter()
        .filter_map(|(addr, cell)| {
            let (r, c) = parse_address(addr)?;
            if c != col || (r == 1 && sheet.view_filter_header) || sheet.row_height(r) <= 0. {
                return None;
            }
            month_key(cell, sheet.date_system)
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn selected_months(query: &str, col: u32) -> BTreeSet<String> {
    query
        .strip_prefix('@')
        .into_iter()
        .flat_map(|q| q.split(';'))
        .filter_map(Condition::parse)
        .find(|c| c.column == col && c.op == "#")
        .map(|c| c.choices)
        .unwrap_or_default()
}

pub(super) fn apply_months(query: &str, col: u32, choices: &BTreeSet<String>) -> String {
    let mut result = change(query, col, None);
    if !choices.is_empty() {
        result.push(if result.is_empty() { '@' } else { ';' });
        result.push_str(&crate::model::column_heading(col, false));
        result.push('#');
        result.push_str(
            &choices
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("|"),
        );
    }
    result
}

#[test]
fn month_filters_compare_calendar_values_across_formats_and_epochs() {
    use crate::date_format::{DateSystem::*, imported_date};
    use crate::model::{Content, Document, Kind};
    for system in [Excel1900, Excel1904] {
        let mut doc = Document::new(Kind::Spreadsheet);
        doc.date_system = system;
        let Content::Sheets(ss) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut ss[0];
        sheet.cells.clear();
        for (r, text, region) in [
            (2, "令和6年2月1日", "東京"),
            (3, "2024-02-29 23:59", "大阪"),
            (4, "2024/3/1", "東京"),
            (5, "2025/2/1", "東京"),
        ] {
            let (v, f) = imported_date(text, system).unwrap();
            let cell = sheet.ensure_cell(r, 1);
            cell.set_input(v);
            cell.style.number_format = f;
            sheet.ensure_cell(r, 2).set_input(region.into());
        }
        sheet.ensure_cell(6, 1).set_input("'2024-02".into());
        sheet.ensure_cell(7, 1).set_input("45345".into());
        doc.recalculate();
        let Content::Sheets(ss) = &doc.content else {
            unreachable!()
        };
        let sheet = &ss[0];
        assert_eq!(months(sheet, 1), ["2024-02", "2024-03", "2025-02"]);
        assert_eq!(rows(sheet, "@A#2024-02"), BTreeSet::from([2, 3]));
        let set = BTreeSet::from(["2024-02".into(), "2024-03".into()]);
        let query = apply_months("@A=古い値;B=東京", 1, &set);
        assert_eq!(selected_months(&query, 1), set);
        assert_eq!(rows(sheet, &query), BTreeSet::from([2, 4]));
        assert_eq!(change(&query, 1, None), "@B=東京");
    }
}

pub(super) fn save(doc: &super::Document, index: usize, active_row: u32, query: &str) -> crate::Result<(super::Document, usize)> {
    use crate::formats::pivot_cache::save_filter::{Criterion, apply};
    let super::Content::Sheets(sheets) = &doc.content else { return Err("表を選択してください".into()) };
    let sheet = sheets.get(index).ok_or("表を選択してください")?;
    let error = "列のメニューで条件を指定してから保存してください";
    let mut criteria = std::collections::BTreeMap::new();
    for part in query.strip_prefix('@').ok_or(error)?.split(';') {
        let c = Condition::parse(part).ok_or(error)?;
        let criterion = match c.op {
            "=" => Criterion::Values(vec![c.target]),
            "{" => Criterion::Values(c.choices.into_iter().collect()),
            "#" => Criterion::Months(c.choices.into_iter().collect()),
            ">" | "<" | ">=" | "<=" if c.number.is_some() => {
                let op = match c.op {
                    ">" => "greaterThan",
                    "<" => "lessThan",
                    ">=" => "greaterThanOrEqual",
                    _ => "lessThanOrEqual",
                };
                Criterion::Comparison(op, c.target)
            }
            "<>" | ":" => {
                let literal = c.target.replace('~', "~~").replace('*', "~*").replace('?', "~?");
                if c.op == ":" {
                    Criterion::Comparison("equal", format!("*{literal}*"))
                } else {
                    Criterion::Comparison("notEqual", literal)
                }
            }
            _ => return Err(error.into()),
        };
        if criteria.insert(c.column, criterion).is_some() {
            return Err("同じ列に複数の条件がある場合は複数選択を使ってください".into());
        }
    }
    let mut next = doc.clone();
    let count = apply(&mut next, index, active_row, criteria, &rows(sheet, query))?;
    Ok((next, count))
}
