mod worksheet;
pub(crate) use worksheet::duplicate_sheet;
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const T: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const P: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

struct Owner {
    sheet: usize,
    worksheet: String,
    relation: String,
    drawing: String,
    charts: Vec<(String, String)>,
}
fn relations(package: &Package, part: &str) -> Result<Option<Element>> {
    let name = relpath(part);
    if !package.parts.contains_key(&name) {
        return Ok(None);
    }
    let xml = package.get(&name)?;
    if xml.namespace_uri() != Some(P) {
        return Err("描画の関連情報の名前空間は未対応です".into());
    }
    let mut ids = BTreeSet::new();
    for relation in xml
        .elements()
        .filter(|node| node.namespace_uri() == Some(P) && node.local() == "Relationship")
    {
        let id = relation.attr("Id").ok_or("関連情報の識別子がありません")?;
        if !ids.insert(id.to_owned()) {
            return Err("関連情報の識別子が重複しています".into());
        }
    }
    Ok(Some(xml))
}
fn owners(doc: &Document, package: &Package) -> Result<Vec<Owner>> {
    let Content::Sheets(sheets) = &doc.content else {
        return Ok(vec![]);
    };
    let mut owners = Vec::new();
    for (sheet, data) in sheets.iter().enumerate() {
        let Some(worksheet) = data.source_part.as_deref() else {
            continue;
        };
        let root = package.get(worksheet)?;
        let drawings = root
            .elements()
            .filter(|node| {
                node.local() == "drawing" && node.namespace_uri() == root.namespace_uri()
            })
            .collect::<Vec<_>>();
        if drawings.len() > 1 {
            return Err("シートの描画参照が重複しています".into());
        }
        let Some(drawing) = drawings.first() else {
            continue;
        };
        let relation = drawing
            .attr("r:id")
            .ok_or("シートの描画参照がありません")?
            .to_owned();
        let relationships = relations(package, worksheet)?.ok_or("描画の関連情報がありません")?;
        let entry = relationships
            .elements()
            .find(|node| node.namespace_uri() == Some(P) && node.attr("Id") == Some(&relation))
            .ok_or("描画の関連情報がありません")?;
        if entry.attr("Type") != Some(&format!("{R}/drawing"))
            || entry.attr("TargetMode") == Some("External")
        {
            return Err("この描画の参照形式には対応していません".into());
        }
        let drawing = resolve_part(worksheet, entry.attr("Target").ok_or("描画先がありません")?)?;
        let mut charts = Vec::new();
        if let Some(relationships) = relations(package, &drawing)? {
            for entry in relationships.elements().filter(|node| {
                node.namespace_uri() == Some(P)
                    && node.attr("Type") == Some(&format!("{R}/chart"))
                    && node.attr("TargetMode") != Some("External")
            }) {
                charts.push((
                    entry.attr("Id").unwrap().to_owned(),
                    resolve_part(
                        &drawing,
                        entry.attr("Target").ok_or("チャートの参照先がありません")?,
                    )?,
                ));
            }
        }
        owners.push(Owner {
            sheet,
            worksheet: worksheet.into(),
            relation,
            drawing,
            charts,
        });
    }
    Ok(owners)
}
fn unique_part(package: &Package, original: &str) -> Result<String> {
    let (directory, filename) = original
        .rsplit_once('/')
        .map_or(("", original), |(directory, filename)| {
            (directory, filename)
        });
    let (basename, extension) = filename
        .rsplit_once('.')
        .map_or((filename, String::new()), |(stem, extension)| {
            (stem, format!(".{extension}"))
        });
    let stem = if directory.is_empty() {
        basename.to_owned()
    } else {
        format!("{directory}/{basename}")
    };
    let types = package.get("[Content_Types].xml")?;
    (1..=1_000_000)
        .map(|index| format!("{stem}-wxele-owned-{index}{extension}"))
        .find(|part| {
            !package.parts.contains_key(part)
                && !package.parts.contains_key(&relpath(part))
                && !types
                    .elements()
                    .any(|entry| entry.attr("PartName") == Some(&format!("/{part}")))
        })
        .ok_or_else(|| "描画の複製先を確保できません".into())
}
fn copy_type(package: &mut Package, source: &str, target: &str) -> Result<()> {
    let mut types = package.get("[Content_Types].xml")?;
    let original_type = types
        .elements()
        .find(|entry| {
            entry.namespace_uri() == Some(T)
                && entry.local() == "Override"
                && entry.attr("PartName") == Some(&format!("/{source}"))
        })
        .cloned();
    if let Some(mut entry) = original_type {
        entry.set("PartName", &format!("/{target}"));
        types.push(entry);
        package.put("[Content_Types].xml", &types);
    } else if !source.rsplit_once('.').is_some_and(|(_, extension)| {
        types.elements().any(|entry| {
            entry.namespace_uri() == Some(T)
                && entry.local() == "Default"
                && entry
                    .attr("Extension")
                    .is_some_and(|declared| declared.eq_ignore_ascii_case(extension))
        })
    }) {
        return Err("複製する描画パーツの種類が不明です".into());
    }
    Ok(())
}
fn chart_asset(kind: &str) -> bool {
    [
        "chart",
        "chartStyle",
        "chartColorStyle",
        "image",
        "package",
        "printerSettings",
        "themeOverride",
        "chartUserShapes",
    ]
    .iter()
    .any(|suffix| kind.ends_with(&format!("/{suffix}")))
}
fn copy_part(
    package: &mut Package,
    source: &str,
    dependencies: bool,
    copied: &mut BTreeMap<String, String>,
    depth: usize,
) -> Result<String> {
    if let Some(target) = copied.get(source) {
        return Ok(target.clone());
    }
    if depth >= 64 {
        return Err("描画パーツの依存関係が深すぎます".into());
    }
    if copied.len() >= 10_000 {
        return Err("描画パーツの依存関係が多すぎます".into());
    }
    let target = unique_part(package, source)?;
    let bytes = package
        .parts
        .get(source)
        .ok_or("複製元の描画パーツがありません")?
        .clone();
    package.parts.insert(target.clone(), bytes);
    copy_type(package, source, &target)?;
    copied.insert(source.into(), target.clone());
    if let Some(mut relationships) = relations(package, source)? {
        for entry in relationships
            .elements_mut()
            .filter(|entry| entry.namespace_uri() == Some(P) && entry.local() == "Relationship")
        {
            if entry.attr("TargetMode") == Some("External") {
                continue;
            }
            let original = resolve_part(
                source,
                entry
                    .attr("Target")
                    .ok_or("関連パーツの参照先がありません")?,
            )?;
            let referenced = if dependencies && entry.attr("Type").is_some_and(chart_asset) {
                copy_part(package, &original, true, copied, depth + 1)?
            } else {
                original
            };
            entry.set("Target", &format!("/{referenced}"));
        }
        package.put(&relpath(&target), &relationships);
    }
    Ok(target)
}
fn rewire(package: &mut Package, owner: &str, id: &str, target: &str) -> Result<()> {
    let mut relationships = relations(package, owner)?.ok_or("関連情報がありません")?;
    let relation = relationships
        .elements_mut()
        .find(|entry| entry.namespace_uri() == Some(P) && entry.attr("Id") == Some(id))
        .ok_or("関連情報がありません")?;
    relation.set("Target", &format!("/{target}"));
    package.put(&relpath(owner), &relationships);
    Ok(())
}

fn repeated_chart_parts(sheet: &Sheet) -> bool {
    let mut parts = BTreeSet::new();
    sheet
        .charts
        .iter()
        .chain(sheet.grouped_charts.iter().map(|member| &member.chart))
        .filter_map(|chart| chart.source_part.as_deref())
        .any(|part| !parts.insert(part))
}

fn chart_paths(node: &Element, path: &mut Vec<usize>, output: &mut Vec<Vec<usize>>) -> Result<()> {
    if path.len() > 64 {
        return Err("描画の入れ子が深すぎます".into());
    }
    if node.namespace_uri() == Some(crate::chart_names::C) && node.local() == "chart" {
        output.push(path.clone());
        return Ok(());
    }
    for (index, child) in node.children.iter().enumerate() {
        if let Node::Element(child) = child {
            path.push(index);
            chart_paths(child, path, output)?;
            path.pop();
        }
    }
    Ok(())
}
fn at_path<'a>(node: &'a mut Element, path: &[usize]) -> Result<&'a mut Element> {
    let Some((&index, rest)) = path.split_first() else {
        return Ok(node);
    };
    let Some(Node::Element(child)) = node.children.get_mut(index) else {
        return Err("グラフの配置を照合できません".into());
    };
    at_path(child, rest)
}
fn isolate_local(package: &mut Package, owner: &Owner, sheet: &mut Sheet) -> Result<()> {
    if !repeated_chart_parts(sheet) {
        return Ok(());
    }
    let mut drawing = package.get(&owner.drawing)?;
    let mut relationships =
        relations(package, &owner.drawing)?.ok_or("描画の関連情報がありません")?;
    let mut seen = BTreeSet::new();
    for (z_order, anchor) in drawing.elements_mut().enumerate() {
        let grouped = anchor.child("grpSp").is_some();
        let mut models = if grouped {
            let mut members = sheet
                .grouped_charts
                .iter_mut()
                .filter(|member| member.chart.z_order == z_order as u32)
                .collect::<Vec<_>>();
            members.sort_by_key(|member| member.order);
            members
                .into_iter()
                .map(|member| &mut member.chart)
                .collect::<Vec<_>>()
        } else {
            sheet
                .charts
                .iter_mut()
                .filter(|chart| chart.z_order == z_order as u32)
                .collect::<Vec<_>>()
        };
        let mut paths = Vec::new();
        chart_paths(anchor, &mut Vec::new(), &mut paths)?;
        if paths.len() != models.len() {
            return Err("共有グラフの配置と読み取り結果が一致しません".into());
        }
        for (path, chart) in paths.iter().zip(models.iter_mut()) {
            let node = at_path(anchor, path)?;
            let id = node.attr("r:id").ok_or("グラフの描画参照がありません")?;
            let relation = relationships
                .elements()
                .find(|entry| entry.namespace_uri() == Some(P) && entry.attr("Id") == Some(id))
                .ok_or("グラフの関連情報がありません")?
                .clone();
            if relation.attr("Type") != Some(&format!("{R}/chart"))
                || relation.attr("TargetMode") == Some("External")
            {
                return Err("このグラフの参照形式には対応していません".into());
            }
            let source = resolve_part(
                &owner.drawing,
                relation
                    .attr("Target")
                    .ok_or("グラフの参照先がありません")?,
            )?;
            if chart.source_part.as_deref() != Some(source.as_str()) {
                return Err("共有グラフの参照先を照合できません".into());
            }
            if seen.insert(source.clone()) {
                continue;
            }
            let target = copy_part(package, &source, true, &mut BTreeMap::new(), 0)?;
            let new_id = (1..=1_000_000)
                .map(|index| format!("wxeleOwnedChart{index}"))
                .find(|id| {
                    !relationships
                        .elements()
                        .any(|entry| entry.attr("Id") == Some(id))
                })
                .ok_or("グラフの参照IDを確保できません")?;
            let mut relation = relation;
            relation.set("Id", &new_id);
            relation.set("Target", &format!("/{target}"));
            relationships.push(relation);
            node.set("r:id", &new_id);
            let mut xml = match chart.source_xml.as_deref() {
                Some(bytes) => super::xml::parse(bytes)?,
                None => package.get(&target)?,
            };
            if xml.namespace_uri() != Some(crate::chart_names::C) {
                return Err("グラフの元データの名前空間は未対応です".into());
            }
            if chart.id.is_empty() {
                chart.id = source;
            }
            super::charts::set_chart_identity(&mut xml, &chart.id);
            package.put(&target, &xml);
            chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
            chart.source_part = Some(target);
            chart.resolved_source_xml = None;
            chart.resolved_source_origin = None;
        }
    }
    if repeated_chart_parts(sheet) {
        return Err("共有グラフの全配置を照合できません".into());
    }
    package.put(&owner.drawing, &drawing);
    package.put(&relpath(&owner.drawing), &relationships);
    Ok(())
}

/// Split shared drawings and mutable chart resources before pending edits are
/// written, so each worksheet retains its own geometry, names, and formatting.
pub(crate) fn isolate(doc: &Document) -> Result<Option<Document>> {
    let Some(original) = doc.package.as_deref() else {
        return Ok(None);
    };
    let mut owners = owners(doc, original)?;
    let mut drawings = BTreeMap::<String, BTreeSet<usize>>::new();
    let mut charts = BTreeMap::<String, BTreeSet<usize>>::new();
    for owner in &owners {
        drawings
            .entry(owner.drawing.clone())
            .or_default()
            .insert(owner.sheet);
        for (_, chart) in &owner.charts {
            charts.entry(chart.clone()).or_default().insert(owner.sheet);
        }
    }
    if !drawings
        .values()
        .chain(charts.values())
        .any(|owners| owners.len() > 1)
        && !matches!(&doc.content, Content::Sheets(sheets) if sheets.iter().any(repeated_chart_parts))
    {
        return Ok(None);
    }
    let mut package = original.clone();
    let mut next = doc.clone();
    let Content::Sheets(sheets) = &mut next.content else {
        return Ok(None);
    };
    for owner in &mut owners {
        if drawings[&owner.drawing].first() != Some(&owner.sheet) {
            let copied = copy_part(&mut package, &owner.drawing, false, &mut BTreeMap::new(), 0)?;
            rewire(&mut package, &owner.worksheet, &owner.relation, &copied)?;
            owner.drawing = copied;
        }
        let mut copied = BTreeMap::new();
        for (id, chart) in &owner.charts {
            if charts[chart].first() != Some(&owner.sheet) {
                let target = copy_part(&mut package, chart, true, &mut copied, 0)?;
                rewire(&mut package, &owner.drawing, id, &target)?;
            }
        }
        let sheet = &mut sheets[owner.sheet];
        for chart in sheet.charts.iter_mut().chain(
            sheet
                .grouped_charts
                .iter_mut()
                .map(|member| &mut member.chart),
        ) {
            if let Some((source, target)) = chart.source_part.as_ref().and_then(|part| {
                copied
                    .get(part)
                    .map(|target| (part.clone(), target.clone()))
            }) {
                if chart.id.is_empty() || chart.id == source {
                    let mut xml = match chart.source_xml.as_deref() {
                        Some(bytes) => super::xml::parse(bytes)?,
                        None => package.get(&target)?,
                    };
                    if xml.namespace_uri() != Some(crate::chart_names::C) {
                        return Err("グラフの元データの名前空間は未対応です".into());
                    }
                    let id = if chart.id.is_empty() {
                        source.clone()
                    } else {
                        chart.id.clone()
                    };
                    super::charts::set_chart_identity(&mut xml, &id);
                    package.put(&target, &xml);
                    chart.id = id;
                    chart.source_xml = Some(std::sync::Arc::new(xml.bytes()));
                    chart.resolved_source_xml = None;
                    chart.resolved_source_origin = None;
                }
                chart.source_part = Some(target);
            }
        }
    }
    for owner in &owners {
        isolate_local(&mut package, owner, &mut sheets[owner.sheet])?;
    }
    next.package = Some(package.into());
    Ok(Some(next))
}

#[test]
fn cloning_chart_dependencies_preserves_cycles_without_duplicating_the_root() {
    let mut package = Package::default();
    package
        .parts
        .insert("chart.xml".into(), b"<chart/>".to_vec());
    package
        .parts
        .insert("drawing.xml".into(), b"<drawing/>".to_vec());
    let types = xml_for_structural_edit(&format!(
        r#"<Types xmlns="{T}"><Default Extension="xml" ContentType="application/xml"/></Types>"#
    ))
    .unwrap();
    package.put("[Content_Types].xml", &types);
    for (part, target, kind) in [
        ("chart.xml", "drawing.xml", "chartUserShapes"),
        ("drawing.xml", "chart.xml", "chart"),
    ] {
        let mut rels =
            xml_for_structural_edit(&format!(r#"<Relationships xmlns="{P}"/>"#)).unwrap();
        rels.push(
            rels.new_child("Relationship")
                .with("Id", "cycle")
                .with("Type", &format!("{R}/{kind}"))
                .with("Target", target),
        );
        package.put(&relpath(part), &rels);
    }
    let mut copied = BTreeMap::new();
    let root = copy_part(&mut package, "chart.xml", true, &mut copied, 0).unwrap();
    assert_eq!(copied.len(), 2);
    let drawing = &copied["drawing.xml"];
    let relationships = package.get(&relpath(drawing)).unwrap();
    assert_eq!(
        relationships.elements().next().unwrap().attr("Target"),
        Some(format!("/{root}").as_str())
    );
    assert_eq!(package.parts["chart.xml"], b"<chart/>");
}

#[test]
fn copying_extensionless_parts_keeps_their_directory_and_opaque_relationships() {
    let mut package = Package::default();
    let source = "xl/vendor.v1/resource";
    package
        .parts
        .insert(source.into(), b"opaque resource".to_vec());
    let types = xml_for_structural_edit(&format!(r#"<Types xmlns="{T}"><Override PartName="/{source}" ContentType="application/octet-stream"/></Types>"#)).unwrap();
    package.put("[Content_Types].xml", &types);
    let rels = xml_for_structural_edit(&format!(r#"<Relationships xmlns="{P}" xmlns:o="urn:opaque"><o:metadata Target="sibling.bin"/></Relationships>"#)).unwrap();
    package.put(&relpath(source), &rels);
    let target = copy_part(&mut package, source, false, &mut BTreeMap::new(), 0).unwrap();
    assert_eq!(target.rsplit_once('/').unwrap().0, "xl/vendor.v1");
    assert_eq!(package.parts[&target], package.parts[source]);
    let relationships = package.get(&relpath(&target)).unwrap();
    assert_eq!(
        relationships
            .child_ns("metadata", "urn:opaque")
            .unwrap()
            .attr("Target"),
        Some("sibling.bin")
    );
}

/// Keep the layout/master shared, but detach editable slide content, charts,
/// embedded workbooks and the notes page (which links back to its owner).
pub(crate) fn duplicate_slide(doc: &mut Document, index: usize) -> Result<()> {
    let Content::Slides(slides) = &mut doc.content else {
        return Err("スライドを開いてください".into());
    };
    let mut slide = slides
        .get(index)
        .ok_or("スライドを選択してください")?
        .clone();
    if slide.legacy_ppt_id.is_some() && !doc.legacy_ppt_generated {
        return Err("この旧 PPT は PPTX として別名保存してから複製してください".into());
    }
    slide.legacy_ppt_id = None;
    if let Some(source) = slide.source_part.as_deref() {
        let mut package = doc
            .package
            .as_deref()
            .ok_or("スライドの原本がありません")?
            .clone();
        let mut copied = BTreeMap::new();
        let target = copy_part(&mut package, source, true, &mut copied, 0)?;
        if let Some(mut links) = relations(&package, &target)? {
            for link in links.elements_mut().filter(|entry| {
                entry.namespace_uri() == Some(P)
                    && entry.local() == "Relationship"
                    && entry.attr("TargetMode") != Some("External")
            }) {
                let kind = link
                    .attr("Type")
                    .unwrap_or_default()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default();
                let part = resolve_part(
                    &target,
                    link.attr("Target").ok_or("スライドの関連先がありません")?,
                )?;
                if kind == "slide" && part == source {
                    link.set("Target", &format!("/{target}"));
                } else if kind == "notesSlide" {
                    let notes = copy_part(&mut package, &part, true, &mut copied, 1)?;
                    if let Some(mut back) = relations(&package, &notes)? {
                        for rel in back.elements_mut().filter(|r| {
                            r.namespace_uri() == Some(P)
                                && r.attr("Type").is_some_and(|t| t.ends_with("/slide"))
                                && r.attr("TargetMode") != Some("External")
                        }) {
                            if resolve_part(&notes, rel.attr("Target").unwrap_or(""))? == source {
                                rel.set("Target", &format!("/{target}"));
                            }
                        }
                        package.put(&relpath(&notes), &back);
                    }
                    link.set("Target", &format!("/{notes}"));
                }
            }
            package.put(&relpath(&target), &links);
        }
        slide.source_part = Some(target);
        doc.package = Some(std::sync::Arc::new(package));
    }
    slides.insert(index + 1, slide);
    Ok(())
}
