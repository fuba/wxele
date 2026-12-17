//! Atomic sheet renaming across cell formulas and supported OOXML reference sites.
use crate::{
    Result,
    formats::{self, Element, Node},
    model::*,
};
pub(crate) mod references;
mod uri;
use references::References;
pub(crate) fn namespace(e: &Element) -> bool {
    spreadsheet_vocabulary(e)
        || e.namespace_uri().is_some_and(|n| {
            n == "http://schemas.openxmlformats.org/drawingml/2006/chart"
                || n == "http://purl.oclc.org/ooxml/drawingml/chart"
                || n.starts_with("http://schemas.microsoft.com/office/spreadsheetml/")
                || n.starts_with("http://schemas.microsoft.com/office/drawing/")
                || n == "http://schemas.microsoft.com/office/excel/2006/main"
                || n == "urn:schemas-microsoft-com:office:excel"
        })
}
pub(crate) fn internal_relationship_location(relationship: &Element) -> Result<Option<String>> {
    if relationship.local() == "Relationship"
        && relationship.namespace_uri()
            == Some("http://schemas.openxmlformats.org/package/2006/relationships")
        && relationship
            .attr("Type")
            .is_some_and(|s| s.ends_with("/hyperlink"))
        && relationship.attr("TargetMode") != Some("External")
        && let Some(old) = relationship
            .attr("Target")
            .and_then(|s| s.strip_prefix('#'))
    {
        return uri::decode(old).map(Some);
    }
    Ok(None)
}

pub(crate) fn remap_hyperlink_relationship(
    relationship: &mut Element,
    remap: impl FnOnce(&str) -> Result<Option<String>>,
) -> Result<bool> {
    if let Some(decoded) = internal_relationship_location(relationship)? {
        if let Some(value) = remap(&decoded)?
            && value != decoded
        {
            relationship.set("Target", &format!("#{}", uri::encode(&value)));
            return Ok(true);
        }
    }
    Ok(false)
}

fn spreadsheet_vocabulary(element: &Element) -> bool {
    matches!(
        element.namespace_uri(),
        Some(formats::xlsx::NS | "http://purl.oclc.org/ooxml/spreadsheetml/main")
    )
}

pub(crate) fn xml(e: &mut Element, r: &References, new: Option<&str>) -> Result<bool> {
    let mut changed = false;
    if namespace(e) {
        if matches!(
            e.local(),
            "f" | "formula"
                | "formula1"
                | "formula2"
                | "calculatedColumnFormula"
                | "totalsRowFormula"
                | "FmlaLink"
                | "FmlaRange"
        ) || (e.local() == "definedName" && spreadsheet_vocabulary(e))
        {
            let old = e.text();
            let value = r.formula(&old)?;
            if old != value {
                if e.elements().next().is_some() {
                    return Err("子要素を含む数式のシート名変更は対応中です".into());
                }
                e.children.retain(|n| !matches!(n, Node::Text(_)));
                e.children.insert(0, Node::Text(value));
                changed = true;
            }
        }
        if matches!(e.local(), "worksheetSource" | "rangeSet")
            && e.attr("r:id").is_none()
            && e.attr("sheet").is_some_and(|s| r.is_old(s))
        {
            e.set(
                "sheet",
                new.ok_or("削除対象を参照するピボット/統合キャッシュの更新は対応中です")?,
            );
            changed = true;
        }
        if e.local() == "sheet"
            && spreadsheet_vocabulary(e)
            && e.attr("name").is_some_and(|s| r.is_old(s))
            && let Some(new) = new
        {
            e.set("name", new);
            changed = true;
        }
        let attr = if e.local() == "hyperlink" && e.attr("r:id").is_none() {
            Some("location")
        } else if e.local() == "cfvo" && e.attr("type") == Some("formula") {
            Some("val")
        } else {
            None
        };
        if let Some(attr) = attr
            && let Some(old) = e.attr(attr)
        {
            let value = r.formula(old)?;
            if value != old {
                e.set(attr, &value);
                changed = true;
            }
        }
    }
    changed |= remap_hyperlink_relationship(e, |target| r.formula(target).map(Some))?;
    for child in e.elements_mut() {
        changed |= xml(child, r, new)?;
    }
    formats::edit_hidden_chart_display_unit_label(e, |label| {
        changed |= xml(label, r, new)?;
        Ok(())
    })?;
    let label_namespace = formats::CHART_2012_NS;
    if r.is_deleting()
        && e.local() == "datalabelsRange"
        && e.namespace_uri() == Some(label_namespace)
        && e.child_ns("f", label_namespace)
            .is_some_and(|formula| formats::broken_chart_reference(&formula.text()))
        && e.child_ns("dlblRangeCache", label_namespace).is_some()
    {
        e.remove_ns("dlblRangeCache", label_namespace);
        changed = true;
    }
    if r.is_deleting()
        && namespace(e)
        && matches!(e.local(), "numRef" | "strRef" | "multiLvlStrRef")
        && e.child("f")
            .is_some_and(|f| formats::broken_chart_reference(&f.text()))
    {
        for cache in e
            .elements_mut()
            .filter(|e| matches!(e.local(), "numCache" | "strCache" | "multiLvlStrCache"))
        {
            cache.remove("pt");
            cache.remove("lvl");
            if let Some(count) = cache.child_mut("ptCount") {
                count.set("val", "0");
            }
            changed = true;
        }
    }
    Ok(changed)
}

#[test]
fn deleting_another_sheet_keeps_chart_caches_for_sheet_named_with_ref_error_text() {
    let mut package = formats::Package::default();
    package.parts.insert(
        "xl/charts/chart1.xml".into(),
        r#"
        <c:plotArea xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart">
          <c:lineChart><c:ser>
            <c:cat><c:strRef><c:f>'集計 #REF!'!$A$1</c:f>
              <c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>東京</c:v></c:pt></c:strCache>
            </c:strRef></c:cat>
            <c:val><c:numRef><c:f>'削除対象'!$B$1</c:f>
              <c:numCache><c:ptCount val="1"/><c:pt idx="0"><c:v>10</c:v></c:pt></c:numCache>
            </c:numRef></c:val>
          </c:ser></c:lineChart>
        </c:plotArea>
        "#
        .as_bytes()
        .to_vec(),
    );
    let mut chart = package.get("xl/charts/chart1.xml").unwrap();
    let names = ["グラフ".into(), "集計 #REF!".into(), "削除対象".into()];
    let refs = References::deleting(&names, 2, &[]);
    assert!(xml(&mut chart, &refs, None).unwrap());
    let series = chart.child("lineChart").unwrap().child("ser").unwrap();
    let labels = series.child("cat").unwrap().child("strRef").unwrap();
    assert_eq!(labels.child("f").unwrap().text(), "'集計 #REF!'!$A$1");
    let labels = labels.child("strCache").unwrap();
    assert_eq!(labels.child("ptCount").unwrap().attr("val"), Some("1"));
    assert_eq!(
        labels.child("pt").unwrap().child("v").unwrap().text(),
        "東京"
    );
    let numbers = series.child("val").unwrap().child("numRef").unwrap();
    assert_eq!(numbers.child("f").unwrap().text(), "#REF!");
    let numbers = numbers.child("numCache").unwrap();
    assert_eq!(numbers.child("ptCount").unwrap().attr("val"), Some("0"));
    assert!(numbers.child("pt").is_none());
}

#[test]
fn chart_cell_label_references_follow_sheet_rename_and_clear_cache_on_delete() {
    let mut root = Element::new("c15:datalabelsRange").with("xmlns:c15", formats::CHART_2012_NS);
    let mut formula = root.new_child("f");
    formula.children.push(Node::Text("'Data'!$A$1:$A$2".into()));
    root.push(formula);
    root.push(root.new_child("dlblRangeCache"));
    root.resolve_created_namespaces();
    let refs = References::new(
        ["Chart".into(), "Data".into()].into_iter(),
        "Data",
        "日本語",
    );
    assert!(xml(&mut root, &refs, Some("日本語")).unwrap());
    let formula = |root: &Element| root.child_ns("f", formats::CHART_2012_NS).unwrap().text();
    assert!(formula(&root).contains("日本語"));
    assert!(
        root.child_ns("dlblRangeCache", formats::CHART_2012_NS)
            .is_some()
    );
    let refs = References::deleting(&["Chart".into(), "日本語".into()], 1, &[]);
    assert!(xml(&mut root, &refs, None).unwrap());
    assert_eq!(formula(&root), "#REF!");
    assert!(
        root.child_ns("dlblRangeCache", formats::CHART_2012_NS)
            .is_none()
    );
}
fn name_valid(name: &str) -> bool {
    !name.is_empty()
        && name.encode_utf16().count() <= 31
        && !name.chars().any(char::is_control)
        && !name.contains(['[', ']', ':', '*', '?', '/', '\\'])
        && !name.starts_with('\'')
        && !name.ends_with('\'')
        && !name.eq_ignore_ascii_case("History")
}
fn threshold(t: &mut ConditionalThreshold, r: &References) -> Result<()> {
    if t.kind == "formula" {
        t.value = r.formula(&t.value)?;
    }
    Ok(())
}
pub(crate) fn rewrite_rule(rule: &mut ConditionalRule, refs: &References) -> Result<()> {
    for f in &mut rule.formulas {
        *f = refs.formula(f)?;
    }
    for c in [&mut rule.color_scale, &mut rule.original_color_scale]
        .into_iter()
        .flatten()
    {
        for t in &mut c.thresholds {
            threshold(t, refs)?;
        }
    }
    for b in [&mut rule.data_bar, &mut rule.original_data_bar]
        .into_iter()
        .flatten()
    {
        threshold(&mut b.minimum, refs)?;
        threshold(&mut b.maximum, refs)?;
    }
    fn fragment(e: &mut Element, r: &References) -> Result<()> {
        if e.namespace_uri().is_some() && !namespace(e) {
            return Ok(());
        }
        if !matches!(
            e.local(),
            "conditionalFormatting"
                | "cfRule"
                | "formula"
                | "f"
                | "iconSet"
                | "dataBar"
                | "colorScale"
                | "cfvo"
        ) {
            return Ok(());
        }
        if matches!(e.local(), "formula" | "f") {
            let value = r.formula(&e.text())?;
            e.children = vec![Node::Text(value)];
        }
        if e.local() == "cfvo"
            && e.attr("type") == Some("formula")
            && let Some(value) = e.attr("val")
        {
            let value = r.formula(value)?;
            e.set("val", &value);
        }
        for child in e.elements_mut() {
            fragment(child, r)?;
        }
        Ok(())
    }
    for raw in [&mut rule.source_rule, &mut rule.source_group]
        .into_iter()
        .flatten()
    {
        let mut root = formats::xml_for_structural_edit(raw)?;
        fragment(&mut root, refs)?;
        *raw = String::from_utf8(root.bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}
/// Returns false without changing the document when the name is already exact.
pub fn apply(doc: &mut Document, index: usize, new: &str) -> Result<bool> {
    if !name_valid(new) {
        return Err("シート名は31文字分以内（絵文字などは複数文字分）で、禁止文字・先頭末尾の引用符・予約名 History を避けてください".into());
    }
    let Content::Sheets(ss) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    let old = ss.get(index).ok_or("シートがありません")?.name.clone();
    if old == new {
        return Ok(false);
    }
    if ss
        .iter()
        .enumerate()
        .any(|(i, s)| i != index && sheet_names_match(&s.name, new))
    {
        return Err("同名のシートがあります".into());
    }
    formats::xlsx::ensure_workbook_structure_editable(doc)?;
    let refs = References::new(ss.iter().map(|s| s.name.clone()), &old, new);
    let package = doc.package.is_some()
        || !doc.xls_defined_names.is_empty()
        || ss.iter().any(|s| {
            !s.charts.is_empty()
                || s.conditional_rules
                    .iter()
                    .any(|r| r.source_rule.is_some() || r.source_group.is_some())
        });
    let mut next = if package {
        let materialized = formats::materialize_sheet_edit(doc)?;
        let mut p = materialized
            .package
            .as_deref()
            .ok_or("変更用パッケージがありません")?
            .clone();
        let old_part = match &materialized.content {
            Content::Sheets(sheets) => sheets[index].source_part.as_deref(),
            _ => None,
        };
        let parts = p
            .parts
            .keys()
            .filter(|n| {
                n.starts_with("xl/")
                    && !n.starts_with("xl/externalLinks/")
                    && (n.ends_with(".xml") || n.ends_with(".rels") || n.ends_with(".vml"))
            })
            .cloned()
            .collect::<Vec<_>>();
        for part in parts {
            let mut root = p.get(&part)?;
            let mut changed = xml(&mut root, &refs, Some(new))?;
            if root.local() == "pivotCacheDefinition"
                && namespace(&root)
                && let Some(source) = root
                    .child_mut("cacheSource")
                    .filter(|cache| cache.attr("type") == Some("worksheet"))
                    .and_then(|cache| cache.child_mut("worksheetSource"))
                && source.attr("sheet").is_some_and(|sheet| refs.is_old(sheet))
                && let (Some(id), Some(old_part)) = (source.attr("r:id"), old_part)
                && formats::pivot_cache::linked_worksheet_part(&p, &part, id).as_deref()
                    == Some(old_part)
            {
                source.set("sheet", new);
                changed = true;
            }
            if changed {
                p.put(&part, &root);
            }
        }
        formats::reload_sheet_edit(&materialized, p)?
    } else {
        let mut next = doc.clone();
        let Content::Sheets(ss) = &mut next.content else {
            unreachable!()
        };
        for s in ss.iter_mut() {
            formats::remap_xls_locations(&mut s.xls_hyperlinks, |location| {
                let body = location.strip_prefix('#').unwrap_or(location);
                let Some((sheet, address)) = split_sheet_reference(body) else { return Ok(None) };
                if !refs.is_old(&sheet) { return Ok(None); }
                let prefix = &location[..location.len() - body.len()];
                Ok(Some(format!("{prefix}'{}'!{address}", new.replace('\'', "''"))))
            })?;
            if !s.print.range.is_empty() {
                s.print.range = refs.formula(&s.print.range)?;
            }
            if let Some(formula) = &mut s.print.print_title_formula {
                *formula = refs.formula(formula)?;
            }
            for formula in &mut s.print.unsupported_print_titles {
                *formula = refs.formula(formula)?;
            }
            for cell in s.cells.values_mut() {
                if cell.input.starts_with('=') {
                    cell.input = refs.formula(&cell.input)?;
                }
            }
            for rule in &mut s.conditional_rules {
                rewrite_rule(rule, &refs)?;
            }
        }
        ss[index].name = new.into();
        next
    };
    if doc.active_sheet_name.as_deref() == Some(&old) {
        next.active_sheet_name = Some(new.into());
    }
    if doc.first_sheet_name.as_deref() == Some(&old) {
        next.first_sheet_name = Some(new.into());
    }
    next.dirty = true;
    next.recalculate();
    *doc = next;
    Ok(true)
}
