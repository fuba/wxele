use crate::{
    Result,
    model::{PrintArea, address, column_heading},
};
use ironcalc_base::expressions::{
    lexer::{Lexer, LexerMode},
    parser::{Node, new_parser_english, stringify::to_english_string},
    token::{Error, TableReference, TableSpecifier, TokenType},
    types::{CellReferenceRC, ParsedReference},
};

/// Rewrite A1 references for a rectangular move within one workbook.
pub struct FormulaMove<'a> {
    source_sheet: &'a str,
    target_sheet: &'a str,
    source: PrintArea,
    delta: (i32, i32),
}

impl<'a> FormulaMove<'a> {
    pub fn new(
        source_sheet: &'a str,
        target_sheet: &'a str,
        source: PrintArea,
        destination: (u32, u32),
    ) -> Result<Self> {
        const LIMITS: (u32, u32) = (1_048_576, 16_384);
        let (top, left, bottom, right) = source;
        if top == 0
            || left == 0
            || top > bottom
            || left > right
            || bottom > LIMITS.0
            || right > LIMITS.1
            || destination.0 == 0
            || destination.1 == 0
            || destination.0.saturating_add(bottom - top) > LIMITS.0
            || destination.1.saturating_add(right - left) > LIMITS.1
        {
            return Err("移動する数式の範囲がシートの上限を超えています".into());
        }
        Ok(Self {
            source_sheet,
            target_sheet,
            source,
            delta: (
                destination.0 as i32 - top as i32,
                destination.1 as i32 - left as i32,
            ),
        })
    }

    /// `before_sheet` and `after_sheet` identify the formula's own location.
    /// Pass the same sheet for formulas that remain in place.
    pub fn rewrite(&self, value: &str, before_sheet: &str, after_sheet: &str) -> Result<String> {
        let Some(formula) = value.strip_prefix('=') else {
            return Ok(value.to_owned());
        };
        let mut lexer = Lexer::new(
            formula,
            LexerMode::A1,
            ironcalc_base::locale::get_locale("en")?,
            ironcalc_base::language::get_language("en")?,
        );
        let positions: Vec<_> = formula
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(formula.len()))
            .collect();
        let mut output = String::from("=");
        let mut copied = 0;
        let origin = self.source_sheet.to_lowercase();
        let new_scope = after_sheet.to_lowercase();
        let changes_scope = before_sheet.to_lowercase() != new_scope;
        let changes_location = self.delta != (0, 0) || self.target_sheet.to_lowercase() != origin;
        loop {
            let start = positions[lexer.get_position() as usize];
            let (sheet, left, right) = match lexer.next_token() {
                TokenType::EOF => break,
                TokenType::Reference {
                    sheet,
                    row,
                    column,
                    absolute_column,
                    absolute_row,
                } => (
                    sheet,
                    ParsedReference {
                        row,
                        column,
                        absolute_row,
                        absolute_column,
                    },
                    None,
                ),
                TokenType::Range { sheet, left, right } => (sheet, left, Some(right)),
                TokenType::Illegal(_)
                | TokenType::LeftBracket
                | TokenType::RightBracket
                | TokenType::Colon
                | TokenType::Bang => {
                    return Err("この数式の複合参照はセル範囲の移動に対応していません".into());
                }
                _ => continue,
            };
            let source = sheet.as_deref().unwrap_or(before_sheet);
            if source.contains(['[', ']', ':']) {
                return Err("外部参照と3D参照はセル範囲の移動に対応していません".into());
            }
            let in_source = |cell: &ParsedReference| {
                (self.source.0..=self.source.2).contains(&(cell.row as u32))
                    && (self.source.1..=self.source.3).contains(&(cell.column as u32))
            };
            let move_reference = changes_location
                && source.to_lowercase() == origin
                && in_source(&left)
                && right.as_ref().is_none_or(in_source);
            let desired_sheet = if move_reference {
                self.target_sheet
            } else {
                source
            };
            let preserve_scope = sheet.is_none() && changes_scope;
            if !move_reference && !preserve_scope {
                continue;
            }
            let end = positions[lexer.get_position() as usize];
            let token = &formula[start..end];
            let start = end - token.trim_start().len();
            output.push_str(&formula[copied..start]);
            if sheet.is_some() || desired_sheet.to_lowercase() != new_scope {
                output.push('\'');
                output.push_str(&desired_sheet.replace('\'', "''"));
                output.push_str("'!");
            }
            if move_reference {
                self.write_reference(&mut output, &left);
                if let Some(right) = &right {
                    output.push(':');
                    self.write_reference(&mut output, right);
                }
            } else {
                output.push_str(token.trim_start());
            }
            copied = end;
        }
        output.push_str(&formula[copied..]);
        Ok(output)
    }

    fn write_reference(&self, output: &mut String, cell: &ParsedReference) {
        if cell.absolute_column {
            output.push('$');
        }
        output.push_str(&column_heading((cell.column + self.delta.1) as u32, false));
        if cell.absolute_row {
            output.push('$');
        }
        output.push_str(&(cell.row + self.delta.0).to_string());
    }
}

#[test]
fn moved_a1_formulas_retarget_only_refs_inside_the_moving_rectangle() {
    let move_cells = FormulaMove::new("元", "新'先", (2, 2, 4, 4), (6, 5)).unwrap();
    assert_eq!(
        move_cells
            .rewrite(
                "= SUM( B$2:$D4, $B$2, A1, B2:E3, \"B2\", '別'!B2 )",
                "元",
                "元"
            )
            .unwrap(),
        "= SUM( '新''先'!E$6:$G8, '新''先'!$E$6, A1, B2:E3, \"B2\", '別'!B2 )"
    );
    assert_eq!(
        move_cells
            .rewrite("=B2+A1+B2:E3+'別'!B2", "元", "新'先")
            .unwrap(),
        "=E6+'元'!A1+'元'!B2:E3+'別'!B2"
    );
    assert_eq!(
        move_cells.rewrite("='元'!$C$3+B2", "別", "別").unwrap(),
        "='新''先'!$F$7+B2"
    );
    assert!(FormulaMove::new("元", "先", (2, 2, 4, 4), (1_048_576, 5)).is_err());
}

pub(crate) fn rewrite_table_references(
    formula: &str,
    rewrite: impl Fn(&str, Option<&TableSpecifier>, Option<&TableReference>) -> Option<String>,
) -> Result<String> {
    let mut lexer = Lexer::new(
        formula,
        LexerMode::A1,
        ironcalc_base::locale::get_locale("en")?,
        ironcalc_base::language::get_language("en")?,
    );
    let offsets: Vec<_> = formula
        .char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(formula.len()))
        .collect();
    let mut output = String::new();
    let mut copied = 0;
    loop {
        let start = offsets[lexer.get_position() as usize];
        let replacement = match lexer.next_token() {
            TokenType::EOF => break,
            TokenType::StructuredReference {
                table_name,
                specifier,
                table_reference,
            } => rewrite(&table_name, specifier.as_ref(), table_reference.as_ref()),
            TokenType::Ident(name) if lexer.peek_token() != TokenType::LeftParenthesis => {
                rewrite(&name, None, None)
            }
            TokenType::Illegal(_) => return Err("削除列を参照する数式を確認できません".into()),
            _ => None,
        };
        if let Some(replacement) = replacement {
            output.push_str(&formula[copied..start]);
            output.push_str(&replacement);
            copied = offsets[lexer.get_position() as usize];
        }
    }
    output.push_str(&formula[copied..]);
    Ok(output)
}

// The calculation parser resolves table references to coordinates. Mask them
// while translating the other references so the saved formula stays dynamic.
pub(crate) fn mask_table_references(formula: &str) -> Result<(String, Vec<(String, String)>)> {
    let locale = ironcalc_base::locale::get_locale("en")?;
    let language = ironcalc_base::language::get_language("en")?;
    let mut lexer = Lexer::new(formula, LexerMode::A1, locale, language);
    let mut offsets = formula
        .char_indices()
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>();
    offsets.push(formula.len());
    let mut result = String::new();
    let mut references = Vec::new();
    let mut copied = 0;
    loop {
        let start = offsets[lexer.get_position() as usize];
        match lexer.next_token() {
            TokenType::EOF => break,
            TokenType::StructuredReference { .. } => {
                let end = offsets[lexer.get_position() as usize];
                let mut placeholder = format!("\"wxele_table_ref_{}\"", references.len());
                while formula.contains(&placeholder) {
                    placeholder.insert(1, '_');
                }
                result.push_str(&formula[copied..start]);
                result.push_str(&placeholder);
                references.push((placeholder, formula[start..end].trim().to_owned()));
                copied = end;
            }
            TokenType::Illegal(_) | TokenType::LeftBracket | TokenType::RightBracket => {
                return Err("未対応の構造化参照または外部参照です".into());
            }
            _ => {}
        }
    }
    result.push_str(&formula[copied..]);
    Ok((result, references))
}
pub(crate) struct Parser {
    inner: ironcalc_base::expressions::parser::Parser<'static>,
    limits: (i32, i32),
}
impl Parser {
    pub fn new(names: Vec<String>) -> Self {
        Self::with_limits(names, (1_048_576, 16_384))
    }
    pub fn with_limits(names: Vec<String>, limits: (u32, u32)) -> Self {
        Self {
            inner: new_parser_english(names, vec![], Default::default()),
            limits: (limits.0 as i32, limits.1 as i32),
        }
    }
    pub fn expression(
        &mut self,
        value: &str,
        source: (&str, u32, u32),
        target: (&str, u32, u32),
        same: bool,
    ) -> Result<String> {
        self.shift_expression(value, source, target, same, false)
    }

    fn shift_expression(
        &mut self,
        value: &str,
        source: (&str, u32, u32),
        target: (&str, u32, u32),
        same: bool,
        reject_overflow: bool,
    ) -> Result<String> {
        let context = CellReferenceRC {
            sheet: source.0.into(),
            row: source.1 as i32,
            column: source.2 as i32,
        };
        let target = CellReferenceRC {
            sheet: target.0.into(),
            row: target.1 as i32,
            column: target.2 as i32,
        };
        let trimmed = value.trim();
        let eq = trimmed.starts_with('=');
        let mut node = self
            .inner
            .parse(trimmed.strip_prefix('=').unwrap_or(trimmed), &context);
        validate(
            &mut node,
            &target,
            same,
            ReferenceLimits {
                size: self.limits,
                reject_overflow,
            },
        )?;
        let value = to_english_string(&node, &target);
        Ok(if eq { format!("={value}") } else { value })
    }
    pub fn shift(
        &mut self,
        value: &str,
        source: (&str, u32, u32),
        target: (&str, u32, u32),
        same: bool,
    ) -> Result<String> {
        self.shift_cell(value, source, target, same, false)
    }

    pub(super) fn shift_cell(
        &mut self,
        value: &str,
        source: (&str, u32, u32),
        target: (&str, u32, u32),
        same: bool,
        reject_overflow: bool,
    ) -> Result<String> {
        if value.starts_with('=') {
            self.shift_expression(value, source, target, same, reject_overflow)
        } else {
            Ok(value.to_string())
        }
    }
}
#[derive(Clone, Copy)]
struct ReferenceLimits {
    size: (i32, i32),
    reject_overflow: bool,
}

fn position(value: i32, absolute: bool, base: i32) -> i64 {
    if absolute {
        i64::from(value)
    } else {
        i64::from(value) + i64::from(base)
    }
}
fn validate(
    node: &mut Node,
    target: &CellReferenceRC,
    same: bool,
    limits: ReferenceLimits,
) -> Result<()> {
    let in_bounds = |positions: &[i64], limit: i32| -> Result<bool> {
        if limits.reject_overflow && positions.iter().any(|&p| p > i64::from(limit)) {
            return Err(format!(
                "{}!{} の数式参照が XLS の行・列の上限を超えています",
                target.sheet,
                address(target.row as u32, target.column as u32)
            )
            .into());
        }
        Ok(positions.iter().all(|p| (1..=i64::from(limit)).contains(p)))
    };
    match node {
        Node::ReferenceKind {
            sheet_name,
            row,
            column,
            absolute_row,
            absolute_column,
            ..
        } => {
            if !same && sheet_name.is_some() {
                return Err(
                    "別ブックへの明示シート参照のコピーは外部リンク対応まで停止しています".into(),
                );
            }
            let rows_fit = in_bounds(&[position(*row, *absolute_row, target.row)], limits.size.0)?;
            let columns_fit = in_bounds(
                &[position(*column, *absolute_column, target.column)],
                limits.size.1,
            )?;
            if !rows_fit || !columns_fit {
                *node = Node::ErrorKind(Error::REF);
            }
        }
        Node::RangeKind {
            sheet_name,
            row1,
            column1,
            row2,
            column2,
            absolute_row1,
            absolute_column1,
            absolute_row2,
            absolute_column2,
            ..
        } => {
            if !same && sheet_name.is_some() {
                return Err(
                    "別ブックへの明示シート参照のコピーは外部リンク対応まで停止しています".into(),
                );
            }
            // The parser represents whole axes with its modern sheet limits.
            let all_rows = *absolute_row1 && *absolute_row2 && (*row1, *row2) == (1, 1_048_576);
            let all_columns =
                *absolute_column1 && *absolute_column2 && (*column1, *column2) == (1, 16_384);
            let rows_fit = all_rows
                || in_bounds(
                    &[
                        position(*row1, *absolute_row1, target.row),
                        position(*row2, *absolute_row2, target.row),
                    ],
                    limits.size.0,
                )?;
            let columns_fit = all_columns
                || in_bounds(
                    &[
                        position(*column1, *absolute_column1, target.column),
                        position(*column2, *absolute_column2, target.column),
                    ],
                    limits.size.1,
                )?;
            if !rows_fit || !columns_fit {
                *node = Node::ErrorKind(Error::REF);
            }
        }
        Node::ParseErrorKind { .. }
        | Node::WrongReferenceKind { .. }
        | Node::WrongRangeKind { .. }
        | Node::DefinedNameKind(_)
        | Node::TableNameKind(_)
        | Node::NamedVariableKind { id: None, .. } => {
            return Err("この数式の参照形式はコピー対応中です".into());
        }
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            validate(left, target, same, limits)?;
            validate(right, target, same, limits)?;
        }
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            for arg in args {
                validate(arg, target, same, limits)?;
            }
        }
        Node::LambdaDefKind { body, .. } => validate(body, target, same, limits)?,
        Node::LambdaCallKind { lambda, args } => {
            validate(lambda, target, same, limits)?;
            for arg in args {
                validate(arg, target, same, limits)?;
            }
        }
        Node::ImplicitIntersection { child, .. } | Node::SpillRangeOperator { child } => {
            validate(child, target, same, limits)?
        }
        Node::UnaryKind { right, .. } => validate(right, target, same, limits)?,
        _ => {}
    }
    Ok(())
}
