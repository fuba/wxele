use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    layout::{self, Draw, TextEngine},
    model::*,
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "wxele-word-pages-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if let Ok(entries) = std::fs::read_dir(&self.0) {
            for entry in entries.flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}
fn paragraph(text: &str, before: bool) -> Paragraph {
    Paragraph {
        text: text.into(),
        format: Default::default(),
        page_break_before: before,
        style: Style::default(),
    }
}

#[test]
fn invalid_document_source_stops_save_before_replacing_the_destination() {
    let temp = Temp::new();
    let path = temp.0.join("existing.docx");
    let mut original = Document::new(Kind::Document);
    original.set_text("元の本文");
    formats::save(&mut original, &path).unwrap();
    let original_bytes = std::fs::read(&path).unwrap();
    let package = Package::read(&path).unwrap();

    for source in [
        None,
        Some("<w:document><w:body></w:document>"),
        Some(
            r#"<w:wrapper xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body/></w:wrapper>"#,
        ),
    ] {
        let mut damaged = package.clone();
        if let Some(xml) = source {
            damaged
                .parts
                .insert("word/document.xml".into(), xml.as_bytes().to_vec());
        } else {
            damaged.parts.remove("word/document.xml");
        }
        let mut doc = original.clone();
        doc.package = Some(damaged.into());
        doc.set_text("編集した本文");
        let error = formats::save(&mut doc, &path).unwrap_err();
        assert!(error.contains("元の本文"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), original_bytes);
        assert_eq!(doc.text(), "編集した本文");
        assert!(doc.dirty);
    }

    let mut doc = original;
    doc.word_document_xml = Some(std::sync::Arc::new("<document><body></document>".into()));
    let new_path = temp.0.join("recovered.docx");
    assert!(
        formats::save(&mut doc, &new_path)
            .unwrap_err()
            .contains("元の本文")
    );
    assert!(!new_path.exists());
}

#[test]
fn paragraph_alignment_spacing_and_line_rules_roundtrip_and_affect_geometry() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Document);
    let mut a = paragraph("A", false);
    a.format = ParagraphFormat {
        suppress_line_numbers: false,
        table_header: None,
        table_cant_split: None,
        indent: Default::default(),
        pagination: Default::default(),
        alignment: ParagraphAlignment::Center,
        before: 12.,
        after: Some(20.),
        line: Some(ParagraphLineSpacing::Exact(24.)),
        tabs: Vec::new(),
        ..Default::default()
    };
    let mut b = paragraph("B\nC", false);
    b.format = ParagraphFormat {
        suppress_line_numbers: false,
        table_header: None,
        table_cant_split: None,
        indent: Default::default(),
        pagination: Default::default(),
        alignment: ParagraphAlignment::Right,
        before: 10.,
        after: Some(0.),
        line: Some(ParagraphLineSpacing::AtLeast(30.)),
        tabs: Vec::new(),
        ..Default::default()
    };
    let expected = vec![a.clone(), b.clone()];
    doc.content = Content::Text(expected.clone());
    for i in 0..3 {
        let path = temp.0.join(format!("spacing-{i}.docx"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        assert_eq!(paragraphs, &expected);
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph = |ch: &str| {
        pages[0]
            .draws
            .iter()
            .find_map(|d| {
                if let Draw::Glyph(g) = d {
                    (g.unicode == ch).then_some(g)
                } else {
                    None
                }
            })
            .unwrap()
    };
    assert!(glyph("A").x > 250. && glyph("A").x < 330.);
    assert!(glyph("B").x > 500.);
    assert!((glyph("C").y - glyph("B").y - 30.).abs() < 0.02);
    // At the paragraph boundary use max(20, 10), not the sum of the two gaps.
    let mut baseline = doc.clone();
    let Content::Text(ps) = &mut baseline.content else {
        panic!()
    };
    ps[0].format.after = Some(0.);
    ps[1].format.before = 0.;
    let baseline_pages = layout::pages(&baseline, &mut TextEngine::default()).unwrap();
    let baseline_y = baseline_pages[0]
        .draws
        .iter()
        .find_map(|d| {
            if let Draw::Glyph(g) = d {
                (g.unicode == "B").then_some(g.y)
            } else {
                None
            }
        })
        .unwrap();
    assert!((glyph("B").y - baseline_y - 20.).abs() < 0.02);
    let mut tiny = paragraph("A\nB\nC", false);
    tiny.format.line = Some(ParagraphLineSpacing::Exact(2.));
    tiny.style.size = 20.;
    tiny.style.underline = "single".into();
    doc.content = Content::Text(vec![tiny]);
    assert_eq!(texts(&doc), ["ABC"]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(
        pages[0]
            .draws
            .iter()
            .filter(|d| matches!(d, Draw::Line { .. }))
            .count(),
        3
    );
}

#[test]
fn spacing_edits_preserve_unknown_properties_and_clear_only_changed_overrides() {
    let temp = Temp::new();
    let path = temp.0.join("spacing-alias.docx");
    let mut doc = Document::new(Kind::Document);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), br#"<word:document xmlns:word="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:f="urn:foreign"><word:body><word:p><word:pPr><word:keepNext/><word:jc word:val="center"/><word:spacing word:before="120" word:after="240" word:line="360" word:lineRule="auto" word:beforeLines="100" word:beforeAutospacing="on" word:afterLines="200" f:keep="yes"/></word:pPr><word:r><word:t>A</word:t></word:r></word:p><word:sectPr/></word:body></word:document>"#.to_vec());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Text(ps) = &mut doc.content else {
        panic!()
    };
    assert_eq!(ps[0].format.line, Some(ParagraphLineSpacing::Multiple(1.5)));
    ps[0].format.before = 8.;
    ps[0].format.before_auto = false;
    ps[0].format.before_lines = None;
    ps[0].format.alignment = ParagraphAlignment::Justify;
    let output = temp.0.join("spacing-alias-edit.docx");
    formats::save(&mut doc, &output).unwrap();
    let package = Package::read(&output).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let properties = root
        .child("body")
        .unwrap()
        .child("p")
        .unwrap()
        .child("pPr")
        .unwrap();
    assert!(properties.child("keepNext").is_some());
    assert_eq!(properties.child("jc").unwrap().attr("w:val"), Some("both"));
    let spacing = properties.child("spacing").unwrap();
    assert_eq!(spacing.attr("w:before"), Some("160"));
    assert_eq!(spacing.attr("w:beforeLines"), None);
    assert_eq!(spacing.attr("w:beforeAutospacing"), Some("0"));
    assert_eq!(spacing.attr("w:afterLines"), Some("200"));
    assert_eq!(spacing.attr("f:keep"), Some("yes"));
    let bytes = std::fs::read(&output).unwrap();
    assert!(docx_rs::read_docx(&bytes).is_ok());
}

#[test]
fn automatic_spacing_uses_compatibility_settings_and_overrides_numeric_spacing() {
    let temp = Temp::new();
    let path = temp.0.join("auto-spacing.docx");
    formats::save(&mut Document::new(Kind::Document), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let namespace = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let mut body = String::new();
    for (text, before, after) in [("A", "0", "on"), ("B", "0", "0"), ("C", "true", "0")] {
        let overrides = match text {
            "A" => r#" w:after="800" w:afterLines="200""#,
            "C" => r#" w:before="800" w:beforeLines="200""#,
            _ => "",
        };
        body.push_str(&format!(
            r#"<w:p><w:pPr><w:spacing w:line="400" w:lineRule="exact" w:beforeAutospacing="{before}" w:afterAutospacing="{after}"{overrides}/></w:pPr><w:r><w:rPr><w:sz w:val="32"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#
        ));
    }
    package.parts.insert(
        "word/document.xml".into(),
        format!(
            r#"<w:document xmlns:w="{namespace}"><w:body>{body}<w:sectPr/></w:body></w:document>"#
        )
        .into_bytes(),
    );
    let gaps = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let baselines: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.y),
                _ => None,
            })
            .collect();
        assert_eq!(baselines.len(), 3);
        [baselines[1] - baselines[0], baselines[2] - baselines[1]]
    };
    for (setting, expected) in [("0", [36., 36.]), ("1", [30., 25.])] {
        package.parts.insert(
            "word/settings.xml".into(),
            format!(r#"<w:settings xmlns:w="{namespace}"><w:compat><w:doNotUseHTMLParagraphAutoSpacing w:val="{setting}"/></w:compat></w:settings>"#).into_bytes(),
        );
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let Content::Text(paragraphs) = &mut doc.content else {
            panic!()
        };
        assert!(paragraphs[0].format.after_auto);
        assert!(paragraphs[2].format.before_auto);
        assert_eq!(paragraphs[0].format.after_lines, Some(200));
        assert_eq!(paragraphs[2].format.before_lines, Some(200));
        paragraphs[1].format.after = Some(0.);
        let output = temp.0.join("auto-spacing-edited.docx");
        formats::save(&mut doc, &output).unwrap();
        for (actual, expected) in gaps(&formats::open(&output).unwrap())
            .into_iter()
            .zip(expected)
        {
            assert!((actual - expected).abs() < 0.01, "{actual} != {expected}");
        }
    }
}

#[test]
fn exact_line_height_clips_large_glyphs_and_validation_prevents_invalid_geometry() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Document);
    doc.print.custom_paper = Some([200., 160.]);
    doc.print.margin = 20.;
    let mut p = paragraph("g\np\nq", false);
    p.style.size = 24.;
    p.format.line = Some(ParagraphLineSpacing::Exact(12.));
    doc.content = Content::Text(vec![p]);
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0]
            .draws
            .iter()
            .filter(|d| matches!(d, Draw::Clip { .. }))
            .count(),
        3
    );
    let (width, _, rgba) = engine.raster(&pages[0], 1.);
    let mut ink = 0;
    for (index, pixel) in rgba.chunks_exact(4).enumerate() {
        if pixel[..3].iter().any(|v| *v < 240) {
            let (x, y) = (index as u32 % width, index as u32 / width);
            assert!((20..180).contains(&x) && (20..56).contains(&y));
            ink += 1;
        }
    }
    assert!(ink > 0);
    let output = temp.0.join("invalid.docx");
    for invalid in [f32::NAN, f32::INFINITY, -1., 10001.] {
        let Content::Text(ps) = &mut doc.content else {
            panic!()
        };
        ps[0].format.before = invalid;
        assert!(layout::pages(&doc, &mut engine).is_err());
        assert!(formats::save(&mut doc, &output).is_err());
        assert!(!output.exists());
    }
}
fn texts(doc: &Document) -> Vec<String> {
    layout::pages(doc, &mut TextEngine::default())
        .unwrap()
        .iter()
        .map(|page| {
            page.draws
                .iter()
                .filter_map(|d| {
                    if let Draw::Glyph(g) = d {
                        Some(g.unicode.as_str())
                    } else {
                        None
                    }
                })
                .collect()
        })
        .collect()
}

#[test]
fn page_breaks_roundtrip_and_control_real_pdf_pages() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Document);
    doc.content = Content::Text(vec![paragraph("A\u{c}B", true), paragraph("C", true)]);
    assert_eq!(texts(&doc), ["A", "B", "C"]);
    for i in 0..3 {
        let path = temp.0.join(format!("roundtrip-{i}.docx"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert_eq!(texts(&doc), ["A", "B", "C"]);
        assert_eq!(doc.text(), "A\u{c}B\nC");
        let package = Package::read(&path).unwrap();
        let xml = std::str::from_utf8(&package.parts["word/document.xml"]).unwrap();
        assert!(!xml.contains('\u{c}'));
        assert!(xml.contains("w:type=\"page\""));
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let path = temp.0.join("pages.pdf");
    assert_eq!(
        wxele::pdf::export(&pages, &mut TextEngine::default(), &path).unwrap(),
        0
    );
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.windows(8).any(|part| part == b"/Count 3"));
    doc.set_text("AA\u{c}B\nC");
    assert_eq!(texts(&doc), ["AA", "B", "C"]);
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[1].page_break_before = false;
    let path = temp.0.join("disabled.docx");
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    assert_eq!(texts(&doc), ["AA", "BC"]);
}

#[test]
fn explicit_breaks_keep_blank_pages_but_before_does_not_duplicate_page_tops() {
    let mut doc = Document::new(Kind::Document);
    doc.content = Content::Text(vec![
        paragraph("\u{c}A\u{c}\u{c}B\u{c}", true),
        paragraph("C", true),
    ]);
    assert_eq!(texts(&doc), ["", "A", "", "B", "C"]);
    doc.content = Content::Text(vec![paragraph("A\u{c}", false), paragraph("B", true)]);
    assert_eq!(texts(&doc), ["A", "B"]);
}

#[test]
fn decorated_lines_and_natural_overflow_preserve_text_across_explicit_breaks() {
    let mut doc = Document::new(Kind::Document);
    let mut p = paragraph("A\nB\u{c}C\nD", false);
    p.style.underline = "single".into();
    p.style.strike = true;
    doc.content = Content::Text(vec![p]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(texts(&doc), ["AB", "CD"]);
    for page in &pages {
        assert_eq!(
            page.draws
                .iter()
                .filter(|d| matches!(d, Draw::Line { .. }))
                .count(),
            4
        );
    }
    doc.print.custom_paper = Some([180., 100.]);
    doc.print.margin = 20.;
    doc.content = Content::Text(vec![paragraph(
        &format!("{}\u{c}Z", "日本語 🦀\n".repeat(18)),
        false,
    )]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages.len() > 2);
    let page_texts = texts(&doc);
    assert_eq!(page_texts.last().unwrap(), "Z");
    assert_eq!(page_texts.join("").matches('本').count(), 18);
    assert_eq!(page_texts.join("").matches('🦀').count(), 18);
}

#[test]
fn aliased_page_properties_and_breaks_keep_their_meaning_after_edits() {
    let temp = Temp::new();
    let path = temp.0.join("alias.docx");
    let mut doc = Document::new(Kind::Document);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), br#"<word:document xmlns:word="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><word:body><word:p><word:pPr><word:pageBreakBefore word:val="off"/></word:pPr><word:r><word:t>A</word:t><word:lastRenderedPageBreak/></word:r></word:p><word:p><word:pPr><word:keepNext/><word:pageBreakBefore/></word:pPr><word:r><word:t>B</word:t><word:br word:type="page" word:clear="all"/><word:t>C</word:t></word:r></word:p><word:sectPr/></word:body></word:document>"#.to_vec());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(texts(&doc), ["A", "B", "C"]);
    doc.set_text("A\nBB\u{c}C");
    let output = temp.0.join("alias-edited.docx");
    formats::save(&mut doc, &output).unwrap();
    let doc = formats::open(&output).unwrap();
    assert_eq!(texts(&doc), ["A", "BB", "C"]);
    let package = Package::read(&output).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let ps = root
        .child("body")
        .unwrap()
        .elements()
        .filter(|p| p.local() == "p")
        .collect::<Vec<_>>();
    assert!(ps[1].child("pPr").unwrap().child("keepNext").is_some());
    assert_eq!(
        ps[1]
            .child("r")
            .unwrap()
            .child("br")
            .unwrap()
            .attr("w:clear"),
        Some("all")
    );
    let mut json = serde_json::to_value(paragraph("old recovery", false)).unwrap();
    json.as_object_mut().unwrap().remove("page_break_before");
    assert!(
        !serde_json::from_value::<Paragraph>(json)
            .unwrap()
            .page_break_before
    );
}
