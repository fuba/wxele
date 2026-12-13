use crate::model::*;

fn put(sheet: &mut Sheet, key: String, input: String, format: &str, heading: bool) {
    let mut cell = Cell {
        input,
        ..Default::default()
    };
    if !format.is_empty() {
        cell.style.number_format = format.into();
    }
    if heading {
        cell.style.bold = true;
        cell.style.fill = Some([210, 234, 229]);
    }
    sheet.cells.insert(key, cell);
}

use crate::date_format::{self, DateSystem};
use chrono::{Datelike, NaiveDate};

fn selected_date(cell: &Cell, system: DateSystem) -> Option<NaiveDate> {
    let serial =
        if date_format::is_calendar_format(&cell.style.number_format) && cell.number().is_some() {
            cell.number()?
        } else {
            let text = cell.value.trim();
            let (number, _) = date_format::imported_date(text, system)
                .or_else(|| date_format::imported_date(&format!("{text}-01"), system))
                .or_else(|| date_format::imported_date(&format!("{text}/01"), system))
                .or_else(|| date_format::imported_date(&format!("{text}1日"), system))?;
            number.parse().ok()?
        };
    date_format::serial_month(serial, system)?;
    let days = serial.floor() as i64;
    if system == DateSystem::Excel1900 && days == 60 {
        return NaiveDate::from_ymd_opt(1900, 2, 28);
    }
    system.civil_date(days)
}

pub fn for_selection(cell: Option<&Cell>, system: DateSystem) -> Document {
    let date = cell
        .and_then(|c| selected_date(c, system))
        .unwrap_or_else(|| chrono::Local::now().date_naive());
    build(date, false)
}

pub fn create() -> Document {
    build(NaiveDate::from_ymd_opt(2026, 4, 1).unwrap(), true)
}

fn build(date: NaiveDate, sample: bool) -> Document {
    let first = date.with_day(1).unwrap();
    let days = (28..=31)
        .rev()
        .find(|&d| first.with_day(d).is_some())
        .unwrap();
    let end = days + 1;
    let period = first.format("%Y年%m月").to_string();
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let detail = &mut sheets[0];
    detail.name = "明細".into();
    detail
        .widths
        .extend([(1, 135.), (2, 105.), (3, 105.), (4, 135.)]);
    detail.print.header = format!("{period}　日別売上明細");
    detail.print.range = format!("A1:D{end}");
    detail.print.repeat_rows = "1:1".into();
    detail.print.row_breaks = vec![16];
    for (key, title) in [
        ("A1", "日付"),
        ("B1", "数量"),
        ("C1", "単価"),
        ("D1", "金額"),
    ] {
        put(detail, key.into(), title.into(), "", true);
    }
    for row in 2..=end {
        put(
            detail,
            format!("A{row}"),
            date_format::excel1900_serial(first.with_day(row - 1).unwrap())
                .unwrap()
                .to_string(),
            "yyyy/mm/dd",
            false,
        );
        put(
            detail,
            format!("B{row}"),
            if sample { "1" } else { "" }.into(),
            "0",
            false,
        );
        put(
            detail,
            format!("C{row}"),
            if sample { "1000" } else { "" }.into(),
            "#,##0",
            false,
        );
        put(
            detail,
            format!("D{row}"),
            format!("=B{row}*C{row}"),
            "#,##0",
            false,
        );
    }
    let mut report = Sheet::new("月報");
    report.widths.extend([(1, 180.), (2, 160.), (3, 160.)]);
    report.print.header = format!("{period}　月次売上報告");
    report.print.range = "A1:C21".into();
    for (key, title) in [
        ("A1", "期間"),
        ("B1", "売上金額"),
        ("C1", "販売数量"),
        ("A5", "月合計"),
    ] {
        put(&mut report, key.into(), title.into(), "", true);
    }
    for (row, label, first, last) in [
        (2, "上旬", 2, 11),
        (3, "中旬", 12, 21),
        (4, "下旬", 22, end),
    ] {
        put(&mut report, format!("A{row}"), label.into(), "", false);
        for (col, src) in [("B", "D"), ("C", "B")] {
            put(
                &mut report,
                format!("{col}{row}"),
                format!("=SUM('明細'!{src}{first}:{src}{last})"),
                "#,##0",
                false,
            );
        }
    }
    for col in ["B", "C"] {
        put(
            &mut report,
            format!("{col}5"),
            format!("=SUM({col}2:{col}4)"),
            "#,##0",
            true,
        );
    }
    let mut chart = Chart::new("旬別売上（円）", "棒", "A2:B4");
    chart.anchor = Some(DrawingAnchor::OneCell {
        from: AnchorPoint {
            row: 7,
            column: 1,
            x_offset: 0.,
            y_offset: 0.,
        },
        width: 480.,
        height: 245.,
    });
    report.charts.push(chart);
    sheets.push(report);
    book.recalculate();
    book.title = format!("売上月報 {period}");
    book.dirty = true;
    book
}

#[test]
fn new_report_recalculates_from_daily_entries() {
    let mut book = create();
    assert!(book.path.is_none() && book.dirty);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    sheets[0].cells.get_mut("B31").unwrap().input = "5".into();
    book.recalculate();
    let Content::Sheets(sheets) = &book.content else {
        unreachable!()
    };
    assert_eq!(sheets[1].cells["B4"].value, "14000");
    assert_eq!(sheets[1].cells["B5"].value, "34000");
    assert_eq!(sheets[1].cells["C5"].value, "34");
}

#[test]
fn monthly_boundaries_and_last_day_sales() {
    for (text, days) in [
        ("2024-02", 29),
        ("2025/02", 28),
        ("2026年12月", 31),
        ("令和8年4月3日", 30),
        ("2100-02", 28),
    ] {
        let cell = Cell {
            value: text.into(),
            ..Default::default()
        };
        let date = selected_date(&cell, DateSystem::Excel1900).unwrap();
        let mut book = build(date, false);
        let Content::Sheets(sheets) = &mut book.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.range, format!("A1:D{}", days + 1));
        assert!(sheets[0].cell(days + 2, 1).is_none());
        assert!(sheets[0].cells["B2"].input.is_empty());
        assert_eq!(
            sheets[0].cell(days + 1, 1).unwrap().display,
            date.with_day(days).unwrap().format("%Y/%m/%d").to_string()
        );
        sheets[0]
            .cells
            .get_mut(&format!("B{}", days + 1))
            .unwrap()
            .input = "2".into();
        sheets[0]
            .cells
            .get_mut(&format!("C{}", days + 1))
            .unwrap()
            .input = "750".into();
        book.recalculate();
        let Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cells["B4"].value, "1500");
        assert_eq!(sheets[1].cells["B5"].value, "1500");
        assert_eq!(sheets[1].cells["C5"].value, "2");
    }
}
