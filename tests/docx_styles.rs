use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    layout::{self, TextEngine},
    model::*,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STYLE_PART: &str = "word/format/styles.xml";
const STYLES: &str = r#"<sty:styles xmlns:sty="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<sty:docDefaults><sty:rPrDefault><sty:rPr><sty:rFonts sty:ascii="Liberation Sans" sty:eastAsia="Yu Gothic"/><sty:sz sty:val="20"/><sty:color sty:val="203040"/></sty:rPr></sty:rPrDefault><sty:pPrDefault><sty:pPr><sty:spacing sty:before="40" sty:after="60" sty:line="240" sty:lineRule="auto"/></sty:pPr></sty:pPrDefault></sty:docDefaults>
<sty:style sty:type="paragraph" sty:styleId="Normal" sty:default="1"><sty:pPr><sty:spacing sty:after="120"/></sty:pPr><sty:rPr><sty:sz sty:val="24"/><sty:b/></sty:rPr></sty:style>
<sty:style sty:type="paragraph" sty:styleId="Heading"><sty:basedOn sty:val="Normal"/><sty:pPr><sty:jc sty:val="center"/><sty:pageBreakBefore/><sty:spacing sty:before="240"/></sty:pPr><sty:rPr><sty:sz sty:val="40"/><sty:i/><sty:b sty:val="0"/></sty:rPr></sty:style>
<sty:style sty:type="paragraph" sty:styleId="Child"><sty:basedOn sty:val="Heading"/><sty:rPr><sty:b/><sty:u/></sty:rPr></sty:style>
<sty:style sty:type="character" sty:styleId="Emphasis"><sty:rPr><sty:strike/><sty:color sty:val="CC3344"/></sty:rPr></sty:style>
<sty:style sty:type="character" sty:styleId="Strong"><sty:basedOn sty:val="Emphasis"/><sty:rPr><sty:b/></sty:rPr></sty:style>
<sty:style sty:type="paragraph" sty:styleId="Orphan"><sty:basedOn sty:val="Missing"/><sty:pPr><sty:jc sty:val="right"/></sty:pPr><sty:rPr><sty:sz sty:val="30"/></sty:rPr></sty:style>
<sty:style sty:type="paragraph" sty:styleId="WrongParent"><sty:basedOn sty:val="Strong"/><sty:rPr><sty:sz sty:val="28"/></sty:rPr></sty:style>
</sty:styles>"#;
const DOCUMENT: &str = r#"<word:document xmlns:word="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:f="urn:foreign"><word:body>
<word:p><word:r><word:t>通常本文</word:t></word:r></word:p>
<word:p><word:pPr><word:pStyle word:val="Child"/><word:spacing word:after="360"/><word:rPr><word:sz word:val="4"/></word:rPr><f:keep value="yes"/></word:pPr><word:r><word:rPr><word:rStyle word:val="Strong"/><word:i word:val="0"/><f:keep value="run"/></word:rPr><word:t>見出し 日本語 / 中文 / 한국어 / Tiếng Việt 🦀</word:t></word:r></word:p>
<word:p><word:pPr><word:pStyle word:val="Orphan"/></word:pPr><word:r><word:t>親がない段落</word:t></word:r></word:p>
<word:p><word:pPr><word:pStyle word:val="WrongParent"/></word:pPr><word:r><word:t>異なる種類の親</word:t></word:r></word:p>
<word:p><word:pPr><word:rPr><word:sz word:val="44"/></word:rPr></word:pPr></word:p>
<word:sectPr/></word:body></word:document>"#;
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "wxele-docx-styles-{}-{}",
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
fn fixture(temp: &Temp, name: &str, styles: &str, xml: &str) -> PathBuf {
    let path = temp.0.join(name);
    formats::save(&mut Document::new(Kind::Document), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package
        .parts
        .insert(STYLE_PART.into(), styles.as_bytes().to_vec());
    package
        .parts
        .insert("word/document.xml".into(), xml.as_bytes().to_vec());
    package
        .parts
        .insert("word/media/untouched.dat".into(), vec![9, 2, 6]);
    let mut relationships = package.get("word/_rels/document.xml.rels").unwrap();
    relationships.push(
        Element::new("Relationship")
            .with("Id", "styles")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            )
            .with("Target", "format/styles.xml"),
    );
    package.put("word/_rels/document.xml.rels", &relationships);
    let mut types = package.get("[Content_Types].xml").unwrap();
    types.push(
        Element::new("Override")
            .with("PartName", &format!("/{STYLE_PART}"))
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
            ),
    );
    package.put("[Content_Types].xml", &types);
    package.write(&path).unwrap();
    path
}
fn ps(doc: &Document) -> &[Paragraph] {
    let Content::Text(ps) = &doc.content else {
        panic!()
    };
    ps
}

#[test]
fn right_to_left_paragraph_resolves_and_edits_logical_indent_sides() {
    use layout::Draw;
    let temp = Temp::new();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}">
        <w:style w:type="paragraph" w:styleId="Bidi">
          <w:pPr><w:bidi/><w:ind w:start="1200" w:end="400" w:endChars="100"/><w:jc w:val="start"/></w:pPr>
        </w:style>
    </w:styles>"#
    );
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body>
        <w:p><w:pPr><w:pStyle w:val="Bidi"/></w:pPr><w:r><w:t>右 日本語</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Bidi"/><w:bidi w:val="0"/></w:pPr><w:r><w:t>左 日本語</w:t></w:r></w:p>
        <w:sectPr/>
    </w:body></w:document>"#
    );
    let path = fixture(&temp, "bidi.docx", &styles, &document);
    let mut doc = formats::open(&path).unwrap();
    let rtl = &ps(&doc)[0].format;
    let ltr = &ps(&doc)[1].format;
    assert!(rtl.word_right_to_left);
    assert!(!ltr.word_right_to_left);
    assert_eq!(rtl.alignment, ParagraphAlignment::Right);
    assert_eq!(ltr.alignment, ParagraphAlignment::Left);
    assert_eq!([rtl.indent.left, rtl.indent.right], [20., 60.]);
    assert_eq!([ltr.indent.left, ltr.indent.right], [60., 20.]);
    assert_eq!(rtl.indent.left_chars, Some(1.));
    assert_eq!(ltr.indent.right_chars, Some(1.));
    let glyph_x = |doc: &Document, text| {
        layout::pages(doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph_x(&doc, "右") > glyph_x(&doc, "左") + 100.);
    let Content::Text(paragraphs) = &mut doc.content else {
        unreachable!()
    };
    paragraphs[0].format.indent.right = 80.;
    paragraphs[0].format.alignment = ParagraphAlignment::Left;
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let rtl = &ps(&reopened)[0].format;
    assert!(rtl.word_right_to_left);
    assert_eq!(rtl.alignment, ParagraphAlignment::Left);
    assert_eq!([rtl.indent.left, rtl.indent.right], [20., 80.]);
    assert_eq!(rtl.indent.left_chars, Some(1.));
    assert!(glyph_x(&reopened, "右") < glyph_x(&reopened, "左"));
}

#[test]
fn right_to_left_first_line_indent_resets_after_the_first_line() {
    use layout::Draw;
    let temp = Temp::new();
    let paragraphs = [
        ("firstLine", ""),
        ("hanging", ""),
        (
            "firstLine",
            r#"<w:tabs><w:tab w:val="bar" w:pos="1000"/></w:tabs>"#,
        ),
        (
            "hanging",
            r#"<w:tabs><w:tab w:val="bar" w:pos="1000"/></w:tabs>"#,
        ),
    ]
    .map(|(kind, tabs)| {
        format!(
            r#"
        <w:p><w:pPr>{tabs}<w:bidi/><w:ind w:start="800" w:{kind}="600"/></w:pPr>
        <w:r><w:t>同</w:t><w:br/><w:t>同</w:t></w:r></w:p>"#
        )
    })
    .concat();
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body>{paragraphs}<w:sectPr/></w:body></w:document>"#
    );
    let path = fixture(&temp, "bidi-first-line.docx", STYLES, &document);
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let positions: Vec<_> = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "同" => Some(glyph.x),
            _ => None,
        })
        .collect();
    assert_eq!(positions.len(), 8);
    for (lines, indent) in positions.chunks_exact(2).zip([30., -30., 30., -30.]) {
        assert!((lines[1] - lines[0] - indent).abs() < 0.1, "{positions:?}");
    }
}

#[test]
fn word_bidi_sets_the_base_direction_of_mixed_script_lines() {
    use layout::Draw;
    let temp = Temp::new();
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body>
        <w:p><w:r><w:t>日本語 123 - שלום</w:t></w:r></w:p>
        <w:p><w:pPr><w:bidi/></w:pPr><w:r><w:t>日本語 123 - שלום</w:t></w:r></w:p>
        <w:sectPr/>
    </w:body></w:document>"#
    );
    let path = fixture(&temp, "bidi-mixed.docx", STYLES, &document);
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs: Vec<_> = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .collect();
    assert!(
        glyphs
            .iter()
            .all(|glyph| !glyph.unicode.contains('\u{200f}'))
    );
    let xs = |text| {
        glyphs
            .iter()
            .filter(|glyph| glyph.unicode == text)
            .map(|glyph| glyph.x)
            .collect::<Vec<_>>()
    };
    let japanese = xs("日");
    let hebrew = xs("ש");
    let first_digit = xs("1");
    let last_digit = xs("3");
    assert_eq!(japanese.len(), 2);
    assert_eq!(hebrew.len(), 2);
    assert!(japanese[0] < hebrew[0]);
    assert!(japanese[1] > hebrew[1]);
    assert!(first_digit[1] < last_digit[1]);
}

#[test]
fn right_to_left_decimal_tabs_align_different_length_numbers() {
    use layout::Draw;
    let temp = Temp::new();
    let paragraphs = ["12.345", "789.0"]
        .map(|number| {
            format!(
                r#"
        <w:p><w:pPr><w:tabs><w:tab w:val="decimal" w:pos="2000"/>
          <w:tab w:val="bar" w:pos="2400"/></w:tabs><w:bidi/><w:ind w:start="800"/></w:pPr>
        <w:r><w:t>項</w:t><w:tab/><w:t>{number}</w:t></w:r></w:p>"#
            )
        })
        .concat();
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body>{paragraphs}<w:sectPr/></w:body></w:document>"#
    );
    let path = fixture(&temp, "bidi-decimal.docx", STYLES, &document);
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let mut decimal_points = Vec::new();
    let mut bars = Vec::new();
    for draw in &pages[0].draws {
        match draw {
            Draw::Glyph(glyph) if glyph.unicode == "." => decimal_points.push(glyph.x),
            Draw::Line {
                x, x2, width: 0.5, ..
            } if x == x2 => bars.push(*x),
            _ => {}
        }
    }
    assert_eq!(decimal_points.len(), 2);
    assert_eq!(bars.len(), 2);
    for (decimal, bar) in decimal_points.into_iter().zip(bars) {
        assert!(
            (decimal - bar - 20.).abs() < 0.2,
            "decimal {decimal}, bar {bar}"
        );
    }
}

#[test]
fn distributed_word_paragraph_draws_the_final_line_and_survives_save() {
    let temp = Temp::new();
    let path = fixture(&temp, "distributed.docx", STYLES, DOCUMENT);
    let mut doc = formats::open(&path).unwrap();
    let Content::Text(paragraphs) = &mut doc.content else {
        unreachable!()
    };
    paragraphs[0].text = "山川海".into();
    paragraphs[0].format.alignment = ParagraphAlignment::Distributed;
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    assert_eq!(
        ps(&doc)[0].format.alignment,
        ParagraphAlignment::Distributed
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph_x = |text| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph_x("海") - glyph_x("山") > 100.);
}

#[test]
fn paragraph_shading_follows_style_and_direct_override_in_print_layout() {
    let temp = Temp::new();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Shaded"><w:pPr><w:shd w:val="clear" w:fill="CCDDEE"/></w:pPr></w:style></w:styles>"#
    );
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body>
        <w:p><w:pPr><w:pStyle w:val="Shaded"/><w:ind w:left="400" w:right="200"/></w:pPr><w:r><w:t>継承</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Shaded"/><w:shd w:val="clear" w:fill="AA3355"/></w:pPr><w:r><w:t>直接</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Shaded"/><w:pageBreakBefore/><w:shd w:val="nil"/></w:pPr><w:r><w:t>解除</w:t></w:r></w:p>
        <w:sectPr/></w:body></w:document>"#
    );
    let path = fixture(&temp, "paragraph-shading.docx", &styles, &xml);
    let check = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let colored = |page: &layout::Page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    layout::Draw::Rect { x, w, color, .. }
                        if matches!(color, [204, 221, 238] | [170, 51, 85]) =>
                    {
                        Some((*x, *w, *color))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let shading = colored(&pages[0]);
        assert_eq!(shading.len(), 2);
        assert_eq!(shading[0].2, [204, 221, 238]);
        assert_eq!(shading[1].2, [170, 51, 85]);
        assert_eq!(shading[0].0 - shading[1].0, 20.);
        assert_eq!(shading[1].1 - shading[0].1, 30.);
        assert!(colored(&pages[1]).is_empty());
    };
    let mut doc = formats::open(&path).unwrap();
    check(&doc);
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[0].text.push_str("の編集");
    formats::save(&mut doc, &path).unwrap();
    check(&formats::open(&path).unwrap());
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[0].format.word_shading = None;
    paragraphs[0].format.word_shading_edited = true;
    paragraphs[1].format.word_shading = Some([12, 34, 56]);
    paragraphs[1].format.word_shading_edited = true;
    formats::save(&mut doc, &path).unwrap();
    let edited = formats::open(&path).unwrap();
    assert_eq!(ps(&edited)[0].format.word_shading, None);
    assert_eq!(ps(&edited)[1].format.word_shading, Some([12, 34, 56]));
    let saved = Package::read(&path).unwrap();
    assert_eq!(saved.parts[STYLE_PART], styles.as_bytes());
}

#[test]
fn paragraph_borders_use_between_edges_for_matching_style_paragraphs() {
    let temp = Temp::new();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Framed"><w:pPr>
        <w:pBdr><w:top w:val="single" w:sz="8" w:color="A00000" w:themeColor="accent2"/><w:left w:val="single" w:sz="8" w:space="3" w:color="00A000"/>
        <w:bottom w:val="single" w:sz="8" w:color="0000A0"/><w:between w:val="single" w:sz="8" w:space="9" w:color="AA6600"/></w:pBdr>
        </w:pPr></w:style></w:styles>"#
    );
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body>
        <w:p><w:pPr><w:pStyle w:val="Framed"/></w:pPr><w:r><w:t>First</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Framed"/></w:pPr><w:r><w:t>Second</w:t></w:r></w:p>
        <w:p><w:r><w:t>Outside</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
    );
    let path = fixture(&temp, "paragraph-borders.docx", &styles, &xml);
    let mut doc = formats::open(&path).unwrap();
    let check = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let edges = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Line { color, .. } => Some(*color),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            edges,
            [
                [160, 0, 0],
                [0, 160, 0],
                [170, 102, 0],
                [0, 0, 160],
                [0, 160, 0]
            ]
        );
    };
    check(&doc);
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[0].text.push_str(" edited");
    formats::save(&mut doc, &path).unwrap();
    check(&formats::open(&path).unwrap());
    let saved = Package::read(&path).unwrap();
    assert_eq!(saved.parts[STYLE_PART], styles.as_bytes());
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[0].format.word_borders = None;
    paragraphs[0].format.word_borders_edited = true;
    let format = &mut paragraphs[1].format;
    format.word_border_line_override = Some("dotted".into());
    format.word_border_measure_overrides = [Some(16), Some(6)];
    for (index, entry) in format
        .word_borders
        .as_mut()
        .unwrap()
        .edges
        .iter_mut()
        .enumerate()
    {
        if let Some((edge, space)) = entry {
            edge.style = "dotted".into();
            edge.width = 2.;
            if index != 4 {
                *space = 6.;
            }
        }
    }
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert!(ps(&reopened)[0].format.word_borders.is_none());
    assert!(ps(&reopened)[1].format.word_borders.is_some());
    let saved = Package::read(&path).unwrap();
    assert_eq!(saved.parts[STYLE_PART], styles.as_bytes());
    let document = saved.get("word/document.xml").unwrap();
    let borders = document
        .child("body")
        .unwrap()
        .elements()
        .filter(|element| element.local() == "p")
        .nth(1)
        .unwrap()
        .child("pPr")
        .unwrap()
        .child("pBdr")
        .unwrap();
    let top = borders.child("top").unwrap();
    assert_eq!(top.attr("w:val"), Some("dotted"));
    assert_eq!(top.attr("w:themeColor"), Some("accent2"));
    assert_eq!(top.attr("w:sz"), Some("16"));
    assert_eq!(borders.child("left").unwrap().attr("w:space"), Some("6"));
    assert_eq!(borders.child("between").unwrap().attr("w:space"), Some("9"));
}

#[test]
fn explicit_page_break_at_a_paragraph_edge_keeps_the_outer_borders() {
    let temp = Temp::new();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Framed"><w:pPr>
        <w:pBdr><w:top w:val="single" w:color="A00000"/>
        <w:bottom w:val="single" w:color="0000A0"/>
        <w:between w:val="single" w:color="AA6600"/></w:pBdr>
        </w:pPr></w:style></w:styles>"#
    );
    let page_break = r#"<w:br w:type="page"/>"#;
    for (index, (trailing, leading)) in [(page_break, ""), ("", page_break)].into_iter().enumerate()
    {
        let xml = format!(
            r#"<w:document xmlns:w="{W}"><w:body>
            <w:p><w:pPr><w:pStyle w:val="Framed"/></w:pPr><w:r><w:t>先頭</w:t>{trailing}</w:r></w:p>
            <w:p><w:pPr><w:pStyle w:val="Framed"/></w:pPr><w:r>{leading}<w:t>次のページ</w:t></w:r></w:p>
            <w:sectPr/></w:body></w:document>"#
        );
        let path = fixture(&temp, &format!("border-break-{index}.docx"), &styles, &xml);
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for page in pages {
            let colors: Vec<_> = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    layout::Draw::Line { color, .. } => Some(*color),
                    _ => None,
                })
                .collect();
            assert_eq!(colors, [[160, 0, 0], [0, 0, 160]]);
        }
    }
}

#[test]
fn explicit_page_break_inside_a_paragraph_keeps_outer_edges_at_paragraph_ends() {
    let temp = Temp::new();
    let styles = format!(r#"<w:styles xmlns:w="{W}"/>"#);
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:pBdr>
        <w:top w:val="single" w:color="A00000"/>
        <w:bottom w:val="single" w:color="0000A0"/>
        </w:pBdr></w:pPr><w:r><w:t>前半</w:t><w:br w:type="page"/><w:t>後半</w:t></w:r>
        </w:p><w:sectPr/></w:body></w:document>"#
    );
    let path = fixture(&temp, "border-with-internal-break.docx", &styles, &xml);
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, expected) in pages.into_iter().zip([[160, 0, 0], [0, 0, 160]]) {
        let colors: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Line { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(colors, [expected]);
    }
}

#[test]
fn triple_paragraph_and_page_borders_draw_three_parallel_lines() {
    let temp = Temp::new();
    let styles = format!(r#"<w:styles xmlns:w="{W}"/>"#);
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:pBdr>
        <w:bottom w:val="triple" w:sz="8" w:color="A00000"/>
        </w:pBdr></w:pPr><w:r><w:t>三重罫線</w:t></w:r></w:p>
        <w:sectPr><w:pgBorders w:offsetFrom="page">
        <w:top w:val="triple" w:sz="8" w:space="24" w:color="0000A0"/>
        </w:pgBorders></w:sectPr></w:body></w:document>"#
    );
    let path = fixture(&temp, "triple-border.docx", &styles, &xml);
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
    for expected in [[160, 0, 0], [0, 0, 160]] {
        let mut positions: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Line {
                    color,
                    y,
                    y2,
                    width,
                    ..
                } if *color == expected => {
                    assert_eq!(y, y2);
                    assert_eq!(*width, 1.);
                    Some(*y)
                }
                _ => None,
            })
            .collect();
        positions.sort_by(f32::total_cmp);
        assert_eq!(positions.len(), 3);
        assert!((positions[1] - positions[0] - 2.).abs() < 0.001);
        assert!((positions[2] - positions[1] - 2.).abs() < 0.001);
    }
}

#[test]
fn automatic_page_break_keeps_paragraph_side_borders_on_each_page() {
    let temp = Temp::new();
    let styles = format!(r#"<w:styles xmlns:w="{W}"/>"#);
    let lines = vec!["<w:t>段落の本文</w:t>"; 28].join("<w:br/>");
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:pBdr>
        <w:top w:val="single" w:color="A00000"/>
        <w:bottom w:val="single" w:color="0000A0"/>
        <w:left w:val="single" w:color="008000"/>
        </w:pBdr></w:pPr><w:r>{lines}</w:r></w:p>
        <w:sectPr><w:pgSz w:w="5200" w:h="4000"/>
        <w:pgMar w:top="400" w:bottom="400" w:left="400" w:right="400"/>
        </w:sectPr></w:body></w:document>"#
    );
    let path = fixture(&temp, "border-with-automatic-break.docx", &styles, &xml);
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
    assert!(pages.len() >= 3);
    for (index, page) in pages.iter().enumerate() {
        let mut expected = vec![];
        if index == 0 {
            expected.push([160, 0, 0]);
        }
        if index + 1 == pages.len() {
            expected.push([0, 0, 160]);
        }
        expected.push([0, 128, 0]);
        let colors: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Line { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(colors, expected, "page {}", index + 1);
    }
}

#[test]
fn leading_column_break_keeps_first_line_indent_and_uses_outer_borders() {
    let temp = Temp::new();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Framed"><w:pPr>
        <w:ind w:firstLine="480"/>
        <w:pBdr><w:top w:val="single" w:space="0" w:color="A00000"/>
        <w:bottom w:val="single" w:color="0000A0"/>
        <w:between w:val="single" w:color="AA6600"/></w:pBdr>
        </w:pPr></w:style></w:styles>"#
    );
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body>
        <w:p><w:pPr><w:pStyle w:val="Framed"/></w:pPr><w:r><w:t>A</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Framed"/></w:pPr><w:r><w:br w:type="column"/><w:t>A</w:t></w:r></w:p>
        <w:sectPr><w:cols w:num="2" w:space="360"/></w:sectPr>
        </w:body></w:document>"#
    );
    let path = fixture(&temp, "border-column-break.docx", &styles, &xml);
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let mut top_edges = Vec::new();
    let mut colors = Vec::new();
    let mut glyphs = Vec::new();
    for draw in &pages[0].draws {
        match draw {
            layout::Draw::Line { x, color, .. } => {
                colors.push(*color);
                if *color == [160, 0, 0] {
                    top_edges.push(*x);
                }
            }
            layout::Draw::Glyph(glyph) if glyph.unicode == "A" => glyphs.push(glyph.x),
            _ => {}
        }
    }
    assert_eq!(colors, [[160, 0, 0], [0, 0, 160], [160, 0, 0], [0, 0, 160]]);
    assert!(top_edges[1] > top_edges[0]);
    assert_eq!(glyphs.len(), 2);
    let indent = glyphs[0] - top_edges[0];
    assert!((indent - 24.).abs() < 1.);
    assert!((glyphs[1] - top_edges[1] - indent).abs() < 0.05);
}

#[test]
fn character_styles_and_direct_runs_can_override_character_grid_snapping() {
    let temp = Temp::new();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}">
        <w:style w:type="character" w:styleId="Free"><w:rPr><w:snapToGrid w:val="0"/></w:rPr></w:style>
        <w:style w:type="character" w:styleId="Inherited"><w:basedOn w:val="Free"/></w:style>
        </w:styles>"#
    );
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p>
        <w:r><w:t>甲甲</w:t></w:r>
        <w:r><w:rPr><w:rStyle w:val="Inherited"/></w:rPr><w:t>乙乙</w:t></w:r>
        <w:r><w:rPr><w:rStyle w:val="Inherited"/><w:snapToGrid/></w:rPr><w:t>丙丙</w:t></w:r>
        <w:r><w:rPr><w:snapToGrid w:val="0"/></w:rPr><w:t>丁丁</w:t></w:r>
        </w:p><w:sectPr><w:docGrid w:type="snapToChars" w:linePitch="600" w:charSpace="77824"/></w:sectPr>
        </w:body></w:document>"#
    );
    let path = fixture(&temp, "run-grid.docx", &styles, &xml);
    let mut doc = formats::open(&path).unwrap();
    let gaps = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        ["甲", "乙", "丙", "丁"].map(|text| {
            let xs = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    layout::Draw::Glyph(g) if g.unicode == text => Some(g.x),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(xs.len(), 2);
            xs[1] - xs[0]
        })
    };
    let original = gaps(&doc);
    assert!(
        (original[0] - 30.).abs() < 0.05 && (original[2] - 30.).abs() < 0.05,
        "{original:?}"
    );
    assert!(
        (5. ..20.).contains(&original[1]) && (5. ..20.).contains(&original[3]),
        "{original:?}"
    );
    let output = temp.0.join("run-grid-saved.docx");
    formats::save(&mut doc, &output).unwrap();
    assert_eq!(gaps(&formats::open(&output).unwrap()), original);
    assert_eq!(
        Package::read(&output).unwrap().parts[STYLE_PART],
        styles.as_bytes()
    );
}

#[test]
fn contextual_spacing_resolves_defaults_and_uses_the_same_style_gap_in_print() {
    let temp = Temp::new();
    let styles = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:style w:type="paragraph" w:styleId="Normal" w:default="1">
            <w:pPr><w:spacing w:before="240" w:after="200"/><w:contextualSpacing/></w:pPr>
        </w:style>
        <w:style w:type="paragraph" w:styleId="Other"><w:basedOn w:val="Normal"/>
            <w:pPr><w:contextualSpacing w:val="0"/></w:pPr>
        </w:style>
    </w:styles>"#;
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
        <w:p><w:r><w:t>A</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Normal"/><w:contextualSpacing w:val="0"/></w:pPr><w:r><w:t>B</w:t></w:r></w:p>
        <w:p><w:r><w:t>C</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Other"/><w:contextualSpacing/></w:pPr><w:r><w:t>D</w:t></w:r></w:p>
        <w:sectPr/>
    </w:body></w:document>"#;
    let path = fixture(&temp, "contextual.docx", styles, xml);
    let control = fixture(
        &temp,
        "plain.docx",
        &styles.replace("<w:contextualSpacing/>", ""),
        xml,
    );
    let mut doc = formats::open(&path).unwrap();
    let paragraphs = ps(&doc);
    assert_eq!(
        paragraphs[0].format.paragraph_style_id.as_deref(),
        Some("Normal")
    );
    assert!(paragraphs[0].format.contextual_spacing);
    assert!(!paragraphs[1].format.contextual_spacing);
    assert!(paragraphs[3].format.contextual_spacing);
    let baselines = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph)
                    if ["A", "B", "C", "D"].contains(&glyph.unicode.as_str()) =>
                {
                    Some(glyph.y)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let contextual = baselines(&doc);
    let plain = baselines(&formats::open(&control).unwrap());
    assert_eq!(contextual.len(), 4);
    for (index, expected) in [0., 10., 22., 22.].into_iter().enumerate() {
        assert!((plain[index] - contextual[index] - expected).abs() < 0.01);
    }
    let saved = temp.0.join("contextual-copy.docx");
    formats::save(&mut doc, &saved).unwrap();
    assert_eq!(baselines(&formats::open(&saved).unwrap()), contextual);
    assert_eq!(
        Package::read(&saved).unwrap().parts[STYLE_PART],
        styles.as_bytes()
    );
}

#[test]
fn paragraph_line_unit_spacing_is_inherited_and_a_point_edit_replaces_one_side() {
    let temp = Temp::new();
    let styles = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:style w:type="paragraph" w:styleId="Normal" w:default="1">
            <w:pPr><w:spacing w:before="60" w:after="40" w:beforeLines="100" w:afterLines="50" w:line="400" w:lineRule="exact"/></w:pPr>
        </w:style>
    </w:styles>"#;
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
        <w:p><w:r><w:t>A</w:t></w:r></w:p>
        <w:p><w:r><w:t>B</w:t></w:r></w:p>
        <w:sectPr/>
    </w:body></w:document>"#;
    let path = fixture(&temp, "line-spacing.docx", styles, xml);
    let mut doc = formats::open(&path).unwrap();
    let gap = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let ys = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                layout::Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "A" | "B") => {
                    Some(glyph.y)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        ys[1] - ys[0]
    };
    assert!((gap(&doc) - 40.).abs() < 0.01);
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[1].format.before = 6.;
    paragraphs[1].format.before_lines = None;
    assert!((gap(&doc) - 30.).abs() < 0.01);
    let saved = temp.0.join("line-spacing-edited.docx");
    formats::save(&mut doc, &saved).unwrap();
    let reopened = formats::open(&saved).unwrap();
    assert!((gap(&reopened) - 30.).abs() < 0.01);
    assert_eq!(ps(&reopened)[1].format.before_lines, None);
    assert_eq!(ps(&reopened)[1].format.after_lines, Some(50));
    assert_eq!(
        Package::read(&saved).unwrap().parts[STYLE_PART],
        styles.as_bytes()
    );
}

#[test]
fn defaults_based_on_character_styles_and_direct_overrides_resolve_together() {
    let temp = Temp::new();
    let path = fixture(&temp, "inherit.docx", STYLES, DOCUMENT);
    let doc = formats::open(&path).unwrap();
    let p = ps(&doc);
    assert_eq!(p[0].style.size, 12.);
    assert!(p[0].style.bold);
    assert_eq!(p[0].style.color, [0x20, 0x30, 0x40]);
    assert_eq!(p[0].style.font, "Yu Gothic");
    assert_eq!(p[0].format.before, 2.);
    assert_eq!(p[0].format.after, Some(6.));
    assert_eq!(p[1].style.size, 20.);
    assert!(p[1].style.bold);
    assert!(!p[1].style.italic);
    assert!(p[1].style.strike);
    assert_eq!(p[1].style.underline, "single");
    assert_eq!(p[1].style.color, [0xCC, 0x33, 0x44]);
    assert_eq!(p[1].format.alignment, ParagraphAlignment::Center);
    assert_eq!(p[1].format.before, 12.);
    assert_eq!(p[1].format.after, Some(18.));
    assert_eq!(p[1].format.line, Some(ParagraphLineSpacing::Multiple(1.)));
    assert!(p[1].page_break_before);
    assert_eq!(p[2].style.size, 15.);
    assert!(!p[2].style.bold);
    assert_eq!(p[2].format.alignment, ParagraphAlignment::Right);
    assert_eq!(p[3].style.size, 14.);
    assert!(!p[3].style.strike);
    assert_eq!(p[4].style.size, 22.);
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn text_only_edits_keep_style_links_and_definition_bytes_over_multiple_saves() {
    let temp = Temp::new();
    let path = fixture(&temp, "preserve.docx", STYLES, DOCUMENT);
    let mut doc = formats::open(&path).unwrap();
    let formats_before = ps(&doc)
        .iter()
        .map(|p| (p.style.clone(), p.format.clone(), p.page_break_before))
        .collect::<Vec<_>>();
    doc.set_text(&doc.text().replacen("見出し", "編集した見出し", 1));
    for i in 0..3 {
        let output = temp.0.join(format!("preserve-{i}.docx"));
        formats::save(&mut doc, &output).unwrap();
        let package = Package::read(&output).unwrap();
        assert_eq!(package.parts[STYLE_PART], STYLES.as_bytes());
        assert_eq!(package.parts["word/media/untouched.dat"], [9, 2, 6]);
        let root = package.get("word/document.xml").unwrap();
        let paragraphs = root
            .child("body")
            .unwrap()
            .elements()
            .filter(|e| e.namespace_uri() == Some(W) && e.local() == "p")
            .collect::<Vec<_>>();
        assert!(paragraphs[0].child("r").unwrap().child("rPr").is_none());
        let properties = paragraphs[1].child("r").unwrap().child("rPr").unwrap();
        assert_eq!(
            properties.child("rStyle").unwrap().attr("w:val"),
            Some("Strong")
        );
        assert!(properties.child("sz").is_none());
        assert!(properties.child("b").is_none());
        let pp = paragraphs[1].child("pPr").unwrap();
        assert!(pp.child("jc").is_none());
        assert!(pp.child("pageBreakBefore").is_none());
        assert_eq!(pp.child("spacing").unwrap().attr("w:before"), None);
        doc = formats::open(&output).unwrap();
        assert_eq!(
            ps(&doc)
                .iter()
                .map(|p| (p.style.clone(), p.format.clone(), p.page_break_before))
                .collect::<Vec<_>>(),
            formats_before
        );
    }
}

#[test]
fn patterned_paragraph_shading_repeats_on_print_continuations() {
    let temp = Temp::new();
    let lines = (0..32)
        .map(|line| format!("<w:t>Line {line:02}</w:t>"))
        .collect::<Vec<_>>()
        .join("<w:br/>");
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body>
        <w:p><w:pPr><w:shd w:val="pct25" w:fill="CCDDEE" w:themeFill="accent1" w:color="123456"/></w:pPr><w:r>{lines}</w:r></w:p>
        <w:sectPr><w:pgSz w:w="5200" w:h="4000"/><w:pgMar w:top="400" w:bottom="400" w:left="400" w:right="400"/></w:sectPr>
        </w:body></w:document>"#
    );
    let path = fixture(&temp, "paragraph-pattern.docx", STYLES, &xml);
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme><a:accent1><a:srgbClr val="CCDDEE"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#.to_vec());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages.len() > 1);
    for page in &pages {
        let base = page
            .draws
            .iter()
            .position(|draw| {
                matches!(
                    draw,
                    layout::Draw::Rect {
                        color: [204, 221, 238],
                        ..
                    }
                )
            })
            .unwrap();
        let pattern = page.draws.iter().position(|draw| matches!(
            draw, layout::Draw::Path { commands, fill: Some([18, 52, 86, 255]), stroke: None }
            if !commands.is_empty()
        )).unwrap();
        let glyph = page
            .draws
            .iter()
            .position(|draw| matches!(draw, layout::Draw::Glyph(_)))
            .unwrap();
        assert!(base < pattern && pattern < glyph);
    }
    assert_eq!(
        wxele::pdf::export(&pages, &mut engine, &temp.0.join("pattern.pdf")).unwrap(),
        0
    );
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    let format = &mut paragraphs[0].format;
    format.word_shading_pattern.as_mut().unwrap().1 = [48, 80, 112];
    format.word_shading_edited = true;
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let shading = saved
        .child("body")
        .unwrap()
        .child("p")
        .unwrap()
        .child("pPr")
        .unwrap()
        .child("shd")
        .unwrap();
    assert_eq!(shading.attr("w:themeFill"), Some("accent1"));
    assert_eq!(shading.attr("w:color"), Some("305070"));
    assert_eq!(shading.attr("w:val"), Some("pct25"));
}

#[test]
fn editing_inherited_properties_writes_explicit_overrides_without_changing_styles() {
    let temp = Temp::new();
    let path = fixture(&temp, "override.docx", STYLES, DOCUMENT);
    let mut doc = formats::open(&path).unwrap();
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[1].style.bold = false;
    p[1].style.italic = true;
    p[1].style.size = 22.;
    p[1].style.font = "Liberation Serif".into();
    p[1].style.color = [0, 0, 0];
    p[1].format = ParagraphFormat {
        outline_level: None,
        word_right_to_left: false,
        suppress_line_numbers: false,
        table_header: None,
        table_cant_split: None,
        indent: Default::default(),
        pagination: Default::default(),
        alignment: ParagraphAlignment::Left,
        before: 0.,
        after: Some(0.),
        line: Some(ParagraphLineSpacing::Exact(24.)),
        drawing_spacing: Default::default(),
        drawing_tab_interval: None,
        drawing_bullet: None,
        drawing_list_level: 0,
        tabs: Vec::new(),
        paragraph_style_id: Some("Child".into()),
        contextual_spacing: false,
        ignore_document_grid: false,
        word_wrap: None,
        kinsoku: None,
        word_shading: None,
        word_shading_pattern: None,
        word_shading_pattern_kind: None,
        word_shading_edited: false,
        word_borders: None,
        word_borders_edited: false,
        word_bar_edited: false,
        word_border_line_override: None,
        word_border_measure_overrides: [None; 2],
        word_border_color_override: None,
        before_lines: None,
        after_lines: None,
        before_auto: false,
        after_auto: false,
    };
    p[1].page_break_before = false;
    let expected = ps(&doc)[1].clone();
    for i in 0..3 {
        let output = temp.0.join(format!("override-{i}.docx"));
        formats::save(&mut doc, &output).unwrap();
        let package = Package::read(&output).unwrap();
        assert_eq!(package.parts[STYLE_PART], STYLES.as_bytes());
        let root = package.get("word/document.xml").unwrap();
        let paragraph = root
            .child("body")
            .unwrap()
            .elements()
            .filter(|p| p.local() == "p")
            .nth(1)
            .unwrap();
        assert_eq!(
            paragraph
                .child("r")
                .unwrap()
                .child("rPr")
                .unwrap()
                .child("b")
                .unwrap()
                .attr("w:val"),
            Some("0")
        );
        assert!(
            paragraph
                .child("pPr")
                .unwrap()
                .elements()
                .any(|e| e.namespace_uri() == Some("urn:foreign"))
        );
        doc = formats::open(&output).unwrap();
        assert_eq!(ps(&doc)[1], expected);
        assert_eq!(
            layout::pages(&doc, &mut TextEngine::default())
                .unwrap()
                .len(),
            1
        );
    }
}

#[test]
fn used_cycles_are_rejected_but_missing_or_wrong_kind_parents_are_ignored() {
    let temp = Temp::new();
    let cyclic = STYLES.replace(
        "<sty:basedOn sty:val=\"Normal\"/>",
        "<sty:basedOn sty:val=\"Child\"/>",
    );
    let path = fixture(&temp, "cycle.docx", &cyclic, DOCUMENT);
    assert!(formats::open(&path).unwrap_err().contains("循環"));
    let path = fixture(
        &temp,
        "unused-cycle.docx",
        &cyclic,
        &format!(
            "<w:document xmlns:w=\"{W}\"><w:body><w:p><w:r><w:t>A</w:t></w:r></w:p></w:body></w:document>"
        ),
    );
    assert!(formats::open(&path).unwrap().text().contains('A'));
}

#[test]
fn changing_font_preserves_unedited_run_properties_and_ignores_empty_leading_runs() {
    let temp = Temp::new();
    let document = format!(
        r#"<w:document xmlns:w="{W}" xmlns:f="urn:foreign"><w:body><w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:rPr><w:sz w:val="4"/></w:rPr><w:t/></w:r><w:r><w:rPr><w:rStyle w:val="Strong"/><w:i w:val="0"/></w:rPr><w:t>A</w:t></w:r><w:r><w:rPr><w:i/><w:color w:val="00AA00"/><f:keep/></w:rPr><w:t>B</w:t></w:r></w:p></w:body></w:document>"#
    );
    let path = fixture(&temp, "mixed.docx", STYLES, &document);
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(ps(&doc)[0].style.size, 20.);
    assert_eq!(ps(&doc)[0].style.color, [0xCC, 0x33, 0x44]);
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].style.font = "Liberation Serif".into();
    let output = temp.0.join("mixed-edited.docx");
    formats::save(&mut doc, &output).unwrap();
    let package = Package::read(&output).unwrap();
    assert_eq!(package.parts[STYLE_PART], STYLES.as_bytes());
    let root = package.get("word/document.xml").unwrap();
    let runs = root
        .child("body")
        .unwrap()
        .child("p")
        .unwrap()
        .elements()
        .filter(|e| e.local() == "r")
        .collect::<Vec<_>>();
    assert_eq!(
        runs[0]
            .child("rPr")
            .unwrap()
            .child("sz")
            .unwrap()
            .attr("w:val"),
        Some("4")
    );
    let props = runs[2].child("rPr").unwrap();
    assert!(props.child("i").is_some());
    assert_eq!(props.child("color").unwrap().attr("w:val"), Some("00AA00"));
    assert!(props.child("b").is_none());
    assert!(props.child("sz").is_none());
    assert!(
        props
            .elements()
            .any(|e| e.namespace_uri() == Some("urn:foreign"))
    );
    assert_eq!(runs[2].child("t").unwrap().text(), "B");
    assert_eq!(formats::open(&output).unwrap().text(), "AB");
}

#[test]
fn embedded_textbox_paragraphs_do_not_displace_body_edits_or_lose_their_styles() {
    let temp = Temp::new();
    let xml = format!(
        r#"<w:document xmlns:w="{W}" xmlns:v="urn:schemas-microsoft-com:vml"><w:body><w:p><w:r><w:t>OUT</w:t><w:pict><v:shape id="box"><v:textbox><w:txbxContent><w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>INNER</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r></w:p><w:p><w:r><w:t>TAIL</w:t></w:r></w:p></w:body></w:document>"#
    );
    let path = fixture(&temp, "textbox.docx", STYLES, &xml);
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(doc.text(), "OUT\nTAIL");
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    doc.set_text("OUT\nEDIT");
    let output = temp.0.join("textbox-edited.docx");
    formats::save(&mut doc, &output).unwrap();
    let package = Package::read(&output).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let mut boxes = vec![];
    root.all("txbxContent", &mut boxes);
    let inner = boxes[0].child("p").unwrap();
    assert_eq!(
        inner
            .child("pPr")
            .unwrap()
            .child("pStyle")
            .unwrap()
            .attr("w:val"),
        Some("Child")
    );
    assert_eq!(
        inner.child("r").unwrap().child("t").unwrap().text(),
        "INNER"
    );
    assert_eq!(formats::open(&output).unwrap().text(), "OUT\nEDIT");
    let mut doc = formats::open(&output).unwrap();
    doc.set_text("OUT\nEDIT\nNEW");
    let invalid = temp.0.join("textbox-structure.docx");
    assert!(formats::save(&mut doc, &invalid).is_err());
    assert!(!invalid.exists());
}
