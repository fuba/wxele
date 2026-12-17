//! Carry input rules in the application clipboard. Destination restrictions
//! win, including when a fill overlaps a partially configured form.
use super::*;
use formats::{Element, Node};

#[derive(Clone)]
pub(super) struct Rule {
    pub areas: Vec<PrintArea>,
    node: Element,
}

fn read(doc: &Document, sheet: &Sheet) -> Result<Option<Element>> {
    if let Some((package, part)) = doc.package.as_deref().zip(sheet.source_part.as_deref()) {
        if !package.parts.get(part).is_some_and(|data| data.windows(15).any(|w| w == b"dataValidations")) {
            return Ok(None);
        }
        let root = package.get(part)?;
        if root.child("extLst").is_some_and(|ext| ext.elements().any(|e|
            e.elements().any(|v| v.local() == "dataValidations"))) {
            return Err("拡張入力規則のコピーは未対応です。値のみ貼り付けを使用してください".into());
        }
        Ok(root.child("dataValidations").cloned())
    } else if !sheet.xls_validation.is_empty() {
        formats::xls_validation::rules_named(sheet, &Element::new("worksheet"), &doc.xls_defined_names).map(Some)
    } else {
        Ok(None)
    }
}

fn areas(node: &Element) -> Result<Vec<PrintArea>> {
    node.attr("sqref").unwrap_or_default().split_whitespace().map(range)
        .collect::<Option<Vec<_>>>().filter(|v| !v.is_empty())
        .ok_or_else(|| "入力規則の適用範囲を解釈できません".into())
}

pub(super) fn snapshot(doc: &Document, sheet: &Sheet, bands: &[PrintArea]) -> Vec<Rule> {
    // Unsupported rules must not prevent a plain-text copy or values-only paste.
    let Ok(Some(group)) = read(doc, sheet) else { return vec![] };
    let mut result = vec![];
    for node in group.elements().filter(|e| e.local() == "dataValidation") {
        let Ok(areas) = areas(node) else { continue };
        if areas.iter().any(|&a| bands.iter().any(|&b| overlaps(a,b))) {
            result.push(Rule { areas, node: node.clone() });
        }
    }
    result
}

// A repeated one-cell rule should still occupy one rectangle in a long column.
fn compact(mut areas: Vec<PrintArea>) -> Vec<PrintArea> {
    areas.sort_unstable();
    let mut rows: Vec<PrintArea> = Vec::new();
    for (a,b,z,d) in areas {
        if let Some(last) = rows.last_mut()
            && (last.0,last.2,last.3+1) == (a,z,b)
        {
            last.3 = d;
        } else {
            rows.push((a,b,z,d));
        }
    }
    rows.sort_unstable_by_key(|&(a,b,_,d)| (b,d,a));
    let mut result: Vec<PrintArea> = Vec::new();
    for (a,b,z,d) in rows {
        if let Some(last) = result.last_mut()
            && (last.1,last.3,last.2+1) == (b,d,a)
        {
            last.2 = z;
        } else {
            result.push((a,b,z,d));
        }
    }
    result.sort_unstable();
    result
}

pub(super) fn apply(
    doc: &mut Document, index: usize, buffer: &CopyBuffer, targets: Vec<Vec<PrintArea>>,
    parser: &mut formulas::Parser, same: bool,
) -> Result<()> {
    if targets.iter().all(Vec::is_empty) { return Ok(()); }
    let sheet = &sheets(doc)?[index];
    // Copying into an unlocked field must never change a protected form.
    if sheet.cells_protected() { return Ok(()); }
    let existing = read(doc, sheet)?;
    let mut occupied = Vec::new();
    if let Some(group) = &existing {
        for rule in group.elements().filter(|e| e.local() == "dataValidation") {
            occupied.extend(areas(rule)?);
        }
    }
    let mut additions = Vec::new();
    for (source, projected) in buffer.validations.iter().zip(targets) {
        let remaining = compact(projected).into_iter()
            .flat_map(|area| uncovered_print_areas(area, &occupied)).collect::<Vec<_>>();
        let Some(&(row,col,_,_)) = remaining.first() else { continue };
        let old = source.areas[0];
        let mut rule = Element::new("dataValidation");
        // Do not duplicate a revision UID, namespace declarations or the
        // original worksheet's element prefix in the destination.
        for key in ["type","operator","errorStyle","imeMode","allowBlank","showDropDown",
            "showInputMessage","showErrorMessage","errorTitle","error","promptTitle","prompt"] {
            if let Some(value) = source.node.attr(key) { rule.set(key,value); }
        }
        rule.set("sqref", &remaining.iter().copied().map(rect_text).collect::<Vec<_>>().join(" "));
        for key in ["formula1","formula2"] {
            let Some(input) = source.node.child(key) else { continue };
            if input.elements().next().is_some() {
                return Err("拡張された入力規則はコピーできません。値のみ貼り付けを使用してください".into());
            }
            let value = input.text();
            let text = value.trim();
            let literal = text.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                .is_some_and(|s| !s.replace(r#""""#, "").contains('"'));
            let local_name = same && !literal && range(text).is_none()
                && crate::chart_names::candidate(text).is_some()
                && (sheet.name == buffer.sheet_name || sheets(doc)?.iter()
                    .position(|s| s.name == buffer.sheet_name)
                    .is_some_and(|from| stable_list_name(doc, from, index, text)));
            let shifted = if text.is_empty() || literal || local_name {
                value
            } else if let Ok(n) = text.parse::<f64>() {
                if rule.attr("type") == Some("date") && buffer.date_system != doc.date_system {
                    buffer.date_system.convert_serial(n, doc.date_system)
                        .ok_or("入力規則の日付を貼り付け先の日付方式に変換できません")?.to_string()
                } else { value }
            } else {
                let expr = format!("={}", text.trim_start_matches('='));
                let formula = parser.shift_cell(&expr, (&buffer.sheet_name,old.0,old.1),
                    (&sheet.name,row,col), same, true)
                    .map_err(|_| "入力規則の参照先を維持できません。値のみ貼り付けを使用してください")?;
                if formula.contains("#REF!") { return Err("入力規則の参照が範囲外になります".into()); }
                formula[1..].to_owned()
            };
            let mut child = rule.new_child(key);
            child.children.push(Node::Text(shifted));
            rule.push(child);
        }
        additions.push(rule);
    }
    append(doc, index, additions)
}

fn append(doc: &mut Document, index: usize, additions: Vec<Element>) -> Result<()> {
    if additions.is_empty() { return Ok(()); }
    let sheet = &sheets(doc)?[index];
    if doc.is_legacy_xls() && doc.package.is_none() {
        let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
        let dest = &mut ss[index];
        if dest.xls_validation.is_empty() {
            let mut header = vec![0;18];
            header[10..14].fill(255);
            dest.xls_validation.push(header);
        }
        for rule in additions {
            let data = formats::xls_validation::encode_named(&rule, &doc.xls_defined_names)
                .ok_or("旧 XLS の入力規則の制限を超えています。値のみ貼り付けを使用してください")?;
            dest.xls_validation.push(data);
        }
        let count = (dest.xls_validation.len()-1) as u32;
        dest.xls_validation[0][14..].copy_from_slice(&count.to_le_bytes());
        formats::xls_validation::rules_named(dest, &Element::new("worksheet"), &doc.xls_defined_names)?;
    } else {
        if doc.package.is_none() || sheet.source_part.is_none() {
            *doc = formats::materialize_sheet_edit(doc)?;
        }
        let part = sheets(doc)?[index].source_part.clone().ok_or("シートが見つかりません")?;
        let package = Arc::make_mut(doc.package.as_mut().ok_or("ブックが見つかりません")?);
        let mut root = package.get(&part)?;
        let mut group = root.child("dataValidations").cloned()
            .unwrap_or_else(|| root.new_child("dataValidations"));
        for item in additions {
            let mut rule = group.new_child("dataValidation");
            for (key,value) in item.attrs { rule.set(&key,&value); }
            for child in item.children {
                if let Node::Element(formula) = child {
                    let mut field = rule.new_child(formula.local());
                    field.children = formula.children;
                    rule.push(field);
                }
            }
            group.push(rule);
        }
        group.set("count", &group.elements().count().to_string());
        formats::xlsx::replace_ordered(&mut root, group);
        package.put(&part, &root);
    }
    Ok(())
}

// A workbook name may be shadowed by a local name on either sheet.
// Keep a name only if both locations resolve it to the same fixed range.
pub(super) fn stable_list_name(
    doc: &Document, from: usize, to: usize, text: &str,
) -> bool {
    let name = text.trim().trim_start_matches('=').trim();
    let Ok(entries) = crate::defined_names::list(doc) else { return false };
    let resolve = |index| [Some(index), None].into_iter().find_map(|scope| {
        entries.iter().find(|e| e.key.scope == scope && sheet_names_match(&e.key.name, name))
    });
    let (Some(a), Some(b)) = (resolve(from), resolve(to)) else { return false };
    if a.key != b.key { return false; }
    let Some(formula) = &a.formula else { return false };
    let Some((owner, cells)) = split_sheet_reference(formula.trim().trim_start_matches('=')) else {
        return false;
    };
    sheets(doc).is_ok_and(|ss| ss.iter().any(|s| sheet_names_match(&s.name, &owner)))
        && range(cells).is_some_and(|(r,c,z,d)| r == z || c == d)
        && cells.split(':').all(|cell| cell.starts_with('$') && cell.matches('$').count() == 2)
}

pub(super) fn reference(node: &Element) -> Option<String> {
    if node.elements().next().is_some() { return None; }
    let value = node.text();
    let text = value.trim();
    let raw = text.strip_prefix('=').unwrap_or(text).trim();
    range(raw)?;
    Some(raw.to_owned())
}

fn referenced(rule: &Element) -> bool {
    ["formula1", "formula2"].iter().any(|key| rule.child(key).and_then(reference).is_some())
}

// Evaluate the extrema of the references used by a rectangle of validated
// cells. All cells in one rule must follow the same translation. The anchor
// of a moved rule is evaluated at its old location, before the cut.
struct Transfer {
    source: PrintArea,
    delta: (i64, i64),
    limits: (u32, u32),
    across: bool,
}

impl Transfer {
    fn rewrite(
        &self, rule: &mut Element, old: PrintArea, pieces: &[PrintArea], moved: bool,
    ) -> Result<bool> {
        let mut changed = false;
        for key in ["formula1", "formula2"] {
            let Some(field) = rule.child_mut(key) else { continue };
            let Some(raw) = reference(field) else { continue };
            let mut endpoints = Vec::new();
            for part in raw.split(':') {
                let (r, c) = parse_address(part).ok_or("入力規則の参照が不正です")?;
                let fixed_col = part.starts_with('$');
                let fixed_row = part.trim_start_matches('$').contains('$');
                endpoints.push((r, c, fixed_row, fixed_col));
            }
            let mut follows = None;
            let mut first = Vec::new();
            for &(a,b,z,d) in pieces {
                let mut bounds = (u32::MAX, u32::MAX, 0, 0);
                for (i, &(r,c,fr,fc)) in endpoints.iter().enumerate() {
                    let row = i64::from(r) + if fr { 0 } else {
                        i64::from(a) - i64::from(old.0) - if moved { self.delta.0 } else { 0 }
                    };
                    let col = i64::from(c) + if fc { 0 } else {
                        i64::from(b) - i64::from(old.1) - if moved { self.delta.1 } else { 0 }
                    };
                    let end_row = row + if fr { 0 } else { i64::from(z-a) };
                    let end_col = col + if fc { 0 } else { i64::from(d-b) };
                    if row < 1 || col < 1 || end_row > i64::from(self.limits.0)
                        || end_col > i64::from(self.limits.1)
                    {
                        return Err("入力規則の参照がシートの範囲外になります".into());
                    }
                    if first.len() == i { first.push((row, col, fr, fc)); }
                    bounds.0 = bounds.0.min(row as u32);
                    bounds.1 = bounds.1.min(col as u32);
                    bounds.2 = bounds.2.max(end_row as u32);
                    bounds.3 = bounds.3.max(end_col as u32);
                }
                let inside = contains(self.source, bounds);
                if (!inside && overlaps(self.source, bounds))
                    || follows.is_some_and(|v| v != inside)
                {
                    return Err("入力規則の参照先を一部だけ移動できません。候補範囲全体を選択してください".into());
                }
                if self.across && inside != moved {
                    return Err("入力規則と参照先を別々のシートに移動できません".into());
                }
                follows = Some(inside);
            }
            let mut output = Vec::new();
            for (mut row, mut col, fr, fc) in first {
                if follows == Some(true) {
                    row += self.delta.0;
                    col += self.delta.1;
                }
                if !(1..=i64::from(self.limits.0)).contains(&row)
                    || !(1..=i64::from(self.limits.1)).contains(&col)
                {
                    return Err("移動後の入力規則がシートの範囲外になります".into());
                }
                output.push(format!("{}{}{}{}", if fc { "$" } else { "" },
                    column_heading(col as u32, false), if fr { "$" } else { "" }, row));
            }
            let mut text = output.join(":");
            if !text.eq_ignore_ascii_case(&raw) {
                if field.text().trim().starts_with('=') { text.insert(0, '='); }
                field.children = vec![Node::Text(text)];
                changed = true;
            }
        }
        Ok(changed)
    }
}

// Compute occupancy before editing so overlapping moves see the entire
// source as vacant, regardless of the order of rules in the file.
pub(super) fn move_rules(
    doc: &mut Document, from: usize, to: usize, source: PrintArea, at: (u32, u32),
) -> Result<()> {
    let ss = sheets(doc)?;
    let origin = &ss[from];
    let Some(mut group) = read(doc, origin)? else { return Ok(()) };
    let mut occupied = Vec::new();
    let transfer = Transfer {
        source, limits: doc.sheet_cell_limits(), across: from != to,
        delta: (i64::from(at.0) - i64::from(source.0), i64::from(at.1) - i64::from(source.1)),
    };
    let mut touched = false;
    for rule in group.elements() {
        touched |= referenced(rule);
        for area in areas(rule)? {
            touched |= overlaps(area, source);
            if from == to {
                occupied.extend(uncovered_print_areas(area, &[source]));
            }
        }
    }
    if !touched { return Ok(()); }
    let mut modified = false;
    if from != to && let Some(target) = read(doc, &ss[to])? {
        for rule in target.elements() {
            occupied.extend(areas(rule)?);
        }
    }
    let legacy = doc.is_legacy_xls() && doc.package.is_none();
    let mut raw = Vec::new();
    let mut additions = Vec::new();
    let mut ordinal = 0;
    for mut item in std::mem::take(&mut group.children) {
        if let Node::Element(rule) = &mut item {
            ordinal += 1;
            let old = areas(rule)?;
            let mut remaining = Vec::new();
            let mut moved = Vec::new();
            for &area in &old {
                remaining.extend(uncovered_print_areas(area, &[source]));
                if let Some((r,c,z,d)) = rules::intersect(area, source) {
                    let projected = (at.0 + r - source.0, at.1 + c - source.1,
                                     at.0 + z - source.0, at.1 + d - source.1);
                    moved.extend(uncovered_print_areas(projected, &occupied));
                }
            }
            let refs = |rects: Vec<_>| compact(rects).into_iter()
                .map(rect_text).collect::<Vec<_>>().join(" ");
            modified |= remaining != old;
            let has_refs = referenced(rule);
            if from == to && !has_refs {
                remaining.extend(moved);
            } else if !moved.is_empty() {
                let mut copy = rule.clone();
                copy.attrs.retain(|(key, _)| !key.contains(':') && key != "xmlns");
                let moved = compact(moved);
                transfer.rewrite(&mut copy, old[0], &moved, true)?;
                copy.set("sqref", &refs(moved));
                additions.push(copy);
            }
            if remaining.is_empty() { continue; }
            let remaining = if remaining == old { remaining } else { compact(remaining) };
            let changed = transfer.rewrite(rule, old[0], &remaining, false)?;
            modified |= changed;
            if remaining != old {
                rule.set("sqref", &remaining.iter().copied().map(rect_text).collect::<Vec<_>>().join(" "));
            }
            if legacy {
                let data = &origin.xls_validation[ordinal];
                raw.push(if changed || (has_refs && remaining != old) {
                    formats::xls_validation::encode(rule).ok_or("旧 XLS の入力規則の参照を保持できません")?
                } else if remaining == old { data.clone() } else {
                    formats::xls_validation::retarget(data, old.len(), &remaining)
                        .ok_or("移動後の入力規則が旧 XLS の上限を超えます")?
                });
            }
        }
        group.children.push(item);
    }
    if !modified { return Ok(()); }
    if origin.cells_protected() || (!additions.is_empty() && ss[to].cells_protected()) {
        return Err("保護中のシートでは入力規則を移動できません".into());
    }
    if legacy {
        let mut header = origin.xls_validation[0].clone();
        header[14..].copy_from_slice(&(raw.len() as u32).to_le_bytes());
        let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
        if !raw.is_empty() { raw.insert(0, header); }
        ss[from].xls_validation = raw;
    } else {
        let part = origin.source_part.clone().ok_or("シートがありません")?;
        let package = Arc::make_mut(doc.package.as_mut().ok_or("ブックがありません")?);
        let mut root = package.get(&part)?;
        let count = group.elements().count();
        if count == 0 {
            root.remove("dataValidations");
        } else {
            group.set("count", &count.to_string());
            formats::xlsx::replace_ordered(&mut root, group);
        }
        package.put(&part, &root);
    }
    append(doc, to, additions)
}
