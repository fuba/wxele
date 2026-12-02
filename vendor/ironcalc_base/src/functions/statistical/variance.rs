use crate::expressions::parser::ArrayNode;
use crate::expressions::types::CellReferenceIndex;
use crate::{
    calc_result::CalcResult, expressions::parser::Node, expressions::token::Error, model::Model,
};

impl<'a> Model<'a> {
    pub(crate) fn fn_var_p(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.is_empty() {
            return CalcResult::new_args_number_error(cell);
        }

        let mut dispersion = crate::arithmetic::ScaledDispersion::default();

        for arg in args {
            match self.evaluate_node_with_reference(arg, cell) {
                CalcResult::Number(value) => {
                    dispersion.add(value);
                }
                CalcResult::Boolean(value) => dispersion.add(if value { 1. } else { 0. }),
                CalcResult::String(value) => {
                    let Some(number) = crate::number_format::parse_finite_number(&value) else {
                        return CalcResult::new_error(Error::VALUE, cell, "Invalid number".into());
                    };
                    dispersion.add(number);
                }
                CalcResult::Range { left, right } => {
                    if left.sheet != right.sheet {
                        return CalcResult::new_error(
                            Error::VALUE,
                            cell,
                            "Ranges are in different sheets".to_string(),
                        );
                    }

                    let row1 = left.row;
                    let mut row2 = right.row;
                    let column1 = left.column;
                    let mut column2 = right.column;

                    match self.clip_to_used_area(left.sheet, row1, column1, row2, column2) {
                        Ok((r, c)) => {
                            row2 = r;
                            column2 = c;
                        }
                        Err(message) => return CalcResult::new_error(Error::ERROR, cell, message),
                    }

                    for row in row1..row2 + 1 {
                        for column in column1..(column2 + 1) {
                            match self.evaluate_cell(CellReferenceIndex {
                                sheet: left.sheet,
                                row,
                                column,
                            }) {
                                CalcResult::Number(value) => {
                                    dispersion.add(value);
                                }
                                error @ CalcResult::Error { .. } => return error,
                                _ => {
                                    // ignore non-numeric
                                }
                            }
                        }
                    }
                }
                CalcResult::Array(array) => {
                    for row in array {
                        for value in row {
                            match value {
                                ArrayNode::Number(value) => {
                                    dispersion.add(value);
                                }
                                ArrayNode::Error(error) => {
                                    return CalcResult::Error {
                                        error,
                                        origin: cell,
                                        message: "Error in array".to_string(),
                                    };
                                }
                                _ => {
                                    // ignore non-numeric
                                }
                            }
                        }
                    }
                }
                error @ CalcResult::Error { .. } => return error,
                _ => {
                    // ignore non-numeric
                }
            }
        }

        if dispersion.count == 0 {
            return CalcResult::new_error(
                Error::DIV,
                cell,
                "VAR.P with no numeric data".to_string(),
            );
        }

        let result = dispersion.result(false, false);
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }

    pub(crate) fn fn_var_s(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.is_empty() {
            return CalcResult::new_args_number_error(cell);
        }

        let mut dispersion = crate::arithmetic::ScaledDispersion::default();

        for arg in args {
            match self.evaluate_node_with_reference(arg, cell) {
                CalcResult::Number(value) => {
                    dispersion.add(value);
                }
                CalcResult::Boolean(value) => dispersion.add(if value { 1. } else { 0. }),
                CalcResult::String(value) => {
                    let Some(number) = crate::number_format::parse_finite_number(&value) else {
                        return CalcResult::new_error(Error::VALUE, cell, "Invalid number".into());
                    };
                    dispersion.add(number);
                }
                CalcResult::Range { left, right } => {
                    if left.sheet != right.sheet {
                        return CalcResult::new_error(
                            Error::VALUE,
                            cell,
                            "Ranges are in different sheets".to_string(),
                        );
                    }

                    let row1 = left.row;
                    let mut row2 = right.row;
                    let column1 = left.column;
                    let mut column2 = right.column;

                    match self.clip_to_used_area(left.sheet, row1, column1, row2, column2) {
                        Ok((r, c)) => {
                            row2 = r;
                            column2 = c;
                        }
                        Err(message) => return CalcResult::new_error(Error::ERROR, cell, message),
                    }

                    for row in row1..row2 + 1 {
                        for column in column1..(column2 + 1) {
                            match self.evaluate_cell(CellReferenceIndex {
                                sheet: left.sheet,
                                row,
                                column,
                            }) {
                                CalcResult::Number(value) => {
                                    dispersion.add(value);
                                }
                                error @ CalcResult::Error { .. } => return error,
                                _ => {
                                    // ignore non-numeric
                                }
                            }
                        }
                    }
                }
                CalcResult::Array(array) => {
                    for row in array {
                        for value in row {
                            match value {
                                ArrayNode::Number(value) => {
                                    dispersion.add(value);
                                }
                                ArrayNode::Error(error) => {
                                    return CalcResult::Error {
                                        error,
                                        origin: cell,
                                        message: "Error in array".to_string(),
                                    };
                                }
                                _ => {
                                    // ignore non-numeric
                                }
                            }
                        }
                    }
                }
                error @ CalcResult::Error { .. } => return error,
                _ => {
                    // ignore non-numeric
                }
            }
        }

        if dispersion.count <= 1 {
            return CalcResult::new_error(
                Error::DIV,
                cell,
                "VAR.S requires at least two numeric values".to_string(),
            );
        }

        let result = dispersion.result(true, false);
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }

    pub(crate) fn fn_vara(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.is_empty() {
            return CalcResult::new_args_number_error(cell);
        }

        let mut dispersion = crate::arithmetic::ScaledDispersion::default();

        for arg in args {
            match self.evaluate_node_in_context(arg, cell) {
                CalcResult::Number(value) => {
                    dispersion.add(value);
                }
                CalcResult::Boolean(value) => dispersion.add(if value { 1. } else { 0. }),
                CalcResult::String(value) => {
                    if matches!(arg, Node::ReferenceKind { .. }) {
                        dispersion.add(0.);
                    } else if let Some(number) = crate::number_format::parse_finite_number(&value) {
                        dispersion.add(number);
                    } else {
                        return CalcResult::new_error(Error::VALUE, cell, "Invalid number".into());
                    }
                }
                CalcResult::Range { left, right } => {
                    if left.sheet != right.sheet {
                        return CalcResult::new_error(
                            Error::VALUE,
                            cell,
                            "Ranges are in different sheets".to_string(),
                        );
                    }

                    let row1 = left.row;
                    let mut row2 = right.row;
                    let column1 = left.column;
                    let mut column2 = right.column;

                    match self.clip_to_used_area(left.sheet, row1, column1, row2, column2) {
                        Ok((r, c)) => {
                            row2 = r;
                            column2 = c;
                        }
                        Err(message) => return CalcResult::new_error(Error::ERROR, cell, message),
                    }

                    for row in row1..=row2 {
                        for column in column1..=column2 {
                            match self.evaluate_cell(CellReferenceIndex {
                                sheet: left.sheet,
                                row,
                                column,
                            }) {
                                CalcResult::Number(value) => {
                                    dispersion.add(value);
                                }
                                CalcResult::String(_) => {
                                    dispersion.add(0.0);
                                }
                                CalcResult::Boolean(value) => {
                                    let val = if value { 1.0 } else { 0.0 };
                                    dispersion.add(val);
                                }
                                error @ CalcResult::Error { .. } => return error,
                                _ => {
                                    // ignore non-numeric for now (A semantics to be added)
                                }
                            }
                        }
                    }
                }
                CalcResult::Array(array) => {
                    for row in array {
                        for value in row {
                            match value {
                                ArrayNode::Number(value) => {
                                    dispersion.add(value);
                                }
                                ArrayNode::Error(error) => {
                                    return CalcResult::Error {
                                        error,
                                        origin: cell,
                                        message: "Error in array".to_string(),
                                    };
                                }
                                _ => {
                                    // ignore non-numeric for now (A semantics to be added)
                                }
                            }
                        }
                    }
                }
                error @ CalcResult::Error { .. } => return error,
                _ => {
                    // ignore non-numeric for now (A semantics to be added)
                }
            }
        }

        if dispersion.count <= 1 {
            return CalcResult::new_error(
                Error::DIV,
                cell,
                "VARA requires at least two numeric values".to_string(),
            );
        }

        let result = dispersion.result(true, false);
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }

    pub(crate) fn fn_varpa(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.is_empty() {
            return CalcResult::new_args_number_error(cell);
        }

        let mut dispersion = crate::arithmetic::ScaledDispersion::default();

        for arg in args {
            match self.evaluate_node_in_context(arg, cell) {
                CalcResult::Number(value) => {
                    dispersion.add(value);
                }
                CalcResult::Boolean(value) => dispersion.add(if value { 1. } else { 0. }),
                CalcResult::String(value) => {
                    if matches!(arg, Node::ReferenceKind { .. }) {
                        dispersion.add(0.);
                    } else if let Some(number) = crate::number_format::parse_finite_number(&value) {
                        dispersion.add(number);
                    } else {
                        return CalcResult::new_error(Error::VALUE, cell, "Invalid number".into());
                    }
                }
                CalcResult::Range { left, right } => {
                    if left.sheet != right.sheet {
                        return CalcResult::new_error(
                            Error::VALUE,
                            cell,
                            "Ranges are in different sheets".to_string(),
                        );
                    }

                    let row1 = left.row;
                    let mut row2 = right.row;
                    let column1 = left.column;
                    let mut column2 = right.column;

                    match self.clip_to_used_area(left.sheet, row1, column1, row2, column2) {
                        Ok((r, c)) => {
                            row2 = r;
                            column2 = c;
                        }
                        Err(message) => return CalcResult::new_error(Error::ERROR, cell, message),
                    }

                    for row in row1..row2 + 1 {
                        for column in column1..(column2 + 1) {
                            match self.evaluate_cell(CellReferenceIndex {
                                sheet: left.sheet,
                                row,
                                column,
                            }) {
                                CalcResult::Number(value) => {
                                    dispersion.add(value);
                                }
                                CalcResult::String(_) => {
                                    dispersion.add(0.0);
                                }
                                CalcResult::Boolean(value) => {
                                    let val = if value { 1.0 } else { 0.0 };
                                    dispersion.add(val);
                                }
                                error @ CalcResult::Error { .. } => return error,
                                _ => {
                                    // ignore non-numeric for now
                                }
                            }
                        }
                    }
                }
                CalcResult::Array(array) => {
                    for row in array {
                        for value in row {
                            match value {
                                ArrayNode::Number(value) => {
                                    dispersion.add(value);
                                }
                                ArrayNode::Error(error) => {
                                    return CalcResult::Error {
                                        error,
                                        origin: cell,
                                        message: "Error in array".to_string(),
                                    };
                                }
                                _ => {
                                    // ignore non-numeric for now
                                }
                            }
                        }
                    }
                }
                error @ CalcResult::Error { .. } => return error,
                _ => {
                    // ignore non-numeric for now
                }
            }
        }

        if dispersion.count == 0 {
            return CalcResult::new_error(
                Error::DIV,
                cell,
                "VARPA with no numeric data".to_string(),
            );
        }

        let result = dispersion.result(false, false);
        if !result.is_finite() {
            return CalcResult::new_error(Error::NUM, cell, "Numeric overflow".into());
        }
        CalcResult::Number(result)
    }
}
