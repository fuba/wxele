use super::refresh::{
    Accumulator, Aggregate, OutputLabel, RowKey, ordered_caption, source_cache_item,
    update_shared_scalar_types,
};
use super::{
    Element, Package, PageFilterArrangement, WORKBOOK, WORKBOOK_RELS, cache_text,
    encode_cache_text, relpath,
};
use crate::{
    Result,
    model::{Cell, Content, Document, PrintArea, Sheet},
};
use std::collections::{BTreeMap, BTreeSet};
use unicode_segmentation::UnicodeSegmentation;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

pub(crate) enum PageSelection<'a> {
    Text(&'a str),
    SourceRows(Vec<u32>),
}

struct PageCache {
    selection: BTreeSet<RowKey>,
    values: BTreeMap<RowKey, usize>,
    shared: Element,
    record_index: usize,
}

fn full_table_name(
    doc: &Document,
    book: &Element,
    rels: &Element,
    source: &Sheet,
    area: PrintArea,
) -> Option<String> {
    let package = doc.package.as_deref()?;
    let edits = &doc.pivot_record_edits;
    let tables = super::worksheet_tables(package, source.source_part.as_deref()?, edits).ok()?;
    let mut matches = tables.iter().filter(|(_, t)| super::table_source_area(t) == Some(area));
    let (_, table) = matches.next()?;
    let name = table.attr("displayName").or_else(|| table.attr("name"))?;
    let folded = name.to_lowercase();
    if matches.next().is_some()
        || name.trim().is_empty()
        || book.child("definedNames").is_some_and(|names| {
            names.elements().any(|def| def.attr("name").is_some_and(|v| v.to_lowercase() == folded))
        })
    {
        return None;
    }
    // Only bind if a workbook-wide lookup uniquely identifies this table.
    let (sheet, bounds) = super::table_source(package, edits, rels, book, name, None)?;
    (sheet == source.name && bounds == area).then(|| name.to_owned())
}

pub(crate) fn create_pivot(
    doc: &Document,
    sheet: usize,
    (header, left, last, right): PrintArea,
    [category, measure]: [u32; 2],
    column: Option<u32>,
    (pages, arrangement): (&[(u32, Option<PageSelection<'_>>)], PageFilterArrangement),
    aggregate: Aggregate,
) -> Result<Document> {
    if doc.read_only
        || header == 0
        || left == 0
        || header >= last
        || left > right
        || last > 1_048_576
        || right > 16_384
    {
        return Err("シート内で見出しと明細を含む範囲を選んでください".into());
    }
    let structure_locked = match doc.package.as_deref() {
        Some(package) => super::super::xlsx::workbook_structure_locked(&package.get(WORKBOOK)?),
        None => doc
            .xls_workbook_protection
            .is_some_and(|protection| protection.structure_locked()),
    };
    if structure_locked {
        return Err("ブックの構成が保護されているため、ピボット用のシートを追加できません".into());
    }
    if ![category, measure]
        .into_iter()
        .all(|col| (left..=right).contains(&col))
    {
        return Err("分類列と値列には元データ範囲内の列を指定してください".into());
    }
    let field_count = right - left + 1;
    let row_field = category - left;
    let value_field = measure - left;
    let column_field = match column {
        Some(col) if (left..=right).contains(&col) && col != category => Some(col - left),
        Some(_) => {
            return Err("列方向の分類には、範囲内で行の分類と異なる列を指定してください".into());
        }
        None => None,
    };
    let mut used = BTreeSet::from([category, measure]);
    used.extend(column);
    if pages
        .iter()
        .any(|&(col, _)| !(left..=right).contains(&col) || !used.insert(col))
    {
        return Err("レポートフィルターには、範囲内の未使用の列を指定してください".into());
    }
    if u64::from(last - header + 1) * u64::from(field_count) > 100_000 {
        return Err("見出しを含む元データは10万セル以内で指定してください".into());
    }
    let mut next = doc.clone();
    next.recalculate();
    let Content::Sheets(sheets) = &mut next.content else {
        return Err("ワークシートがありません".into());
    };
    let source = sheets.get(sheet).ok_or("元データのシートがありません")?;
    let text_cell = |row, col| {
        source
            .cell(row, col)
            .filter(|cell| cell.value_type == 2)
            .map(|cell| cell.value.as_str())
            .filter(|value| {
                !value.is_empty()
                    && !value
                        .chars()
                        .any(|ch| ch.is_control() || matches!(ch, '\u{fffe}' | '\u{ffff}'))
            })
    };
    let headers = (left..=right)
        .map(|col| {
            text_cell(header, col)
                .filter(|value| value.encode_utf16().count() <= 255)
                .map(str::to_owned)
                .ok_or("すべての列に文字列の見出しが必要です（255 UTF-16 単位以内）")
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let names: BTreeSet<_> = headers.iter().map(|name| ordered_caption(name)).collect();
    if names.len() != headers.len() {
        return Err("各列に異なる見出しを指定してください".into());
    }
    let labels = &headers[row_field as usize];
    let values = &headers[value_field as usize];
    let source_name = source.name.clone();
    let mut summaries = BTreeMap::<RowKey, (usize, Accumulator)>::new();
    let mut shared = Element::new("sharedItems");
    let mut column_summaries = BTreeMap::<RowKey, (usize, Accumulator)>::new();
    let mut column_shared = Element::new("sharedItems");
    let mut intersections = BTreeMap::<(usize, usize), Accumulator>::new();
    let mut page_caches = BTreeMap::new();
    for (col, selection) in pages {
        let shared = Element::new("sharedItems");
        let selection = match selection {
            Some(PageSelection::Text(text)) => BTreeSet::from([RowKey::Text((*text).into())]),
            Some(PageSelection::SourceRows(rows)) => {
                let mut selected = BTreeSet::new();
                for &row in rows {
                    if !(header + 1..=last).contains(&row) {
                        return Err("項目セルはフィルター列のデータ行を指定してください".into());
                    }
                    let item =
                        source_cache_item(&shared, source.cell(row, *col), source.date_system)
                            .ok_or("レポートフィルターの項目を保存できません")?;
                    selected.insert(
                        RowKey::from_item(&item)
                            .ok_or("レポートフィルターの項目を読み取れません")?,
                    );
                }
                selected
            }
            None => BTreeSet::new(),
        };
        page_caches.insert(
            *col,
            PageCache {
                selection,
                values: BTreeMap::new(),
                shared,
                record_index: 0,
            },
        );
    }
    let mut visible_rows = BTreeSet::new();
    let mut visible_columns = BTreeSet::new();
    let mut records = Element::new("pivotCacheRecords")
        .with("xmlns", MAIN)
        .with("count", &(last - header).to_string());
    let mut grand_total = Accumulator::initial(aggregate);
    let mut numeric_measure = true;
    let mut measure_min = f64::INFINITY;
    let mut measure_max = f64::NEG_INFINITY;
    let mut measure_integers = true;
    let mut measure_formats = BTreeSet::new();
    for row in header + 1..=last {
        let mut included = true;
        for (&col, page) in &mut page_caches {
            let item = source_cache_item(&page.shared, source.cell(row, col), source.date_system)
                .ok_or("レポートフィルターの項目を保存できません")?;
            let key = RowKey::from_item(&item).ok_or("レポートフィルターの項目を読み取れません")?;
            included &= page.selection.is_empty() || page.selection.contains(&key);
            let index = page.values.len();
            page.record_index = *page.values.entry(key).or_insert_with(|| {
                page.shared.push(item);
                index
            });
        }
        let category_item =
            source_cache_item(&shared, source.cell(row, category), source.date_system)
                .ok_or("分類列にピボットキャッシュへ保存できない値があります")?;
        let label = RowKey::from_item(&category_item).ok_or("分類の値を読み取れません")?;
        let index = summaries.len();
        let (index, summary) = summaries.entry(label).or_insert_with(|| {
            shared.push(category_item);
            (index, Accumulator::initial(aggregate))
        });
        let column_summary = if let Some(col) = column {
            let item = source_cache_item(&column_shared, source.cell(row, col), source.date_system)
                .ok_or("列方向の分類を保存できません")?;
            let key = RowKey::from_item(&item).ok_or("列方向の分類を読み取れません")?;
            let index = column_summaries.len();
            Some(column_summaries.entry(key).or_insert_with(|| {
                column_shared.push(item);
                (index, Accumulator::initial(aggregate))
            }))
        } else {
            None
        };
        let mut column_summary = column_summary;
        let column_index = column_summary.as_ref().map(|(index, _)| *index);
        if included {
            visible_rows.insert(*index);
            visible_columns.extend(column_index);
            if aggregate.uses_source_number_format()
                && let Some(cell) = source
                    .cell(row, measure)
                    .filter(|cell| cell.number().is_some())
            {
                measure_formats.insert(cell.style.number_format.as_str());
            }
        }
        let mut record = records.new_child("r");
        for col in left..=right {
            let item = if col == category {
                record.new_child("x").with("v", &index.to_string())
            } else if column == Some(col) {
                record
                    .new_child("x")
                    .with("v", &column_index.unwrap().to_string())
            } else if let Some(page) = page_caches.get(&col) {
                record
                    .new_child("x")
                    .with("v", &page.record_index.to_string())
            } else {
                source_cache_item(&record, source.cell(row, col), source.date_system)
                    .ok_or("元データにピボットキャッシュへ保存できない値があります")?
            };
            if col == measure {
                // A classification uses a shared-item reference in the record.
                // Aggregation still consumes the original typed cell value.
                let scalar;
                let value = if item.local() == "x" {
                    scalar = source_cache_item(&record, source.cell(row, col), source.date_system)
                        .ok_or("値列にピボットキャッシュへ保存できない値があります")?;
                    &scalar
                } else {
                    &item
                };
                if let Some(RowKey::Number(bits)) = RowKey::from_item(value) {
                    let number = f64::from_bits(bits);
                    measure_min = measure_min.min(number);
                    measure_max = measure_max.max(number);
                    measure_integers &= number.fract() == 0.;
                } else {
                    numeric_measure = false;
                }
                if included {
                    summary
                        .push_initial(value, source.date_system)
                        .and_then(|()| grand_total.push_initial(value, source.date_system))
                        .ok_or("値列にこの集計方法で扱えない値があります")?;
                    if let Some((column_index, column_total)) = column_summary.as_deref_mut() {
                        column_total
                            .push_initial(value, source.date_system)
                            .and_then(|()| {
                                intersections
                                    .entry((*index, *column_index))
                                    .or_insert_with(|| Accumulator::initial(aggregate))
                                    .push_initial(value, source.date_system)
                            })
                            .ok_or("値列にこの集計方法で扱えない値があります")?;
                    }
                }
            }
            record.push(item);
        }
        records.push(record);
    }
    for page in page_caches.values_mut() {
        if page
            .selection
            .iter()
            .any(|key| !page.values.contains_key(key))
        {
            return Err("レポートフィルターの項目が元データにありません".into());
        }
        page.shared.set("count", &page.values.len().to_string());
        update_shared_scalar_types(&mut page.shared);
    }
    let result_format = match aggregate {
        Aggregate::Count | Aggregate::CountNumbers => Some("0".to_owned()),
        _ if measure_formats.len() == 1 => measure_formats
            .first()
            .copied()
            .filter(|code| !crate::number_format::has_calendar_section(code))
            .map(str::to_owned),
        _ => None,
    };
    let row_item_count = summaries.len();
    let column_item_count = column_summaries.len();
    summaries.retain(|_, (index, _)| visible_rows.contains(index));
    column_summaries.retain(|_, (index, _)| visible_columns.contains(index));

    let name = (1..)
        .map(|n| format!("ピボット{n}"))
        .find(|name| {
            !sheets
                .iter()
                .any(|sheet| sheet.name.eq_ignore_ascii_case(name))
        })
        .unwrap();
    let caption = generated_value_caption(values, aggregate, &names);
    let mut output = Sheet::new(&name);
    let first_row = arrangement.body_row(pages.len());
    let (page_rows, page_columns) = arrangement.dimensions(pages.len());
    let header_rows = if column_field.is_some() { 2 } else { 1 };
    let header_row = first_row + header_rows - 1;
    let total_column = column_summaries.len() as u32 + 2;
    let total_row = summaries.len() as u32 + header_row + 1;
    if total_column > 16_384
        || page_columns.saturating_sub(1) * 3 + 2 > 16_384
        || u64::from(total_column) * u64::from(total_row) > 100_000
    {
        return Err("ピボットの出力範囲が大きすぎます".into());
    }
    output.ensure_cell(header_row, 1).input = format!("'{labels}");
    for (index, &(col, _)) in pages.iter().enumerate() {
        let (row, slot_column) = if arrangement.over_then_down {
            (index / page_columns, index % page_columns)
        } else {
            (index % page_rows, index / page_rows)
        };
        let row = row as u32 + 1;
        let caption_column = slot_column as u32 * 3 + 1;
        output.ensure_cell(row, caption_column).input =
            format!("'{}", headers[(col - left) as usize]);
        let cell = output.ensure_cell(row, caption_column + 1);
        let selection = &page_caches[&col].selection;
        match selection.len() {
            0 => cell.input = "'(すべて)".into(),
            1 => OutputLabel::category(selection.first().unwrap(), next.date_system)
                .ok_or("レポートフィルターの項目を表示できません")?
                .apply(cell),
            _ => cell.input = "'(複数の項目)".into(),
        }
    }
    if let Some(field) = column_field {
        output.ensure_cell(first_row, 1).input = format!("'{caption}");
        output.ensure_cell(first_row, 2).input = format!("'{}", headers[field as usize]);
        output.ensure_cell(header_row, total_column).input = "総計".into();
    } else {
        output.ensure_cell(header_row, total_column).input = format!("'{caption}");
    }
    shared.set("count", &row_item_count.to_string());
    update_shared_scalar_types(&mut shared);
    column_shared.set("count", &column_item_count.to_string());
    update_shared_scalar_types(&mut column_shared);
    let (items, rows) = axis_items(
        "rowItems",
        row_item_count,
        summaries.values().map(|(index, _)| *index),
    );
    let (column_items, columns) = axis_items(
        "colItems",
        column_item_count,
        column_summaries.values().map(|(index, _)| *index),
    );
    let write_value = |summary: &Accumulator, cell: &mut Cell| {
        summary.write_initial(cell)?;
        if let Some(format) = &result_format {
            cell.style.number_format.clone_from(format);
        }
        Some(())
    };
    let mut output_columns = vec![0; column_item_count];
    for (offset, (label, (cache_index, summary))) in column_summaries.iter().enumerate() {
        let col = offset as u32 + 2;
        output_columns[*cache_index] = col;
        OutputLabel::category(label, next.date_system)
            .ok_or("列方向の分類ラベルを表示できません")?
            .apply(output.ensure_cell(header_row, col));
        write_value(summary, output.ensure_cell(total_row, col))
            .ok_or("列の総計が数値の範囲を超えています")?;
    }
    for (offset, (label, (cache_index, summary))) in summaries.iter().enumerate() {
        let row = offset as u32 + header_row + 1;
        OutputLabel::category(label, next.date_system)
            .ok_or("分類ラベルを表示できません")?
            .apply(output.ensure_cell(row, 1));
        write_value(summary, output.ensure_cell(row, total_column))
            .ok_or("集計値が数値の範囲を超えています")?;
        for (&(_, column_index), summary) in
            intersections.range((*cache_index, 0)..=(*cache_index, usize::MAX))
        {
            write_value(
                summary,
                output.ensure_cell(row, output_columns[column_index]),
            )
            .ok_or("集計値が数値の範囲を超えています")?;
        }
    }
    output.ensure_cell(total_row, 1).input = "総計".into();
    write_value(&grand_total, output.ensure_cell(total_row, total_column))
        .ok_or("総計が数値の範囲を超えています")?;
    sheets.push(output);
    next.active_sheet_name = Some(name.clone());

    let staged = crate::formats::materialize_sheet_edit(&next)?;
    let Content::Sheets(sheets) = &staged.content else {
        unreachable!()
    };
    let destination = sheets
        .last()
        .and_then(|sheet| sheet.source_part.as_deref())
        .ok_or("ピボットの出力先シートがありません")?;
    let mut package = staged
        .package
        .as_deref()
        .ok_or("XLSX を構成できません")?
        .clone();
    let mut book = package.get(WORKBOOK)?;
    let mut book_rels = package.get(WORKBOOK_RELS)?;
    if book.child("pivotCaches").is_none() {
        let at = book.children.iter().position(|node| matches!(node,
            super::super::Node::Element(element) if matches!(element.local(),
                "calcPr" | "oleSize" | "customWorkbookViews" | "smartTagPr" | "smartTagTypes"
                | "webPublishing" | "fileRecoveryPr" | "webPublishObjects" | "extLst")
        )).unwrap_or(book.children.len());
        book.children.insert(
            at,
            super::super::Node::Element(book.new_child("pivotCaches")),
        );
    }
    let caches = book.child_mut("pivotCaches").unwrap();
    let used_ids: BTreeSet<_> = caches.elements().filter_map(super::cache_id).collect();
    let cache_id = used_ids
        .last()
        .copied()
        .unwrap_or_default()
        .checked_add(1)
        .or_else(|| (1..=u32::MAX).find(|id| !used_ids.contains(id)))
        .ok_or("ピボットキャッシュ番号が上限に達しました")?;
    let suffix = (1..)
        .find(|number| {
            !package
                .parts
                .contains_key(&format!("xl/pivotTables/wxele-pivot{number}.xml"))
                && !package
                    .parts
                    .contains_key(&format!("xl/pivotCache/wxele-cache{number}.xml"))
                && !package
                    .parts
                    .contains_key(&format!("xl/pivotCache/wxele-records{number}.xml"))
                && !book_rels
                    .elements()
                    .any(|rel| rel.attr("Id") == Some(&format!("rIdWxelePivot{number}")))
        })
        .unwrap();
    let pivot_part = format!("xl/pivotTables/wxele-pivot{suffix}.xml");
    let cache_part = format!("xl/pivotCache/wxele-cache{suffix}.xml");
    let records_part = format!("xl/pivotCache/wxele-records{suffix}.xml");
    let relation = format!("rIdWxelePivot{suffix}");
    let mut cache_reference = caches
        .new_child("pivotCache")
        .with("cacheId", &cache_id.to_string());
    let prefix = cache_reference.ensure_namespace("r", REL);
    cache_reference.set(&format!("{prefix}:id"), &relation);
    caches.push(cache_reference);
    add_relation(
        &mut book_rels,
        &relation,
        "pivotCacheDefinition",
        &format!("/{cache_part}"),
    );
    package.put(WORKBOOK, &book);
    package.put(WORKBOOK_RELS, &book_rels);

    let mut cache = Element::new("pivotCacheDefinition")
        .with("xmlns", MAIN)
        .with("xmlns:r", REL)
        .with("r:id", "rId1")
        .with("recordCount", &(last - header).to_string());
    let mut origin = cache.new_child("cacheSource").with("type", "worksheet");
    let range = format!(
        "{}:{}",
        crate::model::address(header, left),
        crate::model::address(last, right)
    );
    let worksheet = origin.new_child("worksheetSource");
    let area = (header, left, last, right);
    origin.push(if let Some(name) = full_table_name(&staged, &book, &book_rels, &sheets[sheet], area) {
        worksheet.with("name", &name)
    } else {
        worksheet.with("sheet", &source_name).with("ref", &range)
    });
    cache.push(origin);
    let mut fields = cache
        .new_child("cacheFields")
        .with("count", &field_count.to_string());
    let mut shared = Some(shared);
    let mut column_shared = Some(column_shared);
    let styles = package.get("xl/styles.xml").ok();
    let mut format_ids: BTreeMap<_, _> = (1..164)
        .filter_map(|id| {
            let code = crate::number_format::builtin(id);
            (code != "General").then_some((code.to_owned(), id))
        })
        .collect();
    if let Some(formats) = styles.as_ref().and_then(|styles| styles.child("numFmts")) {
        format_ids.extend(formats.elements().filter_map(|format| {
            Some((
                cache_text(format.attr("formatCode")?).into_owned(),
                format.attr("numFmtId")?.parse().ok()?,
            ))
        }));
    }
    let source = &sheets[sheet];
    for (index, name) in headers.iter().enumerate() {
        let mut field = fields
            .new_child("cacheField")
            .with("name", &encode_cache_text(name));
        let mut formats = (header + 1..=last)
            .filter_map(|row| source.cell(row, left + index as u32))
            .filter(|cell| cell.number().is_some())
            .map(|cell| cell.style.number_format.as_str());
        if let Some(code) = formats.next()
            && formats.all(|other| other == code)
            && let Some(id) = format_ids.get(code)
        {
            field.set("numFmtId", &id.to_string());
        }
        if index as u32 == row_field {
            field.push(shared.take().unwrap());
        } else if column_field == Some(index as u32) {
            field.push(column_shared.take().unwrap());
        } else if let Some(page) = page_caches.get_mut(&(left + index as u32)) {
            field.push(std::mem::replace(
                &mut page.shared,
                Element::new("sharedItems"),
            ));
        } else if index as u32 == value_field && numeric_measure {
            field.push(
                field
                    .new_child("sharedItems")
                    .with("count", "0")
                    .with("containsNumber", "1")
                    .with("containsInteger", if measure_integers { "1" } else { "0" })
                    .with("containsString", "0")
                    .with("containsSemiMixedTypes", "0")
                    .with("minValue", &measure_min.to_string())
                    .with("maxValue", &measure_max.to_string()),
            );
        }
        fields.push(field);
    }
    cache.push(fields);

    let existing_names: BTreeSet<_> = package
        .parts
        .keys()
        .filter(|part| part.ends_with(".xml") && part.contains("/pivotTables/"))
        .filter_map(|part| package.get(part).ok())
        .filter(|root| root.local() == "pivotTableDefinition" && root.namespace_uri() == Some(MAIN))
        .filter_map(|root| root.attr("name").map(ordered_caption))
        .collect();
    let table_name = (u64::from(cache_id)..)
        .map(|index| format!("WxelePivot{index}"))
        .find(|name| !existing_names.contains(&ordered_caption(name)))
        .unwrap();
    let mut table = Element::new("pivotTableDefinition")
        .with("xmlns", MAIN)
        .with("name", &table_name)
        .with("cacheId", &cache_id.to_string())
        .with("dataCaption", "値")
        .with("grandTotalCaption", "総計")
        .with("fieldPrintTitles", "1")
        .with("createdVersion", "6")
        .with("updatedVersion", "6")
        .with("minRefreshableVersion", "3");
    let mut location = table
        .new_child("location")
        .with(
            "ref",
            &format!(
                "A{first_row}:{}",
                crate::model::address(total_row, total_column)
            ),
        )
        .with("firstHeaderRow", "1")
        .with("firstDataRow", &header_rows.to_string())
        .with("firstDataCol", "1");
    if !pages.is_empty() {
        location.set("rowPageCount", &page_rows.to_string());
        location.set("colPageCount", &page_columns.to_string());
        if arrangement.wrap > 0 {
            table.set("pageWrap", &arrangement.wrap.min(pages.len()).to_string());
        }
        if arrangement.over_then_down {
            table.set("pageOverThenDown", "1");
        }
    }
    table.push(location);
    let mut fields = table
        .new_child("pivotFields")
        .with("count", &field_count.to_string());
    let mut items = Some(items);
    let mut column_items = Some(column_items);
    for index in 0..field_count {
        let mut field = fields.new_child("pivotField").with("showAll", "0");
        if index == row_field {
            field.set("axis", "axisRow");
            field.push(items.take().unwrap());
        } else if column_field == Some(index) {
            field.set("axis", "axisCol");
            field.push(column_items.take().unwrap());
        } else if let Some(page) = page_caches.get(&(left + index)) {
            field.set("axis", "axisPage");
            let mut items = cache_axis_items(page.values.len());
            if page.selection.len() > 1 {
                field.set("multipleItemSelectionAllowed", "1");
                let mut hidden = vec![true; page.values.len()];
                for key in &page.selection {
                    hidden[page.values[key]] = false;
                }
                for (item, hide) in items.elements_mut().zip(hidden) {
                    if hide {
                        item.set("h", "1");
                    }
                }
            }
            field.push(items);
        }
        if index == value_field {
            field.set("dataField", "1");
        }
        fields.push(field);
    }
    table.push(fields);
    let mut fields = table.new_child("rowFields").with("count", "1");
    fields.push(fields.new_child("field").with("x", &row_field.to_string()));
    table.push(fields);
    table.push(rows);
    if let Some(column_field) = column_field {
        let mut fields = table.new_child("colFields").with("count", "1");
        fields.push(
            fields
                .new_child("field")
                .with("x", &column_field.to_string()),
        );
        table.push(fields);
        table.push(columns);
    }
    if !pages.is_empty() {
        let mut fields = table
            .new_child("pageFields")
            .with("count", &pages.len().to_string());
        for &(col, _) in pages {
            let page = &page_caches[&col];
            let mut field = fields
                .new_child("pageField")
                .with("fld", &(col - left).to_string())
                .with("hier", "-1");
            if page.selection.len() == 1 {
                field.set(
                    "item",
                    &page.values[page.selection.first().unwrap()].to_string(),
                );
            }
            fields.push(field);
        }
        table.push(fields);
    }
    let mut fields = table.new_child("dataFields").with("count", "1");
    let mut data_field = fields
        .new_child("dataField")
        .with("name", &encode_cache_text(&caption))
        .with("fld", &value_field.to_string())
        .with("subtotal", aggregate.xml());
    if let Some(id) = result_format
        .as_deref()
        .and_then(|code| format_ids.get(code))
    {
        data_field.set("numFmtId", &id.to_string());
    }
    fields.push(data_field);
    table.push(fields);
    if let Some(style) = styles
        .as_ref()
        .and_then(|styles| styles.child("tableStyles"))
        .and_then(|styles| styles.attr("defaultPivotStyle"))
        .filter(|name| !name.is_empty())
    {
        table.push(
            table
                .new_child("pivotTableStyleInfo")
                .with("name", style)
                .with("showRowHeaders", "1")
                .with("showColHeaders", "1")
                .with("showLastColumn", "1"),
        );
    }

    for (part, kind, xml) in [
        (&cache_part, "pivotCacheDefinition", &cache),
        (&records_part, "pivotCacheRecords", &records),
        (&pivot_part, "pivotTable", &table),
    ] {
        crate::formats::add_type(
            &mut package,
            part,
            &format!("application/vnd.openxmlformats-officedocument.spreadsheetml.{kind}+xml"),
        )?;
        package.put(part, xml);
    }
    link(&mut package, destination, &pivot_part, "pivotTable")?;
    link(
        &mut package,
        &pivot_part,
        &cache_part,
        "pivotCacheDefinition",
    )?;
    link(
        &mut package,
        &cache_part,
        &records_part,
        "pivotCacheRecords",
    )?;
    let mut created = crate::formats::reload_sheet_edit(&staged, package)?;
    created.dirty = true;
    Ok(created)
}

fn axis_items(
    tag: &str,
    cache_count: usize,
    indices: impl ExactSizeIterator<Item = usize>,
) -> (Element, Element) {
    let count = (indices.len() + 1).to_string();
    let mut axis = Element::new(tag).with("count", &count);
    for index in indices {
        let mut item = axis.new_child("i");
        item.push(item.new_child("x").with("v", &index.to_string()));
        axis.push(item);
    }
    axis.push(axis.new_child("i").with("t", "grand"));
    (cache_axis_items(cache_count), axis)
}

fn cache_axis_items(count: usize) -> Element {
    let mut fields = Element::new("items").with("count", &(count + 1).to_string());
    for index in 0..count {
        fields.push(fields.new_child("item").with("x", &index.to_string()));
    }
    fields.push(fields.new_child("item").with("t", "default"));
    fields
}

fn add_relation(rels: &mut Element, id: &str, kind: &str, target: &str) {
    rels.push(
        rels.new_child("Relationship")
            .with("Id", id)
            .with("Type", &format!("{REL}/{kind}"))
            .with("Target", target),
    );
}

fn link(package: &mut Package, source: &str, target: &str, kind: &str) -> Result<()> {
    let path = relpath(source);
    let mut rels = if package.parts.contains_key(&path) {
        package.get(&path)?
    } else {
        Element::new("Relationships").with("xmlns", PACKAGE_REL)
    };
    let id = (1..)
        .map(|n| format!("rId{n}"))
        .find(|id| !rels.elements().any(|rel| rel.attr("Id") == Some(id)))
        .unwrap();
    add_relation(&mut rels, &id, kind, &format!("/{target}"));
    package.put(&path, &rels);
    Ok(())
}

pub(super) fn generated_value_caption(values: &str, aggregate: Aggregate, names: &BTreeSet<String>) -> String {
    let suffix = format!(" の{aggregate}");
    let mut remaining = 255 - suffix.encode_utf16().count();
    let prefix: String = values
        .graphemes(true)
        .take_while(|cluster| {
            let length = cluster.encode_utf16().count();
            if length > remaining {
                return false;
            }
            remaining -= length;
            true
        })
        .collect();
    (!prefix.is_empty())
        .then(|| prefix + &suffix)
        .into_iter()
        .chain(std::iter::once(aggregate.to_string()))
        .chain((2..).map(|n| format!("{aggregate} {n}")))
        .find(|caption| {
            caption.encode_utf16().count() <= 255 && !names.contains(&ordered_caption(caption))
        })
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_pivot_uses_the_workbooks_default_style_on_screen_and_in_print() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, group, value) in [(1, "地域", "売上"), (2, "東京", "12")] {
            sheets[0].ensure_cell(row, 1).input = group.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let mut source =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&source).unwrap()).unwrap();
        let package = std::sync::Arc::make_mut(source.package.as_mut().unwrap());
        let mut styles = package.get("xl/styles.xml").unwrap();
        styles.remove("dxfs");
        styles.remove("tableStyles");
        let mut dxfs = styles.new_child("dxfs").with("count", "1");
        let mut dxf = dxfs.new_child("dxf");
        let mut fill = dxf.new_child("fill");
        let mut pattern = fill.new_child("patternFill").with("patternType", "solid");
        pattern.push(pattern.new_child("fgColor").with("rgb", "FF228866"));
        fill.push(pattern);
        dxf.push(fill);
        dxfs.push(dxf);
        styles.push(dxfs);
        let mut definitions = styles
            .new_child("tableStyles")
            .with("count", "1")
            .with("defaultPivotStyle", "LocalPivot");
        let mut definition = definitions
            .new_child("tableStyle")
            .with("pivot", "1")
            .with("name", "LocalPivot")
            .with("count", "1");
        definition.push(
            definition
                .new_child("tableStyleElement")
                .with("type", "headerRow")
                .with("dxfId", "0"),
        );
        definitions.push(definition);
        styles.push(definitions);
        package.put("xl/styles.xml", &styles);

        let created = create_pivot(
            &source,
            0,
            (1, 1, 2, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened =
            crate::formats::xlsx::read(crate::formats::xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        let green = [34, 136, 102];
        assert_eq!(
            sheets[1].display_cell(1, 1).unwrap().style.fill,
            Some(green)
        );
        assert_ne!(
            sheets[1].display_cell(2, 1).unwrap().style.fill,
            Some(green)
        );
        let pages = crate::layout::print_pages_for(
            &reopened,
            &mut crate::layout::TextEngine::default(),
            crate::layout::PrintScope::Sheet(1),
        )
        .unwrap();
        assert!(pages.iter().flat_map(|page| &page.draws).any(
            |draw| matches!(draw, crate::layout::Draw::Rect { color, .. } if *color == green)
        ));
    }
    use crate::formats::{pivot_cache, xlsx};
    use crate::model::Kind;

    #[test]
    fn pivot_creation_rejects_ranges_outside_the_worksheet() {
        let doc = Document::new(Kind::Spreadsheet);
        for area in [
            (0, 1, 2, 2),
            (1, 0, 2, 1),
            (1_048_576, 1, 1_048_577, 2),
            (1, 16_384, 2, 16_385),
        ] {
            let (_, left, _, right) = area;
            let result = create_pivot(
                &doc,
                0,
                area,
                [left, right],
                None,
                (&[], PageFilterArrangement::default()),
                Aggregate::Sum,
            );
            assert_eq!(
                result.err().as_deref(),
                Some("シート内で見出しと明細を含む範囲を選んでください")
            );
        }
    }

    #[test]
    fn creating_a_pivot_respects_workbook_structure_protection() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        for (row, col, value) in [(1, 1, "分類"), (1, 2, "金額"), (2, 1, "東京"), (2, 2, "10")]
        {
            sheets[0].ensure_cell(row, col).input = value.into();
        }
        let mut package = xlsx::write(&doc).unwrap();
        let mut workbook = package.get(WORKBOOK).unwrap();
        workbook.push(
            workbook
                .new_child("workbookProtection")
                .with("lockStructure", "true"),
        );
        package.put(WORKBOOK, &workbook);
        let protected = xlsx::read(package.clone()).unwrap();
        let create = |doc: &Document| {
            create_pivot(
                doc,
                0,
                (1, 1, 2, 2),
                [1, 2],
                None,
                (&[], PageFilterArrangement::default()),
                Aggregate::Sum,
            )
        };
        assert_eq!(
            create(&protected).err().as_deref(),
            Some("ブックの構成が保護されているため、ピボット用のシートを追加できません")
        );
        assert_eq!(protected.package.as_ref().unwrap().parts, package.parts);
        workbook
            .child_mut("workbookProtection")
            .unwrap()
            .set("lockStructure", "0");
        package.put(WORKBOOK, &workbook);
        let unlocked = xlsx::read(package).unwrap();
        let created = create(&unlocked).unwrap();
        let Content::Sheets(sheets) = &created.content else {
            unreachable!()
        };
        assert_eq!(sheets.len(), 2);
        assert_eq!(sheets[1].cell(2, 2).unwrap().value, "10");
    }

    #[test]
    fn row_pivot_can_start_empty_and_expand_after_clearing_a_filter() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, cells) in [
            ["分類", "金額", "地域", "時期"],
            ["甲", "12", "東", "前期"],
            ["乙", "25", "西", "後期"],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, value) in cells.into_iter().enumerate() {
                sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
            }
        }
        let arrangement = PageFilterArrangement::default();
        let header = arrangement.body_row(2);
        let created = create_pivot(
            &source,
            0,
            (1, 1, 3, 4),
            [1, 2],
            None,
            (
                &[
                    (3, Some(PageSelection::Text("東"))),
                    (4, Some(PageSelection::Text("後期"))),
                ],
                arrangement,
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(header + 1, 1).unwrap().value, "総計");
        assert_eq!(sheets[1].cell(header + 1, 2).unwrap().value, "0");
        let mut ratios = reopened.clone();
        pivot_cache::prepare_display_change(
            &ratios,
            1,
            (header, 1),
            0,
            pivot_cache::DisplayMode::GrandPercent,
        )
        .unwrap()
        .apply(&mut ratios);
        let saved = xlsx::write(&ratios).unwrap();
        let table = saved.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
        let field = table
            .child("dataFields")
            .unwrap()
            .child("dataField")
            .unwrap();
        assert_eq!(field.attr("showDataAs"), Some("percentOfTotal"));
        assert_eq!(field.attr("numFmtId"), Some("10"));
        let mut ratios = xlsx::read(saved).unwrap();
        ratios.recalculate();
        pivot_cache::prepare_page_filter_change(&ratios, 1, (header, 1), 3, None)
            .unwrap()
            .apply(&mut ratios);
        let mut ratios = xlsx::read(xlsx::write(&ratios).unwrap()).unwrap();
        ratios.recalculate();
        let Content::Sheets(sheets) = &ratios.content else {
            unreachable!()
        };
        let result = sheets[1].cell(header + 1, 2).unwrap();
        assert_eq!(result.number(), Some(1.));
        assert_eq!(result.style.number_format, "0.00%");

        pivot_cache::prepare_page_filter_change(&reopened, 1, (header, 1), 3, None)
            .unwrap()
            .apply(&mut reopened);
        let mut reopened = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(header + 1, 1).unwrap().value, "甲");
        assert_eq!(sheets[1].cell(header + 1, 2).unwrap().value, "12");
        assert_eq!(sheets[1].cell(header + 2, 1).unwrap().value, "総計");
    }

    #[test]
    fn cross_tab_expands_from_an_empty_filter_result() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, values) in [
            ["分類", "金額", "地域", "時期", "品目"],
            ["甲", "12", "東", "前期", "米"],
            ["乙", "25", "西", "後期", "麦"],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, value) in values.into_iter().enumerate() {
                sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
            }
        }
        let arrangement = PageFilterArrangement::default();
        let top = arrangement.body_row(2);
        let package = xlsx::write(
            &create_pivot(
                &source,
                0,
                (1, 1, 3, 5),
                [1, 2],
                Some(5),
                (
                    &[
                        (3, Some(PageSelection::Text("東"))),
                        (4, Some(PageSelection::Text("後期"))),
                    ],
                    arrangement,
                ),
                Aggregate::Sum,
            )
            .unwrap(),
        )
        .unwrap();
        let mut doc = xlsx::read(package).unwrap();
        doc.recalculate();
        let verify = |doc: &Document, cells: &[(u32, u32, &str)]| {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            for &(row, col, expected) in cells {
                assert_eq!(
                    sheets[1].cell(row, col).unwrap().value,
                    expected,
                    "{row}:{col}"
                );
            }
        };
        verify(&doc, &[(top + 2, 1, "総計"), (top + 2, 2, "0")]);
        pivot_cache::prepare_page_filter_change(&doc, 1, (top, 1), 3, None)
            .unwrap()
            .apply(&mut doc);
        let mut doc = xlsx::read(xlsx::write(&doc).unwrap()).unwrap();
        doc.recalculate();
        verify(
            &doc,
            &[
                (top + 1, 2, "米"),
                (top + 2, 1, "甲"),
                (top + 2, 2, "12"),
                (top + 3, 3, "12"),
            ],
        );
        pivot_cache::prepare_page_filter_change(&doc, 1, (top, 1), 3, Some(1))
            .unwrap()
            .apply(&mut doc);
        verify(&doc, &[(top + 2, 1, "総計"), (top + 2, 2, "0")]);
    }

    #[test]
    fn cross_tab_switches_filters_with_disjoint_row_and_column_labels() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, values) in [
            ["分類", "金額", "地域", "品目"],
            ["甲", "12", "東", "米"],
            ["乙", "25", "西", "麦"],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, value) in values.into_iter().enumerate() {
                sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
            }
        }
        let arrangement = PageFilterArrangement::default();
        let top = arrangement.body_row(1);
        let mut doc = create_pivot(
            &source,
            0,
            (1, 1, 3, 4),
            [1, 2],
            Some(4),
            (&[(3, Some(PageSelection::Text("東")))], arrangement),
            Aggregate::Sum,
        )
        .unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet_part = sheets[1].source_part.clone().unwrap();
        for (table_overlap, expected) in [
            (false, "レポートフィルターの表示セルにメモまたはリンクがあります"),
            (true, "レポートフィルターの表示セルが既存のテーブルと重なっています"),
        ] {
            let mut protected = doc.clone();
            let package = std::sync::Arc::make_mut(protected.package.as_mut().unwrap());
            let mut sheet = package.get(&sheet_part).unwrap();
            if table_overlap {
                let mut tables = sheet.new_child("tableParts").with("count", "1");
                tables.push(
                    tables.new_child("tablePart")
                        .with("xmlns:r", REL)
                        .with("r:id", "rIdFilterTable"),
                );
                sheet.push(tables);
                let rel_part = relpath(&sheet_part);
                let mut rels = package.get(&rel_part).unwrap();
                rels.push(
                    rels.new_child("Relationship")
                        .with("Id", "rIdFilterTable")
                        .with("Type", &format!("{REL}/table"))
                        .with("Target", "../tables/filter-overlap.xml"),
                );
                package.put(&rel_part, &rels);
                package.put(
                    "xl/tables/filter-overlap.xml",
                    &Element::new("table").with("ref", "B1:B2").with("headerRowCount", "0"),
                );
            } else {
                let mut links = sheet.new_child("hyperlinks");
                links.push(
                    links
                        .new_child("hyperlink")
                        .with("ref", "B1")
                        .with("location", "A1"),
                );
                sheet.push(links);
            }
            package.put(&sheet_part, &sheet);
            assert_eq!(
                pivot_cache::prepare_page_filter_change(&protected, 1, (top, 1), 2, Some(1))
                    .err()
                    .as_deref(),
                Some(expected),
            );
        }
        let mut annotated = doc.clone();
        let Content::Sheets(sheets) = &mut annotated.content else {
            unreachable!()
        };
        sheets[1]
            .ensure_cell(1, 2)
            .phonetic_runs
            .push(crate::model::PhoneticRun {
                start: 0,
                end: 1,
                text: "ひがし".into(),
            });
        assert_eq!(
            pivot_cache::prepare_page_filter_change(&annotated, 1, (top, 1), 2, Some(1))
                .err()
                .as_deref(),
            Some("レポートフィルターの表示セルに部分書式またはルビがあります"),
        );
        let mut overlapping = doc.clone();
        let package = std::sync::Arc::make_mut(overlapping.package.as_mut().unwrap());
        let rel_part = relpath(&sheet_part);
        let mut rels = package.get(&rel_part).unwrap();
        rels.push(
            rels.new_child("Relationship")
                .with("Id", "rIdOtherPivot")
                .with("Type", &format!("{REL}/pivotTable"))
                .with("Target", "../pivotTables/filter-overlap.xml"),
        );
        package.put(&rel_part, &rels);
        let mut other = Element::new("pivotTableDefinition").with("name", "別のピボット");
        other.push(other.new_child("location").with("ref", "B1:B2"));
        package.put("xl/pivotTables/filter-overlap.xml", &other);
        assert_eq!(
            pivot_cache::prepare_page_filter_change(&overlapping, 1, (top, 1), 2, Some(1))
                .err()
                .as_deref(),
            Some("レポートフィルターの表示セルが元データまたは別のピボットと重なっています"),
        );
        pivot_cache::prepare_page_filter_change(&doc, 1, (top, 1), 2, Some(1))
            .unwrap()
            .apply(&mut doc);
        let mut doc = xlsx::read(xlsx::write(&doc).unwrap()).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        for (row, col, expected) in [
            (top + 1, 2, "麦"),
            (top + 2, 1, "乙"),
            (top + 2, 2, "25"),
            (top + 3, 3, "25"),
        ] {
            assert_eq!(sheets[1].cell(row, col).unwrap().value, expected);
        }
        assert!(
            sheets[1]
                .cell(top + 4, 2)
                .is_none_or(|cell| cell.value.is_empty())
        );
        assert!(
            sheets[1]
                .cell(top + 2, 4)
                .is_none_or(|cell| cell.value.is_empty())
        );
        let mut formatted = doc.clone();
        let Content::Sheets(sheets) = &mut formatted.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(top + 2, 4).style.bold = true;
        pivot_cache::prepare_page_filter_change(&formatted, 1, (top, 1), 2, Some(0))
            .unwrap()
            .apply(&mut formatted);
        let mut formatted = xlsx::read(xlsx::write(&formatted).unwrap()).unwrap();
        formatted.recalculate();
        let Content::Sheets(sheets) = &formatted.content else {
            unreachable!()
        };
        let outside = sheets[1].cell(top + 2, 4).unwrap();
        assert!(outside.input.is_empty() && outside.style.bold);
        assert_eq!(sheets[1].cell(top + 2, 2).unwrap().value, "12");
        for (item, label, value) in [(0, "甲", "12"), (1, "乙", "25"), (0, "甲", "12")] {
            pivot_cache::prepare_page_filter_change(&doc, 1, (top, 1), 2, Some(item))
                .unwrap()
                .apply(&mut doc);
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[1].cell(top + 2, 1).unwrap().value, label);
            assert_eq!(sheets[1].cell(top + 2, 2).unwrap().value, value);
        }
    }

    #[test]
    fn report_filter_can_exclude_a_new_measure_error_and_reinclude_a_repair() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        for (row, values) in [
            ["分類", "金額", "地域"],
            ["甲", "12", "東"],
            ["乙", "25", "西"],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, value) in values.into_iter().enumerate() {
                sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
            }
        }
        doc.recalculate();
        let created = create_pivot(
            &doc,
            0,
            (1, 1, 3, 3),
            [1, 2],
            None,
            (
                &[(3, Some(PageSelection::Text("東")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let mut edited = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        let Content::Sheets(sheets) = &mut edited.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(2, 2).input = "=1/0".into();
        edited.recalculate();
        pivot_cache::prepare_page_filter_change(&edited, 1, (1, 2), 2, Some(1))
            .unwrap()
            .apply(&mut edited);
        let package = xlsx::write(&edited).unwrap();
        let mut saved = xlsx::read(package).unwrap();
        saved.recalculate();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "西");
        assert_eq!(sheets[0].cell(2, 2).unwrap().value, "#DIV/0!");
        assert!(
            sheets[1]
                .cells
                .values()
                .any(|cell| cell.number() == Some(25.))
        );
        assert!(pivot_cache::prepare_page_filter_change(&saved, 1, (1, 2), 2, Some(0)).is_err());

        let Content::Sheets(sheets) = &mut saved.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(2, 2).input = "32".into();
        saved.recalculate();
        pivot_cache::prepare_page_filter_change(&saved, 1, (1, 2), 2, Some(0))
            .unwrap()
            .apply(&mut saved);
        let table = xlsx::write(&saved)
            .unwrap()
            .get("xl/pivotTables/wxele-pivot1.xml")
            .unwrap();
        let (_, _, total_row, total_col) =
            crate::model::range(table.child("location").unwrap().attr("ref").unwrap()).unwrap();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "東");
        assert_eq!(
            sheets[1].cell(total_row, total_col).unwrap().number(),
            Some(32.)
        );
    }

    #[test]
    fn report_filter_refresh_resizes_output_without_changing_source_record_count() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        for (row, values) in [
            ["分類", "金額", "地域"],
            ["甲", "12", "東"],
            ["乙", "8", "東"],
            ["丙", "25", "西"],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, value) in values.into_iter().enumerate() {
                sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
            }
        }
        doc.recalculate();
        let created = create_pivot(
            &doc,
            0,
            (1, 1, 4, 3),
            [1, 2],
            None,
            (
                &[(3, Some(PageSelection::Text("東")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let part = "xl/pivotTables/wxele-pivot1.xml";
        let package = xlsx::write(&created).unwrap();
        let table = package.get(part).unwrap();
        let (first, left, last, right) =
            crate::model::range(table.child("location").unwrap().attr("ref").unwrap()).unwrap();
        let mut doc = xlsx::read(package).unwrap();
        doc.recalculate();
        let mut edited = doc.clone();
        pivot_cache::prepare_page_filter_change(&edited, 1, (1, 2), 2, None)
            .unwrap()
            .apply(&mut edited);
        let Content::Sheets(sheets) = &edited.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "(すべて)");
        assert_eq!(sheets[1].cell(last + 1, right).unwrap().number(), Some(45.));
        let saved = xlsx::write(&edited).unwrap();
        let mut edited = xlsx::read(saved).unwrap();
        edited.recalculate();
        pivot_cache::prepare_page_filter_change(&edited, 1, (first + 1, left), 2, Some(0))
            .unwrap()
            .apply(&mut edited);
        let Content::Sheets(sheets) = &edited.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "東");
        assert_eq!(sheets[1].cell(last, right).unwrap().number(), Some(20.));
        let saved = xlsx::write(&edited).unwrap();
        let table = saved.get(part).unwrap();
        assert_eq!(
            table
                .child("pageFields")
                .unwrap()
                .child("pageField")
                .unwrap()
                .attr("item"),
            Some("0")
        );
        pivot_cache::prepare_page_filter_change(&edited, 1, (first + 1, left), 2, Some(1))
            .unwrap()
            .apply(&mut edited);
        let Content::Sheets(sheets) = &edited.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "西");
        assert_eq!(sheets[1].cell(first + 1, left).unwrap().value, "丙");
        assert_eq!(sheets[1].cell(last - 1, right).unwrap().number(), Some(25.));
        assert!(
            sheets[1]
                .cell(last, right)
                .is_none_or(|cell| cell.input.is_empty())
        );
        let saved = xlsx::write(&edited).unwrap();
        let mut edited = xlsx::read(saved).unwrap();
        edited.recalculate();
        pivot_cache::prepare_page_filter_change(&edited, 1, (first + 1, left), 2, Some(0))
            .unwrap()
            .apply(&mut edited);
        let Content::Sheets(sheets) = &edited.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "東");
        assert_eq!(sheets[1].cell(last, right).unwrap().number(), Some(20.));
        let Content::Sheets(sheets) = &mut edited.content else {
            unreachable!()
        };
        for row in [2, 3] {
            sheets[0].ensure_cell(row, 3).input = "西".into();
        }
        edited.recalculate();
        pivot_cache::prepare_refresh(&edited, 1, (first + 1, left))
            .unwrap()
            .apply(&mut edited);
        let saved = xlsx::write(&edited).unwrap();
        let table = saved.get(part).unwrap();
        let rows = table.child("rowItems").unwrap();
        assert_eq!(rows.attr("count"), Some("1"));
        assert_eq!(rows.elements().next().unwrap().attr("t"), Some("grand"));
        let mut edited = xlsx::read(saved).unwrap();
        edited.recalculate();
        let Content::Sheets(sheets) = &edited.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "東");
        assert_eq!(sheets[1].cell(first + 1, right).unwrap().number(), Some(0.));
        assert!(
            sheets[1]
                .cell(first + 2, right)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert!(
            !pivot_cache::prepare_refresh(&edited, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
        pivot_cache::prepare_page_filter_change(&edited, 1, (1, 2), 2, None)
            .unwrap()
            .apply(&mut edited);
        let saved = xlsx::write(&edited).unwrap();
        let mut edited = xlsx::read(saved).unwrap();
        edited.recalculate();
        let Content::Sheets(sheets) = &edited.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(last + 1, right).unwrap().number(), Some(45.));
        assert_eq!(
            pivot_cache::compare_local_records(&edited)
                .unwrap()
                .matching,
            1
        );
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(3, 3).input = "西".into();
        doc.recalculate();
        pivot_cache::prepare_refresh(&doc, 1, (first + 1, left))
            .unwrap()
            .apply(&mut doc);
        let saved = xlsx::write(&doc).unwrap();
        let table = saved.get(part).unwrap();
        let area =
            crate::model::range(table.child("location").unwrap().attr("ref").unwrap()).unwrap();
        assert_eq!(area, (first, left, last - 1, right));
        let mut reopened = xlsx::read(saved).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].cell(3, 3).unwrap().value, "西");
        assert_eq!(sheets[1].cell(last - 1, right).unwrap().number(), Some(12.));
        assert!(
            sheets[1]
                .cell(last, right)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .matching,
            1
        );
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (first + 1, left))
                .unwrap()
                .has_changes()
        );
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        for row in [3, 4] {
            sheets[0].ensure_cell(row, 3).input = "東".into();
        }
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (first + 1, left))
            .unwrap()
            .apply(&mut reopened);
        let saved = xlsx::write(&reopened).unwrap();
        let table = saved.get(part).unwrap();
        let area =
            crate::model::range(table.child("location").unwrap().attr("ref").unwrap()).unwrap();
        assert_eq!(area, (first, left, last + 1, right));
        let mut reopened = xlsx::read(saved).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(last + 1, right).unwrap().number(), Some(45.));
        let labels = (first + 1..=last)
            .map(|row| sheets[1].cell(row, left).unwrap().value.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(labels, ["甲", "乙", "丙"].into_iter().collect());
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .matching,
            1
        );
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (first + 1, left))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn report_filter_can_save_multiple_explicit_choices() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        for (row, values) in [
            ["分類", "金額", "地域"],
            ["商品", "10", "東"],
            ["商品", "20", "西"],
            ["商品", "30", "北"],
        ]
        .into_iter()
        .enumerate()
        {
            for (column, value) in values.into_iter().enumerate() {
                sheets[0]
                    .ensure_cell(row as u32 + 1, column as u32 + 1)
                    .input = value.into();
            }
        }
        doc.recalculate();
        let mut doc = create_pivot(
            &doc,
            0,
            (1, 1, 4, 3),
            [1, 2],
            None,
            (
                &[(3, Some(PageSelection::Text("東")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&doc).unwrap();
        doc = xlsx::read(package).unwrap();
        doc.recalculate();
        pivot_cache::prepare_page_filter_choices(&doc, 1, (1, 2), 2, vec![2, 0])
            .unwrap()
            .apply(&mut doc);
        let mut saved = xlsx::write(&doc).unwrap();
        let part = "xl/pivotTables/wxele-pivot1.xml";
        let mut table = saved.get(part).unwrap();
        let field = table
            .child_mut("pivotFields")
            .unwrap()
            .elements_mut()
            .nth(2)
            .unwrap();
        assert_eq!(field.attr("multipleItemSelectionAllowed"), Some("1"));
        let hidden = field
            .child("items")
            .unwrap()
            .elements()
            .filter(|item| item.attr("h") == Some("1"))
            .map(|item| item.attr("x").unwrap())
            .collect::<Vec<_>>();
        assert_eq!(hidden, ["1"]);
        field.set("multipleItemSelectionAllowed", " true ");
        for item in field.child_mut("items").unwrap().elements_mut() {
            if item.attr("h") == Some("1") {
                item.set("h", " true ");
            }
        }
        saved.put(part, &table);
        let mut doc = xlsx::read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "(複数の項目)");
        assert_eq!(sheets[1].cell(5, 2).unwrap().number(), Some(40.));
        let tables = pivot_cache::sheet_tables(
            doc.package.as_deref().unwrap(),
            sheets[1].source_part.as_deref().unwrap(),
            &doc.pivot_record_edits,
        )
        .unwrap();
        let filter = &pivot_cache::page_settings(&doc, &tables[0])[0];
        assert_eq!(filter.selected_items, [0, 2]);
        assert!(filter.selected.is_none());
        assert!(
            !pivot_cache::prepare_refresh(&doc, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn long_pivot_caption_preserves_complete_graphemes() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let prefix = "売".repeat(249);
        sheets[0].ensure_cell(1, 1).input = "分類".into();
        sheets[0].ensure_cell(1, 2).input = format!("{prefix}👩‍💻上");
        sheets[0].ensure_cell(2, 1).input = "東".into();
        sheets[0].ensure_cell(2, 2).input = "10".into();
        let mut created = create_pivot(
            &doc,
            0,
            (1, 1, 2, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&created).unwrap();
        let pivot = package.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
        let caption = pivot
            .child("dataFields")
            .unwrap()
            .child("dataField")
            .unwrap()
            .attr("name")
            .unwrap();
        assert_eq!(caption, format!("{prefix} の合計"));
        let mut custom = created.clone();
        if let Content::Sheets(sheets) = &mut custom.content {
            sheets[1].ensure_cell(1, 2).input = "'手入力の見出し".into();
        }
        custom.recalculate();
        pivot_cache::prepare_aggregate_change(&custom, 1, (2, 2), 0, Aggregate::Count)
            .unwrap()
            .apply(&mut custom);
        let Content::Sheets(sheets) = &custom.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "手入力の見出し");

        let rename = pivot_cache::rename_table(&created, 1, (2, 2), "地域別の件数").unwrap();
        created.pivot_record_edits.extend(rename);
        let mut created = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        created.recalculate();
        pivot_cache::prepare_aggregate_change(&created, 1, (2, 2), 0, Aggregate::Count)
            .unwrap()
            .apply(&mut created);
        let saved = xlsx::write(&created).unwrap();
        let pivot = saved.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
        assert_eq!(pivot.attr("name"), Some("地域別の件数"));
        let expected = format!("{prefix} の個数");
        assert_eq!(
            pivot
                .child("dataFields")
                .unwrap()
                .child("dataField")
                .unwrap()
                .attr("name"),
            Some(expected.as_str())
        );
        let mut reopened = xlsx::read(saved).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, expected);
    }

    #[test]
    fn pivot_rejects_canonically_equivalent_headers() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "が".into();
        sheet.ensure_cell(1, 2).input = "か\u{3099}".into();
        sheet.ensure_cell(2, 1).input = "分類".into();
        sheet.ensure_cell(2, 2).input = "10".into();
        let error = create_pivot(
            &doc,
            0,
            (1, 1, 2, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .err()
        .unwrap();
        assert_eq!(error, "各列に異なる見出しを指定してください");

        for invalid in ["売上\u{fffe}", "売上\u{ffff}"] {
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].ensure_cell(1, 2).input = invalid.into();
            let error = create_pivot(
                &doc,
                0,
                (1, 1, 2, 2),
                [1, 2],
                None,
                (&[], PageFilterArrangement::default()),
                Aggregate::Sum,
            )
            .err()
            .unwrap();
            assert_eq!(
                error,
                "すべての列に文字列の見出しが必要です（255 UTF-16 単位以内）"
            );
        }
    }

    #[test]
    fn cross_pivot_filter_switch_updates_sparse_intersections() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, values) in [
            ["部署", "地域", "売上", "期間"],
            ["A", "東", "10", "前"],
            ["A", "西", "4", "前"],
            ["B", "西", "8", "前"],
            ["A", "東", "12", "後"],
            ["B", "東", "7", "後"],
            ["B", "西", "9", "後"],
            ["B", "北", "6", "別"],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, value) in values.into_iter().enumerate() {
                sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
            }
        }
        source.recalculate();
        let created = create_pivot(
            &source,
            0,
            (1, 1, 8, 4),
            [1, 3],
            Some(2),
            (
                &[(4, Some(PageSelection::Text("前")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&created).unwrap();
        let part = "xl/pivotTables/wxele-pivot1.xml";
        let table = package.get(part).unwrap();
        let location = table.child("location").unwrap();
        let reference = location.attr("ref").unwrap().to_owned();
        let (top, left, last, right) = crate::model::range(&reference).unwrap();
        let first = top
            + location
                .attr("firstDataRow")
                .unwrap()
                .parse::<u32>()
                .unwrap();
        let mut doc = xlsx::read(package).unwrap();
        doc.recalculate();
        pivot_cache::prepare_page_filter_change(&doc, 1, (1, 2), 3, Some(1))
            .unwrap()
            .apply(&mut doc);
        let saved = xlsx::write(&doc).unwrap();
        assert_eq!(
            saved
                .get(part)
                .unwrap()
                .child("location")
                .unwrap()
                .attr("ref"),
            Some(reference.as_str())
        );
        let mut doc = xlsx::read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[1];
        assert_eq!(sheet.cell(1, 2).unwrap().value, "後");
        assert_eq!(sheet.cell(first, left + 1).unwrap().number(), Some(12.));
        assert!(
            sheet
                .cell(first, left + 2)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(sheet.cell(first + 1, left + 1).unwrap().number(), Some(7.));
        assert_eq!(sheet.cell(last, right).unwrap().number(), Some(28.));
        assert!(
            !pivot_cache::prepare_refresh(&doc, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
        pivot_cache::prepare_page_filter_change(&doc, 1, (1, 2), 3, None)
            .unwrap()
            .apply(&mut doc);
        let saved = xlsx::write(&doc).unwrap();
        let expanded = saved.get(part).unwrap();
        let reference = expanded.child("location").unwrap().attr("ref").unwrap();
        assert_eq!(
            crate::model::range(reference),
            Some((top, left, last, right + 1))
        );
        let mut doc = xlsx::read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[1];
        assert_eq!(sheet.cell(first - 1, right).unwrap().value, "北");
        assert_eq!(sheet.cell(first, left + 2).unwrap().number(), Some(4.));
        assert!(
            sheet
                .cell(first, right)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(sheet.cell(first + 1, right).unwrap().number(), Some(6.));
        assert_eq!(sheet.cell(last, right + 1).unwrap().number(), Some(56.));
        assert!(
            !pivot_cache::prepare_refresh(&doc, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
        pivot_cache::prepare_page_filter_choices(&doc, 1, (1, 2), 3, vec![0, 2])
            .unwrap()
            .apply(&mut doc);
        pivot_cache::prepare_page_filter_change(&doc, 1, (1, 2), 3, Some(1))
            .unwrap()
            .apply(&mut doc);
        let saved = xlsx::write(&doc).unwrap();
        let contracted = saved.get(part).unwrap();
        let reference = contracted.child("location").unwrap().attr("ref").unwrap();
        assert_eq!(
            crate::model::range(reference),
            Some((top, left, last, right))
        );
        let mut doc = xlsx::read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[1];
        assert_eq!(sheet.cell(1, 2).unwrap().value, "後");
        assert_eq!(sheet.cell(first + 1, left + 1).unwrap().number(), Some(7.));
        assert!(
            sheet
                .cell(first, left + 2)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert!(
            sheet
                .cell(first - 1, right + 1)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(sheet.cell(last, right).unwrap().number(), Some(28.));
        assert!(
            !pivot_cache::prepare_refresh(&doc, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
        pivot_cache::prepare_page_filter_choices(&doc, 1, (1, 2), 3, vec![0, 2])
            .unwrap()
            .apply(&mut doc);
        let saved = xlsx::write(&doc).unwrap();
        let expanded = saved.get(part).unwrap();
        let reference = expanded.child("location").unwrap().attr("ref").unwrap();
        assert_eq!(
            crate::model::range(reference),
            Some((top, left, last, right + 1))
        );
        let mut doc = xlsx::read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[1];
        assert_eq!(sheet.cell(first - 1, right).unwrap().value, "北");
        assert_eq!(sheet.cell(first, left + 2).unwrap().number(), Some(4.));
        assert!(
            sheet
                .cell(first + 1, left + 1)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(sheet.cell(first + 1, right).unwrap().number(), Some(6.));
        assert_eq!(sheet.cell(last, right + 1).unwrap().number(), Some(28.));
        assert!(
            !pivot_cache::prepare_refresh(&doc, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn showing_all_report_items_expands_both_cross_pivot_axes() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, values) in [
            ["部署", "地域", "売上", "期間"],
            ["A", "東", "10", "前"],
            ["B", "東", "8", "前"],
            ["C", "北", "6", "後"],
            ["A", "北", "4", "後"],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, value) in values.into_iter().enumerate() {
                sheets[0].ensure_cell(row as u32 + 1, col as u32 + 1).input = value.into();
            }
        }
        source.recalculate();
        let created = create_pivot(
            &source,
            0,
            (1, 1, 5, 4),
            [1, 3],
            Some(2),
            (
                &[(4, Some(PageSelection::Text("前")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&created).unwrap();
        let part = "xl/pivotTables/wxele-pivot1.xml";
        let table = package.get(part).unwrap();
        let location = table.child("location").unwrap();
        let (top, left, bottom, right) =
            crate::model::range(location.attr("ref").unwrap()).unwrap();
        let mut doc = xlsx::read(package).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(bottom + 1, right + 1).input = "保護する値".into();
        doc.recalculate();
        assert!(pivot_cache::prepare_page_filter_change(&doc, 1, (1, 2), 3, None).is_err());
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(bottom + 1, right + 1).input.clear();
        doc.recalculate();
        pivot_cache::prepare_page_filter_change(&doc, 1, (1, 2), 3, None)
            .unwrap()
            .apply(&mut doc);
        let saved = xlsx::write(&doc).unwrap();
        let expanded = saved.get(part).unwrap();
        let location = expanded.child("location").unwrap();
        assert_eq!(
            crate::model::range(location.attr("ref").unwrap()),
            Some((top, left, bottom + 1, right + 1))
        );
        let mut doc = xlsx::read(saved).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[1];
        assert_eq!(sheet.cell(bottom, left).unwrap().value, "C");
        assert_eq!(sheet.cell(top + 1, right).unwrap().value, "北");
        assert_eq!(sheet.cell(bottom, right).unwrap().number(), Some(6.));
        assert_eq!(sheet.cell(bottom - 2, right).unwrap().number(), Some(4.));
        assert!(
            sheet
                .cell(bottom, left + 1)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(
            sheet.cell(bottom + 1, right + 1).unwrap().number(),
            Some(28.)
        );
        assert!(
            !pivot_cache::prepare_refresh(&doc, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn report_filter_expansion_appends_new_number_labels_in_numeric_order() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, amount, region) in [
            (1, "分類", "金額", "地域"),
            (2, "-5", "7", "東"),
            (3, "-1", "11", "西"),
            (4, "-3", "13", "西"),
        ] {
            for (column, value) in [(1, label), (2, amount), (3, region)] {
                sheets[0].ensure_cell(row, column).input = value.into();
            }
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 3),
            [1, 2],
            None,
            (
                &[(3, Some(PageSelection::Text("東")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        pivot_cache::prepare_page_filter_change(&reopened, 1, (1, 2), 2, None)
            .unwrap()
            .apply(&mut reopened);
        let mut saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        saved.recalculate();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        for (row, label, total) in [(4, -5., 7.), (5, -3., 13.), (6, -1., 11.)] {
            assert_eq!(sheets[1].cell(row, 1).unwrap().number(), Some(label));
            assert_eq!(sheets[1].cell(row, 2).unwrap().number(), Some(total));
        }
        assert!(
            !pivot_cache::prepare_refresh(&saved, 1, (4, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn cross_pivot_orders_times_and_signed_numbers_on_the_axes() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, time, band, amount) in [
            (1, "日時", "区分", "金額"),
            (2, "45000.75", "2", "7"),
            (3, "45000.5", "-1", "11"),
            (4, "45000.25", "-3", "13"),
        ] {
            let cell = sheets[0].ensure_cell(row, 1);
            cell.input = time.into();
            if row > 1 {
                cell.style.number_format = "yyyy-mm-dd hh:mm".into();
            }
            sheets[0].ensure_cell(row, 2).input = band.into();
            sheets[0].ensure_cell(row, 3).input = amount.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 3),
            [1, 3],
            Some(2),
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let pivot = &sheets[1];
        for (offset, (time, band, amount)) in [
            (45000.25, -3., 13.),
            (45000.5, -1., 11.),
            (45000.75, 2., 7.),
        ]
        .into_iter()
        .enumerate()
        {
            let offset = offset as u32;
            assert_eq!(pivot.cell(3 + offset, 1).unwrap().number(), Some(time));
            assert_eq!(pivot.cell(2, 2 + offset).unwrap().number(), Some(band));
            assert_eq!(
                pivot.cell(3 + offset, 2 + offset).unwrap().number(),
                Some(amount)
            );
        }
        sheets[0].ensure_cell(4, 3).input = "17".into();
        reopened.recalculate();
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (3, 2)).unwrap();
        assert!(plan.output[&1].contains(&(3, 2, 17.)));
    }

    #[test]
    fn created_cross_pivot_preserves_sparse_cells_and_refreshes_totals() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, team, region, value) in [
            (1, "部署", "地域", "売上"),
            (2, "A", "東", "10"),
            (3, "A", "西", "4"),
            (4, "B", "西", "8"),
        ] {
            sheets[0].ensure_cell(row, 1).input = team.into();
            sheets[0].ensure_cell(row, 2).input = region.into();
            sheets[0].ensure_cell(row, 3).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 3),
            [1, 3],
            Some(2),
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .matching,
            1
        );
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (3, 2))
                .unwrap()
                .has_changes()
        );
        let detail = pivot_cache::detail_sheet(&reopened, 1, (3, 2)).unwrap();
        assert_eq!(detail.cell(2, 2).unwrap().input, "'東");
        assert!(detail.cell(3, 2).is_none());
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let pivot = &sheets[1];
        assert_eq!(pivot.cell(2, 2).unwrap().value, "東");
        assert!(pivot.cell(4, 2).is_none());
        assert_eq!(pivot.cell(5, 4).unwrap().number(), Some(22.));
        sheets[0].ensure_cell(2, 3).input = "15".into();
        reopened.recalculate();
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (3, 2)).unwrap();
        assert_eq!(
            plan.output[&1],
            [(3, 2, 15.), (3, 4, 19.), (5, 2, 15.), (5, 4, 27.)]
        );
        plan.apply(&mut reopened);
        let mut updated = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        updated.recalculate();
        assert!(
            !pivot_cache::prepare_refresh(&updated, 1, (3, 2))
                .unwrap()
                .has_changes()
        );
        let Content::Sheets(sheets) = &mut updated.content else {
            unreachable!()
        };
        for (col, value) in [(1, "B"), (2, "東"), (3, "6")] {
            sheets[0].ensure_cell(5, col).input = value.into();
        }
        updated.recalculate();
        pivot_cache::prepare_source_range_change(&updated, 1, (3, 2), (1, 1, 5, 3))
            .unwrap()
            .unwrap()
            .apply(&mut updated);
        let mut saved = xlsx::read(xlsx::write(&updated).unwrap()).unwrap();
        saved.recalculate();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(6.));
        assert_eq!(sheets[1].cell(5, 4).unwrap().number(), Some(33.));
        pivot_cache::prepare_source_range_change(&saved, 1, (3, 2), (1, 1, 4, 3))
            .unwrap()
            .unwrap()
            .apply(&mut saved);
        let mut restored = xlsx::read(xlsx::write(&saved).unwrap()).unwrap();
        restored.recalculate();
        let Content::Sheets(sheets) = &restored.content else {
            unreachable!()
        };
        assert!(
            sheets[1]
                .cell(4, 2)
                .is_none_or(|cell| cell.input.is_empty())
        );
        assert_eq!(sheets[1].cell(5, 4).unwrap().number(), Some(27.));

        let Content::Sheets(sheets) = &mut restored.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(5, 2).input = "北".into();
        sheets[1].ensure_cell(4, 5).input = "メモ".into();
        restored.recalculate();
        assert!(
            pivot_cache::prepare_source_range_change(&restored, 1, (3, 2), (1, 1, 5, 3)).is_err()
        );
        let Content::Sheets(sheets) = &mut restored.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(4, 5).input.clear();
        restored.recalculate();
        pivot_cache::prepare_source_range_change(&restored, 1, (3, 2), (1, 1, 5, 3))
            .unwrap()
            .unwrap()
            .apply(&mut restored);
        let mut expanded = xlsx::read(xlsx::write(&restored).unwrap()).unwrap();
        expanded.recalculate();
        let Content::Sheets(sheets) = &expanded.content else {
            unreachable!()
        };
        let pivot = &sheets[1];
        assert_eq!(pivot.cell(2, 4).unwrap().display, "北");
        assert_eq!(pivot.cell(2, 5).unwrap().display, "総計");
        assert!(pivot.cell(3, 4).is_none_or(|cell| cell.input.is_empty()));
        assert_eq!(pivot.cell(4, 4).unwrap().number(), Some(6.));
        assert_eq!(pivot.cell(5, 5).unwrap().number(), Some(33.));
        assert!(
            !pivot_cache::prepare_refresh(&expanded, 1, (3, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn report_filter_preserves_excluded_records_through_xlsx_round_trip() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (index, values) in [
            ["部署", "地域", "区分", "売上"],
            ["B", "西", "対象外", "=1/0"],
            ["A", "東", "対象", "10"],
            ["A", "東", "対象", "4"],
        ]
        .into_iter()
        .enumerate()
        {
            for (column, value) in values.into_iter().enumerate() {
                sheets[0]
                    .ensure_cell(index as u32 + 1, column as u32 + 1)
                    .input = value.into();
            }
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 4),
            [1, 4],
            Some(2),
            (
                &[(3, Some(PageSelection::Text("対象")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let mut package = xlsx::write(&created).unwrap();
        let part = "xl/pivotTables/wxele-pivot1.xml";
        let mut pivot = package.get(part).unwrap();
        let filter = pivot
            .child_mut("pageFields")
            .unwrap()
            .child_mut("pageField")
            .unwrap();
        filter.set("fld", " 2 ");
        filter.set("hier", " -1 ");
        let ordinal = filter.attr("item").unwrap().parse::<usize>().unwrap();
        filter.set("item", &format!(" {ordinal} "));
        let items = pivot
            .child_mut("pivotFields")
            .unwrap()
            .elements_mut()
            .nth(2)
            .unwrap()
            .child_mut("items")
            .unwrap();
        let item = items.elements_mut().nth(ordinal).unwrap();
        let index = format!(" {} ", item.attr("x").unwrap());
        item.set("x", &index);
        package.put(part, &pivot);
        let mut reopened = xlsx::read(package).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        let tables = pivot_cache::sheet_tables(
            reopened.package.as_deref().unwrap(),
            sheets[1].source_part.as_deref().unwrap(),
            &reopened.pivot_record_edits,
        )
        .unwrap();
        let settings = pivot_cache::page_settings(&reopened, &tables[0]);
        assert_eq!(settings[0].selected.as_ref().unwrap().label, "対象");
        assert!(
            settings[0]
                .options
                .iter()
                .any(|option| option.label == "対象外")
        );
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .matching,
            1
        );
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (5, 2))
                .unwrap()
                .has_changes()
        );
        let detail = pivot_cache::detail_sheet(&reopened, 1, (5, 2)).unwrap();
        assert_eq!(detail.cell(2, 3).unwrap().input, "'対象");
        assert_eq!(detail.cell(3, 3).unwrap().input, "'対象");
        assert!(detail.cell(4, 3).is_none());
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "対象");
        assert_eq!(sheets[1].cell(6, 3).unwrap().number(), Some(14.));
        sheets[0].ensure_cell(3, 4).input = "15".into();
        reopened.recalculate();
        assert!(pivot_cache::prepare_refresh(&reopened, 1, (2, 2)).is_err());
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (1, 2)).unwrap();
        assert!(plan.output[&1].contains(&(6, 3, 19.)));
        plan.apply(&mut reopened);
        let package = xlsx::write(&reopened).unwrap();
        let pivot = package.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
        let location = pivot.child("location").unwrap();
        assert_eq!(location.attr("ref"), Some("A3:C6"));
        assert_eq!(location.attr("rowPageCount"), Some("1"));
        assert_eq!(location.attr("colPageCount"), Some("1"));

        let mut with_error = reopened.clone();
        let Content::Sheets(sheets) = &mut with_error.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(3, 4).input = "=1/0".into();
        with_error.recalculate();
        assert!(pivot_cache::prepare_refresh(&with_error, 1, (1, 2)).is_err());
        assert!(
            create_pivot(
                &with_error,
                0,
                (1, 1, 4, 4),
                [1, 4],
                Some(2),
                (
                    &[(3, Some(PageSelection::Text("対象")))],
                    PageFilterArrangement::default(),
                ),
                Aggregate::Sum,
            )
            .is_err()
        );
        let Content::Sheets(sheets) = &with_error.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(6, 3).unwrap().number(), Some(19.));

        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let excluded = sheets[0].ensure_cell(2, 4);
        excluded.input = "80".into();
        excluded.style.number_format = "0%".into();
        for row in [3, 4] {
            sheets[0].ensure_cell(row, 4).style.number_format = "0.00".into();
        }
        let formatted = create_pivot(
            &source,
            0,
            (1, 1, 4, 4),
            [1, 4],
            Some(2),
            (
                &[(3, Some(PageSelection::Text("対象")))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let formatted = xlsx::read(xlsx::write(&formatted).unwrap()).unwrap();
        let Content::Sheets(sheets) = &formatted.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(6, 3).unwrap().style.number_format, "0.00");

        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (index, value) in ["種別", "X", "Y", "X"].into_iter().enumerate() {
            sheets[0].ensure_cell(index as u32 + 1, 5).input = value.into();
        }
        for over_then_down in [false, true] {
            let created = create_pivot(
                &source,
                0,
                (1, 1, 4, 5),
                [1, 4],
                None,
                (
                    &[
                        (5, Some(PageSelection::SourceRows(vec![2]))),
                        (3, Some(PageSelection::Text("対象"))),
                    ],
                    PageFilterArrangement {
                        wrap: 1,
                        over_then_down,
                    },
                ),
                Aggregate::Sum,
            )
            .unwrap();
            let package = xlsx::write(&created).unwrap();
            let pivot = package.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
            let location = pivot.child("location").unwrap();
            assert_eq!(pivot.attr("pageWrap"), Some("1"));
            let (body, rows, columns, second) = if over_then_down {
                assert_eq!(pivot.attr("pageOverThenDown"), Some("1"));
                (4, "2", "1", (2, 1))
            } else {
                (3, "1", "2", (1, 4))
            };
            assert_eq!(
                location.attr("ref"),
                Some(format!("A{body}:B{}", body + 2).as_str())
            );
            assert_eq!(location.attr("rowPageCount"), Some(rows));
            assert_eq!(location.attr("colPageCount"), Some(columns));
            let mut reopened = xlsx::read(package).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert_eq!(sheets[1].cell(1, 1).unwrap().value, "種別");
            assert_eq!(sheets[1].cell(second.0, second.1).unwrap().value, "区分");
            assert_eq!(sheets[1].cell(body + 2, 2).unwrap().number(), Some(4.));
            assert!(
                !pivot_cache::prepare_refresh(&reopened, 1, (second.0, second.1 + 1))
                    .unwrap()
                    .has_changes()
            );
            let detail = pivot_cache::detail_sheet(&reopened, 1, (body + 1, 2)).unwrap();
            assert_eq!(detail.cell(2, 4).unwrap().input, "4");
            assert!(detail.cell(3, 4).is_none());
        }

        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (column, value) in ["A", "東", "対象", "25", "Z"].into_iter().enumerate() {
            sheets[0].ensure_cell(5, column as u32 + 1).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 5, 5),
            [1, 4],
            None,
            (
                &[
                    (5, Some(PageSelection::SourceRows(vec![2, 3, 4]))),
                    (3, Some(PageSelection::Text("対象"))),
                ],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&created).unwrap();
        let pivot = package.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
        let field = pivot
            .child("pivotFields")
            .unwrap()
            .elements()
            .nth(4)
            .unwrap();
        assert_eq!(field.attr("multipleItemSelectionAllowed"), Some("1"));
        assert!(
            field
                .child("items")
                .unwrap()
                .elements()
                .any(|item| item.attr("x") == Some("2") && item.attr("h") == Some("1"))
        );
        let page = pivot
            .child("pageFields")
            .unwrap()
            .elements()
            .next()
            .unwrap();
        assert_eq!(page.attr("fld"), Some("4"));
        assert_eq!(page.attr("item"), None);

        let mut reopened = xlsx::read(package).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "(複数の項目)");
        assert_eq!(sheets[1].cell(6, 2).unwrap().number(), Some(14.));
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (1, 2))
                .unwrap()
                .has_changes()
        );
        let detail = pivot_cache::detail_sheet(&reopened, 1, (5, 2)).unwrap();
        assert_eq!(detail.cell(2, 4).unwrap().input, "10");
        assert_eq!(detail.cell(3, 4).unwrap().input, "4");
        assert!(detail.cell(4, 4).is_none());
    }

    #[test]
    fn report_filter_cell_distinguishes_scalar_types() {
        use crate::date_format::DateSystem;

        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (index, values) in [
            ["部署", "区分", "売上"],
            ["A", "45000", "2"],
            ["A", "'45000", "3"],
            ["A", "45000", "5"],
            ["A", "TRUE", "7"],
            ["A", "'TRUE", "11"],
            ["A", "", "13"],
            ["A", "=1/0", "17"],
            ["A", "'#DIV/0!", "19"],
            ["A", "#DIV/0!（エラー）", "23"],
        ]
        .into_iter()
        .enumerate()
        {
            for (column, value) in values.into_iter().enumerate() {
                sheets[0]
                    .ensure_cell(index as u32 + 1, column as u32 + 1)
                    .input = value.into();
            }
        }
        sheets[0].ensure_cell(4, 2).style.number_format = "yyyy-mm-dd".into();
        let cases = [
            (2, 2.),
            (3, 3.),
            (4, 5.),
            (5, 7.),
            (6, 11.),
            (7, 13.),
            (8, 17.),
            (9, 19.),
            (10, 23.),
        ];
        for (system, row, total) in cases
            .into_iter()
            .map(|(row, total)| (DateSystem::Excel1900, row, total))
            .chain([(DateSystem::Excel1904, 4, 5.)])
        {
            source.date_system = system;
            if system == DateSystem::Excel1904 {
                let Content::Sheets(sheets) = &mut source.content else {
                    unreachable!()
                };
                // 2023-03-15 is 45000 in the 1900 system and 43538 in the 1904 system.
                sheets[0].ensure_cell(4, 2).input = "43538".into();
            }
            let created = create_pivot(
                &source,
                0,
                (1, 1, 10, 3),
                [1, 3],
                None,
                (
                    &[(2, Some(PageSelection::SourceRows(vec![row])))],
                    PageFilterArrangement::default(),
                ),
                Aggregate::Sum,
            )
            .unwrap();
            let mut package = xlsx::write(&created).unwrap();
            if matches!(row, 2 | 4 | 5) {
                let part = "xl/pivotCache/wxele-cache1.xml";
                let mut cache = package.get(part).unwrap();
                let shared = cache
                    .child_mut("cacheFields")
                    .unwrap()
                    .elements_mut()
                    .nth(1)
                    .unwrap()
                    .child_mut("sharedItems")
                    .unwrap();
                let tag = match row {
                    2 => "n",
                    4 => "d",
                    _ => "b",
                };
                let item = shared.child_mut(tag).unwrap();
                let value = item.attr("v").unwrap();
                let value = if row == 5 {
                    " true ".into()
                } else {
                    format!(" {value} ")
                };
                item.set("v", &value);
                package.put(part, &cache);
            }
            let mut reopened = xlsx::read(package).unwrap();
            assert_eq!(reopened.date_system, system);
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert_eq!(
                sheets[1].cell(5, 2).unwrap().number(),
                Some(total),
                "B{row}"
            );
            {
                let tables = pivot_cache::sheet_tables(
                    reopened.package.as_deref().unwrap(),
                    sheets[1].source_part.as_deref().unwrap(),
                    &reopened.pivot_record_edits,
                )
                .unwrap();
                let settings = pivot_cache::page_settings(&reopened, &tables[0]);
                let expected = match row {
                    2 => "45000（数値）",
                    3 => "45000（文字列）",
                    4 => "2023-03-15T00:00:00",
                    5 => "TRUE（論理値）",
                    6 => "TRUE（文字列）",
                    7 => "(空白)",
                    8 => "#DIV/0!（エラー）（2）",
                    9 => "#DIV/0!（文字列）",
                    _ => "#DIV/0!（エラー）",
                };
                assert_eq!(settings[0].selected.as_ref().unwrap().label, expected);
            }
            assert!(
                !pivot_cache::prepare_refresh(&reopened, 1, (4, 2))
                    .unwrap_or_else(|error| panic!("B{row}: {error}"))
                    .has_changes()
            );
            if row == 4 {
                let Content::Sheets(sheets) = &mut reopened.content else {
                    unreachable!()
                };
                let serial = sheets[0].cell(4, 2).unwrap().input.clone();
                let date = sheets[0].ensure_cell(2, 2);
                date.input = serial;
                date.style.number_format = "yyyy-mm-dd".into();
                sheets[0].ensure_cell(4, 3).input = "29".into();
                reopened.recalculate();
                let refresh = pivot_cache::prepare_refresh(&reopened, 1, (4, 2)).unwrap();
                assert!(refresh.has_changes());
                refresh.apply(&mut reopened);

                let mut saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
                saved.recalculate();
                let Content::Sheets(sheets) = &saved.content else {
                    unreachable!()
                };
                assert_eq!(sheets[1].cell(5, 2).unwrap().number(), Some(31.));
                assert!(
                    !pivot_cache::prepare_refresh(&saved, 1, (4, 2))
                        .unwrap()
                        .has_changes()
                );
            }
        }
    }

    #[test]
    fn report_filter_keeps_the_last_instant_before_midnight_separate() {
        let mut source = Document::new(Kind::Spreadsheet);
        source.date_system = crate::date_format::DateSystem::Excel1904;
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        for (row, category, date, amount) in [
            (1, "部署", "日時".into(), "売上"),
            (2, "A", 1_f64.next_down().to_string(), "7"),
            (3, "A", "1".into(), "11"),
        ] {
            sheet.ensure_cell(row, 1).input = category.into();
            let cell = sheet.ensure_cell(row, 2);
            cell.input = date;
            if row > 1 {
                cell.style.number_format = "yyyy-mm-dd hh:mm:ss.000".into();
            }
            sheet.ensure_cell(row, 3).input = amount.into();
        }

        let created = create_pivot(
            &source,
            0,
            (1, 1, 3, 3),
            [1, 3],
            None,
            (
                &[(2, Some(PageSelection::SourceRows(vec![2])))],
                PageFilterArrangement::default(),
            ),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let system = reopened.date_system;
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let label = sheets[1].cell(1, 2).unwrap();
        assert!(
            crate::date_format::format_date(
                label.number().unwrap(),
                &label.style.number_format,
                system,
            )
            .unwrap()
            .starts_with("1904-01-01 23:59:59.")
        );
        assert_eq!(sheets[1].cell(5, 2).unwrap().number(), Some(7.));
        sheets[0].ensure_cell(2, 3).input = "17".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (4, 2))
            .unwrap()
            .apply(&mut reopened);
        let mut saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        saved.recalculate();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(5, 2).unwrap().number(), Some(17.));
        assert!(
            !pivot_cache::prepare_refresh(&saved, 1, (4, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn creates_and_refreshes_pivot_from_one_source_column() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, value) in [(1, "数量"), (2, "2"), (3, "2"), (4, "3")] {
            sheets[0].ensure_cell(row, 1).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 1),
            [1, 1],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&created).unwrap();
        let table = package.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
        let field = table
            .child("pivotFields")
            .unwrap()
            .child("pivotField")
            .unwrap();
        assert_eq!(field.attr("axis"), Some("axisRow"));
        assert_eq!(field.attr("dataField"), Some("1"));
        let mut reopened = xlsx::read(package).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        for (row, expected) in [(2, 4.), (3, 3.), (4, 7.)] {
            assert_eq!(sheets[1].cell(row, 2).unwrap().number(), Some(expected));
        }
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn pivot_text_items_and_headers_keep_escaped_labels_after_refresh_and_save() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let category = "東京🙂\n_x0041_";
        let heading = "地域_x0041_";
        let measure = "売上_x0042_";
        for (row, label, value) in [
            (1, heading, measure),
            (2, category, "2"),
            (3, category, "3"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let pivot = create_pivot(
            &source,
            0,
            (1, 1, 3, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&pivot).unwrap();
        let cache = package.get("xl/pivotCache/wxele-cache1.xml").unwrap();
        let field = cache
            .child("cacheFields")
            .unwrap()
            .child("cacheField")
            .unwrap();
        assert_eq!(field.attr("name"), Some("地域_x005F_x0041_"));
        let items = field.child("sharedItems").unwrap();
        assert_eq!(items.elements().count(), 1);
        assert_eq!(
            items.child("s").unwrap().attr("v"),
            Some("東京🙂_x000A__x005F_x0041_")
        );

        let mut reopened = xlsx::read(package).unwrap();
        reopened.recalculate();
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(3, 2).input = "8".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let mut refreshed = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        refreshed.recalculate();
        let detail = pivot_cache::detail_sheet(&refreshed, 1, (2, 2)).unwrap();
        assert_eq!(
            detail.cell(1, 1).unwrap().input.trim_start_matches('\''),
            heading
        );
        assert_eq!(
            detail.cell(1, 2).unwrap().input.trim_start_matches('\''),
            measure
        );
        let Content::Sheets(sheets) = &refreshed.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 1).unwrap().display, category);
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(10.));
    }

    #[test]
    fn creates_cross_pivot_that_aggregates_its_column_field() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "地域", "数量"),
            (2, "東京", "2"),
            (3, "東京", "2"),
            (4, "東京", "3"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 2),
            [1, 2],
            Some(2),
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        for (column, expected) in [(2, 4.), (3, 3.), (4, 7.)] {
            assert_eq!(sheets[1].cell(3, column).unwrap().number(), Some(expected));
        }
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (3, 2))
                .unwrap()
                .has_changes()
        );
        pivot_cache::prepare_aggregate_change(&reopened, 1, (3, 2), 0, Aggregate::Count)
            .unwrap()
            .apply(&mut reopened);
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(1, 1).unwrap().value, "数量 の個数");
        assert_eq!(sheets[1].cell(1, 2).unwrap().value, "数量");
    }

    #[test]
    fn shared_pivot_field_can_gain_groups_and_be_counted_by_both_tables() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, group, value) in [
            (1, "分類", "集計先"),
            (2, "A", "全体"),
            (3, "A", "全体"),
            (4, "B", "全体"),
        ] {
            sheets[0].ensure_cell(row, 1).input = group.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 2),
            [1, 1],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Count,
        )
        .unwrap();
        let created = create_pivot(
            &created,
            0,
            (1, 1, 4, 2),
            [2, 1],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Count,
        )
        .unwrap();
        let mut package = xlsx::write(&created).unwrap();
        let table = "xl/pivotTables/wxele-pivot1.xml";
        let root = package.get(table).unwrap();
        let second = "xl/pivotTables/wxele-pivot2.xml";
        let mut second_table = package.get(second).unwrap();
        second_table.set("cacheId", root.attr("cacheId").unwrap());
        package.put(second, &second_table);
        let cache = "xl/pivotCache/wxele-cache1.xml";
        let mut definition = package.get(cache).unwrap();
        let second_cache = package.get("xl/pivotCache/wxele-cache2.xml").unwrap();
        let second_shared = second_cache
            .child("cacheFields")
            .unwrap()
            .elements()
            .nth(1)
            .unwrap()
            .child("sharedItems")
            .unwrap()
            .clone();
        definition
            .child_mut("cacheFields")
            .unwrap()
            .elements_mut()
            .nth(1)
            .unwrap()
            .push(second_shared);
        package.put(cache, &definition);
        let mut reopened = xlsx::read(package).unwrap();
        reopened.recalculate();
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );

        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(5, 1).input = "A".into();
        sheets[0].ensure_cell(5, 2).input = "全体".into();
        sheets[0].ensure_cell(6, 1).input = "C".into();
        sheets[0].ensure_cell(6, 2).input = "全体".into();
        reopened.recalculate();
        assert!(
            pivot_cache::prepare_source_range_change(&reopened, 1, (2, 2), (1, 1, 6, 3)).is_err()
        );
        let plan = pivot_cache::prepare_source_range_change(&reopened, 1, (2, 2), (1, 1, 6, 2))
            .unwrap()
            .unwrap();
        plan.apply(&mut reopened);
        let package = xlsx::write(&reopened).unwrap();
        let root = package.get(cache).unwrap();
        assert_eq!(
            root.child("cacheSource")
                .unwrap()
                .child("worksheetSource")
                .unwrap()
                .attr("ref"),
            Some("A1:B6")
        );
        let shared = root
            .child("cacheFields")
            .unwrap()
            .child("cacheField")
            .unwrap()
            .child("sharedItems")
            .unwrap();
        assert_eq!(shared.attr("count"), Some("3"));
        assert_eq!(shared.elements().nth(2).unwrap().attr("v"), Some("C"));
        let mut saved = xlsx::read(package).unwrap();
        saved.recalculate();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(4, 1).unwrap().display, "C");
        for (row, count) in [(2, 3.), (3, 1.), (4, 1.), (5, 5.)] {
            assert_eq!(sheets[1].cell(row, 2).unwrap().number(), Some(count));
        }
        assert_eq!(sheets[2].cell(2, 1).unwrap().display, "全体");
        assert_eq!(sheets[2].cell(2, 2).unwrap().number(), Some(5.));
        assert_eq!(sheets[2].cell(3, 2).unwrap().number(), Some(5.));
        assert!(
            !pivot_cache::prepare_refresh(&saved, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        pivot_cache::prepare_source_range_change(&saved, 2, (2, 2), (1, 1, 5, 2))
            .unwrap()
            .unwrap()
            .apply(&mut saved);
        let mut saved = xlsx::read(xlsx::write(&saved).unwrap()).unwrap();
        saved.recalculate();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(4.));
        assert_eq!(sheets[2].cell(2, 2).unwrap().number(), Some(4.));
        assert_eq!(
            pivot_cache::source_selection(&saved, 1, (2, 2)).unwrap(),
            (0, (1, 1, 5, 2))
        );
    }

    #[test]
    fn created_pivot_refreshes_with_the_selected_aggregate() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "分類", "売上"),
            (2, "A", "10"),
            (3, "A", "備考"),
            (4, "B", ""),
            (5, "B", "TRUE"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        for (aggregate, first, second, total) in [
            (Aggregate::Count, Some(2.), Some(1.), 3.),
            (Aggregate::CountNumbers, Some(1.), Some(0.), 1.),
            (Aggregate::Average, Some(10.), None, 10.),
        ] {
            let created = create_pivot(
                &source,
                0,
                (1, 1, 5, 2),
                [1, 2],
                None,
                (&[], PageFilterArrangement::default()),
                aggregate,
            )
            .unwrap();
            let mut package = xlsx::write(&created).unwrap();
            if aggregate == Aggregate::Average {
                let part = package
                    .parts
                    .keys()
                    .find(|part| part.starts_with("xl/pivotTables/") && part.ends_with(".xml"))
                    .unwrap()
                    .clone();
                let mut pivot = package.get(&part).unwrap();
                let field = pivot
                    .child_mut("dataFields")
                    .unwrap()
                    .child_mut("dataField")
                    .unwrap();
                field.set("fld", " 1 ");
                field.set("subtotal", " average ");
                field.set("showDataAs", " normal ");
                package.put(&part, &pivot);
            }
            let mut reopened = xlsx::read(package).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert_eq!(sheets[1].cell(2, 2).unwrap().number(), first);
            let second_cell = sheets[1].cell(3, 2).unwrap();
            assert_eq!(second_cell.number(), second);
            if second.is_none() {
                assert_eq!(second_cell.value, "#DIV/0!");
            }
            assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(total));
            assert!(
                !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                    .unwrap()
                    .has_changes()
            );
            if aggregate == Aggregate::Average {
                let Content::Sheets(sheets) = &mut reopened.content else {
                    unreachable!()
                };
                sheets[0].ensure_cell(4, 2).input = "20".into();
                reopened.recalculate();
                let plan = pivot_cache::prepare_refresh(&reopened, 1, (3, 2)).unwrap();
                assert_eq!(plan.output[&1], [(3, 2, 20.), (4, 2, 15.)]);
            }
        }
    }

    #[test]
    fn created_deviation_pivot_refreshes_extreme_values_after_reopening() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [(1, "分類", "数値"), (2, "A", "-1e308"), (3, "A", "1e308")]
        {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 3, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Dispersion {
                sample: false,
                deviation: true,
            },
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(1e308));
        sheets[0].ensure_cell(3, 2).input = "0".into();
        reopened.recalculate();
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (2, 2)).unwrap();
        assert_eq!(plan.output[&1], [(2, 2, 5e307), (3, 2, 5e307)]);
    }

    #[test]
    fn created_variance_pivot_preserves_small_differences_after_refresh() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let base = 1_u64 << 52;
        sheets[0].ensure_cell(1, 1).input = "分類".into();
        sheets[0].ensure_cell(1, 2).input = "数値".into();
        for (row, label, offset) in [(2, "A", 0), (3, "A", 1), (4, "B", 2)] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = (base + offset).to_string();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Dispersion {
                sample: false,
                deviation: false,
            },
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let total = sheets[1].cell(4, 2).unwrap().number().unwrap();
        assert!((total - 2. / 3.).abs() < 1e-14);
        sheets[0].ensure_cell(4, 2).input = (base + 4).to_string();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        let total = sheets[1].cell(4, 2).unwrap().number().unwrap();
        assert!((total - 26. / 9.).abs() < 1e-14);
    }

    #[test]
    fn created_sum_pivot_retains_finite_total_after_group_overflow() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "分類", "数値"),
            (2, "A", "1e308"),
            (3, "A", "1e308"),
            (4, "A", "4"),
            (5, "B", "-1e308"),
            (6, "B", "-1e308"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 6, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let verify = |doc: &Document, total| {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            for row in [2, 3] {
                let cell = sheets[1].cell(row, 2).unwrap();
                assert_eq!((cell.value_type, cell.value.as_str()), (16, "#NUM!"));
            }
            assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(total));
        };
        verify(&reopened, 4.);
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(4, 2).input = "8".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        verify(&saved, 8.);
    }

    #[test]
    fn created_product_pivot_refreshes_large_intermediate_values_after_reopening() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "分類", "数値"),
            (2, "A", "1e308"),
            (3, "A", "2"),
            (4, "A", "0.25"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Product,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(5e307));
        sheets[0].ensure_cell(4, 2).input = "0.5".into();
        reopened.recalculate();
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (2, 2)).unwrap();
        assert_eq!(plan.output[&1], [(2, 2, 1e308), (3, 2, 1e308)]);
        plan.apply(&mut reopened);

        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(4, 2).input = "1".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let mut reopened = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let cell = sheets[1].cell(2, 2).unwrap();
        assert_eq!((cell.value_type, cell.value.as_str()), (16, "#NUM!"));
        sheets[0].ensure_cell(4, 2).input = "0.25".into();
        reopened.recalculate();
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (2, 2)).unwrap();
        assert_eq!(plan.output[&1], [(2, 2, 5e307), (3, 2, 5e307)]);
    }

    #[test]
    fn created_pivot_percentage_recovers_from_numeric_error_after_reopening() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "分類", "数値"),
            (2, "A", "1e308"),
            (3, "B", "-1e308"),
            (4, "C", "1e-308"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 4, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut opened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        opened.recalculate();
        pivot_cache::prepare_display_change(
            &opened,
            1,
            (2, 2),
            0,
            pivot_cache::DisplayMode::GrandPercent,
        )
        .unwrap()
        .apply(&mut opened);
        let mut reopened = xlsx::read(xlsx::write(&opened).unwrap()).unwrap();
        reopened.recalculate();
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let cell = sheets[1].cell(2, 2).unwrap();
        assert_eq!((cell.value_type, cell.value.as_str()), (16, "#NUM!"));
        sheets[0].ensure_cell(4, 2).input = "1e307".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(10.));
    }

    #[test]
    fn created_pivot_grand_percentage_uses_overflowing_sums_after_reopening() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "分類", "数値"),
            (2, "A", "1e308"),
            (3, "A", "1e308"),
            (4, "B", "1e308"),
            (5, "B", "1e308"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let mut created = create_pivot(
            &source,
            0,
            (1, 1, 5, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        pivot_cache::prepare_display_change(
            &created,
            1,
            (2, 2),
            0,
            pivot_cache::DisplayMode::GrandPercent,
        )
        .unwrap()
        .apply(&mut created);
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(0.5));
        assert_eq!(sheets[1].cell(3, 2).unwrap().number(), Some(0.5));
        sheets[0].ensure_cell(5, 2).input = "0".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        for (row, expected) in [(2, 2. / 3.), (3, 1. / 3.), (4, 1.)] {
            let value = sheets[1].cell(row, 2).unwrap().number().unwrap();
            assert!((value - expected).abs() < 1e-14);
        }
    }

    #[test]
    fn tiny_pivot_values_detect_manual_overwrites() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, group, value) in [(1, "分類", "数値"), (2, "A", "1e-200")] {
            sheets[0].ensure_cell(row, 1).input = group.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let mut created = create_pivot(
            &source,
            0,
            (1, 1, 2, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let Content::Sheets(sheets) = &mut created.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(2, 2).input = "3e-200".into();
        sheets[1].ensure_cell(2, 2).input = "2e-200".into();
        created.recalculate();
        assert!(pivot_cache::prepare_refresh(&created, 1, (2, 2)).is_err());
        let Content::Sheets(sheets) = &mut created.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(2, 2).input = "0".into();
        created.recalculate();
        assert!(pivot_cache::prepare_refresh(&created, 1, (2, 2)).is_err());
    }

    #[test]
    fn pivot_refresh_detects_adjacent_subnormal_manual_edit() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [(1, "分類", "数値"), (2, "A", "5e-324")] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 2, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(2, 2).input = "1e-323".into();
        reopened.recalculate();
        assert!(pivot_cache::prepare_refresh(&reopened, 1, (2, 2)).is_err());
    }

    #[test]
    fn created_average_pivot_preserves_ratios_of_underflowing_averages() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, group, value) in [
            (1, "分類", "数値"),
            (2, "A", "5e-324"),
            (3, "A", "0"),
            (4, "B", "5e-324"),
            (5, "B", "0"),
        ] {
            sheets[0].ensure_cell(row, 1).input = group.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let mut created = create_pivot(
            &source,
            0,
            (1, 1, 5, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Average,
        )
        .unwrap();
        pivot_cache::prepare_display_change(
            &created,
            1,
            (2, 2),
            0,
            pivot_cache::DisplayMode::GrandPercent,
        )
        .unwrap()
        .apply(&mut created);
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(1.));
        assert_eq!(sheets[1].cell(3, 2).unwrap().number(), Some(1.));
        sheets[0].ensure_cell(4, 2).input = "1e-323".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        for (row, expected) in [(2, 2. / 3.), (3, 4. / 3.), (4, 1.)] {
            assert!((sheets[1].cell(row, 2).unwrap().number().unwrap() - expected).abs() < 1e-14);
        }
    }

    #[test]
    fn created_variance_pivot_preserves_ratios_of_underflowing_variances() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "分類", "数値"),
            (2, "A", "-1e-200"),
            (3, "A", "1e-200"),
            (4, "B", "-1e-200"),
            (5, "B", "1e-200"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let mut created = create_pivot(
            &source,
            0,
            (1, 1, 5, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Dispersion {
                sample: false,
                deviation: false,
            },
        )
        .unwrap();
        pivot_cache::prepare_display_change(
            &created,
            1,
            (2, 2),
            0,
            pivot_cache::DisplayMode::GrandPercent,
        )
        .unwrap()
        .apply(&mut created);
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert!((sheets[1].cell(2, 2).unwrap().number().unwrap() - 1.).abs() < 1e-14);
        sheets[0].ensure_cell(4, 2).input = "-2e-200".into();
        sheets[0].ensure_cell(5, 2).input = "2e-200".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        for (row, expected) in [(2, 0.4), (3, 1.6), (4, 1.)] {
            let value = sheets[1].cell(row, 2).unwrap().number().unwrap();
            assert!((value - expected).abs() < 1e-14);
        }
    }

    #[test]
    fn created_product_pivot_preserves_ratios_of_underflowing_products() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "分類", "数値"),
            (2, "A", "1e-200"),
            (3, "A", "1e-200"),
            (4, "B", "2"),
            (5, "B", "2"),
        ] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let mut created = create_pivot(
            &source,
            0,
            (1, 1, 5, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Product,
        )
        .unwrap();
        pivot_cache::prepare_display_change(
            &created,
            1,
            (2, 2),
            0,
            pivot_cache::DisplayMode::GrandPercent,
        )
        .unwrap()
        .apply(&mut created);
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(0.25));
        assert_eq!(sheets[1].cell(3, 2).unwrap().value, "#NUM!");
        assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(1.));
        sheets[0].ensure_cell(5, 2).input = "4".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(2, 2).unwrap().number(), Some(0.125));
        assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(1.));
    }

    #[test]
    fn created_pivot_index_recovers_from_numeric_error_after_reopening() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, group, column, value) in [
            (1, "分類", "区分", "数値"),
            (2, "A", "X", "1e308"),
            (3, "A", "Y", "-1e308"),
            (4, "A", "Y", "1e-308"),
            (5, "B", "Y", "1e308"),
        ] {
            for (col, input) in [(1, group), (2, column), (3, value)] {
                sheets[0].ensure_cell(row, col).input = input.into();
            }
        }
        let mut created = create_pivot(
            &source,
            0,
            (1, 1, 5, 3),
            [1, 3],
            Some(2),
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        pivot_cache::prepare_display_change(
            &created,
            1,
            (3, 2),
            0,
            pivot_cache::DisplayMode::Index,
        )
        .unwrap()
        .apply(&mut created);
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let cell = sheets[1].cell(3, 2).unwrap();
        assert_eq!((cell.value_type, cell.value.as_str()), (16, "#NUM!"));
        sheets[0].ensure_cell(4, 3).input = "1e307".into();
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (3, 2))
            .unwrap()
            .apply(&mut reopened);
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        let index = sheets[1].cell(3, 2).unwrap().number().unwrap();
        assert!((index - 11.).abs() < 1e-12);

        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        for row in 2..=5 {
            sheets[0].ensure_cell(row, 3).input = "1e308".into();
        }
        reopened.recalculate();
        pivot_cache::prepare_refresh(&reopened, 1, (3, 2))
            .unwrap()
            .apply(&mut reopened);
        let mut saved = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        saved.recalculate();
        let Content::Sheets(sheets) = &saved.content else {
            unreachable!()
        };
        let index = sheets[1].cell(3, 2).unwrap().number().unwrap();
        assert!((index - 4. / 3.).abs() < 1e-14);
        assert!(
            !pivot_cache::prepare_refresh(&saved, 1, (3, 2))
                .unwrap()
                .has_changes()
        );
    }

    #[test]
    fn created_pivot_keeps_typed_categories_separate() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.ensure_cell(1, 1).input = "分類".into();
        sheet.ensure_cell(1, 2).input = "金額".into();
        for (offset, label) in [
            "",
            "'(空白)",
            "'1",
            "'TRUE",
            "1",
            "45292.5",
            "45292.5",
            "TRUE",
        ]
        .into_iter()
        .enumerate()
        {
            let row = offset as u32 + 2;
            sheet.ensure_cell(row, 1).input = label.into();
            sheet.ensure_cell(row, 2).input = (offset + 1).to_string();
        }
        for row in [6, 8] {
            sheet.ensure_cell(row, 1).style.number_format = "[>=100]yyyy年m月d日 hh:mm:ss;0".into();
        }
        let created = create_pivot(
            &source,
            0,
            (1, 1, 9, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&created).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        let pivot = &sheets[1];
        for row in 2..=9 {
            assert_eq!(
                pivot.cell(row, 2).unwrap().number(),
                Some(f64::from(row - 1))
            );
        }
        assert_eq!(pivot.cell(2, 1).unwrap().value, "(空白)");
        assert_eq!(pivot.cell(3, 1).unwrap().value, "(空白)");
        assert_eq!(pivot.cell(4, 1).unwrap().value_type, 2);
        assert_eq!(pivot.cell(6, 1).unwrap().number(), Some(1.));
        assert_eq!(pivot.cell(7, 1).unwrap().style.number_format, "General");
        assert!(crate::date_format::is_calendar_format(
            &pivot.cell(8, 1).unwrap().style.number_format
        ));
        assert_eq!(pivot.cell(9, 1).unwrap().value_type, 4);
        let blank = pivot_cache::detail_sheet(&reopened, 1, (2, 2)).unwrap();
        let literal = pivot_cache::detail_sheet(&reopened, 1, (3, 2)).unwrap();
        assert!(blank.cell(2, 1).is_none());
        assert_eq!(literal.cell(2, 1).unwrap().input, "'(空白)");
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(8, 2).input = "10".into();
        reopened.recalculate();
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (8, 2)).unwrap();
        assert_eq!(plan.output[&1], [(8, 2, 10.), (10, 2, 39.)]);
    }

    #[test]
    fn totals_do_not_activate_a_calendar_section_in_the_source_format() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, 1).input = "分類".into();
        sheets[0].ensure_cell(1, 2).input = "金額".into();
        for row in 2..=3 {
            sheets[0].ensure_cell(row, 1).input = "東".into();
            let cell = sheets[0].ensure_cell(row, 2);
            cell.input = "60".into();
            cell.style.number_format = "[>=100]yyyy年m月d日;0".into();
        }
        let pivot = create_pivot(
            &doc,
            0,
            (1, 1, 3, 2),
            [1, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let mut reopened = xlsx::read(xlsx::write(&pivot).unwrap()).unwrap();
        reopened.recalculate();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        let total = sheets[1].cell(3, 2).unwrap();
        assert_eq!(total.number(), Some(120.));
        assert_eq!(total.style.number_format, "General");
    }

    #[test]
    fn saves_custom_currency_format_on_pivot_values_and_totals() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        let currency = "\"円\"#,##0.00";
        for (row, label, amount) in [(1, "地域", "売上"), (2, "東", "4"), (3, "西", "8")] {
            sheets[0].ensure_cell(row, 1).input = label.into();
            let cell = sheets[0].ensure_cell(row, 2);
            cell.input = amount.into();
            if row > 1 {
                cell.style.number_format = currency.into();
            }
        }
        for (aggregate, expected) in [
            (Aggregate::Sum, currency),
            (Aggregate::Count, "0"),
            (Aggregate::Product, currency),
            (
                Aggregate::Dispersion {
                    sample: false,
                    deviation: true,
                },
                currency,
            ),
        ] {
            let pivot = create_pivot(
                &source,
                0,
                (1, 1, 3, 2),
                [1, 2],
                None,
                (&[], PageFilterArrangement::default()),
                aggregate,
            )
            .unwrap();
            let saved = xlsx::write(&pivot).unwrap();
            let table = saved.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
            let id = table
                .child("dataFields")
                .unwrap()
                .child("dataField")
                .unwrap()
                .attr("numFmtId")
                .unwrap();
            if aggregate.uses_source_number_format() {
                let styles = saved.get("xl/styles.xml").unwrap();
                assert!(styles.child("numFmts").unwrap().elements().any(|format| {
                    format.attr("numFmtId") == Some(id)
                        && format.attr("formatCode") == Some(currency)
                }));
            }
            let mut reopened = xlsx::read(saved).unwrap();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            for row in 2..=4 {
                assert_eq!(
                    sheets[1].cell(row, 2).unwrap().style.number_format,
                    expected
                );
            }
            let expected_total = match aggregate {
                Aggregate::Product => Some(32.),
                Aggregate::Dispersion {
                    deviation: true, ..
                } => Some(2.),
                _ => None,
            };
            if let Some(expected) = expected_total {
                assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(expected));
            }
            let mut engine = crate::layout::TextEngine::default();
            let mut printed_text = |doc: &Document| {
                let pages = crate::layout::print_pages_for(
                    doc,
                    &mut engine,
                    crate::layout::PrintScope::Sheet(1),
                )
                .unwrap();
                assert_eq!(pages.len(), 1);
                pages[0]
                    .draws
                    .iter()
                    .filter_map(|draw| match draw {
                        crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            };
            let printed = printed_text(&reopened);
            assert_eq!(printed, printed_text(&pivot));
            let expected_total = match aggregate {
                Aggregate::Sum => "円12.00",
                Aggregate::Count => "2",
                Aggregate::Product => "円32.00",
                Aggregate::Dispersion { .. } => "円2.00",
                _ => unreachable!(),
            };
            assert!(printed.ends_with(expected_total), "{printed}");
            if aggregate == Aggregate::Sum {
                let mut variance = reopened.clone();
                pivot_cache::prepare_aggregate_change(
                    &variance,
                    1,
                    (2, 2),
                    0,
                    Aggregate::Dispersion {
                        sample: false,
                        deviation: false,
                    },
                )
                .unwrap()
                .apply(&mut variance);
                let mut variance = xlsx::read(xlsx::write(&variance).unwrap()).unwrap();
                variance.recalculate();
                let Content::Sheets(sheets) = &variance.content else {
                    unreachable!()
                };
                let total = sheets[1].cell(4, 2).unwrap();
                assert_eq!(total.style.number_format, "General");
                assert_eq!(total.number(), Some(4.));
                pivot_cache::prepare_aggregate_change(&variance, 1, (2, 2), 0, Aggregate::Sum)
                    .unwrap()
                    .apply(&mut variance);
                let Content::Sheets(sheets) = &variance.content else {
                    unreachable!()
                };
                assert_eq!(sheets[1].cell(4, 2).unwrap().style.number_format, currency);
                let mut ratios = reopened.clone();
                let Content::Sheets(sheets) = &mut ratios.content else {
                    unreachable!()
                };
                sheets[1].ensure_cell(3, 2).style.number_format = "0.000%".into();
                pivot_cache::prepare_display_change(
                    &ratios,
                    1,
                    (2, 2),
                    0,
                    pivot_cache::DisplayMode::GrandPercent,
                )
                .unwrap()
                .apply(&mut ratios);
                let mut ratios = xlsx::read(xlsx::write(&ratios).unwrap()).unwrap();
                ratios.recalculate();
                let Content::Sheets(sheets) = &ratios.content else {
                    unreachable!()
                };
                assert_eq!(sheets[1].cell(2, 2).unwrap().style.number_format, "0.00%");
                assert_eq!(sheets[1].cell(3, 2).unwrap().style.number_format, "0.000%");
                assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(1.));
                let print = crate::layout::pages_for(
                    &ratios,
                    &mut crate::layout::TextEngine::default(),
                    crate::layout::PrintScope::Sheet(1),
                )
                .unwrap();
                assert_eq!(print.len(), 1);
                let printed: String = print[0]
                    .draws
                    .iter()
                    .filter_map(|draw| match draw {
                        crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect();
                for expected in ["33.33%", "66.667%", "100.00%"] {
                    assert!(printed.contains(expected), "{expected}: {printed}");
                }
                let part = "xl/pivotCache/wxele-cache1.xml";
                let package = std::sync::Arc::make_mut(ratios.package.as_mut().unwrap());
                let pivot_part = package
                    .parts
                    .keys()
                    .find(|path| path.starts_with("xl/pivotTables/") && path.ends_with(".xml"))
                    .unwrap()
                    .clone();
                let mut pivot = package.get(&pivot_part).unwrap();
                pivot
                    .child_mut("dataFields")
                    .unwrap()
                    .child_mut("dataField")
                    .unwrap()
                    .set("numFmtId", " 010 ");
                package.put(&pivot_part, &pivot);
                let cache = package.get(part).unwrap();
                let cached_id = cache
                    .child("cacheFields")
                    .unwrap()
                    .elements()
                    .nth(1)
                    .unwrap()
                    .attr("numFmtId")
                    .unwrap();
                let styles = package.get("xl/styles.xml").unwrap();
                assert!(styles.child("numFmts").unwrap().elements().any(|format| {
                    format.attr("numFmtId") == Some(cached_id)
                        && format.attr("formatCode") == Some(currency)
                }));
                let fresh_currency = "\"円\"#,##0.000";
                let Content::Sheets(sheets) = &mut ratios.content else {
                    unreachable!()
                };
                for row in 2..=3 {
                    sheets[0].ensure_cell(row, 2).style.number_format = fresh_currency.into();
                }
                sheets[0].ensure_cell(2, 2).input = "6".into();
                ratios.recalculate();
                pivot_cache::prepare_display_change(
                    &ratios,
                    1,
                    (2, 2),
                    0,
                    pivot_cache::DisplayMode::Normal,
                )
                .unwrap()
                .apply(&mut ratios);
                let second_format = "0.000000";
                let Content::Sheets(sheets) = &mut ratios.content else {
                    unreachable!()
                };
                let extra = sheets[0].ensure_cell(2, 4);
                extra.input = "5".into();
                extra.style.number_format = second_format.into();
                let saved = xlsx::write(&ratios).unwrap();
                let styles = saved.get("xl/styles.xml").unwrap();
                let entries = styles.child("numFmts").unwrap();
                let ids: Vec<_> = entries
                    .elements()
                    .map(|entry| entry.attr("numFmtId").unwrap())
                    .collect();
                assert_eq!(ids.len(), ids.iter().collect::<BTreeSet<_>>().len());
                let table = saved.get("xl/pivotTables/wxele-pivot1.xml").unwrap();
                let field = table
                    .child("dataFields")
                    .unwrap()
                    .child("dataField")
                    .unwrap();
                assert!(entries.elements().any(|entry| {
                    entry.attr("numFmtId") == field.attr("numFmtId")
                        && entry.attr("formatCode") == Some(fresh_currency)
                }));
                let cache = saved.get(part).unwrap();
                let cached_field = cache
                    .child("cacheFields")
                    .unwrap()
                    .elements()
                    .nth(1)
                    .unwrap();
                assert_eq!(cached_field.attr("numFmtId"), field.attr("numFmtId"));
                let mut normal = xlsx::read(saved).unwrap();
                normal.recalculate();
                let Content::Sheets(sheets) = &normal.content else {
                    unreachable!()
                };
                assert_eq!(
                    sheets[1].cell(4, 2).unwrap().style.number_format,
                    fresh_currency
                );
                assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(14.));
                assert!(printed_text(&normal).ends_with("円14.000"));
                assert_eq!(
                    sheets[0].cell(2, 4).unwrap().style.number_format,
                    second_format
                );
                let Content::Sheets(sheets) = &mut normal.content else {
                    unreachable!()
                };
                sheets[0].ensure_cell(2, 2).input = "9".into();
                normal.recalculate();
                let detail = pivot_cache::detail_sheet(&normal, 1, (2, 2)).unwrap();
                let cached = detail.cell(2, 2).unwrap();
                assert_eq!(cached.input, "6");
                assert_eq!(cached.style.number_format, fresh_currency);
                let mut indices = reopened.clone();
                pivot_cache::prepare_display_change(
                    &indices,
                    1,
                    (2, 2),
                    0,
                    pivot_cache::DisplayMode::Index,
                )
                .unwrap()
                .apply(&mut indices);
                let mut indices = xlsx::read(xlsx::write(&indices).unwrap()).unwrap();
                indices.recalculate();
                let Content::Sheets(sheets) = &indices.content else {
                    unreachable!()
                };
                assert_eq!(sheets[1].cell(4, 2).unwrap().style.number_format, "General");
                assert_eq!(sheets[1].cell(4, 2).unwrap().number(), Some(1.));
                pivot_cache::prepare_display_change(
                    &indices,
                    1,
                    (2, 2),
                    0,
                    pivot_cache::DisplayMode::Normal,
                )
                .unwrap()
                .apply(&mut indices);
                let Content::Sheets(sheets) = &indices.content else {
                    unreachable!()
                };
                assert_eq!(sheets[1].cell(4, 2).unwrap().style.number_format, currency);
                let Content::Sheets(sheets) = &mut reopened.content else {
                    unreachable!()
                };
                sheets[1].ensure_cell(3, 2).style.number_format = "000".into();
                pivot_cache::prepare_aggregate_change(&reopened, 1, (2, 2), 0, Aggregate::Count)
                    .unwrap()
                    .apply(&mut reopened);
                let mut changed = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
                changed.recalculate();
                let Content::Sheets(sheets) = &changed.content else {
                    unreachable!()
                };
                for (row, count) in [(2, 1.), (3, 1.), (4, 2.)] {
                    let cell = sheets[1].cell(row, 2).unwrap();
                    assert_eq!(cell.style.number_format, if row == 3 { "000" } else { "0" });
                    assert_eq!(cell.number(), Some(count));
                }
                let mut deviation = changed.clone();
                pivot_cache::prepare_aggregate_change(
                    &deviation,
                    1,
                    (2, 2),
                    0,
                    Aggregate::Dispersion {
                        sample: false,
                        deviation: true,
                    },
                )
                .unwrap()
                .apply(&mut deviation);
                let mut deviation = xlsx::read(xlsx::write(&deviation).unwrap()).unwrap();
                deviation.recalculate();
                let Content::Sheets(sheets) = &deviation.content else {
                    unreachable!()
                };
                let total = sheets[1].cell(4, 2).unwrap();
                assert_eq!(total.number(), Some(2.));
                assert_eq!(total.style.number_format, currency);
                assert_eq!(sheets[1].cell(3, 2).unwrap().style.number_format, "000");
                pivot_cache::prepare_aggregate_change(&changed, 1, (2, 2), 0, Aggregate::Sum)
                    .unwrap()
                    .apply(&mut changed);
                let mut restored = xlsx::read(xlsx::write(&changed).unwrap()).unwrap();
                restored.recalculate();
                let Content::Sheets(sheets) = &restored.content else {
                    unreachable!()
                };
                for (row, sum) in [(2, 4.), (3, 8.), (4, 12.)] {
                    let cell = sheets[1].cell(row, 2).unwrap();
                    assert_eq!(
                        cell.style.number_format,
                        if row == 3 { "000" } else { currency }
                    );
                    assert_eq!(cell.number(), Some(sum));
                }
            }
        }
    }

    #[test]
    fn creates_a_pivot_that_refreshes_after_xlsx_roundtrip() {
        let mut source = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut source.content else {
            unreachable!()
        };
        for (row, label, value) in [
            (1, "部署", "売上"),
            (2, "東京", "10"),
            (3, "大阪", "4"),
            (4, "東京", "5"),
        ] {
            sheets[0].ensure_cell(row, 4).input = label.into();
            sheets[0].ensure_cell(row, 2).input = value.into();
        }
        let heading = sheets[0].ensure_cell(1, 1);
        heading.input = "地域".into();
        heading.original_input = Some(heading.input.clone());
        heading.phonetic_text = Some("ちいき".into());
        heading.show_phonetic = true;
        heading.phonetic_edited = true;
        sheets[0].ensure_cell(1, 3).input = "計上日".into();
        let region = sheets[0].ensure_cell(2, 1);
        region.input = "東日本".into();
        region.original_input = Some(region.input.clone());
        region.phonetic_text = Some("ひがしにほん".into());
        region.show_phonetic = true;
        region.phonetic_edited = true;
        for row in 2..=4 {
            sheets[0].ensure_cell(row, 2).style.number_format = "0.00".into();
        }
        let date = sheets[0].ensure_cell(2, 3);
        date.input = "45292.5".into();
        date.style.number_format = "yyyy-mm-dd hh:mm:ss".into();
        assert!(
            create_pivot(
                &source,
                0,
                (1, 1, 4, 4),
                [4, 2],
                Some(4),
                (&[], PageFilterArrangement::default()),
                Aggregate::Sum
            )
            .is_err()
        );
        assert!(
            create_pivot(
                &source,
                0,
                (1, 1, 4, 4),
                [4, 5],
                None,
                (&[], PageFilterArrangement::default()),
                Aggregate::Sum
            )
            .is_err()
        );
        let pivot = create_pivot(
            &source,
            0,
            (1, 1, 4, 4),
            [4, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let package = xlsx::write(&pivot).unwrap();
        let cache = package.get("xl/pivotCache/wxele-cache1.xml").unwrap();
        let measure = cache
            .child("cacheFields")
            .unwrap()
            .elements()
            .nth(1)
            .unwrap()
            .child("sharedItems")
            .unwrap();
        assert_eq!(measure.attr("minValue"), Some("4"));
        assert_eq!(measure.attr("maxValue"), Some("10"));
        assert_eq!(measure.attr("containsInteger"), Some("1"));
        let mut reopened = xlsx::read(package).unwrap();
        reopened.recalculate();
        let mut colliding = reopened.clone();
        let package = std::sync::Arc::make_mut(colliding.package.as_mut().unwrap());
        let part = "xl/pivotTables/wxele-pivot1.xml";
        let mut table = package.get(part).unwrap();
        table.set("name", "wxelepivot2");
        package.put(part, &table);
        let second = create_pivot(
            &colliding,
            0,
            (1, 1, 4, 4),
            [4, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let saved = xlsx::write(&second).unwrap();
        assert_eq!(saved.get(part).unwrap().attr("name"), Some("wxelepivot2"));
        assert_eq!(
            saved
                .get("xl/pivotTables/wxele-pivot2.xml")
                .unwrap()
                .attr("name"),
            Some("WxelePivot3")
        );
        let package = std::sync::Arc::make_mut(colliding.package.as_mut().unwrap());
        let mut workbook = package.get(WORKBOOK).unwrap();
        workbook
            .child_mut("pivotCaches")
            .unwrap()
            .child_mut("pivotCache")
            .unwrap()
            .set("cacheId", " 4294967295 ");
        package.put(WORKBOOK, &workbook);
        let mut table = package.get(part).unwrap();
        table.set("cacheId", " 4294967295 ");
        package.put(part, &table);
        let second = create_pivot(
            &colliding,
            0,
            (1, 1, 4, 4),
            [4, 2],
            None,
            (&[], PageFilterArrangement::default()),
            Aggregate::Sum,
        )
        .unwrap();
        let saved = xlsx::write(&second).unwrap();
        assert_eq!(
            saved.get(part).unwrap().attr("cacheId"),
            Some(" 4294967295 ")
        );
        assert_eq!(
            saved
                .get("xl/pivotTables/wxele-pivot2.xml")
                .unwrap()
                .attr("cacheId"),
            Some("1")
        );
        let mut with_two_pivots = xlsx::read(saved).unwrap();
        with_two_pivots.recalculate();
        assert!(
            !pivot_cache::prepare_refresh(&with_two_pivots, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        let package = std::sync::Arc::make_mut(with_two_pivots.package.as_mut().unwrap());
        let mut workbook = package.get(WORKBOOK).unwrap();
        let caches = workbook.child_mut("pivotCaches").unwrap();
        let mut duplicate = caches.elements().nth(1).unwrap().clone();
        duplicate.set("cacheId", "4294967295");
        caches.push(duplicate);
        package.put(WORKBOOK, &workbook);
        let Content::Sheets(sheets) = &with_two_pivots.content else {
            unreachable!()
        };
        let tables = pivot_cache::sheet_tables(
            package,
            sheets[1].source_part.as_deref().unwrap(),
            &with_two_pivots.pivot_record_edits,
        )
        .unwrap();
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].name, "wxelepivot2");
        assert!(tables[0].source.is_none());
        assert!(
            !pivot_cache::prepare_refresh(&with_two_pivots, 2, (2, 2))
                .unwrap()
                .has_changes()
        );
        let expected = "ピボットキャッシュ番号が重複しています";
        assert_eq!(
            pivot_cache::prepare_refresh(&with_two_pivots, 1, (2, 2))
                .err()
                .as_deref(),
            Some(expected)
        );
        assert_eq!(
            pivot_cache::prepare_refresh_all(&with_two_pivots)
                .err()
                .as_deref(),
            Some(expected)
        );
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .matching,
            1
        );
        assert!(
            !pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
        let detail = pivot_cache::detail_sheet(&reopened, 1, (3, 2)).unwrap();
        let heading = detail.cell(1, 1).unwrap();
        assert_eq!(heading.input, "'地域");
        assert!(heading.shows_current_phonetic());
        assert_eq!(heading.phonetic_text.as_deref(), Some("ちいき"));
        assert_eq!(detail.cell(2, 1).unwrap().input, "'東日本");
        let region = detail.cell(2, 1).unwrap();
        assert!(region.shows_current_phonetic());
        assert_eq!(region.phonetic_text.as_deref(), Some("ひがしにほん"));
        assert_eq!(detail.cell(2, 3).unwrap().input, "45292.5");
        assert!(detail.cell(3, 1).is_none());
        let mut with_detail = reopened.clone();
        let Content::Sheets(sheets) = &mut with_detail.content else {
            unreachable!()
        };
        sheets.push(detail);
        let with_detail = xlsx::read(xlsx::write(&with_detail).unwrap()).unwrap();
        let Content::Sheets(sheets) = &with_detail.content else {
            unreachable!()
        };
        let heading = sheets.last().unwrap().cell(1, 1).unwrap();
        assert!(heading.shows_current_phonetic());
        assert_eq!(heading.phonetic_text.as_deref(), Some("ちいき"));
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[1].cell(3, 1).unwrap().value, "東京");
        assert_eq!(sheets[1].cell(3, 2).unwrap().number(), Some(15.));
        let imported_date = sheets[0].ensure_cell(2, 3);
        imported_date.style.number_format = "General".into();
        imported_date.original_style = Some(imported_date.style.clone());
        imported_date.input = "45293.5".into();
        sheets[0].ensure_cell(3, 2).style.number_format = "[>=1]yyyy年m月d日;0".into();
        sheets[0].ensure_cell(3, 3).input = "45292.5".into();
        sheets[0].ensure_cell(3, 3).style.number_format = "yyyy-mm-dd".into();
        reopened.recalculate();
        let stale_detail = pivot_cache::detail_sheet(&reopened, 1, (3, 2)).unwrap();
        assert!(stale_detail.cell(2, 1).unwrap().phonetic_text.is_none());
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .matching,
            0
        );
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let mut reopened = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        reopened.recalculate();
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .matching,
            1
        );
        let detail = pivot_cache::detail_sheet(&reopened, 1, (2, 2)).unwrap();
        assert_eq!(
            detail.cell(2, 2).unwrap().style.number_format,
            "[>=1]yyyy年m月d日;0"
        );
        assert!(crate::date_format::is_calendar_format(
            &detail.cell(2, 3).unwrap().style.number_format
        ));
        let detail = pivot_cache::detail_sheet(&reopened, 1, (3, 2)).unwrap();
        assert_eq!(detail.cell(2, 3).unwrap().input, "45293.5");
        assert!(crate::date_format::is_calendar_format(
            &detail.cell(2, 3).unwrap().style.number_format
        ));
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(3, 3).style.number_format = "General".into();
        sheets[0].ensure_cell(3, 2).style.number_format = "0.00".into();
        reopened.recalculate();
        assert_eq!(
            pivot_cache::compare_local_records(&reopened)
                .unwrap()
                .changed,
            1
        );
        pivot_cache::prepare_refresh(&reopened, 1, (2, 2))
            .unwrap()
            .apply(&mut reopened);
        let mut reopened = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        reopened.recalculate();
        let detail = pivot_cache::detail_sheet(&reopened, 1, (2, 2)).unwrap();
        assert_eq!(detail.cell(2, 2).unwrap().input, "4");
        assert_eq!(detail.cell(2, 2).unwrap().style.number_format, "0.00");
        assert_eq!(detail.cell(2, 3).unwrap().style.number_format, "General");
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(4, 2).input = "8".into();
        reopened.recalculate();
        let detail = pivot_cache::detail_sheet(&reopened, 1, (2, 2)).unwrap();
        assert_eq!(detail.cell(2, 2).unwrap().style.number_format, "0.00");
        let plan = pivot_cache::prepare_refresh(&reopened, 1, (2, 2)).unwrap();
        assert_eq!(plan.output[&1], [(3, 2, 18.), (4, 2, 22.)]);
        plan.apply(&mut reopened);
        let mut stale = reopened.clone();
        let package = stale.package.as_deref().unwrap();
        let cache_part = pivot_cache::local_caches(package).unwrap().remove(0).part;
        let definition = pivot_cache::cache_xml(
            stale.package.as_deref().unwrap(),
            &stale.pivot_record_edits,
            &cache_part,
        )
        .unwrap();
        assert!(
            definition
                .child("cacheFields")
                .unwrap()
                .elements()
                .nth(1)
                .unwrap()
                .attr("numFmtId")
                .is_some()
        );
        let record_part = pivot_cache::records_part(package, &cache_part, &definition).unwrap();
        let mut records =
            pivot_cache::read_records(package, &stale.pivot_record_edits, &record_part).unwrap();
        let count = records.elements().count();
        records.set("count", &format!(" 00{count} "));
        let extension = records.new_child("extLst");
        records.push(extension);
        stale.pivot_record_edits.insert(
            record_part.clone(),
            String::from_utf8(records.bytes()).unwrap(),
        );
        let mut stale = xlsx::read(xlsx::write(&stale).unwrap()).unwrap();
        let Content::Sheets(sheets) = &mut stale.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(3, 2).input = "99".into();
        stale.recalculate();
        let detail = pivot_cache::detail_sheet(&stale, 1, (2, 2)).unwrap();
        assert_eq!(detail.cell(2, 2).unwrap().input, "4");
        assert_eq!(detail.cell(2, 2).unwrap().style.number_format, "0.00");
        let refresh = pivot_cache::prepare_refresh(&stale, 1, (2, 2)).unwrap();
        let mut refreshed = stale.clone();
        refresh.apply(&mut refreshed);
        let saved = xlsx::write(&refreshed).unwrap();
        let saved_records = saved.get(&record_part).unwrap();
        assert!(saved_records.child("extLst").is_some());
        assert_eq!(
            saved_records.attr("count").unwrap().trim().parse::<usize>(),
            Ok(count)
        );
        let mut refreshed = xlsx::read(saved).unwrap();
        refreshed.recalculate();
        let detail = pivot_cache::detail_sheet(&refreshed, 1, (2, 2)).unwrap();
        assert_eq!(detail.cell(2, 2).unwrap().input, "99");
        records.set("count", &format!(" {} ", count + 1));
        stale
            .pivot_record_edits
            .insert(record_part, String::from_utf8(records.bytes()).unwrap());
        assert!(pivot_cache::detail_sheet(&stale, 1, (2, 2)).is_err());
        let mut updated = xlsx::read(xlsx::write(&reopened).unwrap()).unwrap();
        updated.recalculate();
        assert_eq!(
            pivot_cache::compare_local_records(&updated)
                .unwrap()
                .matching,
            1
        );
        assert!(
            !pivot_cache::prepare_refresh(&updated, 1, (2, 2))
                .unwrap()
                .has_changes()
        );
    }
}
