use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    model::*,
};
const X: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "wxele-ooxml-ns-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        for e in std::fs::read_dir(&self.0).unwrap().flatten() {
            let _ = std::fs::remove_file(e.path());
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}
fn alias(root: &mut Element, uri: &str, preferred: &str, actual: &str, foreign: &str) {
    fn rename(e: &mut Element, uri: &str, actual: &str) {
        if e.namespace_uri() == Some(uri) {
            e.name = format!("{actual}:{}", e.local());
        }
        for child in e.elements_mut() {
            rename(child, uri, actual);
        }
    }
    // The input fixture is deliberately rebuilt then reparsed, so namespace
    // meaning comes from XML rather than stale in-memory name annotations.
    rename(root, uri, actual);
    root.set(&format!("xmlns:{actual}"), uri);
    root.set(&format!("xmlns:{preferred}"), foreign);
}

#[test]
fn spreadsheet_writes_preserve_foreign_default_and_relationship_prefixes() {
    use calamine::Reader;
    let temp = Temp::new();
    let path = temp.0.join("source.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.insert(
            "A1".into(),
            Cell {
                input: "7".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut d, &path).unwrap();
    let sheet_part = if let Content::Sheets(s) = &d.content {
        s[0].source_part.clone().unwrap()
    } else {
        panic!()
    };
    let mut p = Package::read(&path).unwrap();
    for name in ["xl/workbook.xml", sheet_part.as_str()] {
        let mut root = p.get(name).unwrap();
        alias(&mut root, X, "unused", "x", "urn:unused");
        root.set("xmlns", "urn:foreign-default");
        root.set("xmlns:r", "urn:foreign-rel");
        root.set("xmlns:q", R);
        root.set(
            "xmlns:mc",
            "http://schemas.openxmlformats.org/markup-compatibility/2006",
        );
        root.set("xmlns:df", "urn:foreign-default");
        root.set("mc:Ignorable", "df r");
        // Existing relationship attributes use the actual relationship alias.
        fn attrs(e: &mut Element) {
            for (name, _) in &mut e.attrs {
                if name.starts_with("r:") {
                    *name = name.replacen("r:", "q:", 1);
                }
            }
            for c in e.elements_mut() {
                attrs(c);
            }
        }
        attrs(&mut root);
        root.push(
            Element::new("r:kept")
                .with("r:meaning", "r:Token")
                .with("xmlns:r", "urn:foreign-rel"),
        );
        root.push(Element::new("extra").with("meaning", "r:Token"));
        // Serialize this intentionally authored fixture lexically; otherwise
        // the production graft-preservation logic would undo its rebinding.
        let raw = lexical(&root);
        p.parts.insert(name.into(), raw.into_bytes());
    }
    p.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.get_mut("A1").unwrap().input = "12.5".into();
        s[0].cells.insert(
            "B1".into(),
            Cell {
                input: "=A1*2".into(),
                ..Default::default()
            },
        );
    }
    d.recalculate();
    for i in 0..3 {
        let path = temp.0.join(format!("saved{i}.xlsx"));
        formats::save(&mut d, &path).unwrap();
        let p = Package::read(&path).unwrap();
        for name in ["xl/workbook.xml", sheet_part.as_str()] {
            let root = p.get(name).unwrap();
            assert_eq!(root.namespace_uri(), Some(X));
            assert_eq!(root.attr("xmlns"), Some("urn:foreign-default"));
            assert_eq!(root.attr("xmlns:r"), Some("urn:foreign-rel"));
            assert_eq!(
                root.child("kept").unwrap().namespace_uri(),
                Some("urn:foreign-rel")
            );
            assert_eq!(
                root.child("extra").unwrap().namespace_uri(),
                Some("urn:foreign-default")
            );
        }
        let mut independent = calamine::open_workbook_auto(&path).unwrap();
        let range = independent.worksheet_range("Sheet1").unwrap();
        assert_eq!(range.get_value((0, 0)), Some(&calamine::Data::Float(12.5)));
        assert_eq!(range.get_value((0, 1)), Some(&calamine::Data::Float(25.)));
        d = formats::open(&path).unwrap();
    }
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
    for n in &e.children {
        match n {
            formats::Node::Element(e) => s.push_str(&lexical(e)),
            formats::Node::Text(t) => s.push_str(&escape(t)),
            formats::Node::Raw(r) => s.push_str(r),
        }
    }
    s.push_str(&format!("</{}>", e.name));
    s
}

#[test]
fn slide_writes_preserve_foreign_p_a_r_prefixes() {
    let temp = Temp::new();
    let path = temp.0.join("source.pptx");
    let mut d = Document::new(Kind::Presentation);
    if let Content::Slides(s) = &mut d.content {
        s[0].title = "Title before".into();
        s[0].body = "Body before".into();
    }
    formats::save(&mut d, &path).unwrap();
    let slide_part = if let Content::Slides(s) = &d.content {
        s[0].source_part.clone().unwrap()
    } else {
        panic!()
    };
    let mut p = Package::read(&path).unwrap();
    let mut root = p.get(&slide_part).unwrap();
    alias(&mut root, P, "p", "z", "urn:foreign-p");
    alias(&mut root, A, "a", "d", "urn:foreign-a");
    root.set("xmlns:r", "urn:foreign-r");
    root.set("xmlns:q", R);
    root.set(
        "xmlns:mc",
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
    );
    root.set("mc:Ignorable", "p a r");
    for (prefix, uri) in [
        ("p", "urn:foreign-p"),
        ("a", "urn:foreign-a"),
        ("r", "urn:foreign-r"),
    ] {
        root.push(
            Element::new(&format!("{prefix}:kept"))
                .with(&format!("{prefix}:meaning"), &format!("{prefix}:Token"))
                .with(&format!("xmlns:{prefix}"), uri),
        );
    }
    p.parts
        .insert(slide_part.clone(), lexical(&root).into_bytes());
    p.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    if let Content::Slides(s) = &mut d.content {
        s[0].title = "Title after 日本語".into();
        s[0].body = "Body after Tiếng Việt".into();
    }
    for i in 0..3 {
        let path = temp.0.join(format!("saved{i}.pptx"));
        formats::save(&mut d, &path).unwrap();
        let root = Package::read(&path).unwrap().get(&slide_part).unwrap();
        assert_eq!(root.namespace_uri(), Some(P));
        for (prefix, uri) in [
            ("p", "urn:foreign-p"),
            ("a", "urn:foreign-a"),
            ("r", "urn:foreign-r"),
        ] {
            assert_eq!(root.attr(&format!("xmlns:{prefix}")), Some(uri));
            assert!(
                root.elements()
                    .any(|e| e.local() == "kept" && e.namespace_uri() == Some(uri))
            );
        }
        d = formats::open(&path).unwrap();
        let Content::Slides(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].title, "Title after 日本語");
        assert_eq!(s[0].body, "Body after Tiếng Việt");
    }
}
