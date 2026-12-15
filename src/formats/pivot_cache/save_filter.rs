use super::*;
use crate::formats::xlsx;

pub(crate) enum Criterion {
    Values(Vec<String>),
    Months(Vec<String>),
    Comparison(&'static str, String),
}

fn add_column(filter: &mut Element, id: u32, criterion: Criterion) -> Result<()> {
    let mut column = filter.new_child("filterColumn").with("colId", &id.to_string());
    let mut list = column.new_child("filters");
    match criterion {
        Criterion::Values(values) => {
            for value in values {
                if value.is_empty() {
                    list.set("blank", "1");
                } else {
                    list.push(list.new_child("filter").with("val", &xlsx::encode_xstring_attribute(&value)));
                }
            }
        }
        Criterion::Months(values) => {
            for value in values {
                let (year, month) = value.split_once('-').ok_or("年月の指定を確認してください")?;
                list.push(list.new_child("dateGroupItem").with("dateTimeGrouping", "month")
                    .with("year", year).with("month", month));
            }
        }
        Criterion::Comparison(operator, value) => {
            list = column.new_child("customFilters");
            list.push(list.new_child("customFilter").with("operator", operator)
                .with("val", &xlsx::encode_xstring_attribute(&value)));
        }
    }
    column.push(list);
    filter.push(column);
    Ok(())
}

// Clearing a filter in Excel can leave a column with only dropdown metadata.
// Reuse it so that colId remains unique and the button settings survive.
pub(crate) fn install_columns(target: &mut Element, filter: &Element) -> Result<()> {
    for column in filter.elements() {
        let id = column.attr("colId").and_then(|id| id.parse::<u32>().ok())
            .ok_or("絞り込み列が不正です")?;
        let existing = target.elements_mut().find(|e| e.local() == "filterColumn"
            && e.attr("colId").and_then(|s| s.parse::<u32>().ok()) == Some(id));
        if let Some(existing) = existing {
            if existing.elements().next().is_some() {
                return Err("既存の絞り込み条件を上書きできません".into());
            }
            for condition in column.elements() {
                existing.push(condition.clone().with("xmlns", xlsx::NS));
            }
        } else {
            target.push(column.clone().with("xmlns", xlsx::NS));
        }
    }
    Ok(())
}

// Apply to a private snapshot. The caller installs it only after the Excel
// predicates reproduce the visible records and the subtotal mask agrees.
pub(crate) fn apply(
    doc: &mut Document,
    index: usize,
    active_row: u32,
    criteria: std::collections::BTreeMap<u32, Criterion>,
    visible: &std::collections::BTreeSet<u32>,
) -> Result<usize> {
    if doc.read_only || doc.path.as_ref().is_some_and(|path| {
        !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
    }) {
        return Err("編集可能な XLSX ブックで条件を保存してください".into());
    }
    let limits = doc.sheet_cell_limits();
    let Content::Sheets(sheets) = &doc.content else { return Err("シートがありません".into()) };
    let sheet = &sheets[index];
    let first = *criteria.keys().next().ok_or("絞り込み条件がありません")?;
    let last = *criteria.keys().next_back().unwrap();
    if sheet.cells_protected() && !sheet.allow_auto_filter {
        return Err("シート保護のため絞り込み条件を保存できません".into());
    }
    if sheet.clear_saved_filter {
        return Err("解除した条件を一度上書き保存してから指定してください".into());
    }
    if sheet.worksheet_filter_active || sheet.pending_table_filter {
        return Err("先に保存済みの絞り込みを解除してください".into());
    }
    let (root, tables) = match (doc.package.as_deref(), sheet.source_part.as_deref()) {
        (Some(package), Some(part)) => (
            package.get(part)?,
            worksheet_tables(package, part, &doc.pivot_record_edits)?,
        ),
        (_, None) => (Element::new("worksheet"), Vec::new()),
        _ => return Err("元のシートを復元できません".into()),
    };
    let mut candidates = Vec::new();
    let mut other_tables = Vec::new();
    for (path, xml) in tables {
        let area = xml.attr("ref").and_then(crate::model::range).ok_or("テーブル範囲が不明です")?;
        if area.1 <= first && last <= area.3 {
            candidates.push((area, path, xml));
        } else {
            other_tables.push(area);
        }
    }
    let worksheet_area = root.child_ns("autoFilter", xlsx::NS)
        .and_then(|node| node.attr("ref")).and_then(crate::model::range);
    let in_worksheet = worksheet_area.is_some_and(|(top, left, bottom, right)| {
        left <= first && last <= right && (top..=bottom).contains(&active_row)
    });
    let mut table = None;
    let multiple = candidates.len() > 1 || worksheet_area.is_some();
    for (area, path, xml) in candidates {
        if !multiple || (area.0..=area.2).contains(&active_row) {
            if in_worksheet || table.is_some() || xml.child_ns("autoFilter", xlsx::NS).is_none() {
                return Err("テーブルの絞り込み範囲を確認してください".into());
            }
            table = Some((path, xml));
        } else {
            other_tables.push(area);
        }
    }
    if multiple && table.is_none() && !in_worksheet && !other_tables.is_empty()
        && other_tables.iter().any(|&(_, l, _, r)| l <= first && last <= r)
    {
        return Err("絞り込む表の中のセルを選択してください".into());
    }
    let host = table.as_ref().map_or(&root, |(_, xml)| xml);
    let existing = host.child_ns("autoFilter", xlsx::NS);
    let (top, left, bottom, right) = if let Some(filter) = existing {
        if filter.elements().any(|e| e.local() != "filterColumn" || e.elements().next().is_some()) {
            return Err("既存の条件や並べ替えの設定を解除してから保存してください".into());
        }
        filter.attr("ref").and_then(crate::model::range).ok_or("絞り込み範囲が不明です")?
    } else {
        if sheet.cells_protected() {
            return Err("保護中は既存のオートフィルターだけを変更できます".into());
        }
        // Start inside the chosen record, even when the filtered column
        // itself is blank. A title separated by a blank row is outside it.
        let at = criteria.keys().copied()
            .find(|&col| active_row > 1 && sheet.cell(active_row, col).is_some_and(|c| !c.input.is_empty()))
            .map(|col| (active_row, col))
            .or_else(|| {
                // Blank filters may leave no populated criterion cell. Prefer
                // the selected record over matches in another report. Walk
                // stored cells once, even for widely separated criteria.
                sheet.cells.iter()
                    .filter(|(_, c)| !c.input.is_empty())
                    .filter_map(|(key, _)| crate::model::parse_address(key))
                    .filter(|&(row, _)| row > 1 && (row == active_row || visible.contains(&row)))
                    .min_by_key(|&(row, col)| (row != active_row, row, col.abs_diff(first)))
            })
            .unwrap_or((1, first));
        let (mut header, left, bottom, right) =
            crate::sheet_clipboard::sorting::sort_region(sheet, at, limits)?;
        // A title merged across the entire report is not a column heading.
        for area in &sheet.merges {
            let Some((top, l, end, r)) = crate::model::range(area) else { continue };
            if left < right && l == left && r == right && top >= header && end < at.0 {
                header = end + 1;
            }
        }
        (header, left, bottom, right)
    };
    if top == 0 || bottom <= top || bottom > limits.0 || right > limits.1
        || first < left || last > right
        || other_tables.iter().any(|&(a, b, z, d)| a <= bottom && z >= top && b <= right && d >= left)
    {
        return Err("見出しと明細を含む1つの表で指定してください".into());
    }
    if sheet.hidden_rows.range(top + 1..=bottom).next().is_some() {
        return Err("表の非表示行を再表示してから条件を保存してください".into());
    }
    // A standalone fragment cannot depend on a prefix declared on the
    // worksheet. Keep the original filter element and its attributes on save.
    let mut filter = Element::new("autoFilter").with("xmlns", xlsx::NS)
        .with("ref", &format!("{}:{}", address(top, left), address(bottom, right)));
    for (column, criterion) in criteria {
        add_column(&mut filter, column - left, criterion)?;
    }
    let conditions = table_filters(&filter, (top, left, bottom, right), sheet.date_system)
        .ok_or("Excel の絞り込み条件に変換できません")?;
    let mut hidden = Vec::new();
    for row in top + 1..=bottom {
        let matched = conditions.iter().all(|(col, c)| c.matches_current_value(sheet, row, *col));
        if matched != visible.contains(&row) {
            return Err(format!("Excel の条件では {row} 行目の表示が変わるため保存できません"));
        }
        if !matched {
            hidden.push(row);
        }
    }
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let sheet = &mut sheets[index];
    if let Some((path, mut xml)) = table {
        let target = xml.child_ns_mut("autoFilter", xlsx::NS).unwrap();
        install_columns(target, &filter)?;
        doc.pivot_record_edits.insert(path, String::from_utf8(xml.bytes()).map_err(|e| e.to_string())?);
        sheet.pending_table_filter = true;
    } else {
        sheet.pending_auto_filter = Some(String::from_utf8(filter.bytes()).map_err(|e| e.to_string())?);
        sheet.worksheet_filter_active = true;
    }
    sheet.pending_filter_rows.extend(hidden.iter().copied());
    sheet.hidden_rows.extend(hidden.iter().copied());
    sheet.view_filter = Default::default();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    if hidden.iter().any(|row| !sheets[index].filtered_print_rows.contains(row)) {
        return Err("集計範囲と絞り込み条件が一致しません".into());
    }
    doc.dirty = true;
    Ok(hidden.len())
}
