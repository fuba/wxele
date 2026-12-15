use std::{collections::HashSet, ops::RangeInclusive};

use crate::{
    arithmetic::{ScaledDispersion, ScaledProduct, ScaledSum},
    calc_result::CalcResult,
    expressions::{
        parser::{ArrayNode, Node, parse_range},
        token::Error,
        types::CellReferenceIndex,
    },
    functions::Function,
    model::Model,
};

/// Both modes skip filtered rows and nested subtotals.
/// Only SkipHidden skips rows that were hidden manually.
#[derive(PartialEq)]
enum SubTotalMode {
    Full,
    SkipHidden,
}

// A referenced cell can wrap its subtotal in ROUND, IFERROR or arithmetic.
// Inspect the expression, never string literals or the calculated value.
fn contains_subtotal(node: &Node) -> bool {
    match node {
        Node::FunctionKind { kind: Function::Subtotal | Function::Aggregate, .. } => true,
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            args.iter().any(contains_subtotal)
        }
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            contains_subtotal(left) || contains_subtotal(right)
        }
        Node::UnaryKind { right, .. }
        | Node::ImplicitIntersection { child: right, .. }
        | Node::SpillRangeOperator { child: right }
        | Node::LambdaDefKind { body: right, .. } => contains_subtotal(right),
        Node::LambdaCallKind { lambda, args } => {
            contains_subtotal(lambda) || args.iter().any(contains_subtotal)
        }
        _ => false,
    }
}

impl<'a> Model<'a> {
    fn subtotal_excluded_rows(
        &self,
        sheet_index: u32,
        rows: RangeInclusive<i32>,
        mode: &SubTotalMode,
    ) -> Result<HashSet<i32>, String> {
        if rows.is_empty() {
            return Ok(HashSet::new());
        }
        let worksheet = self.workbook.worksheet(sheet_index)?;
        let mut excluded = HashSet::new();
        let mut seen = HashSet::new();
        let mut tables = Vec::new();
        if *mode == SubTotalMode::Full {
            for table in self.workbook.tables.values() {
                if worksheet.name != table.sheet_name || !table.has_filters {
                    continue;
                }
                if let Ok((_, first, _, last)) = parse_range(&table.reference) {
                    if let (Ok(headers), Ok(totals)) = (
                        i32::try_from(table.header_row_count),
                        i32::try_from(table.totals_row_count),
                    ) {
                        // Row metadata does not distinguish the reason for hiding a row.
                        tables.push(first.saturating_add(headers)..=last.saturating_sub(totals));
                    }
                }
            }
        }

        for row_style in &worksheet.rows {
            let row = row_style.r;
            if !rows.contains(&row) || !seen.insert(row) || !row_style.hidden {
                continue;
            }
            let filtered = self
                .subtotal_filtered_rows
                .get(&(sheet_index, row))
                .copied()
                .unwrap_or_else(|| tables.iter().any(|table_rows| table_rows.contains(&row)));
            if *mode == SubTotalMode::SkipHidden || filtered {
                excluded.insert(row);
            }
        }
        Ok(excluded)
    }

    // FIXME(TD): This is too much
    fn cell_is_subtotal(&self, sheet_index: u32, row: i32, column: i32) -> bool {
        let cell = match self.workbook.worksheets[sheet_index as usize].cell(row, column) {
            Some(c) => c,
            None => {
                return false;
            }
        };

        match cell.get_formula() {
            Some(f) => {
                let node: &Node = &self.parsed_formulas[sheet_index as usize][f as usize].0;
                contains_subtotal(node)
            }
            None => false,
        }
    }

    fn subtotal_get_values(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> Result<Vec<f64>, CalcResult> {
        let mut result: Vec<f64> = Vec::new();
        for arg in args {
            match arg {
                Node::FunctionKind {
                    kind: Function::Subtotal | Function::Aggregate,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    match self.evaluate_node_with_reference(arg, cell) {
                        CalcResult::String(_) | CalcResult::Boolean(_) => {
                            // Skip
                        }
                        CalcResult::Number(f) => result.push(f),
                        error @ CalcResult::Error { .. } => {
                            return Err(error);
                        }
                        CalcResult::Range { left, right } => {
                            if left.sheet != right.sheet {
                                return Err(CalcResult::new_error(
                                    Error::VALUE,
                                    cell,
                                    "Ranges are in different sheets".to_string(),
                                ));
                            }
                            // We are not expecting subtotal to have open ranges
                            let row1 = left.row;
                            let row2 = right.row;
                            let column1 = left.column;
                            let column2 = right.column;

                            let excluded = self
                                .subtotal_excluded_rows(left.sheet, row1..=row2, &mode)
                                .map_err(|message| {
                                    CalcResult::new_error(Error::ERROR, cell, message)
                                })?;
                            for row in row1..=row2 {
                                if excluded.contains(&row) {
                                    continue;
                                }
                                for column in column1..=column2 {
                                    if self.cell_is_subtotal(left.sheet, row, column) {
                                        continue;
                                    }
                                    match self.evaluate_cell(CellReferenceIndex {
                                        sheet: left.sheet,
                                        row,
                                        column,
                                    }) {
                                        CalcResult::Number(value) => {
                                            result.push(value);
                                        }
                                        error @ CalcResult::Error { .. } => return Err(error),
                                        _ => {
                                            // We ignore booleans and strings
                                        }
                                    }
                                }
                            }
                        }
                        CalcResult::EmptyCell | CalcResult::EmptyArg => result.push(0.0),
                        CalcResult::Array(_) | CalcResult::Lambda(_) => {
                            return Err(CalcResult::Error {
                                error: Error::NIMPL,
                                origin: cell,
                                message: "Arrays not supported yet".to_string(),
                            });
                        }
                    }
                }
            }
        }
        Ok(result)
    }

    pub(crate) fn fn_aggregate(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() < 3 {
            return CalcResult::new_args_number_error(cell);
        }
        let function = match self.get_number(&args[0], cell) {
            Ok(n) => n.trunc() as i32,
            Err(error) => return error,
        };
        let option = match self.get_number(&args[1], cell) {
            Ok(n) => n.trunc() as i32,
            Err(error) => return error,
        };
        if !(1..=19).contains(&function) || !(0..=7).contains(&option)
            || (function >= 14 && args.len() != 4)
        {
            return CalcResult::new_error(Error::VALUE, cell, "Invalid AGGREGATE arguments".into());
        }
        let mode = if option & 1 != 0 { SubTotalMode::SkipHidden } else { SubTotalMode::Full };
        let skip_errors = option & 2 != 0;
        let skip_nested = option & 4 == 0;
        // Stream common totals. Only order statistics require a list of values.
        let mut sum = ScaledSum::ZERO;
        let mut product = ScaledProduct::ONE;
        let mut dispersion = ScaledDispersion::default();
        let mut extreme = 0_f64;
        let mut count = 0usize;
        let mut numbers = Vec::new();
        let mut nonempty = 0usize;
        let mut collect = |value: CalcResult| -> Result<(), CalcResult> {
            match value {
                CalcResult::EmptyCell | CalcResult::EmptyArg => return Ok(()),
                CalcResult::Number(n) => {
                    match function {
                        1 | 9 => sum.add(n),
                        2 | 3 => {}
                        4 if count > 0 => extreme = extreme.max(n),
                        5 if count > 0 => extreme = extreme.min(n),
                        4 | 5 => extreme = n,
                        6 => product.multiply(ScaledProduct::from_value(n)),
                        7 | 8 | 10 | 11 => dispersion.add(n),
                        _ => numbers.push(ArrayNode::Number(n)),
                    }
                    count += 1;
                }
                error @ CalcResult::Error { .. } => {
                    if skip_errors { return Ok(()); }
                    if !matches!(function, 2 | 3) { return Err(error); }
                }
                _ => {}
            }
            nonempty += 1;
            Ok(())
        };
        let inputs = if function >= 14 { &args[2..3] } else { &args[2..] };
        for arg in inputs {
            match self.evaluate_node_with_reference(arg, cell) {
                CalcResult::Range { left, right } => {
                    if left.sheet != right.sheet {
                        return CalcResult::new_error(Error::VALUE, cell, "Invalid range".into());
                    }
                    let excluded = match self.subtotal_excluded_rows(left.sheet, left.row..=right.row, &mode) {
                        Ok(rows) => rows,
                        Err(message) => return CalcResult::new_error(Error::REF, cell, message),
                    };
                    // Gather only occupied coordinates for whole-column references.
                    let data = &self.workbook.worksheets[left.sheet as usize].sheet_data;
                    let rows = if right.row - left.row > 4096 {
                        data.rows().into_iter().filter(|r| (left.row..=right.row).contains(r)).collect()
                    } else {
                        (left.row..=right.row).collect::<Vec<_>>()
                    };
                    for row in rows {
                        if excluded.contains(&row) { continue; }
                        let columns: Vec<_> = self.workbook.worksheets[left.sheet as usize].sheet_data
                            .cells_in_row_between(row, left.column, right.column)
                            .map(|(column, _)| column).collect();
                        for column in columns {
                            if skip_nested && self.cell_is_subtotal(left.sheet, row, column) { continue; }
                            let value = self.evaluate_cell(CellReferenceIndex { sheet: left.sheet, row, column });
                            if let Err(error) = collect(value) { return error; }
                        }
                    }
                }
                CalcResult::Array(array) => {
                    for value in array.into_iter().flatten() {
                        let value = match value {
                            ArrayNode::Number(n) => CalcResult::Number(n),
                            ArrayNode::Error(e) => CalcResult::new_error(e, cell, "Array error".into()),
                            ArrayNode::Empty => continue,
                            ArrayNode::Boolean(b) => CalcResult::Boolean(b),
                            ArrayNode::String(s) => CalcResult::String(s),
                        };
                        if let Err(error) = collect(value) { return error; }
                    }
                }
                value => if let Err(error) = collect(value) { return error; },
            }
        }
        let result = match function {
            1 if count == 0 => return CalcResult::new_error(Error::DIV, cell, "Empty average".into()),
            1 => sum.divided_by(count as f64),
            2 => count as f64,
            3 => nonempty as f64,
            4 | 5 => extreme,
            6 if count == 0 => 0.,
            6 => product.value(),
            9 => sum.divided_by(1.),
            7 | 8 | 10 | 11 => {
                let sample = matches!(function, 7 | 10);
                if count <= usize::from(sample) {
                    return CalcResult::new_error(Error::DIV, cell, "Insufficient data".into());
                }
                dispersion.result(sample, function <= 8)
            }
            _ => {
                let array = Node::ArrayKind(vec![numbers]);
                if function == 12 { return self.fn_median(&[array], cell); }
                if function == 13 { return self.fn_mode_sngl(&[array], cell); }
                let pair = [array, args[3].clone()];
                return match function {
                    14 => self.fn_large(&pair, cell),
                    15 => self.fn_small(&pair, cell),
                    16 => self.fn_percentile_inc(&pair, cell),
                    17 => self.fn_quartile_inc(&pair, cell),
                    18 => self.fn_percentile_exc(&pair, cell),
                    _ => self.fn_quartile_exc(&pair, cell),
                };
            }
        };
        if result.is_finite() {
            CalcResult::Number(result)
        } else {
            CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into())
        }
    }

    pub(crate) fn fn_subtotal(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() < 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = match self.get_number(&args[0], cell) {
            Ok(f) => f.trunc() as i32,
            Err(s) => return s,
        };
        match value {
            1 => self.subtotal_average(&args[1..], cell, SubTotalMode::Full),
            2 => self.subtotal_count(&args[1..], cell, SubTotalMode::Full),
            3 => self.subtotal_counta(&args[1..], cell, SubTotalMode::Full),
            4 => self.subtotal_max(&args[1..], cell, SubTotalMode::Full),
            5 => self.subtotal_min(&args[1..], cell, SubTotalMode::Full),
            6 => self.subtotal_product(&args[1..], cell, SubTotalMode::Full),
            7 => self.subtotal_dispersion(&args[1..], cell, SubTotalMode::Full, true, true),
            8 => self.subtotal_dispersion(&args[1..], cell, SubTotalMode::Full, false, true),
            9 => self.subtotal_sum(&args[1..], cell, SubTotalMode::Full),
            10 => self.subtotal_dispersion(&args[1..], cell, SubTotalMode::Full, true, false),
            11 => self.subtotal_dispersion(&args[1..], cell, SubTotalMode::Full, false, false),
            101 => self.subtotal_average(&args[1..], cell, SubTotalMode::SkipHidden),
            102 => self.subtotal_count(&args[1..], cell, SubTotalMode::SkipHidden),
            103 => self.subtotal_counta(&args[1..], cell, SubTotalMode::SkipHidden),
            104 => self.subtotal_max(&args[1..], cell, SubTotalMode::SkipHidden),
            105 => self.subtotal_min(&args[1..], cell, SubTotalMode::SkipHidden),
            106 => self.subtotal_product(&args[1..], cell, SubTotalMode::SkipHidden),
            107 => self.subtotal_dispersion(&args[1..], cell, SubTotalMode::SkipHidden, true, true),
            108 => {
                self.subtotal_dispersion(&args[1..], cell, SubTotalMode::SkipHidden, false, true)
            }
            109 => self.subtotal_sum(&args[1..], cell, SubTotalMode::SkipHidden),
            110 => {
                self.subtotal_dispersion(&args[1..], cell, SubTotalMode::SkipHidden, true, false)
            }
            111 => {
                self.subtotal_dispersion(&args[1..], cell, SubTotalMode::SkipHidden, false, false)
            }
            _ => CalcResult::new_error(
                Error::VALUE,
                cell,
                format!("Invalid value for SUBTOTAL: {value}"),
            ),
        }
    }

    fn subtotal_dispersion(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
        sample: bool,
        deviation: bool,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(values) => values,
            Err(error) => return error,
        };
        if values.len() <= usize::from(sample) {
            return CalcResult::new_error(Error::DIV, cell, "Division by 0!".into());
        }
        let mut dispersion = ScaledDispersion::default();
        for value in values {
            dispersion.add(value);
        }
        let result = dispersion.result(sample, deviation);
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }

    fn subtotal_counta(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let mut counta = 0;
        for arg in args {
            match arg {
                Node::FunctionKind {
                    kind: Function::Subtotal | Function::Aggregate,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    match self.evaluate_node_with_reference(arg, cell) {
                        CalcResult::EmptyCell | CalcResult::EmptyArg => {
                            // skip
                        }
                        CalcResult::Range { left, right } => {
                            if left.sheet != right.sheet {
                                return CalcResult::new_error(
                                    Error::VALUE,
                                    cell,
                                    "Ranges are in different sheets".to_string(),
                                );
                            }
                            // We are not expecting subtotal to have open ranges
                            let row1 = left.row;
                            let row2 = right.row;
                            let column1 = left.column;
                            let column2 = right.column;

                            let excluded =
                                match self.subtotal_excluded_rows(left.sheet, row1..=row2, &mode) {
                                    Ok(rows) => rows,
                                    Err(message) => {
                                        return CalcResult::new_error(Error::ERROR, cell, message);
                                    }
                                };
                            for row in row1..=row2 {
                                if excluded.contains(&row) {
                                    continue;
                                }
                                for column in column1..=column2 {
                                    if self.cell_is_subtotal(left.sheet, row, column) {
                                        continue;
                                    }
                                    match self.evaluate_cell(CellReferenceIndex {
                                        sheet: left.sheet,
                                        row,
                                        column,
                                    }) {
                                        CalcResult::EmptyCell | CalcResult::EmptyArg => {
                                            // skip
                                        }
                                        _ => counta += 1,
                                    }
                                }
                            }
                        }
                        CalcResult::String(_)
                        | CalcResult::Number(_)
                        | CalcResult::Boolean(_)
                        | CalcResult::Error { .. } => counta += 1,
                        CalcResult::Array(_) | CalcResult::Lambda(_) => {
                            return CalcResult::Error {
                                error: Error::NIMPL,
                                origin: cell,
                                message: "Arrays not supported yet".to_string(),
                            };
                        }
                    }
                }
            }
        }
        CalcResult::Number(counta as f64)
    }

    fn subtotal_count(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let mut count = 0;
        for arg in args {
            match arg {
                Node::FunctionKind {
                    kind: Function::Subtotal | Function::Aggregate,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    match self.evaluate_node_with_reference(arg, cell) {
                        CalcResult::Range { left, right } => {
                            if left.sheet != right.sheet {
                                return CalcResult::new_error(
                                    Error::VALUE,
                                    cell,
                                    "Ranges are in different sheets".to_string(),
                                );
                            }
                            // We are not expecting subtotal to have open ranges
                            let row1 = left.row;
                            let row2 = right.row;
                            let column1 = left.column;
                            let column2 = right.column;

                            let excluded =
                                match self.subtotal_excluded_rows(left.sheet, row1..=row2, &mode) {
                                    Ok(rows) => rows,
                                    Err(message) => {
                                        return CalcResult::new_error(Error::ERROR, cell, message);
                                    }
                                };
                            for row in row1..=row2 {
                                if excluded.contains(&row) {
                                    continue;
                                }
                                for column in column1..=column2 {
                                    if self.cell_is_subtotal(left.sheet, row, column) {
                                        continue;
                                    }
                                    if let CalcResult::Number(_) =
                                        self.evaluate_cell(CellReferenceIndex {
                                            sheet: left.sheet,
                                            row,
                                            column,
                                        })
                                    {
                                        count += 1;
                                    }
                                }
                            }
                        }
                        // This hasn't been tested
                        CalcResult::Number(_) => count += 1,
                        _ => {}
                    }
                }
            }
        }
        CalcResult::Number(count as f64)
    }

    fn subtotal_average(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut sum = ScaledSum::ZERO;
        let l = values.len();
        for value in values {
            sum.add(value);
        }
        if l == 0 {
            return CalcResult::Error {
                error: Error::DIV,
                origin: cell,
                message: "Division by 0!".to_string(),
            };
        }
        let result = sum.divided_by(l as f64);
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }

    fn subtotal_sum(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut sum = ScaledSum::ZERO;
        for value in values {
            sum.add(value);
        }
        let result = sum.divided_by(1.);
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }

    fn subtotal_product(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut product = ScaledProduct::ONE;
        for value in values {
            if !value.is_finite() {
                return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
            }
            product.multiply(ScaledProduct::from_value(value));
        }
        let result = product.value();
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }

    fn subtotal_max(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = f64::NAN;
        for value in values {
            result = value.max(result);
        }
        if result.is_nan() {
            return CalcResult::Number(0.0);
        }
        CalcResult::Number(result)
    }

    fn subtotal_min(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = f64::NAN;
        for value in values {
            result = value.min(result);
        }
        if result.is_nan() {
            return CalcResult::Number(0.0);
        }
        CalcResult::Number(result)
    }
}
