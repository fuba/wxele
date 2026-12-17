//! BIFF8 expression compiler. No formula interpreter is embedded in this module:
//! IronCalc supplies the AST and cached result; this emits MS-XLS RPN tokens.
use crate::{Result, model::*};
use ironcalc_base::Function;
use ironcalc_base::expressions::{
    parser::{Node, Parser, new_parser_english},
    token::{OpCompare, OpProduct, OpSum, OpUnary},
    types::CellReferenceRC,
};
use std::collections::BTreeMap;
#[path = "xls_formula_functions.rs"]
mod functions;
pub(crate) struct Compiler {
    parser: Parser<'static>,
    links: BTreeMap<u32, u16>,
    pub(super) names: Vec<XlsDefinedName>,
}
struct Code<'a> {
    context: CellReferenceRC,
    name_sheet: Option<u32>,
    links: &'a mut BTreeMap<u32, u16>,
    names: &'a [XlsDefinedName],
    bytes: Vec<u8>,
    actual_extra: usize,
    stack: usize,
    max_stack: usize,
    volatile_calls: usize,
    array_context: bool,
}
impl Compiler {
    pub(crate) fn for_document(doc: &Document, sheets: &[Sheet]) -> Result<Self> {
        let Some(package) = doc.package.as_deref() else {
            return Self::with_names(sheets, &doc.xls_defined_names);
        };
        let book = package.get("xl/workbook.xml")?;
        if let Some(definitions) = book.child("definedNames")
            && (definitions
                .attrs
                .iter()
                .any(|(key, _)| key != "xmlns" && !key.starts_with("xmlns:"))
                || definitions.children.iter().any(|node| match node {
                    super::Node::Element(_) => false,
                    super::Node::Text(text) => !text.trim().is_empty(),
                    _ => true,
                }))
        {
            return Err("名前定義一覧の未知要素を保持するには XLSX で保存してください".into());
        }
        let mut names = Vec::new();
        for node in book
            .child("definedNames")
            .into_iter()
            .flat_map(super::Element::elements)
        {
            if node.local() != "definedName" || node.namespace_uri() != book.namespace_uri() {
                return Err("未知の名前定義要素を保持するには XLSX で保存してください".into());
            }
            let name = node.attr("name").ok_or("名前定義の名前がありません")?;
            if name.to_ascii_lowercase().starts_with("_xlnm.") {
                if name.eq_ignore_ascii_case("_xlnm.Print_Area")
                    || name.eq_ignore_ascii_case("_xlnm.Print_Titles")
                {
                    continue;
                }
                return Err("この組込み名前定義を保持するには XLSX で保存してください".into());
            }
            if node.attrs.iter().any(|(key, _)| {
                !matches!(key.as_str(), "name" | "localSheetId" | "hidden" | "xmlns")
                    && !key.starts_with("xmlns:")
            }) || node
                .children
                .iter()
                .any(|node| !matches!(node, super::Node::Text(_)))
            {
                return Err("追加の属性・要素を持つ名前定義は XLSX で保存してください".into());
            }
            let scope = node
                .attr("localSheetId")
                .map(|scope| {
                    scope
                        .trim()
                        .parse::<usize>()
                        .map_err(|_| "名前定義のシート番号が不正です".to_owned())
                })
                .transpose()?;
            names.push(XlsDefinedName {
                name: name.into(),
                formula: Some(node.text()),
                scope,
                hidden: matches!(node.attr("hidden").map(str::trim), Some("1" | "true")),
            });
        }
        Self::with_names(sheets, &names)
    }
    pub fn new(sheets: &[Sheet]) -> Self {
        Self {
            parser: new_parser_english(
                sheets.iter().map(|s| s.name.clone()).collect(),
                vec![],
                Default::default(),
            ),
            links: Default::default(),
            names: Vec::new(),
        }
    }
    pub(super) fn with_names(sheets: &[Sheet], names: &[XlsDefinedName]) -> Result<Self> {
        let mut compiler = Self::new(sheets);
        let mut definitions = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            let formula = name
                .formula
                .as_ref()
                .ok_or_else(|| format!("XLS 名前定義「{}」の式は保存に対応中です", name.name))?;
            if !ironcalc_base::expressions::utils::is_valid_identifier(&name.name)
                || name.name.encode_utf16().count() > 255
                || name
                    .scope
                    .is_some_and(|index| index >= sheets.len() || index >= 32767)
                || !seen.insert((name.name.to_lowercase(), name.scope))
            {
                return Err("xls 名前定義の名前または適用範囲が不正です".into());
            }
            definitions.push((
                name.name.clone(),
                name.scope.map(|index| index as u32),
                formula.clone(),
            ));
        }
        compiler.parser = new_parser_english(
            sheets.iter().map(|sheet| sheet.name.clone()).collect(),
            definitions,
            Default::default(),
        );
        compiler.names = names.to_vec();
        Ok(compiler)
    }
    pub(super) fn write_names(&mut self, sheets: &[Sheet], out: &mut Vec<u8>) -> Result<()> {
        for name in self.names.clone() {
            let scope = name.scope.unwrap_or(0);
            let mut tokens = Vec::new();
            let areas = super::xlsx::defined_areas(name.formula.as_deref().unwrap());
            let multiple = areas.len() > 1;
            for (index, area) in areas.into_iter().enumerate() {
                let area = area.trim().strip_prefix('=').unwrap_or(area.trim()).trim();
                if let Ok(value) = area.parse::<f64>() {
                    if multiple {
                        return Err("XLS の複数領域の名前定義にはセル参照を指定してください".into());
                    }
                    if !value.is_finite() {
                        return Err("xls 名前定義の数値が不正です".into());
                    }
                    tokens.push(0x1f);
                    tokens.extend(value.to_le_bytes());
                    if index > 0 {
                        tokens.push(0x10);
                    }
                    continue;
                }
                let context = CellReferenceRC {
                    sheet: sheets[scope].name.clone(),
                    row: 1,
                    column: 1,
                };
                let expression = self.parser.parse(area, &context);
                let supported = !area.is_empty()
                    && ironcalc_base::expressions::utils::is_absolute_name_expression(&expression)
                    && readable_name_expression(&expression)
                    && (!multiple || reference(&expression));
                if !supported {
                    return Err(
                        "この名前定義の式または相対参照は XLS の保存に対応していません".into(),
                    );
                }
                tokens.extend(self.compile_print_name(
                    &format!("={area}"),
                    &sheets[scope].name,
                    scope,
                )?);
                if index > 0 {
                    tokens.push(0x10);
                }
            }
            if tokens.len() > 1800 {
                return Err("xls 名前定義の式が長すぎます".into());
            }
            let units: Vec<_> = name.name.encode_utf16().collect();
            let mut data = vec![0; 14];
            data[0] = u8::from(name.hidden);
            data[3] = units.len() as u8;
            data[4..6].copy_from_slice(&(tokens.len() as u16).to_le_bytes());
            data[8..10]
                .copy_from_slice(&(name.scope.map_or(0, |index| index + 1) as u16).to_le_bytes());
            data.push(1);
            for unit in units {
                data.extend(unit.to_le_bytes());
            }
            data.extend(tokens);
            super::legacy::record(0x18, &data, out);
        }
        Ok(())
    }
    pub fn compile(&mut self, input: &str, sheet: &str, row: u32, col: u32) -> Result<Vec<u8>> {
        self.compile_with_class(input, sheet, row, col, None)
    }
    pub(crate) fn check_cell(
        &mut self,
        input: &str,
        sheet: &str,
        row: u32,
        col: u32,
    ) -> Result<()> {
        if input.starts_with('=') {
            self.compile(input, sheet, row, col).map_err(|error| {
                format!(
                    "{sheet}!{} の数式を XLS に保存できません。{error}",
                    address(row, col)
                )
            })?;
        }
        Ok(())
    }

    pub(super) fn compile_print_name(
        &mut self,
        input: &str,
        sheet: &str,
        index: usize,
    ) -> Result<Vec<u8>> {
        self.compile_with_class(input, sheet, 1, 1, Some(index as u32))
    }
    pub(super) fn try_compile_print_names(
        &mut self,
        compile: impl FnOnce(&mut Self) -> Result<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        let links = self.links.clone();
        match compile(self) {
            Ok(tokens) => Some(tokens),
            Err(_) => {
                self.links = links;
                None
            }
        }
    }
    fn compile_with_class(
        &mut self,
        input: &str,
        sheet: &str,
        row: u32,
        col: u32,
        name_sheet: Option<u32>,
    ) -> Result<Vec<u8>> {
        if input.len() > 8192 {
            return Err("xls 数式が長すぎます".into());
        }
        let context = CellReferenceRC {
            sheet: sheet.into(),
            row: row as i32,
            column: col as i32,
        };
        let body = input.strip_prefix('=').ok_or("数式ではありません")?;
        let index_range = name_sheet.and_then(|_| super::xlsx::index_title_arguments(body));
        let mut code = Code {
            context,
            name_sheet,
            links: &mut self.links,
            names: &self.names,
            bytes: vec![],
            actual_extra: 0,
            stack: 0,
            max_stack: 0,
            volatile_calls: 0,
            array_context: false,
        };
        if let Some((start, arguments)) = index_range {
            if let Some(start) = start {
                let node = self.parser.parse(start, &code.context);
                code.node(&node, true, 0)?;
            }
            let anchor = arguments
                .first()
                .ok_or("xls INDEX の基準範囲がありません")?;
            let members = super::xlsx::index_reference_members(anchor);
            if members.len() > 1 {
                if !(2..=4).contains(&arguments.len()) {
                    return Err("xls INDEX の引数個数が範囲外です".into());
                }
                for (index, member) in members.into_iter().enumerate() {
                    let node = self.parser.parse(member, &code.context);
                    if !matches!(node, Node::ReferenceKind { .. } | Node::RangeKind { .. }) {
                        return Err("xls INDEX の参照領域が不正です".into());
                    }
                    code.node(&node, true, 1)?;
                    if index > 0 {
                        code.bytes.push(0x10); // PtgUnion
                        code.stack -= 1;
                    }
                }
                for argument in &arguments[1..] {
                    let node = if argument.is_empty() {
                        Node::EmptyArgKind
                    } else {
                        self.parser.parse(argument, &code.context)
                    };
                    code.node(&node, false, 1)?;
                }
                code.bytes.extend([0x22, arguments.len() as u8]);
                code.word(29); // INDEX, reference class
                code.stack -= arguments.len() - 1;
            } else {
                let endpoint = self
                    .parser
                    .parse(&format!("INDEX({})", arguments.join(",")), &code.context);
                code.node(&endpoint, true, 0)?;
            }
            if start.is_some() {
                code.bytes.push(0x11);
                code.stack -= 1;
            }
        } else {
            let node = self.parser.parse(body, &code.context);
            code.node(&node, name_sheet.is_some(), 0)?;
        }
        if code.bytes.len() + code.actual_extra > 1800 || code.max_stack > 40 || code.stack != 1 {
            return Err("xls 数式のトークン容量または評価スタック上限を超えています".into());
        }
        Ok(code.bytes)
    }
    pub fn sheet_link(&mut self, sheet: usize) -> Result<u16> {
        link_index(
            &mut self.links,
            u32::try_from(sheet).map_err(|_| "xls シート番号が範囲外です")?,
        )
    }
    pub(super) fn absolute_area_tokens(
        &mut self,
        sheet: usize,
        area: PrintArea,
    ) -> Result<Vec<u8>> {
        let (top, left, bottom, right) = area;
        if top == 0 || left == 0 || bottom < top || right < left || bottom > 65_536 || right > 256 {
            return Err("XLS のセル参照は65536行・256列以内で指定してください".into());
        }
        let mut tokens = vec![0x3b];
        tokens.extend(self.sheet_link(sheet)?.to_le_bytes());
        for coordinate in [top, bottom, left, right] {
            tokens.extend(((coordinate - 1) as u16).to_le_bytes());
        }
        Ok(tokens)
    }
    pub(super) fn linked_sheets(&self) -> Vec<u32> {
        let mut sheets = vec![0; self.links.len()];
        for (&sheet, &link) in &self.links {
            sheets[usize::from(link)] = sheet;
        }
        sheets
    }
    pub fn write_links(&self, out: &mut Vec<u8>) -> Result<()> {
        if self.links.is_empty() {
            return Ok(());
        }
        super::legacy::record(0x01ae, &[0, 0, 1, 4], out); // self-referencing SupBook
        let mut data = (self.links.len() as u16).to_le_bytes().to_vec();
        for sheet in self.linked_sheets() {
            if sheet > 32766 {
                return Err("xls 参照先のシート番号が上限を超えています".into());
            }
            data.extend(0u16.to_le_bytes());
            data.extend((sheet as u16).to_le_bytes());
            data.extend((sheet as u16).to_le_bytes());
        }
        super::legacy::record(0x0017, &data, out);
        Ok(())
    }
}
fn link_index(links: &mut BTreeMap<u32, u16>, sheet: u32) -> Result<u16> {
    if sheet > 32766 {
        return Err("xls 参照先のシート番号が上限を超えています".into());
    }
    let count = links.len();
    if count >= 1370 && !links.contains_key(&sheet) {
        return Err("xls 別シート参照の件数が上限を超えています".into());
    }
    Ok(*links.entry(sheet).or_insert(count as u16))
}
// Keep named-expression output within the functions the BIFF name decoder
// understands. Cell formulas have a larger function table.
fn readable_name_expression(node: &Node) -> bool {
    match node {
        Node::FunctionKind { kind, args } => {
            matches!(
                kind.to_xlsx_string().as_str(),
                "COUNT"
                    | "IF"
                    | "ISNA"
                    | "ISERROR"
                    | "SUM"
                    | "AVERAGE"
                    | "MIN"
                    | "MAX"
                    | "ROW"
                    | "COLUMN"
                    | "NA"
                    | "SQRT"
                    | "ABS"
                    | "INT"
                    | "SIGN"
                    | "ROUND"
                    | "INDEX"
                    | "MID"
                    | "LEN"
                    | "TRUE"
                    | "FALSE"
                    | "AND"
                    | "OR"
                    | "NOT"
                    | "MOD"
                    | "MATCH"
                    | "ROWS"
                    | "COLUMNS"
                    | "OFFSET"
                    | "HLOOKUP"
                    | "VLOOKUP"
                    | "LEFT"
                    | "RIGHT"
                    | "EXACT"
                    | "REPLACE"
                    | "ISERR"
                    | "ISTEXT"
                    | "ISNUMBER"
                    | "ISBLANK"
                    | "COUNTA"
                    | "PRODUCT"
                    | "MEDIAN"
                    | "TRUNC"
                    | "ISLOGICAL"
                    | "ROUNDUP"
                    | "ROUNDDOWN"
                    | "FLOOR"
                    | "CEILING"
                    | "POWER"
                    | "SUBTOTAL"
                    | "SUMIF"
                    | "COUNTIF"
                    | "COUNTBLANK"
                    | "IFERROR"
                    | "_xlfn.IFNA"
                    | "_xlfn.IFS"
            ) && args.iter().all(readable_name_expression)
        }
        Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpRangeKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            readable_name_expression(left) && readable_name_expression(right)
        }
        Node::UnaryKind { right, .. } => readable_name_expression(right),
        _ => true,
    }
}
fn reference(node: &Node) -> bool {
    match node {
        Node::ReferenceKind { .. }
        | Node::RangeKind { .. }
        | Node::DefinedNameKind(_)
        | Node::QualifiedDefinedNameKind { .. } => true,
        Node::FunctionKind { kind, .. } => matches!(
            kind.to_xlsx_string().as_str(),
            "INDEX" | "OFFSET" | "INDIRECT"
        ),
        _ => false,
    }
}
impl Code<'_> {
    fn push(&mut self) {
        self.stack += 1;
        self.max_stack = self.max_stack.max(self.stack);
    }
    fn word(&mut self, n: u16) {
        self.bytes.extend(n.to_le_bytes());
    }
    fn point(&self, row: i32, col: i32, abs_row: bool, abs_col: bool) -> Result<(u16, u16)> {
        let row = if abs_row { row } else { self.context.row + row };
        let col = if abs_col {
            col
        } else {
            self.context.column + col
        };
        if !(1..=65536).contains(&row) || !(1..=256).contains(&col) {
            return Err("xls 数式参照は65536行・256列以内で指定してください".into());
        }
        Ok((
            (row - 1) as u16,
            (col - 1) as u16 | if abs_col { 0 } else { 0x4000 } | if abs_row { 0 } else { 0x8000 },
        ))
    }
    fn link(&mut self, sheet: u32) -> Result<()> {
        let index = link_index(self.links, sheet)?;
        self.word(index);
        Ok(())
    }
    // SUMIF extends its sum range from the first cell. SUMIFS instead
    // rejects mismatched dimensions, so only lower ranges of known equal size.
    fn range_size(&self, node: &Node) -> Option<(i64, i64)> {
        match node {
            Node::ReferenceKind { .. } => Some((1, 1)),
            Node::RangeKind {
                row1, column1, absolute_row1, absolute_column1,
                row2, column2, absolute_row2, absolute_column2, ..
            } => {
                let span = |a: i32, b: i32, abs_a: bool, abs_b: bool, origin: i32| {
                    let pos = |v: i32, abs| i64::from(v) + if abs { 0 } else { i64::from(origin) };
                    (pos(b, abs_b) - pos(a, abs_a)).abs() + 1
                };
                Some((
                    span(*row1, *row2, *absolute_row1, *absolute_row2, self.context.row),
                    span(*column1, *column2, *absolute_column1, *absolute_column2, self.context.column),
                ))
            }
            _ => None,
        }
    }

    fn node(&mut self, n: &Node, ref_class: bool, depth: usize) -> Result<()> {
        // BIFF class A keeps every row of a SUMPRODUCT operand through
        // comparisons and arithmetic. Class V would implicitly intersect it.
        let class = if ref_class { 0 } else if self.array_context { 0x40 } else { 0x20 };
        match n {
            Node::QualifiedDefinedNameKind { sheet_index, .. } if *sheet_index == u32::MAX => {
                // A global name may exist, but PtgName would discard the
                // missing worksheet qualifier and turn #REF! into a value.
                return Err("存在しないシートで修飾された名前は XLS に保存できません".into());
            }
            Node::DefinedNameKind((name, scope, _))
            | Node::QualifiedDefinedNameKind { name, scope, .. } => {
                let index = self
                    .names
                    .iter()
                    .position(|definition| {
                        definition.name.to_lowercase() == name.to_lowercase()
                            && definition.scope.map(|index| index as u32) == *scope
                    })
                    .ok_or("xls 数式の名前定義がありません")?;
                self.bytes.push(0x23 + class);
                self.bytes.extend(((index + 1) as u32).to_le_bytes());
                self.push();
            }
            Node::NumberKind(v) if v.is_finite() => {
                if *v >= 0. && *v <= 65535. && v.fract() == 0. {
                    self.bytes.push(0x1e);
                    self.word(*v as u16);
                } else {
                    self.bytes.push(0x1f);
                    self.bytes.extend(v.to_le_bytes());
                }
                self.push();
            }
            Node::BooleanKind(v) => {
                self.bytes.extend([0x1d, u8::from(*v)]);
                self.push();
            }
            Node::StringKind(s) => {
                let units = s.replace("\"\"", "\"").encode_utf16().collect::<Vec<_>>();
                if units.len() > 255 {
                    return Err("xls 数式内の文字列はUTF-16で255文字以内です".into());
                }
                self.bytes.extend([0x17, units.len() as u8, 1]);
                for u in units {
                    self.word(u);
                }
                self.push();
            }
            Node::ErrorKind(e) => {
                self.bytes.extend([
                    0x1c,
                    super::legacy::error_code(&e.to_string())
                        .ok_or("xls に保存できない数式エラーです")?,
                ]);
                self.push();
            }
            Node::EmptyArgKind => {
                self.bytes.push(0x16);
                self.push();
            }
            Node::ReferenceKind {
                sheet_name,
                sheet_index,
                row,
                column,
                absolute_row,
                absolute_column,
            } => {
                let (r, c) = self.point(*row, *column, *absolute_row, *absolute_column)?;
                let link = sheet_name
                    .as_ref()
                    .map(|_| *sheet_index)
                    .or(self.name_sheet);
                self.bytes
                    .push(if link.is_some() { 0x3a } else { 0x24 } + class);
                if let Some(link) = link {
                    self.link(link)?;
                }
                self.word(r);
                self.word(c);
                self.actual_extra += 2;
                self.push();
            }
            Node::RangeKind {
                sheet_name,
                sheet_index,
                row1,
                column1,
                absolute_row1,
                absolute_column1,
                row2,
                column2,
                absolute_row2,
                absolute_column2,
            } => {
                let (r1, c1) = self.point(*row1, *column1, *absolute_row1, *absolute_column1)?;
                // IronCalc represents whole axes using XLSX bounds.
                // BIFF8 stores those axes at the legacy sheet limits.
                let row2 = if *absolute_row1 && *absolute_row2 && *row1 == 1 && *row2 == 1_048_576 {
                    65_536
                } else {
                    *row2
                };
                let column2 = if *absolute_column1
                    && *absolute_column2
                    && *column1 == 1
                    && *column2 == 16_384
                {
                    256
                } else {
                    *column2
                };
                let (r2, c2) = self.point(row2, column2, *absolute_row2, *absolute_column2)?;
                let link = sheet_name
                    .as_ref()
                    .map(|_| *sheet_index)
                    .or(self.name_sheet);
                self.bytes
                    .push(if link.is_some() { 0x3b } else { 0x25 } + class);
                if let Some(link) = link {
                    self.link(link)?;
                }
                self.word(r1);
                self.word(r2);
                self.word(c1);
                self.word(c2);
                self.actual_extra += 4;
                self.push();
            }
            Node::OpSumKind { kind, left, right } => {
                self.binary(left, right, if *kind == OpSum::Add { 3 } else { 4 }, depth)?
            }
            Node::OpProductKind { kind, left, right } => self.binary(
                left,
                right,
                if *kind == OpProduct::Times { 5 } else { 6 },
                depth,
            )?,
            Node::OpPowerKind { left, right } => self.binary(left, right, 7, depth)?,
            Node::OpConcatenateKind { left, right } => self.binary(left, right, 8, depth)?,
            Node::CompareKind { kind, left, right } => self.binary(
                left,
                right,
                match kind {
                    OpCompare::LessThan => 9,
                    OpCompare::LessOrEqualThan => 10,
                    OpCompare::Equal => 11,
                    OpCompare::GreaterOrEqualThan => 12,
                    OpCompare::GreaterThan => 13,
                    OpCompare::NonEqual => 14,
                },
                depth,
            )?,
            Node::UnaryKind { kind, right } => {
                self.node(right, false, depth)?;
                self.bytes
                    .extend([if *kind == OpUnary::Minus { 0x13 } else { 0x14 }, 0x15]);
            }
            Node::FunctionKind { kind, args } => {
                if depth >= 8 {
                    return Err("xls 数式の関数は8階層以内です".into());
                }
                // Use the normal token writer for branch offsets, relative
                // references and BIFF stack limits. Keep the original AST intact.
                let legacy = match (kind, args.as_slice()) {
                    (Function::Countifs, [range, criterion]) => Some(Node::FunctionKind {
                        kind: Function::Countif,
                        args: vec![range.clone(), criterion.clone()],
                    }),
                    (Function::Sumifs, [sum, range, criterion]) => {
                        let size = self.range_size(sum);
                        if size.is_none() || size != self.range_size(range) {
                            return Err("xls SUMIFS の合計範囲と条件範囲は同じ大きさのセル範囲で指定してください".into());
                        }
                        Some(Node::FunctionKind {
                            kind: Function::Sumif,
                            args: vec![range.clone(), criterion.clone(), sum.clone()],
                        })
                    }
                    (Function::Ifs, pairs) if !pairs.is_empty() && pairs.len() % 2 == 0 => {
                        if pairs.len() / 2 + depth > 8 {
                            return Err("xls IFS の変換後の関数は8階層以内です".into());
                        }
                        let mut tail = Node::FunctionKind { kind: Function::Na, args: vec![] };
                        for pair in pairs.chunks_exact(2).rev() {
                            tail = Node::FunctionKind {
                                kind: Function::If,
                                args: vec![pair[0].clone(), pair[1].clone(), tail],
                            };
                        }
                        Some(tail)
                    }
                    _ => None,
                };
                if let Some(expression) = legacy {
                    return self.node(&expression, ref_class, depth);
                }
                let name = kind.to_xlsx_string();
                if matches!(name.as_str(), "RAND" | "NOW" | "TODAY") {
                    self.volatile_calls += 1;
                }
                if matches!(name.as_str(), "_xlfn.IFNA" | "IFERROR") {
                    let [value, fallback] = args.as_slice() else {
                        return Err(format!("xls {name} の引数個数が範囲外です"));
                    };
                    // BIFF8 IF(ISERROR(value), fallback, value) evaluates a
                    // successful expression twice. Don't duplicate volatile calls.
                    let before = self.volatile_calls;
                    self.node(value, false, depth + 2)?;
                    if self.volatile_calls != before {
                        return Err(format!("xls {name} の第1引数に乱数・現在日時の関数があります"));
                    }
                    let predicate = if name == "IFERROR" { 3 } else { 2 }; // ISERROR or ISNA
                    self.bytes.extend([0x41, predicate, 0]);
                    self.if_branches(fallback, Some(value), depth + 1, class)?;
                    self.stack -= 2;
                    return Ok(());
                }
                let f = functions::lookup(&name)
                    .ok_or_else(|| format!("xls 数式関数 {name} の書込みは対応中です"))?;
                let empty_aggregate = args.is_empty()
                    && matches!(name.as_str(), "SUM" | "COUNT" | "COUNTA" | "MIN" | "MAX");
                let argc = if empty_aggregate { 1 } else { args.len() };
                if !(f.min..=f.max).contains(&argc) {
                    return Err(format!("xls 数式関数 {name} の引数個数が範囲外です"));
                }
                if matches!(
                    name.as_str(),
                    "ROW" | "COLUMN" | "OFFSET" | "COUNTIF" | "SUMIF"
                ) && args
                    .first()
                    .is_some_and(|arg| !reference(arg) && !matches!(arg, Node::ErrorKind(_)))
                {
                    return Err(format!("xls 関数 {name} の先頭引数にはセル参照が必要です"));
                }
                if name == "IF" {
                    self.if_expression(args, depth + 1, class)?;
                } else {
                    if empty_aggregate {
                        self.bytes.push(0x16);
                        self.push();
                    }
                    for (i, arg) in args.iter().enumerate() {
                        let allows_ref = (f.reference_arguments & (1i32 << i.min(30))) != 0;
                        let parent_array = self.array_context;
                        self.array_context = *kind == Function::Sumproduct || (parent_array && !allows_ref);
                        self.node(arg, allows_ref && reference(arg), depth + 1)?;
                        self.array_context = parent_array;
                    }
                    self.bytes.push(if f.fixed { 0x21 } else { 0x22 } + class);
                    if !f.fixed {
                        self.bytes.push(argc as u8);
                    }
                    self.word(f.id);
                }
                self.stack = self
                    .stack
                    .checked_sub(argc)
                    .ok_or("数式スタックが不正です")?;
                self.push();
            }
            _ => return Err("この数式形式は xls 書込みに対応中です".into()),
        }
        Ok(())
    }
    fn binary(&mut self, left: &Node, right: &Node, op: u8, depth: usize) -> Result<()> {
        self.node(left, false, depth)?;
        self.node(right, false, depth)?;
        self.bytes.extend([op, 0x15]);
        self.stack -= 1;
        Ok(())
    }
    fn if_expression(&mut self, args: &[Node], depth: usize, class: u8) -> Result<()> {
        self.node(&args[0], false, depth)?;
        self.if_branches(&args[1], args.get(2), depth, class)
    }
    fn if_branches(
        &mut self,
        when_true: &Node,
        when_false: Option<&Node>,
        depth: usize,
        class: u8,
    ) -> Result<()> {
        let branch = self.bytes.len();
        self.bytes.extend([0x19, 2, 0, 0]);
        self.node(when_true, false, depth)?;
        let goto_true = self.bytes.len();
        self.bytes.extend([0x19, 8, 0, 0]);
        let start_else = self.bytes.len();
        let goto_false = if let Some(when_false) = when_false {
            self.node(when_false, false, depth)?;
            let at = self.bytes.len();
            self.bytes.extend([0x19, 8, 0, 0]);
            Some(at)
        } else {
            None
        };
        self.bytes
            .extend([0x22 + class, 2 + u8::from(when_false.is_some()), 1, 0]);
        let end = self.bytes.len();
        for (at, offset) in [
            (branch, start_else - branch - 4),
            (goto_true, end - goto_true - 5),
        ]
        .into_iter()
        .chain(goto_false.map(|at| (at, end - at - 5)))
        {
            self.bytes[at + 2..at + 4].copy_from_slice(
                &u16::try_from(offset)
                    .map_err(|_| "xls IF 分岐が長すぎます")?
                    .to_le_bytes(),
            );
        }
        Ok(())
    }
}
/// Emit FORMULA, followed by STRING/CONTINUE only when required by FormulaValue.
pub(super) fn write(
    cell: &Cell,
    tokens: &[u8],
    mut header: Vec<u8>,
    out: &mut Vec<u8>,
) -> Result<()> {
    let mut special = [0u8; 8];
    special[6..8].copy_from_slice(&[255, 255]);
    let text = match cell.value_type {
        1 => {
            header.extend(
                cell.value
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or("xls 数式の数値結果が不正です")?
                    .to_le_bytes(),
            );
            None
        }
        2 => {
            special[0] = if cell.value.is_empty() { 3 } else { 0 };
            header.extend(special);
            (!cell.value.is_empty()).then_some(cell.value.as_str())
        }
        4 => {
            special[0] = 1;
            special[2] = u8::from(cell.value.eq_ignore_ascii_case("TRUE"));
            header.extend(special);
            None
        }
        16 => {
            special[0] = 2;
            special[2] = super::legacy::error_code(&cell.value)
                .ok_or("xls に保存できない数式の計算エラーです")?;
            header.extend(special);
            None
        }
        _ => return Err("xls 数式の計算結果がありません".into()),
    };
    let flags = 1u16
        | if matches!(cell.style.horizontal.as_str(), "fill" | "centerContinuous") {
            4
        } else {
            0
        };
    header.extend(flags.to_le_bytes());
    header.extend(0u32.to_le_bytes());
    header.extend((tokens.len() as u16).to_le_bytes());
    header.extend(tokens);
    super::legacy::record(6, &header, out);
    if let Some(text) = text {
        super::xls_strings::formula_result(text, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod array_token_tests {
    use super::*;

    #[test]
    fn sumproduct_arrays_are_scoped_to_the_operands() {
        let mut compiler = Compiler::new(&[Sheet::new("Sales")]);
        let bytes = compiler.compile("=SUMPRODUCT(A2:A4,B2:B4)+C1", "Sales", 1, 4).unwrap();
        assert_eq!(bytes[0], 0x65); // PtgAreaA
        assert_eq!(bytes[9], 0x65);
        assert_eq!(&bytes[18..22], &[0x42, 2, 228, 0]); // PtgFuncVarV
        assert_eq!(bytes[22], 0x44); // sibling PtgRefV
        let bytes = compiler.compile("=SUMPRODUCT((A2:A4=C1)*B2:B4)", "Sales", 1, 4).unwrap();
        assert_eq!(bytes[0], 0x65);
        assert_eq!(bytes[9], 0x64);
        assert_eq!(&bytes[14..17], &[11, 0x15, 0x65]);
    }
}
