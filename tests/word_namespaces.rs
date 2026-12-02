use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{
        self, Element, Package,
        word_headers::{self as headers, Edit, Field, Target, Variant},
    },
    layout::{self, Draw, TextEngine},
    model::*,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const FW: &str = "urn:foreign-word";
const FR: &str = "urn:foreign-rel";

#[test]
fn edited_body_keeps_unaffected_character_runs_on_repeated_save() {
    let temp = Temp::new();
    let xml = format!(
        r#"<a:document xmlns:a="{W}" xmlns:r="{R}"><a:body><a:p><a:r><a:rPr><a:b/></a:rPr><a:t>日本</a:t></a:r><a:hyperlink r:id="retained"><a:r><a:rPr><a:i/></a:rPr><a:t>語é</a:t></a:r></a:hyperlink><a:r><a:rPr><a:color a:val="112233"/></a:rPr><a:t>末尾🦀</a:t></a:r></a:p></a:body></a:document>"#
    );
    let mut d = fixture(&temp, &xml);
    for (index, replacement) in ["日本語é追加末尾🦀", "日本語é追加編集末尾🦀"]
        .iter()
        .enumerate()
    {
        let Content::Text(paragraphs) = &mut d.content else {
            panic!()
        };
        paragraphs[0].text = replacement.to_string();
        let path = temp.0.join(format!("rich-{index}.docx"));
        formats::save(&mut d, &path).unwrap();
        let package = Package::read(&path).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let p = child(child(&root, "body", W), "p", W);
        let runs: Vec<_> = p.elements().collect();
        assert_eq!(runs.len(), 3);
        assert_eq!(child(runs[0], "t", W).text(), "日本");
        child(child(runs[0], "rPr", W), "b", W);
        assert_eq!(runs[1].attr("r:id"), Some("retained"));
        let middle = child(runs[1], "r", W);
        child(child(middle, "rPr", W), "i", W);
        assert_eq!(
            child(middle, "t", W).text(),
            replacement
                .strip_prefix("日本")
                .unwrap()
                .strip_suffix("末尾🦀")
                .unwrap()
        );
        assert_eq!(child(runs[2], "t", W).text(), "末尾🦀");
        assert_eq!(
            child(child(runs[2], "rPr", W), "color", W).attr("w:val"),
            Some("112233")
        );
        assert_eq!(package.parts["custom/retained.bin"], [1, 2, 255, 0]);
        d = formats::open(&path).unwrap();
        assert_eq!(d.text(), *replacement);
    }
}
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "wxele-word-ns-{}-{}",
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
fn fixture(temp: &Temp, xml: &str) -> Document {
    let path = temp.0.join("source.docx");
    let mut d = Document::new(Kind::Document);
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    p.parts
        .insert("word/document.xml".into(), xml.as_bytes().to_vec());
    p.parts
        .insert("custom/retained.bin".into(), vec![1, 2, 255, 0]);
    p.write(&path).unwrap();
    formats::open(&path).unwrap()
}
fn child<'a>(e: &'a Element, local: &str, uri: &str) -> &'a Element {
    e.elements()
        .find(|e| e.local() == local && e.namespace_uri() == Some(uri))
        .unwrap()
}
fn raw<'a>(e: &'a Element, name: &str) -> Option<&'a str> {
    e.attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}
fn prefixed() -> String {
    format!(
        r#"<a:document xmlns:a="{W}" xmlns:q="{R}" xmlns:w="{FW}" xmlns:r="{FR}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w r"><r:body r:keep="foreign-body"/><a:body r:keep="body"><a:p w:keep="paragraph"><w:pPr w:keep="foreign-properties"/><a:pPr w:keep="owned-properties"><w:spacing w:keep="foreign-spacing"/><a:spacing a:after="0" w:after="foreign-after"/></a:pPr><a:r r:keep="run"><w:rPr w:keep="foreign-run-properties"/><a:rPr><w:color w:keep="foreign-color"/><a:color a:val="112233" w:val="foreign-value"/><a:rFonts a:ascii="Arial" a:hAnsi="Arial" a:eastAsia="Yu Gothic"/></a:rPr><a:t>本文 日本語 Tiếng Việt</a:t></a:r></a:p><w:sectPr w:keep="foreign-section"/><a:sectPr r:keep="section"><w:pgSz w:keep="foreign-size"/><a:pgSz a:w="11906" a:h="16838" w:w="foreign-width"/><a:pgMar a:top="720" a:left="720" a:bottom="720" a:right="720" a:header="360" a:footer="360" w:left="foreign-left"/></a:sectPr></a:body></a:document>"#
    )
}
fn check_metadata(p: &Package) {
    let root = p.get("word/document.xml").unwrap();
    assert_eq!(root.namespace_uri(), Some(W));
    assert_eq!(root.attr("xmlns:w"), Some(FW));
    assert_eq!(root.attr("xmlns:r"), Some(FR));
    assert_eq!(root.attr("mc:Ignorable"), Some("w r"));
    assert_eq!(
        raw(child(&root, "body", FR), "r:keep"),
        Some("foreign-body")
    );
    let body = child(&root, "body", W);
    let para = child(body, "p", W);
    assert_eq!(
        raw(child(para, "pPr", FW), "w:keep"),
        Some("foreign-properties")
    );
    let props = child(para, "pPr", W);
    assert_eq!(
        raw(child(props, "spacing", FW), "w:keep"),
        Some("foreign-spacing")
    );
    assert_eq!(
        raw(child(props, "spacing", W), "w:after"),
        Some("foreign-after")
    );
    let run = child(para, "r", W);
    assert_eq!(
        raw(child(run, "rPr", FW), "w:keep"),
        Some("foreign-run-properties")
    );
    let props = child(run, "rPr", W);
    assert_eq!(
        raw(child(props, "color", FW), "w:keep"),
        Some("foreign-color")
    );
    assert_eq!(
        raw(child(props, "color", W), "w:val"),
        Some("foreign-value")
    );
    let section = child(body, "sectPr", W);
    assert_eq!(
        raw(child(section, "pgSz", FW), "w:keep"),
        Some("foreign-size")
    );
    assert_eq!(raw(child(section, "pgSz", W), "w:w"), Some("foreign-width"));
    assert_eq!(
        raw(child(section, "pgMar", W), "w:left"),
        Some("foreign-left")
    );
    assert_eq!(p.parts["custom/retained.bin"], [1, 2, 255, 0]);
}

#[test]
fn body_format_page_setup_and_header_creation_keep_foreign_w_r_bindings() {
    let temp = Temp::new();
    let mut d = fixture(&temp, &prefixed());
    if let Content::Text(p) = &mut d.content {
        assert_eq!(p.len(), 1);
        p[0].text = "編集 é e\u{301} Tiếng Việt".into();
        p[0].style.bold = true;
        p[0].style.size = 15.;
        p[0].style.color = [66, 77, 88];
        p[0].format.after = Some(8.);
        p[0].format.line = Some(ParagraphLineSpacing::AtLeast(20.));
        p[0].page_break_before = true;
    }
    d.print.landscape = true;
    d.print.margins = Some(PageMargins {
        left: 24.,
        right: 25.,
        top: 30.,
        bottom: 31.,
        header: 10.,
        footer: 10.,
    });
    let target = Target {
        footer: false,
        variant: Variant::First,
    };
    let text = "先頭 Tiếng Việt ";
    headers::edit(&mut d, target, 0, Edit::Text(text.into())).unwrap();
    headers::edit(
        &mut d,
        target,
        0,
        Edit::InsertField {
            selection: text.len()..text.len(),
            field: Field::PageAndTotal,
        },
    )
    .unwrap();
    headers::set_flags(&mut d, true, true).unwrap();
    let mut engine = TextEngine::default();
    for i in 0..3 {
        let path = temp.0.join(format!("saved{i}.docx"));
        formats::save(&mut d, &path).unwrap();
        check_metadata(&Package::read(&path).unwrap());
        d = formats::open(&path).unwrap();
        let Content::Text(p) = &d.content else {
            panic!()
        };
        assert_eq!(p[0].text, "編集 é e\u{301} Tiếng Việt");
        assert!(p[0].style.bold);
        assert_eq!(p[0].style.color, [66, 77, 88]);
        assert_eq!(p[0].format.after, Some(8.));
        assert!(headers::view(&d, target, 0).unwrap().first);
        let pages = layout::pages(&d, &mut engine).unwrap();
        let text = pages[0]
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
        assert!(text.contains("先頭 Tiếng Việt 1 / 1"));
        assert_eq!(
            wxele::pdf::export(&pages, &mut engine, &temp.0.join(format!("saved{i}.pdf"))).unwrap(),
            0
        );
    }
}

#[test]
fn default_word_namespace_allocates_attribute_prefixes_without_rebinding_extensions() {
    let temp = Temp::new();
    let xml = format!(
        r#"<document xmlns="{W}" xmlns:w="{FW}" xmlns:w1="urn:occupied-word" xmlns:r="{FR}" xmlns:r1="urn:occupied-rel"><body><p><r><t>本文 é é</t></r></p><sectPr><pgSz w:w="foreign-width"/><pgMar w:left="foreign-left"/></sectPr></body><r:extra r:value="r:Token"/></document>"#
    );
    let mut d = fixture(&temp, &xml);
    if let Content::Text(p) = &mut d.content {
        p[0].style.bold = true;
        p[0].style.size = 12.;
        p[0].style.color = [17, 34, 51];
        p[0].format.before = 5.;
    }
    d.print.custom_paper = Some([320., 240.]);
    let target = Target {
        footer: true,
        variant: Variant::Default,
    };
    headers::edit(&mut d, target, 0, Edit::Text("Footer ".into())).unwrap();
    headers::edit(
        &mut d,
        target,
        0,
        Edit::InsertField {
            selection: 7..7,
            field: Field::Page,
        },
    )
    .unwrap();
    for i in 0..3 {
        let path = temp.0.join(format!("default{i}.docx"));
        formats::save(&mut d, &path).unwrap();
        let root = Package::read(&path)
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        assert_eq!(root.attr("xmlns:w"), Some(FW));
        assert_eq!(root.attr("xmlns:r"), Some(FR));
        let section = child(child(&root, "body", W), "sectPr", W);
        assert_eq!(child(section, "pgSz", W).attr("w:w"), Some("6400"));
        assert_eq!(raw(child(section, "pgSz", W), "w:w"), Some("foreign-width"));
        let reference = child(section, "footerReference", W);
        assert!(reference.attr("r:id").is_some());
        assert!(reference.attrs.iter().any(|(key, _)| key == "r2:id"));
        assert_eq!(raw(child(&root, "extra", FR), "r:value"), Some("r:Token"));
        d = formats::open(&path).unwrap();
        let Content::Text(p) = &d.content else {
            panic!()
        };
        assert!(p[0].style.bold);
        assert_eq!(p[0].style.color, [17, 34, 51]);
        assert_eq!(p[0].format.before, 5.);
        assert!(headers::view(&d, target, 0).unwrap().paragraphs[0].contains("〈ページ番号〉"));
    }
}

#[test]
fn generated_table_cells_and_copied_styles_keep_their_vocabulary_after_row_column_edits() {
    let temp = Temp::new();
    let mut d = fixture(&temp, &prefixed());
    formats::insert_word_table(&mut d, 0, 2, 2).unwrap();
    if let Content::Text(p) = &mut d.content {
        for (i, p) in p[1..5].iter_mut().enumerate() {
            p.text = format!("CELL{i} 日本語");
            p.style.bold = true;
            p.style.color = [34, 51, 68];
        }
    }
    let path = temp.0.join("table.docx");
    formats::save(&mut d, &path).unwrap();
    d = formats::open(&path).unwrap();
    formats::edit_word_table_row(&mut d, 1, WordTableRowEdit::Below).unwrap();
    formats::edit_word_table_column(&mut d, 1, WordTableColumnEdit::Right).unwrap();
    for i in 0..3 {
        let path = temp.0.join(format!("table{i}.docx"));
        formats::save(&mut d, &path).unwrap();
        let p = Package::read(&path).unwrap();
        check_metadata(&p);
        d = formats::open(&path).unwrap();
        let Content::Text(paragraphs) = &d.content else {
            panic!()
        };
        for label in ["CELL0", "CELL1", "CELL2", "CELL3"] {
            let p = paragraphs
                .iter()
                .find(|p| p.text.starts_with(label))
                .unwrap();
            assert!(p.style.bold);
            assert_eq!(p.style.color, [34, 51, 68]);
        }
        let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
        assert!(!pages.is_empty());
    }
}
