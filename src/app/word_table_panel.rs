use super::{App, Message, ui_runtime};
use crate::formats;
use crate::formats::docx_tables::{Cell, Table, Tables};
use crate::model::{Content, Paragraph, WordTableRowEdit};
use iced::widget::{
    self, button, column, container, row, scrollable, text, text_editor, text_input,
};
use iced::{Element, Length, Task};
use std::rc::Rc;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

const CELL_INPUT: &str = "word-table-cell-input";

pub(super) struct Cache {
    xml: Option<Arc<String>>,
    package: Option<Arc<formats::Package>>,
    plan: Option<Rc<Tables>>,
}

fn same_source<T>(stored: &Option<Arc<T>>, current: &Option<Arc<T>>) -> bool {
    match (stored, current) {
        (Some(stored), Some(current)) => Arc::ptr_eq(stored, current),
        (None, None) => true,
        _ => false,
    }
}

fn table_near(plan: &Tables, paragraph: usize) -> Option<&Table> {
    plan.tables.iter().find(|table| {
        table.paragraphs.contains(&paragraph) || table.paragraphs.start == paragraph + 1
    })
}

fn cell_target(table: &Table, row: usize, cell: &Cell) -> Option<usize> {
    let owner = if cell.continuation {
        table.rows[..row]
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, candidate)| {
                candidate.cells.iter().find(|owner| {
                    !owner.continuation
                        && owner.column == cell.column
                        && owner.span == cell.span
                        && index.saturating_add(owner.row_span) > row
                })
            })?
    } else {
        cell
    };
    (!owner.paragraphs.is_empty()).then_some(owner.paragraphs.start)
}

fn inline_value<'a>(paragraphs: &'a [Paragraph], cell: &Cell, target: usize) -> Option<&'a str> {
    if cell.continuation || !cell.paragraphs.contains(&target) {
        return None;
    }
    let value = paragraphs.get(target)?.text.as_str();
    (!value.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t'))).then_some(value)
}

// Keep the panel one row high. The document cursor selects the part between
// manual breaks or tab stops. Columns in the body editor are UTF-8 offsets.
fn cell_parts(value: &str) -> impl Iterator<Item = (usize, usize, &str)> {
    value.split('\n').enumerate().flat_map(|(line, text)| {
        text.split('\t').scan(0, move |column, part| {
            let start = *column;
            *column += part.len() + 1;
            Some((line, start, part))
        })
    })
}

fn current_part(value: &str, line: usize, column: usize) -> Option<(usize, usize, &str)> {
    cell_parts(value).enumerate().find_map(|(index, (row, start, part))| {
        (row == line && (start..=start + part.len()).contains(&column))
            .then_some((index, start, part))
    })
}

// Keep the base and its reading together even when the cell is clipped.
// Ruby ranges are UTF-8 byte offsets in the displayed line, not in the table.
fn table_label<'a>(
    value: &'a str,
    readings: &'a [formats::word_runs::RubyTarget],
    font: iced::Font,
    size: f32,
) -> Element<'a, Message> {
    use formats::word_runs::RubyAlignment;
    let base = |part: &'a str| text(part).font(font).size(size)
        .line_height(1.1).wrapping(text::Wrapping::None);
    if readings.is_empty() {
        return base(value).into();
    }
    let mut parts = row![].align_y(iced::alignment::Vertical::Bottom);
    let mut last = 0;
    for ruby in readings {
        let Some(prefix) = value.get(last..ruby.range.start) else { continue };
        let Some(parent) = value.get(ruby.range.clone()) else { continue };
        if parent.is_empty() || ruby.reading.is_empty() { continue; }
        if !prefix.is_empty() {
            parts = parts.push(base(prefix));
        }
        let align = match ruby.alignment {
            RubyAlignment::Left | RubyAlignment::LineLeft | RubyAlignment::Start => iced::Alignment::Start,
            RubyAlignment::End => iced::Alignment::End,
            _ => iced::Alignment::Center,
        };
        let reading = text(ruby.reading.as_str()).size(size * 0.60)
            .line_height(1.1).wrapping(text::Wrapping::None);
        parts = parts.push(column![reading, base(parent)].align_x(align));
        last = ruby.range.end;
    }
    if last < value.len() {
        parts = parts.push(base(&value[last..]));
    }
    parts.into()
}

fn row_target(table: &Table, row: usize, column: usize) -> Option<usize> {
    table.rows.get(row)?.cells.iter()
        .filter(|cell| !cell.continuation && !cell.paragraphs.is_empty())
        .min_by_key(|cell| {
            cell.column.saturating_sub(column)
                + column.saturating_sub(cell.column.saturating_add(cell.span.saturating_sub(1)))
        })
        .map(|cell| cell.paragraphs.start)
}

fn adjacent_cell(table: &Table, target: usize, backwards: bool) -> Option<usize> {
    let cells = table
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .filter(|cell| !cell.continuation && !cell.paragraphs.is_empty());
    if backwards {
        cells
            .rev()
            .skip_while(|cell| !cell.paragraphs.contains(&target))
            .nth(1)
            .map(|cell| cell.paragraphs.start)
    } else {
        cells
            .skip_while(|cell| !cell.paragraphs.contains(&target))
            .nth(1)
            .map(|cell| cell.paragraphs.start)
    }
}

impl App {
    fn word_table_plan(&self) -> Option<Rc<Tables>> {
        let doc = self.doc();
        let mut cache = self.word_table_panel_cache.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && same_source(&cached.xml, &doc.word_document_xml)
            && same_source(&cached.package, &doc.package)
        {
            return cached.plan.clone();
        }
        let plan = formats::word_document(doc)
            .ok()
            .flatten()
            .and_then(|root| formats::docx_tables::read(&root).ok())
            .filter(|plan| !plan.tables.is_empty())
            .map(Rc::new);
        *cache = Some(Cache {
            xml: doc.word_document_xml.clone(),
            package: doc.package.clone(),
            plan: plan.clone(),
        });
        plan
    }

    pub(super) fn jump_to_word_table_cell(&mut self, target: usize) -> Task<Message> {
        let Content::Text(paragraphs) = &self.doc().content else {
            return Task::none();
        };
        let Some(plan) = self.word_table_plan() else {
            return Task::none();
        };
        let Some(cell) = self
            .document_paragraph_index()
            .and_then(|current| table_near(&plan, current))
            .and_then(|table| {
                table.rows.iter().flat_map(|row| &row.cells).find(|cell| {
                    !cell.continuation
                        && cell.paragraphs.contains(&target)
                })
            })
            .filter(|_| paragraphs.len() == plan.paragraphs)
        else {
            return Task::none();
        };
        let inline = !self.doc().read_only && inline_value(paragraphs, cell, target).is_some();
        let line = paragraphs[..target]
            .iter()
            .map(|paragraph| 1 + paragraph.text.bytes().filter(|&byte| byte == b'\n').count())
            .sum();
        let before = self.editor.cursor();
        self.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line, column: 0 },
            selection: None,
        });
        self.word_typing_style = None;
        self.sync_paragraph_format();
        self.sync_word_ruby_after_move(before);
        if inline {
            widget::operation::focus(CELL_INPUT)
        } else {
            self.word_editor_focus()
        }
    }

    pub(super) fn focus_table_part(&mut self, target: usize, index: usize) -> Task<Message> {
        if self.doc().read_only || self.preview || self.browser {
            return Task::none();
        }
        let Some((current, line)) = self.document_paragraph_position() else { return Task::none() };
        if current != target { return Task::none(); }
        let Content::Text(p) = &self.doc().content else { return Task::none() };
        let Some(plan) = self.word_table_plan() else { return Task::none() };
        let Some((row, column, _)) = table_near(&plan, target)
            .and_then(|table| table.rows.iter().flat_map(|r| &r.cells)
                .find(|c| c.paragraphs.contains(&target)))
            .and_then(|cell| inline_value(p, cell, target))
            .and_then(|value| cell_parts(value).nth(index))
        else { return Task::none() };
        let before = self.editor.cursor();
        self.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line: before.position.line - line + row, column },
            selection: None,
        });
        self.word_typing_style = None;
        self.sync_paragraph_format();
        self.sync_word_ruby_after_move(before);
        widget::operation::focus(CELL_INPUT)
    }

    pub(super) fn edit_word_table_cell(&mut self, target: usize, value: String) {
        if self.doc().read_only
            || value.chars().any(char::is_control)
            || self.document_paragraph_index() != Some(target)
        {
            return;
        }
        let Content::Text(paragraphs) = &self.doc().content else {
            return;
        };
        let Some(plan) = self
            .word_table_plan()
            .filter(|plan| plan.paragraphs == paragraphs.len())
        else {
            return;
        };
        let Some((_, line)) = self.document_paragraph_position() else { return };
        let Some((_, start, old)) = table_near(&plan, target)
            .and_then(|table| {
                table
                    .rows
                    .iter()
                    .flat_map(|row| &row.cells)
                    .find(|cell| cell.paragraphs.contains(&target))
            })
            .and_then(|cell| inline_value(paragraphs, cell, target))
            .and_then(|text| current_part(text, line, self.editor.cursor().position.column))
            .filter(|(_, _, old)| *old != value)
        else {
            return;
        };

        // Replace only changed graphemes so adjacent runs and ruby remain intact.
        let prefix: usize = old
            .graphemes(true)
            .zip(value.graphemes(true))
            .take_while(|(a, b)| a == b)
            .map(|(g, _)| g.len())
            .sum();
        let suffix: usize = old[prefix..]
            .graphemes(true)
            .rev()
            .zip(value[prefix..].graphemes(true).rev())
            .take_while(|(a, b)| a == b)
            .map(|(g, _)| g.len())
            .sum();
        let end = old.len() - suffix;
        let replacement = &value[prefix..value.len() - suffix];
        let line = self.editor.cursor().position.line;
        self.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line, column: start + end },
            selection: (prefix != end).then_some(text_editor::Position {
                line,
                column: start + prefix,
            }),
        });
        self.word_typing_style = None;
        self.edit_word_body(text_editor::Action::Edit(if replacement.is_empty() {
            text_editor::Edit::Backspace
        } else {
            text_editor::Edit::Paste(Arc::new(replacement.into()))
        }));
    }

    pub(super) fn word_table_clipboard(&self, target: usize) -> crate::Result<(String, String)> {
        let plan = self.word_table_plan().ok_or("表がありません")?;
        let table = table_near(&plan, target).ok_or("表がありません")?;
        let Content::Text(parts) = &self.doc().content else {
            return Err("文書がありません".into());
        };
        let width = table.rows.iter().flat_map(|row| &row.cells)
            .map(|cell| cell.column.saturating_add(cell.span)).max().unwrap_or(0);
        if width == 0 || width.saturating_mul(table.rows.len()) > crate::sheet_clipboard::MAX_CELLS as usize {
            return Err("空の表や10万セルを超える表はコピーできません".into());
        }
        let mut text = String::new();
        let rich = formats::word_runs::read(self.doc(), parts)?;
        let widths = table.clipboard_widths(self.doc())
            .filter(|grid| grid.len() == width)
            .unwrap_or_default().iter().map(f32::to_string).collect::<Vec<_>>().join(" ");
        let headers = table.rows.iter().take_while(|row| row.current_header(parts)).count();
        let mut html = format!(
            r#"<table data-wxele-copy="word" data-wxele-widths="{widths}" data-wxele-header-rows="{headers}">"#
        );
        for (index, row) in table.rows.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            html.push_str("<tr");
            if row.height > 0. {
                let twips = (row.height * 20.).round() as u32;
                html.push_str(&format!(r#" data-wxele-min-twips="{twips}""#));
                if row.exact {
                    html.push_str(r#" data-wxele-height-rule="exact""#);
                }
            }
            if row.current_cant_split(parts) {
                html.push_str(r#" data-wxele-cant-split="1""#);
            }
            html.push('>');
            // Keep covered positions empty so a rectangular paste aligns later columns.
            let mut values = vec![String::new(); width];
            let mut spans = vec![Some(None); width];
            for cell in &row.cells {
                let covered = spans.get_mut(cell.column..cell.column + cell.span)
                    .ok_or("表の列が見つかりません")?;
                covered.fill(None);
                if !cell.continuation {
                    covered[0] = Some(Some(cell));
                }
            }
            for cell in row.cells.iter().filter(|cell| !cell.continuation) {
                let paragraphs = parts.get(cell.paragraphs.clone()).ok_or("表の段落が見つかりません")?;
                let value = values.get_mut(cell.column).ok_or("表の列が見つかりません")?;
                *value = paragraphs.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n");
            }
            for (column, value) in values.iter().enumerate() {
                if column > 0 {
                    text.push('\t');
                }
                text.push_str(&crate::sheet_clipboard::field_text(value));
                let Some(cell) = spans[column] else { continue };
                let (rows, cols, range) = cell.map_or((1, 1, 0..0), |c|
                    (c.row_span, c.span, c.paragraphs.clone()));
                let layout = cell.map(|origin| {
                    let last = table.rows.get(index + rows.saturating_sub(1))
                        .and_then(|row| row.cells.iter().find(|c| c.column == column && c.continuation))
                        .unwrap_or(origin);
                    (origin, last)
                });
                html.push_str(&format!(
                    r#"<td rowspan="{rows}" colspan="{cols}" data-wxele-text-format="General""#
                ));
                crate::sheet_clipboard::append_word_cell(
                    &mut html, value, &parts[range.clone()], &rich[range], layout,
                )?;
            }
            html.push_str("</tr>");
        }
        if width == 1 && (text.is_empty() || text.ends_with('\n')) {
            text.push_str("\"\"");
        }
        html.push_str("</table>");
        crate::sheet_clipboard::validate_word_table_copy(&text, &html)?;
        Ok((text, html))
    }

    pub(super) fn word_table_paste_source(&mut self) -> Option<(String, Option<String>)> {
        if self.capture_path.is_some() {
            self.sheet_clipboard.as_ref().map(|(_, token, b)| {
                (b.text().to_owned(), Some(b.html(token)))
            })
        } else {
            if self.native_clipboard.is_none() {
                self.native_clipboard = arboard::Clipboard::new().ok();
            }
            self.native_clipboard.as_mut().and_then(|c| {
                Some((c.get().text().ok()?, c.get().html().ok()))
            })
        }
    }

    #[cfg(test)]
    pub(super) fn paste_word_table_cells(&mut self, target: usize, text: &str) -> crate::Result<bool> {
        self.paste_word_table_range(target, text, None)
    }

    pub(super) fn paste_word_table_range(
        &mut self, target: usize, text: &str, html: Option<&str>,
    ) -> crate::Result<bool> {
        if self.doc().read_only || self.preview || self.browser
            || self.document_paragraph_index() != Some(target)
        {
            return Err("編集できる表のセルを選択してください".into());
        }
        let values = crate::sheet_clipboard::rectangular_text(text)?;
        let plan = self.word_table_plan().ok_or("表のセルを選択してください")?;
        let table = table_near(&plan, target).ok_or("貼り付け先の表がありません")?;
        let (top, left) = table.rows.iter().enumerate().find_map(|(index, row)| {
            row.cells.iter().find(|c| c.paragraphs.contains(&target))
                .map(|c| (index, c.column))
        }).ok_or("貼り付け先のセルを選択してください")?;
        let height = values.len();
        let width = values[0].len();
        let missing = (top + height).saturating_sub(table.rows.len());
        let anchor = table.paragraphs.start;
        let columns = formats::docx_tables::PasteColumns { rows: top..top + height, left, right: left + width };
        let added_columns = table.rows.iter().enumerate()
            .map(|(i, row)| columns.added_cells(table, i, row))
            .sum::<usize>();
        let grow_columns = added_columns > 0;
        let grow = missing > 0 || grow_columns;
        // Stage both dimensions before writing text. Earlier rows gain
        // paragraphs too, so recover the cursor by grid position afterwards.
        let mut extended;
        let expanded;
        let (original, plan) = if grow {
            if left + width > 63 {
                return Err("表は63列までです".into());
            }
            let added = added_columns + missing * table.rows.last().map_or(0, |row| {
                row.cells.len() + columns.added_cells(table, table.rows.len(), row)
            });
            if added > 10000 {
                return Err("一度に追加できるのは10000セルまでです".into());
            }
            extended = self.doc().clone();
            if missing > 0 {
                let last = table.rows.last().and_then(|r| r.cells.first())
                    .ok_or("表の末尾に行を追加できません")?;
                formats::docx_tables::append_paste_rows(&mut extended, last.paragraphs.start, missing)?;
            }
            if grow_columns {
                formats::docx_tables::append_paste_columns(&mut extended, target, columns)?;
            }
            let root = formats::word_document(&extended)?.ok_or("表が見つかりません")?;
            expanded = formats::docx_tables::read(&root)?;
            (&extended, &expanded)
        } else {
            (self.doc(), plan.as_ref())
        };
        let table = table_near(plan, anchor).ok_or("貼り付け先の表がありません")?;
        let target = if grow_columns {
            table.rows.get(top).and_then(|row| row.cells.iter().find(|c| c.column == left))
                .ok_or("貼り付け先のセルが見つかりません")?.paragraphs.start
        } else {
            target
        };
        let rows = table.rows.get(top..top + height).ok_or("貼り付け先の表に行が足りません")?;
        let Content::Text(previous) = &original.content else { return Ok(false) };
        if previous.len() != plan.paragraphs {
            return Err("表の段落構成が変更されています".into());
        }
        // Work on a copy and synchronize all changed runs in one pass. A field
        // or protected run in the final cell must leave earlier cells intact.
        let mut next = original.clone();
        let Content::Text(paragraphs) = &mut next.content else { return Ok(false) };
        let formats = html.and_then(|h| crate::sheet_clipboard::word_cell_formats(h, &values));
        let mut ruby = std::collections::BTreeMap::new();
        let mut changed = grow;
        // TSV uses physical columns. A span consumes its anchor and blank
        // placeholders, never the value intended for the next visible cell.
        let scalar = height == 1 && width == 1;
        for (r, (row, inputs)) in rows.iter().zip(values).enumerate() {
            let mut cells = row.cells.iter().skip_while(|cell| cell.column < left);
            let mut inputs = inputs.into_iter().enumerate();
            while let Some((offset, value)) = inputs.next() {
                let cell = cells.next().ok_or("貼り付け先の表に列が足りません")?;
                if cell.column != left + offset
                    || (cell.continuation && r == 0)
                    || (!scalar && (offset + cell.span > width || r + cell.row_span > height))
                {
                    return Err("結合セル全体を含む範囲を貼り付けてください".into());
                }
                if !scalar && inputs.by_ref().take(cell.span - 1).any(|(_, v)| !v.is_empty()) {
                    return Err("横結合で隠れる位置に値があるため貼り付けを中止しました".into());
                }
                if cell.continuation {
                    if !value.is_empty() {
                        return Err("縦結合で隠れる位置に値があるため貼り付けを中止しました".into());
                    }
                    continue;
                }
                let target = paragraphs.get_mut(cell.paragraphs.clone())
                    .filter(|parts| !parts.is_empty()).ok_or("表の段落構成が変更されています")?;
                let value = if value.contains('\r') {
                    value.replace("\r\n", "\n").replace('\r', "\n")
                } else {
                    value
                };
                if target.iter().flat_map(|p| p.text.chars()).chain(value.chars())
                    .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t'))
                {
                    return Err("貼り付けるセルに使用できない制御文字があります".into());
                }
                // TSV cannot distinguish manual breaks from paragraph ends.
                // Keep the original breaks if the line count still matches.
                // Otherwise fill each paragraph and put excess lines in the last.
                let same_lines = target.len() > 1 && value.split('\n').count()
                    == target.iter().map(|p| p.text.split('\n').count()).sum::<usize>();
                let mut rest = value.as_str();
                let count = target.len();
                for (index, paragraph) in target.iter_mut().enumerate() {
                    let split = if index + 1 == count {
                        None
                    } else {
                        let skip = if same_lines { paragraph.text.matches('\n').count() } else { 0 };
                        rest.match_indices('\n').nth(skip).map(|(at, _)| at)
                    };
                    let (text, remaining) = match split {
                        Some(at) => (&rest[..at], &rest[at + 1..]),
                        None => (rest, ""),
                    };
                    if let Some(format) = formats.as_ref().and_then(|f| f.cells.get(r * width + offset))
                        && !format.readings.is_empty()
                    {
                        let start = value.len() - rest.len();
                        let units = value[..start].encode_utf16().count();
                        let end = units + text.encode_utf16().count();
                        for reading in &format.readings {
                            if reading.start >= units && reading.end <= end {
                                let mut run = reading.clone();
                                run.start -= units;
                                run.end -= units;
                                ruby.entry(cell.paragraphs.start + index)
                                    .or_insert_with(Vec::new).push(run);
                            }
                        }
                    }
                    rest = remaining;
                    if paragraph.text != text {
                        paragraph.text = text.to_owned();
                        changed = true;
                    }
                }
            }
        }
        if !changed && ruby.is_empty() {
            return Ok(false);
        }
        next.dirty = true;
        formats::docx_text_edit::synchronize_table_cells(original, &mut next, &ruby)?;
        if !changed && original.word_document_xml == next.word_document_xml {
            return Ok(false);
        }
        self.checkpoint(false);
        *self.doc_mut() = next;
        self.sync();
        let line = match &self.doc().content {
            Content::Text(p) => p[..target].iter()
                .map(|p| 1 + p.text.bytes().filter(|&b| b == b'\n').count()).sum(),
            _ => unreachable!(),
        };
        self.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line, column: 0 },
            selection: None,
        });
        self.sync_paragraph_format();
        self.status = format!("表の {height} 行 × {width} 列に値を貼り付けました");
        self.persist();
        Ok(true)
    }

    pub(super) fn word_table_tab_key(&self, backwards: bool) -> Task<Message> {
        widget::operation::is_focused(CELL_INPUT)
            .map(move |focused| Message::WordTableCellStep { backwards, focused })
    }

    pub(super) fn step_word_table_cell(&mut self, backwards: bool, focused: bool) -> Task<Message> {
        if !focused || self.doc().read_only || self.preview || self.browser {
            return Task::none();
        }
        let Some(current) = self.document_paragraph_index() else {
            return Task::none();
        };
        let Some(plan) = self.word_table_plan() else {
            return Task::none();
        };
        let Some(table) = table_near(&plan, current) else {
            return Task::none();
        };
        if let Some(target) = adjacent_cell(table, current, backwards) {
            return self.jump_to_word_table_cell(target);
        }
        // Only the focused last physical row can grow the table. A paragraph
        // preceding a table and trailing vertical continuations are not anchors.
        if !backwards && table.rows.last().is_some_and(|row| {
            row.cells.iter().any(|cell| !cell.continuation && cell.paragraphs.contains(&current))
        }) {
            if self.apply_word_table_row(WordTableRowEdit::Below) {
                return widget::operation::focus(CELL_INPUT);
            }
            return Task::none();
        }
        self.word_editor_focus()
    }

    pub(super) fn apply_word_table_row(&mut self, edit: WordTableRowEdit) -> bool {
        if self.doc().read_only || self.preview || self.browser {
            return false;
        }
        let Some(index) = self.document_paragraph_index() else {
            return false;
        };
        let mut next = self.doc().clone();
        let cell = match formats::edit_word_table_row(&mut next, index, edit) {
            Ok(cell) => cell,
            Err(error) => {
                self.status = error;
                return false;
            }
        };
        let Content::Text(p) = &next.content else { return false };
        let line = p[..cell].iter()
            .map(|p| p.text.bytes().filter(|b| *b == b'\n').count() + 1)
            .sum();
        self.checkpoint(false);
        *self.doc_mut() = next;
        self.sync();
        self.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line, column: 0 },
            selection: None,
        });
        self.sync_paragraph_format();
        self.status = match edit {
            WordTableRowEdit::Above => "行を上に追加しました",
            WordTableRowEdit::Below => "行を下に追加しました",
            WordTableRowEdit::Delete => "行を削除しました",
        }.into();
        self.persist();
        true
    }

    pub(super) fn word_table_panel(&self) -> Option<Element<'_, Message>> {
        self.word_table_view(None)
    }

    pub(super) fn has_word_table(&self) -> bool {
        self.document_paragraph_index().is_some_and(|index|
            self.word_table_plan().is_some_and(|plan| table_near(&plan, index).is_some()))
    }

    pub(super) fn word_table_view(&self, size: Option<iced::Size>) -> Option<Element<'_, Message>> {
        let Content::Text(paragraphs) = &self.doc().content else {
            return None;
        };
        let (current, line) = self.document_paragraph_position()?;
        let plan = self.word_table_plan()?;
        if paragraphs.len() != plan.paragraphs {
            return None;
        }
        let table = table_near(&plan, current)?;
        let active_row = table
            .rows
            .iter()
            .position(|row| {
                row.cells
                    .iter()
                    .any(|cell| cell.paragraphs.contains(&current))
            })
            .unwrap_or_default();
        let headers = table.rows.iter().take_while(|row| row.current_header(paragraphs)).count();
        let window = match size {
            Some(size) => ui_runtime::word_table_view_rows(active_row, table.rows.len(), size.height.max(1.) as u32, headers),
            None => ui_runtime::word_table_panel_rows(active_row, table.rows.len()),
        };
        let mut nearby = (None, None);
        let spec = ui_runtime::word_table_panel_spec();
        let mut heading = row![text(spec.label.as_str()).size(spec.label_text_size)]
            .align_y(iced::Alignment::Center)
            .spacing(5);
        if size.is_some() {
            heading = heading.push(button(text("本文に戻る").size(spec.label_text_size))
                .padding([2, 7]).style(button::secondary).on_press(Message::WordTableCellReturnToBody));
        }
        if table.rows.len() > window.len() {
            let column = table.rows[active_row].cells.iter()
                .find(|cell| cell.paragraphs.contains(&current))
                .map_or(0, |cell| cell.column);
            let first = (0..table.rows.len())
                .find_map(|r| row_target(table, r, column))
                .filter(|&target| target != current);
            let last = (0..table.rows.len()).rev()
                .find_map(|r| row_target(table, r, column))
                .filter(|&target| target != current);
            let previous = (0..window.start).rev().find_map(|r| row_target(table, r, column));
            let next = (window.end..table.rows.len()).find_map(|r| row_target(table, r, column));
            nearby = (previous, next);
            let jump = |label: &'static str, target: Option<usize>| {
                button(text(label).size(spec.label_text_size))
                    .padding([2, 7])
                    .style(button::secondary)
                    .on_press_maybe(target.map(Message::WordTableCellFocus))
            };
            heading = heading
                .push(jump("先頭", first))
                .push(jump("前へ", previous))
                .push(text(format!("{}–{} / {} 行", window.start + 1, window.end, table.rows.len()))
                    .size(spec.label_text_size))
                .push(jump("次へ", next))
                .push(jump("末尾", last));
        }
        if !self.doc().read_only && !self.preview && !self.browser {
            let active = table.rows[active_row].cells.iter()
                .find(|cell| cell.paragraphs.contains(&current) && !cell.continuation);
            heading = heading.push(button(text("範囲貼付").size(spec.label_text_size))
                .padding([2, 7])
                .style(button::secondary)
                .on_press_maybe(active.map(|_| Message::PasteWordTableCells(current))));
            if let Some(cell) = active.filter(|cell| cell.paragraphs.len() > 1) {
                let first = cell.paragraphs.start;
                let jump = |label: &'static str, target: Option<usize>| {
                    button(text(label).size(spec.label_text_size)).padding([2, 7])
                        .style(button::secondary)
                        .on_press_maybe(target.filter(|i| cell.paragraphs.contains(i))
                            .map(Message::WordTableCellFocus))
                };
                heading = heading.push(jump("‹ 前", current.checked_sub(1)))
                    .push(text(format!("段落 {} / {}", current - first + 1, cell.paragraphs.len()))
                        .size(spec.label_text_size))
                    .push(jump("次 ›", current.checked_add(1)));
            }
        }
        let cursor_column = self.editor.cursor().position.column;
        if !self.doc().read_only && let Some(value) = table.rows[active_row].cells.iter()
            .find(|cell| cell.paragraphs.contains(&current))
            .and_then(|cell| inline_value(paragraphs, cell, current))
            && value.contains(['\n', '\t'])
            && let Some((index, _, _)) = current_part(value, line, cursor_column)
        {
            let count = cell_parts(value).count();
            let jump = |label: &'static str, to: Option<usize>| {
                button(text(label).size(spec.label_text_size)).padding([2, 7])
                    .style(button::secondary)
                    .on_press_maybe(to.map(|i| Message::WordTableCellPart(current, i)))
            };
            heading = heading.push(jump("‹ 前", index.checked_sub(1)))
                .push(text(format!("セル内 {} / {count}", index + 1)).size(spec.label_text_size))
                .push(jump("次 ›", (index + 1 < count).then_some(index + 1)));
        }
        heading = heading.push(button(text("表をコピー").size(spec.label_text_size))
            .padding([2, 7])
            .style(button::secondary)
            .on_press(Message::CopyWordTable(current)));
        if size.is_none() {
            let target = table.rows[active_row].cells.iter()
                .find(|cell| cell.paragraphs.contains(&current))
                .and_then(|cell| cell_target(table, active_row, cell))
                .or_else(|| row_target(table, active_row, 0));
            heading = heading.push(button(text("表を広げる").size(spec.label_text_size))
                .padding([2, 7]).style(button::secondary)
                .on_press_maybe(target.map(Message::ExpandWordTable)));
        }
        if size.is_some() && !self.doc().read_only
            && let Some(value) = paragraphs.get(current).and_then(|p| p.text.split('\n').nth(line))
        {
            let readings = self.word_editor.table_readings(current, line, value);
            if !readings.is_empty() {
                let label = readings.iter().filter_map(|ruby| {
                    let base = value.get(ruby.range.clone())?;
                    Some(format!("{base}（{}）", ruby.reading))
                }).collect::<Vec<_>>().join("　");
                heading = heading.push(container(text(label).size(spec.label_text_size)
                    .wrapping(text::Wrapping::None)).width(Length::Fill).clip(true));
            }
        }
        let label_width = if size.is_some() { 44. } else { spec.row_label_width };
        let total: f32 = table.grid.iter().sum();
        let widths: Vec<_> = table.grid.iter().map(|w| match size {
            Some(view) if total > 0. => {
                let space = view.width - 22. - label_width - spec.cell_spacing * table.grid.len() as f32;
                (space * w / total).max(86.)
            }
            _ => spec.cell_width,
        }).collect();
        let span_width = |start: usize, count: usize| {
            widths.get(start..start + count).map_or(spec.cell_width * count as f32,
                |slice| slice.iter().sum::<f32>()) + spec.cell_spacing * count.saturating_sub(1) as f32
        };
        let mut grid = column![].spacing(spec.cell_spacing);
        let pinned = if window.start > 0 && headers > 0 && size.is_some_and(|v| {
            let first = ui_runtime::word_table_view_rows(0, table.rows.len(), v.height.max(1.) as u32, headers);
            headers < first.len()
        }) { headers } else { 0 };
        for row_number in (0..pinned).chain(window) {
            let mut cells = row![
                text((row_number + 1).to_string())
                    .size(spec.label_text_size)
                    .width(label_width)
            ]
            .spacing(spec.cell_spacing)
            .align_y(iced::Alignment::Center);
            let mut column = 0;
            for cell in &table.rows[row_number].cells {
                if column < cell.column {
                    cells = cells.push(
                        widget::Space::new().width(span_width(column, cell.column - column)),
                    );
                }
                column = cell.column + cell.span;
                let (index, offset, label) = if cell.continuation {
                    (cell.paragraphs.start, 0, "")
                } else {
                    cell.paragraphs.clone().find_map(|index| {
                        paragraphs.get(index)?.text.split('\n').enumerate()
                            .find(|(_, part)| !part.is_empty())
                            .map(|(offset, part)| (index, offset, part))
                    }).unwrap_or((cell.paragraphs.start, 0, ""))
                };
                let readings = if size.is_some() && !label.is_empty() {
                    self.word_editor.table_readings(index, offset, label)
                } else {
                    &[]
                };
                let selected = cell.paragraphs.contains(&current);
                let width = span_width(cell.column, cell.span);
                use crate::model::ParagraphAlignment;
                use iced::alignment::Horizontal;
                let paragraph = size.and_then(|_| paragraphs.get(
                    if selected { current } else { index }
                ));
                let alignment = match paragraph.map(|p| p.format.alignment) {
                    Some(ParagraphAlignment::Right) => Horizontal::Right,
                    Some(ParagraphAlignment::Center) => Horizontal::Center,
                    _ => Horizontal::Left,
                };
                let font = paragraph.map(|p| crate::font_assets::editor_font(&p.style)).unwrap_or_default();
                let rgb = |[r, g, b]: [u8; 3]| iced::Color::from_rgb8(r, g, b);
                let ink = paragraph.map_or(spec.text, |p| rgb(p.style.color));
                let fill = if size.is_some() {
                    cell.fill.as_ref().and_then(|fill| fill.background).map(rgb)
                        .unwrap_or_else(|| if row_number < headers {
                            iced::Color::from_rgb8(222, 232, 243)
                        } else {
                            iced::Color::WHITE
                        })
                } else {
                    spec.unselected
                };
                if selected
                    && !self.doc().read_only
                    && let Some(value) = inline_value(paragraphs, cell, current)
                    && let Some((_, _, value)) = current_part(value, line, cursor_column)
                {
                    cells = cells.push(
                        container(
                            text_input("", value)
                                .font(font)
                                .align_x(alignment)
                                .id(CELL_INPUT)
                                .on_input(move |value| Message::WordTableCellInput(current, value))
                                .on_submit(Message::WordTableCellReturnToBody)
                                .size(spec.cell_text_size)
                                .padding([4, 6]),
                        )
                        .width(width)
                        .height(spec.cell_height)
                        .center_y(spec.cell_height),
                    );
                    continue;
                }
                let cell_button = button(
                    container(
                        table_label(label, readings, font, spec.cell_text_size),
                    )
                    .width(Length::Fill)
                    .align_x(alignment)
                    .center_y(Length::Fill)
                    .clip(true),
                )
                .width(width)
                .height(spec.cell_height)
                .padding([2, 6])
                .style(move |theme, status| {
                    let mut style = button::secondary(theme, status);
                    style.background = Some(
                        if selected {
                            spec.selected
                        } else {
                            fill
                        }
                        .into(),
                    );
                    style.text_color = if selected { spec.text } else { ink };
                    style.border = iced::Border {
                        color: spec.border,
                        width: 1.,
                        radius: 0.into(),
                    };
                    style
                })
                .on_press_maybe(
                    cell_target(table, row_number, cell).map(Message::WordTableCellFocus),
                );
                cells = cells.push(cell_button);
            }
            grid = grid.push(cells);
        }
        let panel = container(
                column![
                    heading,
                    scrollable(container(grid).padding(iced::Padding {
                        bottom: 8.,
                        ..iced::Padding::ZERO
                    }))
                    .direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::new().width(7).scroller_width(6),
                    ))
                    .height(Length::Shrink)
                ]
                .spacing(spec.heading_spacing),
            )
            .padding([4, 10])
            .width(Length::Fill)
            .style(|_| container::Style::default().background(spec.background));
        Some(if size.is_some() {
            widget::mouse_area(panel.height(Length::Fill))
                .on_scroll(move |delta| Message::WordTablePage(delta, nearby.0, nearby.1)).into()
        } else {
            panel.into()
        })
    }
}

#[test]
fn cell_steps_skip_vertical_merge_continuations_and_respect_table_edges() {
    let mut package = formats::Package::default();
    package.parts.insert(
        "word/document.xml".into(),
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body><w:tbl><w:tblGrid><w:gridCol w:w="720"/><w:gridCol w:w="720"/><w:gridCol w:w="720"/></w:tblGrid>
          <w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge w:val="restart"/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>
          <w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>
          </w:tbl></w:body></w:document>"#.to_vec(),
    );
    let plan = formats::docx_tables::read(&package.get("word/document.xml").unwrap()).unwrap();
    let table = &plan.tables[0];
    assert_eq!(row_target(table, 0, 1), Some(0));
    assert_eq!(row_target(table, 0, 2), Some(1));
    assert_eq!(row_target(table, 1, 0), Some(3));
    assert_eq!(row_target(table, 2, 0), None);
    assert_eq!(adjacent_cell(table, 0, false), Some(1));
    assert_eq!(adjacent_cell(table, 1, false), Some(3));
    assert_eq!(adjacent_cell(table, 3, true), Some(1));
    assert_eq!(adjacent_cell(table, 0, true), None);
    assert_eq!(adjacent_cell(table, 3, false), None);
}
