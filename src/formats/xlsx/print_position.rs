//! Sparse position searches used by variable-length forms.
use super::*;
use ironcalc_base::{cell::CellValue, expressions::token::Error};

pub(super) fn evaluate(
    name: &str,
    arguments: &str,
    depth: usize,
    sheet: &Sheet,
    leaf: &PrintExpressionSource<'_>,
) -> Option<std::result::Result<u32, Error>> {
    if name.eq_ignore_ascii_case("MATCH") {
        return Some(lookup_print_match(arguments, depth, sheet, leaf)?.ok_or(Error::NA));
    }
    let args = defined_areas(arguments);
    let lookup = name.eq_ignore_ascii_case("LOOKUP");
    let (predicate, reverse, result) = if lookup {
        // LOOKUP(2,1/(range<>""),ROW(range)) ignores errors in the search vector.
        let [key, vector, result] = args.as_slice() else { return None };
        if print_number_literal(key)? < 1. { return None; }
        let terms = print_dimension_terms(without_outer_print_groups(vector))?;
        let [('+', numerator), ('/', denominator)] = terms.as_slice() else { return None };
        if print_number_literal(numerator)? != 1. { return None; }
        (print_expression_group(denominator)?, true, Some(*result))
    } else {
        // XMATCH(TRUE,range<>"",0,-1) returns a relative position.
        let [key, predicate, options @ ..] = args.as_slice() else { return None };
        if options.len() > 2 || print_boolean(key)? != 1. { return None; }
        let option = |index, default| match options.get(index).copied() {
            None | Some("") => Some(default),
            Some(value) => value.trim().parse::<f64>().ok(),
        };
        if option(0, 0.)? != 0. { return None; }
        let reverse = match option(1, 1.)? {
            1. => false,
            -1. => true,
            _ => return None,
        };
        (*predicate, reverse, None)
    };
    let (left, "<>", right) = print_comparison(without_outer_print_groups(predicate))?
        else { return None };
    let reference = match (left.trim(), right.trim()) {
        (reference, "\"\"") | ("\"\"", reference) => reference,
        _ => return None,
    };
    let (source, region) = leaf.region(sheet, without_outer_print_groups(reference))?;
    let bounds @ (top, left, bottom, right) = region.bounds((1_048_576, 16_384));
    if top != bottom && left != right { return None; }
    let start = if let Some(result) = result {
        let (axis, range) = result.strip_suffix(')')?.split_once('(')?;
        let (_, output) = leaf.region(sheet, range.trim())?;
        let (r, c, end_r, end_c) = output.bounds((1_048_576, 16_384));
        if (end_r - r, end_c - c) != (bottom - top, right - left) { return None; }
        if axis.trim().eq_ignore_ascii_case("ROW") && left == right {
            r
        } else if axis.trim().eq_ignore_ascii_case("COLUMN") && top == bottom {
            c
        } else {
            return None;
        }
    } else {
        1
    };
    // Stored cells are not in worksheet order. For XMATCH the nearest
    // error matters only if it is encountered before the first match.
    let mut best: Option<(u32, std::result::Result<u32, Error>)> = None;
    for (row, col, cell) in print_cells_with_position(source, bounds) {
        let offset = (row - top) + (col - left);
        if best.as_ref().is_some_and(|(old, _)| if reverse { offset <= *old } else { offset >= *old }) {
            continue;
        }
        let value = match print_cell_value(cell) {
            Ok(CellValue::None) => continue,
            Ok(CellValue::String(s)) if s.is_empty() => continue,
            Err(_) if lookup => continue,
            Err(error) => Err(error),
            Ok(_) => Ok(start + offset),
        };
        best = Some((offset, value));
    }
    Some(best.map_or(Err(Error::NA), |(_, value)| value))
}

#[test]
fn sparse_form_positions_keep_zero_skip_empty_strings_and_handle_errors() {
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let mut source = Sheet::new("印刷 設定");
    for (row, col, input) in [
        (3, 2, "見出し"), (11, 2, "0"), (12, 2, "=\"\""),
        (8, 5, "=FALSE()"), (8, 7, "最後"), (10, 3, "=1/0"),
        (9, 3, "東京"), (11, 3, "大阪"),
    ] {
        source.ensure_cell(row, col).input = input.into();
    }
    sheets.push(source);
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else { unreachable!() };
    let eval = |s: &str| dynamic_print_dimension_in_book(&sheets[0], sheets, Some(&s), 0).map(|v| v.0);
    for (formula, value) in [
        (r#"LOOKUP(2,1/('印刷 設定'!$B:$B<>""),ROW($B:$B))"#, 11),
        (r#"_xlfn.XMATCH(TRUE,'印刷 設定'!$B$3:$B$12<>"",0,-1)"#, 9),
        (r#"XMATCH(TRUE(),(""<> '印刷 設定'!$B$2:$B$12))"#, 2),
        (r#"XMATCH(TRUE,'印刷 設定'!$E$8:$J$8<>"",,-1)"#, 3),
        (r#"LOOKUP(2,1/('印刷 設定'!$8:$8<>""),COLUMN($8:$8))"#, 7),
        (r#"IFNA(XMATCH(TRUE,$Z:$Z<>"",0,-1),5)"#, 5),
        (r#"IFERROR(XMATCH(TRUE,'印刷 設定'!$C$9:$C$10<>"",0,-1),6)"#, 6),
        (r#"XMATCH(TRUE,'印刷 設定'!$C:$C<>"",0,-1)"#, 11),
        (r#"LOOKUP(2,1/('印刷 設定'!$C$9:$C$10<>""),ROW($A$2:$A$3))"#, 2),
    ] {
        assert_eq!(eval(formula), Some(value), "{formula}");
    }
    for unsupported in [
        r#"LOOKUP(2,1/($A:$A<>""),ROW($A$1:$A$2))"#,
        r#"XMATCH(TRUE,$A:$B<>"",0,-1)"#,
        r#"XMATCH(TRUE,$A:$A<>"",0,2)"#,
    ] {
        assert_eq!(eval(unsupported), None);
    }
}

#[test]
fn saved_form_follows_last_populated_row_across_gaps() {
    for position in [r#"LOOKUP(2,1/($C:$C<>""),ROW($C:$C))"#, r#"_xlfn.XMATCH(TRUE,$C:$C<>"",0,-1)"#] {
        let mut doc = Document::new(crate::model::Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let formula = format!("OFFSET($A$1,0,0,{position},1)");
        sheets[0].print.range = formula.clone();
        sheets[0].ensure_cell(1, 3).input = "見出し".into();
        sheets[0].ensure_cell(12, 3).input = "末尾".into();
        doc.recalculate();
        let mut doc = read(write(&doc).unwrap()).unwrap();
        for expected in [12, 1] {
            doc.recalculate();
            let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
            assert_eq!(sheets[0].print.range, formula);
            assert_eq!(print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
                [PrintRegion::Cells((1, 1, expected, 1))]);
            sheets[0].ensure_cell(12, 3).input.clear();
        }
    }
}

#[test]
fn last_row_reference_moves_with_the_control_column() {
    use crate::sheet_edit::{Action, Axis};
    for position in [r#"LOOKUP(2,1/($C:$C<>""),ROW($C:$C))"#, r#"_xlfn.XMATCH(TRUE,$C:$C<>"",0,-1)"#] {
        let mut doc = Document::new(crate::model::Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        sheets[0].ensure_cell(8, 3).input = "小計".into();
        sheets[0].print.range = format!("OFFSET($A$1,0,0,{position},1)");
        doc.recalculate();
        crate::sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
        let mut doc = read(write(&doc).unwrap()).unwrap();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else { unreachable!() };
        assert!(sheets[0].print.range.contains("$D:$D"), "{}", sheets[0].print.range);
        assert_eq!(print_regions(None, 0, &sheets[0], sheets).unwrap().areas,
            [PrintRegion::Cells((1, 1, 8, 1))]);
    }
}
