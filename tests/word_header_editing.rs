use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{
        self, Package,
        word_headers::{self as headers, Edit, Field, Format, Target, Variant},
    },
    layout::{self, Draw, TextEngine},
    model::*,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DEFAULT: Target = Target {
    footer: false,
    variant: Variant::Default,
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "wxele-word-header-edit-{}-{}",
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
fn body() -> Document {
    let mut d = Document::new(Kind::Document);
    d.set_text("BODY1\nBODY2\nBODY3");
    if let Content::Text(p) = &mut d.content {
        for (i, p) in p.iter_mut().enumerate() {
            p.page_break_before = i > 0;
        }
    }
    d
}
fn source(temp: &Temp, header: &str, shared: bool) -> Document {
    let mut d = body();
    let file = temp.0.join("source.docx");
    formats::save(&mut d, &file).unwrap();
    let mut p = Package::read(&file).unwrap();
    let mut root = p.get("word/document.xml").unwrap();
    let sec = root.child_mut("body").unwrap().child_mut("sectPr").unwrap();
    sec.children.insert(
        0,
        formats::Node::Element(
            formats::Element::new("w:headerReference")
                .with("w:type", "default")
                .with("r:id", "h0"),
        ),
    );
    if shared {
        sec.children.insert(
            1,
            formats::Node::Element(
                formats::Element::new("w:headerReference")
                    .with("w:type", "even")
                    .with("r:id", "h1"),
            ),
        );
    }
    p.put("word/document.xml", &root);
    let extra = if shared {
        format!(r#"<Relationship Id="h1" Type="{R}/header" Target="parts/source.xml"/>"#)
    } else {
        String::new()
    };
    p.parts.insert("word/_rels/document.xml.rels".into(),format!(r#"<Relationships xmlns="{REL}"><Relationship Id="h0" Type="{R}/header" Target="parts/source.xml"/>{extra}<Relationship Id="settings" Type="{R}/settings" Target="options/custom.xml"/><Relationship Id="keep" Type="urn:foreign" Target="keep.bin"/></Relationships>"#).into_bytes());
    p.parts
        .insert("word/parts/source.xml".into(), header.as_bytes().to_vec());
    p.parts.insert("word/options/custom.xml".into(),format!(r#"<a:settings xmlns:a="{W}" xmlns:f="urn:foreign"><a:zoom a:percent="100"/><a:defaultTabStop a:val="720"/><a:compat><f:kept/></a:compat><f:option f:value="keep"/></a:settings>"#).into_bytes());
    p.parts
        .insert("word/media/sentinel.bin".into(), vec![0, 1, 2, 255]);
    p.parts.insert("word/parts/_rels/source.xml.rels".into(),format!(r#"<Relationships xmlns="{REL}"><Relationship Id="link" Type="{R}/hyperlink" Target="https://example.invalid/never-fetched" TargetMode="External"/><Relationship Id="binary" Type="urn:binary" Target="../media/sentinel.bin"/></Relationships>"#).into_bytes());
    p.write(&file).unwrap();
    formats::open(&file).unwrap()
}
fn page_text(p: &layout::Page) -> String {
    p.draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.unicode.as_str())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn new_headers_fields_flags_and_formatting_survive_recovery_and_repeated_saves() {
    let temp = Temp::new();
    let mut d = body();
    for (variant, label) in [
        (Variant::Default, "通常 Tiếng Việt"),
        (Variant::First, "先頭 Tiê\u{301}ng"),
        (Variant::Even, "偶数 中文 한국어"),
    ] {
        for footer in [false, true] {
            let target = Target { footer, variant };
            let text = format!("{label} ");
            headers::edit(&mut d, target, 0, Edit::Text(text.clone())).unwrap();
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
            headers::edit(
                &mut d,
                target,
                0,
                Edit::Format(Format::Font("Yu Gothic".into())),
            )
            .unwrap();
            headers::edit(&mut d, target, 0, Edit::Format(Format::Size(12.))).unwrap();
            headers::edit(
                &mut d,
                target,
                0,
                Edit::Align(if footer {
                    ParagraphAlignment::Right
                } else {
                    ParagraphAlignment::Center
                }),
            )
            .unwrap();
        }
    }
    headers::set_flags(&mut d, true, true).unwrap();
    assert!(d.package.is_none());
    assert!(!d.word_parts.is_empty());
    d = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
    let mut engine = TextEngine::default();
    for pass in 0..3 {
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(pages.len(), 3);
        for (i, label) in ["先頭 Tiê\u{301}ng", "偶数 中文 한국어", "通常 Tiếng Việt"]
            .iter()
            .enumerate()
        {
            let text = page_text(&pages[i]);
            assert_eq!(
                text.matches(&format!("{label} {} / 3", i + 1)).count(),
                2,
                "{text:?}"
            );
            assert!(text.contains(&format!("BODY{}", i + 1)));
        }
        let pdf = temp.0.join(format!("roundtrip{pass}.pdf"));
        assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
        let path = temp.0.join(format!("saved{pass}.docx"));
        formats::save(&mut d, &path).unwrap();
        assert!(d.word_parts.is_empty());
        assert!(d.word_document_xml.is_none());
        d = formats::open(&path).unwrap();
        assert!(headers::view(&d, DEFAULT, 0).unwrap().first);
        if let Content::Text(p) = &mut d.content {
            p[0].text = format!("BODY1 edited {pass}");
        }
    }
}

#[test]
fn local_text_edits_preserve_rich_runs_fields_links_comments_and_unknown_parts() {
    let temp = Temp::new();
    let xml = format!(
        r#"<a:hdr xmlns:a="{W}" xmlns:r="{R}" xmlns:f="urn:foreign"><a:p f:keep="paragraph"><a:pPr><a:jc a:val="center"/><f:paragraph/></a:pPr><!--kept-comment--><a:r f:keep="run"><a:rPr><a:b/><a:color a:val="112233"/><f:properties/></a:rPr><a:t f:keep="text">前半 </a:t></a:r><a:hyperlink r:id="link"><a:r><a:rPr><a:i/></a:rPr><a:t>リンクé é</a:t></a:r></a:hyperlink><a:r><a:fldChar a:fldCharType="begin"/><a:instrText xml:space="preserve"> PAGE \* MERGEFORMAT </a:instrText><a:fldChar a:fldCharType="separate"/></a:r><a:r><a:rPr><a:color a:val="CC2233"/></a:rPr><a:t>99</a:t></a:r><a:r><a:fldChar a:fldCharType="end"/><a:t> 後半</a:t></a:r><f:extension f:value="keep"/><a:r><a:drawing f:keep="image"/></a:r><a:fldSimple a:instr=" UNKNOWN "><a:r><a:t>CACHED</a:t></a:r></a:fldSimple></a:p><a:p f:keep="untouched"><a:r><a:t>UNCHANGED</a:t></a:r></a:p></a:hdr>"#
    );
    let mut d = source(&temp, &xml, false);
    let before = d.package.as_ref().unwrap().parts.clone();
    let original_view = headers::view(&d, DEFAULT, 0).unwrap().paragraphs[0].clone();
    assert!(original_view.contains("〈ページ番号〉 後半〈画像・図形〉〈フィールド〉"));
    let value = format!("{} 追記 🦀", original_view.replace("リンク", "変更リンク"));
    headers::edit(&mut d, DEFAULT, 0, Edit::Text(value.clone())).unwrap();
    assert_eq!(headers::view(&d, DEFAULT, 0).unwrap().paragraphs[0], value);
    let path = temp.0.join("rich.docx");
    formats::save(&mut d, &path).unwrap();
    let p = Package::read(&path).unwrap();
    for name in [
        "word/_rels/document.xml.rels",
        "word/parts/_rels/source.xml.rels",
        "word/options/custom.xml",
        "word/media/sentinel.bin",
    ] {
        assert_eq!(p.parts[name], before[name], "{name}");
    }
    let result = String::from_utf8(p.parts["word/parts/source.xml"].clone()).unwrap();
    for fragment in [
        "kept-comment",
        "f:keep=\"text\"",
        "f:properties",
        "f:extension",
        "f:keep=\"image\"",
        "PAGE \\* MERGEFORMAT",
        "CACHED",
        "UNCHANGED",
        "CC2233",
        "112233",
        "r:id=\"link\"",
    ] {
        assert!(result.contains(fragment), "Missing {fragment}: {result}");
    }
    let root = p.get("word/parts/source.xml").unwrap();
    let mut rs = Vec::new();
    root.all("r", &mut rs);
    let first = rs
        .iter()
        .find(|r| r.child("t").is_some_and(|t| t.text().starts_with("前半")))
        .unwrap();
    assert!(first.child("rPr").unwrap().child("b").is_some());
    assert_eq!(
        root.elements()
            .filter(|e| e.local() == "p")
            .nth(1)
            .unwrap()
            .attr("f:keep"),
        Some("untouched")
    );
}

#[test]
fn field_atoms_are_replaced_as_a_whole_and_invalid_edits_are_atomic() {
    let mut d = body();
    headers::edit(&mut d, DEFAULT, 0, Edit::Text("Aé🦀Z".into())).unwrap();
    let at = "Aé".len();
    headers::edit(
        &mut d,
        DEFAULT,
        0,
        Edit::InsertField {
            selection: at..at + "🦀".len(),
            field: Field::Page,
        },
    )
    .unwrap();
    let value = headers::view(&d, DEFAULT, 0).unwrap().paragraphs[0].clone();
    assert_eq!(value, "Aé〈ページ番号〉Z");
    let before = serde_json::to_vec(&d).unwrap();
    assert!(
        headers::edit(
            &mut d,
            DEFAULT,
            0,
            Edit::Text(value.replace("ページ", "頁"))
        )
        .is_err()
    );
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    assert!(
        headers::edit(
            &mut d,
            DEFAULT,
            0,
            Edit::InsertField {
                selection: 1..2,
                field: Field::Total
            }
        )
        .is_err()
    );
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    assert!(!headers::edit(&mut d, DEFAULT, 0, Edit::Text(value.clone())).unwrap());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    headers::edit(
        &mut d,
        DEFAULT,
        0,
        Edit::InsertField {
            selection: at..at + "〈ページ番号〉".len(),
            field: Field::Total,
        },
    )
    .unwrap();
    assert_eq!(
        headers::view(&d, DEFAULT, 0).unwrap().paragraphs[0],
        "Aé〈総ページ数〉Z"
    );
    headers::edit(&mut d, DEFAULT, 0, Edit::Text("AéZ".into())).unwrap();
    assert_eq!(headers::view(&d, DEFAULT, 0).unwrap().paragraphs[0], "AéZ");
}

#[test]
fn shared_variants_are_isolated_and_settings_keep_schema_order_and_extensions() {
    let temp = Temp::new();
    let xml = format!(r#"<a:hdr xmlns:a="{W}"><a:p><a:r><a:t>SHARED</a:t></a:r></a:p></a:hdr>"#);
    let mut d = source(&temp, &xml, true);
    let original = d.package.as_ref().unwrap().parts.clone();
    headers::edit(&mut d, DEFAULT, 0, Edit::Text("CHANGED".into())).unwrap();
    let even = Target {
        footer: false,
        variant: Variant::Even,
    };
    assert_eq!(headers::view(&d, even, 0).unwrap().paragraphs[0], "SHARED");
    headers::set_flags(&mut d, true, false).unwrap();
    assert!(!d.word_parts.contains_key("word/options/custom.xml"));
    headers::set_flags(&mut d, true, true).unwrap();
    let path = temp.0.join("isolated.docx");
    formats::save(&mut d, &path).unwrap();
    let p = Package::read(&path).unwrap();
    assert_eq!(
        p.parts["word/parts/source.xml"],
        original["word/parts/source.xml"]
    );
    let new_rels = p
        .parts
        .keys()
        .find(|n| n.starts_with("word/_rels/header") && n.ends_with(".rels"))
        .unwrap();
    let rels = p.get(new_rels).unwrap();
    assert_eq!(
        rels.elements()
            .find(|r| r.attr("Id") == Some("binary"))
            .unwrap()
            .attr("Target"),
        Some("/word/media/sentinel.bin")
    );
    assert_eq!(
        rels.elements()
            .find(|r| r.attr("Id") == Some("link"))
            .unwrap()
            .attr("Target"),
        Some("https://example.invalid/never-fetched")
    );
    assert_eq!(
        p.parts["word/parts/_rels/source.xml.rels"],
        original["word/parts/_rels/source.xml.rels"]
    );

    let settings = p.get("word/options/custom.xml").unwrap();
    let names = settings.elements().map(|e| e.local()).collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "zoom",
            "defaultTabStop",
            "evenAndOddHeaders",
            "compat",
            "option"
        ]
    );
    assert_eq!(
        settings.child("option").unwrap().attr("f:value"),
        Some("keep")
    );
    assert!(headers::view(&d, DEFAULT, 0).unwrap().even);
}

#[test]
fn paragraph_structure_formatting_and_read_only_rules_are_preserved() {
    let mut d = body();
    headers::edit(&mut d, DEFAULT, 0, Edit::Text("FIRST".into())).unwrap();
    headers::edit(
        &mut d,
        DEFAULT,
        0,
        Edit::Format(Format::Color([17, 34, 51])),
    )
    .unwrap();
    headers::edit(&mut d, DEFAULT, 0, Edit::AddParagraph).unwrap();
    headers::edit(&mut d, DEFAULT, 1, Edit::Text("SECOND".into())).unwrap();
    assert_eq!(
        headers::view(&d, DEFAULT, 1).unwrap().paragraphs,
        ["FIRST", "SECOND"]
    );
    assert_eq!(
        headers::view(&d, DEFAULT, 1).unwrap().style.color,
        [17, 34, 51]
    );
    headers::edit(&mut d, DEFAULT, 0, Edit::DeleteParagraph).unwrap();
    assert_eq!(
        headers::view(&d, DEFAULT, 0).unwrap().paragraphs,
        ["SECOND"]
    );
    let before = serde_json::to_vec(&d).unwrap();
    assert!(headers::edit(&mut d, DEFAULT, 0, Edit::Format(Format::Size(f32::NAN))).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    d.read_only = true;
    let before = serde_json::to_vec(&d).unwrap();
    assert!(headers::set_flags(&mut d, true, true).is_err());
    assert!(headers::edit(&mut d, DEFAULT, 0, Edit::Text("NO".into())).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
}

#[test]
fn incremental_unicode_typing_does_not_expand_one_run_per_character() {
    let temp = Temp::new();
    let mut d = body();
    let mut text = String::new();
    for _ in 0..30 {
        for c in "日本é🦀".chars() {
            text.push(c);
            headers::edit(&mut d, DEFAULT, 0, Edit::Text(text.clone())).unwrap();
        }
    }
    let path = temp.0.join("typing.docx");
    formats::save(&mut d, &path).unwrap();
    let p = Package::read(&path).unwrap();
    let part = p
        .parts
        .keys()
        .find(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .unwrap();
    let root = p.get(part).unwrap();
    let mut runs = Vec::new();
    root.all("r", &mut runs);
    assert!(runs.len() <= 2, "{} runs", runs.len());
    assert_eq!(headers::view(&d, DEFAULT, 0).unwrap().paragraphs[0], text);
}

#[test]
fn large_disjoint_changes_keep_existing_field_objects_when_the_diff_budget_is_exhausted() {
    let temp = Temp::new();
    let mut d = body();
    let old = format!("{}{}", "A".repeat(1000), "B".repeat(1000));
    headers::edit(&mut d, DEFAULT, 0, Edit::Text(old)).unwrap();
    headers::edit(
        &mut d,
        DEFAULT,
        0,
        Edit::InsertField {
            selection: 1000..1000,
            field: Field::Page,
        },
    )
    .unwrap();
    let value = format!("{}〈ページ番号〉{}", "C".repeat(1000), "D".repeat(1000));
    headers::edit(&mut d, DEFAULT, 0, Edit::Text(value.clone())).unwrap();
    assert_eq!(headers::view(&d, DEFAULT, 0).unwrap().paragraphs[0], value);
    let path = temp.0.join("large.docx");
    formats::save(&mut d, &path).unwrap();
    let p = Package::read(&path).unwrap();
    let key = p
        .parts
        .keys()
        .find(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .unwrap();
    let root = p.get(key).unwrap();
    let mut fields = Vec::new();
    root.all("fldSimple", &mut fields);
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].attr("w:instr"), Some(" PAGE "));
}

#[test]
fn relocated_xml_parts_and_cross_paragraph_bookmarks_are_kept() {
    let temp = Temp::new();
    let xml = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:bookmarkStart w:id="7" w:name="cross"/><w:r><w:t>START</w:t></w:r></w:p><w:p><w:r><w:t>END</w:t></w:r><w:bookmarkEnd w:id="7"/></w:p></w:hdr>"#
    );
    let d = source(&temp, &xml, false);
    let mut package = (**d.package.as_ref().unwrap()).clone();
    let data = package.parts.remove("word/parts/source.xml").unwrap();
    package
        .parts
        .insert("word/parts/header-content.bin".into(), data);
    let rels = String::from_utf8(package.parts["word/_rels/document.xml.rels"].clone())
        .unwrap()
        .replace("parts/source.xml", "parts/header-content.bin");
    package
        .parts
        .insert("word/_rels/document.xml.rels".into(), rels.into_bytes());
    let path = temp.0.join("relocated.docx");
    package.write(&path).unwrap();
    let mut d = formats::open(&path).unwrap();
    assert_eq!(
        headers::view(&d, DEFAULT, 0).unwrap().paragraphs,
        ["START", "END"]
    );
    let before = serde_json::to_vec(&d).unwrap();
    assert!(headers::edit(&mut d, DEFAULT, 0, Edit::DeleteParagraph).is_err());
    assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    headers::edit(&mut d, DEFAULT, 0, Edit::Text("START edited".into())).unwrap();
    let path = temp.0.join("relocated-saved.docx");
    formats::save(&mut d, &path).unwrap();
    assert!(
        Package::read(&path)
            .unwrap()
            .get("word/parts/header-content.bin")
            .unwrap()
            .text()
            .contains("START edited")
    );
}

#[test]
fn foreign_properties_with_word_local_names_are_not_changed_by_format_commands() {
    let temp = Temp::new();
    let xml = format!(
        r#"<w:hdr xmlns:w="{W}" xmlns:f="urn:foreign"><w:p><f:pPr f:keep="paragraph"/><w:pPr><f:jc f:keep="align"/></w:pPr><w:r><f:rPr f:keep="run"/><w:rPr><f:color f:keep="color"/><w:color w:val="112233"/></w:rPr><w:t>TEXT</w:t></w:r></w:p></w:hdr>"#
    );
    let mut d = source(&temp, &xml, false);
    headers::edit(
        &mut d,
        DEFAULT,
        0,
        Edit::Format(Format::Color([204, 34, 51])),
    )
    .unwrap();
    headers::edit(&mut d, DEFAULT, 0, Edit::Align(ParagraphAlignment::Right)).unwrap();
    assert!(headers::edit(&mut d, DEFAULT, 0, Edit::WordWrap(Some(false))).unwrap());
    assert!(headers::edit(&mut d, DEFAULT, 0, Edit::Kinsoku(Some(false))).unwrap());
    assert!(!headers::edit(&mut d, DEFAULT, 0, Edit::Kinsoku(Some(false))).unwrap());
    let path = temp.0.join("foreign.docx");
    formats::save(&mut d, &path).unwrap();
    let p = Package::read(&path).unwrap();
    let result = String::from_utf8(p.parts["word/parts/source.xml"].clone()).unwrap();
    for keep in ["paragraph", "align", "run", "color"] {
        assert!(result.contains(&format!("f:keep=\"{keep}\"")), "{result}");
    }
    let mut reopened = formats::open(&path).unwrap();
    let view = headers::view(&reopened, DEFAULT, 0).unwrap();
    assert_eq!(view.style.color, [204, 34, 51]);
    assert_eq!(view.alignment, ParagraphAlignment::Right);
    assert_eq!(view.word_wrap, Some(false));
    assert_eq!(view.kinsoku, Some(false));
    assert!(headers::edit(&mut reopened, DEFAULT, 0, Edit::Kinsoku(None)).unwrap());
    assert!(
        headers::edit(
            &mut reopened,
            DEFAULT,
            0,
            Edit::Align(ParagraphAlignment::Distributed)
        )
        .unwrap()
    );
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let view = headers::view(&reopened, DEFAULT, 0).unwrap();
    assert_eq!(view.kinsoku, None);
    assert_eq!(view.alignment, ParagraphAlignment::Distributed);
    assert_eq!(view.word_wrap, Some(false));
}
