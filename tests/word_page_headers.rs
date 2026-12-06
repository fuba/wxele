use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Package},
    layout::{self, Draw, TextEngine},
    model::*,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "wxele-word-page-headers-{}-{}",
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
fn paragraph(text: &str, break_before: bool) -> String {
    format!(
        r#"<a:p><a:pPr><a:spacing a:after="0" a:line="400" a:lineRule="exact"/>{}</a:pPr><a:r><a:t>{text}</a:t></a:r></a:p>"#,
        if break_before {
            "<a:pageBreakBefore/>"
        } else {
            ""
        }
    )
}
fn fixture(temp: &Temp, flags: &str, settings: &str, bodies: &str) -> Document {
    let path = temp.0.join("headers.docx");
    let mut doc = Document::new(Kind::Document);
    formats::save(&mut doc, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let mut refs = String::new();
    let mut rels = String::new();
    for kind in ["header", "footer"] {
        for (index, variant) in ["default", "first", "even"].iter().enumerate() {
            refs += &format!(r#"<a:{kind}Reference a:type="{variant}" z:id="{kind}{index}"/>"#);
            rels += &format!(
                r#"<Relationship Id="{kind}{index}" Type="{R}/{kind}" Target="parts/{kind}{index}.xml"/>"#
            );
            let label = format!("{}{index}", if kind == "header" { "H" } else { "F" });
            let root = if kind == "header" { "hdr" } else { "ftr" };
            let part = format!(
                r#"<x:{root} xmlns:x="{W}"><x:p><x:pPr><x:jc x:val="{}"/><x:spacing x:after="0"/></x:pPr><x:r><x:rPr><x:rFonts x:ascii="Yu Gothic" x:hAnsi="Yu Gothic"/><x:sz x:val="20"/></x:rPr><x:t>{label} Tiếng Việt </x:t></x:r><x:r><x:fldChar x:fldCharType="begin"/></x:r><x:r><x:instrText xml:space="preserve"> PA</x:instrText></x:r><x:r><x:instrText>GE \* MERGEFORMAT </x:instrText></x:r><x:r><x:fldChar x:fldCharType="separate"/></x:r><x:r><x:rPr><x:i/><x:color x:val="CC2233"/><x:sz x:val="24"/></x:rPr><x:t>999</x:t></x:r><x:r><x:fldChar x:fldCharType="end"/></x:r><x:r><x:t> / </x:t></x:r><x:fldSimple x:instr=" NUMPAGES "><x:r><x:t>999</x:t></x:r></x:fldSimple></x:p></x:{root}>"#,
                if kind == "header" { "center" } else { "right" }
            );
            p.parts
                .insert(format!("word/parts/{kind}{index}.xml"), part.into_bytes());
        }
    }
    rels += &format!(r#"<Relationship Id="settings" Type="{R}/settings" Target="options.xml"/>"#);
    p.parts.insert("word/_rels/document.xml.rels".into(),format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#).into_bytes());
    p.parts.insert(
        "word/options.xml".into(),
        format!(r#"<a:settings xmlns:a="{W}">{settings}</a:settings>"#).into_bytes(),
    );
    p.parts.insert("word/document.xml".into(),format!(r#"<a:document xmlns:a="{W}" xmlns:z="{R}"><a:body>{bodies}<a:sectPr>{refs}<a:pgSz a:w="5200" a:h="4400"/><a:pgMar a:top="600" a:bottom="600" a:left="600" a:right="600" a:header="200" a:footer="200"/>{flags}</a:sectPr></a:body></a:document>"#).into_bytes());
    p.write(&path).unwrap();
    formats::open(&path).unwrap()
}
fn texts(page: &layout::Page) -> String {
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
#[test]
fn hidden_header_and_footer_runs_obey_the_print_setting() {
    let temp = Temp::new();
    let doc = fixture(&temp, "", "", &paragraph("本文", false));
    let mut package = doc.package.as_deref().unwrap().clone();
    let hidden_header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>表題</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:ruby><w:rt><w:r><w:t>とうきょう</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>東京</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:ruby><w:rt><w:r><w:t>おおさか</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>大</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>阪</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p></w:hdr>"#
    );
    package.parts.insert(
        "word/parts/header0.xml".into(),
        hidden_header.as_bytes().to_vec(),
    );
    package.parts.insert(
        "word/parts/footer0.xml".into(),
        format!(
            r#"<w:ftr xmlns:w="{W}"><w:tbl><w:tblGrid><w:gridCol w:w="1800"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>補足</w:t></w:r><w:r><w:rPr><w:vanish w:val="0"/></w:rPr><w:t>脚注</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:ftr>"#
        ).into_bytes(),
    );
    let path = temp.0.join("hidden-furniture.docx");
    let copy = temp.0.join("copy.docx");
    package.write(&path).unwrap();
    let printed = |path| {
        let doc = formats::open(path).unwrap();
        texts(&layout::pages(&doc, &mut TextEngine::default()).unwrap()[0])
    };
    let text = printed(&path);
    for visible in ["表題", "脚注", "本文", "大"] {
        assert!(text.contains(visible), "{text}");
    }
    for hidden in ["東", "京", "とうきょう", "補足", "阪", "おおさか"] {
        assert!(!text.contains(hidden), "{text}");
    }
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &copy).unwrap();
    assert_eq!(
        Package::read(&copy).unwrap().parts["word/parts/header0.xml"],
        hidden_header.as_bytes()
    );
    package.parts.insert(
        "word/options.xml".into(),
        format!(r#"<w:settings xmlns:w="{W}"><w:printHiddenText/></w:settings>"#).into_bytes(),
    );
    package.write(&path).unwrap();
    let text = printed(&path);
    for visible in ["東", "京", "とうきょう", "補足", "阪", "おおさか"] {
        assert!(text.contains(visible), "{text}");
    }
}

#[test]
fn hidden_ruby_reading_preserves_visible_base_and_remaining_reading() {
    let temp = Temp::new();
    let ruby = |base, visible, hidden| {
        format!(
            r#"<w:p xmlns:w="{W}"><w:r><w:ruby><w:rt><w:r><w:t>{visible}</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>{hidden}</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>{base}</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#
        )
    };
    let doc = fixture(&temp, "", "", &ruby("東京", "とう", "きょう"));
    let mut package = doc.package.as_deref().unwrap().clone();
    package.parts.insert(
        "word/parts/header0.xml".into(),
        format!(
            r#"<w:hdr xmlns:w="{W}">{}</w:hdr>"#,
            ruby("大阪", "", "おおさか")
        )
        .into_bytes(),
    );
    let path = temp.0.join("hidden-reading.docx");
    for print_hidden in [false, true] {
        let setting = if print_hidden {
            "<w:printHiddenText/>"
        } else {
            ""
        };
        package.parts.insert(
            "word/options.xml".into(),
            format!(r#"<w:settings xmlns:w="{W}">{setting}</w:settings>"#).into_bytes(),
        );
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let text = texts(&layout::pages(&doc, &mut TextEngine::default()).unwrap()[0]);
        for visible in ["東", "京", "大", "阪", "とう"] {
            assert!(text.contains(visible), "{text}");
        }
        for hidden in ["きょう", "おおさか"] {
            assert_eq!(text.contains(hidden), print_hidden, "{text}");
        }
    }
}

#[test]
fn hidden_cached_page_numbers_are_not_regenerated_for_print() {
    let temp = Temp::new();
    let doc = fixture(&temp, "", "", &paragraph("本文", false));
    let mut package = doc.package.as_deref().unwrap().clone();
    let part = |root, field| {
        format!(
            r#"<w:{root} xmlns:w="{W}"><w:p><w:r><w:t>[</w:t></w:r>{field}<w:r><w:t>]</w:t></w:r></w:p></w:{root}>"#
        ).into_bytes()
    };
    package.parts.insert(
        "word/parts/header0.xml".into(),
        part("hdr", r#"<w:fldSimple w:instr="PAGE"><w:r><w:rPr><w:vanish/></w:rPr><w:t>9</w:t></w:r></w:fldSimple>"#),
    );
    package.parts.insert(
        "word/parts/footer0.xml".into(),
        part("ftr", r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>NUMPAGES</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>9</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#),
    );
    let path = temp.0.join("hidden-fields.docx");
    for (setting, expected) in [("", "[]"), ("<w:printHiddenText/>", "[1]")] {
        package.parts.insert(
            "word/options.xml".into(),
            format!(r#"<w:settings xmlns:w="{W}">{setting}</w:settings>"#).into_bytes(),
        );
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let text = texts(&layout::pages(&doc, &mut TextEngine::default()).unwrap()[0]);
        assert_eq!(text.matches(expected).count(), 2, "{text}");
        assert!(!text.contains('9'), "{text}");
    }
}

#[test]
fn distributed_header_and_footer_match_plain_body_text() {
    let temp = Temp::new();
    let paragraph = r#"<a:p><a:pPr><a:jc a:val="distribute"/><a:ind a:left="200" a:right="300" a:firstLine="400"/></a:pPr><a:r><a:t>甲乙丙</a:t></a:r></a:p>"#;
    let doc = fixture(&temp, "", "", paragraph);
    let mut package = doc.package.as_deref().unwrap().clone();
    for (kind, root) in [("header", "hdr"), ("footer", "ftr")] {
        let xml = format!(r#"<a:{root} xmlns:a="{W}">{paragraph}</a:{root}>"#);
        package
            .parts
            .insert(format!("word/parts/{kind}0.xml"), xml.into_bytes());
    }
    let path = temp.0.join("distributed.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let page = &layout::pages(&doc, &mut TextEngine::default()).unwrap()[0];
    let positions = |unicode: &str| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == unicode => Some(glyph.x),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = positions("甲");
    let last = positions("丙");
    assert_eq!(first.len(), 3);
    assert_eq!(last.len(), 3);
    for x in &first {
        assert!((*x - first[0]).abs() < 0.05, "{first:?}");
    }
    for x in &last {
        assert!((*x - last[0]).abs() < 0.05, "{last:?}");
    }
    assert!(last[0] - first[0] > 130., "{first:?} {last:?}");
}

#[test]
fn vertical_body_starts_below_a_header_that_extends_past_the_margin() {
    let temp = Temp::new();
    let doc = fixture(
        &temp,
        r#"<a:textDirection a:val="tbRl"/>"#,
        "",
        &paragraph("山", false),
    );
    let mut package = doc.package.as_deref().unwrap().clone();
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Header</w:t></w:r></w:p>
        <w:p><w:r><w:t>Header</w:t></w:r></w:p><w:p><w:r><w:t>Last</w:t></w:r></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    let path = temp.0.join("vertical-header.docx");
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
    assert!(glyph("L").y > 30.);
    assert!(glyph("山").y > glyph("L").y);
    assert_eq!(glyph("L").rotation, 0.);
}

#[test]
fn header_ruby_renders_above_base_and_updates_page_number() {
    let temp = Temp::new();
    let bodies = paragraph("甲", false) + &paragraph("乙", true);
    let doc = fixture(&temp, "", "", &bodies);
    let mut package = doc.package.as_deref().unwrap().clone();
    let document = package.parts.get_mut("word/document.xml").unwrap();
    *document = std::str::from_utf8(document)
        .unwrap()
        .replace(r#"a:w="5200" a:h="4400""#, r#"a:w="16000" a:h="16000""#)
        .into_bytes();
    package.parts.insert("word/parts/header0.xml".into(), format!(
        r#"<x:hdr xmlns:x="{W}"><x:p><x:r><x:rPr><x:color x:val="308020"/></x:rPr><x:ruby><x:rubyPr><x:rubyAlign x:val="left"/><x:hpsBaseText x:val="240"/></x:rubyPr><x:rt><x:r><x:rPr><x:color x:val="1260A0"/><x:sz x:val="6"/></x:rPr><x:t>とう</x:t></x:r><x:r><x:rPr><x:color x:val="A06012"/></x:rPr><x:t>きょう</x:t></x:r></x:rt><x:rubyBase><x:r><x:t>東</x:t></x:r><x:r><x:rPr><x:b/><x:color x:val="A01030"/><x:rStyle x:val="Raised"/></x:rPr><x:t>京</x:t></x:r></x:rubyBase></x:ruby></x:r><x:fldSimple x:instr="PAGE"><x:r><x:t>999</x:t></x:r></x:fldSimple></x:p></x:hdr>"#
    ).into_bytes());
    package.parts.insert("word/styles.xml".into(), format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="character" w:styleId="Raised"><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style></w:styles>"#).into_bytes());
    let path = temp.0.join("ruby.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, number) in pages.iter().zip(["1", "2"]) {
        let glyph = |text| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == text => Some(g),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph("と").y < glyph("東").y);
        assert_eq!(glyph("と").color, [18, 96, 160]);
        assert_eq!(glyph("き").color, [160, 96, 18]);
        assert!((glyph("と").x - glyph("東").x).abs() < 0.1);
        assert_eq!(glyph("と").size, 3.);
        assert_eq!(glyph("き").size, 7.5);
        assert_eq!(glyph("京").color, [160, 16, 48]);
        assert_eq!(glyph("東").color, [48, 128, 32]);
        assert_eq!(glyph("東").size, 120.);
        assert!(glyph("京").weight.0 >= 600);
        assert!(glyph("京").y < glyph("東").y && glyph("京").size < glyph("東").size);
        assert!((glyph(number).y - glyph("東").y).abs() < 0.01);
    }
    use formats::word_headers::{self, Edit, Target, Variant};
    let mut edited = doc;
    assert!(
        word_headers::edit(
            &mut edited,
            Target {
                footer: false,
                variant: Variant::Default
            },
            0,
            Edit::RubyReading {
                selection: 0.."東京".len(),
                reading: "トウキョウ".into(),
                base: None,
            }
        )
        .unwrap()
    );
    assert!(
        word_headers::edit(
            &mut edited,
            Target {
                footer: false,
                variant: Variant::Default
            },
            0,
            Edit::Text("新東京〈ページ番号〉".into())
        )
        .unwrap()
    );
    assert!(
        word_headers::edit(
            &mut edited,
            Target {
                footer: false,
                variant: Variant::Default,
            },
            0,
            Edit::RubyReading {
                selection: 0.."新".len(),
                reading: "しん".into(),
                base: None,
            },
        )
        .unwrap()
    );
    formats::save(&mut edited, &path).unwrap();
    let edited = formats::open(&path).unwrap();
    let pages = layout::pages(&edited, &mut TextEngine::default()).unwrap();
    assert!(texts(&pages[0]).contains("新東京1"));
    assert!(texts(&pages[0]).contains("トウキョウ"));
    assert!(texts(&pages[0]).contains("しん"));

    let mut edited = edited;
    word_headers::edit(
        &mut edited,
        Target {
            footer: false,
            variant: Variant::Default,
        },
        0,
        Edit::RemoveRuby {
            selection: "新".len().."新東京".len(),
        },
    )
    .unwrap();
    formats::save(&mut edited, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!(texts(&pages[0]).contains("新東京1"));
    assert!(texts(&pages[0]).contains("しん"));
    assert!(!texts(&pages[0]).contains("トウキョウ"));
    let colors = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(g) if matches!(g.unicode.as_str(), "東" | "京") => Some(g.color),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(colors, [[48, 128, 32], [160, 16, 48]]);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(g) if g.unicode == "東" && g.size == 120.
    )));
}

#[test]
fn body_and_header_picture_color_change_use_remapped_word_theme() {
    use image::ImageEncoder;
    let temp = Temp::new();
    let wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
    let drawing = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let pic = "http://schemas.openxmlformats.org/drawingml/2006/picture";
    let image = format!(
        r#"<a:p xmlns:a="{W}" xmlns:z="{R}" xmlns:wp="{wp}" xmlns:d="{drawing}" xmlns:pic="{pic}"><a:r><a:drawing><wp:inline><wp:extent cx="254000" cy="127000"/><d:graphic><d:graphicData uri="{pic}"><pic:pic><pic:blipFill><d:blip z:embed="logo"><d:clrChange useA="0"><d:clrFrom><d:srgbClr val="FF0000"/></d:clrFrom><d:clrTo><d:schemeClr val="accent1"/></d:clrTo></d:clrChange></d:blip></pic:blipFill></pic:pic></d:graphicData></d:graphic></wp:inline></a:drawing></a:r></a:p>"#
    );
    let doc = fixture(
        &temp,
        "",
        r#"<a:clrSchemeMapping a:accent1="accent2"/>"#,
        &image,
    );
    let mut package = doc.package.as_deref().unwrap().clone();
    let mut rels = package.get("word/_rels/document.xml.rels").unwrap();
    for (id, kind, target) in [
        ("logo", "image", "media/theme.png"),
        ("theme", "theme", "custom/colors.xml"),
    ] {
        rels.push(
            rels.new_child("Relationship")
                .with("Id", id)
                .with("Type", &format!("{R}/{kind}"))
                .with("Target", target),
        );
    }
    package.put("word/_rels/document.xml.rels", &rels);
    package.parts.insert("word/custom/colors.xml".into(), format!(r#"<d:theme xmlns:d="{drawing}"><d:themeElements><d:clrScheme name="Theme"><d:accent1><d:srgbClr val="00FF00"/></d:accent1><d:accent2><d:srgbClr val="123456"/></d:accent2></d:clrScheme></d:themeElements></d:theme>"#).into_bytes());
    package.parts.insert(
        "word/parts/header0.xml".into(),
        format!(r#"<a:hdr xmlns:a="{W}">{image}</a:hdr>"#).into_bytes(),
    );
    package.parts.insert("word/parts/_rels/header0.xml.rels".into(), format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="logo" Type="{R}/image" Target="../media/theme.png"/></Relationships>"#).into_bytes());
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[255, 0, 0, 128], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    package
        .parts
        .insert("word/media/theme.png".into(), png.clone());
    formats::add_type(&mut package, "/word/media/theme.png", "image/png").unwrap();
    formats::add_type(
        &mut package,
        "/word/custom/colors.xml",
        "application/vnd.openxmlformats-officedocument.theme+xml",
    )
    .unwrap();
    let input = temp.0.join("theme-picture.docx");
    package.write(&input).unwrap();
    let mut doc = formats::open(&input).unwrap();
    let output = temp.0.join("theme-picture-saved.docx");
    formats::save(&mut doc, &output).unwrap();
    let doc = formats::open(&output).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let images: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Image { image, .. } => Some(image.pixels.as_slice()),
            _ => None,
        })
        .collect();
    assert_eq!(images, [&[0x12, 0x34, 0x56, 128]; 2]);
    assert_eq!(
        Package::read(&output).unwrap().parts["word/media/theme.png"],
        png
    );
}

fn three() -> String {
    (1..=3)
        .map(|i| paragraph(&format!("BODY{i}"), true))
        .collect()
}

#[test]
fn inline_body_picture_reserves_space_and_keeps_effects_after_save() {
    use image::ImageEncoder;
    let temp = Temp::new();
    let wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
    let drawing = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let pic = "http://schemas.openxmlformats.org/drawingml/2006/picture";
    let image_paragraph = format!(
        r#"<a:p xmlns:wp="{wp}" xmlns:d="{drawing}" xmlns:pic="{pic}"><a:pPr><a:jc a:val="center"/></a:pPr><a:r><a:drawing><wp:inline><wp:extent cx="508000" cy="381000"/><d:graphic><d:graphicData uri="{pic}"><pic:pic><pic:blipFill><d:blip z:embed="bodyPic"><d:alphaInv/></d:blip><d:srcRect l="50%"/></pic:blipFill></pic:pic></d:graphicData></d:graphic></wp:inline></a:drawing></a:r></a:p>"#
    );
    let mixed = image_paragraph
        .replace(
            "<a:r><a:drawing>",
            "<a:r><a:t>甲</a:t></a:r><a:r><a:drawing>",
        )
        .replace(
            "</a:drawing></a:r>",
            "</a:drawing></a:r><a:r><a:rPr><a:vanish/></a:rPr><a:t>秘</a:t></a:r><a:r><a:t>乙</a:t></a:r>",
        );
    let body = paragraph("BEFORE", false) + &image_paragraph + &paragraph("AFTER", false) + &mixed;
    let original = fixture(&temp, "", "", &body);
    let mut package = original.package.as_deref().unwrap().clone();
    let rel_path = "word/_rels/document.xml.rels";
    let mut rels = package.get(rel_path).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "bodyPic")
            .with("Type", &format!("{R}/image"))
            .with("Target", "media/body.png"),
    );
    package.put(rel_path, &rels);
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[255, 0, 0, 255, 12, 34, 56, 64],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    package
        .parts
        .insert("word/media/body.png".into(), png.clone());
    formats::add_type(&mut package, "/word/media/body.png", "image/png").unwrap();
    let path = temp.0.join("body.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let check = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let page = &pages[0];
        assert!(!texts(page).contains('秘'));
        let (x, y, w, h, image) = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image {
                    x, y, w, h, image, ..
                } => Some((*x, *y, *w, *h, image)),
                _ => None,
            })
            .unwrap();
        assert_eq!([x, w, h], [110., 40., 30.]);
        assert_eq!(image.pixels, [12, 34, 56, 191]);
        let glyph_y = |character| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph_y("B") < y && glyph_y("A") > y + h);
        let second = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Image { x, y, w, h, .. } => Some((*x, *y, *w, *h)),
                _ => None,
            })
            .nth(1)
            .unwrap();
        let glyph_x = |character| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph_x("甲") < second.0 && glyph_x("乙") >= second.0 + second.2 - 0.02);
        assert!((glyph_y("甲") - (second.1 + second.3)).abs() < 0.02);
        assert!((glyph_y("乙") - glyph_y("甲")).abs() < 0.02);
    };
    check(&doc);
    let saved = temp.0.join("body-saved.docx");
    formats::save(&mut doc, &saved).unwrap();
    check(&formats::open(&saved).unwrap());
    assert_eq!(
        Package::read(&saved).unwrap().parts["word/media/body.png"],
        png
    );
    let body_image = image_paragraph
        .replace("508000", "1270000")
        .replace(r#"<a:jc a:val="center"/>"#, "");
    let table = format!(
        r#"<a:tbl><a:tblPr><a:tblW a:type="auto" a:w="0"/><a:tblLayout a:type="autofit"/></a:tblPr><a:tblGrid><a:gridCol a:w="600"/><a:gridCol a:w="600"/></a:tblGrid><a:tr><a:tc>{body_image}</a:tc><a:tc>{}</a:tc></a:tr></a:tbl>"#,
        paragraph("右", false)
    );
    let source = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap();
    let source = source.replacen(&image_paragraph, &table, 1);
    package
        .parts
        .insert("word/document.xml".into(), source.into_bytes());
    let table_path = temp.0.join("body-table.docx");
    package.write(&table_path).unwrap();
    let table_doc = formats::open(&table_path).unwrap();
    let pages = layout::pages(&table_doc, &mut TextEngine::default()).unwrap();
    let image_right = pages
        .iter()
        .flat_map(|page| &page.draws)
        .find_map(|draw| match draw {
            Draw::Image { x, w, .. } if *w == 100. => Some(x + w),
            _ => None,
        })
        .unwrap();
    let neighbor = pages
        .iter()
        .flat_map(|page| &page.draws)
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "右" => Some(glyph.x),
            _ => None,
        })
        .unwrap();
    assert!(neighbor >= image_right, "{neighbor} < {image_right}");

    let anchored = |behind, x: u32| {
        image_paragraph
            .replace("<wp:inline>", &format!(
                r#"<wp:anchor simplePos="1" behindDoc="{behind}" relativeHeight="{x}"><wp:simplePos x="{x}" y="635000"/><wp:wrapNone/>"#))
            .replace("</wp:inline>", "</wp:anchor>")
    };
    let mut floating = anchored(0, 762000).replace("<a:pPr>", "<a:pPr><a:pageBreakBefore/>");
    let behind = anchored(1, 381000);
    let behind_run = &behind[behind.find("<a:r>").unwrap()..behind.rfind("</a:p>").unwrap()];
    let first_end = floating.rfind("</a:p>").unwrap();
    floating.insert_str(first_end, &format!("{behind_run}<a:r><a:t>錨</a:t></a:r>"));
    let body = paragraph("FIRST", false) + &floating;
    let float_doc = fixture(&temp, "", "", &body);
    package.parts.insert(
        "word/document.xml".into(),
        float_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    let float_path = temp.0.join("floating-body.docx");
    package.write(&float_path).unwrap();
    let floating = formats::open(&float_path).unwrap();
    let pages = layout::pages(&floating, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. }))
    );
    let draws = &pages[1].draws;
    let picture = |expected_x| {
        draws.iter().position(|draw| matches!(draw,
        Draw::Image { x, y, image, .. } if [*x, *y] == [expected_x, 50.] && image.pixels == [12, 34, 56, 191]
    )).unwrap()
    };
    let text = draws
        .iter()
        .position(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "錨"))
        .unwrap();
    assert!(picture(30.) < text && text < picture(60.));

    let body = body
        .replace(r#"simplePos="1""#, r#"simplePos="0""#)
        .replacen("<a:r><a:drawing>", r#"<a:r><a:br a:type="column"/></a:r><a:r><a:drawing>"#, 1)
        .replace(r#"<wp:simplePos x="762000" y="635000"/>"#,
            r#"<wp:positionH relativeFrom="column"><wp:align>center</wp:align></wp:positionH><wp:positionV relativeFrom="margin"><wp:posOffset>63500</wp:posOffset></wp:positionV>"#)
        .replace(r#"<wp:simplePos x="381000" y="635000"/>"#,
            r#"<wp:positionH relativeFrom="margin"><wp:align>right</wp:align></wp:positionH><wp:positionV relativeFrom="margin"><wp:posOffset>63500</wp:posOffset></wp:positionV>"#);
    let with_columns = fixture(
        &temp,
        r#"<a:cols a:num="2" a:space="400"/>"#,
        "<a:mirrorMargins/>",
        &body,
    );
    let source = with_columns.package.as_ref().unwrap();
    let xml = String::from_utf8(source.parts["word/document.xml"].clone())
        .unwrap()
        .replace(
            r#"a:left="600" a:right="600""#,
            r#"a:left="800" a:right="400""#,
        );
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert(
        "word/options.xml".into(),
        source.parts["word/options.xml"].clone(),
    );
    let columns_path = temp.0.join("floating-columns.docx");
    package.write(&columns_path).unwrap();
    let doc = formats::open(&columns_path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    let positions: Vec<_> = pages[1]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Image { x, y, .. } => Some([*x, *y]),
            _ => None,
        })
        .collect();
    assert_eq!(positions, [[180., 35.], [155., 35.]]);

    let local = anchored(0, 762000)
        .replace(r#"simplePos="1""#, r#"simplePos="0""#)
        .replace(r#"<wp:simplePos x="762000" y="635000"/>"#,
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>762000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>63500</wp:posOffset></wp:positionV>"#)
        .replace("</a:p>", "<a:r><a:t>錨</a:t></a:r></a:p>");
    let body = paragraph("FIRST", false) + &local;
    let mut positions = Vec::new();
    for (name, flags) in [("top", ""), ("bottom", r#"<a:vAlign a:val="bottom"/>"#)] {
        let fixture = fixture(&temp, flags, "", &body);
        package.parts.insert(
            "word/document.xml".into(),
            fixture.package.as_ref().unwrap().parts["word/document.xml"].clone(),
        );
        let path = temp.0.join(format!("paragraph-anchor-{name}.docx"));
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let draws = &pages[0].draws;
        let y = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image { x, y, .. } if *x == 60. => Some(*y),
                _ => None,
            })
            .unwrap();
        let text = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "錨" => Some(glyph.y),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            draws
                .iter()
                .filter(|draw| matches!(draw, Draw::Image { .. }))
                .count(),
            1
        );
        positions.push((y, text));
    }
    let [(top_image, top_text), (bottom_image, bottom_text)] = positions.as_slice() else {
        panic!()
    };
    assert!(bottom_image - top_image > 30.);
    assert!(((bottom_image - top_image) - (bottom_text - top_text)).abs() < 0.02);

    let leading = "<a:r><a:t>前</a:t><a:br/></a:r>".repeat(10);
    let line_anchor = local
        .replace(r#"relativeFrom="paragraph""#, r#"relativeFrom="line""#)
        .replace(
            "<a:pPr>",
            r#"<a:pPr><a:spacing a:after="0" a:line="400" a:lineRule="exact"/>"#,
        )
        .replace("<a:r><a:drawing>", &format!("{leading}<a:r><a:drawing>"));
    let doc = fixture(&temp, "", "", &line_anchor);
    package.parts.insert(
        "word/document.xml".into(),
        doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    let path = temp.0.join("line-anchor.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. }))
    );
    assert!(pages[1].draws.iter().any(|draw| matches!(draw,
        Draw::Image { x, y, .. } if [*x, *y] == [60., 75.]
    )));

    let character_anchor = line_anchor
        .replace(
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>762000</wp:posOffset>"#,
            r#"<wp:positionH relativeFrom="character"><wp:posOffset>63500</wp:posOffset>"#,
        )
        .replace(
            "<a:r><a:drawing>",
            "<a:r><a:t>甲</a:t></a:r><a:r><a:drawing>",
        );
    let doc = fixture(&temp, "", "", &character_anchor);
    package.parts.insert(
        "word/document.xml".into(),
        doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    let path = temp.0.join("character-anchor.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    let draws = &pages[1].draws;
    let anchor_x = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.unicode == "錨" => Some(glyph.x),
            _ => None,
        })
        .unwrap();
    assert!(draws.iter().any(|draw| matches!(draw,
        Draw::Image { x, y, .. } if (*x - anchor_x - 5.).abs() < 0.02 && *y == 75.
    )));
    assert!(
        !draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "\u{fffc}"))
    );

    let wrap = local.replace(
        "<wp:wrapNone/>",
        r#"<wp:wrapTopAndBottom distT="63500" distB="88900"/>"#,
    );
    let mut wrapped_positions = Vec::new();
    for (name, body) in [("no-wrap", local), ("wrap", wrap)] {
        let doc = fixture(&temp, "", "", &body);
        package.parts.insert(
            "word/document.xml".into(),
            doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
        );
        let path = temp.0.join(format!("body-{name}.docx"));
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let draws = &pages[0].draws;
        let image = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image { x, y, h, .. } if *x == 60. => Some([*y, *h]),
                _ => None,
            })
            .unwrap();
        let glyph = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "錨" => Some(glyph.y),
                _ => None,
            })
            .unwrap();
        wrapped_positions.push((image, glyph));
    }
    assert_eq!(wrapped_positions[0].0, [35., 30.]);
    assert_eq!(wrapped_positions[1].0, wrapped_positions[0].0);
    assert!((wrapped_positions[1].1 - wrapped_positions[0].1 - 42.).abs() < 0.02);

    let mut cell_body = anchored(0, 254000);
    let back = anchored(1, 127000);
    let back_run = &back[back.find("<a:r>").unwrap()..back.rfind("</a:p>").unwrap()];
    let end = cell_body.rfind("</a:p>").unwrap();
    cell_body.insert_str(end, &format!("{back_run}<a:r><a:t>表</a:t></a:r>"));
    let cell_body = cell_body.replace("<wp:anchor ", "<wp:anchor layoutInCell=\"1\" ");
    let body = format!(
        r#"<a:tbl><a:tblPr><a:tblW a:w="2000" a:type="dxa"/></a:tblPr><a:tblGrid><a:gridCol a:w="2000"/></a:tblGrid><a:tr><a:trPr><a:trHeight a:val="1800" a:hRule="exact"/></a:trPr><a:tc>{cell_body}</a:tc></a:tr></a:tbl>"#
    );
    let doc = fixture(&temp, "", "", &body);
    package.parts.insert(
        "word/document.xml".into(),
        doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    let path = temp.0.join("cell-floating.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let saved = temp.0.join("cell-floating-saved.docx");
    formats::save(&mut doc, &saved).unwrap();
    let doc = formats::open(&saved).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    let images: Vec<_> = draws
        .iter()
        .enumerate()
        .filter_map(|(index, draw)| match draw {
            Draw::Image { x, y, image, .. } if image.pixels == [12, 34, 56, 191] => {
                Some((index, *x, *y))
            }
            _ => None,
        })
        .collect();
    let [(behind, left, top), (front, right, front_top)] = images.as_slice() else {
        panic!("{images:?}")
    };
    let text = draws
        .iter()
        .position(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "表"))
        .unwrap();
    assert!(*behind < text && text < *front);
    assert!((right - left - 10.).abs() < 0.02);
    assert_eq!(top, front_top);

    let vertical_body = body
        .replace(
            "<a:tc>",
            r#"<a:tc><a:tcPr><a:textDirection a:val="tbRl"/></a:tcPr>"#,
        )
        .replace("<a:t>表</a:t>", "<a:t>錨表</a:t>");
    let vertical_doc = fixture(&temp, "", "", &vertical_body);
    package.parts.insert(
        "word/document.xml".into(),
        vertical_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let vertical_doc = formats::open(&path).unwrap();
    let vertical_pages = layout::pages(&vertical_doc, &mut TextEngine::default()).unwrap();
    let vertical_draws = &vertical_pages[0].draws;
    let positions = vertical_draws
        .iter()
        .enumerate()
        .filter_map(|(index, draw)| match draw {
            Draw::Image { x, y, image, .. } if image.pixels == [12, 34, 56, 191] => {
                Some((index, *x, *y))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(behind, x1, y1), (front, x2, y2)] = positions.as_slice() else {
        panic!("{positions:?}")
    };
    let glyph = |text: &str| {
        vertical_draws
            .iter()
            .enumerate()
            .find_map(|(index, draw)| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some((index, glyph)),
                _ => None,
            })
            .unwrap()
    };
    let (text, last) = glyph("表");
    let (_, first) = glyph("錨");
    assert!(*behind < text && text < *front);
    assert!(last.y > first.y);
    assert_eq!(
        [*x1, *y1, *x2, *y2],
        [images[0].1, images[0].2, images[1].1, images[1].2]
    );

    let autofit_body = vertical_body
        .replace(
            r#"<a:tblW a:w="2000" a:type="dxa"/>"#,
            r#"<a:tblLayout a:type="autofit"/><a:tblCellMar><a:left a:w="0" a:type="dxa"/><a:right a:w="0" a:type="dxa"/></a:tblCellMar>"#,
        )
        .replace("</a:p></a:tc>", &format!("</a:p>{}</a:tc>", paragraph("次", false)));
    let autofit_doc = fixture(&temp, "", "", &autofit_body);
    package.parts.insert(
        "word/document.xml".into(),
        autofit_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let autofit_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&autofit_doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Clip {
            x: 30.,
            w: 60.,
            h: 90.,
            ..
        }
    )));
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { x: 50., w: 40., .. }))
    );

    let auto_height_body = autofit_body.replace(
        r#"<a:trPr><a:trHeight a:val="1800" a:hRule="exact"/></a:trPr>"#,
        "",
    ) + &paragraph("後", false);
    let auto_height_doc = fixture(&temp, "", "", &auto_height_body);
    package.parts.insert(
        "word/document.xml".into(),
        auto_height_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let auto_height_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&auto_height_doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Clip {
            x: 30.,
            y: 30.,
            w: 60.,
            h: 80.
        }
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph) if glyph.unicode == "後" && glyph.y > 110.
    )));

    let facing_table = body
        .replace(&back_run.replace("<wp:anchor ", "<wp:anchor layoutInCell=\"1\" "), "")
        .replacen(r#"simplePos="1""#, r#"simplePos="0""#, 1)
        .replace(
            r#"<wp:simplePos x="254000" y="635000"/>"#,
            r#"<wp:positionH relativeFrom="margin"><wp:align>inside</wp:align></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>635000</wp:posOffset></wp:positionV>"#,
        );
    let repeating_table = facing_table
        .replace(r#"<a:trHeight a:val="1800" a:hRule="exact"/>"#, r#"<a:trHeight a:val="800" a:hRule="exact"/><a:tblHeader/>"#)
        .replace("<wp:posOffset>635000</wp:posOffset>", "<wp:posOffset>63500</wp:posOffset>")
        .replace("</a:tbl>", r#"<a:tr><a:trPr><a:trHeight a:val="1800" a:hRule="exact"/></a:trPr><a:tc><a:p><a:r><a:t>行一</a:t></a:r></a:p></a:tc></a:tr><a:tr><a:trPr><a:trHeight a:val="1800" a:hRule="exact"/></a:trPr><a:tc><a:p><a:r><a:t>行二</a:t></a:r></a:p></a:tc></a:tr></a:tbl>"#);
    let facing_body = format!(
        r#"{facing_table}<a:p><a:pPr><a:sectPr><a:pgSz a:w="5200" a:h="4400"/><a:pgMar a:top="600" a:bottom="600" a:left="600" a:right="600"/></a:sectPr></a:pPr><a:r><a:t>区切り</a:t></a:r></a:p>{repeating_table}"#
    );
    let facing_doc = fixture(&temp, "", "<a:mirrorMargins/>", &facing_body);
    package.parts.insert(
        "word/document.xml".into(),
        facing_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.parts.insert(
        "word/options.xml".into(),
        facing_doc.package.as_ref().unwrap().parts["word/options.xml"].clone(),
    );
    package.write(&path).unwrap();
    let facing_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&facing_doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    for (page, (expected_offset, row_height)) in
        pages.iter().zip([(0., 90.), (60., 40.), (0., 40.)])
    {
        let left = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Clip { x, w: 100., h, .. } if *h == row_height => Some(*x),
                _ => None,
            })
            .unwrap();
        let image_x = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image { x, w: 40., .. } => Some(*x),
                _ => None,
            })
            .unwrap();
        assert!((image_x - left - expected_offset).abs() < 0.02);
    }
    package.parts.insert(
        "word/options.xml".into(),
        vertical_doc.package.as_ref().unwrap().parts["word/options.xml"].clone(),
    );

    let character_autofit_body = autofit_body
        .replace(r#"<a:textDirection a:val="tbRl"/>"#, "")
        .replace(r#"<a:jc a:val="center"/>"#, "")
        .replacen("<a:r><a:drawing>", "<a:r><a:t>前</a:t></a:r><a:r><a:drawing>", 1)
        .replacen(r#"simplePos="1""#, r#"simplePos="0""#, 1)
        .replace(
            r#"<wp:simplePos x="254000" y="635000"/>"#,
            r#"<wp:positionH relativeFrom="character"><wp:posOffset>254000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>635000</wp:posOffset></wp:positionV>"#,
        );
    let character_doc = fixture(&temp, "", "", &character_autofit_body);
    package.parts.insert(
        "word/document.xml".into(),
        character_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let character_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&character_doc, &mut TextEngine::default()).unwrap();
    let image_right = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Image { x, w, .. } => Some(x + w),
            _ => None,
        })
        .fold(0_f32, f32::max);
    assert!(image_right > 90.);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Clip { x: 30., w, h: 90., .. } if (30. + w - image_right).abs() < 0.02
    )));

    let vertical_character_body = character_autofit_body
        .replace(
            "<a:tcPr></a:tcPr>",
            r#"<a:tcPr><a:textDirection a:val="tbRl"/></a:tcPr>"#,
        )
        .replace(
            r#"<a:tblLayout a:type="autofit"/>"#,
            r#"<a:tblW a:type="dxa" a:w="2000"/>"#,
        )
        .replace(
            r#"<wp:positionV relativeFrom="page"><wp:posOffset>635000</wp:posOffset>"#,
            r#"<wp:positionV relativeFrom="line"><wp:posOffset>0</wp:posOffset>"#,
        );
    let vertical_character_doc = fixture(&temp, "", "", &vertical_character_body);
    package.parts.insert(
        "word/document.xml".into(),
        vertical_character_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let vertical_character_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&vertical_character_doc, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    let glyph = |text: &str| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph("前").y < glyph("錨").y);
    assert!(draws.iter().any(|draw| matches!(
        draw, Draw::Image { x, y, w: 40., rotation: 0., .. }
        if (x - 90.).abs() < 0.02 && *y > glyph("錨").y + 5.
    )));

    let two_columns = vertical_character_body.replace(
        "<a:r><a:t>前</a:t></a:r>",
        "<a:r><a:t>一</a:t><a:br/></a:r><a:r><a:t>前</a:t></a:r>",
    );
    let mut anchor_position = |frame| {
        let body = two_columns.replace(
            r#"relativeFrom="line""#,
            &format!(r#"relativeFrom="{frame}""#),
        );
        let doc = fixture(&temp, "", "", &body);
        package.parts.insert(
            "word/document.xml".into(),
            doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
        );
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image {
                    x,
                    y,
                    w: 40.,
                    rotation: 0.,
                    ..
                } if *y < 75. => Some([*x, *y]),
                _ => None,
            })
            .unwrap()
    };
    let line = anchor_position("line");
    let paragraph_anchor = anchor_position("paragraph");
    assert!(
        paragraph_anchor[0] - line[0] > 8.,
        "{line:?} {paragraph_anchor:?}"
    );
    assert!((paragraph_anchor[1] - line[1]).abs() < 0.02);

    let auto_vertical_character_body = vertical_character_body
        .replace(
            r#"<a:trPr><a:trHeight a:val="1800" a:hRule="exact"/></a:trPr>"#,
            "",
        )
        .replace(
            &back_run.replace("<wp:anchor ", "<wp:anchor layoutInCell=\"1\" "),
            "",
        )
        + &paragraph("続き", false);
    let auto_vertical_doc = fixture(&temp, "", "", &auto_vertical_character_body);
    package.parts.insert(
        "word/document.xml".into(),
        auto_vertical_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let auto_vertical_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&auto_vertical_doc, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    let cell_bottom = draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Clip {
                x: 30.,
                y: 30.,
                w: 100.,
                h,
            } if (55. ..80.).contains(h) => Some(30. + h),
            _ => None,
        })
        .unwrap();
    assert!(draws.iter().any(|draw| matches!(
        draw, Draw::Image { x: 90., y, h: 30., .. } if (y + 30. - cell_bottom).abs() < 0.1
    )));
    assert!(draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph) if glyph.unicode == "続" && glyph.y > cell_bottom
    )));

    let auto_vertical_width_body = auto_vertical_character_body
        .replace(
            r#"<a:tblW a:type="dxa" a:w="2000"/>"#,
            r#"<a:tblLayout a:type="autofit"/>"#,
        )
        .replace(&paragraph("次", false), "")
        .replace(
            "<a:pPr></a:pPr>",
            r#"<a:pPr><a:spacing a:before="0" a:after="0"/></a:pPr>"#,
        )
        .replace(
            "<wp:posOffset>0</wp:posOffset>",
            "<wp:posOffset>101600</wp:posOffset>",
        );
    let auto_vertical_width_doc = fixture(&temp, "", "", &auto_vertical_width_body);
    package.parts.insert(
        "word/document.xml".into(),
        auto_vertical_width_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let auto_vertical_width_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&auto_vertical_width_doc, &mut TextEngine::default()).unwrap();
    let draws = &pages[0].draws;
    assert!(draws.iter().any(|draw| matches!(
        draw,
        Draw::Clip {
            x: 30.,
            y: 30.,
            w: 48.,
            ..
        }
    )));
    assert!(draws.iter().any(|draw| matches!(
        draw,
        Draw::Image {
            x: 30.,
            w: 40.,
            rotation: 0.,
            ..
        }
    )));

    let body = body
        .replace(r#"<a:trPr><a:trHeight a:val="1800" a:hRule="exact"/></a:trPr>"#, "")
        .replace(&back_run.replace("<wp:anchor ", "<wp:anchor layoutInCell=\"1\" "), "")
        .replacen(r#"simplePos="1""#, r#"simplePos="0""#, 1)
        .replace(r#"<wp:simplePos x="254000" y="635000"/>"#,
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>254000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>63500</wp:posOffset></wp:positionV>"#)
        + &paragraph("下", false);
    let wrap = body.replacen(
        "<wp:wrapNone/>",
        r#"<wp:wrapTopAndBottom distT="63500" distB="88900"/>"#,
        1,
    );
    let line_anchored = body
        .replace(
            r#"<wp:positionV relativeFrom="paragraph">"#,
            r#"<wp:positionV relativeFrom="line">"#,
        )
        .replace(
            "<a:tc>",
            r#"<a:tc><a:tcPr><a:vAlign a:val="bottom"/></a:tcPr>"#,
        );
    let mut text_positions = Vec::new();
    for (name, body) in [
        ("cell-no-wrap", body),
        ("cell-wrap", wrap),
        ("cell-line-anchor", line_anchored),
    ] {
        let doc = fixture(&temp, "", "", &body);
        package.parts.insert(
            "word/document.xml".into(),
            doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
        );
        let path = temp.0.join(format!("{name}.docx"));
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let y = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        };
        let image_bottom = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image { y, h, image, .. } if image.pixels == [12, 34, 56, 191] => Some(y + h),
                _ => None,
            })
            .unwrap();
        let cell_bottom = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Clip {
                    x: 30.,
                    y: 30.,
                    w: 100.,
                    h,
                } => Some(30. + h),
                _ => None,
            })
            .unwrap();
        assert!(
            image_bottom <= cell_bottom + 0.02,
            "{name}: {image_bottom} exceeds {cell_bottom}"
        );
        assert!(y("下") > cell_bottom);
        text_positions.push([y("表"), y("下")]);
    }
    assert!((text_positions[1][0] - text_positions[0][0] - 42.).abs() < 0.02);
    assert!(text_positions[1][1] > text_positions[0][1]);

    let clipped_body = autofit_body
        .replace(
            r#"<a:trPr><a:trHeight a:val="1800" a:hRule="exact"/></a:trPr>"#,
            "",
        )
        .replace(r#"<a:textDirection a:val="tbRl"/>"#, "")
        .replace(&paragraph("次", false), "")
        .replace(
            &back_run.replace("<wp:anchor ", "<wp:anchor layoutInCell=\"1\" "),
            "",
        )
        .replace(
            r#"<wp:simplePos x="254000" y="635000"/>"#,
            r#"<wp:simplePos x="-127000" y="-63500"/>"#,
        )
        .replace("<a:t>錨表</a:t>", "<a:t>表</a:t>");
    let clipped_doc = fixture(&temp, "", "", &clipped_body);
    package.parts.insert(
        "word/document.xml".into(),
        clipped_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let clipped_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&clipped_doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Clip {
            x: 30.,
            y: 30.,
            w: 30.,
            h: 25.
        }
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Image {
            x: 20.,
            y: 25.,
            w: 40.,
            h: 30.,
            ..
        }
    )));

    let rotated = anchored(0, 254000)
        .replace("<wp:anchor ", r#"<wp:anchor layoutInCell="1" "#)
        .replace(r#"y="635000""#, r#"y="1651000""#)
        .replace(r#"cx="508000" cy="381000""#, r#"cx="1016000" cy="254000""#)
        .replace(
            "</pic:pic>",
            r#"<pic:spPr><d:xfrm rot="5400000"/></pic:spPr></pic:pic>"#,
        )
        .replace("</a:p>", "<a:r><a:t>基</a:t></a:r></a:p>");
    let lines: String = (0..12)
        .map(|index| paragraph(&format!("行{index}"), false))
        .collect();
    let split_body = format!(
        r#"<a:tbl><a:tblPr><a:tblW a:w="2000" a:type="dxa"/></a:tblPr><a:tblGrid><a:gridCol a:w="2000"/></a:tblGrid><a:tr><a:tc>{rotated}{lines}</a:tc></a:tr></a:tbl>"#
    );
    let split_doc = fixture(&temp, "", "", &split_body);
    package.parts.insert(
        "word/document.xml".into(),
        split_doc.package.as_ref().unwrap().parts["word/document.xml"].clone(),
    );
    package.write(&path).unwrap();
    let split_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&split_doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for page in &pages {
        assert!(page.draws.iter().any(|draw| matches!(
            draw,
            Draw::Image {
                rotation: 90.,
                w: 80.,
                h: 20.,
                ..
            }
        )));
    }
}

#[test]
fn page_variants_fields_and_rich_formatting_survive_body_edits_and_save() {
    let temp = Temp::new();
    let mut doc = fixture(
        &temp,
        r#"<a:titlePg/><a:pgNumType a:start="2"/>"#,
        "<a:evenAndOddHeaders/>",
        &three(),
    );
    let mut engine = TextEngine::default();
    let original = doc.package.as_ref().unwrap().parts.clone();
    for pass in 0..3 {
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 3);
        for (index, variant) in [1, 0, 2].iter().enumerate() {
            let text = texts(&pages[index]);
            assert!(
                text.contains(&format!("H{variant} Tiếng Việt {} / 3", index + 2)),
                "{text:?}"
            );
            assert!(
                text.contains(&format!("F{variant} Tiếng Việt {} / 3", index + 2)),
                "{text:?}"
            );
            assert!(text.contains(&format!("BODY{}", index + 1)));
            assert!(!text.contains("999"));
            let red = pages[index]
                .draws
                .iter()
                .filter_map(|d| {
                    if let Draw::Glyph(g) = d {
                        Some(g)
                    } else {
                        None
                    }
                })
                .filter(|g| g.color == [204, 34, 51])
                .collect::<Vec<_>>();
            assert_eq!(red.len(), 2);
            assert!(red.iter().all(|g| (g.size - 12.).abs() < 0.001));
            let body = pages[index]
                .draws
                .iter()
                .filter_map(|d| {
                    if let Draw::Glyph(g) = d {
                        Some(g)
                    } else {
                        None
                    }
                })
                .find(|g| g.unicode == "B")
                .unwrap();
            assert!(red[0].y < body.y && red[1].y > body.y);
        }
        if pass < 2 {
            if let Content::Text(p) = &mut doc.content {
                p[0].text = format!("BODY1 edited {pass}");
            }
            let path = temp.0.join(format!("saved-{pass}.docx"));
            formats::save(&mut doc, &path).unwrap();
            let saved = Package::read(&path).unwrap();
            for (name, data) in &original {
                if name.starts_with("word/parts/")
                    || name == "word/options.xml"
                    || name == "word/_rels/document.xml.rels"
                {
                    assert_eq!(saved.parts[name], *data);
                }
            }
            doc = formats::open(&path).unwrap();
        }
    }
    let pdf = temp.0.join("headers.pdf");
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let report = wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    assert_eq!(report, 0);
}

#[test]
fn vertical_justification_distributes_each_column_independently() {
    let temp = Temp::new();
    let body = paragraph("甲", false)
        + &paragraph(r#"乙</a:t><a:br a:type="column"/><a:t>"#, false)
        + &paragraph("丙", false)
        + &paragraph("丁", false)
        + &paragraph("戊", false);
    let doc = fixture(
        &temp,
        r#"<a:cols a:num="2" a:space="400" a:sep="1"/><a:vAlign a:val="both"/>"#,
        "",
        &body,
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let positions = ["甲", "乙", "丙", "丁", "戊"].map(|label| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == label => Some((g.x, g.y)),
                _ => None,
            })
            .unwrap()
    });
    let [left_top, left_bottom, right_top, right_middle, right_bottom] = positions;
    assert_eq!((left_top.0, right_top.0), (30., 140.));
    assert!((left_top.1 - right_top.1).abs() < 0.05);
    assert!((left_bottom.1 - right_bottom.1).abs() < 0.05);
    assert!((right_middle.1 - (right_top.1 + right_bottom.1) / 2.).abs() < 0.05);
    assert!((left_bottom.1 - left_top.1 - 140.).abs() < 0.05);
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Line { x, x2, y, y2, .. } if *x == 130. && x == x2 && *y == 30. && *y2 == 190.
    )));
}

#[test]
fn vertical_justification_adds_space_between_paragraphs_only() {
    let temp = Temp::new();
    let body = paragraph("甲</a:t><a:br/><a:t>乙", false)
        + &paragraph("丙", false)
        + &paragraph("丁", false);
    let mut engine = TextEngine::default();
    let positions = |align, engine: &mut TextEngine| {
        let doc = fixture(&temp, &format!(r#"<a:vAlign a:val="{align}"/>"#), "", &body);
        let pages = layout::pages(&doc, engine).unwrap();
        assert_eq!(pages.len(), 1);
        ["甲", "乙", "丙", "丁", "H", "F"].map(|label| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == label => Some(g.y),
                    _ => None,
                })
                .unwrap()
        })
    };
    let top = positions("top", &mut engine);
    let justified = positions("both", &mut engine);
    for ((actual, base), shift) in justified
        .into_iter()
        .zip(top)
        .zip([0., 0., 40., 80., 0., 0.])
    {
        assert!(
            (actual - base - shift).abs() < 0.05,
            "{actual} vs {base} + {shift}"
        );
    }
}

#[test]
fn page_vertical_alignment_moves_only_the_body() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let mut baseline = None;
    for (align, shift) in [("top", 0.), ("center", 70.), ("bottom", 140.)] {
        let doc = fixture(
            &temp,
            &format!(r#"<a:vAlign a:val="{align}"/>"#),
            "",
            &paragraph("甲", false),
        );
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        let y = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == text => Some(g.y),
                    _ => None,
                })
                .unwrap()
        };
        let current = (y("甲"), y("H"), y("F"));
        let base = *baseline.get_or_insert(current);
        assert!(
            (current.0 - base.0 - shift).abs() < 0.05,
            "{current:?} vs {base:?}"
        );
        assert_eq!((current.1, current.2), (base.1, base.2));
    }
}

#[test]
fn body_line_numbers_respect_suppression_interval_and_page_restart() {
    let temp = Temp::new();
    let body = paragraph("甲", false)
        + r#"<a:p><a:pPr><a:suppressLineNumbers/></a:pPr><a:r><a:t>乙</a:t></a:r></a:p>"#
        + &paragraph("丙", false)
        + &paragraph("丁", true);
    for (restart, next) in [("newPage", "2"), ("continuous", "4")] {
        let doc = fixture(
            &temp,
            &format!(
                r#"<a:lnNumType a:start="1" a:countBy="2" a:distance="120" a:restart="{restart}"/>"#
            ),
            "",
            &body,
        );
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for (page, (label, expected)) in pages.iter().zip([("甲", "2"), ("丁", next)]) {
            let baseline = page
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == label => Some(g.y),
                    _ => None,
                })
                .unwrap();
            let numbers = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(g)
                        if g.x < 30. && g.unicode.chars().all(|ch| ch.is_ascii_digit()) =>
                    {
                        Some(g)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(numbers.len(), 1);
            assert_eq!(numbers[0].unicode, expected);
            assert!((numbers[0].y - baseline).abs() < 0.05);
            assert!((numbers[0].x + numbers[0].advance - 24.).abs() < 0.05);
        }
    }
}

#[test]
fn page_borders_respect_reference_frame_visibility_and_layer() {
    let temp = Temp::new();
    let body = paragraph("BODY", false) + &paragraph("BODY", true);
    for (properties, visible, expected, front) in [
        (
            r#"<a:pgBorders a:offsetFrom="page" a:display="firstPage" a:zOrder="back"><a:top a:val="single" a:sz="8" a:space="12" a:color="123456"/><a:left a:val="single" a:space="14"/><a:right a:val="single" a:space="16"/></a:pgBorders>"#,
            0,
            (14., 12., 244., 12.),
            false,
        ),
        (
            r#"<a:pgBorders a:offsetFrom="text" a:display="notFirstPage" a:zOrder="front"><a:bottom a:val="single" a:sz="8" a:space="9" a:color="ffffff" a:themeColor="accent1"/></a:pgBorders>"#,
            1,
            (30., 199., 230., 199.),
            true,
        ),
    ] {
        let mut doc = fixture(&temp, properties, "", &body);
        if front {
            let mut package = doc.package.as_deref().unwrap().clone();
            package.parts.insert("word/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme><a:accent1><a:srgbClr val="123456"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#.to_vec());
            let path = temp.0.join("themed-page-borders.docx");
            package.write(&path).unwrap();
            doc = formats::open(&path).unwrap();
        }
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let find = |page: &layout::Page| {
            page.draws
                .iter()
                .enumerate()
                .find_map(|(i, draw)| match draw {
                    Draw::Line {
                        x,
                        y,
                        x2,
                        y2,
                        width,
                        color: [18, 52, 86],
                    } => {
                        assert_eq!(*width, 1.);
                        Some((i, (x.min(*x2), *y, x.max(*x2), *y2)))
                    }
                    _ => None,
                })
        };
        let (index, geometry) = find(&pages[visible]).unwrap();
        assert_eq!(geometry, expected);
        assert!(find(&pages[1 - visible]).is_none());
        let body = pages[visible]
            .draws
            .iter()
            .position(|draw| {
                matches!(draw,
                    Draw::Glyph(g) if g.unicode == "B"
                )
            })
            .unwrap();
        assert_eq!(index > body, front);
    }
}

#[test]
fn japanese_character_grid_uses_pitch_for_positions_and_wrapping() {
    let temp = Temp::new();
    let grid = r#"<a:docGrid a:type="snapToChars" a:linePitch="600" a:charSpace="77824"/>"#;
    let body = r#"<a:p><a:r><a:t>甲甲甲甲甲甲甲</a:t></a:r></a:p>"#;
    let mut doc = fixture(&temp, grid, "", body);
    let positions = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == "甲" => Some((g.x, g.y)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let snapped = positions(&doc);
    assert_eq!(snapped.len(), 7);
    for pair in snapped[..6].windows(2) {
        assert!((pair[1].0 - pair[0].0 - 30.).abs() < 0.05, "{snapped:?}");
        assert_eq!(pair[1].1, pair[0].1);
    }
    assert!(
        (snapped[6].1 - snapped[0].1 - 30.).abs() < 0.05,
        "{snapped:?}"
    );
    assert!((snapped[6].0 - snapped[0].0).abs() < 0.05);
    let saved = temp.0.join("character-grid.docx");
    formats::save(&mut doc, &saved).unwrap();
    assert_eq!(positions(&formats::open(&saved).unwrap()), snapped);
    let off = body.replace("<a:p>", r#"<a:p><a:pPr><a:snapToGrid a:val="0"/></a:pPr>"#);
    let natural = positions(&fixture(&temp, grid, "", &off));
    assert_eq!(natural.len(), 7);
    assert!(natural.iter().all(|p| p.1 == natural[0].1));
}

#[test]
fn character_grid_centers_latin_words_without_stretching_their_glyphs() {
    let temp = Temp::new();
    let body = "<a:p><a:r><a:t>甲AV乙Việt丙</a:t></a:r></a:p>";
    let grid = r#"<a:docGrid a:type="snapToChars" a:linePitch="600" a:charSpace="77824"/>"#;
    let positions = |doc: &Document| {
        let glyphs = layout::pages(doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if "甲AV乙Việt丙".contains(g.unicode.as_str()) => {
                    Some((g.unicode.clone(), g.x))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let start = glyphs.iter().position(|glyph| glyph.0 == "甲").unwrap();
        let end = glyphs.iter().position(|glyph| glyph.0 == "丙").unwrap();
        glyphs[start..=end].to_vec()
    };
    let mut snapped_doc = fixture(&temp, grid, "", body);
    let snapped = positions(&snapped_doc);
    let natural = positions(&fixture(&temp, "", "", body));
    let x =
        |glyphs: &[(String, f32)], label| glyphs.iter().find(|glyph| glyph.0 == label).unwrap().1;
    assert!(
        (x(&snapped, "乙") - x(&snapped, "甲") - 60.).abs() < 0.05,
        "{snapped:?}"
    );
    assert!(
        (x(&snapped, "丙") - x(&snapped, "乙") - 60.).abs() < 0.05,
        "{snapped:?}"
    );
    for (first, last) in [("A", "V"), ("V", "t")] {
        // The second V belongs to Việt; use the last matching position.
        let span = |glyphs: &[(String, f32)]| {
            let from = if last == "t" {
                glyphs.iter().rfind(|glyph| glyph.0 == first).unwrap().1
            } else {
                x(glyphs, first)
            };
            x(glyphs, last) - from
        };
        assert!(
            (span(&snapped) - span(&natural)).abs() < 0.05,
            "{snapped:?}"
        );
    }
    let path = temp.0.join("mixed-grid.docx");
    formats::save(&mut snapped_doc, &path).unwrap();
    assert_eq!(positions(&formats::open(&path).unwrap()), snapped);
}

#[test]
fn line_and_character_grid_adds_spacing_without_forcing_fixed_cells() {
    let temp = Temp::new();
    let body = r#"<a:p><a:r><a:t>AV甲甲</a:t></a:r><a:r><a:rPr><a:snapToGrid a:val="0"/></a:rPr><a:t>乙乙</a:t></a:r></a:p>"#;
    let grid = r#"<a:docGrid a:type="linesAndChars" a:linePitch="600" a:charSpace="20480"/>"#;
    let positions = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let body_y = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == "甲" => Some(g.y),
                _ => None,
            })
            .unwrap();
        pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if g.y == body_y && "AV甲乙".contains(g.unicode.as_str()) => {
                    Some(g.x)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut doc = fixture(&temp, grid, "", body);
    let with_spacing = positions(&doc);
    let plain = positions(&fixture(&temp, "", "", body));
    assert_eq!(with_spacing.len(), 6);
    assert_eq!(plain.len(), 6);
    for (i, expected) in [0., 5., 10., 15., 20., 20.].into_iter().enumerate() {
        assert!(
            (with_spacing[i] - plain[i] - expected).abs() < 0.05,
            "{with_spacing:?} {plain:?}"
        );
    }
    let path = temp.0.join("line-and-character-grid.docx");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(positions(&formats::open(&path).unwrap()), with_spacing);
}

#[test]
fn table_character_grid_matches_fixed_wrapping_and_autofit_width() {
    let temp = Temp::new();
    let grid = r#"<a:docGrid a:type="snapToChars" a:linePitch="600" a:charSpace="77824"/>"#;
    let positions = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == "甲" => Some((g.x, g.y)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for mode in ["fixed", "autofit"] {
        let body = format!(
            r#"<a:tbl><a:tblPr><a:tblLayout a:type="{mode}"/></a:tblPr>
            <a:tblGrid><a:gridCol a:w="1500"/></a:tblGrid>
            <a:tr><a:tc><a:p><a:r><a:t>甲甲甲</a:t></a:r></a:p></a:tc></a:tr></a:tbl>"#
        );
        let mut doc = fixture(&temp, grid, "", &body);
        let snapped = positions(&doc);
        assert_eq!(snapped.len(), 3);
        assert!(
            (snapped[1].0 - snapped[0].0 - 30.).abs() < 0.05,
            "{mode}: {snapped:?}"
        );
        if mode == "fixed" {
            assert!(snapped[2].1 > snapped[1].1);
            assert!((snapped[2].0 - snapped[0].0).abs() < 0.05);
        } else {
            assert_eq!(snapped[2].1, snapped[0].1);
            assert!((snapped[2].0 - snapped[0].0 - 60.).abs() < 0.05);
        }
        let path = temp.0.join(format!("grid-table-{mode}.docx"));
        formats::save(&mut doc, &path).unwrap();
        assert_eq!(positions(&formats::open(&path).unwrap()), snapped);
    }
}

#[test]
fn document_line_grid_changes_pitch_and_pagination_but_respects_paragraph_overrides() {
    let temp = Temp::new();
    let grid = r#"<a:docGrid a:type="lines" a:linePitch="600"/>"#;
    let two_lines = |text, properties| {
        format!(
            r#"<a:p><a:pPr>{properties}</a:pPr><a:r><a:rPr><a:sz a:val="16"/></a:rPr><a:t>{text}</a:t><a:br/><a:t>{text}</a:t></a:r></a:p>"#
        )
    };
    let normal = r#"<a:spacing a:after="0"/>"#;
    let exact = r#"<a:spacing a:after="0" a:line="400" a:lineRule="exact"/>"#;
    let unsnapped = r#"<a:spacing a:after="0"/><a:snapToGrid a:val="0"/>"#;
    let body = two_lines("甲", normal) + &two_lines("乙", exact) + &two_lines("丙", unsnapped);
    let mut doc = fixture(&temp, grid, "", &body);
    let line_gap = |doc: &Document, label| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let ys = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == label => Some(g.y),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(ys.len(), 2);
        ys[1] - ys[0]
    };
    assert!((line_gap(&doc, "甲") - 30.).abs() < 0.05);
    let strict_chars = fixture(&temp, &grid.replace("lines", "snapToChars"), "", &body);
    assert!((line_gap(&strict_chars, "甲") - 30.).abs() < 0.05);
    let narrow_grid = fixture(&temp, &grid.replace("600", "300"), "", &body);
    assert!((line_gap(&narrow_grid, "甲") - 15.).abs() < 0.05);
    assert!((line_gap(&doc, "乙") - 20.).abs() < 0.05);
    let plain = fixture(&temp, "", "", &body);
    assert!((line_gap(&doc, "丙") - line_gap(&plain, "丙")).abs() < 0.05);
    let saved = temp.0.join("line-grid.docx");
    formats::save(&mut doc, &saved).unwrap();
    let reopened = formats::open(&saved).unwrap();
    assert!((line_gap(&reopened, "甲") - 30.).abs() < 0.05);
    assert!((line_gap(&reopened, "丙") - line_gap(&plain, "丙")).abs() < 0.05);

    let six_lines = two_lines("甲", normal).repeat(3);
    let count = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .len()
    };
    assert_eq!(count(&fixture(&temp, grid, "", &six_lines)), 2);
    assert_eq!(count(&fixture(&temp, "", "", &six_lines)), 1);
    let table = format!(
        r#"<a:tbl><a:tblGrid><a:gridCol a:w="2500"/></a:tblGrid><a:tr><a:tc>{}</a:tc></a:tr></a:tbl>"#,
        two_lines("甲", normal)
    );
    let natural_table = fixture(&temp, grid, "", &table);
    let snapped_table = fixture(
        &temp,
        grid,
        "<a:compat><a:adjustLineHeightInTable/></a:compat>",
        &table,
    );
    assert!((line_gap(&snapped_table, "甲") - 30.).abs() < 0.05);
    assert!(line_gap(&natural_table, "甲") < 30.);
}

#[test]
fn final_columns_balance_unless_compatibility_disables_it() {
    let temp = Temp::new();
    let body = paragraph("§", false).repeat(6);
    let columns = r#"<a:cols a:num="2" a:space="400" a:sep="1"/>"#;
    for (settings, expected) in [
        ("", (3, 3)),
        (r#"<a:compat><a:noColumnBalance/></a:compat>"#, (6, 0)),
        (
            r#"<a:compat><a:noColumnBalance a:val="0"/></a:compat>"#,
            (3, 3),
        ),
    ] {
        let doc = fixture(&temp, columns, settings, &body);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let (left, right): (Vec<_>, Vec<_>) = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == "§" => Some(g),
                _ => None,
            })
            .partition(|g| g.x < 130.);
        assert_eq!((left.len(), right.len()), expected);
        if let Some(last) = right.last() {
            assert!((last.y - left.last().unwrap().y).abs() < 0.05);
        }
    }
}

#[test]
fn vertical_next_column_uses_the_space_below_the_shared_header() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let mut package = original.package.as_deref().unwrap().clone();
    let settings = r#"<w:pgSz w:w="5200" w:h="4400"/><w:pgMar w:left="600" w:right="600" w:top="600" w:bottom="600" w:header="200"/><w:cols w:num="2" w:space="240"/><w:textDirection w:val="tbRl"/>"#;
    let body = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header0"/>{settings}</w:sectPr></w:pPr><w:r><w:t>山</w:t></w:r></w:p>
        <w:p><w:r><w:t>川</w:t></w:r></w:p>
        <w:sectPr><w:type w:val="nextColumn"/>{settings}</w:sectPr></w:body></w:document>"#
    );
    package
        .parts
        .insert("word/document.xml".into(), body.into_bytes());
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Header</w:t></w:r></w:p>
        <w:p><w:r><w:t>Last</w:t></w:r></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    let path = temp.0.join("vertical-next-column.docx");
    package.write(&path).unwrap();
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let y = |text| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    assert!(y("山") > y("L"));
    assert!(y("川") > y("山") + 30.);
}

#[test]
fn next_column_sections_reuse_the_open_page_until_its_last_column() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("旧本文", false));
    let path = temp.0.join("next-column-section.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let columns = r#"<w:pgSz w:w="5200" w:h="4400"/><w:pgMar w:left="600" w:right="600" w:top="600" w:bottom="600" w:header="200"/><w:cols w:num="2" w:space="400" w:sep="1"/>"#;
    let body = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header0"/>{columns}</w:sectPr></w:pPr><w:r><w:t>甲</w:t></w:r></w:p>
        <w:p><w:r><w:t>乙</w:t></w:r></w:p>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header1"/><w:type w:val="nextColumn"/>{columns}</w:sectPr></w:pPr><w:r><w:t>丙</w:t></w:r></w:p>
        <w:p><w:r><w:t>丁</w:t></w:r></w:p>
        <w:sectPr><w:type w:val="nextColumn"/>{columns}</w:sectPr></w:body></w:document>"#
    );
    package
        .parts
        .insert("word/document.xml".into(), body.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(texts(&pages[0]).contains("H0 Tiếng Việt 1 / 2甲乙丙"));
    assert!(texts(&pages[1]).contains("H1 Tiếng Việt 2 / 2丁"));
    let position = |page: usize, label| {
        pages[page]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == label => Some((g.x, g.y)),
                _ => None,
            })
            .unwrap()
    };
    let first = position(0, "甲");
    let second = position(0, "乙");
    assert!((first.0 - 30.).abs() < 0.05 && (second.0 - 140.).abs() < 0.05);
    assert!((first.1 - second.1).abs() < 0.05);
    assert!((position(1, "丁").0 - 30.).abs() < 0.05);
    assert_eq!(
        pages[0]
            .draws
            .iter()
            .filter(|draw| matches!(draw,
                Draw::Line { x, x2, .. } if *x == 130. && x == x2
            ))
            .count(),
        1
    );
}

#[test]
fn right_to_left_sections_place_the_first_column_on_the_right() {
    let temp = Temp::new();
    let body = r#"<a:p><a:r><a:t>甲</a:t><a:br a:type="column"/><a:t>乙</a:t><a:br a:type="column"/><a:t>丙</a:t></a:r></a:p>"#;
    for (columns, bidi, first, second, separator) in [
        (
            r#"<a:cols a:num="2" a:space="400" a:sep="1"/>"#,
            "<a:bidi/>",
            140.,
            30.,
            130.,
        ),
        (
            r#"<a:cols a:num="2" a:equalWidth="0" a:sep="1"><a:col a:w="1400" a:space="400"/><a:col a:w="2200"/></a:cols>"#,
            "<a:bidi/>",
            160.,
            30.,
            150.,
        ),
        (
            r#"<a:cols a:num="2" a:space="400" a:sep="1"/>"#,
            r#"<a:bidi a:val="0"/>"#,
            30.,
            140.,
            130.,
        ),
    ] {
        let doc = fixture(&temp, &format!("{columns}{bidi}"), "", body);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for (page, label, expected) in [(0, "甲", first), (0, "乙", second), (1, "丙", first)] {
            let x = pages[page]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == label => Some(g.x),
                    _ => None,
                })
                .unwrap();
            assert!((x - expected).abs() < 0.05, "{label}: {x} != {expected}");
        }
        assert!(pages[0].draws.iter().any(|draw| matches!(draw,
            Draw::Line { x, x2, .. } if *x == separator && x == x2
        )));
    }
}

#[test]
fn unequal_columns_reflow_the_remaining_paragraph_at_the_new_width() {
    let temp = Temp::new();
    let source = "MMMMMMNMMMMM".repeat(10);
    let body = paragraph(&source, false);
    let doc = fixture(
        &temp,
        r#"<a:cols a:num="2" a:equalWidth="0" a:sep="1"><a:col a:w="1400" a:space="400"/><a:col a:w="2200"/></a:cols>"#,
        "",
        &body,
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let all = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(g) if matches!(g.unicode.as_str(), "M" | "N") => Some(g),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        all.iter().map(|g| g.unicode.as_str()).collect::<String>(),
        source
    );
    let first_page = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(g) if matches!(g.unicode.as_str(), "M" | "N") => Some(g),
            _ => None,
        })
        .collect::<Vec<_>>();
    let baseline = first_page[0].y;
    let (left, right): (Vec<_>, Vec<_>) = first_page
        .into_iter()
        .filter(|g| (g.y - baseline).abs() < 0.05)
        .partition(|g| g.x < 110.);
    assert!(right.len() > left.len() && !left.is_empty());
    assert!((left[0].x - 30.).abs() < 0.05);
    assert!((right[0].x - 120.).abs() < 0.05);
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Line { x, x2, .. } if *x == 110. && x == x2))
    );
}

#[test]
fn explicit_column_breaks_survive_docx_save() {
    let temp = Temp::new();
    let body = r#"<a:p><a:r><a:t>A</a:t><a:br a:type="column"/><a:t>B</a:t><a:br a:type="column"/><a:t>C</a:t></a:r></a:p>"#;
    let mut doc = fixture(&temp, r#"<a:cols a:num="2" a:space="400"/>"#, "", body);
    let Content::Text(paragraphs) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(paragraphs[0].text, "A\u{e}B\u{e}C");
    paragraphs[0].text.replace_range(..1, "X");
    let path = temp.0.join("column-break.docx");
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Text(paragraphs) = &doc.content else {
        unreachable!()
    };
    assert_eq!(paragraphs[0].text, "X\u{e}B\u{e}C");
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, label, expected) in [(0, "X", 30.), (0, "B", 140.), (1, "C", 30.)] {
        let x = pages[page]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == label => Some(g.x),
                _ => None,
            })
            .unwrap();
        assert!((x - expected).abs() < 0.05, "{x}");
    }
}

#[test]
fn equal_columns_flow_before_advancing_the_page() {
    let temp = Temp::new();
    let bodies = (0..18)
        .map(|index| paragraph("§", index == 17))
        .collect::<String>();
    let doc = fixture(
        &temp,
        r#"<a:cols a:num="2" a:space="400" a:sep="1"/>"#,
        "",
        &bodies,
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    let positions = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == "§" => Some((g.x, g.y)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = positions(&pages[0]);
    assert_eq!(first.len(), 16);
    assert!(first[..8].iter().all(|(x, _)| (*x - 30.).abs() < 0.05));
    assert!(first[8..].iter().all(|(x, _)| (*x - 140.).abs() < 0.05));
    assert!((first[0].1 - first[8].1).abs() < 0.05);
    assert_eq!(positions(&pages[1]).len(), 1);
    assert_eq!(positions(&pages[2]).len(), 1);
    assert!(pages[0].draws.iter().any(|draw| matches!(draw,
        Draw::Line { x, x2, y, y2, .. } if *x == 130. && x == x2 && *y == 30. && *y2 == 190.
    )));
    for (index, page) in pages.iter().enumerate() {
        assert!(texts(page).contains(&format!("H0 Tiếng Việt {} / 3", index + 1)));
    }
}

#[test]
fn continuous_sections_share_the_open_page_and_switch_headers_after_a_break() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("旧本文", false));
    let path = temp.0.join("header-continuous-sections.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let body = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header0"/><w:pgSz w:w="5200" w:h="4400"/><w:pgMar w:left="600" w:right="600" w:top="600" w:bottom="600" w:header="200"/></w:sectPr></w:pPr><w:r><w:t>ALPHA</w:t></w:r></w:p>
        <w:p><w:r><w:t>BRAVO</w:t></w:r></w:p>
        <w:p><w:pPr><w:pageBreakBefore/><w:sectPr><w:headerReference w:type="default" r:id="header1"/><w:type w:val="continuous"/><w:pgMar w:left="1000" w:right="600" w:top="600" w:bottom="600" w:header="200"/></w:sectPr></w:pPr><w:r><w:t>CHARLIE</w:t></w:r></w:p>
        <w:p><w:r><w:t>DELTA</w:t></w:r></w:p>
        <w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="5200" w:h="4400"/><w:pgMar w:left="1200" w:right="600" w:top="600" w:bottom="600" w:header="200"/></w:sectPr>
        </w:body></w:document>"#
    );
    package
        .parts
        .insert("word/document.xml".into(), body.as_bytes().to_vec());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(texts(&pages[0]).contains("H0 Tiếng Việt 1 / 2ALPHABRAVO"));
    assert!(texts(&pages[1]).contains("H1 Tiếng Việt 2 / 2CHARLIEDELTA"));
    let position = |page: usize, character| {
        pages[page]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == character && g.y >= 30. => Some((g.x, g.y)),
                _ => None,
            })
            .unwrap()
    };
    let alpha = position(0, "A");
    let bravo = position(0, "B");
    let charlie = position(1, "C");
    let delta = position(1, "D");
    for (actual, expected) in [
        (alpha.0, 30.),
        (bravo.0, 50.),
        (charlie.0, 50.),
        (delta.0, 60.),
    ] {
        assert!((actual - expected).abs() < 0.05, "{actual} != {expected}");
    }
    assert!(alpha.1 < bravo.1 && charlie.1 < delta.1);

    let different = body.replace(
        r#"<w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="5200""#,
        r#"<w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="6000""#,
    );
    package
        .parts
        .insert("word/document.xml".into(), different.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(
        pages.iter().map(|page| page.width).collect::<Vec<_>>(),
        [260., 300., 300.]
    );
    assert!(texts(&pages[1]).contains("H1 Tiếng Việt 2 / 3BRAVO"));
}

#[test]
fn odd_and_even_section_starts_insert_only_needed_blank_pages() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("旧本文", false));
    let path = temp.0.join("header-section-parity.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let mut body = format!(r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>"#);
    for (index, kind) in ["nextPage", "oddPage", "evenPage", "evenPage", "oddPage"]
        .into_iter()
        .enumerate()
    {
        let width = 5200 + 200 * index;
        let mut section = String::from("<w:sectPr>");
        if index == 0 {
            section += r#"<w:headerReference w:type="default" r:id="header0"/>"#;
        }
        section +=
            &format!(r#"<w:type w:val="{kind}"/><w:pgSz w:w="{width}" w:h="4400"/></w:sectPr>"#);
        if index == 4 {
            body += &format!("<w:p><w:r><w:t>BODY{index}</w:t></w:r></w:p>{section}");
        } else {
            body +=
                &format!("<w:p><w:pPr>{section}</w:pPr><w:r><w:t>BODY{index}</w:t></w:r></w:p>");
        }
    }
    body += "</w:body></w:document>";
    package
        .parts
        .insert("word/document.xml".into(), body.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 7);
    for (index, page) in pages.iter().enumerate() {
        let width = [260., 260., 270., 280., 280., 290., 300.][index];
        assert_eq!((page.width, page.height), (width, 220.));
        let body = [Some(0), None, Some(1), Some(2), None, Some(3), Some(4)][index];
        if let Some(body) = body {
            let text = texts(page);
            assert!(text.contains(&format!("BODY{body}")), "{text}");
            assert!(
                text.contains(&format!("H0 Tiếng Việt {} / 7", index + 1)),
                "{text}"
            );
        } else {
            assert!(page.draws.is_empty());
        }
    }
    let pdf = temp.0.join("header-section-parity.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    let data = std::fs::read(pdf).unwrap();
    let pdf = String::from_utf8_lossy(&data);
    assert_eq!(pdf.matches("/MediaBox [0 0 260 220]").count(), 2);
    assert_eq!(pdf.matches("/MediaBox [0 0 280 220]").count(), 2);
}

#[test]
fn docx_table_headings_bookmark_original_row_and_later_pages() {
    let temp = Temp::new();
    let doc = fixture(
        &temp,
        "",
        "",
        r#"<a:tbl><a:tblPr><a:tblW a:w="2000" a:type="dxa"/></a:tblPr><a:tblGrid><a:gridCol a:w="2000"/></a:tblGrid>
           <a:tr><a:trPr><a:trHeight a:val="800" a:hRule="exact"/><a:tblHeader/></a:trPr><a:tc><a:p><a:pPr><a:outlineLvl a:val="0"/></a:pPr><a:r><a:t>TableHead</a:t></a:r></a:p></a:tc></a:tr>
           <a:tr><a:trPr><a:trHeight a:val="2000" a:hRule="exact"/></a:trPr><a:tc><a:p><a:r><a:t>FirstRow</a:t></a:r></a:p></a:tc></a:tr>
           <a:tr><a:trPr><a:trHeight a:val="2000" a:hRule="exact"/></a:trPr><a:tc><a:p><a:pPr><a:outlineLvl a:val="1"/></a:pPr><a:r><a:t>SecondRow</a:t></a:r></a:p></a:tc></a:tr>
           </a:tbl>"#,
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(texts(&pages[1]).contains("TableHead"));
    let headings: Vec<_> = pages
        .iter()
        .enumerate()
        .flat_map(|(index, page)| {
            page.draws.iter().filter_map(move |draw| match draw {
                Draw::OutlineHeading {
                    title,
                    level,
                    position,
                } => {
                    assert!(position[0] > 0. && position[1] > 0.);
                    Some((index, title.as_str(), *level))
                }
                _ => None,
            })
        })
        .collect();
    assert_eq!(headings, [(0, "TableHead", 0), (1, "SecondRow", 1)]);
    let path = temp.0.join("table-outline.pdf");
    wxele::pdf::export(&pages, &mut engine, &path).unwrap();
    let pdf = std::fs::read(path).unwrap();
    let raw = String::from_utf8_lossy(&pdf);
    assert_eq!(raw.matches("/Title (TableHead)").count(), 1);
    assert_eq!(raw.matches("/Title (SecondRow)").count(), 1);
}

#[test]
fn docx_heading_outline_tracks_pagination_and_exported_range() {
    let temp = Temp::new();
    let doc = fixture(
        &temp,
        "",
        "",
        r#"<a:p><a:pPr><a:outlineLvl a:val="0"/></a:pPr><a:r><a:t>Chapter</a:t></a:r></a:p>
           <a:p><a:pPr><a:pageBreakBefore/><a:outlineLvl a:val="1"/></a:pPr><a:r><a:t>Section</a:t></a:r></a:p>
           <a:p><a:pPr><a:outlineLvl a:val="9"/></a:pPr><a:r><a:t>Plain</a:t></a:r></a:p>
           <a:p><a:pPr><a:outlineLvl a:val="1"/></a:pPr><a:r><a:t>Later</a:t></a:r></a:p>
           <a:p><a:pPr><a:pageBreakBefore/><a:outlineLvl a:val="0"/></a:pPr><a:r><a:t>Skipped</a:t></a:r></a:p>
           <a:p><a:pPr><a:pageBreakBefore/><a:outlineLvl a:val="1"/></a:pPr><a:r><a:t>AfterSkip</a:t></a:r></a:p>"#,
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let headings: Vec<_> = pages
        .iter()
        .enumerate()
        .flat_map(|(page, value)| {
            value.draws.iter().filter_map(move |draw| match draw {
                Draw::OutlineHeading { title, level, .. } => Some((page, title.as_str(), *level)),
                _ => None,
            })
        })
        .collect();
    assert_eq!(
        headings,
        [
            (0, "Chapter", 0),
            (1, "Section", 1),
            (1, "Later", 1),
            (2, "Skipped", 0),
            (3, "AfterSkip", 1)
        ]
    );
    let path = temp.0.join("outline.pdf");
    wxele::pdf::export(&pages, &mut engine, &path).unwrap();
    let pdf = std::fs::read(&path).unwrap();
    let raw = String::from_utf8_lossy(&pdf);
    let chapter = raw
        .split_once("/Title (Chapter)")
        .unwrap()
        .1
        .split_once("endobj")
        .unwrap()
        .0;
    assert!(chapter.contains("/First ") && chapter.contains("/Count 2"));
    let destination = |title| {
        let marker = format!("/Title ({title})");
        let item = raw
            .split_once(&marker)
            .unwrap()
            .1
            .split_once("endobj")
            .unwrap()
            .0;
        let coordinates = item.split_once("/Dest [").unwrap().1;
        let values: Vec<_> = coordinates.split_whitespace().collect();
        assert_eq!(values[3], "/XYZ");
        (values[0].to_owned(), values[5].parse::<f32>().unwrap())
    };
    let (section_page, section_y) = destination("Section");
    let (later_page, later_y) = destination("Later");
    assert_eq!(section_page, later_page);
    assert!(section_y > later_y);
    wxele::pdf::export_page_range(&pages, &mut engine, &path, "2").unwrap();
    let pdf = std::fs::read(&path).unwrap();
    let raw = String::from_utf8_lossy(&pdf);
    assert!(raw.contains("/Title (Section)"));
    assert!(!raw.contains("/Title (Chapter)"));
    wxele::pdf::export_page_range(&pages, &mut engine, &path, "1,4").unwrap();
    let pdf = std::fs::read(&path).unwrap();
    let raw = String::from_utf8_lossy(&pdf);
    let chapter = raw
        .split_once("/Title (Chapter)")
        .unwrap()
        .1
        .split_once("endobj")
        .unwrap()
        .0;
    assert!(chapter.contains("/Next "));
    assert!(!chapter.contains("/First "));
    assert!(raw.contains("/Title (AfterSkip)"));
}

#[test]
fn docx_paper_sources_distinguish_first_and_later_physical_pages() {
    let temp = Temp::new();
    let doc = fixture(
        &temp,
        r#"<a:paperSrc a:first="4" a:other="2"/>"#,
        "",
        r#"<a:p><a:r><a:t>First</a:t></a:r></a:p>
           <a:p><a:pPr><a:pageBreakBefore/></a:pPr><a:r><a:t>Other</a:t></a:r></a:p>"#,
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let sources: Vec<_> = pages
        .iter()
        .map(|page| {
            page.draws.iter().find_map(|draw| match draw {
                Draw::PrintPaperSource(bin) => Some(*bin),
                _ => None,
            })
        })
        .collect();
    assert_eq!(sources, [Some(4), Some(2)]);
}

#[test]
fn next_page_sections_switch_geometry_and_inherit_headers() {
    let temp = Temp::new();
    let original = fixture(
        &temp,
        "",
        "<a:evenAndOddHeaders/>",
        &paragraph("旧本文", false),
    );
    let path = temp.0.join("header-sections.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let body = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header0"/><w:footerReference w:type="default" r:id="footer0"/><w:headerReference w:type="even" r:id="header2"/><w:footerReference w:type="even" r:id="footer2"/><w:pgSz w:w="5200" w:h="4400"/><w:pgMar w:left="600" w:right="600" w:top="600" w:bottom="600" w:header="200" w:footer="200"/></w:sectPr></w:pPr><w:r><w:t>FIRSTBODY</w:t></w:r></w:p>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header1"/><w:type w:val="nextPage"/><w:pgSz w:w="6000" w:h="5000"/><w:pgMar w:left="800" w:right="800" w:top="800" w:bottom="800" w:header="200" w:footer="200"/><w:pgNumType w:start="7"/></w:sectPr></w:pPr><w:r><w:t>SECONDBODY</w:t></w:r></w:p>
        <w:p><w:r><w:t>THIRDBODY</w:t></w:r></w:p>
        <w:sectPr><w:pgSz w:w="6600" w:h="5200"/><w:pgMar w:left="1000" w:right="1000" w:top="1000" w:bottom="1000" w:header="200" w:footer="200"/></w:sectPr>
        </w:body></w:document>"#
    );
    package
        .parts
        .insert("word/document.xml".into(), body.into_bytes());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    for pass in 0..2 {
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 3);
        for (page, (width, height, header, number, body)) in pages.iter().zip([
            (260., 220., "H0", 1, "FIRSTBODY"),
            (300., 250., "H1", 7, "SECONDBODY"),
            (
                330.,
                260.,
                "H2",
                8,
                if pass == 0 { "THIRDBODY" } else { "EDITEDBODY" },
            ),
        ]) {
            assert_eq!((page.width, page.height), (width, height));
            let text = texts(page);
            assert!(
                text.contains(&format!("{header} Tiếng Việt {number} / 3")),
                "{text}"
            );
            let footer = if number == 8 { "F2" } else { "F0" };
            assert!(
                text.contains(&format!("{footer} Tiếng Việt {number} / 3")),
                "{text}"
            );
            assert!(text.contains(body), "{text}");
        }
        if pass == 0 {
            let Content::Text(paragraphs) = &mut doc.content else {
                unreachable!()
            };
            paragraphs[2].text = "EDITEDBODY".into();
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
        } else {
            let pdf = temp.0.join("header-sections.pdf");
            assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
            let data = std::fs::read(pdf).unwrap();
            for media in ["260 220", "300 250", "330 260"] {
                assert!(
                    String::from_utf8_lossy(&data).contains(&format!("/MediaBox [0 0 {media}]"))
                );
            }
        }
    }
}

#[test]
fn header_justifies_unspaced_cjk_on_soft_breaks_and_automatic_wraps() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("BODY", false));
    let path = temp.0.join("header-cjk-justify.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let wrapped = "漢字かな".repeat(10);
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:pPr><w:jc w:val="both"/><w:ind w:right="1000"/><w:spacing w:after="0"/></w:pPr><w:r><w:t>日本語の見出し</w:t><w:br/><w:t>{wrapped}</w:t></w:r></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(g)
                if !g.unicode.is_empty()
                    && g.unicode
                        .chars()
                        .all(|ch| "日本語の見出し漢字かな".contains(ch)) =>
            {
                Some(g)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let lines = glyphs
        .chunk_by(|a, b| (a.y - b.y).abs() < 0.01)
        .collect::<Vec<_>>();
    assert!(lines.len() >= 3);
    let content: String = glyphs.iter().map(|g| g.unicode.as_str()).collect();
    assert_eq!(content, format!("日本語の見出し{wrapped}"));
    for line in &lines[..lines.len() - 1] {
        let last = line.last().unwrap();
        assert!(
            (last.x + last.advance - 180.).abs() < 0.05,
            "{}",
            last.x + last.advance
        );
    }
    let last = lines.last().unwrap().last().unwrap();
    assert!(last.x + last.advance < 180.);
}

#[test]
fn header_soft_break_justification_respects_compatibility_setting() {
    let temp = Temp::new();
    let path = temp.0.join("header-soft-break.docx");
    let mut engine = TextEngine::default();
    for (setting, expand) in [("", true), ("0", true), ("1", false)] {
        let settings = if setting.is_empty() {
            String::new()
        } else {
            format!(r#"<a:compat><a:doNotExpandShiftReturn a:val="{setting}"/></a:compat>"#)
        };
        let original = fixture(&temp, "", &settings, &paragraph("本文", false));
        let mut package = original.package.as_deref().unwrap().clone();
        let header = format!(
            r#"<w:hdr xmlns:w="{W}"><w:p><w:pPr><w:jc w:val="both"/><w:ind w:right="600" w:firstLine="400"/><w:spacing w:after="0"/></w:pPr><w:r><w:t>A B</w:t><w:br/><w:t>C D</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="both"/><w:spacing w:after="0"/></w:pPr><w:r><w:t>E G</w:t><w:br/></w:r></w:p><w:p><w:r><w:t>J</w:t></w:r></w:p></w:hdr>"#
        );
        package
            .parts
            .insert("word/parts/header0.xml".into(), header.into_bytes());
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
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
        let right = glyph("B").x + glyph("B").advance;
        assert!((glyph("A").x - 50.).abs() < 0.05);
        if expand {
            assert!((right - 200.).abs() < 0.05, "{right}");
            assert!((glyph("G").x + glyph("G").advance - 230.).abs() < 0.05);
        } else {
            assert!(right < 100., "{right}");
            assert!(glyph("G").x + glyph("G").advance < 100.);
        }
        assert!((glyph("C").x - 30.).abs() < 0.05);
        assert!(glyph("D").x + glyph("D").advance < 100.);
        assert!(glyph("J").y - glyph("E").y > 25.);
    }
}

#[test]
fn header_justification_expands_wrapped_lines_and_leaves_the_last_line_ragged() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let path = temp.0.join("header-justify.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let words = "one two three four five six seven eight nine ten eleven twelve thirteen";
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:pPr><w:jc w:val="both"/><w:ind w:right="600" w:firstLine="400"/><w:spacing w:after="0"/></w:pPr><w:r><w:t>{words}</w:t></w:r></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(g) if g.y < 70. && g.unicode.chars().any(|ch| ch.is_ascii_alphabetic()) => {
                Some(g)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let lines = glyphs
        .chunk_by(|a, b| (a.y - b.y).abs() < 0.01)
        .collect::<Vec<_>>();
    assert!(lines.len() >= 3, "expected multiple wrapped lines");
    for (i, line) in lines.iter().enumerate() {
        let first = line.first().unwrap();
        let last = line.last().unwrap();
        let expected_x = if i == 0 { 50. } else { 30. };
        assert!((first.x - expected_x).abs() < 0.05, "{}", first.x);
        let right = last.x + last.advance;
        if i + 1 == lines.len() {
            assert!(right < 199., "{right}");
        } else {
            assert!((right - 200.).abs() < 0.05, "{right}");
        }
    }
}

#[test]
fn header_bar_tabs_span_paragraphs_without_consuming_text_tabs() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let path = temp.0.join("header-bar-tabs.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let header = format!(
        r#"<w:hdr xmlns:w="{W}">
        <w:p><w:pPr><w:ind w:left="200"/><w:tabs><w:tab w:val="bar" w:pos="400"/><w:tab w:val="bar" w:pos="2000"/></w:tabs><w:spacing w:line="400" w:lineRule="exact" w:after="0"/></w:pPr><w:r><w:t>x</w:t><w:tab/><w:t>Q</w:t><w:br/><w:t>second</w:t></w:r></w:p>
        <w:p><w:pPr><w:tabs><w:tab w:val="bar" w:pos="800"/></w:tabs><w:spacing w:line="300" w:lineRule="exact" w:after="0"/></w:pPr></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let rules = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line { x, y, x2, y2, .. } if x == x2 => Some((*x, *y, *y2)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(rules, [(60., 10., 50.), (140., 10., 50.), (70., 50., 65.)]);
    let tabbed = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Glyph(g) if g.unicode == "Q" => Some(g.x),
            _ => None,
        })
        .unwrap();
    assert!((tabbed - 76.).abs() < 0.05, "{tabbed}");
}

#[test]
fn body_and_table_tabs_use_the_document_interval() {
    let temp = Temp::new();
    let mut document = fixture(
        &temp,
        "",
        r#"<a:defaultTabStop a:val="500"/>"#,
        r#"<a:p><a:r><a:t>x</a:t><a:tab/><a:t>A</a:t></a:r></a:p>
           <a:p><a:pPr><a:tabs><a:tab a:val="left" a:pos="1600"/></a:tabs></a:pPr><a:r><a:t>x</a:t><a:tab/><a:t>B</a:t><a:tab/><a:t>C</a:t></a:r></a:p>
           <a:tbl><a:tblGrid><a:gridCol a:w="2500"/></a:tblGrid><a:tr><a:tc><a:p><a:r><a:t>z</a:t><a:tab/><a:t>D</a:t></a:r></a:p></a:tc></a:tr></a:tbl>"#,
    );
    let path = temp.0.join("body-tabs.docx");
    formats::save(&mut document, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    for doc in [&document, &reopened] {
        let pages = layout::pages(doc, &mut engine).unwrap();
        let x = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == text => Some(g.x),
                    _ => None,
                })
                .unwrap()
        };
        for (actual, expected) in [
            (x("A"), 55.),
            (x("B"), 110.),
            (x("C"), 130.),
            (x("D") - x("z"), 25.),
        ] {
            assert!((actual - expected).abs() < 0.05, "{actual} != {expected}");
        }
    }
}

#[test]
fn header_tabs_align_text_and_draw_leaders() {
    let temp = Temp::new();
    let original = fixture(
        &temp,
        "",
        r#"<a:defaultTabStop a:val="500"/>"#,
        &paragraph("本文", false),
    );
    let path = temp.0.join("header-tabs.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    package.parts.insert(
        "word/styles.xml".into(),
        format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="HeaderTabs"><w:pPr><w:tabs><w:tab w:val="left" w:pos="1800"/><w:tab w:val="left" w:pos="2400" w:leader="middleDot"/></w:tabs></w:pPr></w:style></w:styles>"#).into_bytes(),
    );
    let mut header = format!(r#"<w:hdr xmlns:w="{W}">"#);
    for (align, value, leader) in [
        ("left", "L", "dot"),
        ("center", "CC", "hyphen"),
        ("right", "RR", "underscore"),
        ("decimal", "1.2", "heavy"),
        ("", "D", ""),
    ] {
        let tabs = if align.is_empty() {
            String::new()
        } else {
            format!(r#"<w:tabs><w:tab w:val="{align}" w:pos="2000" w:leader="{leader}"/></w:tabs>"#)
        };
        header += &format!(
            r#"<w:p><w:pPr>{tabs}<w:spacing w:after="0"/></w:pPr><w:r><w:t>x</w:t><w:tab/><w:t>{value}</w:t></w:r></w:p>"#
        );
    }
    header += r#"<w:p><w:pPr><w:pStyle w:val="HeaderTabs"/><w:tabs><w:tab w:val="clear" w:pos="1800"/></w:tabs><w:spacing w:after="0"/></w:pPr><w:r><w:t>x</w:t><w:tab/><w:t>S</w:t></w:r></w:p></w:hdr>"#;
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs = |text| {
        pages[0].draws.iter().filter_map(move |draw| match draw {
            Draw::Glyph(g) if g.unicode == text => Some(g),
            _ => None,
        })
    };
    let left = glyphs("L").next().unwrap().x;
    let center_start = glyphs("C").next().unwrap().x;
    let center_end = glyphs("C").nth(1).unwrap();
    let right_end = glyphs("R").nth(1).unwrap();
    let decimal = glyphs(".").next().unwrap().x;
    let default = glyphs("D").next().unwrap().x;
    let inherited = glyphs("S").next().unwrap().x;
    for (actual, expected) in [
        (left, 130.),
        (
            (center_start + center_end.x + center_end.advance) / 2.,
            130.,
        ),
        (right_end.x + right_end.advance, 130.),
        (decimal, 130.),
        (default, 55.),
        (inherited, 150.),
    ] {
        assert!((actual - expected).abs() < 0.05, "{actual} != {expected}");
    }
    let rules = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                commands,
                stroke: Some(stroke),
                fill: None,
            } => match commands.as_slice() {
                [PathCommand::Move([start, y]), PathCommand::Line([end, _])] => {
                    Some((start, end, y, stroke))
                }
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(rules.len(), 5);
    for ((start, end, _, _), label) in rules.iter().zip(["L", "C", "R", "1", "S"]) {
        let label_x = glyphs(label).next().unwrap().x;
        assert!(**start > 30.);
        assert!((**end - label_x).abs() < 0.05);
    }
    assert!(rules[0].3.dash[0] < rules[1].3.dash[0]);
    assert!(rules[2].3.dash.is_empty() && rules[3].3.dash.is_empty());
    assert!(rules[3].3.width > rules[2].3.width);
    assert_eq!(rules[0].3.dash, rules[4].3.dash);
    assert!((rules[0].2 - glyphs("L").next().unwrap().y).abs() < 0.05);
    assert!(*rules[4].2 < glyphs("S").next().unwrap().y);
}

#[test]
fn header_and_footer_honor_explicit_word_wrap() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let path = temp.0.join("header-footer-wrap.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    for (kind, root, enabled, color) in [
        ("header", "hdr", "1", "CC2233"),
        ("footer", "ftr", "0", "3366BB"),
    ] {
        let text = format!(
            r#"<w:{root} xmlns:w="{W}"><w:p><w:pPr><w:wordWrap w:val="{enabled}"/><w:ind w:right="3000"/><w:spacing w:after="0"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Courier New"/><w:sz w:val="22"/><w:color w:val="{color}"/></w:rPr><w:t>AAAA BBBB 漢字、</w:t></w:r></w:p></w:{root}>"#,
        );
        package
            .parts
            .insert(format!("word/parts/{kind}0.xml"), text.into_bytes());
    }
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    for (color, same_line) in [([204, 34, 51], false), ([51, 102, 187], true)] {
        let baseline = |label| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == color && glyph.unicode == label => {
                        Some(glyph.y)
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!((baseline("A") - baseline("B")).abs() < 0.01, same_line);
    }
}

#[test]
fn header_and_footer_honor_kinsoku_for_halfwidth_punctuation() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let path = temp.0.join("header-footer-kinsoku.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    for (kind, root, enabled, color) in [
        ("header", "hdr", "1", "CC2233"),
        ("footer", "ftr", "0", "3366BB"),
    ] {
        let part = format!(
            r#"<w:{root} xmlns:w="{W}"><w:p><w:pPr><w:kinsoku w:val="{enabled}"/><w:ind w:right="3540"/><w:spacing w:after="0"/></w:pPr><w:r><w:rPr><w:sz w:val="22"/><w:color w:val="{color}"/></w:rPr><w:t>漢字､漢</w:t></w:r></w:p></w:{root}>"#,
        );
        package
            .parts
            .insert(format!("word/parts/{kind}0.xml"), part.into_bytes());
    }
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    for (color, same_line) in [([204, 34, 51], true), ([51, 102, 187], false)] {
        let baseline = |label| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.color == color && glyph.unicode == label => {
                        Some(glyph.y)
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!((baseline("字") - baseline("､")).abs() < 0.01, same_line);
    }
}

#[test]
fn header_indent_changes_only_the_first_visual_line() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let path = temp.0.join("header-indent.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let first = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let hanging = "abcdefghijklmnopqrstuvwxyz";
    let header = format!(
        r#"<w:hdr xmlns:w="{W}">
        <w:p><w:pPr><w:ind w:right="2400" w:firstLine="400"/><w:spacing w:after="0"/></w:pPr><w:r><w:t>{first}</w:t></w:r></w:p>
        <w:p><w:pPr><w:ind w:left="500" w:right="2400" w:hanging="300"/><w:spacing w:after="0"/></w:pPr><w:r><w:t>{hanging}</w:t></w:r></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let page = &pages[0];
    assert!(texts(page).starts_with(&format!("{first}{hanging}")));
    for (is_first, expected_first, expected_rest) in [(true, 50., 30.), (false, 40., 55.)] {
        let glyphs = page.draws.iter().filter_map(|draw| match draw {
            Draw::Glyph(g)
                if g.unicode.len() == 1
                    && g.unicode.bytes().all(|ch| {
                        if is_first {
                            ch.is_ascii_uppercase()
                        } else {
                            ch.is_ascii_lowercase()
                        }
                    }) =>
            {
                Some(g)
            }
            _ => None,
        });
        let glyphs = glyphs.take(26).collect::<Vec<_>>();
        let line_starts = glyphs
            .chunk_by(|a, b| (a.y - b.y).abs() < 0.01)
            .map(|line| line[0].x)
            .collect::<Vec<_>>();
        assert!(line_starts.len() > 1, "{line_starts:?}");
        assert!((line_starts[0] - expected_first).abs() < 0.01);
        assert!(
            line_starts[1..]
                .iter()
                .all(|x| (x - expected_rest).abs() < 0.01)
        );
    }
}

#[test]
fn header_line_spacing_applies_to_each_line() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let path = temp.0.join("header-spacing.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let mut header = format!(r#"<w:hdr xmlns:w="{W}">"#);
    for (text, rule, value) in [
        ("X", "exact", 200),
        ("Y", "atLeast", 400),
        ("Z", "auto", 360),
    ] {
        header += &format!(
            r#"<w:p><w:pPr><w:spacing w:line="{value}" w:lineRule="{rule}" w:after="0"/></w:pPr><w:r><w:rPr><w:sz w:val="20"/></w:rPr><w:t>{text}</w:t><w:br/><w:t>{text}</w:t></w:r></w:p>"#
        );
    }
    header += "</w:hdr>";
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    for (text, expected) in [("X", 10.), ("Y", 20.), ("Z", 21.75)] {
        let baselines = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == text => Some(g.y),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(baselines.len(), 2);
        assert!(
            (baselines[1] - baselines[0] - expected).abs() < 0.01,
            "{baselines:?}"
        );
    }
    assert_eq!(
        pages[0]
            .draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Clip { h, .. } if *h == 10.))
            .count(),
        2
    );
}

#[test]
fn header_table_autofit_measures_the_expanded_page_field() {
    let temp = Temp::new();
    let body = paragraph("BODY1", false) + &paragraph("BODY2", true);
    let original = fixture(&temp, r#"<a:pgNumType a:start="9"/>"#, "", &body);
    let mut package = original.package.as_deref().unwrap().clone();
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:tbl>
        <w:tblPr><w:tblLayout w:type="autofit"/></w:tblPr>
        <w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid>
        <w:tr><w:tc><w:tcPr><w:shd w:fill="E1F2F3"/></w:tcPr>
        <w:p><w:fldSimple w:instr="PAGE"><w:r><w:rPr><w:sz w:val="32"/></w:rPr><w:t>99999</w:t></w:r></w:fldSimple></w:p>
        </w:tc><w:tc><w:p><w:r><w:t>Ref</w:t></w:r></w:p></w:tc></w:tr>
        </w:tbl></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    let path = temp.0.join("autofit-header.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let saved = temp.0.join("autofit-header-saved.docx");
    formats::save(&mut doc, &saved).unwrap();
    let doc = formats::open(&saved).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(texts(&pages[0]).contains("9Ref"));
    assert!(texts(&pages[1]).contains("10Ref"));
    let widths: Vec<_> = pages
        .iter()
        .map(|page| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Rect {
                        w,
                        color: [225, 242, 243],
                        ..
                    } => Some(*w),
                    _ => None,
                })
                .unwrap()
        })
        .collect();
    assert!(widths[1] > widths[0] + 4. && widths[1] < 72., "{widths:?}");
}

#[test]
fn header_and_footer_paragraph_decoration_renders_after_reopening() {
    let temp = Temp::new();
    let body = paragraph("First page", false) + &paragraph("Second page", true);
    let doc = fixture(&temp, "", "<a:mirrorMargins/>", &body);
    let mut package = doc.package.as_deref().unwrap().clone();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="Frame"><w:pPr><w:pBdr>
        <w:top w:val="single" w:sz="8" w:color="123456"/>
        <w:bottom w:val="single" w:sz="8" w:color="654321"/>
        <w:between w:val="single" w:sz="8" w:color="AABBCC"/>
        <w:bar w:val="single" w:sz="8" w:space="2" w:color="AA3377"/>
        </w:pBdr><w:shd w:val="pct25" w:color="805060" w:fill="F1D2E3"/></w:pPr></w:style></w:styles>"#
    );
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:pPr><w:pStyle w:val="Frame"/></w:pPr><w:r><w:t>見出し</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Frame"/><w:shd w:val="nil"/></w:pPr><w:r><w:t>続き</w:t></w:r></w:p></w:hdr>"#
    );
    let footer = format!(
        r#"<w:ftr xmlns:w="{W}"><w:p><w:pPr><w:pBdr><w:top w:val="single" w:sz="8" w:color="103050"/></w:pBdr><w:shd w:val="clear" w:fill="D1E2F3"/></w:pPr>
        <w:r><w:t>Footer</w:t></w:r></w:p></w:ftr>"#
    );
    let parts = [
        ("word/styles.xml", styles),
        ("word/parts/header0.xml", header),
        ("word/parts/footer0.xml", footer),
    ];
    for (name, xml) in &parts {
        package
            .parts
            .insert((*name).into(), xml.as_bytes().to_vec());
    }
    let path = temp.0.join("paragraph-borders.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    for (name, xml) in &parts {
        assert_eq!(doc.package.as_ref().unwrap().parts[*name], xml.as_bytes());
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, expected_bar_x) in pages.iter().zip([28., 232.]) {
        let mut horizontal = Vec::new();
        let mut bars = Vec::new();
        for draw in &page.draws {
            if let Draw::Line {
                x,
                y,
                x2,
                y2,
                color,
                ..
            } = draw
            {
                if x < x2 && y == y2 {
                    horizontal.push(*color);
                } else if x == x2 && y < y2 && *color == [0xAA, 0x33, 0x77] {
                    bars.push(*x);
                }
            }
        }
        assert_eq!(
            horizontal,
            [
                [0x12, 0x34, 0x56],
                [0xAA, 0xBB, 0xCC],
                [0x65, 0x43, 0x21],
                [0x10, 0x30, 0x50]
            ]
        );
        assert_eq!(bars, [expected_bar_x; 2]);
        let fills: Vec<_> = page
            .draws
            .iter()
            .enumerate()
            .filter_map(|(index, draw)| match draw {
                Draw::Rect {
                    color: [0xF1, 0xD2, 0xE3],
                    x,
                    w,
                    y,
                    ..
                }
                | Draw::Rect {
                    color: [0xD1, 0xE2, 0xF3],
                    x,
                    w,
                    y,
                    ..
                } => Some((index, *x, *w, *y)),
                _ => None,
            })
            .collect();
        let [
            (header_fill, 30., 200., header_y),
            (footer_fill, 30., 200., footer_y),
        ] = fills.as_slice()
        else {
            panic!("unexpected paragraph fills {fills:?}");
        };
        assert!(header_y < footer_y);
        assert!(matches!(
            &page.draws[header_fill + 1],
            Draw::Path {
                fill: Some([0x80, 0x50, 0x60, 255]),
                ..
            }
        ));
        assert!(matches!(
            &page.draws[footer_fill + 1],
            Draw::Line {
                color: [0x10, 0x30, 0x50],
                ..
            }
        ));
    }
}

#[test]
fn header_table_rotated_text_sets_automatic_row_height() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("BODY", false));
    let mut package = original.package.as_deref().unwrap().clone();
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:tbl><w:tblPr><w:tblW w:w="720" w:type="dxa"/><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="720"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:textDirection w:val="btLr"/></w:tcPr><w:p><w:r><w:t>甲MMMMMMMMMM乙</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    let path = temp.0.join("rotated-header-table.docx");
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
    let (first, last) = (glyph("甲"), glyph("乙"));
    assert_eq!(first.rotation, 270.);
    assert!((first.x - last.x).abs() < 0.01);
    assert!(first.y - last.y > 60.);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Clip { y, h, .. } if *h > 60. && *y <= last.y && first.y <= y + h
    )));
    let header = String::from_utf8_lossy(&package.parts["word/parts/header0.xml"])
        .replace("乙</w:t></w:r>", r#"</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>2</w:t></w:r><w:r><w:ruby><w:rt><w:r><w:t>おつ</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>乙</w:t></w:r></w:rubyBase></w:ruby></w:r>"#)
        .replace("</w:p></w:tc>", r#"</w:p><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>右</w:t></w:r></w:p></w:tc>"#);
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Clip { w, h, .. } if *w == 36. && (60. ..200.).contains(h)
    )));
    for text in ["2", "お", "乙"] {
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == text && glyph.rotation == 270.
        )));
    }
}

#[test]
fn header_footer_table_fit_text_survives_save_with_ruby() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("BODY", false));
    let mut package = original.package.as_deref().unwrap().clone();
    let ruby = r#"<w:ruby><w:rt><w:r><w:t>かわ</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>川</w:t></w:r></w:rubyBase></w:ruby>"#;
    for (part, root, first) in [
        (
            "header0",
            "hdr",
            "<w:t>始あいうえおかきくけこ終</w:t><w:br/><w:t>短行</w:t>".to_string(),
        ),
        (
            "footer0",
            "ftr",
            format!("<w:t>山あいうえおかきくけこ</w:t>{ruby}"),
        ),
    ] {
        let xml = format!(
            r#"<w:{root} xmlns:w="{W}"><w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr>
            <w:tblGrid><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcFitText/></w:tcPr>
            <w:p><w:r>{first}</w:r></w:p><w:p><w:r><w:t>後</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:{root}>"#
        );
        package
            .parts
            .insert(format!("word/parts/{part}.xml"), xml.into_bytes());
    }
    let path = temp.0.join("header-footer-fit.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    use formats::word_headers::{self, Edit, Target, Variant};
    for footer in [false, true] {
        let target = Target {
            footer,
            variant: Variant::Default,
        };
        assert_eq!(
            word_headers::view(&doc, target, 0).unwrap().cell_fit_text,
            Some(true)
        );
        assert!(word_headers::edit(&mut doc, target, 0, Edit::CellFitText(false)).unwrap());
        assert_eq!(
            word_headers::view(&doc, target, 1).unwrap().cell_fit_text,
            Some(false)
        );
        assert!(!word_headers::edit(&mut doc, target, 0, Edit::CellFitText(false)).unwrap());
        assert!(word_headers::edit(&mut doc, target, 1, Edit::CellFitText(true)).unwrap());
    }
    for _ in 0..2 {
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
        let (start, end) = (glyph("始"), glyph("終"));
        assert!((start.y - end.y).abs() < 0.1);
        assert!(end.x - start.x < 72.);
        assert!((0. ..1.).contains(&end.affine.unwrap()[0]));
        let (short_start, short_end) = (glyph("短"), glyph("行"));
        assert!(short_start.affine.is_none() && short_end.affine.is_none());
        assert!((50. ..72.).contains(&(short_end.x - short_start.x)));
        let (start, end, ruby) = (glyph("山"), glyph("川"), glyph("わ"));
        assert!((start.y - end.y).abs() < 0.1);
        assert!(end.x - start.x < 72.);
        assert!((0. ..1.).contains(&end.affine.unwrap()[0]));
        assert_eq!(ruby.affine, end.affine);
        assert!(ruby.y < end.y);
        assert!(glyph("後").affine.is_none());
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }
    let mut package = Package::read(&path).unwrap();
    let footer = package.parts.get_mut("word/parts/footer0.xml").unwrap();
    *footer = std::str::from_utf8(footer)
        .unwrap()
        .replace(
            "<w:tr>",
            r#"<w:tr><w:trPr><w:trHeight w:val="600" w:hRule="exact"/></w:trPr>"#,
        )
        .replace(
            "<w:tcFitText",
            r#"<w:textDirection w:val="tbRl"/><w:tcFitText"#,
        )
        .into_bytes();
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
    let (start, end, ruby) = (glyph("山"), glyph("川"), glyph("わ"));
    assert!(end.y > start.y && end.y - start.y < 30.);
    assert!((start.x - end.x).abs() < 0.1);
    assert_eq!(ruby.rotation, 0.);
    assert_eq!(ruby.affine, end.affine);
    assert!(ruby.x > end.x);
}

#[test]
fn new_header_ruby_preserves_mixed_base_run_formatting() {
    use formats::word_headers::{self, Edit, Target, Variant};
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let mut package = original.package.as_deref().unwrap().clone();
    package.parts.insert(
        "word/parts/header0.xml".into(),
        format!(
            r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:rPr><w:b/><w:sz w:val="48"/>
        <w:color w:val="AA2200"/></w:rPr><w:t>東</w:t></w:r>
        <w:r><w:t>京</w:t></w:r></w:p></w:hdr>"#
        )
        .into_bytes(),
    );
    let path = temp.0.join("mixed-ruby.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let styles = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        ["東", "京"].map(|text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => {
                        Some((glyph.size, glyph.color, glyph.weight))
                    }
                    _ => None,
                })
                .unwrap()
        })
    };
    let before = styles(&doc);
    assert_ne!(before[0], before[1]);
    assert!(
        word_headers::edit(
            &mut doc,
            Target {
                footer: false,
                variant: Variant::Default
            },
            0,
            Edit::RubyReading {
                selection: 0.."東京".len(),
                reading: "とうきょう".into(),
                base: None
            },
        )
        .unwrap()
    );
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert_eq!(styles(&reopened), before);
    let saved = Package::read(&path).unwrap();
    let xml = std::str::from_utf8(&saved.parts["word/parts/header0.xml"]).unwrap();
    assert!(xml.contains(r#"<w:hpsBaseText w:val="48""#), "{xml}");
    assert!(xml.contains(r#"<w:hps w:val="15""#), "{xml}");
}

#[test]
fn new_header_and_footer_ruby_uses_cell_direction_and_table_font_size() {
    use formats::word_headers::{self, Edit, Target, Variant};
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let mut package = original.package.as_deref().unwrap().clone();
    package.parts.insert(
        "word/styles.xml".into(),
        format!(
            r#"<w:styles xmlns:w="{W}"><w:style w:type="table" w:styleId="RubyTable">
        <w:rPr><w:sz w:val="44"/></w:rPr></w:style></w:styles>"#
        )
        .into_bytes(),
    );
    let cells = [
        (
            false,
            "header0",
            "hdr",
            "tbRl",
            "山",
            "やま",
            "rightVertical",
        ),
        (true, "footer0", "ftr", "lrTb", "川", "かわ", "center"),
    ];
    for (_, part, element, direction, base, _, _) in cells {
        let xml = format!(
            r#"<w:{element} xmlns:w="{W}"><w:tbl><w:tblPr><w:tblStyle w:val="RubyTable"/></w:tblPr><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid>
            <w:tr><w:tc><w:tcPr><w:textDirection w:val="{direction}"/></w:tcPr>
            <w:p><w:r><w:t>{base}</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:{element}>"#
        );
        package
            .parts
            .insert(format!("word/parts/{part}.xml"), xml.into_bytes());
    }
    let path = temp.0.join("new-header-footer-ruby.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for (footer, _, _, _, base, reading, _) in cells {
        let target = Target {
            footer,
            variant: Variant::Default,
        };
        assert!(
            word_headers::edit(
                &mut doc,
                target,
                0,
                Edit::RubyReading {
                    selection: 0..base.len(),
                    reading: reading.into(),
                    base: None,
                }
            )
            .unwrap()
        );
    }
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    for (_, part, _, _, _, reading, alignment) in cells {
        let xml = std::str::from_utf8(&saved.parts[&format!("word/parts/{part}.xml")]).unwrap();
        assert!(
            xml.contains(&format!(r#"<w:rubyAlign w:val="{alignment}""#)),
            "{xml}"
        );
        assert!(xml.contains(reading), "{xml}");
        assert!(xml.contains(r#"<w:hpsBaseText w:val="44""#), "{xml}");
        assert!(xml.contains(r#"<w:hps w:val="15""#), "{xml}");
    }
    let mut doc = formats::open(&path).unwrap();
    for (footer, _, _, _, base, _, _) in cells {
        let target = Target {
            footer,
            variant: Variant::Default,
        };
        let edit = Edit::RubyAlignment {
            selection: 0..base.len(),
            alignment: wxele::app::RubyAlignment::DistributeLetter,
        };
        assert!(word_headers::edit(&mut doc, target, 0, edit.clone()).unwrap());
        assert!(!word_headers::edit(&mut doc, target, 0, edit).unwrap());
    }
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    for (_, part, _, _, _, reading, _) in cells {
        let xml = std::str::from_utf8(&saved.parts[&format!("word/parts/{part}.xml")]).unwrap();
        assert!(
            xml.contains(r#"<w:rubyAlign w:val="distributeLetter""#),
            "{xml}"
        );
        assert!(xml.contains(reading), "{xml}");
        assert!(xml.contains(r#"<w:hps w:val="15""#), "{xml}");
    }
}

#[test]
fn rotated_header_and_footer_table_columns_keep_ruby_with_its_base() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("BODY", false));
    let mut package = original.package.as_deref().unwrap().clone();
    for (part, element, direction, [first, second, base, reading]) in [
        ("header0", "hdr", "lrTb", ["甲", "乙", "山", "やま"]),
        ("footer0", "ftr", "lrTb", ["丙", "丁", "川", "かわ"]),
    ] {
        let xml = format!(
            r#"<w:{element} xmlns:w="{W}"><w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid>
            <w:tr><w:trPr><w:trHeight w:val="600" w:hRule="exact"/></w:trPr><w:tc><w:tcPr><w:textDirection w:val="{direction}"/></w:tcPr>
            <w:p><w:r><w:t>{first}</w:t><w:br/><w:t>{second}</w:t></w:r></w:p>
            <w:p><w:r><w:ruby><w:rt><w:r><w:t>{reading}</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>{base}</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p></w:tc></w:tr></w:tbl></w:{element}>"#
        );
        package
            .parts
            .insert(format!("word/parts/{part}.xml"), xml.into_bytes());
    }
    let path = temp.0.join("rotated-header-footer.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    use formats::word_headers::{self, CellTextDirection, Edit, Target, Variant};
    for footer in [false, true] {
        let target = Target {
            footer,
            variant: Variant::Default,
        };
        let before = word_headers::view(&doc, target, 1).unwrap();
        assert_eq!(
            before.cell_text_direction,
            Some(CellTextDirection::Horizontal)
        );
        let edit = Edit::CellTextDirection(CellTextDirection::Clockwise);
        assert!(word_headers::edit(&mut doc, target, 1, edit.clone()).unwrap());
        assert!(!word_headers::edit(&mut doc, target, 0, edit).unwrap());
        let after = word_headers::view(&doc, target, 0).unwrap();
        assert_eq!(
            after.cell_text_direction,
            Some(CellTextDirection::Clockwise)
        );
        assert_eq!(after.paragraphs, before.paragraphs);
    }
    for _ in 0..2 {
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
        for [first, second, base, reading] in [["甲", "乙", "山", "や"], ["丙", "丁", "川", "か"]]
        {
            let [first, second, base, reading] = [first, second, base, reading].map(glyph);
            assert!(first.x < second.x && second.x < base.x && base.x < reading.x);
            assert!((first.y - second.y).abs() < 0.1);
            assert_eq!(reading.rotation, 90.);
        }
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }
}

#[test]
fn vertical_table_autofit_measures_right_vertical_ruby_in_cell_direction() {
    let mut engine = TextEngine::default();
    let mut widths = |alignment| {
        let temp = Temp::new();
        let table = format!(
            r#"<w:tbl xmlns:w="{W}"><w:tblPr><w:tblLayout w:type="autofit"/></w:tblPr>
            <w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid>
            <w:tr><w:trPr><w:trHeight w:val="840" w:hRule="exact"/></w:trPr>
            <w:tc><w:tcPr><w:textDirection w:val="tbRl"/></w:tcPr>
            <w:p><w:pPr><w:spacing w:after="0"/></w:pPr><w:r><w:ruby>
            <w:rubyPr><w:rubyAlign w:val="{alignment}"/><w:hps w:val="32"/></w:rubyPr>
            <w:rt><w:r><w:t>や</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>矢</w:t></w:r></w:rubyBase>
            </w:ruby></w:r></w:p></w:tc></w:tr></w:tbl>"#
        );
        let original = fixture(&temp, "", "", &table);
        let mut package = original.package.as_deref().unwrap().clone();
        let header = format!(r#"<w:hdr xmlns:w="{W}">{table}</w:hdr>"#);
        package
            .parts
            .insert("word/parts/header0.xml".into(), header.into_bytes());
        let path = temp.0.join("vertical-ruby-autofit.docx");
        package.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let clips = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Clip { w, h, .. } if (*h - 42.).abs() < 0.01 => Some(*w),
                _ => None,
            })
            .collect::<Vec<_>>();
        // Each table emits an outer cell clip and an inner text clip.
        assert_eq!(clips.len(), 4, "{alignment}: {clips:?}");
        clips
    };
    let right = widths("right");
    let vertical = widths("rightVertical");
    for (expected, actual) in right.into_iter().zip(vertical) {
        assert!((expected - actual).abs() < 0.05, "{expected} {actual}");
    }
}

#[test]
fn vertical_header_and_footer_cells_keep_horizontal_digits_together() {
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("本文", false));
    let mut package = original.package.as_deref().unwrap().clone();
    for (part, element, digits) in [("header0", "hdr", "42"), ("footer0", "ftr", "５７")] {
        let [first, second] = digits.chars().collect::<Vec<_>>().try_into().unwrap();
        let xml = format!(
            r#"<w:{element} xmlns:w="{W}"><w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr>
            <w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid>
            <w:tr><w:trPr><w:trHeight w:val="1000" w:hRule="exact"/></w:trPr>
            <w:tc><w:tcPr><w:textDirection w:val="tbRl"/></w:tcPr>
            <w:p><w:r><w:rPr><w:dstrike/><w:color w:val="0066AA"/>
            <w:highlight w:val="yellow"/><w:u w:val="single" w:color="A00011"/>
            <w:eastAsianLayout w:vert="true"/></w:rPr><w:t>{first}</w:t><w:t>{second}</w:t></w:r></w:p>
            </w:tc></w:tr></w:tbl></w:{element}>"#
        );
        package
            .parts
            .insert(format!("word/parts/{part}.xml"), xml.into_bytes());
    }
    let path = temp.0.join("vertical-header-footer-digits.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for _ in 0..2 {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let digit = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        for (first, second) in [("4", "2"), ("５", "７")] {
            let (first, second) = (digit(first), digit(second));
            assert_eq!([first.rotation, second.rotation], [0., 0.]);
            assert!((first.y - second.y).abs() < 0.01);
            assert!(first.x < second.x);
        }
        for (expected, count) in [([160, 0, 17], 4), ([0, 102, 170], 8)] {
            let lines: Vec<_> = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line {
                        x,
                        y,
                        x2,
                        y2,
                        color,
                        ..
                    } if *color == expected => Some([*x, *y, *x2, *y2]),
                    _ => None,
                })
                .collect();
            assert_eq!(lines.len(), count);
            assert!(
                lines
                    .iter()
                    .all(|[x, y, x2, y2]| (y - y2).abs() < 0.01 && x2 > x)
            );
        }
        let highlights = pages[0]
            .draws
            .iter()
            .filter(|draw| {
                matches!(
                    draw,
                    Draw::Path {
                        fill: Some([255, 255, 0, 255]),
                        ..
                    }
                )
            })
            .count();
        assert_eq!(highlights, 4);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }
}

#[test]
fn header_table_draws_grid_fills_and_page_fields_on_every_page() {
    let temp = Temp::new();
    let body = paragraph("BODY1", false) + &paragraph("BODY2", true);
    let original = fixture(&temp, "", "", &body);
    let path = temp.0.join("header-table.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>BEFORE</w:t></w:r></w:p><w:tbl>
        <w:tblPr><w:tblW w:w="2000" w:type="dxa"/><w:jc w:val="center"/><w:tblBorders><w:top w:val="single" w:sz="8" w:color="123456"/></w:tblBorders></w:tblPr>
        <w:tblGrid><w:gridCol w:w="800"/><w:gridCol w:w="1200"/></w:tblGrid>
        <w:tr><w:trPr><w:trHeight w:val="800" w:hRule="exact"/></w:trPr>
        <w:tc><w:tcPr><w:gridSpan w:val="2"/><w:shd w:fill="E1F2F3"/><w:vAlign w:val="center"/></w:tcPr>
        <w:p><w:r><w:t>表のページ </w:t></w:r><w:fldSimple w:instr="PAGE"><w:r><w:t>99</w:t></w:r></w:fldSimple></w:p>
        </w:tc></w:tr></w:tbl><w:p><w:r><w:t>AFTER</w:t></w:r></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    for pass in 0..2 {
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        for (i, page) in pages.iter().enumerate() {
            let text = texts(page);
            assert!(
                text.contains(&format!("BEFORE表のページ {}AFTER", i + 1)),
                "{text:?}"
            );
            let (x, y, w, h) = page
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Rect {
                        x,
                        y,
                        w,
                        h,
                        color: [225, 242, 243],
                    } => Some((*x, *y, *w, *h)),
                    _ => None,
                })
                .unwrap();
            assert_eq!((x, w, h), (80., 100., 40.));
            assert!(page.draws.iter().any(|draw| matches!(
                draw,
                Draw::Line {
                    color: [18, 52, 86],
                    ..
                }
            )));
            let body_y = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == "B" => Some(g.y),
                    _ => None,
                })
                .fold(0., f32::max);
            assert!(body_y > y + h);
        }
        if pass == 0 {
            let Content::Text(paragraphs) = &mut doc.content else {
                panic!()
            };
            paragraphs[0].text = "BODY1 edited".into();
            let saved = temp.0.join("header-table-saved.docx");
            formats::save(&mut doc, &saved).unwrap();
            doc = formats::open(&saved).unwrap();
        }
    }
}

#[test]
fn floating_header_pictures_follow_page_anchors_and_text_layer_order() {
    use image::ImageEncoder;
    let temp = Temp::new();
    let body = paragraph("BODY1", false) + &paragraph("BODY2", true);
    let original = fixture(&temp, "", "", &body);
    let path = temp.0.join("floating-header.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
    let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let pic = "http://schemas.openxmlformats.org/drawingml/2006/picture";
    let picture = |position: &str, attributes: &str| {
        format!(
            r#"<w:r><w:drawing><p:anchor {attributes}>{position}<p:extent cx="457200" cy="304800"/><p:wrapNone/><d:graphic><d:graphicData uri="{pic}"><i:pic><i:blipFill><d:blip r:embed="logo"/></i:blipFill></i:pic></d:graphicData></d:graphic></p:anchor></w:drawing></w:r>"#
        )
    };
    let behind = picture(
        r#"<p:simplePos x="63500" y="508000"/>"#,
        r#"simplePos="1" behindDoc="1" relativeHeight="5""#,
    );
    let front = picture(
        r#"<p:positionH relativeFrom="margin"><p:align>right</p:align></p:positionH><p:positionV relativeFrom="page"><p:posOffset>635000</p:posOffset></p:positionV>"#,
        r#"behindDoc="0" relativeHeight="1""#,
    );
    let local = picture(
        r#"<p:positionH relativeFrom="character"><p:posOffset>38100</p:posOffset></p:positionH><p:positionV relativeFrom="line"><p:posOffset>25400</p:posOffset></p:positionV>"#,
        r#"behindDoc="0" relativeHeight="2""#,
    );
    let wrapped = "日本語".repeat(9);
    let header = format!(
        r#"<w:hdr xmlns:w="{W}" xmlns:p="{wp}" xmlns:d="{a}" xmlns:i="{pic}" xmlns:r="{R}"><w:p><w:r><w:t>HEADER</w:t><w:br/><w:t>{wrapped}</w:t></w:r>{front}{behind}{local}<w:r><w:t>Z</w:t></w:r></w:p></w:hdr>"#
    );
    let ruby_header = header.replace("<w:t>Z</w:t>", "<w:ruby><w:rt><w:r><w:t>ぜ</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>Z</w:t></w:r></w:rubyBase></w:ruby>");
    let without_local = header.replace(&local, "");
    let table_header = header
        .replace("<p:anchor ", r#"<p:anchor layoutInCell="0" "#)
        .replace(
            "<w:p>",
            r#"<w:p><w:r><w:t>BEFORE</w:t></w:r></w:p><w:tbl>
            <w:tblPr><w:tblW w:type="dxa" w:w="3400"/><w:jc w:val="center"/></w:tblPr>
            <w:tblGrid><w:gridCol w:w="3400"/></w:tblGrid><w:tr>
            <w:trPr><w:trHeight w:val="1600" w:hRule="exact"/></w:trPr>
            <w:tc><w:tcPr><w:vAlign w:val="bottom"/></w:tcPr><w:p>"#,
        )
        .replace("</w:p></w:hdr>", "</w:p></w:tc></w:tr></w:tbl></w:hdr>");
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="logo" Type="{R}/image" Target="../media/floating.png"/></Relationships>"#
    );
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[0, 0, 255, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.parts.insert(
        "word/parts/_rels/header0.xml.rels".into(),
        rels.into_bytes(),
    );
    package.parts.insert("word/media/floating.png".into(), png);
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for page in &pages {
        let images = page
            .draws
            .iter()
            .enumerate()
            .filter_map(|(index, draw)| match draw {
                Draw::Image { x, y, w, h, .. } => Some((index, [*x, *y, *w, *h])),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 3);
        assert_eq!(images[0].1, [5., 40., 36., 24.]);
        assert_eq!(images[1].1, [194., 50., 36., 24.]);
        let body = page
            .draws
            .iter()
            .position(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == "B"))
            .unwrap();
        assert!(images[0].0 < body && body < images[1].0);
        let glyph = |ch| {
            page.draws
                .iter()
                .find_map(|d| match d {
                    Draw::Glyph(g) if g.unicode == ch => Some(g),
                    _ => None,
                })
                .unwrap()
        };
        let [x, y, w, h] = images[2].1;
        assert_eq!((w, h), (36., 24.));
        assert!((x - glyph("Z").x - 3.).abs() < 0.5);
        assert!(y > glyph("H").y + 10. && y < glyph("Z").y);
        assert!(!texts(page).contains('\u{fffc}'));
    }
    let ruby_path = temp.0.join("floating-header-ruby.docx");
    package
        .parts
        .insert("word/parts/header0.xml".into(), ruby_header.into_bytes());
    package.write(&ruby_path).unwrap();
    let ruby_pages = layout::pages(&formats::open(&ruby_path).unwrap(), &mut engine).unwrap();
    assert_eq!(ruby_pages.len(), 2);
    for page in &ruby_pages {
        let glyph = |text| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == text => Some(g),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph("ぜ").y < glyph("Z").y);
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { x, y, .. }
            if (*x - glyph("Z").x - 3.).abs() < 0.5 && *y < glyph("Z").y))
        );
    }
    let control = temp.0.join("floating-header-control.docx");
    package
        .parts
        .insert("word/parts/header0.xml".into(), without_local.into_bytes());
    package.write(&control).unwrap();
    let without = layout::pages(&formats::open(&control).unwrap(), &mut engine).unwrap();
    let character = |page: &layout::Page| {
        page.draws
            .iter()
            .find_map(|d| match d {
                Draw::Glyph(g) if g.unicode == "Z" => Some([g.x, g.y]),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(
        pages.iter().map(character).collect::<Vec<_>>(),
        without.iter().map(character).collect::<Vec<_>>()
    );
    let in_cell_header = table_header.replace(r#"layoutInCell="0""#, r#"layoutInCell="1""#);
    package
        .parts
        .insert("word/parts/header0.xml".into(), table_header.into_bytes());
    let table_path = temp.0.join("floating-header-table.docx");
    package.write(&table_path).unwrap();
    let mut doc = formats::open(&table_path).unwrap();
    formats::save(&mut doc, &table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    let table_pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(table_pages.len(), 2);
    let local_y = pages[0]
        .draws
        .iter()
        .rev()
        .find_map(|draw| match draw {
            Draw::Image { y, .. } => Some(*y),
            _ => None,
        })
        .unwrap();
    let baseline_offset = character(&pages[0])[1] - local_y;
    for page in &table_pages {
        let coordinates: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Image { x, y, .. } => Some([*x, *y]),
                _ => None,
            })
            .collect();
        let [behind, front, local] = coordinates.as_slice() else {
            panic!("expected three floating images, got {coordinates:?}");
        };
        assert_eq!(*behind, [5., 40.]);
        assert_eq!(*front, [194., 50.]);
        let [x, y] = character(page);
        assert!((local[0] - x - 3.).abs() < 0.5);
        assert!((y - local[1] - baseline_offset).abs() < 0.5);
        assert!(local[1] > 40.);
    }
    let auto_height_header =
        in_cell_header.replace(r#"<w:trHeight w:val="1600" w:hRule="exact"/>"#, "");
    package
        .parts
        .insert("word/parts/header0.xml".into(), in_cell_header.into_bytes());
    package.write(&table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    for page in layout::pages(&doc, &mut engine).unwrap() {
        let mut clip = None;
        let mut images = Vec::new();
        for (index, draw) in page.draws.iter().enumerate() {
            match draw {
                Draw::Clip { x, y, w, h } if *h == 80. => clip = Some([*x, *y, *w]),
                Draw::EndClip => clip = None,
                Draw::Image { x, y, .. } => {
                    let [left, top, width] = clip.expect("image is clipped to its cell");
                    images.push((index, [*x - left, *y - top], width));
                }
                _ => {}
            }
        }
        let [(behind, offset, _), (front, front_offset, width), (_, _, _)] = images.as_slice()
        else {
            panic!("expected three cell images, got {images:?}");
        };
        for (actual, expected) in [(*offset, [5., 40.]), (*front_offset, [width - 36., 50.])] {
            assert!((actual[0] - expected[0]).abs() < 0.001);
            assert!((actual[1] - expected[1]).abs() < 0.001);
        }
        let glyph = page
            .draws
            .iter()
            .position(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == "Z"))
            .unwrap();
        assert!(*behind < glyph && glyph < *front);
    }
    package.parts.insert(
        "word/parts/header0.xml".into(),
        auto_height_header.into_bytes(),
    );
    package.write(&table_path).unwrap();
    let mut doc = formats::open(&table_path).unwrap();
    formats::save(&mut doc, &table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for page in &pages {
        let mut cell_bottom = None;
        let mut count = 0;
        for draw in &page.draws {
            match draw {
                Draw::Clip { y, h, w, .. } if *w == 170. => {
                    assert!((74. ..80.).contains(h), "unexpected auto row height: {h}");
                    cell_bottom = Some(y + h);
                }
                Draw::EndClip => cell_bottom = None,
                Draw::Image { y, h, .. } => {
                    assert!(y + h <= cell_bottom.unwrap() + 0.001);
                    count += 1;
                }
                _ => {}
            }
        }
        assert_eq!(count, 3);
    }
    let wide_picture = picture(
        r#"<p:simplePos x="254000" y="0"/>"#,
        r#"simplePos="1" layoutInCell="1""#,
    )
    .replace(r#"cx="457200""#, r#"cx="1143000""#);
    let autofit = format!(
        r#"<w:hdr xmlns:w="{W}" xmlns:p="{wp}" xmlns:d="{a}" xmlns:i="{pic}" xmlns:r="{R}">
        <w:tbl><w:tblPr><w:tblLayout w:type="autofit"/>
        <w:tblCellMar><w:left w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr>
        <w:tblGrid><w:gridCol w:w="400"/></w:tblGrid>
        <w:tr><w:tc><w:p><w:r><w:t>X</w:t></w:r>{wide_picture}</w:p></w:tc></w:tr>
        </w:tbl></w:hdr>"#
    );
    let fixed_picture = picture(
        r#"<p:simplePos x="63500" y="0"/>"#,
        r#"simplePos="1" layoutInCell="1" behindDoc="1""#,
    );
    let vertical_autofit = autofit
        .replace(&wide_picture, &fixed_picture)
        .replace("<w:t>X</w:t>", "<w:t>縦書き本文</w:t>")
        .replace(
            "<w:tr><w:tc>",
            r#"<w:tr><w:trPr><w:trHeight w:val="1600" w:hRule="exact"/></w:trPr>
            <w:tc><w:tcPr><w:textDirection w:val="tbRl"/></w:tcPr>"#,
        );
    let padded_autofit = autofit
        .replace(
            "<w:tblCellMar>",
            r#"<w:tblCellMar><w:top w:w="100" w:type="dxa"/><w:bottom w:w="140" w:type="dxa"/>"#,
        )
        .replace(r#"y="0""#, r#"y="254000""#);
    package
        .parts
        .insert("word/parts/header0.xml".into(), autofit.into_bytes());
    package.write(&table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    for page in layout::pages(&doc, &mut engine).unwrap() {
        assert!(page.draws.iter().any(|draw| matches!(
            draw,
            Draw::Clip {
                x: 30.,
                w: 110.,
                ..
            }
        )));
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { x: 50., w: 90., .. }))
        );
    }
    let mut check_padded = |alignment| {
        let xml = padded_autofit.replace(
            "<w:tc>",
            &format!(r#"<w:tc><w:tcPr><w:vAlign w:val="{alignment}"/></w:tcPr>"#),
        );
        package
            .parts
            .insert("word/parts/header0.xml".into(), xml.into_bytes());
        package.write(&table_path).unwrap();
        let doc = formats::open(&table_path).unwrap();
        layout::pages(&doc, &mut engine)
            .unwrap()
            .iter()
            .map(|page| {
                let (top, height) = page
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Clip {
                            x: 30.,
                            w: 110.,
                            y,
                            h,
                        } => Some((*y, *h)),
                        _ => None,
                    })
                    .unwrap();
                assert!((height - 44.).abs() < 0.01, "{height}");
                assert!(page.draws.iter().any(|draw| matches!(
                    draw, Draw::Image { y, h, .. } if (y + h - top - height).abs() < 0.01
                )));
                page.draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == "X" => Some(glyph.y),
                        _ => None,
                    })
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let top = check_padded("top");
    let bottom = check_padded("bottom");
    for (top, bottom) in top.into_iter().zip(bottom) {
        assert!(bottom - top > 10., "top = {top}, bottom = {bottom}");
    }
    package.parts.insert(
        "word/parts/header0.xml".into(),
        vertical_autofit.clone().into_bytes(),
    );
    package.write(&table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    for page in layout::pages(&doc, &mut engine).unwrap() {
        assert!(page.draws.iter().any(|draw| matches!(
            draw,
            Draw::Clip {
                x: 30.,
                w: 41.,
                h: 80.,
                ..
            }
        )));
        assert!(page.draws.iter().any(|draw| matches!(
            draw,
            Draw::Image {
                x: 35.,
                w: 36.,
                rotation: 0.,
                ..
            }
        )));
        let y = |text: &str| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        };
        assert!(y("縦") < y("文"));
    }
    let vertical_anchor = vertical_autofit
        .replace(r#"simplePos="1""#, r#"simplePos="0""#)
        .replace(
            r#"<p:simplePos x="63500" y="0"/>"#,
            r#"<p:positionH relativeFrom="character"><p:posOffset>0</p:posOffset></p:positionH><p:positionV relativeFrom="line"><p:posOffset>63500</p:posOffset></p:positionV>"#,
        );
    package.parts.insert(
        "word/parts/header0.xml".into(),
        vertical_anchor.into_bytes(),
    );
    package.write(&table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    for page in layout::pages(&doc, &mut engine).unwrap() {
        assert!(page.draws.iter().any(|draw| matches!(
            draw,
            Draw::Clip {
                x: 30.,
                w: 41.,
                h: 80.,
                ..
            }
        )));
        let glyph_y = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "縦" => Some(glyph.y),
                _ => None,
            })
            .unwrap();
        assert!(page.draws.iter().any(|draw| matches!(
            draw, Draw::Image { x: 30., y, h: 24., rotation: 0., .. } if *y > glyph_y + 35.
        )));
    }
    let wrapped_picture = picture(
        r#"<p:positionH relativeFrom="margin"><p:align>left</p:align></p:positionH><p:positionV relativeFrom="paragraph"><p:posOffset>254000</p:posOffset></p:positionV>"#,
        "",
    )
    .replace("<p:wrapNone/>", r#"<p:wrapTopAndBottom distT="25400" distB="63500"/>"#);
    let wrapped_header = format!(
        r#"<w:hdr xmlns:w="{W}" xmlns:p="{wp}" xmlns:d="{a}" xmlns:i="{pic}" xmlns:r="{R}">
        <w:p><w:pPr><w:spacing w:after="0" w:line="300" w:lineRule="exact"/></w:pPr>
        <w:r><w:t>甲</w:t><w:br/><w:ruby><w:rt><w:r><w:t>おつ</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>乙</w:t></w:r></w:rubyBase></w:ruby></w:r>{wrapped_picture}</w:p>
        <w:p><w:r><w:t>丙</w:t></w:r></w:p></w:hdr>"#
    );
    let page_picture = wrapped_picture
        .replace(r#"relativeFrom="paragraph""#, r#"relativeFrom="page""#)
        .replace("254000</p:posOffset>", "381000</p:posOffset>");
    let page_wrapped_header = wrapped_header.replace(&wrapped_picture, "").replace(
        "<w:t>丙</w:t></w:r>",
        &format!("<w:t>丙</w:t></w:r>{page_picture}"),
    );
    for header in [wrapped_header, page_wrapped_header] {
        package
            .parts
            .insert("word/parts/header0.xml".into(), header.into_bytes());
        package.write(&table_path).unwrap();
        let mut doc = formats::open(&table_path).unwrap();
        formats::save(&mut doc, &table_path).unwrap();
        let doc = formats::open(&table_path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        for page in pages {
            let glyph_y = |text| {
                page.draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(g) if g.unicode == text => Some(g.y),
                        _ => None,
                    })
                    .unwrap()
            };
            let (image_y, image_height) = page
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Image { y, h, .. } => Some((*y, *h)),
                    _ => None,
                })
                .unwrap();
            assert_eq!(image_y, 30.);
            assert!(glyph_y("甲") < image_y - 2.);
            assert!(glyph_y("乙") > image_y + image_height + 5.);
            assert!(glyph_y("お") > image_y + image_height + 5.);
            assert!(glyph_y("お") < glyph_y("乙"));
            assert!(glyph_y("丙") > glyph_y("乙"));
        }
    }
    let footer_picture = page_picture.replace("381000</p:posOffset>", "2286000</p:posOffset>");
    let wrapped_footer = format!(
        r#"<w:ftr xmlns:w="{W}" xmlns:p="{wp}" xmlns:d="{a}" xmlns:i="{pic}" xmlns:r="{R}">
        <w:p><w:pPr><w:spacing w:after="0" w:line="300" w:lineRule="exact"/></w:pPr>
        <w:r><w:t>末</w:t><w:br/><w:t>尾</w:t></w:r>{footer_picture}</w:p></w:ftr>"#
    );
    package.parts.insert(
        "word/parts/header0.xml".into(),
        format!(r#"<w:hdr xmlns:w="{W}"/>"#).into_bytes(),
    );
    package
        .parts
        .insert("word/parts/footer0.xml".into(), wrapped_footer.into_bytes());
    let rels = package.parts["word/parts/_rels/header0.xml.rels"].clone();
    package
        .parts
        .insert("word/parts/_rels/footer0.xml.rels".into(), rels);
    package.write(&table_path).unwrap();
    let mut doc = formats::open(&table_path).unwrap();
    formats::save(&mut doc, &table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for page in &pages {
        assert!(page.draws.iter().any(|draw| matches!(
            draw,
            Draw::Image {
                y: 180.,
                h: 24.,
                ..
            }
        )));
        let rows: Vec<_> = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(g) if matches!(g.unicode.as_str(), "末" | "尾") => Some(g.y),
                _ => None,
            })
            .collect();
        assert!(
            matches!(rows.as_slice(), [first, last] if first < last && *last < 178. && *last > 160.)
        );
    }
    let table_wrapped_header = format!(
        r#"<w:hdr xmlns:w="{W}" xmlns:p="{wp}" xmlns:d="{a}" xmlns:i="{pic}" xmlns:r="{R}">
        <w:tbl><w:tblGrid><w:gridCol w:w="2400"/></w:tblGrid>
        <w:tr><w:trPr><w:trHeight w:val="800" w:hRule="exact"/></w:trPr>
        <w:tc><w:p><w:r><w:t>表</w:t></w:r>{page_picture}</w:p></w:tc></w:tr>
        </w:tbl></w:hdr>"#
    );
    let cell_wrapped_header = table_wrapped_header
        .replace("<p:anchor ", r#"<p:anchor layoutInCell="1" "#)
        .replace(r#"<w:trHeight w:val="800" w:hRule="exact"/>"#, "")
        .replace(
            "<w:p><w:r><w:t>表</w:t></w:r>",
            r#"<w:p><w:pPr><w:spacing w:after="0" w:line="300" w:lineRule="exact"/></w:pPr>
            <w:r><w:t>前</w:t><w:br/><w:t>後</w:t></w:r>"#,
        );
    package.parts.insert(
        "word/parts/header0.xml".into(),
        table_wrapped_header.as_bytes().to_vec(),
    );
    package.parts.insert(
        "word/parts/footer0.xml".into(),
        format!(r#"<w:ftr xmlns:w="{W}"/>"#).into_bytes(),
    );
    package.write(&table_path).unwrap();
    let mut doc = formats::open(&table_path).unwrap();
    formats::save(&mut doc, &table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for page in pages {
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { y: 30., h: 24., .. }))
        );
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Clip { y: 59., h: 40., .. }))
        );
    }
    let anchor_extent = r#"<p:effectExtent l="0" t="38100" r="0" b="50800"/>"#;
    let wrap_tag = r#"<p:wrapTopAndBottom distT="25400" distB="63500"/>"#;
    let effect_header =
        table_wrapped_header.replace(wrap_tag, &format!("{anchor_extent}{wrap_tag}"));
    let override_header = effect_header.replace(
        wrap_tag,
        r#"<p:wrapTopAndBottom distT="25400" distB="63500"><p:effectExtent l="0" t="88900" r="0" b="139700"/></p:wrapTopAndBottom>"#,
    );
    for (header, expected_top) in [(effect_header, 63.), (override_header, 70.)] {
        package
            .parts
            .insert("word/parts/header0.xml".into(), header.into_bytes());
        package.write(&table_path).unwrap();
        let doc = formats::open(&table_path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        for page in pages {
            assert!(page.draws.iter().any(|draw| matches!(
                draw, Draw::Clip { y, h: 40., .. } if *y == expected_top
            )));
        }
    }
    package.parts.insert(
        "word/parts/header0.xml".into(),
        cell_wrapped_header.as_bytes().to_vec(),
    );
    package.write(&table_path).unwrap();
    let mut doc = formats::open(&table_path).unwrap();
    formats::save(&mut doc, &table_path).unwrap();
    let doc = formats::open(&table_path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for page in pages {
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { y: 40., h: 24., .. }))
        );
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Clip { y: 10., h, .. } if *h >= 74.))
        );
        let glyph_y = |text| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(g) if g.unicode == text => Some(g.y),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph_y("前") < 38.);
        assert!(glyph_y("後") > 69.);
    }
    let mut first_rows = Vec::new();
    for alignment in ["center", "bottom"] {
        let header = cell_wrapped_header
            .replace(
                "<w:trPr></w:trPr>",
                r#"<w:trPr><w:trHeight w:val="2800" w:hRule="exact"/></w:trPr>"#,
            )
            .replace(
                "<w:tc>",
                &format!(r#"<w:tc><w:tcPr><w:vAlign w:val="{alignment}"/></w:tcPr>"#),
            );
        package
            .parts
            .insert("word/parts/header0.xml".into(), header.into_bytes());
        package.write(&table_path).unwrap();
        let doc = formats::open(&table_path).unwrap();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        for page in &pages {
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Image { y: 40., h: 24., .. }))
            );
            let rows: Vec<_> = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(g) if matches!(g.unicode.as_str(), "前" | "後") => Some(g.y),
                    _ => None,
                })
                .collect();
            assert!(
                matches!(rows.as_slice(), [first, last] if 69. < *first && first < last && *last < 150.)
            );
            first_rows.push(rows[0]);
        }
    }
    assert!(first_rows[2] > first_rows[0] + 20., "{first_rows:?}");
}

#[test]
fn inline_header_picture_keeps_extent_and_text_order_through_save_and_pdf() {
    use image::ImageEncoder;
    let temp = Temp::new();
    let original = fixture(&temp, "", "", &paragraph("BODY", false));
    let path = temp.0.join("header-picture.docx");
    let mut package = original.package.as_deref().unwrap().clone();
    let wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
    let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let pic = "http://schemas.openxmlformats.org/drawingml/2006/picture";
    let header = format!(
        r#"<w:hdr xmlns:w="{W}" xmlns:p="{wp}" xmlns:d="{a}" xmlns:i="{pic}" xmlns:rel="{R}"><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:ruby><w:rt><w:r><w:t>まえ</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>前</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:drawing><p:inline><p:extent cx="457200" cy="304800"/><d:graphic><d:graphicData uri="{pic}"><i:pic><i:blipFill><d:blip rel:embed="logo"><d:grayscl/><d:alphaModFix amt="50%"/></d:blip><d:srcRect l="50000"/></i:blipFill></i:pic></d:graphicData></d:graphic></p:inline></w:drawing></w:r><w:r><w:t>後</w:t></w:r></w:p></w:hdr>"#
    );
    let header = header.replace(
        "<d:graphic>",
        r#"<p:effectExtent l="38100" t="88900" r="63500" b="50800"/><d:graphic>"#,
    );
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="logo" Type="{R}/image" Target="../media/logo.png"/></Relationships>"#
    );
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[255, 0, 0, 255, 0, 255, 0, 255],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    package
        .parts
        .insert("word/parts/header0.xml".into(), header.into_bytes());
    package.parts.insert(
        "word/parts/_rels/header0.xml.rels".into(),
        rels.into_bytes(),
    );
    package.parts.insert("word/media/logo.png".into(), png);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    let saved = temp.0.join("header-picture-saved.docx");
    let mut engine = TextEngine::default();
    for pass in 0..2 {
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let draws = &pages[0].draws;
        let glyph = |text| {
            draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph("ま").y < glyph("前").y);
        let (x, y, w, h, image) = draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image {
                    x, y, w, h, image, ..
                } => Some((*x, *y, *w, *h, image)),
                _ => None,
            })
            .unwrap();
        assert_eq!((w, h), (36., 24.));
        assert_eq!(image.width, 1);
        assert!(matches!(image.pixels.as_slice(), [r, g, b, 128]
            if r == g && g == b && *r > 0 && *r < 255));
        assert!(glyph("前").x + 3. < x && glyph("後").x >= x + w + 5. - 0.1);
        assert!((glyph("後").y - y - h - 4.).abs() < 0.1);
        assert!(y > 17.);
        assert!(glyph("B").y > y + h);
        assert!(!texts(&pages[0]).contains('\u{fffc}'));
        if pass == 0 {
            let Content::Text(paragraphs) = &mut doc.content else {
                panic!()
            };
            paragraphs[0].text = "BODY edited".into();
            formats::save(&mut doc, &saved).unwrap();
            let saved_package = formats::Package::read(&saved).unwrap();
            for part in ["word/parts/header0.xml", "word/media/logo.png"] {
                assert_eq!(saved_package.parts[part], package.parts[part]);
            }
            doc = formats::open(&saved).unwrap();
        } else {
            assert!(texts(&pages[0]).contains("BODY edited"));
            let pdf = temp.0.join("header-picture.pdf");
            assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
            let pdf = std::fs::read(pdf).unwrap();
            let pdf = String::from_utf8_lossy(&pdf);
            assert!(pdf.contains("/Subtype /Image"));
            assert!(pdf.contains("/SMask"));
        }
    }
}

#[test]
fn disabled_and_missing_variants_respect_first_page_and_number_parity() {
    let temp = Temp::new();
    let mut doc = fixture(
        &temp,
        "<a:titlePg a:val=\"0\"/><a:pgNumType a:start=\"4\" a:fmt=\"upperRoman\"/>",
        "<a:evenAndOddHeaders a:val=\"0\"/>",
        &three(),
    );
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    for (i, number) in ["IV", "V", "VI"].iter().enumerate() {
        assert!(texts(&pages[i]).contains(&format!("H0 Tiếng Việt {number} / 3")));
    }
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = String::from_utf8(package.parts["word/document.xml"].clone())
        .unwrap()
        .replace("<a:titlePg a:val=\"0\"/>", "<a:titlePg/>")
        .replace("<a:headerReference a:type=\"first\" z:id=\"header1\"/>", "");
    package
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    package.parts.insert(
        "word/options.xml".into(),
        format!(r#"<a:settings xmlns:a="{W}"><a:evenAndOddHeaders/></a:settings>"#).into_bytes(),
    );
    let path = temp.0.join("missing-first.docx");
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert!(!texts(&pages[0]).contains("H0"));
    assert!(!texts(&pages[0]).contains("H1"));
    assert!(texts(&pages[1]).contains("H0 Tiếng Việt V / 3"));
    assert!(texts(&pages[2]).contains("H2 Tiếng Việt VI / 3"));
}

#[test]
fn header_growth_reserves_body_space_and_recalculates_total_pages() {
    let temp = Temp::new();
    let bodies = (0..15)
        .map(|i| paragraph(&format!("LINE{i:02}"), false))
        .collect::<String>();
    let mut doc = fixture(&temp, "", "", &bodies);
    let mut engine = TextEngine::default();
    let before = layout::pages(&doc, &mut engine).unwrap();
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t>HEADER ONE</w:t><w:br/><w:t>HEADER TWO</w:t><w:br/><w:t>HEADER THREE</w:t><w:br/><w:t>HEADER FOUR</w:t></w:r></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), xml.into_bytes());
    let path = temp.0.join("large.docx");
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let after = layout::pages(&doc, &mut engine).unwrap();
    assert!(after.len() > before.len());
    let all = after.iter().map(texts).collect::<String>();
    for i in 0..15 {
        assert_eq!(all.matches(&format!("LINE{i:02}")).count(), 1);
    }
    for page in &after {
        let text = texts(page);
        assert!(text.contains(&format!("/ {}", after.len())));
        let mut header_bottom = 0_f32;
        let mut first_body = f32::MAX;
        for d in &page.draws {
            if let Draw::Glyph(g) = d {
                if g.unicode == "H" {
                    header_bottom = header_bottom.max(g.y);
                }
                if g.unicode == "L" {
                    first_body = first_body.min(g.y);
                }
            }
        }
        assert!(first_body > header_bottom);
    }
}

#[test]
fn unsupported_and_locked_fields_keep_cached_results_without_external_access() {
    let temp = Temp::new();
    let mut doc = fixture(&temp, "", "", &paragraph("BODY", false));
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:fldSimple w:instr=" INCLUDETEXT https://example.invalid/private "><w:r><w:t>CACHED ONLY </w:t></w:r></w:fldSimple><w:fldSimple w:instr=" PAGE " w:fldLock="1"><w:r><w:t>LOCKED99 </w:t></w:r></w:fldSimple><w:fldSimple w:instr=" PAGE \* roman "><w:r><w:t>old</w:t></w:r></w:fldSimple></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), xml.into_bytes());
    let path = temp.0.join("fields.docx");
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(texts(&pages[0]).contains("CACHED ONLY LOCKED99 i"));
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = String::from_utf8(package.parts["word/_rels/document.xml.rels"].clone())
        .unwrap()
        .replace(
            "Target=\"parts/header0.xml\"",
            "Target=\"https://example.invalid/header.xml\" TargetMode=\"External\"",
        );
    package
        .parts
        .insert("word/_rels/document.xml.rels".into(), xml.into_bytes());
    let path = temp.0.join("external.docx");
    package.write(&path).unwrap();
    let mut external = formats::open(&path).unwrap();
    assert!(external.warnings.iter().any(|w| w.contains("外部参照")));
    assert!(layout::pages(&external, &mut TextEngine::default()).is_err());
    let saved = temp.0.join("external-saved.docx");
    formats::save(&mut external, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts["word/_rels/document.xml.rels"],
        package.parts["word/_rels/document.xml.rels"]
    );
}

#[test]
fn page_furniture_and_repeating_table_headers_share_the_reserved_body_region() {
    let temp = Temp::new();
    let mut body = String::from("<a:tbl><a:tblGrid><a:gridCol a:w=\"3000\"/></a:tblGrid>");
    body.push_str("<a:tr><a:trPr><a:tblHeader/></a:trPr><a:tc>");
    body.push_str(&paragraph("TABLE HEADING", false));
    body.push_str("</a:tc></a:tr>");
    for i in 0..25 {
        body.push_str("<a:tr><a:tc>");
        body.push_str(&paragraph(&format!("ROW{i:02}"), false));
        body.push_str("</a:tc></a:tr>");
    }
    body.push_str("</a:tbl>");
    let doc = fixture(&temp, "", "<a:evenAndOddHeaders/>", &body);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages.len() > 2);
    let all = pages.iter().map(texts).collect::<String>();
    for i in 0..25 {
        assert_eq!(all.matches(&format!("ROW{i:02}")).count(), 1);
    }
    for (i, page) in pages.iter().enumerate() {
        let text = texts(page);
        assert_eq!(text.matches("TABLE HEADING").count(), 1);
        assert!(text.contains(&format!(
            "H{} Tiếng Việt {} / {}",
            if i % 2 == 0 { 0 } else { 2 },
            i + 1,
            pages.len()
        )));
    }
}

#[test]
fn an_unused_default_header_does_not_reduce_a_first_page_only_document() {
    let temp = Temp::new();
    let doc = fixture(&temp, "<a:titlePg/>", "", &paragraph("BODY", false));
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    package.parts.insert("word/parts/header0.xml".into(),format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:rPr><w:sz w:val="800"/></w:rPr><w:t>UNUSED</w:t></w:r></w:p></w:hdr>"#).into_bytes());
    let path = temp.0.join("unused.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(texts(&pages[0]).contains("H1 Tiếng Việt 1 / 1"));
}

#[test]
fn locked_nested_results_are_frozen_and_flat_field_nesting_is_bounded() {
    let temp = Temp::new();
    let doc = fixture(&temp, "", "", &paragraph("BODY", false));
    let mut package = (**doc.package.as_ref().unwrap()).clone();
    let xml = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:fldSimple w:instr=" PAGE " w:fldLock="1"><w:fldSimple w:instr=" PAGE "><w:r><w:t>LOCKEDINNER42</w:t></w:r></w:fldSimple></w:fldSimple></w:p></w:hdr>"#
    );
    package
        .parts
        .insert("word/parts/header0.xml".into(), xml.into_bytes());
    let path = temp.0.join("locked-nested.docx");
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(texts(&pages[0]).contains("LOCKEDINNER42"));
    let mut xml = format!(r#"<w:hdr xmlns:w="{W}"><w:p>"#);
    for _ in 0..65 {
        xml.push_str(r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#);
    }
    xml.push_str("<w:r><w:t>CACHED</w:t></w:r>");
    for _ in 0..65 {
        xml.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
    }
    xml.push_str("</w:p></w:hdr>");
    package
        .parts
        .insert("word/parts/header0.xml".into(), xml.into_bytes());
    let path = temp.0.join("deep.docx");
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(doc.warnings.iter().any(|w| w.contains("深すぎ")));
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
    let saved = temp.0.join("deep-saved.docx");
    formats::save(&mut doc, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts["word/parts/header0.xml"],
        package.parts["word/parts/header0.xml"]
    );
}
