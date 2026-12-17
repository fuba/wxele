use crate::{Result, model::*};
use std::collections::{BTreeMap, BTreeSet};
mod chart_refs;
mod conditional_refs;
mod groups;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

pub(crate) fn sheet_dimension_size_range(axis: Axis) -> std::ops::RangeInclusive<f32> {
    match axis {
        Axis::Row => 8. ..=600.,
        Axis::Column => crate::ui_abi::MIN_COLUMN_WIDTH..=crate::ui_abi::MAX_COLUMN_WIDTH,
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Action {
    Insert,
    InsertFormulas,
    Delete,
}

pub(crate) fn outline_details(
    levels: &BTreeMap<u32, u8>,
    summary: u32,
    summary_after: bool,
    limit: u32,
) -> Option<std::ops::RangeInclusive<u32>> {
    if !(1..=limit).contains(&summary) {
        return None;
    }
    let level = levels.get(&summary).copied().unwrap_or(0);
    if summary_after {
        let first = (1..summary)
            .rev()
            .zip(levels.range(..summary).rev())
            .take_while(|&(expected, (&index, &depth))| expected == index && depth > level)
            .map(|(index, _)| index)
            .last()?;
        Some(first..=summary - 1)
    } else if summary < limit {
        let last = (summary + 1..=limit)
            .zip(levels.range(summary + 1..=limit))
            .take_while(|&(expected, (&index, &depth))| expected == index && depth > level)
            .map(|(index, _)| index)
            .last()?;
        Some(summary + 1..=last)
    } else {
        None
    }
}

pub(crate) fn change_outline_levels(
    sheet: &mut Sheet,
    axis: Axis,
    selection: std::ops::RangeInclusive<u32>,
    limit: u32,
    group: bool,
) -> bool {
    let (levels, collapsed, hidden, individual, summary_after) = match axis {
        Axis::Row => (
            &mut sheet.row_outline_levels,
            &mut sheet.collapsed_rows,
            &mut sheet.hidden_rows,
            &mut sheet.individually_hidden_outline_rows,
            sheet.outline_summary_below,
        ),
        Axis::Column => (
            &mut sheet.column_outline_levels,
            &mut sheet.collapsed_columns,
            &mut sheet.hidden_columns,
            &mut sheet.individually_hidden_outline_columns,
            sheet.outline_summary_right,
        ),
    };
    let covered = |levels: &BTreeMap<u32, u8>| -> BTreeSet<u32> {
        collapsed
            .iter()
            .filter_map(|&summary| outline_details(levels, summary, summary_after, limit))
            .flatten()
            .collect()
    };
    let previous = covered(levels);
    if group {
        for index in selection {
            *levels.entry(index).or_default() += 1;
        }
    } else {
        // Keep explicit zeroes until save to override source XML.
        for (_, level) in levels.range_mut(selection) {
            *level = level.saturating_sub(1);
        }
    }
    let current = covered(levels);
    collapsed.retain(|&summary| outline_details(levels, summary, summary_after, limit).is_some());

    let mut visibility_changed = false;
    for index in previous.difference(&current) {
        if !individual.remove(index) {
            visibility_changed |= hidden.remove(index);
        }
    }
    for &index in current.difference(&previous) {
        if hidden.insert(index) {
            visibility_changed = true;
        } else {
            individual.insert(index);
        }
    }
    visibility_changed
}

#[derive(Clone, Copy)]
struct Edit {
    axis: Axis,
    at: u32,
    count: u32,
    delete: bool,
    limit: u32,
}
impl Edit {
    fn position(self, value: u32) -> Option<u32> {
        if value < self.at {
            Some(value)
        } else if self.delete {
            (value >= self.at + self.count).then(|| value - self.count)
        } else {
            value.checked_add(self.count).filter(|v| *v <= self.limit)
        }
    }
    fn interval(self, a: u32, b: u32) -> Option<(u32, u32)> {
        if !self.delete {
            let a = if a >= self.at {
                a.checked_add(self.count)?
            } else {
                a
            };
            let b = if b >= self.at {
                b.checked_add(self.count)?
            } else {
                b
            };
            return (b <= self.limit).then_some((a, b));
        }
        let end = self.at + self.count - 1;
        if b < self.at {
            Some((a, b))
        } else if a > end {
            Some((a - self.count, b - self.count))
        } else {
            let first = if a < self.at { a } else { self.at };
            let last = if b > end { b - self.count } else { self.at - 1 };
            (first <= last).then_some((first, last))
        }
    }
    fn rect(self, (a, b, z, d): PrintArea) -> Option<PrintArea> {
        Some(match self.axis {
            Axis::Row => {
                let (a, z) = self.interval(a, z)?;
                (a, b, z, d)
            }
            Axis::Column => {
                let (b, d) = self.interval(b, d)?;
                (a, b, z, d)
            }
        })
    }
    fn print_region(self, region: PrintRegion) -> Option<PrintRegion> {
        Some(match (self.axis, region) {
            (Axis::Row, PrintRegion::Rows(1, last) | PrintRegion::Cells((1, _, last, _)))
            | (Axis::Column, PrintRegion::Columns(1, last) | PrintRegion::Cells((_, 1, _, last)))
                if last == self.limit =>
            {
                region
            }
            (_, PrintRegion::Cells(area)) => PrintRegion::Cells(self.rect(area)?),
            (Axis::Row, PrintRegion::Rows(a, z)) => {
                let (a, z) = self.interval(a, z)?;
                PrintRegion::Rows(a, z)
            }
            (Axis::Column, PrintRegion::Columns(b, d)) => {
                let (b, d) = self.interval(b, d)?;
                PrintRegion::Columns(b, d)
            }
            _ => region,
        })
    }
    fn map<T: Clone>(self, map: &BTreeMap<u32, T>, inherit: bool) -> Result<BTreeMap<u32, T>> {
        let mut out = BTreeMap::new();
        for (key, value) in map {
            if let Some(key) = self.position(*key) {
                out.insert(key, value.clone());
            } else if !self.delete {
                return Err("末尾の設定を押し出すため挿入できません".into());
            }
        }
        if !self.delete
            && inherit
            && let Some(value) = map.get(&self.at.saturating_sub(1).max(1))
        {
            for key in self.at..self.at + self.count {
                out.insert(key, value.clone());
            }
        }
        Ok(out)
    }
    fn set(self, set: &BTreeSet<u32>) -> Result<BTreeSet<u32>> {
        Ok(self
            .map(&set.iter().map(|v| (*v, ())).collect(), false)?
            .into_keys()
            .collect())
    }
    fn partial_breaks(
        self,
        breaks: &mut Vec<PartialPageBreak>,
        along_axis: bool,
        legacy: bool,
        break_limit: u32,
    ) -> Result<()> {
        let mut moved = Vec::with_capacity(breaks.len());
        for mut span in breaks.iter().copied() {
            let updated = if along_axis {
                self.break_position(span.position, break_limit)?
                    .map(|position| span.position = position)
            } else {
                let span_edit = Self {
                    // A BIFF horizontal break can span 16,384 columns, while
                    // a vertical break stores row endpoints in 16 bits.
                    limit: if legacy && matches!(self.axis, Axis::Column) {
                        16_384
                    } else {
                        self.limit
                    },
                    ..self
                };
                span_edit
                    .interval(span.first, span.last)
                    .map(|(first, last)| {
                        span.first = first;
                        span.last = last;
                    })
            };
            if updated.is_some() {
                moved.push(span);
            } else if !self.delete {
                return Err("末尾の改ページを押し出すため挿入できません".into());
            }
        }
        if legacy {
            moved.sort_unstable_by_key(|span| (span.position, span.first));
            let mut joined: Vec<PartialPageBreak> = Vec::with_capacity(moved.len());
            for span in moved {
                if let Some(previous) = joined.last_mut()
                    && previous.position == span.position
                    && span.first <= previous.last.saturating_add(1)
                {
                    previous.last = previous.last.max(span.last);
                } else {
                    joined.push(span);
                }
            }
            if joined.iter().any(|span| span.first == span.last) {
                return Err("XLS の部分改ページには2行または2列以上が必要です。改ページを変更するか、XLSX で保存してから行列を削除してください".into());
            }
            moved = joined;
        } else {
            // Overlapping source spans can become identical after deleting
            // a row or column. Keep the model consistent with XLSX loading.
            let mut seen = BTreeSet::new();
            moved.retain(|span| seen.insert((span.position, span.first, span.last)));
        }
        *breaks = moved;
        Ok(())
    }
    fn break_position(self, position: u32, limit: u32) -> Result<Option<u32>> {
        // The stored index counts rows or columns before the break. Its anchor
        // is the first row or column on the next page.
        let anchor = position
            .checked_add(1)
            .and_then(|anchor| self.position(anchor));
        match anchor.filter(|&anchor| anchor <= limit) {
            Some(1) => Ok(None),
            Some(anchor) => Ok(Some(anchor - 1)),
            None if self.delete => Ok(None),
            None => Err("末尾の改ページを押し出すため挿入できません".into()),
        }
    }
    fn move_xlsx_break(
        self,
        (id, min, max): (u32, u32, u32),
        along_axis: bool,
        span_limit: u32,
    ) -> Result<Option<(u32, u32, u32)>> {
        if along_axis {
            return Ok(self
                .break_position(id, self.limit)?
                .map(|id| (id, min, max)));
        }
        if min == 0 && max == span_limit - 1 {
            return Ok(Some((id, min, max)));
        }
        match self.interval(min + 1, max + 1) {
            Some((first, last)) => Ok(Some((id, first - 1, last - 1))),
            None if self.delete => Ok(None),
            None => Err("末尾の改ページを押し出すため挿入できません".into()),
        }
    }
    fn remap_xlsx_break_groups(
        self,
        xml: &mut crate::formats::Element,
        sheet: &Sheet,
        overlays: &mut BTreeMap<String, Option<Vec<u8>>>,
    ) -> Result<bool> {
        crate::formats::xlsx::restore_page_break_xml(xml, sheet)?;
        let mut changed = false;
        for (name, positions, partial, along_axis, span_limit) in [
            (
                "rowBreaks",
                &sheet.print.row_breaks,
                &sheet.print.partial_row_breaks,
                matches!(self.axis, Axis::Row),
                16_384,
            ),
            (
                "colBreaks",
                &sheet.print.column_breaks,
                &sheet.print.partial_column_breaks,
                matches!(self.axis, Axis::Column),
                1_048_576,
            ),
        ] {
            if crate::formats::xlsx::remap_page_breaks(
                xml,
                name,
                positions,
                partial,
                span_limit,
                true,
                |span, whole| {
                    if whole && !along_axis {
                        Ok(Some(span))
                    } else {
                        self.move_xlsx_break(span, along_axis, span_limit)
                    }
                },
            )? {
                overlays.insert(
                    name.into(),
                    crate::formats::xlsx::page_break_group_xml(xml, name),
                );
                changed = true;
            }
        }
        Ok(changed)
    }
    fn whole_breaks(self, breaks: &[u32], limit: u32) -> Result<Vec<u32>> {
        let mut moved = BTreeSet::new();
        for &position in breaks {
            moved.extend(self.break_position(position, limit)?);
        }
        Ok(moved.into_iter().collect())
    }
    fn point(self, point: &mut AnchorPoint) -> Result<()> {
        let (position, offset) = match self.axis {
            Axis::Row => (&mut point.row, &mut point.y_offset),
            Axis::Column => (&mut point.column, &mut point.x_offset),
        };
        if let Some(value) = self.position(*position) {
            *position = value;
        } else if self.delete {
            // A marker inside the deleted band lands at its leading edge.
            *position = self.at;
            *offset = 0.;
        } else {
            return Err("描画オブジェクトのアンカーが末尾を超えるため挿入できません".into());
        }
        Ok(())
    }
    fn anchor(self, anchor: &mut DrawingAnchor, sheet: &Sheet) -> Result<bool> {
        match anchor {
            DrawingAnchor::TwoCell { from, to } => {
                self.point(from)?;
                self.point(to)?;
            }
            DrawingAnchor::OneCell { from, .. } => self.point(from)?,
            DrawingAnchor::Absolute { .. } => {}
        }
        if anchor.bounds(sheet).is_some() {
            Ok(true)
        } else if self.delete && matches!(anchor, DrawingAnchor::TwoCell { .. }) {
            // Deleting the entire anchored span also deletes the object.
            Ok(false)
        } else {
            Err("行列編集後の描画オブジェクトの配置が不正です".into())
        }
    }
}
fn rect_text((a, b, z, d): PrintArea) -> String {
    format!("{}:{}", address(a, b), address(z, d))
}

fn outline_level(node: &crate::formats::Element) -> u8 {
    node.attr("outlineLevel")
        .and_then(|level| level.trim().parse().ok())
        .filter(|level| *level <= 7)
        .unwrap_or(0)
}

fn inserted_row_outline(xml: &crate::formats::Element, sheet: &Sheet, edit: Edit) -> u8 {
    if edit.delete || edit.at <= 1 || !matches!(edit.axis, Axis::Row) {
        return 0;
    }
    let level = |row| {
        if let Some(&level) = sheet.row_outline_levels.get(&row) {
            return level;
        }
        let source = sheet.source_rows.get(&row).copied();
        xml.child("sheetData")
            .and_then(|data| {
                data.elements().find(|node| {
                    source.is_some_and(|row| {
                        node.attr("r").and_then(|raw| raw.parse().ok()) == Some(row)
                    })
                })
            })
            .map_or(0, outline_level)
    };
    level(edit.at - 1).min(level(edit.at))
}

fn move_worksheet_columns(xml: &mut crate::formats::Element, edit: Edit) -> Result<(bool, u8)> {
    use crate::formats::Node;

    if !matches!(edit.axis, Axis::Column) {
        return Ok((false, 0));
    }
    let Some(columns) = xml.child_mut("cols") else {
        return Ok((false, 0));
    };
    let level_at = |index| {
        columns
            .elements()
            .filter(|column| {
                column
                    .attr("min")
                    .and_then(|raw| raw.trim().parse::<u32>().ok())
                    .zip(
                        column
                            .attr("max")
                            .and_then(|raw| raw.trim().parse::<u32>().ok()),
                    )
                    .is_some_and(|(first, last)| (first..=last).contains(&index))
            })
            .filter(|column| column.attr("outlineLevel").is_some())
            .map(outline_level)
            .last()
            .unwrap_or(0)
    };
    let inherited = if !edit.delete && edit.at > 1 {
        level_at(edit.at - 1).min(level_at(edit.at))
    } else {
        0
    };
    let mut changed = false;
    let mut children = Vec::new();
    for mut child in std::mem::take(&mut columns.children) {
        if let Node::Element(column) = &mut child
            && column.local() == "col"
        {
            let first = column
                .attr("min")
                .and_then(|value| value.trim().parse::<u32>().ok());
            let last = column
                .attr("max")
                .and_then(|value| value.trim().parse::<u32>().ok());
            let (first, last) = first
                .zip(last)
                .filter(|&(first, last)| first > 0 && first <= last && last <= edit.limit)
                .ok_or("列の属性範囲が不正です")?;
            let Some((new_first, new_last)) = edit.interval(first, last) else {
                if !edit.delete {
                    return Err("列の属性範囲が末尾を超えるため挿入できません".into());
                }
                changed = true;
                continue;
            };
            if !edit.delete && first < edit.at && edit.at <= last {
                // Inserted columns get their own defaults. Keep both original runs.
                let mut right = column.clone();
                column.set("max", &(edit.at - 1).to_string());
                right.set("min", &(edit.at + edit.count).to_string());
                right.set("max", &new_last.to_string());
                children.push(child);
                children.push(Node::Element(right));
                changed = true;
                continue;
            }
            if (new_first, new_last) != (first, last) {
                column.set("min", &new_first.to_string());
                column.set("max", &new_last.to_string());
                changed = true;
            }
        }
        children.push(child);
    }
    if inherited > 0 {
        children.push(Node::Element(
            columns
                .new_child("col")
                .with("min", &edit.at.to_string())
                .with("max", &(edit.at + edit.count - 1).to_string())
                .with("outlineLevel", &inherited.to_string()),
        ));
    }
    columns.children = children;
    Ok((changed, inherited))
}

fn move_worksheet_sort(parent: &mut crate::formats::Element, edit: Edit) -> Result<bool> {
    use crate::formats::Node;

    let Some(sort) = parent.child_mut("sortState") else {
        return Ok(false);
    };
    let old = sort
        .attr("ref")
        .and_then(range)
        .ok_or("並べ替え範囲が不正です")?;
    let Some(new) = edit.rect(old) else {
        if !edit.delete {
            return Err("並べ替え範囲が末尾を超えるため挿入できません".into());
        }
        parent.remove("sortState");
        return Ok(true);
    };
    if new == old {
        return Ok(false);
    }
    if sort.child("extLst").is_some() {
        return Err("拡張を含む並べ替え状態の行列編集は対応中です".into());
    }
    let mut children = Vec::new();
    let mut keys = 0;
    for mut child in std::mem::take(&mut sort.children) {
        if let Node::Element(key) = &mut child
            && key.local() == "sortCondition"
        {
            let old = key
                .attr("ref")
                .and_then(range)
                .ok_or("並べ替えキーの参照が不正です")?;
            let Some(new) = edit.rect(old) else {
                if edit.delete {
                    continue;
                }
                return Err("並べ替えキーの参照が末尾を超えるため挿入できません".into());
            };
            if old != new {
                key.set("ref", &rect_text(new));
            }
            keys += 1;
        }
        children.push(child);
    }
    if keys == 0 {
        parent.remove("sortState");
    } else {
        sort.children = children;
        sort.set("ref", &rect_text(new));
    }
    Ok(true)
}

fn move_worksheet_filter(xml: &mut crate::formats::Element, edit: Edit) -> Result<bool> {
    use crate::formats::Node;

    let Some(filter) = xml.child_mut("autoFilter") else {
        return Ok(false);
    };
    let old = filter
        .attr("ref")
        .and_then(range)
        .ok_or("オートフィルターの範囲が不正です")?;
    if matches!(edit.axis, Axis::Row) && edit.position(old.0).is_none() {
        return Err("オートフィルターの見出し行を削除する前にフィルターを解除してください".into());
    }
    let new = edit.rect(old).ok_or("オートフィルターの範囲が失われます")?;
    if new == old {
        return Ok(false);
    }
    if filter.child("extLst").is_some() {
        return Err("拡張を含むオートフィルターの行列編集は対応中です".into());
    }
    move_worksheet_sort(filter, edit)?;
    if matches!(edit.axis, Axis::Column) {
        let mut children = Vec::new();
        for mut child in std::mem::take(&mut filter.children) {
            if let Node::Element(column) = &mut child
                && column.local() == "filterColumn"
            {
                let position = column
                    .attr("colId")
                    .and_then(|value| value.parse::<u32>().ok())
                    .and_then(|offset| old.1.checked_add(offset))
                    .filter(|position| *position <= old.3)
                    .ok_or("オートフィルターの列番号が不正です")?;
                let Some(position) = edit.position(position) else {
                    continue;
                };
                column.set("colId", &(position - new.1).to_string());
            }
            children.push(child);
        }
        filter.children = children;
    }
    filter.set("ref", &rect_text(new));
    Ok(true)
}

fn move_table(table: &mut crate::formats::Element, edit: Edit) -> Result<bool> {
    let old = table
        .attr("ref")
        .and_then(range)
        .ok_or("テーブル範囲が不正です")?;
    let new = edit.rect(old).ok_or("行列編集でテーブル範囲が失われます")?;
    if old == new {
        return Ok(false);
    }
    let count = |attribute, default| -> Result<u32> {
        table.attr(attribute).map_or(Ok(default), |value| {
            value
                .trim()
                .parse::<u32>()
                .map_err(|_| "テーブルの行設定が不正です".into())
        })
    };
    let header = count("headerRowCount", 1)?;
    let totals = count("totalsRowCount", 0)?;
    if header > 1 || totals > 1 || new.2 - new.0 < header + totals {
        return Err("行列編集でテーブルのデータ行が失われます".into());
    }
    if matches!(edit.axis, Axis::Row)
        && ((header > 0 && edit.position(old.0).is_none())
            || (totals > 0 && edit.position(old.2).is_none()))
    {
        return Err("テーブルの見出し行・集計行の削除は対応中です".into());
    }
    table.set("ref", &rect_text(new));
    move_worksheet_filter(table, edit)?;
    move_worksheet_sort(table, edit)?;
    Ok(true)
}

fn insert_table_columns(
    table: &mut crate::formats::Element,
    old: PrintArea,
    edit: Edit,
    cells: &mut Vec<(u32, u32, String)>,
) -> Result<()> {
    use crate::formats::Node;

    if !matches!(edit.axis, Axis::Column) || edit.delete || edit.at <= old.1 || edit.at > old.3 {
        return Ok(());
    }
    let has_header = table
        .attr("headerRowCount")
        .is_none_or(|value| value.trim().parse::<u32>() != Ok(0));
    let columns = table
        .child_mut("tableColumns")
        .ok_or("テーブルの列定義がありません")?;
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for column in columns
        .elements()
        .filter(|node| node.local() == "tableColumn")
    {
        let name = column
            .attr("name")
            .filter(|name| !name.is_empty())
            .ok_or("テーブルの列名が不正です")?;
        let id = column
            .attr("id")
            .and_then(|id| id.parse::<u32>().ok())
            .filter(|id| *id > 0)
            .ok_or("テーブルの列 ID が不正です")?;
        if !names.insert(name.to_lowercase()) || !ids.insert(id) {
            return Err("テーブルの列名または列 ID が重複しています".into());
        }
    }
    let width = old.3 - old.1 + 1;
    if ids.len() != width as usize {
        return Err("テーブルの列定義と範囲が一致しません".into());
    }
    let before = columns
        .children
        .iter()
        .enumerate()
        .filter(
            |(_, child)| matches!(child, Node::Element(column) if column.local() == "tableColumn"),
        )
        .nth((edit.at - old.1) as usize)
        .map(|(index, _)| index)
        .ok_or("挿入先のテーブル列がありません")?;
    let mut number = 1;
    let mut id = 1;
    let mut added = Vec::new();
    for position in edit.at..edit.at + edit.count {
        let name = loop {
            let name = format!("Column{number}");
            number += 1;
            if names.insert(name.to_lowercase()) {
                break name;
            }
        };
        while !ids.insert(id) {
            id += 1;
        }
        added.push(Node::Element(
            columns
                .new_child("tableColumn")
                .with("id", &id.to_string())
                .with("name", &name),
        ));
        if has_header {
            cells.push((old.0, position, name));
        }
    }
    columns.children.splice(before..before, added);
    columns.set("count", &(width + edit.count).to_string());
    Ok(())
}

struct DeletedTableColumn {
    name: String,
    deleted: bool,
}

type DeletedTableColumns = BTreeMap<String, (PrintArea, Vec<DeletedTableColumn>)>;

fn deleted_table_columns(doc: &Document, sheet: &Sheet, edit: Edit) -> Result<DeletedTableColumns> {
    let mut deleted = BTreeMap::new();
    if let (Some(package), Some(part)) = (&doc.package, &sheet.source_part)
        && edit.delete
        && matches!(edit.axis, Axis::Column)
    {
        for (_, table) in
            crate::formats::pivot_cache::worksheet_tables(package, part, &doc.pivot_record_edits)?
        {
            let area = table
                .attr("ref")
                .and_then(range)
                .ok_or("テーブル範囲が不正です")?;
            if edit.at > area.3 || edit.at + edit.count <= area.1 {
                continue;
            }
            let columns = table
                .child("tableColumns")
                .ok_or("テーブルの列定義がありません")?;
            let columns: Vec<_> = columns
                .elements()
                .filter(|node| node.local() == "tableColumn")
                .collect();
            if columns.len() != (area.3 - area.1 + 1) as usize {
                return Err("テーブルの列定義と範囲が一致しません".into());
            }
            let name = table
                .attr("displayName")
                .or_else(|| table.attr("name"))
                .ok_or("テーブル名がありません")?;
            let columns = columns
                .into_iter()
                .enumerate()
                .map(|(index, column)| {
                    Ok(DeletedTableColumn {
                        name: column
                            .attr("name")
                            .ok_or("テーブルの列名が不正です")?
                            .to_owned(),
                        deleted: edit.position(area.1 + index as u32).is_none(),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            deleted.insert(name.to_lowercase(), (area, columns));
        }
    }
    Ok(deleted)
}

fn invalidate_deleted_columns(
    formula: &str,
    deleted: &DeletedTableColumns,
    local_table: Option<&str>,
) -> Result<String> {
    use ironcalc_base::expressions::token::{TableReference, TableSpecifier};

    if deleted.is_empty()
        || (!formula.contains('[')
            && !deleted
                .values()
                .any(|(_, columns)| columns.iter().all(|column| column.deleted)))
    {
        return Ok(formula.to_owned());
    }
    crate::sheet_clipboard::formulas::rewrite_table_references(
        formula,
        |name, specifier, reference| {
            let key = if name.is_empty() {
                local_table?.to_owned()
            } else {
                name.to_lowercase()
            };
            let (_, columns) = deleted.get(&key)?;
            if columns.iter().all(|column| column.deleted) {
                return Some("#REF!".into());
            }
            let index = |name: &str| {
                let name = name.to_lowercase();
                columns
                    .iter()
                    .position(|column| column.name.to_lowercase() == name)
            };
            let (first, last) = match reference? {
                TableReference::ColumnReference(column) => {
                    return columns[index(column)?].deleted.then(|| "#REF!".into());
                }
                TableReference::RangeReference((first, last)) => (index(first)?, index(last)?),
            };
            if !columns[first].deleted && !columns[last].deleted {
                return None;
            }
            let mut surviving = columns[first.min(last)..=first.max(last)]
                .iter()
                .filter(|column| !column.deleted);
            let Some(left) = surviving.next() else {
                return Some("#REF!".into());
            };
            let right = surviving.next_back().unwrap_or(left);
            let (first, last) = if first <= last {
                (left, right)
            } else {
                (right, left)
            };
            let escape = |column: &DeletedTableColumn| {
                let mut name = String::new();
                for c in column.name.chars() {
                    if "[]#@'".contains(c) {
                        name.push('\'');
                    }
                    name.push(c);
                }
                name
            };
            let first = escape(first);
            let last = escape(last);
            let specifier = match specifier {
                None => "",
                Some(TableSpecifier::All) => "[#All],",
                Some(TableSpecifier::Data) => "[#Data],",
                Some(TableSpecifier::Headers) => "[#Headers],",
                Some(TableSpecifier::ThisRow) => "[#This Row],",
                Some(TableSpecifier::Totals) => "[#Totals],",
            };
            Some(format!("{name}[{specifier}[{first}]:[{last}]]"))
        },
    )
}

fn remove_worksheet_table(
    package: &mut crate::formats::Package,
    worksheet: &mut crate::formats::Element,
    sheet_part: &str,
    table_part: &str,
) -> Result<()> {
    use crate::formats::{Node, relpath, resolve_part};

    if package.parts.contains_key(&relpath(table_part)) {
        return Err("関連パーツを持つテーブルの全列削除は対応中です".into());
    }
    let rel_part = relpath(sheet_part);
    let mut relationships = package.get(&rel_part)?;
    let id = relationships
        .elements()
        .find_map(|node| {
            let target = node.attr("Target")?;
            (node
                .attr("Type")
                .is_some_and(|kind| kind.ends_with("/table"))
                && node.attr("TargetMode") != Some("External")
                && resolve_part(sheet_part, target).is_ok_and(|path| path == table_part))
            .then(|| node.attr("Id"))
            .flatten()
        })
        .ok_or("テーブルのリレーションシップがありません")?
        .to_owned();
    let tables = worksheet
        .child_mut("tableParts")
        .ok_or("シートのテーブル一覧がありません")?;
    tables.children.retain(|node| {
        !matches!(node, Node::Element(node)
        if node.local() == "tablePart" && node.attr("r:id") == Some(&id))
    });
    let count = tables
        .elements()
        .filter(|node| node.local() == "tablePart")
        .count();
    if count == 0 {
        worksheet.remove("tableParts");
    } else {
        tables.set("count", &count.to_string());
    }
    relationships.children.retain(|node| {
        !matches!(node, Node::Element(node)
        if node.local() == "Relationship" && node.attr("Id") == Some(&id))
    });
    package.put(&rel_part, &relationships);
    let mut content_types = package.get("[Content_Types].xml")?;
    let name = format!("/{table_part}");
    content_types.children.retain(|node| {
        !matches!(node, Node::Element(node)
        if node.local() == "Override" && node.attr("PartName") == Some(&name))
    });
    package.put("[Content_Types].xml", &content_types);
    package.parts.remove(table_part);
    Ok(())
}

fn delete_table_columns(table: &mut crate::formats::Element, old: PrintArea, edit: Edit) {
    use crate::formats::Node;
    if edit.delete
        && matches!(edit.axis, Axis::Column)
        && let Some(columns) = table.child_mut("tableColumns")
    {
        let mut index = old.1;
        columns.children.retain(|node| {
            if !matches!(node, Node::Element(column) if column.local() == "tableColumn") {
                return true;
            }
            let keep = edit.position(index).is_some();
            index += 1;
            keep
        });
        if let Some((first, last)) = edit.interval(old.1, old.3) {
            columns.set("count", &(last - first + 1).to_string());
        }
    }
}

fn move_worksheet_links(
    xml: &mut crate::formats::Element,
    on_edited_sheet: bool,
    edited_name: &str,
    edit: Edit,
) -> Result<bool> {
    use crate::formats::Node;

    let Some(links) = xml.child_mut("hyperlinks") else {
        return Ok(false);
    };
    let mut changed = false;
    let mut children = Vec::new();
    for mut node in std::mem::take(&mut links.children) {
        if let Node::Element(link) = &mut node
            && link.local() == "hyperlink"
        {
            if on_edited_sheet {
                let old = link
                    .attr("ref")
                    .and_then(range)
                    .ok_or("リンク元の参照が不正です")?;
                let Some(new) = edit.rect(old) else {
                    if !edit.delete {
                        return Err("リンク元が末尾を超えるため挿入できません".into());
                    }
                    changed = true;
                    continue;
                };
                if new != old {
                    let reference = if new.0 == new.2 && new.1 == new.3 {
                        address(new.0, new.1)
                    } else {
                        rect_text(new)
                    };
                    link.set("ref", &reference);
                    changed = true;
                }
            }
            // A relationship-backed link can have a location inside an external file.
            if link.attr("r:id").is_none()
                && let Some(location) = link.attr("location")
                && let Some(moved) =
                    move_hyperlink_location(location, on_edited_sheet, edited_name, edit)?
            {
                link.set("location", &moved);
                changed = true;
            }
        }
        children.push(node);
    }
    links.children = children;
    if changed && links.elements().next().is_none() {
        xml.remove("hyperlinks");
    }
    Ok(changed)
}

fn move_hyperlink_location(
    location: &str,
    on_edited_sheet: bool,
    edited_name: &str,
    edit: Edit,
) -> Result<Option<String>> {
    let body = location.strip_prefix('#').unwrap_or(location);
    let (prefix, reference) = if let Some((scope, reference)) = body.rsplit_once('!') {
        let name = scope
            .strip_prefix('\'')
            .and_then(|name| name.strip_suffix('\''))
            .unwrap_or(scope)
            .replace("''", "'");
        if name.to_lowercase() != edited_name.to_lowercase() {
            return Ok(None);
        }
        (&location[..location.len() - reference.len()], reference)
    } else if on_edited_sheet {
        (&location[..location.len() - body.len()], body)
    } else {
        return Ok(None);
    };
    let Some(old) = range(reference) else {
        return Ok(None);
    };
    let Some(new) = edit.rect(old) else {
        if !edit.delete {
            return Err("リンク先が末尾を超えるため挿入できません".into());
        }
        return Ok(Some("#REF!".into()));
    };
    if new == old {
        return Ok(None);
    }
    let new_reference = PrintRegion::Cells(new).reference(true);
    let reference = if reference.contains(':') {
        &new_reference
    } else {
        new_reference.split_once(':').unwrap().0
    };
    Ok(Some(format!("{prefix}{reference}")))
}
// Insertion at the outer edge of a range normally leaves it unchanged.
// For formula-bearing details, include them in an immediately adjacent total.
fn extend_detail_total(
    formula: &str,
    axis: Axis,
    donor: (u32, u32),
    count: u32,
) -> Option<String> {
    let (function, args) = formula.strip_prefix('=')?.strip_suffix(')')?.split_once('(')?;
    let (prefix, reference) = match function.to_ascii_uppercase().as_str() {
        "SUM" | "COUNT" | "COUNTA" | "AVERAGE" | "MAX" | "MIN" => (String::new(), args),
        "SUBTOTAL" => {
            let (code, reference) = args.split_once(',')?;
            if !matches!(code.parse::<u32>().ok()?, 1..=11 | 101..=111) { return None; }
            (format!("{code},"), reference)
        }
        _ => return None,
    };
    let (start, end) = reference.split_once(':')?;
    let (r, c) = parse_address(start)?;
    if parse_address(end)? != donor { return None; }
    let (row, col) = match axis {
        Axis::Row if r <= donor.0 && c == donor.1 => (donor.0 + count, c),
        Axis::Column if r == donor.0 && c <= donor.1 => (r, donor.1 + count),
        _ => return None,
    };
    let col_lock = if end.starts_with('$') { "$" } else { "" };
    let row_lock = if end.trim_start_matches('$').contains('$') { "$" } else { "" };
    let letters = column_heading(col, false);
    Some(format!("={function}({prefix}{start}:{col_lock}{letters}{row_lock}{row})"))
}

// Inserting at the boundary of a sum does not move its last reference.
// Only extend a total immediately following the pasted cells in the same lane.
pub(crate) fn include_inserted_details(
    doc: &mut Document,
    index: usize,
    axis: Axis,
    (top, left, bottom, right): PrintArea,
) -> Result<()> {
    let limits = doc.sheet_cell_limits();
    let (first, last, at, end, limit) = match axis {
        Axis::Row => (left, right, top, bottom, limits.0),
        Axis::Column => (top, bottom, left, right, limits.1),
    };
    if at <= 1 || end >= limit {
        return Ok(());
    }
    let Content::Sheets(ss) = &doc.content else { return Ok(()) };
    let sheet = &ss[index];
    let mut changes = Vec::new();
    for lane in first..=last {
        let position = |n| if axis == Axis::Row { (n, lane) } else { (lane, n) };
        let (row, col) = position(end + 1);
        let Some(total) = sheet.cell(row, col) else { continue };
        let Some(updated) = extend_detail_total(&total.input, axis, position(at - 1), end - at + 1)
            else { continue };
        if sheet.fixed_arrays.contains(&address(row, col)) {
            continue;
        }
        sheet.check_result_range((row, col, row, col))?;
        changes.push((row, col, updated));
    }
    if changes.is_empty() {
        return Ok(());
    }
    if doc.is_legacy_xls() {
        let mut compiler = crate::formats::XlsFormulaCompiler::for_document(doc, ss)?;
        for (r, c, formula) in &changes {
            compiler.check_cell(formula, &sheet.name, *r, *c)?;
        }
    }
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    for (r, c, formula) in changes {
        ss[index].ensure_cell(r, c).set_input(formula);
    }
    Ok(())
}

#[test]
fn detail_totals_only_extend_single_aligned_ranges() {
    let rows = |s| extend_detail_total(s, Axis::Row, (5, 2), 3);
    assert_eq!(rows("=SUBTOTAL(109,$B2:$B$5)").as_deref(), Some("=SUBTOTAL(109,$B2:$B$8)"));
    assert_eq!(extend_detail_total("=SUM(A5:B5)", Axis::Column, (5, 2), 1).as_deref(), Some("=SUM(A5:C5)"));
    for s in ["=SUM(A1:B5)", "=SUM(B1:B4)", "=SUM(B2:B5,10)", "=SUM(B2:B5)*2",
              "=SUM(Sheet2!B2:B5)", "=PRODUCTX(B2:B5)", "=SUBTOTAL(99,B2:B5)"] {
        assert_eq!(rows(s), None, "{s}");
    }
}

pub fn apply(
    doc: &mut Document,
    sheet: usize,
    axis: Axis,
    action: Action,
    at: u32,
    count: u32,
) -> Result<()> {
    if let Content::Sheets(sheets) = &doc.content
        && sheets.get(sheet).is_some_and(|s| !s.xls_validation.is_empty())
    {
        return Err("旧 XLS の入力規則があるシートの行列操作は未対応です".into());
    }
    let (row_limit, column_limit) = doc.sheet_cell_limits();
    let limit = match axis {
        Axis::Row => row_limit,
        Axis::Column => column_limit,
    };
    if at == 0 || count == 0 || at > limit || count > limit - at + 1 {
        return Err("行列の操作範囲が不正です".into());
    }
    if let Content::Sheets(sheets) = &doc.content
        && sheets.get(sheet).is_some_and(|s| s.cells_protected())
    {
        return Err("保護されたシートでは行や列を挿入・削除できません".into());
    }
    if let Content::Sheets(sheets) = &doc.content
        && sheets.get(sheet).is_some_and(|s| s.pending_auto_filter.is_some() || s.pending_table_filter)
    {
        return Err("絞り込み条件を保存してから行や列を挿入・削除してください".into());
    }
    let isolated = crate::formats::isolate_shared_drawings(doc)?;
    let source = isolated.as_ref().unwrap_or(doc);
    let prepared = if let Content::Sheets(sheets) = &source.content
        && (!source.xls_defined_names.is_empty()
            || sheets
                .iter()
                .any(|s| !s.charts.is_empty() || s.group_placements().next().is_some()))
    {
        Some(crate::formats::materialize_sheet_edit(source)?)
    } else {
        None
    };
    let input = prepared.as_ref().unwrap_or(source);
    let Content::Sheets(sheets) = &input.content else {
        return Err("表計算ではありません".into());
    };
    let target = sheets.get(sheet).ok_or("シートがありません")?;
    if target.print.unsupported_legacy_print_range.is_some() {
        return Err(
            "未対応のXLS印刷範囲があるシートは、範囲を指定し直してから行列編集してください".into(),
        );
    }
    if sheets
        .iter()
        .any(|s| !s.print.unsupported_print_titles.is_empty())
    {
        return Err("未対応の繰り返し見出しを含むブックの行列編集は対応中です".into());
    }
    if sheets.iter().any(Sheet::has_extended_conditional) {
        return Err("拡張条件付き書式を含むブックの行列編集は対応中です".into());
    }
    for drawing_sheet in sheets {
        if !crate::formats::structural_drawings_supported(input, drawing_sheet)? {
            return Err("未対応の描画要素を含むブックの行列編集は対応中です".into());
        }
    }
    if target
        .pictures
        .iter()
        .map(|p| &p.anchor)
        .chain(target.shapes.iter().map(|s| &s.anchor))
        .chain(target.charts.iter().filter_map(|c| c.anchor.as_ref()))
        .any(|anchor| anchor.bounds(target).is_none())
    {
        return Err("描画オブジェクトの配置が不正なため行列編集できません".into());
    }
    if input
        .package
        .as_ref()
        .is_some_and(|p| p.parts.keys().any(|k| k.contains("/externalLinks/")))
    {
        return Err("外部リンクを含むブックの行列編集は対応中です".into());
    }
    if let Some(package) = &input.package {
        for name in package
            .parts
            .keys()
            .filter(|n| n.starts_with("xl/worksheets/") && n.ends_with(".xml"))
        {
            let xml = package.get(name)?;
            if xml.child("extLst").is_some() {
                return Err("拡張を含むシートの行列編集は対応中です".into());
            }
        }
    }
    // References on other sheets can change too. Cached-only groups cannot
    // be safely rewritten by the calculation engine.
    if sheets.iter().any(|s| s.result_ranges.keys().any(|key| {
        !s.fixed_arrays.contains(key) || !s.calculated_array_cells.contains(key)
    })) {
        return Err("保存値に依存する配列数式・データテーブルがあるため行列を編集できません".into());
    }
    let edit = Edit {
        axis,
        at,
        count,
        delete: matches!(action, Action::Delete),
        limit,
    };
    let mut relocated_arrays = BTreeMap::new();
    for group @ (a, b, z, d) in target.result_ranges.values().copied() {
        let Some(moved) = edit.rect(group) else {
            if edit.delete {
                // The entire group is removed along with its rows or columns.
                continue;
            }
            return Err("配列数式がシートの末尾を超えるため挿入できません".into());
        };
        if moved.2 - moved.0 != z - a || moved.3 - moved.1 != d - b {
            return Err(format!(
                "配列数式 {}:{} の途中では行や列を挿入・削除できません",
                address(a, b), address(z, d)
            ));
        }
        relocated_arrays.insert(address(moved.0, moved.1), moved);
    }
    let deleted_rows = (edit.delete && matches!(axis, Axis::Row)).then_some(at..at + count);
    let pivot_updates = crate::formats::pivot_cache::remap_sheet_ranges(
        input,
        target,
        deleted_rows,
        |area, source| {
            let next = edit
                .rect(area)
                .ok_or("ピボット範囲が消えるかシートの上限を超えます")?;
            if next.2 - next.0 != area.2 - area.0 || next.3 - next.1 != area.3 - area.1 {
                let edits_data_rows =
                    source && matches!(axis, Axis::Row) && at > area.0 && next.2 > next.0;
                if !edits_data_rows {
                    return Err("ピボット範囲の内部に対する行列編集は対応中です".into());
                }
            }
            Ok(next)
        },
    )?;
    let columns = matches!(axis, Axis::Column);
    let title_text = if columns {
        &target.print.repeat_columns
    } else {
        &target.print.repeat_rows
    };
    let repeated =
        print_title_ranges(title_text, columns).ok_or("繰り返し見出しの設定が不正です")?;
    if !edit.delete && repeated.iter().any(|&(a, b)| edit.interval(a, b).is_none()) {
        return Err("繰り返し見出しが末尾を超えるため挿入できません".into());
    }
    for merged in &target.merges {
        let area = range(merged).ok_or("結合範囲が不正なため行列編集できません")?;
        if !edit.delete && edit.rect(area).is_none() {
            return Err("結合範囲が末尾を超えるため挿入できません".into());
        }
    }
    let mut moved_print_range = match sheet_print_areas(&target.print.range, target) {
        Ok(areas) if areas.is_empty() => String::new(),
        Ok(areas) => {
            let mut moved = Vec::new();
            for area in areas {
                if let Some(area) = edit.print_region(area) {
                    moved.push(area.reference(false));
                } else if !edit.delete {
                    return Err("印刷範囲が末尾を超えるため挿入できません".into());
                }
            }
            if moved.is_empty() {
                return Err(
                    "指定した印刷範囲がすべて削除されます。印刷範囲を変更してください".into(),
                );
            }
            moved.join(",")
        }
        Err(_) => crate::formats::xlsx::move_dynamic_print_ranges(
            input.package.as_deref(),
            sheet,
            target,
            sheets,
            edit.delete,
            |region| match region {
                PrintRegion::Rows(1, 1_048_576) | PrintRegion::Columns(1, 16_384) => Some(region),
                _ => edit.print_region(region),
            },
        )?,
    };
    let mut moved_print_titles = target
        .print
        .print_title_formula
        .as_deref()
        .and_then(|formula| {
            crate::formats::xlsx::move_print_titles(formula, &target.name, edit.delete, |region| {
                edit.print_region(region)
            })
        });
    let mut next = input.clone();
    let mut print_names_changed = false;
    let deleted_columns = deleted_table_columns(input, target, edit)?;
    let mut has_tables = false;
    let mut inserted_table_cells = Vec::new();
    let mut inherited_outline = if !edit.delete && at > 1 {
        let levels = match axis {
            Axis::Row => &target.row_outline_levels,
            Axis::Column => &target.column_outline_levels,
        };
        levels
            .get(&(at - 1))
            .copied()
            .unwrap_or(0)
            .min(levels.get(&at).copied().unwrap_or(0))
    } else {
        0
    };
    let mut page_break_xml = target.page_break_xml.clone();
    let formula_names = input.package.as_ref().map_or_else(Vec::new, |package| {
        conditional_refs::formula_names(package, sheets.len())
    });
    if let Some(package) = &mut next.package {
        for (index, model) in sheets.iter().enumerate() {
            let Some(part) = model.source_part.as_deref() else {
                continue;
            };
            let mut xml = package.get(part)?;
            let mut worksheet_changed = false;
            for (table_part, mut table) in crate::formats::pivot_cache::worksheet_tables(
                package,
                part,
                &input.pivot_record_edits,
            )? {
                has_tables = true;
                if table.child("extLst").is_some() {
                    return Err("拡張を含むテーブルの行列編集は対応中です".into());
                }
                let old = table
                    .attr("ref")
                    .and_then(range)
                    .ok_or("テーブル範囲が不正です")?;
                if index == sheet
                    && edit.delete
                    && matches!(axis, Axis::Column)
                    && edit.interval(old.1, old.3).is_none()
                {
                    remove_worksheet_table(
                        std::sync::Arc::make_mut(package),
                        &mut xml,
                        part,
                        &table_part,
                    )?;
                    next.pivot_record_edits.remove(&table_part);
                    worksheet_changed = true;
                    continue;
                }
                let mut changed = index == sheet && move_table(&mut table, edit)?;
                changed |= conditional_refs::move_table_formulas(
                    &mut table,
                    old,
                    sheets,
                    &formula_names,
                    (index, sheet),
                    edit,
                    &deleted_columns,
                    &mut inserted_table_cells,
                )?;
                if index == sheet {
                    insert_table_columns(&mut table, old, edit, &mut inserted_table_cells)?;
                    if table
                        .attr("ref")
                        .and_then(range)
                        .is_some_and(|new| new.3 - new.1 < old.3 - old.1)
                    {
                        delete_table_columns(&mut table, old, edit);
                    }
                }
                if changed {
                    std::sync::Arc::make_mut(package).put(&table_part, &table);
                    next.pivot_record_edits.remove(&table_part);
                }
            }
            let mut changed = worksheet_changed;
            changed |= move_worksheet_links(&mut xml, index == sheet, &target.name, edit)?;
            changed |= conditional_refs::move_validations(
                &mut xml,
                sheets,
                &formula_names,
                index,
                sheet,
                edit,
            )?;
            if index == sheet {
                let (columns_changed, column_outline) = move_worksheet_columns(&mut xml, edit)?;
                changed |= columns_changed;
                if inherited_outline == 0 {
                    inherited_outline = if matches!(axis, Axis::Column) {
                        column_outline
                    } else {
                        inserted_row_outline(&xml, target, edit)
                    };
                }
                changed |= move_worksheet_filter(&mut xml, edit)?;
                changed |= move_worksheet_sort(&mut xml, edit)?;
                changed |= edit.remap_xlsx_break_groups(&mut xml, target, &mut page_break_xml)?;
            }
            if changed {
                std::sync::Arc::make_mut(package).put(part, &xml);
            }
            let relationship_part = crate::formats::relpath(part);
            if let Some(links) = xml.child("hyperlinks")
                && package.parts.contains_key(&relationship_part)
            {
                let ids: BTreeSet<_> = links
                    .elements()
                    .filter(|link| link.local() == "hyperlink")
                    .filter_map(|link| link.attr("r:id"))
                    .collect();
                let mut relationships = package.get(&relationship_part)?;
                let mut changed = false;
                for relationship in relationships
                    .elements_mut()
                    .filter(|node| node.attr("Id").is_some_and(|id| ids.contains(id)))
                {
                    changed |= crate::sheet_rename::remap_hyperlink_relationship(
                        relationship,
                        |location| {
                            move_hyperlink_location(location, index == sheet, &target.name, edit)
                        },
                    )?;
                }
                if changed {
                    std::sync::Arc::make_mut(package).put(&relationship_part, &relationships);
                }
            }
        }
        if package.parts.contains_key("xl/workbook.xml") {
            let mut book = package.get("xl/workbook.xml")?;
            let original = book.bytes();
            crate::formats::xlsx::remap_defined_ranges(
                &mut book,
                (row_limit, column_limit),
                sheets,
                &[
                    input.title.clone(),
                    input
                        .path
                        .as_ref()
                        .and_then(|path| path.file_name())
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ],
                &target.name,
                edit.delete,
                |region| match region {
                    PrintRegion::Rows(1, 1_048_576) | PrintRegion::Columns(1, 16_384) => {
                        Some(region)
                    }
                    _ => edit.print_region(region),
                },
            )?;
            if edit.delete && sheet_print_areas(&moved_print_range, target).is_err() {
                moved_print_range = crate::formats::xlsx::remove_deleted_named_print_regions(
                    &book,
                    sheet,
                    &target.name,
                    &moved_print_range,
                )
                .ok_or("指定した印刷範囲がすべて削除されます。印刷範囲を変更してください")?;
            }
            if edit.delete
                && let Some(formula) = &moved_print_titles
            {
                moved_print_titles = crate::formats::xlsx::remove_deleted_named_print_regions(
                    &book,
                    sheet,
                    &target.name,
                    formula,
                );
            }
            if book.bytes() != original {
                print_names_changed = true;
                std::sync::Arc::make_mut(package).put("xl/workbook.xml", &book);
            }
        }
        for (part, xml) in pivot_updates.parts {
            std::sync::Arc::make_mut(package).put(&part, &xml);
            next.pivot_record_edits.remove(&part);
        }
    }
    let mut calc = ironcalc_base::Model::new_empty("Edit", "en", "System", "en")?;
    for _ in 1..sheets.len() {
        calc.new_sheet();
    }
    for i in 0..sheets.len() {
        calc.rename_sheet_by_index(i as u32, &format!("wxele_edit_temp_{i}"))?;
    }
    for (i, s) in sheets.iter().enumerate() {
        calc.rename_sheet_by_index(i as u32, &s.name)?;
    }
    if let Some(package) = &input.package {
        let names =
            crate::formats::xlsx::calculation_defined_names(package, &calc.workbook.worksheets);
        if !names.is_empty() {
            calc.workbook.defined_names = names;
            calc = ironcalc_base::Model::from_workbook(calc.workbook, "en")?;
        }
    }
    for (i, s) in sheets.iter().enumerate() {
        for (addr, cell) in &s.cells {
            let (r, c) = parse_address(addr).ok_or("セル位置が不正です")?;
            let input = if has_tables && cell.input.starts_with('=') && cell.input.contains('[') {
                crate::sheet_clipboard::formulas::mask_table_references(&cell.input)?.0
            } else {
                cell.input.clone()
            };
            calc.set_user_input(i as u32, r as i32, c as i32, input)?;
        }
    }
    match (axis, action) {
        (Axis::Row, Action::Insert | Action::InsertFormulas) => calc.insert_rows(sheet as u32, at as i32, count as i32)?,
        (Axis::Row, Action::Delete) => calc.delete_rows(sheet as u32, at as i32, count as i32)?,
        (Axis::Column, Action::Insert | Action::InsertFormulas) => {
            calc.insert_columns(sheet as u32, at as i32, count as i32)?
        }
        (Axis::Column, Action::Delete) => {
            calc.delete_columns(sheet as u32, at as i32, count as i32)?
        }
    }
    let mut cells = BTreeMap::new();
    for (addr, cell) in &target.cells {
        let (r, c) = parse_address(addr).ok_or("セル位置が不正です")?;
        let position = edit.position(match axis {
            Axis::Row => r,
            Axis::Column => c,
        });
        if let Some(value) = position {
            cells.insert(
                match axis {
                    Axis::Row => address(value, c),
                    Axis::Column => address(r, value),
                },
                cell.clone(),
            );
        } else if !edit.delete {
            return Err("末尾のセルを押し出すため挿入できません".into());
        }
    }
    if !edit.delete {
        let donor = at.saturating_sub(1).max(1);
        let donors = target
            .cells
            .iter()
            .filter_map(|(addr, cell)| {
                let (r, c) = parse_address(addr)?;
                let (along, across) = match axis {
                    Axis::Row => (r, c),
                    Axis::Column => (c, r),
                };
                (along == donor).then_some((across, cell))
            })
            .collect::<Vec<_>>();
        let copies = (donors.len() as u64) * u64::from(count);
        if copies > 1_000_000 {
            return Err(
                "挿入部分のセル書式が100万セルを超えます。範囲を分けて操作してください".into(),
            );
        }
        for value in at..at + count {
            for &(across, donor) in &donors {
                let addr = match axis {
                    Axis::Row => address(value, across),
                    Axis::Column => address(across, value),
                };
                cells.insert(
                    addr,
                    Cell {
                        style: donor.style.clone(),
                        source_style: donor.source_style.clone(),
                        original_style: donor.original_style.clone(),
                        ..Cell::default()
                    },
                );
            }
        }
    }
    let Content::Sheets(out) = &mut next.content else {
        unreachable!()
    };
    out[sheet].cells = cells;
    out[sheet].fixed_arrays = relocated_arrays.keys().cloned().collect();
    out[sheet].result_ranges = relocated_arrays;
    let mut legacy_compiler = input
        .is_legacy_xls()
        .then(|| crate::formats::XlsFormulaCompiler::for_document(input, sheets))
        .transpose()?;
    for (i, s) in out.iter_mut().enumerate() {
        crate::formats::remap_xls_locations(&mut s.xls_hyperlinks, |location| {
            move_hyperlink_location(location, i == sheet, &target.name, edit)
        })?;
        for (addr, cell) in &mut s.cells {
            if cell.input.starts_with('=') {
                let (r, c) = parse_address(addr).unwrap();
                let mut moved = calc
                    .get_cell_formula(i as u32, r as i32, c as i32)?
                    .ok_or("移動後の数式を取得できません")?;
                if has_tables && cell.input.contains('[') {
                    let (_, references) =
                        crate::sheet_clipboard::formulas::mask_table_references(&cell.input)?;
                    for (placeholder, reference) in references {
                        if !moved.contains(&placeholder) {
                            return Err("移動後の構造化参照を復元できません".into());
                        }
                        moved = moved.replacen(&placeholder, &reference, 1);
                    }
                }
                let local_table = (i == sheet && !deleted_columns.is_empty())
                    .then(|| {
                        let old_column = if c >= edit.at { c + edit.count } else { c };
                        deleted_columns.iter().find_map(|(name, (area, _))| {
                            ((area.0..=area.2).contains(&r)
                                && (area.1..=area.3).contains(&old_column))
                            .then_some(name.as_str())
                        })
                    })
                    .flatten();
                let moved = invalidate_deleted_columns(&moved, &deleted_columns, local_table)?;
                if moved != cell.input
                    && let Some(compiler) = &mut legacy_compiler
                {
                    compiler.check_cell(&moved, &s.name, r, c)?;
                }
                if s.fixed_arrays.contains(addr) {
                    cell.original_input = Some(moved.clone());
                }
                cell.input = moved;
            }
        }
    }
    if input.package.is_none() && !page_break_xml.is_empty() {
        let mut root = crate::formats::Element::new("worksheet").with(
            "xmlns",
            "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
        );
        edit.remap_xlsx_break_groups(&mut root, target, &mut page_break_xml)?;
    }
    let s = &mut out[sheet];
    s.page_break_xml = page_break_xml;
    for (row, column, input) in inserted_table_cells {
        s.ensure_cell(row, column).input = input;
    }
    let move_note = |row, col| {
        let position = match axis {
            Axis::Row => edit.position(row).map(|row| (row, col)),
            Axis::Column => edit.position(col).map(|col| (row, col)),
        };
        if position.is_none() && !edit.delete {
            return Err("注釈のあるセルを末尾から押し出すため挿入できません".into());
        }
        Ok(position)
    };
    if let Some(package) = &input.package {
        crate::formats::xlsx::remap_sheet_notes(package, s, sheets, move_note)?;
        if edit.delete {
            crate::formats::xlsx::remove_unreferenced_moved_threads(package, out, &sheets[sheet])?;
        }
    }
    let s = &mut out[sheet];
    for (cell, mut note) in std::mem::take(&mut s.legacy_notes) {
        let (row, col) = parse_address(&cell).ok_or("XLS 注釈のセル番地が不正です")?;
        if let Some((row, col)) = move_note(row, col)? {
            if let Some(DrawingAnchor::TwoCell { from, to }) = &mut note.anchor {
                edit.point(from)?;
                edit.point(to)?;
            }
            s.legacy_notes.insert(address(row, col), note);
        }
    }
    let row = matches!(axis, Axis::Row);
    let selected = s.active_cell.unwrap_or((1, 1));
    let axis_position = |(r, c)| if row { r } else { c };
    let with_position = |(r, c), position| if row { (position, c) } else { (r, position) };
    let moved_range = s.selection_end.and_then(|end| {
        let anchor = axis_position(selected);
        let endpoint = axis_position(end);
        let (first, last) = (anchor.min(endpoint), anchor.max(endpoint));
        let (first, last) = if first == 1 && last == limit {
            (first, last)
        } else if !edit.delete && last >= edit.at {
            (
                edit.position(first)?,
                last.saturating_add(edit.count).min(limit),
            )
        } else {
            edit.interval(first, last)?
        };
        let (anchor, endpoint) = if anchor <= endpoint {
            (first, last)
        } else {
            (last, first)
        };
        Some((
            with_position(selected, anchor),
            with_position(end, endpoint),
        ))
    });
    for cell in [&mut s.active_cell, &mut s.view_origin]
        .into_iter()
        .flatten()
    {
        let (r, c) = *cell;
        let position = if row { r } else { c };
        let moved = edit.position(position).unwrap_or(edit.at);
        *cell = if row { (moved, c) } else { (r, moved) };
    }
    s.selection_end = moved_range.and_then(|(anchor, end)| {
        s.active_cell = Some(anchor);
        (anchor != end).then_some(end)
    });
    let legacy = input.is_legacy_xls();
    let break_limit = limit;
    edit.partial_breaks(&mut s.print.partial_row_breaks, row, legacy, break_limit)?;
    edit.partial_breaks(
        &mut s.print.partial_column_breaks,
        !row,
        legacy,
        break_limit,
    )?;
    match axis {
        Axis::Row => {
            s.source_rows = edit.map(&s.source_rows, false)?;
            s.row_outline_levels = edit.map(&s.row_outline_levels, false)?;
            s.collapsed_rows = edit.set(&s.collapsed_rows)?;
            s.individually_hidden_outline_rows = edit.set(&s.individually_hidden_outline_rows)?;
            s.heights = edit.map(&s.heights, true)?;
            s.automatic_row_heights = edit.map(&s.automatic_row_heights, true)?;
            s.row_styles = edit.map(&s.row_styles, true)?;
            s.hidden_rows = edit.set(&s.hidden_rows)?;
            if inherited_outline > 0 {
                for row in at..at + count {
                    s.row_outline_levels.insert(row, inherited_outline);
                }
                if target.row_hidden(at - 1) && target.row_hidden(at) {
                    s.hidden_rows.extend(at..at + count);
                }
            }
            s.print.row_breaks = edit.whole_breaks(&s.print.row_breaks, break_limit)?;
            s.print.repeat_rows = print_title_text(
                merge_title_ranges(
                    repeated
                        .into_iter()
                        .filter_map(|(a, b)| edit.interval(a, b))
                        .collect(),
                ),
                false,
            );
        }
        Axis::Column => {
            s.widths = edit.map(&s.widths, true)?;
            s.automatic_column_widths = edit.map(&s.automatic_column_widths, true)?;
            s.column_styles = edit.map(&s.column_styles, true)?;
            s.hidden_columns = edit.set(&s.hidden_columns)?;
            s.column_outline_levels = edit.map(&s.column_outline_levels, true)?;
            s.collapsed_columns = edit.set(&s.collapsed_columns)?;
            s.individually_hidden_outline_columns =
                edit.set(&s.individually_hidden_outline_columns)?;
            if inherited_outline > 0 {
                s.column_outline_levels
                    .extend((at..at + count).map(|column| (column, inherited_outline)));
                if target.column_hidden(at - 1) && target.column_hidden(at) {
                    s.hidden_columns.extend(at..at + count);
                }
            }
            s.print.column_breaks = edit.whole_breaks(&s.print.column_breaks, break_limit)?;
            s.print.repeat_columns = print_title_text(
                merge_title_ranges(
                    repeated
                        .into_iter()
                        .filter_map(|(a, b)| edit.interval(a, b))
                        .collect(),
                ),
                true,
            );
        }
    }
    for mut picture in std::mem::take(&mut s.pictures) {
        if edit.anchor(&mut picture.anchor, s)? {
            s.pictures.push(picture);
        }
    }
    for mut shape in std::mem::take(&mut s.shapes) {
        if edit.anchor(&mut shape.anchor, s)? {
            s.shapes.push(shape);
        }
    }
    for mut chart in std::mem::take(&mut s.charts) {
        let mut anchor = chart.anchor.take().ok_or("グラフのアンカーがありません")?;
        if edit.anchor(&mut anchor, s)? {
            chart.anchor = Some(anchor);
            s.charts.push(chart);
        }
    }
    for mut link in std::mem::take(&mut s.xls_hyperlinks) {
        if let Some(area) = edit.rect(link.area) {
            if area.2 > 65536 || area.3 > 256 {
                return Err("XLS のリンクがシートの末尾を超えます".into());
            }
            link.area = area;
            s.xls_hyperlinks.push(link);
        } else if !edit.delete {
            return Err("XLS のリンクがシートの末尾を超えます".into());
        }
    }
    s.merges = s
        .merges
        .iter()
        .filter_map(|m| range(m).and_then(|r| edit.rect(r)))
        .filter(|(a, b, z, d)| a != z || b != d)
        .map(rect_text)
        .collect();
    s.print.range = moved_print_range;
    s.print.print_title_formula = moved_print_titles;
    let mut changed_print_ranges = BTreeSet::from([sheet]);
    let mut changed_title_formulas = BTreeSet::new();
    if target.print.print_title_formula.is_some() {
        changed_title_formulas.insert(sheet);
    }
    let updated_workbook = if edit.delete && print_names_changed {
        next.package
            .as_deref()
            .map(|package| package.get("xl/workbook.xml"))
            .transpose()?
    } else {
        None
    };
    if let Content::Sheets(next_sheets) = &mut next.content {
        for (index, other) in next_sheets
            .iter_mut()
            .enumerate()
            .filter(|(index, _)| *index != sheet)
        {
            let mut range = crate::formats::xlsx::move_print_control_cells(
                &other.print.range,
                &target.name,
                edit.delete,
                |region| edit.print_region(region),
            )?;
            if print_names_changed
                && sheet_print_areas(&other.print.range, other).is_err()
                && crate::formats::xlsx::print_regions_for_range(
                    input.package.as_deref(),
                    index,
                    &sheets[index],
                    sheets,
                    &sheets[index].print.range,
                    crate::formats::xlsx::PrintRangeUse::Validate,
                )
                .is_ok()
            {
                if let Some(book) = &updated_workbook {
                    range = crate::formats::xlsx::remove_deleted_named_print_regions(
                        book,
                        index,
                        &other.name,
                        &range,
                    )
                    .ok_or("参照セルを削除すると別シートの印刷範囲がすべて失われます")?;
                }
                changed_print_ranges.insert(index);
            }
            if range != other.print.range {
                other.print.range = range;
                changed_print_ranges.insert(index);
            }
            if let Some(formula) = &other.print.print_title_formula {
                let mut moved = crate::formats::xlsx::remapped_print_control_cells(
                    formula,
                    &target.name,
                    edit.delete,
                    |region| edit.print_region(region),
                )?;
                if let Some(book) = &updated_workbook
                    && let Some(value) = &moved
                {
                    moved = crate::formats::xlsx::remove_deleted_named_print_regions(
                        book,
                        index,
                        &other.name,
                        value,
                    );
                }
                if print_names_changed || moved.as_deref() != Some(formula.as_str()) {
                    other.print.print_title_formula = moved;
                    changed_title_formulas.insert(index);
                }
            }
        }
    }
    if matches!(action, Action::InsertFormulas) {
        let Content::Sheets(out) = &mut next.content else { unreachable!() };
        let dest = &mut out[sheet];
        // Use the already relocated references as the copy source, just as
        // inserting first and then filling formulas would do.
        let mut parser = crate::sheet_clipboard::formulas::Parser::with_limits(
            sheets.iter().map(|s| s.name.clone()).collect(),
            (row_limit, column_limit),
        );
        let mut filled = 0;
        for (addr, source) in &target.cells {
            if !source.input.starts_with('=') || target.fixed_arrays.contains(addr) { continue; }
            let (r, c) = parse_address(addr).ok_or("セル位置が不正です")?;
            let along = if axis == Axis::Row { r } else { c };
            if along + 1 != at { continue; }
            let formula = dest.cells[addr].input.clone();
            for pos in at..at + count {
                let (row, col) = if axis == Axis::Row { (pos, c) } else { (r, pos) };
                let shifted = parser.shift_cell(
                    &formula, (&dest.name, r, c), (&dest.name, row, col), true, true,
                )?;
                if let Some(compiler) = &mut legacy_compiler {
                    compiler.check_cell(&shifted, &dest.name, row, col)?;
                }
                let cell = dest.ensure_cell(row, col);
                if !cell.input.is_empty() {
                    return Err("挿入先にテーブルのデータがあります".into());
                }
                cell.input = shifted;
                filled += 1;
            }
            let (tr, tc) = if axis == Axis::Row { (at + count, c) } else { (r, at + count) };
            if !dest.fixed_arrays.contains(&address(tr, tc))
                && let Some(total) = dest.cell(tr, tc)
                && let Some(updated) = extend_detail_total(&total.input, axis, (r, c), count)
            {
                if let Some(compiler) = &mut legacy_compiler {
                    compiler.check_cell(&updated, &dest.name, tr, tc)?;
                }
                dest.ensure_cell(tr, tc).input = updated;
            }
        }
        if filled == 0 {
            return Err(if axis == Axis::Row {
                "直上の行にコピーできる数式がありません"
            } else {
                "左隣の列にコピーできる数式がありません"
            }.into());
        }
    }
    next.dirty = true;
    conditional_refs::apply(&mut next, formula_names, sheet, edit)?;
    next.recalculate();
    if let Content::Sheets(updated) = &next.content
        && updated.iter().any(|s| s.fixed_arrays.iter().any(|key| !s.calculated_array_cells.contains(key)))
    {
        return Err("行列編集後の配列数式を再計算できません".into());
    }
    if !changed_title_formulas.is_empty()
        && let Content::Sheets(sheets) = &mut next.content
    {
        crate::formats::xlsx::sync_print_title_ranges(
            sheets,
            next.package.as_deref(),
            changed_title_formulas,
        )?;
    }
    if let Content::Sheets(sheets) = &next.content {
        for index in changed_print_ranges {
            let printed = &sheets[index];
            if sheet_print_areas(&printed.print.range, printed).is_err() {
                crate::formats::xlsx::print_regions_for_range(
                    next.package.as_deref(),
                    index,
                    printed,
                    sheets,
                    &printed.print.range,
                    crate::formats::xlsx::PrintRangeUse::Validate,
                )?;
            }
        }
    }
    groups::apply(&mut next, input, sheet, edit)?;
    chart_refs::apply(&mut next, input, &target.name, edit)?;
    crate::formats::pivot_cache::validate_remapped_named_sources(
        &next,
        &target.name,
        &pivot_updates.named_sources,
    )?;
    if !pivot_updates.resized_caches.is_empty() {
        match crate::formats::pivot_cache::prepare_refresh_resized(
            &next,
            &pivot_updates.resized_caches,
        ) {
            Ok(plan) => plan.apply(&mut next),
            Err(_) if !edit.delete => {
                // Retain the last complete output if the expanded layout cannot be refreshed.
                crate::formats::pivot_cache::schedule_expanded_caches(
                    &mut next,
                    &pivot_updates.resized_caches,
                )?;
            }
            Err(error) => return Err(error),
        }
    }
    *doc = next;
    Ok(())
}

#[test]
fn fixed_arrays_relocate_across_row_and_column_edits_without_splitting() {
    use crate::formats::xlsx;
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else { unreachable!() };
    let s = &mut ss[0];
    s.name = "明細".into();
    for (r, c, value) in [(2, 1, "2"), (2, 2, "3"), (3, 1, "4"), (3, 2, "5")] {
        s.ensure_cell(r, c).input = value.into();
    }
    s.fixed_arrays.insert("D2".into());
    s.result_ranges.insert("D2".into(), (2, 4, 3, 5));
    let cell = s.ensure_cell(2, 4);
    cell.input = "=A2:B3*10".into();
    cell.original_input = Some(cell.input.clone());
    cell.source_address = Some("D2".into());
    s.ensure_cell(4, 5).input = "=SUM(D2:E3)".into();
    s.ensure_cell(3, 5).style.bold = true;
    let mut other = Sheet::new("集計");
    other.fixed_arrays.insert("A1".into());
    other.result_ranges.insert("A1".into(), (1, 1, 2, 1));
    let cell = other.ensure_cell(1, 1);
    cell.input = "='明細'!D2:D3*2".into();
    cell.original_input = Some(cell.input.clone());
    cell.source_address = Some("A1".into());
    ss.push(other);
    doc.recalculate();
    let reload = |doc: &Document| {
        let mut doc = xlsx::read(xlsx::write(doc).unwrap()).unwrap();
        doc.recalculate();
        doc
    };
    let mut doc = reload(&doc);
    for (axis, at) in [(Axis::Row, 3), (Axis::Column, 5)] {
        for action in [Action::Insert, Action::Delete] {
            assert!(apply(&mut doc, 0, axis, action, at, 1).unwrap_err().contains("途中"));
        }
    }
    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 2).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 4, 1).unwrap();
    let mut doc = reload(&doc);
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].result_ranges["E4"], (4, 5, 5, 6));
    assert_eq!(ss[0].cells["E4"].input, "=A4:B5*10");
    assert!(ss[0].cells["F5"].style.bold);
    assert_eq!(ss[0].cells["F6"].value, "140");
    assert_eq!(ss[1].cells["A2"].value, "80");
    apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 2).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 4, 1).unwrap();
    let mut doc = reload(&doc);
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert_eq!(ss[0].result_ranges["D2"], (2, 4, 3, 5));
    assert_eq!(ss[0].cells["E4"].value, "140");
    assert_eq!(ss[1].cells["A2"].value, "80");
    apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 2).unwrap();
    let doc = reload(&doc);
    let Content::Sheets(ss) = &doc.content else { unreachable!() };
    assert!(ss[0].result_ranges.is_empty());
    assert!(ss[0].cells["E2"].input.contains("#REF!"));
}

#[test]
fn inserted_columns_inside_a_hidden_outline_stay_hidden_after_xlsx_save() {
    use crate::formats::xlsx;

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.column_outline_levels.extend([(2, 1), (3, 1)]);
    sheet.widths.insert(3, 0.);
    sheet.hidden_columns.insert(2);
    let mut doc = xlsx::read(xlsx::write(&doc).unwrap()).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 3, 1).unwrap();
    let doc = xlsx::read(xlsx::write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let sheet = &sheets[0];
    assert_eq!(sheet.column_outline_levels, [(2, 1), (3, 1), (4, 1)].into());
    assert!((2..=4).all(|column| sheet.column_hidden(column)));
    assert!(!sheet.column_hidden(5));
}

#[test]
fn structural_edits_move_the_saved_selection_and_keep_its_direction() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].active_cell = Some((6, 4));
    sheets[0].selection_end = Some((3, 2));

    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 2).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 4, 1).unwrap();
    let doc = crate::formats::xlsx::read(crate::formats::xlsx::write(&doc).unwrap()).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].active_cell, Some((8, 3)));
    assert_eq!(sheets[0].selection_end, Some((5, 2)));
}

#[test]
fn deleting_a_column_coalesces_identical_partial_row_breaks() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let span = PartialPageBreak {
        position: 3,
        first: 1,
        last: 4,
    };
    sheets[0].print.partial_row_breaks = vec![span, PartialPageBreak { last: 5, ..span }];
    let mut doc = crate::formats::xlsx::read(crate::formats::xlsx::write(&doc).unwrap()).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 5, 1).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.partial_row_breaks, [span]);
    let part = sheets[0].source_part.as_deref().unwrap();
    let saved = crate::formats::xlsx::write(&doc)
        .unwrap()
        .get(part)
        .unwrap();
    let breaks = saved.child("rowBreaks").unwrap();
    assert_eq!(breaks.attr("count"), Some("1"));
    assert_eq!(breaks.attr("manualBreakCount"), Some("1"));
    assert_eq!(breaks.elements().count(), 1);
}

#[test]
fn edited_sheet_recalculates_its_dynamic_print_titles() {
    use crate::formats::{Node, xlsx};

    let mut source = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut source.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 7).input = "2".into();
    sheet.ensure_cell(1, 8).input = "4".into();
    sheet.print.repeat_rows = "2:2".into();
    sheet.print.repeat_columns = "D:D".into();
    sheet.print.print_title_formula = Some("INDEX($1:$4,$G$1,0),$D:$D".into());
    source.recalculate();
    let mut named = xlsx::write(&source).unwrap();
    let part = "xl/workbook.xml";
    let mut book = named.get(part).unwrap();
    let definitions = book.child_mut("definedNames").unwrap();
    let title = definitions
        .elements_mut()
        .find(|entry| entry.attr("name") == Some("_xlnm.Print_Titles"))
        .unwrap();
    title.children = vec![Node::Text("INDEX($1:$4,TitleRow,0),$D:$D".into())];
    definitions.push(
        definitions
            .value_child("definedName", "('Sheet1'!$G$1+TitleBase)-1")
            .with("name", "TitleRow"),
    );
    definitions.push(
        definitions
            .value_child("definedName", "1")
            .with("name", "TitleBase"),
    );
    named.put(part, &book);
    let mut named = xlsx::read(named).unwrap();
    named.recalculate();

    for mut doc in [source, named] {
        apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
        apply(&mut doc, 0, Axis::Column, Action::Insert, 7, 1).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.repeat_rows, "2:2");
        let mut doc = xlsx::read(xlsx::write(&doc).unwrap()).unwrap();
        doc.recalculate();
        apply(&mut doc, 0, Axis::Column, Action::Delete, 8, 1).unwrap();
        for doc in [&doc, &xlsx::read(xlsx::write(&doc).unwrap()).unwrap()] {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert!(sheets[0].print.repeat_rows.is_empty());
            assert_eq!(sheets[0].print.repeat_columns, "D:D");
        }
    }
}
