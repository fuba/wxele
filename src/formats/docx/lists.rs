//! Edit list references independently of the paragraph text and rich runs.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Bullet,
    Decimal,
    Alphabet,
    Japanese,
    Continue,
    Demote,
    Promote,
    Clear,
}

pub const ACTIONS: [Action; 8] = [
    Action::Bullet, Action::Decimal, Action::Alphabet, Action::Japanese,
    Action::Continue, Action::Demote, Action::Promote, Action::Clear,
];

const RELS: &str = "word/_rels/document.xml.rels";
const TYPES: &str = "[Content_Types].xml";

fn add_list(doc: &mut Document, action: Action) -> Result<u32> {
    let mut package = word_package(doc).map(|p| p.into_owned()).unwrap_or_default();
    if !package.parts.contains_key(TYPES) {
        let mut base = base_package(
            "word/document.xml",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
        );
        package.parts.insert(TYPES.into(), base.parts.remove(TYPES).unwrap());
    }
    let path = super::super::docx_theme::related_part(&package, "numbering", "word/numbering.xml")?
        .unwrap_or_else(|| "word/numbering.xml".into());
    let mut root = if package.parts.contains_key(&path) {
        package.get(&path)?
    } else {
        Element::new("w:numbering").with("xmlns:w", W)
    };
    if root.local() != "numbering" || root.namespace_uri() != Some(W) {
        return Err("番号定義パーツが不正です".into());
    }
    let mut rels = word_headers::relationships(&package)?;
    if !rels.elements().any(|rel| rel.attr("Type").is_some_and(|t| t.ends_with("/numbering"))) {
        word_headers::add_relation(&mut rels, "numbering", &path);
        package.put(RELS, &rels);
    }
    word_headers::content_type(&mut package, &path, "numbering")?;
    let next = |attr, min| {
        root.elements().filter_map(|e| e.attr(attr)?.parse::<u32>().ok())
            .max().unwrap_or(0).checked_add(1).map(|id| id.max(min))
            .ok_or_else(|| "番号定義の上限に達しました".to_string())
    };
    let abstract_id = next("w:abstractNumId", 1)?;
    let id = next("w:numId", 1)?;
    let mut def = root.new_child("abstractNum").with("w:abstractNumId", &abstract_id.to_string());
    set_value_property(&mut def, "multiLevelType", "multilevel");
    for level in 0..9 {
        let mut item = def.new_child("lvl").with("w:ilvl", &level.to_string());
        let mark = format!("%{}", level + 1);
        let (kind, pattern) = match action {
            Action::Bullet => ("bullet", ["•", "◦", "▪"][level % 3].to_string()),
            Action::Decimal => ("decimal", format!("{mark}.")),
            Action::Alphabet => ("lowerLetter", format!("{mark})")),
            Action::Japanese => ("japaneseCounting", format!("第{mark}項")),
            _ => unreachable!(),
        };
        set_value_property(&mut item, "start", "1");
        set_value_property(&mut item, "numFmt", kind);
        set_value_property(&mut item, "lvlText", &pattern);
        set_value_property(&mut item, "lvlJc", "left");
        let stride = if action == Action::Japanese { 1080 } else { 540 };
        let offset = (stride + level * 360).to_string();
        let mut props = item.new_child("pPr");
        let mut tabs = props.new_child("tabs");
        tabs.push(tabs.new_child("tab").with("w:val", "num").with("w:pos", &offset));
        props.push(tabs);
        props.push(props.new_child("ind").with("w:left", &offset)
            .with("w:hanging", &stride.to_string()));
        item.push(props);
        def.push(item);
    }
    let insert = root.children.iter().position(|n| matches!(n, Node::Element(e)
        if matches!(e.local(), "num" | "numIdMacAtCleanup"))).unwrap_or(root.children.len());
    root.children.insert(insert, Node::Element(def));
    let mut instance = root.new_child("num").with("w:numId", &id.to_string());
    set_value_property(&mut instance, "abstractNumId", &abstract_id.to_string());
    let insert = root.children.iter().position(|n| matches!(n, Node::Element(e)
        if e.local() == "numIdMacAtCleanup")).unwrap_or(root.children.len());
    root.children.insert(insert, Node::Element(instance));
    package.put(&path, &root);
    for part in [path.as_str(), RELS, TYPES] {
        if let Some(bytes) = package.parts.remove(part) {
            doc.word_parts.insert(part.to_string(), bytes);
        }
    }
    Ok(id)
}

// Imported lists may define only one level. Moving to a missing level
// would silently remove the printed marker while keeping the list id.
fn check_levels(doc: &Document, targets: &[(u32, u8)]) -> Result<()> {
    let missing = "このリストに移動先の階層がありません。リストの種類を設定し直してください";
    let package = word_package(doc).ok_or(missing)?;
    let root = numbering_root(&package)?.ok_or(missing)?;
    let mut bases = std::collections::HashMap::new();
    let mut instances = std::collections::HashMap::new();
    for node in root.elements().filter(|n| n.namespace_uri() == Some(W)) {
        let mut levels = 0u16;
        for level in node.elements().filter(|e| e.namespace_uri() == Some(W)) {
            if (level.local() == "lvl" || (level.local() == "lvlOverride" && level.child_ns("lvl", W).is_some()))
                && let Some(n) = level.attr("w:ilvl").and_then(|s| s.parse::<u8>().ok()).filter(|n| *n < 9)
            {
                levels |= 1 << n;
            }
        }
        let id = |key| node.attr(key)?.parse::<u32>().ok();
        match node.local() {
            "abstractNum" => if let Some(key) = id("w:abstractNumId") {
                bases.insert(key, levels);
            },
            "num" => if let Some(key) = id("w:numId")
                && let Some(base) = node.child_ns("abstractNumId", W)
                    .and_then(|e| e.attr("w:val")?.parse::<u32>().ok())
            {
                instances.insert(key, (base, levels));
            },
            _ => {}
        }
    }
    for &(id, depth) in targets {
        let &(base, custom) = instances.get(&id).ok_or(missing)?;
        let levels = bases.get(&base).ok_or(missing)? | custom;
        if depth >= 9 || levels & (1 << depth) == 0 {
            return Err(missing.into());
        }
    }
    Ok(())
}

fn change_depth(action: Action, n: u8) -> u8 {
    if action == Action::Promote { n.saturating_sub(1) } else { n.saturating_add(1).min(8) }
}

pub(crate) fn apply(doc: &mut Document, range: std::ops::Range<usize>, action: Action) -> Result<bool> {
    let Content::Text(ps) = &doc.content else { return Ok(false) };
    if doc.read_only || range.is_empty() || range.end > ps.len() {
        return Ok(false);
    }
    let previous = match action {
        Action::Continue => Some(ps[..range.start].iter().rev()
            .find_map(|p| p.format.word_numbering).ok_or("前のリストがありません")?),
        Action::Clear => None,
        Action::Promote | Action::Demote => {
            if ps[range.clone()].iter().any(|p| p.format.word_numbering.is_none()) {
                return Err("リストの段落だけを選択してください".into());
            }
            let targets = ps[range.clone()].iter().filter_map(|p| p.format.word_numbering)
                .map(|(id, level)| (id, change_depth(action, level))).collect::<Vec<_>>();
            check_levels(doc, &targets)?;
            None
        }
        _ => Some((add_list(doc, action)?, 0)),
    };
    let Content::Text(ps) = &mut doc.content else { unreachable!() };
    let mut changed = false;
    for p in &mut ps[range] {
        let old = p.format.word_numbering;
        let new = match action {
            Action::Promote | Action::Demote => old.map(|(id, n)| (id, change_depth(action, n))),
            _ => previous,
        };
        if old != new {
            p.format.word_numbering = new;
            changed = true;
        }
    }
    Ok(changed)
}

#[test]
fn missing_list_level_and_legacy_save_leave_original_document_intact() {
    let mut doc = Document::new(Kind::Document);
    assert!(apply(&mut doc, 0..1, Action::Decimal).unwrap());
    let mut package = write(&doc).unwrap();
    let mut root = numbering_root(&package).unwrap().unwrap();
    root.child_ns_mut("abstractNum", W).unwrap().children.retain(|node| {
        !matches!(node, Node::Element(level) if level.local() == "lvl" && level.attr("w:ilvl") != Some("0"))
    });
    package.put("word/numbering.xml", &root);
    let mut saved = read(package).unwrap();
    let before = saved.content.clone();
    assert!(apply(&mut saved, 0..1, Action::Demote).is_err());
    let Content::Text(ps) = &saved.content else { panic!() };
    let Content::Text(original) = before else { panic!() };
    assert_eq!(ps, &original);
    let path = std::env::temp_dir().join(format!("wxele-list-{}.doc", crate::model::new_chart_id()));
    let err = crate::formats::save(&mut saved, &path).unwrap_err();
    assert!(err.contains("DOCX"), "{err}");
    assert!(!path.exists());
}
