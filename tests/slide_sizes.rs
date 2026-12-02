use std::sync::atomic::{AtomicU64, Ordering};
use wxele::{
    formats::{self, Package},
    layout::{self, Draw, TextEngine},
    model::*,
    printing,
    slides::SlideSize,
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "wxele-size-{}-{}.pptx",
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
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
#[test]
fn real_dimensions_reach_vector_pages_printing_recovery_and_repeated_saves() {
    let mut engine = TextEngine::default();
    for size in [
        SlideSize::default(),
        SlideSize {
            width: 9144000,
            height: 6858000,
        },
        SlideSize {
            width: 6858000,
            height: 9144000,
        },
        SlideSize {
            width: 10000001,
            height: 7000003,
        },
    ] {
        let temp = Temp::new();
        let mut d = Document::new(Kind::Presentation);
        d.slide_size = size;
        if let Content::Slides(s) = &mut d.content {
            s[0].title = "日本語 Tiếng Việt".into();
            s[0].body = "é e\u{301} 中文 한국어 🦀".into();
        }
        formats::save(&mut d, &temp.0).unwrap();
        for _ in 0..3 {
            d = formats::open(&temp.0).unwrap();
            assert_eq!(d.slide_size, size);
            let recovered: Document =
                serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
            assert_eq!(recovered.slide_size, size);
            for doc in [&d, &recovered] {
                let pages = layout::pages(doc, &mut engine).unwrap();
                let [width, height] = size.points().unwrap();
                assert_eq!((pages[0].width, pages[0].height), (width, height));
                assert!(
                    matches!(pages[0].draws.first(),Some(Draw::Clip{w,h,..}) if *w==width && *h==height)
                );
                assert!(
                    !pages[0].draws.iter().any(|draw| matches!(
                        draw,
                        Draw::Rect {
                            color: [20, 110, 105],
                            ..
                        }
                    )),
                    "do not inject an unrepresented decoration"
                );
                let printed = printing::prepare(pages, Kind::Presentation, &doc.print).unwrap();
                assert_eq!((printed[0].width, printed[0].height), doc.print.size());
            }
            formats::save(&mut d, &temp.0).unwrap();
        }
    }
}
#[test]
fn aliased_slide_size_preserves_exact_emu_lexical_values_and_foreign_metadata() {
    let temp = Temp::new();
    let mut d = Document::new(Kind::Presentation);
    formats::save(&mut d, &temp.0).unwrap();
    let mut package = Package::read(&temp.0).unwrap();
    let xml = String::from_utf8(package.parts["ppt/presentation.xml"].clone()).unwrap();
    let xml = xml
        .replace("<p:", "<z:")
        .replace("</p:", "</z:")
        .replace("xmlns:p=", "xmlns:z=")
        .replace(
            "<z:presentation ",
            "<z:presentation xmlns:p=\"urn:test:foreign\" ",
        )
        .replace("cx=\"9144000\"", "cx=\"+10000001\" p:cx=\"foreign\"")
        .replace("cy=\"5143500\"", "cy=\"7000003\"");
    let xml = xml.replace("<z:sldSz ", "<p:sldSz cx=\"foreign-size\"/><z:sldSz ");
    package
        .parts
        .insert("ppt/presentation.xml".into(), xml.into_bytes());
    package.write(&temp.0).unwrap();
    assert!(
        Package::read(&temp.0)
            .unwrap()
            .get("ppt/presentation.xml")
            .unwrap()
            .elements()
            .any(|e| e.namespace_uri() == Some("urn:test:foreign") && e.local() == "sldSz")
    );
    d = formats::open(&temp.0).unwrap();
    assert_eq!(
        d.slide_size,
        SlideSize {
            width: 10000001,
            height: 7000003
        }
    );
    for _ in 0..3 {
        formats::save(&mut d, &temp.0).unwrap();
        d = formats::open(&temp.0).unwrap();
        let root = Package::read(&temp.0)
            .unwrap()
            .get("ppt/presentation.xml")
            .unwrap();
        let size = root
            .elements()
            .find(|e| e.local() == "sldSz" && e.namespace_uri() == Some(P))
            .unwrap();
        assert_eq!(size.attr("cx"), Some("+10000001"));
        assert_eq!(
            size.attrs
                .iter()
                .find(|(name, _)| name == "p:cx")
                .map(|(_, value)| value.as_str()),
            Some("foreign")
        );
        assert_eq!(root.attr("xmlns:p"), Some("urn:test:foreign"));
    }
    d.slide_size = SlideSize {
        width: 6858000,
        height: 9144000,
    };
    formats::save(&mut d, &temp.0).unwrap();
    let root = Package::read(&temp.0)
        .unwrap()
        .get("ppt/presentation.xml")
        .unwrap();
    let size = root
        .elements()
        .find(|e| e.local() == "sldSz" && e.namespace_uri() == Some(P))
        .unwrap();
    assert!(root.elements().any(|e| e.local() == "sldSz"
        && e.namespace_uri() == Some("urn:test:foreign")
        && e.attr("cx") == Some("foreign-size")));
    assert_eq!(size.attr("cx"), Some("6858000"));
    assert_eq!(size.attr("type"), Some("custom"));
    assert_eq!(
        size.attrs
            .iter()
            .find(|(name, _)| name == "p:cx")
            .map(|(_, value)| value.as_str()),
        Some("foreign")
    );
}
#[test]
fn invalid_dimensions_fail_before_replacing_files_and_missing_dimensions_have_explicit_fallback() {
    let temp = Temp::new();
    let mut d = Document::new(Kind::Presentation);
    formats::save(&mut d, &temp.0).unwrap();
    let original = std::fs::read(&temp.0).unwrap();
    d.slide_size.width = 0;
    assert!(formats::save(&mut d, &temp.0).is_err());
    assert_eq!(std::fs::read(&temp.0).unwrap(), original);
    assert!(layout::pages(&d, &mut TextEngine::default()).is_err());
    for value in ["0", "914399", "51206401", "999999999999999", "NaN", "-1"] {
        let mut p = Package::read(&temp.0).unwrap();
        let mut root = p.get("ppt/presentation.xml").unwrap();
        root.child_mut("sldSz").unwrap().set("cx", value);
        p.put("ppt/presentation.xml", &root);
        p.write(&temp.0).unwrap();
        assert!(formats::open(&temp.0).is_err(), "{value}");
        std::fs::write(&temp.0, &original).unwrap();
    }
    let mut p = Package::read(&temp.0).unwrap();
    let mut root = p.get("ppt/presentation.xml").unwrap();
    root.remove("sldSz");
    p.put("ppt/presentation.xml", &root);
    p.write(&temp.0).unwrap();
    let fallback = formats::open(&temp.0).unwrap();
    assert_eq!(fallback.slide_size, SlideSize::default());
    assert!(
        fallback
            .warnings
            .iter()
            .any(|w| w.contains("スライド寸法がない"))
    );
}
#[test]
fn mm_editor_roundtrips_exact_emu_and_enforces_schema_boundaries() {
    for size in [
        SlideSize::default(),
        SlideSize {
            width: 10000001,
            height: 7000003,
        },
        SlideSize {
            width: 914400,
            height: 51206400,
        },
    ] {
        let [w, h] = size.millimeters();
        assert_eq!(SlideSize::from_mm(&w, &h).unwrap(), size);
    }
    for value in ["NaN", "inf", "0", "25.399", "1422.401", "abc"] {
        assert!(SlideSize::from_mm(value, "254").is_err());
    }
}
