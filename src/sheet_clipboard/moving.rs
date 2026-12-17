use super::*;

// A fixed destination rule stays in place. The app validates transferred
// values before committing the move, just as it does for an ordinary paste.
fn check_validation_move(
    validations: &formats::Element, doc: &Document, from: usize, to: usize,
) -> Result<()> {
    for rule in validations.elements() {
        let bound = |node: &formats::Element| {
            if validation::reference(node).is_some() { return true; }
            node.text().trim().parse::<f64>().is_ok_and(f64::is_finite)
        };
        let supported = match rule.attr("type") {
            Some("list") => rule.child("formula1").is_some_and(|formula| {
                if validation::reference(formula).is_some() { return true; }
                let text = formula.text();
                if !text.trim().starts_with('"') {
                    return validation::stable_list_name(doc, from, to, &text);
                }
                text.trim().strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                    .is_some_and(|items| !items.replace("\"\"", "").contains('"'))
            }),
            Some("whole" | "decimal" | "textLength" | "date" | "time") => {
                rule.child("formula1").is_some_and(bound)
                    && rule.child("formula2").is_none_or(bound)
            }
            _ => false,
        };
        let sqref = rule.attr("sqref").unwrap_or_default();
        if !supported || sqref.trim().is_empty() || sqref.split_whitespace().any(|part|
            range(part).is_none())
        {
            return Err("入力規則の移動や参照変更が必要なため、切り取りの代わりにコピーしてください".into());
        }
    }
    Ok(())
}

/// Move a rectangular range within a worksheet and update workbook cell formulas.
/// The document is replaced only after validation and recalculation succeed.
pub fn move_range(
    doc: &mut Document,
    index: usize,
    source: PrintArea,
    at: (u32, u32),
) -> Result<PrintArea> {
    move_range_between(doc, index, index, source, at)
}

/// Move cells between two worksheets in the same workbook.
pub fn move_range_between(
    doc: &mut Document,
    from: usize,
    to: usize,
    source: PrintArea,
    at: (u32, u32),
) -> Result<PrintArea> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let limits = doc.sheet_cell_limits();
    validate(source, limits)?;
    let destination = (
        at.0,
        at.1,
        at.0.checked_add(source.2 - source.0)
            .ok_or("移動先が範囲外です")?,
        at.1.checked_add(source.3 - source.1)
            .ok_or("移動先が範囲外です")?,
    );
    validate(destination, limits)?;
    let ss = sheets(doc)?;
    let original = ss.get(from).ok_or("移動元のシートがありません")?;
    let target = ss.get(to).ok_or("移動先のシートがありません")?;
    if original.cells_protected() || target.cells_protected() {
        return Err("保護されたシートではセルを移動できません".into());
    }
    if from == to && source == destination {
        return Ok(destination);
    }
    check_spill_move(original, source, None)?;
    check_spill_move(target, destination, (from == to).then_some(source))?;
    if original.chart_sheet_print.is_some() || target.chart_sheet_print.is_some() {
        return Err("グラフシートにはセル範囲がありません".into());
    }
    let point_in = |area: PrintArea, row, col| contains(area, (row, col, row, col));
    let inside_filter = from == to && original.saved_filter_bodies.iter().any(|&body| {
        contains(body, source) && contains(body, destination)
    });
    let mut calculated_columns = Vec::new();
    for (sheet, area) in [(original, source), (target, destination)] {
        if let Some(package) = doc.package.as_deref()
            && from != to
            && formats::xlsx::has_cell_notes(package, sheet, area)?
        {
            return Err("コメントがある範囲の別シートへの移動は未対応です".into());
        }
        // A value-only color scale or duplicate rule on unrelated columns
        // cannot reference the moved cells or require splitting its range.
        let touches_move = |refs: &str| {
            refs.trim().is_empty() || refs.split_whitespace().any(|part| {
                range(part).is_none_or(|rect| overlaps(rect, source) || overlaps(rect, destination))
            })
        };
        if doc.package.is_none() && !sheet.xls_validation.is_empty() {
            let rules = formats::xls_validation::rules_named(sheet, &formats::Element::new("worksheet"), &doc.xls_defined_names)?;
            check_validation_move(&rules, doc, from, to)?;
        }
        if sheet.conditional_rules.iter().any(|rule| {
            !inside_filter || touches_move(&rule.range) || !rule.formulas.is_empty()
                || match rule.kind.as_str() {
                    "duplicateValues" | "uniqueValues" => false,
                    "colorScale" => rule.color_scale.as_ref().is_none_or(|scale| {
                        scale.thresholds.iter().any(|t| t.kind == "formula")
                    }),
                    _ => true,
                }
        }) || !sheet.extended_bar_rules.is_empty()
            || sheet.unsupported_xls_conditional
        {
            return Err("条件付き書式があるシートの範囲移動は未対応です".into());
        }
        if let Some((package, part)) = doc.package.as_deref().zip(sheet.source_part.as_deref()) {
            let xml = package.get(part)?;
            if xml.child("extLst").is_some() {
                return Err("拡張機能があるシートの範囲移動は未対応です".into());
            }
            if xml.child("tableParts").is_some() || xml.child("autoFilter").is_some() {
                // A move inside one filter body leaves the filter definition,
                // headers and totals in place. Never move a filtered-out row.
                if !inside_filter || sheet.filtered_print_rows.range(area.0..=area.2).next().is_some() {
                    return Err("同じ絞り込み範囲の表示中の明細を指定してください".into());
                }
                if area == source && xml.child("tableParts").is_some() {
                    for (_, table) in formats::pivot_cache::worksheet_tables(
                        package, part, &doc.pivot_record_edits,
                    )? {
                        let (top, left, bottom, _) = table.attr("ref").and_then(range)
                            .ok_or("テーブル範囲が不正です")?;
                        let columns = table.child("tableColumns").ok_or("テーブル列が不正です")?;
                        for (offset, column) in columns.elements().enumerate() {
                            let col = left + offset as u32;
                            if column.child("calculatedColumnFormula").is_some() {
                                let band = (top, col, bottom, col);
                                if overlaps(source, band) || overlaps(destination, band) {
                                    return Err("テーブルの計算列は移動できません".into());
                                }
                                calculated_columns.push(band);
                            }
                            if column.child("totalsRowFormula").is_some() {
                                calculated_columns.push((bottom, col, bottom, col));
                            }
                        }
                    }
                }
            }
            if let Some(validations) = xml.child("dataValidations") {
                check_validation_move(validations, doc, from, to)?;
            }
        }
    }
    let mut moving_arrays = Vec::new();
    for (index, other) in ss.iter().enumerate() {
        for (anchor, &group) in &other.result_ranges {
            if !other.fixed_arrays.contains(anchor) || !other.calculated_array_cells.contains(anchor) {
                return Err("保存値に依存する配列数式・データテーブルがあるため移動できません".into());
            }
            if index == from && overlaps(source, group) {
                if !contains(source, group) {
                    return Err("配列数式の一部は移動できません".into());
                }
                moving_arrays.push((anchor.clone(), (
                    at.0 + group.0 - source.0, at.1 + group.1 - source.1,
                    at.0 + group.2 - source.0, at.1 + group.3 - source.1,
                )));
            } else if index == to && overlaps(destination, group) {
                return Err("移動先に配列数式があります".into());
            }
        }
    }
    let mut kept = Vec::new();
    let mut merged = Vec::new();
    for merge in merge_ranges(original)? {
        if overlaps(source, merge) {
            if !contains(source, merge) {
                return Err("結合セルの一部は移動できません".into());
            }
            merged.push((
                at.0 + merge.0 - source.0,
                at.1 + merge.1 - source.1,
                at.0 + merge.2 - source.0,
                at.1 + merge.3 - source.1,
            ));
        } else {
            kept.push(merge);
        }
    }
    let target_merges = if from == to {
        std::mem::take(&mut kept)
    } else {
        merge_ranges(target)?
    };
    for merge in target_merges {
        if !contains(destination, merge) {
            if overlaps(destination, merge) {
                return Err("移動先の結合セルの一部だけを変更できません".into());
            }
            merged.push(merge);
        }
    }
    let formulas = FormulaMove::new(&original.name, &target.name, source, at)?;
    let mut compiler = doc
        .is_legacy_xls()
        .then(|| formats::XlsFormulaCompiler::for_document(doc, ss))
        .transpose()?;
    let mut next = doc.clone();
    move_defined_names(&mut next, ss, &formulas)?;
    if let Some(package) = &mut next.package {
        move_hyperlinks(package, ss, (from, to), source, destination, &formulas)?;
    }
    let Content::Sheets(sheets) = &mut next.content else {
        unreachable!()
    };
    let mut moved = Vec::new();
    for (sheet_index, sheet) in sheets.iter_mut().enumerate() {
        for (key, mut cell) in std::mem::take(&mut sheet.cells) {
            let (row, col) = parse_address(&key).ok_or("セル番地が不正です")?;
            let moving = sheet_index == from && point_in(source, row, col);
            if sheet_index == to && !moving && point_in(destination, row, col) {
                continue;
            }
            let (row, col) = if moving {
                (at.0 + row - source.0, at.1 + col - source.1)
            } else {
                (row, col)
            };
            let formula_sheet = if moving { &target.name } else { &sheet.name };
            let input = formulas.rewrite(&cell.input, &sheet.name, formula_sheet)?;
            if sheet_index == from && input != cell.input
                && calculated_columns.iter().any(|&band| point_in(band, row, col))
            {
                return Err("テーブルの計算列や合計行の参照が変わるため移動できません".into());
            }
            if (moving || input != cell.input)
                && let Some(compiler) = &mut compiler
            {
                compiler.check_cell(&input, formula_sheet, row, col)?;
            }
            if !moving && input != cell.input && sheet.fixed_arrays.contains(&key) {
                cell.original_input = Some(input.clone());
            }
            cell.input = input;
            if moving {
                if from != to && cell.source_sheet_part.is_none() {
                    cell.source_sheet_part.clone_from(&original.source_part);
                }
                moved.push((row, col, cell));
            } else {
                sheet.cells.insert(key, cell);
            }
        }
    }
    if from != to {
        sheets[from].merges = kept.into_iter().map(rect_text).collect();
    }
    if from == to {
        let map_note = |row, col| {
            if point_in(source, row, col) {
                Some((at.0 + row - source.0, at.1 + col - source.1))
            } else if point_in(destination, row, col) {
                None
            } else {
                Some((row, col))
            }
        };
        if let Some(package) = next.package.as_deref() {
            formats::xlsx::remap_sheet_notes(package, &mut sheets[to], ss, |row, col| {
                Ok(map_note(row, col))
            })?;
            formats::xlsx::remove_unreferenced_moved_threads(package, sheets, original)?;
        }
    }
    let mut moved_notes = Vec::new();
    // Remove the source before clearing the destination so overlapping
    // moves preserve just the translated portion of each hyperlink.
    let mut moved_links = Vec::new();
    for link in std::mem::take(&mut sheets[from].xls_hyperlinks) {
        if let Some((r, c, z, d)) = rules::intersect(link.area, source) {
            let area = (at.0 + r - source.0, at.1 + c - source.1,
                        at.0 + z - source.0, at.1 + d - source.1);
            moved_links.push(XlsHyperlink { area, ..link.clone() });
        }
        sheets[from].xls_hyperlinks.extend(rules::subtract(link.area, source)
            .into_iter().map(|area| XlsHyperlink { area, ..link.clone() }));
    }
    for link in std::mem::take(&mut sheets[to].xls_hyperlinks) {
        sheets[to].xls_hyperlinks.extend(rules::subtract(link.area, destination)
            .into_iter().map(|area| XlsHyperlink { area, ..link.clone() }));
    }
    for sheet in sheets.iter_mut() {
        formats::remap_xls_locations(&mut sheet.xls_hyperlinks, |location| {
            move_link_target(&formulas, location, &sheet.name, &sheet.name)
        })?;
    }
    formats::remap_xls_locations(&mut moved_links, |location| {
        move_link_target(&formulas, location, &original.name, &target.name)
    })?;
    sheets[to].xls_hyperlinks.extend(moved_links);
    let notes = &mut sheets[from].legacy_notes;
    for (key, mut note) in std::mem::take(notes) {
        let (row, col) = parse_address(&key).ok_or("XLS 注釈のセル番地が不正です")?;
        if point_in(source, row, col) {
            let cell = (at.0 + row - source.0, at.1 + col - source.1);
            translate_legacy_note(&mut note, (original, target), (row, col), cell, limits);
            moved_notes.push((address(cell.0, cell.1), note));
        } else {
            notes.insert(key, note);
        }
    }
    let target_notes = &mut sheets[to].legacy_notes;
    target_notes.retain(|key, _| {
        !parse_address(key).is_some_and(|(row, col)| point_in(destination, row, col))
    });
    target_notes.extend(moved_notes);
    let sheet = &mut sheets[to];
    sheet.merges = merged.into_iter().map(rect_text).collect();
    for (row, col, cell) in moved {
        let needs_fit = cell.style.wrap || cell.has_current_phonetic();
        sheet.cells.insert(address(row, col), cell);
        if needs_fit {
            sheet.track_cell_autofit_row(row, col);
        }
    }
    for (anchor, _) in &moving_arrays {
        sheets[from].result_ranges.remove(anchor);
        sheets[from].fixed_arrays.remove(anchor);
        sheets[from].saved_formula_filter_values.remove(anchor);
    }
    for &(_, area) in &moving_arrays {
        attach_array(&mut sheets[to], area)?;
    }
    next.recalculate();
    for (index, sheet) in super::sheets(&next)?.iter().enumerate() {
        let groups: Vec<_> = sheet.result_ranges.values().copied().collect();
        verify_arrays(&next, index, &groups)?;
    }
    move_dynamic_print_settings(doc, &mut next, ss, &formulas)?;
    move_chart_references(&mut next, &formulas)?;
    validation::move_rules(&mut next, from, to, source, at)?;
    next.dirty = true;
    *doc = next;
    Ok(destination)
}

fn move_dynamic_print_settings(
    original: &Document,
    next: &mut Document,
    before: &[Sheet],
    formulas: &FormulaMove<'_>,
) -> Result<()> {
    use formats::xlsx::{
        PrintRangeUse, print_regions_for_range, print_title_settings, refresh_dynamic_print_titles,
        rewrite_dynamic_print_range,
    };
    let Content::Sheets(after) = &mut next.content else {
        unreachable!()
    };
    let legacy = original.is_legacy_xls();
    let mut updated_legacy_titles = Vec::new();
    for (index, sheet) in before.iter().enumerate() {
        let rewrite = |value| {
            rewrite_dynamic_print_range(value, sheet, |member| {
                formulas
                    .rewrite(&format!("={member}"), &sheet.name, &sheet.name)
                    .map(|updated| updated[1..].to_owned())
            })
        };
        if let Some(title) = sheet.print.print_title_formula.as_deref()
            && print_title_settings(sheet, before, original.package.as_deref()).is_ok()
        {
            if let Some(updated) = rewrite(title)? {
                after[index].print.print_title_formula = Some(updated);
                if legacy {
                    updated_legacy_titles.push(index);
                }
            }
            print_title_settings(&after[index], after, next.package.as_deref())?;
        }
        let range = &sheet.print.range;
        if crate::model::sheet_print_areas(range, sheet).is_ok()
            || print_regions_for_range(
                original.package.as_deref(),
                index,
                sheet,
                before,
                range,
                PrintRangeUse::Validate,
            )
            .is_err()
        {
            continue;
        }
        let updated = rewrite(range)?;
        print_regions_for_range(
            next.package.as_deref(),
            index,
            &after[index],
            after,
            updated.as_deref().unwrap_or(range),
            PrintRangeUse::Validate,
        )?;
        if let Some(updated) = updated {
            if legacy {
                formats::validate_xls_print_range(after, index, &updated)?;
            }
            after[index].print.range = updated;
        }
    }
    refresh_dynamic_print_titles(after, next.package.as_deref())?;
    for index in updated_legacy_titles {
        formats::validate_xls_print_title_move(after, index)?;
    }
    Ok(())
}

fn move_chart_references(doc: &mut Document, formulas: &FormulaMove<'_>) -> Result<()> {
    if doc.is_legacy_xls() {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        return formats::edit_xls_chart_references(sheets, |xml, owner| {
            rewrite_chart_references(xml, owner, formulas)
        });
    }
    if !sheets(doc)?
        .iter()
        .any(|sheet| !sheet.charts.is_empty() || !sheet.grouped_charts.is_empty())
    {
        return Ok(());
    }
    // Materialize pending edits to both the sheet cells and the charts first.
    let mut staged = formats::materialize_sheet_edit(doc)?;
    let mut owners =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    for sheet in sheets(&staged)? {
        for chart in sheet
            .charts
            .iter()
            .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
        {
            if let Some(part) = &chart.source_part {
                owners
                    .entry(part.clone())
                    .or_default()
                    .insert(sheet.name.clone());
            }
        }
    }
    let mut package = staged
        .package
        .take()
        .ok_or("グラフの参照元パッケージがありません")?;
    let mut changed = false;
    for (part, owners) in owners {
        let original = package.get(&part)?;
        let mut rewritten: Option<formats::Element> = None;
        for owner in owners {
            let mut xml = original.clone();
            rewrite_chart_references(&mut xml, &owner, formulas)?;
            if rewritten
                .as_ref()
                .is_some_and(|previous| previous.bytes() != xml.bytes())
            {
                return Err("共有グラフの参照先がシートごとに異なります".into());
            }
            rewritten = Some(xml);
        }
        if let Some(mut xml) = rewritten
            && xml.bytes() != original.bytes()
        {
            formats::refresh_structural_chart_caches(&mut xml, sheets(&staged)?);
            Arc::make_mut(&mut package).put(&part, &xml);
            changed = true;
        }
    }
    if changed {
        *doc = formats::reload_sheet_edit(&staged, Arc::unwrap_or_clone(package))?;
    }
    Ok(())
}

fn rewrite_chart_references(
    node: &mut formats::Element,
    owner: &str,
    formulas: &FormulaMove<'_>,
) -> Result<()> {
    if node.local() == "f"
        && matches!(
            node.namespace_uri(),
            Some(crate::chart_names::C | formats::CHART_2012_NS)
        )
    {
        let old = node.text();
        let expression = format!("={old}");
        let new = formulas.rewrite(&expression, owner, owner)?;
        if new != expression {
            crate::defined_names::replace_formula_text(node, new[1..].to_owned())?;
        }
        return Ok(());
    }
    for child in node.elements_mut() {
        rewrite_chart_references(child, owner, formulas)?;
    }
    formats::edit_hidden_chart_display_unit_label(node, |label| {
        rewrite_chart_references(label, owner, formulas)
    })
}

fn move_defined_names(
    doc: &mut Document,
    sheets: &[Sheet],
    formulas: &FormulaMove<'_>,
) -> Result<()> {
    // A workbook-level relative name has no implicit worksheet of its own.
    let scope_name = |scope: Option<usize>| -> Result<&str> {
        scope.map_or(Ok(""), |index| {
            sheets
                .get(index)
                .map(|sheet| sheet.name.as_str())
                .ok_or_else(|| "名前定義の適用先がありません".into())
        })
    };
    let rewrite = |value: &str, scope: Option<usize>| -> Result<Option<String>> {
        let sheet = scope_name(scope)?;
        let trimmed = value.trim_start();
        let leading = &value[..value.len() - trimmed.len()];
        let original_has_equals = trimmed.starts_with('=');
        let expression = if original_has_equals {
            trimmed.to_owned()
        } else {
            format!("={trimmed}")
        };
        let updated = formulas.rewrite(&expression, sheet, sheet)?;
        Ok((updated != expression).then(|| {
            let body = if original_has_equals {
                updated.as_str()
            } else {
                &updated[1..]
            };
            format!("{leading}{body}")
        }))
    };
    if let Some(package) = &mut doc.package {
        const PART: &str = "xl/workbook.xml";
        const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let mut workbook = package.get(PART)?;
        let Some(names) = workbook.child_ns_mut("definedNames", NS) else {
            return Ok(());
        };
        let mut changed = false;
        for entry in names.elements_mut().filter(|entry| {
            entry.local() == "definedName"
                && entry.namespace_uri() == Some(NS)
                && entry
                    .attr("name")
                    .is_some_and(|name| !name.to_ascii_lowercase().starts_with("_xlnm."))
        }) {
            let scope = entry
                .attr("localSheetId")
                .map(|raw| {
                    raw.trim()
                        .parse()
                        .map_err(|_| "名前定義の適用範囲が不正です")
                })
                .transpose()?;
            if let Some(replacement) = rewrite(&entry.text(), scope)? {
                crate::defined_names::replace_formula_text(entry, replacement)?;
                changed = true;
            }
        }
        if changed {
            Arc::make_mut(package).put(PART, &workbook);
        }
    } else {
        for entry in &mut doc.xls_defined_names {
            if !entry.name.to_ascii_lowercase().starts_with("_xlnm.")
                && let Some(value) = &entry.formula
                && let Some(updated) = rewrite(value, entry.scope)?
            {
                entry.formula = Some(updated);
            }
        }
    }
    Ok(())
}

fn move_link_target(
    formulas: &FormulaMove<'_>, location: &str, old_sheet: &str, new_sheet: &str,
) -> Result<Option<String>> {
    let body = location.strip_prefix('#').unwrap_or(location);
    let expression = format!("={body}");
    let updated = formulas.rewrite(&expression, old_sheet, new_sheet)?;
    Ok((updated != expression).then(|| {
        format!("{}{}", &location[..location.len() - body.len()], &updated[1..])
    }))
}

fn move_hyperlinks(
    package: &mut Arc<formats::Package>,
    sheets: &[Sheet],
    (from, to): (usize, usize),
    source: PrintArea,
    destination: PrintArea,
    formulas: &FormulaMove<'_>,
) -> Result<()> {
    use formats::Node;
    const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let mut transfers = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let Some(part) = sheet.source_part.as_deref() else {
            continue;
        };
        let mut root = package.get(part)?;
        let Some(links) = root.child_ns_mut("hyperlinks", NS) else {
            continue;
        };
        let retarget_location = |location: &str, new_sheet: &str| {
            move_link_target(formulas, location, &sheet.name, new_sheet)
        };
        let mut changed = false;
        let mut children = Vec::new();
        let mut relationship_ids = std::collections::BTreeSet::new();
        let path = formats::relpath(part);
        let mut relationships = package
            .parts
            .contains_key(&path)
            .then(|| package.get(&path))
            .transpose()?;
        for mut node in std::mem::take(&mut links.children) {
            if let Node::Element(link) = &mut node
                && link.local() == "hyperlink"
                && link.namespace_uri() == Some(NS)
            {
                let mut transfer = false;
                if index == from || index == to {
                    let area = link
                        .attr("ref")
                        .and_then(range)
                        .ok_or("リンク元の参照が不正です")?;
                    if index == from && overlaps(source, area) {
                        if !contains(source, area) {
                            return Err("リンク元の範囲を一部だけ移動できません".into());
                        }
                        let new = (
                            destination.0 + area.0 - source.0,
                            destination.1 + area.1 - source.1,
                            destination.0 + area.2 - source.0,
                            destination.1 + area.3 - source.1,
                        );
                        let reference = if new.0 == new.2 && new.1 == new.3 {
                            address(new.0, new.1)
                        } else {
                            rect_text(new)
                        };
                        link.set("ref", &reference);
                        changed = true;
                        transfer = from != to;
                    } else if index == to && overlaps(destination, area) {
                        if !contains(destination, area) {
                            return Err("移動先のリンク元を一部だけ上書きできません".into());
                        }
                        changed = true;
                        continue;
                    }
                }
                let new_sheet = if transfer {
                    sheets[to].name.as_str()
                } else {
                    sheet.name.as_str()
                };
                if let Some(id) = link.attr("r:id") {
                    if transfer {
                        let relation = relationships
                            .as_ref()
                            .and_then(|rels| {
                                rels.elements().find(|node| node.attr("Id") == Some(id))
                            })
                            .ok_or("移動するリンクの参照先がありません")?;
                        let mut relation = relation.clone();
                        crate::sheet_rename::remap_hyperlink_relationship(
                            &mut relation,
                            |location| retarget_location(location, new_sheet),
                        )?;
                        transfers.push((link.clone(), Some(relation)));
                        continue;
                    }
                    relationship_ids.insert(id.to_owned());
                } else if let Some(location) = link.attr("location")
                    && let Some(updated) = retarget_location(location, new_sheet)?
                {
                    link.set("location", &updated);
                    changed = true;
                }
                if transfer {
                    transfers.push((link.clone(), None));
                    continue;
                }
            }
            children.push(node);
        }
        links.children = children;
        if changed {
            if links.elements().next().is_none() {
                root.remove_ns("hyperlinks", NS);
            }
            Arc::make_mut(package).put(part, &root);
        }
        if !relationship_ids.is_empty()
            && let Some(relationships) = &mut relationships
        {
            let mut changed = false;
            for relation in relationships.elements_mut().filter(|node| {
                node.attr("Id")
                    .is_some_and(|id| relationship_ids.contains(id))
            }) {
                changed |=
                    crate::sheet_rename::remap_hyperlink_relationship(relation, |location| {
                        retarget_location(location, &sheet.name)
                    })?;
            }
            if changed {
                Arc::make_mut(package).put(&path, relationships);
            }
        }
    }
    if transfers.is_empty() {
        return Ok(());
    }
    let source_part = sheets[from]
        .source_part
        .as_deref()
        .ok_or("リンク元のシートがありません")?;
    let target_part = sheets[to]
        .source_part
        .as_deref()
        .ok_or("リンクの移動先シートがありません")?;
    attach_hyperlinks(Arc::make_mut(package), source_part, target_part, transfers)
}

fn attach_hyperlinks(
    package: &mut formats::Package,
    source_part: &str,
    target_part: &str,
    transfers: Vec<(formats::Element, Option<formats::Element>)>,
) -> Result<()> {
    const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let mut target = package.get(target_part)?;
    let mut links = target
        .child_ns("hyperlinks", NS)
        .cloned()
        .unwrap_or_else(|| target.new_child("hyperlinks"));
    let relationship_part = formats::relpath(target_part);
    let mut relationships = if package.parts.contains_key(&relationship_part) {
        package.get(&relationship_part)?
    } else {
        formats::Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        )
    };
    let mut relationship_changed = false;
    for (mut link, relation) in transfers {
        if let Some(mut relation) = relation {
            if !relation
                .attr("Type")
                .is_some_and(|kind| kind.ends_with("/hyperlink"))
            {
                return Err("移動するリンクの参照形式が不正です".into());
            }
            let destination = relation
                .attr("Target")
                .ok_or("移動するリンクの参照先がありません")?;
            let same_directory = source_part.rsplit_once('/').map(|(dir, _)| dir)
                == target_part.rsplit_once('/').map(|(dir, _)| dir);
            if !same_directory && !destination.starts_with(['/', '#']) {
                if relation.attr("TargetMode") == Some("External") {
                    if !destination
                        .split('/')
                        .next()
                        .is_some_and(|first| first.contains(':'))
                    {
                        return Err("相対外部リンクを別のパーツ階層へ移動できません".into());
                    }
                } else {
                    let path = formats::resolve_part(source_part, destination)?;
                    relation.set("Target", &format!("/{path}"));
                }
            }
            let id = (1..)
                .map(|index| format!("wxeleHyperlink{index}"))
                .find(|id| {
                    !relationships
                        .elements()
                        .any(|entry| entry.attr("Id") == Some(id))
                })
                .unwrap();
            relation.set("Id", &id);
            link.set("r:id", &id);
            relationships.push(relation);
            relationship_changed = true;
        }
        links.push(link);
    }
    formats::xlsx::replace_ordered(&mut target, links);
    package.put(target_part, &target);
    if relationship_changed {
        package.put(&relationship_part, &relationships);
    }
    Ok(())
}

#[test]
fn xlsx_chart_title_and_series_follow_cells_moved_to_another_sheet() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].name = "グラフ".into();
    let chart: Chart = serde_json::from_value(serde_json::json!({
        "title": "売上", "title_reference": "'グラフ'!$D$1",
        "kind": "棒", "range": "A1:B2",
    }))
    .unwrap();
    sheets[0].charts.push(chart);
    for (row, label, value) in [(1, "東京", "12"), (2, "大阪", "15")] {
        sheets[0].ensure_cell(row, 1).input = label.into();
        sheets[0].ensure_cell(row, 2).input = value.into();
    }
    sheets[0].ensure_cell(1, 4).input = "売上".into();
    sheets.push(Sheet::new("移動先"));
    let path = std::env::temp_dir().join(format!("wxele-moved-chart-{}.xlsx", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    move_range_between(&mut doc, 0, 1, (1, 1, 2, 4), (3, 3)).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let chart = &sheets[0].charts[0];
    assert_eq!(chart.title_reference.as_deref(), Some("'移動先'!$F$3"));
    let part = chart.source_part.as_deref().unwrap();
    let package = reopened.package.as_deref().unwrap();
    let xml = package.get(part).unwrap();
    let mut formulas = Vec::new();
    xml.all("f", &mut formulas);
    let formulas: Vec<_> = formulas.iter().map(|node| node.text()).collect();
    assert!(
        formulas.iter().any(|f| f == "'移動先'!$C$3:$C$4"),
        "{formulas:?}"
    );
    assert!(
        formulas.iter().any(|f| f == "'移動先'!$D$3:$D$4"),
        "{formulas:?}"
    );
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Chart { sheet: 0, chart: 0 },
    )
    .unwrap();
    let printed: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        printed.contains("売上") && printed.contains("東京"),
        "{printed}"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn defined_names_keep_their_scope_and_follow_moved_cells_in_xls_and_xlsx() {
    use crate::defined_names::{Entry, Key, apply, list};
    for extension in ["xls", "xlsx"] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].name = "元".into();
        sheets[0].ensure_cell(2, 2).input = "17".into();
        sheets.push(Sheet::new("先"));
        let path =
            std::env::temp_dir().join(format!("wxele-moved-name-{}.{extension}", new_chart_id()));
        formats::save(&mut doc, &path).unwrap();
        for (name, scope) in [("WorkbookRange", None), ("LocalRange", Some(0))] {
            apply(
                &mut doc,
                None,
                Entry {
                    key: Key {
                        name: name.into(),
                        scope,
                    },
                    formula: Some("'元'!$B$2".into()),
                    hidden: false,
                },
            )
            .unwrap();
        }
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, 1).input = "=WorkbookRange+1".into();
        move_range_between(&mut doc, 0, 1, (2, 2, 2, 2), (4, 3)).unwrap();
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let entries = list(&reopened).unwrap();
        for (name, scope) in [("WorkbookRange", None), ("LocalRange", Some(0))] {
            let entry = entries.iter().find(|entry| entry.key.name == name).unwrap();
            assert_eq!(entry.key.scope, scope);
            assert!(
                matches!(
                    entry.formula.as_deref(),
                    Some("'先'!$C$4" | "先!$C$4" | "'先'!$C$4:$C$4" | "先!$C$4:$C$4")
                ),
                "{entry:?}"
            );
        }
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].cell(1, 1).unwrap().value, "18");
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn legacy_xls_move_carries_the_note_and_its_anchor_between_sheets() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let source = &mut sheets[0];
    source.ensure_cell(2, 2).input = "東京".into();
    let anchor = AnchorPoint {
        row: 2,
        column: 3,
        x_offset: 1.,
        y_offset: 1.,
    };
    let note = LegacyCellNote {
        author: "作者".into(),
        text: "確認😀".into(),
        visible: true,
        anchor: Some(DrawingAnchor::TwoCell {
            from: anchor,
            to: AnchorPoint {
                row: 5,
                column: 5,
                ..anchor
            },
        }),
        runs: vec![LegacyNoteRun {
            start: 0,
            style: Style {
                bold: true,
                ..Default::default()
            },
            script: 0,
        }],
        appearance: Default::default(),
        skip_print: false,
        alignment: Default::default(),
    };
    source.legacy_notes.insert("B2".into(), note.clone());
    let mut target = Sheet::new("移動先");
    target.ensure_cell(4, 4).input = "上書き".into();
    target.legacy_notes.insert(
        "D4".into(),
        LegacyCellNote {
            text: "古いメモ".into(),
            ..note
        },
    );
    target.print.print_notes = PrintNotes::AtEnd;
    sheets.push(target);
    let path = std::env::temp_dir().join(format!("wxele-move-note-{}.xls", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    move_range_between(&mut doc, 0, 1, (2, 2, 2, 2), (4, 4)).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].legacy_notes.is_empty());
    let note = &sheets[1].legacy_notes["D4"];
    assert_eq!((&*note.author, &*note.text), ("作者", "確認😀"));
    assert!(note.runs[0].style.bold);
    assert!(
        matches!(note.anchor, Some(DrawingAnchor::TwoCell { from, to })
        if (from.row, from.column, to.row, to.column) == (4, 5, 7, 7))
    );
    let pages = crate::layout::pages_for(
        &reopened,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Sheet(1),
    )
    .unwrap();
    let printed: String = pages
        .last()
        .unwrap()
        .draws
        .iter()
        .filter_map(|draw| match draw {
            crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(printed, "D4作者確認😀");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn dynamic_print_areas_follow_a_cut_to_another_sheet_after_save() {
    use crate::model::PrintRegion;
    let offset = "OFFSET($A$1,0,0,COUNT('設定'!$B$1:$B$2),1)";
    for (extension, formula, lookup) in [
        ("xlsx", offset, false),
        (
            "xlsx",
            "$A$1:INDEX($A$1:$A$10,COUNT('設定'!$B$1:$B$2))",
            false,
        ),
        ("xls", offset, false),
        ("xls", offset, true),
    ] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = formula.into();
        sheets[0].print.print_title_formula = Some(if lookup {
            "INDEX($1:$4,VLOOKUP($D$1,'設定'!$B$1:$C$2,2,FALSE),0),$A:$A".into()
        } else {
            "OFFSET($1:$1,'設定'!$B$1-1,0),$A:$A".into()
        });
        if lookup {
            sheets[0].ensure_cell(1, 4).input = "2".into();
        }
        sheets[0].print.repeat_rows = "2:2".into();
        sheets[0].print.repeat_columns = "A:A".into();
        let mut control = Sheet::new("設定");
        control.ensure_cell(1, 2).input = "2".into();
        control.ensure_cell(2, 2).input = "20".into();
        if lookup {
            control.ensure_cell(1, 3).input = "2".into();
            control.ensure_cell(2, 3).input = "3".into();
        }
        sheets.push(control);
        sheets.push(Sheet::new("新'設定"));
        let path =
            std::env::temp_dir().join(format!("wxele-move-print-{}.{extension}", new_chart_id()));
        formats::save(&mut doc, &path).unwrap();
        let last_column = if lookup { 3 } else { 2 };
        move_range_between(&mut doc, 1, 2, (1, 2, 2, last_column), (4, 3)).unwrap();
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert!(sheets[0].print.range.contains("'新''設定'!$C$4:$C$5"));
        assert!(
            sheets[0]
                .print
                .print_title_formula
                .as_deref()
                .unwrap()
                .contains(if lookup {
                    "'新''設定'!$C$4:$D$5"
                } else {
                    "'新''設定'!$C$4"
                })
        );
        assert_eq!(sheets[0].print.repeat_rows, "2:2");
        assert_eq!(sheets[0].print.repeat_columns, "A:A");
        assert_eq!(
            formats::xlsx::print_regions(reopened.package.as_deref(), 0, &sheets[0], sheets)
                .unwrap()
                .areas,
            [PrintRegion::Cells((1, 1, 2, 1))]
        );
        if lookup {
            let Content::Sheets(sheets) = &mut reopened.content else {
                unreachable!()
            };
            sheets[0].ensure_cell(1, 4).input = "20".into();
            reopened.recalculate();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            let settings = formats::xlsx::print_title_settings(&sheets[0], sheets, None).unwrap();
            assert_eq!(settings.repeat_rows, "3:3");
        }
    }
}

#[test]
fn cross_sheet_move_preserves_source_references_and_formatted_cells_after_save() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let source = &mut sheets[0];
    source.name = "元".into();
    source.ensure_cell(1, 1).input = "7".into();
    source.ensure_cell(2, 1).input = "=$A$1+B2".into();
    let styled = source.ensure_cell(2, 2);
    styled.input = "5".into();
    styled.style.bold = true;
    source.ensure_cell(3, 1).input = "=A2".into();
    let mut target = Sheet::new("先");
    target.ensure_cell(1, 1).input = "99".into();
    target.ensure_cell(3, 1).input = "='元'!B2".into();
    sheets.push(target);
    let path = std::env::temp_dir().join(format!("wxele-move-sheet-{}.xlsx", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    move_range_between(&mut doc, 0, 1, (2, 1, 2, 2), (1, 1)).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].cell(2, 1).is_none() && sheets[0].cell(2, 2).is_none());
    assert_eq!(sheets[0].cell(3, 1).unwrap().input, "='先'!A1");
    assert_eq!(sheets[1].cell(1, 1).unwrap().input, "='元'!$A$1+B1");
    assert_eq!(sheets[1].cell(1, 1).unwrap().value, "12");
    assert!(sheets[1].cell(1, 2).unwrap().style.bold);
    assert_eq!(sheets[1].cell(3, 1).unwrap().input, "='先'!B1");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn moves_overlapping_cells_and_retargets_formulas_the_same_way_after_save() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "12".into();
    sheets[0].ensure_cell(1, 2).input = "=$A$1+1".into();
    sheets[0].ensure_cell(1, 4).input = "=A1+B1".into();
    let mut other = Sheet::new("参照");
    let source_name = sheets[0].name.clone();
    other.ensure_cell(1, 1).input = format!("='{source_name}'!B1");
    sheets.push(other);
    let path = std::env::temp_dir().join(format!("wxele-move-cells-{}.xlsx", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        move_range(&mut doc, 0, (1, 1, 1, 2), (1, 2)).unwrap(),
        (1, 2, 1, 3)
    );
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].cell(1, 1).is_none());
    assert_eq!(sheets[0].cell(1, 2).unwrap().input, "12");
    assert_eq!(sheets[0].cell(1, 3).unwrap().input, "=$B$1+1");
    assert_eq!(sheets[0].cell(1, 4).unwrap().input, "=B1+C1");
    assert_eq!(
        sheets[1].cell(1, 1).unwrap().input,
        format!("='{source_name}'!C1")
    );
    std::fs::remove_file(path).unwrap();
}
