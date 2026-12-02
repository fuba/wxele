use std::path::PathBuf;
use wxele::{
    formats::{self, Package},
    header_footer::{self, Fields, Theme},
    layout::{self, Draw, TextEngine},
    model::*,
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-header-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let p = self.0.canonicalize().unwrap();
        assert!(p.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(p).unwrap();
    }
}
fn fields() -> Fields<'static> {
    Fields {
        page: 3,
        total: 8,
        sheet: "日本語&L",
        file: "文書.xlsx",
        directory: "資料/",
        date: "2026-11-08",
        time: "18:30",
    }
}
fn text(runs: &[header_footer::Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}
#[test]
fn fields_sections_and_style_states_do_not_reparse_inserted_unicode() {
    let r = header_footer::parse(
        "&L&B日本語&L&B plain&C&D &T &P+2/&N &P-5 &P&+2 &P&-4&R&A &Z&F && &G",
        &fields(),
        &Theme::new(None),
    )
    .unwrap();
    assert_eq!(text(&r[0]), "日本語 plain");
    assert!(r[0][0].style.bold);
    assert!(!r[0][1].style.bold);
    assert_eq!(text(&r[1]), "2026-11-08 18:30 5/8 -2 5 -1");
    assert_eq!(text(&r[2]), "日本語&L 資料/文書.xlsx & &G");
    assert!(!r[1][0].style.bold);
}
#[test]
fn font_size_color_and_script_toggles_skip_unknown_codes() {
    let r=header_footer::parse("&\"日本語フォント,Bold Italic\"&18&K336699A&UA&U&EB&E&SC&S&Xx&Yy&Xn&Yb&YN &9999bad &KZZZZZZ &Q &\"open&",&fields(),&Theme::new(None)).unwrap();
    let r = &r[1];
    assert_eq!(r[0].style.font, "日本語フォント");
    assert_eq!(r[0].style.size, 18.);
    assert_eq!(r[0].style.color, [0x33, 0x66, 0x99]);
    assert!(r[0].style.bold && r[0].style.italic);
    assert!(r.iter().any(|r| r.style.underline == "single"));
    assert!(r.iter().any(|r| r.style.underline == "double"));
    assert!(r.iter().any(|r| r.style.strike));
    assert!(r.iter().any(|r| r.text == "xy" && r.script == 1));
    assert!(r.iter().any(|r| r.text == "b" && r.script == -1));
    assert!(text(r).ends_with(" &9999bad &KZZZZZZ  &\"open&"));
    let lines = header_footer::parse("A&\nB&&&", &fields(), &Theme::new(None)).unwrap();
    assert_eq!(text(&lines[1]), "A&\nB&&");
    assert!(header_footer::parse(&"a".repeat(65537), &fields(), &Theme::new(None)).is_err());
}
#[test]
fn workbook_theme_color_and_font_are_resolved_in_header_runs() {
    let mut p = Package::default();
    p.parts.insert("xl/theme/theme1.xml".into(),br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme><a:accent1><a:srgbClr val="123456"/></a:accent1></a:clrScheme><a:fontScheme><a:majorFont><a:latin typeface="Major Test"/></a:majorFont><a:minorFont><a:latin typeface="Minor Test"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#.to_vec());
    let r = header_footer::parse(
        "&\"+\"&K04+000A&\"-\"&K04+100B&K04-100C",
        &fields(),
        &Theme::new(Some(&p)),
    )
    .unwrap();
    let r = &r[1];
    assert_eq!(r[0].style.font, "Major Test");
    assert_eq!(r[0].style.color, [18, 52, 86]);
    assert_eq!(r[1].style.font, "Minor Test");
    assert_eq!(r[1].style.color, [255; 3]);
    assert_eq!(r[2].style.color, [0; 3]);
}
#[test]
fn xstring_decodes_once_and_roundtrips_literal_escapes_controls_and_emoji() {
    assert_eq!(
        header_footer::decode_xml_text("日本_x000A_語_xD83D__xDE00_"),
        "日本\n語😀"
    );
    assert_eq!(header_footer::decode_xml_text("_x005F_x0041_"), "_x0041_");
    assert_eq!(
        header_footer::decode_xml_text("_xD800_孤立_xDC00_"),
        "_xD800_孤立_xDC00_"
    );
    for text in [
        "_x0041_",
        "日本語 中文 한국어 Tiếng Việt 😀\r\n\t\0",
        "_x005F_x0041_",
        "café",
    ] {
        assert_eq!(
            header_footer::decode_xml_text(&header_footer::encode_xml_text(text)),
            text
        );
    }
}
#[test]
fn rich_unicode_multiline_headers_align_per_line_and_footers_keep_decorations() {
    let mut engine = TextEngine::default();
    let r = header_footer::parse(
        "&C&18WWWW\nW&U日本語 中文 한국어&U &I Tiếng Việt 😀&I",
        &fields(),
        &Theme::new(None),
    )
    .unwrap();
    let (draws, height) =
        header_footer::render(&mut engine, &r[1], 400., cosmic_text::Align::Center);
    assert!(height > 40.);
    let ws = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                if g.unicode == "W" { Some(g) } else { None }
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(ws.len(), 5); // first four W belong to line one; the fifth shares line two with CJK text.
    assert!(ws[4].y > ws[0].y);
    assert!(draws.iter().any(|d| matches!(d, Draw::Line { .. })));
    let r = header_footer::parse("&CWWWW\nW", &fields(), &Theme::new(None)).unwrap();
    let (draws, _) = header_footer::render(&mut engine, &r[1], 400., cosmic_text::Align::Center);
    let xs = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.x)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert!(xs[4] > xs[0]);
    let r = header_footer::parse("&L&20H&Y2&YO", &fields(), &Theme::new(None)).unwrap();
    let (draws, _) = header_footer::render(&mut engine, &r[0], 400., cosmic_text::Align::Left);
    let gs = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(gs[1].size, 13.);
    assert!(gs[1].y > gs[0].y);
}
#[test]
fn overwide_header_keeps_alignment_and_clips_at_print_margins() {
    let value = format!("&R{}Z", "W".repeat(30));
    let mut engine = TextEngine::default();
    let runs = header_footer::parse(&value, &fields(), &Theme::new(None)).unwrap();
    let last_x = |draws: &[Draw]| {
        draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == "Z" => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    for (align, factor) in [
        (cosmic_text::Align::Right, 1.),
        (cosmic_text::Align::Center, 0.5),
    ] {
        let (wide, _) = header_footer::render(&mut engine, &runs[2], 500., align);
        let (narrow, _) = header_footer::render(&mut engine, &runs[2], 100., align);
        assert!((last_x(&wide) - last_x(&narrow) - 400. * factor).abs() < 1.);
    }

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    let sheet = &mut sheets[0];
    sheet.print.header = value;
    sheet.print.custom_paper = Some([172., 200.]);
    sheet.print.fit_width = false;
    let pages = wxele::layout::pages(&doc, &mut engine).unwrap();
    let draws = &pages[0].draws;
    let index = draws
        .iter()
        .position(|draw| {
            matches!(
                draw,
                Draw::Clip {
                    x: 36.,
                    y: 0.,
                    w: 100.,
                    h: 200.
                }
            )
        })
        .unwrap();
    let end = draws[index + 1..]
        .iter()
        .position(|draw| matches!(draw, Draw::EndClip))
        .unwrap();
    let header = &draws[index + 1..index + 1 + end];
    assert!(last_x(header) > 120. && last_x(header) < 136.);
}

#[test]
fn header_styles_roundtrip_xlsx_and_xls_and_pdf_stays_vector() {
    let t = Temp::new();
    let mut original = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut original.content {
        let s = &mut ss[0];
        s.print.range = "A1:C2".into();
        s.print.column_breaks = vec![1];
        s.print.fit_width = false;
        s.print.header = "&L&B日本語&B&C&18&K008080Title&R&D &T &P/&N".into();
        s.print.footer = "&L&UFoot&U&R&EEven&E".into();
    }
    for ext in ["xlsx", "xls"] {
        let mut d = original.clone();
        let path = t.0.join(format!("headers.{ext}"));
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
        for _ in 0..2 {
            formats::save(&mut d, &path).unwrap();
            d = formats::open(&path).unwrap();
        }
        let Content::Sheets(ss) = &d.content else {
            panic!()
        };
        let Content::Sheets(expected) = &original.content else {
            panic!()
        };
        assert_eq!(ss[0].print.header, expected[0].print.header);
        assert_eq!(ss[0].print.footer, expected[0].print.footer);
        let mut engine = TextEngine::default();
        let pages = layout::pages(&d, &mut engine).unwrap();
        assert_eq!(pages.len(), 2);
        for (index, p) in pages.iter().enumerate() {
            let gs = p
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
            let text = gs.iter().map(|g| g.unicode.as_str()).collect::<String>();
            assert!(!text.contains("&B"));
            assert!(text.contains(&format!("{}/2", index + 1)));
            assert!(gs.iter().any(|g| g.color == [0, 128, 128] && g.size == 18.));
            assert!(
                p.draws
                    .iter()
                    .any(|d| matches!(d,Draw::Line{y,..} if *y>p.height-50.))
            );
        }
        let pdf = t.0.join(format!("headers-{ext}.pdf"));
        assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
        let bytes = std::fs::read(pdf).unwrap();
        assert!(bytes.windows(6).any(|w| w == b"/Type0"));
        assert!(!bytes.windows(9).any(|w| w == b"PageImage"));
    }
}
#[test]
fn os_wall_clock_returns_valid_local_calendar_and_time() {
    let (date, time) = header_footer::local_date_time().unwrap();
    assert!(!date.trim().is_empty() && !time.trim().is_empty());
    assert!(!date.contains('\0') && !time.contains('\0'));
}

#[test]
fn xlsx_header_xstring_decoding_is_applied_to_all_variants_and_saved_once() {
    let t = Temp::new();
    let path = t.0.join("encoded.xlsx");
    let mut d = Document::new(Kind::Spreadsheet);
    formats::save(&mut d, &path).unwrap();
    let mut pkg = Package::read(&path).unwrap();
    let Content::Sheets(sheets) = &d.content else {
        panic!()
    };
    let part = sheets[0].source_part.clone().unwrap();
    let mut root = pkg.get(&part).unwrap();
    let hf = root.child_mut("headerFooter").unwrap();
    for key in [
        "oddHeader",
        "oddFooter",
        "firstHeader",
        "firstFooter",
        "evenHeader",
        "evenFooter",
    ] {
        hf.remove(key);
        hf.push(formats::Element::value(
            key,
            "&B日本_x000A__xD83D__xDE00_ _x005F_x0041_",
        ));
    }
    pkg.put(&part, &root);
    pkg.write(&path).unwrap();
    d = formats::open(&path).unwrap();
    for _ in 0..2 {
        let Content::Sheets(ss) = &d.content else {
            panic!()
        };
        let p = &ss[0].print;
        let v = p.header_footer_variants.as_ref().unwrap();
        for value in [
            &p.header,
            &p.footer,
            &v.first_header,
            &v.first_footer,
            &v.even_header,
            &v.even_footer,
        ] {
            assert_eq!(value, "&B日本\n😀 _x0041_");
        }
        formats::save(&mut d, &path).unwrap();
        d = formats::open(&path).unwrap();
    }
    let root = Package::read(&path).unwrap().get(&part).unwrap();
    let value = root
        .child("headerFooter")
        .unwrap()
        .child("oddHeader")
        .unwrap()
        .text();
    assert!(value.contains("_x000A_"));
    assert!(value.contains("_x005F_x0041_"));
}

#[test]
fn file_path_field_is_absolute_and_does_not_double_the_root_separator() {
    let cwd = std::env::current_dir().unwrap();
    let root = cwd.ancestors().last().unwrap();
    assert_eq!(
        header_footer::directory(&root.join("report.xlsx")),
        root.to_string_lossy()
    );
    assert_eq!(
        header_footer::directory(std::path::Path::new("report.xlsx")),
        format!("{}{sep}", cwd.display(), sep = std::path::MAIN_SEPARATOR)
    );
}
