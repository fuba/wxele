//! Direct A1, named range and table links. Do not infer references from cached values or strings.
use super::{App, Message, Task};
use crate::model::*;
use ironcalc_base::expressions::{lexer::{Lexer, LexerMode}, token::TokenType};

use ironcalc_base::expressions::{
    parser::{Node, Parser, new_parser_english},
    types::CellReferenceRC,
};
use std::collections::HashMap;

// Shared by all formulas visited for one jump. Defer workbook metadata until
// a name or a structured reference actually occurs in a formula.
struct Links<'a> {
    doc: &'a Document,
    sheets: &'a [Sheet],
    names: Option<HashMap<(Option<usize>, String), Option<String>>>,
    tables: Option<Parser<'static>>,
}

impl Links<'_> {
    fn named(&mut self, owner: usize, scope: Option<&str>, name: &str) -> Option<(String, PrintArea)> {
        let owner = match scope {
            Some(sheet) => self.sheets.iter().position(|s| sheet_names_match(sheet, &s.name))?,
            None => owner,
        };
        let names = self.names.get_or_insert_with(|| {
            crate::defined_names::list(self.doc).unwrap_or_default().into_iter()
                .map(|entry| ((entry.key.scope, entry.key.name.to_lowercase()), entry.formula))
                .collect()
        });
        let key = name.to_lowercase();
        let local = names.get(&(Some(owner), key.clone()));
        let formula = local.or_else(|| names.get(&(None, key)))?.as_ref()?;
        let mut lexer = Lexer::new(
            crate::chart_names::body(formula), LexerMode::A1,
            ironcalc_base::locale::get_locale("en").ok()?,
            ironcalc_base::language::get_language("en").ok()?,
        );
        let (sheet, area) = match lexer.next_token() {
            TokenType::Reference { sheet, row, column, absolute_column: true, absolute_row: true } =>
                (sheet, (row, column, row, column)),
            TokenType::Range { sheet, left, right }
                if left.absolute_row && left.absolute_column && right.absolute_row && right.absolute_column =>
                (sheet, (left.row.min(right.row), left.column.min(right.column),
                         left.row.max(right.row), left.column.max(right.column))),
            _ => return None,
        };
        if lexer.next_token() != TokenType::EOF { return None; }
        let sheet = sheet.or_else(|| local.map(|_| self.sheets[owner].name.clone()))?;
        Some((sheet, (area.0 as u32, area.1 as u32, area.2 as u32, area.3 as u32)))
    }

    fn structured(&mut self, owner: usize, pos: (u32, u32), token: &str) -> Option<(String, PrintArea)> {
        let package = self.doc.package.as_deref()?;
        let parser = self.tables.get_or_insert_with(|| {
            let (tables, _, _) = crate::formats::pivot_cache::calculation_tables(
                package, &self.doc.pivot_record_edits, self.sheets,
            );
            new_parser_english(self.sheets.iter().map(|s| s.name.clone()).collect(), vec![], tables)
        });
        let context = CellReferenceRC {
            sheet: self.sheets[owner].name.clone(),
            row: pos.0 as i32,
            column: pos.1 as i32,
        };
        let (index, area) = match parser.parse(token.trim(), &context) {
            Node::ReferenceKind { sheet_index, row, column, .. } =>
                (sheet_index, (row, column, row, column)),
            Node::RangeKind { sheet_index, row1, column1, row2, column2, .. } =>
                (sheet_index, (row1, column1, row2, column2)),
            _ => return None,
        };
        if area.0 < 1 || area.1 < 1 || area.2 < area.0 || area.3 < area.1 { return None; }
        Some((self.sheets.get(index as usize)?.name.clone(),
              (area.0 as u32, area.1 as u32, area.2 as u32, area.3 as u32)))
    }
}

fn visit(
    links: &mut Links<'_>,
    owner: usize,
    pos: (u32, u32),
    input: &str,
    mut accept: impl FnMut(Option<&str>, PrintArea) -> bool,
) -> bool {
    let Some(body) = input.strip_prefix('=') else { return false };
    let mut lexer = Lexer::new(
        body, LexerMode::A1,
        ironcalc_base::locale::get_locale("en").unwrap(),
        ironcalc_base::language::get_language("en").unwrap(),
    );
    let mut local_bindings = false;
    let mut offsets = None;
    loop {
        let start = lexer.get_position() as usize;
        let (sheet, area) = match lexer.next_token() {
            TokenType::EOF | TokenType::Illegal(_) | TokenType::LeftBracket => return false,
            TokenType::Ident(name) if lexer.peek_token() == TokenType::LeftParenthesis => {
                // Local LET/LAMBDA parameters can shadow workbook names.
                local_bindings |= matches!(name.to_ascii_uppercase().as_str(),
                    "LET" | "LAMBDA" | "_XLFN.LET" | "_XLFN.LAMBDA");
                continue;
            }
            TokenType::Ident(name) if !local_bindings => {
                if let Some((sheet, area)) = links.named(owner, None, &name)
                    && accept(Some(&sheet), area) { return true; }
                continue;
            }
            TokenType::QualifiedName { sheet, name } => {
                if let Some((sheet, area)) = links.named(owner, Some(&sheet), &name)
                    && accept(Some(&sheet), area) { return true; }
                continue;
            }
            TokenType::StructuredReference { .. } => {
                let bytes = offsets.get_or_insert_with(|| body.char_indices().map(|(i, _)| i)
                    .chain(std::iter::once(body.len())).collect::<Vec<_>>());
                let token = &body[bytes[start]..bytes[lexer.get_position() as usize]];
                if let Some((sheet, area)) = links.structured(owner, pos, token)
                    && accept(Some(&sheet), area) { return true; }
                continue;
            }
            TokenType::Reference { sheet, row, column, .. } => {
                (sheet, (row, column, row, column))
            }
            TokenType::Range { sheet, left, right } => (sheet, (
                left.row.min(right.row), left.column.min(right.column),
                left.row.max(right.row), left.column.max(right.column),
            )),
            _ => continue,
        };
        if area.0 > 0 && area.1 > 0 && accept(sheet.as_deref(), (
            area.0 as u32, area.1 as u32, area.2 as u32, area.3 as u32,
        )) {
            return true;
        }
    }
}

type Target = (usize, PrintArea);

pub(super) struct Trail {
    origin: Target,
    targets: Vec<Target>,
    index: usize,
    reverse: bool,
}

impl Trail {
    pub(super) fn label(&self) -> String {
        let kind = if self.reverse { "参照元" } else { "参照先" };
        format!("{kind} {}/{}", self.index + 1, self.targets.len())
    }

    pub(super) fn multiple(&self) -> bool {
        self.targets.len() > 1
    }
}

#[cfg(test)]
fn destination(doc: &Document, active: usize, cell: (u32, u32), reverse: bool) -> Option<Target> {
    destinations(doc, active, cell, reverse)?.into_iter().next()
}

fn destinations(doc: &Document, active: usize, cell: (u32, u32), reverse: bool)
    -> Option<Vec<Target>>
{
    let Content::Sheets(sheets) = &doc.content else { return None };
    let mut links = Links { doc, sheets, names: None, tables: None };
    let current = sheets.get(active)?;
    let mut targets = Vec::new();
    let visible = |sheet: &Sheet| sheet.visibility.visible() && sheet.chart_sheet_print.is_none();
    if !reverse {
        let source = current.cell(cell.0, cell.1);
        let formula = source.filter(|entry| entry.input.starts_with('='));
        if current.cells_protected() && formula.is_some_and(|entry| entry.style.formula_hidden) {
            return None;
        }
        let location = if formula.is_some() {
            current.formula_links.get(&cell).cloned()
        } else {
            crate::formats::internal_cell_link(doc, current, cell)
        };
        let mut seen = std::collections::HashSet::new();
        if let Some(location) = location {
            let raw = location.strip_prefix('#').unwrap_or(&location);
            let qualified = split_sheet_reference(raw);
            let (scope, reference) = qualified.as_ref().map_or((None, raw), |(sheet, addr)| {
                (Some(sheet.as_str()), *addr)
            });
            let target = match doc.selection_bounds(reference) {
                Some(area) => Some((scope.unwrap_or(&current.name).to_owned(), area)),
                None => links.named(active, scope, reference),
            };
            if let Some((sheet, area)) = target
                && let Some(index) = sheets.iter().position(|s| visible(s) && sheet_names_match(&sheet, &s.name))
            {
                seen.insert((index, area));
                targets.push((index, area));
            }
        }
        let Some(formula) = formula else { return Some(targets) };
        visit(&mut links, active, cell, &formula.input, |name, area| {
            let index = match name {
                None => Some(active),
                Some(name) => sheets.iter().position(|s| visible(s) && sheet_names_match(name, &s.name)),
            };
            if let Some(index) = index && seen.insert((index, area)) {
                targets.push((index, area));
            }
            false
        });
        return Some(targets);
    }

    // Search occupied cells only. Whole-column references stay intervals.
    for index in std::iter::once(active).chain((0..sheets.len()).filter(|&i| i != active)) {
        let sheet = &sheets[index];
        if !visible(sheet) { continue; }
        let protected = sheet.cells_protected();
        let start = targets.len();
        for (key, formula) in &sheet.cells {
            if !formula.input.starts_with('=') || (protected && formula.style.formula_hidden) {
                continue;
            }
            let Some(pos) = parse_address(key) else { continue };
            if (index == active && pos == cell)
                || sheet.row_hidden(pos.0) || sheet.column_hidden(pos.1)
            {
                continue;
            }
            if visit(&mut links, index, pos, &formula.input, |name, (r, c, z, d)| {
                (r..=z).contains(&cell.0) && (c..=d).contains(&cell.1)
                    && name.map_or(index == active, |name| sheet_names_match(name, &current.name))
            }) {
                targets.push((index, (pos.0, pos.1, pos.0, pos.1)));
            }
        }
        targets[start..].sort_unstable();
    }
    Some(targets)
}

impl App {
    pub(super) fn follow_cell_reference(&mut self, reverse: bool) -> Task<Message> {
        let targets = destinations(self.doc(), self.sheet, self.selected, reverse).unwrap_or_default();
        if targets.is_empty() {
            self.status = if reverse {
                "このセルを直接参照する数式が見つかりません"
            } else {
                "移動できるセル参照が見つかりません"
            }.into();
            return Task::none();
        }
        let (r, c) = self.selected;
        let (z, d) = self.end;
        self.reference_trail = Some(Trail {
            origin: (self.sheet, (r, c, z, d)), targets, index: 0, reverse,
        });
        self.step_reference(Some(0))
    }

    // Take the trail out while changing sheets. Manual navigation and edits
    // clear it, and a jump must not reattach it after a rejected destination.
    pub(super) fn step_reference(&mut self, step: Option<i8>) -> Task<Message> {
        if !self.cell_clipboard_available() || self.grid_inline_edit || self.ruby_preedit {
            return Task::none();
        }
        let Some(mut trail) = self.reference_trail.take() else { return Task::none() };
        let (index, (r, c, mut z, mut d)) = if let Some(step) = step {
            let count = trail.targets.len();
            trail.index = (trail.index + count).wrapping_add_signed(step as isize) % count;
            trail.targets[trail.index]
        } else {
            trail.origin
        };
        let Content::Sheets(sheets) = &self.doc().content else { return Task::none() };
        let Some(sheet) = sheets.get(index) else { return Task::none() };
        let (rows, cols) = self.doc().sheet_cell_limits();
        if r == 1 && z == 1_048_576 { z = rows; }
        if c == 1 && d == 16_384 { d = cols; }
        let mut target = format!("'{}'!{}", sheet.name.replace('\'', "''"), address(r, c));
        if (r, c) != (z, d) {
            target.push(':');
            target.push_str(&address(z, d));
        }
        self.grid_extend_mode = false;
        self.cell_address = target;
        let task = self.update(Message::GoToCellAddress);
        if self.sheet == index && self.selected == (r.min(z), c.min(d))
            && self.end == (r.max(z), c.max(d))
        {
            if step.is_some() {
                self.reference_trail = Some(trail);
            } else if self.selected != (r, c) {
                self.select_cells((r, c), (z, d));
                self.reveal_grid_cell((r, c));
            }
        }
        task
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_links_respect_scope_protection_and_numeric_row_order() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        *sheets = vec![Sheet::new("東"), Sheet::new("西")];
        sheets[0].extended_sheet_lock = true;
        let hidden = sheets[0].ensure_cell(1, 1);
        hidden.input = "=B3".into();
        hidden.style.formula_hidden = true;
        sheets[0].ensure_cell(2, 1).input = "=\"B3\"".into();
        sheets[0].ensure_cell(3, 1).input = "='西'!B3".into();
        sheets[0].ensure_cell(10, 1).input = "=B3".into();
        sheets[0].ensure_cell(4, 1).input = "=SUM(B:B)".into();
        sheets[1].ensure_cell(1, 1).input = "='東'!B3".into();
        assert_eq!(destination(&doc, 0, (1, 1), false), None);
        assert_eq!(destination(&doc, 0, (2, 1), false), None);
        assert_eq!(destination(&doc, 0, (3, 2), true), Some((0, (4, 1, 4, 1))));
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        sheets[0].hidden_rows.insert(4);
        assert_eq!(destination(&doc, 0, (3, 2), true), Some((0, (10, 1, 10, 1))));
    }

    #[test]
    fn local_names_override_global_ranges_in_both_directions() {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        *sheets = vec![Sheet::new("東京"), Sheet::new("集計")];
        sheets[0].ensure_cell(1, 1).input = "=SUM(売上)".into();
        sheets[1].ensure_cell(1, 1).input = "=SUM(売上)".into();
        for (scope, area) in [(None, "$B$2:$B$9"), (Some(0), "$C$2:$C$5")] {
            doc.xls_defined_names.push(XlsDefinedName {
                name: "売上".into(), scope, hidden: false,
                formula: Some(format!("'東京'!{area}")),
            });
        }
        assert_eq!(destination(&doc, 0, (1, 1), false), Some((0, (2, 3, 5, 3))));
        assert_eq!(destination(&doc, 1, (1, 1), false), Some((0, (2, 2, 9, 2))));
        assert_eq!(destination(&doc, 0, (4, 2), true), Some((1, (1, 1, 1, 1))));
    }

    #[test]
    fn table_links_follow_unsaved_resize_and_row_context() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx");
        let mut doc = crate::formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let i = sheets.iter().position(|s| s.source_part.as_deref() == Some("xl/worksheets/sheet1.xml")).unwrap();
        sheets[i].ensure_cell(8, 1).input = "=SUM(Tabelle1[Field2])".into();
        sheets[i].ensure_cell(3, 7).input = "=[@Field1]".into();
        assert_eq!(destination(&doc, i, (8, 1), false), Some((i, (2, 6, 4, 6))));
        assert_eq!(destination(&doc, i, (3, 7), false), Some((i, (3, 5, 3, 5))));
        let part = "xl/tables/table1.xml";
        let mut table = doc.package.as_deref().unwrap().get(part).unwrap();
        table.set("ref", "E1:G6");
        doc.pivot_record_edits.insert(part.into(), String::from_utf8(table.bytes()).unwrap());
        assert_eq!(destination(&doc, i, (8, 1), false), Some((i, (2, 6, 6, 6))));
        assert_eq!(destination(&doc, i, (6, 6), true), Some((i, (8, 1, 8, 1))));
    }
}
