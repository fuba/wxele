use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use wxele::{
    formats::{self, Element, Node, Package},
    layout::{self, Draw, TextEngine},
    model::*,
};
#[path = "support/native_pdf.rs"]
mod native_pdf;

static NEXT: AtomicUsize = AtomicUsize::new(0);

#[test]
fn drawingml_ribbon_preset_round_trips_and_prints_with_its_adjustment() {
    let temp = Temp::new();
    let path = temp.0.join("ribbon-preset.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.range = "A1:D10".into();
    let mut shape = Shape::new(
        "Ribbon",
        "ribbon",
        DrawingAnchor::Absolute {
            x: 8.,
            y: 3.,
            width: 120.,
            height: 54.,
        },
        0,
    );
    shape.geometry = ShapeGeometry::AdjustedPreset {
        name: "ribbon".into(),
        adjustments: [("adj1".into(), 30_000)].into(),
    };
    shape.fill = Some([110, 150, 200, 255]);
    let geometry = shape.geometry.clone();
    sheets[0].shapes.push(shape);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let (drawing_path, bytes) = package
        .parts
        .iter_mut()
        .find(|(_, bytes)| String::from_utf8_lossy(bytes).contains(r#"prst="ribbon""#))
        .unwrap();
    let drawing_path = drawing_path.clone();
    let xml = std::str::from_utf8(bytes).unwrap();
    assert!(xml.contains(r#"fmla="val 30000""#));
    let formula = r#"fmla="*/ adj2 3 5""#;
    *bytes = xml.replace(r#"fmla="val 30000""#, formula).into_bytes();
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].shapes[0].geometry, geometry);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(
        pages[0]
            .draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Path { fill: Some(_), .. }))
            .count()
            >= 2
    );
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    assert!(
        std::str::from_utf8(&saved.parts[&drawing_path])
            .unwrap()
            .contains(formula)
    );
    let mut flat = saved;
    let xml = std::str::from_utf8(&flat.parts[&drawing_path]).unwrap();
    flat.parts.insert(
        drawing_path,
        xml.replace(formula, r#"fmla="val 0""#).into_bytes(),
    );
    flat.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert!(
        matches!(&sheets[0].shapes[0].geometry, ShapeGeometry::AdjustedPreset { adjustments, .. }
        if adjustments.get("adj1") == Some(&0))
    );
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn joined_paragraph_borders_bridge_spacing_on_the_same_page() {
    let mut doc = Document::new(Kind::Document);
    let color = [120, 30, 210];
    let border = WordBorder {
        width: 1.,
        color,
        style: "single".into(),
    };
    doc.content = Content::Text(
        ["上の段落", "下の段落"]
            .into_iter()
            .map(|text| Paragraph {
                text: text.into(),
                style: Style::default(),
                page_break_before: false,
                format: ParagraphFormat {
                    after: Some(24.),
                    word_borders: Some(WordParagraphBorders {
                        bar: None,
                        edges: [None, None, None, Some((border.clone(), 1.)), None],
                    }),
                    ..Default::default()
                },
            })
            .collect(),
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let sides: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line {
                x,
                x2,
                y,
                y2,
                color: stroke,
                ..
            } if x == x2 && *stroke == color => Some((*y, *y2)),
            _ => None,
        })
        .collect();
    assert_eq!(sides.len(), 2);
    assert!((sides[0].1 - sides[1].0).abs() < 0.001);

    let mut dashed = doc.clone();
    let Content::Text(paragraphs) = &mut dashed.content else {
        panic!()
    };
    for paragraph in paragraphs {
        paragraph.format.word_borders.as_mut().unwrap().edges[3]
            .as_mut()
            .unwrap()
            .0
            .style = "dashed".into();
    }
    let pages = layout::pages(&dashed, &mut TextEngine::default()).unwrap();
    let dashed_strokes = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Path {
                    commands,
                    stroke: Some(stroke),
                    ..
                } if stroke.color[..3] == color => {
                    let PathCommand::Move([_, y]) = commands[0] else {
                        panic!()
                    };
                    assert_eq!(stroke.dash, [4., 4.]);
                    Some((y, stroke.style.dash_offset.unwrap()))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let strokes = dashed_strokes(&pages[0]);
    assert_eq!(strokes.len(), 2);
    let offset = (strokes[1].1 - strokes[0].1 - (strokes[1].0 - strokes[0].0)) / 8.;
    assert!((offset - offset.round()).abs() < 0.001);

    doc.word_document_xml = Some(std::sync::Arc::new(String::from(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p/><w:p/><w:sectPr><w:vAlign w:val="both"/></w:sectPr></w:body></w:document>"#,
    )));
    doc.package = Some(std::sync::Arc::new(Package {
        parts: Default::default(),
    }));
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let mut sides: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Line {
                x,
                x2,
                y,
                y2,
                color: stroke,
                ..
            } if x == x2 && *stroke == color => Some((*y, *y2)),
            _ => None,
        })
        .collect();
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(sides.len(), 3);
    assert!(
        sides
            .windows(2)
            .all(|pair| (pair[0].1 - pair[1].0).abs() < 0.001)
    );
    assert!(sides[1].1 - sides[1].0 > 24.);

    dashed.word_document_xml = doc.word_document_xml.clone();
    dashed.package = doc.package.clone();
    let pages = layout::pages(&dashed, &mut TextEngine::default()).unwrap();
    let strokes = dashed_strokes(&pages[0]);
    assert_eq!(strokes.len(), 3);
    for (y, phase) in strokes {
        assert!((y.rem_euclid(8.) - phase).abs() < 0.001);
    }

    let Content::Text(paragraphs) = &mut dashed.content else {
        panic!()
    };
    for paragraph in paragraphs {
        let edges = &mut paragraph.format.word_borders.as_mut().unwrap().edges;
        edges[4] = edges[3].clone();
    }
    let pages = layout::pages(&dashed, &mut TextEngine::default()).unwrap();
    let horizontal: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Path {
                commands,
                stroke: Some(stroke),
                ..
            } if matches!(commands.as_slice(), [
                PathCommand::Move([_, y]),
                PathCommand::Line([_, y2])
            ] if y == y2)
                && stroke.color[..3] == color =>
            {
                Some(stroke)
            }
            _ => None,
        })
        .collect();
    assert_eq!(horizontal.len(), 1);
    assert_eq!(horizontal[0].dash, [4., 4.]);
    assert_eq!(horizontal[0].style.dash_offset, None);
}

#[test]
fn docx_facing_page_paragraph_bars_follow_the_inside_edge() {
    let temp = Temp::new();
    let path = temp.0.join("facing-paragraph-bar.docx");
    let mut doc = Document::new(Kind::Document);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let paragraph = |label, page_break| {
        format!(
            r#"<w:p><w:pPr>{page_break}<w:pBdr><w:bar w:val="single" w:sz="8" w:space="3" w:color="9E244A"/></w:pBdr></w:pPr><w:r><w:t>{label}</w:t></w:r></w:p>"#
        )
    };
    let table = |label| {
        format!(
            r#"<w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="8400"/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>"#,
            paragraph(label, "")
        )
    };
    package.parts.insert(
        "word/document.xml".into(),
        format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{}{}{}{}</w:body></w:document>"#,
            paragraph("右ページ", ""),
            table("右ページの表"),
            paragraph("左ページ", "<w:pageBreakBefore/>"),
            table("左ページの表")
        )
        .into_bytes(),
    );
    package.parts.insert(
        "word/settings.xml".into(),
        br#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:mirrorMargins/></w:settings>"#.to_vec(),
    );
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for _ in 0..2 {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for (index, page) in pages.iter().enumerate() {
            let bars: Vec<_> = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line {
                        x,
                        x2,
                        color: [158, 36, 74],
                        ..
                    } if x == x2 => Some(*x),
                    _ => None,
                })
                .collect();
            assert_eq!(bars.len(), 2);
            assert!(
                bars.into_iter()
                    .all(|x| (x < page.width / 2.) == (index == 0))
            );
        }
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }

    let labels = ["一", "二", "三", "四", "五", "六", "七", "八"];
    let body = labels
        .iter()
        .map(|label| paragraph(*label, r#"<w:spacing w:after="480"/>"#))
        .collect::<String>();
    let header = paragraph("見", "").replace("9E244A", "1E7C3A");
    let mut package = Package::read(&path).unwrap();
    package.parts.insert(
        "word/document.xml".into(),
        format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid><w:gridCol w:w="3200"/></w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc>{header}</w:tc></w:tr><w:tr><w:tc>{body}</w:tc></w:tr></w:tbl><w:sectPr><w:pgSz w:w="4000" w:h="2600"/><w:pgMar w:top="320" w:bottom="320" w:left="320" w:right="320"/></w:sectPr></w:body></w:document>"#
        )
        .into_bytes(),
    );
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages.len() > 2);
    let mut body_text = String::new();
    for (index, page) in pages.iter().enumerate() {
        let text: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.starts_with('見'));
        assert_eq!(text.matches('見').count(), 1);
        body_text.push_str(text.strip_prefix('見').unwrap());
        for color in [[158, 36, 74], [30, 124, 58]] {
            let bars: Vec<_> = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Line {
                        x,
                        x2,
                        color: stroke,
                        ..
                    } if x == x2 && *stroke == color => Some(*x),
                    _ => None,
                })
                .collect();
            assert!(!bars.is_empty());
            assert!(
                bars.into_iter()
                    .all(|x| (x < page.width / 2.) == index.is_multiple_of(2))
            );
        }
    }
    assert_eq!(body_text, labels.concat());
}

#[test]
fn legacy_doc_reads_only_main_story_and_joins_unicode_across_pieces() {
    use std::io::{Cursor, Write};
    let temp = Temp::new();
    let path = temp.0.join("stories.doc");
    let first = [b'A', 0x92];
    let second: Vec<u16> = "日本🦀".encode_utf16().collect();
    let tail: Vec<u16> = concat!(
        "\u{000b}Tiếng Việt ",
        "\u{13} IF \u{13} MERGEFIELD\r Name \u{14}非表示\u{15}",
        "\u{14}表示\u{13} PAGE \u{14}7\u{15}\u{15}",
        "\u{13} XE Hidden \u{15}\u{e}X\tY\u{c}韓\u{e}國\u{c}",
        "\u{13} EQ \\* hps8 \\* \"Font:Yu Mincho\" \\o\\ar(\\s\\up 10(ぐ\\,う);偶)\u{14}偶\u{15}\u{13} EQ \\o(\\s\\up 10(やま),山   )\u{14}山\u{15}\u{13} EQ \\o(\\s\\up 10(かわ),川)\u{14}川 \u{15}\r",
    )
    .encode_utf16()
    .collect();
    let split = second.len() - 1;
    let mut word = vec![0; 512];
    word[..2].copy_from_slice(&0xA5EC_u16.to_le_bytes());
    word[34..36].copy_from_slice(&22_u16.to_le_bytes());
    let main_count = (first.len() + second.len() + tail.len()) as u32;
    word[48..52].copy_from_slice(&main_count.to_le_bytes());
    let mut header_units = Vec::new();
    let mut header_offsets = vec![0; 7];
    for story in [
        "EVEN-HDR\r\r",
        "ODD-HDR\r\r",
        "EVEN-FTR\r\r",
        "ODD-FTR\u{13} PAGE \u{14}99\u{15}\u{13} EQ \\o(\\s\\up 10(き),基)\u{14}基\u{15}\r\r",
        "FIRST-HDR\r\r",
        "FIRST-FTR\r\r",
        "",
        "",
        "SECOND-EVEN\u{13} PAGE \u{14}99\u{15}/\u{13} NUMPAGES \u{14}99\u{15}/\u{13} SECTIONPAGES \u{14}99\u{15}\u{13} DDE command \u{14}固定\u{15}表示\u{13} EQ \\* hps6 \\o\\ad(\\s\\up 10(まつ),松)\u{14}松\u{15}\r\r",
        "",
        "",
        "",
    ] {
        header_units.extend(story.encode_utf16());
        header_offsets.push(header_units.len() as u32);
    }
    header_units.push(13); // Last paragraph mark in the header subdocument.
    header_offsets.push(header_units.len() as u32); // The last CP is ignored.
    word[56..60].copy_from_slice(&(header_units.len() as u32).to_le_bytes());
    word[124..126].copy_from_slice(&34_u16.to_le_bytes());
    let mut cp = 0_u32;
    let mut positions = vec![cp];
    let mut pieces = Vec::new();
    let mut append = |bytes: &[u8], count: usize, compressed: bool| {
        let offset = word.len() as u32;
        let fc = if compressed {
            (offset * 2) | 0x4000_0000
        } else {
            offset
        };
        word.extend_from_slice(bytes);
        pieces.extend_from_slice(&[0, 0]);
        pieces.extend_from_slice(&fc.to_le_bytes());
        pieces.extend_from_slice(&[0, 0]);
        cp += count as u32;
        positions.push(cp);
    };
    append(&first, first.len(), true);
    let bytes = |units: &[u16]| {
        units
            .iter()
            .flat_map(|u| u.to_le_bytes())
            .collect::<Vec<_>>()
    };
    append(&bytes(&second[..split]), split, false);
    let last = [
        &second[split..],
        tail.as_slice(),
        header_units.as_slice(),
        &[13],
    ]
    .concat();
    let escaped_comma = last.windows(2).position(|units| units == [92, 44]).unwrap();
    append(&bytes(&last[..escaped_comma]), escaped_comma, false);
    append(b"\\,", 2, true);
    let rest = &last[escaped_comma + 2..];
    append(&bytes(rest), rest.len(), false);
    let mut plc: Vec<u8> = positions.into_iter().flat_map(u32::to_le_bytes).collect();
    plc.extend(pieces);
    let mut clx = vec![2];
    clx.extend_from_slice(&(plc.len() as u32).to_le_bytes());
    clx.extend(plc);
    word[394..398].copy_from_slice(&(clx.len() as u32).to_le_bytes());
    let boundary = main_count
        - "韓\u{e}國\u{c}\u{13} EQ \\* hps8 \\* \"Font:Yu Mincho\" \\o\\ar(\\s\\up 10(ぐ\\,う);偶)\u{14}偶\u{15}\u{13} EQ \\o(\\s\\up 10(やま),山   )\u{14}山\u{15}\u{13} EQ \\o(\\s\\up 10(かわ),川)\u{14}川 \u{15}\r"
            .encode_utf16()
            .count() as u32;
    let mut sections: Vec<u8> = [0, boundary, main_count]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    for (width, height, left, flags) in [
        (10000_u16, 14000_u16, 1000_u16, [0x09, 0x30, 4]),
        (15000, 11000, 1600, [0x1D, 0x30, 2]),
    ] {
        let mut properties = flags.to_vec();
        for (opcode, value) in [
            (0xB01F_u16, width),
            (0xB020, height),
            (0x5026, if width == 10000 { 2 } else { 777 }),
            (0xB021, left),
            (0x9023, (-800_i16) as u16),
            (0xB025, if width == 10000 { 240 } else { 400 }),
            (0x500B, 1),
            (0x900C, 600),
        ] {
            properties.extend(opcode.to_le_bytes());
            properties.extend(value.to_le_bytes());
        }
        if width == 10000 {
            properties.extend([0x05, 0x30, 0, 0x19, 0x30, 1]);
            properties.extend([0x0E, 0x30, 0x0E]);
            properties.extend([0x2F, 0x52, 0x29, 0]); // First page, behind, measured from page.
            properties.extend([0x2B, 0x70, 8, 1, 6, 9]); // Older top border, superseded below.
            properties.extend([0x2C, 0x70, 8, 1, 2, 15]); // Left border, palette blue.
            properties.extend([0x34, 0xD2, 8, 0x22, 0x44, 0x66, 0, 16, 1, 12, 0]);
            for (opcode, index, value) in [
                (0xF203_u16, 0, 3600_u16),
                (0xF204, 0, 400),
                (0xF203, 1, 4000),
            ] {
                properties.extend(opcode.to_le_bytes());
                properties.push(index);
                properties.extend(value.to_le_bytes());
            }
        } else {
            properties.extend([0x33, 0x50, 0, 0]); // Horizontal section text flow.
            properties.extend([0x0A, 0x30, 1]); // Separate first page.
            properties.extend([0x28, 0x32, 1, 0x1A, 0x30, 3, 0x13, 0x30, 1]);
            properties.extend([0x2A, 0x32, 1]);
            properties.extend([0x0E, 0x30, 2, 0x11, 0x30, 1, 0x1C, 0x50, 1, 0]);
            properties.extend([0x44, 0x70, 11, 0, 0, 0]);
            for (opcode, value) in [(0x5015_u16, 1_u16), (0x501B, 4), (0x9016, 200)] {
                properties.extend(opcode.to_le_bytes());
                properties.extend(value.to_le_bytes());
            }
        }
        let offset = word.len() as u32;
        word.extend((properties.len() as u16).to_le_bytes());
        word.extend(properties);
        sections.extend([0, 0]);
        sections.extend(offset.to_le_bytes());
        sections.extend([0; 6]);
    }
    word[174..178].copy_from_slice(&(clx.len() as u32).to_le_bytes());
    word[178..182].copy_from_slice(&(sections.len() as u32).to_le_bytes());
    clx.extend(sections);
    let plcfhdd: Vec<_> = header_offsets
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    word[214..218].copy_from_slice(&(clx.len() as u32).to_le_bytes());
    word[218..222].copy_from_slice(&(plcfhdd.len() as u32).to_le_bytes());
    clx.extend(plcfhdd);
    let mut dop = [0; 84];
    dop[0] = 1; // fFacingPages
    dop[6] = 0x20; // fMirrorMargins
    dop[10..12].copy_from_slice(&505_u16.to_le_bytes()); // dxaTab
    word[374..378].copy_from_slice(&(clx.len() as u32).to_le_bytes());
    word[378..382].copy_from_slice(&(dop.len() as u32).to_le_bytes());
    clx.extend(dop);
    let meaningful_word_size = word.len() as u32;
    word[36..40].copy_from_slice(&meaningful_word_size.to_le_bytes());
    word.extend_from_slice(&[0xA5; 5]); // Padding outside cbMac.
    let mut compound =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new())).unwrap();
    compound
        .create_stream("/WordDocument")
        .unwrap()
        .write_all(&word)
        .unwrap();
    compound
        .create_stream("/0Table")
        .unwrap()
        .write_all(&clx)
        .unwrap();
    std::fs::write(&path, compound.into_inner().into_inner()).unwrap();
    native_pdf::verify(&path);
    let mut margins = formats::open(&path).unwrap();
    let section_xml = |doc: &Document| {
        String::from_utf8(doc.package.as_ref().unwrap().parts["word/document.xml"].clone()).unwrap()
    };
    let replace_first_top_margin = |doc: &mut Document, before: &str, after: &str| {
        let xml = section_xml(doc);
        assert!(xml.contains(before));
        std::sync::Arc::make_mut(doc.package.as_mut().unwrap())
            .parts
            .insert(
                "word/document.xml".into(),
                xml.replacen(before, after, 1).into_bytes(),
            );
    };
    assert_eq!(section_xml(&margins).matches("w:top=\"-800\"").count(), 2);
    replace_first_top_margin(&mut margins, "w:top=\"-800\"", "w:top=\"800\"");
    let adaptive_path = temp.0.join("first-section-adaptive.doc");
    formats::save(&mut margins, &adaptive_path).unwrap();
    let mut margins = formats::open(&adaptive_path).unwrap();
    let xml = section_xml(&margins);
    assert_eq!(xml.matches("w:top=\"-800\"").count(), 1);
    assert!(xml.find("w:top=\"800\"").unwrap() < xml.find("w:top=\"-800\"").unwrap());
    replace_first_top_margin(&mut margins, "w:top=\"800\"", "w:top=\"-880\"");
    let fixed_path = temp.0.join("first-section-fixed.doc");
    formats::save(&mut margins, &fixed_path).unwrap();
    let margins = formats::open(&fixed_path).unwrap();
    let xml = section_xml(&margins);
    assert_eq!(xml.matches("w:top=\"-800\"").count(), 1);
    assert!(xml.find("w:top=\"-880\"").unwrap() < xml.find("w:top=\"-800\"").unwrap());
    let mut sized = margins;
    let xml = xml
        .replacen("w:w=\"10000\"", "w:w=\"12000\"", 1)
        .replacen("w:h=\"14000\"", "w:h=\"9000\" w:orient=\"landscape\"", 1)
        .replacen(" w:code=\"2\"", "", 1);
    std::sync::Arc::make_mut(sized.package.as_mut().unwrap())
        .parts
        .insert("word/document.xml".into(), xml.into_bytes());
    let sized_path = temp.0.join("first-section-landscape.doc");
    formats::save(&mut sized, &sized_path).unwrap();
    let sized = formats::open(&sized_path).unwrap();
    let xml = section_xml(&sized);
    assert!(
        xml.contains("w:w=\"12000\"") && xml.contains("w:h=\"9000\""),
        "{xml}"
    );
    assert_eq!(xml.matches("w:orient=\"landscape\"").count(), 2);
    assert!(!xml.contains("w:code=\"2\"") && xml.contains("w:code=\"777\""));
    native_pdf::verify_replacement(
        &path,
        &temp.0.join("edited.doc"),
        "日本=台北",
        |document| {
            assert!(document.text().contains("台北🦀"));
        },
    );
    let mut document = formats::open(&path).unwrap();
    let Content::Text(paragraphs) = &document.content else {
        panic!()
    };
    assert_eq!(
        paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>(),
        [
            "A’日本🦀\nTiếng Việt 表示7\u{e}X\tY",
            "韓\u{e}國\u{c}偶山川 "
        ]
    );
    let output = temp.0.join("stories.docx");
    formats::save(&mut document, &output).unwrap();
    let saved = Package::read(&output).unwrap();
    assert!(String::from_utf8_lossy(&saved.parts["word/document.xml"]).contains(">ぐ,う</w:t>"));
    assert!(
        String::from_utf8_lossy(&saved.parts["word/document.xml"])
            .contains("<w:rubyAlign w:val=\"right\"")
    );
    assert!(
        String::from_utf8_lossy(&saved.parts["word/document.xml"])
            .contains("w:eastAsia=\"Yu Mincho\"")
    );
    assert!(
        String::from_utf8_lossy(&saved.parts["word/document.xml"]).contains("<w:hps w:val=\"8\"")
    );
    assert!(
        String::from_utf8_lossy(&saved.parts["word/document.xml"])
            .contains("<w:hpsRaise w:val=\"20\"")
    );
    let footer = saved
        .parts
        .iter()
        .filter(|(path, _)| path.starts_with("word/footer"))
        .find_map(|(_, bytes)| {
            std::str::from_utf8(bytes)
                .ok()
                .filter(|xml| xml.contains("SECOND-EVEN"))
        })
        .unwrap();
    assert_eq!(footer.matches("<w:fldSimple").count(), 3);
    assert!(!footer.contains("DDE"));
    assert!(footer.contains("<w:rubyAlign w:val=\"distributeLetter\""));
    assert!(footer.contains("<w:hpsRaise w:val=\"20\""));
    let reopened = formats::open(&output).unwrap();
    let mut without_raise = saved.clone();
    let body = without_raise.parts.get_mut("word/document.xml").unwrap();
    *body = std::str::from_utf8(body)
        .unwrap()
        .replace("<w:hpsRaise w:val=\"20\"", "<w:hpsRaise w:val=\"0\"")
        .into_bytes();
    let without_raise_path = temp.0.join("stories-no-raise.docx");
    without_raise.write(&without_raise_path).unwrap();
    let without_raise = formats::open(&without_raise_path).unwrap();
    let unraised = layout::pages(&without_raise, &mut TextEngine::default()).unwrap();
    let baseline = |page: &layout::Page, text| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    let separation = |page: &layout::Page| baseline(page, "偶") - baseline(page, "ぐ");
    for doc in [&document, &reopened] {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 4);
        assert!((separation(&pages[3]) - separation(&unraised[3]) - 10.).abs() < 0.1);
        assert!(pages[3].draws.iter().any(|draw| matches!(
            draw, layout::Draw::Glyph(glyph) if glyph.unicode == "ぐ" && (glyph.size - 4.).abs() < 0.01
        )));
        assert_eq!((pages[0].width, pages[0].height), (500., 700.));
        assert_eq!((pages[2].width, pages[2].height), (750., 550.));
        assert!(pages.iter().all(|page| {
            !page.draws.iter().any(|draw| matches!(draw, Draw::PrintPaper(_)))
        }));
        let text = |page: &layout::Page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>()
        };
        assert!(text(&pages[0]).contains("ODD-HDRODD-FTR１"));
        let footer_baseline = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.y),
                    _ => None,
                })
                .unwrap()
        };
        assert!(footer_baseline("き") < footer_baseline("基"));
        assert!(text(&pages[2]).contains("FIRST-HDRFIRST-FTR"));
        assert!(text(&pages[3]).contains("EVEN-HDRSECOND-EVENxii/4/2固定表示"));
        let x = |page: &layout::Page, value: &str| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == value => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        assert!((x(&pages[0], "A") - 62.).abs() < 1.);
        assert!((x(&pages[0], "X") - 262.).abs() < 1.);
        assert!((x(&pages[0], "Y") - x(&pages[0], "X") - 25.25).abs() < 0.05);
        assert!(matches!(
            pages[0].draws.first(),
            Some(Draw::Line {
                y: 12.,
                y2: 12.,
                width: 2.,
                color: [0x22, 0x44, 0x66],
                ..
            })
        ));
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            Draw::Line {
                x: 15.,
                x2: 15.,
                width: 1.,
                color: [0, 0, 255],
                ..
            }
        )));
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, Draw::Line { x, x2, .. } if (*x - 252.).abs() < 0.05 && x == x2
        )));
        assert!((x(&pages[2], "韓") - 402.).abs() < 1.);
        assert!((x(&pages[2], "國") - 80.).abs() < 1.);
        assert!((x(&pages[2], "5") - 704.).abs() < 1.);
        assert!((x(&pages[2], "6") - 382.).abs() < 1.);
        assert!((x(&pages[3], "偶") - 378.).abs() < 1.);
        assert!(pages[2].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == "韓" && glyph.y > 480.
        )));
    }
    let (Content::Text(original), Content::Text(converted)) =
        (&document.content, &reopened.content)
    else {
        panic!()
    };
    assert_eq!(original, converted);

    let original_bytes = std::fs::read(&path).unwrap();
    let footer_copy = temp.0.join("footer-ruby.doc");
    let mut footer_doc = formats::open(&path).unwrap();
    use formats::word_headers::{self, Edit, Target, Variant};
    let footer_target = Target {
        footer: true,
        variant: Variant::Even,
    };
    let paragraph = &word_headers::view(&footer_doc, footer_target, 0)
        .unwrap()
        .paragraphs[0];
    let base = paragraph.find('松').unwrap();
    let replace_footer_reading = |doc: &mut Document, reading: &str| {
        assert!(
            word_headers::edit(
                doc,
                footer_target,
                0,
                Edit::RubyReading {
                    selection: base..base + '松'.len_utf8(),
                    reading: reading.into(),
                    base: None,
                },
            )
            .unwrap()
        );
    };
    replace_footer_reading(&mut footer_doc, "マツ");
    formats::save(&mut footer_doc, &footer_copy).unwrap();
    let mut footer_doc = formats::open(&footer_copy).unwrap();
    let pages = layout::pages(&footer_doc, &mut TextEngine::default()).unwrap();
    let glyph_y = |text| {
        pages[3]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == text => Some(g.y),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph_y("マ") < glyph_y("松"));
    let footer_x = |text| {
        pages[3]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(g) if g.unicode == text => Some((g.x, g.advance)),
                _ => None,
            })
            .unwrap()
    };
    let (pine_x, pine_width) = footer_x("松");
    let (ma_x, _) = footer_x("マ");
    let (tsu_x, tsu_width) = footer_x("ツ");
    assert!((ma_x - pine_x).abs() < 0.25);
    assert!((tsu_x + tsu_width - pine_x - pine_width).abs() < 0.25);
    assert!(
        word_headers::edit(
            &mut footer_doc,
            footer_target,
            0,
            Edit::RubyAlignment {
                selection: base..base + '松'.len_utf8(),
                alignment: wxele::app::RubyAlignment::End,
            }
        )
        .unwrap()
    );
    formats::save(&mut footer_doc, &footer_copy).unwrap();
    let mut footer_doc = formats::open(&footer_copy).unwrap();
    let footer_package = footer_doc.package.as_deref().unwrap();
    assert!(footer_package.parts.iter().any(|(name, bytes)| {
        let xml = String::from_utf8_lossy(bytes);
        name.starts_with("word/footer")
            && xml.contains("マツ")
            && xml.contains(r#"<w:rubyAlign w:val="right""#)
    }));
    let saved_footer = std::fs::read(&footer_copy).unwrap();
    replace_footer_reading(&mut footer_doc, "まつのき");
    assert!(formats::save(&mut footer_doc, &footer_copy).is_err());
    assert_eq!(std::fs::read(&footer_copy).unwrap(), saved_footer);

    let copy = temp.0.join("copy.doc");
    let mut edited = formats::open(&path).unwrap();
    formats::save(&mut edited, &copy).unwrap();
    assert_eq!(std::fs::read(&copy).unwrap(), original_bytes);
    let compressed_copy = temp.0.join("compressed-c1.doc");
    let mut compressed = edited.clone();
    compressed.set_text(&compressed.text().replacen("A’", "€Ž", 1));
    formats::save(&mut compressed, &compressed_copy).unwrap();
    let reopened_compressed = formats::open(&compressed_copy).unwrap();
    assert!(reopened_compressed.text().starts_with("€Ž日本"));
    for (from, to) in [
        ("A’", "É—"),
        ("🦀", "😀"),
        ("Tiếng", "Việt!"),
        ("X\tY", "Z\tY"),
        ("韓", "漢"),
        ("國", "国"),
    ] {
        edited.set_text(&edited.text().replacen(from, to, 1));
    }
    let replacement = edited.text();
    assert!(replacement.starts_with("É—"));
    formats::save(&mut edited, &copy).unwrap();
    let mut reopened_doc = formats::open(&copy).unwrap();
    assert_eq!(reopened_doc.text(), replacement);
    let reopened_pages = layout::pages(&reopened_doc, &mut TextEngine::default()).unwrap();
    let glyph = |text| {
        reopened_pages[3]
            .draws
            .iter()
            .find_map(|draw| match draw {
                layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph("ぐ").y < glyph("偶").y);
    assert!((glyph("ぐ").size - 4.).abs() < 0.01);
    let mut ruby_edit = reopened_doc.clone();
    let mut projected = ruby_edit.clone();
    let projection = temp.0.join("ruby-projection.docx");
    formats::save(&mut projected, &projection).unwrap();
    let package = Package::read(&projection).unwrap();
    let xml = std::str::from_utf8(&package.parts["word/document.xml"]).unwrap();
    let direction_path = temp.0.join("ruby-direction.doc");
    let mut direction_doc = reopened_doc.clone();
    let horizontal = "<w:textDirection w:val=\"lrTb\"";
    let vertical = "<w:textDirection w:val=\"tbRl\"";
    assert_eq!(xml.matches(horizontal).count(), 1);
    direction_doc.word_document_xml = Some(xml.replace(horizontal, vertical).into());
    formats::save(&mut direction_doc, &direction_path).unwrap();
    let mut direction_doc = formats::open(&direction_path).unwrap();
    assert_eq!(direction_doc.text(), replacement);
    let ruby_positions = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let point = |text| {
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some((glyph.x, glyph.y)),
                    _ => None,
                })
                .unwrap()
        };
        (point("ぐ"), point("偶"))
    };
    let (reading, base) = ruby_positions(&direction_doc);
    assert!(reading.0 > base.0);
    let package = direction_doc.package.as_deref().unwrap();
    let vertical_xml = std::str::from_utf8(&package.parts["word/document.xml"]).unwrap();
    assert_eq!(vertical_xml.matches(vertical).count(), 1);
    direction_doc.word_document_xml = Some(vertical_xml.replace(vertical, horizontal).into());
    formats::save(&mut direction_doc, &direction_path).unwrap();
    let direction_doc = formats::open(&direction_path).unwrap();
    assert_eq!(direction_doc.text(), replacement);
    let (reading, base) = ruby_positions(&direction_doc);
    assert!(reading.1 < base.1);

    let resized_path = temp.0.join("ruby-resized.doc");
    let mut resized = reopened_doc.clone();
    resized.word_document_xml = Some(
        xml.replacen(r#"<w:hps w:val="8""#, r#"<w:hps w:val="6""#, 1)
            .replacen(r#"<w:hpsRaise w:val="20""#, r#"<w:hpsRaise w:val="24""#, 1)
            .into(),
    );
    formats::save(&mut resized, &resized_path).unwrap();
    let mut resized = formats::open(&resized_path).unwrap();
    assert_eq!(resized.text(), replacement);
    let resized_pages = layout::pages(&resized, &mut TextEngine::default()).unwrap();
    let reading = resized_pages[3]
        .draws
        .iter()
        .find_map(|draw| match draw {
            layout::Draw::Glyph(glyph) if glyph.unicode == "ぐ" => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert!((reading.size - 3.).abs() < 0.01);
    assert!(reading.y < glyph("ぐ").y);
    let resized_xml =
        std::str::from_utf8(&resized.package.as_ref().unwrap().parts["word/document.xml"]).unwrap();
    resized.word_document_xml = Some(
        resized_xml
            .replacen(r#"<w:hpsRaise w:val="24""#, r#"<w:hpsRaise w:val="25""#, 1)
            .into(),
    );
    let unchanged = std::fs::read(&resized_path).unwrap();
    assert!(
        formats::save(&mut resized, &resized_path)
            .unwrap_err()
            .contains("DOCX")
    );
    assert_eq!(std::fs::read(&resized_path).unwrap(), unchanged);

    let ruby_copy = temp.0.join("ruby-edited.doc");
    let padded_copy = temp.0.join("ruby-alignment-padding.doc");
    let mut padded = ruby_edit.clone();
    let center = r#"<w:rubyAlign w:val="center""#;
    let right = r#"<w:rubyAlign w:val="right""#;
    padded.word_document_xml = Some(std::sync::Arc::new(
        xml.replacen(center, right, 1)
            .replace(">やま</w:t>", ">ヤマ</w:t>"),
    ));
    formats::save(&mut padded, &padded_copy).unwrap();
    let mut padded = formats::open(&padded_copy).unwrap();
    let padded_xml =
        std::str::from_utf8(&padded.package.as_ref().unwrap().parts["word/document.xml"]).unwrap();
    assert_eq!(padded_xml.matches(right).count(), 2);
    assert!(padded_xml.contains(">ヤマ</w:t>"));
    padded.word_document_xml = Some(std::sync::Arc::new(padded_xml.replacen(center, right, 1)));
    let saved_padded = std::fs::read(&padded_copy).unwrap();
    assert!(
        formats::save(&mut padded, &padded_copy)
            .unwrap_err()
            .contains("DOCX")
    );
    assert_eq!(std::fs::read(&padded_copy).unwrap(), saved_padded);
    ruby_edit.word_document_xml = Some(std::sync::Arc::new(
        xml.replace(">ぐ,う</w:t>", ">ぐうううう</w:t>"),
    ));
    assert!(
        formats::save(&mut ruby_edit, &ruby_copy)
            .unwrap_err()
            .contains("DOCX")
    );
    assert!(!ruby_copy.exists());
    ruby_edit.word_document_xml = Some(std::sync::Arc::new(
        xml.replace(">ぐ,う</w:t>", ">🦀AB</w:t>"),
    ));
    assert!(
        formats::save(&mut ruby_edit, &ruby_copy)
            .unwrap_err()
            .contains("DOCX")
    );
    assert!(!ruby_copy.exists());
    ruby_edit.word_document_xml = Some(std::sync::Arc::new(
        xml.replace(">ぐ,う</w:t>", ">グ)ウ</w:t>")
            .replacen(
                r#"<w:rubyAlign w:val="right""#,
                r#"<w:rubyAlign w:val="left""#,
                1,
            )
            .replace(">偶</w:t>", ">遇</w:t>")
            .replace(">やま</w:t>", ">やまなみ</w:t>")
            .replace(">山</w:t>", ">峰</w:t>")
            .replace(">かわ</w:t>", ">カワ</w:t>"),
    ));
    let combined_text = replacement
        .replacen("国", "國", 1)
        .replacen("偶", "遇", 1)
        .replacen("山", "峰", 1);
    let mut inconsistent = ruby_edit.clone();
    assert!(formats::save(&mut inconsistent, &ruby_copy).is_err());
    assert!(!ruby_copy.exists());
    ruby_edit.set_text(&combined_text);
    formats::save(&mut ruby_edit, &ruby_copy).unwrap();
    native_pdf::verify(&ruby_copy);
    let ruby_reopened = formats::open(&ruby_copy).unwrap();
    assert_eq!(ruby_reopened.text(), combined_text);
    let saved_bytes = std::fs::read(&ruby_copy).unwrap();
    let mut rejected = ruby_reopened.clone();
    let mut projected = rejected.clone();
    formats::save(&mut projected, &projection).unwrap();
    let package = Package::read(&projection).unwrap();
    let xml = std::str::from_utf8(&package.parts["word/document.xml"]).unwrap();
    assert!(xml.contains(">グ)ウ</w:t>"));
    assert!(xml.contains(r#"<w:rubyAlign w:val="left""#));
    assert!(xml.contains(">やまなみ</w:t>"));
    assert!(xml.contains(">峰</w:t>"));
    let punctuation_copy = temp.0.join("ruby-punctuation.doc");
    let mut punctuation = ruby_reopened.clone();
    punctuation.word_document_xml = Some(std::sync::Arc::new(xml.replace(">峰</w:t>", ">)</w:t>")));
    let punctuation_text = combined_text.replacen('峰', ")", 1);
    punctuation.set_text(&punctuation_text);
    formats::save(&mut punctuation, &punctuation_copy).unwrap();
    let mut punctuation = formats::open(&punctuation_copy).unwrap();
    assert_eq!(punctuation.text(), punctuation_text);
    formats::save(&mut punctuation, &projection).unwrap();
    let projected = Package::read(&projection).unwrap();
    let projected = std::str::from_utf8(&projected.parts["word/document.xml"]).unwrap();
    assert!(projected.contains(">やまなみ</w:t>"));
    assert!(projected.contains(">)</w:t>"));
    for invalid in ["グ\u{fffe}ウ", "グ\u{ffff}ウ"] {
        rejected.word_document_xml = Some(std::sync::Arc::new(
            xml.replace(">グ)ウ</w:t>", &format!(">{invalid}</w:t>")),
        ));
        assert!(formats::save(&mut rejected, &ruby_copy).is_err());
        assert_eq!(std::fs::read(&ruby_copy).unwrap(), saved_bytes);
    }
    rejected.word_document_xml = Some(std::sync::Arc::new(
        xml.replace(">グ)ウ</w:t>", ">グウウウウ</w:t>"),
    ));
    assert!(
        formats::save(&mut rejected, &ruby_copy)
            .unwrap_err()
            .contains("DOCX")
    );
    assert_eq!(std::fs::read(&ruby_copy).unwrap(), saved_bytes);
    let converted_path = temp.0.join("ruby-long-reading.docx");
    let mut converted = rejected.clone();
    formats::save(&mut converted, &converted_path).unwrap();
    let converted = formats::open(&converted_path).unwrap();
    assert_eq!(converted.text(), combined_text);
    let pages = layout::pages(&converted, &mut TextEngine::default()).unwrap();
    let reading: String = pages[3]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(reading.contains("グウウウウ"), "{reading}");
    let converted_xml = &converted.package.unwrap().parts["word/document.xml"];
    assert!(
        std::str::from_utf8(converted_xml)
            .unwrap()
            .contains(">グウウウウ</w:t>")
    );
    assert_eq!(std::fs::read(&ruby_copy).unwrap(), saved_bytes);
    rejected.word_document_xml = Some(std::sync::Arc::new(
        xml.replace(">グ)ウ</w:t>", ">ぐ</w:t>"),
    ));
    formats::save(&mut rejected, &ruby_copy).unwrap();
    let mut short = formats::open(&ruby_copy).unwrap();
    let pages = layout::pages(&short, &mut TextEngine::default()).unwrap();
    assert!(
        pages[3]
            .draws
            .iter()
            .any(|draw| matches!(draw, layout::Draw::Glyph(g) if g.unicode == "ぐ"))
    );
    let mut projected = short.clone();
    formats::save(&mut projected, &projection).unwrap();
    let package = Package::read(&projection).unwrap();
    let xml = std::str::from_utf8(&package.parts["word/document.xml"]).unwrap();
    assert!(xml.contains(">ぐ</w:t>"));
    short.word_document_xml = Some(std::sync::Arc::new(
        xml.replace(">ぐ</w:t>", ">ぐ,う</w:t>"),
    ));
    formats::save(&mut short, &ruby_copy).unwrap();
    let expanded = formats::open(&ruby_copy).unwrap();
    assert_eq!(expanded.text(), combined_text);
    let expanded_pages = layout::pages(&expanded, &mut TextEngine::default()).unwrap();
    let mut engine = TextEngine::default();
    let pdf_pages = layout::pages(&expanded, &mut engine).unwrap();
    let pdf = temp.0.join("ruby.pdf");
    wxele::pdf::export(&pdf_pages, &mut engine, &pdf).unwrap();
    let pdf = std::fs::read(pdf).unwrap();
    for text in ["遇", "ぐ", "う", "峰", "や", "み", "カ", "ワ"] {
        let mapping = format!("> <{:04X}>", text.encode_utf16().next().unwrap());
        assert!(
            pdf.windows(mapping.len())
                .any(|bytes| bytes == mapping.as_bytes()),
            "{text}"
        );
    }
    for expected in ["ぐ", ",", "う", "や", "カ"] {
        assert!(expanded_pages[3].draws.iter().any(|draw| matches!(
            draw, layout::Draw::Glyph(g) if g.unicode == expected
        )));
    }
    let pages = layout::pages(&ruby_reopened, &mut TextEngine::default()).unwrap();
    for (reading, base) in [("グ", "遇"), ("や", "峰"), ("カ", "川")] {
        let find = |text| {
            pages[3]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        assert!(find(reading).y < find(base).y);
        assert!((find(reading).x - find(base).x).abs() < 20.);
    }
    assert!(
        pages[3]
            .draws
            .iter()
            .any(|draw| matches!(draw, layout::Draw::Glyph(glyph) if glyph.unicode == "グ"))
    );
    assert_eq!(reopened_doc.print, edited.print);
    assert_eq!(std::fs::read(&path).unwrap(), original_bytes);
    let read_stream = |file: &std::path::Path, name| {
        use std::io::Read;
        let mut table = Vec::new();
        cfb::open(file)
            .unwrap()
            .open_stream(name)
            .unwrap()
            .read_to_end(&mut table)
            .unwrap();
        table
    };
    assert_eq!(read_stream(&path, "/0Table"), read_stream(&copy, "/0Table"));
    let field = bytes(
        &concat!(
            "\u{13} IF \u{13} MERGEFIELD\r Name \u{14}非表示\u{15}",
            "\u{14}表示\u{13} PAGE \u{14}7\u{15}\u{15}",
            "\u{13} XE Hidden \u{15}",
        )
        .encode_utf16()
        .collect::<Vec<_>>(),
    );
    assert!(
        read_stream(&copy, "/WordDocument")
            .windows(field.len())
            .any(|window| window == field)
    );
    let saved = std::fs::read(&copy).unwrap();
    formats::save(&mut edited, &copy).unwrap();
    assert_eq!(std::fs::read(&copy).unwrap(), saved);
    for unsupported in [
        replacement.replacen('É', "日", 1),
        replacement.replace('漢', "日本"),
        replacement.replace("表示7", "変更8"),
    ] {
        assert_ne!(unsupported, replacement);
        reopened_doc.set_text(&unsupported);
        assert!(formats::save(&mut reopened_doc, &copy).is_err());
        assert_eq!(std::fs::read(&copy).unwrap(), saved);
        reopened_doc = formats::open(&copy).unwrap();
    }
    reopened_doc.print.scale = 150.;
    assert!(formats::save(&mut reopened_doc, &copy).is_err());
    assert_eq!(std::fs::read(&copy).unwrap(), saved);

    let dop_start = clx.len() - dop.len();
    let tab_path = temp.0.join("tabs.doc");
    let mut tab_doc = formats::open(&copy).unwrap();
    let mut package = tab_doc.package.as_deref().unwrap().clone();
    let rels = package.get("word/_rels/document.xml.rels").unwrap();
    let target = rels
        .elements()
        .find(|rel| {
            rel.attr("Type")
                .is_some_and(|kind| kind.ends_with("/settings"))
        })
        .unwrap()
        .attr("Target")
        .unwrap();
    let settings_path = formats::resolve_part("word/document.xml", target).unwrap();
    let mut settings = package.get(&settings_path).unwrap();
    settings
        .child_mut("defaultTabStop")
        .unwrap()
        .set("w:val", "720");
    package.put(&settings_path, &settings);
    tab_doc
        .word_parts
        .insert(settings_path.clone(), package.parts[&settings_path].clone());
    tab_doc.set_text(&tab_doc.text().replacen("Z\tY", "Q\tY", 1));
    formats::save(&mut tab_doc, &tab_path).unwrap();
    let tab_reopened = formats::open(&tab_path).unwrap();
    assert_eq!(tab_reopened.text(), tab_doc.text());
    assert_eq!(
        tab_reopened
            .package
            .as_deref()
            .unwrap()
            .get(&settings_path)
            .unwrap()
            .child("defaultTabStop")
            .unwrap()
            .attr("w:val"),
        Some("720")
    );
    let mut expected_table = read_stream(&copy, "/0Table");
    expected_table[dop_start + 10..dop_start + 12].copy_from_slice(&720_u16.to_le_bytes());
    assert_eq!(read_stream(&tab_path, "/0Table"), expected_table);

    let page_path = temp.0.join("paper.doc");
    let mut page_doc = formats::open(&tab_path).unwrap();
    page_doc.print.custom_paper = Some([600., 800.]);
    page_doc.print.landscape = false;
    let mut margins = page_doc.print.page_margins();
    margins.left = 72.;
    margins.top = 54.;
    page_doc.print.margins = Some(margins);
    formats::save(&mut page_doc, &page_path).unwrap();
    let page_reopened = formats::open(&page_path).unwrap();
    assert_eq!(page_reopened.print.size(), (600., 800.));
    assert!(!page_reopened.print.landscape);
    assert_eq!(page_reopened.print.page_margins(), margins);
    assert_eq!(page_reopened.text(), page_doc.text());
    let pages = layout::pages(&page_reopened, &mut TextEngine::default()).unwrap();
    assert_eq!((pages[0].width, pages[0].height), (500., 700.));
    assert_eq!((pages[2].width, pages[2].height), (600., 800.));
    assert_eq!(read_stream(&page_path, "/0Table"), expected_table);
    let word_after = read_stream(&page_path, "/WordDocument");
    assert!(
        word_after
            .windows(4)
            .any(|bytes| bytes == [0x23, 0x90, 0xC8, 0xFB])
    ); // -1080 twips
    margins.footer += 1.;
    page_doc.print.margins = Some(margins);
    formats::save(&mut page_doc, &page_path).unwrap();
    assert_eq!(
        formats::open(&page_path).unwrap().print.page_margins(),
        margins
    );
    let sepx_table = u32::from_le_bytes(word[174..178].try_into().unwrap()) as usize;
    let first_pointer = sepx_table + 3 * 4 + 2;
    let final_pointer = first_pointer + 12;
    let added_word = read_stream(&page_path, "/WordDocument");
    let added_table = read_stream(&page_path, "/0Table");
    let added_offset = u32::from_le_bytes(
        added_table[final_pointer..final_pointer + 4]
            .try_into()
            .unwrap(),
    );
    assert!(added_offset >= meaningful_word_size);
    let added_end = u32::from_le_bytes(added_word[36..40].try_into().unwrap()) as usize;
    assert_eq!(added_end + 5, added_word.len());
    assert_eq!(&added_word[added_word.len() - 5..], &[0xA5; 5]);
    assert_eq!(
        &added_table[..final_pointer],
        &expected_table[..final_pointer]
    );
    assert_eq!(
        &added_table[final_pointer + 4..],
        &expected_table[final_pointer + 4..]
    );
    assert_eq!(
        &added_word[40..meaningful_word_size as usize],
        &word_after[40..meaningful_word_size as usize]
    );

    let shared_path = temp.0.join("shared.doc");
    std::fs::copy(&page_path, &shared_path).unwrap();
    let mut shared_table = added_table;
    let first = shared_table[first_pointer..first_pointer + 4].to_vec();
    shared_table[final_pointer..final_pointer + 4].copy_from_slice(&first);
    cfb::open_rw(&shared_path)
        .unwrap()
        .open_stream("/0Table")
        .unwrap()
        .write_all(&shared_table)
        .unwrap();
    let mut shared_doc = formats::open(&shared_path).unwrap();
    let mut shared_margins = shared_doc.print.page_margins();
    shared_margins.left += 5.;
    shared_doc.print.margins = Some(shared_margins);
    formats::save(&mut shared_doc, &shared_path).unwrap();
    assert_eq!(
        formats::open(&shared_path).unwrap().print.page_margins(),
        shared_margins
    );
    let shared_table = read_stream(&shared_path, "/0Table");
    assert_eq!(&shared_table[first_pointer..first_pointer + 4], first);
    assert_ne!(&shared_table[final_pointer..final_pointer + 4], first);

    let implicit_path = temp.0.join("implicit-section.doc");
    std::fs::copy(&path, &implicit_path).unwrap();
    let mut implicit_word = word.clone();
    implicit_word[56..60].fill(0); // No header story.
    implicit_word[174..182].fill(0); // No section table.
    implicit_word[214..222].fill(0); // No header table.
    cfb::open_rw(&implicit_path)
        .unwrap()
        .open_stream("/WordDocument")
        .unwrap()
        .write_all(&implicit_word)
        .unwrap();
    let mut implicit = formats::open(&implicit_path).unwrap();
    let implicit_text = implicit.text();
    let mut implicit_margins = implicit.print.page_margins();
    implicit_margins.right += 12.;
    implicit.print.margins = Some(implicit_margins);
    implicit.print.custom_paper = Some([500., 700.]);
    formats::save(&mut implicit, &implicit_path).unwrap();
    let implicit_reopened = formats::open(&implicit_path).unwrap();
    assert_eq!(implicit_reopened.text(), implicit_text);
    assert_eq!(implicit_reopened.print.size(), (500., 700.));
    assert_eq!(implicit_reopened.print.page_margins(), implicit_margins);
    let section_table = read_stream(&implicit_path, "/0Table");
    assert_eq!(&section_table[..clx.len()], clx);
    assert_eq!(&section_table[clx.len()..clx.len() + 4], &[0; 4]);
    assert_eq!(
        &section_table[clx.len() + 4..clx.len() + 8],
        &main_count.to_le_bytes()
    );
    assert_eq!(section_table.len(), clx.len() + 20);
    let saved = std::fs::read(&implicit_path).unwrap();
    formats::save(&mut implicit, &implicit_path).unwrap();
    assert_eq!(std::fs::read(&implicit_path).unwrap(), saved);

    let alignment_path = temp.0.join("section-alignment.doc");
    let mut aligned = formats::open(&path).unwrap();
    let mut root = aligned
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let first_section = root
        .child_mut("body")
        .unwrap()
        .child_mut("p")
        .unwrap()
        .child_mut("pPr")
        .unwrap()
        .child_mut("sectPr")
        .unwrap();
    first_section.push(first_section.new_child("vAlign").with("w:val", "center"));
    aligned.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut aligned, &alignment_path).unwrap();
    let aligned = formats::open(&alignment_path).unwrap();
    let root = aligned
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let mut alignment = Vec::new();
    root.all("vAlign", &mut alignment);
    assert_eq!(
        alignment
            .iter()
            .map(|node| node.attr("w:val"))
            .collect::<Vec<_>>(),
        [Some("center"), Some("bottom")]
    );
    let new_table = read_stream(&alignment_path, "/0Table");
    assert_ne!(
        &new_table[first_pointer..first_pointer + 4],
        &clx[first_pointer..first_pointer + 4]
    );
    assert_eq!(
        &new_table[final_pointer..final_pointer + 4],
        &clx[final_pointer..final_pointer + 4]
    );
    let first_body_y = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "A" => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    assert!(first_body_y(&aligned) > first_body_y(&formats::open(&path).unwrap()));

    let numbered_path = temp.0.join("section-number.doc");
    let mut numbered = formats::open(&path).unwrap();
    for (start, format, expected_footer) in [
        (Some("40000"), "decimal", None),
        (None, "decimalFullWidth", Some("SECOND-EVEN４/4/2")),
    ] {
        let mut root = numbered
            .package
            .as_deref()
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        let number = root
            .child_mut("body")
            .unwrap()
            .child_mut("sectPr")
            .unwrap()
            .child_mut("pgNumType")
            .unwrap();
        if let Some(start) = start {
            number.set("w:start", start);
        } else {
            number.remove_attribute("w:start");
        }
        number.set("w:fmt", format);
        numbered.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
        formats::save(&mut numbered, &numbered_path).unwrap();
        numbered = formats::open(&numbered_path).unwrap();
        let root = numbered
            .package
            .as_deref()
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        let number = root
            .child("body")
            .unwrap()
            .child("sectPr")
            .unwrap()
            .child("pgNumType")
            .unwrap();
        assert_eq!(number.attr("w:start"), start);
        assert_eq!(number.attr("w:fmt"), Some(format));
        let pages = layout::pages(&numbered, &mut TextEngine::default()).unwrap();
        let glyphs: String = pages[3]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        if let Some(expected_footer) = expected_footer {
            assert!(glyphs.contains(expected_footer), "{glyphs}");
        } else {
            assert!(!glyphs.contains("SECOND-EVEN"), "{glyphs}");
        }
    }
    assert_eq!(read_stream(&numbered_path, "/0Table"), clx);

    let lines_path = temp.0.join("line-numbers.doc");
    let mut lines = formats::open(&path).unwrap();
    let mut root = lines
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let body = root.child_mut("body").unwrap();
    let first = body
        .child_mut("p")
        .unwrap()
        .child_mut("pPr")
        .unwrap()
        .child_mut("sectPr")
        .unwrap();
    let before_page_numbers = first
        .children
        .iter()
        .position(
            |node| matches!(node, Node::Element(e) if matches!(e.local(), "pgNumType" | "cols")),
        )
        .unwrap();
    let numbering = first
        .new_child("lnNumType")
        .with("w:countBy", "1")
        .with("w:restart", "newPage");
    first
        .children
        .insert(before_page_numbers, Node::Element(numbering));
    let final_numbers = body
        .child_mut("sectPr")
        .unwrap()
        .child_mut("lnNumType")
        .unwrap();
    final_numbers.set("w:restart", "continuous");
    final_numbers.set("w:start", "6");
    final_numbers.set("w:countBy", "2");
    final_numbers.remove_attribute("w:distance");
    lines.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut lines, &lines_path).unwrap();
    let saved_lines = std::fs::read(&lines_path).unwrap();
    formats::save(&mut lines, &lines_path).unwrap();
    assert_eq!(std::fs::read(&lines_path).unwrap(), saved_lines);
    let line_read = formats::open(&lines_path).unwrap();
    let mut root = line_read
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let mut numbering = Vec::new();
    root.all("lnNumType", &mut numbering);
    assert_eq!(numbering.len(), 2);
    assert_eq!(numbering[0].attr("w:restart"), Some("newPage"));
    assert_eq!(numbering[1].attr("w:restart"), Some("continuous"));
    assert_eq!(numbering[1].attr("w:start"), Some("6"));
    assert_eq!(numbering[1].attr("w:countBy"), Some("2"));
    assert_eq!(numbering[1].attr("w:distance"), None);
    root.child_mut("body")
        .unwrap()
        .child_mut("sectPr")
        .unwrap()
        .remove("lnNumType");
    lines.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut lines, &lines_path).unwrap();
    let line_read = formats::open(&lines_path).unwrap();
    let root = line_read
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    assert!(
        root.child("body")
            .unwrap()
            .child("sectPr")
            .unwrap()
            .child("lnNumType")
            .is_none()
    );

    let break_path = temp.0.join("section-break.doc");
    let mut break_doc = formats::open(&path).unwrap();
    let mut root = break_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    root.child_mut("body")
        .unwrap()
        .child_mut("sectPr")
        .unwrap()
        .child_mut("type")
        .unwrap()
        .set("w:val", "evenPage");
    break_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut break_doc, &break_path).unwrap();
    let broken = formats::open(&break_path).unwrap();
    assert_eq!(broken.text(), break_doc.text());
    let pages = layout::pages(&broken, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    assert!(
        pages[1]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "韓"))
    );
    assert_eq!((pages[1].width, pages[1].height), (750., 550.));
    assert_eq!(read_stream(&break_path, "/0Table"), clx);
    let first_section_offset =
        u32::from_le_bytes(clx[first_pointer..first_pointer + 4].try_into().unwrap()) as usize;
    let mut expected_word = word.clone();
    expected_word[first_section_offset + 4] = 3;
    assert_eq!(read_stream(&break_path, "/WordDocument"), expected_word);

    let grid_path = temp.0.join("line-grid.doc");
    let mut grid_doc = formats::open(&path).unwrap();
    let mut root = grid_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let section = root.child_mut("body").unwrap().child_mut("sectPr").unwrap();
    section.push(
        section
            .new_child("docGrid")
            .with("w:type", "lines")
            .with("w:linePitch", "620"),
    );
    grid_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut grid_doc, &grid_path).unwrap();
    let mut grid_doc = formats::open(&grid_path).unwrap();
    let mut root = grid_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let mut grids = Vec::new();
    root.all("docGrid", &mut grids);
    assert_eq!(grids.len(), 1);
    assert_eq!(grids[0].attr("w:type"), Some("lines"));
    assert_eq!(grids[0].attr("w:linePitch"), Some("620"));
    let grid_docx = temp.0.join("line-grid.docx");
    formats::save(&mut grid_doc.clone(), &grid_docx).unwrap();
    let converted = formats::open(&grid_docx).unwrap();
    let expected = layout::pages(&grid_doc, &mut TextEngine::default()).unwrap();
    let actual = layout::pages(&converted, &mut TextEngine::default()).unwrap();
    assert_eq!(expected.len(), actual.len());
    root.child_mut("body")
        .unwrap()
        .child_mut("sectPr")
        .unwrap()
        .child_mut("docGrid")
        .unwrap()
        .set("w:type", "default");
    grid_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut grid_doc, &grid_path).unwrap();
    let cleared = formats::open(&grid_path).unwrap();
    let root = cleared
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    assert_eq!(
        root.child("body")
            .unwrap()
            .child("sectPr")
            .unwrap()
            .child("docGrid")
            .unwrap()
            .attr("w:type"),
        Some("default")
    );

    let character_path = temp.0.join("character-grid.doc");
    let mut character_doc = formats::open(&path).unwrap();
    let mut root = character_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let section = root.child_mut("body").unwrap().child_mut("sectPr").unwrap();
    section.push(
        section
            .new_child("docGrid")
            .with("w:type", "snapToChars")
            .with("w:linePitch", "640")
            .with("w:charSpace", "-4096"),
    );
    character_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut character_doc, &character_path).unwrap();
    let mut character_doc = formats::open(&character_path).unwrap();
    let mut root = character_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let grid = root
        .child_mut("body")
        .unwrap()
        .child_mut("sectPr")
        .unwrap()
        .child_mut("docGrid")
        .unwrap();
    assert_eq!(grid.attr("w:type"), Some("snapToChars"));
    assert_eq!(grid.attr("w:linePitch"), Some("640"));
    assert_eq!(grid.attr("w:charSpace"), Some("-4096"));
    let raw_character = [
        0x7030u16.to_le_bytes().as_slice(),
        (-4096i32).to_le_bytes().as_slice(),
    ]
    .concat();
    assert!(
        read_stream(&character_path, "/WordDocument")
            .windows(raw_character.len())
            .any(|window| window == raw_character)
    );
    for mode in ["linesAndChars", "lines"] {
        root.child_mut("body")
            .unwrap()
            .child_mut("sectPr")
            .unwrap()
            .child_mut("docGrid")
            .unwrap()
            .set("w:type", mode);
        character_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
        formats::save(&mut character_doc, &character_path).unwrap();
        character_doc = formats::open(&character_path).unwrap();
        root = character_doc
            .package
            .as_deref()
            .unwrap()
            .get("word/document.xml")
            .unwrap();
        let grid = root
            .child("body")
            .unwrap()
            .child("sectPr")
            .unwrap()
            .child("docGrid")
            .unwrap();
        assert_eq!(grid.attr("w:type"), Some(mode));
        assert_eq!(grid.attr("w:linePitch"), Some("640"));
        assert_eq!(grid.attr("w:charSpace"), Some("-4096"));
    }

    let columns_path = temp.0.join("equal-columns.doc");
    let mut columns_doc = formats::open(&path).unwrap();
    let mut root = columns_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let section = root.child_mut("body").unwrap().child_mut("sectPr").unwrap();
    let columns = section.child_mut("cols").unwrap();
    columns.set("w:num", "3");
    columns.set("w:equalWidth", "1");
    columns.set("w:space", "400");
    columns.set("w:sep", "1");
    section.child_mut("bidi").unwrap().set("w:val", "0");
    columns_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut columns_doc, &columns_path).unwrap();
    let reread = formats::open(&columns_path).unwrap();
    let root = reread
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let mut columns = Vec::new();
    root.all("cols", &mut columns);
    assert_eq!(columns[0].attr("w:equalWidth"), Some("0"));
    assert_eq!(columns[1].attr("w:num"), Some("3"));
    assert_eq!(columns[1].attr("w:space"), Some("400"));
    assert_eq!(columns[1].attr("w:sep"), Some("1"));
    assert!(
        root.child("body")
            .unwrap()
            .child("sectPr")
            .unwrap()
            .child("bidi")
            .is_none()
    );
    let pages = layout::pages(&reread, &mut TextEngine::default()).unwrap();
    assert!(
        pages[2]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Line { x, x2, .. } if x == x2))
    );

    let custom_path = temp.0.join("custom-columns.doc");
    let mut custom_doc = formats::open(&path).unwrap();
    let mut root = custom_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let set_columns = |root: &mut formats::Element, second_width: &str| {
        let first_columns = root
            .child_mut("body")
            .unwrap()
            .elements_mut()
            .find_map(|paragraph| {
                paragraph
                    .child_mut("pPr")?
                    .child_mut("sectPr")?
                    .child_mut("cols")
            })
            .unwrap();
        for (column, (width, gap)) in first_columns
            .elements_mut()
            .zip([("3200", "480"), (second_width, "0")])
        {
            column.set("w:w", width);
            column.set("w:space", gap);
        }
    };
    set_columns(&mut root, "4400");
    custom_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    let error = formats::save(&mut custom_doc, &custom_path).unwrap_err();
    assert!(error.contains("本文幅"), "{error}");
    assert!(!custom_path.exists());
    set_columns(&mut root, "4320");
    custom_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut custom_doc, &custom_path).unwrap();
    let reread = formats::open(&custom_path).unwrap();
    let root = reread
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let mut columns = Vec::new();
    root.all("cols", &mut columns);
    assert_eq!(columns[0].attr("w:equalWidth"), Some("0"));
    assert_eq!(columns[1].attr("w:num"), Some("2"));
    assert_eq!(columns[1].attr("w:space"), Some("600"));
    assert_eq!(columns[1].elements().count(), 0);
    assert_eq!(
        columns[0]
            .elements()
            .map(|column| (column.attr("w:w"), column.attr("w:space")))
            .collect::<Vec<_>>(),
        [(Some("3200"), Some("480")), (Some("4320"), Some("0"))]
    );
    let pages = layout::pages(&reread, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "X" && (glyph.x - 246.).abs() < 1.))
    );
    assert_eq!(read_stream(&custom_path, "/0Table"), clx);
    let saved_word = read_stream(&custom_path, "/WordDocument");
    assert_eq!(
        &saved_word[..first_section_offset],
        &word[..first_section_offset]
    );
    let section_length = u16::from_le_bytes(
        word[first_section_offset..first_section_offset + 2]
            .try_into()
            .unwrap(),
    );
    let next_section = first_section_offset + 2 + usize::from(section_length);
    assert_eq!(&saved_word[next_section..], &word[next_section..]);

    let gutter_path = temp.0.join("section-gutter.doc");
    let mut gutter_doc = formats::open(&path).unwrap();
    let mut root = gutter_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let first_section = root
        .child_mut("body")
        .unwrap()
        .elements_mut()
        .find_map(|paragraph| paragraph.child_mut("pPr")?.child_mut("sectPr"))
        .unwrap();
    first_section
        .child_mut("pgMar")
        .unwrap()
        .set("w:gutter", "160");
    gutter_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut gutter_doc, &gutter_path).unwrap();
    let reread = formats::open(&gutter_path).unwrap();
    let pages = layout::pages(&reread, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "A" && (glyph.x - 58.).abs() < 1.))
    );
    let mut expected_word = word.clone();
    let gutter_offset = word[first_section_offset..next_section]
        .windows(4)
        .position(|bytes| bytes == [0x25, 0xB0, 240, 0])
        .unwrap()
        + first_section_offset
        + 2;
    expected_word[gutter_offset..gutter_offset + 2].copy_from_slice(&160u16.to_le_bytes());
    assert_eq!(read_stream(&gutter_path, "/WordDocument"), expected_word);
    assert_eq!(read_stream(&gutter_path, "/0Table"), clx);

    let rtl_path = temp.0.join("rtl-gutter.doc");
    let mut rtl_doc = reread;
    let mut root = rtl_doc
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let first_section = root
        .child_mut("body")
        .unwrap()
        .elements_mut()
        .find_map(|paragraph| paragraph.child_mut("pPr")?.child_mut("sectPr"))
        .unwrap();
    first_section.push(first_section.new_child("rtlGutter"));
    rtl_doc.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    formats::save(&mut rtl_doc, &rtl_path).unwrap();
    let mut reread = formats::open(&rtl_path).unwrap();
    let pages = layout::pages(&reread, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "A" && (glyph.x - 50.).abs() < 1.))
    );
    let mut root = reread
        .package
        .as_deref()
        .unwrap()
        .get("word/document.xml")
        .unwrap();
    let mut settings = Vec::new();
    root.all("rtlGutter", &mut settings);
    assert_eq!(settings.len(), 2);
    root.child_mut("body")
        .unwrap()
        .elements_mut()
        .find_map(|paragraph| paragraph.child_mut("pPr")?.child_mut("sectPr"))
        .unwrap()
        .remove("rtlGutter");
    reread.word_document_xml = Some(String::from_utf8(root.bytes()).unwrap().into());
    let left_path = temp.0.join("left-gutter.doc");
    formats::save(&mut reread, &left_path).unwrap();
    let left = formats::open(&left_path).unwrap();
    let pages = layout::pages(&left, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "A" && (glyph.x - 58.).abs() < 1.))
    );
    assert_eq!(
        read_stream(&left_path, "/0Table"),
        read_stream(&rtl_path, "/0Table")
    );

    let top_path = temp.0.join("top-gutter.doc");
    let settings_part = "word/settings1.xml";
    let mut top_gutter = formats::open(&path).unwrap();
    let mut settings = top_gutter
        .package
        .as_deref()
        .unwrap()
        .get(settings_part)
        .unwrap();
    settings.remove("mirrorMargins");
    settings
        .children
        .insert(0, formats::Node::Element(settings.new_child("gutterAtTop")));
    top_gutter
        .word_parts
        .insert(settings_part.into(), settings.bytes());
    formats::save(&mut top_gutter, &top_path).unwrap();
    let mut expected_table = clx.clone();
    expected_table[dop_start + 6] &= !0x20;
    expected_table[dop_start + 83] |= 0x80;
    assert_eq!(read_stream(&top_path, "/0Table"), expected_table);
    assert_eq!(read_stream(&top_path, "/WordDocument"), word);
    let mut top_gutter = formats::open(&top_path).unwrap();
    let first = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "A" => Some((glyph.x, glyph.y)),
                _ => None,
            })
            .unwrap()
    };
    let (x, y) = first(&top_gutter);
    assert!((x - 50.).abs() < 1.);
    assert!((y - first(&reopened).1 - 12.).abs() < 0.05);
    settings.remove("gutterAtTop");
    settings.children.insert(
        0,
        formats::Node::Element(settings.new_child("mirrorMargins")),
    );
    top_gutter
        .word_parts
        .insert(settings_part.into(), settings.bytes());
    let facing_path = temp.0.join("facing-gutter.doc");
    formats::save(&mut top_gutter, &facing_path).unwrap();
    assert_eq!(read_stream(&facing_path, "/0Table"), clx);
    assert_eq!(
        first(&formats::open(&facing_path).unwrap()),
        first(&reopened)
    );
}

#[test]
fn xlsx_print_settings_ignore_same_named_extension_elements() {
    const EXT: &str = "urn:print-metadata";
    let temp = Temp::new();
    let path = temp.0.join("print-namespaces.xlsx");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet_name = sheets[0].name.replace('\'', "''");
    let print = &mut sheets[0].print;
    print.landscape = true;
    print.grid = true;
    print.fit_width = true;
    print.margin = 27.;
    print.header = "&L正式な見出し".into();
    print.range = "A1:B2".into();
    formats::save(&mut doc, &path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut package = Package::read(&path).unwrap();
    let mut root = package.get(part).unwrap();
    let extension = |name| {
        Element::new(&format!("extra:{name}"))
            .with("xmlns:extra", EXT)
            .with("marker", "unchanged")
    };
    for name in ["pageSetup", "pageMargins", "printOptions", "headerFooter"] {
        root.children.insert(0, Node::Element(extension(name)));
    }
    let spreadsheet = |e: &Element| e.namespace_uri() != Some(EXT);
    for (parent, field) in [("sheetPr", "pageSetUpPr"), ("headerFooter", "oddHeader")] {
        let element = root
            .elements_mut()
            .find(|e| e.local() == parent && spreadsheet(e))
            .unwrap();
        element.children.insert(0, Node::Element(extension(field)));
    }
    package.put(part, &root);
    let workbook_part = "xl/workbook.xml";
    let mut workbook = package.get(workbook_part).unwrap();
    let mut foreign_names = extension("definedNames");
    foreign_names.push(
        extension("definedName")
            .with("name", "_xlnm.Print_Area")
            .with("localSheetId", "0"),
    );
    workbook.children.insert(0, Node::Element(foreign_names));
    let names = workbook
        .elements_mut()
        .find(|e| e.local() == "definedNames" && spreadsheet(e))
        .unwrap();
    names.elements_mut().next().unwrap().children = vec![Node::Text("帳票範囲".into())];
    names.push(
        names
            .value_child("definedName", &format!("'{sheet_name}'!$A$1:$B$2"))
            .with("name", "帳票範囲"),
    );
    names.push(extension("definedName").with("name", "帳票範囲"));
    names.push(
        extension("definedName")
            .with("name", "_xlnm.Print_Titles")
            .with("localSheetId", "0"),
    );
    package.put(workbook_part, &workbook);
    package.write(&path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        unreachable!()
    };
    let print = &mut sheets[0].print;
    assert!(print.landscape && print.grid && print.fit_width);
    assert_eq!(print.page_margins().left, 27.);
    assert_eq!(print.header, "&L正式な見出し");
    assert_eq!(print.range, "帳票範囲");
    assert!(print.repeat_rows.is_empty());
    assert!(print.repeat_columns.is_empty());
    print.header = "&L更新した見出し".into();
    print.landscape = false;
    formats::save(&mut reopened, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(part).unwrap();
    let marker_count = |root: &Element| {
        root.elements()
            .filter(|e| e.namespace_uri() == Some(EXT) && e.attr("marker") == Some("unchanged"))
            .count()
    };
    assert_eq!(marker_count(&saved), 4);
    let saved_book = Package::read(&path).unwrap().get(workbook_part).unwrap();
    assert_eq!(marker_count(&saved_book), 1);
    let saved_names = saved_book
        .elements()
        .find(|e| e.local() == "definedNames" && spreadsheet(e))
        .unwrap();
    assert_eq!(marker_count(saved_names), 2);
    for parent in ["sheetPr", "headerFooter"] {
        assert_eq!(
            marker_count(
                saved
                    .elements()
                    .find(|e| e.local() == parent && spreadsheet(e))
                    .unwrap()
            ),
            1
        );
    }
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(!sheets[0].print.landscape);
    assert_eq!(sheets[0].print.header, "&L更新した見出し");
    assert_eq!(sheets[0].print.range, "帳票範囲");
    assert_eq!(
        layout::pages(&reopened, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn asymmetric_margins_and_column_breaks_preserve_print_geometry() {
    let t = Temp::new();
    let p = t.0.join("geometry.xlsx");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let s = &mut sheets[0];
    s.print.fit_width = false;
    s.print.range = "A1:D2".into();
    s.print.grid = true;
    s.print.column_breaks = vec![2];
    s.print.margins = Some(PageMargins {
        left: 18.,
        right: 72.,
        top: 54.,
        bottom: 36.,
        header: 9.,
        footer: 18.,
    });
    formats::save(&mut doc, &p).unwrap();
    let mut doc = formats::open(&p).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let m = sheets[0].print.page_margins();
    assert_eq!(
        [m.left, m.right, m.top, m.bottom, m.header, m.footer],
        [18., 72., 54., 36., 9., 18.]
    );
    assert_eq!(sheets[0].print.column_breaks, vec![2]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for p in pages {
        assert!(
            p.draws
                .iter()
                .any(|d| matches!(d, Draw::Line { x, y, y2, width, .. }
                    if *x == 18. && y == y2 && (*y - *width / 2. - 54.).abs() < 0.001))
        );
    }
    let p2 = t.0.join("second.xlsx");
    formats::save(&mut doc, &p2).unwrap();
    let pkg = Package::read(&p2).unwrap();
    let root = pkg.get("xl/worksheets/wxele-sheet1.xml").unwrap();
    let brk = root.child("colBreaks").unwrap().elements().next().unwrap();
    assert_eq!(brk.attr("id"), Some("2"));
    assert_eq!(brk.attr("max"), Some("1048575"));
    let margins = root.child("pageMargins").unwrap();
    assert_eq!(margins.attr("right"), Some("1"));

    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut pkg = pkg;
    let mut root = root;
    let breaks = root.child_mut("colBreaks").unwrap();
    breaks.set("count", "3");
    breaks.set("xmlns:custom", "urn:wxele:break-fixture");
    let manual = breaks.elements_mut().next().unwrap();
    manual.set("id", " 02 ");
    manual.set("min", " 04 ");
    manual.set("custom:marker", "keep");
    for id in [" 03 ", "5"] {
        breaks.push(
            breaks
                .new_child("brk")
                .with("id", id)
                .with("max", "1048575")
                .with("pt", "1"),
        );
    }
    let original = breaks.bytes();
    pkg.put(part, &root);
    pkg.write(&p2).unwrap();
    let mut doc = formats::open(&p2).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].print.column_breaks.is_empty());
    assert_eq!(
        sheets[0].print.partial_column_breaks,
        [PartialPageBreak {
            position: 2,
            first: 5,
            last: 1_048_576,
        }]
    );
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
    let unchanged = t.0.join("unchanged-breaks.xlsx");
    formats::save(&mut doc, &unchanged).unwrap();
    let output = Package::read(&unchanged).unwrap().get(part).unwrap();
    assert_eq!(output.child("colBreaks").unwrap().bytes(), original);

    let mut moved = doc.clone();
    use wxele::sheet_edit::{self, Action, Axis};
    sheet_edit::apply(&mut moved, 0, Axis::Row, Action::Delete, 1, 1).unwrap();
    sheet_edit::apply(&mut moved, 0, Axis::Column, Action::Insert, 3, 1).unwrap();
    let moved_path = t.0.join("moved-breaks.xlsx");
    formats::save(&mut moved, &moved_path).unwrap();
    let reopened = formats::open(&moved_path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].print.partial_column_breaks,
        [PartialPageBreak {
            position: 3,
            first: 4,
            last: 1_048_575
        }]
    );
    let output = Package::read(&moved_path).unwrap().get(part).unwrap();
    let breaks = output.child("colBreaks").unwrap();
    assert_eq!(breaks.attr("count"), Some("3"));
    assert_eq!(breaks.attr("manualBreakCount"), Some("1"));
    let mut entries = breaks.elements();
    let moved = entries.next().unwrap();
    assert_eq!(moved.attr("id"), Some("3"));
    assert_eq!(moved.attr("min"), Some("3"));
    assert_eq!(moved.attr("max"), Some("1048574"));
    assert_eq!(moved.attr("custom:marker"), Some("keep"));
    let automatic = entries.next().unwrap();
    assert_eq!(automatic.attr("id"), Some("4"));
    assert_eq!(automatic.attr("pt"), Some("1"));
    let automatic = entries.next().unwrap();
    assert_eq!(automatic.attr("id"), Some("6"));
    assert_eq!(automatic.attr("pt"), Some("1"));

    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.column_breaks = vec![3];
    let edited = t.0.join("edited-breaks.xlsx");
    formats::save(&mut doc, &edited).unwrap();
    let output = Package::read(&edited).unwrap().get(part).unwrap();
    let breaks = output.child("colBreaks").unwrap();
    assert_eq!(breaks.attr("count"), Some("4"));
    assert_eq!(breaks.attr("manualBreakCount"), Some("2"));
    assert_eq!(
        breaks
            .elements()
            .map(|brk| (
                brk.attr("id"),
                brk.attr("man"),
                brk.attr("min"),
                brk.attr("pt")
            ))
            .collect::<Vec<_>>(),
        [
            (Some(" 02 "), Some("1"), Some(" 04 "), None),
            (Some(" 03 "), None, None, Some("1")),
            (Some("3"), Some("1"), Some("0"), None),
            (Some("5"), None, None, Some("1")),
        ]
    );
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.column_breaks.clear();
    sheets[0].print.partial_column_breaks.clear();
    let reset = t.0.join("reset-breaks.xlsx");
    formats::save(&mut doc, &reset).unwrap();
    let output = Package::read(&reset).unwrap().get(part).unwrap();
    let breaks = output.child("colBreaks").unwrap();
    assert_eq!(breaks.attr("count"), Some("2"));
    assert_eq!(breaks.attr("manualBreakCount"), Some("0"));
    assert_eq!(
        breaks
            .elements()
            .map(|brk| (brk.attr("id"), brk.attr("pt")))
            .collect::<Vec<_>>(),
        [(Some(" 03 "), Some("1")), (Some("5"), Some("1"))]
    );
}

#[test]
fn xlsx_ignores_out_of_range_source_break_positions_and_preserves_xml() {
    let temp = Temp::new();
    let path = temp.0.join("source-breaks.xlsx");
    let mut doc = book();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    for (name, bad) in [("rowBreaks", "1048577"), ("colBreaks", "16385")] {
        let mut foreign =
            Element::new(&format!("extra:{name}")).with("xmlns:extra", "urn:print-metadata");
        foreign.push(foreign.new_child("brk").with("id", "3").with("man", "1"));
        root.push(foreign);
        let mut group = root
            .new_child(name)
            .with("count", "4")
            .with("manualBreakCount", "4");
        for id in ["0", "2", "2", bad] {
            group.push(group.new_child("brk").with("id", id).with("man", "1"));
        }
        root.push(group);
    }
    package.put(part, &root);
    let root = package.get(part).unwrap();
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    // With min and max omitted, each break covers only the first cell.
    let span = PartialPageBreak { position: 2, first: 1, last: 1 };
    assert!(sheets[0].print.row_breaks.is_empty());
    assert!(sheets[0].print.column_breaks.is_empty());
    assert_eq!(sheets[0].print.partial_row_breaks, [span]);
    assert_eq!(sheets[0].print.partial_column_breaks, [span]);
    formats::save(&mut doc, &path).unwrap();
    let result = Package::read(&path).unwrap().get(part).unwrap();
    for name in ["rowBreaks", "colBreaks"] {
        assert_eq!(
            result
                .elements()
                .filter(|e| e.local() == name)
                .map(Element::bytes)
                .collect::<Vec<_>>(),
            root.elements()
                .filter(|e| e.local() == name)
                .map(Element::bytes)
                .collect::<Vec<_>>(),
        );
    }
    use wxele::sheet_edit::{self, Action, Axis};
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 1, 2).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 1, 2).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert!(sheets[0].print.row_breaks.is_empty());
    assert!(sheets[0].print.column_breaks.is_empty());
    assert!(sheets[0].print.partial_row_breaks.is_empty());
    assert!(sheets[0].print.partial_column_breaks.is_empty());
    let result = Package::read(&path).unwrap().get(part).unwrap();
    for name in ["rowBreaks", "colBreaks"] {
        let foreign = |root: &Element| {
            root.elements()
                .find(|e| e.local() == name && e.namespace_uri() == Some("urn:print-metadata"))
                .unwrap()
                .bytes()
        };
        assert_eq!(foreign(&result), foreign(&root));
    }
}

#[test]
fn xlsx_manual_break_limit_and_invalid_ids_protect_the_existing_file() {
    let t = Temp::new();
    let path = t.0.join("break-limit.xlsx");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.row_breaks = (1..=1026).collect();
    formats::save(&mut doc, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    doc = formats::open(&path).unwrap();
    for (column, invalid) in [
        (false, (1..=1027).collect::<Vec<_>>()),
        (true, (1..=1027).collect()),
        (false, vec![0]),
        (true, vec![16_385]),
    ] {
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.row_breaks.len(), 1026);
        if column {
            sheets[0].print.column_breaks = invalid;
        } else {
            sheets[0].print.row_breaks = invalid;
        }
        assert!(formats::save(&mut doc, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        doc = formats::open(&path).unwrap();
    }
}

#[test]
fn empty_document_typing_style_survives_docx_to_doc_and_back() {
    let temp = Temp::new();
    let source = temp.0.join("empty.docx");
    let legacy = temp.0.join("empty.doc");
    let returned = temp.0.join("empty-returned.docx");
    let mut document = Document::new(Kind::Document);
    let Content::Text(paragraphs) = &mut document.content else {
        unreachable!()
    };
    paragraphs[0].style.size = 18.;
    paragraphs[0].style.bold = true;
    paragraphs[0].style.color = [32, 64, 128];
    formats::save(&mut document, &source).unwrap();
    let original = std::fs::read(&source).unwrap();
    let mut document = formats::open(&source).unwrap();
    formats::save(&mut document, &legacy).unwrap();
    let mut document = formats::open(&legacy).unwrap();
    formats::save(&mut document, &returned).unwrap();
    assert_eq!(std::fs::read(source).unwrap(), original);

    for path in [legacy, returned] {
        let document = formats::open(&path).unwrap();
        let Content::Text(paragraphs) = &document.content else {
            unreachable!()
        };
        assert_eq!(paragraphs.len(), 1);
        assert!(paragraphs[0].text.is_empty());
        assert_eq!(paragraphs[0].style.size, 18.);
        assert!(paragraphs[0].style.bold);
        assert_eq!(paragraphs[0].style.color, [32, 64, 128]);
    }
}

#[test]
fn docx_custom_landscape_paper_and_margins_survive_multiple_saves() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Document);
    d.set_text("用紙寸法の検証");
    d.print.landscape = true;
    d.print.custom_paper = Some([400., 700.]);
    d.print.margins = Some(PageMargins {
        left: 20.,
        right: 30.,
        top: 40.,
        bottom: 50.,
        header: 10.,
        footer: 15.,
    });
    for i in 0..2 {
        let p = t.0.join(format!("custom-{i}.docx"));
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        assert_eq!(d.print.size(), (700., 400.));
        let m = d.print.page_margins();
        assert_eq!(
            [m.left, m.right, m.top, m.bottom, m.header, m.footer],
            [20., 30., 40., 50., 10., 15.]
        );
        let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
        assert_eq!((pages[0].width, pages[0].height), (700., 400.));
        let min_x = pages[0]
            .draws
            .iter()
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g.x)
                } else {
                    None
                }
            })
            .fold(f32::MAX, f32::min);
        assert!((min_x - 20.).abs() < 1.);
    }
}

#[test]
fn empty_footers_stay_empty_and_fields_align_with_page_margins() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let s = &mut sheets[0];
    s.print.range = "A1:C2".into();
    s.print.column_breaks = vec![1];
    s.print.fit_width = false;
    s.print.header = "&L左&&P&C&P / &N&R&A".into();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (i, page) in pages.iter().enumerate() {
        let glyphs = page
            .draws
            .iter()
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert!(glyphs.iter().all(|g| g.y < 50.));
        let text = glyphs
            .iter()
            .map(|g| g.unicode.as_str())
            .collect::<String>();
        assert_eq!(text, format!("左&P{} / 2Sheet1", i + 1));
        assert!((glyphs[0].x - 36.).abs() < 1.);
        assert!(glyphs.last().unwrap().x > page.width * 0.8);
    }
}

#[test]
fn impossible_margins_are_rejected_instead_of_silently_replaced() {
    let mut d = Document::new(Kind::Document);
    d.print.margin = 500.;
    assert!(layout::pages(&d, &mut TextEngine::default()).is_err());
}

#[test]
fn sheet_page_order_and_centering_match_saved_settings() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    let s = &mut ss[0];
    for (a, text) in [
        ("A1", "One"),
        ("B1", "Two"),
        ("A2", "Three"),
        ("B2", "Four"),
    ] {
        s.cells.insert(
            a.into(),
            Cell {
                input: text.into(),
                ..Default::default()
            },
        );
    }
    s.print.fit_width = false;
    s.print.row_breaks = vec![1];
    s.print.column_breaks = vec![1];
    s.print.grid = true;
    s.print.center_horizontal = true;
    s.print.center_vertical = true;
    for (over, expected) in [
        (false, ["One", "Three", "Two", "Four"]),
        (true, ["One", "Two", "Three", "Four"]),
    ] {
        let Content::Sheets(ss) = &mut d.content else {
            panic!()
        };
        ss[0].print.over_then_down = over;
        let p = t.0.join(format!("order-{over}.xlsx"));
        formats::save(&mut d, &p).unwrap();
        d = formats::open(&p).unwrap();
        let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 4);
        for (page, text) in pages.iter().zip(expected) {
            let drawn = page
                .draws
                .iter()
                .filter_map(|d| match d {
                    Draw::Glyph(g) => Some(g.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>();
            assert_eq!(drawn, text);
            assert!(page.draws.iter().any(|d| matches!(d, Draw::Line { x, y, .. } if (*x - (page.width - 64.) / 2.).abs() < 0.01 && (*y - (page.height - 20.) / 2.).abs() < 0.01)));
        }
    }
}

#[test]
fn imported_percent_scaling_is_not_mistaken_for_fit_mode() {
    let t = Temp::new();
    let p = t.0.join("percent.xlsx");
    formats::save(&mut book(), &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    root.child_mut("sheetPr")
        .unwrap()
        .child_mut("pageSetUpPr")
        .unwrap()
        .set("fitToPage", "0");
    root.child_mut("pageSetup").unwrap().set("fitToWidth", "1");
    pkg.put(part, &root);
    pkg.write(&p).unwrap();
    let d = formats::open(&p).unwrap();
    let Content::Sheets(ss) = d.content else {
        panic!()
    };
    assert!(!ss[0].print.fit_width);
}

#[test]
fn imported_fit_mode_without_page_setup_uses_one_page_on_both_axes() {
    let temp = Temp::new();
    let path = temp.0.join("fit-default.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 1).input = "先頭".into();
    sheets[0].ensure_cell(85, 15).input = "末尾".into();
    sheets[0].print.range = "A1:O85".into();
    let mut engine = TextEngine::default();
    assert!(layout::pages(&doc, &mut engine).unwrap().len() > 1);
    formats::save(&mut doc, &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    root.child_mut("sheetPr")
        .unwrap()
        .child_mut("pageSetUpPr")
        .unwrap()
        .set("fitToPage", " true ");
    root.remove("pageSetup");
    root.child_mut("printOptions").unwrap().attrs.clear();
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(layout::pages(&doc, &mut engine).unwrap().len(), 1);
    let legacy_path = temp.0.join("fit-default.xls");
    formats::save(&mut doc.clone(), &legacy_path).unwrap();
    let legacy = formats::open(&legacy_path).unwrap();
    let Content::Sheets(sheets) = &legacy.content else {
        panic!()
    };
    assert!(sheets[0].print.fit_width);
    assert_eq!(sheets[0].print.fit_pages, Some([1, 1]));
    assert_eq!(layout::pages(&legacy, &mut engine).unwrap().len(), 1);
    assert!(!sheets[0].print.grid);
    assert!(!sheets[0].print.headings);
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(part).unwrap();
    let setup = saved
        .child("sheetPr")
        .unwrap()
        .child("pageSetUpPr")
        .unwrap();
    assert_eq!(setup.attr("fitToPage"), Some(" true "));
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let printed: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(printed, "先頭末尾");
    let Content::Sheets(sheets) = doc.content else {
        panic!()
    };
    assert!(sheets[0].print.fit_width);
    assert_eq!(sheets[0].print.fit_pages, Some([1, 1]));
}

#[test]
fn xlsx_padded_print_setup_survives_xls_conversion() {
    let temp = Temp::new();
    let xlsx = temp.0.join("padded.xlsx");
    let xls = temp.0.join("padded.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.range = "A2:B3,D5:E6".into();
    sheets[0].print.repeat_rows = "1:1".into();
    sheets[0].print.repeat_columns = "A:A".into();
    formats::save(&mut doc, &xlsx).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut package = Package::read(&xlsx).unwrap();
    let mut root = package.get(part).unwrap();
    let setup = root.child_mut("pageSetup").unwrap();
    setup.set("orientation", " landscape ");
    setup.set("paperSize", " 09 ");
    setup.set("scale", " 0125 ");
    setup.set("horizontalDpi", " 000 ");
    setup.set("verticalDpi", " 0300 ");
    setup.set("pageOrder", " overThenDown ");
    setup.set("errors", " dash ");
    setup.set("cellComments", " none ");
    setup.set("paperWidth", "210");
    setup.set("paperHeight", "297");
    setup.set("paperUnits", "mm");
    let margins = root.child_mut("pageMargins").unwrap();
    margins.set("left", " 0.625 ");
    margins.set("top", " 1.125 ");
    margins.set("header", " 0.375 ");
    package.put(part, &root);
    let mut workbook = package.get("xl/workbook.xml").unwrap();
    for name in workbook.child_mut("definedNames").unwrap().elements_mut() {
        name.set("localSheetId", " 00 ");
    }
    package.put("xl/workbook.xml", &workbook);
    package.write(&xlsx).unwrap();
    let mut doc = formats::open(&xlsx).unwrap();
    formats::save(&mut doc, &xls).unwrap();
    let reopened = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        panic!()
    };
    assert!(sheets[0].print.landscape);
    let dimensions = sheets[0].print.custom_paper.unwrap();
    assert!((dimensions[0] - 595.2756).abs() < 0.01);
    assert!((dimensions[1] - 841.8898).abs() < 0.01);
    assert_eq!(sheets[0].print.scale, 1.25);
    assert_eq!(sheets[0].print.print_dpi, [None, Some(300)]);
    assert!(sheets[0].print.over_then_down);
    assert_eq!(sheets[0].print.errors, PrintErrors::Dash);
    assert_eq!(sheets[0].print.print_notes, PrintNotes::None);
    let margins = sheets[0].print.page_margins();
    assert_eq!([margins.left, margins.top, margins.header], [45., 81., 27.]);
    assert_eq!(sheets[0].print.range, "A2:B3,D5:E6");
    assert_eq!(sheets[0].print.repeat_rows, "1:1");
    assert_eq!(sheets[0].print.repeat_columns, "A:A");
}

#[test]
fn xls_conversion_keeps_its_loss_check_for_explicit_page_setup() {
    let temp = Temp::new();
    let source = temp.0.join("explicit-page-setup.xlsx");
    let destination = temp.0.join("destination.xls");
    formats::save(&mut book(), &source).unwrap();
    formats::save(&mut book(), &destination).unwrap();
    let original = std::fs::read(&destination).unwrap();
    let mut package = Package::read(&source).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    root.child_mut("pageSetup")
        .unwrap()
        .set("test-unknown", "keep");
    package.put(part, &root);
    package.write(&source).unwrap();

    let mut doc = formats::open(&source).unwrap();
    let error = formats::save(&mut doc, &destination).unwrap_err();
    assert!(error.contains("未知要素"), "{error}");
    assert_eq!(std::fs::read(&destination).unwrap(), original);
    root.child_mut("pageSetup")
        .unwrap()
        .remove_attribute("test-unknown");
    root.push(Element::new("ext:pageSetup").with("xmlns:ext", "urn:wxele:test"));
    package.put(part, &root);
    package.write(&source).unwrap();
    let mut doc = formats::open(&source).unwrap();
    let error = formats::save(&mut doc, &destination).unwrap_err();
    assert!(error.contains("未知要素"), "{error}");
    assert_eq!(std::fs::read(&destination).unwrap(), original);
}

#[test]
fn xls_conversion_keeps_partially_specified_print_options() {
    let temp = Temp::new();
    let source = temp.0.join("partial-options.xlsx");
    let destination = temp.0.join("partial-options.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.range = "A1:B4".into();
    sheets[0].print.repeat_rows = "1:1".into();
    sheets[0].print.row_breaks = vec![2];
    formats::save(&mut doc, &source).unwrap();
    let mut package = Package::read(&source).unwrap();
    let mut workbook = package.get("xl/workbook.xml").unwrap();
    let names = workbook.child_mut("definedNames").unwrap();
    names.children.reverse();
    for name in names.elements_mut() {
        let lower = name.attr("name").unwrap().to_ascii_lowercase();
        name.set("name", &lower);
        if lower == "_xlnm.print_area" {
            name.children = vec![formats::Node::Text("sheet1!$a$1:$b$4".into())];
        } else if lower == "_xlnm.print_titles" {
            name.children = vec![formats::Node::Text("sheet1!$a$1:$xfd$1".into())];
        }
    }
    package.put("xl/workbook.xml", &workbook);
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let options = root.child_mut("printOptions").unwrap();
    options.attrs.clear();
    options.set("headings", "true");
    options.set("horizontalCentered", "true");
    options.set("verticalCentered", "false");
    options.set("gridLines", "true");
    let setup = root.child_mut("pageSetup").unwrap();
    setup.attrs.clear();
    setup.set("orientation", "landscape");
    setup.set("blackAndWhite", "true");
    setup.set("scale", "085");
    setup.set("cellComments", "none");
    setup.set("copies", "002");
    setup.set("horizontalDpi", "0300");
    setup.set("verticalDpi", "0600");
    setup.set("useFirstPageNumber", "true");
    setup.set("firstPageNumber", "007");
    root.remove("sheetPr");
    let margins = root.child_mut("pageMargins").unwrap();
    margins.attrs.clear();
    margins.set("left", "0.500");
    let header = root.child_mut("headerFooter").unwrap();
    header.attrs.clear();
    header.remove("oddFooter");
    header.child_mut("oddHeader").unwrap().children = vec![formats::Node::Text("&C帳票".into())];
    package.put(part, &root);
    package.write(&source).unwrap();
    let mut doc = formats::open(&source).unwrap();
    formats::save(&mut doc, &destination).unwrap();
    let doc = formats::open(&destination).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].print.headings);
    assert!(sheets[0].print.center_horizontal);
    assert!(!sheets[0].print.center_vertical);
    assert!(sheets[0].print.grid);
    assert!(sheets[0].print.landscape);
    assert!(sheets[0].print.black_and_white);
    assert!(!sheets[0].print.fit_width);
    assert!((sheets[0].print.scale - 0.85).abs() < 0.0001);
    assert_eq!(sheets[0].print.print_notes, PrintNotes::None);
    assert_eq!(sheets[0].print.copies, 2);
    assert_eq!(sheets[0].print.print_dpi, [Some(300), Some(600)]);
    assert_eq!(sheets[0].print.first_page_number, Some(7));
    assert_eq!(sheets[0].print.range, "A1:B4");
    assert_eq!(sheets[0].print.repeat_rows, "1:1");
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for page in pages {
        let text: String = page
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains("日本語"), "{text}");
    }
    let setup = root.child_mut("pageSetup").unwrap();
    setup.set("useFirstPageNumber", "false");
    setup.set("orientation", "default");
    setup.set("paperSize", "0");
    package.put(part, &root);
    package.write(&source).unwrap();
    let mut automatic = formats::open(&source).unwrap();
    let resaved = source.with_file_name("automatic-resaved.xlsx");
    formats::save(&mut automatic.clone(), &resaved).unwrap();
    let saved_sheet = Package::read(&resaved).unwrap().get(part).unwrap();
    assert_eq!(
        saved_sheet.child("pageSetup").unwrap().attr("orientation"),
        Some("default")
    );
    let mut omitted_sheet = root.clone();
    omitted_sheet
        .child_mut("pageSetup")
        .unwrap()
        .remove_attribute("orientation");
    let mut omitted_package = package.clone();
    omitted_package.put(part, &omitted_sheet);
    let omitted = source.with_file_name("orientation-omitted.xlsx");
    omitted_package.write(&omitted).unwrap();
    let mut omitted_doc = formats::open(&omitted).unwrap();
    formats::save(&mut omitted_doc, &omitted).unwrap();
    let saved = Package::read(&omitted).unwrap().get(part).unwrap();
    assert_eq!(saved.child("pageSetup").unwrap().attr("orientation"), None);
    let Content::Sheets(sheets) = &mut omitted_doc.content else {
        unreachable!()
    };
    sheets[0].print.landscape = true;
    formats::save(&mut omitted_doc, &omitted).unwrap();
    let saved = Package::read(&omitted).unwrap().get(part).unwrap();
    assert_eq!(
        saved.child("pageSetup").unwrap().attr("orientation"),
        Some("landscape")
    );
    assert_eq!(
        saved_sheet.child("pageSetup").unwrap().attr("paperSize"),
        Some("0")
    );
    let mut explicit = formats::open(&resaved).unwrap();
    let Content::Sheets(sheets) = &mut explicit.content else {
        panic!()
    };
    assert!(sheets[0].print.automatic_paper);
    sheets[0].print.automatic_paper = false;
    formats::save(&mut explicit, &resaved).unwrap();
    let saved_sheet = Package::read(&resaved).unwrap().get(part).unwrap();
    assert_eq!(
        saved_sheet.child("pageSetup").unwrap().attr("paperSize"),
        Some("1")
    );
    let mut back_to_auto = formats::open(&resaved).unwrap();
    let Content::Sheets(sheets) = &mut back_to_auto.content else {
        panic!()
    };
    sheets[0].print.automatic_paper = true;
    formats::save(&mut back_to_auto, &resaved).unwrap();
    let reopened = formats::open(&resaved).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert!(sheets[0].print.automatic_paper);
    formats::save(&mut automatic, &destination).unwrap();
    let Content::Sheets(sheets) = &automatic.content else {
        panic!()
    };
    assert!(!sheets[0].print.automatic_paper);
    let automatic = formats::open(&destination).unwrap();
    let Content::Sheets(sheets) = automatic.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.first_page_number, None);
    assert!(!sheets[0].print.landscape);
    assert_eq!(sheets[0].print.paper, "Letter");
    assert_eq!(sheets[0].print.page_margins().left, 36.);
    assert_eq!(sheets[0].print.header, "&C帳票");
    assert!(sheets[0].print.footer.is_empty());
    assert!(sheets[0].print.header_scale_with_doc && sheets[0].print.header_align_with_margins);
}

#[test]
fn saving_print_settings_keeps_first_and_even_header_parts() {
    let t = Temp::new();
    let p = t.0.join("headers.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.range = "A1:B1".into();
    sheets[0].print.fit_width = false;
    sheets[0].print.column_breaks = vec![1];
    sheets[0].print.header = "ODD".into();
    sheets[0].print.footer = "OLD".into();
    formats::save(&mut doc, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    let hf = root.child_mut("headerFooter").unwrap();
    hf.set("differentOddEven", "true");
    hf.push(Element::value("evenHeader", "").with("xml:space", "preserve"));
    hf.push(Element::value("firstFooter", "先頭ページ"));
    pkg.put(part, &root);
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    let Content::Sheets(sheets) = &mut d.content else {
        panic!()
    };
    sheets[0].print.footer = "NEW".into();
    let p2 = t.0.join("kept.xlsx");
    formats::save(&mut d, &p2).unwrap();
    let root = Package::read(&p2).unwrap().get(part).unwrap();
    let hf = root.child("headerFooter").unwrap();
    assert_eq!(hf.attr("differentOddEven"), Some("true"));
    assert_eq!(hf.child("evenHeader").unwrap().text(), "");
    assert_eq!(
        hf.child("evenHeader").unwrap().attr("xml:space"),
        Some("preserve")
    );
    assert!(hf.child("evenFooter").is_none());
    assert_eq!(hf.child("firstFooter").unwrap().text(), "先頭ページ");
    let reopened = formats::open(&p2).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let text = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(pages.len(), 2);
    assert_eq!(text(&pages[0]), "ODDNEW");
    assert_eq!(text(&pages[1]), "");
}

#[test]
fn first_even_and_odd_headers_render_after_roundtrip_and_restart_per_sheet() {
    let t = Temp::new();
    let p = t.0.join("variants.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut d.content else {
        panic!()
    };
    ss[0].print.range = "A1:C1".into();
    ss[0].print.fit_width = false;
    ss[0].print.column_breaks = vec![1, 2];
    ss[0].print.header = "ODD&P".into();
    ss[0].print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        different_odd_even: true,
        first_header: "FIRST".into(),
        even_header: "EVEN&P".into(),
        ..Default::default()
    });
    let mut second = ss[0].clone();
    second.name = "次のシート".into();
    second.print.range = "A1:A1".into();
    second.print.column_breaks.clear();
    ss.push(second);
    formats::save(&mut d, &p).unwrap();
    let d = formats::open(&p).unwrap();
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 4);
    for (p, expected) in pages.iter().zip(["FIRST", "EVEN2", "ODD3", "FIRST"]) {
        let actual = p
            .draws
            .iter()
            .filter_map(|d| match d {
                Draw::Glyph(g) => Some(g.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert_eq!(actual, expected);
    }
    let root = Package::read(&p)
        .unwrap()
        .get("xl/worksheets/wxele-sheet1.xml")
        .unwrap();
    assert_eq!(
        root.child("headerFooter")
            .unwrap()
            .elements()
            .map(|e| e.local())
            .collect::<Vec<_>>(),
        [
            "oddHeader",
            "oddFooter",
            "evenHeader",
            "evenFooter",
            "firstHeader",
            "firstFooter"
        ]
    );
}

#[test]
fn shared_formulas_expand_recalculate_and_survive_master_deletion() {
    use calamine::Reader;
    let t = Temp::new();
    let source = t.0.join("shared.xlsx");
    formats::save(&mut book(), &source).unwrap();
    let mut pkg = Package::read(&source).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    let data = root.child_mut("sheetData").unwrap();
    data.children.clear();
    // Deliberately put the follower before its master in XML order.
    for (r, value, formula) in [(3, "8", ""), (2, "12", "A2+$A$1+A$1+$A2")] {
        let mut row = Element::new("row").with("r", &r.to_string());
        let mut a = Element::new("c").with("r", &format!("A{r}"));
        a.push(Element::value("v", value));
        row.push(a);
        let mut b = Element::new("c").with("r", &format!("B{r}"));
        let mut f = Element::value("f", formula)
            .with("t", "shared")
            .with("si", "7");
        if r == 2 {
            f.set("ref", "B2:B3");
        }
        b.push(f);
        b.push(Element::value("v", "999"));
        row.push(b);
        data.push(row);
    }
    let mut row = Element::new("row").with("r", "1");
    let mut a = Element::new("c").with("r", "A1");
    a.push(Element::value("v", "10"));
    row.push(a);
    data.push(row);
    pkg.put(part, &root);
    pkg.write(&source).unwrap();
    let mut doc = formats::open(&source).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cells["B3"].input, "=A3+$A$1+A$1+$A3");
    assert_eq!(sheets[0].cells["B3"].value, "36");
    sheets[0].cells.remove("B2");
    sheets[0].cells.get_mut("A3").unwrap().input = "20".into();
    doc.recalculate();
    let output = t.0.join("edited.xlsx");
    formats::save(&mut doc, &output).unwrap();
    let mut independent = calamine::open_workbook_auto(&output).unwrap();
    assert_eq!(
        independent
            .worksheet_formula("Sheet1")
            .unwrap()
            .get_value((2, 1))
            .unwrap(),
        "A3+$A$1+A$1+$A3"
    );
    assert_eq!(
        independent
            .worksheet_range("Sheet1")
            .unwrap()
            .get_value((2, 1))
            .unwrap()
            .to_string(),
        "60"
    );
}
struct Temp(PathBuf);
#[test]
fn fit_uses_integer_percent_and_enforces_ten_percent_minimum() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([300., 200.]);
    s.print.margin = 20.;
    s.print.range = "A1:T40".into();
    s.print.fit_width = true;
    s.print.fit_pages = Some([3, 2]);
    s.default_column_width = 100.;
    s.cells.insert(
        "A1".into(),
        Cell {
            input: "scale".into(),
            style: Style {
                size: 10.,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 6);
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if (g.size-3.7).abs()<0.0001))
    );
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.range = "A1:Z1".into();
    ss[0].print.fit_pages = Some([1, 0]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if (g.size-1.).abs()<0.0001))
    );
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.range = "A1:AA1".into();
    assert!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap_err()
            .contains("最小倍率10%")
    );
}

#[test]
fn independent_print_areas_keep_their_own_fit_zoom_after_save() {
    let t = Temp::new();
    let path = t.0.join("area-zoom.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([300., 200.]);
    s.print.margin = 20.;
    s.print.range = "A1:B2,D1:W40".into();
    s.print.fit_width = true;
    s.print.fit_pages = Some([1, 1]);
    s.default_column_width = 100.;
    for (addr, label, color) in [("A1", "small", [200, 0, 0]), ("D1", "large", [0, 0, 200])] {
        s.cells.insert(
            addr.into(),
            Cell {
                input: label.into(),
                style: Style {
                    size: 10.,
                    color,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    doc.recalculate();
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        assert!(pages[0].draws.iter().any(
            |d| matches!(d,Draw::Glyph(g) if g.color==[200,0,0] && (g.size-10.).abs()<0.0001)
        ));
        assert!(pages[1].draws.iter().any(
            |d| matches!(d,Draw::Glyph(g) if g.color==[0,0,200] && (g.size-1.3).abs()<0.0001)
        ));
    }
}

#[test]
fn width_only_fit_reduces_zoom_only_when_it_removes_a_trailing_page() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([300., 200.]);
    s.print.margin = 20.;
    s.print.range = "A1:B9".into();
    s.print.fit_width = true;
    s.print.fit_pages = Some([1, 0]);
    s.default_column_width = 100.;
    s.default_row_height = 18.;
    s.cells.insert(
        "A1".into(),
        Cell {
            input: "scale".into(),
            style: Style {
                size: 10.,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if (g.size-9.8).abs()<0.0001))
    );
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].heights.insert(9, 17.);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d, Draw::Glyph(g) if (g.size - 9.9).abs() < 0.0001))
    );
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].heights.remove(&9);
    ss[0].print.range = "A1:B10".into();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if (g.size-10.).abs()<0.0001))
    );
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.range = "A1:B9".into();
    ss[0].print.fit_pages = Some([1, 2]);
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn headings_leave_positive_body_space_when_all_columns_are_hidden() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([52., 100.]);
    s.print.margin = 20.;
    s.print.range = "A1:A1".into();
    s.print.fit_width = true;
    s.print.fit_pages = Some([1, 0]);
    s.print.headings = true;
    s.hidden_columns.insert(1);
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn fit_mode_without_setup_uses_default_limits_and_width_alone_does_not_enable_it() {
    let t = Temp::new();
    let path = t.0.join("default-fit.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut pkg = Package::read(&path).unwrap();
    let mut root = pkg.get(part).unwrap();
    root.remove("pageSetup");
    root.child_mut("sheetPr")
        .unwrap()
        .child_mut("pageSetUpPr")
        .unwrap()
        .set("fitToPage", "true");
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &doc.content else {
        panic!()
    };
    assert!(ss[0].print.fit_width);
    assert_eq!(ss[0].print.fit_pages, Some([1, 1]));
    let mut pkg = Package::read(&path).unwrap();
    let mut root = pkg.get(part).unwrap();
    root.child_mut("sheetPr")
        .unwrap()
        .child_mut("pageSetUpPr")
        .unwrap()
        .set("fitToPage", "false");
    root.push(
        Element::new("pageSetup")
            .with("fitToWidth", "2")
            .with("fitToHeight", "1"),
    );
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &doc.content else {
        panic!()
    };
    assert!(!ss[0].print.fit_width);
    assert_eq!(ss[0].print.fit_pages, Some([2, 1]));
    let mut legacy = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut legacy.content else {
        panic!()
    };
    ss[0].print.fit_width = false;
    let path = t.0.join("inactive-default.xlsx");
    formats::save(&mut legacy, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &reopened.content else {
        panic!()
    };
    assert!(!ss[0].print.fit_width);
    assert_eq!(ss[0].print.fit_pages, Some([1, 0]));
}
#[test]
fn fit_page_limits_roundtrip_override_percent_and_ignore_but_preserve_breaks() {
    let t = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([300., 200.]);
    s.print.margin = 20.;
    s.print.range = "A1:T40".into();
    s.print.fit_width = true;
    s.print.scale = 0.1;
    s.print.row_breaks = vec![1];
    s.print.column_breaks = vec![1];
    s.default_column_width = 100.;
    s.default_row_height = 20.;
    for (limits, expected) in [
        ([1, 0], 1),
        ([2, 1], 2),
        ([2, 2], 4),
        ([3, 2], 6),
        ([0, 1], 2),
        ([0, 2], 8),
        ([0, 0], 50),
    ] {
        let Content::Sheets(ss) = &mut doc.content else {
            panic!()
        };
        ss[0].print.fit_pages = Some(limits);
        let path = t.0.join(format!("fit-{}-{}.xlsx", limits[0], limits[1]));
        for _ in 0..2 {
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            assert_eq!(
                layout::pages(&doc, &mut TextEngine::default())
                    .unwrap()
                    .len(),
                expected,
                "{limits:?}"
            );
            let Content::Sheets(ss) = &doc.content else {
                panic!()
            };
            assert!(ss[0].print.fit_width);
            assert_eq!(ss[0].print.fit_pages, Some(limits));
            assert_eq!(ss[0].print.row_breaks, [1]);
            assert_eq!(ss[0].print.column_breaks, [1]);
            let root = Package::read(&path)
                .unwrap()
                .get("xl/worksheets/wxele-sheet1.xml")
                .unwrap();
            let setup = root.child("pageSetup").unwrap();
            assert_eq!(
                setup.attr("fitToWidth"),
                Some(limits[0].to_string().as_str())
            );
            assert_eq!(
                setup.attr("fitToHeight"),
                Some(limits[1].to_string().as_str())
            );
        }
    }
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.fit_width = false;
    ss[0].print.scale = 1.;
    ss[0].print.fit_pages = Some([2, 1]);
    let path = t.0.join("percent-mode.xlsx");
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        66
    );
    let mut recovered: Document =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    recovered.recalculate();
    let Content::Sheets(ss) = &mut recovered.content else {
        panic!()
    };
    ss[0].print.fit_width = true;
    let path = t.0.join("fit-recovered.xlsx");
    formats::save(&mut recovered, &path).unwrap();
    assert_eq!(
        layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn fit_limits_include_titles_headings_and_reject_unattainable_targets() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([300., 200.]);
    s.print.margin = 20.;
    s.print.range = "C5:J54".into();
    s.print.fit_width = true;
    s.print.fit_pages = Some([2, 1]);
    s.print.headings = true;
    s.print.repeat_columns = "A:A".into();
    s.print.repeat_rows = "1:1".into();
    s.default_column_width = 200.;
    s.default_row_height = 20.;
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for p in pages {
        for draw in p.draws {
            if let Draw::Line { x, y, x2, y2, .. } = draw {
                assert!(x >= 19.99 && y >= 19.99 && x2 <= 280.02 && y2 <= 180.02);
            }
        }
    }
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].default_column_width = 1000.;
    ss[0].print.range = "A1:T1".into();
    ss[0].print.fit_pages = Some([1, 0]);
    assert!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap_err()
            .contains("最小倍率10%")
    );
}

#[test]
fn fit_height_uses_the_same_float_accumulation_as_actual_pagination() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([300., 14400.]);
    s.print.margin = 0.;
    s.print.range = "A101:A20100".into();
    s.print.fit_width = true;
    s.print.fit_pages = Some([0, 1]);
    s.print.repeat_rows = "1:100".into();
    s.default_row_height = 6.15;
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn long_print_title_ranges_survive_xls_and_xlsx_and_are_rendered() {
    let t = Temp::new();
    for extension in ["xls", "xlsx"] {
        let file = t.0.join(format!("long-print-titles.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        sheet.print.range = "DB111:DB111".into();
        sheet.print.repeat_rows = "1:110".into();
        sheet.print.repeat_columns = "A:DA".into();
        sheet.print.fit_width = true;
        sheet.print.fit_pages = Some([1, 1]);
        sheet.default_row_height = 12.;
        sheet.default_column_width = 15.;
        for (address, input) in [("A1", "見"), ("DA110", "出"), ("DB111", "本")] {
            sheet.cells.insert(
                address.into(),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
        formats::save(&mut doc, &file).unwrap();
        let doc = formats::open(&file).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.repeat_rows, "1:110");
        assert_eq!(sheets[0].print.repeat_columns, "A:DA");
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        for text in ["見", "出", "本"] {
            assert!(
                pages[0]
                    .draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == text))
            );
        }
    }
}

#[test]
fn common_papers_keep_ooxml_ids_and_page_dimensions() {
    let t = Temp::new();
    for (name, id, expected) in [
        ("A5", "11", [419.52756, 595.2756]),
        ("Legal", "5", [612., 1008.]),
        ("Tabloid", "3", [792., 1224.]),
        ("Ledger", "4", [1224., 792.]),
        ("Executive", "7", [522., 756.]),
        ("Statement", "6", [396., 612.]),
        ("A2", "66", [1190.5511, 1683.7795]),
        ("B5 (JIS)", "13", [515.9055, 728.5039]),
        ("B4 (JIS)", "12", [728.5039, 1031.811]),
        ("B4 (ISO)", "42", [708.6614, 1000.6299]),
        ("長形3号 (回転)", "86", [666.1417, 340.1575]),
        ("PRC 封筒 #10 (回転)", "118", [1298.2677, 918.4252]),
        ("12 × 11 in", "90", [864., 792.]),
        ("A6", "70", [297.6378, 419.52756]),
        ("はがき", "43", [283.46457, 419.52756]),
        ("往復はがき (回転)", "82", [419.52756, 566.92914]),
        ("封筒 DL", "27", [311.811, 623.622]),
        ("OOXML:20", "20", [297., 684.]),
    ] {
        let path = t.0.join(format!("paper-{id}.xlsx"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(ss) = &mut doc.content else {
            panic!()
        };
        ss[0].print.paper = name.into();
        for _ in 0..2 {
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let page = &layout::pages(&doc, &mut TextEngine::default()).unwrap()[0];
            assert!(
                (page.width - expected[0]).abs() < 0.02 && (page.height - expected[1]).abs() < 0.02,
                "{name}"
            );
            let root = Package::read(&path)
                .unwrap()
                .get("xl/worksheets/wxele-sheet1.xml")
                .unwrap();
            assert_eq!(root.child("pageSetup").unwrap().attr("paperSize"), Some(id));
        }
    }
}

#[test]
fn xls_rotated_envelope_keeps_paper_id_and_landscape_orientation() {
    let t = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.paper = "PRC 封筒 #10 (回転)".into();
    sheets[0].print.landscape = true;
    let path = t.0.join("envelope.xls");
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&reopened, &mut engine).unwrap();
    assert!((pages[0].width - 918.4252).abs() < 0.02);
    assert!((pages[0].height - 1298.2677).abs() < 0.02);
    wxele::pdf::export(&pages, &mut engine, &path.with_extension("pdf")).unwrap();
    let xlsx = path.with_extension("xlsx");
    formats::save(&mut reopened, &xlsx).unwrap();
    let root = Package::read(&xlsx)
        .unwrap()
        .get("xl/worksheets/wxele-sheet1.xml")
        .unwrap();
    let setup = root.child("pageSetup").unwrap();
    assert_eq!(setup.attr("paperSize"), Some("118"));
    assert_eq!(setup.attr("orientation"), Some("landscape"));
}

#[test]
fn xlsx_print_setup_respects_schema_defaults_over_linked_printer() {
    let temp = Temp::new();
    let path = temp.0.join("printer-defaults.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let printer_part = "xl/printerSettings/defaults.bin";
    let mut root = package.get(part).unwrap();
    root.set(
        "xmlns:r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    let setup = root.child_mut("pageSetup").unwrap();
    setup.set("r:id", "rIdPrinter");
    for name in [
        "paperSize",
        "copies",
        "horizontalDpi",
        "verticalDpi",
        "orientation",
    ] {
        setup.remove_attribute(name);
    }
    setup.set("verticalDpi", "300");
    let mut rels = Element::new("Relationships").with(
        "xmlns",
        "http://schemas.openxmlformats.org/package/2006/relationships",
    );
    rels.push(Element::new("Relationship")
        .with("Id", "rIdPrinter")
        .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings")
        .with("Target", "../printerSettings/defaults.bin"));
    rels.push(
        Element::new("ext:Relationship")
            .with("xmlns:ext", "urn:printer-metadata")
            .with("Id", "rIdPrinter")
            .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings")
            .with("Target", "../printerSettings/extension.bin"),
    );
    package.put("xl/worksheets/_rels/wxele-sheet1.xml.rels", &rels);
    let mut device = vec![0; 220];
    for (offset, value) in [
        (64, 0x0401u16),
        (68, 220),
        (72, 0x3703),
        (76, 2),
        (78, 9),
        (86, 4),
        (88, 2),
        (90, 1200),
        (94, 3),
        (96, 1200),
    ] {
        device[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    package.parts.insert(printer_part.into(), device.clone());
    package.put(part, &root);
    package.write(&path).unwrap();
    let linked = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &linked.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.paper, "A4");
    assert!(sheets[0].print.landscape);
    assert_eq!(sheets[0].print.copies, 4);
    assert_eq!(sheets[0].print.print_dpi, [Some(1200), Some(300)]);
    assert_eq!(sheets[0].print.paper_source, Some(2));
    assert_eq!(
        sheets[0].print.duplex,
        Some(wxele::model::PrintDuplex::ShortEdge)
    );
    let xls = temp.0.join("portable-printer.xls");
    let mut portable = Document::new(Kind::Spreadsheet);
    let Content::Sheets(portable_sheets) = &mut portable.content else {
        unreachable!()
    };
    portable_sheets[0].print = sheets[0].print.clone();
    formats::save(&mut portable, &xls).unwrap();
    let mut legacy = formats::open(&xls).unwrap();
    let roundtrip = temp.0.join("printer-roundtrip.xlsx");
    formats::save(&mut legacy, &roundtrip).unwrap();
    for saved in [&path, &xls, &roundtrip] {
        let reopened = formats::open(saved).unwrap();
        let pages = layout::print_pages_for(
            &reopened,
            &mut TextEngine::default(),
            layout::PrintScope::Workbook,
        )
        .unwrap();
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, layout::Draw::PrintPaperSource(2)))
        );
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            layout::Draw::PrintDuplex(wxele::model::PrintDuplex::ShortEdge)
        )));
    }

    root.child_mut("pageSetup")
        .unwrap()
        .set("usePrinterDefaults", "false");
    package.put(part, &root);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let print = &mut sheets[0].print;
    assert_eq!(print.paper, "Letter");
    assert!(!print.landscape);
    assert_eq!(print.copies, 1);
    assert_eq!(print.paper_source, None);
    assert_eq!(print.duplex, None);
    assert_eq!(print.print_dpi, [Some(600), Some(300)]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages[0].width < pages[0].height);
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, layout::Draw::PrintResolution([Some(600), Some(300)])))
    );
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.print_dpi[0] = None;
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap();
    assert_eq!(saved.parts[printer_part], device);
    let root = saved.get(part).unwrap();
    let setup = root.child("pageSetup").unwrap();
    assert_eq!(setup.attr("usePrinterDefaults"), Some("false"));
    assert_eq!(setup.attr("orientation"), None);
    assert_eq!(setup.attr("horizontalDpi"), Some("0"));
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.print_dpi, [None, Some(300)]);
    assert!(!sheets[0].print.landscape);
    let mut doc = reopened;
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.paper = "A4".into();
    sheets[0].print.automatic_paper = true;
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(part).unwrap();
    assert_eq!(
        saved.child("pageSetup").unwrap().attr("paperSize"),
        Some("0")
    );
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].print.automatic_paper);
    assert_eq!(sheets[0].print.paper, "A4");
    let mut converted = reopened;
    let target = temp.0.join("printer-defaults.xls");
    assert!(formats::save(&mut converted, &target).is_err());
    assert!(!target.exists());
}

#[test]
fn xlsx_custom_stock_uses_only_linked_printer_dimensions_as_fallback() {
    let t = Temp::new();
    let path = t.0.join("printer-stock.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let source = Package::read(&path).unwrap();
    let sheet_part = "xl/worksheets/wxele-sheet1.xml";
    let rels_part = "xl/worksheets/_rels/wxele-sheet1.xml.rels";
    let printer_part = "xl/printerSettings/printerSettings1.bin";
    let mut device = vec![0; 224];
    for (offset, value) in [
        (64, 0x0401u16),
        (68, 220),
        (70, 4),
        (72, 0x250d),
        (76, 2),
        (80, 3100),
        (82, 1900),
        (86, 4),
        (90, 600),
        (96, 1200),
    ] {
        device[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    device[220..].copy_from_slice(&[17, 28, 39, 50]);
    let custom = [1900. * 72. / 254., 3100. * 72. / 254.];
    let partial = [custom[0], 841.89];
    for (paper, mode, orientation, explicit, named_stock, expected, landscape) in [
        (
            Some("256"),
            "Internal",
            None,
            false,
            false,
            Some(custom),
            true,
        ),
        (
            None,
            "Internal",
            Some("default"),
            false,
            false,
            Some(custom),
            true,
        ),
        (
            Some("256"),
            "Internal",
            Some("portrait"),
            false,
            false,
            Some(custom),
            false,
        ),
        (
            Some("9"),
            "Internal",
            Some("portrait"),
            false,
            false,
            None,
            false,
        ),
        (Some("256"), "External", None, false, false, None, false),
        (
            Some("256"),
            "Internal",
            Some("landscape"),
            true,
            false,
            Some([400., 600.]),
            true,
        ),
        (None, "Internal", None, false, true, None, true),
        (Some(" 000 "), "Internal", None, false, true, None, true),
        (
            Some("0"),
            "Internal",
            None,
            false,
            false,
            Some(partial),
            true,
        ),
        (Some("0"), "Internal", None, false, false, None, true),
    ] {
        let mut pkg = source.clone();
        let mut root = pkg.get(sheet_part).unwrap();
        root.set(
            "xmlns:printer",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        );
        let setup = root.child_mut("pageSetup").unwrap();
        setup.remove_attribute("paperSize");
        setup.remove_attribute("orientation");
        if let Some(orientation) = orientation {
            setup.set("orientation", orientation);
        }
        if let Some(paper) = paper {
            setup.set("paperSize", paper);
        }
        setup.set("printer:id", "rId17");
        if explicit {
            setup.set("paperWidth", "400pt");
            setup.set("paperHeight", "600pt");
            setup.set("horizontalDpi", "300");
            setup.set("copies", "2");
        } else if expected == Some(partial) {
            setup.set("horizontalDpi", "-300");
            setup.set("orientation", "landscape");
            setup.set("copies", "0");
        }
        let mut rels = Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        );
        rels.push(Element::new("Relationship")
            .with("Id", "rId17")
            .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings")
            .with("Target", "../printerSettings/printerSettings1.bin")
            .with("TargetMode", mode));
        pkg.put(rels_part, &rels);
        pkg.put(sheet_part, &root);
        let mut printer = device.clone();
        if expected == Some(partial) {
            // A4 with a custom width. The length word must be ignored.
            printer[72..74].copy_from_slice(&0x250bu16.to_le_bytes());
            printer[78..80].copy_from_slice(&9u16.to_le_bytes());
        }
        if named_stock {
            printer[72..74].copy_from_slice(&0x2403u16.to_le_bytes());
            printer[78..80].copy_from_slice(&5u16.to_le_bytes());
            printer[90..92].copy_from_slice(&(-1i16).to_le_bytes());
        }
        let automatic_without_stock = paper == Some("0") && expected.is_none();
        if automatic_without_stock {
            printer[72..74].copy_from_slice(&0x2501u16.to_le_bytes());
        }
        pkg.parts.insert(printer_part.into(), printer.clone());
        if explicit && mode != "External" {
            let mut default_package = pkg.clone();
            let mut default_sheet = default_package.get(sheet_part).unwrap();
            default_sheet
                .child_mut("pageSetup")
                .unwrap()
                .set("horizontalDpi", "0");
            default_package.put(sheet_part, &default_sheet);
            let default_path = t.0.join("explicit-default-dpi.xlsx");
            default_package.write(&default_path).unwrap();
            let mut default_doc = formats::open(&default_path).unwrap();
            formats::save(&mut default_doc, &default_path).unwrap();
            let reopened = formats::open(&default_path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.print_dpi, [None, Some(1200)]);
            let saved = reopened.package.as_ref().unwrap();
            let sheet = saved.get(sheet_part).unwrap();
            assert_eq!(
                sheet.child("pageSetup").unwrap().attr("horizontalDpi"),
                Some("0")
            );
            assert_eq!(saved.parts[printer_part], printer);
            assert!(
                !saved
                    .parts
                    .contains_key("xl/printerSettings/wxele-printer-1.bin")
            );
        }
        pkg.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.custom_paper, expected);
        assert_eq!(sheets[0].print.landscape, landscape);
        if expected.is_some() && !explicit {
            assert_eq!(
                sheets[0].print.automatic_paper,
                paper.is_none_or(|value| value.trim().parse::<u32>() == Ok(0))
            );
        }
        if automatic_without_stock {
            assert_eq!(sheets[0].print.paper, "Letter");
            assert!(sheets[0].print.automatic_paper);
            formats::save(&mut doc.clone(), &path).unwrap();
            let saved = Package::read(&path).unwrap();
            assert_eq!(saved.parts[printer_part], printer);
            let sheet = saved.get(sheet_part).unwrap();
            assert_eq!(
                sheet.child("pageSetup").unwrap().attr("paperSize"),
                Some("0")
            );
        }
        let resolution = match (mode, explicit, named_stock) {
            ("External", _, _) => [None; 2],
            (_, true, _) => [Some(300), Some(1200)],
            (_, _, true) => [None, Some(1200)],
            _ => [Some(600), Some(1200)],
        };
        assert_eq!(sheets[0].print.print_dpi, resolution);
        if expected == Some(partial) {
            assert!(
                doc.warnings
                    .iter()
                    .any(|warning| warning.contains("horizontalDpi"))
            );
            assert!(
                doc.warnings
                    .iter()
                    .any(|warning| warning.contains("不正な印刷部数"))
            );
        }
        assert_eq!(
            sheets[0].print.copies,
            match (mode, explicit, named_stock) {
                ("External", _, _) | (_, _, true) => 1,
                (_, true, _) => 2,
                _ => 4,
            }
        );
        if named_stock {
            assert_eq!(sheets[0].print.paper, "Legal");
            assert!(sheets[0].print.automatic_paper);
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!([pages[0].width, pages[0].height], [1008., 612.]);
            formats::save(&mut doc, &path).unwrap();
            let saved = Package::read(&path).unwrap();
            let sheet_xml = saved.get(sheet_part).unwrap();
            let setup = sheet_xml.child("pageSetup").unwrap();
            assert_eq!(setup.attr("paperSize"), paper);
            assert_eq!(setup.attr("orientation"), orientation);
            assert_eq!(setup.attr("r:id"), Some("rId17"));
            assert_eq!(setup.attr("horizontalDpi"), None);
            assert_eq!(setup.attr("verticalDpi"), None);
            assert!(
                !saved
                    .parts
                    .keys()
                    .any(|part| part.starts_with("xl/printerSettings/wxele-printer-"))
            );
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].print.automatic_paper = false;
            formats::save(&mut doc, &path).unwrap();
            let changed = Package::read(&path).unwrap().get(sheet_part).unwrap();
            assert_eq!(
                changed.child("pageSetup").unwrap().attr("paperSize"),
                Some("5")
            );
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].print.automatic_paper = true;
            formats::save(&mut doc, &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert!(sheets[0].print.automatic_paper);
            assert_eq!(sheets[0].print.paper, "Legal");
        }
        if let Some(dimensions) = expected.filter(|_| !explicit) {
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            let size = if landscape {
                [dimensions[1], dimensions[0]]
            } else {
                dimensions
            };
            assert_eq!([pages[0].width, pages[0].height], size);
            let saved_copies = if orientation == Some("portrait") {
                1
            } else {
                4
            };
            if let Content::Sheets(sheets) = &mut doc.content {
                sheets[0].print.copies = saved_copies;
            }
            formats::save(&mut doc, &path).unwrap();
            let saved = Package::read(&path).unwrap();
            assert_eq!(saved.parts[printer_part], printer);
            let root = saved.get(sheet_part).unwrap();
            let setup = root.child("pageSetup").unwrap();
            assert_eq!(setup.attr("r:id"), Some("rId17"));
            assert_eq!(setup.attr("paperSize"), paper);
            assert_eq!(setup.attr("paperWidth"), None);
            assert_eq!(setup.attr("paperHeight"), None);
            assert_eq!(
                setup.attr("horizontalDpi"),
                (expected == Some(partial)).then_some("600")
            );
            assert_eq!(setup.attr("verticalDpi"), None);
            let expected_copies = if saved_copies == 1 {
                Some("1")
            } else if expected == Some(partial) {
                Some("4")
            } else {
                None
            };
            assert_eq!(setup.attr("copies"), expected_copies);
            let reopened = formats::open(&path).unwrap();
            let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
            assert_eq!([pages[0].width, pages[0].height], size);
            let mut standard = reopened.clone();
            let Content::Sheets(sheets) = &mut standard.content else {
                unreachable!()
            };
            sheets[0].print.paper = "Letter".into();
            sheets[0].print.custom_paper = None;
            sheets[0].print.automatic_paper = false;
            let standard_path = t.0.join("explicit-letter.xlsx");
            formats::save(&mut standard, &standard_path).unwrap();
            let standard = formats::open(&standard_path).unwrap();
            let Content::Sheets(sheets) = &standard.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].print.custom_paper, None);
            assert_eq!(
                sheets[0].print.size(),
                if landscape {
                    (792., 612.)
                } else {
                    (612., 792.)
                }
            );
            let saved = standard.package.as_ref().unwrap();
            assert_eq!(saved.parts[printer_part], printer);
            if paper.is_none() {
                let mut automatic = standard;
                let Content::Sheets(sheets) = &mut automatic.content else {
                    unreachable!()
                };
                sheets[0].print.custom_paper = Some(dimensions);
                sheets[0].print.automatic_paper = true;
                formats::save(&mut automatic, &standard_path).unwrap();
                let reopened = formats::open(&standard_path).unwrap();
                let Content::Sheets(sheets) = &reopened.content else {
                    unreachable!()
                };
                assert!(sheets[0].print.automatic_paper);
                assert_eq!(sheets[0].print.custom_paper, Some(dimensions));
                let saved = reopened.package.as_deref().unwrap();
                assert_eq!(saved.parts[printer_part], printer);
                let root = saved.get(sheet_part).unwrap();
                let setup = root.child("pageSetup").unwrap();
                assert_eq!(setup.attr("paperSize"), Some("0"));
                assert_eq!(setup.attr("paperWidth"), None);
                assert_eq!(setup.attr("paperHeight"), None);
                let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
                assert_eq!([pages[0].width, pages[0].height], size);
            }
            assert!(
                pages[0]
                    .draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::PrintResolution(dpi) if *dpi == resolution))
            );
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            sheets[0].print.print_dpi[0] = None;
            formats::save(&mut doc, &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.print_dpi, [None, Some(1200)]);
            assert_eq!(sheets[0].print.copies, saved_copies);
            let package = reopened.package.as_ref().unwrap();
            assert!(!package.parts.contains_key(printer_part));
            let root = package.get(sheet_part).unwrap();
            let setup = root.child("pageSetup").unwrap();
            assert_eq!(setup.attr("horizontalDpi"), None);
            assert_eq!(setup.attr("verticalDpi"), None);
            let mut expected = printer;
            expected[73] &= !0x04;
            let updated = package
                .parts
                .iter()
                .find(|(name, bytes)| {
                    name.starts_with("xl/printerSettings/") && **bytes == expected
                })
                .map(|(name, _)| name.clone())
                .expect("updated printer settings part");
            formats::save(&mut doc, &path).unwrap();
            let resaved = Package::read(&path).unwrap();
            assert_eq!(resaved.parts[&updated], expected);
            let printer_count = |package: &Package| {
                package
                    .parts
                    .keys()
                    .filter(|name| name.starts_with("xl/printerSettings/"))
                    .count()
            };
            assert_eq!(printer_count(&resaved), printer_count(package));
            if paper == Some("0") {
                let Content::Sheets(sheets) = &mut doc.content else {
                    unreachable!()
                };
                sheets[0].print.paper = "A4".into();
                sheets[0].print.automatic_paper = false;
                sheets[0].print.custom_paper = None;
                formats::save(&mut doc, &path).unwrap();
                let reopened = formats::open(&path).unwrap();
                let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
                assert_eq!([pages[0].width, pages[0].height], [841.89, 595.28]);
            }
        }
    }
}

#[test]
fn regenerable_xlsx_converts_to_xls_without_discarding_unknown_parts() {
    let temp = Temp::new();
    let xlsx = temp.0.join("convert.xlsx");
    let xls = temp.0.join("convert.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let dimensions = [130., 240.].map(|mm| mm * 72. / 25.4);
    sheets[0].print.custom_paper = Some(dimensions);
    sheets[0].print.landscape = true;
    sheets[0].cells.insert(
        "A1".into(),
        Cell {
            input: "日本語".into(),
            ..Default::default()
        },
    );
    sheets[0].cells.insert(
        "B1".into(),
        Cell {
            input: "12.5%".into(),
            style: Style {
                number_format: "0.0%".into(),
                ..Cell::default().style
            },
            ..Default::default()
        },
    );
    sheets[0].cells.insert(
        "C1".into(),
        Cell {
            input: "'12.5%".into(),
            ..Default::default()
        },
    );
    sheets[0].cells.insert(
        "D1".into(),
        Cell {
            input: "=B1*2".into(),
            ..Default::default()
        },
    );
    for (address, input) in [
        ("E1", "$1,234.50"),
        ("F1", "'$1,234.50"),
        ("G1", "2,000"),
        ("H1", "'2,000"),
        ("I1", "=E1+G1"),
        ("J1", "￥１，２３４"),
        ("K1", "'￥１，２３４"),
        ("L1", "１２．５％"),
        ("M1", "'１２．５％"),
    ] {
        sheets[0].cells.insert(
            address.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    let check_typed_numbers = |sheet: &Sheet| {
        assert_eq!(sheet.cells["E1"].number(), Some(1234.5));
        assert_eq!(sheet.cells["F1"].value_type, 2);
        assert_eq!(sheet.cells["F1"].value, "$1,234.50");
        assert_eq!(sheet.cells["G1"].number(), Some(2000.));
        assert_eq!(sheet.cells["H1"].value_type, 2);
        assert_eq!(sheet.cells["H1"].value, "2,000");
        assert_eq!(sheet.cells["I1"].number(), Some(3234.5));
        assert_eq!(sheet.cells["J1"].number(), Some(1234.));
        assert_eq!(sheet.cells["K1"].value_type, 2);
        assert_eq!(sheet.cells["K1"].value, "￥１，２３４");
        assert_eq!(sheet.cells["L1"].number(), Some(0.125));
        assert_eq!(sheet.cells["M1"].value_type, 2);
        assert_eq!(sheet.cells["M1"].value, "１２．５％");
    };
    let direct_xls = temp.0.join("direct.xls");
    formats::save(&mut doc, &direct_xls).unwrap();
    let direct = formats::open(&direct_xls).unwrap();
    let Content::Sheets(sheets) = &direct.content else {
        panic!()
    };
    assert_eq!(sheets[0].cells["B1"].input, "0.125");
    assert_eq!(sheets[0].cells["C1"].value_type, 2);
    assert_eq!(sheets[0].cells["D1"].number(), Some(0.25));
    check_typed_numbers(&sheets[0]);
    formats::save(&mut doc, &xlsx).unwrap();
    let mut source = Package::read(&xlsx).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let sheet = String::from_utf8(source.parts[part].clone()).unwrap();
    let mut worksheet = source.get(part).unwrap();
    worksheet.child_mut("pageSetup").unwrap().attrs.reverse();
    let reordered = String::from_utf8(worksheet.bytes()).unwrap();
    assert_ne!(reordered, sheet);
    source.parts.insert(part.into(), reordered.into_bytes());
    source.write(&xlsx).unwrap();
    let mut doc = formats::open(&xlsx).unwrap();
    formats::save(&mut doc, &xls).unwrap();
    let doc = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cells["A1"].input, "日本語");
    assert_eq!(sheets[0].cells["B1"].number(), Some(0.125));
    assert_eq!(sheets[0].cells["B1"].display, "12.5%");
    assert_eq!(sheets[0].cells["C1"].value_type, 2);
    assert_eq!(sheets[0].cells["C1"].value, "12.5%");
    assert_eq!(sheets[0].cells["D1"].number(), Some(0.25));
    check_typed_numbers(&sheets[0]);
    assert!(sheets[0].print.landscape);
    assert_eq!(sheets[0].print.custom_paper, Some(dimensions));
    let previous = std::fs::read(&xls).unwrap();
    let mut unknown_attribute = source.clone();
    let mut sheet = unknown_attribute.get(part).unwrap();
    sheet
        .child_mut("pageSetup")
        .unwrap()
        .set("unmodeled", "keep");
    unknown_attribute.put(part, &sheet);
    unknown_attribute.write(&xlsx).unwrap();
    let mut doc = formats::open(&xlsx).unwrap();
    assert!(formats::save(&mut doc, &xls).is_err());
    assert_eq!(std::fs::read(&xls).unwrap(), previous);
    source
        .parts
        .insert("customXml/item1.xml".into(), b"<extra/>".to_vec());
    source.write(&xlsx).unwrap();
    let mut doc = formats::open(&xlsx).unwrap();
    assert!(formats::save(&mut doc, &xls).is_err());
    assert_eq!(std::fs::read(&xls).unwrap(), previous);
}

#[test]
fn newly_defined_custom_paper_roundtrips_in_xls() {
    use std::io::Read;
    let temp = Temp::new();
    let xls = temp.0.join("custom-paper.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    formats::save(&mut doc, &xls).unwrap();
    let mut doc = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let dimensions = [130.2, 240.7].map(|mm| mm * 72. / 25.4);
    sheets[0].print.custom_paper = Some(dimensions);
    sheets[0].print.landscape = true;
    sheets[0].print.copies = 2;
    sheets[0].print.print_dpi = [Some(600), Some(1200)];
    formats::save(&mut doc, &xls).unwrap();
    let mut doc = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let print = &sheets[0].print;
    let actual = print.custom_paper.unwrap();
    assert!(
        actual
            .iter()
            .zip(dimensions)
            .all(|(actual, expected)| (actual - expected).abs() < 0.001)
    );
    assert!(print.landscape);
    assert_eq!(print.copies, 2);
    assert_eq!(print.print_dpi, [Some(600), Some(1200)]);
    let mut bytes = Vec::new();
    cfb::open(&xls)
        .unwrap()
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let mut rest = bytes.as_slice();
    let printer = std::iter::from_fn(|| {
        let header = rest.get(..4)?;
        let kind = u16::from_le_bytes([header[0], header[1]]);
        let size = u16::from_le_bytes([header[2], header[3]]) as usize;
        let data = rest.get(4..4 + size)?;
        rest = &rest[4 + size..];
        Some((kind, data))
    })
    .find_map(|(kind, data)| (kind == 0x004d).then_some(data))
    .unwrap();
    for (offset, expected) in [(78, 2u16), (88, 2), (92, 600), (98, 1200)] {
        let field = &printer[offset..offset + 2];
        assert_eq!(field, expected.to_le_bytes());
    }
    let page = &layout::pages(&doc, &mut TextEngine::default()).unwrap()[0];
    assert!((page.width - dimensions[1]).abs() < 0.001);
    assert!((page.height - dimensions[0]).abs() < 0.001);
    let physical = layout::print_pages_for(
        &doc,
        &mut TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    assert_eq!(
        (physical[0].width, physical[0].height),
        (page.width, page.height)
    );
    assert!(
        physical[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::PrintPaper(0)))
    );

    let original = std::fs::read(&xls).unwrap();
    let mut fractional = doc.clone();
    let Content::Sheets(sheets) = &mut fractional.content else {
        panic!()
    };
    sheets[0].print.custom_paper = Some([130.25, 240.7].map(|mm| mm * 72. / 25.4));
    assert!(
        formats::save(&mut fractional, &xls)
            .unwrap_err()
            .contains("0.1 mm")
    );
    assert_eq!(std::fs::read(&xls).unwrap(), original);
    formats::save(&mut doc, &xls).unwrap();
    assert!(formats::open(&xls).is_ok());
    let xlsx = temp.0.join("custom-paper.xlsx");
    formats::save(&mut doc, &xlsx).unwrap();
    let doc = formats::open(&xlsx).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let print = &sheets[0].print;
    assert_eq!(print.custom_paper, Some(actual));
    assert!(print.landscape);
    assert_eq!(print.copies, 2);
    assert_eq!(print.print_dpi, [Some(600), Some(1200)]);
}

#[test]
fn source_custom_paper_units_override_paper_id_and_standard_selection_clears_them() {
    let t = Temp::new();
    let a4 = [210., 297.].map(|millimeters| (millimeters * 72. / 25.4_f64) as f32);
    for (width, height, units, expected) in [
        ("210mm", "29.7cm", None, a4),
        ("8.5in", "11in", None, [612., 792.]),
        ("51pc", "66pi", None, [612., 792.]),
        ("612pt", "792pt", None, [612., 792.]),
        ("210", "297", Some("mm"), a4),
        ("  210 ", "297  ", Some(" mm "), a4),
        (" 210 mm ", "29.7 cm", None, a4),
    ] {
        let path = t.0.join("custom.xlsx");
        formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
        let mut pkg = Package::read(&path).unwrap();
        let part = "xl/worksheets/wxele-sheet1.xml";
        let mut root = pkg.get(part).unwrap();
        let setup = root.child_mut("pageSetup").unwrap();
        setup.set("paperSize", "5");
        setup.set("paperWidth", width);
        setup.set("paperHeight", height);
        setup.set("orientation", "landscape");
        setup.set("test-preserve", "yes");
        if let Some(units) = units {
            setup.set("paperUnits", units);
        }
        let margins = root.child_mut("pageMargins").unwrap();
        margins.set("left", "0.500000000");
        margins.set("test-preserve", "yes");
        pkg.put(part, &root);
        pkg.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        for _ in 0..2 {
            let page = &layout::pages(&doc, &mut TextEngine::default()).unwrap()[0];
            assert_eq!([page.height, page.width], expected);
            formats::save(&mut doc, &path).unwrap();
            let saved = Package::read(&path).unwrap().get(part).unwrap();
            let setup = saved.child("pageSetup").unwrap();
            assert_eq!(setup.attr("paperWidth"), Some(width));
            assert_eq!(setup.attr("paperHeight"), Some(height));
            assert_eq!(setup.attr("paperUnits"), units);
            let margins = saved.child("pageMargins").unwrap();
            assert_eq!(margins.attr("left"), Some("0.500000000"));
            assert_eq!(margins.attr("test-preserve"), Some("yes"));
            doc = formats::open(&path).unwrap();
        }
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        recovered.recalculate();
        formats::save(&mut recovered, &t.0.join("custom-recovery.xlsx")).unwrap();
        let page = &layout::pages(
            &formats::open(&t.0.join("custom-recovery.xlsx")).unwrap(),
            &mut TextEngine::default(),
        )
        .unwrap()[0];
        assert!((page.width - expected[1]).abs() < 0.02);
        let Content::Sheets(ss) = &mut doc.content else {
            panic!()
        };
        ss[0].print.paper = "A5".into();
        ss[0].print.custom_paper = None;
        formats::save(&mut doc, &path).unwrap();
        let root = Package::read(&path).unwrap().get(part).unwrap();
        let setup = root.child("pageSetup").unwrap();
        assert_eq!(setup.attr("paperSize"), Some("11"));
        assert_eq!(setup.attr("test-preserve"), Some("yes"));
        for attr in ["paperWidth", "paperHeight", "paperUnits"] {
            assert!(setup.attr(attr).is_none());
        }
    }
}

#[test]
fn omitted_xlsx_paper_keeps_automatic_mode_until_a_stock_is_selected() {
    let t = Temp::new();
    let path = t.0.join("implicit-paper.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut package = Package::read(&path).unwrap();
    let mut root = package.get(part).unwrap();
    root.child_mut("pageSetup")
        .unwrap()
        .remove_attribute("paperSize");
    package.put(part, &root);
    package.write(&path).unwrap();
    let saved_paper = || {
        Package::read(&path)
            .unwrap()
            .get(part)
            .unwrap()
            .child("pageSetup")
            .unwrap()
            .attr("paperSize")
            .map(str::to_owned)
    };
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert!(sheets[0].print.automatic_paper);
    assert_eq!(sheets[0].print.paper, "Letter");
    assert_eq!(sheets[0].print.size(), (612., 792.));
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(saved_paper(), None);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert!(sheets[0].print.automatic_paper);
    sheets[0].print.automatic_paper = false;
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(saved_paper().as_deref(), Some("1"));
}

#[test]
fn automatic_xlsx_paper_without_a_printer_has_a_printable_default() {
    let t = Temp::new();
    let path = t.0.join("automatic-paper.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    root.child_mut("pageSetup")
        .unwrap()
        .set("paperSize", " 000 ");
    root.child_mut("pageSetup").unwrap().set("scale", "401");
    root.child_mut("pageSetup").unwrap().set("fitToWidth", "-1");
    root.child_mut("pageSetup").unwrap().set("fitToHeight", "0");
    root.child_mut("pageSetup")
        .unwrap()
        .set("useFirstPageNumber", "1");
    root.child_mut("pageSetup")
        .unwrap()
        .set("firstPageNumber", "4294967296");
    root.child_mut("pageSetup")
        .unwrap()
        .set("horizontalDpi", "-300");
    root.child_mut("pageMargins").unwrap().set("left", "-0.5");
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("不正な印刷倍率"))
    );
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("fitToWidth"))
    );
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("不正な印刷余白"))
    );
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("不正な開始ページ番号"))
    );
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("horizontalDpi"))
    );
    for _ in 0..2 {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.scale, 1.);
        assert_eq!(sheets[0].print.fit_pages, Some([1, 0]));
        assert_eq!(sheets[0].print.page_margins().left, 50.4);
        assert_eq!(sheets[0].print.first_page_number, Some(1));
        assert_eq!(sheets[0].print.print_dpi, [None; 2]);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!([pages[0].width, pages[0].height], [612., 792.]);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert!(!doc.warnings.iter().any(|warning| {
            warning.contains("不正な印刷倍率")
                || warning.contains("fitToWidth")
                || warning.contains("不正な印刷余白")
                || warning.contains("不正な開始ページ番号")
                || warning.contains("horizontalDpi")
        }));
    }
}

#[test]
fn unsupported_or_malformed_paper_does_not_silently_become_a4() {
    let t = Temp::new();
    let path = t.0.join("unknown-paper.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    root.child_mut("pageSetup").unwrap().set("paperSize", "200");
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let error = layout::pages(&doc, &mut TextEngine::default())
        .err()
        .unwrap();
    assert!(error.contains("OOXML:200") && error.contains("用紙サイズを指定"));
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(
        Package::read(&path)
            .unwrap()
            .get(part)
            .unwrap()
            .child("pageSetup")
            .unwrap()
            .attr("paperSize"),
        Some("200")
    );
    for (width, height) in [
        ("0mm", Some("100mm")),
        ("210mm", None),
        ("NaNpt", Some("100mm")),
        ("210px", Some("100mm")),
    ] {
        let mut pkg = Package::read(&path).unwrap();
        let mut root = pkg.get(part).unwrap();
        let setup = root.child_mut("pageSetup").unwrap();
        setup.set("paperWidth", width);
        setup.attrs.retain(|(key, _)| key != "paperHeight");
        if let Some(height) = height {
            setup.set("paperHeight", height);
        }
        pkg.put(part, &root);
        pkg.write(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
        assert!(formats::save(&mut doc, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(serde_json::from_str::<Document>(&serde_json::to_string(&doc).unwrap()).is_ok());
    }
}
#[test]
fn worksheet_zero_visibility_controls_printed_values_and_inferred_pages() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.fit_width = false;
    sheet.ensure_cell(1, 1).input = "keep".into();
    sheet.ensure_cell(2, 1).input = "=\"0\"".into();
    sheet.ensure_cell(3, 1).input = "0".into();
    sheet.ensure_cell(100, 1).input = "=1-1".into();
    doc.recalculate();
    let render = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let text: String = pages
            .iter()
            .flat_map(|p| &p.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        (pages.len(), text)
    };
    let (shown_pages, shown) = render(&doc);
    assert!(shown_pages > 1);
    assert_eq!(shown, "keep000");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].show_zeros = false;
    assert_eq!(render(&doc), (1, "keep0".into()));
    let temp = Temp::new();
    let path = temp.0.join("hidden-zeros.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    assert_eq!(render(&reopened), (1, "keep0".into()));
}

#[test]
fn print_error_modes_roundtrip_without_changing_formulas_text_or_screen_output() {
    use calamine::Reader;
    let t = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.range = "A1:B2".into();
    for (addr, input, color) in [
        ("A1", "=1/0", [200, 0, 0]),
        ("B1", "=NA()", [200, 0, 0]),
        ("A2", "=\"#DIV/0!\"", [0, 0, 200]),
        ("B2", "123", [0, 150, 0]),
    ] {
        ss[0].cells.insert(
            addr.into(),
            Cell {
                input: input.into(),
                style: Style {
                    color,
                    fill: Some([240, 230, 200]),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    doc.recalculate();
    let text_in_color = |page: &layout::Page, color| {
        page.draws
            .iter()
            .filter_map(|d| match d {
                Draw::Glyph(g) if g.color == color => Some(g.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    for (mode, expected) in [
        (PrintErrors::Displayed, "#DIV/0!#N/A"),
        (PrintErrors::Blank, ""),
        (PrintErrors::Dash, "----"),
        (PrintErrors::NotAvailable, "#N/A#N/A"),
    ] {
        let Content::Sheets(ss) = &mut doc.content else {
            panic!()
        };
        ss[0].print.errors = mode;
        let path = t.0.join(format!("errors-{}.xlsx", mode.xml()));
        for _ in 0..2 {
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let before = serde_json::to_string(&doc).unwrap();
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            assert_eq!(text_in_color(&pages[0], [200, 0, 0]), expected);
            assert_eq!(text_in_color(&pages[0], [0, 0, 200]), "#DIV/0!");
            assert_eq!(text_in_color(&pages[0], [0, 150, 0]), "123");
            assert!(
                pages[0]
                    .draws
                    .iter()
                    .any(|d| matches!(d,Draw::Rect{color,..} if *color==[240,230,200]))
            );
            assert_eq!(serde_json::to_string(&doc).unwrap(), before);
            let Content::Sheets(ss) = &doc.content else {
                panic!()
            };
            assert_eq!(ss[0].print.errors, mode);
            assert_eq!(ss[0].cells["A1"].value_type, 16);
            assert_eq!(ss[0].cells["A2"].value_type, 2);
            let screen = layout::Page {
                width: 200.,
                height: 100.,
                label: String::new(),
                draws: wxele::cells::sheet_draws(
                    &ss[0],
                    &[(1, 0., 20.), (2, 20., 20.)],
                    &[(1, 0., 80.), (2, 80., 80.)],
                    &mut TextEngine::default(),
                    1.,
                    true,
                ),
            };
            assert_eq!(text_in_color(&screen, [200, 0, 0]), "#DIV/0!#N/A");
            let xml = Package::read(&path)
                .unwrap()
                .get("xl/worksheets/wxele-sheet1.xml")
                .unwrap();
            assert_eq!(
                xml.child("pageSetup").unwrap().attr("errors"),
                Some(mode.xml())
            );
            let mut independent = calamine::open_workbook_auto(&path).unwrap();
            assert!(matches!(
                independent
                    .worksheet_range("Sheet1")
                    .unwrap()
                    .get_value((0, 0)),
                Some(calamine::Data::Error(_))
            ));
            assert_eq!(
                independent
                    .worksheet_formula("Sheet1")
                    .unwrap()
                    .get_value((0, 0))
                    .unwrap(),
                "1/0"
            );
        }
        let mut recovered: Document =
            serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        recovered.recalculate();
        let path = t.0.join(format!("recovered-{}.xlsx", mode.xml()));
        formats::save(&mut recovered, &path).unwrap();
        let restored = formats::open(&path).unwrap();
        assert_eq!(
            text_in_color(
                &layout::pages(&restored, &mut TextEngine::default()).unwrap()[0],
                [200, 0, 0]
            ),
            expected
        );
    }
}
#[test]
fn default_hidden_rows_keep_visible_positions_through_xlsx_and_xls() {
    let t = Temp::new();
    let source = t.0.join("sparse.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.default_rows_hidden = true;
    sheet.default_row_height = 18.;
    sheet.heights.extend([(1, 18.), (3, 25.), (5, 24.)]);
    sheet.hidden_rows.insert(3);
    sheet.print.range = "A1:A5".into();
    for (row, value) in [(1, "first"), (2, "implicit"), (3, "hidden"), (5, "last")] {
        sheet.cells.insert(
            format!("A{row}"),
            Cell {
                input: value.into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut doc, &source).unwrap();

    // A visible row can rely on the worksheet's default height.
    let mut pkg = Package::read(&source).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    let row = root
        .child_mut("sheetData")
        .unwrap()
        .child_mut("row")
        .unwrap();
    row.attrs
        .retain(|(key, _)| key != "ht" && key != "customHeight");
    pkg.put(part, &root);
    pkg.write(&source).unwrap();
    doc = formats::open(&source).unwrap();

    for (pass, extension) in ["xlsx", "xls", "xlsx"].into_iter().enumerate() {
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let sheet = &sheets[0];
        assert!(sheet.default_rows_hidden);
        assert_eq!(sheet.default_row_height, 18.);
        assert_eq!(
            (1..=5).map(|r| sheet.row_height(r)).collect::<Vec<_>>(),
            [18., 0., 0., 0., 24.]
        );
        assert_eq!(sheet.row_y(5), 18.);
        assert_eq!(sheet.row_y(1_048_576), 42.);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let labels: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, "firstlast");
        let path = t.0.join(format!("saved.{extension}"));
        if extension == "xls" {
            // Save the modeled settings into a fresh BIFF8 workbook.
            let mut binary = Document::new(Kind::Spreadsheet);
            binary.content = doc.content.clone();
            doc = binary;
        }
        formats::save(&mut doc, &path).unwrap();
        if pass == 0 {
            let saved = Package::read(&path).unwrap().get(part).unwrap();
            let row = saved.child("sheetData").unwrap().child("row").unwrap();
            assert_eq!(row.attr("r"), Some("1"));
            assert_eq!(row.attr("hidden"), Some("0"));
            assert_eq!(row.attr("ht"), None);
            assert_eq!(row.attr("customHeight"), None);
        }
        doc = formats::open(&path).unwrap();
    }
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].default_rows_hidden);
    assert_eq!(sheets[0].row_y(5), 18.);
}

#[test]
fn xls_preserves_zero_default_unhide_height() {
    let t = Temp::new();
    let path = t.0.join("zero.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].default_rows_hidden = true;
    sheets[0].default_row_height = 0.;
    sheets[0].heights.insert(3, 20.);
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert!(sheets[0].default_rows_hidden);
    assert_eq!(sheets[0].default_row_height, 0.);
    assert_eq!(sheets[0].row_height(2), 0.);
    assert_eq!(sheets[0].row_height(3), 20.);
}

#[test]
fn printed_headings_use_source_coordinates_skip_hidden_cells_and_roundtrip() {
    let t = Temp::new();
    let path = t.0.join("headings.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.range = "B10:D11".into();
    ss[0].print.repeat_rows = "1:1".into();
    ss[0].print.repeat_columns = "A:A".into();
    ss[0].print.headings = true;
    ss[0].print.grid = false;
    ss[0].hidden_rows.insert(10);
    ss[0].hidden_columns.insert(3);
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let labels = pages[0]
            .draws
            .iter()
            .filter_map(|d| match d {
                Draw::Glyph(g) => Some(g.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert_eq!(labels, "111ABD");
        let root = Package::read(&path)
            .unwrap()
            .get("xl/worksheets/wxele-sheet1.xml")
            .unwrap();
        assert_eq!(
            root.child("printOptions").unwrap().attr("headings"),
            Some("1")
        );
        assert_eq!(
            root.child("printOptions").unwrap().attr("gridLines"),
            Some("0")
        );
    }
    let mut recovered: Document =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    recovered.recalculate();
    formats::save(&mut recovered, &t.0.join("recovered-headings.xlsx")).unwrap();
    let reopened = formats::open(&t.0.join("recovered-headings.xlsx")).unwrap();
    let Content::Sheets(ss) = &reopened.content else {
        panic!()
    };
    assert!(ss[0].print.headings);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.headings = false;
    assert!(
        !layout::pages(&doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .any(|d| matches!(d, Draw::Glyph(_)))
    );
}

#[test]
fn shapes_in_repeated_titles_print_outside_the_saved_body_range() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "B4:B5".into();
    sheet.print.repeat_rows = "1:1".into();
    sheet.print.repeat_columns = "A:A".into();
    sheet.print.fit_width = false;
    sheet.print.row_breaks = vec![4];
    let color = [45, 123, 214, 255];
    let mut shape = Shape::new(
        "見出しの図形",
        "rect",
        DrawingAnchor::Absolute {
            x: 3.,
            y: 3.,
            width: 10.,
            height: 8.,
        },
        0,
    );
    shape.fill = Some(color);
    sheet.shapes.push(shape);
    let mut engine = TextEngine::default();
    let contains_shape = |page: &layout::Page| {
        page.draws
            .iter()
            .any(|draw| matches!(draw, Draw::Path { fill: Some(fill), .. } if *fill == color))
    };
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages.iter().all(contains_shape));

    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.repeat_columns.clear();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(!pages.iter().any(contains_shape));
}

#[test]
fn hidden_print_titles_do_not_duplicate_drawing_fragments() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "C3".into();
    sheet.print.repeat_rows = "2:2".into();
    sheet.print.repeat_columns = "B:B".into();
    sheet.hidden_rows.insert(2);
    sheet.hidden_columns.insert(2);
    let color = [45, 123, 214, 255];
    let mut shape = Shape::new(
        "見出し境界の図形",
        "rect",
        DrawingAnchor::Absolute {
            x: sheet.column_x(3) - 4.,
            y: sheet.row_y(3) - 4.,
            width: 10.,
            height: 8.,
        },
        0,
    );
    shape.fill = Some(color);
    sheet.shapes.push(shape);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let draws = &pages[0].draws;
    assert_eq!(
        draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Path { fill: Some(fill), .. } if *fill == color))
            .count(),
        1
    );
}

#[test]
fn r1c1_print_headings_follow_source_columns_and_survive_resave() {
    let t = Temp::new();
    let path = t.0.join("numeric-headings.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.headings = true;
    sheet.print.range = "B10:D11".into();
    sheet.print.repeat_rows = "1:1".into();
    sheet.print.repeat_columns = "A:A".into();
    sheet.hidden_rows.insert(10);
    sheet.hidden_columns.insert(3);
    formats::save(&mut doc, &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let mut book = pkg.get("xl/workbook.xml").unwrap();
    let calc = book.child_mut("calcPr").unwrap();
    calc.set("refMode", "R1C1");
    calc.set("iterateCount", "37");
    book.push(wxele::formats::Element::new("extLst"));
    pkg.put("xl/workbook.xml", &book);
    pkg.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    for _ in 0..2 {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let labels: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, "111124");
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }
    let book = Package::read(&path)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    assert_eq!(
        book.child("calcPr").unwrap().attr("iterateCount"),
        Some("37")
    );
    assert_eq!(book.elements().last().unwrap().local(), "extLst");
    let mut recovered: Document =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    let recovered_path = t.0.join("recovered.xlsx");
    formats::save(&mut recovered, &recovered_path).unwrap();
    assert!(formats::open(&recovered_path).unwrap().r1c1_headings);
}

#[test]
fn printed_headings_consume_page_space_and_fit_including_repeated_columns() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.custom_paper = Some([240., 160.]);
    s.print.margin = 20.;
    s.print.fit_width = false;
    s.print.range = "A1:A6".into();
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.headings = true;
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.range = "D1:G2".into();
    ss[0].print.repeat_columns = "A:A".into();
    ss[0].print.fit_width = true;
    for c in 1..=7 {
        ss[0].widths.insert(c, 200.);
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    for draw in &pages[0].draws {
        if let Draw::Line { x, y, x2, y2, .. } = draw {
            assert!(*x >= 19.99 && *x2 <= 220.01 && *y >= 19.99 && *y2 <= 140.01);
        }
    }
}

#[test]
fn disabled_grid_lines_set_is_honored_and_grid_enable_writes_both_flags() {
    let t = Temp::new();
    let path = t.0.join("grid-lines-set.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(part).unwrap();
    let options = root.child_mut("printOptions").unwrap();
    options.set("gridLines", "true");
    options.set("gridLinesSet", "false");
    options.set("horizontalCentered", " true ");
    options.set("verticalCentered", " 1 ");
    let setup = root.child_mut("pageSetup").unwrap();
    setup.set("blackAndWhite", " true ");
    setup.set("draft", " false ");
    setup.set("useFirstPageNumber", " true ");
    setup.set("firstPageNumber", " 7 ");
    setup.set("pageOrder", " overThenDown ");
    setup.set("errors", " dash ");
    setup.set("cellComments", " none ");
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    assert!(!ss[0].print.grid);
    assert!(ss[0].print.center_horizontal && ss[0].print.center_vertical);
    ss[0].print.headings = true;
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path).unwrap().get(part).unwrap();
    let options = root.child("printOptions").unwrap();
    assert_eq!(options.attr("headings"), Some("1"));
    assert_eq!(options.attr("gridLines"), Some("true"));
    assert_eq!(options.attr("gridLinesSet"), Some("false"));
    assert_eq!(options.attr("horizontalCentered"), Some(" true "));
    assert_eq!(options.attr("verticalCentered"), Some(" 1 "));
    let setup = root.child("pageSetup").unwrap();
    assert_eq!(setup.attr("blackAndWhite"), Some(" true "));
    assert_eq!(setup.attr("draft"), Some(" false "));
    assert_eq!(setup.attr("useFirstPageNumber"), Some(" true "));
    assert_eq!(setup.attr("firstPageNumber"), Some(" 7 "));
    assert_eq!(setup.attr("pageOrder"), Some(" overThenDown "));
    assert_eq!(setup.attr("errors"), Some(" dash "));
    assert_eq!(setup.attr("cellComments"), Some(" none "));
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    assert!(!ss[0].print.grid && ss[0].print.headings);
    ss[0].print.grid = true;
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path).unwrap().get(part).unwrap();
    assert_eq!(
        root.child("printOptions").unwrap().attr("gridLines"),
        Some("1")
    );
    assert_eq!(
        root.child("printOptions").unwrap().attr("gridLinesSet"),
        Some("1")
    );
}
#[test]
fn xlsx_print_area_resolves_scoped_static_names_and_preserves_aliases() {
    let t = Temp::new();
    let path = t.0.join("named-area.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (address, input) in [("A1", "global"), ("C2", "local"), ("D3", "second")] {
        sheets[0].cells.insert(
            address.into(),
            Cell {
                input: input.into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut doc, &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let mut book = pkg.get("xl/workbook.xml").unwrap();
    let mut names = Element::new("definedNames");
    names.push(Element::value("definedName", "Sheet1!$A$1").with("name", "Region"));
    names.push(
        Element::value("definedName", "Sheet1!$C$2,Sheet1!$D:$D")
            .with("name", "REGION")
            .with("localSheetId", "0"),
    );
    names.push(Element::value("definedName", "Region").with("name", "Indirect"));
    names.push(
        Element::value("definedName", "'Sheet1'!Indirect")
            .with("name", "_xlnm.print_area")
            .with("localSheetId", "0"),
    );
    book.remove("definedNames");
    book.push(names);
    pkg.put("xl/workbook.xml", &book);
    pkg.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for _ in 0..2 {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let labels = pages
            .iter()
            .map(|page| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        assert_eq!(labels, ["local", "second"]);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.range, "'Sheet1'!Indirect");
    }

    let before = std::fs::read(&path).unwrap();
    let original = doc.package.clone().unwrap();
    for expression in [
        "Indirect",
        "Sheet1!C2",
        "Other!$C$2",
        "OFFSET(Other!$A$1,0,1)",
    ] {
        let mut pkg = (*original).clone();
        let mut book = pkg.get("xl/workbook.xml").unwrap();
        let names = book.child_mut("definedNames").unwrap();
        for entry in names.elements_mut() {
            if entry.attr("name") == Some("Indirect") {
                *entry = Element::value("definedName", expression).with("name", "Indirect");
            }
        }
        pkg.put("xl/workbook.xml", &book);
        doc.package = Some(pkg.into());
        assert!(
            layout::pages(&doc, &mut TextEngine::default()).is_err(),
            "{expression}"
        );
        assert!(formats::save(&mut doc, &path).is_err(), "{expression}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn xlsx_offset_print_area_recalculates_from_current_sheet_cells_and_keeps_the_formula() {
    let temp = Temp::new();
    let path = temp.0.join("offset-print-area.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "見出し".into();
    sheet.ensure_cell(2, 1).input = "一行目".into();
    sheet.ensure_cell(3, 2).input = "追加行".into();
    sheet.ensure_cell(100, 1).style.bold = true;
    let formula = "OFFSET('Sheet1'!$A$1,1,0,COUNTA('Sheet1'!$A:$A) - 2 + 1,2)";
    sheet.print.range = formula.into();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let printed_text = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert!(!printed_text(&doc).contains("追加行"));
    assert!(!printed_text(&doc).contains("見出し"));
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.range, formula);
    sheets[0].ensure_cell(3, 1).input = "三行目".into();
    doc.recalculate();
    assert!(printed_text(&doc).contains("追加行"));
    formats::save(&mut doc, &path).unwrap();
    let mut restored = formats::open(&path).unwrap();
    assert!(printed_text(&restored).contains("追加行"));
    let Content::Sheets(sheets) = &mut restored.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.range, formula);
    sheets[0].cells.remove("A2");
    sheets[0].cells.remove("A3");
    restored.recalculate();
    assert!(layout::pages(&restored, &mut TextEngine::default()).is_err());
    formats::save(&mut restored, &path).unwrap();
    let mut empty_template = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut empty_template.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.range, formula);
    sheets[0].ensure_cell(2, 1).input = "再入力".into();
    empty_template.recalculate();
    assert!(printed_text(&empty_template).contains("再入力"));
}

#[test]
fn xlsx_offset_print_area_follows_sheet_rename_before_and_after_saving() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("renamed-offset-area.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "内容".into();
    sheet.ensure_cell(1, 2).input = "1".into();
    sheet.print.range = "OFFSET(Sheet1!$A$1,Sheet1!$B$1-1,0,COUNTA(Sheet1!$A:$A),1)".into();
    assert!(wxele::sheet_rename::apply(&mut doc, 0, "営業 部").unwrap());
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(wxele::sheet_rename::apply(&mut doc, 0, "営業'第二 (+1)").unwrap());
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].print.range,
        "OFFSET('営業''第二 (+1)'!$A$1,'営業''第二 (+1)'!$B$1-1,0,COUNTA('営業''第二 (+1)'!$A:$A),1)"
    );
    apply(&mut doc, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].print.range,
        "OFFSET('営業''第二 (+1)'!$A$1,'営業''第二 (+1)'!$C$1:$C$1-1,0,COUNTA('営業''第二 (+1)'!$A:$A),1)"
    );
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].label, "営業'第二 (+1)");
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph) if glyph.unicode == "容"
    )));
}

#[test]
fn xlsx_offset_print_area_follows_row_and_column_edits() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("moved-offset-print-area.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(2, 1).input = "内容".into();
    sheet.print.range = "OFFSET(Sheet1!$A$2,0,0,COUNTA(Sheet1!$A:$A),1)".into();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].print.range.contains("Sheet1!$B$3:$B$3"));
    assert!(sheets[0].print.range.contains("COUNTA(Sheet1!$B:$B)"));
    let before = sheets[0].print.range.clone();
    assert!(apply(&mut doc, 0, Axis::Row, Action::Delete, 3, 1).is_err());
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.range, before);
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| { matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "内") })
    );
}

#[test]
fn deleting_dynamic_print_references_keeps_other_print_areas() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("deleted-dynamic-print-area.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 3).input = "kept".into();
    sheets[0].ensure_cell(2, 1).input = "deleted".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut names = book.new_child("definedNames");
    names.push(
        names
            .value_child("definedName", "$D$2:$E$2,$C$1")
            .with("name", "LocalRegion")
            .with("localSheetId", "0"),
    );
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$A$2:INDEX('Sheet1'!$B$2:$B$2,1)")
            .with("name", "IndexRegion"),
    );
    names.push(
        names
            .value_child(
                "definedName",
                "OFFSET('Sheet1'!$A$2,0,0,1,1),LocalRegion,IndexRegion",
            )
            .with("name", "_xlnm.Print_Area")
            .with("localSheetId", "0"),
    );
    book.push(names);
    package.put("xl/workbook.xml", &book);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        4
    );
    apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let label: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(label, "kept");
    let book = Package::read(&path)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    let names = book.child("definedNames").unwrap();
    assert_eq!(
        names
            .elements()
            .find(|entry| entry.attr("name") == Some("IndexRegion"))
            .unwrap()
            .text(),
        "#REF!"
    );
    assert_eq!(
        names
            .elements()
            .find(|entry| entry.attr("name") == Some("LocalRegion"))
            .unwrap()
            .text(),
        "#REF!,$C$1"
    );
}

#[test]
fn xlsx_offset_print_start_follows_row_and_column_numbers() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("range-start.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "甲".into();
    sheet.ensure_cell(2, 2).input = "乙".into();
    sheet.ensure_cell(3, 3).input = "丙".into();
    sheet.print.range = "OFFSET($A$1,ROW($A$2)-ROW($A$1),COLUMN($B$1)-COLUMN($A$1),1,1)".into();
    doc.recalculate();

    let markers = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "甲" | "乙" | "丙") => {
                    Some(glyph.unicode.as_str())
                }
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(markers(&doc), "乙");
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let formula = &sheets[0].print.range;
    assert!(formula.contains("ROW($A$3:$A$3)-ROW($A$1)"), "{formula}");
    assert!(
        formula.contains("COLUMN($C$1:$C$1)-COLUMN($A$1)"),
        "{formula}"
    );
    assert_eq!(markers(&reopened), "乙");
}

#[test]
fn offset_print_sizes_follow_rows_and_columns_references() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("range-dimensions.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    for (row, column, value) in [
        (1, 1, "甲"),
        (3, 2, "乙"),
        (3, 3, "丙"),
        (4, 1, "丁"),
        (1, 4, "補"),
    ] {
        sheet.ensure_cell(row, column).input = value.into();
    }
    sheet.ensure_cell(1, 5).input = "0.5".into();
    sheet.print.range =
        "OFFSET($A$1,0,0,ROWS($A$1:$A$2)/2*4-(2-ROW($A$1))*COUNTA($D$1)*- -$E$1/0.5-ROWS($A$1:$A$2)+ +2,(COLUMNS($B$1:$C$1)+COLUMN($A$1)-1))".into();
    doc.recalculate();

    let markers = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph)
                    if matches!(glyph.unicode.as_str(), "甲" | "乙" | "丙" | "丁") =>
                {
                    Some(glyph.unicode.as_str())
                }
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(markers(&doc), "甲乙");
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 3, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let formula = &sheets[0].print.range;
    assert!(
        formula.contains("ROWS($A$1:$A$3)/2*4-(2-ROW($A$1))*COUNTA($E$1:$E$1)*- -$F$1:$F$1/0.5-ROWS($A$1:$A$3)++2"),
        "{formula}"
    );
    assert!(
        formula.contains("(COLUMNS($B$1:$D$1)+COLUMN($A$1)-1)"),
        "{formula}"
    );
    assert_eq!(markers(&reopened), "甲乙");

    let legacy = temp.0.join("range-dimensions.xls");
    formats::save(&mut reopened, &legacy).unwrap();
    let reopened = formats::open(&legacy).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let formula = &sheets[0].print.range;
    for reference in [
        "ROWS($A$1:$A$3)",
        "ROW($A$1)",
        "COLUMNS($B$1:$D$1)",
        "COLUMN($A$1)",
    ] {
        assert!(formula.contains(reference), "{formula}");
    }
    assert_eq!(markers(&reopened), "甲乙");
}

#[test]
fn print_area_tests_cell_types_in_both_spreadsheet_formats() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    for (row, col, input) in [
        (1, 1, "甲"),
        (2, 1, "乙"),
        (2, 10, "=\"\""),
        (3, 10, "3"),
        (4, 10, "=TRUE()"),
        (5, 10, "=1/0"),
        (6, 10, "=NA()"),
        (7, 10, "日😀a"),
    ] {
        sheet.ensure_cell(row, col).input = input.into();
    }
    sheet.print.range = "OFFSET($A$1,0,0,IF(AND(ISBLANK($J$1),ISTEXT($J$2),NOT(ISBLANK($J$2)),ISNUMBER($J$3),ISLOGICAL($J$4),ISERROR($J$5),ISERR($J$5),ISNA($J$6),NOT(ISERR(#N/A)),ISERR(#DIV/0!),ISNA(NA()),LEN($J$7)=3,EXACT(LEFT($J$7)&MID($J$7,2,1)&RIGHT($J$7,1),\"日😀a\")),2,1),1)".into();
    doc.recalculate();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    let text = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("print-cell-types.{extension}"));
        formats::save(&mut doc.clone(), &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert_eq!(text(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        assert!(sheets[0].print.range.contains("ISERROR($J$6"));
        assert!(sheets[0].print.range.contains("ISERR(#DIV/0!)"));
        sheets[0].ensure_cell(8, 10).input = "日😀A".into();
        reopened.recalculate();
        assert_eq!(text(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(8, 10).input = "日😀a".into();
        sheets[0].ensure_cell(7, 10).input = "=1/0".into();
        reopened.recalculate();
        assert_eq!(text(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(7, 10).input = "=NA()".into();
        sheets[0].ensure_cell(2, 10).input = "=\"\"".into();
        reopened.recalculate();
        assert_eq!(text(&reopened), "甲", "{extension}");

        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        let formula = "OFFSET($A$2,0,0,IFERROR(($J$6),2),1)";
        sheets[0].print.range = formula.into();
        formats::save(&mut reopened, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert_eq!(text(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        let expected = if extension == "xls" {
            "OFFSET($A$2,0,0,IF(ISERROR($J$6),2,$J$6),1)"
        } else {
            formula
        };
        assert_eq!(sheets[0].print.range, expected);
        sheets[0].ensure_cell(6, 10).input = "1".into();
        reopened.recalculate();
        assert_eq!(text(&reopened), "甲", "{extension}");

        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].print.range = "OFFSET($A$2,0,0,IFERROR(2/($J$6-1),2),1)".into();
        formats::save(&mut reopened, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert_eq!(text(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(6, 10).input = "3".into();
        reopened.recalculate();
        assert_eq!(text(&reopened), "甲", "{extension}");

        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(6, 10).input = "=1/0".into();
        sheets[0].print.range = "OFFSET($A$2,0,0,IFERROR(ROUND($J$6+1,0),2),1)".into();
        formats::save(&mut reopened, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert_eq!(text(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(6, 10).input = "0".into();
        reopened.recalculate();
        assert_eq!(text(&reopened), "甲", "{extension}");
    }
}

#[test]
fn subtotal_print_area_distinguishes_filtered_and_manually_hidden_rows() {
    let temp = Temp::new();
    let path = temp.0.join("filtered-subtotal.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    for (row, col, input) in [
        (1, 1, "甲"),
        (2, 1, "乙"),
        (3, 1, "丙"),
        (4, 1, "丁"),
        (9, 10, "件数"),
        (10, 10, "2"),
        (11, 10, "99"),
        (12, 10, "2"),
    ] {
        sheet.ensure_cell(row, col).input = input.into();
    }
    sheet.hidden_rows.extend([11, 12]);
    sheet.print.range = "OFFSET($A$1,0,0,SUBTOTAL(9,$J$10:$J$12),1)".into();
    formats::save(&mut doc, &path).unwrap();

    let mut package = Package::read(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let part = sheets[0].source_part.as_deref().unwrap();
    let mut worksheet = package.get(part).unwrap();
    let mut filter = worksheet.new_child("autoFilter").with("ref", "J9:J12");
    let mut column = filter.new_child("filterColumn").with("colId", "0");
    let mut values = column.new_child("filters");
    values.push(values.new_child("filter").with("val", "2"));
    column.push(values);
    filter.push(column);
    worksheet.push(filter);
    package.put(part, &worksheet);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    let text = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(text(&doc), "甲乙丙丁");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.range = "OFFSET($A$1,0,0,SUBTOTAL(109,$J$10:$J$12),1)".into();
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(text(&formats::open(&path).unwrap()), "甲乙");
}

#[test]
fn subtotal_print_area_uses_visible_rows_in_xlsx_and_xls() {
    let temp = Temp::new();
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("visible-subtotal.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        for (row, col, input) in [
            (1, 1, "甲"),
            (2, 1, "乙"),
            (3, 1, "丙"),
            (10, 10, "3"),
            (11, 10, "非表示"),
            (12, 10, "1"),
            (13, 10, "=SUBTOTAL(103,J10:J12)"),
        ] {
            sheet.ensure_cell(row, col).input = input.into();
        }
        sheet.hidden_rows.insert(11);
        let formula = "OFFSET($A$1,0,0,MIN(SUBTOTAL(102,$J$10:$J$13),SUBTOTAL(103,$J$10:$J$13),SUBTOTAL(109,$J$10:$J$13)),1)";
        sheet.print.range = formula.into();
        doc.recalculate();
        formats::save(&mut doc, &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        let text = |doc: &Document| {
            layout::pages(doc, &mut TextEngine::default())
                .unwrap()
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>()
        };
        assert_eq!(text(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.range, formula);
        sheets[0].hidden_rows.insert(12);
        assert_eq!(text(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].hidden_rows.remove(&12);
        for (mode, expected) in [
            (101, "甲乙"),
            (104, "甲乙丙"),
            (105, "甲"),
            (106, "甲乙丙"),
            (107, "甲"),
            (108, "甲"),
            (110, "甲乙"),
            (111, "甲"),
        ] {
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            sheets[0].print.range =
                format!("OFFSET($A$1,0,0,ROUND(SUBTOTAL({mode},$J$10:$J$13),0),1)");
            formats::save(&mut reopened, &path).unwrap();
            reopened = formats::open(&path).unwrap();
            assert_eq!(text(&reopened), expected, "{extension}, SUBTOTAL({mode})");
        }
    }
}

#[test]
fn offset_print_area_accepts_count_and_a_dimension_cell() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    for (row, column, input) in [
        (1, 1, "12"),
        (2, 1, "'34"),
        (1, 2, "甲"),
        (2, 2, "乙"),
        (1, 3, "=1+1"),
    ] {
        sheet.ensure_cell(row, column).input = input.into();
    }
    sheet.ensure_cell(1, 5).input = "1".into();
    sheet.ensure_cell(1, 8).input = "文字".into();
    sheet.ensure_cell(1, 10).input = "=\"\"".into();
    sheet.ensure_cell(2, 10).input = "対象".into();
    sheet.ensure_cell(1, 11).input = "=TRUE()".into();
    sheet.ensure_cell(2, 11).input = "1".into();
    sheet.ensure_cell(3, 11).input = "文字".into();
    sheet.ensure_cell(1, 12).input = "詳細 (a,b)".into();
    sheet.ensure_cell(1, 13).input = "印刷対象".into();
    sheet.ensure_cell(2, 13).input = "対象外".into();
    sheet.ensure_cell(1, 14).input = "2".into();
    sheet.ensure_cell(2, 14).input = "99".into();
    sheet.ensure_cell(1, 16).input = "50".into();
    sheet.ensure_cell(1, 17).input = "(A,B)".into();
    sheet.print.range = "OFFSET($A$1,IF(AND($E$1>=2,OR(FALSE,NOT($C$1=0)),TRUE(),$K$1:$K$4,$L$1=\"詳細 \"&$Q$1),ROUNDDOWN(INT(($E$1-1)/(4/2)*POWER(2,SIGN(SQRT(ABS(-4))))+9E-1)+MOD(-1,2)*TRUNC(0.98,1),0),0),0,MAX(1,MIN(2,PRODUCT((COUNT($A:$A,$D$1:$D$2)*-2^3^2*3.125e+0)%*50%,COUNTBLANK($J$1:$J$2),COUNTIF($N$1:$N$2,\">=\"&($P$1)+(0))),SUMIF($M$1:$M$2,\"印刷*\",$N$1))),ROUNDUP(ROUND(AVERAGE($C$1:$C$2,$H$1:$H$2),1),0))".into();
    doc.recalculate();
    let markers = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "甲" | "乙") => {
                    Some(glyph.unicode.as_str())
                }
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(markers(&doc), "甲");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 5).input = "2".into();
    doc.recalculate();
    assert_eq!(markers(&doc), "乙");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 5).input = "1".into();
    sheets[0].ensure_cell(1, 4).input = "34".into();
    doc.recalculate();
    assert_eq!(markers(&doc), "甲乙");
    apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    for (extension, expected) in [
        (
            "xlsx",
            "IF(AND($E$2:$E$2>=2,OR(FALSE,NOT($C$2:$C$2=0)),TRUE(),$K$2:$K$5,$L$2:$L$2=\"詳細 \"&$Q$2:$Q$2),ROUNDDOWN(INT(($E$2:$E$2-1)/(4/2)*POWER(2,SIGN(SQRT(ABS(-4))))+9E-1)+MOD(-1,2)*TRUNC(0.98,1),0),0),0,MAX(1,MIN(2,PRODUCT((COUNT($A:$A,$D$2:$D$3)*-2^3^2*3.125e+0)%*50%,COUNTBLANK($J$2:$J$3),COUNTIF($N$2:$N$3,\">=\"&($P$2:$P$2)+(0))),SUMIF($M$2:$M$3,\"印刷*\",$N$2:$N$2))),ROUNDUP(ROUND(AVERAGE($C$2:$C$3,$H$2:$H$3),1),0))",
        ),
        (
            "xls",
            "IF(AND($E$2>=2,OR(FALSE,NOT($C$2=0)),TRUE(),$K$2:$K$5,$L$2=\"詳細 \"&$Q$2),ROUNDDOWN(INT(($E$2-1)/(4/2)*POWER(2,SIGN(SQRT(ABS(-4))))+0.9)+MOD(-1,2)*TRUNC(0.98,1),0),0),0,MAX(1,MIN(2,PRODUCT((COUNT($A:$A,$D$2:$D$3)*-2^3^2*3.125)%*50%,COUNTBLANK($J$2:$J$3),COUNTIF($N$2:$N$3,\">=\"&$P$2+0)),SUMIF($M$2:$M$3,\"印刷*\",$N$2))),ROUNDUP(ROUND(AVERAGE($C$2:$C$3,$H$2:$H$3),1),0))",
        ),
    ] {
        let path = temp.0.join(format!("offset-count.{extension}"));
        formats::save(&mut doc.clone(), &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert_eq!(markers(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        assert!(
            sheets[0].print.range.ends_with(expected),
            "{}",
            sheets[0].print.range
        );
        sheets[0].ensure_cell(2, 5).input = "2".into();
        reopened.recalculate();
        assert_eq!(markers(&reopened), "乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 17).input = "(C,D)".into();
        reopened.recalculate();
        assert_eq!(markers(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 13).input = "対象外".into();
        reopened.recalculate();
        assert_eq!(markers(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 13).input = "印刷対象".into();
        sheets[0].ensure_cell(2, 16).input = "100".into();
        reopened.recalculate();
        assert_eq!(markers(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 16).input = "50".into();
        sheets[0].ensure_cell(2, 14).input = "1".into();
        reopened.recalculate();
        assert_eq!(markers(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(2, 14).input = "2".into();
        sheets[0].ensure_cell(2, 17).input = "(A,B)".into();
        sheets[0].ensure_cell(2, 11).input = "=FALSE()".into();
        reopened.recalculate();
        assert_eq!(markers(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 3).input = "-1.5".into();
        reopened.recalculate();
        assert_eq!(markers(&reopened), "", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].print.range = "OFFSET($A$2,0,0,COUNT($A:$A,$D:$D),2)".into();
        apply(&mut reopened, 0, Axis::Column, Action::Delete, 4, 1).unwrap();
        formats::save(&mut reopened, &path).unwrap();
        assert_eq!(markers(&formats::open(&path).unwrap()), "甲", "{extension}");
    }
}

#[test]
fn index_print_area_tracks_its_endpoint_and_survives_structural_edits() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(2, 1).input = "一".into();
    sheet.ensure_cell(2, 2).input = "甲".into();
    sheet.ensure_cell(3, 2).input = "乙".into();
    let formula = "$A$2:INDEX($B$2:$B$20,COUNTA($A$2:$A$20))";
    sheet.print.range = formula.into();
    doc.recalculate();
    let marks = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "甲" | "乙") => {
                    Some(glyph.unicode.as_str())
                }
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(marks(&doc), "甲");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 4).input = "終点・旧".into();
    sheets[0].ensure_cell(3, 4).input = "終点・新".into();
    sheets[0].print.range = "$A$2:INDEX($B$2:$B$20,MATCH(\"終点*\",$D$2:$D$20,0))".into();
    doc.recalculate();
    assert_eq!(marks(&doc), "甲");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 4).input = "途中".into();
    doc.recalculate();
    assert_eq!(marks(&doc), "甲乙");
    apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    for extension in ["xlsx", "xls"] {
        let path = temp.0.join(format!("index-print-area.{extension}"));
        formats::save(&mut doc.clone(), &path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert_eq!(marks(&reopened), "甲乙");
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].print.range,
            "$A$3:INDEX($B$3:$B$21,MATCH(\"終点*\",$D$3:$D$21,0))"
        );
        for (values, mode, threshold) in [(["10", "20"], "", "20"), (["20", "10"], ",-1", "10")] {
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            let sheet = &mut sheets[0];
            sheet.ensure_cell(3, 4).input = values[0].into();
            sheet.ensure_cell(4, 4).input = values[1].into();
            sheet.ensure_cell(3, 6).input = "15".into();
            let formula = format!("$A$3:INDEX($B$3:$B$4,MATCH($F$3,$D$3:$D$4{mode}))");
            sheet.print.range = formula.clone();
            formats::save(&mut reopened, &path).unwrap();
            reopened = formats::open(&path).unwrap();
            assert_eq!(marks(&reopened), "甲", "{extension}, {mode}");
            let Content::Sheets(sheets) = &mut reopened.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.range, formula);
            sheets[0].ensure_cell(3, 6).input = threshold.into();
            reopened.recalculate();
            assert_eq!(marks(&reopened), "甲乙", "{extension}, {mode}");
        }
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        let formula = "$A$3:INDEX($B$3:$B$4,_xlfn.IFNA(MATCH(\"終点\",$D$3:$D$4,0)+1,1))";
        sheets[0].print.range = formula.into();
        formats::save(&mut reopened, &path).unwrap();
        reopened = formats::open(&path).unwrap();
        assert_eq!(marks(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        let expected = if extension == "xls" {
            "$A$3:INDEX($B$3:$B$4,IF(ISNA(MATCH(\"終点\",$D$3:$D$4,0)+1),1,MATCH(\"終点\",$D$3:$D$4,0)+1))"
        } else {
            formula
        };
        assert_eq!(sheets[0].print.range, expected);
        sheets[0].ensure_cell(3, 4).input = "終点".into();
        reopened.recalculate();
        assert_eq!(marks(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(3, 7).input = "2".into();
        sheets[0].ensure_cell(4, 7).input = "1".into();
        sheets[0].print.range =
            "OFFSET($A$3,0,0,INDEX($G$3:$G$4,MATCH(\"終点\",$D$3:$D$4,0)),2)".into();
        reopened.recalculate();
        assert_eq!(
            marks(&reopened),
            "甲乙",
            "before row insertion, {extension}"
        );
        apply(&mut reopened, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
        assert_eq!(marks(&reopened), "甲乙", "after row insertion, {extension}");
        formats::save(&mut reopened, &path).unwrap();
        reopened = formats::open(&path).unwrap();
        let printed = marks(&reopened);
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        assert_eq!(printed, "甲乙", "{extension}: {}", sheets[0].print.range);
        assert!(sheets[0].print.range.contains("INDEX($G$4:$G$5,MATCH"));
        sheets[0].ensure_cell(4, 7).input = "1".into();
        reopened.recalculate();
        assert_eq!(marks(&reopened), "甲", "{extension}");

        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 6).input = "3".into();
        sheets[0].print.range = "OFFSET($A$4,0,0,MIN(IFERROR(INDEX($G$4:$G$5,$F$4),2),_xlfn.IFNA(INDEX($G$4:$G$5,MATCH(\"新しい終点\",$D$4:$D$5,0)),2)),2)".into();
        formats::save(&mut reopened, &path).unwrap();
        reopened = formats::open(&path).unwrap();
        assert_eq!(marks(&reopened), "甲乙", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 6).input = "1".into();
        reopened.recalculate();
        assert_eq!(marks(&reopened), "甲", "{extension}");
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].ensure_cell(4, 6).input = "3".into();
        sheets[0].ensure_cell(4, 4).input = "新しい終点".into();
        reopened.recalculate();
        assert_eq!(marks(&reopened), "甲", "{extension}");
    }
}

#[test]
fn index_print_area_accepts_an_omitted_row_for_a_single_row_reference() {
    let temp = Temp::new();
    for extension in ["xlsx", "xls"] {
        verify_index_print_area_for_single_row(&temp.0.join(format!("index-column.{extension}")));
    }
}

fn verify_index_print_area_for_single_row(path: &std::path::Path) {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 2).input = "甲".into();
    sheet.ensure_cell(1, 3).input = "乙".into();
    sheet.ensure_cell(2, 1).input = "2".into();
    sheet.print.range = "$A$1:INDEX($A$1:$D$1,,$A$2)".into();
    doc.recalculate();
    formats::save(&mut doc, path).unwrap();
    let mut doc = formats::open(path).unwrap();
    let printed = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(printed(&doc), "甲");
    let mut invalid = doc.clone();
    let Content::Sheets(sheets) = &mut invalid.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 1).input = "-1".into();
    invalid.recalculate();
    let error = layout::pages(&invalid, &mut TextEngine::default())
        .err()
        .unwrap();
    assert!(error.contains("INDEX"), "{error}");
    let Content::Sheets(sheets) = &mut invalid.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 1).input = "0".into();
    invalid.recalculate();
    assert_eq!(printed(&invalid), "甲乙");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 1).input = "3".into();
    doc.recalculate();
    assert_eq!(printed(&doc), "甲乙");
    wxele::sheet_edit::apply(
        &mut doc,
        0,
        wxele::sheet_edit::Axis::Column,
        wxele::sheet_edit::Action::Insert,
        1,
        1,
    )
    .unwrap();
    formats::save(&mut doc, path).unwrap();
    let mut doc = formats::open(path).unwrap();
    assert_eq!(printed(&doc), "甲乙");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(3, 4).input = "丙".into();
    sheets[0].ensure_cell(3, 5).input = "丁".into();
    sheets[0].print.range = "$B$1:INDEX($C$1:$E$3,0,2,1)".into();
    doc.recalculate();
    formats::save(&mut doc, path).unwrap();
    let doc = formats::open(path).unwrap();
    assert_eq!(printed(&doc), "甲乙3丙");
}

#[test]
fn index_print_area_selects_from_disjoint_references() {
    let temp = Temp::new();
    for extension in ["xlsx", "xls"] {
        verify_index_print_area_with_multiple_references(
            &temp.0.join(format!("index-areas.{extension}")),
        );
    }
}

fn verify_index_print_area_with_multiple_references(path: &std::path::Path) {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 2).input = "甲".into();
    sheet.ensure_cell(1, 4).input = "乙".into();
    sheet.ensure_cell(2, 1).input = "1".into();
    sheet.print.range = "$A$1:INDEX(($B:$B,$D:$D),1,1,$A$2)".into();
    doc.recalculate();
    formats::save(&mut doc, path).unwrap();
    let mut doc = formats::open(path).unwrap();
    let printed = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(printed(&doc), "甲");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 1).input = "2".into();
    doc.recalculate();
    assert_eq!(printed(&doc), "甲乙");
    use wxele::sheet_edit::{Action, Axis, apply};
    apply(&mut doc, 0, Axis::Column, Action::Insert, 3, 1).unwrap();
    formats::save(&mut doc, path).unwrap();
    let reopened = formats::open(path).unwrap();
    assert_eq!(printed(&reopened), "甲乙");
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert!(sheets[0].print.range.contains("($B:$B,$E:$E)"));
    let mut doc = reopened;
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.range = "$A$1:INDEX(($B:$B,$E:$E),1,1,1+1)".into();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    formats::save(&mut doc, path).unwrap();
    let reopened = formats::open(path).unwrap();
    assert_eq!(printed(&reopened), "乙");
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.range, "$A$1:INDEX($D:$D,1,1,1)");
}

#[test]
fn offset_print_area_moves_entire_rows_and_columns_in_both_formats() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "甲".into();
    sheet.ensure_cell(1, 2).input = "乙".into();
    sheet.ensure_cell(2, 1).input = "丙".into();
    for (formula, expected) in [("OFFSET($A:$A,0,1)", "乙"), ("OFFSET($1:$1,1,0)", "丙")] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].print.range = format!("  = {formula}  ");
        for extension in ["xlsx", "xls"] {
            let path = temp.0.join(format!("offset-axis.{extension}"));
            formats::save(&mut doc.clone(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].print.range, formula, "{extension}");
            let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
            let printed: String = pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(printed, expected, "{formula} in {extension}");
        }
    }
}

#[test]
fn xls_offset_print_area_survives_save_and_expands_with_current_data() {
    let temp = Temp::new();
    let path = temp.0.join("dynamic-print-area.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).input = "甲".into();
    sheet.ensure_cell(2, 2).input = "乙".into();
    sheet.ensure_cell(1, 4).input = "丁".into();
    sheet.ensure_cell(1, 5).input = "戊".into();
    sheet.print.range =
        "OFFSET($A$1,0,0,COUNTA($A:$A,$8:$8)-2+2,2),A1:A1,D:D,$E$1:INDEX($E:$E,COUNTA($D:$D)+2-2)"
            .into();
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let print_text = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(print_text(&doc), "甲丁戊");
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert!(sheets[0].print.range.starts_with("OFFSET("));
    assert_eq!(
        sheets[0].print.range,
        "OFFSET($A$1,0,0,COUNTA($A:$A,$8:$8)-2+2,2),$A$1,D:D,$E$1:INDEX($E:$E,COUNTA($D:$D)+2-2)"
    );
    sheets[0].ensure_cell(2, 1).input = "丙".into();
    doc.recalculate();
    assert_eq!(print_text(&doc), "甲丙乙丁戊");
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(print_text(&formats::open(&path).unwrap()), "甲丙乙丁戊");
}

#[test]
fn xls_print_area_resolves_named_ranges_and_keeps_the_layout_on_conversion() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let temp = Temp::new();
    let path = temp.0.join("named-print-area.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 1).input = "印刷する".into();
    sheets[0].ensure_cell(1, 2).input = "範囲外".into();
    sheets[0].print.range = "A1".into();
    formats::save(&mut doc, &path).unwrap();
    {
        let mut compound = cfb::open_rw(&path).unwrap();
        let mut stream = compound.open_stream("/Workbook").unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        let mut pos = 0;
        let mut bound = None;
        loop {
            let kind = u16::from_le_bytes(bytes[pos..pos + 2].try_into().unwrap());
            let len = u16::from_le_bytes(bytes[pos + 2..pos + 4].try_into().unwrap()) as usize;
            assert_ne!(kind, 0x0a);
            if kind == 0x85 {
                bound = Some(pos + 4);
            }
            if kind == 0x18 {
                let mut replacement = Vec::new();
                let region = [
                    0x29, 21, 0, // PtgMemFunc
                    0x24, 0, 0, 0, 0, // A1
                    0x24, 0, 0, 1, 0,    // B1
                    0x11, // A1:B1
                    0x25, 0, 0, 1, 0, 0, 0, 0, 0,    // A1:A2
                    0x0f, // Intersection
                ];
                for (flags, name, formula) in [
                    (0x20u16, &b"\x06"[..], &[0x23, 2, 0, 0, 0][..]),
                    (0, &b"Alias"[..], &[0x23, 3, 0, 0, 0][..]),
                    (0, &b"PrintRegion"[..], &region[..]),
                ] {
                    let mut data = vec![0; 15];
                    data[..2].copy_from_slice(&flags.to_le_bytes());
                    data[3] = name.len() as u8;
                    data[4..6].copy_from_slice(&(formula.len() as u16).to_le_bytes());
                    data[8..10].copy_from_slice(&1u16.to_le_bytes());
                    data.extend_from_slice(name);
                    data.extend_from_slice(formula);
                    replacement.extend(0x18u16.to_le_bytes());
                    replacement.extend((data.len() as u16).to_le_bytes());
                    replacement.extend(data);
                }
                let end = pos + 4 + len;
                bytes.splice(pos..end, replacement.iter().copied());
                let bound = bound
                    .or_else(|| {
                        let mut next = pos + replacement.len();
                        while bytes[next..next + 2] != [0x0a, 0] {
                            if bytes[next..next + 2] == [0x85, 0] {
                                return Some(next + 4);
                            }
                            next += 4 + u16::from_le_bytes(
                                bytes[next + 2..next + 4].try_into().unwrap(),
                            ) as usize;
                        }
                        None
                    })
                    .unwrap();
                let offset = u32::from_le_bytes(bytes[bound..bound + 4].try_into().unwrap());
                let offset = offset + (replacement.len() - (4 + len)) as u32;
                bytes[bound..bound + 4].copy_from_slice(&offset.to_le_bytes());
                break;
            }
            pos += 4 + len;
        }
        stream.seek(SeekFrom::Start(0)).unwrap();
        stream.write_all(&bytes).unwrap();
    }
    let mut doc = formats::open(&path).unwrap();
    let converted = temp.0.join("named-print-area.xlsx");
    formats::save(&mut doc, &path).unwrap();
    formats::save(&mut doc, &converted).unwrap();
    for file in [path, converted] {
        let doc = formats::open(&file).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let text: String = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "印刷する");
    }
}

#[test]
fn xls_with_an_unsupported_print_formula_opens_without_guessing_or_overwriting() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let temp = Temp::new();
    let path = temp.0.join("unsupported-print-area.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 1).input = "残る内容".into();
    sheets[0].print.range = "A1:A1".into();
    formats::save(&mut doc, &path).unwrap();
    {
        let mut compound = cfb::open_rw(&path).unwrap();
        let mut stream = compound.open_stream("/Workbook").unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        let mut pos = 0;
        loop {
            let kind = u16::from_le_bytes(bytes[pos..pos + 2].try_into().unwrap());
            let length = u16::from_le_bytes(bytes[pos + 2..pos + 4].try_into().unwrap()) as usize;
            assert_ne!(kind, 0x0a);
            if kind == 0x18 {
                let formula = pos + 4 + 16;
                bytes[formula..pos + 4 + length].fill(0x16);
                break;
            }
            pos += 4 + length;
        }
        stream.seek(SeekFrom::Start(0)).unwrap();
        stream.write_all(&bytes).unwrap();
    }
    let original = std::fs::read(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cells["A1"].input, "残る内容");
    assert!(sheets[0].print.unsupported_legacy_print_range.is_some());
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
    assert!(formats::save(&mut doc, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(formats::save(&mut doc, &temp.0.join("unsupported.xlsx")).is_err());
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.unsupported_legacy_print_range = None;
    sheets[0].print.range = "A1:A1".into();
    formats::save(&mut doc, &path).unwrap();
    assert!(layout::pages(&formats::open(&path).unwrap(), &mut TextEngine::default()).is_ok());
}

#[test]
fn unsupported_source_print_areas_are_not_silently_dropped() {
    let t = Temp::new();
    let path = t.0.join("unsupported-source-areas.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let mut book = pkg.get("xl/workbook.xml").unwrap();
    let mut names = Element::new("definedNames");
    names.push(
        Element::value("definedName", "'Sheet1'!$A$1:$B$2,'Sheet1'!NamedRegion")
            .with("name", "_xlnm.Print_Area")
            .with("localSheetId", "0"),
    );
    book.remove("definedNames");
    book.push(names);
    pkg.put("xl/workbook.xml", &book);
    pkg.write(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &doc.content else {
        panic!()
    };
    assert_eq!(ss[0].print.range, "A1:B2,'Sheet1'!NamedRegion");
    assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
    assert!(formats::save(&mut doc, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
#[test]
fn xlsx_recalculates_workbook_and_sheet_scoped_range_names() {
    let temp = Temp::new();
    let path = temp.0.join("named-calculation.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].name = "売上".into();
    sheets.push(Sheet::new("支店"));
    for (sheet, values) in sheets.iter_mut().zip([["7", "11"], ["4", "6"]]) {
        for (row, value) in values.into_iter().enumerate() {
            sheet.ensure_cell(row as u32 + 1, 1).input = value.into();
        }
        sheet.ensure_cell(1, 2).input = "=SUM(totalamount)".into();
    }
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut names = book.new_child("definedNames");
    names.push(
        names
            .value_child("definedName", "'売上'!$A$1:$A$2")
            .with("name", "Amount"),
    );
    names.push(
        names
            .value_child("definedName", "='支店'!$A$1:$A$2")
            .with("name", "Amount")
            .with("localSheetId", "1"),
    );
    names.push(
        names
            .value_child("definedName", "IntermediateAmount")
            .with("name", "TotalAmount"),
    );
    names.push(
        names
            .value_child("definedName", "Amount")
            .with("name", "IntermediateAmount"),
    );
    names.push(
        names
            .value_child("definedName", "Amount")
            .with("name", "TotalAmount")
            .with("localSheetId", "1"),
    );
    names.push(
        names
            .value_child("definedName", "'売上'!$1:$2")
            .with("name", "TitleRows"),
    );
    names.push(
        names
            .value_child("definedName", "TitleRows")
            .with("name", "_xlnm.Print_Titles")
            .with("localSheetId", "0"),
    );
    names.push(
        names
            .value_child("definedName", "Amount,DynamicRows,'売上'!$B$1:$B$2")
            .with("name", "_xlnm.Print_Area")
            .with("localSheetId", "0"),
    );
    names.push(
        names
            .value_child(
                "definedName",
                "OFFSET('売上'!$A$2,0,0,COUNTA('売上'!$A$2:$A$2),1)",
            )
            .with("name", "DynamicRows"),
    );
    book.push(names);
    package.put("xl/workbook.xml", &book);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cell(1, 2).unwrap().number(), Some(18.));
    assert_eq!(sheets[1].cell(1, 2).unwrap().number(), Some(10.));
    use wxele::sheet_edit::{self, Action, Axis};
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 1).input = "3".into();
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].cell(1, 2).unwrap().number(), Some(21.));
    assert_eq!(sheets[1].cell(1, 2).unwrap().number(), Some(10.));
    assert_eq!(sheets[0].print.repeat_rows, "1:3");
    assert_eq!(sheets[0].print.range, "Amount,DynamicRows,B1:B3");
    let book = Package::read(&path)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    let dynamic_rows = book
        .child("definedNames")
        .unwrap()
        .elements()
        .find(|name| name.attr("name") == Some("DynamicRows"))
        .unwrap()
        .text();
    assert_eq!(
        dynamic_rows,
        "OFFSET('売上'!$A$3:$A$3,0,0,COUNTA('売上'!$A$3:$A$3),1)"
    );
    assert!(layout::pages(&reopened, &mut TextEngine::default()).is_ok());
    assert_eq!(
        sheets[0].print.print_title_formula.as_deref(),
        Some("TitleRows")
    );
    sheet_edit::apply(&mut reopened, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].cell(1, 2).unwrap().number(), Some(18.));
    assert_eq!(sheets[0].print.repeat_rows, "1:2");
    assert!(sheets[0].print.range.contains("$B$1:$B$2"));
}

#[test]
fn deleting_a_named_range_keeps_the_name_and_returns_ref_error() {
    use wxele::sheet_edit::{self, Action, Axis};
    let temp = Temp::new();
    let path = temp.0.join("deleted-name.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 1).input = "7".into();
    sheets[0].ensure_cell(1, 2).input = "=SUM(RemovedRange)".into();
    sheets[0].ensure_cell(3, 4).input = "first".into();
    sheets[0].ensure_cell(1, 5).input = "second".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut names = book.new_child("definedNames");
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$A$2")
            .with("name", "RemovedRange"),
    );
    names.push(
        names
            .value_child("definedName", "RemovedRange")
            .with("name", "RemovedAlias"),
    );
    for (name, formula) in [
        ("KeptRange", "'Sheet1'!$E$1"),
        ("MixedRange", "'Sheet1'!$A$2,'Sheet1'!$D$3,KeptRange"),
        ("MixedAlias", "MixedRange"),
    ] {
        names.push(names.value_child("definedName", formula).with("name", name));
    }
    names.push(
        names
            .value_child("definedName", "RemovedAlias,'Sheet1'!$B$1:$B$1")
            .with("name", "_xlnm.Print_Area")
            .with("localSheetId", "0"),
    );
    book.push(names);
    package.put("xl/workbook.xml", &book);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let mut all_deleted = doc.clone();
    let Content::Sheets(sheets) = &mut all_deleted.content else {
        panic!()
    };
    sheets[0].print.range = "RemovedAlias,A2".into();
    let error =
        sheet_edit::apply(&mut all_deleted, 0, Axis::Row, Action::Delete, 2, 1).unwrap_err();
    assert!(
        error.contains("指定した印刷範囲がすべて削除されます"),
        "{error}"
    );
    let Content::Sheets(sheets) = &all_deleted.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.range, "RemovedAlias,A2");
    assert_eq!(sheets[0].cell(2, 1).unwrap().input, "7");

    let mut partially_deleted = doc.clone();
    let Content::Sheets(sheets) = &mut partially_deleted.content else {
        panic!()
    };
    sheets[0].print.range = "C2,MixedAlias".into();
    sheet_edit::apply(&mut partially_deleted, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    let partial_path = temp.0.join("partial-name.xlsx");
    for save in [true, false] {
        let pages = layout::pages(&partially_deleted, &mut TextEngine::default()).unwrap();
        let labels = pages
            .iter()
            .map(|page| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        assert_eq!(labels, ["first", "second"]);
        if save {
            formats::save(&mut partially_deleted, &partial_path).unwrap();
            partially_deleted = formats::open(&partial_path).unwrap();
        }
    }
    let partial_book = Package::read(&partial_path)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    let names = partial_book.child("definedNames").unwrap();
    for (name, formula) in [
        ("MixedRange", "#REF!,'Sheet1'!$D$2,KeptRange"),
        ("_xlnm.Print_Area", "'Sheet1'!$D$2:$D$2,KeptRange"),
    ] {
        assert_eq!(
            names
                .elements()
                .find(|entry| entry.attr("name") == Some(name))
                .unwrap()
                .text(),
            formula
        );
    }

    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    sheet_edit::apply(&mut reopened, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let cell = sheets[0].cell(1, 3).unwrap();
    assert_eq!(sheets[0].print.range, "C1:C1");
    assert!(cell.input.to_lowercase().contains("removedrange"));
    assert_eq!(cell.value, "#REF!");
    let book = Package::read(&path)
        .unwrap()
        .get("xl/workbook.xml")
        .unwrap();
    assert_eq!(
        book.child("definedNames")
            .unwrap()
            .child("definedName")
            .unwrap()
            .text(),
        "#REF!"
    );
}

#[test]
fn xlsx_table_populates_calculated_columns_when_rows_are_inserted() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("moved-table.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (row, column, value) in [
        (2, 1, "Column1"),
        (2, 2, "Amount"),
        (2, 3, "Calculated"),
        (3, 1, "East"),
        (3, 2, "10"),
        (3, 3, "=B3+SUM(Sales[Amount])"),
        (4, 1, "West"),
        (4, 2, "20"),
        (4, 3, "=B4+SUM(Sales[Amount])"),
        (5, 3, "=SUM(Sales[Amount])+B4"),
        (1, 4, "=SUM(Sales[Calculated])"),
    ] {
        sheets[0].ensure_cell(row, column).input = value.into();
    }
    formats::save(&mut doc, &path).unwrap();
    let opened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &opened.content else {
        panic!()
    };
    let part = sheets[0].source_part.as_deref().unwrap();
    let (dir, file) = part.rsplit_once('/').unwrap();
    let rel = format!("{dir}/_rels/{file}.rels");
    let mut package = Package::read(&path).unwrap();
    let mut worksheet = package.get(part).unwrap();
    worksheet.set(
        "xmlns:r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    );
    let mut parts = worksheet.new_child("tableParts").with("count", "1");
    parts.push(parts.new_child("tablePart").with("r:id", "TableLink"));
    worksheet.push(parts);
    package.put(part, &worksheet);
    package.parts.insert(rel, br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="TableLink" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/sales.xml"/></Relationships>"#.to_vec());
    package.parts.insert("xl/tables/sales.xml".into(), br#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Sales" displayName="Sales" ref="A2:C5" totalsRowCount="1"><autoFilter ref="A2:C4"/><tableColumns count="3"><tableColumn id="1" name="Column1"/><tableColumn id="2" name="Amount"/><tableColumn id="3" name="Calculated" totalsRowFunction="custom"><calculatedColumnFormula>B3+SUM(Sales[Amount])</calculatedColumnFormula><totalsRowFormula>SUM(Sales[Amount])+B4</totalsRowFormula></tableColumn></tableColumns></table>"#.to_vec());
    let mut types = package.get("[Content_Types].xml").unwrap();
    types.push(
        types
            .new_child("Override")
            .with("PartName", "/xl/tables/sales.xml")
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml",
            ),
    );
    package.put("[Content_Types].xml", &types);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 3, 1).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(3, 2).input = "7".into();
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let table = Package::read(&path)
        .unwrap()
        .get("xl/tables/sales.xml")
        .unwrap();
    assert_eq!(table.attr("ref"), Some("A2:C6"));
    assert_eq!(
        table.child("autoFilter").unwrap().attr("ref"),
        Some("A2:C5")
    );
    let total = table
        .child("tableColumns")
        .unwrap()
        .elements()
        .find_map(|column| column.child("totalsRowFormula"))
        .unwrap();
    assert_eq!(total.text(), "SUM(Sales[Amount])+B5");
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].cell(3, 3).unwrap().input,
        "=B3+SUM(Sales[Amount])"
    );
    assert_eq!(sheets[0].cell(3, 3).unwrap().number(), Some(44.));
    assert_eq!(
        sheets[0].cell(4, 3).unwrap().input,
        "=B4+SUM(Sales[Amount])"
    );
    assert_eq!(
        sheets[0].cell(1, 4).unwrap().input,
        "=SUM(Sales[Calculated])"
    );
    assert_eq!(sheets[0].cell(1, 4).unwrap().number(), Some(148.));
    assert_eq!(
        sheets[0].cell(6, 3).unwrap().input,
        "=SUM(Sales[Amount])+B5"
    );
    assert_eq!(sheets[0].cell(6, 3).unwrap().number(), Some(57.));
    let mut doc = doc;
    apply(&mut doc, 0, Axis::Column, Action::Insert, 3, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cell(2, 3).unwrap().input, "Column2");
    assert_eq!(sheets[0].cell(3, 4).unwrap().number(), Some(44.));
    assert_eq!(sheets[0].cell(6, 4).unwrap().number(), Some(57.));
    assert_eq!(sheets[0].cell(1, 5).unwrap().number(), Some(148.));
    let table = Package::read(&path)
        .unwrap()
        .get("xl/tables/sales.xml")
        .unwrap();
    assert_eq!(table.attr("ref"), Some("A2:D6"));
    assert_eq!(
        table.child("autoFilter").unwrap().attr("ref"),
        Some("A2:D5")
    );
    let columns = table.child("tableColumns").unwrap();
    assert_eq!(columns.attr("count"), Some("4"));
    assert_eq!(
        columns
            .elements()
            .map(|column| (column.attr("id").unwrap(), column.attr("name").unwrap()))
            .collect::<Vec<_>>(),
        [
            ("1", "Column1"),
            ("2", "Amount"),
            ("4", "Column2"),
            ("3", "Calculated")
        ]
    );

    let mut doc = doc;
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 6).input = "=SUM(Sales[Amount])".into();
    sheets[0].ensure_cell(1, 7).input = "=SUM(Sales[[#Data],[Amount]:[Column2]])".into();
    sheets[0].ensure_cell(3, 3).input = "6".into();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].cell(1, 5).unwrap().input, "=SUM(#REF!)");
    assert_eq!(sheets[0].cell(1, 5).unwrap().value, "#REF!");
    assert_eq!(
        sheets[0].cell(1, 6).unwrap().input,
        "=SUM(Sales[[#Data],[Column2]:[Column2]])"
    );
    assert_eq!(sheets[0].cell(1, 6).unwrap().number(), Some(6.));
    assert_eq!(sheets[0].cell(3, 3).unwrap().value, "#REF!");
    let table = Package::read(&path)
        .unwrap()
        .get("xl/tables/sales.xml")
        .unwrap();
    assert_eq!(table.attr("ref"), Some("A2:C6"));
    let columns = table.child("tableColumns").unwrap();
    assert_eq!(columns.attr("count"), Some("3"));
    assert_eq!(
        columns
            .elements()
            .map(|node| node.attr("name").unwrap())
            .collect::<Vec<_>>(),
        ["Column1", "Column2", "Calculated"]
    );
    let mut doc = doc;
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 7).input = "=SUM(Sales)".into();
    sheets[0].ensure_cell(1, 8).input = "=SUM(Sales[#All])".into();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 1, 3).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    for column in [3, 4, 5] {
        let cell = sheets[0].cell(1, column).unwrap();
        assert_eq!(cell.input, "=SUM(#REF!)");
        assert_eq!(cell.value, "#REF!");
    }
    let package = Package::read(&path).unwrap();
    assert!(!package.parts.contains_key("xl/tables/sales.xml"));
    assert!(package.get(part).unwrap().child("tableParts").is_none());
    assert!(
        !package
            .get("[Content_Types].xml")
            .unwrap()
            .elements()
            .any(|node| node.attr("PartName") == Some("/xl/tables/sales.xml"))
    );
    assert!(
        !package
            .get(&format!("{dir}/_rels/{file}.rels"))
            .unwrap()
            .elements()
            .any(|node| node.attr("Id") == Some("TableLink"))
    );
}

#[test]
fn xlsx_outline_metadata_moves_and_is_inherited_inside_groups() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("moved-outline.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let opened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &opened.content else {
        panic!()
    };
    let part = sheets[0].source_part.as_deref().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut sheet = package.get(part).unwrap();
    let mut cols = sheet.new_child("cols");
    cols.push(
        cols.new_child("col")
            .with("min", "2")
            .with("max", "3")
            .with("outlineLevel", "1")
            .with("hidden", "1"),
    );
    cols.push(
        cols.new_child("col")
            .with("min", "4")
            .with("max", "4")
            .with("collapsed", "1"),
    );
    sheet.push(cols);
    let data = sheet.child_mut("sheetData").unwrap();
    data.push(
        data.new_child("row")
            .with("r", "2")
            .with("outlineLevel", "1")
            .with("hidden", "1"),
    );
    data.push(
        data.new_child("row")
            .with("r", "3")
            .with("outlineLevel", "1")
            .with("hidden", "1"),
    );
    data.push(data.new_child("row").with("r", "4").with("collapsed", "1"));
    package.put(part, &sheet);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 4, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 3, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert!(sheets[0].row_hidden(3));
    assert!(sheets[0].row_hidden(4));
    assert!(sheets[0].row_hidden(5));
    assert!(!sheets[0].row_hidden(2));
    assert_eq!(
        sheets[0].hidden_columns.iter().copied().collect::<Vec<_>>(),
        [2, 3, 4]
    );
    let sheet = Package::read(&path).unwrap().get(part).unwrap();
    for (container, index, attrs) in [
        (
            "sheetData",
            "r",
            &[
                ("3", "outlineLevel"),
                ("4", "outlineLevel"),
                ("5", "outlineLevel"),
                ("6", "collapsed"),
            ][..],
        ),
        (
            "cols",
            "min",
            &[
                ("2", "outlineLevel"),
                ("3", "outlineLevel"),
                ("4", "outlineLevel"),
                ("5", "collapsed"),
            ][..],
        ),
    ] {
        let actual = sheet.child(container).unwrap();
        for (number, attribute) in attrs {
            let element = actual
                .elements()
                .find(|element| element.attr(index) == Some(*number))
                .unwrap();
            assert_eq!(element.attr(attribute), Some("1"));
        }
    }
}

#[test]
fn xlsx_data_validation_ranges_and_formulas_follow_row_insertion() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("moved-validation.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets.push(Sheet::new("Other"));
    formats::save(&mut doc, &path).unwrap();
    let opened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &opened.content else {
        panic!()
    };
    let mut package = Package::read(&path).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut names = book.new_child("definedNames");
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$A$2:$A$4")
            .with("name", "LocalChoices")
            .with("localSheetId", "0"),
    );
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$E$2:$E$4")
            .with("name", "GlobalChoices"),
    );
    book.push(names);
    package.put("xl/workbook.xml", &book);
    for (model, sqref, formula) in [
        (&sheets[0], "B2:B4 D3", "A2>0"),
        (&sheets[1], "C1", "Sheet1!$A$2>0"),
    ] {
        let part = model.source_part.as_deref().unwrap();
        let mut sheet = package.get(part).unwrap();
        let mut rules = sheet.new_child("dataValidations").with("count", "2");
        let mut rule = rules
            .new_child("dataValidation")
            .with("type", "custom")
            .with("sqref", sqref)
            .with("errorTitle", "入力エラー");
        rule.push(rule.value_child("formula1", formula));
        rules.push(rule);
        let name = if model.name == "Sheet1" {
            "LocalChoices"
        } else {
            "GlobalChoices"
        };
        let mut list = rules
            .new_child("dataValidation")
            .with("type", "list")
            .with("sqref", "F2");
        list.push(list.value_child("formula1", name));
        rules.push(list);
        sheet.push(rules);
        package.put(part, &sheet);
    }
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    for (model, sqref, formula) in [
        (&sheets[0], "B3:B5 D4", "A3>0"),
        (&sheets[1], "C1", "Sheet1!$A$3>0"),
    ] {
        let sheet = package.get(model.source_part.as_deref().unwrap()).unwrap();
        let rules = sheet.child("dataValidations").unwrap();
        let rule = rules.child("dataValidation").unwrap();
        assert_eq!(rules.attr("count"), Some("2"));
        assert_eq!(rule.attr("sqref"), Some(sqref));
        assert_eq!(rule.attr("errorTitle"), Some("入力エラー"));
        assert_eq!(rule.child("formula1").unwrap().text(), formula);
        let list = rules
            .elements()
            .find(|rule| rule.attr("type") == Some("list"))
            .unwrap();
        let (range, name) = if model.name == "Sheet1" {
            ("F3", "LocalChoices")
        } else {
            ("F2", "GlobalChoices")
        };
        assert_eq!(list.attr("sqref"), Some(range));
        assert_eq!(list.child("formula1").unwrap().text(), name);
    }
    let book = package.get("xl/workbook.xml").unwrap();
    let names = book.child("definedNames").unwrap();
    for (name, formula) in [
        ("LocalChoices", "'Sheet1'!$A$3:$A$5"),
        ("GlobalChoices", "'Sheet1'!$E$3:$E$5"),
    ] {
        assert_eq!(
            names
                .elements()
                .find(|entry| entry.attr("name") == Some(name))
                .unwrap()
                .text(),
            formula
        );
    }
}

#[test]
fn xlsx_worksheet_links_follow_source_and_destination_edits() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("moved-links.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].name = "売'上".into();
    sheets.push(Sheet::new("目次"));
    formats::save(&mut doc, &path).unwrap();
    let opened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &opened.content else {
        panic!()
    };
    let mut package = Package::read(&path).unwrap();
    let mut relationship_part = String::new();
    for (model, entries) in [
        (&sheets[0], &[("B2", "C3"), ("A2", "'目次'!A1")][..]),
        (
            &sheets[1],
            &[("A1", "'売''上'!C3"), ("B1", "'売''上'!A2")][..],
        ),
    ] {
        let part = model.source_part.as_deref().unwrap();
        let mut sheet = package.get(part).unwrap();
        sheet.set(
            "xmlns:r",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        );
        let mut links = sheet.new_child("hyperlinks");
        for (reference, location) in entries {
            links.push(
                links
                    .new_child("hyperlink")
                    .with("ref", reference)
                    .with("location", location),
            );
        }
        if model.name == "目次" {
            for (cell, id) in [("C1", "Internal"), ("D1", "Deleted"), ("E1", "External")] {
                links.push(
                    links
                        .new_child("hyperlink")
                        .with("ref", cell)
                        .with("r:id", id),
                );
            }
            let (dir, file) = part.rsplit_once('/').unwrap();
            relationship_part = format!("{dir}/_rels/{file}.rels");
            package.parts.insert(relationship_part.clone(), br##"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="Internal" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="#'%E5%A3%B2''%E4%B8%8A'!C3"/><Relationship Id="Deleted" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="#'%E5%A3%B2''%E4%B8%8A'!A2"/><Relationship Id="External" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/book.xlsx#C3" TargetMode="External"/></Relationships>"##.to_vec());
        }
        sheet.push(links);
        package.put(part, &sheet);
    }
    package.write(&path).unwrap();

    {
        let mut cut = formats::open(&path).unwrap();
        wxele::sheet_clipboard::move_range(&mut cut, 0, (2, 1, 3, 3), (4, 4)).unwrap();
        let output = temp.0.join("cut-links.xlsx");
        formats::save(&mut cut, &output).unwrap();
        let package = Package::read(&output).unwrap();
        let source = package
            .get(sheets[0].source_part.as_deref().unwrap())
            .unwrap();
        let links = source.child("hyperlinks").unwrap();
        assert!(
            links
                .elements()
                .any(|link| link.attr("ref") == Some("E4") && link.attr("location") == Some("F5"))
        );
        assert!(links.elements().any(
            |link| link.attr("ref") == Some("D4") && link.attr("location") == Some("'目次'!A1")
        ));
        let other = package
            .get(sheets[1].source_part.as_deref().unwrap())
            .unwrap();
        assert!(
            other
                .child("hyperlinks")
                .unwrap()
                .elements()
                .any(|link| link.attr("ref") == Some("A1")
                    && link.attr("location") == Some("'売''上'!F5"))
        );
        let relationships = package.get(&relationship_part).unwrap();
        let target = |id| {
            relationships
                .elements()
                .find(|link| link.attr("Id") == Some(id))
                .and_then(|link| link.attr("Target"))
        };
        assert_eq!(target("Internal"), Some("#'%E5%A3%B2''%E4%B8%8A'!F5"));
        assert_eq!(
            target("External"),
            Some("https://example.invalid/book.xlsx#C3")
        );
    }
    {
        let mut cut = formats::open(&path).unwrap();
        wxele::sheet_clipboard::move_range_between(&mut cut, 0, 1, (2, 2, 2, 2), (5, 6)).unwrap();
        wxele::sheet_clipboard::move_range_between(&mut cut, 1, 0, (1, 3, 1, 5), (6, 1)).unwrap();
        let output = temp.0.join("cut-links-between-sheets.xlsx");
        formats::save(&mut cut, &output).unwrap();
        let reopened = Package::read(&output).unwrap();
        let source_part = sheets[0].source_part.as_deref().unwrap();
        let target_part = sheets[1].source_part.as_deref().unwrap();
        let source = reopened.get(source_part).unwrap();
        let target = reopened.get(target_part).unwrap();
        assert!(
            target
                .child("hyperlinks")
                .unwrap()
                .elements()
                .any(|link| link.attr("ref") == Some("F5")
                    && link.attr("location") == Some("'売''上'!C3"))
        );
        assert!(
            !source
                .child("hyperlinks")
                .unwrap()
                .elements()
                .any(|link| link.attr("ref") == Some("B2"))
        );
        let (directory, basename) = source_part.rsplit_once('/').unwrap();
        let relationships = reopened
            .get(&format!("{directory}/_rels/{basename}.rels"))
            .unwrap();
        for (cell, url) in [
            ("A6", "#'%E5%A3%B2''%E4%B8%8A'!C3"),
            ("C6", "https://example.invalid/book.xlsx#C3"),
        ] {
            let link = source
                .child("hyperlinks")
                .unwrap()
                .elements()
                .find(|link| link.attr("ref") == Some(cell))
                .unwrap();
            let id = link.attr("r:id").unwrap();
            assert!(
                relationships
                    .elements()
                    .any(|relation| relation.attr("Id") == Some(id)
                        && relation.attr("Target") == Some(url))
            );
        }
    }
    let mut doc = formats::open(&path).unwrap();
    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 1, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let actual = sheets
        .iter()
        .map(|model| {
            let sheet = package.get(model.source_part.as_deref().unwrap()).unwrap();
            sheet
                .child("hyperlinks")
                .unwrap()
                .elements()
                .filter(|link| link.attr("location").is_some())
                .map(|link| {
                    (
                        link.attr("ref").unwrap().to_owned(),
                        link.attr("location").unwrap().to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert_eq!(actual[0], [("A3".into(), "$B$4".into())]);
    assert_eq!(
        actual[1],
        [
            ("A1".into(), "'売''上'!$B$4".into()),
            ("B1".into(), "#REF!".into())
        ]
    );
    let relationships = package.get(&relationship_part).unwrap();
    let targets: Vec<_> = relationships
        .elements()
        .map(|rel| rel.attr("Target").unwrap())
        .collect();
    assert_eq!(
        targets,
        [
            "#'%E5%A3%B2''%E4%B8%8A'!$B$4",
            "#%23REF!",
            "https://example.invalid/book.xlsx#C3"
        ]
    );
}

#[test]
fn xlsx_worksheet_filter_follows_structural_edits() {
    use wxele::sheet_edit::{Action, Axis, apply};
    let temp = Temp::new();
    let path = temp.0.join("moved-filter.xlsx");
    formats::save(&mut Document::new(Kind::Spreadsheet), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let part = part.as_str();
    let mut sheet = package.get(part).unwrap();
    let mut filter = sheet.new_child("autoFilter").with("ref", "B2:E6");
    for (id, label) in [("0", "消える条件"), ("2", "残る条件")] {
        let mut column = filter.new_child("filterColumn").with("colId", id);
        let mut values = column.new_child("filters");
        values.push(values.new_child("filter").with("val", label));
        column.push(values);
        filter.push(column);
    }
    let mut sort = filter.new_child("sortState").with("ref", "B3:E6");
    sort.push(sort.new_child("sortCondition").with("ref", "B3:B6"));
    sort.push(
        sort.new_child("sortCondition")
            .with("ref", "D3:D6")
            .with("descending", "1"),
    );
    filter.push(sort);
    sheet.push(filter);
    package.put(part, &sheet);
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut names = book.new_child("definedNames");
    names.push(
        names
            .value_child("definedName", "'Sheet1'!$B$2:$E$6")
            .with("name", "_xlnm._FilterDatabase")
            .with("localSheetId", "0")
            .with("hidden", "1"),
    );
    book.push(names);
    package.put("xl/workbook.xml", &book);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    assert!(apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 1).is_err());
    apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Insert, 3, 1).unwrap();
    apply(&mut doc, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let sheet = package.get(part).unwrap();
    let filter = sheet.child("autoFilter").unwrap();
    assert_eq!(filter.attr("ref"), Some("B3:E7"));
    let columns: Vec<_> = filter
        .elements()
        .filter(|entry| entry.local() == "filterColumn")
        .collect();
    assert_eq!(columns.len(), 1);
    assert_eq!(columns[0].attr("colId"), Some("2"));
    assert_eq!(
        columns[0]
            .child("filters")
            .unwrap()
            .child("filter")
            .unwrap()
            .attr("val"),
        Some("残る条件")
    );
    let book = package.get("xl/workbook.xml").unwrap();
    assert_eq!(
        book.child("definedNames")
            .unwrap()
            .child("definedName")
            .unwrap()
            .text(),
        "'Sheet1'!$B$3:$E$7"
    );
    let sort = filter.child("sortState").unwrap();
    assert_eq!(sort.attr("ref"), Some("B4:E7"));
    let keys: Vec<_> = sort.elements().collect();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].attr("ref"), Some("D4:D7"));
    assert_eq!(keys[0].attr("descending"), Some("1"));

    let mut reopened = formats::open(&path).unwrap();
    apply(&mut reopened, 0, Axis::Column, Action::Delete, 4, 1).unwrap();
    formats::save(&mut reopened, &path).unwrap();
    let sheet = Package::read(&path).unwrap().get(part).unwrap();
    assert!(
        sheet
            .child("autoFilter")
            .unwrap()
            .child("sortState")
            .is_none()
    );
}

#[test]
fn editing_mixed_print_titles_keeps_surviving_names_and_moves_fixed_ranges() {
    use wxele::sheet_edit::{self, Action, Axis};
    let temp = Temp::new();
    let path = temp.0.join("deleted-title-rows.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut book = package.get("xl/workbook.xml").unwrap();
    let mut names = book.new_child("definedNames");
    for (name, formula) in [
        ("RemovedHeader", "'Sheet1'!$2:$2"),
        ("KeptHeader", "'Sheet1'!$4:$5"),
        ("KeptColumns", "'Sheet1'!$C:$D"),
        ("OffsetHeader", "OFFSET('Sheet1'!$12:$13,0,0)"),
        ("Headers", "RemovedHeader,KeptHeader,KeptColumns"),
    ] {
        names.push(
            names
                .value_child("definedName", formula)
                .with("name", name)
                .with("localSheetId", " 00 "),
        );
    }
    names.push(
        names
            .value_child(
                "definedName",
                "Headers,'Sheet1'!$2:$2,'Sheet1'!$A$8:$XFD$9,'Sheet1'!$F:$G,OffsetHeader,OFFSET('Sheet1'!$J:$K,0,0)",
            )
            .with("name", "_xlnm.Print_Titles")
            .with("localSheetId", " 00 "),
    );
    book.push(names);
    package.put("xl/workbook.xml", &book);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "3:4,7:8,11:12");
    assert_eq!(sheets[0].print.repeat_columns, "C:D,F:G,J:K");
    assert_eq!(
        sheets[0].print.print_title_formula.as_deref(),
        Some(
            "KeptHeader,KeptColumns,'Sheet1'!$7:$8,'Sheet1'!$F:$G,OffsetHeader,OFFSET('Sheet1'!$J:$K,0,0)"
        )
    );
    assert!(sheets[0].print.unsupported_print_titles.is_empty());

    let mut doc = doc;
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 5, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.repeat_columns, "C:D,G:H,K:L");
    assert_eq!(
        sheets[0].print.print_title_formula.as_deref(),
        Some(
            "KeptHeader,KeptColumns,'Sheet1'!$7:$8,'Sheet1'!$G:$H,OffsetHeader,OFFSET('Sheet1'!$K:$L,0,0)"
        )
    );
}

#[test]
fn unsupported_xlsx_print_titles_are_preserved_without_guessing_the_print_layout() {
    let t = Temp::new();
    let input = t.0.join("source-titles.xlsx");
    let output = t.0.join("retained-titles.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].cells.insert(
        "A1".into(),
        Cell {
            input: "本文".into(),
            ..Default::default()
        },
    );
    sheets.push(Sheet::new("参照"));
    formats::save(&mut doc, &input).unwrap();
    let mut package = Package::read(&input).unwrap();
    for (formula, supported) in [
        (
            "'Sheet1'!$3:$4,'Sheet1'!$1:$2,'Sheet1'!$A:$C,'Sheet1'!$B:$D",
            true,
        ),
        ("TitleRows,TitleColumns", true),
        ("'Sheet1'!$A$1:$XFD$4,'Sheet1'!$A$1:$D$1048576", true),
        ("RectangularTitleRows,RectangularTitleColumns", true),
        (
            "OFFSET('Sheet1'!$2:$3,-1,0,4),OFFSET('Sheet1'!$B:$C,0,-1,,4)",
            true,
        ),
        ("OffsetTitleRows,TitleColumns", true),
        (
            "OFFSET('Sheet1'!$2:$3,-(3-ROW($A$2)),0,(ROWS($2:$4)-1)/0.5),OFFSET('Sheet1'!$B:$C,0,COLUMN($B$1)-3,,(COLUMNS($B:$E)))",
            true,
        ),
        ("OFFSET('Sheet1'!$2:$3,0,0,1/0)", false),
        ("OFFSET('Sheet1'!$2:$3,0,0,3/2)", false),
        ("'Sheet1'!$A$1:$XFC$4", false),
        ("'Sheet1'!$A$1:$XFD$1048576", false),
        ("RelativeTitleRows", false),
        ("'参照'!$A:$B", false),
        ("OFFSET('Sheet1'!$1:$1,0,0,2,1)", false),
    ] {
        let mut book = package.get("xl/workbook.xml").unwrap();
        book.remove("definedNames");
        let mut names = book.new_child("definedNames");
        names.push(
            names
                .value_child("definedName", formula)
                .with("name", "_xlnm.Print_Titles")
                .with("localSheetId", "0"),
        );
        for (name, target, local) in [
            ("TitleRows", "='Sheet1'!$1:$4", false),
            ("TitleColumns", "'参照'!$A:$A", false),
            ("TitleColumns", "TitleColumnRange", true),
            ("TitleColumnRange", "'Sheet1'!$A:$D", false),
            ("RelativeTitleRows", "'Sheet1'!1:4", false),
            ("RectangularTitleRows", "'Sheet1'!$A$1:$XFD$4", false),
            ("RectangularTitleColumns", "'Sheet1'!$A$1:$D$1048576", false),
            ("OffsetTitleRows", "OFFSET('Sheet1'!$2:$3,-1,0,4)", false),
        ] {
            let mut definition = names.value_child("definedName", target).with("name", name);
            if local {
                definition.set("localSheetId", "0");
            }
            names.push(definition);
        }
        book.push(names);
        package.put("xl/workbook.xml", &book);
        package.write(&input).unwrap();
        let mut doc = formats::open(&input).unwrap();
        if supported {
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.repeat_rows, "1:4");
            assert_eq!(sheets[0].print.repeat_columns, "A:D");
            assert!(sheets[0].print.unsupported_print_titles.is_empty());
            assert!(layout::pages(&doc, &mut TextEngine::default()).is_ok());
            if matches!(
                formula,
                "TitleRows,TitleColumns"
                    | "RectangularTitleRows,RectangularTitleColumns"
                    | "'Sheet1'!$A$1:$XFD$4,'Sheet1'!$A$1:$D$1048576"
                    | "OFFSET('Sheet1'!$2:$3,-1,0,4),OFFSET('Sheet1'!$B:$C,0,-1,,4)"
                    | "OffsetTitleRows,TitleColumns"
                    | "OFFSET('Sheet1'!$2:$3,-(3-ROW($A$2)),0,(ROWS($2:$4)-1)/0.5),OFFSET('Sheet1'!$B:$C,0,COLUMN($B$1)-3,,(COLUMNS($B:$E)))"
            ) {
                assert_eq!(
                    sheets[0].print.print_title_formula.as_deref(),
                    Some(formula)
                );
                formats::save(&mut doc, &output).unwrap();
                let reopened = formats::open(&output).unwrap();
                let Content::Sheets(sheets) = &reopened.content else {
                    panic!()
                };
                assert_eq!(
                    sheets[0].print.print_title_formula.as_deref(),
                    Some(formula)
                );
                assert_eq!(sheets[0].print.repeat_columns, "A:D");
            }
            continue;
        }
        assert!(
            doc.warnings
                .iter()
                .any(|warning| warning.contains("未対応の繰り返し見出し"))
        );
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert!(sheets[0].print.repeat_rows.is_empty());
        assert!(sheets[0].print.repeat_columns.is_empty());
        assert_eq!(sheets[0].print.unsupported_print_titles, [formula]);
        let mut engine = TextEngine::default();
        assert!(
            layout::pages(&doc, &mut engine)
                .unwrap_err()
                .contains("繰り返し見出し")
        );
        assert_eq!(
            layout::pages_for(
                &doc,
                &mut engine,
                layout::PrintScope::Selection {
                    sheet: 0,
                    area: (1, 1, 1, 1),
                }
            )
            .unwrap()
            .len(),
            1
        );
        assert!(formats::save(&mut doc, &t.0.join("unsupported-titles.xls")).is_err());
        formats::save(&mut doc, &output).unwrap();
        let saved = Package::read(&output)
            .unwrap()
            .get("xl/workbook.xml")
            .unwrap();
        let names = saved.child("definedNames").unwrap();
        let title = names
            .elements()
            .find(|name| name.attr("name") == Some("_xlnm.Print_Titles"))
            .unwrap();
        assert_eq!(title.attr("localSheetId"), Some("0"));
        assert_eq!(title.text(), formula);
    }
}

#[test]
fn each_print_area_fits_width_including_its_repeated_columns() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.print.range = "A1:B2,D1:G2".into();
    s.print.repeat_columns = "A:A".into();
    s.print.fit_width = true;
    for col in 1..=7 {
        s.widths.insert(col, 200.);
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(
        pages.len(),
        2,
        "each disjoint area must fit one page across, including titles"
    );
    for p in pages {
        let rects = p
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Line { x, x2, .. } => Some((*x, *x2)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            rects
                .iter()
                .all(|(x, x2)| *x >= 35.99 && *x2 <= p.width - 35.99)
        );
    }
}
#[test]
fn disjoint_print_areas_keep_both_regions_titles_and_continuous_page_numbers() {
    let t = Temp::new();
    let path = t.0.join("multiple-areas.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let s = &mut ss[0];
    s.name = "O'Brien,東京!".into();
    s.print.range = "A2:B3, D5:E6".into();
    s.print.repeat_rows = "1:1".into();
    s.print.repeat_columns = "A:A".into();
    s.print.first_page_number = Some(7);
    s.print.header = "PAGE&P/&N".into();
    for (addr, value) in [
        ("A1", "HEADER_ONE"),
        ("D1", "HEADER_TWO"),
        ("A2", "AREA_ONE"),
        ("D5", "AREA_TWO"),
        ("A5", "REPEAT_COLUMN"),
        ("C5", "EXCLUDED"),
    ] {
        s.cells.insert(
            addr.into(),
            Cell {
                input: value.into(),
                ..Default::default()
            },
        );
    }
    s.widths.insert(1, 120.);
    s.widths.insert(4, 120.);
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut workbook = package.get("xl/workbook.xml").unwrap();
    for name in workbook.child_mut("definedNames").unwrap().elements_mut() {
        name.set("localSheetId", " 00 ");
    }
    package.put("xl/workbook.xml", &workbook);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let xls = path.with_extension("xls");
    formats::save(&mut doc.clone(), &xls).unwrap();
    let legacy = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &legacy.content else {
        panic!()
    };
    assert_eq!(sheets[0].name, "O'Brien,東京!");
    assert_eq!(sheets[0].print.range, "A2:B3,D5:E6");
    assert_eq!(sheets[0].print.repeat_rows, "1:1");
    assert_eq!(sheets[0].print.repeat_columns, "A:A");
    assert_eq!(sheets[0].print.first_page_number, Some(7));
    assert_eq!(
        layout::pages(&legacy, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(ss) = &doc.content else {
            panic!()
        };
        assert_eq!(ss[0].print.range, "A2:B3,D5:E6");
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let texts = pages
            .iter()
            .map(|p| {
                p.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(g) => Some(g.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        assert!(texts[0].contains("AREA_ONE") && !texts[0].contains("AREA_TWO"));
        assert!(texts[1].contains("AREA_TWO") && !texts[1].contains("AREA_ONE"));
        assert!(texts[0].contains("HEADER_ONE") && texts[1].contains("HEADER_ONE"));
        assert!(texts[1].contains("HEADER_TWO") && texts[1].contains("REPEAT_COLUMN"));
        assert!(texts.iter().all(|t| !t.contains("EXCLUDED")));
        assert!(texts[0].contains("PAGE7/2") && texts[1].contains("PAGE8/2"));
        let pkg = Package::read(&path).unwrap();
        let book = pkg.get("xl/workbook.xml").unwrap();
        let area = book
            .child("definedNames")
            .unwrap()
            .elements()
            .find(|e| e.attr("name") == Some("_xlnm.Print_Area"))
            .unwrap();
        assert_eq!(
            area.text(),
            "'O''Brien,東京!'!$A$2:$B$3,'O''Brien,東京!'!$D$5:$E$6"
        );
    }
    let mut recovered: Document =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    recovered.recalculate();
    let recovery_path = t.0.join("multiple-recovered.xlsx");
    formats::save(&mut recovered, &recovery_path).unwrap();
    let reopened = formats::open(&recovery_path).unwrap();
    assert_eq!(
        layout::pages(&reopened, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn whole_axis_print_areas_roundtrip_and_exclude_unrelated_used_cells() {
    use wxele::sheet_edit::{self, Action, Axis};
    let t = Temp::new();
    for extension in ["xlsx", "xls"] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        sheet.name = "会計, '集計'".into();
        sheet.print.range = "$B:$B,$2:$2".into();
        for (address, input) in [("B3", "column"), ("D2", "row"), ("IU60000", "outlier")] {
            sheet.cells.insert(
                address.into(),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
        let path = t.0.join(format!("axes.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        if extension == "xlsx" {
            let book = Package::read(&path)
                .unwrap()
                .get("xl/workbook.xml")
                .unwrap();
            let name = book
                .child("definedNames")
                .unwrap()
                .child("definedName")
                .unwrap();
            assert_eq!(name.text(), "'会計, ''集計'''!$B:$B,'会計, ''集計'''!$2:$2");
        }
        let mut doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.range, "B:B,2:2");
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let labels = pages
            .iter()
            .map(|page| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        assert_eq!(labels, ["column", "row"]);
        sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
        sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.range, "C:C,3:3");
    }
}

#[test]
fn whole_axis_print_areas_extend_to_content_in_repeated_titles() {
    let page_text = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    for rows in [true, false] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        sheet.print.fit_width = false;
        let (text_cell, shape_cell) = if rows {
            sheet.print.range = "4:4".into();
            sheet.print.repeat_rows = "1:1".into();
            ((1, 3), (1, 5))
        } else {
            sheet.print.range = "D:D".into();
            sheet.print.repeat_columns = "A:A".into();
            ((3, 1), (5, 1))
        };
        let cell = sheet.ensure_cell(text_cell.0, text_cell.1);
        cell.input = "Title".into();
        cell.display = cell.input.clone();
        let mut engine = TextEngine::default();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(page_text(&pages[0]).contains("Title"));

        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        let color = [45, 123, 214, 255];
        let mut shape = Shape::new(
            "見出しの図形",
            "rect",
            DrawingAnchor::Absolute {
                x: sheet.column_x(shape_cell.1) + 3.,
                y: sheet.row_y(shape_cell.0) + 3.,
                width: 10.,
                height: 8.,
            },
            0,
        );
        shape.fill = Some(color);
        sheet.shapes.push(shape);
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(page_text(&pages[0]).contains("Title"));
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Path { fill: Some(fill), .. } if *fill == color))
        );
    }
}

#[test]
fn invalid_or_excessive_print_areas_fail_without_changing_the_original() {
    let t = Temp::new();
    let path = t.0.join("invalid-areas.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    formats::save(&mut doc, &path).unwrap();
    let before = std::fs::read(&path).unwrap();
    for input in ["A1:B2,", "A1:B2,bad", "A0:A2", "A1:XFD1048576"] {
        let Content::Sheets(ss) = &mut doc.content else {
            panic!()
        };
        ss[0].print.range = input.into();
        assert!(layout::pages(&doc, &mut TextEngine::default()).is_err());
        assert!(formats::save(&mut doc, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    assert!(print_areas(&vec!["A1"; 129].join(",")).is_err());
    assert!(print_areas("A1:A600000,B1:B600000").is_err());
    assert_eq!(
        print_areas(" $B$2:$A$1 , D4 ").unwrap(),
        [
            PrintRegion::Cells((1, 1, 2, 2)),
            PrintRegion::Cells((4, 4, 4, 4))
        ]
    );
}
#[test]
fn duplicate_sheet_source_parts_fail_without_overwriting_the_file() {
    let t = Temp::new();
    let path = t.0.join("duplicate-source.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    formats::save(&mut doc, &path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    let mut copy = ss[0].clone();
    copy.name = "複製".into();
    ss.push(copy);
    assert!(
        formats::save(&mut doc, &path)
            .unwrap_err()
            .contains("同じ元パーツ")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
#[test]
fn explicit_print_numbering_continues_across_auto_sheets_and_survives_recovery() {
    let t = Temp::new();
    let path = t.0.join("numbering.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].print.range = "A1:C1".into();
    ss[0].print.fit_width = false;
    ss[0].print.column_breaks = vec![1, 2];
    ss[0].print.first_page_number = Some(5);
    ss[0].print.header = "ODD&P/&N".into();
    ss[0].print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        different_odd_even: true,
        first_header: "FIRST&P/&N".into(),
        even_header: "EVEN&P/&N".into(),
        ..Default::default()
    });
    let mut auto = ss[0].clone();
    auto.source_part = None;
    auto.name = "自動の続き".into();
    auto.print.range = "A1:A1".into();
    auto.print.column_breaks.clear();
    auto.print.first_page_number = None;
    auto.print
        .header_footer_variants
        .as_mut()
        .unwrap()
        .different_first = false;
    let mut restart = auto.clone();
    restart.name = "番号の再開".into();
    restart.print.first_page_number = Some(0);
    ss.extend([auto, restart]);
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 5);
        for (page, expected) in pages
            .iter()
            .zip(["FIRST5/5", "EVEN6/5", "ODD7/5", "EVEN8/5", "EVEN0/5"])
        {
            let text = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(g) => Some(g.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>();
            assert_eq!(text, expected);
        }
        let xml = Package::read(&path)
            .unwrap()
            .get("xl/worksheets/wxele-sheet1.xml")
            .unwrap();
        assert_eq!(
            xml.child("pageSetup").unwrap().attr("firstPageNumber"),
            Some("5")
        );
        assert_eq!(
            xml.child("pageSetup").unwrap().attr("useFirstPageNumber"),
            Some("1")
        );
    }
    let mut recovered: Document =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    recovered.recalculate();
    formats::save(&mut recovered, &t.0.join("recovered.xlsx")).unwrap();
    let reopened = formats::open(&t.0.join("recovered.xlsx")).unwrap();
    let Content::Sheets(ss) = reopened.content else {
        panic!()
    };
    assert_eq!(ss[0].print.first_page_number, Some(5));
    assert_eq!(ss[1].print.first_page_number, None);
    assert_eq!(ss[2].print.first_page_number, Some(0));
}

#[test]
fn xlsx_automatic_print_scale_uses_actual_size_and_preserves_zero() {
    let t = Temp::new();
    let path = t.0.join("auto-scale.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.fit_width = false;
    sheet.print.range = "A1:B1".into();
    sheet.print.column_breaks = vec![1];
    sheet.print.header = "&P".into();
    sheet.cells.insert(
        "A1".into(),
        Cell {
            input: "actual size".into(),
            ..Default::default()
        },
    );
    formats::save(&mut doc, &path).unwrap();
    let mut engine = TextEngine::default();
    let expected = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(expected.len(), 2);
    let rasters = |pages: &[layout::Page], engine: &mut TextEngine| {
        pages
            .iter()
            .map(|page| engine.raster(page, 1.))
            .collect::<Vec<_>>()
    };
    let expected = rasters(&expected, &mut engine);
    let part = "xl/worksheets/wxele-sheet1.xml";
    for scale in [None, Some("0")] {
        let mut package = Package::read(&path).unwrap();
        let mut root = package.get(part).unwrap();
        let setup = root.child_mut("pageSetup").unwrap();
        if let Some(value) = scale {
            setup.set("scale", value);
        } else {
            setup.attrs.retain(|(key, _)| key != "scale");
        }
        package.put(part, &root);
        package.write(&path).unwrap();
        let mut reopened = formats::open(&path).unwrap();
        assert!(rasters(&layout::pages(&reopened, &mut engine).unwrap(), &mut engine) == expected);
        formats::save(&mut reopened, &path).unwrap();
        let setup = Package::read(&path).unwrap().get(part).unwrap();
        assert_eq!(setup.child("pageSetup").unwrap().attr("scale"), scale);
    }
    let mut binary = formats::open(&path).unwrap();
    let binary_path = path.with_extension("xls");
    formats::save(&mut binary, &binary_path).unwrap();
    let Content::Sheets(sheets) = &binary.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.scale, 1.);
    let binary = formats::open(&binary_path).unwrap();
    let Content::Sheets(sheets) = &binary.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.scale, 1.);
    assert!(rasters(&layout::pages(&binary, &mut engine).unwrap(), &mut engine) == expected);
}

#[test]
fn disabled_first_page_number_is_ignored_and_unknown_setup_attributes_survive() {
    let t = Temp::new();
    let path = t.0.join("auto-numbering.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    formats::save(&mut doc, &path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut pkg = Package::read(&path).unwrap();
    let mut root = pkg.get(part).unwrap();
    let setup = root.child_mut("pageSetup").unwrap();
    setup.set("firstPageNumber", "23");
    setup.set("useFirstPageNumber", "false");
    setup.set("scale", " 125 ");
    setup.set("fitToWidth", " 02 ");
    setup.set("copies", " 03 ");
    setup.set("horizontalDpi", " 0300 ");
    setup.set("test-unknown", "keep");
    pkg.put(part, &root);
    pkg.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    assert_eq!(ss[0].print.first_page_number, None);
    assert_eq!(ss[0].print.scale, 1.25);
    assert_eq!(ss[0].print.fit_pages.unwrap()[0], 2);
    ss[0].print.first_page_number = Some(-1);
    ss[0].print.header = "&P".into();
    ss[0].print.range = "A1:B1".into();
    ss[0].print.fit_width = false;
    ss[0].print.column_breaks = vec![1];
    let page_numbers = |doc: &Document| {
        layout::pages(doc, &mut TextEngine::default())
            .unwrap()
            .into_iter()
            .map(|page| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(g) => Some(g.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(page_numbers(&doc), ["-1", "0"]);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.first_page_number = Some(i32::MAX);
    assert_eq!(page_numbers(&doc), ["2147483647", "2147483648"]);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.first_page_number = Some(-1);
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    assert_eq!(ss[0].print.first_page_number, Some(-1));
    ss[0].print.first_page_number = None;
    formats::save(&mut doc, &path).unwrap();
    let root = Package::read(&path).unwrap().get(part).unwrap();
    let setup = root.child("pageSetup").unwrap();
    assert_eq!(setup.attr("test-unknown"), Some("keep"));
    assert_eq!(setup.attr("scale"), Some(" 125 "));
    assert_eq!(setup.attr("fitToWidth"), Some(" 02 "));
    assert_eq!(setup.attr("copies"), Some(" 03 "));
    assert_eq!(setup.attr("horizontalDpi"), Some(" 0300 "));
    assert_eq!(setup.attr("useFirstPageNumber"), Some("0"));
    assert_eq!(setup.attr("firstPageNumber"), Some("4294967295"));
}
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn book() -> Document {
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut d.content {
        for (a, v) in [
            ("A1", "日本語 中文 한국어 Tiếng Việt 🦀"),
            ("B2", "12"),
            ("B3", "8"),
            ("B4", "=SUM(B2:B3)"),
        ] {
            ss[0].cells.insert(
                a.into(),
                Cell {
                    input: v.into(),
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    d
}

#[test]
fn stripe_fills_round_trip_in_both_excel_formats_and_draw_both_colors() {
    let t = Temp::new();
    let foreground = [201, 31, 61];
    let background = [71, 171, 231];
    let cases = [
        ("A1", 5),
        ("B2", 6),
        ("B3", 11),
        ("B4", 12),
        ("C1", 7),
        ("C2", 8),
        ("C3", 13),
        ("C4", 14),
        ("D1", 2),
        ("D2", 3),
        ("D3", 4),
        ("D4", 9),
        ("D5", 10),
        ("E1", 15),
        ("E2", 16),
        ("E3", 17),
        ("E4", 18),
    ];
    for ext in ["xlsx", "xls"] {
        let path = t.0.join(format!("stripes.{ext}"));
        let mut doc = book();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        for (address, code) in cases {
            sheets[0]
                .cells
                .entry(address.into())
                .or_default()
                .style
                .stripe_fill = StripeFill::from_code(code, foreground, background);
        }
        formats::save(&mut doc, &path).unwrap();
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        for (address, code) in cases {
            assert_eq!(
                sheets[0].cells[address].style.stripe_fill,
                StripeFill::from_code(code, foreground, background)
            );
        }
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(
            pages[0]
                .draws
                .iter()
                .filter(|draw| matches!(
                    draw,
                    Draw::Path {
                        fill: Some([201, 31, 61, 255]),
                        ..
                    }
                ))
                .count(),
            13
        );
        for color in [foreground, background] {
            assert!(pages[0].draws.iter().any(|draw| matches!(draw,
                Draw::Rect { color: actual, .. } if *actual == color
            )));
        }
    }
}

#[test]
fn merged_stripes_keep_their_phase_on_the_next_print_page() {
    for (vertical, code) in [(false, 11), (true, 12)] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        let foreground = [191, 31, 61];
        let background = [71, 161, 231];
        sheet.print.fit_width = false;
        sheet.cells.insert(
            "A1".into(),
            Cell {
                input: "Merged".into(),
                style: Style {
                    stripe_fill: StripeFill::from_code(code, foreground, background),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        if vertical {
            sheet.merges.push("A1:B1".into());
            sheet.widths.insert(1, 15.);
            sheet.print.column_breaks = vec![1];
        } else {
            sheet.merges.push("A1:A2".into());
            sheet.heights.insert(1, 15.);
            sheet.print.row_breaks = vec![1];
        }
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        let start = |page: &layout::Page, wanted| {
            page.draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Rect { x, y, color, .. } if *color == wanted => {
                        Some(if vertical { *x } else { *y })
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(start(&pages[0], foreground), start(&pages[0], background));
        assert!((start(&pages[1], foreground) - start(&pages[1], background) - 1.).abs() < 0.01);
    }
}

#[test]
fn merged_dashed_borders_keep_their_phase_across_print_pages() {
    let temp = Temp::new();
    for (vertical, rtl, hidden, expected) in [
        (true, false, false, [0., 15.]),
        (false, false, false, [0., 15.]),
        (false, true, false, [19., 0.]),
        (true, false, true, [0., 15.]),
        (false, false, true, [0., 15.]),
        (false, true, true, [19., 0.]),
    ] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let sheet = &mut sheets[0];
        sheet.right_to_left = rtl;
        sheet.print.fit_width = false;
        let color = [191, 31, 61];
        let line = CellBorder {
            style: "dashed".into(),
            color,
        };
        if vertical {
            sheet
                .merges
                .push(if hidden { "A1:A3" } else { "A1:A2" }.into());
            sheet.heights.insert(1, 15.);
            if hidden {
                sheet.heights.insert(2, 47.);
                sheet.hidden_rows.insert(2);
                sheet.ensure_cell(1, 1).style.borders.right = Some(line);
                sheet.ensure_cell(3, 2).style.borders.left = Some(CellBorder {
                    style: "dashed".into(),
                    color: [31, 91, 191],
                });
            } else {
                sheet.ensure_cell(1, 1).style.borders.left = Some(line);
            }
            sheet.print.row_breaks.push(if hidden { 2 } else { 1 });
        } else {
            sheet
                .merges
                .push(if hidden { "A1:C1" } else { "A1:B1" }.into());
            sheet.widths.insert(1, 15.);
            sheet.widths.insert(if hidden { 3 } else { 2 }, 19.);
            if hidden {
                sheet.widths.insert(2, 47.);
                sheet.hidden_columns.insert(2);
            }
            sheet.print.column_breaks.push(if hidden { 2 } else { 1 });
            sheet.ensure_cell(1, 1).style.borders.top = Some(line);
        }
        let mut engine = TextEngine::default();
        let pages = layout::pages(&doc, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        let phases: Vec<_> = pages
            .iter()
            .map(|page| {
                page.draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Path {
                            stroke: Some(stroke),
                            ..
                        } if matches!(stroke.color, [191, 31, 61, 255] | [31, 91, 191, 255]) => {
                            assert!(!stroke.dash.is_empty());
                            stroke.style.dash_offset
                        }
                        _ => None,
                    })
                    .unwrap()
            })
            .collect();
        assert_eq!(phases, expected.map(|offset: f32| offset.rem_euclid(3.5)));
        if hidden {
            let page = &pages[usize::from(!rtl)];
            let mut reset = page.clone();
            for draw in &mut reset.draws {
                if let Draw::Path {
                    stroke: Some(stroke),
                    ..
                } = draw
                    && matches!(stroke.color, [191, 31, 61, 255] | [31, 91, 191, 255])
                {
                    stroke.style.dash_offset = None;
                }
            }
            assert_ne!(engine.raster(page, 2.), engine.raster(&reset, 2.));
            let path = temp.0.join("merged-dashes.pdf");
            wxele::pdf::export(&pages, &mut engine, &path).unwrap();
            let bytes = std::fs::read(path).unwrap();
            // PDF stores the phase within one 3.5-point dash period.
            let phase = if rtl { 19.0_f32 } else { 15.0_f32 }.rem_euclid(3.5);
            let expected = format!("[2 1.5] {phase} d");
            assert!(String::from_utf8_lossy(&bytes).contains(&expected));
        }
    }
}

#[test]
fn xlsx_gradient_fill_survives_save_and_spans_a_merged_cell_across_pages() {
    let t = Temp::new();
    let path = t.0.join("gradient.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let gradient = CellGradient {
        angle: 90.,
        path: None,
        stops: vec![
            (0, [255, 0, 0]),
            (50_000, [0, 255, 0]),
            (100_000, [0, 0, 255]),
        ],
    };
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(1, 1).style.gradient_fill = Some(gradient.clone());
    sheet.merges.push("A1:A2".into());
    sheet.default_row_height = 15.;
    sheet.print.fit_width = false;
    sheet.print.row_breaks = vec![1];
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].style.gradient_fill, Some(gradient));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    for (index, page) in pages.iter().enumerate() {
        let (bounds, axis) = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::GradientFill {
                    bounds,
                    geometry: layout::GradientGeometry::Linear(axis),
                    ..
                } => Some((bounds, axis)),
                _ => None,
            })
            .expect("missing gradient");
        assert!((axis[0][1] - bounds[1] + index as f32 * 15.).abs() < 0.01);
        assert!((axis[1][1] - axis[0][1] - 30.).abs() < 0.01);
    }
    wxele::pdf::export(&pages, &mut engine, &path.with_extension("pdf")).unwrap();
    assert!(formats::save(&mut doc, &path.with_extension("xls")).is_err());
}

#[test]
fn xlsx_path_gradient_keeps_its_inner_rectangle_and_renders_four_sides() {
    let t = Temp::new();
    let path = t.0.join("path-gradient.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let gradient = CellGradient {
        angle: 0.,
        path: Some([0.25, 0.25, 0.75, 0.75]),
        stops: vec![(0, [255, 0, 0]), (100_000, [0, 0, 255])],
    };
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).style.gradient_fill = Some(gradient.clone());
    sheets[0].widths.insert(1, 100.);
    sheets[0].heights.insert(1, 40.);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].style.gradient_fill, Some(gradient));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let sides: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::GradientFill {
                bounds,
                clip_path: Some(_),
                ..
            } => Some(*bounds),
            _ => None,
        })
        .collect();
    assert_eq!(sides.len(), 4);
    let [x, y, w, h] = sides[0].map(|v| v as usize);
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let pixel = |x, y| {
        let offset = (y * width as usize + x) * 4;
        &pixels[offset..offset + 3]
    };
    assert_eq!(pixel(x + w / 2, y + h / 2), [255, 0, 0]);
    let edge = pixel(x + w / 2, y + 1);
    assert!(edge[2] > edge[0]);
    wxele::pdf::export(&pages, &mut engine, &path.with_extension("pdf")).unwrap();
}

#[test]
fn calculate_formulas_and_cross_sheet_references() {
    let mut d = book();
    if let Content::Sheets(ss) = &mut d.content {
        let mut other = Sheet::new("別シート");
        other.cells.insert(
            "A1".into(),
            Cell {
                input: "7".into(),
                ..Default::default()
            },
        );
        ss.push(other);
        ss[0].cells.insert(
            "C1".into(),
            Cell {
                input: "='別シート'!A1*2".into(),
                ..Default::default()
            },
        );
    }
    d.recalculate();
    if let Content::Sheets(ss) = d.content {
        assert_eq!(ss[0].cells["B4"].display, "20");
        assert_eq!(ss[0].cells["C1"].display, "14");
    }
}
#[test]
fn xlsx_is_readable_by_an_independent_reader() {
    use calamine::Reader;
    let t = Temp::new();
    let p = t.0.join("unicode.xlsx");
    let mut d = book();
    formats::save(&mut d, &p).unwrap();
    let mut xl = calamine::open_workbook_auto(&p).unwrap();
    let range = xl.worksheet_range("Sheet1").unwrap();
    assert_eq!(
        range.get_value((0, 0)).unwrap().to_string(),
        "日本語 中文 한국어 Tiếng Việt 🦀"
    );
    assert_eq!(range.get_value((3, 1)).unwrap().to_string(), "20");
    let formulas = xl.worksheet_formula("Sheet1").unwrap();
    assert_eq!(formulas.get_value((3, 1)).unwrap(), "SUM(B2:B3)");
}
#[test]
fn xlsx_preserves_unknown_parts_and_unchanged_cell_extensions() {
    let t = Temp::new();
    let p = t.0.join("source.xlsx");
    let mut d = book();
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    pkg.parts.insert(
        "customXml/unknown.xml".into(),
        b"<unknown value=\"keep\"/>".to_vec(),
    );
    let sheet_part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = pkg.get(sheet_part).unwrap();
    let cell = root
        .child_mut("sheetData")
        .unwrap()
        .elements_mut()
        .next()
        .unwrap()
        .elements_mut()
        .next()
        .unwrap();
    cell.push(Element::new("extLst").with("sentinel", "preserve"));
    pkg.put(sheet_part, &root);
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    if let Content::Sheets(ss) = &mut d.content {
        ss[0].cells.get_mut("B2").unwrap().input = "99".into();
    }
    d.recalculate();
    let target = t.0.join("edited.xlsx");
    formats::save(&mut d, &target).unwrap();
    let result = Package::read(&target).unwrap();
    assert_eq!(
        result.parts["customXml/unknown.xml"],
        b"<unknown value=\"keep\"/>"
    );
    let root = result.get(sheet_part).unwrap();
    let mut nodes = vec![];
    root.all("extLst", &mut nodes);
    assert!(nodes.iter().any(|e| e.attr("sentinel") == Some("preserve")));
    let reopened = formats::open(&target).unwrap();
    if let Content::Sheets(ss) = reopened.content {
        assert_eq!(ss[0].cells["B4"].display, "107");
    }
}
#[test]
fn repeated_save_does_not_restore_a_stale_cell() {
    let t = Temp::new();
    let p = t.0.join("repeat.xlsx");
    let mut d = book();
    formats::save(&mut d, &p).unwrap();
    for v in ["100", "12", "200"] {
        if let Content::Sheets(ss) = &mut d.content {
            ss[0].cells.get_mut("B2").unwrap().input = v.into()
        }
        d.recalculate();
        formats::save(&mut d, &p).unwrap();
        let check = formats::open(&p).unwrap();
        if let Content::Sheets(ss) = check.content {
            assert_eq!(ss[0].cells["B2"].input, v)
        }
    }
}
#[test]
fn save_refuses_overwriting_an_external_change() {
    let t = Temp::new();
    let p = t.0.join("external.xlsx");
    let mut d = book();
    formats::save(&mut d, &p).unwrap();
    std::fs::write(&p, b"external change").unwrap();
    assert!(
        formats::save(&mut d, &p)
            .unwrap_err()
            .contains("別のアプリ")
    );
    assert_eq!(std::fs::read(&p).unwrap(), b"external change");
}
#[test]
fn docx_control_characters_survive_edits_without_duplicate_breaks() {
    let t = Temp::new();
    let path = t.0.join("controls.docx");
    let mut doc = Document::new(Kind::Document);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), br#"<word:document xmlns:word="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:f="urn:foreign"><word:body><word:p><word:pPr><word:tabs><word:tab word:val="left" word:pos="720"/></word:tabs></word:pPr><word:bookmarkStart word:id="1" word:name="keep"/><word:r><word:rPr><word:b/></word:rPr><word:tab/><word:t>old</word:t><word:br word:type="page"/><word:t>tail</word:t><word:cr/><word:t>end</word:t><f:tab/></word:r><word:bookmarkEnd word:id="1"/></word:p><word:sectPr/></word:body></word:document>"#.to_vec());
    package
        .parts
        .insert("word/media/untouched.dat".into(), vec![3, 1, 4]);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert_eq!(doc.text(), "\told\u{c}tail\nend");
    let expected = "\t日本語 🦀\u{c}中文\t한국어\nTiếng Việt e\u{301}\t\n";
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[0].text = expected.into();
    for i in 0..3 {
        let output = t.0.join(format!("controls-{i}.docx"));
        formats::save(&mut doc, &output).unwrap();
        doc = formats::open(&output).unwrap();
        assert_eq!(doc.text(), expected);
        let package = Package::read(&output).unwrap();
        assert_eq!(package.parts["word/media/untouched.dat"], vec![3, 1, 4]);
        let root = package.get("word/document.xml").unwrap();
        let paragraph = root.child("body").unwrap().child("p").unwrap();
        assert!(paragraph.child("pPr").unwrap().child("tabs").is_some());
        assert!(paragraph.child("bookmarkStart").is_some());
        assert!(paragraph.child("bookmarkEnd").is_some());
        let run = paragraph.child("r").unwrap();
        assert!(run.child("rPr").unwrap().child("b").is_some());
        assert!(
            run.elements()
                .any(|e| e.namespace_uri() == Some("urn:foreign") && e.local() == "tab")
        );
        let breaks = run
            .elements()
            .filter(|e| matches!(e.local(), "br" | "cr"))
            .collect::<Vec<_>>();
        assert_eq!(breaks.len(), 3);
        assert_eq!(breaks[0].attr("w:type"), Some("page"));
        assert_eq!(breaks[1].local(), "cr");
        assert_eq!(breaks[2].local(), "br");
        assert_eq!(
            run.elements()
                .filter(|e| e.namespace_uri()
                    == Some("http://schemas.openxmlformats.org/wordprocessingml/2006/main")
                    && e.local() == "tab")
                .count(),
            3
        );
    }
}

#[test]
fn docx_explicit_word_wrap_survives_save_and_reopen() {
    let temp = Temp::new();
    let path = temp.0.join("word-wrap.docx");
    let mut doc = Document::new(Kind::Document);
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[0].text = "AAAA BBBB".into();
    paragraphs[0].format.word_wrap = Some(false);
    paragraphs[0].format.kinsoku = Some(false);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Text(paragraphs) = &doc.content else {
        panic!()
    };
    assert_eq!(paragraphs[0].format.word_wrap, Some(false));
    assert_eq!(paragraphs[0].format.kinsoku, Some(false));
}

#[test]
fn new_docx_writes_tabs_and_soft_breaks_as_run_elements() {
    let t = Temp::new();
    let path = t.0.join("new-controls.docx");
    let mut doc = Document::new(Kind::Document);
    let expected = "\t日本語\n\n中文 🦀\t";
    let Content::Text(paragraphs) = &mut doc.content else {
        panic!()
    };
    paragraphs[0].text = expected.into();
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(formats::open(&path).unwrap().text(), expected);
    let package = Package::read(&path).unwrap();
    let root = package.get("word/document.xml").unwrap();
    let run = root
        .child("body")
        .unwrap()
        .child("p")
        .unwrap()
        .child("r")
        .unwrap();
    assert_eq!(run.elements().filter(|e| e.local() == "tab").count(), 2);
    assert_eq!(run.elements().filter(|e| e.local() == "br").count(), 2);
    assert!(
        run.elements()
            .filter(|e| e.local() == "t")
            .all(|e| !e.text().contains(['\t', '\n']))
    );
}

#[test]
fn docx_text_replacement_handles_empty_runs_and_removes_old_controls() {
    let t = Temp::new();
    let path = t.0.join("empty-runs.docx");
    let mut doc = Document::new(Kind::Document);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package.parts.insert("word/document.xml".into(), br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:keepNext/></w:pPr><w:r><w:rPr><w:i/></w:rPr></w:r></w:p><w:sectPr/></w:body></w:document>"#.to_vec());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for (i, expected) in ["\t\n日本語\n\t", "plain", "", "\n\n"]
        .into_iter()
        .enumerate()
    {
        let Content::Text(paragraphs) = &mut doc.content else {
            panic!()
        };
        paragraphs[0].text = expected.into();
        let output = t.0.join(format!("empty-{i}.docx"));
        formats::save(&mut doc, &output).unwrap();
        doc = formats::open(&output).unwrap();
        assert_eq!(doc.text(), expected);
        let package = Package::read(&output).unwrap();
        let root = package.get("word/document.xml").unwrap();
        assert!(
            root.child("body")
                .unwrap()
                .child("p")
                .unwrap()
                .child("pPr")
                .unwrap()
                .child("keepNext")
                .is_some()
        );
    }
}

#[test]
fn document_editor_preserves_soft_breaks_paragraph_boundaries_and_styles() {
    let mut doc = Document::new(Kind::Document);
    let first = Style {
        bold: true,
        ..Default::default()
    };
    let second = Style {
        italic: true,
        ..Default::default()
    };
    doc.content = Content::Text(vec![
        Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "日本語\n中文 🦀".into(),
            style: first.clone(),
        },
        Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "한국어\nTiếng Việt".into(),
            style: second.clone(),
        },
    ]);
    for (text, expected) in [
        (
            "新日本語\n中文 🦀\n한국어\nTiếng Việt",
            vec!["新日本語\n中文 🦀", "한국어\nTiếng Việt"],
        ),
        (
            "新日本語\n中文 🦀\n한국어\nTiếng Việt!",
            vec!["新日本語\n中文 🦀", "한국어\nTiếng Việt!"],
        ),
        (
            "新日本語\n中文 🦀\n追加\n한국어\nTiếng Việt!",
            vec!["新日本語\n中文 🦀", "追加", "한국어\nTiếng Việt!"],
        ),
    ] {
        doc.set_text(text);
        let Content::Text(paragraphs) = &doc.content else {
            panic!()
        };
        assert_eq!(
            paragraphs
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(paragraphs.first().unwrap().style, first);
        assert_eq!(paragraphs.last().unwrap().style, second);
    }
    doc.dirty = false;
    doc.set_text(&doc.text());
    assert!(!doc.dirty);
    doc.set_text("");
    let Content::Text(paragraphs) = &doc.content else {
        panic!()
    };
    assert_eq!(paragraphs.len(), 1);
    assert_eq!(paragraphs[0].text, "");
}

#[test]
fn docx_unicode_and_text_edits_keep_other_parts() {
    let t = Temp::new();
    let p = t.0.join("text.docx");
    let mut d = Document::new(Kind::Document);
    d.set_text("日本語 & <中文>\nTiếng Việt e\u{301} 🦀");
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    pkg.parts
        .insert("word/media/image.dat".into(), vec![1, 2, 3, 4]);
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    assert_eq!(d.text(), "日本語 & <中文>\nTiếng Việt e\u{301} 🦀");
    d.set_text("変更後 & <中文>\nTiếng Việt e\u{301} 🦀");
    formats::save(&mut d, &t.0.join("edited.docx")).unwrap();
    let p = Package::read(&t.0.join("edited.docx")).unwrap();
    assert_eq!(p.parts["word/media/image.dat"], vec![1, 2, 3, 4]);
}
#[test]
fn docx_table_structure_changes_are_guarded() {
    let t = Temp::new();
    let p = t.0.join("table.docx");
    let mut d = Document::new(Kind::Document);
    formats::save(&mut d, &p).unwrap();
    let mut pkg = Package::read(&p).unwrap();
    let mut root = pkg.get("word/document.xml").unwrap();
    root.child_mut("body").unwrap().push(Element::new("w:tbl"));
    pkg.put("word/document.xml", &root);
    pkg.write(&p).unwrap();
    let mut d = formats::open(&p).unwrap();
    d.set_text("new\nextra");
    assert!(formats::save(&mut d, &t.0.join("out.docx")).is_err());
}
#[test]
fn pptx_slides_can_be_saved_reopened_and_edited() {
    let t = Temp::new();
    let p = t.0.join("slides.pptx");
    let mut d = Document::new(Kind::Presentation);
    if let Content::Slides(ss) = &mut d.content {
        ss[0].title = "日本語 🦀".into();
        ss[0].body = "中文\n한국어\nTiếng Việt".into();
        ss.push(Slide {
            background: None,
            inherited_background: None,
            hidden: false,
            title: "2".into(),
            body: "second".into(),
            notes: String::new(),
            legacy_body_box_starts: Vec::new(),
            legacy_text_font_scales: Vec::new(),
            legacy_text_underlines: Default::default(),
            legacy_text_emphasis: Default::default(),
            legacy_text_no_wrap: Vec::new(),
            legacy_text_alignment: Vec::new(),
            legacy_text_insets: Vec::new(),
            legacy_text_rotations: Vec::new(),
            legacy_text_bounds: Default::default(),
            legacy_body_line_flows: Vec::new(),
            legacy_outline_levels: Vec::new(),
            legacy_outline_bullets: Vec::new(),
            legacy_text_flow: [0; 2],
            legacy_gradient: None,
            legacy_shapes: Vec::new(),
            legacy_ppt_id: None,
            source_part: None,
        });
    }
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    if let Content::Slides(ss) = &mut d.content {
        assert_eq!(ss.len(), 2);
        assert_eq!(ss[0].title, "日本語 🦀");
        assert_eq!(ss[0].body, "中文\n한국어\nTiếng Việt");
        ss[0].body.push_str("\n追加");
    }
    let edited = t.0.join("edited.pptx");
    formats::save(&mut d, &edited).unwrap();
    let mut d = formats::open(&edited).unwrap();
    assert!(d.text().contains("追加"));
    let Content::Slides(slides) = &d.content else {
        panic!()
    };
    let root = Package::read(&edited)
        .unwrap()
        .get(slides[0].source_part.as_deref().unwrap())
        .unwrap();
    let mut bodies = Vec::new();
    root.all("txBody", &mut bodies);
    assert_eq!(bodies.len(), 2);
    let body_lines: Vec<_> = bodies[1]
        .elements()
        .filter(|element| element.local() == "p")
        .map(Element::text)
        .collect();
    assert_eq!(body_lines, ["中文", "한국어", "Tiếng Việt", "追加"]);
    let added = bodies[1].elements().last().unwrap();
    assert_eq!(
        added.child("r").unwrap().child("rPr").unwrap().attr("sz"),
        Some("2000")
    );
    let Content::Slides(slides) = &mut d.content else {
        panic!()
    };
    let part = slides[0].source_part.clone().unwrap();
    slides[0].body = "中文\n".into();
    for _ in 0..2 {
        formats::save(&mut d, &edited).unwrap();
        d = formats::open(&edited).unwrap();
        let Content::Slides(slides) = &d.content else {
            panic!()
        };
        assert_eq!(slides[0].body, "中文\n");
        let root = Package::read(&edited).unwrap().get(&part).unwrap();
        let mut bodies = Vec::new();
        root.all("txBody", &mut bodies);
        assert_eq!(bodies.len(), 2);
        let lines: Vec<_> = bodies[1]
            .elements()
            .filter(|e| e.local() == "p")
            .map(Element::text)
            .collect();
        assert_eq!(lines, ["中文", ""]);
    }
}
#[test]
fn new_pptx_speaker_notes_inherit_the_print_frames() {
    let temp = Temp::new();
    let path = temp.0.join("inherited-notes.pptx");
    formats::save(&mut Document::new(Kind::Presentation), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut presentation = package.get("ppt/presentation.xml").unwrap();
    let mut ids = Element::new("p:notesMasterIdLst");
    ids.push(Element::new("p:notesMasterId").with("r:id", "rIdNotesMaster"));
    presentation.children.insert(1, Node::Element(ids));
    package.put("ppt/presentation.xml", &presentation);
    let rels_path = "ppt/_rels/presentation.xml.rels";
    let mut rels = package.get(rels_path).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdNotesMaster")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster",
            )
            .with("Target", "notesMasters/test.xml"),
    );
    package.put(rels_path, &rels);
    let frame = |kind: &str, index, x, y, width, height| {
        let text = if kind == "body" {
            r#"<p:txBody><a:bodyPr/><a:lstStyle><a:lvl1pPr><a:defRPr sz="2100"/></a:lvl1pPr></a:lstStyle><a:p/></p:txBody>"#
        } else {
            ""
        };
        format!(
            r#"<p:sp><p:nvSpPr><p:nvPr><p:ph type="{kind}" idx="{index}"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{width}" cy="{height}"/></a:xfrm></p:spPr>{text}</p:sp>"#
        )
    };
    package.parts.insert(
        "ppt/notesMasters/test.xml".into(),
        format!(
            r#"<p:notesMaster xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree>{}{}</p:spTree></p:cSld><p:notesStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:notesStyle></p:notesMaster>"#,
            frame("sldImg", 2, 508_000, 762_000, 4_572_000, 2_571_750),
            frame("body", 3, 914_400, 4_445_000, 4_572_000, 3_048_000),
        )
        .into_bytes(),
    );
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected presentation");
    };
    assert!(slides[0].notes.is_empty());
    doc.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    doc.print.slide_print_frame = true;
    doc.print.paper = "Letter".into();
    doc.print.landscape = false;
    doc.print.margin = 36.;
    let print = |document: &Document, destination: &str, has_text: bool| {
        let mut engine = TextEngine::default();
        let pages =
            layout::print_pages_for(document, &mut engine, layout::PrintScope::Workbook).unwrap();
        let pdf = temp.0.join(destination);
        wxele::pdf::export_page_range(&pages, &mut engine, &pdf, "").unwrap();
        assert_eq!(pages.len(), 1);
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            Draw::Path { commands, .. }
                if matches!(commands.first(), Some(PathCommand::Move([x, y]))
                    if (*x - 76.).abs() < 0.01 && (*y - 96.).abs() < 0.01)
        )));
        assert_eq!(
            pages[0].draws.iter().any(|draw| matches!(
                draw,
                Draw::Glyph(glyph)
                    if glyph.unicode == "P" && (115.0..130.0).contains(&glyph.x)
                        && (385.0..430.0).contains(&glyph.y)
                        && (glyph.size - 21.).abs() < 0.01
            )),
            has_text
        );
        std::fs::read(pdf).unwrap()
    };
    let original = std::fs::read(&path).unwrap();
    let blank_pdf = print(&doc, "blank.pdf", false);
    let Content::Slides(slides) = &mut doc.content else {
        panic!("expected presentation");
    };
    slides[0].notes = "Print notes".into();
    let preview_pdf = print(&doc, "preview.pdf", true);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let saved_pdf = print(&reopened, "saved.pdf", true);
    assert!(preview_pdf == saved_pdf, "preview and saved PDFs differ");
    let Content::Slides(slides) = &mut reopened.content else {
        panic!("expected presentation");
    };
    slides[0].notes.clear();
    assert!(blank_pdf == print(&reopened, "cleared.pdf", false));
}

#[test]
fn pptx_reads_speaker_notes_from_slide_relationship_and_preserves_the_part() {
    let t = Temp::new();
    let path = t.0.join("speaker-notes.pptx");
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let Content::Slides(slides) = &doc.content else {
        panic!()
    };
    let (dir, file) = slides[0]
        .source_part
        .as_deref()
        .unwrap()
        .rsplit_once('/')
        .unwrap();
    let rels_part = format!("{dir}/_rels/{file}.rels");
    let mut package = Package::read(&path).unwrap();
    let mut rels = package.get(&rels_part).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "rIdNotes")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide",
            )
            .with("Target", "../notesSlides/custom.xml"),
    );
    package.put(&rels_part, &rels);
    let part = "ppt/notesSlides/custom.xml";
    let note = r#"<p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="sldNum"/></p:nvPr></p:nvSpPr><p:txBody><d:p><d:r><d:t>7</d:t></d:r></d:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><d:p><d:r><d:rPr sz="1800" b="1"><d:solidFill><d:srgbClr val="194B8C"/></d:solidFill></d:rPr><d:t>日本語 🦀</d:t></d:r><d:br/><d:r><d:rPr sz="1400" i="1"><d:solidFill><d:srgbClr val="A03D12"/></d:solidFill></d:rPr><d:t>Tiếng Việt</d:t></d:r></d:p><d:p><d:r><d:t>한국어</d:t></d:r></d:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"#;
    package.parts.insert(part.into(), note.as_bytes().to_vec());
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    assert_eq!(slides[0].notes, "日本語 🦀\nTiếng Việt\n한국어");
    slides[0].title = "編集後".into();
    formats::save(&mut doc, &path).unwrap();
    assert_eq!(Package::read(&path).unwrap().parts[part], note.as_bytes());
    let mut notes_document = formats::open(&path).unwrap();
    notes_document.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    let pages = layout::print_pages_for(
        &notes_document,
        &mut TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    let formatted = |pages: &[layout::Page], character: &str, color: [u8; 3], size: f32| {
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .find_map(|draw| match draw {
                Draw::Glyph(glyph)
                    if glyph.unicode == character
                        && glyph.color == color
                        && (glyph.size - size).abs() < 0.01 =>
                {
                    Some(glyph.y)
                }
                _ => None,
            })
            .expect("formatted speaker note glyph")
    };
    let first_line = formatted(&pages, "日", [25, 75, 140], 18.);
    let second_line = formatted(&pages, "T", [160, 61, 18], 14.);
    assert!(second_line > first_line + 10.);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].notes = "日本語 🦀\nTiếng Việt đã sửa\n한국어".into();
    let mut preview_document = doc.clone();
    preview_document.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    let preview_pages = layout::print_pages_for(
        &preview_document,
        &mut TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    let inserted = formatted(&preview_pages, "s", [160, 61, 18], 14.);
    assert!((inserted - second_line).abs() < 0.01);
    assert_eq!(Package::read(&path).unwrap().parts[part], note.as_bytes());
    formats::save(&mut doc, &path).unwrap();
    let modified = Package::read(&path).unwrap().get(part).unwrap();
    let mut breaks = Vec::new();
    modified.all("br", &mut breaks);
    assert_eq!(breaks.len(), 1);
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    assert_eq!(slides[0].notes, "日本語 🦀\nTiếng Việt đã sửa\n한국어");
    slides[0].notes = "行数変更".into();
    let unchanged = std::fs::read(&path).unwrap();
    assert!(formats::save(&mut doc, &path).unwrap_err().contains("行数"));
    assert_eq!(std::fs::read(&path).unwrap(), unchanged);
    let mut package = Package::read(&path).unwrap();
    package
        .parts
        .insert(part.into(), note.replace("<d:br/>", "").into_bytes());
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].notes = "日本語 🦀中文\n한국어\n追記".into();
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &doc.content else {
        panic!()
    };
    assert_eq!(slides[0].notes, "日本語 🦀中文\n한국어\n追記");
    let notes = Package::read(&path).unwrap().get(part).unwrap();
    let mut placeholders = Vec::new();
    notes.all("sp", &mut placeholders);
    assert_eq!(placeholders[0].child("txBody").unwrap().text(), "7");

    // The slide image inherits its position from the notes master while the
    // body overrides that master's position on this particular notes page.
    let mut package = Package::read(&path).unwrap();
    let mut presentation = package.get("ppt/presentation.xml").unwrap();
    let size = presentation.child_mut("notesSz").unwrap();
    size.set("cx", "6858000");
    size.set("cy", "9144000");
    package.put("ppt/presentation.xml", &presentation);
    let note = note.replace(
        r#"<p:ph type="body"/></p:nvPr></p:nvSpPr>"#,
        r#"<p:ph type="sldImg"/></p:nvPr></p:nvSpPr></p:sp><p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:spPr><d:xfrm><d:off x="914400" y="4445000"/><d:ext cx="4572000" cy="3048000"/></d:xfrm></p:spPr>"#,
    ).replace(
        "<p:txBody><d:p><d:r><d:rPr",
        r#"<p:txBody><d:bodyPr tIns="228600" anchor="ctr"/><d:p><d:pPr algn="r" marR="254000"><d:lnSpc><d:spcPts val="3800"/></d:lnSpc><d:spcAft><d:spcPts val="2000"/></d:spcAft></d:pPr><d:r><d:rPr"#,
    ).replace(
        "<d:p><d:r><d:t>한국어</d:t></d:r></d:p>",
        concat!(
            r#"<d:p><d:pPr algn="l" marL="254000" indent="-127000"/><d:r><d:t>한국어</d:t></d:r><d:br/><d:r><d:t>노트</d:t></d:r></d:p>"#,
            r#"<d:p><d:pPr><d:buClr><d:srgbClr val="4B2480"/></d:buClr><d:buAutoNum type="arabicPeriod" startAt="3"/></d:pPr><d:r><d:t>準備</d:t></d:r></d:p>"#,
            r#"<d:p><d:pPr><d:buClr><d:srgbClr val="4B2480"/></d:buClr><d:buAutoNum type="arabicPeriod"/></d:pPr><d:r><d:t>発表</d:t></d:r></d:p>"#,
        ),
    );
    package.parts.insert(part.into(), note.into_bytes());
    package.parts.insert(
        "ppt/notesSlides/_rels/custom.xml.rels".into(),
        br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdMaster" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster" Target="../notesMasters/master.xml"/></Relationships>"#.to_vec(),
    );
    package.parts.insert(
        "ppt/notesMasters/master.xml".into(),
        br#"<p:notesMaster xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="508000" y="762000"/><a:ext cx="4572000" cy="2571750"/></a:xfrm></p:spPr></p:sp><p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><a:bodyPr lIns="254000" tIns="1016000"/></p:txBody></p:sp></p:spTree></p:cSld></p:notesMaster>"#.to_vec(),
    );
    package.write(&path).unwrap();
    let mut positioned = formats::open(&path).unwrap();
    positioned.print.slide_handout = wxele::slides::Handout::SpeakerNotes;
    positioned.print.slide_print_frame = true;
    positioned.print.paper = "Letter".into();
    positioned.print.landscape = false;
    positioned.print.margin = 36.;
    let pages = layout::print_pages_for(
        &positioned,
        &mut TextEngine::default(),
        layout::PrintScope::Workbook,
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!([pages[0].width, pages[0].height], [612., 792.]);
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Path { commands, .. }
            if matches!(commands.first(), Some(PathCommand::Move([x, y]))
                if (*x - 76.).abs() < 0.01 && (*y - 96.).abs() < 0.01)
    )));
    let body_baseline = formatted(&pages, "日", [25, 75, 140], 18.);
    assert!((440.0..525.0).contains(&body_baseline));
    let second_line = formatted(&pages, "T", [160, 61, 18], 14.);
    assert!((32.0..44.0).contains(&(second_line - body_baseline)));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Glyph(glyph)
            if glyph.unicode == "日" && glyph.color == [25, 75, 140]
                && (280.0..468.0).contains(&glyph.x)
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Glyph(glyph) if glyph.unicode == "한"
            && glyph.y > second_line + 40. && (138.0..142.0).contains(&glyph.x)
    )));
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Glyph(glyph) if glyph.unicode == "노"
            && (148.0..152.0).contains(&glyph.x)
    )));
    let first_marker = formatted(&pages, "3", [75, 36, 128], 12.);
    let second_marker = formatted(&pages, "4", [75, 36, 128], 12.);
    assert!(second_marker > first_marker + 10.);
}

#[test]
fn pptx_edit_preserves_unaffected_runs_and_protects_fields() {
    let t = Temp::new();
    let path = t.0.join("rich-slide.pptx");
    let mut doc = Document::new(Kind::Presentation);
    formats::save(&mut doc, &path).unwrap();
    let Content::Slides(slides) = &doc.content else {
        panic!()
    };
    let part = slides[0].source_part.clone().unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut slide = package.get(&part).unwrap();
    let tree = slide
        .child_mut("cSld")
        .unwrap()
        .child_mut("spTree")
        .unwrap();
    let body = tree
        .elements_mut()
        .filter(|e| e.local() == "sp")
        .nth(1)
        .unwrap()
        .child_mut("txBody")
        .unwrap();
    let paragraph = body.child_mut("p").unwrap();
    paragraph.children.clear();
    for (value, property) in [("太字", "b"), ("日本", "i"), ("🦀", "u")] {
        let mut run = paragraph.new_child("r");
        let mut props = run.new_child("rPr");
        props.set(property, if property == "u" { "sng" } else { "1" });
        if property == "i" {
            props.set("sz", "2800");
            let mut fill = props.new_child("solidFill");
            fill.push(fill.new_child("srgbClr").with("val", "315E9A"));
            props.push(fill);
        }
        run.push(props);
        run.push(run.value_child("t", value));
        paragraph.push(run);
    }
    let mut field = paragraph
        .new_child("fld")
        .with("id", "{FC181215-B77B-43E0-B794-A2DA89D331EA}")
        .with("type", "slidenum");
    field.push(field.value_child("t", "1"));
    paragraph.push(field);
    package.put(&part, &slide);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].body = "太字中文🦀1".into();
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(&part).unwrap();
    let mut bodies = Vec::new();
    saved.all("txBody", &mut bodies);
    let paragraph = bodies[1].child("p").unwrap();
    let runs: Vec<_> = paragraph.elements().filter(|e| e.local() == "r").collect();
    assert_eq!(
        runs.iter().map(|r| r.text()).collect::<Vec<_>>(),
        ["太字", "中文", "🦀"]
    );
    assert_eq!(runs[0].child("rPr").unwrap().attr("b"), Some("1"));
    assert_eq!(runs[1].child("rPr").unwrap().attr("i"), Some("1"));
    assert_eq!(runs[2].child("rPr").unwrap().attr("u"), Some("sng"));
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyphs: Vec<_> = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if ["中", "文"].contains(&glyph.unicode.as_str()) => Some(glyph),
            _ => None,
        })
        .collect();
    assert_eq!(glyphs.len(), 2);
    assert!(
        glyphs
            .iter()
            .all(|glyph| glyph.color == [49, 94, 154] && glyph.size == 28.)
    );
    let before = std::fs::read(&path).unwrap();
    let Content::Slides(slides) = &mut doc.content else {
        panic!()
    };
    slides[0].body = "太字中文🦀2".into();
    assert!(
        formats::save(&mut doc, &path)
            .unwrap_err()
            .contains("フィールド")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn xls_conditional_outline_preserves_inside_cells_and_roundtrips() {
    let temp = Temp::new();
    let path = temp.0.join("outline.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for row in 1..=3 {
        for col in 1..=3 {
            sheets[0].ensure_cell(row, col).input = "1".into();
            sheets[0].ensure_cell(row, col + 3).input = "0".into();
        }
    }
    let side = DifferentialBorder {
        style: Some("thin".into()),
        color: Some([123, 61, 201]),
        ..Default::default()
    };
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "A1:C3".into(),
        outline_borders: true,
        stop_if_true: true,
        formulas: vec!["SUM(D1:D2)+0".into()],
        format: DifferentialStyle {
            fill: Some([211, 230, 219]),
            borders: DifferentialBorders {
                top: side.clone(),
                bottom: side.clone(),
                left: side.clone(),
                right: side,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    });
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let sheet = &sheets[0];
    assert!(sheet.conditional_rules[0].outline_borders);
    assert!(!sheet.conditional_borders.contains_key("B2"));
    assert!(sheet.conditional_cells["B2"].style.fill.is_some());
    assert_eq!(
        sheet.conditional_borders["A1"].left.style.as_deref(),
        Some("thin")
    );
    assert_eq!(
        sheet.conditional_borders["A1"].top.style.as_deref(),
        Some("thin")
    );
    assert_eq!(sheet.conditional_borders["A1"].right.style, None);
    assert_eq!(
        sheet.conditional_borders["C3"].bottom.style.as_deref(),
        Some("thin")
    );
    assert_eq!(
        sheet.conditional_borders["C3"].right.style.as_deref(),
        Some("thin")
    );
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 7).input = "1".into();
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "A1:G3".into(),
        priority: 2,
        format: DifferentialStyle {
            fill: Some([250, 140, 51]),
            ..Default::default()
        },
        ..Default::default()
    });
    let converted = temp.0.join("outline.xlsx");
    formats::save(&mut doc, &converted).unwrap();
    let mut reopened = formats::open(&converted).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let sheet = &sheets[0];
    assert_eq!(
        sheet.conditional_borders["A1"].left.style.as_deref(),
        Some("thin")
    );
    assert_eq!(
        sheet.conditional_borders["C3"].bottom.style.as_deref(),
        Some("thin")
    );
    assert!(!sheet.conditional_borders.contains_key("B2"));
    assert_eq!(
        sheet.conditional_cells["B2"].style.fill,
        Some([211, 230, 219])
    );
    assert_eq!(
        sheet.conditional_cells["G1"].style.fill,
        Some([250, 140, 51])
    );
    assert!(
        sheet
            .conditional_rules
            .iter()
            .any(|rule| rule.range == "B2" && rule.formulas == ["SUM(E2:E3)+0"])
    );
    sheets[0].ensure_cell(2, 5).input = "2".into();
    reopened.recalculate();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].conditional_cells["B2"].style.fill,
        Some([250, 140, 51])
    );
    assert_eq!(
        sheets[0].conditional_cells["A2"].style.fill,
        Some([211, 230, 219])
    );
}

#[test]
fn xls_conditional_absolute_threshold_tracks_source_cell() {
    let temp = Temp::new();
    let path = temp.0.join("reference-conditional.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 4).input = "10".into();
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "B2:B3".into(),
        operator: "between".into(),
        formulas: vec!["0".into(), "$D$1".into()],
        format: DifferentialStyle {
            fill: Some([57, 191, 122]),
            ..Default::default()
        },
        ..Default::default()
    });
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].conditional_rules[0].formulas, ["0", "$D$1"]);
    assert!(sheets[0].conditional_cells.contains_key("B3"));
    assert!(!sheets[0].conditional_cells.contains_key("B2"));
    sheets[0].ensure_cell(1, 4).input = "15".into();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert!(sheets[0].conditional_cells.contains_key("B2"));
    sheets[0].conditional_rules[0].formulas[1] = "D65536".into();
    let original = std::fs::read(&path).unwrap();
    assert!(formats::save(&mut doc, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn xls_builtin_text_and_blank_conditions_reopen_as_editable_rules() {
    let temp = Temp::new();
    let path = temp.0.join("builtin-conditional.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.ensure_cell(4, 2).input = "検査済".into();
    sheet.ensure_cell(1, 1).input = "検査*?\"~済".into();
    sheet.ensure_cell(2, 3).input = "入力済".into();
    sheet.ensure_cell(1, 5).input = "検査済".into();
    sheet.ensure_cell(2, 5).input = "確認前".into();
    sheet.ensure_cell(2, 6).input = "入力済".into();
    sheet.ensure_cell(1, 7).input = "aB日本語".into();
    sheet.ensure_cell(2, 7).input = "先頭Ab日本".into();
    sheet.ensure_cell(1, 8).input = "末尾\"🙂".into();
    sheet.ensure_cell(2, 8).input = "\"🙂末尾".into();
    sheet.ensure_cell(1, 9).input = "=1/0".into();
    sheet.ensure_cell(2, 9).input = "3".into();
    sheet.ensure_cell(1, 10).input = "#N/A".into();
    sheet.ensure_cell(2, 10).input = "4".into();
    let fill = [56, 143, 181];
    for (range, kind, text) in [
        ("B4 A1", "containsText", "検査*?\"~"),
        ("C1:C2", "containsBlanks", ""),
        ("E1:E2", "notContainsText", "検査"),
        ("F1:F2", "notContainsBlanks", ""),
        ("G1:G2", "beginsWith", "Ab日本"),
        ("H1:H2", "endsWith", "\"🙂"),
        ("I1:I2", "containsErrors", ""),
        ("J1:J2", "notContainsErrors", ""),
    ] {
        sheet.conditional_rules.push(ConditionalRule {
            range: range.into(),
            kind: kind.into(),
            text: text.into(),
            formulas: vec![],
            format: DifferentialStyle {
                fill: Some(fill),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    assert_eq!(
        sheet
            .conditional_rules
            .iter()
            .map(|rule| rule.kind.as_str())
            .collect::<Vec<_>>(),
        [
            "containsText",
            "containsBlanks",
            "notContainsText",
            "notContainsBlanks",
            "beginsWith",
            "endsWith",
            "containsErrors",
            "notContainsErrors"
        ]
    );
    assert_eq!(sheet.conditional_rules[0].text, "検査*?\"~");
    assert_eq!(sheet.conditional_cells["A1"].style.fill, Some(fill));
    assert!(!sheet.conditional_cells.contains_key("B4"));
    assert_eq!(sheet.conditional_cells["C1"].style.fill, Some(fill));
    assert!(!sheet.conditional_cells.contains_key("C2"));
    assert!(!sheet.conditional_cells.contains_key("E1"));
    assert_eq!(sheet.conditional_cells["E2"].style.fill, Some(fill));
    assert!(!sheet.conditional_cells.contains_key("F1"));
    assert_eq!(sheet.conditional_cells["F2"].style.fill, Some(fill));
    assert_eq!(sheet.conditional_cells["G1"].style.fill, Some(fill));
    assert!(!sheet.conditional_cells.contains_key("G2"));
    assert_eq!(sheet.conditional_cells["H1"].style.fill, Some(fill));
    assert!(!sheet.conditional_cells.contains_key("H2"));
    assert_eq!(sheet.conditional_rules[5].text, "\"🙂");
    assert_eq!(sheet.conditional_cells["I1"].style.fill, Some(fill));
    assert!(!sheet.conditional_cells.contains_key("I2"));
    assert!(!sheet.conditional_cells.contains_key("J1"));
    assert_eq!(sheet.conditional_cells["J2"].style.fill, Some(fill));
    sheet.ensure_cell(4, 2).input = "再検査*?\"~".into();
    sheet.ensure_cell(2, 9).input = "=1/0".into();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].conditional_cells["B4"].style.fill, Some(fill));
    assert_eq!(sheets[0].conditional_cells["I2"].style.fill, Some(fill));
}

#[test]
fn xls_conditional_text_preserves_unicode_and_quotes() {
    let temp = Temp::new();
    let path = temp.0.join("text-conditional.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (row, col, value) in [
        (1, 1, "日本語 \"確認\" 🦀"),
        (2, 1, "日本語"),
        (1, 3, "中文🙂"),
        (2, 3, "한국어"),
        (1, 5, "検査済み"),
        (2, 5, "確認前"),
    ] {
        sheets[0].ensure_cell(row, col).input = value.into();
    }
    let fill = [46, 165, 110];
    for (range, kind, operator, formula) in [
        ("A1:A2", "cellIs", "equal", "\"日本語 \"\"確認\"\" 🦀\""),
        (
            "C1:C2",
            "expression",
            "",
            "AND(EXACT(C1,\"中文\"&\"🙂\"),NOT(ISERROR(FIND(\"文\",C1,2))))",
        ),
        ("E1:E2", "expression", "", "ISNUMBER(SEARCH(\"検査\",E1))"),
    ] {
        sheets[0].conditional_rules.push(ConditionalRule {
            range: range.into(),
            kind: kind.into(),
            operator: operator.into(),
            formulas: vec![formula.into()],
            format: DifferentialStyle {
                fill: Some(fill),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].conditional_rules[0].formulas,
        ["\"日本語 \"\"確認\"\" 🦀\""]
    );
    assert_eq!(sheets[0].conditional_cells["A1"].style.fill, Some(fill));
    assert_eq!(sheets[0].conditional_cells["C1"].style.fill, Some(fill));
    assert!(!sheets[0].conditional_cells.contains_key("A2"));
    assert!(!sheets[0].conditional_cells.contains_key("C2"));
    assert!(sheets[0].conditional_cells.contains_key("E1"));
    assert!(!sheets[0].conditional_cells.contains_key("E2"));
    sheets[0].ensure_cell(2, 3).input = "中文🙂".into();
    sheets[0].ensure_cell(2, 5).input = "再検査".into();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].conditional_cells["C2"].style.fill, Some(fill));
    assert_eq!(sheets[0].conditional_cells["E2"].style.fill, Some(fill));
}

#[test]
fn xls_conditional_comparison_preserves_calculated_thresholds() {
    let temp = Temp::new();
    let path = temp.0.join("calculated-threshold.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (row, col, value) in [(2, 3, "2"), (2, 4, "6"), (3, 3, "7"), (3, 4, "9")] {
        sheets[0].ensure_cell(row, col).input = value.into();
    }
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "B2:B3".into(),
        operator: "between".into(),
        formulas: vec!["AVERAGE($C2:D2)+1".into(), "MAX($C2:D2)*2".into()],
        format: DifferentialStyle {
            fill: Some([59, 144, 104]),
            ..Default::default()
        },
        ..Default::default()
    });
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].conditional_rules[0].formulas,
        ["AVERAGE($C2:D2)+1", "MAX($C2:D2)*2"]
    );
    assert!(sheets[0].conditional_cells.contains_key("B2"));
    assert!(!sheets[0].conditional_cells.contains_key("B3"));
    sheets[0].ensure_cell(3, 4).input = "5".into();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].conditional_cells["B3"].style.fill,
        Some([59, 144, 104])
    );
}

#[test]
fn xls_conditional_formula_recalculates_comparison_after_reopen() {
    let temp = Temp::new();
    let path = temp.0.join("formula-conditional.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(2, 1).input = "10".into();
    sheets[0].ensure_cell(3, 1).input = "7".into();
    for (row, col, value) in [(2, 3, "5"), (2, 4, "7"), (3, 3, "4"), (3, 4, "4")] {
        sheets[0].ensure_cell(row, col).input = value.into();
    }
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "B2:B3".into(),
        kind: "expression".into(),
        operator: String::new(),
        formulas: vec!["AND(B2>ABS($A2)+1,OR(B2=12,NOT(B2>8)),SUM($C2:D2)=B2,MIN($C2:D2)<=MAX($C2:D2),COUNT($C2:D2)=2,AVERAGE($C2:D2)>0)".into()],
        format: DifferentialStyle { fill: Some([21, 140, 90]), ..Default::default() },
        ..Default::default()
    });
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let formula = &sheets[0].conditional_rules[0].formulas[0];
    for function in ["SUM", "MIN", "MAX", "COUNT", "AVERAGE"] {
        assert!(
            formula.contains(&format!("{function}($C2:D2)")),
            "{formula}"
        );
    }
    assert!(sheets[0].conditional_cells.contains_key("B2"));
    assert!(!sheets[0].conditional_cells.contains_key("B3"));
    sheets[0].ensure_cell(3, 1).input = "5".into();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].conditional_cells["B3"].style.fill,
        Some([21, 140, 90])
    );
}

#[test]
fn xls_conditional_relative_threshold_moves_with_each_cell() {
    let temp = Temp::new();
    let path = temp.0.join("relative-conditional.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (row, value) in [(2, "11"), (3, "9"), (4, "19")] {
        sheets[0].ensure_cell(row, 1).input = value.into();
    }
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "B2:B4".into(),
        operator: "greaterThan".into(),
        formulas: vec!["A2".into()],
        format: DifferentialStyle {
            fill: Some([102, 201, 152]),
            ..Default::default()
        },
        ..Default::default()
    });
    for reference in ["A2", "$A2"] {
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].conditional_rules[0].formulas[0] = reference.into();
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].conditional_rules[0].formulas, [reference]);
        assert!(sheets[0].conditional_cells.contains_key("B2"));
        assert!(!sheets[0].conditional_cells.contains_key("B3"));
        assert!(sheets[0].conditional_cells.contains_key("B4"));
    }
}

#[test]
fn xls_numeric_conditional_fill_roundtrips_and_updates_after_edit() {
    let temp = Temp::new();
    let path = temp.0.join("numeric-conditional.xls");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let fill = [33, 166, 88];
    let pattern = StripeFill::from_code(16, [29, 68, 122], [231, 211, 128]).unwrap();
    let border = DifferentialBorders {
        diagonal: DifferentialBorder {
            style: Some("dashDot".into()),
            color: Some([185, 67, 27]),
            ..Default::default()
        },
        diagonal_up: Some(true),
        diagonal_down: Some(false),
        top: DifferentialBorder {
            style: Some("double".into()),
            color: Some([31, 84, 160]),
            ..Default::default()
        },
        left: DifferentialBorder {
            style: Some("none".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "B2:B3 D2:D3".into(),
        operator: "between".into(),
        formulas: vec!["9.5".into(), "12".into()],
        format: DifferentialStyle {
            fill: Some(fill),
            number_format: Some("0.00".into()),
            borders: border.clone(),
            bold: Some(true),
            italic: Some(false),
            strike: Some(true),
            underline: Some("double".into()),
            color: Some([161, 40, 77]),
            ..Default::default()
        },
        ..Default::default()
    });
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "B4".into(),
        operator: "greaterThan".into(),
        formulas: vec!["10".into()],
        priority: 2,
        format: DifferentialStyle {
            stripe_fill: Some(pattern),
            number_format: Some("0.0\" 個\"".into()),
            ..Default::default()
        },
        ..Default::default()
    });
    formats::save(&mut doc, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let rule = &sheets[0].conditional_rules[0];
    assert_eq!(rule.range, "B2:B3 D2:D3");
    assert_eq!(rule.operator, "between");
    assert_eq!(rule.formulas, ["9.5", "12"]);
    assert_eq!(rule.format.fill, Some(fill));
    assert_eq!(rule.format.number_format.as_deref(), Some("0.00"));
    assert_eq!(rule.format.borders, border);
    assert_eq!(rule.format.bold, Some(true));
    assert_eq!(rule.format.italic, Some(false));
    assert_eq!(rule.format.strike, Some(true));
    assert_eq!(rule.format.underline.as_deref(), Some("double"));
    assert_eq!(sheets[0].conditional_cells["B2"].style.color, [161, 40, 77]);
    assert!(sheets[0].conditional_cells["B2"].style.bold);
    assert!(sheets[0].conditional_cells["B2"].style.strike);
    assert_eq!(
        sheets[0].conditional_borders["B2"].top.color,
        border.top.color
    );
    assert_eq!(
        sheets[0].conditional_borders["B2"].left.style.as_deref(),
        Some("none")
    );
    assert_eq!(sheets[0].conditional_cells["B2"].display, "12.00");
    assert_eq!(sheets[0].conditional_cells["B4"].display, "20.0 個");
    assert_eq!(sheets[0].conditional_cells["B2"].style.fill, Some(fill));
    assert_eq!(
        sheets[0].conditional_rules[1].format.stripe_fill,
        Some(pattern)
    );
    assert_eq!(
        sheets[0].conditional_cells["B4"].style.stripe_fill,
        Some(pattern)
    );
    assert!(!sheets[0].conditional_cells.contains_key("B3"));
    sheets[0].ensure_cell(3, 2).input = "11".into();
    formats::save(&mut reopened, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].conditional_cells["B3"].style.fill, Some(fill));
    assert_eq!(
        sheets[0].conditional_borders["B3"].top.style.as_deref(),
        Some("double")
    );
    assert_eq!(sheets[0].conditional_borders["B3"].diagonal_up, Some(true));
    assert_eq!(
        sheets[0].conditional_borders["B3"].diagonal_down,
        Some(false)
    );
    assert_eq!(
        sheets[0].conditional_borders["B3"].diagonal.color,
        border.diagonal.color
    );
    assert_eq!(
        sheets[0].conditional_cells["B4"].style.stripe_fill,
        Some(pattern)
    );
}

#[test]
fn xls_save_preserves_destination_when_sheet_edits_require_xlsx() {
    let temp = Temp::new();
    let path = temp.0.join("original.xls");
    formats::save(&mut book(), &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    for conditional in [true, false] {
        let mut doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        if conditional {
            sheets[0].conditional_rules.push(ConditionalRule {
                range: "B2:B3".into(),
                kind: "expression".into(),
                operator: String::new(),
                formulas: vec!["10".into()],
                format: DifferentialStyle {
                    bold: Some(true),
                    ..Default::default()
                },
                ..Default::default()
            });
        } else {
            sheets[0].shapes.push(Shape::new(
                "長方形",
                "rect",
                DrawingAnchor::Absolute {
                    x: 10.,
                    y: 10.,
                    width: 60.,
                    height: 30.,
                },
                0,
            ));
        }
        doc.dirty = true;
        let error = formats::save(&mut doc, &path).unwrap_err().to_string();
        assert!(error.contains(if conditional {
            "条件付き書式"
        } else {
            "図形"
        }));
        assert!(doc.dirty);
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let fallback = temp.0.join(format!("converted-{conditional}.xlsx"));
        formats::save(&mut doc, &fallback).unwrap();
        let reopened = formats::open(&fallback).unwrap();
        let Content::Sheets(sheets) = reopened.content else {
            panic!()
        };
        if conditional {
            assert_eq!(sheets[0].conditional_rules[0].formulas, ["10"]);
        } else {
            assert_eq!(sheets[0].shapes[0].name, "長方形");
        }
    }
}

#[test]
fn legacy_xls_values_are_readable_by_calamine() {
    use calamine::Reader;
    let t = Temp::new();
    let p = t.0.join("legacy.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        for (a, v) in [("A1", "日本語 🦀"), ("B2", "42.5")] {
            s[0].cells.insert(
                a.into(),
                Cell {
                    input: v.into(),
                    ..Default::default()
                },
            );
        }
    }
    formats::save(&mut d, &p).unwrap();
    let mut xl = calamine::open_workbook_auto(&p).unwrap();
    let range = xl.worksheet_range("Sheet1").unwrap();
    assert_eq!(range.get_value((0, 0)).unwrap().to_string(), "日本語 🦀");
    assert_eq!(range.get_value((1, 1)).unwrap().to_string(), "42.5");
}
#[test]
fn unsupported_legacy_writes_do_not_create_fake_files() {
    let t = Temp::new();
    let p = t.0.join("bad.doc");
    let mut d = Document::new(Kind::Document);
    d.print.header = "未対応の新規DOCヘッダー".into();
    assert!(formats::save(&mut d, &p).is_err());
    assert!(!p.exists());
    let mut d = book();
    if let Content::Sheets(ss) = &mut d.content {
        ss[0].cells.get_mut("B4").unwrap().input = "=LAMBDA(x,x+1)(2)".into();
    }
    assert!(formats::save(&mut d, &t.0.join("formulas.xls")).is_err());
}
#[test]
fn charts_survive_save_and_reopen() {
    let t = Temp::new();
    let p = t.0.join("chart.xlsx");
    let export_chart = |input: &std::path::Path, option: &str| {
        let output = t.0.join("selected-chart.pdf");
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_wxele"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let result = command
            .arg("--export")
            .arg(input)
            .arg(&output)
            .args(["--sheet", "Sheet1", option, "1"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).starts_with("1 pages"));
        assert!(std::fs::read(output).unwrap().starts_with(b"%PDF-"));
    };
    let mut d = book();
    if let Content::Sheets(s) = &mut d.content {
        s[0].charts.push(Chart::new("売上", "棒", "A1:B3"));
    }
    formats::save(&mut d, &p).unwrap();
    export_chart(&p, "--chart");
    let d = formats::open(&p).unwrap();
    if let Content::Sheets(s) = d.content {
        assert_eq!(s[0].charts.len(), 1);
        assert_eq!(s[0].charts[0].title, "売上");
    }
    let mut package = Package::read(&p).unwrap();
    {
        let mut configured = package.clone();
        let part = configured
            .parts
            .keys()
            .find(|part| part.starts_with("xl/charts/") && part.ends_with(".xml"))
            .unwrap()
            .clone();
        let mut chart = configured.get(&part).unwrap();
        let mut settings = chart.new_child("printSettings");
        let mut header = chart.new_child("headerFooter").with("differentFirst", "1");
        for (name, value) in [
            ("oddHeader", "通常ヘッダー"),
            ("firstHeader", "&L専用ヘッダー &A&R&G"),
            ("firstFooter", "グラフ &P / &N"),
        ] {
            let mut field = chart.new_child(name);
            field.children.push(Node::Text(value.into()));
            header.push(field);
        }
        settings.push(header);
        settings.push(
            chart
                .new_child("pageMargins")
                .with("l", "0.75")
                .with("r", "0.75"),
        );
        settings.push(
            chart
                .new_child("pageSetup")
                .with("paperSize", "5")
                .with("orientation", "portrait")
                .with("blackAndWhite", "1")
                .with("useFirstPageNumber", "1")
                .with("firstPageNumber", "7")
                .with("horizontalDpi", "300")
                .with("verticalDpi", "600"),
        );
        chart.set(
            "xmlns:r",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        );
        settings.push(chart.new_child("legacyDrawingHF").with("r:id", "headerVml"));
        chart.remove("printSettings");
        chart.push(settings);
        configured.put(&part, &chart);
        let (folder, filename) = part.rsplit_once('/').unwrap();
        let chart_rels = format!("{folder}/_rels/{filename}.rels");
        let mut relations = configured.get(&chart_rels).unwrap_or_else(|_| {
            Element::new("Relationships").with(
                "xmlns",
                "http://schemas.openxmlformats.org/package/2006/relationships",
            )
        });
        relations.push(Element::new("Relationship").with("Id", "headerVml")
            .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing")
            .with("Target", "../drawings/test-chart-header.vml"));
        configured.put(&chart_rels, &relations);
        configured.parts.insert("xl/drawings/test-chart-header.vml".into(), br#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"><v:shape id="RHFIRST" style="width:18pt;height:12pt"><v:imagedata o:relid="image"/></v:shape></xml>"#.to_vec());
        configured.parts.insert("xl/drawings/_rels/test-chart-header.vml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="image" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/test-chart-header.png"/></Relationships>"#.to_vec());
        let image_path = t.0.join("chart-header.png");
        image::RgbaImage::from_pixel(24, 16, image::Rgba([23, 45, 67, 255]))
            .save(&image_path)
            .unwrap();
        configured.parts.insert(
            "xl/media/test-chart-header.png".into(),
            std::fs::read(image_path).unwrap(),
        );
        let path = t.0.join("chart-print-settings.xlsx");
        configured.write(&path).unwrap();
        let doc = formats::open(&path).unwrap();
        let mut engine = TextEngine::default();
        let pages = layout::print_pages_for(
            &doc,
            &mut engine,
            layout::PrintScope::Chart { sheet: 0, chart: 0 },
        )
        .unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!([pages[0].width, pages[0].height], [612., 1008.]);
        assert!(
            matches!(pages[0].draws.first(), Some(Draw::Clip { x, .. }) if (*x - 54.).abs() < 0.01)
        );
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::PrintResolution([Some(300), Some(600)])))
        );
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Grayscale))
        );
        let sheet_pages =
            layout::pages_for(&doc, &mut engine, layout::PrintScope::Sheet(0)).unwrap();
        assert_ne!([sheet_pages[0].width, sheet_pages[0].height], [612., 1008.]);
        let text = |pages: &[layout::Page]| {
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .filter_map(|draw| match draw {
                    Draw::Glyph(g) => Some(g.unicode.as_str()),
                    _ => None,
                })
                .collect::<String>()
        };
        assert!(text(&pages).contains("専用ヘッダー Sheet1"));
        assert!(text(&pages).contains("グラフ 7 / 1"));
        assert!(!text(&pages).contains("通常ヘッダー"));
        assert!(!text(&sheet_pages).contains("専用ヘッダー"));
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { w, h, image, .. }
            if *w == 18. && *h == 12. && image.pixels[0] == 23))
        );
    }
    {
        let mut dedicated = package.clone();
        let mut workbook = dedicated.get("xl/workbook.xml").unwrap();
        let mut rels = dedicated.get("xl/_rels/workbook.xml.rels").unwrap();
        let sheet_rel = rels
            .elements()
            .find(|rel| rel.attr("Type").unwrap_or("").ends_with("/worksheet"))
            .unwrap();
        let worksheet =
            formats::resolve_part("xl/workbook.xml", sheet_rel.attr("Target").unwrap()).unwrap();
        let source = dedicated.get(&worksheet).unwrap();
        let part = "xl/chartsheets/test.xml";
        let mut root = Element::new("chartsheet")
            .with(
                "xmlns",
                "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
            )
            .with(
                "xmlns:r",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
            );
        root.push(
            Element::new("pageSetup")
                .with("paperSize", "1")
                .with("orientation", "landscape"),
        );
        root.push(source.child("drawing").unwrap().clone());
        dedicated.put(part, &root);
        let raw = dedicated.parts[part].clone();
        let (directory, file) = worksheet.rsplit_once('/').unwrap();
        let drawing_rels = dedicated.parts[&format!("{directory}/_rels/{file}.rels")].clone();
        dedicated
            .parts
            .insert("xl/chartsheets/_rels/test.xml.rels".into(), drawing_rels);
        formats::add_type(
            &mut dedicated,
            &format!("/{part}"),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml",
        )
        .unwrap();
        workbook.child_mut("sheets").unwrap().push(
            Element::new("sheet")
                .with("name", "専用グラフ")
                .with("sheetId", "99")
                .with("r:id", "chartSheetTest"),
        );
        rels.push(Element::new("Relationship")
            .with("Id", "chartSheetTest")
            .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet")
            .with("Target", "chartsheets/test.xml"));
        dedicated.put("xl/workbook.xml", &workbook);
        dedicated.put("xl/_rels/workbook.xml.rels", &rels);
        {
            let mut without_setup = dedicated.clone();
            let mut root = without_setup.get(part).unwrap();
            root.remove("pageSetup");
            without_setup.put(part, &root);
            let path = t.0.join("chart-sheet-default-paper.xlsx");
            without_setup.write(&path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            assert_eq!(sheets[1].print.paper, "A4");
            sheets[1].print.copies = 2;
            formats::save(&mut doc, &path).unwrap();
            let doc = formats::open(&path).unwrap();
            let pages = layout::pages_for(
                &doc,
                &mut TextEngine::default(),
                layout::PrintScope::Sheet(1),
            )
            .unwrap();
            assert_eq!((pages[0].width, pages[0].height), (595.28, 841.89));
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(sheets[1].print.copies, 2);
        }
        {
            let mut invalid = dedicated.clone();
            let mut chart_sheet = invalid.get(part).unwrap();
            let setup = chart_sheet.child_mut("pageSetup").unwrap();
            setup.set("copies", "32768");
            setup.set("useFirstPageNumber", "1");
            setup.set("firstPageNumber", "65535");
            setup.set("horizontalDpi", "-300");
            setup.set("paperSize", " 009 ");
            chart_sheet.push(Element::new("pageMargins").with("left", "-1"));
            invalid.put(part, &chart_sheet);
            let path = t.0.join("chart-sheet-invalid-print.xlsx");
            invalid.write(&path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[1].print.copies, 1);
            assert_eq!(sheets[1].print.first_page_number, Some(1));
            let chart_part = sheets[1].charts[0].source_part.clone().unwrap();
            let pages = layout::pages_for(
                &doc,
                &mut TextEngine::default(),
                layout::PrintScope::Sheet(1),
            )
            .unwrap();
            assert_eq!(pages.len(), 1);
            assert!(pages[0].width > pages[0].height);
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[1].print.custom_paper = Some([400., 600.]);
            formats::save(&mut doc, &path).unwrap();
            let saved_package = Package::read(&path).unwrap();
            assert_eq!(saved_package.parts[&chart_part], invalid.parts[&chart_part]);
            let saved = saved_package.get(part).unwrap();
            let setup = saved.child("pageSetup").unwrap();
            assert_eq!(setup.attr("copies"), Some("1"));
            assert_eq!(setup.attr("firstPageNumber"), Some("1"));
            assert_eq!(setup.attr("horizontalDpi"), None);
            assert_eq!(setup.attr("orientation"), Some("landscape"));
            assert_eq!(setup.attr("paperSize"), Some(" 009 "));
            let margins = saved.child("pageMargins").unwrap();
            for side in ["left", "right", "top", "bottom"] {
                assert_eq!(margins.attr(side), Some("0.5"));
            }
            for side in ["header", "footer"] {
                assert!((margins.attr(side).unwrap().parse::<f32>().unwrap() - 0.2).abs() < 1e-6);
            }
            let reopened = formats::open(&path).unwrap();
            let pages = layout::pages_for(
                &reopened,
                &mut TextEngine::default(),
                layout::PrintScope::Sheet(1),
            )
            .unwrap();
            assert_eq!([pages[0].width, pages[0].height], [600., 400.]);
            assert!(!reopened.warnings.iter().any(|warning| {
                warning.contains("不正な印刷部数")
                    || warning.contains("不正な開始ページ番号")
                    || warning.contains("不正な印刷余白")
                    || warning.contains("horizontalDpi")
            }));
        }
        {
            let mut with_printer = dedicated.clone();
            let mut chart_sheet = with_printer.get(part).unwrap();
            let printer_part = "xl/printerSettings/shared.bin";
            let mut device = vec![0; 224];
            for (offset, value) in [
                (64, 0x0401u16),
                (68, 220),
                (70, 4),
                (72, 0x250d),
                (76, 2),
                (80, 3100),
                (82, 1900),
                (86, 4),
                (90, 600),
                (96, 1200),
            ] {
                device[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
            }
            device[220..].copy_from_slice(&[17, 28, 39, 50]);
            let rel_part = "xl/chartsheets/_rels/test.xml.rels";
            let mut rels = with_printer.get(rel_part).unwrap();
            rels.push(rels.new_child("Relationship")
                .with("Id", "linkedPrinter")
                .with("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings")
                .with("Target", "../printerSettings/shared.bin"));
            chart_sheet
                .child_mut("pageSetup")
                .unwrap()
                .set("r:id", "linkedPrinter");
            let setup = chart_sheet.child_mut("pageSetup").unwrap();
            setup.set("paperSize", "0");
            setup.set("orientation", " landscape ");
            with_printer.put(part, &chart_sheet);
            with_printer.put(rel_part, &rels);
            with_printer
                .parts
                .insert(printer_part.into(), device.clone());
            formats::add_type(
                &mut with_printer,
                &format!("/{printer_part}"),
                "application/vnd.openxmlformats-officedocument.spreadsheetml.printerSettings",
            )
            .unwrap();
            let printer_path = t.0.join("chart-sheet-printer.xlsx");
            with_printer.write(&printer_path).unwrap();
            let standard_path = t.0.join("chart-sheet-standard-printer.xlsx");
            let mut standard = with_printer.clone();
            let mut standard_device = device.clone();
            standard_device[72..74].copy_from_slice(&0x2503u16.to_le_bytes());
            standard_device[78..80].copy_from_slice(&5u16.to_le_bytes());
            standard.parts.insert(printer_part.into(), standard_device);
            let mut standard_sheet = standard.get(part).unwrap();
            standard_sheet
                .child_mut("pageSetup")
                .unwrap()
                .set("paperSize", "1");
            standard.put(part, &standard_sheet);
            standard.write(&standard_path).unwrap();
            let mut standard_doc = formats::open(&standard_path).unwrap();
            let Content::Sheets(sheets) = &mut standard_doc.content else {
                unreachable!()
            };
            sheets[1].print.paper = "Legal".into();
            sheets[1].print.automatic_paper = true;
            formats::save(&mut standard_doc, &standard_path).unwrap();
            let reopened = formats::open(&standard_path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert!(sheets[1].print.automatic_paper);
            assert_eq!(sheets[1].print.paper, "Legal");
            let pages = layout::pages_for(
                &reopened,
                &mut TextEngine::default(),
                layout::PrintScope::Sheet(1),
            )
            .unwrap();
            assert_eq!((pages[0].width, pages[0].height), (1008., 612.));
            let explicit_default_path = t.0.join("chart-sheet-default-dpi.xlsx");
            let mut explicit_default = with_printer.clone();
            let mut default_sheet = explicit_default.get(part).unwrap();
            default_sheet
                .child_mut("pageSetup")
                .unwrap()
                .set("horizontalDpi", " 0 ");
            default_sheet
                .child_mut("pageSetup")
                .unwrap()
                .remove_attribute("orientation");
            explicit_default.put(part, &default_sheet);
            explicit_default.write(&explicit_default_path).unwrap();
            let mut default_doc = formats::open(&explicit_default_path).unwrap();
            let Content::Sheets(sheets) = &mut default_doc.content else {
                panic!()
            };
            assert_eq!(sheets[1].print.print_dpi, [None, Some(1200)]);
            assert!(sheets[1].print.landscape);
            sheets[1].print.copies = 2;
            formats::save(&mut default_doc, &explicit_default_path).unwrap();
            let default_doc = formats::open(&explicit_default_path).unwrap();
            let Content::Sheets(sheets) = &default_doc.content else {
                panic!()
            };
            assert_eq!(sheets[1].print.print_dpi, [None, Some(1200)]);
            assert_eq!(sheets[1].print.copies, 2);
            let saved = default_doc.package.as_ref().unwrap();
            assert_eq!(saved.parts[printer_part], device);
            let saved_sheet = saved.get(part).unwrap();
            let setup = saved_sheet.child("pageSetup").unwrap();
            assert_eq!(setup.attr("horizontalDpi"), Some(" 0 "));
            assert_eq!(setup.attr("orientation"), None);
            assert_eq!(setup.attr("r:id"), Some("linkedPrinter"));
            let mut explicit_portrait = default_doc.clone();
            let Content::Sheets(sheets) = &mut explicit_portrait.content else {
                unreachable!()
            };
            sheets[1].print.landscape = false;
            formats::save(&mut explicit_portrait, &explicit_default_path).unwrap();
            let saved = Package::read(&explicit_default_path)
                .unwrap()
                .get(part)
                .unwrap();
            assert_eq!(
                saved.child("pageSetup").unwrap().attr("orientation"),
                Some("portrait")
            );
            let mut printer_doc = formats::open(&printer_path).unwrap();
            let Content::Sheets(sheets) = &mut printer_doc.content else {
                panic!()
            };
            assert_eq!(sheets[1].print.print_dpi, [Some(600), Some(1200)]);
            assert_eq!(
                sheets[1].print.size(),
                (3100. * 72. / 254., 1900. * 72. / 254.)
            );
            sheets[1].print.print_dpi[0] = None;
            sheets[1].print.paper = "Letter".into();
            sheets[1].print.automatic_paper = false;
            sheets[1].print.custom_paper = None;
            formats::save(&mut printer_doc, &printer_path).unwrap();
            let Content::Sheets(sheets) = &printer_doc.content else {
                panic!()
            };
            assert_eq!(sheets[1].print.print_dpi, [None, Some(1200)]);
            assert_eq!(sheets[1].print.copies, 4);
            let reopened = formats::open(&printer_path).unwrap();
            let pages = layout::pages_for(
                &reopened,
                &mut TextEngine::default(),
                layout::PrintScope::Sheet(1),
            )
            .unwrap();
            assert_eq!((pages[0].width, pages[0].height), (792., 612.));
            let saved = Package::read(&printer_path).unwrap();
            assert!(!saved.parts.contains_key(printer_part));
            let mut expected = device;
            expected[72..74].copy_from_slice(&0x210du16.to_le_bytes());
            assert!(
                saved
                    .parts
                    .iter()
                    .any(|(name, bytes)| name.starts_with("xl/printerSettings/")
                        && *bytes == expected)
            );
            let setup = saved.get(part).unwrap();
            assert_eq!(
                setup.child("pageSetup").unwrap().attr("horizontalDpi"),
                None
            );
        }
        let path = t.0.join("chart-sheet.xlsx");
        dedicated.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let automatic_path = t.0.join("chart-sheet-auto-paper.xlsx");
        let mut automatic = doc.clone();
        let Content::Sheets(sheets) = &mut automatic.content else {
            unreachable!()
        };
        sheets[1].print.paper = "Letter".into();
        sheets[1].print.automatic_paper = true;
        formats::save(&mut automatic, &automatic_path).unwrap();
        let saved = Package::read(&automatic_path).unwrap().get(part).unwrap();
        assert_eq!(
            saved.child("pageSetup").unwrap().attr("paperSize"),
            Some("0")
        );
        let reopened = formats::open(&automatic_path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert!(sheets[1].print.automatic_paper);
        assert_eq!(sheets[1].print.paper, "Letter");
        let mut engine = TextEngine::default();
        let pages = layout::pages_for(&doc, &mut engine, layout::PrintScope::Sheet(1)).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!([pages[0].width, pages[0].height], [792., 612.]);
        assert_eq!(pages[0].label, "専用グラフ");
        assert!(
            layout::pages_for(
                &doc,
                &mut engine,
                layout::PrintScope::Selection {
                    sheet: 1,
                    area: (1, 1, 1, 1)
                }
            )
            .is_err()
        );
        formats::save(&mut doc, &path).unwrap();
        assert_eq!(Package::read(&path).unwrap().parts[part], raw);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        let settings = &mut sheets[1].print;
        settings.landscape = false;
        settings.paper = "Legal".into();
        settings.margin = 48.;
        settings.black_and_white = true;
        settings.draft = true;
        settings.copies = 2;
        settings.print_dpi = [Some(300), Some(600)];
        settings.first_page_number = Some(8);
        settings.footer = "Page &P".into();
        formats::save(&mut doc, &path).unwrap();
        let saved = Package::read(&path).unwrap();
        let chart_sheet = saved.get(part).unwrap();
        let setup = chart_sheet.child("pageSetup").unwrap();
        assert_eq!(setup.attr("orientation"), Some("portrait"));
        assert_eq!(setup.attr("paperSize"), Some("5"));
        assert_eq!(setup.attr("copies"), Some("2"));
        assert_eq!(setup.attr("horizontalDpi"), Some("300"));
        assert_eq!(setup.attr("verticalDpi"), Some("600"));
        assert_eq!(setup.attr("firstPageNumber"), Some("8"));
        assert_eq!(setup.attr("scale"), None);
        assert_eq!(
            chart_sheet.child("drawing").unwrap().attrs,
            root.child("drawing").unwrap().attrs
        );
        let reopened = formats::open(&path).unwrap();
        let pages =
            layout::pages_for(&reopened, &mut engine, layout::PrintScope::Sheet(1)).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!([pages[0].width, pages[0].height], [612., 1008.]);
        assert!(
            matches!(pages[0].draws.first(), Some(Draw::Clip { x, .. }) if (*x - 48.).abs() < 0.01)
        );
        let text = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert!(text.contains("Page 8"), "{text}");
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[1].print.first_page_number = None;
        sheets[1].print.print_dpi = [None; 2];
        formats::save(&mut doc, &path).unwrap();
        let saved = Package::read(&path).unwrap().get(part).unwrap();
        let setup = saved.child("pageSetup").unwrap();
        assert_eq!(setup.attr("firstPageNumber"), None);
        assert_eq!(setup.attr("horizontalDpi"), None);
        let saved_bytes = std::fs::read(&path).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[1].print.range = "A1:B2".into();
        assert!(
            formats::save(&mut doc, &path)
                .unwrap_err()
                .contains("グラフシート")
        );
        assert_eq!(std::fs::read(&path).unwrap(), saved_bytes);
    }
    let drawing_part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/drawings/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = package.get(&drawing_part).unwrap();
    let anchor = drawing.elements_mut().next().unwrap();
    let mut frame = anchor.child("graphicFrame").unwrap().clone();
    let transform = frame.child_mut("xfrm").unwrap();
    transform.child_mut("off").unwrap().set("x", "200");
    transform.child_mut("off").unwrap().set("y", "100");
    transform.child_mut("ext").unwrap().set("cx", "600");
    transform.child_mut("ext").unwrap().set("cy", "700");
    let mut group = Element::new("xdr:grpSp");
    let mut nv = Element::new("xdr:nvGrpSpPr");
    nv.push(
        Element::new("xdr:cNvPr")
            .with("id", "999")
            .with("name", "Grouped chart"),
    );
    nv.push(Element::new("xdr:cNvGrpSpPr"));
    group.push(nv);
    let mut properties = Element::new("xdr:grpSpPr");
    let mut transform = Element::new("a:xfrm");
    transform.push(Element::new("a:off").with("x", "0").with("y", "0"));
    transform.push(Element::new("a:ext").with("cx", "1000").with("cy", "1000"));
    transform.push(Element::new("a:chOff").with("x", "0").with("y", "0"));
    transform.push(
        Element::new("a:chExt")
            .with("cx", "1000")
            .with("cy", "1000"),
    );
    properties.push(transform);
    group.push(properties);
    group.push(frame);
    anchor.remove("graphicFrame");
    let client = anchor.child("clientData").unwrap().clone();
    anchor.remove("clientData");
    anchor.push(group);
    anchor.push(client);
    package.put(&drawing_part, &drawing);
    package.write(&p).unwrap();
    let mut grouped = formats::open(&p).unwrap();
    let check = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert!(sheets[0].charts.is_empty());
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let text = pages
            .iter()
            .flat_map(|page| &page.draws)
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert_eq!(text.matches("売上").count(), 1);
    };
    check(&grouped);
    let chart_part = package
        .parts
        .keys()
        .find(|part| part.starts_with("xl/charts/") && part.ends_with(".xml"))
        .unwrap()
        .clone();
    let cached_value = |package: &Package| {
        let xml = package.get(&chart_part).unwrap();
        let cache = xml
            .child("chart")
            .unwrap()
            .child("plotArea")
            .unwrap()
            .child("barChart")
            .unwrap()
            .child("ser")
            .unwrap()
            .child("val")
            .unwrap()
            .child("numRef")
            .unwrap()
            .child("numCache")
            .unwrap();
        cache
            .elements()
            .find(|point| point.attr("idx") == Some("1"))
            .unwrap()
            .child("v")
            .unwrap()
            .text()
    };
    assert_ne!(cached_value(&package), "4321");
    let Content::Sheets(sheets) = &mut grouped.content else {
        unreachable!()
    };
    sheets[0].cells.get_mut("B2").unwrap().input = "4321".into();
    grouped.recalculate();
    let saved = t.0.join("grouped-chart.xlsx");
    formats::save(&mut grouped, &saved).unwrap();
    export_chart(&saved, "--grouped-chart");
    check(&formats::open(&saved).unwrap());
    assert_eq!(cached_value(&Package::read(&saved).unwrap()), "4321");
    assert_eq!(
        Package::read(&saved).unwrap().parts[&drawing_part],
        package.parts[&drawing_part]
    );
    let mut cross_sheet = formats::open(&saved).unwrap();
    let Content::Sheets(sheets) = &mut cross_sheet.content else {
        unreachable!()
    };
    let owner_name = sheets[0].name.clone();
    let mut source = Sheet::new("元データ");
    source.cells = sheets[0].cells.clone();
    source.cells.insert(
        "A2".into(),
        Cell {
            input: "別表".into(),
            ..Default::default()
        },
    );
    source.cells.get_mut("B2").unwrap().input = "8765".into();
    sheets.push(source);
    cross_sheet.recalculate();
    formats::save(&mut cross_sheet, &saved).unwrap();
    let mut package = Package::read(&saved).unwrap();
    let original = std::str::from_utf8(&package.parts[&chart_part]).unwrap();
    let linked = original.replace(
        &format!("&apos;{owner_name}&apos;!"),
        "&apos;元データ&apos;!",
    );
    assert_ne!(original, linked);
    package
        .parts
        .insert(chart_part.clone(), linked.into_bytes());
    package.write(&saved).unwrap();
    let mut linked = formats::open(&saved).unwrap();
    let pages = layout::print_pages_for(
        &linked,
        &mut TextEngine::default(),
        layout::PrintScope::Sheet(0),
    )
    .unwrap();
    let text = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(text.contains("別表"));
    formats::save(&mut linked, &saved).unwrap();
    assert_eq!(cached_value(&Package::read(&saved).unwrap()), "8765");
    let mut package = Package::read(&saved).unwrap();
    let xml = std::str::from_utf8(&package.parts[&chart_part]).unwrap();
    let split_sources = xml.replace(
        "&apos;元データ&apos;!$B$1:$B$3",
        &format!("&apos;{owner_name}&apos;!$B$1:$B$3"),
    );
    assert_ne!(split_sources, xml);
    package
        .parts
        .insert(chart_part.clone(), split_sources.into_bytes());
    package.write(&saved).unwrap();
    let mut split = formats::open(&saved).unwrap();
    let pages = layout::print_pages_for(
        &split,
        &mut TextEngine::default(),
        layout::PrintScope::Sheet(0),
    )
    .unwrap();
    let labels = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(labels.contains("別表"));
    formats::save(&mut split, &saved).unwrap();
    assert_eq!(cached_value(&Package::read(&saved).unwrap()), "4321");
    let scatter_file = t.0.join("grouped-scatter.xlsx");
    let mut scatter_package = Package::read(&saved).unwrap();
    let mut scatter_xml = scatter_package.get(&chart_part).unwrap();
    let plot = scatter_xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap();
    plot.child_mut("catAx").unwrap().name = "c:valAx".into();
    let group = plot.child_mut("barChart").unwrap();
    let other_group = group.clone();
    group.name = "c:scatterChart".into();
    for name in ["barDir", "grouping", "gapWidth", "overlap"] {
        group.remove(name);
    }
    group.children.insert(
        0,
        Node::Element(group.new_child("scatterStyle").with("val", "marker")),
    );
    let series = group.child_mut("ser").unwrap();
    series.remove("cat");
    series.child_mut("val").unwrap().name = "c:yVal".into();
    let mut x = series.child("yVal").unwrap().clone();
    x.name = "c:xVal".into();
    let formula = x.child_mut("numRef").unwrap().child_mut("f").unwrap();
    formula.children = vec![Node::Text("'元データ'!$B$1:$B$3".into())];
    let y_index = series
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if e.local() == "yVal"))
        .unwrap();
    series.children.insert(y_index, Node::Element(x));
    plot.push(other_group);
    scatter_package.put(&chart_part, &scatter_xml);
    scatter_package.write(&scatter_file).unwrap();
    let mut scatter = formats::open(&scatter_file).unwrap();
    let Content::Sheets(sheets) = &mut scatter.content else {
        unreachable!()
    };
    for (sheet, values) in sheets
        .iter_mut()
        .zip([["0", "123", "492"], ["0", "456", "608"]])
    {
        for (cell, value) in ["B1", "B2", "B3"].into_iter().zip(values) {
            sheet.cells.entry(cell.into()).or_default().input = value.into();
        }
    }
    scatter.recalculate();
    formats::save(&mut scatter, &scatter_file).unwrap();
    let reopened = formats::open(&scatter_file).unwrap();
    let pages = layout::print_pages_for(
        &reopened,
        &mut TextEngine::default(),
        layout::PrintScope::Sheet(0),
    )
    .unwrap();
    let markers = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Path {
                fill: Some([20, 130, 120, 255]),
                commands,
                ..
            } => match commands.first() {
                Some(PathCommand::Move(point)) => Some(*point),
                _ => None,
            },
            _ => None,
        })
        .take(3)
        .collect::<Vec<_>>();
    let [first, middle, last] = markers.as_slice() else {
        panic!("expected three scatter markers")
    };
    for (axis, expected) in [(0, 0.75), (1, 0.25)] {
        let ratio = (middle[axis] - first[axis]) / (last[axis] - first[axis]);
        assert!((ratio - expected).abs() < 0.01, "{markers:?}");
    }
    let scatter_package = Package::read(&scatter_file).unwrap();
    let scatter_xml = scatter_package.get(&chart_part).unwrap();
    let series = scatter_xml
        .child("chart")
        .unwrap()
        .child("plotArea")
        .unwrap()
        .child("scatterChart")
        .unwrap()
        .child("ser")
        .unwrap();
    for (axis, expected) in [("xVal", "456"), ("yVal", "123")] {
        let reference = series.child(axis).unwrap().child("numRef").unwrap();
        let point = reference
            .child("numCache")
            .unwrap()
            .elements()
            .find(|point| point.attr("idx") == Some("1"))
            .unwrap();
        assert_eq!(point.child("v").unwrap().text(), expected);
    }
    let mut package = Package::read(&saved).unwrap();
    let mut chart_xml = package.get(&chart_part).unwrap();
    let group = chart_xml
        .child_mut("chart")
        .unwrap()
        .child_mut("plotArea")
        .unwrap()
        .child_mut("barChart")
        .unwrap();
    group.name = "c:doughnutChart".into();
    for name in ["barDir", "grouping", "gapWidth", "overlap", "axId"] {
        group.remove(name);
    }
    let mut ring = group.child("ser").unwrap().clone();
    ring.child_mut("idx").unwrap().set("val", "1");
    ring.child_mut("order").unwrap().set("val", "1");
    let reference = ring.child_mut("val").unwrap().child_mut("numRef").unwrap();
    reference.remove("f");
    reference.children.insert(
        0,
        Node::Element(Element::value("c:f", "'元データ'!$B$1:$B$3")),
    );
    let mut props = Element::new("c:spPr");
    let mut fill = Element::new("a:solidFill");
    fill.push(Element::new("a:srgbClr").with("val", "AA5511"));
    props.push(fill);
    ring.children.insert(2, Node::Element(props));
    group.push(ring);
    group.push(Element::new("c:holeSize").with("val", "50"));
    package.put(&chart_part, &chart_xml);
    package.write(&saved).unwrap();
    let rings = formats::open(&saved).unwrap();
    let pages = layout::print_pages_for(
        &rings,
        &mut TextEngine::default(),
        layout::PrintScope::Sheet(0),
    )
    .unwrap();
    assert!(
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .any(|draw| matches!(
                draw,
                Draw::Path {
                    fill: Some([170, 85, 17, 255]),
                    ..
                }
            ))
    );
}
#[test]
fn print_range_controls_page_content() {
    let mut d = book();
    if let Content::Sheets(s) = &mut d.content {
        s[0].print.range = "B2:B4".into();
    }
    let mut e = TextEngine::default();
    let pages = layout::pages(&d, &mut e).unwrap();
    assert_eq!(pages.len(), 1);
    let chars = pages[0]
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
    assert!(!chars.contains("日本語"));
    assert!(chars.contains("20"));
}
#[test]
fn unicode_pdf_and_preview_are_generated_without_external_tools() {
    let t = Temp::new();
    let d = book();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let (w, h, rgba) = engine.raster(&pages[0], 1.);
    assert!(w > 500 && h > 800);
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    assert!(rgba.iter().any(|b| *b < 200));
    let p = t.0.join("unicode.pdf");
    wxele::pdf::export(&pages, &mut engine, &p).unwrap();
    let bytes = std::fs::read(p).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.ends_with(b"%%EOF"));
}
#[test]
fn xml_dtd_and_invalid_ranges_are_rejected() {
    let p = Element::value("root", "< & > e\u{301} 🦀");
    let mut pkg = Package::default();
    pkg.put("a.xml", &p);
    assert_eq!(pkg.get("a.xml").unwrap().text(), "< & > e\u{301} 🦀");
    pkg.parts.insert(
        "bad.xml".into(),
        b"<!DOCTYPE x [<!ENTITY test 'oops'>]><x/>".to_vec(),
    );
    assert!(pkg.get("bad.xml").is_err());
    for s in ["A0", "XFE1", "A1048577", "1A", "A1:B2:C3"] {
        assert!(range(s).is_none(), "{s}");
    }
    assert_eq!(address(1048576, 16384), "XFD1048576");
    assert!(matches!(Node::Text("x".into()), Node::Text(_)));
}

#[test]
fn number_formats_keep_numeric_formula_caches() {
    use calamine::Reader;
    let t = Temp::new();
    let p = t.0.join("formats.xlsx");
    let mut d = book();
    if let Content::Sheets(ss) = &mut d.content {
        ss[0].cells.get_mut("B4").unwrap().style.number_format = "#,##0.00".into();
        ss[0].cells.get_mut("B2").unwrap().input = "1234".into();
    }
    d.recalculate();
    formats::save(&mut d, &p).unwrap();
    let doc = formats::open(&p).unwrap();
    if let Content::Sheets(ss) = doc.content {
        assert_eq!(ss[0].cells["B4"].display, "1,242.00");
        assert_eq!(ss[0].cells["B4"].style.number_format, "#,##0.00");
    }
    let mut xl = calamine::open_workbook_auto(&p).unwrap();
    assert_eq!(
        xl.worksheet_range("Sheet1")
            .unwrap()
            .get_value((3, 1))
            .unwrap()
            .to_string(),
        "1242"
    );
}
#[test]
fn xlsx_builtin_accounting_format_uses_implicit_id_and_survives_save() {
    let t = Temp::new();
    let p = t.0.join("builtin-accounting.xlsx");
    let out = t.0.join("saved-accounting.xlsx");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    for (address, value) in [("B2", "1234.5"), ("B3", "-1234.5"), ("B4", "0")] {
        let cell = sheets[0].cells.get_mut(address).unwrap();
        cell.input = value.into();
        cell.style.number_format = "0.00".into();
    }
    formats::save(&mut doc, &p).unwrap();
    let mut package = Package::read(&p).unwrap();
    let mut styles = package.get("xl/styles.xml").unwrap();
    styles.remove("numFmts");
    for xf in styles.child_mut("cellXfs").unwrap().elements_mut() {
        if xf.attr("numFmtId").is_some_and(|id| id != "0") {
            xf.set("numFmtId", "44");
        }
    }
    package.put("xl/styles.xml", &styles);
    package.write(&p).unwrap();
    let mut doc = formats::open(&p).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let cells = &sheets[0].cells;
    for (address, display) in [("B2", "$ 1,234.50"), ("B3", "$ (1,234.50)"), ("B4", "$ -")] {
        assert_eq!(cells[address].display.trim(), display);
    }
    formats::save(&mut doc, &out).unwrap();
    assert!(
        Package::read(&out)
            .unwrap()
            .get("xl/styles.xml")
            .unwrap()
            .child("cellXfs")
            .unwrap()
            .elements()
            .any(|xf| xf.attr("numFmtId") == Some("44"))
    );
}

#[test]
fn print_settings_survive_xlsx_save() {
    let t = Temp::new();
    let p = t.0.join("print.xlsx");
    let mut d = book();
    if let Content::Sheets(s) = &mut d.content {
        s[0].print.range = "B2:B4".into();
        s[0].print.landscape = true;
        s[0].print.paper = "A3".into();
        s[0].print.header = "帳票".into();
    }
    formats::save(&mut d, &p).unwrap();
    if let Content::Sheets(s) = formats::open(&p).unwrap().content {
        assert_eq!(s[0].print.range, "B2:B4");
        assert!(s[0].print.landscape);
        assert_eq!(s[0].print.paper, "A3");
        assert_eq!(s[0].print.header, "帳票");
    }
}
#[test]
fn docx_edit_retains_paragraph_styles_and_applies_formatting() {
    let t = Temp::new();
    let p = t.0.join("styles.docx");
    let mut d = Document::new(Kind::Document);
    d.content = Content::Text(vec![
        Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "Heading".into(),
            style: Style {
                size: 24.,
                bold: true,
                ..Default::default()
            },
        },
        Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "Body".into(),
            style: Style {
                size: 11.,
                ..Default::default()
            },
        },
    ]);
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    d.set_text("Heading\nEdited body");
    if let Content::Text(ps) = &d.content {
        assert_eq!(ps[0].style.size, 24.);
        assert_eq!(ps[1].style.size, 11.);
    }
    if let Content::Text(ps) = &mut d.content {
        ps[1].style.size = 18.;
        ps[1].style.bold = true;
    }
    formats::save(&mut d, &t.0.join("edited.docx")).unwrap();
    if let Content::Text(ps) = formats::open(&t.0.join("edited.docx")).unwrap().content {
        assert_eq!(ps[1].style.size, 18.);
        assert!(ps[1].style.bold);
    }
}
#[test]
fn pdf_uses_searchable_embedded_fonts_when_possible() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Document);
    d.set_text("Searchable vector text");
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let p = t.0.join("vector.pdf");
    let raster = wxele::pdf::export(&pages, &mut engine, &p).unwrap();
    assert_eq!(raster, 0);
    let bytes = std::fs::read(p).unwrap();
    assert!(bytes.windows(10).any(|w| w == b"/ToUnicode"));
    assert!(bytes.windows(6).any(|w| w == b"/Type0"));
}
#[test]
fn pagination_does_not_drop_cjk_text() {
    let mut d = Document::new(Kind::Document);
    d.set_text(&"日本語の長い文章を折り返して印刷します。".repeat(800));
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    assert!(pages.len() > 1);
    let occurrences = pages
        .iter()
        .flat_map(|p| &p.draws)
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.unicode.matches('本').count())
            } else {
                None
            }
        })
        .sum::<usize>();
    assert_eq!(occurrences, 800);
}
#[test]
fn cached_formula_values_are_updated_after_edit() {
    use calamine::Reader;
    let t = Temp::new();
    let p = t.0.join("cached.xlsx");
    let mut d = book();
    formats::save(&mut d, &p).unwrap();
    let mut d = formats::open(&p).unwrap();
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.get_mut("B2").unwrap().input = "100".into();
    }
    d.recalculate();
    formats::save(&mut d, &p).unwrap();
    let mut xl = calamine::open_workbook_auto(&p).unwrap();
    assert_eq!(
        xl.worksheet_range("Sheet1")
            .unwrap()
            .get_value((3, 1))
            .unwrap()
            .to_string(),
        "108"
    );
}
#[test]
fn date_formats_and_excel_leap_day_are_handled() {
    assert_eq!(format_number("60", "yyyy-mm-dd"), "1900-02-29");
    assert_eq!(format_number("61", "yyyy-mm-dd"), "1900-03-01");
    assert_eq!(format_number("0.125", "0.00%"), "12.50%");
    assert_eq!(format_number("-12345.6", "#,##0.00"), "-12,345.60");
}

#[test]
fn generated_docx_and_pptx_open_in_independent_rust_readers() {
    let t = Temp::new();
    let mut doc = Document::new(Kind::Document);
    doc.set_text("日本語 / 中文 / 한국어 / Tiếng Việt 🦀");
    let d = t.0.join("independent.docx");
    formats::save(&mut doc, &d).unwrap();
    let bytes = std::fs::read(&d).unwrap();
    let read = docx_rs::read_docx(&bytes).unwrap();
    assert!(read.json().contains("Tiếng Việt"));
    let mut deck = Document::new(Kind::Presentation);
    let p = t.0.join("independent.pptx");
    formats::save(&mut deck, &p).unwrap();
    let read = pptx::Presentation::open(&p).unwrap();
    assert_eq!(read.slides().unwrap().len(), 1);
}
#[test]
fn manual_breaks_and_repeated_headings_survive_roundtrip() {
    let t = Temp::new();
    let p = t.0.join("breaks.xlsx");
    let mut doc = book();
    if let Content::Sheets(ss) = &mut doc.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "見出し".into();
        s.print.row_breaks = vec![3];
        s.print.fit_width = false;
        s.print.repeat_rows = "1:1".into();
    }
    formats::save(&mut doc, &p).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut package = Package::read(&p).unwrap();
    let mut sheet = package.get(part).unwrap();
    let boundary = sheet
        .child_mut("rowBreaks")
        .unwrap()
        .child_mut("brk")
        .unwrap();
    boundary.set("id", " 03 ");
    boundary.set("min", " 00 ");
    boundary.set("max", " 16383 ");
    boundary.set("man", " true ");
    package.put(part, &sheet);
    package.write(&p).unwrap();
    let mut doc = formats::open(&p).unwrap();
    let legacy = p.with_extension("xls");
    formats::save(&mut doc.clone(), &legacy).unwrap();
    formats::save(&mut doc, &p).unwrap();
    for path in [&p, &legacy] {
        let doc = formats::open(path).unwrap();
        if let Content::Sheets(ss) = &doc.content {
            assert_eq!(ss[0].print.repeat_rows, "1:1");
            assert_eq!(ss[0].print.row_breaks, vec![3]);
        }
        let mut e = TextEngine::default();
        let pages = layout::pages(&doc, &mut e).unwrap();
        assert_eq!(pages.len(), 2);
        for p in pages {
            let text = p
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
            assert!(text.contains("見出し"));
        }
    }
}
#[test]
fn xls_non_origin_cells_retain_absolute_coordinates() {
    let t = Temp::new();
    let p = t.0.join("offset.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut d.content {
        ss[0].cells.insert(
            "C5".into(),
            Cell {
                input: "位置".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut d, &p).unwrap();
    let d = formats::open(&p).unwrap();
    if let Content::Sheets(ss) = d.content {
        assert_eq!(ss[0].cells["C5"].input, "位置");
        assert!(!ss[0].cells.contains_key("A1"));
    }
}

#[test]
fn repeated_columns_and_rows_print_on_every_page_and_roundtrip_quoted_names() {
    let t = Temp::new();
    let p = t.0.join("titles.xlsx");
    let mut doc = book();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.name = "売上, O'Brien".into();
    sheet.print.fit_width = false;
    sheet.print.repeat_columns = "A:A".into();
    sheet.print.repeat_rows = "1:1".into();
    sheet.print.row_breaks = vec![2];
    sheet.print.range = "A1:E4".into();
    for c in 1..=5 {
        sheet.widths.insert(c, 180.);
    }
    for r in 1..=4 {
        sheet.cells.insert(
            address(r, 1),
            Cell {
                input: "列見出し".into(),
                ..Default::default()
            },
        );
    }
    for c in 2..=5 {
        sheet.cells.insert(
            address(1, c),
            Cell {
                input: "行見出し".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut doc, &p).unwrap();
    let doc = formats::open(&p).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.repeat_rows, "1:1");
    assert_eq!(sheets[0].print.repeat_columns, "A:A");
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 8);
    for page in pages {
        let text = page
            .draws
            .iter()
            .filter_map(|d| match d {
                Draw::Glyph(g) => Some(g.unicode.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert!(text.contains("列見出し"));
        assert!(text.contains("行見出し"));
    }
}

#[test]
fn disjoint_print_titles_roundtrip_and_repeat_without_the_gaps() {
    let temp = Temp::new();
    for extension in ["xls", "xlsx"] {
        let path = temp.0.join(format!("disjoint-titles.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        sheet.print.range = "D4:E7".into();
        sheet.print.repeat_rows = "3:3,1:1".into();
        sheet.print.repeat_columns = "C:C,A:A".into();
        sheet.print.fit_width = false;
        sheet.print.row_breaks = vec![5];
        for (row, col, text) in [
            (1, 4, "上"),
            (2, 4, "除"),
            (3, 4, "下"),
            (4, 1, "左"),
            (4, 2, "除"),
            (4, 3, "右"),
            (4, 4, "甲"),
            (6, 1, "左"),
            (6, 2, "除"),
            (6, 3, "右"),
            (6, 4, "乙"),
        ] {
            sheet.ensure_cell(row, col).input = text.into();
        }
        formats::save(&mut doc, &path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.repeat_rows, "1:1,3:3");
        assert_eq!(sheets[0].print.repeat_columns, "A:A,C:C");
        let page_text = |doc: &Document| {
            layout::print_pages_for(
                doc,
                &mut TextEngine::default(),
                layout::PrintScope::Workbook,
            )
            .unwrap()
            .into_iter()
            .map(|page| {
                page.draws
                    .into_iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.unicode),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
        };
        assert_eq!(page_text(&doc), ["上下左右甲", "上下左右乙"]);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].print.fit_width = true;
        sheets[0].print.fit_pages = Some([1, 1]);
        assert_eq!(page_text(&doc), ["上下左右甲左右乙"]);
        use wxele::sheet_edit::{Action, Axis, apply};
        apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
        apply(&mut doc, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.repeat_rows, "1:1,4:4");
        assert_eq!(sheets[0].print.repeat_columns, "A:B");
        assert_eq!(page_text(&doc), ["上下左右甲左右乙"]);
    }
}

#[test]
fn adding_slides_after_save_does_not_overwrite_existing_parts() {
    let t = Temp::new();
    let p = t.0.join("append.pptx");
    let mut d = Document::new(Kind::Presentation);
    formats::save(&mut d, &p).unwrap();
    if let Content::Slides(ss) = &mut d.content {
        ss.push(Slide {
            background: None,
            inherited_background: None,
            hidden: false,
            title: "追加".into(),
            body: "新しい本文".into(),
            notes: String::new(),
            legacy_body_box_starts: Vec::new(),
            legacy_text_font_scales: Vec::new(),
            legacy_text_underlines: Default::default(),
            legacy_text_emphasis: Default::default(),
            legacy_text_no_wrap: Vec::new(),
            legacy_text_alignment: Vec::new(),
            legacy_text_insets: Vec::new(),
            legacy_text_rotations: Vec::new(),
            legacy_text_bounds: Default::default(),
            legacy_body_line_flows: Vec::new(),
            legacy_outline_levels: Vec::new(),
            legacy_outline_bullets: Vec::new(),
            legacy_text_flow: [0; 2],
            legacy_gradient: None,
            legacy_shapes: Vec::new(),
            legacy_ppt_id: None,
            source_part: None,
        });
    }
    formats::save(&mut d, &p).unwrap();
    let d = formats::open(&p).unwrap();
    if let Content::Slides(ss) = d.content {
        assert_eq!(ss.len(), 2);
        assert_eq!(ss[0].title, "タイトル");
        assert_eq!(ss[1].title, "追加");
        assert_ne!(ss[0].source_part, ss[1].source_part);
    }
}

// Construct BIFF metadata independently from the application writer. Existing value
// records remain readable by calamine; inserted records exercise the public importer.
fn xls_with_print_records(path: &std::path::Path, records: &[(u16, Vec<u8>)]) {
    use std::io::{Read, Write};
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.insert(
            "A1".into(),
            Cell {
                input: "日本語 中文 한국어 Tiếng Việt 🦀".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut d, path).unwrap();
    let mut source = cfb::open(path).unwrap();
    let mut bytes = vec![];
    source
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    drop(source);
    // The fixture supplies its own metadata; remove the writer's defaults.
    let mut filtered = vec![];
    let mut at = 0;
    while at < bytes.len() {
        let id = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        let len = u16::from_le_bytes(bytes[at + 2..at + 4].try_into().unwrap()) as usize;
        let end = at + 4 + len;
        if !matches!(
            id,
            0x0f | 0x26..=0x2b | 0x14 | 0x15 | 0x81 | 0x83 | 0x84 | 0xa1
        ) {
            filtered.extend_from_slice(&bytes[at..end]);
        }
        at = end;
    }
    bytes = filtered;
    assert_eq!(&bytes[bytes.len() - 4..], &[10, 0, 0, 0]);
    bytes.truncate(bytes.len() - 4);
    for (id, data) in records {
        bytes.extend(id.to_le_bytes());
        bytes.extend((data.len() as u16).to_le_bytes());
        bytes.extend(data);
    }
    bytes.extend([10, 0, 0, 0]);
    let mut compound = cfb::create(path).unwrap();
    compound
        .create_stream("/Workbook")
        .unwrap()
        .write_all(&bytes)
        .unwrap();
}
#[test]
fn xls_imports_unary_biff_conditional_thresholds_and_saves_their_values() {
    let temp = Temp::new();
    let path = temp.0.join("unary-conditional.xls");
    let mut group = Vec::new();
    for field in [1u16, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0] {
        group.extend(field.to_le_bytes());
    }
    // The comparison operands are (-125%) and +5, encoded in postfix order.
    let mut rule = vec![1, 1, 6, 0, 4, 0];
    rule.extend(0x203c_ffffu32.to_le_bytes());
    rule.extend([0, 0]);
    rule.extend(((1u32 << 10) | (2 << 16)).to_le_bytes());
    rule.extend([0x1e, 125, 0, 0x14, 0x13, 0x15, 0x1e, 5, 0, 0x12]);
    xls_with_print_records(&path, &[(432, group), (433, rule)]);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    assert_eq!(sheets[0].conditional_rules[0].formulas, ["-1.25", "5"]);
    sheets[0].ensure_cell(1, 1).input = "-1".into();
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].conditional_rules[0].formulas, ["-1.25", "5"]);
    assert_eq!(
        sheets[0].conditional_cells["A1"].style.fill,
        Some([255, 0, 0])
    );
}

#[test]
fn xls_with_source_conditional_formatting_warns_and_rejects_xls_rewrite() {
    let temp = Temp::new();
    let path = temp.0.join("source-conditional.xls");
    let copy = temp.0.join("copy.xls");
    let mut group = Vec::new();
    for field in [1u16, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0] {
        group.extend(field.to_le_bytes());
    }
    // A formula rule with a PtgInt operand. Only cell comparisons are supported.
    let rule = vec![2, 0, 3, 0, 0, 0, 0xff, 0xff, 0x3f, 0, 0, 0, 0x1e, 1, 0];
    xls_with_print_records(&path, &[(432, group), (433, rule)]);
    let original = std::fs::read(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("元の XLS の条件付き書式"))
    );
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 2).input = "編集".into();
    doc.dirty = true;
    for destination in [&path, &copy] {
        assert!(
            formats::save(&mut doc, destination)
                .unwrap_err()
                .to_string()
                .contains("条件付き書式")
        );
    }
    assert!(doc.dirty);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(!copy.exists());
    let converted = temp.0.join("converted.xlsx");
    formats::save(&mut doc, &converted).unwrap();
    let reopened = formats::open(&converted).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].cells["B1"].input, "編集");
}

fn biff_setup(flags: u16) -> Vec<u8> {
    let mut b = vec![];
    for v in [8u16, 73, 7, 2, 3, flags, 300, 300] {
        b.extend(v.to_le_bytes());
    }
    b.extend(0.125f64.to_le_bytes());
    b.extend(0.25f64.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b
}
#[test]
fn xls_imports_biff_print_setup_and_keeps_it_when_converted_to_xlsx() {
    let t = Temp::new();
    let path = t.0.join("print-import.xls");
    let label = "&L日本語 中文 한국어 Tiếng Việt 🦀&R&P/&N";
    let units: Vec<_> = label.encode_utf16().collect();
    let mut header = (units.len() as u16).to_le_bytes().to_vec();
    header.push(1);
    for u in units {
        header.extend(u.to_le_bytes());
    }
    xls_with_print_records(
        &path,
        &[
            (0xa1, biff_setup(1 | 128 | (3 << 10))),
            (0x81, 0x100u16.to_le_bytes().to_vec()),
            (0x26, 0.25f64.to_le_bytes().to_vec()),
            (0x27, 0.5f64.to_le_bytes().to_vec()),
            (0x28, 0.75f64.to_le_bytes().to_vec()),
            (0x29, 1f64.to_le_bytes().to_vec()),
            (0x14, header),
            (0x15, vec![3, 0, 0, b'&', b'P', b'!']),
            (0x2a, vec![1, 0]),
            (0x2b, vec![1, 0]),
            (0x83, vec![1, 0]),
            (0x84, vec![1, 0]),
        ],
    );
    let mut d = formats::open(&path).unwrap();
    for pass in 0..2 {
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        let p = &s[0].print;
        assert_eq!(s[0].cells["A1"].input, "日本語 中文 한국어 Tiếng Việt 🦀");
        assert_eq!(p.paper, "A3");
        assert!(p.landscape);
        assert!((p.scale - 0.73).abs() < 1e-6);
        assert!(p.fit_width);
        assert_eq!(p.fit_pages, Some([2, 3]));
        assert!(
            p.headings && p.grid && p.center_horizontal && p.center_vertical && p.over_then_down
        );
        assert_eq!(p.first_page_number, Some(7));
        assert_eq!(p.errors, PrintErrors::NotAvailable);
        assert_eq!(p.header, label);
        assert_eq!(p.footer, "&P!");
        let m = p.page_margins();
        assert_eq!(
            [m.left, m.right, m.top, m.bottom, m.header, m.footer],
            [18., 36., 54., 72., 9., 18.]
        );
        let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
        assert!(!pages.is_empty());
        if pass == 0 {
            let out = t.0.join("converted.xlsx");
            formats::save(&mut d, &out).unwrap();
            d = formats::open(&out).unwrap();
        }
    }
}
#[test]
fn xls_ignores_undefined_setup_fields_but_keeps_defined_fields() {
    let t = Temp::new();
    let path = t.0.join("undefined.xls");
    let mut setup = biff_setup(4 | (2 << 10));
    setup[..4].copy_from_slice(&[0xff, 0xff, 0, 0]);
    setup[4..6].copy_from_slice(&(-1i16).to_le_bytes());
    xls_with_print_records(&path, &[(0xa1, setup)]);
    let d = formats::open(&path).unwrap();
    let Content::Sheets(s) = d.content else {
        panic!()
    };
    let p = &s[0].print;
    assert_eq!(p.paper, "Letter");
    assert_eq!(p.scale, 1.);
    assert!(!p.landscape && !p.fit_width);
    assert_eq!(p.first_page_number, None);
    assert_eq!(p.fit_pages, Some([2, 3]));
    assert_eq!(p.errors, PrintErrors::Dash);
    assert_eq!(p.page_margins().header, 9.);
}

#[test]
fn xlsx_phonetic_reads_shared_and_inline_text_and_survives_formatting() {
    let t = Temp::new();
    let path = t.0.join("phonetics.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for (row, col, value) in [
        (1, 1, "東京🙂都"),
        (2, 1, "大阪"),
        (1, 2, "=PHONETIC(A1:A2)"),
        (2, 2, "=PHONETIC(A2)"),
    ] {
        sheets[0].ensure_cell(row, col).input = value.into();
    }
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let part = sheets[0].source_part.clone().unwrap();
    let mut worksheet = package.get(&part).unwrap();
    let data = worksheet.child_mut("sheetData").unwrap();
    let first = data.elements_mut().next().unwrap().child_mut("c").unwrap();
    first.set("t", "s");
    first.remove("is");
    first.push(Element::value("v", "0"));
    let second = data.elements_mut().nth(1).unwrap().child_mut("c").unwrap();
    let inline = second.child_mut("is").unwrap();
    let mut reading = Element::new("rPh").with("sb", "0").with("eb", "2");
    reading.push(Element::value("t", "オオサカ"));
    inline.push(reading);
    worksheet
        .child_mut("pageSetup")
        .unwrap()
        .set("scale", "085");
    package.put(&part, &worksheet);
    package.parts.insert("xl/sharedStrings.xml".into(), r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="1" uniqueCount="1"><si><r><t>東京</t></r><r><t>🙂都</t></r><rPh sb="0" eb="2"><t>トウキョウ</t></rPh><rPh sb="4" eb="5"><t>ト</t></rPh></si></sst>"#.as_bytes().to_vec());
    let mut rels = package.get("xl/_rels/workbook.xml.rels").unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", "rIdFuriganaSharedStrings")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings",
            )
            .with("Target", "sharedStrings.xml"),
    );
    package.put("xl/_rels/workbook.xml.rels", &rels);
    let mut types = package.get("[Content_Types].xml").unwrap();
    types.push(
        Element::new("Override")
            .with("PartName", "/xl/sharedStrings.xml")
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
            ),
    );
    package.put("[Content_Types].xml", &types);
    package.write(&path).unwrap();
    doc = formats::open(&path).unwrap();
    let mut to_convert = formats::open(&path).unwrap();
    for _ in 0..2 {
        doc.recalculate();
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].cells["A1"].input, "東京🙂都");
        assert_eq!(sheets[0].cells["A2"].input, "大阪");
        assert_eq!(sheets[0].cells["B1"].value, "トウキョウ🙂ト");
        assert_eq!(sheets[0].cells["B2"].value, "オオサカ");
        sheets[0].ensure_cell(1, 1).style.bold = true;
        sheets[0].ensure_cell(2, 1).style.bold = true;
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }
    let biff = t.0.join("phonetics.xls");
    formats::save(&mut to_convert, &biff).unwrap();
    let mut visible = formats::open(&biff).unwrap();
    let Content::Sheets(sheets) = &mut visible.content else {
        panic!()
    };
    assert!((sheets[0].print.scale - 0.85).abs() < 0.0001);
    sheets[0].ensure_cell(1, 1).show_phonetic = true;
    sheets[0].ensure_cell(1, 1).phonetic_type = Some(PhoneticType::Hiragana);
    sheets[0].heights.insert(1, 40.);
    let visible_path = t.0.join("visible-phonetic.xls");
    formats::save(&mut visible, &visible_path).unwrap();
    let mut visible = formats::open(&visible_path).unwrap();
    let Content::Sheets(sheets) = &visible.content else {
        panic!()
    };
    assert!(sheets[0].cell(1, 1).unwrap().show_phonetic);
    assert_eq!(sheets[0].cells["B1"].value, "とうきょう🙂と");
    assert_eq!(
        sheets[0].cell(1, 1).unwrap().phonetic_type,
        Some(PhoneticType::Hiragana)
    );
    assert!(!sheets[0].cell(2, 1).unwrap().show_phonetic);
    let pages = layout::pages(&visible, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "と"))
    );
    let converted_path = t.0.join("visible-phonetic.xlsx");
    formats::save(&mut visible, &converted_path).unwrap();
    let converted = formats::open(&converted_path).unwrap();
    let Content::Sheets(sheets) = &converted.content else {
        panic!()
    };
    assert_eq!(sheets[0].cells["B1"].value, "とうきょう🙂と");
    assert_eq!(
        sheets[0].cell(1, 1).unwrap().phonetic_type,
        Some(PhoneticType::Hiragana)
    );
    let before = std::fs::read(&biff).unwrap();
    let mut styled_sst = package.get("xl/sharedStrings.xml").unwrap();
    let run = styled_sst.child_mut("si").unwrap().child_mut("r").unwrap();
    let mut properties = Element::new("rPr");
    properties.push(Element::new("b"));
    run.children.insert(0, Node::Element(properties));
    styled_sst.child_mut("si").unwrap().push(
        Element::new("phoneticPr")
            .with("fontId", "0")
            .with("type", "Hiragana")
            .with("alignment", "noControl"),
    );
    package.put("xl/sharedStrings.xml", &styled_sst);
    let styled = t.0.join("styled.xlsx");
    let edited_path = t.0.join("styled-phonetic-edit.xlsx");
    package.write(&edited_path).unwrap();
    let mut edited = formats::open(&edited_path).unwrap();
    let Content::Sheets(sheets) = &mut edited.content else {
        panic!()
    };
    let sheet_part = sheets[0].source_part.clone().unwrap();
    let cell = sheets[0].ensure_cell(1, 1);
    cell.phonetic_edited = true;
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 2,
        text: "とうきょう".into(),
    }];
    formats::save(&mut edited, &edited_path).unwrap();
    let worksheet = Package::read(&edited_path)
        .unwrap()
        .get(&sheet_part)
        .unwrap();
    let text = worksheet
        .child("sheetData")
        .unwrap()
        .child("row")
        .unwrap()
        .child("c")
        .unwrap()
        .child("is")
        .unwrap();
    assert!(
        text.child("r")
            .unwrap()
            .child("rPr")
            .unwrap()
            .child("b")
            .is_some()
    );
    assert_eq!(
        text.child("rPh").unwrap().child("t").unwrap().text(),
        "とうきょう"
    );
    let properties = text.child("phoneticPr").unwrap();
    assert_eq!(properties.attr("type"), Some("Hiragana"));
    assert_eq!(properties.attr("fontId"), Some("0"));
    assert_eq!(properties.attr("alignment"), Some("noControl"));
    let mut unsupported = package.get("xl/sharedStrings.xml").unwrap();
    unsupported
        .child_mut("si")
        .unwrap()
        .child_mut("r")
        .unwrap()
        .child_mut("rPr")
        .unwrap()
        .push(Element::new("outline"));
    package.put("xl/sharedStrings.xml", &unsupported);
    package.write(&styled).unwrap();
    let mut styled = formats::open(&styled).unwrap();
    let reason = formats::save(&mut styled, &biff).unwrap_err();
    assert!(reason.contains("既存ファイルの書式"), "{reason}");
    assert_eq!(std::fs::read(&biff).unwrap(), before);
    let legacy: calamine::Xls<_> = calamine::open_workbook(&biff).unwrap();
    let extension = legacy.phonetic_extension("Sheet1", (0, 0)).unwrap();
    assert_eq!(&extension[8..14], &[2, 0, 6, 0, 6, 0]);
    assert_eq!(&extension[26..], &[0, 0, 0, 0, 2, 0, 5, 0, 4, 0, 1, 0]);
    let mut converted = formats::open(&biff).unwrap();
    let roundtrip = t.0.join("roundtrip.xlsx");
    formats::save(&mut converted, &roundtrip).unwrap();
    let output = Package::read(&roundtrip).unwrap();
    let worksheet = output.get(&part).unwrap();
    let inline = worksheet
        .child("sheetData")
        .unwrap()
        .child("row")
        .unwrap()
        .child("c")
        .unwrap()
        .child("is")
        .unwrap();
    let runs: Vec<_> = inline
        .elements()
        .filter(|element| element.local() == "rPh")
        .map(|element| {
            (
                element.attr("sb").unwrap(),
                element.attr("eb").unwrap(),
                element.child("t").unwrap().text(),
            )
        })
        .collect();
    assert_eq!(
        runs,
        [("0", "2", "トウキョウ".into()), ("4", "5", "ト".into())]
    );
    doc = formats::open(&roundtrip).unwrap();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["B1"].value, "トウキョウ🙂ト");
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(2, 1).input = "京都".into();
    doc.recalculate();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["B2"].value, "京都");
}

#[test]
fn rotated_and_stacked_phonetics_survive_xls_and_xlsx_print_layout_roundtrips() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.heights.extend([(1, 30.), (2, 30.)]);
    sheet.widths.extend([(1, 30.), (2, 30.)]);
    sheet.merges.push("A1:B2".into());
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "山川".into();
    cell.original_input = Some("山川".into());
    cell.phonetic_text = Some("やま".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 0,
        end: 1,
        text: "やま".into(),
    }];
    cell.show_phonetic = true;
    doc.recalculate();

    let mut engine = TextEngine::default();
    for rotation in [90, 255] {
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, 1).style.text_rotation = rotation;
        for extension in ["xls", "xlsx"] {
            let path = temp.0.join(format!("rotation-{rotation}.{extension}"));
            formats::save(&mut doc.clone(), &path).unwrap();
            let reopened = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &reopened.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].cell(1, 1).unwrap().style.text_rotation, rotation);
            let pages = layout::pages(&reopened, &mut engine).unwrap();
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
            if rotation == 255 {
                assert!(glyph("や").x > glyph("山").x, "{extension}");
                assert!(glyph("や").y < glyph("ま").y, "{extension}");
                assert!(glyph("ま").y < glyph("川").y, "{extension}");
                assert_eq!(glyph("や").rotation, 0., "{extension}");
            } else {
                assert!(glyph("や").x < glyph("山").x, "{extension}");
                assert!(
                    (glyph("や").rotation.abs() - 90.).abs() < 0.01,
                    "{extension}"
                );
                assert_eq!(glyph("や").rotation, glyph("山").rotation, "{extension}");
            }
        }
    }
}

#[test]
fn xlsx_visible_cell_phonetics_print_and_survive_save() {
    let temp = Temp::new();
    let path = temp.0.join("printed-phonetic.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.widths.insert(1, 150.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "🙂東京".into();
    cell.original_input = Some(cell.input.clone());
    cell.phonetic_text = Some("とうきょう".into());
    cell.phonetic_runs = vec![PhoneticRun {
        start: 2,
        end: 4,
        text: "とうきょう".into(),
    }];
    cell.show_phonetic = true;
    cell.phonetic_font = Some(Style {
        size: 9.,
        color: [18, 52, 86],
        ..Style::default()
    });
    cell.phonetic_alignment = Some(PhoneticAlignment::Left);
    cell.phonetic_type = Some(PhoneticType::Hiragana);
    doc.recalculate();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    let mut engine = TextEngine::default();
    let height_without = {
        let mut cell = sheet.cell(1, 1).unwrap().clone();
        cell.show_phonetic = false;
        wxele::cells::required_height(&cell, &mut engine, 150.)
    };
    wxele::cells::autofit_rows(sheet, 1, 1, &mut engine).unwrap();
    assert!(sheet.row_height(1) > height_without);
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let y = |needle| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == needle => Some(glyph.y),
                _ => None,
            })
            .unwrap()
    };
    assert!(y("と") < y("東"));
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|draw| { matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "🙂") })
    );
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    assert_eq!(cell.phonetic_alignment, Some(PhoneticAlignment::Left));
    assert_eq!(cell.phonetic_type, Some(PhoneticType::Hiragana));
    let mut copied = reopened.clone();
    let clipboard = wxele::sheet_clipboard::CopyBuffer::copy(&copied, 0, (1, 1, 1, 1)).unwrap();
    clipboard.paste(&mut copied, 0, (2, 1), true).unwrap();
    let copy_path = temp.0.join("copied-phonetic.xlsx");
    formats::save(&mut copied, &copy_path).unwrap();
    let copy = formats::open(&copy_path).unwrap();
    let Content::Sheets(sheets) = &copy.content else {
        panic!()
    };
    let pasted = sheets[0].cell(2, 1).unwrap();
    assert_eq!(pasted.phonetic_runs, cell.phonetic_runs);
    assert_eq!(pasted.phonetic_font, cell.phonetic_font);
    assert_eq!(pasted.phonetic_alignment, cell.phonetic_alignment);
    assert!(pasted.show_phonetic);
    let mut pasted_book = copy;
    let Content::Sheets(sheets) = &mut pasted_book.content else {
        panic!()
    };
    sheets[0].ensure_cell(3, 1).input = "🙂東京".into();
    let plain = wxele::sheet_clipboard::CopyBuffer::copy(&pasted_book, 0, (3, 1, 3, 1)).unwrap();
    plain.paste(&mut pasted_book, 0, (2, 1), true).unwrap();
    formats::save(&mut pasted_book, &copy_path).unwrap();
    let pasted_book = formats::open(&copy_path).unwrap();
    let Content::Sheets(sheets) = &pasted_book.content else {
        panic!()
    };
    assert_eq!(sheets[0].cell(2, 1).unwrap().input, "🙂東京");
    assert!(sheets[0].cell(2, 1).unwrap().phonetic_text.is_none());
    assert!(!sheets[0].cell(2, 1).unwrap().show_phonetic);
    assert!(pages[0].draws.iter().any(|draw| {
        matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "と" && glyph.size == 9. && glyph.color == [18, 52, 86])
    }));
    let mut repeated = reopened.clone();
    let Content::Sheets(sheets) = &mut repeated.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.black_and_white = true;
    assert!(sheet.print.range.is_empty());
    sheet.ensure_cell(1, 1).style.horizontal = "fill".into();
    sheet.widths.insert(2, 120.);
    sheet.ensure_cell(1, 2).style.horizontal = "fill".into();
    std::sync::Arc::make_mut(&mut sheet.conditional_icons).insert(
        "A1".into(),
        ConditionalIcon {
            level: 0,
            levels: 3,
            family: IconFamily::None,
            show_value: true,
        },
    );
    wxele::cells::autofit_rows(sheet, 1, 1, &mut engine).unwrap();
    let repeated_pages = layout::pages(&repeated, &mut engine).unwrap();
    let repeated_glyphs = |character| {
        repeated_pages[0]
            .draws
            .iter()
            .filter_map(move |draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let parents = repeated_glyphs("東");
    let readings = repeated_glyphs("と");
    assert!(parents.last().unwrap().x - parents[0].x > 150.);
    assert_eq!(parents.len(), readings.len());
    let unbroken_count = parents.len();
    for (parent, reading) in parents.into_iter().zip(readings) {
        assert!(reading.y < parent.y);
        assert_eq!(reading.color, [0; 3]);
        assert_eq!(parent.color, [0; 3]);
    }

    let Content::Sheets(sheets) = &mut repeated.content else {
        panic!()
    };
    sheets[0].print.fit_width = false;
    sheets[0].print.scale = 1.;
    sheets[0].print.column_breaks.push(1);
    for right_to_left in [false, true] {
        let Content::Sheets(sheets) = &mut repeated.content else {
            panic!()
        };
        sheets[0].right_to_left = right_to_left;
        let split_pages = layout::pages(&repeated, &mut engine).unwrap();
        assert_eq!(split_pages.len(), 2);
        let mut complete_copies = 0;
        for page in split_pages {
            let count = |text| {
                page.draws
                    .iter()
                    .filter(|draw| matches!(draw, Draw::Glyph(glyph) if glyph.unicode == text))
                    .count()
            };
            assert!(count("東") > 0);
            assert_eq!(count("東"), count("と"));
            complete_copies += count("東");
        }
        assert_eq!(complete_copies + 1, unbroken_count);
    }

    let Content::Sheets(sheets) = &mut repeated.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.hidden_columns.insert(1);
    sheet.print.range = "A1:B2".into();
    sheet.print.column_breaks.clear();
    let witness = sheet.ensure_cell(2, 2);
    witness.input = "印刷確認".into();
    witness.display.clone_from(&witness.input);
    let hidden_owner_pages = layout::pages(&repeated, &mut engine).unwrap();
    assert_eq!(hidden_owner_pages.len(), 1);
    assert!(
        hidden_owner_pages
            .iter()
            .flat_map(|page| &page.draws)
            .all(|draw| {
                !matches!(draw, Draw::Glyph(glyph) if matches!(glyph.unicode.as_str(), "東" | "と"))
            })
    );

    let mut plain_paste = reopened.clone();
    wxele::sheet_clipboard::paste_text(&mut plain_paste, 0, (1, 1), "🙂東京").unwrap();
    let plain_paste_path = temp.0.join("plain-paste-phonetic.xlsx");
    formats::save(&mut plain_paste, &plain_paste_path).unwrap();
    let plain_paste = formats::open(&plain_paste_path).unwrap();
    let Content::Sheets(sheets) = &plain_paste.content else {
        panic!()
    };
    let pasted = sheets[0].cell(1, 1).unwrap();
    assert_eq!(pasted.input, cell.input);
    assert_eq!(pasted.style, cell.style);
    assert!(pasted.phonetic_text.is_none());
    assert!(!pasted.show_phonetic);

    let mut alignment_only = reopened.clone();
    alignment_only.package = None;
    let Content::Sheets(sheets) = &mut alignment_only.content else {
        panic!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.style.size = 18.;
    cell.phonetic_font = None;
    let alignment_path = temp.0.join("phonetic-alignment-only.xlsx");
    formats::save(&mut alignment_only, &alignment_path).unwrap();
    let alignment_only = formats::open(&alignment_path).unwrap();
    let Content::Sheets(sheets) = &alignment_only.content else {
        panic!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    assert_eq!(cell.phonetic_alignment, Some(PhoneticAlignment::Left));
    let expected_reading_size = 7.5;
    assert_eq!(
        cell.phonetic_font.as_ref().unwrap().size,
        expected_reading_size
    );
    let alignment_pages = layout::pages(&alignment_only, &mut engine).unwrap();
    assert!(alignment_pages[0].draws.iter().any(|draw| {
        matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "と" && glyph.size == expected_reading_size)
    }));

    let mut shrunk = reopened.clone();
    let Content::Sheets(sheets) = &mut shrunk.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.fit_width = false;
    sheet.print.scale = 1.;
    sheet.heights.insert(1, 23.);
    let cell = sheet.ensure_cell(1, 1);
    cell.style.size = 20.;
    cell.style.wrap = false;
    cell.style.shrink_to_fit = true;
    let shrunk_path = temp.0.join("shrunk-phonetic.xlsx");
    formats::save(&mut shrunk, &shrunk_path).unwrap();
    let shrunk = formats::open(&shrunk_path).unwrap();
    let shrunk_pages = layout::pages(&shrunk, &mut engine).unwrap();
    let glyph = |needle| {
        shrunk_pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == needle => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph("東").size < 20.);
    assert!(glyph("と").size < 9.);
    assert_eq!(glyph("と").color, [18, 52, 86]);
    assert!(glyph("と").y < glyph("東").y);

    let mut scaled = shrunk.clone();
    let Content::Sheets(sheets) = &mut scaled.content else {
        panic!()
    };
    sheets[0].print.scale = 0.5;
    let scaled_path = temp.0.join("scaled-phonetic.xlsx");
    formats::save(&mut scaled, &scaled_path).unwrap();
    let scaled = formats::open(&scaled_path).unwrap();
    let scaled_pages = layout::pages(&scaled, &mut engine).unwrap();
    let scaled_glyph = |needle| {
        scaled_pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == needle => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    for character in ["東", "と"] {
        let expected = glyph(character).size * 0.5;
        let actual = scaled_glyph(character).size;
        assert!(
            (actual - expected).abs() < 0.01,
            "{character}: {actual} vs {expected}"
        );
    }
    assert_eq!(scaled_glyph("と").color, glyph("と").color);
    assert!(scaled_glyph("と").y < scaled_glyph("東").y);

    let mut rotated = reopened.clone();
    let Content::Sheets(sheets) = &mut rotated.content else {
        panic!()
    };
    sheets[0].ensure_cell(1, 1).style.text_rotation = 30;
    wxele::cells::autofit_rows(&mut sheets[0], 1, 1, &mut engine).unwrap();
    let rotated_path = temp.0.join("rotated-phonetic.xlsx");
    formats::save(&mut rotated, &rotated_path).unwrap();
    let rotated = formats::open(&rotated_path).unwrap();
    let rotated_pages = layout::pages(&rotated, &mut engine).unwrap();
    let angle = |needle| {
        rotated_pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == needle => Some(glyph.rotation),
                _ => None,
            })
            .unwrap()
    };
    assert_ne!(angle("東"), 0.);
    assert_eq!(angle("と"), angle("東"));
    for (column, row, explicit, expected) in [
        (Some("1"), None, None, true),
        (None, Some("1"), None, true),
        (Some("1"), Some("0"), None, false),
        (Some("1"), Some("1"), Some("0"), false),
    ] {
        let mut package = Package::read(&path).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        let part = sheets[0].source_part.as_deref().unwrap();
        let mut worksheet = package.get(part).unwrap();
        if let Some(value) = column {
            worksheet
                .child_mut("cols")
                .unwrap()
                .child_mut("col")
                .unwrap()
                .set("phonetic", value);
        }
        let source_row = worksheet
            .child_mut("sheetData")
            .unwrap()
            .child_mut("row")
            .unwrap();
        if let Some(value) = row {
            source_row.set("ph", value);
        }
        let source_cell = source_row.child_mut("c").unwrap();
        source_cell.child_mut("is").unwrap().remove("phoneticPr");
        source_cell.child_mut("is").unwrap().push(
            Element::new("phoneticPr")
                .with("fontId", "0")
                .with("alignment", "left"),
        );
        source_cell.attrs.retain(|(key, _)| key != "ph");
        if let Some(value) = explicit {
            source_cell.set("ph", value);
        }
        package.put(part, &worksheet);
        let variant = temp.0.join("inherited-phonetic.xlsx");
        package.write(&variant).unwrap();
        let mut doc = formats::open(&variant).unwrap();
        formats::save(&mut doc, &variant).unwrap();
        let doc = formats::open(&variant).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(
            sheets[0].cell(1, 1).unwrap().phonetic_alignment,
            Some(PhoneticAlignment::Left)
        );
        assert_eq!(
            sheets[0].cell(1, 1).unwrap().phonetic_type,
            Some(PhoneticType::FullWidthKatakana)
        );
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(
            pages[0]
                .draws
                .iter()
                .any(|draw| { matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "ト") }),
            expected
        );
        let mut doc = doc;
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let cell = sheets[0].ensure_cell(1, 1);
        cell.show_phonetic = !expected;
        cell.phonetic_visibility = Some(!expected);
        formats::save(&mut doc, &variant).unwrap();
        let doc = formats::open(&variant).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        let cell = sheets[0].cell(1, 1).unwrap();
        assert_eq!(cell.show_phonetic, !expected);
        assert_eq!(cell.phonetic_text.as_deref(), Some("とうきょう"));
        if expected {
            assert!(pages[0].draws.iter().any(|draw| {
                matches!(draw, Draw::Glyph(glyph) if glyph.unicode == "ト" && (glyph.size - 11.).abs() < 0.01)
            }));
        }
    }
}

#[test]
fn xlsx_custom_shape_outline_and_text_rectangle_recalculate_after_resize() {
    let temp = Temp::new();
    let path = temp.0.join("shape.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].shapes.push(Shape::new(
        "text rectangle",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 20.,
            width: 100.,
            height: 100.,
        },
        0,
    ));
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let xml = package
        .parts
        .iter_mut()
        .find(|(name, _)| name.starts_with("xl/drawings/") && name.ends_with(".xml"))
        .unwrap()
        .1;
    *xml = std::str::from_utf8(xml)
        .unwrap()
        .replace(
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
            r#"<a:custGeom><a:gdLst><a:gd name="textRight" fmla="+- w 0 127000"/></a:gdLst>
            <a:rect l="254000" t="hd4" r="textRight" b="b"/>
            <a:pathLst><a:path w="0" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo>
            <a:lnTo><a:pt x="textRight" y="0"/></a:lnTo><a:lnTo><a:pt x="textRight" y="100"/></a:lnTo>
            <a:lnTo><a:pt x="0" y="100"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom>"#,
        )
        .into_bytes();
    package.write(&path).unwrap();
    let check = |doc: &Document, expected_width: f32, expected_height: f32| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let (bounds, page) =
            layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
                .unwrap();
        let [right, bottom] = page
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path { commands, .. } => match commands.get(2) {
                    Some(PathCommand::Line(point)) => Some(*point),
                    _ => None,
                },
                _ => None,
            })
            .unwrap();
        let Draw::Clip { x, y, w, h } = page
            .draws
            .iter()
            .find(|draw| matches!(draw, Draw::Clip { .. }))
            .unwrap()
        else {
            unreachable!()
        };
        for (actual, expected) in [
            (bounds[0] + x, 37.2),
            (bounds[1] + y, 23.6 + expected_height / 4.),
            (*w, expected_width - 44.4),
            (*h, expected_height * 0.75 - 7.2),
            (bounds[0] + right, expected_width),
            (bounds[1] + bottom, 20. + expected_height),
        ] {
            assert!((actual - expected).abs() < 0.01, "{actual} != {expected}");
        }
    };
    let mut doc = formats::open(&path).unwrap();
    check(&doc, 100., 100.);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].shapes[0].anchor = DrawingAnchor::Absolute {
        x: 10.,
        y: 20.,
        width: 200.,
        height: 160.,
    };
    check(&doc, 200., 160.);
    formats::save(&mut doc, &path).unwrap();
    check(&formats::open(&path).unwrap(), 200., 160.);
}

#[test]
fn xlsx_deleting_shape_detaches_only_its_connector_endpoint() {
    let temp = Temp::new();
    let path = temp.0.join("connector.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for (index, preset) in ["rect", "rect", "line"].into_iter().enumerate() {
        sheets[0].shapes.push(Shape::new(
            preset,
            preset,
            DrawingAnchor::Absolute {
                x: 10. + index as f32 * 100.,
                y: 20.,
                width: 80.,
                height: 40.,
            },
            index as u32,
        ));
    }
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = package
        .parts
        .keys()
        .find(|name| name.starts_with("xl/drawings/") && name.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = package.get(&part).unwrap();
    let ids: Vec<_> = drawing
        .elements()
        .map(|anchor| {
            anchor
                .child("sp")
                .unwrap()
                .child("nvSpPr")
                .unwrap()
                .child("cNvPr")
                .unwrap()
                .attr("id")
                .unwrap()
                .to_owned()
        })
        .collect();
    let anchor = drawing.elements_mut().nth(2).unwrap();
    let shape = anchor.child_mut("sp").unwrap();
    shape.name = "xdr:cxnSp".into();
    let properties = shape.child_mut("nvSpPr").unwrap();
    properties.name = "xdr:nvCxnSpPr".into();
    properties.remove("cNvSpPr");
    let mut connections = Element::new("xdr:cNvCxnSpPr");
    connections.push(Element::new("a:stCxn").with("id", &ids[0]).with("idx", "1"));
    connections.push(
        Element::new("a:endCxn")
            .with("id", &ids[1])
            .with("idx", "3"),
    );
    properties.push(connections);
    package.put(&part, &drawing);
    package.write(&path).unwrap();

    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].shapes.len(), 3);
    let connector_anchor = sheets[0].shapes[2].anchor.clone();
    sheets[0].shapes.remove(0);
    sheets[0].shapes.push(Shape::new(
        "replacement",
        "rect",
        connector_anchor.clone(),
        3,
    ));
    formats::save(&mut doc, &path).unwrap();
    let saved = Package::read(&path).unwrap().get(&part).unwrap();
    let connector = saved
        .elements()
        .find_map(|anchor| anchor.child("cxnSp"))
        .unwrap();
    let connections = connector
        .child("nvCxnSpPr")
        .unwrap()
        .child("cNvCxnSpPr")
        .unwrap();
    assert!(connections.child("stCxn").is_none());
    let end = connections.child("endCxn").unwrap();
    assert_eq!(end.attr("id"), Some(ids[1].as_str()));
    assert_eq!(end.attr("idx"), Some("3"));
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        unreachable!()
    };
    let connector = sheets[0]
        .shapes
        .iter()
        .find(|shape| shape.source_id.as_deref() == Some(ids[2].as_str()))
        .unwrap();
    assert_eq!(connector.anchor, connector_anchor);
}

#[test]
fn xlsx_stacked_word_art_preserves_print_column_order_after_save() {
    let temp = Temp::new();
    let source = temp.0.join("source.xlsx");
    let output = temp.0.join("edited.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let mut shape = Shape::new(
        "AB",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 160.,
            height: 100.,
        },
        0,
    );
    shape.vertical_alignment = "top".into();
    shape.text[0].text = "AB".into();
    shape.text.push(Paragraph {
        text: "CD".into(),
        style: Style::default(),
        page_break_before: false,
        format: ParagraphFormat::default(),
    });
    sheets[0].shapes.push(shape);
    formats::save(&mut doc, &source).unwrap();
    let original = Package::read(&source).unwrap();
    let part = original
        .parts
        .keys()
        .find(|name| name.starts_with("xl/drawings/") && name.ends_with(".xml"))
        .unwrap();
    for (direction, rtl) in [("wordArtVert", false), ("wordArtVertRtl", true)] {
        let mut package = original.clone();
        let xml = String::from_utf8(package.parts[part].clone()).unwrap();
        package.parts.insert(
            part.clone(),
            xml.replacen("<a:bodyPr", &format!("<a:bodyPr vert=\"{direction}\""), 1)
                .replacen("<a:rPr ", "<a:rPr spc=\"600\" baseline=\"30000\" ", 1)
                .replacen(
                    ">AB</a:t>",
                    ">A</a:t></a:r><a:r><a:rPr sz=\"1400\" baseline=\"-25000\"/><a:t>A</a:t>",
                    1,
                )
                .into_bytes(),
        );
        package.write(&source).unwrap();
        let check = |doc: &Document| {
            let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
            let glyph = |label| {
                pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Glyph(glyph) if glyph.unicode == label => Some((glyph.x, glyph.y)),
                        _ => None,
                    })
                    .unwrap()
            };
            let pair: Vec<_> = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == "A" => Some((glyph.x, glyph.y)),
                    _ => None,
                })
                .collect();
            let [(ax, ay), (bx, by)] = pair.as_slice() else {
                panic!("expected two A glyphs")
            };
            let (cx, cy) = glyph("C");
            let (_, dy) = glyph("D");
            assert!(ay < by && cy < dy);
            assert!((ax - bx - 7.7).abs() < 0.02);
            assert!((by - ay - 22.1).abs() < 0.02);
            assert_eq!(*ax > cx, rtl);
        };
        let mut edited = formats::open(&source).unwrap();
        check(&edited);
        let Content::Sheets(sheets) = &mut edited.content else {
            unreachable!()
        };
        sheets[0].shapes[0].fill = Some([21, 70, 30, 255]);
        formats::save(&mut edited, &output).unwrap();
        let saved = Package::read(&output).unwrap();
        assert!(
            std::str::from_utf8(&saved.parts[part])
                .unwrap()
                .contains(&format!("vert=\"{direction}\""))
        );
        assert!(
            std::str::from_utf8(&saved.parts[part])
                .unwrap()
                .contains("spc=\"600\"")
        );
        check(&formats::open(&output).unwrap());
        let mut reopened = formats::open(&output).unwrap();
        let Content::Sheets(sheets) = &mut reopened.content else {
            unreachable!()
        };
        let shape = &mut sheets[0].shapes[0];
        if let DrawingAnchor::Absolute { height, .. } = &mut shape.anchor {
            *height = 44.;
        }
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        let columns: Vec<_> = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "A" => Some(glyph.x),
                _ => None,
            })
            .collect();
        assert_eq!(columns.len(), 2);
        let unshifted_delta = columns[0] - columns[1] - 7.7;
        assert!(unshifted_delta.abs() > 10.);
        assert_eq!(unshifted_delta > 0., rtl);
    }
    let horizontal_position = |spacing: u16, baseline: i32| {
        let mut package = original.clone();
        let xml = String::from_utf8(package.parts[part].clone()).unwrap();
        package.parts.insert(
            part.clone(),
            xml.replacen(
                "<a:rPr ",
                &format!("<a:rPr spc=\"{spacing}\" baseline=\"{baseline}\" "),
                1,
            )
            .into_bytes(),
        );
        package.write(&source).unwrap();
        let doc = formats::open(&source).unwrap();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let glyph_position = |label| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == label => Some((glyph.x, glyph.y)),
                    _ => None,
                })
                .unwrap()
        };
        let (ax, ay) = glyph_position("A");
        let (bx, _) = glyph_position("B");
        (bx - ax, ay, glyph_position("C").1)
    };
    let (advance, first_y, next_y) = horizontal_position(0, 0);
    let spaced_advance = horizontal_position(600, 0).0;
    assert!(
        (spaced_advance - advance - 6.).abs() < 0.02,
        "expected 6 pt of additional spacing, got {} pt (advance {advance} → {spaced_advance})",
        spaced_advance - advance
    );
    let (_, raised_y, after_raised_y) = horizontal_position(0, 30_000);
    assert!((raised_y - first_y).abs() < 0.02);
    assert!((after_raised_y - next_y - 4.2).abs() < 0.02);
    let (_, lowered_y, after_lowered_y) = horizontal_position(0, -25_000);
    assert!((lowered_y - first_y - 3.5).abs() < 0.02);
    assert!((after_lowered_y - next_y - 3.5).abs() < 0.02);
}

#[test]
fn xlsx_word_underline_prints_gaps_in_horizontal_and_stacked_text() {
    let temp = Temp::new();
    let path = temp.0.join("underlines.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let mut shape = Shape::new(
        "Underline",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 150.,
            height: 120.,
        },
        0,
    );
    shape.stroke = None;
    shape.text[0].text = "A A".into();
    let mut second = shape.text[0].clone();
    second.text = "B".into();
    shape.text.push(second);
    sheets[0].shapes.push(shape);
    formats::save(&mut doc, &path).unwrap();
    let original = Package::read(&path).unwrap();
    let part = original
        .parts
        .keys()
        .find(|name| name.starts_with("xl/drawings/") && name.ends_with(".xml"))
        .unwrap();
    for vertical in [false, true] {
        for (underline, expected) in [("sng", 1), ("words", 2)] {
            let mut package = original.clone();
            let xml = String::from_utf8(package.parts[part].clone()).unwrap();
            let xml = if vertical {
                xml.replacen("<a:bodyPr", "<a:bodyPr vert=\"wordArtVert\"", 1)
            } else {
                xml
            };
            package.parts.insert(
                part.clone(),
                xml.replacen("u=\"none\"", &format!("u=\"{underline}\""), 1)
                    .replacen("</a:rPr>", "<a:highlight><a:srgbClr val=\"FFE060\"/></a:highlight><a:uFill><a:solidFill><a:srgbClr val=\"D22274\"/></a:solidFill></a:uFill></a:rPr>", 1)
                    .rsplit_once("</a:rPr>")
                    .map(|(head, tail)| format!("{head}<a:highlight><a:srgbClr val=\"40CFE0\"/></a:highlight></a:rPr>{tail}"))
                    .unwrap()
                    .into_bytes(),
            );
            package.write(&path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].shapes[0].fill = Some([230, 240, 250, 255]);
            let saved = temp.0.join("saved.xlsx");
            formats::save(&mut doc, &saved).unwrap();
            let doc = formats::open(&saved).unwrap();
            let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
            let draws = &pages[0].draws;
            let highlight = draws
                .iter()
                .position(|draw| {
                    matches!(
                        draw,
                        Draw::Path {
                            fill: Some([255, 224, 96, 255]),
                            ..
                        }
                    )
                })
                .unwrap();
            let first_glyph = draws
                .iter()
                .position(|draw| {
                    matches!(
                        draw, Draw::Glyph(glyph) if glyph.unicode == "A"
                    )
                })
                .unwrap();
            assert!(highlight < first_glyph);
            let second_highlight = draws
                .iter()
                .position(|draw| {
                    matches!(
                        draw,
                        Draw::Path {
                            fill: Some([64, 207, 224, 255]),
                            ..
                        }
                    )
                })
                .unwrap();
            assert!(highlight < second_highlight && second_highlight < first_glyph);
            assert!(
                draws
                    .iter()
                    .rposition(|draw| matches!(
                        draw,
                        Draw::Path {
                            fill: Some([255, 224, 96, 255]),
                            ..
                        }
                    ))
                    .unwrap()
                    < first_glyph
            );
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
                    } if vertical && x == x2 => Some((*y, *y2, *color)),
                    Draw::Line {
                        x,
                        y,
                        x2,
                        y2,
                        color,
                        ..
                    } if !vertical && y == y2 => Some((*x, *x2, *color)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                lines.len(),
                expected,
                "vertical={vertical}, underline={underline}"
            );
            if let [first, second] = lines.as_slice() {
                assert!(first.1 < second.0);
            }
            assert!(lines.iter().all(|line| line.2 == [210, 34, 116]));
            assert!(pages[0].draws.iter().any(|draw| matches!(
                draw, Draw::Glyph(glyph) if glyph.unicode == "A" && glyph.color != [210, 34, 116]
            )));
            let mut doc = doc;
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].print.black_and_white = true;
            let mut engine = TextEngine::default();
            let pages = layout::pages(&doc, &mut engine).unwrap();
            let (_, _, pixels) = engine.raster(&pages[0], 1.);
            assert!(pixels.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2]));
            assert!(pixels.chunks_exact(4).any(|p| p[..3] == [219; 3]));
        }
    }
}

#[test]
fn xlsx_adjusted_shapes_preserve_text_bounds_after_resize_and_save() {
    let temp = Temp::new();
    let path = temp.0.join("snipped.xlsx");
    for (preset, adjustments, insets) in [
        ("snip1Rect", &[("adj", 40_000)][..], [0., 0.2, 0.2, 0.]),
        (
            "snip2SameRect",
            &[("adj1", 40_000), ("adj2", 20_000)],
            [0.2, 0.2, 0.2, 0.1],
        ),
        (
            "snip2DiagRect",
            &[("adj1", 20_000), ("adj2", 40_000)],
            [0.2; 4],
        ),
        (
            "snipRoundRect",
            &[("adj1", 20_000), ("adj2", 40_000)],
            [0.058578, 0.058578, 0.2, 0.],
        ),
        ("roundRect", &[("adj", 40_000)], [0.117156; 4]),
        ("round1Rect", &[("adj", 40_000)], [0., 0., 0.117156, 0.]),
        (
            "round2SameRect",
            &[("adj1", 20_000), ("adj2", 40_000)],
            [0.117156, 0.058578, 0.117156, 0.117156],
        ),
        (
            "round2DiagRect",
            &[("adj1", 20_000), ("adj2", 40_000)],
            [0.117156; 4],
        ),
        ("plaque", &[("adj", 40_000)], [0.282844; 4]),
        ("plus", &[("adj", 40_000)], [0., 0.4, 0., 0.4]),
        ("foldedCorner", &[("adj", 40_000)], [0., 0., 0., 0.4]),
        ("frame", &[("adj1", 20_000)], [0.2; 4]),
        ("halfFrame", &[("adj1", 30_000), ("adj2", 20_000)], [0.; 4]),
        ("diamond", &[], [0.25; 4]),
        ("ellipse", &[], [0.1464466; 4]),
        ("rtTriangle", &[], [1. / 12., 7. / 12., 5. / 12., 1. / 12.]),
        ("triangle", &[("adj", 80_000)], [0.4, 0.5, 0.1, 0.]),
        ("parallelogram", &[("adj", 40_000)], [0.21666667; 4]),
        (
            "trapezoid",
            &[("adj", 40_000)],
            [0.21333333, 0.21333333, 0.21333333, 0.],
        ),
        ("hexagon", &[("adj", 40_000)], [0.20166667; 4]),
        ("octagon", &[("adj", 40_000)], [0.2; 4]),
        ("flowChartManualInput", &[], [0., 0.2, 0., 0.]),
        ("flowChartDisplay", &[], [1. / 6., 0., 1. / 6., 0.]),
        ("flowChartDelay", &[], [0., 0.1464466, 0.1464466, 0.1464466]),
        ("flowChartManualOperation", &[], [0.2, 0., 0.2, 0.]),
        ("flowChartMerge", &[], [0.25, 0., 0.25, 0.5]),
        ("flowChartDocument", &[], [0., 0., 0., 4278. / 21600.]),
        (
            "flowChartMultidocument",
            &[],
            [0., 3675. / 21600., 3005. / 21600., 818. / 21600.],
        ),
        ("flowChartPreparation", &[], [0.2, 0., 0.2, 0.]),
        ("flowChartProcess", &[], [0.; 4]),
        ("flowChartPredefinedProcess", &[], [0.125, 0., 0.125, 0.]),
        ("flowChartInternalStorage", &[], [0.125, 0.125, 0., 0.]),
        ("flowChartMagneticDisk", &[], [0., 1. / 3., 0., 1. / 6.]),
        ("flowChartMagneticDrum", &[], [1. / 6., 0., 1. / 3., 0.]),
        ("flowChartAlternateProcess", &[], [0.29289 / 6.; 4]),
        ("flowChartMagneticTape", &[], [0.1464466; 4]),
        ("flowChartOnlineStorage", &[], [1. / 6., 0., 1. / 6., 0.]),
        ("flowChartDecision", &[], [0.25; 4]),
        ("flowChartSort", &[], [0.25; 4]),
        ("flowChartCollate", &[], [0.25; 4]),
        ("flowChartOfflineStorage", &[], [0.25, 0., 0.25, 0.5]),
        ("flowChartPunchedCard", &[], [0., 0.2, 0., 0.]),
        ("flowChartPunchedTape", &[], [0., 0.2, 0., 0.2]),
        ("flowChartExtract", &[], [0.25, 0.5, 0.25, 0.]),
        ("flowChartConnector", &[], [0.1464466; 4]),
        ("flowChartOr", &[], [0.1464466; 4]),
        ("flowChartSummingJunction", &[], [0.1464466; 4]),
        ("flowChartOffpageConnector", &[], [0., 0., 0., 0.2]),
        ("flowChartInputOutput", &[], [0.2, 0., 0.2, 0.]),
        (
            "flowChartTerminator",
            &[],
            [
                1018. / 21600.,
                3163. / 21600.,
                1018. / 21600.,
                3163. / 21600.,
            ],
        ),
        (
            "nonIsoscelesTrapezoid",
            &[("adj1", 20_000), ("adj2", 40_000)],
            [0.10666667, 0.21333333, 0.21333333, 0.],
        ),
        ("diagStripe", &[("adj", 40_000)], [0., 0., 0.3, 0.3]),
        (
            "heptagon",
            &[("hf", 100_000), ("vf", 100_000)],
            [0.109085, 0.188255, 0.109085, 0.188255],
        ),
        (
            "decagon",
            &[("vf", 100_000)],
            [0.0954915, 0.20610738, 0.0954915, 0.20610738],
        ),
        ("dodecagon", &[], [2894. / 21600.; 4]),
        ("star4", &[("adj", 25_000)], [0.3232233; 4]),
        (
            "star6",
            &[("adj", 25_000), ("hf", 100_000)],
            [0.25, 0.28349365, 0.25, 0.28349365],
        ),
        ("star8", &[("adj", 25_000)], [0.26903; 4]),
        (
            "star7",
            &[("adj", 25_000), ("hf", 100_000), ("vf", 100_000)],
            [0.3045425, 0.2747575, 0.3045425, 0.3441275],
        ),
        (
            "star10",
            &[("adj", 25_000), ("hf", 100_000)],
            [0.297745, 0.3530525, 0.297745, 0.3530525],
        ),
        ("star12", &[("adj", 25_000)], [0.3232233; 4]),
        ("star16", &[("adj", 25_000)], [0.3232233; 4]),
        ("star24", &[("adj", 25_000)], [0.3232233; 4]),
        ("star32", &[("adj", 25_000)], [0.3232233; 4]),
        (
            "star5",
            &[("adj", 25_000), ("hf", 100_000), ("vf", 100_000)],
            [0.26223588, 0.29774576, 0.26223588, 0.25],
        ),
        (
            "pentagon",
            &[("hf", 90_000), ("vf", 100_000)],
            [0.23549664, 0.21352549, 0.23549664, 0.0954915],
        ),
        (
            "rightArrow",
            &[("adj1", 40_000), ("adj2", 60_000)],
            [0., 0.3, 0.192, 0.3],
        ),
        (
            "leftArrow",
            &[("adj1", 40_000), ("adj2", 60_000)],
            [0.192, 0.3, 0., 0.3],
        ),
        (
            "upArrow",
            &[("adj1", 40_000), ("adj2", 60_000)],
            [0.3, 0.2, 0.3, 0.2],
        ),
        (
            "downArrow",
            &[("adj1", 40_000), ("adj2", 60_000)],
            [0.3, 0., 0.3, 0.24],
        ),
        ("chevron", &[("adj", 60_000)], [0.48, 0., 0.48, 0.]),
        ("homePlate", &[("adj", 60_000)], [0., 0., 0.24, 0.]),
        (
            "corner",
            &[("adj1", 40_000), ("adj2", 25_000)],
            [0., 0.6, 0., 0.],
        ),
        (
            "leftRightArrow",
            &[("adj1", 40_000), ("adj2", 60_000)],
            [0.192, 0.3, 0.192, 0.3],
        ),
        (
            "upDownArrow",
            &[("adj1", 40_000), ("adj2", 60_000)],
            [0.3, 0.2, 0.3, 0.2],
        ),
    ] {
        let mut doc = Document::new(Kind::Spreadsheet);
        for [width, height] in [[100., 80.], [120., 160.]] {
            let anchor = DrawingAnchor::Absolute {
                x: 10.,
                y: 20.,
                width,
                height,
            };
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            if let Some(shape) = sheets[0].shapes.first_mut() {
                shape.anchor = anchor;
            } else {
                let mut shape = Shape::new("text", preset, anchor, 0);
                if !adjustments.is_empty() {
                    shape.geometry = ShapeGeometry::AdjustedPreset {
                        name: preset.into(),
                        adjustments: adjustments
                            .iter()
                            .map(|(name, value)| ((*name).into(), *value))
                            .collect(),
                    };
                }
                sheets[0].shapes.push(shape);
            }
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            let (bounds, mut page) =
                layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut TextEngine::default())
                    .unwrap();
            let Draw::Clip { x, y, w, h } = page
                .draws
                .iter()
                .find(|draw| matches!(draw, Draw::Clip { .. }))
                .unwrap()
            else {
                unreachable!()
            };
            let mut edges = insets;
            if preset == "plus" && width <= height {
                edges.rotate_left(1);
            }
            if width < height {
                edges = match preset {
                    "parallelogram" => [0.25; 4],
                    "trapezoid" => [0.26666667, 0.26666667, 0.26666667, 0.],
                    "nonIsoscelesTrapezoid" => [0.13333333, 0.26666667, 0.26666667, 0.],
                    "hexagon" => [0.24166667; 4],
                    "rightArrow" => [0., 0.3, 0.24, 0.3],
                    "leftArrow" => [0.24, 0.3, 0., 0.3],
                    "upArrow" => [0.3, 0.18, 0.3, 0.18],
                    "downArrow" => [0.3, 0., 0.3, 0.18],
                    "chevron" => [0.; 4],
                    "homePlate" => [0., 0., 0.3, 0.],
                    "corner" => [0., 0., 0.75, 0.],
                    "leftRightArrow" => [0.2, 0.3, 0.2, 0.3],
                    "upDownArrow" => [0.3, 0.18, 0.3, 0.18],
                    _ => edges,
                };
            }
            let [left, top, right, bottom] = if matches!(
                preset,
                "diamond"
                    | "ellipse"
                    | "rtTriangle"
                    | "triangle"
                    | "parallelogram"
                    | "trapezoid"
                    | "nonIsoscelesTrapezoid"
                    | "diagStripe"
                    | "flowChartManualInput"
                    | "flowChartDisplay"
                    | "flowChartDelay"
                    | "flowChartManualOperation"
                    | "flowChartMerge"
                    | "flowChartDocument"
                    | "flowChartMultidocument"
                    | "flowChartPreparation"
                    | "flowChartTerminator"
                    | "flowChartProcess"
                    | "flowChartPredefinedProcess"
                    | "flowChartInternalStorage"
                    | "flowChartMagneticDisk"
                    | "flowChartMagneticDrum"
                    | "flowChartMagneticTape"
                    | "flowChartOnlineStorage"
                    | "flowChartDecision"
                    | "flowChartSort"
                    | "flowChartCollate"
                    | "flowChartOfflineStorage"
                    | "flowChartPunchedCard"
                    | "flowChartPunchedTape"
                    | "flowChartExtract"
                    | "flowChartConnector"
                    | "flowChartOr"
                    | "flowChartSummingJunction"
                    | "flowChartOffpageConnector"
                    | "flowChartInputOutput"
                    | "hexagon"
                    | "pentagon"
                    | "heptagon"
                    | "decagon"
                    | "dodecagon"
                    | "star4"
                    | "star5"
                    | "star6"
                    | "star7"
                    | "star8"
                    | "star10"
                    | "star12"
                    | "star16"
                    | "star24"
                    | "star32"
                    | "rightArrow"
                    | "leftArrow"
                    | "upArrow"
                    | "downArrow"
                    | "chevron"
                    | "homePlate"
                    | "corner"
                    | "leftRightArrow"
                    | "upDownArrow"
            ) {
                let [l, t, r, b] = edges;
                [l * width, t * height, r * width, b * height]
            } else {
                edges.map(|inset| inset * width.min(height))
            };
            for (actual, expected) in [
                (bounds[0] + x, 17.2 + left),
                (bounds[1] + y, 23.6 + top),
                (*w, (width - 14.4 - left - right).max(0.)),
                (*h, (height - 7.2 - top - bottom).max(0.)),
            ] {
                assert!(
                    (actual - expected).abs() < 0.01,
                    "{preset}: {actual} != {expected}"
                );
            }
            if preset.starts_with("flowChart") {
                let commands = page
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Path {
                            commands,
                            fill: Some(_),
                            ..
                        } => Some(commands),
                        _ => None,
                    })
                    .unwrap();
                let (count, start) = match preset {
                    "flowChartManualInput" => (5, [0., 0.2]),
                    "flowChartDisplay" => (7, [0., 0.5]),
                    "flowChartDelay" => (6, [0., 0.]),
                    "flowChartManualOperation" | "flowChartDocument" => (5, [0., 0.]),
                    "flowChartMultidocument" => (19, [0., 3675. / 21600.]),
                    "flowChartMagneticDisk" => (7, [0., 1. / 6.]),
                    "flowChartMagneticDrum" => (8, [1. / 6., 0.]),
                    "flowChartAlternateProcess" => (10, [width.min(height) / (6. * width), 0.]),
                    "flowChartMagneticTape" => (8, [0.5, 1.]),
                    "flowChartOnlineStorage" => (8, [1. / 6., 0.]),
                    "flowChartMerge" => (4, [0., 0.]),
                    "flowChartPreparation" => (7, [0., 0.5]),
                    "flowChartProcess"
                    | "flowChartPredefinedProcess"
                    | "flowChartInternalStorage" => (5, [0., 0.]),
                    "flowChartDecision" | "flowChartSort" => (5, [0., 0.5]),
                    "flowChartCollate" => (7, [0., 0.]),
                    "flowChartOfflineStorage" => (4, [0., 0.]),
                    "flowChartPunchedCard" => (6, [0., 0.2]),
                    "flowChartPunchedTape" => (11, [0., 0.1]),
                    "flowChartExtract" => (4, [0., 1.]),
                    "flowChartConnector" | "flowChartOr" | "flowChartSummingJunction" => {
                        (6, [0., 0.5])
                    }
                    "flowChartOffpageConnector" => (6, [0., 0.]),
                    "flowChartInputOutput" => (5, [0., 1.]),
                    "flowChartTerminator" => (8, [3475. / 21600., 0.]),
                    _ => unreachable!(),
                };
                assert_eq!(commands.len(), count);
                let PathCommand::Move([x, y]) = commands[0] else {
                    panic!("missing flowchart outline")
                };
                assert!((bounds[0] + x - 10. - start[0] * width).abs() < 0.01);
                assert!((bounds[1] + y - 20. - start[1] * height).abs() < 0.01);
                if preset == "flowChartPunchedTape" {
                    let PathCommand::Cubic([_, _, _, _, x, y]) = commands[1] else {
                        panic!("missing punched tape wave");
                    };
                    assert!((bounds[0] + x - 10. - width * 0.25).abs() < 0.01);
                    assert!((bounds[1] + y - 20. - height * 0.2).abs() < 0.01);
                }
                if matches!(preset, "flowChartSort" | "flowChartOfflineStorage") {
                    let (start, end) = page
                        .draws
                        .iter()
                        .find_map(|draw| match draw {
                            Draw::Path {
                                commands,
                                fill: None,
                                stroke: Some(_),
                            } => match commands.as_slice() {
                                [PathCommand::Move(start), PathCommand::Line(end)] => {
                                    Some((*start, *end))
                                }
                                _ => None,
                            },
                            _ => None,
                        })
                        .unwrap();
                    let [left, right, level] = if preset == "flowChartSort" {
                        [0., 1., 0.5]
                    } else {
                        [0.4, 0.6, 0.8]
                    };
                    assert!((bounds[0] + start[0] - 10. - width * left).abs() < 0.01);
                    assert!((bounds[0] + end[0] - 10. - width * right).abs() < 0.01);
                    for y in [start[1], end[1]] {
                        assert!((bounds[1] + y - 20. - height * level).abs() < 0.01);
                    }
                }
                if matches!(preset, "flowChartMagneticTape" | "flowChartOnlineStorage") {
                    let (index, [dx, dy]) = if preset == "flowChartMagneticTape" {
                        (4, [0.8535534, 0.8535534])
                    } else {
                        (2, [5. / 6., 0.5])
                    };
                    let PathCommand::Cubic([_, _, _, _, x, y]) = commands[index] else {
                        panic!("missing storage outline curve");
                    };
                    assert!((bounds[0] + x - 10. - dx * width).abs() < 0.01);
                    assert!((bounds[1] + y - 20. - dy * height).abs() < 0.01);
                }
                if preset == "flowChartConnector" {
                    let PathCommand::Cubic([_, _, _, _, x, y]) = commands[1] else {
                        panic!("missing connector curve");
                    };
                    assert!((bounds[0] + x - 10. - 0.5 * width).abs() < 0.01);
                    assert!((bounds[1] + y - 20.).abs() < 0.01);
                }
                if preset == "flowChartOffpageConnector" {
                    let PathCommand::Line([x, y]) = commands[3] else {
                        panic!("missing off-page connector point");
                    };
                    assert!((bounds[0] + x - 10. - 0.5 * width).abs() < 0.01);
                    assert!((bounds[1] + y - 20. - height).abs() < 0.01);
                }
                if matches!(preset, "flowChartDisplay" | "flowChartDelay") {
                    let arc_start = if preset == "flowChartDisplay" { 3 } else { 2 };
                    let PathCommand::Cubic([_, _, _, _, x, y]) = commands[arc_start] else {
                        panic!("missing rounded right edge");
                    };
                    assert!((bounds[0] + x - 10. - width).abs() < 0.01);
                    assert!((bounds[1] + y - 20. - 0.5 * height).abs() < 0.01);
                }
                if matches!(preset, "flowChartMagneticDisk" | "flowChartMagneticDrum") {
                    let upper_seam = page
                        .draws
                        .iter()
                        .find_map(|draw| match draw {
                            Draw::Path {
                                commands,
                                fill: None,
                                stroke: Some(_),
                            } if commands.len() == 3 => Some(commands),
                            _ => None,
                        })
                        .unwrap();
                    let [
                        PathCommand::Move(start),
                        PathCommand::Cubic([_, _, _, _, x1, y1]),
                        PathCommand::Cubic([_, _, _, _, x2, y2]),
                    ] = upper_seam.as_slice()
                    else {
                        panic!("missing disk seam")
                    };
                    let expected = if preset == "flowChartMagneticDisk" {
                        [[1., 1. / 6.], [0.5, 1. / 3.], [0., 1. / 6.]]
                    } else {
                        [[5. / 6., 1.], [2. / 3., 0.5], [5. / 6., 0.]]
                    };
                    for ([x, y], [dx, dy]) in
                        [*start, [*x1, *y1], [*x2, *y2]].into_iter().zip(expected)
                    {
                        assert!((bounds[0] + x - 10. - dx * width).abs() < 0.01);
                        assert!((bounds[1] + y - 20. - dy * height).abs() < 0.01);
                    }
                }
                if preset == "flowChartMultidocument" {
                    let outline = page
                        .draws
                        .iter()
                        .find_map(|draw| match draw {
                            Draw::Path {
                                commands,
                                fill: None,
                                stroke: Some(_),
                            } => Some(commands),
                            _ => None,
                        })
                        .unwrap();
                    assert_eq!(outline.len(), 15);
                    for (index, [dx, dy]) in
                        [(0, [0., 3675.]), (5, [1532., 3675.]), (10, [2972., 1815.])]
                    {
                        let PathCommand::Move([x, y]) = outline[index] else {
                            panic!("missing individual page outline");
                        };
                        assert!((bounds[0] + x - 10. - dx / 21600. * width).abs() < 0.01);
                        assert!((bounds[1] + y - 20. - dy / 21600. * height).abs() < 0.01);
                    }
                    assert_eq!(
                        outline
                            .iter()
                            .filter(|cmd| matches!(cmd, PathCommand::Cubic(_)))
                            .count(),
                        3
                    );
                }
                if preset == "flowChartDocument" {
                    let PathCommand::Cubic([x1, y1, x2, y2, x3, y3]) = commands[3] else {
                        panic!("missing document wave")
                    };
                    for ([x, y], [dx, dy]) in [[x1, y1], [x2, y2], [x3, y3]].into_iter().zip([
                        [0.5, 17322. / 21600.],
                        [0.5, 23922. / 21600.],
                        [0., 20172. / 21600.],
                    ]) {
                        assert!((bounds[0] + x - 10. - dx * width).abs() < 0.01);
                        assert!((bounds[1] + y - 20. - dy * height).abs() < 0.01);
                    }
                }
                if matches!(
                    preset,
                    "flowChartPredefinedProcess"
                        | "flowChartInternalStorage"
                        | "flowChartOr"
                        | "flowChartSummingJunction"
                ) {
                    let rules = page
                        .draws
                        .iter()
                        .find_map(|draw| match draw {
                            Draw::Path {
                                commands,
                                fill: None,
                                stroke: Some(_),
                            } if commands.len() == 4 => Some(commands),
                            _ => None,
                        })
                        .unwrap();
                    let [
                        PathCommand::Move(first),
                        PathCommand::Line(bottom),
                        PathCommand::Move(second),
                        PathCommand::Line(end),
                    ] = rules.as_slice()
                    else {
                        panic!("missing flowchart rules")
                    };
                    let expected = match preset {
                        "flowChartPredefinedProcess" => {
                            [[0.125, 0.], [0.125, 1.], [0.875, 0.], [0.875, 1.]]
                        }
                        "flowChartInternalStorage" => {
                            [[0.125, 0.], [0.125, 1.], [0., 0.125], [1., 0.125]]
                        }
                        "flowChartOr" => [[0.5, 0.], [0.5, 1.], [0., 0.5], [1., 0.5]],
                        _ => [
                            [0.1464466, 0.1464466],
                            [0.8535534, 0.8535534],
                            [0.8535534, 0.1464466],
                            [0.1464466, 0.8535534],
                        ],
                    };
                    for ([x, y], [dx, dy]) in [first, bottom, second, end].into_iter().zip(expected)
                    {
                        assert!((bounds[0] + x - 10. - dx * width).abs() < 0.01);
                        assert!((bounds[1] + y - 20. - dy * height).abs() < 0.01);
                    }
                }
            }
            if matches!(
                preset,
                "nonIsoscelesTrapezoid" | "diagStripe" | "homePlate" | "corner"
            ) {
                let commands = page
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Path {
                            commands,
                            fill: Some(_),
                            ..
                        } => Some(commands),
                        _ => None,
                    })
                    .unwrap();
                let [
                    PathCommand::Move(start),
                    PathCommand::Line(second),
                    PathCommand::Line(third),
                    ..,
                ] = commands.as_slice()
                else {
                    panic!("missing outline vertices")
                };
                let short = width.min(height);
                let expected = match preset {
                    "diagStripe" => [[0., 0.4 * height], [0.4 * width, 0.], [width, 0.]],
                    "homePlate" => [[0., 0.], [width - 0.6 * short, 0.], [width, 0.5 * height]],
                    "corner" => [
                        [0., 0.],
                        [0.25 * short, 0.],
                        [0.25 * short, height - 0.4 * short],
                    ],
                    _ => [[0., height], [0.2 * short, 0.], [width - 0.4 * short, 0.]],
                };
                for ([x, y], [dx, dy]) in [start, second, third].into_iter().zip(expected) {
                    assert!((bounds[0] + x - 10. - dx).abs() < 0.01);
                    assert!((bounds[1] + y - 20. - dy).abs() < 0.01);
                }
            }
            if preset.starts_with("star") {
                let Some(commands) = page.draws.iter().find_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        fill: Some(_),
                        ..
                    } => Some(commands),
                    _ => None,
                }) else {
                    panic!("missing star outline")
                };
                let (count, [dx, dy]) = match preset {
                    "star4" => (9, [0.3232233, 0.3232233]),
                    "star5" => (11, [0.3530537, 0.29774576]),
                    "star6" => (13, [0.375, 0.28349365]),
                    "star7" => (15, [0.6084709, 0.27475777]),
                    "star8" => (17, [0.26903, 0.40433]),
                    "star10" => (21, [0.57725424, 0.26223588]),
                    "star12" => (25, [0.25851855, 0.43529524]),
                    "star16" => (33, [0.254_803_7, 0.45122743]),
                    "star24" => (49, [0.252_138_8, 0.46736845]),
                    "star32" => (65, [0.251_203_8, 0.47549573]),
                    _ => unreachable!(),
                };
                assert_eq!(commands.len(), count);
                let PathCommand::Line([x, y]) = commands[1] else {
                    panic!("missing star inset")
                };
                assert!((bounds[0] + x - 10. - dx * width).abs() < 0.01);
                assert!((bounds[1] + y - 20. - dy * height).abs() < 0.01);
            }
            if matches!(preset, "pentagon" | "heptagon" | "decagon" | "dodecagon") {
                let Some([x, y]) = page.draws.iter().find_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        fill: Some(_),
                        ..
                    } => match commands.first() {
                        Some(PathCommand::Move(point)) => Some(*point),
                        _ => None,
                    },
                    _ => None,
                }) else {
                    panic!("missing polygon vertex")
                };
                let [dx, dy] = match preset {
                    "heptagon" => [0.01253604, 0.6112605],
                    "decagon" => [0., 0.5],
                    "dodecagon" => [0., 7906. / 21600.],
                    _ => [0.07202457, 0.3454915],
                };
                assert!((bounds[0] + x - 10. - dx * width).abs() < 0.01);
                assert!((bounds[1] + y - 20. - dy * height).abs() < 0.01);
            }
            if preset == "triangle" {
                let Some([x, y]) = page.draws.iter().find_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        fill: Some(_),
                        ..
                    } => match commands.first() {
                        Some(PathCommand::Move(point)) => Some(*point),
                        _ => None,
                    },
                    _ => None,
                }) else {
                    panic!("missing triangle apex")
                };
                assert!((bounds[0] + x - 10. - 0.8 * width).abs() < 0.01);
                assert!((bounds[1] + y - 20.).abs() < 0.01);
            }
            if matches!(preset, "upArrow" | "upDownArrow" | "leftRightArrow") {
                let index = if preset == "upArrow" { 2 } else { 1 };
                let Some([x, y]) = page.draws.iter().find_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        fill: Some(_),
                        ..
                    } => match commands.get(index) {
                        Some(PathCommand::Line(point)) => Some(*point),
                        _ => None,
                    },
                    _ => None,
                }) else {
                    panic!("missing arrow shoulder")
                };
                let [dx, dy] = match (preset, width > height) {
                    ("leftRightArrow", true) => [48., 0.],
                    ("leftRightArrow", false) => [60., 0.],
                    (_, true) => [0., 40.],
                    _ => [0., 72.],
                };
                assert!((bounds[0] + x - 10. - dx).abs() < 0.01);
                assert!((bounds[1] + y - 20. - dy).abs() < 0.01);
            }
            if matches!(preset, "frame" | "halfFrame") {
                page.draws.retain(|draw| matches!(draw, Draw::Path { .. }));
                let (raster_width, _, pixels) = TextEngine::default().raster_transparent(&page, 1.);
                let pixel = |x: f32, y: f32| {
                    let x = (10. + x - bounds[0]) as usize;
                    let y = (20. + y - bounds[1]) as usize;
                    let offset = 4 * (y * raster_width as usize + x);
                    &pixels[offset..offset + 4]
                };
                assert_eq!(pixel(width / 2., height / 2.)[3], 0);
                assert_eq!(pixel(5., height / 2.), [220, 235, 250, 255]);
                assert_eq!(pixel(width / 2., 5.), [220, 235, 250, 255]);
                assert_eq!(
                    pixel(width - 5., height / 2.)[3],
                    if preset == "frame" { 255 } else { 0 }
                );
            }
            if preset == "foldedCorner" {
                let paths: Vec<_> = page
                    .draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Path {
                            commands,
                            fill,
                            stroke,
                        } => Some((commands, fill, stroke)),
                        _ => None,
                    })
                    .collect();
                let [
                    (body, Some([220, 235, 250, 255]), None),
                    (flap, Some([176, 188, 200, 255]), None),
                    (outline, None, Some(_)),
                ] = paths.as_slice()
                else {
                    panic!("expected separately shaded fold and outline");
                };
                let fold = width.min(height) * 0.4;
                let bottom = [10. + width - fold, 20. + height];
                let crease = [bottom[0] + fold / 5., bottom[1] - fold * 0.8];
                let side = [10. + width, 20. + height - fold];
                for (command, [expected_x, expected_y]) in [
                    (&body[2], side),
                    (&body[3], bottom),
                    (&flap[1], crease),
                    (&outline[1], crease),
                ] {
                    let PathCommand::Line([x, y]) = command else {
                        panic!("expected fold vertex")
                    };
                    assert!((bounds[0] + x - expected_x).abs() < 0.01);
                    assert!((bounds[1] + y - expected_y).abs() < 0.01);
                }
            }
            if matches!(preset, "plaque" | "plus") {
                let commands = page
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Path {
                            commands,
                            fill: Some(_),
                            ..
                        } => Some(commands),
                        _ => None,
                    })
                    .unwrap();
                let inset = width.min(height) * 0.4;
                let point = |index| match commands[index] {
                    PathCommand::Move(point)
                    | PathCommand::Line(point)
                    | PathCommand::Cubic([_, _, _, _, point @ ..]) => point,
                    _ => panic!("missing outline vertex for {preset}"),
                };
                let second = if preset == "plaque" {
                    assert_eq!(
                        commands
                            .iter()
                            .filter(|cmd| matches!(cmd, PathCommand::Cubic(_)))
                            .count(),
                        4
                    );
                    [10. + inset, 20.]
                } else {
                    assert_eq!(
                        commands
                            .iter()
                            .filter(|cmd| matches!(cmd, PathCommand::Line(_)))
                            .count(),
                        11
                    );
                    [10. + inset, 20. + inset]
                };
                for (index, expected) in [[10., 20. + inset], second].into_iter().enumerate() {
                    let [x, y] = point(index);
                    assert!((bounds[0] + x - expected[0]).abs() < 0.01);
                    assert!((bounds[1] + y - expected[1]).abs() < 0.01);
                }
            }
        }
    }
}

#[test]
fn xlsx_nested_group_members_print_in_sheet_coordinates_and_survive_save() {
    let t = Temp::new();
    let path = t.0.join("group.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].shapes.push(Shape::new(
        "group placeholder",
        "rect",
        DrawingAnchor::Absolute {
            x: 0.,
            y: 0.,
            width: 100.,
            height: 100.,
        },
        0,
    ));
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = package
        .parts
        .keys()
        .find(|path| path.starts_with("xl/drawings/") && path.ends_with(".xml"))
        .unwrap()
        .clone();
    let xml = br#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:absoluteAnchor>
        <xdr:pos x="127000" y="254000"/><xdr:ext cx="2540000" cy="1270000"/>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="1" name="outer"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm flipH="1"><a:off x="127000" y="254000"/><a:ext cx="2540000" cy="1270000"/><a:chOff x="100" y="200"/><a:chExt cx="1000" cy="1000"/></a:xfrm></xdr:grpSpPr>
          <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="inner"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
            <xdr:grpSpPr><a:xfrm flipV=" true "><a:off x="350" y="450"/><a:ext cx="500" cy="500"/><a:chOff x="20" y="30"/><a:chExt cx="100" cy="100"/></a:xfrm></xdr:grpSpPr>
            <xdr:sp><xdr:nvSpPr><xdr:cNvPr id="3" name="leaf"/><xdr:cNvSpPr/></xdr:nvSpPr>
              <xdr:spPr><a:xfrm><a:off x="25" y="35"/><a:ext cx="50" cy="50"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="4466AA"/></a:solidFill><a:ln><a:noFill/></a:ln></xdr:spPr>
            </xdr:sp>
          </xdr:grpSp>
        </xdr:grpSp><xdr:clientData/>
      </xdr:absoluteAnchor>
    </xdr:wsDr>"#;
    package.parts.insert(part.clone(), xml.to_vec());
    package.write(&path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    let check = |doc: &Document, rotation: f32| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let points = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some([68, 102, 170, 255]),
                    ..
                } => Some(commands),
                _ => None,
            })
            .unwrap()
            .iter()
            .filter_map(|command| match command {
                PathCommand::Move(point) | PathCommand::Line(point) => Some(*point),
                _ => None,
            })
            .collect::<Vec<_>>();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        let (sin, cos) = rotation.to_radians().sin_cos();
        for (point, [x, y]) in points
            .iter()
            .zip([[155., 92.5], [105., 92.5], [105., 67.5]])
        {
            let (x, y) = (x - 110., y - 70.);
            assert!((point[0] - margins.left - (110. + cos * x - sin * y)).abs() < 0.01);
            assert!((point[1] - margins.top - (70. + sin * x + cos * y)).abs() < 0.01);
        }
    };
    check(&reopened, 0.);
    let saved = t.0.join("saved-group.xlsx");
    formats::save(&mut reopened, &saved).unwrap();
    check(&formats::open(&saved).unwrap(), 0.);
    assert_eq!(Package::read(&saved).unwrap().parts[&part], xml);
    let mut engine = TextEngine::default();
    let baseline = layout::pages(&reopened, &mut engine).unwrap().len();
    let far_member = r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="4" name="far member" hidden="1"/><xdr:cNvSpPr/></xdr:nvSpPr>
      <xdr:spPr><a:xfrm><a:off x="-5000" y="200"/><a:ext cx="100" cy="100"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="BB4422"/></a:solidFill><a:ln><a:noFill/></a:ln></xdr:spPr>
    </xdr:sp>"#;
    let group_xml = std::str::from_utf8(xml).unwrap();
    for hidden in [true, false] {
        let member = if hidden {
            far_member.to_owned()
        } else {
            far_member.replace(r#"hidden="1""#, r#"hidden="0""#)
        };
        let extended = group_xml.replace(
            "</xdr:grpSp><xdr:clientData/>",
            &format!("{member}</xdr:grpSp><xdr:clientData/>"),
        );
        package.parts.insert(part.clone(), extended.into_bytes());
        package.write(&path).unwrap();
        let extended_doc = formats::open(&path).unwrap();
        check(&extended_doc, 0.);
        let pages = layout::pages(&extended_doc, &mut engine).unwrap();
        if hidden {
            assert_eq!(pages.len(), baseline);
        } else {
            assert!(pages.len() > baseline);
        }
        assert_eq!(
            pages
                .iter()
                .flat_map(|page| &page.draws)
                .any(|draw| matches!(
                    draw,
                    Draw::Path {
                        fill: Some([187, 68, 34, 255]),
                        ..
                    }
                )),
            !hidden,
        );
        let print_pages =
            layout::print_pages_for(&extended_doc, &mut engine, layout::PrintScope::Workbook)
                .unwrap();
        assert_eq!(print_pages.len(), pages.len());
        let pdf = t.0.join(if hidden { "hidden.pdf" } else { "visible.pdf" });
        wxele::pdf::export(&print_pages, &mut engine, &pdf).unwrap();
        let bytes = std::fs::read(pdf).unwrap();
        let page_object = b"/Type /Page\n";
        assert_eq!(
            bytes
                .windows(page_object.len())
                .filter(|bytes| *bytes == page_object)
                .count(),
            pages.len(),
        );
    }
    let guided = std::str::from_utf8(xml).unwrap().replace(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
        r#"<a:custGeom>
          <a:avLst><a:gd name="ratio" fmla="val 50000"/></a:avLst>
          <a:gdLst>
            <a:gd name="right" fmla="*/ w ratio 50000"/>
            <a:gd name="bottom" fmla="pin t h b"/>
            <a:gd name="radius" fmla="*/ ss ratio 200000"/>
            <a:gd name="sweep" fmla="at2 0 1"/>
            <a:gd name="textRight" fmla="+- w 0 wd4"/>
            <a:gd name="textBottom" fmla="+- h 0 hd4"/>
          </a:gdLst>
          <a:rect l="wd4" t="hd4" r="textRight" b="textBottom"/>
          <a:pathLst><a:path w="0" h="0">
            <a:moveTo><a:pt x="l" y="t"/></a:moveTo>
            <a:lnTo><a:pt x="right" y="t"/></a:lnTo>
            <a:lnTo><a:pt x="right" y="bottom"/></a:lnTo>
            <a:lnTo><a:pt x="l" y="bottom"/></a:lnTo>
            <a:close/>
            <a:moveTo><a:pt x="hc" y="vc"/></a:moveTo>
            <a:arcTo wR="radius" hR="radius" stAng="0" swAng="sweep"/>
          </a:path></a:pathLst>
        </a:custGeom>"#,
    ).replace(
        "</xdr:spPr>",
        r#"</xdr:spPr><xdr:txBody><a:bodyPr lIns="0" tIns="0" rIns="0" bIns="0"/><a:p><a:r><a:t>文字</a:t></a:r></a:p></xdr:txBody>"#,
    );
    package
        .parts
        .insert(part.clone(), guided.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut guided_doc = formats::open(&path).unwrap();
    check(&guided_doc, 0.);
    let check_text_rectangle = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|draw| {
            let (x, y, w, h) = match draw {
                Draw::Clip { x, y, w, h } => (*x, *y, *w, *h),
                Draw::ClipPolygon(points) => {
                    let xs = points.map(|point| point[0]);
                    let ys = points.map(|point| point[1]);
                    let x = xs.into_iter().fold(f32::INFINITY, f32::min);
                    let y = ys.into_iter().fold(f32::INFINITY, f32::min);
                    (
                        x,
                        y,
                        xs.into_iter().fold(f32::NEG_INFINITY, f32::max) - x,
                        ys.into_iter().fold(f32::NEG_INFINITY, f32::max) - y,
                    )
                }
                _ => return false,
            };
            (x - margins.left - 117.5).abs() < 0.01
                && (y - margins.top - 73.75).abs() < 0.01
                && (w - 25.).abs() < 0.01
                && (h - 12.5).abs() < 0.01
        }));
    };
    check_text_rectangle(&guided_doc);
    assert!(
        layout::pages(&guided_doc, &mut TextEngine::default()).unwrap()[0]
            .draws
            .iter()
            .any(|draw| matches!(draw,
                Draw::Path { commands, fill: Some([68, 102, 170, 255]), .. }
                    if commands.iter().any(|command| matches!(command, PathCommand::Cubic(_)))
            ))
    );
    formats::save(&mut guided_doc, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts[&part],
        guided.as_bytes()
    );
    check_text_rectangle(&formats::open(&saved).unwrap());
    check(&formats::open(&saved).unwrap(), 0.);
    let rounded = std::str::from_utf8(xml).unwrap().replace(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
        r#"<a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="*/ 120001 1 3"/></a:avLst></a:prstGeom>"#,
    );
    package
        .parts
        .insert(part.clone(), rounded.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut rounded_doc = formats::open(&path).unwrap();
    let check_rounding = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let commands = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some([68, 102, 170, 255]),
                    ..
                } => Some(commands),
                _ => None,
            })
            .unwrap();
        let Some(PathCommand::Move([x, y])) = commands.first() else {
            panic!("missing rounded corner")
        };
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        assert!((x - margins.left - 145.).abs() < 0.01);
        assert!((y - margins.top - 92.5).abs() < 0.01);
        assert_eq!(
            commands
                .iter()
                .filter(|c| matches!(c, PathCommand::Cubic(_)))
                .count(),
            4
        );
    };
    check_rounding(&rounded_doc);
    formats::save(&mut rounded_doc, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts[&part],
        rounded.as_bytes()
    );
    check_rounding(&formats::open(&saved).unwrap());
    // The grouped leaf has a local width of 50, despite printing 50 pt wide.
    let grouped_formula = rounded.replace("*/ 120001 1 3", "*/ w 800 1");
    package
        .parts
        .insert(part.clone(), grouped_formula.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut grouped = formats::open(&path).unwrap();
    check_rounding(&grouped);
    formats::save(&mut grouped, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts[&part],
        grouped_formula.as_bytes()
    );
    check_rounding(&formats::open(&saved).unwrap());
    let leaf_start = rounded.find("<xdr:sp>").unwrap();
    let leaf_end = rounded.find("</xdr:sp>").unwrap() + "</xdr:sp>".len();
    let group_start = rounded.find("<xdr:grpSp>").unwrap();
    let group_end = rounded.rfind("</xdr:grpSp>").unwrap() + "</xdr:grpSp>".len();
    let drawing = format!(
        "{}{}{}",
        &rounded[..group_start],
        &rounded[leaf_start..leaf_end],
        &rounded[group_end..]
    );
    let drawing = drawing.replace("*/ 120001 1 3", "*/ w 1 50").replace(
        r#"<a:ext cx="50" cy="50"/>"#,
        r#"<a:ext cx="2540000" cy="1270000"/>"#,
    );
    package.parts.insert(part.clone(), drawing.into_bytes());
    package.write(&path).unwrap();
    let mut standalone = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut standalone.content else {
        unreachable!()
    };
    let shape = &mut sheets[0].shapes[0];
    shape.fill = Some([31, 120, 74, 255]);
    shape.text = vec![Paragraph {
        text: "調整式".into(),
        style: Style::default(),
        page_break_before: false,
        format: ParagraphFormat::default(),
    }];
    shape.anchor = DrawingAnchor::Absolute {
        x: 105.,
        y: 92.5,
        width: 120.,
        height: 50.,
    };
    let check_resized = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        let shape = &sheets[0].shapes[0];
        let (_, surface) =
            layout::shape_surface(&sheets[0], shape, &mut TextEngine::default()).unwrap();
        let inset = 15.24 * (1. - std::f32::consts::FRAC_1_SQRT_2);
        let [left, top, right, bottom] = shape.text_margins;
        assert!(surface.draws.iter().any(|draw| matches!(
            draw,
            Draw::Clip { x, y, w, h }
                if (x - left - inset).abs() < 0.01
                    && (y - top - inset).abs() < 0.01
                    && (w - (120. - left - right - 2. * inset)).abs() < 0.01
                    && (h - (50. - top - bottom - 2. * inset)).abs() < 0.01
        )));
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            Draw::Path { commands, fill: Some([31, 120, 74, 255]), .. }
                if matches!(commands.first(), Some(PathCommand::Move([x, y]))
                    if (x - margins.left - 120.24).abs() < 0.01
                        && (y - margins.top - 92.5).abs() < 0.01)
        )));
    };
    check_resized(&standalone);
    formats::save(&mut standalone, &saved).unwrap();
    let resized_package = Package::read(&saved).unwrap();
    assert!(
        std::str::from_utf8(&resized_package.parts[&part])
            .unwrap()
            .contains("fmla=\"*/ w 1 50\"")
    );
    check_resized(&formats::open(&saved).unwrap());
    for (preset, adjustments, corners) in [
        (
            "snip1Rect",
            r#"<a:gd name="adj" fmla="val 40000"/>"#,
            [[155., 92.5], [115., 92.5], [105., 82.5]],
        ),
        (
            "snip2SameRect",
            r#"<a:gd name="adj1" fmla="val 40000"/><a:gd name="adj2" fmla="val 20000"/>"#,
            [[145., 92.5], [115., 92.5], [105., 82.5]],
        ),
        (
            "snip2DiagRect",
            r#"<a:gd name="adj1" fmla="val 20000"/><a:gd name="adj2" fmla="val 40000"/>"#,
            [[150., 92.5], [115., 92.5], [105., 82.5]],
        ),
        (
            "snipRoundRect",
            r#"<a:gd name="adj1" fmla="val 20000"/><a:gd name="adj2" fmla="val 40000"/>"#,
            [[150., 92.5], [115., 92.5], [105., 82.5]],
        ),
    ] {
        let snipped = std::str::from_utf8(xml).unwrap().replace(
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
            &format!(
                r#"<a:prstGeom prst="{preset}"><a:avLst>{adjustments}</a:avLst></a:prstGeom>"#
            ),
        );
        package
            .parts
            .insert(part.clone(), snipped.as_bytes().to_vec());
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let check = |doc: &Document| {
            let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
            let commands = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Path {
                        commands,
                        fill: Some([68, 102, 170, 255]),
                        ..
                    } => Some(commands),
                    _ => None,
                })
                .unwrap();
            let [
                PathCommand::Move(start),
                PathCommand::Line(top),
                PathCommand::Line(side),
                ..,
            ] = commands.as_slice()
            else {
                panic!("missing clipped corner for {preset}");
            };
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            let margins = sheets[0].print.page_margins();
            for (point, [x, y]) in [start, top, side].into_iter().zip(corners) {
                assert!(
                    (point[0] - margins.left - x).abs() < 0.01,
                    "{preset}: {point:?}"
                );
                assert!(
                    (point[1] - margins.top - y).abs() < 0.01,
                    "{preset}: {point:?}"
                );
            }
            if preset == "snipRoundRect" {
                let [
                    ..,
                    PathCommand::Line(before_arc),
                    PathCommand::Cubic([_, _, _, _, x, y]),
                    PathCommand::Close,
                ] = commands.as_slice()
                else {
                    panic!("missing quarter-ellipse at the rounded corner");
                };
                for (point, [expected_x, expected_y]) in
                    [(*before_arc, [155., 87.5]), ([*x, *y], [150., 92.5])]
                {
                    assert!((point[0] - margins.left - expected_x).abs() < 0.01);
                    assert!((point[1] - margins.top - expected_y).abs() < 0.01);
                }
            }
        };
        check(&doc);
        formats::save(&mut doc, &saved).unwrap();
        assert_eq!(
            Package::read(&saved).unwrap().parts[&part],
            snipped.as_bytes()
        );
        check(&formats::open(&saved).unwrap());
    }
    let arrow = std::str::from_utf8(xml).unwrap().replace(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
        r#"<a:prstGeom prst="rightArrow"><a:avLst><a:gd name="adj1" fmla="val 30000"/><a:gd name="adj2" fmla="val 40000"/></a:avLst></a:prstGeom>"#,
    );
    package
        .parts
        .insert(part.clone(), arrow.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut arrow_doc = formats::open(&path).unwrap();
    let check_arrow = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let commands = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some([68, 102, 170, 255]),
                    ..
                } => Some(commands),
                _ => None,
            })
            .unwrap();
        let [PathCommand::Move(start), PathCommand::Line(neck), ..] = commands.as_slice() else {
            panic!("missing arrow shaft")
        };
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        for (point, [x, y]) in [(start, [155., 83.75]), (neck, [115., 83.75])] {
            assert!((point[0] - margins.left - x).abs() < 0.01);
            assert!((point[1] - margins.top - y).abs() < 0.01);
        }
    };
    check_arrow(&arrow_doc);
    formats::save(&mut arrow_doc, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts[&part],
        arrow.as_bytes()
    );
    check_arrow(&formats::open(&saved).unwrap());
    let arc = std::str::from_utf8(xml).unwrap().replace(
        r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
        r#"<a:prstGeom prst="arc"><a:avLst><a:gd name="adj1" fmla="val cd8"/><a:gd name="adj2" fmla="+- adj1 cd4 0"/></a:avLst></a:prstGeom>"#,
    ).replace("<a:ln><a:noFill/></a:ln>", r#"<a:ln><a:solidFill><a:srgbClr val="112233"/></a:solidFill></a:ln>"#);
    package.parts.insert(part.clone(), arc.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut arc_doc = formats::open(&path).unwrap();
    let check_arc = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let margins = sheets[0].print.page_margins();
        let fill = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: Some([68, 102, 170, 255]),
                    stroke: None,
                } => Some(commands),
                _ => None,
            })
            .unwrap();
        let stroke = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Path {
                    commands,
                    fill: None,
                    stroke: Some(stroke),
                } if stroke.color == [17, 34, 51, 255] => Some(commands),
                _ => None,
            })
            .unwrap();
        let Some(PathCommand::Move(start)) = stroke.first() else {
            panic!("missing arc start")
        };
        let Some(PathCommand::Cubic([_, _, _, _, end_x, end_y])) = stroke.last() else {
            panic!("the stroke must remain open")
        };
        for (point, [x, y]) in [
            (*start, [118.81966, 68.81966]),
            ([*end_x, *end_y], [141.18034, 68.81966]),
        ] {
            assert!((point[0] - margins.left - x).abs() < 0.01);
            assert!((point[1] - margins.top - y).abs() < 0.01);
        }
        assert_eq!(&fill[..stroke.len()], stroke);
        let [PathCommand::Line(center), PathCommand::Close] = &fill[stroke.len()..] else {
            panic!("missing sector closure")
        };
        assert!((center[0] - margins.left - 130.).abs() < 0.01);
        assert!((center[1] - margins.top - 80.).abs() < 0.01);
    };
    check_arc(&arc_doc);
    formats::save(&mut arc_doc, &saved).unwrap();
    assert_eq!(Package::read(&saved).unwrap().parts[&part], arc.as_bytes());
    check_arc(&formats::open(&saved).unwrap());
    for (preset, adjustments, outside) in [
        ("donut", r#"<a:gd name="adj" fmla="val 25000"/>"#, false),
        (
            "blockArc",
            r#"<a:gd name="adj1" fmla="val 0"/><a:gd name="adj2" fmla="val 10800000"/><a:gd name="adj3" fmla="val 25000"/>"#,
            true,
        ),
    ] {
        let band = std::str::from_utf8(xml).unwrap().replace(
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
            &format!(
                r#"<a:prstGeom prst="{preset}"><a:avLst>{adjustments}</a:avLst></a:prstGeom>"#
            ),
        );
        package.parts.insert(part.clone(), band.as_bytes().to_vec());
        package.write(&path).unwrap();
        let mut band_doc = formats::open(&path).unwrap();
        let check_band = |doc: &Document| {
            let mut engine = TextEngine::default();
            let pages = layout::pages(doc, &mut engine).unwrap();
            let (width, _, pixels) = engine.raster(&pages[0], 2.);
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            let margins = sheets[0].print.page_margins();
            let sample = |x: f32, y: f32| {
                let x = ((margins.left + x) * 2.) as usize;
                let y = ((margins.top + y) * 2.) as usize;
                let index = 4 * (y * width as usize + x);
                &pixels[index..index + 4]
            };
            assert_eq!(sample(130., 70.), [68, 102, 170, 255]);
            assert_ne!(sample(130., 80.), [68, 102, 170, 255]);
            assert_eq!(sample(130., 90.) != [68, 102, 170, 255], outside);
        };
        check_band(&band_doc);
        formats::save(&mut band_doc, &saved).unwrap();
        assert_eq!(Package::read(&saved).unwrap().parts[&part], band.as_bytes());
        check_band(&formats::open(&saved).unwrap());
    }
    let layered = std::str::from_utf8(xml)
        .unwrap()
        .replace(
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
            r#"<a:custGeom><a:pathLst>
          <a:path w="100" h="100" stroke="0">
            <a:moveTo><a:pt x="0" y="0"/></a:moveTo>
            <a:lnTo><a:pt x="100" y="0"/></a:lnTo>
            <a:lnTo><a:pt x="100" y="100"/></a:lnTo>
            <a:lnTo><a:pt x="0" y="100"/></a:lnTo><a:close/>
          </a:path>
          <a:path w="100" h="100" fill="none">
            <a:moveTo><a:pt x="0" y="50"/></a:moveTo>
            <a:lnTo><a:pt x="100" y="50"/></a:lnTo>
          </a:path>
        </a:pathLst></a:custGeom>"#,
        )
        .replace(
            "<a:ln><a:noFill/></a:ln>",
            r#"<a:ln><a:solidFill><a:srgbClr val="112233"/></a:solidFill></a:ln>"#,
        );
    package
        .parts
        .insert(part.clone(), layered.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut layered_doc = formats::open(&path).unwrap();
    let check_layers = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let layers = pages[0]
            .draws
            .iter()
            .filter(|draw| matches!(draw, Draw::Path { .. }))
            .collect::<Vec<_>>();
        assert!(matches!(layers.as_slice(), [
            Draw::Path { fill: Some([68, 102, 170, 255]), stroke: None, .. },
            Draw::Path { fill: None, stroke: Some(stroke), commands },
        ] if stroke.color == [17, 34, 51, 255] && matches!(commands.as_slice(), [PathCommand::Move(_), PathCommand::Line(_)])));
    };
    check_layers(&layered_doc);
    formats::save(&mut layered_doc, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts[&part],
        layered.as_bytes()
    );
    check_layers(&formats::open(&saved).unwrap());
    for (mode, expected) in [
        ("lighten", [142, 163, 204, 128]),
        ("lightenLess", [105, 132, 187, 128]),
        ("darken", [40, 61, 102, 128]),
        ("darkenLess", [54, 81, 136, 128]),
    ] {
        let shaded = layered
            .replace(r#"stroke="0""#, &format!(r#"stroke="0" fill="{mode}""#))
            .replace(
                r#"<a:srgbClr val="4466AA"/>"#,
                r#"<a:srgbClr val="4466AA"><a:alpha val="50000"/></a:srgbClr>"#,
            );
        package
            .parts
            .insert(part.clone(), shaded.as_bytes().to_vec());
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let check_shade = |doc: &Document| {
            let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
            assert!(pages[0].draws.iter().any(|draw| matches!(draw,
                Draw::Path { fill: Some(color), stroke: None, .. } if *color == expected
            )));
        };
        check_shade(&doc);
        formats::save(&mut doc, &saved).unwrap();
        assert_eq!(
            Package::read(&saved).unwrap().parts[&part],
            shaded.as_bytes()
        );
        check_shade(&formats::open(&saved).unwrap());
    }
    for rotate in [false, true] {
        let gradient = std::str::from_utf8(xml).unwrap()
            .replace(r#"<a:xfrm flipH="1"><a:off x="127000""#, r#"<a:xfrm flipH="1" rot="5400000"><a:off x="127000""#)
            .replace(r#"<a:solidFill><a:srgbClr val="4466AA"/></a:solidFill>"#, &format!(
                r#"<a:gradFill rotWithShape="{}"><a:gsLst><a:gs pos="0"><a:srgbClr val="4466AA"/></a:gs><a:gs pos="100000"><a:srgbClr val="884422"><a:alpha val="50000"/></a:srgbClr></a:gs></a:gsLst><a:lin ang="0" scaled="1"/></a:gradFill>"#,
                u8::from(rotate),
            ));
        package
            .parts
            .insert(part.clone(), gradient.as_bytes().to_vec());
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let check_gradient = |doc: &Document| {
            let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
            let (axis, stops) = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::GradientFill {
                        geometry: layout::GradientGeometry::Linear(axis),
                        stops,
                        clip_path: Some(_),
                        ..
                    } => Some((axis, stops)),
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                stops,
                &[(0, [68, 102, 170, 255]), (100_000, [136, 68, 34, 128])]
            );
            let [start, end] = *axis;
            let [dx, dy] = [end[0] - start[0], end[1] - start[1]];
            assert!(if rotate {
                dx.abs() < 0.01 && dy.abs() > 10.
            } else {
                dx > 10. && dy.abs() < 0.01
            });
        };
        check_gradient(&doc);
        formats::save(&mut doc, &saved).unwrap();
        assert_eq!(
            Package::read(&saved).unwrap().parts[&part],
            gradient.as_bytes()
        );
        check_gradient(&formats::open(&saved).unwrap());
    }
    for blur in [0, 25_400] {
        let gradient_shadow = std::str::from_utf8(xml).unwrap().replace(
            r#"<a:solidFill><a:srgbClr val="4466AA"/></a:solidFill><a:ln><a:noFill/></a:ln>"#,
            &format!(r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="4466AA"/></a:gs><a:gs pos="100000"><a:srgbClr val="4466AA"><a:alpha val="0"/></a:srgbClr></a:gs></a:gsLst><a:lin ang="0" scaled="0"/></a:gradFill><a:ln><a:noFill/></a:ln><a:effectLst><a:outerShdw dist="127000" dir="0" blurRad="{blur}"><a:srgbClr val="332211"><a:alpha val="50000"/></a:srgbClr></a:outerShdw><a:glow rad="50800"><a:srgbClr val="22AA33"><a:alpha val="50000"/></a:srgbClr></a:glow></a:effectLst>"#),
        );
        package
            .parts
            .insert(part.clone(), gradient_shadow.as_bytes().to_vec());
        package.write(&path).unwrap();
        let mut doc = formats::open(&path).unwrap();
        let check_shadow = |doc: &Document| {
            let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
            let glow = pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Image { image, .. } if image.pixels[..3] == [34, 170, 51] => Some(image),
                    _ => None,
                })
                .expect("gradient glow must render");
            let alpha = |x: u32| glow.pixels[((glow.height / 2 * glow.width + x) * 4 + 3) as usize];
            assert!(alpha(glow.width * 3 / 4) > alpha(glow.width / 4) + 20);
            assert_eq!(alpha(0), 0);
            if blur == 0 {
                let stops = pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::GradientFill {
                            stops,
                            clip_path: Some(_),
                            ..
                        } if stops
                            .first()
                            .is_some_and(|(_, color)| color[..3] == [51, 34, 17]) =>
                        {
                            Some(stops)
                        }
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(stops, &[(0, [51, 34, 17, 128]), (100_000, [51, 34, 17, 0])]);
            } else {
                let image = pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        Draw::Image { image, .. } if image.pixels[..3] == [51, 34, 17] => {
                            Some(image)
                        }
                        _ => None,
                    })
                    .unwrap();
                let max_alpha = image
                    .pixels
                    .chunks_exact(4)
                    .map(|pixel| pixel[3])
                    .max()
                    .unwrap();
                assert!((64..=128).contains(&max_alpha));
                assert!(image.pixels.chunks_exact(4).any(|pixel| pixel[3] == 0));
            }
        };
        check_shadow(&doc);
        formats::save(&mut doc, &saved).unwrap();
        assert_eq!(
            Package::read(&saved).unwrap().parts[&part],
            gradient_shadow.as_bytes()
        );
        check_shadow(&formats::open(&saved).unwrap());
    }
    let softened = std::str::from_utf8(xml).unwrap().replace(
        r#"<a:solidFill><a:srgbClr val="4466AA"/></a:solidFill><a:ln><a:noFill/></a:ln>"#,
        r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="4466AA"><a:alpha val="50000"/></a:srgbClr></a:gs><a:gs pos="100000"><a:srgbClr val="884422"><a:alpha val="50000"/></a:srgbClr></a:gs></a:gsLst><a:lin ang="0"/></a:gradFill><a:ln><a:noFill/></a:ln><a:effectLst><a:softEdge rad="76200"/></a:effectLst>"#,
    );
    package
        .parts
        .insert(part.clone(), softened.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let check_soft_edge = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let image = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Image { image, .. } => Some(image),
                _ => None,
            })
            .expect("soft edge must rasterize the gradient");
        let sample = |x: u32| {
            let index = ((image.height / 2 * image.width + x) * 4) as usize;
            &image.pixels[index..index + 4]
        };
        assert_eq!(sample(image.width / 2)[3], 128);
        assert!((1..128).contains(&sample(14)[3]));
        assert_eq!(sample(0)[3], 0);
        assert_ne!(
            sample(image.width / 4)[..3],
            sample(image.width * 3 / 4)[..3]
        );
    };
    check_soft_edge(&doc);
    formats::save(&mut doc, &saved).unwrap();
    assert_eq!(
        Package::read(&saved).unwrap().parts[&part],
        softened.as_bytes()
    );
    check_soft_edge(&formats::open(&saved).unwrap());
    let rotated = std::str::from_utf8(xml)
        .unwrap()
        .replace(r#"flipV=" true ""#, r#"rot="10800000" flipH="1""#);
    package.parts.insert(part.clone(), rotated.into_bytes());
    package.write(&path).unwrap();
    check(&formats::open(&path).unwrap(), 0.);
    for rotation in [30_u32, 90] {
        let rotated = std::str::from_utf8(xml).unwrap().replace(
            r#"<a:xfrm flipH="1"><a:off x="127000""#,
            &format!(
                r#"<a:xfrm flipH="1" rot="{}"><a:off x="127000""#,
                rotation * 60_000
            ),
        );
        package.parts.insert(part.clone(), rotated.into_bytes());
        package.write(&path).unwrap();
        check(&formats::open(&path).unwrap(), rotation as f32);
    }
    let sheared = std::str::from_utf8(xml).unwrap().replace(
        r#"<a:xfrm><a:off x="25" y="35"/>"#,
        r#"<a:xfrm rot="2700000"><a:off x="25" y="35"/>"#,
    );
    package
        .parts
        .insert(part.clone(), sheared.as_bytes().to_vec());
    package.write(&path).unwrap();
    let sheared_doc = formats::open(&path).unwrap();
    let pages = layout::pages(&sheared_doc, &mut TextEngine::default()).unwrap();
    let point = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            Draw::Path {
                commands,
                fill: Some([68, 102, 170, 255]),
                ..
            } => match commands.first() {
                Some(PathCommand::Move(point)) => Some(*point),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    let Content::Sheets(sheets) = &sheared_doc.content else {
        unreachable!()
    };
    let margins = sheets[0].print.page_margins();
    assert!((point[0] - margins.left - 130.).abs() < 0.01);
    assert!((point[1] - margins.top - (80. + 25. / 2_f32.sqrt())).abs() < 0.01);

    let text = sheared
        .replace(
            r#"<a:ln><a:noFill/></a:ln>"#,
            r#"<a:ln w="25400"><a:solidFill><a:srgbClr val="7A2911"/></a:solidFill><a:prstDash val="dash"/></a:ln>"#,
        )
        .replace("</xdr:spPr>", r#"</xdr:spPr><xdr:txBody><a:bodyPr lIns="0" rIns="0" tIns="0" bIns="0"/><a:lstStyle/><a:p><a:r><a:rPr sz="800"/><a:t>図形A🌸</a:t></a:r></a:p></xdr:txBody>"#);
    package.parts.insert(part.clone(), text.into_bytes());
    package.write(&path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    let rendered: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) if glyph.affine.is_some() => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(rendered.contains("図形A🌸"), "{rendered:?}");
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw,
        Draw::Path {
            fill: Some([122, 41, 17, 255]),
            stroke: None,
            ..
        }
    )));
    assert!(
        !pages[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. } | Draw::AffineImage { .. }))
    );
    let pdf = t.0.join("sheared-shape.pdf");
    wxele::pdf::export(&pages, &mut engine, &pdf).unwrap();
    let pdf = std::fs::read(pdf).unwrap();
    for token in [
        "/Subtype /Type0",
        "/Subtype /Type3",
        "<56F3>",
        "<5F62>",
        "<D83CDF38>",
    ] {
        assert!(
            pdf.windows(token.len())
                .any(|bytes| bytes == token.as_bytes()),
            "{token}"
        );
    }
    let picture = r#"<xdr:pic xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><xdr:nvPicPr><xdr:cNvPr id="4" name="crop"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rIdPicture"/><a:srcRect l="50000"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="25" y="35"/><a:ext cx="50" cy="50"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>"#;
    let mixed = std::str::from_utf8(xml)
        .unwrap()
        .replace("<xdr:sp>", &format!("{picture}<xdr:sp>"));
    let (folder, filename) = part.rsplit_once('/').unwrap();
    package.parts.insert(format!("{folder}/_rels/{filename}.rels"), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdPicture" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/group.png"/></Relationships>"#.to_vec());
    let mut png = std::io::Cursor::new(Vec::new());
    let image = image::RgbaImage::from_fn(4, 2, |x, _| {
        if x < 2 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 255, 255])
        }
    });
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    package
        .parts
        .insert("xl/media/group.png".into(), png.into_inner());
    formats::add_type(&mut package, "xl/media/group.png", "image/png").unwrap();
    package
        .parts
        .insert(part.clone(), mixed.as_bytes().to_vec());
    package.write(&path).unwrap();
    let mut mixed_doc = formats::open(&path).unwrap();
    let check_picture = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let draws = &pages[0].draws;
        let position = draws
            .iter()
            .position(|draw| {
                matches!(draw, Draw::Image { image, w, h, .. }
            if (*w - 50.).abs() < 0.01 && (*h - 25.).abs() < 0.01
                && image.pixels.chunks_exact(4).all(|pixel| pixel == [0, 0, 255, 255]))
            })
            .unwrap();
        assert!(draws[position + 1..].iter().any(|draw| matches!(
            draw,
            Draw::Path {
                fill: Some([68, 102, 170, 255]),
                ..
            }
        )));
    };
    check_picture(&mixed_doc);
    formats::save(&mut mixed_doc, &saved).unwrap();
    check_picture(&formats::open(&saved).unwrap());
    assert_eq!(
        Package::read(&saved).unwrap().parts[&part],
        mixed.as_bytes()
    );
}

#[test]
fn xlsx_shape_shadow_extends_print_bounds_and_survives_save() {
    let t = Temp::new();
    let path = t.0.join("shadow.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let shape = Shape::new(
        "影",
        "rect",
        DrawingAnchor::Absolute {
            x: 25.,
            y: 25.,
            width: 80.,
            height: 40.,
        },
        1,
    );
    sheets[0].shapes.push(shape);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = package
        .parts
        .keys()
        .find(|path| path.starts_with("xl/drawings/") && path.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut drawing = package.get(&part).unwrap();
    let props = drawing
        .elements_mut()
        .find_map(|anchor| anchor.child_mut("sp"))
        .unwrap()
        .child_mut("spPr")
        .unwrap();
    let mut effect = Element::new("a:effectLst");
    let mut shadow = Element::new("a:outerShdw")
        .with("dist", "127000")
        .with("dir", "0")
        .with("blurRad", "38100")
        .with("rotWithShape", "0");
    let mut color = Element::new("a:srgbClr").with("val", "AA3300");
    color.push(Element::new("a:alpha").with("val", "50000"));
    shadow.push(color);
    effect.push(shadow);
    effect.push(Element::new("a:softEdge").with("rad", "76200"));
    props.push(effect);
    let shape = drawing
        .elements_mut()
        .find_map(|anchor| anchor.child_mut("sp"))
        .unwrap();
    let mut style = Element::new("xdr:style");
    let mut reference = Element::new("a:effectRef").with("idx", "1");
    let mut color = Element::new("a:schemeClr").with("val", "accent1");
    color.push(Element::new("a:alpha").with("val", "50000"));
    reference.push(color);
    style.push(reference);
    shape.push(style);
    package.parts.insert("xl/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme><a:accent1><a:srgbClr val="335577"/></a:accent1></a:clrScheme><a:fmtScheme><a:effectStyleLst><a:effectStyle><a:effectLst><a:glow rad="25400"><a:schemeClr val="phClr"><a:alphaMod val="75000"/></a:schemeClr></a:glow><a:outerShdw dist="76200" sx="150000" sy="50000" kx="600000" algn="tl"><a:schemeClr val="phClr"><a:alphaMod val="50000"/></a:schemeClr></a:outerShdw></a:effectLst></a:effectStyle></a:effectStyleLst></a:fmtScheme></a:themeElements></a:theme>"#.to_vec());
    package.put(&part, &drawing);
    package.write(&path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let check = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let shape = &sheets[0].shapes[0];
        let shadow = shape.shadow.as_ref().unwrap();
        assert_eq!(shadow.color, [170, 51, 0, 128]);
        assert_eq!(shadow.offset, [10., 0.]);
        let mut engine = TextEngine::default();
        let (bounds, surface) = layout::shape_surface(&sheets[0], shape, &mut engine).unwrap();
        assert!(bounds[2] > 90.);
        let Draw::Image { image, .. } = &surface.draws[0] else {
            panic!("影の画像がありません")
        };
        assert!(image.pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 128));
        assert_eq!(shape.soft_edge, 6.);
        let Draw::Image { image, .. } = &surface.draws[1] else {
            panic!("ぼかした輪郭の画像がありません")
        };
        let alpha = |x: u32, y: u32| image.pixels[((y * image.width + x) * 4 + 3) as usize];
        assert_eq!(alpha(image.width / 2, image.height / 2), 255);
        assert_eq!(alpha(0, image.height / 2), 0);
        assert!(image.pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        assert!(
            surface
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(_)))
        );
        let pages = layout::pages(doc, &mut engine).unwrap();
        assert!(
            pages[0]
                .draws
                .iter()
                .any(|draw| matches!(draw, Draw::Image { .. }))
        );
    };
    check(&reopened);
    let saved = t.0.join("saved.xlsx");
    formats::save(&mut reopened, &saved).unwrap();
    check(&formats::open(&saved).unwrap());

    let inherited_path = t.0.join("inherited.xlsx");
    let mut inherited_drawing = drawing.clone();
    let props = inherited_drawing
        .elements_mut()
        .find_map(|anchor| anchor.child_mut("sp"))
        .unwrap()
        .child_mut("spPr")
        .unwrap();
    props.remove("effectLst");
    package.put(&part, &inherited_drawing);
    package.write(&inherited_path).unwrap();
    let mut inherited = formats::open(&inherited_path).unwrap();
    let check_theme = |doc: &Document| {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let shadow = sheets[0].shapes[0].shadow.as_ref().unwrap();
        assert_eq!(shadow.offset, [6., 0.]);
        assert_eq!(shadow.color, [51, 85, 119, 64]);
        assert_eq!(shadow.scale, [1.5, 0.5]);
        assert_eq!(shadow.alignment, [0., 0.]);
        let mut engine = TextEngine::default();
        let bounds = layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut engine)
            .unwrap()
            .0;
        assert!(bounds[2] > 125.);
        for rotation in [0., 90.] {
            let mut shape = sheets[0].shapes[0].clone();
            shape.rotation = rotation;
            let (_, surface) = layout::shape_surface(&sheets[0], &shape, &mut engine).unwrap();
            let Draw::Path { commands, .. } = &surface.draws[0] else {
                panic!("影のパスがありません")
            };
            let points = commands
                .iter()
                .filter_map(|command| match command {
                    PathCommand::Move(point) | PathCommand::Line(point) => Some(*point),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let (parallel, transverse) = if rotation == 0. { (0, 1) } else { (1, 0) };
            assert!(((points[1][parallel] - points[0][parallel]).abs() - 120.).abs() < 0.01);
            assert!(((points[2][transverse] - points[1][transverse]).abs() - 20.).abs() < 0.01);
            assert!(
                ((points[2][parallel] - points[1][parallel]).abs()
                    - 40. * 10_f32.to_radians().tan())
                .abs()
                    < 0.01
            );
        }

        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw,
            Draw::Path {
                fill: Some([51, 85, 119, 64]),
                ..
            }
        )));
    };
    check_theme(&inherited);
    let inherited_saved = t.0.join("inherited-saved.xlsx");
    formats::save(&mut inherited, &inherited_saved).unwrap();
    check_theme(&formats::open(&inherited_saved).unwrap());

    let mut without_glow = inherited.clone();
    let Content::Sheets(sheets) = &mut without_glow.content else {
        unreachable!()
    };
    sheets[0].shapes[0].glow = None;
    let glow_removed_path = t.0.join("glow-removed.xlsx");
    formats::save(&mut without_glow, &glow_removed_path).unwrap();
    let reopened = formats::open(&glow_removed_path).unwrap();
    check_theme(&reopened);
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert!(sheets[0].shapes[0].glow.is_none());

    let Content::Sheets(sheets) = &mut inherited.content else {
        unreachable!()
    };
    sheets[0].shapes[0].shadow = None;
    formats::save(&mut inherited, &inherited_saved).unwrap();
    let disabled = formats::open(&inherited_saved).unwrap();
    let Content::Sheets(sheets) = &disabled.content else {
        unreachable!()
    };
    assert!(sheets[0].shapes[0].shadow.is_none());
    let glow = sheets[0].shapes[0].glow.as_ref().unwrap();
    assert_eq!(glow.radius, 2.);
    assert_eq!(glow.color, [51, 85, 119, 96]);
    let mut engine = TextEngine::default();
    let (bounds, surface) =
        layout::shape_surface(&sheets[0], &sheets[0].shapes[0], &mut engine).unwrap();
    assert!(bounds[0] < 22.);
    let Draw::Image { image, .. } = &surface.draws[0] else {
        panic!("光彩の画像がありません")
    };
    assert!(
        image
            .pixels
            .chunks_exact(4)
            .any(|p| p[..3] == [51, 85, 119] && p[3] > 0 && p[3] < 96)
    );
    assert!(
        layout::pages(&disabled, &mut engine).unwrap()[0]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Image { .. }))
    );

    let saved = Package::read(&inherited_saved).unwrap();
    let draw = saved.get(&part).unwrap();
    let effects = draw
        .elements()
        .find_map(|anchor| anchor.child("sp"))
        .unwrap()
        .child("spPr")
        .unwrap()
        .child("effectLst")
        .unwrap();
    assert!(effects.child("outerShdw").is_none());
    let glow = effects.child("glow").unwrap();
    assert_eq!(glow.attr("rad"), Some("25400"));
    let color = glow.child("schemeClr").unwrap();
    assert_eq!(color.attr("val"), Some("accent1"));
    assert_eq!(color.child("alpha").unwrap().attr("val"), Some("50000"));
    assert_eq!(color.child("alphaMod").unwrap().attr("val"), Some("75000"));
    assert_eq!(
        saved.parts["xl/theme/theme1.xml"],
        package.parts["xl/theme/theme1.xml"]
    );
}

#[test]
fn xls_note_text_prints_at_end_with_its_cell_and_author() {
    let t = Temp::new();
    let path = t.0.join("notes.xls");
    let mut object = vec![0; 22];
    for (index, value) in [0x15u16, 0x12, 0x19, 7, 0x10].into_iter().enumerate() {
        object[index * 2..index * 2 + 2].copy_from_slice(&value.to_le_bytes());
    }
    object.extend([0; 4]); // FtEnd
    let mut txo = vec![0; 18];
    let body = "日本語 🦀 _x0041_";
    let count = (4 + body.encode_utf16().count()) as u16;
    txo[10..12].copy_from_slice(&count.to_le_bytes());
    txo[12..14].copy_from_slice(&24_u16.to_le_bytes());
    let mut run = [0; 8];
    let formatted_start = "Note日本語 🦀 ".encode_utf16().count() as u16;
    run[..2].copy_from_slice(&formatted_start.to_le_bytes());
    let mut end_run = [0; 8];
    end_run[..2].copy_from_slice(&count.to_le_bytes());
    let mut wide = vec![1];
    wide.extend(body.encode_utf16().flat_map(u16::to_le_bytes));
    let mut metadata = vec![0, 0, 0, 0, 2, 0, 7, 0, 2, 0, 1];
    metadata.extend("作者".encode_utf16().flat_map(u16::to_le_bytes));
    metadata.push(0);
    let officeart = |version: u16, kind: u16, payload: &[u8]| {
        let mut record = Vec::new();
        record.extend(version.to_le_bytes());
        record.extend(kind.to_le_bytes());
        record.extend((payload.len() as u32).to_le_bytes());
        record.extend(payload);
        record
    };
    let anchor = [0_u16, 1, 512, 1, 128, 4, 256, 6, 64]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let mut properties = Vec::new();
    for (property, value) in [
        (0x181_u16, 0x00ccaa88_u32),
        (0x1c0, 0x0100000a),
        (0x1cb, 25_400),
    ] {
        properties.extend(property.to_le_bytes());
        properties.extend(value.to_le_bytes());
    }
    let mut shape = officeart(0x0033, 0xf00b, &properties);
    shape.extend(officeart(0, 0xf010, &anchor));
    shape.extend(officeart(0, 0xf011, &[]));
    let textbox = officeart(0, 0xf00d, &[]);
    shape.extend(&textbox);
    let mut drawing = officeart(0x000f, 0xf002, &officeart(0x000f, 0xf004, &shape));
    drawing.truncate(drawing.len() - textbox.len());
    let continuation = drawing.split_off(19);
    xls_with_print_records(
        &path,
        &[
            (0xa1, biff_setup(32 | 512)),
            (0x00ec, drawing),
            (0x003c, continuation),
            (0x005d, object),
            (0x00ec, textbox),
            (0x01b6, txo),
            (0x003c, b"\0Note".to_vec()),
            (0x003c, wide),
            (0x003c, vec![0; 8]),
            (0x003c, [run, end_run].concat()),
            (0x001c, metadata),
        ],
    );
    // Update FONT 0 without changing BIFF record offsets.
    {
        use std::io::{Read, Seek, SeekFrom, Write};
        let mut file = cfb::open_rw(&path).unwrap();
        let mut stream = file.open_stream("/Workbook").unwrap();
        let mut workbook = Vec::new();
        stream.read_to_end(&mut workbook).unwrap();
        let mut pos = 0;
        loop {
            let id = u16::from_le_bytes(workbook[pos..pos + 2].try_into().unwrap());
            let size = usize::from(u16::from_le_bytes(
                workbook[pos + 2..pos + 4].try_into().unwrap(),
            ));
            assert_ne!(id, 0x000a);
            if id == 0x0031 {
                stream.seek(SeekFrom::Start((pos + 4) as u64)).unwrap();
                for word in [280_u16, 2, 10, 700] {
                    stream.write_all(&word.to_le_bytes()).unwrap();
                }
                break;
            }
            pos += 4 + size;
        }
    }
    let mut doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    let text = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    let expected = format!("A1作者Note{body}");
    assert_eq!(text(&pages[1]), expected);
    let formatted = |page: &layout::Page| {
        page.draws.iter().any(|draw| {
            matches!(draw,
        Draw::Glyph(glyph) if glyph.unicode == "N" && glyph.color == [255, 0, 0]
            && (glyph.size - 14.).abs() < 0.01 && glyph.weight == cosmic_text::Weight::BOLD)
        })
    };
    assert!(formatted(&pages[1]));
    let saved = t.0.join("saved.xls");
    formats::save(&mut doc, &saved).unwrap();
    let roundtrip = formats::open(&saved).unwrap();
    let reprinted = layout::pages(&roundtrip, &mut TextEngine::default()).unwrap();
    assert_eq!(reprinted.len(), 2);
    assert_eq!(text(&reprinted[1]), expected);
    assert!(formatted(&reprinted[1]));
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    let note_width = sheet.column_x(5) + sheet.column_width(5) / 4.
        - sheet.column_x(2)
        - sheet.column_width(2) / 2.;
    let note_height =
        sheet.row_y(7) + sheet.row_height(7) / 4. - sheet.row_y(2) - sheet.row_height(2) / 2.;
    sheet.print.print_notes = PrintNotes::AsDisplayed;
    let preview = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(preview.len(), 1);
    assert!(text(&preview[0]).contains("作者Note日本語 🦀"));
    assert!(preview[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { w, h, color: [136, 170, 204], .. }
            if (*w - note_width * 0.73).abs() < 0.01 && (*h - note_height * 0.73).abs() < 0.01)));
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AtEnd;

    assert_eq!(
        preview[0]
            .draws
            .iter()
            .filter(|draw| matches!(draw,
                Draw::Line { width, color: [255, 0, 0], .. } if (*width - 1.46).abs() < 0.01
            ))
            .count(),
        4
    );

    let mut roundtrip = roundtrip;
    let Content::Sheets(sheets) = &mut roundtrip.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let reprinted = layout::pages(&roundtrip, &mut TextEngine::default()).unwrap();
    assert_eq!(reprinted.len(), 1);
    assert!(text(&reprinted[0]).contains("作者Note日本語 🦀"));
    assert!(reprinted[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { w, h, color: [136, 170, 204], .. }
            if (*w - note_width * 0.73).abs() < 0.06 && (*h - note_height * 0.73).abs() < 0.06)));
    let converted = t.0.join("converted.xlsx");
    formats::save(&mut doc, &converted).unwrap();
    let mut reopened = formats::open(&converted).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(text(&pages[1]), expected);
    assert!(formatted(&pages[1]));
    let package = Package::read(&converted).unwrap();
    let drawing = package.get("xl/drawings/wxele-notes1.vml").unwrap();
    let shape = drawing.child("shape").unwrap();
    assert_eq!(shape.attr("fillcolor"), Some("#88aacc"));
    assert_eq!(shape.attr("strokecolor"), Some("#ff0000"));
    assert_eq!(shape.attr("strokeweight"), Some("2pt"));
    let comments = package.get("xl/wxele-comments1.xml").unwrap();
    assert_eq!(comments.child("authors").unwrap().text(), "作者");
    let note = comments
        .child("commentList")
        .unwrap()
        .child("comment")
        .unwrap();
    assert_eq!(note.attr("ref"), Some("A1"));
    assert_eq!(note.attr("authorId"), Some("0"));
    assert!(note.text().contains("_x005F_x0041_"));
    let runs = note.child("text").unwrap().elements().collect::<Vec<_>>();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].child("t").unwrap().text(), "_x005F_x0041_");
    assert!(runs[1].child("rPr").unwrap().child("i").is_some());

    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let shown = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(shown.len(), 1);
    assert!(text(&shown[0]).contains("作者Note日本語 🦀"));

    for (range, repeat_rows, repeat_columns) in [("2:6", "1:1", ""), ("B:E", "", "A:A")] {
        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].print.range = range.into();
        sheets[0].print.repeat_rows.clear();
        sheets[0].print.repeat_columns.clear();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        assert!(pages.iter().all(|page| !text(page).contains("作者Note")));

        let Content::Sheets(sheets) = &mut reopened.content else {
            panic!()
        };
        sheets[0].print.repeat_rows = repeat_rows.into();
        sheets[0].print.repeat_columns = repeat_columns.into();
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        assert!(
            pages
                .iter()
                .any(|page| text(page).contains("作者Note日本語 🦀"))
        );
    }
}

#[test]
fn xlsx_prints_threaded_comments_and_replies_at_end() {
    let temp = Temp::new();
    let path = temp.0.join("threads.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.print_notes = PrintNotes::AtEnd;
    sheets[0].ensure_cell(1, 1).input = "DATA".into();
    let mut copied = Sheet::new("コピー先");
    copied.print.print_notes = PrintNotes::AtEnd;
    copied.ensure_cell(2, 2).input = "COPIED".into();
    sheets.push(copied);
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let (folder, name) = sheets[0]
        .source_part
        .as_deref()
        .unwrap()
        .rsplit_once('/')
        .unwrap();
    let mut package = Package::read(&path).unwrap();
    let (copied_folder, copied_name) = sheets[1]
        .source_part
        .as_deref()
        .unwrap()
        .rsplit_once('/')
        .unwrap();
    package.parts.insert(format!("{copied_folder}/_rels/{copied_name}.rels"), br#"
        <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
          <Relationship Id="notes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../copied-comments.xml"/>
        </Relationships>"#.to_vec());
    package.parts.insert("xl/copied-comments.xml".into(), br#"
        <comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
          <authors><author>tc={00000000-0000-0000-0000-000000000003}</author><author>tc={00000000-0000-0000-0000-000000000006}</author></authors>
          <commentList><comment ref="B2" authorId="0"><text><t>PLACEHOLDER</t></text></comment><comment ref="C3" authorId="1"><text><t>MOVED PLACEHOLDER</t></text></comment></commentList>
        </comments>"#.to_vec());
    formats::add_type(
        &mut package,
        "xl/copied-comments.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
    )
    .unwrap();
    package.parts.insert(format!("{folder}/_rels/{name}.rels"), br#"
        <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
          <Relationship Id="threads" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/custom.xml"/>
          <Relationship Id="notes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>
          <Relationship Id="drawNotes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/thread-note-boxes.vml"/>
        </Relationships>"#.to_vec());
    let sheet_part = format!("{folder}/{name}");
    let mut worksheet = package.get(&sheet_part).unwrap();
    worksheet.push(
        worksheet
            .new_child("legacyDrawing")
            .with("r:id", "drawNotes"),
    );
    package.put(&sheet_part, &worksheet);
    let book_rels = "xl/_rels/workbook.xml.rels";
    let mut rels = package.get(book_rels).unwrap();
    rels.push(
        rels.new_child("Relationship")
            .with("Id", "people")
            .with(
                "Type",
                "http://schemas.microsoft.com/office/2017/10/relationships/person",
            )
            .with("Target", "persons/custom.xml"),
    );
    package.put(book_rels, &rels);
    for (part, content_type, xml) in [
        (
            "xl/persons/custom.xml",
            "application/vnd.ms-excel.person+xml",
            r#"
         <personList xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">
           <person id="{00000000-0000-0000-0000-000000000001}" displayName="山田"/>
           <person id="{00000000-0000-0000-0000-000000000002}" displayName="Nguyễn"/>
         </personList>"#,
        ),
        (
            "xl/threadedComments/custom.xml",
            "application/vnd.ms-excel.threadedcomments+xml",
            r#"
         <ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">
           <threadedComment id="{00000000-0000-0000-0000-000000000008}" parentId="{00000000-0000-0000-0000-000000000004}" personId="{00000000-0000-0000-0000-000000000001}"><text>再確認</text></threadedComment>
           <threadedComment id="{00000000-0000-0000-0000-000000000004}" parentId="{00000000-0000-0000-0000-000000000003}" personId="{00000000-0000-0000-0000-000000000002}"><text>了解 🦀</text></threadedComment>
           <threadedComment ref="C1" id="{00000000-0000-0000-0000-000000000003}" personId="{00000000-0000-0000-0000-000000000001}"><text>確認事項</text></threadedComment>
           <threadedComment ref="B1" id="{00000000-0000-0000-0000-000000000005}" personId="{00000000-0000-0000-0000-000000000002}"><text>OUTSIDE</text></threadedComment>
           <threadedComment ref="B1" id="{00000000-0000-0000-0000-000000000009}" parentId="{00000000-0000-0000-0000-000000000005}" personId="{00000000-0000-0000-0000-000000000001}"><text>追記</text></threadedComment>
           <threadedComment ref="C1" id="{00000000-0000-0000-0000-000000000006}" personId="{00000000-0000-0000-0000-000000000001}"><text>移動済み</text></threadedComment>
           <threadedComment parentId="{00000000-0000-0000-0000-000000000006}" id="{00000000-0000-0000-0000-000000000007}" personId="{00000000-0000-0000-0000-000000000002}"><text>承認</text></threadedComment>
         </ThreadedComments>"#,
        ),
        (
            "xl/comments1.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
            r#"
         <comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
           <authors><author>tc={00000000-0000-0000-0000-000000000003}</author><author>作者</author></authors>
           <commentList>
             <comment ref="A1" authorId="0"><text><t>PLACEHOLDER</t></text></comment>
             <comment ref="A2" authorId="0"><text><t>COPIED PLACEHOLDER</t></text></comment>
             <comment ref="D1" authorId="1"><text><t>従来のメモ</t></text></comment>
           </commentList>
         </comments>"#,
        ),
        (
            "xl/drawings/thread-note-boxes.vml",
            "application/vnd.openxmlformats-officedocument.vmlDrawing",
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:x="urn:schemas-microsoft-com:office:excel">
              <v:shape><x:ClientData ObjectType="Note"><x:Anchor>0, 0, 1, 0, 3, 0, 4, 0</x:Anchor><x:Row>0</x:Row><x:Column>0</x:Column><x:Visible/></x:ClientData></v:shape>
              <v:shape><x:ClientData ObjectType="Note"><x:Anchor>3, 0, 1, 0, 6, 0, 4, 0</x:Anchor><x:Row>0</x:Row><x:Column>3</x:Column><x:Visible/></x:ClientData></v:shape>
            </xml>"#,
        ),
    ] {
        package.parts.insert(part.into(), xml.as_bytes().to_vec());
        formats::add_type(&mut package, part, content_type).unwrap();
    }
    package.write(&path).unwrap();
    let mut opened = formats::open(&path).unwrap();
    let saved = temp.0.join("saved-threads.xlsx");
    formats::save(&mut opened, &saved).unwrap();
    let text = |scope| {
        let document = formats::open(&saved).unwrap();
        let pages = layout::pages_for(&document, &mut TextEngine::default(), scope).unwrap();
        assert_eq!(pages.len(), 2);
        pages[1]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    assert_eq!(
        text(layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 1)
        }),
        "A1山田確認事項Nguyễn了解 🦀山田再確認"
    );
    assert_eq!(
        text(layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 4)
        }),
        "A1山田確認事項Nguyễn了解 🦀山田再確認B1NguyễnOUTSIDE山田追記D1作者従来のメモ"
    );
    assert_eq!(
        text(layout::PrintScope::Selection {
            sheet: 0,
            area: (2, 1, 2, 1)
        }),
        "A2山田確認事項Nguyễn了解 🦀山田再確認"
    );
    assert_eq!(
        text(layout::PrintScope::Sheet(1)),
        "B2山田確認事項Nguyễn了解 🦀山田再確認C3山田移動済みNguyễn承認"
    );
    {
        let mut edited = formats::open(&saved).unwrap();
        wxele::sheet_clipboard::move_range(&mut edited, 0, (1, 1, 1, 1), (1, 2)).unwrap();
        let output = temp.0.join("cut-threads.xlsx");
        formats::save(&mut edited, &output).unwrap();
        let reopened = formats::open(&output).unwrap();
        let pages = layout::pages_for(
            &reopened,
            &mut TextEngine::default(),
            layout::PrintScope::Selection {
                sheet: 0,
                area: (1, 1, 1, 2),
            },
        )
        .unwrap();
        assert_eq!(pages.len(), 2);
        let text: String = pages[1]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "B1山田確認事項Nguyễn了解 🦀山田再確認");
    }
    {
        use wxele::sheet_clipboard::sorting::{Options, apply};
        let mut sorted = formats::open(&saved).unwrap();
        let Content::Sheets(sheets) = &mut sorted.content else {
            unreachable!()
        };
        sheets[0].ensure_cell(1, 5).input = "2".into();
        sheets[0].ensure_cell(2, 5).input = "1".into();
        assert!(
            apply(
                &mut sorted,
                0,
                (1, 1, 2, 5),
                Options {
                    column: 5,
                    ascending: true,
                    header: false,
                }
            )
            .unwrap()
        );
        let output = temp.0.join("sorted-threads.xlsx");
        formats::save(&mut sorted, &output).unwrap();
        let reopened = formats::open(&output).unwrap();
        let pages = layout::pages_for(
            &reopened,
            &mut TextEngine::default(),
            layout::PrintScope::Selection {
                sheet: 0,
                area: (2, 2, 2, 4),
            },
        )
        .unwrap();
        assert_eq!(pages.len(), 2);
        let text: String = pages[1]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "B2NguyễnOUTSIDE山田追記D2作者従来のメモ");
    }
    {
        let mut edited = formats::open(&saved).unwrap();
        wxele::sheet_delete::apply(&mut edited, 0).unwrap();
        let remaining = temp.0.join("remaining-threads.xlsx");
        formats::save(&mut edited, &remaining).unwrap();
        let reopened = formats::open(&remaining).unwrap();
        let pages = layout::pages_for(
            &reopened,
            &mut TextEngine::default(),
            layout::PrintScope::Sheet(0),
        )
        .unwrap();
        assert_eq!(pages.len(), 2);
        let text: String = pages[1]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            text,
            "B2山田確認事項Nguyễn了解 🦀山田再確認C3山田移動済みNguyễn承認"
        );
    }
    for delete_sheet in [false, true] {
        use wxele::sheet_edit::{Action, Axis, apply};
        let mut edited = formats::open(&saved).unwrap();
        if delete_sheet {
            wxele::sheet_delete::apply(&mut edited, 1).unwrap();
        } else {
            apply(&mut edited, 1, Axis::Row, Action::Delete, 2, 2).unwrap();
        }
        let removed = temp
            .0
            .join(format!("removed-moved-thread-{delete_sheet}.xlsx"));
        formats::save(&mut edited, &removed).unwrap();
        let root = Package::read(&removed)
            .unwrap()
            .get("xl/threadedComments/custom.xml")
            .unwrap();
        let ids: Vec<_> = root.elements().filter_map(|node| node.attr("id")).collect();
        assert!(ids.iter().any(|id| id.ends_with("0003}")));
        assert!(ids.iter().any(|id| id.ends_with("0008}")));
        assert!(
            !ids.iter()
                .any(|id| id.ends_with("0006}") || id.ends_with("0007}"))
        );
        let reopened = formats::open(&removed).unwrap();
        let pages = layout::pages_for(
            &reopened,
            &mut TextEngine::default(),
            layout::PrintScope::Selection {
                sheet: 0,
                area: (1, 3, 1, 3),
            },
        )
        .unwrap();
        assert_eq!(pages.len(), 1, "the moved thread must not return to C1");
    }
    {
        use wxele::sheet_edit::{Action, Axis, apply};
        let mut edited = formats::open(&saved).unwrap();
        apply(&mut edited, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
        apply(&mut edited, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
        let shifted = temp.0.join("shifted-threads.xlsx");
        formats::save(&mut edited, &shifted).unwrap();
        let mut edited = formats::open(&shifted).unwrap();
        let pages = layout::pages_for(
            &edited,
            &mut TextEngine::default(),
            layout::PrintScope::Selection {
                sheet: 0,
                area: (2, 3, 2, 3),
            },
        )
        .unwrap();
        let text: String = pages
            .last()
            .unwrap()
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "C2NguyễnOUTSIDE山田追記");
        apply(&mut edited, 0, Axis::Column, Action::Delete, 3, 1).unwrap();
        formats::save(&mut edited, &shifted).unwrap();
        let parts = Package::read(&shifted).unwrap();
        let threads = parts.get("xl/threadedComments/custom.xml").unwrap();
        assert!(!threads.elements().any(|node| {
            node.attr("id")
                .is_some_and(|id| id.ends_with("0005}") || id.ends_with("0009}"))
        }));
    }
    let mut displayed = formats::open(&saved).unwrap();
    let Content::Sheets(sheets) = &mut displayed.content else {
        unreachable!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    sheets[0].print.range = "A1:G6".into();
    let pages = layout::pages_for(
        &displayed,
        &mut TextEngine::default(),
        layout::PrintScope::Sheet(0),
    )
    .unwrap();
    assert_eq!(pages.len(), 1);
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("作者従来のメモ"), "{text}");
    assert!(
        !text.contains("PLACEHOLDER") && !text.contains("確認事項"),
        "{text}"
    );
}

#[test]
fn xlsx_end_notes_print_after_the_sheet_and_follow_selection() {
    let t = Temp::new();
    let path = t.0.join("notes.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AtEnd;
    sheets[0].cells.insert(
        "A1".into(),
        Cell {
            input: "DATA".into(),
            ..Default::default()
        },
    );
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    let part = sheets[0].source_part.as_deref().unwrap();
    let (folder, name) = part.rsplit_once('/').unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut worksheet = package.get(part).unwrap();
    worksheet.push(
        worksheet
            .new_child("legacyDrawing")
            .with("r:id", "notesDrawing"),
    );
    package.put(part, &worksheet);
    package.parts.insert(format!("{folder}/_rels/{name}.rels"), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="comments" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/><Relationship Id="notesDrawing" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/notes.vml"/></Relationships>"#.to_vec());
    package.parts.insert("xl/comments1.xml".into(), r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>作者</author></authors><commentList><comment ref="A1" authorId="0"><text><r><t>日本語</t></r><r><rPr><rFont val="Arial"/><b/><sz val="12"/><color rgb="FF123456"/><scheme val="major"/></rPr><t xml:space="preserve"> NOTE</t></r></text></comment><comment ref="B2" authorId="0"><text><t>OUTSIDE</t></text></comment></commentList></comments>"#.as_bytes().to_vec());
    package.parts.insert("xl/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme><a:majorFont><a:latin typeface="Courier New"/></a:majorFont></a:fontScheme></a:themeElements></a:theme>"#.to_vec());
    package.parts.insert("xl/drawings/notes.vml".into(), br##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:x="urn:schemas-microsoft-com:office:excel"><v:shapetype id="noteType" fillcolor="red" strokeweight="2px"/><v:shape id="kept" type="#noteType" strokecolor="blue"><v:fill color="#9cf"/><v:stroke color="rgb(21, 60, 89)"/><x:ClientData ObjectType="Note"><x:Anchor>1, 2, 0, 3, 3, 4, 4, 5</x:Anchor><x:Row>0</x:Row><x:Column>0</x:Column><x:Visible/></x:ClientData></v:shape><v:shape id="deleted" style="visibility:hidden"><x:ClientData ObjectType="Note"><x:Anchor>1, 2, 0, 3, 3, 4, 4, 5</x:Anchor><x:Row>1</x:Row><x:Column>1</x:Column></x:ClientData></v:shape><v:shape id="control"><x:ClientData ObjectType="Button"/></v:shape></xml>"##.to_vec());
    formats::add_type(
        &mut package,
        "xl/comments1.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
    )
    .unwrap();
    formats::add_type(
        &mut package,
        "xl/drawings/notes.vml",
        "application/vnd.openxmlformats-officedocument.vmlDrawing",
    )
    .unwrap();
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let output = t.0.join("notes-saved.xlsx");
    formats::save(&mut doc, &output).unwrap();
    let mut doc = formats::open(&output).unwrap();
    let mut absolute_package = Package::read(&output).unwrap();
    let part = "xl/drawings/notes.vml";
    let mut vml = absolute_package.get(part).unwrap();
    let shape = vml.child_mut("shape").unwrap();
    shape.set(
        "style",
        "position:absolute;margin-left:48pt;margin-top:40px;width:1in;height:48",
    );
    shape.child_mut("ClientData").unwrap().remove("Anchor");
    absolute_package.put(part, &vml);
    let absolute_file = t.0.join("absolute-note.xlsx");
    absolute_package.write(&absolute_file).unwrap();
    let mut absolute_doc = formats::open(&absolute_file).unwrap();
    let Content::Sheets(sheets) = &mut absolute_doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    formats::save(&mut absolute_doc, &absolute_file).unwrap();
    let pages = layout::pages(&absolute_doc, &mut TextEngine::default()).unwrap();
    let box_position = |page: &layout::Page| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Rect {
                    x,
                    y,
                    w,
                    h,
                    color: [153, 204, 255],
                } if (*w - 72.).abs() < 0.01 && (*h - 36.).abs() < 0.01 => Some((*x, *y)),
                _ => None,
            })
            .unwrap()
    };
    let before = box_position(&pages[0]);
    wxele::sheet_edit::apply(
        &mut absolute_doc,
        0,
        wxele::sheet_edit::Axis::Row,
        wxele::sheet_edit::Action::Insert,
        1,
        1,
    )
    .unwrap();
    formats::save(&mut absolute_doc, &absolute_file).unwrap();
    let saved = Package::read(&absolute_file).unwrap();
    let saved_vml = saved.get(part).unwrap();
    let shape = saved_vml.child("shape").unwrap();
    assert_eq!(
        shape
            .child("ClientData")
            .unwrap()
            .child("Row")
            .unwrap()
            .text(),
        "1"
    );
    let pages = layout::pages(&absolute_doc, &mut TextEngine::default()).unwrap();
    assert_eq!(box_position(&pages[0]), before);

    let mut unrelated = Package::read(&output).unwrap();
    let mut vml = unrelated.get(part).unwrap();
    vml.child_mut("shape")
        .unwrap()
        .child_mut("ClientData")
        .unwrap()
        .child_mut("Anchor")
        .unwrap()
        .children = vec![Node::Text("unsupported anchor".into())];
    unrelated.put(part, &vml);
    let unrelated_file = t.0.join("unrelated-note.xlsx");
    unrelated.write(&unrelated_file).unwrap();
    let mut unrelated_doc = formats::open(&unrelated_file).unwrap();
    wxele::sheet_edit::apply(
        &mut unrelated_doc,
        0,
        wxele::sheet_edit::Axis::Row,
        wxele::sheet_edit::Action::Insert,
        2,
        1,
    )
    .unwrap();
    formats::save(&mut unrelated_doc, &unrelated_file).unwrap();
    let vml = Package::read(&unrelated_file).unwrap().get(part).unwrap();
    assert_eq!(
        vml.child("shape")
            .unwrap()
            .child("ClientData")
            .unwrap()
            .child("Anchor")
            .unwrap()
            .text(),
        "unsupported anchor"
    );
    let page_text = |page: &layout::Page| {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect::<String>()
    };
    let styled_note = |page: &layout::Page, expected| {
        page.draws.iter().any(|draw| {
            matches!(draw,
                Draw::Glyph(glyph) if glyph.unicode == "N"
                    && glyph.color == expected
                    && (glyph.size - 12.).abs() < 0.01
                    && glyph.weight == cosmic_text::Weight::BOLD
            )
        })
    };
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(page_text(&pages[0]).contains("DATA"));
    assert!(page_text(&pages[1]).contains("A1作者日本語 NOTE"));
    assert!(styled_note(&pages[1], [18, 52, 86]));
    use cosmic_text::fontdb::{Family, Query, Weight};
    if let Some(theme_font) = engine.fonts.db().query(&Query {
        families: &[Family::Name("Courier New")],
        weight: Weight::BOLD,
        ..Default::default()
    }) {
        assert!(pages[1].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == "N" && glyph.color == [18, 52, 86] && glyph.font == theme_font
        )));
    }
    assert!(page_text(&pages[1]).contains("B2作者OUTSIDE"));
    let mut numbered = doc.clone();
    let Content::Sheets(sheets) = &mut numbered.content else {
        panic!()
    };
    sheets[0].print.first_page_number = Some(7);
    sheets[0].print.footer = "通常 &P/&N".into();
    sheets[0].print.header_footer_variants = Some(HeaderFooterVariants {
        different_first: true,
        different_odd_even: true,
        first_footer: "先頭 &P/&N".into(),
        even_footer: "偶数 &P/&N".into(),
        ..Default::default()
    });
    let numbered_path = t.0.join("numbered-notes.xlsx");
    formats::save(&mut numbered, &numbered_path).unwrap();
    let numbered = formats::open(&numbered_path).unwrap();
    let pages = layout::pages(&numbered, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(page_text(&pages[0]).contains("先頭 7/2"));
    assert!(page_text(&pages[1]).contains("偶数 8/2"));
    assert!(page_text(&pages[1]).contains("A1作者日本語 NOTE"));
    let mut mixed = numbered.clone();
    let Content::Sheets(sheets) = &mut mixed.content else {
        panic!()
    };
    sheets[0].print.print_dpi = [Some(300), Some(600)];
    let mut next = Sheet::new("次のシート");
    next.ensure_cell(1, 1).input = "NEXT".into();
    next.print.footer = "次 &P/&N".into();
    next.print.print_dpi = [Some(1200), Some(1200)];
    sheets.push(next);
    mixed.recalculate();
    let pages = layout::pages(&mixed, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 3);
    assert!(page_text(&pages[1]).contains("偶数 8/3"));
    assert!(page_text(&pages[2]).contains("次 9/3"));
    for (page, expected) in pages.iter().zip([
        [Some(300), Some(600)],
        [Some(300), Some(600)],
        [Some(1200), Some(1200)],
    ]) {
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::PrintResolution(dpi) if *dpi == expected))
        );
    }
    let mut monochrome_end = doc.clone();
    let Content::Sheets(sheets) = &mut monochrome_end.content else {
        panic!()
    };
    sheets[0].print.black_and_white = true;
    let mut engine = TextEngine::default();
    let pages = layout::pages(&monochrome_end, &mut engine).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(styled_note(&pages[1], [0; 3]));
    assert!(
        pages[1]
            .draws
            .iter()
            .any(|draw| matches!(draw, Draw::Grayscale))
    );
    let mut hidden_objects = doc.clone();
    hidden_objects.sheet_object_display = SheetObjectDisplay::Hidden;
    let pages = layout::pages(&hidden_objects, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(page_text(&pages[1]).contains("A1作者日本語 NOTE"));
    let Content::Sheets(sheets) = &mut hidden_objects.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let pages = layout::pages(&hidden_objects, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    assert!(page_text(&pages[0]).contains("DATA"));
    assert!(!page_text(&pages[0]).contains("日本語 NOTE"));

    let mut merged = doc.clone();
    let Content::Sheets(sheets) = &mut merged.content else {
        panic!()
    };
    sheets[0].merges.push("A1:B1".into());
    let pages = layout::print_pages_for(
        &merged,
        &mut TextEngine::default(),
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 2, 1, 2),
        },
    )
    .unwrap();
    assert_eq!(pages.len(), 2);
    assert!(page_text(&pages[0]).contains("DATA"));
    assert!(page_text(&pages[1]).contains("A1作者日本語 NOTE"));
    assert!(!page_text(&pages[1]).contains("OUTSIDE"));

    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let note_width = sheets[0].column_x(4) - sheets[0].column_x(2) + 1.5;
    let note_height = sheets[0].row_y(5) - sheets[0].row_y(1) + 1.5;
    let displayed = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(displayed.len(), 1);
    assert!(page_text(&displayed[0]).contains("作者日本語 NOTE"));
    assert!(styled_note(&displayed[0], [18, 52, 86]));
    assert!(!page_text(&displayed[0]).contains("OUTSIDE"));
    let mut aligned_package = Package::read(&output).unwrap();
    let vml_part = "xl/drawings/notes.vml";
    let mut aligned_vml = aligned_package.get(vml_part).unwrap();
    let note_data = aligned_vml
        .elements_mut()
        .find(|shape| shape.attr("id") == Some("kept"))
        .unwrap()
        .child_mut("ClientData")
        .unwrap();
    for (name, value) in [("TextHAlign", "Right"), ("TextVAlign", "Bottom")] {
        let mut node = note_data.new_child(name);
        node.children.push(Node::Text(value.into()));
        note_data.push(node);
    }
    aligned_package.put(vml_part, &aligned_vml);
    let aligned_file = t.0.join("aligned-note.xlsx");
    aligned_package.write(&aligned_file).unwrap();
    let mut aligned_doc = formats::open(&aligned_file).unwrap();
    let Content::Sheets(aligned_sheets) = &mut aligned_doc.content else {
        panic!()
    };
    aligned_sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let aligned = layout::pages(&aligned_doc, &mut TextEngine::default()).unwrap();
    let author_position = |page: &layout::Page| {
        page.draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "作" => Some([glyph.x, glyph.y]),
                _ => None,
            })
            .unwrap()
    };
    let [left, top] = author_position(&displayed[0]);
    let [right, bottom] = author_position(&aligned[0]);
    assert!(right - left > 30. && bottom - top > 15.);
    let shape = aligned_vml
        .elements_mut()
        .find(|shape| shape.attr("id") == Some("kept"))
        .unwrap();
    let textbox = shape
        .new_child("textbox")
        .with("inset", "4pt 6pt, 12pt, 8pt");
    shape.push(textbox);
    aligned_package.put(vml_part, &aligned_vml);
    aligned_package.write(&aligned_file).unwrap();
    let mut inset_doc = formats::open(&aligned_file).unwrap();
    let Content::Sheets(inset_sheets) = &mut inset_doc.content else {
        panic!()
    };
    inset_sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let pages = layout::pages(&inset_doc, &mut TextEngine::default()).unwrap();
    let [inset_right, inset_bottom] = author_position(&pages[0]);
    assert!((right - inset_right - 9.).abs() < 0.02);
    assert!((bottom - inset_bottom - 5.).abs() < 0.02);
    let mut auto_vml = aligned_vml.clone();
    auto_vml.set("xmlns:o", "urn:schemas-microsoft-com:office:office");
    let template = auto_vml
        .elements_mut()
        .find(|item| item.attr("id") == Some("noteType"))
        .unwrap();
    template.set("o:insetmode", "auto");
    let textbox = template
        .new_child("textbox")
        .with("style", "v-text-anchor:bottom");
    template.push(textbox);
    let note_shape = auto_vml
        .elements_mut()
        .find(|item| item.attr("id") == Some("kept"))
        .unwrap();
    note_shape
        .child_mut("textbox")
        .unwrap()
        .children
        .push(Node::Raw(r#"<div style="text-align: right"/>"#.into()));
    note_shape
        .child_mut("ClientData")
        .unwrap()
        .children
        .retain(
            |child| !matches!(child, Node::Element(element) if matches!(element.local(), "TextVAlign" | "TextHAlign")),
        );
    aligned_package.put(vml_part, &auto_vml);
    aligned_package.write(&aligned_file).unwrap();
    let mut auto_doc = formats::open(&aligned_file).unwrap();
    let Content::Sheets(auto_sheets) = &mut auto_doc.content else {
        panic!()
    };
    auto_sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let pages = layout::pages(&auto_doc, &mut TextEngine::default()).unwrap();
    let [auto_right, auto_bottom] = author_position(&pages[0]);
    assert!((right - auto_right).abs() < 0.02);
    assert!((bottom - auto_bottom).abs() < 0.02);
    let part = "xl/comments1.xml";
    let comment = String::from_utf8(aligned_package.parts[part].clone()).unwrap();
    aligned_package.parts.insert(
        part.into(),
        comment.replace("日本語", "日本語 אבג").into_bytes(),
    );
    for (direction, rtl) in [("ltr", false), ("rtl", true)] {
        let mut drawing = aligned_vml.clone();
        drawing
            .elements_mut()
            .find(|shape| shape.attr("id") == Some("kept"))
            .unwrap()
            .child_mut("textbox")
            .unwrap()
            .set("style", &format!("direction:{direction}"));
        aligned_package.put(vml_part, &drawing);
        aligned_package.write(&aligned_file).unwrap();
        let mut doc = formats::open(&aligned_file).unwrap();
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].print.print_notes = PrintNotes::AsDisplayed;
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let x = |text: &str| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(x("日") > x("א"), rtl);
    }
    let mut drawing = aligned_vml.clone();
    let shape = drawing
        .elements_mut()
        .find(|shape| shape.attr("id") == Some("kept"))
        .unwrap();
    shape
        .child_mut("textbox")
        .unwrap()
        .set("style", "layout-flow:vertical");
    let data = shape.child_mut("ClientData").unwrap();
    data.child_mut("TextHAlign").unwrap().children = vec![Node::Text("Left".into())];
    data.child_mut("TextVAlign").unwrap().children = vec![Node::Text("Top".into())];
    aligned_package.put(vml_part, &drawing);
    aligned_package
        .parts
        .insert(part.into(), comment.into_bytes());
    aligned_package.write(&aligned_file).unwrap();
    let mut doc = formats::open(&aligned_file).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph = |text: &str| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let (author, day, book) = (glyph("作"), glyph("日"), glyph("本"));
    assert!(author.x > day.x && day.y < book.y);
    assert!((day.x - book.x).abs() < 0.5);
    assert_eq!(
        (day.rotation, book.rotation, glyph("N").rotation),
        (0., 0., 90.)
    );
    let shape = drawing
        .elements_mut()
        .find(|shape| shape.attr("id") == Some("kept"))
        .unwrap();
    let textbox = shape.child_mut("textbox").unwrap();
    textbox.set(
        "style",
        "layout-flow:vertical;mso-layout-flow-alt:top-to-bottom",
    );
    textbox.set("inset", "3pt,3pt,3pt,3pt");
    shape
        .child_mut("ClientData")
        .unwrap()
        .child_mut("TextHAlign")
        .unwrap()
        .children = vec![Node::Text("Center".into())];
    let comments = String::from_utf8(aligned_package.parts[part].clone())
        .unwrap()
        .replace(">作者<", ">作<")
        .replace(">日本語<", ">日<")
        .replace("> NOTE<", ">iW<");
    aligned_package
        .parts
        .insert(part.into(), comments.into_bytes());
    aligned_package.put(vml_part, &drawing);
    aligned_package.write(&aligned_file).unwrap();
    let mut stacked_doc = formats::open(&aligned_file).unwrap();
    let Content::Sheets(stacked_sheets) = &mut stacked_doc.content else {
        panic!()
    };
    stacked_sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let pages = layout::pages(&stacked_doc, &mut TextEngine::default()).unwrap();
    let stacked_glyph = |text: &str| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let [day, x, y] = ["日", "i", "W"].map(stacked_glyph);
    assert!(day.y < x.y && x.y < y.y);
    assert_eq!([day.rotation, x.rotation, y.rotation], [0.; 3]);
    // Centered stacked lines share advance-box centers. Glyph origins can
    // differ when an unavailable font falls back to a proportional family.
    assert!(
        ((x.x + x.advance * 0.5) - (y.x + y.advance * 0.5)).abs() < 0.02,
        "stacked centers: i={} + {}/2, W={} + {}/2",
        x.x,
        x.advance,
        y.x,
        y.advance
    );
    assert!(displayed[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { w, h, color: [153, 204, 255], .. }
            if (*w - note_width).abs() < 0.01 && (*h - note_height).abs() < 0.01)));
    let connector = |page: &layout::Page| {
        page.draws.iter().find_map(|draw| match draw {
            Draw::Line { x, x2, width, .. } if (*width - 0.6).abs() < 0.01 => Some((*x, *x2)),
            _ => None,
        })
    };
    let (tip, box_edge) = connector(&displayed[0]).unwrap();
    assert!(tip < box_edge);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].right_to_left = true;
    let rtl = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let (tip, box_edge) = connector(&rtl[0]).unwrap();
    assert!(tip > box_edge);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].right_to_left = false;
    let stroke_count = |page: &layout::Page, expected| {
        page.draws.iter().filter(|draw| matches!(draw,
            Draw::Line { width, color, .. } if *color == expected && (*width - 1.5).abs() < 0.01
        )).count()
    };
    assert_eq!(stroke_count(&displayed[0], [21, 60, 89]), 4);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.black_and_white = true;
    let monochrome = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(stroke_count(&monochrome[0], [0; 3]), 4);
    assert!(styled_note(&monochrome[0], [0; 3]));
    assert!(monochrome[0].draws.iter().any(|draw| matches!(draw,
        Draw::Rect { w, h, color: [255, 255, 255], .. }
            if (*w - note_width).abs() < 0.01 && (*h - note_height).abs() < 0.01)));
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.black_and_white = false;
    let selection_without_owner = layout::print_pages_for(
        &doc,
        &mut TextEngine::default(),
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 2, 5, 4),
        },
    )
    .unwrap();
    assert!(!page_text(&selection_without_owner[0]).contains("NOTE"));
    assert!(connector(&selection_without_owner[0]).is_none());
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AtEnd;
    let selection = layout::print_pages_for(
        &doc,
        &mut TextEngine::default(),
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 1),
        },
    )
    .unwrap();
    assert!(page_text(selection.last().unwrap()).contains("日本語 NOTE"));
    assert!(!page_text(selection.last().unwrap()).contains("OUTSIDE"));
    let mut oversized = Package::read(&output).unwrap();
    let mut comments = oversized.get("xl/comments1.xml").unwrap();
    let outside = comments
        .child_mut("commentList")
        .unwrap()
        .elements_mut()
        .find(|comment| comment.attr("ref") == Some("B2"))
        .unwrap();
    outside
        .child_mut("text")
        .unwrap()
        .child_mut("t")
        .unwrap()
        .children = vec![Node::Text("X".repeat(131_073))];
    oversized.put("xl/comments1.xml", &comments);
    let oversized_file = t.0.join("oversized-outside-note.xlsx");
    oversized.write(&oversized_file).unwrap();
    let mut oversized_doc = formats::open(&oversized_file).unwrap();
    assert!(layout::pages(&oversized_doc, &mut TextEngine::default()).is_err());
    let selected = layout::print_pages_for(
        &oversized_doc,
        &mut TextEngine::default(),
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 1),
        },
    )
    .unwrap();
    assert_eq!(selected.len(), 2);
    assert!(page_text(selected.last().unwrap()).contains("日本語 NOTE"));
    let Content::Sheets(sheets) = &mut oversized_doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    let hidden = layout::pages(&oversized_doc, &mut TextEngine::default()).unwrap();
    assert!(page_text(&hidden[0]).contains("日本語 NOTE"));

    let drawing_part = "xl/drawings/notes.vml";
    let mut drawing = oversized.get(drawing_part).unwrap();
    let hidden_shape = drawing
        .elements_mut()
        .find(|shape| shape.attr("id") == Some("deleted"))
        .unwrap();
    hidden_shape.set("style", "visibility:visible");
    oversized.put(drawing_part, &drawing);
    oversized.write(&oversized_file).unwrap();
    let mut oversized_doc = formats::open(&oversized_file).unwrap();
    let Content::Sheets(sheets) = &mut oversized_doc.content else {
        panic!()
    };
    sheets[0].print.print_notes = PrintNotes::AsDisplayed;
    assert!(layout::pages(&oversized_doc, &mut TextEngine::default()).is_err());
    let selected = layout::print_pages_for(
        &oversized_doc,
        &mut TextEngine::default(),
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1, 1),
        },
    )
    .unwrap();
    assert_eq!(selected.len(), 1);
    assert!(page_text(&selected[0]).contains("日本語 NOTE"));
    use wxele::sheet_edit::{self, Action, Axis};
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    let mut recovered: Document =
        serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
    recovered.package = doc.package.clone();
    let pages = layout::pages(&recovered, &mut TextEngine::default()).unwrap();
    assert!(page_text(pages.last().unwrap()).contains("A2作者日本語 NOTE"));
    assert!(!page_text(pages.last().unwrap()).contains("OUTSIDE"));
    let edited = t.0.join("notes-edited.xlsx");
    formats::save(&mut recovered, &edited).unwrap();
    let package = Package::read(&edited).unwrap();
    let drawing = package.get("xl/drawings/notes.vml").unwrap();
    assert_eq!(
        drawing
            .elements()
            .filter_map(|shape| shape.attr("id"))
            .collect::<Vec<_>>(),
        ["noteType", "kept", "control"]
    );
    let client = drawing.child("shape").unwrap().child("ClientData").unwrap();
    assert_eq!(client.child("Row").unwrap().text(), "1");
    assert_eq!(
        client.child("Anchor").unwrap().text(),
        "1, 2, 1, 3, 3, 4, 5, 5"
    );
}

#[test]
fn spreadsheet_print_resolution_roundtrips_across_biff_and_ooxml() {
    let t = Temp::new();
    for (case, expected) in [
        [Some(600), Some(1200)],
        [Some(300), None],
        [None, Some(600)],
        [None; 2],
    ]
    .into_iter()
    .enumerate()
    {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].print.print_dpi = expected;
        for (index, extension) in ["xls", "xls", "xlsx", "xlsx"].into_iter().enumerate() {
            let path = t.0.join(format!("resolution-{case}-{index}.{extension}"));
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.print_dpi, expected);
        }
    }
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.print_dpi[1] = Some(70_000);
    let path = t.0.join("out-of-range.xls");
    assert!(formats::save(&mut doc, &path).unwrap_err().contains("DPI"));
    assert!(!path.exists());
}

#[test]
fn invalid_print_copies_and_resolution_leave_both_excel_files_unchanged() {
    let temp = Temp::new();
    for extension in ["xls", "xlsx"] {
        let path = temp.0.join(format!("print-settings.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        formats::save(&mut doc, &path).unwrap();
        let before = std::fs::read(&path).unwrap();
        for (copies, dpi, message) in [
            (0, [None; 2], "印刷部数"),
            (1, [Some(0), None], "印刷解像度"),
            (1, [None, Some(0)], "印刷解像度"),
        ] {
            let Content::Sheets(sheets) = &mut doc.content else {
                unreachable!()
            };
            sheets[0].print.copies = copies;
            sheets[0].print.print_dpi = dpi;
            let error = formats::save(&mut doc, &path).unwrap_err();
            assert!(error.contains(message), "{extension}: {error}");
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
    }
}

#[test]
fn spreadsheet_print_copies_roundtrip_without_repeating_preview_pages() {
    let t = Temp::new();
    for extension in ["xls", "xlsx"] {
        let path = t.0.join(format!("copies.{extension}"));
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let print = &mut sheets[0].print;
        print.copies = 3;
        print.fit_width = false;
        print.range = "A1:B1".into();
        print.column_breaks = vec![1];
        for _ in 0..2 {
            formats::save(&mut doc, &path).unwrap();
            doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            assert_eq!(sheets[0].print.copies, 3);
            assert_eq!(
                layout::pages(&doc, &mut TextEngine::default())
                    .unwrap()
                    .len(),
                2
            );
            assert_eq!(
                layout::print_pages_for(
                    &doc,
                    &mut TextEngine::default(),
                    layout::PrintScope::Workbook
                )
                .unwrap()
                .len(),
                2
            );
        }
    }
    let mut old = serde_json::to_value(PrintSettings::default()).unwrap();
    old.as_object_mut().unwrap().remove("copies");
    assert_eq!(
        serde_json::from_value::<PrintSettings>(old).unwrap().copies,
        1
    );
}

#[test]
fn xls_signed_page_number_roundtrips_and_uses_even_header_at_zero() {
    let t = Temp::new();
    let path = t.0.join("signed.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let print = &mut sheets[0].print;
    print.first_page_number = Some(-1);
    print.header = "odd &P".into();
    print.header_footer_variants = Some(HeaderFooterVariants {
        different_odd_even: true,
        even_header: "even &P".into(),
        ..Default::default()
    });
    print.range = "A1:C1".into();
    print.fit_width = false;
    print.column_breaks = vec![1, 2];
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let converted = path.with_extension("xlsx");
    formats::save(&mut doc, &converted).unwrap();
    for file in [&path, &converted] {
        let reopened = formats::open(file).unwrap();
        let Content::Sheets(sheets) = &reopened.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.first_page_number, Some(-1));
        let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
        let labels = pages
            .iter()
            .map(|page| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        assert_eq!(labels, ["odd -1", "even 0", "odd 1"]);
    }
    let mut recovery = serde_json::to_value(PrintSettings::default()).unwrap();
    recovery["first_page_number"] = serde_json::json!(u32::MAX);
    assert_eq!(
        serde_json::from_value::<PrintSettings>(recovery)
            .unwrap()
            .first_page_number,
        Some(-1)
    );
}
#[test]
fn xls_warns_about_truncated_print_records_and_repairs_margins() {
    let t = Temp::new();
    let path = t.0.join("malformed.xls");
    for (kind, payload, message) in [
        (0xa1, vec![0; 12], "印刷設定レコードの長さが不正"),
        (
            0x14,
            vec![2, 0, 1, 65, 0],
            "ヘッダー・フッターを読み込めません",
        ),
    ] {
        xls_with_print_records(&path, &[(kind, payload)]);
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert!(
            doc.warnings
                .iter()
                .any(|warning| { warning.contains(&sheets[0].name) && warning.contains(message) })
        );
        assert_eq!(sheets[0].print.size(), (612., 792.));
        assert!(sheets[0].print.header.is_empty());
    }

    xls_with_print_records(&path, &[(0x26, vec![0; 7])]);
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let expected = 50.4;
    assert_eq!(sheets[0].print.page_margins().left, expected);
    assert!(doc.warnings.iter().any(|warning| {
        warning.contains(&sheets[0].name) && warning.contains("不正な印刷余白（左）")
    }));

    let repaired = t.0.join("repaired.xls");
    formats::save(&mut doc, &repaired).unwrap();
    let reopened = formats::open(&repaired).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.page_margins().left, expected);
    assert!(
        !reopened
            .warnings
            .iter()
            .any(|warning| warning.contains("不正な印刷余白"))
    );
}

#[test]
fn xls_print_settings_survive_edit_save_reopen_for_multiple_sheets() {
    use calamine::Reader;
    let t = Temp::new();
    let path = t.0.join("print-roundtrip.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s.push(Sheet::new("第二 🦀"));
        for (i, sheet) in s.iter_mut().enumerate() {
            sheet.cells.insert(
                "A1".into(),
                Cell {
                    input: format!("日本語 {i}"),
                    ..Default::default()
                },
            );
            sheet.print.paper = if i == 0 { "B5 (JIS)" } else { "Letter" }.into();
            sheet.print.print_dpi = if i == 0 {
                [Some(600), None]
            } else {
                [None, Some(300)]
            };
            sheet.print.draft = i == 0;
            sheet.print.landscape = i == 0;
            sheet.print.scale = if i == 0 { 0.73 } else { 1.25 };
            sheet.print.fit_width = i == 0;
            sheet.print.fit_pages = Some([2, 3]);
            sheet.print.headings = true;
            sheet.print.grid = i == 0;
            sheet.print.header = "&L中文 한국어 Tiếng Việt 🦀&R&P/&N".into();
            sheet.print.footer = "&C&P".into();
            sheet.print.first_page_number = Some(12);
            sheet.print.errors = PrintErrors::Blank;
            sheet.print.center_horizontal = true;
            sheet.print.over_then_down = true;
            sheet.print.margins = Some(PageMargins {
                left: 18.,
                right: 36.,
                top: 54.,
                bottom: 72.,
                header: 9.,
                footer: 18.,
            });
        }
    }
    for pass in 0..3 {
        formats::save(&mut d, &path).unwrap();
        formats::save(&mut d, &path).unwrap();
        assert_eq!(d.title, "print-roundtrip.xls");
        let mut independent = calamine::open_workbook_auto(&path).unwrap();
        assert_eq!(
            independent
                .worksheet_range("第二 🦀")
                .unwrap()
                .get_value((0, 0))
                .unwrap()
                .to_string(),
            "日本語 1"
        );
        d = formats::open(&path).unwrap();
        let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for (i, page) in pages.iter().enumerate() {
            let (paper, size) = if i == 0 {
                let [width, height] = wxele::paper::dimensions("B5 (JIS)").unwrap();
                (13, [height, width])
            } else {
                (1, [612., 792.])
            };
            assert_eq!([page.width, page.height], size);
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::PrintPaper(code) if *code == paper))
            );
            assert_eq!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::DraftPrintQuality)),
                i == 0
            );
            let resolution = page.draws.iter().find_map(|draw| match draw {
                Draw::PrintResolution(dpi) => Some(*dpi),
                _ => None,
            });
            assert_eq!(resolution, (i == 1).then_some([None, Some(300)]));
        }
        let Content::Sheets(s) = &mut d.content else {
            panic!()
        };
        for (i, sheet) in s.iter_mut().enumerate() {
            let p = &sheet.print;
            assert_eq!(p.paper, if i == 0 { "B5 (JIS)" } else { "Letter" });
            assert_eq!(p.draft, i == 0);
            assert_eq!(p.landscape, i == 0);
            assert_eq!(p.fit_width, i == 0);
            assert_eq!(p.fit_pages, Some([2, 3]));
            assert_eq!(p.first_page_number, Some(12));
            assert_eq!(p.errors, PrintErrors::Blank);
            assert!(p.headings && p.center_horizontal && p.over_then_down);
            assert_eq!(p.header, "&L中文 한국어 Tiếng Việt 🦀&R&P/&N");
            assert_eq!(p.page_margins().right, 36.);
            assert!(
                (p.scale
                    - if pass == 0 {
                        if i == 0 { 0.73 } else { 1.25 }
                    } else {
                        0.65
                    })
                .abs()
                    < 1e-6
            );
            sheet.print.scale = 0.65;
        }
    }
}
#[test]
fn xlsx_print_margins_keep_point_precision_and_reject_invalid_values() {
    let temp = Temp::new();
    let path = temp.0.join("margins.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let margins = PageMargins {
        left: 15. / 13.,
        right: 19. / 13.,
        top: 23. / 13.,
        bottom: 30. / 13.,
        header: 38. / 13.,
        footer: 46. / 13.,
    };
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.margins = Some(margins);
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].print.page_margins(), margins);
    }

    let original = std::fs::read(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.margins.as_mut().unwrap().left = f32::NAN;
    assert!(formats::save(&mut doc, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn xls_invalid_or_unsupported_print_configuration_preserves_existing_file() {
    let t = Temp::new();
    let path = t.0.join("protect.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    let mut cases = vec![];
    let base = PrintSettings::default();
    let mut p = base.clone();
    p.range = "A1:IW9".into();
    cases.push(p);
    let mut p = base.clone();
    p.repeat_rows = "65536:65537".into();
    cases.push(p);
    let mut p = base.clone();
    p.column_breaks = vec![256];
    cases.push(p);
    let mut p = base.clone();
    p.custom_paper = Some([300., 200.]);
    cases.push(p);
    let mut p = base.clone();
    p.scale = f32::NAN;
    cases.push(p);
    let mut p = base.clone();
    p.margin = -1.;
    cases.push(p);
    let mut p = base.clone();
    p.header = "🦀".repeat(128);
    cases.push(p);
    let mut p = base.clone();
    p.fit_pages = Some([32768, 0]);
    cases.push(p);
    let mut p = base;
    p.first_page_number = Some(32768);
    cases.push(p);
    for p in cases {
        let mut invalid = d.clone();
        if let Content::Sheets(s) = &mut invalid.content {
            s[0].print = p;
        }
        assert!(formats::save(&mut invalid, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn hidden_only_break_tiles_do_not_create_print_pages() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.fit_width = false;
    sheet.print.range = "A1:D4".into();
    sheet.print.header = "&P/&N".into();
    sheet.hidden_rows.extend([2, 3]);
    sheet.hidden_columns.extend([2, 3]);
    sheet.print.row_breaks = vec![1, 3];
    sheet.print.column_breaks = vec![1, 3];
    for (r, c, label) in [
        (1, 1, "A"),
        (4, 1, "B"),
        (1, 4, "C"),
        (4, 4, "D"),
        (2, 2, "X"),
    ] {
        sheet.ensure_cell(r, c).input = label.into();
    }
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let text = |page: &layout::Page| -> String {
        page.draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        pages.iter().map(text).collect::<Vec<_>>(),
        ["A1/4", "B2/4", "C3/4", "D4/4"]
    );

    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.row_breaks.clear();
    sheet.print.column_breaks.clear();
    sheet.print.partial_column_breaks = vec![PartialPageBreak {
        position: 2,
        first: 2,
        last: 3,
    }];
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.iter().map(text).collect::<Vec<_>>(), ["ACBD1/1"]);
    assert!(
        layout::pages_for(
            &doc,
            &mut TextEngine::default(),
            layout::PrintScope::Selection {
                sheet: 0,
                area: (2, 1, 3, 4),
            },
        )
        .is_err()
    );
}

#[test]
fn repeated_vertical_merge_prints_once_across_default_hidden_rows() {
    let title_end = 1_048_574;
    let first_body = title_end + 1;
    let last_body = title_end + 2;
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.default_rows_hidden = true;
    sheet.heights.extend([
        (1, 18.),
        (title_end, 18.),
        (first_body, 18.),
        (last_body, 18.),
    ]);
    sheet.merges.push(format!("A1:A{title_end}"));
    sheet.print.fit_width = false;
    sheet.print.repeat_rows = format!("1:{title_end}");
    sheet.print.repeat_columns = "A:A".into();
    sheet.print.range = format!("B{first_body}:B{last_body}");
    sheet.print.row_breaks = vec![first_body];
    for (row, col, label) in [
        (1, 1, "Title"),
        (first_body, 2, "First"),
        (last_body, 2, "Second"),
    ] {
        sheet.ensure_cell(row, col).input = label.into();
    }
    doc.recalculate();
    let rendered_labels = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        pages
            .iter()
            .map(|page| {
                page.draws
                    .iter()
                    .filter_map(|draw| match draw {
                        Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                        _ => None,
                    })
                    .collect()
            })
            .collect::<Vec<String>>()
    };
    assert_eq!(rendered_labels(&doc), ["TitleFirst", "TitleSecond"]);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].default_rows_hidden = false;
    sheets[0].default_row_height = 0.;
    assert_eq!(rendered_labels(&doc), ["TitleFirst", "TitleSecond"]);
}

#[test]
fn repeated_horizontal_merge_prints_once_across_hidden_columns() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.merges.push("A1:C1".into());
    sheet.hidden_columns.insert(2);
    sheet.print.fit_width = false;
    sheet.print.repeat_rows = "1:1".into();
    sheet.print.repeat_columns = "A:C".into();
    sheet.print.range = "D2:D3".into();
    sheet.print.row_breaks = vec![2];
    for (row, column, text) in [(1, 1, "Title"), (2, 4, "First"), (3, 4, "Second")] {
        sheet.ensure_cell(row, column).input = text.into();
    }
    doc.recalculate();
    for right_to_left in [false, true] {
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        sheets[0].right_to_left = right_to_left;
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for (page, body) in pages.iter().zip(["First", "Second"]) {
            let text: String = page
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(text.matches("Title").count(), 1, "{text}");
            assert!(text.contains(body), "{text}");
        }
    }
}

#[test]
fn centered_print_keeps_visible_cells_in_place_across_hidden_rows_and_columns() {
    let positions = |hidden: bool, right_to_left: bool| {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        sheet.right_to_left = right_to_left;
        sheet.print.center_horizontal = true;
        sheet.print.center_vertical = true;
        sheet.print.fit_width = false;
        let body = if hidden { 3 } else { 2 };
        if hidden {
            sheet.heights.insert(2, 90.);
            sheet.widths.insert(2, 120.);
            sheet.hidden_rows.insert(2);
            sheet.hidden_columns.insert(2);
        }
        sheet.print.repeat_rows = format!("1:{}", body - 1);
        sheet.print.repeat_columns = if hidden { "A:B" } else { "A:A" }.into();
        let address = wxele::model::address(body, body);
        sheet.print.range = format!("{address}:{address}");
        sheet.ensure_cell(1, 1).input = "A".into();
        sheet.ensure_cell(body, body).input = "B".into();
        doc.recalculate();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        ["A", "B"].map(|text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    Draw::Glyph(glyph) if glyph.unicode == text => Some([glyph.x, glyph.y]),
                    _ => None,
                })
                .unwrap()
        })
    };
    for right_to_left in [false, true] {
        let compact = positions(false, right_to_left);
        let hidden = positions(true, right_to_left);
        for (expected, actual) in compact
            .into_iter()
            .flatten()
            .zip(hidden.into_iter().flatten())
        {
            assert!((expected - actual).abs() < 0.01, "{expected} != {actual}");
        }
    }
}

#[test]
fn oversized_cells_at_fixed_zoom_cannot_paint_into_print_margins() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.custom_paper = Some([120., 120.]);
    sheet.print.margin = 10.;
    sheet.print.range = "A1:A1".into();
    sheet.print.fit_width = false;
    sheet.print.scale = 1.;
    sheet.widths.insert(1, 180.);
    sheet.heights.insert(1, 180.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = "X".into();
    cell.style.fill = Some([180, 40, 30]);
    doc.recalculate();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&doc, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    let (width, _, pixels) = engine.raster(&pages[0], 1.);
    let pixel = |x, y| {
        let index = ((y * width + x) * 4) as usize;
        &pixels[index..index + 4]
    };
    assert_eq!(pixel(90, 90), &[180, 40, 30, 255]);
    for (x, y) in [(5, 50), (50, 5), (115, 50), (50, 115)] {
        assert_eq!(pixel(x, y), &[255; 4]);
    }
}

#[test]
fn fit_keeps_oversized_rows_and_columns_inside_an_automatic_dimension() {
    for (limits, size, expected) in [
        ([1, 0], [40., 180.], 5.5),
        ([0, 1], [180., 40.], 5.5),
        ([1, 1], [100.007, 100.007], 10.),
    ] {
        let mut doc = Document::new(Kind::Spreadsheet);
        let Content::Sheets(sheets) = &mut doc.content else {
            panic!()
        };
        let sheet = &mut sheets[0];
        sheet.print.custom_paper = Some([120., 120.]);
        sheet.print.margin = 10.;
        sheet.print.range = "A1:A1".into();
        sheet.print.fit_width = true;
        sheet.print.fit_pages = Some(limits);
        sheet.widths.insert(1, size[0]);
        sheet.heights.insert(1, size[1]);
        let cell = sheet.ensure_cell(1, 1);
        cell.input = "X".into();
        cell.style.size = 10.;
        doc.recalculate();
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let glyph = pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "X" => Some(glyph),
                _ => None,
            })
            .unwrap();
        assert!((glyph.size - expected).abs() < 0.001, "{}", glyph.size);
    }
}

#[test]
fn fit_counts_only_the_title_prefix_outside_an_overlapping_print_area() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.custom_paper = Some([200., 120.]);
    sheet.print.margin = 10.;
    sheet.print.range = "B2:C3".into();
    sheet.print.repeat_rows = "1:2".into();
    sheet.print.repeat_columns = "A:B".into();
    sheet.print.fit_width = true;
    sheet.print.fit_pages = Some([1, 1]);
    for (index, height, width) in [(1, 45., 60.), (2, 20., 50.), (3, 55., 90.)] {
        sheet.heights.insert(index, height);
        sheet.widths.insert(index, width);
    }
    for (row, text) in ["ABC", "DEF", "GHI"].into_iter().enumerate() {
        for (column, character) in text.chars().enumerate() {
            let cell = sheet.ensure_cell(row as u32 + 1, column as u32 + 1);
            cell.input = character.to_string();
            cell.style.size = 10.;
        }
    }
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 1);
    let text: String = pages[0]
        .draws
        .iter()
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => {
                assert!((glyph.size - 8.3).abs() < 0.001);
                Some(glyph.unicode.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(text, "ABCDEFGHI");
}

#[test]
fn individually_hidden_rows_do_not_exhaust_the_fixed_print_budget() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.hidden_rows.extend(2..2001);
    sheet.hidden_columns.extend(2..=500);
    sheet.ensure_cell(1, 1).input = "First".into();
    sheet.ensure_cell(2001, 1).input = "Last".into();
    let area = PrintRegion::Cells((1, 1, 2001, 500));
    sheet.print.range = area.reference(false);
    doc.recalculate();
    let temp = Temp::new();
    let path = temp.0.join("hidden-print.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    for scope in [
        layout::PrintScope::Sheet(0),
        layout::PrintScope::Selection {
            sheet: 0,
            area: area.bounds((2001, 500)),
        },
    ] {
        let pages = layout::pages_for(&doc, &mut TextEngine::default(), scope).unwrap();
        assert_eq!(pages.len(), 1);
        let text: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "FirstLast");
    }
}

#[test]
fn hidden_columns_do_not_exhaust_the_fixed_print_budget() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.hidden_columns.extend(2..=500);
    sheet.merges.push("SG1:SH2".into());
    sheet.merges.push("A1:B1".into());
    sheet.ensure_cell(1, 1).input = "Visible".into();
    sheet.ensure_cell(1, 500).input = "Hidden".into();
    sheet.print.range = "A1:SF2001".into();
    sheet.print.fit_width = true;
    sheet.print.fit_pages = Some([1, 0]);
    doc.recalculate();
    let temp = Temp::new();
    let path = temp.0.join("hidden-columns.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path).unwrap();
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    let text: String = pages
        .iter()
        .flat_map(|page| &page.draws)
        .filter_map(|draw| match draw {
            Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Visible");
}

#[test]
fn sparse_print_areas_count_mapped_rows_across_the_full_sheet_height() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.default_rows_hidden = true;
    sheet.print.range = "A:B".into();
    sheet.print.fit_width = true;
    sheet.print.fit_pages = Some([1, 1]);
    sheet.print.repeat_rows = "1:1000000".into();
    for (row, column, value) in [(1, 1, "First"), (1_048_576, 2, "Last")] {
        sheet.heights.insert(row, 20.);
        sheet.ensure_cell(row, column).input = value.into();
    }
    doc.recalculate();
    let assert_page = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 1);
        let text: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "FirstLast");
    };
    assert_page(&doc);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.range = "A1:B1048576".into();
    assert_page(&doc);
    let selected = layout::pages_for(
        &doc,
        &mut TextEngine::default(),
        layout::PrintScope::Selection {
            sheet: 0,
            area: (1, 1, 1_048_576, 2),
        },
    )
    .unwrap();
    assert_eq!(selected.len(), 1);
    let mut zero_height = doc.clone();
    let Content::Sheets(sheets) = &mut zero_height.content else {
        unreachable!()
    };
    sheets[0].default_rows_hidden = false;
    sheets[0].default_row_height = 0.;
    assert_page(&zero_height);
    let temp = Temp::new();
    let path = temp.0.join("sparse-print.xlsx");
    formats::save(&mut doc, &path).unwrap();
    assert_page(&formats::open(&path).unwrap());
}

#[test]
fn sparse_fit_repeats_disjoint_titles_within_the_requested_page_limit() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.default_rows_hidden = true;
    sheet.print.custom_paper = Some([200., 120.]);
    sheet.print.margin = 10.;
    sheet.print.range = "A100:A1000".into();
    sheet.print.repeat_rows = "1:30,50:80".into();
    sheet.print.fit_width = true;
    sheet.print.fit_pages = Some([1, 2]);
    for (row, height, label) in [
        (1, 20., "A"),
        (50, 20., "B"),
        (200, 40., "C"),
        (600, 40., "D"),
        (1000, 40., "E"),
    ] {
        sheet.heights.insert(row, height);
        let cell = sheet.ensure_cell(row, 1);
        cell.input = label.into();
        cell.style.size = 10.;
    }
    sheet.heights.insert(2, 0.);
    sheet.heights.insert(51, 200.);
    sheet.hidden_rows.insert(51);
    sheet.ensure_cell(2, 1).input = "非表示".into();
    sheet.ensure_cell(51, 1).input = "非表示".into();
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let labels: Vec<String> = pages
        .iter()
        .map(|page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => {
                        assert!((glyph.size - 8.3).abs() < 0.001);
                        Some(glyph.unicode.as_str())
                    }
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(labels, ["ABCD", "ABE"]);
}

#[test]
fn xlsx_partial_break_across_hidden_columns_splits_visible_rows_once() {
    let temp = Temp::new();
    let path = temp.0.join("hidden-column-breaks.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let sheet = &mut sheets[0];
    sheet.print.fit_width = false;
    sheet.print.range = "A1:D3".into();
    sheet.hidden_columns.extend([2, 3]);
    sheet.print.partial_row_breaks = vec![
        PartialPageBreak {
            position: 1,
            first: 2,
            last: 3,
        },
        PartialPageBreak {
            position: 2,
            first: 1,
            last: 1,
        },
        PartialPageBreak {
            position: 2,
            first: 4,
            last: 4,
        },
    ];
    for (row, left, right) in [(1, "A", "B"), (2, "C", "D"), (3, "E", "F")] {
        sheet.ensure_cell(row, 1).input = left.into();
        sheet.ensure_cell(row, 4).input = right.into();
    }
    doc.recalculate();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let text: Vec<String> = pages
        .iter()
        .map(|page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(text, ["ABCD", "EF"]);
}

#[test]
fn partial_break_keeps_overlapping_titles_once_per_page() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.fit_width = false;
    sheet.print.custom_paper = Some([200., 120.]);
    sheet.print.margin = 10.;
    sheet.print.range = "A2:B4".into();
    sheet.print.repeat_rows = "1:2".into();
    sheet.print.partial_column_breaks = vec![PartialPageBreak {
        position: 1,
        first: 3,
        last: 4,
    }];
    for (row, height, left, right) in [
        (1, 45., "A", "B"),
        (2, 20., "C", "D"),
        (3, 30., "E", "F"),
        (4, 30., "G", "H"),
    ] {
        sheet.heights.insert(row, height);
        sheet.ensure_cell(row, 1).input = left.into();
        sheet.ensure_cell(row, 2).input = right.into();
    }
    doc.recalculate();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let texts: Vec<String> = pages
        .iter()
        .map(|page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(texts, ["ABCD", "ACE", "ACG", "BDF", "BDH"]);
}

#[test]
fn xls_save_merges_overlapping_breaks_and_keeps_disjoint_segments() {
    let temp = Temp::new();
    let path = temp.0.join("overlap.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let span = |first, last| PartialPageBreak {
        position: 3,
        first,
        last,
    };
    let print = &mut sheets[0].print;
    print.range = "A1:H6".into();
    print.fit_width = false;
    print.partial_row_breaks = vec![span(7, 7), span(2, 4), span(4, 5), span(2, 4), span(8, 8)];
    formats::save(&mut doc, &path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.partial_row_breaks, [span(2, 5), span(7, 8)]);
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.partial_row_breaks, [span(2, 5), span(7, 8)]);
    let before = std::fs::read(&path).unwrap();
    let mut doc = doc;
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.partial_row_breaks.push(span(10, 10));
    let error = formats::save(&mut doc, &path).unwrap_err();
    assert!(error.contains("2行または2列"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn xls_whole_break_preserves_partial_coverage_beyond_column_iv() {
    let temp = Temp::new();
    let path = temp.0.join("wide-break.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let print = &mut sheets[0].print;
    print.row_breaks.push(2);
    print.partial_row_breaks.extend([
        PartialPageBreak {
            position: 2,
            first: 255,
            last: 258,
        },
        PartialPageBreak {
            position: 2,
            first: 261,
            last: 262,
        },
    ]);
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let print = &sheets[0].print;
    assert!(print.row_breaks.is_empty());
    assert_eq!(
        print.partial_row_breaks,
        [
            PartialPageBreak {
                position: 2,
                first: 1,
                last: 258
            },
            PartialPageBreak {
                position: 2,
                first: 261,
                last: 262
            },
        ]
    );
}

#[test]
fn xls_whole_break_supersedes_partial_segments_at_the_same_position() {
    let temp = Temp::new();
    let path = temp.0.join("whole-break.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let print = &mut sheets[0].print;
    print.range = "A1:D4".into();
    print.fit_width = false;
    print.row_breaks = vec![2];
    print.column_breaks = vec![2];
    let partial = PartialPageBreak {
        position: 2,
        first: 1,
        last: 3,
    };
    print.partial_row_breaks.push(partial);
    print.partial_column_breaks.push(partial);
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let print = &sheets[0].print;
    assert_eq!(print.row_breaks, [2]);
    assert_eq!(print.column_breaks, [2]);
    assert!(print.partial_row_breaks.is_empty());
    assert!(print.partial_column_breaks.is_empty());
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn xls_keeps_full_legacy_width_segment_partial_when_another_segment_follows() {
    let temp = Temp::new();
    let path = temp.0.join("disjoint.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let spans = [
        PartialPageBreak {
            position: 2,
            first: 1,
            last: 256,
        },
        PartialPageBreak {
            position: 2,
            first: 259,
            last: 260,
        },
    ];
    sheets[0].print.partial_row_breaks = spans.to_vec();
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let xlsx = temp.0.join("disjoint.xlsx");
    formats::save(&mut doc, &xlsx).unwrap();
    for path in [&path, &xlsx] {
        let doc = formats::open(path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert!(sheets[0].print.row_breaks.is_empty());
        assert_eq!(sheets[0].print.partial_row_breaks, spans);
    }
}

#[test]
fn xls_deletion_joins_adjacent_break_segments_before_validating_length() {
    use wxele::sheet_edit::{self, Action, Axis};
    let temp = Temp::new();
    let path = temp.0.join("join-break.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.partial_row_breaks = vec![
        PartialPageBreak {
            position: 3,
            first: 2,
            last: 3,
        },
        PartialPageBreak {
            position: 3,
            first: 5,
            last: 6,
        },
    ];
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Delete, 3, 2).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(
        sheets[0].print.partial_row_breaks,
        [PartialPageBreak {
            position: 3,
            first: 2,
            last: 4
        },]
    );
}

#[test]
fn xls_preserves_partial_row_breaks_extending_beyond_column_iv() {
    let temp = Temp::new();
    let path = temp.0.join("break.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.partial_row_breaks = vec![PartialPageBreak {
        position: 2,
        first: 2,
        last: 256,
    }];
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.partial_row_breaks[0].last, 256);
    sheets[0].print.partial_row_breaks[0].first = 1;
    sheets[0].print.partial_row_breaks[0].last = 257;
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    use wxele::sheet_edit::{self, Action, Axis};
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 2, 2).unwrap();
    formats::save(&mut doc, &path).unwrap();
    doc = formats::open(&path).unwrap();
    let xlsx = temp.0.join("break.xlsx");
    formats::save(&mut doc, &xlsx).unwrap();
    let doc = formats::open(&xlsx).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.partial_row_breaks[0].last, 259);
}

#[test]
fn xls_rejects_row_insertion_that_overflows_a_vertical_break_span() {
    use wxele::sheet_edit::{self, Action, Axis};
    let temp = Temp::new();
    let path = temp.0.join("vertical-break.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0]
        .print
        .partial_column_breaks
        .push(PartialPageBreak {
            position: 2,
            first: 2,
            last: 65_536,
        });
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let before = serde_json::to_vec(&doc.content).unwrap();
    assert!(sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 2, 1).is_err());
    assert_eq!(serde_json::to_vec(&doc.content).unwrap(), before);
    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].print.partial_column_breaks[0].last, 65_535);
}

#[test]
fn xls_partial_breaks_survive_save_and_split_the_print_area_they_cross() {
    let t = Temp::new();
    let path = t.0.join("partial-breaks.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let s = &mut sheets[0];
    s.print.fit_width = false;
    s.print.range = "B1:C4".into();
    s.ensure_cell(1, 2).input = "上".into();
    s.ensure_cell(3, 2).input = "下".into();
    s.ensure_cell(1, 1).input = "左".into();
    s.ensure_cell(3, 1).input = "端".into();
    for (row, col, label) in [(1, 5, "甲"), (1, 7, "乙"), (2, 5, "丙"), (2, 7, "丁")] {
        s.ensure_cell(row, col).input = label.into();
    }
    let row_breaks = [
        PartialPageBreak {
            position: 2,
            first: 2,
            last: 3,
        },
        PartialPageBreak {
            position: 2,
            first: 5,
            last: 6,
        },
    ];
    let column_break = PartialPageBreak {
        position: 5,
        first: 2,
        last: 4,
    };
    s.print.partial_row_breaks = row_breaks.to_vec();
    s.print.partial_column_breaks = vec![column_break];
    for _ in 0..2 {
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            panic!()
        };
        assert_eq!(sheets[0].print.partial_row_breaks, row_breaks);
        assert_eq!(sheets[0].print.partial_column_breaks, [column_break]);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 2);
        for (page, marker) in pages.iter().zip(["上", "下"]) {
            assert!(
                page.draws
                    .iter()
                    .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == marker))
            );
        }
    }
    let converted = t.0.join("partial.xlsx");
    formats::save(&mut doc.clone(), &converted).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut package = Package::read(&converted).unwrap();
    let mut worksheet = package.get(part).unwrap();
    for name in ["rowBreaks", "colBreaks"] {
        let group = worksheet.child_mut(name).unwrap();
        for attribute in ["count", "manualBreakCount"] {
            let value = group.attr(attribute).unwrap();
            group.set(attribute, &format!(" 0{value} "));
        }
        for boundary in group.elements_mut() {
            for attribute in ["id", "min", "max"] {
                let value = boundary.attr(attribute).unwrap();
                boundary.set(attribute, &format!(" 0{value} "));
            }
            boundary.set("man", " true ");
        }
    }
    package.put(part, &worksheet);
    package.write(&converted).unwrap();
    let mut converted = formats::open(&converted).unwrap();
    let Content::Sheets(converted_sheets) = &converted.content else {
        panic!()
    };
    assert_eq!(converted_sheets[0].print.partial_row_breaks, row_breaks);
    assert_eq!(
        converted_sheets[0].print.partial_column_breaks,
        [column_break]
    );
    assert_eq!(
        layout::pages(&converted, &mut TextEngine::default())
            .unwrap()
            .len(),
        2
    );
    let roundtrip = t.0.join("partial-roundtrip.xls");
    formats::save(&mut converted, &roundtrip).unwrap();
    let reopened = formats::open(&roundtrip).unwrap();
    let Content::Sheets(sheets) = &reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.partial_row_breaks, row_breaks);
    assert_eq!(sheets[0].print.partial_column_breaks, [column_break]);
    let pages = layout::pages(&reopened, &mut TextEngine::default()).unwrap();
    assert_eq!(pages.len(), 2);
    for (page, marker) in pages.iter().zip(["上", "下"]) {
        assert!(
            page.draws
                .iter()
                .any(|draw| matches!(draw, Draw::Glyph(g) if g.unicode == marker))
        );
    }
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.range = "A1:C4".into();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let markers: Vec<String> = pages
        .iter()
        .map(|page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(g) => Some(g.unicode.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(markers, ["左端", "上", "下"]);

    let mut vertical = doc.clone();
    let Content::Sheets(sheets) = &mut vertical.content else {
        panic!()
    };
    sheets[0].print.range = "E1:G4".into();
    sheets[0].print.repeat_rows = "1:1".into();
    sheets[0].print.partial_row_breaks.clear();
    let pages = layout::pages(&vertical, &mut TextEngine::default()).unwrap();
    let markers: Vec<String> = pages
        .iter()
        .map(|page| {
            page.draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Glyph(g) => Some(g.unicode.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(markers, ["甲乙", "甲丙", "乙丁"]);

    use wxele::sheet_edit::{self, Action, Axis};
    let mut shortened = doc.clone();
    let original_content = serde_json::to_vec(&shortened.content).unwrap();
    let error =
        sheet_edit::apply(&mut shortened, 0, Axis::Column, Action::Delete, 2, 1).unwrap_err();
    assert!(error.to_string().contains("XLS の部分改ページ"));
    assert_eq!(
        serde_json::to_vec(&shortened.content).unwrap(),
        original_content
    );
    let converted_path = t.0.join("shortened.xlsx");
    formats::save(&mut shortened, &converted_path).unwrap();
    sheet_edit::apply(&mut shortened, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    formats::save(&mut shortened, &converted_path).unwrap();
    let shortened = formats::open(&converted_path).unwrap();
    let Content::Sheets(shortened_sheets) = &shortened.content else {
        panic!()
    };
    assert_eq!(
        shortened_sheets[0].print.partial_row_breaks[0],
        PartialPageBreak {
            position: 2,
            first: 2,
            last: 2
        }
    );

    let mut at_edge = doc.clone();
    let Content::Sheets(edge_sheets) = &mut at_edge.content else {
        panic!()
    };
    edge_sheets[0].print.column_breaks = vec![255];
    edge_sheets[0].print.partial_column_breaks[0].position = 254;
    let original_content = serde_json::to_vec(&at_edge.content).unwrap();
    let error =
        sheet_edit::apply(&mut at_edge, 0, Axis::Column, Action::Insert, 255, 1).unwrap_err();
    assert!(error.to_string().contains("末尾の改ページ"));
    assert_eq!(
        serde_json::to_vec(&at_edge.content).unwrap(),
        original_content
    );
    let error =
        sheet_edit::apply(&mut at_edge, 0, Axis::Column, Action::Insert, 254, 2).unwrap_err();
    assert!(error.to_string().contains("末尾の改ページ"));
    assert_eq!(
        serde_json::to_vec(&at_edge.content).unwrap(),
        original_content
    );

    sheet_edit::apply(&mut doc, 0, Axis::Row, Action::Insert, 1, 1).unwrap();
    sheet_edit::apply(&mut doc, 0, Axis::Column, Action::Insert, 1, 1).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        panic!()
    };
    assert_eq!(
        sheets[0].print.partial_row_breaks[0],
        PartialPageBreak {
            position: 3,
            first: 3,
            last: 4
        }
    );
    assert_eq!(
        sheets[0].print.partial_column_breaks[0],
        PartialPageBreak {
            position: 6,
            first: 3,
            last: 5
        }
    );
}

#[test]
fn manual_breaks_follow_the_first_row_or_column_of_the_next_page() {
    use wxele::sheet_edit::{self, Action, Axis};

    let temp = Temp::new();
    for extension in ["xls", "xlsx"] {
        for axis in [Axis::Row, Axis::Column] {
            let path = temp.0.join(format!("break-{axis:?}.{extension}"));
            let mut doc = Document::new(Kind::Spreadsheet);
            let breaks = |doc: &Document| {
                let Content::Sheets(sheets) = &doc.content else {
                    panic!()
                };
                let print = &sheets[0].print;
                let (whole, partial) = match axis {
                    Axis::Row => (&print.row_breaks, &print.partial_row_breaks),
                    Axis::Column => (&print.column_breaks, &print.partial_column_breaks),
                };
                (whole.clone(), partial.clone())
            };
            let span = |position| PartialPageBreak {
                position,
                first: 2,
                last: 3,
            };
            let Content::Sheets(sheets) = &mut doc.content else {
                panic!()
            };
            let print = &mut sheets[0].print;
            match axis {
                Axis::Row => {
                    print.row_breaks = vec![2];
                    print.partial_row_breaks = vec![span(4)];
                }
                Axis::Column => {
                    print.column_breaks = vec![2];
                    print.partial_column_breaks = vec![span(4)];
                }
            }
            formats::save(&mut doc, &path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            sheet_edit::apply(&mut doc, 0, axis, Action::Insert, 3, 1).unwrap();
            assert_eq!(breaks(&doc), (vec![3], vec![span(5)]));
            sheet_edit::apply(&mut doc, 0, axis, Action::Insert, 6, 1).unwrap();
            assert_eq!(breaks(&doc), (vec![3], vec![span(6)]));
            sheet_edit::apply(&mut doc, 0, axis, Action::Delete, 3, 1).unwrap();
            assert_eq!(breaks(&doc), (vec![2], vec![span(5)]));
            formats::save(&mut doc, &path).unwrap();
            let mut doc = formats::open(&path).unwrap();
            assert_eq!(breaks(&doc), (vec![2], vec![span(5)]));
            sheet_edit::apply(&mut doc, 0, axis, Action::Delete, 6, 1).unwrap();
            assert_eq!(breaks(&doc), (vec![2], vec![]));
            sheet_edit::apply(&mut doc, 0, axis, Action::Delete, 1, 2).unwrap();
            assert_eq!(breaks(&doc), (vec![], vec![]));
            formats::save(&mut doc, &path).unwrap();
            assert_eq!(breaks(&formats::open(&path).unwrap()), (vec![], vec![]));
        }
    }
}

#[test]
fn xls_whole_breaks_keep_legacy_sheet_dimensions_on_xlsx_conversion() {
    let temp = Temp::new();
    let xls = temp.0.join("whole.xls");
    let xlsx = temp.0.join("whole.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.row_breaks.push(2);
    sheets[0].print.column_breaks.push(3);
    formats::save(&mut doc, &xls).unwrap();
    let mut doc = formats::open(&xls).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].print.partial_row_breaks.push(PartialPageBreak {
        position: 2,
        first: 255,
        last: 260,
    });
    formats::save(&mut doc, &xlsx).unwrap();
    let doc = formats::open(&xlsx).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    let print = &sheets[0].print;
    assert!(print.row_breaks.is_empty() && print.column_breaks.is_empty());
    assert_eq!(
        print.partial_row_breaks,
        [PartialPageBreak {
            position: 2,
            first: 1,
            last: 260
        }]
    );
    let worksheet = formats::Package::read(&xlsx)
        .unwrap()
        .get(sheets[0].source_part.as_deref().unwrap())
        .unwrap();
    let source_intervals: Vec<_> = worksheet
        .child("rowBreaks")
        .unwrap()
        .elements()
        .map(|entry| (entry.attr("id"), entry.attr("min"), entry.attr("max")))
        .collect();
    assert_eq!(
        source_intervals,
        [
            (Some("2"), Some("0"), Some("255")),
            (Some("2"), Some("256"), Some("259"))
        ]
    );
    assert_eq!(
        print.partial_column_breaks,
        [PartialPageBreak {
            position: 3,
            first: 1,
            last: 65_536
        }]
    );
}

#[test]
fn xls_manual_breaks_roundtrip_and_control_actual_page_boundaries() {
    let t = Temp::new();
    let path = t.0.join("manual-breaks.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].print.fit_width = false;
        s[0].print.row_breaks = vec![3, 2, 2];
        s[0].print.column_breaks = vec![1];
        for r in 1..=4 {
            for c in 1..=2 {
                s[0].cells.insert(
                    address(r, c),
                    Cell {
                        input: format!("R{r}C{c}"),
                        ..Default::default()
                    },
                );
            }
        }
    }
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].print.row_breaks, [2, 3]);
        assert_eq!(s[0].print.column_breaks, [1]);
        let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
        assert_eq!(pages.len(), 6);
        let texts: Vec<String> = pages
            .iter()
            .map(|p| {
                p.draws
                    .iter()
                    .filter_map(|item| {
                        if let Draw::Glyph(g) = item {
                            Some(g.unicode.as_str())
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .collect();
        assert!(texts[0].contains("R1C1"));
        assert!(!texts[0].contains("R3C1"));
        assert!(texts[1].contains("R3C1"));
        assert!(texts[2].contains("R4C1"));
    }
    if let Content::Sheets(s) = &mut d.content {
        s[0].print.fit_width = true;
        s[0].print.fit_pages = Some([1, 1]);
    }
    formats::save(&mut d, &path).unwrap();
    d = formats::open(&path).unwrap();
    assert_eq!(
        layout::pages(&d, &mut TextEngine::default()).unwrap().len(),
        1
    );
    if let Content::Sheets(s) = &mut d.content {
        s[0].print.fit_width = false;
    }
    assert_eq!(
        layout::pages(&d, &mut TextEngine::default()).unwrap().len(),
        6
    );
}

#[test]
fn xls_biff_break_records_use_first_row_or_column_after_the_break() {
    let t = Temp::new();
    let path = t.0.join("raw-breaks.xls");
    // BIFF indices are zero based: 2 means the first row below is row 3;
    // the model stores the one-based row preceding the break, also 2.
    xls_with_print_records(
        &path,
        &[
            (0x1b, vec![1, 0, 2, 0, 0, 0, 255, 0]),
            (0x1a, vec![1, 0, 1, 0, 0, 0, 255, 255]),
        ],
    );
    let d = formats::open(&path).unwrap();
    let Content::Sheets(s) = d.content else {
        panic!()
    };
    assert_eq!(s[0].print.row_breaks, [2]);
    assert_eq!(s[0].print.column_breaks, [1]);
    xls_with_print_records(&path, &[(0x1b, vec![1, 0, 2, 0, 1, 0, 255, 0])]);
    let Content::Sheets(s) = formats::open(&path).unwrap().content else {
        panic!()
    };
    assert_eq!(
        s[0].print.partial_row_breaks,
        [PartialPageBreak {
            position: 2,
            first: 2,
            last: 256
        }]
    );
    for bad in [
        (0x1b, vec![2, 0, 2, 0, 0, 0, 255, 0]),
        (0x1b, vec![1, 0, 2, 0, 1, 0, 1, 0]),
        (0x1a, vec![1, 0, 0, 1, 0, 0, 255, 255]),
        (0x1b, vec![2, 0, 3, 0, 0, 0, 255, 0, 2, 0, 0, 0, 255, 0]),
    ] {
        let vertical = bad.0 == 0x1a;
        let valid = if vertical {
            (0x1b, vec![1, 0, 2, 0, 0, 0, 255, 0])
        } else {
            (0x1a, vec![1, 0, 1, 0, 0, 0, 255, 255])
        };
        xls_with_print_records(&path, &[bad, valid]);
        let doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        let print = &sheets[0].print;
        if vertical {
            assert!(print.column_breaks.is_empty() && print.partial_column_breaks.is_empty());
            assert_eq!(print.row_breaks, [2]);
        } else {
            assert!(print.row_breaks.is_empty() && print.partial_row_breaks.is_empty());
            assert_eq!(print.column_breaks, [1]);
        }
        let axis = if vertical { "列" } else { "行" };
        assert!(doc.warnings.iter().any(|warning| {
            warning.contains(&sheets[0].name)
                && warning.contains(&format!("{axis}の改ページを読み込めません"))
        }));
    }
}

#[test]
fn xls_invalid_print_values_can_be_resaved() {
    let temp = Temp::new();
    let source = temp.0.join("invalid-scale.xls");
    let output = temp.0.join("fixed-scale.xls");
    let mut setup = biff_setup(2);
    setup[2..4].copy_from_slice(&401u16.to_le_bytes());
    setup[6..8].copy_from_slice(&32768u16.to_le_bytes());
    setup[16..24].copy_from_slice(&49f64.to_le_bytes());
    xls_with_print_records(
        &source,
        &[(0x26, f64::NAN.to_le_bytes().to_vec()), (0xa1, setup)],
    );
    let mut doc = formats::open(&source).unwrap();
    assert!(doc.warnings.iter().any(|warning| warning.contains("401%")));
    assert!(doc.warnings.iter().any(|warning| warning.contains("32768")));
    assert_eq!(
        doc.warnings
            .iter()
            .filter(|warning| warning.contains("不正な印刷余白"))
            .count(),
        2
    );
    assert_eq!(
        layout::pages(&doc, &mut TextEngine::default())
            .unwrap()
            .len(),
        1
    );
    formats::save(&mut doc, &output).unwrap();
    let reopened = formats::open(&output).unwrap();
    let Content::Sheets(sheets) = reopened.content else {
        panic!()
    };
    assert_eq!(sheets[0].print.scale, 1.);
    assert_eq!(sheets[0].print.fit_pages, Some([1, 3]));
    let margins = sheets[0].print.page_margins();
    assert_eq!(
        [margins.left, margins.header, margins.footer],
        [50.4, 36., 18.]
    );
}

#[test]
fn xls_sheet_print_settings_are_not_replaced_by_chart_or_custom_view_settings() {
    let t = Temp::new();
    let path = t.0.join("view-settings.xls");
    let valid = vec![
        (0x26, 0.25f64.to_le_bytes().to_vec()),
        (0x809, vec![0, 6, 0x20, 0]), // embedded chart substream
        (0x26, 2f64.to_le_bytes().to_vec()),
        (0x0a, vec![]),
        (0x1aa, vec![0; 64]),
        (0x26, 3f64.to_le_bytes().to_vec()),
        (0x1ab, vec![]),
        (0x27, 0.75f64.to_le_bytes().to_vec()),
    ];
    xls_with_print_records(&path, &valid);
    let d = formats::open(&path).unwrap();
    let Content::Sheets(s) = d.content else {
        panic!()
    };
    assert_eq!(s[0].print.page_margins().left, 18.);
    assert_eq!(s[0].print.page_margins().right, 54.);
    for records in [vec![(0x1aa, vec![0; 64])], vec![(0x1ab, vec![])]] {
        xls_with_print_records(&path, &records);
        assert!(formats::open(&path).is_err());
    }
}

#[test]
fn xls_object_display_modes_survive_resave_and_xlsx_conversion() {
    let temp = Temp::new();
    let legacy = temp.0.join("objects.xls");
    let modern = temp.0.join("objects.xlsx");
    let mut document = Document::new(Kind::Spreadsheet);
    for (mode, xml_value) in [
        (SheetObjectDisplay::Hidden, "none"),
        (SheetObjectDisplay::Placeholders, "placeholders"),
        (SheetObjectDisplay::All, "all"),
    ] {
        document.sheet_object_display = mode;
        formats::save(&mut document, &legacy).unwrap();
        document = formats::open(&legacy).unwrap();
        assert_eq!(document.sheet_object_display, mode);
        let mut converted = document.clone();
        formats::save(&mut converted, &modern).unwrap();
        assert_eq!(formats::open(&modern).unwrap().sheet_object_display, mode);
        let book = Package::read(&modern)
            .unwrap()
            .get("xl/workbook.xml")
            .unwrap();
        assert_eq!(
            book.child("workbookPr")
                .and_then(|properties| properties.attr("showObjects"))
                .unwrap_or("all"),
            xml_value
        );
    }
}

#[test]
fn xls_r1c1_print_headings_import_and_survive_xls_and_xlsx_saves() {
    let t = Temp::new();
    let source = t.0.join("numeric-headings-source.xls");
    xls_with_print_records(&source, &[(0x0f, vec![0, 0]), (0x2a, vec![1, 0])]);
    let mut doc = formats::open(&source).unwrap();
    assert!(doc.r1c1_headings);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.range = "B10:D11".into();
    sheet.hidden_columns.insert(3);
    for (file, expected) in [("saved.xls", "101124"), ("saved.xlsx", "101124")] {
        let path = t.0.join(file);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        assert!(doc.r1c1_headings);
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        let labels: String = pages[0]
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, expected);
    }
    xls_with_print_records(&source, &[(0x0f, vec![2, 0])]);
    assert!(formats::open(&source).is_err());
}

#[test]
fn xls_keeps_automatic_printer_settings_when_setup_values_can_be_omitted() {
    let temp = Temp::new();
    let path = temp.0.join("automatic-paper.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let mut scaled = Sheet::new("倍率指定");
    sheets[0].print.paper = "Letter".into();
    sheets[0].print.automatic_paper = true;
    scaled.print = sheets[0].print.clone();
    scaled.print.scale = 0.75;
    sheets.push(scaled);
    formats::save(&mut doc, &path).unwrap();
    for document in [&doc, &formats::open(&path).unwrap()] {
        let Content::Sheets(sheets) = &document.content else {
            unreachable!()
        };
        assert!(sheets[0].print.automatic_paper);
        assert_eq!(sheets[0].print.size(), (612., 792.));
        assert!(!sheets[1].print.automatic_paper);
        assert_eq!(sheets[1].print.scale, 0.75);
    }

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let print = &mut sheets[0].print;
    print.automatic_paper = true;
    print.paper = "B5 (JIS)".into();
    print.landscape = true;
    print.print_dpi = [Some(600), Some(300)];
    print.copies = 4;
    let custom_size = [182. * 72. / 25.4, 3200. * 72. / 254.];
    let mut longer = Sheet::new("B5 延長");
    longer.print = print.clone();
    longer.print.custom_paper = Some(custom_size);
    let vendor_size = [1900. * 72. / 254., 3100. * 72. / 254.];
    let mut vendor = Sheet::new("プリンター固有");
    vendor.print = print.clone();
    vendor.print.paper = "OOXML:256".into();
    vendor.print.custom_paper = Some(vendor_size);
    sheets.push(longer);
    sheets.push(vendor);
    for extension in ["xls", "xlsx", "xls"] {
        let path = temp.0.join(format!("automatic-standard.{extension}"));
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        assert_eq!(sheets.len(), 3);
        for (sheet, (paper, dimensions)) in sheets.iter().zip([
            ("B5 (JIS)", None),
            ("B5 (JIS)", Some(custom_size)),
            ("OOXML:256", Some(vendor_size)),
        ]) {
            let print = &sheet.print;
            assert!(print.automatic_paper);
            assert_eq!(print.paper, paper);
            assert!(print.landscape);
            assert_eq!(print.print_dpi, [Some(600), Some(300)]);
            assert_eq!(print.copies, 4);
            assert_eq!(print.custom_paper, dimensions);
        }
    }
}

#[test]
fn xls_print_records_follow_the_biff_globals_and_pagesetup_order() {
    use std::io::Read;
    let t = Temp::new();
    let path = t.0.join("record-order.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].print.row_breaks = vec![3];
        s[0].print.column_breaks = vec![2];
    }
    formats::save(&mut d, &path).unwrap();
    let mut c = cfb::open(&path).unwrap();
    let mut b = vec![];
    c.open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut b)
        .unwrap();
    let mut pos = 0;
    let mut sheet = false;
    let mut ids = vec![];
    while pos < b.len() {
        let id = u16::from_le_bytes(b[pos..pos + 2].try_into().unwrap());
        let len = u16::from_le_bytes(b[pos + 2..pos + 4].try_into().unwrap()) as usize;
        if id == 0x809 && b[pos + 6..pos + 8] == [16, 0] {
            sheet = true;
        }
        if sheet {
            ids.push(id);
            if id == 0x82 {
                assert_eq!(&b[pos + 4..pos + 4 + len], &[1, 0]);
            }
        }
        pos += 4 + len;
    }
    // MS-XLS Common Productions: relevant GLOBALS records precede PAGESETUP.
    // PAGESETUP is Header Footer HCenter VCenter margins Setup.
    let expected = [
        0x0f, 0x2a, 0x2b, 0x82, 0x80, 0x81, 0x1b, 0x1a, 0x14, 0x15, 0x83, 0x84, 0x26, 0x27, 0x28,
        0x29, 0xa1,
    ];
    let relevant: Vec<_> = ids.into_iter().filter(|id| expected.contains(id)).collect();
    assert_eq!(relevant, expected);
}

#[test]
fn xls_shared_strings_continue_across_records_without_losing_unicode() {
    use calamine::Reader;
    use std::io::Read;
    let t = Temp::new();
    let path = t.0.join("sst-long.xls");
    let mut values = vec![
        String::new(),
        "日本語 中文 한국어 Tiếng Việt e\u{301} 🦀".into(),
    ];
    for n in [
        4103, 4104, 4105, 4106, 4107, 4108, 4109, 4110, 4111, 8219, 8220, 16382, 32765,
    ] {
        values.push(format!("{}🦀", "文".repeat(n)));
    }
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s.push(Sheet::new("共有 🦀"));
        for sheet in s {
            for (i, text) in values.iter().enumerate() {
                sheet.cells.insert(
                    address(i as u32 + 1, 1),
                    Cell {
                        input: if text.is_empty() {
                            "'".into()
                        } else {
                            text.clone()
                        },
                        ..Default::default()
                    },
                );
            }
        }
    }
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let container = std::fs::read(&path).unwrap();
        assert_eq!(u16::from_le_bytes(container[26..28].try_into().unwrap()), 3);
        let mut independent = calamine::open_workbook_auto(&path).unwrap();
        for name in ["Sheet1", "共有 🦀"] {
            let range = independent.worksheet_range(name).unwrap();
            for (i, text) in values.iter().enumerate() {
                assert_eq!(range.get_value((i as u32, 0)).unwrap().to_string(), *text);
            }
        }
        d = formats::open(&path).unwrap();
    }
    let mut source = cfb::open(&path).unwrap();
    let mut bytes = vec![];
    source
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let mut at = 0;
    let mut counts = None;
    let mut continuations = 0;
    let mut labels = 0;
    while at < bytes.len() {
        let id = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        let len = u16::from_le_bytes(bytes[at + 2..at + 4].try_into().unwrap()) as usize;
        assert!(len <= 8224);
        assert_ne!(id, 0x204, "BIFF8 strings must use LabelSst");
        if id == 0xfc {
            counts = Some((
                u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()),
                u32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap()),
            ));
        }
        if id == 0x3c {
            continuations += 1;
        }
        if id == 0xfd {
            labels += 1;
            assert_eq!(len, 10);
        }
        at += 4 + len;
    }
    assert_eq!(
        counts,
        Some(((values.len() * 2) as u32, values.len() as u32))
    );
    assert_eq!(labels, values.len() * 2);
    assert!(continuations > 10);
}
#[test]
fn xls_excessive_utf16_cell_length_does_not_overwrite_a_valid_workbook() {
    let t = Temp::new();
    let path = t.0.join("sst-limit.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.insert(
            "A1".into(),
            Cell {
                input: "🦀".repeat(16384),
                ..Default::default()
            },
        );
    }
    assert!(formats::save(&mut d, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn xls_row_geometry_survives_save_and_preserves_print_positions() {
    let t = Temp::new();
    let path = t.0.join("row-geometry.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].print.fit_width = false;
        s[0].default_row_height = 18.25;
        s[0].heights.insert(1, 40.75);
        s[0].heights.insert(2, 66.5);
        s[0].heights.insert(8, 99.95);
        s[0].hidden_rows.insert(2);
        for r in 1..=40 {
            s[0].cells.insert(
                address(r, 1),
                Cell {
                    input: format!("行{r:02}"),
                    ..Default::default()
                },
            );
        }
    }
    let glyphs = |d: &Document| {
        let pages = layout::pages(d, &mut TextEngine::default()).unwrap();
        let positions: Vec<_> = pages
            .iter()
            .flat_map(|p| {
                p.draws.iter().filter_map(|item| {
                    if let Draw::Glyph(g) = item {
                        Some((g.unicode.clone(), g.x, g.y))
                    } else {
                        None
                    }
                })
            })
            .collect();
        (pages.len(), positions)
    };
    d.recalculate();
    let baseline = glyphs(&d);
    assert!(baseline.0 > 1);
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].default_row_height, 18.25);
        assert_eq!(s[0].heights[&2], 66.5);
        assert_eq!(s[0].row_height(2), 0.);
        assert_eq!(s[0].row_height(8), 99.95);
        let actual = glyphs(&d);
        assert_eq!(actual.0, baseline.0);
        assert_eq!(actual.1.len(), baseline.1.len());
        for ((a, x, y), (b, u, v)) in actual.1.iter().zip(&baseline.1) {
            assert_eq!(a, b);
            assert!((x - u).abs() < 0.001 && (y - v).abs() < 0.001);
        }
    }
    if let Content::Sheets(s) = &mut d.content {
        s[0].hidden_rows.remove(&2);
        assert_eq!(s[0].row_height(2), 66.5);
    }
}
#[test]
fn xls_rows_with_inherited_heights_follow_default_changes_after_reopening() {
    let temp = Temp::new();
    let path = temp.0.join("inherited-row-heights.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.default_row_height = 18.25;
    sheet.heights.insert(2, 18.25);
    sheet.heights.insert(4, 40.);
    sheet.automatic_row_heights.insert(4, 40.);
    sheet.hidden_rows.insert(3);
    sheet.ensure_cell(1, 1).input = "既定".into();
    sheet.ensure_cell(2, 1).input = "固定".into();
    sheet.ensure_cell(3, 1).input = "非表示".into();
    formats::save(&mut doc, &path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    assert_eq!(sheet.heights.keys().copied().collect::<Vec<_>>(), [2, 4]);
    assert_eq!(sheet.automatic_row_heights[&4], 40.);
    sheet.default_row_height = 25.5;
    sheet.hidden_rows.remove(&3);
    formats::save(&mut reopened, &path).unwrap();
    let restored = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &restored.content else {
        panic!()
    };
    assert_eq!(
        (1..=3)
            .map(|row| sheets[0].row_height(row))
            .collect::<Vec<_>>(),
        [25.5, 18.25, 25.5]
    );
    assert_eq!(sheets[0].row_y(4), 69.25);
    assert_eq!(sheets[0].automatic_row_heights[&4], 40.);
}

#[test]
fn xls_invalid_row_dimensions_do_not_replace_existing_workbook() {
    let t = Temp::new();
    let path = t.0.join("row-protection.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    for (row, height) in [(1, f32::NAN), (2, -1.), (3, 500.), (65537, 20.)] {
        let mut invalid = d.clone();
        if let Content::Sheets(s) = &mut invalid.content {
            s[0].heights.insert(row, height);
        }
        assert!(formats::save(&mut invalid, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn xlsx_rich_cell_formats_print_from_inline_and_shared_strings() {
    let temp = Temp::new();
    let path = temp.0.join("rich-cell.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    for row in 1..=2 {
        sheets[0].ensure_cell(row, 1).input = "文字".into();
    }
    sheets[0].widths.insert(1, 180.);
    sheets[0].heights.insert(1, 30.);
    sheets[0].heights.insert(2, 30.);
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let part = "xl/worksheets/wxele-sheet1.xml";
    let mut root = package.get(part).unwrap();
    let rows = root.child_mut("sheetData").unwrap();
    let rich = |base, styled| {
        format!(
            r#"<r><t>{base}</t></r><r><rPr><b/><sz val="18"/><color rgb="FF124678"/></rPr><t>{styled}</t></r>"#
        )
    };
    let inline = rows.elements_mut().next().unwrap().child_mut("c").unwrap();
    let mut contents = inline.new_child("is");
    let mut first = contents.new_child("r");
    first.push(first.value_child("t", "🦀か\u{3099}"));
    contents.push(first);
    let mut second = contents.new_child("r");
    let mut properties = second.new_child("rPr");
    properties.push(properties.new_child("b"));
    properties.push(properties.new_child("sz").with("val", "18"));
    properties.push(properties.new_child("color").with("rgb", "FF124678"));
    second.push(properties);
    second.push(second.value_child("t", "日"));
    contents.push(second);
    inline.remove("is");
    inline.push(contents);
    let shared = rows.elements_mut().nth(1).unwrap().child_mut("c").unwrap();
    shared.set("t", "s");
    shared.set("ph", "1");
    shared.remove("is");
    shared.push(shared.value_child("v", "0"));
    package.put(part, &root);
    package.parts.insert("xl/sharedStrings.xml".into(), format!(
        r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si>{}<rPh sb="0" eb="2"><t>ごほん</t></rPh></si></sst>"#, rich("語", "本")
    ).into_bytes());
    let rels = "xl/_rels/workbook.xml.rels";
    let mut relations = package.get(rels).unwrap();
    relations.push(
        relations
            .new_child("Relationship")
            .with("Id", "richShared")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings",
            )
            .with("Target", "sharedStrings.xml"),
    );
    package.put(rels, &relations);
    formats::add_type(
        &mut package,
        "xl/sharedStrings.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
    )
    .unwrap();
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    for _ in 0..2 {
        let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
        for character in ["日", "本"] {
            assert!(pages[0].draws.iter().any(|draw| matches!(draw,
                layout::Draw::Glyph(glyph) if glyph.unicode == character
                    && glyph.color == [0x12, 0x46, 0x78] && glyph.size == 18.
                    && glyph.weight == cosmic_text::Weight::BOLD)));
        }
        let glyph = |character| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph),
                    _ => None,
                })
                .unwrap()
        };
        assert!(glyph("ご").y < glyph("本").y);
        assert!(glyph("語").size < glyph("本").size);
        assert!(glyph("ご").x >= glyph("語").x - 1.);
        formats::save(&mut doc, &path).unwrap();
        doc = formats::open(&path).unwrap();
    }
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].widths.insert(1, 27.);
    let cell = sheets[0].ensure_cell(1, 1);
    cell.style.text_rotation = 45;
    cell.style.shrink_to_fit = true;
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph = pages[0]
        .draws
        .iter()
        .find_map(|draw| match draw {
            layout::Draw::Glyph(glyph) if glyph.unicode == "日" => Some(glyph),
            _ => None,
        })
        .unwrap();
    assert_eq!(glyph.color, [0x12, 0x46, 0x78]);
    assert_eq!(glyph.weight, cosmic_text::Weight::BOLD);
    assert_eq!(glyph.rotation.abs(), 45.);
    assert!(glyph.size < 18., "size = {}", glyph.size);
    let mut doc = doc;
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].heights.insert(1, 100.);
    sheets[0].heights.insert(2, 100.);
    sheets[0].widths.insert(1, 60.);
    let cell = sheets[0].ensure_cell(1, 1);
    cell.style.text_rotation = 255;
    cell.style.shrink_to_fit = false;
    sheets[0].ensure_cell(2, 1).style.text_rotation = 255;
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    let glyph = |character| {
        pages[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                layout::Draw::Glyph(glyph) if glyph.unicode == character => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    assert!(glyph("🦀").y < glyph("か\u{3099}").y);
    assert!(glyph("か\u{3099}").y < glyph("日").y);
    assert_eq!(glyph("日").rotation, 0.);
    assert_eq!(glyph("日").size, 18.);
    assert_eq!(glyph("日").color, [0x12, 0x46, 0x78]);
    assert_eq!(glyph("本").size, 18.);
    assert_eq!(glyph("本").color, [0x12, 0x46, 0x78]);
    assert!(glyph("語").size < glyph("本").size);
    assert!(glyph("ご").x > glyph("語").x.max(glyph("本").x));
    assert!(glyph("ご").y < glyph("ん").y);
    assert!(glyph("語").y - 8. < glyph("ご").y && glyph("ん").y < glyph("本").y + 8.);
    let mut conditional = doc.clone();
    let Content::Sheets(sheets) = &mut conditional.content else {
        unreachable!()
    };
    sheets[0].conditional_rules.push(ConditionalRule {
        range: "A1".into(),
        kind: "expression".into(),
        formulas: vec!["1=1".into()],
        format: DifferentialStyle {
            color: Some([171, 40, 22]),
            bold: Some(false),
            ..Default::default()
        },
        ..Default::default()
    });
    conditional.recalculate();
    let pages = layout::pages(&conditional, &mut TextEngine::default()).unwrap();
    assert!(pages[0].draws.iter().any(|draw| matches!(
        draw, Draw::Glyph(glyph) if glyph.unicode == "日" && glyph.color == [171, 40, 22]
            && glyph.size == 18. && glyph.weight == cosmic_text::Weight::NORMAL
    )));
    let mut monochrome = conditional;
    let Content::Sheets(sheets) = &mut monochrome.content else {
        unreachable!()
    };
    sheets[0].print.black_and_white = true;
    let pages = layout::pages(&monochrome, &mut TextEngine::default()).unwrap();
    for character in ["日", "本", "ご"] {
        assert!(pages[0].draws.iter().any(|draw| matches!(
            draw, Draw::Glyph(glyph) if glyph.unicode == character && glyph.color == [0; 3]
        )));
    }
    use wxele::sheet_clipboard::CopyBuffer;
    let copy = CopyBuffer::copy(&doc, 0, (1, 1, 2, 1)).unwrap();
    let mut pasted_doc = Document::new(Kind::Spreadsheet);
    copy.paste(&mut pasted_doc, 0, (1, 2), false).unwrap();
    let pasted_path = temp.0.join("pasted-rich.xlsx");
    formats::save(&mut pasted_doc, &pasted_path).unwrap();
    let mut pasted_doc = formats::open(&pasted_path).unwrap();
    let Content::Sheets(sheets) = &mut pasted_doc.content else {
        unreachable!()
    };
    assert_eq!(
        sheets[0].cells["B1"].rich_text_runs[0].color,
        Some([0x12, 0x46, 0x78])
    );
    assert_eq!(sheets[0].cells["B2"].rich_text_runs[0].size, Some(18.));
    assert_eq!(
        sheets[0].cells["B2"].phonetic_text.as_deref(),
        Some("ごほん")
    );
    let input = sheets[0].cells["B1"].input.clone();
    sheets[0].ensure_cell(1, 3).input = input;
    let plain = CopyBuffer::copy(&pasted_doc, 0, (1, 3, 1, 3)).unwrap();
    plain.paste(&mut pasted_doc, 0, (1, 2), true).unwrap();
    formats::save(&mut pasted_doc, &pasted_path).unwrap();
    let pasted_doc = formats::open(&pasted_path).unwrap();
    let Content::Sheets(sheets) = &pasted_doc.content else {
        unreachable!()
    };
    assert!(sheets[0].cells["B1"].rich_text_runs.is_empty());
    assert_eq!(sheets[0].cells["B2"].rich_text_runs[0].size, Some(18.));
}

#[test]
fn xlsx_theme_cell_font_survives_bold_and_can_be_explicitly_replaced() {
    let temp = Temp::new();
    let path = temp.0.join("theme-cell-font.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "テーマ".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let mut styles = package.get("xl/styles.xml").unwrap();
    for font in styles.child_mut("fonts").unwrap().elements_mut() {
        font.remove("scheme");
        font.push(font.new_child("scheme").with("val", "minor"));
    }
    package.put("xl/styles.xml", &styles);
    package.parts.insert("xl/theme/theme1.xml".into(), br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme><a:minorFont><a:latin typeface="Arial"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#.to_vec());
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    assert_eq!(cell.style.font, "Arial");
    cell.style.bold = true;
    formats::save(&mut doc, &path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    assert_eq!(cell.style.font, "Arial");
    assert!(cell.style.bold);
    let package = Package::read(&path).unwrap();
    let styles = package.get("xl/styles.xml").unwrap();
    let active_font = |doc_style: &str| {
        let id: usize = doc_style.parse().unwrap();
        let xf = styles.child("cellXfs").unwrap().elements().nth(id).unwrap();
        let id = xf.attr("fontId").unwrap().parse().unwrap();
        styles.child("fonts").unwrap().elements().nth(id).unwrap()
    };
    assert_eq!(
        active_font(cell.source_style.as_deref().unwrap())
            .child("scheme")
            .unwrap()
            .attr("val"),
        Some("minor")
    );
    cell.style.font = "Courier New".into();
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &doc.content else {
        unreachable!()
    };
    assert_eq!(sheets[0].cells["A1"].style.font, "Courier New");
}

#[test]
fn xlsx_stored_column_width_counts_padding_once_in_print_geometry() {
    let temp = Temp::new();
    let path = temp.0.join("stored-column-width.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].widths.insert(1, 45.75);
    sheets[0].ensure_cell(1, 1).input = "甲".into();
    sheets[0].ensure_cell(1, 2).input = "乙".into();
    formats::save(&mut doc, &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    let sheet = "xl/worksheets/wxele-sheet1.xml";
    let mut xml = package.get(sheet).unwrap();
    xml.child_mut("cols")
        .unwrap()
        .child_mut("col")
        .unwrap()
        .set("width", "8.7109375");
    package.put(sheet, &xml);
    package.write(&path).unwrap();
    let mut doc = formats::open(&path).unwrap();
    let spacing = |doc: &Document| {
        let pages = layout::pages(doc, &mut TextEngine::default()).unwrap();
        let find = |text| {
            pages[0]
                .draws
                .iter()
                .find_map(|draw| match draw {
                    layout::Draw::Glyph(glyph) if glyph.unicode == text => Some(glyph.x),
                    _ => None,
                })
                .unwrap()
        };
        find("乙") - find("甲")
    };
    assert!((spacing(&doc) - 45.75).abs() < 0.03);
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let xml = package.get(sheet).unwrap();
    assert_eq!(
        xml.child("cols")
            .unwrap()
            .child("col")
            .unwrap()
            .attr("width"),
        Some("8.7109375")
    );
    let mut doc = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].widths.insert(1, 52.5);
    formats::save(&mut doc, &path).unwrap();
    let package = Package::read(&path).unwrap();
    let xml = package.get(sheet).unwrap();
    assert_eq!(
        xml.child("cols")
            .unwrap()
            .child("col")
            .unwrap()
            .attr("width"),
        Some("10")
    );
    assert!((spacing(&formats::open(&path).unwrap()) - 52.5).abs() < 0.03);
}

#[test]
fn xls_column_widths_and_hidden_columns_preserve_horizontal_print_positions() {
    let t = Temp::new();
    let path = t.0.join("column-geometry.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        let s = &mut s[0];
        s.print.fit_width = false;
        s.default_column_width = 66.75;
        s.widths.insert(1, 87.75);
        s.widths.insert(2, 108.75);
        s.widths.insert(3, 0.);
        s.widths.insert(7, 45.75);
        s.hidden_columns.insert(2);
        for c in 1..=12 {
            s.cells.insert(
                address(1, c),
                Cell {
                    input: format!("列{c:02}"),
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let positions = |d: &Document| {
        let pages = layout::pages(d, &mut TextEngine::default()).unwrap();
        let glyphs: Vec<_> = pages
            .iter()
            .flat_map(|p| {
                p.draws.iter().filter_map(|draw| {
                    if let Draw::Glyph(g) = draw {
                        Some((g.unicode.clone(), g.x, g.y))
                    } else {
                        None
                    }
                })
            })
            .collect();
        (pages.len(), glyphs)
    };
    let expected = positions(&d);
    assert!(expected.0 > 1);
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].column_width(2), 0.);
        assert_eq!(s[0].widths[&2], 108.75);
        assert_eq!(s[0].column_width(3), 0.);
        assert!(!s[0].hidden_columns.contains(&3));
        assert_eq!(s[0].column_width(1), 87.75);
        assert_eq!(s[0].column_width(7), 45.75);
        assert_eq!(s[0].column_width(12), 66.75);
        let actual = positions(&d);
        assert_eq!(actual.0, expected.0);
        assert_eq!(actual.1.len(), expected.1.len());
        for ((a, x, y), (b, u, v)) in actual.1.iter().zip(&expected.1) {
            assert_eq!(a, b);
            assert!((x - u).abs() < 0.001 && (y - v).abs() < 0.001);
        }
    }
    if let Content::Sheets(s) = &mut d.content {
        s[0].hidden_columns.remove(&2);
        assert_eq!(s[0].column_width(2), 108.75);
    }
}

#[test]
fn xls_fractional_default_width_stays_inherited_after_reopening() {
    let temp = Temp::new();
    let path = temp.0.join("fractional-standard-width.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.default_column_width = 67.078125;
    sheet.column_styles.insert(
        2,
        Style {
            bold: true,
            ..Style::default()
        },
    );
    sheet.hidden_columns.insert(3);
    sheet.widths.insert(4, sheet.default_column_width);
    formats::save(&mut doc, &path).unwrap();

    let mut reopened = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &mut reopened.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    assert_eq!(sheet.default_column_width, 67.078125);
    assert!(sheet.column_styles[&2].bold);
    assert_eq!(sheet.column_width(3), 0.);
    assert_eq!(sheet.widths.keys().copied().collect::<Vec<_>>(), [4]);
    sheet.default_column_width = 72.328125;
    sheet.hidden_columns.remove(&3);
    formats::save(&mut reopened, &path).unwrap();
    let restored = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = &restored.content else {
        panic!()
    };
    let sheet = &sheets[0];
    assert_eq!(
        (1..=4)
            .map(|col| sheet.column_width(col))
            .collect::<Vec<_>>(),
        [72.328125, 72.328125, 72.328125, 67.078125,]
    );
}

#[test]
fn xls_column_ranges_import_from_biff_and_invalid_widths_do_not_overwrite() {
    let t = Temp::new();
    let path = t.0.join("raw-columns.xls");
    let mut b = vec![];
    for n in [2u16, 4, 4096, 0, 3, 0] {
        b.extend(n.to_le_bytes());
    }
    let trailing = [254u16, 256, 4096, 0, 3, 0]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    xls_with_print_records(&path, &[(0x7d, b), (0x7d, trailing)]);
    let mut d = formats::open(&path).unwrap();
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    for col in [3, 4, 5, 255, 256] {
        assert_eq!(s[0].widths[&col], 87.75);
        assert_eq!(s[0].column_width(col), 0.);
    }
    assert!(!s[0].widths.contains_key(&257));
    assert!(!s[0].column_styles.contains_key(&257));
    let original = std::fs::read(&path).unwrap();
    for (col, width) in [(1, f32::NAN), (2, -1.), (3, 2000.), (257, 30.)] {
        if let Content::Sheets(s) = &mut d.content {
            s[0].widths.clear();
            s[0].widths.insert(col, width);
        }
        assert!(formats::save(&mut d, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn xls_merged_cells_roundtrip_through_multiple_records_and_independent_reader() {
    let t = Temp::new();
    let path = t.0.join("merged-cells.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].merges.push("A1:C2".into());
        s[0].cells.insert(
            "A1".into(),
            Cell {
                input: "結合見出し 日本語 🦀".into(),
                ..Default::default()
            },
        );
        for r in 4..1031 {
            s[0].merges.push(format!("D{r}:E{r}"));
        }
    }
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let independent: calamine::Xls<_> = calamine::open_workbook(&path).unwrap();
        let merges = independent.merge_cells_by_sheet_name("Sheet1").unwrap();
        assert_eq!(merges.len(), 1028);
        assert_eq!(merges[0].start, (0, 0));
        assert_eq!(merges[0].end, (1, 2));
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].merges.len(), 1028);
        assert_eq!(s[0].merges[0], "A1:C2");
        assert_eq!(s[0].cells["A1"].input, "結合見出し 日本語 🦀");
    }
}
#[test]
fn xls_merged_cell_validation_preserves_the_destination() {
    let t = Temp::new();
    let path = t.0.join("merge-protect.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    for merges in [
        vec!["A1:C2", "B2:D3"],
        vec!["A1:A1"],
        vec!["A1:IW2"],
        vec!["A1:B65537"],
        vec!["broken"],
    ] {
        let mut invalid = d.clone();
        if let Content::Sheets(s) = &mut invalid.content {
            s[0].merges = merges.into_iter().map(str::to_string).collect();
        }
        assert!(formats::save(&mut invalid, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    let mut raw = vec![1, 0];
    for n in [0u16, 1, 0, 2] {
        raw.extend(n.to_le_bytes());
    }
    xls_with_print_records(&path, &[(0xe5, raw.clone())]);
    let parsed = formats::open(&path).unwrap();
    let Content::Sheets(s) = parsed.content else {
        panic!()
    };
    assert_eq!(s[0].merges, ["A1:C2"]);
    xls_with_print_records(&path, &[(0xe5, raw.clone()), (0xe5, raw)]);
    assert!(formats::open(&path).is_err());
}

#[test]
fn xls_merged_heading_renders_identically_after_save() {
    let t = Temp::new();
    let path = t.0.join("merge-render.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 66.75;
        s[0].print.fit_width = false;
        s[0].merges = vec!["A1:C2".into()];
        s[0].cells.insert(
            "A1".into(),
            Cell {
                input: "結合された見出し 🦀".into(),
                ..Default::default()
            },
        );
        s[0].cells.insert(
            "D3".into(),
            Cell {
                input: "明細".into(),
                ..Default::default()
            },
        );
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let before = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(before.len(), 1);
    let expected = engine.raster(&before[0], 1.);
    formats::save(&mut d, &path).unwrap();
    let after = formats::open(&path).unwrap();
    let pages = layout::pages(&after, &mut engine).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(engine.raster(&pages[0], 1.), expected);
}

#[test]
fn merged_extent_controls_automatic_print_area_and_legacy_dimensions() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        let s = &mut s[0];
        s.print.custom_paper = Some([300., 200.]);
        s.print.margin = 20.;
        s.print.fit_width = false;
        s.default_column_width = 66.75;
        s.default_row_height = 20.;
        s.merges = vec!["A1:G12".into()];
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "結合範囲の右下まで印刷".into(),
                ..Default::default()
            },
        );
        assert_eq!(s.extent(), (12, 7));
    }
    d.recalculate();
    assert_eq!(
        layout::pages(&d, &mut TextEngine::default()).unwrap().len(),
        6
    );
    let xlsx = t.0.join("merge-extent.xlsx");
    formats::save(&mut d, &xlsx).unwrap();
    let reopened = formats::open(&xlsx).unwrap();
    assert_eq!(
        layout::pages(&reopened, &mut TextEngine::default())
            .unwrap()
            .len(),
        6
    );
    let Content::Sheets(s) = &mut d.content else {
        panic!()
    };
    s[0].print.range = "A1:C4".into();
    assert_eq!(
        layout::pages(&d, &mut TextEngine::default()).unwrap().len(),
        1
    );
    let mut legacy = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut legacy.content {
        s[0].merges = vec!["A1:G12".into()];
        s[0].cells.insert(
            "A1".into(),
            Cell {
                input: "結合範囲".into(),
                ..Default::default()
            },
        );
    }
    let path = t.0.join("merge-extent.xls");
    formats::save(&mut legacy, &path).unwrap();
    let roundtrip = formats::open(&path).unwrap();
    let Content::Sheets(s) = &roundtrip.content else {
        panic!()
    };
    assert_eq!(s[0].extent(), (12, 7));
    use std::io::Read;
    let mut source = cfb::open(&path).unwrap();
    let mut bytes = vec![];
    source
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let mut at = 0;
    let mut dimensions = None;
    while at < bytes.len() {
        let id = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        let len = u16::from_le_bytes(bytes[at + 2..at + 4].try_into().unwrap()) as usize;
        if id == 0x200 {
            dimensions = Some((
                u32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap()),
                u16::from_le_bytes(bytes[at + 14..at + 16].try_into().unwrap()),
            ));
        }
        at += 4 + len;
    }
    assert_eq!(dimensions, Some((12, 7)));
}

#[test]
fn xls_preserves_boolean_error_and_quoted_text_cell_types() {
    use calamine::Reader;
    let t = Temp::new();
    let path = t.0.join("typed-values.xls");
    let inputs = [
        "TRUE",
        "false",
        "#DIV/0!",
        "#N/A",
        "'TRUE",
        "'00123",
        "'=SUM(A1:A2)",
        "''leading",
        "'#N/A",
        "42.5",
    ];
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        for (i, text) in inputs.iter().enumerate() {
            s[0].cells.insert(
                address(i as u32 + 1, 1),
                Cell {
                    input: text.to_string(),
                    ..Default::default()
                },
            );
        }
    }
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        let mut book = calamine::open_workbook_auto(&path).unwrap();
        let range = book.worksheet_range("Sheet1").unwrap();
        for (i, want) in [
            calamine::Data::Bool(true),
            calamine::Data::Bool(false),
            calamine::Data::Error(calamine::CellErrorType::Div0),
            calamine::Data::Error(calamine::CellErrorType::NA),
            calamine::Data::String("TRUE".into()),
            calamine::Data::String("00123".into()),
            calamine::Data::String("=SUM(A1:A2)".into()),
            calamine::Data::String("'leading".into()),
            calamine::Data::String("#N/A".into()),
            calamine::Data::Float(42.5),
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(range.get_value((i as u32, 0)).unwrap(), want);
        }
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].cells["A1"].value_type, 4);
        assert_eq!(s[0].cells["A3"].value_type, 16);
        assert_eq!(s[0].cells["A5"].value_type, 2);
        assert_eq!(s[0].cells["A6"].display, "00123");
        assert_eq!(s[0].cells["A7"].display, "=SUM(A1:A2)");
        assert_eq!(s[0].cells["A8"].display, "'leading");
        assert_eq!(s[0].cells["A9"].value_type, 2);
    }
}

#[test]
fn xls_to_xlsx_keeps_error_values_separate_from_error_like_text() {
    use calamine::Reader;
    let t = Temp::new();
    let xls = t.0.join("errors.xls");
    let xlsx = t.0.join("errors.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        for (r, input) in [(1, "#N/A"), (2, "'#N/A"), (3, "''leading"), (4, "'TRUE")] {
            s[0].cells.insert(
                address(r, 1),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
    }
    formats::save(&mut d, &xls).unwrap();
    d = formats::open(&xls).unwrap();
    for _ in 0..2 {
        formats::save(&mut d, &xlsx).unwrap();
        d = formats::open(&xlsx).unwrap();
        let mut independent = calamine::open_workbook_auto(&xlsx).unwrap();
        let r = independent.worksheet_range("Sheet1").unwrap();
        assert_eq!(
            r.get_value((0, 0)),
            Some(&calamine::Data::Error(calamine::CellErrorType::NA))
        );
        assert_eq!(
            r.get_value((1, 0)),
            Some(&calamine::Data::String("#N/A".into()))
        );
        assert_eq!(
            r.get_value((2, 0)),
            Some(&calamine::Data::String("'leading".into()))
        );
        assert_eq!(
            r.get_value((3, 0)),
            Some(&calamine::Data::String("TRUE".into()))
        );
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].cells["A1"].value_type, 16);
        assert_eq!(s[0].cells["A2"].value_type, 2);
        assert_eq!(s[0].cells["A3"].display, "'leading");
    }
}

#[test]
fn xls_dbcell_offsets_point_to_real_rows_and_cells_in_32_row_blocks() {
    use std::io::Read;
    let t = Temp::new();
    let path = t.0.join("row-blocks.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        for row in (1..=70).chain([1000, 65536]) {
            if row % 9 == 0 {
                s[0].heights.insert(row, 30.);
                continue;
            }
            for col in 1..=if row == 1 { 256 } else { 3 } {
                s[0].cells.insert(
                    address(row, col),
                    Cell {
                        input: format!("R{row}C{col}"),
                        ..Default::default()
                    },
                );
            }
        }
        s[0].heights.insert(2000, 40.);
        s.push(Sheet::new("空行だけのシート"));
        s[1].heights.insert(9, 30.);
    }
    formats::save(&mut d, &path).unwrap();
    let mut c = cfb::open(&path).unwrap();
    let mut bytes = vec![];
    c.open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let word = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
    let long = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let mut pos = 0;
    let mut db_count = 0;
    let mut empty_count = 0;
    let mut indexes = 0;
    while pos < bytes.len() {
        let id = word(pos);
        let len = word(pos + 2) as usize;
        if id == 0x20b {
            indexes += 1;
            assert_eq!(word(long(pos + 16)), 0x55);
            let pointers = (len - 16) / 4;
            assert_eq!(pointers, if indexes == 1 { 2048 } else { 1 });
            assert_eq!(long(pos + 8), 0);
            assert_eq!(long(pos + 12), if indexes == 1 { 65536 } else { 0 });
            for i in 0..pointers {
                assert_eq!(word(long(pos + 20 + i * 4)), 0xd7);
            }
        }
        if id == 0xd7 {
            db_count += 1;
            let back = long(pos + 4);
            if back == 0 {
                empty_count += 1;
                assert_eq!(len, 4);
            } else {
                let start = pos - back;
                let mut row_pos = start;
                let mut populated = vec![];
                let mut all_rows = vec![];
                while word(row_pos) == 0x208 {
                    all_rows.push(word(row_pos + 4));
                    if word(row_pos + 6) < word(row_pos + 8) {
                        populated.push(word(row_pos + 4));
                    }
                    row_pos += 4 + word(row_pos + 2) as usize;
                }
                assert!(all_rows.len() <= 32);
                assert!(all_rows.last().unwrap() - all_rows.first().unwrap() < 32);
                assert_eq!((len - 4) / 2, populated.len());
                let mut target = start + 20;
                for (i, row) in populated.iter().enumerate() {
                    target += word(pos + 8 + i * 2) as usize;
                    assert!(matches!(word(target), 0xfd | 0x203 | 0x205));
                    assert_eq!(word(target + 4), *row);
                }
            }
        }
        pos += 4 + len;
    }
    assert_eq!(indexes, 2);
    assert_eq!(db_count, 2049);
    assert_eq!(empty_count, 2044);
    let reopened = formats::open(&path).unwrap();
    let Content::Sheets(s) = reopened.content else {
        panic!()
    };
    assert_eq!(s[0].cells["IV1"].input, "R1C256");
    assert_eq!(s[0].cells["A65536"].input, "R65536C1");
}

#[test]
fn xls_to_xlsx_conversion_preserves_generic_font_and_raster_output() {
    let t = Temp::new();
    let xls = t.0.join("font-source.xls");
    let xlsx = t.0.join("font-converted.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 66.75;
        s[0].cells.insert(
            "A1".into(),
            Cell {
                input: "日本語 ABC 123 🦀".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut d, &xls).unwrap();
    d = formats::open(&xls).unwrap();
    let mut engine = TextEngine::default();
    let before = layout::pages(&d, &mut engine).unwrap();
    let raster = engine.raster(&before[0], 1.);
    formats::save(&mut d, &xlsx).unwrap();
    d = formats::open(&xlsx).unwrap();
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    assert_eq!(s[0].cells["A1"].style.font, "sans-serif");
    let after = layout::pages(&d, &mut engine).unwrap();
    assert_eq!(engine.raster(&after[0], 1.), raster);
}

#[test]
fn xls_font_records_resolve_reserved_index_and_xf_inheritance() {
    use std::io::{Read, Write};
    let t = Temp::new();
    let path = t.0.join("fonts.xls");
    let mut numeric = vec![];
    for col in [1u16, 2] {
        let mut b = vec![];
        for v in [0u16, col, col + 16] {
            b.extend(v.to_le_bytes());
        }
        b.extend(42.5f64.to_le_bytes());
        numeric.push((0x203, b));
    }
    xls_with_print_records(&path, &numeric);
    let mut extra = vec![];
    let rec = |out: &mut Vec<u8>, id: u16, b: &[u8]| {
        out.extend(id.to_le_bytes());
        out.extend((b.len() as u16).to_le_bytes());
        out.extend(b);
    };
    for (i, name) in [
        "sans-serif",
        "unused1",
        "unused2",
        "unused3",
        "日本語フォント",
    ]
    .iter()
    .enumerate()
    {
        let mut b = vec![0; 14];
        b[0..2].copy_from_slice(&(if i == 4 { 480u16 } else { 220 }).to_le_bytes());
        b[2..4].copy_from_slice(&(if i == 4 { 10u16 } else { 0 }).to_le_bytes());
        b[4..6].copy_from_slice(&0x7fffu16.to_le_bytes());
        b[6..8].copy_from_slice(&(if i == 4 { 700u16 } else { 400 }).to_le_bytes());
        if i == 4 {
            b[10] = 2;
        }
        let units: Vec<_> = name.encode_utf16().collect();
        b.push(units.len() as u8);
        b.push(1);
        for u in units {
            b.extend(u.to_le_bytes());
        }
        rec(&mut extra, 0x31, &b);
    }
    for inherited in [false, true] {
        let mut b = vec![0; 20];
        b[..2].copy_from_slice(&6u16.to_le_bytes());
        if !inherited {
            b[9] = 8;
        }
        rec(&mut extra, 0xe0, &b);
    }
    let mut c = cfb::open(&path).unwrap();
    let mut original = vec![];
    c.open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut original)
        .unwrap();
    drop(c);
    let mut at = 0;
    let global_end = loop {
        let id = u16::from_le_bytes(original[at..at + 2].try_into().unwrap());
        let len = u16::from_le_bytes(original[at + 2..at + 4].try_into().unwrap()) as usize;
        if id == 0x85 {
            let n = u32::from_le_bytes(original[at + 4..at + 8].try_into().unwrap());
            original[at + 4..at + 8].copy_from_slice(&(n + extra.len() as u32).to_le_bytes());
        }
        if id == 10 {
            break at;
        }
        at += 4 + len;
    };
    original.splice(global_end..global_end, extra);
    let mut c = cfb::create(&path).unwrap();
    c.create_stream("/Workbook")
        .unwrap()
        .write_all(&original)
        .unwrap();
    drop(c);
    let mut d = formats::open(&path).unwrap();
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    let font = &s[0].cells["B1"].style;
    assert_eq!(font.font, "日本語フォント");
    assert_eq!(font.size, 24.);
    assert!(font.bold && font.italic && font.strike);
    assert_eq!(font.underline, "double");
    assert_eq!(s[0].cells["C1"].style.font, "sans-serif");
    assert_eq!(s[0].cells["C1"].style.size, 11.);
    let pages = layout::pages(&d, &mut TextEngine::default()).unwrap();
    assert!(
        pages[0]
            .draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if g.size==24. && g.weight.0>=700))
    );
    let converted = t.0.join("fonts.xlsx");
    formats::save(&mut d, &converted).unwrap();
    let d = formats::open(&converted).unwrap();
    let Content::Sheets(s) = d.content else {
        panic!()
    };
    assert_eq!(s[0].cells["B1"].style.size, 24.);
    assert!(s[0].cells["B1"].style.italic);
}

#[test]
fn xls_saves_builtin_xfs_and_preserves_custom_cell_formatting() {
    use std::io::Read;

    let t = Temp::new();
    let path = t.0.join("builtin-styles.xls");
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "0.25".into();
    cell.style.number_format = "0.00%".into();
    cell.style.fill = Some([18, 52, 86]);
    let expected = cell.style.clone();
    formats::save(&mut doc, &path).unwrap();

    let mut storage = cfb::open(&path).unwrap();
    let mut bytes = Vec::new();
    storage
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let mut xfs = Vec::new();
    let mut styles = Vec::new();
    let mut position = 0;
    loop {
        let id = u16::from_le_bytes(bytes[position..position + 2].try_into().unwrap());
        let length =
            u16::from_le_bytes(bytes[position + 2..position + 4].try_into().unwrap()) as usize;
        let record = &bytes[position + 4..position + 4 + length];
        match id {
            0x000a => break,
            0x00e0 => xfs.push(record),
            0x0293 => styles.push(record),
            _ => {}
        }
        position += 4 + length;
    }
    assert!(xfs.len() > 16);
    assert!(xfs[..15].iter().all(|xf| xf[4] & 4 != 0));
    assert_eq!(&xfs[15][4..6], &[1, 0]);
    assert_eq!(xfs[15][9], 0);
    assert!(xfs[16..].iter().all(|xf| xf[4] & 4 == 0));
    assert_eq!(styles.len(), 15);
    assert!(styles.contains(&[0, 0x80, 0, 0xff].as_slice()));
    for level in 0..7 {
        assert!(styles.contains(&[1 + level, 0x80, 1, level].as_slice()));
        assert!(styles.contains(&[8 + level, 0x80, 2, level].as_slice()));
    }
    drop(storage);

    let document = formats::open(&path).unwrap();
    let Content::Sheets(sheets) = document.content else {
        unreachable!()
    };
    let cell = sheets[0].cell(1, 1).unwrap();
    assert_eq!(cell.display, "25.00%");
    assert_eq!(cell.style.number_format, expected.number_format);
    assert_eq!(cell.style.fill, expected.fill);
}

#[test]
fn xls_basic_fonts_survive_multiple_saves_and_preserve_raster_output() {
    let t = Temp::new();
    let path = t.0.join("font-roundtrip.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 129.75;
        s[0].default_row_height = 40.;
        for i in 0..8 {
            s[0].cells.insert(
                address(i + 1, 1),
                Cell {
                    input: format!("日本語 ABC {}", i),
                    style: Style {
                        font: if i == 7 {
                            "日本語フォント"
                        } else {
                            "sans-serif"
                        }
                        .into(),
                        size: 11. + i as f32,
                        bold: i % 2 == 0,
                        italic: i % 3 == 0,
                        strike: i % 4 == 0,
                        underline: match i % 5 {
                            0 => "none",
                            1 => "single",
                            2 => "double",
                            3 => "singleAccounting",
                            _ => "doubleAccounting",
                        }
                        .into(),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let expected = engine.raster(&pages[0], 1.);
    for _ in 0..3 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        for i in 0..8 {
            let f = &s[0].cells[&address(i + 1, 1)].style;
            assert_eq!(f.size, 11. + i as f32);
            assert_eq!(f.bold, i % 2 == 0);
            assert_eq!(f.italic, i % 3 == 0);
            assert_eq!(f.strike, i % 4 == 0);
        }
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(engine.raster(&pages[0], 1.), expected);
    }
}
#[test]
fn xls_invalid_font_does_not_overwrite_existing_workbook() {
    let t = Temp::new();
    let path = t.0.join("font-protect.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    for (name, size) in [
        ("", 11.),
        ("sans-serif", f32::NAN),
        ("sans-serif", 500.),
        ("bad\0name", 11.),
        ("abcdefghijklmnopqrstuvwxyz123456", 11.),
    ] {
        let mut invalid = d.clone();
        if let Content::Sheets(s) = &mut invalid.content {
            s[0].cells.insert(
                "A1".into(),
                Cell {
                    input: "text".into(),
                    style: Style {
                        font: name.into(),
                        size,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        assert!(formats::save(&mut invalid, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn xls_font_colors_preserve_fixed_and_full_custom_palette_across_saves() {
    let t = Temp::new();
    let path = t.0.join("font-colors.xls");
    let mut colors = vec![
        [0, 0, 0],
        [255, 255, 255],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 0],
        [255, 0, 255],
        [0, 255, 255],
    ];
    colors.extend((1..=55).map(|v| [1, 2, v]));
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 129.75;
        for (i, color) in colors.iter().enumerate() {
            s[0].cells.insert(
                address(i as u32 + 1, 1),
                Cell {
                    input: format!("色 {i:02} 日本語"),
                    style: Style {
                        color: *color,
                        underline: "single".into(),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let before = layout::pages(&d, &mut engine).unwrap();
    let rasters: Vec<_> = before.iter().map(|p| engine.raster(p, 1.)).collect();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        for (i, color) in colors.iter().enumerate() {
            assert_eq!(s[0].cells[&address(i as u32 + 1, 1)].style.color, *color);
        }
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(pages.len(), rasters.len());
        for (page, raster) in pages.iter().zip(&rasters) {
            assert_eq!(&engine.raster(page, 1.), raster);
        }
    }
    let original = std::fs::read(&path).unwrap();
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.insert(
            "B1".into(),
            Cell {
                input: "57th custom color".into(),
                style: Style {
                    color: [3, 4, 5],
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    assert!(formats::save(&mut d, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn xls_alignment_wrap_indent_shrink_and_rotation_preserve_print_raster() {
    let t = Temp::new();
    let path = t.0.join("alignment.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    let mut expected = vec![];
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 129.75;
        s[0].default_row_height = 65.;
        s[0].print.fit_width = false;
        for (i, (h, v, rotation)) in [
            ("left", "top", 0),
            ("center", "center", 0),
            ("right", "bottom", 0),
            ("left", "center", 45),
            ("center", "bottom", 90),
            ("right", "top", 135),
            ("center", "center", 180),
            ("left", "bottom", 255),
        ]
        .iter()
        .enumerate()
        {
            let style = Style {
                horizontal: (*h).into(),
                vertical: (*v).into(),
                text_rotation: *rotation,
                indent: if i % 3 == 0 { 1 } else { 0 },
                wrap: i % 3 == 1,
                shrink_to_fit: i % 3 == 2,
                ..Default::default()
            };
            expected.push(style.clone());
            s[0].cells.insert(
                address(i as u32 + 1, 1),
                Cell {
                    input: "日本語 ABC 123456789".into(),
                    style,
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let baseline: Vec<_> = layout::pages(&d, &mut engine)
        .unwrap()
        .iter()
        .map(|p| engine.raster(p, 1.))
        .collect();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        for (i, want) in expected.iter().enumerate() {
            let style = &s[0].cells[&address(i as u32 + 1, 1)].style;
            assert_eq!(style.horizontal, want.horizontal);
            assert_eq!(style.vertical, want.vertical);
            assert_eq!(style.text_rotation, want.text_rotation);
            assert_eq!(style.indent, want.indent);
            assert_eq!(style.wrap, want.wrap);
            assert_eq!(style.shrink_to_fit, want.shrink_to_fit);
        }
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(pages.len(), baseline.len());
        for (page, want) in pages.iter().zip(&baseline) {
            assert_eq!(&engine.raster(page, 1.), want);
        }
    }
}
#[test]
fn xls_invalid_alignment_does_not_replace_destination() {
    let t = Temp::new();
    let path = t.0.join("invalid-alignment.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    for (horizontal, vertical, rotation, indent) in [
        ("invalid", "bottom", 0, 0),
        ("left", "invalid", 0, 0),
        ("left", "bottom", 181, 0),
        ("left", "bottom", 0, 16),
    ] {
        let mut invalid = d.clone();
        if let Content::Sheets(s) = &mut invalid.content {
            s[0].cells.insert(
                "A1".into(),
                Cell {
                    input: "text".into(),
                    style: Style {
                        horizontal: horizontal.into(),
                        vertical: vertical.into(),
                        text_rotation: rotation,
                        indent,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        assert!(formats::save(&mut invalid, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn xls_solid_fills_and_blank_formatted_cells_preserve_raster_output() {
    let t = Temp::new();
    let path = t.0.join("solid-fills.xls");
    let colors = [
        [0, 0, 0],
        [255, 255, 255],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 0],
        [12, 34, 56],
        [220, 240, 230],
    ];
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 129.75;
        for (i, color) in colors.iter().enumerate() {
            s[0].cells.insert(
                address(i as u32 + 1, 1),
                Cell {
                    input: format!("塗り {i}"),
                    style: Style {
                        fill: Some(*color),
                        color: color.map(|v| 255 - v),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        s[0].cells.insert(
            "B3".into(),
            Cell {
                style: Style {
                    fill: Some([123, 45, 67]),
                    wrap: false,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let before = layout::pages(&d, &mut engine).unwrap();
    let raster = engine.raster(&before[0], 1.);
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        for (i, color) in colors.iter().enumerate() {
            assert_eq!(
                s[0].cells[&address(i as u32 + 1, 1)].style.fill,
                Some(*color)
            );
        }
        assert_eq!(s[0].cells["B3"].style.fill, Some([123, 45, 67]));
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(engine.raster(&pages[0], 1.), raster);
    }
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.get_mut("A1").unwrap().style.fill = None;
    }
    formats::save(&mut d, &path).unwrap();
    let parsed = formats::open(&path).unwrap();
    let Content::Sheets(s) = parsed.content else {
        panic!()
    };
    assert_eq!(s[0].cells["A1"].style.fill, None);
}
#[test]
fn xls_font_and_fill_colors_share_the_palette_limit_without_overwrite() {
    let t = Temp::new();
    let path = t.0.join("fill-palette-limit.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        for row in 1..=55 {
            s[0].cells.insert(
                address(row, 1),
                Cell {
                    style: Style {
                        fill: Some([10, 20, row as u8]),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
    }
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.insert(
            "B1".into(),
            Cell {
                style: Style {
                    fill: Some([30, 40, 50]),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    assert!(formats::save(&mut d, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn xls_border_styles_colors_and_diagonals_preserve_raster_with_fills() {
    let t = Temp::new();
    let path = t.0.join("borders.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    let names = [
        "thin",
        "medium",
        "dashed",
        "dotted",
        "thick",
        "double",
        "hair",
        "mediumDashed",
        "dashDot",
        "mediumDashDot",
        "dashDotDot",
        "mediumDashDotDot",
        "slantDashDot",
    ];
    let mut expected = vec![];
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 129.75;
        s[0].default_row_height = 35.;
        s[0].print.fit_width = false;
        for (i, name) in names.iter().enumerate() {
            let line = |color| {
                Some(CellBorder {
                    style: (*name).into(),
                    color,
                })
            };
            let borders = CellBorders {
                left: line([0, 0, 0]),
                right: line([200, 20, 40]),
                top: line([20, 130, 40]),
                bottom: line([30, 40, 180]),
                diagonal: line([120, 70, 30]),
                diagonal_down: i % 2 == 0,
                diagonal_up: i % 3 == 0,
            };
            expected.push(borders.clone());
            s[0].cells.insert(
                address(i as u32 + 1, 1),
                Cell {
                    input: name.to_string(),
                    style: Style {
                        borders,
                        fill: Some([235, 245, 220]),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let before = layout::pages(&d, &mut engine).unwrap();
    let raster = engine.raster(&before[0], 1.);
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        for (i, borders) in expected.iter().enumerate() {
            let style = &s[0].cells[&address(i as u32 + 1, 1)].style;
            assert_eq!(&style.borders, borders);
            assert_eq!(style.fill, Some([235, 245, 220]));
        }
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(engine.raster(&pages[0], 1.), raster);
    }
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.get_mut("A1").unwrap().style.borders = CellBorders::default();
    }
    formats::save(&mut d, &path).unwrap();
    let parsed = formats::open(&path).unwrap();
    let Content::Sheets(s) = parsed.content else {
        panic!()
    };
    assert_eq!(s[0].cells["A1"].style.borders, CellBorders::default());
}
#[test]
fn xls_invalid_border_style_does_not_replace_existing_file() {
    let t = Temp::new();
    let path = t.0.join("bad-border.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    if let Content::Sheets(s) = &mut d.content {
        let mut c = Cell::default();
        c.style.borders.left = Some(CellBorder {
            style: "invalid".into(),
            color: [1, 2, 3],
        });
        s[0].cells.insert("A1".into(), c);
    }
    assert!(formats::save(&mut d, &path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn xls_number_date_and_palette_formats_survive_save_and_preserve_rendering() {
    let t = Temp::new();
    let path = t.0.join("number-formats.xls");
    let cases = [
        ("0.125", "0.00%"),
        ("1234.5", "#,##0.00"),
        ("-12.5", "0.00;[Red](0.00)"),
        ("45292.5", "yyyy\"年\"m\"月\"d\"日\" hh:mm"),
        ("1.5", "[h]:mm:ss"),
        ("1234.5", "[Color56]#,##0.00"),
        ("'text", "\"文字:\"@"),
    ];
    let mut d = Document::new(Kind::Spreadsheet);
    d.indexed_colors = vec![[0, 0, 0]; 64];
    d.indexed_colors[63] = [11, 88, 199];
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 192.75;
        s[0].default_row_height = 30.;
        for (i, (input, format)) in cases.iter().enumerate() {
            s[0].cells.insert(
                address(i as u32 + 1, 1),
                Cell {
                    input: (*input).into(),
                    style: Style {
                        number_format: (*format).into(),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let baseline = engine.raster(&pages[0], 1.);
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    let displays: Vec<_> = s[0].cells.values().map(|c| c.display.clone()).collect();
    for _ in 0..2 {
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        for (i, (_, format)) in cases.iter().enumerate() {
            assert_eq!(
                s[0].cells[&address(i as u32 + 1, 1)].style.number_format,
                *format
            );
        }
        assert_eq!(
            s[0].cells
                .values()
                .map(|c| c.display.clone())
                .collect::<Vec<_>>(),
            displays
        );
        assert_eq!(s[0].cells["A6"].display_color, Some([11, 88, 199]));
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(engine.raster(&pages[0], 1.), baseline);
    }
}
#[test]
fn xls_invalid_number_format_preserves_existing_file() {
    let t = Temp::new();
    let path = t.0.join("format-protection.xls");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let original = std::fs::read(&path).unwrap();
    for format in [String::new(), "0".repeat(256), "0\"unterminated".into()] {
        let mut invalid = d.clone();
        if let Content::Sheets(s) = &mut invalid.content {
            s[0].cells.insert(
                "A1".into(),
                Cell {
                    input: "42".into(),
                    style: Style {
                        number_format: format,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        assert!(formats::save(&mut invalid, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn xls_builtin_date_format_is_imported_from_xf_identifier() {
    let t = Temp::new();
    let path = t.0.join("builtin-date.xls");
    xls_with_builtin_format(&path, 14, 45292.);
    let parsed = formats::open(&path).unwrap();
    let Content::Sheets(s) = parsed.content else {
        panic!()
    };
    assert_eq!(s[0].cells["B1"].style.number_format, "mm-dd-yy");
    assert_eq!(s[0].cells["B1"].display, "01-01-24");
}

#[test]
fn xls_builtin_accounting_survives_round_trip() {
    let t = Temp::new();
    let path = t.0.join("builtin-accounting.xls");
    let out = t.0.join("saved-accounting.xls");
    xls_with_builtin_format(&path, 42, -1234.);
    let mut doc = formats::open(&path).unwrap();
    formats::save(&mut doc, &out).unwrap();
    for path in [path, out] {
        let parsed = formats::open(&path).unwrap();
        let Content::Sheets(s) = parsed.content else {
            panic!()
        };
        let cell = &s[0].cells["B1"];
        assert_eq!(cell.number(), Some(-1234.));
        assert_eq!(cell.display.trim(), "$ (1,234)");
        assert!(cell.style.number_format.contains("* "));
    }
}

fn xls_with_builtin_format(path: &std::path::Path, format_id: u16, number: f64) {
    use std::io::{Read, Write};
    let mut value = vec![];
    for n in [0u16, 1, 15] {
        value.extend(n.to_le_bytes());
    }
    value.extend(number.to_le_bytes());
    xls_with_print_records(path, &[(0x203, value)]);
    let mut source = cfb::open(path).unwrap();
    let mut bytes = vec![];
    source
        .open_stream("/Workbook")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    drop(source);
    let mut at = 0;
    let mut xf = 0;
    while at < bytes.len() {
        let id = u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        let len = u16::from_le_bytes(bytes[at + 2..at + 4].try_into().unwrap()) as usize;
        if id == 0xe0 {
            if xf == 15 {
                bytes[at + 6..at + 8].copy_from_slice(&format_id.to_le_bytes());
                bytes[at + 13] |= 4;
            }
            xf += 1;
        }
        at += 4 + len;
    }
    let mut target = cfb::create(path).unwrap();
    target
        .create_stream("/Workbook")
        .unwrap()
        .write_all(&bytes)
        .unwrap();
}

#[test]
fn xls_row_blocks_start_at_first_used_row_and_include_sparse_gaps() {
    use std::io::Read;
    let t = Temp::new();
    for (rows, expected) in [
        (vec![4u32, 35], 1),
        (vec![4, 36], 2),
        (vec![4, 100], 4),
        (vec![], 0),
    ] {
        let path = t.0.join(format!("blocks-{expected}.xls"));
        let mut d = Document::new(Kind::Spreadsheet);
        if let Content::Sheets(s) = &mut d.content {
            for row in &rows {
                s[0].cells.insert(
                    address(*row, 1),
                    Cell {
                        input: row.to_string(),
                        ..Default::default()
                    },
                );
            }
        }
        formats::save(&mut d, &path).unwrap();
        let mut c = cfb::open(&path).unwrap();
        let mut b = vec![];
        c.open_stream("/Workbook")
            .unwrap()
            .read_to_end(&mut b)
            .unwrap();
        let word = |p: usize| u16::from_le_bytes(b[p..p + 2].try_into().unwrap());
        let long = |p: usize| u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
        let mut at = 0;
        let mut index_count = None;
        let mut dimensions = None;
        let mut db = vec![];
        while at < b.len() {
            let id = word(at);
            let len = word(at + 2) as usize;
            if id == 0x20b {
                index_count = Some((len - 16) / 4);
            }
            if id == 0x200 {
                dimensions = Some((long(at + 4), long(at + 8)));
            }
            if id == 0xd7 {
                db.push((at, long(at + 4) as usize));
            }
            at += 4 + len;
        }
        assert_eq!(index_count, Some(expected));
        assert_eq!(db.len(), expected);
        assert_eq!(
            dimensions,
            Some((
                rows.first().map(|r| r - 1).unwrap_or(0),
                rows.last().copied().unwrap_or(0)
            ))
        );
        for (block, (position, back)) in db.iter().enumerate() {
            if *back != 0 {
                let first_row = word(position - back + 4) as u32;
                assert!(
                    first_row >= 3 + block as u32 * 32 && first_row < 3 + (block as u32 + 1) * 32
                );
            }
        }
        let reopened = formats::open(&path).unwrap();
        let Content::Sheets(s) = reopened.content else {
            panic!()
        };
        for row in &rows {
            assert_eq!(s[0].cells[&address(*row, 1)].input, row.to_string());
        }
    }
}

#[test]
fn row_column_and_cell_styles_preserve_precedence_and_rendering_in_both_formats() {
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    let column = Style {
        fill: Some([200, 220, 250]),
        number_format: "0.00".into(),
        wrap: false,
        ..Default::default()
    };
    let row = Style {
        fill: Some([210, 240, 220]),
        size: 16.,
        bold: true,
        wrap: false,
        ..Default::default()
    };
    if let Content::Sheets(s) = &mut d.content {
        s[0].default_column_width = 66.75;
        s[0].column_styles.insert(2, column.clone());
        s[0].row_styles.insert(2, row.clone());
        s[0].cells.insert(
            "B2".into(),
            Cell {
                input: "セル優先".into(),
                style: Style {
                    fill: Some([250, 220, 170]),
                    wrap: false,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        s[0].cells.insert(
            "D4".into(),
            Cell {
                input: "範囲".into(),
                ..Default::default()
            },
        );
    }
    d.recalculate();
    let mut engine = TextEngine::default();
    let pages = layout::pages(&d, &mut engine).unwrap();
    let baseline = engine.raster(&pages[0], 1.);
    for name in [
        "defaults.xls",
        "defaults-again.xls",
        "converted.xlsx",
        "converted-again.xlsx",
    ] {
        let path = t.0.join(name);
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        let Content::Sheets(s) = &d.content else {
            panic!()
        };
        assert_eq!(s[0].row_styles[&2].fill, row.fill);
        assert_eq!(s[0].column_styles[&2].fill, column.fill);
        assert_eq!(s[0].display_cell(1, 2).unwrap().style.fill, column.fill);
        assert_eq!(s[0].display_cell(2, 1).unwrap().style.fill, row.fill);
        assert_eq!(
            s[0].display_cell(2, 2).unwrap().style.fill,
            Some([250, 220, 170])
        );
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(engine.raster(&pages[0], 1.), baseline);
    }
    if let Content::Sheets(s) = &mut d.content {
        s[0].ensure_cell(3, 2).input = "12.345".into();
        assert_eq!(s[0].cells["B3"].style.number_format, "0.00");
        s[0].ensure_cell(2, 3).input = "行から継承".into();
        assert_eq!(s[0].cells["C2"].style.fill, row.fill);
    }
    d.recalculate();
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    assert_eq!(s[0].cells["B3"].display, "12.35");
}

#[test]
fn structural_row_and_column_edits_move_defaults_and_adjust_formulas_atomically() {
    use wxele::sheet_edit::{self, Action, Axis};
    let t = Temp::new();
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].name = "元シート".into();
        s[0].row_styles.insert(
            2,
            Style {
                fill: Some([200, 240, 210]),
                ..Default::default()
            },
        );
        s[0].column_styles.insert(
            2,
            Style {
                number_format: "0.00".into(),
                ..Default::default()
            },
        );
        s[0].heights.insert(2, 32.);
        s[0].widths.insert(2, 87.75);
        s[0].hidden_rows.insert(4);
        s[0].merges = vec!["A2:B3".into()];
        s[0].print.row_breaks = vec![4];
        s[0].print.repeat_rows = "2:3".into();
        for (a, v) in [
            ("A2", "10"),
            ("A4", "20"),
            ("C1", "=SUM($A$2:A4)"),
            ("D4", "=A2+A4"),
        ] {
            s[0].cells.insert(
                a.into(),
                Cell {
                    input: v.into(),
                    ..Default::default()
                },
            );
        }
        s.push(Sheet::new("参照"));
        s[1].cells.insert(
            "A1".into(),
            Cell {
                input: "='元シート'!$A$4".into(),
                ..Default::default()
            },
        );
    }
    d.recalculate();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 3, 2).unwrap();
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    assert_eq!(s[0].cells["A6"].input, "20");
    assert_eq!(s[0].cells["C1"].value, "30");
    assert!(s[0].cells["C1"].input.contains("A6"));
    assert!(s[1].cells["A1"].input.contains("$A$6"));
    assert_eq!(s[0].row_styles[&3].fill, Some([200, 240, 210]));
    assert_eq!(s[0].heights[&3], 32.);
    assert_eq!(s[0].merges, ["A2:B5"]);
    assert_eq!(s[0].print.repeat_rows, "2:5");
    assert_eq!(s[0].print.row_breaks, [6]);
    assert!(s[0].hidden_rows.contains(&6));
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Insert, 2, 1).unwrap();
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    assert_eq!(s[0].column_styles[&3].number_format, "0.00");
    assert_eq!(s[0].cells["D1"].value, "30");
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 3, 2).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Column, Action::Delete, 2, 1).unwrap();
    let path = t.0.join("edited.xlsx");
    formats::save(&mut d, &path).unwrap();
    let mut reopened = formats::open(&path).unwrap();
    sheet_edit::apply(&mut reopened, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    let Content::Sheets(s) = &reopened.content else {
        panic!()
    };
    assert_eq!(s[0].cells["A3"].input, "20");
    assert_eq!(
        s[0].cells["C1"].value, "20",
        "formula: {}",
        s[0].cells["C1"].input
    );
    assert_eq!(s[0].cells["D3"].value_type, 16);
    assert!(s[0].cells["D3"].input.contains("#REF!"));
    let before = serde_json::to_vec(&reopened).unwrap();
    assert!(sheet_edit::apply(&mut reopened, 0, Axis::Row, Action::Insert, 0, 1).is_err());
    assert_eq!(serde_json::to_vec(&reopened).unwrap(), before);
}

#[test]
fn structural_edits_on_existing_xlsx_move_cell_extensions_and_remove_old_dimensions() {
    use wxele::sheet_edit::{self, Action, Axis};
    let t = Temp::new();
    let path = t.0.join("existing-structure.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        for (addr, text) in [("A2", "10"), ("A3", "20"), ("B3", "=A2+A3")] {
            s[0].cells.insert(
                addr.into(),
                Cell {
                    input: text.into(),
                    ..Default::default()
                },
            );
        }
        s[0].heights.insert(2, 40.);
    }
    formats::save(&mut d, &path).unwrap();
    let mut p = Package::read(&path).unwrap();
    let part = p
        .parts
        .keys()
        .find(|n| n.starts_with("xl/worksheets/") && n.ends_with(".xml"))
        .unwrap()
        .clone();
    let mut root = p.get(&part).unwrap();
    let row = root
        .child_mut("sheetData")
        .unwrap()
        .children
        .iter_mut()
        .filter_map(|n| {
            if let Node::Element(e) = n {
                Some(e)
            } else {
                None
            }
        })
        .find(|r| r.attr("r") == Some("2"))
        .unwrap();
    let cell = row
        .children
        .iter_mut()
        .filter_map(|n| {
            if let Node::Element(e) = n {
                Some(e)
            } else {
                None
            }
        })
        .find(|c| c.attr("r") == Some("A2"))
        .unwrap();
    cell.set("custom-test", "keep-with-A2");
    row.set("custom-row-test", "keep-with-row2");
    p.put(&part, &root);
    p.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Insert, 2, 1).unwrap();
    formats::save(&mut d, &path).unwrap();
    d = formats::open(&path).unwrap();
    let Content::Sheets(s) = &d.content else {
        panic!()
    };
    assert_eq!(s[0].cells["A3"].input, "10");
    assert_eq!(s[0].cells["A4"].input, "20");
    assert_eq!(s[0].cells["B4"].value, "30");
    assert!(!s[0].heights.contains_key(&2));
    assert_eq!(s[0].heights[&3], 40.);
    let p = Package::read(&path).unwrap();
    let root = p.get(&part).unwrap();
    let row = root
        .child("sheetData")
        .unwrap()
        .elements()
        .find(|r| r.attr("r") == Some("3"))
        .unwrap();
    assert_eq!(row.attr("custom-row-test"), Some("keep-with-row2"));
    let cell = row.elements().find(|c| c.attr("r") == Some("A3")).unwrap();
    assert_eq!(cell.attr("custom-test"), Some("keep-with-A2"));
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 3, 1).unwrap();
    formats::save(&mut d, &path).unwrap();
    let d = formats::open(&path).unwrap();
    let Content::Sheets(s) = d.content else {
        panic!()
    };
    assert_eq!(s[0].cells["A3"].input, "20");
    assert!(!s[0].heights.contains_key(&3));
}

#[test]
fn deleting_range_endpoints_shrinks_ranges_but_deleted_single_cells_become_ref_errors() {
    use wxele::sheet_edit::{self, Action, Axis};
    for axis in [Axis::Row, Axis::Column] {
        for (at, count, want) in [
            (2, 1, Some("7")),
            (4, 1, Some("5")),
            (3, 1, Some("6")),
            (2, 3, None),
        ] {
            let mut d = Document::new(Kind::Spreadsheet);
            if let Content::Sheets(s) = &mut d.content {
                for i in 1..=5 {
                    s[0].cells.insert(
                        match axis {
                            Axis::Row => address(i, 1),
                            Axis::Column => address(1, i),
                        },
                        Cell {
                            input: i.to_string(),
                            ..Default::default()
                        },
                    );
                }
                let area = match axis {
                    Axis::Row => "$A$2:A4",
                    Axis::Column => "$B$1:D1",
                };
                s[0].cells.insert(
                    "J10".into(),
                    Cell {
                        input: format!("=SUM({area})"),
                        ..Default::default()
                    },
                );
                s.push(Sheet::new("参照"));
                s[1].cells.insert(
                    "A1".into(),
                    Cell {
                        input: format!("=SUM(Sheet1!{area})"),
                        ..Default::default()
                    },
                );
            }
            sheet_edit::apply(&mut d, 0, axis, Action::Delete, at, count).unwrap();
            let Content::Sheets(s) = d.content else {
                panic!()
            };
            for cell in [
                s[0].cells
                    .values()
                    .find(|c| c.input.starts_with("=SUM"))
                    .unwrap(),
                &s[1].cells["A1"],
            ] {
                if let Some(want) = want {
                    assert_eq!(cell.value, want, "{}", cell.input);
                    assert!(!cell.input.contains("#REF!"));
                } else {
                    assert_eq!(cell.value_type, 16);
                    assert!(cell.input.contains("#REF!"));
                }
            }
        }
    }
}

#[test]
fn deleting_all_existing_rows_does_not_restore_old_source_rows_on_save() {
    use wxele::sheet_edit::{self, Action, Axis};
    let t = Temp::new();
    let path = t.0.join("delete-all.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut d.content {
        s[0].cells.insert(
            "A2".into(),
            Cell {
                input: "remove".into(),
                ..Default::default()
            },
        );
        s[0].heights.insert(2, 40.);
    }
    formats::save(&mut d, &path).unwrap();
    d = formats::open(&path).unwrap();
    sheet_edit::apply(&mut d, 0, Axis::Row, Action::Delete, 2, 1).unwrap();
    formats::save(&mut d, &path).unwrap();
    let parsed = formats::open(&path).unwrap();
    let Content::Sheets(s) = parsed.content else {
        panic!()
    };
    assert!(s[0].cells.is_empty());
    assert!(s[0].heights.is_empty());
    assert!(s[0].source_rows.is_empty());
}

#[test]
fn structural_edits_do_not_silently_discard_overflowing_repeat_titles_or_print_areas() {
    use wxele::sheet_edit::{self, Action, Axis};
    for axis in [Axis::Row, Axis::Column] {
        let mut d = Document::new(Kind::Spreadsheet);
        if let Content::Sheets(s) = &mut d.content {
            match axis {
                Axis::Row => s[0].print.repeat_rows = "1048576:1048576".into(),
                Axis::Column => s[0].print.repeat_columns = "XFD:XFD".into(),
            }
        }
        let before = serde_json::to_vec(&d).unwrap();
        assert!(sheet_edit::apply(&mut d, 0, axis, Action::Insert, 1, 1).is_err());
        assert_eq!(serde_json::to_vec(&d).unwrap(), before);
        if let Content::Sheets(s) = &mut d.content {
            s[0].print.repeat_rows.clear();
            s[0].print.repeat_columns.clear();
            s[0].print.range = "A2:B3".into();
        }
        let before = serde_json::to_vec(&d).unwrap();
        let (at, count) = match axis {
            Axis::Row => (2, 2),
            Axis::Column => (1, 2),
        };
        assert!(sheet_edit::apply(&mut d, 0, axis, Action::Delete, at, count).is_err());
        assert_eq!(serde_json::to_vec(&d).unwrap(), before);
    }
}
