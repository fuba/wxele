use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    layout::{self, Draw, TextEngine},
    model::*,
};
fn paragraph(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        style: Style::default(),
        page_break_before: false,
        format: ParagraphFormat {
            line: Some(ParagraphLineSpacing::Exact(20.)),
            after: Some(0.),
            ..Default::default()
        },
    }
}

#[test]
fn formatted_iteration_mark_stays_with_the_previous_character() {
    let temp = Temp::new();
    let path = temp.0.join("iteration-mark.docx");
    formats::save(&mut document(vec![paragraph("Body")]), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    for enabled in [true, false] {
        let flag = u8::from(enabled);
        let xml = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
            <w:p><w:pPr><w:kinsoku w:val="{flag}"/></w:pPr><w:r><w:t>漢字</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>〱</w:t></w:r><w:r><w:t>山</w:t></w:r></w:p>
            <w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:left="5890" w:right="5890" w:top="720" w:bottom="720"/></w:sectPr>
            </w:body></w:document>"#
        );
        package
            .parts
            .insert("word/document.xml".into(), xml.into_bytes());
        package.write(&path).unwrap();
        let reopened = formats::open(&path).unwrap();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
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
        let mark = glyph("〱");
        assert_eq!(mark.weight, cosmic_text::Weight::BOLD);
        assert_eq!((mark.y - glyph("字").y).abs() < 1., enabled);
    }
}

#[test]
fn right_vertical_ruby_reserves_space_next_to_horizontal_body() {
    let temp = Temp::new();
    let path = temp.0.join("side-ruby.docx");
    formats::save(&mut document(vec![paragraph("Body")]), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), r#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="rightVertical"/><w:hps w:val="12"/></w:rubyPr>
              <w:rt><w:r><w:t>とうきょう</w:t></w:r></w:rt>
              <w:rubyBase><w:r><w:t>東京</w:t></w:r></w:rubyBase>
            </w:ruby><w:t>駅</w:t></w:r></w:p>
            <w:p><w:r><w:t>次</w:t></w:r></w:p>
            <w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr>
          </w:body>
        </w:document>"#.as_bytes().to_vec());
    package.write(&path).unwrap();
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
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
    let (base, next) = (glyph("京"), glyph("駅"));
    assert!((base.y - next.y).abs() < 0.1);
    let mut previous_y = f32::NEG_INFINITY;
    for kana in ["と", "う", "き", "ょ"] {
        let reading = glyph(kana);
        assert_eq!(reading.rotation, 0.);
        assert!(reading.x >= base.x + base.advance - 0.1);
        assert!(reading.x + reading.size <= next.x + 0.1);
        assert!(reading.y > previous_y);
        previous_y = reading.y;
    }
    assert!(glyph("次").y > base.y);
}

#[test]
fn wrapped_right_vertical_ruby_uses_the_side_of_each_line() {
    let temp = Temp::new();
    let path = temp.0.join("wrapped-side-ruby.docx");
    formats::save(&mut document(vec![paragraph("Body")]), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), r#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:pPr><w:widowControl w:val="0"/></w:pPr><w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="rightVertical"/><w:hps w:val="12"/>
              <w:hpsBaseText w:val="48"/></w:rubyPr>
              <w:rt><w:r><w:t>あいうえおか</w:t></w:r></w:rt>
              <w:rubyBase><w:r><w:t>山川海</w:t></w:r></w:rubyBase>
            </w:ruby><w:t>駅</w:t></w:r></w:p>
            <w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:left="5700" w:right="5700" w:top="360" w:bottom="360"/></w:sectPr>
          </w:body>
        </w:document>"#.as_bytes().to_vec());
    package.write(&path).unwrap();
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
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
    let mut previous = f32::NEG_INFINITY;
    for (base, reading) in [
        ("山", ["あ", "い"]),
        ("川", ["う", "え"]),
        ("海", ["お", "か"]),
    ] {
        let base = glyph(base);
        let [first, second] = reading.map(glyph);
        assert!(base.y > previous);
        assert!(first.y > previous && second.y > first.y);
        for ruby in [first, second] {
            assert_eq!(ruby.rotation, 0.);
            assert!(ruby.x >= base.x + base.advance - 0.1);
            assert!(ruby.x + ruby.size <= 327.1);
        }
        previous = base.y;
    }
    let source = package.parts.get_mut("word/document.xml").unwrap();
    *source = std::str::from_utf8(source)
        .unwrap()
        .replace(r#"w:h="15840""#, r#"w:h="1760""#)
        .into_bytes();
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
    let location = |text| {
        let matches: Vec<_> = pages
            .iter()
            .enumerate()
            .flat_map(|(page, layout)| {
                layout.draws.iter().filter_map(move |draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some((page, glyph)),
                    _ => None,
                })
            })
            .collect();
        assert_eq!(matches.len(), 1, "{text}");
        matches[0]
    };
    let mut page_order = Vec::new();
    for (base, readings) in [
        ("山", ["あ", "い"]),
        ("川", ["う", "え"]),
        ("海", ["お", "か"]),
    ] {
        let (page, base) = location(base);
        page_order.push(page);
        for text in readings {
            let (reading_page, reading) = location(text);
            assert_eq!(reading_page, page, "{text}");
            assert!(reading.x >= base.x + base.advance - 0.1);
        }
    }
    assert!(page_order.is_sorted());
    assert!(page_order[2] > page_order[0]);
}

#[test]
fn vertical_section_places_upright_body_and_ruby_on_portrait_paper() {
    let temp = Temp::new();
    let path = temp.0.join("vertical-body.docx");
    formats::save(&mut document(vec![paragraph("Body")]), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), r#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:r><w:ruby><w:rt><w:r><w:t>ﾔﾏ〱</w:t></w:r></w:rt>
              <w:rubyBase><w:r><w:t>山〻</w:t></w:r></w:rubyBase></w:ruby><w:t>A1—川Ａｂ２￥ﾡㄍ🈁&#xFE0F;</w:t></w:r></w:p>
            <w:p><w:pPr><w:spacing w:line="480" w:lineRule="exact"/></w:pPr><w:r><w:t>海①㋐㎜㍻㌔</w:t></w:r></w:p>
            <w:p><w:r><w:t>第</w:t></w:r><w:r><w:rPr>
              <w:color w:val="0066AA"/><w:u w:val="single" w:color="A00011"/><w:strike/><w:highlight w:val="yellow"/>
              <w:eastAsianLayout w:vert="1"/></w:rPr>
              <w:t>4</w:t><w:t>2</w:t></w:r><w:r><w:t>章</w:t></w:r></w:p>
            <w:p><w:r><w:rPr><w:rFonts w:ascii="Arial" w:eastAsia="sans-serif"/>
              <w:eastAsianLayout w:vert="true"/></w:rPr><w:t>７月8</w:t></w:r></w:p>
            <w:p><w:r><w:ruby><w:rt><w:r><w:t>｢ｶﾞｰ｣｡､﹁﹂︙</w:t></w:r></w:rt>
              <w:rubyBase><w:r><w:t>画</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>
            <w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:textDirection w:val="tbRl"/></w:sectPr>
          </w:body>
        </w:document>"#.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!((pages[0].width, pages[0].height), (612., 792.));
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
    assert_eq!(glyph("山").rotation, 0.);
    assert_eq!(glyph("A").rotation, 90.);
    assert_eq!(glyph("1").rotation, 90.);
    for text in ["Ａ", "ｂ", "２", "￥", "ﾡ", "ㄍ", "🈁\u{fe0f}"] {
        assert_eq!(glyph(text).rotation, 0.);
    }
    assert!(glyph("山").y < glyph("A").y);
    assert!(glyph("A").y < glyph("—").y && glyph("—").y < glyph("川").y);
    assert!(glyph("Ａ").y < glyph("ｂ").y && glyph("ｂ").y < glyph("２").y);
    assert!(glyph("海").x < glyph("山").x);
    for text in ["①", "㋐", "㎜", "㍻", "㌔"] {
        assert_eq!(glyph(text).rotation, 0., "{text}");
    }
    assert!(glyph("①").y < glyph("㋐").y && glyph("㋐").y < glyph("㎜").y);
    assert_eq!(glyph("4").rotation, 0.);
    assert_eq!(glyph("2").rotation, 0.);
    assert!((glyph("4").y - glyph("2").y).abs() < 0.01);
    assert!(glyph("4").x < glyph("2").x);
    assert!(glyph("第").y < glyph("4").y && glyph("4").y < glyph("章").y);
    for expected in [[160, 0, 17], [0, 102, 170]] {
        let line = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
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
            .unwrap();
        assert!((line[1] - line[3]).abs() < 0.01 && line[2] > line[0]);
    }
    let highlight = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Path {
                commands,
                fill: Some([255, 255, 0, 255]),
                ..
            } => Some(commands),
            _ => None,
        })
        .unwrap();
    use wxele::model::PathCommand;
    let [PathCommand::Move([x, y]), PathCommand::Line([x2, y2]), ..] = highlight.as_slice() else {
        panic!("expected a highlight rectangle");
    };
    assert!((y - y2).abs() < 0.01 && x2 > x);
    let [digit, month, final_digit] = ["７", "月", "8"].map(glyph);
    assert_eq!(
        [digit.rotation, month.rotation, final_digit.rotation],
        [0.; 3]
    );
    assert!((digit.y - month.y).abs() < 0.1 && (month.y - final_digit.y).abs() < 0.1);
    assert!(digit.x < month.x && month.x < final_digit.x);
    assert_eq!(glyph("ﾔ").rotation, 0.);
    assert_eq!(glyph("ﾏ").rotation, 0.);
    assert!(glyph("ﾔ").x > glyph("山").x);
    assert!(glyph("ﾔ").y < glyph("ﾏ").y);
    assert_eq!(glyph("〻").rotation, 0.);
    assert_eq!(glyph("〱").rotation, 0.);
    assert!(glyph("〱").x > glyph("〻").x);
    assert!(glyph("ﾏ").y < glyph("〱").y);
    assert_eq!(glyph("ｶﾞ").rotation, 0.);
    assert!(glyph("ｶﾞ").x > glyph("画").x);
    assert!(glyph("ｰ").x > glyph("画").x);
    assert!(glyph("ｶﾞ").y < glyph("ｰ").y);
    for (before, after) in [("｢", "ｶﾞ"), ("ｰ", "｣"), ("｣", "｡"), ("｡", "､")] {
        assert!(glyph(before).y < glyph(after).y);
    }
    for text in ["﹁", "﹂", "︙"] {
        assert_eq!(glyph(text).rotation, 0., "{text}");
        assert!(glyph(text).x > glyph("画").x);
    }
    let mut horizontal = package.get("word/document.xml").unwrap();
    horizontal
        .child_mut("body")
        .unwrap()
        .child_mut("sectPr")
        .unwrap()
        .remove("textDirection");
    package.put("word/document.xml", &horizontal);
    let horizontal_path = temp.0.join("horizontal-ruby.docx");
    package.write(&horizontal_path).unwrap();
    let horizontal = layout::pages(&formats::open(&horizontal_path).unwrap(), &mut engine).unwrap();
    for text in ["ｰ", "｢", "｣"] {
        let original = horizontal[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap();
        let vertical = glyph(text);
        let substituted = (vertical.font, vertical.id) != (original.font, original.id);
        assert_eq!(
            vertical.rotation,
            if substituted { 0. } else { 90. },
            "{text}"
        );
    }
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::ClipPolygon(points) if points.iter().any(|point| point[1] == 792.)
    )));
    let pdf_path = temp.0.join("vertical-body.pdf");
    assert_eq!(
        wxele::pdf::export(&pages, &mut engine, &pdf_path).unwrap(),
        0
    );
    let bytes = std::fs::read(pdf_path).unwrap();
    assert!(
        bytes
            .windows(b"/ToUnicode".len())
            .any(|window| window == b"/ToUnicode")
    );
    assert!(
        bytes
            .windows(b"> <2014>".len())
            .any(|window| window == b"> <2014>")
    );
    let unicode = b"> <D83CDE01FE0F>";
    assert!(
        bytes
            .windows(unicode.len())
            .any(|window| window.eq_ignore_ascii_case(unicode))
    );
    let voiced_kana = b"> <FF76FF9E>";
    assert!(
        bytes
            .windows(voiced_kana.len())
            .any(|window| window.eq_ignore_ascii_case(voiced_kana))
    );
    let prolonged_mark = b"> <FF70>";
    assert!(
        bytes
            .windows(prolonged_mark.len())
            .any(|window| window.eq_ignore_ascii_case(prolonged_mark))
    );
    for source in [
        b"> <FF61>",
        b"> <FF62>",
        b"> <FF63>",
        b"> <FF64>",
        b"> <FE41>",
        b"> <FE42>",
        b"> <3031>",
        b"> <303B>",
        b"> <FE19>",
    ] {
        assert!(
            bytes
                .windows(source.len())
                .any(|window| window.eq_ignore_ascii_case(source))
        );
    }
}

#[test]
fn continuous_vertical_sections_share_a_page_and_flow_right_to_left() {
    let temp = Temp::new();
    let path = temp.0.join("continuous-vertical.docx");
    formats::save(&mut document(vec![paragraph("Body")]), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        r#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:pPr><w:sectPr><w:textDirection w:val="tbRl"/></w:sectPr></w:pPr>
              <w:r><w:t>山</w:t></w:r></w:p>
            <w:p><w:r><w:t>川</w:t></w:r></w:p>
            <w:sectPr><w:type w:val="continuous"/><w:textDirection w:val="tbRl"/></w:sectPr>
          </w:body>
        </w:document>"#
            .as_bytes()
            .to_vec(),
    );
    package.write(&path).unwrap();
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let glyphs: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .collect();
    assert_eq!(glyphs.len(), 2);
    assert_eq!(glyphs[0].unicode, "山");
    assert_eq!(glyphs[1].unicode, "川");
    assert!(glyphs[0].x > glyphs[1].x);
    assert!((glyphs[0].y - glyphs[1].y).abs() < 0.01);
}

#[test]
fn vertical_section_restarts_at_the_right_after_a_page_break_then_switches_to_horizontal() {
    let temp = Temp::new();
    let path = temp.0.join("vertical-sections.docx");
    formats::save(&mut document(vec![paragraph("Body")]), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        r#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:r><w:t>山川</w:t></w:r></w:p>
            <w:p><w:pPr><w:pageBreakBefore/><w:sectPr>
              <w:pgSz w:w="12240" w:h="15840"/>
              <w:pgMar w:left="1400" w:right="1000" w:top="2200" w:bottom="1600"/>
              <w:textDirection w:val="tbRl"/>
            </w:sectPr></w:pPr><w:r><w:t>海空</w:t></w:r></w:p>
            <w:p><w:r><w:t>水平</w:t></w:r></w:p>
            <w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr>
          </w:body>
        </w:document>"#
            .as_bytes()
            .to_vec(),
    );
    package.write(&path).unwrap();
    let pages = layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    let glyphs = |page: usize| {
        pages[page]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = glyphs(0);
    let second = glyphs(1);
    let third = glyphs(2);
    assert_eq!(
        [
            first[0].unicode.as_str(),
            second[0].unicode.as_str(),
            third[0].unicode.as_str()
        ],
        ["山", "海", "水"]
    );
    for page in [&first, &second] {
        assert!(page[0].x > 500.);
        assert!(page[0].y >= 110.);
        assert!(page[0].y < page[1].y);
    }
    assert!((first[0].x - second[0].x).abs() < 1.);
    assert!(third[0].x < third[1].x);
    assert!((third[0].y - third[1].y).abs() < 0.01);
}
#[test]
fn section_paper_codes_follow_word_pages_including_inserted_blank() {
    let temp = Temp::new();
    let path = temp.0.join("section-paper.docx");
    let mut doc = document(vec![paragraph("First"), paragraph("Last")]);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), br#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:pPr><w:sectPr><w:pgSz w:w="12240" w:h="15840" w:code="2"/></w:sectPr></w:pPr><w:r><w:t>First</w:t></w:r></w:p>
            <w:p><w:r><w:t>Last</w:t></w:r></w:p>
            <w:sectPr><w:type w:val="oddPage"/><w:pgSz w:w="24480" w:h="15840" w:orient="landscape" w:code="4"/></w:sectPr>
          </w:body>
        </w:document>"#.to_vec());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    for (page, (width, height, code)) in
        pages
            .iter()
            .zip([(612., 792., 2), (612., 792., 2), (1224., 792., 4)])
    {
        assert_eq!((page.width, page.height), (width, height));
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::PrintPaper(actual) if *actual == code))
        );
    }
    assert!(
        pages[1]
            .draws
            .iter()
            .all(|draw| matches!(draw, Draw::PrintPaper(_)))
    );
}

#[test]
fn character_indents_override_points_scale_with_font_and_zero_cancels_inheritance() {
    let temp = Temp::new();
    let path = temp.0.join("character-indents.docx");
    let mut doc = document(vec![paragraph("A")]);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    const STYLES: &[u8] = br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Normal" w:default="1"><w:pPr><w:ind w:left="1440" w:leftChars="200" w:rightChars="100" w:firstLineChars="100"/></w:pPr></w:style></w:styles>"#;
    package
        .parts
        .insert("word/styles.xml".into(), STYLES.to_vec());
    package.parts.insert("word/document.xml".into(),br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t>A &#x65E5;&#x672C;&#x8A9E; &#x1F980;</w:t></w:r></w:p><w:p><w:pPr><w:ind w:left="240"/></w:pPr><w:r><w:t>B</w:t></w:r></w:p><w:p><w:pPr><w:ind w:left="720" w:leftChars="0" w:right="360" w:rightChars="0" w:firstLine="240" w:firstLineChars="0"/></w:pPr><w:r><w:t>C</w:t></w:r></w:p></w:body></w:document>"#.to_vec());
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Text(p) = &doc.content else {
        panic!()
    };
    let first = p[0].format.indent.points(p[0].style.size);
    assert_eq!((first.left, first.right, first.first_line), (24., 12., 12.));
    assert_eq!(p[1].format.indent.left, 12.);
    assert_eq!(p[1].format.indent.points(12.).left, 24.);
    let zero = p[2].format.indent.points(12.);
    assert_eq!((zero.left, zero.right, zero.first_line), (36., 18., 12.));
    let before = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let x = |pages: &[layout::Page]| {
        pages[0]
            .draws
            .iter()
            .find_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g.x)
                } else {
                    None
                }
            })
            .unwrap()
    };
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].style.size = 20.;
    let after = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!((x(&after) - x(&before) - 24.).abs() < 0.1);
    for _ in 0..3 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Text(p) = &doc.content else {
            panic!()
        };
        assert_eq!(p[0].format.indent.left_chars, Some(2.));
        assert_eq!(p[0].format.indent.points(20.).left, 40.);
        let package = Package::read(&path).unwrap();
        assert_eq!(package.parts["word/styles.xml"], STYLES);
    }
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].format.indent.left = 18.;
    p[0].format.indent.left_chars = None;
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Text(p) = &doc.content else {
        panic!()
    };
    assert_eq!(p[0].format.indent.points(20.).left, 18.);
}
#[test]
fn first_line_and_hanging_indents_change_only_the_first_visual_line() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    for first_line in [24., -24.] {
        let mut doc = document(vec![paragraph(
            "A 日本語 中文 한국어 🦀 A A A A A A A A A A A A A A A A A A A A A\nB next line",
        )]);
        let Content::Text(p) = &mut doc.content else {
            panic!()
        };
        p[0].format.indent = ParagraphIndent {
            left: 36.,
            right: 0.,
            first_line,
            ..Default::default()
        };
        let pages = layout::pages(&doc, &mut engine).unwrap();
        let mut starts = Vec::new();
        for page in &pages {
            let mut previous = None;
            for draw in &page.draws {
                if let Draw::Glyph(g) = draw {
                    let y = (g.y * 100.).round() as i32;
                    if previous != Some(y) {
                        starts.push(g.x);
                        previous = Some(y);
                    }
                }
            }
        }
        assert!((starts[0] - (56. + first_line)).abs() < 0.1);
        assert!(starts.iter().skip(1).any(|x| (*x - 56.).abs() < 0.1));
        let text: String = pages
            .iter()
            .flat_map(|p| &p.draws)
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g.unicode.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(text.chars().filter(|c| *c == 'A').count(), 22);
        assert!(text.contains("日本語"));
        assert!(text.contains("B next line"));
        let path = temp.0.join(format!("first-{first_line}.docx"));
        for _ in 0..3 {
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let Content::Text(p) = &doc.content else {
                panic!()
            };
            assert_eq!(p[0].format.indent.first_line, first_line);
        }
    }
}
#[test]
fn inherited_logical_indents_allow_direct_physical_overrides() {
    let temp = Temp::new();
    let path = temp.0.join("inherited-indents.docx");
    let mut doc = document(vec![paragraph("A")]);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/styles.xml".into(), br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Normal" w:default="1"><w:pPr><w:ind w:start="720" w:end="360" w:hanging="240"/></w:pPr></w:style></w:styles>"#.to_vec());
    package.parts.insert("word/document.xml".into(), br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>A</w:t></w:r></w:p><w:p><w:pPr><w:ind w:left="240" w:firstLine="480"/></w:pPr><w:r><w:t>B</w:t></w:r></w:p><w:p><w:pPr><w:ind w:start="0" w:right="0" w:firstLine="0"/></w:pPr><w:r><w:t>C</w:t></w:r></w:p></w:body></w:document>"#.to_vec());
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Text(p) = &doc.content else {
        panic!()
    };
    assert_eq!(
        p[0].format.indent,
        ParagraphIndent {
            left: 36.,
            right: 18.,
            first_line: -12.,
            ..Default::default()
        }
    );
    assert_eq!(
        p[1].format.indent,
        ParagraphIndent {
            left: 12.,
            right: 18.,
            first_line: 24.,
            ..Default::default()
        }
    );
    assert_eq!(p[2].format.indent, ParagraphIndent::default());
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].format.indent = ParagraphIndent::default();
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Text(p) = &doc.content else {
        panic!()
    };
    assert_eq!(p[0].format.indent, ParagraphIndent::default());
}
#[test]
fn paragraph_side_indents_shift_text_reduce_width_and_roundtrip() {
    let temp = Temp::new();
    let mut doc = document(vec![paragraph(
        "日本語の段落 / Tiếng Việt 🦀 ABC ABC ABC ABC ABC ABC",
    )]);
    let mut engine = TextEngine::default();
    let base = layout::pages(&doc, &mut engine).unwrap();
    let first_x = |pages: &[layout::Page]| {
        pages
            .iter()
            .flat_map(|p| &p.draws)
            .find_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g.x)
                } else {
                    None
                }
            })
            .unwrap()
    };
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].format.indent = ParagraphIndent {
        left: 36.,
        right: 48.,
        first_line: 0.,
        ..Default::default()
    };
    let narrowed = layout::pages(&doc, &mut engine).unwrap();
    assert!((first_x(&narrowed) - first_x(&base) - 36.).abs() < 0.01);
    let line_count = |pages: &[layout::Page]| {
        let mut y: Vec<_> = pages
            .iter()
            .enumerate()
            .flat_map(|(i, p)| {
                p.draws.iter().filter_map(move |d| {
                    if let Draw::Glyph(g) = d {
                        Some((i, (g.y * 100.).round() as i32))
                    } else {
                        None
                    }
                })
            })
            .collect();
        y.sort();
        y.dedup();
        y.len()
    };
    assert!(line_count(&narrowed) > line_count(&base));
    let path = temp.0.join("indents.docx");
    for _ in 0..3 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Text(p) = &doc.content else {
            panic!()
        };
        assert_eq!(
            p[0].format.indent,
            ParagraphIndent {
                left: 36.,
                right: 48.,
                first_line: 0.,
                ..Default::default()
            }
        );
    }
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].format.indent.left = 1000.;
    assert!(layout::pages(&doc, &mut engine).is_err());
}
#[test]
fn indents_preserve_unedited_attributes_and_clear_changed_side_character_units() {
    let temp = Temp::new();
    let path = temp.0.join("source-indents.docx");
    let mut doc = document(vec![paragraph("Source")]);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(),br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:f="urn:foreign"><w:body><w:p><w:pPr><w:ind w:start="720" w:end="360" w:leftChars="100" w:rightChars="200" w:firstLine="240" f:keep="yes"/></w:pPr><w:r><w:t>Source</w:t></w:r></w:p></w:body></w:document>"#.to_vec());
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    assert_eq!(
        p[0].format.indent,
        ParagraphIndent {
            left: 36.,
            right: 18.,
            first_line: 12.,
            left_chars: Some(1.),
            right_chars: Some(2.),
            ..Default::default()
        }
    );
    assert_eq!(p[0].format.indent.first_line, 12.);
    p[0].format.indent.left = -12.;
    p[0].format.indent.left_chars = None;
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let ind = root
        .child("body")
        .unwrap()
        .child("p")
        .unwrap()
        .child("pPr")
        .unwrap()
        .child("ind")
        .unwrap();
    assert_eq!(ind.attr("w:start"), Some("-240"));
    assert_eq!(ind.attr("w:leftChars"), Some("0"));
    assert_eq!(ind.attr("w:rightChars"), Some("200"));
    assert_eq!(ind.attr("w:firstLine"), Some("240"));
    assert_eq!(ind.attr("f:keep"), Some("yes"));
}
#[test]
fn saved_paragraph_properties_follow_schema_sequence() {
    let temp = Temp::new();
    let path = temp.0.join("ordered.docx");
    let mut p = paragraph("Heading");
    p.page_break_before = true;
    p.format.alignment = ParagraphAlignment::Center;
    p.format.pagination.keep_next = true;
    p.format.pagination.keep_lines = true;
    p.format.pagination.widow_control = false;
    let mut doc = document(vec![p]);
    formats::save(&mut doc, &path).unwrap();
    for _ in 0..2 {
        let package = Package::read(&path).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let props = root
            .child("body")
            .unwrap()
            .child("p")
            .unwrap()
            .child("pPr")
            .unwrap();
        let names: Vec<_> = props.elements().map(Element::local).collect();
        assert_eq!(
            names,
            [
                "keepNext",
                "keepLines",
                "pageBreakBefore",
                "widowControl",
                "spacing",
                "jc"
            ]
        );
        doc = formats::open(&path).unwrap();
        formats::save(&mut doc, &path).unwrap();
    }
}
#[test]
fn run_and_section_properties_keep_order_and_source_extensions() {
    let temp = Temp::new();
    let path = temp.0.join("properties.docx");
    let mut doc = document(vec![paragraph("日本語 / Việt 🦀")]);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), br#"<a:document xmlns:a="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:f="urn:foreign"><a:body><a:p><a:r><a:rPr><a:rFonts a:ascii="Arial"/><a:color a:val="112233"/><a:sz a:val="24"/><a:lang a:val="ja-JP"/><f:run f:value="kept"/></a:rPr><a:t>Source</a:t></a:r></a:p><a:sectPr><a:headerReference a:type="default"/><a:pgSz a:w="11906" a:h="16838" a:code="9" f:device="kept"/><a:pgMar a:top="720" a:bottom="720" a:left="720" a:right="720" a:header="360" a:footer="360" a:gutter="0"/><a:cols a:num="2"/><a:docGrid a:linePitch="360"/><f:section/></a:sectPr></a:body></a:document>"#.to_vec());
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].style.font = "Yu Gothic".into();
    p[0].style.bold = true;
    p[0].style.italic = true;
    p[0].style.underline = "single".into();
    p[0].style.size = 16.;
    p[0].style.color = [0x44, 0x55, 0x66];
    doc.print.landscape = true;
    for _ in 0..3 {
        formats::save(&mut doc, &path).unwrap();
        let package = Package::read(&path).unwrap();
        let root = package.get("word/document.xml").unwrap();
        let body = root.child("body").unwrap();
        let props = body
            .child("p")
            .unwrap()
            .child("r")
            .unwrap()
            .child("rPr")
            .unwrap();
        let names: Vec<_> = props
            .elements()
            .filter(|e| e.namespace_uri() == root.namespace_uri())
            .map(Element::local)
            .collect();
        assert_eq!(names, ["rFonts", "b", "i", "color", "sz", "u", "lang"]);
        assert!(
            props
                .elements()
                .any(|e| e.namespace_uri() == Some("urn:foreign"))
        );
        let sec = body.child("sectPr").unwrap();
        let names: Vec<_> = sec
            .elements()
            .filter(|e| e.namespace_uri() == root.namespace_uri())
            .map(Element::local)
            .collect();
        assert_eq!(
            names,
            ["headerReference", "pgSz", "pgMar", "cols", "docGrid"]
        );
        let size = sec.child("pgSz").unwrap();
        assert_eq!(size.attr("w:code"), Some("9"));
        assert_eq!(size.attr("f:device"), Some("kept"));
        assert_eq!(size.attr("w:orient"), Some("landscape"));
        assert_eq!(sec.child("cols").unwrap().attr("w:num"), Some("2"));
        assert!(
            sec.elements()
                .any(|e| e.namespace_uri() == Some("urn:foreign"))
        );
        doc = formats::open(&path).unwrap();
    }
    doc.print.custom_paper = Some([400., 600.]);
    doc.print.landscape = false;
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path)
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let size = root
        .child("body")
        .unwrap()
        .child("sectPr")
        .unwrap()
        .child("pgSz")
        .unwrap();
    assert_eq!(size.attr("w:code"), None);
    assert_eq!(size.attr("w:orient"), None);
    assert_eq!(size.attr("f:device"), Some("kept"));
}
fn document(paragraphs: Vec<Paragraph>) -> Document {
    let mut doc = Document::new(Kind::Document);
    doc.print.custom_paper = Some([240., 140.]);
    doc.print.margin = 20.;
    doc.content = Content::Text(paragraphs);
    doc
}
fn page_texts(doc: &Document) -> Vec<String> {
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
fn keep_with_next_moves_a_heading_and_a_chained_group_together() {
    let mut heading = paragraph("H");
    heading.format.pagination.keep_next = true;
    let doc = document(vec![
        paragraph("A\nB\nC\nD"),
        heading.clone(),
        paragraph("X\nY"),
    ]);
    assert_eq!(page_texts(&doc), ["ABCD", "HXY"]);
    heading.format.pagination.keep_next = false;
    assert_eq!(
        page_texts(&document(vec![
            paragraph("A\nB\nC\nD"),
            heading,
            paragraph("X\nY")
        ])),
        ["ABCDH", "XY"]
    );
    let mut h = paragraph("H");
    h.format.pagination.keep_next = true;
    let mut i = paragraph("I");
    i.format.pagination.keep_next = true;
    assert_eq!(
        page_texts(&document(vec![
            paragraph("A\nB\nC"),
            h,
            i,
            paragraph("X\nY")
        ])),
        ["ABC", "HIXY"]
    );
}

#[test]
fn keep_lines_moves_a_whole_paragraph_and_oversized_paragraphs_start_fresh() {
    let mut p = paragraph("X\nY\nZ");
    p.format.pagination.widow_control = false;
    assert_eq!(
        page_texts(&document(vec![paragraph("A\nB\nC"), p.clone()])),
        ["ABCXY", "Z"]
    );
    p.format.pagination.keep_lines = true;
    assert_eq!(
        page_texts(&document(vec![paragraph("A\nB\nC"), p])),
        ["ABC", "XYZ"]
    );
    let mut p = paragraph("1\n2\n3\n4\n5\n6\n7\n8");
    p.format.pagination.keep_lines = true;
    assert_eq!(
        page_texts(&document(vec![paragraph("A"), p])),
        ["A", "12345", "678"]
    );
}

#[test]
fn widow_control_avoids_single_first_and_last_lines_and_can_be_disabled() {
    let mut p = paragraph("X\nY\nZ");
    assert_eq!(
        page_texts(&document(vec![paragraph("A\nB\nC\nD"), p.clone()])),
        ["ABCD", "XYZ"]
    );
    assert_eq!(
        page_texts(&document(vec![paragraph("A\nB\nC"), p.clone()])),
        ["ABC", "XYZ"]
    );
    p.format.pagination.widow_control = false;
    assert_eq!(
        page_texts(&document(vec![paragraph("A\nB\nC\nD"), p.clone()])),
        ["ABCDX", "YZ"]
    );
    assert_eq!(
        page_texts(&document(vec![paragraph("A\nB\nC"), p])),
        ["ABCXY", "Z"]
    );
    assert_eq!(
        page_texts(&document(vec![paragraph("1\n2\n3\n4\n5\n6")])),
        ["1234", "56"]
    );
}

#[test]
fn a4_unicode_lines_keep_two_lines_on_the_final_page() {
    let text = (1..=39)
        .map(|i| format!("段落の行 {i:02}：日本語・中文・한국어・Tiếng Việt 🦀"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut doc = document(vec![paragraph(&text)]);
    doc.print.custom_paper = None;
    doc.print.margin = 36.;
    let enabled = page_texts(&doc);
    assert_eq!(enabled.len(), 2);
    assert_eq!(enabled[0].matches("段落の行").count(), 37);
    assert_eq!(enabled[1].matches("段落の行").count(), 2);
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].format.pagination.widow_control = false;
    let disabled = page_texts(&doc);
    assert_eq!(disabled[0].matches("段落の行").count(), 38);
    assert_eq!(disabled[1].matches("段落の行").count(), 1);
}

#[test]
fn oversized_keep_groups_flow_without_empty_pages_and_explicit_breaks_win() {
    let mut h = paragraph("H");
    h.format.pagination.keep_next = true;
    assert_eq!(
        page_texts(&document(vec![
            paragraph("A"),
            h,
            paragraph("1\n2\n3\n4\n5\n6")
        ])),
        ["A", "H1234", "56"]
    );
    let mut ps = vec![paragraph("P")];
    for ch in ["H", "I", "J", "K", "L", "M"] {
        let mut p = paragraph(ch);
        p.format.pagination.keep_next = true;
        ps.push(p);
    }
    ps.push(paragraph("X\nY"));
    assert_eq!(page_texts(&document(ps)), ["P", "HIJKL", "MXY"]);
    let mut h = paragraph("H");
    h.format.pagination.keep_next = true;
    let mut next = paragraph("X\u{c}Y");
    next.page_break_before = true;
    next.format.pagination.keep_lines = true;
    assert_eq!(page_texts(&document(vec![h, next])), ["H", "X", "Y"]);
    let mut tiny = document(vec![paragraph("A\nB\nC")]);
    tiny.print.custom_paper = Some([240., 80.]);
    assert_eq!(page_texts(&tiny), ["A", "BC"]);
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "wxele-word-flow-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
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

#[test]
fn pagination_flags_inherit_and_direct_overrides_survive_repeated_saves() {
    let temp = Temp::new();
    let path = temp.0.join("flow.docx");
    formats::save(&mut Document::new(Kind::Document), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    const STYLES: &str = r#"<s:styles xmlns:s="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><s:style s:type="paragraph" s:styleId="Normal" s:default="1"><s:pPr><s:widowControl s:val="0"/></s:pPr></s:style><s:style s:type="paragraph" s:styleId="Heading"><s:basedOn s:val="Normal"/><s:pPr><s:keepNext/><s:keepLines/></s:pPr></s:style></s:styles>"#;
    package
        .parts
        .insert("word/styles.xml".into(), STYLES.as_bytes().to_vec());
    package.parts.insert("word/document.xml".into(),br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:f="urn:foreign"><w:body><w:p><w:pPr><w:pStyle w:val="Heading"/><w:keepLines w:val="0"/><f:keep/></w:pPr><w:r><w:t>H</w:t></w:r></w:p><w:p><w:pPr><w:widowControl/></w:pPr><w:r><w:t>X</w:t></w:r></w:p></w:body></w:document>"#.to_vec());
    let mut rels = package.get("word/_rels/document.xml.rels").unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", "styles")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            )
            .with("Target", "styles.xml"),
    );
    package.put("word/_rels/document.xml.rels", &rels);
    let mut types = package.get("[Content_Types].xml").unwrap();
    types.push(
        Element::new("Override")
            .with("PartName", "/word/styles.xml")
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
            ),
    );
    package.put("[Content_Types].xml", &types);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    assert_eq!(
        p[0].format.pagination,
        ParagraphPagination {
            keep_next: true,
            keep_lines: false,
            widow_control: false
        }
    );
    assert!(p[1].format.pagination.widow_control);
    doc.set_text("HH\nX");
    let text_only = temp.0.join("text-only.docx");
    formats::save(&mut doc, &text_only).unwrap();
    let source = Package::read(&text_only).unwrap();
    let root = source.get("word/document.xml").unwrap();
    let properties = root
        .child("body")
        .unwrap()
        .child("p")
        .unwrap()
        .child("pPr")
        .unwrap();
    assert!(properties.child("keepNext").is_none());
    assert!(properties.child("widowControl").is_none());
    assert_eq!(source.parts["word/styles.xml"], STYLES.as_bytes());
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[0].format.pagination = ParagraphPagination {
        keep_next: false,
        keep_lines: true,
        widow_control: true,
    };
    for i in 0..3 {
        let out = temp.0.join(format!("saved-{i}.docx"));
        formats::save(&mut doc, &out).unwrap();
        doc = formats::open(&out).unwrap();
        let Content::Text(p) = &doc.content else {
            panic!()
        };
        assert_eq!(
            p[0].format.pagination,
            ParagraphPagination {
                keep_next: false,
                keep_lines: true,
                widow_control: true
            }
        );
        let package = Package::read(&out).unwrap();
        assert_eq!(package.parts["word/styles.xml"], STYLES.as_bytes());
        let root = package.get("word/document.xml").unwrap();
        let props = root
            .child("body")
            .unwrap()
            .child("p")
            .unwrap()
            .child("pPr")
            .unwrap();
        assert_eq!(props.child("keepNext").unwrap().attr("w:val"), Some("0"));
        assert!(
            props
                .elements()
                .any(|e| e.namespace_uri() == Some("urn:foreign"))
        );
    }
    let old: ParagraphFormat = serde_json::from_str("{}").unwrap();
    assert!(old.pagination.widow_control);
    assert!(!old.pagination.keep_next);
}
