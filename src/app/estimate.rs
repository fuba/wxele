use crate::model::{CellBorder, Content, Document, Kind, Sheet};

const INK: [u8; 3] = [24, 54, 76];
const TEAL: [u8; 3] = [0, 109, 105];
const PALE: [u8; 3] = [225, 244, 241];
const WHITE: [u8; 3] = [255; 3];

fn put(sheet: &mut Sheet, row: u32, col: u32, value: &str, size: f32, bold: bool, align: &str) {
    let cell = sheet.ensure_cell(row, col);
    cell.input = value.into();
    cell.style.size = size;
    cell.style.bold = bold;
    cell.style.color = INK;
    cell.style.horizontal = align.into();
    cell.style.vertical = "center".into();
    cell.style.shrink_to_fit = true;
}

pub(super) fn create() -> Document {
    let mut doc = Document::new(Kind::Spreadsheet);
    doc.title = "見積書".into();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let s = &mut sheets[0];
    s.name = "見積書".into();
    s.show_gridlines = false;
    s.print.paper = "A4".into();
    s.print.range = "A1:F29".into();
    s.print.grid = false;
    s.print.center_horizontal = true;
    s.print.fit_width = true;
    s.print.fit_pages = Some([1, 1]);
    for (col, width) in [35., 189., 49., 48., 91., 105.].into_iter().enumerate() {
        s.widths.insert(col as u32 + 1, width);
    }
    for row in 1..=29 {
        s.heights.insert(
            row,
            match row {
                1 => 45.,
                2 | 8 | 11 | 26 => 12.,
                3 | 9 | 25 => 34.,
                12..=22 => 27.,
                _ => 22.,
            },
        );
    }
    for range in [
        "A1:D1", "E1:F1", "A3:D3", "E3:F3", "A4:D4", "E4:F4", "A5:D5", "E5:F5", "A6:D6", "E6:F6",
        "A7:D7", "E7:F7", "A9:B9", "C9:F9", "A10:F10", "A23:C23", "D23:E23", "A24:B24", "D24:E24",
        "A25:C25", "D25:E25", "A27:F27", "A28:F28", "A29:F29",
    ] {
        s.merges.push(range.into());
    }
    for (row, col, value, size, bold, align) in [
        (1, 1, "御 見 積 書", 23., true, "left"),
        (1, 5, "No.  2026-001", 12., true, "right"),
        (3, 1, "株式会社みなと商事　御中", 16., true, "left"),
        (3, 5, "発行日　2026年12月1日", 10., false, "right"),
        (
            4,
            1,
            "下記の通りお見積もり申し上げます。",
            10.,
            false,
            "left",
        ),
        (4, 5, "青葉デザイン株式会社", 12., true, "right"),
        (5, 1, "件名　　店舗案内パンフレット制作", 11., true, "left"),
        (5, 5, "東京都見本区青葉町 1-2-3", 10., false, "right"),
        (6, 1, "納期　　ご発注から 3 週間", 10., false, "left"),
        (6, 5, "担当　山田 花子", 10., false, "right"),
        (7, 1, "有効期限　　発行日より 30 日間", 10., false, "left"),
        (7, 5, "info@example.com", 10., false, "right"),
        (9, 1, "お見積金額（税込）", 13., true, "center"),
        (9, 3, "=F25", 20., true, "center"),
        (10, 1, "単位　円", 9., false, "right"),
        (23, 4, "小計", 11., false, "center"),
        (23, 6, "=SUM(F13:F22)", 11., false, "right"),
        (24, 1, "適用税率", 10., false, "right"),
        (24, 3, "0.1", 11., true, "center"),
        (24, 4, "消費税", 11., false, "center"),
        (24, 6, "=ROUND(F23*C24,0)", 11., false, "right"),
        (25, 4, "合計（税込）", 12., true, "center"),
        (25, 6, "=F23+F24", 13., true, "right"),
        (27, 1, "備考", 11., true, "left"),
        (
            28,
            1,
            "お支払い条件　納品月末締め、翌月末日払い",
            10.,
            false,
            "left",
        ),
        (
            29,
            1,
            "仕様の変更や追加作業が発生する場合は、別途お見積もりいたします。",
            10.,
            false,
            "left",
        ),
    ] {
        put(s, row, col, value, size, bold, align);
    }
    for (i, label) in ["No.", "品名・内容", "数量", "単位", "単価", "金額"]
        .into_iter()
        .enumerate()
    {
        put(s, 12, i as u32 + 1, label, 11., true, "center");
    }
    for r in 13..=22 {
        let (name, qty, unit, price) = match r {
            13 => ("企画・構成", "1", "式", "30000"),
            14 => ("デザイン制作", "4", "頁", "15000"),
            15 => ("印刷・製本", "500", "部", "80"),
            _ => ("", "", "", ""),
        };
        put(s, r, 1, &(r - 12).to_string(), 10., false, "center");
        put(s, r, 2, name, 11., false, "left");
        put(s, r, 3, qty, 11., false, "center");
        put(s, r, 4, unit, 10., false, "center");
        put(s, r, 5, price, 11., false, "right");
        put(
            s,
            r,
            6,
            &format!("=IF(COUNT(C{r},E{r})=2,ROUND(C{r}*E{r},0),\"\")"),
            11.,
            true,
            "right",
        );
        for c in 1..=6 {
            let style = &mut s.ensure_cell(r, c).style;
            if r % 2 == 0 {
                style.fill = Some([241, 246, 249]);
            }
            style.borders.bottom = Some(CellBorder {
                style: "thin".into(),
                color: [202, 216, 225],
            });
            if c >= 5 {
                style.number_format = "#,##0".into();
            }
        }
    }
    for (r, first, last, bg) in [
        (9, 1, 2, TEAL),
        (9, 3, 6, PALE),
        (12, 1, 6, INK),
        (25, 4, 6, TEAL),
    ] {
        for c in first..=last {
            let style = &mut s.ensure_cell(r, c).style;
            style.fill = Some(bg);
            style.color = if bg == PALE { INK } else { WHITE };
        }
    }
    for c in 1..=6 {
        for r in [1, 27] {
            s.ensure_cell(r, c).style.borders.bottom = Some(CellBorder {
                style: "medium".into(),
                color: TEAL,
            });
        }
    }
    for r in 23..=25 {
        s.ensure_cell(r, 6).style.number_format = "#,##0".into();
    }
    s.ensure_cell(9, 3).style.number_format = "\"¥\"#,##0".into();
    s.ensure_cell(24, 3).style.number_format = "0%".into();
    s.ensure_cell(24, 3).style.fill = Some(PALE);
    doc.recalculate();
    doc.dirty = true;
    doc
}

#[test]
fn estimate_reprices_and_round_trips_on_one_a4_page() {
    use crate::{formats, layout};
    let mut doc = create();
    assert!(doc.path.is_none() && doc.dirty);
    let Content::Sheets(ss) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(ss[0].cells["F25"].value, "143000");
    ss[0].ensure_cell(14, 3).input = "6".into();
    ss[0].ensure_cell(14, 5).input = "12000".into();
    doc.recalculate();
    let path = std::env::temp_dir().join(format!("{}.xlsx", crate::model::new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let doc = reopened.unwrap();
    let Content::Sheets(ss) = &doc.content else {
        unreachable!()
    };
    let s = &ss[0];
    assert_eq!(s.cells["F14"].value, "72000");
    assert_eq!(s.cells["F24"].value, "14200");
    assert_eq!(s.cells["C9"].value, "156200");
    assert!(s.merges.iter().any(|m| m == "C9:F9"));
    assert!(s.cells["F14"].style.borders.bottom.is_some());
    let pages = layout::print_pages_for(
        &doc,
        &mut layout::TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    assert!((pages[0].width - 595.).abs() < 1. && (pages[0].height - 842.).abs() < 1.);
}
