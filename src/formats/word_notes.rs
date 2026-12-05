//! Word note stories and their references in the main document.
use super::{Element, Package, docx, resolve_part, word_document, word_package};
use crate::{Result, model::Document};
use std::collections::BTreeMap;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoteKind {
    Footnote,
    Endnote,
}

impl NoteKind {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Footnote => 0,
            Self::Endnote => 1,
        }
    }

    pub(super) fn element(self) -> &'static str {
        match self {
            Self::Footnote => "footnote",
            Self::Endnote => "endnote",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct NoteReference {
    pub kind: NoteKind,
    pub id: Option<i64>,
    /// Zero-based index in the main story, including paragraphs inside tables.
    pub paragraph: usize,
    /// UTF-8 byte offset in the paragraph's editable parent text.
    pub offset: usize,
    pub custom_mark: bool,
}

pub struct NoteStory {
    pub paragraphs: Vec<String>,
    /// The story tree retains run formatting and block structure.
    pub markup: Element,
    pub(crate) part: std::sync::Arc<str>,
}

#[derive(Default)]
pub struct WordNotes {
    pub references: Vec<NoteReference>,
    pub stories: BTreeMap<(NoteKind, i64), NoteStory>,
    pub issues: Vec<String>,
    pub(crate) separators: [[Option<NoteStory>; 3]; 2],
}

#[derive(Clone)]
pub(crate) struct NoteSettings {
    pub start: u64,
    pub continuous_offset: i64,
    pub format: String,
    pub each_section: bool,
    pub each_page: bool,
    pub beneath_text: bool,
    pub section_end: bool,
    pub suppress: bool,
}

pub(super) const LEGACY_NOTE_NS: &str = "urn:wxele:legacy-word-notes:1";

impl NoteSettings {
    fn apply(&mut self, properties: Option<&Element>, kind: NoteKind) {
        let value = |name| properties?.child_ns(name, W)?.attr("w:val");
        if let Some(start) = value("numStart").and_then(|value| value.parse().ok()) {
            self.start = start;
        }
        if let Some(format) = value("numFmt") {
            self.format = format.into();
        }
        if let Some(restart) = value("numRestart") {
            self.each_section = restart == "eachSect";
            self.each_page = restart == "eachPage";
        }
        match (kind, value("pos")) {
            (NoteKind::Footnote, Some("beneathText" | "sectEnd" | "pageBottom")) => {
                let position = value("pos");
                self.beneath_text = position == Some("beneathText");
                self.section_end = position == Some("sectEnd");
            }
            (NoteKind::Endnote, Some("sectEnd")) => self.section_end = true,
            (NoteKind::Endnote, Some("docEnd")) => self.section_end = false,
            _ => {}
        }
    }
}

pub(crate) fn settings(doc: &Document, kind: NoteKind) -> Result<Vec<(usize, NoteSettings)>> {
    let mut defaults = NoteSettings {
        start: 1,
        continuous_offset: 0,
        format: match kind {
            NoteKind::Footnote => "decimal",
            NoteKind::Endnote => "lowerRoman",
        }
        .into(),
        each_section: false,
        each_page: false,
        beneath_text: false,
        section_end: false,
        suppress: false,
    };
    let properties = match kind {
        NoteKind::Footnote => "footnotePr",
        NoteKind::Endnote => "endnotePr",
    };
    if let Some(package) = word_package(doc)
        && let Some(path) =
            super::docx_theme::related_part(&package, "settings", "word/settings.xml")?
    {
        defaults.apply(package.get(&path)?.child_ns(properties, W), kind);
    }
    let root = word_document(doc)?;
    let mut sections: Vec<_> = root
        .as_ref()
        .into_iter()
        .flat_map(docx::page_sections)
        .map(|(end, section)| {
            let mut settings = defaults.clone();
            let note = section.child_ns(properties, W);
            settings.apply(note, kind);
            if !settings.each_section && !settings.each_page {
                settings.continuous_offset = note
                    .and_then(|note| note.child_ns("continuousNumberOffset", LEGACY_NOTE_NS))
                    .and_then(|offset| offset.attr("value"))
                    .and_then(|value| value.parse::<i64>().ok())
                    .filter(|offset| (-1..=16382).contains(offset))
                    .unwrap_or(0);
            }
            settings.suppress = section
                .child_ns("noEndnote", W)
                .is_some_and(super::docx_styles::on);
            (end, settings)
        })
        .collect();
    if sections.is_empty() {
        sections.push((usize::MAX, defaults));
    }
    Ok(sections)
}

/// Reads notes without modifying document text or the preserved package.
pub fn read(doc: &Document) -> Result<WordNotes> {
    let Some(root) = word_document(doc)? else {
        return Ok(WordNotes::default());
    };
    Ok(read_from(&root, word_package(doc).as_deref()))
}

pub(super) fn read_from(root: &Element, package: Option<&Package>) -> WordNotes {
    let mut notes = WordNotes::default();
    let Some(body) = root.child_ns("body", W) else {
        return notes;
    };
    let mut paragraphs = Vec::new();
    docx::body_paragraphs(body, &mut paragraphs);
    for (index, paragraph) in paragraphs.into_iter().enumerate() {
        let mut offset = 0;
        for child in paragraph.elements() {
            collect_references(child, index, &mut offset, &mut notes.references);
        }
    }
    let relations = package
        .filter(|p| p.parts.contains_key("word/_rels/document.xml.rels"))
        .map(|p| p.get("word/_rels/document.xml.rels"))
        .transpose();
    match relations {
        Ok(Some(relations)) => {
            for kind in [NoteKind::Footnote, NoteKind::Endnote] {
                if let Err(error) = read_stories(package.unwrap(), &relations, kind, &mut notes) {
                    notes.issues.push(error);
                }
            }
        }
        Err(error) if !notes.references.is_empty() => notes.issues.push(error),
        _ => {}
    }
    let missing = notes
        .references
        .iter()
        .filter(|note| {
            note.id
                .is_none_or(|id| !notes.stories.contains_key(&(note.kind, id)))
        })
        .count();
    if missing != 0 {
        notes.issues.push(format!(
            "参照先が見つからない脚注・文末脚注が {missing} 件あります。"
        ));
    }
    notes
}

fn collect_references(
    e: &Element,
    paragraph: usize,
    offset: &mut usize,
    out: &mut Vec<NoteReference>,
) {
    if e.namespace_uri() == Some(W) {
        let kind = match e.local() {
            "p" | "pPr" | "rPr" | "rt" => return,
            "t" => {
                *offset += e.text().len();
                return;
            }
            "footnoteReference" => Some(NoteKind::Footnote),
            "endnoteReference" => Some(NoteKind::Endnote),
            _ => None,
        };
        if let Some(kind) = kind {
            out.push(NoteReference {
                kind,
                id: e.attr("w:id").and_then(|id| id.parse().ok()),
                paragraph,
                offset: *offset,
                custom_mark: e
                    .attr("w:customMarkFollows")
                    .is_some_and(|value| matches!(value, "1" | "true" | "on")),
            });
            return;
        }
    }
    if let Some(control) = docx::text_control(e) {
        *offset += control.len_utf8();
    }
    for child in e.elements() {
        collect_references(child, paragraph, offset, out);
    }
}

fn read_stories(
    package: &Package,
    relations: &Element,
    kind: NoteKind,
    output: &mut WordNotes,
) -> Result<()> {
    let root_name = format!("{}s", kind.element());
    let relation_type = format!("{REL}{root_name}");
    let mut links = relations.elements().filter(|rel| {
        rel.attr("Type") == Some(relation_type.as_str())
            && rel.attr("TargetMode") != Some("External")
    });
    let Some(link) = links.next() else {
        return Ok(());
    };
    if links.next().is_some() {
        return Err(format!("DOCX の {root_name} パーツが複数あります。"));
    }
    let target = link
        .attr("Target")
        .ok_or("脚注パーツの参照先がありません。")?;
    let part: std::sync::Arc<str> = resolve_part("word/document.xml", target)?.into();
    let root = package.get(&part)?;
    if root.namespace_uri() != Some(W) || root.local() != root_name {
        return Err(format!("DOCX の {root_name} パーツの形式が不正です。"));
    }
    let mut stories = BTreeMap::new();
    let mut separators = [None, None, None];
    for note in root
        .elements()
        .filter(|note| note.namespace_uri() == Some(W) && note.local() == kind.element())
    {
        let kind_attribute = note.attr("w:type");
        if !matches!(
            kind_attribute,
            None | Some("normal" | "separator" | "continuationSeparator" | "continuationNotice")
        ) {
            continue;
        }
        let id = note
            .attr("w:id")
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or("脚注の ID が不正です。")?;
        let mut paragraphs = Vec::new();
        docx::body_paragraphs(note, &mut paragraphs);
        let story = NoteStory {
            paragraphs: paragraphs.into_iter().map(docx::paragraph_text).collect(),
            markup: note.clone(),
            part: part.clone(),
        };
        if let Some(separator) = match kind_attribute {
            Some("separator") => Some(0),
            Some("continuationSeparator") => Some(1),
            Some("continuationNotice") => Some(2),
            _ => None,
        } {
            separators[separator] = Some(story);
            continue;
        }
        if stories.insert((kind, id), story).is_some() {
            return Err(format!(
                "DOCX の {root_name} パーツに重複する ID {id} があります。"
            ));
        }
    }
    output.stories.extend(stories);
    output.separators[kind.index()] = separators;
    Ok(())
}

pub(crate) fn separator_paragraph_marks(story: &Element) -> Vec<Option<bool>> {
    let mut paragraphs = Vec::new();
    super::docx::body_paragraphs(story, &mut paragraphs);
    paragraphs.into_iter().map(separator_mark).collect()
}

fn separator_mark(element: &Element) -> Option<bool> {
    if element.namespace_uri() == Some(W) {
        match element.local() {
            "separator" => return Some(false),
            "continuationSeparator" => return Some(true),
            _ => {}
        }
    }
    element.elements().find_map(separator_mark)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Content, Kind};

    fn fixture() -> Package {
        let mut package = docx::write(&Document::new(Kind::Document)).unwrap();
        let parts = [
            (
                "word/document.xml",
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
                <w:p><w:r><w:t>日本🦀</w:t><w:footnoteReference w:id="9"/></w:r>
                <w:r><w:ruby><w:rt><w:r><w:t>やま</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>山</w:t></w:r></w:rubyBase></w:ruby><w:tab/><w:endnoteReference w:id="9" w:customMarkFollows="1"/><w:t>*</w:t></w:r></w:p>
                <w:p><w:r><w:t>後</w:t><w:footnoteReference w:id="404"/></w:r></w:p>
            </w:body></w:document>"#,
            ),
            (
                "word/_rels/document.xml.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="notes/first.xml"/>
                <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes" Target="notes/last.xml"/>
            </Relationships>"#,
            ),
            (
                "word/notes/first.xml",
                r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                <w:footnote w:id="-1" w:type="separator"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
                <w:footnote w:id="9"><w:p><w:r><w:footnoteRef/><w:t>注記 tiếng Việt</w:t></w:r></w:p></w:footnote>
            </w:footnotes>"#,
            ),
            (
                "word/notes/last.xml",
                r#"<w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                <w:endnote w:id="9"><w:p><w:r><w:t>* 끝</w:t></w:r></w:p></w:endnote>
            </w:endnotes>"#,
            ),
        ];
        for (name, xml) in parts {
            package.parts.insert(name.into(), xml.as_bytes().to_vec());
        }
        package
    }

    #[test]
    fn notes_use_relationship_targets_and_byte_offsets_and_survive_a_body_edit() {
        let package = fixture();
        let mut doc = docx::read(package.clone()).unwrap();
        let notes = read(&doc).unwrap();
        assert_eq!(
            notes.references,
            [
                NoteReference {
                    kind: NoteKind::Footnote,
                    id: Some(9),
                    paragraph: 0,
                    offset: "日本🦀".len(),
                    custom_mark: false
                },
                NoteReference {
                    kind: NoteKind::Endnote,
                    id: Some(9),
                    paragraph: 0,
                    offset: "日本🦀山\t".len(),
                    custom_mark: true
                },
                NoteReference {
                    kind: NoteKind::Footnote,
                    id: Some(404),
                    paragraph: 1,
                    offset: "後".len(),
                    custom_mark: false
                },
            ]
        );
        assert_eq!(notes.stories.len(), 2);
        assert_eq!(
            notes.stories[&(NoteKind::Footnote, 9)].paragraphs,
            ["注記 tiếng Việt"]
        );
        assert_eq!(notes.stories[&(NoteKind::Endnote, 9)].paragraphs, ["* 끝"]);
        assert_eq!(notes.issues.len(), 1);
        let Content::Text(paragraphs) = &mut doc.content else {
            panic!()
        };
        assert_eq!(paragraphs[0].text, "日本🦀山\t*");
        paragraphs[0].text.insert_str(0, "追記");
        let saved = docx::write(&doc).unwrap();
        for path in [
            "word/_rels/document.xml.rels",
            "word/notes/first.xml",
            "word/notes/last.xml",
        ] {
            assert_eq!(package.parts[path], saved.parts[path]);
        }
        let reopened = docx::read(saved).unwrap();
        let notes = read(&reopened).unwrap();
        assert_eq!(notes.references[0].offset, "追記日本🦀".len());
        assert_eq!(notes.references[1].offset, "追記日本🦀山\t".len());
    }
}
