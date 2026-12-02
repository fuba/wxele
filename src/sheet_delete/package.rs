use crate::{
    Result,
    formats::{
        self, Node, Package,
        xlsx::{self, NS, is_sheet_element},
    },
};
use std::collections::BTreeSet;
pub(super) fn rels(part: &str) -> String {
    let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
    if dir.is_empty() {
        format!("_rels/{name}.rels")
    } else {
        format!("{dir}/_rels/{name}.rels")
    }
}
fn owner(path: &str) -> Option<String> {
    if path == "_rels/.rels" {
        return Some(String::new());
    }
    if let Some(name) = path.strip_prefix("_rels/") {
        return Some(name.strip_suffix(".rels")?.to_owned());
    }
    let (dir, name) = path.rsplit_once("/_rels/")?;
    Some(format!("{dir}/{}", name.strip_suffix(".rels")?))
}
fn targets(p: &Package, part: &str) -> Result<Vec<String>> {
    let path = rels(part);
    if !p.parts.contains_key(&path) {
        return Ok(vec![]);
    }
    let root = p.get(&path)?;
    let mut out = vec![];
    for rel in root.elements() {
        if rel.attr("TargetMode") == Some("External")
            || rel.attr("Type").is_some_and(|t| t.ends_with("/hyperlink"))
        {
            continue;
        }
        let target = rel
            .attr("Target")
            .ok_or("関係ファイルの参照先がありません")?;
        out.push(formats::resolve_part(part, target)?);
    }
    Ok(out)
}
fn closure(p: &Package, roots: impl IntoIterator<Item = String>) -> Result<BTreeSet<String>> {
    let mut todo = roots.into_iter().collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    while let Some(part) = todo.pop() {
        if !p.parts.contains_key(&part) || !seen.insert(part.clone()) {
            continue;
        }
        let path = rels(&part);
        if p.parts.contains_key(&path) {
            seen.insert(path);
        }
        todo.extend(targets(p, &part)?);
    }
    Ok(seen)
}
pub(super) fn collect_tables(p: &Package, part: &str) -> Result<Vec<String>> {
    let mut out = vec![];
    let path = rels(part);
    if !p.parts.contains_key(&path) {
        return Ok(out);
    }
    for rel in p.get(&path)?.elements() {
        if rel.attr("Type").is_some_and(|t| t.ends_with("/table"))
            && rel.attr("TargetMode") != Some("External")
        {
            let target = formats::resolve_part(
                part,
                rel.attr("Target").ok_or("テーブル参照先がありません")?,
            )?;
            let root = p.get(&target)?;
            for key in ["name", "displayName"] {
                if let Some(n) = root.attr(key) {
                    out.push(n.into());
                }
            }
        }
    }
    Ok(out)
}
pub(super) fn clean(p: &mut Package, part: &str) -> Result<()> {
    prune_parts(p, [part.to_owned()], Some(part))
}

pub(crate) fn prune_parts(
    p: &mut Package,
    targets_to_prune: impl IntoIterator<Item = String>,
    required_removal: Option<&str>,
) -> Result<()> {
    let candidates = closure(p, targets_to_prune)?;
    if candidates.is_empty() {
        return Ok(());
    }
    let mut roots = vec![];
    for path in p.parts.keys().filter(|s| s.ends_with(".rels")) {
        let Some(src) = owner(path) else { continue };
        if candidates.contains(&src) {
            continue;
        }
        for target in targets(p, &src)? {
            if candidates.contains(&target) {
                if Some(target.as_str()) == required_removal {
                    return Err("削除シートを参照する追加の関係があるため削除できません".into());
                }
                roots.push(target);
            }
        }
    }
    let protected = closure(p, roots)?;
    let removed = candidates
        .difference(&protected)
        .cloned()
        .collect::<BTreeSet<_>>();
    for part in &removed {
        p.parts.remove(part);
    }
    let mut types = p.get("[Content_Types].xml")?;
    types.children.retain(|n|!matches!(n,Node::Element(e)if e.attr("PartName").is_some_and(|s|removed.contains(s.trim_start_matches('/')))));
    p.put("[Content_Types].xml", &types);
    Ok(())
}
pub(super) fn book(p: &mut Package, index: usize, part: &str) -> Result<()> {
    let mut root = p.get("xl/workbook.xml")?;
    if xlsx::workbook_structure_locked(&root) {
        return Err("ブック構造が保護されているためシートを削除できません".into());
    }
    let mut relations = p.get("xl/_rels/workbook.xml.rels")?;
    let id = relations
        .elements()
        .find(|e| {
            e.attr("Target").is_some_and(|t| {
                formats::resolve_part("xl/workbook.xml", t).ok().as_deref() == Some(part)
            })
        })
        .and_then(|e| e.attr("Id"))
        .ok_or("削除シートの関係IDがありません")?
        .to_owned();
    let sheets = root
        .child_ns_mut("sheets", NS)
        .ok_or("シート一覧がありません")?;
    let actual = sheets
        .elements()
        .filter(|e| is_sheet_element(e, "sheet"))
        .position(|e| e.attr("r:id") == Some(&id))
        .ok_or("削除シートが一覧にありません")?;
    if actual != index {
        return Err("ブックと編集モデルのシート順序が一致しません".into());
    }
    sheets
        .children
        .retain(|n| !matches!(n,Node::Element(e) if is_sheet_element(e, "sheet") && e.attr("r:id")==Some(&id)));
    let visible = sheets
        .elements()
        .filter(|entry| is_sheet_element(entry, "sheet"))
        .map(|s| !matches!(s.attr("state"), Some("hidden" | "veryHidden")))
        .collect::<Vec<_>>();
    if !visible.iter().any(|b| *b) {
        return Err("表示されるシートを最低1枚残してください".into());
    }
    relations
        .children
        .retain(|n| !matches!(n,Node::Element(e)if e.attr("Id")==Some(&id)));
    if let Some(names) = root.child_ns_mut("definedNames", NS) {
        names.children.retain(|node| {
            !matches!(node, Node::Element(element)
                if is_sheet_element(element, "definedName") && element.attr("localSheetId").and_then(|scope| scope.trim().parse().ok()) == Some(index))
        });
        for n in names
            .elements_mut()
            .filter(|n| is_sheet_element(n, "definedName"))
        {
            if let Some(old) = n.attr("localSheetId") {
                let old = old
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| "名前定義のシート番号が不正です")?;
                if old > index {
                    n.set("localSheetId", &(old - 1).to_string());
                }
            }
        }
    }
    if let Some(views) = root.child_ns_mut("bookViews", NS) {
        for v in views
            .elements_mut()
            .filter(|v| is_sheet_element(v, "workbookView"))
        {
            for key in ["activeTab", "firstSheet"] {
                if let Some(old) = v.attr(key) {
                    let old = old
                        .parse::<usize>()
                        .map_err(|_| "ブック表示のシート番号が不正です")?;
                    let mapped = if old > index { old - 1 } else { old }.min(visible.len() - 1);
                    let mapped = if key == "activeTab" && !visible[mapped] {
                        visible.iter().position(|b| *b).unwrap()
                    } else {
                        mapped
                    };
                    v.set(key, &mapped.to_string());
                }
            }
        }
    }
    let active = root
        .child_ns("bookViews", NS)
        .map(|views| {
            views
                .elements()
                .filter(|e| is_sheet_element(e, "workbookView"))
                .enumerate()
                .map(|(i, v)| {
                    (
                        i,
                        v.attr("activeTab")
                            .and_then(|x| x.parse::<usize>().ok())
                            .unwrap_or(0),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let sheet_ids = xlsx::workbook_sheets(&root)
        .map(|e| {
            e.attr("r:id")
                .map(str::to_owned)
                .ok_or_else(|| "シート関係IDがありません".to_owned())
        })
        .collect::<Result<Vec<_>>>()?;
    for (i, id) in sheet_ids.iter().enumerate() {
        let selected = active
            .iter()
            .filter(|(_, sheet)| *sheet == i)
            .map(|(view, _)| *view)
            .collect::<Vec<_>>();
        if selected.is_empty() {
            continue;
        }
        let target = relations
            .elements()
            .find(|e| e.attr("Id") == Some(id.as_str()))
            .and_then(|e| e.attr("Target"))
            .ok_or("シートの参照先がありません")?;
        let target = formats::resolve_part("xl/workbook.xml", target)?;
        let mut xml = p.get(&target)?;
        if xml.child_ns("sheetViews", NS).is_none() {
            let views = xml.new_child("sheetViews");
            let pos = xml
                .children
                .iter()
                .position(
                    |n| matches!(n,Node::Element(e)if !matches!(e.local(),"sheetPr"|"dimension")),
                )
                .unwrap_or(xml.children.len());
            xml.children.insert(pos, Node::Element(views));
        }
        let views = xml.child_ns_mut("sheetViews", NS).unwrap();
        for id in selected {
            let key = id.to_string();
            if let Some(v) = views.elements_mut().find(|v| {
                is_sheet_element(v, "sheetView") && v.attr("workbookViewId") == Some(key.as_str())
            }) {
                v.set("tabSelected", "1");
            } else {
                views.push(
                    views
                        .new_child("sheetView")
                        .with("workbookViewId", &key)
                        .with("tabSelected", "1"),
                );
            }
        }
        p.put(&target, &xml);
    }
    p.put("xl/workbook.xml", &root);
    p.put("xl/_rels/workbook.xml.rels", &relations);
    Ok(())
}
