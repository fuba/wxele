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
            "wxele-word-tables-{}-{}",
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
const XML: &str = r#"<a:document xmlns:a="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:f="urn:foreign"><a:body><a:p><a:r><a:t>A</a:t></a:r></a:p><a:tbl f:keep="table"><a:tblPr><a:tblW a:type="dxa" a:w="2880"/><a:tblLayout a:type="fixed"/><a:tblBorders><a:top a:val="single" a:sz="8" a:color="223344"/><a:left a:val="single" a:sz="8" a:color="223344"/><a:bottom a:val="single" a:sz="8" a:color="223344"/><a:right a:val="single" a:sz="8" a:color="223344"/><a:insideH a:val="single" a:sz="8" a:color="223344"/><a:insideV a:val="single" a:sz="8" a:color="223344"/></a:tblBorders><a:tblCellMar><a:top a:w="80" a:type="dxa"/><a:bottom a:w="80" a:type="dxa"/></a:tblCellMar></a:tblPr><a:tblGrid><a:gridCol a:w="1440"/><a:gridCol a:w="1440"/></a:tblGrid><a:tr><a:trPr><a:trHeight a:val="720" a:hRule="exact"/></a:trPr><a:tc><a:tcPr><a:shd a:fill="DDEEFF"/><f:cell/></a:tcPr><a:p><a:r><a:t>L0 日本語 🦀</a:t></a:r></a:p></a:tc><a:tc><a:tcPr><a:vAlign a:val="bottom"/></a:tcPr><a:p><a:r><a:t>R0</a:t></a:r></a:p></a:tc></a:tr><a:tr><a:trPr><a:trHeight a:val="960" a:hRule="atLeast"/></a:trPr><a:tc><a:tcPr><a:gridSpan a:val="2"/><a:vAlign a:val="center"/></a:tcPr><a:p><a:r><a:t>S1 Tiếng Việt</a:t></a:r></a:p></a:tc></a:tr></a:tbl><a:p><a:r><a:t>Z</a:t></a:r></a:p></a:body></a:document>"#;
fn fixture(temp: &Temp) -> Document {
    let path = temp.0.join("table.docx");
    let mut doc = Document::new(Kind::Document);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package
        .parts
        .insert("word/document.xml".into(), XML.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    doc.print.custom_paper = Some([240., 180.]);
    doc.print.margin = 20.;
    doc.print.margins = None;
    if let Content::Text(p) = &mut doc.content {
        for p in p {
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
    }
    doc
}
fn glyph(pages: &[layout::Page], text: &str) -> (usize, f32, f32) {
    pages
        .iter()
        .enumerate()
        .find_map(|(i, p)| {
            p.draws.iter().find_map(|d| {
                if let Draw::Glyph(g) = d {
                    if g.unicode == text {
                        Some((i, g.x, g.y))
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
        })
        .unwrap()
}
fn header_fixture(temp: &Temp, flags: &[bool], height: f32, intro: &str) -> Document {
    let mut doc = fixture(temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let mut xml = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{intro}</w:t></w:r></w:p><w:tbl><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid>"#
    );
    for (i, header) in flags.iter().enumerate() {
        xml.push_str(&format!(r#"<w:tr><w:trPr><w:trHeight w:val="400" w:hRule="exact"/><w:tblHeader w:val="{}"/></w:trPr><w:tc><w:p><w:r><w:t>{}{i}</w:t></w:r></w:p></w:tc></w:tr>"#,u8::from(*header),if *header{"H"}else{"D"}));
    }
    xml.push_str("</w:tbl><w:p><w:r><w:t>Z</w:t></w:r></w:p></w:body></w:document>");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("headers.docx");
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    doc.print.custom_paper = Some([240., height]);
    doc.print.margin = 20.;
    doc.print.margins = None;
    if let Content::Text(p) = &mut doc.content {
        for p in p {
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
    }
    doc
}
fn page_text(page: &layout::Page) -> String {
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
}
fn count_elements(root: &formats::Element, name: &str) -> usize {
    usize::from(root.local() == name)
        + root
            .elements()
            .map(|c| count_elements(c, name))
            .sum::<usize>()
}
#[test]
fn rotated_autofit_cell_reserves_width_for_two_paragraphs() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(r#"<a:tblW a:type="dxa" a:w="2880"/><a:tblLayout a:type="fixed"/>"#, "")
        .replacen("</a:tcPr>", r#"<a:textDirection a:val="btLr"/></a:tcPr>"#, 1)
        .replace("L0 日本語 🦀</a:t></a:r></a:p>", r#"甲</a:t></a:r></a:p><a:p><a:pPr><a:spacing a:before="320"/></a:pPr><a:r><a:t>乙</a:t></a:r></a:p>"#);
    let path = temp.0.join("rotated-autofit.docx");
    let measure = |package: &mut Package, xml: &str| {
        package
            .parts
            .insert("word/document.xml".into(), xml.as_bytes().to_vec());
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == text => Some(g),
                    _ => None,
                })
                .unwrap()
        };
        let (first, second) = (glyph("甲"), glyph("乙"));
        assert_eq!(first.rotation, 270.);
        let width = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Clip { x, y, w, h }
                    if *x <= first.x && second.x < x + w && *y <= first.y && first.y <= y + h =>
                {
                    Some(*w)
                }
                _ => None,
            })
            .min_by(f32::total_cmp)
            .unwrap();
        (width, second.x - first.x)
    };
    let (width, distance) = measure(&mut package, &xml);
    assert!(distance > 16. && width < 55.);
    let contextual = xml.replace(
        r#"<a:spacing a:before="320"/>"#,
        r#"<a:spacing a:before="320"/><a:contextualSpacing/>"#,
    );
    let (narrow, closer) = measure(&mut package, &contextual);
    assert!(narrow <= width);
    assert!((distance - closer - 16.).abs() < 0.01);
    let fixed = contextual.replace(
        r#"<a:spacing a:before="320"/>"#,
        r#"<a:spacing a:before="320" a:line="480" a:lineRule="exact"/>"#,
    );
    let (fixed_width, _) = measure(&mut package, &fixed);
    assert!(fixed_width > narrow);
}

#[test]
fn rotated_cell_auto_height_accommodates_long_text_in_one_vertical_line() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace("2880", "1440")
        .replace("w:w=\"1440\"", "w:w=\"720\"")
        .replace("a:w=\"1440\"", "a:w=\"720\"")
        .replace("<a:trHeight a:val=\"720\" a:hRule=\"exact\"/>", "")
        .replacen("</a:tcPr>", "<a:textDirection a:val=\"btLr\"/></a:tcPr>", 1)
        .replace("L0 日本語 🦀", "LMMMMMMMMMMMMMMMMMMMMQ");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("rotated-auto-height.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph = |text| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (first, last) = (glyph("L"), glyph("Q"));
    assert_eq!(first.rotation, 270.);
    assert!((first.x - last.x).abs() < 0.01);
    assert!(first.y - last.y > 100.);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Clip { y, h, .. } if *h > 100. && *y <= last.y && first.y <= y + h
    )));
}

#[test]
fn horizontal_cell_fit_text_compresses_only_the_first_paragraph() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replacen("</a:tcPr>", "<a:tcFitText/></a:tcPr>", 1)
        .replacen("a:val=\"720\" a:hRule=\"exact\"", "a:val=\"1800\" a:hRule=\"exact\"", 1)
        .replace("<a:t>L0 日本語 🦀</a:t></a:r></a:p>",
            "<a:t>始あいうえおかきくけこ終</a:t><a:br/><a:t>短行</a:t></a:r></a:p><a:p><a:r><a:t>次さしすせそたちつてと末</a:t></a:r></a:p>");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("cell-fit-text.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for _ in 0..2 {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let info = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        let (first, last) = (info("始"), info("終"));
        assert!((first.y - last.y).abs() < 0.05);
        assert!(last.x - first.x < 72.);
        assert!((0. ..1.).contains(&first.affine.unwrap()[0]));
        let (short_start, short_end) = (info("短"), info("行"));
        assert!(short_start.affine.is_none() && short_end.affine.is_none());
        assert!((50. ..72.).contains(&(short_end.x - short_start.x)));
        assert_eq!(first.size, info("次").size);
        assert!(info("次").affine.is_none());
        assert!(info("末").y > info("次").y);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }
}

#[test]
fn vertical_cell_fit_text_compresses_upright_cjk_and_rotated_latin() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replacen(
            "</a:tcPr>",
            "<a:textDirection a:val=\"tbRl\"/><a:tcFitText/></a:tcPr>",
            1,
        )
        .replace(
            "<a:t>L0 日本語 🦀</a:t>",
            "<a:t>L始あいうえおかきくけこ終</a:t>",
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("vertical-fit.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph = |text| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (latin, first, last) = (glyph("L"), glyph("始"), glyph("終"));
    let [a, b, c, d] = latin.affine.unwrap();
    assert_eq!(latin.rotation, 90.);
    assert!(a.abs() < 0.001 && d.abs() < 0.001 && (c + 1.).abs() < 0.001);
    assert!((0. ..1.).contains(&b));
    assert_eq!(first.rotation, 0.);
    assert_eq!(first.affine, Some([1., 0., 0., b]));
    assert!((first.x - last.x).abs() < 0.1);
    assert!(last.y > first.y && last.y - latin.y < 40.);
}

#[test]
fn rotated_cell_text_flows_in_the_requested_direction() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    for (direction, angle) in [
        ("btLr", 270.),
        ("tbLrV", 90.),
        ("tbRlV", 90.),
        ("lrV", 90.),
        ("rlV", 90.),
        ("tbRl", 90.),
        ("rl", 90.),
    ] {
        let xml = XML
            .replacen("</a:tcPr>", &format!("<a:textDirection a:val=\"{direction}\"/><a:tcMar><a:left a:type=\"dxa\" a:w=\"200\"/><a:right a:type=\"dxa\" a:w=\"240\"/></a:tcMar></a:tcPr>"), 1)
            .replace(
                "<a:t>L0 日本語 🦀</a:t></a:r></a:p>",
                "<a:t>L0日🦀</a:t></a:r></a:p><a:p><a:r><a:ruby><a:rt><a:r><a:t>や</a:t></a:r></a:rt><a:rubyBase><a:r><a:t>山</a:t></a:r></a:rubyBase></a:ruby></a:r></a:p>",
            );
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        let path = temp.0.join("bottom-to-top.docx");
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let output = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph = |text| {
            output[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(glyph("L").rotation.rem_euclid(360.), angle);
        assert_eq!(glyph("L").y > glyph("0").y, angle == 270.);
        assert_eq!(
            glyph("L").x < glyph("山").x,
            !matches!(direction, "tbRl" | "rl"),
            "{direction}"
        );
        assert_eq!(glyph("R").rotation, 0.);
        assert_eq!(glyph("や").x > glyph("山").x, angle == 90., "{direction}");
        assert_eq!(
            glyph("日").rotation.rem_euclid(360.),
            if matches!(direction, "tbRl" | "rl") {
                0.
            } else {
                angle
            }
        );
        assert_eq!(glyph("🦀").rotation, glyph("日").rotation);
        let draws = &output[0].draws;
        let cell_start = draws.iter().position(|draw| matches!(
        draw, Draw::Clip { w, h, .. } if (*w - 72.).abs() < 0.01 && (*h - 40.).abs() < 0.01
    )).unwrap();
        let Draw::Clip { x, y, .. } = draws[cell_start] else {
            unreachable!()
        };
        assert!(matches!(
            draws[cell_start + 1],
            Draw::Clip { x: inner_x, y: inner_y, w, h }
                if (inner_x - x - 10.).abs() < 0.01 && (inner_y - y - 4.).abs() < 0.01
                    && (w - 50.).abs() < 0.01 && (h - 32.).abs() < 0.01
        ));
    }
}

#[test]
fn vertical_cell_places_upright_ruby_to_the_right_of_its_base() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replacen("</a:tcPr>", r#"<a:textDirection a:val="tbRl"/></a:tcPr>"#, 1)
        .replace(
            "<a:t>L0 日本語 🦀</a:t>",
            "<a:ruby><a:rt><a:r><a:t>やま〱</a:t></a:r></a:rt><a:rubyBase><a:r><a:t>山〻</a:t></a:r></a:rubyBase></a:ruby>",
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("vertical-ruby.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph = |text| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (base, first, second) = (glyph("山"), glyph("や"), glyph("ま"));
    assert_eq!([base.rotation, first.rotation, second.rotation], [0.; 3]);
    assert_eq!(glyph("〻").rotation, 0.);
    assert_eq!(glyph("〱").rotation, 0.);
    assert!(first.x > base.x && second.x > base.x);
    assert!(first.y < second.y);
}

#[test]
fn vertical_cell_uses_an_available_vertical_bracket_and_keeps_source_text() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replacen(
            "</a:tcPr>",
            r#"<a:textDirection a:val="tbRl"/></a:tcPr>"#,
            1,
        )
        .replace("L0 日本語 🦀", "【日】");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("vertical-brackets.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    for (source, form) in [("【", '︻'), ("】", '︼')] {
        let glyph = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == source => Some(glyph),
                _ => None,
            })
            .unwrap();
        let lookup = |font| {
            engine
                .fonts
                .db()
                .with_face_data(font, |data, index| {
                    ttf_parser::Face::parse(data, index).ok()?.glyph_index(form)
                })
                .flatten()
        };
        let vertical_id = lookup(glyph.font);
        if vertical_id.is_some() || glyph.rotation == 0. {
            assert_ne!(glyph.id, 0);
            assert_eq!(glyph.rotation, 0.);
        } else {
            assert!(
                !engine
                    .fonts
                    .db()
                    .faces()
                    .any(|face| lookup(face.id).is_some())
            );
            assert_eq!(glyph.rotation, 90.);
        }
    }
}

#[test]
fn vertical_cell_keeps_small_kana_upright_and_turns_the_long_vowel_mark() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let mut engine = TextEngine::default();
    let mut render = |direction| {
        let xml = XML
            .replacen("</a:tcPr>", direction, 1)
            .replace("L0 日本語 🦀", "ャーｶﾞｰ");
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        let path = temp.0.join("kana.docx");
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        layout::pages(&doc, &mut engine).unwrap().remove(0).draws
    };
    let horizontal = render("</a:tcPr>");
    let vertical = render(r#"<a:textDirection a:val="tbRl"/></a:tcPr>"#);
    let glyph = |draws: &[Draw], text| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(glyph(&vertical, "ャ").rotation, 0.);
    assert_eq!(glyph(&vertical, "ｶﾞ").rotation, 0.);
    for mark in ["ー", "ｰ"] {
        let before = glyph(&horizontal, mark);
        let after = glyph(&vertical, mark);
        assert_eq!(after.font, before.font);
        assert_eq!(after.rotation, if after.id == before.id { 90. } else { 0. });
    }
}

#[test]
fn columns_split_width_and_expand_other_rows_horizontal_spans_without_copying_text() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML.replacen("</a:tcPr>", "<a:textDirection a:val=\"tbRl\"/></a:tcPr>", 1);
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    assert_eq!(
        formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Right).unwrap(),
        2
    );
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    assert_eq!(p.len(), 6);
    assert!(p[2].text.is_empty());
    p[2].text = "追加 中文 🦀".into();
    let mut recovered: Document =
        serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
    recovered.package = doc.package.clone();
    assert!(layout::pages(&recovered, &mut TextEngine::default()).is_ok());
    for i in 0..3 {
        let path = temp.0.join(format!("columns-{i}.docx"));
        formats::save(&mut recovered, &path).unwrap();
        recovered = formats::open(&path).unwrap();
        let root = Package::read(&path)
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        let table = root.child("body").unwrap().child("tbl").unwrap();
        let grid: Vec<_> = table
            .child("tblGrid")
            .unwrap()
            .elements()
            .filter(|c| c.local() == "gridCol")
            .map(|c| c.attr("w:w").unwrap().parse::<u32>().unwrap())
            .collect();
        assert_eq!(grid, [720, 720, 1440]);
        let rows: Vec<_> = table.elements().filter(|r| r.local() == "tr").collect();
        for cell in rows[0].elements().filter(|e| e.local() == "tc").take(2) {
            assert_eq!(
                cell.child("tcPr")
                    .unwrap()
                    .child("textDirection")
                    .unwrap()
                    .attr("w:val"),
                Some("tbRl")
            );
        }
        assert_eq!(
            rows[1]
                .child("tc")
                .unwrap()
                .child("tcPr")
                .unwrap()
                .child("gridSpan")
                .unwrap()
                .attr("w:val"),
            Some("3")
        );
        assert_eq!(recovered.text().matches("L0").count(), 1);
        assert!(recovered.text().contains("追加 中文 🦀"));
    }
}
#[test]
fn column_deletion_shrinks_merged_cells_and_deleting_a_full_span_removes_the_table() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    assert_eq!(
        formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Delete).unwrap(),
        1
    );
    assert!(!doc.text().contains("L0"));
    assert!(doc.text().contains("R0") && doc.text().contains("S1"));
    let path = temp.0.join("deleted-column.docx");
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let table = root.child("body").unwrap().child("tbl").unwrap();
    assert_eq!(
        table
            .child("tblGrid")
            .unwrap()
            .child("gridCol")
            .unwrap()
            .attr("w:w"),
        Some("2880")
    );
    let rows: Vec<_> = table.elements().filter(|r| r.local() == "tr").collect();
    assert!(
        rows[1]
            .child("tc")
            .unwrap()
            .child("tcPr")
            .unwrap()
            .child("gridSpan")
            .is_none()
    );
    assert_eq!(
        formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Delete).unwrap(),
        1
    );
    assert_eq!(doc.text(), "A\n\nZ");
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
    let mut doc = fixture(&temp);
    formats::edit_word_table_column(&mut doc, 3, WordTableColumnEdit::Delete).unwrap();
    assert_eq!(doc.text(), "A\n\nZ");
}
#[test]
fn left_column_insertion_preserves_headers_and_rejects_cross_cell_fields_atomically() {
    let temp = Temp::new();
    let mut doc = header_fixture(&temp, &[true, false, false], 140., "A");
    assert_eq!(
        formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Left).unwrap(),
        1
    );
    let Content::Text(p) = &doc.content else {
        panic!()
    };
    assert!(p[1].text.is_empty());
    assert_eq!(p[2].text, "H0");
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(
            "<a:p><a:r><a:t>L0",
            "<a:p><a:r><a:fldChar a:fldCharType=\"begin\"/></a:r><a:r><a:t>L0",
        )
        .replace(
            "<a:p><a:r><a:t>R0",
            "<a:p><a:r><a:fldChar a:fldCharType=\"end\"/></a:r><a:r><a:t>R0",
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let before = serde_json::to_value(&doc).unwrap();
    assert!(formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Delete).is_err());
    assert_eq!(serde_json::to_value(&doc).unwrap(), before);
}
#[test]
fn too_narrow_or_excessive_column_insertions_leave_the_document_unchanged() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    doc.print.custom_paper = Some([72., 180.]);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    package.parts.insert(
        "word/document.xml".into(),
        XML.replace(
            "<a:tblW a:type=\"dxa\" a:w=\"2880\"/>",
            "<a:tblW a:type=\"pct\" a:w=\"5000\"/>",
        )
        .into_bytes(),
    );
    doc.package = Some(package.into());
    let before = serde_json::to_value(&doc).unwrap();
    assert!(formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Left).is_err());
    assert_eq!(serde_json::to_value(&doc).unwrap(), before);
    let mut doc = Document::new(Kind::Document);
    formats::insert_word_table(&mut doc, 0, 1, 63).unwrap();
    let before = serde_json::to_value(&doc).unwrap();
    assert!(formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Right).is_err());
    assert_eq!(serde_json::to_value(&doc).unwrap(), before);
}
#[test]
fn added_rows_inherit_formatting_without_duplicating_text_bookmarks_or_revision_ids() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml=XML.replace("<a:p><a:r><a:t>L0 日本語 🦀</a:t></a:r></a:p>","<a:p><a:pPr><a:numPr><a:numId a:val=\"0\"/><a:ins a:id=\"9\" a:author=\"QA\"/></a:numPr></a:pPr><a:bookmarkStart a:id=\"7\" a:name=\"cell\"/><a:r><a:t>L0 日本語 🦀</a:t></a:r><a:bookmarkEnd a:id=\"7\"/></a:p>")
        .replace("<a:trPr><a:trHeight a:val=\"720\" a:hRule=\"exact\"/></a:trPr>","<a:trPr><a:divId a:val=\"17\"/><a:trHeight a:val=\"720\" a:hRule=\"exact\"/><f:row/></a:trPr>");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert("word/styles.xml".into(),br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Normal" w:default="1"><w:pPr><w:spacing w:before="240"/><w:jc w:val="center"/></w:pPr></w:style></w:styles>"#.to_vec());
    doc.package = Some(package.into());
    assert_eq!(
        formats::edit_word_table_row(&mut doc, 2, WordTableRowEdit::Below).unwrap(),
        3
    );
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    assert_eq!(p.len(), 7);
    assert!(p[3].text.is_empty() && p[4].text.is_empty());
    assert_eq!(p[3].format.before, 0.);
    assert_eq!(p[3].format.alignment, ParagraphAlignment::Left);
    p[3].text = "追加 日本語".into();
    p[4].text = "新行 🦀".into();
    assert_eq!(doc.text().matches("L0").count(), 1);
    let before = serde_json::to_value(&doc).unwrap();
    assert!(formats::edit_word_table_row(&mut doc, 0, WordTableRowEdit::Above).is_err());
    assert_eq!(serde_json::to_value(&doc).unwrap(), before);
    let mut recovered: Document = serde_json::from_value(before).unwrap();
    recovered.package = doc.package.clone();
    assert!(layout::pages(&recovered, &mut TextEngine::default()).is_ok());
    for i in 0..3 {
        let path = temp.0.join(format!("row-edit-{i}.docx"));
        formats::save(&mut recovered, &path).unwrap();
        recovered = formats::open(&path).unwrap();
        let package = Package::read(&path).unwrap();
        let root = package.get("word/document.xml").unwrap();
        assert_eq!(count_elements(&root, "bookmarkStart"), 1);
        assert_eq!(count_elements(&root, "divId"), 1);
        assert_eq!(count_elements(&root, "ins"), 1);
        assert_eq!(count_elements(&root, "row"), 1);
        let rows: Vec<_> = root
            .child("body")
            .unwrap()
            .child("tbl")
            .unwrap()
            .elements()
            .filter(|e| e.local() == "tr")
            .collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[1]
                .child("trPr")
                .unwrap()
                .child("trHeight")
                .unwrap()
                .attr("w:val"),
            Some("720")
        );
        assert_eq!(
            rows[1]
                .child("tc")
                .unwrap()
                .child("tcPr")
                .unwrap()
                .child("shd")
                .unwrap()
                .attr("w:fill"),
            Some("DDEEFF")
        );
        assert!(recovered.text().contains("追加 日本語"));
    }
}
#[test]
fn row_edits_keep_horizontal_spans_and_last_row_deletion_leaves_an_editable_paragraph() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let original = doc.text();
    assert_eq!(
        formats::edit_word_table_row(&mut doc, 3, WordTableRowEdit::Above).unwrap(),
        3
    );
    let path = temp.0.join("spanned-row.docx");
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let rows: Vec<_> = root
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .elements()
        .filter(|e| e.local() == "tr")
        .collect();
    assert_eq!(
        rows[1]
            .child("tc")
            .unwrap()
            .child("tcPr")
            .unwrap()
            .child("gridSpan")
            .unwrap()
            .attr("w:val"),
        Some("2")
    );
    assert_eq!(
        formats::edit_word_table_row(&mut doc, 3, WordTableRowEdit::Delete).unwrap(),
        3
    );
    assert_eq!(doc.text(), original);
    assert_eq!(
        formats::edit_word_table_row(&mut doc, 3, WordTableRowEdit::Delete).unwrap(),
        1
    );
    assert!(!doc.text().contains("S1"));
    assert_eq!(
        formats::edit_word_table_row(&mut doc, 2, WordTableRowEdit::Delete).unwrap(),
        1
    );
    assert!(!doc.text().contains("L0"));
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    assert_eq!(count_elements(&root, "tbl"), 0);
    let reopened = formats::open(&path).unwrap();
    assert_eq!(reopened.text(), "A\n\nZ");
}
#[test]
fn deleting_rows_with_cross_boundary_ranges_or_fields_is_atomic() {
    let temp = Temp::new();
    for (start, end) in [
        (
            "<a:bookmarkStart a:id=\"12\" a:name=\"cross\"/>",
            "<a:bookmarkEnd a:id=\"12\"/>",
        ),
        (
            "<a:r><a:fldChar a:fldCharType=\"begin\"/></a:r>",
            "<a:r><a:fldChar a:fldCharType=\"end\"/></a:r>",
        ),
    ] {
        let mut doc = fixture(&temp);
        let mut package = (**doc.package.as_ref().unwrap()).clone();
        let xml = XML
            .replace("<a:p><a:r><a:t>L0", &format!("<a:p>{start}<a:r><a:t>L0"))
            .replace("<a:p><a:r><a:t>Z", &format!("<a:p>{end}<a:r><a:t>Z"));
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        doc.package = Some(package.into());
        let before = serde_json::to_value(&doc).unwrap();
        assert!(formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Delete).is_err());
        assert_eq!(serde_json::to_value(&doc).unwrap(), before);
    }
}
#[test]
fn inserting_a_table_in_a_new_document_survives_recovery_editing_and_repeated_saves() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Document);
    doc.set_text("前文 日本語 🦀\n後文 Tiếng Việt");
    assert_eq!(formats::insert_word_table(&mut doc, 0, 2, 3).unwrap(), 1);
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    assert_eq!(p.len(), 8);
    assert!(p[0].text.starts_with("前文"));
    assert!(p[7].text.starts_with("後文"));
    for (p, value) in p[1..7].iter_mut().zip([
        "セル一 日本語",
        "中文 / 한국어",
        "Tiếng Việt 🦀",
        "2行目",
        "E",
        "F",
    ]) {
        p.text = value.into();
    }
    doc.set_text(&doc.text().replace("セル一", "編集済み"));
    let mut recovered: Document =
        serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
    assert!(recovered.package.is_none());
    assert!(recovered.word_document_xml.is_some());
    let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(page_text(&pages[0]).contains("編集済み"));
    for i in 0..3 {
        let path = temp.0.join(format!("created-{i}.docx"));
        formats::save(&mut recovered, &path).unwrap();
        assert!(recovered.word_document_xml.is_none());
        recovered = formats::open(&path).unwrap();
        assert!(recovered.text().contains("編集済み"));
        let package = Package::read(&path).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let table = root.child("body").unwrap().child("tbl").unwrap();
        assert_eq!(
            table
                .child("tblPr")
                .unwrap()
                .child("tblLayout")
                .unwrap()
                .attr("w:type"),
            Some("fixed")
        );
        assert_eq!(table.elements().filter(|e| e.local() == "tr").count(), 2);
        assert_eq!(
            layout::pages(&recovered, &mut TextEngine::default())
                .unwrap()
                .len(),
            1
        );
    }
}
#[test]
fn table_insertion_preserves_existing_tables_and_parts_and_rejects_invalid_edits_atomically() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    package
        .parts
        .insert("custom/preserved.xml".into(), b"<keep/>".to_vec());
    doc.package = Some(package.into());
    assert_eq!(formats::insert_word_table(&mut doc, 4, 1, 2).unwrap(), 5);
    let before = serde_json::to_value(&doc).unwrap();
    for (after, rows, columns) in [(1, 1, 1), (0, 0, 3), (0, 1, 64), (0, 1001, 1), (999, 1, 1)] {
        assert!(formats::insert_word_table(&mut doc, after, rows, columns).is_err());
        assert_eq!(serde_json::to_value(&doc).unwrap(), before);
    }
    let mut recovered: Document = serde_json::from_value(before).unwrap();
    recovered.package = doc.package.clone();
    assert!(layout::pages(&recovered, &mut TextEngine::default()).is_ok());
    let path = temp.0.join("second-table.docx");
    formats::save(&mut recovered, &path).unwrap();
    let package = Package::read(&path).unwrap();
    assert_eq!(package.parts["custom/preserved.xml"], b"<keep/>");
    let root = package.get("word/document.xml").unwrap();
    let tables: Vec<_> = root
        .child("body")
        .unwrap()
        .elements()
        .filter(|e| e.local() == "tbl")
        .collect();
    assert_eq!(tables.len(), 2);
    assert_eq!(tables[0].attr("f:keep"), Some("table"));
}
#[test]
fn styled_header_repeats_until_explicitly_disabled() {
    let temp = Temp::new();
    let mut doc = header_fixture(
        &temp,
        &[true, false, false, false, false, false, false, false],
        120.,
        "A",
    );
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = std::str::from_utf8(&package.parts["word/document.xml"])
        .unwrap()
        .replace(
            "<w:tbl>",
            r#"<w:tbl><w:tblPr><w:tblLook w:firstRow="1"/></w:tblPr>"#,
        )
        .replace(r#"<w:tblHeader w:val="1"/>"#, "");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert("word/styles.xml".into(), br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="table" w:default="1" w:styleId="Repeated"><w:tblStylePr w:type="firstRow"><w:trPr><w:tblHeader/><w:cantSplit/></w:trPr></w:tblStylePr></w:style></w:styles>"#.to_vec());
    doc.package = Some(package.into());
    let path = temp.0.join("styled-header.docx");
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!(pages.len() > 1);
    assert!(
        pages
            .iter()
            .all(|page| page_text(page).matches("H0").count() == 1)
    );
    let Content::Text(paragraphs) = &mut reopened.content else {
        panic!()
    };
    paragraphs[1].format.table_header = Some(false);
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(
        pages
            .iter()
            .map(page_text)
            .collect::<String>()
            .matches("H0")
            .count(),
        1
    );
}

#[test]
fn repeated_header_rows_reserve_space_and_remain_single_source_rows_after_saves() {
    let temp = Temp::new();
    let mut doc = header_fixture(
        &temp,
        &[true, true, false, false, false, false, false, false, false],
        140.,
        "A",
    );
    for i in 0..3 {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 3);
        for page in &pages {
            let text = page_text(page);
            assert_eq!(text.matches("H0").count(), 1);
            assert_eq!(text.matches("H1").count(), 1);
            assert!(text.contains('D'));
        }
        let all = pages.iter().map(page_text).collect::<String>();
        for i in 2..9 {
            assert_eq!(all.matches(&format!("D{i}")).count(), 1);
        }
        let path = temp.0.join(format!("header-saved-{i}.docx"));
        formats::save(&mut doc, &path).unwrap();
        let package = Package::read(&path).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let table = root.child("body").unwrap().child("tbl").unwrap();
        assert_eq!(table.elements().filter(|e| e.local() == "tr").count(), 9);
        doc = formats::open(&path).unwrap();
    }
}
#[test]
fn row_start_page_break_keeps_repeated_headers_on_its_target_page() {
    let temp = Temp::new();
    let mut doc = header_fixture(
        &temp,
        &[
            true, true, false, false, false, false, false, false, false, false,
        ],
        140.,
        "Intro",
    );
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[4].page_break_before = true;
    let path = temp.0.join("table-row-page-break.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!(pages.len() >= 3);
    let text: Vec<_> = pages.iter().map(page_text).collect();
    assert!(text[0].contains("H0") && text[0].contains("H1") && text[0].contains("D2"));
    assert!(text[1].starts_with("H0H1D3"), "{text:?}");
    assert!(text[2].starts_with("H0H1"), "{text:?}");
    for row in 2..10 {
        assert_eq!(
            text.iter()
                .map(|page| page.matches(&format!("D{row}")).count())
                .sum::<usize>(),
            1
        );
    }
}

#[test]
fn header_overrides_survive_recovery_and_save_without_creating_paragraph_properties() {
    let temp = Temp::new();
    let mut doc = header_fixture(
        &temp,
        &[false, false, false, false, false, false, false],
        140.,
        "A",
    );
    if let Content::Text(p) = &mut doc.content {
        p[1].format.table_header = Some(true);
    }
    let raw = serde_json::to_value(&doc).unwrap();
    let mut recovered: Document = serde_json::from_value(raw).unwrap();
    recovered.package = doc.package.clone();
    let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
    for page in pages.iter().filter(|p| page_text(p).contains('D')) {
        assert!(page_text(page).contains("D0"));
    }
    let source = temp.0.join("headers.docx");
    let mut package = Package::read(&source).unwrap();
    let mut xml = package.get("word/document.xml").unwrap();
    let properties = xml
        .child_mut("body")
        .unwrap()
        .child_mut("tbl")
        .unwrap()
        .child_mut("tr")
        .unwrap()
        .child_mut("trPr")
        .unwrap();
    properties.push(properties.new_child("jc").with("w:val", "left"));
    package.put("word/document.xml", &xml);
    package.write(&source).unwrap();
    let mut fresh = formats::open(&source).unwrap();
    if let Content::Text(p) = &mut fresh.content {
        p[1].format.table_header = Some(true);
    }
    let path = temp.0.join("toggle.docx");
    formats::save(&mut fresh, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let row = root
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .child("tr")
        .unwrap();
    assert_eq!(
        row.child("trPr")
            .unwrap()
            .child("tblHeader")
            .unwrap()
            .attr("w:val"),
        Some("1")
    );
    assert!(
        row.child("tc")
            .unwrap()
            .child("p")
            .unwrap()
            .child("pPr")
            .is_none()
    );
    let order: Vec<_> = row
        .child("trPr")
        .unwrap()
        .elements()
        .map(|e| e.local())
        .collect();
    assert_eq!(order, ["trHeight", "tblHeader", "jc"]);
    let mut fresh = formats::open(&path).unwrap();
    if let Content::Text(p) = &mut fresh.content {
        p[1].format.table_header = Some(false);
    }
    formats::save(&mut fresh, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let root = package.get("word/document.xml").unwrap();
    assert_eq!(
        root.child("body")
            .unwrap()
            .child("tbl")
            .unwrap()
            .child("tr")
            .unwrap()
            .child("trPr")
            .unwrap()
            .child("tblHeader")
            .unwrap()
            .attr("w:val"),
        Some("0")
    );
}
#[test]
fn headers_do_not_repeat_after_the_table_or_without_a_contiguous_prefix() {
    let temp = Temp::new();
    let doc = header_fixture(&temp, &[true, false, false, false], 140., "A");
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(page_text(&pages[1]), "Z");
    let doc = header_fixture(
        &temp,
        &[false, true, false, false, false, false, false, false, false],
        140.,
        "A",
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(
        pages
            .iter()
            .map(page_text)
            .collect::<String>()
            .matches("H1")
            .count(),
        1
    );
}
#[test]
fn header_prefix_stays_with_a_body_row_and_impossible_repetition_is_reported() {
    let temp = Temp::new();
    let doc = header_fixture(
        &temp,
        &[true, false, false, false, false],
        140.,
        "A\nA\nA\nA",
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(!page_text(&pages[0]).contains('H'));
    for page in pages.iter().skip(1) {
        let text = page_text(page);
        if text.contains('H') {
            assert!(text.contains('D'));
        }
    }
    let doc = header_fixture(&temp, &[true, true, false], 80., "A");
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
}
#[test]
fn cells_stay_in_columns_with_spans_padding_shading_borders_and_vertical_alignment() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let (_, lx, ly) = glyph(&pages, "L");
    let (_, rx, ry) = glyph(&pages, "R");
    let (_, sx, sy) = glyph(&pages, "S");
    assert!((lx - 25.4).abs() < 0.1);
    assert!((rx - 97.4).abs() < 0.1);
    assert!((sx - 25.4).abs() < 0.1);
    assert!(ry >= ly);
    assert!(sy > ly + 36.);
    assert!(glyph(&pages, "A").2 < ly);
    assert!(glyph(&pages, "Z").2 > sy);
    assert!(pages[0].draws.iter().any(|d|matches!(d,Draw::Rect{color:[221,238,255],w,h,..} if (*w-72.).abs()<0.1 && (*h-40.).abs()<0.1)));
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d,Draw::Line{width,color:[34,51,68],..} if *width==1.))
    );
}
#[test]
fn exact_row_height_includes_the_largest_bottom_cell_margin() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = doc.package.as_deref().unwrap().clone();
    let xml = XML.replace(
        r#"<a:vAlign a:val="bottom"/>"#,
        r#"<a:tcMar><a:bottom a:type="dxa" a:w="140"/></a:tcMar><a:vAlign a:val="bottom"/>"#,
    );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Rect { h, color: [221, 238, 255], .. } if (*h - 43.).abs() < 0.1
    )));
}

#[test]
fn table_text_styles_apply_to_paragraphs_and_runs_without_flattening_on_save() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(
            "<a:tblPr>",
            r#"<a:tblPr><a:tblStyle a:val="TextTable"/><a:tblLook a:firstRow="1"/>"#,
        )
        .replace(
            "<a:p><a:r><a:t>R0",
            r#"<a:p><a:pPr><a:cnfStyle a:firstRow="0"/></a:pPr><a:r><a:t>R0"#,
        )
        .replace(
            "<a:t>L0 日本語 🦀</a:t></a:r>",
            r#"<a:t>L</a:t></a:r><a:r><a:rPr><a:color a:val="FF0000"/></a:rPr><a:t>D</a:t></a:r>"#,
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert("word/styles.xml".into(), br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
      <w:style w:type="table" w:styleId="TextTable">
        <w:pPr><w:jc w:val="center"/><w:spacing w:line="360" w:lineRule="exact"/></w:pPr>
        <w:tblStylePr w:type="wholeTable"><w:rPr><w:b/><w:color w:val="008000"/></w:rPr></w:tblStylePr>
        <w:tblStylePr w:type="firstRow"><w:pPr><w:jc w:val="right"/></w:pPr><w:rPr><w:color w:val="800080"/></w:rPr></w:tblStylePr>
      </w:style></w:styles>"#.to_vec());
    let input = temp.0.join("table-text-style.docx");
    package.write(&input).unwrap();
    let mut doc = formats::open(&input).unwrap();
    let Content::Text(p) = &doc.content else {
        panic!()
    };
    assert_eq!(p[0].format.alignment, ParagraphAlignment::Left);
    assert_eq!(p[1].format.alignment, ParagraphAlignment::Right);
    assert_eq!(p[1].format.line, Some(ParagraphLineSpacing::Exact(18.)));
    assert!(p[1].style.bold);
    assert_eq!(p[1].style.color, [128, 0, 128]);
    assert_eq!(p[2].format.alignment, ParagraphAlignment::Center);
    assert_eq!(p[2].style.color, [0, 128, 0]);
    let text = doc.text().replace("R0", "R1");
    doc.set_text(&text);
    let output = temp.0.join("table-text-style-edited.docx");
    formats::save(&mut doc, &output).unwrap();
    let reopened = formats::open(&output).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    for (text, color) in [("L", [128, 0, 128]), ("D", [255, 0, 0]), ("R", [0, 128, 0])] {
        assert!(
            pages[0].draws.iter().any(
                |draw| matches!(draw, Draw::Glyph(g) if g.unicode == text && g.color == color)
            )
        );
    }
    let saved = Package::read(&output)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    assert_eq!(count_elements(&saved, "jc"), 0);
    assert_eq!(count_elements(&saved, "color"), 1);
}

#[test]
fn conditional_table_styles_apply_bands_edges_and_corners_in_order() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(
            "<a:tblPr>",
            r#"<a:tblPr><a:tblStyle a:val="Conditional"/><a:tblLook a:val="0480" a:firstRow="1"/>"#,
        )
        .replace(r#"<a:shd a:fill="DDEEFF"/>"#, "");
    package.parts.insert(
        "word/styles.xml".into(),
        br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
      <w:style w:type="table" w:styleId="Conditional">
        <w:tblStylePr w:type="band1Horz"><w:tcPr><w:shd w:fill="FFFF00"/></w:tcPr></w:tblStylePr>
        <w:tblStylePr w:type="firstCol"><w:tcPr><w:shd w:fill="0000FF"/></w:tcPr></w:tblStylePr>
        <w:tblStylePr w:type="firstRow"><w:tcPr><w:shd w:fill="00FF00"/></w:tcPr></w:tblStylePr>
        <w:tblStylePr w:type="nwCell"><w:tcPr><w:shd w:fill="FF0000"/></w:tcPr></w:tblStylePr>
      </w:style></w:styles>"#
            .to_vec(),
    );
    let row_override = xml.replace("0480", "0400").replace(
        r#"<a:trHeight a:val="960""#,
        r#"<a:cnfStyle a:val="100000000000"/><a:trHeight a:val="960""#,
    );
    let cell_override = row_override.replace(
        r#"<a:gridSpan a:val="2"/>"#,
        r#"<a:cnfStyle a:val="100000000000" a:firstRow="0" a:oddHBand="1"/><a:gridSpan a:val="2"/>"#,
    );
    for (name, xml, expected) in [
        (
            "edges",
            xml.clone(),
            [[255, 0, 0], [0, 255, 0], [0, 0, 255]],
        ),
        (
            "bands",
            xml.replace("0480", "0400"),
            [[0, 255, 0], [0, 255, 0], [255, 255, 0]],
        ),
        ("row-mask", row_override, [[0, 255, 0]; 3]),
        (
            "cell-flags",
            cell_override,
            [[0, 255, 0], [0, 255, 0], [255, 255, 0]],
        ),
    ] {
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        doc.package = Some(package.clone().into());
        let path = temp.0.join(format!("conditional-{name}.docx"));
        formats::save(&mut doc, &path).unwrap();
        let source = Package::read(&path)
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        let properties = source
            .child("body")
            .unwrap()
            .child("tbl")
            .unwrap()
            .child("tblPr")
            .unwrap();
        assert_eq!(
            properties.child("tblStyle").and_then(|s| s.attr("w:val")),
            Some("Conditional"),
            "{properties:?}"
        );
        let reopened = formats::open(&path).unwrap();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        let colors: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Rect { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(colors, expected);
    }
}

#[test]
fn table_styles_inherit_cell_appearance_with_direct_overrides() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(
            "<a:tblPr>",
            r#"<a:tblPr><a:tblStyle a:val="DerivedTable"/>"#,
        )
        .replace(r#"<a:left a:val="single" a:sz="8" a:color="223344"/>"#, "")
        .replace(r#"<a:right a:val="single" a:sz="8" a:color="223344"/>"#, "");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert("word/styles.xml".into(), br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:style w:type="table" w:styleId="BaseTable">
            <w:tblPr><w:tblBorders><w:start w:val="single" w:sz="16" w:color="FF0000"/></w:tblBorders><w:tblCellMar><w:start w:w="200" w:type="dxa"/></w:tblCellMar></w:tblPr>
        </w:style>
        <w:style w:type="table" w:styleId="DerivedTable">
            <w:basedOn w:val="BaseTable"/>
            <w:tblPr><w:tblBorders><w:end w:val="single" w:sz="24" w:color="0000FF"/></w:tblBorders></w:tblPr>
            <w:tblStylePr w:type="wholeTable"><w:tcPr><w:shd w:val="clear" w:fill="00FF00"/></w:tcPr></w:tblStylePr>
        </w:style>
    </w:styles>"#.to_vec());
    doc.package = Some(package.into());
    let path = temp.0.join("table-style.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "L").1 - 30.).abs() < 0.1);
    assert!((glyph(&pages, "R").1 - 102.).abs() < 0.1);
    let draws = &pages[0].draws;
    for (left, color) in [(20., [221, 238, 255]), (92., [0, 255, 0])] {
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::Rect { x, color: fill, w, .. }
            if (*x - left).abs() < 0.1 && *fill == color && (*w - 72.).abs() < 0.1))
        );
    }
    for (color, thickness) in [([255, 0, 0], 2.), ([0, 0, 255], 3.)] {
        assert!(
            draws
                .iter()
                .any(|draw| matches!(draw, Draw::Line { color: ink, width, .. }
            if *ink == color && (*width - thickness).abs() < 0.1))
        );
    }
}

#[test]
fn paragraph_shading_inside_cell_layers_over_cell_background() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[1].format.word_shading = Some([10, 20, 30]);
    paragraphs[1].format.word_shading_edited = true;
    let path = temp.0.join("cell-paragraph-shading.docx");
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let page = &pages[0];
    let background = page
        .draws
        .iter()
        .position(|draw| {
            matches!(
                draw,
                Draw::Rect {
                    color: [221, 238, 255],
                    ..
                }
            )
        })
        .unwrap();
    let shading = page
        .draws
        .iter()
        .position(|draw| {
            matches!(
                draw,
                Draw::Rect {
                    color: [10, 20, 30],
                    ..
                }
            )
        })
        .unwrap();
    let glyph = page
        .draws
        .iter()
        .position(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "L"))
        .unwrap();
    assert!(background < shading && shading < glyph);
}

#[test]
fn shading_patterns_keep_foreground_and_background_after_save() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(
            r#"<a:shd a:fill="DDEEFF"/>"#,
            r#"<a:shd a:val="pct25" a:fill="DDEEFF" a:color="FF0000"/>"#,
        )
        .replace(
            r#"<a:gridSpan a:val="2"/>"#,
            r#"<a:gridSpan a:val="2"/><a:shd a:val="thinDiagCross" a:color="00A000"/>"#,
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let path = temp.0.join("patterned-table.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    let draws = &pages[0].draws;
    for color in [[255, 0, 0, 255], [0, 160, 0, 255]] {
        assert!(draws.iter().any(|draw| matches!(draw, Draw::Path {
            fill: Some(fill), commands, ..
        } if *fill == color && !commands.is_empty())));
    }
    let (_, _, pixels) = engine.raster(&pages[0], 2.);
    for color in [[255, 0, 0, 255], [0, 160, 0, 255], [221, 238, 255, 255]] {
        assert!(pixels.chunks_exact(4).any(|pixel| pixel == color));
    }
}

#[test]
fn table_shading_and_borders_resolve_theme_roles_and_keep_source_attributes() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace("</a:tblPr>", r#"<a:shd a:val="clear" a:themeFill="background2" a:themeFillTint="80" a:fill="FF0000"/><a:tblCellSpacing a:w="160" a:type="dxa"/></a:tblPr>"#)
        .replace(r#"<a:shd a:fill="DDEEFF"/>"#, r#"<a:shd a:val="solid" a:themeColor="accent4" a:themeShade="80" a:color="FF0000"/>"#)
        .replace(r#"<a:right a:val="single" a:sz="8" a:color="223344"/>"#, r#"<a:right a:val="single" a:sz="8" a:themeColor="accent5" a:color="223344"/>"#);
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert("word/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="Table"><a:accent3><a:srgbClr val="000000"/></a:accent3><a:accent4><a:srgbClr val="FFFFFF"/></a:accent4><a:accent5><a:srgbClr val="AA5511"/></a:accent5></a:clrScheme></a:themeElements></a:theme>"#.to_vec());
    package.parts.insert("word/settings.xml".into(), br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:clrSchemeMapping w:bg2="accent3"/></w:settings>"#.to_vec());
    doc.package = Some(package.into());
    let path = temp.0.join("theme-table.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Rect {
        color: [127, 127, 127], h, .. } if (*h - 4.).abs() < 0.1)));
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Rect {
        color: [128, 128, 128], w, .. } if (*w - 64.).abs() < 0.1)));
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Line {
        color: [170, 85, 17], x, x2, .. } if (*x - 164.).abs() < 0.1 && (*x2 - *x).abs() < 0.1)));
    let saved = Package::read(&path).unwrap();
    let xml = std::str::from_utf8(&saved.parts["word/document.xml"]).unwrap();
    assert!(xml.contains("themeFillTint=\"80\"") && xml.contains("themeShade=\"80\""));
}

#[test]
fn table_and_row_shading_paint_only_cell_spacing() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace("</a:tblPr>", r#"<a:shd a:val="clear" a:fill="FF0000"/><a:tblCellSpacing a:w="160" a:type="dxa"/></a:tblPr>"#)
        .replace(r#"<a:tr><a:trPr><a:trHeight a:val="960""#, r#"<a:tr><a:tblPrEx><a:shd a:val="clear" a:fill="0000FF"/></a:tblPrEx><a:trPr><a:trHeight a:val="960""#)
        .replace(r#"<a:shd a:fill="DDEEFF"/>"#, r#"<a:shd a:val="solid" a:color="00FF00" a:fill="FFFF00"/>"#);
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let path = temp.0.join("spacing-shading.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let fill_at = |px: f32, py: f32| {
        pages[0].draws.iter().rev().find_map(|draw| match draw {
            Draw::Rect { x, y, w, h, color }
                if px > *x && px < *x + *w && py > *y && py < *y + *h =>
            {
                Some(*color)
            }
            _ => None,
        })
    };
    assert_eq!(fill_at(91., 55.), Some([255, 0, 0]));
    assert_eq!(fill_at(30., 55.), Some([0, 255, 0]));
    assert_eq!(fill_at(105., 55.), None);
    assert_eq!(fill_at(22., 95.), Some([0, 0, 255]));
    assert_eq!(fill_at(30., 95.), None);
}

#[test]
fn cell_spacing_separates_borders_and_keeps_the_table_width() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace("</a:tblPr>", r#"<a:tblCellSpacing a:w="160" a:type="dxa"/></a:tblPr>"#)
        .replacen("<a:tr><a:trPr>", r#"<a:tr><a:tblPrEx><a:tblCellSpacing a:w="120" a:type="dxa"/></a:tblPrEx><a:trPr><a:tblCellSpacing a:w="80" a:type="dxa"/>"#, 1)
        .replace(r#"<a:gridSpan a:val="2"/>"#, r#"<a:gridSpan a:val="2"/><a:shd a:fill="DDEEFF"/>"#);
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let path = temp.0.join("cell-spacing.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let at = |a: f32, b: f32| (a - b).abs() < 0.1;
    for (left, width, height) in [(22., 68., 36.), (24., 136., 40.)] {
        assert!(pages[0].draws.iter().any(|d| matches!(d,
            Draw::Rect { x, w, h, color: [221, 238, 255], .. }
                if at(*x, left) && at(*w, width) && at(*h, height)
        )));
    }
    for edge in [20., 90., 94., 164.] {
        assert!(pages[0].draws.iter().any(|d| matches!(d,
            Draw::Line { x, x2, color: [34, 51, 68], .. } if at(*x, edge) && at(*x2, edge)
        )));
    }
    assert!(at(glyph(&pages, "L").1, 27.4));
    assert!(at(glyph(&pages, "S").1, 29.4));
}

#[test]
fn diagonal_cell_borders_follow_cell_geometry_and_preserve_style_on_save() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace("<a:tblPr>", r#"<a:tblPr><a:tblStyle a:val="Diagonals"/>"#)
        .replace("<f:cell/>", r#"<a:tcBorders><a:tl2br a:val="dashed" a:sz="16" a:color="FF0000"/></a:tcBorders><f:cell/>"#)
        .replace(r#"<a:gridSpan a:val="2"/>"#, r#"<a:gridSpan a:val="2"/><a:tcBorders><a:tr2bl a:val="nil"/><a:tl2br a:val="triple" a:sz="8" a:color="008000"/></a:tcBorders>"#);
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert("word/styles.xml".into(), br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="table" w:styleId="Diagonals"><w:tcPr><w:tcBorders><w:tr2bl w:val="double" w:sz="8" w:color="0000FF"/></w:tcBorders></w:tcPr></w:style></w:styles>"#.to_vec());
    doc.package = Some(package.into());
    let path = temp.0.join("diagonals.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let at = |a: f32, b: f32| (a - b).abs() < 0.1;
    let draws = &pages[0].draws;
    assert!(draws.iter().any(|d| matches!(d, Draw::Path {
        commands, stroke: Some(stroke), ..
    } if stroke.color == [255, 0, 0, 255] && stroke.width == 2.
        && stroke.dash == [8., 8.]
        && matches!(commands.as_slice(), [
            wxele::model::PathCommand::Move([x, y]),
            wxele::model::PathCommand::Line([x2, y2])
        ] if at(*x, 20.) && at(*x2, 92.) && at(*y, 40.) && at(*y2, 80.)))));
    let blue: Vec<_> = draws
        .iter()
        .filter_map(|d| match d {
            Draw::Line {
                x,
                y,
                x2,
                y2,
                color: [0, 0, 255],
                ..
            } => Some((*x2 - *x, *y2 - *y)),
            _ => None,
        })
        .collect();
    assert_eq!(blue.len(), 4);
    assert!(blue.iter().all(|&(dx, dy)| at(dx, -72.) && at(dy, 40.)));
    assert_eq!(
        draws
            .iter()
            .filter(|draw| matches!(draw,
                Draw::Line { x, x2, y, y2, color: [0, 128, 0], .. } if x < x2 && y < y2
            ))
            .count(),
        1
    );

    let pdf = temp.0.join("diagonals.pdf");
    wxele::pdf::export(&pages, &mut TextEngine::default(), &pdf).unwrap();
    let bytes = std::fs::read(pdf).unwrap();
    let path = format!(
        "[8 8] 0 d\n20 {} m\n92 {} l\nS",
        pages[0].height - 40.,
        pages[0].height - 80.
    );
    {
        let operator = path.as_bytes();
        assert!(
            bytes
                .windows(operator.len())
                .any(|window| window == operator),
            "missing PDF operator {}",
            String::from_utf8_lossy(operator)
        );
    }
}

#[test]
fn shared_cell_borders_choose_a_winner_for_each_overlapping_grid_segment() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace("<f:cell/>", r#"<a:tcBorders><a:bottom a:val="single" a:sz="24" a:color="FF0000"/><a:end a:val="single" a:sz="24" a:color="00FF00"/></a:tcBorders><f:cell/>"#)
        .replace(r#"<a:vAlign a:val="bottom"/>"#, r#"<a:tcBorders><a:bottom a:val="nil"/><a:start a:val="single" a:sz="8" a:color="FF00FF"/></a:tcBorders><a:vAlign a:val="bottom"/>"#)
        .replace(r#"<a:gridSpan a:val="2"/>"#, r#"<a:gridSpan a:val="2"/><a:tcBorders><a:top a:val="single" a:sz="16" a:color="0000FF"/></a:tcBorders>"#);
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let path = temp.0.join("border-conflicts.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    let at = |a: f32, b: f32| (a - b).abs() < 0.1;
    assert!(draws.iter().any(|draw| matches!(draw,
        Draw::Line { x, x2, y, y2, color: [255, 0, 0], width }
            if at(*x, 20.) && at(*x2, 92.) && at(*y, *y2) && at(*width, 3.)
    )));
    assert!(draws.iter().any(|draw| matches!(draw,
        Draw::Line { x, x2, color: [0, 255, 0], width, .. }
            if at(*x, 92.) && at(*x2, 92.) && at(*width, 3.)
    )));
    assert!(!draws.iter().any(|draw| matches!(
        draw,
        Draw::Line {
            color: [0, 0, 255] | [255, 0, 255],
            ..
        }
    )));
}

#[test]
fn row_border_exceptions_fill_only_unspecified_cell_edges_and_survive_row_insertion() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replacen(
            "<a:tr><a:trPr>",
            r#"<a:tr><a:tblPrEx><a:tblBorders><a:start a:val="single" a:sz="16" a:color="0000FF"/><a:end a:val="single" a:sz="16" a:color="00FF00"/><a:insideV a:val="nil"/></a:tblBorders></a:tblPrEx><a:trPr>"#,
            1,
        )
        .replace(
            r#"<a:vAlign a:val="bottom"/>"#,
            r#"<a:tcBorders><a:end a:val="single" a:sz="24" a:color="FF0000"/></a:tcBorders><a:vAlign a:val="bottom"/>"#,
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let vertical = |draw: &Draw, at: f32, ink, thickness: f32, length: f32| {
        matches!(draw, Draw::Line { x, y, x2, y2, width, color }
            if (*x - at).abs() < 0.1 && (*x - *x2).abs() < 0.1 && *color == ink
            && (*width - thickness).abs() < 0.1 && ((*y2 - *y).abs() - length).abs() < 0.1)
    };
    let draws = &pages[0].draws;
    assert!(draws.iter().any(|d| vertical(d, 20., [0, 0, 255], 2., 40.)));
    assert!(
        draws
            .iter()
            .any(|d| vertical(d, 164., [255, 0, 0], 3., 40.))
    );
    assert!(
        !draws
            .iter()
            .any(|d| vertical(d, 164., [0, 255, 0], 2., 40.))
    );
    assert!(
        !draws
            .iter()
            .any(|d| vertical(d, 92., [34, 51, 68], 1., 40.))
    );
    assert!(
        draws
            .iter()
            .any(|d| vertical(d, 20., [34, 51, 68], 1., 48.))
    );

    formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Below).unwrap();
    let path = temp.0.join("row-borders.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter(|d| vertical(d, 20., [0, 0, 255], 2., 40.))
            .count(),
        2
    );
}

#[test]
fn row_margin_exceptions_affect_only_their_row_and_yield_to_cell_margins() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let baseline = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replacen(
            "<a:tr><a:trPr>",
            r#"<a:tr><a:tblPrEx><a:tblCellMar><a:top a:w="160" a:type="dxa"/><a:start a:w="200" a:type="dxa"/></a:tblCellMar></a:tblPrEx><a:trPr>"#,
            1,
        )
        .replace(
            "<a:vAlign a:val=\"bottom\"/>",
            r#"<a:tcMar><a:start a:w="60" a:type="dxa"/></a:tcMar><a:vAlign a:val="bottom"/>"#,
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let (_, lx, ly) = glyph(&pages, "L");
    let (_, rx, ry) = glyph(&pages, "R");
    assert!((lx - glyph(&baseline, "L").1 - 4.6).abs() < 0.1);
    assert!((ly - glyph(&baseline, "L").2 - 4.).abs() < 0.1);
    assert!((rx - glyph(&baseline, "R").1 + 2.4).abs() < 0.1);
    assert!((ry - glyph(&baseline, "R").2).abs() < 0.1);
    assert_eq!(glyph(&pages, "S"), glyph(&baseline, "S"));

    if let Content::Text(paragraphs) = &mut doc.content {
        paragraphs[1].text = "L edited".into();
    }
    let edited = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let output = temp.0.join("row-margins-edited.docx");
    formats::save(&mut doc, &output).unwrap();
    let reopened = formats::open(&output).unwrap();
    let saved = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    for text in ["L", "R", "S"] {
        let (page, x, y) = glyph(&edited, text);
        let (saved_page, saved_x, saved_y) = glyph(&saved, text);
        assert_eq!(page, saved_page);
        assert!((x - saved_x).abs() < 0.1 && (y - saved_y).abs() < 0.1);
    }
}
#[test]
fn legacy_horizontal_merges_print_as_one_cell_and_keep_text_after_structure_edits() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(r#"a:val="720""#, r#"a:val="1200""#)
        .replace("<f:cell/>", r#"<a:hMerge a:val="restart"/><f:cell/>"#)
        .replace(r#"<a:vAlign a:val="bottom"/>"#, "<a:hMerge/>")
        .replace("<a:t>R0</a:t>", "<a:t>R0 日本語 🦀</a:t>");
    if let Content::Text(paragraphs) = &mut doc.content {
        // Both lines should use the same fallback fonts when comparing baselines.
        paragraphs[2].text = "R0 日本語 🦀".into();
    }
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let (_, left, first) = glyph(&pages, "L");
    let (_, continuation, second) = glyph(&pages, "R");
    assert!((left - continuation).abs() < 0.1 && (second - first - 20.).abs() < 0.1);
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { color: [221, 238, 255], w, .. } if (*w - 144.).abs() < 0.1
    )));

    let unchanged = temp.0.join("legacy-merge-text.docx");
    formats::save(&mut doc, &unchanged).unwrap();
    let original = Package::read(&unchanged)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    assert_eq!(count_elements(&original, "hMerge"), 2);
    let mut doc = formats::open(&unchanged).unwrap();
    formats::edit_word_table_column(&mut doc, 2, WordTableColumnEdit::Left).unwrap();
    let changed = temp.0.join("legacy-merge-column.docx");
    formats::save(&mut doc, &changed).unwrap();
    let converted = Package::read(&changed)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    assert_eq!(count_elements(&converted, "hMerge"), 0);
    let reopened = formats::open(&changed).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "L").1 - glyph(&pages, "R").1).abs() < 0.1);
    assert!(glyph(&pages, "L").1 > left);
}

#[test]
fn explicit_autofit_uses_content_width_and_fixed_layout_keeps_the_grid() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let source = XML
        .replace(r#"<a:tblLayout a:type="fixed"/>"#, "")
        .replace("<a:t>L0 日本語 🦀</a:t></a:r>",
            r#"<a:t>L</a:t></a:r><a:r><a:rPr><a:sz a:val="36"/><a:b/></a:rPr><a:t>WWWWWW</a:t></a:r>"#)
        .replace("<f:cell/>", "<a:noWrap/><f:cell/>");
    for (mode, row_exception, grows) in [
        (Some("fixed"), None, false),
        (Some("autofit"), None, true),
        (None, None, true),
        (None, Some((0, "fixed")), false),
        (Some("autofit"), Some((1, "fixed")), true),
        (Some("fixed"), Some((0, "autofit")), false),
    ] {
        let mut xml = source.clone();
        if let Some(mode) = mode {
            xml = xml.replace(
                "</a:tblPr>",
                &format!(r#"<a:tblLayout a:type="{mode}"/></a:tblPr>"#),
            );
        }
        if let Some((row, row_mode)) = row_exception {
            let offset = xml.match_indices("<a:tr>").nth(row).unwrap().0 + "<a:tr>".len();
            xml.insert_str(
                offset,
                &format!(r#"<a:tblPrEx><a:tblLayout a:type="{row_mode}"/></a:tblPrEx>"#),
            );
        }
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        let input = temp.0.join("autofit-input.docx");
        package.write(&input).unwrap();
        let mut opened = formats::open(&input).unwrap();
        opened.print = doc.print.clone();
        let output = temp.0.join("autofit-saved.docx");
        formats::save(&mut opened, &output).unwrap();
        doc = formats::open(&output).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let column = glyph(&pages, "R").1 - glyph(&pages, "L").1;
        if grows {
            assert!(column > 85., "{column}");
            formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Left).unwrap();
            let edited = temp.0.join("autofit-column-edited.docx");
            formats::save(&mut doc, &edited).unwrap();
            doc = formats::open(&edited).unwrap();
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            let edited_column = glyph(&pages, "R").1 - glyph(&pages, "L").1;
            assert!((edited_column - column / 2.).abs() < 0.1, "{edited_column}");
        } else {
            assert!((column - 72.).abs() < 0.1, "{column}");
        }
    }
}

#[test]
fn narrow_autofit_keeps_room_for_neighboring_cell_margins() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = doc.package.as_deref().unwrap().clone();
    let xml = XML
        .replace(r#"<a:tblLayout a:type="fixed"/>"#, "")
        .replace(r#"a:w="2880""#, r#"a:w="1300""#)
        .replace("L0 日本語 🦀", "LLLLLLLLLLLLLLLLLLLLLLLLLLLL")
        .replace("R0", "R");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("narrow-autofit.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(glyph(&pages, "R").1 > glyph(&pages, "L").1);
    let mut doc = doc;
    assert_eq!(
        formats::edit_word_table_column(&mut doc, 2, WordTableColumnEdit::Right).unwrap(),
        3
    );
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    let package = doc.package.as_deref().unwrap();
    let xml = package.get("word/document.xml").unwrap();
    let grid = xml
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .child("tblGrid")
        .unwrap();
    let widths = grid
        .elements()
        .map(|col| col.attr("w:w").unwrap().parse::<u32>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(widths.len(), 3);
    assert_eq!(widths.iter().sum::<u32>(), 1300);
}

#[test]
fn autofit_table_keeps_ruby_base_on_one_line() {
    let temp = Temp::new();
    let doc = fixture(&temp);
    let mut package = doc.package.as_deref().unwrap().clone();
    let xml = XML
        .replace(r#"<a:tblLayout a:type="fixed"/>"#, "")
        .replace(r#"a:w="2880""#, r#"a:w="1500""#)
        .replace("S1 Tiếng Việt", "S")
        .replace(
            "<a:t>L0 日本語 🦀</a:t>",
            "<a:ruby><a:rt><a:r><a:t>とうきょう</a:t></a:r></a:rt><a:rubyBase><a:r><a:t>東京</a:t></a:r></a:rubyBase></a:ruby>",
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("ruby-autofit.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let (_, _, east) = glyph(&pages, "東");
    let (_, _, capital) = glyph(&pages, "京");
    let (_, _, reading) = glyph(&pages, "と");
    assert!((east - capital).abs() < 0.01, "{east} vs {capital}");
    assert!(reading < east);
}

#[test]
fn missing_grid_percentage_widths_scale_with_the_table_and_survive_column_edits() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(
            r#"<a:tblW a:type="dxa" a:w="2880"/>"#,
            r#"<a:tblW a:type="pct" a:w="75%"/>"#,
        )
        .replace(
            r#"<a:tblGrid><a:gridCol a:w="1440"/><a:gridCol a:w="1440"/></a:tblGrid>"#,
            "",
        )
        .replace(
            r#"<a:shd a:fill="DDEEFF"/>"#,
            r#"<a:tcW a:type="pct" a:w="1250"/><a:shd a:fill="DDEEFF"/>"#,
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let path = temp.0.join("percent-grid.docx");
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let distance = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        glyph(&pages, "R").1 - glyph(&pages, "L").1
    };
    assert!((distance(&doc) - 37.5).abs() < 0.1);
    doc.print.custom_paper = Some([280., 180.]);
    assert!((distance(&doc) - 45.).abs() < 0.1);
    formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Left).unwrap();
    let output = temp.0.join("percent-grid-edited.docx");
    formats::save(&mut doc, &output).unwrap();
    let doc = formats::open(&output).unwrap();
    assert!((distance(&doc) - 22.5).abs() < 0.1);
}

#[test]
fn missing_grid_widths_are_inferred_from_single_and_spanning_cells() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace(
            r#"<a:shd a:fill="DDEEFF"/>"#,
            r#"<a:tcW a:type="dxa" a:w="960"/><a:shd a:fill="DDEEFF"/>"#,
        )
        .replace(
            r#"<a:gridSpan a:val="2"/>"#,
            r#"<a:tcW a:type="dxa" a:w="2880"/><a:gridSpan a:val="2"/>"#,
        );
    let original_grid = r#"<a:tblGrid><a:gridCol a:w="1440"/><a:gridCol a:w="1440"/></a:tblGrid>"#;
    for (name, grid) in [
        ("omitted", ""),
        (
            "partial",
            r#"<a:tblGrid><a:gridCol a:w="960"/><a:gridCol/></a:tblGrid>"#,
        ),
    ] {
        let xml = xml.replace(original_grid, grid);
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        doc.package = Some(package.clone().into());
        let path = temp.0.join(format!("grid-{name}.docx"));
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        let distance = glyph(&pages, "R").1 - glyph(&pages, "L").1;
        assert!((distance - 48.).abs() < 0.1, "{name}: {distance}");
    }
}

#[test]
fn omitted_row_edges_keep_grid_positions_through_column_edits_and_save() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = XML
        .replace("</a:tblGrid>", r#"<a:gridCol a:w="1440"/></a:tblGrid>"#)
        .replace(
            r#"<a:trHeight a:val="720""#,
            r#"<a:gridAfter a:val="1"/><a:wAfter a:type="dxa" a:w="960"/><a:trHeight a:val="720""#,
        )
        .replace(
            r#"<a:trHeight a:val="960""#,
            r#"<a:gridBefore a:val="1"/><a:wBefore a:type="dxa" a:w="960"/><a:trHeight a:val="960""#,
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let start = glyph(&pages, "L").1;
    assert!((glyph(&pages, "R").1 - start - 48.).abs() < 0.1);
    assert!((glyph(&pages, "S").1 - start - 48.).abs() < 0.1);

    let inserted = formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Left).unwrap();
    let expanded = temp.0.join("omitted-row-edges-expanded.docx");
    formats::save(&mut doc, &expanded).unwrap();
    let root = Package::read(&expanded)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let rows: Vec<_> = root
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .elements()
        .filter(|e| e.local() == "tr")
        .collect();
    let second = rows[1].child("trPr").unwrap();
    assert_eq!(second.child("gridBefore").unwrap().attr("w:val"), Some("2"));
    assert_eq!(second.child("wBefore").unwrap().attr("w:w"), Some("960"));
    assert_eq!(rows[1].elements().filter(|e| e.local() == "tc").count(), 1);
    formats::edit_word_table_column(&mut doc, inserted, WordTableColumnEdit::Delete).unwrap();

    let output = temp.0.join("omitted-row-edges.docx");
    formats::save(&mut doc, &output).unwrap();
    let reopened = formats::open(&output).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "S").1 - glyph(&pages, "R").1).abs() < 0.1);
    let saved = Package::read(&output)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let rows: Vec<_> = saved
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .elements()
        .filter(|e| e.local() == "tr")
        .collect();
    assert_eq!(
        rows[0]
            .child("trPr")
            .unwrap()
            .child("gridAfter")
            .unwrap()
            .attr("w:val"),
        Some("1")
    );
    assert_eq!(
        rows[1]
            .child("trPr")
            .unwrap()
            .child("gridBefore")
            .unwrap()
            .attr("w:val"),
        Some("1")
    );
}

#[test]
fn percentage_width_centering_and_explicit_logical_cell_edges_override_table_rules() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml=XML.replace("<a:tblW a:type=\"dxa\" a:w=\"2880\"/>","<a:tblW a:type=\"pct\" a:w=\"2500\"/><a:jc a:val=\"center\"/>")
        .replace("<a:vAlign a:val=\"bottom\"/>","<a:tcBorders><a:end a:val=\"single\" a:sz=\"24\" a:color=\"FF0000\"/></a:tcBorders><a:vAlign a:val=\"bottom\"/>");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    doc.package = Some(package.into());
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "L").1 - 75.4).abs() < 0.1);
    assert!((glyph(&pages, "R").1 - 125.4).abs() < 0.1);
    assert!(pages[0].draws.iter().any(|d| matches!(
        d,
        Draw::Line {
            width: 3.,
            color: [255, 0, 0],
            ..
        }
    )));
}
#[test]
fn first_row_table_width_exception_controls_the_print_grid() {
    let temp = Temp::new();
    let original = fixture(&temp);
    let path = temp.0.join("row-width.docx");
    for (first, width, expected) in [
        (true, r#"a:type="dxa" a:w="2000""#, 50.),
        (true, r#"a:type="pct" a:w="2500""#, 50.),
        (true, r#"a:type="dxa" a:w="0""#, 72.),
        (true, r#"a:type="nil" a:w="2000""#, 72.),
        (false, r#"a:type="dxa" a:w="2000""#, 60.),
    ] {
        let mut package = original.package.as_deref().unwrap().clone();
        let mut xml = XML.replace(r#"a:w="2880""#, r#"a:w="2400""#);
        let row = xml
            .match_indices("<a:tr>")
            .nth(usize::from(!first))
            .unwrap()
            .0;
        xml.insert_str(
            row + "<a:tr>".len(),
            &format!("<a:tblPrEx><a:tblW {width}/></a:tblPrEx>"),
        );
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        doc.print = original.print.clone();
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let actual = glyph(&pages, "R").1 - glyph(&pages, "L").1;
        assert!(
            (actual - expected).abs() < 0.1,
            "{width}: {actual} != {expected}"
        );
    }
}

#[test]
fn first_row_indent_exception_positions_the_whole_table() {
    let temp = Temp::new();
    let original = fixture(&temp);
    let path = temp.0.join("row-indent.docx");
    for (row, align, expected_indent) in [(0, "left", 15.), (0, "center", 15.), (1, "left", 5.)] {
        let mut package = original.package.as_deref().unwrap().clone();
        let mut xml = XML.replace(
            "</a:tblPr>",
            &format!(r#"<a:jc a:val="{align}"/><a:tblInd a:type="dxa" a:w="100"/></a:tblPr>"#),
        );
        let offset = xml.match_indices("<a:tr>").nth(row).unwrap().0 + "<a:tr>".len();
        xml.insert_str(
            offset,
            r#"<a:tblPrEx><a:tblInd a:type="dxa" a:w="300"/></a:tblPrEx>"#,
        );
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        doc.print = original.print.clone();
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let centered = if align == "center" {
            (200. - 144.) / 2.
        } else {
            0.
        };
        for label in ["L", "S"] {
            let x = glyph(&pages, label).1;
            assert!(
                (x - (25.4 + centered + expected_indent)).abs() < 0.1,
                "{label}: {x}"
            );
        }
    }
}

#[test]
fn fixed_percentage_table_column_edit_uses_its_section_column_width() {
    let temp = Temp::new();
    let original = fixture(&temp);
    let mut package = original.package.as_deref().unwrap().clone();
    let xml = XML
        .replacen("<a:tr>", r#"<a:tr><a:tblPrEx><a:tblW a:type="pct" a:w="4000"/></a:tblPrEx>"#, 1)
        .replace("</a:body>", r#"<a:sectPr><a:pgSz a:w="4800" a:h="4400"/><a:pgMar a:top="400" a:bottom="400" a:left="400" a:right="400"/><a:cols a:num="2" a:space="400"/></a:sectPr></a:body>"#);
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("section-column-width.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let left = glyph(&pages, "L").1;
    assert!((glyph(&pages, "R").1 - left - 36.).abs() < 0.1);
    formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Right).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let xml = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let grid = xml
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .child("tblGrid")
        .unwrap();
    assert_eq!(
        grid.elements()
            .map(|col| col.attr("w:w").unwrap())
            .collect::<Vec<_>>(),
        ["360", "360", "720"]
    );
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "R").1 - glyph(&pages, "L").1 - 36.).abs() < 0.1);
}

#[test]
fn rows_move_to_new_pages_and_cell_text_edits_preserve_source_structure() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    doc.print.custom_paper = Some([240., 100.]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    assert_eq!(glyph(&pages, "L").0, 0);
    assert_eq!(glyph(&pages, "S").0, 1);
    assert_eq!(glyph(&pages, "Z").0, 2);
    doc.set_text(&doc.text().replace("L0", "Left Edited"));
    for i in 0..3 {
        let path = temp.0.join(format!("saved-{i}.docx"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 3);
        let package = Package::read(&path).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let table = root.child("body").unwrap().child("tbl").unwrap();
        assert_eq!(table.attr("f:keep"), Some("table"));
        assert_eq!(table.elements().filter(|e| e.local() == "tr").count(), 2);
        assert!(doc.text().contains("Left Edited"));
    }
}
#[test]
fn unsupported_or_changed_table_structure_is_reported_instead_of_misplacing_cells() {
    let temp = Temp::new();
    let mut doc = fixture(&temp);
    if let Content::Text(p) = &mut doc.content {
        p.push(p[0].clone());
    }
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
    let mut doc = fixture(&temp);
    doc.print.custom_paper = Some([240., 72.]);
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
    let path = temp.0.join("unsupported.docx");
    let source = temp.0.join("table.docx");
    let mut package = Package::read(&source).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        XML.replace(
            "<a:gridSpan a:val=\"2\"/>",
            "<a:gridSpan a:val=\"2\"/><a:vMerge/>",
        )
        .into_bytes(),
    );
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
}
fn vertical_fixture(temp: &Temp, exact: bool, header: bool, staggered: bool) -> Document {
    let mut doc = fixture(temp);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let mut xml = String::from(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>A</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblBorders><w:top w:val="single"/><w:bottom w:val="single"/><w:insideH w:val="single"/><w:insideV w:val="single"/></w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid>"#,
    );
    for i in 0..3 {
        xml.push_str(&format!(
            r#"<w:tr><w:trPr><w:trHeight w:val="800" w:hRule="{}"/>{}</w:trPr>"#,
            if exact { "exact" } else { "atLeast" },
            if header && i < 2 {
                "<w:tblHeader/>"
            } else {
                ""
            }
        ));
        for c in 0..2 {
            let merge = match (c, i, staggered) {
                (0, 0, _) | (1, 1, true) => "<w:vMerge w:val=\"restart\"/>",
                (0, 1, _) | (1, 2, true) => "<w:vMerge/>",
                _ => "",
            };
            let text = if c == 0 {
                ["L", "Hidden", "End"][i]
            } else {
                ["R", "S", "T"][i]
            };
            xml.push_str(&format!(r#"<w:tc><w:tcPr>{merge}<w:vAlign w:val="center"/><w:shd w:fill="DDEEFF"/></w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#));
        }
        xml.push_str("</w:tr>");
    }
    xml.push_str("</w:tbl><w:p><w:r><w:t>Z</w:t></w:r></w:p></w:body></w:document>");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("vertical.docx");
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    doc.print.custom_paper = Some([240., 240.]);
    doc.print.margin = 20.;
    doc.print.margins = None;
    if let Content::Text(p) = &mut doc.content {
        for p in p {
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
    }
    doc
}
#[test]
fn vertical_merge_sides_resolve_against_each_rows_neighbor() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, false, false);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let mut root = package.get("word/document.xml").unwrap();
    let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
    for (row_index, row) in table
        .elements_mut()
        .filter(|e| e.local() == "tr")
        .take(2)
        .enumerate()
    {
        for (column, cell) in row.elements_mut().filter(|e| e.local() == "tc").enumerate() {
            let properties = cell.child_mut("tcPr").unwrap();
            let mut borders = properties.new_child("tcBorders");
            let edges: &[(&str, &str, &str, &str)] = match (row_index, column) {
                (0, 0) => &[
                    ("start", "single", "16", "0000FF"),
                    ("end", "single", "16", "FF0000"),
                ],
                (0, 1) => &[("start", "single", "24", "00FF00")],
                (1, 1) => &[("start", "nil", "0", "000000")],
                _ => continue,
            };
            for (edge, style, size, color) in edges {
                borders.push(
                    borders
                        .new_child(edge)
                        .with("w:val", style)
                        .with("w:sz", size)
                        .with("w:color", color),
                );
            }
            properties.push(borders);
        }
    }
    package.put("word/document.xml", &root);
    doc.package = Some(package.into());
    let path = temp.0.join("merged-side-conflicts.docx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let strokes = |at: f32, top: f32| {
        pages[0]
            .draws
            .iter()
            .filter_map(move |d| match d {
                Draw::Line {
                    x,
                    x2,
                    y,
                    y2,
                    color,
                    width,
                } if (*x - at).abs() < 0.1
                    && (*x2 - at).abs() < 0.1
                    && (*y - top).abs() < 0.1
                    && (*y2 - top - 40.).abs() < 0.1 =>
                {
                    Some((*color, *width))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(strokes(92., 40.), vec![([0, 255, 0], 3.)]);
    assert!(strokes(92., 80.).is_empty());
    assert_eq!(strokes(20., 40.), vec![([0, 0, 255], 2.)]);
    assert_eq!(strokes(20., 80.), vec![([0, 0, 255], 2.)]);
}

#[test]
fn vertical_cells_share_height_alignment_and_outer_borders_and_preserve_source_on_save() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, false, false);
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let (_, lx, ly) = glyph(&pages, "L");
    let (_, rx, ry) = glyph(&pages, "R");
    assert!(rx > lx + 60. && (ly - ry - 20.).abs() < 0.1);
    assert!(
        !pages
            .iter()
            .flat_map(|p| &p.draws)
            .any(|d| matches!(d,Draw::Glyph(g) if g.unicode=="H"))
    );
    // No interior horizontal border may cross the merged cell at its row boundary.
    let boundary = 20. + 20. + 40.;
    assert!(!pages[0].draws.iter().any(|d| matches!(d,Draw::Line{x,y,x2,y2,..} if (*y-boundary).abs()<0.1 && (*y2-boundary).abs()<0.1 && *x<90. && *x2>20.)));
    let path = temp.0.join("saved.docx");
    for _ in 0..3 {
        if let Content::Text(p) = &mut doc.content {
            p[1].text = "Edited 日本語 🦀".into();
        }
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let root = Package::read(&path)
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        fn merges(e: &formats::Element) -> usize {
            usize::from(e.local() == "vMerge") + e.elements().map(merges).sum::<usize>()
        }
        assert_eq!(merges(&root), 2);
        assert!(doc.text().contains("Hidden"));
        assert!(layout::pages(&doc, &mut engine).is_ok());
    }
}
#[test]
fn vertical_merge_groups_move_whole_and_overlapping_spans_form_one_group() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, false, false);
    doc.print.custom_paper = Some([240., 140.]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(glyph(&pages, "L").0, 0);
    assert_eq!(glyph(&pages, "S").0, 0);
    assert_eq!(glyph(&pages, "E").0, 1);
    doc.print.custom_paper = Some([240., 130.]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(glyph(&pages, "L").0, 1);
    assert_eq!(glyph(&pages, "S").0, 1);
    let mut staggered = vertical_fixture(&temp, true, false, true);
    staggered.print.custom_paper = Some([240., 170.]);
    let pages = layout::pages(&staggered, &mut TextEngine::default()).unwrap();
    assert_eq!(glyph(&pages, "L").0, 1);
    assert_eq!(glyph(&pages, "E").0, 1);
    staggered.print.custom_paper = Some([240., 150.]);
    assert!(
        layout::pages(&staggered, &mut TextEngine::default())
            .unwrap_err()
            .to_string()
            .contains("縦結合")
    );
}
#[test]
fn keep_next_at_the_end_of_a_merged_cell_connects_the_next_row() {
    let temp = Temp::new();
    for (flagged, expected_page) in [("L", 1), ("R", 0)] {
        let mut doc = vertical_fixture(&temp, true, false, false);
        doc.print.custom_paper = Some([240., 165.]);
        let Content::Text(paragraphs) = &mut doc.content else {
            unreachable!()
        };
        paragraphs
            .iter_mut()
            .find(|paragraph| paragraph.text == flagged)
            .unwrap()
            .format
            .pagination
            .keep_next = true;
        let path = temp.0.join(format!("keep-{flagged}.docx"));
        formats::save(&mut doc, &path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        assert_eq!(glyph(&pages, "L").0, expected_page);
        assert_eq!(glyph(&pages, "S").0, expected_page);
        assert_eq!(glyph(&pages, "E").0, 1);
    }
}

#[test]
fn merged_headers_repeat_as_one_group_and_crossing_the_header_boundary_is_rejected() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, true, false);
    // Repeat a vertically merged two-row header over two body rows.
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap();
    let end = xml.find("</w:tbl>").unwrap();
    let start = xml[..end].rfind("<w:tr>").unwrap();
    let extra = xml[start..end].replace("End", "More").replace(">T<", ">U<");
    package.parts.insert(
        "word/document.xml".into(),
        format!("{}{}{}", &xml[..end], extra, &xml[end..]).into_bytes(),
    );
    let path = temp.0.join("merged-headers.docx");
    package.write(&path).unwrap();
    let mut repeated = formats::open(&path).unwrap();
    repeated.print.custom_paper = Some([240., 180.]);
    repeated.print.margin = 20.;
    repeated.print.margins = None;
    if let Content::Text(p) = &mut repeated.content {
        for p in p {
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
    }
    let pages = layout::pages(&repeated, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for page in &pages {
        assert_eq!(
            page.draws
                .iter()
                .filter(|d| matches!(d, Draw::Glyph(g) if g.unicode == "L"))
                .count(),
            1
        );
        assert_eq!(
            page.draws
                .iter()
                .filter(|d| matches!(d, Draw::Rect{h,..} if (*h - 80.).abs() < 0.1))
                .count(),
            1
        );
    }
    if let Content::Text(p) = &mut doc.content {
        p[3].format.table_header = Some(false);
    }
    assert!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap_err()
            .to_string()
            .contains("見出し行と本文行")
    );
}

#[test]
fn flexible_vertical_spans_grow_once_and_all_exact_spans_keep_their_geometry() {
    let temp = Temp::new();
    for exact in [false, true] {
        let mut doc = vertical_fixture(&temp, exact, false, false);
        if let Content::Text(p) = &mut doc.content {
            p[1].text = "L\nline2\nline3\nline4\nline5\nline6".into();
        }
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let merged_height = pages[0]
            .draws
            .iter()
            .find_map(|d| {
                if let Draw::Rect { x, h, .. } = d
                    && (*x - 20.).abs() < 0.1
                {
                    return Some(*h);
                }
                None
            })
            .unwrap();
        if exact {
            assert!((merged_height - 80.).abs() < 0.1);
        } else {
            assert!(merged_height >= 120.);
        }
    }
}

#[test]
fn rows_insert_inside_vertical_merges_and_delete_without_losing_the_origin() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, false, false);
    if let Content::Text(p) = &mut doc.content {
        p[3].text.clear();
    }
    let cursor = formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Below).unwrap();
    assert_eq!(cursor, 3);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "L").2 - glyph(&pages, "R").2 - 40.).abs() < 0.1);
    let recovered: Document = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "L").2 - glyph(&pages, "R").2 - 40.).abs() < 0.1);
    formats::edit_word_table_row(&mut doc, cursor, WordTableRowEdit::Delete).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!((glyph(&pages, "L").2 - glyph(&pages, "R").2 - 20.).abs() < 0.1);
    formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Delete).unwrap();
    assert!(doc.text().contains('L'));
    assert!(!doc.text().contains('R'));
    let path = temp.0.join("promoted.docx");
    for _ in 0..3 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert_eq!(doc.text().matches('L').count(), 1);
        assert!(
            !String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
                .unwrap()
                .contains("vMerge")
        );
        assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
    }
}

#[test]
fn inserting_at_merge_edges_does_not_extend_the_merge_and_nonempty_promotion_is_atomic() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, false, false);
    let before = serde_json::to_string(&doc).unwrap();
    assert!(formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Delete).is_err());
    assert_eq!(before, serde_json::to_string(&doc).unwrap());
    // A row before an origin is independent, as is one after the final continuation.
    formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Above).unwrap();
    let path = temp.0.join("edges.docx");
    formats::save(&mut doc, &path).unwrap();
    let xml = String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
        .unwrap();
    assert_eq!(xml.matches("<w:vMerge").count(), 2);
    formats::edit_word_table_row(&mut doc, 5, WordTableRowEdit::Below).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let xml = String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
        .unwrap();
    assert_eq!(xml.matches("<w:vMerge").count(), 2);
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
}

#[test]
fn deleting_an_origin_keeps_long_chains_fields_and_extensions_once() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, false, false);
    if let Content::Text(p) = &mut doc.content {
        p[3].text.clear();
    }
    let path = temp.0.join("long-merge.docx");
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let xml = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap();
    let xml = xml.replace("<w:t>L</w:t>", "<w:fldChar w:fldCharType=\"begin\"/><w:instrText>AUTHOR</w:instrText><w:fldChar w:fldCharType=\"separate\"/><w:t>L</w:t><w:fldChar w:fldCharType=\"end\"/>")
        .replace("<w:vMerge/>", "<w:vMerge/><f:retained xmlns:f=\"urn:test\"/>");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    // Insert inside the merge to make three rows, then promote the origin twice.
    formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Below).unwrap();
    for remaining in [2, 0] {
        formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Delete).unwrap();
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let xml =
            String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
                .unwrap();
        assert_eq!(xml.matches("<w:vMerge").count(), remaining);
        assert_eq!(xml.matches("AUTHOR").count(), 1);
        assert_eq!(xml.matches("retained").count(), 1);
        assert_eq!(doc.text().matches('L').count(), 1);
        assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
    }
}

#[test]
fn promoting_a_cell_with_an_external_bookmark_is_rejected_atomically() {
    let temp = Temp::new();
    let doc = vertical_fixture(&temp, true, false, false);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap();
    let xml = xml
        .replace(
            "<w:p><w:r><w:t>L</w:t></w:r></w:p>",
            "<w:p><w:bookmarkStart w:id=\"7\" w:name=\"range\"/><w:r><w:t>L</w:t></w:r></w:p>",
        )
        .replace(
            "<w:p><w:r><w:t>S</w:t></w:r></w:p>",
            "<w:p><w:r><w:t>S</w:t></w:r><w:bookmarkEnd w:id=\"7\"/></w:p>",
        )
        .replace("<w:t>Hidden</w:t>", "<w:t></w:t>");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let path = temp.0.join("external-range.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let before = serde_json::to_string(&doc).unwrap();
    assert!(
        formats::edit_word_table_row(&mut doc, 1, WordTableRowEdit::Delete)
            .unwrap_err()
            .to_string()
            .contains("ブックマーク")
    );
    assert_eq!(before, serde_json::to_string(&doc).unwrap());
    assert!(
        formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Delete)
            .unwrap_err()
            .to_string()
            .contains("ブックマーク")
    );
    assert_eq!(before, serde_json::to_string(&doc).unwrap());
}

#[test]
fn columns_beside_vertical_cells_are_independent_and_keep_the_original_merge() {
    let temp = Temp::new();
    for edit in [WordTableColumnEdit::Left, WordTableColumnEdit::Right] {
        let mut doc = vertical_fixture(&temp, true, false, false);
        let first = formats::edit_word_table_column(&mut doc, 3, edit).unwrap();
        let expected = if edit == WordTableColumnEdit::Left {
            4
        } else {
            5
        };
        assert_eq!(first, expected);
        let recovered: Document =
            serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        assert!(recovered.word_document_xml.is_some());
        let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
        assert!((glyph(&pages, "L").2 - glyph(&pages, "R").2 - 20.).abs() < 0.1);
        let path = temp.0.join("beside.docx");
        for _ in 0..3 {
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let package = Package::read(&path).unwrap();
            let root = package.get("word/document.xml").unwrap();
            let table = root.child("body").unwrap().child("tbl").unwrap();
            assert_eq!(table.child("tblGrid").unwrap().elements().count(), 3);
            let rows: Vec<_> = table.elements().filter(|e| e.local() == "tr").collect();
            for row in rows {
                let cells: Vec<_> = row.elements().filter(|e| e.local() == "tc").collect();
                assert_eq!(cells.len(), 3);
                let new_index = usize::from(edit == WordTableColumnEdit::Right);
                assert!(
                    cells[new_index]
                        .child("tcPr")
                        .unwrap()
                        .child("vMerge")
                        .is_none()
                );
                assert!(cells[new_index].text().is_empty());
            }
            assert_eq!(doc.text().matches('L').count(), 1);
            assert_eq!(doc.text().matches("Hidden").count(), 1);
            assert_eq!(
                layout::pages(&doc, &mut TextEngine::default())
                    .unwrap()
                    .len(),
                1
            );
        }
    }
}

#[test]
fn vertical_and_horizontal_spans_expand_and_shrink_with_the_same_column_mapping() {
    let temp = Temp::new();
    let doc = vertical_fixture(&temp, true, false, false);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let mut root = package.get("word/document.xml").unwrap();
    let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
    let grid = table.child_mut("tblGrid").unwrap();
    grid.push(grid.new_child("gridCol").with("w:w", "1440"));
    for (ri, row) in table
        .elements_mut()
        .filter(|e| e.local() == "tr")
        .enumerate()
    {
        let ci = usize::from(ri == 2);
        let cell = row
            .elements_mut()
            .filter(|e| e.local() == "tc")
            .nth(ci)
            .unwrap();
        let p = cell.child_mut("tcPr").unwrap();
        p.children.insert(
            0,
            formats::Node::Element(p.new_child("gridSpan").with("w:val", "2")),
        );
    }
    package.put("word/document.xml", &root);
    let path = temp.0.join("two-dimensional-merge.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    formats::edit_word_table_column(&mut doc, 5, WordTableColumnEdit::Right).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let xml = String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
        .unwrap();
    assert_eq!(xml.matches("<w:gridSpan w:val=\"3\"").count(), 2);
    for width in [3, 2] {
        formats::edit_word_table_column(&mut doc, 5, WordTableColumnEdit::Delete).unwrap();
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let root = Package::read(&path)
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        let table = root.child("body").unwrap().child("tbl").unwrap();
        assert_eq!(table.child("tblGrid").unwrap().elements().count(), width);
        assert_eq!(doc.text().matches('L').count(), 1);
        assert_eq!(
            layout::pages(&doc, &mut TextEngine::default())
                .unwrap()
                .len(),
            1
        );
    }
    formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Delete).unwrap();
    assert!(!doc.text().contains('L'));
    assert!(doc.text().contains('R') && doc.text().contains('S') && doc.text().contains('T'));
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
}

#[test]
fn deleting_a_vertical_column_removes_its_entire_chain_and_keeps_other_cells() {
    let temp = Temp::new();
    let mut doc = vertical_fixture(&temp, true, false, true);
    let first = formats::edit_word_table_column(&mut doc, 3, WordTableColumnEdit::Delete).unwrap();
    assert_eq!(first, 2);
    assert!(!doc.text().contains('L'));
    assert!(!doc.text().contains("Hidden"));
    assert!(doc.text().contains('R') && doc.text().contains('S') && doc.text().contains('T'));
    let path = temp.0.join("remaining-chain.docx");
    formats::save(&mut doc, &path).unwrap();
    let xml = String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
        .unwrap();
    assert_eq!(xml.matches("<w:vMerge").count(), 2);
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
    // Removing the final physical column replaces the complete table.
    formats::edit_word_table_column(&mut doc, 1, WordTableColumnEdit::Delete).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let xml = String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
        .unwrap();
    assert!(!xml.contains("<w:tbl>"));
    assert_eq!(doc.text().lines().collect::<Vec<_>>(), ["A", "", "Z"]);
}

fn long_vertical_fixture(temp: &Temp, header: bool) -> Document {
    let doc = vertical_fixture(temp, true, false, false);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let mut root = package.get("word/document.xml").unwrap();
    let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
    let row = table
        .elements_mut()
        .filter(|e| e.local() == "tr")
        .nth(2)
        .unwrap();
    let cell = row.elements_mut().find(|e| e.local() == "tc").unwrap();
    let p = cell.child_mut("tcPr").unwrap();
    p.children
        .insert(0, formats::Node::Element(p.new_child("vMerge")));
    if header {
        let mut row = table
            .elements()
            .find(|e| e.local() == "tr")
            .unwrap()
            .clone();
        let properties = row.child_mut("trPr").unwrap();
        properties
            .child_mut("trHeight")
            .unwrap()
            .set("w:val", "400");
        properties.push(properties.new_child("tblHeader"));
        for (i, cell) in row.elements_mut().filter(|e| e.local() == "tc").enumerate() {
            cell.child_mut("tcPr").unwrap().remove("vMerge");
            let text = cell
                .child_mut("p")
                .unwrap()
                .child_mut("r")
                .unwrap()
                .child_mut("t")
                .unwrap();
            text.children = vec![formats::Node::Text(if i == 0 { "H" } else { "K" }.into())];
        }
        let position = table
            .children
            .iter()
            .position(|n| matches!(n, formats::Node::Element(e) if e.local() == "tr"))
            .unwrap();
        table.children.insert(position, formats::Node::Element(row));
    }
    package.put("word/document.xml", &root);
    let path = temp.0.join("long-vertical.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    doc.print.custom_paper = Some([240., if header { 160. } else { 140. }]);
    doc.print.margin = 20.;
    doc.print.margins = None;
    if let Content::Text(p) = &mut doc.content {
        for p in p {
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
    }
    doc
}

#[test]
fn long_vertical_merges_flow_at_rows_without_duplicating_searchable_text() {
    let temp = Temp::new();
    for header in [false, true] {
        let mut doc = long_vertical_fixture(&temp, header);
        let mut engine = TextEngine::default();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        for text in ["L", "R", "S", "T", "Z"] {
            assert_eq!(
                pages
                    .iter()
                    .flat_map(|p| &p.draws)
                    .filter(|d| matches!(d, Draw::Glyph(g) if g.unicode == text))
                    .count(),
                1,
                "{text}"
            );
        }
        assert_eq!(glyph(&pages, "L").0, 0);
        assert_eq!(glyph(&pages, "T").0, 1);
        assert_eq!(glyph(&pages, "Z").0, 1);
        for page in &pages {
            let mut depth = 0;
            for d in &page.draws {
                match d {
                    Draw::Clip { .. } | Draw::ClipPolygon(_) => depth += 1,
                    Draw::EndClip => depth -= 1,
                    _ => {}
                }
                assert!(depth >= 0);
            }
            assert_eq!(depth, 0);
            assert_eq!(
                page.draws
                    .iter()
                    .filter(|d| matches!(d, Draw::Glyph(g) if g.unicode == "H"))
                    .count(),
                usize::from(header)
            );
        }
        let pdf = temp.0.join("long.pdf");
        assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
        let path = temp.0.join("long-saved.docx");
        formats::save(&mut doc, &path).unwrap();
        let xml =
            String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
                .unwrap();
        assert_eq!(xml.matches("<w:vMerge").count(), 3);
    }
}

#[test]
fn row_edges_through_a_merged_text_line_are_kept_on_the_same_page() {
    let temp = Temp::new();
    let doc = long_vertical_fixture(&temp, false);
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let mut root = package.get("word/document.xml").unwrap();
    let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
    let mut row = table
        .elements()
        .filter(|e| e.local() == "tr")
        .nth(2)
        .unwrap()
        .clone();
    let text = row
        .elements_mut()
        .filter(|e| e.local() == "tc")
        .nth(1)
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("r")
        .unwrap()
        .child_mut("t")
        .unwrap();
    text.children = vec![formats::Node::Text("U".into())];
    table.push(row);
    package.put("word/document.xml", &root);
    let path = temp.0.join("four-row-merge.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    doc.print.custom_paper = Some([240., 140.]);
    doc.print.margin = 20.;
    doc.print.margins = None;
    if let Content::Text(p) = &mut doc.content {
        for p in p {
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    assert_eq!(glyph(&pages, "L").0, 1);
    assert_eq!(glyph(&pages, "S").0, 1);
    assert_eq!(glyph(&pages, "T").0, 1);
    assert_eq!(glyph(&pages, "U").0, 2);
    assert_eq!(
        pages
            .iter()
            .flat_map(|p| &p.draws)
            .filter(|d| matches!(d, Draw::Glyph(g) if g.unicode == "L"))
            .count(),
        1
    );
    // Making all rows headers does not repeat the entire header-only table.
    let mut doc = long_vertical_fixture(&temp, false);
    if let Content::Text(p) = &mut doc.content {
        for i in [1, 3, 5] {
            p[i].format.table_header = Some(true);
        }
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(
        pages
            .iter()
            .flat_map(|p| &p.draws)
            .filter(|d| matches!(d, Draw::Glyph(g) if g.unicode == "L"))
            .count(),
        1
    );
}

fn within_row_fixture(
    temp: &Temp,
    count: usize,
    cant_split: Option<bool>,
    header: bool,
) -> Document {
    let mut doc = Document::new(Kind::Document);
    doc.set_text("A\nZ");
    doc.print.custom_paper = Some([240., 140.]);
    doc.print.margin = 20.;
    doc.print.margins = None;
    formats::insert_word_table(&mut doc, 0, if header { 2 } else { 1 }, 2).unwrap();
    if let Content::Text(p) = &mut doc.content {
        for p in p.iter_mut() {
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
        let first = if header { 3 } else { 1 };
        if header {
            p[1].text = "H".into();
            p[2].text = "K".into();
            p[1].format.table_header = Some(true);
        }
        p[first].text = "一二三四五六七八九十甲乙"
            .chars()
            .take(count)
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        p[first + 1].text = "abcdefghijkl"
            .chars()
            .take(count)
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join("\n");
    }
    let path = temp.0.join("within-row.docx");
    formats::save(&mut doc, &path).unwrap();
    if let Some(value) = cant_split {
        let mut package = Package::read(&path).unwrap();
        let mut root = package.get("word/document.xml").unwrap();
        let table = root.child_mut("body").unwrap().child_mut("tbl").unwrap();
        let row = table
            .elements_mut()
            .filter(|e| e.local() == "tr")
            .nth(usize::from(header))
            .unwrap();
        if row.child("trPr").is_none() {
            row.children
                .insert(0, formats::Node::Element(row.new_child("trPr")));
        }
        let p = row.child_mut("trPr").unwrap();
        p.push(
            p.new_child("cantSplit")
                .with("w:val", if value { "1" } else { "0" }),
        );
        package.put("word/document.xml", &root);
        package.write(&path).unwrap();
    }
    formats::open(&path).unwrap()
}

#[test]
fn table_row_keeps_with_the_following_row_after_save_and_reopen() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Document);
    doc.set_text("Intro\nEnd");
    doc.print.custom_paper = Some([240., 140.]);
    doc.print.margin = 20.;
    formats::insert_word_table(&mut doc, 0, 2, 2).unwrap();
    let Content::Text(paragraphs) = &mut doc.content else {
        unreachable!()
    };
    for paragraph in paragraphs.iter_mut() {
        paragraph.format.after = Some(0.);
        paragraph.format.line = Some(ParagraphLineSpacing::Exact(20.));
    }
    paragraphs[0].text = "Intro\nA\nB".into();
    paragraphs[1].text = "甲".into();
    paragraphs[3].text = "乙".into();

    for keep in [false, true] {
        let Content::Text(paragraphs) = &mut doc.content else {
            unreachable!()
        };
        paragraphs[1].format.pagination.keep_next = keep;
        let path = temp.0.join(if keep { "keep.docx" } else { "split.docx" });
        formats::save(&mut doc, &path).unwrap();
        let saved = formats::open(&path).unwrap();
        let pages = layout::pages(&saved, &mut TextEngine::default()).unwrap();
        assert_eq!(glyph(&pages, "甲").0, usize::from(keep));
        assert_eq!(glyph(&pages, "乙").0, 1);
    }
}

#[test]
fn last_table_row_keeps_with_the_following_caption_unless_it_starts_a_new_page() {
    let temp = Temp::new();
    for (keep, page_break, expected_row) in [(false, false, 0), (true, false, 1), (true, true, 0)] {
        let mut doc = within_row_fixture(&temp, 4, None, false);
        doc.print.custom_paper = Some([240., 146.]);
        let Content::Text(paragraphs) = &mut doc.content else {
            unreachable!()
        };
        paragraphs[1].format.pagination.keep_next = keep;
        paragraphs.last_mut().unwrap().page_break_before = page_break;
        let path = temp.0.join(format!("caption-{keep}-{page_break}.docx"));
        formats::save(&mut doc, &path).unwrap();
        let saved = formats::open(&path).unwrap();
        let pages = layout::pages(&saved, &mut TextEngine::default()).unwrap();
        assert_eq!(glyph(&pages, "一").0, expected_row, "{keep} {page_break}");
        assert_eq!(glyph(&pages, "Z").0, 1);
    }
}

#[test]
fn table_style_cant_split_moves_a_row_and_direct_false_overrides_it() {
    let temp = Temp::new();
    for (direct, expected) in [(None, 1), (Some(false), 0)] {
        let mut doc = within_row_fixture(&temp, 4, direct, false);
        let mut package = (**doc.package.as_ref().unwrap()).clone();
        package.parts.insert("word/styles.xml".into(), br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="table" w:default="1" w:styleId="KeepRows"><w:trPr><w:cantSplit/></w:trPr></w:style></w:styles>"#.to_vec());
        doc.package = Some(package.into());
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(glyph(&pages, "一").0, expected);
    }
}

#[test]
fn normal_rows_flow_into_remaining_space_and_cant_split_moves_fitting_rows() {
    let temp = Temp::new();
    for value in [None, Some(false), Some(true)] {
        let doc = within_row_fixture(&temp, 4, value, false);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(glyph(&pages, "一").0, usize::from(value == Some(true)));
        for c in "一二三四abcd".chars() {
            assert_eq!(
                pages
                    .iter()
                    .flat_map(|p| &p.draws)
                    .filter(|d| matches!(d,Draw::Glyph(g) if g.unicode == c.to_string()))
                    .count(),
                1
            );
        }
    }
}

#[test]
fn oversized_rows_flow_by_text_lines_even_with_cant_split_and_repeat_headers() {
    let temp = Temp::new();
    for header in [false, true] {
        for cant_split in [false, true] {
            let mut doc = within_row_fixture(&temp, 12, Some(cant_split), header);
            let mut engine = TextEngine::default();
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert!(pages.len() >= 3);
            assert_eq!(glyph(&pages, "一").0, usize::from(cant_split));
            for c in "一二三四五六七八九十甲乙abcdefghijkl".chars() {
                assert_eq!(
                    pages
                        .iter()
                        .flat_map(|p| &p.draws)
                        .filter(|d| matches!(d,Draw::Glyph(g) if g.unicode == c.to_string()))
                        .count(),
                    1,
                    "{c}"
                );
            }
            if header {
                let start = usize::from(cant_split);
                let end = glyph(&pages, "乙").0;
                for page in &pages[start..=end] {
                    assert_eq!(
                        page.draws
                            .iter()
                            .filter(|d| matches!(d,Draw::Glyph(g) if g.unicode == "H"))
                            .count(),
                        1
                    );
                }
            }
            assert_eq!(
                wxele::pdf::export(&pages, &mut engine, &temp.0.join("row.pdf")).unwrap(),
                0
            );
            let path = temp.0.join("row-saved.docx");
            formats::save(&mut doc, &path).unwrap();
            let xml =
                String::from_utf8(Package::read(&path).unwrap().parts["word/document.xml"].clone())
                    .unwrap();
            assert_eq!(xml.matches("<w:cantSplit").count(), 1);
        }
    }
}

#[test]
fn unsaved_row_split_overrides_reflow_recover_and_save_independently_of_paragraph_properties() {
    let temp = Temp::new();
    for enabled in [true, false] {
        let mut doc = within_row_fixture(&temp, 4, Some(!enabled), false);
        if let Content::Text(p) = &mut doc.content {
            p[1].format.table_cant_split = Some(enabled);
        }
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(glyph(&pages, "一").0, usize::from(enabled));
        let mut recovered: Document =
            serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
        recovered.package = doc.package.clone();
        let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
        assert_eq!(glyph(&pages, "一").0, usize::from(enabled));
        let path = temp.0.join("row-override.docx");
        for _ in 0..3 {
            formats::save(&mut recovered, &path).unwrap();
            recovered = formats::open(&path).unwrap();
            let root = Package::read(&path)
                .unwrap()
                .get("word/document.xml")
                .unwrap();
            let flag = root
                .child("body")
                .unwrap()
                .child("tbl")
                .unwrap()
                .child("tr")
                .unwrap()
                .child("trPr")
                .unwrap()
                .child("cantSplit")
                .unwrap();
            assert_eq!(flag.attr("w:val"), Some(if enabled { "1" } else { "0" }));
            let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
            assert_eq!(glyph(&pages, "一").0, usize::from(enabled));
        }
    }
}

#[test]
fn row_split_only_save_orders_row_properties_and_keeps_paragraph_xml_untouched() {
    let temp = Temp::new();
    let _ = fixture(&temp);
    let mut doc = formats::open(&temp.0.join("table.docx")).unwrap();
    if let Content::Text(p) = &mut doc.content {
        p[1].format.table_cant_split = Some(true);
        p[1].format.table_header = Some(true);
    }
    let path = temp.0.join("row-properties.docx");
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let row = root
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .child("tr")
        .unwrap();
    assert_eq!(
        row.child("trPr")
            .unwrap()
            .elements()
            .map(|e| e.local())
            .collect::<Vec<_>>(),
        ["trHeight", "cantSplit", "tblHeader"]
    );
    assert!(
        row.child("tc")
            .unwrap()
            .child("p")
            .unwrap()
            .child("pPr")
            .is_none()
    );
    let mut doc = formats::open(&path).unwrap();
    if let Content::Text(p) = &mut doc.content {
        p[1].format.table_cant_split = Some(false);
    }
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let row = root
        .child("body")
        .unwrap()
        .child("tbl")
        .unwrap()
        .child("tr")
        .unwrap();
    let properties = row.child("trPr").unwrap();
    assert_eq!(
        properties.child("cantSplit").unwrap().attr("w:val"),
        Some("0")
    );
    assert_eq!(
        properties.child("tblHeader").unwrap().attr("w:val"),
        Some("1")
    );
    assert!(
        row.child("tc")
            .unwrap()
            .child("p")
            .unwrap()
            .child("pPr")
            .is_none()
    );
}
