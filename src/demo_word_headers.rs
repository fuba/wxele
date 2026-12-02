use std::path::Path;
use wxele::{
    Result,
    formats::{self, Element, Node, Package},
    model::*,
};

pub(super) fn generate(dir: &Path) -> Result<()> {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut doc = Document::new(Kind::Document);
    doc.set_text("本文 1 / 日本語 中文 한국어\nTiếng Việt — é e\u{301}\n本文 2 / 通常・先頭・偶数ページ\nページ番号と総ページ数を再計算します。\n本文 3 / 書式付きヘッダーとフッター\n保存後も元のヘッダー・フッターのパーツを保持します。");
    if let Content::Text(paragraphs) = &mut doc.content {
        for (i, p) in paragraphs.iter_mut().enumerate() {
            p.style.font = "Yu Gothic".into();
            p.style.size = 14.;
            p.page_break_before = i == 2 || i == 4;
        }
    }
    doc.print.margins = Some(PageMargins {
        left: 42.,
        right: 42.,
        top: 48.,
        bottom: 48.,
        header: 18.,
        footer: 18.,
    });
    let path = dir.join("ページヘッダーとフッター.docx");
    formats::save(&mut doc, &path)?;
    let mut package = Package::read(&path)?;
    let mut root = package.get("word/document.xml")?;
    let section = root
        .child_mut("body")
        .and_then(|b| b.child_mut("sectPr"))
        .ok_or("例のセクションがありません")?;
    let mut relationships = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    let mut types = package.get("[Content_Types].xml")?;
    let mut references = Vec::new();
    for kind in ["header", "footer"] {
        for (index, (variant, label)) in [("default", "通常"), ("first", "先頭"), ("even", "偶数")]
            .iter()
            .enumerate()
        {
            let id = format!("{kind}{index}");
            let part = format!("word/{id}.xml");
            let root_name = if kind == "header" { "hdr" } else { "ftr" };
            let text = if kind == "header" {
                format!("{label}ページ — 日本語 / Tiếng Việt")
            } else {
                format!("{label} — Page ")
            };
            let field = if kind == "footer" {
                r#"<w:fldSimple w:instr=" PAGE "><w:r><w:rPr><w:i/><w:color w:val="2255AA"/></w:rPr><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t xml:space="preserve"> / </w:t></w:r><w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>3</w:t></w:r></w:fldSimple>"#
            } else {
                ""
            };
            let xml = format!(
                r#"<w:{root_name} xmlns:w="{W}"><w:p><w:pPr><w:jc w:val="{}"/><w:spacing w:after="0"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Yu Gothic" w:hAnsi="Yu Gothic" w:eastAsia="Yu Gothic"/><w:sz w:val="20"/><w:b/><w:color w:val="334455"/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>{field}</w:p></w:{root_name}>"#,
                if kind == "header" { "center" } else { "right" }
            );
            package.parts.insert(part.clone(), xml.into_bytes());
            references.push(Node::Element(
                Element::new(&format!("w:{kind}Reference"))
                    .with("w:type", variant)
                    .with("r:id", &id),
            ));
            relationships.push(
                Element::new("Relationship")
                    .with("Id", &id)
                    .with("Type", &format!("{R}/{kind}"))
                    .with("Target", &format!("{id}.xml")),
            );
            types.push(Element::new("Override").with("PartName",&format!("/{part}")).with("ContentType",&format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml")));
        }
    }
    section.children.splice(0..0, references);
    relationships.push(
        Element::new("Relationship")
            .with("Id", "settings")
            .with("Type", &format!("{R}/settings"))
            .with("Target", "settings.xml"),
    );
    types.push(
        Element::new("Override")
            .with("PartName", "/word/settings.xml")
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
            ),
    );
    package.put("word/document.xml", &root);
    package.put("word/_rels/document.xml.rels", &relationships);
    package.put("[Content_Types].xml", &types);
    package.parts.insert(
        "word/settings.xml".into(),
        format!(r#"<w:settings xmlns:w="{W}"/>"#).into_bytes(),
    );
    package.write(&path)?;
    root.child_mut("body")
        .and_then(|b| b.child_mut("sectPr"))
        .unwrap()
        .push(Element::new("w:titlePg"));
    package.put("word/document.xml", &root);
    package.parts.insert(
        "word/settings.xml".into(),
        format!(r#"<w:settings xmlns:w="{W}"><w:evenAndOddHeaders/></w:settings>"#).into_bytes(),
    );
    package.write(&dir.join("先頭と偶数ページのヘッダー.docx"))?;
    edited_examples(dir)
}

fn edited_examples(dir: &Path) -> Result<()> {
    use formats::word_headers::{self as headers, Edit, Field, Format, Target, Variant};
    let mut edited = formats::open(&dir.join("先頭と偶数ページのヘッダー.docx"))?;
    for (variant, label) in [
        (Variant::Default, "通常"),
        (Variant::First, "先頭"),
        (Variant::Even, "偶数"),
    ] {
        for footer in [false, true] {
            let target = Target { footer, variant };
            let original = headers::view(&edited, target, 0)?.paragraphs[0].clone();
            headers::edit(
                &mut edited,
                target,
                0,
                Edit::Text(original.replacen(label, &format!("編集済み{label}"), 1)),
            )?;
            if !footer {
                headers::edit(&mut edited, target, 0, Edit::AddParagraph)?;
                headers::edit(
                    &mut edited,
                    target,
                    1,
                    Edit::Text("2行目 — é e\u{301} 🦀".into()),
                )?;
            }
        }
    }
    formats::save(&mut edited, &dir.join("ヘッダーとフッターの編集.docx"))?;
    let mut created = Document::new(Kind::Document);
    created.set_text("本文 1 / 日本語 中文 한국어\n本文 2 / 新規作成したページ番号\n本文 3 / 先頭と偶数ページの切替");
    if let Content::Text(p) = &mut created.content {
        for (i, p) in p.iter_mut().enumerate() {
            p.page_break_before = i > 0;
            p.style.font = "Yu Gothic".into();
            p.style.size = 14.;
        }
    }
    created.print.margins = Some(PageMargins {
        left: 42.,
        right: 42.,
        top: 48.,
        bottom: 48.,
        header: 18.,
        footer: 18.,
    });
    for (variant, label) in [
        (Variant::Default, "通常"),
        (Variant::First, "先頭"),
        (Variant::Even, "偶数"),
    ] {
        for footer in [false, true] {
            let target = Target { footer, variant };
            let text = if footer {
                format!("新規{label} — Page ")
            } else {
                format!("新規{label}ページ — 日本語 / Tiếng Việt")
            };
            headers::edit(&mut created, target, 0, Edit::Text(text.clone()))?;
            if footer {
                headers::edit(
                    &mut created,
                    target,
                    0,
                    Edit::InsertField {
                        selection: text.len()..text.len(),
                        field: Field::PageAndTotal,
                    },
                )?;
            }
            headers::edit(
                &mut created,
                target,
                0,
                Edit::Format(Format::Font("Yu Gothic".into())),
            )?;
            headers::edit(&mut created, target, 0, Edit::Format(Format::Size(11.)))?;
            headers::edit(
                &mut created,
                target,
                0,
                Edit::Align(if footer {
                    ParagraphAlignment::Right
                } else {
                    ParagraphAlignment::Center
                }),
            )?;
        }
    }
    headers::set_flags(&mut created, true, true)?;
    formats::save(&mut created, &dir.join("ヘッダーとフッターの新規作成.docx"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wxele::layout::{self, Draw, TextEngine};
    #[test]
    fn generated_page_furniture_examples_have_three_searchable_vector_pages() {
        let dir = std::env::temp_dir().join(format!(
            "wxele-word-page-header-demo-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        generate(&dir).unwrap();
        let mut engine = TextEngine::default();
        for (name, labels) in [
            ("ページヘッダーとフッター.docx", ["通常", "通常", "通常"]),
            ("先頭と偶数ページのヘッダー.docx", ["先頭", "偶数", "通常"]),
            (
                "ヘッダーとフッターの編集.docx",
                ["編集済み先頭", "編集済み偶数", "編集済み通常"],
            ),
            (
                "ヘッダーとフッターの新規作成.docx",
                ["新規先頭", "新規偶数", "新規通常"],
            ),
        ] {
            let path = dir.join(name);
            let doc = formats::open(&path).unwrap();
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(pages.len(), 3);
            for (i, page) in pages.iter().enumerate() {
                let text = page
                    .draws
                    .iter()
                    .filter_map(|d| {
                        if let Draw::Glyph(g) = d {
                            Some(g.unicode.as_str())
                        } else {
                            None
                        }
                    })
                    .collect::<String>();
                assert!(text.contains(&format!("{}ページ", labels[i])), "{text:?}");
                assert!(text.contains(&format!("Page {} / 3", i + 1)), "{text:?}");
            }
            let pdf = path.with_extension("pdf");
            assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
            std::fs::remove_file(pdf).unwrap();
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
