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

pub fn create() -> Document {
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    let detail = &mut sheets[0];
    detail.name = "明細".into();
    detail
        .widths
        .extend([(1, 135.), (2, 105.), (3, 105.), (4, 135.)]);
    detail.print.header = "日別売上明細".into();
    detail.print.range = "A1:D31".into();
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
    // Excel 1900 date system, starting 2026-04-01.
    for row in 2..=31 {
        put(
            detail,
            format!("A{row}"),
            (46113 + row - 2).to_string(),
            "yyyy/mm/dd",
            false,
        );
        put(detail, format!("B{row}"), "1".into(), "0", false);
        put(detail, format!("C{row}"), "1000".into(), "#,##0", false);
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
    report.print.header = "月次売上報告".into();
    report.print.range = "A1:C21".into();
    for (key, title) in [
        ("A1", "期間"),
        ("B1", "売上金額"),
        ("C1", "販売数量"),
        ("A5", "月合計"),
    ] {
        put(&mut report, key.into(), title.into(), "", true);
    }
    for (row, label, first, last) in [(2, "上旬", 2, 11), (3, "中旬", 12, 21), (4, "下旬", 22, 31)]
    {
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
    book.title = "売上月報".into();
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
