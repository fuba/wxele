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
    // Leave a single empty frame between the quotation details and the
    // issuer so a transparent seal can be fitted without covering either.
    for range in [
        "C4:D6", "A1:D1", "E1:F1", "A3:D3", "E3:F3", "A4:B4", "E4:F4", "A5:B5", "E5:F5", "A6:B6", "E6:F6",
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
    assert_eq!(s.merged_area_at(4, 3), Some((4, 3, 6, 4)));
    for row in 4..=6 {
        assert_eq!(s.merged_area_at(row, 1), Some((row, 1, row, 2)));
        assert_eq!(s.merged_area_at(row, 5), Some((row, 5, row, 6)));
        assert!(s.cell(row, 3).is_none_or(|c| c.input.is_empty()));
    }
    assert!(s.cells["F14"].style.borders.bottom.is_some());
    let pages = layout::print_pages_for(
        &doc,
        &mut layout::TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    // One opaque band across all six headings, without fractional cell seams.
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        layout::Draw::Rect { color, w, h, .. } if *color == INK && *w > 480. && *h > 20.
    )));
    assert!((pages[0].width - 595.).abs() < 1. && (pages[0].height - 842.).abs() < 1.);
}

fn form_area(sheet: &Sheet) -> Option<crate::model::PrintArea> {
    let area @ (1, 1, end, 6) = crate::model::range(&sheet.print.range)? else { return None };
    if end < 20
        || !matches!(sheet.cell(1, 1)?.display.as_str(), "御 見 積 書" | "御 請 求 書")
        || sheet.cell(12, 2)?.display != "品名・内容"
        || sheet.cell(end - 6, 4)?.display != "小計"
        || sheet.cell(end - 4, 4)?.display != "合計（税込）"
    {
        return None;
    }
    Some(area)
}

fn form_pages(sheet: &Sheet) -> Option<crate::model::PrintSettings> {
    use crate::layout::measure_sheet_range;
    let area = form_area(sheet)?;
    let mut print = sheet.print.clone();
    print.fit_width = true;
    print.fit_pages = Some([1, 1]);
    print.repeat_rows.clear();
    print.row_breaks.clear();
    let (_, single) = measure_sheet_range(sheet, &print, area).ok()?;
    if single >= 0.85 { return Some(print); }

    print.fit_pages = Some([1, 0]);
    print.repeat_rows = "12:12".into();
    let (_, width_scale) = measure_sheet_range(sheet, &print, area).ok()?;
    // Manual page breaks require percentage mode. Leave room for rounding
    // column widths during XLS and XLSX serialization.
    print.scale = (width_scale * 100. - 1.).round().clamp(10., 100.) / 100.;
    print.fit_width = false;
    print.fit_pages = None;
    let (pages, _) = measure_sheet_range(sheet, &print, area).ok()?;
    let last_details = area.2 - 8;
    if pages.last()?.0 > last_details {
        print.row_breaks.push(last_details - 1);
        let (revised, _) = measure_sheet_range(sheet, &print, area).ok()?;
        if revised.last()?.0 > last_details { print.row_breaks.clear(); }
    }
    Some(print)
}

fn subtotal_row(sheet: &Sheet) -> Option<u32> {
    let mut totals = sheet.cells.iter().filter_map(|(addr, cell)| {
        if cell.display != "小計" { return None; }
        let (row, col) = crate::model::parse_address(addr)?;
        (row >= 14 && col == 4
            && sheet.cell(row + 1, 4).is_some_and(|v| v.display == "消費税")
            && sheet.cell(row + 2, 4).is_some_and(|v| v.display == "合計（税込）"))
            .then_some(row)
    });
    let first = totals.next()?;
    totals.next().is_none().then_some(first)
}

fn renumber_details(old: &Sheet, new: &mut Sheet, at: u32) -> bool {
    if at < 13
        || !matches!(old.cell(1, 1).map(|c| c.display.as_str()), Some("御 見 積 書" | "御 請 求 書"))
        || !["No.", "品名・内容", "数量", "単位", "単価", "金額"].iter().enumerate()
            .all(|(i, label)| old.cell(12, i as u32 + 1).is_some_and(|c| c.display == *label))
    {
        return false;
    }
    let (Some(before), Some(after)) = (subtotal_row(old), subtotal_row(new)) else {
        return false;
    };
    // Do not renumber custom identifiers, blank numbers or formula-based IDs.
    if before == after || at > before.min(after)
        || !(13..before).all(|r| old.cell(r, 1).is_some_and(|c| {
            c.input == (r - 12).to_string() && c.display == c.input
        }))
    {
        return false;
    }
    let mut changed = false;
    for row in at..after {
        let cell = new.ensure_cell(row, 1);
        let number = (row - 12).to_string();
        if cell.input != number {
            cell.set_input(number);
            changed = true;
        }
    }
    changed
}

pub(super) fn resize_details(before: &Document, after: &mut Document, index: usize, at: u32) {
    let (Content::Sheets(old), Content::Sheets(new)) = (&before.content, &mut after.content)
        else { return };
    if renumber_details(&old[index], &mut new[index], at) {
        after.recalculate();
    }
    paginate_resized_details(before, after, index);
}

pub(super) fn resize_pasted_details(
    before: &Document,
    after: &mut Document,
    index: usize,
    (top, left, bottom, _): crate::model::PrintArea,
    local_copy: Option<&crate::sheet_clipboard::CopyBuffer>,
) {
    let (Content::Sheets(old), Content::Sheets(new)) = (&before.content, &after.content)
        else { return };
    let source = &old[index];
    let Some(subtotal) = subtotal_row(source) else { return };
    if !(13..=subtotal).contains(&top) { return; }
    // Renumber only template numbers copied from this form. Preserve pasted
    // identifiers from other sheets, user-entered codes and formula-based IDs.
    let copied_numbers = local_copy.is_some_and(|copy| {
        copy.sheet_name == source.name && copy.area.1 == 1 && copy.area.0 >= 13
            && copy.area.2 < subtotal
            && (top..=bottom).all(|row| {
                new[index].cell(row, 1).is_some_and(|cell| {
                    cell.input == (copy.area.0 + (row - top) - 12).to_string()
                })
            })
    });
    if left > 1 || copied_numbers {
        resize_details(before, after, index, top);
    } else {
        paginate_resized_details(before, after, index);
    }
}

fn paginate_resized_details(before: &Document, after: &mut Document, index: usize) {
    let (Content::Sheets(old), Content::Sheets(new)) = (&before.content, &mut after.content)
        else { return };
    let sheet = &old[index];
    let p = &sheet.print;
    if p.paper != "A4" || p.landscape || p.custom_paper.is_some()
        || !p.repeat_columns.is_empty() || p.print_title_formula.is_some()
        || !p.partial_row_breaks.is_empty() || !p.partial_column_breaks.is_empty()
        || !p.column_breaks.is_empty() || form_area(sheet).is_none()
    {
        return;
    }
    let standard = p.fit_width && p.fit_pages == Some([1, 1])
        && p.repeat_rows.is_empty() && p.row_breaks.is_empty();
    if !standard && form_pages(sheet).as_ref() != Some(p) { return; }
    if let Some(print) = form_pages(&new[index]) {
        new[index].print = print;
    }
}

// Freeze calculated inputs without bringing formulas, workbook links or
// formula-looking strings into the invoice. The invoice owns its totals.
fn invoice_input(source: &crate::model::Cell, row: u32, col: u32) -> crate::Result<String> {
    let invalid = || format!(
        "見積書の {} の計算結果を確認してください。請求書は作成していません",
        crate::model::address(row, col)
    );
    if source.value_type == 16 {
        return Err(invalid());
    }
    let literal = |text: &str| {
        if text.is_empty() {
            String::new()
        } else if crate::model::Cell::needs_text_prefix(text) {
            format!("'{text}")
        } else {
            text.to_owned()
        }
    };
    // Preserve leading zeros and prefixes in formatted item identifiers.
    if col == 1 && row >= 13 && source.value_type == 1 && source.display != source.value {
        return Ok(literal(&source.display));
    }
    if !source.input.starts_with('=') {
        return Ok(source.input.clone());
    }
    match source.value_type {
        1 if source.value.parse::<f64>().is_ok_and(f64::is_finite) => Ok(source.value.clone()),
        2 => Ok(literal(&source.value)),
        4 if matches!(source.value.as_str(), "TRUE" | "FALSE") => Ok(source.value.clone()),
        _ => Err(invalid()),
    }
}

fn copy_reading(source: &crate::model::Cell, target: &mut crate::model::Cell) {
    if source.has_current_phonetic() && source.input == target.input {
        target.original_input = Some(target.input.clone());
        target.phonetic_text.clone_from(&source.phonetic_text);
        target.phonetic_runs.clone_from(&source.phonetic_runs);
        target.phonetic_font.clone_from(&source.phonetic_font);
        target.phonetic_alignment = source.phonetic_alignment;
        target.phonetic_type = source.phonetic_type;
        target.show_phonetic = source.show_phonetic;
        target.phonetic_visibility = source.phonetic_visibility;
        target.phonetic_edited = true;
    }
}

#[cfg(test)]
pub(super) fn invoice(source: &Document, index: usize) -> crate::Result<Document> {
    invoice_with_engine(source, index, &mut crate::layout::TextEngine::default())
}

pub(super) fn invoice_with_engine(
    source: &Document,
    index: usize,
    engine: &mut crate::layout::TextEngine,
) -> crate::Result<Document> {
    let original = match &source.content {
        Content::Sheets(ss) => ss
            .get(index)
            .filter(|s| s.cell(1, 1).is_some_and(|c| c.display == "御 見 積 書")),
        _ => None,
    };
    let mut doc = create();
    doc.title = "請求書".into();
    let Content::Sheets(ss) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut ss[0];
    sheet.name = doc.title.clone();
    for (r, c, label) in [
        (1, 1, "御 請 求 書"),
        (1, 5, "請求番号　未入力"),
        (3, 5, "発行日　未入力"),
        (4, 1, "下記の通りご請求申し上げます。"),
        (6, 1, "取引日　未入力"),
        (7, 1, "お支払期限　未入力"),
        (9, 1, "ご請求金額（税込）"),
        (27, 1, "お振込先"),
        (28, 1, "銀行・支店・口座番号　未入力"),
        (29, 1, "口座名義　未入力"),
    ] {
        sheet.ensure_cell(r, c).set_input(label.into());
    }
    let mismatch = "見積書の明細または金額が標準のひな型と異なります。別のブックから請求書を新規作成してください";
    if let Some(s) = original {
        for c in 1..=6 {
            if s.cell(12, c).map(|v| &v.display) != sheet.cell(12, c).map(|v| &v.display) {
                return Err(mismatch.into());
            }
        }
    }
    let subtotal = match original {
        Some(source) => subtotal_row(source).ok_or(mismatch)?,
        None => 23,
    };
    if subtotal != 23 {
        use crate::sheet_edit::{self, Action, Axis};
        let (action, at) = if subtotal > 23 {
            (Action::InsertFormulas, 23)
        } else {
            (Action::Delete, subtotal)
        };
        sheet_edit::apply(&mut doc, 0, Axis::Row, action, at, subtotal.abs_diff(23))?;
    }
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let sheet = &mut ss[0];
    for row in 23..subtotal {
        sheet.ensure_cell(row, 1).set_input((row - 12).to_string());
    }
    for (r, c) in [(3, 1), (5, 1), (4, 5), (5, 5), (6, 5), (7, 5), (subtotal + 1, 3)]
        .into_iter()
        .chain((13..subtotal).flat_map(|r| (1..=5).map(move |c| (r, c))))
    {
        if original.is_none() && (r == subtotal + 1 || (r >= 13 && c == 1)) {
            continue;
        }
        let target = sheet.ensure_cell(r, c);
        if let Some(cell) = original.and_then(|s| s.cell(r, c)) {
            target.set_input(invoice_input(cell, r, c)?);
            copy_reading(cell, target);
        } else {
            target.set_input(String::new());
        }
    }
    doc.recalculate();
    if let Some(s) = original {
        let Content::Sheets(ss) = &doc.content else {
            unreachable!()
        };
        let quoted = s.cell(9, 3).and_then(|cell| cell.number());
        let billed = ss[0].cell(9, 3).and_then(|cell| cell.number());
        if quoted.is_none() || quoted != billed {
            return Err(mismatch.into());
        }
        for r in 13..=subtotal + 2 {
            let val = |sheet: &Sheet| {
                sheet
                    .cell(r, 6)
                    .map(|c| c.value.clone())
                    .unwrap_or_default()
            };
            if s.cell(r, 6).is_some_and(|cell| cell.value_type == 16)
                || ss[0].cell(r, 6).is_some_and(|cell| cell.value_type == 16)
                || val(s) != val(&ss[0])
            {
                return Err(mismatch.into());
            }
        }
    }
    if let Content::Sheets(ss) = &mut doc.content {
        let sheet = &mut ss[0];
        let mut resized = false;
        // Measure the final invoice fonts and merged widths after calculation.
        for (r, c, end) in [(3, 1, 5), (5, 1, 3), (4, 5, 7), (5, 5, 7), (6, 5, 7), (7, 5, 7)]
            .into_iter()
            .chain((13..subtotal).flat_map(|r| [2, 4].map(|c| (r, c, c + 1))))
        {
            let width = sheet.column_span_width(c, end);
            let height = sheet.row_height(r);
            let cell = sheet.ensure_cell(r, c);
            if cell.display.is_empty() {
                continue;
            }
            cell.style.wrap = true;
            cell.style.shrink_to_fit = false;
            let needed = crate::cells::required_height(cell, engine, width).ceil();
            if needed > 409.5 {
                let column = (b'A' + c as u8 - 1) as char;
                return Err(format!("請求書の{column}{r}が行の高さの上限を超えます。内容を分けてください。"));
            }
            if needed > height {
                sheet.heights.insert(r, needed);
                resized = true;
            }
        }
        if (resized || subtotal > 23) && let Some(print) = form_pages(sheet) {
            sheet.print = print;
        }
    }
    Ok(doc)
}

#[test]
fn invoice_copies_only_estimate_inputs_and_checks_prices() {
    let mut src = create();
    let Content::Sheets(ss) = &mut src.content else {
        unreachable!()
    };
    ss[0].ensure_cell(14, 3).input = "6".into();
    src.recalculate();
    let bill = invoice(&src, 0).unwrap();
    assert!(bill.path.is_none() && bill.dirty);
    let Content::Sheets(ss) = &bill.content else {
        unreachable!()
    };
    assert_eq!(ss[0].cells["C9"].value, "176000");
    assert_eq!(ss[0].cells["A7"].display, "お支払期限　未入力");
    let Content::Sheets(ss) = &mut src.content else {
        unreachable!()
    };
    ss[0].ensure_cell(14, 6).input = "100".into();
    src.recalculate();
    assert!(invoice(&src, 0).is_err());
}

#[test]
fn invoice_freezes_formula_inputs_preserves_readings_and_recalculates_amounts() {
    let mut src = create();
    let Content::Sheets(ss) = &mut src.content else { unreachable!() };
    let s = &mut ss[0];
    s.ensure_cell(13, 1).style.number_format = "0000".into();
    s.ensure_cell(14, 1).set_input("項目-A".into());
    s.ensure_cell(14, 3).set_input("=2+4".into());
    s.ensure_cell(14, 5).set_input("=30000/2".into());
    s.ensure_cell(24, 3).set_input("=10/100".into());
    s.ensure_cell(15, 2).set_input(r#"="=A1""#.into());
    let name = s.ensure_cell(13, 2);
    name.set_input("東京".into());
    name.original_input = Some(name.input.clone());
    name.phonetic_text = Some("とうきょう".into());
    name.show_phonetic = true;
    name.phonetic_visibility = Some(true);
    src.recalculate();
    let bill = invoice(&src, 0).unwrap();
    let mut saved = crate::formats::xlsx::read(crate::formats::xlsx::write(&bill).unwrap()).unwrap();
    saved.recalculate();
    let Content::Sheets(ss) = &mut saved.content else { unreachable!() };
    let s = &mut ss[0];
    assert_eq!(s.cells["A13"].display, "0001");
    assert_eq!(s.cells["A14"].display, "項目-A");
    assert!(s.cells["B13"].shows_current_phonetic());
    assert_eq!(s.cells["B13"].phonetic_text.as_deref(), Some("とうきょう"));
    assert_eq!(s.cells["B15"].value_type, 2);
    assert_eq!(s.cells["B15"].display, "=A1");
    assert_eq!(s.cells["C14"].input, "6");
    assert_eq!(s.cells["E14"].input, "15000");
    assert_eq!(s.cells["C24"].input, "0.1");
    assert_eq!(s.cells["C9"].number(), Some(176000.));
    s.ensure_cell(14, 3).set_input("4".into());
    saved.recalculate();
    let Content::Sheets(ss) = &saved.content else { unreachable!() };
    assert_eq!(ss[0].cells["C9"].number(), Some(143000.));
}

#[test]
fn invoice_wraps_long_items_and_repeats_headings_after_reopen() {
    let mut src = create();
    let Content::Sheets(ss) = &mut src.content else { unreachable!() };
    let item = "東京営業所向け設備の点検および交換作業".repeat(4);
    for row in 13..=21 {
        ss[0].ensure_cell(row, 2).set_input(item.clone());
    }
    ss[0].ensure_cell(5, 1).set_input("件名　保守契約\n第一期\n追加作業".into());
    src.recalculate();
    let bill = invoice(&src, 0).unwrap();
    let saved = crate::formats::xlsx::read(crate::formats::xlsx::write(&bill).unwrap()).unwrap();
    let Content::Sheets(ss) = saved.content else { unreachable!() };
    let sheet = &ss[0];
    let cell = sheet.cell(13, 2).unwrap();
    assert_eq!(cell.input, item);
    assert!(cell.style.wrap && !cell.style.shrink_to_fit);
    assert!(sheet.row_height(13) > 27.);
    assert!(sheet.row_height(5) > 22.);
    assert_eq!(sheet.row_height(22), 27.);
    assert_eq!(sheet.print.repeat_rows, "12:12");
}

#[test]
fn invoice_rejects_calculation_errors_even_when_the_line_amount_is_blank() {
    let mut src = create();
    let Content::Sheets(ss) = &mut src.content else { unreachable!() };
    ss[0].ensure_cell(16, 3).set_input("=1/0".into());
    src.recalculate();
    assert!(invoice(&src, 0).err().unwrap().contains("C16"));
}
