//! Apply a named paragraph style without flattening runs or changing the
//! document's style definitions. New files acquire a style part on first use.
use super::*;

const PATH: &str = "word/styles.xml";
const RELS: &str = "word/_rels/document.xml.rels";
const TYPES: &str = "[Content_Types].xml";
const BUILTINS: [(&str, &str); 4] = [
    ("Normal", "標準"), ("Heading1", "見出し 1"), ("Heading2", "見出し 2"), ("Heading3", "見出し 3"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    label: String,
    pub default: bool,
}
impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn builtins() -> Element {
    let mut root = Element::new("w:styles").with("xmlns:w", W);
    for (level, (id, label)) in BUILTINS.into_iter().enumerate() {
        let mut style = root.new_child("style").with("w:type","paragraph").with("w:styleId",id);
        style.push(style.new_child("name").with("w:val",label));
        if level == 0 {
            style.set("w:default","1");
            style.push(style.new_child("qFormat"));
        } else {
            style.push(style.new_child("basedOn").with("w:val","Normal"));
            style.push(style.new_child("next").with("w:val","Normal"));
            style.push(style.new_child("qFormat"));
            let mut p = style.new_child("pPr");
            p.push(p.new_child("keepNext"));
            p.push(p.new_child("keepLines"));
            p.push(p.new_child("spacing").with("w:before","240").with("w:after","120"));
            p.push(p.new_child("outlineLvl").with("w:val",&(level-1).to_string()));
            style.push(p);
            let mut run = style.new_child("rPr");
            run.push(run.new_child("b"));
            run.push(run.new_child("sz").with("w:val", ["36","30","26"][level-1]));
            style.push(run);
        }
        root.push(style);
    }
    root
}

fn legacy(doc: &Document) -> bool {
    doc.path.as_ref().and_then(|p| p.extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("doc"))
}

fn choices_from(root: &Element) -> Vec<Choice> {
    let mut items = vec![];
    for style in root.elements().filter(|e| e.local() == "style" && e.namespace_uri() == Some(W)
        && e.attr("w:type") == Some("paragraph") && !e.child_ns("hidden",W).is_some_and(on)) {
        let Some(id) = style.attr("w:styleId").filter(|s| !s.is_empty()) else { continue };
        let name = style.child_ns("name",W).and_then(|n| n.attr("w:val")).filter(|s| !s.is_empty()).unwrap_or(id);
        items.push(Choice {
            id: id.into(), label: name.into(),
            default: matches!(style.attr("w:default"),Some("1"|"true"|"on")),
        });
    }
    items
}

fn definitions(doc: &Document) -> Result<Option<Element>> {
    let empty = Package::default();
    let base = doc.package.as_deref().unwrap_or(&empty);
    // Consult only the relationship and style parts when drawing the ribbon.
    let mut parts = Package::default();
    let get = |key: &str| doc.word_parts.get(key).or_else(|| base.parts.get(key));
    if let Some(rels) = get(RELS) { parts.parts.insert(RELS.into(), rels.clone()); }
    let path = super::super::docx_theme::related_part(&parts, "styles", PATH)?;
    if path.is_none() && get(PATH).is_none() {
        return Ok(None);
    }
    let data = get(path.as_deref().unwrap_or(PATH)).ok_or("段落スタイル定義がありません")?;
    Ok(Some(super::super::xml::parse(data)?))
}

pub(crate) fn choices(doc: &Document) -> Result<Vec<Choice>> {
    if legacy(doc) || doc.kind() != Kind::Document { return Ok(vec![]); }
    if let Some(root) = definitions(doc)? {
        return Ok(choices_from(&root));
    }
    Ok(BUILTINS.iter().map(|&(id, label)| Choice {
        id: id.into(), label: label.into(), default: id == "Normal",
    }).collect())
}

// A missing or dangling next style leaves the ordinary Enter behavior intact.
pub(crate) fn following(doc: &Document, id: &str) -> Option<String> {
    if legacy(doc) { return None; }
    let root = definitions(doc).ok()??;
    let current = root.elements().find(|s| {
        s.namespace_uri() == Some(W) && s.local() == "style"
            && s.attr("w:type") == Some("paragraph") && s.attr("w:styleId") == Some(id)
    })?;
    let target = current.child_ns("next", W)?.attr("w:val")?;
    choices_from(&root).into_iter().find(|s| s.id == target).map(|s| s.id)
}

fn patch(p: &mut Element, id: &str, keep: bool) {
    if p.child_ns("pPr", W).is_none() {
        p.children.insert(0, Node::Element(p.new_child("pPr")));
    }
    let props = p.child_ns_mut("pPr", W).unwrap();
    set_value_property(props,"pStyle",id);
    order_paragraph_properties(props);
    if keep { return; }
    // Preserve run-level emphasis in mixed text and all ruby/field subtrees.
    for key in ["outlineLvl","keepNext","keepLines","spacing","jc","ind"] {
        props.remove_ns(key, W);
    }
    let reset = |r: &mut Element| {
        if let Some(pr) = r.child_ns_mut("rPr", W)
            && pr.child_ns("rStyle", W).is_none() {
            for key in ["sz","szCs","b","bCs","color","rFonts"] { pr.remove_ns(key, W); }
        }
    };
    reset(props);
    if !p.elements().all(|e| e.namespace_uri() == Some(W) && matches!(e.local(), "pPr" | "r")) {
        return;
    }
    let mut runs = p.elements_mut().filter(|r| r.namespace_uri() == Some(W) && r.local()=="r");
    if let Some(run) = runs.next() && runs.next().is_none()
        && run.elements().all(|e| e.namespace_uri() == Some(W)
            && matches!(e.local(), "t"|"rPr"|"br"|"tab"|"cr")) {
        reset(run);
    }
}

pub(crate) fn apply(
    doc: &mut Document, range: std::ops::Range<usize>, id: &str, keep: bool,
) -> Result<bool> {
    if doc.read_only || range.is_empty() { return Ok(false); }
    if legacy(doc) { return Err("段落スタイルは DOCX で保存してから設定してください".into()); }
    let mut package = write(doc)?;
    let add = super::super::docx_theme::related_part(&package, "styles", PATH)?.is_none();
    if add {
        let mut rels = word_headers::relationships(&package)?;
        word_headers::add_relation(&mut rels, "styles", PATH);
        package.put(RELS, &rels);
        word_headers::content_type(&mut package, PATH, "styles")?;
        package.put(PATH, &builtins());
    }
    if !choices(doc)?.iter().any(|s| s.id == id) { return Err("指定された段落スタイルがありません".into()); }
    let Content::Text(old) = &doc.content else { return Err("文書ではありません".into()) };
    let mut root = package.get("word/document.xml")?;
    let body = root.child_ns_mut("body", W).ok_or("文書本文がありません")?;
    let mut index = 0;
    let mut changed = false;
    visit_body_paragraphs_mut(body, &mut |p| {
        if range.contains(&index) {
            let before = p.bytes();
            patch(p, id, keep);
            changed |= before != p.bytes();
        }
        index += 1;
        Ok(())
    })?;
    if index != old.len() || range.end > index { return Err("段落と本文が一致しません".into()); }
    if !changed { return Ok(false); }
    let styles = Styles::read(&package)?;
    let paragraphs = styles.body_styles(&root)?;
    if paragraphs.len() != old.len() { return Err("段落の数が一致しません".into()); }
    let mut updated = old.clone();
    for i in range {
        let (p, table) = &paragraphs[i];
        if paragraph_text(p) != old[i].text { return Err("段落の本文が変わっています".into()); }
        let effective = styles.resolve_table_run(p, first_run(p), table)?;
        updated[i].format = effective_paragraph_format(&effective, &styles.theme);
        updated[i].page_break_before = effective.child_ns("pPr",W)
            .and_then(|p| p.child_ns("pageBreakBefore",W)).is_some_and(on);
        updated[i].style = style(&effective, &old[i].text);
    }
    if add {
        for key in [RELS, TYPES, PATH] {
            doc.word_parts.insert(key.into(), package.parts.remove(key).unwrap());
        }
    }
    doc.content = Content::Text(updated);
    doc.word_document_xml = Some(std::sync::Arc::new(String::from_utf8(root.bytes()).unwrap()));
    doc.dirty = true;
    Ok(true)
}

#[derive(Default)]
pub(crate) struct Cache {
    package: std::sync::Weak<Package>,
    items: Vec<Choice>,
}
impl Cache {
    pub(crate) fn get(&mut self, doc: &Document) -> Vec<Choice> {
        if legacy(doc) { return vec![]; }
        if let Some(package) = &doc.package
            && !doc.word_parts.contains_key(PATH) && !doc.word_parts.contains_key(RELS) {
            let key = std::sync::Arc::downgrade(package);
            if !self.package.ptr_eq(&key) {
                self.items = choices(doc).unwrap_or_default();
                self.package = key;
            }
            return self.items.clone();
        }
        choices(doc).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_style_preserves_definitions_and_mixed_runs() {
        let mut package = write(&Document::new(Kind::Document)).unwrap();
        let definitions = format!(r#"<w:styles xmlns:w="{W}">
            <w:style w:type="paragraph" w:styleId="base"><w:hidden/><w:rPr><w:b/></w:rPr></w:style>
            <w:style w:type="character" w:styleId="char"/>
            <w:style w:type="paragraph" w:styleId="report"><w:name w:val="報告"/>
            <w:basedOn w:val="base"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
        </w:styles>"#);
        package.parts.insert(PATH.into(), definitions.clone().into_bytes());
        package.parts.insert("word/document.xml".into(), format!(r#"<w:document xmlns:w="{W}"><w:body>
            <w:p><w:pPr><w:outlineLvl w:val="4"/></w:pPr><w:r><w:t>日本語</w:t></w:r></w:p>
            <w:p><w:r><w:t>Tiếng Việt</w:t></w:r><w:r><w:rPr><w:color w:val="AA1122"/></w:rPr><w:t>📊</w:t></w:r></w:p>
            <w:p><w:r><w:t>本文</w:t></w:r></w:p>
        </w:body></w:document>"#).into_bytes());
        let mut doc = read(package).unwrap();
        let list = choices(&doc).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].to_string(), "報告");
        assert!(apply(&mut doc, 0..1, "char", false).is_err());
        assert!(!doc.dirty);
        assert!(apply(&mut doc, 0..1, "report", true).unwrap());
        let Content::Text(ps) = &doc.content else { panic!() };
        assert_eq!(ps[0].format.outline_level, Some(4));
        assert!(apply(&mut doc, 0..2, "report", false).unwrap());
        let saved = write(&doc).unwrap();
        assert_eq!(saved.parts[PATH], definitions.as_bytes());
        assert!(std::str::from_utf8(&saved.parts["word/document.xml"]).unwrap().contains("AA1122"));
        let Content::Text(ps) = read(saved).unwrap().content else { panic!() };
        for p in &ps[..2] {
            assert!(p.style.bold);
            assert_eq!(p.format.outline_level, Some(1));
        }
        assert_eq!(ps[1].text, "Tiếng Việt📊");
        assert_eq!(ps[2].format.paragraph_style_id, None);
    }
}
