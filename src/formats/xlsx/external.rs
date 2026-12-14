use super::{NS, Package, decode_xstring, resolve_part};
use ironcalc_base::expressions::{
    lexer::{Lexer, LexerMode},
    token::TokenType,
};
use std::collections::HashMap;

// Excel stores an unquoted external reference as [index]Sheet!A1.
// Consume the workbook qualifier together with the reference so neither the
// copy operation nor the evaluator can mistake it for a local sheet.
pub(super) fn next_token(lexer: &mut Lexer<'_>) -> Option<TokenType> {
    let token = lexer.next_token();
    if !matches!(token, TokenType::LeftBracket) {
        return Some(token);
    }
    if !matches!(lexer.next_token(), TokenType::Number(n) if n >= 1. && n.fract() == 0.)
        || !matches!(lexer.next_token(), TokenType::RightBracket)
    {
        return None;
    }
    match lexer.next_token() {
        token @ (TokenType::Reference { sheet: Some(_), .. }
        | TokenType::Range { sheet: Some(_), .. }) => Some(token),
        _ => None,
    }
}

type Cells = HashMap<(String, String), String>;

#[derive(Default)]
pub(crate) struct OfflineLinks {
    books: HashMap<u32, Cells>,
}

fn read_book(package: &Package, index: u32) -> Option<Cells> {
    let workbook = package.get("xl/workbook.xml").ok()?;
    let id = workbook.child_ns("externalReferences", NS)?.elements()
        .filter(|e| e.local() == "externalReference" && e.namespace_uri() == Some(NS))
        .nth(index.checked_sub(1)? as usize)?.attr("r:id")?;
    let rels = package.get("xl/_rels/workbook.xml.rels").ok()?;
    let link = rels.elements().find(|e| {
        e.attr("Id") == Some(id) && e.attr("TargetMode") != Some("External")
            && e.attr("Type").is_some_and(|t| t.ends_with("/externalLink"))
    })?;
    // Only inspect the embedded part. Never follow its externalLinkPath.
    let path = resolve_part("xl/workbook.xml", link.attr("Target")?).ok()?;
    let root = package.get(&path).ok()?;
    let book = root.child_ns("externalBook", NS)?;
    let names: Vec<_> = book.child_ns("sheetNames", NS)?.elements()
        .filter(|e| e.local() == "sheetName")
        .map(|e| e.attr("val").map(|v| decode_xstring(v).to_lowercase())).collect();
    let mut values = HashMap::new();
    for sheet in book.child_ns("sheetDataSet", NS)?.elements() {
        if sheet.local() != "sheetData" || matches!(sheet.attr("refreshError"), Some("1" | "true")) {
            continue;
        }
        let Some(Some(name)) = sheet.attr("sheetId").and_then(|s| s.parse::<usize>().ok())
            .and_then(|i| names.get(i)) else { continue };
        for cell in sheet.elements().filter(|e| e.local() == "row").flat_map(|r| r.elements()) {
            let (Some(addr), Some(v)) = (cell.attr("r"), cell.child_ns("v", NS)) else { continue };
            let raw = v.text();
            // Generate only typed literals, never executable formula fragments.
            let literal = match cell.attr("t").unwrap_or("n") {
                "n" => {
                    let Ok(n) = raw.trim().parse::<f64>() else { continue };
                    if !n.is_finite() { continue; }
                    format!("({n})")
                }
                "b" if matches!(raw.as_str(), "1" | "true") => "TRUE".into(),
                "b" if matches!(raw.as_str(), "0" | "false") => "FALSE".into(),
                "str" => format!("\"{}\"", decode_xstring(&raw).replace('"', "\"\"")),
                "e" if matches!(raw.as_str(), "#REF!" | "#N/A" | "#VALUE!" | "#DIV/0!" | "#NUM!" | "#NULL!" | "#NAME?") => raw,
                _ => continue,
            };
            values.insert((name.clone(), addr.to_ascii_uppercase()), literal);
        }
    }
    Some(values)
}

// Expand only complete rectangles. An absent external cache entry cannot
// safely be interpreted as a blank or as a zero price.
fn array_constant(values: &Cells, sheet: String, operand: &str) -> Option<String> {
    let (top, left, bottom, right) = crate::model::range(operand)?;
    let count = u64::from(bottom - top + 1) * u64::from(right - left + 1);
    if count > values.len() as u64 || count > 65_536 {
        return None;
    }
    let mut output = String::from("{");
    let mut key = (sheet, String::new());
    for row in top..=bottom {
        if row > top {
            output.push(';');
        }
        for column in left..=right {
            if column > left {
                output.push(',');
            }
            key.1 = crate::model::address(row, column);
            let literal = values.get(&key)?;
            // Scalar numbers are parenthesized for operator precedence.
            let value = literal.strip_prefix('(').and_then(|v| v.strip_suffix(')')).unwrap_or(literal);
            if output.len() + value.len() > 1_048_576 {
                return None;
            }
            output.push_str(value);
        }
    }
    output.push('}');
    Some(output)
}

impl OfflineLinks {
    pub(crate) fn substitute(&mut self, package: &Package, input: &str) -> Option<(String, bool)> {
        let formula = input.strip_prefix('=')?;
        if !formula.contains('[') || !formula.contains('!') {
            return None;
        }
        let mut lexer = Lexer::new(formula, LexerMode::A1,
            ironcalc_base::locale::get_locale("en").ok()?,
            ironcalc_base::language::get_language("en").ok()?);
        let offsets: Vec<_> = formula.char_indices().map(|(i, _)| i)
            .chain(std::iter::once(formula.len())).collect();
        let mut output = String::from("=");
        let mut copied = 0;
        let mut missing = false;
        loop {
            let start = offsets[lexer.get_position() as usize];
            match next_token(&mut lexer)? {
                TokenType::EOF => break,
                TokenType::Illegal(_) => return None,
                TokenType::Reference { sheet: Some(_), .. }
                | TokenType::Range { sheet: Some(_), .. } => {}
                _ => continue,
            }
            let end = offsets[lexer.get_position() as usize];
            let token = formula[start..end].trim();
            let (first, last) = match token.rsplit_once('!')?.1.split_once(':') {
                Some((_, end)) => (&token[..token.len() - end.len() - 1], Some(end)),
                None => (token, None),
            };
            let Some(operand) = super::external_cell_operand(first) else { continue };
            let scope = token.rsplit_once('!')?.0.trim_matches('\'');
            let (book, sheet) = scope.strip_prefix('[')?.split_once(']')?;
            let index = book.parse::<u32>().ok()?;
            let values = self.books.entry(index)
                .or_insert_with(|| read_book(package, index).unwrap_or_default());
            let sheet = sheet.replace("''", "'").to_lowercase();
            let array;
            let literal = if let Some(last) = last {
                array = array_constant(values, sheet, &format!("{operand}:{last}"));
                array.as_deref()
            } else {
                let key = (sheet, operand.replace('$', "").to_ascii_uppercase());
                values.get(&key).map(String::as_str)
            };
            output.push_str(&formula[copied..start]);
            if let Some(value) = literal {
                output.push_str(value);
            } else {
                missing = true;
                output.push_str("#REF!");
            }
            copied = end;
        }
        if copied == 0 { return None; }
        output.push_str(&formula[copied..]);
        Some((output, missing))
    }
}

#[test]
fn local_edits_recalculate_shared_external_prices_without_opening_the_other_book() {
    use crate::model::{Content, Document, Kind};
    let mut package = super::write(&Document::new(Kind::Spreadsheet)).unwrap();
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut refs = book.new_child("externalReferences");
    refs.push(refs.new_child("externalReference").with("r:id", "ext"));
    book.push(refs);
    package.put("xl/workbook.xml", &book);
    let mut rels = package.get("xl/_rels/workbook.xml.rels").unwrap();
    rels.push(rels.new_child("Relationship").with("Id", "ext")
        .with("Type", &format!("{rel}/externalLink")).with("Target", "externalLinks/ext.xml"));
    package.put("xl/_rels/workbook.xml.rels", &rels);
    package.parts.insert("xl/externalLinks/ext.xml".into(), format!(r#"<externalLink xmlns="{NS}">
        <externalBook><sheetNames><sheetName val="Prices"/><sheetName val="東京 店"/></sheetNames>
        <sheetDataSet>
          <sheetData sheetId="0"><row r="2"><cell r="A2" t="str"><v>鉛筆</v></cell><cell r="B2"><v>1200</v></cell></row>
            <row r="3"><cell r="A3" t="str"><v>用紙</v></cell><cell r="B3"><v>800</v></cell></row></sheetData>
          <sheetData sheetId="1"><row r="1"><cell r="B1" t="str"><v>=A1"東京"</v></cell></row></sheetData>
        </sheetDataSet></externalBook></externalLink>"#).into_bytes());
    let part = "xl/worksheets/wxele-sheet1.xml";
    package.parts.insert(part.into(), format!(r#"<worksheet xmlns="{NS}"><sheetData>
      <row r="1">
        <c r="A1"><v>3</v></c><c r="B1"><f t="shared" si="2" ref="B1:B2">A1*[1]Prices!$B2</f><v>1</v></c>
        <c r="C1"><f>SUM(B1:B2)</f></c>
        <c r="D1"><f>'[1]東京 店'!B1&amp;"!"</f></c>
        <c r="E1"><f>A1*[1]Prices!Z99</f><v>500</v></c>
        <c r="F1"><f>"[1]Prices!B2"</f></c>
        <c r="G1"><f>SUM([1]Prices!$B$2:$B$3)*A1</f></c>
        <c r="H1"><f>VLOOKUP("用紙",'[1]Prices'!A2:B3,2,FALSE)</f></c>
        <c r="I1"><f>SUM([1]Prices!B2:B4)</f><v>2000</v></c>
        <c r="J1"><f>_xlfn.XLOOKUP("鉛筆",[1]Prices!A2:A3,[1]Prices!B2:B3)</f></c>
        <c r="K1"><f>SUM([1]Prices!A1:XFD1048576)</f></c>
        <c r="L1"><f>SUM(A1:A2)+SUM([1]Prices!B2:B3)</f></c>
        <c r="M1"><f>_xlfn.XLOOKUP(800,[1]Prices!B2:B3,A1:A2)</f></c>
        <c r="N1"><f>_xlfn.XLOOKUP(2,{{1,2,2}},{{10,20,30}},0,0,-1)</f></c>
        <c r="O1"><f>_xlfn.XLOOKUP(2,{{1,2,3}},{{10,20,30}},0,0,2)</f></c>
        <c r="P1"><f>_xlfn.XLOOKUP(4,{{3,2,1}},{{30,20,10}},-1,0,-2)</f></c>
        <c r="Q1"><f>_xlfn.XLOOKUP(2,A1:A2,[1]Prices!B2:B3)</f></c>
      </row><row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" si="2"/></c></row>
      </sheetData></worksheet>"#).into_bytes());
    let mut doc = super::read(package).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    let cells = &sheets[0].cells;
    assert_eq!(cells["B2"].input, "=A2*[1]Prices!$B3");
    assert_eq!(cells["C1"].value, "5200");
    assert_eq!(cells["D1"].value, "=A1\"東京\"!");
    assert_eq!(cells["E1"].value, "#REF!");
    assert_eq!(cells["F1"].value, "[1]Prices!B2");
    assert_eq!(cells["G1"].value, "6000");
    assert_eq!(cells["H1"].value, "800");
    assert_eq!(cells["I1"].value, "#REF!");
    assert_eq!(cells["J1"].value, "1200");
    assert_eq!(cells["K1"].value, "#REF!");
    assert_eq!(cells["L1"].value, "2005");
    assert_eq!(cells["M1"].value, "2");
    assert_eq!(cells["N1"].value, "30");
    assert_eq!(cells["O1"].value, "20");
    assert_eq!(cells["P1"].value, "-1");
    assert_eq!(cells["Q1"].value, "800");
    sheets[0].ensure_cell(1, 1).input = "4".into();
    doc.recalculate();
    let saved = super::write(&doc).unwrap();
    let root = saved.get(part).unwrap();
    let row = root.child_ns("sheetData", NS).unwrap().child_ns("row", NS).unwrap();
    let c = row.elements().find(|c| c.attr("r") == Some("C1")).unwrap();
    assert_eq!(c.child_ns("v", NS).unwrap().text(), "6400");
    let mut reopened = super::read(saved).unwrap();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else { unreachable!() };
    assert_eq!(sheets[0].cells["B1"].input, "=A1*[1]Prices!$B2");
    assert_eq!(sheets[0].cells["C1"].value, "6400");
    assert_eq!(sheets[0].cells["G1"].input, "=SUM([1]Prices!$B$2:$B$3)*A1");
    assert_eq!(sheets[0].cells["G1"].value, "8000");
}
