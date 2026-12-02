use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    layout::{self, Draw, Glyph, TextEngine},
    model::*,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "wxele-word-rich-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        for entry in std::fs::read_dir(&self.0).unwrap().flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}
#[test]
fn character_style_inheritance_is_resolved_for_each_run() {
    let temp = Temp::new();
    let _ = fixture(
        &temp,
        r#"<w:p><w:r><w:t>A</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Child"/></w:rPr><w:t>B</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Child"/><w:b w:val="0"/><w:color w:val="112233"/></w:rPr><w:t>C</w:t></w:r></w:p>"#,
    );
    let path = temp.0.join("source.docx");
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/styles.xml".into(), format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Base"><w:rPr><w:b/><w:color w:val="CC2244"/></w:rPr></w:style><w:style w:type="character" w:styleId="Child"><w:basedOn w:val="Base"/><w:rPr><w:sz w:val="40"/></w:rPr></w:style></w:styles>"#).into_bytes());
    package.parts.insert("word/_rels/document.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="styles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.to_vec());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let g = glyphs(&pages);
    let a = g.iter().find(|g| g.unicode == "A").unwrap();
    let b = g.iter().find(|g| g.unicode == "B").unwrap();
    let c = g.iter().find(|g| g.unicode == "C").unwrap();
    assert_eq!((a.size, b.size, c.size), (11., 20., 20.));
    assert!(b.weight.0 >= 600);
    assert!(c.weight.0 < 600);
    assert_eq!(b.color, [204, 34, 68]);
    assert_eq!(c.color, [17, 34, 51]);
}

#[test]
fn hidden_body_runs_obey_the_docx_print_setting() {
    let temp = Temp::new();
    let _ = fixture(
        &temp,
        r#"<w:p><w:r><w:t>A</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>非表示</w:t></w:r><w:r><w:rPr><w:vanish w:val="0"/></w:rPr><w:t>B</w:t></w:r></w:p>"#,
    );
    let source = temp.0.join("source.docx");
    let output = temp.0.join("copy.docx");
    let mut package = Package::read(&source).unwrap();
    let printed = |doc: &Document| -> String {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        glyphs(&pages)
            .into_iter()
            .map(|glyph| glyph.unicode.as_str())
            .collect()
    };
    let mut doc = formats::open(&source).unwrap();
    assert!(matches!(&doc.content, Content::Text(paragraphs) if paragraphs[0].text == "A非表示B"));
    assert_eq!(printed(&doc), "AB");
    formats::save(&mut doc, &output).unwrap();
    assert_eq!(printed(&formats::open(&output).unwrap()), "AB");
    package.parts.insert(
        "word/settings.xml".into(),
        format!(r#"<w:settings xmlns:w="{W}"><w:printHiddenText/></w:settings>"#).into_bytes(),
    );
    package.parts.insert("word/_rels/document.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="settings" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/></Relationships>"#.to_vec());
    package.write(&source).unwrap();
    assert_eq!(printed(&formats::open(&source).unwrap()), "A非表示B");
}

#[test]
fn exact_line_spacing_clips_large_rich_glyphs() {
    let temp = Temp::new();
    let p = paragraph(r#"<w:pPr><w:spacing w:line="200" w:lineRule="exact" w:after="0"/></w:pPr>"#);
    let doc = fixture(&temp, &p.repeat(3));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let clips: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|d| {
            if let Draw::Clip { h, .. } = d {
                Some(*h)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(clips, vec![10.; 3]);
    assert_eq!(
        glyphs(&pages)
            .iter()
            .filter(|g| g.unicode == "B" && g.size == 24.)
            .count(),
        3
    );
    let (w, h, pixels) = engine.raster(&pages[0], 1.5);
    assert_eq!(pixels.len(), (w * h * 4) as usize);
}
fn paragraph(properties: &str) -> String {
    format!(
        r#"<w:p>{properties}<w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t xml:space="preserve">A日本 </w:t></w:r><w:hyperlink><w:r><w:rPr><w:b/><w:i/><w:sz w:val="48"/><w:color w:val="CC2244"/><w:u w:val="double"/></w:rPr><w:t xml:space="preserve">B🦀é </w:t></w:r></w:hyperlink><w:r><w:rPr><w:sz w:val="24"/><w:color w:val="2255AA"/><w:strike/></w:rPr><w:t>C끝</w:t></w:r></w:p>"#
    )
}
fn fixture(temp: &Temp, body: &str) -> Document {
    let path = temp.0.join("source.docx");
    formats::save(&mut Document::new(Kind::Document), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), format!(r#"<w:document xmlns:w="{W}"><w:body>{body}<w:sectPr><w:pgSz w:w="7000" w:h="7000"/><w:pgMar w:left="720" w:right="720" w:top="720" w:bottom="720"/></w:sectPr></w:body></w:document>"#).into_bytes());
    package.write(&path).unwrap();
    formats::open(&path).unwrap()
}
fn glyphs(pages: &[layout::Page]) -> Vec<&Glyph> {
    pages
        .iter()
        .flat_map(|p| &p.draws)
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g)
            } else {
                None
            }
        })
        .collect()
}
#[test]
fn mixed_runs_render_sizes_weights_colors_and_local_decorations() {
    let temp = Temp::new();
    let doc = fixture(&temp, &paragraph(""));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let glyphs = glyphs(&pages);
    assert_eq!(
        glyphs
            .iter()
            .map(|g| g.unicode.as_str())
            .collect::<String>(),
        "A日本 B🦀é C끝"
    );
    let a = glyphs.iter().find(|g| g.unicode == "A").unwrap();
    let b = glyphs.iter().find(|g| g.unicode == "B").unwrap();
    let c = glyphs.iter().find(|g| g.unicode == "C").unwrap();
    assert_eq!((a.size, b.size, c.size), (12., 24., 12.));
    assert!(b.weight.0 >= 600);
    assert_eq!(b.color, [204, 34, 68]);
    assert_eq!(c.color, [34, 85, 170]);
    let lines: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|d| {
            if let Draw::Line { x, x2, color, .. } = d {
                Some((*x, *x2, *color))
            } else {
                None
            }
        })
        .collect();
    let underlines: Vec<_> = lines
        .iter()
        .filter(|(_, _, color)| *color == b.color)
        .collect();
    // CJK/emoji fallback must not introduce discontinuities in this run's lines.
    assert_eq!(underlines.len(), 2);
    for (x, x2, _) in &underlines {
        assert_eq!(
            underlines
                .iter()
                .filter(|(a, b, _)| a == x && b == x2)
                .count(),
            2
        );
    }
    assert!(lines.iter().any(|(_, _, color)| *color == c.color));
    for (x, _, color) in &lines {
        if *color == b.color {
            assert!(*x >= b.x - 2.);
        }
    }
    let pdf = temp.0.join("rich.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    if let Some(out) = std::env::var_os("WXELE_WORD_RICH_QA_DIR") {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::copy(&pdf, out.join("rich.pdf")).unwrap();
        std::fs::copy(temp.0.join("source.docx"), out.join("rich.docx")).unwrap();
        let (w, h, pixels) = engine.raster(&pages[0], 4.);
        image::save_buffer(
            out.join("rich-engine.png"),
            &pixels,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}
#[test]
fn pending_paragraph_changes_keep_other_character_properties_after_save() {
    let temp = Temp::new();
    let mut doc = fixture(&temp, &paragraph(""));
    let Content::Text(ps) = &mut doc.content else {
        panic!()
    };
    ps[0].style.size = 18.;
    ps[0].style.font = "Arial".into();
    let mut engine = TextEngine::default();
    let before = layout::pages(&doc, &mut engine).unwrap();
    let g = glyphs(&before);
    assert!(g.iter().all(|g| g.size == 18.));
    assert_eq!(
        g.iter().find(|g| g.unicode == "B").unwrap().color,
        [204, 34, 68]
    );
    let path = temp.0.join("edited.docx");
    formats::save(&mut doc, &path).unwrap();
    let after = layout::pages(&formats::open(&path).unwrap(), &mut engine).unwrap();
    assert_eq!(
        engine.raster(&before[0], 1.5).2,
        engine.raster(&after[0], 1.5).2
    );
}
#[test]
fn rich_runs_survive_indent_reflow_pagination_and_table_cells() {
    let temp = Temp::new();
    let p = paragraph(r#"<w:pPr><w:ind w:firstLine="900"/><w:spacing w:after="0"/></w:pPr>"#);
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="3500" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="3500"/></w:tblGrid><w:tr><w:tc>{p}</w:tc></w:tr></w:tbl>"#
    );
    let doc = fixture(&temp, &format!("{}{}{}", p.repeat(12), table, p));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(pages.len() > 1);
    let g = glyphs(&pages);
    assert_eq!(g.iter().filter(|g| g.unicode == "B").count(), 14);
    assert!(
        g.iter()
            .filter(|g| g.unicode == "B")
            .all(|g| g.size == 24. && g.color == [204, 34, 68])
    );
    assert_eq!(
        g.iter().map(|g| g.unicode.as_str()).collect::<String>(),
        "A日本 B🦀é C끝".repeat(14)
    );
}
