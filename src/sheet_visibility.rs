//! Worksheet visibility is independent of calculation and document ownership.
use crate::{
    Result,
    formats::{self, Node, xlsx::NS},
    model::*,
};

pub fn apply(doc: &mut Document, index: usize, state: SheetVisibility) -> Result<bool> {
    let Content::Sheets(ss) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    let sheet = ss.get(index).ok_or("シートがありません")?;
    if sheet.visibility == state {
        return Ok(false);
    }
    if !state.visible()
        && !ss
            .iter()
            .enumerate()
            .any(|(i, s)| i != index && s.visibility.visible())
    {
        return Err("表示されるシートを最低1枚残してください".into());
    }
    if doc.package.is_none() {
        formats::xlsx::ensure_workbook_structure_editable(doc)?;
    }
    let mut next = if doc.package.is_some() {
        let staged = formats::materialize_sheet_edit(doc)?;
        let mut p = staged.package.as_deref().unwrap().clone();
        let mut root = p.get("xl/workbook.xml")?;
        if formats::xlsx::workbook_structure_locked(&root) {
            return Err("ブック構造が保護されているためシートの表示状態を変更できません".into());
        }
        if formats::xlsx::workbook_sheets(&root).count() != ss.len() {
            return Err("シート数が一致しません".into());
        }
        let mut visible = Vec::new();
        let mut ids = Vec::new();
        let list = root
            .child_ns_mut("sheets", NS)
            .ok_or("シート一覧がありません")?;
        let entries = list
            .elements_mut()
            .filter(|node| node.local() == "sheet" && node.namespace_uri() == Some(NS));
        for (i, node) in entries.enumerate() {
            if node.attr("name") != Some(ss[i].name.as_str()) {
                return Err("シート順序が一致しません".into());
            }
            if i == index {
                node.set("state", state.xml());
            }
            visible.push(!matches!(node.attr("state"), Some("hidden" | "veryHidden")));
            ids.push(
                node.attr("r:id")
                    .ok_or("シート関係IDがありません")?
                    .to_owned(),
            );
        }
        reconcile_views(&mut p, &mut root, &visible, &ids)?;
        p.put("xl/workbook.xml", &root);
        formats::reload_sheet_edit(&staged, p)?
    } else {
        let mut next = doc.clone();
        let Content::Sheets(ss) = &mut next.content else {
            unreachable!()
        };
        ss[index].visibility = state;
        next
    };
    if !state.visible()
        && next.active_sheet_name.as_deref() == Some(&sheet.name)
        && let Content::Sheets(sheets) = &next.content
    {
        next.active_sheet_name = sheets
            .iter()
            .find(|sheet| sheet.visibility.visible())
            .map(|sheet| sheet.name.clone());
    }
    if !state.visible()
        && next.first_sheet_name.as_deref() == Some(&sheet.name)
        && let Content::Sheets(sheets) = &next.content
    {
        next.first_sheet_name = sheets
            .iter()
            .find(|sheet| sheet.visibility.visible())
            .map(|sheet| sheet.name.clone());
    }
    next.dirty = true;
    *doc = next;
    Ok(true)
}

pub(crate) fn reconcile_views(
    p: &mut formats::Package,
    root: &mut formats::Element,
    visible: &[bool],
    ids: &[String],
) -> Result<()> {
    let first = visible
        .iter()
        .position(|v| *v)
        .ok_or("表示シートがありません")?;
    if root.child_ns("bookViews", NS).is_none() {
        let mut views = root.new_child("bookViews");
        views.push(root.new_child("workbookView"));
        let pos = root
            .children
            .iter()
            .position(|n| matches!(n,Node::Element(e) if e.local()=="sheets" && e.namespace_uri()==Some(NS)))
            .ok_or("シート一覧がありません")?;
        root.children.insert(pos, Node::Element(views));
    }
    let mut active = Vec::new();
    for view in root
        .child_ns_mut("bookViews", NS)
        .unwrap()
        .elements_mut()
        .filter(|v| {
            v.local() == "workbookView"
                && (v.namespace_uri().is_none() || crate::sheet_rename::namespace(v))
        })
    {
        for attr in ["activeTab", "firstSheet"] {
            let old = view
                .attr(attr)
                .unwrap_or("0")
                .parse::<usize>()
                .map_err(|_| "シート表示番号が不正です")?;
            if old >= visible.len() {
                return Err("シート表示番号が範囲外です".into());
            }
            let chosen = if visible[old] { old } else { first };
            view.set(attr, &chosen.to_string());
            if attr == "activeTab" {
                active.push(chosen);
            }
        }
    }
    let rels = p.get("xl/_rels/workbook.xml.rels")?;
    for (i, id) in ids.iter().enumerate() {
        let target = rels
            .elements()
            .find(|r| r.attr("Id") == Some(id.as_str()))
            .and_then(|r| r.attr("Target"))
            .ok_or("シート参照先がありません")?;
        let target = formats::resolve_part("xl/workbook.xml", target)?;
        let mut sheet = p.get(&target)?;
        if sheet.child("sheetViews").is_none() && active.contains(&i) {
            let views = sheet.new_child("sheetViews");
            let pos = sheet
                .children
                .iter()
                .position(
                    |n| matches!(n,Node::Element(e) if !matches!(e.local(),"sheetPr"|"dimension")),
                )
                .unwrap_or(sheet.children.len());
            sheet.children.insert(pos, Node::Element(views));
        }
        if let Some(views) = sheet.child_mut("sheetViews") {
            for v in views.elements_mut().filter(|v| {
                v.local() == "sheetView"
                    && (v.namespace_uri().is_none() || crate::sheet_rename::namespace(v))
            }) {
                if !visible[i] {
                    v.set("tabSelected", "0");
                }
            }
            for (view, _) in active
                .iter()
                .enumerate()
                .filter(|(_, selected)| **selected == i)
            {
                let key = view.to_string();
                if let Some(v) = views.elements_mut().find(|v| {
                    v.local() == "sheetView"
                        && (v.namespace_uri().is_none() || crate::sheet_rename::namespace(v))
                        && v.attr("workbookViewId") == Some(key.as_str())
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
            p.put(&target, &sheet);
        }
    }
    Ok(())
}

// Older recovery snapshots did not contain a visibility field. Only fill that
// missing field from the source; an explicit unsaved visibility edit wins.
pub(crate) fn recovery_source<'a>(
    sheet: &Sheet,
    saved: &'a [Sheet],
    raw: &serde_json::Value,
) -> Option<&'a Sheet> {
    saved.iter().find(|source| match &sheet.source_part {
        Some(part) => source.source_part.as_ref() == Some(part),
        None => {
            sheet.name == source.name
                && (source.source_part.is_none() || raw.get("source_part").is_none())
        }
    })
}

pub(crate) fn restore_legacy(
    recovered: &mut [Sheet],
    saved: &[Sheet],
    raw: Option<&serde_json::Value>,
) {
    for (i, sheet) in recovered.iter_mut().enumerate() {
        if let Some(raw) = raw.and_then(|r| r.get(i))
            && raw.get("visibility").is_none()
            && let Some(source) = recovery_source(sheet, saved, raw)
        {
            sheet.visibility = source.visibility;
        }
    }
}
#[cfg(test)]
mod recovery_tests {
    use super::*;
    #[test]
    fn missing_recovery_state_uses_part_identity_but_explicit_unsaved_state_wins() {
        let mut source = Sheet::new("old name");
        source.source_part = Some("xl/worksheets/sheet1.xml".into());
        source.visibility = SheetVisibility::VeryHidden;
        let mut replacement = [Sheet::new("old name")];
        restore_legacy(
            &mut replacement,
            std::slice::from_ref(&source),
            Some(&serde_json::json!([{"source_part":null}])),
        );
        assert_eq!(replacement[0].visibility, SheetVisibility::Visible);
        let mut recovered = source.clone();
        recovered.name = "renamed".into();
        recovered.visibility = SheetVisibility::Visible;
        let mut sheets = vec![recovered.clone()];
        restore_legacy(
            &mut sheets,
            &[source.clone()],
            Some(&serde_json::json!([{"name":"renamed"}])),
        );
        assert_eq!(sheets[0].visibility, SheetVisibility::VeryHidden);
        let mut sheets = vec![recovered];
        restore_legacy(
            &mut sheets,
            &[source],
            Some(&serde_json::json!([{"visibility":"Visible"}])),
        );
        assert_eq!(sheets[0].visibility, SheetVisibility::Visible);
    }
}
