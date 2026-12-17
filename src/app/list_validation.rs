use super::*;
use std::rc::Rc;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Cache {
    package: Weak<formats::Package>,
    part: String,
    rules: Rc<Vec<Rule>>,
}

struct Rule {
    areas: Vec<PrintArea>,
    source: String,
    dropdown: bool,
    limit: Option<Limit>,
    stop: bool,
    blank: bool,
    error: String,
}

fn read(doc: &Document, index: usize, package: &formats::Package, part: &str) -> Vec<Rule> {
    let Some(data) = package.parts.get(part) else {
        return vec![];
    };
    if !data.windows(15).any(|s| s == b"dataValidations") {
        return vec![];
    }
    let Ok(xml) = package.get(part) else {
        return vec![];
    };
    let Some(validations) = xml.child("dataValidations") else {
        return vec![];
    };
    parse_rules(doc, index, validations)
}

fn parse_rules(doc: &Document, index: usize, validations: &formats::Element) -> Vec<Rule> {
    let mut names = None;
    let mut rules = vec![];
    for node in validations
        .elements()
        .filter(|n| n.local() == "dataValidation")
    {
        let Some(formula) = node.child("formula1") else {
            continue;
        };
        let text = formula.text();
        let mut source = text.trim().trim_start_matches('=').trim().to_owned();
        let kind = node.attr("type").unwrap_or_default();
        let limit = if kind == "list" {
            None
        } else {
            let Some(limit) = Limit::parse(
                kind,
                node.attr("operator").unwrap_or("between"),
                &source,
                node.child("formula2").map(|n| n.text()),
                doc.date_system,
            ) else {
                continue;
            };
            Some(limit)
        };
        if limit.is_none()
            && !source.starts_with('"')
            && !source.contains('!')
            && range(&source).is_none()
        {
            let entries =
                names.get_or_insert_with(|| crate::defined_names::list(doc).unwrap_or_default());
            let Some(value) = [Some(index), None]
                .into_iter()
                .find_map(|scope| {
                    entries
                        .iter()
                        .find(|e| e.key.scope == scope && crate::model::sheet_names_match(&e.key.name, &source))
                })
                .and_then(|e| e.formula.as_ref())
            else {
                continue;
            };
            source = value.trim().trim_start_matches('=').trim().to_owned();
        }
        let areas: Vec<_> = node
            .attr("sqref")
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(range)
            .collect();
        if areas.is_empty() {
            continue;
        }
        let yes = |key| matches!(node.attr(key), Some("1" | "true"));
        rules.push(Rule {
            areas,
            source,
            dropdown: limit.is_none() && !yes("showDropDown"),
            limit,
            stop: yes("showErrorMessage") && node.attr("errorStyle").unwrap_or("stop") == "stop",
            blank: yes("allowBlank"),
            error: node
                .attr("error")
                .unwrap_or(match kind {
                    "whole" => "指定条件に合う整数を入力してください",
                    "decimal" => "指定条件に合う数値を入力してください",
                    "date" => "指定条件に合う日付を入力してください",
                    "time" => "指定条件に合う時刻を入力してください",
                    "textLength" => "文字数が指定条件に合いません",
                    _ => "リストの候補から選択してください",
                })
                .to_owned(),
        });
    }
    rules
}

impl Rule {
    fn choices(&self, sheets: &[Sheet], index: usize, row: u32, col: u32) -> Option<Vec<String>> {
        if let Some(text) = self
            .source
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
        {
            return Some(text.split(',').map(|s| s.replace("\"\"", "\"")).collect());
        }
        let (sheet, reference) =
            if let Some((name, reference)) = split_sheet_reference(&self.source) {
                (
                    sheets.iter().find(|s| crate::model::sheet_names_match(&s.name, &name))?,
                    reference,
                )
            } else {
                (&sheets[index], self.source.as_str())
            };
        let (a, b) = reference.split_once(':').unwrap_or((reference, reference));
        let (r, c) = self.shift(a, row, col)?;
        let (z, d) = self.shift(b, row, col)?;
        if (r != z && c != d) || r.abs_diff(z).max(c.abs_diff(d)) >= 32767 {
            return None;
        }
        let mut choices = Vec::new();
        for row in r.min(z)..=r.max(z) {
            for col in c.min(d)..=c.max(d) {
                if let Some(cell) = sheet.cell(row, col)
                    && !cell.value.is_empty()
                {
                    choices.push(cell.value.clone());
                }
            }
        }
        Some(choices)
    }
}

impl App {
    fn list_rules(&self, index: usize) -> Option<Rc<Vec<Rule>>> {
        self.list_rules_for(self.doc(), index)
    }

    fn list_rules_for(&self, doc: &Document, index: usize) -> Option<Rc<Vec<Rule>>> {
        let Content::Sheets(ss) = &doc.content else {
            return None;
        };
        let sheet = ss.get(index)?;
        if doc.package.is_none() && !sheet.xls_validation.is_empty() {
            let rules = formats::xls_validation::rules_named(sheet, &formats::Element::new("worksheet"), &doc.xls_defined_names).ok()?;
            return Some(Rc::new(parse_rules(doc, index, &rules)));
        }
        let part = sheet.source_part.as_ref()?;
        let package = doc.package.as_ref()?;
        let mut cache = self.validation_cache.borrow_mut();
        if cache.part != *part || !cache.package.ptr_eq(&Arc::downgrade(package)) {
            cache.rules = Rc::new(read(doc, index, package, part));
            cache.package = Arc::downgrade(package);
            cache.part = part.clone();
        }
        Some(cache.rules.clone())
    }

    pub(super) fn list_choices(&self) -> Option<Vec<String>> {
        let Content::Sheets(ss) = &self.doc().content else {
            return None;
        };
        let (r, c) = self.selected;
        let rules = self.list_rules(self.sheet)?;
        let rule = rules
            .iter()
            .find(|rule| rule.dropdown && rule.contains(r, c))?;
        rule.choices(ss, self.sheet, r, c).filter(|v| !v.is_empty())
    }

    pub(super) fn entry_date(&self, index: usize, r: u32, c: u32, input: &str) -> Option<(String,String)> {
        let Content::Sheets(sheets) = &self.doc().content else { return None };
        let sheet = sheets.get(index)?;
        let date = super::convert_numbers::typed_date(sheet, r, c, input, self.doc().date_system)?;
        // List members and length-constrained fields are compared as typed.
        if self.list_rules(index).is_some_and(|rules| rules.iter().any(|rule| {
            rule.contains(r,c) && rule.limit.as_ref().is_none_or(|limit| limit.length)
        })) {
            let format = sheet.cell_style(r, c).map_or("General", |s| s.number_format.as_str());
            return Some((format!("'{input}"), format.to_owned()));
        }
        Some(date)
    }

    pub(super) fn check_list_value(
        &self,
        index: usize,
        r: u32,
        c: u32,
        input: &str,
    ) -> crate::Result<Option<Box<Document>>> {
        if let Content::Sheets(sheets) = &self.doc().content
            && let Some(sheet) = sheets.get(index)
            && (sheet.cells_protected() || !sheet.result_ranges.is_empty())
            && !sheet.cell(r, c).map_or(input.is_empty(), |v| v.matches_editor(input, self.doc().date_system))
        {
            sheet.check_cell_write(r, c)?;
            sheet.check_result_range((r, c, r, c))?;
        }
        let Some(rules) = self.list_rules(index) else {
            return Ok(None);
        };
        let Content::Sheets(ss) = &self.doc().content else {
            return Ok(None);
        };
        if rules.is_empty()
            || ss[index]
                .cell(r, c)
                .map_or(input.is_empty(), |v| v.matches_editor(input, self.doc().date_system))
        {
            return Ok(None);
        }
        if input.starts_with('=') {
            if !rules.iter().any(|rule| rule.stop && rule.contains(r, c)) {
                return Ok(None);
            }
            let mut next = Box::new(self.doc().clone());
            let Content::Sheets(sheets) = &mut next.content else {
                unreachable!()
            };
            sheets[index]
                .ensure_cell(r, c)
                .set_user_input(input.to_owned());
            next.recalculate();
            self.validate_block(index, &next, (r, c, r, c), None, false)?;
            return Ok(Some(next));
        }
        let date = self.entry_date(index, r, c, input);
        let input = date.as_ref().map_or(input, |(value, _)| value.as_str());
        let value = input.strip_prefix('\'').unwrap_or(input);
        for rule in rules.iter() {
            if !rule.stop || !rule.contains(r, c) {
                continue;
            }
            if value.is_empty() && rule.blank {
                continue;
            }
            if let Some(limit) = &rule.limit {
                let numeric = !input.starts_with('\'')
                    && !ss[index]
                        .cell(r, c)
                        .is_some_and(|v| v.style.number_format == "@");
                if !limit.accepts(value, numeric, |b| rule.resolve(b, ss, index, r, c)) {
                    return Err(format!("{}  {}", address(r, c), rule.error));
                }
                continue;
            }
            if let Some(items) = rule.choices(ss, index, r, c)
                && !items.iter().any(|s| s.eq_ignore_ascii_case(value))
            {
                return Err(format!("{}  {}", address(r, c), rule.error));
            }
        }
        Ok(None)
    }
}

impl Rule {
    fn fixed_source(&self) -> bool {
        let reference = self.source.rsplit('!').next().unwrap_or("");
        self.source.starts_with('"')
            || reference
                .split(':')
                .all(|part| part.starts_with('$') && part[1..].contains('$'))
    }
    fn contains(&self, r: u32, c: u32) -> bool {
        self.areas
            .iter()
            .any(|&(a, b, z, d)| (a..=z).contains(&r) && (b..=d).contains(&c))
    }
}

impl App {
    // Check the fully recalculated candidate, including copied formulas and
    // list sources updated by the same operation, before touching history.
    pub(super) fn validate_transfer(
        &self,
        next: &Document,
        (top, left, bottom, right): PrintArea,
        visible: Option<&std::collections::BTreeSet<u32>>,
    ) -> crate::Result<()> {
        self.validate_block(self.sheet, next, (top, left, bottom, right), visible, false)
    }

    pub(super) fn validate_block(
        &self,
        index: usize,
        next: &Document,
        (top, left, bottom, right): PrintArea,
        visible: Option<&std::collections::BTreeSet<u32>>,
        skip_hidden: bool,
    ) -> crate::Result<()> {
        if let Content::Sheets(sheets) = &self.doc().content
            && let Some(sheet) = sheets.get(index)
        {
            sheet.check_result_range((top, left, bottom, right))?;
        }
        self.validate_block_values(index, next, (top, left, bottom, right), visible, skip_hidden)
    }

    pub(super) fn validate_block_values(
        &self,
        index: usize,
        next: &Document,
        (top, left, bottom, right): PrintArea,
        visible: Option<&std::collections::BTreeSet<u32>>,
        skip_hidden: bool,
    ) -> crate::Result<()> {
        let Some(rules) = self.list_rules_for(next, index) else {
            return Ok(());
        };
        let (Content::Sheets(before), Content::Sheets(after)) =
            (&self.doc().content, &next.content)
        else {
            return Ok(());
        };
        let old = &before[index];
        let new = &after[index];
        for rule in rules.iter().filter(|rule| rule.stop) {
            let mut fixed = None;
            for &(a, b, z, d) in &rule.areas {
                let rows = top.max(a)..=bottom.min(z);
                let cols = left.max(b)..=right.min(d);
                if rows.is_empty() || cols.is_empty() {
                    continue;
                }
                let rows: Box<dyn Iterator<Item = u32> + '_> = match visible {
                    Some(allowed) => Box::new(allowed.range(rows).copied()),
                    None => Box::new(rows),
                };
                for r in rows {
                    if skip_hidden && old.row_height(r) <= 0. {
                        continue;
                    }
                    for c in cols.clone() {
                        if skip_hidden && old.column_width(c) <= 0. {
                            continue;
                        }
                        let dest = new.cell(r, c);
                        if old.cell(r, c).map_or("", |v| v.input.as_str())
                            == dest.map_or("", |v| v.input.as_str())
&& old.cell(r,c).map(|v|(&v.value,v.value_type))==dest.map(|v|(&v.value,v.value_type))
// The same order quantity can exceed a newly pasted stock limit.
&& rule.limit.as_ref().is_none_or(|limit| {
std::iter::once(&limit.first).chain(limit.second.iter()).all(|bound|
rule.resolve(bound,before,index,r,c)==rule.resolve(bound,after,index,r,c))
}) {
                            continue;
                        }
                        let value = dest.map_or("", |v| v.value.as_str());
                        if value.is_empty() && rule.blank {
                            continue;
                        }
                        let allowed = if let Some(limit) = &rule.limit {
                            limit.accepts(value, dest.is_some_and(|v| v.value_type == 1), |b| {
                                rule.resolve(b, after, index, r, c)
                            })
                        } else if rule.fixed_source() {
                            let choices = fixed.get_or_insert_with(|| {
                                rule.choices(after, index, r, c).map(|items| {
                                    items
                                        .into_iter()
                                        .map(|v| v.to_ascii_lowercase())
                                        .collect::<std::collections::HashSet<_>>()
                                })
                            });
                            choices
                                .as_ref()
                                .is_none_or(|v| v.contains(&value.to_ascii_lowercase()))
                        } else {
                            rule.choices(after, index, r, c).is_none_or(|items| {
                                items.iter().any(|s| s.eq_ignore_ascii_case(value))
                            })
                        };
                        if !allowed {
                            return Err(format!(
                                "{}  {}（変更は適用されませんでした）",
                                address(r, c),
                                rule.error
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

struct Limit {
    whole: bool,
    length: bool,
    op: String,
    first: Bound,
    second: Option<Bound>,
}
impl Limit {
    fn parse(
        kind: &str, op: &str, a: &str, b: Option<String>,
        system: crate::date_format::DateSystem,
    ) -> Option<Self> {
        if !matches!(kind, "whole" | "decimal" | "textLength" | "date" | "time") {
            return None;
        }
        let bound = |s: &str| Bound::parse(s, system);
        let second = match op {
            "between" | "notBetween" => Some(bound(&b?)?),
            "equal" | "notEqual" | "greaterThan" | "greaterThanOrEqual" | "lessThan"
            | "lessThanOrEqual" => None,
            _ => return None,
        };
        Some(Self {
            whole: kind == "whole",
            length: kind == "textLength",
            op: op.into(),
            first: bound(a)?,
            second,
        })
    }
    fn accepts(&self, value: &str, numeric: bool, resolve: impl Fn(&Bound) -> Option<f64>) -> bool {
        let Some(a) = resolve(&self.first) else {
            return true;
        };
        let second = if let Some(bound) = &self.second {
            let Some(b) = resolve(bound) else { return true };
            Some(b)
        } else {
            None
        };
        let x = if self.length {
            value.chars().count() as f64
        } else {
            if !numeric {
                return false;
            }
            let Some(x) = value
                .parse::<f64>()
                .ok()
                .or_else(|| ironcalc_base::numeric_input(value, "en").map(|(v, _)| v))
            else {
                return false;
            };
            if !x.is_finite() || self.whole && x.fract() != 0. {
                return false;
            }
            x
        };

        match self.op.as_str() {
            "equal" => x == a,
            "notEqual" => x != a,
            "lessThan" => x < a,
            "greaterThan" => x > a,
            "lessThanOrEqual" => x <= a,
            "greaterThanOrEqual" => x >= a,
            _ => {
                second.is_some_and(|b| (a.min(b)..=a.max(b)).contains(&x) == (self.op == "between"))
            }
        }
    }
}

enum Bound {
    Number(f64),
    Cell(Option<String>, String),
}
impl Bound {
    fn parse(s: &str, system: crate::date_format::DateSystem) -> Option<Self> {
        let s = s.trim().trim_start_matches('=').trim();
        if let Ok(n) = s.parse::<f64>() {
            return n.is_finite().then_some(Self::Number(n));
        }
        // Excel stores date/time bounds as serials or as formulas. Only fold
        // literal constructors here. Leave dynamic or invalid bounds unresolved.
        if !s.contains('!') && let Some((name, args)) = s.split_once('(') {
            let mut args = args.strip_suffix(')')?.split(',');
            let mut next = || args.next()?.trim().parse::<u32>().ok();
            let (a, b, c) = (next()?, next()?, next()?);
            if args.next().is_some() {
                return None;
            }
            if name.trim().eq_ignore_ascii_case("DATE") && (1900..=9999).contains(&a) {
                let date = chrono::NaiveDate::from_ymd_opt(a as i32, b, c)?;
                return system.serial(date).map(Self::Number);
            }
            if name.trim().eq_ignore_ascii_case("TIME") && a < 24 && b < 60 && c < 60 {
                return Some(Self::Number(f64::from(a * 3600 + b * 60 + c) / 86400.));
            }
            return None;
        }
        let (sheet, addr) = match split_sheet_reference(s) {
            Some((name, addr)) => (Some(name.to_string()), addr),
            None => (None, s),
        };
        parse_address(addr)?;
        Some(Self::Cell(sheet, addr.into()))
    }
}
impl Rule {
    fn shift(&self, address: &str, row: u32, col: u32) -> Option<(u32, u32)> {
        let (base_r, base_c, _, _) = self.areas[0];
        let (mut r, mut c) = parse_address(address)?;
        if !address.trim_start_matches('$').contains('$') {
            r = r.checked_add(row)?.checked_sub(base_r)?;
        }
        if !address.starts_with('$') {
            c = c.checked_add(col)?.checked_sub(base_c)?;
        }
        (r > 0 && c > 0 && r <= 1048576 && c <= 16384).then_some((r, c))
    }
    fn resolve(
        &self,
        bound: &Bound,
        sheets: &[Sheet],
        index: usize,
        row: u32,
        col: u32,
    ) -> Option<f64> {
        match bound {
            Bound::Number(v) => Some(*v),
            Bound::Cell(name, addr) => {
                let sheet = match name {
                    Some(n) => sheets.iter().find(|s| s.name.eq_ignore_ascii_case(n))?,
                    None => sheets.get(index)?,
                };
                let (r, c) = self.shift(addr, row, col)?;
                let Some(cell) = sheet.cell(r, c).filter(|cell| !cell.value.is_empty()) else {
                    return (!self.blank).then_some(0.);
                };
                if cell.value_type != 1 {
                    return None;
                }
                cell.value.parse::<f64>().ok().filter(|v| v.is_finite())
            }
        }
    }
}

impl App {
    pub(super) fn has_validation_in(&self, (top, left, bottom, right): PrintArea) -> bool {
        self.list_rules(self.sheet).is_some_and(|rules| {
            rules.iter().any(|rule| {
                rule.stop
                    && rule
                        .areas
                        .iter()
                        .any(|&(a, b, z, d)| a <= bottom && b <= right && top <= z && left <= d)
            })
        })
    }
}
