//! Transactional Word header/footer authoring; untouched parts stay intact.
mod atoms;
mod diff;
use super::{Element, Node, Package, docx, docx_styles::Styles};
use crate::{Result, model::*};
use std::ops::Range;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
fn is(e: &Element, name: &str) -> bool {
    e.namespace_uri() == Some(W) && e.local() == name
}
fn child<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
    e.elements().find(|e| is(e, name))
}
fn child_mut<'a>(e: &'a mut Element, name: &str) -> Option<&'a mut Element> {
    e.elements_mut().find(|e| is(e, name))
}
fn remove(e: &mut Element, name: &str) {
    e.children
        .retain(|n| !matches!(n,Node::Element(c) if is(c,name)));
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Default,
    First,
    Even,
}
impl Variant {
    fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::First => "first",
            Self::Even => "even",
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub footer: bool,
    pub variant: Variant,
}
impl Target {
    fn kind(self) -> &'static str {
        if self.footer { "footer" } else { "header" }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Page,
    Total,
    SectionTotal,
    PageAndTotal,
}
#[derive(Debug, Clone)]
pub enum Format {
    Font(String),
    Size(f32),
    Bold(bool),
    Italic(bool),
    Underline(bool),
    UnderlineStyle(String),
    Strike(bool),
    DoubleStrike(bool),
    Script(&'static str),
    Position(i16),
    CharacterSpacing(i16),
    Highlight(&'static str),
    UnderlineColor([u8; 3]),
    VisibleUnderlineColor([u8; 3]),
    SnapToGrid(bool),
    HorizontalInVertical(bool),
    Color([u8; 3]),
}
#[derive(Debug, Clone)]
pub enum Edit {
    Text(String),
    RubyReading {
        selection: Range<usize>,
        reading: String,
        base: Option<String>,
    },
    RemoveRuby {
        selection: Range<usize>,
    },
    RubyAlignment {
        selection: Range<usize>,
        alignment: RubyAlignment,
    },
    RubySize {
        selection: Range<usize>,
        size: Option<u16>,
    },
    InsertField {
        selection: Range<usize>,
        field: Field,
    },
    Format(Format),
    FormatSelection {
        selection: Range<usize>,
        format: Format,
    },
    Align(ParagraphAlignment),
    CellTextDirection(CellTextDirection),
    CellFitText(bool),
    WordWrap(Option<bool>),
    Kinsoku(Option<bool>),
    AddParagraph,
    DeleteParagraph,
}
pub use super::docx_tables::CellTextDirection;
use super::word_runs::RubyAlignment;

pub struct View {
    pub section_count: usize,
    pub linked_to_previous: Option<bool>,
    pub paragraphs: Vec<String>,
    pub style: Style,
    pub alignment: ParagraphAlignment,
    pub cell_text_direction: Option<CellTextDirection>,
    pub cell_fit_text: Option<bool>,
    pub word_wrap: Option<bool>,
    pub kinsoku: Option<bool>,
    pub first: bool,
    pub even: bool,
}
fn xml_part(name: &str, data: &[u8]) -> bool {
    name.ends_with(".xml")
        || name.ends_with(".rels")
        || data
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(data)
            .iter()
            .find(|b| !b.is_ascii_whitespace())
            == Some(&b'<')
}
pub(super) fn source(doc: &Document) -> Result<Package> {
    if doc.kind() != Kind::Document {
        return Err("文書ではありません".into());
    }
    // Editing page text never needs to copy embedded media on every keystroke.
    let mut p = if doc.package.is_none() && doc.word_parts.is_empty() {
        docx::write(doc)?
    } else {
        let mut parts: std::collections::BTreeMap<String, Vec<u8>> = doc
            .package
            .as_deref()
            .map(|p| {
                p.parts
                    .iter()
                    .filter(|(name, data)| xml_part(name, data))
                    .map(|(name, data)| (name.clone(), data.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for (name, data) in &doc.word_parts {
            if xml_part(name, data) {
                parts.insert(name.clone(), data.clone());
            }
        }
        Package { parts }
    };
    if let Some(xml) = &doc.word_document_xml {
        p.parts
            .insert("word/document.xml".into(), xml.as_bytes().to_vec());
    }
    Ok(p)
}
fn section(root: &Element) -> Option<&Element> {
    child(root, "body").and_then(|b| child(b, "sectPr"))
}
fn selected_section(root: &Element, index: usize) -> Option<&Element> {
    let sections = docx::page_sections(root);
    sections
        .get(index.min(sections.len().saturating_sub(1)))
        .map(|(_, section)| *section)
}
fn section_mut(root: &mut Element, index: usize) -> Result<&mut Element> {
    let sections = docx::page_sections(root);
    let boundary = sections
        .get(index.min(sections.len().saturating_sub(1)))
        .filter(|(_, selected)| section(root).is_none_or(|last| !std::ptr::eq(*selected, last)))
        .map(|(end, _)| *end);
    let body = child_mut(root, "body").ok_or("文書本文がありません")?;
    if let Some(mut end) = boundary {
        return docx::paragraph_section_mut(body, &mut end)
            .ok_or("セクションが見つかりません".into());
    }
    if child(body, "sectPr").is_none() {
        body.push(body.new_child("sectPr"));
    }
    Ok(child_mut(body, "sectPr").unwrap())
}
pub(super) fn relationships(p: &Package) -> Result<Element> {
    if p.parts.contains_key("word/_rels/document.xml.rels") {
        p.get("word/_rels/document.xml.rels")
    } else {
        Ok(Element::new("Relationships").with("xmlns", REL))
    }
}
fn relation<'a>(rels: &'a Element, id: &str, kind: &str) -> Result<&'a Element> {
    let matches = rels
        .elements()
        .filter(|e| {
            e.namespace_uri() == Some(REL)
                && e.local() == "Relationship"
                && e.attr("Id") == Some(id)
        })
        .collect::<Vec<_>>();
    let [rel] = matches.as_slice() else {
        return Err("ヘッダー/フッターの参照先が未定義または重複しています".into());
    };
    if rel.attr("Type") != Some(format!("{R}/{kind}").as_str())
        || rel.attr("TargetMode") == Some("External")
    {
        return Err("ヘッダー/フッターの外部参照または種類が不正です".into());
    }
    Ok(rel)
}
fn path(section: &Element, rels: &Element, target: Target) -> Result<Option<String>> {
    let refs = section
        .elements()
        .filter(|e| {
            is(e, &format!("{}Reference", target.kind()))
                && e.attr("w:type").unwrap_or("default") == target.variant.name()
        })
        .collect::<Vec<_>>();
    if refs.len() > 1 {
        return Err("ヘッダー/フッターの参照が重複しています".into());
    }
    refs.first()
        .map(|r| {
            let rel = relation(
                rels,
                r.attr("r:id").ok_or("参照IDがありません")?,
                target.kind(),
            )?;
            super::resolve_part(
                "word/document.xml",
                rel.attr("Target").ok_or("参照先がありません")?,
            )
        })
        .transpose()
}
fn effective_path(
    root: &Element,
    rels: &Element,
    target: Target,
    index: usize,
) -> Result<(Option<String>, bool)> {
    let sections = docx::page_sections(root);
    let selected = index.min(sections.len().saturating_sub(1));
    for (ordinal, (_, section)) in sections.iter().enumerate().take(selected + 1).rev() {
        if let Some(path) = path(section, rels, target)? {
            return Ok((Some(path), ordinal != selected));
        }
    }
    Ok((None, selected > 0))
}
fn part(p: &Package, path: Option<&str>, target: Target) -> Result<Element> {
    if let Some(path) = path {
        let root = p.get(path)?;
        if !is(&root, if target.footer { "ftr" } else { "hdr" }) {
            return Err("ヘッダー/フッターのルート要素が不正です".into());
        }
        Ok(root)
    } else {
        let mut root =
            Element::new(if target.footer { "w:ftr" } else { "w:hdr" }).with("xmlns:w", W);
        root.push(Element::new("w:p"));
        super::xml::parse(&root.bytes())
    }
}
fn paragraph_paths(root: &Element, base: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    for (i, n) in root.children.iter().enumerate() {
        if let Node::Element(e) = n {
            base.push(i);
            if is(e, "p") {
                out.push(base.clone());
            } else if e.namespace_uri() == Some(W)
                && matches!(
                    e.local(),
                    "sdt" | "sdtContent" | "customXml" | "tbl" | "tr" | "tc"
                )
            {
                paragraph_paths(e, base, out);
            }
            base.pop();
        }
    }
}
fn paths(root: &Element) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    paragraph_paths(root, &mut Vec::new(), &mut out);
    out
}

fn table_cell_context<'a>(
    root: &Element,
    path: &'a [usize],
    package: &Package,
) -> Result<Option<(&'a [usize], super::docx_tables::Table, usize)>> {
    for end in 1..path.len() {
        let table_path = &path[..end];
        let table = at(root, table_path)?;
        if !is(table, "tbl") {
            continue;
        }
        let positions = paths(table);
        let plan = super::docx_tables::read_for_layout(table, Some(package))?;
        let Some(paragraph) = positions.iter().position(|p| p == &path[end..]) else {
            return Ok(None);
        };
        return Ok(plan
            .tables
            .into_iter()
            .next()
            .filter(|_| positions.len() == plan.paragraphs)
            .map(|table| (table_path, table, paragraph)));
    }
    Ok(None)
}
fn at<'a>(e: &'a Element, path: &[usize]) -> Result<&'a Element> {
    if let Some((i, rest)) = path.split_first() {
        if let Some(Node::Element(c)) = e.children.get(*i) {
            at(c, rest)
        } else {
            Err("段落の位置が不正です".into())
        }
    } else {
        Ok(e)
    }
}
fn at_mut<'a>(e: &'a mut Element, path: &[usize]) -> Result<&'a mut Element> {
    if let Some((i, rest)) = path.split_first() {
        if let Some(Node::Element(c)) = e.children.get_mut(*i) {
            at_mut(c, rest)
        } else {
            Err("段落の位置が不正です".into())
        }
    } else {
        Ok(e)
    }
}
pub(super) fn flags(p: &Package, root: &Element, section_index: usize) -> Result<(bool, bool)> {
    let first = selected_section(root, section_index)
        .and_then(|s| child(s, "titlePg"))
        .is_some_and(super::docx_styles::on);
    let even =
        if let Some(path) = super::docx_theme::related_part(p, "settings", "word/settings.xml")? {
            child(&p.get(&path)?, "evenAndOddHeaders").is_some_and(super::docx_styles::on)
        } else {
            false
        };
    Ok((first, even))
}
pub fn view(doc: &Document, target: Target, index: usize) -> Result<View> {
    view_at(doc, target, index, usize::MAX)
}

pub(super) fn normalize_legacy_runs(paragraph: &mut Element) -> Result<()> {
    let runs = atoms::read(paragraph)?;
    atoms::write(paragraph, runs);
    Ok(())
}

pub(crate) fn view_at(
    doc: &Document,
    target: Target,
    index: usize,
    section_index: usize,
) -> Result<View> {
    view_at_selection(doc, target, index, section_index, None)
}

pub(crate) fn view_at_selection(
    doc: &Document,
    target: Target,
    index: usize,
    section_index: usize,
    selection_start: Option<usize>,
) -> Result<View> {
    let p = source(doc)?;
    let root = p.get("word/document.xml")?;
    let rels = relationships(&p)?;
    let (path, inherited) = effective_path(&root, &rels, target, section_index)?;
    let part = part(&p, path.as_deref(), target)?;
    let locations = paths(&part);
    let paragraphs = locations
        .iter()
        .map(|path| atoms::read(at(&part, path)?).map(|a| atoms::text(&a)))
        .collect::<Result<Vec<_>>>()?;
    let index = index.min(locations.len().saturating_sub(1));
    let (style, alignment) = if let Some(path) = locations.get(index) {
        let para = at(&part, path)?;
        let styles = Styles::read(&p)?;
        let selected = selection_start
            .map(|start| {
                atoms::read(para)
                    .map(|atoms| atoms::prototype(&atoms, start.saturating_add(1), para))
            })
            .transpose()?;
        let effective = if let Some(atom) = &selected {
            styles.resolve_run(para, Some(&atom.prototype))?
        } else {
            styles.resolve(para)?
        };
        (
            docx::style(
                &effective,
                selected
                    .as_ref()
                    .map_or(paragraphs[index].as_str(), |atom| atom.text.as_str()),
            ),
            docx::paragraph_format(&effective).alignment,
        )
    } else {
        (Style::default(), ParagraphAlignment::Left)
    };
    let (first, even) = flags(&p, &root, section_index)?;
    let section_count = docx::page_sections(&root).len().max(1);
    let direct = locations
        .get(index)
        .map(|path| at(&part, path))
        .transpose()?
        .and_then(|para| child(para, "pPr"));
    let setting = |name| {
        direct
            .and_then(|props| child(props, name))
            .map(super::docx_styles::on)
    };
    let cell_settings = locations
        .get(index)
        .and_then(|path| table_cell_context(&part, path, &p).ok().flatten())
        .and_then(|(_, table, paragraph)| {
            super::docx_tables::cell_at(&table, paragraph)
                .map(|cell| (cell.text_direction, cell.fit_text))
        });
    Ok(View {
        section_count,
        linked_to_previous: (section_count > 1 && section_index != 0).then_some(inherited),
        paragraphs: if paragraphs.is_empty() {
            vec![String::new()]
        } else {
            paragraphs
        },
        style,
        alignment,
        cell_text_direction: cell_settings.map(|(direction, _)| direction),
        cell_fit_text: cell_settings.map(|(_, fit)| fit),
        word_wrap: setting("wordWrap"),
        kinsoku: setting("kinsoku"),
        first,
        even,
    })
}

pub(crate) fn ruby_at(
    doc: &Document,
    target: Target,
    index: usize,
    section_index: usize,
    selection: Range<usize>,
) -> Result<Option<super::word_runs::RubyTarget>> {
    let atoms = ruby_paragraph_atoms(doc, target, index, section_index)?;
    Ok(atoms.and_then(|atoms| atoms::ruby_at(&atoms, selection)))
}

pub(crate) fn can_insert_ruby(
    doc: &Document,
    target: Target,
    index: usize,
    section_index: usize,
    selection: Range<usize>,
) -> bool {
    ruby_paragraph_atoms(doc, target, index, section_index)
        .ok()
        .flatten()
        .is_some_and(|atoms| atoms::ruby_source(&atoms, &selection).is_ok())
}

fn ruby_paragraph_atoms(
    doc: &Document,
    target: Target,
    index: usize,
    section_index: usize,
) -> Result<Option<Vec<atoms::Atom>>> {
    let package = source(doc)?;
    let root = package.get("word/document.xml")?;
    let rels = relationships(&package)?;
    let (path, _) = effective_path(&root, &rels, target, section_index)?;
    let part = part(&package, path.as_deref(), target)?;
    let locations = paths(&part);
    let Some(location) = locations.get(index) else {
        return Ok(None);
    };
    Ok(Some(atoms::read(at(&part, location)?)?))
}
fn rels_path(part: &str) -> String {
    let (directory, name) = part.rsplit_once('/').unwrap_or(("", part));
    format!("{directory}/_rels/{name}.rels")
        .trim_start_matches('/')
        .into()
}
fn copy_part_relationships(package: &mut Package, source: &str, destination: &str) -> Result<()> {
    let path = rels_path(source);
    if !package.parts.contains_key(&path) {
        return Ok(());
    }
    let mut relationships = package.get(&path)?;
    for relation in relationships
        .elements_mut()
        .filter(|e| e.namespace_uri() == Some(REL) && e.local() == "Relationship")
    {
        if relation.attr("TargetMode") == Some("External") {
            continue;
        }
        if let Some(target) = relation.attr("Target") {
            let target = super::resolve_part(source, target)?;
            relation.set("Target", &format!("/{target}"));
        }
    }
    package.put(&rels_path(destination), &relationships);
    Ok(())
}
fn unique_part(p: &Package, kind: &str) -> String {
    (1..)
        .map(|i| format!("word/{kind}{i}.xml"))
        .find(|n| !p.parts.contains_key(n) && !p.parts.contains_key(&rels_path(n)))
        .unwrap()
}
pub(super) fn add_relation(rels: &mut Element, kind: &str, path: &str) -> String {
    let id = (1..)
        .map(|i| format!("wxele{i}"))
        .find(|id| !rels.elements().any(|r| r.attr("Id") == Some(id.as_str())))
        .unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", &id)
            .with("Type", &format!("{R}/{kind}"))
            .with("Target", &format!("/{path}")),
    );
    id
}
pub(super) fn content_type(p: &mut Package, path: &str, kind: &str) -> Result<()> {
    let mut types = p.get("[Content_Types].xml")?;
    let name = format!("/{path}");
    if !types.elements().any(|e| {
        e.namespace_uri() == Some("http://schemas.openxmlformats.org/package/2006/content-types")
            && e.local() == "Override"
            && e.attr("PartName") == Some(name.as_str())
    }) {
        types.push(types.new_child("Override").with("PartName", &name).with(
            "ContentType",
            &format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"),
        ));
        p.put("[Content_Types].xml", &types);
    }
    Ok(())
}
fn commit(doc: &mut Document, before: &Package, after: Package, root: &Element) {
    for (name, data) in after.parts {
        if name != "word/document.xml"
            && (doc.package.is_none() || before.parts.get(&name) != Some(&data))
        {
            doc.word_parts.insert(name, data);
        }
    }
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(root.bytes()).expect("XML is UTF-8"),
    ));
    doc.dirty = true;
}

fn replace_reference(section: &mut Element, target: Target, id: Option<&str>) {
    let name = format!("{}Reference", target.kind());
    section.children.retain(|node| {
        !matches!(
            node, Node::Element(e) if is(e, &name)
                && e.attr("w:type").unwrap_or("default") == target.variant.name()
        )
    });
    if let Some(id) = id {
        section.push(
            section
                .new_child(&name)
                .with("w:type", target.variant.name())
                .with("r:id", id),
        );
    }
    docx::order_section_properties(section);
}

pub(crate) fn set_section_link(
    doc: &mut Document,
    target: Target,
    section_index: usize,
    linked: bool,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let before = source(doc)?;
    let mut root = before.get("word/document.xml")?;
    if section_index == 0 || section_index >= docx::page_sections(&root).len() {
        return Ok(false);
    }
    let mut rels = relationships(&before)?;
    let (previous, inherited) = effective_path(&root, &rels, target, section_index)?;
    if linked == inherited {
        return Ok(false);
    }
    let mut package = before.clone();
    let id = if linked {
        None
    } else {
        let content = part(&package, previous.as_deref(), target)?;
        let path = unique_part(&package, target.kind());
        if let Some(source) = previous {
            copy_part_relationships(&mut package, &source, &path)?;
        }
        package.put(&path, &content);
        content_type(&mut package, &path, target.kind())?;
        let id = add_relation(&mut rels, target.kind(), &path);
        package.put("word/_rels/document.xml.rels", &rels);
        Some(id)
    };
    replace_reference(
        section_mut(&mut root, section_index)?,
        target,
        id.as_deref(),
    );
    commit(doc, &before, package, &root);
    Ok(true)
}
fn validate_text(text: &str) -> Result<()> {
    if text.len() > 65536
        || text
            .chars()
            .any(|c| (c < ' ' && !matches!(c, '\t' | '\n')) || matches!(c, '\u{fffe}' | '\u{ffff}'))
    {
        return Err("ヘッダー/フッターの文字列が不正、または64KiBを超えています".into());
    }
    Ok(())
}
fn property(run: &mut Element, name: &str, value: Element) {
    if child(run, "rPr").is_none() {
        run.children.insert(0, Node::Element(run.new_child("rPr")));
    }
    let props = child_mut(run, "rPr").unwrap();
    let mut retained = child(props, name).cloned().unwrap_or_else(|| value.clone());
    let attributes: &[&str] = match name {
        "rFonts" => &["w:ascii", "w:hAnsi", "w:cs", "w:eastAsia"],
        "eastAsianLayout" => &["w:vert", "w:combine"],
        _ => &["w:val"],
    };
    for key in attributes {
        if let Some(v) = value.attr(key) {
            retained.set(key, v);
        }
    }
    if name == "rFonts" {
        for key in [
            "w:asciiTheme",
            "w:hAnsiTheme",
            "w:eastAsiaTheme",
            "w:cstheme",
        ] {
            retained.remove_attribute(key);
        }
    }
    if name == "color" {
        for key in ["w:themeColor", "w:themeTint", "w:themeShade"] {
            retained.remove_attribute(key);
        }
    }
    remove(props, name);
    props.push(retained);
    docx::order_run_properties(props);
}
pub(super) fn format_runs(e: &mut Element, format: &Format) -> Result<()> {
    if e.namespace_uri() != Some(W)
        || matches!(
            e.local(),
            "rPr" | "pPrChange" | "rPrChange" | "drawing" | "pict" | "object"
        )
    {
        return Ok(());
    }
    if is(e, "r") {
        let (name, value) = match format {
            Format::Font(font) => {
                if font.trim().is_empty() || font.len() > 128 || font.chars().any(char::is_control)
                {
                    return Err("フォント名が不正です".into());
                }
                (
                    "rFonts",
                    e.new_child("rFonts")
                        .with("w:ascii", font)
                        .with("w:hAnsi", font)
                        .with("w:cs", font)
                        .with("w:eastAsia", font),
                )
            }
            Format::Size(size) => {
                if !size.is_finite() || !(1. ..=409.).contains(size) {
                    return Err("文字サイズは1〜409ptで指定してください".into());
                }
                (
                    "sz",
                    e.new_child("sz")
                        .with("w:val", &((size * 2.).round() as u32).to_string()),
                )
            }
            Format::Bold(v) => (
                "b",
                e.new_child("b").with("w:val", if *v { "1" } else { "0" }),
            ),
            Format::Italic(v) => (
                "i",
                e.new_child("i").with("w:val", if *v { "1" } else { "0" }),
            ),
            Format::Underline(v) => (
                "u",
                e.new_child("u")
                    .with("w:val", if *v { "single" } else { "none" }),
            ),
            Format::UnderlineStyle(value) => {
                if value.is_empty()
                    || value.len() > 64
                    || !value.bytes().all(|b| b.is_ascii_alphabetic())
                {
                    return Err("下線の種類が不正です".into());
                }
                ("u", e.new_child("u").with("w:val", value))
            }
            Format::Strike(v) => (
                "strike",
                e.new_child("strike")
                    .with("w:val", if *v { "1" } else { "0" }),
            ),
            Format::DoubleStrike(v) => (
                "dstrike",
                e.new_child("dstrike")
                    .with("w:val", if *v { "1" } else { "0" }),
            ),
            Format::Script(value) => ("vertAlign", e.new_child("vertAlign").with("w:val", value)),
            Format::Position(value) => (
                "position",
                e.new_child("position").with("w:val", &value.to_string()),
            ),
            Format::CharacterSpacing(twips) => (
                "spacing",
                e.new_child("spacing").with("w:val", &twips.to_string()),
            ),
            Format::Highlight(value) => {
                ("highlight", e.new_child("highlight").with("w:val", value))
            }
            Format::UnderlineColor([r, g, b]) | Format::VisibleUnderlineColor([r, g, b]) => {
                if matches!(format, Format::VisibleUnderlineColor(_))
                    && child(e, "rPr")
                        .and_then(|props| child(props, "u"))
                        .is_none_or(|underline| underline.attr("w:val") == Some("none"))
                {
                    property(e, "u", e.new_child("u").with("w:val", "single"));
                }
                if let Some(underline) = child_mut(e, "rPr").and_then(|props| child_mut(props, "u"))
                {
                    for attribute in ["w:themeColor", "w:themeTint", "w:themeShade"] {
                        underline.remove_attribute(attribute);
                    }
                    underline.set("w:color", &format!("{r:02X}{g:02X}{b:02X}"));
                }
                return Ok(());
            }
            Format::SnapToGrid(v) => (
                "snapToGrid",
                e.new_child("snapToGrid")
                    .with("w:val", if *v { "1" } else { "0" }),
            ),
            Format::HorizontalInVertical(enabled) => {
                let mut layout = e
                    .new_child("eastAsianLayout")
                    .with("w:vert", if *enabled { "1" } else { "0" });
                if *enabled {
                    layout.set("w:combine", "0");
                }
                ("eastAsianLayout", layout)
            }
            Format::Color(rgb) => (
                "color",
                e.new_child("color").with(
                    "w:val",
                    &format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
                ),
            ),
        };
        property(e, name, value);
        return Ok(());
    }
    for c in e.elements_mut() {
        format_runs(c, format)?;
    }
    Ok(())
}
pub fn edit(doc: &mut Document, target: Target, index: usize, edit: Edit) -> Result<bool> {
    edit_at(doc, target, index, usize::MAX, edit).map(|selection| selection.is_some())
}

pub(crate) fn edit_at(
    doc: &mut Document,
    target: Target,
    index: usize,
    section_index: usize,
    edit: Edit,
) -> Result<Option<usize>> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let before = source(doc)?;
    let mut package = before.clone();
    let mut root = package.get("word/document.xml")?;
    section_mut(&mut root, section_index)?;
    let mut rels = relationships(&package)?;
    let (old_path, inherited) = effective_path(&root, &rels, target, section_index)?;
    let mut header = part(&package, old_path.as_deref(), target)?;
    let mut locations = paths(&header);
    if locations.is_empty() {
        header.push(header.new_child("p"));
        locations = paths(&header);
    }
    let location = locations
        .get(index)
        .ok_or("ヘッダー/フッターの段落がありません")?
        .clone();
    let original = header.bytes();
    let mut selected = index;
    match edit {
        Edit::CellFitText(enabled) => {
            let Some((table_path, table, paragraph)) =
                table_cell_context(&header, &location, &package)?
            else {
                return Ok(None);
            };
            if super::docx_tables::cell_at(&table, paragraph)
                .is_none_or(|cell| cell.fit_text == enabled)
            {
                return Ok(None);
            }
            let props = super::docx_tables::cell_properties_at_mut(
                at_mut(&mut header, table_path)?,
                &table,
                paragraph,
            )?;
            super::docx_tables::set_cell_fit_text(props, enabled);
        }
        Edit::CellTextDirection(direction) => {
            let Some((table_path, table, paragraph)) =
                table_cell_context(&header, &location, &package)?
            else {
                return Ok(None);
            };
            super::docx_tables::edit_cell_direction(
                at_mut(&mut header, table_path)?,
                &table,
                paragraph,
                direction,
            )?;
        }
        Edit::RubyReading {
            selection,
            reading,
            base,
        } => {
            validate_text(&reading)?;
            if !super::word_selection::valid_ruby_text(&reading) {
                return Err("読み仮名を入力してください".into());
            }
            if let Some(base) = base.as_deref() {
                validate_text(base)?;
                if !super::word_selection::valid_ruby_text(base) {
                    return Err("有効な親文字を入力してください".into());
                }
            }
            let paragraph = at(&header, &location)?;
            let mut atoms = atoms::read(paragraph)?;
            match atoms::edit_ruby(&mut atoms, selection.clone(), &reading, base.as_deref())? {
                Some(false) => return Ok(None),
                Some(true) => {}
                None if base.is_some() => {
                    return Err("既存のルビの親文字全体を選択してください".into());
                }
                None => {
                    let (source, base) = atoms::ruby_source(&atoms, &selection)?;
                    let styles = Styles::read(&package)?;
                    let table_styles = styles
                        .body_styles(&header)?
                        .into_iter()
                        .find(|(p, _)| std::ptr::eq(*p, paragraph))
                        .map(|(_, layers)| layers);
                    let effective = styles.resolve_table_run(
                        paragraph,
                        Some(&source.prototype),
                        table_styles.as_deref().unwrap_or_default(),
                    )?;
                    let size = (docx::style(&effective, &base).size * 2.)
                        .round()
                        .clamp(1., 818.) as u16;
                    let vertical = table_cell_context(&header, &location, &package)
                        .ok()
                        .flatten()
                        .is_some_and(|(_, table, index)| {
                            super::docx_tables::cell_at(&table, index).is_some_and(|cell| {
                                cell.text_direction == CellTextDirection::Vertical
                            })
                        });
                    let alignment = if vertical { "rightVertical" } else { "center" };
                    atoms =
                        atoms::insert_ruby(&atoms, selection, &reading, size, alignment, |run| {
                            if !styles.has_explicit_ruby_run_size(run)? {
                                let effective = styles.resolve_table_run(
                                    paragraph,
                                    Some(run),
                                    table_styles.as_deref().unwrap_or_default(),
                                )?;
                                let run_size =
                                    (docx::style(&effective, &docx::paragraph_text(run)).size * 2.)
                                        .round()
                                        .clamp(1., 2000.)
                                        as u16;
                                if run_size != size {
                                    super::word_runs::apply_ruby_base_size(
                                        run,
                                        &run_size.to_string(),
                                    );
                                }
                            }
                            Ok(())
                        })?;
                }
            }
            atoms::write(at_mut(&mut header, &location)?, atoms);
        }
        Edit::RubyAlignment {
            selection,
            alignment,
        } => {
            if !super::word_selection::ruby_alignment_supported(doc, alignment) {
                return Err("ルビの配置を変更するには DOCX で保存してください".into());
            }
            let paragraph = at_mut(&mut header, &location)?;
            let mut atoms = atoms::read(paragraph)?;
            let changed = atoms::update_existing_ruby(&mut atoms, selection, |ruby| {
                Ok(super::word_selection::update_ruby_alignment(
                    ruby,
                    alignment.word_value(),
                ))
            })?
            .ok_or("既存のルビの親文字全体を選択してください")?;
            if !changed {
                return Ok(None);
            }
            atoms::write(paragraph, atoms);
        }
        Edit::RubySize { selection, size } => {
            let styles = Styles::read(&package)?;
            let paragraph = at(&header, &location)?;
            let mut atoms = atoms::read(paragraph)?;
            let table_styles = if size.is_none() {
                styles
                    .body_styles(&header)?
                    .into_iter()
                    .find(|(p, _)| std::ptr::eq(*p, paragraph))
                    .map(|(_, layers)| layers)
            } else {
                None
            };
            let changed = atoms::update_existing_ruby(&mut atoms, selection, |ruby| {
                let size = match size {
                    Some(size) => size,
                    None => {
                        let mut run = ruby
                            .child_ns("rubyBase", W)
                            .and_then(super::docx_styles::first_run)
                            .cloned()
                            .ok_or("ルビの親文字がありません")?;
                        if !styles.has_explicit_ruby_run_size(&run)?
                            && let Some(size) = super::word_runs::ruby_base_size(ruby.child_ns("rubyPr", W))
                        {
                            super::word_runs::apply_ruby_base_size(&mut run, size);
                        }
                        let effective = styles.resolve_table_run(
                            paragraph,
                            Some(&run),
                            table_styles.as_deref().unwrap_or_default(),
                        )?;
                        super::word_selection::default_edit_ruby_size(
                            docx::style(&effective, &docx::paragraph_text(&run)).size,
                        )
                    }
                };
                super::word_selection::update_ruby_size(ruby, size, &styles)
            })?
            .ok_or("既存のルビの親文字全体を選択してください")?;
            if !changed {
                return Ok(None);
            }
            atoms::write(at_mut(&mut header, &location)?, atoms);
        }
        Edit::RemoveRuby { selection } => {
            let paragraph = at_mut(&mut header, &location)?;
            let mut atoms = atoms::read(paragraph)?;
            atoms::remove_ruby(&mut atoms, selection, &Styles::read(&package)?)?;
            atoms::write(paragraph, atoms);
        }
        Edit::Text(text) => {
            validate_text(&text)?;
            let para = at_mut(&mut header, &location)?;
            let atoms = atoms::read(para)?;
            let old = atoms::text(&atoms);
            if old == text {
                return Ok(None);
            }
            let changes = atoms::changes(&atoms, &old, &text);
            let mut atoms = atoms;
            for (range, replacement) in changes.into_iter().rev() {
                let source = atoms::prototype(&atoms, range.start, para);
                let replacement = vec![atoms::literal(&source, &text[replacement])];
                atoms = atoms::replace(&atoms, range, replacement)?;
            }
            atoms::write(para, atoms);
        }
        Edit::InsertField { selection, field } => {
            let para = at_mut(&mut header, &location)?;
            let atoms = atoms::read(para)?;
            let source = atoms::prototype(&atoms, selection.start, para);
            let replacement = atoms::field(&source, field);
            let atoms = atoms::replace(&atoms, selection, replacement)?;
            validate_text(&atoms::text(&atoms))?;
            atoms::write(para, atoms);
        }
        Edit::Format(format) => {
            let para = at_mut(&mut header, &location)?;
            if super::docx_styles::first_run(para).is_none() {
                let mut run = para.new_child("r");
                run.push(run.value_child("t", ""));
                para.push(run);
            }
            format_runs(para, &format)?;
        }
        Edit::FormatSelection { selection, format } => {
            let para = at_mut(&mut header, &location)?;
            let atoms = atoms::format_selection(atoms::read(para)?, selection, &format)?;
            atoms::write(para, atoms);
        }
        Edit::Align(align) => {
            let para = at_mut(&mut header, &location)?;
            if child(para, "pPr").is_none() {
                para.children
                    .insert(0, Node::Element(para.new_child("pPr")));
            }
            let props = child_mut(para, "pPr").unwrap();
            docx::set_value_property(
                props,
                "jc",
                match align {
                    ParagraphAlignment::Left => "left",
                    ParagraphAlignment::Center => "center",
                    ParagraphAlignment::Right => "right",
                    ParagraphAlignment::Justify => "both",
                    ParagraphAlignment::Distributed => "distribute",
                },
            );
            docx::order_paragraph_properties(props);
        }
        Edit::WordWrap(value) | Edit::Kinsoku(value) => {
            let name = if matches!(edit, Edit::WordWrap(_)) {
                "wordWrap"
            } else {
                "kinsoku"
            };
            let para = at_mut(&mut header, &location)?;
            let old = child(para, "pPr")
                .and_then(|props| child(props, name))
                .map(super::docx_styles::on);
            if old == value {
                return Ok(None);
            }
            if child(para, "pPr").is_none() {
                para.children
                    .insert(0, Node::Element(para.new_child("pPr")));
            }
            let props = child_mut(para, "pPr").unwrap();
            if let Some(enabled) = value {
                docx::set_value_property(props, name, if enabled { "1" } else { "0" });
                docx::order_paragraph_properties(props);
            } else {
                remove(props, name);
            }
        }
        Edit::AddParagraph => {
            let old = at(&header, &location)?;
            let mut new = old.new_child("p");
            if let Some(props) = child(old, "pPr") {
                let mut props = props.clone();
                remove(&mut props, "pPrChange");
                remove(&mut props, "sectPr");
                new.push(props);
            }
            let mut run = old.new_child("r");
            if let Some(props) = super::docx_styles::first_run(old).and_then(|r| child(r, "rPr")) {
                let mut props = props.clone();
                remove(&mut props, "rPrChange");
                run.push(props);
            }
            run.push(run.value_child("t", ""));
            new.push(run);
            let (last, parent) = location.split_last().unwrap();
            at_mut(&mut header, parent)?
                .children
                .insert(last + 1, Node::Element(new));
            selected += 1;
        }
        Edit::DeleteParagraph => {
            super::docx_tables::validate_removal(
                at(&header, &location)?,
                &super::docx_tables::markers(&header),
            )?;
            let owning_cell = |path: &[usize]| {
                (1..path.len())
                    .rev()
                    .find(|&end| at(&header, &path[..end]).is_ok_and(|element| is(element, "tc")))
            };
            let cell_depth = owning_cell(&location);
            let adjacent = cell_depth.and_then(|depth| {
                locations
                    .iter()
                    .enumerate()
                    .filter(|&(other, path)| {
                        other != index
                            && path.starts_with(&location[..depth])
                            && owning_cell(path) == Some(depth)
                    })
                    .min_by_key(|&(other, _)| other.abs_diff(index))
                    .map(|(other, _)| other)
            });
            if locations.len() == 1 || (cell_depth.is_some() && adjacent.is_none()) {
                let para = at_mut(&mut header, &location)?;
                atoms::write(para, vec![]);
            } else {
                let (last, parent) = location.split_last().unwrap();
                at_mut(&mut header, parent)?.children.remove(*last);
                selected = adjacent.map_or(index.saturating_sub(1), |other| {
                    if other > index { other - 1 } else { other }
                });
            }
        }
    }
    if header.bytes() == original {
        return Ok(None);
    }
    // Isolate a part shared by multiple variants before changing its contents.
    let shared = if let Some(path) = &old_path {
        let mut count = 0;
        for r in docx::page_sections(&root)
            .into_iter()
            .flat_map(|(_, section)| section.elements())
            .filter(|e| is(e, "headerReference") || is(e, "footerReference"))
        {
            if let Some(id) = r.attr("r:id")
                && let Some(rel) = rels.elements().find(|r| {
                    r.namespace_uri() == Some(REL)
                        && r.local() == "Relationship"
                        && r.attr("Id") == Some(id)
                })
                && let Some(target) = rel.attr("Target")
                && super::resolve_part("word/document.xml", target)? == *path
            {
                count += 1;
            }
        }
        count > 1
    } else {
        false
    };
    let new_reference = old_path.is_none() || shared || inherited;
    let path = if new_reference {
        let path = unique_part(&package, target.kind());
        if let Some(source) = &old_path {
            copy_part_relationships(&mut package, source, &path)?;
        }
        let id = add_relation(&mut rels, target.kind(), &path);
        replace_reference(section_mut(&mut root, section_index)?, target, Some(&id));
        path
    } else {
        old_path.unwrap()
    };
    package.put(&path, &header);
    if new_reference {
        package.put("word/_rels/document.xml.rels", &rels);
    }
    content_type(&mut package, &path, target.kind())?;
    commit(doc, &before, package, &root);
    Ok(Some(selected))
}
pub(super) fn settings_for_edit(package: &mut Package) -> Result<(String, Element)> {
    let mut rels = relationships(package)?;
    let settings_path = super::docx_theme::related_part(package, "settings", "word/settings.xml")?
        .unwrap_or_else(|| unique_part(package, "settings"));
    if !rels.elements().any(|r| {
        r.namespace_uri() == Some(REL)
            && r.local() == "Relationship"
            && r.attr("Type") == Some(format!("{R}/settings").as_str())
    }) {
        add_relation(&mut rels, "settings", &settings_path);
        package.put("word/_rels/document.xml.rels", &rels);
    }
    let settings = if package.parts.contains_key(&settings_path) {
        package.get(&settings_path)?
    } else {
        super::xml::parse(format!(r#"<w:settings xmlns:w="{W}"/>"#).as_bytes())?
    };
    if !is(&settings, "settings") {
        return Err("Word 設定の名前空間が不正です".into());
    }
    Ok((settings_path, settings))
}

fn insert_setting(settings: &mut Element, setting: Element) {
    // CT_Settings sequence from the Open XML SDK schema. Insert after
    // preceding vocabulary members without reordering existing extensions.
    let order = [
        "writeProtection",
        "view",
        "zoom",
        "removePersonalInformation",
        "removeDateAndTime",
        "doNotDisplayPageBoundaries",
        "displayBackgroundShape",
        "printPostScriptOverText",
        "printFractionalCharacterWidth",
        "printFormsData",
        "embedTrueTypeFonts",
        "embedSystemFonts",
        "saveSubsetFonts",
        "saveFormsData",
        "mirrorMargins",
        "alignBordersAndEdges",
        "bordersDoNotSurroundHeader",
        "bordersDoNotSurroundFooter",
        "gutterAtTop",
        "hideSpellingErrors",
        "hideGrammaticalErrors",
        "activeWritingStyle",
        "proofState",
        "formsDesign",
        "attachedTemplate",
        "linkStyles",
        "stylePaneFormatFilter",
        "stylePaneSortMethod",
        "documentType",
        "mailMerge",
        "revisionView",
        "trackRevisions",
        "doNotTrackMoves",
        "doNotTrackFormatting",
        "documentProtection",
        "autoFormatOverride",
        "styleLockTheme",
        "styleLockQFSet",
        "defaultTabStop",
        "autoHyphenation",
        "consecutiveHyphenLimit",
        "hyphenationZone",
        "doNotHyphenateCaps",
        "showEnvelope",
        "summaryLength",
        "clickAndTypeStyle",
        "defaultTableStyle",
        "evenAndOddHeaders",
    ];
    let preceding = order
        .iter()
        .position(|name| *name == setting.local())
        .unwrap();
    let position = settings.children.iter().rposition(|node| {
        matches!(node, Node::Element(e) if e.namespace_uri() == Some(W) && order[..preceding].contains(&e.local()))
    }).map_or(0, |index| index + 1);
    settings.children.insert(position, Node::Element(setting));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingLayout {
    Standard,
    Top,
    Facing,
}

impl std::fmt::Display for BindingLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Standard => "標準",
            Self::Top => "上綴じ",
            Self::Facing => "見開き余白",
        })
    }
}

fn binding_layout_in(package: &Package) -> Result<BindingLayout> {
    let Some(path) = super::docx_theme::related_part(package, "settings", "word/settings.xml")?
    else {
        return Ok(BindingLayout::Standard);
    };
    let settings = package.get(&path)?;
    Ok(
        if child(&settings, "mirrorMargins").is_some_and(super::docx_styles::on) {
            BindingLayout::Facing
        } else if super::docx_headers::Headers::gutter_at_top(&settings) {
            BindingLayout::Top
        } else {
            BindingLayout::Standard
        },
    )
}

pub(crate) fn binding_layout(doc: &Document) -> Result<BindingLayout> {
    super::word_package(doc).map_or(Ok(BindingLayout::Standard), |p| binding_layout_in(&p))
}

pub(crate) fn set_binding_layout(doc: &mut Document, layout: BindingLayout) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if binding_layout(doc)? == layout {
        return Ok(false);
    }
    let before = source(doc)?;
    let mut package = before.clone();
    let root = package.get("word/document.xml")?;
    let (path, mut settings) = settings_for_edit(&mut package)?;
    for (name, enabled) in [
        ("mirrorMargins", layout == BindingLayout::Facing),
        ("gutterAtTop", layout == BindingLayout::Top),
    ] {
        remove(&mut settings, name);
        if enabled {
            let setting = settings.new_child(name);
            insert_setting(&mut settings, setting);
        }
    }
    package.put(&path, &settings);
    content_type(&mut package, &path, "settings")?;
    commit(doc, &before, package, &root);
    Ok(true)
}

fn tab_interval(package: &Package) -> Result<f32> {
    use super::docx_headers::{DEFAULT_TAB_INTERVAL, tab_interval_twips};
    let Some(path) = super::docx_theme::related_part(package, "settings", "word/settings.xml")?
    else {
        return Ok(DEFAULT_TAB_INTERVAL);
    };
    let settings = package.get(&path)?;
    Ok(tab_interval_twips(&settings).map_or(DEFAULT_TAB_INTERVAL, |value| f32::from(value) / 20.))
}

pub(crate) fn unbalanced_columns(doc: &Document) -> Result<bool> {
    compat_flag(doc, "noColumnBalance")
}

pub(crate) fn keep_soft_break_ragged(doc: &Document) -> Result<bool> {
    compat_flag(doc, "doNotExpandShiftReturn")
}

fn compat_flag(doc: &Document, name: &str) -> Result<bool> {
    let Some(package) = super::word_package(doc) else {
        return Ok(false);
    };
    let Some(path) = super::docx_theme::related_part(&package, "settings", "word/settings.xml")?
    else {
        return Ok(false);
    };
    Ok(child(&package.get(&path)?, "compat")
        .and_then(|compat| child(compat, name))
        .is_some_and(super::docx_styles::on))
}

const COLUMN_BALANCE_PREDECESSORS: &[&str] = &[
    "useSingleBorderforContiguousCells",
    "wpJustification",
    "noTabHangInd",
    "noLeading",
    "spaceForUL",
];

pub(crate) fn set_unbalanced_columns(doc: &mut Document, enabled: bool) -> Result<bool> {
    set_compat_flag(doc, "noColumnBalance", COLUMN_BALANCE_PREDECESSORS, enabled)
}

pub(crate) fn set_keep_soft_break_ragged(doc: &mut Document, enabled: bool) -> Result<bool> {
    let preceding = [
        COLUMN_BALANCE_PREDECESSORS,
        &[
            "noColumnBalance",
            "balanceSingleByteDoubleByteWidth",
            "noExtraLineSpacing",
            "doNotLeaveBackslashAlone",
            "ulTrailSpace",
        ],
    ]
    .concat();
    set_compat_flag(doc, "doNotExpandShiftReturn", &preceding, enabled)
}

fn set_compat_flag(
    doc: &mut Document,
    name: &str,
    preceding: &[&str],
    enabled: bool,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if compat_flag(doc, name)? == enabled {
        return Ok(false);
    }
    let before = source(doc)?;
    let mut package = before.clone();
    let root = package.get("word/document.xml")?;
    let (path, mut settings) = settings_for_edit(&mut package)?;
    if child(&settings, "compat").is_none() {
        let compat = settings.new_child("compat");
        // CT_Settings places compatibility before document variables, revision IDs and theme settings.
        let following = [
            "docVars",
            "rsids",
            "uiCompat97To2003",
            "attachedSchema",
            "themeFontLang",
            "clrSchemeMapping",
            "doNotIncludeSubdocsInStats",
            "doNotAutoCompressPictures",
            "forceUpgrade",
            "captions",
            "readModeInkLockDown",
            "smartTagType",
            "shapeDefaults",
            "doNotEmbedSmartTags",
            "decimalSymbol",
            "listSeparator",
        ];
        let at = settings
            .children
            .iter()
            .position(|node| {
                let Node::Element(element) = node else {
                    return false;
                };
                match element.namespace_uri() {
                    Some(W) => following.contains(&element.local()),
                    Some("http://schemas.openxmlformats.org/officeDocument/2006/math") => {
                        element.local() == "mathPr"
                    }
                    Some("http://schemas.openxmlformats.org/schemaLibrary/2006/main") => {
                        element.local() == "schemaLibrary"
                    }
                    Some(
                        "http://schemas.microsoft.com/office/word/2010/wordml"
                        | "http://schemas.microsoft.com/office/word/2012/wordml",
                    ) => true,
                    _ => false,
                }
            })
            .unwrap_or(settings.children.len());
        settings.children.insert(at, Node::Element(compat));
    }
    let compat = child_mut(&mut settings, "compat").ok_or("互換設定が見つかりません")?;
    if let Some(flag) = child_mut(compat, name) {
        flag.set("w:val", if enabled { "1" } else { "0" });
    } else {
        let at = compat
            .children
            .iter()
            .rposition(|node| {
                matches!(node, Node::Element(e)
            if e.namespace_uri() == Some(W) && preceding.contains(&e.local()))
            })
            .map_or(0, |index| index + 1);
        let flag = compat.new_child(name);
        compat.children.insert(at, Node::Element(flag));
    }
    package.put(&path, &settings);
    content_type(&mut package, &path, "settings")?;
    commit(doc, &before, package, &root);
    Ok(true)
}

pub(crate) fn default_tab_interval(doc: &Document) -> Result<f32> {
    if doc.package.is_none() && doc.word_parts.is_empty() {
        return Ok(super::docx_headers::DEFAULT_TAB_INTERVAL);
    }
    tab_interval(&source(doc)?)
}

pub(crate) fn set_default_tab_interval(doc: &mut Document, points: f32) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    if !(0.05..=f32::from(u16::MAX) / 20.).contains(&points) {
        return Err("既定タブ間隔は 0.05〜3276.75 pt で指定してください".into());
    }
    let twips = (points * 20.).round();
    let before = source(doc)?;
    if tab_interval(&before)? == twips / 20. {
        return Ok(false);
    }
    let mut package = before.clone();
    let root = package.get("word/document.xml")?;
    let (path, mut settings) = settings_for_edit(&mut package)?;
    let value = (twips as u16).to_string();
    if let Some(tab) = settings.child_ns_mut("defaultTabStop", W) {
        tab.set("w:val", &value);
    } else {
        let tab = settings.new_child("defaultTabStop").with("w:val", &value);
        insert_setting(&mut settings, tab);
    }
    package.put(&path, &settings);
    content_type(&mut package, &path, "settings")?;
    commit(doc, &before, package, &root);
    Ok(true)
}

pub fn set_flags(doc: &mut Document, first: bool, even: bool) -> Result<bool> {
    set_flags_at(doc, first, even, usize::MAX)
}

pub(crate) fn set_flags_at(
    doc: &mut Document,
    first: bool,
    even: bool,
    section_index: usize,
) -> Result<bool> {
    if doc.read_only {
        return Err("読み取り専用の文書です".into());
    }
    let before = source(doc)?;
    let mut package = before.clone();
    let mut root = package.get("word/document.xml")?;
    let old = flags(&package, &root, section_index)?;
    if old == (first, even) {
        return Ok(false);
    }
    section_mut(&mut root, section_index)?;
    if old.0 != first {
        let section = section_mut(&mut root, section_index)?;
        docx::set_value_property(section, "titlePg", if first { "1" } else { "0" });
        docx::order_section_properties(section);
    }
    if old.1 != even {
        let (settings_path, mut settings) = settings_for_edit(&mut package)?;
        let mut flag = child(&settings, "evenAndOddHeaders")
            .cloned()
            .unwrap_or_else(|| settings.new_child("evenAndOddHeaders"));
        flag.set("w:val", if even { "1" } else { "0" });
        remove(&mut settings, "evenAndOddHeaders");
        insert_setting(&mut settings, flag);
        package.put(&settings_path, &settings);
        content_type(&mut package, &settings_path, "settings")?;
    }
    commit(doc, &before, package, &root);
    Ok(true)
}
