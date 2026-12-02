use std::sync::atomic::{AtomicU64, Ordering};
use wxele::{
    layout::{Draw, Page, TextEngine},
    model::Style,
    pdf,
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "wxele-pdf-raster-{}-{}.pdf",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn count(data: &[u8], needle: &[u8]) -> usize {
    data.windows(needle.len()).filter(|p| *p == needle).count()
}

#[test]
fn pdf_large_page_content_is_losslessly_compressed() {
    use std::io::Read;
    let draw = Draw::Rect {
        x: 1.,
        y: 2.,
        w: 3.,
        h: 4.,
        color: [0; 3],
    };
    let page = Page {
        width: 100.,
        height: 100.,
        label: String::new(),
        draws: vec![draw; 10_000],
    };
    let output = Temp::new();
    pdf::export(&[page], &mut TextEngine::default(), &output.0).unwrap();
    let bytes = std::fs::read(&output.0).unwrap();
    let filter = b"/Filter /FlateDecode";
    let start = bytes
        .windows(filter.len())
        .position(|window| window == filter)
        .unwrap();
    let stream = b"stream\n";
    let data = &bytes[start..];
    let stream_start = data
        .windows(stream.len())
        .position(|window| window == stream)
        .unwrap();
    let mut decoded = Vec::new();
    flate2::read::ZlibDecoder::new(&data[stream_start + stream.len()..])
        .read_to_end(&mut decoded)
        .unwrap();
    assert_eq!(count(&decoded, b" re\n"), 10_000);
    assert!(bytes.len() < decoded.len() / 2);
}

#[test]
fn pdf_large_image_and_soft_mask_are_losslessly_compressed() {
    use std::io::Read;
    let page = Page {
        width: 256.,
        height: 256.,
        label: String::new(),
        draws: vec![Draw::Image {
            x: 0.,
            y: 0.,
            w: 256.,
            h: 256.,
            rotation: 0.,
            image: std::sync::Arc::new(wxele::pictures::RasterImage {
                width: 256,
                height: 256,
                pixels: [13, 40, 80, 127].repeat(256 * 256),
            }),
        }],
    };
    let output = Temp::new();
    pdf::export(&[page], &mut TextEngine::default(), &output.0).unwrap();
    let bytes = std::fs::read(&output.0).unwrap();
    let filter = b"/Filter /FlateDecode";
    let stream = b"stream\n";
    let decoded: Vec<_> = bytes
        .windows(filter.len())
        .enumerate()
        .filter(|(_, window)| *window == filter)
        .map(|(index, _)| {
            let data = &bytes[index..];
            let start = data
                .windows(stream.len())
                .position(|window| window == stream)
                .unwrap();
            let mut decoded = Vec::new();
            flate2::read::ZlibDecoder::new(&data[start + stream.len()..])
                .read_to_end(&mut decoded)
                .unwrap();
            decoded
        })
        .collect();
    let [mask, color] = decoded.as_slice() else {
        panic!(
            "expected exactly two compressed image streams, got {}",
            decoded.len()
        );
    };
    assert_eq!(mask.len(), 256 * 256);
    assert!(mask.iter().all(|&alpha| alpha == 127));
    assert_eq!(color.len(), 256 * 256 * 3);
    // The PDF stores color premultiplied against a black matte. Lossless
    // compression must preserve those samples and the separate soft mask.
    assert!(color.chunks_exact(3).all(|pixel| pixel == [6, 20, 40]));
    assert_eq!(count(&bytes, b"/SMask"), 1);
    assert_eq!(count(&bytes, b"/Matte"), 1);
}

#[test]
fn pdf_distinct_images_share_only_matching_soft_masks() {
    let page = |red, alpha, width, height| Page {
        width: 100.,
        height: 100.,
        label: String::new(),
        draws: vec![Draw::Image {
            x: 0.,
            y: 0.,
            w: 20.,
            h: 20.,
            rotation: 0.,
            image: std::sync::Arc::new(wxele::pictures::RasterImage {
                width,
                height,
                pixels: vec![red, 0, 0, alpha, red, 0, 0, 255],
            }),
        }],
    };
    let pages = [
        page(10, 127, 2, 1),
        page(20, 127, 2, 1),
        page(30, 128, 2, 1),
        page(40, 127, 1, 2),
    ];
    let output = Temp::new();
    pdf::export(&pages, &mut TextEngine::default(), &output.0).unwrap();
    let bytes = std::fs::read(&output.0).unwrap();
    assert_eq!(count(&bytes, b"/Subtype /Image"), 7);
    let pdf = String::from_utf8_lossy(&bytes);
    let masks: Vec<_> = pdf
        .lines()
        .filter_map(|line| line.trim().strip_prefix("/SMask "))
        .collect();
    assert_eq!(masks.len(), 4);
    assert_eq!(masks[0], masks[1]);
    assert_ne!(masks[0], masks[2]);
    assert_ne!(masks[0], masks[3]);
}

#[test]
fn pdf_page_resources_reference_only_used_images() {
    use std::sync::Arc;
    use wxele::pictures::RasterImage;
    let image = Arc::new(RasterImage {
        width: 1,
        height: 1,
        pixels: vec![10, 20, 30, 255],
    });
    let duplicate = Arc::new((*image).clone());
    let draw = Draw::Image {
        x: 10.,
        y: 10.,
        w: 20.,
        h: 20.,
        rotation: 0.,
        image,
    };
    let page = |draws| Page {
        width: 100.,
        height: 100.,
        label: String::new(),
        draws,
    };
    let mut other = draw.clone();
    if let Draw::Image { image, .. } = &mut other {
        *image = duplicate;
    }
    let pages = [
        page(vec![draw.clone(), draw]),
        page(vec![]),
        page(vec![other]),
    ];
    let output = Temp::new();
    pdf::export(&pages, &mut TextEngine::default(), &output.0).unwrap();
    let bytes = std::fs::read(&output.0).unwrap();
    assert_eq!(count(&bytes, b"/Subtype /Image"), 1);
    let content = String::from_utf8_lossy(&bytes);
    let objects = content
        .split("/XObject <<")
        .skip(1)
        .map(|part| part.split_once(">>").unwrap().0);
    assert_eq!(
        objects
            .map(|dict| dict.matches(" 0 R").count())
            .collect::<Vec<_>>(),
        [1, 0, 1]
    );
}

#[test]
fn pdf_reexport_of_prepared_pages_is_byte_identical() {
    let mut engine = TextEngine::default();
    let (mut draws, _) = engine.shape(
        "東京 Tiếng Việt 👩‍💻",
        &Style::default(),
        10.,
        10.,
        280.,
        100.,
    );
    draws.push(Draw::Image {
        x: 10.,
        y: 55.,
        w: 20.,
        h: 20.,
        rotation: 0.,
        image: std::sync::Arc::new(wxele::pictures::RasterImage {
            width: 1,
            height: 1,
            pixels: vec![40, 70, 100, 128],
        }),
    });
    let pages = [Page {
        width: 300.,
        height: 100.,
        label: "1".into(),
        draws,
    }];
    let first = Temp::new();
    let second = Temp::new();
    pdf::export(&pages, &mut engine, &first.0).unwrap();
    pdf::export(&pages, &mut engine, &second.0).unwrap();
    assert!(std::fs::read(&first.0).unwrap() == std::fs::read(&second.0).unwrap());
}
fn qa(name: &str, path: &std::path::Path, page: &Page, engine: &mut TextEngine) {
    if let Some(root) = std::env::var_os("WXELE_PDF_QA_DIR") {
        let root = std::path::PathBuf::from(root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::copy(path, root.join(format!("{name}.pdf"))).unwrap();
        let (w, h, data) = engine.raster(page, 1.5);
        image::save_buffer(
            root.join(format!("{name}-engine.png")),
            &data,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let (w, h, data) = engine.raster(page, 4.);
        image::save_buffer(
            root.join(format!("{name}-engine-4.png")),
            &data,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}
fn restricted_engine() -> (TextEngine, String) {
    let mut engine = TextEngine::default();
    let (mut bytes, family, offset) = engine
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
                    if index != 0
                        || face.is_variable()
                        || ttf_parser::fonts_in_collection(data).is_some()
                        || face.glyph_index('A').is_none()
                    {
                        return None;
                    }
                    let table = face
                        .raw_face()
                        .table(ttf_parser::Tag::from_bytes(b"OS/2"))?;
                    let offset = table.as_ptr() as usize - data.as_ptr() as usize + 8;
                    Some((data.to_vec(), family, offset))
                })
                .flatten()
        })
        .expect("test host needs one static font");
    // Modify only the in-memory fixture, never the installed font file.
    bytes[offset..offset + 2].copy_from_slice(&2u16.to_be_bytes());
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_data(bytes);
    engine.fonts = cosmic_text::FontSystem::new_with_locale_and_db("en-US".into(), db);
    (engine, family)
}
#[test]
fn mixed_vector_and_color_glyphs_keep_unicode_without_rasterizing_pages() {
    let mut engine = TextEngine::default();
    let (draws, _) = engine.shape(
        "Before 🦀 after / 日本語 / Tiếng Việt / é e\u{301} / ❤️ / 👩‍💻",
        &Style::default(),
        20.,
        20.,
        650.,
        200.,
    );
    let page = Page {
        width: 700.,
        height: 250.,
        draws,
        label: "Unicode".into(),
    };
    let before = engine.raster(&page, 1.);
    let temp = Temp::new();
    assert_eq!(
        pdf::export(std::slice::from_ref(&page), &mut engine, &temp.0).unwrap(),
        0
    );
    assert_eq!(before, engine.raster(&page, 1.));
    qa("mixed", &temp.0, &page, &mut engine);
    let bytes = std::fs::read(&temp.0).unwrap();
    assert!(count(&bytes, b"/Subtype /Type3") >= 1);
    assert!(count(&bytes, b"/Subtype /Type0") >= 1);
    assert!(count(&bytes, b"D83EDD80") >= 1);
    assert!(count(&bytes, b"/CharProcs") >= 1);
}
#[test]
fn more_than_255_raster_text_contexts_split_fonts_and_keep_cluster_mappings() {
    let mut engine = TextEngine::default();
    let (draws, _) = engine.shape("A", &Style::default(), 0., 0., 60., 50.);
    let template = draws
        .iter()
        .find_map(|d| {
            if let Draw::Glyph(g) = d {
                Some(g.clone())
            } else {
                None
            }
        })
        .unwrap();
    let mut draws = vec![];
    for i in 0..300 {
        let mut glyph = template.clone();
        glyph.unicode = format!("{}e\u{301}", char::from_u32(0x1f300 + i).unwrap());
        glyph.x = 10. + (i % 20) as f32 * 24.;
        glyph.y = 30. + (i / 20) as f32 * 24.;
        draws.push(Draw::Glyph(glyph));
    }
    let temp = Temp::new();
    let page = Page {
        width: 520.,
        height: 420.,
        draws,
        label: "contexts".into(),
    };
    assert_eq!(
        pdf::export(std::slice::from_ref(&page), &mut engine, &temp.0).unwrap(),
        0
    );
    let bytes = std::fs::read(&temp.0).unwrap();
    qa("contexts", &temp.0, &page, &mut engine);
    assert_eq!(count(&bytes, b"/Subtype /Type3"), 2);
    assert_eq!(count(&bytes, b"/Subtype /Type0"), 0);
    assert_eq!(count(&bytes, b" Tj"), 300);
    assert_eq!(count(&bytes, b"/Subtype /Image"), 2);
    assert_eq!(count(&bytes, b" d0\n"), 1);
    let mut repeated = page.clone();
    for draw in &mut repeated.draws {
        if let Draw::Glyph(glyph) = draw {
            glyph.unicode = "🌀e\u{301}".into();
        }
    }
    let output = Temp::new();
    pdf::export(&[repeated], &mut engine, &output.0).unwrap();
    let repeated = std::fs::read(&output.0).unwrap();
    assert_eq!(count(&repeated, b"/Subtype /Type3"), 1);
    assert_eq!(count(&repeated, b" Tj"), 300);
    assert_eq!(count(&repeated, b"D83CDF0000650301"), 1);
    // Multi-scalar clusters, including the supplementary-plane surrogate pair,
    // map once per carrier; no arbitrary one-scalar truncation.
    assert_eq!(count(&bytes, b"D83CDF0000650301"), 1);
    assert_eq!(count(&bytes, b"D83DDC2B00650301"), 1);
}
#[test]
fn restricted_embedding_uses_only_original_pixels_and_self_authored_text_font() {
    let (mut engine, family) = restricted_engine();
    let (mut draws, _) = engine.shape(
        "AV fi e\u{301} A / q\u{301} e\u{31f} / Tiếng Việt é / 日本語 中文 한국어 ",
        &Style {
            font: family,
            italic: true,
            ..Default::default()
        },
        10.,
        10.,
        400.,
        100.,
    );
    for draw in &mut draws {
        if let Draw::Glyph(g) = draw {
            g.rotation = 12.;
        }
    }
    draws.insert(
        0,
        Draw::Clip {
            x: 0.,
            y: 0.,
            w: 420.,
            h: 150.,
        },
    );
    draws.push(Draw::EndClip);
    let carriers = draws.iter().filter(|d| matches!(d, Draw::Glyph(_))).count();
    let page = Page {
        width: 420.,
        height: 150.,
        draws,
        label: "restricted".into(),
    };
    let temp = Temp::new();
    assert_eq!(
        pdf::export(std::slice::from_ref(&page), &mut engine, &temp.0).unwrap(),
        0
    );
    let bytes = std::fs::read(&temp.0).unwrap();
    qa("restricted", &temp.0, &page, &mut engine);
    assert_eq!(count(&bytes, b"/FontFile"), 0);
    assert_eq!(count(&bytes, b"/Subtype /Type0"), 0);
    assert!(count(&bytes, b"/Subtype /Type3") >= 1);
    assert!(count(&bytes, b"/Subtype /Image") >= 1);
    assert!(count(&bytes, b"/ToUnicode") >= 1);
    assert_eq!(count(&bytes, b" Tj"), carriers);
}

#[test]
fn uncomposed_combining_marks_keep_ink_and_logical_order_under_transforms() {
    let (mut engine, family) = restricted_engine();
    for (name, text, angle, scale) in [
        ("end", "q\u{301}", 0f32, 1.),
        ("stack", "q\u{301}\u{323}", 0., 1.),
        ("gaps", "q\u{301}  next e\u{31f}", 0., 1.),
        ("leading", "\u{301} A", 0., 1.),
        ("scaled", "q\u{301} e\u{31f} next", 0., 1.75),
        ("vertical", "q\u{301} e\u{31f} next", 90., 1.),
        ("oblique", "q\u{301} e\u{31f} next", 12., 1.25),
    ] {
        let (mut draws, _) = engine.shape(
            text,
            &Style {
                font: family.clone(),
                italic: true,
                ..Default::default()
            },
            20.,
            20.,
            400.,
            150.,
        );
        if name == "end" {
            assert!(
                draws
                    .iter()
                    .any(|d| matches!(d,Draw::Glyph(g) if g.unicode.is_empty())),
                "fixture must contain a separate non-carrier mark"
            );
        }
        let (sin, cos) = angle.to_radians().sin_cos();
        for draw in &mut draws {
            if let Draw::Glyph(g) = draw {
                let x = (g.x - 20.) * scale;
                let y = (g.y - 20.) * scale;
                g.x = if angle == 90. { 200. } else { 40. } + cos * x - sin * y;
                g.y = 40. + sin * x + cos * y;
                g.size *= scale;
                g.advance *= scale;
                g.rotation = angle;
            }
        }
        draws.insert(
            0,
            Draw::Clip {
                x: 0.,
                y: 0.,
                w: 500.,
                h: 350.,
            },
        );
        draws.push(Draw::EndClip);
        let page = Page {
            width: 500.,
            height: 350.,
            draws,
            label: name.into(),
        };
        let temp = Temp::new();
        let before = engine.raster(&page, 1.5);
        assert_eq!(
            pdf::export(std::slice::from_ref(&page), &mut engine, &temp.0).unwrap(),
            0
        );
        assert_eq!(before, engine.raster(&page, 1.5));
        qa(&format!("marks-{name}"), &temp.0, &page, &mut engine);
        let bytes = std::fs::read(&temp.0).unwrap();
        assert_eq!(count(&bytes, b"/FontFile"), 0);
    }
}
