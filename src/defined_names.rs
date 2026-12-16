//! Transactional editing of workbook and worksheet-local defined names.
use crate::{
    Result,
    formats::{self, Element, Node as XmlNode},
    model::*,
};
use ironcalc_base::expressions::{
    lexer::{Lexer, LexerMode},
    parser::{Node, new_parser_english, stringify::to_english_string},
    token::{Error, TokenType},
    types::CellReferenceRC,
};
const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    pub scope: Option<usize>,
}
#[derive(Debug, Clone)]
pub struct Entry {
    pub key: Key,
    pub formula: Option<String>,
    pub hidden: bool,
}
fn same(a: &Key, b: &Key) -> bool {
    a.scope == b.scope && a.name.to_lowercase() == b.name.to_lowercase()
}
fn formula_body(formula: &str) -> &str {
    let formula = formula.trim();
    formula.strip_prefix('=').unwrap_or(formula).trim()
}
fn same_formula(a: Option<&str>, b: Option<&str>) -> bool {
    a.map(formula_body) == b.map(formula_body)
}
pub(crate) fn replace_formula_text(node: &mut Element, value: String) -> Result<()> {
    if node.elements().next().is_some() {
        return Err("数式内の未知要素を保持するため操作を中止しました".into());
    }
    node.children
        .retain(|child| !matches!(child, XmlNode::Text(_)));
    node.children.push(XmlNode::Text(value));
    Ok(())
}
fn sheets(doc: &Document) -> Result<&[Sheet]> {
    match &doc.content {
        Content::Sheets(s) => Ok(s),
        _ => Err("表計算ではありません".into()),
    }
}
fn key(node: &Element) -> Result<Key> {
    Ok(Key {
        name: node
            .attr("name")
            .ok_or("名前定義の名前がありません")?
            .into(),
        scope: node
            .attr("localSheetId")
            .map(|s| {
                s.trim()
                    .parse()
                    .map_err(|_| "名前の適用範囲が不正です".to_owned())
            })
            .transpose()?,
    })
}
pub fn list(doc: &Document) -> Result<Vec<Entry>> {
    let count = sheets(doc)?.len();
    let entries = if let Some(package) = &doc.package {
        let book = package.get("xl/workbook.xml")?;
        book.child_ns("definedNames", NS)
            .into_iter()
            .flat_map(Element::elements)
            .filter(|node| node.namespace_uri() == Some(NS) && node.local() == "definedName")
            .map(|node| {
                Ok(Entry {
                    key: key(node)?,
                    formula: Some(node.text()),
                    hidden: matches!(node.attr("hidden").map(str::trim), Some("1" | "true")),
                })
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        doc.xls_defined_names
            .iter()
            .map(|name| Entry {
                key: Key {
                    name: name.name.clone(),
                    scope: name.scope,
                },
                formula: name.formula.clone(),
                hidden: name.hidden,
            })
            .collect()
    };
    let mut seen = std::collections::BTreeSet::new();
    for entry in &entries {
        if entry.key.scope.is_some_and(|scope| scope >= count)
            || !seen.insert((entry.key.name.to_lowercase(), entry.key.scope))
        {
            return Err("名前定義の適用範囲または重複を確認してください".into());
        }
    }
    Ok(entries
        .into_iter()
        .filter(|entry| !entry.key.name.to_ascii_lowercase().starts_with("_xlnm."))
        .collect())
}
pub(crate) fn definitions(entries: &[Entry]) -> Vec<(String, Option<u32>, String)> {
    entries
        .iter()
        .filter_map(|entry| {
            Some((
                entry.key.name.clone(),
                entry.key.scope.map(|s| s as u32),
                entry.formula.as_ref()?.clone(),
            ))
        })
        .collect()
}
fn plain_name(node: &Node) -> Option<&str> {
    match node {
        Node::NamedVariableKind { name, .. } | Node::DefinedNameKind((name, ..)) => {
            Some(name.trim_start_matches("_xlpm."))
        }
        _ => None,
    }
}

// Rewrite references resolved against the OLD definition set. Bound LET and
// LAMBDA variables are separate from worksheet/workbook names.
fn walk(
    node: &mut Node,
    context: usize,
    entries: &[Entry],
    target: Option<(&Key, Option<&str>)>,
    bound: &mut Vec<String>,
    refs: &mut Vec<Key>,
) {
    let resolved = match node {
        Node::DefinedNameKind((name, scope, _)) if !bound.contains(&name.to_lowercase()) => {
            Some(Key {
                name: name.clone(),
                scope: scope.map(|s| s as usize),
            })
        }
        Node::QualifiedDefinedNameKind {
            workbook,
            sheet_index,
            name,
            scope,
            ..
        } if *workbook || *sheet_index != u32::MAX => Some(Key {
            name: name.clone(),
            scope: scope.map(|s| s as usize),
        }),
        Node::NamedFunctionKind { name, id: None, .. } if !bound.contains(&name.to_lowercase()) => {
            entries
                .iter()
                .find(|entry| {
                    entry.key.scope == Some(context)
                        && entry.key.name.to_lowercase() == name.to_lowercase()
                })
                .or_else(|| {
                    entries.iter().find(|entry| {
                        entry.key.scope.is_none()
                            && entry.key.name.to_lowercase() == name.to_lowercase()
                    })
                })
                .map(|entry| entry.key.clone())
        }
        _ => None,
    };
    if let Some(mut reference) = resolved {
        if let Some((old, replacement)) = target
            && same(&reference, old)
        {
            let Some(replacement) = replacement else {
                *node = Node::ErrorKind(Error::NAME);
                return;
            };
            match node {
                Node::DefinedNameKind((name, ..))
                | Node::QualifiedDefinedNameKind { name, .. }
                | Node::NamedFunctionKind { name, .. } => *name = replacement.into(),
                _ => unreachable!(),
            }
            reference.name = replacement.into();
        }
        refs.push(reference);
    }
    match node {
        Node::FunctionKind { kind, args }
            if kind.to_xlsx_string() == "_xlfn.LET" || kind.to_xlsx_string() == "LET" =>
        {
            let saved = bound.len();
            if let Some((body, bindings)) = args.split_last_mut() {
                for pair in bindings.chunks_mut(2) {
                    if pair.len() == 2 {
                        walk(&mut pair[1], context, entries, target, bound, refs);
                        if let Some(name) = plain_name(&pair[0]) {
                            bound.push(name.to_lowercase());
                        }
                    }
                }
                walk(body, context, entries, target, bound, refs);
            }
            bound.truncate(saved);
        }
        Node::LambdaDefKind { parameters, body } => {
            let saved = bound.len();
            bound.extend(
                parameters
                    .iter()
                    .map(|p| p.name().trim_start_matches("_xlpm.").to_lowercase()),
            );
            walk(body, context, entries, target, bound, refs);
            bound.truncate(saved);
        }
        Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpRangeKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            walk(left, context, entries, target, bound, refs);
            walk(right, context, entries, target, bound, refs);
        }
        Node::UnaryKind { right, .. } => walk(right, context, entries, target, bound, refs),
        Node::ImplicitIntersection { child, .. } | Node::SpillRangeOperator { child } => {
            walk(child, context, entries, target, bound, refs)
        }
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            for arg in args {
                walk(arg, context, entries, target, bound, refs);
            }
        }
        Node::LambdaCallKind { lambda, args } => {
            walk(lambda, context, entries, target, bound, refs);
            for arg in args {
                walk(arg, context, entries, target, bound, refs);
            }
        }
        _ => {}
    }
}
fn mentions(formula: &str, name: &str) -> bool {
    let mut lexer = Lexer::new(
        formula,
        LexerMode::A1,
        ironcalc_base::locale::get_locale("en").unwrap(),
        ironcalc_base::language::get_language("en").unwrap(),
    );
    loop {
        match lexer.next_token() {
            TokenType::EOF => return false,
            TokenType::Ident(candidate)
            | TokenType::QualifiedName {
                name: candidate, ..
            } if candidate.to_lowercase() == name.to_lowercase() => return true,
            TokenType::Illegal(_) => return formula.to_lowercase().contains(&name.to_lowercase()),
            _ => {}
        }
    }
}
fn unsupported_reference(node: &Element, name: &str) -> bool {
    (matches!(
        node.local(),
        "f" | "formula" | "formula1" | "formula2" | "calculatedColumnFormula" | "totalsRowFormula"
    ) && mentions(&node.text(), name))
        || (node.local() == "worksheetSource"
            && node
                .attr("name")
                .is_some_and(|value| value.to_lowercase() == name.to_lowercase()))
        || (node.local() == "Relationship"
            && node.attr("TargetMode").map(str::trim) != Some("External")
            && node.attr("Target").is_some_and(|value| value.contains('#')))
        || node
            .elements()
            .any(|child| unsupported_reference(child, name))
}

fn source_name_key<'a>(entries: &'a [Entry], name: &str, scope: Option<usize>) -> Option<&'a Key> {
    let matches = |entry: &&Entry| entry.key.name.to_lowercase() == name.to_lowercase();
    entries
        .iter()
        .filter(matches)
        .find(|entry| scope.is_some() && entry.key.scope == scope)
        .or_else(|| {
            entries
                .iter()
                .filter(matches)
                .find(|entry| entry.key.scope.is_none())
        })
        .map(|entry| &entry.key)
}
#[allow(clippy::too_many_arguments)]
fn rewrite(
    formula: &str,
    context: CellReferenceRC,
    entries: &[Entry],
    next: &[Entry],
    target: &Key,
    replacement: Option<&str>,
    sheet_names: &[String],
    aliases: &[String],
) -> Result<String> {
    let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
    if body.is_empty() || !mentions(body, &target.name) {
        return Ok(formula.into());
    }
    let mut parser = new_parser_english(
        sheet_names.to_vec(),
        definitions(entries),
        Default::default(),
    );
    parser.set_workbook_aliases(aliases);
    let mut node = parser.parse(body, &context);
    if matches!(node, Node::ParseErrorKind { .. }) {
        return Err("名前を参照する未対応の数式があるため改名・削除できません".into());
    }
    let original = node.clone();
    let index = sheet_names
        .iter()
        .position(|name| name == &context.sheet)
        .ok_or("参照元シートがありません")?;
    let mut expected = Vec::new();
    walk(
        &mut node,
        index,
        entries,
        Some((target, replacement)),
        &mut Vec::new(),
        &mut expected,
    );
    if node == original {
        return Ok(formula.into());
    }
    let rewritten = to_english_string(&node, &context);
    let mut parser =
        new_parser_english(sheet_names.to_vec(), definitions(next), Default::default());
    parser.set_workbook_aliases(aliases);
    let rewritten = formats::xlsx::xlsx_formula_text(&rewritten, &mut parser, &context);
    let mut reparsed = parser.parse(&rewritten, &context);
    let mut actual = Vec::new();
    walk(
        &mut reparsed,
        index,
        next,
        None,
        &mut Vec::new(),
        &mut actual,
    );
    if expected.len() != actual.len() || expected.iter().zip(&actual).any(|(a, b)| !same(a, b)) {
        return Err("同名の定義に参照が切り替わるため、この改名・削除は適用できません".into());
    }
    Ok(if formula.trim_start().starts_with('=') {
        format!("={rewritten}")
    } else {
        rewritten.into_owned()
    })
}
#[allow(clippy::too_many_arguments)]
fn xml_formulas(
    root: &mut Element,
    sheet: &str,
    row: u32,
    column: u32,
    entries: &[Entry],
    next: &[Entry],
    target: &Key,
    replacement: Option<&str>,
    names: &[String],
    aliases: &[String],
) -> Result<()> {
    let (mut row, mut column) = (row, column);
    if root.local() == "c"
        && let Some((r, c)) = root.attr("r").and_then(parse_address)
    {
        row = r;
        column = c;
    }
    if let Some(area) = root
        .attr("sqref")
        .and_then(|v| v.split_whitespace().next())
        .and_then(range)
    {
        row = area.0;
        column = area.1;
    }
    if matches!(root.local(), "f" | "formula" | "formula1" | "formula2")
        && mentions(&root.text(), &target.name)
    {
        if root.namespace_uri() != Some(NS) || root.elements().next().is_some() {
            return Err("未知の拡張数式を参照する名前の改名・削除は対応中です".into());
        }
        let old = root.text();
        let value = rewrite(
            &old,
            CellReferenceRC {
                sheet: sheet.into(),
                row: row as i32,
                column: column as i32,
            },
            entries,
            next,
            target,
            replacement,
            names,
            aliases,
        )?;
        if value != old {
            replace_formula_text(root, value)?;
        }
    }
    if root.local() == "hyperlink"
        && root
            .attr("location")
            .is_some_and(|v| mentions(v, &target.name))
    {
        return Err("内部リンクから参照される名前の改名・削除は対応中です".into());
    }
    for child in root.elements_mut() {
        xml_formulas(
            child,
            sheet,
            row,
            column,
            entries,
            next,
            target,
            replacement,
            names,
            aliases,
        )?;
    }
    Ok(())
}

/// Create, edit or rename a name. Existing scopes are immutable, as in Excel.
#[allow(clippy::too_many_arguments)]
fn chart_formulas(
    root: &mut Element,
    context: &str,
    entries: &[Entry],
    next: &[Entry],
    target: &Key,
    replacement: Option<&str>,
    sheets: &[String],
    aliases: &[String],
) -> Result<()> {
    if root.local() == "f" && mentions(&root.text(), &target.name) {
        if !matches!(
            root.namespace_uri(),
            Some(crate::chart_names::C | crate::chart_names::C15)
        ) {
            return Err("未知のグラフ数式の名前参照を保持するため操作を中止しました".into());
        }
        let old = root.text();
        let workbook_reference =
            crate::chart_names::candidate(&old).is_some_and(|(qualifier, name)| {
                qualifier.as_ref().is_some_and(|q| {
                    q == "[0]"
                        || (crate::chart_names::workbook_qualifier(q, aliases)
                            && !sheets.iter().any(|name| sheet_names_match(name, q)))
                }) && name.to_lowercase() == target.name.to_lowercase()
            });
        let value = if workbook_reference {
            if target.scope.is_some() {
                old.clone()
            } else if let Some(name) = replacement {
                format!(
                    "{}{name}",
                    &old[..=old.rfind('!').ok_or("グラフの名前参照が不正です")?]
                )
            } else {
                "#NAME?".into()
            }
        } else {
            rewrite(
                &old,
                CellReferenceRC {
                    sheet: context.into(),
                    row: 1,
                    column: 1,
                },
                entries,
                next,
                target,
                replacement,
                sheets,
                aliases,
            )?
        };
        if value != old {
            replace_formula_text(root, value)?;
        }
    }
    for child in root.elements_mut() {
        chart_formulas(
            child,
            context,
            entries,
            next,
            target,
            replacement,
            sheets,
            aliases,
        )?;
    }
    Ok(())
}

pub fn apply(doc: &mut Document, original: Option<&Key>, entry: Entry) -> Result<bool> {
    edit(doc, original, Some(entry))
}
/// Resolve the width from live cells, but keep a dynamic operand for the
/// hidden column names so changing the number of rows needs no chart edit.
pub(crate) fn chart_rectangle(
    doc: &mut Document,
    owner: usize,
    input: &str,
) -> Result<(String, PrintArea)> {
    let input = crate::chart_names::body(input);
    let sheet = sheets(doc)?.get(owner).ok_or("参照元シートがありません")?;
    if let Some(((row, col), _)) = formats::xlsx::spill_anchor(input, &sheet.name) {
        let key = address(row, col);
        let area = sheet.spill_ranges.get(&key).copied()
            .filter(|_| sheet.cells.get(&key).is_some_and(|c|
                c.input.starts_with('=') && c.display != "#SPILL!"))
            .ok_or_else(|| format!("{key} の展開結果がありません。数式と展開先を確認してください"))?;
        return Ok((formats::xlsx::spill_formula(&sheet.name, row, col), area));
    }
    if crate::chart_names::candidate(input).is_none() {
        return Err("範囲を返す名前か同じシートの展開元（例 G2#）を指定してください".into());
    }
    let bindings = doc.chart_input_bindings(owner, &[input.into()]);
    match bindings.get(input) {
        Some(crate::chart_names::Value::Range { area, .. }) => Ok((input.into(), *area)),
        Some(crate::chart_names::Value::Error(error)) =>
            Err(format!("名前の参照を確認してください: {error}")),
        _ => Err("セル範囲を返す名前を指定してください".into()),
    }
}

/// Create worksheet-local, hidden INDEX names for every column of a named
/// rectangle. Chart formulas can refer to these names without embedding a
/// function in c:f. Installation is atomic, including materialization failures.
/// The caller commits chart changes and this staged document in one undo step.
pub fn project_chart_columns(doc: &mut Document, owner: usize, input: &str) -> Result<Vec<String>> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let owner_name = sheets(doc)?
        .get(owner)
        .ok_or("参照元シートがありません")?
        .name
        .clone();
    let mut staged = doc.clone();
    let (input, area) = chart_rectangle(&mut staged, owner, input)?;
    let columns = area.3 - area.1 + 1;
    if columns < 2 {
        return Err("項目列と値列を含む二次元の範囲を指定してください".into());
    }
    let entries = list(&staged)?;
    let mut taken = std::collections::BTreeMap::<String, Vec<&Entry>>::new();
    for entry in &entries {
        taken
            .entry(entry.key.name.to_lowercase())
            .or_default()
            .push(entry);
    }
    let formula = |column| format!("INDEX({input},0,{column})");
    let mut sequence = 0usize;
    let names: Vec<String> = loop {
        let prefix = format!("_wxele_chart_{sequence}");
        let names: Vec<String> = (1..=columns)
            .map(|column| format!("{prefix}_{column}"))
            .collect();
        // Reuse only exact hidden definitions in this worksheet. A visible
        // name, a different formula or any other scope keeps its own identity.
        if names.iter().enumerate().all(|(index, name)| {
            taken.get(name).is_none_or(|entries| {
                entries.iter().all(|entry| {
                    entry.hidden
                        && entry.key.scope == Some(owner)
                        && same_formula(entry.formula.as_deref(), Some(&formula(index + 1)))
                })
            })
        }) {
            break names;
        }
        sequence += 1;
    };
    let missing: Vec<_> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| !taken.contains_key(*name))
        .collect();
    let references = names
        .iter()
        .map(|name| format!("'{}'!{name}", owner_name.replace('\'', "''")))
        .collect();
    let Some(&(first_index, first_name)) = missing.first() else {
        // Query-time calculation happened on a clone; an exact reuse must not
        // dirty the document, replace its package or refresh its cached values.
        return Ok(references);
    };
    // The normal editor performs protection and formula validation and creates
    // definedNames in schema order. The remaining entries share the validated
    // operand and differ only in their positive, in-range column number.
    apply(
        &mut staged,
        None,
        Entry {
            key: Key {
                name: first_name.clone(),
                scope: Some(owner),
            },
            formula: Some(formula(first_index + 1)),
            hidden: true,
        },
    )?;
    let mut package = staged
        .package
        .as_deref()
        .ok_or("名前定義の保存先がありません")?
        .clone();
    let mut book = package.get("xl/workbook.xml")?;
    let definitions = book
        .child_ns_mut("definedNames", NS)
        .ok_or("名前定義の保存先がありません")?;
    for &(index, name) in missing.iter().skip(1) {
        let mut node = definitions
            .new_child("definedName")
            .with("name", name)
            .with("localSheetId", &owner.to_string())
            .with("hidden", "1");
        node.children
            .push(XmlNode::Text(format!("INDEX({input},0,{})", index + 1)));
        definitions.push(node);
    }
    package.put("xl/workbook.xml", &book);
    staged = formats::reload_sheet_edit(&staged, package)?;
    staged.dirty = true;
    *doc = staged;
    Ok(references)
}

pub fn remove(doc: &mut Document, key: &Key) -> Result<bool> {
    edit(doc, Some(key), None)
}
fn edit(doc: &mut Document, original: Option<&Key>, mut entry: Option<Entry>) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let sheet_names: Vec<_> = sheets(doc)?.iter().map(|s| s.name.clone()).collect();
    let entries = list(doc)?;
    let old = original
        .map(|key| {
            entries
                .iter()
                .find(|entry| same(&entry.key, key))
                .ok_or("選択した名前がありません。選択し直してください")
        })
        .transpose()?;
    let aliases = [
        doc.title.clone(),
        doc.path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    ];
    let mut next_entries = entries.clone();
    if let Some(old) = old {
        next_entries.retain(|entry| !same(&entry.key, &old.key));
    }
    if let Some(entry) = &mut entry {
        if !ironcalc_base::expressions::utils::is_valid_identifier(&entry.key.name)
            || entry.key.name.encode_utf16().count() > 255
            || entry.key.scope.is_some_and(|s| s >= sheet_names.len())
            || entry.key.name.to_ascii_lowercase().starts_with("_xlnm.")
        {
            return Err("名前または適用範囲が不正です".into());
        }
        if old.is_some_and(|old| old.key.scope != entry.key.scope) {
            return Err("既存の名前の適用範囲は変更できません".into());
        }
        if next_entries
            .iter()
            .any(|candidate| same(&candidate.key, &entry.key))
        {
            return Err("同じ適用範囲に同名の定義があります".into());
        }
        let formula = entry
            .formula
            .as_ref()
            .filter(|f| !f.trim().is_empty())
            .ok_or("参照範囲または計算式を入力してください")?;
        next_entries.push(entry.clone());
        if old.is_none_or(|old| !same_formula(old.formula.as_deref(), entry.formula.as_deref())) {
            let mut parser = new_parser_english(
                sheet_names.clone(),
                definitions(&next_entries),
                Default::default(),
            );
            parser.set_workbook_aliases(&aliases);
            let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
            let context = CellReferenceRC {
                sheet: sheet_names[entry.key.scope.unwrap_or(0)].clone(),
                row: 1,
                column: 1,
            };
            let ast = parser.parse(body, &context);
            if !ironcalc_base::expressions::utils::is_absolute_name_expression(&ast) {
                return Err("絶対参照の範囲、定数、または対応する計算式を指定してください".into());
            }
            entry.formula =
                Some(formats::xlsx::xlsx_formula_text(body, &mut parser, &context).into_owned());
        }
        if old.is_some_and(|old| {
            old.key.name == entry.key.name
                && same_formula(old.formula.as_deref(), entry.formula.as_deref())
                && old.hidden == entry.hidden
        }) {
            return Ok(false);
        }
    }
    let mut staged = formats::materialize_sheet_edit(doc)?;
    let mut package = staged.package.as_deref().unwrap().clone();
    let mut book = package.get("xl/workbook.xml")?;
    let area_is_valid = |doc: &Document, sheets: &[Sheet], index: usize| {
        let sheet = &sheets[index];
        formats::xlsx::print_regions_for_range(
            doc.package.as_deref(),
            index,
            sheet,
            sheets,
            &sheet.print.range,
            formats::xlsx::PrintRangeUse::Validate,
        )
        .is_ok()
    };
    let titles_are_valid = |doc: &Document, sheets: &[Sheet], index: usize| {
        formats::xlsx::print_title_settings(&sheets[index], sheets, doc.package.as_deref()).is_ok()
    };
    let print_dependencies = if entry.is_none() {
        let sheets = sheets(&staged)?;
        sheets
            .iter()
            .enumerate()
            .map(|(index, sheet)| {
                (
                    sheet_print_areas(&sheet.print.range, sheet).is_err()
                        && area_is_valid(&staged, sheets, index),
                    sheet.print.print_title_formula.is_some()
                        && titles_are_valid(&staged, sheets, index),
                )
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    if formats::xlsx::workbook_structure_locked(&book) {
        return Err("ブック構造が保護されています".into());
    }
    let replacement_key = entry.as_ref().map(|entry| entry.key.clone());
    let renaming = old.filter(|old| {
        entry
            .as_ref()
            .is_none_or(|entry| entry.key.name != old.key.name)
    });
    let mut original_pivot_sources = std::collections::BTreeMap::new();
    if let Some(old) = renaming {
        let replacement = entry.as_ref().map(|entry| entry.key.name.as_str());
        let Content::Sheets(staged_sheets) = &staged.content else {
            unreachable!()
        };
        let aliases = [
            doc.title.clone(),
            doc.path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ];
        let mut owners = std::collections::BTreeMap::<String, Vec<String>>::new();
        for sheet in staged_sheets {
            for chart in sheet
                .charts
                .iter()
                .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
            {
                if let Some(part) = &chart.source_part {
                    owners
                        .entry(part.clone())
                        .or_default()
                        .push(sheet.name.clone());
                }
            }
        }
        let mut chart_updates = Vec::new();
        original_pivot_sources = formats::pivot_cache::named_source_contexts(&staged, &package)?;
        for (part, bytes) in &package.parts {
            if let Some(context) = original_pivot_sources.get(part) {
                let mut xml = package.get(part)?;
                let source = xml
                    .child_ns_mut("cacheSource", NS)
                    .unwrap()
                    .child_ns_mut("worksheetSource", NS)
                    .unwrap();
                let name = source.attr("name").unwrap().to_owned();
                if source_name_key(&entries, &name, context.scope)
                    .is_some_and(|key| same(key, &old.key))
                {
                    let replacement = replacement.ok_or(
                        "ピボットの元データに使う名前は、元データを切り替えてから削除してください",
                    )?;
                    let expected = Key {
                        name: replacement.into(),
                        scope: old.key.scope,
                    };
                    if source_name_key(&next_entries, replacement, context.scope)
                        .is_none_or(|key| !same(key, &expected))
                    {
                        return Err(
                            "ピボット元データの名前が別の適用範囲に切り替わるため改名できません"
                                .into(),
                        );
                    }
                    source.set("name", replacement);
                }
                let mut guarded = xml.clone();
                guarded
                    .child_ns_mut("cacheSource", NS)
                    .unwrap()
                    .child_ns_mut("worksheetSource", NS)
                    .unwrap()
                    .remove_attribute("name");
                if unsupported_reference(&guarded, &old.key.name) {
                    return Err("ピボット内の未知の名前参照を保持するため操作を中止しました".into());
                }
                chart_updates.push((part.clone(), xml.bytes()));
                continue;
            }
            if let Some(contexts) = owners.get(part) {
                let original = package.get(part)?;
                let mut update = None;
                for context in contexts {
                    let mut xml = original.clone();
                    chart_formulas(
                        &mut xml,
                        context,
                        &entries,
                        &next_entries,
                        &old.key,
                        replacement,
                        &sheet_names,
                        &aliases,
                    )?;
                    formats::charts::clear_error_reference_caches(&mut xml);
                    let bytes = xml.bytes();
                    if update.as_ref().is_some_and(|previous| previous != &bytes) {
                        return Err("共有グラフの参照が異なるため、名前の変更を中止しました".into());
                    }
                    update = Some(bytes);
                }
                if let Some(bytes) = update {
                    chart_updates.push((part.clone(), bytes));
                }
                continue;
            }
            if part.starts_with("xl/")
                && (!part.starts_with("xl/worksheets/") || part.ends_with(".rels"))
                && part != "xl/workbook.xml"
                && (part.ends_with(".xml") || part.ends_with(".rels"))
                && formats::xml_for_structural_edit(&String::from_utf8_lossy(bytes))
                    .is_ok_and(|root| unsupported_reference(&root, &old.key.name))
            {
                return Err(
                    "未対応のグラフ・テーブル・内部リンク等の名前参照を保持するため操作を中止しました".into(),
                );
            }
        }
        for (part, bytes) in chart_updates {
            if let Some(edit) = staged.pivot_record_edits.get_mut(&part) {
                // Materialization writes pending edits but keeps their overlay.
                // Keep it in sync so reload/save cannot restore the old name.
                *edit = String::from_utf8(bytes.clone()).expect("XML is UTF-8");
            }
            package.parts.insert(part, bytes);
        }
        let Content::Sheets(staged_sheets) = &staged.content else {
            unreachable!()
        };
        for sheet in staged_sheets {
            if let Some(part) = &sheet.source_part {
                let mut root = package.get(part)?;
                xml_formulas(
                    &mut root,
                    &sheet.name,
                    1,
                    1,
                    &entries,
                    &next_entries,
                    &old.key,
                    replacement,
                    &sheet_names,
                    &aliases,
                )?;
                package.put(part, &root);
            }
        }
        if let Some(definitions) = book.child_ns_mut("definedNames", NS) {
            for node in definitions.elements_mut() {
                if node.namespace_uri() != Some(NS) || node.local() != "definedName" {
                    if mentions(&node.text(), &old.key.name) {
                        return Err("未知の名前参照を保持するため操作を中止しました".into());
                    }
                    continue;
                }
                let current = key(node)?;
                if same(&current, &old.key) {
                    continue;
                }
                let formula = node.text();
                let rewrite_member = |member: &str| {
                    rewrite(
                        member,
                        CellReferenceRC {
                            sheet: sheet_names[current.scope.unwrap_or(0)].clone(),
                            row: 1,
                            column: 1,
                        },
                        &entries,
                        &next_entries,
                        &old.key,
                        replacement,
                        &sheet_names,
                        &aliases,
                    )
                };
                let members = formats::xlsx::defined_areas(formula_body(&formula));
                let value = if members.len() > 1 && members.iter().all(|member| !member.is_empty())
                {
                    // Reference unions in workbook names are parsed one area at a time.
                    let rewritten = members
                        .iter()
                        .map(|member| rewrite_member(member))
                        .collect::<Result<Vec<_>>>()?;
                    if rewritten.iter().map(String::as_str).eq(members) {
                        continue;
                    }
                    let prefix = if formula.trim_start().starts_with('=') {
                        "="
                    } else {
                        ""
                    };
                    format!("{prefix}{}", rewritten.join(","))
                } else {
                    rewrite_member(&formula)?
                };
                if value != formula {
                    replace_formula_text(node, value)?;
                }
            }
        }
    }
    if let (Some(old), Some(new)) = (renaming, entry.as_mut())
        && same_formula(new.formula.as_deref(), old.formula.as_deref())
    {
        new.formula = Some(rewrite(
            new.formula.as_deref().unwrap_or_default(),
            CellReferenceRC {
                sheet: sheet_names[new.key.scope.unwrap_or(0)].clone(),
                row: 1,
                column: 1,
            },
            &entries,
            &next_entries,
            &old.key,
            Some(&new.key.name),
            &sheet_names,
            &aliases,
        )?);
    }
    if book.child_ns("definedNames", NS).is_none() {
        let index = book.children.iter().position(|node| matches!(node, XmlNode::Element(node) if node.namespace_uri() == Some(NS) && matches!(node.local(), "calcPr" | "oleSize" | "customWorkbookViews" | "pivotCaches" | "smartTagPr" | "smartTagTypes" | "webPublishing" | "fileRecoveryPr" | "webPublishObjects" | "extLst"))).unwrap_or(book.children.len());
        book.children
            .insert(index, XmlNode::Element(book.new_child("definedNames")));
    }
    let definitions_node = book.child_ns_mut("definedNames", NS).unwrap();
    let index = if let Some(old) = old {
        Some(definitions_node.children.iter().position(|node| matches!(node, XmlNode::Element(node) if node.namespace_uri() == Some(NS) && node.local() == "definedName" && key(node).is_ok_and(|key| same(&key, &old.key)))).ok_or("名前定義の保存位置がありません")?)
    } else {
        None
    };
    if let Some(entry) = entry {
        let mut node = index
            .and_then(|index| match &definitions_node.children[index] {
                XmlNode::Element(node) => Some(node.clone()),
                _ => None,
            })
            .unwrap_or_else(|| definitions_node.new_child("definedName"));
        if node.elements().next().is_some() {
            return Err("名前定義内の未知要素を保持するため操作を中止しました".into());
        }
        node.set("name", &entry.key.name);
        node.set("hidden", if entry.hidden { "1" } else { "0" });
        if let Some(scope) = entry.key.scope {
            node.set("localSheetId", &scope.to_string());
        }
        let formula = entry.formula.unwrap();
        let formula = formula
            .trim()
            .strip_prefix('=')
            .unwrap_or(formula.trim())
            .trim();
        if node.text() != formula {
            // Comments and processing instructions are opaque metadata.
            replace_formula_text(&mut node, formula.into())?;
        }
        if let Some(index) = index {
            definitions_node.children[index] = XmlNode::Element(node);
        } else {
            definitions_node.push(node);
        }
    } else if let Some(index) = index {
        definitions_node.children.remove(index);
    }
    package.put("xl/workbook.xml", &book);
    staged = formats::reload_sheet_edit(&staged, package)?;
    if !print_dependencies.is_empty() {
        let sheets = sheets(&staged)?;
        for (index, (used_for_area, used_for_titles)) in print_dependencies.into_iter().enumerate()
        {
            if used_for_area && !area_is_valid(&staged, sheets, index) {
                return Err(format!(
                    "「{}」の印刷範囲に使う名前です。印刷範囲を変更してから削除してください",
                    sheets[index].name
                ));
            }
            if used_for_titles && !titles_are_valid(&staged, sheets, index) {
                return Err(format!(
                    "「{}」の繰り返し見出しに使う名前です。見出しを変更してから削除してください",
                    sheets[index].name
                ));
            }
        }
    }
    if !original_pivot_sources.is_empty() {
        let current = formats::pivot_cache::named_source_contexts(
            &staged,
            staged.package.as_deref().unwrap(),
        )?;
        for (part, source) in original_pivot_sources {
            let Some(next) = current
                .get(&part)
                .filter(|next| next.sheet == source.sheet && next.area == source.area)
            else {
                return Err("ピボット元データの参照が変わるため名前の変更を中止しました".into());
            };
            let mut expected = source_name_key(&entries, &source.name, source.scope).cloned();
            if let (Some(key), Some(old), Some(replacement)) =
                (&mut expected, renaming, &replacement_key)
                && same(key, &old.key)
            {
                key.name = replacement.name.clone();
            }
            let actual = source_name_key(&next_entries, &next.name, next.scope);
            if match (&expected, actual) {
                (Some(expected), Some(actual)) => !same(expected, actual),
                (None, None) => false,
                _ => true,
            } {
                return Err("ピボット元データが別の名前定義に切り替わるため改名できません".into());
            }
        }
    }
    staged.dirty = true;
    *doc = staged;
    Ok(true)
}
