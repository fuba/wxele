use super::{Cell, Sheet, parse_address};
use crate::text_search::Search;
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

struct Condition<'a> {
    column: u32,
    op: &'a str,
    target: String,
    number: Option<f64>,
    search: Search<'a>,
}

impl<'a> Condition<'a> {
    fn parse(part: &'a str) -> Option<Self> {
        let part = part.trim();
        let end = part.find(|c: char| !c.is_ascii_alphabetic())?;
        let (_, column) = parse_address(&format!("{}1", &part[..end]))?;
        let rest = part[end..].trim_start();
        let op = ["<>", ">=", "<=", "=", ">", "<", ":", "~"]
            .into_iter()
            .find(|op| rest.starts_with(op))?;
        let value = rest[op.len()..].trim();
        Some(Self {
            column,
            op: if op == "~" { "=" } else { op },
            target: if op == "~" {
                value.replace("%3B", ";").replace("%20", " ").replace("%09", "\t")
                    .replace("%0A", "\n").replace("%0D", "\r").replace("%25", "%").nfc().collect()
            } else { value.nfc().collect() },
            number: value.parse::<f64>().ok().filter(|v| v.is_finite()),
            search: Search::new(value, true),
        })
    }

    fn matches(&self, cell: Option<&Cell>) -> bool {
        let display = cell.map_or("", |c| c.display.as_str());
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

pub(super) fn rows(sheet: &Sheet, query: &str) -> BTreeSet<u32> {
    if let Some(spec) = query.strip_prefix('@')
        && let Some(conditions) = spec
            .split(';')
            .map(Condition::parse)
            .collect::<Option<Vec<_>>>()
    {
        let mut rows: BTreeSet<_> = sheet
            .cells
            .iter()
            .filter(|(_, c)| !c.display.is_empty() || !c.input.is_empty())
            .filter_map(|(address, _)| parse_address(address).map(|p| p.0))
            .collect();
        rows.retain(|&row| {
            sheet.row_height(row) > 0.
                && conditions
                    .iter()
                    .all(|c| c.matches(sheet.display_cell(row, c.column)))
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
            let (row, _) = parse_address(address)?;
            (sheet.row_height(row) > 0.).then_some(row)
        })
        .collect()
}

pub(super) const PAGE: usize = 12;

pub(super) fn values(sheet: &Sheet, column: u32) -> Vec<String> {
    let rows: BTreeSet<_> = sheet.cells.iter()
        .filter(|(_, c)| !c.display.is_empty() || !c.input.is_empty())
        .filter_map(|(address, _)| parse_address(address).map(|p| p.0))
        .collect();
    rows.into_iter().filter(|&r| sheet.row_height(r) > 0.)
        .map(|r| sheet.display_cell(r, column).map_or("", |c| c.display.as_str()).nfc().collect::<String>())
        .collect::<BTreeSet<_>>().into_iter().collect()
}

pub(super) fn change(query: &str, column: u32, value: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(spec) = query.strip_prefix('@') {
        for part in spec.split(';') {
            let Some(c) = Condition::parse(part) else {
                parts.clear();
                break;
            };
            if c.column != column { parts.push(part.to_owned()); }
        }
    }
    if let Some(value) = value {
        let name = crate::model::column_heading(column, false);
        let clause = if value.trim() != value || value.contains([';', '\n', '\r', '\t']) {
            let escaped = value.replace('%', "%25").replace(';', "%3B").replace(' ', "%20")
                .replace('\t', "%09").replace('\n', "%0A").replace('\r', "%0D");
            format!("{name}~{escaped}")
        } else { format!("{name}={value}") };
        parts.push(clause);
    }
    if parts.is_empty() { String::new() } else { format!("@{}", parts.join(";")) }
}

pub(super) fn label(values: &[String], start: usize, index: usize) -> String {
    match index {
        0 => "すべての絞り込みを解除".into(),
        1 => "この列の条件を解除".into(),
        2 => "‹ 前の候補".into(),
        3 => format!("次の候補 ›  {}/{}", start / PAGE + 1, values.len().div_ceil(PAGE).max(1)),
        _ => {
            let value = &values[start + index - 4];
            if value.is_empty() { "（空白）".into() }
            else { format!("  {}", value.replace(['\r','\n','\t'], " ")) }
        }
    }
}
