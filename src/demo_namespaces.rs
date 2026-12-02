//! Compatibility fixtures intentionally authored with occupied conventional
//! prefixes, then edited through the ordinary application format paths.
use std::path::Path;
use wxele::{
    Result,
    formats::{
        self, Element, Node, Package,
        word_headers::{self as headers, Edit, Field, Target, Variant},
    },
    model::*,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const X: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
fn alias(e: &mut Element, uri: &str, actual: &str, preferred: &str) {
    if e.namespace_uri() == Some(uri) {
        e.name = format!("{actual}:{}", e.local());
    }
    for (key, _) in &mut e.attrs {
        if let Some(local) = key.strip_prefix(&format!("{preferred}:")) {
            *key = format!("{actual}:{local}");
        }
    }
    for child in e.elements_mut() {
        alias(child, uri, actual, preferred);
    }
}
fn metadata(root: &mut Element, prefix: &str, uri: &str) {
    let mut e = Element::new(&format!("{prefix}:retained"));
    e.attrs
        .push((format!("{prefix}:meaning"), format!("{prefix}:Token")));
    e.attrs.push((format!("xmlns:{prefix}"), uri.into()));
    root.push(e);
}
fn lexical(e: &Element) -> String {
    fn escape(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }
    let mut s = format!("<{}", e.name);
    for (k, v) in &e.attrs {
        s.push_str(&format!(" {k}=\"{}\"", escape(v)));
    }
    s.push('>');
    for node in &e.children {
        match node {
            Node::Element(e) => s.push_str(&lexical(e)),
            Node::Text(t) => s.push_str(&escape(t)),
            Node::Raw(r) => s.push_str(r),
        }
    }
    s.push_str(&format!("</{}>", e.name));
    s
}
pub(super) fn generate(dir: &Path) -> Result<()> {
    let path = dir.join("名前空間を保持する文書.docx");
    let mut d = Document::new(Kind::Document);
    d.set_text("名前空間を保持する文書\n本文 日本語 中文 한국어\nTiếng Việt / é e\u{301}");
    if let Content::Text(p) = &mut d.content {
        for p in p {
            p.style.font = "Yu Gothic".into();
            p.style.size = 14.;
        }
    }
    formats::save(&mut d, &path)?;
    let mut package = Package::read(&path)?;
    let mut root = package.get("word/document.xml")?;
    alias(&mut root, W, "a", "w");
    alias(&mut root, R, "q", "r");
    root.set("xmlns:a", W);
    root.set("xmlns:q", R);
    root.set("xmlns:w", "urn:wxele:foreign-word");
    root.set("xmlns:r", "urn:wxele:foreign-rel");
    root.set("xmlns:mc", MC);
    root.set("mc:Ignorable", "w r");
    metadata(&mut root, "w", "urn:wxele:foreign-word");
    metadata(&mut root, "r", "urn:wxele:foreign-rel");
    package
        .parts
        .insert("word/document.xml".into(), lexical(&root).into_bytes());
    package.write(&path)?;
    d = formats::open(&path)?;
    if let Content::Text(p) = &mut d.content {
        p[0].text = "編集後も名前空間を保持".into();
        p[0].style.bold = true;
    }
    let target = Target {
        footer: false,
        variant: Variant::Default,
    };
    let text = "日本語 / Tiếng Việt — ";
    headers::edit(&mut d, target, 0, Edit::Text(text.into()))?;
    headers::edit(
        &mut d,
        target,
        0,
        Edit::InsertField {
            selection: text.len()..text.len(),
            field: Field::PageAndTotal,
        },
    )?;
    formats::save(&mut d, &path)?;

    let path = dir.join("名前空間を保持する表計算.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        for (address, text) in [
            ("A1", "項目"),
            ("B1", "金額"),
            ("A2", "日本語"),
            ("B2", "12.5"),
            ("A3", "Tiếng Việt"),
            ("B3", "=B2*2"),
        ] {
            s[0].cells.insert(
                address.into(),
                Cell {
                    input: text.into(),
                    style: Style {
                        font: "Yu Gothic".into(),
                        size: 12.,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        s[0].widths.insert(1, 180.);
        s[0].widths.insert(2, 120.);
        s[0].default_row_height = 24.;
        s[0].print.range = "A1:B4".into();
    }
    formats::save(&mut d, &path)?;
    let sheet = if let Content::Sheets(s) = &d.content {
        s[0].source_part.clone().unwrap()
    } else {
        unreachable!()
    };
    let mut package = Package::read(&path)?;
    for part in ["xl/workbook.xml", sheet.as_str()] {
        let mut root = package.get(part)?;
        alias(&mut root, X, "s", "unused");
        alias(&mut root, R, "q", "r");
        root.set("xmlns:s", X);
        root.set("xmlns:q", R);
        root.set("xmlns", "urn:wxele:foreign-default");
        root.set("xmlns:df", "urn:wxele:foreign-default");
        root.set("xmlns:r", "urn:wxele:foreign-rel");
        root.set("xmlns:mc", MC);
        root.set("mc:Ignorable", "df r");
        metadata(&mut root, "r", "urn:wxele:foreign-rel");
        root.push(Element::new("retained").with("meaning", "r:Token"));
        package
            .parts
            .insert(part.into(), lexical(&root).into_bytes());
    }
    package.write(&path)?;
    d = formats::open(&path)?;
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.get_mut("B2").unwrap().input = "15".into();
    }
    d.recalculate();
    formats::save(&mut d, &path)?;

    let path = dir.join("名前空間を保持するスライド.pptx");
    let mut d = Document::new(Kind::Presentation);
    if let Content::Slides(s) = &mut d.content {
        s[0].title = "名前空間を保持するスライド".into();
        s[0].body = "日本語 中文 한국어\nTiếng Việt / é e\u{301}".into();
    }
    formats::save(&mut d, &path)?;
    let slide = if let Content::Slides(s) = &d.content {
        s[0].source_part.clone().unwrap()
    } else {
        unreachable!()
    };
    let mut package = Package::read(&path)?;
    let mut root = package.get(&slide)?;
    for (uri, actual, preferred) in [(P, "z", "p"), (A, "d", "a"), (R, "q", "r")] {
        alias(&mut root, uri, actual, preferred);
        root.set(&format!("xmlns:{actual}"), uri);
        root.set(
            &format!("xmlns:{preferred}"),
            &format!("urn:wxele:foreign-{preferred}"),
        );
        metadata(
            &mut root,
            preferred,
            &format!("urn:wxele:foreign-{preferred}"),
        );
    }
    root.set("xmlns:mc", MC);
    root.set("mc:Ignorable", "p a r");
    package.parts.insert(slide, lexical(&root).into_bytes());
    package.write(&path)?;
    d = formats::open(&path)?;
    if let Content::Slides(s) = &mut d.content {
        s[0].title = "編集後も名前空間を保持".into();
    }
    formats::save(&mut d, &path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wxele::layout::{self, TextEngine};
    #[test]
    fn compatibility_examples_keep_extension_vocabulary_and_print_as_vector_pages() {
        let dir = std::env::temp_dir().join(format!("wxele-namespace-demo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        generate(&dir).unwrap();
        let mut engine = TextEngine::default();
        for (name, kind) in [
            ("名前空間を保持する文書.docx", Kind::Document),
            ("名前空間を保持する表計算.xlsx", Kind::Spreadsheet),
            ("名前空間を保持するスライド.pptx", Kind::Presentation),
        ] {
            let path = dir.join(name);
            let doc = formats::open(&path).unwrap();
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(pages.len(), 1);
            let pdf = path.with_extension("pdf");
            assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
            let package = Package::read(&path).unwrap();
            let part = match &doc.content {
                Content::Text(_) => "word/document.xml",
                Content::Sheets(_) => "xl/workbook.xml",
                Content::Slides(s) => s[0].source_part.as_deref().unwrap(),
            };
            let root = package.get(part).unwrap();
            let uri = if kind == Kind::Presentation {
                "urn:wxele:foreign-p"
            } else {
                "urn:wxele:foreign-rel"
            };
            assert!(
                root.elements()
                    .any(|e| e.local() == "retained" && e.namespace_uri() == Some(uri))
            );
            std::fs::remove_file(pdf).unwrap();
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
