//! Move a worksheet without changing its name, part, relationship or sheet ID.
use crate::{
    Result,
    formats::{
        self,
        xlsx::{NS, is_sheet_element},
    },
    model::*,
};

pub(crate) fn visible_neighbor(sheets: &[Sheet], from: usize, left: bool) -> Option<usize> {
    if left {
        sheets
            .get(..from)?
            .iter()
            .rposition(|sheet| sheet.visibility.visible())
    } else {
        let start = from.checked_add(1)?;
        sheets
            .get(start..)?
            .iter()
            .position(|sheet| sheet.visibility.visible())
            .map(|index| start + index)
    }
}

fn mapped(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < to && (from..=to).contains(&index) {
        index - 1
    } else if to < from && (to..from).contains(&index) {
        index + 1
    } else {
        index
    }
}

/// `to` is the final zero-based index, after removal of `from`.
/// Returns false for an unchanged order. Errors leave the document untouched.
pub fn apply(doc: &mut Document, from: usize, to: usize) -> Result<bool> {
    let Content::Sheets(sheets) = &doc.content else {
        return Err("表計算ではありません".into());
    };
    let count = sheets.len();
    if from >= count || to >= count {
        return Err("移動先のシート番号が範囲外です".into());
    }
    if from == to {
        return Ok(false);
    }
    if doc.package.is_none() {
        formats::xlsx::ensure_workbook_structure_editable(doc)?;
    }
    let mut names = sheets.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    let name = names.remove(from);
    names.insert(to, name);
    let mut next = if doc.package.is_some() || !doc.xls_defined_names.is_empty() {
        let staged = formats::materialize_sheet_edit(doc)?;
        let mut package = staged.package.as_deref().unwrap().clone();
        let mut root = package.get("xl/workbook.xml")?;
        if formats::xlsx::workbook_structure_locked(&root) {
            return Err("ブック構造が保護されているためシートを移動できません".into());
        }
        let list = root
            .child_ns_mut("sheets", NS)
            .ok_or("シート一覧がありません")?;
        let slots = list
            .children
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                matches!(n, formats::Node::Element(e) if is_sheet_element(e, "sheet")).then_some(i)
            })
            .collect::<Vec<_>>();
        if slots.len() != count {
            return Err("ブックと編集モデルのシート数が一致しません".into());
        }
        let Content::Sheets(old) = &staged.content else {
            unreachable!()
        };
        if list
            .elements()
            .filter(|entry| is_sheet_element(entry, "sheet"))
            .zip(old)
            .any(|(e, s)| e.attr("name") != Some(s.name.as_str()))
        {
            return Err("ブックと編集モデルのシート順序が一致しません".into());
        }
        let mut nodes = slots
            .iter()
            .map(|&i| list.children[i].clone())
            .collect::<Vec<_>>();
        let node = nodes.remove(from);
        nodes.insert(to, node);
        for (slot, node) in slots.into_iter().zip(nodes) {
            list.children[slot] = node;
        }
        if let Some(names) = root.child_ns_mut("definedNames", NS) {
            for name in names
                .elements_mut()
                .filter(|n| is_sheet_element(n, "definedName"))
            {
                if let Some(index) = name.attr("localSheetId") {
                    let index = index
                        .trim()
                        .parse::<usize>()
                        .map_err(|_| "名前定義のシート番号が不正です")?;
                    if index >= count {
                        return Err("名前定義のシート番号が範囲外です".into());
                    }
                    name.set("localSheetId", &mapped(index, from, to).to_string());
                }
            }
        }
        if root.child_ns("bookViews", NS).is_none() {
            let mut views = root.new_child("bookViews");
            views.push(root.new_child("workbookView"));
            let slot = root
                .children
                .iter()
                .position(
                    |n| matches!(n, formats::Node::Element(e) if is_sheet_element(e, "sheets")),
                )
                .ok_or("シート一覧がありません")?;
            root.children.insert(slot, formats::Node::Element(views));
        }
        if let Some(views) = root.child_ns_mut("bookViews", NS) {
            for view in views
                .elements_mut()
                .filter(|v| is_sheet_element(v, "workbookView"))
            {
                // Defaults are index zero, so they also need to follow the old
                // first sheet when it moves, even if the attribute was absent.
                for key in ["activeTab", "firstSheet"] {
                    let index = view
                        .attr(key)
                        .unwrap_or("0")
                        .parse::<usize>()
                        .map_err(|_| "ブック表示のシート番号が不正です")?;
                    if index >= count {
                        return Err("ブック表示のシート番号が範囲外です".into());
                    }
                    view.set(key, &mapped(index, from, to).to_string());
                }
            }
        }
        package.put("xl/workbook.xml", &root);
        formats::reload_sheet_edit(&staged, package)?
    } else {
        let mut next = doc.clone();
        let Content::Sheets(sheets) = &mut next.content else {
            unreachable!()
        };
        let sheet = sheets.remove(from);
        sheets.insert(to, sheet);
        next
    };
    let Content::Sheets(sheets) = &next.content else {
        unreachable!()
    };
    if sheets.iter().map(|s| &s.name).ne(names.iter()) {
        return Err("シート移動後の順序が一致しません".into());
    }
    next.dirty = true;
    next.recalculate();
    *doc = next;
    Ok(true)
}
