//! Direct A1 links only. Do not infer references from cached values or strings.
use super::{App, Message, Task};
use crate::model::*;
use ironcalc_base::expressions::{lexer::{Lexer, LexerMode}, token::TokenType};

fn visit(
    input: &str,
    mut accept: impl FnMut(Option<&str>, PrintArea) -> bool,
) -> bool {
    let Some(body) = input.strip_prefix('=') else { return false };
    let mut lexer = Lexer::new(
        body, LexerMode::A1,
        ironcalc_base::locale::get_locale("en").unwrap(),
        ironcalc_base::language::get_language("en").unwrap(),
    );
    loop {
        let (sheet, area) = match lexer.next_token() {
            TokenType::EOF | TokenType::Illegal(_) | TokenType::LeftBracket => return false,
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

fn destination(sheets: &[Sheet], active: usize, cell: (u32, u32), reverse: bool)
    -> Option<(usize, PrintArea)>
{
    let current = sheets.get(active)?;
    let visible = |sheet: &Sheet| sheet.visibility.visible() && sheet.chart_sheet_print.is_none();
    if !reverse {
        let formula = current.cell(cell.0, cell.1)?;
        if current.cells_protected() && formula.style.formula_hidden {
            return None;
        }
        let mut first = None;
        visit(&formula.input, |name, area| {
            let index = match name {
                None => Some(active),
                Some(name) => sheets.iter().position(|s| visible(s) && sheet_names_match(name, &s.name)),
            };
            first = index.map(|index| (index, area));
            first.is_some()
        });
        return first;
    }

    // Search occupied cells only. Whole-column references stay intervals.
    for index in std::iter::once(active).chain((0..sheets.len()).filter(|&i| i != active)) {
        let sheet = &sheets[index];
        if !visible(sheet) { continue; }
        let protected = sheet.cells_protected();
        let mut best = None;
        for (key, formula) in &sheet.cells {
            if !formula.input.starts_with('=') || (protected && formula.style.formula_hidden) {
                continue;
            }
            let Some(pos) = parse_address(key) else { continue };
            if best.is_some_and(|found| found <= pos) || (index == active && pos == cell)
                || sheet.row_hidden(pos.0) || sheet.column_hidden(pos.1)
            {
                continue;
            }
            if visit(&formula.input, |name, (r, c, z, d)| {
                (r..=z).contains(&cell.0) && (c..=d).contains(&cell.1)
                    && name.map_or(index == active, |name| sheet_names_match(name, &current.name))
            }) {
                best = Some(pos);
            }
        }
        if let Some((r, c)) = best {
            return Some((index, (r, c, r, c)));
        }
    }
    None
}

impl App {
    pub(super) fn follow_cell_reference(&mut self, reverse: bool) -> Task<Message> {
        let Content::Sheets(sheets) = &self.doc().content else { return Task::none() };
        let Some((index, (r, c, mut z, mut d))) = destination(sheets, self.sheet, self.selected, reverse)
        else {
            self.status = if reverse {
                "このセルを直接参照する数式が見つかりません"
            } else {
                "移動できるセル参照が見つかりません"
            }.into();
            return Task::none();
        };
        let (rows, cols) = self.doc().sheet_cell_limits();
        if r == 1 && z == 1_048_576 { z = rows; }
        if c == 1 && d == 16_384 { d = cols; }
        let mut target = format!("'{}'!{}", sheets[index].name.replace('\'', "''"), address(r, c));
        if (r, c) != (z, d) {
            target.push(':');
            target.push_str(&address(z, d));
        }
        self.grid_extend_mode = false;
        self.cell_address = target;
        self.update(Message::GoToCellAddress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_links_respect_scope_protection_and_numeric_row_order() {
        let mut sheets = [Sheet::new("東"), Sheet::new("西")];
        sheets[0].extended_sheet_lock = true;
        let hidden = sheets[0].ensure_cell(1, 1);
        hidden.input = "=B3".into();
        hidden.style.formula_hidden = true;
        sheets[0].ensure_cell(2, 1).input = "=\"B3\"".into();
        sheets[0].ensure_cell(3, 1).input = "='西'!B3".into();
        sheets[0].ensure_cell(10, 1).input = "=B3".into();
        sheets[0].ensure_cell(4, 1).input = "=SUM(B:B)".into();
        sheets[1].ensure_cell(1, 1).input = "='東'!B3".into();
        assert_eq!(destination(&sheets, 0, (1, 1), false), None);
        assert_eq!(destination(&sheets, 0, (2, 1), false), None);
        assert_eq!(destination(&sheets, 0, (3, 2), true), Some((0, (4, 1, 4, 1))));
        sheets[0].hidden_rows.insert(4);
        assert_eq!(destination(&sheets, 0, (3, 2), true), Some((0, (10, 1, 10, 1))));
    }
}
