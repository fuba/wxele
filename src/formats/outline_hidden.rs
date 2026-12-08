use crate::{model::Sheet, sheet_edit::outline_details};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const XLS_STREAM: &str = "/WxeleOutlineHidden1";
const URI: &str = "urn:wxele:sheet-outline-hidden:1";

#[derive(Default, Deserialize, Serialize)]
pub(super) struct HiddenOutline {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    rows: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    columns: BTreeSet<u32>,
}

fn retain_covered(
    recorded: &BTreeSet<u32>,
    hidden: &BTreeSet<u32>,
    levels: &BTreeMap<u32, u8>,
    collapsed: &BTreeSet<u32>,
    after: bool,
    limit: u32,
) -> BTreeSet<u32> {
    if recorded.is_empty() {
        return BTreeSet::new();
    }
    collapsed
        .iter()
        .filter_map(|&summary| outline_details(levels, summary, after, limit))
        .flat_map(|range| recorded.range(range).copied())
        .filter(|index| hidden.contains(index))
        .collect()
}

impl HiddenOutline {
    fn validated(&self, sheet: &Sheet) -> Self {
        Self {
            rows: retain_covered(
                &self.rows,
                &sheet.hidden_rows,
                &sheet.row_outline_levels,
                &sheet.collapsed_rows,
                sheet.outline_summary_below,
                1_048_576,
            ),
            columns: retain_covered(
                &self.columns,
                &sheet.hidden_columns,
                &sheet.column_outline_levels,
                &sheet.collapsed_columns,
                sheet.outline_summary_right,
                16_384,
            ),
        }
    }

    fn capture(sheet: &Sheet) -> Self {
        Self {
            rows: sheet.individually_hidden_outline_rows.clone(),
            columns: sheet.individually_hidden_outline_columns.clone(),
        }
        .validated(sheet)
    }

    fn empty(&self) -> bool {
        self.rows.is_empty() && self.columns.is_empty()
    }

    fn restore(&self, sheet: &mut Sheet) {
        let Self { rows, columns } = self.validated(sheet);
        sheet.individually_hidden_outline_rows = rows;
        sheet.individually_hidden_outline_columns = columns;
    }
}

pub(super) fn capture_book(sheets: &[Sheet]) -> BTreeMap<&str, HiddenOutline> {
    sheets
        .iter()
        .filter_map(|sheet| {
            let hidden = HiddenOutline::capture(sheet);
            (!hidden.empty()).then_some((sheet.name.as_str(), hidden))
        })
        .collect()
}

pub(super) fn restore_book(sheets: &mut [Sheet], bytes: &[u8]) {
    let Ok(book) = serde_json::from_slice::<BTreeMap<String, HiddenOutline>>(bytes) else {
        return;
    };
    for sheet in sheets {
        if let Some(hidden) = book.get(&sheet.name) {
            hidden.restore(sheet);
        }
    }
}

pub(super) fn read_xlsx(root: &super::xml::Element, namespace: &str, sheet: &mut Sheet) {
    let metadata = root
        .child_ns("extLst", namespace)
        .and_then(|list| {
            list.elements()
                .find(|entry| entry.local() == "ext" && entry.attr("uri") == Some(URI))
        })
        .and_then(|entry| entry.child_ns("hidden", URI))
        .and_then(|hidden| serde_json::from_str::<HiddenOutline>(&hidden.text()).ok());
    if let Some(metadata) = metadata {
        metadata.restore(sheet);
    }
}

pub(super) fn write_xlsx(
    root: &mut super::xml::Element,
    namespace: &str,
    sheet: &Sheet,
) -> crate::Result<()> {
    use super::xml::{Element, Node};
    let hidden = HiddenOutline::capture(sheet);
    let new_list = root.new_child("extLst");
    if root.child_ns("extLst", namespace).is_none() {
        if hidden.empty() {
            return Ok(());
        }
        root.push(new_list);
    }
    let list = root.child_ns_mut("extLst", namespace).unwrap();
    let is_outline_entry = |node: &Node| {
        matches!(node, Node::Element(entry) if entry.local() == "ext" && entry.attr("uri") == Some(URI))
    };
    let position = list.children.iter().position(is_outline_entry);
    list.children.retain(|node| {
        !is_outline_entry(node)
    });
    if !hidden.empty() {
        let mut entry = list.new_child("ext").with("uri", URI);
        let mut data = Element::new("wxoutline:hidden").with("xmlns:wxoutline", URI);
        data.children.push(Node::Text(
            serde_json::to_string(&hidden).map_err(|error| error.to_string())?,
        ));
        entry.push(data);
        let position = position.unwrap_or(list.children.len());
        list.children.insert(position, Node::Element(entry));
    } else if position.is_some() && list.children.is_empty() && list.attrs.is_empty() {
        root.remove_ns("extLst", namespace);
    }
    Ok(())
}
