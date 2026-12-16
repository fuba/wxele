use super::*;
use crate::formats::Node;
use crate::model::{Content, Document, WordTableColumnEdit};
fn blank_cell(parent: &Element, source: &Element) -> Result<Element> {
    let mut cell = parent.new_child("tc");
    if let Some(properties) = source.child_ns("tcPr", W) {
        let mut copied = cell.new_child("tcPr");
        for p in properties.elements().filter(|p| {
            p.namespace_uri() == Some(W)
                && matches!(
                    p.local(),
                    "cnfStyle"
                        | "tcBorders"
                        | "shd"
                        | "noWrap"
                        | "tcMar"
                        | "textDirection"
                        | "tcFitText"
                        | "vAlign"
                        | "hideMark"
                )
        }) {
            copied.push(p.clone());
        }
        cell.push(copied);
    }
    cell.push(empty_paragraph(&cell, source)?);
    Ok(cell)
}
fn patch_cell(cell: &mut Element, column: usize, span: usize, widths: &[u32]) {
    if cell.child_ns("tcPr", W).is_none() {
        cell.children
            .insert(0, Node::Element(cell.new_child("tcPr")));
    }
    let properties = cell.child_ns_mut("tcPr", W).unwrap();
    properties.remove_ns("tcW", W);
    properties.remove_ns("gridSpan", W);
    properties.push(
        properties.new_child("tcW").with("w:type", "dxa").with(
            "w:w",
            &widths[column..column + span]
                .iter()
                .sum::<u32>()
                .to_string(),
        ),
    );
    if span > 1 {
        properties.push(
            properties
                .new_child("gridSpan")
                .with("w:val", &span.to_string()),
        );
    }
    super::super::docx::order_cell_properties(properties);
}
fn patch_omission(
    row: &mut Element,
    name: &str,
    width_name: &str,
    original: usize,
    widths: &[u32],
    total: u32,
) {
    let Some(properties) = row.child_ns_mut("trPr", W) else {
        debug_assert!(widths.is_empty() && original == 0);
        return;
    };
    if original != widths.len() {
        if widths.is_empty() {
            properties.remove_ns(name, W);
            properties.remove_ns(width_name, W);
        } else {
            // An omitted edge can only grow if it already exists.
            properties
                .child_ns_mut(name, W)
                .unwrap()
                .set("w:val", &widths.len().to_string());
        }
    }
    if let Some(width) = properties.child_ns_mut(width_name, W) {
        let gap = widths.iter().sum::<u32>();
        match width.attr("w:type") {
            None | Some("dxa") => width.set("w:w", &gap.to_string()),
            Some("pct") if total > 0 && original != widths.len() => {
                // Word percentages are in fiftieths of a percent.
                let units = (u64::from(gap) * 5000 + u64::from(total / 2)) / u64::from(total);
                width.set("w:w", &units.to_string());
            }
            _ => {}
        }
    }
}

fn fit_column_insets(table: &Table, widths: &[u32], autofit: bool) -> Result<Option<Vec<u32>>> {
    let mut ending_at = vec![Vec::new(); widths.len() + 1];
    let mut fits = true;
    for cell in table.rows.iter().flat_map(|row| &row.cells) {
        let end = cell.column + cell.span;
        let inset = cell.side_spacing + cell.margins[1] + cell.margins[3];
        let minimum = ((1. + inset - 0.001) * 20.).ceil() as u32;
        fits &= widths[cell.column..end].iter().sum::<u32>() >= minimum;
        ending_at[end].push((cell.column, minimum));
    }
    if fits {
        return Ok(None);
    }
    let error = "列幅がセルの間隔と余白に対して狭すぎます";
    if !autofit {
        return Err(error.into());
    }
    // A spanned cell constrains the distance between two grid edges.
    let mut edges = vec![0_u32; widths.len() + 1];
    for (end, cells) in ending_at.iter().enumerate().skip(1) {
        edges[end] = cells
            .iter()
            .fold(edges[end - 1] + 1, |edge, &(start, minimum)| {
                edge.max(edges[start].saturating_add(minimum))
            });
    }
    let total: u32 = widths.iter().sum();
    let remaining = total.checked_sub(*edges.last().unwrap()).ok_or(error)?;
    let mut preferred = 0_u64;
    let mut previous = 0;
    Ok(Some(
        widths
            .iter()
            .zip(edges.windows(2))
            .map(|(&width, edge)| {
                preferred += u64::from(width);
                let next = (preferred * u64::from(remaining) / u64::from(total)) as u32;
                let result = edge[1] - edge[0] + next - previous;
                previous = next;
                result
            })
            .collect(),
    ))
}

pub(crate) fn edit_column(
    doc: &mut Document,
    paragraph: usize,
    edit: WordTableColumnEdit,
) -> Result<usize> {
    edit_columns(doc, paragraph, edit, None)
}

pub(crate) struct PasteColumns {
    pub rows: Range<usize>,
    pub left: usize,
    pub right: usize,
}

impl PasteColumns {
    // Each row must cover a continuous interval of grid columns. If a paste
    // stops before the first real cell, bridge the intervening gap with blanks.
    fn growth(&self, table: &Table, index: usize, row: &Row) -> (usize, usize) {
        if self.rows.contains(&index) {
            (
                row.cells[0].column.saturating_sub(self.left),
                self.right.saturating_sub(table.grid.len() - row.grid_after),
            )
        } else if row.grid_after == 0 {
            (0, self.right.saturating_sub(table.grid.len()))
        } else {
            (0, 0)
        }
    }

    pub fn added_cells(&self, table: &Table, index: usize, row: &Row) -> usize {
        let (prepend, append) = self.growth(table, index, row);
        prepend + append
    }
}

pub(crate) fn append_paste_columns(
    doc: &mut Document,
    paragraph: usize,
    paste: PasteColumns,
) -> Result<()> {
    edit_columns(doc, paragraph, WordTableColumnEdit::Right, Some(paste)).map(|_| ())
}

fn edit_columns(
    doc: &mut Document,
    paragraph: usize,
    edit: WordTableColumnEdit,
    paste: Option<PasteColumns>,
) -> Result<usize> {
    if !matches!(doc.content, Content::Text(_)) {
        return Err("列の編集は文書の表で使えます".into());
    }
    let mut package = super::super::docx::write(doc)?;
    let mut root = package.get("word/document.xml")?;
    let styles = super::super::docx_styles::Styles::read(&package)?;
    let plan = read_styled(&root, &styles)?;
    // Existing cells keep their vMerge markers. A single physical-column edit
    // maps every row's ranges identically, preserving each vertical chain.
    // New cells at range boundaries are independent, not copied merge members.
    let (ti, ri, ci) = plan
        .tables
        .iter()
        .enumerate()
        .find_map(|(ti, t)| {
            t.rows.iter().enumerate().find_map(|(ri, r)| {
                r.cells
                    .iter()
                    .position(|c| c.paragraphs.contains(&paragraph))
                    .map(|ci| (ti, ri, ci))
            })
        })
        .ok_or("表のセルにカーソルを置いてください")?;
    let metadata = &plan.tables[ti];
    let selected = &metadata.rows[ri].cells[ci];
    let start = selected.column;
    let paste_count = paste.as_ref().map(|p| p.right.saturating_sub(metadata.grid.len()));
    let end = if paste.is_some() { metadata.grid.len() } else { start + selected.span };
    let mut all = std::collections::BTreeMap::new();
    if edit == WordTableColumnEdit::Delete {
        range_markers(&root, &mut all);
    }
    let mut ordinal = ti;
    let table = table_at(&mut root, &mut ordinal).ok_or("表が見つかりません")?;
    normalize_horizontal_table(table)?;
    let target_column;
    let table_removed = edit == WordTableColumnEdit::Delete && selected.span == metadata.grid.len();
    if table_removed {
        validate_removal(table, &all)?;
        *table = empty_paragraph(table, table)?;
        target_column = 0;
    } else {
        let (mut width, mut grid) = crate::layout::word_table_columns(doc, metadata)?;
        // An entirely omitted trailing column contributes no text to autofit.
        // Use the stored grid for its first real cells, within the page width.
        if paste.is_some() && metadata.autofit && metadata.width.is_none()
            && metadata.rows.iter().all(|row| row.grid_after > 0)
        {
            let available = super::super::docx::table_inline_extent(doc, metadata.paragraphs.start)?;
            let (preferred, mut stored) = metadata.column_widths(available)?;
            width = width.max(preferred.min(available));
            for column in &mut stored {
                *column *= width / preferred;
            }
            grid = stored;
        }
        let boundary = if edit == WordTableColumnEdit::Right {
            end
        } else {
            start
        };
        if edit == WordTableColumnEdit::Delete {
            grid.drain(start..end);
            let remaining: f32 = grid.iter().sum();
            for w in &mut grid {
                *w *= width / remaining;
            }
            target_column = start.min(grid.len() - 1);
        } else {
            if grid.len() + paste_count.unwrap_or(1) > 63 {
                return Err("表の列は63列まで追加できます".into());
            }
            let source = if edit == WordTableColumnEdit::Right {
                end - 1
            } else {
                start
            };
            if let Some(count) = paste_count {
                // Reserve an average-width slot per new column. Preserve the
                // old columns' relative widths and the table's overall width.
                let new = width / (grid.len() + count) as f32;
                let scale = grid.len() as f32 / (grid.len() + count) as f32;
                for w in &mut grid {
                    *w *= scale;
                }
                grid.resize(grid.len() + count, new);
            } else {
                let new = grid[source] / 2.;
                grid[source] -= new;
                grid.insert(boundary, new);
            }
            target_column = boundary;
        }
        let total = (width * 20.).round() as u32;
        let mut used = 0;
        let mut prefix = 0.;
        let mut widths = Vec::new();
        for (i, w) in grid.iter().enumerate() {
            prefix += w * 20.;
            let next = if i + 1 == grid.len() {
                total
            } else {
                prefix.round() as u32
            };
            widths.push(next - used);
            used = next;
        }
        let mut deleted = table.new_child("tbl");
        for (row_number, row) in table
            .elements_mut()
            .filter(|r| r.namespace_uri() == Some(W) && r.local() == "tr")
            .enumerate()
        {
            let row_meta = &metadata.rows[row_number];
            let first = row_meta.cells[0].column;
            let last = metadata.grid.len() - row_meta.grid_after;
            let inside = row_meta
                .cells
                .iter()
                .any(|c| c.column < boundary && boundary < c.column + c.span);
            let (prepend, append) = paste.as_ref().map_or((0, None), |p| {
                let (left, right) = p.growth(metadata, row_number, row_meta);
                (left, Some(right))
            });
            if paste_count == Some(0) && prepend == 0 && append == Some(0) {
                continue;
            }
            let template_column = if append.is_some() {
                last - 1
            } else if edit == WordTableColumnEdit::Right {
                end - 1
            } else {
                start
            };
            let (before, after) = if let Some(count) = append {
                (first - prepend, widths.len() - last - count)
            } else if edit == WordTableColumnEdit::Delete {
                if start <= first && end >= last {
                    return Err("列を削除するとセルがなくなる行があります".into());
                }
                (
                    first - end.min(first).saturating_sub(start),
                    row_meta.grid_after - end.saturating_sub(start.max(last)),
                )
            } else {
                (
                    first + usize::from(template_column < first),
                    row_meta.grid_after + usize::from(template_column >= last),
                )
            };
            let mut new_cell = if edit != WordTableColumnEdit::Delete
                && append != Some(0)
                && !inside
                && (first..last).contains(&template_column)
            {
                let source_index = row_meta
                    .cells
                    .iter()
                    .position(|c| {
                        c.column <= template_column && template_column < c.column + c.span
                    })
                    .unwrap();
                let source = row
                    .elements()
                    .filter(|c| c.namespace_uri() == Some(W) && c.local() == "tc")
                    .nth(source_index)
                    .unwrap();
                Some(blank_cell(row, source)?)
            } else {
                None
            };
            let mut cell_index = 0;
            let mut column = before;
            for node in std::mem::take(&mut row.children) {
                if let Node::Element(mut cell) = node {
                    if cell.namespace_uri() == Some(W) && cell.local() == "tc" {
                        if cell_index == 0 && prepend > 0 {
                            let template = blank_cell(row, &cell)?;
                            for _ in 0..prepend {
                                let mut inserted = template.clone();
                                patch_cell(&mut inserted, column, 1, &widths);
                                row.push(inserted);
                                column += 1;
                            }
                        }
                        let meta = &row_meta.cells[cell_index];
                        cell_index += 1;
                        if edit != WordTableColumnEdit::Delete
                            && meta.column == boundary
                            && let Some(mut inserted) = new_cell.take()
                        {
                            patch_cell(&mut inserted, column, 1, &widths);
                            row.push(inserted);
                            column += 1;
                        }
                        let overlap = meta.column.max(start);
                        let overlap_end = (meta.column + meta.span).min(end);
                        let span = if edit == WordTableColumnEdit::Delete {
                            meta.span - overlap_end.saturating_sub(overlap)
                        } else {
                            meta.span
                                + usize::from(
                                    meta.column < boundary && boundary < meta.column + meta.span,
                                )
                        };
                        if span == 0 {
                            validate_fields(&cell)?;
                            deleted.push(cell);
                            continue;
                        }
                        if paste_count != Some(0) {
                            patch_cell(&mut cell, column, span, &widths);
                        }
                        row.push(cell);
                        column += span;
                    } else {
                        row.push(cell);
                    }
                } else {
                    row.children.push(node);
                }
            }
            if let Some(template) = new_cell {
                for _ in 0..append.unwrap_or(1) {
                    let mut inserted = template.clone();
                    patch_cell(&mut inserted, column, 1, &widths);
                    row.push(inserted);
                    column += 1;
                }
            }
            if column + after != widths.len() {
                return Err("列の編集後のグリッドが一致しません".into());
            }
            patch_omission(row, "gridBefore", "wBefore", first, &widths[..before], total);
            patch_omission(
                row,
                "gridAfter",
                "wAfter",
                row_meta.grid_after,
                &widths[column..],
                total,
            );
        }
        if edit == WordTableColumnEdit::Delete {
            validate_removal(&deleted, &all)?;
        }
        // Filling a gap within the current grid must not force a fixed table width.
        if paste_count != Some(0) {
            if table.child_ns("tblGrid", W).is_none() {
                let position=table.children.iter().position(|n|matches!(n,Node::Element(e) if e.local()=="tblPr"&&e.namespace_uri()==Some(W))).map_or(0,|p|p+1);
                table
                    .children
                    .insert(position, Node::Element(table.new_child("tblGrid")));
            }
            let grid_node = table.child_ns_mut("tblGrid", W).unwrap();
            grid_node.children.retain(
                |n| !matches!(n,Node::Element(e) if e.namespace_uri()==Some(W)&&e.local()=="gridCol"),
            );
            for (i, w) in widths.iter().enumerate() {
                grid_node.children.insert(
                    i,
                    Node::Element(grid_node.new_child("gridCol").with("w:w", &w.to_string())),
                );
            }
            if table.child_ns("tblPr", W).is_none() {
                table
                    .children
                    .insert(0, Node::Element(table.new_child("tblPr")));
            }
            let mut row_width_updated = false;
            if metadata.width.is_none()
                && let Some(preferred) = table
                    .elements_mut()
                    .find(|row| row.namespace_uri() == Some(W) && row.local() == "tr")
                    .and_then(|row| row.child_ns_mut("tblPrEx", W))
                    .and_then(|properties| properties.child_ns_mut("tblW", W))
            {
                preferred.set("w:type", "dxa");
                preferred.set("w:w", &total.to_string());
                row_width_updated = true;
            }
            let properties = table.child_ns_mut("tblPr", W).unwrap();
            properties.remove_ns("tblLayout", W);
            properties.push(properties.new_child("tblLayout").with("w:type", "fixed"));
            if metadata.width.is_none()
                && !row_width_updated
                && properties
                    .child_ns("tblW", W)
                    .is_none_or(|w| !matches!(w.attr("w:type"), Some("dxa" | "pct")))
            {
                properties.remove_ns("tblW", W);
                properties.push(
                    properties
                        .new_child("tblW")
                        .with("w:type", "dxa")
                        .with("w:w", &total.to_string()),
                );
            }
            super::super::docx::order_table_properties(properties);
            let check = read_styled(&root, &styles)?;
            let updated = &check.tables[ti];
            if let Some(widths) = fit_column_insets(updated, &widths, metadata.autofit)? {
                let table = table_at(&mut root, &mut ti.clone()).ok_or("表が見つかりません")?;
                let grid = table.child_ns_mut("tblGrid", W).unwrap();
                for (column, width) in grid
                    .elements_mut()
                    .filter(|col| col.namespace_uri() == Some(W) && col.local() == "gridCol")
                    .zip(&widths)
                {
                    column.set("w:w", &width.to_string());
                }
                for (row, meta) in table
                    .elements_mut()
                    .filter(|row| row.namespace_uri() == Some(W) && row.local() == "tr")
                    .zip(&updated.rows)
                {
                    for (cell, info) in row
                        .elements_mut()
                        .filter(|cell| cell.namespace_uri() == Some(W) && cell.local() == "tc")
                        .zip(&meta.cells)
                    {
                        patch_cell(cell, info.column, info.span, &widths);
                    }
                    let before = meta.cells[0].column;
                    let after = meta.grid_after;
                    patch_omission(row, "gridBefore", "wBefore", before, &widths[..before], total);
                    patch_omission(
                        row,
                        "gridAfter",
                        "wAfter",
                        after,
                        &widths[widths.len() - after..],
                        total,
                    );
                }
            }
        }
    }
    let cursor = if table_removed {
        metadata.paragraphs.start
    } else {
        let after = read(&root)?;
        let cells = &after.tables[ti].rows[ri].cells;
        cells
            .iter()
            .find(|c| c.column <= target_column && target_column < c.column + c.span)
            .or_else(|| cells.last())
            .ok_or("編集先セルが見つかりません")?
            .paragraphs
            .start
    };
    package.put("word/document.xml", &root);
    let xml =
        String::from_utf8(package.parts["word/document.xml"].clone()).map_err(|e| e.to_string())?;
    let parsed = super::super::docx::read(package)?;
    doc.content = parsed.content;
    doc.word_document_xml = Some(std::sync::Arc::new(xml));
    doc.dirty = true;
    Ok(cursor)
}
