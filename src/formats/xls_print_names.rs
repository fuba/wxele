//! BIFF8 sheet-scoped Print_Area / Print_Titles built-in Lbl records.
//! References share the formula compiler's self-SupBook/ExternSheet table.
use super::{
    Element, Package,
    legacy::record,
    xls_formula::Compiler,
    xls_print::{next, word},
};
use crate::{Result, model::*};
const MAX_NAME_AREAS: usize = 112;
const MAX_PRINT_NAME_REFERENCES: usize = 128;
const MAX_RESOLVED_PRINT_AREAS: usize = 128;
const PRINT_NAME_REF_ERROR: [u8; 2] = [0x1c, 0x17];

fn broken_print_name_reference(tokens: &[u8]) -> bool {
    // A single deleted cell or area is equivalent to a bare #REF! expression.
    // Keep the operand length checks so truncated or compound names still fail.
    tokens == PRINT_NAME_REF_ERROR
        || matches!(
            (tokens.first().copied(), tokens.len()),
            (Some(0x2a | 0x4a | 0x6a), 5)       // PtgRefErr
                | (Some(0x2b | 0x4b | 0x6b), 9) // PtgAreaErr
                | (Some(0x3c | 0x5c | 0x7c), 7) // PtgRefErr3d
                | (Some(0x3d | 0x5d | 0x7d), 11) // PtgAreaErr3d
        )
}

fn intersect_print_areas(
    left: &[(usize, PrintArea)],
    right: &[(usize, PrintArea)],
) -> Result<Vec<(usize, PrintArea)>> {
    let sheet = left[0].0;
    if left.iter().chain(right).any(|&(index, _)| index != sheet) {
        return Err("xls 印刷範囲の交差は同じシート内で指定してください".into());
    }
    let mut overlaps = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for &(_, (top, start, bottom, end)) in left {
        for &(_, (other_top, other_start, other_bottom, other_end)) in right {
            let area = (
                top.max(other_top),
                start.max(other_start),
                bottom.min(other_bottom),
                end.min(other_end),
            );
            if area.0 <= area.2 && area.1 <= area.3 && seen.insert(area) {
                if overlaps.len() == MAX_RESOLVED_PRINT_AREAS {
                    return Err("xls 印刷範囲は128領域までです".into());
                }
                overlaps.push((sheet, area));
            }
        }
    }
    if overlaps.is_empty() {
        return Err("xls 印刷範囲の交差にセルがありません".into());
    }
    Ok(overlaps)
}
fn validate_area((a, b, z, d): PrintArea) -> Result<()> {
    if a == 0 || b == 0 || z < a || d < b || z > 65536 || d > 256 {
        return Err("xls 印刷範囲は65536行・256列以内で指定してください".into());
    }
    Ok(())
}
fn emit_name(
    sheet: usize,
    kind: u8,
    areas: &[PrintArea],
    compiler: &mut Compiler,
    out: &mut Vec<u8>,
) -> Result<()> {
    emit_scoped_name(
        sheet,
        kind,
        areas.iter().map(|&area| (sheet, area)),
        compiler,
        out,
    )
}

fn emit_scoped_name(
    sheet: usize,
    kind: u8,
    areas: impl ExactSizeIterator<Item = (usize, PrintArea)>,
    compiler: &mut Compiler,
    out: &mut Vec<u8>,
) -> Result<()> {
    let tokens = scoped_area_tokens(areas, compiler)?;
    if tokens.is_empty() {
        return Ok(());
    }
    emit_tokens(sheet, kind, &tokens, out)
}

fn scoped_area_tokens(
    areas: impl ExactSizeIterator<Item = (usize, PrintArea)>,
    compiler: &mut Compiler,
) -> Result<Vec<u8>> {
    let count = areas.len();
    if count > MAX_NAME_AREAS {
        return Err("xls 印刷範囲の数式容量を超えています".into());
    }
    let mut tokens = vec![];
    for (i, (source, area)) in areas.enumerate() {
        validate_area(area)?;
        tokens.extend(compiler.absolute_area_tokens(source, area)?);
        if i > 0 {
            tokens.push(0x10);
        }
    }
    Ok(tokens)
}

fn emit_tokens(sheet: usize, kind: u8, tokens: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let mut data = vec![0; 14];
    data[0] = 0x20;
    data[3] = 1;
    data[4..6].copy_from_slice(&(tokens.len() as u16).to_le_bytes());
    data[8..10].copy_from_slice(
        &u16::try_from(sheet + 1)
            .map_err(|_| "xls 名前定義のシート番号が範囲外です")?
            .to_le_bytes(),
    );
    data.extend([0, kind]);
    data.extend_from_slice(tokens);
    record(0x18, &data, out);
    Ok(())
}
fn xls_print_areas(value: &str, sheet: &Sheet) -> Result<Vec<PrintArea>> {
    let coordinates;
    let value = value.trim();
    let value = if value.contains('!') || value.starts_with('=') {
        let body = value.strip_prefix('=').unwrap_or(value);
        coordinates = super::xlsx::defined_areas(body)
            .into_iter()
            .map(|member| {
                super::xlsx::local_print_reference(member, &sheet.name)
                    .filter(|reference| !reference.trim().is_empty())
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("xls 印刷範囲は同じシートのセル範囲を指定してください")?
            .join(",");
        coordinates.as_str()
    } else {
        value
    };
    let areas = sheet_print_areas(value, sheet)?
        .into_iter()
        .map(|area| area.bounds((65536, 256)))
        .collect::<Vec<_>>();
    if areas.len() > MAX_NAME_AREAS {
        return Err("xls 印刷範囲の数式容量を超えています".into());
    }
    for &area in &areas {
        validate_area(area)?;
    }
    Ok(areas)
}

fn compile_dynamic_range(
    index: usize,
    sheets: &[Sheet],
    value: &str,
    source: Option<(&Package, &Element)>,
    compiler: &mut Compiler,
) -> Result<Vec<u8>> {
    let sheet = &sheets[index];
    use super::xlsx::{PrintRangeUse, print_regions_for_range};
    let value = value.trim();
    let body = value.strip_prefix('=').unwrap_or(value);
    let regions = print_regions_for_range(
        source.map(|(package, _)| package),
        index,
        sheet,
        sheets,
        value,
        PrintRangeUse::Validate,
    )?;
    if regions.is_empty() || regions.len() > MAX_NAME_AREAS {
        return Err("xls 印刷範囲の数式容量を超えています".into());
    }
    for &region in &regions {
        validate_area(region.bounds((65_536, 256)))?;
    }
    let expanded = source
        .map_or_else(
            || {
                Some(
                    super::xlsx::defined_areas(body)
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                )
            },
            |(_, names)| super::xlsx::expand_print_aliases(body, &sheet.name, names, index),
        )
        .ok_or("xls 印刷範囲の名前参照を解決できません")?;
    // A static alias already passed reference validation in the original
    // workbook. BIFF8 can store its resolved union as ordinary areas.
    if let Ok(areas) = xls_print_areas(&expanded.join(","), sheet) {
        return scoped_area_tokens(areas.into_iter().map(|area| (index, area)), compiler);
    }
    let mut tokens = Vec::new();
    for (position, atom) in expanded.iter().enumerate() {
        let static_region = super::xlsx::local_print_reference(atom, &sheet.name)
            .and_then(|value| sheet_print_areas(value, sheet).ok())
            .and_then(|regions| match regions.as_slice() {
                [region] => Some(region.reference(true)),
                _ => None,
            });
        let atom = static_region.as_deref().unwrap_or(atom);
        tokens.extend(compiler.compile_print_name(&format!("={atom}"), &sheet.name, index)?);
        if position > 0 {
            tokens.push(0x10);
        }
        if tokens.len() > 1800 {
            return Err("xls 印刷範囲の数式容量を超えています".into());
        }
    }
    let restored = Globals::from_compiler(sheets, compiler).dynamic_formula(&tokens, index)?;
    let same_bounds = |before: Vec<PrintRegion>, after: Vec<PrintRegion>| {
        before
            .into_iter()
            .map(|region| region.bounds((65_536, 256)))
            .eq(after.into_iter().map(|region| region.bounds((65_536, 256))))
    };
    let changed = "xls のシート寸法では印刷範囲の計算結果が変わります";
    let restored_regions = print_regions_for_range(
        None,
        index,
        sheet,
        sheets,
        &restored,
        PrintRangeUse::Validate,
    )
    .map_err(|_| changed)?;
    if !same_bounds(regions, restored_regions) {
        return Err(changed.into());
    }
    let visible = print_regions_for_range(
        source.map(|(package, _)| package),
        index,
        sheet,
        sheets,
        value,
        PrintRangeUse::Render,
    )?;
    let restored_visible =
        print_regions_for_range(None, index, sheet, sheets, &restored, PrintRangeUse::Render)
            .map_err(|_| changed)?;
    if !same_bounds(visible, restored_visible) {
        return Err(changed.into());
    }
    Ok(tokens)
}

pub(crate) fn validate_xls_print_range(sheets: &[Sheet], index: usize, value: &str) -> Result<()> {
    if xls_print_areas(value, &sheets[index]).is_ok() {
        return Ok(());
    }
    compile_dynamic_range(index, sheets, value, None, &mut Compiler::new(sheets)).map(|_| ())
}

pub(crate) fn validate_xls_print_title_move(sheets: &[Sheet], index: usize) -> Result<()> {
    let sheet = &sheets[index];
    compile_title_formula(
        index,
        sheets,
        &sheet.print,
        &Element::new("definedNames"),
        &mut Compiler::new(sheets),
    )
    .map(|_| ())
    .ok_or_else(|| "移動後の繰り返し見出しの式を XLS に保存できません".into())
}

fn compile_title_formula(
    index: usize,
    sheets: &[Sheet],
    print: &PrintSettings,
    names: &Element,
    compiler: &mut Compiler,
) -> Option<Vec<u8>> {
    let sheet = &sheets[index];
    let formula = print.print_title_formula.as_deref()?.trim();
    let formula = formula.strip_prefix('=').unwrap_or(formula);
    let (rows, columns, _) = super::xlsx::parse_print_titles_with_values(
        formula,
        (&sheet.name, Some((sheet, sheets))),
        names,
        index,
    )?;
    if rows != print.repeat_rows || columns != print.repeat_columns {
        return None;
    }
    let areas = super::xlsx::expand_print_aliases(formula, &sheet.name, names, index)?;
    if areas.len() > MAX_NAME_AREAS || !areas.iter().any(|area| is_title_function(area)) {
        return None;
    }
    compiler.try_compile_print_names(|compiler| {
        let mut tokens = Vec::new();
        for (position, area) in areas.into_iter().enumerate() {
            let reference = super::xlsx::local_print_reference(&area, &sheet.name)
                .map(|reference| reference.replace('$', ""));
            let fixed = reference.as_deref().and_then(|reference| {
                repeat_range(reference)
                    .map(|(top, bottom)| PrintRegion::Rows(top, bottom))
                    .or_else(|| {
                        repeat_columns(reference)
                            .map(|(left, right)| PrintRegion::Columns(left, right))
                    })
            });
            let expression = fixed.map_or(area, |region| region.reference(true));
            tokens.extend(compiler.compile_print_name(
                &format!("={expression}"),
                &sheet.name,
                index,
            )?);
            if position > 0 {
                tokens.push(0x10);
            }
            if tokens.len() > 1800 {
                return Err("xls 繰り返し見出しの数式容量を超えています".into());
            }
        }
        let globals = Globals::from_compiler(sheets, compiler);
        let restored = globals.dynamic_formula(&tokens, index)?;
        let (saved_rows, saved_columns, _) = super::xlsx::parse_print_titles_with_values(
            &restored,
            (&sheet.name, Some((sheet, sheets))),
            &Element::new("definedNames"),
            index,
        )
        .ok_or("xls 繰り返し見出しの数式を復元できません")?;
        if saved_rows != rows || saved_columns != columns {
            return Err("xls のシート寸法では繰り返し見出しの計算結果が変わります".into());
        }
        Ok(tokens)
    })
}

fn is_title_function(area: &str) -> bool {
    ["OFFSET", "INDEX"]
        .into_iter()
        .any(|name| super::xlsx::print_function_arguments(area, name).is_some())
        || super::xlsx::index_print_arguments(area).is_some()
}

pub(super) fn write(
    sheets: &[Sheet],
    package: Option<&Package>,
    compiler: &mut Compiler,
) -> Result<Vec<u8>> {
    let mut out = vec![];
    let workbook = package
        .map(|package| package.get("xl/workbook.xml"))
        .transpose()?;
    let empty = Element::new("definedNames");
    let names = workbook
        .as_ref()
        .and_then(|book| book.child("definedNames"))
        .unwrap_or(&empty);
    for (index, sheet) in sheets.iter().enumerate() {
        let p = match super::xlsx::print_title_settings(sheet, sheets, package) {
            Ok(settings) => settings,
            Err(_) if !sheet.print.unsupported_print_titles.is_empty() => {
                std::borrow::Cow::Borrowed(&sheet.print)
            }
            Err(error) => return Err(error),
        };
        if sheet.chart_sheet_print.is_some() {
            if !p.range.trim().is_empty()
                || !p.repeat_rows.trim().is_empty()
                || !p.repeat_columns.trim().is_empty()
                || p.print_title_formula.is_some()
                || p.unsupported_legacy_print_range.is_some()
                || !p.unsupported_print_titles.is_empty()
            {
                return Err(
                    "XLS グラフシートにはセルの印刷範囲や繰り返し見出しを設定できません".into(),
                );
            }
            continue;
        }
        if p.unsupported_legacy_print_range.is_some() {
            return Err(
                "未対応のXLS印刷範囲があります。印刷範囲を指定し直してから保存してください".into(),
            );
        }
        match xls_print_areas(&p.range, sheet) {
            Ok(areas) => emit_name(index, 6, &areas, compiler, &mut out)?,
            Err(_) if p.range == "#REF!" => {
                emit_tokens(index, 6, &PRINT_NAME_REF_ERROR, &mut out)?;
            }
            Err(_) => {
                let tokens = compile_dynamic_range(
                    index,
                    sheets,
                    &p.range,
                    package.map(|package| (package, names)),
                    compiler,
                )?;
                emit_tokens(index, 6, &tokens, &mut out)?;
            }
        }
        if !p.unsupported_print_titles.is_empty() {
            let invalid = "未対応の繰り返し見出しを含むブックは XLS に変換できません";
            let [formula] = p.unsupported_print_titles.as_slice() else {
                return Err(invalid.into());
            };
            if formula == "#REF!" {
                emit_tokens(index, 7, &PRINT_NAME_REF_ERROR, &mut out)?;
                continue;
            }
            let mut titles = Vec::new();
            for area in super::xlsx::defined_areas(formula) {
                let (source, reference) = if let Some(reference) =
                    super::xlsx::local_print_reference(area, &sheet.name)
                {
                    (index, reference)
                } else {
                    sheets
                        .iter()
                        .enumerate()
                        .find_map(|(source, target)| {
                            super::xlsx::local_print_reference(area, &target.name)
                                .map(|reference| (source, reference))
                        })
                        .ok_or(invalid)?
                };
                let [region]: [PrintRegion; 1] = sheet_print_areas(reference, &sheets[source])?
                    .try_into()
                    .map_err(|_| invalid)?;
                if region.reference(true) != reference {
                    return Err(invalid.into());
                }
                titles.push((source, region.bounds((65_536, 256))));
            }
            if titles.is_empty() {
                return Err(invalid.into());
            }
            emit_scoped_name(index, 7, titles.into_iter(), compiler, &mut out)?;
            continue;
        }
        let mut titles = vec![];
        for (a, z) in
            print_title_ranges(&p.repeat_rows, false).ok_or("xls 繰り返し行の設定が不正です")?
        {
            titles.push((a, 1, z, 256));
        }
        for (b, d) in
            print_title_ranges(&p.repeat_columns, true).ok_or("xls 繰り返し列の設定が不正です")?
        {
            titles.push((1, b, 65536, d));
        }
        for &area in &titles {
            validate_area(area)?;
        }
        if !titles.is_empty()
            && let Some(tokens) = compile_title_formula(index, sheets, &p, names, compiler)
        {
            emit_tokens(index, 7, &tokens, &mut out)?;
        } else {
            if let Some(formula) = p.print_title_formula.as_deref()
                && super::xlsx::parse_print_titles(formula, &sheet.name, names, index).is_none()
            {
                return Err("セル値で変わる繰り返し見出しの式は XLS に保存できません。XLSX で保存してください".into());
            }
            emit_name(index, 7, &titles, compiler, &mut out)?;
        }
    }
    Ok(out)
}
struct Globals {
    sheets: Vec<String>,
    books: Vec<bool>,
    links: Vec<(usize, u16, u16)>,
    names: Vec<Vec<u8>>,
}

pub(super) struct ChartReferences(Globals);

impl ChartReferences {
    pub(super) fn read(workbook: &[u8]) -> Result<Self> {
        Globals::parse(workbook).map(Self)
    }

    pub(super) fn formula(&self, tokens: &[u8], sheet: &str) -> Result<String> {
        let scope = self
            .0
            .sheets
            .iter()
            .position(|name| name == sheet)
            .ok_or("XLS グラフのシートがありません")?;
        self.0.name_expression(tokens, Some(scope), true)
    }
}

#[test]
fn xls_print_formulas_keep_named_control_cells_on_other_sheets() {
    use crate::formats::{self, xlsx};
    use xlsx::{PrintRangeUse, print_regions_for_range};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "OFFSET($A$2,0,0,'設定''表'!$C$1,1)".into();
    sheets[0].print.print_title_formula = Some("INDEX($1:$4,'設定''表'!$C$1,0)".into());
    sheets[0].print.repeat_rows = "2:2".into();
    let mut settings = Sheet::new("設定'表");
    settings.ensure_cell(1, 3).input = "2".into();
    settings.visibility = SheetVisibility::Hidden;
    sheets.push(settings);
    doc.recalculate();
    let mut package = xlsx::write(&doc).unwrap();
    let part = "xl/workbook.xml";
    let mut workbook = package.get(part).unwrap();
    let names = workbook.child_mut("definedNames").unwrap();
    for name in names.elements_mut() {
        let formula = match name.attr("name") {
            Some("_xlnm.Print_Area") => "OFFSET($A$2,0,0,HeightAlias+1,1)",
            Some("_xlnm.Print_Titles") => "INDEX($1:$4,HeightAlias,0)",
            _ => continue,
        };
        name.children = vec![super::Node::Text(formula.into())];
    }
    let alias = names
        .value_child("definedName", "BaseHeight")
        .with("name", "HeightAlias")
        .with("localSheetId", "0")
        .with("hidden", "1");
    let control = names
        .value_child("definedName", "'設定''表'!$C$1")
        .with("name", "BaseHeight")
        .with("hidden", "1");
    names.push(alias);
    names.push(control);
    package.put(part, &workbook);
    let mut doc = xlsx::read(package).unwrap();
    doc.recalculate();
    let path = std::env::temp_dir().join(format!("wxele-print-3d-{}.xls", std::process::id()));
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(&path).unwrap();
    let mut doc = reopened.unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert!(sheets[0].print.range.contains("'設定''表'!$C$1"));
    assert!(
        sheets[0]
            .print
            .print_title_formula
            .as_deref()
            .unwrap()
            .contains("'設定''表'!$C$1")
    );
    assert!(doc.package.is_none());
    assert!(crate::sheet_rename::apply(&mut doc, 1, "印刷 O'Brien").unwrap());
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[1].ensure_cell(1, 3).input = "3".into();
    doc.recalculate();
    // The input was removed above. Save the edited workbook under a new name.
    let path = path.with_extension("edited.xls");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(&path).unwrap();
    for doc in [
        &doc,
        &reopened.unwrap(),
        &xlsx::read(xlsx::write(&doc).unwrap()).unwrap(),
    ] {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        assert!(sheet.print.range.contains("'印刷 O''Brien'!$C$1"));
        assert!(
            sheet
                .print
                .print_title_formula
                .as_deref()
                .unwrap()
                .contains("'印刷 O''Brien'!$C$1")
        );
        let regions = print_regions_for_range(
            doc.package.as_deref(),
            0,
            sheet,
            sheets,
            &sheet.print.range,
            PrintRangeUse::Render,
        )
        .unwrap();
        assert_eq!(regions, [PrintRegion::Cells((2, 1, 5, 1))]);
        assert_eq!(
            xlsx::print_title_settings(sheet, sheets, doc.package.as_deref())
                .unwrap()
                .repeat_rows,
            "3:3"
        );
    }
}

#[test]
fn conditional_print_height_tracks_detail_count_on_paper_after_reopening() {
    use crate::{
        formats,
        layout::{Draw, PrintScope, TextEngine, pages_for},
    };

    let mut engine = TextEngine::default();
    for ext in ["xlsx", "xls"] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
        let sheet = &mut sheets[0];
        sheet.print.range =
            "OFFSET($A$1,0,0,_xlfn.IFNA(_xlfn.IFS($B$1>=2,3,$B$1>=1,2),1),1)".into();
        for (row, text) in [(1, "甲"), (2, "乙"), (3, "丙"), (4, "丁")] {
            sheet.ensure_cell(row, 1).input = text.into();
        }
        sheet.ensure_cell(1, 2).input = "1".into();
        doc.recalculate();
        let path = std::env::temp_dir().join(format!("wxele-ifs-print-{}.{ext}", new_chart_id()));
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let mut doc = reopened.unwrap();
        for count in [1, 2, 0, 1] {
            let Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
            sheets[0].ensure_cell(1, 2).input = count.to_string();
            doc.recalculate();
            let pages = pages_for(&doc, &mut engine, PrintScope::Sheet(0)).unwrap();
            assert_eq!(pages.len(), 1);
            for (index, text) in ["甲", "乙", "丙", "丁"].iter().enumerate() {
                let drawn = pages[0].draws.iter().any(|draw| {
                    matches!(draw, Draw::Glyph(glyph) if glyph.unicode == *text)
                });
                assert_eq!(drawn, index <= count, "{ext} {count} {text}");
            }
        }
    }
}

#[test]
fn xls_conditional_print_area_preserves_error_fallback_after_save() {
    use crate::{
        formats::{self, xlsx},
        layout::{Draw, PrintScope, TextEngine, pages_for},
    };

    let mut engine = TextEngine::default();
    let mut check_page = |doc: &Document, second_row_visible| {
        let pages = pages_for(doc, &mut engine, PrintScope::Sheet(0)).unwrap();
        assert_eq!(pages.len(), 1);
        let contains = |text| {
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == text))
        };
        assert!(contains("甲"));
        assert_eq!(contains("乙"), second_row_visible);
        assert!(!contains("丙"));
    };

    for (aggregate, changed_column, initial_value, recovered_value) in [
        ("COUNTIF($B$1:$B$2,$D$1)", 4, "=NA()", "対象"),
        ("SUMIF($B$1:$B$2,$D$1,$C$1:$C$2)", 4, "=NA()", "対象"),
        ("SUM($C$1:$C$2)", 3, "=NA()", "1"),
        (r#"SUM(($C$1),(" +1 "))"#, 3, "=NA()", "1"),
        ("SUM($C$1,1E308,1E308,-1E308,-1E308,1)", 3, "=NA()", "1"),
        ("SUBTOTAL(109,$C$1:$C$3)", 3, "=NA()", "1"),
        (
            "SUBTOTAL(109,$C$2:$C$2,$C$1+0,(SUBTOTAL(109,$C$2:$C$2)))",
            3,
            "=NA()",
            "1",
        ),
        ("SUBTOTAL($D$1,$C$1:$C$2)", 4, "42", "109"),
        ("SUBTOTAL($D$1,$C$1:$C$2)", 4, "=NA()", "109"),
        ("SUBTOTAL(110,$C$1:$C$2)", 3, "", "3"),
        ("SUBTOTAL(101,$D$1:$D$2)", 4, "", "2"),
        ("AVERAGE($D$1:$D$2)", 4, "", "2"),
        ("MEDIAN($C$1:$C$2)", 3, "=NA()", "3"),
    ] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = format!("OFFSET($A$1,0,0,IFERROR({aggregate},1),1)");
        for (row, text) in [(1, "甲"), (2, "乙"), (3, "丙")] {
            sheets[0].ensure_cell(row, 1).input = text.into();
        }
        for row in 1..=2 {
            sheets[0].ensure_cell(row, 2).input = "対象".into();
            sheets[0].ensure_cell(row, 3).input = "1".into();
        }
        sheets[0].ensure_cell(3, 3).input = "=(SUBTOTAL(109,$C$2:$C$2))".into();
        sheets[0].ensure_cell(1, changed_column).input = recovered_value.into();
        doc.recalculate();
        check_page(&doc, true);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, changed_column).input = initial_value.into();
        let path = std::env::temp_dir().join(format!(
            "wxele-xls-conditional-print-fallback-{}.xls",
            new_chart_id()
        ));
        formats::save(&mut doc, &path).unwrap_or_else(|error| panic!("{aggregate}: {error}"));
        let reopened = formats::open(&path);
        std::fs::remove_file(path).unwrap();
        let mut doc = reopened.unwrap();
        let regions = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            xlsx::print_regions(None, 0, &sheets[0], sheets)
                .unwrap()
                .areas
        };
        assert_eq!(regions(&doc), [PrintRegion::Cells((1, 1, 1, 1))]);
        check_page(&doc, false);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, changed_column).input = recovered_value.into();
        doc.recalculate();
        assert_eq!(regions(&doc), [PrintRegion::Cells((1, 1, 2, 1))]);
        check_page(&doc, true);
    }
}

#[test]
fn xls_conversion_preserves_named_print_areas() {
    use super::xlsx::{self, PrintRangeUse, print_regions_for_range};
    for (kind, formula) in [
        ("static", "AreaBase,'Sheet1'!$D$2"),
        ("offset", "OFFSET(AreaBase,0,0,$C$1,1)"),
        ("offset-floor", "OFFSET(AreaBase,0,0,FLOOR($C$1+0.5,1),1)"),
        (
            "offset-replace",
            "OFFSET(AreaBase,0,0,LEN(REPLACE(\"旧😀京\",2,4-$C$1,\"新\")),1)",
        ),
        ("index", "AreaStart:INDEX(AreaBase,$C$1,1)"),
    ] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = "A2:A4".into();
        sheets[0].ensure_cell(1, 3).input = "2".into();
        if kind == "static" {
            sheets[0].ensure_cell(2, 1).input = "東京".into();
            sheets[0].ensure_cell(2, 4).input = "Tiếng Việt".into();
            sheets[0].ensure_cell(2, 5).input = "outside".into();
            sheets[0].widths.insert(4, 100.);
            sheets[0].print.footer = "&C&P/&N".into();
        }
        doc.recalculate();
        let mut package = xlsx::write(&doc).unwrap();
        let part = "xl/workbook.xml";
        let mut workbook = package.get(part).unwrap();
        let names = workbook.child_mut("definedNames").unwrap();
        let area = names
            .elements_mut()
            .find(|name| name.attr("name") == Some("_xlnm.Print_Area"))
            .unwrap();
        area.children = vec![super::Node::Text(formula.into())];
        let base = names
            .value_child("definedName", "'Sheet1'!$A$2:$B$5")
            .with("name", "AreaBase")
            .with("hidden", "1");
        names.push(base);
        if kind == "index" {
            let start = names
                .value_child("definedName", "'Sheet1'!$A$2")
                .with("name", "AreaStart")
                .with("hidden", "1");
            names.push(start);
        }
        package.put(part, &workbook);
        let mut doc = xlsx::read(package).unwrap();
        doc.recalculate();
        let printed = |doc: &Document| {
            crate::layout::print_pages_for(
                doc,
                &mut crate::layout::TextEngine::default(),
                crate::layout::PrintScope::Workbook,
            )
            .unwrap()
            .into_iter()
            .map(|page| {
                let text = page
                    .draws
                    .into_iter()
                    .filter_map(|draw| match draw {
                        crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode),
                        _ => None,
                    })
                    .collect::<String>();
                ([page.width, page.height], text)
            })
            .collect::<Vec<_>>()
        };
        let before = (kind == "static").then(|| printed(&doc));
        let path = std::env::temp_dir().join(format!(
            "wxele-named-print-area-{kind}-{}.xls",
            std::process::id()
        ));
        crate::formats::save(&mut doc, &path).unwrap_or_else(|error| panic!("{kind}: {error}"));
        let reopened = crate::formats::open(&path);
        std::fs::remove_file(&path).unwrap();
        let mut doc = reopened.unwrap();
        let regions = |doc: &Document| {
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            print_regions_for_range(
                None,
                0,
                &sheets[0],
                sheets,
                &sheets[0].print.range,
                PrintRangeUse::Render,
            )
            .unwrap()
        };
        if kind == "static" {
            assert_eq!(
                regions(&doc),
                [
                    PrintRegion::Cells((2, 1, 5, 2)),
                    PrintRegion::Cells((2, 4, 2, 4)),
                ],
            );
            let before = before.unwrap();
            assert_eq!(
                before
                    .iter()
                    .map(|(_, text)| text.as_str())
                    .collect::<Vec<_>>(),
                ["東京1/2", "Tiếng Việt2/2"],
            );
            assert_eq!(printed(&doc), before);
            let xlsx_path = path.with_extension("xlsx");
            crate::formats::save(&mut doc, &xlsx_path).unwrap();
            let reopened = crate::formats::open(&xlsx_path);
            std::fs::remove_file(xlsx_path).unwrap();
            assert_eq!(printed(&reopened.unwrap()), before);
            continue;
        }
        assert_eq!(regions(&doc), [PrintRegion::Cells((2, 1, 3, 1))]);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert!(sheets[0].print.range.contains("$C$1"));
        sheets[0].ensure_cell(1, 3).input = "3".into();
        doc.recalculate();
        assert_eq!(regions(&doc), [PrintRegion::Cells((2, 1, 4, 1))]);
    }
}

#[test]
fn xls_print_title_control_references_follow_edits_on_another_sheet() {
    use crate::{
        formats,
        sheet_edit::{self, Action, Axis},
    };
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    sheets[0].print.range = "A1:A6".into();
    sheets[0].print.row_breaks = vec![4];
    sheets[0].print.repeat_rows = "2:2".into();
    sheets[0].print.print_title_formula = Some("INDEX($1:$4,'設定'!$C$1,0)".into());
    sheets[0].ensure_cell(2, 1).input = "見".into();
    sheets[0].ensure_cell(6, 1).input = "末".into();
    let mut controls = Sheet::new("設定");
    controls.ensure_cell(1, 3).input = "2".into();
    sheets.push(controls);
    let path = std::env::temp_dir().join(format!(
        "wxele-xls-shift-print-title-{}.xls",
        new_chart_id()
    ));
    formats::save(&mut book, &path).unwrap();
    let mut book = formats::open(&path).unwrap();
    sheet_edit::apply(&mut book, 1, Axis::Column, Action::Insert, 2, 1).unwrap();
    formats::save(&mut book, &path).unwrap();
    let book = formats::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Content::Sheets(sheets) = &book.content else {
        unreachable!()
    };
    assert!(
        sheets[0]
            .print
            .print_title_formula
            .as_deref()
            .unwrap()
            .contains("$D$1")
    );
    assert_eq!(sheets[0].print.repeat_rows, "2:2");
    assert_eq!(sheets[0].print.row_breaks, [4]);
    let pages = crate::layout::pages_for(
        &book,
        &mut crate::layout::TextEngine::default(),
        crate::layout::PrintScope::Sheet(0),
    )
    .unwrap();
    assert_eq!(pages.len(), 2);
    for text in ["見", "末"] {
        assert!(pages[1].draws.iter().any(
            |draw| matches!(draw, crate::layout::Draw::Glyph(glyph) if glyph.unicode == text)
        ));
    }
}

#[test]
fn xls_preserves_cell_driven_print_title_formulas() {
    use crate::{
        formats::{self, xlsx},
        layout::{Draw, PrintScope, TextEngine, pages_for},
        sheet_edit::{self, Action, Axis},
    };

    let mut engine = TextEngine::default();
    let mut check_repeated_heading = |doc: &Document, heading: &str, other: &str| {
        let pages = pages_for(doc, &mut engine, PrintScope::Sheet(0)).unwrap();
        assert_eq!(pages.len(), 2);
        let contains = |text: &str| {
            pages[1]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == text))
        };
        assert!(contains(heading), "missing repeated heading {heading}");
        assert!(!contains(other), "unexpected repeated heading {other}");
        assert!(contains("末"), "missing second page body");
    };
    for (kind, formula) in [
        ("offset", "OFFSET($1:$1,$C$1-1,0)"),
        ("index", "INDEX($1:$4,$C$1,0)"),
        ("index-ceiling", "INDEX($1:$4,CEILING($C$1-0.5,1),0)"),
        (
            "index-if-implicit",
            "INDEX($1:$4,1+IF($C$1>1,1/($C$1-1)),0)",
        ),
        ("index-if-empty", "INDEX($1:$4,1+IF($C$1>1,1/($C$1-1),),0)"),
        (
            "index-if-empty-named",
            "INDEX(TemplateRows,1+IF(Control>1,1/(Control-1),),0)",
        ),
        ("offset-named", "OFFSET(TemplateRows,$C$1-1,0,1)"),
        ("index-named", "ChosenTitles"),
        (
            "index-vlookup-named",
            "INDEX(TemplateRows,VLOOKUP($C$1,LookupValues,2,FALSE),0)",
        ),
        (
            "index-vlookup-blank-named",
            "INDEX(TemplateRows,VLOOKUP($C$1-1,LookupValues,2,FALSE),0)",
        ),
        (
            "index-hlookup-named",
            "INDEX(TemplateRows,HLOOKUP($C$1,LookupValues,2),0)",
        ),
        (
            "index-hlookup-blank-named",
            "INDEX(TemplateRows,HLOOKUP($C$1,LookupValues,2),0)",
        ),
        (
            "index-union-named",
            "INDEX((OtherRows,TemplateRows),$C$1,0,2)",
        ),
    ] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.print.range = "A1:A6".into();
        sheet.print.row_breaks = vec![4];
        sheet.print.repeat_rows = "1:1".into();
        sheet.ensure_cell(1, 1).input = "甲".into();
        sheet.ensure_cell(2, 1).input = "乙".into();
        sheet.ensure_cell(6, 1).input = "末".into();
        sheet.print.print_title_formula = Some(formula.into());
        if kind != "index-hlookup-blank-named" {
            sheet.ensure_cell(1, 3).input = "1".into();
        }
        if kind.contains("lookup") {
            for (row, column, value) in [
                (
                    1,
                    5,
                    if kind == "index-vlookup-blank-named" {
                        ""
                    } else {
                        "1"
                    },
                ),
                (1, 6, "1"),
                (
                    2,
                    5,
                    if kind == "index-vlookup-blank-named" {
                        "1"
                    } else {
                        "2"
                    },
                ),
                (2, 6, "2"),
                (
                    1,
                    8,
                    if kind == "index-hlookup-blank-named" {
                        "0"
                    } else {
                        "1"
                    },
                ),
                (1, 9, "2"),
                (2, 8, "1"),
                (2, 9, "2"),
            ] {
                if !value.is_empty() {
                    sheet.ensure_cell(row, column).input = value.into();
                }
            }
        }
        doc.recalculate();
        let mut package = xlsx::write(&doc).unwrap();
        if kind.ends_with("-named") {
            let part = "xl/workbook.xml";
            let mut workbook = package.get(part).unwrap();
            let names = workbook.child_mut("definedNames").unwrap();
            let mut helpers = vec![
                ("TemplateRows", "TitleAlias", true),
                ("TitleAlias", "'Sheet1'!$1:$4", false),
            ];
            if kind == "index-named" {
                helpers.push(("ChosenTitles", "INDEX(TemplateRows,$C$1,0)", false));
            }
            if kind == "index-if-empty-named" {
                helpers.push(("Control", "'Sheet1'!$C$1", false));
            }
            if kind.starts_with("index-vlookup-") {
                helpers.push(("LookupValues", "'Sheet1'!$E$1:$F$2", false));
            }
            if kind.starts_with("index-hlookup-") {
                helpers.push(("LookupValues", "'Sheet1'!$H$1:$I$2", false));
            }
            if kind == "index-union-named" {
                helpers.push(("OtherRows", "'Sheet1'!$6:$8", false));
            }
            for (name, value, local) in helpers {
                let mut entry = names
                    .value_child("definedName", value)
                    .with("name", name)
                    .with("hidden", "1");
                if local {
                    entry.set("localSheetId", "0");
                }
                names.push(entry);
            }
            package.put(part, &workbook);
        }
        let mut doc = xlsx::read(package).unwrap();
        doc.recalculate();
        let path = std::env::temp_dir().join(format!(
            "wxele-print-title-{kind}-{}.xls",
            std::process::id()
        ));
        formats::save(&mut doc, &path).unwrap_or_else(|error| panic!("{kind}: {error}"));
        let reopened = formats::open(&path);
        std::fs::remove_file(&path).unwrap();
        let mut doc = reopened.unwrap();
        check_repeated_heading(&doc, "甲", "乙");
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert!(
            sheets[0]
                .print
                .print_title_formula
                .as_ref()
                .is_some_and(|value| value.contains("$C$1"))
        );
        assert_eq!(
            xlsx::print_title_settings(&sheets[0], sheets, None)
                .unwrap()
                .repeat_rows,
            "1:1"
        );
        if kind.contains("lookup") {
            sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 4, 1).unwrap();
            // The input was removed above. Save the edited workbook under a new name.
            let path = path.with_extension("edited.xls");
            formats::save(&mut doc, &path).unwrap();
            let reopened = formats::open(&path);
            std::fs::remove_file(&path).unwrap();
            doc = reopened.unwrap();
            check_repeated_heading(&doc, "甲", "乙");
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            let formula = sheets[0].print.print_title_formula.as_deref().unwrap();
            let shifted_range = if kind.starts_with("index-vlookup-") {
                "$F$1:$G$2"
            } else {
                "$I$1:$J$2"
            };
            assert!(formula.contains(shifted_range), "{kind}: {formula}");
        }
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, 3).input = "2".into();
        doc.recalculate();
        check_repeated_heading(&doc, "乙", "甲");
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(
            xlsx::print_title_settings(&sheets[0], sheets, None)
                .unwrap()
                .repeat_rows,
            "2:2"
        );
    }
}

#[test]
fn optimized_sum_in_print_range() {
    let globals = Globals {
        sheets: vec![],
        books: vec![],
        links: vec![],
        names: vec![],
    };
    let tokens = [
        0x24, 0, 0, 0, 0, // A1
        0x1e, 0, 0, 0x1e, 0, 0, // Zero row and column offsets
        0x25, 0, 0, 2, 0, 0, 0, 0, 0, // A1:A3
        0x19, 0x10, 0, 0, // PtgAttrSum
        0x1e, 1, 0, // One column
        0x22, 5, 78, 0, // OFFSET
    ];
    assert_eq!(
        globals.dynamic_formula(&tokens, 0).unwrap(),
        "OFFSET($A$1,0,0,SUM($A$1:$A$3),1)"
    );
}
#[test]
fn xls_print_formula_keeps_the_sheet_on_whole_column_count_inputs() {
    let globals = Globals {
        sheets: vec!["Data".into(), "設定 O'Brien".into()],
        books: vec![true],
        links: vec![(0, 1, 1)],
        names: vec![],
    };
    let tokens = [
        0x25, 0, 0, 3, 0, 0, 0, 255, 0, // Rows 1–4.
        0x3b, 0, 0, 0, 0, 255, 255, 0, 0, 0, 0, // Entire column A on the settings sheet.
        0x22, 1, 169, 0, // COUNTA.
        0x1e, 0, 0, // Select the entire row.
        0x22, 3, 29, 0, // INDEX.
    ];
    let formula = globals.dynamic_formula(&tokens, 0).unwrap();
    assert_eq!(formula, "INDEX($1:$4,COUNTA('設定 O''Brien'!$A:$A),0)");
    let mut doc = Document::new(Kind::Spreadsheet);
    let mut sheet = Sheet::new("Data");
    sheet.print.print_title_formula = Some(formula);
    let mut control = Sheet::new("設定 O'Brien");
    control.ensure_cell(2, 1).input = "東京".into();
    control.ensure_cell(4, 1).input = "大阪".into();
    doc.content = Content::Sheets(vec![sheet, control]);
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let settings = super::xlsx::print_title_settings(&sheets[0], sheets, None).unwrap();
    assert_eq!(settings.repeat_rows, "2:2");
}

#[test]
fn xls_print_title_keeps_full_height_search_range_after_row_insertion() {
    use crate::{
        formats,
        sheet_edit::{self, Action, Axis},
    };
    let mut doc = Document::new(Kind::Spreadsheet);
    let mut data = Sheet::new("Data");
    data.print.print_title_formula =
        Some(r#"INDEX($1:$4,COUNTIF('Config'!$A$1:$A$65536,">0"),0)"#.into());
    let mut control = Sheet::new("Config");
    control.ensure_cell(2, 1).input = "1".into();
    control.ensure_cell(4, 1).input = "2".into();
    doc.content = Content::Sheets(vec![data, control]);
    doc.recalculate();
    let path = std::env::temp_dir().join(format!(
        "wxele-xls-full-height-print-title-{}.xls",
        new_chart_id()
    ));
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    sheet_edit::apply(&mut doc, 1, Axis::Row, Action::Insert, 1, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(&path).unwrap();
    let mut doc = reopened.unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "2:2");
    assert!(
        sheets[0]
            .print
            .print_title_formula
            .as_deref()
            .is_some_and(|formula| formula.contains("$A$1:$A$65536"))
    );
    sheets[1].ensure_cell(1, 1).input = "3".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let settings = super::xlsx::print_title_settings(&sheets[0], sheets, None).unwrap();
    assert_eq!(settings.repeat_rows, "3:3");
}

#[test]
fn xls_imports_deleted_print_title_references_in_each_token_class() {
    for (kind, length) in [(0x2a, 5), (0x2b, 9), (0x3c, 7), (0x3d, 11)] {
        for class in [0, 0x20, 0x40] {
            let mut tokens = vec![0; length];
            tokens[0] = kind + class;
            let read_titles = |tokens: &[u8]| {
                let mut workbook = Vec::new();
                record(
                    0x85,
                    &[0, 0, 0, 0, 0, 0, 4, 0, b'D', b'a', b't', b'a'],
                    &mut workbook,
                );
                emit_tokens(0, 7, tokens, &mut workbook).unwrap();
                record(0x0a, &[], &mut workbook);
                let mut sheet = [Sheet::new("Data")];
                read(&workbook, &mut sheet)
                    .map(|()| std::mem::take(&mut sheet[0].print.unsupported_print_titles))
            };
            assert_eq!(read_titles(&tokens).unwrap(), ["#REF!"]);
            assert!(read_titles(&tokens[..length - 1]).is_err());
            tokens.push(0x03);
            assert!(read_titles(&tokens).is_err());
        }
    }
}

#[test]
fn xls_broken_print_titles_allow_open_and_round_trip() {
    use crate::{formats, layout};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "Body".into();
    sheets[0]
        .print
        .unsupported_print_titles
        .push("#REF!".into());
    doc.recalculate();
    let path = std::env::temp_dir().join(format!("wxele-xls-broken-titles-{}.xls", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    let result = formats::open(&path);
    std::fs::remove_file(&path).unwrap();
    let mut reopened = result.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].input, "Body");
    assert_eq!(sheets[0].print.unsupported_print_titles, ["#REF!"]);
    let mut engine = layout::TextEngine::default();
    assert!(layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook).is_err());
    let pages = layout::print_pages_for(
        &reopened,
        &mut engine,
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 1),
        },
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    sheets[0].print.unsupported_print_titles.clear();
    assert!(layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook).is_ok());
}

#[test]
fn deleted_print_area_survives_xls_and_xlsx_saves() {
    use crate::{formats, layout};

    let mut workbook = Vec::new();
    record(
        0x85,
        &[0, 0, 0, 0, 0, 0, 6, 0, b'S', b'h', b'e', b'e', b't', b'1'],
        &mut workbook,
    );
    emit_tokens(0, 6, &[0x3d, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &mut workbook).unwrap();
    record(0x0a, &[], &mut workbook);
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    read(&workbook, sheets).unwrap();
    assert_eq!(sheets[0].print.range, "#REF!");
    assert!(sheets[0].print.unsupported_legacy_print_range.is_none());
    sheets[0].ensure_cell(1, 1).input = "日本語".into();
    doc.recalculate();
    let mut engine = layout::TextEngine::default();
    for extension in ["xls", "xlsx"] {
        let path = std::env::temp_dir().join(format!(
            "wxele-deleted-print-area-{}.{extension}",
            new_chart_id()
        ));
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path);
        std::fs::remove_file(&path).unwrap();
        let reopened = reopened.unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.range, "#REF!");
        assert_eq!(sheets[0].cells["A1"].input, "日本語");
        let error = layout::print_pages_for(&reopened, &mut engine, layout::PrintScope::Workbook)
            .expect_err("a deleted print range must stop workbook printing");
        assert!(error.contains("「Sheet1」の印刷範囲は参照切れです（#REF!）"));
        let pages = layout::print_pages_for(
            &reopened,
            &mut engine,
            layout::PrintScope::Selection {
                sheet: 0,
                area: (1, 1, 1, 1),
            },
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
    }
}

#[test]
fn xls_imports_print_titles_through_nested_names_on_another_sheet() {
    let mut workbook = Vec::new();
    for name in ["Data", "Config"] {
        let mut payload = vec![0; 6];
        payload.extend([name.len() as u8, 0]);
        payload.extend_from_slice(name.as_bytes());
        record(0x85, &payload, &mut workbook);
    }
    for (name, scope, tokens) in [
        ("Control", 2u16, &[0x24, 0, 0, 0, 0][..]),
        ("ControlAlias", 2, &[0x23, 1, 0, 0, 0][..]),
    ] {
        let mut payload = vec![0; 14];
        payload[3] = name.len() as u8;
        payload[4..6].copy_from_slice(&(tokens.len() as u16).to_le_bytes());
        payload[8..10].copy_from_slice(&scope.to_le_bytes());
        payload.push(0);
        payload.extend_from_slice(name.as_bytes());
        payload.extend_from_slice(tokens);
        record(0x18, &payload, &mut workbook);
    }
    let tokens = [
        0x25, 0, 0, 3, 0, 0, 0, 255, 0, // Rows 1–4.
        0x23, 2, 0, 0, 0, // ControlAlias.
        0x1e, 1, 0, 0x03, // Add one to the control value.
        0x1e, 0, 0, // Select the entire row.
        0x22, 3, 29, 0, // INDEX.
    ];
    emit_tokens(0, 7, &tokens, &mut workbook).unwrap();
    record(0x0a, &[], &mut workbook);

    let mut doc = Document::new(Kind::Spreadsheet);
    let mut sheets = vec![Sheet::new("Data"), Sheet::new("Config")];
    read(&workbook, &mut sheets).unwrap();
    assert_eq!(
        sheets[0].print.print_title_formula.as_deref(),
        Some("INDEX($1:$4,'Config'!$A$1+1,0)")
    );
    doc.content = Content::Sheets(sheets);
    for (input, expected) in [("1", "2:2"), ("2", "3:3")] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[1].ensure_cell(1, 1).input = input.into();
        doc.recalculate();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let settings = super::xlsx::print_title_settings(&sheets[0], sheets, None).unwrap();
        assert_eq!(settings.repeat_rows, expected);
    }
    let path = std::env::temp_dir().join(format!(
        "wxele-import-nested-print-titles-{}.xls",
        std::process::id()
    ));
    crate::formats::save(&mut doc, &path).unwrap();
    let reopened = crate::formats::open(&path);
    std::fs::remove_file(&path).unwrap();
    let reopened = reopened.unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    let settings = super::xlsx::print_title_settings(&sheets[0], sheets, None).unwrap();
    assert_eq!(settings.repeat_rows, "3:3");
}

fn unicode(data: &[u8], count: usize) -> Result<(String, usize)> {
    let flag = *data.first().ok_or("xls 名前文字列が短すぎます")?;
    if flag & !1 != 0 {
        return Err("xls 名前文字列のフラグが不正です".into());
    }
    let size = 1 + count * if flag == 1 { 2 } else { 1 };
    let bytes = data.get(1..size).ok_or("xls 名前文字列が切れています")?;
    let text = if flag == 1 {
        String::from_utf16(
            &bytes
                .chunks_exact(2)
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| "xls 名前のUTF-16が不正です")?
    } else {
        bytes.iter().map(|v| char::from(*v)).collect()
    };
    Ok((text, size))
}

fn name_text(bytes: &[u8]) -> Result<(String, usize)> {
    let count = *bytes.get(3).ok_or("xls 名前定義が短すぎます")? as usize;
    let (name, consumed) = unicode(
        bytes
            .get(14..)
            .ok_or("xls 名前定義のヘッダーが切れています")?,
        count,
    )?;
    Ok((name, 14 + consumed))
}

fn name_formula(bytes: &[u8], start: usize) -> Result<(usize, &[u8])> {
    let size = word(bytes, 4)? as usize;
    let tokens = bytes
        .get(start..start + size)
        .ok_or("xls 名前定義の式が切れています")?;
    Ok((word(bytes, 8)? as usize, tokens))
}

impl Globals {
    fn from_compiler(sheets: &[Sheet], compiler: &Compiler) -> Self {
        Self {
            sheets: sheets.iter().map(|sheet| sheet.name.clone()).collect(),
            books: vec![true],
            links: compiler
                .linked_sheets()
                .into_iter()
                .map(|sheet| (0, sheet as u16, sheet as u16))
                .collect(),
            names: Vec::new(),
        }
    }

    fn dynamic_formula(&self, tokens: &[u8], scope: usize) -> Result<String> {
        self.name_expression(tokens, Some(scope), false)
    }

    fn name_expression(
        &self,
        tokens: &[u8],
        scope: Option<usize>,
        qualify_local: bool,
    ) -> Result<String> {
        let mut remaining_names = (!qualify_local).then_some(MAX_PRINT_NAME_REFERENCES);
        let output_scope = if qualify_local { None } else { scope };
        let (formula, _) =
            self.decode_name_expression(tokens, scope, output_scope, &mut remaining_names)?;
        let areas = super::xlsx::defined_areas(&formula);
        if !qualify_local && !areas.iter().any(|area| is_title_function(area)) {
            return Err("xls 動的印刷範囲が不正です".into());
        }
        Ok(areas
            .into_iter()
            .map(|area| match range(area) {
                Some((1, left, 65_536, right)) => {
                    PrintRegion::Columns(left, right).reference(false)
                }
                Some((top, 1, bottom, 256)) => PrintRegion::Rows(top, bottom).reference(false),
                _ => area.to_owned(),
            })
            .collect::<Vec<_>>()
            .join(","))
    }

    fn decode_name_expression(
        &self,
        mut tokens: &[u8],
        scope: Option<usize>,
        output_scope: Option<usize>,
        remaining_names: &mut Option<usize>,
    ) -> Result<(String, u8)> {
        const ATOM: u8 = 8;
        let mut stack: Vec<(String, u8)> = Vec::new();
        while let Some((&op, tail)) = tokens.split_first() {
            tokens = tail;
            let take = |tokens: &mut &[u8], count| -> Result<Vec<u8>> {
                let bytes = tokens.get(..count).ok_or("xls 印刷数式が切れています")?;
                *tokens = &tokens[count..];
                Ok(bytes.to_vec())
            };
            match op {
                0x23 | 0x43 | 0x63 => {
                    let index = u32::from_le_bytes(take(&mut tokens, 4)?.try_into().unwrap());
                    let bytes = index
                        .checked_sub(1)
                        .and_then(|index| self.names.get(index as usize))
                        .ok_or("xls 名前定義の参照番号が範囲外です")?;
                    if word(bytes, 0)? & 0x20 != 0 {
                        return Err("組込み名を参照する名前定義には対応していません".into());
                    }
                    let (mut name, start) = name_text(bytes)?;
                    let (name_scope, definition) = name_formula(bytes, start)?;
                    let entry = if let Some(remaining) = remaining_names {
                        if word(bytes, 0)? & !1 != 0 || name_scope > self.sheets.len() {
                            return Err("xls 印刷数式の名前定義には対応していません".into());
                        }
                        *remaining = remaining
                            .checked_sub(1)
                            .ok_or("xls 印刷数式の名前参照が循環しているか複雑すぎます")?;
                        // References embedded into another scope must keep their own sheet.
                        self.decode_name_expression(
                            definition,
                            name_scope.checked_sub(1),
                            output_scope,
                            remaining_names,
                        )?
                    } else {
                        if name_scope > 0 && Some(name_scope - 1) != scope {
                            let sheet = self
                                .sheets
                                .get(name_scope - 1)
                                .ok_or("名前定義のシートが範囲外です")?;
                            name = format!("'{}'!{name}", sheet.replace('\'', "''"));
                        }
                        (name, ATOM)
                    };
                    stack.push(entry);
                }
                0x24 | 0x44 | 0x64 | 0x25 | 0x45 | 0x65 | 0x3a | 0x5a | 0x7a | 0x3b | 0x5b
                | 0x7b => {
                    let referenced_sheet = if matches!(op & 0x1f, 0x1a | 0x1b) {
                        self.sheet(word(&take(&mut tokens, 2)?, 0)?)?
                    } else {
                        scope
                            .or_else(|| remaining_names.is_none().then_some(0))
                            .ok_or("xls 印刷数式の参照先シートが不明です")?
                    };
                    let area = matches!(op & 0x1f, 5 | 0x1b);
                    let data = take(&mut tokens, if area { 8 } else { 4 })?;
                    let row = u32::from(word(&data, 0)?) + 1;
                    let first_col = word(&data, if area { 4 } else { 2 })?;
                    let col = u32::from(first_col) + 1;
                    let last_row = if area {
                        u32::from(word(&data, 2)?) + 1
                    } else {
                        row
                    };
                    let final_col = if area { word(&data, 6)? } else { first_col };
                    if (first_col | final_col) & 0xc000 != 0 {
                        return Err("相対参照のxls印刷名前は対応中です".into());
                    }
                    let last_col = u32::from(final_col) + 1;
                    let bounds = (row, col, last_row, last_col);
                    validate_area(bounds)?;
                    let mut reference = if (row, col) == (last_row, last_col) {
                        format!("${}${row}", column_heading(col, false))
                    } else {
                        PrintRegion::Cells(bounds).reference(true)
                    };
                    if Some(referenced_sheet) != output_scope {
                        let name = self
                            .sheets
                            .get(referenced_sheet)
                            .ok_or("xls 印刷数式の参照先シートが範囲外です")?;
                        reference = format!("'{}'!{reference}", name.replace('\'', "''"));
                    }
                    stack.push((reference, ATOM));
                }
                0x1c => {
                    let code = take(&mut tokens, 1)?[0];
                    let error = super::legacy::error_name(code)
                        .ok_or("xls 印刷数式に不正なエラー値があります")?;
                    stack.push((error.into(), ATOM));
                }
                0x1d => {
                    let value = match take(&mut tokens, 1)?[0] {
                        0 => "FALSE",
                        1 => "TRUE",
                        _ => return Err("xls 印刷数式に不正な論理値があります".into()),
                    };
                    stack.push((value.into(), ATOM));
                }
                0x1e => stack.push((word(&take(&mut tokens, 2)?, 0)?.to_string(), ATOM)),
                0x1f => {
                    let number = f64::from_le_bytes(take(&mut tokens, 8)?.try_into().unwrap());
                    if !number.is_finite() {
                        return Err("xls 印刷数式に不正な数値があります".into());
                    }
                    let precedence = if number.is_sign_negative() { 7 } else { ATOM };
                    stack.push((number.to_string(), precedence));
                }
                0x16 => stack.push((String::new(), ATOM)),
                0x17 => {
                    let count = usize::from(take(&mut tokens, 1)?[0]);
                    let (text, consumed) = unicode(tokens, count)?;
                    tokens = &tokens[consumed..];
                    stack.push((format!("\"{}\"", text.replace('"', "\"\"")), ATOM));
                }
                0x03..=0x0e | 0x10 | 0x11 => {
                    let (right, right_precedence) =
                        stack.pop().ok_or("xls 印刷数式の引数が不足しています")?;
                    let (left, left_precedence) =
                        stack.pop().ok_or("xls 印刷数式の引数が不足しています")?;
                    let (operator, precedence) = match op {
                        0x03 => ("+", 3),
                        0x04 => ("-", 3),
                        0x05 => ("*", 4),
                        0x06 => ("/", 4),
                        0x07 => ("^", 5),
                        0x08 => ("&", 2),
                        0x09 => ("<", 1),
                        0x0a => ("<=", 1),
                        0x0b => ("=", 1),
                        0x0c => (">=", 1),
                        0x0d => (">", 1),
                        0x0e => ("<>", 1),
                        0x10 => (",", 0),
                        _ => (":", 0),
                    };
                    let left = if left_precedence < precedence {
                        format!("({left})")
                    } else {
                        left
                    };
                    let right = if precedence != 0 && right_precedence <= precedence {
                        format!("({right})")
                    } else {
                        right
                    };
                    stack.push((format!("{left}{operator}{right}"), precedence));
                }
                0x12..=0x14 => {
                    let (value, precedence) = stack
                        .last_mut()
                        .ok_or("xls 印刷数式の引数が不足しています")?;
                    let unary_precedence = if op == 0x14 { 6 } else { 7 };
                    if *precedence < unary_precedence {
                        *value = format!("({value})");
                    }
                    match op {
                        0x12 => value.insert(0, '+'),
                        0x13 => value.insert(0, '-'),
                        _ => value.push('%'),
                    }
                    *precedence = unary_precedence;
                }
                0x15 => {}
                0x19 => {
                    let attribute = take(&mut tokens, 3)?;
                    match attribute[0] {
                        0x01 | 0x40 | 0x41 => {}
                        // BIFF stores both branches in RPN. These offsets are for evaluation.
                        0x02 | 0x08
                            if usize::from(word(&attribute, 1)?)
                                + usize::from(attribute[0] == 0x08)
                                <= tokens.len() => {}
                        0x10 => {
                            let (argument, precedence) = stack
                                .last_mut()
                                .ok_or("xls 印刷数式の引数が不足しています")?;
                            *argument = format!("SUM({argument})");
                            *precedence = ATOM;
                        }
                        _ => return Err("このxls印刷名前の数式属性は対応中です".into()),
                    }
                }
                0x21 | 0x41 | 0x61 | 0x22 | 0x42 | 0x62 => {
                    let variable = op & 0x1f == 2;
                    let variable_count = if variable {
                        Some(take(&mut tokens, 1)?[0])
                    } else {
                        None
                    };
                    let function = word(&take(&mut tokens, 2)?, 0)?;
                    let name = match (variable, function) {
                        (true, 0) => "COUNT",
                        (true, 1) if matches!(variable_count, Some(2 | 3)) => "IF",
                        (false, 2) => "ISNA",
                        (false, 3) => "ISERROR",
                        (true, 4) => "SUM",
                        (true, 5) => "AVERAGE",
                        (true, 6) => "MIN",
                        (true, 7) => "MAX",
                        (true, 8) => "ROW",
                        (true, 9) => "COLUMN",
                        (false, 10) => "NA",
                        (false, 20) => "SQRT",
                        (false, 24) => "ABS",
                        (false, 25) => "INT",
                        (false, 26) => "SIGN",
                        (false, 27) => "ROUND",
                        (true, 29) => "INDEX",
                        (false, 31) => "MID",
                        (false, 32) => "LEN",
                        (false, 34) => "TRUE",
                        (false, 35) => "FALSE",
                        (true, 36) => "AND",
                        (true, 37) => "OR",
                        (false, 38) => "NOT",
                        (false, 39) => "MOD",
                        (true, 64) if matches!(variable_count, Some(2 | 3)) => "MATCH",
                        (false, 76) => "ROWS",
                        (false, 77) => "COLUMNS",
                        (true, 78) => "OFFSET",
                        (true, 101) if matches!(variable_count, Some(3 | 4)) => "HLOOKUP",
                        (true, 102) if matches!(variable_count, Some(3 | 4)) => "VLOOKUP",
                        (true, 115) if matches!(variable_count, Some(1 | 2)) => "LEFT",
                        (true, 116) if matches!(variable_count, Some(1 | 2)) => "RIGHT",
                        (false, 117) => "EXACT",
                        (false, 119) => "REPLACE",
                        (false, 126) => "ISERR",
                        (false, 127) => "ISTEXT",
                        (false, 128) => "ISNUMBER",
                        (false, 129) => "ISBLANK",
                        (true, 169) => "COUNTA",
                        (true, 183) => "PRODUCT",
                        (true, 197) => "TRUNC",
                        (false, 198) => "ISLOGICAL",
                        (false, 212) => "ROUNDUP",
                        (false, 213) => "ROUNDDOWN",
                        (true, 227) => "MEDIAN",
                        (false, 285) => "FLOOR",
                        (false, 288) => "CEILING",
                        (false, 337) => "POWER",
                        (true, 344) => "SUBTOTAL",
                        (true, 345) if matches!(variable_count, Some(2 | 3)) => "SUMIF",
                        (false, 346) => "COUNTIF",
                        (false, 347) => "COUNTBLANK",
                        _ => return Err("このxls印刷名前の関数は対応中です".into()),
                    };
                    let count = variable_count.unwrap_or(match function {
                        10 | 34 | 35 => 0,
                        27 | 39 | 117 | 212 | 213 | 285 | 288 | 337 | 346 => 2,
                        31 => 3,
                        119 => 4,
                        _ => 1,
                    });
                    let index = stack
                        .len()
                        .checked_sub(usize::from(count))
                        .ok_or("xls 印刷数式の引数が不足しています")?;
                    let mut arguments: Vec<_> = stack
                        .split_off(index)
                        .into_iter()
                        .map(|(argument, _)| argument)
                        .collect();
                    if matches!(name, "COUNT" | "COUNTA" | "INDEX" | "OFFSET") {
                        let reference_count = if matches!(name, "INDEX" | "OFFSET") {
                            1
                        } else {
                            arguments.len()
                        };
                        for argument in arguments.iter_mut().take(reference_count) {
                            let members = super::xlsx::defined_areas(argument);
                            let union = members.len() > 1;
                            let restored = members
                                .into_iter()
                                .map(|member| {
                                    let (qualifier, reference) = member.rsplit_once('!').map_or(
                                        ("", member),
                                        |(sheet, reference)| {
                                            (&member[..sheet.len() + 1], reference)
                                        },
                                    );
                                    let region = match range(reference) {
                                        Some((1, left, 65_536, right)) => {
                                            PrintRegion::Columns(left, right)
                                        }
                                        Some((top, 1, bottom, 256)) => {
                                            PrintRegion::Rows(top, bottom)
                                        }
                                        _ => return member.to_owned(),
                                    };
                                    format!("{qualifier}{}", region.reference(true))
                                })
                                .collect::<Vec<_>>()
                                .join(",");
                            *argument = if name == "INDEX" && union {
                                format!("({restored})")
                            } else {
                                restored
                            };
                        }
                    }
                    stack.push((format!("{name}({})", arguments.join(",")), ATOM));
                }
                _ => return Err("このxls印刷名前の数式形式は対応中です".into()),
            }
            if stack.len() > 40 {
                return Err("xls 印刷数式のスタックが大きすぎます".into());
            }
        }
        if stack.len() != 1 {
            return Err("xls 動的印刷範囲が不正です".into());
        }
        Ok(stack.pop().unwrap())
    }
    fn parse(data: &[u8]) -> Result<Self> {
        let mut records: Vec<(u16, Vec<u8>)> = vec![];
        let mut continuation: Option<usize> = None;
        let mut at = 0;
        loop {
            let (id, payload) = next(data, &mut at)?;
            if id == 0xa {
                break;
            }
            if id == 0x3c {
                if let Some(index) = continuation {
                    let bytes: &mut Vec<u8> = &mut records[index].1;
                    if bytes.len() + payload.len() > 512 * 1024 {
                        return Err("xls 名前/参照表が大きすぎます".into());
                    }
                    bytes.extend(payload);
                }
            } else {
                continuation = None;
                if matches!(id, 0x85 | 0x1ae | 0x17 | 0x18) {
                    records.push((id, payload.to_vec()));
                    if matches!(id, 0x17 | 0x18) {
                        continuation = Some(records.len() - 1);
                    }
                }
            }
        }
        let mut g = Self {
            sheets: vec![],
            books: vec![],
            links: vec![],
            names: vec![],
        };
        for (id, b) in records {
            match id {
                0x85 => {
                    let count = *b.get(6).ok_or("xls シート名が短すぎます")? as usize;
                    g.sheets
                        .push(unicode(b.get(7..).ok_or("xls シート名がありません")?, count)?.0);
                }
                0x1ae => g.books.push(word(&b, 2)? == 0x0401),
                0x17 => {
                    let count = word(&b, 0)? as usize;
                    if b.len() != 2 + count * 6 {
                        return Err("xls シート参照表の件数が不正です".into());
                    }
                    for v in b[2..].chunks_exact(6) {
                        g.links
                            .push((word(v, 0)? as usize, word(v, 2)?, word(v, 4)?));
                    }
                }
                0x18 => g.names.push(b),
                _ => (),
            }
        }
        Ok(g)
    }
    fn sheet(&self, index: u16) -> Result<usize> {
        let &(book, first, last) = self
            .links
            .get(index as usize)
            .ok_or("xls 印刷名前のシート参照が範囲外です")?;
        if self.books.get(book) != Some(&true) {
            return Err("外部ブックを参照するxls印刷範囲は対応中です".into());
        }
        if first != last || first > 32766 || first as usize >= self.sheets.len() {
            return Err("複数/無効シートを参照するxls印刷範囲は対応中です".into());
        }
        Ok(first as usize)
    }
    fn areas(
        &self,
        mut tokens: &[u8],
        scope: Option<usize>,
        remaining_names: &mut usize,
    ) -> Result<Vec<(usize, PrintArea)>> {
        let mut stack: Vec<Vec<(usize, PrintArea)>> = vec![];
        while let Some((&op, tail)) = tokens.split_first() {
            tokens = tail;
            match op {
                0x24 | 0x44 | 0x64 | 0x25 | 0x45 | 0x65 | 0x3a | 0x5a | 0x7a | 0x3b | 0x5b
                | 0x7b => {
                    let area = matches!(op & 0x1f, 5 | 0x1b);
                    let external_index = matches!(op & 0x1f, 0x1a | 0x1b);
                    let prefix = if external_index { 2 } else { 0 };
                    let len = prefix + if area { 8 } else { 4 };
                    let v = tokens
                        .get(..len)
                        .ok_or("xls 印刷範囲トークンが切れています")?;
                    tokens = &tokens[len..];
                    let sheet = if external_index {
                        self.sheet(word(v, 0)?)?
                    } else {
                        scope.ok_or("xls 印刷範囲の参照先シートが不明です")?
                    };
                    let v = &v[prefix..];
                    let (r1, r2, c1, c2) = if area {
                        (word(v, 0)?, word(v, 2)?, word(v, 4)?, word(v, 6)?)
                    } else {
                        let r = word(v, 0)?;
                        let c = word(v, 2)?;
                        (r, r, c, c)
                    };
                    if (c1 | c2) & 0xc000 != 0 {
                        return Err("相対参照のxls印刷名前は対応中です".into());
                    }
                    let a = (
                        u32::from(r1) + 1,
                        u32::from(c1) + 1,
                        u32::from(r2) + 1,
                        u32::from(c2) + 1,
                    );
                    validate_area(a)?;
                    stack.push(vec![(sheet, a)]);
                }
                0x23 | 0x43 | 0x63 => {
                    let (index, rest) = tokens
                        .split_first_chunk::<4>()
                        .ok_or("xls 印刷範囲の名前参照が切れています")?;
                    tokens = rest;
                    let index = u32::from_le_bytes(*index).wrapping_sub(1) as usize;
                    let bytes = self
                        .names
                        .get(index)
                        .ok_or("xls 印刷範囲の名前参照が範囲外です")?;
                    if word(bytes, 0)? & 0x2e != 0 {
                        return Err("xls 印刷範囲が通常の名前定義以外を参照しています".into());
                    }
                    let (_, start) = name_text(bytes)?;
                    let (definition_scope, definition) = name_formula(bytes, start)?;
                    let definition_scope = definition_scope.checked_sub(1);
                    if definition_scope.is_some() && scope.is_some() && definition_scope != scope {
                        return Err("xls 印刷範囲が別シートの名前定義を参照しています".into());
                    }
                    *remaining_names = remaining_names
                        .checked_sub(1)
                        .ok_or("xls 印刷範囲の名前参照が循環しているか複雑すぎます")?;
                    let areas = self.areas(definition, definition_scope, remaining_names)?;
                    if let Some(scope) = definition_scope
                        && areas.iter().any(|&(sheet, _)| sheet != scope)
                    {
                        return Err("xls 名前定義が別シートを参照しています".into());
                    }
                    stack.push(areas);
                }
                0x0f => {
                    let right = stack.pop().ok_or("xls 印刷範囲の交差が不正です")?;
                    let left = stack.last_mut().ok_or("xls 印刷範囲の交差が不正です")?;
                    *left = intersect_print_areas(left, &right)?;
                }
                0x10 => {
                    let right = stack.pop().ok_or("xls 印刷範囲の和集合が不正です")?;
                    let left = stack.last_mut().ok_or("xls 印刷範囲の和集合が不正です")?;
                    if left.len() + right.len() > MAX_RESOLVED_PRINT_AREAS {
                        return Err("xls 印刷範囲は128領域までです".into());
                    }
                    left.extend(right);
                }
                0x11 => {
                    let right = stack.pop().ok_or("xls 印刷範囲の両端が不正です")?;
                    let left = stack.last_mut().ok_or("xls 印刷範囲の両端が不正です")?;
                    let (sheet, (mut top, mut start, mut bottom, mut end)) = left[0];
                    for &(index, (r1, c1, r2, c2)) in left.iter().chain(&right) {
                        if index != sheet {
                            return Err("xls 印刷範囲の両端は同じシート内で指定してください".into());
                        }
                        (top, start, bottom, end) =
                            (top.min(r1), start.min(c1), bottom.max(r2), end.max(c2));
                    }
                    *left = vec![(sheet, (top, start, bottom, end))];
                }
                0x15 => {
                    if stack.is_empty() {
                        return Err("xls 印刷名前の括弧が不正です".into());
                    }
                }
                0x29 | 0x49 | 0x69 => {
                    let len = word(tokens, 0)? as usize;
                    if tokens.len() < len + 2 {
                        return Err("xls 印刷名前のメモリ式が切れています".into());
                    }
                    tokens = &tokens[2..];
                }
                0x26 | 0x46 | 0x66 | 0x28 | 0x48 | 0x68 => {
                    // Memory tokens precede the reference expression. Evaluate its
                    // operands directly instead of relying on the cached ranges.
                    let len = word(tokens, 4)? as usize;
                    if tokens.len() < len + 6 {
                        return Err("xls 印刷名前のメモリ式が切れています".into());
                    }
                    tokens = &tokens[6..];
                }
                0x19 => {
                    let bytes = tokens.get(..3).ok_or("xls 印刷名前の属性が切れています")?;
                    if !matches!(bytes[0], 0x01 | 0x40 | 0x41) {
                        return Err("計算を伴うxls印刷名前は対応中です".into());
                    }
                    tokens = &tokens[3..];
                }
                _ => return Err("このxls印刷名前の数式形式は対応中です".into()),
            }
            if stack.len() > 40 {
                return Err("xls 印刷名前のスタックが大きすぎます".into());
            }
        }
        if stack.len() != 1 {
            return Err("xls 印刷名前の数式スタックが不正です".into());
        }
        Ok(stack.pop().unwrap())
    }
}
// The writer emits user names before built-in print names. Input files
// may interleave them, so translate one-based BIFF indexes on import.
pub(super) fn user_name_indexes(data: &[u8]) -> Result<Vec<u32>> {
    let globals = Globals::parse(data)?;
    let mut index = 0;
    let mut map = vec![0];
    for bytes in &globals.names {
        if word(bytes, 0)? & 0x20 == 0 {
            index += 1;
            map.push(index);
        } else {
            map.push(0);
        }
    }
    Ok(map)
}

pub(super) fn read_defined_names(
    data: &[u8],
    metadata: &[(String, String)],
) -> Result<Vec<XlsDefinedName>> {
    let globals = Globals::parse(data)?;
    globals
        .names
        .iter()
        .enumerate()
        .filter_map(|(index, bytes)| {
            let flags = match word(bytes, 0) {
                Ok(flags) if flags & 0x20 != 0 => return None,
                result => result,
            };
            Some((|| {
                let flags = flags?;
                let (name, start) = name_text(bytes)?;
                let (scope, tokens) = name_formula(bytes, start)?;
                if scope > globals.sheets.len() {
                    return Err("xls 名前定義の適用シートが範囲外です".into());
                }
                let mut remaining_names = MAX_PRINT_NAME_REFERENCES;
                let formula = if flags & !1 != 0 {
                    None
                } else if matches!(tokens.first(), Some(0x23 | 0x43 | 0x63)) {
                    globals
                        .name_expression(tokens, scope.checked_sub(1), true)
                        .ok()
                } else if let Ok(areas) =
                    globals.areas(tokens, scope.checked_sub(1), &mut remaining_names)
                {
                    Some(
                        areas
                            .into_iter()
                            .map(|(sheet, area)| {
                                format!(
                                    "'{}'!{}",
                                    globals.sheets[sheet].replace('\'', "''"),
                                    PrintRegion::Cells(area).reference(true)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(","),
                    )
                } else if matches!(tokens, [0x1c, _]) {
                    super::legacy::error_name(tokens[1]).map(str::to_owned)
                } else if matches!(tokens.first(), Some(0x17 | 0x1d | 0x1e | 0x1f)) {
                    metadata
                        .get(index)
                        .filter(|(_, formula)| !formula.starts_with("Unsupported"))
                        .map(|(_, formula)| formula.clone())
                        .or_else(|| {
                            globals
                                .name_expression(tokens, scope.checked_sub(1), true)
                                .ok()
                        })
                } else {
                    globals
                        .name_expression(tokens, scope.checked_sub(1), true)
                        .ok()
                };
                Ok(XlsDefinedName {
                    name,
                    scope: scope.checked_sub(1),
                    formula,
                    hidden: flags & 1 != 0,
                })
            })())
        })
        .collect()
}

pub(super) fn read(data: &[u8], sheets: &mut [Sheet]) -> Result<()> {
    let globals = Globals::parse(data)?;
    let mut seen = std::collections::BTreeSet::new();
    for bytes in &globals.names {
        if word(bytes, 0)? & 0x20 == 0 {
            continue;
        }
        let (name, start) = name_text(bytes)?;
        let kind = match name.as_str() {
            "\u{6}" | "Print_Area" => 6,
            "\u{7}" | "Print_Titles" => 7,
            _ => continue,
        };
        let (scope, tokens) = name_formula(bytes, start)?;
        if tokens.is_empty() {
            continue;
        }
        let mut remaining_names = MAX_PRINT_NAME_REFERENCES;
        let areas = match globals.areas(tokens, scope.checked_sub(1), &mut remaining_names) {
            Ok(areas) => areas,
            Err(error) if scope > 0 => {
                let index = scope - 1;
                let formula = globals.dynamic_formula(tokens, index);
                if !seen.insert((index, kind)) {
                    return Err("xls 印刷名前が同じシートで重複しています".into());
                }
                let name = globals
                    .sheets
                    .get(index)
                    .ok_or("xls 印刷名前の適用シートが範囲外です")?;
                if let Some(sheet) = sheets.iter_mut().find(|sheet| &sheet.name == name) {
                    if kind == 6 {
                        if broken_print_name_reference(tokens) {
                            sheet.print.range = "#REF!".into();
                        } else {
                            match formula {
                                Ok(formula) => sheet.print.range = formula,
                                Err(_) => sheet.print.unsupported_legacy_print_range = Some(error),
                            }
                        }
                    } else {
                        if broken_print_name_reference(tokens) {
                            sheet.print.unsupported_print_titles.push("#REF!".into());
                            continue;
                        }
                        let formula = formula.map_err(|_| error.clone())?;
                        if let Some((rows, columns, _)) = super::xlsx::parse_print_titles(
                            &formula,
                            name,
                            &Element::new("definedNames"),
                            index,
                        ) {
                            let within_bounds = |value, columns, limit| {
                                print_title_ranges(value, columns).is_some_and(|ranges| {
                                    ranges.iter().all(|&(_, last)| last <= limit)
                                })
                            };
                            if !within_bounds(&rows, false, 65_536)
                                || !within_bounds(&columns, true, 256)
                            {
                                return Err("xls 繰り返し見出しがシート範囲外です".into());
                            }
                            sheet.print.repeat_rows = rows;
                            sheet.print.repeat_columns = columns;
                        }
                        sheet.print.print_title_formula = Some(formula);
                    }
                }
                continue;
            }
            Err(error) => return Err(error),
        };
        let index = if scope == 0 { areas[0].0 } else { scope - 1 };
        if kind == 6 && areas.iter().any(|(i, _)| *i != index) {
            return Err("xls 印刷名前の適用シートと参照先が一致しません".into());
        }
        if !seen.insert((index, kind)) {
            return Err("xls 印刷名前が同じシートで重複しています".into());
        }
        let name = globals
            .sheets
            .get(index)
            .ok_or("xls 印刷名前の適用シートが範囲外です")?;
        let Some(sheet) = sheets.iter_mut().find(|s| s.name == *name) else {
            continue;
        };
        if kind == 6 {
            let value = areas
                .into_iter()
                .map(|(_, area @ (a, b, z, d))| {
                    let region = if b == 1 && d == 256 {
                        PrintRegion::Rows(a, z)
                    } else if a == 1 && z == 65536 {
                        PrintRegion::Columns(b, d)
                    } else {
                        PrintRegion::Cells(area)
                    };
                    region.reference(false)
                })
                .collect::<Vec<_>>()
                .join(",");
            sheet_print_areas(&value, sheet)?;
            sheet.print.range = value;
        } else {
            let titles: Vec<_> = areas
                .into_iter()
                .map(|(source, area @ (top, left, bottom, right))| {
                    let region = match (left == 1 && right == 256, top == 1 && bottom == 65_536) {
                        (true, false) => PrintRegion::Rows(top, bottom),
                        (false, true) => PrintRegion::Columns(left, right),
                        _ => PrintRegion::Cells(area),
                    };
                    (source, region)
                })
                .collect();
            let mut rows = Vec::new();
            let mut cols = Vec::new();
            for &(source, title) in &titles {
                match title {
                    PrintRegion::Rows(top, bottom) if source == index => rows.push((top, bottom)),
                    PrintRegion::Columns(left, right) if source == index => {
                        cols.push((left, right))
                    }
                    _ => {
                        let formula = titles
                            .iter()
                            .map(|(source, region)| {
                                let source = globals
                                    .sheets
                                    .get(*source)
                                    .ok_or("xls 印刷見出しの参照先が範囲外です")?;
                                let quoted = source.replace('\'', "''");
                                Ok(format!("'{quoted}'!{}", region.reference(true)))
                            })
                            .collect::<Result<Vec<_>>>()?
                            .join(",");
                        sheet.print.unsupported_print_titles.push(formula);
                        break;
                    }
                }
            }
            if sheet.print.unsupported_print_titles.is_empty() {
                sheet.print.repeat_rows = print_title_text(merge_title_ranges(rows), false);
                sheet.print.repeat_columns = print_title_text(merge_title_ranges(cols), true);
            }
        }
    }
    Ok(())
}
