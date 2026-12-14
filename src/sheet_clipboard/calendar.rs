//! Calendar patterns for the fill handle. Always calculate from the seed
//! so a short month cannot permanently change the intended day.
use super::{Cell, FillLane};
use crate::date_format::{DateSystem, is_calendar_format};
use chrono::{Datelike, NaiveDate};

pub(super) struct MonthSeries {
    system: DateSystem,
    first_month: i64,
    step: i64,
    day: u32,
    time: f64,
}

fn days_in_month(system: DateSystem, year: i32, month: u32) -> u32 {
    if system == DateSystem::Excel1900 && (year, month) == (1900, 2) {
        return 29;
    }
    (28..=31).rev().find(|&day| NaiveDate::from_ymd_opt(year, month, day).is_some()).unwrap()
}

impl MonthSeries {
    pub(super) fn input(&self, offset: i64) -> Option<String> {
        let index = self.first_month + offset * self.step;
        let year = i32::try_from(index.div_euclid(12)).ok()?;
        let month = index.rem_euclid(12) as u32 + 1;
        if !(1900..=9999).contains(&year) { return None; }
        let day = self.day.min(days_in_month(self.system, year, month));
        let serial = if (year, month, day) == (1900, 2, 29) {
            60.
        } else {
            self.system.serial(NaiveDate::from_ymd_opt(year, month, day)?)?
        };
        Some((serial + self.time).to_string())
    }
}

pub(super) fn detect<'a>(
    system: DateSystem,
    length: u32,
    cell_at: impl Fn(u32) -> &'a Cell,
) -> Option<FillLane<'a>> {
    let first = cell_at(0);
    if first.value_type == 2 {
        return labels(length, cell_at);
    }
    let serial = |cell: &Cell| {
        if cell.value_type != 1 || cell.input.starts_with('=')
            || !is_calendar_format(&cell.style.number_format) { return None; }
        cell.number().filter(|value| (0. ..3_000_000.).contains(value))
    };
    let start = serial(first)?;
    if length == 1 { return Some(FillLane::Numeric(start, 1.)); }
    let parts = |value: f64| {
        if (value.fract() - start.fract()).abs() > 1e-9 { return None; }
        let (y, m, d) = if system == DateSystem::Excel1900 && value.floor() == 60. {
            (1900, 2, 29)
        } else {
            let date = system.civil_date(value.floor() as i64)?;
            (date.year(), date.month(), date.day())
        };
        Some((i64::from(y) * 12 + i64::from(m) - 1, d, days_in_month(system, y, m)))
    };
    let (first_month, first_day, last) = parts(start)?;
    let step = parts(serial(cell_at(1))?)?.0 - first_month;
    if step == 0 { return None; }
    let mut end_of_month = first_day == last;
    let mut fixed_day = (first_day < last).then_some(first_day);
    let mut longest_end = if end_of_month { first_day } else { 0 };
    for i in 1..length {
        let (month, day, last) = parts(serial(cell_at(i))?)?;
        if month != first_month + step * i64::from(i) { return None; }
        if day == last {
            longest_end = longest_end.max(day);
        } else {
            end_of_month = false;
            if *fixed_day.get_or_insert(day) != day { return None; }
        }
    }
    let day = if end_of_month { 31 } else { fixed_day? };
    if day < longest_end { return None; }
    Some(FillLane::Months(MonthSeries { system, first_month, step, day, time: start.fract() }))
}

// Each list is a closed cycle. Only explicit year labels carry into a new
// year. A bare "Q4" wraps to "Q1" without changing the text format.
const CYCLES: &[&[&str]] = &[
    &["日", "月", "火", "水", "木", "金", "土"],
    &["日曜", "月曜", "火曜", "水曜", "木曜", "金曜", "土曜"],
    &["日曜日", "月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日"],
    &["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    &["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
    &["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"],
    &["01月", "02月", "03月", "04月", "05月", "06月", "07月", "08月", "09月", "10月", "11月", "12月"],
    &["１月", "２月", "３月", "４月", "５月", "６月", "７月", "８月", "９月", "１０月", "１１月", "１２月"],
    &["０１月", "０２月", "０３月", "０４月", "０５月", "０６月", "０７月", "０８月", "０９月", "１０月", "１１月", "１２月"],
    &["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
    &["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
    &["Q1", "Q2", "Q3", "Q4"],
    &["Ｑ１", "Ｑ２", "Ｑ３", "Ｑ４"],
    &["第1四半期", "第2四半期", "第3四半期", "第4四半期"],
    &["第１四半期", "第２四半期", "第３四半期", "第４四半期"],
];

pub(super) struct LabelSeries {
    names: &'static [&'static str],
    year_separator: Option<&'static str>,
    start: i64,
    step: i64,
}

impl LabelSeries {
    pub(super) fn input(&self, offset: i64) -> Option<String> {
        let index = self.start + self.step * offset;
        let count = self.names.len() as i64;
        let label = self.names[index.rem_euclid(count) as usize];
        if let Some(separator) = self.year_separator {
            let year = index.div_euclid(count);
            if !(1..=9999).contains(&year) { return None; }
            Some(format!("{year:04}{separator}{label}"))
        } else {
            Some(label.to_owned())
        }
    }
}

fn label_parts(cell: &Cell) -> Option<(i64, Option<&'static str>, &str)> {
    if cell.value_type != 2 || cell.has_current_phonetic() || !cell.rich_text_runs.is_empty() {
        return None;
    }
    let text = cell.input.as_str();
    if let Some(digits) = text.get(..4).filter(|s| s.bytes().all(|b| b.is_ascii_digit())) {
        let year = digits.parse::<i64>().ok()?;
        if year == 0 { return None; }
        for sep in ["年度", "年", "-", " "] {
            if let Some(label) = text[4..].strip_prefix(sep) {
                if (sep == "年" && label.ends_with('月')) || label.ends_with("四半期")
                    || label.starts_with(['Q', 'Ｑ'])
                {
                    return Some((year, Some(sep), label));
                }
            }
        }
    }
    Some((0, None, text))
}

fn labels<'a>(length: u32, cell_at: impl Fn(u32) -> &'a Cell) -> Option<FillLane<'a>> {
    let (year, separator, first) = label_parts(cell_at(0))?;
    CYCLES.iter().find_map(|&names| {
        let count = names.len() as i64;
        let start = year * count + names.iter().position(|&name| name == first)? as i64;
        let mut step = 1;
        for i in 1..length {
            let (year, sep, text) = label_parts(cell_at(i))?;
            if sep != separator { return None; }
            let index = year * count + names.iter().position(|&name| name == text)? as i64;
            if i == 1 { step = index - start; }
            let expected = start + step * i64::from(i);
            if index != if sep.is_some() { expected } else { expected.rem_euclid(count) } {
                return None;
            }
        }
        Some(FillLane::Labels(LabelSeries { names, year_separator: separator, start, step }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::{Document, Content, Kind}, sheet_clipboard::CopyBuffer};

    #[test]
    fn month_end_and_clipped_days_survive_fills_in_both_epochs() {
        for system in [DateSystem::Excel1900, DateSystem::Excel1904] {
            let mut doc = Document::new(Kind::Spreadsheet);
            doc.date_system = system;
            let number = |year, month, day| system.serial(
                NaiveDate::from_ymd_opt(year, month, day).unwrap()).unwrap() + 0.5;
            let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
            for (column, first_day) in [(1,31), (2,30), (3,15)] {
                for (row, month, day) in [(4,1,first_day), (5,2,first_day.min(29))] {
                    let cell = sheets[0].ensure_cell(row, column);
                    cell.input = number(2024, month, day).to_string();
                    cell.style.number_format = "yyyy/mm/dd hh:mm".into();
                }
            }
            doc.recalculate();
            let buffer = CopyBuffer::copy(&doc, 0, (4,1,5,3)).unwrap();
            buffer.fill_into(&mut doc, 0, (6,1,18,3), false).unwrap();
            buffer.fill_into(&mut doc, 0, (3,1,3,3), false).unwrap();
            buffer.fill_into(&mut doc, 0, (19,1,19,3), true).unwrap();
            doc.recalculate();
            let Content::Sheets(sheets) = &doc.content else { unreachable!() };
            for (col, day) in [(1,31), (2,30), (3,15)] {
                for (row, expected) in [
                    (3, number(2023,12,day)),
                    (6, number(2024,3,day)),
                    (7, number(2024,4,day.min(30))),
                    (17, number(2025,2,day.min(28))),
                    (18, number(2025,3,day)),
                    (19, number(2024,1,day)),
                ] {
                    let cell = sheets[0].cell(row,col).unwrap();
                    assert_eq!(cell.number(), Some(expected), "row {row}, col {col}");
                    assert_eq!(cell.style.number_format, "yyyy/mm/dd hh:mm");
                }
            }
        }
    }

    #[test]
    fn single_dates_and_weekdays_fill_across_without_incrementing_plain_numbers() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        for (row, text) in [(1,"59"), (2,"59"), (3,"土曜日"), (4,"'金"), (5,"=1+2")] {
            sheets[0].ensure_cell(row, 3).input = text.into();
        }
        sheets[0].ensure_cell(1, 3).style.number_format = "yyyy/mm/dd".into();
        sheets[0].ensure_cell(5, 3).style.number_format = "yyyy/mm/dd".into();
        doc.recalculate();
        let buffer = CopyBuffer::copy(&doc, 0, (1,3,5,3)).unwrap();
        buffer.fill_into(&mut doc, 0, (1,4,5,5), false).unwrap();
        buffer.fill_into(&mut doc, 0, (1,2,5,2), false).unwrap();
        buffer.fill_into(&mut doc, 0, (1,6,5,6), true).unwrap();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        for (col, day, weekday) in [(2,"58","金曜日"),(4,"60","日曜日"),(5,"61","月曜日"),(6,"59","土曜日")] {
            for (row, value) in [(1,day), (2,"59"), (3,weekday), (4,"'金"), (5,"=1+2")] {
                assert_eq!(sheets[0].cell(row,col).unwrap().input, value);
            }
        }
    }
}

#[test]
fn period_headers_fill_forward_and_backward_without_changing_product_codes() {
    use crate::{model::{Document, Content, Kind}, sheet_clipboard::CopyBuffer};
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let cases = [
        ("11月","12月","10月","1月"),
        ("１２月","０１月","１１月","０２月"),
        ("2024年12月","2025年1月","2024年11月","2025年2月"),
        ("2024年度第3四半期","2024年度第4四半期","2024年度第2四半期","2025年度第1四半期"),
        ("2025-Q1","2024-Q4","2025-Q2","2024-Q3"),
        ("第４四半期","第１四半期","第３四半期","第２四半期"),
        ("Q2","Q4","Q4","Q2"),
        ("Oct","Dec","Aug","Feb"),
        ("November","December","October","January"),
        ("商品011","商品012","商品010","商品013"),
    ];
    for (i, (a,b,_,_)) in cases.iter().enumerate() {
        let row = i as u32 + 1;
        sheets[0].ensure_cell(row,2).input = a.to_string();
        sheets[0].ensure_cell(row,3).input = b.to_string();
    }
    doc.recalculate();
    let last = cases.len() as u32;
    let buffer = CopyBuffer::copy(&doc, 0, (1,2,last,3)).unwrap();
    for col in [1,4,5] {
        buffer.fill_into(&mut doc, 0, (1,col,last,col), col == 5).unwrap();
    }
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    for (i, (a,_,before,after)) in cases.iter().enumerate() {
        for (col, expected) in [(1,before),(4,after),(5,a)] {
            assert_eq!(&sheets[0].cell(i as u32+1,col).unwrap().input, expected, "{a}");
        }
    }
}
