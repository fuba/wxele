use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats,
    layout::{self, Draw, TextEngine},
    model::*,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "wxele-typography-{}-{}",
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
fn decorated() -> Style {
    Style {
        font: "Calibri".into(),
        italic: true,
        strike: true,
        underline: "double".into(),
        ..Default::default()
    }
}

#[test]
fn xlsx_print_keeps_a_combining_character_together_after_reopening() {
    let temp = Temp::new();
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!();
    };
    let text = "甲 \u{3099}WW Z";
    let sheet = &mut sheets[0];
    sheet.widths.insert(1, 20.);
    sheet.heights.insert(1, 120.);
    let cell = sheet.ensure_cell(1, 1);
    cell.input = text.into();
    cell.style.wrap = true;
    cell.style.size = 12.;
    doc.recalculate();
    let path = temp.0.join("combining.xlsx");
    formats::save(&mut doc, &path).unwrap();
    let doc = formats::open(&path).unwrap();
    let mut engine = TextEngine::default();
    let pages = layout::print_pages_for(&doc, &mut engine, layout::PrintScope::Workbook).unwrap();
    let glyph = |matches: fn(&str) -> bool| {
        pages
            .iter()
            .flat_map(|page| &page.draws)
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if matches(&glyph.unicode) => Some(glyph),
                _ => None,
            })
            .unwrap()
    };
    let space = glyph(|s| s.starts_with(' '));
    let mark = glyph(|s| s.contains('\u{3099}'));
    let last = glyph(|s| s == "Z");
    assert!((space.y - mark.y).abs() < 6.);
    assert!(last.y > mark.y + 6.);
    let pdf = temp.0.join("combining.pdf");
    assert_eq!(wxele::pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
    assert!(std::fs::read(pdf).unwrap().starts_with(b"%PDF-"));
}

#[test]
fn combining_clusters_have_one_text_carrier_and_distinct_pdf_context_maps() {
    let temp = Temp::new();
    let text = "Tiếng Việt | Tiê\u{301}ng Viê\u{323}t | é e\u{301} ê ế ề ễ ệ e\u{302}\u{301} a\u{301}\u{301}";
    let mut engine = TextEngine::default();
    let (draws, _) = engine.shape(
        text,
        &Style {
            font: "Yu Gothic".into(),
            size: 16.,
            ..Default::default()
        },
        15.,
        15.,
        3000.,
        100.,
    );
    let glyphs = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        glyphs
            .iter()
            .map(|g| g.unicode.as_str())
            .collect::<String>(),
        text
    );
    assert!(
        glyphs.iter().any(|g| g.unicode.is_empty()),
        "test must exercise continuation marks"
    );
    let mut contexts = std::collections::HashMap::<_, std::collections::BTreeSet<_>>::new();
    for g in &glyphs {
        if !g.unicode.is_empty() {
            contexts
                .entry((g.font, g.id))
                .or_default()
                .insert(&g.unicode);
        }
    }
    assert!(
        contexts.values().any(|c| c.len() > 1),
        "test must exercise glyph reuse across source strings"
    );
    let page = layout::Page {
        width: 3100.,
        height: 150.,
        draws,
        label: String::new(),
    };
    let path = temp.0.join("unicode-contexts.pdf");
    assert_eq!(wxele::pdf::export(&[page], &mut engine, &path).unwrap(), 0);
    let bytes = std::fs::read(path).unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    assert!(pdf.contains("<00E9>"));
    assert!(pdf.contains("<00650301>"));
    assert!(pdf.contains("<1EBF>"));
    assert!(
        !pdf.contains("/Subtype /Image"),
        "continuation marks must keep vector outlines"
    );
    let mappings = pdf.matches("/ToUnicode").count();
    let embedded = pdf.matches("/FontFile2").count() + pdf.matches("/FontFile3").count();
    assert!(
        mappings > embedded,
        "context maps should share the embedded font"
    );
}

#[test]
fn header_footer_clusters_keep_source_text_once_across_styled_chunks() {
    let mut engine = TextEngine::default();
    let style = Style {
        font: "Yu Gothic".into(),
        size: 14.,
        ..Default::default()
    };
    let runs = [
        wxele::header_footer::Run {
            text: "Tiếng Việt ".into(),
            style: style.clone(),
            script: 0,
            shadow: false,
            outline: false,
        },
        wxele::header_footer::Run {
            text: "e\u{302}\u{301} a\u{301}\u{301}".into(),
            style: Style {
                italic: true,
                ..style
            },
            script: 0,
            shadow: false,
            outline: false,
        },
    ];
    let (draws, _) =
        wxele::header_footer::render(&mut engine, &runs, 1000., cosmic_text::Align::Left);
    let text = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.unicode.as_str())
            } else {
                None
            }
        })
        .collect::<String>();
    assert_eq!(
        text,
        runs.iter().map(|r| r.text.as_str()).collect::<String>()
    );
}

#[test]
fn print_scaling_preserves_cluster_width_relative_to_font_size() {
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].cells.insert(
        "A1".into(),
        Cell {
            input: "Tiếng Việt".into(),
            style: Style {
                font: "Yu Gothic".into(),
                size: 12.,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    sheets[0].print.fit_width = false;
    sheets[0].print.scale = 1.;
    doc.recalculate();
    let mut engine = TextEngine::default();
    let before = layout::pages(&doc, &mut engine).unwrap();
    let first = before
        .iter()
        .flat_map(|p| &p.draws)
        .find_map(|d| {
            if let Draw::Glyph(g) = d {
                (g.unicode == "ế").then_some(g)
            } else {
                None
            }
        })
        .unwrap();
    let Content::Sheets(sheets) = &mut doc.content else {
        panic!()
    };
    sheets[0].print.scale = 0.5;
    let after = layout::pages(&doc, &mut engine).unwrap();
    let second = after
        .iter()
        .flat_map(|p| &p.draws)
        .find_map(|d| {
            if let Draw::Glyph(g) = d {
                (g.unicode == "ế").then_some(g)
            } else {
                None
            }
        })
        .unwrap();
    assert!(first.advance > 0.);
    assert!((first.advance * 0.5 - second.advance).abs() < 0.001);
    assert!((first.size * 0.5 - second.size).abs() < 0.001);
    assert!((first.advance / first.size - second.advance / second.size).abs() < 0.001);
}

#[test]
fn monochrome_combining_marks_match_the_carrier_in_gray_and_black_modes() {
    let temp = Temp::new();
    let mut engine = TextEngine::default();
    let (draws, _) = engine.shape(
        "Tiếng Việt a\u{301}\u{301}",
        &Style {
            font: "Yu Gothic".into(),
            size: 18.,
            color: [255, 0, 0],
            ..Default::default()
        },
        10.,
        10.,
        500.,
        100.,
    );
    assert!(
        draws
            .iter()
            .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.is_empty()))
    );
    for black in [false, true] {
        let mut draws = draws.clone();
        if black {
            for draw in &mut draws {
                wxele::print_color::black_text_and_lines(draw);
            }
        }
        draws.insert(0, Draw::Grayscale);
        let page = layout::Page {
            width: 550.,
            height: 150.,
            draws,
            label: String::new(),
        };
        let path = temp.0.join(format!("black-marks-{black}.pdf"));
        assert_eq!(wxele::pdf::export(&[page], &mut engine, &path).unwrap(), 0);
        let bytes = std::fs::read(path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        let colors = text
            .lines()
            .filter_map(|line| line.strip_suffix(" g"))
            .map(|value| value.parse::<f32>().unwrap())
            .collect::<Vec<_>>();
        assert!(!colors.is_empty());
        let expected = if black { 0. } else { 77. / 255. };
        assert!(
            colors
                .iter()
                .all(|value| (*value - expected).abs() < 0.00001)
        );
    }
}

#[test]
fn emoji_pdf_keeps_other_text_and_chart_paths_vector() {
    let t = Temp::new();
    let mut engine = TextEngine::default();
    let (mut draws, _) = engine.shape(
        "Searchable 日本語 🦀",
        &Style {
            size: 18.,
            ..Default::default()
        },
        15.,
        15.,
        350.,
        70.,
    );
    draws.insert(
        0,
        Draw::Rect {
            x: 10.,
            y: 10.,
            w: 360.,
            h: 80.,
            color: [200, 230, 250],
        },
    );
    let page = layout::Page {
        width: 400.,
        height: 140.,
        draws,
        label: String::new(),
    };
    let path = t.0.join("mixed-emoji.pdf");
    assert_eq!(wxele::pdf::export(&[page], &mut engine, &path).unwrap(), 0);
    let bytes = std::fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/ToUnicode"));
    assert!(text.contains("/Type0"));
    assert!(text.contains("/SMask"));
    assert!(!text.contains("/PageImage"));
    assert!(!text.contains("/DCTDecode"));
}

#[test]
fn spreadsheet_and_word_typography_survives_edits_and_multiple_saves() {
    let t = Temp::new();
    for (kind, extension) in [(Kind::Spreadsheet, "xlsx"), (Kind::Document, "docx")] {
        let p = t.0.join(format!("type.{extension}"));
        let mut doc = Document::new(kind);
        match &mut doc.content {
            Content::Sheets(ss) => {
                ss[0].cells.insert(
                    "A1".into(),
                    Cell {
                        input: "斜体 Rust Tiếng Việt".into(),
                        style: decorated(),
                        ..Default::default()
                    },
                );
            }
            Content::Text(ps) => {
                *ps = vec![Paragraph {
                    format: Default::default(),
                    page_break_before: false,
                    text: "斜体 Rust Tiếng Việt".into(),
                    style: decorated(),
                }]
            }
            _ => unreachable!(),
        }
        for turn in 0..3 {
            formats::save(&mut doc, &p).unwrap();
            doc = formats::open(&p).unwrap();
            let style = match &mut doc.content {
                Content::Sheets(ss) => &mut ss[0].cells.get_mut("A1").unwrap().style,
                Content::Text(ps) => &mut ps[0].style,
                _ => unreachable!(),
            };
            assert_eq!(style.italic, turn != 2);
            assert_eq!(style.strike, turn != 2);
            assert_eq!(style.underline, if turn == 2 { "none" } else { "double" });
            if turn == 1 {
                style.italic = false;
                style.strike = false;
                style.underline = "none".into();
            } else {
                style.bold = true;
            }
        }
    }
}

#[test]
fn decoration_positions_use_font_metrics_and_rotate_with_cell_text() {
    let mut engine = TextEngine::default();
    let style = decorated();
    let (draws, _) = engine.shape("Rust", &style, 0., 0., 200., 50.);
    let lines = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Line {
                x,
                y,
                x2,
                y2,
                width,
                ..
            } = d
            {
                Some((*x, *y, *x2, *y2, *width))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 3);
    for &(x, y, x2, y2, w) in &lines {
        assert!(x2 > x && w > 0.);
        assert_eq!(y, y2);
    }
    assert!(lines[1].1 > lines[0].1);
    assert!(lines[2].1 < lines[0].1);
    let mut c = Cell {
        display: "Rust".into(),
        style,
        ..Default::default()
    };
    c.style.text_rotation = 45;
    let draws = wxele::cells::text_draws(&c, &mut engine, [20., 30., 120., 80.], 1.);
    let rotated = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Line { x, y, x2, y2, .. } = d {
                Some((*x, *y, *x2, *y2))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(rotated.len(), 3);
    for (x, y, x2, y2) in rotated {
        assert!(x >= 20. && x2 > x);
        assert!(y > y2 && y2 >= 30.);
        assert!(((x2 - x) - (y - y2)).abs() < 0.01);
    }
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].cells.insert("A1".into(), c);
    ss[0].print.range = "A1:A1".into();
    ss[0].print.grid = false;
    assert!(!layout::pages(&doc, &mut engine).unwrap().is_empty());
}

#[test]
fn italic_is_synthesized_when_only_a_regular_face_is_available() {
    let mut engine = TextEngine::default();
    let (bytes, family) = engine
        .fonts
        .db()
        .faces()
        .find_map(|info| {
            if info.style != cosmic_text::fontdb::Style::Normal {
                return None;
            }
            let family = info.families.first()?.0.clone();
            engine
                .fonts
                .db()
                .with_face_data(info.id, |data, index| {
                    let face = ttf_parser::Face::parse(data, index).ok()?;
                    if face.is_variable() || ttf_parser::fonts_in_collection(data).is_some() {
                        return None;
                    }
                    Some((data.to_vec(), family))
                })
                .flatten()
        })
        .expect("test host needs one static regular font");
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_data(bytes);
    engine.fonts = cosmic_text::FontSystem::new_with_locale_and_db("en-US".into(), db);
    let style = Style {
        font: family,
        italic: true,
        ..Default::default()
    };
    let (draws, _) = engine.shape("Rust", &style, 10., 10., 180., 50.);
    let glyphs = draws
        .iter()
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert!(!glyphs.is_empty());
    assert!(glyphs.iter().all(|g| {
        g.cache_flags
            .contains(cosmic_text::CacheKeyFlags::FAKE_ITALIC)
    }));
    let page = layout::Page {
        width: 200.,
        height: 80.,
        draws,
        label: "Italic".into(),
    };
    let italic = engine.raster(&page, 1.5).2;
    let mut normal = page.clone();
    for draw in &mut normal.draws {
        if let Draw::Glyph(g) = draw {
            g.cache_flags
                .remove(cosmic_text::CacheKeyFlags::FAKE_ITALIC);
        }
    }
    assert_ne!(italic, engine.raster(&normal, 1.5).2);
    let t = Temp::new();
    assert_eq!(
        wxele::pdf::export(&[page], &mut engine, &t.0.join("italic.pdf")).unwrap(),
        0
    );
}

#[test]
fn word_decorations_follow_visual_lines_across_page_breaks() {
    let mut doc = Document::new(Kind::Document);
    doc.print.custom_paper = Some([180., 100.]);
    doc.print.margin = 20.;
    doc.content = Content::Text(vec![Paragraph {
        format: Default::default(),
        page_break_before: false,
        text: "first\nsecond\nthird\nfourth\nfifth".into(),
        style: decorated(),
    }]);
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert!(pages.len() > 1);
    let count = pages
        .iter()
        .flat_map(|p| &p.draws)
        .filter(|d| matches!(d, Draw::Line { .. }))
        .count();
    assert_eq!(count, 15);
    let text = pages
        .iter()
        .flat_map(|p| &p.draws)
        .filter_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.unicode.as_str())
            } else {
                None
            }
        })
        .collect::<String>();
    assert_eq!(text, "firstsecondthirdfourthfifth");
    for p in pages {
        for draw in p.draws {
            if let Draw::Line { y, y2, .. } = draw {
                assert!((20. ..=80.).contains(&y));
                assert_eq!(y, y2);
            }
        }
    }
}

#[test]
fn drawing_text_typography_roundtrips_and_remains_in_print_surface() {
    let t = Temp::new();
    let p = t.0.join("shape.xlsx");
    let mut doc = Document::new(Kind::Spreadsheet);
    let mut shape = Shape::new(
        "Text",
        "rect",
        DrawingAnchor::Absolute {
            x: 10.,
            y: 10.,
            width: 200.,
            height: 100.,
        },
        0,
    );
    shape.text = vec![Paragraph {
        format: Default::default(),
        page_break_before: false,
        text: "Decorated Rust 日本語".into(),
        style: decorated(),
    }];
    let Content::Sheets(ss) = &mut doc.content else {
        panic!()
    };
    ss[0].shapes.push(shape);
    ss[0].print.range = "A1:D8".into();
    ss[0].print.grid = false;
    for _ in 0..2 {
        formats::save(&mut doc, &p).unwrap();
        doc = formats::open(&p).unwrap();
        let Content::Sheets(ss) = &mut doc.content else {
            panic!()
        };
        let style = &ss[0].shapes[0].text[0].style;
        assert!(style.italic && style.strike);
        assert_eq!(style.underline, "double");
        ss[0].shapes[0].text[0].text.push('!');
    }
    let pages = layout::pages(&doc, &mut TextEngine::default()).unwrap();
    assert_eq!(
        pages
            .iter()
            .flat_map(|p| &p.draws)
            .filter(|d| matches!(d, Draw::Line { .. }))
            .count(),
        3
    );
}

#[test]
fn vietnamese_nfc_and_nfd_shape_with_a_complete_face_and_keep_the_source_spelling() {
    let mut engine = TextEngine::default();
    let style = Style {
        font: "DejaVu Sans".into(),
        size: 18.,
        ..Default::default()
    };
    for (nfc, nfd) in [("ế", "e\u{302}\u{301}"), ("ệ", "e\u{302}\u{323}")] {
        let shape = |engine: &mut TextEngine, text: &str| {
            let (draws, _) = engine.shape(text, &style, 0., 0., 1000., 100.);
            draws
                .into_iter()
                .filter_map(|d| {
                    if let Draw::Glyph(g) = d {
                        Some(g)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        let composed = shape(&mut engine, nfc);
        let decomposed = shape(&mut engine, nfd);
        assert_eq!(
            composed
                .iter()
                .map(|g| g.unicode.as_str())
                .collect::<String>(),
            nfc
        );
        assert_eq!(
            decomposed
                .iter()
                .map(|g| g.unicode.as_str())
                .collect::<String>(),
            nfd
        );
        assert_eq!(composed.len(), decomposed.len());
        for (a, b) in composed.iter().zip(&decomposed) {
            assert_eq!((a.font, a.id), (b.font, b.id));
            assert!((a.x - b.x).abs() < 0.001 && (a.y - b.y).abs() < 0.001);
        }
        let runs = [
            wxele::header_footer::Run {
                text: nfd[..1].into(),
                style: style.clone(),
                script: 0,
                shadow: false,
                outline: false,
            },
            wxele::header_footer::Run {
                text: nfd[1..].into(),
                style: style.clone(),
                script: 0,
                shadow: false,
                outline: false,
            },
        ];
        let (draws, _) =
            wxele::header_footer::render(&mut engine, &runs, 1000., cosmic_text::Align::Left);
        let glyphs = draws
            .iter()
            .filter_map(|d| {
                if let Draw::Glyph(g) = d {
                    Some(g)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(
            glyphs
                .iter()
                .map(|g| g.unicode.as_str())
                .collect::<String>(),
            nfd
        );
        assert_eq!(glyphs.len(), decomposed.len());
        assert_eq!(
            glyphs.iter().map(|g| (g.font, g.id)).collect::<Vec<_>>(),
            decomposed
                .iter()
                .map(|g| (g.font, g.id))
                .collect::<Vec<_>>()
        );
    }
}
